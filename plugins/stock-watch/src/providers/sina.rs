//! Fallback HTTPS market data provider backed by Sina Finance
//! (`hq.sinajs.cn`, `money.finance.sina.com.cn`).

use super::http::{
    compute_pct_change, finalize_bars, http_get_bytes, json_f64, parse_finite_f64,
    quote_status_for_session, ERR_NO_DATA, ERR_SERVICE_UNAVAILABLE,
};
use super::{QuoteProvider, SOURCE_SINA};
use crate::model::{
    is_valid_iso_date, AdjustMode, DailyBar, DataFreshness, KlineSeries, QuoteSnapshot,
    QuoteStatus, SearchCandidate, SecurityId, SecurityKind, TradingSession, VolumeUnit,
};
use std::collections::HashMap;

const SINA_QUOTE_BATCH_SIZE: usize = 40;
const SINA_REFERER: &str = "https://finance.sina.com.cn/";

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
