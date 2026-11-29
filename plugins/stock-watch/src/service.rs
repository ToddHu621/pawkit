//! Background worker service for `stock-watch`: adaptive trading-clock polling,
//! request coalescing, generation-guarded K-line fetches, dual-stage search, and versioned snapshots.

use crate::cache::StockCache;
use crate::clock::{classify_session, poll_interval_secs, shanghai_date};
use crate::model::{
    DataFreshness, IntradaySeries, KlinePeriod, KlineSeries, QuoteSnapshot, QuoteStatus,
    SearchCandidate, SecurityId, StockStateSnapshot, StockWatchConfig, TradingSession,
};
use crate::providers::{merge_intraday_bar, DualSourceAggregator, QuoteProvider};
use chrono::NaiveDate;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEFAULT_KLINE_COUNT: usize = 60;
const MAX_BACKOFF_SECS: u64 = 300;
const INTRADAY_KLINE_MERGE_MIN_INTERVAL_SECS: i64 = 60;
const INTRADAY_SPARKLINE_REFRESH_SECS: i64 = 60;
const FAILED_SPARKLINE_RETRY_SECS: i64 = 15;
const MAX_AUTO_SPARKLINES: usize = 50;
const SPARKLINE_CONCURRENCY: usize = 4;
const STOCK_FETCH_MAX_WORKERS: usize = 4;
const STOCK_FETCH_MAX_QUEUED: usize = 64;
const STOCK_FETCH_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_CACHED_MAP_ENTRIES: usize = 64;

type FetchTask = Box<dyn FnOnce() + Send + 'static>;

struct FetchPoolState {
    queue: VecDeque<FetchTask>,
    workers: usize,
    idle_workers: usize,
    closed: bool,
}

/// Per-service bounded background worker pool for on-demand quote, K-line, intraday, and search fetches.
struct BoundedFetchPool {
    state: Mutex<FetchPoolState>,
    cv: Condvar,
}

struct WorkerPanicGuard {
    pool: Arc<BoundedFetchPool>,
    armed: bool,
}

impl Drop for WorkerPanicGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut guard = self.pool.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.workers = guard.workers.saturating_sub(1);
        }
    }
}

impl BoundedFetchPool {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FetchPoolState {
                queue: VecDeque::new(),
                workers: 0,
                idle_workers: 0,
                closed: false,
            }),
            cv: Condvar::new(),
        })
    }

    fn submit(self: &Arc<Self>, task: impl FnOnce() + Send + 'static) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed || guard.queue.len() >= STOCK_FETCH_MAX_QUEUED {
            return false;
        }
        guard.queue.push_back(Box::new(task));
        if guard.idle_workers > 0 {
            self.cv.notify_one();
        }
        let need_spawn =
            guard.queue.len() > guard.idle_workers && guard.workers < STOCK_FETCH_MAX_WORKERS;
        if need_spawn {
            guard.workers += 1;
            let pool = Arc::clone(self);
            if thread::Builder::new()
                .name("pawkit-stock-fetch".into())
                .spawn(move || pool.worker_run())
                .is_err()
            {
                guard.workers = guard.workers.saturating_sub(1);
                if guard.workers == 0 {
                    guard.queue.pop_back();
                    return false;
                }
            }
        }
        true
    }

    fn close(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.closed = true;
        guard.queue.clear();
        self.cv.notify_all();
    }

    #[cfg(test)]
    fn active_workers(&self) -> usize {
        self.state
            .lock()
            .map(|g| g.workers)
            .unwrap_or(0)
    }

    fn worker_run(self: Arc<Self>) {
        let mut panic_guard = WorkerPanicGuard {
            pool: Arc::clone(&self),
            armed: true,
        };
        loop {
            let task = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if guard.closed {
                        guard.workers = guard.workers.saturating_sub(1);
                        panic_guard.armed = false;
                        return;
                    }
                    if let Some(job) = guard.queue.pop_front() {
                        break job;
                    }
                    guard.idle_workers += 1;
                    let (next_guard, wait_res) = self
                        .cv
                        .wait_timeout(guard, STOCK_FETCH_IDLE_TIMEOUT)
                        .unwrap_or_else(|e| e.into_inner());
                    guard = next_guard;
                    guard.idle_workers = guard.idle_workers.saturating_sub(1);
                    if guard.closed {
                        guard.workers = guard.workers.saturating_sub(1);
                        panic_guard.armed = false;
                        return;
                    }
                    if let Some(job) = guard.queue.pop_front() {
                        break job;
                    }
                    if wait_res.timed_out() {
                        guard.workers = guard.workers.saturating_sub(1);
                        panic_guard.armed = false;
                        return;
                    }
                }
            };
            task();
        }
    }
}

enum ServiceCmd {
    UpdateConfig(StockWatchConfig),
    SetVisibility {
        panel_visible: bool,
        capsule_visible: bool,
        now_unix: i64,
    },
    RefreshNow,
    RefreshCompleted {
        had_error: bool,
        calibrated_date: Option<NaiveDate>,
    },
    SparklinesCompleted,
    Shutdown,
}

