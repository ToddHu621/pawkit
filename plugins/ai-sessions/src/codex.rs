//! Codex 本地 `session_index.jsonl` 与 `sessions/**/rollout-*.jsonl` 增量解析引擎：
//! - 全部状态由实例持有（`CodexSessionEngine`），零全局 `static` 缓存；
//! - 超大滚动日志冷启动采用「首行 `session_meta`（上限 512 KiB）+ 末尾 1 MiB 窗口」有界引导；
//! - 严格过滤子代理（`source = {"subagent": ...}`、`thread_source = "guardian_review" | "subagent" | "review"`）；
//! - 轮次感知状态机（`active_turn_id` + 有界 `closed_turns`），防止迟到的旧轮完成事件误关新轮；
//! - 外部 Hook 权威高于同 `(SessionKey, turn_id)` 的本地日志推断，冷启动静默零告警。

use crate::model::{
    build_deep_link_uri, project_name_from_cwd, validate_thread_id, AgentProvider, AgentSession,
    AgentSessionSnapshot, AiSessionsConfig, PhaseSource, SessionHookEvent, SessionHookKind,
    SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use pawkit_core::jsonl_tail::{
    read_file_fingerprint, read_first_line, tail_jsonl_incremental, TailCursor, TailOptions,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const SESSION_META_MAX_BYTES: usize = 512 * 1024;
const COLD_TAIL_WINDOW_BYTES: u64 = 1024 * 1024;
const MAX_ROLLOUT_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_INDEX_LINE_BYTES: usize = 256 * 1024;
const ROLLOUT_LOOKBACK_SECS: i64 = 7 * 86_400;
const MAX_TRACKED_ROLLOUT_FILES: usize = 512;
const MAX_DIR_SCAN_FILES: usize = 4096;
const MAX_ROLLOUT_WALK_DEPTH: usize = 8;
const MAX_RETAINED_SESSIONS: usize = 128;
const MAX_EXTRA_INDEX_ENTRIES: usize = 512;
const MAX_CLOSED_TURNS: usize = 32;
const CACHE_SCHEMA_VERSION: u32 = 1;

pub const STALE_RUNNING_SECS: i64 = 600;
pub const COMPLETED_RECENT_SECS: i64 = 300;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;

const ROLLOUT_EVENT_NEEDLES: [&[u8]; 15] = [
    b"event_msg",
    b"task_started",
    b"turn_started",
    b"task_complete",
    b"turn_complete",
    b"turn_aborted",
    b"approval",
    b"permission",
    b"request_user_input",
    b"question",
    b"elicitation",
    b"waiting_for_input",
    b"item_completed",
    b"user_message",
    b"token_count",
];

/// 按 `session_meta.payload.originator` 识别会话来源客户端。
pub fn classify_origin(originator: &str) -> SessionOrigin {
    let lower = originator.trim().to_ascii_lowercase();
    if lower.contains("desktop") || lower.contains("codex_app") {
        SessionOrigin::Desktop
    } else if lower.contains("cli") {
        SessionOrigin::Cli
    } else if lower.contains("vscode") || lower.contains("cursor") || lower.contains("ide") {
        SessionOrigin::Ide
    } else {
        SessionOrigin::Unknown
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedIndexEntry {
    pub thread_name: String,
    pub updated_at_ts: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedSessionRecord {
    pub session: AgentSession,
    #[serde(default)]
    pub closed_turns: Vec<String>,
    #[serde(default)]
    pub hook_turn_id: Option<String>,
    #[serde(default)]
    pub hook_ts: i64,
    #[serde(default)]
    pub has_explicit_title: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PersistedFileKind {
    Tracked {
        key: SessionKey,
        origin: SessionOrigin,
        cwd: Option<String>,
        started_at_ts: i64,
    },
    IgnoredSubagent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistedFileState {
    pub kind: PersistedFileKind,
    pub cursor: TailCursor,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedEngineCache {
    pub version: u32,
    pub sessions: Vec<PersistedSessionRecord>,
    pub index_cursor: TailCursor,
    pub index_entries: HashMap<String, PersistedIndexEntry>,
    pub file_states: HashMap<String, PersistedFileState>,
}

#[derive(Clone, Debug, Default)]
pub struct ScanOutcome {
    pub transitions: Vec<SessionTransition>,
    pub state_changed: bool,
    pub phase_changed: bool,
    pub bytes_read: u64,
}

#[derive(Clone, Debug)]
struct SessionRecord {
    session: AgentSession,
    closed_turns: VecDeque<String>,
    closed_turn_set: HashSet<String>,
    hook_turn_id: Option<String>,
    hook_ts: i64,
    has_explicit_title: bool,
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
        if self.session.title != trimmed || !self.has_explicit_title {
            self.session.title = trimmed.to_string();
            self.has_explicit_title = true;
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
}

#[derive(Clone, Debug)]
struct RolloutFileState {
    kind: PersistedFileKind,
    cursor: TailCursor,
}

#[derive(Debug)]
enum ParsedRolloutEvent {
    TurnStarted {
        turn_id: Option<String>,
        ts: i64,
    },
    Blocked {
        turn_id: Option<String>,
        reason: String,
        ts: i64,
    },
    TurnComplete {
        turn_id: Option<String>,
        ts: i64,
    },
    TurnAborted {
        turn_id: Option<String>,
        ts: i64,
    },
    Activity {
        turn_id: Option<String>,
        ts: i64,
    },
}

struct ParsedSessionMeta {
    is_subagent: bool,
    thread_id: Option<String>,
    origin: SessionOrigin,
    cwd: Option<String>,
    started_at_ts: i64,
}

/// 实例级 Codex 本地会话状态追踪引擎（无全局静态变量，可完全 Hermetic 单测）。
#[derive(Default)]
pub struct CodexSessionEngine {
    sessions: HashMap<SessionKey, SessionRecord>,
    index_cursor: TailCursor,
    index_entries: HashMap<String, PersistedIndexEntry>,
    file_states: HashMap<PathBuf, RolloutFileState>,
    codex_root_present: bool,
    last_scan_ts: Option<i64>,
    last_error: Option<String>,
}

impl CodexSessionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn export_cache(&self) -> PersistedEngineCache {
        let sessions = self
            .sessions
            .values()
            .map(|r| PersistedSessionRecord {
                session: r.session.clone(),
                closed_turns: r.closed_turns.iter().cloned().collect(),
                hook_turn_id: r.hook_turn_id.clone(),
                hook_ts: r.hook_ts,
                has_explicit_title: r.has_explicit_title,
            })
            .collect();
        let file_states = self
            .file_states
            .iter()
            .map(|(p, st)| {
                (
                    p.to_string_lossy().into_owned(),
                    PersistedFileState {
                        kind: st.kind.clone(),
                        cursor: st.cursor.clone(),
                    },
                )
            })
            .collect();
        PersistedEngineCache {
            version: CACHE_SCHEMA_VERSION,
            sessions,
            index_cursor: self.index_cursor.clone(),
            index_entries: self.index_entries.clone(),
            file_states,
        }
    }

    /// 从磁盘缓存恢复状态：所有上次保存时处于 `Running` 的会话均自动降级为 `Uncertain`（`is_stale_running = true`），
    /// 且恢复过程绝不触发任何 `SessionTransition` 通知。
    pub fn restore_from_cache(&mut self, cache: PersistedEngineCache) {
        if cache.version != CACHE_SCHEMA_VERSION {
            return;
        }
        self.index_cursor = cache.index_cursor;
        self.index_entries = cache.index_entries;
        self.file_states.clear();
        for (raw_path, st) in cache.file_states {
            if !raw_path.is_empty() {
                self.file_states.insert(
                    PathBuf::from(raw_path),
                    RolloutFileState {
                        kind: st.kind,
                        cursor: st.cursor,
                    },
                );
            }
        }
        self.sessions.clear();
        for mut rec in cache.sessions {
            if !validate_thread_id(&rec.session.key.thread_id) {
                continue;
            }
            if rec.session.phase == SessionPhase::Running {
                rec.session.phase = SessionPhase::Uncertain;
                rec.session.is_stale_running = true;
            }
            rec.session.can_jump = build_deep_link_uri(&rec.session.key).is_some();
            let mut closed_turns = VecDeque::new();
            let mut closed_turn_set = HashSet::new();
            for tid in rec.closed_turns.into_iter().take(MAX_CLOSED_TURNS) {
                if closed_turn_set.insert(tid.clone()) {
                    closed_turns.push_back(tid);
                }
            }
            let key = rec.session.key.clone();
            self.sessions.insert(
                key,
                SessionRecord {
                    session: rec.session,
                    closed_turns,
                    closed_turn_set,
                    hook_turn_id: rec.hook_turn_id,
                    hook_ts: rec.hook_ts,
                    has_explicit_title: rec.has_explicit_title,
                },
            );
        }
        self.cap_sessions_and_index();
    }

    fn cap_sessions_and_index(&mut self) -> bool {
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

    fn prune_bounded(&mut self, now_ts: i64) -> bool {
        let cutoff_ts = now_ts.saturating_sub(ROLLOUT_LOOKBACK_SECS);
        let before_sessions = self.sessions.len();
        self.sessions.retain(|_, rec| {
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
            match tail_jsonl_incremental(&index_path, &mut self.index_cursor, index_opts, &[], |line| {
                if let Some(parsed) = parse_session_index_line(line) {
                    batch.push(parsed);
                }
            }) {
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
            | ParsedRolloutEvent::TurnComplete { turn_id, ts }
            | ParsedRolloutEvent::TurnAborted { turn_id, ts }
            | ParsedRolloutEvent::Activity { turn_id, ts } => (turn_id.as_deref(), *ts),
        };
        let ts = if ev_ts > 0 { ev_ts } else { fallback_ts };

        // 同 `(SessionKey, turn_id)` 下 Hook 权威严格高于 Rollout；
        // 但全新的 `TurnStarted`（新 `turn_id` 且未关闭）可正常开启新一轮。
        let is_new_turn_start = matches!(&ev, ParsedRolloutEvent::TurnStarted { turn_id: Some(tid), .. }
            if rec.hook_turn_id.as_deref() != Some(tid.as_str())
                && !rec.closed_turn_set.contains(tid));

        if !is_new_turn_start && rec.hook_owns_turn(ev_turn_id, ts) {
            return (None, false, false);
        }

        let prev_phase = rec.session.phase;
        let prev_updated = rec.session.updated_at_ts;
        let prev_reason = rec.session.blocked_reason.clone();
        let prev_stale = rec.session.is_stale_running;
        let mut already_closed_turn = false;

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
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Running;
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                rec.hook_turn_id = None;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::Blocked {
                turn_id, reason, ..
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
                rec.session.phase = SessionPhase::Blocked;
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = Some(reason);
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::TurnComplete { turn_id, .. } => {
                if let Some(tid) = turn_id {
                    already_closed_turn = rec.closed_turn_set.contains(&tid);
                    rec.record_closed_turn(&tid);
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            // 迟到的旧轮完成事件绝不能误关当前活跃新轮！
                            return (None, false, false);
                        }
                    }
                    rec.session.active_turn_id = None;
                } else {
                    rec.session.active_turn_id = None;
                }
                rec.session.phase = SessionPhase::Completed;
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::TurnAborted { turn_id, .. } => {
                if let Some(tid) = turn_id {
                    rec.record_closed_turn(&tid);
                    if let Some(active) = rec.session.active_turn_id.as_deref() {
                        if active != tid {
                            return (None, false, false);
                        }
                    }
                    rec.session.active_turn_id = None;
                } else {
                    rec.session.active_turn_id = None;
                }
                rec.session.phase = SessionPhase::Aborted;
                rec.session.phase_source = PhaseSource::Rollout;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
                if ts > rec.session.updated_at_ts {
                    rec.session.updated_at_ts = ts;
                }
            }
            ParsedRolloutEvent::Activity { turn_id, .. } => {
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
            || rec.session.blocked_reason != prev_reason;
        let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
            && !already_closed_turn
            && fallback_ts.saturating_sub(ts) <= FRESH_COMPLETE_FALLBACK_SECS;
        let transition = build_transition_if_notifiable(
            &rec.session,
            prev_phase,
            ts,
            is_cold,
            fresh_uncertain_complete,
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
        ev: SessionHookEvent,
        is_cold: bool,
    ) -> (Option<SessionTransition>, bool, bool) {
        if !validate_thread_id(&ev.key.thread_id) {
            return (None, false, false);
        }
        let ts = ev.timestamp_ts;
        let rec = self.sessions.entry(ev.key.clone()).or_insert_with(|| {
            SessionRecord::new(ev.key.clone(), SessionOrigin::Unknown, ev.cwd.clone(), ts)
        });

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

        // 若该 Hook 针对的是已关闭旧轮，且当前有更新的活跃轮次运行中，则忽略
        if let Some(tid) = ev.turn_id.as_deref() {
            if rec.closed_turn_set.contains(tid)
                && rec.session.active_turn_id.as_deref().is_some_and(|a| a != tid)
            {
                return (None, false, changed);
            }
            if matches!(
                ev.kind,
                SessionHookKind::TurnComplete | SessionHookKind::TurnAborted
            ) {
                if let Some(active) = rec.session.active_turn_id.as_deref() {
                    if active != tid {
                        rec.record_closed_turn(tid);
                        return (None, false, changed);
                    }
                }
            }
        }

        let prev_phase = rec.session.phase;
        let prev_reason = rec.session.blocked_reason.clone();
        let prev_stale = rec.session.is_stale_running;
        let prev_source = rec.session.phase_source;
        let hook_turn = ev
            .turn_id
            .clone()
            .or_else(|| rec.session.active_turn_id.clone());

        match ev.kind {
            SessionHookKind::TurnStarted => {
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Running;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
            SessionHookKind::ApprovalRequired => {
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Blocked;
                rec.session.blocked_reason = Some(
                    ev.reason
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "等待审批".into()),
                );
                rec.session.is_stale_running = false;
            }
            SessionHookKind::QuestionPending => {
                if let Some(tid) = ev.turn_id {
                    rec.session.active_turn_id = Some(tid);
                }
                rec.session.phase = SessionPhase::Blocked;
                rec.session.blocked_reason = Some(
                    ev.reason
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "等待你回复".into()),
                );
                rec.session.is_stale_running = false;
            }
            SessionHookKind::TurnComplete => {
                if let Some(tid) = ev.turn_id {
                    rec.record_closed_turn(&tid);
                }
                rec.session.active_turn_id = None;
                rec.session.phase = SessionPhase::Completed;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
            SessionHookKind::TurnAborted => {
                if let Some(tid) = ev.turn_id {
                    rec.record_closed_turn(&tid);
                }
                rec.session.active_turn_id = None;
                rec.session.phase = SessionPhase::Aborted;
                rec.session.blocked_reason = None;
                rec.session.is_stale_running = false;
            }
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

        let phase_changed =
            rec.session.phase != prev_phase || rec.session.is_stale_running != prev_stale;
        changed |= phase_changed
            || rec.session.blocked_reason != prev_reason
            || rec.session.phase_source != prev_source;
        let transition =
            build_transition_if_notifiable(&rec.session, prev_phase, ts, is_cold, false);
        if self.sessions.len() > MAX_RETAINED_SESSIONS {
            let prune_now = self.last_scan_ts.unwrap_or(ts).max(ts);
            changed |= self.prune_bounded(prune_now);
        }
        (transition, phase_changed, changed)
    }

    /// 周期性静默超时检查：任意 `Running` 超过 10 分钟（600 秒）无新事件的会话降级为 `Uncertain`（`is_stale_running = true`）。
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

    pub fn has_running_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|r| r.session.phase == SessionPhase::Running)
    }

    pub(crate) fn completed_recent_count(&self, config: &AiSessionsConfig, now_ts: i64) -> usize {
        self.sessions
            .values()
            .filter(|r| {
                (config.show_non_desktop_sessions
                    || r.session.origin == SessionOrigin::Desktop
                    || r.session.phase_source == PhaseSource::Hook
                    || r.session.key.provider != AgentProvider::Codex)
                    && r.session.phase == SessionPhase::Completed
                    && now_ts.saturating_sub(r.session.updated_at_ts) <= COMPLETED_RECENT_SECS
            })
            .count()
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
) -> Option<SessionTransition> {
    if is_cold {
        return None;
    }
    let notify_complete = (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
        || allow_fresh_uncertain_complete)
        && session.phase == SessionPhase::Completed;
    let notify_blocked = prev_phase != SessionPhase::Blocked && session.phase == SessionPhase::Blocked;
    if !notify_complete && !notify_blocked {
        return None;
    }
    Some(SessionTransition {
        key: session.key.clone(),
        title: session.title.clone(),
        project_name: session.project_name.clone(),
        from: prev_phase,
        to: session.phase,
        reason: session.blocked_reason.clone(),
        timestamp_ts: ts,
    })
}

fn fallback_session_title(key: &SessionKey, project_name: &str) -> String {
    if !project_name.is_empty() {
        project_name.to_string()
    } else {
        let short: String = key.thread_id.chars().take(8).collect();
        format!("{} · {short}", key.provider.label())
    }
}

fn parse_timestamp_ts(val: &Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(f) = val.as_f64().filter(|f| f.is_finite()) {
        let n = f as i64;
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i64>() {
            return if n > 10_000_000_000 {
                Some(n / 1000)
            } else if n > 0 {
                Some(n)
            } else {
                None
            };
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp());
        }
    }
    None
}

fn parse_session_index_line(line: &str) -> Option<(String, String, i64)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let id = v
        .get("id")
        .or_else(|| v.get("thread_id"))
        .or_else(|| v.get("session_id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| validate_thread_id(s))?
        .to_string();
    let name = v
        .get("thread_name")
        .or_else(|| v.get("title"))
        .or_else(|| v.get("name"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let updated_ts = v
        .get("updated_at")
        .or_else(|| v.get("updated_at_ts"))
        .or_else(|| v.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(0);
    Some((id, name, updated_ts))
}

fn is_subagent_source(v: &Value, payload: &Value) -> bool {
    for src in [payload.get("source"), v.get("source")].into_iter().flatten() {
        match src {
            Value::Object(map) if map.contains_key("subagent") => return true,
            Value::String(s) if s.trim().eq_ignore_ascii_case("subagent") => return true,
            _ => {}
        }
    }
    for ts in [payload.get("thread_source"), v.get("thread_source")]
        .into_iter()
        .flatten()
    {
        if let Some(s) = ts.as_str() {
            let lower = s.trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "guardian_review" | "subagent" | "review") {
                return true;
            }
        }
    }
    false
}

fn parse_session_meta_line(line: &str, fallback_ts: i64) -> Option<ParsedSessionMeta> {
    let v: Value = serde_json::from_str(line).ok()?;
    let line_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let payload = v.get("payload").unwrap_or(&v);
    if line_type != "session_meta"
        && payload.get("originator").is_none()
        && payload.get("id").is_none()
    {
        return None;
    }

    let is_subagent = is_subagent_source(&v, payload);
    let thread_id = payload
        .get("id")
        .or_else(|| payload.get("session_id"))
        .or_else(|| v.get("id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let cwd = payload
        .get("cwd")
        .or_else(|| v.get("cwd"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let originator = payload
        .get("originator")
        .or_else(|| v.get("originator"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let origin = classify_origin(originator);
    let started_at_ts = v
        .get("timestamp")
        .or_else(|| payload.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(fallback_ts);

    Some(ParsedSessionMeta {
        is_subagent,
        thread_id,
        origin,
        cwd,
        started_at_ts,
    })
}

fn truncate_reason(raw: &str, max_chars: usize) -> String {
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

fn extract_blocked_reason(payload: &Value, default_reason: &str) -> String {
    for key in ["reason", "question", "prompt", "message", "title"] {
        if let Some(s) = payload
            .get(key)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return truncate_reason(s, 80);
        }
    }
    if let Some(q) = payload
        .pointer("/questions/0/question")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return truncate_reason(q, 80);
    }
    if let Some(cmd) = payload.get("command") {
        if let Some(s) = cmd.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return truncate_reason(&format!("批准命令: {s}"), 80);
        }
        if let Some(arr) = cmd.as_array() {
            let parts: Vec<&str> = arr.iter().filter_map(|x| x.as_str()).collect();
            if !parts.is_empty() {
                return truncate_reason(&format!("批准命令: {}", parts.join(" ")), 80);
            }
        }
    }
    default_reason.to_string()
}

fn parse_rollout_event_line(line: &str, fallback_ts: i64) -> Option<ParsedRolloutEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    let outer_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let (ev_type, payload) = if outer_type == "event_msg" {
        let p = v.get("payload")?;
        let t = p.get("type").and_then(|x| x.as_str())?;
        (t, p)
    } else if matches!(
        outer_type,
        "task_started"
            | "turn_started"
            | "task_complete"
            | "turn_complete"
            | "turn_aborted"
            | "exec_approval_request"
            | "apply_patch_approval_request"
            | "approval_required"
            | "request_permissions"
            | "permission_request"
            | "request_user_input"
            | "question_pending"
            | "waiting_for_input"
            | "elicitation_request"
    ) {
        (outer_type, v.get("payload").unwrap_or(&v))
    } else {
        return None;
    };

    let ts = v
        .get("timestamp")
        .or_else(|| payload.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(fallback_ts);
    let turn_id = payload
        .get("turn_id")
        .or_else(|| payload.get("task_id"))
        .or_else(|| v.get("turn_id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    match ev_type {
        "task_started" | "turn_started" => Some(ParsedRolloutEvent::TurnStarted { turn_id, ts }),
        "exec_approval_request" => Some(ParsedRolloutEvent::Blocked {
            turn_id,
            reason: extract_blocked_reason(payload, "等待命令审批"),
            ts,
        }),
        "apply_patch_approval_request" => Some(ParsedRolloutEvent::Blocked {
            turn_id,
            reason: extract_blocked_reason(payload, "等待修改审批"),
            ts,
        }),
        "approval_required" | "request_permissions" | "permission_request" => {
            Some(ParsedRolloutEvent::Blocked {
                turn_id,
                reason: extract_blocked_reason(payload, "等待权限审批"),
                ts,
            })
        }
        "request_user_input" | "question_pending" | "waiting_for_input" | "elicitation_request" => {
            Some(ParsedRolloutEvent::Blocked {
                turn_id,
                reason: extract_blocked_reason(payload, "等待你回复"),
                ts,
            })
        }
        "task_complete" | "turn_complete" => Some(ParsedRolloutEvent::TurnComplete { turn_id, ts }),
        "turn_aborted" => Some(ParsedRolloutEvent::TurnAborted { turn_id, ts }),
        _ if outer_type == "event_msg" => Some(ParsedRolloutEvent::Activity { turn_id, ts }),
        _ => None,
    }
}

fn collect_recent_rollout_files(root: &Path, cutoff_ts: i64, limit: usize) -> Vec<(PathBuf, i64)> {
    let mut all: Vec<(PathBuf, i64, u32)> = Vec::new();
    walk_rollout_dir(root, cutoff_ts, MAX_DIR_SCAN_FILES, 0, &mut all);
    all.sort_by(|a, b| (b.1, b.2).cmp(&(a.1, a.2)));
    all.truncate(limit);
    all.into_iter().map(|(p, ts, _)| (p, ts)).collect()
}

fn walk_rollout_dir(
    dir: &Path,
    cutoff_ts: i64,
    cap: usize,
    depth: usize,
    out: &mut Vec<(PathBuf, i64, u32)>,
) {
    if depth >= MAX_ROLLOUT_WALK_DEPTH || out.len() >= cap {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.flatten().collect();
    // 逆序遍历 YYYY/MM/DD 子目录，优先命中最新日期目录下的 rollout 文件
    entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));

    for entry in entries {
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
            walk_rollout_dir(&path, cutoff_ts, cap, depth + 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("rollout-") && name.ends_with(".jsonl") {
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
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-ai-sessions-codex-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("sessions").join("2026").join("11").join("28"))
                .unwrap();
            Self(dir)
        }

        fn rollout(&self, name: &str) -> PathBuf {
            self.0
                .join("sessions")
                .join("2026")
                .join("11")
                .join("28")
                .join(name)
        }

        fn index_path(&self) -> PathBuf {
            self.0.join("session_index.jsonl")
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn meta_line(
        id: &str,
        cwd: &str,
        originator: &str,
        source_json: &str,
        thread_source: &str,
        ts: i64,
    ) -> String {
        format!(
            "{{\"timestamp\":{ts},\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"originator\":\"{originator}\",\"source\":{source_json},\"thread_source\":\"{thread_source}\"}}}}\n"
        )
    }

    fn event_line(kind: &str, turn_id: &str, ts: i64, extra: &str) -> String {
        format!(
            "{{\"timestamp\":{ts},\"type\":\"event_msg\",\"payload\":{{\"type\":\"{kind}\",\"turn_id\":\"{turn_id}\"{extra}}}}}\n"
        )
    }

    #[test]
    fn concurrent_sessions_in_same_cwd_remain_independent_with_distinct_deep_links() {
        let root = TempRoot::new("concurrent");
        let now = chrono::Utc::now().timestamp();
        let file_a = root.rollout("rollout-2026-11-28-a.jsonl");
        let file_b = root.rollout("rollout-2026-11-28-b.jsonl");

        std::fs::write(
            &file_a,
            format!(
                "{}{}",
                meta_line("thread-aaa", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
                event_line("task_started", "turn-a1", now - 20, "")
            ),
        )
        .unwrap();
        std::fs::write(
            &file_b,
            format!(
                "{}{}",
                meta_line("thread-bbb", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 25),
                event_line("task_started", "turn-b1", now - 15, "")
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };

        // 冷启动：两个会话均处于 Running，且零告警
        let cold = engine.scan_codex_root(&root.0, now, true);
        assert!(cold.transitions.is_empty());
        let snap1 = engine.snapshot(&cfg, now, 1);
        assert_eq!(snap1.sessions.len(), 2);
        assert_eq!(snap1.active_count, 2);

        // 会话 A 完成，会话 B 仍保持 Running
        {
            let mut f = OpenOptions::new().append(true).open(&file_a).unwrap();
            f.write_all(event_line("task_complete", "turn-a1", now + 5, "").as_bytes())
                .unwrap();
        }
        let live = engine.scan_codex_root(&root.0, now + 5, false);
        assert_eq!(live.transitions.len(), 1);
        assert_eq!(live.transitions[0].key.thread_id, "thread-aaa");
        assert_eq!(live.transitions[0].from, SessionPhase::Running);
        assert_eq!(live.transitions[0].to, SessionPhase::Completed);

        let snap2 = engine.snapshot(&cfg, now + 5, 2);
        assert_eq!(snap2.active_count, 1);
        assert_eq!(snap2.completed_recent_count, 1);
        let sa = snap2.sessions.iter().find(|s| s.key.thread_id == "thread-aaa").unwrap();
        let sb = snap2.sessions.iter().find(|s| s.key.thread_id == "thread-bbb").unwrap();
        assert_ne!(sa.key, sb.key);
        assert_eq!(sa.phase, SessionPhase::Completed);
        assert_eq!(sb.phase, SessionPhase::Running);
        assert_eq!(sa.deep_link_uri().as_deref(), Some("codex://threads/thread-aaa"));
        assert_eq!(sb.deep_link_uri().as_deref(), Some("codex://threads/thread-bbb"));
    }

    #[test]
    fn session_index_rename_updates_title_without_changing_session_key() {
        let root = TempRoot::new("rename");
        let now = chrono::Utc::now().timestamp();
        let file = root.rollout("rollout-2026-11-28-rename.jsonl");
        std::fs::write(
            &file,
            format!(
                "{}{}",
                meta_line("thread-r1", "D:/work/demo-app", "Codex Desktop", "\"vscode\"", "user", now - 20),
                event_line("task_started", "t1", now - 10, "")
            ),
        )
        .unwrap();
        std::fs::write(
            root.index_path(),
            format!("{{\"id\":\"thread-r1\",\"thread_name\":\"初始标题\",\"updated_at\":{}}}\n", now - 5),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let _ = engine.scan_codex_root(&root.0, now, true);
        let snap1 = engine.snapshot(&cfg, now, 1);
        assert_eq!(snap1.sessions.len(), 1);
        assert_eq!(snap1.sessions[0].title, "初始标题");
        let key1 = snap1.sessions[0].key.clone();

        // 追加重命名记录
        {
            let mut f = OpenOptions::new().append(true).open(root.index_path()).unwrap();
            writeln!(
                f,
                "{{\"id\":\"thread-r1\",\"thread_name\":\"重命名后的会话\",\"updated_at\":{}}}",
                now + 3
            )
            .unwrap();
        }
        let live = engine.scan_codex_root(&root.0, now + 3, false);
        assert!(live.state_changed);
        assert!(live.transitions.is_empty());
        let snap2 = engine.snapshot(&cfg, now + 3, 2);
        assert_eq!(snap2.sessions.len(), 1);
        assert_eq!(snap2.sessions[0].key, key1);
        assert_eq!(snap2.sessions[0].title, "重命名后的会话");
    }

    #[test]
    fn late_task_complete_for_old_turn_never_closes_newer_active_turn() {
        let root = TempRoot::new("turn-guard");
        let now = chrono::Utc::now().timestamp();
        let file = root.rollout("rollout-2026-11-28-turns.jsonl");
        std::fs::write(
            &file,
            format!(
                "{}{}{}",
                meta_line("thread-turn", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
                event_line("task_started", "turn-1", now - 20, ""),
                event_line("task_started", "turn-2", now - 10, "")
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let _ = engine.scan_codex_root(&root.0, now, true);
        assert_eq!(
            engine.snapshot(&cfg, now, 1).sessions[0].active_turn_id.as_deref(),
            Some("turn-2")
        );

        // 迟到的 turn-1 完成事件不能关闭正在进行的 turn-2
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(event_line("task_complete", "turn-1", now + 2, "").as_bytes())
                .unwrap();
        }
        let live1 = engine.scan_codex_root(&root.0, now + 2, false);
        assert!(live1.transitions.is_empty());
        let s1 = &engine.snapshot(&cfg, now + 2, 2).sessions[0];
        assert_eq!(s1.phase, SessionPhase::Running);
        assert_eq!(s1.active_turn_id.as_deref(), Some("turn-2"));

        // 真正匹配 turn-2 的完成事件才会关闭会话并触发通知
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(event_line("task_complete", "turn-2", now + 4, "").as_bytes())
                .unwrap();
        }
        let live2 = engine.scan_codex_root(&root.0, now + 4, false);
        assert_eq!(live2.transitions.len(), 1);
        assert_eq!(live2.transitions[0].to, SessionPhase::Completed);
        assert_eq!(engine.snapshot(&cfg, now + 4, 3).sessions[0].phase, SessionPhase::Completed);
    }

    #[test]
    fn real_desktop_originator_accepted_and_subagents_filtered_and_counted() {
        let root = TempRoot::new("subagent-filter");
        let now = chrono::Utc::now().timestamp();

        let real_desktop = root.rollout("rollout-2026-11-28-desktop.jsonl");
        std::fs::write(
            &real_desktop,
            format!(
                "{}{}",
                meta_line("thread-real", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 20),
                event_line("task_started", "t1", now - 10, "")
            ),
        )
        .unwrap();

        let subagent_obj = root.rollout("rollout-2026-11-28-sub1.jsonl");
        std::fs::write(
            &subagent_obj,
            format!(
                "{}{}",
                meta_line(
                    "thread-sub1",
                    "D:/work/demo-app",
                    "codex_work_desktop",
                    "{\"subagent\":{\"parent\":\"thread-real\"}}",
                    "user",
                    now - 18
                ),
                event_line("task_started", "ts1", now - 12, "")
            ),
        )
        .unwrap();

        let guardian_review = root.rollout("rollout-2026-11-28-sub2.jsonl");
        std::fs::write(
            &guardian_review,
            format!(
                "{}{}",
                meta_line(
                    "thread-sub2",
                    "D:/work/demo-app",
                    "codex_work_desktop",
                    "\"vscode\"",
                    "guardian_review",
                    now - 16
                ),
                event_line("task_started", "ts2", now - 11, "")
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let _ = engine.scan_codex_root(&root.0, now, true);
        let snap = engine.snapshot(&cfg, now, 1);

        assert_eq!(snap.sessions.len(), 1);
        assert_eq!(snap.sessions[0].key.thread_id, "thread-real");
        assert_eq!(snap.sessions[0].origin, SessionOrigin::Desktop);
        assert_eq!(snap.filtered_subagent_count, 2);
    }

    #[test]
    fn cold_start_is_silent_while_live_complete_and_blocked_emit_transitions() {
        let root = TempRoot::new("cold-vs-live");
        let now = chrono::Utc::now().timestamp();

        let hist_done = root.rollout("rollout-2026-11-28-done.jsonl");
        std::fs::write(
            &hist_done,
            format!(
                "{}{}{}",
                meta_line("thread-done", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 100),
                event_line("task_started", "t1", now - 90, ""),
                event_line("task_complete", "t1", now - 80, "")
            ),
        )
        .unwrap();

        let hist_blocked = root.rollout("rollout-2026-11-28-blocked.jsonl");
        std::fs::write(
            &hist_blocked,
            format!(
                "{}{}{}",
                meta_line("thread-blk", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 70),
                event_line("task_started", "t2", now - 60, ""),
                event_line("exec_approval_request", "t2", now - 50, ",\"command\":\"cargo test\"")
            ),
        )
        .unwrap();

        let live_file = root.rollout("rollout-2026-11-28-live.jsonl");
        std::fs::write(
            &live_file,
            format!(
                "{}{}",
                meta_line("thread-live", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 40),
                event_line("task_started", "t3", now - 30, "")
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cold = engine.scan_codex_root(&root.0, now, true);
        assert!(cold.transitions.is_empty(), "冷启动不得产生任何通知");

        // Live: Running -> Blocked
        {
            let mut f = OpenOptions::new().append(true).open(&live_file).unwrap();
            f.write_all(
                event_line("request_user_input", "t3", now + 2, ",\"question\":\"确认继续吗？\"")
                    .as_bytes(),
            )
            .unwrap();
        }
        let live1 = engine.scan_codex_root(&root.0, now + 2, false);
        assert_eq!(live1.transitions.len(), 1);
        assert_eq!(live1.transitions[0].from, SessionPhase::Running);
        assert_eq!(live1.transitions[0].to, SessionPhase::Blocked);
        assert_eq!(live1.transitions[0].reason.as_deref(), Some("确认继续吗？"));

        // Live: Blocked -> Completed
        {
            let mut f = OpenOptions::new().append(true).open(&live_file).unwrap();
            f.write_all(event_line("task_complete", "t3", now + 5, "").as_bytes())
                .unwrap();
        }
        let live2 = engine.scan_codex_root(&root.0, now + 5, false);
        assert_eq!(live2.transitions.len(), 1);
        assert_eq!(live2.transitions[0].from, SessionPhase::Blocked);
        assert_eq!(live2.transitions[0].to, SessionPhase::Completed);
    }

    #[test]
    fn hook_overrides_rollout_for_same_turn_and_stale_running_downgrades_to_uncertain() {
        let root = TempRoot::new("hook-and-stale");
        let now = chrono::Utc::now().timestamp();
        let file = root.rollout("rollout-2026-11-28-hook.jsonl");
        std::fs::write(
            &file,
            format!(
                "{}{}",
                meta_line("thread-hk", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
                event_line("task_started", "turn-9", now - 20, "")
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let _ = engine.scan_codex_root(&root.0, now, true);

        // Hook 报告同轮次等待审批 -> 权威切换为 Hook
        let tr = engine
            .apply_hook_event(
                SessionHookEvent {
                    key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
                    turn_id: Some("turn-9".into()),
                    kind: SessionHookKind::ApprovalRequired,
                    title: None,
                    cwd: None,
                    reason: Some("需要批准网络命令".into()),
                    timestamp_ts: now + 1,
                },
                false,
            )
            .expect("Running -> Blocked via Hook should emit transition");
        assert_eq!(tr.to, SessionPhase::Blocked);

        // 随后 Rollout 写入同一 turn-9 的普通 task_started/complete 不能覆盖 Hook 的权威状态
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(event_line("task_started", "turn-9", now + 2, "").as_bytes())
                .unwrap();
        }
        let _ = engine.scan_codex_root(&root.0, now + 2, false);
        let snap = engine.snapshot(&cfg, now + 2, 1);
        assert_eq!(snap.sessions[0].phase, SessionPhase::Blocked);
        assert_eq!(snap.sessions[0].phase_source, PhaseSource::Hook);
        assert_eq!(
            snap.sessions[0].blocked_reason.as_deref(),
            Some("需要批准网络命令")
        );

        // 1. 超过 10 分钟无更新的 Running 会话降级为 Uncertain + is_stale_running = true
        let _ = engine.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
                turn_id: Some("turn-10".into()),
                kind: SessionHookKind::TurnStarted,
                title: None,
                cwd: None,
                reason: None,
                timestamp_ts: now + 10,
            },
            false,
        );
        assert_eq!(
            engine.snapshot(&cfg, now + 10, 2).sessions[0].phase,
            SessionPhase::Running
        );
        assert!(engine.tick_stale(now + 10 + STALE_RUNNING_SECS + 1));
        let stale_snap = engine.snapshot(&cfg, now + 10 + STALE_RUNNING_SECS + 1, 3);
        assert_eq!(stale_snap.sessions[0].phase, SessionPhase::Uncertain);
        assert!(stale_snap.sessions[0].is_stale_running);
        assert_eq!(stale_snap.sessions[0].phase_display_label(), "上次运行，待确认");

        // 2. 缓存恢复时，上次保存的 Running 会话同样自动降级为 Uncertain + is_stale_running = true
        let _ = engine.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
                turn_id: Some("turn-11".into()),
                kind: SessionHookKind::TurnStarted,
                title: None,
                cwd: None,
                reason: None,
                timestamp_ts: now + 700,
            },
            false,
        );
        let exported = engine.export_cache();
        let mut restored = CodexSessionEngine::new();
        restored.restore_from_cache(exported);
        let restored_snap = restored.snapshot(&cfg, now + 705, 4);
        assert_eq!(restored_snap.sessions[0].phase, SessionPhase::Uncertain);
        assert!(restored_snap.sessions[0].is_stale_running);
        assert_eq!(
            restored_snap.sessions[0].phase_display_label(),
            "上次运行，待确认"
        );
    }

    #[test]
    fn fifty_mib_rollout_cold_start_reads_bounded_bytes_and_live_append_reads_only_delta() {
        let root = TempRoot::new("50mib");
        let now = chrono::Utc::now().timestamp();
        let huge_file = root.rollout("rollout-2026-11-28-huge.jsonl");
        {
            let mut f = File::create(&huge_file).unwrap();
            // 首行模拟含 24 KiB base_instructions 的真实 Windows Codex session_meta
            let big_base = "I".repeat(24 * 1024);
            writeln!(
                f,
                "{{\"timestamp\":{},\"type\":\"session_meta\",\"payload\":{{\"id\":\"thread-huge\",\"cwd\":\"D:/work/demo-app\",\"originator\":\"codex_work_desktop\",\"source\":\"vscode\",\"thread_source\":\"user\",\"base_instructions\":\"{big_base}\"}}}}",
                now - 100
            )
            .unwrap();
            // 填充 > 50 MiB 中间工具输出行
            let pad = format!("{{\"type\":\"response_item\",\"blob\":\"{}\"}}\n", "B".repeat(65_000));
            for _ in 0..820 {
                f.write_all(pad.as_bytes()).unwrap();
            }
            f.write_all(event_line("task_started", "turn-big", now - 5, "").as_bytes())
                .unwrap();
        }
        let total_size = std::fs::metadata(&huge_file).unwrap().len();
        assert!(
            total_size > 50 * 1024 * 1024,
            "file size should exceed 50 MiB, got {total_size}"
        );

        let mut engine = CodexSessionEngine::new();
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let cold = engine.scan_codex_root(&root.0, now, true);
        let elapsed = t0.elapsed();

        assert!(
            cold.bytes_read <= COLD_TAIL_WINDOW_BYTES,
            "cold tail read must be bounded <= 1 MiB, got {}",
            cold.bytes_read
        );
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "50 MiB cold bootstrap should be fast, took {elapsed:?}"
        );
        let snap = engine.snapshot(&cfg, now, 1);
        assert_eq!(snap.sessions.len(), 1);
        assert_eq!(snap.sessions[0].key.thread_id, "thread-huge");
        assert_eq!(snap.sessions[0].phase, SessionPhase::Running);

        // 单行追加仅读取增量字节
        let append_line = event_line("task_complete", "turn-big", now + 2, "");
        {
            let mut f = OpenOptions::new().append(true).open(&huge_file).unwrap();
            f.write_all(append_line.as_bytes()).unwrap();
        }
        let live = engine.scan_codex_root(&root.0, now + 2, false);
        assert_eq!(live.bytes_read, append_line.len() as u64);
        assert_eq!(live.transitions.len(), 1);
        assert_eq!(live.transitions[0].to, SessionPhase::Completed);
    }

    #[test]
    fn bounded_eviction_prunes_old_and_caps_sessions_and_index_entries() {
        let now = 1_800_000_000i64;
        let mut engine = CodexSessionEngine::new();

        // Add an old completed session (> 7 days) and an old Running session (must survive age pruning)
        let old_done_key = SessionKey::new(AgentProvider::Codex, "thread-old-done");
        let old_run_key = SessionKey::new(AgentProvider::Codex, "thread-old-run");
        let old_blk_key = SessionKey::new(AgentProvider::Codex, "thread-old-blk");
        engine.apply_hook_event(
            SessionHookEvent {
                key: old_done_key.clone(),
                turn_id: Some("t1".into()),
                kind: SessionHookKind::TurnComplete,
                title: None,
                cwd: None,
                reason: None,
                timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
            },
            true,
        );
        engine.apply_hook_event(
            SessionHookEvent {
                key: old_run_key.clone(),
                turn_id: Some("t2".into()),
                kind: SessionHookKind::TurnStarted,
                title: None,
                cwd: None,
                reason: None,
                timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
            },
            true,
        );
        engine.apply_hook_event(
            SessionHookEvent {
                key: old_blk_key.clone(),
                turn_id: Some("t3".into()),
                kind: SessionHookKind::ApprovalRequired,
                title: None,
                cwd: None,
                reason: Some("等待审批".into()),
                timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
            },
            true,
        );

        // Add 150 recent completed sessions
        for i in 0..150i64 {
            let key = SessionKey::new(AgentProvider::Codex, format!("thread-recent-{i:03}"));
            engine.apply_hook_event(
                SessionHookEvent {
                    key,
                    turn_id: Some("t".into()),
                    kind: SessionHookKind::TurnComplete,
                    title: None,
                    cwd: None,
                    reason: None,
                    timestamp_ts: now - 1000 + i,
                },
                true,
            );
        }

        // Seed 700 unrelated index entries
        for i in 0..700i64 {
            engine.index_entries.insert(
                format!("orphan-{i:04}"),
                PersistedIndexEntry {
                    thread_name: format!("Orphan {i}"),
                    updated_at_ts: now - 10_000 + i,
                },
            );
        }

        assert!(engine.prune_bounded(now));
        assert!(!engine.sessions.contains_key(&old_done_key));
        assert!(engine.sessions.contains_key(&old_run_key));
        assert!(engine.sessions.contains_key(&old_blk_key));
        assert_eq!(engine.sessions.len(), MAX_RETAINED_SESSIONS);
        assert!(engine.index_entries.len() <= MAX_RETAINED_SESSIONS + MAX_EXTRA_INDEX_ENTRIES);
        assert!(engine.index_entries.contains_key("orphan-0699"));
        assert!(!engine.index_entries.contains_key("orphan-0000"));
    }

    #[test]
    fn live_activity_and_fresh_complete_recover_from_uncertain_without_missing_alerts() {
        let root = TempRoot::new("uncertain-complete");
        let now = chrono::Utc::now().timestamp();
        let file = root.rollout("rollout-2026-11-30-huge.jsonl");

        // 模拟超大日志文件冷启动后仅见到首行 session_meta（无 task_started），初始停留在 Uncertain
        std::fs::write(
            &file,
            meta_line(
                "thread-huge-live",
                "D:/work/pawkit",
                "codex_work_desktop",
                "\"vscode\"",
                "user",
                now - 120,
            ),
        )
        .unwrap();

        let mut engine = CodexSessionEngine::new();
        let cold = engine.scan_codex_root(&root.0, now - 10, true);
        assert!(cold.transitions.is_empty());

        // 1. Live 模式下收到带 turn_id 的 item_completed，应从 Uncertain 提升为 Running
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(event_line("item_completed", "turn-live-1", now - 5, "").as_bytes())
                .unwrap();
        }
        let act = engine.scan_codex_root(&root.0, now - 4, false);
        assert!(act.transitions.is_empty());
        let snap_run = engine.snapshot(&AiSessionsConfig { enabled: true, ..Default::default() }, now - 4, 1);
        assert_eq!(snap_run.sessions[0].phase, SessionPhase::Running);

        // 2. 收到 task_complete，必须正常触发完成提醒
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            f.write_all(event_line("task_complete", "turn-live-1", now, "").as_bytes())
                .unwrap();
        }
        let done = engine.scan_codex_root(&root.0, now + 1, false);
        assert_eq!(done.transitions.len(), 1);
        assert_eq!(done.transitions[0].to, SessionPhase::Completed);

        // 3. 即便直接从 Uncertain 收到新鲜 task_complete（例如超过 10 分钟静默降级后完成），也不得吞提醒
        let file2 = root.rollout("rollout-2026-11-30-direct.jsonl");
        std::fs::write(
            &file2,
            meta_line(
                "thread-direct-complete",
                "D:/work/pawkit",
                "codex_work_desktop",
                "\"vscode\"",
                "user",
                now - 900,
            ),
        )
        .unwrap();
        let _ = engine.scan_codex_root(&root.0, now + 2, true);
        {
            let mut f = OpenOptions::new().append(true).open(&file2).unwrap();
            f.write_all(event_line("task_complete", "turn-direct-9", now + 5, "").as_bytes())
                .unwrap();
        }
        let done2 = engine.scan_codex_root(&root.0, now + 6, false);
        assert_eq!(done2.transitions.len(), 1);
        assert_eq!(done2.transitions[0].key.thread_id, "thread-direct-complete");
        assert_eq!(done2.transitions[0].to, SessionPhase::Completed);
    }
}
