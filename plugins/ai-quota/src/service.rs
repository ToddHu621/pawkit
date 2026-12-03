//! 后台轮询服务、磁盘快照持久化与设置页异步连通性验证。

use crate::local_jsonl::prune_local_provider_caches;
use crate::model::{
    AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaConfig, AiQuotaStateSnapshot,
    AiRegion, RelayFlavor,
};
use crate::providers::execute_account_fetch;
use chrono::Utc;
use pawkit_core::fs_util::{atomic_write, config_dir};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const AUTO_POLL_SECS: u64 = 180;
pub const MANUAL_REFRESH_DEBOUNCE_SECS: u64 = 15;
const CACHE_FILE_NAME: &str = "ai-quota-cache.json";

#[derive(Serialize, Deserialize, Default)]
struct PersistedCacheEntry {
    fingerprint: String,
    snapshot: AiAccountSnapshot,
}

#[derive(Serialize, Deserialize, Default)]
struct PersistedQuotaCache {
    entries: HashMap<String, PersistedCacheEntry>,
}

/// 异步验证账号连通性（支持取消令牌 `cancel`，避免关闭窗口或切换渠道后旧请求污染状态）。
pub fn spawn_verify_account(
    account: AiAccount,
    raw_secret: Option<String>,
    cancel: Arc<AtomicBool>,
    on_done: impl Fn() + Send + 'static,
) -> Receiver<Result<(AiAccountSnapshot, u64), String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("pawkit-ai-verify".into())
        .spawn(move || {
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let t0 = Instant::now();
            let now_ts = Utc::now().timestamp();
            let res = execute_account_fetch(
                &account,
                raw_secret.as_deref(),
                now_ts,
                Some(cancel.as_ref()),
            )
            .map(|snap| (snap, t0.elapsed().as_millis() as u64))
            .map_err(|e| e.message);
            if !cancel.load(Ordering::Acquire) {
                let _ = tx.send(res);
                on_done();
            }
        });
    rx
}

enum WorkerCmd {
    SyncConfig(AiQuotaConfig),
    SeedVerified {
        id: String,
        snapshot: AiAccountSnapshot,
    },
    RefreshNow,
}

pub struct AiQuotaService {
    tx: Sender<WorkerCmd>,
    state: Arc<Mutex<AiQuotaStateSnapshot>>,
    last_manual_refresh: Mutex<Option<Instant>>,
}

impl AiQuotaService {
    pub fn start(on_update: impl Fn() + Send + Sync + 'static) -> Self {
        let state = Arc::new(Mutex::new(AiQuotaStateSnapshot::default()));
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let state_bg = Arc::clone(&state);
        let notify = Arc::new(on_update);

        let _ = std::thread::Builder::new()
            .name("pawkit-ai-quota".into())
            .spawn(move || {
                worker_loop(rx, state_bg, notify);
            });

        Self {
            tx,
            state,
            last_manual_refresh: Mutex::new(None),
        }
    }

    pub fn sync_config(&self, cfg: AiQuotaConfig) {
        let _ = self.tx.send(WorkerCmd::SyncConfig(cfg));
    }

    /// 将设置页已验证通过的实时快照直接注入缓存与状态表，避免添加后毫秒级重复请求触发 429。
    pub fn seed_verified_snapshot(&self, acc: &AiAccount, snapshot: AiAccountSnapshot) {
        let _ = self.tx.send(WorkerCmd::SeedVerified {
            id: acc.id.clone(),
            snapshot,
        });
    }

    pub fn refresh_now(&self) -> bool {
        if let Ok(mut guard) = self.last_manual_refresh.lock() {
            if let Some(prev) = *guard {
                if prev.elapsed() < Duration::from_secs(MANUAL_REFRESH_DEBOUNCE_SECS) {
                    return false;
                }
            }
            *guard = Some(Instant::now());
        }
        let _ = self.tx.send(WorkerCmd::RefreshNow);
        true
    }

    pub fn snapshot(&self) -> AiQuotaStateSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn cache_path() -> PathBuf {
    config_dir().join(CACHE_FILE_NAME)
}

fn load_persisted_cache() -> PersistedQuotaCache {
    if cfg!(test) {
        return PersistedQuotaCache::default();
    }
    let Ok(bytes) = std::fs::read(cache_path()) else {
        return PersistedQuotaCache::default();
    };
    if bytes.len() > 256 * 1024 {
        return PersistedQuotaCache::default();
    }
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_persisted_cache(
    state: &AiQuotaStateSnapshot,
    accounts: &[AiAccount],
) {
    if cfg!(test) {
        return;
    }
    let mut cache = PersistedQuotaCache::default();
    for acc in accounts {
        if let Some(snap) = state.statuses.get(&acc.id).and_then(|st| st.snapshot()) {
            cache.entries.insert(
                acc.id.clone(),
                PersistedCacheEntry {
                    fingerprint: acc.cache_fingerprint(),
                    snapshot: snap.clone(),
                },
            );
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&cache) {
        let _ = atomic_write(&cache_path(), &bytes);
    }
}

#[allow(clippy::type_complexity)]
fn config_poll_signature(
    cfg: &AiQuotaConfig,
) -> Vec<(String, AiProvider, AiRegion, RelayFlavor, String, bool, String, bool)> {
    cfg.accounts
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                a.provider,
                a.region,
                a.relay_flavor,
                a.site_url.clone(),
                a.allow_http,
                a.secret_slot.clone(),
                a.enabled,
            )
        })
        .collect()
}

#[derive(Clone, Copy)]
struct CooldownState {
    until: Instant,
    is_rate_limit: bool,
}

