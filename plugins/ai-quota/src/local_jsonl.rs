//! 本机 Codex / Claude 会话 JSONL 增量流式扫描器与进程内文件偏移缓存。

use crate::http::{parse_num_flexible, parse_rfc3339_or_epoch, window_label_from_secs};
use crate::model::{
    AiLocalTokenSummary, AiModelTokenUsage, AiProvider, AiQuotaConfig, AiQuotaWindow,
};
use crate::pricing::{estimate_cost_usd, short_model_name};
use chrono::{Local, TimeZone, Timelike, Utc};
use pawkit_core::fs_util::codex_root_dir;
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

static SYNC_WSL_USAGE: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_sync_wsl_usage(enabled: bool) {
    SYNC_WSL_USAGE.store(enabled, Ordering::Relaxed);
}

fn utc_hm_from_ts(ts: Option<i64>) -> Option<(u32, u32)> {
    let dt = Utc.timestamp_opt(ts?, 0).single()?;
    Some((dt.hour(), dt.minute()))
}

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
    all.sort_by_key(|a| std::cmp::Reverse(a.1));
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

#[derive(Clone, Debug)]
struct CodexTokenEvent {
    line_ts: Option<i64>,
    sig: (u64, u64, u64),
    model: String,
    cost_usd: f64,
}

