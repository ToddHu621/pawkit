//! AI 会话后台托管服务（`AiSessionService`）：
//! - 受 `pawkit_core::runtime::AI_SESSIONS` 并发通道严格约束（单实例上限 1）；
//! - 进程级单调代次（`NEXT_AI_SESSIONS_GEN`），避免快速开关产生旧代次状态串写；
//! - 低写放大缓存落盘（`ai-sessions-v1.json`）：仅在阶段跃迁、30 秒脏节流到期或优雅停机时原子写入；
//! - `Drop` 立即置位并触发 Win32 `stop_event`，取消挂起 I/O、刷盘脏缓存并干净 `join` 退出（0 泄漏线程 / 0 泄漏句柄）。

use crate::claude_code::{count_completed_recent, ClaudeCodeSessionEngine};
use crate::codex::{CodexSessionEngine, PersistedEngineCache};
use crate::model::{
    AgentSessionSnapshot, AiSessionsConfig, SessionHookEvent, SessionPhase, SessionTransition,
};
use crate::watcher_win::{create_multi_watcher_pair, DirWatcher, WatchEvent, WatcherControl};
use chrono::Utc;
use pawkit_core::fs_util::{atomic_write, claude_projects_dir, codex_root_dir, config_dir};
use pawkit_core::runtime::AI_SESSIONS;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const CACHE_FILE_NAME: &str = "ai-sessions-v1.json";
const MAX_CACHE_READ_BYTES: usize = 2 * 1024 * 1024;
const FS_DEBOUNCE: Duration = Duration::from_millis(200);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(60);
const STALE_TICK_INTERVAL: Duration = Duration::from_secs(15);
const CACHE_DIRTY_THROTTLE: Duration = Duration::from_secs(30);
const MAX_QUEUED_TRANSITIONS: usize = 64;

static NEXT_AI_SESSIONS_GEN: AtomicU64 = AtomicU64::new(1);

enum ServiceCmd {
    UpdateConfig(AiSessionsConfig),
    IngestHook(SessionHookEvent),
    RefreshNow,
}

pub struct AiSessionService {
    control: WatcherControl,
    cmd_tx: mpsc::Sender<ServiceCmd>,
    snapshot: Arc<RwLock<Arc<AgentSessionSnapshot>>>,
    transitions: Arc<Mutex<VecDeque<SessionTransition>>>,
    generation: u64,
    worker: Option<std::thread::JoinHandle<()>>,
    #[cfg(test)]
    cache_writes: Arc<AtomicU64>,
}

impl AiSessionService {
    /// 启动默认路径下的 AI 会话后台服务（同时监听 Codex 与 Claude Code）；若 `AI_SESSIONS` 通道正忙则返回 `None`。
    pub fn try_start(
        config: AiSessionsConfig,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let codex_root = codex_root_dir();
        let claude_root = claude_projects_dir();
        let cache_path = config_dir().join(CACHE_FILE_NAME);
        Self::try_start_with_roots(config, codex_root, claude_root, cache_path, on_change)
    }

    /// 使用显式 Codex 目录与缓存路径启动 AI 会话后台服务（支持完全隔离测试）。
    pub fn try_start_with_paths(
        config: AiSessionsConfig,
        codex_root: Option<PathBuf>,
        cache_path: PathBuf,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        Self::try_start_with_roots(config, codex_root, None, cache_path, on_change)
    }

