//! Kiro 本地 `%USERPROFILE%\.kiro\sessions\<ws-hash>\sess_<uuid>\{session.json, messages.jsonl}` 只读引擎：
//! - 仅扫描近 7 天最新 48 个 `sess_*` 会话目录，对 `session.json` 施加 256 KiB 上限与指纹跳过；
//! - 复用 `pawkit_core::jsonl_tail` 增量尾随 `messages.jsonl`；
//! - 精确映射 `in_progress` / `waiting_on_user` / `completed` / `idle` / `failed` 与
//!   `turn_start` / `pending_interaction` / `interaction_resolved` / `turn_end` / `session_event`。

use crate::codex::{ScanOutcome, STALE_RUNNING_SECS};
use crate::model::{
    parse_flexible_timestamp, project_name_from_cwd, sanitize_thread_id, truncate_chars,
    user_home_dir, AgentProvider, AgentSession, PhaseSource, SessionKey, SessionOrigin,
    SessionPhase, SessionTransition,
};
use pawkit_core::jsonl_tail::{open_shared_read, tail_jsonl_incremental, TailCursor, TailOptions};
use serde_json::Value;
use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_SESSION_JSON_BYTES: usize = 256 * 1024;
const COLD_TAIL_WINDOW_BYTES: u64 = 512 * 1024;
const MAX_MESSAGE_LINE_BYTES: usize = 2 * 1024 * 1024;
const LOOKBACK_SECS: i64 = 7 * 86_400;
const MAX_WORKSPACE_DIRS: usize = 64;
const MAX_SESSION_DIRS_TOTAL: usize = 256;
const MAX_TRACKED_SESSIONS: usize = 48;
const MAX_RETAINED_SESSIONS: usize = 64;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;

const KIRO_NEEDLES: [&[u8]; 5] = [
    b"turn_start",
    b"pending_interaction",
    b"interaction_resolved",
    b"turn_end",
    b"session_event",
];

pub fn default_kiro_sessions_dir() -> Option<PathBuf> {
    user_home_dir().map(|h| h.join(".kiro").join("sessions"))
}

#[derive(Clone, Debug)]
struct KiroDirState {
    session_json_fp: Option<(u64, i64, u32)>,
    messages_cursor: TailCursor,
    session_key: Option<SessionKey>,
    last_msg_ts: i64,
    had_messages: bool,
}

#[derive(Clone, Debug)]
struct KiroSessionRecord {
    session: AgentSession,
    has_explicit_title: bool,
    pending_requests: HashSet<String>,
}

#[derive(Debug)]
struct ParsedKiroSessionJson {
    id: String,
    title: Option<String>,
    cwd: Option<String>,
    last_modified_ts: i64,
    phase: Option<SessionPhase>,
    origin: SessionOrigin,
}

#[derive(Debug)]
enum KiroMessageEvent {
    Running { ts: i64 },
    Blocked { notice: SessionNotice, ts: i64 },
    Resolved { notice: SessionNotice, ts: i64 },
    Completed { ts: i64 },
    Aborted { failed: bool, ts: i64 },
}

/// 实例级 Kiro 本地会话只读追踪引擎。
#[derive(Default)]
pub struct KiroSessionEngine {
    sessions: HashMap<SessionKey, KiroSessionRecord>,
    dir_states: HashMap<PathBuf, KiroDirState>,
    root_present: bool,
    last_scan_ts: Option<i64>,
}

impl KiroSessionEngine {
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

