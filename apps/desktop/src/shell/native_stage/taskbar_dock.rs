//! Windows 10 & Windows 11 任务栏空白区域探测与智能停靠定位引擎。
//!
//! 负责探测 `Shell_TrayWnd` 及子控件几何（`TrayNotifyWnd`、`ReBarWindow32`、
//! `MSTaskSwWClass`、`MSTaskListWClass`、`Start` 与 Win11 XAML 桥接层），
//! 计算不会遮挡任务栏应用图标与系统托盘的安全空白区，并输出与
//! [`TopFixedPlacement`] 完全兼容的收起/向上展开定位结果。

use super::geometry::clamp_sym;
use super::monitors::MonitorWorkArea;
use super::paw_layout::TopFixedPlacement;

/// Windows 任务栏所在的显示器边缘。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

/// 探测到的主任务栏几何、可用空白水平区段及 DPI/自动隐藏状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskbarGeometry {
    /// Physical pixel rect `(left, top, right, bottom)` of `Shell_TrayWnd`.
    pub taskbar_rect: (i32, i32, i32, i32),
    /// Which monitor edge the taskbar sits on.
    pub edge: TaskbarEdge,
    /// Primary free horizontal band `(left_px, right_px)` suitable for docking a bottom/top taskbar capsule (e.g. between taskbar app icons and `TrayNotifyWnd`, or left blank area on Win11 centered taskbar).
    pub free_band_x: (i32, i32),
    /// Secondary fallback free band (e.g. left side of centered Win11 taskbar when right side is preferred, or vice versa).
    pub alt_free_band_x: Option<(i32, i32)>,
    /// Monitor DPI scale factor × 100 (e.g. 100, 125, 150, 200).
    pub scale_factor_x100: i32,
    /// True if the Windows taskbar has auto-hide enabled (`ABS_AUTOHIDE`) or height is collapsed.
    pub auto_hide: bool,
}

/// 任务栏内嵌胶囊所需的最小逻辑宽度与高度（pt）。
pub const MIN_TASKBAR_EMBED_W_PT: f32 = 96.0;
pub const MIN_TASKBAR_EMBED_H_PT: f32 = 24.0;

/// 命中任务栏可用空白区段后的停靠槽位解算结果（物理像素坐标 + 区段内相对锚点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaskbarDockSlot {
    pub edge: TaskbarEdge,
    pub is_alt_band: bool,
    pub band_x_px: (i32, i32),
    pub slot_rect_px: (i32, i32, i32, i32),
    pub dock_x_frac: f32,
}

/// 任务栏子窗口探测快照（供纯几何算法与单元测试复用）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ProbedTaskbarChildren {
    tray_notify: Option<(i32, i32, i32, i32)>,
    rebar: Option<(i32, i32, i32, i32)>,
    ms_task_sw: Option<(i32, i32, i32, i32)>,
    ms_task_list: Option<(i32, i32, i32, i32)>,
    start_btn: Option<(i32, i32, i32, i32)>,
    clock_btn: Option<(i32, i32, i32, i32)>,
    worker_w: Option<(i32, i32, i32, i32)>,
    has_xaml_bridge: bool,
}

/// 任务栏停靠模式下胶囊锚定在独立画布底边（区别于顶部停靠的顶边锚定）。
#[inline]
pub fn taskbar_capsule_anchor_bottom(mode_is_taskbar: bool) -> bool {
    mode_is_taskbar
}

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

/// 从已探测的多屏任务栏列表中匹配归属于指定显示器工作区的任务栏几何。
pub fn taskbar_for_monitor(
    taskbars: &[TaskbarGeometry],
    work_area: (i32, i32, i32, i32),
) -> Option<TaskbarGeometry> {
    taskbars
        .iter()
        .copied()
        .find(|tb| taskbar_belongs_to_monitor(tb, work_area))
}

#[inline]
fn clamped_taskbar_bands(tb: &TaskbarGeometry, ppp: f32) -> ((i32, i32), Option<(i32, i32)>) {
    let (tb_l, _, tb_r, _) = tb.taskbar_rect;
    let margin = (4.0 * ppp).round().max(4.0) as i32;
    let (lo, hi) = if tb_r - tb_l > margin * 2 {
        (tb_l + margin, tb_r - margin)
    } else {
        (tb_l, tb_r)
    };
    let primary_band = clamp_band(tb.free_band_x, lo, hi);
    let alt_band = tb.alt_free_band_x.map(|b| clamp_band(b, lo, hi));
    (primary_band, alt_band)
}

#[inline]
fn choose_embed_band(
    primary_band: (i32, i32),
    alt_band: Option<(i32, i32)>,
    min_embed_w_px: i32,
    prefer_alt_band: bool,
) -> Option<(i32, i32)> {
    if prefer_alt_band {
        if let Some(alt) = alt_band.filter(|&b| band_width(b) >= min_embed_w_px) {
            return Some(alt);
        }
        (band_width(primary_band) >= min_embed_w_px).then_some(primary_band)
    } else if band_width(primary_band) >= min_embed_w_px {
        Some(primary_band)
    } else {
        alt_band.filter(|&b| band_width(b) >= min_embed_w_px)
    }
}

/// 判断指定显示器上的水平任务栏是否存在至少一处可嵌入胶囊的安全空白区段（`>= 96pt` 且非自动隐藏）。
pub fn taskbar_has_available_space(
    tb: &TaskbarGeometry,
    work_area: (i32, i32, i32, i32),
) -> bool {
    if tb.auto_hide
        || tb.taskbar_rect.2 <= tb.taskbar_rect.0
        || tb.taskbar_rect.3 <= tb.taskbar_rect.1
        || matches!(tb.edge, TaskbarEdge::Left | TaskbarEdge::Right)
        || !taskbar_belongs_to_monitor(tb, work_area)
    {
        return false;
    }
    let ppp = if tb.scale_factor_x100 > 0 {
        (tb.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0)
    } else {
        1.0
    };
    let tb_h_px = (tb.taskbar_rect.3 - tb.taskbar_rect.1).max(0);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    if tb_h_px < min_embed_h_px {
        return false;
    }
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;
    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    band_width(primary_band) >= min_embed_w_px
        || alt_band.is_some_and(|b| band_width(b) >= min_embed_w_px)
}

