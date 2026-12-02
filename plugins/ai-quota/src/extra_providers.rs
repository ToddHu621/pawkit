//! 扩展 AI 额度渠道解析与只读查询实现：
//! - `CursorGrok`（Cursor / Grok Bot 周额度）
//! - `GeminiWeb`（Gemini 网页版订阅额度）
//! - `Doubao`（豆包网页会员额度）
//! - `WorkBuddy`（WorkBuddy 积分汇总）
//! - `Antigravity`（Antigravity CLI 只读额度与积分查询）

use crate::{
    build_quota_http_agents, call_post_json, map_ureq_error, parse_num_flexible,
    parse_rfc3339_or_epoch, user_home_dir, AiAccountSnapshot, AiQuotaWindow, AiWalletSummary,
    FetchError,
};
use base64::Engine;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
const FIVE_HOURS_SECS: i64 = 5 * 3600;
const WEEKLY_SECS: i64 = 7 * 86_400;

// ============================================================================
// 1. Cursor / Grok Bot
// ============================================================================

const CURSOR_USAGE_ENDPOINT: &str =
    "https://api2.cursor.sh/aiserver.v1.DashboardService/GetSandUsageStatus";

/// 生成与 Cursor / Grok Bot 客户端一致的 `x-cursor-checksum` 请求校验头。
pub(crate) fn cursor_checksum(machine: &str, millis: i64) -> String {
    let stamp = (millis / 1_000_000) as u32;
    let mut bytes = [
        (stamp >> 8) as u8,
        stamp as u8,
        (stamp >> 24) as u8,
        (stamp >> 16) as u8,
        (stamp >> 8) as u8,
        stamp as u8,
    ];
    let mut previous = 165u8;
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = (*byte ^ previous).wrapping_add(i as u8);
        previous = *byte;
    }
    format!(
        "{}{machine}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

fn generate_request_uuid() -> String {
    static REQ_SEQ: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let seq = REQ_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let hi = nanos
        .wrapping_mul(0x517C_C1B7_2722_0A95)
        .rotate_left(19)
        ^ pid.wrapping_mul(0x94D0_49BB_1331_11EB);
    let lo = seq
        .wrapping_mul(0xBF58_476D_1CE4_E5B9)
        .rotate_left(27)
        ^ nanos.wrapping_mul(0x2545_F491_4F6C_DD1D);
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

pub(crate) fn detect_cursor_grok_local_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("Grok Bot").join("sand-secrets.json"))
        .filter(|p| p.is_file())
}

pub(crate) fn extract_cursor_grok_token_from_file(path: &Path) -> Result<String, String> {
    let raw = std::fs::read(path).map_err(|_| "未找到本机 Grok Bot 登录文件".to_string())?;
    let root: Value =
        serde_json::from_slice(&raw).map_err(|_| "Grok Bot 登录文件格式无效".to_string())?;

    if let Some(direct) = root
        .get("accessToken")
        .or_else(|| root.get("access_token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(direct.to_string());
    }

    let accounts_node = match root.get("cursor-accounts") {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s)
            .map_err(|_| "Grok Bot 账号列表格式无效".to_string())?,
        Some(other) => other.clone(),
        None => return Err("Grok Bot 登录文件中未包含账号凭据".into()),
    };
    let entries = accounts_node
        .get("accounts")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| "Grok Bot 尚未登录账号".to_string())?;
    let active_slot = accounts_node
        .get("active")
        .and_then(Value::as_str)
        .filter(|s| entries.contains_key(*s))
        .or_else(|| entries.keys().next().map(String::as_str))
        .ok_or_else(|| "Grok Bot 尚未登录账号".to_string())?;
    let token_raw = entries[active_slot]
        .get("cursor-access-token")
        .or_else(|| entries[active_slot].get("accessToken"))
        .or_else(|| entries[active_slot].get("access_token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Grok Bot 凭据缺少访问令牌".to_string())?;

    // Electron safeStorage 加密封装（scoped:v1: 或 base64 v10/v11）在无本机解密时提示手动填写 Bearer Token
    let looks_encrypted = token_raw.starts_with("scoped:v1:")
        || base64::engine::general_purpose::STANDARD
            .decode(token_raw)
            .ok()
            .is_some_and(|b| b.starts_with(b"v10") || b.starts_with(b"v11"));
    if looks_encrypted {
        return Err("检测到本机 Grok Bot 凭据已加密，请在设置中粘贴 Bearer Token".into());
    }
    Ok(token_raw.to_string())
}

