//! 官方 API 余额与编程套餐渠道查询（Kimi Code、Kiro、OpenCode Go、DeepSeek、智谱 GLM、MiniMax、Moonshot、OpenRouter）。

use super::{
    detect_kimi_code_path, detect_kiro_path, detect_opencode_path, parse_ratio_window,
    prettify_plan_name,
};
use crate::http::{
    call_get_json, call_post_json, parse_num_flexible, parse_rfc3339_or_epoch,
    window_label_from_secs, FetchError,
};
use crate::local_jsonl::read_utf8_trimmed_bom;
use crate::model::{AiAccountSnapshot, AiQuotaWindow, AiRegion, AiWalletSummary};

pub(crate) fn parse_kimi_usages_body(body: &serde_json::Value, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let mut windows = Vec::new();
    let root = body.get("usages").unwrap_or(body);
    for (key, label, secs) in [
        ("limit_5h", "5小时", 18_000_i64),
        ("limit_7d", "7天", 604_800_i64),
        ("limit_month_total", "月度", 2_592_000_i64),
    ] {
        if let Some(node) = root.get(key) {
            if let Some(win) = parse_ratio_window(node, label, secs) {
                windows.push(win);
            }
        }
    }
    if windows.is_empty() {
        if let Some(u) = body.get("usage") {
            if let Some(win) = parse_ratio_window(u, "7天", 604_800) {
                windows.push(win);
            }
        }
        if let Some(arr) = body.get("limits").and_then(|x| x.as_array()) {
            for (idx, item) in arr.iter().take(3).enumerate() {
                let detail = item.get("detail").unwrap_or(item);
                let dur = item
                    .pointer("/window/duration")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(if idx == 0 { 5 } else { 168 });
                let unit = item
                    .pointer("/window/timeUnit")
                    .and_then(|v| v.as_str())
                    .unwrap_or("HOUR");
                let secs = if unit.contains("DAY") {
                    dur * 86_400
                } else if unit.contains("MIN") {
                    dur * 60
                } else {
                    dur * 3600
                };
                let label = window_label_from_secs(secs, if idx == 0 { "5小时" } else { "周度" });
                if let Some(win) = parse_ratio_window(detail, &label, secs) {
                    windows.push(win);
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("Kimi Code 未返回有效套餐窗口", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Coding".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(super) fn fetch_kimi_code(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let path = detect_kimi_code_path()
        .ok_or_else(|| FetchError::msg("未检测到 ~/.kimi-code 登录凭据", 0))?;
    let raw =
        read_utf8_trimmed_bom(&path).map_err(|_| FetchError::msg("读取 Kimi 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Kimi 凭据格式无效", 30))?;
    let token = json
        .get("access_token")
        .or_else(|| json.pointer("/token/access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Kimi Code 尚未登录", 0))?;

    let auth = format!("Bearer {}", token.trim());
    let hdrs = [("Authorization", auth.as_str())];
    let body = call_get_json("https://api.kimi.com/coding/v1/usages", &hdrs)
        .or_else(|e| {
            if e.status_code == Some(401) || e.status_code == Some(403) {
                call_get_json("https://api.kimi.ai/coding/v1/usages", &hdrs)
            } else {
                Err(e)
            }
        })?;
    parse_kimi_usages_body(&body, now_ts)
}

pub(super) fn fetch_kiro(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let path =
        detect_kiro_path().ok_or_else(|| FetchError::msg("未检测到 Kiro 登录缓存文件", 0))?;
    let raw =
        read_utf8_trimmed_bom(&path).map_err(|_| FetchError::msg("读取 Kiro 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Kiro 凭据格式无效", 30))?;
    let token = json
        .get("accessToken")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Kiro 登录令牌为空", 0))?;
    let profile_arn = json
        .get("profileArn")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let region = json
        .get("region")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| profile_arn.and_then(|arn| arn.split(':').nth(3)))
        .unwrap_or("us-east-1");
    let endpoint = if region == "eu-central-1" {
        "https://q.eu-central-1.amazonaws.com/"
    } else {
        "https://codewhisperer.us-east-1.amazonaws.com/"
    };
    let payload = match profile_arn {
        Some(arn) => serde_json::json!({ "profileArn": arn }),
        None => serde_json::json!({}),
    };
    let auth = format!("Bearer {}", token.trim());
    let body = call_post_json(
        endpoint,
        &[
            (
                "X-Amz-Target",
                "AmazonCodeWhispererService.GetUsageLimits",
            ),
            ("Content-Type", "application/x-amz-json-1.0"),
            ("Authorization", auth.as_str()),
        ],
        &payload.to_string(),
    )?;

    let top_reset = body.get("nextDateReset").and_then(parse_rfc3339_or_epoch);
    let plan = body
        .pointer("/subscriptionInfo/subscriptionTitle")
        .and_then(|v| v.as_str())
        .unwrap_or("Kiro")
        .to_string();

    let mut windows = Vec::new();
    if let Some(list) = body.get("usageBreakdownList").and_then(|v| v.as_array()) {
        for item in list {
            let item_reset = item
                .get("nextDateReset")
                .and_then(parse_rfc3339_or_epoch)
                .or(top_reset);
            let limit = item
                .get("usageLimitWithPrecision")
                .or_else(|| item.get("usageLimit"))
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            let used = item
                .get("currentUsageWithPrecision")
                .or_else(|| item.get("currentUsage"))
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            if limit > 0.0 {
                let rem = (limit - used).max(0.0);
                let pct = ((rem / limit) * 100.0).clamp(0.0, 100.0) as f32;
                let lbl = item
                    .get("displayName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("月度点数")
                    .to_string();
                windows.push(AiQuotaWindow {
                    label: lbl,
                    window_secs: Some(2_592_000),
                    remaining_pct: pct,
                    reset_at_ts: item_reset,
                    count_detail: Some((rem, limit, "点".into())),
                });
            }
            if let Some(trial) = item.get("freeTrialInfo") {
                if trial
                    .get("freeTrialStatus")
                    .and_then(|s| s.as_str())
                    .is_none_or(|s| s.eq_ignore_ascii_case("ACTIVE"))
                {
                    let t_lim = trial
                        .get("usageLimitWithPrecision")
                        .or_else(|| trial.get("usageLimit"))
                        .and_then(parse_num_flexible)
                        .unwrap_or(0.0);
                    let t_used = trial
                        .get("currentUsageWithPrecision")
                        .or_else(|| trial.get("currentUsage"))
                        .and_then(parse_num_flexible)
                        .unwrap_or(0.0);
                    if t_lim > 0.0 {
                        let rem = (t_lim - t_used).max(0.0);
                        windows.push(AiQuotaWindow {
                            label: "试用赠额".into(),
                            window_secs: Some(1_209_600),
                            remaining_pct: ((rem / t_lim) * 100.0).clamp(0.0, 100.0) as f32,
                            reset_at_ts: trial
                                .get("freeTrialExpiry")
                                .and_then(parse_rfc3339_or_epoch),
                            count_detail: Some((rem, t_lim, "点".into())),
                        });
                    }
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("Kiro 未返回有效额度池明细", 45));
    }
    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(crate) fn parse_opencode_go_body(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let usage = body.get("usage").unwrap_or(body);
    let mut windows = Vec::new();
    for (keys, label, secs) in [
        (&["rolling", "five_hour", "limit_5h"][..], "5小时", 18_000_i64),
        (&["weekly", "seven_day", "limit_7d"][..], "7天", 604_800_i64),
        (&["monthly", "limit_month"][..], "月度", 2_592_000_i64),
    ] {
        for k in keys {
            if let Some(node) = usage.get(*k) {
                if let Some(win) = parse_ratio_window(node, label, secs) {
                    windows.push(win);
                    break;
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("OpenCode Go 未返回有效窗口", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Go".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(super) fn fetch_opencode_go(
    key_or_local: Option<&str>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let token = if let Some(k) = key_or_local.filter(|s| !s.trim().is_empty()) {
        k.trim().to_string()
    } else {
        let path = detect_opencode_path()
            .ok_or_else(|| FetchError::msg("未检测到 OpenCode 登录文件", 0))?;
        let raw = read_utf8_trimmed_bom(&path)
            .map_err(|_| FetchError::msg("读取 OpenCode 凭据失败", 30))?;
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| FetchError::msg("OpenCode 凭据格式无效", 30))?;
        json.pointer("/opencode-go/key")
            .or_else(|| json.pointer("/opencode/key"))
            .or_else(|| json.pointer("/opencode/access"))
            .or_else(|| json.get("key"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| FetchError::msg("OpenCode 未配置 Go 套餐凭据", 0))?
    };

    let auth = format!("Bearer {}", token.trim());
    let body = call_get_json(
        "https://opencode.ai/zen/go/v1/usage",
        &[
            ("Authorization", auth.as_str()),
            ("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) OpenCode/Pawkit"),
        ],
    )?;
    parse_opencode_go_body(&body, now_ts)
}

pub(super) fn fetch_deepseek(api_key: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(
        "https://api.deepseek.com/user/balance",
        &[("Authorization", auth.as_str())],
    )?;
    let is_avail = body
        .get("is_available")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let infos = body
        .get("balance_infos")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("DeepSeek 未返回余额明细", 45))?;

    // 优先选余额 > 0 的币种（CNY 优先），否则回退 CNY 或首项
    let chosen = infos
        .iter()
        .find(|i| {
            i.get("currency").and_then(|c| c.as_str()) == Some("CNY")
                && i.get("total_balance")
                    .and_then(parse_num_flexible)
                    .unwrap_or(0.0)
                    > 0.0
        })
        .or_else(|| {
            infos.iter().find(|i| {
                i.get("total_balance")
                    .and_then(parse_num_flexible)
                    .unwrap_or(0.0)
                    > 0.0
            })
        })
        .or_else(|| {
            infos
                .iter()
                .find(|i| i.get("currency").and_then(|c| c.as_str()) == Some("CNY"))
        })
        .or_else(|| infos.first())
        .ok_or_else(|| FetchError::msg("DeepSeek 账户余额为空", 45))?;

    let currency = chosen
        .get("currency")
        .and_then(|v| v.as_str())
        .unwrap_or("CNY");
    let symbol = if currency.eq_ignore_ascii_case("USD") {
        "$"
    } else {
        "¥"
    };
    let total = chosen
        .get("total_balance")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("DeepSeek 余额数值无效", 45))?;
    let granted = chosen
        .get("granted_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);
    let topped_up = chosen
        .get("topped_up_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v != 0.0);

    Ok(AiAccountSnapshot {
        plan: if is_avail {
            "API 钱包".into()
        } else {
            "余额耗尽".into()
        },
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: symbol.into(),
            remaining: total,
            granted,
            topped_up,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

fn parse_glm_body(body: &serde_json::Value, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("success") == Some(&serde_json::Value::Bool(false)) {
        let msg = body
            .get("msg")
            .or_else(|| body.pointer("/error/message"))
            .and_then(|v| v.as_str())
            .unwrap_or("GLM 接口鉴权或状态异常");
        return Err(FetchError::msg(msg, 45));
    }
    if let Some(code) = body.get("code").and_then(|c| c.as_i64()) {
        if code != 0 && code != 200 {
            return Err(FetchError::msg(format!("GLM 返回业务错误 ({code})"), 45));
        }
    }
    let limits = body
        .pointer("/data/limits")
        .or_else(|| body.get("limits"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("GLM 未返回套餐配额列表", 45))?;
    let level = body
        .pointer("/data/level")
        .and_then(|v| v.as_str())
        .map(prettify_plan_name)
        .unwrap_or_else(|| "Coding Plan".into());

    let mut coding_windows = Vec::new();
    let mut tool_windows = Vec::new();
    for item in limits {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let unit = item.get("unit").and_then(|v| v.as_i64()).unwrap_or(3);
        let number = item.get("number").and_then(|v| v.as_i64()).unwrap_or(5).max(1);
        let reset_ts = item.get("nextResetTime").and_then(parse_rfc3339_or_epoch);

        let total = item.get("usage").and_then(parse_num_flexible).unwrap_or(0.0);
        let current = item
            .get("currentValue")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let used_pct_opt = item
            .get("percentage")
            .and_then(parse_num_flexible)
            .map(|p| p as f32)
            .or_else(|| (total > 0.0).then(|| ((current / total) * 100.0) as f32));

        match kind {
            "TOKENS_LIMIT" | "CREDIT_LIMIT" => {
                let Some(used_pct) = used_pct_opt else {
                    continue;
                };
                let secs = match unit {
                    1 => number * 86_400,
                    5 => number * 60,
                    6 => 604_800,
                    _ => number * 3600,
                };
                let label = window_label_from_secs(secs, &format!("{number}小时"));
                coding_windows.push(AiQuotaWindow {
                    label,
                    window_secs: Some(secs),
                    remaining_pct: (100.0 - used_pct).clamp(0.0, 100.0),
                    reset_at_ts: reset_ts,
                    count_detail: None,
                });
            }
            "TIME_LIMIT" if total > 0.0 => {
                let rem = (total - current).max(0.0);
                let used_pct = used_pct_opt.unwrap_or(((current / total) * 100.0) as f32);
                tool_windows.push(AiQuotaWindow {
                    label: "工具调用".into(),
                    window_secs: Some(2_592_000),
                    remaining_pct: (100.0 - used_pct).clamp(0.0, 100.0),
                    reset_at_ts: reset_ts,
                    count_detail: Some((rem, total, "次".into())),
                });
            }
            _ => {}
        }
    }
    if coding_windows.len() < 2 {
        coding_windows.extend(tool_windows.into_iter().take(2 - coding_windows.len()));
    }
    if coding_windows.is_empty() {
        return Err(FetchError::msg("当前账号暂无生效的 GLM Coding 套餐", 45));
    }
    Ok(AiAccountSnapshot {
        plan: level,
        updated_at_ts: now_ts,
        windows: coding_windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(super) fn fetch_glm(api_key: &str, region: AiRegion, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let url = match region {
        AiRegion::Cn => "https://open.bigmodel.cn/api/monitor/usage/quota/limit",
        AiRegion::Global => "https://api.z.ai/api/monitor/usage/quota/limit",
    };
    let body = call_get_json(url, &[("Authorization", api_key.trim())])?;
    parse_glm_body(&body, now_ts)
}

pub(crate) fn parse_minimax_body(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if let Some(code) = body
        .pointer("/base_resp/status_code")
        .and_then(|c| c.as_i64())
    {
        if code != 0 {
            let msg = if code == 1004 || code == 2049 {
                "MiniMax API Key 无效或选错国内/国际站点"
            } else {
                "MiniMax 接口返回状态异常"
            };
            return Err(FetchError::msg(msg, 30));
        }
    }
    let models = body
        .get("model_remains")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("MiniMax 未返回套餐余量", 45))?;

    // 优先取 `general` 或 `MiniMax-M*` 编程主池，排除视频/图像池干扰
    let preferred: Vec<&serde_json::Value> = models
        .iter()
        .filter(|m| {
            let name = m
                .get("model_name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            name == "general" || name.starts_with("minimax-m") || name.starts_with("abab")
        })
        .collect();
    let candidates: Vec<&serde_json::Value> = if preferred.is_empty() {
        models.iter().collect()
    } else {
        preferred
    };

    let mut windows = Vec::new();
    for item in candidates.into_iter().take(2) {
        let total = item
            .get("current_interval_total_count")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let rem = item
            .get("current_interval_usage_count")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let rem_pct_direct = item
            .get("current_interval_remaining_percent")
            .and_then(parse_num_flexible)
            .map(|p| p.clamp(0.0, 100.0) as f32);

        let pct_opt = if total > 0.0 {
            Some(((rem / total) * 100.0).clamp(0.0, 100.0) as f32)
        } else {
            rem_pct_direct
        };
        if let Some(pct) = pct_opt {
            let start_ts = item.get("start_time").and_then(parse_rfc3339_or_epoch);
            let end_ts = item
                .get("end_time")
                .and_then(parse_rfc3339_or_epoch)
                .or_else(|| {
                    item.get("remains_time")
                        .and_then(|v| v.as_i64())
                        .map(|ms| now_ts + (ms / 1000).max(0))
                });
            let secs = start_ts
                .zip(end_ts)
                .map(|(s, e)| (e - s).max(3600))
                .unwrap_or(18_000);
            windows.push(AiQuotaWindow {
                label: window_label_from_secs(secs, "当前周期"),
                window_secs: Some(secs),
                remaining_pct: pct,
                reset_at_ts: end_ts,
                count_detail: (total > 0.0).then_some((rem, total, "次".into())),
            });
        }
        if let Some(wk_pct) = item
            .get("current_weekly_remaining_percent")
            .and_then(parse_num_flexible)
        {
            windows.push(AiQuotaWindow {
                label: "7天".into(),
                window_secs: Some(604_800),
                remaining_pct: wk_pct.clamp(0.0, 100.0) as f32,
                reset_at_ts: item.get("weekly_end_time").and_then(parse_rfc3339_or_epoch),
                count_detail: None,
            });
            break;
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("MiniMax 当前无可用套餐周期", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Token Plan".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(super) fn fetch_minimax(
    api_key: &str,
    region: AiRegion,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let url = match region {
        AiRegion::Cn => "https://api.minimax.cn/v1/token_plan/remains",
        AiRegion::Global => "https://api.minimax.io/v1/token_plan/remains",
    };
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(url, &[("Authorization", auth.as_str())])?;
    parse_minimax_body(&body, now_ts)
}

pub(super) fn fetch_moonshot(
    api_key: &str,
    region: AiRegion,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let (url, symbol) = match region {
        AiRegion::Cn => ("https://api.moonshot.cn/v1/users/me/balance", "¥"),
        AiRegion::Global => ("https://api.moonshot.ai/v1/users/me/balance", "$"),
    };
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(url, &[("Authorization", auth.as_str())])?;
    if let Some(code) = body.get("code").and_then(|c| c.as_i64()) {
        if code != 0 {
            return Err(FetchError::msg("月之暗面返回状态异常", 45));
        }
    }
    let data = body.get("data").unwrap_or(&body);
    let avail = data
        .get("available_balance")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("月之暗面未返回可用余额", 45))?;
    // 保留负现金余额（欠费抵扣代金券场景），便于用户核对账面算术
    let cash = data
        .get("cash_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v.abs() > 1e-6);
    let voucher = data
        .get("voucher_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    Ok(AiAccountSnapshot {
        plan: "API 余额".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: symbol.into(),
            remaining: avail,
            granted: voucher,
            topped_up: cash,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

pub(super) fn fetch_openrouter(api_key: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let auth = format!("Bearer {}", api_key.trim());
    let hdrs = [("Authorization", auth.as_str())];

    let credits_res = call_get_json("https://openrouter.ai/api/v1/credits", &hdrs);
    let key_res = call_get_json("https://openrouter.ai/api/v1/key", &hdrs);

    let mut acc_rem: Option<f64> = None;
    let mut topped_up: Option<f64> = None;
    if let Ok(cjson) = &credits_res {
        let cdata = cjson.get("data").unwrap_or(cjson);
        if let Some(tc) = cdata.get("total_credits").and_then(parse_num_flexible) {
            let tu = cdata
                .get("total_usage")
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            acc_rem = Some((tc - tu).max(0.0));
            if tc > 0.0 {
                topped_up = Some(tc);
            }
        }
    }

    let mut key_rem: Option<f64> = None;
    let mut today_spend = None;
    let mut month_spend = None;
    if let Ok(kjson) = &key_res {
        let kdata = kjson.get("data").unwrap_or(kjson);
        key_rem = kdata
            .pointer("/effective_budget/remaining_usd")
            .or_else(|| kdata.get("limit_remaining"))
            .and_then(parse_num_flexible)
            .map(|v| v.max(0.0));
        today_spend = kdata
            .get("usage_daily")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0);
        month_spend = kdata
            .get("usage_monthly")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0);
    }

    let remaining = match (acc_rem, key_rem) {
        (Some(a), Some(k)) => a.min(k),
        (Some(a), None) => a,
        (None, Some(k)) => k,
        (None, None) => {
            return Err(credits_res
                .err()
                .or_else(|| key_res.err())
                .unwrap_or_else(|| FetchError::msg("OpenRouter 未返回有效额度字段", 45)));
        }
    };

    Ok(AiAccountSnapshot {
        plan: "Credits".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: "$".into(),
            remaining,
            granted: None,
            topped_up,
            today_spend,
            month_spend,
            unlimited: false,
        }),
        local_tokens: None,
    })
}
