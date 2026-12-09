//! 全局双击修饰键触发器（`WH_KEYBOARD_LL`）与安全划词抓取器。
//!
//! - 支持双击 `Ctrl` / `Alt` / `Shift`（含左右键混用），严格校验按住时长与双击间隔，
//!   自动过滤组合键（如 `Ctrl+C`）、长按自动连发、机械抖动与系统注入按键。
//! - 关闭状态下零后台线程、零全局钩子；启用后使用独立轻量消息循环线程，并在关闭或 `Drop`
//!   时通过 `WM_QUIT` 安全卸载钩子。
//! - 划词抓取前等待全部修饰键释放，避免模拟 `Ctrl+C` 误触其他组合快捷键。

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::sync::{atomic::Ordering, mpsc::Sender, Arc};

const VK_SHIFT_CODE: u32 = 0x10;
const VK_CONTROL_CODE: u32 = 0x11;
const VK_MENU_CODE: u32 = 0x12;
const VK_LSHIFT_CODE: u32 = 0xA0;
const VK_RSHIFT_CODE: u32 = 0xA1;
const VK_LCONTROL_CODE: u32 = 0xA2;
const VK_RCONTROL_CODE: u32 = 0xA3;
const VK_LMENU_CODE: u32 = 0xA4;
const VK_RMENU_CODE: u32 = 0xA5;

#[cfg(any(windows, test))]
const MAX_SELECTION_CHARS: usize = 4000;

/// 双击触发所使用的修饰键。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoubleTapModifier {
    Off,
    #[default]
    Ctrl,
    Alt,
    Shift,
}

impl DoubleTapModifier {
    pub const ALL: [Self; 4] = [Self::Off, Self::Ctrl, Self::Alt, Self::Shift];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Ctrl => "双击 Ctrl",
            Self::Alt => "双击 Alt",
            Self::Shift => "双击 Shift",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Off => "关",
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
        }
    }

    pub const fn matches_vk(self, vk: u32) -> bool {
        match self {
            Self::Off => false,
            Self::Ctrl => matches!(vk, VK_CONTROL_CODE | VK_LCONTROL_CODE | VK_RCONTROL_CODE),
            Self::Alt => matches!(vk, VK_MENU_CODE | VK_LMENU_CODE | VK_RMENU_CODE),
            Self::Shift => matches!(vk, VK_SHIFT_CODE | VK_LSHIFT_CODE | VK_RSHIFT_CODE),
        }
    }
}

/// 双击修饰键后执行的快捷动作。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DoubleTapAction {
    #[default]
    SmartSelectionOrPanel,
    Screenshot,
    TogglePawPanel,
}

impl DoubleTapAction {
    pub const ALL: [Self; 3] = [
        Self::SmartSelectionOrPanel,
        Self::Screenshot,
        Self::TogglePawPanel,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SmartSelectionOrPanel => "划词翻译 / 百宝袋",
            Self::Screenshot => "区域截图",
            Self::TogglePawPanel => "展开 / 收起百宝袋",
        }
    }
}

/// 纯函数式可测试的双击修饰键检测状态机。
#[derive(Clone, Debug)]
pub struct DoubleTapDetector {
    target: DoubleTapModifier,
    down_at: Option<Instant>,
    last_tap: Option<Instant>,
    interrupted: bool,
}

impl DoubleTapDetector {
    pub const MIN_TAP_DURATION: Duration = Duration::from_millis(10);
    pub const MAX_TAP_DURATION: Duration = Duration::from_millis(300);
    pub const MIN_TAP_GAP: Duration = Duration::from_millis(50);
    pub const DOUBLE_TAP_INTERVAL: Duration = Duration::from_millis(400);

    pub fn new(target: DoubleTapModifier) -> Self {
        Self {
            target,
            down_at: None,
            last_tap: None,
            interrupted: false,
        }
    }

