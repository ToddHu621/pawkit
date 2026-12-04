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
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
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
static SUPPORT_CHANGE: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SupportChange {
    None,
    ZOrder,
    Moved,
    Withdrawn,
}

pub(crate) fn watch_support(window: Option<WindowId>) {
    SUPPORT_HWND.store(window.map_or(0, |w| w.handle), Ordering::Relaxed);
    SUPPORT_CHANGE.store(SupportChange::None as u8, Ordering::Release);
}

#[cfg(windows)]
pub(crate) fn record_support_change(handle: isize, change: SupportChange) -> bool {
    if handle != 0 && SUPPORT_HWND.load(Ordering::Relaxed) == handle {
        // A move after a hide must not erase the end of the previous visit.
        SUPPORT_CHANGE.fetch_max(change as u8, Ordering::Release);
        true
    } else {
        false
    }
}

#[cfg(windows)]
pub(crate) fn record_foreground_change() -> bool {
    if SUPPORT_HWND.load(Ordering::Relaxed) != 0 {
        SUPPORT_CHANGE.fetch_max(SupportChange::ZOrder as u8, Ordering::Release);
        true
    } else {
        false
    }
}

pub(crate) fn take_support_change() -> SupportChange {
    match SUPPORT_CHANGE.swap(SupportChange::None as u8, Ordering::AcqRel) {
        v if v == SupportChange::Withdrawn as u8 => SupportChange::Withdrawn,
        v if v == SupportChange::Moved as u8 => SupportChange::Moved,
        v if v == SupportChange::ZOrder as u8 => SupportChange::ZOrder,
        _ => SupportChange::None,
    }
}

#[cfg(all(test, windows))]
#[test]
fn withdrawing_the_active_rail_takes_priority_over_a_location_change() {
    let active = WindowId { handle: 42, process: 23 };
    watch_support(None);
    assert!(!record_foreground_change());
    watch_support(Some(active));
    assert!(record_foreground_change());
    assert!(take_support_change() == SupportChange::ZOrder);
    assert!(record_foreground_change());
    assert!(record_support_change(active.handle, SupportChange::Moved));
    assert!(take_support_change() == SupportChange::Moved);
    assert!(!record_support_change(active.handle + 1, SupportChange::Withdrawn));
    assert!(record_support_change(active.handle, SupportChange::Withdrawn));
    assert!(record_support_change(active.handle, SupportChange::Moved));
    assert!(record_foreground_change());
    assert!(take_support_change() == SupportChange::Withdrawn);
    assert!(take_support_change() == SupportChange::None);
    watch_support(None);
}

static WATCH_MOVES: AtomicBool = AtomicBool::new(false);
#[derive(Default)]
struct MoveWatch {
    window: Option<WindowId>,
    start: Option<LedgeWindow>,
}
static MOVE_WATCH: Mutex<MoveWatch> = Mutex::new(MoveWatch { window: None, start: None });

#[cfg(windows)]
pub(crate) fn set_move_hook_ready(ready: bool) {
    MOVE_HOOK_READY.store(ready, Ordering::Relaxed);
}

pub(crate) fn watch_window_moves(enabled: bool) -> bool {
    if WATCH_MOVES.swap(enabled, Ordering::Relaxed) && !enabled {
        *MOVE_WATCH.lock().unwrap_or_else(|e| e.into_inner()) = MoveWatch::default();
    }
    MOVE_HOOK_READY.load(Ordering::Relaxed)
}

pub(crate) fn take_move_start() -> Option<LedgeWindow> {
    MOVE_WATCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .start
        .take()
}

pub(crate) fn release_window_move() {
    let mut watch = MOVE_WATCH.lock().unwrap_or_else(|e| e.into_inner());
    if watch.start.is_none() {
        watch.window = None;
    }
}

#[cfg(windows)]
pub(crate) fn is_watching_window_move(handle: isize) -> bool {
    WATCH_MOVES.load(Ordering::Relaxed)
        && MOVE_WATCH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window
            .is_some_and(|window| window.handle == handle)
}

#[cfg(windows)]
pub(crate) use win::{
    exposed, observe, record_move_start, record_pointer_move, record_window_open, withdrawn,
};
pub(crate) fn take_new_windows() -> Vec<WindowId> {
    let mut shown = OPENED.lock().unwrap_or_else(|p| p.into_inner());
    std::mem::take(&mut *shown)
        .into_iter()
        .filter_map(|(window, at)| (at.elapsed().as_secs() < 5).then_some(window))
        .collect()
}
#[cfg(not(windows))]
pub(crate) fn observe(_: Option<WindowId>, _: Option<WindowId>) -> Option<LedgeWindow> {
    None
}
#[cfg(not(windows))]
pub(crate) fn exposed(_: WindowId, _: [i32; 4]) -> bool {
    false
}
#[cfg(not(windows))]
pub(crate) fn withdrawn(_: WindowId) -> bool {
    false
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::shell::env_sense::avoidance::{is_app_window_candidate, is_external_app_window};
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

    pub(crate) fn withdrawn(window: WindowId) -> bool {
        let hwnd = HWND(window.handle as _);
        unsafe {
            if id(hwnd) != Some(window)
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
            {
                return true;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4)
                .is_ok() && cloaked != 0
        }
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
    pub(crate) fn record_move_start(hwnd: HWND) -> bool {
        if !WATCH_MOVES.load(Ordering::Relaxed) {
            return false;
        }
        let Some(window) = id(hwnd).and_then(|id| observe(Some(id), None)) else {
            return false;
        };
        let mut watch = MOVE_WATCH.lock().unwrap_or_else(|e| e.into_inner());
        watch.window = Some(window.id);
        watch.start = Some(window);
        true
    }

    /// A custom title bar may only publish location changes while the user drags.
    pub(crate) fn record_pointer_move(hwnd: HWND) -> bool {
        if !WATCH_MOVES.load(Ordering::Relaxed)
            || is_watching_window_move(hwnd.0 as isize)
            || !crate::shell::native_stage::is_primary_mouse_down()
            || unsafe { GetForegroundWindow() } != hwnd
        {
            return false;
        }
        record_move_start(hwnd)
    }

    // A show, restore or reveal can precede the first visible frame. Check visibility when
    // sampling the window, after the shell and the app have finished updating its state.
    pub(crate) fn record_window_open(hwnd: HWND) -> bool {
        if !WATCH_OPENS.load(Ordering::Relaxed) { return false; }
        unsafe {
            if GetAncestor(hwnd, GA_ROOT) != hwnd || !is_app_window_candidate(hwnd) {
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

    fn bounds(hwnd: HWND) -> Option<RECT> {
        let mut r = RECT::default();
        let has_area = |rect: RECT| rect.right > rect.left && rect.bottom > rect.top;
        unsafe {
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut r as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok() && has_area(r)
            {
                return Some(r);
            }
            GetWindowRect(hwnd, &mut r).ok()?;
        }
        has_area(r).then_some(r)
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
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TRANSPARENT.0 != 0 {
                    continue;
                }
                if ex & WS_EX_LAYERED.0 != 0 {
                    let mut alpha = 255u8;
                    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                    if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags))
                        .is_ok()
                        && (flags & LWA_ALPHA) != LAYERED_WINDOW_ATTRIBUTES_FLAGS(0)
                        && alpha == 0
                    {
                        continue;
                    }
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
