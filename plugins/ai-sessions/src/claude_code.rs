//! Claude Code 本地 `~/.claude/projects/**/*.jsonl` 只读增量会话追踪引擎：
//! - 复用 `pawkit_core::jsonl_tail` 共享只读与有界冷启动窗口，绝不阻塞 Claude Code 写入；
//! - 自动过滤 `agent-*.jsonl` 与 `isSidechain: true` 子代理会话；
//! - 识别 `user`（开始/继续运行）、`AskUserQuestion` / `ExitPlanMode`（等待操作）、
//!   `assistant(stop_reason == "end_turn")` 与 `system(turn_duration)`（本轮完成）。

use crate::codex::{ScanOutcome, COMPLETED_RECENT_SECS, STALE_RUNNING_SECS};
use crate::model::{
    project_name_from_cwd, validate_thread_id, AgentProvider, AgentSession, PhaseSource,
    SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use serde_json::Value;
use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const COLD_TAIL_WINDOW_BYTES: u64 = 512 * 1024;
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const LOOKBACK_SECS: i64 = 7 * 86_400;
const MAX_TRACKED_FILES: usize = 128;
const MAX_DIR_SCAN_FILES: usize = 2048;
const MAX_WALK_DEPTH: usize = 4;
const MAX_RETAINED_SESSIONS: usize = 64;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;

const CLAUDE_NEEDLES: [&[u8]; 4] = [
    b"\"assistant\"",
    b"\"user\"",
    b"\"turn_duration\"",
    b"\"AskUserQuestion\"",
];

#[derive(Clone, Debug)]
struct ClaudeFileState {
    cursor: TailCursor,
    ignored_sidechain: bool,
    session_key: Option<SessionKey>,
}

#[derive(Clone, Debug)]
struct ClaudeSessionRecord {
    session: AgentSession,
    has_explicit_title: bool,
    pending_requests: HashSet<String>,
}

impl ClaudeSessionRecord {
    fn new(key: SessionKey, cwd: Option<String>, started_at_ts: i64) -> Self {
        let project_name = project_name_from_cwd(cwd.as_deref());
        let title = if !project_name.is_empty() {
            project_name.clone()
        } else {
            let short: String = key.thread_id.chars().take(8).collect();
            format!("Claude Code · {short}")
        };
        Self {
            session: AgentSession {
                key,
                origin: SessionOrigin::Cli,
                title,
                cwd,
                project_name,
                phase: SessionPhase::Uncertain,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: None,
                started_at_ts,
                updated_at_ts: started_at_ts,
                can_jump: false,
                is_stale_running: false,
            },
            has_explicit_title: false,
            pending_requests: HashSet::new(),
        }
    }

    fn apply_cwd(&mut self, cwd: Option<&str>) -> bool {
        let Some(clean) = cwd.map(str::trim).filter(|s| !s.is_empty()) else {
            return false;
        };
        let mut changed = false;
        if self.session.cwd.as_deref() != Some(clean) {
            self.session.cwd = Some(clean.to_string());
            changed = true;
        }
        let proj = project_name_from_cwd(Some(clean));
        if self.session.project_name != proj {
            self.session.project_name = proj.clone();
            changed = true;
        }
        if !self.has_explicit_title && !proj.is_empty() && self.session.title != proj {
            self.session.title = proj;
            changed = true;
        }
        changed
    }

    fn apply_title(&mut self, raw: &str) -> bool {
        let clean = truncate_title(raw, 42);
        if clean.is_empty() {
            return false;
        }
        if !self.has_explicit_title {
            self.session.title = clean;
            self.has_explicit_title = true;
            return true;
        }
        false
    }
}

#[derive(Debug)]
enum ClaudeEventKind {
    Running,
    Blocked(SessionNotice),
    Completed(Option<SessionNotice>),
    Resolved(Vec<SessionNotice>),
    Activity,
}

#[derive(Debug)]
struct ParsedClaudeLine {
    session_id: String,
    is_sidechain: bool,
    cwd: Option<String>,
    title_hint: Option<String>,
    ts: i64,
    kind: ClaudeEventKind,
}

/// 实例级 Claude Code 本地会话只读追踪引擎。
#[derive(Default)]
pub struct ClaudeCodeSessionEngine {
    sessions: HashMap<SessionKey, ClaudeSessionRecord>,
    file_states: HashMap<PathBuf, ClaudeFileState>,
    root_present: bool,
    last_scan_ts: Option<i64>,
}

impl ClaudeCodeSessionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn root_present(&self) -> bool {
        self.root_present
    }

    pub fn has_running_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|r| r.session.phase == SessionPhase::Running)
    }

    pub fn filtered_subagent_count(&self) -> usize {
        self.file_states
            .values()
            .filter(|st| st.ignored_sidechain)
            .count()
    }

    pub fn sessions_vec(&self) -> Vec<AgentSession> {
        self.sessions.values().map(|r| r.session.clone()).collect()
    }

    pub fn tick_stale(&mut self, now_ts: i64) -> bool {
        let mut changed = false;
        for rec in self.sessions.values_mut() {
            if rec.session.phase == SessionPhase::Running
                && now_ts.saturating_sub(rec.session.updated_at_ts) > STALE_RUNNING_SECS
            {
                rec.session.phase = SessionPhase::Uncertain;
                rec.session.is_stale_running = true;
                changed = true;
            }
        }
        changed
    }

    pub fn scan_projects_dir(
        &mut self,
        projects_dir: &Path,
        now_ts: i64,
        is_cold: bool,
    ) -> ScanOutcome {
        let mut out = ScanOutcome::default();
        self.last_scan_ts = Some(now_ts);

        if !projects_dir.is_dir() {
            if self.root_present {
                self.root_present = false;
                out.state_changed = true;
            }
            return out;
        }
        if !self.root_present {
            self.root_present = true;
            out.state_changed = true;
        }

        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let discovered = collect_recent_claude_files(projects_dir, cutoff_ts, MAX_TRACKED_FILES);
        let active_paths: HashSet<&PathBuf> = discovered.iter().map(|(p, _)| p).collect();
        let before_files = self.file_states.len();
        self.file_states.retain(|p, _| active_paths.contains(p));
        if self.file_states.len() != before_files {
            out.state_changed = true;
        }

        for (path, mtime_ts) in discovered.into_iter().rev() {
            self.process_jsonl_file(&path, mtime_ts, now_ts, is_cold, &mut out);
        }

        if self.tick_stale(now_ts) {
            out.state_changed = true;
            out.phase_changed = true;
        }
        if self.prune_bounded(now_ts) {
            out.state_changed = true;
        }

        out
    }

    fn process_jsonl_file(
        &mut self,
        path: &Path,
        mtime_ts: i64,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        if self
            .file_states
            .get(path)
            .is_some_and(|st| st.ignored_sidechain)
        {
            return;
        }

        let file_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if file_stem.starts_with("agent-") {
            self.file_states.insert(
                path.to_path_buf(),
                ClaudeFileState {
                    cursor: TailCursor::default(),
                    ignored_sidechain: true,
                    session_key: None,
                },
            );
            return;
        }

        let entry = self
            .file_states
            .entry(path.to_path_buf())
            .or_insert_with(|| ClaudeFileState {
                cursor: TailCursor::default(),
                ignored_sidechain: false,
                session_key: None,
            });

        let opts = TailOptions {
            max_line_bytes: MAX_LINE_BYTES,
            cold_tail_window_bytes: Some(COLD_TAIL_WINDOW_BYTES),
            emit_unterminated_eof: false,
        };
        let mut parsed_lines: Vec<ParsedClaudeLine> = Vec::new();
        let tail_res = tail_jsonl_incremental(path, &mut entry.cursor, opts, &CLAUDE_NEEDLES, |l| {
            if let Some(ev) = parse_claude_line(l, &file_stem, mtime_ts) {
                parsed_lines.push(ev);
            }
        });
        let Ok(tail_out) = tail_res else {
            return;
        };
        out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
        if parsed_lines.is_empty() {
            return;
        }

        if parsed_lines.iter().all(|ev| ev.is_sidechain) {
            if let Some(st) = self.file_states.get_mut(path) {
                st.ignored_sidechain = true;
            }
            return;
        }

        for ev in parsed_lines {
            if ev.is_sidechain || !validate_thread_id(&ev.session_id) {
                continue;
            }
            let key = SessionKey::new(AgentProvider::ClaudeCode, ev.session_id);
            if let Some(st) = self.file_states.get_mut(path) {
                st.session_key = Some(key.clone());
            }
            let rec = self.sessions.entry(key.clone()).or_insert_with(|| {
                out.state_changed = true;
                ClaudeSessionRecord::new(key.clone(), ev.cwd.clone(), ev.ts)
            });
            if rec.apply_cwd(ev.cwd.as_deref()) {
                out.state_changed = true;
            }
            if let Some(hint) = ev.title_hint.as_deref() {
                if rec.apply_title(hint) {
                    out.state_changed = true;
                }
            }

            let prev_phase = rec.session.phase;
            let prev_updated = rec.session.updated_at_ts;
            let prev_reason = rec.session.blocked_reason.clone();
            let prev_stale = rec.session.is_stale_running;
            let mut notice = None;

            match ev.kind {
                ClaudeEventKind::Running => {
                    rec.pending_requests.clear();
                    rec.session.phase = SessionPhase::Running;
                    rec.session.blocked_reason = None;
                    rec.session.is_stale_running = false;
                    if ev.ts > rec.session.updated_at_ts {
                        rec.session.updated_at_ts = ev.ts;
                    }
                }
                ClaudeEventKind::Blocked(data) => {
                    if let Some(request) = &data.request_id {
                        rec.pending_requests.insert(request.clone());
                    }
                    rec.session.phase = SessionPhase::Blocked;
                    rec.session.blocked_reason = Some(data.kind.label().into());
                    notice = Some(data);
                    rec.session.is_stale_running = false;
                    if ev.ts > rec.session.updated_at_ts {
                        rec.session.updated_at_ts = ev.ts;
                    }
                }
                ClaudeEventKind::Completed(data) => {
                    rec.pending_requests.clear();
                    notice = data;
                    rec.session.phase = SessionPhase::Completed;
                    rec.session.blocked_reason = None;
                    rec.session.is_stale_running = false;
                    if ev.ts > rec.session.updated_at_ts {
                        rec.session.updated_at_ts = ev.ts;
                    }
                }
                ClaudeEventKind::Resolved(requests) => {
                    for request in requests {
                        if let Some(id) = &request.request_id {
                            rec.pending_requests.remove(id);
                        }
                        if !is_cold {
                            out.transitions.push(SessionTransition::observe(
                                &rec.session, prev_phase, ev.ts, Some(request),
                            ));
                        }
                    }
                    if rec.pending_requests.is_empty() && rec.session.phase == SessionPhase::Blocked {
                        rec.session.phase = SessionPhase::Running;
                        rec.session.blocked_reason = None;
                        rec.session.updated_at_ts = rec.session.updated_at_ts.max(ev.ts);
                    }
                }
                ClaudeEventKind::Activity => {
                    if rec.session.phase == SessionPhase::Uncertain && !is_cold {
                        rec.session.phase = SessionPhase::Running;
                        rec.session.is_stale_running = false;
                    }
                    if ev.ts > rec.session.updated_at_ts {
                        rec.session.updated_at_ts = ev.ts;
                    }
                }
            }

            let new_phase = rec.session.phase;
            let phase_changed =
                new_phase != prev_phase || rec.session.is_stale_running != prev_stale;
            let changed = phase_changed
                || rec.session.updated_at_ts != prev_updated
                || rec.session.blocked_reason != prev_reason;
            if phase_changed {
                out.phase_changed = true;
            }
            if changed {
                out.state_changed = true;
            }

            if !is_cold {
                let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
                    && now_ts.saturating_sub(ev.ts) <= FRESH_COMPLETE_FALLBACK_SECS;
                let notify_complete = (matches!(
                    prev_phase,
                    SessionPhase::Running | SessionPhase::Blocked
                ) || fresh_uncertain_complete)
                    && new_phase == SessionPhase::Completed;
                let notify_blocked =
                    prev_phase != SessionPhase::Blocked && new_phase == SessionPhase::Blocked;
                if notify_complete || notify_blocked || notice.as_ref().is_some_and(SessionNotice::has_identity) {
                    out.transitions.push(SessionTransition::observe(&rec.session, prev_phase, ev.ts, notice));
                }
            }
        }
    }

    fn prune_bounded(&mut self, now_ts: i64) -> bool {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let before = self.sessions.len();
        self.sessions.retain(|_, rec| {
            matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked)
                || rec.session.updated_at_ts >= cutoff_ts
        });
        let mut changed = self.sessions.len() != before;
        if self.sessions.len() > MAX_RETAINED_SESSIONS {
            let mut ranked: Vec<(u8, i64, SessionKey)> = self
                .sessions
                .iter()
                .map(|(k, rec)| {
                    let pri = match rec.session.phase {
                        SessionPhase::Blocked => 0u8,
                        SessionPhase::Running => 1u8,
                        _ => 2u8,
                    };
                    (pri, rec.session.updated_at_ts, k.clone())
                })
                .collect();
            ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            for (_, _, evict) in ranked.into_iter().skip(MAX_RETAINED_SESSIONS) {
                self.sessions.remove(&evict);
            }
            changed = true;
        }
        changed
    }
}

