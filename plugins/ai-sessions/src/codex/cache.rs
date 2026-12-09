//! Codex 引擎持久化缓存类型与导出/恢复逻辑（`PersistedEngineCache`）。

use super::engine::{CodexSessionEngine, RolloutFileState, SessionRecord, MAX_CLOSED_TURNS};
use crate::model::{
    build_deep_link_uri, validate_thread_id, AgentSession, SessionKey, SessionOrigin, SessionPhase,
};
use pawkit_core::jsonl_tail::TailCursor;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

const CACHE_SCHEMA_VERSION: u32 = 1;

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

impl CodexSessionEngine {
    pub fn export_cache(&self) -> PersistedEngineCache {
        let sessions = self
            .sessions
            .values()
            .map(|r| {
                let mut session = r.session.clone();
                session.blocked_reason = None;
                PersistedSessionRecord {
                    session,
                    closed_turns: r.closed_turns.iter().cloned().collect(),
                    hook_turn_id: r.hook_turn_id.clone(),
                    hook_ts: r.hook_ts,
                    has_explicit_title: r.has_explicit_title,
                }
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
            if !validate_thread_id(&rec.session.key.thread_id)
                || rec.session.key.thread_id.starts_with("wpn-")
            {
                continue;
            }
            if matches!(rec.session.phase, SessionPhase::Running | SessionPhase::Blocked) {
                rec.session.phase = SessionPhase::Uncertain;
                rec.session.is_stale_running = true;
            }
            rec.session.blocked_reason = None;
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
                    pending_requests: HashMap::new(),
                },
            );
        }
        self.cap_sessions_and_index();
    }
}