/// 根据弹射/拖拽命中点的水平物理坐标，解析任务栏上可嵌入胶囊的目标空位与区段内锚点比例。
///
/// 若任务栏启用自动隐藏、位于其他显示器、为左/右竖向任务栏、高度不足、没有 `>= 96pt`
/// 的空白区段，或命中点距离全部可用空白区段超出 `edge_tolerance_pt`，均返回 `None`。
pub fn resolve_taskbar_slot_for_impact(
    tb: &TaskbarGeometry,
    work_area: (i32, i32, i32, i32),
    impact_x_px: i32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    edge_tolerance_pt: f32,
) -> Option<TaskbarDockSlot> {
    if tb.auto_hide
        || tb.taskbar_rect.2 <= tb.taskbar_rect.0
        || tb.taskbar_rect.3 <= tb.taskbar_rect.1
        || matches!(tb.edge, TaskbarEdge::Left | TaskbarEdge::Right)
        || !taskbar_belongs_to_monitor(tb, work_area)
    {
        return None;
    }
    let ppp = if tb.scale_factor_x100 > 0 {
        (tb.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0)
    } else {
        1.0
    };
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(0);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    if tb_h_px < min_embed_h_px {
        return None;
    }
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;
    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let tol_px = if edge_tolerance_pt.is_finite() {
        (edge_tolerance_pt.max(0.0) * ppp).round() as i32
    } else {
        0
    };

    let mut candidates = [None, None];
    let mut cand_count = 0usize;
    if band_width(primary_band) >= min_embed_w_px {
        candidates[cand_count] = Some((primary_band, false));
        cand_count += 1;
    }
    if let Some(alt) = alt_band.filter(|&b| band_width(b) >= min_embed_w_px) {
        candidates[cand_count] = Some((alt, true));
        cand_count += 1;
    }
    if cand_count == 0 {
        return None;
    }

    let mut best: Option<((i32, i32), bool, i32, i32)> = None;
    for &(band, is_alt) in candidates[..cand_count].iter().flatten() {
        let dist = if impact_x_px < band.0 {
            band.0 - impact_x_px
        } else if impact_x_px > band.1 {
            impact_x_px - band.1
        } else {
            0
        };
        if dist > tol_px {
            continue;
        }
        let center_dist = (impact_x_px - (band.0 + band.1) / 2).abs();
        let better = match best {
            None => true,
            Some((_, best_alt, best_dist, best_center_dist)) => {
                (dist, center_dist, is_alt) < (best_dist, best_center_dist, best_alt)
            }
        };
        if better {
            best = Some((band, is_alt, dist, center_dist));
        }
    }

    let ((b_l, b_r), is_alt_band, _, _) = best?;
    let wa_w_pt = ((work_area.2 - work_area.0).max(1) as f32) / ppp;
    let wa_h_pt = ((work_area.3 - work_area.1).max(1) as f32) / ppp;
    let cap_w_pt = if capsule_w_pt.is_finite() {
        capsule_w_pt.clamp(48.0, (wa_w_pt - 8.0).max(48.0))
    } else {
        220.0_f32.min((wa_w_pt - 8.0).max(48.0))
    };
    let cap_h_pt = if capsule_h_pt.is_finite() {
        capsule_h_pt.clamp(
            MIN_TASKBAR_EMBED_H_PT,
            (wa_h_pt - 8.0).max(MIN_TASKBAR_EMBED_H_PT),
        )
    } else {
        36.0
    };
    let cap_w_px = (cap_w_pt * ppp).round().max(1.0) as i32;
    let cap_h_px = (cap_h_pt * ppp).round().max(1.0) as i32;
    let edge_pad_px = (4.0 * ppp).round().max(4.0) as i32;

    let band_w_px = (b_r - b_l).max(1);
    let eff_w_px = cap_w_px.min(band_w_px).max(1);
    let slack = (band_w_px - eff_w_px).max(0);
    let raw_left = (impact_x_px - eff_w_px / 2).clamp(b_l, b_r - eff_w_px);
    let dock_x_frac = if slack > 0 {
        ((raw_left - b_l) as f32 / slack as f32).clamp(0.03, 0.97)
    } else {
        0.5
    };
    let left = if slack > 0 {
        (b_l + (slack as f32 * dock_x_frac).round() as i32).clamp(b_l, b_r - eff_w_px)
    } else {
        b_l
    };
    let top = match tb.edge {
        TaskbarEdge::Bottom => {
            if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                (tb_b - cap_h_px).max(work_area.1 + edge_pad_px)
            }
        }
        TaskbarEdge::Top => {
            if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                tb_t
            }
        }
        TaskbarEdge::Left | TaskbarEdge::Right => tb_t,
    };

    Some(TaskbarDockSlot {
        edge: tb.edge,
        is_alt_band,
        band_x_px: (b_l, b_r),
        slot_rect_px: (left, top, left + eff_w_px, top + cap_h_px),
        dock_x_frac,
    })
}

/// 任务栏模式固定透明画布定位：收起、展开、切页全程共享同一固定尺寸 HWND，
/// 彻底避免展开/切页/收起时的 `SetWindowPos` 抖动，同时返回严格夹紧在 `free_band_x` 内的胶囊有效上限宽度。
pub fn resolve_taskbar_paw_canvas(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    preferred_monitor: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    prefer_alt_band: bool,
) -> (TopFixedPlacement, f32) {
    let placement = resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        preferred_monitor,
        dock_x_frac,
        capsule_w_pt,
        36.0,
        true,
        564.0,
        354.0,
        None,
        prefer_alt_band,
    );
    let eff_cap_w_pt = resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        preferred_monitor,
        dock_x_frac,
        capsule_w_pt,
        36.0,
        false,
        564.0,
        354.0,
        None,
        prefer_alt_band,
    )
    .win_w_pt;
    (placement, eff_cap_w_pt)
}

/// 纯几何任务栏停靠定位解算器（返回与 [`TopFixedPlacement`] 完全一致的结构）。
///
/// - 底部非自动隐藏任务栏：
///   - 收起时：胶囊垂直居中嵌入任务栏，水平位于 `free_band_x` 内（紧贴系统托盘左侧或按
///     `dock_x_frac` 滑动），严禁与 `TrayNotifyWnd` 重叠；若 `free_band_x` 过窄则尝试
///     `alt_free_band_x`；若两侧均拥挤则自动上浮至任务栏顶边上方 `4pt`，避免遮挡任务栏图标。
///   - 展开时：以胶囊为底锚点 **向上** 展开面板至任务栏上方，自动夹紧到显示器左/右/顶边
///     （`wa_top + 4px`），并保持胶囊屏幕中心坐标连续无跳变。
/// - 顶部任务栏：嵌入顶栏并向下展开。
/// - 自动隐藏 / 缺失任务栏 / 左或右侧竖向任务栏：平滑回退至目标显示器工作区底边
///   （`wa_bottom - win_h_px - 4px`）并向上展开。
#[allow(clippy::too_many_arguments)]
pub fn resolve_taskbar_docked_placement(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    monitor_idx: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
) -> TopFixedPlacement {
    resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        monitor_idx,
        dock_x_frac,
        capsule_w_pt,
        capsule_h_pt,
        expanded,
        panel_w_pt,
        panel_h_pt,
        ppp_override,
        false,
    )
}

