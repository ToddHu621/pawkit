//! Atomic on-disk cache for last-known quotes and per-security daily K-line series
//! with corruption isolation and LRU disk budget enforcement.

use crate::model::{
    AdjustMode, DataFreshness, IntradaySeries, KlineSeries, QuoteSnapshot, SecurityId,
};
use crate::providers::{SOURCE_SINA, SOURCE_TENCENT};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Default maximum cache directory size (10 MiB).
pub const DEFAULT_MAX_CACHE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct StockCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl StockCache {
    /// Default cache path under Pawkit's user data directory.
    pub fn default_dir() -> PathBuf {
        pawkit_core::fs_util::config_dir()
            .join("cache")
            .join("stock-watch")
    }

    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            max_bytes: DEFAULT_MAX_CACHE_BYTES,
        }
    }

    pub fn with_max_bytes(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes }
    }

    /// Returns a child cache scoped to an isolated namespace slug (e.g. account/profile switch).
    pub fn with_namespace(&self, namespace: &str) -> Self {
        let slug: String = namespace
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        let slug = if slug.is_empty() { "default".to_string() } else { slug };
        Self {
            dir: self.dir.join(slug),
            max_bytes: self.max_bytes,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn quotes_path(&self) -> PathBuf {
        self.dir.join("quotes.json")
    }

    pub fn klines_dir(&self) -> PathBuf {
        self.dir.join("klines")
    }

    pub fn intraday_dir(&self) -> PathBuf {
        self.dir.join("intraday")
    }

    pub fn intraday_path(&self, id: &SecurityId) -> PathBuf {
        self.intraday_dir().join(format!("{}.json", id.canonical()))
    }

    pub fn kline_path(&self, id: &SecurityId, adjust: AdjustMode, source: &str) -> PathBuf {
        self.klines_dir().join(format!(
            "{}_{}_{}.json",
            id.canonical(),
            adjust.cache_slug(),
            source_slug(source)
        ))
    }

    /// Loads cached quotes from `quotes.json`. Corrupted files are deleted and ignored.
    pub fn load_quotes(&self) -> HashMap<SecurityId, QuoteSnapshot> {
        let path = self.quotes_path();
        let Ok(bytes) = std::fs::read(&path) else {
            return HashMap::new();
        };

        let parsed: Result<BTreeMap<String, QuoteSnapshot>, _> = serde_json::from_slice(&bytes);
        let Ok(map) = parsed else {
            let _ = std::fs::remove_file(&path);
            return HashMap::new();
        };

        let mut out = HashMap::with_capacity(map.len());
        for (key, mut quote) in map {
            let Some(id) = SecurityId::parse_prefixed(&key) else {
                continue;
            };
            if quote.id != id {
                continue;
            }
            if quote.freshness != DataFreshness::Error {
                quote.freshness = DataFreshness::Cached;
            }
            out.insert(id, quote);
        }
        out
    }

    /// Atomically persists the last valid quotes to `quotes.json`.
    pub fn save_quotes(&self, quotes: &HashMap<SecurityId, QuoteSnapshot>) -> std::io::Result<()> {
        let mut sorted: BTreeMap<String, &QuoteSnapshot> = BTreeMap::new();
        for (id, quote) in quotes {
            if quote.is_usable() {
                sorted.insert(id.canonical(), quote);
            }
        }
        let bytes = serde_json::to_vec(&sorted)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        pawkit_core::fs_util::atomic_write(&self.quotes_path(), &bytes)?;
        let _ = self.enforce_budget(self.max_bytes);
        Ok(())
    }

    /// Loads a specific cached K-line file. If corrupted, deletes only that file and returns `None`.
    pub fn load_kline(
        &self,
        id: &SecurityId,
        adjust: AdjustMode,
        source: &str,
    ) -> Option<KlineSeries> {
        let path = self.kline_path(id, adjust, source);
        self.read_kline_file(&path)
    }

    /// Loads the best available cached K-line for `id` (preferring forward-adjusted / index daily,
    /// then newest `fetched_at_unix`). Corrupted files are silently removed without affecting others.
    pub fn load_best_kline(&self, id: &SecurityId) -> Option<KlineSeries> {
        let dir = self.klines_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return None;
        };
        let prefix = format!("{}_", id.canonical());

        let mut candidates: Vec<KlineSeries> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.starts_with(&prefix) || !fname.ends_with(".json") {
                continue;
            }
            if let Some(series) = self.read_kline_file(&path) {
                if series.id == *id && !series.bars.is_empty() {
                    candidates.push(series);
                }
            }
        }

        candidates.sort_by_key(|s| {
            let adjust_rank = match s.adjust {
                AdjustMode::Forward | AdjustMode::IndexDaily => 2,
                AdjustMode::Unadjusted => 1,
                AdjustMode::Unknown => 0,
            };
            (adjust_rank, s.fetched_at_unix)
        });
        candidates.pop()
    }

    fn read_kline_file(&self, path: &Path) -> Option<KlineSeries> {
        let bytes = std::fs::read(path).ok()?;
        match serde_json::from_slice::<KlineSeries>(&bytes) {
            Ok(series) if !series.bars.is_empty() => Some(series),
            _ => {
                let _ = std::fs::remove_file(path);
                None
            }
        }
    }

    /// Atomically persists a K-line series and enforces the cache size budget.
    pub fn save_kline(&self, series: &KlineSeries) -> std::io::Result<()> {
        let path = self.kline_path(&series.id, series.adjust, &series.source);
        let bytes = serde_json::to_vec(series)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        pawkit_core::fs_util::atomic_write(&path, &bytes)?;
        let _ = self.enforce_budget(self.max_bytes);
        Ok(())
    }

    /// Loads a cached 1-minute intraday series for `id`. Corrupted or empty files are deleted.
    pub fn load_intraday(&self, id: &SecurityId) -> Option<IntradaySeries> {
        let path = self.intraday_path(id);
        self.read_intraday_file(&path)
            .filter(|series| series.id == *id)
    }

    /// Loads all valid cached intraday series from `intraday/`. Corrupted files are deleted.
    pub fn load_all_intraday(&self) -> HashMap<SecurityId, IntradaySeries> {
        let dir = self.intraday_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return HashMap::new();
        };
        let mut out = HashMap::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(stem) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|s| s.strip_suffix(".json"))
            else {
                continue;
            };
            let Some(expected_id) = SecurityId::parse_prefixed(stem) else {
                continue;
            };
            if let Some(series) = self.read_intraday_file(&path) {
                if series.id == expected_id {
                    out.insert(expected_id, series);
                }
            }
        }
        out
    }

    fn read_intraday_file(&self, path: &Path) -> Option<IntradaySeries> {
        let bytes = std::fs::read(path).ok()?;
        match serde_json::from_slice::<IntradaySeries>(&bytes) {
            Ok(series) if !series.points.is_empty() => Some(series),
            _ => {
                let _ = std::fs::remove_file(path);
                None
            }
        }
    }

    /// Atomically persists a non-empty intraday series and enforces the cache size budget.
    pub fn save_intraday(&self, series: &IntradaySeries) -> std::io::Result<()> {
        if series.points.is_empty() {
            return Ok(());
        }
        let path = self.intraday_path(&series.id);
        let bytes = serde_json::to_vec(series)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        pawkit_core::fs_util::atomic_write(&path, &bytes)?;
        let _ = self.enforce_budget(self.max_bytes);
        Ok(())
    }

    /// Computes total file size (in bytes) across the cache directory.
    pub fn total_size_bytes(&self) -> u64 {
        dir_size_bytes(&self.dir)
    }

    /// Evicts oldest-modified K-line / intraday cache files until total cache directory size <= `max_bytes`.
    pub fn enforce_budget(&self, max_bytes: u64) -> std::io::Result<u64> {
        let mut total = self.total_size_bytes();
        if total <= max_bytes {
            return Ok(total);
        }

        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        for sub_dir in [self.klines_dir(), self.intraday_dir()] {
            let Ok(entries) = std::fs::read_dir(&sub_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((path, meta.len(), modified));
            }
        }

        files.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));

        for (path, size, _) in files {
            if total <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
            }
        }

        Ok(total)
    }
}