struct SharedRuntime {
    snapshot: Mutex<Arc<StockStateSnapshot>>,
    enabled: AtomicBool,
    shutdown: AtomicBool,
    kline_gen: AtomicU64,
    intraday_gen: AtomicU64,
    search_gen: AtomicU64,
    refresh_in_flight: AtomicBool,
    refresh_pending: AtomicBool,
    sparkline_in_flight: AtomicBool,
    sparkline_pending: AtomicBool,
    sparkline_force_pending: AtomicBool,
    last_intraday_merge: Mutex<HashMap<SecurityId, i64>>,
    last_intraday_fetch: Mutex<HashMap<SecurityId, i64>>,
    last_intraday_fail: Mutex<HashMap<SecurityId, i64>>,
    selected_security: Mutex<Option<SecurityId>>,
    aggregator: DualSourceAggregator,
    cache: StockCache,
    fetch_pool: Arc<BoundedFetchPool>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn cap_map_by_ts<K, V, F>(
    map: &mut HashMap<K, V>,
    max_len: usize,
    protected: impl Fn(&K) -> bool,
    ts_of: F,
) where
    K: Clone + Eq + std::hash::Hash,
    F: Fn(&V) -> i64,
{
    if map.len() <= max_len {
        return;
    }
    let excess = map.len() - max_len;
    let mut entries: Vec<(bool, i64, K)> = map
        .iter()
        .map(|(k, v)| (protected(k), ts_of(v), k.clone()))
        .collect();
    entries.sort_by_key(|(is_prot, ts, _)| (*is_prot, *ts));
    for (_, _, key) in entries.into_iter().take(excess) {
        map.remove(&key);
    }
}

fn cap_snapshot_maps(snap: &mut StockStateSnapshot, selected: Option<&SecurityId>) {
    if snap.quotes.len() <= MAX_CACHED_MAP_ENTRIES
        && snap.klines.len() <= MAX_CACHED_MAP_ENTRIES
        && snap.period_klines.len() <= MAX_CACHED_MAP_ENTRIES
        && snap.intraday.len() <= MAX_CACHED_MAP_ENTRIES
    {
        return;
    }
    let defaults: HashSet<SecurityId> = crate::model::default_index_ids().into_iter().collect();
    let kline_loading_id = snap.kline_loading.as_ref().map(|(id, _)| id.clone());
    let period_loading_id = snap.kline_period_loading.as_ref().map(|(id, _, _)| id.clone());
    let intraday_loading_id = snap.intraday_loading.as_ref().map(|(id, _)| id.clone());
    let is_protected = |id: &SecurityId| {
        defaults.contains(id)
            || selected == Some(id)
            || kline_loading_id.as_ref() == Some(id)
            || period_loading_id.as_ref() == Some(id)
            || intraday_loading_id.as_ref() == Some(id)
    };
    cap_map_by_ts(
        &mut snap.quotes,
        MAX_CACHED_MAP_ENTRIES,
        &is_protected,
        |q| q.fetched_at_unix,
    );
    cap_map_by_ts(
        &mut snap.klines,
        MAX_CACHED_MAP_ENTRIES,
        &is_protected,
        |s| s.fetched_at_unix,
    );
    cap_map_by_ts(
        &mut snap.period_klines,
        MAX_CACHED_MAP_ENTRIES,
        |(id, _)| is_protected(id),
        |s| s.fetched_at_unix,
    );
    cap_map_by_ts(
        &mut snap.intraday,
        MAX_CACHED_MAP_ENTRIES,
        &is_protected,
        |s| s.fetched_at_unix,
    );
}

impl SharedRuntime {
    fn selected_security_cloned(&self) -> Option<SecurityId> {
        self.selected_security
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    fn set_selected_security(&self, id: &SecurityId) {
        if let Ok(mut g) = self.selected_security.lock() {
            *g = Some(id.clone());
        }
    }

    fn mutate_snapshot<F>(&self, f: F)
    where
        F: FnOnce(&mut StockStateSnapshot),
    {
        let selected = self.selected_security_cloned();
        if let Ok(mut guard) = self.snapshot.lock() {
            let mut next = (**guard).clone();
            f(&mut next);
            cap_snapshot_maps(&mut next, selected.as_ref());
            next.version = next.version.saturating_add(1);
            *guard = Arc::new(next);
        }
        (self.wake)();
    }

    fn prune_for_config(&self, config: &StockWatchConfig) {
        let mut keep: HashSet<SecurityId> = crate::model::default_index_ids().into_iter().collect();
        for id in &config.watchlist {
            keep.insert(id.clone());
        }
        for holding in &config.holdings {
            keep.insert(holding.id.clone());
        }
        if let Some(pinned) = &config.pinned {
            keep.insert(pinned.clone());
        }
        let selected = self.selected_security_cloned();
        if let Some(sel) = &selected {
            keep.insert(sel.clone());
        }
        {
            let snap = self.snapshot_arc();
            if let Some((id, _)) = &snap.kline_loading {
                keep.insert(id.clone());
            }
            if let Some((id, _, _)) = &snap.kline_period_loading {
                keep.insert(id.clone());
            }
            if let Some((id, _)) = &snap.intraday_loading {
                keep.insert(id.clone());
            }
        }

        let prune_ts_map = |m: &Mutex<HashMap<SecurityId, i64>>| {
            if let Ok(mut guard) = m.lock() {
                guard.retain(|id, _| keep.contains(id));
                cap_map_by_ts(
                    &mut guard,
                    MAX_CACHED_MAP_ENTRIES,
                    |id| selected.as_ref() == Some(id),
                    |ts| *ts,
                );
            }
        };
        prune_ts_map(&self.last_intraday_merge);
        prune_ts_map(&self.last_intraday_fetch);
        prune_ts_map(&self.last_intraday_fail);

        let needs_snap_prune = {
            let snap = self.snapshot_arc();
            snap.quotes.len() > MAX_CACHED_MAP_ENTRIES
                || snap.klines.len() > MAX_CACHED_MAP_ENTRIES
                || snap.period_klines.len() > MAX_CACHED_MAP_ENTRIES
                || snap.intraday.len() > MAX_CACHED_MAP_ENTRIES
                || snap.quotes.keys().any(|id| !keep.contains(id))
                || snap.klines.keys().any(|id| !keep.contains(id))
                || snap.period_klines.keys().any(|(id, _)| !keep.contains(id))
                || snap.intraday.keys().any(|id| !keep.contains(id))
        };
        if needs_snap_prune {
            self.mutate_snapshot(|snap| {
                snap.quotes.retain(|id, _| keep.contains(id));
                snap.klines.retain(|id, _| keep.contains(id));
                snap.period_klines.retain(|(id, _), _| keep.contains(id));
                snap.intraday.retain(|id, _| keep.contains(id));
            });
        }
    }

    fn snapshot_arc(&self) -> Arc<StockStateSnapshot> {
        self.snapshot
            .lock()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(StockStateSnapshot::default()))
    }
}

/// Asynchronous background service managing stock quotes, daily K-lines, and security search.
pub struct StockWatchService {
    tx: Sender<ServiceCmd>,
    shared: Arc<SharedRuntime>,
    worker: Option<JoinHandle<()>>,
}

impl StockWatchService {
    /// Starts the live service backed by Tencent (primary) + Sina (fallback) and the default cache dir.
    pub fn start(
        config: StockWatchConfig,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let agg = DualSourceAggregator::default_live();
        let cache = StockCache::new(StockCache::default_dir());
        Self::start_internal(config, agg, cache, Arc::new(wake))
    }

