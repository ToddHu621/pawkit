//! Adaptive trading-clock polling worker loop and opportunistic intraday sparkline loader.

use super::{cap_map_by_ts, ServiceCmd, SharedRuntime, MAX_CACHED_MAP_ENTRIES};
use crate::clock::{classify_session, poll_interval_secs, shanghai_date};
use crate::model::{
    DataFreshness, IntradaySeries, KlinePeriod, KlineSeries, QuoteSnapshot, QuoteStatus,
    SecurityId, StockWatchConfig, TradingSession,
};
use crate::providers::merge_intraday_bar;
use chrono::NaiveDate;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_BACKOFF_SECS: u64 = 300;
const INTRADAY_KLINE_MERGE_MIN_INTERVAL_SECS: i64 = 60;
const INTRADAY_SPARKLINE_REFRESH_SECS: i64 = 60;
const FAILED_SPARKLINE_RETRY_SECS: i64 = 15;
const MAX_AUTO_SPARKLINES: usize = 50;
const SPARKLINE_CONCURRENCY: usize = 4;

struct ClockRef {
    base_unix: i64,
    base_instant: Instant,
}

impl ClockRef {
    fn now_unix(&self) -> i64 {
        self.base_unix + self.base_instant.elapsed().as_secs() as i64
    }
}

pub(super) fn worker_loop(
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