pub(crate) fn parse_cursor_grok_response(
    v: &Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    if v["usesPooledEnterpriseAllowance"].as_bool() == Some(true) {
        return Err("企业共享额度未提供个人百分比".into());
    }
    if v["hasNonZeroIncludedLimit"].as_bool() == Some(false) {
        return Err("此账号没有可显示的套餐额度".into());
    }
    let used = parse_num_flexible(&v["usagePercent"])
        .filter(|n| (0.0..=100.0).contains(n))
        .ok_or_else(|| "服务未返回有效的额度百分比".to_string())?;
    let reset_at_ts = parse_rfc3339_or_epoch(&v["nextResetTimestampUtc"]);
    let window_secs = parse_rfc3339_or_epoch(&v["currentPeriodStart"])
        .zip(reset_at_ts)
        .and_then(|(start, end)| end.checked_sub(start))
        .filter(|&secs| secs > 0);
    let plan = ["grokPlanLabel", "cursorPlanName"]
        .iter()
        .find_map(|key| {
            v.get(*key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("")
        .to_string();
    let label = if v["isUnified"].as_bool() == Some(true) {
        "共享周额度"
    } else {
        "本周"
    };

    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows: vec![AiQuotaWindow {
            label: label.into(),
            window_secs,
            remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
            reset_at_ts,
            count_detail: None,
        }],
        wallet: None,
        local_tokens: None,
    })
}

pub(crate) fn fetch_cursor_grok(
    secret_opt: Option<&str>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let token = if let Some(raw) = secret_opt.map(str::trim).filter(|s| !s.is_empty()) {
        raw.strip_prefix("Bearer ")
            .or_else(|| raw.strip_prefix("bearer "))
            .unwrap_or(raw)
            .trim()
            .to_string()
    } else if let Some(path) = detect_cursor_grok_local_path() {
        extract_cursor_grok_token_from_file(&path).map_err(|m| FetchError::msg(m, 0))?
    } else {
        return Err(FetchError::msg(
            "未配置 Cursor / Grok Bot Bearer Token，请在设置中填写",
            0,
        ));
    };

    let req_id = generate_request_uuid();
    let checksum = cursor_checksum(&req_id, chrono::Utc::now().timestamp_millis());
    let auth_hdr = format!("Bearer {token}");
    let body = call_post_json(
        CURSOR_USAGE_ENDPOINT,
        &[
            ("Authorization", auth_hdr.as_str()),
            ("Content-Type", "application/json"),
            ("Connect-Protocol-Version", "1"),
            ("x-cursor-client-type", "sand"),
            ("x-cursor-client-version", "0.1.0"),
            ("x-cursor-checksum", checksum.as_str()),
            ("x-request-id", req_id.as_str()),
            ("x-sand-box-namespace", "prod"),
            ("x-ghost-mode", "true"),
        ],
        "{}",
    )?;
    parse_cursor_grok_response(&body, now_ts).map_err(|m| FetchError::msg(m, 60))
}

// ============================================================================
// 2. Gemini 网页版
// ============================================================================

const GEMINI_WEB_ENDPOINT: &str =
    "https://gemini.google.com/_/BardChatUi/graphql/schemas/GEMINI_WEB_GRAPHQL/executeQuery";
const GEMINI_QUERY_SIGNATURE: &str = "2/dWbCvkVB0X16r9NPnxifeOAAqdCqMf0xeWvau9yPy7g=";
const GEMINI_LOGIN_ERROR: &str = "Gemini 登录已失效，请重新粘贴 Google Cookie";
const GEMINI_PARSE_ERROR: &str = "Gemini 额度接口已变化，暂时无法读取";

pub(crate) fn validate_gemini_cookie(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty()
        || stripped.len() > 32_768
        || !stripped.is_ascii()
        || stripped.bytes().any(|b| b < 32 || b == 127)
    {
        return Err("请粘贴有效的 Google Cookie 请求头".into());
    }
    let has_google_session = stripped.split(';').any(|part| {
        part.trim().split_once('=').is_some_and(|(name, val)| {
            matches!(name, "SID" | "__Secure-1PSID" | "__Secure-3PSID") && !val.is_empty()
        })
    });
    if !has_google_session {
        return Err("Cookie 中缺少 Google 登录会话（SID / __Secure-1PSID），请重新复制".into());
    }
    Ok(stripped.to_string())
}

pub(crate) fn validate_gemini_email_optional(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 254
        || !trimmed.is_ascii()
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
        || trimmed.split('@').count() != 2
        || !trimmed.split('@').all(|part| !part.is_empty())
    {
        return Err("Google 邮箱格式无效，留空可默认使用当前主账号".into());
    }
    Ok(Some(trimmed))
}

pub(crate) fn build_gemini_request_url(email: Option<&str>) -> String {
    let mut u = url::Url::parse(GEMINI_WEB_ENDPOINT).expect("valid static Gemini endpoint");
    let variables = json!({
        "g1Request": { "entrypoints": ["GEMINI_USAGE_SETTINGS_UPGRADE_BANNER"] },
        "workspaceRequest": { "recommendationsForSurfaceRequests": [] }
    })
    .to_string();
    {
        let mut pairs = u.query_pairs_mut();
        pairs
            .append_pair("query_signature", GEMINI_QUERY_SIGNATURE)
            .append_pair("variables", &variables);
        if let Some(addr) = email.map(str::trim).filter(|s| !s.is_empty()) {
            pairs.append_pair("authuser", addr);
        }
    }
    u.into()
}

pub(crate) fn gemini_redirect_target(current: &str, location: &str) -> Option<String> {
    let target = url::Url::parse(current).ok()?.join(location).ok()?;
    let safe = target.scheme() == "https"
        && target.host_str() == Some("gemini.google.com")
        && target.port_or_known_default() == Some(443)
        && target.username().is_empty()
        && target.password().is_none()
        && target
            .path()
            .ends_with("/_/BardChatUi/graphql/schemas/GEMINI_WEB_GRAPHQL/executeQuery");
    safe.then(|| target.into())
}

pub(crate) fn parse_gemini_web_value(
    value: &Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    let data = value
        .as_array()
        .ok_or(GEMINI_PARSE_ERROR)?
        .iter()
        .filter_map(|item| item.get("data"))
        .find(|d| d.get("viewer").is_some())
        .ok_or(GEMINI_PARSE_ERROR)?;
    if data["viewer"].is_null() {
        return Err(GEMINI_LOGIN_ERROR.into());
    }
    let usage = data
        .pointer("/viewer/rpcs/getUsageInfo")
        .ok_or(GEMINI_PARSE_ERROR)?;
    let pools = usage["pools"].as_array().ok_or(GEMINI_PARSE_ERROR)?;

    let mut windows = Vec::new();
    for (pool_kind, secs, label) in [
        ("GXU_FIVE_HOURLY", FIVE_HOURS_SECS, "5 小时"),
        ("GXU_WEEKLY", WEEKLY_SECS, "本周"),
    ] {
        let Some(pool) = pools.iter().find(|p| p["poolType"] == pool_kind) else {
            continue;
        };
        let Some(used_ratio) = pool["percentageUsed"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
        else {
            continue;
        };
        let reset_at_ts = parse_rfc3339_or_epoch(&pool["gxu"]["windowRefreshesAt"]);
        windows.push(AiQuotaWindow {
            label: label.into(),
            window_secs: Some(secs),
            remaining_pct: (100.0 - used_ratio * 100.0).clamp(0.0, 100.0) as f32,
            reset_at_ts,
            count_detail: None,
        });
    }
    if windows.is_empty() {
        return Err("此 Google 账号暂未提供 Gemini 订阅额度".into());
    }
    let plan = match usage["subscriptionTier"].as_str() {
        Some("TIER1") => "AI Pro",
        Some("TIER2") => "AI Ultra",
        _ => "",
    }
    .to_string();

    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(crate) fn decode_gemini_web_response(
    raw: &str,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    let trimmed = raw.trim_start();
    let body = trimmed.strip_prefix(")]}'").unwrap_or(trimmed).trim_start();
    if body.starts_with('<') {
        return Err(GEMINI_LOGIN_ERROR.into());
    }
    let value: Value = serde_json::from_str(body).map_err(|_| GEMINI_PARSE_ERROR.to_string())?;
    parse_gemini_web_value(&value, now_ts)
}

pub(crate) fn fetch_gemini_web(
    cookie_raw: &str,
    email_raw: &str,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let cookie = validate_gemini_cookie(cookie_raw).map_err(|m| FetchError::msg(m, 0))?;
    let email = validate_gemini_email_optional(email_raw).map_err(|m| FetchError::msg(m, 0))?;
    let start_url = build_gemini_request_url(email.as_deref());
    let agents = build_quota_http_agents(&start_url);
    let mut last_err = FetchError::msg("无法连接 Gemini，请检查网络或代理", 30);

    for agent in agents {
        let mut current = start_url.clone();
        let mut transport_failed = false;
        for _ in 0..3 {
            let call_res = agent
                .get(&current)
                .set("Cookie", &cookie)
                .set("Accept", "application/json")
                .set("Referer", "https://gemini.google.com/usage")
                .set("User-Agent", concat!("Mozilla/5.0 Pawkit/", env!("CARGO_PKG_VERSION")))
                .call();
            match call_res {
                Ok(resp) => {
                    let status = resp.status();
                    if (300..400).contains(&status) {
                        match resp
                            .header("Location")
                            .and_then(|loc| gemini_redirect_target(&current, loc))
                        {
                            Some(next) => {
                                current = next;
                                continue;
                            }
                            None => return Err(FetchError::with_status(status, GEMINI_LOGIN_ERROR, 0)),
                        }
                    }
                    let mut body = String::new();
                    resp.into_reader()
                        .take(MAX_RESPONSE_BYTES + 1)
                        .read_to_string(&mut body)
                        .map_err(|_| FetchError::msg("读取 Gemini 额度响应超时", 30))?;
                    if body.len() as u64 > MAX_RESPONSE_BYTES {
                        return Err(FetchError::msg("Gemini 响应体积超限，已安全中止", 60));
                    }
                    return decode_gemini_web_response(&body, now_ts).map_err(|m| {
                        let cd = if m == GEMINI_LOGIN_ERROR { 0 } else { 60 };
                        FetchError::msg(m, cd)
                    });
                }
                Err(ureq::Error::Transport(_)) => {
                    last_err = FetchError::msg("无法连接 Gemini，请检查网络或代理", 30);
                    transport_failed = true;
                    break;
                }
                Err(ureq::Error::Status(401 | 403, _)) => {
                    return Err(FetchError::with_status(401, GEMINI_LOGIN_ERROR, 0));
                }
                Err(other) => return Err(map_ureq_error(other)),
            }
        }
        if !transport_failed {
            return Err(FetchError::msg(GEMINI_LOGIN_ERROR, 0));
        }
    }
    Err(last_err)
}

// ============================================================================
// 3. 豆包（Doubao）
// ============================================================================

const DOUBAO_ENDPOINT: &str =
    "https://www.doubao.com/alice/commerce/sale/subscription/quota/summary/";
const DOUBAO_LOGIN_ERROR: &str = "豆包登录已失效，请重新粘贴 Cookie";
const DOUBAO_PARSE_ERROR: &str = "豆包额度接口已变化，暂时无法读取";
const DOUBAO_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

pub(crate) fn validate_doubao_cookie(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .split_once(':')
        .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v)
        .unwrap_or(trimmed)
        .trim();
    if stripped.is_empty()
        || stripped.len() > 32_768
        || !stripped.is_ascii()
        || stripped.bytes().any(|b| b < 32 || b == 127)
    {
        return Err("请粘贴有效的豆包 Cookie 请求头".into());
    }
    let sessions: Vec<&str> = stripped
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .filter(|(name, _)| *name == "sessionid")
        .map(|(_, val)| val)
        .collect();
    if sessions.len() != 1
        || sessions[0].len() != 32
        || !sessions[0].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Cookie 中没有唯一有效的豆包 sessionid，请重新复制".into());
    }
    Ok(stripped.to_string())
}

fn doubao_int(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.trim().parse().ok())
}

