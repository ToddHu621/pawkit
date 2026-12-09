//! 其他平台保留同一宿主接口，供界面运行与测试调用。

use super::geometry::{
    resolve_desktop_placement_with_extra, StageViewport, PEEK_DEFAULT_ALONG_BOTTOM,
    PEEK_DEFAULT_ALONG_SIDE,
};
use super::hit_test::HitSnapshot;
use super::paw_layout::TopFixedPlacement;
use crate::config::EdgeDock;
use eframe::egui::{Pos2, Rect};

pub fn global_cursor_screen_px() -> Option<(i32, i32)> {
    None
}
pub fn is_primary_mouse_down() -> bool {
    false
}
pub fn is_secondary_mouse_down() -> bool {
    false
}
pub fn is_escape_pressed() -> bool {
    false
}
#[derive(Default)]
pub struct AimOverlayStage;
impl AimOverlayStage {
    pub fn has_hwnd(&self) -> bool {
        false
    }
    pub fn hide(&mut self) {}
    pub fn detach(&mut self) {}
    pub fn render(
        &mut self,
        _snap: &crate::shell::paw_physics::AimOverlaySnapshot,
        _reduce_motion: bool,
        _topmost: bool,
    ) {
    }
}

#[derive(Default)]
pub struct TopPawStage;
impl TopPawStage {
    pub fn detach(&mut self) {}
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        _title: &str,
        _placement: TopFixedPlacement,
        _snapshot: HitSnapshot,
        _editing: bool,
        _topmost: bool,
        _hide_in_fullscreen: bool,
        _keep_above_taskbar: bool,
    ) -> bool {
        false
    }
    pub fn cursor_in_window(&self, _ppp: f32) -> Option<Pos2> {
        None
    }
    pub fn is_fullscreen_hidden(&self) -> bool {
        false
    }
}

pub struct NativeStage;
impl NativeStage {
    pub fn new(_cc: &eframe::CreationContext<'_>, _topmost: bool) -> Option<Self> {
        None
    }
    pub fn cursor_and_stage_origin(&self, _ppp: f32) -> Option<(Pos2, (i32, i32))> {
        None
    }
    pub fn cursor_screen_px(&self) -> Option<(i32, i32)> {
        None
    }
    pub fn window_pos_px(&self) -> Option<(i32, i32)> {
        None
    }
    pub fn monitor_refresh_hz(&self) -> u32 {
        60
    }
    pub fn place_or_resize(
        &mut self,
        _w: f32,
        _h: f32,
        _ppp: f32,
        saved: Option<[f32; 2]>,
    ) -> Option<[f32; 2]> {
        saved
    }
    pub fn move_to_px(&self, _x: i32, _y: i32) {}
    pub fn work_area_for_point_or_window(
        &self,
        _pt_opt: Option<(i32, i32)>,
    ) -> Option<(i32, i32, i32, i32)> {
        Some((0, 0, 1920, 1040))
    }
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
        _carry_surface: bool,
    ) -> Option<super::DesktopViewportSync> {
        let wa = current_work_area.unwrap_or((0, 0, 1920, 1040));
        let (orig, vp, _) = resolve_desktop_placement_with_extra(
            saved_origin,
            cat_stage_x,
            compact,
            stage_scale,
            has_drawer,
            extra_world_rect,
            ppp,
            wa,
        );
        Some((orig, vp, wa, false))
    }
    pub fn place_edge_docked(
        &mut self,
        dock: EdgeDock,
        _w: f32,
        _h: f32,
        _ppp: f32,
        anchor_px: Option<[f32; 2]>,
    ) -> Option<([f32; 2], f32)> {
        let along = match dock {
            EdgeDock::Left | EdgeDock::Right => PEEK_DEFAULT_ALONG_SIDE,
            EdgeDock::Bottom => PEEK_DEFAULT_ALONG_BOTTOM,
        };
        Some((anchor_px.unwrap_or([0.0, 0.0]), along))
    }
    pub fn anchor_for_quick_dock(&self, _dock: EdgeDock, _ppp: f32) -> Option<[f32; 2]> {
        None
    }
    pub fn wake_show(&self, _topmost: bool) {}
    pub fn sync_frame(
        &mut self,
        _snap: HitSnapshot,
        _editing: bool,
        _topmost: bool,
        _hide_fs: bool,
        user_hidden: bool,
        _dragging: bool,
    ) -> bool {
        user_hidden
    }
}
pub fn take_foreground_changed() -> bool {
    false
}
pub fn set_desktop_gaze_watch(_enabled: bool) {}

pub fn set_drawer_open_watch(_open: bool) {}
pub fn take_outside_drawer_dismiss() -> bool {
    false
}

pub fn take_drawer_escape() -> bool {
    false
}
pub fn last_external_foreground_hwnd() -> isize {
    0
}
pub fn set_pin_across_virtual_desktops(_enabled: bool) {}
pub fn set_top_paw_click_through(_enabled: bool) {}
pub fn notify_taskbar_created() {}
pub fn focus_process_window_by_title(_title: &str) -> bool {
    false
}