    /// Starts the service with injected providers and cache directory (used for deterministic offline tests).
    pub fn start_with_providers(
        config: StockWatchConfig,
        primary: Arc<dyn QuoteProvider>,
        fallback: Arc<dyn QuoteProvider>,
        cache: StockCache,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let agg = DualSourceAggregator::new(primary, fallback);
        Self::start_internal(config, agg, cache, Arc::new(wake))
    }

    fn start_internal(
        config: StockWatchConfig,
        aggregator: DualSourceAggregator,
        cache: StockCache,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let initial_now = chrono::Utc::now().timestamp();
        let initial_snap = StockStateSnapshot {
            version: 1,
            session: classify_session(initial_now),
            ..StockStateSnapshot::default()
        };

        let shared = Arc::new(SharedRuntime {
            snapshot: Mutex::new(Arc::new(initial_snap)),
            enabled: AtomicBool::new(config.enabled),
            shutdown: AtomicBool::new(false),
            kline_gen: AtomicU64::new(0),
            intraday_gen: AtomicU64::new(0),
            search_gen: AtomicU64::new(0),
            refresh_in_flight: AtomicBool::new(false),
            refresh_pending: AtomicBool::new(false),
            sparkline_in_flight: AtomicBool::new(false),
            sparkline_pending: AtomicBool::new(false),
            sparkline_force_pending: AtomicBool::new(false),
            last_intraday_merge: Mutex::new(HashMap::new()),
            last_intraday_fetch: Mutex::new(HashMap::new()),
            last_intraday_fail: Mutex::new(HashMap::new()),
            selected_security: Mutex::new(None),
            aggregator,
            cache,
            fetch_pool: BoundedFetchPool::new(),
            wake,
        });

        let (tx, rx) = mpsc::channel::<ServiceCmd>();
        let worker_tx = tx.clone();
        let worker_shared = Arc::clone(&shared);

        let worker = thread::Builder::new()
            .name("pawkit-stock-watch".into())
            .spawn(move || worker_loop(rx, worker_tx, worker_shared, config))
            .ok();

        Self {
            tx,
            shared,
            worker,
        }
    }

    /// Applies updated configuration. Disabling stops periodic fetching immediately without wiping watchlist.
    pub fn update_config(&self, config: StockWatchConfig) {
        let enabled = config.enabled;
        self.shared.enabled.store(enabled, Ordering::SeqCst);
        if !enabled {
            self.shared.refresh_pending.store(false, Ordering::SeqCst);
            self.shared.mutate_snapshot(|snap| {
                snap.refreshing = false;
                snap.kline_loading = None;
                snap.kline_period_loading = None;
                snap.intraday_loading = None;
                snap.search_loading = false;
            });
        }
        self.shared.prune_for_config(&config);
        let _ = self.tx.send(ServiceCmd::UpdateConfig(config));
    }

    /// Updates UI visibility (expanded panel and/or collapsed capsule) and current reference Unix time.
    pub fn set_visibility(&self, panel_visible: bool, capsule_visible: bool, now_unix: i64) {
        let _ = self.tx.send(ServiceCmd::SetVisibility {
            panel_visible,
            capsule_visible,
            now_unix,
        });
    }

    /// Triggers an immediate quote refresh, coalesced with any in-flight refresh.
    pub fn request_refresh(&self) {
        if !self.shared.enabled.load(Ordering::SeqCst) {
            return;
        }
        let _ = self.tx.send(ServiceCmd::RefreshNow);
    }

    /// Requests recent 60 daily K-line bars for `id`, returning the assigned monotonic `request_gen`.
    /// Cached data (if any) is loaded asynchronously on the background fetch worker before network fetch begins.
    /// Out-of-order late responses update `klines[id]` cache if newer, but never clear a newer `kline_loading`.
    pub fn request_kline(&self, id: SecurityId) -> u64 {
        self.request_kline_period(id, KlinePeriod::Day)
    }

