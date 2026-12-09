//! Cline & Roo Code（Tier 1）只读扫描模块：
//! - CLI `~/.cline/data/db/sessions.db` 只读 SQLite；
//! - IDE 扩展 `ui_messages.json` 末尾 32 KiB 逆向尾部 JSON 对象解析。

use super::{file_fp_tuple, ExtraAgentsEngine, UpsertArgs, LOOKBACK_SECS};
use crate::codex::ScanOutcome;
use crate::model::{
    parse_flexible_timestamp, sanitize_thread_id, truncate_chars, AgentProvider, SessionKey,
    SessionOrigin, SessionPhase,
};
use crate::sqlite_ro::{db_fingerprint, ReadOnlySqlite};
use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
use pawkit_core::jsonl_tail::open_shared_read;
use serde_json::Value;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub(super) const CLINE_UI_TAIL_BYTES: u64 = 32 * 1024;

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 2A. Cline CLI SQLite
    // -------------------------------------------------------------------------
    pub(super) fn scan_cline_cli_db(
        &mut self,
        db_path: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let Some(fp) = db_fingerprint(db_path) else {
            return;
        };
        if self.sqlite_fps.get(db_path).copied() == Some(fp) {
            return;
        }
        let Some(db) = ReadOnlySqlite::open(db_path) else {
            return;
        };

        let mut cols = HashSet::new();
        let _ = db.query_rows("PRAGMA table_info(sessions)", |row| {
            if let Some(name) = row.text(1) {
                cols.insert(name.to_ascii_lowercase());
            }
        });
        if cols.is_empty() {
            return;
        }
        let id_col = pick_col(&cols, &["id", "session_id", "task_id"]).unwrap_or("id");
        let title_col = pick_col(&cols, &["title", "name", "prompt"]).unwrap_or("''");
        let cwd_col = pick_col(&cols, &["cwd", "workspace_path", "directory"]).unwrap_or("''");
        let status_col = pick_col(&cols, &["status", "state"]).unwrap_or("''");
        let updated_col_opt = pick_col(
            &cols,
            &["updated_at", "last_modified_at", "updatedat", "timestamp", "ts"],
        );
        let created_col_opt = pick_col(&cols, &["created_at", "started_at", "createdat"]);
        let updated_expr = updated_col_opt.unwrap_or("0");
        let created_expr = created_col_opt.or(updated_col_opt).unwrap_or("0");
        let order_col = updated_col_opt.or(created_col_opt).unwrap_or("rowid");
        let where_clause = if cols.contains("is_subagent") {
            "WHERE COALESCE(is_subagent, 0) = 0"
        } else {
            ""
        };
        let sql = format!(
            "SELECT {id_col}, {title_col}, {cwd_col}, {status_col}, {created_expr}, {updated_expr} \
             FROM sessions {where_clause} ORDER BY {order_col} DESC LIMIT 24"
        );

        let mut rows = Vec::new();
        let mut ok = db.query_rows(&sql, |row| {
            let Some(id) = row.text(0).filter(|s| !s.trim().is_empty()) else {
                return;
            };
            rows.push((
                id,
                row.text(1).unwrap_or_default(),
                row.text(2).unwrap_or_default(),
                row.text(3).unwrap_or_default(),
                row.timestamp_secs(4).unwrap_or(0),
                row.timestamp_secs(5).unwrap_or(0),
            ));
        });
        if !ok && order_col == "rowid" {
            rows.clear();
            let fallback_sql = format!(
                "SELECT {id_col}, {title_col}, {cwd_col}, {status_col}, {created_expr}, {updated_expr} \
                 FROM sessions {where_clause} ORDER BY {id_col} DESC LIMIT 24"
            );
            ok = db.query_rows(&fallback_sql, |row| {
                let Some(id) = row.text(0).filter(|s| !s.trim().is_empty()) else {
                    return;
                };
                rows.push((
                    id,
                    row.text(1).unwrap_or_default(),
                    row.text(2).unwrap_or_default(),
                    row.text(3).unwrap_or_default(),
                    row.timestamp_secs(4).unwrap_or(0),
                    row.timestamp_secs(5).unwrap_or(0),
                ));
            });
        }
        if !ok {
            return;
        }
        self.sqlite_fps.insert(db_path.to_path_buf(), fp);

        for (raw_id, title, cwd, status, created_ts, updated_ts) in rows {
            let (phase, reason) = map_cline_cli_status(&status);
            let tid = sanitize_thread_id(&raw_id, &format!("cline-cli:{raw_id}"));
            let key = SessionKey::new(AgentProvider::Cline, tid);
            let ts = if updated_ts > 0 { updated_ts } else { now_ts };
            let started = if created_ts > 0 { created_ts } else { ts };
            self.upsert_session(
                UpsertArgs {
                    key,
                    origin: SessionOrigin::Cli,
                    title: (!title.trim().is_empty()).then_some(truncate_chars(&title, 48)),
                    cwd: (!cwd.trim().is_empty()).then_some(cwd),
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

    // -------------------------------------------------------------------------
    // 2B. Cline & Roo Code IDE Extensions (`ui_messages.json`)
    // -------------------------------------------------------------------------
    pub(super) fn scan_cline_ide_tasks(
        &mut self,
        tasks_dir: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let Ok(entries) = std::fs::read_dir(tasks_dir) else {
            return;
        };
        let mut recent: Vec<(PathBuf, i64, u32)> = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }
            let task_dir = entry.path();
            if !task_dir.is_dir() {
                continue;
            }
            let ui_file = task_dir.join("ui_messages.json");
            if let Some((_, ts, ns)) = file_fp_tuple(&ui_file) {
                if ts >= cutoff_ts {
                    recent.push((ui_file, ts, ns));
                }
            }
        }
        recent.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
        recent.truncate(8);

        let is_roo = tasks_dir
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("roo-cline");
        let brand = if is_roo { "Roo Code" } else { "Cline" };

        for (ui_file, mtime_ts, _) in recent.into_iter().rev() {
            let Some(fp) = file_fp_tuple(&ui_file) else {
                continue;
            };
            if self.file_fps.get(&ui_file).copied() == Some(fp) {
                continue;
            }
            self.file_fps.insert(ui_file.clone(), fp);

            let Some((last_obj, first_text_hint, bytes)) = read_cline_ui_messages_tail(&ui_file)
            else {
                continue;
            };
            out.bytes_read = out.bytes_read.saturating_add(bytes);

            let Some((phase, reason)) = map_cline_ui_message(&last_obj) else {
                continue;
            };
            let task_id = ui_file
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("task");
            let prefix = if is_roo { "roo" } else { "cline" };
            let tid = sanitize_thread_id(&format!("{prefix}-{task_id}"), &ui_file.to_string_lossy());
            let key = SessionKey::new(AgentProvider::Cline, tid);
            let msg_ts = last_obj
                .get("ts")
                .and_then(parse_flexible_timestamp)
                .unwrap_or(mtime_ts);
            let notice = cline_ui_notice(&last_obj);
            let title = first_text_hint
                .map(|s| truncate_chars(&s, 48))
                .filter(|s| !s.is_empty())
                .or_else(|| Some(format!("{brand} · {task_id}")));

            self.upsert_session(
                UpsertArgs {
                    key,
                    origin: SessionOrigin::Ide,
                    title,
                    cwd: None,
                    phase,
                    blocked_reason: reason,
                    notice,
                    started_ts: msg_ts,
                    updated_ts: msg_ts,
                },
                now_ts,
                is_cold,
                out,
            );
        }
    }
}

fn pick_col<'a>(cols: &HashSet<String>, candidates: &[&'a str]) -> Option<&'a str> {
    candidates.iter().copied().find(|c| cols.contains(*c))
}

