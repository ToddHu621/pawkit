//! Win32 主舞台窗口、前台监视与键鼠状态。

mod aim_overlay;
mod region;
mod top_paw;
mod virtual_desktop;

pub use aim_overlay::AimOverlayStage;
pub(super) use region::refresh_regions_for_ole_drag;
pub use top_paw::TopPawStage;
pub use virtual_desktop::{notify_taskbar_created, set_pin_across_virtual_desktops};
use virtual_desktop::{pin_across_virtual_desktops_enabled, taskbar_generation, VirtualDesktopPin};

use self::region::{empty_region, set_stage_region, CaptionButtons, StageRegion};
use super::geometry::{
    clamp_stage_rect_to_work_area, resolve_desktop_placement_with_surface,
    COMPACT_STAGE_W, COMPACT_X_OFFSET, PEEK_DEFAULT_ALONG_SIDE, WORLD_GROUND_Y,
};
use super::hit_test::{hit_state, top_paw_hit_state, HitSnapshot};
use super::monitors::note_monitor_layout_message;
use crate::config::EdgeDock;
use eframe::egui::{self, Pos2, Rect};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmEnableBlurBehindWindow, DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_BB_BLURREGION,
    DWM_BB_ENABLE, DWM_BLURBEHIND,
};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint,
    MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFO, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SetFocus, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

const SUBCLASS_ID: usize = 0x4A49_4E42; // "JINB"
const TOP_PAW_SUBCLASS_ID: usize = 0x504B_5450; // "PKTP"
static PERCH_REPAINT: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();
static FG_CHANGED: AtomicBool = AtomicBool::new(false);
static DRAWER_OPEN: AtomicBool = AtomicBool::new(false);
static DESKTOP_GAZE_WATCH: AtomicBool = AtomicBool::new(false);
static OUTSIDE_DISMISS: AtomicBool = AtomicBool::new(false);
static ESCAPE_DISMISS: AtomicBool = AtomicBool::new(false);
static MAIN_STAGE_HWND: AtomicIsize = AtomicIsize::new(0);
static MAIN_STAGE_KEEP_TOPMOST: AtomicBool = AtomicBool::new(false);
static CAPTION_YIELDING: AtomicBool = AtomicBool::new(false);
static TOP_PAW_HWND: AtomicIsize = AtomicIsize::new(0);
pub(super) static TOP_PAW_KEEP_TOPMOST: AtomicBool = AtomicBool::new(false);
pub(super) static TOP_PAW_KEEP_ABOVE_TASKBAR: AtomicBool = AtomicBool::new(false);
pub(super) static TOP_PAW_CLICK_THROUGH: AtomicBool = AtomicBool::new(false);

pub fn set_top_paw_click_through(enabled: bool) {
    TOP_PAW_CLICK_THROUGH.store(enabled, Ordering::Relaxed);
}
static REGION_GENERATION: AtomicU64 = AtomicU64::new(0);
static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn take_foreground_changed() -> bool {
    FG_CHANGED.swap(false, Ordering::Relaxed)
}

pub fn last_external_foreground_hwnd() -> isize {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != GetCurrentProcessId() {
                LAST_EXTERNAL_HWND.store(fg.0 as isize, Ordering::Relaxed);
            }
        }
    }
    LAST_EXTERNAL_HWND.load(Ordering::Relaxed)
}

pub fn set_desktop_gaze_watch(enabled: bool) {
    DESKTOP_GAZE_WATCH.store(enabled, Ordering::Relaxed);
}

pub fn set_drawer_open_watch(open: bool) {
    let was_open = DRAWER_OPEN.swap(open, Ordering::Relaxed);
    if !open || !was_open {
        OUTSIDE_DISMISS.store(false, Ordering::Relaxed);
        ESCAPE_DISMISS.store(false, Ordering::Relaxed);
    }
}

pub fn take_outside_drawer_dismiss() -> bool {
    OUTSIDE_DISMISS.swap(false, Ordering::Relaxed)
}

pub fn take_drawer_escape() -> bool {
    ESCAPE_DISMISS.swap(false, Ordering::Relaxed)
}

fn enable_alpha_composition(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        let region = CreateRectRgn(0, 0, -1, -1);
        if region.0.is_null() {
            return Err(windows::core::Error::from_win32());
        }
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: true.into(),
            hRgnBlur: region,
            ..Default::default()
        };
        let res = DwmEnableBlurBehindWindow(hwnd, &blur);
        let _ = DeleteObject(region);
        res
    }
}