    /// Requests recent 60 K-line bars for `(id, period)`, returning the assigned monotonic `request_gen`.
    /// For `KlinePeriod::Day`, disk cache is loaded asynchronously on the background worker and both
    /// `klines[id]` and `period_klines[(id, Day)]` are kept updated for backwards-compatibility.
    pub fn request_kline_period(&self, id: SecurityId, period: KlinePeriod) -> u64 {
        let gen = self.shared.kline_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared.set_selected_security(&id);

        if !self.shared.enabled.load(Ordering::SeqCst) {
            return gen;
        }

        self.shared.mutate_snapshot(|snap| {
            if period == KlinePeriod::Day {
                snap.kline_loading = Some((id.clone(), gen));
            }
            snap.kline_period_loading = Some((id.clone(), period, gen));
        });

        let shared = Arc::clone(&self.shared);
        let req_id = id.clone();
        let submitted = self.shared.fetch_pool.submit(move || {
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }

            if period == KlinePeriod::Day {
                if let Some(series) = shared.cache.load_best_kline(&req_id) {
                    if !shared.shutdown.load(Ordering::SeqCst) {
                        shared.mutate_snapshot(|snap| {
                            snap.klines
                                .entry(req_id.clone())
                                .or_insert_with(|| series.clone());
                            snap.period_klines
                                .entry((req_id.clone(), KlinePeriod::Day))
                                .or_insert(series);
                        });
                    }
                }
            }

            let now_unix = chrono::Utc::now().timestamp();
            let result = shared.aggregator.fetch_kline_period_with_fallback(
                &req_id,
                period,
                DEFAULT_KLINE_COUNT,
                now_unix,
            );

            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }

            match result {
                Ok(mut series) => {
                    series.request_gen = gen;
                    if period == KlinePeriod::Day {
                        let _ = shared.cache.save_kline(&series);
                    }

                    shared.mutate_snapshot(|snap| {
                        if period == KlinePeriod::Day {
                            // Whole-window replacement if newer generation (handles ex-dividend cleanly)
                            let should_update_day = snap
                                .klines
                                .get(&req_id)
                                .is_none_or(|existing| existing.request_gen <= gen);
                            if should_update_day {
                                // Merge active intraday quote if compatible
                                if let Some(q) = snap.quotes.get(&req_id) {
                                    let _ = merge_intraday_bar(&mut series, q);
                                }
                                snap.klines.insert(req_id.clone(), series.clone());
                            }
                        }

                        let key = (req_id.clone(), period);
                        let should_update_period = snap
                            .period_klines
                            .get(&key)
                            .is_none_or(|existing| existing.request_gen <= gen);
                        if should_update_period {
                            snap.period_klines.insert(key, series);
                        }

                        // Guard loading indicators strictly by matching request_gen
                        if snap
                            .kline_loading
                            .as_ref()
                            .is_some_and(|(_, active_gen)| *active_gen == gen)
                        {
                            snap.kline_loading = None;
                        }
                        if snap
                            .kline_period_loading
                            .as_ref()
                            .is_some_and(|(_, _, active_gen)| *active_gen == gen)
                        {
                            snap.kline_period_loading = None;
                        }
                    });
                }
                Err(err) => {
                    shared.mutate_snapshot(|snap| {
                        if period == KlinePeriod::Day {
                            let entry =
                                snap.klines.entry(req_id.clone()).or_insert_with(|| {
                                    KlineSeries {
                                        id: req_id.clone(),
                                        adjust: crate::model::AdjustMode::Unknown,
                                        source: String::new(),
                                        fetched_at_unix: now_unix,
                                        bars: Vec::new(),
                                        request_gen: gen,
                                        error: None,
                                    }
                                });
                            if entry.request_gen <= gen {
                                entry.request_gen = gen;
                                entry.error = Some(err.clone());
                            }
                        }

                        let key = (req_id.clone(), period);
                        let period_entry =
                            snap.period_klines.entry(key).or_insert_with(|| KlineSeries {
                                id: req_id.clone(),
                                adjust: crate::model::AdjustMode::Unknown,
                                source: String::new(),
                                fetched_at_unix: now_unix,
                                bars: Vec::new(),
                                request_gen: gen,
                                error: None,
                            });
                        if period_entry.request_gen <= gen {
                            period_entry.request_gen = gen;
                            period_entry.error = Some(err.clone());
                        }

                        if snap
                            .kline_loading
                            .as_ref()
                            .is_some_and(|(_, active_gen)| *active_gen == gen)
                        {
                            snap.kline_loading = None;
                        }
                        if snap
                            .kline_period_loading
                            .as_ref()
                            .is_some_and(|(_, _, active_gen)| *active_gen == gen)
                        {
                            snap.kline_period_loading = None;
                        }
                    });
                }
            }
        });

        if !submitted {
            self.shared.mutate_snapshot(|snap| {
                if snap
                    .kline_loading
                    .as_ref()
                    .is_some_and(|(_, active_gen)| *active_gen == gen)
                {
                    snap.kline_loading = None;
                }
                if snap
                    .kline_period_loading
                    .as_ref()
                    .is_some_and(|(_, _, active_gen)| *active_gen == gen)
                {
                    snap.kline_period_loading = None;
                }
            });
        }

