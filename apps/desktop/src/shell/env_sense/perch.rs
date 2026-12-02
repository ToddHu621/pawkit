//! Window geometry only. Handles and process IDs live for the current session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowId {
    pub handle: isize,
    pub process: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LedgeWindow {
    pub id: WindowId,
    pub bounds: [i32; 4],
    pub work: [i32; 4],
    pub moving: bool,
}
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

static MOVE_HOOK_READY: AtomicBool = AtomicBool::new(false);
static WATCH_OPENS: AtomicBool = AtomicBool::new(false);
static OPENED: Mutex<Vec<(WindowId, std::time::Instant)>> = Mutex::new(Vec::new());

pub(crate) fn watch_new_windows(enabled: bool) {
    if WATCH_OPENS.swap(enabled, Ordering::Relaxed) && !enabled {
        OPENED.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }
}

static SUPPORT_HWND: AtomicIsize = AtomicIsize::new(0);
static SUPPORT_CHANGED: AtomicBool = AtomicBool::new(false);

pub(crate) fn watch_support(window: Option<WindowId>) {
    SUPPORT_HWND.store(window.map_or(0, |w| w.handle), Ordering::Relaxed);
    SUPPORT_CHANGED.store(false, Ordering::Release);
}

#[cfg(windows)]
pub(crate) fn record_support_change(handle: isize) -> bool {
    if handle != 0 && SUPPORT_HWND.load(Ordering::Relaxed) == handle {
        SUPPORT_CHANGED.store(true, Ordering::Release);
        true
    } else { false }
}

pub(crate) fn take_support_change() -> bool {
    SUPPORT_CHANGED.swap(false, Ordering::AcqRel)
}

static WATCH_MOVES: AtomicBool = AtomicBool::new(false);
static MOVE_START: Mutex<Option<LedgeWindow>> = Mutex::new(None);

#[cfg(windows)]
pub(crate) fn set_move_hook_ready(ready: bool) {
    MOVE_HOOK_READY.store(ready, Ordering::Relaxed);
}

pub(crate) fn watch_window_moves(enabled: bool) -> bool {
    if WATCH_MOVES.load(Ordering::Relaxed) != enabled {
        WATCH_MOVES.store(enabled, Ordering::Relaxed);
        if !enabled {
            take_move_start();
        }
    }
    MOVE_HOOK_READY.load(Ordering::Relaxed)
}

pub(crate) fn take_move_start() -> Option<LedgeWindow> {
    MOVE_START.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(windows)]