    pub fn scan_sessions_dir(
        &mut self,
        sessions_root: &Path,
        now_ts: i64,
        is_cold: bool,
    ) -> ScanOutcome {
        let mut out = ScanOutcome::default();
        self.last_scan_ts = Some(now_ts);

        if !sessions_root.is_dir() {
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
        let discovered = collect_recent_kiro_session_dirs(sessions_root, cutoff_ts, MAX_TRACKED_SESSIONS);
        let active_dirs: HashSet<&PathBuf> = discovered.iter().map(|(p, _)| p).collect();
        let before_dirs = self.dir_states.len();
        self.dir_states.retain(|p, _| active_dirs.contains(p));
        if self.dir_states.len() != before_dirs {
            out.state_changed = true;
        }

        for (dir, mtime_ts) in discovered.into_iter().rev() {
            self.process_session_dir(&dir, mtime_ts, now_ts, is_cold, &mut out);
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

    fn process_session_dir(
        &mut self,
        dir: &Path,
        fallback_ts: i64,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let dir_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if dir_name.is_empty() {
            return;
        }

        let state = self
            .dir_states
            .entry(dir.to_path_buf())
            .or_insert_with(|| KiroDirState {
                session_json_fp: None,
                messages_cursor: TailCursor::default(),
                session_key: None,
                last_msg_ts: 0,
                had_messages: false,
            });

        let messages_path = dir.join("messages.jsonl");
        let has_messages = messages_path.is_file();
        if has_messages && !state.had_messages {
            // 占位会话首次生成 messages.jsonl 时重读一次 session.json，补齐工作目录与标题元数据
            state.session_json_fp = None;
        }
        state.had_messages = has_messages;

        // 1. 有界读取 session.json（指纹未变直接跳过）
        let session_json_path = dir.join("session.json");
        let mut parsed_meta: Option<ParsedKiroSessionJson> = None;
        if let Some(fp) = file_fingerprint_tuple(&session_json_path) {
            if state.session_json_fp != Some(fp) {
                state.session_json_fp = Some(fp);
                if let Some((bytes, parsed)) =
                    read_kiro_session_json(&session_json_path, &dir_name, fallback_ts)
                {
                    out.bytes_read = out.bytes_read.saturating_add(bytes);
                    parsed_meta = Some(parsed);
                }
            }
        }

        // 跳过尚无 messages.jsonl 且无有效运行状态或标题仍为 "New Session" 的空占位会话
        if !has_messages {
            if let Some(ref meta) = parsed_meta {
                let is_placeholder_title = meta
                    .title
                    .as_deref()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("New Session"));
                if meta.phase.is_none() || is_placeholder_title {
                    return;
                }
            }
        }

        let key = if let Some(ref meta) = parsed_meta {
            let tid = sanitize_thread_id(&meta.id, &format!("kiro:{dir_name}"));
            let k = SessionKey::new(AgentProvider::Kiro, tid);
            state.session_key = Some(k.clone());
            k
        } else if let Some(existing) = state.session_key.clone() {
            existing
        } else {
            let tid = sanitize_thread_id(&dir_name, &format!("kiro:{dir_name}"));
            let k = SessionKey::new(AgentProvider::Kiro, tid);
            state.session_key = Some(k.clone());
            k
        };

        // 2. 增量尾随 messages.jsonl
        let mut msg_events: Vec<KiroMessageEvent> = Vec::new();
        if has_messages {
            let opts = TailOptions {
                max_line_bytes: MAX_MESSAGE_LINE_BYTES,
                cold_tail_window_bytes: Some(COLD_TAIL_WINDOW_BYTES),
                emit_unterminated_eof: false,
            };
            if let Ok(tail_out) = tail_jsonl_incremental(
                &messages_path,
                &mut state.messages_cursor,
                opts,
                &KIRO_NEEDLES,
                |line| {
                    if let Some(ev) = parse_kiro_message_line(line, fallback_ts) {
                        msg_events.push(ev);
                    }
                },
            ) {
                out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
            }
        }

        let last_msg_ts_before = state.last_msg_ts;
        let max_new_msg_ts = msg_events
            .iter()
            .map(|e| match *e {
                KiroMessageEvent::Running { ts }
                | KiroMessageEvent::Blocked { ts, .. }
                | KiroMessageEvent::Resolved { ts, .. }
                | KiroMessageEvent::Completed { ts }
                | KiroMessageEvent::Aborted { ts, .. } => ts,
            })
            .max()
            .unwrap_or(0);
        if max_new_msg_ts > state.last_msg_ts {
            state.last_msg_ts = max_new_msg_ts;
        }

        if parsed_meta.is_none() && msg_events.is_empty() {
            return;
        }

        // 确保会话记录存在
        let initial_cwd = parsed_meta.as_ref().and_then(|m| m.cwd.clone());
        let initial_origin = parsed_meta
            .as_ref()
            .map(|m| m.origin)
            .unwrap_or(SessionOrigin::Ide);
        let initial_ts = parsed_meta
            .as_ref()
            .map(|m| m.last_modified_ts)
            .unwrap_or(fallback_ts);

        let rec = self.sessions.entry(key.clone()).or_insert_with(|| {
            out.state_changed = true;
            let project_name = project_name_from_cwd(initial_cwd.as_deref());
            let title = if !project_name.is_empty() {
                project_name.clone()
            } else {
                let short: String = key.thread_id.chars().take(8).collect();
                format!("Kiro · {short}")
            };
            KiroSessionRecord {
                session: AgentSession {
                    key: key.clone(),
                    origin: initial_origin,
                    title,
                    cwd: initial_cwd.clone(),
                    project_name,
                    phase: SessionPhase::Uncertain,
                    phase_source: PhaseSource::Rollout,
                    blocked_reason: None,
                    active_turn_id: None,
                    started_at_ts: initial_ts,
                    updated_at_ts: initial_ts,
                    can_jump: false,
                    is_stale_running: false,
                },
                has_explicit_title: false,
                pending_requests: HashSet::new(),
            }
        });

        // 先应用 session.json 元数据与基线状态（如果无更新的 messages.jsonl 事件覆盖）
        if let Some(meta) = parsed_meta {
            rec.session.origin = meta.origin;
            if let Some(cwd) = meta.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if rec.session.cwd.as_deref() != Some(cwd) {
                    rec.session.cwd = Some(cwd.to_string());
                    rec.session.project_name = project_name_from_cwd(Some(cwd));
                    out.state_changed = true;
                }
            }
            if let Some(title) = meta.title.as_deref() {
                let clean = truncate_chars(title, 48);
                if !clean.is_empty() && rec.session.title != clean {
                    rec.session.title = clean;
                    rec.has_explicit_title = true;
                    out.state_changed = true;
                }
            } else if !rec.has_explicit_title && !rec.session.project_name.is_empty() {
                rec.session.title = rec.session.project_name.clone();
            }

            // 仅当本次没有更新的 messages.jsonl 事件且 session.json 不早于已知消息时间时应用 session.json 的状态
            let allow_meta_phase = msg_events.is_empty()
                && (meta.last_modified_ts >= last_msg_ts_before || rec.session.phase == SessionPhase::Uncertain);
            if allow_meta_phase || is_cold {
                if let Some(meta_phase) = meta.phase {
                    let reason = if meta_phase == SessionPhase::Blocked {
                        Some("等待你的输入或确认".to_string())
                    } else {
                        None
                    };
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase: meta_phase,
                            blocked_reason: reason,
                            notice: None,
                            ev_ts: meta.last_modified_ts,
                            now_ts,
                            suppress_notify: is_cold || !msg_events.is_empty(),
                        },
                        out,
                    );
                }
            }
        }

