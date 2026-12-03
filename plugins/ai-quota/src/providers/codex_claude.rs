//! Codex 与 Claude 本机只读额度查询（配合 `claude_cache` 与本地 JSONL 增量扫描）。

use super::{claude_history_candidates, detect_codex_local, prettify_plan_name};
use crate::claude_cache;
use crate::http::{
    call_get_json, extract_jwt_account_id, parse_num_flexible, parse_rfc3339_or_epoch,
    window_label_from_secs, FetchError,
};
use crate::local_jsonl::{
    read_utf8_trimmed_bom, scan_claude_local_tokens, scan_codex_local_sessions,
};
use crate::model::{AiAccountSnapshot, AiLocalTokenSummary, AiQuotaWindow};

pub(super) fn fetch_codex(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let (local_tokens, fallback_wins) = scan_codex_local_sessions(now_ts);
    let Some(auth_path) = detect_codex_local() else {
        return Err(FetchError::msg("未检测到 ~/.codex/auth.json 登录文件", 0));
    };
    if !auth_path.is_file() {
        if !fallback_wins.is_empty() {
            return Ok(AiAccountSnapshot {
                plan: "本地会话".into(),
                updated_at_ts: now_ts,
                windows: fallback_wins,
                wallet: None,
                local_tokens,
            });
        }
        return Err(FetchError::msg("未检测到 ~/.codex/auth.json 登录文件", 0));
    }
    let raw =
        read_utf8_trimmed_bom(&auth_path).map_err(|_| FetchError::msg("读取 Codex 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Codex 凭据格式无效", 30))?;
    let token = json
        .pointer("/tokens/access_token")
        .or_else(|| json.pointer("/auth_json/tokens/access_token"))
        .or_else(|| json.get("access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Codex 尚未登录账号", 0))?;
    let account_id = json
        .pointer("/tokens/account_id")
        .or_else(|| json.get("account_id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| extract_jwt_account_id(token));

    let auth_hdr = format!("Bearer {}", token.trim());
    let mut hdrs = vec![
        ("Authorization", auth_hdr.as_str()),
        ("User-Agent", "codex-cli/Pawkit"),
    ];
    let acc_owned = account_id.unwrap_or_default();
    if !acc_owned.is_empty() {
        hdrs.push(("ChatGPT-Account-Id", acc_owned.as_str()));
    }

    match call_get_json("https://chatgpt.com/backend-api/wham/usage", &hdrs) {
        Ok(body) => {
            let plan = body
                .get("plan_type")
                .and_then(|v| v.as_str())
                .map(prettify_plan_name)
                .unwrap_or_else(|| "Plus".into());
            let mut windows = Vec::new();
            if let Some(pw) = body.pointer("/rate_limit/primary_window") {
                if let Some(win) = parse_wham_window(pw, "5小时", 18_000, now_ts) {
                    windows.push(win);
                }
            }
            if let Some(sw) = body.pointer("/rate_limit/secondary_window") {
                if let Some(win) = parse_wham_window(sw, "7天", 604_800, now_ts) {
                    windows.push(win);
                }
            }
            if windows.is_empty() && !fallback_wins.is_empty() {
                windows = fallback_wins;
            }
            Ok(AiAccountSnapshot {
                plan,
                updated_at_ts: now_ts,
                windows,
                wallet: None,
                local_tokens,
            })
        }
        Err(e) => {
            // 仅在网络不可达时使用新鲜本地会话回退；401/403 明确上报登录过期
            if !e.is_auth_or_rate_stop() && !fallback_wins.is_empty() {
                Ok(AiAccountSnapshot {
                    plan: "离线会话".into(),
                    updated_at_ts: now_ts,
                    windows: fallback_wins,
                    wallet: None,
                    local_tokens,
                })
            } else {
                Err(e)
            }
        }
    }
}

fn parse_wham_window(
    w: &serde_json::Value,
    default_label: &str,
    default_secs: i64,
    now_ts: i64,
) -> Option<AiQuotaWindow> {
    let used = parse_num_flexible(w.get("used_percent")?)? as f32;
    let secs = w
        .get("limit_window_seconds")
        .and_then(|v| v.as_i64())
        .unwrap_or(default_secs);
    let reset_at = w
        .get("reset_at")
        .and_then(parse_rfc3339_or_epoch)
        .or_else(|| {
            w.get("reset_after_seconds")
                .and_then(|v| v.as_i64())
                .map(|after| now_ts + after.max(0))
        });
    Some(AiQuotaWindow {
        label: window_label_from_secs(secs, default_label),
        window_secs: Some(secs),
        remaining_pct: (100.0 - used).clamp(0.0, 100.0),
        reset_at_ts: reset_at,
        count_detail: None,
    })
}

/// 解析 Claude 本地 JSON 快照（严格遵守 `u.fh`/`u.sd` `0..=100` 百分比刻度并过滤过期 `resets_at`）。
pub(crate) fn parse_claude_history_value(v: &serde_json::Value, now_ts: i64) -> Option<(i64, Vec<AiQuotaWindow>)> {
    // 1. Claude Desktop `plan-usage-history.json` (`version == 2`, `samples[]`)
    if let Some(samples) = v.get("samples").and_then(|s| s.as_array()) {
        if v.get("version").and_then(|ver| ver.as_i64()).unwrap_or(2) == 2 {
            let best = samples
                .iter()
                .filter_map(|item| {
                    let t = item.get("t").and_then(parse_rfc3339_or_epoch)?;
                    (t > 0 && t <= now_ts + 300).then_some((t, item))
                })
                .max_by_key(|(t, _)| *t);

            if let Some((sample_ts, last)) = best {
                let mut wins = Vec::new();
                for (ptr, label, secs) in [
                    ("/u/fh", "5小时", 18_000_i64),
                    ("/u/sd", "7天", 604_800_i64),
                ] {
                    if let Some(u) = last
                        .pointer(ptr)
                        .and_then(parse_num_flexible)
                        .filter(|&u| (0.0..=100.0).contains(&u))
                    {
                        wins.push(AiQuotaWindow {
                            label: label.into(),
                            window_secs: Some(secs),
                            remaining_pct: (100.0 - u as f32).clamp(0.0, 100.0),
                            reset_at_ts: None,
                            count_detail: None,
                        });
                    }
                }
                if !wins.is_empty() {
                    return Some((sample_ts, wins));
                }
            }
        }
    }

    // 2. Claude Code statusLine 采集 JSON (`rate_limits.{five_hour, seven_day}`)
    if let Some(rl) = v.get("rate_limits") {
        let sample_ts = v
            .get("at")
            .or_else(|| v.get("updated_at"))
            .and_then(parse_rfc3339_or_epoch)
            .filter(|&t| t > 0 && t <= now_ts + 300)?;
        let mut wins = Vec::new();
        for (key, label, secs) in [
            ("five_hour", "5小时", 18_000_i64),
            ("seven_day", "7天", 604_800_i64),
        ] {
            if let Some(node) = rl.get(key) {
                let reset_at = node.get("resets_at").and_then(parse_rfc3339_or_epoch);
                if reset_at.is_some_and(|t| t <= now_ts) {
                    continue;
                }
                if let Some(used) = node
                    .get("used_percentage")
                    .or_else(|| node.get("utilization"))
                    .and_then(parse_num_flexible)
                    .filter(|&u| (0.0..=100.0).contains(&u))
                {
                    wins.push(AiQuotaWindow {
                        label: label.into(),
                        window_secs: Some(secs),
                        remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
                        reset_at_ts: reset_at,
                        count_detail: None,
                    });
                }
            }
        }
        if !wins.is_empty() {
            return Some((sample_ts, wins));
        }
    }
    None
}

fn extract_claude_history_org(v: &serde_json::Value, now_ts: i64) -> Option<String> {
    let samples = v.get("samples")?.as_array()?;
    samples
        .iter()
        .filter_map(|item| {
            let t = item.get("t").and_then(parse_rfc3339_or_epoch)?;
            let org = item.get("org").and_then(|o| o.as_str())?.trim();
            (t > 0 && t <= now_ts + 300 && !org.is_empty()).then_some((t, org.to_string()))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, org)| org)
}

pub(crate) fn merge_claude_local_sources(
    cache_snap: Option<claude_cache::ClaudeCacheSnapshot>,
    history_snap: Option<(i64, Vec<AiQuotaWindow>)>,
    local_tokens: Option<AiLocalTokenSummary>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    // 优先采用 Claude Desktop Chromium `Cache_Data` 新鲜窗口（含真实剩余 % 与官方重置时间），
    // 同时始终保留 `~/.claude` 本地 JSONL Token 统计作为补充元数据或降级回退。
    if let Some(cache) = cache_snap {
        let history_has_resets = history_snap
            .as_ref()
            .is_some_and(|(_, ws)| ws.iter().any(|w| w.reset_at_ts.is_some()));
        let prefer_cache = history_snap.as_ref().is_none_or(|(hist_ts, _)| {
            cache.updated_at_ts >= *hist_ts - 60 || !history_has_resets
        });
        if prefer_cache {
            return Ok(AiAccountSnapshot {
                plan: "Desktop 缓存".into(),
                updated_at_ts: cache.updated_at_ts,
                windows: cache.windows,
                wallet: None,
                local_tokens,
            });
        }
    }

    if let Some((sample_ts, windows)) = history_snap {
        return Ok(AiAccountSnapshot {
            plan: "本地记录".into(),
            updated_at_ts: sample_ts,
            windows,
            wallet: None,
            local_tokens,
        });
    }
    if let Some(tokens) = local_tokens {
        // 严禁伪造虚假 100% 窗口：仅诚实上报本机 Token 统计
        return Ok(AiAccountSnapshot {
            plan: "本机会话".into(),
            updated_at_ts: now_ts,
            windows: Vec::new(),
            wallet: None,
            local_tokens: Some(tokens),
        });
    }
    Err(FetchError::msg(
        "未检测到本机 Claude 用量缓存、历史记录或会话目录",
        0,
    ))
}

pub(super) fn fetch_claude_local(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let local_tokens = scan_claude_local_tokens(now_ts);
    let mut newest_history: Option<(i64, Vec<AiQuotaWindow>)> = None;
    let mut latest_org: Option<(i64, String)> = None;

    for path in claude_history_candidates() {
        let Ok(raw) = read_utf8_trimmed_bom(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let Some((sample_ts, wins)) = parse_claude_history_value(&v, now_ts) {
            if let Some(org) = extract_claude_history_org(&v, now_ts) {
                if latest_org.as_ref().is_none_or(|(t, _)| sample_ts >= *t) {
                    latest_org = Some((sample_ts, org));
                }
            }
            if newest_history.as_ref().is_none_or(|(t, _)| sample_ts >= *t) {
                newest_history = Some((sample_ts, wins));
            }
        }
    }

    let org_hint = latest_org.as_ref().map(|(_, o)| o.as_str());
    let cache_snap = claude_cache::read_latest_claude_cache(org_hint, now_ts)
        .or_else(|| org_hint.and_then(|_| claude_cache::read_latest_claude_cache(None, now_ts)));

    merge_claude_local_sources(cache_snap, newest_history, local_tokens, now_ts)
}