fn doubao_amount(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.replace(',', "").trim().parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.0)
}

fn doubao_used_percent(limit: &Value) -> Option<f64> {
    if limit["usage_exhausted"].as_bool() == Some(true) {
        return Some(100.0);
    }
    if doubao_amount(&limit["total_amount"]) == Some(0.0) {
        return None;
    }
    doubao_amount(&limit["used_percent"])
        .or_else(|| {
            let used = doubao_amount(&limit["used_amount"])?;
            let total = doubao_amount(&limit["total_amount"])?;
            (total > 0.0).then_some(used / total * 100.0)
        })
        .filter(|u| u.is_finite())
}

fn doubao_window(limit: &Value) -> Option<AiQuotaWindow> {
    let window_secs = match doubao_int(&limit["window_type"])? {
        1 => Some(FIVE_HOURS_SECS),
        2 => Some(WEEKLY_SECS),
        3 => None,
        _ => return None,
    };
    let used = doubao_used_percent(limit)?;
    let reset_at_ts = window_secs
        .and_then(|_| doubao_int(&limit["end_time"]))
        .filter(|&ts| ts > 0)
        .map(|ts| if ts >= 100_000_000_000 { ts / 1000 } else { ts });
    let label = match window_secs {
        Some(FIVE_HOURS_SECS) => "5 小时",
        Some(WEEKLY_SECS) => "本周",
        _ => "其他额度",
    };
    Some(AiQuotaWindow {
        label: label.into(),
        window_secs,
        remaining_pct: (100.0 - used).clamp(0.0, 100.0) as f32,
        reset_at_ts,
        count_detail: None,
    })
}

pub(crate) fn parse_doubao_response(
    value: &Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    if let Some(code_node) = value.get("code") {
        let code = doubao_int(code_node).ok_or(DOUBAO_PARSE_ERROR)?;
        if code == 710_012_001 {
            return Err(DOUBAO_LOGIN_ERROR.into());
        }
        if code != 0 {
            return Err(format!("豆包额度服务返回错误（{code}）"));
        }
    }
    let data = value
        .get("data")
        .filter(|d| d.is_object())
        .ok_or(DOUBAO_LOGIN_ERROR)?;

    let mut primary_candidates = Vec::new();
    let mut extras = Vec::new();
    for section in ["window_limit_section", "incentive_quota_section"] {
        let groups = data
            .pointer(&format!("/{section}/window_limit_groups"))
            .and_then(Value::as_array);
        for group in groups.into_iter().flatten() {
            let feat_name = group["feature_group_name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            for limit in group["window_limits"].as_array().into_iter().flatten() {
                let Some(mut win) = doubao_window(limit) else {
                    continue;
                };
                if section == "incentive_quota_section" {
                    win.label = if win.window_secs.is_some() {
                        format!("活动 · {}", win.label)
                    } else {
                        "活动额度".into()
                    };
                }
                if let Some(name) = feat_name {
                    win.label = format!("{name} · {}", win.label);
                }
                if section == "incentive_quota_section" || doubao_int(&limit["window_type"]) == Some(3)
                {
                    extras.push(win);
                } else {
                    primary_candidates.push(win);
                }
            }
        }
    }

    // 同周期多个权益池时，优先将限制最紧的一项排在前面供同心双环展示。
    primary_candidates.sort_by(|a, b| {
        a.window_secs
            .cmp(&b.window_secs)
            .then_with(|| a.remaining_pct.total_cmp(&b.remaining_pct))
    });
    let mut windows: Vec<AiQuotaWindow> = Vec::new();
    for win in primary_candidates {
        if windows.iter().any(|existing| existing.window_secs == win.window_secs) {
            extras.push(win);
        } else {
            windows.push(win);
        }
    }
    if windows.is_empty() {
        if extras.is_empty() {
            return Err("豆包账号暂未提供可读取的订阅额度".into());
        }
        windows = std::mem::take(&mut extras);
    } else {
        windows.extend(extras);
    }

    let raw_plan = [
        "/current_subscription/display/short_name",
        "/current_subscription/display/product_name",
    ]
    .into_iter()
    .find_map(|ptr| {
        data.pointer(ptr)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
    .unwrap_or("");
    let plan = raw_plan
        .strip_prefix("豆包")
        .map(str::trim)
        .unwrap_or(raw_plan)
        .to_string();

    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

pub(crate) fn fetch_doubao(cookie_raw: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let cookie = validate_doubao_cookie(cookie_raw).map_err(|m| FetchError::msg(m, 0))?;
    let body = call_post_json(
        DOUBAO_ENDPOINT,
        &[
            ("Cookie", cookie.as_str()),
            ("Origin", "https://www.doubao.com"),
            ("Referer", "https://www.doubao.com/member/quota-management"),
            ("Accept", "application/json, text/plain, */*"),
            ("Content-Type", "application/json"),
            ("User-Agent", DOUBAO_USER_AGENT),
        ],
        r#"{"product_line":"membership"}"#,
    )
    .map_err(|e| {
        if matches!(e.status_code, Some(300..=399 | 401 | 403)) {
            FetchError::with_status(e.status_code.unwrap_or(401), DOUBAO_LOGIN_ERROR, 0)
        } else {
            e
        }
    })?;
    parse_doubao_response(&body, now_ts).map_err(|m| {
        let cd = if m == DOUBAO_LOGIN_ERROR { 0 } else { 60 };
        FetchError::msg(m, cd)
    })
}

// ============================================================================
// 4. WorkBuddy
// ============================================================================

const WORKBUDDY_SUMMARY_ENDPOINT: &str =
    "https://www.codebuddy.cn/billing/meter/get-user-resource-summary";

pub(crate) fn detect_workbuddy_local_path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    for ext_folder in ["WorkBuddyExtension", "CodeBuddyExtension"] {
        let path = local
            .join(ext_folder)
            .join("Data")
            .join("Public")
            .join("auth")
            .join("workbuddy-desktop-ai.info");
        if !path.with_extension("info.logged-out").exists() && path.is_file() {
            return Some(path);
        }
    }
    None
}

pub(crate) fn parse_workbuddy_response(
    value: &Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    if value["code"].as_i64() != Some(0) {
        return Err("WorkBuddy 积分接口暂未返回结果，请稍后重试".into());
    }
    let data = &value["data"];
    let rows = data["Packages"]
        .as_array()
        .ok_or_else(|| "积分接口缺少资源包数据".to_string())?;
    let mut remaining = 0.0_f64;
    for row in rows {
        let amount = parse_num_flexible(&row["CycleRemainCapacity"])
            .filter(|&n| n >= 0.0)
            .ok_or_else(|| "积分余额字段无效".to_string())?;
        remaining += amount;
    }
    if !remaining.is_finite() {
        return Err("积分余额超出范围".into());
    }

    let mut plan_credits = 0.0_f64;
    let mut bonus_credits = 0.0_f64;
    if let Some(groups) = data["CreditGroups"].as_array() {
        for group in groups {
            let Some(kind) = group["Kind"].as_str() else {
                continue;
            };
            let Some(amt) = parse_num_flexible(&group["CycleRemainCapacity"]).filter(|&n| n > 0.0)
            else {
                continue;
            };
            match kind {
                "plan_base" | "addon" => plan_credits += amt,
                "plan_bonus" | "benefit" => bonus_credits += amt,
                _ => {}
            }
        }
    }

    let plan = data["SubscriptionPackageName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("积分")
        .to_string();

    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: "✦".into(),
            remaining,
            granted: (bonus_credits > 0.0).then_some(bonus_credits),
            topped_up: (plan_credits > 0.0).then_some(plan_credits),
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

fn workbuddy_local_auth() -> Result<(String, String, String), FetchError> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return Err(FetchError::msg("未找到本机用户目录", 0));
    };
    let candidates = ["WorkBuddyExtension", "CodeBuddyExtension"].map(|ext_folder| {
        local
            .join(ext_folder)
            .join("Data")
            .join("Public")
            .join("auth")
            .join("workbuddy-desktop-ai.info")
    });
    let active_path = candidates
        .iter()
        .find(|p| p.is_file() && !p.with_extension("info.logged-out").exists());
    let Some(path) = active_path else {
        if candidates
            .iter()
            .any(|p| p.with_extension("info.logged-out").exists())
        {
            return Err(FetchError::msg("WorkBuddy 客户端已退出登录", 0));
        }
        return Err(FetchError::msg(
            "未检测到 WorkBuddy 本机登录，可先登录客户端或手动填写凭据",
            0,
        ));
    };
    let raw = std::fs::read(path)
        .map_err(|_| FetchError::msg("未检测到 WorkBuddy 本机登录，可先登录客户端或手动填写凭据", 0))?;
    let root: Value =
        serde_json::from_slice(&raw).map_err(|_| FetchError::msg("WorkBuddy 客户端凭据格式无效", 30))?;
    if root.pointer("/account/isCurrentOneIdEnterprise") == Some(&Value::Bool(true)) {
        return Err(FetchError::msg("请使用 WorkBuddy 个人账号", 0));
    }
    let uid = root
        .pointer("/account/uid")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("WorkBuddy 客户端尚未登录", 0))?;
    let token = root
        .pointer("/auth/accessToken")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            FetchError::msg("WorkBuddy 客户端令牌不可读，可在设置中粘贴 Bearer/Cookie", 0)
        })?;
    let domain = root
        .pointer("/auth/domain")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok((token.trim().to_string(), uid.trim().to_string(), domain.trim().to_string()))
}

