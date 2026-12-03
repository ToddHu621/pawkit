use super::super::monitors::MonitorWorkArea;
use super::placement::compute_taskbar_free_bands_for;
#[cfg(windows)]
use super::placement::taskbar_belongs_to_monitor;
use super::{ProbedTaskbarChildren, TaskbarEdge, TaskbarGeometry};

#[cfg(windows)]
unsafe fn probe_taskbar_window(
    tray_hwnd: windows::Win32::Foundation::HWND,
    is_primary: bool,
    global_abs_autohide: bool,
    win11_prefs: (bool, bool),
    monitors: &[MonitorWorkArea],
) -> Option<TaskbarGeometry> {
    use windows::core::w;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Shell::{
        SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETTASKBARPOS, APPBARDATA,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, FindWindowExW, GetClassNameW, GetWindowRect, IsWindowVisible,
    };

    if tray_hwnd.0.is_null() || !IsWindowVisible(tray_hwnd).as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    GetWindowRect(tray_hwnd, &mut rect).ok()?;
    let taskbar_rect = (rect.left, rect.top, rect.right, rect.bottom);
    if taskbar_rect.2 <= taskbar_rect.0 || taskbar_rect.3 <= taskbar_rect.1 {
        return None;
    }

    // 查询显示器边界与 DPI
    let hmon = MonitorFromWindow(tray_hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mon_full_rect, mon_work_rect) = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        (
            Some((
                mi.rcMonitor.left,
                mi.rcMonitor.top,
                mi.rcMonitor.right,
                mi.rcMonitor.bottom,
            )),
            Some((
                mi.rcWork.left,
                mi.rcWork.top,
                mi.rcWork.right,
                mi.rcWork.bottom,
            )),
        )
    } else {
        (None, None)
    };

    let matched_mon = match_monitor_for_taskbar(taskbar_rect, mon_work_rect, monitors);
    let scale_factor_x100 = if let Some(m) = matched_mon {
        (m.scale_factor_x100 as i32).clamp(75, 400)
    } else {
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        (((dpi_x.max(72) * 100 + 48) / 96).clamp(100, 400)) as i32
    };

    let ref_bounds = mon_full_rect
        .or(mon_work_rect)
        .or_else(|| matched_mon.map(|m| m.work_area))
        .unwrap_or((0, 0, 1920, 1080));
    let edge = if is_primary {
        let mut pos_abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: tray_hwnd,
            ..Default::default()
        };
        if SHAppBarMessage(ABM_GETTASKBARPOS, &mut pos_abd) != 0 {
            match pos_abd.uEdge {
                ABE_TOP => TaskbarEdge::Top,
                ABE_LEFT => TaskbarEdge::Left,
                ABE_RIGHT => TaskbarEdge::Right,
                ABE_BOTTOM => TaskbarEdge::Bottom,
                _ => classify_taskbar_edge(taskbar_rect, ref_bounds),
            }
        } else {
            classify_taskbar_edge(taskbar_rect, ref_bounds)
        }
    } else {
        classify_taskbar_edge(taskbar_rect, ref_bounds)
    };

    let auto_hide = detect_auto_hide(global_abs_autohide, taskbar_rect, edge, mon_full_rect);

    // 枚举任务栏子窗口定位系统托盘、时钟与应用图标区域
    struct ChildEnumCtx {
        parent_rect: (i32, i32, i32, i32),
        out: ProbedTaskbarChildren,
    }

    unsafe extern "system" fn enum_child_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut ChildEnumCtx);
        let mut cls_buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut cls_buf);
        if len <= 0 {
            return BOOL(1);
        }
        let cls = String::from_utf16_lossy(&cls_buf[..len as usize]);

        if cls == "Windows.UI.Composition.DesktopWindowContentBridge" {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok()
                && r.right > r.left
                && r.bottom > r.top
                && IsWindowVisible(hwnd).as_bool()
            {
                ctx.out.has_xaml_bridge = true;
            }
            return BOOL(1);
        }

        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() || r.right <= r.left || r.bottom <= r.top {
            return BOOL(1);
        }
        let tuple = (r.left, r.top, r.right, r.bottom);
        if !rects_overlap(tuple, ctx.parent_rect) {
            return BOOL(1);
        }

        match cls.as_str() {
            "TrayNotifyWnd" => {
                ctx.out.tray_notify.get_or_insert(tuple);
            }
            "ReBarWindow32" => {
                ctx.out.rebar.get_or_insert(tuple);
            }
            "MSTaskSwWClass" => {
                ctx.out.ms_task_sw.get_or_insert(tuple);
            }
            "MSTaskListWClass" => {
                ctx.out.ms_task_list.get_or_insert(tuple);
            }
            "Start" => {
                ctx.out.start_btn.get_or_insert(tuple);
            }
            "ClockButton" | "TrayClockWClass" => {
                ctx.out.clock_btn.get_or_insert(tuple);
            }
            "WorkerW" => {
                ctx.out.worker_w.get_or_insert(tuple);
            }
            _ => {}
        }
        BOOL(1)
    }

    let mut enum_ctx = ChildEnumCtx {
        parent_rect: taskbar_rect,
        out: ProbedTaskbarChildren::default(),
    };
    let _ = EnumChildWindows(
        tray_hwnd,
        Some(enum_child_proc),
        LPARAM(&mut enum_ctx as *mut ChildEnumCtx as isize),
    );

    // 若直接子窗口未被枚举捕获，用 FindWindowExW 做一次兜底查询
    if is_primary && enum_ctx.out.tray_notify.is_none() {
        if let Ok(tn) = FindWindowExW(tray_hwnd, None, w!("TrayNotifyWnd"), None) {
            let mut r = RECT::default();
            if IsWindowVisible(tn).as_bool()
                && GetWindowRect(tn, &mut r).is_ok()
                && r.right > r.left
                && r.bottom > r.top
            {
                enum_ctx.out.tray_notify = Some((r.left, r.top, r.right, r.bottom));
            }
        }
    }
    if !is_primary && enum_ctx.out.clock_btn.is_none() {
        if let Ok(cb) = FindWindowExW(tray_hwnd, None, w!("ClockButton"), None) {
            let mut r = RECT::default();
            if IsWindowVisible(cb).as_bool()
                && GetWindowRect(cb, &mut r).is_ok()
                && r.right > r.left
                && r.bottom > r.top
            {
                enum_ctx.out.clock_btn = Some((r.left, r.top, r.right, r.bottom));
            }
        }
    }

    let (win11_centered, win11_widgets_enabled) = win11_prefs;
    let (free_band_x, alt_free_band_x) = compute_taskbar_free_bands_for(
        taskbar_rect,
        edge,
        scale_factor_x100,
        enum_ctx.out,
        win11_centered,
        win11_widgets_enabled,
        !is_primary,
    );

    Some(TaskbarGeometry {
        taskbar_rect,
        edge,
        free_band_x,
        alt_free_band_x,
        scale_factor_x100,
        auto_hide,
    })
}

