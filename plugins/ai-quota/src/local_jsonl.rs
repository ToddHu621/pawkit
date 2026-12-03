//! 本机 Codex / Claude 会话 JSONL 增量流式扫描器与进程内文件偏移缓存。

use crate::http::{parse_num_flexible, parse_rfc3339_or_epoch, window_label_from_secs};
use crate::model::{AiLocalTokenSummary, AiProvider, AiQuotaConfig, AiQuotaWindow};
use chrono::{Local, TimeZone};
use pawkit_core::fs_util::codex_root_dir;
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

pub(crate) const MAX_JSONL_LINE_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn read_utf8_trimmed_bom(path: &Path) -> Result<String, std::io::Error> {
    let mut raw = std::fs::read_to_string(path)?;
    if raw.starts_with('\u{feff}') {
        raw.remove(0);
    }
    Ok(raw)
}

pub(crate) fn claude_code_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        return Some(dir);
    }
    Some(user_home_dir()?.join(".claude"))
}

/// 收集最近 7 天内的 `.jsonl` 文件，全量按修改时间降序裁剪前 `96` 个，确保当天最新会话永不被旧文件挤掉。
fn collect_newest_jsonl_files(roots: &[PathBuf], cutoff_ts: i64, limit: usize) -> Vec<(PathBuf, i64)> {
    let mut all = Vec::new();
    for root in roots {
        if root.is_dir() {
            walk_jsonl_dir(root, cutoff_ts, 1024, &mut all);
        }
    }
    all.sort_by(|a, b| b.1.cmp(&a.1));
    all.truncate(limit);
    // 再按时间正序扫描，使最新 `rate_limits` 自然覆盖早期快照
    all.reverse();
    all
}

