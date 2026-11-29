//! 键鼠空闲时长和桌面会话锁屏状态。

#[cfg(windows)]
use std::{
    sync::Mutex,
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
