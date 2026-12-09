//! AI 会话后台托管服务（`AiSessionService`）：
//! - 受 `pawkit_core::runtime::AI_SESSIONS` 并发通道严格约束（单实例上限 1）；
//! - 进程级单调代次（`NEXT_AI_SESSIONS_GEN`），避免快速开关产生旧代次状态串写；
//! - 统一编排 Codex / Claude Code / Antigravity / Kiro / OpenCode / Cline / WorkBuddy / Cursor / Gemini CLI / Windsurf 与 Windows WPN AI Toast；
//! - 低写放大缓存落盘（`ai-sessions-v1.json`）：仅在 Codex 阶段跃迁、30 秒脏节流到期或优雅停机时原子写入；
//! - `Drop` 立即置位并触发 Win32 `stop_event`，取消挂起 I/O、停用 WPN 监听、刷盘脏缓存并干净 `join` 退出（0 泄漏线程 / 0 泄漏句柄）。

use crate::antigravity::{default_antigravity_roots, AntigravitySessionEngine};
use crate::claude_code::{count_completed_recent, ClaudeCodeSessionEngine};
use crate::codex::{CodexSessionEngine, PersistedEngineCache, WPN_BLOCKED_TTL_SECS};
use crate::extra_agents::{ExtraAgentsEngine, ExtraAgentsRoots};
use crate::kiro::{default_kiro_sessions_dir, KiroSessionEngine};
use crate::model::{
    AgentProvider, AgentSession, AgentSessionSnapshot, AiSessionsConfig, PhaseSource,
    SessionHookEvent, SessionKey, SessionOrigin, SessionPhase, SessionTransition,
};
use crate::watcher_win::{create_multi_watcher_pair, DirWatcher, WatchEvent, WatcherControl};
use crate::wpn_toasts::WpnAiToastWatcher;
use chrono::Utc;
use pawkit_core::fs_util::{atomic_write, claude_projects_dir, codex_root_dir, config_dir};
use pawkit_core::runtime::AI_SESSIONS;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const CACHE_FILE_NAME: &str = "ai-sessions-v1.json";
const MAX_CACHE_READ_BYTES: usize = 2 * 1024 * 1024;
const FS_DEBOUNCE: Duration = Duration::from_millis(200);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(60);
const SQLITE_EXTRA_POLL_ACTIVE: Duration = Duration::from_secs(5);
const SQLITE_EXTRA_POLL_IDLE: Duration = Duration::from_secs(15);
const STALE_TICK_INTERVAL: Duration = Duration::from_secs(15);
const CACHE_DIRTY_THROTTLE: Duration = Duration::from_secs(30);
const MAX_QUEUED_TRANSITIONS: usize = 64;
const WPN_SUPPRESS_AFTER_NATIVE_SECS: i64 = 15;
const NON_WPN_TRANSITION_DEDUP_SECS: i64 = 8;
const WPN_SESSION_SHADOW_SECS: i64 = 90;
/// 原生会话在 WPN 提问通知发出后超过该宽限秒数再有新进展/完成，即视为该 WPN 提问已被处理。
const WPN_NATIVE_SUPERSEDE_GRACE_SECS: i64 = 5;

static NEXT_AI_SESSIONS_GEN: AtomicU64 = AtomicU64::new(1);

enum ServiceCmd {
    UpdateConfig(AiSessionsConfig),
    IngestHook(Box<SessionHookEvent>),
    RefreshNow,
    WindowsNotificationAccess(bool),
}

#[derive(Clone, Debug, Default)]
struct ServiceRoots {
    codex_root: Option<PathBuf>,
    claude_root: Option<PathBuf>,
    antigravity_roots: Vec<PathBuf>,
    kiro_sessions_dir: Option<PathBuf>,
    extra_roots: ExtraAgentsRoots,
    enable_wpn_toasts: bool,
}

impl ServiceRoots {
    fn discover_default() -> Self {
        Self {
            codex_root: codex_root_dir(),
            claude_root: claude_projects_dir(),
            antigravity_roots: default_antigravity_roots(),
            kiro_sessions_dir: default_kiro_sessions_dir(),
            extra_roots: ExtraAgentsRoots::discover_default(),
            enable_wpn_toasts: true,
        }
    }

    fn has_multi_platform_roots(&self) -> bool {
        !self.antigravity_roots.is_empty()
            || self.kiro_sessions_dir.is_some()
            || !self.extra_roots.is_empty()
    }

    fn any_dir_exists(&self) -> bool {
        self.codex_root.as_ref().is_some_and(|p| p.is_dir())
            || self.claude_root.as_ref().is_some_and(|p| p.is_dir())
            || self.antigravity_roots.iter().any(|p| p.is_dir())
            || self.kiro_sessions_dir.as_ref().is_some_and(|p| p.is_dir())
            || !self.extra_roots.watch_dirs().is_empty()
    }

    /// 优先放入已存在目录，再补充顶层待出现目录，确保在 Win32 64 句柄限制内覆盖全部活跃平台。
    fn watch_dirs(&self) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(ref p) = self.codex_root {
            candidates.push(p.clone());
        }
        if let Some(ref p) = self.claude_root {
            candidates.push(p.clone());
        }
        for p in &self.antigravity_roots {
            candidates.push(p.clone());
        }
        if let Some(ref p) = self.kiro_sessions_dir {
            candidates.push(p.clone());
        }
        candidates.extend(self.extra_roots.watch_dirs());