pub(crate) fn fetch_workbuddy(
    secret_opt: Option<&str>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let body = if let Some(raw_secret) = secret_opt.map(str::trim).filter(|s| !s.is_empty()) {
        let is_cookie = raw_secret
            .split_once(':')
            .is_some_and(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            || (raw_secret.contains('=') && raw_secret.contains(';'));
        if is_cookie {
            let cookie = raw_secret
                .split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.trim())
                .unwrap_or(raw_secret);
            call_post_json(
                WORKBUDDY_SUMMARY_ENDPOINT,
                &[
                    ("Cookie", cookie),
                    ("X-Client-Platform", "web"),
                    ("Content-Type", "application/json"),
                ],
                "{}",
            )?
        } else {
            let token = raw_secret
                .strip_prefix("Bearer ")
                .or_else(|| raw_secret.strip_prefix("bearer "))
                .unwrap_or(raw_secret)
                .trim();
            let auth = format!("Bearer {token}");
            call_post_json(
                WORKBUDDY_SUMMARY_ENDPOINT,
                &[
                    ("Authorization", auth.as_str()),
                    ("X-Client-Platform", "web"),
                    ("Content-Type", "application/json"),
                ],
                "{}",
            )?
        }
    } else {
        let (token, uid, domain) = workbuddy_local_auth()?;
        let auth = format!("Bearer {token}");
        call_post_json(
            WORKBUDDY_SUMMARY_ENDPOINT,
            &[
                ("Authorization", auth.as_str()),
                ("X-User-Id", uid.as_str()),
                ("X-Domain", domain.as_str()),
                ("Content-Type", "application/json"),
            ],
            "{}",
        )?
    };
    parse_workbuddy_response(&body, now_ts).map_err(|m| FetchError::msg(m, 45))
}

// ============================================================================
// 5. Antigravity CLI
// ============================================================================

pub(crate) const ANTIGRAVITY_MISSING_MSG: &str = "未检测到 Antigravity CLI (agy)，请先安装 agy 并登录";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AntigravityUnavailableWindow {
    pub label: String,
    pub reset_at_ts: Option<i64>,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AntigravityUsage {
    pub windows: Vec<AiQuotaWindow>,
    pub unavailable: Vec<AntigravityUnavailableWindow>,
}

/// 区分独立 CLI 与 Electron 桌面客户端：避免 Windows 大小写不敏感路径把
/// `%LOCALAPPDATA%\Programs\antigravity\Antigravity.exe` 误判为命令行工具 `agy`。
fn is_electron_gui_bundle(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    dir.join("resources.pak").is_file() || dir.join("chrome_100_percent.pak").is_file()
}

pub(crate) fn detect_antigravity_cli() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    let exe_names = ["agy.exe", "antigravity.exe"];
    #[cfg(not(windows))]
    let exe_names = ["agy", "antigravity"];

    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local.join("agy").join("bin").join("agy.exe"));
        candidates.push(local.join("Microsoft").join("WinGet").join("Links").join("agy.exe"));
        candidates.push(local.join("Programs").join("antigravity").join("agy.exe"));
        candidates.push(local.join("Programs").join("agy").join("agy.exe"));
    }
    if let Some(home) = user_home_dir() {
        for name in exe_names {
            candidates.push(home.join(".local").join("bin").join(name));
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in exe_names {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file() && !is_electron_gui_bundle(p))
}

fn agy_report_data<'a>(report: &'a Value, name: &str) -> Option<&'a Value> {
    let command = report.get("command")?;
    if report["status"].as_str() != Some("SUCCESS")
        || report["num_turns"].as_u64() != Some(0)
        || report
            .pointer("/usage/total_tokens")
            .is_some_and(|v| v.as_u64() != Some(0))
        || command["name"].as_str() != Some(name)
    {
        return None;
    }
    command.get("data").filter(|d| d.is_object())
}

fn agy_display_text(value: &Value) -> Option<&str> {
    let text = value.as_str()?.trim();
    (!text.is_empty()
        && text.chars().count() <= 128
        && !text.chars().any(char::is_control))
    .then_some(text)
}

fn agy_known_bucket(id: &str) -> Option<(&'static str, i64)> {
    match id {
        "gemini-5h" => Some(("Gemini", FIVE_HOURS_SECS)),
        "gemini-weekly" => Some(("Gemini", WEEKLY_SECS)),
        "3p-5h" => Some(("Claude/GPT", FIVE_HOURS_SECS)),
        "3p-weekly" => Some(("Claude/GPT", WEEKLY_SECS)),
        "gemini-argon-5h" => Some(("Argon", FIVE_HOURS_SECS)),
        "gemini-argon-wtu-weekly" | "gemini-argon-weekly" => Some(("Argon", WEEKLY_SECS)),
        _ => None,
    }
}

