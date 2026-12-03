//! HTTPS quote, daily K-line and search providers (Tencent primary + Sina fallback)
//! and per-security dual-source aggregation.

mod aggregator;
mod http;
mod sina;
mod tencent;
#[cfg(test)]
mod tests;

pub use aggregator::{detect_ex_dividend_revision, merge_intraday_bar, DualSourceAggregator};
pub use sina::SinaProvider;
pub use tencent::{unescape_unicode_js, TencentProvider};

use crate::model::{
    IntradaySeries, KlinePeriod, KlineSeries, QuoteSnapshot, SearchCandidate, SecurityId,
    TradingSession,
};
use http::{ERR_UNSUPPORTED_INTRADAY, ERR_UNSUPPORTED_PERIOD};
use std::collections::HashMap;

pub const SOURCE_TENCENT: &str = "腾讯行情";
pub const SOURCE_SINA: &str = "新浪行情";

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
