//! Built-in Pawkit plugin: China A-share & headline index quotes, daily K-line,
//! trading-session clock, atomic local cache, and background watch service.

pub mod cache;
pub mod clock;
pub mod model;
pub mod providers;
pub mod service;

pub use cache::{StockCache, DEFAULT_MAX_CACHE_BYTES};
pub use clock::{
    classify_session, has_holiday_calendar_for_year, is_cn_market_holiday, poll_interval_secs,
    shanghai_date,
};
pub use model::{
    default_index_ids, default_indices, AdjustMode, BatchPasteEntry, DailyBar, DataFreshness,
    IntradayPoint, IntradaySeries, KlinePeriod, KlineSeries, Market, QuoteSnapshot, QuoteStatus,
    SearchCandidate, SecurityId, SecurityKind, StockColorScheme, StockHolding, StockStateSnapshot,
    StockWatchConfig, TradingSession, VolumeUnit, DEFAULT_INDICES,
};
pub use providers::{
    detect_ex_dividend_revision, merge_intraday_bar, unescape_unicode_js, DualSourceAggregator,
    QuoteProvider, SinaProvider, TencentProvider, SOURCE_SINA, SOURCE_TENCENT,
};
pub use service::StockWatchService;

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "stock-watch".into(),
        name: "自选行情".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "沪深三大指数与自选股行情快照、60 日 K 线、交易时段时钟与胶囊固定".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::Info,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: false,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "股票".into(),
            "自选".into(),
            "行情".into(),
            "指数".into(),
            "日 K".into(),
            "kline".into(),
            "stock".into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_meta_matches_spec() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "stock-watch");
        assert_eq!(meta.name, "自选行情");
        assert!(!meta.default_enabled);
        assert!(meta.has_panel && meta.has_capsule && meta.has_settings);
        assert_eq!(meta.category, pawkit_core::PluginCategory::Info);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        for kw in ["股票", "自选", "行情", "指数", "日 K", "kline", "stock"] {
            assert!(
                meta.keywords.iter().any(|k| k == kw),
                "missing keyword {kw}"
            );
        }
    }
}