/// 探测所有显示器上的任务栏（主任务栏 `Shell_TrayWnd` + 全部副屏任务栏 `Shell_SecondaryTrayWnd`）。
#[cfg(windows)]
pub fn probe_all_taskbars(monitors: &[MonitorWorkArea]) -> Vec<TaskbarGeometry> {
    use windows::core::w;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};

    unsafe {
        let primary_hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok();
        let mut state_abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: primary_hwnd.unwrap_or_default(),
            ..Default::default()
        };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut state_abd);
        let global_abs_autohide = (state & (ABS_AUTOHIDE as usize)) != 0;
        let win11_prefs = read_win11_taskbar_prefs();

        let mut out: Vec<TaskbarGeometry> = Vec::with_capacity(monitors.len().max(1));
        let mut push_unique = |tb: TaskbarGeometry| {
            let dup = out.iter().any(|existing| {
                existing.taskbar_rect == tb.taskbar_rect
                    || monitors.iter().any(|m| {
                        taskbar_belongs_to_monitor(existing, m.work_area)
                            && taskbar_belongs_to_monitor(&tb, m.work_area)
                    })
            });
            if !dup {
                out.push(tb);
            }
        };

        if let Some(hwnd) = primary_hwnd {
            if let Some(tb) =
                probe_taskbar_window(hwnd, true, global_abs_autohide, win11_prefs, monitors)
            {
                push_unique(tb);
            }
        }

        let mut prev = HWND::default();
        for _ in 0..16 {
            let Ok(sec_hwnd) =
                FindWindowExW(HWND::default(), prev, w!("Shell_SecondaryTrayWnd"), None)
            else {
                break;
            };
            if sec_hwnd.0.is_null() {
                break;
            }
            if let Some(tb) =
                probe_taskbar_window(sec_hwnd, false, global_abs_autohide, win11_prefs, monitors)
            {
                push_unique(tb);
            }
            prev = sec_hwnd;
        }

        out
    }
}