fn map_cline_cli_status(status: &str) -> (SessionPhase, Option<String>) {
    match status.trim().to_ascii_lowercase().as_str() {
        "running" | "in_progress" | "active" | "streaming" => (SessionPhase::Running, None),
        "waiting" | "waiting_for_input" | "needs_approval" | "blocked" | "ask" => {
            (SessionPhase::Blocked, Some("等待你的确认或输入".into()))
        }
        "completed" | "done" | "idle" | "finished" => (SessionPhase::Completed, None),
        "aborted" | "cancelled" | "canceled" | "failed" | "error" => (SessionPhase::Aborted, None),
        _ => (SessionPhase::Uncertain, None),
    }
}

fn map_cline_ui_message(obj: &Value) -> Option<(SessionPhase, Option<String>)> {
    if obj.get("partial").and_then(|x| x.as_bool()).unwrap_or(false) {
        return Some((SessionPhase::Running, None));
    }
    let msg_type = obj.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match msg_type {
        "say" => {
            let say = obj.get("say").and_then(|x| x.as_str()).unwrap_or("");
            if matches!(say, "completion_result" | "plan_completion_result") {
                Some((SessionPhase::Completed, None))
            } else {
                Some((SessionPhase::Running, None))
            }
        }
        "ask" => {
            let ask = obj.get("ask").and_then(|x| x.as_str()).unwrap_or("");
            match ask {
                "completion_result" | "resume_completed_task" => {
                    Some((SessionPhase::Completed, None))
                }
                "resume_task" => Some((SessionPhase::Aborted, None)),
                other => {
                    let default_reason = match other {
                        "command" | "command_output" => "等待批准命令执行",
                        "tool" | "use_mcp_server" => "等待批准工具操作",
                        "plan_mode_respond" => "等待审批执行计划",
                        "followup" => "等待你回答问题",
                        _ => "等待你的确认",
                    };
                    Some((SessionPhase::Blocked, Some(default_reason.to_owned())))
                }
            }
        }
        _ => None,
    }
}

