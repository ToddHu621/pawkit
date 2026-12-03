//! Background worker service for `stock-watch`: adaptive trading-clock polling,
//! request coalescing, generation-guarded K-line fetches, dual-stage search, and versioned snapshots.

mod fetch_pool;
mod worker;
#[cfg(test)]
mod tests;

use crate::cache::StockCache;
use crate::clock::classify_session;
use crate::model::{
    IntradaySeries, KlinePeriod, KlineSeries, SearchCandidate, SecurityId, StockStateSnapshot,
    StockWatchConfig,
};
use crate::providers::{merge_intraday_bar, DualSourceAggregator, QuoteProvider};
use chrono::NaiveDate;
use fetch_pool::BoundedFetchPool;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use worker::worker_loop;

const DEFAULT_KLINE_COUNT: usize = 60;
const MAX_CACHED_MAP_ENTRIES: usize = 64;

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
