use super::fetch_pool::STOCK_FETCH_MAX_WORKERS;
use super::*;
use crate::model::{
    AdjustMode, DailyBar, DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityKind,
    TradingSession, VolumeUnit,
};
use crate::providers::{SOURCE_SINA, SOURCE_TENCENT};
use chrono::TimeZone;
use chrono_tz::Asia::Shanghai;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::Condvar;
use std::time::{Duration, Instant};

static SVC_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(name: &str) -> PathBuf {
    let seq = SVC_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "pawkit-stock-svc-{name}-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

struct DelayedKlineProvider {
    delays_ms: HashMap<SecurityId, u64>,
    series: HashMap<SecurityId, KlineSeries>,
    quotes: HashMap<SecurityId, QuoteSnapshot>,
    quote_calls: AtomicUsize,
    search_results: Vec<SearchCandidate>,
}

impl QuoteProvider for DelayedKlineProvider {
    fn name(&self) -> &'static str {
        SOURCE_TENCENT
    }

    fn fetch_quotes(
        &self,
        ids: &[SecurityId],
        _now_unix: i64,
        _session: TradingSession,
    ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
        self.quote_calls.fetch_add(1, Ordering::SeqCst);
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
        if let Some(&ms) = self.delays_ms.get(id) {
            thread::sleep(Duration::from_millis(ms));
        }
        self.series
            .get(id)
            .cloned()
            .ok_or_else(|| format!("missing kline for {}", id.canonical()))
    }

    fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
        Ok(self.search_results.clone())
    }
}

struct EmptyProvider;
impl QuoteProvider for EmptyProvider {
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
        _id: &SecurityId,
        _count: usize,
        _now_unix: i64,
    ) -> Result<KlineSeries, String> {
        Err("empty fallback".into())
    }
    fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
        Ok(Vec::new())
    }
}

fn mk_series(id: SecurityId, close: f64, count: usize) -> KlineSeries {
    let bars = (0..count)
        .map(|i| DailyBar {
            date: format!("2026-10-{:02}", (i % 28) + 1),
            open: close - 0.5,
            high: close + 0.5,
            low: close - 1.0,
            close,
            volume: Some(50_000.0),
            volume_unit: VolumeUnit::Lots,
            is_intraday_partial: false,
        })
        .collect();
    KlineSeries {
        id,
        adjust: AdjustMode::Forward,
        source: SOURCE_TENCENT.into(),
        fetched_at_unix: 1000,
        bars,
        request_gen: 0,
        error: None,
    }
}

