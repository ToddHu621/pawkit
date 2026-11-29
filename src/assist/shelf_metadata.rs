use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::shell::resources::SHELF_METADATA;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShelfFileInfo {
    File(u64),
    Directory,
    Other,
    Unavailable,
}

impl ShelfFileInfo {
    fn read(path: &Path) -> Self {
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => Self::File(meta.len()),
            Ok(meta) if meta.is_dir() => Self::Directory,
            Ok(_) => Self::Other,
            Err(_) => Self::Unavailable,
        }
    }
}

type Snapshot = Arc<HashMap<PathBuf, ShelfFileInfo>>;

#[derive(Default)]
struct Cache {
    snapshot: Snapshot,
    requested_paths: Vec<PathBuf>,
    refreshed_at: Option<Instant>,
    pending: Option<Receiver<Snapshot>>,
}

const REFRESH_INTERVAL: Duration = Duration::from_secs(3);

pub(crate) fn snapshot(ctx: &egui::Context, paths: &[PathBuf]) -> Snapshot {
    // The settings, beside-cat and top viewports share one cache in the same context.
    let cache = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(egui::Id::new("peeko_shelf_metadata"))
            .clone()
    });
    let mut cache = cache.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(pending) = &cache.pending {
        match pending.try_recv() {
            Ok(snapshot) => {
                cache.snapshot = snapshot;
                cache.refreshed_at = Some(Instant::now());
                cache.pending = None;
            }
            Err(TryRecvError::Disconnected) => {
                cache.pending = None;
                cache.refreshed_at = None;
            }
            Err(TryRecvError::Empty) => {}
        }
    }
    if paths.is_empty() {
        cache.snapshot = Snapshot::default();
        cache.requested_paths.clear();
        cache.refreshed_at = None;
        return cache.snapshot.clone();
    }
    let age = cache
        .refreshed_at
        .map(|at| at.elapsed())
        .unwrap_or(REFRESH_INTERVAL);
    if cache.pending.is_none() && (cache.requested_paths != paths || age >= REFRESH_INTERVAL) {
        let (tx, rx) = mpsc::channel();
        let worker_paths = paths.to_vec();
        let wake = ctx.clone();
        let worker = SHELF_METADATA.spawn(move || {
            let files = worker_paths
                .into_iter()
                .map(|path| {
                    let info = ShelfFileInfo::read(&path);
                    (path, info)
                })
                .collect();
            let _ = tx.send(Arc::new(files));
            wake.request_repaint_of(egui::ViewportId::ROOT);
        });
        if worker.is_some() {
            cache.requested_paths = paths.to_vec();
            cache.pending = Some(rx);
        }
    }
    let next_refresh = if cache.pending.is_some() {
        REFRESH_INTERVAL
    } else {
        REFRESH_INTERVAL
            .saturating_sub(age)
            .max(Duration::from_millis(250))
    };
    ctx.request_repaint_after(next_refresh);
    cache.snapshot.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_worker_leaves_the_view_responsive_then_loads_file_status() {
        let ctx = egui::Context::default();
        let file = std::env::current_exe().unwrap();
        let directory = file.parent().unwrap().to_path_buf();
        let missing = file.join("no-such-child");
        let size = std::fs::metadata(&file).unwrap().len();
        let paths = vec![file.clone(), directory.clone(), missing.clone()];

        let busy = SHELF_METADATA.acquire().unwrap();
        assert!(snapshot(&ctx, &paths).is_empty());
        assert!(snapshot(&ctx, &paths).is_empty());
        drop(busy);

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let result = snapshot(&ctx, &paths);
            if !result.is_empty() {
                assert_eq!(result.get(&file), Some(&ShelfFileInfo::File(size)));
                assert_eq!(result.get(&directory), Some(&ShelfFileInfo::Directory));
                assert_eq!(result.get(&missing), Some(&ShelfFileInfo::Unavailable));
                break;
            }
            assert!(Instant::now() < deadline, "shelf metadata worker did not complete");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
