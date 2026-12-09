//! Gemini CLI（Tier 2）只读扫描模块：
//! `~/.gemini/tmp/*/chats/session-*.{jsonl,json}` 增量/整文件解析与重复后缀去重。

use super::{
    extract_generic_text, file_fp_tuple, ExtraAgentsEngine, JsonlTracker, UpsertArgs,
    COLD_TAIL_WINDOW_BYTES, LOOKBACK_SECS, MAX_JSONL_LINE_BYTES,
};
use crate::codex::ScanOutcome;
use crate::model::{
    parse_flexible_timestamp, sanitize_thread_id, truncate_chars, AgentProvider, SessionKey,
    SessionOrigin, SessionPhase,
};
use pawkit_core::jsonl_tail::{open_shared_read, tail_jsonl_incremental, TailCursor, TailOptions};
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

const GEMINI_JSON_MAX_BYTES: u64 = 2 * 1024 * 1024;

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 5. Gemini CLI (`~/.gemini/tmp/*/chats/session-*.{jsonl,json}`)
    // -------------------------------------------------------------------------
    pub(super) fn scan_gemini_cli(
        &mut self,
        gemini_tmp: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let Ok(project_dirs) = std::fs::read_dir(gemini_tmp) else {
            return;
        };
        let mut raw_files: Vec<(PathBuf, i64, u32)> = Vec::new();
        for entry in project_dirs.flatten() {
            if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }
            let chats_dir = entry.path().join("chats");
            if !chats_dir.is_dir() {
                continue;
            }
            let Ok(chat_entries) = std::fs::read_dir(&chats_dir) else {
                continue;
            };
            for f in chat_entries.flatten() {
                if f.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                    continue;
                }
                let p = f.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !name.starts_with("session-")
                    || !(name.ends_with(".json") || name.ends_with(".jsonl"))
                {
                    continue;
                }
                if let Some((_, ts, ns)) = file_fp_tuple(&p) {
                    if ts >= cutoff_ts {
                        raw_files.push((p, ts, ns));
                    }
                }
            }
        }
        raw_files.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));

        // 按重复后缀去重（保留最新文件），灵感来自 open-vibe-island
        let mut seen_suffixes: HashSet<String> = HashSet::new();
        let mut deduped: Vec<(PathBuf, i64, u32)> = Vec::new();
        for (p, ts, ns) in raw_files {
            let suffix_key = gemini_session_dedup_key(&p);
            if seen_suffixes.insert(suffix_key) {
                deduped.push((p, ts, ns));
                if deduped.len() >= 16 {
                    break;
                }
            }
        }

        for (path, mtime_ts, _) in deduped.into_iter().rev() {
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                self.process_gemini_json(&path, mtime_ts, now_ts, is_cold, out);
            } else {
                self.process_gemini_jsonl(&path, mtime_ts, now_ts, is_cold, out);
            }
        }
    }

    fn process_gemini_json(
        &mut self,
        path: &Path,
        mtime_ts: i64,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let Some(fp) = file_fp_tuple(path) else {
            return;
        };
        if fp.0 == 0 || fp.0 > GEMINI_JSON_MAX_BYTES {
            return;
        }
        if self.file_fps.get(path).copied() == Some(fp) {
            return;
        }
        self.file_fps.insert(path.to_path_buf(), fp);

        let Ok(mut f) = open_shared_read(path) else {
            return;
        };
        let mut buf = Vec::with_capacity(fp.0 as usize);
        if f.read_to_end(&mut buf).is_err() {
            return;
        }
        out.bytes_read = out.bytes_read.saturating_add(buf.len() as u64);
        let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
            return;
        };
        let raw_id = v
            .get("sessionId")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| gemini_session_dedup_key(path));
        let tid = sanitize_thread_id(&raw_id, &path.to_string_lossy());
        let key = SessionKey::new(AgentProvider::GeminiCli, tid);

        let messages = v.get("messages").and_then(|m| m.as_array());
        let Some(msgs) = messages else {
            return;
        };
        let title = msgs.iter().find_map(|m| {
            let t = m.get("type").or_else(|| m.get("role")).and_then(|x| x.as_str())?;
            if t.eq_ignore_ascii_case("user") {
                extract_generic_text(m).map(|s| truncate_chars(&s, 48)).filter(|s| !s.is_empty())
            } else {
                None
            }
        });
        let Some((phase, reason)) = msgs.last().and_then(classify_gemini_message) else {
            return;
        };
        let updated_ts = v
            .get("lastUpdated")
            .and_then(parse_flexible_timestamp)
            .unwrap_or(mtime_ts);
        let started_ts = v
            .get("startTime")
            .and_then(parse_flexible_timestamp)
            .unwrap_or(updated_ts);

        self.upsert_session(
            UpsertArgs {
                key,
                origin: SessionOrigin::Cli,
                title,
                cwd: None,
                phase,
                blocked_reason: reason,
                notice: None,
                started_ts,
                updated_ts,
            },
            now_ts,
            is_cold,
            out,
        );
    }

    fn process_gemini_jsonl(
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
        let Ok(tail_out) = tail_jsonl_incremental(path, &mut tracker.cursor, opts, &[], |l| {
            lines.push(l.to_string());
        }) else {
            return;
        };
        out.bytes_read = out.bytes_read.saturating_add(tail_out.bytes_read);
        if lines.is_empty() {
            return;
        }
        let mut has_title = tracker.has_explicit_title;
        let dedup_id = gemini_session_dedup_key(path);
        let tid = sanitize_thread_id(&dedup_id, &path.to_string_lossy());
        let key = SessionKey::new(AgentProvider::GeminiCli, tid);

        for raw in lines {
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let ts = v
                .get("timestamp")
                .and_then(parse_flexible_timestamp)
                .unwrap_or(mtime_ts);
            let mut title = None;
            if !has_title
                && v.get("type")
                    .or_else(|| v.get("role"))
                    .and_then(|x| x.as_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("user"))
            {
                if let Some(txt) = extract_generic_text(&v) {
                    let clean = truncate_chars(&txt, 48);
                    if !clean.is_empty() {
                        title = Some(clean);
                        has_title = true;
                    }
                }
            }
            if let Some((phase, reason)) = classify_gemini_message(&v) {
                self.upsert_session(
                    UpsertArgs {
                        key: key.clone(),
                        origin: SessionOrigin::Cli,
                        title,
                        cwd: None,
                        phase,
                        blocked_reason: reason,
                        notice: None,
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
            t.has_explicit_title = has_title;
        }
    }
}

fn gemini_session_dedup_key(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("gemini");
    // 形如 `session-2026-11-30T10-00-abcd1234` -> 取尾部稳定 ID 段去重
    if let Some(last_seg) = stem.rsplit('-').next() {
        if last_seg.len() >= 6 && last_seg.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return format!("gemini-{last_seg}");
        }
    }
    stem.to_string()
}

fn classify_gemini_message(msg: &Value) -> Option<(SessionPhase, Option<String>)> {
    let kind = msg
        .get("type")
        .or_else(|| msg.get("role"))
        .and_then(|x| x.as_str())?
        .trim()
        .to_ascii_lowercase();
    match kind.as_str() {
        "user" => Some((SessionPhase::Running, None)),
        "gemini" | "model" | "assistant" => {
            if let Some(calls) = msg.get("toolCalls").and_then(|x| x.as_array()) {
                for call in calls {
                    let st = call
                        .get("status")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if st == "awaiting_approval" || st == "waiting_approval" {
                        return Some((SessionPhase::Blocked, Some("等待工具审批".into())));
                    }
                    let unresolved = call.get("result").is_none()
                        || matches!(st.as_str(), "scheduled" | "executing" | "validating");
                    if unresolved {
                        return Some((SessionPhase::Running, None));
                    }
                }
            }
            Some((SessionPhase::Completed, None))
        }
        _ => None,
    }
}
