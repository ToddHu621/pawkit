//! Cookie 与扩展 Web 渠道只读查询实现：
//! - `CursorGrok`（Cursor / Grok Bot 周额度）
//! - `GeminiWeb`（Gemini 网页版订阅额度）
//! - `Doubao`（豆包网页会员额度）
//! - `WorkBuddy`（WorkBuddy 积分汇总）

use super::{FIVE_HOURS_SECS, MAX_RESPONSE_BYTES, WEEKLY_SECS};
use crate::http::{
    build_quota_http_agents, call_post_json, map_ureq_error, parse_num_flexible,
    parse_rfc3339_or_epoch, FetchError,
};
use crate::model::{AiAccountSnapshot, AiQuotaWindow, AiWalletSummary};
use base64::Engine;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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
