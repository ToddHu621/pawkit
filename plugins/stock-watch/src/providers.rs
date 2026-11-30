//! HTTPS quote, daily K-line and search providers (Tencent primary + Sina fallback)
//! and per-security dual-source aggregation.

use crate::model::{
    is_valid_iso_date, AdjustMode, DailyBar, DataFreshness, IntradayPoint, IntradaySeries,
    KlinePeriod, KlineSeries, Market, QuoteSnapshot, QuoteStatus, SearchCandidate, SecurityId,
    SecurityKind, TradingSession, VolumeUnit,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

pub const SOURCE_TENCENT: &str = "腾讯行情";
pub const SOURCE_SINA: &str = "新浪行情";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(8);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const TENCENT_QUOTE_BATCH_SIZE: usize = 40;
const SINA_QUOTE_BATCH_SIZE: usize = 40;
const SINA_REFERER: &str = "https://finance.sina.com.cn/";

const ERR_NETWORK_OFFLINE: &str = "网络未连接，暂无法加载行情";
const ERR_TIMEOUT: &str = "行情接口响应超时，请稍后重试";
const ERR_SERVICE_UNAVAILABLE: &str = "行情服务暂不可用，请稍后重试";
const ERR_NO_DATA: &str = "暂无可用行情数据";
const ERR_UNSUPPORTED_PERIOD: &str = "暂不支持该周期 K 线";
const ERR_UNSUPPORTED_INTRADAY: &str = "暂不支持分时数据";

/// Abstraction over a market data provider (implemented by live HTTPS providers and offline mocks).
pub trait QuoteProvider: Send + Sync {
    fn name(&self) -> &'static str;

    fn fetch_quotes(
        &self,
        ids: &[SecurityId],
        now_unix: i64,
        session: TradingSession,
    ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String>;

    fn fetch_daily_kline(
        &self,
        id: &SecurityId,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String>;

    fn fetch_kline_period(
        &self,
        id: &SecurityId,
        period: KlinePeriod,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        if period == KlinePeriod::Day {
            self.fetch_daily_kline(id, count, now_unix)
        } else {
            Err(ERR_UNSUPPORTED_PERIOD.into())
        }
    }

    fn fetch_intraday(
        &self,
        _id: &SecurityId,
        _now_unix: i64,
    ) -> Result<IntradaySeries, String> {
        Err(ERR_UNSUPPORTED_INTRADAY.into())
    }

    fn search_securities(&self, query: &str) -> Result<Vec<SearchCandidate>, String>;
}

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

fn sanitize_user_error(raw: &str) -> String {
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

fn combine_dual_error(primary_raw: &str, fallback_raw: &str) -> String {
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

fn http_get_bytes(url: &str, referer: Option<&str>) -> Result<Vec<u8>, String> {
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

fn parse_finite_f64(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then_some(v)
}

fn json_f64(val: &serde_json::Value) -> Option<f64> {
    match val {
        serde_json::Value::Number(n) => n.as_f64().filter(|v| v.is_finite()),
        serde_json::Value::String(s) => parse_finite_f64(s),
        _ => None,
    }
}

fn compute_pct_change(price: f64, pre_close: Option<f64>, reported: Option<f64>) -> Option<f64> {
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

fn format_tencent_time(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() == 14 && t.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!(
            "{}-{}-{} {}:{}:{}",
            &t[0..4],
            &t[4..6],
            &t[6..8],
            &t[8..10],
            &t[10..12],
            &t[12..14]
        ))
    } else if let Some(prefix) = t.get(0..19) {
        if prefix.is_ascii() && prefix.get(0..10).is_some_and(is_valid_iso_date) {
            Some(prefix.to_string())
        } else {
            None
        }
    } else {
        None
    }
}

fn url_encode_query(s: &str) -> String {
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

/// Unescapes `\uXXXX` sequences (including UTF-16 surrogate pairs) inside Tencent Smartbox names.
pub fn unescape_unicode_js(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 6 <= bytes.len() && bytes[i + 1] == b'u' {
            if let Some(hex) = raw
                .get(i + 2..i + 6)
                .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                if let Ok(code_unit) = u16::from_str_radix(hex, 16) {
                    if (0xD800..=0xDBFF).contains(&code_unit)
                        && i + 12 <= bytes.len()
                        && bytes[i + 6] == b'\\'
                        && bytes[i + 7] == b'u'
                    {
                        if let Some(low_hex) = raw
                            .get(i + 8..i + 12)
                            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                        {
                            if let Ok(low) = u16::from_str_radix(low_hex, 16) {
                                if (0xDC00..=0xDFFF).contains(&low) {
                                    let combined = 0x10000
                                        + (((code_unit as u32 - 0xD800) << 10)
                                            | (low as u32 - 0xDC00));
                                    if let Some(ch) = char::from_u32(combined) {
                                        out.push(ch);
                                        i += 12;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    if let Some(ch) = char::from_u32(code_unit as u32) {
                        out.push(ch);
                        i += 6;
                        continue;
                    }
                }
            }
        }
        // Copy next full UTF-8 char
        let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn finalize_bars(bars: Vec<DailyBar>) -> Vec<DailyBar> {
    let mut by_date: BTreeMap<String, DailyBar> = BTreeMap::new();
    for bar in bars {
        if bar.is_valid() {
            by_date.insert(bar.date.clone(), bar);
        }
    }
    by_date.into_values().collect()
}

fn quote_status_for_session(session: TradingSession) -> QuoteStatus {
    if matches!(
        session,
        TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
    ) {
        QuoteStatus::Closed
    } else {
        QuoteStatus::Normal
    }
}

// ==================== Tencent Provider ====================

/// Primary HTTPS market data provider backed by Tencent Finance (`qt.gtimg.cn`, `web.ifzq.gtimg.cn`, `smartbox.gtimg.cn`).
#[derive(Clone, Debug, Default)]
pub struct TencentProvider;

impl TencentProvider {
    pub fn new() -> Self {
        Self
    }

    /// Decodes a raw GBK response from `https://qt.gtimg.cn/q=...` and parses quotes.
    pub fn parse_quotes_gbk(
        bytes: &[u8],
        now_unix: i64,
        session: TradingSession,
    ) -> HashMap<SecurityId, QuoteSnapshot> {
        let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
        Self::parse_quotes_str(&decoded, now_unix, session)
    }

    /// Parses decoded Tencent quote text (`v_sh000001="...";`).
    pub fn parse_quotes_str(
        body: &str,
        now_unix: i64,
        session: TradingSession,
    ) -> HashMap<SecurityId, QuoteSnapshot> {
        let mut out = HashMap::new();

        for stmt in body.split(';') {
            let line = stmt.trim();
            if line.is_empty() {
                continue;
            }
            let Some(after_v) = line.strip_prefix("v_") else {
                continue;
            };
            let Some((raw_code, rest)) = after_v.split_once('=') else {
                continue;
            };
            let Some(id) = SecurityId::parse_prefixed(raw_code) else {
                continue;
            };
            let rest = rest.trim();
            let Some(payload) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
                continue;
            };
            if payload.is_empty() {
                continue;
            }

            let fields: Vec<&str> = payload.split('~').collect();
            if fields.len() <= 37 {
                continue;
            }

            let name = fields[1].trim();
            if name.is_empty() {
                continue;
            }

            let raw_price = parse_finite_f64(fields[3]);
            let raw_pre_close = parse_finite_f64(fields[4]);
            let raw_open = parse_finite_f64(fields[5]);
            let volume_lots = parse_finite_f64(fields[6]).filter(|v| *v >= 0.0);
            let market_time = format_tencent_time(fields[30]);
            let reported_pct = parse_finite_f64(fields[32]);
            let high = parse_finite_f64(fields[33]).filter(|v| *v > 0.0);
            let low = parse_finite_f64(fields[34]).filter(|v| *v > 0.0);
            let amount_yuan = parse_finite_f64(fields[37])
                .filter(|v| *v >= 0.0)
                .map(|wan| wan * 10_000.0);

            let kind = id.inferred_kind();

            // Suspended security check: price == 0, open == 0, volume == 0, valid pre_close > 0
            if raw_price == Some(0.0)
                && raw_open == Some(0.0)
                && volume_lots.unwrap_or(0.0) == 0.0
                && raw_pre_close.is_some_and(|pc| pc > 0.0)
            {
                out.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id,
                        name: name.to_string(),
                        kind,
                        price: None,
                        pre_close: raw_pre_close,
                        open: None,
                        high: None,
                        low: None,
                        pct_change: None,
                        volume_lots: Some(0.0),
                        amount_yuan: Some(0.0),
                        market_time,
                        fetched_at_unix: now_unix,
                        source: SOURCE_TENCENT.to_string(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Suspended,
                        error: None,
                    },
                );
                continue;
            }

            let Some(price) = raw_price.filter(|p| *p > 0.0) else {
                continue;
            };
            let pre_close = raw_pre_close.filter(|pc| *pc > 0.0);
            let open = raw_open.filter(|o| *o > 0.0);
            let pct_change = compute_pct_change(price, pre_close, reported_pct);

            out.insert(
                id.clone(),
                QuoteSnapshot {
                    id,
                    name: name.to_string(),
                    kind,
                    price: Some(price),
                    pre_close,
                    open,
                    high,
                    low,
                    pct_change,
                    volume_lots,
                    amount_yuan,
                    market_time,
                    fetched_at_unix: now_unix,
                    source: SOURCE_TENCENT.to_string(),
                    delayed: false,
                    session,
                    freshness: DataFreshness::Live,
                    status: quote_status_for_session(session),
                    error: None,
                },
            );
        }

        out
    }

    /// Parses Tencent daily K-line JSON (`[date, open, close, high, low, volume(手), ...]`).
    pub fn parse_daily_kline_json(
        body: &str,
        id: &SecurityId,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        Self::parse_period_kline_json(id, KlinePeriod::Day, body, now_unix)
    }

    /// Parses Tencent multi-period K-line JSON (`qfqday`/`day`, `qfqweek`/`week`, `qfqmonth`/`month`).
    pub fn parse_period_kline_json(
        id: &SecurityId,
        period: KlinePeriod,
        body: &str,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        let root: serde_json::Value =
            serde_json::from_str(body).map_err(|_| ERR_SERVICE_UNAVAILABLE.to_string())?;
        let canonical = id.canonical();
        let node = root
            .get("data")
            .and_then(|d| d.get(&canonical))
            .ok_or_else(|| ERR_NO_DATA.to_string())?;

        let mut matched: Option<(&Vec<serde_json::Value>, AdjustMode)> = None;
        for &key in period.tencent_json_keys() {
            if let Some(arr) = node
                .get(key)
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
            {
                let mode = if id.inferred_kind() == SecurityKind::Index {
                    AdjustMode::IndexDaily
                } else if key.starts_with("qfq") {
                    AdjustMode::Forward
                } else {
                    AdjustMode::Unadjusted
                };
                matched = Some((arr, mode));
                break;
            }
        }
        let Some((rows, adjust)) = matched else {
            return Err(ERR_NO_DATA.to_string());
        };

        let mut raw_bars = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(arr) = row.as_array() else {
                continue;
            };
            if arr.len() < 5 {
                continue;
            }
            let Some(date_str) = arr[0].as_str().map(str::trim) else {
                continue;
            };
            // Exact Tencent field order: [date, open, close, high, low, volume(手)]
            let (Some(open), Some(close), Some(high), Some(low)) = (
                json_f64(&arr[1]),
                json_f64(&arr[2]),
                json_f64(&arr[3]),
                json_f64(&arr[4]),
            ) else {
                continue;
            };
            let volume = arr.get(5).and_then(json_f64).filter(|v| *v >= 0.0);

            raw_bars.push(DailyBar {
                date: date_str.to_string(),
                open,
                high,
                low,
                close,
                volume,
                volume_unit: VolumeUnit::Lots,
                is_intraday_partial: false,
            });
        }

        let bars = finalize_bars(raw_bars);
        if bars.is_empty() {
            return Err(ERR_NO_DATA.to_string());
        }

        Ok(KlineSeries {
            id: id.clone(),
            adjust,
            source: SOURCE_TENCENT.to_string(),
            fetched_at_unix: now_unix,
            bars,
            request_gen: 0,
            error: None,
        })
    }

    /// Parses Tencent 1-minute intraday JSON from `https://web.ifzq.gtimg.cn/appstock/app/minute/query?code={code}`.
    pub fn parse_intraday_json(
        id: &SecurityId,
        body: &str,
        now_unix: i64,
    ) -> Result<IntradaySeries, String> {
        let root: serde_json::Value = serde_json::from_str(body)
            .map_err(|_| ERR_SERVICE_UNAVAILABLE.to_string())?;
        let canonical = id.canonical();
        let node = root
            .get("data")
            .and_then(|d| d.get(&canonical))
            .ok_or_else(|| ERR_NO_DATA.to_string())?;
        let data_obj = node
            .get("data")
            .ok_or_else(|| ERR_NO_DATA.to_string())?;

        let raw_date = data_obj
            .get("date")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        let date = if raw_date.len() == 8 && raw_date.bytes().all(|b| b.is_ascii_digit()) {
            format!("{}-{}-{}", &raw_date[0..4], &raw_date[4..6], &raw_date[6..8])
        } else if is_valid_iso_date(raw_date) {
            raw_date.to_string()
        } else {
            crate::clock::shanghai_date(now_unix)
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default()
        };

        let qt_pre_close = node
            .get("qt")
            .and_then(|q| q.get(&canonical))
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.get(4))
            .and_then(json_f64)
            .filter(|v| *v > 0.0);

        let raw_lines = data_obj
            .get("data")
            .and_then(|v| v.as_array())
            .ok_or_else(|| ERR_NO_DATA.to_string())?;

        let mut points = Vec::with_capacity(raw_lines.len());
        let mut pre_close = qt_pre_close;
        let mut prev_cum_vol = 0.0_f64;
        let mut running_price_sum = 0.0_f64;
        let mut running_count = 0_usize;

        for item in raw_lines {
            let Some(line) = item.as_str().map(str::trim) else {
                continue;
            };
            if line.is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 {
                continue;
            }

            let raw_time = parts[0];
            let time_hm = if raw_time.len() == 4 && raw_time.bytes().all(|b| b.is_ascii_digit()) {
                format!("{}:{}", &raw_time[0..2], &raw_time[2..4])
            } else if raw_time.len() == 5
                && raw_time.as_bytes()[2] == b':'
                && raw_time.as_bytes()[0].is_ascii_digit()
                && raw_time.as_bytes()[1].is_ascii_digit()
                && raw_time.as_bytes()[3].is_ascii_digit()
                && raw_time.as_bytes()[4].is_ascii_digit()
            {
                raw_time.to_string()
            } else {
                continue;
            };

            let Some(price) = parse_finite_f64(parts[1]).filter(|p| *p > 0.0) else {
                continue;
            };
            let effective_pre_close = *pre_close.get_or_insert(price);

            let cum_vol = parse_finite_f64(parts[2])
                .filter(|v| *v >= 0.0)
                .unwrap_or(prev_cum_vol);
            let vol_delta_lots = (cum_vol - prev_cum_vol).max(0.0);
            prev_cum_vol = cum_vol;

            let cum_amount = parts
                .get(3)
                .and_then(|s| parse_finite_f64(s))
                .filter(|v| *v >= 0.0);

            running_price_sum += price;
            running_count += 1;

            let avg_price = if cum_vol > 0.0 && cum_amount.is_some_and(|amt| amt > 0.0) {
                let vwap = cum_amount.unwrap() / (cum_vol * 100.0);
                if vwap.is_finite()
                    && vwap >= 0.5 * effective_pre_close
                    && vwap <= 2.0 * effective_pre_close
                {
                    Some(vwap)
                } else {
                    Some(running_price_sum / running_count as f64)
                }
            } else {
                None
            };

            points.push(IntradayPoint {
                time_hm,
                price,
                avg_price,
                vol_delta_lots,
            });
        }

        if points.is_empty() {
            return Err(ERR_NO_DATA.to_string());
        }

        Ok(IntradaySeries {
            id: id.clone(),
            date,
            pre_close: pre_close.unwrap_or_else(|| points[0].price),
            points,
            source: SOURCE_TENCENT.to_string(),
            fetched_at_unix: now_unix,
            request_gen: 0,
            error: None,
        })
    }

    /// Parses Tencent Smartbox response (`v_hint="..."`), strictly filtering to SH/SZ A-shares
    /// (`GP-A*`) and the three supported headline indices.
    pub fn parse_smartbox(body: &str) -> Vec<SearchCandidate> {
        let trimmed = body.trim();
        let Some(start) = trimmed.find('"') else {
            return Vec::new();
        };
        let Some(end) = trimmed.rfind('"') else {
            return Vec::new();
        };
        if end <= start {
            return Vec::new();
        }
        let Some(payload) = trimmed.get(start + 1..end) else {
            return Vec::new();
        };
        if payload.is_empty() || payload == "N" {
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for item in payload.split('^') {
            let parts: Vec<&str> = item.split('~').collect();
            if parts.len() < 5 {
                continue;
            }
            let Some(market) = Market::from_prefix(parts[0]) else {
                continue;
            };
            let code = parts[1].trim();
            if !SecurityId::is_valid_code(code) {
                continue;
            }
            let id = SecurityId::new(market, code);
            let sec_type = parts[4].trim();

            let kind = if id.known_index_name().is_some() {
                SecurityKind::Index
            } else if sec_type.starts_with("GP-A") {
                SecurityKind::Stock
            } else {
                continue;
            };

            let name = unescape_unicode_js(parts[2].trim());
            let name = if name.is_empty() {
                id.known_index_name()
                    .map(str::to_string)
                    .unwrap_or_else(|| id.canonical())
            } else {
                name
            };

            if seen.insert(id.clone()) {
                out.push(SearchCandidate { id, name, kind });
            }
        }

        out
    }
}

impl QuoteProvider for TencentProvider {
    fn name(&self) -> &'static str {
        SOURCE_TENCENT
    }

    fn fetch_quotes(
        &self,
        ids: &[SecurityId],
        now_unix: i64,
        session: TradingSession,
    ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }

        let mut merged = HashMap::new();
        let mut last_err: Option<String> = None;

        for chunk in ids.chunks(TENCENT_QUOTE_BATCH_SIZE) {
            let codes: Vec<String> = chunk.iter().map(SecurityId::canonical).collect();
            let url = format!("https://qt.gtimg.cn/q={}", codes.join(","));
            match http_get_bytes(&url, None) {
                Ok(bytes) => {
                    merged.extend(Self::parse_quotes_gbk(&bytes, now_unix, session));
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        if merged.is_empty() {
            if let Some(err) = last_err {
                return Err(err);
            }
        }
        Ok(merged)
    }

    fn fetch_daily_kline(
        &self,
        id: &SecurityId,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        self.fetch_kline_period(id, KlinePeriod::Day, count, now_unix)
    }

    fn fetch_kline_period(
        &self,
        id: &SecurityId,
        period: KlinePeriod,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        let count = count.clamp(1, 240);
        let url = format!(
            "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param={},{},,,{},qfq",
            id.canonical(),
            period.tencent_param(),
            count
        );
        let bytes = http_get_bytes(&url, None)?;
        let body =
            String::from_utf8(bytes).map_err(|_| ERR_SERVICE_UNAVAILABLE.to_string())?;
        Self::parse_period_kline_json(id, period, &body, now_unix)
    }

    fn fetch_intraday(
        &self,
        id: &SecurityId,
        now_unix: i64,
    ) -> Result<IntradaySeries, String> {
        let url = format!(
            "https://web.ifzq.gtimg.cn/appstock/app/minute/query?code={}",
            id.canonical()
        );
        let bytes = http_get_bytes(&url, None)?;
        let body = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(err) => {
                let (decoded, _, _) = encoding_rs::GBK.decode(err.as_bytes());
                decoded.into_owned()
            }
        };
        Self::parse_intraday_json(id, &body, now_unix)
    }

    fn search_securities(&self, query: &str) -> Result<Vec<SearchCandidate>, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let encoded = url_encode_query(trimmed);
        let url = format!("https://smartbox.gtimg.cn/s3/?v=2&q={encoded}&t=gp");
        let bytes = http_get_bytes(&url, None)?;
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(err) => {
                let (decoded, _, _) = encoding_rs::GBK.decode(err.as_bytes());
                decoded.into_owned()
            }
        };
        Ok(Self::parse_smartbox(&text))
    }
}

// ==================== Sina Provider (Fallback) ====================

/// Fallback HTTPS market data provider backed by Sina Finance (`hq.sinajs.cn`, `money.finance.sina.com.cn`).
#[derive(Clone, Debug, Default)]
pub struct SinaProvider;

impl SinaProvider {
    pub fn new() -> Self {
        Self
    }

    /// Decodes a raw GBK response from `https://hq.sinajs.cn/list=...` and parses quotes.
    pub fn parse_quotes_gbk(
        bytes: &[u8],
        now_unix: i64,
        session: TradingSession,
    ) -> HashMap<SecurityId, QuoteSnapshot> {
        let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
        Self::parse_quotes_str(&decoded, now_unix, session)
    }

    /// Parses decoded Sina quote text (`var hq_str_sh000001="...";`).
    pub fn parse_quotes_str(
        body: &str,
        now_unix: i64,
        session: TradingSession,
    ) -> HashMap<SecurityId, QuoteSnapshot> {
        let mut out = HashMap::new();

        for stmt in body.split(';') {
            let line = stmt.trim();
            if line.is_empty() {
                continue;
            }
            let Some(pos) = line.find("hq_str_") else {
                continue;
            };
            let after = &line[pos + "hq_str_".len()..];
            let Some((raw_code, rest)) = after.split_once('=') else {
                continue;
            };
            let Some(id) = SecurityId::parse_prefixed(raw_code) else {
                continue;
            };
            let rest = rest.trim();
            let Some(payload) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
                continue;
            };
            if payload.is_empty() {
                continue;
            }

            let fields: Vec<&str> = payload.split(',').collect();
            if fields.len() < 32 {
                continue;
            }

            let name = fields[0].trim();
            if name.is_empty() {
                continue;
            }

            let raw_open = parse_finite_f64(fields[1]);
            let raw_pre_close = parse_finite_f64(fields[2]);
            let raw_price = parse_finite_f64(fields[3]);
            let high = parse_finite_f64(fields[4]).filter(|v| *v > 0.0);
            let low = parse_finite_f64(fields[5]).filter(|v| *v > 0.0);
            let raw_vol = parse_finite_f64(fields[8]).filter(|v| *v >= 0.0);
            let volume_lots = raw_vol.map(|v| {
                if id.canonical() == "sh000001" {
                    v
                } else {
                    v / 100.0
                }
            });
            let amount_yuan = parse_finite_f64(fields[9]).filter(|v| *v >= 0.0);
            let date_part = fields[30].trim();
            let time_part = fields[31].trim();
            let market_time = if is_valid_iso_date(date_part) && !time_part.is_empty() {
                Some(format!("{date_part} {time_part}"))
            } else {
                None
            };

            let kind = id.inferred_kind();

            // Suspended security check
            if raw_price == Some(0.0)
                && raw_open == Some(0.0)
                && raw_vol.unwrap_or(0.0) == 0.0
                && raw_pre_close.is_some_and(|pc| pc > 0.0)
            {
                out.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id,
                        name: name.to_string(),
                        kind,
                        price: None,
                        pre_close: raw_pre_close,
                        open: None,
                        high: None,
                        low: None,
                        pct_change: None,
                        volume_lots: Some(0.0),
                        amount_yuan: Some(0.0),
                        market_time,
                        fetched_at_unix: now_unix,
                        source: SOURCE_SINA.to_string(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Suspended,
                        error: None,
                    },
                );
                continue;
            }

            let Some(price) = raw_price.filter(|p| *p > 0.0) else {
                continue;
            };
            let pre_close = raw_pre_close.filter(|pc| *pc > 0.0);
            let open = raw_open.filter(|o| *o > 0.0);
            let pct_change = compute_pct_change(price, pre_close, None);

            out.insert(
                id.clone(),
                QuoteSnapshot {
                    id,
                    name: name.to_string(),
                    kind,
                    price: Some(price),
                    pre_close,
                    open,
                    high,
                    low,
                    pct_change,
                    volume_lots,
                    amount_yuan,
                    market_time,
                    fetched_at_unix: now_unix,
                    source: SOURCE_SINA.to_string(),
                    delayed: false,
                    session,
                    freshness: DataFreshness::Live,
                    status: quote_status_for_session(session),
                    error: None,
                },
            );
        }

        out
    }

    /// Parses Sina daily K-line JSON array (`[{"day","open","high","low","close","volume"}]`).
    pub fn parse_daily_kline_json(
        body: &str,
        id: &SecurityId,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        let trimmed = body.trim();
        if trimmed == "null" || trimmed.is_empty() {
            return Err(ERR_NO_DATA.to_string());
        }
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(trimmed).map_err(|_| ERR_SERVICE_UNAVAILABLE.to_string())?;
        if rows.is_empty() {
            return Err(ERR_NO_DATA.to_string());
        }

        let is_index = id.inferred_kind() == SecurityKind::Index;
        let adjust = if is_index {
            AdjustMode::IndexDaily
        } else {
            AdjustMode::Unadjusted
        };
        let volume_unit = if is_index {
            VolumeUnit::Unknown
        } else {
            VolumeUnit::Lots
        };

        let mut raw_bars = Vec::with_capacity(rows.len());
        for row in &rows {
            let Some(day) = row.get("day").and_then(|v| v.as_str()).map(str::trim) else {
                continue;
            };
            let date = day.get(..10).filter(|s| is_valid_iso_date(s)).unwrap_or(day);
            let (Some(open), Some(high), Some(low), Some(close)) = (
                row.get("open").and_then(json_f64),
                row.get("high").and_then(json_f64),
                row.get("low").and_then(json_f64),
                row.get("close").and_then(json_f64),
            ) else {
                continue;
            };
            let volume = row
                .get("volume")
                .and_then(json_f64)
                .filter(|v| *v >= 0.0)
                .map(|v| if is_index { v } else { v / 100.0 });

            raw_bars.push(DailyBar {
                date: date.to_string(),
                open,
                high,
                low,
                close,
                volume,
                volume_unit,
                is_intraday_partial: false,
            });
        }

        let bars = finalize_bars(raw_bars);
        if bars.is_empty() {
            return Err(ERR_NO_DATA.to_string());
        }

        Ok(KlineSeries {
            id: id.clone(),
            adjust,
            source: SOURCE_SINA.to_string(),
            fetched_at_unix: now_unix,
            bars,
            request_gen: 0,
            error: None,
        })
    }
}

impl QuoteProvider for SinaProvider {
    fn name(&self) -> &'static str {
        SOURCE_SINA
    }

    fn fetch_quotes(
        &self,
        ids: &[SecurityId],
        now_unix: i64,
        session: TradingSession,
    ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }

        let mut merged = HashMap::new();
        let mut last_err: Option<String> = None;

        for chunk in ids.chunks(SINA_QUOTE_BATCH_SIZE) {
            let codes: Vec<String> = chunk.iter().map(SecurityId::canonical).collect();
            let url = format!("https://hq.sinajs.cn/list={}", codes.join(","));
            match http_get_bytes(&url, Some(SINA_REFERER)) {
                Ok(bytes) => {
                    merged.extend(Self::parse_quotes_gbk(&bytes, now_unix, session));
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        if merged.is_empty() {
            if let Some(err) = last_err {
                return Err(err);
            }
        }
        Ok(merged)
    }

    fn fetch_daily_kline(
        &self,
        id: &SecurityId,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        let count = count.clamp(1, 240);
        let url = format!(
            "https://money.finance.sina.com.cn/quotes_service/api/json_v2.php/CN_MarketData.getKLineData?symbol={}&scale=240&ma=no&datalen={}",
            id.canonical(),
            count
        );
        let bytes = http_get_bytes(&url, Some(SINA_REFERER))?;
        let body =
            String::from_utf8(bytes).map_err(|_| ERR_SERVICE_UNAVAILABLE.to_string())?;
        Self::parse_daily_kline_json(&body, id, now_unix)
    }

    fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
        Ok(Vec::new())
    }
}

// ==================== Dual-Source Aggregator & Intraday Merge ====================

/// Coordinates primary + fallback providers with per-security validation and missing-only fallback.
#[derive(Clone)]
pub struct DualSourceAggregator {
    primary: Arc<dyn QuoteProvider>,
    fallback: Arc<dyn QuoteProvider>,
}

impl DualSourceAggregator {
    pub fn new(primary: Arc<dyn QuoteProvider>, fallback: Arc<dyn QuoteProvider>) -> Self {
        Self { primary, fallback }
    }

    pub fn default_live() -> Self {
        Self::new(Arc::new(TencentProvider::new()), Arc::new(SinaProvider::new()))
    }

    /// Fetches quotes from primary, validates each security individually, and queries fallback
    /// ONLY for missing or unusable securities. Preserves each security's real `source` and `market_time`.
    pub fn fetch_quotes_merged(
        &self,
        ids: &[SecurityId],
        now_unix: i64,
        session: TradingSession,
    ) -> (HashMap<SecurityId, QuoteSnapshot>, Option<String>) {
        let mut dedup_ids = Vec::new();
        let mut seen = HashSet::new();
        for id in ids {
            if seen.insert(id.clone()) {
                dedup_ids.push(id.clone());
            }
        }
        if dedup_ids.is_empty() {
            return (HashMap::new(), None);
        }

        let mut merged = HashMap::new();
        let mut primary_err: Option<String> = None;

        match self.primary.fetch_quotes(&dedup_ids, now_unix, session) {
            Ok(map) => {
                for (id, quote) in map {
                    if quote.is_usable() {
                        merged.insert(id, quote);
                    }
                }
            }
            Err(e) => {
                primary_err = Some(sanitize_user_error(&e));
            }
        }

        let missing: Vec<SecurityId> = dedup_ids
            .iter()
            .filter(|id| !merged.contains_key(*id))
            .cloned()
            .collect();

        let mut fallback_err: Option<String> = None;
        if !missing.is_empty() {
            match self.fallback.fetch_quotes(&missing, now_unix, session) {
                Ok(map) => {
                    for (id, quote) in map {
                        if quote.is_usable() && !merged.contains_key(&id) {
                            merged.insert(id, quote);
                        }
                    }
                }
                Err(e) => {
                    fallback_err = Some(sanitize_user_error(&e));
                }
            }
        }

        let err = if merged.len() == dedup_ids.len() {
            None
        } else {
            match (primary_err, fallback_err) {
                (Some(p), Some(f)) => Some(combine_dual_error(&p, &f)),
                (Some(p), None) if merged.is_empty() => Some(p),
                (None, Some(f)) if merged.len() < dedup_ids.len() => Some(f),
                _ => None,
            }
        };

        (merged, err)
    }

    /// Fetches daily K-line from primary, falling back to secondary if primary fails or returns empty bars.
    pub fn fetch_kline_with_fallback(
        &self,
        id: &SecurityId,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        self.fetch_kline_period_with_fallback(id, KlinePeriod::Day, count, now_unix)
    }

    /// Fetches K-line for `period` from primary, falling back to secondary if primary fails or returns empty bars.
    pub fn fetch_kline_period_with_fallback(
        &self,
        id: &SecurityId,
        period: KlinePeriod,
        count: usize,
        now_unix: i64,
    ) -> Result<KlineSeries, String> {
        match self.primary.fetch_kline_period(id, period, count, now_unix) {
            Ok(series) if !series.bars.is_empty() => Ok(series),
            primary_res => {
                let primary_err = match primary_res {
                    Ok(_) => ERR_NO_DATA.to_string(),
                    Err(e) => e,
                };
                match self.fallback.fetch_kline_period(id, period, count, now_unix) {
                    Ok(series) if !series.bars.is_empty() => Ok(series),
                    Ok(_) => Err(combine_dual_error(&primary_err, ERR_NO_DATA)),
                    Err(fb_err) => Err(combine_dual_error(&primary_err, &fb_err)),
                }
            }
        }
    }

    /// Fetches intraday 1-minute series from primary, falling back to secondary if primary fails or returns empty points.
    pub fn fetch_intraday_with_fallback(
        &self,
        id: &SecurityId,
        now_unix: i64,
    ) -> Result<IntradaySeries, String> {
        match self.primary.fetch_intraday(id, now_unix) {
            Ok(series) if !series.points.is_empty() => Ok(series),
            primary_res => {
                let primary_err = match primary_res {
                    Ok(_) => ERR_NO_DATA.to_string(),
                    Err(e) => e,
                };
                match self.fallback.fetch_intraday(id, now_unix) {
                    Ok(series) if !series.points.is_empty() => Ok(series),
                    Ok(_) => Err(combine_dual_error(&primary_err, ERR_NO_DATA)),
                    Err(fb_err) => Err(combine_dual_error(&primary_err, &fb_err)),
                }
            }
        }
    }

    pub fn search_securities(&self, query: &str) -> Vec<SearchCandidate> {
        if let Ok(list) = self.primary.search_securities(query) {
            if !list.is_empty() {
                return list;
            }
        }
        self.fallback.search_securities(query).unwrap_or_default()
    }
}

/// Detects whether a fresh K-line series reflects an ex-dividend/split or historical revision
/// relative to a previously cached series, requiring whole-window replacement.
pub fn detect_ex_dividend_revision(old: &KlineSeries, fresh: &KlineSeries) -> bool {
    if old.adjust != fresh.adjust || old.source != fresh.source {
        return true;
    }
    let old_by_date: HashMap<&str, &DailyBar> = old
        .bars
        .iter()
        .filter(|b| !b.is_intraday_partial)
        .map(|b| (b.date.as_str(), b))
        .collect();
    for bar in &fresh.bars {
        if bar.is_intraday_partial {
            continue;
        }
        if let Some(prev) = old_by_date.get(bar.date.as_str()) {
            let diff = (prev.close - bar.close).abs();
            if diff > 1e-4 && diff / prev.close.max(1e-6) > 1e-4 {
                return true;
            }
        }
    }
    false
}

/// Updates or appends today's partial intraday bar on a daily K-line series.
/// Only merges when the quote is `Normal`, session is intraday, OHLC is valid,
/// source matches, and no ex-dividend discontinuity is detected.
pub fn merge_intraday_bar(series: &mut KlineSeries, quote: &QuoteSnapshot) -> bool {
    if series.id != quote.id {
        return false;
    }
    if quote.status != QuoteStatus::Normal || !quote.session.is_intraday_bar_active() {
        return false;
    }
    if series.source != quote.source {
        return false;
    }

    let (Some(close), Some(open), Some(high), Some(low)) =
        (quote.price, quote.open, quote.high, quote.low)
    else {
        return false;
    };
    let Some(market_time) = quote.market_time.as_deref() else {
        return false;
    };
    let Some(today) = market_time.get(..10).filter(|d| is_valid_iso_date(d)) else {
        return false;
    };

    let partial = DailyBar {
        date: today.to_string(),
        open,
        high,
        low,
        close,
        volume: quote.volume_lots,
        volume_unit: VolumeUnit::Lots,
        is_intraday_partial: true,
    };
    if !partial.is_valid() {
        return false;
    }

    // Check scale consistency against previous completed bar to reject ex-dividend discontinuities.
    let prev_bar = series
        .bars
        .iter()
        .rev()
        .find(|b| b.date.as_str() < today);
    if let (Some(prev), Some(pre_close)) = (prev_bar, quote.pre_close.filter(|pc| *pc > 0.0)) {
        let rel_diff = (prev.close - pre_close).abs() / pre_close;
        if rel_diff > 0.015 {
            return false;
        }
    }

    if let Some(last) = series.bars.last_mut() {
        if last.date == today {
            *last = partial;
            return true;
        }
        if last.date.as_str() > today {
            return false;
        }
    }

    series.bars.push(partial);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sample_tencent_line(
        code: &str,
        name: &str,
        price: &str,
        pre_close: &str,
        open: &str,
        vol: &str,
        time: &str,
        pct: &str,
        high: &str,
        low: &str,
        amount_wan: &str,
    ) -> String {
        let mut f = vec!["0"; 45];
        f[0] = "1";
        f[1] = name;
        f[2] = &code[2..];
        f[3] = price;
        f[4] = pre_close;
        f[5] = open;
        f[6] = vol;
        f[30] = time;
        f[32] = pct;
        f[33] = high;
        f[34] = low;
        f[37] = amount_wan;
        format!("v_{code}=\"{}\";", f.join("~"))
    }

    fn sample_sina_line(
        code: &str,
        name: &str,
        open: &str,
        pre_close: &str,
        price: &str,
        high: &str,
        low: &str,
        vol: &str,
        amount: &str,
        date: &str,
        time: &str,
    ) -> String {
        let mut f = vec!["0"; 33];
        f[0] = name;
        f[1] = open;
        f[2] = pre_close;
        f[3] = price;
        f[4] = high;
        f[5] = low;
        f[8] = vol;
        f[9] = amount;
        f[30] = date;
        f[31] = time;
        format!("var hq_str_{code}=\"{}\";", f.join(","))
    }

    #[test]
    fn tencent_gbk_parser_covers_indices_normal_suspended_flat_and_missing() {
        let text = [
            // 3 indices
            sample_tencent_line("sh000001", "上证指数", "3367.99", "3346.01", "3351.20", "450000000", "20261126150000", "0.66", "3372.10", "3345.00", "51234000"),
            sample_tencent_line("sz399001", "深证成指", "10820.50", "10750.00", "10780.00", "520000000", "20261126150000", "0.66", "10850.00", "10740.00", "68000000"),
            sample_tencent_line("sz399006", "创业板指", "2250.10", "2260.00", "2255.00", "210000000", "20261126150000", "-0.44", "2265.00", "2240.00", "31000000"),
            // Normal stock
            sample_tencent_line("sz000001", "平安银行", "11.55", "11.40", "11.45", "1234567", "20261126145500", "1.32", "11.62", "11.38", "142000"),
            // Flat 0.00% stock
            sample_tencent_line("sh600519", "贵州茅台", "1550.00", "1550.00", "1552.00", "35000", "20261126145500", "0.00", "1560.00", "1545.00", "542500"),
            // Suspended stock (price=0, open=0, vol=0, pre_close>0)
            sample_tencent_line("sz002594", "停牌测试", "0.00", "280.50", "0.00", "0", "20261126150000", "0.00", "0.00", "0.00", "0"),
            // Missing/empty quote
            "v_sz300750=\"\";".to_string(),
        ]
        .join("\n");

        let (gbk_bytes, _, _) = encoding_rs::GBK.encode(&text);
        let quotes = TencentProvider::parse_quotes_gbk(&gbk_bytes, 1_795_680_000, TradingSession::Afternoon);

        // 3 indices present with Index kind
        let sh = &quotes[&SecurityId::new(Market::Sh, "000001")];
        assert_eq!(sh.name, "上证指数");
        assert_eq!(sh.kind, SecurityKind::Index);
        assert_eq!(sh.price, Some(3367.99));
        assert_eq!(sh.market_time.as_deref(), Some("2026-11-26 15:00:00"));
        assert_eq!(sh.source, SOURCE_TENCENT);
        assert!(quotes.contains_key(&SecurityId::new(Market::Sz, "399001")));
        assert!(quotes.contains_key(&SecurityId::new(Market::Sz, "399006")));

        // Normal stock
        let pingan = &quotes[&SecurityId::new(Market::Sz, "000001")];
        assert_eq!(pingan.name, "平安银行");
        assert_eq!(pingan.kind, SecurityKind::Stock);
        assert_eq!(pingan.status, QuoteStatus::Normal);
        assert_eq!(pingan.amount_yuan, Some(1_420_000_000.0));

        // Flat 0.00%
        let moutai = &quotes[&SecurityId::new(Market::Sh, "600519")];
        assert_eq!(moutai.pct_change, Some(0.0));
        assert_eq!(moutai.status, QuoteStatus::Normal);

        // Suspended stock -> Suspended status with price = None, pre_close preserved
        let susp = &quotes[&SecurityId::new(Market::Sz, "002594")];
        assert_eq!(susp.status, QuoteStatus::Suspended);
        assert_eq!(susp.price, None);
        assert_eq!(susp.pre_close, Some(280.50));
        assert_eq!(susp.pct_change, None);
        assert!(susp.is_usable());

        // Missing quote omitted so fallback can fill it
        assert!(!quotes.contains_key(&SecurityId::new(Market::Sz, "300750")));
    }

    #[test]
    fn sina_gbk_parser_handles_units_and_suspended_and_flat() {
        let text = [
            sample_sina_line("sh000001", "上证指数", "3351.20", "3346.01", "3367.99", "3372.10", "3345.00", "450000000", "512340000000", "2026-11-26", "15:00:00"),
            sample_sina_line("sz300750", "宁德时代", "240.00", "240.00", "240.00", "245.00", "238.00", "1500000", "360000000", "2026-11-26", "15:00:00"),
            sample_sina_line("sz002594", "停牌测试", "0.000", "280.500", "0.000", "0.000", "0.000", "0", "0", "2026-11-26", "15:00:00"),
        ]
        .join("\n");

        let (gbk_bytes, _, _) = encoding_rs::GBK.encode(&text);
        let quotes = SinaProvider::parse_quotes_gbk(&gbk_bytes, 1_795_680_000, TradingSession::Closed);

        let sh = &quotes[&SecurityId::new(Market::Sh, "000001")];
        assert_eq!(sh.volume_lots, Some(450_000_000.0)); // sh000001 already lots
        assert_eq!(sh.status, QuoteStatus::Closed);
        assert_eq!(sh.source, SOURCE_SINA);
        assert_eq!(sh.market_time.as_deref(), Some("2026-11-26 15:00:00"));

        let catl = &quotes[&SecurityId::new(Market::Sz, "300750")];
        assert_eq!(catl.volume_lots, Some(15_000.0)); // shares / 100
        assert_eq!(catl.pct_change, Some(0.0));

        let susp = &quotes[&SecurityId::new(Market::Sz, "002594")];
        assert_eq!(susp.status, QuoteStatus::Suspended);
        assert_eq!(susp.price, None);
        assert_eq!(susp.pre_close, Some(280.5));
    }

    #[test]
    fn tencent_kline_parser_respects_ochl_order_dedups_sorts_and_ipo_under_60() {
        // Notice Tencent order: [date, open, close, high, low, volume]
        let json = r#"{
            "code": 0,
            "data": {
                "sz000001": {
                    "qfqday": [
                        ["2026-11-25", "11.20", "11.40", "11.50", "11.10", "980000"],
                        ["2026-11-24", "11.00", "11.20", "11.30", "10.90", "850000"],
                        ["2026-11-25", "11.21", "11.41", "11.52", "11.12", "990000"],
                        ["2026-11-26", "11.45", "11.55", "10.00", "11.38", "100000"]
                    ]
                }
            }
        }"#;
        let id = SecurityId::new(Market::Sz, "000001");
        let series = TencentProvider::parse_daily_kline_json(json, &id, 1_795_680_000).unwrap();

        assert_eq!(series.adjust, AdjustMode::Forward);
        assert_eq!(series.source, SOURCE_TENCENT);
        // Invalid bar (2026-11-26 has high=10.00 < close=11.55) rejected; 2026-11-25 deduped; sorted ascending (<60 bars IPO ok)
        assert_eq!(series.bars.len(), 2);
        assert_eq!(series.bars[0].date, "2026-11-24");
        assert_eq!(series.bars[0].open, 11.00);
        assert_eq!(series.bars[0].close, 11.20);
        assert_eq!(series.bars[0].high, 11.30);
        assert_eq!(series.bars[0].low, 10.90);
        assert_eq!(series.bars[0].volume, Some(850_000.0));
        assert_eq!(series.bars[0].volume_unit, VolumeUnit::Lots);

        assert_eq!(series.bars[1].date, "2026-11-25");
        assert_eq!(series.bars[1].close, 11.41);
    }

    #[test]
    fn sina_kline_parser_handles_stock_lots_and_index_mode() {
        let json = r#"[
            {"day":"2026-11-25","open":"10.00","high":"10.60","low":"9.80","close":"10.40","volume":"1234500"},
            {"day":"2026-11-26","open":"10.40","high":"10.80","low":"10.30","close":"10.75","volume":"2000000"}
        ]"#;
        let stock_id = SecurityId::new(Market::Sh, "600519");
        let stock = SinaProvider::parse_daily_kline_json(json, &stock_id, 100).unwrap();
        assert_eq!(stock.adjust, AdjustMode::Unadjusted);
        assert_eq!(stock.bars[0].volume, Some(12_345.0));
        assert_eq!(stock.bars[0].volume_unit, VolumeUnit::Lots);

        let idx_id = SecurityId::new(Market::Sh, "000001");
        let idx = SinaProvider::parse_daily_kline_json(json, &idx_id, 100).unwrap();
        assert_eq!(idx.adjust, AdjustMode::IndexDaily);
        assert_eq!(idx.bars[0].volume_unit, VolumeUnit::Unknown);
    }

    #[test]
    fn smartbox_parser_unescapes_unicode_and_filters_sh_sz_a_shares_and_indices() {
        let body = r#"v_hint="sz~000001~\u5e73\u5b89\u94f6\u884c~payh~GP-A^sh~000001~\u4e0a\u8bc1\u6307\u6570~szzs~ZS^bj~430047~\u8bfa\u601d\u5170\u5fb7~nsld~GP-A^hk~00700~\u817e\u8baf\u63a7\u80a1~txkg~GP^sh~600519~\u8d35\u5dde\u8305\u53f0~gzmt~GP-A^sh~510300~300ETF~etf~ETF""#;
        let results = TencentProvider::parse_smartbox(body);
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].id, SecurityId::new(Market::Sz, "000001"));
        assert_eq!(results[0].name, "平安银行");
        assert_eq!(results[0].kind, SecurityKind::Stock);
        assert_eq!(results[1].id, SecurityId::new(Market::Sh, "000001"));
        assert_eq!(results[1].name, "上证指数");
        assert_eq!(results[1].kind, SecurityKind::Index);
        assert_eq!(results[2].id, SecurityId::new(Market::Sh, "600519"));
        assert_eq!(results[2].name, "贵州茅台");
    }

    struct MockProvider {
        source: &'static str,
        quotes: HashMap<SecurityId, QuoteSnapshot>,
        requested_ids: Mutex<Vec<Vec<SecurityId>>>,
    }

    impl QuoteProvider for MockProvider {
        fn name(&self) -> &'static str {
            self.source
        }

        fn fetch_quotes(
            &self,
            ids: &[SecurityId],
            _now_unix: i64,
            _session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            self.requested_ids.lock().unwrap().push(ids.to_vec());
            let mut out = HashMap::new();
            for id in ids {
                if let Some(q) = self.quotes.get(id) {
                    out.insert(id.clone(), q.clone());
                }
            }
            Ok(out)
        }

        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Err(format!("no kline for {}", id.canonical()))
        }

        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    fn make_quote(id: SecurityId, name: &str, price: f64, source: &str) -> QuoteSnapshot {
        QuoteSnapshot {
            kind: id.inferred_kind(),
            id,
            name: name.to_string(),
            price: Some(price),
            pre_close: Some(price),
            open: Some(price),
            high: Some(price),
            low: Some(price),
            pct_change: Some(0.0),
            volume_lots: Some(1000.0),
            amount_yuan: Some(1_000_000.0),
            market_time: Some("2026-11-26 14:30:00".into()),
            fetched_at_unix: 1000,
            source: source.to_string(),
            delayed: false,
            session: TradingSession::Afternoon,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        }
    }

    #[test]
    fn per_security_fallback_only_queries_missing_id_and_preserves_sources() {
        let id1 = SecurityId::new(Market::Sh, "000001");
        let id2 = SecurityId::new(Market::Sz, "399001");
        let id3 = SecurityId::new(Market::Sz, "399006");

        let mut primary_quotes = HashMap::new();
        primary_quotes.insert(id1.clone(), make_quote(id1.clone(), "上证指数", 3367.99, SOURCE_TENCENT));
        primary_quotes.insert(id2.clone(), make_quote(id2.clone(), "深证成指", 10820.5, SOURCE_TENCENT));

        let mut fallback_quotes = HashMap::new();
        fallback_quotes.insert(id3.clone(), make_quote(id3.clone(), "创业板指", 2250.1, SOURCE_SINA));

        let primary = Arc::new(MockProvider {
            source: SOURCE_TENCENT,
            quotes: primary_quotes,
            requested_ids: Mutex::new(Vec::new()),
        });
        let fallback = Arc::new(MockProvider {
            source: SOURCE_SINA,
            quotes: fallback_quotes,
            requested_ids: Mutex::new(Vec::new()),
        });

        let agg = DualSourceAggregator::new(primary.clone(), fallback.clone());
        let (merged, err) = agg.fetch_quotes_merged(
            &[id1.clone(), id2.clone(), id3.clone()],
            1000,
            TradingSession::Afternoon,
        );

        assert!(err.is_none());
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[&id1].source, SOURCE_TENCENT);
        assert_eq!(merged[&id2].source, SOURCE_TENCENT);
        assert_eq!(merged[&id3].source, SOURCE_SINA);

        // Fallback was ONLY queried for the 1 missing security!
        let fb_calls = fallback.requested_ids.lock().unwrap();
        assert_eq!(fb_calls.len(), 1);
        assert_eq!(fb_calls[0], vec![id3]);
    }

    #[test]
    fn intraday_merge_and_ex_dividend_detection_work_safely() {
        let id = SecurityId::new(Market::Sh, "600519");
        let mut series = KlineSeries {
            id: id.clone(),
            adjust: AdjustMode::Forward,
            source: SOURCE_TENCENT.to_string(),
            fetched_at_unix: 100,
            bars: vec![DailyBar {
                date: "2026-11-25".into(),
                open: 1540.0,
                high: 1560.0,
                low: 1535.0,
                close: 1550.0,
                volume: Some(30_000.0),
                volume_unit: VolumeUnit::Lots,
                is_intraday_partial: false,
            }],
            request_gen: 1,
            error: None,
        };

        // Matching intraday normal quote -> appended as partial bar
        let mut q = make_quote(id.clone(), "贵州茅台", 1565.0, SOURCE_TENCENT);
        q.pre_close = Some(1550.0);
        q.open = Some(1552.0);
        q.high = Some(1570.0);
        q.low = Some(1548.0);
        assert!(merge_intraday_bar(&mut series, &q));
        assert_eq!(series.bars.len(), 2);
        assert!(series.bars[1].is_intraday_partial);
        assert_eq!(series.bars[1].date, "2026-11-26");

        // Different source -> refused
        let mut other_src = q.clone();
        other_src.source = SOURCE_SINA.to_string();
        assert!(!merge_intraday_bar(&mut series, &other_src));

        // Ex-dividend discontinuity (e.g. 10-for-10 split halves pre_close to 775) -> refused!
        let mut ex_div = q.clone();
        ex_div.pre_close = Some(775.0);
        ex_div.open = Some(780.0);
        ex_div.high = Some(790.0);
        ex_div.low = Some(770.0);
        ex_div.price = Some(785.0);
        assert!(!merge_intraday_bar(&mut series, &ex_div));

        // Full-window ex-dividend revision detection
        let fresh_ex_div = KlineSeries {
            id,
            adjust: AdjustMode::Forward,
            source: SOURCE_TENCENT.to_string(),
            fetched_at_unix: 200,
            bars: vec![DailyBar {
                date: "2026-11-25".into(),
                open: 770.0,
                high: 780.0,
                low: 767.5,
                close: 775.0,
                volume: Some(60_000.0),
                volume_unit: VolumeUnit::Lots,
                is_intraday_partial: false,
            }],
            request_gen: 2,
            error: None,
        };
        assert!(detect_ex_dividend_revision(&series, &fresh_ex_div));
    }

    #[test]
    fn kline_fallback_uses_secondary_when_primary_fails() {
        struct KlineFallbackMock;
        impl QuoteProvider for KlineFallbackMock {
            fn name(&self) -> &'static str {
                SOURCE_SINA
            }
            fn fetch_quotes(
                &self,
                _ids: &[SecurityId],
                _now_unix: i64,
                _session: TradingSession,
            ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
                Ok(HashMap::new())
            }
            fn fetch_daily_kline(
                &self,
                id: &SecurityId,
                _count: usize,
                now_unix: i64,
            ) -> Result<KlineSeries, String> {
                Ok(KlineSeries {
                    id: id.clone(),
                    adjust: AdjustMode::Unadjusted,
                    source: SOURCE_SINA.to_string(),
                    fetched_at_unix: now_unix,
                    bars: vec![DailyBar {
                        date: "2026-11-26".into(),
                        open: 10.0,
                        high: 10.5,
                        low: 9.8,
                        close: 10.2,
                        volume: Some(12_000.0),
                        volume_unit: VolumeUnit::Lots,
                        is_intraday_partial: false,
                    }],
                    request_gen: 0,
                    error: None,
                })
            }
            fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
                Ok(Vec::new())
            }
        }

        let primary = Arc::new(MockProvider {
            source: SOURCE_TENCENT,
            quotes: HashMap::new(),
            requested_ids: Mutex::new(Vec::new()),
        });
        let agg = DualSourceAggregator::new(primary, Arc::new(KlineFallbackMock));
        let id = SecurityId::new(Market::Sz, "000001");
        let series = agg.fetch_kline_with_fallback(&id, 60, 1234).unwrap();
        assert_eq!(series.source, SOURCE_SINA);
        assert_eq!(series.adjust, AdjustMode::Unadjusted);
        assert_eq!(series.bars.len(), 1);
    }

    #[test]
    fn tencent_period_kline_parser_handles_qfqweek_and_qfqmonth() {
        let stock_id = SecurityId::new(Market::Sz, "000001");

        let week_json = r#"{
            "code": 0,
            "data": {
                "sz000001": {
                    "qfqweek": [
                        ["2026-11-13", "11.00", "11.30", "11.45", "10.90", "4500000"],
                        ["2026-11-20", "11.30", "11.55", "11.70", "11.20", "5100000"]
                    ]
                }
            }
        }"#;
        let week = TencentProvider::parse_period_kline_json(
            &stock_id,
            KlinePeriod::Week,
            week_json,
            1_795_680_000,
        )
        .unwrap();
        assert_eq!(week.adjust, AdjustMode::Forward);
        assert_eq!(week.bars.len(), 2);
        assert_eq!(week.bars[0].date, "2026-11-13");
        assert_eq!(week.bars[0].close, 11.30);
        assert_eq!(week.bars[1].date, "2026-11-20");
        assert_eq!(week.bars[1].high, 11.70);

        let month_json = r#"{
            "code": 0,
            "data": {
                "sz000001": {
                    "qfqmonth": [
                        ["2026-10-30", "10.50", "11.10", "11.40", "10.30", "18000000"],
                        ["2026-11-26", "11.10", "11.55", "11.80", "10.95", "16500000"]
                    ]
                }
            }
        }"#;
        let month = TencentProvider::parse_period_kline_json(
            &stock_id,
            KlinePeriod::Month,
            month_json,
            1_795_680_000,
        )
        .unwrap();
        assert_eq!(month.adjust, AdjustMode::Forward);
        assert_eq!(month.bars.len(), 2);
        assert_eq!(month.bars[0].date, "2026-10-30");
        assert_eq!(month.bars[1].close, 11.55);

        // Unadjusted fallback key ("month")
        let raw_month_json = r#"{
            "code": 0,
            "data": {
                "sz000001": {
                    "month": [
                        ["2026-11-26", "11.10", "11.55", "11.80", "10.95", "16500000"]
                    ]
                }
            }
        }"#;
        let raw_month = TencentProvider::parse_period_kline_json(
            &stock_id,
            KlinePeriod::Month,
            raw_month_json,
            1_795_680_000,
        )
        .unwrap();
        assert_eq!(raw_month.adjust, AdjustMode::Unadjusted);
        assert_eq!(raw_month.bars.len(), 1);
    }

    #[test]
    fn tencent_intraday_parser_handles_267_points_vwap_vol_delta_and_pre_close() {
        let id = SecurityId::new(Market::Sz, "000001");
        // Build 267 minute entries simulating a full Tencent minute payload
        let mut lines = Vec::with_capacity(267);
        let mut cum_vol = 0.0_f64;
        let mut cum_amt = 0.0_f64;
        for i in 0..267usize {
            let total_mins = 9 * 60 + 30 + i;
            let hh = total_mins / 60;
            let mm = total_mins % 60;
            let price = 11.40 + (i as f64) * 0.001;
            let delta_lots = 100.0 + (i as f64);
            cum_vol += delta_lots;
            cum_amt += delta_lots * 100.0 * price;
            lines.push(format!(
                "\"{hh:02}{mm:02} {price:.3} {cum_vol:.0} {cum_amt:.2}\""
            ));
        }

        let json = format!(
            r#"{{
                "code": 0,
                "data": {{
                    "sz000001": {{
                        "data": {{
                            "data": [{}],
                            "date": "20261126"
                        }},
                        "qt": {{
                            "sz000001": ["1", "平安银行", "000001", "11.666", "11.40", "11.42"]
                        }}
                    }}
                }}
            }}"#,
            lines.join(",")
        );

        let series = TencentProvider::parse_intraday_json(&id, &json, 1_795_680_000).unwrap();
        assert_eq!(series.id, id);
        assert_eq!(series.date, "2026-11-26");
        assert_eq!(series.pre_close, 11.40);
        assert_eq!(series.source, SOURCE_TENCENT);
        assert_eq!(series.points.len(), 267);

        // First point: 09:30, vol_delta_lots == 100, VWAP == 11.40
        assert_eq!(series.points[0].time_hm, "09:30");
        assert!((series.points[0].price - 11.40).abs() < 1e-6);
        assert!((series.points[0].vol_delta_lots - 100.0).abs() < 1e-6);
        assert!((series.points[0].avg_price.unwrap() - 11.40).abs() < 1e-4);

        // Second point: 09:31, vol_delta_lots == 101, VWAP between 11.40 and 11.401
        assert_eq!(series.points[1].time_hm, "09:31");
        assert!((series.points[1].vol_delta_lots - 101.0).abs() < 1e-6);
        let expected_vwap_1 = (100.0 * 11.40 + 101.0 * 11.401) / 201.0;
        assert!((series.points[1].avg_price.unwrap() - expected_vwap_1).abs() < 1e-4);

        // Last point: 267th point vol_delta_lots == 366
        assert!((series.points[266].vol_delta_lots - 366.0).abs() < 1e-6);
        assert!(series.points[266].avg_price.unwrap() > 11.40);
        assert!(series.points[266].avg_price.unwrap() < series.points[266].price);

        // Index out-of-bounds VWAP falls back to running price average, and missing qt falls back to first price
        let idx_id = SecurityId::new(Market::Sh, "000001");
        let idx_json = r#"{
            "code": 0,
            "data": {
                "sh000001": {
                    "data": {
                        "data": [
                            "0930 3350.00 1000 5000000000.00",
                            "0931 3370.00 2200 11000000000.00"
                        ],
                        "date": "20261126"
                    }
                }
            }
        }"#;
        let idx_series =
            TencentProvider::parse_intraday_json(&idx_id, idx_json, 1_795_680_000).unwrap();
        assert_eq!(idx_series.pre_close, 3350.00);
        assert!((idx_series.points[0].avg_price.unwrap() - 3350.00).abs() < 1e-6);
        assert!((idx_series.points[1].avg_price.unwrap() - 3360.00).abs() < 1e-6);
        assert!((idx_series.points[1].vol_delta_lots - 1200.0).abs() < 1e-6);
    }

    #[test]
    fn malformed_utf8_and_truncated_non_ascii_inputs_never_panic() {
        // Malformed \u escapes with multi-byte CJK chars (would panic on raw byte slicing)
        assert_eq!(unescape_unicode_js(r"\u中文"), r"\u中文");
        assert_eq!(unescape_unicode_js(r"\uD83D\u中文"), r"\uD83D\u中文");
        assert_eq!(unescape_unicode_js(r"测试\u12"), r"测试\u12");
        assert_eq!(unescape_unicode_js(r"\u5e73\u安"), r"平\u安");

        // Truncated / non-ASCII date strings in format_tencent_time
        assert_eq!(format_tencent_time("2026年11月26日 15时00分00秒"), None);
        assert_eq!(format_tencent_time("2026-11-26 中文时间测试"), None);
        assert_eq!(format_tencent_time("中文日期字符串超过十九字节测试"), None);

        // Non-ASCII day in Sina daily kline JSON
        let id = SecurityId::new(Market::Sh, "600519");
        let malformed_sina = r#"[
            {"day":"2026年11月26日","open":"10.00","high":"10.60","low":"9.80","close":"10.40","volume":"1234500"},
            {"day":"2026-11-26","open":"10.40","high":"10.80","low":"10.30","close":"10.75","volume":"2000000"}
        ]"#;
        let parsed = SinaProvider::parse_daily_kline_json(malformed_sina, &id, 100).unwrap();
        assert_eq!(parsed.bars.len(), 1);
        assert_eq!(parsed.bars[0].date, "2026-11-26");

        // Non-ASCII market_time in merge_intraday_bar
        let mut series = parsed;
        series.source = SOURCE_TENCENT.to_string();
        let mut quote = make_quote(id, "贵州茅台", 10.80, SOURCE_TENCENT);
        quote.market_time = Some("2026年11月27日".to_string());
        assert!(!merge_intraday_bar(&mut series, &quote));
    }

    #[test]
    fn offline_and_transport_errors_are_mapped_to_friendly_chinese() {
        let dns_err = sanitize_user_error(
            "transport error: https://web.ifzq.gtimg.cn/appstock/app/fqkline/get: Dns Failed: no such host",
        );
        assert_eq!(dns_err, ERR_NETWORK_OFFLINE);
        assert!(!dns_err.contains("https://"));
        assert!(!dns_err.contains("Dns"));

        let timeout_err = sanitize_user_error("transport error: https://qt.gtimg.cn/q=sh000001: Io Error: timed out");
        assert_eq!(timeout_err, ERR_TIMEOUT);

        let generic_err = sanitize_user_error("HTTP status 502");
        assert_eq!(generic_err, ERR_SERVICE_UNAVAILABLE);

        let combined = combine_dual_error(ERR_NETWORK_OFFLINE, ERR_UNSUPPORTED_INTRADAY);
        assert_eq!(combined, ERR_NETWORK_OFFLINE);
    }
}