        let mut existing = Vec::new();
        let mut missing = Vec::new();
        for p in candidates {
            if p.is_dir() {
                existing.push(p);
            } else {
                missing.push(p);
            }
        }
        existing.extend(missing);
        existing
    }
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
    /// 启动默认路径下的多平台 AI 会话后台服务（含全部主流本地引擎与 Windows WPN Toast 兜底）；
    /// 若 `AI_SESSIONS` 通道正忙则返回 `None`。
    pub fn try_start(
        config: AiSessionsConfig,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let roots = ServiceRoots::discover_default();
        let cache_path = config_dir().join(CACHE_FILE_NAME);
        Self::try_start_internal(config, roots, cache_path, on_change)
    }

    /// 使用显式 Codex 目录与缓存路径启动 AI 会话后台服务（完全隔离测试，不启用宿主 WPN Toast）。
    pub fn try_start_with_paths(
        config: AiSessionsConfig,
        codex_root: Option<PathBuf>,
        cache_path: PathBuf,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        Self::try_start_with_roots(config, codex_root, None, cache_path, on_change)
    }

    /// 使用显式 Codex 与 Claude Code 目录启动 AI 会话后台服务（完全隔离测试，不启用宿主 WPN Toast）。
    pub fn try_start_with_roots(
        config: AiSessionsConfig,
        codex_root: Option<PathBuf>,
        claude_root: Option<PathBuf>,
        cache_path: PathBuf,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let roots = ServiceRoots {
            codex_root,
            claude_root,
            antigravity_roots: Vec::new(),
            kiro_sessions_dir: None,
            extra_roots: ExtraAgentsRoots::default(),
            enable_wpn_toasts: false,
        };
        Self::try_start_internal(config, roots, cache_path, on_change)
    }

    fn try_start_internal(
        config: AiSessionsConfig,
        roots: ServiceRoots,
        cache_path: PathBuf,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let generation = NEXT_AI_SESSIONS_GEN.fetch_add(1, Ordering::Relaxed);
        let watch_dirs = roots.watch_dirs();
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
        let wpn_cmd_tx = cmd_tx.clone();
        let wpn_control = control.clone();

        let handle = AI_SESSIONS.spawn(move || {
            worker_main(WorkerContext {
                config,
                roots,
                cache_path,
                generation,
                watcher,
                cmd_rx,
                wpn_cmd_tx,
                wpn_control,
                snapshot_slot: snap_bg,
                transitions_slot: trans_bg,
                on_change: notify,
                cache_writes: writes_bg,
            });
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
        let _ = self.cmd_tx.send(ServiceCmd::IngestHook(Box::new(event)));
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

struct AllEngines {
    codex: CodexSessionEngine,
    claude: ClaudeCodeSessionEngine,
    antigravity: AntigravitySessionEngine,
    kiro: KiroSessionEngine,
    extra: ExtraAgentsEngine,
    hook_event_providers: Vec<AgentProvider>,
    system_notice_providers: Vec<AgentProvider>,
    windows_notifications_allowed: Option<bool>,
}

impl AllEngines {
    fn new() -> Self {
        Self {
            codex: CodexSessionEngine::new(),
            claude: ClaudeCodeSessionEngine::new(),
            antigravity: AntigravitySessionEngine::new(),
            kiro: KiroSessionEngine::new(),
            extra: ExtraAgentsEngine::new(),
            hook_event_providers: Vec::new(),
            system_notice_providers: Vec::new(),
            windows_notifications_allowed: None,
        }
    }

    fn has_running_sessions(&self) -> bool {
        self.codex.has_running_sessions()
            || self.claude.has_running_sessions()
            || self.antigravity.has_running_sessions()
            || self.kiro.has_running_sessions()
            || self.extra.has_running_sessions()
    }

    fn has_stale_watch_sessions(&self) -> bool {
        self.has_running_sessions() || self.codex.has_wpn_blocked_sessions()
    }

    fn any_extra_root_present(&self) -> bool {
        self.antigravity.root_present()
            || self.kiro.root_present()
            || self.extra.has_any_root()
    }
}

#[derive(Default)]
struct TransitionDeduper {
    recent: VecDeque<(SessionKey, SessionPhase, i64)>,
    recent_native: VecDeque<(AgentProvider, SessionPhase, i64)>,
}

impl TransitionDeduper {
    fn clear_session(&mut self, key: &SessionKey) {
        self.recent.retain(|(session, _, _)| session != key);
    }

    fn record_native(&mut self, tr: &SessionTransition) {
        self.recent_native.retain(|(_, _, ts)| {
            tr.timestamp_ts.abs_diff(*ts) <= WPN_SUPPRESS_AFTER_NATIVE_SECS as u64
        });
        if self.recent_native.len() >= 32 {
            self.recent_native.pop_front();
        }
        self.recent_native
            .push_back((tr.key.provider, tr.to, tr.timestamp_ts));
    }

    fn should_emit(&mut self, tr: &SessionTransition) -> bool {
        let is_wpn = is_wpn_thread_id(&tr.key.thread_id);
        self.recent_native.retain(|(_, _, ts)| {
            tr.timestamp_ts.abs_diff(*ts) <= WPN_SUPPRESS_AFTER_NATIVE_SECS as u64
        });
        if is_wpn {
            // Native session events never get suppressed by WPN, but once a native event has
            // already fired for the same (provider, phase), drop the redundant WPN toast shadow.
            if self
                .recent_native
                .iter()
                .any(|(provider, phase, _)| *provider == tr.key.provider && *phase == tr.to)
            {
                return false;
            }
        }
        // The card owns exact identity and can accept late text without replaying its banner.
        if tr.notice.as_ref().is_some_and(|notice| notice.has_identity()) {
            if !is_wpn {
                self.record_native(tr);
            }
            return true;
        }
        self.recent.retain(|(_, _, ts)| tr.timestamp_ts.abs_diff(*ts) <= NON_WPN_TRANSITION_DEDUP_SECS as u64);
        if self.recent.iter().any(|(key, phase, _)| key == &tr.key && *phase == tr.to) {
            return false;
        }
        if self.recent.len() >= 32 {
            self.recent.pop_front();
        }
        self.recent.push_back((tr.key.clone(), tr.to, tr.timestamp_ts));
        if !is_wpn {
            self.record_native(tr);
        }
        true
    }
}

fn is_wpn_thread_id(thread_id: &str) -> bool {
    thread_id.starts_with("wpn-")
}

struct WorkerContext {
    config: AiSessionsConfig,
    roots: ServiceRoots,
    cache_path: PathBuf,
    generation: u64,
    watcher: DirWatcher,
    cmd_rx: mpsc::Receiver<ServiceCmd>,
    wpn_cmd_tx: mpsc::Sender<ServiceCmd>,
    wpn_control: WatcherControl,
    snapshot_slot: Arc<RwLock<Arc<AgentSessionSnapshot>>>,
    transitions_slot: Arc<Mutex<VecDeque<SessionTransition>>>,
    on_change: Arc<dyn Fn() + Send + Sync>,
    cache_writes: Arc<AtomicU64>,
}

fn worker_main(ctx: WorkerContext) {
    let WorkerContext {
        mut config,
        roots,
        cache_path,
        generation,
        mut watcher,
        cmd_rx,
        wpn_cmd_tx,
        wpn_control,
        snapshot_slot,
        transitions_slot,
        on_change,
        cache_writes,
    } = ctx;
    let mut engines = AllEngines::new();
    let mut deduper = TransitionDeduper::default();
    let mut cold_scanned = false;
    let mut cache_dirty = false;
    let mut last_cache_write: Option<Instant> = None;

    // 仅在生产模式 `try_start` 中启用 Windows WPN AI Toast 兜底监听
    let wpn_watcher = if roots.enable_wpn_toasts {
        let access_tx = wpn_cmd_tx.clone();
        let access_control = wpn_control.clone();
        Some(WpnAiToastWatcher::start(
            config.enabled,
            move |ev| {
                let _ = wpn_cmd_tx.send(ServiceCmd::IngestHook(Box::new(ev)));
                wpn_control.wake();
            },
            move |allowed| {
                let _ = access_tx.send(ServiceCmd::WindowsNotificationAccess(allowed));
                access_control.wake();
            },
        ))
    } else {
        None
    };

    // 1. 静默恢复 Codex 持久化缓存（Running 自动降级为 Uncertain + is_stale_running = true）
    if let Some(cached) = load_cache_file(&cache_path) {
        engines.codex.restore_from_cache(cached);
    }

    // 2. 若初始配置已启用，立即执行一次冷启动有界扫描（绝不产生 SessionTransition 提醒）
    if config.enabled {
        let now_ts = Utc::now().timestamp();
        let mut codex_changed = false;
        if let Some(ref root) = roots.codex_root {
            let outcome = engines.codex.scan_codex_root(root, now_ts, true);
            codex_changed = outcome.state_changed || outcome.phase_changed;
        }
        if let Some(ref croot) = roots.claude_root {
            let _ = engines.claude.scan_projects_dir(croot, now_ts, true);
        }
        if !roots.antigravity_roots.is_empty() {
            let _ = engines
                .antigravity
                .scan_roots(&roots.antigravity_roots, now_ts, true);
        }
        if let Some(ref kroot) = roots.kiro_sessions_dir {
            let _ = engines.kiro.scan_sessions_dir(kroot, now_ts, true);
        }
        if !roots.extra_roots.is_empty() {
            let _ = engines.extra.scan(&roots.extra_roots, now_ts, true);
        }
        if codex_changed {
            save_cache_file(&cache_path, &engines.codex, &cache_writes);
        }
        last_cache_write = Some(Instant::now());
        cold_scanned = true;
        publish_snapshot(&snapshot_slot, &engines, &config, now_ts, generation);
        on_change();
    } else {
        publish_snapshot(
            &snapshot_slot,
            &engines,
            &config,
            Utc::now().timestamp(),
            generation,
        );
    }

    let mut fs_dirty_since: Option<Instant> = None;
    let mut last_reconcile = Instant::now();
    let mut last_extra_poll = Instant::now();
    let mut last_stale_check = Instant::now();

    while !watcher.is_stopped() {
        let now_inst = Instant::now();
        let mut run_scan = false;
        let mut run_extra_poll = false;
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
                        let mut queue = transitions_slot.lock().unwrap_or_else(|err| err.into_inner());
                        queue.retain_mut(|transition| prepare_transition(&config, transition));
                    }
                    if let Some(ref wpn) = wpn_watcher {
                        wpn.set_enabled(config.enabled);
                    }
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
                    let mut ev = *ev;
                    let is_cold = !cold_scanned;
                    let is_wpn = is_wpn_thread_id(&ev.key.thread_id);
                    if !config.enabled {
                        continue;
                    }
                    let received = if is_wpn {
                        &mut engines.system_notice_providers
                    } else {
                        &mut engines.hook_event_providers
                    };
                    if !received.contains(&ev.key.provider) {
                        received.push(ev.key.provider);
                        snap_dirty = true;
                    }
                    if let Some(notice) = &mut ev.notice {
                        if !config.permits_preview(ev.key.provider) {
                            notice.clear_text();
                        }
                        if !config.permits_explicit_summary() {
                            notice.clear_explicit_summary();
                        }
                    }
                    if !is_wpn && ev.kind == crate::model::SessionHookKind::TurnStarted {
                        deduper.clear_session(&ev.key);
                    }
                    if matches!(
                        ev.kind,
                        crate::model::SessionHookKind::TurnComplete
                            | crate::model::SessionHookKind::TurnAborted
                            | crate::model::SessionHookKind::TurnStarted
                            | crate::model::SessionHookKind::RequestResolved
                    ) && engines
                        .codex
                        .clear_stale_wpn_blocked(ev.key.provider, ev.timestamp_ts)
                    {
                        snap_dirty = true;
                    }
                    let (tr, phase_changed, state_changed) =
                        engines.codex.apply_hook_event_detailed(ev, is_cold);
                    if let Some(transition) = tr {
                        if deduper.should_emit(&transition) {
                            enqueue_transition_if_allowed(&transitions_slot, &config, transition);
                            snap_dirty = true;
                        }
                    }
                    if phase_changed {
                        if !is_wpn {
                            phase_transitioned = true;
                            cache_dirty = true;
                        }
                        snap_dirty = true;
                    } else if state_changed {
                        if !is_wpn {
                            cache_dirty = true;
                        }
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
                ServiceCmd::WindowsNotificationAccess(allowed) => {
                    engines.windows_notifications_allowed = Some(allowed);
                    snap_dirty = true;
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

        // 检查 60s 全量元数据兜底对账
        if config.enabled
            && now_inst.saturating_duration_since(last_reconcile) >= RECONCILE_INTERVAL
        {
            run_scan = true;
            scan_is_cold = !cold_scanned;
        }

        // 检查 5s / 15s 轻量 SQLite / 扩展平台指纹轮询（不触碰 Codex 缓存，零写放大）
        let extra_interval = if engines.any_extra_root_present()
            || engines.extra.has_pending_quiescence()
        {
            SQLITE_EXTRA_POLL_ACTIVE
        } else {
            SQLITE_EXTRA_POLL_IDLE
        };
        if !run_scan
            && config.enabled
            && roots.has_multi_platform_roots()
            && now_inst.saturating_duration_since(last_extra_poll) >= extra_interval
        {
            run_extra_poll = true;
            scan_is_cold = !cold_scanned;
        }

        if run_scan && config.enabled {
            let now_ts = Utc::now().timestamp();
            let was_cold_scanned = cold_scanned;

            if let Some(ref root) = roots.codex_root {
                let outcome = engines.codex.scan_codex_root(root, now_ts, scan_is_cold);
                for tr in outcome.transitions {
                    if deduper.should_emit(&tr) {
                        enqueue_transition_if_allowed(&transitions_slot, &config, tr);
                    }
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
            if let Some(ref croot) = roots.claude_root {
                let outcome = engines.claude.scan_projects_dir(croot, now_ts, scan_is_cold);
                for tr in outcome.transitions {
                    if deduper.should_emit(&tr) {
                        enqueue_transition_if_allowed(&transitions_slot, &config, tr);
                    }
                }
                if outcome.phase_changed || outcome.state_changed {
                    snap_dirty = true;
                }
            }
            if poll_multi_platform_engines(
                &mut engines,
                &roots,
                now_ts,
                scan_is_cold,
                &config,
                &transitions_slot,
                &mut deduper,
            ) {
                snap_dirty = true;
            }
            if clear_superseded_wpn_blocked(&mut engines) {
                snap_dirty = true;
            }

            cold_scanned = true;
            last_reconcile = Instant::now();
            last_extra_poll = last_reconcile;
            last_stale_check = last_reconcile;
            if !was_cold_scanned {
                snap_dirty = true;
            }
            if !snap_dirty
                && reconcile_completed_recent_dirty(&snapshot_slot, &engines, &config, now_ts)
            {
                snap_dirty = true;
            }
        } else if run_extra_poll && config.enabled {
            let now_ts = Utc::now().timestamp();
            if poll_multi_platform_engines(
                &mut engines,
                &roots,
                now_ts,
                scan_is_cold,
                &config,
                &transitions_slot,
                &mut deduper,
            ) {
                snap_dirty = true;
            }
            if clear_superseded_wpn_blocked(&mut engines) {
                snap_dirty = true;
            }
            last_extra_poll = Instant::now();
        } else if config.enabled
            && engines.has_stale_watch_sessions()
            && now_inst.saturating_duration_since(last_stale_check) >= STALE_TICK_INTERVAL
        {
            let now_ts = Utc::now().timestamp();
            if engines.codex.tick_stale(now_ts) {
                phase_transitioned = true;
                cache_dirty = true;
                snap_dirty = true;
            }
            if engines.claude.tick_stale(now_ts)
                | engines.antigravity.tick_stale(now_ts)
                | engines.kiro.tick_stale(now_ts)
                | engines.extra.tick_stale(now_ts)
            {
                snap_dirty = true;
            }
            last_stale_check = Instant::now();
        }

        // 低写放大落盘策略：仅在阶段跃迁，或脏数据且距上次落盘已满 30 秒时写入（先落盘再发布快照，消除竞态）
        let throttle_elapsed = last_cache_write.is_none_or(|prev| {
            Instant::now().saturating_duration_since(prev) >= CACHE_DIRTY_THROTTLE
        });
        if phase_transitioned || (cache_dirty && throttle_elapsed) {
            save_cache_file(&cache_path, &engines.codex, &cache_writes);
            cache_dirty = false;
            last_cache_write = Some(Instant::now());
        }

        if snap_dirty {
            let now_ts = Utc::now().timestamp();
            publish_snapshot(&snapshot_slot, &engines, &config, now_ts, generation);
            on_change();
        }

        if watcher.is_stopped() {
            break;
        }

        let wait_timeout = compute_next_wait(
            config.enabled,
            fs_dirty_since,
            last_reconcile,
            last_extra_poll,
            roots.has_multi_platform_roots(),
            extra_interval,
            last_stale_check,
            engines.has_stale_watch_sessions(),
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
                if config.enabled && roots.any_dir_exists() {
                    fs_dirty_since.get_or_insert_with(Instant::now);
                }
            }
            WatchEvent::Timeout => {}
        }
    }

    // 先停用 WPN Toast 监听线程，再刷盘未提交的脏缓存
    drop(wpn_watcher);
    if cache_dirty {
        save_cache_file(&cache_path, &engines.codex, &cache_writes);
    }
}

fn poll_multi_platform_engines(
    engines: &mut AllEngines,
    roots: &ServiceRoots,
    now_ts: i64,
    is_cold: bool,
    config: &AiSessionsConfig,
    transitions_slot: &Mutex<VecDeque<SessionTransition>>,
    deduper: &mut TransitionDeduper,
) -> bool {
    let mut dirty = false;
    if !roots.antigravity_roots.is_empty() {
        let out = engines
            .antigravity
            .scan_roots(&roots.antigravity_roots, now_ts, is_cold);
        for tr in out.transitions {
            if deduper.should_emit(&tr) {
                enqueue_transition_if_allowed(transitions_slot, config, tr);
            }
        }
        if out.state_changed || out.phase_changed {
            dirty = true;
        }
    }
    if let Some(ref kroot) = roots.kiro_sessions_dir {
        let out = engines.kiro.scan_sessions_dir(kroot, now_ts, is_cold);
        for tr in out.transitions {
            if deduper.should_emit(&tr) {
                enqueue_transition_if_allowed(transitions_slot, config, tr);
            }
        }
        if out.state_changed || out.phase_changed {
            dirty = true;
        }
    }
    if !roots.extra_roots.is_empty() {
        let out = engines.extra.scan(&roots.extra_roots, now_ts, is_cold);
        for tr in out.transitions {
            if deduper.should_emit(&tr) {
                enqueue_transition_if_allowed(transitions_slot, config, tr);
            }
        }
        if out.state_changed || out.phase_changed {
            dirty = true;
        }
    }
    dirty
}

#[allow(clippy::too_many_arguments)]
fn compute_next_wait(
    enabled: bool,
    fs_dirty_since: Option<Instant>,
    last_reconcile: Instant,
    last_extra_poll: Instant,
    has_multi_platform_roots: bool,
    extra_interval: Duration,
    last_stale_check: Instant,
    has_running: bool,
    cache_dirty: bool,
    last_cache_write: Option<Instant>,
) -> Duration {
    if !enabled {
        return Duration::from_secs(60);
    }
    let now = Instant::now();
    let mut wait =
        RECONCILE_INTERVAL.saturating_sub(now.saturating_duration_since(last_reconcile));

    if has_multi_platform_roots {
        let extra_rem =
            extra_interval.saturating_sub(now.saturating_duration_since(last_extra_poll));
        wait = wait.min(extra_rem);
    }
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

/// 当原生引擎已观测到某平台更新的会话进展时，物理清理内存里已被越过的旧 `wpn-*` `Blocked` 影子卡。
fn clear_superseded_wpn_blocked(engines: &mut AllEngines) -> bool {
    if !engines.codex.has_wpn_blocked_sessions() {
        return false;
    }
    let mut latest_by_provider: HashMap<AgentProvider, i64> = HashMap::new();
    for batch in [
        engines.claude.sessions_vec(),
        engines.antigravity.sessions_vec(),
        engines.kiro.sessions_vec(),
        engines.extra.sessions_vec(),
    ] {
        for s in batch {
            latest_by_provider
                .entry(s.key.provider)
                .and_modify(|ts| *ts = (*ts).max(s.updated_at_ts))
                .or_insert(s.updated_at_ts);
        }
    }
    let mut changed = false;
    for (provider, max_nat_ts) in latest_by_provider {
        let cutoff = max_nat_ts.saturating_sub(WPN_NATIVE_SUPERSEDE_GRACE_SECS + 1);
        if engines.codex.clear_stale_wpn_blocked(provider, cutoff) {
            changed = true;
        }
    }
    changed
}

fn reconcile_completed_recent_dirty(
    slot: &RwLock<Arc<AgentSessionSnapshot>>,
    engines: &AllEngines,
    config: &AiSessionsConfig,
    now_ts: i64,
) -> bool {
    let (prev_completed, prev_blocked, prev_len) = slot
        .read()
        .map(|g| (g.completed_recent_count, g.blocked_count, g.sessions.len()))
        .unwrap_or_else(|e| {
            let g = e.into_inner();
            (g.completed_recent_count, g.blocked_count, g.sessions.len())
        });
    let merged = build_merged_snapshot(engines, config, now_ts, 0);
    merged.completed_recent_count != prev_completed
        || merged.blocked_count != prev_blocked
        || merged.sessions.len() != prev_len
}

fn build_merged_snapshot(
    engines: &AllEngines,
    config: &AiSessionsConfig,
    now_ts: i64,
    generation: u64,
) -> AgentSessionSnapshot {
    let mut snap = engines.codex.snapshot(config, now_ts, generation);
    snap.claude_root_present = engines.claude.root_present();
    snap.filtered_subagent_count += engines.claude.filtered_subagent_count();

    let mut by_key: HashMap<SessionKey, AgentSession> =
        HashMap::with_capacity(snap.sessions.len() + 16);
    for s in snap.sessions.drain(..) {
        by_key.insert(s.key.clone(), s);
    }

    let native_batches = [
        engines.claude.sessions_vec(),
        engines.antigravity.sessions_vec(),
        engines.kiro.sessions_vec(),
        engines.extra.sessions_vec(),
    ];
    for batch in native_batches {
        for native in batch {
            match by_key.get_mut(&native.key) {
                Some(existing) => {
                    let hook_authoritative = existing.phase_source == PhaseSource::Hook
                        && existing.updated_at_ts.saturating_add(5) >= native.updated_at_ts;
                    if hook_authoritative {
                        if existing.cwd.is_none() && native.cwd.is_some() {
                            existing.cwd = native.cwd;
                            existing.project_name = native.project_name;
                        }
                        if existing.origin == SessionOrigin::Unknown
                            && native.origin != SessionOrigin::Unknown
                        {
                            existing.origin = native.origin;
                        }
                    } else {
                        *existing = native;
                    }
                }
                None => {
                    by_key.insert(native.key.clone(), native);
                }
            }
        }
    }

    let native_summary: Vec<(AgentProvider, String, SessionPhase, i64)> = by_key
        .values()
        .filter(|s| !is_wpn_thread_id(&s.key.thread_id))
        .map(|s| {
            (
                s.key.provider,
                s.title.to_ascii_lowercase(),
                s.phase,
                s.updated_at_ts,
            )
        })
        .collect();

    let mut sessions: Vec<AgentSession> = by_key
        .into_values()
        .filter(|s| {
            if !is_wpn_thread_id(&s.key.thread_id) {
                return true;
            }
            if s.phase == SessionPhase::Blocked
                && now_ts.saturating_sub(s.updated_at_ts) > WPN_BLOCKED_TTL_SECS
            {
                return false;
            }
            let wpn_title = s.title.to_ascii_lowercase();
            let shadowed =
                native_summary
                    .iter()
                    .any(|(prov, nat_title, nat_phase, nat_ts)| {
                        *prov == s.key.provider
                            && (matches!(nat_phase, SessionPhase::Running | SessionPhase::Blocked)
                                || nat_title == &wpn_title
                                || nat_title.contains(&wpn_title)
                                || wpn_title.contains(nat_title.as_str())
                                || s.updated_at_ts.abs_diff(*nat_ts)
                                    <= WPN_SESSION_SHADOW_SECS as u64
                                || (s.phase == SessionPhase::Blocked
                                    && *nat_ts
                                        > s.updated_at_ts
                                            .saturating_add(WPN_NATIVE_SUPERSEDE_GRACE_SECS)))
                    });
            !shadowed
        })
        .collect();

    sessions.sort_by(|a, b| {
        a.phase
            .cmp(&b.phase)
            .then_with(|| b.updated_at_ts.cmp(&a.updated_at_ts))
            .then_with(|| a.key.thread_id.cmp(&b.key.thread_id))
    });

    snap.active_count = sessions
        .iter()
        .filter(|s| s.phase == SessionPhase::Running)
        .count();
    snap.blocked_count = sessions
        .iter()
        .filter(|s| s.phase == SessionPhase::Blocked)
        .count();
    snap.completed_recent_count = count_completed_recent(&sessions, now_ts);
    snap.unknown_origin_count = sessions
        .iter()
        .filter(|s| s.origin == SessionOrigin::Unknown)
        .count();
    snap.sessions = sessions;

    let mut detected = Vec::new();
    let mut push_unique = |p: AgentProvider| {
        if !detected.contains(&p) {
            detected.push(p);
        }
    };
    if snap.codex_root_present {
        push_unique(AgentProvider::Codex);
    }
    if snap.claude_root_present {
        push_unique(AgentProvider::ClaudeCode);
    }
    if engines.antigravity.root_present() {
        push_unique(AgentProvider::Antigravity);
    }
    if engines.kiro.root_present() {
        push_unique(AgentProvider::Kiro);
    }
    for &p in engines.extra.detected_providers() {
        push_unique(p);
    }
    snap.any_root_present =
        snap.codex_root_present || snap.claude_root_present || !detected.is_empty();
    snap.detected_providers = detected;
    snap.hook_event_providers.clone_from(&engines.hook_event_providers);
    snap.system_notice_providers.clone_from(&engines.system_notice_providers);
    snap.windows_notifications_allowed = engines.windows_notifications_allowed;

    snap
}

fn publish_snapshot(
    slot: &RwLock<Arc<AgentSessionSnapshot>>,
    engines: &AllEngines,
    config: &AiSessionsConfig,
    now_ts: i64,
    generation: u64,
) {
    let snap = build_merged_snapshot(engines, config, now_ts, generation);
    let mut guard = slot.write().unwrap_or_else(|e| e.into_inner());
    *guard = Arc::new(snap);
}

fn prepare_transition(config: &AiSessionsConfig, transition: &mut SessionTransition) -> bool {
    use crate::notice::SessionNoticeKind as Kind;
    let provider = transition.key.provider;
    let kind = if let Some(notice) = &mut transition.notice {
        if !notice.has_identity() || is_wpn_thread_id(&transition.key.thread_id) {
            notice.clear_all_content();
        } else {
            if !config.permits_preview(provider) {
                notice.clear_text();
            }
            if !config.permits_explicit_summary() {
                notice.clear_explicit_summary();
            }
        }
        notice.kind
    } else {
        match transition.to {
            SessionPhase::Blocked => Kind::Waiting,
            SessionPhase::Completed => Kind::Completed,
            _ => return false,
        }
    };
    config.permits_notice(provider, kind)
}

fn enqueue_transition_if_allowed(
    slot: &Mutex<VecDeque<SessionTransition>>,
    config: &AiSessionsConfig,
    mut tr: SessionTransition,
) {
    if !prepare_transition(config, &mut tr) {
        return;
    }
    let mut queue = slot.lock().unwrap_or_else(|err| err.into_inner());
    if queue.len() >= MAX_QUEUED_TRANSITIONS {
        let replaceable = queue.iter().position(|t| t.to == SessionPhase::Completed);
        if let Some(index) = replaceable {
            queue.remove(index);
        } else if tr.to == SessionPhase::Completed {
            return;
        } else {
            queue.pop_front();
        }
    }
    queue.push_back(tr);
}

fn load_cache_file(path: &Path) -> Option<PersistedEngineCache> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > MAX_CACHE_READ_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn save_cache_file(path: &Path, engine: &CodexSessionEngine, write_counter: &AtomicU64) {
    let mut cache = engine.export_cache();
    cache
        .sessions
        .retain(|r| !r.session.key.thread_id.starts_with("wpn-"));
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
            notice: None,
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
        let mut engines = AllEngines::new();
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-expire-1"),
                turn_id: Some("t1".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("完成待过期会话".into()),
                cwd: Some("D:/work/pawkit".into()),
                reason: None,
                notice: None,
                timestamp_ts: t0,
            },
            true,
        );

        let slot = RwLock::new(Arc::new(AgentSessionSnapshot::default()));
        publish_snapshot(&slot, &engines, &cfg, t0 + 10, 1);
        assert_eq!(slot.read().unwrap().completed_recent_count, 1);

        // 在最近完成窗口内无变化 -> 无需重发快照
        assert!(
            !reconcile_completed_recent_dirty(&slot, &engines, &cfg, t0 + COMPLETED_RECENT_SECS),
            "within completed-recent window count stays 1"
        );

        // 超过最近完成窗口后，即使无文件变更也必须置脏并把 completed_recent_count 清零
        let after_expiry = t0 + COMPLETED_RECENT_SECS + 1;
        assert!(
            reconcile_completed_recent_dirty(&slot, &engines, &cfg, after_expiry),
            "after completed-recent window expires reconcile must trigger snapshot republish"
        );
        publish_snapshot(&slot, &engines, &cfg, after_expiry, 1);
        assert_eq!(slot.read().unwrap().completed_recent_count, 0);
        assert!(!reconcile_completed_recent_dirty(
            &slot,
            &engines,
            &cfg,
            after_expiry + 60,
        ));
    }

    #[test]
    fn multi_platform_snapshot_merges_detected_providers_and_dedups_wpn_without_hiding_trae() {
        let env = TempEnv::new("multi-merge");
        let now = Utc::now().timestamp();
        let kiro_dir = env.0.join("kiro_sessions");
        let kiro_sess = kiro_dir.join("ws1").join("sess_k1");
        std::fs::create_dir_all(&kiro_sess).unwrap();
        std::fs::write(
            kiro_sess.join("session.json"),
            format!(
                r#"{{"id":"sess_k1","title":"重构认证","workspacePaths":["D:\\work\\pawkit"],"lastModifiedAt":{},"status":"in_progress"}}"#,
                now - 5
            ),
        )
        .unwrap();

        let mut engines = AllEngines::new();
        let _ = engines.codex.scan_codex_root(&env.codex_root(), now, true);
        let _ = engines.kiro.scan_sessions_dir(&kiro_dir, now, true);

        // 注入一条 Kiro 同名 WPN Toast（应被原生 Kiro 会话遮蔽不重复展示）与一条 Trae WPN Toast（无原生引擎，必须展示）
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Kiro, "wpn-kiro-abcdef123456"),
                turn_id: None,
                kind: SessionHookKind::TurnComplete,
                title: Some("重构认证".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now,
            },
            true,
        );
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Trae, "wpn-trae-112233445566"),
                turn_id: None,
                kind: SessionHookKind::TurnComplete,
                title: Some("Builder 任务完成".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now,
            },
            true,
        );

        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };
        let snap = build_merged_snapshot(&engines, &cfg, now, 7);
        assert!(snap.any_root_present);
        assert!(snap.has_any_root());
        assert!(snap.codex_root_present);
        assert!(snap.detected_providers.contains(&AgentProvider::Codex));
        assert!(snap.detected_providers.contains(&AgentProvider::Kiro));

        // 列表中应包含原生 Kiro + WPN Trae，且 Kiro WPN 影子卡被去重
        assert_eq!(snap.sessions.len(), 2);
        assert!(snap
            .sessions
            .iter()
            .any(|s| s.key.provider == AgentProvider::Kiro && s.key.thread_id == "sess_k1"));
        assert!(snap
            .sessions
            .iter()
            .any(|s| s.key.provider == AgentProvider::Trae && s.title == "Builder 任务完成"));

        // 跃迁去重：
        // 1) WPN 与原生事件的身份独立。
        let mut deduper = TransitionDeduper::default();
        let tr_kiro_wpn = SessionTransition {
            key: SessionKey::new(AgentProvider::Kiro, "wpn-kiro-001"),
            title: "Agent Execution Complete".into(),
            project_name: String::new(),
            from: SessionPhase::Uncertain,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now,
        };
        let tr_kiro_native = SessionTransition {
            key: SessionKey::new(AgentProvider::Kiro, "sess_real_1"),
            title: "重构认证模块".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now + 6,
        };
        assert!(deduper.should_emit(&tr_kiro_wpn));
        assert!(
            deduper.should_emit(&tr_kiro_native),
            "A system notification must never suppress a different session solely by provider and time"
        );
        // Native-first suppresses a redundant WPN toast shadow for the same (provider, phase) within 15s.
        let tr_kiro_wpn_after = SessionTransition {
            key: SessionKey::new(AgentProvider::Kiro, "wpn-kiro-002"),
            title: "Agent Execution Complete".into(),
            project_name: String::new(),
            from: SessionPhase::Uncertain,
            to: SessionPhase::Completed,
            reason: None,
            notice: Some(crate::notice::SessionNotice::new(
                crate::notice::SessionNoticeKind::Completed,
                Some("wpn-2-100"),
                None,
            )),
            timestamp_ts: now + 9,
        };
        assert!(
            !deduper.should_emit(&tr_kiro_wpn_after),
            "Redundant WPN toast shadow after a native transition must be suppressed"
        );

        // 2) 同名会话的不同 ID 保持独立。
        let tr_claude_hook = SessionTransition {
            key: SessionKey::new(AgentProvider::ClaudeCode, "sess-hook-fallback"),
            title: "修复 SQLite 只读锁".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now,
        };
        let tr_claude_jsonl = SessionTransition {
            key: SessionKey::new(AgentProvider::ClaudeCode, "claude-native-uuid"),
            title: "修复 SQLite 只读锁".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now + 3,
        };
        assert!(deduper.should_emit(&tr_claude_hook));
        assert!(
            deduper.should_emit(&tr_claude_jsonl),
            "Matching display titles must not suppress independent sessions"
        );

        // 3) 两个独立并发原生会话（不同 thread_id、不同任务标题）绝不互相吞掉
        let tr_codex_a = SessionTransition {
            key: SessionKey::new(AgentProvider::Codex, "thread-a"),
            title: "任务 A".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now,
        };
        let tr_codex_b = SessionTransition {
            key: SessionKey::new(AgentProvider::Codex, "thread-b"),
            title: "任务 B".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now + 1,
        };
        assert!(deduper.should_emit(&tr_codex_a));
        assert!(deduper.should_emit(&tr_codex_b));

        // WPN shadows never enter the persistent cache.
        let cache_file = env.cache_path();
        let writes = AtomicU64::new(0);
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-real-persist"),
                turn_id: Some("tp-1".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("持久化会话".into()),
                cwd: Some("D:/work/pawkit".into()),
                reason: None,
                notice: None,
                timestamp_ts: now,
            },
            true,
        );
        save_cache_file(&cache_file, &engines.codex, &writes);
        let loaded = load_cache_file(&cache_file).expect("cache file must load");
        assert!(
            loaded
                .sessions
                .iter()
                .all(|r| !r.session.key.thread_id.starts_with("wpn-")),
            "wpn-* synthetic sessions must never be persisted to ai-sessions-v1.json"
        );
        assert!(loaded
            .sessions
            .iter()
            .any(|r| r.session.key.thread_id == "thread-real-persist"));
    }

    #[test]
    fn prepare_transition_keeps_explicit_summary_when_preview_is_off_and_clears_on_wpn_or_toggle() {
        use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
        let long_reply = format!("{}\n小兜：发现 2 处告警已修完", "前置详情。".repeat(260));
        let make_tr = |thread_id: &str| SessionTransition {
            key: SessionKey::new(AgentProvider::Codex, thread_id),
            title: "代码审查".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: Some(
                SessionNotice::new(Kind::Completed, Some("turn-1"), None)
                    .with_completed_reply(Some(&long_reply)),
            ),
            timestamp_ts: 1_000,
        };

        // Preview OFF + conclusion line ON -> text cleared, explicit_summary preserved
        let mut cfg = AiSessionsConfig {
            enabled: true,
            preview_text: false,
            extract_conclusion_line: true,
            ..Default::default()
        };
        let mut tr = make_tr("real-thread-1");
        assert!(prepare_transition(&cfg, &mut tr));
        let n = tr.notice.as_ref().unwrap();
        assert!(n.text.is_none());
        assert_eq!(n.explicit_summary.as_deref(), Some("发现 2 处告警已修完"));

        // Conclusion line OFF -> explicit_summary cleared too
        cfg.extract_conclusion_line = false;
        let mut tr_off = make_tr("real-thread-2");
        assert!(prepare_transition(&cfg, &mut tr_off));
        assert!(tr_off.notice.as_ref().unwrap().explicit_summary.is_none());

        // WPN synthetic thread -> both cleared even when switches are ON
        cfg.preview_text = true;
        cfg.extract_conclusion_line = true;
        let mut tr_wpn = make_tr("wpn-codex-1");
        assert!(prepare_transition(&cfg, &mut tr_wpn));
        let n_wpn = tr_wpn.notice.as_ref().unwrap();
        assert!(n_wpn.text.is_none());
        assert!(n_wpn.explicit_summary.is_none());
    }

    #[test]
    fn wpn_blocked_question_is_cleared_by_later_completion_native_progress_and_ttl() {
        let t0 = 1_796_780_000i64;
        let cfg = AiSessionsConfig {
            enabled: true,
            ..Default::default()
        };

        // 1. 复现 Antigravity 真实场景：提问 Toast（标题为问题正文）与原生会话标题完全不同；
        //    8 分钟后原生会话已完成（超过 90 秒窗口），旧的 wpn-* Blocked 影子卡不得复活为「等待操作」。
        let mut engines = AllEngines::new();
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Antigravity, "wpn-antigravity-question01"),
                turn_id: Some("wpn-34862-1".into()),
                kind: SessionHookKind::QuestionPending,
                title: Some("你想如何把 D:\\documents\\交易 的抓取与手册联动起来？".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: t0,
            },
            true,
        );
        // 同一时刻尚未有任何原生进展或完成通知 -> 仍可作为及时提醒展示
        let snap_waiting = build_merged_snapshot(&engines, &cfg, t0 + 30, 1);
        assert_eq!(snap_waiting.blocked_count, 1);

        // 注入一条更晚完成的原生 Antigravity 会话（不同标题，且间隔 > 90s）
        let _ = engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Antigravity, "8f86029c-a81d-4ca0"),
                turn_id: Some("t-done".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("交易手册网页设计优化方案".into()),
                cwd: Some("D:\\idea\\trade".into()),
                reason: None,
                notice: None,
                timestamp_ts: t0 + 300,
            },
            true,
        );
        let snap_after_native = build_merged_snapshot(&engines, &cfg, t0 + 360, 2);
        assert_eq!(
            snap_after_native.blocked_count, 0,
            "native completion strictly after WPN question must supersede stale wpn-* Blocked card"
        );
        assert!(
            !snap_after_native
                .sessions
                .iter()
                .any(|s| s.key.thread_id == "wpn-antigravity-question01"),
            "stale WPN question shadow must be filtered out: {:?}",
            snap_after_native.sessions
        );

        // 2. 纯 WPN 平台（如 Trae，无原生引擎）：提问后收到不同标题的完成 Toast -> clear_stale_wpn_blocked 立即清理旧提问
        let mut trae_engines = AllEngines::new();
        let _ = trae_engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Trae, "wpn-trae-q1"),
                turn_id: Some("wpn-1-1".into()),
                kind: SessionHookKind::QuestionPending,
                title: Some("是否允许执行迁移脚本？".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: t0,
            },
            true,
        );
        assert!(trae_engines.codex.has_wpn_blocked_sessions());
        assert!(trae_engines
            .codex
            .clear_stale_wpn_blocked(AgentProvider::Trae, t0 + 180));
        let _ = trae_engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Trae, "wpn-trae-done1"),
                turn_id: Some("wpn-2-2".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("Builder 任务完成".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: t0 + 180,
            },
            true,
        );
        let snap_trae = build_merged_snapshot(&trae_engines, &cfg, t0 + 190, 3);
        assert_eq!(snap_trae.blocked_count, 0);
        assert_eq!(snap_trae.sessions.len(), 1);
        assert_eq!(snap_trae.sessions[0].phase, SessionPhase::Completed);

        // 3. 孤立无后续的 WPN 提问超过 WPN_BLOCKED_TTL_SECS 自动过期，而真实原生 Blocked 不受影响
        let mut ttl_engines = AllEngines::new();
        let _ = ttl_engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Trae, "wpn-trae-orphan"),
                turn_id: Some("wpn-3-1".into()),
                kind: SessionHookKind::QuestionPending,
                title: Some("长时间未回复的孤立提问".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: t0,
            },
            true,
        );
        let _ = ttl_engines.codex.apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "real-codex-thread"),
                turn_id: Some("turn-1".into()),
                kind: SessionHookKind::QuestionPending,
                title: Some("原生真实等待会话".into()),
                cwd: Some("D:\\idea\\pawkit".into()),
                reason: None,
                notice: None,
                timestamp_ts: t0,
            },
            true,
        );
        let expired_now = t0 + WPN_BLOCKED_TTL_SECS + 10;
        assert!(ttl_engines.codex.tick_stale(expired_now));
        let snap_ttl = build_merged_snapshot(&ttl_engines, &cfg, expired_now, 4);
        assert_eq!(
            snap_ttl.blocked_count, 1,
            "only real native Blocked session should remain after WPN TTL expires"
        );
        assert!(snap_ttl
            .sessions
            .iter()
            .any(|s| s.key.thread_id == "real-codex-thread" && s.phase == SessionPhase::Blocked));
        assert!(!snap_ttl
            .sessions
            .iter()
            .any(|s| s.key.thread_id == "wpn-trae-orphan"));
    }
}
