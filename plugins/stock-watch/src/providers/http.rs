//! Shared HTTPS transport, friendly Chinese error mapping, and numeric/bar parsing helpers.

use crate::model::{DailyBar, QuoteStatus, TradingSession};
use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(8);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

pub(super) const ERR_NETWORK_OFFLINE: &str = "网络未连接，暂无法加载行情";
pub(super) const ERR_TIMEOUT: &str = "行情接口响应超时，请稍后重试";
pub(super) const ERR_SERVICE_UNAVAILABLE: &str = "行情服务暂不可用，请稍后重试";
pub(super) const ERR_NO_DATA: &str = "暂无可用行情数据";
pub(super) const ERR_UNSUPPORTED_PERIOD: &str = "暂不支持该周期 K 线";
pub(super) const ERR_UNSUPPORTED_INTRADAY: &str = "暂不支持分时数据";

fn build_https_agents() -> Vec<ureq::Agent> {
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(true)
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(READ_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .build();

    if let Some(proxy) = pawkit_core::net::build_proxy_https_agent(CONNECT_TIMEOUT, READ_TIMEOUT) {
        vec![direct, proxy]
    } else {
        vec![direct]
    }
}

fn friendly_transport_error(err: &ureq::Transport) -> &'static str {
    match err.kind() {
        ureq::ErrorKind::Dns
        | ureq::ErrorKind::ConnectionFailed
        | ureq::ErrorKind::ProxyConnect
        | ureq::ErrorKind::ProxyUnauthorized
        | ureq::ErrorKind::InvalidProxyUrl => ERR_NETWORK_OFFLINE,
        ureq::ErrorKind::Io => {
            let lower = err.to_string().to_ascii_lowercase();
            if lower.contains("timed out") || lower.contains("timeout") {
                ERR_TIMEOUT
            } else if lower.contains("dns")
                || lower.contains("failed to lookup")
                || lower.contains("no such host")
                || lower.contains("unreachable")
                || lower.contains("connection refused")
                || lower.contains("network")
            {
                ERR_NETWORK_OFFLINE
            } else {
                ERR_SERVICE_UNAVAILABLE
            }
        }
        _ => {
            let lower = err.to_string().to_ascii_lowercase();
            if lower.contains("timed out") || lower.contains("timeout") {
                ERR_TIMEOUT
            } else if lower.contains("dns")
                || lower.contains("connection")
                || lower.contains("network")
            {
                ERR_NETWORK_OFFLINE
            } else {
                ERR_SERVICE_UNAVAILABLE
            }
        }
    }
}

pub(super) fn sanitize_user_error(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ERR_SERVICE_UNAVAILABLE.to_string();
    }
    if matches!(
        trimmed,
        ERR_NETWORK_OFFLINE
            | ERR_TIMEOUT
            | ERR_SERVICE_UNAVAILABLE
            | ERR_NO_DATA
            | ERR_UNSUPPORTED_PERIOD
            | ERR_UNSUPPORTED_INTRADAY
    ) {
        return trimmed.to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        ERR_TIMEOUT.to_string()
    } else if lower.contains("dns")
        || lower.contains("failed to lookup")
        || lower.contains("no such host")
        || lower.contains("connection failed")
        || lower.contains("connection refused")
        || lower.contains("proxy")
        || lower.contains("unreachable")
        || lower.contains("network")
        || lower.contains("offline")
        || lower.contains("socket")
    {
        ERR_NETWORK_OFFLINE.to_string()
    } else if lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("transport error")
        || lower.contains("http status")
        || lower.contains("read error")
        || lower.contains("invalid utf-8")
        || lower.contains("invalid ")
        || lower.contains("provider does not support")
    {
        ERR_SERVICE_UNAVAILABLE.to_string()
    } else if lower.contains("empty") || lower.contains("missing") || lower.contains("no valid") {
        ERR_NO_DATA.to_string()
    } else {
        ERR_SERVICE_UNAVAILABLE.to_string()
    }
}