fn source_slug(source: &str) -> String {
    match source {
        SOURCE_TENCENT => "tencent".to_string(),
        SOURCE_SINA => "sina".to_string(),
        other => {
            let slug: String = other
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            let trimmed = slug.trim_matches('_');
            if trimmed.is_empty() {
                "other".to_string()
            } else {
                trimmed.to_string()
            }
        }
    }
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            sum = sum.saturating_add(meta.len());
        } else if meta.is_dir() {
            sum = sum.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DailyBar, Market, QuoteStatus, SecurityKind, TradingSession, VolumeUnit};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_cache_dir(label: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-stock-watch-cache-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn sample_series(id: SecurityId, count: usize, fetched_at_unix: i64) -> KlineSeries {
        let bars = (0..count)
            .map(|i| DailyBar {
                date: format!("2026-01-{:02}", (i % 28) + 1),
                open: 10.0 + i as f64 * 0.1,
                high: 11.0 + i as f64 * 0.1,
                low: 9.5 + i as f64 * 0.1,
                close: 10.5 + i as f64 * 0.1,
                volume: Some(100_000.0),
                volume_unit: VolumeUnit::Lots,
                is_intraday_partial: false,
            })
            .collect();
        KlineSeries {
            id,
            adjust: AdjustMode::Forward,
            source: SOURCE_TENCENT.to_string(),
            fetched_at_unix,
            bars,
            request_gen: 1,
            error: None,
        }
    }

    #[test]
    fn corrupted_cache_files_are_isolated_and_deleted() {
        let dir = temp_cache_dir("corrupt");
        let cache = StockCache::new(dir.clone());

        // Write corrupted quotes.json
        pawkit_core::fs_util::atomic_write(&cache.quotes_path(), b"{not valid json").unwrap();
        let loaded = cache.load_quotes();
        assert!(loaded.is_empty());
        assert!(!cache.quotes_path().exists());

        // Save valid kline for A, corrupt kline for B
        let a = SecurityId::new(Market::Sh, "600519");
        let b = SecurityId::new(Market::Sz, "000001");
        cache.save_kline(&sample_series(a.clone(), 5, 100)).unwrap();
        let b_path = cache.kline_path(&b, AdjustMode::Forward, SOURCE_TENCENT);
        pawkit_core::fs_util::atomic_write(&b_path, b"corrupt!!!").unwrap();

        assert!(cache.load_best_kline(&b).is_none());
        assert!(!b_path.exists());
        // A remains completely unaffected
        let loaded_a = cache.load_best_kline(&a).unwrap();
        assert_eq!(loaded_a.bars.len(), 5);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quotes_round_trip_marks_loaded_as_cached() {
        let dir = temp_cache_dir("quotes");
        let cache = StockCache::new(dir.clone());

        let id = SecurityId::new(Market::Sh, "000001");
        let mut map = HashMap::new();
        map.insert(
            id.clone(),
            QuoteSnapshot {
                id: id.clone(),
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
        cache.save_quotes(&map).unwrap();

        let reloaded = cache.load_quotes();
        assert_eq!(reloaded[&id].freshness, DataFreshness::Cached);
        assert_eq!(reloaded[&id].price, Some(3367.99));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforce_budget_evicts_oldest_kline_files_first() {
        let dir = temp_cache_dir("lru");
        // Use a large initial budget during creation, then enforce a tighter budget
        let cache = StockCache::with_max_bytes(dir.clone(), DEFAULT_MAX_CACHE_BYTES);

        let s1 = SecurityId::new(Market::Sh, "600001");
        let s2 = SecurityId::new(Market::Sh, "600002");
        let s3 = SecurityId::new(Market::Sh, "600003");

        cache.save_kline(&sample_series(s1.clone(), 40, 1)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        cache.save_kline(&sample_series(s2.clone(), 40, 2)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        cache.save_kline(&sample_series(s3.clone(), 40, 3)).unwrap();

        let total_before = cache.total_size_bytes();
        assert!(total_before > 3000);

        // Set budget just big enough for ~1.5 files so oldest (s1, and likely s2) are evicted while newest (s3) survives
        let one_file_size = std::fs::metadata(cache.kline_path(&s3, AdjustMode::Forward, SOURCE_TENCENT))
            .unwrap()
            .len();
        let budget = one_file_size + one_file_size / 2;
        let remaining = cache.enforce_budget(budget).unwrap();
        assert!(remaining <= budget);
        assert!(cache.load_best_kline(&s1).is_none());
        assert!(cache.load_best_kline(&s3).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn intraday_round_trip_and_corruption_isolation() {
        use crate::model::IntradayPoint;
        let dir = temp_cache_dir("intraday");
        let cache = StockCache::new(dir.clone());

        let a = SecurityId::new(Market::Sh, "601138");
        let b = SecurityId::new(Market::Sh, "603986");
        let series_a = IntradaySeries {
            id: a.clone(),
            date: "2026-11-27".into(),
            pre_close: 41.0,
            points: vec![
                IntradayPoint {
                    time_hm: "09:30".into(),
                    price: 41.2,
                    avg_price: Some(41.2),
                    vol_delta_lots: 9085.0,
                },
                IntradayPoint {
                    time_hm: "09:31".into(),
                    price: 41.4,
                    avg_price: Some(41.3),
                    vol_delta_lots: 19445.0,
                },
            ],
            source: SOURCE_TENCENT.into(),
            fetched_at_unix: 1000,
            request_gen: 0,
            error: None,
        };
        cache.save_intraday(&series_a).unwrap();
        pawkit_core::fs_util::atomic_write(&cache.intraday_path(&b), b"{broken json").unwrap();

        let all = cache.load_all_intraday();
        assert_eq!(all.len(), 1);
        assert_eq!(all[&a].points.len(), 2);
        assert!(!cache.intraday_path(&b).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
