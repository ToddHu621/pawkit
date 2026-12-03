//! Windows 10 & Windows 11 任务栏空白区域探测与智能停靠定位引擎。
//!
//! 负责探测 `Shell_TrayWnd` 及子控件几何（`TrayNotifyWnd`、`ReBarWindow32`、
//! `MSTaskSwWClass`、`MSTaskListWClass`、`Start` 与 Win11 XAML 桥接层），
//! 计算不会遮挡任务栏应用图标与系统托盘的安全空白区，并输出与
//! `TopFixedPlacement` 完全兼容的收起/向上展开定位结果。

mod placement;
mod probe_win;

#[cfg(test)]
mod tests;

pub use placement::{
    resolve_taskbar_docked_placement, resolve_taskbar_docked_placement_in_band,
    resolve_taskbar_paw_canvas, resolve_taskbar_slot_for_impact, taskbar_belongs_to_monitor,
    taskbar_for_monitor, taskbar_has_available_space,
};
pub use probe_win::{probe_all_taskbars, probe_primary_taskbar};

#[cfg(test)]
use super::monitors::MonitorWorkArea;
#[cfg(test)]
use placement::{compute_taskbar_free_bands, compute_taskbar_free_bands_for};
#[cfg(test)]
use probe_win::{classify_taskbar_edge, detect_auto_hide};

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