        // 按顺序应用 messages.jsonl 精细事件
        for ev in msg_events {
            match ev {
                KiroMessageEvent::Running { ts } => {
                    rec.pending_requests.clear();
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase: SessionPhase::Running,
                            blocked_reason: None,
                            notice: None,
                            ev_ts: ts,
                            now_ts,
                            suppress_notify: is_cold,
                        },
                        out,
                    );
                }
                KiroMessageEvent::Blocked { notice, ts } => {
                    if let Some(request) = &notice.request_id {
                        rec.pending_requests.insert(request.clone());
                    }
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase: SessionPhase::Blocked,
                            blocked_reason: Some(notice.kind.label().into()),
                            notice: Some(notice),
                            ev_ts: ts,
                            now_ts,
                            suppress_notify: is_cold,
                        },
                        out,
                    );
                }
                KiroMessageEvent::Resolved { notice, ts } => {
                    if let Some(id) = &notice.request_id {
                        rec.pending_requests.remove(id);
                    }
                    let phase = if rec.pending_requests.is_empty() { SessionPhase::Running } else { rec.session.phase };
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase,
                            blocked_reason: None,
                            notice: Some(notice),
                            ev_ts: ts,
                            now_ts,
                            suppress_notify: is_cold,
                        },
                        out,
                    );
                }
                KiroMessageEvent::Completed { ts } => {
                    rec.pending_requests.clear();
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase: SessionPhase::Completed,
                            blocked_reason: None,
                            notice: None,
                            ev_ts: ts,
                            now_ts,
                            suppress_notify: is_cold,
                        },
                        out,
                    );
                }
                KiroMessageEvent::Aborted { failed, ts } => {
                    rec.pending_requests.clear();
                    apply_phase_update(
                        &mut rec.session,
                        PhaseUpdate {
                            phase: SessionPhase::Aborted,
                            blocked_reason: None,
                            notice: Some(SessionNotice::new(
                                if failed { Kind::Failed } else { Kind::Interrupted },
                                None,
                                None,
                            )),
                            ev_ts: ts,
                            now_ts,
                            suppress_notify: is_cold,
                        },
                        out,
                    );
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

struct PhaseUpdate {
    phase: SessionPhase,
    blocked_reason: Option<String>,
    notice: Option<SessionNotice>,
    ev_ts: i64,
    now_ts: i64,
    suppress_notify: bool,
}

fn apply_phase_update(
    session: &mut AgentSession,
    update: PhaseUpdate,
    out: &mut ScanOutcome,
) {
    let PhaseUpdate {
        phase: new_phase,
        blocked_reason,
        notice,
        ev_ts,
        now_ts,
        suppress_notify,
    } = update;
    let prev_phase = session.phase;
    let prev_stale = session.is_stale_running;
    let prev_updated = session.updated_at_ts;
    let prev_reason = session.blocked_reason.clone();

    session.phase = new_phase;
    session.blocked_reason = if new_phase == SessionPhase::Blocked {
        blocked_reason.or(prev_reason.clone())
    } else {
        None
    };
    session.is_stale_running = false;
    if ev_ts > session.updated_at_ts {
        session.updated_at_ts = ev_ts;
    }

    let phase_changed = session.phase != prev_phase || session.is_stale_running != prev_stale;
    let changed = phase_changed
        || session.updated_at_ts != prev_updated
        || session.blocked_reason != prev_reason;
    if phase_changed {
        out.phase_changed = true;
    }
    if changed {
        out.state_changed = true;
    }

    if suppress_notify {
        return;
    }
    let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
        && now_ts.saturating_sub(ev_ts) <= FRESH_COMPLETE_FALLBACK_SECS;
    let notify_complete = (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
        || fresh_uncertain_complete)
        && new_phase == SessionPhase::Completed;
    let notify_blocked = prev_phase != SessionPhase::Blocked && new_phase == SessionPhase::Blocked;
    if notify_complete || notify_blocked || notice.as_ref().is_some_and(|n| n.has_identity() || new_phase == SessionPhase::Aborted) {
        out.transitions.push(SessionTransition::observe(session, prev_phase, ev_ts, notice));
    }
}

fn read_kiro_session_json(
    path: &Path,
    fallback_id: &str,
    fallback_ts: i64,
) -> Option<(u64, ParsedKiroSessionJson)> {
    let mut file = open_shared_read(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 || len > MAX_SESSION_JSON_BYTES as u64 {
        return None;
    }
    let mut buf = Vec::with_capacity(len as usize);
    file.read_to_end(&mut buf).ok()?;
    let v: Value = serde_json::from_slice(&buf).ok()?;

    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_id)
        .to_string();
    let title = v
        .get("title")
        .or_else(|| v.get("name"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let cwd = v
        .pointer("/workspacePaths/0")
        .or_else(|| v.get("workspacePath"))
        .or_else(|| v.get("cwd"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let last_modified_ts = v
        .get("lastModifiedAt")
        .or_else(|| v.get("updatedAt"))
        .and_then(parse_flexible_timestamp)
        .unwrap_or(fallback_ts);
    let phase = v
        .get("status")
        .and_then(|x| x.as_str())
        .and_then(map_kiro_status);
    let origin = v
        .get("source")
        .or_else(|| v.get("origin"))
        .and_then(|x| x.as_str())
        .map(|s| {
            if s.to_ascii_lowercase().contains("cli") {
                SessionOrigin::Cli
            } else {
                SessionOrigin::Ide
            }
        })
        .unwrap_or(SessionOrigin::Ide);

    Some((
        buf.len() as u64,
        ParsedKiroSessionJson {
            id,
            title,
            cwd,
            last_modified_ts,
            phase,
            origin,
        },
    ))
}

fn map_kiro_status(raw: &str) -> Option<SessionPhase> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "in_progress" | "running" | "active" => Some(SessionPhase::Running),
        "waiting_on_user" | "waiting_for_user" | "pending_interaction" => {
            Some(SessionPhase::Blocked)
        }
        "completed" | "idle" | "done" => Some(SessionPhase::Completed),
        "failed" | "cancelled" | "canceled" | "aborted" => Some(SessionPhase::Aborted),
        _ => None,
    }
}

fn parse_kiro_message_line(line: &str, fallback_ts: i64) -> Option<KiroMessageEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    let payload = v.get("payload").unwrap_or(&v);
    let kind = payload
        .get("type")
        .or_else(|| v.get("type"))
        .and_then(|x| x.as_str())?
        .trim();
    let ts = v
        .get("timestamp")
        .or_else(|| payload.get("timestamp"))
        .or_else(|| v.get("createdAt"))
        .and_then(parse_flexible_timestamp)
        .unwrap_or(fallback_ts);

    let turn = payload.get("turn_id").or_else(|| payload.get("turnId")).and_then(Value::as_str);
    let request = ["interactionId", "interaction_id", "request_id"].into_iter()
        .find_map(|name| payload.get(name).and_then(Value::as_str));
    match kind {
        "turn_start" => Some(KiroMessageEvent::Running { ts }),
        "interaction_resolved" => {
            let notice = SessionNotice::new(Kind::Resolved, turn, request);
            if notice.request_id.is_some() {
                Some(KiroMessageEvent::Resolved { notice, ts })
            } else {
                Some(KiroMessageEvent::Running { ts })
            }
        }
        "pending_interaction" => {
            let interaction = payload.get("interactionType").and_then(Value::as_str).unwrap_or("");
            let notice = if matches!(interaction, "approval" | "permission") {
                SessionNotice::new(Kind::Approval, turn, request)
            } else if payload.get("question").and_then(Value::as_str).is_some() {
                SessionNotice::question(turn, request, payload)
            } else {
                SessionNotice::new(Kind::Waiting, turn, request)
            };
            Some(KiroMessageEvent::Blocked { notice, ts })
        }
        "turn_end" => {
            let stop_reason = payload
                .get("stopReason")
                .or_else(|| payload.get("stop_reason"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            match stop_reason.as_str() {
                "end_turn" | "stop" | "completed" | "" => Some(KiroMessageEvent::Completed { ts }),
                "cancelled" | "canceled" | "error" | "aborted" | "failed" => {
                    Some(KiroMessageEvent::Aborted { failed: matches!(stop_reason.as_str(), "error" | "failed"), ts })
                }
                _ => None,
            }
        }
        "session_event" => {
            let category = payload
                .get("category")
                .or_else(|| v.get("category"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if category == "session_pause" {
                let ctx_status = payload
                    .pointer("/context/status")
                    .or_else(|| v.pointer("/context/status"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if ctx_status == "success" {
                    return Some(KiroMessageEvent::Completed { ts });
                }
                if matches!(ctx_status.as_str(), "cancelled" | "canceled" | "error" | "failed") {
                    return Some(KiroMessageEvent::Aborted { failed: matches!(ctx_status.as_str(), "error" | "failed"), ts });
                }
            }
            None
        }
        _ => None,
    }
}

fn file_fingerprint_tuple(path: &Path) -> Option<(u64, i64, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let (ts, ns) = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
        .unwrap_or((0, 0));
    Some((meta.len(), ts, ns))
}

fn dir_latest_mtime(dir: &Path) -> (i64, u32) {
    let mut best = (0i64, 0u32);
    for candidate in [
        dir.to_path_buf(),
        dir.join("session.json"),
        dir.join("messages.jsonl"),
    ] {
        if let Ok(meta) = std::fs::metadata(&candidate) {
            if let Ok(mod_t) = meta.modified() {
                if let Ok(d) = mod_t.duration_since(UNIX_EPOCH) {
                    let pair = (d.as_secs() as i64, d.subsec_nanos());
                    if pair > best {
                        best = pair;
                    }
                }
            }
        }
    }
    best
}

fn collect_recent_kiro_session_dirs(
    root: &Path,
    cutoff_ts: i64,
    limit: usize,
) -> Vec<(PathBuf, i64)> {
    let mut all: Vec<(PathBuf, i64, u32)> = Vec::new();
    let Ok(ws_entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };

    let mut direct_sess_dirs: Vec<PathBuf> = Vec::new();
    let mut workspace_dirs: Vec<(PathBuf, i64, u32)> = Vec::new();

    for ws in ws_entries.flatten().take(MAX_SESSION_DIRS_TOTAL) {
        let Ok(ft) = ws.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let ws_path = ws.path();
        if ws_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("sess_"))
        {
            direct_sess_dirs.push(ws_path);
        } else {
            let (ts, ns) = ws
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
                .unwrap_or((0, 0));
            workspace_dirs.push((ws_path, ts, ns));
        }
    }

    workspace_dirs.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
    workspace_dirs.truncate(MAX_WORKSPACE_DIRS);

    let mut inspected_sessions = 0usize;
    for sess_path in direct_sess_dirs {
        if inspected_sessions >= MAX_SESSION_DIRS_TOTAL {
            break;
        }
        inspected_sessions += 1;
        let (ts, ns) = dir_latest_mtime(&sess_path);
        if ts >= cutoff_ts {
            all.push((sess_path, ts, ns));
        }
    }

    'ws_loop: for (ws_path, _, _) in workspace_dirs {
        let Ok(sess_entries) = std::fs::read_dir(&ws_path) else {
            continue;
        };
        for sess in sess_entries.flatten() {
            if inspected_sessions >= MAX_SESSION_DIRS_TOTAL {
                break 'ws_loop;
            }
            let Ok(ft) = sess.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            let sess_path = sess.path();
            inspected_sessions += 1;
            let is_sess = sess_path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("sess_"))
                || sess_path.join("session.json").is_file();
            if !is_sess {
                continue;
            }
            let (ts, ns) = dir_latest_mtime(&sess_path);
            if ts >= cutoff_ts {
                all.push((sess_path, ts, ns));
            }
        }
    }

    all.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
    all.truncate(limit);
    all.into_iter().map(|(p, ts, _)| (p, ts)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempKiroDir(PathBuf);
    impl TempKiroDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-kiro-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempKiroDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn kiro_engine_tracks_session_json_and_messages_lifecycle() {
        let dir = TempKiroDir::new("lifecycle");
        let sess_dir = dir.0.join("ws-hash-1").join("sess_1111-2222");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let now = chrono::Utc::now().timestamp();

        std::fs::write(
            sess_dir.join("session.json"),
            format!(
                r#"{{"id":"sess_1111-2222","title":"修复登录态","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{},"status":"in_progress"}}"#,
                now - 10
            ),
        )
        .unwrap();
        std::fs::write(
            sess_dir.join("messages.jsonl"),
            format!(
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"turn_start\"}}}}\n",
                now - 10
            ),
        )
        .unwrap();

        let mut engine = KiroSessionEngine::new();
        let cold = engine.scan_sessions_dir(&dir.0, now, true);
        assert!(cold.transitions.is_empty());
        assert!(engine.root_present());
        let s0 = &engine.sessions_vec()[0];
        assert_eq!(s0.key.provider, AgentProvider::Kiro);
        assert_eq!(s0.title, "修复登录态");
        assert_eq!(s0.project_name, "pawkit");
        assert_eq!(s0.phase, SessionPhase::Running);

        // pending_interaction -> Blocked
        {
            let mut f = OpenOptions::new()
                .append(true)
                .open(sess_dir.join("messages.jsonl"))
                .unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"pending_interaction\",\"interaction_id\":\"kiro-request\",\"question\":\"是否覆盖配置？\"}}}}",
                now + 2
            )
            .unwrap();
        }
        let blk = engine.scan_sessions_dir(&dir.0, now + 2, false);
        assert_eq!(blk.transitions.len(), 1);
        assert_eq!(blk.transitions[0].to, SessionPhase::Blocked);
        assert_eq!(blk.transitions[0].notice.as_ref().unwrap().text.as_deref(), Some("是否覆盖配置？"));

        // interaction_resolved -> Running（不发通知）
        {
            let mut f = OpenOptions::new()
                .append(true)
                .open(sess_dir.join("messages.jsonl"))
                .unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"interaction_resolved\"}}}}",
                now + 4
            )
            .unwrap();
        }
        let res = engine.scan_sessions_dir(&dir.0, now + 4, false);
        assert!(res.transitions.is_empty());
        assert_eq!(engine.sessions_vec()[0].phase, SessionPhase::Running);

        // turn_end (end_turn) -> Completed 提醒
        {
            let mut f = OpenOptions::new()
                .append(true)
                .open(sess_dir.join("messages.jsonl"))
                .unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"turn_end\",\"stopReason\":\"end_turn\"}}}}",
                now + 6
            )
            .unwrap();
        }
        let done = engine.scan_sessions_dir(&dir.0, now + 6, false);
        assert_eq!(done.transitions.len(), 1);
        assert_eq!(done.transitions[0].to, SessionPhase::Completed);

        // cancelled -> Aborted（绝不发完成提醒）
        let sess_cancel = dir.0.join("ws-hash-1").join("sess_cancel-1");
        std::fs::create_dir_all(&sess_cancel).unwrap();
        std::fs::write(
            sess_cancel.join("session.json"),
            format!(
                r#"{{"id":"sess_cancel-1","title":"取消任务","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{},"status":"failed"}}"#,
                now + 8
            ),
        )
        .unwrap();
        let failed = engine.scan_sessions_dir(&dir.0, now + 8, false);
        assert!(failed.transitions.is_empty());
        let fc = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "sess_cancel-1")
            .unwrap();
        assert_eq!(fc.phase, SessionPhase::Aborted);

        // session_pause success -> Completed
        let sess_pause = dir.0.join("ws-hash-1").join("sess_pause-1");
        std::fs::create_dir_all(&sess_pause).unwrap();
        std::fs::write(
            sess_pause.join("messages.jsonl"),
            format!(
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"turn_start\"}}}}\n\
                 {{\"timestamp\":{},\"payload\":{{\"type\":\"session_event\",\"category\":\"session_pause\",\"context\":{{\"status\":\"success\"}}}}}}\n",
                now + 9,
                now + 10
            ),
        )
        .unwrap();
        let pause_out = engine.scan_sessions_dir(&dir.0, now + 10, false);
        assert_eq!(pause_out.transitions.len(), 1);
        assert_eq!(pause_out.transitions[0].to, SessionPhase::Completed);

        // 超时静默降级：Running 超过 STALE_RUNNING_SECS 降为 Uncertain (is_stale_running)
        let sess_stale = dir.0.join("ws-hash-1").join("sess_stale-1");
        std::fs::create_dir_all(&sess_stale).unwrap();
        std::fs::write(
            sess_stale.join("session.json"),
            format!(
                r#"{{"id":"sess_stale-1","title":"长任务","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{},"status":"in_progress"}}"#,
                now + 12
            ),
        )
        .unwrap();
        let _ = engine.scan_sessions_dir(&dir.0, now + 12, false);
        assert!(engine.tick_stale(now + 12 + STALE_RUNNING_SECS + 5));
        let st = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "sess_stale-1")
            .unwrap();
        assert_eq!(st.phase, SessionPhase::Uncertain);
        assert!(st.is_stale_running);
    }

    #[test]
    fn kiro_skips_empty_placeholder_sessions_and_caps_directory_scan_work() {
        let dir = TempKiroDir::new("placeholders-and-caps");
        let now = chrono::Utc::now().timestamp();

        // 1. Placeholder with "New Session" title and no messages.jsonl -> skipped
        let ph_new = dir.0.join("ws-1").join("sess_placeholder_new");
        std::fs::create_dir_all(&ph_new).unwrap();
        std::fs::write(
            ph_new.join("session.json"),
            format!(
                r#"{{"id":"sess_placeholder_new","title":"New Session","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{},"status":"idle"}}"#,
                now - 5
            ),
        )
        .unwrap();

        // 2. Placeholder with missing status (phase == None) and no messages.jsonl -> skipped
        let ph_none = dir.0.join("ws-1").join("sess_placeholder_none");
        std::fs::create_dir_all(&ph_none).unwrap();
        std::fs::write(
            ph_none.join("session.json"),
            format!(
                r#"{{"id":"sess_placeholder_none","title":"草稿","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{}}}"#,
                now - 4
            ),
        )
        .unwrap();

        let mut engine = KiroSessionEngine::new();
        let _ = engine.scan_sessions_dir(&dir.0, now, true);
        assert!(
            engine.sessions_vec().is_empty(),
            "empty placeholder sessions without messages.jsonl must be ignored"
        );

        // Once messages.jsonl appears for ph_new, it hydrates cwd from session.json and tracks normally!
        std::fs::write(
            ph_new.join("messages.jsonl"),
            format!(
                "{{\"timestamp\":{},\"payload\":{{\"type\":\"turn_start\"}}}}\n",
                now + 1
            ),
        )
        .unwrap();
        let _ = engine.scan_sessions_dir(&dir.0, now + 1, false);
        let sessions = engine.sessions_vec();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].key.thread_id, "sess_placeholder_new");
        assert_eq!(sessions[0].project_name, "pawkit");
        assert_eq!(sessions[0].phase, SessionPhase::Running);

        // 3. Large directory tree stays bounded by MAX_WORKSPACE_DIRS and MAX_SESSION_DIRS_TOTAL
        let big = TempKiroDir::new("bounded-tree");
        for w in 0..(MAX_WORKSPACE_DIRS + 16) {
            let ws = big.0.join(format!("ws-{w:03}"));
            for s in 0..5 {
                let sd = ws.join(format!("sess_{w:03}_{s:02}"));
                std::fs::create_dir_all(&sd).unwrap();
            }
        }
        let discovered = collect_recent_kiro_session_dirs(&big.0, 0, MAX_SESSION_DIRS_TOTAL + 100);
        assert!(
            discovered.len() <= MAX_SESSION_DIRS_TOTAL,
            "discovered dirs {} must not exceed MAX_SESSION_DIRS_TOTAL ({MAX_SESSION_DIRS_TOTAL})",
            discovered.len()
        );
    }
}
