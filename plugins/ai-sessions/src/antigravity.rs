//! Antigravity（Desktop/IDE 与 `agy` CLI）本地 SQLite + `transcript.jsonl` 只读追踪引擎：
//! - 同时感知 `%USERPROFILE%\.gemini\antigravity` 与 `%USERPROFILE%\.gemini\antigravity-cli`；
//! - 通过 `db_fingerprint` 联合采样 `conversation_summaries.db` 与 `-wal`，未变更时零 SQLite 打开；
//! - 严格过滤子代理（`COALESCE(nesting_depth, 0) = 0` 且无 `parent_conversation_id`）；
//! - 结合 `not_fully_idle`、`killed` 与 `transcript.jsonl` 末尾 16 KiB 的 `WAITING` 状态精准映射运行/等待/完成/中断。

use crate::codex::{ScanOutcome, STALE_RUNNING_SECS};
use crate::model::{
    project_name_from_cwd, sanitize_thread_id, truncate_chars, user_home_dir, AgentProvider,
    AgentSession, PhaseSource, SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use crate::sqlite_ro::{db_fingerprint, ReadOnlySqlite};
use pawkit_core::jsonl_tail::open_shared_read;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const TRANSCRIPT_TAIL_BYTES: u64 = 16 * 1024;
const WAITING_CHECK_WINDOW_SECS: i64 = 15 * 60;
const LOOKBACK_SECS: i64 = 7 * 86_400;
const MAX_RETAINED_SESSIONS: usize = 64;
const FRESH_COMPLETE_FALLBACK_SECS: i64 = 300;
const WAITING_INPUT_REASON: &str = "等待你的确认或输入";

const CONVERSATION_SUMMARIES_SQL: &str = "\
SELECT conversation_id, title, preview, status, workspace_uris, last_modified_time, not_fully_idle, killed \
FROM conversation_summaries \
WHERE COALESCE(nesting_depth, 0) = 0 \
  AND (parent_conversation_id IS NULL OR parent_conversation_id = '') \
ORDER BY last_modified_time DESC \
LIMIT 32";

/// 返回默认本机 Antigravity 根目录（Desktop/IDE 与 `agy` CLI）。
pub fn default_antigravity_roots() -> Vec<PathBuf> {
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    let gemini = home.join(".gemini");
    vec![gemini.join("antigravity"), gemini.join("antigravity-cli")]
}

/// 将 `workspace_uris`（JSON 字符串数组或单 URI，如 `["file:///d%3A/idea/pawkit"]`）解析为干净路径。
pub fn parse_workspace_uris(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let uri = if trimmed.starts_with('[') {
        let arr: Vec<String> = serde_json::from_str(trimmed).ok()?;
        arr.into_iter().find(|s| !s.trim().is_empty())?
    } else {
        trimmed.to_string()
    };
    file_uri_to_local_path(&uri)
}

fn file_uri_to_local_path(uri: &str) -> Option<String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = if let Some(rest) = trimmed.strip_prefix("file:///") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest
    } else {
        trimmed
    };
    let decoded = percent_decode_utf8(body);
    let cleaned = decoded.trim();
    if cleaned.is_empty() {
        return None;
    }
    // 识别 Windows 盘符路径（例如 `d:/idea/pawkit` 或 `/d:/idea/pawkit`）
    let without_leading = cleaned.strip_prefix('/').unwrap_or(cleaned);
    let bytes = without_leading.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let rest = without_leading[2..].replace('/', "\\");
        let full = if rest.is_empty() {
            format!("{drive}:\\")
        } else {
            format!("{drive}:{rest}")
        };
        return Some(full.trim_end_matches('\\').to_string());
    }
    Some(cleaned.trim_end_matches(['/', '\\']).to_string())
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct AntigravityRow {
    conversation_id: String,
    title: String,
    preview: String,
    status: String,
    workspace_uris: String,
    last_modified_ts: i64,
    not_fully_idle: i64,
    killed: i64,
}

#[derive(Clone, Debug)]
struct AntigravitySessionRecord {
    session: AgentSession,
    root: PathBuf,
    raw_conversation_id: String,
    last_raw_status: String,
    db_phase: SessionPhase,
    was_working_in_db: bool,
    transcript_fp: Option<(u64, u64)>,
    transcript_waiting: bool,
}

