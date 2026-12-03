//! Per-security dual-source aggregation, fallback orchestration, ex-dividend revision detection,
//! and safe intraday partial bar merging.

use super::http::{combine_dual_error, sanitize_user_error, ERR_NO_DATA};
use super::{QuoteProvider, SinaProvider, TencentProvider};
use crate::model::{
    is_valid_iso_date, DailyBar, IntradaySeries, KlinePeriod, KlineSeries, QuoteSnapshot,
    QuoteStatus, SearchCandidate, SecurityId, TradingSession, VolumeUnit,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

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
