//! Codex 会话状态机核心引擎（`CodexSessionEngine` 与 `SessionRecord`）。

use super::cache::{PersistedFileKind, PersistedIndexEntry};
use super::parser::{
    collect_recent_rollout_files, parse_rollout_event_line, parse_session_index_line,
    parse_session_meta_line, sanitize_user_prompt, truncate_reason, ParsedRolloutEvent,
    ParsedSessionMeta, ROLLOUT_EVENT_NEEDLES,
};
use super::{COMPLETED_RECENT_SECS, STALE_RUNNING_SECS, WPN_BLOCKED_TTL_SECS};
use crate::model::{
    build_deep_link_uri, project_name_from_cwd, validate_thread_id, AgentProvider, AgentSession,
    AgentSessionSnapshot, AiSessionsConfig, PhaseSource, SessionHookEvent, SessionHookKind,
    SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use crate::notice::{SessionNotice, SessionNoticeKind as NoticeKind};
use pawkit_core::jsonl_tail::{
    read_file_fingerprint, read_first_line, tail_jsonl_incremental, TailCursor, TailOptions,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

const SESSION_META_MAX_BYTES: usize = 512 * 1024;
pub(super) const COLD_TAIL_WINDOW_BYTES: u64 = 1024 * 1024;
const MAX_ROLLOUT_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_INDEX_LINE_BYTES: usize = 256 * 1024;
pub(super) const ROLLOUT_LOOKBACK_SECS: i64 = 7 * 86_400;
const MAX_TRACKED_ROLLOUT_FILES: usize = 512;
pub(super) const MAX_RETAINED_SESSIONS: usize = 128;
pub(super) const MAX_EXTRA_INDEX_ENTRIES: usize = 512;
pub(super) const MAX_CLOSED_TURNS: usize = 32;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;

#[derive(Clone, Debug, Default)]
pub struct ScanOutcome {
    pub transitions: Vec<SessionTransition>,
    pub state_changed: bool,
    pub phase_changed: bool,
    pub bytes_read: u64,
}

#[derive(Clone, Debug)]
pub(super) struct SessionRecord {
    pub(super) session: AgentSession,
    pub(super) closed_turns: VecDeque<String>,
    pub(super) closed_turn_set: HashSet<String>,
    pub(super) hook_turn_id: Option<String>,
    pub(super) hook_ts: i64,
    pub(super) has_explicit_title: bool,
    pub(super) pending_requests: HashMap<String, Option<String>>,
}

impl SessionRecord {
    fn new(
        key: SessionKey,
        origin: SessionOrigin,
        cwd: Option<String>,
        started_at_ts: i64,
    ) -> Self {
        let project_name = project_name_from_cwd(cwd.as_deref());
        let title = fallback_session_title(&key, &project_name);
        let can_jump = build_deep_link_uri(&key).is_some();
        Self {
            session: AgentSession {
                key,
                origin,
                title,
                cwd,
                project_name,
                phase: SessionPhase::Uncertain,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: None,
                started_at_ts,
                updated_at_ts: started_at_ts,
                can_jump,
                is_stale_running: false,
            },
            closed_turns: VecDeque::new(),
            closed_turn_set: HashSet::new(),
            hook_turn_id: None,
            hook_ts: 0,
            has_explicit_title: false,
            pending_requests: HashMap::new(),
        }
    }

    fn record_closed_turn(&mut self, turn_id: &str) {
        if self.closed_turn_set.contains(turn_id) {
            return;
        }
        if self.closed_turns.len() >= MAX_CLOSED_TURNS {
            if let Some(oldest) = self.closed_turns.pop_front() {
                self.closed_turn_set.remove(&oldest);
            }
        }
        let owned = turn_id.to_string();
        self.closed_turns.push_back(owned.clone());
        self.closed_turn_set.insert(owned);
    }

    fn apply_title_from_index(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let clean = if trimmed.contains("<environment_context>")
            || trimmed.contains("<permissions instructions>")
            || trimmed.contains("<skills_instructions>")
            || trimmed.contains("## My request for Codex:")
            || trimmed
                .to_ascii_lowercase()
                .starts_with("# agents.md instructions")
        {
            let s = sanitize_user_prompt(trimmed);
            if s.is_empty() {
                trimmed.to_string()
            } else {
                truncate_reason(&s, 64)
            }
        } else {
            trimmed.to_string()
        };
        if self.session.title != clean || !self.has_explicit_title {
            self.session.title = clean;
            self.has_explicit_title = true;
            return true;
        }
        false
    }

    fn apply_title_from_prompt(&mut self, raw_prompt: &str) -> bool {
        if self.has_explicit_title {
            return false;
        }
        let clean = truncate_reason(&sanitize_user_prompt(raw_prompt), 48);
        if clean.is_empty() {
            return false;
        }
        if self.session.title != clean {
            self.session.title = clean;
            return true;
        }
        false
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
        if !self.has_explicit_title {
            let fallback = fallback_session_title(&self.session.key, &proj);
            if self.session.title != fallback {
                self.session.title = fallback;
                changed = true;
            }
        }
        changed
    }

    fn hook_owns_turn(&self, rollout_turn_id: Option<&str>, ev_ts: i64) -> bool {
        if self.session.phase_source != PhaseSource::Hook {
            return false;
        }
        match (rollout_turn_id, self.hook_turn_id.as_deref()) {
            (Some(rt), Some(ht)) => rt == ht,
            (None, Some(_)) => ev_ts <= self.hook_ts.saturating_add(5),
            (Some(rt), None) => self.session.active_turn_id.as_deref() == Some(rt),
            (None, None) => ev_ts <= self.hook_ts.saturating_add(5),
        }
    }

    fn remember_request(&mut self, notice: &SessionNotice) {
        if let Some(request) = &notice.request_id {
            if self.pending_requests.len() < MAX_CLOSED_TURNS {
                self.pending_requests.insert(request.clone(), notice.turn_id.clone());
            }
        }
    }

    fn resolve_request(&mut self, notice: &SessionNotice, at: i64) -> bool {
        let Some(request) = &notice.request_id else { return false; };
        let matches = self.pending_requests.get(request).is_some_and(|pending_turn| {
            pending_turn.as_deref().zip(notice.turn_id.as_deref()).is_none_or(|(a, b)| a == b)
        });
        if !matches {
            return false;
        }
        self.pending_requests.remove(request);
        if self.pending_requests.is_empty() && self.session.phase == SessionPhase::Blocked {
            self.session.phase = SessionPhase::Running;
            self.session.blocked_reason = None;
            self.session.updated_at_ts = self.session.updated_at_ts.max(at);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct RolloutFileState {
    pub(super) kind: PersistedFileKind,
    pub(super) cursor: TailCursor,
}

/// 实例级 Codex 本地会话状态追踪引擎（无全局静态变量，可完全 Hermetic 单测）。
#[derive(Default)]
pub struct CodexSessionEngine {
    pub(super) sessions: HashMap<SessionKey, SessionRecord>,
    pub(super) index_cursor: TailCursor,
    pub(super) index_entries: HashMap<String, PersistedIndexEntry>,
    pub(super) file_states: HashMap<PathBuf, RolloutFileState>,
    codex_root_present: bool,
    last_scan_ts: Option<i64>,
    last_error: Option<String>,
    next_hook_turn: u64,
}

impl CodexSessionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub(super) fn cap_sessions_and_index(&mut self) -> bool {
        let mut changed = false;
        if self.sessions.len() > MAX_RETAINED_SESSIONS {
            let mut ranked: Vec<(u8, i64, SessionKey)> = self
                .sessions
                .iter()
                .map(|(k, rec)| {
                    let priority = match rec.session.phase {
                        SessionPhase::Blocked => 0u8,
                        SessionPhase::Running => 1u8,
                        _ => 2u8,
                    };
                    (priority, rec.session.updated_at_ts, k.clone())
                })
                .collect();
            ranked.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| a.2.thread_id.cmp(&b.2.thread_id))
            });
            for (_, _, evict_key) in ranked.into_iter().skip(MAX_RETAINED_SESSIONS) {
                self.sessions.remove(&evict_key);
            }
            changed = true;
        }

        let session_thread_ids: HashSet<String> = self
            .sessions
            .keys()
            .map(|k| k.thread_id.clone())
            .collect();
        let extra_count = self
            .index_entries
            .keys()
            .filter(|id| !session_thread_ids.contains(*id))
            .count();
        if extra_count > MAX_EXTRA_INDEX_ENTRIES {
            let mut extras: Vec<(i64, String)> = self
                .index_entries
                .iter()
                .filter(|(id, _)| !session_thread_ids.contains(*id))
                .map(|(id, entry)| (entry.updated_at_ts, id.clone()))
                .collect();
            extras.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            for (_, evict_id) in extras.into_iter().skip(MAX_EXTRA_INDEX_ENTRIES) {
                self.index_entries.remove(&evict_id);
            }
            changed = true;
        }
        changed
    }

    pub(super) fn prune_bounded(&mut self, now_ts: i64) -> bool {
        let cutoff_ts = now_ts.saturating_sub(ROLLOUT_LOOKBACK_SECS);
        let before_sessions = self.sessions.len();
        self.sessions.retain(|_, rec| {
            if rec.session.key.thread_id.starts_with("wpn-")
                && rec.session.phase == SessionPhase::Blocked
            {
                return now_ts.saturating_sub(rec.session.updated_at_ts) <= WPN_BLOCKED_TTL_SECS;
            }
            matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked)
                || rec.session.updated_at_ts >= cutoff_ts
        });
        let aged_out = self.sessions.len() != before_sessions;
        aged_out | self.cap_sessions_and_index()
    }

    pub fn scan_codex_root(
        &mut self,
        codex_root: &Path,
        now_ts: i64,
        is_cold: bool,
    ) -> ScanOutcome {
        let mut out = ScanOutcome::default();
        self.last_scan_ts = Some(now_ts);

        if !codex_root.is_dir() {
            if self.codex_root_present {
                self.codex_root_present = false;
                out.state_changed = true;
            }
            self.last_error = None;
            return out;
        }
        if !self.codex_root_present {
            self.codex_root_present = true;
            out.state_changed = true;
        }
        self.last_error = None;

        // 1. 增量读取 session_index.jsonl 维护会话重命名标题映射（绝不改动 SessionKey）
        let index_path = codex_root.join("session_index.jsonl");
        if index_path.is_file() {
            let index_opts = TailOptions {
                max_line_bytes: MAX_INDEX_LINE_BYTES,
                cold_tail_window_bytes: None,
                emit_unterminated_eof: true,
            };
            let mut batch: Vec<(String, String, i64)> = Vec::new();
            match tail_jsonl_incremental(
                &index_path,
                &mut self.index_cursor,
                index_opts,
                &[],
                |line| {
                    if let Some(parsed) = parse_session_index_line(line) {
                        batch.push(parsed);
                    }
                },
            ) {
                Ok(tail_out) => {
                    out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
                    if tail_out.reset_occurred {
                        self.index_entries.clear();
                        out.state_changed = true;
                    }
                    for (id, name, updated_ts) in batch {
                        let entry = self.index_entries.entry(id.clone()).or_default();
                        if !name.is_empty() && entry.thread_name != name {
                            entry.thread_name = name.clone();
                            out.state_changed = true;
                        }
                        if updated_ts > entry.updated_at_ts {
                            entry.updated_at_ts = updated_ts;
                        }
                        let key = SessionKey::new(AgentProvider::Codex, id);
                        if let Some(rec) = self.sessions.get_mut(&key) {
                            if rec.apply_title_from_index(&name) {
                                out.state_changed = true;
                            }
                        }
                    }
                }
                Err(err) => {
                    self.last_error = Some(format!("读取 session_index.jsonl 失败: {err}"));
                }
            }
        }

        // 2. 扫描 <codex_root>/sessions 下近 7 天内最新 48 个 rollout-*.jsonl
        let sessions_dir = codex_root.join("sessions");
        let cutoff_ts = now_ts.saturating_sub(ROLLOUT_LOOKBACK_SECS);
        let discovered = if sessions_dir.is_dir() {
            collect_recent_rollout_files(&sessions_dir, cutoff_ts, MAX_TRACKED_ROLLOUT_FILES)
        } else {
            Vec::new()
        };

        let active_paths: HashSet<&PathBuf> = discovered.iter().map(|(p, _)| p).collect();
        let before_files = self.file_states.len();
        self.file_states.retain(|p, _| active_paths.contains(p));
        if self.file_states.len() != before_files {
            out.state_changed = true;
        }

        // 按修改时间正序处理，让最新文件事件自然覆盖早期状态
        for (path, mtime_ts) in discovered.into_iter().rev() {
            self.process_rollout_file(&path, mtime_ts, now_ts, is_cold, &mut out);
        }

        // 3. 应用超时静默降级与有界淘汰
        if self.tick_stale(now_ts) {
            out.state_changed = true;
            out.phase_changed = true;
        }
        if self.prune_bounded(now_ts) {
            out.state_changed = true;
        }

        out
    }

    fn process_rollout_file(
        &mut self,
        path: &Path,
        mtime_ts: i64,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        // 检查是否已有状态；若尚未加载过 session_meta，先只读首行
        if !self.file_states.contains_key(path) {
            let Some(meta) = self.bootstrap_rollout_meta(path, mtime_ts) else {
                return;
            };
            if meta.is_subagent {
                let fp = read_file_fingerprint(path).unwrap_or_default();
                self.file_states.insert(
                    path.to_path_buf(),
                    RolloutFileState {
                        kind: PersistedFileKind::IgnoredSubagent,
                        cursor: TailCursor {
                            file_len: fp.file_len,
                            mtime_ts: fp.mtime_ts,
                            mtime_nanos: fp.mtime_nanos,
                            head_hash: fp.head_hash,
                            committed_offset: fp.file_len,
                        },
                    },
                );
                out.state_changed = true;
                return;
            }
            let Some(thread_id) = meta.thread_id.filter(|id| validate_thread_id(id)) else {
                return;
            };
            let key = SessionKey::new(AgentProvider::Codex, thread_id);
            self.ensure_session_from_meta(&key, meta.origin, meta.cwd.as_deref(), meta.started_at_ts);
            self.file_states.insert(
                path.to_path_buf(),
                RolloutFileState {
                    kind: PersistedFileKind::Tracked {
                        key,
                        origin: meta.origin,
                        cwd: meta.cwd,
                        started_at_ts: meta.started_at_ts,
                    },
                    cursor: TailCursor::default(),
                },
            );
            out.state_changed = true;
        }

        // 若已知是 IgnoredSubagent，绝不尾随读取其正文
        let kind = match self.file_states.get(path) {
            Some(st) => st.kind.clone(),
            None => return,
        };
        let (mut key, mut origin, mut cwd, mut started_at_ts) = match kind {
            PersistedFileKind::IgnoredSubagent => return,
            PersistedFileKind::Tracked {
                key,
                origin,
                cwd,
                started_at_ts,
            } => (key, origin, cwd, started_at_ts),
        };

        let tail_opts = TailOptions {
            max_line_bytes: MAX_ROLLOUT_LINE_BYTES,
            cold_tail_window_bytes: Some(COLD_TAIL_WINDOW_BYTES),
            emit_unterminated_eof: false,
        };
        let mut raw_events: Vec<ParsedRolloutEvent> = Vec::new();
        let tail_res = {
            let Some(st) = self.file_states.get_mut(path) else {
                return;
            };
            tail_jsonl_incremental(
                path,
                &mut st.cursor,
                tail_opts,
                &ROLLOUT_EVENT_NEEDLES,
                |line| {
                    if let Some(ev) = parse_rollout_event_line(line, mtime_ts) {
                        raw_events.push(ev);
                    }
                },
            )
        };

        let tail_out = match tail_res {
            Ok(o) => o,
            Err(_) => return,
        };
        out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);

        // 文件若发生截断或替换重置，重新解析首行 session_meta 以防同一路径换成了新会话或子代理
        if tail_out.reset_occurred {
            out.state_changed = true;
            if let Some(meta) = self.bootstrap_rollout_meta(path, mtime_ts) {
                if meta.is_subagent {
                    if let Some(st) = self.file_states.get_mut(path) {
                        st.kind = PersistedFileKind::IgnoredSubagent;
                    }
                    return;
                }
                if let Some(tid) = meta.thread_id.filter(|id| validate_thread_id(id)) {
                    key = SessionKey::new(AgentProvider::Codex, tid);
                    origin = meta.origin;
                    cwd = meta.cwd;
                    started_at_ts = meta.started_at_ts;
                    if let Some(st) = self.file_states.get_mut(path) {
                        st.kind = PersistedFileKind::Tracked {
                            key: key.clone(),
                            origin,
                            cwd: cwd.clone(),
                            started_at_ts,
                        };
                    }
                }
            }
        }

        // 确保会话记录存在并同步 session_index 标题
        self.ensure_session_from_meta(&key, origin, cwd.as_deref(), started_at_ts);

        if tail_out.bytes_read > 0 && !raw_events.is_empty() {
            out.state_changed = true;
        }

        for ev in raw_events {
            let (transition, phase_changed, changed) =
                self.apply_rollout_event(&key, ev, now_ts, is_cold);
            if changed {
                out.state_changed = true;
            }
            if phase_changed {
                out.phase_changed = true;
            }
            if let Some(tr) = transition {
                out.transitions.push(tr);
            }
        }
    }

    fn bootstrap_rollout_meta(&self, path: &Path, fallback_ts: i64) -> Option<ParsedSessionMeta> {
        let first_line = read_first_line(path, SESSION_META_MAX_BYTES).ok()??;
        parse_session_meta_line(&first_line, fallback_ts)
    }

    fn ensure_session_from_meta(
        &mut self,
        key: &SessionKey,
        origin: SessionOrigin,
        cwd: Option<&str>,
        started_at_ts: i64,
    ) {
        let index_title = self
            .index_entries
            .get(&key.thread_id)
            .map(|e| e.thread_name.clone())
            .filter(|s| !s.trim().is_empty());

        let rec = self.sessions.entry(key.clone()).or_insert_with(|| {
            SessionRecord::new(key.clone(), origin, cwd.map(str::to_string), started_at_ts)
        });
        if rec.session.origin == SessionOrigin::Unknown && origin != SessionOrigin::Unknown {
            rec.session.origin = origin;
        }
        if started_at_ts > 0 && (rec.session.started_at_ts == 0 || started_at_ts < rec.session.started_at_ts) {
            rec.session.started_at_ts = started_at_ts;
        }
        rec.apply_cwd(cwd);
        if let Some(title) = index_title {
            rec.apply_title_from_index(&title);
        }
    }

    fn apply_rollout_event(
        &mut self,
        key: &SessionKey,
        ev: ParsedRolloutEvent,
        fallback_ts: i64,
        is_cold: bool,
    ) -> (Option<SessionTransition>, bool, bool) {
        let Some(rec) = self.sessions.get_mut(key) else {
            return (None, false, false);
        };

        let (ev_turn_id, ev_ts) = match &ev {
            ParsedRolloutEvent::TurnStarted { turn_id, ts }
            | ParsedRolloutEvent::Blocked { turn_id, ts, .. }
            | ParsedRolloutEvent::TurnComplete { turn_id, ts, .. }
            | ParsedRolloutEvent::TurnAborted { turn_id, ts, .. }
            | ParsedRolloutEvent::RequestResolved { turn_id, ts, .. }
            | ParsedRolloutEvent::Activity { turn_id, ts, .. } => (turn_id.as_deref(), *ts),
        };
        let ts = if ev_ts > 0 { ev_ts } else { fallback_ts };
        if let ParsedRolloutEvent::RequestResolved { notice, explicit, .. } = &ev {
            let prev = rec.session.phase;
            let tracked = notice.request_id.as_ref().is_some_and(|id| rec.pending_requests.contains_key(id));
            let changed = rec.resolve_request(notice, ts);
            let transition = (!is_cold && (*explicit || tracked))
                .then(|| notice_transition(&rec.session, prev, ts, Some(notice.clone())));
            return (transition, changed, changed);
        }

        // 同 `(SessionKey, turn_id)` 下 Hook 权威严格高于 Rollout；
        // 但全新的 `TurnStarted`（新 `turn_id` 且未关闭）可正常开启新一轮。
        let is_new_turn_start = matches!(&ev, ParsedRolloutEvent::TurnStarted { turn_id: Some(tid), .. }
            if rec.hook_turn_id.as_deref() != Some(tid.as_str())
                && !rec.closed_turn_set.contains(tid));

        let rollout_question = matches!(&ev, ParsedRolloutEvent::Blocked { notice, .. } if notice.has_identity())
            && matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked)
            && ev_turn_id.is_none_or(|id| Some(id) == rec.session.active_turn_id.as_deref());
        let closes_running = matches!(&ev, ParsedRolloutEvent::TurnComplete { .. } | ParsedRolloutEvent::TurnAborted { .. })
            && matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked)
            && ev_turn_id.is_some()
            && ev_turn_id == rec.session.active_turn_id.as_deref();
        if !is_new_turn_start && !rollout_question && !closes_running && rec.hook_owns_turn(ev_turn_id, ts) {
            let update = match &ev {
                ParsedRolloutEvent::TurnComplete { notice, .. } if ev_turn_id.is_some()
                    && ev_turn_id == rec.hook_turn_id.as_deref() && rec.session.phase == SessionPhase::Completed => {
                        let mut notice = notice.clone();
                        notice.update_only = true;
                        Some(notice)
                }
                _ => None,
            };
            let transition = update.filter(|_| !is_cold).map(|notice| {
                notice_transition(&rec.session, rec.session.phase, ts, Some(notice))
            });
            return (transition, false, false);
        }

        let prev_title = rec.session.title.clone();
        let prev_phase = rec.session.phase;
        let prev_updated = rec.session.updated_at_ts;
        let prev_reason = rec.session.blocked_reason.clone();
        let prev_stale = rec.session.is_stale_running;
        let mut already_closed_turn = false;
        let mut received_notice = None;

        match ev {
            ParsedRolloutEvent::TurnStarted { turn_id, .. } => {
                if let Some(tid) = turn_id {
                    if rec.closed_turn_set.contains(&tid) {
                        return (None, false, false);
                    }
                    if rec.session.active_turn_id.as_deref() == Some(tid.as_str())
                        && rec.session.phase == SessionPhase::Blocked
                    {
                        if ts > rec.session.updated_at_ts {
                            rec.session.updated_at_ts = ts;
                        }
                        return (None, false, rec.session.updated_at_ts != prev_updated);
                    }
                    if rec.session.active_turn_id.as_deref() != Some(tid.as_str()) && ts < prev_updated {
                        return (None, false, false);
                    }
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Running;
                rec.pending_requests.clear();
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                rec.hook_turn_id = None;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::Blocked {
                turn_id, reason, mut notice, ..
            } => {
                if let Some(tid) = turn_id {
                    if rec.closed_turn_set.contains(&tid) {
                        return (None, false, false);
                    }
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            return (None, false, false);
                        }
                    } else {
                        rec.session.active_turn_id = Some(tid);
                    }
                }
                if notice.turn_id.is_none() && notice.request_id.is_some() {
                    notice.turn_id.clone_from(&rec.session.active_turn_id);
                }
                rec.session.phase = SessionPhase::Blocked;
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = Some(reason);
                rec.remember_request(&notice);
                received_notice = Some(notice);
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::TurnComplete { turn_id, mut notice, .. } => {
                if let Some(tid) = turn_id {
                    already_closed_turn = rec.closed_turn_set.contains(&tid);
                    rec.record_closed_turn(&tid);
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            // 迟到的旧轮完成事件绝不能误关当前活跃新轮！
                            notice.update_only = true;
                            let fill = !is_cold && notice.text.is_some();
                            return (fill.then(|| notice_transition(&rec.session, prev_phase, ts, Some(notice))), false, false);
                        }
                    }
                    rec.session.active_turn_id = None;
                } else {
                    rec.session.active_turn_id = None;
                }
                rec.session.phase = SessionPhase::Completed;
                rec.pending_requests.clear();
                notice.update_only = already_closed_turn;
                received_notice = Some(notice);
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::TurnAborted { turn_id, failed, .. } => {
                if let Some(tid) = turn_id.as_deref() {
                    if rec.closed_turn_set.contains(tid) {
                        return (None, false, false);
                    }
                    rec.record_closed_turn(tid);
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            return (None, false, false);
                        }
                    }
                    rec.session.active_turn_id = None;
                } else {
                    rec.session.active_turn_id = None;
                }
                received_notice = Some(SessionNotice::new(
                    if failed { NoticeKind::Failed } else { NoticeKind::Interrupted },
                    turn_id.as_deref(), None,
                ));
                rec.session.phase = SessionPhase::Aborted;
                rec.pending_requests.clear();
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::RequestResolved { .. } => unreachable!(),
            ParsedRolloutEvent::Activity {
                turn_id,
                title_hint,
                ..
            } => {
                if let Some(prompt_raw) = title_hint.as_deref() {
                    rec.apply_title_from_prompt(prompt_raw);
                }
                // 非终态活动事件：绝不把 Completed / Aborted 误改回 Running；
                // 在 live 模式下，若因冷启动窗口未覆盖 task_started 或静默超时处于 Uncertain，
                // 只要收到未关闭轮次的实时活动（item_completed / token_count 等），立即恢复为 Running。
                if rec.session.phase == SessionPhase::Uncertain && !is_cold {
                    let turn_is_closed = turn_id
                        .as_deref()
                        .is_some_and(|tid| rec.closed_turn_set.contains(tid));
                    let can_promote = if rec.session.is_stale_running {
                        match (turn_id.as_deref(), rec.session.active_turn_id.as_deref()) {
                            (Some(tid), Some(active)) => tid == active || !turn_is_closed,
                            (None, Some(_)) => true,
                            (Some(_), None) => !turn_is_closed,
                            (None, None) => false,
                        }
                    } else {
                        turn_id.is_some() && !turn_is_closed
                    };
                    if can_promote && ts >= rec.session.updated_at_ts {
                        if let Some(tid) = turn_id {
                            rec.session.active_turn_id = Some(tid);
                        }
                        rec.session.phase = SessionPhase::Running;
                        rec.session.phase_source = PhaseSource::Rollout;
                        rec.session.is_stale_running = false;
                        rec.session.updated_at_ts = ts;
                    }
                } else if matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked)
                    && ts > rec.session.updated_at_ts
                {
                    rec.session.updated_at_ts = ts;
                }
            }
        }

        let new_phase = rec.session.phase;
        let phase_changed = new_phase != prev_phase || rec.session.is_stale_running != prev_stale;
        let changed = phase_changed
            || rec.session.updated_at_ts != prev_updated
            || rec.session.blocked_reason != prev_reason
            || rec.session.title != prev_title;
        let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
            && !already_closed_turn
            && fallback_ts.saturating_sub(ts) <= FRESH_COMPLETE_FALLBACK_SECS;
        let transition = build_transition_if_notifiable(
            &rec.session,
            prev_phase,
            ts,
            is_cold,
            fresh_uncertain_complete,
            received_notice,
        );
        (transition, phase_changed, changed)
    }

    /// 接入外部显式 Hook 事件（校验 `thread_id` 后应用，权威高于同 `(SessionKey, turn_id)` 的本地日志推断）。
    pub fn apply_hook_event(
        &mut self,
        ev: SessionHookEvent,
        is_cold: bool,
    ) -> Option<SessionTransition> {
        self.apply_hook_event_detailed(ev, is_cold).0
    }

    pub(crate) fn apply_hook_event_detailed(
        &mut self,
        mut ev: SessionHookEvent,
        is_cold: bool,
    ) -> (Option<SessionTransition>, bool, bool) {
        if !validate_thread_id(&ev.key.thread_id) {
            return (None, false, false);
        }
        let ts = ev.timestamp_ts;
        if matches!(ev.kind, SessionHookKind::RequestResolved | SessionHookKind::ApplicationNotice) {
            if let Some((record, notice)) = self.sessions.get_mut(&ev.key).zip(ev.notice.as_ref()) {
                if ev.kind == SessionHookKind::RequestResolved {
                    let prev = record.session.phase;
                    let changed = record.resolve_request(notice, ts);
                    let transition = (!is_cold).then(|| notice_transition(&record.session, prev, ts, Some(notice.clone())));
                    return (transition, changed, changed);
                }
            }
            let notice = ev.notice.or_else(|| {
                let kind = match ev.kind {
                    SessionHookKind::TurnComplete => NoticeKind::Completed,
                    SessionHookKind::TurnAborted => NoticeKind::Interrupted,
                    SessionHookKind::ApprovalRequired | SessionHookKind::QuestionPending => NoticeKind::Waiting,
                    SessionHookKind::ApplicationNotice => NoticeKind::Application,
                    _ => return None,
                };
                Some(SessionNotice::new(kind, ev.turn_id.as_deref(), None))
            });
            let transition = notice.filter(|_| !is_cold).map(|notice| SessionTransition {
                key: ev.key,
                title: ev.title.unwrap_or_default(),
                project_name: String::new(),
                from: SessionPhase::Uncertain,
                to: SessionPhase::Uncertain,
                reason: None,
                notice: Some(notice),
                timestamp_ts: ts,
            });
            return (transition, false, false);
        }
        let rec = self.sessions.entry(ev.key.clone()).or_insert_with(|| {
            SessionRecord::new(ev.key.clone(), SessionOrigin::Unknown, ev.cwd.clone(), ts)
        });
        if ev.key.provider == AgentProvider::GeminiCli && ev.turn_id.is_none() {
            if ev.kind == SessionHookKind::TurnStarted {
                self.next_hook_turn = self.next_hook_turn.wrapping_add(1);
                ev.turn_id = Some(format!("gemini-local-{}-{}", ts, self.next_hook_turn));
            } else if let Some(active) = rec.session.active_turn_id.as_ref()
                .filter(|id| id.starts_with("gemini-local-")) {
                ev.turn_id = Some(active.clone());
            }
        }

        let mut changed = false;
        if rec.apply_cwd(ev.cwd.as_deref()) {
            changed = true;
        }
        if let Some(title) = ev.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !rec.has_explicit_title || rec.session.title != title {
                rec.session.title = title.to_string();
                rec.has_explicit_title = true;
                changed = true;
            }
        }

        // 若该 Hook 针对的是已关闭旧轮，按平台区分轮次匹配策略：
        // - Codex 拥有同源 turn_id，严格拦截迟到的旧轮完成事件误关新轮；
        // - 非 Codex 平台（如 Cursor beforeSubmitPrompt=gen-1 vs stop=gen-2、Gemini CLI BeforeAgent vs AfterAgent、WPN Toast）
        //   开始与结束的 turn_id 可能不同，仅在 tid 已存在于 closed_turns 时拒绝，接受后同时关闭原 active_turn_id 与 tid。
        if let Some(tid) = ev.turn_id.as_deref() {
            let already_closed =
                rec.closed_turn_set.contains(tid) || rec.closed_turns.iter().any(|t| t == tid);
            if ev.key.provider == AgentProvider::Codex {
                if already_closed
                    && rec.session.active_turn_id.as_deref().is_some_and(|a| a != tid)
                {
                    let fill = ev.notice.filter(|_| !is_cold && ev.kind == SessionHookKind::TurnComplete)
                        .map(|mut notice| {
                            notice.update_only = true;
                            notice_transition(&rec.session, rec.session.phase, ts, Some(notice))
                        });
                    return (fill, false, changed);
                }
                if matches!(
                    ev.kind,
                    SessionHookKind::TurnComplete | SessionHookKind::TurnAborted
                ) {
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            if let Some(mut notice) = ev.notice.filter(|_| !is_cold && already_closed) {
                                notice.update_only = true;
                                return (Some(notice_transition(&rec.session, rec.session.phase, ts, Some(notice))), false, changed);
                            }
                            rec.record_closed_turn(tid);
                            return (None, false, changed);
                        }
                    }
                }
                if matches!(ev.kind, SessionHookKind::ApprovalRequired | SessionHookKind::QuestionPending)
                    && rec.session.active_turn_id.as_deref().is_some_and(|active| active != tid)
                {
                    return (None, false, changed);
                }
            } else if matches!(
                ev.kind,
                SessionHookKind::TurnComplete | SessionHookKind::TurnAborted
            ) {
                if already_closed {
                    return (None, false, changed);
                }
            } else if already_closed
                && rec.session.active_turn_id.as_deref().is_some_and(|a| a != tid)
            {
                return (None, false, changed);
            }
        }

        let prev_phase = rec.session.phase;
        let prev_updated_ts = rec.session.updated_at_ts;
        let prev_reason = rec.session.blocked_reason.clone();
        let prev_stale = rec.session.is_stale_running;
        let prev_source = rec.session.phase_source;
        let already_closed_hook_turn = ev.turn_id.as_deref().is_some_and(|tid| {
            rec.closed_turn_set.contains(tid) || rec.closed_turns.iter().any(|t| t == tid)
        });
        let hook_turn = ev
            .turn_id
            .clone()
            .or_else(|| rec.session.active_turn_id.clone());
        let has_explicit_turn_id = ev.turn_id.is_some();
        let mut received_notice = ev.notice.or_else(|| {
            let kind = match ev.kind {
                SessionHookKind::TurnComplete => NoticeKind::Completed,
                SessionHookKind::TurnAborted => NoticeKind::Interrupted,
                SessionHookKind::QuestionPending => NoticeKind::Question,
                SessionHookKind::ApprovalRequired => NoticeKind::Approval,
                _ => return None,
            };
            Some(SessionNotice::new(kind, ev.turn_id.as_deref(), None))
        });
        if let Some(notice) = &mut received_notice {
            if notice.turn_id.is_none() && ev.key.provider == AgentProvider::GeminiCli {
                notice.turn_id.clone_from(&ev.turn_id);
            }
            notice.update_only = already_closed_hook_turn && ev.kind == SessionHookKind::TurnComplete;
            if notice.update_only && notice.text.is_none() {
                return (None, false, changed);
            }
        }
        if ev.key.provider == AgentProvider::Codex
            && already_closed_hook_turn
            && !matches!(ev.kind, SessionHookKind::TurnComplete | SessionHookKind::TurnAborted)
        {
            return (None, false, changed);
        }

        match ev.kind {
            SessionHookKind::TurnStarted => {
                if ev.turn_id.is_some() && rec.session.active_turn_id == ev.turn_id
                    && rec.session.phase == SessionPhase::Blocked {
                    return (None, false, changed);
                }
                rec.pending_requests.clear();
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Running;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
            SessionHookKind::ApprovalRequired => {
                if let Some(notice) = &received_notice { rec.remember_request(notice); }
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Blocked;
                rec.session.blocked_reason = Some(
                    "等待审批".into(),
                );
                rec.session.is_stale_running = false;
            }
            SessionHookKind::QuestionPending => {
                if let Some(notice) = &received_notice { rec.remember_request(notice); }
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Blocked;
                rec.session.blocked_reason = Some(
                    "等待你回复".into(),
                );
                rec.session.is_stale_running = false;
            }
            SessionHookKind::TurnComplete => {
                rec.pending_requests.clear();
                if let Some(prev_active) = rec.session.active_turn_id.take() {
                    rec.record_closed_turn(&prev_active);
                }
                if let Some(tid) = ev.turn_id {
                    rec.record_closed_turn(&tid);
                }
                rec.session.phase = SessionPhase::Completed;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
            SessionHookKind::TurnAborted => {
                rec.pending_requests.clear();
                if let Some(prev_active) = rec.session.active_turn_id.take() {
                    rec.record_closed_turn(&prev_active);
                }
                if let Some(tid) = ev.turn_id {
                    rec.record_closed_turn(&tid);
                }
                rec.session.phase = SessionPhase::Aborted;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
            SessionHookKind::RequestResolved | SessionHookKind::ApplicationNotice => unreachable!(),
        }

        rec.session.phase_source = PhaseSource::Hook;
        rec.hook_turn_id = hook_turn;
        rec.hook_ts = ts;
        if ts > rec.session.updated_at_ts {
            rec.session.updated_at_ts = ts;
            changed = true;
        }
        if rec.session.started_at_ts == 0 {
            rec.session.started_at_ts = ts;
        }

        let allow_fresh_hook_complete = !already_closed_hook_turn
            && (prev_phase == SessionPhase::Uncertain
                || (prev_phase == SessionPhase::Completed
                    && (has_explicit_turn_id || ts > prev_updated_ts.saturating_add(2))));
        let transition = build_transition_if_notifiable(
            &rec.session,
            prev_phase,
            ts,
            is_cold,
            allow_fresh_hook_complete,
            received_notice,
        );
        let phase_changed = rec.session.phase != prev_phase
            || rec.session.is_stale_running != prev_stale
            || transition.is_some();
        changed |= phase_changed
            || rec.session.blocked_reason != prev_reason
            || rec.session.phase_source != prev_source;
        if self.sessions.len() > MAX_RETAINED_SESSIONS {
            let prune_now = self.last_scan_ts.unwrap_or(ts).max(ts);
            changed |= self.prune_bounded(prune_now);
        }
        (transition, phase_changed, changed)
    }

    /// 周期性静默超时检查：
    /// - 任意 `Running` 超过 10 分钟（600 秒）无新事件的会话降级为 `Uncertain`（`is_stale_running = true`）；
    /// - 无状态 WPN Toast 派生的临时 `wpn-*` `Blocked` 影子卡超过 `WPN_BLOCKED_TTL_SECS` 自动过期清理，
    ///   防止提问与完成通知标题不同导致旧问题永久滞留在「等待操作」状态。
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
        let before = self.sessions.len();
        self.sessions.retain(|_, rec| {
            !(rec.session.key.thread_id.starts_with("wpn-")
                && rec.session.phase == SessionPhase::Blocked
                && now_ts.saturating_sub(rec.session.updated_at_ts) > WPN_BLOCKED_TTL_SECS)
        });
        if self.sessions.len() != before {
            changed = true;
        }
        changed
    }

    /// 当同一平台收到后续完成/中止/新轮次事件或原生引擎观测到更新活动时，
    /// 立即清理早于 `up_to_ts` 的无状态 `wpn-*` `Blocked` 影子卡，避免已回答的旧提问长期残留。
    pub(crate) fn clear_stale_wpn_blocked(&mut self, provider: AgentProvider, up_to_ts: i64) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|_, rec| {
            !(rec.session.key.provider == provider
                && rec.session.key.thread_id.starts_with("wpn-")
                && rec.session.phase == SessionPhase::Blocked
                && rec.session.updated_at_ts <= up_to_ts)
        });
        self.sessions.len() != before
    }

    pub(crate) fn has_wpn_blocked_sessions(&self) -> bool {
        self.sessions.values().any(|r| {
            r.session.key.thread_id.starts_with("wpn-") && r.session.phase == SessionPhase::Blocked
        })
    }

    pub fn has_running_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|r| r.session.phase == SessionPhase::Running)
    }

    pub fn snapshot(
        &self,
        config: &AiSessionsConfig,
        now_ts: i64,
        generation: u64,
    ) -> AgentSessionSnapshot {
        let filtered_subagent_count = self
            .file_states
            .values()
            .filter(|st| matches!(st.kind, PersistedFileKind::IgnoredSubagent))
            .count();
        let unknown_origin_count = self
            .sessions
            .values()
            .filter(|r| r.session.origin == SessionOrigin::Unknown)
            .count();

        let mut sessions: Vec<AgentSession> = self
            .sessions
            .values()
            .filter(|r| {
                config.show_non_desktop_sessions
                    || r.session.origin == SessionOrigin::Desktop
                    || r.session.phase_source == PhaseSource::Hook
                    || r.session.key.provider != AgentProvider::Codex
            })
            .map(|r| r.session.clone())
            .collect();

        sessions.sort_by(|a, b| {
            a.phase
                .cmp(&b.phase)
                .then_with(|| b.updated_at_ts.cmp(&a.updated_at_ts))
                .then_with(|| a.key.thread_id.cmp(&b.key.thread_id))
        });

        let active_count = sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Running)
            .count();
        let blocked_count = sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Blocked)
            .count();
        let completed_recent_count = sessions
            .iter()
            .filter(|s| {
                s.phase == SessionPhase::Completed
                    && now_ts.saturating_sub(s.updated_at_ts) <= COMPLETED_RECENT_SECS
            })
            .count();

        let detected_providers = if self.codex_root_present {
            vec![AgentProvider::Codex]
        } else {
            Vec::new()
        };

        AgentSessionSnapshot {
            enabled: config.enabled,
            sessions,
            active_count,
            blocked_count,
            completed_recent_count,
            filtered_subagent_count,
            unknown_origin_count,
            codex_root_present: self.codex_root_present,
            claude_root_present: false,
            any_root_present: self.codex_root_present,
            detected_providers,
            hook_event_providers: Vec::new(),
            system_notice_providers: Vec::new(),
            windows_notifications_allowed: None,
            last_scan_ts: self.last_scan_ts,
            last_error: self.last_error.clone(),
            generation,
        }
    }
}

