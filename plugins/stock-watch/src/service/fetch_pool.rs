//! Bounded background fetch worker pool for on-demand quote, K-line, intraday, and search jobs.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

pub(super) const STOCK_FETCH_MAX_WORKERS: usize = 4;
const STOCK_FETCH_MAX_QUEUED: usize = 64;
const STOCK_FETCH_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

type FetchTask = Box<dyn FnOnce() + Send + 'static>;

struct FetchPoolState {
    queue: VecDeque<FetchTask>,
    workers: usize,
    idle_workers: usize,
    closed: bool,
}

/// Per-service bounded background worker pool for on-demand quote, K-line, intraday, and search fetches.
pub(super) struct BoundedFetchPool {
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
    pub(super) fn new() -> Arc<Self> {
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

    pub(super) fn submit(self: &Arc<Self>, task: impl FnOnce() + Send + 'static) -> bool {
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

    pub(super) fn close(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.closed = true;
        guard.queue.clear();
        self.cv.notify_all();
    }

    #[cfg(test)]
    pub(super) fn active_workers(&self) -> usize {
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