pub(crate) fn parse_antigravity_usage(report: &Value) -> Result<AntigravityUsage, String> {
    let invalid = "Antigravity CLI 未返回有效的额度报告";
    let data = agy_report_data(report, "usage").ok_or(invalid)?;
    let groups = match data.get("groups") {
        None | Some(Value::Null) => &[][..],
        Some(g) => g.as_array().ok_or(invalid)?.as_slice(),
    };
    let mut windows = Vec::new();
    let mut unavailable = Vec::new();
    for group in groups {
        let Some(buckets) = group["buckets"].as_array() else {
            continue;
        };
        let group_name = agy_display_text(&group["name"]);
        for bucket in buckets {
            let Some(id) = agy_display_text(&bucket["id"]) else {
                continue;
            };
            let known = agy_known_bucket(id);
            let cadence = agy_display_text(&bucket["window"]);
            let window_secs = match cadence {
                Some("5h") => Some(FIVE_HOURS_SECS),
                Some("weekly") => Some(WEEKLY_SECS),
                Some(_) => None,
                None => known.map(|(_, s)| s),
            };
            let period_label = match window_secs {
                Some(FIVE_HOURS_SECS) => Some("5 小时"),
                Some(WEEKLY_SECS) => Some("本周"),
                _ => cadence,
            };
            let bucket_name = agy_display_text(&bucket["name"]);
            let label = if let Some((pool, _)) = known {
                format!("{pool} {}", period_label.or(bucket_name).unwrap_or("额度"))
            } else if let Some(g_name) = group_name {
                let detail = bucket_name.or(period_label).unwrap_or(id);
                if g_name == detail {
                    g_name.to_string()
                } else {
                    format!("{g_name} · {detail}")
                }
            } else {
                bucket_name.unwrap_or(id).to_string()
            };

            let reset_at_ts = parse_rfc3339_or_epoch(&bucket["reset_time"]).filter(|&ts| ts > 0);
            let disabled = bucket["disabled"].as_bool() == Some(true);
            let fraction = bucket["remaining_fraction"]
                .as_f64()
                .filter(|f| !disabled && f.is_finite() && (0.0..=1.0).contains(f));
            if let Some(frac) = fraction {
                let remaining_pct = if frac > 0.0 {
                    ((frac * 100.0) as f32).max(f32::MIN_POSITIVE)
                } else {
                    0.0
                };
                windows.push(AiQuotaWindow {
                    label,
                    window_secs,
                    remaining_pct,
                    reset_at_ts,
                    count_detail: None,
                });
            } else {
                unavailable.push(AntigravityUnavailableWindow {
                    label,
                    reset_at_ts,
                    disabled,
                });
            }
        }
    }
    windows.sort_by(|l, r| {
        l.remaining_pct.total_cmp(&r.remaining_pct).then_with(|| {
            l.window_secs
                .unwrap_or(i64::MAX)
                .cmp(&r.window_secs.unwrap_or(i64::MAX))
        })
    });
    Ok(AntigravityUsage {
        windows,
        unavailable,
    })
}

pub(crate) fn parse_antigravity_credits(report: &Value) -> Option<f64> {
    agy_report_data(report, "credits")?["remaining_credits"]
        .as_f64()
        .filter(|b| b.is_finite() && *b >= 0.0)
}

