//! 百宝袋全局快捷键（`Ctrl+Alt+P`）唤起与键盘焦点接管/自动归还。
//!
//! - 鼠标悬停/点击打开百宝袋时继续保持 `WS_EX_NOACTIVATE`，绝不打断原窗口输入；
//! - 通过全局快捷键打开时临时接管键盘焦点（支持 `←/→` 切页、`Tab`/`Enter`/`Esc` 操作），
//!   关闭时仅当百宝袋仍在前台且原窗口仍属于其他进程才将焦点无缝归还给原窗口。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static HOTKEY_ENABLED: AtomicBool = AtomicBool::new(true);
static HOTKEY_FIRED: AtomicBool = AtomicBool::new(false);
static HOTKEY_STARTED: OnceLock<()> = OnceLock::new();

/// 纯逻辑判定：关闭快捷键展开的面板时，是否应把前台焦点交还给原窗口。
#[inline]
pub fn should_return_focus(
    own_hwnd: isize,
    prev_hwnd: isize,
    cur_foreground: isize,
    prev_is_external: bool,
) -> bool {
    own_hwnd != 0
        && prev_hwnd != 0
        && prev_hwnd != own_hwnd
        && cur_foreground == own_hwnd
        && prev_is_external
}

pub fn set_paw_hotkey_enabled(enabled: bool) {
    HOTKEY_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn take_paw_hotkey_fired() -> bool {
    HOTKEY_FIRED.swap(false, Ordering::AcqRel)
}

/// 启动零轮询 `RegisterHotKey(Ctrl+Alt+P)` 后台监听线程（重复调用幂等）。
pub fn ensure_paw_hotkey_listener(wake: impl Fn() + Send + 'static) {
    HOTKEY_STARTED.get_or_init(|| {
        #[cfg(windows)]
        {
            let _ = std::thread::Builder::new()
                .name("pawkit-paw-hotkey".into())
                .spawn(move || run_hotkey_loop(Box::new(wake)));
        }
        #[cfg(not(windows))]
        {
            let _ = wake;
        }
    });
}

#[cfg(windows)]
fn run_hotkey_loop(wake: Box<dyn Fn() + Send>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};

    const HOTKEY_ID: i32 = 0x504B; // "PK"
    const VK_P: u32 = 0x50;

    unsafe {
        if RegisterHotKey(
            HWND(std::ptr::null_mut()),
            HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_P,
        )
        .is_err()
        {
            return;
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_HOTKEY
                && msg.wParam.0 as i32 == HOTKEY_ID
                && HOTKEY_ENABLED.load(Ordering::Relaxed)
            {
                HOTKEY_FIRED.store(true, Ordering::Release);
                wake();
            }
        }
        let _ = UnregisterHotKey(HWND(std::ptr::null_mut()), HOTKEY_ID);
    }
}

/// 管理单次快捷键唤起百宝袋期间的键盘焦点所有权。
#[derive(Default)]
pub struct PanelKeyboardFocus {
    holding: bool,
    previous_hwnd: isize,
}

impl PanelKeyboardFocus {
    pub fn is_holding(&self) -> bool {
        self.holding
    }

    pub fn take(&mut self, own_hwnd_raw: isize) {
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, SetForegroundWindow,
            };
            if own_hwnd_raw == 0 {
                return;
            }
            let fg = GetForegroundWindow().0 as isize;
            if !self.holding && fg != 0 && fg != own_hwnd_raw && is_external_window(fg) {
                self.previous_hwnd = fg;
            }
            self.holding = true;
            let _ = SetForegroundWindow(HWND(own_hwnd_raw as *mut _));
        }
        #[cfg(not(windows))]
        {
            let _ = own_hwnd_raw;
            self.holding = true;
        }
    }

    pub fn release(&mut self, own_hwnd_raw: isize, give_back: bool) {
        if !self.holding {
            return;
        }
        self.holding = false;
        let prev = std::mem::take(&mut self.previous_hwnd);
        if !give_back {
            return;
        }
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, SetForegroundWindow,
            };
            let cur_fg = GetForegroundWindow().0 as isize;
            let ext = is_external_window(prev);
            if should_return_focus(own_hwnd_raw, prev, cur_fg, ext) {
                let _ = SetForegroundWindow(HWND(prev as *mut _));
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (own_hwnd_raw, prev);
        }
    }
}

#[cfg(windows)]
fn is_external_window(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
        let hwnd = HWND(hwnd_raw as *mut _);
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid != 0 && pid != GetCurrentProcessId()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_return_focus_only_when_panel_still_owns_foreground_and_previous_is_external() {
        assert!(should_return_focus(100, 200, 100, true));
        // 用户已切换到第三个窗口 -> 不抢回
        assert!(!should_return_focus(100, 200, 300, true));
        // 原窗口属于本进程或已销毁 -> 不归还
        assert!(!should_return_focus(100, 200, 100, false));
        assert!(!should_return_focus(100, 100, 100, true));
        assert!(!should_return_focus(100, 0, 100, true));
    }
}
