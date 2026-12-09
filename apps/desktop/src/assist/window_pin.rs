//! 原生 Win32 窗口置顶、透明度调节与鼠标穿透管理引擎。
//!
//! 关键工程保证：
//! - **零常驻开销**：未开启快捷键且面板关闭、无托管窗口时 `0` 个后台线程、`0` 次系统枚举；
//! - **精确原貌还原**：首次改动任一外部窗口前快照其 `WS_EX_TOPMOST` / `WS_EX_LAYERED` /
//!   `WS_EX_TRANSPARENT` 与原始分层透明度/色键属性，还原或退出时精准复原，不残留多余样式位；
//! - **UIPI 提权窗口防护**：在 `SetWindowLongPtrW` 前清零 `SetLastError(0)` 并检测
//!   `ERROR_ACCESS_DENIED`，同时校验 `SetWindowPos` 返回值，遇管理员窗口时绝不写入虚假状态并温和提示；
//! - **穿透安全降透**：开启鼠标穿透时若窗口仍为 `100%` 不透明，自动降至 `78%` 提供直观视觉反馈；
//! - **单元测试零副作用**：`WindowPinService::new_disabled()` 零后台线程、零全局热键、测试环境下不探测/修改真实桌面窗口。

use crate::assist::audio_mixer::AppIconRgba;
use crate::assist::screenshot::hotkey::parse_hotkey_spec;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 全局快捷置顶默认热键。
pub const DEFAULT_WINDOW_PIN_HOTKEY: &str = "Alt+T";
/// 允许设置的最低窗口不透明度百分比（防止完全隐身难以找回）。
pub const MIN_WINDOW_OPACITY_PCT: u8 = 25;
/// 允许设置的最高窗口不透明度百分比。
pub const MAX_WINDOW_OPACITY_PCT: u8 = 100;
/// 对 `100%` 不透明窗口开启鼠标穿透时的自动微透百分比。
pub const CLICK_THROUGH_AUTO_DIM_PCT: u8 = 78;

const UI_VISIBLE_REFRESH_INTERVAL: Duration = Duration::from_millis(1200);
const HIDDEN_PRUNE_INTERVAL: Duration = Duration::from_millis(2500);
#[cfg(windows)]
const MAX_ENUMERATED_WINDOWS: usize = 32;
const LWA_ALPHA_MASK: u32 = 0x0000_0002;

const MSG_ELEVATED_DENIED: &str = "目标为管理员窗口，请以管理员身份运行 Pawkit";
const MSG_NO_FOREGROUND_TARGET: &str = "请先切换到需要置顶的目标窗口";

/// 持久化于配置中的「窗口置顶与透明度」工具设置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPinConfig {
    pub hotkey_enabled: bool,
    pub hotkey: String,
    pub show_in_capsule: bool,
    pub restore_on_exit: bool,
}

impl Default for WindowPinConfig {
    fn default() -> Self {
        Self {
            hotkey_enabled: true,
            hotkey: DEFAULT_WINDOW_PIN_HOTKEY.to_string(),
            show_in_capsule: true,
            restore_on_exit: true,
        }
    }
}

impl WindowPinConfig {
    pub fn sanitize(&mut self) {
        self.hotkey = normalize_window_pin_hotkey(&self.hotkey);
    }
}

/// 单个可管理外部顶层窗口的实时状态条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedWindowEntry {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub app_name: String,
    pub icon: Option<Arc<AppIconRgba>>,
    pub pinned: bool,
    pub opacity_pct: u8,
    pub click_through: bool,
    pub is_foreground: bool,
    pub modified_by_pawkit: bool,
}

/// 窗口置顶服务的只读快照（供面板列表与顶部胶囊角标共享）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowPinSnapshot {
    pub windows: Vec<ManagedWindowEntry>,
    pub pinned_count: usize,
    pub modified_count: usize,
    pub click_through_count: usize,
}

/// 上层 UI 或热键响应发往 `WindowPinService` 的控制指令。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowPinCommand {
    RefreshNow,
    SetPinned { hwnd: isize, pinned: bool },
    SetOpacity { hwnd: isize, opacity_pct: u8 },
    SetClickThrough { hwnd: isize, click_through: bool },
    RestoreWindow { hwnd: isize },
    RestoreAll,
    ToggleForegroundPin { fallback_hwnd: isize },
}

/// `WindowPinService` 回传给主循环的异步事件与用户反馈。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowPinEvent {
    HotkeyTriggered,
    HotkeyConflict(String),
    HotkeyRegistered(String),
    Feedback { title: String, is_error: bool },
}

// ============================================================================
// 纯函数辅助（供运行态与单元测试共享）
// ============================================================================

/// 将不透明度百分比（钳位至 `25..=100`）映射为 Win32 `LWA_ALPHA` 字节（`64..=255`）。
pub fn opacity_pct_to_alpha(pct: u8) -> u8 {
    let clamped = pct.clamp(MIN_WINDOW_OPACITY_PCT, MAX_WINDOW_OPACITY_PCT);
    if clamped >= MAX_WINDOW_OPACITY_PCT {
        return 255;
    }
    ((u32::from(clamped) * 255 + 50) / 100).clamp(64, 255) as u8
}

/// 将 Win32 `LWA_ALPHA` 字节还原为不透明度百分比（钳位至 `25..=100`）。
pub fn alpha_to_opacity_pct(alpha: u8) -> u8 {
    ((u32::from(alpha) * 100 + 127) / 255).clamp(
        u32::from(MIN_WINDOW_OPACITY_PCT),
        u32::from(MAX_WINDOW_OPACITY_PCT),
    ) as u8
}

/// 规范化窗口置顶全局快捷键；若输入非法则回退至默认 `"Alt+T"`。
pub fn normalize_window_pin_hotkey(raw: &str) -> String {
    parse_hotkey_spec(raw)
        .map(|parsed| parsed.canonical)
        .unwrap_or_else(|| DEFAULT_WINDOW_PIN_HOTKEY.to_string())
}

/// 判断给定窗口类名是否属于应跳过枚举/置顶的 Windows 桌面与任务栏外壳类（忽略大小写）。
pub fn is_excluded_shell_class(class_name: &str) -> bool {
    const EXCLUDED_CLASSES: &[&str] = &[
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "Windows.UI.Core.CoreWindow",
        "ApplicationFrameInputSinkWindow",
        "TaskListThumbnailWnd",
        "NotifyIconOverflowWindow",
        "MultitaskingViewFrame",
    ];
    let trimmed = class_name.trim();
    EXCLUDED_CLASSES
        .iter()
        .any(|candidate| trimmed.eq_ignore_ascii_case(candidate))
}

/// 稳定排序窗口列表：已改动/已置顶/穿透窗口最前 -> 当前前台窗口次之 -> 其余保持原有 Z 序。
pub fn sort_window_entries(entries: &mut [ManagedWindowEntry]) {
    entries.sort_by_key(|entry| {
        if entry.modified_by_pawkit || entry.pinned || entry.click_through {
            0u8
        } else if entry.is_foreground {
            1u8
        } else {
            2u8
        }
    });
}

fn effective_click_through_opacity(current_opacity_pct: u8, click_through: bool) -> u8 {
    let clamped = current_opacity_pct.clamp(MIN_WINDOW_OPACITY_PCT, MAX_WINDOW_OPACITY_PCT);
    if click_through && clamped >= MAX_WINDOW_OPACITY_PCT {
        CLICK_THROUGH_AUTO_DIM_PCT
    } else {
        clamped
    }
}

#[cfg(any(windows, test))]
fn strip_exe_extension(basename: &str) -> String {
    let trimmed = basename.trim();
    if let Some((prefix, suffix)) = trimmed.rsplit_once('.') {
        if suffix.eq_ignore_ascii_case("exe") && !prefix.is_empty() {
            return prefix.to_string();
        }
    }
    trimmed.to_string()
}

