//! AI 聚合中转站地址规范化、安全校验与 New API / Sub2API / One API 自动探测解析。

use super::parse_ratio_window;
use crate::http::{
    call_get_json, extract_url_host, is_exact_loopback_host, parse_num_flexible, FetchError,
};
use crate::model::{AiAccountSnapshot, AiQuotaWindow, AiWalletSummary, RelayFlavor};

/// 标准化中转站地址（多轮剥离末尾常见误填的 `/v1/chat/completions`、`/console/token`、`/dashboard` 等路径）。
pub fn normalize_relay_site_url(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return s;
    }
    if let Some(q_idx) = s.find(['?', '#']) {
        s.truncate(q_idx);
        s = s.trim_end_matches('/').to_string();
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("https://{s}");
    }
    let suffixes = [
        "/v1/chat/completions",
        "/v1/messages",
        "/v1/responses",
        "/v1/models",
        "/v1",
        "/console/token",
        "/console/topup",
        "/console",
        "/dashboard",
        "/app/tokens",
        "/app/api-keys",
        "/keys",
        "/token",
    ];
    loop {
        let mut stripped = false;
        let lower = s.to_ascii_lowercase();
        for suffix in suffixes {
            if s.len() > suffix.len() + 8 && lower.ends_with(suffix) {
                s.truncate(s.len() - suffix.len());
                s = s.trim_end_matches('/').to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

pub(crate) fn validate_relay_base(site_url: &str, allow_http: bool) -> Result<String, FetchError> {
    let base = normalize_relay_site_url(site_url);
    if base.is_empty() {
        return Err(FetchError::msg("请填写中转站地址", 0));
    }
    let Some((scheme, host)) = extract_url_host(&base) else {
        return Err(FetchError::msg("中转站地址格式无效（请勿包含账号密码或空白字符）", 0));
    };
    if scheme == "http" && !allow_http && !is_exact_loopback_host(&host) {
        return Err(FetchError::msg(
            "公网中转站请使用 https:// 加密地址（局域网可在高级项开启 HTTP）",
            0,
        ));
    }
    Ok(base)
}

pub(super) fn fetch_relay(
    site_url: &str,
    allow_http: bool,
    flavor: RelayFlavor,
    api_key: &str,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let base = validate_relay_base(site_url, allow_http)?;
    let auth = format!("Bearer {}", api_key.trim());

    match flavor {
        RelayFlavor::NewApi => probe_new_api(&base, &auth, now_ts),
        RelayFlavor::Sub2Api => probe_sub2api(&base, &auth, now_ts),
        RelayFlavor::OneApi => probe_one_api(&base, &auth, now_ts),
        RelayFlavor::Auto => {
            match probe_new_api(&base, &auth, now_ts) {
                Ok(snap) => return Ok(snap),
                Err(e) if e.is_auth_or_rate_stop() => return Err(e),
                Err(_) => {}
            }
            match probe_sub2api(&base, &auth, now_ts) {
                Ok(snap) => return Ok(snap),
                Err(e) if e.is_auth_or_rate_stop() => return Err(e),
                Err(_) => {}
            }
            probe_one_api(&base, &auth, now_ts)
        }
    }
}

pub(crate) fn parse_new_api_payload(
    body: &serde_json::Value,
    status_body: Option<&serde_json::Value>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("code") == Some(&serde_json::Value::Bool(false))
        || body.get("success") == Some(&serde_json::Value::Bool(false))
    {
        return Err(FetchError::msg("New API 返回错误状态", 45));
    }
    let data = body
        .get("data")
        .filter(|d| d.is_object())
        .ok_or_else(|| FetchError::msg("非标准 New API 令牌响应", 45))?;

    let is_token_usage = data.get("object").and_then(|v| v.as_str()) == Some("token_usage")
        || (data.get("total_available").is_some() && data.get("unlimited_quota").is_some());
    if !is_token_usage {
        return Err(FetchError::msg("响应缺少 token_usage 字段", 45));
    }

    let unlimited = data
        .get("unlimited_quota")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // 解析 `/api/status` 的换算单位与币种展示偏好（始终按 `quota_per_unit` 换算，绝不按 `<10000` 阈值跳过）
    let mut quota_per_unit = 500_000.0_f64;
    let mut symbol = "$".to_string();
    let mut rate = 1.0_f64;
    let mut token_mode = false;
    if let Some(st_data) = status_body.and_then(|s| s.get("data").or(Some(s))) {
        if let Some(qpu) = st_data
            .get("quota_per_unit")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0)
        {
            quota_per_unit = qpu;
        }
        let disp = st_data
            .get("quota_display_type")
            .and_then(|v| v.as_str())
            .unwrap_or("USD");
        if disp.eq_ignore_ascii_case("TOKENS") {
            token_mode = true;
            symbol.clear();
        } else if disp.eq_ignore_ascii_case("CNY") {
            symbol = "¥".into();
            if let Some(r) = st_data
                .get("usd_exchange_rate")
                .and_then(parse_num_flexible)
                .filter(|&r| r > 0.0)
            {
                rate = r;
            }
        } else if disp.eq_ignore_ascii_case("CUSTOM") {
            if let Some(sym) = st_data
                .get("custom_currency_symbol")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                symbol = sym.trim().to_string();
            }
            if let Some(r) = st_data
                .get("custom_currency_exchange_rate")
                .and_then(parse_num_flexible)
                .filter(|&r| r > 0.0)
            {
                rate = r;
            }
        }
    }

    let raw_avail = data
        .get("total_available")
        .and_then(parse_num_flexible)
        .unwrap_or(0.0);
    let raw_granted = data
        .get("total_granted")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    let convert = |q: f64| -> f64 {
        if token_mode {
            q.max(0.0)
        } else {
            (q.max(0.0) / quota_per_unit) * rate
        }
    };

    Ok(AiAccountSnapshot {
        plan: "New API".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: if symbol.is_empty() { "$".into() } else { symbol },
            remaining: convert(raw_avail),
            granted: None,
            topped_up: (!unlimited).then(|| raw_granted.map(convert)).flatten(),
            today_spend: None,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}

fn probe_new_api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let hdrs = [("Authorization", auth)];
    let body = call_get_json(&format!("{base}/api/usage/token/"), &hdrs).or_else(|e| {
        if matches!(e.status_code, Some(301 | 302 | 307 | 308 | 404)) {
            call_get_json(&format!("{base}/api/usage/token"), &hdrs)
        } else {
            Err(e)
        }
    })?;
    let status_body = call_get_json(&format!("{base}/api/status"), &[]).ok();
    parse_new_api_payload(&body, status_body.as_ref(), now_ts)
}

pub(crate) fn parse_sub2api_payload(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("isValid") == Some(&serde_json::Value::Bool(false)) {
        return Err(FetchError::with_status(401, "Sub2API 令牌已失效或被禁用", 0));
    }
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or_else(|| FetchError::msg("非 Sub2API 响应格式", 45))?;

    let mut windows = Vec::new();
    // 1. `rate_limits` 数组 (`5h` / `1d` / `7d`)
    if let Some(rls) = body.get("rate_limits").and_then(|v| v.as_array()) {
        for rl in rls {
            let wname = rl.get("window").and_then(|v| v.as_str()).unwrap_or("");
            let (lbl, secs) = match wname {
                "5h" => ("5小时", 18_000_i64),
                "1d" => ("今日", 86_400_i64),
                "7d" => ("7天", 604_800_i64),
                _ => ("窗口", 18_000_i64),
            };
            if let Some(win) = parse_ratio_window(rl, lbl, secs) {
                windows.push(win);
            }
        }
    }
    // 2. `subscription` 周期限额 (`daily` / `weekly` / `monthly`)
    let mut sub_unlimited = false;
    if let Some(sub) = body.get("subscription") {
        if sub.get("remaining").and_then(parse_num_flexible) == Some(-1.0) {
            sub_unlimited = true;
        }
        for (lim_k, use_k, lbl, secs) in [
            ("daily_limit_usd", "daily_usage_usd", "今日", 86_400_i64),
            ("weekly_limit_usd", "weekly_usage_usd", "7天", 604_800_i64),
            ("monthly_limit_usd", "monthly_usage_usd", "月度", 2_592_000_i64),
        ] {
            if let Some(lim) = sub
                .get(lim_k)
                .and_then(parse_num_flexible)
                .filter(|&v| v > 0.0)
            {
                let used = sub.get(use_k).and_then(parse_num_flexible).unwrap_or(0.0);
                let pct = ((1.0 - used / lim) * 100.0).clamp(0.0, 100.0) as f32;
                windows.push(AiQuotaWindow {
                    label: lbl.into(),
                    window_secs: Some(secs),
                    remaining_pct: pct,
                    reset_at_ts: None,
                    count_detail: None,
                });
            }
        }
    }

    let quota_node = body.get("quota");
    let quota_rem = quota_node
        .and_then(|q| q.get("remaining"))
        .and_then(parse_num_flexible);
    let quota_lim = quota_node
        .and_then(|q| q.get("limit"))
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);
    let bal = body
        .get("balance")
        .or_else(|| body.get("remaining"))
        .and_then(parse_num_flexible)
        .or(quota_rem);
    let today_spend = body
        .pointer("/usage/today/actual_cost")
        .or_else(|| body.pointer("/today/actual_cost"))
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    let unlimited = sub_unlimited || quota_rem.is_some_and(|r| r < 0.0 && mode == "quota_limited");
    if windows.is_empty() && bal.is_none() && !unlimited {
        return Err(FetchError::msg("Sub2API 未返回可识别的配额或余额字段", 45));
    }

    Ok(AiAccountSnapshot {
        plan: "Sub2API".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: (bal.is_some() || unlimited).then(|| AiWalletSummary {
            currency_symbol: "$".into(),
            remaining: bal.unwrap_or(0.0).max(0.0),
            granted: None,
            topped_up: quota_lim,
            today_spend,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}

fn probe_sub2api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let body = call_get_json(&format!("{base}/v1/usage"), &[("Authorization", auth)])?;
    parse_sub2api_payload(&body, now_ts)
}

fn probe_one_api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let hdrs = [("Authorization", auth)];
    let sub_body = call_get_json(&format!("{base}/v1/dashboard/billing/subscription"), &hdrs)
        .or_else(|e| {
            if e.is_auth_or_rate_stop() {
                Err(e)
            } else {
                call_get_json(&format!("{base}/dashboard/billing/subscription"), &hdrs)
            }
        })?;
    if sub_body.get("error").is_some_and(|e| !e.is_null()) {
        return Err(FetchError::msg("中转站账单接口返回错误", 45));
    }
    let hard_limit = sub_body
        .get("hard_limit_usd")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("中转站未返回标准账单字段", 45))?;

    let unlimited = hard_limit >= 99_999_999.0;
    let remaining = if unlimited {
        0.0
    } else {
        let ubody = call_get_json(&format!("{base}/v1/dashboard/billing/usage"), &hdrs).or_else(
            |e| {
                if e.is_auth_or_rate_stop() {
                    Err(e)
                } else {
                    call_get_json(&format!("{base}/dashboard/billing/usage"), &hdrs)
                }
            },
        )?;
        let used_cents = ubody
            .get("total_usage")
            .and_then(parse_num_flexible)
            .ok_or_else(|| FetchError::msg("中转站未返回已用账单明细", 45))?;
        (hard_limit - used_cents / 100.0).max(0.0)
    };

    Ok(AiAccountSnapshot {
        plan: "One API".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: "$".into(),
            remaining,
            granted: None,
            topped_up: (!unlimited && hard_limit > 0.0).then_some(hard_limit),
            today_spend: None,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}
