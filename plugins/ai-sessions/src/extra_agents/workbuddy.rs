//! WorkBuddy / CodeBuddy（Tier 2）只读扫描模块：
//! 授权状态检测 + `~/.workbuddy` / `~/.workbuddy-ai` / `~/.codebuddy` 项目 JSONL 状态机。

use super::{
    extract_generic_text, walk_jsonl_files, ExtraAgentsEngine, JsonlTracker, UpsertArgs,
    COLD_TAIL_WINDOW_BYTES, LOOKBACK_SECS, MAX_JSONL_LINE_BYTES,
};
use crate::codex::ScanOutcome;
use crate::model::{
    parse_flexible_timestamp, sanitize_thread_id, truncate_chars, AgentProvider, SessionKey,
    SessionOrigin, SessionPhase,
};
use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 3. WorkBuddy / CodeBuddy JSONL
    // -------------------------------------------------------------------------
    pub(super) fn scan_workbuddy(
        &mut self,
        roots: &[PathBuf],
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let mut files: Vec<(PathBuf, i64, u32)> = Vec::new();
        for root in roots {
            let proj = root.join("projects");
            if proj.is_dir() {
                walk_jsonl_files(&proj, cutoff_ts, 4, 256, &mut files);
            }
        }
        files.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
        files.truncate(24);

        for (path, mtime_ts, _) in files.into_iter().rev() {
            self.process_workbuddy_jsonl(&path, mtime_ts, now_ts, is_cold, out);
        }
    }

    fn process_workbuddy_jsonl(
        &mut self,
        path: &Path,
        mtime_ts: i64,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let tracker = self
            .jsonl_states
            .entry(path.to_path_buf())
            .or_insert_with(|| JsonlTracker {
                cursor: TailCursor::default(),
                pending_calls: HashSet::new(),
                has_explicit_title: false,
            });
        let opts = TailOptions {
            max_line_bytes: MAX_JSONL_LINE_BYTES,
            cold_tail_window_bytes: Some(COLD_TAIL_WINDOW_BYTES),
            emit_unterminated_eof: false,
        };
        let mut lines = Vec::new();
        let Ok(tail_out) = tail_jsonl_incremental(path, &mut tracker.cursor, opts, &[], |line| {
            lines.push(line.to_string());
        }) else {
            return;
        };
        out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
        if tail_out.reset_occurred {
            tracker.pending_calls.clear();
        }
        if lines.is_empty() {
            return;
        }

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("workbuddy");
        let local_id = if path.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".codebuddy")) {
            format!("codebuddy-{stem}")
        } else {
            stem.to_owned()
        };
        let tid = sanitize_thread_id(&local_id, &path.to_string_lossy());
        let key = SessionKey::new(AgentProvider::WorkBuddy, tid);

        let mut pending = std::mem::take(&mut tracker.pending_calls);
        let mut has_title = tracker.has_explicit_title;

        for raw in lines {
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let ts = v
                .get("timestamp")
                .or_else(|| v.get("ts"))
                .and_then(parse_flexible_timestamp)
                .unwrap_or(mtime_ts);
            let cwd = v
                .get("cwd")
                .or_else(|| v.get("workspace"))
                .and_then(|x| x.as_str())
                .map(str::to_string);
            let ev_type = v
                .get("type")
                .or_else(|| v.get("role"))
                .or_else(|| v.pointer("/message/role"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();

            let mut title: Option<String> = None;
            let turn = v.get("turn_id").and_then(Value::as_str);
            let mut notice = None;
            let update: Option<(SessionPhase, Option<String>)> = match ev_type.as_str() {
                "user" => {
                    pending.clear();
                    if !has_title {
                        if let Some(txt) = extract_generic_text(&v) {
                            let clean = truncate_chars(&txt, 48);
                            if !clean.is_empty() && !clean.starts_with('<') {
                                title = Some(clean);
                                has_title = true;
                            }
                        }
                    }
                    Some((SessionPhase::Running, None))
                }
                "permission_request" | "ask_user" | "approval_required" => {
                    let id = v.get("request_id").or_else(|| v.get("tool_use_id")).and_then(Value::as_str);
                    let item = if ev_type == "ask_user" {
                        SessionNotice::question(turn, id, &v)
                    } else {
                        SessionNotice::new(Kind::Approval, turn, id)
                    };
                    let label = item.kind.label();
                    if let Some(id) = &item.request_id {
                        pending.insert(id.clone());
                    }
                    notice = Some(item);
                    Some((SessionPhase::Blocked, Some(label.into())))
                }
                "function_call" | "tool_use" => {
                    let call_id = v
                        .get("call_id")
                        .or_else(|| v.get("id"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("call")
                        .to_string();
                    pending.insert(call_id);
                    Some((SessionPhase::Running, None))
                }
                "function_call_output" | "tool_result" => {
                    if let Some(call_id) = v
                        .get("call_id")
                        .or_else(|| v.get("tool_use_id"))
                        .and_then(|x| x.as_str())
                    {
                        if pending.remove(call_id) && self.sessions.get(&key).is_some_and(|s| s.phase == SessionPhase::Blocked) {
                            notice = Some(SessionNotice::new(Kind::Resolved, turn, Some(call_id)));
                        }
                    }
                    let still_waiting = !pending.is_empty() && self.sessions.get(&key)
                        .is_some_and(|s| s.phase == SessionPhase::Blocked);
                    let existing_reason = still_waiting
                        .then(|| self.sessions.get(&key).and_then(|s| s.blocked_reason.clone()))
                        .flatten();
                    Some((if still_waiting { SessionPhase::Blocked } else { SessionPhase::Running }, existing_reason))
                }
                "assistant" => {
                    let mut ask_user_reason: Option<String> = None;
                    if let Some(content) = v.pointer("/message/content").or_else(|| v.get("content")) {
                        if let Some(arr) = content.as_array() {
                            for item in arr {
                                let it = item.get("type").and_then(|x| x.as_str()).unwrap_or("");
                                if matches!(it, "tool_use" | "function_call") {
                                    if let Some(cid) = item
                                        .get("id")
                                        .or_else(|| item.get("call_id"))
                                        .and_then(|x| x.as_str())
                                    {
                                        pending.insert(cid.to_string());
                                    } else {
                                        pending.insert("pending".to_string());
                                    }
                                    let name = item.get("name").and_then(|x| x.as_str()).unwrap_or("");
                                    if name.eq_ignore_ascii_case("AskUserQuestion")
                                        || name.eq_ignore_ascii_case("ask_user")
                                    {
                                        let id = item.get("id").or_else(|| item.get("call_id")).and_then(Value::as_str);
                                        notice = Some(SessionNotice::question(turn, id, item.get("input").unwrap_or(item)));
                                        ask_user_reason = Some(Kind::Question.label().into());
                                    }
                                }
                            }
                        }
                    }
                    if let Some(reason) = ask_user_reason {
                        // 绝不提前 return 丢弃后续已回复的 JSONL 行：先推进为 Blocked，后续行若有用户回复/完成会自然覆盖！
                        Some((SessionPhase::Blocked, Some(reason)))
                    } else {
                        let stop_reason = v
                            .pointer("/message/stop_reason")
                            .or_else(|| v.get("stop_reason"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("");
                        if !pending.is_empty() || stop_reason == "tool_use" {
                            Some((SessionPhase::Running, None))
                        } else {
                            Some((SessionPhase::Completed, None))
                        }
                    }
                }
                "task_complete" | "turn_complete" => {
                    pending.clear();
                    notice = Some(SessionNotice::new(Kind::Completed, turn, None));
                    Some((SessionPhase::Completed, None))
                }
                "turn_aborted" | "cancelled" | "canceled" | "turn_failed" => {
                    pending.clear();
                    notice = Some(SessionNotice::new(
                        if ev_type == "turn_failed" { Kind::Failed } else { Kind::Interrupted },
                        turn, None,
                    ));
                    Some((SessionPhase::Aborted, None))
                }
                _ => None,
            };

            if let Some((phase, reason)) = update {
                self.upsert_session(
                    UpsertArgs {
                        key: key.clone(),
                        origin: SessionOrigin::Desktop,
                        title,
                        cwd,
                        phase,
                        blocked_reason: reason,
                        notice,
                        started_ts: ts,
                        updated_ts: ts,
                    },
                    now_ts,
                    is_cold,
                    out,
                );
            }
        }

        if let Some(t) = self.jsonl_states.get_mut(path) {
            t.pending_calls = pending;
            t.has_explicit_title = has_title;
        }
    }
}

pub(crate) fn workbuddy_auth_is_active(path: &Path) -> bool {
    let mut logged_out_os = std::ffi::OsString::from(path.as_os_str());
    logged_out_os.push(".logged-out");
    if PathBuf::from(logged_out_os).exists() || path.with_extension("info.logged-out").exists() {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 || meta.len() > 64 * 1024 {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    !lower.contains("\"loggedout\":true")
        && !lower.contains("\"logged_out\":true")
        && !lower.contains("\"isloggedin\":false")
        && !lower.contains("\"is_logged_in\":false")
}
