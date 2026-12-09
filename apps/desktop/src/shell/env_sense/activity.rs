//! 键鼠空闲时长、桌面会话锁屏状态与显示器息屏（GUID_SESSION_DISPLAY_STATUS）监听。

#[cfg(windows)]
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

/// 用户距离上次键鼠输入的空闲秒数。
pub fn user_idle_seconds() -> f64 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        if GetLastInputInfo(&mut info).as_bool() {
            GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0
        } else {
            0.0
        }
    }
    #[cfg(not(windows))]
    {
        0.0
    }
}

/// 当前桌面会话是否处于锁屏状态（2 秒缓存，避免高频系统调用）。
pub fn screen_locked() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::RemoteDesktop::{
            WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW,
            WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
        };
        static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
        let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, locked)) = *guard {
            if at.elapsed() < Duration::from_secs(2) {
                return locked;
            }
        }
        let locked = unsafe {
            let mut buf = windows::core::PWSTR::null();
            let mut len = 0u32;
            if WTSQuerySessionInformationW(
                WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut buf,
                &mut len,
            )
            .is_ok()
                && !buf.is_null()
            {
                let info = &*(buf.0 as *const WTSINFOEXW);
                let is_locked = info.Level == 1
                    && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_LOCK as i32;
                WTSFreeMemory(buf.0 as *mut core::ffi::c_void);
                is_locked
            } else {
                false
            }
        };
        *guard = Some((Instant::now(), locked));
        locked
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 根据 `POWERBROADCAST_SETTING` 的 `DataLength` 与 `Data` 字段解析会话显示器电源状态：
/// 仅当 `data_len >= 4 && value == 0` 时认定显示器已息屏；`1`（亮屏）或 `2`（变暗）均视为可见。
#[inline]
pub(crate) fn parse_session_display_off(data_len: u32, value: u32) -> Option<bool> {
    if data_len < 4 {
        return None;
    }
    Some(value == 0)
}

#[cfg(windows)]
static DISPLAY_OFF: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static WATCHER_STARTED: OnceLock<()> = OnceLock::new();

#[cfg(windows)]
fn ensure_display_power_watcher() {
    WATCHER_STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("pawkit-display-power".into())
            .spawn(run_display_power_loop);
    });
}

#[cfg(windows)]
fn run_display_power_loop() {
    use windows::core::{w, GUID};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Power::{
        RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
        HPOWERNOTIFY, POWERBROADCAST_SETTING,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        KillTimer, RegisterClassW, SetTimer, TranslateMessage, DEVICE_NOTIFY_WINDOW_HANDLE,
        MSG, PBT_POWERSETTINGCHANGE, WM_DESTROY, WM_POWERBROADCAST, WM_TIMER, WNDCLASSW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    // GUID_SESSION_DISPLAY_STATUS = {2B84C20E-AD23-4DDF-93DB-05FFBD7EFCA5}
    // 仅反映当前交互会话显示状态，避免本机息屏时误判远程桌面会话。
    const GUID_SESSION_DISPLAY_STATUS: GUID =
        GUID::from_u128(0x2B84C20E_AD23_4DDF_93DB_05FFBD7EFCA5);
    const RECHECK_TIMER_ID: usize = 0x5057;
    const RECHECK_INTERVAL_MS: u32 = 60_000;

    static NOTIFY_HANDLE: Mutex<isize> = Mutex::new(0);

    unsafe fn register_notify(hwnd: HWND) {
        let mut guard = NOTIFY_HANDLE.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != 0 {
            let _ = UnregisterPowerSettingNotification(HPOWERNOTIFY(*guard));
            *guard = 0;
        }
        if let Ok(handle) = RegisterPowerSettingNotification(
            windows::Win32::Foundation::HANDLE(hwnd.0),
            &GUID_SESSION_DISPLAY_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        ) {
            *guard = handle.0;
        }
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if msg == WM_POWERBROADCAST && wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 {
            let setting = &*(lp.0 as *const POWERBROADCAST_SETTING);
            if setting.PowerSetting == GUID_SESSION_DISPLAY_STATUS {
                let value = if setting.DataLength >= 4 {
                    std::ptr::read_unaligned(std::ptr::addr_of!(setting.Data[0]) as *const u32)
                } else {
                    1
                };
                if let Some(off) = parse_session_display_off(setting.DataLength, value) {
                    let prev = DISPLAY_OFF.swap(off, Ordering::Relaxed);
                    if off && !prev {
                        let _ = SetTimer(hwnd, RECHECK_TIMER_ID, RECHECK_INTERVAL_MS, None);
                    } else if !off && prev {
                        let _ = KillTimer(hwnd, RECHECK_TIMER_ID);
                    }
                }
            }
            return LRESULT(1);
        }
        if msg == WM_TIMER && wp.0 == RECHECK_TIMER_ID {
            if DISPLAY_OFF.load(Ordering::Relaxed) {
                // 重新注册一次会立即触发 Windows 推送当前状态，防止漏掉亮屏广播导致永久休眠。
                register_notify(hwnd);
            } else {
                let _ = KillTimer(hwnd, RECHECK_TIMER_ID);
            }
            return LRESULT(0);
        }
        if msg == WM_DESTROY {
            let mut guard = NOTIFY_HANDLE.lock().unwrap_or_else(|e| e.into_inner());
            if *guard != 0 {
                let _ = UnregisterPowerSettingNotification(HPOWERNOTIFY(*guard));
                *guard = 0;
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let class = w!("PawkitDisplayPowerWatch");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: HINSTANCE(module.0),
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Pawkit Display Watch"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            HINSTANCE(module.0),
            None,
        ) else {
            return;
        };
        register_notify(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = DestroyWindow(hwnd);
    }
}

/// 当前交互会话显示器是否处于硬件息屏状态（与锁屏共同作为零渲染、零轮询休眠门控）。
pub fn display_powered_off() -> bool {
    #[cfg(windows)]
    {
        ensure_display_power_watcher();
        DISPLAY_OFF.load(Ordering::Relaxed)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 当主舞台或顶部胶囊捕获到指针/交互活动时立即清除息屏标志，兜底覆盖可能丢失的电源广播。
pub fn mark_display_active() {
    #[cfg(windows)]
    {
        DISPLAY_OFF.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_session_display_off_distinguishes_off_on_dimmed_and_short_payloads() {
        assert_eq!(parse_session_display_off(0, 0), None);
        assert_eq!(parse_session_display_off(2, 0), None);
        assert_eq!(parse_session_display_off(4, 0), Some(true));
        assert_eq!(parse_session_display_off(4, 1), Some(false));
        assert_eq!(parse_session_display_off(4, 2), Some(false));
    }
}
