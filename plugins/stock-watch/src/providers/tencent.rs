//! Primary HTTPS market data provider backed by Tencent Finance
//! (`qt.gtimg.cn`, `web.ifzq.gtimg.cn`, `smartbox.gtimg.cn`).

use super::http::{
    compute_pct_change, finalize_bars, http_get_bytes, json_f64, parse_finite_f64,
    quote_status_for_session, url_encode_query, ERR_NO_DATA, ERR_SERVICE_UNAVAILABLE,
};
use super::{QuoteProvider, SOURCE_TENCENT};
use crate::model::{
    is_valid_iso_date, AdjustMode, DailyBar, DataFreshness, IntradayPoint, IntradaySeries,
    KlinePeriod, KlineSeries, Market, QuoteSnapshot, QuoteStatus, SearchCandidate, SecurityId,
    SecurityKind, TradingSession, VolumeUnit,
};
use std::collections::{HashMap, HashSet};

const TENCENT_QUOTE_BATCH_SIZE: usize = 40;

pub(super) fn format_tencent_time(raw: &str) -> Option<String> {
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