/// 探测主任务栏 (`Shell_TrayWnd`) 几何与空白区域。
///
/// - Windows 平台：查询 `Shell_TrayWnd` 坐标、`SHAppBarMessage` 状态/停靠边、
///   子窗口布局（Win10 经典任务栏与 Win11 XAML 任务栏）及注册表居中/小组件配置。
/// - 非 Windows 平台：基于主屏合成一个 48pt 底部任务栏用于跨平台测试与预览。
#[cfg(windows)]
pub fn probe_primary_taskbar(monitors: &[MonitorWorkArea]) -> Option<TaskbarGeometry> {
    use windows::core::w;
    use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    unsafe {
        let tray_hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut state_abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: tray_hwnd,
            ..Default::default()
        };
        let state = SHAppBarMessage(ABM_GETSTATE, &mut state_abd);
        let global_abs_autohide = (state & (ABS_AUTOHIDE as usize)) != 0;
        let win11_prefs = read_win11_taskbar_prefs();
        probe_taskbar_window(tray_hwnd, true, global_abs_autohide, win11_prefs, monitors)
    }
}

/// 读取 Win11 任务栏居中对齐 (`TaskbarAl`) 与小组件开关 (`TaskbarDa`)。
#[cfg(windows)]
fn read_win11_taskbar_prefs() -> (bool, bool) {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let read_dword = |name: windows::core::PCWSTR, default_val: u32| -> u32 {
        let mut val = default_val;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
                name,
                RRF_RT_REG_DWORD,
                None,
                Some((&mut val as *mut u32).cast()),
                Some(&mut sz),
            )
        };
        if status.is_ok() {
            val
        } else {
            default_val
        }
    };

    let centered = read_dword(w!("TaskbarAl"), 1) != 0;
    let widgets_enabled = read_dword(w!("TaskbarDa"), 1) != 0;
    (centered, widgets_enabled)
}

#[cfg(any(windows, test))]
pub(super) fn classify_taskbar_edge(
    taskbar_rect: (i32, i32, i32, i32),
    monitor_bounds: (i32, i32, i32, i32),
) -> TaskbarEdge {
    let (tb_l, tb_t, tb_r, tb_b) = taskbar_rect;
    let (m_l, m_t, m_r, m_b) = monitor_bounds;
    let tb_w = (tb_r - tb_l).max(0);
    let tb_h = (tb_b - tb_t).max(0);
    if tb_w >= tb_h {
        let tb_cy = tb_t + tb_h / 2;
        let mon_cy = m_t + (m_b - m_t) / 2;
        if tb_cy >= mon_cy {
            TaskbarEdge::Bottom
        } else {
            TaskbarEdge::Top
        }
    } else {
        let tb_cx = tb_l + tb_w / 2;
        let mon_cx = m_l + (m_r - m_l) / 2;
        if tb_cx >= mon_cx {
            TaskbarEdge::Right
        } else {
            TaskbarEdge::Left
        }
    }
}