#[derive(Clone, Debug)]
struct ClaudeTokenRec {
    ts: Option<i64>,
    tokens: u64,
    model: String,
    cost_usd: f64,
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
    named: HashMap<String, ClaudeTokenRec>,
    anon: Vec<ClaudeTokenRec>,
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
        let base_in = last_usage
            .get("input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_write = last_usage
            .get("cache_write_input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let cache_read = last_usage
            .get("cached_input_tokens")
            .or_else(|| last_usage.get("cache_read_input_tokens"))
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let inp = base_in.saturating_add(cache_write);
        let out_tok = last_usage
            .get("output_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let total = v
            .pointer("/payload/info/total_token_usage/total_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if inp.saturating_add(out_tok) > 0 {
            let model_raw = v
                .pointer("/payload/info/model")
                .or_else(|| v.pointer("/payload/model"))
                .or_else(|| v.get("model"))
                .and_then(|x| x.as_str())
                .unwrap_or("codex");
            let model = short_model_name(model_raw);
            let cost_usd = estimate_cost_usd(
                &model,
                base_in.saturating_sub(cache_read),
                out_tok,
                cache_read,
                cache_write,
                utc_hm_from_ts(raw_ts),
            );
            token_events.push(CodexTokenEvent {
                line_ts: raw_ts,
                sig: (total, inp, out_tok),
                model,
                cost_usd,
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
    let mut today_cost_usd = 0.0f64;
    let mut week_cost_usd = 0.0f64;
    let mut by_model_map: HashMap<String, AiModelTokenUsage> = HashMap::new();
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
                week_cost_usd += ev.cost_usd;
                let m = by_model_map
                    .entry(ev.model.clone())
                    .or_insert_with(|| AiModelTokenUsage {
                        model: ev.model.clone(),
                        ..Default::default()
                    });
                m.week_tokens = m.week_tokens.saturating_add(sum);
                m.week_cost_usd += ev.cost_usd;
                if line_ts >= today_start {
                    today_tokens = today_tokens.saturating_add(sum);
                    today_cost_usd += ev.cost_usd;
                    m.today_tokens = m.today_tokens.saturating_add(sum);
                    m.today_cost_usd += ev.cost_usd;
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

    let mut by_model: Vec<AiModelTokenUsage> = by_model_map.into_values().collect();
    by_model.sort_by_key(|m| std::cmp::Reverse(m.week_tokens));
    by_model.truncate(6);
    let summary = (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
        today_cost_usd,
        week_cost_usd,
        by_model,
    });
    (summary, fallback_windows)
}

pub(crate) fn scan_codex_local_sessions(now_ts: i64) -> (Option<AiLocalTokenSummary>, Vec<AiQuotaWindow>) {
    let mut roots = Vec::new();
    if let Some(root) = codex_root_dir() {
        roots.push(root.join("sessions"));
        roots.push(root.join("archived_sessions"));
    }
    if SYNC_WSL_USAGE.load(Ordering::Relaxed) {
        roots.extend(crate::wsl::discover_wsl_tool_roots(&[".codex", "sessions"]));
        roots.extend(crate::wsl::discover_wsl_tool_roots(&[".codex", "archived_sessions"]));
    }
    if roots.is_empty() {
        if let Ok(mut cache) = CODEX_SESSION_CACHE.lock() {
            cache.clear();
        }
        return (None, Vec::new());
    }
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
    named: &mut HashMap<String, ClaudeTokenRec>,
    anon: &mut Vec<ClaudeTokenRec>,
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
    let in_tok = usage
        .get("input_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_read = usage
        .get("cache_read_input_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let cache_write = usage
        .get("cache_creation_input_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let out_tok = usage
        .get("output_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let total = in_tok
        .saturating_add(cache_read)
        .saturating_add(cache_write)
        .saturating_add(out_tok);
    if total == 0 {
        return;
    }
    let raw_ts = v.get("timestamp").and_then(parse_rfc3339_or_epoch);
    let model_raw = v
        .pointer("/message/model")
        .or_else(|| v.get("model"))
        .and_then(|x| x.as_str())
        .unwrap_or("claude-sonnet");
    let model = short_model_name(model_raw);
    let cost_usd = estimate_cost_usd(
        &model,
        in_tok,
        out_tok,
        cache_read,
        cache_write,
        utc_hm_from_ts(raw_ts),
    );
    let rec = ClaudeTokenRec {
        ts: raw_ts,
        tokens: total,
        model,
        cost_usd,
    };
    if let Some(msg_id) = v
        .pointer("/message/id")
        .or_else(|| v.get("uuid"))
        .and_then(|x| x.as_str())
    {
        match named.get_mut(msg_id) {
            Some(existing) => {
                if rec.tokens > existing.tokens {
                    *existing = rec;
                }
            }
            None => {
                named.insert(msg_id.to_string(), rec);
            }
        }
    } else {
        anon.push(rec);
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
        let mut batch_named: HashMap<String, ClaudeTokenRec> = HashMap::new();
        let mut batch_anon: Vec<ClaudeTokenRec> = Vec::new();
        match tail_jsonl_incremental(path, &mut entry.cursor, tail_opts, &claude_needles, |line| {
            parse_claude_jsonl_line(line, &mut batch_named, &mut batch_anon);
        }) {
            Ok(outcome) => {
                if outcome.reset_occurred {
                    entry.named.clear();
                    entry.anon.clear();
                }
                for (msg_id, rec) in batch_named {
                    match entry.named.get_mut(&msg_id) {
                        Some(existing) => {
                            if rec.tokens > existing.tokens {
                                *existing = rec;
                            }
                        }
                        None => {
                            entry.named.insert(msg_id, rec);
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

    let mut by_msg: HashMap<&str, (i64, u64, &str, f64)> = HashMap::new();
    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;
    let mut today_cost_usd = 0.0f64;
    let mut week_cost_usd = 0.0f64;
    let mut by_model_map: HashMap<String, AiModelTokenUsage> = HashMap::new();

    for (path, _) in &files {
        let Some(entry) = cache.get(path) else {
            continue;
        };
        for (msg_id, rec) in &entry.named {
            let ts = rec.ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            let slot = by_msg
                .entry(msg_id.as_str())
                .or_insert((ts, rec.tokens, rec.model.as_str(), rec.cost_usd));
            if rec.tokens > slot.1 {
                *slot = (ts, rec.tokens, rec.model.as_str(), rec.cost_usd);
            }
        }
        for rec in &entry.anon {
            let ts = rec.ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            week_tokens = week_tokens.saturating_add(rec.tokens);
            week_cost_usd += rec.cost_usd;
            let m = by_model_map
                .entry(rec.model.clone())
                .or_insert_with(|| AiModelTokenUsage {
                    model: rec.model.clone(),
                    ..Default::default()
                });
            m.week_tokens = m.week_tokens.saturating_add(rec.tokens);
            m.week_cost_usd += rec.cost_usd;
            if ts >= today_start {
                today_tokens = today_tokens.saturating_add(rec.tokens);
                today_cost_usd += rec.cost_usd;
                m.today_tokens = m.today_tokens.saturating_add(rec.tokens);
                m.today_cost_usd += rec.cost_usd;
            }
        }
    }

    for (ts, tok, model_name, cost) in by_msg.values() {
        week_tokens = week_tokens.saturating_add(*tok);
        week_cost_usd += *cost;
        let m = by_model_map
            .entry((*model_name).to_owned())
            .or_insert_with(|| AiModelTokenUsage {
                model: (*model_name).to_owned(),
                ..Default::default()
            });
        m.week_tokens = m.week_tokens.saturating_add(*tok);
        m.week_cost_usd += *cost;
        if *ts >= today_start {
            today_tokens = today_tokens.saturating_add(*tok);
            today_cost_usd += *cost;
            m.today_tokens = m.today_tokens.saturating_add(*tok);
            m.today_cost_usd += *cost;
        }
    }
    let mut by_model: Vec<AiModelTokenUsage> = by_model_map.into_values().collect();
    by_model.sort_by_key(|m| std::cmp::Reverse(m.week_tokens));
    by_model.truncate(6);
    (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
        today_cost_usd,
        week_cost_usd,
        by_model,
    })
}

pub(crate) fn scan_claude_local_tokens(now_ts: i64) -> Option<AiLocalTokenSummary> {
    let mut roots = Vec::new();
    if let Some(base) = claude_code_dir() {
        let projects = base.join("projects");
        if projects.is_dir() {
            roots.push(projects);
        }
    }
    if SYNC_WSL_USAGE.load(Ordering::Relaxed) {
        roots.extend(crate::wsl::discover_wsl_tool_roots(&[".claude", "projects"]));
    }
    if roots.is_empty() {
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
    scan_claude_local_tokens_in_roots(&roots, now_ts, today_start, &mut cache)
}