pub(super) fn combine_dual_error(primary_raw: &str, fallback_raw: &str) -> String {
    let p = sanitize_user_error(primary_raw);
    let f = sanitize_user_error(fallback_raw);
    if p == f
        || matches!(
            f.as_str(),
            ERR_UNSUPPORTED_PERIOD | ERR_UNSUPPORTED_INTRADAY | ERR_NO_DATA
        )
    {
        return p;
    }
    if p == ERR_NETWORK_OFFLINE || f == ERR_NETWORK_OFFLINE {
        ERR_NETWORK_OFFLINE.to_string()
    } else if p == ERR_TIMEOUT || f == ERR_TIMEOUT {
        ERR_TIMEOUT.to_string()
    } else {
        p
    }
}

pub(super) fn http_get_bytes(url: &str, referer: Option<&str>) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err(ERR_SERVICE_UNAVAILABLE.into());
    }

    let mut last_err = String::from(ERR_NETWORK_OFFLINE);
    for agent in build_https_agents() {
        let mut req = agent
            .get(url)
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")));
        if let Some(r) = referer {
            req = req.set("Referer", r);
        }
        match req.call() {
            Ok(resp) => {
                let mut buf = Vec::new();
                let read_res = resp
                    .into_reader()
                    .take((MAX_RESPONSE_BYTES + 1) as u64)
                    .read_to_end(&mut buf);
                match read_res {
                    Ok(_) if buf.len() > MAX_RESPONSE_BYTES => {
                        return Err(ERR_SERVICE_UNAVAILABLE.into());
                    }
                    Ok(_) => return Ok(buf),
                    Err(e) => {
                        last_err = if e.kind() == std::io::ErrorKind::TimedOut {
                            ERR_TIMEOUT.to_string()
                        } else {
                            ERR_SERVICE_UNAVAILABLE.to_string()
                        };
                    }
                }
            }
            Err(ureq::Error::Status(408 | 504, _)) => {
                last_err = ERR_TIMEOUT.to_string();
            }
            Err(ureq::Error::Status(_, _)) => {
                last_err = ERR_SERVICE_UNAVAILABLE.to_string();
            }
            Err(ureq::Error::Transport(t)) => {
                last_err = friendly_transport_error(&t).to_string();
            }
        }
    }

    Err(last_err)
}

pub(super) fn parse_finite_f64(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

pub(super) fn json_f64(val: &serde_json::Value) -> Option<f64> {
    match val {
        serde_json::Value::Number(n) => n.as_f64().filter(|v| v.is_finite()),
        serde_json::Value::String(s) => parse_finite_f64(s),
        _ => None,
    }
}

pub(super) fn compute_pct_change(price: f64, pre_close: Option<f64>, reported: Option<f64>) -> Option<f64> {
    let pc = pre_close.filter(|v| v.is_finite() && *v > 0.0)?;
    if (price - pc).abs() < 1e-9 {
        return Some(0.0);
    }
    let calc = (price - pc) / pc * 100.0;
    if !calc.is_finite() {
        return None;
    }
    if let Some(rep) = reported.filter(|v| v.is_finite()) {
        if (rep - calc).abs() <= 0.15 {
            return Some(rep);
        }
    }
    Some((calc * 100.0).round() / 100.0)
}

pub(super) fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub(super) fn finalize_bars(bars: Vec<DailyBar>) -> Vec<DailyBar> {
    let mut by_date: BTreeMap<String, DailyBar> = BTreeMap::new();
    for bar in bars {
        if bar.is_valid() {
            by_date.insert(bar.date.clone(), bar);
        }
    }
    by_date.into_values().collect()
}

pub(super) fn quote_status_for_session(session: TradingSession) -> QuoteStatus {
    if matches!(
        session,
        TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
    ) {
        QuoteStatus::Closed
    } else {
        QuoteStatus::Normal
    }
}