#[cfg(any(windows, test))]
pub(super) fn detect_auto_hide(
    abs_autohide: bool,
    taskbar_rect: (i32, i32, i32, i32),
    edge: TaskbarEdge,
    monitor_full_rect: Option<(i32, i32, i32, i32)>,
) -> bool {
    if abs_autohide {
        return true;
    }
    let (tb_l, tb_t, tb_r, tb_b) = taskbar_rect;
    let thickness = match edge {
        TaskbarEdge::Bottom | TaskbarEdge::Top => tb_b - tb_t,
        TaskbarEdge::Left | TaskbarEdge::Right => tb_r - tb_l,
    };
    if thickness <= 8 {
        return true;
    }
    if let Some((m_l, m_t, m_r, m_b)) = monitor_full_rect {
        let vis_w = (tb_r.min(m_r) - tb_l.max(m_l)).max(0);
        let vis_h = (tb_b.min(m_b) - tb_t.max(m_t)).max(0);
        let vis_thickness = match edge {
            TaskbarEdge::Bottom | TaskbarEdge::Top => vis_h,
            TaskbarEdge::Left | TaskbarEdge::Right => vis_w,
        };
        if vis_thickness <= 8 {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn match_monitor_for_taskbar(
    taskbar_rect: (i32, i32, i32, i32),
    win_work_area: Option<(i32, i32, i32, i32)>,
    monitors: &[MonitorWorkArea],
) -> Option<MonitorWorkArea> {
    if monitors.is_empty() {
        return None;
    }
    if let Some(wa) = win_work_area {
        if let Some(exact) = monitors.iter().find(|m| m.work_area == wa) {
            return Some(*exact);
        }
    }
    let (tb_l, tb_t, tb_r, tb_b) = taskbar_rect;
    let best = monitors
        .iter()
        .filter_map(|m| {
            let (wl, wt, wr, wb) = m.work_area;
            let ov_x = (tb_r.min(wr) - tb_l.max(wl)).max(0) as i64;
            let ov_y = (tb_b.min(wb) - tb_t.max(wt)).max(0) as i64;
            let dist_x = (wl - tb_r).max(tb_l - wr).max(0) as i64;
            let dist_y = (wt - tb_b).max(tb_t - wb).max(0) as i64;
            if (ov_x > 0 && dist_y <= 64) || (ov_y > 0 && dist_x <= 64) {
                Some((ov_x.max(ov_y) - (dist_x + dist_y), *m))
            } else {
                None
            }
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, m)| m);

    best.or_else(|| monitors.iter().find(|m| m.primary).copied())
        .or_else(|| monitors.first().copied())
}

#[cfg(windows)]
#[inline]
fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

#[cfg(not(windows))]
fn synth_taskbar_for_monitor(mon: MonitorWorkArea) -> TaskbarGeometry {
    let scale_factor_x100 = (mon.scale_factor_x100 as i32).clamp(75, 400);
    let ppp = (scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0);
    let tb_h = (48.0 * ppp).round().max(32.0) as i32;
    let (wa_l, _, wa_r, wa_b) = mon.work_area;
    let taskbar_rect = (wa_l, wa_b, wa_r, wa_b + tb_h);
    let synth_children = if mon.primary {
        let tray_w = (220.0 * ppp).round() as i32;
        ProbedTaskbarChildren {
            tray_notify: Some((wa_r - tray_w, wa_b, wa_r, wa_b + tb_h)),
            has_xaml_bridge: true,
            ..Default::default()
        }
    } else {
        ProbedTaskbarChildren {
            has_xaml_bridge: true,
            ..Default::default()
        }
    };
    let (free_band_x, alt_free_band_x) = compute_taskbar_free_bands_for(
        taskbar_rect,
        TaskbarEdge::Bottom,
        scale_factor_x100,
        synth_children,
        true,
        true,
        !mon.primary,
    );
    TaskbarGeometry {
        taskbar_rect,
        edge: TaskbarEdge::Bottom,
        free_band_x,
        alt_free_band_x,
        scale_factor_x100,
        auto_hide: false,
    }
}

#[cfg(not(windows))]
pub fn probe_all_taskbars(monitors: &[MonitorWorkArea]) -> Vec<TaskbarGeometry> {
    if monitors.is_empty() {
        return vec![synth_taskbar_for_monitor(MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        })];
    }
    monitors
        .iter()
        .copied()
        .map(synth_taskbar_for_monitor)
        .collect()
}

#[cfg(not(windows))]
pub fn probe_primary_taskbar(monitors: &[MonitorWorkArea]) -> Option<TaskbarGeometry> {
    let primary = monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| monitors.first())
        .copied()
        .unwrap_or(MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        });
    Some(synth_taskbar_for_monitor(primary))
}