pub fn count_completed_recent(sessions: &[AgentSession], now_ts: i64) -> usize {
    sessions
        .iter()
        .filter(|s| {
            s.phase == SessionPhase::Completed
                && now_ts.saturating_sub(s.updated_at_ts) <= COMPLETED_RECENT_SECS
        })
        .count()
}

fn parse_claude_line(line: &str, file_stem: &str, fallback_ts: i64) -> Option<ParsedClaudeLine> {
    let v: Value = serde_json::from_str(line).ok()?;
    let line_type = v.get("type").and_then(|x| x.as_str())?;
    let is_sidechain = v
        .get("isSidechain")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let session_id = v
        .get("sessionId")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(file_stem)
        .to_string();
    if session_id.is_empty() {
        return None;
    }
    let cwd = v
        .get("cwd")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let ts = v
        .get("timestamp")
        .and_then(|x| x.as_str())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.timestamp())
        .unwrap_or(fallback_ts);

    let slug_hint = v
        .get("slug")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    match line_type {
        "user" => {
            if v.get("isMeta").and_then(|x| x.as_bool()).unwrap_or(false) {
                return None;
            }
            // `<task-notification>` 是后台子代理完成回调标签，绝不污染会话标题或误判父轮状态
            if contains_task_notification_tag(&v) {
                return Some(ParsedClaudeLine {
                    session_id,
                    is_sidechain,
                    cwd,
                    title_hint: None,
                    ts,
                    kind: ClaudeEventKind::Activity,
                });
            }
            let resolved: Vec<_> = v.pointer("/message/content").and_then(Value::as_array)
                .into_iter().flatten()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("tool_result"))
                .filter_map(|item| item.get("tool_use_id").and_then(Value::as_str))
                .filter(|id| validate_thread_id(id))
                .map(|id| SessionNotice::new(Kind::Resolved, None, Some(id)))
                .collect();
            if !resolved.is_empty() {
                return Some(ParsedClaudeLine {
                    session_id, is_sidechain, cwd, title_hint: None, ts,
                    kind: ClaudeEventKind::Resolved(resolved),
                });
            }
            let title_hint = slug_hint.or_else(|| extract_user_prompt_hint(&v));
            Some(ParsedClaudeLine {
                session_id,
                is_sidechain,
                cwd,
                title_hint,
                ts,
                kind: ClaudeEventKind::Running,
            })
        }
        "assistant" => {
            let msg = v.get("message")?;
            let stop_reason = msg.get("stop_reason").and_then(|x| x.as_str()).unwrap_or("");
            let content = msg.get("content");

            let prompt_id = v.get("promptId").or_else(|| v.get("prompt_id")).and_then(Value::as_str);
            if let Some(notice) = detect_interactive_tool_block(content, prompt_id) {
                return Some(ParsedClaudeLine {
                    session_id,
                    is_sidechain,
                    cwd,
                    title_hint: slug_hint,
                    ts,
                    kind: ClaudeEventKind::Blocked(notice),
                });
            }

            if contains_task_notification_tag(&v) {
                return Some(ParsedClaudeLine {
                    session_id,
                    is_sidechain,
                    cwd,
                    title_hint: slug_hint,
                    ts,
                    kind: ClaudeEventKind::Activity,
                });
            }

            let has_tool_use = content
                .and_then(|c| c.as_array())
                .is_some_and(|arr| {
                    arr.iter()
                        .any(|item| item.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
                });

            let kind = if stop_reason == "end_turn" && !has_tool_use {
                let id = prompt_id.or_else(|| msg.get("id").and_then(Value::as_str));
                let raw_text = content
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|item| item.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n");
                ClaudeEventKind::Completed(Some(
                    SessionNotice::new(Kind::Completed, id, None)
                        .with_completed_reply(Some(&raw_text)),
                ))
            } else {
                ClaudeEventKind::Activity
            };

            Some(ParsedClaudeLine {
                session_id,
                is_sidechain,
                cwd,
                title_hint: slug_hint,
                ts,
                kind,
            })
        }
        "system" => {
            if contains_task_notification_tag(&v) {
                return None;
            }
            let sub = v.get("subtype").and_then(|x| x.as_str()).unwrap_or("");
            if sub == "turn_duration" {
                Some(ParsedClaudeLine {
                    session_id,
                    is_sidechain,
                    cwd,
                    title_hint: slug_hint,
                    ts,
                    kind: ClaudeEventKind::Completed(None),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn contains_task_notification_tag(v: &Value) -> bool {
    let check_str = |s: &str| {
        let lower = s.to_ascii_lowercase();
        lower.contains("<task-notification>") || lower.contains("<task-notification ")
    };
    if let Some(content) = v.pointer("/message/content").or_else(|| v.get("content")) {
        if let Some(s) = content.as_str() {
            if check_str(s) {
                return true;
            }
        } else if let Some(arr) = content.as_array() {
            for item in arr {
                if let Some(t) = item.get("text").and_then(|x| x.as_str()) {
                    if check_str(t) {
                        return true;
                    }
                }
            }
        }
    }
    v.get("text")
        .and_then(|x| x.as_str())
        .is_some_and(check_str)
}

fn detect_interactive_tool_block(content: Option<&Value>, turn: Option<&str>) -> Option<SessionNotice> {
    let arr = content?.as_array()?;
    for item in arr {
        if item.get("type").and_then(|t| t.as_str()) != Some("tool_use") {
            continue;
        }
        let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let id = item.get("id").and_then(Value::as_str);
        if name.eq_ignore_ascii_case("AskUserQuestion") {
            return Some(SessionNotice::question(turn, id, item.get("input").unwrap_or(item)));
        }
        if name.eq_ignore_ascii_case("ExitPlanMode") {
            return Some(SessionNotice::new(Kind::Approval, turn, id));
        }
    }
    None
}

fn extract_user_prompt_hint(v: &Value) -> Option<String> {
    let content = v.pointer("/message/content")?;
    if let Some(s) = content.as_str() {
        let clean = truncate_title(s, 42);
        return (!clean.is_empty() && !clean.starts_with('<')).then_some(clean);
    }
    if let Some(arr) = content.as_array() {
        for item in arr {
            if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                if let Some(text) = item.get("text").and_then(|t| t.as_str()) {
                    let clean = truncate_title(text, 42);
                    if !clean.is_empty() && !clean.starts_with('<') {
                        return Some(clean);
                    }
                }
            }
        }
    }
    None
}

fn truncate_title(raw: &str, max_chars: usize) -> String {
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in cleaned.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn collect_recent_claude_files(root: &Path, cutoff_ts: i64, limit: usize) -> Vec<(PathBuf, i64)> {
    let mut all: Vec<(PathBuf, i64, u32)> = Vec::new();
    walk_claude_dir(root, cutoff_ts, MAX_DIR_SCAN_FILES, 0, &mut all);
    all.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
    all.truncate(limit);
    all.into_iter().map(|(p, ts, _)| (p, ts)).collect()
}

fn walk_claude_dir(
    dir: &Path,
    cutoff_ts: i64,
    cap: usize,
    depth: usize,
    out: &mut Vec<(PathBuf, i64, u32)>,
) {
    if depth >= MAX_WALK_DEPTH || out.len() >= cap {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        if out.len() >= cap {
            break;
        }
        if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_claude_dir(&path, cutoff_ts, cap, depth + 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".jsonl") && !name.starts_with("agent-") {
                let (mtime_ts, mtime_nanos) = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
                    .unwrap_or((0, 0));
                if mtime_ts >= cutoff_ts {
                    out.push((path, mtime_ts, mtime_nanos));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempClaudeDir(PathBuf);

    impl TempClaudeDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-claude-sessions-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("D--work-pawkit")).unwrap();
            Self(dir)
        }

        fn session_file(&self, name: &str) -> PathBuf {
            self.0.join("D--work-pawkit").join(name)
        }
    }

    impl Drop for TempClaudeDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn claude_engine_tracks_running_blocked_completed_and_skips_sidechain() {
        let dir = TempClaudeDir::new("lifecycle");
        let now = Utc::now().timestamp();
        let ts_iso = Utc::now().to_rfc3339();
        let main_file = dir.session_file("sess-claude-001.jsonl");
        let side_file = dir.session_file("agent-a1b2c3.jsonl");

        std::fs::write(
            &side_file,
            format!(
                "{{\"type\":\"user\",\"isSidechain\":true,\"sessionId\":\"side-1\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"user\",\"content\":\"sub\"}}}}\n\
                 {{\"type\":\"assistant\",\"isSidechain\":true,\"sessionId\":\"side-1\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{{\"type\":\"text\",\"text\":\"done\"}}]}}}}\n"
            ),
        )
        .unwrap();

        std::fs::write(
            &main_file,
            format!(
                "{{\"type\":\"user\",\"isSidechain\":false,\"sessionId\":\"sess-claude-001\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"user\",\"content\":\"帮我重构主题透明度\"}}}}\n"
            ),
        )
        .unwrap();

        let mut engine = ClaudeCodeSessionEngine::new();
        let cold = engine.scan_projects_dir(&dir.0, now, true);
        assert!(cold.transitions.is_empty(), "cold scan must stay silent");
        let sessions = engine.sessions_vec();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].key.provider, AgentProvider::ClaudeCode);
        assert_eq!(sessions[0].phase, SessionPhase::Running);
        assert_eq!(sessions[0].project_name, "pawkit");
        assert_eq!(sessions[0].title, "帮我重构主题透明度");

        // 触发 AskUserQuestion -> Blocked 提醒
        {
            let mut f = OpenOptions::new().append(true).open(&main_file).unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"isSidechain\":false,\"sessionId\":\"sess-claude-001\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"assistant\",\"stop_reason\":\"tool_use\",\"content\":[{{\"type\":\"tool_use\",\"name\":\"AskUserQuestion\",\"input\":{{\"questions\":[{{\"question\":\"选择浅色还是深色？\"}}]}}}}]}}}}"
            )
            .unwrap();
        }
        let blocked_out = engine.scan_projects_dir(&dir.0, now + 5, false);
        assert_eq!(blocked_out.transitions.len(), 1);
        assert_eq!(blocked_out.transitions[0].to, SessionPhase::Blocked);
        assert_eq!(
            blocked_out.transitions[0].notice.as_ref().unwrap().text.as_deref(),
            Some("选择浅色还是深色？")
        );

        // 收到最终回答 end_turn -> Completed 提醒
        {
            let mut f = OpenOptions::new().append(true).open(&main_file).unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"isSidechain\":false,\"sessionId\":\"sess-claude-001\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{{\"type\":\"text\",\"text\":\"全部改完了\"}}]}}}}"
            )
            .unwrap();
        }
        let done_out = engine.scan_projects_dir(&dir.0, now + 10, false);
        assert_eq!(done_out.transitions.len(), 1);
        assert_eq!(done_out.transitions[0].to, SessionPhase::Completed);
        assert_eq!(engine.sessions_vec()[0].phase, SessionPhase::Completed);
    }

    #[test]
    fn claude_engine_handles_task_notification_without_false_completing_parent_turn() {
        let dir = TempClaudeDir::new("task-notification");
        let now = Utc::now().timestamp();
        let ts_iso = Utc::now().to_rfc3339();
        let main_file = dir.session_file("sess-claude-bg.jsonl");

        std::fs::write(
            &main_file,
            format!(
                "{{\"type\":\"user\",\"isSidechain\":false,\"sessionId\":\"sess-claude-bg\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"user\",\"content\":\"执行全量回归测试\"}}}}\n"
            ),
        )
        .unwrap();

        let mut engine = ClaudeCodeSessionEngine::new();
        let _ = engine.scan_projects_dir(&dir.0, now, true);
        assert_eq!(engine.sessions_vec()[0].phase, SessionPhase::Running);
        assert_eq!(engine.sessions_vec()[0].title, "执行全量回归测试");

        // 后台子代理回调 <task-notification>（即便伴随 end_turn 样式标签）也不得提前完成父轮或篡改标题
        {
            let mut f = OpenOptions::new().append(true).open(&main_file).unwrap();
            writeln!(
                f,
                "{{\"type\":\"user\",\"isSidechain\":false,\"sessionId\":\"sess-claude-bg\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"user\",\"content\":\"<task-notification><task-id>sub-9</task-id><status>completed</status></task-notification>\"}}}}"
            )
            .unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"isSidechain\":false,\"sessionId\":\"sess-claude-bg\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":\"{ts_iso}\",\"message\":{{\"role\":\"assistant\",\"stop_reason\":\"end_turn\",\"content\":[{{\"type\":\"text\",\"text\":\"<task-notification>bg done</task-notification>\"}}]}}}}"
            )
            .unwrap();
        }
        let mid = engine.scan_projects_dir(&dir.0, now + 4, false);
        assert!(mid.transitions.is_empty());
        assert_eq!(engine.sessions_vec()[0].phase, SessionPhase::Running);
        assert_eq!(engine.sessions_vec()[0].title, "执行全量回归测试");
    }
}