    /// 使用显式 Codex 与 Claude Code 目录启动 AI 会话后台服务（支持多 Agent 隔离测试）。
    pub fn try_start_with_roots(
        config: AiSessionsConfig,
        codex_root: Option<PathBuf>,
        claude_root: Option<PathBuf>,
        cache_path: PathBuf,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let generation = NEXT_AI_SESSIONS_GEN.fetch_add(1, Ordering::Relaxed);
        let mut watch_dirs = Vec::new();
        if let Some(ref p) = codex_root {
            watch_dirs.push(p.clone());
        }
        if let Some(ref p) = claude_root {
            watch_dirs.push(p.clone());
        }
        let (control, watcher) = create_multi_watcher_pair(watch_dirs)?;
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let initial_snap = Arc::new(AgentSessionSnapshot {
            enabled: config.enabled,
            generation,
            ..Default::default()
        });
        let snapshot = Arc::new(RwLock::new(initial_snap));
        let transitions = Arc::new(Mutex::new(VecDeque::new()));
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(on_change);
        let cache_writes = Arc::new(AtomicU64::new(0));

        let snap_bg = Arc::clone(&snapshot);
        let trans_bg = Arc::clone(&transitions);
        let writes_bg = Arc::clone(&cache_writes);

        let handle = AI_SESSIONS.spawn(move || {
            worker_main(
                config,
                codex_root,
                claude_root,
                cache_path,
                generation,
                watcher,
                cmd_rx,
                snap_bg,
                trans_bg,
                notify,
                writes_bg,
            );
        })?;

        Some(Self {
            control,
            cmd_tx,
            snapshot,
            transitions,
            generation,
            worker: Some(handle),
            #[cfg(test)]
            cache_writes,
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn update_config(&self, config: AiSessionsConfig) {
        let _ = self.cmd_tx.send(ServiceCmd::UpdateConfig(config));
        self.control.wake();
    }

    pub fn ingest_hook_event(&self, event: SessionHookEvent) {
        let _ = self.cmd_tx.send(ServiceCmd::IngestHook(event));
        self.control.wake();
    }

    pub fn refresh_now(&self) {
        let _ = self.cmd_tx.send(ServiceCmd::RefreshNow);
        self.control.wake();
    }

    pub fn snapshot(&self) -> Arc<AgentSessionSnapshot> {
        self.snapshot
            .read()
            .map(|g| Arc::clone(&*g))
            .unwrap_or_else(|e| Arc::clone(&*e.into_inner()))
    }

    pub fn drain_transitions(&self) -> Vec<SessionTransition> {
        let mut guard = self
            .transitions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    }

    #[cfg(test)]
    pub(crate) fn cache_write_count(&self) -> u64 {
        self.cache_writes.load(Ordering::Acquire)
    }
}

impl Drop for AiSessionService {
    fn drop(&mut self) {
        self.control.stop();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_main(
    mut config: AiSessionsConfig,
    codex_root: Option<PathBuf>,
    claude_root: Option<PathBuf>,
    cache_path: PathBuf,
    generation: u64,
    mut watcher: DirWatcher,
    cmd_rx: mpsc::Receiver<ServiceCmd>,
    snapshot_slot: Arc<RwLock<Arc<AgentSessionSnapshot>>>,
    transitions_slot: Arc<Mutex<VecDeque<SessionTransition>>>,
    on_change: Arc<dyn Fn() + Send + Sync>,
    cache_writes: Arc<AtomicU64>,
) {
    let mut engine = CodexSessionEngine::new();
    let mut claude_engine = ClaudeCodeSessionEngine::new();
    let mut cold_scanned = false;
    let mut cache_dirty = false;
    let mut last_cache_write: Option<Instant> = None;

    // 1. 静默恢复持久化缓存（Running 自动降级为 Uncertain + is_stale_running = true）
    if let Some(cached) = load_cache_file(&cache_path) {
        engine.restore_from_cache(cached);
    }

    // 2. 若初始配置已启用，立即执行一次冷启动有界扫描（绝不产生 SessionTransition 提醒）
    if config.enabled {
        let now_ts = Utc::now().timestamp();
        let mut codex_changed = false;
        if let Some(ref root) = codex_root {
            let outcome = engine.scan_codex_root(root, now_ts, true);
            codex_changed = outcome.state_changed || outcome.phase_changed;
        }
        if let Some(ref croot) = claude_root {
            let _ = claude_engine.scan_projects_dir(croot, now_ts, true);
        }
        if codex_changed {
            save_cache_file(&cache_path, &engine, &cache_writes);
        }
        last_cache_write = Some(Instant::now());
        cold_scanned = true;
        publish_snapshot(
            &snapshot_slot,
            &engine,
            &claude_engine,
            &config,
            now_ts,
            generation,
        );
        on_change();
    } else {
        publish_snapshot(
            &snapshot_slot,
            &engine,
            &claude_engine,
            &config,
            Utc::now().timestamp(),
            generation,
        );
    }

    let mut fs_dirty_since: Option<Instant> = None;
    let mut last_reconcile = Instant::now();
    let mut last_stale_check = Instant::now();

    while !watcher.is_stopped() {
        let now_inst = Instant::now();
        let mut run_scan = false;
        let mut scan_is_cold = false;
        let mut snap_dirty = false;
        let mut phase_transitioned = false;

        // 消费全部待处理控制命令
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                ServiceCmd::UpdateConfig(new_cfg) => {
                    let was_enabled = config.enabled;
                    let changed = config != new_cfg;
                    config = new_cfg;
                    if changed {
                        snap_dirty = true;
                    }
                    if config.enabled && !was_enabled {
                        run_scan = true;
                        scan_is_cold = !cold_scanned;
                        fs_dirty_since = None;
                    } else if !config.enabled {
                        fs_dirty_since = None;
                    }
                }
                ServiceCmd::IngestHook(ev) => {
                    let is_cold = !cold_scanned;
                    let (tr, phase_changed, state_changed) =
                        engine.apply_hook_event_detailed(ev, is_cold);
                    if let Some(transition) = tr {
                        enqueue_transition_if_allowed(&transitions_slot, &config, transition);
                    }
                    if phase_changed {
                        phase_transitioned = true;
                        cache_dirty = true;
                        snap_dirty = true;
                    } else if state_changed {
                        cache_dirty = true;
                        snap_dirty = true;
                    }
                }
                ServiceCmd::RefreshNow => {
                    if config.enabled {
                        run_scan = true;
                        scan_is_cold = !cold_scanned;
                        fs_dirty_since = None;
                    }
                }
            }
        }

        // 检查 200ms 防抖窗口是否到期
        if let Some(since) = fs_dirty_since {
            if now_inst.saturating_duration_since(since) >= FS_DEBOUNCE {
                fs_dirty_since = None;
                if config.enabled {
                    run_scan = true;
                    scan_is_cold = !cold_scanned;
                }
            }
        }

        // 检查 60s 轻量元数据兜底对账
        if config.enabled && now_inst.saturating_duration_since(last_reconcile) >= RECONCILE_INTERVAL {
            run_scan = true;
            scan_is_cold = !cold_scanned;
        }

        if run_scan && config.enabled {
            let now_ts = Utc::now().timestamp();
            let was_cold_scanned = cold_scanned;
            if let Some(ref root) = codex_root {
                let outcome = engine.scan_codex_root(root, now_ts, scan_is_cold);
                for tr in outcome.transitions {
                    enqueue_transition_if_allowed(&transitions_slot, &config, tr);
                }
                if outcome.phase_changed {
                    phase_transitioned = true;
                    cache_dirty = true;
                    snap_dirty = true;
                } else if outcome.state_changed {
                    cache_dirty = true;
                    snap_dirty = true;
                }
            }
            if let Some(ref croot) = claude_root {
                let outcome = claude_engine.scan_projects_dir(croot, now_ts, scan_is_cold);
                for tr in outcome.transitions {
                    enqueue_transition_if_allowed(&transitions_slot, &config, tr);
                }
                if outcome.phase_changed || outcome.state_changed {
                    snap_dirty = true;
                }
            }
            cold_scanned = true;
            last_reconcile = Instant::now();
            last_stale_check = last_reconcile;
            if !was_cold_scanned {
                snap_dirty = true;
            }
            if !snap_dirty
                && reconcile_completed_recent_dirty(
                    &snapshot_slot,
                    &engine,
                    &claude_engine,
                    &config,
                    now_ts,
                )
            {
                snap_dirty = true;
            }
        } else if config.enabled
            && (engine.has_running_sessions() || claude_engine.has_running_sessions())
            && now_inst.saturating_duration_since(last_stale_check) >= STALE_TICK_INTERVAL
        {
            let now_ts = Utc::now().timestamp();
            if engine.tick_stale(now_ts) {
                phase_transitioned = true;
                cache_dirty = true;
                snap_dirty = true;
            }
            if claude_engine.tick_stale(now_ts) {
                snap_dirty = true;
            }
            last_stale_check = Instant::now();
        }

        // 低写放大落盘策略：仅在阶段跃迁，或脏数据且距上次落盘已满 30 秒时写入（先落盘再发布快照，消除竞态）
        let throttle_elapsed = last_cache_write
            .is_none_or(|prev| Instant::now().saturating_duration_since(prev) >= CACHE_DIRTY_THROTTLE);
        if phase_transitioned || (cache_dirty && throttle_elapsed) {
            save_cache_file(&cache_path, &engine, &cache_writes);
            cache_dirty = false;
            last_cache_write = Some(Instant::now());
        }

        if snap_dirty {
            let now_ts = Utc::now().timestamp();
            publish_snapshot(
                &snapshot_slot,
                &engine,
                &claude_engine,
                &config,
                now_ts,
                generation,
            );
            on_change();
        }

        if watcher.is_stopped() {
            break;
        }

        let wait_timeout = compute_next_wait(
            config.enabled,
            fs_dirty_since,
            last_reconcile,
            last_stale_check,
            engine.has_running_sessions() || claude_engine.has_running_sessions(),
            cache_dirty,
            last_cache_write,
        );

        match watcher.wait(wait_timeout, config.enabled) {
            WatchEvent::Stopped => break,
            WatchEvent::Command => continue,
            WatchEvent::FsChanged => {
                if config.enabled {
                    fs_dirty_since.get_or_insert_with(Instant::now);
                }
            }
            WatchEvent::DirectoryRetry => {
                if config.enabled {
                    if codex_root.as_ref().is_some_and(|p| p.is_dir())
                        || claude_root.as_ref().is_some_and(|p| p.is_dir())
                    {
                        fs_dirty_since.get_or_insert_with(Instant::now);
                    }
                }
            }
            WatchEvent::Timeout => {}
        }
    }

    // 停机前单次刷盘未提交的脏缓存
    if cache_dirty {
        save_cache_file(&cache_path, &engine, &cache_writes);
    }
}

fn compute_next_wait(
    enabled: bool,
    fs_dirty_since: Option<Instant>,
    last_reconcile: Instant,
    last_stale_check: Instant,
    has_running: bool,
    cache_dirty: bool,
    last_cache_write: Option<Instant>,
) -> Duration {
    if !enabled {
        return Duration::from_secs(60);
    }
    let now = Instant::now();
    let mut wait = RECONCILE_INTERVAL.saturating_sub(now.saturating_duration_since(last_reconcile));

    if let Some(since) = fs_dirty_since {
        let debounce_rem = FS_DEBOUNCE.saturating_sub(now.saturating_duration_since(since));
        wait = wait.min(debounce_rem);
    }
    if has_running {
        let stale_rem =
            STALE_TICK_INTERVAL.saturating_sub(now.saturating_duration_since(last_stale_check));
        wait = wait.min(stale_rem);
    }
    if cache_dirty {
        let flush_rem = match last_cache_write {
            Some(prev) => CACHE_DIRTY_THROTTLE.saturating_sub(now.saturating_duration_since(prev)),
            None => Duration::ZERO,
        };
        wait = wait.min(flush_rem);
    }
    wait.max(Duration::from_millis(10))
}

fn reconcile_completed_recent_dirty(
    slot: &RwLock<Arc<AgentSessionSnapshot>>,
    engine: &CodexSessionEngine,
    claude_engine: &ClaudeCodeSessionEngine,
    config: &AiSessionsConfig,
    now_ts: i64,
) -> bool {
    let prev = slot
        .read()
        .map(|g| g.completed_recent_count)
        .unwrap_or_else(|e| e.into_inner().completed_recent_count);
    let claude_sessions = claude_engine.sessions_vec();
    let fresh = engine.completed_recent_count(config, now_ts)
        + count_completed_recent(&claude_sessions, now_ts);
    fresh != prev
}

fn publish_snapshot(
    slot: &RwLock<Arc<AgentSessionSnapshot>>,
    engine: &CodexSessionEngine,
    claude_engine: &ClaudeCodeSessionEngine,
    config: &AiSessionsConfig,
    now_ts: i64,
    generation: u64,
) {
    let mut snap = engine.snapshot(config, now_ts, generation);
    let claude_sessions = claude_engine.sessions_vec();
    snap.claude_root_present = claude_engine.root_present();
    snap.filtered_subagent_count += claude_engine.filtered_subagent_count();
    if !claude_sessions.is_empty() {
        snap.sessions.extend(claude_sessions);
        snap.sessions.sort_by(|a, b| {
            a.phase
                .cmp(&b.phase)
                .then_with(|| b.updated_at_ts.cmp(&a.updated_at_ts))
                .then_with(|| a.key.thread_id.cmp(&b.key.thread_id))
        });
        snap.active_count = snap
            .sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Running)
            .count();
        snap.blocked_count = snap
            .sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Blocked)
            .count();
        snap.completed_recent_count = count_completed_recent(&snap.sessions, now_ts);
    }
    let mut guard = slot.write().unwrap_or_else(|e| e.into_inner());
    *guard = Arc::new(snap);
}

fn enqueue_transition_if_allowed(
    slot: &Mutex<VecDeque<SessionTransition>>,
    config: &AiSessionsConfig,
    tr: SessionTransition,
) {
    let allowed = match tr.to {
        SessionPhase::Completed => config.notify_on_complete,
        SessionPhase::Blocked => config.notify_on_blocked,
        _ => false,
    };
    if !allowed {
        return;
    }
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_QUEUED_TRANSITIONS {
        guard.pop_front();
    }
    guard.push_back(tr);
}

fn load_cache_file(path: &Path) -> Option<PersistedEngineCache> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > MAX_CACHE_READ_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn save_cache_file(path: &Path, engine: &CodexSessionEngine, write_counter: &AtomicU64) {
    let cache = engine.export_cache();
    if let Ok(bytes) = serde_json::to_vec(&cache) {
        if atomic_write(path, &bytes).is_ok() {
            write_counter.fetch_add(1, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentProvider, SessionHookKind, SessionKey};
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::atomic::AtomicUsize;

    static SERVICE_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct TempEnv(PathBuf);

    impl TempEnv {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-ai-sessions-svc-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(
                dir.join("codex")
                    .join("sessions")
                    .join("2026")
                    .join("11")
                    .join("28"),
            )
            .unwrap();
            Self(dir)
        }

        fn codex_root(&self) -> PathBuf {
            self.0.join("codex")
        }

        fn cache_path(&self) -> PathBuf {
            self.0.join("ai-sessions-v1.json")
        }

        fn rollout(&self, name: &str) -> PathBuf {
            self.codex_root()
                .join("sessions")
                .join("2026")
                .join("11")
                .join("28")
                .join(name)
        }
    }

    impl Drop for TempEnv {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        pred()
    }

    #[test]
    fn high_frequency_appends_do_not_rewrite_cache_on_every_append() {
        let _guard = SERVICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let env = TempEnv::new("low-write-amp");
        let now = Utc::now().timestamp();
        let file = env.rollout("rollout-2026-11-28-burst.jsonl");

        std::fs::write(
            &file,
            format!(
                "{{\"timestamp\":{},\"type\":\"session_meta\",\"payload\":{{\"id\":\"thread-burst\",\"cwd\":\"D:/work/demo-app\",\"originator\":\"codex_work_desktop\",\"source\":\"vscode\",\"thread_source\":\"user\"}}}}\n\
                 {{\"timestamp\":{},\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\",\"turn_id\":\"tb1\"}}}}\n",
                now - 20,
                now - 10
            ),
        )
        .unwrap();

        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let service = AiSessionService::try_start_with_paths(
            cfg,
            Some(env.codex_root()),
            env.cache_path(),
            || {},
        )
        .expect("service should start on AI_SESSIONS lane");

        assert!(wait_until(Duration::from_secs(3), || {
            service.snapshot().sessions.len() == 1
        }));
        let writes_after_cold = service.cache_write_count();
        assert_eq!(writes_after_cold, 1, "cold start writes cache at most once");

        // 高频追加 30 条非阶段跃迁事件（token_count / progress），并多次触发刷新
        for i in 1..=30 {
            {
                let mut f = OpenOptions::new().append(true).open(&file).unwrap();
                writeln!(
                    f,
                    "{{\"timestamp\":{},\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"turn_id\":\"tb1\",\"step\":{i}}}}}",
                    now + i
                )
                .unwrap();
            }
            if i % 6 == 0 {
                service.refresh_now();
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        assert!(wait_until(Duration::from_secs(3), || {
            service
                .snapshot()
                .sessions
                .first()
                .is_some_and(|s| s.updated_at_ts >= now + 30)
        }));

        // 30 次追加都在 30 秒节流窗口内且无阶段跃迁 -> 绝不可触发额外磁盘落盘！
        assert_eq!(
            service.cache_write_count(),
            writes_after_cold,
            "high-frequency non-transition appends must not amplify cache writes"
        );

        // 一旦发生阶段跃迁（Running -> Completed），立刻落盘 1 次并产生 1 条提醒
        {
            let mut f = OpenOptions::new().append(true).open(&file).unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{},\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"turn_id\":\"tb1\"}}}}",
                now + 35
            )
            .unwrap();
        }
        service.refresh_now();
        assert!(wait_until(Duration::from_secs(3), || {
            service
                .snapshot()
                .sessions
                .first()
                .is_some_and(|s| s.phase == SessionPhase::Completed)
        }));
        assert_eq!(service.cache_write_count(), writes_after_cold + 1);
        let trs = service.drain_transitions();
        assert_eq!(trs.len(), 1);
        assert_eq!(trs[0].to, SessionPhase::Completed);

        drop(service);
        assert_eq!(AI_SESSIONS.active(), 0);
        assert!(env.cache_path().is_file());
    }

    #[test]
    fn service_start_stop_releases_ai_sessions_lane_cleanly_with_monotonic_generation() {
        let _guard = SERVICE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(AI_SESSIONS.active(), 0);

        let env = TempEnv::new("lifecycle");
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let changes = Arc::new(AtomicUsize::new(0));
        let changes_bg = Arc::clone(&changes);

        let svc1 = AiSessionService::try_start_with_paths(
            cfg.clone(),
            Some(env.codex_root()),
            env.cache_path(),
            move || {
                changes_bg.fetch_add(1, Ordering::Relaxed);
            },
        )
        .expect("first service should acquire AI_SESSIONS lane");
        let gen1 = svc1.generation();
        assert_eq!(AI_SESSIONS.active(), 1);

        // 同通道并发上限为 1，第二个实例必须被拒绝返回 None
        assert!(
            AiSessionService::try_start_with_paths(
                cfg.clone(),
                Some(env.codex_root()),
                env.cache_path(),
                || {}
            )
            .is_none()
        );

        // 注入 Hook 事件可立刻唤醒工作线程并反映在快照与通知队列中
        let now = Utc::now().timestamp();
        svc1.ingest_hook_event(SessionHookEvent {
            key: SessionKey::new(AgentProvider::Codex, "thread-svc-1"),
            turn_id: Some("t1".into()),
            kind: SessionHookKind::TurnStarted,
            title: Some("后台测试会话".into()),
            cwd: Some("D:/work/demo-app".into()),
            reason: None,
            timestamp_ts: now,
        });
        assert!(wait_until(Duration::from_secs(2), || {
            svc1.snapshot()
                .sessions
                .iter()
                .any(|s| s.key.thread_id == "thread-svc-1" && s.phase == SessionPhase::Running)
        }));
        assert!(changes.load(Ordering::Relaxed) >= 1);

        // Drop 必须快速退出并彻底释放 AI_SESSIONS 通道（active == 0）
        let t_drop = Instant::now();
        drop(svc1);
        assert!(
            t_drop.elapsed() < Duration::from_secs(2),
            "service drop should wake and join promptly"
        );
        assert_eq!(AI_SESSIONS.active(), 0);

        // 再次启动应拿到严格更大的单调代次，且上次运行中的会话恢复为 Uncertain (is_stale_running)
        let svc2 = AiSessionService::try_start_with_paths(
            cfg,
            Some(env.codex_root()),
            env.cache_path(),
            || {},
        )
        .expect("second service should start after lane released");
        assert!(svc2.generation() > gen1);
        assert!(wait_until(Duration::from_secs(2), || {
            svc2.snapshot().sessions.iter().any(|s| {
                s.key.thread_id == "thread-svc-1"
                    && s.phase == SessionPhase::Uncertain
                    && s.is_stale_running
            })
        }));

        drop(svc2);
        assert_eq!(AI_SESSIONS.active(), 0);
    }

    #[test]
    fn reconcile_marks_snapshot_dirty_when_completed_recent_window_expires() {
        use crate::codex::COMPLETED_RECENT_SECS;

        let t0 = 1_796_000_000i64;
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let mut engine = CodexSessionEngine::new();
        let claude_engine = ClaudeCodeSessionEngine::new();
        let _ = engine.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-expire-1"),
                turn_id: Some("t1".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("完成待过期会话".into()),
                cwd: Some("D:/work/pawkit".into()),
                reason: None,
                timestamp_ts: t0,
            },
            true,
        );

        let slot = RwLock::new(Arc::new(AgentSessionSnapshot::default()));
        publish_snapshot(&slot, &engine, &claude_engine, &cfg, t0 + 10, 1);
        assert_eq!(slot.read().unwrap().completed_recent_count, 1);

        // 在最近完成窗口内无变化 -> 无需重发快照
        assert!(
            !reconcile_completed_recent_dirty(
                &slot,
                &engine,
                &claude_engine,
                &cfg,
                t0 + COMPLETED_RECENT_SECS,
            ),
            "within completed-recent window count stays 1"
        );

        // 超过最近完成窗口后，即使无文件变更也必须置脏并把 completed_recent_count 清零
        let after_expiry = t0 + COMPLETED_RECENT_SECS + 1;
        assert!(
            reconcile_completed_recent_dirty(&slot, &engine, &claude_engine, &cfg, after_expiry),
            "after completed-recent window expires reconcile must trigger snapshot republish"
        );
        publish_snapshot(&slot, &engine, &claude_engine, &cfg, after_expiry, 1);
        assert_eq!(slot.read().unwrap().completed_recent_count, 0);
        assert!(!reconcile_completed_recent_dirty(
            &slot,
            &engine,
            &claude_engine,
            &cfg,
            after_expiry + 60,
        ));
    }
}
