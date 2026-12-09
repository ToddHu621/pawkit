//! Cursor Agent Transcripts（Tier 2）只读扫描模块：
//! `~/.cursor/projects/*/agent-transcripts/*.jsonl` + `<user_query>` 标题提取。

use super::{
    extract_generic_text, walk_jsonl_files, ExtraAgentsEngine, JsonlTracker, UpsertArgs,
    COLD_TAIL_WINDOW_BYTES, LOOKBACK_SECS, MAX_JSONL_LINE_BYTES,
};
use crate::codex::ScanOutcome;
use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
use crate::model::{
    parse_flexible_timestamp, sanitize_thread_id, truncate_chars, AgentProvider, SessionKey,
    SessionOrigin, SessionPhase,
};
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 4. Cursor Agent Transcripts
    // -------------------------------------------------------------------------
    pub(super) fn scan_cursor_transcripts(
        &mut self,
        cursor_home: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let projects_dir = cursor_home.join("projects");
        if !projects_dir.is_dir() {
            return;
        }
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let mut files: Vec<(PathBuf, i64, u32)> = Vec::new();
        let Ok(proj_entries) = std::fs::read_dir(&projects_dir) else {
            return;
        };
        for proj in proj_entries.flatten() {
            if proj.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }
            let transcripts = proj.path().join("agent-transcripts");
            if transcripts.is_dir() {
                walk_jsonl_files(&transcripts, cutoff_ts, 3, 256, &mut files);
            }
        }
        files.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
        files.truncate(24);

        for (path, mtime_ts, _) in files.into_iter().rev() {
            let tracker = self
                .jsonl_states
                .entry(path.clone())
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
            let Ok(tail_out) = tail_jsonl_incremental(&path, &mut tracker.cursor, opts, &[], |l| {
                lines.push(l.to_string());
            }) else {
                continue;
            };
            out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
            if lines.is_empty() {
                continue;
            }
            let mut has_title = tracker.has_explicit_title;

            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("cursor");
            let tid = sanitize_thread_id(stem, &path.to_string_lossy());
            let key = SessionKey::new(AgentProvider::CursorAgent, tid);

            for raw in lines {
                let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                let role = v
                    .get("role")
                    .or_else(|| v.get("type"))
                    .or_else(|| v.pointer("/message/role"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let ts = v
                    .get("timestamp")
                    .and_then(parse_flexible_timestamp)
                    .unwrap_or(mtime_ts);
                let cwd = v.get("cwd").and_then(|x| x.as_str()).map(str::to_string);

                let mut title = None;
                let turn = v.get("turn_id").or_else(|| v.get("generation_id")).and_then(Value::as_str);
                let mut notice = None;
                let phase = match role.as_str() {
                    "user" => {
                        if !has_title {
                            if let Some(txt) = extract_generic_text(&v) {
                                if let Some(q) = extract_cursor_user_query(&txt) {
                                    title = Some(q);
                                    has_title = true;
                                } else {
                                    let clean = truncate_chars(&txt, 48);
                                    if !clean.is_empty() && !clean.starts_with('<') {
                                        title = Some(clean);
                                        has_title = true;
                                    }
                                }
                            }
                        }
                        Some(SessionPhase::Running)
                    }
                    "assistant" => {
                        let has_tool = v
                            .pointer("/message/content")
                            .or_else(|| v.get("content"))
                            .and_then(|c| c.as_array())
                            .is_some_and(|arr| {
                                arr.iter().any(|item| {
                                    item.get("type").and_then(|t| t.as_str()) == Some("tool_use")
                                })
                            });
                        let stop_reason = v.pointer("/message/stop_reason").or_else(|| v.get("stop_reason")).and_then(Value::as_str);
                        if !has_tool && matches!(stop_reason, Some("end_turn" | "completed"))
                            && v.get("partial").and_then(Value::as_bool) != Some(true) {
                            Some(SessionPhase::Completed)
                        } else {
                            Some(SessionPhase::Running)
                        }
                    }
                    "stop" | "turn_complete" => Some(SessionPhase::Completed),
                    "turn_failed" | "turn_aborted" | "cancelled" | "canceled" => {
                        notice = Some(SessionNotice::new(
                            if role == "turn_failed" { Kind::Failed } else { Kind::Interrupted },
                            turn, None,
                        ));
                        Some(SessionPhase::Aborted)
                    }
                    _ => None,
                };
                if let Some(phase) = phase {
                    self.upsert_session(
                        UpsertArgs {
                            key: key.clone(),
                            origin: SessionOrigin::Ide,
                            title,
                            cwd,
                            phase,
                            blocked_reason: None,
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
            if let Some(t) = self.jsonl_states.get_mut(&path) {
                t.has_explicit_title = has_title;
            }
        }
    }
}

/// 提取 Cursor transcript 中的 `<user_query>...</user_query>` 标题。
pub(crate) fn extract_cursor_user_query(text: &str) -> Option<String> {
    let start_tag = "<user_query>";
    let end_tag = "</user_query>";
    let start = text.find(start_tag)? + start_tag.len();
    let rest = &text[start..];
    let inner = match rest.find(end_tag) {
        Some(end) => &rest[..end],
        None => rest,
    };
    let clean = truncate_chars(inner, 48);
    (!clean.is_empty()).then_some(clean)
}
