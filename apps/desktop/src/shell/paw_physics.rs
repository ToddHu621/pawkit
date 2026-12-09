//! 百宝袋交互手势区分、多屏工作区定位、弹弓瞄准蓄力与弹射物理引擎：
//! - 严格区分：短按点击开合面板 / 立即拖动跨屏放置 / 长按 350ms 进入反向弹弓瞄准；
//! - 轨迹预览与真实飞行共用单步积分规则 `step_flight_euler`，确保预览线与实际首碰/吸顶位置一致；
//! - 顶部角部冲突时吸顶优先；支持底部贴边持续蓄力与飞行中途抓停接管。

mod flight;
mod gesture;

#[cfg(test)]
mod tests;

pub use flight::{
    compute_aim_launch_vector, predict_trajectory_points, predict_trajectory_with_taskbar,
    step_flight_euler, step_flight_euler_with_taskbar, FlightStepEvent, TaskbarFlightTarget,
};
pub use gesture::{
    step_horizontal_center_snap, AimOverlaySnapshot, CenterSnapFeedback, GestureOutcome,
    PawGestureState, PawPressKind, CENTER_APPROACH_RADIUS_PT, CENTER_SNAP_ENGAGE_PT,
    CENTER_SNAP_RELEASE_PT,
};

use crate::shell::native_stage::MonitorWorkArea;
use eframe::egui::Pos2;

#[cfg(test)]
use crate::config::PawAnchorMode;
#[cfg(test)]
use crate::shell::native_stage::{TaskbarDockSlot, TaskbarEdge, TaskbarGeometry};
#[cfg(test)]
use eframe::egui::Vec2;
#[cfg(test)]
use std::time::Instant;

pub const HOLD_AIM_SECS: f32 = 0.52;
pub const DRAG_THRESHOLD_PT: f32 = 7.5;
pub const SECONDARY_AIM_THRESHOLD_PT: f32 = 8.0;
pub const TOP_SNAP_MARGIN_PT: f32 = 52.0;
pub const TOP_UNSNAP_THRESHOLD_PT: f32 = 54.0;
pub const BOTTOM_SNAP_MARGIN_PT: f32 = 30.0;
pub const BOTTOM_UNSNAP_THRESHOLD_PT: f32 = 54.0;
pub const TASKBAR_IMPACT_TOLERANCE_PT: f32 = 36.0;
pub const CAT_RETURN_RADIUS_PT: f32 = 72.0;
pub const MAX_PULL_PT: f32 = 220.0;
pub const CANCEL_PULL_PT: f32 = 12.0;
pub const MAX_LAUNCH_SPEED_PT: f32 = 2250.0;
pub const MIN_LAUNCH_SPEED_PT: f32 = 420.0;
pub const GRAVITY_PT: f32 = 0.0;
pub const AIR_DRAG: f32 = 0.52;
pub const WALL_RESTITUTION: f32 = 0.84;
pub const STOP_SPEED_PT: f32 = 45.0;
pub const MAX_FLIGHT_SECS: f32 = 6.0;
pub const MAX_BOUNCES: u32 = 8;
pub const EDGE_CHARGE_FULL_SECS: f32 = 0.85;
pub const FLOATING_PAW_RADIUS_PT: f32 = 22.0;

#[derive(Clone, Copy, Debug)]
pub struct MonitorBoundsPt {
    pub monitor_index: usize,
    pub work_area: (i32, i32, i32, i32),
    pub ppp: f32,
    pub w_pt: f32,
    pub h_pt: f32,
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
    pub top_snap_y: f32,
    pub bottom_snap_y: f32,
}

impl MonitorBoundsPt {
    pub fn from_monitor(mon: MonitorWorkArea, paw_radius: f32) -> Self {
        let ppp = (mon.scale_factor_x100 as f32 / 100.0).clamp(0.5, 4.0);
        let w_pt = ((mon.work_area.2 - mon.work_area.0).max(80) as f32) / ppp;
        let h_pt = ((mon.work_area.3 - mon.work_area.1).max(80) as f32) / ppp;
        let r = paw_radius.clamp(14.0, (w_pt.min(h_pt) * 0.4).max(14.0));
        let top_snap_y = (r + TOP_SNAP_MARGIN_PT).min(h_pt * 0.32);
        let bottom_snap_y = (h_pt - r - BOTTOM_SNAP_MARGIN_PT).max(h_pt * 0.68);
        Self {
            monitor_index: mon.index,
            work_area: mon.work_area,
            ppp,
            w_pt,
            h_pt,
            min_x: r,
            max_x: (w_pt - r).max(r),
            min_y: r,
            max_y: (h_pt - r).max(r),
            top_snap_y,
            bottom_snap_y,
        }
    }

    pub fn px_to_local_pt(&self, px_x: i32, px_y: i32) -> Pos2 {
        Pos2::new(
            (px_x - self.work_area.0) as f32 / self.ppp,
            (px_y - self.work_area.1) as f32 / self.ppp,
        )
    }

    pub fn local_pt_to_px(&self, p: Pos2) -> (i32, i32) {
        (
            self.work_area.0 + (p.x * self.ppp).round() as i32,
            self.work_area.1 + (p.y * self.ppp).round() as i32,
        )
    }

    pub fn clamp_center(&self, p: Pos2) -> Pos2 {
        Pos2::new(p.x.clamp(self.min_x, self.max_x), p.y.clamp(self.min_y, self.max_y))
    }

    pub fn rel_pos_from_center(&self, p: Pos2) -> [f32; 2] {
        let rx = if self.w_pt > 1.0 {
            (p.x / self.w_pt).clamp(0.02, 0.98)
        } else {
            0.5
        };
        let ry = if self.h_pt > 1.0 {
            (p.y / self.h_pt).clamp(0.04, 0.96)
        } else {
            0.5
        };
        [rx, ry]
    }

    pub fn center_from_rel(&self, rel: [f32; 2]) -> Pos2 {
        self.clamp_center(Pos2::new(rel[0] * self.w_pt, rel[1] * self.h_pt))
    }
}

pub fn monitor_for_screen_px(monitors: &[MonitorWorkArea], px_x: i32, px_y: i32) -> MonitorWorkArea {
    if let Some(&exact) = monitors.iter().find(|m| {
        px_x >= m.work_area.0
            && px_x < m.work_area.2
            && px_y >= m.work_area.1
            && px_y < m.work_area.3
    }) {
        return exact;
    }
    monitors
        .iter()
        .copied()
        .min_by_key(|m| {
            let cx = px_x.clamp(m.work_area.0, m.work_area.2.max(m.work_area.0));
            let cy = px_y.clamp(m.work_area.1, m.work_area.3.max(m.work_area.1));
            let dx = (px_x - cx) as i64;
            let dy = (px_y - cy) as i64;
            dx * dx + dy * dy
        })
        .unwrap_or(MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        })
}