pub(super) unsafe fn guard_windowpos_topmost(lp: LPARAM, keep_topmost: bool) {
    if !keep_topmost || lp.0 == 0 {
        return;
    }
    let wp = &mut *(lp.0 as *mut WINDOWPOS);
    if (wp.flags.0 & SWP_NOZORDER.0) != 0 {
        return;
    }
    let demoting = wp.hwndInsertAfter == HWND_BOTTOM
        || wp.hwndInsertAfter == HWND_NOTOPMOST
        || (!wp.hwndInsertAfter.0.is_null()
            && wp.hwndInsertAfter != HWND_TOPMOST
            && (GetWindowLongPtrW(wp.hwndInsertAfter, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize)
                == 0);
    if demoting {
        wp.hwndInsertAfter = HWND_TOPMOST;
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if note_monitor_layout_message(msg) {
        if let Some(ctx) = PERCH_REPAINT.get() {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
    if msg == WM_WINDOWPOSCHANGING {
        guard_windowpos_topmost(lp, MAIN_STAGE_KEEP_TOPMOST.load(Ordering::Relaxed));
    }
    if matches!(
        msg,
        WM_DWMCOMPOSITIONCHANGED | WM_DISPLAYCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED
    ) || (msg == WM_SHOWWINDOW && wp.0 != 0)
    {
        let res = DefSubclassProc(hwnd, msg, wp, lp);
        let _ = enable_alpha_composition(hwnd);
        if MAIN_STAGE_KEEP_TOPMOST.load(Ordering::Relaxed) {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        return res;
    }
    if msg == WM_NCACTIVATE {
        return DefSubclassProc(hwnd, msg, wp, LPARAM(-1));
    }
    if msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_MOUSEACTIVATE
        && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize != 0
    {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCHITTEST {
        let sx = (lp.0 & 0xffff) as u16 as i16 as i32;
        let sy = ((lp.0 >> 16) & 0xffff) as u16 as i16 as i32;
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_ok() {
            let px = sx - wr.left;
            let py = sy - wr.top;
            let hit = hit_state()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_window_px(px, py);
            return if hit {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            };
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe extern "system" fn on_foreground_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _obj: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    use crate::shell::env_sense::perch::{self, SupportChange};

    let wake_perch = || {
        if let Some(ctx) = PERCH_REPAINT.get() {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    };
    if matches!(
        event,
        EVENT_OBJECT_SHOW | EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_DESTROY | EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED
            | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND
    ) {
        if _obj == OBJID_WINDOW.0 && _child == 0 && !hwnd.0.is_null() {
            let wake = match event {
                EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED | EVENT_SYSTEM_MINIMIZEEND => {
                    perch::record_window_open(hwnd)
                }
                EVENT_OBJECT_LOCATIONCHANGE => {
                    perch::record_support_change(hwnd.0 as isize, SupportChange::Moved)
                        || perch::record_pointer_move(hwnd)
                }
                _ => perch::record_support_change(hwnd.0 as isize, SupportChange::Withdrawn),
            };
            if wake || CAPTION_YIELDING.load(Ordering::Relaxed) {
                wake_perch();
            }
        }
        return;
    }
    if matches!(event, EVENT_SYSTEM_MOVESIZESTART | EVENT_SYSTEM_MOVESIZEEND) && !hwnd.0.is_null() {
        let wake = if event == EVENT_SYSTEM_MOVESIZESTART {
            perch::record_move_start(hwnd)
        } else {
            perch::is_watching_window_move(hwnd.0 as isize)
        };
        if wake {
            wake_perch();
        }
        return;
    }
    if event != EVENT_SYSTEM_FOREGROUND || hwnd.0.is_null() {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != GetCurrentProcessId() {
        LAST_EXTERNAL_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        FG_CHANGED.store(true, Ordering::Relaxed);
        if perch::record_foreground_change() || CAPTION_YIELDING.load(Ordering::Relaxed) {
            wake_perch();
        }
        if TOP_PAW_KEEP_TOPMOST.load(Ordering::Relaxed) {
            let top_raw = TOP_PAW_HWND.load(Ordering::Relaxed);
            if top_raw != 0 {
                let th = HWND(top_raw as *mut _);
                if IsWindow(th).as_bool() {
                    let _ = ensure_topmost_if_buried(
                        th,
                        TOP_PAW_KEEP_ABOVE_TASKBAR.load(Ordering::Relaxed),
                    );
                }
            }
        }
        if MAIN_STAGE_KEEP_TOPMOST.load(Ordering::Relaxed) {
            let main_raw = MAIN_STAGE_HWND.load(Ordering::Relaxed);
            if main_raw != 0 {
                let mh = HWND(main_raw as *mut _);
                if IsWindow(mh).as_bool() {
                    let _ = ensure_topmost_if_buried(mh, false);
                }
            }
        }
    }
}

pub(super) unsafe fn remove_from_taskbar(hwnd: HWND) {
    if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() {
        return;
    }
    // 绝不在主 UI STA 线程上直接做跨进程 Shell COM RPC，否则 combase 的
    // CoWaitForMultipleHandles 会吞掉任务栏点击发来的 WM_SYSCOMMAND(SC_RESTORE)。
    virtual_desktop::schedule_remove_from_taskbar(hwnd);
}

pub(super) fn find_process_window_by_title(title: &str) -> Option<HWND> {
    struct Search<'a> {
        pid: u32,
        target: Vec<u16>,
        found: Option<HWND>,
        _marker: std::marker::PhantomData<&'a ()>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let st = &mut *(lp.0 as *mut Search<'_>);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != st.pid {
            return BOOL(1);
        }
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 && &buf[..len as usize] == st.target.as_slice() {
            st.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }
    let target: Vec<u16> = title.encode_utf16().collect();
    let mut st = Search {
        pid: unsafe { GetCurrentProcessId() },
        target,
        found: None,
        _marker: std::marker::PhantomData,
    };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut Search<'_> as isize));
    }
    st.found
}

pub fn focus_process_window_by_title(title: &str) -> bool {
    let Some(hwnd) = find_process_window_by_title(title) else {
        return false;
    };
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

unsafe fn apply_window_style(hwnd: HWND, editing: bool, topmost: bool, force_z: bool) {
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    let want_style = (style | WS_POPUP.0 as isize)
        & !((WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0)
            as isize);

    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let taskbar_style_changed = (ex & WS_EX_TOOLWINDOW.0 as isize) == 0
        || (ex & WS_EX_APPWINDOW.0 as isize) != 0;
    let was_visible = taskbar_style_changed && IsWindowVisible(hwnd).as_bool();
    if was_visible {
        // Windows Shell keeps an existing taskbar tab when WS_EX_TOOLWINDOW / !WS_EX_APPWINDOW
        // is applied to an already-visible window; hide across the style transition so Explorer
        // drops the tab on both primary and secondary monitors.
        let _ = ShowWindow(hwnd, SW_HIDE);
    }

    let mut frame_changed = false;
    if want_style != style {
        SetWindowLongPtrW(hwnd, GWL_STYLE, want_style);
        frame_changed = true;
    }

    let mut want_ex = (ex | WS_EX_TOOLWINDOW.0 as isize)
        & !(WS_EX_APPWINDOW.0 as isize)
        & !(WS_EX_ACCEPTFILES.0 as isize);
    if editing {
        want_ex &= !(WS_EX_NOACTIVATE.0 as isize);
    } else {
        want_ex |= WS_EX_NOACTIVATE.0 as isize;
    }
    if want_ex != ex {
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want_ex);
        frame_changed = true;
    }

    let currently_topmost = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize) != 0;
    if frame_changed || currently_topmost != topmost || force_z {
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if frame_changed {
            flags |= SWP_FRAMECHANGED;
        }
        let z = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(hwnd, z, 0, 0, 0, 0, flags);
    }
    if was_visible {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = enable_alpha_composition(hwnd);
    }
    if taskbar_style_changed {
        remove_from_taskbar(hwnd);
    }
    // The click that opened an editor can arrive while WM_MOUSEACTIVATE is still
    // non-activating. Give its editor keyboard input on the transition only.
    if editing
        && ex & WS_EX_NOACTIVATE.0 as isize != 0
        && IsWindowVisible(hwnd).as_bool()
        && GetForegroundWindow() != hwnd
    {
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            let _ = SetFocus(hwnd);
        }
    }
}

/// 当置顶窗口丢失 `WS_EX_TOPMOST`、被 `Win+D`/系统最小化隐藏，或 Z 序落到任意普通非置顶窗口
/// （以及任务栏嵌入模式下的任务栏窗口）之下时，静默将其拉回 `HWND_TOPMOST` 之上而不抢焦点。
pub(super) unsafe fn ensure_topmost_if_buried(hwnd: HWND, include_taskbar: bool) -> bool {
    if !IsWindow(hwnd).as_bool() {
        return false;
    }
    if IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        return true;
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if (ex & WS_EX_TOPMOST.0 as isize) == 0 {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        return true;
    }

    let mut tray_hwnds = [HWND::default(); 16];
    let mut tray_count = 0usize;
    if include_taskbar {
        if let Ok(primary) = FindWindowW(windows::core::w!("Shell_TrayWnd"), None) {
            if !primary.0.is_null() && primary != hwnd {
                tray_hwnds[tray_count] = primary;
                tray_count += 1;
            }
        }
        let mut prev_sec = HWND::default();
        while tray_count < tray_hwnds.len() {
            let Ok(sec) = FindWindowExW(
                HWND::default(),
                prev_sec,
                windows::core::w!("Shell_SecondaryTrayWnd"),
                None,
            ) else {
                break;
            };
            if sec.0.is_null() {
                break;
            }
            if sec != hwnd {
                tray_hwnds[tray_count] = sec;
                tray_count += 1;
            }
            prev_sec = sec;
        }
    }
    let trays = &tray_hwnds[..tray_count];

    let mut cur = GetWindow(hwnd, GW_HWNDPREV).ok();
    let mut steps = 0usize;
    while let Some(prev) = cur {
        if prev.0.is_null() || steps >= 64 {
            break;
        }
        let buried_under_tray = include_taskbar && trays.contains(&prev);
        let buried_under_normal = if !buried_under_tray
            && IsWindowVisible(prev).as_bool()
            && !IsIconic(prev).as_bool()
            && (GetWindowLongPtrW(prev, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize) == 0
        {
            let mut cloaked = 0u32;
            let is_cloaked = DwmGetWindowAttribute(
                prev,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast(),
                4,
            )
            .is_ok()
                && cloaked != 0;
            !is_cloaked
        } else {
            false
        };
        if buried_under_tray || buried_under_normal {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            return true;
        }
        cur = GetWindow(prev, GW_HWNDPREV).ok();
        steps += 1;
    }
    false
}

/// 50ms 低功耗接近与外部文件拖拽侦测线程：即使进宝在深度午睡（6fps 呼吸），鼠标一靠近立刻唤醒 60fps 零点击顺毛！
fn spawn_proximity_watcher(hwnd: HWND, ctx: eframe::egui::Context) {
    let raw = hwnd.0 as isize;
    std::thread::Builder::new()
        .name("pawkit-proximity-watch".into())
        .spawn(move || {
            let mut last_cursor = (i32::MIN, i32::MIN);
            let mut was_inside = false;
            let mut was_down = false;
            let mut was_esc = false;
            let mut pressed_inside = false;
            loop {
                let drawer_open = DRAWER_OPEN.load(Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(if drawer_open { 18 } else { 45 }));
                unsafe {
                    let h = HWND(raw as *mut _);
                    if !IsWindow(h).as_bool() {
                        return;
                    }
                    if TOP_PAW_KEEP_TOPMOST.load(Ordering::Relaxed)
                        || TOP_PAW_KEEP_ABOVE_TASKBAR.load(Ordering::Relaxed)
                    {
                        let top_raw = TOP_PAW_HWND.load(Ordering::Relaxed);
                        if top_raw != 0 {
                            let th = HWND(top_raw as *mut _);
                            if IsWindow(th).as_bool() {
                                let _ = ensure_topmost_if_buried(
                                    th,
                                    TOP_PAW_KEEP_ABOVE_TASKBAR.load(Ordering::Relaxed),
                                );
                            }
                        }
                    }
                    if MAIN_STAGE_KEEP_TOPMOST.load(Ordering::Relaxed) {
                        let _ = ensure_topmost_if_buried(h, false);
                    }
                    let mut pt = POINT::default();
                    let mut wr = RECT::default();
                    if GetCursorPos(&mut pt).is_err() || GetWindowRect(h, &mut wr).is_err() {
                        continue;
                    }
                    let visible = IsWindowVisible(h).as_bool();
                    let esc_down = GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0;
                    let down = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0
                        || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
                        || GetAsyncKeyState(VK_MBUTTON.0 as i32) < 0;
                    if drawer_open && visible {
                        if esc_down && !was_esc {
                            ESCAPE_DISMISS.store(true, Ordering::Relaxed);
                            ctx.request_repaint();
                        } else if down && !was_down {
                            let in_main_ui = pt.x >= wr.left
                                && pt.x < wr.right
                                && pt.y >= wr.top
                                && pt.y < wr.bottom
                                && hit_state()
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .contains_ui_or_prop_px(pt.x - wr.left, pt.y - wr.top);
                            let top_raw = TOP_PAW_HWND.load(Ordering::Relaxed);
                            let in_top_ui = if top_raw != 0 {
                                let th = HWND(top_raw as *mut _);
                                let mut twr = RECT::default();
                                IsWindow(th).as_bool()
                                    && IsWindowVisible(th).as_bool()
                                    && GetWindowRect(th, &mut twr).is_ok()
                                    && pt.x >= twr.left
                                    && pt.x < twr.right
                                    && pt.y >= twr.top
                                    && pt.y < twr.bottom
                                    && top_paw_hit_state()
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .contains_ui_or_prop_px(pt.x - twr.left, pt.y - twr.top)
                            } else {
                                false
                            };
                            if !in_main_ui && !in_top_ui {
                                OUTSIDE_DISMISS.store(true, Ordering::Relaxed);
                                ctx.request_repaint();
                            }
                        }
                    }
                    let inside = visible
                        && pt.x >= wr.left - 16
                        && pt.x <= wr.right + 16
                        && pt.y >= wr.top - 16
                        && pt.y <= wr.bottom + 16;
                    if down && !was_down {
                        pressed_inside = inside;
                    }
                    let local_moved = inside && (pt.x, pt.y) != last_cursor;
                    let global_moved = visible
                        && DESKTOP_GAZE_WATCH.load(Ordering::Relaxed)
                        && last_cursor.0 != i32::MIN
                        && (pt.x - last_cursor.0)
                            .saturating_abs()
                            .saturating_add((pt.y - last_cursor.1).saturating_abs())
                            >= 3;
                    if last_cursor.0 == i32::MIN || local_moved || global_moved {
                        last_cursor = (pt.x, pt.y);
                    }

                    if local_moved
                        || global_moved
                        || (inside != was_inside)
                        || (was_down && !down && (pressed_inside || drawer_open))
                    {
                        ctx.request_repaint();
                    }
                    if !down {
                        pressed_inside = false;
                    }
                    was_inside = inside;
                    was_down = down;
                    was_esc = esc_down;
                }
            }
        })
        .ok();
}

pub struct NativeStage {
    hwnd: HWND,
    hook: HWINEVENTHOOK,
    lifetime_hook: HWINEVENTHOOK,
    cloak_hook: HWINEVENTHOOK,
    minimize_hook: HWINEVENTHOOK,
    location_hook: HWINEVENTHOOK,
    region: StageRegion,
    caption_buttons: CaptionButtons,
    applied_topmost: Option<bool>,
    fullscreen_hidden: bool,
    last_fs_check: Instant,
    backdrop: Option<crate::shell::backdrop::GlassBackdrop>,
    backdrop_failed: bool,
    backdrop_active: bool,
    vd_pin: VirtualDesktopPin,
    seen_taskbar_gen: u64,
    last_taskbar_monitor: isize,
}

impl NativeStage {
    pub fn new(cc: &eframe::CreationContext<'_>, topmost: bool) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let hook = unsafe {
            let _ = set_stage_region(hwnd, empty_region());
            MAIN_STAGE_KEEP_TOPMOST.store(topmost, Ordering::Relaxed);
            apply_window_style(hwnd, false, topmost, true);
            let _ = enable_alpha_composition(hwnd);
            let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(on_foreground_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };

        let _ = PERCH_REPAINT.set(cc.egui_ctx.clone());
        let location_hook = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None,
            Some(on_foreground_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        let lifetime_hook = unsafe { SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, None,
            Some(on_foreground_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        let cloak_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_CLOAKED,
                EVENT_OBJECT_UNCLOAKED,
                None,
                Some(on_foreground_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        let minimize_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MINIMIZESTART,
                EVENT_SYSTEM_MINIMIZEEND,
                None,
                Some(on_foreground_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        crate::shell::env_sense::perch::set_move_hook_ready(!hook.is_invalid());
        MAIN_STAGE_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        spawn_proximity_watcher(hwnd, cc.egui_ctx.clone());

        Some(Self {
            hwnd,
            hook,
            lifetime_hook,
            cloak_hook,
            minimize_hook,
            location_hook,
            region: StageRegion::default(),
            caption_buttons: CaptionButtons::default(),
            applied_topmost: Some(topmost),
            fullscreen_hidden: false,
            last_fs_check: Instant::now() - Duration::from_secs(2),
            backdrop: None,
            backdrop_failed: false,
            backdrop_active: false,
            vd_pin: VirtualDesktopPin::default(),
            seen_taskbar_gen: taskbar_generation(),
            last_taskbar_monitor: 0,
        })
    }

    pub fn wake_show(&self, topmost: bool) {
        unsafe {
            if !IsWindow(self.hwnd).as_bool() {
                return;
            }
            if IsIconic(self.hwnd).as_bool() || !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = enable_alpha_composition(self.hwnd);
            }
            if topmost {
                let _ = ensure_topmost_if_buried(self.hwnd, false);
            }
            remove_from_taskbar(self.hwnd);
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// 读取鼠标当前在舞台窗口内的逻辑坐标（不受窗口未激活影响）。
    pub fn cursor_and_stage_origin(&self, ppp: f32) -> Option<(Pos2, (i32, i32))> {
        unsafe {
            let mut pt = POINT::default();
            let mut wr = RECT::default();
            GetCursorPos(&mut pt).ok()?;
            GetWindowRect(self.hwnd, &mut wr).ok()?;
            let cursor = Pos2::new((pt.x - wr.left) as f32 / ppp, (pt.y - wr.top) as f32 / ppp);
            Some((cursor, (wr.left, wr.top)))
        }
    }

    pub fn cursor_screen_px(&self) -> Option<(i32, i32)> {
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).ok()?;
            Some((pt.x, pt.y))
        }
    }

    pub fn window_pos_px(&self) -> Option<(i32, i32)> {
        unsafe {
            let mut wr = RECT::default();
            GetWindowRect(self.hwnd, &mut wr).ok()?;
            Some((wr.left, wr.top))
        }
    }

    /// 查询舞台所在显示器的真实物理刷新率（Hz），用于高刷屏（120/144/165Hz）无抖动整数倍对齐。
    pub fn monitor_refresh_hz(&self) -> u32 {
        unsafe {
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(mon, &mut mi.monitorInfo).as_bool() {
                return 60;
            }
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if EnumDisplaySettingsW(
                windows::core::PCWSTR(mi.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
            )
            .as_bool()
                && dm.dmDisplayFrequency >= 50
            {
                dm.dmDisplayFrequency
            } else {
                60
            }
        }
    }

    /// 将舞台放置到指定物理位置（或默认主显示器工作区右下角），并钳制在显示器工作区内防丢失。
    pub fn place_or_resize(
        &mut self,
        logical_w: f32,
        logical_h: f32,
        ppp: f32,
        saved_pos: Option<[f32; 2]>,
    ) -> Option<[f32; 2]> {
        unsafe {
            let w = (logical_w * ppp).round() as i32;
            let h = (logical_h * ppp).round() as i32;

            let (mut x, mut y) = if let Some([sx, sy]) = saved_pos {
                (sx.round() as i32, sy.round() as i32)
            } else {
                // 默认贴住当前显示器工作区右下角（原版进宝经典位置）
                let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(mon, &mut mi).as_bool() {
                    let wa = mi.rcWork;
                    (wa.right - w - 20, wa.bottom - h + 28)
                } else {
                    (200, 200)
                }
            };

            // 按窗口中心点所在屏幕的工作区温和钳制，防止换屏后掉出屏幕外
            let center = POINT {
                x: x + w / 2,
                y: y + h / 2,
            };
            let mon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let wa = mi.rcWork;
                let is_compact = logical_w <= COMPACT_STAGE_W + 20.0;
                let (cx, cy) = clamp_stage_rect_to_work_area(
                    x, y, w, h, is_compact, ppp, wa.left, wa.top, wa.right, wa.bottom,
                );
                x = cx;
                y = cy;
            }

            let mut cur = RECT::default();
            let need_set = if GetWindowRect(self.hwnd, &mut cur).is_ok() {
                cur.left != x
                    || cur.top != y
                    || (cur.right - cur.left) != w
                    || (cur.bottom - cur.top) != h
            } else {
                true
            };
            if need_set {
                let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            Some([x as f32, y as f32])
        }
    }

    pub fn move_to_px(&self, x: i32, y: i32) {
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn work_area_for_point_or_window(
        &self,
        pt_opt: Option<(i32, i32)>,
    ) -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let mon = if let Some((px, py)) = pt_opt {
                MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
            };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let wa = mi.rcWork;
                Some((wa.left, wa.top, wa.right, wa.bottom))
            } else {
                None
            }
        }
    }

    /// 按紧致贴身视口同步桌面物理窗口（行走期间以 `SWP_NOSIZE` 纯平移跟随猫咪，抽屉展开/收起时零跳变调整尺寸）。
    #[allow(clippy::too_many_arguments)]
    pub fn sync_desktop_viewport(
        &mut self,
        cat_stage_x: f32,
        compact: bool,
        stage_scale: f32,
        has_drawer: bool,
        ppp: f32,
        saved_origin: Option<[f32; 2]>,
    ) -> Option<super::DesktopViewportSync> {
        self.sync_desktop_viewport_with_extra(
            cat_stage_x,
            compact,
            stage_scale,
            has_drawer,
            None,
            ppp,
            saved_origin,
            None,
            false,
        )
    }

    /// 与 `sync_desktop_viewport` 相同，但允许在需要时并入猫爪/音乐短栏/展开面板世界包围盒。
    #[allow(clippy::too_many_arguments)]
    pub fn sync_desktop_viewport_with_extra(
        &mut self,
        cat_stage_x: f32,
        compact: bool,
        stage_scale: f32,
        has_drawer: bool,
        extra_world_rect: Option<Rect>,
        ppp: f32,
        saved_origin: Option<[f32; 2]>,
        current_work_area: Option<(i32, i32, i32, i32)>,
        carry_surface: bool,
    ) -> Option<super::DesktopViewportSync> {
        unsafe {
            let wa = current_work_area.unwrap_or_else(|| {
                let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
                let world_cat_x = cat_stage_x + base_ox;
                let mon = if let Some([sx, sy]) = saved_origin {
                    MonitorFromPoint(
                        POINT {
                            x: (sx + world_cat_x * ppp).round() as i32,
                            y: (sy + WORLD_GROUND_Y * ppp).round() as i32,
                        },
                        MONITOR_DEFAULTTONEAREST,
                    )
                } else {
                    MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
                };
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(mon, &mut mi).as_bool() {
                    (
                        mi.rcWork.left,
                        mi.rcWork.top,
                        mi.rcWork.right,
                        mi.rcWork.bottom,
                    )
                } else {
                    (0, 0, 1920, 1040)
                }
            });

            let mut cur = RECT::default();
            let known_rect = GetWindowRect(self.hwnd, &mut cur).is_ok();
            let retained_size = (carry_surface && known_rect)
                .then_some([cur.right - cur.left, cur.bottom - cur.top]);
            let (resolved_origin, vp, (hwnd_x, hwnd_y, w_px, h_px)) =
                resolve_desktop_placement_with_surface(
                    saved_origin,
                    cat_stage_x,
                    compact,
                    stage_scale,
                    has_drawer,
                    extra_world_rect,
                    ppp,
                    wa,
                    retained_size,
                );

            let (pos_changed, size_changed) = if known_rect {
                (
                    cur.left != hwnd_x || cur.top != hwnd_y,
                    (cur.right - cur.left) != w_px || (cur.bottom - cur.top) != h_px,
                )
            } else {
                (true, true)
            };
            if size_changed {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    hwnd_x,
                    hwnd_y,
                    w_px,
                    h_px,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            } else if pos_changed {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    hwnd_x,
                    hwnd_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            Some((resolved_origin, vp, wa, size_changed))
        }
    }

    /// 将舞台严丝合缝停靠到目标显示器工作区边缘（多屏绝不外溢到副屏，底边绝不遮盖任务栏），返回 `(resolved_anchor_px, along_pt)`。
    pub fn place_edge_docked(
        &mut self,
        dock: EdgeDock,
        logical_w: f32,
        logical_h: f32,
        ppp: f32,
        anchor_px: Option<[f32; 2]>,
    ) -> Option<([f32; 2], f32)> {
        unsafe {
            let w = (logical_w * ppp).round() as i32;
            let h = (logical_h * ppp).round() as i32;
            let mon = if let Some([ax, ay]) = anchor_px {
                MonitorFromPoint(
                    POINT {
                        x: ax.round() as i32,
                        y: ay.round() as i32,
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            } else {
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)
            };
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                return None;
            }
            let wa = mi.rcWork;
            let target_side_along = if logical_h >= 400.0 {
                PEEK_DEFAULT_ALONG_SIDE
            } else {
                (logical_h * 0.54).round()
            };
            let target_bot_along = (logical_w * 0.5).round();
            let (win_x, win_y, resolved, along_pt) = match dock {
                EdgeDock::Right => {
                    let min_ay = wa.top + (96.0 * ppp).round() as i32;
                    let max_ay = (wa.bottom - (88.0 * ppp).round() as i32).max(min_ay);
                    let raw_ay = anchor_px
                        .map(|p| p[1].round() as i32)
                        .unwrap_or(wa.top + ((wa.bottom - wa.top) as f32 * 0.64) as i32);
                    let ay = raw_ay.clamp(min_ay, max_ay);
                    let wx = wa.right - w;
                    let wy = (ay - (target_side_along * ppp).round() as i32)
                        .clamp(wa.top, (wa.bottom - h).max(wa.top));
                    let along = ((ay - wy) as f32 / ppp).clamp(96.0, (logical_h - 88.0).max(96.0));
                    (wx, wy, [(wa.right - 2) as f32, ay as f32], along)
                }
                EdgeDock::Left => {
                    let min_ay = wa.top + (96.0 * ppp).round() as i32;
                    let max_ay = (wa.bottom - (88.0 * ppp).round() as i32).max(min_ay);
                    let raw_ay = anchor_px
                        .map(|p| p[1].round() as i32)
                        .unwrap_or(wa.top + ((wa.bottom - wa.top) as f32 * 0.64) as i32);
                    let ay = raw_ay.clamp(min_ay, max_ay);
                    let wx = wa.left;
                    let wy = (ay - (target_side_along * ppp).round() as i32)
                        .clamp(wa.top, (wa.bottom - h).max(wa.top));
                    let along = ((ay - wy) as f32 / ppp).clamp(96.0, (logical_h - 88.0).max(96.0));
                    (wx, wy, [(wa.left + 2) as f32, ay as f32], along)
                }
                EdgeDock::Bottom => {
                    let min_ax = wa.left + (96.0 * ppp).round() as i32;
                    let max_ax = (wa.right - (96.0 * ppp).round() as i32).max(min_ax);
                    let raw_ax = anchor_px
                        .map(|p| p[0].round() as i32)
                        .unwrap_or(wa.right - (220.0 * ppp).round() as i32);
                    let ax = raw_ax.clamp(min_ax, max_ax);
                    let wx = (ax - (target_bot_along * ppp).round() as i32)
                        .clamp(wa.left, (wa.right - w).max(wa.left));
                    let wy = wa.bottom - h;
                    let along = ((ax - wx) as f32 / ppp).clamp(96.0, (logical_w - 96.0).max(96.0));
                    (wx, wy, [ax as f32, (wa.bottom - 2) as f32], along)
                }
            };

            let mut cur = RECT::default();
            let need_set = if GetWindowRect(self.hwnd, &mut cur).is_ok() {
                cur.left != win_x
                    || cur.top != win_y
                    || (cur.right - cur.left) != w
                    || (cur.bottom - cur.top) != h
            } else {
                true
            };
            if need_set {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    win_x,
                    win_y,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            Some((resolved, along_pt))
        }
    }

    /// 当用户通过菜单/按钮一键触发「贴边探头」时，在当前所在显示器就近生成边缘锚点。
    pub fn anchor_for_quick_dock(&self, dock: EdgeDock, ppp: f32) -> Option<[f32; 2]> {
        unsafe {
            let mut wr = RECT::default();
            GetWindowRect(self.hwnd, &mut wr).ok()?;
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(mon, &mut mi).as_bool() {
                return None;
            }
            let wa = mi.rcWork;
            let cy = ((wr.top + wr.bottom) / 2).clamp(
                wa.top + (96.0 * ppp) as i32,
                (wa.bottom - (96.0 * ppp) as i32).max(wa.top + (96.0 * ppp) as i32),
            );
            let cx = ((wr.left + wr.right) / 2).clamp(
                wa.left + (110.0 * ppp) as i32,
                (wa.right - (110.0 * ppp) as i32).max(wa.left + (110.0 * ppp) as i32),
            );
            Some(match dock {
                EdgeDock::Right => [(wa.right - 2) as f32, cy as f32],
                EdgeDock::Left => [(wa.left + 2) as f32, cy as f32],
                EdgeDock::Bottom => [cx as f32, (wa.bottom - 2) as f32],
            })
        }
    }

    /// 每帧同步穿透命中位图、全屏避让区域与输入激活样式。
    pub fn sync_frame(
        &mut self,
        mut snapshot: HitSnapshot,
        editing: bool,
        topmost: bool,
        hide_in_fullscreen: bool,
        user_hidden: bool,
        dragging: bool,
    ) -> bool {
        let fs_recheck_interval = if self.fullscreen_hidden {
            Duration::from_millis(120)
        } else {
            Duration::from_millis(500)
        };
        if self.last_fs_check.elapsed() >= fs_recheck_interval {
            self.last_fs_check = Instant::now();
            self.fullscreen_hidden =
                hide_in_fullscreen && crate::shell::env_sense::fullscreen_covering_stage(self.hwnd);
        } else if !hide_in_fullscreen {
            self.fullscreen_hidden = false;
        }

        let effective_hidden = user_hidden || self.fullscreen_hidden;
        snapshot.hidden = effective_hidden;

        unsafe {
            let (cap_rect, cap_yield) =
                self.caption_buttons
                    .resolve(self.hwnd, &snapshot, dragging || editing);
            snapshot.caption_buttons_px = cap_rect;
            snapshot.caption_yield = cap_yield;
            CAPTION_YIELDING.store(cap_yield && !effective_hidden, Ordering::Relaxed);
            self.region.sync(self.hwnd, &snapshot);

            let keep_topmost = topmost && !effective_hidden;
            MAIN_STAGE_KEEP_TOPMOST.store(keep_topmost, Ordering::Relaxed);
            let force_z = self.applied_topmost != Some(topmost);
            self.applied_topmost = Some(topmost);
            apply_window_style(self.hwnd, editing && !effective_hidden, topmost, force_z);
            let tb_gen = taskbar_generation();
            let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST).0 as isize;
            if tb_gen != self.seen_taskbar_gen || mon != self.last_taskbar_monitor {
                self.seen_taskbar_gen = tb_gen;
                self.last_taskbar_monitor = mon;
                remove_from_taskbar(self.hwnd);
            }
            if keep_topmost {
                let _ = ensure_topmost_if_buried(self.hwnd, false);
            }
            if !effective_hidden {
                self.vd_pin
                    .sync(self.hwnd, pin_across_virtual_desktops_enabled());
            }
        }

        if effective_hidden || snapshot.glass_blur_pieces.is_empty() {
            if let Some(bd) = &mut self.backdrop {
                bd.hide();
            }
            self.backdrop_active = false;
        } else {
            if self.backdrop.is_none() && !self.backdrop_failed {
                match crate::shell::backdrop::GlassBackdrop::new() {
                    Ok(bd) => self.backdrop = Some(bd),
                    Err(_) => self.backdrop_failed = true,
                }
            }
            if let Some(bd) = &mut self.backdrop {
                self.backdrop_active = bd.show(self.hwnd, &snapshot.glass_blur_pieces).is_ok();
            }
        }

        *hit_state().lock().unwrap_or_else(|e| e.into_inner()) = snapshot;
        effective_hidden
    }

    pub fn has_live_glass_blur(&self) -> bool {
        self.backdrop_active || self.backdrop.is_some()
    }
}

impl Drop for NativeStage {
    fn drop(&mut self) {
        MAIN_STAGE_KEEP_TOPMOST.store(false, Ordering::Relaxed);
        crate::shell::env_sense::perch::set_move_hook_ready(false);
        crate::shell::env_sense::perch::watch_window_moves(false);
        crate::shell::env_sense::perch::watch_new_windows(false);
        crate::shell::env_sense::perch::watch_support(None);
        for hook in [self.location_hook, self.lifetime_hook, self.cloak_hook, self.minimize_hook] {
            if !hook.is_invalid() {
                unsafe { let _ = UnhookWinEvent(hook); }
            }
        }
        MAIN_STAGE_HWND.store(0, Ordering::Relaxed);
        unsafe {
            let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            if !self.hook.is_invalid() {
                let _ = UnhookWinEvent(self.hook);
            }
        }
    }
}

pub fn global_cursor_screen_px() -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        Some((pt.x, pt.y))
    }
}

pub fn is_primary_mouse_down() -> bool {
    unsafe {
        let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON.0 as i32
        } else {
            VK_LBUTTON.0 as i32
        };
        (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
    }
}

pub fn is_secondary_mouse_down() -> bool {
    unsafe {
        let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_LBUTTON.0 as i32
        } else {
            VK_RBUTTON.0 as i32
        };
        (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
    }
}

pub fn is_escape_pressed() -> bool {
    unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 }
}

#[cfg(test)]
mod topmost_guard_tests {
    use super::*;

    unsafe fn make_test_window(ex: WINDOW_EX_STYLE) -> HWND {
        CreateWindowExW(
            ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            windows::core::w!("STATIC"),
            windows::core::w!("PawkitTopmostTest"),
            WS_POPUP | WS_VISIBLE,
            -3200,
            -3200,
            64,
            32,
            None,
            None,
            None,
            None,
        )
        .expect("create Win32 test window")
    }

    #[test]
    fn ensure_topmost_recovers_demoted_or_hidden_window_without_fighting_peer_topmost() {
        unsafe {
            let paw = make_test_window(WS_EX_TOPMOST);
            let normal_app = make_test_window(WINDOW_EX_STYLE(0));
            let peer_topmost = make_test_window(WS_EX_TOPMOST);

            // 1. Demote paw below a normal app window -> must recover WS_EX_TOPMOST immediately.
            let _ = SetWindowPos(
                paw,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                normal_app,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            assert_eq!(
                GetWindowLongPtrW(paw, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize,
                0,
                "precondition: paw was demoted out of topmost band"
            );
            assert!(
                ensure_topmost_if_buried(paw, false),
                "demoted paw window must be restored to HWND_TOPMOST"
            );
            assert_ne!(
                GetWindowLongPtrW(paw, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize,
                0,
                "paw must hold WS_EX_TOPMOST after recovery"
            );

            // 2. Hidden by shell/Win+D -> must restore visibly with WS_EX_TOPMOST.
            let _ = ShowWindow(paw, SW_HIDE);
            assert!(!IsWindowVisible(paw).as_bool());
            assert!(
                ensure_topmost_if_buried(paw, false),
                "hidden topmost paw must be shown back via SW_SHOWNOACTIVATE"
            );
            assert!(IsWindowVisible(paw).as_bool());
            assert_ne!(
                GetWindowLongPtrW(paw, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize,
                0
            );

            // 3. Peer topmost window sits above paw -> must NOT trigger ping-pong re-raise.
            let _ = SetWindowPos(
                peer_topmost,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            assert!(
                !ensure_topmost_if_buried(paw, false),
                "must not ping-pong against a legitimate peer WS_EX_TOPMOST window"
            );

            // 4. guard_windowpos_topmost blocks demotion when keep_topmost=true and allows it when false.
            let mut wp_bottom = WINDOWPOS {
                hwnd: paw,
                hwndInsertAfter: HWND_BOTTOM,
                flags: SET_WINDOW_POS_FLAGS(0),
                ..Default::default()
            };
            guard_windowpos_topmost(LPARAM(&mut wp_bottom as *mut WINDOWPOS as isize), true);
            assert_eq!(wp_bottom.hwndInsertAfter, HWND_TOPMOST);

            let mut wp_after_normal = WINDOWPOS {
                hwnd: paw,
                hwndInsertAfter: normal_app,
                flags: SET_WINDOW_POS_FLAGS(0),
                ..Default::default()
            };
            guard_windowpos_topmost(LPARAM(&mut wp_after_normal as *mut WINDOWPOS as isize), true);
            assert_eq!(wp_after_normal.hwndInsertAfter, HWND_TOPMOST);

            let mut wp_allow_demote = WINDOWPOS {
                hwnd: paw,
                hwndInsertAfter: HWND_NOTOPMOST,
                flags: SET_WINDOW_POS_FLAGS(0),
                ..Default::default()
            };
            guard_windowpos_topmost(
                LPARAM(&mut wp_allow_demote as *mut WINDOWPOS as isize),
                false,
            );
            assert_eq!(wp_allow_demote.hwndInsertAfter, HWND_NOTOPMOST);

            let _ = DestroyWindow(peer_topmost);
            let _ = DestroyWindow(normal_app);
            let _ = DestroyWindow(paw);
        }
    }

    #[test]
    fn apply_window_style_strips_appwindow_and_sets_toolwindow_on_visible_window() {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!("PawkitTaskbarStyleTest"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                -3200,
                -3200,
                64,
                32,
                None,
                None,
                None,
                None,
            )
            .expect("create visible appwindow test hwnd");

            assert!(IsWindowVisible(hwnd).as_bool());
            assert_ne!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_APPWINDOW.0 as isize,
                0
            );
            assert_eq!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize,
                0
            );

            apply_window_style(hwnd, false, true, true);

            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            assert!(
                IsWindowVisible(hwnd).as_bool(),
                "window must remain visible after hide/style/re-show transition"
            );
            assert_ne!(
                ex & WS_EX_TOOLWINDOW.0 as isize,
                0,
                "overlay window must hold WS_EX_TOOLWINDOW"
            );
            assert_eq!(
                ex & WS_EX_APPWINDOW.0 as isize,
                0,
                "overlay window must clear WS_EX_APPWINDOW"
            );
            assert_ne!(
                ex & WS_EX_NOACTIVATE.0 as isize,
                0,
                "non-editing overlay window must hold WS_EX_NOACTIVATE"
            );
            assert_ne!(
                ex & WS_EX_TOPMOST.0 as isize,
                0,
                "topmost overlay window must retain WS_EX_TOPMOST"
            );

            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn focus_process_window_by_title_restores_minimized_window() {
        unsafe {
            let title = format!("PawkitRestoreTest-{}", std::process::id());
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("STATIC"),
                windows::core::PCWSTR(wide.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                -3200,
                -3200,
                120,
                80,
                None,
                None,
                None,
                None,
            )
            .expect("create restorable test window");

            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            assert!(IsIconic(hwnd).as_bool());
            assert!(focus_process_window_by_title(&title));
            assert!(
                !IsIconic(hwnd).as_bool(),
                "focus_process_window_by_title must restore minimized settings window"
            );

            let _ = DestroyWindow(hwnd);
        }
    }
}