    pub fn set_target(&mut self, target: DoubleTapModifier) {
        self.target = target;
        self.down_at = None;
        self.last_tap = None;
        self.interrupted = false;
    }

    /// 喂入一次全局键盘事件；仅当出现两次干净的裸击目标修饰键时返回 `true`。
    pub fn on_key_event(&mut self, vk: u32, is_down: bool, now: Instant) -> bool {
        if self.target == DoubleTapModifier::Off {
            return false;
        }

        if !self.target.matches_vk(vk) {
            if is_down {
                self.last_tap = None;
                if self.down_at.is_some() {
                    self.interrupted = true;
                }
            }
            return false;
        }

        if is_down {
            // 忽略按住目标修饰键期间操作系统产生的自动连发（auto-repeat）。
            if self.down_at.is_none() {
                self.down_at = Some(now);
                self.interrupted = false;
            }
            return false;
        }

        let Some(down_at) = self.down_at.take() else {
            // 孤立的抬起事件（如焦点切换/RDP 注入），清空序列避免误触发。
            self.interrupted = false;
            self.last_tap = None;
            return false;
        };

        if std::mem::take(&mut self.interrupted) {
            self.last_tap = None;
            return false;
        }

        let hold = now.saturating_duration_since(down_at);
        if !(Self::MIN_TAP_DURATION..=Self::MAX_TAP_DURATION).contains(&hold) {
            self.last_tap = None;
            return false;
        }

        if let Some(prev_tap) = self.last_tap {
            let gap = now.saturating_duration_since(prev_tap);
            if (Self::MIN_TAP_GAP..=Self::DOUBLE_TAP_INTERVAL).contains(&gap) {
                self.last_tap = None;
                return true;
            }
        }

        self.last_tap = Some(now);
        false
    }
}

/// 快捷触发服务上报给 UI 主循环的事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickTriggerEvent {
    Fired {
        action: DoubleTapAction,
        prev_fg_hwnd: isize,
    },
}

/// 管理全局双击修饰键监听线程的生命周期与配置同步。
pub struct QuickTriggerService {
    rx: Receiver<QuickTriggerEvent>,
    #[cfg(windows)]
    tx: Sender<QuickTriggerEvent>,
    #[cfg(windows)]
    wake_ui: Arc<dyn Fn() + Send + Sync + 'static>,
    #[cfg(windows)]
    shared: Arc<win_hook::SharedConfig>,
    #[cfg(windows)]
    worker: Option<win_hook::WorkerHandle>,
}

impl QuickTriggerService {
    /// 以禁用状态创建服务（不启动任何后台线程）。
    pub fn new_disabled(wake_ui: impl Fn() + Send + Sync + 'static) -> Self {
        #[cfg(windows)]
        {
            let (tx, rx) = mpsc::channel();
            Self {
                rx,
                tx,
                wake_ui: Arc::new(wake_ui),
                shared: Arc::new(win_hook::SharedConfig::new(
                    DoubleTapModifier::Off,
                    DoubleTapAction::default(),
                )),
                worker: None,
            }
        }
        #[cfg(not(windows))]
        {
            let (_tx, rx) = mpsc::channel();
            let _ = wake_ui;
            Self { rx }
        }
    }

    /// 同步双击修饰键与动作配置；测试模式下为安全空操作。
    pub fn sync_config(&mut self, modifier: DoubleTapModifier, action: DoubleTapAction) {
        if cfg!(test) {
            return;
        }
        #[cfg(windows)]
        {
            self.shared
                .modifier
                .store(win_hook::encode_modifier(modifier), Ordering::Release);
            self.shared
                .action
                .store(win_hook::encode_action(action), Ordering::Release);
            if modifier == DoubleTapModifier::Off {
                self.stop_worker();
            } else if self.worker.is_none() {
                self.worker = win_hook::spawn_worker(
                    Arc::clone(&self.shared),
                    modifier,
                    self.tx.clone(),
                    Arc::clone(&self.wake_ui),
                );
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (modifier, action);
        }
    }

    /// 非阻塞拉取已触发的快捷事件。
    pub fn poll_events(&mut self) -> Vec<QuickTriggerEvent> {
        self.rx.try_iter().collect()
    }

    #[cfg(windows)]
    fn stop_worker(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}

impl Drop for QuickTriggerService {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            self.shared.modifier.store(
                win_hook::encode_modifier(DoubleTapModifier::Off),
                Ordering::Release,
            );
            self.stop_worker();
        }
    }
}