        gen
    }

    /// Requests the 1-minute intraday series for `id`, returning the assigned monotonic `request_gen`.
    pub fn request_intraday(&self, id: SecurityId) -> u64 {
        let gen = self.shared.intraday_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared.set_selected_security(&id);

        if !self.shared.enabled.load(Ordering::SeqCst) {
            return gen;
        }

        self.shared.mutate_snapshot(|snap| {
            snap.intraday_loading = Some((id.clone(), gen));
        });

        let shared = Arc::clone(&self.shared);
        let req_id = id.clone();
        let submitted = self.shared.fetch_pool.submit(move || {
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            let now_unix = chrono::Utc::now().timestamp();
            let result = shared
                .aggregator
                .fetch_intraday_with_fallback(&req_id, now_unix);

            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }

            match result {
                Ok(mut series) => {
                    series.request_gen = gen;
                    let _ = shared.cache.save_intraday(&series);
                    if let Ok(mut m) = shared.last_intraday_fetch.lock() {
                        m.insert(req_id.clone(), now_unix);
                        cap_map_by_ts(&mut m, MAX_CACHED_MAP_ENTRIES, |id| id == &req_id, |ts| *ts);
                    }
                    if let Ok(mut f) = shared.last_intraday_fail.lock() {
                        f.remove(&req_id);
                    }

                    shared.mutate_snapshot(|snap| {
                        let should_update = snap
                            .intraday
                            .get(&req_id)
                            .is_none_or(|existing| existing.request_gen <= gen);
                        if should_update {
                            snap.intraday.insert(req_id.clone(), series);
                        }
                        if snap
                            .intraday_loading
                            .as_ref()
                            .is_some_and(|(_, active_gen)| *active_gen == gen)
                        {
                            snap.intraday_loading = None;
                        }
                    });
                }
                Err(err) => {
                    shared.mutate_snapshot(|snap| {
                        let entry =
                            snap.intraday.entry(req_id.clone()).or_insert_with(|| {
                                IntradaySeries {
                                    id: req_id.clone(),
                                    date: String::new(),
                                    pre_close: 0.0,
                                    points: Vec::new(),
                                    source: String::new(),
                                    fetched_at_unix: now_unix,
                                    request_gen: gen,
                                    error: None,
                                }
                            });
                        if entry.request_gen <= gen {
                            entry.request_gen = gen;
                            entry.error = Some(err.clone());
                        }
                        if snap
                            .intraday_loading
                            .as_ref()
                            .is_some_and(|(_, active_gen)| *active_gen == gen)
                        {
                            snap.intraday_loading = None;
                        }
                    });
                }
            }
        });

        if !submitted {
            self.shared.mutate_snapshot(|snap| {
                if snap
                    .intraday_loading
                    .as_ref()
                    .is_some_and(|(_, active_gen)| *active_gen == gen)
                {
                    snap.intraday_loading = None;
                }
            });
        }

        gen
    }

    /// Searches securities combining instant local code resolution with async Smartbox lookup.
    pub fn request_search(&self, query: String) {
        let gen = self.shared.search_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let trimmed = query.trim().to_string();

        if trimmed.is_empty() {
            self.shared.mutate_snapshot(|snap| {
                snap.search_query.clear();
                snap.search_results.clear();
                snap.search_loading = false;
            });
            return;
        }

        let local_candidates: Vec<SearchCandidate> =
            SecurityId::resolve_bare_or_prefixed(&trimmed)
                .into_iter()
                .map(|(id, hint, kind)| SearchCandidate {
                    name: hint
                        .map(str::to_string)
                        .unwrap_or_else(|| id.canonical()),
                    id,
                    kind,
                })
                .collect();

        let enabled = self.shared.enabled.load(Ordering::SeqCst);
        self.shared.mutate_snapshot(|snap| {
            snap.search_query = query.clone();
            snap.search_results = local_candidates.clone();
            snap.search_loading = enabled;
        });

        if !enabled {
            return;
        }

        let shared = Arc::clone(&self.shared);
        let submitted = self.shared.fetch_pool.submit(move || {
            if shared.shutdown.load(Ordering::SeqCst)
                || shared.search_gen.load(Ordering::SeqCst) != gen
            {
                return;
            }
            let remote = shared.aggregator.search_securities(&trimmed);
            if shared.shutdown.load(Ordering::SeqCst)
                || shared.search_gen.load(Ordering::SeqCst) != gen
            {
                return;
            }

            // Merge remote + local, preferring remote real Chinese names over local fallback codes
            let mut merged = Vec::new();
            let mut seen = HashSet::new();
            for cand in remote {
                if seen.insert(cand.id.clone()) {
                    merged.push(cand);
                }
            }
            for cand in local_candidates {
                if seen.insert(cand.id.clone()) {
                    merged.push(cand);
                }
            }

            shared.mutate_snapshot(|snap| {
                if shared.search_gen.load(Ordering::SeqCst) == gen {
                    snap.search_results = merged;
                    snap.search_loading = false;
                }
            });
        });

        if !submitted {
            self.shared.mutate_snapshot(|snap| {
                if self.shared.search_gen.load(Ordering::SeqCst) == gen {
                    snap.search_loading = false;
                }
            });
        }
    }

    /// Returns a cloned copy of the latest versioned snapshot.
    pub fn snapshot(&self) -> StockStateSnapshot {
        (*self.shared.snapshot_arc()).clone()
    }

    /// Returns a cheap `Arc` handle to the latest versioned snapshot.
    pub fn snapshot_arc(&self) -> Arc<StockStateSnapshot> {
        self.shared.snapshot_arc()
    }
}

impl Drop for StockWatchService {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.fetch_pool.close();
        let _ = self.tx.send(ServiceCmd::Shutdown);
        // Never block the caller (which may be the UI thread toggling stock-watch off)
        // with synchronous handle.join(); the worker and bounded fetch pool exit promptly.
        let _ = self.worker.take();
    }
}

struct ClockRef {
    base_unix: i64,
    base_instant: Instant,
}

impl ClockRef {
    fn now_unix(&self) -> i64 {
        self.base_unix + self.base_instant.elapsed().as_secs() as i64
    }
}