/// 与 [`resolve_taskbar_docked_placement`] 相同，额外允许在 `prefer_alt_band == true` 且备用空白区段可嵌入时优先使用 `alt_free_band_x`。
#[allow(clippy::too_many_arguments)]
pub fn resolve_taskbar_docked_placement_in_band(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    monitor_idx: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
    prefer_alt_band: bool,
) -> TopFixedPlacement {
    let fallback_mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    };
    let primary_idx = monitors.iter().position(|m| m.primary).unwrap_or(0);
    let resolved_idx = match monitor_idx {
        Some(idx) if idx < monitors.len() => idx,
        _ => primary_idx.min(monitors.len().saturating_sub(1)),
    };
    let mon = monitors.get(resolved_idx).copied().unwrap_or(fallback_mon);
    let (wa_left, wa_top, wa_right, wa_bottom) = mon.work_area;

    // 仅当任务栏位于当前目标显示器且未启用自动隐藏时才直接嵌入任务栏
    let active_tb = taskbar.filter(|tb| {
        !tb.auto_hide
            && tb.taskbar_rect.2 > tb.taskbar_rect.0
            && tb.taskbar_rect.3 > tb.taskbar_rect.1
            && taskbar_belongs_to_monitor(tb, mon.work_area)
    });

    let base_scale_x100 = active_tb
        .filter(|tb| tb.scale_factor_x100 > 0)
        .map(|tb| tb.scale_factor_x100 as f32)
        .unwrap_or(mon.scale_factor_x100 as f32);
    let ppp = ppp_override
        .unwrap_or_else(|| (base_scale_x100 / 100.0).clamp(0.75, 4.0))
        .clamp(0.25, 4.0);

    let wa_w_pt = ((wa_right - wa_left).max(1) as f32) / ppp;
    let wa_h_pt = ((wa_bottom - wa_top).max(1) as f32) / ppp;

    let cap_w_pt = if capsule_w_pt.is_finite() {
        capsule_w_pt.clamp(48.0, (wa_w_pt - 8.0).max(48.0))
    } else {
        220.0_f32.min((wa_w_pt - 8.0).max(48.0))
    };
    let cap_h_pt = if capsule_h_pt.is_finite() {
        capsule_h_pt.clamp(
            MIN_TASKBAR_EMBED_H_PT,
            (wa_h_pt - 8.0).max(MIN_TASKBAR_EMBED_H_PT),
        )
    } else {
        33.0
    };
    let eff_panel_w_pt = if panel_w_pt.is_finite() {
        panel_w_pt.max(220.0)
    } else {
        340.0
    };
    let eff_panel_h_pt = if panel_h_pt.is_finite() {
        panel_h_pt.max(120.0)
    } else {
        240.0
    };
    let frac = if dock_x_frac.is_finite() {
        dock_x_frac.clamp(0.0, 1.0)
    } else {
        1.0
    };

    let edge_pad_px = (4.0 * ppp).round().max(4.0) as i32;
    let cap_w_px = (cap_w_pt * ppp).round().max(1.0) as i32;
    let cap_h_px = (cap_h_pt * ppp).round().max(1.0) as i32;

    match active_tb.map(|tb| (tb, tb.edge)) {
        Some((tb, TaskbarEdge::Bottom)) => resolve_bottom_taskbar_placement(
            tb,
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
            prefer_alt_band,
        ),
        Some((tb, TaskbarEdge::Top)) => resolve_top_taskbar_placement(
            tb,
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
            prefer_alt_band,
        ),
        _ => resolve_work_area_bottom_fallback(
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_bottom_taskbar_placement(
    tb: &TaskbarGeometry,
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
    prefer_alt_band: bool,
) -> TopFixedPlacement {
    let (wa_left, wa_top, wa_right, _wa_bottom) = work_area;
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(1);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;

    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let chosen_band = if tb_h_px >= min_embed_h_px {
        choose_embed_band(primary_band, alt_band, min_embed_w_px, prefer_alt_band)
    } else {
        None
    };

    let (eff_cap_w_pt, eff_cap_w_px, cap_left_px, cap_top_px, lifted) =
        if let Some((b_l, b_r)) = chosen_band {
            let band_w_px = (b_r - b_l).max(1);
            let eff_w_px = cap_w_px.min(band_w_px).max(1);
            let eff_w_pt = if eff_w_px < cap_w_px {
                (eff_w_px as f32 / ppp).max(48.0)
            } else {
                cap_w_pt
            };
            let slack = (band_w_px - eff_w_px).max(0);
            let left = (b_l + (slack as f32 * frac).round() as i32).clamp(b_l, b_r - eff_w_px);
            let top = if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                (tb_b - cap_h_px).max(wa_top + edge_pad_px)
            };
            (eff_w_pt, eff_w_px, left, top, false)
        } else {
            // 两侧空白区均不足 96pt 或任务栏过矮：自动上浮 4pt 到任务栏上方，避免压住图标
            let anchor_x = if band_width(primary_band) > 0 {
                (primary_band.0 + primary_band.1) / 2 - cap_w_px / 2
            } else {
                let span = (wa_right - wa_left - edge_pad_px * 2 - cap_w_px).max(0);
                wa_left + edge_pad_px + (span as f32 * frac).round() as i32
            };
            let left = clamp_sym(
                anchor_x,
                wa_left + edge_pad_px,
                (wa_right - edge_pad_px - cap_w_px).max(wa_left + edge_pad_px),
            );
            let top = (tb_t - cap_h_px - edge_pad_px).max(wa_top + edge_pad_px);
            (cap_w_pt, cap_w_px, left, top, true)
        };

    let cap_center_screen_x = cap_left_px + eff_cap_w_px / 2;
    let cap_center_screen_y_f = cap_top_px as f32 + cap_h_px as f32 * 0.5;
    let cap_bottom_px = cap_top_px + cap_h_px;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px: cap_top_px,
            win_w_pt: eff_cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (eff_cap_w_pt * 0.5)
                .clamp(22.0, (eff_cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: true,
            clamped_top_x,
        };
    }

    // 向上展开：保证整个 PawPanel 位于任务栏顶边之上，并夹紧到显示器左/右/顶边界
    let win_w_pt = eff_cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(eff_cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );

    let gap_pt = if lifted {
        10.0_f32
    } else {
        let inset_below_tb_top_pt = (cap_top_px - tb_t).max(0) as f32 / ppp;
        (inset_below_tb_top_pt + 6.0).max(10.0)
    };
    let min_top_px = wa_top + edge_pad_px;
    let max_win_h_px = (cap_bottom_px - min_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let win_h_px = (win_h_pt * ppp).round().max(1.0) as i32;
    let win_y_px = (cap_bottom_px - win_h_px).max(min_top_px);

    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));
    let paw_center_y_in_win = ((cap_center_screen_y_f - win_y_px as f32) / ppp)
        .clamp(cap_h_pt * 0.5, (win_h_pt - cap_h_pt * 0.5).max(cap_h_pt * 0.5));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win,
        panel_opens_upward: true,
        clamped_top_x,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_top_taskbar_placement(
    tb: &TaskbarGeometry,
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
    prefer_alt_band: bool,
) -> TopFixedPlacement {
    let (wa_left, _wa_top, wa_right, wa_bottom) = work_area;
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(1);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;

    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let chosen_band = if tb_h_px >= min_embed_h_px {
        choose_embed_band(primary_band, alt_band, min_embed_w_px, prefer_alt_band)
    } else {
        None
    };

    let (eff_cap_w_pt, eff_cap_w_px, cap_left_px, cap_top_px, dropped) =
        if let Some((b_l, b_r)) = chosen_band {
            let band_w_px = (b_r - b_l).max(1);
            let eff_w_px = cap_w_px.min(band_w_px).max(1);
            let eff_w_pt = if eff_w_px < cap_w_px {
                (eff_w_px as f32 / ppp).max(48.0)
            } else {
                cap_w_pt
            };
            let slack = (band_w_px - eff_w_px).max(0);
            let left = (b_l + (slack as f32 * frac).round() as i32).clamp(b_l, b_r - eff_w_px);
            let top = if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                tb_t
            };
            (eff_w_pt, eff_w_px, left, top, false)
        } else {
            let anchor_x = if band_width(primary_band) > 0 {
                (primary_band.0 + primary_band.1) / 2 - cap_w_px / 2
            } else {
                let span = (wa_right - wa_left - edge_pad_px * 2 - cap_w_px).max(0);
                wa_left + edge_pad_px + (span as f32 * frac).round() as i32
            };
            let left = clamp_sym(
                anchor_x,
                wa_left + edge_pad_px,
                (wa_right - edge_pad_px - cap_w_px).max(wa_left + edge_pad_px),
            );
            let top = (tb_b + edge_pad_px).min((wa_bottom - cap_h_px - edge_pad_px).max(tb_b));
            (cap_w_pt, cap_w_px, left, top, true)
        };

    let cap_center_screen_x = cap_left_px + eff_cap_w_px / 2;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px: cap_top_px,
            win_w_pt: eff_cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (eff_cap_w_pt * 0.5)
                .clamp(22.0, (eff_cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: false,
            clamped_top_x,
        };
    }

    let win_w_pt = eff_cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(eff_cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );

    let gap_pt = if dropped {
        10.0_f32
    } else {
        let inset_above_tb_bottom_pt = (tb_b - (cap_top_px + cap_h_px)).max(0) as f32 / ppp;
        (inset_above_tb_bottom_pt + 6.0).max(10.0)
    };
    let max_bottom_px = wa_bottom - edge_pad_px;
    let max_win_h_px = (max_bottom_px - cap_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px: cap_top_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win: cap_h_pt * 0.5,
        panel_opens_upward: false,
        clamped_top_x,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_work_area_bottom_fallback(
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
) -> TopFixedPlacement {
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;
    let min_cap_x = wa_left + edge_pad_px;
    let max_cap_x = (wa_right - edge_pad_px - cap_w_px).max(min_cap_x);
    let cap_left_px =
        min_cap_x + (((max_cap_x - min_cap_x) as f32) * frac).round() as i32;
    let cap_center_screen_x = cap_left_px + cap_w_px / 2;
    let win_bottom_px = wa_bottom - edge_pad_px;
    let min_top_px = wa_top + edge_pad_px;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        let win_y_px = (win_bottom_px - cap_h_px).max(min_top_px);
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px,
            win_w_pt: cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (cap_w_pt * 0.5).clamp(22.0, (cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: true,
            clamped_top_x,
        };
    }

    let win_w_pt = cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );
    let gap_pt = 10.0_f32;
    let max_win_h_px = (win_bottom_px - min_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let win_h_px = (win_h_pt * ppp).round().max(1.0) as i32;
    let win_y_px = (win_bottom_px - win_h_px).max(min_top_px);

    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));
    let paw_center_y_in_win =
        (win_h_pt - cap_h_pt * 0.5).clamp(cap_h_pt * 0.5, (win_h_pt - cap_h_pt * 0.5).max(cap_h_pt * 0.5));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win,
        panel_opens_upward: true,
        clamped_top_x,
    }
}

/// 根据任务栏尺寸、Win10/Win11 子窗口与居中设置计算主/备可用空白水平区段（主屏兼容入口）。
#[cfg(test)]
fn compute_taskbar_free_bands(
    taskbar_rect: (i32, i32, i32, i32),
    edge: TaskbarEdge,
    scale_factor_x100: i32,
    children: ProbedTaskbarChildren,
    win11_centered: bool,
    win11_widgets_enabled: bool,
) -> ((i32, i32), Option<(i32, i32)>) {
    compute_taskbar_free_bands_for(
        taskbar_rect,
        edge,
        scale_factor_x100,
        children,
        win11_centered,
        win11_widgets_enabled,
        false,
    )
}