#[test]
fn out_of_order_kline_race_does_not_corrupt_newer_selection_or_loading() {
    let a = SecurityId::new(Market::Sh, "600519");
    let b = SecurityId::new(Market::Sz, "000001");

    let mut delays = HashMap::new();
    delays.insert(a.clone(), 140); // slow A
    delays.insert(b.clone(), 15); // fast B

    let mut series = HashMap::new();
    series.insert(a.clone(), mk_series(a.clone(), 1550.0, 10));
    series.insert(b.clone(), mk_series(b.clone(), 11.55, 8));

    let primary = Arc::new(DelayedKlineProvider {
        delays_ms: delays,
        series,
        quotes: HashMap::new(),
        quote_calls: AtomicUsize::new(0),
        search_results: Vec::new(),
    });

    let dir = temp_dir("race");
    let cfg = StockWatchConfig {
        enabled: true,
        ..StockWatchConfig::default()
    };
    let svc = StockWatchService::start_with_providers(
        cfg,
        primary,
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    let gen_a = svc.request_kline(a.clone());
    let gen_b = svc.request_kline(b.clone());
    assert!(gen_b > gen_a);

    // Wait until B completes (before A finishes)
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let snap = svc.snapshot();
        if snap.klines.contains_key(&b) && snap.kline_loading.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let mid = svc.snapshot();
    assert_eq!(mid.klines[&b].bars[0].close, 11.55);
    assert_eq!(mid.klines[&b].request_gen, gen_b);
    assert_eq!(mid.kline_loading, None);

    // Wait until slow A also finishes
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let snap = svc.snapshot();
        if snap.klines.contains_key(&a) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let final_snap = svc.snapshot();
    // A is cached cleanly, B is untouched, loading remains None
    assert_eq!(final_snap.klines[&a].bars[0].close, 1550.0);
    assert_eq!(final_snap.klines[&a].request_gen, gen_a);
    assert_eq!(final_snap.klines[&b].bars[0].close, 11.55);
    assert_eq!(final_snap.klines[&b].request_gen, gen_b);
    assert_eq!(final_snap.kline_loading, None);

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn post_close_calibration_runs_once_and_disabling_stops_fetching() {
    let sh = SecurityId::new(Market::Sh, "000001");
    let mut quotes = HashMap::new();
    quotes.insert(
        sh.clone(),
        QuoteSnapshot {
            id: sh.clone(),
            name: "上证指数".into(),
            kind: SecurityKind::Index,
            price: Some(3367.99),
            pre_close: Some(3346.01),
            open: Some(3351.20),
            high: Some(3372.10),
            low: Some(3345.00),
            pct_change: Some(0.66),
            volume_lots: Some(450_000_000.0),
            amount_yuan: Some(512_340_000_000.0),
            market_time: Some("2026-11-26 15:00:00".into()),
            fetched_at_unix: 1000,
            source: SOURCE_TENCENT.into(),
            delayed: false,
            session: TradingSession::Closed,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Closed,
            error: None,
        },
    );

    let primary = Arc::new(DelayedKlineProvider {
        delays_ms: HashMap::new(),
        series: HashMap::new(),
        quotes,
        quote_calls: AtomicUsize::new(0),
        search_results: vec![SearchCandidate {
            id: SecurityId::new(Market::Sz, "000001"),
            name: "平安银行".into(),
            kind: SecurityKind::Stock,
        }],
    });

    let dir = temp_dir("postclose");
    let mut cfg = StockWatchConfig {
        enabled: true,
        watchlist: vec![SecurityId::new(Market::Sz, "000001")],
        ..StockWatchConfig::default()
    };
    let svc = StockWatchService::start_with_providers(
        cfg.clone(),
        primary.clone(),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    // 2026-11-26 15:10:00 Shanghai (Closed)
    let closed_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 26, 15, 10, 0)
        .single()
        .unwrap()
        .timestamp();
    svc.set_visibility(true, false, closed_ts);

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if primary.quote_calls.load(Ordering::SeqCst) >= 1
            && !svc.snapshot().refreshing
            && svc.snapshot().quotes.contains_key(&sh)
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(primary.quote_calls.load(Ordering::SeqCst), 1);

    // Verify search combines local + remote
    svc.request_search("000001".into());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !svc.snapshot().search_loading {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let search_snap = svc.snapshot();
    assert!(search_snap
        .search_results
        .iter()
        .any(|c| c.id == SecurityId::new(Market::Sz, "000001") && c.name == "平安银行"));

    // Disable config -> watchlist preserved in config, further manual refresh ignored
    cfg.enabled = false;
    svc.update_config(cfg.clone());
    let calls_before = primary.quote_calls.load(Ordering::SeqCst);
    svc.request_refresh();
    thread::sleep(Duration::from_millis(60));
    assert_eq!(primary.quote_calls.load(Ordering::SeqCst), calls_before);
    assert_eq!(cfg.watchlist.len(), 1);

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn late_kline_never_clears_newer_active_loading_and_replaces_ex_dividend_window() {
    let a = SecurityId::new(Market::Sh, "600519");
    let b = SecurityId::new(Market::Sz, "000001");

    // Pre-seed cache for A with pre-ex-dividend price 1550.0
    let dir = temp_dir("exdiv-loading");
    let cache = StockCache::new(dir.clone());
    let old_a = mk_series(a.clone(), 1550.0, 5);
    cache.save_kline(&old_a).unwrap();

    // Provider returns post-ex-dividend price 775.0 for A (fast) and slow B
    let mut delays = HashMap::new();
    delays.insert(a.clone(), 80);
    delays.insert(b.clone(), 240);

    let mut series = HashMap::new();
    series.insert(a.clone(), mk_series(a.clone(), 775.0, 5));
    series.insert(b.clone(), mk_series(b.clone(), 11.55, 5));

    let primary = Arc::new(DelayedKlineProvider {
        delays_ms: delays,
        series,
        quotes: HashMap::new(),
        quote_calls: AtomicUsize::new(0),
        search_results: Vec::new(),
    });

    let svc = StockWatchService::start_with_providers(
        StockWatchConfig {
            enabled: true,
            ..StockWatchConfig::default()
        },
        primary,
        Arc::new(EmptyProvider),
        cache,
        || {},
    );

    let gen_a = svc.request_kline(a.clone());
    // Cached pre-ex-dividend bar is published asynchronously by background worker before network reply
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if svc.snapshot().klines.contains_key(&a) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(svc.snapshot().klines[&a].bars[0].close, 1550.0);

    let gen_b = svc.request_kline(b.clone());
    // Wait until A's response arrives while B is still loading
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let snap = svc.snapshot();
        if snap.klines.get(&a).is_some_and(|s| (s.bars[0].close - 775.0).abs() < 1e-6) {
            // Full window replaced with post-ex-dividend prices AND B's loading indicator is preserved!
            assert_eq!(snap.kline_loading, Some((b.clone(), gen_b)));
            assert_eq!(snap.klines[&a].request_gen, gen_a);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(svc.snapshot().klines[&a].bars[0].close, 775.0);

    // Wait for B to complete
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if svc.snapshot().kline_loading.is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(svc.snapshot().klines[&b].bars[0].close, 11.55);

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn provider_failure_preserves_last_valid_quote_as_stale() {
    struct FailingProvider;
    impl QuoteProvider for FailingProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
        }
        fn fetch_quotes(
            &self,
            _ids: &[SecurityId],
            _now_unix: i64,
            _session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            Err("network timeout".into())
        }
        fn fetch_daily_kline(
            &self,
            _id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Err("network timeout".into())
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Err("network timeout".into())
        }
    }

    let dir = temp_dir("stale");
    let cache = StockCache::new(dir.clone());
    let sh = SecurityId::new(Market::Sh, "000001");
    let mut initial = HashMap::new();
    initial.insert(
        sh.clone(),
        QuoteSnapshot {
            id: sh.clone(),
            name: "上证指数".into(),
            kind: SecurityKind::Index,
            price: Some(3367.99),
            pre_close: Some(3346.01),
            open: Some(3351.20),
            high: Some(3372.10),
            low: Some(3345.00),
            pct_change: Some(0.66),
            volume_lots: Some(450_000_000.0),
            amount_yuan: Some(512_340_000_000.0),
            market_time: Some("2026-11-26 14:55:00".into()),
            fetched_at_unix: 1000,
            source: SOURCE_TENCENT.into(),
            delayed: false,
            session: TradingSession::Afternoon,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        },
    );
    cache.save_quotes(&initial).unwrap();

    let svc = StockWatchService::start_with_providers(
        StockWatchConfig {
            enabled: true,
            ..StockWatchConfig::default()
        },
        Arc::new(FailingProvider),
        Arc::new(EmptyProvider),
        cache,
        || {},
    );

    let afternoon_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 26, 14, 0, 0)
        .single()
        .unwrap()
        .timestamp();
    svc.set_visibility(true, false, afternoon_ts);

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let snap = svc.snapshot();
        if snap.quotes.get(&sh).is_some_and(|q| q.freshness == DataFreshness::Stale) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let snap = svc.snapshot();
    let q = &snap.quotes[&sh];
    assert_eq!(q.freshness, DataFreshness::Stale);
    assert_eq!(q.price, Some(3367.99));
    assert_eq!(q.market_time.as_deref(), Some("2026-11-26 14:55:00"));

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn period_kline_intraday_and_auto_sparklines_work_without_closed_spam() {
    use crate::model::IntradayPoint;

    struct MultiFeatureProvider {
        intraday_calls: AtomicUsize,
    }

    impl QuoteProvider for MultiFeatureProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
        }
        fn fetch_quotes(
            &self,
            ids: &[SecurityId],
            now_unix: i64,
            session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            let mut map = HashMap::new();
            for id in ids {
                map.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id: id.clone(),
                        name: "测试股".into(),
                        kind: id.inferred_kind(),
                        price: Some(11.55),
                        pre_close: Some(11.40),
                        open: Some(11.45),
                        high: Some(11.60),
                        low: Some(11.35),
                        pct_change: Some(1.32),
                        volume_lots: Some(100_000.0),
                        amount_yuan: Some(115_500_000.0),
                        market_time: Some("2026-11-26 15:00:00".into()),
                        fetched_at_unix: now_unix,
                        source: SOURCE_TENCENT.into(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Closed,
                        error: None,
                    },
                );
            }
            Ok(map)
        }
        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Ok(mk_series(id.clone(), 11.55, 5))
        }
        fn fetch_kline_period(
            &self,
            id: &SecurityId,
            period: KlinePeriod,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            let close = match period {
                KlinePeriod::Day => 11.55,
                KlinePeriod::Week => 11.60,
                KlinePeriod::Month => 11.80,
            };
            Ok(mk_series(id.clone(), close, 4))
        }
        fn fetch_intraday(
            &self,
            id: &SecurityId,
            now_unix: i64,
        ) -> Result<IntradaySeries, String> {
            self.intraday_calls.fetch_add(1, Ordering::SeqCst);
            Ok(IntradaySeries {
                id: id.clone(),
                date: "2026-11-26".into(),
                pre_close: 11.40,
                points: vec![
                    IntradayPoint {
                        time_hm: "09:30".into(),
                        price: 11.45,
                        avg_price: Some(11.45),
                        vol_delta_lots: 100.0,
                    },
                    IntradayPoint {
                        time_hm: "09:31".into(),
                        price: 11.55,
                        avg_price: Some(11.50),
                        vol_delta_lots: 120.0,
                    },
                ],
                source: SOURCE_TENCENT.into(),
                fetched_at_unix: now_unix,
                request_gen: 0,
                error: None,
            })
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let dir = temp_dir("multi");
    let stock = SecurityId::new(Market::Sz, "000001");
    let primary = Arc::new(MultiFeatureProvider {
        intraday_calls: AtomicUsize::new(0),
    });
    let svc = StockWatchService::start_with_providers(
        StockWatchConfig {
            enabled: true,
            watchlist: vec![stock.clone()],
            ..StockWatchConfig::default()
        },
        primary.clone(),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    // 1. Multi-period K-lines (Week & Month)
    let _g_week = svc.request_kline_period(stock.clone(), KlinePeriod::Week);
    let _g_month = svc.request_kline_period(stock.clone(), KlinePeriod::Month);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let snap = svc.snapshot();
        if snap.period_klines.contains_key(&(stock.clone(), KlinePeriod::Week))
            && snap.period_klines.contains_key(&(stock.clone(), KlinePeriod::Month))
            && snap.kline_period_loading.is_none()
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let snap = svc.snapshot();
    assert_eq!(snap.period_klines[&(stock.clone(), KlinePeriod::Week)].bars[0].close, 11.60);
    assert_eq!(snap.period_klines[&(stock.clone(), KlinePeriod::Month)].bars[0].close, 11.80);

    // 2. Automatic watchlist sparklines when panel becomes visible (Closed session)
    let closed_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 26, 15, 10, 0)
        .single()
        .unwrap()
        .timestamp();
    svc.set_visibility(true, false, closed_ts);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if svc.snapshot().intraday.contains_key(&stock) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(svc.snapshot().intraday[&stock].points.len(), 2);
    assert_eq!(primary.intraday_calls.load(Ordering::SeqCst), 1);

    // Manual refresh while closed must NOT re-fetch sparklines (no spam)
    svc.request_refresh();
    thread::sleep(Duration::from_millis(80));
    assert_eq!(primary.intraday_calls.load(Ordering::SeqCst), 1);

    // 3. Explicit request_intraday still fetches and clears intraday_loading
    let g_intra = svc.request_intraday(stock.clone());
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let s = svc.snapshot();
        if s.intraday_loading.is_none()
            && s.intraday.get(&stock).is_some_and(|i| i.request_gen == g_intra)
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(svc.snapshot().intraday[&stock].request_gen, g_intra);
    assert_eq!(primary.intraday_calls.load(Ordering::SeqCst), 2);

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn capsule_to_panel_transition_on_weekend_loads_all_watchlist_sparklines() {
    use crate::model::IntradayPoint;

    struct WeekendProvider {
        intraday_calls: Mutex<HashMap<SecurityId, usize>>,
    }

    impl QuoteProvider for WeekendProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
        }
        fn fetch_quotes(
            &self,
            ids: &[SecurityId],
            now_unix: i64,
            session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            let mut map = HashMap::new();
            for id in ids {
                map.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id: id.clone(),
                        name: id.canonical(),
                        kind: id.inferred_kind(),
                        price: Some(44.74),
                        pre_close: Some(41.00),
                        open: Some(41.20),
                        high: Some(45.10),
                        low: Some(41.10),
                        pct_change: Some(9.12),
                        volume_lots: Some(100_000.0),
                        amount_yuan: Some(440_000_000.0),
                        market_time: Some("2026-11-27 15:00:00".into()),
                        fetched_at_unix: now_unix,
                        source: SOURCE_TENCENT.into(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Closed,
                        error: None,
                    },
                );
            }
            Ok(map)
        }
        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Ok(mk_series(id.clone(), 44.74, 5))
        }
        fn fetch_intraday(
            &self,
            id: &SecurityId,
            now_unix: i64,
        ) -> Result<IntradaySeries, String> {
            if let Ok(mut guard) = self.intraday_calls.lock() {
                *guard.entry(id.clone()).or_insert(0) += 1;
            }
            Ok(IntradaySeries {
                id: id.clone(),
                date: "2026-11-27".into(),
                pre_close: 41.0,
                points: vec![
                    IntradayPoint {
                        time_hm: "09:30".into(),
                        price: 41.2,
                        avg_price: Some(41.2),
                        vol_delta_lots: 100.0,
                    },
                    IntradayPoint {
                        time_hm: "15:00".into(),
                        price: 44.74,
                        avg_price: Some(43.0),
                        vol_delta_lots: 200.0,
                    },
                ],
                source: SOURCE_TENCENT.into(),
                fetched_at_unix: now_unix,
                request_gen: 0,
                error: None,
            })
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let dir = temp_dir("weekend-capsule-to-panel");
    let watchlist = vec![
        SecurityId::new(Market::Sz, "300308"),
        SecurityId::new(Market::Sz, "000636"),
        SecurityId::new(Market::Sh, "601138"),
        SecurityId::new(Market::Sh, "603986"),
    ];
    let primary = Arc::new(WeekendProvider {
        intraday_calls: Mutex::new(HashMap::new()),
    });
    let cfg = StockWatchConfig {
        enabled: true,
        watchlist: watchlist.clone(),
        pinned: Some(SecurityId::new(Market::Sh, "000001")),
        ..StockWatchConfig::default()
    };
    let svc = StockWatchService::start_with_providers(
        cfg.clone(),
        primary.clone(),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    // Saturday 2026-11-28 14:54 Shanghai (Weekend)
    let sat_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 28, 14, 54, 0)
        .single()
        .unwrap()
        .timestamp();

    // Step 1: Collapsed capsule visible first -> calibrates weekend quotes without fetching sparklines
    svc.set_visibility(false, true, sat_ts);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let s = svc.snapshot();
        if !s.refreshing && s.quotes.contains_key(&SecurityId::new(Market::Sh, "000001")) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(svc.snapshot().intraday.is_empty());

    // Step 2: User opens Stock tab (`panel_visible: true, capsule_visible: false`)
    svc.set_visibility(true, false, sat_ts + 2);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let s = svc.snapshot();
        if watchlist.iter().all(|id| s.intraday.get(id).is_some_and(|i| i.points.len() == 2)) {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    let snap = svc.snapshot();
    for id in &watchlist {
        assert_eq!(
            snap.intraday.get(id).map(|s| s.points.len()),
            Some(2),
            "missing sparkline for {}",
            id.canonical()
        );
    }

    // Step 3: Restarting service preloads all 4 sparklines asynchronously from disk cache
    drop(svc);
    let svc2 = StockWatchService::start_with_providers(
        cfg,
        primary,
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let s = svc2.snapshot();
        if watchlist
            .iter()
            .all(|id| s.intraday.get(id).is_some_and(|i| i.points.len() == 2))
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let cached_snap = svc2.snapshot();
    for id in &watchlist {
        assert_eq!(
            cached_snap.intraday.get(id).map(|s| s.points.len()),
            Some(2),
            "cached sparkline not preloaded for {}",
            id.canonical()
        );
    }

    drop(svc2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transient_sparkline_failure_retries_on_manual_refresh_without_spamming_loaded() {
    use crate::model::IntradayPoint;

    struct FlakyIntradayProvider {
        fail_sh: AtomicBool,
        calls: Mutex<HashMap<SecurityId, usize>>,
    }

    impl QuoteProvider for FlakyIntradayProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
        }
        fn fetch_quotes(
            &self,
            ids: &[SecurityId],
            now_unix: i64,
            session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            let mut map = HashMap::new();
            for id in ids {
                map.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id: id.clone(),
                        name: id.canonical(),
                        kind: id.inferred_kind(),
                        price: Some(50.0),
                        pre_close: Some(48.0),
                        open: Some(48.5),
                        high: Some(50.5),
                        low: Some(48.2),
                        pct_change: Some(4.17),
                        volume_lots: Some(10_000.0),
                        amount_yuan: Some(50_000_000.0),
                        market_time: Some("2026-11-27 15:00:00".into()),
                        fetched_at_unix: now_unix,
                        source: SOURCE_TENCENT.into(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Closed,
                        error: None,
                    },
                );
            }
            Ok(map)
        }
        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Ok(mk_series(id.clone(), 50.0, 5))
        }
        fn fetch_intraday(
            &self,
            id: &SecurityId,
            now_unix: i64,
        ) -> Result<IntradaySeries, String> {
            if let Ok(mut guard) = self.calls.lock() {
                *guard.entry(id.clone()).or_insert(0) += 1;
            }
            if id.market == Market::Sh && self.fail_sh.load(Ordering::SeqCst) {
                return Err("simulated transient socket reset".into());
            }
            Ok(IntradaySeries {
                id: id.clone(),
                date: "2026-11-27".into(),
                pre_close: 48.0,
                points: vec![
                    IntradayPoint {
                        time_hm: "09:30".into(),
                        price: 48.5,
                        avg_price: Some(48.5),
                        vol_delta_lots: 100.0,
                    },
                    IntradayPoint {
                        time_hm: "15:00".into(),
                        price: 50.0,
                        avg_price: Some(49.2),
                        vol_delta_lots: 150.0,
                    },
                ],
                source: SOURCE_TENCENT.into(),
                fetched_at_unix: now_unix,
                request_gen: 0,
                error: None,
            })
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let dir = temp_dir("flaky-sparkline-retry");
    let sz = SecurityId::new(Market::Sz, "300308");
    let sh = SecurityId::new(Market::Sh, "601138");
    let primary = Arc::new(FlakyIntradayProvider {
        fail_sh: AtomicBool::new(true),
        calls: Mutex::new(HashMap::new()),
    });
    let svc = StockWatchService::start_with_providers(
        StockWatchConfig {
            enabled: true,
            watchlist: vec![sz.clone(), sh.clone()],
            ..StockWatchConfig::default()
        },
        primary.clone(),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    let sat_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 28, 14, 54, 0)
        .single()
        .unwrap()
        .timestamp();
    svc.set_visibility(true, false, sat_ts);

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if svc.snapshot().intraday.contains_key(&sz)
            && primary
                .calls
                .lock()
                .ok()
                .and_then(|m| m.get(&sh).copied())
                .unwrap_or(0)
                >= 2
        {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(svc.snapshot().intraday.contains_key(&sz));
    assert!(!svc.snapshot().intraday.contains_key(&sh));

    // Network recovers -> user clicks Refresh -> missing `sh` loads while loaded `sz` is NOT re-fetched
    primary.fail_sh.store(false, Ordering::SeqCst);
    svc.request_refresh();

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if svc.snapshot().intraday.contains_key(&sh) {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    assert_eq!(svc.snapshot().intraday[&sh].points.len(), 2);
    let sz_calls = primary
        .calls
        .lock()
        .ok()
        .and_then(|m| m.get(&sz).copied())
        .unwrap_or(0);
    assert_eq!(sz_calls, 1, "already-loaded closed stock must not be spammed");

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn holding_only_stock_updates_trigger_quote_and_intraday_refresh() {
    use crate::model::{IntradayPoint, StockHolding};

    struct HoldingRefreshProvider;

    impl QuoteProvider for HoldingRefreshProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
        }
        fn fetch_quotes(
            &self,
            ids: &[SecurityId],
            now_unix: i64,
            session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            let mut map = HashMap::new();
            for id in ids {
                map.insert(
                    id.clone(),
                    QuoteSnapshot {
                        id: id.clone(),
                        name: id.canonical(),
                        kind: id.inferred_kind(),
                        price: Some(225.5),
                        pre_close: Some(220.0),
                        open: Some(221.0),
                        high: Some(227.0),
                        low: Some(219.5),
                        pct_change: Some(2.5),
                        volume_lots: Some(50_000.0),
                        amount_yuan: Some(1_127_500_000.0),
                        market_time: Some("2026-11-27 15:00:00".into()),
                        fetched_at_unix: now_unix,
                        source: SOURCE_TENCENT.into(),
                        delayed: false,
                        session,
                        freshness: DataFreshness::Live,
                        status: QuoteStatus::Closed,
                        error: None,
                    },
                );
            }
            Ok(map)
        }
        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Ok(mk_series(id.clone(), 225.5, 5))
        }
        fn fetch_intraday(
            &self,
            id: &SecurityId,
            now_unix: i64,
        ) -> Result<IntradaySeries, String> {
            Ok(IntradaySeries {
                id: id.clone(),
                date: "2026-11-27".into(),
                pre_close: 220.0,
                points: vec![
                    IntradayPoint {
                        time_hm: "09:30".into(),
                        price: 221.0,
                        avg_price: Some(221.0),
                        vol_delta_lots: 100.0,
                    },
                    IntradayPoint {
                        time_hm: "15:00".into(),
                        price: 225.5,
                        avg_price: Some(223.2),
                        vol_delta_lots: 150.0,
                    },
                ],
                source: SOURCE_TENCENT.into(),
                fetched_at_unix: now_unix,
                request_gen: 0,
                error: None,
            })
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let dir = temp_dir("holding-only-refresh");
    let held = SecurityId::new(Market::Sz, "300750");
    let mut cfg = StockWatchConfig {
        enabled: true,
        ..StockWatchConfig::default()
    };
    let svc = StockWatchService::start_with_providers(
        cfg.clone(),
        Arc::new(HoldingRefreshProvider),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    let sat_ts = Shanghai
        .with_ymd_and_hms(2026, 11, 28, 14, 54, 0)
        .single()
        .unwrap()
        .timestamp();
    svc.set_visibility(true, false, sat_ts);

    let sh_idx = SecurityId::new(Market::Sh, "000001");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let s = svc.snapshot();
        if !s.refreshing && s.quotes.contains_key(&sh_idx) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!svc.snapshot().quotes.contains_key(&held));

    // Adding a held-only stock (not in watchlist) immediately refreshes its quote & intraday series
    assert!(cfg.upsert_holding(StockHolding {
        id: held.clone(),
        shares: 300.0,
        cost_price: 210.5,
    }));
    svc.update_config(cfg);

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let s = svc.snapshot();
        if s.quotes.contains_key(&held)
            && s.intraday
                .get(&held)
                .is_some_and(|i| i.points.len() == 2)
        {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    let final_snap = svc.snapshot();
    assert_eq!(final_snap.quotes[&held].price, Some(225.5));
    assert_eq!(final_snap.intraday[&held].points.len(), 2);

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn drop_is_non_blocking_and_fetch_pool_is_bounded() {
    struct GatedKlineProvider {
        entered: AtomicUsize,
        gate: (Mutex<bool>, Condvar),
    }

    impl QuoteProvider for GatedKlineProvider {
        fn name(&self) -> &'static str {
            SOURCE_TENCENT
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
            _now_unix: i64,
        ) -> Result<KlineSeries, String> {
            self.entered.fetch_add(1, Ordering::SeqCst);
            let (lock, cv) = &self.gate;
            let mut released = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*released {
                released = cv.wait(released).unwrap_or_else(|e| e.into_inner());
            }
            Ok(mk_series(id.clone(), 10.0, 2))
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let dir = temp_dir("bounded-nonblocking-drop");
    let provider = Arc::new(GatedKlineProvider {
        entered: AtomicUsize::new(0),
        gate: (Mutex::new(false), Condvar::new()),
    });
    let svc = StockWatchService::start_with_providers(
        StockWatchConfig {
            enabled: true,
            ..StockWatchConfig::default()
        },
        provider.clone(),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    for i in 0..8 {
        let code = format!("60000{i}");
        svc.request_kline(SecurityId::new(Market::Sh, code));
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if provider.entered.load(Ordering::SeqCst) >= STOCK_FETCH_MAX_WORKERS {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(provider.entered.load(Ordering::SeqCst), STOCK_FETCH_MAX_WORKERS);
    assert!(svc.shared.fetch_pool.active_workers() <= STOCK_FETCH_MAX_WORKERS);

    // Drop must return immediately without waiting for blocked background fetch tasks.
    let drop_start = Instant::now();
    drop(svc);
    assert!(
        drop_start.elapsed() < Duration::from_millis(250),
        "StockWatchService::drop must not block the caller thread"
    );

    // Release blocked tasks so worker threads terminate cleanly.
    {
        let (lock, cv) = &provider.gate;
        let mut released = lock.lock().unwrap_or_else(|e| e.into_inner());
        *released = true;
        cv.notify_all();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn update_config_prunes_stale_entries_and_caps_cached_maps() {
    let dir = temp_dir("prune-and-cap");
    let keep_id = SecurityId::new(Market::Sh, "600519");
    let remove_id = SecurityId::new(Market::Sz, "000001");
    let selected_id = SecurityId::new(Market::Sz, "300750");
    let default_idx = SecurityId::new(Market::Sh, "000001");

    let cfg = StockWatchConfig {
        enabled: true,
        watchlist: vec![keep_id.clone(), remove_id.clone()],
        ..StockWatchConfig::default()
    };
    let svc = StockWatchService::start_with_providers(
        cfg.clone(),
        Arc::new(EmptyProvider),
        Arc::new(EmptyProvider),
        StockCache::new(dir.clone()),
        || {},
    );

    svc.shared.set_selected_security(&selected_id);
    // Seed > 64 entries across snapshot & timestamp maps
    svc.shared.mutate_snapshot(|snap| {
        for i in 0..80u32 {
            let id = SecurityId::new(Market::Sh, format!("60{:04}", i));
            let mut filler = mk_series(id.clone(), 10.0, 2);
            filler.fetched_at_unix = i as i64;
            snap.klines.insert(id.clone(), filler.clone());
            snap.period_klines
                .insert((id.clone(), KlinePeriod::Day), filler);
            snap.intraday.insert(
                id.clone(),
                IntradaySeries {
                    id: id.clone(),
                    date: "2026-11-26".into(),
                    pre_close: 10.0,
                    points: Vec::new(),
                    source: SOURCE_TENCENT.into(),
                    fetched_at_unix: i as i64,
                    request_gen: 1,
                    error: None,
                },
            );
        }
        for id in [&keep_id, &remove_id, &selected_id, &default_idx] {
            let mut active = mk_series(id.clone(), 20.0, 2);
            active.fetched_at_unix = 1000;
            snap.klines.insert(id.clone(), active.clone());
            snap.period_klines
                .insert((id.clone(), KlinePeriod::Day), active);
        }
    });

    let capped = svc.snapshot();
    assert!(capped.klines.len() <= MAX_CACHED_MAP_ENTRIES);
    assert!(capped.period_klines.len() <= MAX_CACHED_MAP_ENTRIES);
    assert!(capped.intraday.len() <= MAX_CACHED_MAP_ENTRIES);

    if let Ok(mut m) = svc.shared.last_intraday_merge.lock() {
        m.insert(keep_id.clone(), 100);
        m.insert(remove_id.clone(), 100);
    }
    if let Ok(mut m) = svc.shared.last_intraday_fetch.lock() {
        m.insert(keep_id.clone(), 100);
        m.insert(remove_id.clone(), 100);
    }
    if let Ok(mut m) = svc.shared.last_intraday_fail.lock() {
        m.insert(keep_id.clone(), 100);
        m.insert(remove_id.clone(), 100);
    }

    // Remove `remove_id` from watchlist and update config
    let next_cfg = StockWatchConfig {
        enabled: true,
        watchlist: vec![keep_id.clone()],
        ..StockWatchConfig::default()
    };
    svc.update_config(next_cfg);

    let pruned = svc.snapshot();
    assert!(pruned.klines.contains_key(&keep_id));
    assert!(pruned.klines.contains_key(&selected_id));
    assert!(pruned.klines.contains_key(&default_idx));
    assert!(!pruned.klines.contains_key(&remove_id));
    assert!(!pruned.period_klines.contains_key(&(remove_id.clone(), KlinePeriod::Day)));
    assert!(!svc.shared.last_intraday_merge.lock().unwrap().contains_key(&remove_id));
    assert!(!svc.shared.last_intraday_fetch.lock().unwrap().contains_key(&remove_id));
    assert!(!svc.shared.last_intraday_fail.lock().unwrap().contains_key(&remove_id));
    assert!(svc.shared.last_intraday_merge.lock().unwrap().contains_key(&keep_id));

    drop(svc);
    let _ = std::fs::remove_dir_all(&dir);
}
