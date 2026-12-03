//! AI 额度监控 HTTP 客户端链（禁用重定向 + 系统代理回退）、错误映射与通用数值/时间/JWT 解析。

use base64::Engine;
use pawkit_core::net::system_proxy_url;
use std::io::Read;
use std::time::Duration;

const MAX_HTTP_BODY_BYTES: u64 = 512 * 1024;

/// 解析 URL 中的主机名与是否回环地址，防止 `http://localhost.evil.com` 欺骗。
pub(crate) fn extract_url_host(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http", r)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        &authority[..=end]
    } else {
        authority.split(':').next()?
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme.to_string(), host.to_ascii_lowercase()))
}

pub(crate) fn is_exact_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// 按目标域名智能构造 HTTP 客户端链（禁用重定向，自动支持系统代理与直连回退，回环地址强制直连）。
pub(crate) fn build_quota_http_agents(url: &str) -> Vec<ureq::Agent> {
    let connect_timeout = Duration::from_secs(5);
    let read_timeout = Duration::from_secs(10);
    let total_timeout = Duration::from_secs(20);
    let make_direct = || {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(connect_timeout)
            .timeout_read(read_timeout)
            .timeout_write(Duration::from_secs(5))
            .timeout(total_timeout)
            .build()
    };

    let Some((_, host)) = extract_url_host(url) else {
        return vec![make_direct()];
    };
    if is_exact_loopback_host(&host) {
        return vec![make_direct()];
    }

    let domestic_direct_first = host.ends_with("deepseek.com")
        || host.ends_with("bigmodel.cn")
        || host.ends_with("minimax.cn")
        || host.ends_with("moonshot.cn")
        || host.ends_with("kimi.com")
        || host.ends_with("doubao.com")
        || host.ends_with("codebuddy.cn")
        || host.ends_with("workbuddy.cn")
        || host.ends_with(".cn");

    let proxy_agent = system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(connect_timeout)
                .timeout_read(read_timeout)
                .timeout_write(Duration::from_secs(5))
                .timeout(total_timeout)
                .proxy(proxy)
                .build()
        });

    match (domestic_direct_first, proxy_agent) {
        (true, Some(p)) => vec![make_direct(), p],
        (false, Some(p)) => vec![p, make_direct()],
        (_, None) => vec![make_direct()],
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FetchError {
    pub(crate) message: String,
    pub(crate) cooldown_secs: u64,
    pub(crate) status_code: Option<u16>,
}

impl FetchError {
    pub(crate) fn msg(s: impl Into<String>, cooldown_secs: u64) -> Self {
        Self {
            message: s.into(),
            cooldown_secs,
            status_code: None,
        }
    }

    pub(crate) fn with_status(code: u16, s: impl Into<String>, cooldown_secs: u64) -> Self {
        Self {
            message: s.into(),
            cooldown_secs,
            status_code: Some(code),
        }
    }

    pub(crate) fn is_auth_or_rate_stop(&self) -> bool {
        matches!(self.status_code, Some(401 | 402 | 403 | 429))
    }
}

pub(crate) fn call_get_json(url: &str, headers: &[(&str, &str)]) -> Result<serde_json::Value, FetchError> {
    let agents = build_quota_http_agents(url);
    let mut last_err = FetchError::msg("网络连接失败或超时", 30);
    for agent in agents {
        let mut req = agent
            .get(url)
            .set("Accept", "application/json")
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")));
        for &(k, v) in headers {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(resp) => return read_capped_json(resp),
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::msg("网络连接失败或超时", 30);
                continue;
            }
            Err(other) => return Err(map_ureq_error(other)),
        }
    }
    Err(last_err)
}

pub(crate) fn call_post_json(
    url: &str,
    headers: &[(&str, &str)],
    payload: &str,
) -> Result<serde_json::Value, FetchError> {
    let agents = build_quota_http_agents(url);
    let mut last_err = FetchError::msg("网络连接失败或超时", 30);
    for agent in agents {
        let mut req = agent
            .post(url)
            .set("Accept", "application/json")
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")));
        for &(k, v) in headers {
            req = req.set(k, v);
        }
        match req.send_string(payload) {
            Ok(resp) => return read_capped_json(resp),
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::msg("网络连接失败或超时", 30);
                continue;
            }
            Err(other) => return Err(map_ureq_error(other)),
        }
    }
    Err(last_err)
}