fn walk_jsonl_dir(dir: &Path, cutoff_ts: i64, scan_cap: usize, out: &mut Vec<(PathBuf, i64)>) {
    if out.len() >= scan_cap {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= scan_cap {
            break;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_jsonl_dir(&path, cutoff_ts, scan_cap, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if mtime >= cutoff_ts {
                out.push((path, mtime));
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CodexTokenEvent {
    line_ts: Option<i64>,
    sig: (u64, u64, u64),
}

#[derive(Clone, Debug)]
struct CodexRateLimitSnapshot {
    line_ts: Option<i64>,
    windows: Vec<AiQuotaWindow>,
}

#[derive(Default)]
pub(crate) struct CodexSessionFileCache {
    cursor: TailCursor,
    pub(crate) parsed_offset: u64,
    token_events: Vec<CodexTokenEvent>,
    latest_rate_limit: Option<CodexRateLimitSnapshot>,
    #[cfg(test)]
    pub(crate) read_calls: u64,
    #[cfg(test)]
    pub(crate) bytes_read: u64,
}

#[derive(Default)]
pub(crate) struct ClaudeTokenFileCache {
    cursor: TailCursor,
    pub(crate) parsed_offset: u64,
    named: HashMap<String, (Option<i64>, u64)>,
    anon: Vec<(Option<i64>, u64)>,
    #[cfg(test)]
    pub(crate) read_calls: u64,
    #[cfg(test)]
    pub(crate) bytes_read: u64,
}

const MAX_LOCAL_CACHE_FILES: usize = 96;

pub(crate) static CODEX_SESSION_CACHE: LazyLock<Mutex<HashMap<PathBuf, CodexSessionFileCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
pub(crate) static CLAUDE_TOKEN_CACHE: LazyLock<Mutex<HashMap<PathBuf, ClaudeTokenFileCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cap_local_cache_by_mtime<V>(
    cache: &mut HashMap<PathBuf, V>,
    mtime_of: impl Fn(&V) -> i64,
) {
    if cache.len() <= MAX_LOCAL_CACHE_FILES {
        return;
    }
    let mut entries: Vec<(i64, PathBuf)> = cache
        .iter()
        .map(|(p, v)| (mtime_of(v), p.clone()))
        .collect();
    entries.sort_by_key(|(ts, _)| *ts);
    let excess = entries.len() - MAX_LOCAL_CACHE_FILES;
    for (_, path) in entries.into_iter().take(excess) {
        cache.remove(&path);
    }
}

pub(crate) fn prune_local_provider_caches(cfg: &AiQuotaConfig) {
    let codex_enabled = cfg.enabled
        && cfg
            .accounts
            .iter()
            .any(|a| a.enabled && a.provider == AiProvider::Codex);
    if let Ok(mut cache) = CODEX_SESSION_CACHE.lock() {
        if !codex_enabled {
            cache.clear();
        } else {
            cap_local_cache_by_mtime(&mut cache, |entry| entry.cursor.mtime_ts);
        }
    }

    let claude_enabled = cfg.enabled
        && cfg
            .accounts
            .iter()
            .any(|a| a.enabled && a.provider == AiProvider::Claude);
    if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
        if !claude_enabled {
            cache.clear();
        } else {
            cap_local_cache_by_mtime(&mut cache, |entry| entry.cursor.mtime_ts);
        }
    }
}

fn parse_codex_jsonl_line(
    line: &str,
    token_events: &mut Vec<CodexTokenEvent>,
    latest_rate_limit: &mut Option<CodexRateLimitSnapshot>,
) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return;
    };
    let raw_ts = v.get("timestamp").and_then(parse_rfc3339_or_epoch);

    if let Some(last_usage) = v.pointer("/payload/info/last_token_usage") {
        let inp = last_usage
            .get("input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0)
            .saturating_add(
                last_usage
                    .get("cache_write_input_tokens")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0),
            );
        let out_tok = last_usage
            .get("output_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let total = v
            .pointer("/payload/info/total_token_usage/total_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if inp.saturating_add(out_tok) > 0 {
            token_events.push(CodexTokenEvent {
                line_ts: raw_ts,
                sig: (total, inp, out_tok),
            });
        }
    }

    if let Some(rl) = v.pointer("/payload/rate_limits") {
        let limit_id = rl.get("limit_id").and_then(|x| x.as_str()).unwrap_or("");
        if !limit_id.is_empty() && limit_id != "codex" {
            return;
        }
        let mut wins = Vec::new();
        for (key, def_lbl, def_secs) in [
            ("primary", "5小时", 18_000_i64),
            ("secondary", "7天", 604_800_i64),
        ] {
            if let Some(node) = rl.get(key) {
                let reset = node.get("resets_at").and_then(parse_rfc3339_or_epoch);
                if let Some(used) = node.get("used_percent").and_then(parse_num_flexible) {
                    let secs = node
                        .get("window_minutes")
                        .and_then(|m| m.as_i64())
                        .map(|m| m * 60)
                        .unwrap_or(def_secs);
                    wins.push(AiQuotaWindow {
                        label: window_label_from_secs(secs, def_lbl),
                        window_secs: Some(secs),
                        remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
                        reset_at_ts: reset,
                        count_detail: None,
                    });
                }
            }
        }
        if !wins.is_empty() {
            *latest_rate_limit = Some(CodexRateLimitSnapshot {
                line_ts: raw_ts,
                windows: wins,
            });
        }
    }
}

pub(crate) fn scan_codex_local_sessions_in_roots(
    roots: &[PathBuf],
    now_ts: i64,
    today_start: i64,
    cache: &mut HashMap<PathBuf, CodexSessionFileCache>,
) -> (Option<AiLocalTokenSummary>, Vec<AiQuotaWindow>) {
    let week_cutoff = now_ts - 7 * 86_400;
    let files = collect_newest_jsonl_files(roots, week_cutoff, 96);

    let active_paths: HashSet<&PathBuf> = files.iter().map(|(p, _)| p).collect();
    cache.retain(|path, _| active_paths.contains(path));

    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;
    let mut seen_digests = HashSet::new();
    let mut fallback_windows = Vec::new();
    let codex_needles: [&[u8]; 2] = [b"token_count", b"rate_limits"];
    let tail_opts = TailOptions {
        max_line_bytes: MAX_JSONL_LINE_BYTES,
        cold_tail_window_bytes: None,
        emit_unterminated_eof: true,
    };

    for (path, _) in &files {
        let entry = cache.entry(path.clone()).or_default();
        let mut batch_tokens = Vec::new();
        let mut batch_latest_rate_limit: Option<CodexRateLimitSnapshot> = None;
        match tail_jsonl_incremental(path, &mut entry.cursor, tail_opts, &codex_needles, |line| {
            parse_codex_jsonl_line(line, &mut batch_tokens, &mut batch_latest_rate_limit);
        }) {
            Ok(outcome) => {
                if outcome.reset_occurred {
                    entry.token_events.clear();
                    entry.latest_rate_limit = None;
                }
                entry.token_events.extend(batch_tokens);
                if let Some(snap) = batch_latest_rate_limit {
                    entry.latest_rate_limit = Some(snap);
                }
                #[cfg(test)]
                if outcome.bytes_read > 0 || outcome.reset_occurred {
                    entry.read_calls += 1;
                    entry.bytes_read += outcome.bytes_read;
                }
                entry.parsed_offset = outcome.committed_offset;
            }
            Err(_) => {
                cache.remove(path);
                continue;
            }
        }

        let Some(entry) = cache.get(path) else {
            continue;
        };
        for ev in &entry.token_events {
            let line_ts = ev.line_ts.unwrap_or(entry.cursor.mtime_ts);
            if line_ts < week_cutoff {
                continue;
            }
            if seen_digests.insert(ev.sig) {
                let sum = ev.sig.1.saturating_add(ev.sig.2);
                week_tokens = week_tokens.saturating_add(sum);
                if line_ts >= today_start {
                    today_tokens = today_tokens.saturating_add(sum);
                }
            }
        }
        if let Some(snap) = &entry.latest_rate_limit {
            let line_ts = snap.line_ts.unwrap_or(entry.cursor.mtime_ts);
            if line_ts >= week_cutoff {
                let active: Vec<AiQuotaWindow> = snap
                    .windows
                    .iter()
                    .filter(|w| !w.reset_at_ts.is_some_and(|t| t <= now_ts))
                    .cloned()
                    .collect();
                if !active.is_empty() {
                    fallback_windows = active;
                }
            }
        }
    }

    let summary = (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
    });
    (summary, fallback_windows)
}

pub(crate) fn scan_codex_local_sessions(now_ts: i64) -> (Option<AiLocalTokenSummary>, Vec<AiQuotaWindow>) {
    let Some(root) = codex_root_dir() else {
        if let Ok(mut cache) = CODEX_SESSION_CACHE.lock() {
            cache.clear();
        }
        return (None, Vec::new());
    };
    let roots = vec![root.join("sessions"), root.join("archived_sessions")];
    let today_start = Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| Local.from_local_datetime(&ndt).single())
        .map(|dt| dt.timestamp())
        .unwrap_or(now_ts - 43_200);
    let mut cache = CODEX_SESSION_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    scan_codex_local_sessions_in_roots(&roots, now_ts, today_start, &mut cache)
}

fn parse_claude_jsonl_line(
    line: &str,
    named: &mut HashMap<String, (Option<i64>, u64)>,
    anon: &mut Vec<(Option<i64>, u64)>,
) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return;
    };
    if let Some(kind) = v.get("type").and_then(|x| x.as_str()) {
        if kind != "assistant" {
            return;
        }
    }
    let Some(usage) = v.pointer("/message/usage") else {
        return;
    };
    let total = usage
        .get("input_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .saturating_add(
            usage
                .get("cache_read_input_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        )
        .saturating_add(
            usage
                .get("cache_creation_input_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        )
        .saturating_add(
            usage
                .get("output_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        );
    if total == 0 {
        return;
    }
    let raw_ts = v.get("timestamp").and_then(parse_rfc3339_or_epoch);
    if let Some(msg_id) = v
        .pointer("/message/id")
        .or_else(|| v.get("uuid"))
        .and_then(|x| x.as_str())
    {
        match named.get_mut(msg_id) {
            Some(existing) => {
                if total > existing.1 {
                    *existing = (raw_ts, total);
                }
            }
            None => {
                named.insert(msg_id.to_string(), (raw_ts, total));
            }
        }
    } else {
        anon.push((raw_ts, total));
    }
}

pub(crate) fn scan_claude_local_tokens_in_roots(
    roots: &[PathBuf],
    now_ts: i64,
    today_start: i64,
    cache: &mut HashMap<PathBuf, ClaudeTokenFileCache>,
) -> Option<AiLocalTokenSummary> {
    let week_cutoff = now_ts - 7 * 86_400;
    let files = collect_newest_jsonl_files(roots, week_cutoff, 96);

    let active_paths: HashSet<&PathBuf> = files.iter().map(|(p, _)| p).collect();
    cache.retain(|path, _| active_paths.contains(path));

    let claude_needles: [&[u8]; 1] = [b"\"usage\""];
    let tail_opts = TailOptions {
        max_line_bytes: MAX_JSONL_LINE_BYTES,
        cold_tail_window_bytes: None,
        emit_unterminated_eof: true,
    };

    for (path, _) in &files {
        let entry = cache.entry(path.clone()).or_default();
        let mut batch_named: HashMap<String, (Option<i64>, u64)> = HashMap::new();
        let mut batch_anon: Vec<(Option<i64>, u64)> = Vec::new();
        match tail_jsonl_incremental(path, &mut entry.cursor, tail_opts, &claude_needles, |line| {
            parse_claude_jsonl_line(line, &mut batch_named, &mut batch_anon);
        }) {
            Ok(outcome) => {
                if outcome.reset_occurred {
                    entry.named.clear();
                    entry.anon.clear();
                }
                for (msg_id, (raw_ts, total)) in batch_named {
                    match entry.named.get_mut(&msg_id) {
                        Some(existing) => {
                            if total > existing.1 {
                                *existing = (raw_ts, total);
                            }
                        }
                        None => {
                            entry.named.insert(msg_id, (raw_ts, total));
                        }
                    }
                }
                entry.anon.extend(batch_anon);
                #[cfg(test)]
                if outcome.bytes_read > 0 || outcome.reset_occurred {
                    entry.read_calls += 1;
                    entry.bytes_read += outcome.bytes_read;
                }
                entry.parsed_offset = outcome.committed_offset;
            }
            Err(_) => {
                cache.remove(path);
            }
        }
    }

    let mut by_msg: HashMap<&str, (i64, u64)> = HashMap::new();
    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;

    for (path, _) in &files {
        let Some(entry) = cache.get(path) else {
            continue;
        };
        for (msg_id, &(raw_ts, total)) in &entry.named {
            let ts = raw_ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            let slot = by_msg.entry(msg_id.as_str()).or_insert((ts, total));
            if total > slot.1 {
                *slot = (ts, total);
            }
        }
        for &(raw_ts, total) in &entry.anon {
            let ts = raw_ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            week_tokens = week_tokens.saturating_add(total);
            if ts >= today_start {
                today_tokens = today_tokens.saturating_add(total);
            }
        }
    }

    for (ts, tok) in by_msg.values() {
        week_tokens = week_tokens.saturating_add(*tok);
        if *ts >= today_start {
            today_tokens = today_tokens.saturating_add(*tok);
        }
    }
    (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
    })
}

pub(crate) fn scan_claude_local_tokens(now_ts: i64) -> Option<AiLocalTokenSummary> {
    let Some(base) = claude_code_dir() else {
        if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
            cache.clear();
        }
        return None;
    };
    let projects = base.join("projects");
    if !projects.is_dir() {
        if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
            cache.clear();
        }
        return None;
    }
    let today_start = Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| Local.from_local_datetime(&ndt).single())
        .map(|dt| dt.timestamp())
        .unwrap_or(now_ts - 43_200);
    let mut cache = CLAUDE_TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    scan_claude_local_tokens_in_roots(&[projects], now_ts, today_start, &mut cache)
}