fn cline_ui_notice(message: &Value) -> Option<SessionNotice> {
    if message.get("partial").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    // The extension uses the UI message's millisecond timestamp as its message identifier.
    let id = message.get("ts").and_then(Value::as_u64).filter(|id| *id > 0).map(|id| format!("ui-{id}"));
    let role = message.get("type").and_then(Value::as_str)?;
    let event = message.get(role).and_then(Value::as_str)?;
    let text = message.get("text").and_then(Value::as_str);
    match (role, event) {
        ("say" | "ask", "completion_result") => {
            Some(SessionNotice::new(Kind::Completed, id.as_deref(), None)
                .with_text(text.filter(|s| !s.trim_start().starts_with('{'))))
        }
        ("ask", "followup") => {
            if let Some(raw) = text.filter(|s| s.trim_start().starts_with('{')) {
                let question: Value = serde_json::from_str(raw).ok()?;
                Some(SessionNotice::question(None, id.as_deref(), &question))
            } else {
                Some(SessionNotice::new(Kind::Question, None, id.as_deref()).with_text(text))
            }
        }
        ("ask", "command" | "tool" | "use_mcp_server" | "command_output") => {
            Some(SessionNotice::new(Kind::Approval, None, id.as_deref()))
        }
        _ => None,
    }
}

fn read_cline_ui_messages_tail(path: &Path) -> Option<(Value, Option<String>, u64)> {
    let mut file = open_shared_read(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }

    if len <= CLINE_UI_TAIL_BYTES {
        let mut buf = Vec::with_capacity(len as usize);
        file.read_to_end(&mut buf).ok()?;
        let arr: Vec<Value> = serde_json::from_slice(&buf).ok()?;
        let first_hint = arr.first().and_then(|v| {
            v.get("text")
                .and_then(|t| t.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('{'))
                .map(str::to_string)
        });
        let last = arr.into_iter().last()?;
        return Some((last, first_hint, buf.len() as u64));
    }

    let start = len.saturating_sub(CLINE_UI_TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity(CLINE_UI_TAIL_BYTES as usize);
    file.read_to_end(&mut buf).ok()?;
    let last = parse_last_json_array_object(&buf)?;
    Some((last, None, buf.len() as u64))
}

/// 从截断前缀的 JSON 数组尾部字节片中安全解析最后一个完整顶层 JSON 对象。
pub(crate) fn parse_last_json_array_object(bytes: &[u8]) -> Option<Value> {
    let s = std::str::from_utf8(bytes).ok().or_else(|| {
        // 截断可能落在多字节 UTF-8 字符中间，跳过前至多 4 字节找到合法边界
        (1..=4).find_map(|skip| bytes.get(skip..).and_then(|b| std::str::from_utf8(b).ok()))
    })?;
    let trimmed = s.trim_end();
    let body = trimmed.strip_suffix(']')?.trim_end();
    let end_idx = body.rfind('}')?;

    let b = body.as_bytes();
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut i = end_idx;
    loop {
        let ch = b[i];
        if in_string {
            if ch == b'"' && !is_escaped_quote(b, i) {
                in_string = false;
            }
        } else {
            match ch {
                b'"' => in_string = true,
                b'}' => depth += 1,
                b'{' => {
                    depth -= 1;
                    if depth == 0 {
                        let candidate = &body[i..=end_idx];
                        return serde_json::from_str::<Value>(candidate).ok();
                    }
                }
                _ => {}
            }
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    None
}

fn is_escaped_quote(bytes: &[u8], quote_pos: usize) -> bool {
    let mut backslashes = 0usize;
    let mut idx = quote_pos;
    while idx > 0 {
        idx -= 1;
        if bytes[idx] == b'\\' {
            backslashes += 1;
        } else {
            break;
        }
    }
    backslashes % 2 == 1
}