pub(crate) fn parse_antigravity_snapshot(
    usage_report: &Value,
    credits_report: Option<&Value>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    let usage = parse_antigravity_usage(usage_report)?;
    let credits = credits_report.and_then(parse_antigravity_credits);
    if usage.windows.is_empty() && credits.is_none() {
        return Err("Antigravity CLI 当前账号暂无可显示的额度窗口".into());
    }
    Ok(AiAccountSnapshot {
        plan: "CLI".into(),
        updated_at_ts: now_ts,
        windows: usage.windows,
        wallet: credits.map(|rem| AiWalletSummary {
            currency_symbol: "✦".into(),
            remaining: rem,
            granted: None,
            topped_up: None,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0008;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: i32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub(super) struct KillOnCloseJob(*mut c_void);

    impl KillOnCloseJob {
        pub(super) fn create_and_assign(child: &Child) -> Option<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let job = Self(handle);
            let mut info = JobObjectExtendedLimitInformation::default();
            // 内核级硬限制：
            // 1. JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE：超时或中途取消时立即终止进程；
            // 2. JOB_OBJECT_LIMIT_ACTIVE_PROCESS (ActiveProcessLimit = 1)：
            //    严禁 agy.exe 派生任何子进程（包括 rundll32.exe 弹浏览器 OAuth 登录页、
            //    cmd.exe / npx.cmd / node.exe / python MCP 进程等），彻底消除后台弹网页与提权窗。
            info.basic_limit_information.limit_flags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.basic_limit_information.active_process_limit = 1;
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if ok == 0 {
                return None;
            }
            let proc_handle = child.as_raw_handle() as *mut c_void;
            let assigned = unsafe { AssignProcessToJobObject(job.0, proc_handle) };
            if assigned == 0 {
                return None;
            }
            Some(job)
        }
    }

    impl Drop for KillOnCloseJob {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }
}

#[cfg(windows)]
const WIN_ERROR_ELEVATION_REQUIRED: i32 = 740;

fn configure_isolated_cli_command(cmd: &mut Command) {
    cmd.current_dir(std::env::temp_dir())
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        // 清空 PATH 并移除 ComSpec / PATHEXT：阻止 agy 内嵌语言服务在后台探测额度时
        // 拉起用户配置的 npx / cmd / python MCP 子进程（既消除额外开销，也避免命中
        // AppCompatFlags RUNASADMIN 弹出 Windows 740 权限提升对话框）。
        .env("PATH", "")
        .env_remove("ComSpec")
        .env_remove("PATHEXT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // 覆盖 AppCompatFlags\Layers 中的 RUNASADMIN 标记，禁止后台子进程触发 UAC 提权弹窗。
        cmd.env("__COMPAT_LAYER", "RunAsInvoker")
            .creation_flags(CREATE_NO_WINDOW);
    }
}

fn map_cli_spawn_error(err: &std::io::Error) -> FetchError {
    #[cfg(windows)]
    if err.raw_os_error() == Some(WIN_ERROR_ELEVATION_REQUIRED) {
        return FetchError::msg("Antigravity CLI 需要管理员权限，已跳过后台探测", 300);
    }
    #[cfg(not(windows))]
    let _ = err;
    FetchError::msg("无法启动 Antigravity CLI，请检查安装状态", 30)
}

const AGY_USAGE_TIMEOUT: Duration = Duration::from_secs(18);
const AGY_CREDITS_TIMEOUT: Duration = Duration::from_secs(10);
const OAUTH_SNIFF_TAIL_BYTES: usize = 2048;

fn is_interactive_oauth_prompt(bytes: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    [
        "accounts.google.com/o/oauth2",
        "please visit the url to log in",
        "open this url in your local browser",
        "authentication required",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn run_cli_with_timeout(
    exe: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), FetchError> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }

    let mut cmd = Command::new(exe);
    cmd.args(args);
    configure_isolated_cli_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|err| map_cli_spawn_error(&err))?;
    #[cfg(windows)]
    let mut job = win_job::KillOnCloseJob::create_and_assign(&child);

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let oauth_prompt_seen = Arc::new(AtomicBool::new(false));
    let oauth_out_flag = Arc::clone(&oauth_prompt_seen);
    let oauth_err_flag = Arc::clone(&oauth_prompt_seen);

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let max_len = (MAX_RESPONSE_BYTES + 1) as usize;
        if let Some(mut pipe) = stdout_pipe {
            let mut chunk = [0u8; 4096];
            while buf.len() < max_len {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let room = max_len.saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                        let tail = &buf[buf.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
                        if is_interactive_oauth_prompt(tail) {
                            oauth_out_flag.store(true, Ordering::Release);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let mut chunk = [0u8; 4096];
            while buf.len() < 64 * 1024 {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let room = (64usize * 1024).saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                        let tail = &buf[buf.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
                        if is_interactive_oauth_prompt(tail) {
                            oauth_err_flag.store(true, Ordering::Release);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            #[cfg(windows)]
            drop(job.take());
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(FetchError::msg("操作已取消", 0));
        }
        if oauth_prompt_seen.load(Ordering::Acquire) {
            #[cfg(windows)]
            drop(job.take());
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(FetchError::msg(
                "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
                300,
            ));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(windows)]
                    drop(job.take());
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(FetchError::msg("Antigravity 额度查询超时", 60));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => {
                #[cfg(windows)]
                drop(job.take());
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(FetchError::msg("读取 Antigravity CLI 状态失败", 30));
            }
        }
    };

    #[cfg(windows)]
    drop(job.take());
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }
    if oauth_prompt_seen.load(Ordering::Acquire) {
        return Err(FetchError::msg(
            "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
            300,
        ));
    }
    if stdout.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(FetchError::msg("Antigravity CLI 输出超限", 60));
    }
    Ok((status.code(), stdout, stderr))
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)
}

fn classify_antigravity_cli_failure(stderr: &[u8], stdout: &[u8], json: &Value) -> FetchError {
    let diag = format!(
        "{}\n{}\n{}\n{}",
        String::from_utf8_lossy(stderr),
        json["error"].as_str().unwrap_or_default(),
        json["response"].as_str().unwrap_or_default(),
        if json.is_null() {
            String::from_utf8_lossy(stdout)
        } else {
            "".into()
        }
    )
    .to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| diag.contains(w));
    if has(&[
        "authentication required",
        "not logged in",
        "not signed in",
        "login required",
        "unauthenticated",
        "please sign in",
    ]) {
        FetchError::msg("请在 Antigravity CLI 中登录账号", 120)
    } else if has(&["too many requests", "resource_exhausted", "429"]) {
        FetchError::with_status(429, "Antigravity 额度查询暂时受限", 180)
    } else if has(&["ai studio"]) && has(&["api key", "gemini_api_key"]) {
        FetchError::msg("当前 Antigravity CLI 为 API Key 模式，无订阅额度", 60)
    } else {
        FetchError::msg("暂未读到 Antigravity 额度，请确认 CLI 已登录", 60)
    }
}

pub(crate) fn fetch_antigravity(
    now_ts: i64,
    cancel: Option<&AtomicBool>,
) -> Result<AiAccountSnapshot, FetchError> {
    let Some(exe) = detect_antigravity_cli() else {
        return Err(FetchError::msg(ANTIGRAVITY_MISSING_MSG, 0));
    };
    fetch_antigravity_with_runner(now_ts, cancel, |args, timeout, cancel_tok| {
        run_cli_with_timeout(&exe, args, timeout, cancel_tok)
    })
}

fn fetch_antigravity_with_runner(
    now_ts: i64,
    cancel: Option<&AtomicBool>,
    mut runner: impl FnMut(
        &[&str],
        Duration,
        Option<&AtomicBool>,
    ) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), FetchError>,
) -> Result<AiAccountSnapshot, FetchError> {
    // `/usage` 若触发交互式 OAuth 提示、超时或被用户取消，`?` 立即返回，绝不再串联执行 `/credits`！
    let (code, stdout, stderr) = runner(
        &[
            "--disable-slash-commands=false",
            "-p",
            "/usage",
            "--output-format",
            "json",
        ],
        AGY_USAGE_TIMEOUT,
        cancel,
    )?;
    let out_tail = &stdout[stdout.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
    let err_tail = &stderr[stderr.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
    if is_interactive_oauth_prompt(out_tail) || is_interactive_oauth_prompt(err_tail) {
        return Err(FetchError::msg(
            "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
            300,
        ));
    }
    let usage_json = serde_json::from_slice::<Value>(strip_utf8_bom(&stdout)).unwrap_or(Value::Null);
    if code != Some(0) || agy_report_data(&usage_json, "usage").is_none() {
        return Err(classify_antigravity_cli_failure(&stderr, &stdout, &usage_json));
    }

    let credits_res = runner(
        &[
            "--disable-slash-commands=false",
            "-p",
            "/credits",
            "--output-format",
            "json",
        ],
        AGY_CREDITS_TIMEOUT,
        cancel,
    );
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }
    let credits_json = credits_res.ok().and_then(|(c_code, c_out, _)| {
        (c_code == Some(0))
            .then(|| serde_json::from_slice::<Value>(strip_utf8_bom(&c_out)).ok())
            .flatten()
    });

    parse_antigravity_snapshot(&usage_json, credits_json.as_ref(), now_ts)
        .map_err(|m| FetchError::msg(m, 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_grok_parser_handles_usage_reset_unified_and_rejects_invalid() {
        let now = 1_750_000_000;
        let mut payload = json!({
            "usagePercent": 19.150778,
            "hasNonZeroIncludedLimit": true,
            "currentPeriodStart": "2030-01-01T10:00:00Z",
            "nextResetTimestampUtc": "2030-01-08T10:00:00Z",
            "grokPlanLabel": "Super"
        });
        let snap = parse_cursor_grok_response(&payload, now).unwrap();
        assert_eq!(snap.plan, "Super");
        assert_eq!(snap.windows.len(), 1);
        assert_eq!(snap.windows[0].label, "本周");
        assert!((snap.windows[0].remaining_pct - 80.84922).abs() < 0.001);
        assert_eq!(snap.windows[0].window_secs, Some(WEEKLY_SECS));
        assert!(snap.windows[0].reset_at_ts.is_some());

        payload["usagePercent"] = json!(0);
        assert_eq!(
            parse_cursor_grok_response(&payload, now).unwrap().windows[0].remaining_pct,
            100.0
        );
        payload["usagePercent"] = json!("100");
        payload["isUnified"] = json!(true);
        let unified = parse_cursor_grok_response(&payload, now).unwrap();
        assert_eq!(unified.windows[0].remaining_pct, 0.0);
        assert_eq!(unified.windows[0].label, "共享周额度");

        for bad in [
            Value::Null,
            json!({}),
            json!({"usagePercent": null}),
            json!({"usagePercent": -1}),
            json!({"usagePercent": 101}),
            json!({"usagePercent": 0, "hasNonZeroIncludedLimit": false}),
            json!({"usagePercent": 0, "usesPooledEnterpriseAllowance": true}),
        ] {
            assert!(parse_cursor_grok_response(&bad, now).is_err());
        }

        // 校验 checksum 编码规则与客户端一致
        assert_eq!(
            cursor_checksum("synthetic-machine", 1_790_000_000_000),
            "9cbI1oq_synthetic-machine"
        );
    }

    #[test]
    fn gemini_web_parser_strips_xssi_prefix_and_rejects_signed_out() {
        let now = 1_750_000_000;
        let payload = json!([{
            "data": {
                "viewer": {
                    "rpcs": {
                        "getUsageInfo": {
                            "subscriptionTier": "TIER1",
                            "pools": [
                                {
                                    "poolType": "GXU_FIVE_HOURLY",
                                    "percentageUsed": 0.24,
                                    "gxu": { "windowRefreshesAt": "2030-01-01T08:24:11Z" }
                                },
                                {
                                    "poolType": "GXU_WEEKLY",
                                    "percentageUsed": 0.01786011,
                                    "gxu": { "windowRefreshesAt": "2030-01-04T03:24:11Z" }
                                }
                            ]
                        }
                    }
                }
            }
        }]);
        let prefixed = format!(")]}}'\n{payload}");
        let snap = decode_gemini_web_response(&prefixed, now).unwrap();
        assert_eq!(snap.plan, "AI Pro");
        assert_eq!(snap.windows.len(), 2);
        assert_eq!(snap.windows[0].label, "5 小时");
        assert_eq!(snap.windows[0].window_secs, Some(FIVE_HOURS_SECS));
        assert!((snap.windows[0].remaining_pct - 76.0).abs() < 0.01);
        assert_eq!(snap.windows[0].reset_at_ts, Some(1_893_486_251));
        assert_eq!(snap.windows[1].label, "本周");
        assert_eq!(snap.windows[1].window_secs, Some(WEEKLY_SECS));
        assert!((snap.windows[1].remaining_pct - 98.21399).abs() < 0.001);

        // 未登录 / HTML 登录页 / 空 pools 必须拒绝
        for bad in [
            r#"[{"data":{"viewer":null}}]"#,
            r#"[{"data":{}}]"#,
            "{}",
            "[]",
            "<html>Sign in</html>",
            r#"[{"data":{"viewer":{"rpcs":{"getUsageInfo":{"pools":[]}}}}}]"#,
        ] {
            assert!(decode_gemini_web_response(bad, now).is_err());
        }

        // Cookie 与重定向校验
        assert_eq!(
            validate_gemini_cookie("Cookie: SID=abc; __Secure-1PSID=def").unwrap(),
            "SID=abc; __Secure-1PSID=def"
        );
        assert!(validate_gemini_cookie("foo=bar").is_err());
        assert!(validate_gemini_cookie("SID=abc\r\nX-Evil: 1").is_err());
        let start_url = build_gemini_request_url(Some("user@example.com"));
        assert!(gemini_redirect_target(&start_url, "?authuser=0").is_some());
        assert!(gemini_redirect_target(&start_url, "https://accounts.google.com/signin").is_none());
        assert!(
            gemini_redirect_target(&start_url, "https://gemini.google.com.evil.test/").is_none()
        );
    }

    #[test]
    fn doubao_parser_handles_5h_weekly_exhausted_and_incentive() {
        let now = 1_750_000_000;
        let payload = json!({
            "code": 0,
            "data": {
                "current_subscription": {
                    "display": {
                        "short_name": "豆包 Pro 会员"
                    }
                },
                "window_limit_section": {
                    "window_limit_groups": [{
                        "window_limits": [
                            {
                                "window_type": 1,
                                "used_percent": 35,
                                "end_time": 1_893_486_251_000_i64
                            },
                            {
                                "window_type": 2,
                                "used_amount": "1,200",
                                "total_amount": "2,000",
                                "end_time": 1_893_900_000_i64
                            }
                        ]
                    }]
                },
                "incentive_quota_section": {
                    "window_limit_groups": [{
                        "window_limits": [{
                            "window_type": 3,
                            "usage_exhausted": true
                        }]
                    }]
                }
            }
        });
        let snap = parse_doubao_response(&payload, now).unwrap();
        assert_eq!(snap.plan, "Pro 会员");
        assert_eq!(snap.windows.len(), 3);
        assert_eq!(snap.windows[0].label, "5 小时");
        assert_eq!(snap.windows[0].remaining_pct, 65.0);
        assert_eq!(snap.windows[0].reset_at_ts, Some(1_893_486_251));
        assert_eq!(snap.windows[1].label, "本周");
        assert_eq!(snap.windows[1].remaining_pct, 40.0);
        assert_eq!(snap.windows[2].label, "活动额度");
        assert_eq!(snap.windows[2].remaining_pct, 0.0);

        // 登录失效错误码与 Cookie 校验
        assert!(parse_doubao_response(&json!({"code": 710012001}), now).is_err());
        let valid_sid = format!("Cookie: sessionid={}; uid_tt=123", "a".repeat(32));
        assert!(validate_doubao_cookie(&valid_sid).is_ok());
        assert!(validate_doubao_cookie("sessionid=too-short").is_err());
    }

    #[test]
    fn workbuddy_parser_sums_packages_and_credit_groups() {
        let now = 1_750_000_000;
        let payload = json!({
            "code": 0,
            "data": {
                "SubscriptionPackageName": "Pro 套餐",
                "Packages": [
                    { "PackageCode": "base", "CycleRemainCapacity": "1200" },
                    { "PackageCode": "gift", "CycleRemainCapacity": 80 }
                ],
                "CreditGroups": [
                    { "Kind": "plan_base", "CycleRemainCapacity": 1000 },
                    { "Kind": "addon", "CycleRemainCapacity": 200 },
                    { "Kind": "plan_bonus", "CycleRemainCapacity": 50 },
                    { "Kind": "benefit", "CycleRemainCapacity": 30 }
                ]
            }
        });
        let snap = parse_workbuddy_response(&payload, now).unwrap();
        assert_eq!(snap.plan, "Pro 套餐");
        let wal = snap.wallet.unwrap();
        assert_eq!(wal.remaining, 1280.0);
        assert_eq!(wal.topped_up, Some(1200.0));
        assert_eq!(wal.granted, Some(80.0));

        for bad in [
            json!({"code": 0}),
            json!({"code": 401}),
            json!({"code": 0, "data": {"Packages": [{}]}}),
            json!({"code": 0, "data": {"Packages": [{"CycleRemainCapacity": -1}]}}),
        ] {
            assert!(parse_workbuddy_response(&bad, now).is_err());
        }
        let empty = parse_workbuddy_response(&json!({"code": 0, "data": {"Packages": []}}), now)
            .unwrap();
        assert_eq!(empty.wallet.unwrap().remaining, 0.0);
    }

    #[test]
    fn antigravity_parser_handles_windows_unavailable_and_credits() {
        let now = 1_750_000_000;
        let usage_report = json!({
            "status": "SUCCESS",
            "num_turns": 0,
            "usage": { "total_tokens": 0 },
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "window": "weekly",
                                    "remaining_fraction": 0.875,
                                    "reset_time": "2026-11-26T22:16:37Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "window": "5h",
                                    "remaining_fraction": 0.25
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {
                                    "id": "3p-weekly",
                                    "window": "weekly",
                                    "remaining_fraction": 0.0
                                },
                                {
                                    "id": "disabled-pool",
                                    "disabled": true,
                                    "remaining_fraction": 0.0
                                }
                            ]
                        }
                    ]
                }
            }
        });
        let credits_report = json!({
            "status": "SUCCESS",
            "num_turns": 0,
            "usage": { "total_tokens": 0 },
            "command": {
                "name": "credits",
                "data": { "remaining_credits": 420.5 }
            }
        });

        let parsed = parse_antigravity_usage(&usage_report).unwrap();
        assert_eq!(parsed.windows.len(), 3);
        assert_eq!(parsed.unavailable.len(), 1);
        assert_eq!(parsed.windows[0].label, "Claude/GPT 本周");
        assert_eq!(parsed.windows[0].remaining_pct, 0.0);
        assert_eq!(parsed.windows[1].label, "Gemini 5 小时");
        assert_eq!(parsed.windows[1].remaining_pct, 25.0);
        assert_eq!(parsed.windows[2].label, "Gemini 本周");
        assert_eq!(parsed.windows[2].remaining_pct, 87.5);
        assert_eq!(parsed.windows[2].reset_at_ts, Some(1_795_731_397));

        let snap = parse_antigravity_snapshot(&usage_report, Some(&credits_report), now).unwrap();
        assert_eq!(snap.windows.len(), 3);
        assert_eq!(snap.wallet.unwrap().remaining, 420.5);

        // 拒绝伪造或非零 turn 的模型输出
        assert_eq!(
            parse_antigravity_credits(&json!({
                "status": "SUCCESS",
                "num_turns": 0,
                "command": { "name": "credits", "data": { "remaining_credits": -5 } }
            })),
            None
        );
        assert!(parse_antigravity_usage(&json!({
            "status": "SUCCESS",
            "num_turns": 1,
            "command": { "name": "usage", "data": { "groups": [] } }
        }))
        .is_err());

        // Epoch 0 占位重置时间（1970-01-01T00:00:00Z）应规范化为 None，不得展示错误 1970 时间
        let epoch_zero_report = json!({
            "status": "SUCCESS",
            "num_turns": 0,
            "usage": { "total_tokens": 0 },
            "command": {
                "name": "usage",
                "data": {
                    "groups": [{
                        "name": "Claude and GPT models",
                        "buckets": [{
                            "id": "3p-5h",
                            "window": "5h",
                            "remaining_fraction": 1.0,
                            "reset_time": "1970-01-01T00:00:00Z"
                        }]
                    }]
                }
            }
        });
        let parsed_zero = parse_antigravity_usage(&epoch_zero_report).unwrap();
        assert_eq!(parsed_zero.windows.len(), 1);
        assert_eq!(parsed_zero.windows[0].remaining_pct, 100.0);
        assert_eq!(parsed_zero.windows[0].reset_at_ts, None);
    }

    #[test]
    fn electron_gui_bundle_is_excluded_from_antigravity_cli_detection() {
        let base = std::env::temp_dir().join(format!(
            "pawkit-agy-cli-guard-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let gui_dir = base.join("gui");
        let cli_dir = base.join("cli");
        std::fs::create_dir_all(&gui_dir).unwrap();
        std::fs::create_dir_all(&cli_dir).unwrap();

        let gui_exe = gui_dir.join("Antigravity.exe");
        std::fs::write(&gui_exe, b"").unwrap();
        std::fs::write(gui_dir.join("resources.pak"), b"").unwrap();
        assert!(
            is_electron_gui_bundle(&gui_exe),
            "同目录含 resources.pak 的 Electron 桌面应用不得被误判为 agy CLI"
        );

        let cli_exe = cli_dir.join("agy.exe");
        std::fs::write(&cli_exe, b"").unwrap();
        assert!(
            !is_electron_gui_bundle(&cli_exe),
            "独立 agy.exe 命令行工具应被正常识别"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn antigravity_cli_isolation_env_and_elevation_error_handling() {
        let mut cmd = Command::new("agy");
        configure_isolated_cli_command(&mut cmd);
        let envs: std::collections::HashMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().to_ascii_uppercase(),
                    v.map(|val| val.to_string_lossy().into_owned()),
                )
            })
            .collect();

        assert_eq!(
            envs.get("AGY_CLI_DISABLE_AUTO_UPDATE")
                .and_then(|v| v.as_deref()),
            Some("true")
        );
        assert_eq!(envs.get("PATH").and_then(|v| v.as_deref()), Some(""));
        assert_eq!(envs.get("COMSPEC"), Some(&None));
        assert_eq!(envs.get("PATHEXT"), Some(&None));
        #[cfg(windows)]
        assert_eq!(
            envs.get("__COMPAT_LAYER").and_then(|v| v.as_deref()),
            Some("RunAsInvoker")
        );

        #[cfg(windows)]
        {
            let err740 = std::io::Error::from_raw_os_error(WIN_ERROR_ELEVATION_REQUIRED);
            let mapped = map_cli_spawn_error(&err740);
            assert_eq!(
                mapped.message,
                "Antigravity CLI 需要管理员权限，已跳过后台探测"
            );
            assert_eq!(mapped.cooldown_secs, 300);
        }

        let generic = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
        let mapped_generic = map_cli_spawn_error(&generic);
        assert_eq!(
            mapped_generic.message,
            "无法启动 Antigravity CLI，请检查安装状态"
        );
        assert_eq!(mapped_generic.cooldown_secs, 30);

        assert!(is_interactive_oauth_prompt(
            b"Authentication required. Please visit the URL to log in:\n  https://accounts.google.com/o/oauth2/auth?client_id=123"
        ));
        assert!(is_interactive_oauth_prompt(
            b"Open this URL in your local browser to sign in: https://example.com"
        ));
        assert!(!is_interactive_oauth_prompt(
            b"{\"status\":\"SUCCESS\",\"usage\":{}}"
        ));
    }

    #[cfg(windows)]
    #[test]
    fn win_job_blocks_grandchild_process_spawn_at_kernel_level() {
        // 使用 powershell 在 ActiveProcessLimit=1 的 Job 内尝试派生子进程，验证内核必然拦截。
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "try { Start-Process -FilePath 'where.exe' -ArgumentList 'where.exe' -Wait -NoNewWindow -ErrorAction Stop; exit 0 } catch { exit 42 }",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);

        let mut child = cmd.spawn().expect("spawn powershell test harness");
        let job = win_job::KillOnCloseJob::create_and_assign(&child)
            .expect("Windows 10/11 should create and assign ActiveProcessLimit=1 Job Object");
        let status = child.wait().expect("wait test child");
        drop(job);
        assert_eq!(
            status.code(),
            Some(42),
            "ActiveProcessLimit=1 必须在内核层拦截一切孙进程（如 rundll32 / 浏览器）启动"
        );
    }

    #[cfg(windows)]
    #[test]
    fn oauth_sniffer_kills_stdout_and_stderr_prompts_fast_and_skips_credits_and_honors_cancel() {
        assert_eq!(AGY_USAGE_TIMEOUT, Duration::from_secs(18));
        assert_eq!(AGY_CREDITS_TIMEOUT, Duration::from_secs(10));

        // 1. OAuth prompt printed on STDOUT after > 4 KiB padding kills hanging child immediately without waiting 18s
        let pad = "X".repeat(5000);
        let t0 = Instant::now();
        let err_stdout = run_cli_with_timeout(
            Path::new("powershell.exe"),
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "[Console]::Out.WriteLine('{pad}'); [Console]::Out.WriteLine('Please visit the URL to log in: https://accounts.google.com/o/oauth2/auth'); [Console]::Out.Flush(); Start-Sleep -Seconds 25"
                ),
            ],
            Duration::from_secs(18),
            None,
        )
        .expect_err("stdout OAuth prompt must abort CLI immediately");
        assert!(
            t0.elapsed() < Duration::from_secs(8),
            "stdout OAuth sniffer must abort quickly, took {:?}",
            t0.elapsed()
        );
        assert!(err_stdout.message.contains("登录状态暂不可用"));

        // 2. OAuth prompt printed on STDERR kills hanging child immediately
        let t1 = Instant::now();
        let err_stderr = run_cli_with_timeout(
            Path::new("powershell.exe"),
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Console]::Error.WriteLine('Authentication required: open this url in your local browser'); [Console]::Error.Flush(); Start-Sleep -Seconds 25",
            ],
            Duration::from_secs(18),
            None,
        )
        .expect_err("stderr OAuth prompt must abort CLI immediately");
        assert!(t1.elapsed() < Duration::from_secs(8));
        assert!(err_stderr.message.contains("登录状态暂不可用"));

        // 3. Cancel token kills sleeping CLI child promptly (~40ms poll)
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            cancel_bg.store(true, Ordering::Release);
        });
        let t2 = Instant::now();
        let cancelled = run_cli_with_timeout(
            Path::new("powershell.exe"),
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 25",
            ],
            Duration::from_secs(18),
            Some(cancel.as_ref()),
        )
        .expect_err("cancel flag must terminate child process");
        assert!(
            t2.elapsed() < Duration::from_secs(5),
            "cancel should stop child promptly, took {:?}",
            t2.elapsed()
        );
        assert_eq!(cancelled.cooldown_secs, 0);

        // 4. `fetch_antigravity_with_runner`: when `/usage` fails with OAuth prompt OR timeout, `/credits` is NEVER executed;
        //    and when `/usage` succeeds, `/usage` uses 18s timeout and `/credits` uses 10s timeout.
        let mut oauth_calls = Vec::new();
        let oauth_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
            oauth_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
            Err(FetchError::msg(
                "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
                300,
            ))
        });
        assert!(oauth_res.is_err());
        assert_eq!(oauth_calls.len(), 1, "OAuth failure on /usage must NEVER invoke /credits");
        assert_eq!(oauth_calls[0].1, Duration::from_secs(18));

        let mut timeout_calls = Vec::new();
        let timeout_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
            timeout_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
            Err(FetchError::msg("Antigravity 额度查询超时", 60))
        });
        assert!(timeout_res.is_err());
        assert_eq!(timeout_calls.len(), 1, "Timeout on /usage must NEVER invoke /credits");

        let mut ok_calls = Vec::new();
        let ok_res = fetch_antigravity_with_runner(1_800_000_000, None, |args, timeout, _| {
            ok_calls.push((args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(), timeout));
            if args.contains(&"/usage") {
                Ok((
                    Some(0),
                    serde_json::to_vec(&json!({
                        "status": "SUCCESS",
                        "num_turns": 0,
                        "usage": { "total_tokens": 0 },
                        "command": {
                            "name": "usage",
                            "data": {
                                "groups": [{
                                    "name": "Gemini",
                                    "buckets": [{"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.5}]
                                }]
                            }
                        }
                    }))
                    .unwrap(),
                    Vec::new(),
                ))
            } else {
                Ok((
                    Some(0),
                    serde_json::to_vec(&json!({
                        "status": "SUCCESS",
                        "num_turns": 0,
                        "usage": { "total_tokens": 0 },
                        "command": { "name": "credits", "data": { "remaining_credits": 100.0 } }
                    }))
                    .unwrap(),
                    Vec::new(),
                ))
            }
        })
        .expect("healthy /usage + /credits should parse");
        assert_eq!(ok_calls.len(), 2);
        assert_eq!(ok_calls[0].1, Duration::from_secs(18));
        assert_eq!(ok_calls[1].1, Duration::from_secs(10));
        assert_eq!(ok_res.wallet.unwrap().remaining, 100.0);
    }
}