fn worker_loop(
    rx: mpsc::Receiver<ServiceCmd>,
    tx: Sender<ServiceCmd>,
    shared: Arc<SharedRuntime>,
    mut config: StockWatchConfig,
) {
    // Load cached quotes & intraday sparklines asynchronously on the worker thread at startup,
    // before processing queued commands so subsequent fetches/errors preserve cached baselines.
    if !shared.shutdown.load(Ordering::SeqCst) {
        let cached_quotes = shared.cache.load_quotes();
        let cached_intraday = shared.cache.load_all_intraday();
        if !shared.shutdown.load(Ordering::SeqCst)
            && (!cached_quotes.is_empty() || !cached_intraday.is_empty())
        {
            shared.mutate_snapshot(|snap| {
                for (id, quote) in cached_quotes {
                    snap.quotes.entry(id).or_insert(quote);
                }
                for (id, series) in cached_intraday {
                    snap.intraday.entry(id).or_insert(series);
                }
            });
        }
    }

    let mut panel_visible = false;
    let mut capsule_visible = false;
    let mut clock_ref: Option<ClockRef> = None;
    let mut post_close_calibrated_date: Option<NaiveDate> = None;
    let mut consecutive_errors: u32 = 0;
    let mut last_fetch_at: Option<Instant> = None;

    let current_now = |cr: &Option<ClockRef>| -> i64 {
        cr.as_ref()
            .map(ClockRef::now_unix)
            .unwrap_or_else(|| chrono::Utc::now().timestamp())
    };

    loop {
        if shared.shutdown.load(Ordering::SeqCst) {
            break;
        }
        let now_unix = current_now(&clock_ref);
        let session = classify_session(now_unix);
        let today = shanghai_date(now_unix);
        let post_close_calibrated = today.is_some() && post_close_calibrated_date == today;

        let wait_duration = if !config.enabled {
            Duration::from_secs(60)
        } else if let Some(base_secs) =
            poll_interval_secs(session, panel_visible, capsule_visible, post_close_calibrated)
        {
            let factor = 1u64.checked_shl(consecutive_errors.min(5)).unwrap_or(32);
            let interval_secs = (base_secs.saturating_mul(factor)).min(MAX_BACKOFF_SECS);
            let interval = Duration::from_secs(interval_secs);
            match last_fetch_at {
                None => Duration::from_millis(0),
                Some(prev) => interval.saturating_sub(prev.elapsed()),
            }
        } else {
            // Not currently polling; wake periodically to detect session transitions (e.g. midnight / 09:15)
            Duration::from_secs(30)
        };

        let cmd = if wait_duration.is_zero() {
            match rx.try_recv() {
                Ok(c) => Some(c),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        } else {
            match rx.recv_timeout(wait_duration) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };

        let mut trigger_fetch = false;
        let mut manual_refresh = false;
        let mut force_sparklines = false;
        let mut standalone_sparklines: Option<(i64, TradingSession, bool)> = None;

        match cmd {
            Some(ServiceCmd::Shutdown) => break,
            Some(ServiceCmd::UpdateConfig(next_cfg)) => {
                let became_enabled = !config.enabled && next_cfg.enabled;
                let tracked_changed = config.watchlist != next_cfg.watchlist
                    || config.holdings != next_cfg.holdings
                    || config.pinned != next_cfg.pinned;
                let watchlist_changed = config.watchlist != next_cfg.watchlist
                    || config.holdings != next_cfg.holdings;
                config = next_cfg;
                shared.prune_for_config(&config);
                if config.enabled && (panel_visible || capsule_visible) && (became_enabled || tracked_changed) {
                    consecutive_errors = 0;
                    trigger_fetch = true;
                    if panel_visible && (became_enabled || watchlist_changed) {
                        force_sparklines = true;
                    }
                }
            }
            Some(ServiceCmd::SetVisibility {
                panel_visible: pv,
                capsule_visible: cv,
                now_unix: ts,
            }) => {
                let was_visible = panel_visible || capsule_visible;
                let became_panel_visible = !panel_visible && pv;
                panel_visible = pv;
                capsule_visible = cv;
                if ts > 0 {
                    clock_ref = Some(ClockRef {
                        base_unix: ts,
                        base_instant: Instant::now(),
                    });
                }
                let now_ts = current_now(&clock_ref);
                let new_session = classify_session(now_ts);
                let new_today = shanghai_date(now_ts);

                // Reset post-close calibration if calendar day rolled over or session is trading
                if new_session.is_trading() || post_close_calibrated_date != new_today {
                    if new_session.is_trading() {
                        post_close_calibrated_date = None;
                    }
                }

                shared.mutate_snapshot(|snap| {
                    snap.session = new_session;
                });

                let now_visible = panel_visible || capsule_visible;
                let calibrated = new_today.is_some() && post_close_calibrated_date == new_today;
                if config.enabled
                    && now_visible
                    && !was_visible
                    && (new_session.is_trading()
                        || new_session == TradingSession::MiddayBreak
                        || !calibrated)
                {
                    trigger_fetch = true;
                    if panel_visible {
                        force_sparklines = true;
                    }
                } else if config.enabled && panel_visible && became_panel_visible {
                    // 胶囊常驻已触发过收盘校准（或休市期间再次切入股市页）时，直接补全缺失的分时微图
                    standalone_sparklines = Some((now_ts, new_session, true));
                }
            }
            Some(ServiceCmd::RefreshNow) => {
                if config.enabled {
                    consecutive_errors = 0;
                    manual_refresh = true;
                    force_sparklines = true;
                    trigger_fetch = true;
                }
            }
            Some(ServiceCmd::RefreshCompleted {
                had_error,
                calibrated_date,
            }) => {
                if had_error {
                    consecutive_errors = consecutive_errors.saturating_add(1);
                } else {
                    consecutive_errors = 0;
                }
                if let Some(d) = calibrated_date {
                    post_close_calibrated_date = Some(d);
                }
                if shared.refresh_pending.swap(false, Ordering::SeqCst) && config.enabled {
                    trigger_fetch = true;
                }
            }
            Some(ServiceCmd::SparklinesCompleted) => {
                if shared.sparkline_pending.swap(false, Ordering::SeqCst)
                    && config.enabled
                    && panel_visible
                {
                    let force = shared.sparkline_force_pending.swap(false, Ordering::SeqCst);
                    let now_ts = current_now(&clock_ref);
                    let cur_session = classify_session(now_ts);
                    standalone_sparklines = Some((now_ts, cur_session, force));
                }
            }
            None => {
                // Timer fired
                let now_ts = current_now(&clock_ref);
                let cur_session = classify_session(now_ts);
                let cur_today = shanghai_date(now_ts);
                let calibrated = cur_today.is_some() && post_close_calibrated_date == cur_today;
                if config.enabled
                    && poll_interval_secs(cur_session, panel_visible, capsule_visible, calibrated)
                        .is_some()
                {
                    trigger_fetch = true;
                }
            }
        }

        if let Some((spark_now, spark_session, spark_force)) = standalone_sparklines {
            let candidates: Vec<SecurityId> = config
                .all_user_ids()
                .into_iter()
                .take(MAX_AUTO_SPARKLINES)
                .collect();
            if !candidates.is_empty() {
                spawn_opportunistic_sparklines(
                    Arc::clone(&shared),
                    tx.clone(),
                    candidates,
                    spark_now,
                    spark_session,
                    spark_force,
                );
            }
        }

        if trigger_fetch && config.enabled {
            let ids = if manual_refresh && !panel_visible && !capsule_visible {
                config.tracked_ids(true, true)
            } else {
                config.tracked_ids(panel_visible, capsule_visible)
            };
            if ids.is_empty() {
                continue;
            }

            if shared
                .refresh_in_flight
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                // Coalesce with in-flight refresh
                shared.refresh_pending.store(true, Ordering::SeqCst);
                if force_sparklines && panel_visible {
                    shared.sparkline_pending.store(true, Ordering::SeqCst);
                    shared.sparkline_force_pending.store(true, Ordering::SeqCst);
                }
                continue;
            }

            last_fetch_at = Some(Instant::now());
            let fetch_now = current_now(&clock_ref);
            let fetch_session = classify_session(fetch_now);
            let fetch_today = shanghai_date(fetch_now);

            shared.mutate_snapshot(|snap| {
                snap.refreshing = true;
                snap.session = fetch_session;
            });

            let shared_bg = Arc::clone(&shared);
            let tx_bg = tx.clone();
            let sparkline_candidates: Vec<SecurityId> = if panel_visible || manual_refresh {
                config
                    .all_user_ids()
                    .into_iter()
                    .take(MAX_AUTO_SPARKLINES)
                    .collect()
            } else {
                Vec::new()
            };
            let sparkline_force = force_sparklines;
            let submitted = shared.fetch_pool.submit(move || {
                if shared_bg.shutdown.load(Ordering::SeqCst) {
                    shared_bg.refresh_in_flight.store(false, Ordering::SeqCst);
                    return;
                }
                let (fetched, err) =
                    shared_bg
                        .aggregator
                        .fetch_quotes_merged(&ids, fetch_now, fetch_session);

                let had_error = err.is_some() || fetched.is_empty();
                let calibrated_date = if matches!(
                    fetch_session,
                    TradingSession::Closed
                        | TradingSession::Weekend
                        | TradingSession::Holiday
                        | TradingSession::Unknown
                ) {
                    fetch_today
                } else {
                    None
                };

                if !shared_bg.shutdown.load(Ordering::SeqCst)
                    && shared_bg.enabled.load(Ordering::SeqCst)
                {
                    shared_bg.mutate_snapshot(|snap| {
                        snap.session = fetch_session;
                        snap.refreshing = false;
                        snap.last_error = err.clone();

                        for id in &ids {
                            if let Some(q) = fetched.get(id) {
                                snap.quotes.insert(id.clone(), q.clone());

                                // Update loaded intraday K-line at most once per minute
                                let mut merged_day: Option<KlineSeries> = None;
                                if let Some(series) = snap.klines.get_mut(id) {
                                    let can_merge = shared_bg
                                        .last_intraday_merge
                                        .lock()
                                        .ok()
                                        .is_some_and(|m| {
                                            m.get(id).is_none_or(|last_ts| {
                                                fetch_now - *last_ts
                                                    >= INTRADAY_KLINE_MERGE_MIN_INTERVAL_SECS
                                            })
                                        });
                                    if can_merge && merge_intraday_bar(series, q) {
                                        merged_day = Some(series.clone());
                                        if let Ok(mut m) = shared_bg.last_intraday_merge.lock() {
                                            m.insert(id.clone(), fetch_now);
                                            cap_map_by_ts(&mut m, MAX_CACHED_MAP_ENTRIES, |k| k == id, |ts| *ts);
                                        }
                                    }
                                }
                                if let Some(day_series) = merged_day {
                                    snap.period_klines
                                        .insert((id.clone(), KlinePeriod::Day), day_series);
                                }
                            } else if let Some(existing) = snap.quotes.get_mut(id) {
                                // Preserve last valid price & market_time; mark stale
                                if existing.is_usable() {
                                    existing.freshness = DataFreshness::Stale;
                                }
                            } else {
                                snap.quotes.insert(
                                    id.clone(),
                                    QuoteSnapshot {
                                        id: id.clone(),
                                        name: id
                                            .known_name_hint()
                                            .map(str::to_string)
                                            .unwrap_or_else(|| id.canonical()),
                                        kind: id.inferred_kind(),
                                        price: None,
                                        pre_close: None,
                                        open: None,
                                        high: None,
                                        low: None,
                                        pct_change: None,
                                        volume_lots: None,
                                        amount_yuan: None,
                                        market_time: None,
                                        fetched_at_unix: fetch_now,
                                        source: String::new(),
                                        delayed: false,
                                        session: fetch_session,
                                        freshness: DataFreshness::Error,
                                        status: if err.is_some() {
                                            QuoteStatus::Failed
                                        } else {
                                            QuoteStatus::NoData
                                        },
                                        error: err.clone(),
                                    },
                                );
                            }
                        }
                    });

                    let snap_now = shared_bg.snapshot_arc();
                    let _ = shared_bg.cache.save_quotes(&snap_now.quotes);

                    if !sparkline_candidates.is_empty() {
                        spawn_opportunistic_sparklines(
                            Arc::clone(&shared_bg),
                            tx_bg.clone(),
                            sparkline_candidates,
                            fetch_now,
                            fetch_session,
                            sparkline_force,
                        );
                    }
                }

                shared_bg.refresh_in_flight.store(false, Ordering::SeqCst);
                let _ = tx_bg.send(ServiceCmd::RefreshCompleted {
                    had_error,
                    calibrated_date,
                });
            });
            if !submitted {
                shared.refresh_in_flight.store(false, Ordering::SeqCst);
                shared.mutate_snapshot(|snap| {
                    snap.refreshing = false;
                });
            }
        }
    }
}

