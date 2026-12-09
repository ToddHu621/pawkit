//! OpenCode（Tier 1 SQLite）只读扫描模块：`~/.local/share/opencode/opencode*.db`。

use super::{ExtraAgentsEngine, UpsertArgs};
use crate::codex::ScanOutcome;
use crate::model::{
    sanitize_thread_id, truncate_chars, AgentProvider, SessionKey, SessionOrigin, SessionPhase,
};
use crate::sqlite_ro::{db_fingerprint, ReadOnlySqlite, SqlParam};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 1. OpenCode (SQLite)
    // -------------------------------------------------------------------------
    pub(super) fn scan_opencode(
        &mut self,
        dir: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut db_paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        let lower = n.to_ascii_lowercase();
                        lower.starts_with("opencode") && lower.ends_with(".db")
                    })
            })
            .collect();
        db_paths.sort();

        for db_path in db_paths {
            let Some(fp) = db_fingerprint(&db_path) else {
                continue;
            };
            if self.sqlite_fps.get(&db_path).copied() == Some(fp) {
                continue;
            }
            let Some(db) = ReadOnlySqlite::open(&db_path) else {
                continue;
            };
            let mut msg_cols = HashSet::new();
            let _ = db.query_rows("PRAGMA table_info(message)", |row| {
                if let Some(name) = row.text(1) {
                    msg_cols.insert(name.to_ascii_lowercase());
                }
            });
            let msg_updated_expr = if msg_cols.contains("time_updated") {
                "time_updated"
            } else {
                "time_created"
            };
            let msg_sql = format!(
                "SELECT json_extract(data, '$.role'), \
                        json_extract(data, '$.time.completed'), \
                        json_extract(data, '$.finish'), \
                        json_extract(data, '$.error'), \
                        {msg_updated_expr}, \
                        time_created \
                 FROM message \
                 WHERE session_id = ?1 \
                 ORDER BY time_created DESC, rowid DESC \
                 LIMIT 1"
            );

            let mut rows = Vec::new();
            let ok = db.query_rows(
                "SELECT id, title, directory, time_created, time_updated \
                 FROM session \
                 WHERE (parent_id IS NULL OR parent_id = '') \
                   AND time_archived IS NULL \
                 ORDER BY time_updated DESC \
                 LIMIT 32",
                |row| {
                    let Some(id) = row.text(0).filter(|s| !s.trim().is_empty()) else {
                        return;
                    };
                    rows.push((
                        id,
                        row.text(1).unwrap_or_default(),
                        row.text(2).unwrap_or_default(),
                        row.timestamp_secs(3).unwrap_or(0),
                        row.timestamp_secs(4).unwrap_or(0),
                    ));
                },
            );
            if !ok {
                continue;
            }
            self.sqlite_fps.insert(db_path, fp);

            type OpenCodeMsgInfo = (String, Option<i64>, String, Option<String>, i64);
            for (raw_id, title, directory, created_ts, updated_ts) in rows {
                let mut msg_info: Option<OpenCodeMsgInfo> = None;
                let _ = db.query_rows_params(&msg_sql, &[SqlParam::Text(&raw_id)], |row| {
                    let m_upd = row
                        .timestamp_secs(4)
                        .unwrap_or(0)
                        .max(row.timestamp_secs(5).unwrap_or(0));
                    msg_info = Some((
                        row.text(0).unwrap_or_default(),
                        row.timestamp_secs(1),
                        row.text(2).unwrap_or_default(),
                        row.text(3),
                        m_upd,
                    ));
                });

                let (phase, reason, msg_updated_ts, completed_ts) = match msg_info {
                    Some((role, comp_opt, finish, err, m_upd)) => {
                        let (p, r) =
                            map_opencode_message_phase(&role, comp_opt, &finish, err.as_deref());
                        (p, r, m_upd, comp_opt.unwrap_or(0))
                    }
                    None => (SessionPhase::Uncertain, None, 0, 0),
                };

                let tid = sanitize_thread_id(&raw_id, &format!("opencode:{raw_id}"));
                let key = SessionKey::new(AgentProvider::OpenCode, tid);
                let cwd = (!directory.trim().is_empty()).then_some(directory);
                let combined_ts = updated_ts.max(msg_updated_ts).max(completed_ts);
                let mut ts = if combined_ts > 0 { combined_ts } else { now_ts };
                if !is_cold
                    && phase == SessionPhase::Completed
                    && self.was_working.contains(&key)
                {
                    ts = ts.max(now_ts);
                }
                let started = if created_ts > 0 { created_ts } else { ts };
                let title_opt = (!title.trim().is_empty()).then_some(truncate_chars(&title, 48));

                self.upsert_session(
                    UpsertArgs {
                        key,
                        origin: SessionOrigin::Cli,
                        title: title_opt,
                        cwd,
                        phase,
                        blocked_reason: reason,
                        notice: None,
                        started_ts: started,
                        updated_ts: ts,
                    },
                    now_ts,
                    is_cold,
                    out,
                );
            }
        }
    }
}

fn map_opencode_message_phase(
    role: &str,
    completed_ts: Option<i64>,
    finish: &str,
    error: Option<&str>,
) -> (SessionPhase, Option<String>) {
    let r = role.trim().to_ascii_lowercase();
    let f = finish.trim().to_ascii_lowercase();
    if r == "user" {
        return (SessionPhase::Running, None);
    }
    if r == "assistant" {
        if error.is_some_and(|e| !e.trim().is_empty() && e.trim() != "null")
            || matches!(f.as_str(), "cancelled" | "canceled" | "aborted" | "error")
        {
            return (SessionPhase::Aborted, None);
        }
        if matches!(
            f.as_str(),
            "permission" | "question" | "input_required" | "waiting"
        ) {
            return (SessionPhase::Blocked, Some("等待你的确认或输入".into()));
        }
        if matches!(f.as_str(), "tool-calls" | "tool_calls" | "tool_use") {
            return (SessionPhase::Running, None);
        }
        if completed_ts.is_some() || matches!(f.as_str(), "stop" | "end_turn" | "length") {
            return (SessionPhase::Completed, None);
        }
        return (SessionPhase::Running, None);
    }
    (SessionPhase::Uncertain, None)
}