#[cfg(any(windows, test))]
fn normalize_grabbed_text(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_SELECTION_CHARS).collect())
}

/// 安全抓取当前外部前景窗口中的选中文本：
/// 先等待所有修饰键释放，再发送合成 `Ctrl+C` 并轮询剪贴板序列号变化。
pub fn grab_selected_text_safely() -> Option<String> {
    #[cfg(windows)]
    {
        win_selection::grab_selected_text_safely()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod win_hook {
    use super::{DoubleTapAction, DoubleTapDetector, DoubleTapModifier, QuickTriggerEvent};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::{self, JoinHandle};
    use std::time::Instant;
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW,
        GetWindowThreadProcessId, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED, MSG,
        PM_NOREMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    pub(super) const fn encode_modifier(modifier: DoubleTapModifier) -> u8 {
        match modifier {
            DoubleTapModifier::Off => 0,
            DoubleTapModifier::Ctrl => 1,
            DoubleTapModifier::Alt => 2,
            DoubleTapModifier::Shift => 3,
        }
    }

    const fn decode_modifier(raw: u8) -> DoubleTapModifier {
        match raw {
            1 => DoubleTapModifier::Ctrl,
            2 => DoubleTapModifier::Alt,
            3 => DoubleTapModifier::Shift,
            _ => DoubleTapModifier::Off,
        }
    }

    pub(super) const fn encode_action(action: DoubleTapAction) -> u8 {
        match action {
            DoubleTapAction::SmartSelectionOrPanel => 0,
            DoubleTapAction::Screenshot => 1,
            DoubleTapAction::TogglePawPanel => 2,
        }
    }

    const fn decode_action(raw: u8) -> DoubleTapAction {
        match raw {
            1 => DoubleTapAction::Screenshot,
            2 => DoubleTapAction::TogglePawPanel,
            _ => DoubleTapAction::SmartSelectionOrPanel,
        }
    }

    pub(super) struct SharedConfig {
        pub(super) modifier: AtomicU8,
        pub(super) action: AtomicU8,
    }

    impl SharedConfig {
        pub(super) fn new(modifier: DoubleTapModifier, action: DoubleTapAction) -> Self {
            Self {
                modifier: AtomicU8::new(encode_modifier(modifier)),
                action: AtomicU8::new(encode_action(action)),
            }
        }
    }

    #[derive(Default)]
    struct StopState {
        stop_requested: bool,
        thread_id: Option<u32>,
    }

    pub(super) struct WorkerHandle {
        stop: Arc<Mutex<StopState>>,
        join: Option<JoinHandle<()>>,
    }

    impl WorkerHandle {
        pub(super) fn stop(mut self) {
            let tid = {
                let mut guard = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
                guard.stop_requested = true;
                guard.thread_id
            };
            if let Some(tid) = tid {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(handle) = self
                .join
                .take()
                .filter(|handle| handle.thread().id() != thread::current().id())
            {
                let _ = handle.join();
            }
        }
    }

    struct HookState {
        shared: Arc<SharedConfig>,
        detector: DoubleTapDetector,
        active_modifier: DoubleTapModifier,
        tx: Sender<QuickTriggerEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync + 'static>,
    }

    thread_local! {
        static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
    }

    pub(super) fn spawn_worker(
        shared: Arc<SharedConfig>,
        initial_modifier: DoubleTapModifier,
        tx: Sender<QuickTriggerEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync + 'static>,
    ) -> Option<WorkerHandle> {
        let stop = Arc::new(Mutex::new(StopState::default()));
        let stop_bg = Arc::clone(&stop);
        let join = thread::Builder::new()
            .name("pawkit-quick-trigger".into())
            .spawn(move || run_worker(shared, stop_bg, initial_modifier, tx, wake_ui))
            .ok()?;
        Some(WorkerHandle {
            stop,
            join: Some(join),
        })
    }

    fn is_stop_requested(stop: &Mutex<StopState>) -> bool {
        stop.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stop_requested
    }

    fn clear_thread_id(stop: &Mutex<StopState>) {
        stop.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .thread_id = None;
    }

    unsafe fn capture_external_foreground_hwnd() -> isize {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return 0;
        }
        let mut pid: u32 = 0;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        if tid == 0 || pid == 0 || pid == GetCurrentProcessId() {
            return 0;
        }
        fg.0 as isize
    }

    unsafe extern "system" fn ll_keyboard_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam.0 != 0 {
            let msg = wparam.0 as u32;
            let is_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
            if is_down || is_up {
                let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
                let injected =
                    (kb.flags.0 & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED.0)) != 0;
                if !injected {
                    let vk = kb.vkCode;
                    HOOK_STATE.with(|slot| {
                        let Ok(mut guard) = slot.try_borrow_mut() else {
                            return;
                        };
                        let Some(state) = guard.as_mut() else {
                            return;
                        };
                        let target = decode_modifier(state.shared.modifier.load(Ordering::Acquire));
                        if target != state.active_modifier {
                            state.active_modifier = target;
                            state.detector.set_target(target);
                        }
                        if target == DoubleTapModifier::Off {
                            return;
                        }
                        if state.detector.on_key_event(vk, is_down, Instant::now())
                            && !crate::shell::dnd::should_suppress_hotkeys()
                        {
                            let action = decode_action(state.shared.action.load(Ordering::Acquire));
                            let prev_fg_hwnd = capture_external_foreground_hwnd();
                            let _ = state.tx.send(QuickTriggerEvent::Fired {
                                action,
                                prev_fg_hwnd,
                            });
                            (state.wake_ui)();
                        }
                    });
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    fn run_worker(
        shared: Arc<SharedConfig>,
        stop: Arc<Mutex<StopState>>,
        initial_modifier: DoubleTapModifier,
        tx: Sender<QuickTriggerEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync + 'static>,
    ) {
        unsafe {
            // 在发布线程 ID 前先建立 Win32 消息队列，确保停机路径的 `PostThreadMessageW(WM_QUIT)` 必达。
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

            let tid = GetCurrentThreadId();
            {
                let mut guard = stop.lock().unwrap_or_else(PoisonError::into_inner);
                if guard.stop_requested {
                    return;
                }
                guard.thread_id = Some(tid);
            }

            let Ok(module) = GetModuleHandleW(None) else {
                clear_thread_id(&stop);
                return;
            };
            if is_stop_requested(&stop) {
                clear_thread_id(&stop);
                return;
            }

            HOOK_STATE.with(|slot| {
                *slot.borrow_mut() = Some(HookState {
                    shared: Arc::clone(&shared),
                    detector: DoubleTapDetector::new(initial_modifier),
                    active_modifier: initial_modifier,
                    tx,
                    wake_ui,
                });
            });

            if let Ok(hook) = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(ll_keyboard_proc),
                HINSTANCE(module.0),
                0,
            ) {
                while !is_stop_requested(&stop) {
                    let ret = GetMessageW(&mut msg, None, 0, 0).0;
                    if ret <= 0 {
                        break;
                    }
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWindowsHookEx(hook);
            }

            HOOK_STATE.with(|slot| {
                let _ = slot.borrow_mut().take();
            });
            clear_thread_id(&stop);
        }
    }
}

#[cfg(windows)]
mod win_selection {
    use super::normalize_grabbed_text;
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
        VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
    };

    const MODIFIER_WAIT_TIMEOUT: Duration = Duration::from_millis(600);
    const MODIFIER_POLL_INTERVAL: Duration = Duration::from_millis(10);
    const CLIPBOARD_WAIT_MS: u64 = 180;
    const CLIPBOARD_POLL_INTERVAL: Duration = Duration::from_millis(15);
    const MAX_RAW_CLIPBOARD_BYTES: usize = 256 * 1024;

    const MODIFIER_VKS: [VIRTUAL_KEY; 11] = [
        VK_CONTROL,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_MENU,
        VK_LMENU,
        VK_RMENU,
        VK_SHIFT,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LWIN,
        VK_RWIN,
    ];

    unsafe fn any_modifier_pressed() -> bool {
        MODIFIER_VKS
            .iter()
            .any(|vk| (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0)
    }

    unsafe fn wait_for_modifiers_released(timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            if !any_modifier_pressed() {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let remaining = deadline.saturating_duration_since(now);
            std::thread::sleep(remaining.min(MODIFIER_POLL_INTERVAL));
        }
    }

    unsafe fn send_ctrl_c() {
        let make_key = |vk: VIRTUAL_KEY, key_up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if key_up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };

        let inputs = [
            make_key(VK_CONTROL, false),
            make_key(VK_C, false),
            make_key(VK_C, true),
            make_key(VK_CONTROL, true),
        ];
        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        // 若中途仅注入部分事件，兜底抬起 Ctrl 与 C，防止修饰键卡死。
        if sent > 0 && sent < inputs.len() as u32 {
            let release = [make_key(VK_C, true), make_key(VK_CONTROL, true)];
            let _ = SendInput(&release, std::mem::size_of::<INPUT>() as i32);
        }
    }

    unsafe fn read_clipboard_unicode_text() -> Option<String> {
        let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
        let hmem = HGLOBAL(handle.0);
        if hmem.0.is_null() {
            return None;
        }
        let byte_len = GlobalSize(hmem);
        if byte_len < 2 {
            return None;
        }
        let ptr = GlobalLock(hmem).cast::<u8>();
        if ptr.is_null() {
            return None;
        }
        let capped_bytes = byte_len.min(MAX_RAW_CLIPBOARD_BYTES);
        let raw = std::slice::from_raw_parts(ptr, capped_bytes);
        let wide: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|&ch| ch != 0)
            .collect();
        let _ = GlobalUnlock(hmem);

        normalize_grabbed_text(&String::from_utf16_lossy(&wide))
    }

    pub(super) fn grab_selected_text_safely() -> Option<String> {
        unsafe {
            wait_for_modifiers_released(MODIFIER_WAIT_TIMEOUT);

            let seq_before = GetClipboardSequenceNumber();
            send_ctrl_c();

            let deadline = Instant::now() + Duration::from_millis(CLIPBOARD_WAIT_MS);
            let mut changed = false;
            loop {
                if GetClipboardSequenceNumber() != seq_before {
                    changed = true;
                    break;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let remaining = deadline.saturating_duration_since(now);
                std::thread::sleep(remaining.min(CLIPBOARD_POLL_INTERVAL));
            }
            if !changed {
                return None;
            }

            let mut opened = false;
            for attempt in 0..3u64 {
                if OpenClipboard(None).is_ok() {
                    opened = true;
                    break;
                }
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(12 + attempt * 10));
                }
            }
            if !opened {
                return None;
            }

            let text = read_clipboard_unicode_text();
            let _ = CloseClipboard();
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VK_C_CODE: u32 = b'C' as u32;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn tap(det: &mut DoubleTapDetector, vk: u32, t0: Instant, down_ms: u64, up_ms: u64) -> bool {
        assert!(!det.on_key_event(vk, true, t0 + ms(down_ms)));
        det.on_key_event(vk, false, t0 + ms(up_ms))
    }

    #[test]
    fn valid_double_tap_ctrl_alt_shift_and_left_right_mix() {
        let t0 = Instant::now();

        // Ctrl: left + left
        let mut ctrl = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut ctrl, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(tap(&mut ctrl, VK_LCONTROL_CODE, t0, 130, 170));

        // Ctrl: left + right mix
        assert!(!tap(&mut ctrl, VK_LCONTROL_CODE, t0, 400, 440));
        assert!(tap(&mut ctrl, VK_RCONTROL_CODE, t0, 520, 560));

        // Ctrl: generic + right mix
        assert!(!tap(&mut ctrl, VK_CONTROL_CODE, t0, 800, 830));
        assert!(tap(&mut ctrl, VK_RCONTROL_CODE, t0, 900, 940));

        // Alt: left + right mix
        let mut alt = DoubleTapDetector::new(DoubleTapModifier::Alt);
        assert!(!tap(&mut alt, VK_LMENU_CODE, t0, 0, 50));
        assert!(tap(&mut alt, VK_RMENU_CODE, t0, 150, 200));

        // Shift: right + left mix
        let mut shift = DoubleTapDetector::new(DoubleTapModifier::Shift);
        assert!(!tap(&mut shift, VK_RSHIFT_CODE, t0, 0, 35));
        assert!(tap(&mut shift, VK_LSHIFT_CODE, t0, 120, 160));

        // Off never triggers
        let mut off = DoubleTapDetector::new(DoubleTapModifier::Off);
        assert!(!tap(&mut off, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!tap(&mut off, VK_LCONTROL_CODE, t0, 120, 160));
    }

    #[test]
    fn rejects_bounce_under_min_tap_gap() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);

        // Tap 1 ends at 20ms; tap 2 ends at 45ms -> gap = 25ms (< 50ms)
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 0, 20));
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 30, 45));

        // Boundary: gap = 49ms rejected, gap = 50ms accepted
        let mut boundary = DoubleTapDetector::new(DoubleTapModifier::Alt);
        assert!(!tap(&mut boundary, VK_LMENU_CODE, t0, 0, 20));
        assert!(!tap(&mut boundary, VK_LMENU_CODE, t0, 55, 69));
        // Now last_tap is 69ms; next tap ending at 119ms has exact 50ms gap
        assert!(tap(&mut boundary, VK_LMENU_CODE, t0, 100, 119));
    }

    #[test]
    fn rejects_gap_over_double_tap_interval() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Shift);

        // Tap 1 ends at 40ms; tap 2 ends at 441ms -> gap = 401ms (> 400ms)
        assert!(!tap(&mut det, VK_LSHIFT_CODE, t0, 0, 40));
        assert!(!tap(&mut det, VK_LSHIFT_CODE, t0, 401, 441));

        // Tap 2 became the new baseline (441ms), so tap 3 at 841ms (exact 400ms gap) fires
        assert!(tap(&mut det, VK_LSHIFT_CODE, t0, 800, 841));
    }

    #[test]
    fn rejects_hold_over_max_or_under_min_duration() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);

        // Hold 301ms (> 300ms) on first press is ignored and does not arm last_tap
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 0, 301));
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 360, 400));

        // Hold 301ms on second press cancels sequence
        let mut det2 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det2, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!tap(&mut det2, VK_LCONTROL_CODE, t0, 90, 391));

        // Hold 9ms (< 10ms) rejected
        let mut det3 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det3, VK_LCONTROL_CODE, t0, 0, 9));
        assert!(!tap(&mut det3, VK_LCONTROL_CODE, t0, 80, 110));

        // Exact boundaries: 10ms and 300ms are valid
        let mut det4 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det4, VK_LCONTROL_CODE, t0, 0, 10));
        assert!(tap(&mut det4, VK_LCONTROL_CODE, t0, 60, 360));
    }

    #[test]
    fn rejects_ctrl_c_combo_and_interleaved_keys() {
        let t0 = Instant::now();

        // Ctrl+C followed by bare Ctrl must not fire
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!det.on_key_event(VK_LCONTROL_CODE, true, t0));
        assert!(!det.on_key_event(VK_C_CODE, true, t0 + ms(20)));
        assert!(!det.on_key_event(VK_C_CODE, false, t0 + ms(40)));
        assert!(!det.on_key_event(VK_LCONTROL_CODE, false, t0 + ms(60)));
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 150, 190));

        // Bare Ctrl, then C key between taps, then bare Ctrl must not fire
        let mut det2 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det2, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!det2.on_key_event(VK_C_CODE, true, t0 + ms(80)));
        assert!(!det2.on_key_event(VK_C_CODE, false, t0 + ms(95)));
        assert!(!tap(&mut det2, VK_LCONTROL_CODE, t0, 130, 170));

        // Bare Ctrl, then Ctrl+C as second press must not fire
        let mut det3 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det3, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!det3.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(120)));
        assert!(!det3.on_key_event(VK_C_CODE, true, t0 + ms(140)));
        assert!(!det3.on_key_event(VK_C_CODE, false, t0 + ms(155)));
        assert!(!det3.on_key_event(VK_LCONTROL_CODE, false, t0 + ms(170)));

        // Non-target modifier (Shift) between two Ctrl taps cancels double-tap
        let mut det4 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det4, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!det4.on_key_event(VK_LSHIFT_CODE, true, t0 + ms(70)));
        assert!(!det4.on_key_event(VK_LSHIFT_CODE, false, t0 + ms(90)));
        assert!(!tap(&mut det4, VK_LCONTROL_CODE, t0, 130, 170));
    }

    #[test]
    fn rejects_key_repeat_while_held() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);

        // First clean tap at 0..40ms
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 0, 40));

        // Second press held for 350ms with OS auto-repeat keydown events at 200ms and 320ms:
        // auto-repeat must NOT reset down_at to 320ms (which would falsely look like a 30ms tap).
        assert!(!det.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(100)));
        assert!(!det.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(200)));
        assert!(!det.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(320)));
        assert!(!det.on_key_event(VK_LCONTROL_CODE, false, t0 + ms(450)));

        // Auto-repeat after a non-target key press must not clear `interrupted`
        let mut det2 = DoubleTapDetector::new(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det2, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(!det2.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(120)));
        assert!(!det2.on_key_event(VK_C_CODE, true, t0 + ms(135)));
        assert!(!det2.on_key_event(VK_LCONTROL_CODE, true, t0 + ms(150)));
        assert!(!det2.on_key_event(VK_LCONTROL_CODE, false, t0 + ms(170)));
    }

    #[test]
    fn third_tap_does_not_immediately_double_fire() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);

        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 0, 40));
        assert!(tap(&mut det, VK_LCONTROL_CODE, t0, 120, 160));
        // 3rd tap starts a brand new sequence rather than immediately firing again
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 240, 280));
        // 4th tap completes the second pair
        assert!(tap(&mut det, VK_LCONTROL_CODE, t0, 360, 400));
    }

    #[test]
    fn set_target_clears_transient_state() {
        let t0 = Instant::now();
        let mut det = DoubleTapDetector::new(DoubleTapModifier::Ctrl);

        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 0, 40));
        det.set_target(DoubleTapModifier::Ctrl);
        assert!(!tap(&mut det, VK_LCONTROL_CODE, t0, 120, 160));
        assert!(tap(&mut det, VK_LCONTROL_CODE, t0, 240, 280));
    }

    #[test]
    fn enum_serde_roundtrips_and_metadata() {
        assert_eq!(DoubleTapModifier::default(), DoubleTapModifier::Ctrl);
        assert_eq!(
            DoubleTapAction::default(),
            DoubleTapAction::SmartSelectionOrPanel
        );

        let expected_mods = [
            (DoubleTapModifier::Off, "\"off\"", "关闭", "关"),
            (DoubleTapModifier::Ctrl, "\"ctrl\"", "双击 Ctrl", "Ctrl"),
            (DoubleTapModifier::Alt, "\"alt\"", "双击 Alt", "Alt"),
            (DoubleTapModifier::Shift, "\"shift\"", "双击 Shift", "Shift"),
        ];
        assert_eq!(DoubleTapModifier::ALL.len(), expected_mods.len());
        for (variant, expected_json, label, short_label) in expected_mods {
            assert_eq!(variant.label(), label);
            assert_eq!(variant.short_label(), short_label);
            let encoded = serde_json::to_string(&variant).expect("serialize modifier");
            assert_eq!(encoded, expected_json);
            let decoded: DoubleTapModifier =
                serde_json::from_str(&encoded).expect("deserialize modifier");
            assert_eq!(decoded, variant);
        }

        let expected_actions = [
            (
                DoubleTapAction::SmartSelectionOrPanel,
                "\"smart-selection-or-panel\"",
                "划词翻译 / 百宝袋",
            ),
            (DoubleTapAction::Screenshot, "\"screenshot\"", "区域截图"),
            (
                DoubleTapAction::TogglePawPanel,
                "\"toggle-paw-panel\"",
                "展开 / 收起百宝袋",
            ),
        ];
        assert_eq!(DoubleTapAction::ALL.len(), expected_actions.len());
        for (variant, expected_json, label) in expected_actions {
            assert_eq!(variant.label(), label);
            let encoded = serde_json::to_string(&variant).expect("serialize action");
            assert_eq!(encoded, expected_json);
            let decoded: DoubleTapAction =
                serde_json::from_str(&encoded).expect("deserialize action");
            assert_eq!(decoded, variant);
        }

        assert!(DoubleTapModifier::Ctrl.matches_vk(VK_CONTROL_CODE));
        assert!(DoubleTapModifier::Ctrl.matches_vk(VK_LCONTROL_CODE));
        assert!(DoubleTapModifier::Ctrl.matches_vk(VK_RCONTROL_CODE));
        assert!(!DoubleTapModifier::Ctrl.matches_vk(VK_LMENU_CODE));
        assert!(DoubleTapModifier::Alt.matches_vk(VK_MENU_CODE));
        assert!(DoubleTapModifier::Alt.matches_vk(VK_LMENU_CODE));
        assert!(DoubleTapModifier::Alt.matches_vk(VK_RMENU_CODE));
        assert!(DoubleTapModifier::Shift.matches_vk(VK_SHIFT_CODE));
        assert!(DoubleTapModifier::Shift.matches_vk(VK_LSHIFT_CODE));
        assert!(DoubleTapModifier::Shift.matches_vk(VK_RSHIFT_CODE));
        assert!(!DoubleTapModifier::Off.matches_vk(VK_LCONTROL_CODE));
    }

    #[test]
    fn normalize_grabbed_text_trims_and_caps() {
        assert_eq!(normalize_grabbed_text("   \r\n\t "), None);
        assert_eq!(
            normalize_grabbed_text("  hello world \n"),
            Some("hello world".to_string())
        );

        let long_cjk = "猫".repeat(4500);
        let normalized = normalize_grabbed_text(&long_cjk).expect("non-empty");
        assert_eq!(normalized.chars().count(), 4000);
    }

    #[test]
    fn service_disabled_and_noop_under_tests() {
        let mut service = QuickTriggerService::new_disabled(|| {});
        service.sync_config(DoubleTapModifier::Ctrl, DoubleTapAction::Screenshot);
        assert!(service.poll_events().is_empty());
        service.sync_config(DoubleTapModifier::Off, DoubleTapAction::TogglePawPanel);
        assert!(service.poll_events().is_empty());
    }
}