/// 根据任务栏尺寸、Win10/Win11 子窗口与居中设置计算主/备可用空白水平区段。
///
/// 当 `is_secondary == true`（`Shell_SecondaryTrayWnd`）时：
/// - 右侧无主系统托盘，仅避让检测到的 `ClockButton`/`TrayClockWClass` 或 Win11 副屏紧凑时钟（约 `84pt`）；
/// - 左侧无小组件面板，居中布局下可完整释放左侧 `alt_free_band_x`。
fn compute_taskbar_free_bands_for(
    taskbar_rect: (i32, i32, i32, i32),
    edge: TaskbarEdge,
    scale_factor_x100: i32,
    children: ProbedTaskbarChildren,
    win11_centered: bool,
    win11_widgets_enabled: bool,
    is_secondary: bool,
) -> ((i32, i32), Option<(i32, i32)>) {
    let (tb_l, _tb_t, tb_r, _tb_b) = taskbar_rect;
    let tb_w = (tb_r - tb_l).max(0);
    if matches!(edge, TaskbarEdge::Left | TaskbarEdge::Right) || tb_w <= 16 {
        return ((tb_l, tb_r), None);
    }

    let ppp = (scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0);
    let pad_px = (8.0 * ppp).round().max(4.0) as i32;
    if tb_w <= pad_px * 2 {
        return ((tb_l, tb_r), None);
    }
    let tb_w_pt = tb_w as f32 / ppp;

    let tray_left = children
        .tray_notify
        .filter(|&(tl, _, tr, _)| tl > tb_l + tb_w / 3 && tl < tb_r && tr > tl)
        .map(|(tl, _, _, _)| tl)
        .or_else(|| {
            is_secondary
                .then_some(children.clock_btn)
                .flatten()
                .filter(|&(cl, _, cr, _)| cl > tb_l + tb_w / 2 && cl < tb_r && cr > cl)
                .map(|(cl, _, _, _)| cl)
        })
        .unwrap_or_else(|| {
            let reserve_pt = if is_secondary {
                if children.has_xaml_bridge {
                    84.0
                } else {
                    16.0
                }
            } else {
                220.0
            };
            (tb_r - (reserve_pt * ppp).round() as i32).max(tb_l + tb_w / 2)
        });
    let inner_l = tb_l + pad_px;
    let inner_r = (tb_r - pad_px).max(inner_l);
    let right_limit = (tray_left - pad_px).clamp(inner_l, inner_r);

    let is_win11_centered = children.has_xaml_bridge && win11_centered;
    if is_win11_centered {
        let center_x = tb_l + tb_w / 2;
        let half_center_pt = (tb_w_pt * 0.19).clamp(150.0, 300.0);
        let half_center_px = (half_center_pt * ppp).round() as i32;

        let r_start = (center_x + half_center_px + pad_px).clamp(inner_l, right_limit);
        let right_band = (r_start, right_limit);

        let widgets_reserve_pt = if !is_secondary && win11_widgets_enabled {
            160.0
        } else {
            16.0
        };
        let l_start = (tb_l + (widgets_reserve_pt * ppp).round() as i32).min(inner_r);
        let l_end = (center_x - half_center_px - pad_px).clamp(l_start, inner_r);
        let left_band = (l_start, l_end);

        if right_band.1 > right_band.0 {
            let alt = (left_band.1 > left_band.0).then_some(left_band);
            (right_band, alt)
        } else if left_band.1 > left_band.0 {
            (left_band, None)
        } else {
            ((right_limit, right_limit), None)
        }
    } else {
        // Win10 经典左对齐任务栏 或 Win11 左对齐任务栏
        let tight_threshold = right_limit - (40.0 * ppp).round() as i32;
        let tight_icons_right = children
            .ms_task_list
            .or(children.ms_task_sw)
            .filter(|&(l, _, r, _)| l >= tb_l && r > l && r <= tight_threshold)
            .map(|(_, _, r, _)| r + pad_px);

        let left_end = if let Some(r) = tight_icons_right {
            r.clamp(inner_l, right_limit)
        } else {
            let base_left = children
                .ms_task_list
                .or(children.ms_task_sw)
                .or(children.rebar)
                .or(children.worker_w)
                .map(|r| r.0)
                .or_else(|| children.start_btn.map(|r| r.2))
                .unwrap_or(tb_l)
                .clamp(tb_l, right_limit);
            let min_left_zone_px = ((tb_w_pt * 0.36).clamp(240.0, 620.0) * ppp).round() as i32;
            let rebar_plus_icons_px = (base_left - tb_l)
                + ((tb_w_pt * 0.22).clamp(160.0, 380.0) * ppp).round() as i32;
            (tb_l + min_left_zone_px.max(rebar_plus_icons_px)).clamp(inner_l, right_limit)
        };

        ((left_end, right_limit), None)
    }
}