fn worker_loop(
    rx: Receiver<WorkerCmd>,
    state: Arc<Mutex<AiQuotaStateSnapshot>>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    let disk_cache = load_persisted_cache();
    let mut cfg = AiQuotaConfig::default();
    let mut last_sig = Vec::new();
    let mut cache_primed = false;
    let mut next_poll_at: Option<Instant> = None;
    let mut cooldowns: HashMap<(String, String, String), CooldownState> = HashMap::new();
    let mut seeded_ids: HashSet<String> = HashSet::new();

    loop {
        let wait = match next_poll_at {
            Some(deadline) => deadline.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(3600),
        };

        let mut force_refresh = false;
        let mut manual_triggered = false;

        match rx.recv_timeout(wait) {
            Ok(cmd) => {
                let mut cmds = vec![cmd];
                while let Ok(more) = rx.try_recv() {
                    cmds.push(more);
                }
                for c in cmds {
                    match c {
                        WorkerCmd::SeedVerified { id, snapshot } => {
                            if let Ok(mut guard) = state.lock() {
                                guard.last_refresh_ts = Some(snapshot.updated_at_ts);
                                guard.statuses.insert(id.clone(), AiAccountStatus::Live(snapshot));
                                save_persisted_cache(&guard, &cfg.accounts);
                            }
                            seeded_ids.insert(id);
                            notify();
                        }
                        WorkerCmd::SyncConfig(new_cfg) => {
                            if !cache_primed {
                                cache_primed = true;
                                if let Ok(mut guard) = state.lock() {
                                    for acc in &new_cfg.accounts {
                                        if let Some(entry) = disk_cache.entries.get(&acc.id) {
                                            if entry.fingerprint == acc.cache_fingerprint() {
                                                guard.statuses.insert(
                                                    acc.id.clone(),
                                                    AiAccountStatus::Stale {
                                                        snapshot: entry.snapshot.clone(),
                                                        reason: "上次记录 · 同步中".into(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            let valid_ids: HashSet<&str> =
                                new_cfg.accounts.iter().map(|a| a.id.as_str()).collect();
                            if let Ok(mut guard) = state.lock() {
                                guard.statuses.retain(|k, _| valid_ids.contains(k.as_str()));
                            }
                            let new_sig = config_poll_signature(&new_cfg);
                            if new_sig != last_sig || new_cfg.enabled != cfg.enabled {
                                last_sig = new_sig;
                                force_refresh = true;
                            }
                            cfg = new_cfg;
                            prune_local_provider_caches(&cfg);
                        }
                        WorkerCmd::RefreshNow => {
                            force_refresh = true;
                            manual_triggered = true;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                force_refresh = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // 手动刷新时清理非 429 的临时网络退避（保留上游严格 429 冷却）
        if manual_triggered {
            cooldowns.retain(|_, cd| cd.is_rate_limit && Instant::now() < cd.until);
        }

        let active_accounts: Vec<AiAccount> =
            cfg.accounts.iter().filter(|a| a.enabled).cloned().collect();
        if !cfg.enabled || active_accounts.is_empty() {
            next_poll_at = None;
            if let Ok(mut guard) = state.lock() {
                if guard.refreshing {
                    guard.refreshing = false;
                }
                save_persisted_cache(&guard, &cfg.accounts);
            }
            notify();
            continue;
        }

        if !force_refresh {
            continue;
        }

        if let Ok(mut guard) = state.lock() {
            for acc in &active_accounts {
                guard
                    .statuses
                    .entry(acc.id.clone())
                    .or_insert(AiAccountStatus::Loading);
            }
            guard.refreshing = true;
        }
        notify();

        let now_inst = Instant::now();
        let now_ts = Utc::now().timestamp();

        for acc in &active_accounts {
            if !manual_triggered && seeded_ids.remove(&acc.id) {
                continue;
            }
            let cd_key = (
                acc.id.clone(),
                acc.secret_slot.clone(),
                acc.site_url.clone(),
            );
            if let Some(&cd) = cooldowns.get(&cd_key) {
                if now_inst < cd.until {
                    continue;
                }
                cooldowns.remove(&cd_key);
            }

            let fetch_res = execute_account_fetch(acc, None, now_ts, None);
            if let Ok(mut guard) = state.lock() {
                match fetch_res {
                    Ok(snap) => {
                        guard
                            .statuses
                            .insert(acc.id.clone(), AiAccountStatus::Live(snap));
                        guard.last_refresh_ts = Some(now_ts);
                    }
                    Err(err) => {
                        if err.cooldown_secs > 0 {
                            cooldowns.insert(
                                cd_key,
                                CooldownState {
                                    until: Instant::now() + Duration::from_secs(err.cooldown_secs),
                                    is_rate_limit: err.status_code == Some(429),
                                },
                            );
                        }
                        let prev = guard
                            .statuses
                            .get(&acc.id)
                            .and_then(|st| st.snapshot().cloned());
                        let next_status = match prev {
                            Some(old_snap) => AiAccountStatus::Stale {
                                snapshot: old_snap,
                                reason: err.message,
                            },
                            None => AiAccountStatus::Error(err.message),
                        };
                        guard.statuses.insert(acc.id.clone(), next_status);
                    }
                }
            }
            notify();
        }

        if let Ok(mut guard) = state.lock() {
            guard.refreshing = false;
            save_persisted_cache(&guard, &cfg.accounts);
        }
        notify();
        next_poll_at = Some(Instant::now() + Duration::from_secs(AUTO_POLL_SECS));
    }
}