/// 实例级 Antigravity 会话只读追踪引擎。
#[derive(Default)]
pub struct AntigravitySessionEngine {
    sessions: HashMap<SessionKey, AntigravitySessionRecord>,
    db_fingerprints: HashMap<PathBuf, (u64, u64, u64, u64)>,
    root_present: bool,
    last_scan_ts: Option<i64>,
}

impl AntigravitySessionEngine {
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

    pub fn scan_roots(&mut self, roots: &[PathBuf], now_ts: i64, is_cold: bool) -> ScanOutcome {
        let mut out = ScanOutcome::default();
        self.last_scan_ts = Some(now_ts);

        let existing_roots: Vec<&PathBuf> = roots.iter().filter(|p| p.is_dir()).collect();
        let present = !existing_roots.is_empty();
        if self.root_present != present {
            self.root_present = present;
            out.state_changed = true;
        }
        if !present {
            return out;
        }

        let active_roots: HashSet<PathBuf> = existing_roots.iter().map(|p| (*p).clone()).collect();
        self.db_fingerprints.retain(|db, _| {
            db.parent()
                .is_some_and(|parent| active_roots.contains(parent))
        });

        // 1. 检查每个根目录下 conversation_summaries.db（主库 + WAL）指纹，仅在变更时打开只读 SQLite
        for root in &existing_roots {
            let db_path = root.join("conversation_summaries.db");
            let Some(fp) = db_fingerprint(&db_path) else {
                continue;
            };
            if self.db_fingerprints.get(&db_path).copied() == Some(fp) {
                continue;
            }
            let Some(rows) = query_conversation_summaries(&db_path) else {
                continue;
            };
            self.db_fingerprints.insert(db_path, fp);
            let origin = origin_for_root(root);
            for row in rows {
                self.apply_db_row(root, origin, row, now_ts, is_cold, &mut out);
            }
        }

        // 2. 针对近 15 分钟内活跃或正在运行的非中断会话，检查 transcript.jsonl 尾部 WAITING 状态
        let keys_to_check: Vec<SessionKey> = self
            .sessions
            .iter()
            .filter(|(_, rec)| {
                rec.db_phase != SessionPhase::Aborted
                    && (rec.db_phase == SessionPhase::Running
                        || rec.db_phase == SessionPhase::Blocked
                        || rec.was_working_in_db
                        || rec.session.phase == SessionPhase::Running
                        || rec.session.phase == SessionPhase::Blocked
                        || now_ts.saturating_sub(rec.session.updated_at_ts)
                            <= WAITING_CHECK_WINDOW_SECS)
            })
            .map(|(k, _)| k.clone())
            .collect();

        for key in keys_to_check {
            self.refresh_transcript_waiting(&key, now_ts, is_cold, &mut out);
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

    fn apply_db_row(
        &mut self,
        root: &Path,
        origin: SessionOrigin,
        row: AntigravityRow,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let raw_id = row.conversation_id.trim();
        if raw_id.is_empty() {
            return;
        }
        let thread_id = sanitize_thread_id(raw_id, &format!("antigravity:{raw_id}"));
        let key = SessionKey::new(AgentProvider::Antigravity, thread_id);

        let cwd = parse_workspace_uris(&row.workspace_uris);
        let project_name = project_name_from_cwd(cwd.as_deref());
        let title = resolve_title(&row.title, &row.preview, &project_name, &key.thread_id);
        let raw_status = row.status.trim().to_string();
        let updated_ts = if row.last_modified_ts > 0 {
            row.last_modified_ts
        } else {
            now_ts
        };
        let db_phase = map_antigravity_phase(&raw_status, row.not_fully_idle, row.killed);

        // 防止 `.gemini\antigravity-cli` 同步镜像行（旧时间戳或空 status 且 not_fully_idle=0）覆盖活跃桌面会话
        if let Some(existing) = self.sessions.get(&key) {
            let row_is_empty_idle =
                raw_status.is_empty() && row.not_fully_idle == 0 && row.killed == 0;
            let existing_is_empty_stub =
                existing.last_raw_status.is_empty() && existing.db_phase == SessionPhase::Uncertain;
            let same_root_phase_transition =
                existing.root == root && db_phase != existing.db_phase;
            let stale_older = updated_ts < existing.session.updated_at_ts
                && !same_root_phase_transition
                && !(existing_is_empty_stub && !row_is_empty_idle);
            let stale_equal_empty = updated_ts == existing.session.updated_at_ts
                && row_is_empty_idle
                && !existing.last_raw_status.is_empty();
            let cross_root_empty_clobber = row_is_empty_idle
                && (existing.session.phase != SessionPhase::Uncertain || existing.was_working_in_db)
                && existing.root != root;
            if stale_older || stale_equal_empty || cross_root_empty_clobber {
                return;
            }
        }

        let existing_was_working = self
            .sessions
            .get(&key)
            .is_some_and(|r| r.was_working_in_db);
        let is_recent_for_wait = db_phase != SessionPhase::Aborted
            && (db_phase == SessionPhase::Running
                || db_phase == SessionPhase::Blocked
                || existing_was_working
                || now_ts.saturating_sub(updated_ts) <= WAITING_CHECK_WINDOW_SECS);
        let transcript_path = transcript_path_for(root, raw_id);
        let (transcript_fp, transcript_waiting) = if is_recent_for_wait {
            let fp = file_len_mtime_ns(&transcript_path);
            let existing_fp = self.sessions.get(&key).and_then(|r| r.transcript_fp);
            if fp.is_some() && fp == existing_fp {
                (
                    fp,
                    self.sessions
                        .get(&key)
                        .is_some_and(|r| r.transcript_waiting),
                )
            } else {
                let waiting = fp
                    .is_some()
                    .then(|| transcript_tail_is_waiting(&transcript_path))
                    .unwrap_or(false);
                (fp, waiting)
            }
        } else {
            (None, false)
        };

        let effective_phase = if transcript_waiting && db_phase != SessionPhase::Aborted {
            SessionPhase::Blocked
        } else {
            db_phase
        };
        let blocked_reason = if effective_phase == SessionPhase::Blocked {
            Some(WAITING_INPUT_REASON.to_string())
        } else {
            None
        };

        let rec = self.sessions.entry(key.clone()).or_insert_with(|| {
            out.state_changed = true;
            AntigravitySessionRecord {
                session: AgentSession {
                    key: key.clone(),
                    origin,
                    title: title.clone(),
                    cwd: cwd.clone(),
                    project_name: project_name.clone(),
                    phase: SessionPhase::Uncertain,
                    phase_source: PhaseSource::Rollout,
                    blocked_reason: None,
                    active_turn_id: None,
                    started_at_ts: updated_ts,
                    updated_at_ts: updated_ts,
                    can_jump: false,
                    is_stale_running: false,
                },
                root: root.to_path_buf(),
                raw_conversation_id: raw_id.to_string(),
                last_raw_status: String::new(),
                db_phase: SessionPhase::Uncertain,
                was_working_in_db: false,
                transcript_fp,
                transcript_waiting,
            }
        });

        let prev_phase = rec.session.phase;
        let prev_stale = rec.session.is_stale_running;
        let prev_updated = rec.session.updated_at_ts;
        let prev_title = rec.session.title.clone();
        let prev_reason = rec.session.blocked_reason.clone();
        let was_working_in_db = rec.was_working_in_db;

        let completed_from_work = !is_cold
            && db_phase == SessionPhase::Completed
            && effective_phase == SessionPhase::Completed
            && (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
                || was_working_in_db);
        let ev_ts = if completed_from_work {
            updated_ts.max(now_ts)
        } else {
            updated_ts
        };

        rec.root = root.to_path_buf();
        rec.raw_conversation_id = raw_id.to_string();
        rec.last_raw_status = raw_status;
        rec.db_phase = db_phase;
        if matches!(db_phase, SessionPhase::Running | SessionPhase::Blocked)
            || effective_phase == SessionPhase::Blocked
        {
            rec.was_working_in_db = true;
        } else if matches!(db_phase, SessionPhase::Completed | SessionPhase::Aborted) {
            rec.was_working_in_db = false;
        }
        rec.transcript_fp = transcript_fp;
        rec.transcript_waiting = transcript_waiting;
        rec.session.origin = origin;
        if !title.is_empty() {
            rec.session.title = title;
        }
        if cwd.is_some() {
            rec.session.cwd = cwd;
            rec.session.project_name = project_name;
        }
        rec.session.phase = effective_phase;
        rec.session.blocked_reason = blocked_reason;
        rec.session.is_stale_running = false;
        if ev_ts > rec.session.updated_at_ts {
            rec.session.updated_at_ts = ev_ts;
        }

        let phase_changed =
            rec.session.phase != prev_phase || rec.session.is_stale_running != prev_stale;
        let changed = phase_changed
            || rec.session.updated_at_ts != prev_updated
            || rec.session.title != prev_title
            || rec.session.blocked_reason != prev_reason;

        if phase_changed {
            out.phase_changed = true;
        }
        if changed {
            out.state_changed = true;
        }

        maybe_push_transition(
            &rec.session,
            prev_phase,
            completed_from_work,
            ev_ts,
            now_ts,
            is_cold,
            &mut out.transitions,
        );
    }

    fn refresh_transcript_waiting(
        &mut self,
        key: &SessionKey,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let Some(rec) = self.sessions.get_mut(key) else {
            return;
        };
        let transcript_path = transcript_path_for(&rec.root, &rec.raw_conversation_id);
        let fp = file_len_mtime_ns(&transcript_path);
        if fp == rec.transcript_fp {
            return;
        }
        rec.transcript_fp = fp;
        let waiting = fp
            .is_some()
            .then(|| transcript_tail_is_waiting(&transcript_path))
            .unwrap_or(false);
        if waiting == rec.transcript_waiting {
            return;
        }
        rec.transcript_waiting = waiting;

        let prev_phase = rec.session.phase;
        let new_phase = if waiting && rec.db_phase != SessionPhase::Aborted {
            SessionPhase::Blocked
        } else {
            rec.db_phase
        };
        if new_phase == prev_phase {
            return;
        }
        rec.session.phase = new_phase;
        rec.session.blocked_reason = if new_phase == SessionPhase::Blocked {
            Some(WAITING_INPUT_REASON.to_string())
        } else {
            None
        };
        rec.session.is_stale_running = false;
        if now_ts > rec.session.updated_at_ts {
            rec.session.updated_at_ts = now_ts;
        }
        out.state_changed = true;
        out.phase_changed = true;

        maybe_push_transition(
            &rec.session,
            prev_phase,
            false,
            now_ts,
            now_ts,
            is_cold,
            &mut out.transitions,
        );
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

fn origin_for_root(root: &Path) -> SessionOrigin {
    let is_cli = root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().contains("cli"));
    if is_cli {
        SessionOrigin::Cli
    } else {
        SessionOrigin::Ide
    }
}

fn map_antigravity_phase(status: &str, not_fully_idle: i64, killed: i64) -> SessionPhase {
    let upper = status.trim().to_ascii_uppercase();
    if killed != 0 || upper == "CASCADE_RUN_STATUS_CANCELING" || upper == "CASCADE_RUN_STATUS_CANCELED"
    {
        return SessionPhase::Aborted;
    }
    if upper.contains("WAITING")
        || upper == "CASCADE_RUN_STATUS_NEEDS_INPUT"
        || upper.contains("NEEDS_INPUT")
    {
        return SessionPhase::Blocked;
    }
    if not_fully_idle != 0
        || upper == "CASCADE_RUN_STATUS_RUNNING"
        || upper == "CASCADE_RUN_STATUS_BUSY"
    {
        return SessionPhase::Running;
    }
    if upper == "CASCADE_RUN_STATUS_IDLE" {
        return SessionPhase::Completed;
    }
    SessionPhase::Uncertain
}

fn resolve_title(title: &str, preview: &str, project_name: &str, thread_id: &str) -> String {
    let t = truncate_chars(title, 48);
    if !t.is_empty() {
        return t;
    }
    let p = truncate_chars(preview, 48);
    if !p.is_empty() {
        return p;
    }
    if !project_name.is_empty() {
        return project_name.to_string();
    }
    let short: String = thread_id.chars().take(8).collect();
    format!("Antigravity · {short}")
}

fn maybe_push_transition(
    session: &AgentSession,
    prev_phase: SessionPhase,
    completed_from_work: bool,
    ev_ts: i64,
    now_ts: i64,
    is_cold: bool,
    out: &mut Vec<SessionTransition>,
) {
    if is_cold {
        return;
    }
    if session.phase == SessionPhase::Aborted {
        return;
    }
    let fresh_uncertain_complete = prev_phase == SessionPhase::Uncertain
        && now_ts.saturating_sub(ev_ts) <= FRESH_COMPLETE_FALLBACK_SECS;
    let notify_complete = (matches!(prev_phase, SessionPhase::Running | SessionPhase::Blocked)
        || completed_from_work
        || fresh_uncertain_complete)
        && session.phase == SessionPhase::Completed;
    let notify_blocked =
        prev_phase != SessionPhase::Blocked && session.phase == SessionPhase::Blocked;
    if notify_complete || notify_blocked {
        out.push(SessionTransition {
            key: session.key.clone(),
            title: session.title.clone(),
            project_name: session.project_name.clone(),
            from: prev_phase,
            to: session.phase,
            reason: session.blocked_reason.clone(),
            timestamp_ts: ev_ts,
        });
    }
}

fn query_conversation_summaries(db_path: &Path) -> Option<Vec<AntigravityRow>> {
    let db = ReadOnlySqlite::open(db_path)?;
    let mut rows = Vec::new();
    let ok = db.query_rows(CONVERSATION_SUMMARIES_SQL, |row| {
        let Some(conversation_id) = row.text(0).filter(|s| !s.trim().is_empty()) else {
            return;
        };
        rows.push(AntigravityRow {
            conversation_id,
            title: row.text(1).unwrap_or_default(),
            preview: row.text(2).unwrap_or_default(),
            status: row.text(3).unwrap_or_default(),
            workspace_uris: row.text(4).unwrap_or_default(),
            last_modified_ts: row.timestamp_secs(5).unwrap_or(0),
            not_fully_idle: row.int64(6).unwrap_or(0),
            killed: row.int64(7).unwrap_or(0),
        });
    });
    ok.then_some(rows)
}

fn transcript_path_for(root: &Path, conversation_id: &str) -> PathBuf {
    root.join("brain")
        .join(conversation_id)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

fn file_len_mtime_ns(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0);
    Some((meta.len(), mtime_ns))
}

fn transcript_tail_is_waiting(path: &Path) -> bool {
    let Ok(mut file) = open_shared_read(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    let len = meta.len();
    if len == 0 {
        return false;
    }
    let start = len.saturating_sub(TRANSCRIPT_TAIL_BYTES);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let mut buf = Vec::with_capacity((len - start).min(TRANSCRIPT_TAIL_BYTES) as usize);
    if file.read_to_end(&mut buf).is_err() {
        return false;
    }
    let slice = if start > 0 {
        match buf.iter().position(|&b| b == b'\n') {
            Some(pos) => &buf[pos + 1..],
            None => &buf[..],
        }
    } else {
        &buf[..]
    };
    let text = String::from_utf8_lossy(slice);
    for raw_line in text.lines().rev() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if let Some(status) = v
            .get("status")
            .or_else(|| v.pointer("/metadata/status"))
            .or_else(|| v.pointer("/step/status"))
            .and_then(|x| x.as_str())
        {
            let up = status.trim().to_ascii_uppercase();
            return up.contains("WAITING") || up.contains("NEEDS_INPUT");
        }
        if let Some(role) = v.get("role").or_else(|| v.get("type")).and_then(|x| x.as_str()) {
            if !role.trim().is_empty() {
                return false;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempAgyDir(PathBuf);
    impl TempAgyDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-antigravity-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempAgyDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn workspace_uris_parses_windows_file_uri_and_percent_encoding() {
        let cwd = parse_workspace_uris(r#"["file:///d%3A/idea/pawkit"]"#).unwrap();
        assert_eq!(cwd, r"D:\idea\pawkit");
        assert_eq!(project_name_from_cwd(Some(&cwd)), "pawkit");

        let spaces = parse_workspace_uris(r#"["file:///c%3A/Users/dev/My%20Project/"]"#).unwrap();
        assert_eq!(spaces, r"C:\Users\dev\My Project");
        assert_eq!(project_name_from_cwd(Some(&spaces)), "My Project");
    }

    #[cfg(windows)]
    #[test]
    fn antigravity_sqlite_tracks_subagent_filter_not_fully_idle_waiting_complete_and_aborted() {
        use crate::sqlite_ro::{create_test_db, exec_test_sql};

        let dir = TempAgyDir::new("lifecycle");
        let root = dir.0.join("antigravity");
        let db_path = root.join("conversation_summaries.db");
        let now = chrono::Utc::now().timestamp();

        create_test_db(
            &db_path,
            &format!(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT,
                    preview TEXT,
                    status TEXT,
                    workspace_uris TEXT,
                    last_modified_time INTEGER,
                    not_fully_idle INTEGER,
                    killed INTEGER,
                    nesting_depth INTEGER,
                    parent_conversation_id TEXT
                 );
                 INSERT INTO conversation_summaries VALUES
                    ('conv-main-1', '重构多平台会话引擎', 'preview', 'CASCADE_RUN_STATUS_IDLE', '[\"file:///d%3A/idea/pawkit\"]', {}, 1, 0, 0, NULL),
                    ('conv-sub-1', '子代理任务', 'sub', 'CASCADE_RUN_STATUS_RUNNING', '[\"file:///d%3A/idea/pawkit\"]', {}, 1, 0, 1, 'conv-main-1'),
                    ('conv-sub-2', '子代理2', 'sub2', 'CASCADE_RUN_STATUS_RUNNING', '[\"file:///d%3A/idea/pawkit\"]', {}, 1, 0, 0, 'conv-main-1'),
                    ('conv-killed', '被中止的任务', 'aborted', 'CASCADE_RUN_STATUS_IDLE', '[\"file:///d%3A/idea/pawkit\"]', {}, 0, 1, 0, '');",
                now - 10,
                now - 5,
                now - 4,
                now - 3
            ),
        )
        .unwrap();

        let mut engine = AntigravitySessionEngine::new();
        let cold = engine.scan_roots(std::slice::from_ref(&root), now, true);
        assert!(cold.transitions.is_empty(), "cold start must stay silent");
        assert!(engine.root_present());

        // 子代理被 SQL 过滤，仅保留主会话与 killed 会话
        let sessions = engine.sessions_vec();
        assert_eq!(sessions.len(), 2);
        let main = sessions
            .iter()
            .find(|s| s.key.thread_id == "conv-main-1")
            .unwrap();
        assert_eq!(main.key.provider, AgentProvider::Antigravity);
        assert_eq!(main.phase, SessionPhase::Running, "not_fully_idle=1 must stay Running");
        assert_eq!(main.project_name, "pawkit");
        assert_eq!(main.cwd.as_deref(), Some(r"D:\idea\pawkit"));

        let killed = sessions
            .iter()
            .find(|s| s.key.thread_id == "conv-killed")
            .unwrap();
        assert_eq!(killed.phase, SessionPhase::Aborted);

        // 写入 transcript.jsonl WAITING 记录（不改 DB）-> 立即升级为 Blocked 并发出提醒
        let transcript = transcript_path_for(&root, "conv-main-1");
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(
            &transcript,
            "{\"step\":1,\"status\":\"DONE\"}\n{\"step\":2,\"status\":\"WAITING\"}\n",
        )
        .unwrap();
        let wait_out = engine.scan_roots(std::slice::from_ref(&root), now + 2, false);
        assert_eq!(wait_out.transitions.len(), 1);
        assert_eq!(wait_out.transitions[0].to, SessionPhase::Blocked);
        assert_eq!(
            wait_out.transitions[0].reason.as_deref(),
            Some(WAITING_INPUT_REASON)
        );

        // transcript 恢复非 WAITING 且 DB not_fully_idle 归零 -> Completed 并触发完成提醒
        std::fs::write(
            &transcript,
            "{\"step\":1,\"status\":\"DONE\"}\n{\"step\":2,\"status\":\"WAITING\"}\n{\"step\":3,\"status\":\"DONE\"}\n",
        )
        .unwrap();
        exec_test_sql(
            &db_path,
            &format!(
                "UPDATE conversation_summaries SET not_fully_idle = 0, last_modified_time = {} WHERE conversation_id = 'conv-main-1';",
                now + 8
            ),
        )
        .unwrap();
        // 确保文件时间戳或长度变化被识别
        let done_out = engine.scan_roots(std::slice::from_ref(&root), now + 8, false);
        assert_eq!(done_out.transitions.len(), 1);
        assert_eq!(done_out.transitions[0].to, SessionPhase::Completed);

        // 新增 CANCELING 会话 -> Aborted，绝不弹窗提醒
        exec_test_sql(
            &db_path,
            &format!(
                "INSERT INTO conversation_summaries VALUES ('conv-cancel', '取消中', '', 'CASCADE_RUN_STATUS_CANCELING', '[\"file:///d%3A/idea/pawkit\"]', {}, 0, 0, 0, NULL);",
                now + 12
            ),
        )
        .unwrap();
        let cancel_out = engine.scan_roots(std::slice::from_ref(&root), now + 12, false);
        assert!(cancel_out.transitions.is_empty());
        let cancel_sess = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-cancel")
            .unwrap();
        assert_eq!(cancel_sess.phase, SessionPhase::Aborted);

        // Stale running 降级校验
        exec_test_sql(
            &db_path,
            &format!(
                "UPDATE conversation_summaries SET status = 'CASCADE_RUN_STATUS_RUNNING', not_fully_idle = 1, last_modified_time = {} WHERE conversation_id = 'conv-main-1';",
                now + 20
            ),
        )
        .unwrap();
        let _ = engine.scan_roots(std::slice::from_ref(&root), now + 20, false);
        assert!(engine.tick_stale(now + 20 + STALE_RUNNING_SECS + 5));
        let stale = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-main-1")
            .unwrap();
        assert_eq!(stale.phase, SessionPhase::Uncertain);
        assert!(stale.is_stale_running);
    }

    #[test]
    fn map_antigravity_phase_maps_waiting_and_needs_input_variants_to_blocked() {
        for raw in [
            "CASCADE_RUN_STATUS_WAITING",
            "CASCADE_RUN_STATUS_WAITING_FOR_USER",
            "CASCADE_RUN_STATUS_NEEDS_INPUT",
            "cascade_run_status_waiting",
            "waiting_for_approval",
        ] {
            assert_eq!(
                map_antigravity_phase(raw, 0, 0),
                SessionPhase::Blocked,
                "status {raw} with not_fully_idle=0 must be Blocked"
            );
            assert_eq!(
                map_antigravity_phase(raw, 1, 0),
                SessionPhase::Blocked,
                "status {raw} with not_fully_idle=1 must still be Blocked"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn antigravity_cli_mirror_never_clobbers_live_desktop_and_frozen_subagent_completion_emits() {
        use crate::sqlite_ro::{create_test_db, exec_test_sql};

        let dir = TempAgyDir::new("cli-clobber-and-frozen-ts");
        let desktop_root = dir.0.join("antigravity");
        let cli_root = dir.0.join("antigravity-cli");
        let desktop_db = desktop_root.join("conversation_summaries.db");
        let cli_db = cli_root.join("conversation_summaries.db");
        let roots = vec![desktop_root.clone(), cli_root.clone()];
        let t0 = 1_800_000_000i64;

        let ddl = "PRAGMA journal_mode=WAL;
                   CREATE TABLE conversation_summaries (
                      conversation_id TEXT PRIMARY KEY,
                      title TEXT,
                      preview TEXT,
                      status TEXT,
                      workspace_uris TEXT,
                      last_modified_time INTEGER,
                      not_fully_idle INTEGER,
                      killed INTEGER,
                      nesting_depth INTEGER,
                      parent_conversation_id TEXT
                   );";

        // Desktop has an active session (not_fully_idle=1) and a DB-WAITING session
        create_test_db(
            &desktop_db,
            &format!(
                "{ddl}
                 INSERT INTO conversation_summaries VALUES
                    ('conv-shared', '并发子代理主任务', 'preview', 'CASCADE_RUN_STATUS_IDLE', '[\"file:///d%3A/idea/pawkit\"]', {}, 1, 0, 0, NULL),
                    ('conv-wait-db', '等待确认迁移', 'preview', 'CASCADE_RUN_STATUS_WAITING_FOR_USER', '[\"file:///d%3A/idea/pawkit\"]', {}, 1, 0, 0, NULL);",
                t0 - 20,
                t0 - 15
            ),
        )
        .unwrap();

        // antigravity-cli has synced mirror rows with older/equal/newer timestamps, empty status="", not_fully_idle=0
        create_test_db(
            &cli_db,
            &format!(
                "{ddl}
                 INSERT INTO conversation_summaries VALUES
                    ('conv-shared', '并发子代理主任务', '', '', '[\"file:///d%3A/idea/pawkit\"]', {}, 0, 0, 0, NULL),
                    ('conv-wait-db', '等待确认迁移', '', '', '[\"file:///d%3A/idea/pawkit\"]', {}, 0, 0, 0, NULL);",
                t0 - 60,
                t0 - 15
            ),
        )
        .unwrap();

        let mut engine = AntigravitySessionEngine::new();
        let cold = engine.scan_roots(&roots, t0, true);
        assert!(cold.transitions.is_empty());

        let s_shared = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-shared")
            .unwrap();
        assert_eq!(s_shared.phase, SessionPhase::Running);
        assert_eq!(s_shared.origin, SessionOrigin::Ide);

        let s_wait = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-wait-db")
            .unwrap();
        assert_eq!(s_wait.phase, SessionPhase::Blocked);
        assert_eq!(s_wait.origin, SessionOrigin::Ide);

        // Even if ONLY antigravity-cli DB updates with equal or newer timestamp while status="" and not_fully_idle=0,
        // it must NEVER overwrite Desktop session phase, origin, or root!
        exec_test_sql(
            &cli_db,
            &format!(
                "UPDATE conversation_summaries SET last_modified_time = {} WHERE conversation_id = 'conv-shared';",
                t0 + 50
            ),
        )
        .unwrap();
        let cli_poll = engine.scan_roots(&roots, t0 + 50, false);
        assert!(cli_poll.transitions.is_empty());
        let s_after_cli = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-shared")
            .unwrap();
        assert_eq!(s_after_cli.phase, SessionPhase::Running);
        assert_eq!(s_after_cli.origin, SessionOrigin::Ide);

        // Simulate >10m subagent run: tick_stale downgrades Running -> Uncertain while parent last_modified_time stays frozen at t0 - 20
        let t_stale = t0 + STALE_RUNNING_SECS + 120;
        assert!(engine.tick_stale(t_stale));
        let s_staled = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-shared")
            .unwrap();
        assert_eq!(s_staled.phase, SessionPhase::Uncertain);

        // Subagents finish at t_done: not_fully_idle flips 1 -> 0 WITHOUT advancing last_modified_time (still t0 - 20!)
        let t_done = t_stale + 60;
        exec_test_sql(
            &desktop_db,
            "UPDATE conversation_summaries SET not_fully_idle = 0 WHERE conversation_id = 'conv-shared';",
        )
        .unwrap();
        let done_out = engine.scan_roots(&roots, t_done, false);
        assert_eq!(done_out.transitions.len(), 1, "must emit Completed even after >10m frozen timestamp");
        assert_eq!(done_out.transitions[0].key.thread_id, "conv-shared");
        assert_eq!(done_out.transitions[0].to, SessionPhase::Completed);
        assert_eq!(done_out.transitions[0].timestamp_ts, t_done);

        let s_done = engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.thread_id == "conv-shared")
            .unwrap();
        assert_eq!(s_done.phase, SessionPhase::Completed);
        assert_eq!(s_done.updated_at_ts, t_done);

        // Touching another row in desktop_db must NOT re-emit a duplicate Completed transition for conv-shared
        exec_test_sql(
            &desktop_db,
            &format!(
                "UPDATE conversation_summaries SET status = 'CASCADE_RUN_STATUS_IDLE', not_fully_idle = 0, last_modified_time = {} WHERE conversation_id = 'conv-wait-db';",
                t_done + 5
            ),
        )
        .unwrap();
        let next_out = engine.scan_roots(&roots, t_done + 5, false);
        assert_eq!(next_out.transitions.len(), 1);
        assert_eq!(next_out.transitions[0].key.thread_id, "conv-wait-db");
    }
}