fn read_capped_json(resp: ureq::Response) -> Result<serde_json::Value, FetchError> {
    let status = resp.status();
    if (300..400).contains(&status) {
        return Err(FetchError::with_status(
            status,
            "接口发生重定向，为保护密钥已拦截，请检查站点地址",
            60,
        ));
    }
    if !(200..300).contains(&status) {
        return Err(FetchError::with_status(
            status,
            format!("接口返回异常状态 ({status})"),
            45,
        ));
    }
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_HTTP_BODY_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|_| FetchError::msg("读取响应超时或中断", 30))?;
    if buf.len() as u64 > MAX_HTTP_BODY_BYTES {
        return Err(FetchError::msg("响应数据体积超限，已安全中止", 60));
    }
    serde_json::from_slice(&buf).map_err(|_| FetchError::msg("响应数据非有效 JSON，请核对地址", 45))
}

pub(crate) fn map_ureq_error(err: ureq::Error) -> FetchError {
    match err {
        ureq::Error::Status(401, _) => {
            FetchError::with_status(401, "凭据无效或已过期，请更新密钥", 0)
        }
        ureq::Error::Status(402, _) => {
            FetchError::with_status(402, "账户余额不足或订阅已暂停 (402)", 60)
        }
        ureq::Error::Status(403, _) => {
            FetchError::with_status(403, "访问被拒绝或当前账号无此套餐", 45)
        }
        ureq::Error::Status(404, _) => {
            FetchError::with_status(404, "用量查询接口不存在，请核对地址", 60)
        }
        ureq::Error::Status(429, resp) => {
            let retry = resp
                .header("Retry-After")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(180)
                .clamp(30, 3600);
            // 检查是否为智谱 GLM 1309 套餐到期
            let mut body_buf = Vec::new();
            let _ = resp.into_reader().take(4096).read_to_end(&mut body_buf);
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body_buf) {
                if v.pointer("/error/code").and_then(|c| c.as_str()) == Some("1309") {
                    return FetchError::with_status(429, "当前 Coding 套餐已到期", 300);
                }
            }
            FetchError::with_status(429, "请求过于频繁 (429)，已自动退避", retry)
        }
        ureq::Error::Status(code, _) if code >= 500 => {
            FetchError::with_status(code, format!("服务端暂时繁忙 ({code})"), 60)
        }
        ureq::Error::Status(code, _) => {
            FetchError::with_status(code, format!("接口返回异常状态 ({code})"), 45)
        }
        ureq::Error::Transport(_) => FetchError::msg("网络连接失败或超时", 30),
    }
}

pub(crate) fn parse_num_flexible(val: &serde_json::Value) -> Option<f64> {
    val.as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|v| v.is_finite())
}

pub(crate) fn parse_rfc3339_or_epoch(val: &serde_json::Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(f) = val.as_f64().filter(|f| f.is_finite()) {
        let n = f as i64;
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i64>() {
            return if n > 10_000_000_000 {
                Some(n / 1000)
            } else if n > 0 {
                Some(n)
            } else {
                None
            };
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp());
        }
    }
    None
}

pub(crate) fn window_label_from_secs(secs: i64, fallback: &str) -> String {
    if secs <= 0 {
        return fallback.to_string();
    }
    if secs % 86_400 == 0 {
        let days = secs / 86_400;
        if days == 1 {
            "今日".into()
        } else if days >= 28 && days <= 31 {
            "月度".into()
        } else {
            format!("{days}天")
        }
    } else if secs % 3600 == 0 {
        format!("{}小时", secs / 3600)
    } else {
        fallback.to_string()
    }
}

pub(crate) fn extract_jwt_account_id(token: &str) -> Option<String> {
    let payload_b64 = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(payload_b64))
        .ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    json.pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}