fn format_short_title(title: &str, app_name: &str) -> String {
    let raw = title.trim();
    let source = if !raw.is_empty() {
        raw
    } else {
        let app = app_name.trim();
        if !app.is_empty() {
            app
        } else {
            "当前窗口"
        }
    };
    const MAX_CHARS: usize = 18;
    let mut chars = source.chars();
    let taken: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

// ============================================================================
// 内部托管状态与热键线程协议
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OriginalWindowState {
    orig_topmost: bool,
    orig_layered: bool,
    orig_transparent: bool,
    orig_alpha: u8,
    orig_color_key: u32,
    orig_lwa_flags: u32,
}

impl OriginalWindowState {
    fn orig_opacity_pct(self) -> u8 {
        if self.orig_layered && (self.orig_lwa_flags & LWA_ALPHA_MASK) != 0 {
            alpha_to_opacity_pct(self.orig_alpha)
        } else {
            MAX_WINDOW_OPACITY_PCT
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TrackedWindow {
    original: OriginalWindowState,
    pinned: bool,
    opacity_pct: u8,
    click_through: bool,
}

impl TrackedWindow {
    fn from_original(original: OriginalWindowState) -> Self {
        Self {
            original,
            pinned: original.orig_topmost,
            opacity_pct: original.orig_opacity_pct(),
            click_through: original.orig_transparent,
        }
    }

    fn matches_original(&self) -> bool {
        self.pinned == self.original.orig_topmost
            && self.click_through == self.original.orig_transparent
            && self.opacity_pct == self.original.orig_opacity_pct()
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApplyError {
    InvalidWindow,
    AccessDenied,
    Failed,
}

#[cfg_attr(not(windows), allow(dead_code))]
enum HotkeyWorkerCmd {
    Sync {
        enabled: bool,
        hotkey: String,
    },
    Shutdown,
}

struct HotkeyWorkerHandle {
    cmd_tx: Sender<HotkeyWorkerCmd>,
    #[cfg(windows)]
    worker_tid: u32,
}

impl HotkeyWorkerHandle {
    fn send_sync(&self, enabled: bool, hotkey: String) {
        let _ = self.cmd_tx.send(HotkeyWorkerCmd::Sync { enabled, hotkey });
        #[cfg(windows)]
        post_hotkey_worker_msg(self.worker_tid, false);
    }

    fn shutdown(self) {
        let _ = self.cmd_tx.send(HotkeyWorkerCmd::Shutdown);
        #[cfg(windows)]
        post_hotkey_worker_msg(self.worker_tid, true);
    }
}

// ============================================================================
// WindowPinService
// ============================================================================

/// 宿主级窗口置顶、不透明度与鼠标穿透协调服务。
pub struct WindowPinService {
    tracked: HashMap<isize, TrackedWindow>,
    icon_cache: HashMap<isize, Option<Arc<AppIconRgba>>>,
    exe_icon_cache: HashMap<String, Option<Arc<AppIconRgba>>>,
    snapshot: Arc<WindowPinSnapshot>,
    event_tx: Sender<WindowPinEvent>,
    event_rx: Receiver<WindowPinEvent>,
    hk_worker: Option<HotkeyWorkerHandle>,
    last_synced_hk: Option<(bool, String)>,
    hotkey_conflict_hint: Option<String>,
    restore_on_exit: bool,
    ui_visible: bool,
    last_refresh_at: Option<Instant>,
    last_prune_at: Option<Instant>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
}

impl WindowPinService {
    /// 创建零后台线程、零全局热键实例（安全用于无头单元测试与默认启动）。
    pub fn new_disabled(wake_ui: impl Fn() + Send + Sync + 'static) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            tracked: HashMap::new(),
            icon_cache: HashMap::new(),
            exe_icon_cache: HashMap::new(),
            snapshot: Arc::new(WindowPinSnapshot::default()),
            event_tx,
            event_rx,
            hk_worker: None,
            last_synced_hk: None,
            hotkey_conflict_hint: None,
            restore_on_exit: true,
            ui_visible: false,
            last_refresh_at: None,
            last_prune_at: None,
            wake_ui: Arc::new(wake_ui),
        }
    }

    /// 同步全局快捷键注册状态与退出还原开关（配置无变化时零开销；测试模式下绝不启动线程或注册热键）。
    pub fn sync_hotkey_config(&mut self, installed_and_enabled: bool, cfg: &WindowPinConfig) {
        self.restore_on_exit = cfg.restore_on_exit;
        let want_enabled = installed_and_enabled && cfg.hotkey_enabled;
        if !want_enabled {
            self.hotkey_conflict_hint = None;
        }
        if cfg!(test) {
            return;
        }

        let canonical_hk = normalize_window_pin_hotkey(&cfg.hotkey);
        let sig = (want_enabled, canonical_hk.clone());
        if self.last_synced_hk.as_ref() == Some(&sig) {
            return;
        }
        self.last_synced_hk = Some(sig);

        if self.hk_worker.is_none() && want_enabled {
            self.hk_worker = spawn_hotkey_worker(self.event_tx.clone(), self.wake_ui.clone());
        }
        if let Some(worker) = &self.hk_worker {
            worker.send_sync(want_enabled, canonical_hk);
        }
    }

    /// 若当前快捷键已被其他应用占用，返回温和提示文案。
    pub fn hotkey_conflict_hint(&self) -> Option<&str> {
        self.hotkey_conflict_hint.as_deref()
    }

    /// 告知服务控制面板当前是否可见；从隐藏变为可见时立即触发一次窗口列表刷新。
    pub fn set_ui_visible(&mut self, visible: bool) {
        let was_visible = self.ui_visible;
        self.ui_visible = visible;
        if !was_visible && visible {
            self.refresh_now(Instant::now());
        }
    }

    /// 获取当前窗口列表与托管计数快照。
    pub fn snapshot(&self) -> Arc<WindowPinSnapshot> {
        Arc::clone(&self.snapshot)
    }

    /// 当前由 Pawkit 置顶中的存活窗口数。
    pub fn pinned_count(&self) -> usize {
        self.snapshot.pinned_count
    }

    /// 当前由 Pawkit 修改过属性（置顶/透明度/穿透）的存活窗口数。
    pub fn modified_count(&self) -> usize {
        self.snapshot.modified_count
    }

    /// 非阻塞轮询所有待处理的热键与操作反馈事件。
    pub fn poll_events(&mut self) -> Vec<WindowPinEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            match &ev {
                WindowPinEvent::HotkeyConflict(hk) => {
                    self.hotkey_conflict_hint =
                        Some(format!("快捷键 {hk} 已被其他软件占用，可点击更换"));
                }
                WindowPinEvent::HotkeyRegistered(_) => {
                    self.hotkey_conflict_hint = None;
                }
                WindowPinEvent::HotkeyTriggered | WindowPinEvent::Feedback { .. } => {}
            }
            out.push(ev);
        }
        out
    }

    /// 执行一条窗口控制指令。
    pub fn execute(&mut self, cmd: WindowPinCommand) {
        match cmd {
            WindowPinCommand::RefreshNow => {
                self.refresh_now(Instant::now());
            }
            WindowPinCommand::SetPinned { hwnd, pinned } => {
                let _ = self.apply_set_pinned(hwnd, pinned);
            }
            WindowPinCommand::SetOpacity { hwnd, opacity_pct } => {
                self.apply_set_opacity(hwnd, opacity_pct);
            }
            WindowPinCommand::SetClickThrough {
                hwnd,
                click_through,
            } => {
                self.apply_set_click_through(hwnd, click_through);
            }
            WindowPinCommand::RestoreWindow { hwnd } => {
                self.apply_restore_window(hwnd);
            }
            WindowPinCommand::RestoreAll => {
                let count = self.tracked.len();
                self.restore_all_managed();
                if self.ui_visible {
                    self.refresh_now(Instant::now());
                }
                if count > 0 {
                    self.emit_feedback(format!("已恢复 {count} 个窗口的默认状态"), false);
                }
            }
            WindowPinCommand::ToggleForegroundPin { fallback_hwnd } => {
                self.apply_toggle_foreground_pin(fallback_hwnd);
            }
        }
    }

    /// 节拍驱动刷新：面板可见时每 `1.2s` 刷新一次列表；面板隐藏且存在托管窗口时每 `2.5s` 清理已关闭窗口。
    pub fn tick_refresh(&mut self, ui_visible: bool, now: Instant) {
        self.ui_visible = ui_visible;
        if ui_visible {
            if self
                .last_refresh_at
                .is_none_or(|last| now.saturating_duration_since(last) >= UI_VISIBLE_REFRESH_INTERVAL)
            {
                self.refresh_now(now);
            }
        } else if !self.tracked.is_empty()
            && self
                .last_prune_at
                .is_none_or(|last| now.saturating_duration_since(last) >= HIDDEN_PRUNE_INTERVAL)
        {
            self.last_prune_at = Some(now);
            if self.prune_dead_tracked_windows() {
                self.rebuild_snapshot_after_prune();
                (self.wake_ui)();
            }
        }
    }

    /// 将所有由 Pawkit 修改过的窗口精准还原回修改前的原始状态。
    pub fn restore_all_managed(&mut self) {
        if self.tracked.is_empty() {
            return;
        }
        let drained: Vec<(isize, TrackedWindow)> = self.tracked.drain().collect();
        for (hwnd, tw) in &drained {
            let _ = os_restore_window(*hwnd, &tw.original, tw.opacity_pct);
        }

        let mut windows = self.snapshot.windows.clone();
        for entry in &mut windows {
            if let Some((_, tw)) = drained.iter().find(|(h, _)| *h == entry.hwnd) {
                entry.pinned = tw.original.orig_topmost;
                entry.opacity_pct = tw.original.orig_opacity_pct();
                entry.click_through = tw.original.orig_transparent;
                entry.modified_by_pawkit = false;
            }
        }
        sort_window_entries(&mut windows);
        self.snapshot = Arc::new(WindowPinSnapshot {
            windows,
            pinned_count: 0,
            modified_count: 0,
            click_through_count: 0,
        });
    }

    // ------------------------------------------------------------------------
    // 内部执行辅助
    // ------------------------------------------------------------------------

    fn emit_feedback(&self, title: impl Into<String>, is_error: bool) {
        let _ = self.event_tx.send(WindowPinEvent::Feedback {
            title: title.into(),
            is_error,
        });
        (self.wake_ui)();
    }

    fn handle_apply_error(&self, err: ApplyError) {
        match err {
            ApplyError::AccessDenied => {
                self.emit_feedback(MSG_ELEVATED_DENIED, true);
            }
            ApplyError::InvalidWindow => {
                self.emit_feedback("目标窗口已关闭或无效", false);
            }
            ApplyError::Failed => {
                self.emit_feedback("窗口属性设置失败，请重试", true);
            }
        }
    }

    fn tracked_counts(&self) -> (usize, usize, usize) {
        let modified = self.tracked.len();
        let pinned = self.tracked.values().filter(|t| t.pinned).count();
        let click_through = self.tracked.values().filter(|t| t.click_through).count();
        (pinned, modified, click_through)
    }

    fn prune_dead_tracked_windows(&mut self) -> bool {
        let before = self.tracked.len();
        self.tracked.retain(|&hwnd, _| os_is_window_alive(hwnd));
        self.tracked.len() != before
    }

    fn refresh_now(&mut self, now: Instant) {
        self.last_refresh_at = Some(now);
        self.last_prune_at = Some(now);
        self.prune_dead_tracked_windows();

        let windows = os_enumerate_windows(
            &self.tracked,
            &mut self.icon_cache,
            &mut self.exe_icon_cache,
        );
        let (pinned_count, modified_count, click_through_count) = self.tracked_counts();
        self.snapshot = Arc::new(WindowPinSnapshot {
            windows,
            pinned_count,
            modified_count,
            click_through_count,
        });
    }

    fn rebuild_snapshot_after_prune(&mut self) {
        let mut windows = self.snapshot.windows.clone();
        windows.retain(|entry| os_is_window_alive(entry.hwnd));
        for entry in &mut windows {
            entry.modified_by_pawkit = self.tracked.contains_key(&entry.hwnd);
        }
        let (pinned_count, modified_count, click_through_count) = self.tracked_counts();
        self.snapshot = Arc::new(WindowPinSnapshot {
            windows,
            pinned_count,
            modified_count,
            click_through_count,
        });
    }

    fn update_snapshot_entry(&mut self, hwnd: isize, state: &TrackedWindow, resort: bool) {
        let mut windows = self.snapshot.windows.clone();
        let modified = self.tracked.contains_key(&hwnd);
        let mut found = false;
        for entry in &mut windows {
            if entry.hwnd == hwnd {
                entry.pinned = state.pinned;
                entry.opacity_pct = state.opacity_pct;
                entry.click_through = state.click_through;
                entry.modified_by_pawkit = modified;
                found = true;
                break;
            }
        }
        if !found && self.ui_visible {
            self.refresh_now(Instant::now());
            return;
        }
        if resort {
            sort_window_entries(&mut windows);
        }
        let (pinned_count, modified_count, click_through_count) = self.tracked_counts();
        self.snapshot = Arc::new(WindowPinSnapshot {
            windows,
            pinned_count,
            modified_count,
            click_through_count,
        });
    }

    fn snapshot_or_tracked(&self, hwnd: isize) -> Result<TrackedWindow, ApplyError> {
        if !os_is_manageable_external_window(hwnd) {
            return Err(ApplyError::InvalidWindow);
        }
        if let Some(existing) = self.tracked.get(&hwnd) {
            return Ok(existing.clone());
        }
        let orig = os_snapshot_original_state(hwnd)?;
        Ok(TrackedWindow::from_original(orig))
    }

    fn commit_tracked(&mut self, hwnd: isize, next: &TrackedWindow) {
        if next.matches_original() {
            self.tracked.remove(&hwnd);
        } else {
            self.tracked.insert(hwnd, next.clone());
        }
    }

    fn apply_set_pinned(&mut self, hwnd: isize, pinned: bool) -> Result<(), ApplyError> {
        let mut next = match self.snapshot_or_tracked(hwnd) {
            Ok(v) => v,
            Err(err) => {
                self.handle_apply_error(err);
                return Err(err);
            }
        };

        if let Err(err) = os_set_pinned(hwnd, pinned) {
            self.handle_apply_error(err);
            return Err(err);
        }

        next.pinned = pinned;
        self.commit_tracked(hwnd, &next);
        self.update_snapshot_entry(hwnd, &next, true);
        Ok(())
    }

    fn apply_set_opacity(&mut self, hwnd: isize, opacity_pct: u8) {
        let target_pct = opacity_pct.clamp(MIN_WINDOW_OPACITY_PCT, MAX_WINDOW_OPACITY_PCT);
        let mut next = match self.snapshot_or_tracked(hwnd) {
            Ok(v) => v,
            Err(err) => {
                self.handle_apply_error(err);
                return;
            }
        };

        let prev_opacity = next.opacity_pct;
        if let Err(err) = os_apply_layered_and_transparent(
            hwnd,
            &next.original,
            prev_opacity,
            target_pct,
            next.click_through,
        ) {
            self.handle_apply_error(err);
            return;
        }

        next.opacity_pct = target_pct;
        self.commit_tracked(hwnd, &next);
        // 拖动透明度滑条时不重排列表顺序，避免当前行在指针下方跳动。
        self.update_snapshot_entry(hwnd, &next, false);
    }

    fn apply_set_click_through(&mut self, hwnd: isize, click_through: bool) {
        let mut next = match self.snapshot_or_tracked(hwnd) {
            Ok(v) => v,
            Err(err) => {
                self.handle_apply_error(err);
                return;
            }
        };

        let prev_opacity = next.opacity_pct;
        let target_opacity = effective_click_through_opacity(prev_opacity, click_through);

        if let Err(err) = os_apply_layered_and_transparent(
            hwnd,
            &next.original,
            prev_opacity,
            target_opacity,
            click_through,
        ) {
            self.handle_apply_error(err);
            return;
        }

        next.click_through = click_through;
        next.opacity_pct = target_opacity;
        self.commit_tracked(hwnd, &next);
        self.update_snapshot_entry(hwnd, &next, true);
    }

    fn apply_restore_window(&mut self, hwnd: isize) {
        let Some(tw) = self.tracked.get(&hwnd).cloned() else {
            return;
        };

        match os_restore_window(hwnd, &tw.original, tw.opacity_pct) {
            Ok(()) | Err(ApplyError::InvalidWindow) => {
                self.tracked.remove(&hwnd);
                let restored = TrackedWindow::from_original(tw.original);
                self.update_snapshot_entry(hwnd, &restored, true);
            }
            Err(err) => {
                self.handle_apply_error(err);
            }
        }
    }

    fn apply_toggle_foreground_pin(&mut self, fallback_hwnd: isize) {
        let target_hwnd = os_resolve_foreground_or_fallback(fallback_hwnd);
        if target_hwnd == 0 {
            self.emit_feedback(MSG_NO_FOREGROUND_TARGET, false);
            return;
        }

        let currently_pinned = os_is_window_topmost(target_hwnd);
        let next_pinned = !currently_pinned;
        let (title, app_name) = os_query_window_labels(target_hwnd);
        let short_title = format_short_title(&title, &app_name);

        if self.apply_set_pinned(target_hwnd, next_pinned).is_ok() {
            let msg = if next_pinned {
                format!("已置顶 · {short_title}")
            } else {
                format!("已取消置顶 · {short_title}")
            };
            self.emit_feedback(msg, false);
        }
    }
}

impl Drop for WindowPinService {
    fn drop(&mut self) {
        if self.restore_on_exit {
            self.restore_all_managed();
        }
        if let Some(worker) = self.hk_worker.take() {
            worker.shutdown();
        }
    }
}

// ============================================================================
// Windows 原生 Win32 后端实现
// ============================================================================

#[cfg(windows)]
mod win32 {
    use super::*;
    use crate::assist::screenshot::hotkey::HK_MOD_NOREPEAT;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, SetLastError, BOOL, COLORREF, ERROR_ACCESS_DENIED, HWND, LPARAM,
        RECT, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    };
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, EnumWindows, GetClassLongPtrW, GetClassNameW, GetForegroundWindow,
        GetIconInfo, GetLayeredWindowAttributes, GetMessageW, GetWindow, GetWindowLongPtrW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, PeekMessageW, PostThreadMessageW, SendMessageTimeoutW,
        SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, GCLP_HICON, GCLP_HICONSM,
        GWL_EXSTYLE, GW_OWNER, HICON, HWND_NOTOPMOST, HWND_TOPMOST, ICONINFO, ICON_BIG, ICON_SMALL,
        ICON_SMALL2, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG, PM_REMOVE, SMTO_ABORTIFHUNG,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_GETICON,
        WM_HOTKEY, WM_QUIT, WM_USER, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };

    const MAX_ICON_CACHE_ENTRIES: usize = 64;

    const HOTKEY_ID: i32 = 0x504B_0002;
    const WM_SYNC_HK: u32 = WM_USER + 78;

    #[inline]
    fn hwnd_from_isize(raw: isize) -> HWND {
        HWND(raw as *mut std::ffi::c_void)
    }

    pub(super) fn post_hotkey_worker_msg(worker_tid: u32, shutdown: bool) {
        unsafe {
            let _ = PostThreadMessageW(
                worker_tid,
                if shutdown { WM_QUIT } else { WM_SYNC_HK },
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(super) fn spawn_hotkey_worker(
        event_tx: Sender<WindowPinEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<HotkeyWorkerHandle> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<HotkeyWorkerCmd>();
        let (tid_tx, tid_rx) = mpsc::channel::<u32>();

        std::thread::Builder::new()
            .name("pawkit-winpin-hk".into())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let mut msg = MSG::default();
                // 强制创建线程消息队列后再通知发送端
                let _ = PeekMessageW(&mut msg, HWND::default(), WM_USER, WM_USER, PM_REMOVE);
                let _ = tid_tx.send(tid);

                let mut registered = false;

                let apply_sync = |cmd: HotkeyWorkerCmd, reg: &mut bool| -> bool {
                    match cmd {
                        HotkeyWorkerCmd::Shutdown => return false,
                        HotkeyWorkerCmd::Sync { enabled, hotkey } => {
                            if *reg {
                                let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
                                *reg = false;
                            }
                            if enabled {
                                if let Some(parsed) = parse_hotkey_spec(&hotkey) {
                                    let mods =
                                        HOT_KEY_MODIFIERS(parsed.modifiers | HK_MOD_NOREPEAT);
                                    if RegisterHotKey(HWND::default(), HOTKEY_ID, mods, parsed.vk)
                                        .is_ok()
                                    {
                                        *reg = true;
                                        let _ = event_tx
                                            .send(WindowPinEvent::HotkeyRegistered(parsed.canonical));
                                        (wake_ui)();
                                    } else {
                                        let _ = event_tx
                                            .send(WindowPinEvent::HotkeyConflict(parsed.canonical));
                                        (wake_ui)();
                                    }
                                }
                            }
                        }
                    }
                    true
                };

                loop {
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        if !apply_sync(cmd, &mut registered) {
                            if registered {
                                let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
                            }
                            return;
                        }
                    }

                    let gm = GetMessageW(&mut msg, HWND::default(), 0, 0);
                    if gm.0 <= 0 || msg.message == WM_QUIT {
                        break;
                    }
                    if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                        if crate::shell::dnd::should_suppress_hotkeys() {
                            continue;
                        }
                        let _ = event_tx.send(WindowPinEvent::HotkeyTriggered);
                        (wake_ui)();
                    }
                    // WM_SYNC_HK 仅用于唤醒 GetMessageW 以在下一轮循环消费 cmd_rx。
                }

                if registered {
                    let _ = UnregisterHotKey(HWND::default(), HOTKEY_ID);
                }
            })
            .ok()?;

        let worker_tid = tid_rx.recv_timeout(Duration::from_secs(2)).ok()?;
        Some(HotkeyWorkerHandle { cmd_tx, worker_tid })
    }

    unsafe fn get_window_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let len = GetClassNameW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..len.min(buf.len())])
    }

    unsafe fn get_window_title(hwnd: HWND) -> String {
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..len.min(buf.len())])
    }

    unsafe fn query_app_name_and_path(pid: u32) -> (String, Option<String>) {
        if pid == 0 {
            return (String::new(), None);
        }
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (String::new(), None);
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(proc_handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(proc_handle);
        if !ok || len == 0 {
            return (String::new(), None);
        }
        let actual = (len as usize).min(buf.len());
        let full = String::from_utf16_lossy(&buf[..actual]);
        let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        (strip_exe_extension(base), Some(full))
    }

    unsafe fn query_app_name(pid: u32) -> String {
        query_app_name_and_path(pid).0
    }

    /// 将 Win32 `HICON` 转为 32 位 RGBA 像素（不销毁传入的 `hicon`，内部 GDI 位图与 DC 严格释放）。
    unsafe fn extract_hicon_rgba(hicon: HICON) -> Option<Arc<AppIconRgba>> {
        if hicon.is_invalid() {
            return None;
        }
        let mut icon_info = ICONINFO::default();
        if GetIconInfo(hicon, &mut icon_info).is_err() {
            return None;
        }
        let color_bmp = icon_info.hbmColor;
        let mask_bmp = icon_info.hbmMask;
        let mut result = None;

        if !color_bmp.is_invalid() {
            let mut bm = BITMAP::default();
            if GetObjectW(
                color_bmp,
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut bm as *mut BITMAP).cast()),
            ) > 0
                && bm.bmWidth > 0
                && bm.bmHeight > 0
                && bm.bmWidth <= 128
                && bm.bmHeight <= 128
            {
                let w = bm.bmWidth as u32;
                let h = bm.bmHeight as u32;
                let hdc = CreateCompatibleDC(None);
                if !hdc.is_invalid() {
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w as i32,
                            biHeight: -(h as i32),
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut buf = vec![0u8; (w * h * 4) as usize];
                    let lines = GetDIBits(
                        hdc,
                        color_bmp,
                        0,
                        h,
                        Some(buf.as_mut_ptr().cast()),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    if lines > 0 {
                        let mut any_alpha = false;
                        for px in buf.as_chunks_mut::<4>().0 {
                            px.swap(0, 2); // BGRA -> RGBA
                            if px[3] != 0 {
                                any_alpha = true;
                            }
                        }
                        if !any_alpha {
                            let mut used_mask = false;
                            if !mask_bmp.is_invalid() {
                                let mut mask_buf = vec![0u8; (w * h * 4) as usize];
                                let m_lines = GetDIBits(
                                    hdc,
                                    mask_bmp,
                                    0,
                                    h,
                                    Some(mask_buf.as_mut_ptr().cast()),
                                    &mut bmi,
                                    DIB_RGB_COLORS,
                                );
                                if m_lines > 0 {
                                    used_mask = true;
                                    for (px, mpx) in buf
                                        .as_chunks_mut::<4>()
                                        .0
                                        .iter_mut()
                                        .zip(mask_buf.as_chunks::<4>().0)
                                    {
                                        px[3] = if mpx[0] == 0 { 255 } else { 0 };
                                    }
                                }
                            }
                            if !used_mask {
                                for px in buf.as_chunks_mut::<4>().0 {
                                    if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                                        px[3] = 255;
                                    }
                                }
                            }
                        }
                        result = Some(Arc::new(AppIconRgba {
                            width: w,
                            height: h,
                            rgba: buf,
                        }));
                    }
                    let _ = DeleteDC(hdc);
                }
            }
        }

        if !color_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp);
        }
        if !mask_bmp.is_invalid() {
            let _ = DeleteObject(mask_bmp);
        }
        result
    }

    unsafe fn extract_exe_path_icon(path: &str) -> Option<Arc<AppIconRgba>> {
        let mut wide: Vec<u16> = path.encode_utf16().collect();
        wide.push(0);
        let mut info = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            Default::default(),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let icon = extract_hicon_rgba(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        icon
    }

    /// 优先取窗口自身图标（如资源管理器文件夹图标 / 微信窗口图标），失败再回退进程 EXE 图标并按路径缓存。
    unsafe fn resolve_window_icon(
        hwnd: HWND,
        exe_path: Option<&str>,
        exe_icon_cache: &mut HashMap<String, Option<Arc<AppIconRgba>>>,
    ) -> Option<Arc<AppIconRgba>> {
        for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
            let mut raw: usize = 0;
            let sent = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                40,
                Some(&mut raw),
            );
            if sent.0 != 0 && raw != 0 {
                let hicon = HICON(raw as *mut std::ffi::c_void);
                if let Some(rgba) = extract_hicon_rgba(hicon) {
                    return Some(rgba);
                }
            }
        }
        for idx in [GCLP_HICON, GCLP_HICONSM] {
            let raw = GetClassLongPtrW(hwnd, idx);
            if raw != 0 {
                let hicon = HICON(raw as *mut std::ffi::c_void);
                if let Some(rgba) = extract_hicon_rgba(hicon) {
                    return Some(rgba);
                }
            }
        }
        if let Some(path) = exe_path {
            let key = path.to_ascii_lowercase();
            if let Some(cached) = exe_icon_cache.get(&key) {
                return cached.clone();
            }
            if exe_icon_cache.len() >= MAX_ICON_CACHE_ENTRIES {
                exe_icon_cache.clear();
            }
            let extracted = extract_exe_path_icon(path);
            exe_icon_cache.insert(key, extracted.clone());
            return extracted;
        }
        None
    }

    unsafe fn set_ex_style_checked(hwnd: HWND, new_ex: isize) -> Result<(), ApplyError> {
        SetLastError(WIN32_ERROR(0));
        let prev = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex);
        let err = GetLastError();
        if err == ERROR_ACCESS_DENIED {
            return Err(ApplyError::AccessDenied);
        }
        if prev == 0 && err != WIN32_ERROR(0) {
            return Err(ApplyError::Failed);
        }
        Ok(())
    }

    pub(super) fn os_is_window_alive(hwnd: isize) -> bool {
        if cfg!(test) || hwnd == 0 {
            return false;
        }
        unsafe { IsWindow(hwnd_from_isize(hwnd)).as_bool() }
    }

    pub(super) fn os_is_manageable_external_window(hwnd: isize) -> bool {
        if cfg!(test) || hwnd == 0 {
            return false;
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            if !IsWindow(h).as_bool() {
                return false;
            }
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(h, Some(&mut pid));
            if tid == 0 || pid == 0 || pid == GetCurrentProcessId() {
                return false;
            }
            let class_name = get_window_class_name(h);
            !is_excluded_shell_class(&class_name)
        }
    }

    pub(super) fn os_is_window_topmost(hwnd: isize) -> bool {
        if cfg!(test) || hwnd == 0 {
            return false;
        }
        unsafe {
            let ex = GetWindowLongPtrW(hwnd_from_isize(hwnd), GWL_EXSTYLE) as u32;
            (ex & WS_EX_TOPMOST.0) != 0
        }
    }

    pub(super) fn os_resolve_foreground_or_fallback(fallback_hwnd: isize) -> isize {
        if cfg!(test) {
            return 0;
        }
        unsafe {
            let fg = GetForegroundWindow();
            if !fg.0.is_null() {
                let fg_raw = fg.0 as isize;
                if os_is_manageable_external_window(fg_raw) {
                    return fg_raw;
                }
            }
        }
        if os_is_manageable_external_window(fallback_hwnd) {
            fallback_hwnd
        } else {
            0
        }
    }

    pub(super) fn os_query_window_labels(hwnd: isize) -> (String, String) {
        if cfg!(test) || hwnd == 0 {
            return (String::new(), String::new());
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            let title = get_window_title(h);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let app_name = query_app_name(pid);
            (title, app_name)
        }
    }

    pub(super) fn os_snapshot_original_state(hwnd: isize) -> Result<OriginalWindowState, ApplyError> {
        if cfg!(test) || hwnd == 0 {
            return Err(ApplyError::InvalidWindow);
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            if !IsWindow(h).as_bool() {
                return Err(ApplyError::InvalidWindow);
            }
            let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let orig_topmost = (ex_style & WS_EX_TOPMOST.0) != 0;
            let orig_layered = (ex_style & WS_EX_LAYERED.0) != 0;
            let orig_transparent = (ex_style & WS_EX_TRANSPARENT.0) != 0;

            let mut orig_alpha = 255u8;
            let mut orig_color_key = 0u32;
            let mut orig_lwa_flags = 0u32;

            if orig_layered {
                let mut cr_key = COLORREF(0);
                let mut alpha = 255u8;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(
                    h,
                    Some(&mut cr_key),
                    Some(&mut alpha),
                    Some(&mut flags),
                )
                .is_ok()
                {
                    orig_color_key = cr_key.0;
                    orig_alpha = if (flags.0 & LWA_ALPHA.0) != 0 {
                        alpha
                    } else {
                        255
                    };
                    orig_lwa_flags = flags.0;
                }
            }

            Ok(OriginalWindowState {
                orig_topmost,
                orig_layered,
                orig_transparent,
                orig_alpha,
                orig_color_key,
                orig_lwa_flags,
            })
        }
    }

    pub(super) fn os_set_pinned(hwnd: isize, pinned: bool) -> Result<(), ApplyError> {
        if cfg!(test) || hwnd == 0 {
            return Err(ApplyError::InvalidWindow);
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            if !IsWindow(h).as_bool() {
                return Err(ApplyError::InvalidWindow);
            }
            let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
            if SetWindowPos(
                h,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .is_err()
            {
                return if !IsWindow(h).as_bool() {
                    Err(ApplyError::InvalidWindow)
                } else {
                    Err(ApplyError::AccessDenied)
                };
            }
            Ok(())
        }
    }

    pub(super) fn os_apply_layered_and_transparent(
        hwnd: isize,
        orig: &OriginalWindowState,
        prev_opacity_pct: u8,
        opacity_pct: u8,
        click_through: bool,
    ) -> Result<(), ApplyError> {
        if cfg!(test) || hwnd == 0 {
            return Err(ApplyError::InvalidWindow);
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            if !IsWindow(h).as_bool() {
                return Err(ApplyError::InvalidWindow);
            }

            let cur_ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let need_layered =
                orig.orig_layered || opacity_pct < MAX_WINDOW_OPACITY_PCT || click_through;

            let mut target_ex = cur_ex;
            if need_layered {
                target_ex |= WS_EX_LAYERED.0;
            } else {
                target_ex &= !WS_EX_LAYERED.0;
            }
            if click_through {
                target_ex |= WS_EX_TRANSPARENT.0;
            } else {
                target_ex &= !WS_EX_TRANSPARENT.0;
            }

            let ex_changed = target_ex != cur_ex;
            if ex_changed {
                set_ex_style_checked(h, target_ex as isize)?;
            }

            let added_layered = (cur_ex & WS_EX_LAYERED.0) == 0 && need_layered;
            if need_layered {
                let should_set_lwa = opacity_pct < MAX_WINDOW_OPACITY_PCT
                    || prev_opacity_pct < MAX_WINDOW_OPACITY_PCT
                    || added_layered;
                if should_set_lwa {
                    let (cr_key, alpha, flags) = if opacity_pct >= MAX_WINDOW_OPACITY_PCT
                        && orig.orig_layered
                        && orig.orig_lwa_flags != 0
                        && orig.orig_opacity_pct() >= MAX_WINDOW_OPACITY_PCT
                    {
                        (
                            COLORREF(orig.orig_color_key),
                            orig.orig_alpha,
                            LAYERED_WINDOW_ATTRIBUTES_FLAGS(orig.orig_lwa_flags),
                        )
                    } else {
                        let base_flags = if orig.orig_layered {
                            orig.orig_lwa_flags
                        } else {
                            0
                        };
                        (
                            COLORREF(orig.orig_color_key),
                            opacity_pct_to_alpha(opacity_pct),
                            LAYERED_WINDOW_ATTRIBUTES_FLAGS(base_flags | LWA_ALPHA.0),
                        )
                    };

                    if SetLayeredWindowAttributes(h, cr_key, alpha, flags).is_err() {
                        let err = GetLastError();
                        if ex_changed {
                            let _ = set_ex_style_checked(h, cur_ex as isize);
                        }
                        if !IsWindow(h).as_bool() {
                            return Err(ApplyError::InvalidWindow);
                        }
                        if err == ERROR_ACCESS_DENIED {
                            return Err(ApplyError::AccessDenied);
                        }
                        return Err(ApplyError::Failed);
                    }
                }
            }

            if ex_changed
                && SetWindowPos(
                    h,
                    HWND::default(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                )
                .is_err()
            {
                let _ = set_ex_style_checked(h, cur_ex as isize);
                return if !IsWindow(h).as_bool() {
                    Err(ApplyError::InvalidWindow)
                } else {
                    Err(ApplyError::AccessDenied)
                };
            }

            Ok(())
        }
    }

    pub(super) fn os_restore_window(
        hwnd: isize,
        orig: &OriginalWindowState,
        last_opacity_pct: u8,
    ) -> Result<(), ApplyError> {
        if cfg!(test) || hwnd == 0 {
            return Ok(());
        }
        unsafe {
            let h = hwnd_from_isize(hwnd);
            if !IsWindow(h).as_bool() {
                return Err(ApplyError::InvalidWindow);
            }

            let cur_ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let mut target_ex = cur_ex;
            if orig.orig_transparent {
                target_ex |= WS_EX_TRANSPARENT.0;
            } else {
                target_ex &= !WS_EX_TRANSPARENT.0;
            }
            if orig.orig_layered {
                target_ex |= WS_EX_LAYERED.0;
            } else {
                target_ex &= !WS_EX_LAYERED.0;
            }

            let ex_changed = target_ex != cur_ex;
            if ex_changed {
                set_ex_style_checked(h, target_ex as isize)?;
            }

            if orig.orig_layered {
                if orig.orig_lwa_flags != 0 {
                    let _ = SetLayeredWindowAttributes(
                        h,
                        COLORREF(orig.orig_color_key),
                        orig.orig_alpha,
                        LAYERED_WINDOW_ATTRIBUTES_FLAGS(orig.orig_lwa_flags),
                    );
                } else if last_opacity_pct < MAX_WINDOW_OPACITY_PCT {
                    let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
                }
            }

            let cur_topmost = (GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0;
            if cur_topmost != orig.orig_topmost {
                let insert_after = if orig.orig_topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let flags = if ex_changed {
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED
                } else {
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE
                };
                if SetWindowPos(h, insert_after, 0, 0, 0, 0, flags).is_err()
                    && IsWindow(h).as_bool()
                {
                    return Err(ApplyError::AccessDenied);
                }
            } else if ex_changed {
                let _ = SetWindowPos(
                    h,
                    HWND::default(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }

            Ok(())
        }
    }

    pub(super) fn os_enumerate_windows(
        tracked: &HashMap<isize, TrackedWindow>,
        icon_cache: &mut HashMap<isize, Option<Arc<AppIconRgba>>>,
        exe_icon_cache: &mut HashMap<String, Option<Arc<AppIconRgba>>>,
    ) -> Vec<ManagedWindowEntry> {
        if cfg!(test) {
            return Vec::new();
        }

        struct EnumCtx<'a> {
            own_pid: u32,
            fg_hwnd: isize,
            tracked: &'a HashMap<isize, TrackedWindow>,
            pid_app_cache: HashMap<u32, (String, Option<String>)>,
            icon_cache: &'a mut HashMap<isize, Option<Arc<AppIconRgba>>>,
            exe_icon_cache: &'a mut HashMap<String, Option<Arc<AppIconRgba>>>,
            out: Vec<ManagedWindowEntry>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx<'_>);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }

            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == ctx.own_pid {
                return BOOL(1);
            }

            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                std::ptr::from_mut(&mut cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok()
                && cloaked != 0
            {
                return BOOL(1);
            }

            let class_name = get_window_class_name(hwnd);
            if is_excluded_shell_class(&class_name) {
                return BOOL(1);
            }

            let hwnd_raw = hwnd.0 as isize;
            let tracked = ctx.tracked.get(&hwnd_raw);
            let is_tracked = tracked.is_some();

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let is_tool_window = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
            let is_app_window = (ex_style & WS_EX_APPWINDOW.0) != 0;
            if is_tool_window && !is_tracked {
                return BOOL(1);
            }

            let has_owner = !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null();
            if has_owner && !is_app_window && !is_tracked {
                return BOOL(1);
            }

            let title = get_window_title(hwnd);
            if title.trim().is_empty() && !is_tracked {
                return BOOL(1);
            }

            let is_iconic = IsIconic(hwnd).as_bool();
            if !is_iconic && !is_tracked {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_err() {
                    return BOOL(1);
                }
                if (rc.right - rc.left) < 80 || (rc.bottom - rc.top) < 48 {
                    return BOOL(1);
                }
            }

            let (app_name, exe_path) = ctx
                .pid_app_cache
                .entry(pid)
                .or_insert_with(|| query_app_name_and_path(pid))
                .clone();

            let icon = if let Some(cached) = ctx.icon_cache.get(&hwnd_raw) {
                cached.clone()
            } else {
                if ctx.icon_cache.len() >= MAX_ICON_CACHE_ENTRIES {
                    ctx.icon_cache.clear();
                }
                let resolved = resolve_window_icon(hwnd, exe_path.as_deref(), ctx.exe_icon_cache);
                ctx.icon_cache.insert(hwnd_raw, resolved.clone());
                resolved
            };

            let display_title = if title.trim().is_empty() {
                if app_name.is_empty() {
                    "未命名窗口".to_string()
                } else {
                    app_name.clone()
                }
            } else {
                title
            };

            let pinned = (ex_style & WS_EX_TOPMOST.0) != 0;
            let click_through = (ex_style & WS_EX_TRANSPARENT.0) != 0;
            let opacity_pct = if (ex_style & WS_EX_LAYERED.0) != 0 {
                let mut cr_key = COLORREF(0);
                let mut alpha = 255u8;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(
                    hwnd,
                    Some(&mut cr_key),
                    Some(&mut alpha),
                    Some(&mut flags),
                )
                .is_ok()
                    && (flags.0 & LWA_ALPHA.0) != 0
                {
                    alpha_to_opacity_pct(alpha)
                } else {
                    tracked.map_or(MAX_WINDOW_OPACITY_PCT, |t| t.opacity_pct)
                }
            } else {
                MAX_WINDOW_OPACITY_PCT
            };

            ctx.out.push(ManagedWindowEntry {
                hwnd: hwnd_raw,
                pid,
                title: display_title,
                app_name,
                icon,
                pinned,
                opacity_pct,
                click_through,
                is_foreground: hwnd_raw == ctx.fg_hwnd,
                modified_by_pawkit: is_tracked,
            });
            BOOL(1)
        }

        let fg_hwnd = unsafe { GetForegroundWindow().0 as isize };
        let mut ctx = EnumCtx {
            own_pid: std::process::id(),
            fg_hwnd,
            tracked,
            pid_app_cache: HashMap::new(),
            icon_cache,
            exe_icon_cache,
            out: Vec::with_capacity(MAX_ENUMERATED_WINDOWS),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(std::ptr::from_mut(&mut ctx) as isize));
        }

        sort_window_entries(&mut ctx.out);
        ctx.out.truncate(MAX_ENUMERATED_WINDOWS);
        let live_hwnds: std::collections::HashSet<isize> =
            ctx.out.iter().map(|w| w.hwnd).collect();
        ctx.icon_cache.retain(|h, _| live_hwnds.contains(h));
        ctx.out
    }
}

#[cfg(windows)]
use win32::{
    os_apply_layered_and_transparent, os_enumerate_windows, os_is_manageable_external_window,
    os_is_window_alive, os_is_window_topmost, os_query_window_labels,
    os_resolve_foreground_or_fallback, os_restore_window, os_set_pinned,
    os_snapshot_original_state, post_hotkey_worker_msg, spawn_hotkey_worker,
};

#[cfg(not(windows))]
fn spawn_hotkey_worker(
    _event_tx: Sender<WindowPinEvent>,
    _wake_ui: Arc<dyn Fn() + Send + Sync>,
) -> Option<HotkeyWorkerHandle> {
    None
}

#[cfg(not(windows))]
fn os_is_window_alive(_hwnd: isize) -> bool {
    false
}

#[cfg(not(windows))]
fn os_is_manageable_external_window(_hwnd: isize) -> bool {
    false
}

#[cfg(not(windows))]
fn os_is_window_topmost(_hwnd: isize) -> bool {
    false
}

#[cfg(not(windows))]
fn os_resolve_foreground_or_fallback(_fallback_hwnd: isize) -> isize {
    0
}

#[cfg(not(windows))]
fn os_query_window_labels(_hwnd: isize) -> (String, String) {
    (String::new(), String::new())
}

#[cfg(not(windows))]
fn os_snapshot_original_state(_hwnd: isize) -> Result<OriginalWindowState, ApplyError> {
    Err(ApplyError::InvalidWindow)
}

#[cfg(not(windows))]
fn os_set_pinned(_hwnd: isize, _pinned: bool) -> Result<(), ApplyError> {
    Err(ApplyError::InvalidWindow)
}

#[cfg(not(windows))]
fn os_apply_layered_and_transparent(
    _hwnd: isize,
    _orig: &OriginalWindowState,
    _prev_opacity_pct: u8,
    _opacity_pct: u8,
    _click_through: bool,
) -> Result<(), ApplyError> {
    Err(ApplyError::InvalidWindow)
}

#[cfg(not(windows))]
fn os_restore_window(
    _hwnd: isize,
    orig: &OriginalWindowState,
    _last_opacity_pct: u8,
) -> Result<(), ApplyError> {
    let _ = orig.orig_color_key;
    Ok(())
}

#[cfg(not(windows))]
fn os_enumerate_windows(
    _tracked: &HashMap<isize, TrackedWindow>,
    _icon_cache: &mut HashMap<isize, Option<Arc<AppIconRgba>>>,
    _exe_icon_cache: &mut HashMap<String, Option<Arc<AppIconRgba>>>,
) -> Vec<ManagedWindowEntry> {
    Vec::new()
}

// ============================================================================
// 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sample_entry(
        hwnd: isize,
        title: &str,
        pinned: bool,
        click_through: bool,
        is_foreground: bool,
        modified_by_pawkit: bool,
    ) -> ManagedWindowEntry {
        ManagedWindowEntry {
            hwnd,
            pid: 1000 + hwnd as u32,
            title: title.to_string(),
            app_name: "demo".to_string(),
            icon: None,
            pinned,
            opacity_pct: MAX_WINDOW_OPACITY_PCT,
            click_through,
            is_foreground,
            modified_by_pawkit,
        }
    }

    #[test]
    fn opacity_math_round_trips_and_clamps() {
        assert_eq!(opacity_pct_to_alpha(0), 64);
        assert_eq!(opacity_pct_to_alpha(10), 64);
        assert_eq!(opacity_pct_to_alpha(24), 64);
        assert_eq!(opacity_pct_to_alpha(25), 64);
        assert_eq!(opacity_pct_to_alpha(50), 128);
        assert_eq!(opacity_pct_to_alpha(78), 199);
        assert_eq!(opacity_pct_to_alpha(100), 255);
        assert_eq!(opacity_pct_to_alpha(255), 255);

        assert_eq!(alpha_to_opacity_pct(0), 25);
        assert_eq!(alpha_to_opacity_pct(63), 25);
        assert_eq!(alpha_to_opacity_pct(64), 25);
        assert_eq!(alpha_to_opacity_pct(128), 50);
        assert_eq!(alpha_to_opacity_pct(199), 78);
        assert_eq!(alpha_to_opacity_pct(255), 100);

        for pct in MIN_WINDOW_OPACITY_PCT..=MAX_WINDOW_OPACITY_PCT {
            let alpha = opacity_pct_to_alpha(pct);
            assert!(alpha >= 64);
            assert_eq!(alpha_to_opacity_pct(alpha), pct);
        }
    }

    #[test]
    fn hotkey_normalization_and_fallback() {
        assert_eq!(normalize_window_pin_hotkey("ctrl+alt+t"), "Ctrl+Alt+T");
        assert_eq!(normalize_window_pin_hotkey("Alt + Ctrl + t"), "Ctrl+Alt+T");
        assert_eq!(
            normalize_window_pin_hotkey("shift+ctrl+p"),
            "Ctrl+Shift+P"
        );
        assert_eq!(normalize_window_pin_hotkey("f9"), "F9");
        assert_eq!(normalize_window_pin_hotkey("prtsc"), "PrintScreen");

        // 非法或裸字母快捷键均回退至默认 "Alt+T"
        assert_eq!(normalize_window_pin_hotkey(""), DEFAULT_WINDOW_PIN_HOTKEY);
        assert_eq!(normalize_window_pin_hotkey("   "), DEFAULT_WINDOW_PIN_HOTKEY);
        assert_eq!(normalize_window_pin_hotkey("T"), DEFAULT_WINDOW_PIN_HOTKEY);
        assert_eq!(
            normalize_window_pin_hotkey("Ctrl+UnknownKey"),
            DEFAULT_WINDOW_PIN_HOTKEY
        );
    }

    #[test]
    fn config_defaults_serde_and_sanitize() {
        let def = WindowPinConfig::default();
        assert!(def.hotkey_enabled);
        assert_eq!(def.hotkey, DEFAULT_WINDOW_PIN_HOTKEY);
        assert!(def.show_in_capsule);
        assert!(def.restore_on_exit);

        let parsed: WindowPinConfig = serde_json::from_str("{}").expect("default serde");
        assert_eq!(parsed, def);

        let mut cfg = WindowPinConfig {
            hotkey: "  alt + control + p ".to_string(),
            ..WindowPinConfig::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.hotkey, "Ctrl+Alt+P");

        cfg.hotkey = "invalid".to_string();
        cfg.sanitize();
        assert_eq!(cfg.hotkey, DEFAULT_WINDOW_PIN_HOTKEY);
    }

    #[test]
    fn excluded_shell_class_matching_is_case_insensitive() {
        for cls in [
            "Progman",
            "progman",
            "WORKERW",
            "Shell_TrayWnd",
            "shell_secondarytraywnd",
            "Windows.UI.Core.CoreWindow",
            "windows.ui.core.corewindow",
            "ApplicationFrameInputSinkWindow",
            "TaskListThumbnailWnd",
            "NotifyIconOverflowWindow",
            "MultitaskingViewFrame",
            "  Progman  ",
        ] {
            assert!(is_excluded_shell_class(cls), "expected excluded: {cls}");
        }

        for normal in [
            "",
            "Notepad",
            "Chrome_WidgetWin_1",
            "ApplicationFrameWindow",
            "CASCADIA_HOSTING_WINDOW_CLASS",
        ] {
            assert!(!is_excluded_shell_class(normal), "unexpected excluded: {normal}");
        }
    }

    #[test]
    fn sort_window_entries_preserves_priority_and_stability() {
        let mut entries = [
            sample_entry(1, "Normal A", false, false, false, false),
            sample_entry(2, "Foreground B", false, false, true, false),
            sample_entry(3, "Normal C", false, false, false, false),
            sample_entry(4, "Pinned D", true, false, false, false),
            sample_entry(5, "ClickThrough E", false, true, false, false),
            sample_entry(6, "Modified F", false, false, false, true),
            sample_entry(7, "Normal G", false, false, false, false),
        ];

        sort_window_entries(&mut entries);
        let ordered_hwnds: Vec<isize> = entries.iter().map(|e| e.hwnd).collect();
        assert_eq!(ordered_hwnds, vec![4, 5, 6, 2, 1, 3, 7]);
    }

    #[test]
    fn click_through_auto_dim_and_tracked_state_helpers() {
        assert_eq!(
            effective_click_through_opacity(100, true),
            CLICK_THROUGH_AUTO_DIM_PCT
        );
        assert_eq!(effective_click_through_opacity(60, true), 60);
        assert_eq!(effective_click_through_opacity(78, false), 78);
        assert_eq!(effective_click_through_opacity(100, false), 100);
        assert_eq!(effective_click_through_opacity(10, false), MIN_WINDOW_OPACITY_PCT);

        let orig = OriginalWindowState {
            orig_topmost: false,
            orig_layered: false,
            orig_transparent: false,
            orig_alpha: 255,
            orig_color_key: 0,
            orig_lwa_flags: 0,
        };
        let mut tw = TrackedWindow::from_original(orig);
        assert!(tw.matches_original());
        tw.pinned = true;
        assert!(!tw.matches_original());
        tw.pinned = false;
        assert!(tw.matches_original());

        assert_eq!(strip_exe_extension("Code.exe"), "Code");
        assert_eq!(strip_exe_extension("CHROME.EXE"), "CHROME");
        assert_eq!(strip_exe_extension("微信.exe"), "微信");
        assert_eq!(strip_exe_extension("微信"), "微信");
        assert_eq!(strip_exe_extension("my.app.exe"), "my.app");
        assert_eq!(strip_exe_extension(".exe"), ".exe");

        assert_eq!(format_short_title("  记事本  ", "notepad"), "记事本");
        assert_eq!(format_short_title("   ", "Code"), "Code");
        assert_eq!(format_short_title("", ""), "当前窗口");
        assert_eq!(
            format_short_title("一二三四五六七八九十一二三四五六七八九十", ""),
            "一二三四五六七八九十一二三四五六七八…"
        );
    }

    #[test]
    fn service_new_disabled_lifecycle_and_feedback() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        let mut svc = WindowPinService::new_disabled(move || {
            wakes_cb.fetch_add(1, Ordering::Relaxed);
        });

        assert_eq!(svc.pinned_count(), 0);
        assert_eq!(svc.modified_count(), 0);
        assert_eq!(svc.snapshot().click_through_count, 0);
        assert!(svc.snapshot().windows.is_empty());
        assert_eq!(svc.hotkey_conflict_hint(), None);
        assert!(svc.hk_worker.is_none());

        // sync_hotkey_config 在测试中更新 restore_on_exit 且不拉起后台热键线程
        let cfg = WindowPinConfig {
            restore_on_exit: false,
            ..WindowPinConfig::default()
        };
        svc.sync_hotkey_config(true, &cfg);
        assert!(!svc.restore_on_exit);
        assert!(svc.hk_worker.is_none());

        // 模拟冲突与注册事件驱动 conflict hint 状态机
        let _ = svc
            .event_tx
            .send(WindowPinEvent::HotkeyConflict("Ctrl+Alt+T".into()));
        let evs = svc.poll_events();
        assert_eq!(
            evs,
            vec![WindowPinEvent::HotkeyConflict("Ctrl+Alt+T".into())]
        );
        assert!(svc
            .hotkey_conflict_hint()
            .is_some_and(|hint| hint.contains("Ctrl+Alt+T")));

        let _ = svc
            .event_tx
            .send(WindowPinEvent::HotkeyRegistered("Ctrl+Alt+P".into()));
        let evs = svc.poll_events();
        assert_eq!(
            evs,
            vec![WindowPinEvent::HotkeyRegistered("Ctrl+Alt+P".into())]
        );
        assert_eq!(svc.hotkey_conflict_hint(), None);

        // 可见性切换与节拍刷新安全无副作用
        svc.set_ui_visible(true);
        let now = Instant::now();
        svc.tick_refresh(true, now + Duration::from_secs(2));
        svc.tick_refresh(false, now + Duration::from_secs(5));

        // 无有效目标窗口时 ToggleForegroundPin 应发出温和提示且不污染托管状态
        svc.execute(WindowPinCommand::ToggleForegroundPin { fallback_hwnd: 0 });
        let fb = svc.poll_events();
        assert_eq!(
            fb,
            vec![WindowPinEvent::Feedback {
                title: MSG_NO_FOREGROUND_TARGET.to_string(),
                is_error: false,
            }]
        );
        assert!(wakes.load(Ordering::Relaxed) >= 1);
        assert_eq!(svc.pinned_count(), 0);
        assert_eq!(svc.modified_count(), 0);

        // RestoreAll / RefreshNow 在空状态下安全完成
        svc.execute(WindowPinCommand::RefreshNow);
        svc.execute(WindowPinCommand::RestoreAll);
        assert!(svc.poll_events().is_empty());
        drop(svc);
    }
}