fn spawn_opportunistic_sparklines(
    shared: Arc<SharedRuntime>,
    tx: Sender<ServiceCmd>,
    candidates: Vec<SecurityId>,
    fetch_now: i64,
    fetch_session: TradingSession,
    force_retry_missing: bool,
) {
    if shared
        .sparkline_in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        shared.sparkline_pending.store(true, Ordering::SeqCst);
        if force_retry_missing {
            shared.sparkline_force_pending.store(true, Ordering::SeqCst);
        }
        return;
    }

    let snap_now = shared.snapshot_arc();
    let is_trading = fetch_session.is_trading();
    let mut to_fetch = Vec::new();
    let mut seen = HashSet::new();

    {
        let last_fetch_map = shared.last_intraday_fetch.lock().ok();
        let last_fail_map = shared.last_intraday_fail.lock().ok();
        for id in candidates {
            if !seen.insert(id.clone()) {
                continue;
            }
            let existing = snap_now.intraday.get(&id);
            let last_ok = last_fetch_map
                .as_ref()
                .and_then(|m| m.get(&id).copied());
            let last_fail = last_fail_map
                .as_ref()
                .and_then(|m| m.get(&id).copied());
            let can_retry_missing = force_retry_missing
                || last_fail.is_none_or(|ts| fetch_now - ts >= FAILED_SPARKLINE_RETRY_SECS);
            let quote_date = snap_now
                .quotes
                .get(&id)
                .and_then(|q| q.market_time.as_deref())
                .and_then(|mt| mt.get(0..10));

            let needs_fetch = match existing {
                None => can_retry_missing,
                Some(series) if series.points.is_empty() => can_retry_missing,
                Some(series) => {
                    let stale_trading_day = quote_date.is_some_and(|qd| {
                        !series.date.is_empty() && qd > series.date.as_str()
                    });
                    if stale_trading_day {
                        can_retry_missing
                            && last_ok
                                .is_none_or(|ts| fetch_now - ts > INTRADAY_SPARKLINE_REFRESH_SECS)
                    } else {
                        is_trading
                            && fetch_now - series.fetched_at_unix > INTRADAY_SPARKLINE_REFRESH_SECS
                            && last_ok
                                .is_none_or(|ts| fetch_now - ts > INTRADAY_SPARKLINE_REFRESH_SECS)
                    }
                }
            };
            if needs_fetch {
                to_fetch.push(id);
            }
        }
    }

    if to_fetch.is_empty() {
        shared.sparkline_in_flight.store(false, Ordering::SeqCst);
        return;
    }

    let shared_thread = Arc::clone(&shared);
    let tx_done = tx.clone();
    let spawn_res = thread::Builder::new()
        .name("pawkit-sparklines".into())
        .spawn(move || {
            for chunk in to_fetch.chunks(SPARKLINE_CONCURRENCY) {
                if shared_thread.shutdown.load(Ordering::SeqCst)
                    || !shared_thread.enabled.load(Ordering::SeqCst)
                {
                    break;
                }

                let results: Vec<(SecurityId, Result<IntradaySeries, String>)> =
                    thread::scope(|scope| {
                        let handles: Vec<_> = chunk
                            .iter()
                            .map(|id| {
                                let shared_ref = &shared_thread;
                                scope.spawn(move || {
                                    let first = shared_ref
                                        .aggregator
                                        .fetch_intraday_with_fallback(id, fetch_now);
                                    let res = match first {
                                        Ok(s) => Ok(s),
                                        Err(_)
                                            if !shared_ref.shutdown.load(Ordering::SeqCst)
                                                && shared_ref.enabled.load(Ordering::SeqCst) =>
                                        {
                                            thread::sleep(Duration::from_millis(180));
                                            shared_ref
                                                .aggregator
                                                .fetch_intraday_with_fallback(id, fetch_now)
                                        }
                                        Err(e) => Err(e),
                                    };
                                    (id.clone(), res)
                                })
                            })
                            .collect();
                        handles
                            .into_iter()
                            .filter_map(|h| h.join().ok())
                            .collect()
                    });

                if shared_thread.shutdown.load(Ordering::SeqCst)
                    || !shared_thread.enabled.load(Ordering::SeqCst)
                {
                    break;
                }

                let mut fetched_ok = Vec::new();
                let mut failed_ids = Vec::new();
                for (id, res) in results {
                    match res {
                        Ok(series) if !series.points.is_empty() => {
                            let _ = shared_thread.cache.save_intraday(&series);
                            fetched_ok.push((id, series));
                        }
                        _ => {
                            failed_ids.push(id);
                        }
                    }
                }

                if !fetched_ok.is_empty() {
                    if let Ok(mut ok_map) = shared_thread.last_intraday_fetch.lock() {
                        for (id, _) in &fetched_ok {
                            ok_map.insert(id.clone(), fetch_now);
                        }
                        cap_map_by_ts(&mut ok_map, MAX_CACHED_MAP_ENTRIES, |_| false, |ts| *ts);
                    }
                    if let Ok(mut fail_map) = shared_thread.last_intraday_fail.lock() {
                        for (id, _) in &fetched_ok {
                            fail_map.remove(id);
                        }
                    }
                    shared_thread.mutate_snapshot(|snap| {
                        for (id, mut series) in fetched_ok {
                            let should_update = snap.intraday.get(&id).is_none_or(|existing| {
                                existing.points.is_empty()
                                    || existing.fetched_at_unix <= series.fetched_at_unix
                            });
                            if should_update {
                                if let Some(existing) = snap.intraday.get(&id) {
                                    series.request_gen = existing.request_gen;
                                }
                                snap.intraday.insert(id, series);
                            }
                        }
                    });
                }

                if !failed_ids.is_empty() {
                    if let Ok(mut fail_map) = shared_thread.last_intraday_fail.lock() {
                        for id in failed_ids {
                            fail_map.insert(id, fetch_now);
                        }
                        cap_map_by_ts(&mut fail_map, MAX_CACHED_MAP_ENTRIES, |_| false, |ts| *ts);
                    }
                }
            }
            shared_thread
                .sparkline_in_flight
                .store(false, Ordering::SeqCst);
            let _ = tx_done.send(ServiceCmd::SparklinesCompleted);
        });

    if spawn_res.is_err() {
        shared.sparkline_in_flight.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AdjustMode, DailyBar, Market, SecurityKind, VolumeUnit};
    use crate::providers::{SOURCE_SINA, SOURCE_TENCENT};
    use chrono::TimeZone;
    use chrono_tz::Asia::Shanghai;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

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
}
