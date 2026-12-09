//! Win32 无边框透明舞台：用原生窗口区域实现跨进程点击穿透、动态输入焦点切换、
//! 50ms 零点击抚摸接近唤醒、全屏游戏自动避让与多屏定位拖拽。

#[cfg(not(windows))]
mod fallback;
mod geometry;
mod hit_test;
mod monitors;
pub mod panel_keyboard;
mod paw_layout;
pub mod share_sheet;
mod taskbar_dock;
#[cfg(windows)]
mod win_stage;

use eframe::egui::Rect;
#[cfg(not(windows))]
pub use fallback::{
    focus_process_window_by_title, global_cursor_screen_px, is_escape_pressed,
    is_primary_mouse_down, is_secondary_mouse_down, last_external_foreground_hwnd,
    notify_taskbar_created, set_desktop_gaze_watch, set_drawer_open_watch,
    set_pin_across_virtual_desktops, set_top_paw_click_through, take_drawer_escape,
    take_foreground_changed, take_outside_drawer_dismiss, AimOverlayStage, NativeStage,
    TopPawStage,
};
pub use geometry::{
    clamp_stage_rect_to_work_area, classify_drag_edge_preview, desktop_stroll_limits,
    reanchor_after_desktop_drag, resolve_desktop_placement, resolve_desktop_placement_with_extra,
    DragEdgePreview, EdgeCarryPose, PeekTransform, StageViewport, COMPACT_STAGE_H, COMPACT_STAGE_W,
    COMPACT_X_OFFSET, DESKTOP_WALK_HALF_SPAN, FULL_STAGE_H, FULL_STAGE_W, INTERACTION_PANEL_SIZE,
    PEEK_DEFAULT_ALONG_BOTTOM, PEEK_DEFAULT_ALONG_SIDE, PEEK_TIGHT_H, PEEK_TIGHT_W, STAGE_Y_OFFSET,
    WORLD_GROUND_Y,
};
pub(crate) use hit_test::main_stage_contains_pointer_px;
pub use hit_test::{clear_ui_hit_rects_for_ole_drag, HitSnapshot, PropHitBox};
pub(crate) use monitors::MonitorWorkAreaCache;
pub use monitors::{enumerate_monitor_work_areas, MonitorWorkArea};
pub(crate) use paw_layout::free_paw_center;
pub use paw_layout::{
    resolve_desktop_paw_layout, resolve_free_stay_placement, resolve_top_fixed_placement,
    resolve_top_paw_canvas, resolve_top_paw_canvas_adaptive, resolve_top_paw_canvas_with_shape,
    resolved_cat_screen_anchor, DesktopPawLayout, PawPanelPlacement, TopFixedPlacement,
};
pub use taskbar_dock::{
    probe_all_taskbars, probe_primary_taskbar, resolve_taskbar_docked_placement,
    resolve_taskbar_docked_placement_in_band, resolve_taskbar_paw_canvas,
    resolve_taskbar_slot_for_impact, taskbar_belongs_to_monitor, taskbar_capsule_anchor_bottom,
    taskbar_for_monitor, taskbar_has_available_space, TaskbarDockSlot, TaskbarEdge,
    TaskbarGeometry, MIN_TASKBAR_EMBED_H_PT, MIN_TASKBAR_EMBED_W_PT,
};
#[cfg(windows)]
pub use win_stage::{
    focus_process_window_by_title, global_cursor_screen_px, is_escape_pressed,
    is_primary_mouse_down, is_secondary_mouse_down, last_external_foreground_hwnd,
    notify_taskbar_created, set_desktop_gaze_watch, set_drawer_open_watch,
    set_pin_across_virtual_desktops, set_top_paw_click_through, take_drawer_escape,
    take_foreground_changed, take_outside_drawer_dismiss, AimOverlayStage, NativeStage,
    TopPawStage,
};

/// 桌面主舞台同步后的 `(resolved_origin_px, viewport, work_area_px, size_changed)`。
pub type DesktopViewportSync = ([f32; 2], StageViewport, (i32, i32, i32, i32), bool);

/// 计算与显示器物理刷新率严格整数倍对齐的最佳动态帧率（支持最高 240Hz，彻底消除 60Hz 在 120Hz/144Hz/165Hz/240Hz 高刷屏上的 2-3 帧撕裂抖动）。
#[inline]
pub fn ideal_motion_hz(monitor_hz: u32) -> u32 {
    if monitor_hz < 50 {
        return 60;
    }
    let mut hz = monitor_hz;
    while hz > 240 {
        hz /= 2;
    }
    hz.clamp(60, 240)
}

/// 逻辑矩形转物理像素元组 `(left, top, right, bottom)`。
#[inline]
pub fn rect_to_px(r: Rect, ppp: f32) -> (i32, i32, i32, i32) {
    (
        (r.min.x * ppp).round() as i32,
        (r.min.y * ppp).round() as i32,
        (r.max.x * ppp).round() as i32,
        (r.max.y * ppp).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ideal_motion_hz_supports_native_high_refresh_up_to_240() {
        assert_eq!(ideal_motion_hz(0), 60);
        assert_eq!(ideal_motion_hz(30), 60);
        assert_eq!(ideal_motion_hz(60), 60);
        assert_eq!(ideal_motion_hz(120), 120);
        assert_eq!(ideal_motion_hz(143), 143);
        assert_eq!(ideal_motion_hz(144), 144);
        assert_eq!(ideal_motion_hz(165), 165);
        assert_eq!(ideal_motion_hz(240), 240);
        assert_eq!(ideal_motion_hz(360), 180);
        assert_eq!(ideal_motion_hz(480), 240);
    }
}