fn build_transition_if_notifiable(
    session: &AgentSession,
    prev_phase: SessionPhase,
    ts: i64,
    is_cold: bool,
    allow_fresh_uncertain_complete: bool,
    notice: Option<SessionNotice>,
) -> Option<SessionTransition> {
    if is_cold {
        return None;
    }
    let notify_complete = (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
        || allow_fresh_uncertain_complete)
        && session.phase == SessionPhase::Completed;
    let notify_blocked = prev_phase != SessionPhase::Blocked && session.phase == SessionPhase::Blocked;
    let explicit = notice.as_ref().is_some_and(|n| n.has_identity()
        || matches!(n.kind, NoticeKind::Failed | NoticeKind::Interrupted));
    if !notify_complete && !notify_blocked && !explicit {
        return None;
    }
    Some(notice_transition(session, prev_phase, ts, notice))
}

fn notice_transition(
    session: &AgentSession,
    from: SessionPhase,
    ts: i64,
    notice: Option<SessionNotice>,
) -> SessionTransition {
    SessionTransition::observe(session, from, ts, notice)
}

fn fallback_session_title(key: &SessionKey, project_name: &str) -> String {
    if !project_name.is_empty() {
        project_name.to_string()
    } else {
        let short: String = key.thread_id.chars().take(8).collect();
        format!("{} · {short}", key.provider.label())
    }
}