pub(crate) use win::{
    exposed, observe, record_move_start, record_window_open, take_new_window,
};
#[cfg(not(windows))]
pub(crate) fn take_new_window() -> Option<WindowId> {
    None
}
#[cfg(not(windows))]
pub(crate) fn observe(_: Option<WindowId>, _: Option<WindowId>) -> Option<LedgeWindow> {
    None
}
#[cfg(not(windows))]
pub(crate) fn exposed(_: WindowId, _: [i32; 4]) -> bool {
    false
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::shell::env_sense::avoidance::is_external_app_window;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn id(hwnd: HWND) -> Option<WindowId> {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
        }
        (process != 0).then_some(WindowId {
            handle: hwnd.0 as isize,
            process,
        })
    }
    fn has_app_frame(hwnd: HWND) -> bool {
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let extended = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if style & WS_CHILD.0 != 0 || extended & WS_EX_NOACTIVATE.0 != 0 {
                return false;
            }
            style & WS_CAPTION.0 == WS_CAPTION.0
                || style & WS_THICKFRAME.0 != 0
                || (extended & WS_EX_APPWINDOW.0 != 0 && GetWindow(hwnd, GW_OWNER).is_err())
        }
    }

    /// Keep only the latest starting geometry. Windows issues this event for both mouse
    /// and keyboard moves. The app later verifies the same window translated and settled.
    pub(crate) fn record_move_start(hwnd: HWND) {
        if WATCH_MOVES.load(Ordering::Relaxed) {
            let window = id(hwnd).and_then(|id| observe(Some(id), None));
            *MOVE_START.lock().unwrap_or_else(|e| e.into_inner()) = window;
        }
    }

    // A SHOW event identifies a newly visible top-level window. Foreground changes alone
    // (including Alt+Tab) do not enqueue a climb.
    pub(crate) fn record_window_open(hwnd: HWND) -> bool {
        if !WATCH_OPENS.load(Ordering::Relaxed) { return false; }
        unsafe {
            if GetAncestor(hwnd, GA_ROOT) != hwnd || !is_external_app_window(hwnd) {
                return false;
            }
            // A framed secondary window is a ledge too. Menus and tooltips are not.
            if GetWindow(hwnd, GW_OWNER).is_ok() && !has_app_frame(hwnd) {
                return false;
            }
            let Some(id) = id(hwnd).filter(|id| id.process != GetCurrentProcessId()) else { return false; };
            let mut shown = OPENED.lock().unwrap_or_else(|p| p.into_inner());
            shown.retain(|(seen, _)| *seen != id);
            if shown.len() >= 24 { shown.remove(0); }
            shown.push((id, std::time::Instant::now()));
            true
        }
    }

    pub(crate) fn take_new_window() -> Option<WindowId> {
        let mut shown = OPENED.lock().unwrap_or_else(|p| p.into_inner());
        shown.retain(|(_, at)| at.elapsed().as_secs() < 5);
        // A newly shown application need not claim keyboard focus. Geometry is
        // validated after the opening animation in the desktop controller.
        let (latest, _) = shown.pop()?;
        shown.clear();
        Some(latest)
    }

    fn bounds(hwnd: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut r as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .ok()?;
        }
        (r.right > r.left && r.bottom > r.top).then_some(r)
    }
    fn array(r: RECT) -> [i32; 4] {
        [r.left, r.top, r.right, r.bottom]
    }
    pub(crate) fn observe(
        pinned: Option<WindowId>,
        previous: Option<WindowId>,
    ) -> Option<LedgeWindow> {
        unsafe {
            let foreground = GetForegroundWindow();
            let candidate = if let Some(pinned) = pinned {
                pinned
            } else {
                let fg = id(foreground)?;
                if fg.process == GetCurrentProcessId() {
                    // The existing foreground-change hook remembers the window active before the nest opened.
                    let previous_handle =
                        crate::shell::native_stage::last_external_foreground_hwnd();
                    id(HWND(previous_handle as _)).or(previous)?
                } else {
                    fg
                }
            };
            let hwnd = HWND(candidate.handle as _);
            if id(hwnd) != Some(candidate)
                || candidate.process == GetCurrentProcessId()
                || !is_external_app_window(hwnd)
                || IsIconic(hwnd).as_bool()
                || IsZoomed(hwnd).as_bool()
                || GetAncestor(hwnd, GA_ROOT) != hwnd
            {
                return None;
            }
            if !has_app_frame(hwnd) {
                return None;
            }
            let r = bounds(hwnd)?;
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            let mut mon = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if monitor.0.is_null() || !GetMonitorInfoW(monitor, &mut mon).as_bool() {
                return None;
            }
            if r.left <= mon.rcMonitor.left + 1
                && r.top <= mon.rcMonitor.top + 1
                && r.right >= mon.rcMonitor.right - 1
                && r.bottom >= mon.rcMonitor.bottom - 1
            {
                return None;
            }
            let mut gui = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let moving = GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut gui).is_ok()
                && gui.hwndMoveSize == hwnd;
            Some(LedgeWindow {
                id: candidate,
                bounds: array(r),
                work: array(mon.rcWork),
                moving,
            })
        }
    }

    /// Check the support segment in Z order, including when Pawkit's own UI is in front.
    pub(crate) fn exposed(target: WindowId, rect: [i32; 4]) -> bool {
        unsafe {
            let target_hwnd = HWND(target.handle as _);
            if id(target_hwnd) != Some(target) {
                return false;
            }
            let mut item = GetWindow(target_hwnd, GW_HWNDPREV);
            for _ in 0..256 {
                let Ok(hwnd) = item else { return true };
                item = GetWindow(hwnd, GW_HWNDPREV);
                if !IsWindowVisible(hwnd).as_bool()
                    || IsIconic(hwnd).as_bool()
                    || id(hwnd).is_none_or(|w| w.process == GetCurrentProcessId())
                {
                    continue;
                }
                let mut cloaked = 0u32;
                let _ = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    (&mut cloaked as *mut u32).cast(),
                    4,
                );
                if cloaked != 0 {
                    continue;
                }
                if let Some(r) = bounds(hwnd) {
                    if r.left < rect[2]
                        && r.right > rect[0]
                        && r.top < rect[3]
                        && r.bottom > rect[1]
                    {
                        return false;
                    }
                }
            }
            false
        }
    }
}