#[cfg(any(windows, test))]
fn classify_taskbar_edge(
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
fn detect_auto_hide(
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

#[cfg(any(windows, test))]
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

/// 判断指定任务栏几何是否归属于目标显示器的工作区（兼顾横排/竖排多屏，避免上屏底栏误匹配下屏顶边）。
pub fn taskbar_belongs_to_monitor(tb: &TaskbarGeometry, work_area: (i32, i32, i32, i32)) -> bool {
    let (tb_l, tb_t, tb_r, tb_b) = tb.taskbar_rect;
    let (wa_l, wa_t, wa_r, wa_b) = work_area;
    match tb.edge {
        TaskbarEdge::Bottom | TaskbarEdge::Top => {
            let tb_w = (tb_r - tb_l).max(1);
            let wa_w = (wa_r - wa_l).max(1);
            let ov_x = (tb_r.min(wa_r) - tb_l.max(wa_l)).max(0);
            if ov_x * 2 < tb_w.min(wa_w) {
                return false;
            }
            let dist_y = (wa_t - tb_b).max(tb_t - wa_b).max(0);
            if dist_y > 32 {
                return false;
            }
            let tb_cy = tb_t + (tb_b - tb_t) / 2;
            let wa_cy = wa_t + (wa_b - wa_t) / 2;
            match tb.edge {
                TaskbarEdge::Bottom => tb_cy >= wa_cy,
                TaskbarEdge::Top => tb_cy <= wa_cy,
                _ => true,
            }
        }
        TaskbarEdge::Left | TaskbarEdge::Right => {
            let tb_h = (tb_b - tb_t).max(1);
            let wa_h = (wa_b - wa_t).max(1);
            let ov_y = (tb_b.min(wa_b) - tb_t.max(wa_t)).max(0);
            if ov_y * 2 < tb_h.min(wa_h) {
                return false;
            }
            let dist_x = (wa_l - tb_r).max(tb_l - wa_r).max(0);
            if dist_x > 32 {
                return false;
            }
            let tb_cx = tb_l + (tb_r - tb_l) / 2;
            let wa_cx = wa_l + (wa_r - wa_l) / 2;
            match tb.edge {
                TaskbarEdge::Left => tb_cx <= wa_cx,
                TaskbarEdge::Right => tb_cx >= wa_cx,
                _ => true,
            }
        }
    }
}

#[cfg(windows)]
#[inline]
fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

#[inline]
fn clamp_band(band: (i32, i32), lo: i32, hi: i32) -> (i32, i32) {
    let hi = hi.max(lo);
    let l = band.0.clamp(lo, hi);
    let r = band.1.clamp(l, hi);
    (l, r)
}

#[inline]
fn band_width(band: (i32, i32)) -> i32 {
    (band.1 - band.0).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon_1080p(scale_x100: u32, tb_h_px: i32) -> MonitorWorkArea {
        MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1080 - tb_h_px),
            scale_factor_x100: scale_x100,
            primary: true,
        }
    }

    fn win11_taskbar(scale_x100: i32, tray_w_pt: f32) -> TaskbarGeometry {
        let ppp = scale_x100 as f32 / 100.0;
        let tb_h = (48.0 * ppp).round() as i32;
        let tb_rect = (0, 1080 - tb_h, 1920, 1080);
        let tray_w = (tray_w_pt * ppp).round() as i32;
        let children = ProbedTaskbarChildren {
            tray_notify: Some((1920 - tray_w, 1080 - tb_h, 1920, 1080)),
            has_xaml_bridge: true,
            ..Default::default()
        };
        let (free_band_x, alt_free_band_x) =
            compute_taskbar_free_bands(tb_rect, TaskbarEdge::Bottom, scale_x100, children, true, true);
        TaskbarGeometry {
            taskbar_rect: tb_rect,
            edge: TaskbarEdge::Bottom,
            free_band_x,
            alt_free_band_x,
            scale_factor_x100: scale_x100,
            auto_hide: false,
        }
    }

    #[test]
    fn win11_1080p_100pct_and_150pct_collapsed_centered_never_overlaps_tray() {
        // 100% DPI: 48px taskbar (y = 1032..1080), tray = 1680..1920
        let tb_100 = win11_taskbar(100, 240.0);
        let mons_100 = [mon_1080p(100, 48)];
        let tray_left_100 = 1920 - 240;

        let p100 = resolve_taskbar_docked_placement(
            Some(&tb_100),
            &mons_100,
            Some(0),
            1.0,
            220.0,
            33.0,
            false,
            360.0,
            240.0,
            None,
        );
        let w100 = (p100.win_w_pt * p100.monitor_ppp).round() as i32;
        let h100 = (p100.win_h_pt * p100.monitor_ppp).round() as i32;
        assert_eq!(p100.resolved_monitor, 0);
        assert!((p100.monitor_ppp - 1.0).abs() < 1e-4);
        assert!(p100.panel_opens_upward);
        assert!(
            p100.win_y_px >= tb_100.taskbar_rect.1 && p100.win_y_px + h100 <= tb_100.taskbar_rect.3,
            "100% 胶囊必须垂直位于任务栏内: y={}, h={}, tb={:?}",
            p100.win_y_px,
            h100,
            tb_100.taskbar_rect
        );
        let cap_cy_100 = p100.win_y_px + h100 / 2;
        let tb_cy_100 = (tb_100.taskbar_rect.1 + tb_100.taskbar_rect.3) / 2;
        assert!((cap_cy_100 - tb_cy_100).abs() <= 1);
        assert!(
            p100.win_x_px >= tb_100.free_band_x.0 && p100.win_x_px + w100 <= tray_left_100 - 8,
            "100% 胶囊不得重叠 TrayNotifyWnd: x={}, w={}, tray_left={}",
            p100.win_x_px,
            w100,
            tray_left_100
        );

        // 150% DPI: 72px taskbar (y = 1008..1080), tray = 1620..1920 (200pt)
        let tb_150 = win11_taskbar(150, 200.0);
        let mons_150 = [mon_1080p(150, 72)];
        let tray_left_150 = 1920 - 300;

        let p150 = resolve_taskbar_docked_placement(
            Some(&tb_150),
            &mons_150,
            Some(0),
            1.0,
            180.0,
            33.0,
            false,
            360.0,
            240.0,
            None,
        );
        let w150 = (p150.win_w_pt * p150.monitor_ppp).round() as i32;
        let h150 = (p150.win_h_pt * p150.monitor_ppp).round() as i32;
        assert!((p150.monitor_ppp - 1.5).abs() < 1e-4);
        assert!(
            p150.win_y_px >= tb_150.taskbar_rect.1 && p150.win_y_px + h150 <= tb_150.taskbar_rect.3,
            "150% 胶囊必须垂直位于任务栏内: y={}, h={}, tb={:?}",
            p150.win_y_px,
            h150,
            tb_150.taskbar_rect
        );
        let cap_cy_150 = p150.win_y_px + h150 / 2;
        let tb_cy_150 = (tb_150.taskbar_rect.1 + tb_150.taskbar_rect.3) / 2;
        assert!((cap_cy_150 - tb_cy_150).abs() <= 1);
        assert!(
            p150.win_x_px >= tb_150.free_band_x.0 && p150.win_x_px + w150 <= tray_left_150 - 12,
            "150% 胶囊不得重叠 TrayNotifyWnd: x={}, w={}, tray_left={}",
            p150.win_x_px,
            w150,
            tray_left_150
        );
    }

    #[test]
    fn expanded_panel_opens_upward_inside_monitor_and_locks_capsule_anchor() {
        let tb = win11_taskbar(100, 240.0);
        let mons = [mon_1080p(100, 48)];

        let collapsed = resolve_taskbar_docked_placement(
            Some(&tb),
            &mons,
            Some(0),
            1.0,
            220.0,
            33.0,
            false,
            520.0,
            320.0,
            None,
        );
        let expanded = resolve_taskbar_docked_placement(
            Some(&tb),
            &mons,
            Some(0),
            1.0,
            220.0,
            33.0,
            true,
            520.0,
            320.0,
            None,
        );
        let exp_w_px = (expanded.win_w_pt * expanded.monitor_ppp).round() as i32;
        let exp_h_px = (expanded.win_h_pt * expanded.monitor_ppp).round() as i32;

        assert!(expanded.panel_opens_upward);
        assert!(expanded.win_x_px >= 0 && expanded.win_x_px + exp_w_px <= 1920);
        assert!(expanded.win_y_px >= 4, "不得越过显示器顶边");
        assert!(expanded.win_y_px < tb.taskbar_rect.1, "面板必须向上展开到任务栏上方");
        assert!(expanded.win_y_px + exp_h_px <= tb.taskbar_rect.3);
        assert!(expanded.paw_center_y_in_win > expanded.win_h_pt * 0.5);

        // 收起与展开期间，胶囊中心屏幕坐标保持锁定无跳变
        let col_cx = collapsed.win_x_px as f32 + collapsed.paw_center_x_in_win;
        let exp_cx = expanded.win_x_px as f32 + expanded.paw_center_x_in_win;
        assert!((col_cx - exp_cx).abs() <= 1.0, "X 跳变: {col_cx} vs {exp_cx}");

        let col_cy = collapsed.win_y_px as f32 + collapsed.paw_center_y_in_win;
        let exp_cy = expanded.win_y_px as f32 + expanded.paw_center_y_in_win;
        assert!((col_cy - exp_cy).abs() <= 1.0, "Y 跳变: {col_cy} vs {exp_cy}");

        // 超高面板自动夹紧至 wa_top + 4px
        let huge = resolve_taskbar_docked_placement(
            Some(&tb),
            &mons,
            Some(0),
            0.5,
            220.0,
            33.0,
            true,
            400.0,
            1400.0,
            None,
        );
        assert!(huge.win_y_px >= 4);
    }

    #[test]
    fn crowded_taskbar_uses_alt_band_then_lifts_cleanly_above_taskbar() {
        let mons = [mon_1080p(100, 48)];

        // 1. 主空白区过窄 (90px)，备用左侧空白区够宽 (360px) -> 切到 alt_free_band_x
        let tb_alt = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1580, 1670),
            alt_free_band_x: Some((180, 540)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let p_alt = resolve_taskbar_docked_placement(
            Some(&tb_alt),
            &mons,
            Some(0),
            0.5,
            220.0,
            33.0,
            false,
            340.0,
            240.0,
            None,
        );
        assert!(p_alt.win_x_px >= 180 && p_alt.win_x_px + 220 <= 540);
        assert!(p_alt.win_y_px >= 1032 && p_alt.win_y_px + 33 <= 1080);

        // 2. 两侧空白区均略窄于期望宽度，但较宽一侧 >= 96pt -> 仍嵌入任务栏并钳制胶囊宽度，不触碰托盘
        let tb_tight = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1490, 1670),
            alt_free_band_x: Some((160, 280)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let p_clamped = resolve_taskbar_docked_placement(
            Some(&tb_tight),
            &mons,
            Some(0),
            1.0,
            260.0,
            36.0,
            false,
            340.0,
            240.0,
            None,
        );
        let cw_px = (p_clamped.win_w_pt * p_clamped.monitor_ppp).round() as i32;
        let ch_px = (p_clamped.win_h_pt * p_clamped.monitor_ppp).round() as i32;
        assert!(
            p_clamped.win_y_px >= 1032 && p_clamped.win_y_px + ch_px <= 1080,
            "180pt 空白区应直接嵌入任务栏内: y={}, h={}",
            p_clamped.win_y_px,
            ch_px
        );
        assert!(p_clamped.win_x_px >= 1490 && p_clamped.win_x_px + cw_px <= 1670);
        assert!((p_clamped.win_w_pt - 180.0).abs() < 1e-3);

        // 3. 主/备空白区均不足 96pt -> 自动上浮到任务栏顶边上方至少 4pt，避免撞上图标
        let tb_crowded = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1600, 1670),
            alt_free_band_x: Some((160, 240)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let p_lifted = resolve_taskbar_docked_placement(
            Some(&tb_crowded),
            &mons,
            Some(0),
            1.0,
            220.0,
            33.0,
            false,
            340.0,
            240.0,
            None,
        );
        let h_px = (p_lifted.win_h_pt * p_lifted.monitor_ppp).round() as i32;
        assert!(
            p_lifted.win_y_px + h_px <= tb_crowded.taskbar_rect.1 - 4,
            "拥挤任务栏必须上浮到任务栏顶边之上 4pt: bottom={}, tb_top={}",
            p_lifted.win_y_px + h_px,
            tb_crowded.taskbar_rect.1
        );
        assert!(p_lifted.win_x_px >= 0 && p_lifted.win_x_px + 220 <= 1920);
    }

    #[test]
    fn auto_hide_and_missing_taskbar_fall_back_to_work_area_bottom_upward() {
        let mons = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1080),
            scale_factor_x100: 100,
            primary: true,
        }];

        // Missing taskbar (None)
        let p_none = resolve_taskbar_docked_placement(
            None,
            &mons,
            Some(0),
            0.85,
            220.0,
            33.0,
            false,
            360.0,
            240.0,
            None,
        );
        let h_none = (p_none.win_h_pt * p_none.monitor_ppp).round() as i32;
        assert_eq!(p_none.win_y_px, 1080 - h_none - 4);
        assert!(p_none.panel_opens_upward);

        // Auto-hide taskbar
        let tb_hidden = TaskbarGeometry {
            taskbar_rect: (0, 1078, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1200, 1672),
            alt_free_band_x: None,
            scale_factor_x100: 100,
            auto_hide: true,
        };
        let p_auto_exp = resolve_taskbar_docked_placement(
            Some(&tb_hidden),
            &mons,
            Some(0),
            0.85,
            220.0,
            33.0,
            true,
            360.0,
            240.0,
            None,
        );
        let h_auto = (p_auto_exp.win_h_pt * p_auto_exp.monitor_ppp).round() as i32;
        assert_eq!(p_auto_exp.win_y_px + h_auto, 1080 - 4);
        assert!(p_auto_exp.win_y_px >= 4);
        assert!(p_auto_exp.panel_opens_upward);
        assert!(p_auto_exp.paw_center_y_in_win > p_auto_exp.win_h_pt * 0.5);
    }

    #[test]
    fn helpers_edge_classification_win10_bands_and_anchor_flag() {
        assert!(taskbar_capsule_anchor_bottom(true));
        assert!(!taskbar_capsule_anchor_bottom(false));

        let mon = (0, 0, 1920, 1080);
        assert_eq!(classify_taskbar_edge((0, 1032, 1920, 1080), mon), TaskbarEdge::Bottom);
        assert_eq!(classify_taskbar_edge((0, 0, 1920, 40), mon), TaskbarEdge::Top);
        assert_eq!(classify_taskbar_edge((0, 0, 62, 1080), mon), TaskbarEdge::Left);
        assert_eq!(classify_taskbar_edge((1858, 0, 1920, 1080), mon), TaskbarEdge::Right);

        assert!(detect_auto_hide(true, (0, 1032, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));
        assert!(detect_auto_hide(false, (0, 1078, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));
        assert!(detect_auto_hide(false, (0, 1080, 1920, 1128), TaskbarEdge::Bottom, Some(mon)));
        assert!(!detect_auto_hide(false, (0, 1032, 1920, 1080), TaskbarEdge::Bottom, Some(mon)));

        // Win10 tight MSTaskListWClass
        let win10_children = ProbedTaskbarChildren {
            tray_notify: Some((1680, 1040, 1920, 1080)),
            ms_task_list: Some((120, 1040, 640, 1080)),
            start_btn: Some((0, 1040, 48, 1080)),
            ..Default::default()
        };
        let (band, alt) = compute_taskbar_free_bands(
            (0, 1040, 1920, 1080),
            TaskbarEdge::Bottom,
            100,
            win10_children,
            false,
            false,
        );
        assert_eq!(band, (648, 1672));
        assert_eq!(alt, None);

        // Win10 stretched MSTaskSwWClass reaching TrayNotifyWnd -> conservative right blank band
        let win10_stretched = ProbedTaskbarChildren {
            tray_notify: Some((1680, 1040, 1920, 1080)),
            rebar: Some((360, 1040, 1680, 1080)),
            ms_task_sw: Some((360, 1040, 1680, 1080)),
            start_btn: Some((0, 1040, 48, 1080)),
            ..Default::default()
        };
        let (s_band, s_alt) = compute_taskbar_free_bands(
            (0, 1040, 1920, 1080),
            TaskbarEdge::Bottom,
            100,
            win10_stretched,
            false,
            false,
        );
        assert!(s_band.0 >= 620 && s_band.1 == 1672 && (s_band.1 - s_band.0) >= 400);
        assert_eq!(s_alt, None);

        // Secondary monitor without primary taskbar falls back cleanly to secondary work_area bottom
        let tb_primary = win11_taskbar(100, 240.0);
        let dual_mons = [
            mon_1080p(100, 48),
            MonitorWorkArea {
                index: 1,
                work_area: (1920, 0, 3840, 1080),
                scale_factor_x100: 125,
                primary: false,
            },
        ];
        let p_sec = resolve_taskbar_docked_placement(
            Some(&tb_primary),
            &dual_mons,
            Some(1),
            1.0,
            220.0,
            33.0,
            true,
            360.0,
            240.0,
            None,
        );
        assert_eq!(p_sec.resolved_monitor, 1);
        assert!((p_sec.monitor_ppp - 1.25).abs() < 1e-4);
        assert!(p_sec.win_x_px >= 1920 && p_sec.win_x_px + (p_sec.win_w_pt * 1.25).round() as i32 <= 3840);
        assert!(p_sec.panel_opens_upward);

        // Top taskbar expands downward
        let tb_top = TaskbarGeometry {
            taskbar_rect: (0, 0, 1920, 40),
            edge: TaskbarEdge::Top,
            free_band_x: (800, 1672),
            alt_free_band_x: None,
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let mons_top = [MonitorWorkArea {
            index: 0,
            work_area: (0, 40, 1920, 1080),
            scale_factor_x100: 100,
            primary: true,
        }];
        let p_top = resolve_taskbar_docked_placement(
            Some(&tb_top),
            &mons_top,
            Some(0),
            1.0,
            220.0,
            33.0,
            true,
            360.0,
            240.0,
            None,
        );
        assert!(!p_top.panel_opens_upward);
        assert!(p_top.win_y_px >= 0 && p_top.win_y_px < 40);
    }

    #[test]
    fn resolve_taskbar_slot_for_impact_covers_bands_rejections_dpi_and_placement_alignment() {
        // 1. Win11 1080p 100% DPI (Widgets on & Widgets off): right band + left alt_free_band_x
        let tb_100 = win11_taskbar(100, 240.0);
        let mon_100 = mon_1080p(100, 48);
        assert!(taskbar_has_available_space(&tb_100, mon_100.work_area));

        let right_mid = (tb_100.free_band_x.0 + tb_100.free_band_x.1) / 2;
        let slot_r = resolve_taskbar_slot_for_impact(
            &tb_100,
            mon_100.work_area,
            right_mid,
            200.0,
            36.0,
            36.0,
        )
        .expect("Win11 right free band should accept impact");
        assert_eq!(slot_r.edge, TaskbarEdge::Bottom);
        assert!(!slot_r.is_alt_band);
        assert!(
            slot_r.slot_rect_px.0 >= tb_100.free_band_x.0
                && slot_r.slot_rect_px.2 <= tb_100.free_band_x.1
        );

        let aligned_r = resolve_taskbar_docked_placement_in_band(
            Some(&tb_100),
            &[mon_100],
            Some(0),
            slot_r.dock_x_frac,
            200.0,
            36.0,
            false,
            564.0,
            354.0,
            None,
            slot_r.is_alt_band,
        );
        assert_eq!(aligned_r.win_x_px, slot_r.slot_rect_px.0);
        assert_eq!(aligned_r.win_y_px, slot_r.slot_rect_px.1);

        // Win11 left alt_free_band_x
        let alt_band = tb_100.alt_free_band_x.expect("Win11 centered has left alt band");
        let left_mid = (alt_band.0 + alt_band.1) / 2;
        let slot_l = resolve_taskbar_slot_for_impact(
            &tb_100,
            mon_100.work_area,
            left_mid,
            200.0,
            36.0,
            36.0,
        )
        .expect("Win11 left alt band should accept impact");
        assert!(slot_l.is_alt_band);
        assert!(slot_l.slot_rect_px.0 >= alt_band.0 && slot_l.slot_rect_px.2 <= alt_band.1);

        let aligned_l = resolve_taskbar_docked_placement_in_band(
            Some(&tb_100),
            &[mon_100],
            Some(0),
            slot_l.dock_x_frac,
            200.0,
            36.0,
            false,
            564.0,
            354.0,
            None,
            slot_l.is_alt_band,
        );
        assert_eq!(aligned_l.win_x_px, slot_l.slot_rect_px.0);
        assert_eq!(aligned_l.win_y_px, slot_l.slot_rect_px.1);

        // Win11 with Widgets disabled exposes wider left blank area down near left edge
        let (no_w_primary, no_w_alt) = compute_taskbar_free_bands(
            (0, 1032, 1920, 1080),
            TaskbarEdge::Bottom,
            100,
            ProbedTaskbarChildren {
                tray_notify: Some((1680, 1032, 1920, 1080)),
                has_xaml_bridge: true,
                ..Default::default()
            },
            true,
            false,
        );
        let no_w_left = no_w_alt.expect("left band present when widgets disabled");
        assert!(no_w_left.0 <= 24 && no_w_left.1 - no_w_left.0 > alt_band.1 - alt_band.0);
        assert!(no_w_primary.1 <= 1672);

        // Occupied center icons & TrayNotifyWnd outside tolerance -> None
        assert!(resolve_taskbar_slot_for_impact(
            &tb_100,
            mon_100.work_area,
            960,
            200.0,
            36.0,
            36.0,
        )
        .is_none());
        assert!(resolve_taskbar_slot_for_impact(
            &tb_100,
            mon_100.work_area,
            1840,
            200.0,
            36.0,
            36.0,
        )
        .is_none());

        // Within ±36pt edge tolerance just outside free_band_x -> snaps cleanly into band
        let slot_tol = resolve_taskbar_slot_for_impact(
            &tb_100,
            mon_100.work_area,
            tb_100.free_band_x.0 - 20,
            200.0,
            36.0,
            36.0,
        )
        .expect("impact within ±36pt edge tolerance should snap into free band");
        assert!(!slot_tol.is_alt_band);
        let aligned_tol = resolve_taskbar_docked_placement_in_band(
            Some(&tb_100),
            &[mon_100],
            Some(0),
            slot_tol.dock_x_frac,
            200.0,
            36.0,
            false,
            564.0,
            354.0,
            None,
            slot_tol.is_alt_band,
        );
        assert_eq!(aligned_tol.win_x_px, slot_tol.slot_rect_px.0);

        // 2. Win10 left-aligned band
        let tb_win10 = TaskbarGeometry {
            taskbar_rect: (0, 1040, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (648, 1672),
            alt_free_band_x: None,
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let mon_win10 = mon_1080p(100, 40);
        let slot_10 = resolve_taskbar_slot_for_impact(
            &tb_win10,
            mon_win10.work_area,
            1100,
            200.0,
            36.0,
            36.0,
        )
        .expect("Win10 free band should accept impact");
        assert!(!slot_10.is_alt_band);
        assert!(slot_10.slot_rect_px.0 >= 648 && slot_10.slot_rect_px.2 <= 1672);

        // 3. Crowded (< 96pt) -> rejected
        let tb_crowded = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1600, 1680),
            alt_free_band_x: Some((160, 240)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        assert!(!taskbar_has_available_space(&tb_crowded, mon_100.work_area));
        assert!(resolve_taskbar_slot_for_impact(
            &tb_crowded,
            mon_100.work_area,
            1640,
            200.0,
            36.0,
            36.0,
        )
        .is_none());

        // 4. Auto-hide -> rejected
        let mut tb_auto = tb_100;
        tb_auto.auto_hide = true;
        assert!(!taskbar_has_available_space(&tb_auto, mon_100.work_area));
        assert!(resolve_taskbar_slot_for_impact(
            &tb_auto,
            mon_100.work_area,
            right_mid,
            200.0,
            36.0,
            36.0,
        )
        .is_none());

        // 5. Vertical taskbar (Left/Right) -> rejected
        let tb_vert = TaskbarGeometry {
            taskbar_rect: (0, 0, 62, 1080),
            edge: TaskbarEdge::Left,
            free_band_x: (0, 62),
            alt_free_band_x: None,
            scale_factor_x100: 100,
            auto_hide: false,
        };
        assert!(!taskbar_has_available_space(&tb_vert, (62, 0, 1920, 1080)));
        assert!(resolve_taskbar_slot_for_impact(
            &tb_vert,
            (62, 0, 1920, 1080),
            30,
            200.0,
            36.0,
            36.0,
        )
        .is_none());

        // 6. Secondary monitor mismatch -> rejected
        let sec_wa = (1920, 0, 3840, 1080);
        assert!(!taskbar_has_available_space(&tb_100, sec_wa));
        assert!(resolve_taskbar_slot_for_impact(
            &tb_100,
            sec_wa,
            right_mid,
            200.0,
            36.0,
            36.0,
        )
        .is_none());

        // 7. 150% DPI alignment & band clamping
        let tb_150 = win11_taskbar(150, 200.0);
        let mon_150 = mon_1080p(150, 72);
        assert!(taskbar_has_available_space(&tb_150, mon_150.work_area));
        let mid_150 = (tb_150.free_band_x.0 + tb_150.free_band_x.1) / 2;
        let slot_150 = resolve_taskbar_slot_for_impact(
            &tb_150,
            mon_150.work_area,
            mid_150,
            220.0,
            36.0,
            36.0,
        )
        .expect("150% DPI right band should accept impact");
        let aligned_150 = resolve_taskbar_docked_placement_in_band(
            Some(&tb_150),
            &[mon_150],
            Some(0),
            slot_150.dock_x_frac,
            220.0,
            36.0,
            false,
            564.0,
            354.0,
            None,
            slot_150.is_alt_band,
        );
        assert_eq!(aligned_150.win_x_px, slot_150.slot_rect_px.0);
        assert_eq!(aligned_150.win_y_px, slot_150.slot_rect_px.1);
        assert!(slot_150.slot_rect_px.2 <= tb_150.free_band_x.1);
    }

    #[test]
    fn resolve_taskbar_paw_canvas_is_fixed_across_tabs_and_clamps_capsule_inside_band() {
        let tb = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1470, 1670), // 200pt wide right band
            alt_free_band_x: Some((160, 560)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let mons = [mon_1080p(100, 48)];

        // Fixed canvas does not take per-tab panel dimensions, so every tab sees the exact same HWND rect
        let (canvas_a, eff_cap_a) =
            resolve_taskbar_paw_canvas(Some(&tb), &mons, Some(0), 0.75, 280.0, false);
        let (canvas_b, eff_cap_b) =
            resolve_taskbar_paw_canvas(Some(&tb), &mons, Some(0), 0.75, 280.0, false);
        assert_eq!(canvas_a.win_x_px, canvas_b.win_x_px);
        assert_eq!(canvas_a.win_y_px, canvas_b.win_y_px);
        assert_eq!(canvas_a.win_w_pt, canvas_b.win_w_pt);
        assert_eq!(canvas_a.win_h_pt, canvas_b.win_h_pt);
        assert!((canvas_a.win_w_pt - 564.0).abs() < 1e-3);
        assert!(canvas_a.win_h_pt >= 396.0);
        assert!(canvas_a.panel_opens_upward);

        // Requesting 280pt in a 200pt right band stays in the right band and clamps eff_cap to 200pt
        assert!((eff_cap_a - 200.0).abs() < 1e-3);
        let tb_tight = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1470, 1670), // 200pt
            alt_free_band_x: Some((160, 280)), // 120pt
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let (tight_canvas, eff_cap_tight) =
            resolve_taskbar_paw_canvas(Some(&tb_tight), &mons, Some(0), 1.0, 280.0, false);
        assert!((eff_cap_tight - 200.0).abs() < 1e-3);
        let cap_center_x = tight_canvas.win_x_px as f32 + tight_canvas.paw_center_x_in_win;
        assert!(
            cap_center_x - eff_cap_tight * 0.5 >= 1470.0 - 1.0
                && cap_center_x + eff_cap_tight * 0.5 <= 1670.0 + 1.0,
            "capsule must stay strictly clamped inside free_band_x: cx={cap_center_x}, w={eff_cap_tight}"
        );

        // prefer_alt_band = true keeps capsule anchored in left alt_free_band_x
        let (alt_canvas, alt_cap_w) =
            resolve_taskbar_paw_canvas(Some(&tb_tight), &mons, Some(0), 0.5, 200.0, true);
        assert!((alt_cap_w - 120.0).abs() < 1e-3);
        let alt_cx = alt_canvas.win_x_px as f32 + alt_canvas.paw_center_x_in_win;
        assert!(alt_cx >= 160.0 && alt_cx <= 280.0);
        assert!((eff_cap_a - eff_cap_b).abs() < 1e-4);
    }

    #[test]
    fn secondary_monitor_taskbar_bands_lookup_placement_canvas_and_impact_slot() {
        let primary_mon = mon_1080p(100, 48);
        let secondary_mon = MonitorWorkArea {
            index: 1,
            work_area: (1920, 0, 3840, 1032),
            scale_factor_x100: 100,
            primary: false,
        };
        let dual_mons = [primary_mon, secondary_mon];
        let tb_primary = win11_taskbar(100, 240.0);

        // 1. Win11 centered secondary taskbar (no TrayNotifyWnd, no Widgets reserve, compact ~84pt clock)
        let sec_rect = (1920, 1032, 3840, 1080);
        let sec_children_win11 = ProbedTaskbarChildren {
            has_xaml_bridge: true,
            ..Default::default()
        };
        let (sec_free, sec_alt) = compute_taskbar_free_bands_for(
            sec_rect,
            TaskbarEdge::Bottom,
            100,
            sec_children_win11,
            true,
            true,
            true,
        );
        // Right limit clears ~84pt clock + 8pt pad (= 3748), much wider than primary's ~220pt tray reserve
        assert_eq!(sec_free.1, 3840 - 84 - 8);
        assert!(sec_free.1 - sec_free.0 >= 500, "secondary right free band should be generous: {:?}", sec_free);
        // Left alt band has no 160pt Widgets reserve on secondary
        let sec_left = sec_alt.expect("secondary Win11 centered taskbar should expose left alt band");
        assert_eq!(sec_left.0, 1920 + 16);
        assert!(sec_left.1 - sec_left.0 >= 600, "secondary left alt band should be generous: {:?}", sec_left);

        // 2. Secondary taskbar with explicit ClockButton + WorkerW (Win10 style) uses exact clock_rect.0
        let sec_children_clock = ProbedTaskbarChildren {
            clock_btn: Some((3764, 1032, 3840, 1080)),
            worker_w: Some((1968, 1032, 3764, 1080)),
            start_btn: Some((1920, 1032, 1968, 1080)),
            has_xaml_bridge: false,
            ..Default::default()
        };
        let (clock_free, clock_alt) = compute_taskbar_free_bands_for(
            sec_rect,
            TaskbarEdge::Bottom,
            100,
            sec_children_clock,
            false,
            true,
            true,
        );
        assert_eq!(clock_free.1, 3764 - 8);
        assert!(clock_free.1 - clock_free.0 >= 800);
        assert_eq!(clock_alt, None);

        let tb_secondary = TaskbarGeometry {
            taskbar_rect: sec_rect,
            edge: TaskbarEdge::Bottom,
            free_band_x: sec_free,
            alt_free_band_x: sec_alt,
            scale_factor_x100: 100,
            auto_hide: false,
        };

        // 3. taskbar_for_monitor matches each monitor unambiguously (including stacked monitors)
        let all_tbs = [tb_primary, tb_secondary];
        assert_eq!(
            taskbar_for_monitor(&all_tbs, primary_mon.work_area),
            Some(tb_primary)
        );
        assert_eq!(
            taskbar_for_monitor(&all_tbs, secondary_mon.work_area),
            Some(tb_secondary)
        );
        let upper_mon_tb = TaskbarGeometry {
            taskbar_rect: (0, -48, 1920, 0),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1268, 1828),
            alt_free_band_x: Some((16, 652)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        assert!(
            !taskbar_belongs_to_monitor(&upper_mon_tb, primary_mon.work_area),
            "upper monitor's bottom taskbar must not falsely match lower monitor's top edge"
        );
        assert!(taskbar_belongs_to_monitor(&upper_mon_tb, (0, -1080, 1920, -48)));

        // 4. resolve_taskbar_slot_for_impact on secondary monitor (index 1, x: 1920..3840)
        assert!(taskbar_has_available_space(&tb_secondary, secondary_mon.work_area));
        let sec_right_mid = (sec_free.0 + sec_free.1) / 2;
        let slot_r = resolve_taskbar_slot_for_impact(
            &tb_secondary,
            secondary_mon.work_area,
            sec_right_mid,
            220.0,
            36.0,
            36.0,
        )
        .expect("secondary right free band should accept impact");
        assert!(!slot_r.is_alt_band);
        assert!(slot_r.slot_rect_px.0 >= sec_free.0 && slot_r.slot_rect_px.2 <= sec_free.1);

        let aligned_r = resolve_taskbar_docked_placement_in_band(
            Some(&tb_secondary),
            &dual_mons,
            Some(1),
            slot_r.dock_x_frac,
            220.0,
            36.0,
            false,
            564.0,
            354.0,
            None,
            slot_r.is_alt_band,
        );
        assert_eq!(aligned_r.resolved_monitor, 1);
        assert_eq!(aligned_r.win_x_px, slot_r.slot_rect_px.0);
        assert_eq!(aligned_r.win_y_px, slot_r.slot_rect_px.1);
        assert!(aligned_r.win_x_px >= 1920 && aligned_r.win_x_px + 220 <= 3840);
        assert!(aligned_r.win_y_px >= 1032 && aligned_r.win_y_px + 36 <= 1080);

        let sec_left_mid = (sec_left.0 + sec_left.1) / 2;
        let slot_l = resolve_taskbar_slot_for_impact(
            &tb_secondary,
            secondary_mon.work_area,
            sec_left_mid,
            220.0,
            36.0,
            36.0,
        )
        .expect("secondary left alt band should accept impact");
        assert!(slot_l.is_alt_band);
        assert!(slot_l.slot_rect_px.0 >= sec_left.0 && slot_l.slot_rect_px.2 <= sec_left.1);

        // 5. resolve_taskbar_paw_canvas on secondary monitor (both right band and left alt band)
        let (sec_canvas_r, eff_w_r) = resolve_taskbar_paw_canvas(
            Some(&tb_secondary),
            &dual_mons,
            Some(1),
            slot_r.dock_x_frac,
            220.0,
            false,
        );
        assert_eq!(sec_canvas_r.resolved_monitor, 1);
        assert!(sec_canvas_r.panel_opens_upward);
        assert!((eff_w_r - 220.0).abs() < 1e-3);
        let cx_r = sec_canvas_r.win_x_px as f32 + sec_canvas_r.paw_center_x_in_win;
        assert!(cx_r - eff_w_r * 0.5 >= sec_free.0 as f32 - 1.0);
        assert!(cx_r + eff_w_r * 0.5 <= sec_free.1 as f32 + 1.0);
        assert!(sec_canvas_r.win_x_px >= 1920 && sec_canvas_r.win_x_px + 564 <= 3840);

        let (sec_canvas_l, eff_w_l) = resolve_taskbar_paw_canvas(
            Some(&tb_secondary),
            &dual_mons,
            Some(1),
            slot_l.dock_x_frac,
            220.0,
            true,
        );
        assert_eq!(sec_canvas_l.resolved_monitor, 1);
        assert!((eff_w_l - 220.0).abs() < 1e-3);
        let cx_l = sec_canvas_l.win_x_px as f32 + sec_canvas_l.paw_center_x_in_win;
        assert!(cx_l - eff_w_l * 0.5 >= sec_left.0 as f32 - 1.0);
        assert!(cx_l + eff_w_l * 0.5 <= sec_left.1 as f32 + 1.0);
    }

    #[test]
    fn narrow_taskbar_on_hidpi_never_panics_in_free_band_computation() {
        // tb_w = 24, scale = 200% (ppp = 2.0, pad_px = 16, 2 * pad_px = 32 > tb_w)
        let children = ProbedTaskbarChildren {
            has_xaml_bridge: true,
            ..Default::default()
        };
        let (band, alt) = compute_taskbar_free_bands_for(
            (0, 1032, 24, 1080),
            TaskbarEdge::Bottom,
            200,
            children,
            true,
            true,
            false,
        );
        assert_eq!(band, (0, 24));
        assert_eq!(alt, None);

        // Also cover 300%-400% HiDPI transient tiny widths across both Win10/Win11 layouts
        for scale in [200, 300, 400] {
            for width in [0, 16, 24, 32, 48, 64] {
                let (b, _) = compute_taskbar_free_bands_for(
                    (100, 1000, 100 + width, 1048),
                    TaskbarEdge::Bottom,
                    scale,
                    children,
                    true,
                    false,
                    true,
                );
                assert!(b.0 <= b.1);
            }
        }
    }
}
