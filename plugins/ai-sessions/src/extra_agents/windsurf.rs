//! Windsurf Cascade（Tier 2）只读扫描模块：
//! `~/.windsurf/transcripts/*.jsonl` 明文优先 + `.codeium/windsurf/cascade/*.pb` 生长静默 12s 推断。

use super::{
    extract_generic_text, file_fp_tuple, walk_jsonl_files, ExtraAgentsEngine, JsonlTracker,
    PbTrackState, UpsertArgs, COLD_TAIL_WINDOW_BYTES, LOOKBACK_SECS, MAX_JSONL_LINE_BYTES,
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

const WINDSURF_PB_QUIESCENCE_SECS: i64 = 12;

impl ExtraAgentsEngine {
    // -------------------------------------------------------------------------
    // 6. Windsurf Cascade (Plaintext Transcripts + `.pb` Quiescence)
    // -------------------------------------------------------------------------
    pub(super) fn scan_windsurf_transcripts(
        &mut self,
        dir: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let cutoff_ts = now_ts.saturating_sub(LOOKBACK_SECS);
        let mut files: Vec<(PathBuf, i64, u32)> = Vec::new();
        walk_jsonl_files(dir, cutoff_ts, 2, 128, &mut files);
        files.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
        files.truncate(16);

        for (path, mtime_ts, _) in files.into_iter().rev() {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("windsurf");
            let tid = sanitize_thread_id(stem, &path.to_string_lossy());
            self.windsurf_plaintext_ids.insert(tid.clone());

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
            let key = SessionKey::new(AgentProvider::Windsurf, tid);

            for raw in lines {
                let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                let ts = v
                    .get("timestamp")
                    .and_then(parse_flexible_timestamp)
                    .unwrap_or(mtime_ts);
                let role = v
                    .get("role")
                    .or_else(|| v.get("type"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let mut title = None;
                let turn = v.get("turn_id").or_else(|| v.get("generation_id")).and_then(Value::as_str);
                let request_id = v.get("request_id").and_then(Value::as_str);
                let mut notice = None;
                let update = match role.as_str() {
                    "user" => {
                        if !has_title {
                            if let Some(txt) = extract_generic_text(&v) {
                                let clean = truncate_chars(&txt, 48);
                                if !clean.is_empty() {
                                    title = Some(clean);
                                    has_title = true;
                                }
                            }
                        }
                        Some((SessionPhase::Running, None))
                    }
                    "approval" | "permission" | "question" => {
                        let item = if role == "question" {
                            SessionNotice::question(turn, request_id, &v)
                        } else {
                            SessionNotice::new(Kind::Approval, turn, request_id)
                        };
                        let label = item.kind.label();
                        notice = Some(item);
                        Some((SessionPhase::Blocked, Some(label.into())))
                    }
                    "response_complete" | "post_cascade_response" => Some((SessionPhase::Completed, None)),
                    _ => None,
                };
                if let Some((phase, reason)) = update {
                    self.upsert_session(
                        UpsertArgs {
                            key: key.clone(),
                            origin: SessionOrigin::Ide,
                            title,
                            cwd: v.get("cwd").and_then(|x| x.as_str()).map(str::to_string),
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
            if let Some(t) = self.jsonl_states.get_mut(&path) {
                t.has_explicit_title = has_title;
            }
        }
    }

    pub(super) fn scan_windsurf_pb(
        &mut self,
        cascade_dir: &Path,
        now_ts: i64,
        is_cold: bool,
        out: &mut ScanOutcome,
    ) {
        let Ok(entries) = std::fs::read_dir(cascade_dir) else {
            return;
        };
        let mut pbs: Vec<(PathBuf, u64, i64, u32)> = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
                continue;
            }
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("pb") {
                continue;
            }
            if let Some((len, ts, ns)) = file_fp_tuple(&p) {
                pbs.push((p, len, ts, ns));
            }
        }
        pbs.sort_by_key(|a| std::cmp::Reverse((a.2, a.3)));
        pbs.truncate(32);

        for (path, len, mtime_ts, mtime_ns) in pbs {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("cascade");
            let tid = sanitize_thread_id(stem, &path.to_string_lossy());
            if self.windsurf_plaintext_ids.contains(&tid) {
                continue;
            }
            let key = SessionKey::new(AgentProvider::Windsurf, tid.clone());

            if is_cold {
                // 冷启动仅静默记录基线大小与时间，绝不误判为 Running 或发提醒
                self.windsurf_pb_states
                    .entry(path)
                    .or_insert_with(|| PbTrackState {
                        last_len: len,
                        last_mtime: (mtime_ts, mtime_ns),
                        active_since_ts: None,
                        last_growth_ts: 0,
                    });
                continue;
            }

            let grew_or_new = match self.windsurf_pb_states.get_mut(&path) {
                Some(st) => {
                    if len > st.last_len {
                        st.last_len = len;
                        st.last_mtime = (mtime_ts, mtime_ns);
                        st.active_since_ts.get_or_insert(now_ts);
                        st.last_growth_ts = now_ts;
                        true
                    } else {
                        false
                    }
                }
                None => {
                    // 启动后新创建的 .pb 文件 -> 视为活跃生长会话
                    self.windsurf_pb_states.insert(
                        path.clone(),
                        PbTrackState {
                            last_len: len,
                            last_mtime: (mtime_ts, mtime_ns),
                            active_since_ts: Some(now_ts),
                            last_growth_ts: now_ts,
                        },
                    );
                    true
                }
            };

            if grew_or_new {
                let short: String = tid.chars().take(8).collect();
                self.upsert_session(
                    UpsertArgs {
                        key,
                        origin: SessionOrigin::Ide,
                        title: Some(format!("Windsurf Cascade · {short}")),
                        cwd: None,
                        phase: SessionPhase::Running,
                        blocked_reason: None,
                        notice: None,
                        started_ts: now_ts,
                        updated_ts: now_ts,
                    },
                    now_ts,
                    false,
                    out,
                );
            } else {
                let quiet_since = self.windsurf_pb_states.get_mut(&path).and_then(|st| {
                    if st.active_since_ts.is_some()
                        && now_ts.saturating_sub(st.last_growth_ts) >= WINDSURF_PB_QUIESCENCE_SECS
                    {
                        st.active_since_ts = None;
                        Some(st.last_growth_ts)
                    } else {
                        None
                    }
                });
                if let Some(last_growth_ts) = quiet_since {
                    let short: String = tid.chars().take(8).collect();
                    self.upsert_session(
                        UpsertArgs {
                            key,
                            origin: SessionOrigin::Ide,
                            title: Some(format!("Windsurf Cascade · {short}")),
                            cwd: None,
                            phase: SessionPhase::Uncertain,
                            blocked_reason: None,
                            notice: None,
                            started_ts: last_growth_ts,
                            updated_ts: now_ts,
                        },
                        now_ts,
                        false,
                        out,
                    );
                }
            }
        }
    }
}
