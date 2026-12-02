//! 百宝袋交互手势区分、多屏工作区定位、弹弓瞄准蓄力与弹射物理引擎：
//! - 严格区分：短按点击开合面板 / 立即拖动跨屏放置 / 长按 350ms 进入反向弹弓瞄准；
//! - 轨迹预览与真实飞行共用单步积分规则 `step_flight_euler`，确保预览线与实际首碰/吸顶位置一致；
//! - 顶部角部冲突时吸顶优先；支持底部贴边持续蓄力与飞行中途抓停接管。

use crate::config::PawAnchorMode;
use crate::shell::native_stage::{
    resolve_taskbar_slot_for_impact, taskbar_belongs_to_monitor, MonitorWorkArea, TaskbarDockSlot,
    TaskbarEdge, TaskbarGeometry,
};
use eframe::egui::{Pos2, Vec2};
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

/// 弹弓飞行与轨迹预测期间可停靠的任务栏目标快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaskbarFlightTarget {
    pub geom: TaskbarGeometry,
    pub capsule_w_pt: f32,
    pub capsule_h_pt: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlightStepEvent {
    InFlight,
    BouncedLeft,
    BouncedRight,
    BouncedBottom,
    SnappedTop { ratio_x: u32 },
    SnappedTaskbar(TaskbarDockSlot),
    SettledFreeStay,
}

/// 单步推进弹射飞行物理，返回碰撞/吸顶/停驻事件；预览与实际运动共用同一积分方程。
pub fn step_flight_euler(
    pos: &mut Pos2,
    vel: &mut Vec2,
    bounds: MonitorBoundsPt,
    dt: f32,
    bounces: &mut u32,
    elapsed_secs: &mut f32,
) -> FlightStepEvent {
    step_flight_euler_with_taskbar(pos, vel, bounds, dt, bounces, elapsed_secs, None)
}

/// 单步推进弹射飞行物理（支持命中底部/顶部可用任务栏空白槽位直接嵌入，无空位时正常反弹）。
pub fn step_flight_euler_with_taskbar(
    pos: &mut Pos2,
    vel: &mut Vec2,
    bounds: MonitorBoundsPt,
    dt: f32,
    bounces: &mut u32,
    elapsed_secs: &mut f32,
    taskbar: Option<&TaskbarFlightTarget>,
) -> FlightStepEvent {
    let dt = dt.clamp(0.0, 0.035);
    if dt <= 0.0 {
        return FlightStepEvent::InFlight;
    }
    *elapsed_secs += dt;

    // 半隐式欧拉 + 温和阻力 + 温和重力，确保下界合理高度可单次命中顶栏
    let damp = (1.0 - AIR_DRAG * dt).max(0.0);
    vel.x *= damp;
    vel.y = vel.y * damp + GRAVITY_PT * dt;

    pos.x += vel.x * dt;
    pos.y += vel.y * dt;

    // 2.3 规则：角落同时碰到顶部与侧边时，顶部固定优先；若存在顶部可用任务栏槽位则优先嵌入任务栏
    if pos.y <= bounds.top_snap_y && (vel.y <= 120.0 || pos.y <= bounds.min_y + 6.0) {
        pos.x = pos.x.clamp(bounds.min_x, bounds.max_x);
        if vel.y < 0.0 {
            if let Some(target) = taskbar.filter(|t| t.geom.edge == TaskbarEdge::Top) {
                let impact_x_px =
                    bounds.work_area.0 + (pos.x * bounds.ppp).round() as i32;
                if let Some(slot) = resolve_taskbar_slot_for_impact(
                    &target.geom,
                    bounds.work_area,
                    impact_x_px,
                    target.capsule_w_pt,
                    target.capsule_h_pt,
                    TASKBAR_IMPACT_TOLERANCE_PT,
                ) {
                    pos.y = bounds.min_y + 4.0;
                    *vel = Vec2::ZERO;
                    return FlightStepEvent::SnappedTaskbar(slot);
                }
            }
        }
        pos.y = bounds.min_y + 4.0;
        let rx = if bounds.w_pt > 1.0 {
            ((pos.x / bounds.w_pt).clamp(0.03, 0.97) * 10_000.0).round() as u32
        } else {
            5000
        };
        *vel = Vec2::ZERO;
        return FlightStepEvent::SnappedTop { ratio_x: rx };
    }

    let mut bounced_event = None;
    if pos.x <= bounds.min_x {
        pos.x = bounds.min_x;
        if vel.x < 0.0 {
            vel.x = -vel.x * WALL_RESTITUTION;
            bounced_event = Some(FlightStepEvent::BouncedLeft);
        }
    } else if pos.x >= bounds.max_x {
        pos.x = bounds.max_x;
        if vel.x > 0.0 {
            vel.x = -vel.x * WALL_RESTITUTION;
            bounced_event = Some(FlightStepEvent::BouncedRight);
        }
    }

    if pos.y >= bounds.max_y {
        pos.y = bounds.max_y;
        if vel.y > 0.0 {
            if let Some(target) = taskbar.filter(|t| t.geom.edge == TaskbarEdge::Bottom) {
                let impact_x_px =
                    bounds.work_area.0 + (pos.x * bounds.ppp).round() as i32;
                if let Some(slot) = resolve_taskbar_slot_for_impact(
                    &target.geom,
                    bounds.work_area,
                    impact_x_px,
                    target.capsule_w_pt,
                    target.capsule_h_pt,
                    TASKBAR_IMPACT_TOLERANCE_PT,
                ) {
                    pos.x = pos.x.clamp(bounds.min_x, bounds.max_x);
                    *vel = Vec2::ZERO;
                    return FlightStepEvent::SnappedTaskbar(slot);
                }
            }
            vel.y = -vel.y * WALL_RESTITUTION;
            vel.x *= 0.88;
            bounced_event = Some(FlightStepEvent::BouncedBottom);
        }
    }

    if let Some(ev) = bounced_event {
        *bounces = bounces.saturating_add(1);
        if vel.length() < STOP_SPEED_PT * 1.4 || *bounces >= MAX_BOUNCES {
            *pos = bounds.clamp_center(*pos);
            *vel = Vec2::ZERO;
            return FlightStepEvent::SettledFreeStay;
        }
        return ev;
    }

    if *elapsed_secs >= MAX_FLIGHT_SECS || vel.length() < STOP_SPEED_PT {
        *pos = bounds.clamp_center(*pos);
        *vel = Vec2::ZERO;
        return FlightStepEvent::SettledFreeStay;
    }

    FlightStepEvent::InFlight
}

/// 根据当前瞄准状态计算释放起点、初速度与力度百分比（0.0 = 取消发射）。
pub fn compute_aim_launch_vector(
    anchor_pt: Pos2,
    pull_pt: Pos2,
    bounds: MonitorBoundsPt,
    edge_hold_secs: f32,
) -> Option<(Vec2, f32)> {
    let raw_back = anchor_pt - pull_pt; // 从拉伸点指向锚点的反方向
    let dist = raw_back.length();
    if dist < CANCEL_PULL_PT {
        return None;
    }
    let dir = raw_back / dist;
    let clamped_dist = dist.min(MAX_PULL_PT);
    let mut power = (clamped_dist / MAX_PULL_PT).clamp(0.0, 1.0);

    // 靠近工作区下/上边缘时，继续抵住边缘长按可平稳蓄力到满格，确保边缘起手也能跨屏直达顶栏或任务栏
    let near_bottom = pull_pt.y >= bounds.max_y - 6.0 || anchor_pt.y >= bounds.max_y - 42.0;
    let near_top = pull_pt.y <= bounds.min_y + 6.0 || anchor_pt.y <= bounds.min_y + 42.0;
    if (near_bottom && dir.y < -0.15) || (near_top && dir.y > 0.15) {
        let edge_bonus = (edge_hold_secs / EDGE_CHARGE_FULL_SECS).clamp(0.0, 1.0);
        power = power.max(edge_bonus);
    }

    let speed = MIN_LAUNCH_SPEED_PT + (MAX_LAUNCH_SPEED_PT - MIN_LAUNCH_SPEED_PT) * power;
    Some((dir * speed, power))
}

/// 基于与真实运动一致的 `step_flight_euler` 生成抛物线预测点列（直达首个碰撞点或吸顶终点）。
pub fn predict_trajectory_points(
    start_pos: Pos2,
    initial_vel: Vec2,
    bounds: MonitorBoundsPt,
    max_points: usize,
) -> Vec<Pos2> {
    predict_trajectory_with_taskbar(start_pos, initial_vel, bounds, max_points, None).0
}

/// 基于 `step_flight_euler_with_taskbar` 生成预测轨迹点列，并在直达或单次侧壁反弹命中任务栏空位时返回预览槽位。
pub fn predict_trajectory_with_taskbar(
    start_pos: Pos2,
    initial_vel: Vec2,
    bounds: MonitorBoundsPt,
    max_points: usize,
    taskbar: Option<&TaskbarFlightTarget>,
) -> (Vec<Pos2>, Option<TaskbarDockSlot>) {
    let mut pts = Vec::with_capacity(max_points);
    let mut pos = start_pos;
    let mut vel = initial_vel;
    let mut bounces = 0u32;
    let mut elapsed = 0.0f32;
    pts.push(pos);
    let sub_dt = 1.0 / 60.0;
    let max_ticks = if taskbar.is_some() { 240 } else { 120 };
    let mut ticks = 0usize;
    while ticks < max_ticks {
        if taskbar.is_none() && pts.len() >= max_points {
            break;
        }
        ticks += 1;
        let ev = step_flight_euler_with_taskbar(
            &mut pos,
            &mut vel,
            bounds,
            sub_dt,
            &mut bounces,
            &mut elapsed,
            taskbar,
        );
        if (ticks % 2 == 0 || !matches!(ev, FlightStepEvent::InFlight)) && pts.len() < max_points {
            pts.push(pos);
        }
        match ev {
            FlightStepEvent::InFlight => {}
            FlightStepEvent::SnappedTaskbar(slot) => {
                if pts.last().copied() != Some(pos) {
                    if pts.len() < max_points {
                        pts.push(pos);
                    } else if let Some(last) = pts.last_mut() {
                        *last = pos;
                    }
                }
                return (pts, Some(slot));
            }
            FlightStepEvent::BouncedLeft | FlightStepEvent::BouncedRight
                if taskbar.is_some() && bounces == 1 =>
            {
                // 单次侧壁反弹后若直接进入任务栏空位，预览一并延展至槽位，否则保持首碰短线
                let mut bank_pts = Vec::new();
                let mut bank_slot = None;
                while ticks < max_ticks {
                    ticks += 1;
                    let bev = step_flight_euler_with_taskbar(
                        &mut pos,
                        &mut vel,
                        bounds,
                        sub_dt,
                        &mut bounces,
                        &mut elapsed,
                        taskbar,
                    );
                    if ticks % 2 == 0 || !matches!(bev, FlightStepEvent::InFlight) {
                        bank_pts.push(pos);
                    }
                    match bev {
                        FlightStepEvent::InFlight => {}
                        FlightStepEvent::SnappedTaskbar(slot) => {
                            bank_slot = Some(slot);
                            break;
                        }
                        _ => break,
                    }
                }
                if let Some(slot) = bank_slot {
                    let rem = max_points.saturating_sub(pts.len());
                    if rem > 0 && !bank_pts.is_empty() {
                        if bank_pts.len() <= rem {
                            pts.extend(bank_pts);
                        } else {
                            let step = (bank_pts.len() as f32 / rem as f32).max(1.0);
                            for idx in 0..rem.saturating_sub(1) {
                                let src = ((idx as f32 * step).floor() as usize)
                                    .min(bank_pts.len() - 1);
                                pts.push(bank_pts[src]);
                            }
                            if let Some(&last_bank) = bank_pts.last() {
                                pts.push(last_bank);
                            }
                        }
                    } else if let (Some(last), Some(&last_bank)) = (pts.last_mut(), bank_pts.last())
                    {
                        *last = last_bank;
                    }
                    return (pts, Some(slot));
                }
                break;
            }
            _ => break,
        }
    }
    (pts, None)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PawPressKind {
    Primary,
    Secondary,
}

#[derive(Clone, Debug)]
pub enum PawGestureState {
    Idle,
    Pending {
        press_px: (i32, i32),
        pressed_at: Instant,
        paw_center_px: (i32, i32),
        start_mode: PawAnchorMode,
        start_monitor: MonitorWorkArea,
    },
    PendingSecondary {
        press_px: (i32, i32),
        paw_center_px: (i32, i32),
        start_mode: PawAnchorMode,
        start_monitor: MonitorWorkArea,
    },
    Dragging {
        grab_offset_pt: Vec2,
        current_monitor: MonitorWorkArea,
        current_local_pt: Pos2,
        start_mode: PawAnchorMode,
        started_near_top: bool,
        started_near_bottom: bool,
        can_snap_bottom: bool,
    },
    Aiming {
        locked_monitor: MonitorWorkArea,
        bounds: MonitorBoundsPt,
        anchor_pt: Pos2,
        pull_pt: Pos2,
        started_at: Instant,
        edge_hold_secs: f32,
        return_mode_on_cancel: PawAnchorMode,
        taskbar_target: Option<TaskbarFlightTarget>,
    },
    Flying {
        locked_monitor: MonitorWorkArea,
        bounds: MonitorBoundsPt,
        pos_pt: Pos2,
        vel_pt_s: Vec2,
        bounces: u32,
        elapsed_secs: f32,
        spin_angle: f32,
        angular_vel: f32,
        taskbar_target: Option<TaskbarFlightTarget>,
    },
}

impl Default for PawGestureState {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Clone, Debug)]
pub struct AimOverlaySnapshot {
    pub monitor: MonitorWorkArea,
    pub ppp: f32,
    pub anchor_pt: Pos2,
    pub pull_pt: Pos2,
    pub power_pct: Option<u32>,
    pub trajectory_pts: Vec<Pos2>,
    pub canceled_zone: bool,
    pub taskbar_dock_preview: Option<TaskbarDockSlot>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GestureOutcome {
    None,
    ClickedTogglePanel,
    ClickedContextMenu,
    EnteredDrag,
    EnteredAiming,
    Launched,
    CanceledAim {
        restore_mode: PawAnchorMode,
        monitor_index: usize,
        rel_pos: [f32; 2],
    },
    Settled {
        mode: PawAnchorMode,
        monitor_index: usize,
        top_x: f32,
        rel_pos: [f32; 2],
        taskbar_use_alt_band: bool,
    },
}

/// 判断当前显示器在拖动到底边时是否允许磁吸嵌入任务栏：
/// - 若已探测到当前显示器的任务栏目标：要求其位于底边、非自动隐藏且归属该显示器（同时支持主屏与副屏）；
/// - 若未传入任务栏目标（旧版 `tick()` 调用或副屏未启用任务栏）：仅主屏允许回退吸附。
#[inline]
fn monitor_can_snap_bottom(
    mon: MonitorWorkArea,
    taskbar_target: Option<&TaskbarFlightTarget>,
) -> bool {
    match taskbar_target {
        Some(t) => {
            t.geom.edge == TaskbarEdge::Bottom
                && !t.geom.auto_hide
                && taskbar_belongs_to_monitor(&t.geom, mon.work_area)
        }
        None => mon.primary,
    }
}

impl PawGestureState {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn is_active_floating(&self) -> bool {
        matches!(
            self,
            Self::Dragging { .. } | Self::Aiming { .. } | Self::Flying { .. }
        )
    }

    /// A paw strike starts an ordinary, grabbable flight, without a new player launch event.
    pub fn swat(&mut self, monitor: MonitorWorkArea, center_px: (i32, i32), angle: f32) -> bool {
        if !self.is_idle() { return false; }
        let bounds = MonitorBoundsPt::from_monitor(monitor, FLOATING_PAW_RADIUS_PT);
        let center = bounds.clamp_center(bounds.px_to_local_pt(center_px.0, center_px.1));
        let (sin, cos) = angle.sin_cos();
        let mut velocity = Vec2::new(cos, sin) * 740.0;
        // A swat close to a screen edge sends the toy back into reach.
        if (center.x < bounds.min_x + 36.0 && velocity.x < 0.0)
            || (center.x > bounds.max_x - 36.0 && velocity.x > 0.0) { velocity.x = -velocity.x; }
        if (center.y < bounds.top_snap_y + 25.0 && velocity.y < 0.0)
            || (center.y > bounds.max_y - 36.0 && velocity.y > 0.0) { velocity.y = -velocity.y; }
        *self = Self::Flying {
            locked_monitor: monitor, bounds, pos_pt: center, vel_pt_s: velocity,
            bounces: 0, elapsed_secs: 0.0, spin_angle: 0.0,
            angular_vel: if velocity.x < 0.0 { -22.0 } else { 22.0 }, taskbar_target: None,
        };
        true
    }

    pub fn is_aiming(&self) -> bool {
        matches!(self, Self::Aiming { .. })
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self, Self::Dragging { .. })
    }

    pub fn is_flying(&self) -> bool {
        matches!(self, Self::Flying { .. })
    }

    pub fn sphere_spin_rad(&self) -> f32 {
        match self {
            Self::Flying { spin_angle, .. } => *spin_angle,
            _ => 0.0,
        }
    }

    pub fn pending_charge_ratio(&self, now: Instant) -> Option<f32> {
        let Self::Pending {
            pressed_at,
            start_mode,
            ..
        } = self
        else {
            return None;
        };
        if start_mode.is_docked() {
            return None;
        }
        let elapsed = now.saturating_duration_since(*pressed_at).as_secs_f32();
        if elapsed < 0.05 {
            return None;
        }
        Some(((elapsed - 0.05) / (HOLD_AIM_SECS - 0.05).max(0.05)).clamp(0.0, 1.0))
    }

    pub fn is_snapping_to_taskbar(
        &self,
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
    ) -> bool {
        let Self::Dragging {
            current_monitor,
            current_local_pt,
            started_near_top,
            started_near_bottom,
            can_snap_bottom,
            ..
        } = self
        else {
            return false;
        };
        if *started_near_top || self.is_dragging_near_cat(cat_center_px, cat_visible) {
            return false;
        }
        let b = MonitorBoundsPt::from_monitor(*current_monitor, FLOATING_PAW_RADIUS_PT);
        *started_near_bottom || (*can_snap_bottom && current_local_pt.y >= b.bottom_snap_y)
    }

    pub fn drag_status_hint(
        &self,
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
    ) -> Option<&'static str> {
        let Self::Dragging {
            current_monitor,
            current_local_pt,
            started_near_top,
            started_near_bottom,
            can_snap_bottom,
            ..
        } = self
        else {
            return None;
        };
        let b = MonitorBoundsPt::from_monitor(*current_monitor, FLOATING_PAW_RADIUS_PT);
        let center_px = b.local_pt_to_px(*current_local_pt);
        let near_cat = cat_visible
            && cat_center_px.is_some_and(|cat_px| {
                let dx = (center_px.0 - cat_px.0) as f32 / b.ppp;
                let dy = (center_px.1 - cat_px.1) as f32 / b.ppp;
                (dx * dx + dy * dy).sqrt() <= CAT_RETURN_RADIUS_PT
            });
        if near_cat {
            Some("松手回到进宝身边")
        } else if *started_near_top {
            Some("沿顶边固定 · 向下拖出脱离")
        } else if *started_near_bottom {
            Some("嵌入任务栏 · 向上拖出脱离")
        } else if current_local_pt.y <= b.top_snap_y {
            Some("松手固定到屏幕顶部")
        } else if *can_snap_bottom && current_local_pt.y >= b.bottom_snap_y {
            Some("松手嵌入任务栏")
        } else {
            None
        }
    }

    /// 返回当前球体与停靠信息条之间的连续视觉形态权重（`1.0` = 完整停靠条，`0.0` = 独立 3D 猫爪球）。
    /// - 沿顶边或任务栏横向拖动时保持 `1.0`（信息条顺滑平移，不突兀缩成小球）；
    /// - 从顶部向下拉离或从任务栏向上拉离期间按弹性进度 `1.0 -> 0.0` 平滑收拢为球体；
    /// - 从桌面拖入顶部或底部任务栏磁吸带时直接展开为 `1.0` 停靠预览，直觉感知吸顶/入栏。
    pub fn top_capsule_morph_t(&self, base_is_top_fixed: bool) -> f32 {
        match self {
            Self::Idle | Self::Pending { .. } | Self::PendingSecondary { .. } => {
                if base_is_top_fixed {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Dragging {
                current_monitor,
                current_local_pt,
                started_near_top,
                started_near_bottom,
                can_snap_bottom,
                ..
            } => {
                let b = MonitorBoundsPt::from_monitor(*current_monitor, FLOATING_PAW_RADIUS_PT);
                if *started_near_top {
                    let pull_down = (current_local_pt.y - (b.min_y + 2.0)).max(0.0);
                    if pull_down <= 5.0 {
                        1.0
                    } else {
                        (1.0 - ((pull_down - 5.0) / 10.0).clamp(0.0, 1.0)).clamp(0.0, 1.0)
                    }
                } else if *started_near_bottom {
                    let pull_up = ((b.max_y - 2.0) - current_local_pt.y).max(0.0);
                    if pull_up <= 5.0 {
                        1.0
                    } else {
                        (1.0 - ((pull_up - 5.0) / 10.0).clamp(0.0, 1.0)).clamp(0.0, 1.0)
                    }
                } else if current_local_pt.y <= b.top_snap_y {
                    1.0
                } else if *can_snap_bottom && current_local_pt.y >= b.bottom_snap_y {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Aiming { .. } | Self::Flying { .. } => 0.0,
        }
    }

    pub fn is_dragging_near_cat(
        &self,
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
    ) -> bool {
        let Self::Dragging {
            current_monitor,
            current_local_pt,
            ..
        } = self
        else {
            return false;
        };
        if !cat_visible {
            return false;
        }
        let b = MonitorBoundsPt::from_monitor(*current_monitor, FLOATING_PAW_RADIUS_PT);
        let center_px = b.local_pt_to_px(*current_local_pt);
        cat_center_px.is_some_and(|cat_px| {
            let dx = (center_px.0 - cat_px.0) as f32 / b.ppp;
            let dy = (center_px.1 - cat_px.1) as f32 / b.ppp;
            (dx * dx + dy * dy).sqrt() <= CAT_RETURN_RADIUS_PT
        })
    }

    pub fn active_screen_center_px(&self) -> Option<(i32, i32, MonitorWorkArea)> {
        match self {
            Self::Dragging {
                current_monitor,
                current_local_pt,
                ..
            } => {
                let b = MonitorBoundsPt::from_monitor(*current_monitor, FLOATING_PAW_RADIUS_PT);
                let (px, py) = b.local_pt_to_px(*current_local_pt);
                Some((px, py, *current_monitor))
            }
            Self::Aiming {
                locked_monitor,
                bounds,
                pull_pt,
                ..
            } => {
                // 百宝球与拉线可无长度上限跟随光标拉到工作区任意位置
                let vis_pt = bounds.clamp_center(*pull_pt);
                let (px, py) = bounds.local_pt_to_px(vis_pt);
                Some((px, py, *locked_monitor))
            }
            Self::Flying {
                locked_monitor,
                bounds,
                pos_pt,
                ..
            } => {
                let (px, py) = bounds.local_pt_to_px(*pos_pt);
                Some((px, py, *locked_monitor))
            }
            _ => None,
        }
    }

    pub fn aim_overlay_snapshot(&self) -> Option<AimOverlaySnapshot> {
        let Self::Aiming {
            locked_monitor,
            bounds,
            anchor_pt,
            pull_pt,
            edge_hold_secs,
            taskbar_target,
            ..
        } = self
        else {
            return None;
        };
        let launch = compute_aim_launch_vector(*anchor_pt, *pull_pt, *bounds, *edge_hold_secs);
        let start_vis = bounds.clamp_center(*pull_pt);
        let (power_pct, trajectory_pts, taskbar_dock_preview, canceled_zone) = match launch {
            Some((vel, pwr)) => {
                let (pts, dock_slot) = predict_trajectory_with_taskbar(
                    start_vis,
                    vel,
                    *bounds,
                    54,
                    taskbar_target.as_ref(),
                );
                (
                    Some((pwr * 100.0).round() as u32),
                    pts,
                    dock_slot,
                    false,
                )
            }
            None => (None, Vec::new(), None, true),
        };
        let _ = MAX_PULL_PT;
        Some(AimOverlaySnapshot {
            monitor: *locked_monitor,
            ppp: bounds.ppp,
            anchor_pt: *anchor_pt,
            pull_pt: start_vis,
            power_pct,
            trajectory_pts,
            canceled_zone,
            taskbar_dock_preview,
        })
    }

    /// 按下百宝袋时启动手势追踪；若正在飞行中被点按，立即抓停接管并进入 `Dragging`。
    pub fn begin_press(
        &mut self,
        cursor_px: (i32, i32),
        paw_center_px: (i32, i32),
        mode: PawAnchorMode,
        monitor: MonitorWorkArea,
        now: Instant,
    ) -> GestureOutcome {
        self.begin_press_button(
            cursor_px,
            paw_center_px,
            mode,
            monitor,
            PawPressKind::Primary,
            now,
        )
    }

    pub fn begin_press_button(
        &mut self,
        cursor_px: (i32, i32),
        paw_center_px: (i32, i32),
        mode: PawAnchorMode,
        monitor: MonitorWorkArea,
        button: PawPressKind,
        now: Instant,
    ) -> GestureOutcome {
        if let Self::Flying { taskbar_target, .. } = self {
            let can_snap_bottom = monitor_can_snap_bottom(monitor, taskbar_target.as_ref());
            let b = MonitorBoundsPt::from_monitor(monitor, FLOATING_PAW_RADIUS_PT);
            let cur_local = b.px_to_local_pt(cursor_px.0, cursor_px.1);
            let paw_local = b.px_to_local_pt(paw_center_px.0, paw_center_px.1);
            *self = Self::Dragging {
                grab_offset_pt: paw_local - cur_local,
                current_monitor: monitor,
                current_local_pt: b.clamp_center(paw_local),
                start_mode: PawAnchorMode::FreeStay,
                started_near_top: false,
                started_near_bottom: false,
                can_snap_bottom,
            };
            return GestureOutcome::EnteredDrag;
        }
        *self = match button {
            PawPressKind::Primary => Self::Pending {
                press_px: cursor_px,
                pressed_at: now,
                paw_center_px,
                start_mode: mode,
                start_monitor: monitor,
            },
            PawPressKind::Secondary => Self::PendingSecondary {
                press_px: cursor_px,
                paw_center_px,
                start_mode: mode,
                start_monitor: monitor,
            },
        };
        GestureOutcome::None
    }

    pub fn cancel_safely(&mut self, monitors: &[MonitorWorkArea]) -> GestureOutcome {
        match std::mem::replace(self, Self::Idle) {
            Self::Aiming {
                locked_monitor,
                bounds,
                anchor_pt,
                return_mode_on_cancel,
                ..
            } => {
                let rel = bounds.rel_pos_from_center(anchor_pt);
                GestureOutcome::CanceledAim {
                    restore_mode: return_mode_on_cancel,
                    monitor_index: locked_monitor.index,
                    rel_pos: rel,
                }
            }
            Self::Flying {
                locked_monitor,
                bounds,
                pos_pt,
                ..
            } => {
                let clamped = bounds.clamp_center(pos_pt);
                let rel = bounds.rel_pos_from_center(clamped);
                let mode = if clamped.y <= bounds.top_snap_y {
                    PawAnchorMode::TopFixed
                } else {
                    PawAnchorMode::FreeStay
                };
                GestureOutcome::Settled {
                    mode,
                    monitor_index: locked_monitor.index,
                    top_x: rel[0].clamp(0.03, 0.97),
                    rel_pos: rel,
                    taskbar_use_alt_band: false,
                }
            }
            Self::Dragging {
                current_monitor,
                current_local_pt,
                ..
            } => {
                let prev_b = MonitorBoundsPt::from_monitor(current_monitor, FLOATING_PAW_RADIUS_PT);
                let prev_px = prev_b.local_pt_to_px(current_local_pt);
                let m = monitor_for_screen_px(monitors, prev_px.0, prev_px.1);
                let b = MonitorBoundsPt::from_monitor(m, FLOATING_PAW_RADIUS_PT);
                let c = b.clamp_center(b.px_to_local_pt(prev_px.0, prev_px.1));
                let rel = b.rel_pos_from_center(c);
                GestureOutcome::Settled {
                    mode: PawAnchorMode::FreeStay,
                    monitor_index: m.index,
                    top_x: rel[0].clamp(0.03, 0.97),
                    rel_pos: rel,
                    taskbar_use_alt_band: false,
                }
            }
            _ => GestureOutcome::None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        now: Instant,
        dt: f32,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        esc_pressed: bool,
        monitors: &[MonitorWorkArea],
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
    ) -> GestureOutcome {
        self.tick_buttons_with_taskbar(
            now,
            dt,
            cursor_px,
            primary_down,
            false,
            esc_pressed,
            monitors,
            cat_center_px,
            cat_visible,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick_buttons(
        &mut self,
        now: Instant,
        dt: f32,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        secondary_down: bool,
        esc_pressed: bool,
        monitors: &[MonitorWorkArea],
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
    ) -> GestureOutcome {
        self.tick_buttons_with_taskbar(
            now,
            dt,
            cursor_px,
            primary_down,
            secondary_down,
            esc_pressed,
            monitors,
            cat_center_px,
            cat_visible,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick_buttons_with_taskbar(
        &mut self,
        now: Instant,
        dt: f32,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        secondary_down: bool,
        esc_pressed: bool,
        monitors: &[MonitorWorkArea],
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
        taskbar_target: Option<TaskbarFlightTarget>,
    ) -> GestureOutcome {
        if esc_pressed && !matches!(self, Self::Idle) {
            return self.cancel_safely(monitors);
        }

        match self {
            Self::Idle => GestureOutcome::None,

            Self::Pending {
                press_px,
                pressed_at,
                paw_center_px,
                start_mode,
                start_monitor,
            } => {
                let elapsed = now.saturating_duration_since(*pressed_at).as_secs_f32();
                let start_ppp = (*start_monitor).scale_factor_x100 as f32 / 100.0;
                let moved_pt = cursor_px
                    .map(|c| {
                        let dx = (c.0 - press_px.0) as f32 / start_ppp.max(0.5);
                        let dy = (c.1 - press_px.1) as f32 / start_ppp.max(0.5);
                        (dx * dx + dy * dy).sqrt()
                    })
                    .unwrap_or(0.0);

                if !primary_down {
                    *self = Self::Idle;
                    return if moved_pt < DRAG_THRESHOLD_PT && elapsed < HOLD_AIM_SECS {
                        GestureOutcome::ClickedTogglePanel
                    } else {
                        GestureOutcome::None
                    };
                }

                if moved_pt >= DRAG_THRESHOLD_PT {
                    let cur_px = cursor_px.unwrap_or(*press_px);
                    let mon = monitor_for_screen_px(monitors, cur_px.0, cur_px.1);
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let cur_local = b.px_to_local_pt(cur_px.0, cur_px.1);
                    let paw_local = b.px_to_local_pt(paw_center_px.0, paw_center_px.1);
                    let press_local = b.px_to_local_pt(press_px.0, press_px.1);
                    let mode_copy = *start_mode;
                    let grab = paw_local - press_local;
                    let mut clamped = b.clamp_center(cur_local + grab);
                    let near_top = mode_copy == PawAnchorMode::TopFixed;
                    let near_bottom = mode_copy == PawAnchorMode::Taskbar;
                    let mon_can_snap_bottom = monitor_can_snap_bottom(mon, taskbar_target.as_ref());
                    if near_top || (!near_bottom && clamped.y <= b.top_snap_y) {
                        clamped.y = (b.min_y + 4.0).min(b.max_y);
                    } else if near_bottom || (mon_can_snap_bottom && clamped.y >= b.bottom_snap_y) {
                        clamped.y = (b.max_y - 2.0).max(b.min_y);
                    }
                    *self = Self::Dragging {
                        grab_offset_pt: grab,
                        current_monitor: mon,
                        current_local_pt: clamped,
                        start_mode: mode_copy,
                        started_near_top: near_top,
                        started_near_bottom: near_bottom,
                        can_snap_bottom: mon_can_snap_bottom,
                    };
                    return GestureOutcome::EnteredDrag;
                }

                if elapsed >= HOLD_AIM_SECS {
                    // 2.2：边缘停靠下长按不直接往屏幕外射，需先拖离边缘后再瞄准
                    if start_mode.is_docked() {
                        return GestureOutcome::None;
                    }
                    let mon = *start_monitor;
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let anchor_pt = b.clamp_center(b.px_to_local_pt(paw_center_px.0, paw_center_px.1));
                    let pull_pt = cursor_px
                        .map(|c| b.clamp_center(b.px_to_local_pt(c.0, c.1)))
                        .unwrap_or(anchor_pt);
                    let mode_copy = *start_mode;
                    *self = Self::Aiming {
                        locked_monitor: mon,
                        bounds: b,
                        anchor_pt,
                        pull_pt,
                        started_at: now,
                        edge_hold_secs: 0.0,
                        return_mode_on_cancel: mode_copy,
                        taskbar_target,
                    };
                    return GestureOutcome::EnteredAiming;
                }

                GestureOutcome::None
            }

            Self::PendingSecondary {
                press_px,
                paw_center_px,
                start_mode,
                start_monitor,
            } => {
                let start_ppp = (*start_monitor).scale_factor_x100 as f32 / 100.0;
                let moved_pt = cursor_px
                    .map(|c| {
                        let dx = (c.0 - press_px.0) as f32 / start_ppp.max(0.5);
                        let dy = (c.1 - press_px.1) as f32 / start_ppp.max(0.5);
                        (dx * dx + dy * dy).sqrt()
                    })
                    .unwrap_or(0.0);

                if !secondary_down {
                    *self = Self::Idle;
                    return if moved_pt < SECONDARY_AIM_THRESHOLD_PT {
                        GestureOutcome::ClickedContextMenu
                    } else {
                        GestureOutcome::None
                    };
                }

                if moved_pt >= SECONDARY_AIM_THRESHOLD_PT {
                    if start_mode.is_docked() {
                        // 从停靠边缘右键拉离：顺滑脱离边缘进入拖动以便自由停驻
                        let cur_px = cursor_px.unwrap_or(*press_px);
                        let mon = monitor_for_screen_px(monitors, cur_px.0, cur_px.1);
                        let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                        let cur_local = b.px_to_local_pt(cur_px.0, cur_px.1);
                        let paw_local = b.px_to_local_pt(paw_center_px.0, paw_center_px.1);
                        let press_local = b.px_to_local_pt(press_px.0, press_px.1);
                        let grab = paw_local - press_local;
                        let mode_copy = *start_mode;
                        let mon_can_snap_bottom =
                            monitor_can_snap_bottom(mon, taskbar_target.as_ref());
                        *self = Self::Dragging {
                            grab_offset_pt: grab,
                            current_monitor: mon,
                            current_local_pt: b.clamp_center(cur_local + grab),
                            start_mode: mode_copy,
                            started_near_top: mode_copy == PawAnchorMode::TopFixed,
                            started_near_bottom: mode_copy == PawAnchorMode::Taskbar,
                            can_snap_bottom: mon_can_snap_bottom,
                        };
                        return GestureOutcome::EnteredDrag;
                    }
                    let mon = *start_monitor;
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let anchor_pt = b.clamp_center(b.px_to_local_pt(paw_center_px.0, paw_center_px.1));
                    let pull_pt = cursor_px
                        .map(|c| b.clamp_center(b.px_to_local_pt(c.0, c.1)))
                        .unwrap_or(anchor_pt);
                    let mode_copy = *start_mode;
                    *self = Self::Aiming {
                        locked_monitor: mon,
                        bounds: b,
                        anchor_pt,
                        pull_pt,
                        started_at: now,
                        edge_hold_secs: 0.0,
                        return_mode_on_cancel: mode_copy,
                        taskbar_target,
                    };
                    return GestureOutcome::EnteredAiming;
                }

                GestureOutcome::None
            }

            Self::Dragging {
                grab_offset_pt,
                current_monitor,
                current_local_pt,
                started_near_top,
                started_near_bottom,
                can_snap_bottom,
                ..
            } => {
                if let Some(cur_px) = cursor_px {
                    let mon = monitor_for_screen_px(monitors, cur_px.0, cur_px.1);
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let local_cursor = b.px_to_local_pt(cur_px.0, cur_px.1);
                    let raw_center = local_cursor + *grab_offset_pt;
                    *current_monitor = mon;
                    let mon_can_snap_bottom =
                        monitor_can_snap_bottom(mon, taskbar_target.as_ref());
                    *can_snap_bottom = mon_can_snap_bottom;
                    let mut clamped = b.clamp_center(raw_center);
                    let preview_px = b.local_pt_to_px(clamped);
                    let near_cat = cat_visible
                        && cat_center_px.is_some_and(|cat_px| {
                            let dx = (preview_px.0 - cat_px.0) as f32 / b.ppp;
                            let dy = (preview_px.1 - cat_px.1) as f32 / b.ppp;
                            (dx * dx + dy * dy).sqrt() <= CAT_RETURN_RADIUS_PT
                        });
                    if *started_near_top {
                        let pull_down = (raw_center.y - b.min_y).max(0.0);
                        if pull_down > TOP_UNSNAP_THRESHOLD_PT {
                            *started_near_top = false;
                            *grab_offset_pt = Vec2::new(grab_offset_pt.x * 0.18, 0.0);
                            clamped = b.clamp_center(local_cursor + *grab_offset_pt);
                        } else if pull_down <= 22.0 {
                            clamped.y = (b.min_y + 2.0).min(b.max_y);
                        } else {
                            let t = ((pull_down - 22.0) / (TOP_UNSNAP_THRESHOLD_PT - 22.0).max(8.0))
                                .clamp(0.0, 1.0);
                            clamped.y =
                                (b.min_y + 2.0 + (pull_down - 22.0) * (0.38 + 0.62 * t)).min(b.max_y);
                            grab_offset_pt.x *= 1.0 - 0.16 * t;
                            clamped.x = (local_cursor.x + grab_offset_pt.x).clamp(b.min_x, b.max_x);
                        }
                    } else if *started_near_bottom {
                        let pull_up = (b.max_y - raw_center.y).max(0.0);
                        if pull_up > BOTTOM_UNSNAP_THRESHOLD_PT {
                            *started_near_bottom = false;
                            *grab_offset_pt = Vec2::new(grab_offset_pt.x * 0.18, 0.0);
                            clamped = b.clamp_center(local_cursor + *grab_offset_pt);
                        } else if pull_up <= 22.0 {
                            clamped.y = (b.max_y - 2.0).max(b.min_y);
                        } else {
                            let t = ((pull_up - 22.0)
                                / (BOTTOM_UNSNAP_THRESHOLD_PT - 22.0).max(8.0))
                            .clamp(0.0, 1.0);
                            clamped.y = (b.max_y - 2.0 - (pull_up - 22.0) * (0.38 + 0.62 * t))
                                .max(b.min_y);
                            grab_offset_pt.x *= 1.0 - 0.16 * t;
                            clamped.x = (local_cursor.x + grab_offset_pt.x).clamp(b.min_x, b.max_x);
                        }
                    } else if !near_cat && clamped.y <= b.top_snap_y {
                        clamped.y = (b.min_y + 2.0).min(b.max_y);
                    } else if !near_cat
                        && mon_can_snap_bottom
                        && (raw_center.y >= b.bottom_snap_y || local_cursor.y >= b.h_pt - 16.0)
                    {
                        clamped.y = (b.max_y - 2.0).max(b.min_y);
                    } else if grab_offset_pt.length() > 16.0 {
                        *grab_offset_pt *= 0.82;
                        clamped = b.clamp_center(local_cursor + *grab_offset_pt);
                    }
                    *current_local_pt = clamped;
                } else {
                    *can_snap_bottom =
                        monitor_can_snap_bottom(*current_monitor, taskbar_target.as_ref());
                }

                if !(primary_down || secondary_down) {
                    let mon = *current_monitor;
                    let mon_can_snap_bottom = *can_snap_bottom;
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let c = b.clamp_center(*current_local_pt);
                    let rel = b.rel_pos_from_center(c);
                    let center_px = b.local_pt_to_px(c);

                    let near_cat = cat_visible
                        && cat_center_px.is_some_and(|cat_px| {
                            let dx = (center_px.0 - cat_px.0) as f32 / b.ppp;
                            let dy = (center_px.1 - cat_px.1) as f32 / b.ppp;
                            (dx * dx + dy * dy).sqrt() <= CAT_RETURN_RADIUS_PT
                        });
                    let snap_top = if *started_near_top {
                        c.y <= b.min_y + TOP_UNSNAP_THRESHOLD_PT
                    } else {
                        c.y <= b.top_snap_y
                    };
                    let snap_bottom = if *started_near_bottom {
                        c.y >= b.max_y - BOTTOM_UNSNAP_THRESHOLD_PT
                    } else {
                        mon_can_snap_bottom && c.y >= b.bottom_snap_y
                    };

                    *self = Self::Idle;
                    let mode = if near_cat {
                        PawAnchorMode::BesideCat
                    } else if snap_top {
                        PawAnchorMode::TopFixed
                    } else if snap_bottom {
                        PawAnchorMode::Taskbar
                    } else {
                        PawAnchorMode::FreeStay
                    };
                    let mut top_x = rel[0].clamp(0.03, 0.97);
                    let mut taskbar_use_alt_band = false;
                    if mode == PawAnchorMode::Taskbar {
                        if let Some(target) = taskbar_target.as_ref() {
                            if let Some(slot) = resolve_taskbar_slot_for_impact(
                                &target.geom,
                                mon.work_area,
                                center_px.0,
                                target.capsule_w_pt,
                                target.capsule_h_pt,
                                TASKBAR_IMPACT_TOLERANCE_PT,
                            ) {
                                top_x = slot.dock_x_frac;
                                taskbar_use_alt_band = slot.is_alt_band;
                            }
                        }
                    }
                    return GestureOutcome::Settled {
                        mode,
                        monitor_index: mon.index,
                        top_x,
                        rel_pos: rel,
                        taskbar_use_alt_band,
                    };
                }

                GestureOutcome::None
            }

            Self::Aiming {
                locked_monitor,
                bounds,
                anchor_pt,
                pull_pt,
                edge_hold_secs,
                return_mode_on_cancel,
                taskbar_target: stored_target,
                ..
            } => {
                *stored_target = taskbar_target;
                if let Some(cur_px) = cursor_px {
                    // 瞄准锁定在起手所在显示器工作区，靠近底边/顶边均允许抵边蓄力
                    *pull_pt = bounds.clamp_center(bounds.px_to_local_pt(cur_px.0, cur_px.1));
                    let at_edge = pull_pt.y >= bounds.max_y - 6.0 || pull_pt.y <= bounds.min_y + 6.0;
                    if at_edge {
                        *edge_hold_secs = (*edge_hold_secs + dt).min(EDGE_CHARGE_FULL_SECS);
                    } else {
                        *edge_hold_secs = 0.0;
                    }
                }

                if !(primary_down || secondary_down) {
                    if let Some((vel, _)) =
                        compute_aim_launch_vector(*anchor_pt, *pull_pt, *bounds, *edge_hold_secs)
                    {
                        let start_pos = bounds.clamp_center(*pull_pt);
                        let spin_dir = if vel.x.abs() > 18.0 {
                            vel.x.signum()
                        } else if vel.y < 0.0 {
                            1.0
                        } else {
                            -1.0
                        };
                        let angular_vel =
                            spin_dir * (vel.length() / FLOATING_PAW_RADIUS_PT).clamp(6.0, 28.0);
                        let fly_target = taskbar_target.or(*stored_target);
                        *self = Self::Flying {
                            locked_monitor: *locked_monitor,
                            bounds: *bounds,
                            pos_pt: start_pos,
                            vel_pt_s: vel,
                            bounces: 0,
                            elapsed_secs: 0.0,
                            spin_angle: 0.0,
                            angular_vel,
                            taskbar_target: fly_target,
                        };
                        return GestureOutcome::Launched;
                    } else {
                        let rel = bounds.rel_pos_from_center(*anchor_pt);
                        let mon_idx = locked_monitor.index;
                        let restore = *return_mode_on_cancel;
                        *self = Self::Idle;
                        return GestureOutcome::CanceledAim {
                            restore_mode: restore,
                            monitor_index: mon_idx,
                            rel_pos: rel,
                        };
                    }
                }

                GestureOutcome::None
            }

            Self::Flying {
                locked_monitor,
                bounds,
                pos_pt,
                vel_pt_s,
                bounces,
                elapsed_secs,
                spin_angle,
                angular_vel,
                taskbar_target: stored_target,
            } => {
                if taskbar_target.is_some() {
                    *stored_target = taskbar_target;
                }
                let step_dt = dt.clamp(0.0, 0.035);
                *spin_angle = (*spin_angle + *angular_vel * step_dt).rem_euclid(std::f32::consts::TAU);
                *angular_vel *= (1.0 - AIR_DRAG * 0.65 * step_dt).max(0.0);
                match step_flight_euler_with_taskbar(
                    pos_pt,
                    vel_pt_s,
                    *bounds,
                    dt,
                    bounces,
                    elapsed_secs,
                    stored_target.as_ref(),
                ) {
                    FlightStepEvent::BouncedLeft => {
                        let tangent = if vel_pt_s.y.abs() > 25.0 {
                            vel_pt_s.y.signum()
                        } else {
                            1.0
                        };
                        *angular_vel =
                            tangent * (vel_pt_s.length() / FLOATING_PAW_RADIUS_PT).clamp(4.0, 26.0);
                        GestureOutcome::None
                    }
                    FlightStepEvent::BouncedRight => {
                        let tangent = if vel_pt_s.y.abs() > 25.0 {
                            -vel_pt_s.y.signum()
                        } else {
                            -1.0
                        };
                        *angular_vel =
                            tangent * (vel_pt_s.length() / FLOATING_PAW_RADIUS_PT).clamp(4.0, 26.0);
                        GestureOutcome::None
                    }
                    FlightStepEvent::BouncedBottom => {
                        let roll = if vel_pt_s.x.abs() > 15.0 {
                            vel_pt_s.x.signum()
                        } else {
                            angular_vel.signum()
                        };
                        *angular_vel =
                            roll * (vel_pt_s.length() / FLOATING_PAW_RADIUS_PT).clamp(3.0, 24.0);
                        GestureOutcome::None
                    }
                    FlightStepEvent::SnappedTop { ratio_x } => {
                        let tx = (ratio_x as f32 / 10_000.0).clamp(0.03, 0.97);
                        let rel = bounds.rel_pos_from_center(*pos_pt);
                        let mon_idx = locked_monitor.index;
                        *self = Self::Idle;
                        GestureOutcome::Settled {
                            mode: PawAnchorMode::TopFixed,
                            monitor_index: mon_idx,
                            top_x: tx,
                            rel_pos: rel,
                            taskbar_use_alt_band: false,
                        }
                    }
                    FlightStepEvent::SnappedTaskbar(slot) => {
                        let rel = bounds.rel_pos_from_center(*pos_pt);
                        let mon_idx = locked_monitor.index;
                        *self = Self::Idle;
                        GestureOutcome::Settled {
                            mode: PawAnchorMode::Taskbar,
                            monitor_index: mon_idx,
                            top_x: slot.dock_x_frac,
                            rel_pos: rel,
                            taskbar_use_alt_band: slot.is_alt_band,
                        }
                    }
                    FlightStepEvent::SettledFreeStay => {
                        let rel = bounds.rel_pos_from_center(*pos_pt);
                        let mon_idx = locked_monitor.index;
                        *self = Self::Idle;
                        GestureOutcome::Settled {
                            mode: PawAnchorMode::FreeStay,
                            monitor_index: mon_idx,
                            top_x: rel[0].clamp(0.03, 0.97),
                            rel_pos: rel,
                            taskbar_use_alt_band: false,
                        }
                    }
                    FlightStepEvent::InFlight => GestureOutcome::None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitor(w: i32, h: i32) -> MonitorWorkArea {
        MonitorWorkArea {
            index: 0,
            work_area: (0, 0, w, h),
            scale_factor_x100: 100,
            primary: true,
        }
    }

    #[test]
    fn quick_tap_and_fast_drag_never_misfire_launch() {
        let mon = sample_monitor(1920, 1040);
        let t0 = Instant::now();
        let mut gs = PawGestureState::default();

        // 1. 短击（位移 < 7pt 且 < 350ms）-> Toggle Panel
        gs.begin_press((800, 900), (800, 900), PawAnchorMode::BesideCat, mon, t0);
        let out = gs.tick(
            t0 + std::time::Duration::from_millis(120),
            0.016,
            Some((802, 901)),
            false,
            false,
            &[mon],
            Some((650, 900)),
            true,
        );
        assert_eq!(out, GestureOutcome::ClickedTogglePanel);
        assert!(gs.is_idle());

        // 2. 立即拖动到顶部（不管多快）-> Direct Drag -> TopFixed，绝不误射
        gs.begin_press((800, 900), (800, 900), PawAnchorMode::BesideCat, mon, t0);
        let out1 = gs.tick(
            t0 + std::time::Duration::from_millis(25),
            0.016,
            Some((800, 880)),
            true,
            false,
            &[mon],
            Some((650, 900)),
            true,
        );
        assert_eq!(out1, GestureOutcome::EnteredDrag);
        let out2 = gs.tick(
            t0 + std::time::Duration::from_millis(50),
            0.016,
            Some((960, 18)),
            false,
            false,
            &[mon],
            Some((650, 900)),
            true,
        );
        assert!(matches!(
            out2,
            GestureOutcome::Settled {
                mode: PawAnchorMode::TopFixed,
                ..
            }
        ));
    }

    #[test]
    fn long_press_aiming_reaches_top_from_bottom_and_trajectory_matches_flight() {
        let mon = sample_monitor(1920, 1040);
        let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
        let anchor = Pos2::new(1400.0, 960.0);
        // 即使靠近底边仅拉开少量纵向距离并抵边蓄力，也能向顶栏有效发射
        let pull = Pos2::new(1360.0, 1018.0);
        let (vel, power) =
            compute_aim_launch_vector(anchor, pull, bounds, EDGE_CHARGE_FULL_SECS).unwrap();
        assert!(power >= 0.99);
        assert!(vel.y < -900.0);

        // 即使从底边或远距离直线发射，也应沿着直线/反弹抵达顶边固定
        let mut p_real = pull;
        let mut v_real = vel;
        let predicted = predict_trajectory_points(p_real, v_real, bounds, 64);
        assert!(!predicted.is_empty());

        let mut bounces = 0;
        let mut elapsed = 0.0;
        let mut snapped_top = false;
        for _ in 0..300 {
            match step_flight_euler(&mut p_real, &mut v_real, bounds, 1.0 / 60.0, &mut bounces, &mut elapsed) {
                FlightStepEvent::SnappedTop { .. } => {
                    snapped_top = true;
                    break;
                }
                FlightStepEvent::SettledFreeStay => break,
                _ => {}
            }
        }
        assert!(snapped_top, "底边蓄力后应能成功到达顶部并吸顶固定");
    }

    #[test]
    fn slingshot_corner_hit_prioritizes_top_snap_and_weak_shot_settles_safely() {
        let mon = sample_monitor(1280, 720);
        let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

        // 角落同时超出左边界与顶边界 -> 顶部吸附优先
        let mut pos = Pos2::new(12.0, bounds.top_snap_y - 2.0);
        let mut vel = Vec2::new(-500.0, -400.0);
        let mut b = 0;
        let mut t = 0.0;
        let ev = step_flight_euler(&mut pos, &mut vel, bounds, 1.0 / 60.0, &mut b, &mut t);
        assert!(matches!(ev, FlightStepEvent::SnappedTop { .. }));

        // 低初速度横向发射 -> 墙壁反弹 + 衰减停在可见工作区内
        let mut p2 = Pos2::new(640.0, 400.0);
        let mut v2 = Vec2::new(420.0, -120.0);
        let mut b2 = 0;
        let mut t2 = 0.0;
        let mut settled = false;
        for _ in 0..600 {
            let e = step_flight_euler(&mut p2, &mut v2, bounds, 1.0 / 60.0, &mut b2, &mut t2);
            if matches!(e, FlightStepEvent::SettledFreeStay) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(p2.x >= bounds.min_x && p2.x <= bounds.max_x);
        assert!(p2.y >= bounds.min_y && p2.y <= bounds.max_y);
    }

    #[test]
    fn secondary_drag_slingshot_and_magnetic_top_rail_work_cleanly() {
        let mon = MonitorWorkArea {
            index: 1,
            work_area: (-2560, -232, 0, 1200),
            scale_factor_x100: 150,
            primary: false,
        };
        let t0 = Instant::now();
        let mut gs = PawGestureState::default();

        // 1. 右键立即拖拉（零等待）直接进入弹弓瞄准，松手发射并命中顶边固定
        gs.begin_press_button(
            (-1200, 700),
            (-1200, 700),
            PawAnchorMode::FreeStay,
            mon,
            PawPressKind::Secondary,
            t0,
        );
        let aim_out = gs.tick_buttons(
            t0 + std::time::Duration::from_millis(16),
            0.016,
            Some((-1200, 880)),
            false,
            true,
            false,
            &[mon],
            None,
            false,
        );
        assert_eq!(aim_out, GestureOutcome::EnteredAiming);
        let launch_out = gs.tick_buttons(
            t0 + std::time::Duration::from_millis(32),
            0.016,
            Some((-1200, 880)),
            false,
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert_eq!(launch_out, GestureOutcome::Launched);
        let _ = gs.tick_buttons(
            t0 + std::time::Duration::from_millis(48),
            0.016,
            Some((-1200, 880)),
            false,
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert!(
            gs.sphere_spin_rad() > 0.0,
            "百宝球发射飞行期间应产生连续转动角: spin={}",
            gs.sphere_spin_rad()
        );

        // 3. 右键短按不拖动 -> 返回右键快捷菜单事件
        let mut gs_menu = PawGestureState::default();
        gs_menu.begin_press_button(
            (-1200, 700),
            (-1200, 700),
            PawAnchorMode::FreeStay,
            mon,
            PawPressKind::Secondary,
            t0,
        );
        let menu_out = gs_menu.tick_buttons(
            t0 + std::time::Duration::from_millis(80),
            0.016,
            Some((-1199, 701)),
            false,
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert_eq!(menu_out, GestureOutcome::ClickedContextMenu);

        // 2. 顶部固定模式下水平拖动磁吸在顶轨，下拉超过阈值后脱离为自由停驻
        let mut gs_top = PawGestureState::default();
        gs_top.begin_press((-1200, -196), (-1200, -196), PawAnchorMode::TopFixed, mon, t0);
        let d0 = gs_top.tick(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((-1120, -170)),
            true,
            false,
            &[mon],
            None,
            false,
        );
        assert_eq!(d0, GestureOutcome::EnteredDrag);
        assert_eq!(
            gs_top.drag_status_hint(None, false),
            Some("沿顶边固定 · 向下拖出脱离")
        );
        let settle_top = gs_top.tick(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((-1080, -165)),
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert!(matches!(
            settle_top,
            GestureOutcome::Settled {
                mode: PawAnchorMode::TopFixed,
                monitor_index: 1,
                ..
            }
        ));
    }

    #[test]
    fn drag_into_bottom_taskbar_snaps_and_drag_up_unsnaps() {
        let primary = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        };
        let t0 = Instant::now();

        // 1. 从自由停驻直接拖到底部任务栏区域 -> 预览胶囊并落定为 PawAnchorMode::Taskbar
        let mut gs = PawGestureState::default();
        gs.begin_press((960, 520), (960, 520), PawAnchorMode::FreeStay, primary, t0);
        let d0 = gs.tick(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((1280, 1048)),
            true,
            false,
            &[primary],
            None,
            false,
        );
        assert_eq!(d0, GestureOutcome::EnteredDrag);
        assert!(gs.is_snapping_to_taskbar(None, false));
        assert_eq!(gs.drag_status_hint(None, false), Some("松手嵌入任务栏"));
        assert!((gs.top_capsule_morph_t(false) - 1.0).abs() < 1e-4);

        let settled = gs.tick(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((1280, 1048)),
            false,
            false,
            &[primary],
            None,
            false,
        );
        assert!(matches!(
            settled,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                monitor_index: 0,
                ..
            }
        ));

        // 2. 已嵌入任务栏时：横向微调仍留在任务栏，向上拖出超过阈值后脱离为 FreeStay
        let mut gs_tb = PawGestureState::default();
        gs_tb.begin_press((1360, 1056), (1360, 1056), PawAnchorMode::Taskbar, primary, t0);
        let d1 = gs_tb.tick(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((1420, 1054)),
            true,
            false,
            &[primary],
            None,
            false,
        );
        assert_eq!(d1, GestureOutcome::EnteredDrag);
        assert!(gs_tb.is_snapping_to_taskbar(None, false));
        assert_eq!(
            gs_tb.drag_status_hint(None, false),
            Some("嵌入任务栏 · 向上拖出脱离")
        );

        let stay_tb = gs_tb.tick(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((1430, 1052)),
            false,
            false,
            &[primary],
            None,
            false,
        );
        assert!(matches!(
            stay_tb,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                ..
            }
        ));

        // 3. 从任务栏向上拖离到桌面中央 -> 脱离任务栏成为 FreeStay
        let mut gs_out = PawGestureState::default();
        gs_out.begin_press((1360, 1056), (1360, 1056), PawAnchorMode::Taskbar, primary, t0);
        let _ = gs_out.tick(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((1360, 1040)),
            true,
            false,
            &[primary],
            None,
            false,
        );
        let _ = gs_out.tick(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((1100, 720)),
            true,
            false,
            &[primary],
            None,
            false,
        );
        assert!(!gs_out.is_snapping_to_taskbar(None, false));
        let freed = gs_out.tick(
            t0 + std::time::Duration::from_millis(60),
            0.016,
            Some((1100, 720)),
            false,
            false,
            &[primary],
            None,
            false,
        );
        assert!(matches!(
            freed,
            GestureOutcome::Settled {
                mode: PawAnchorMode::FreeStay,
                ..
            }
        ));
    }

    fn sample_win11_target() -> (MonitorWorkArea, TaskbarFlightTarget) {
        let mon = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        };
        let geom = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1268, 1672),
            alt_free_band_x: Some((160, 652)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        (
            mon,
            TaskbarFlightTarget {
                geom,
                capsule_w_pt: 200.0,
                capsule_h_pt: 36.0,
            },
        )
    }

    fn run_slingshot_to_settle(
        mon: MonitorWorkArea,
        anchor_px: (i32, i32),
        pull_px: (i32, i32),
        target: Option<TaskbarFlightTarget>,
    ) -> (Option<TaskbarDockSlot>, GestureOutcome) {
        let t0 = Instant::now();
        let mut gs = PawGestureState::default();
        gs.begin_press_button(
            anchor_px,
            anchor_px,
            PawAnchorMode::FreeStay,
            mon,
            PawPressKind::Secondary,
            t0,
        );
        let aim_ev = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(16),
            0.016,
            Some(pull_px),
            false,
            true,
            false,
            &[mon],
            None,
            false,
            target,
        );
        assert_eq!(aim_ev, GestureOutcome::EnteredAiming);
        // One aiming tick to update pull_pt & preview
        let _ = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(32),
            0.016,
            Some(pull_px),
            false,
            true,
            false,
            &[mon],
            None,
            false,
            target,
        );
        let preview = gs
            .aim_overlay_snapshot()
            .and_then(|s| s.taskbar_dock_preview);
        let launch_ev = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(48),
            0.016,
            Some(pull_px),
            false,
            false,
            false,
            &[mon],
            None,
            false,
            target,
        );
        assert_eq!(launch_ev, GestureOutcome::Launched);

        let mut settled = GestureOutcome::None;
        for i in 0..420 {
            let out = gs.tick_buttons_with_taskbar(
                t0 + std::time::Duration::from_millis(64 + i * 16),
                1.0 / 60.0,
                Some(pull_px),
                false,
                false,
                false,
                &[mon],
                None,
                false,
                target,
            );
            if matches!(out, GestureOutcome::Settled { .. }) {
                settled = out;
                break;
            }
        }
        (preview, settled)
    }

    #[test]
    fn downward_slingshot_docks_directly_into_right_and_left_win11_taskbar_bands() {
        let (mon, target) = sample_win11_target();

        // 1. Aim straight down into Win11 right free band (1268..1672)
        let (preview_r, settled_r) =
            run_slingshot_to_settle(mon, (1470, 540), (1470, 380), Some(target));
        let slot_r = preview_r.expect("aim preview should highlight Win11 right taskbar slot");
        assert!(!slot_r.is_alt_band);
        match settled_r {
            GestureOutcome::Settled {
                mode,
                monitor_index,
                top_x,
                taskbar_use_alt_band,
                ..
            } => {
                assert_eq!(mode, PawAnchorMode::Taskbar);
                assert_eq!(monitor_index, 0);
                assert!(!taskbar_use_alt_band);
                assert!(
                    (top_x - slot_r.dock_x_frac).abs() < 1e-4,
                    "settled top_x {top_x} must match preview dock_x_frac {}",
                    slot_r.dock_x_frac
                );
            }
            other => panic!("expected Settled to Taskbar right band, got {other:?}"),
        }

        // 2. Aim straight down into Win11 left alt_free_band_x (160..652)
        let (preview_l, settled_l) =
            run_slingshot_to_settle(mon, (400, 540), (400, 380), Some(target));
        let slot_l = preview_l.expect("aim preview should highlight Win11 left alt taskbar slot");
        assert!(slot_l.is_alt_band);
        match settled_l {
            GestureOutcome::Settled {
                mode,
                monitor_index,
                top_x,
                taskbar_use_alt_band,
                ..
            } => {
                assert_eq!(mode, PawAnchorMode::Taskbar);
                assert_eq!(monitor_index, 0);
                assert!(taskbar_use_alt_band);
                assert!(
                    (top_x - slot_l.dock_x_frac).abs() < 1e-4,
                    "settled top_x {top_x} must match preview dock_x_frac {}",
                    slot_l.dock_x_frac
                );
            }
            other => panic!("expected Settled to Taskbar left alt band, got {other:?}"),
        }
    }

    #[test]
    fn bank_shot_off_side_wall_docks_into_available_taskbar_band() {
        let (mon, target) = sample_win11_target();
        // Pull up-right-ish from near right side so launch goes down-right into the right wall (x=1898),
        // rebounds left-downward into the right free band (1268..1672).
        // Anchor (1760, 620), pull (1660, 480) -> launch dir (+100, +140) hits right wall around y~810,
        // bounces leftward with x ~ 1898 - (140*0.84)*(200/140) ~ 1730 -> adjust angle slightly sharper.
        // Anchor (1760, 500), pull (1600, 380) -> dir (+160, +120):
        // To right wall (dx=298) takes ~1.86 units -> y=380+223=603; then down 407pt -> dx_left = 407*(160*0.84/120)=456 -> x=1898-456=1442 (dead center of 1268..1672!).
        let (preview, settled) =
            run_slingshot_to_settle(mon, (1760, 500), (1600, 380), Some(target));
        let slot = preview.expect("single-bank shot into taskbar should preview dock slot");
        assert!(!slot.is_alt_band);
        assert!(matches!(
            settled,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                taskbar_use_alt_band: false,
                ..
            }
        ));
    }

    #[test]
    fn crowded_autohide_secondary_and_occupied_tray_shots_bounce_cleanly_to_freestay() {
        let (mon, base_target) = sample_win11_target();
        let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

        // Helper: verify step_flight_euler_with_taskbar hits BouncedBottom and does NOT dock
        let assert_bounces_not_docks = |b: MonitorBoundsPt, target: &TaskbarFlightTarget, start_x: f32| {
            let mut pos = Pos2::new(start_x, b.max_y - 120.0);
            let mut vel = Vec2::new(0.0, 520.0);
            let (_, preview) = predict_trajectory_with_taskbar(pos, vel, b, 54, Some(target));
            assert!(preview.is_none(), "blocked/occupied shot must not preview taskbar slot");
            let mut bounces = 0u32;
            let mut elapsed = 0.0f32;
            let mut saw_bottom_bounce = false;
            let mut final_ev = FlightStepEvent::InFlight;
            for _ in 0..400 {
                let ev = step_flight_euler_with_taskbar(
                    &mut pos,
                    &mut vel,
                    b,
                    1.0 / 60.0,
                    &mut bounces,
                    &mut elapsed,
                    Some(target),
                );
                if ev == FlightStepEvent::BouncedBottom {
                    saw_bottom_bounce = true;
                }
                assert!(
                    !matches!(ev, FlightStepEvent::SnappedTaskbar(_)),
                    "blocked/occupied shot must never dock to taskbar"
                );
                if matches!(
                    ev,
                    FlightStepEvent::SettledFreeStay | FlightStepEvent::SnappedTop { .. }
                ) {
                    final_ev = ev;
                    break;
                }
            }
            assert!(saw_bottom_bounce, "shot should bounce off bottom edge");
            assert_eq!(final_ev, FlightStepEvent::SettledFreeStay);
        };

        // 1. Crowded taskbar (< 96pt on both bands)
        let mut crowded = base_target;
        crowded.geom.free_band_x = (1600, 1670);
        crowded.geom.alt_free_band_x = Some((160, 230));
        assert_bounces_not_docks(bounds, &crowded, 1635.0);

        // 2. Auto-hide taskbar
        let mut auto_hide = base_target;
        auto_hide.geom.auto_hide = true;
        assert_bounces_not_docks(bounds, &auto_hide, 1470.0);

        // 3. Secondary monitor without matching taskbar
        let sec_mon = MonitorWorkArea {
            index: 1,
            work_area: (1920, 0, 3840, 1080),
            scale_factor_x100: 100,
            primary: false,
        };
        let sec_bounds = MonitorBoundsPt::from_monitor(sec_mon, FLOATING_PAW_RADIUS_PT);
        assert_bounces_not_docks(sec_bounds, &base_target, 1470.0);

        // 4. Aimed at occupied system tray (x=1840 > 1672 + 36)
        assert_bounces_not_docks(bounds, &base_target, 1840.0);
    }

    #[test]
    fn upward_launch_from_bottom_never_false_docks_and_weak_downward_shot_settles_freestay() {
        let (mon, target) = sample_win11_target();
        let bounds = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);

        // 1. Upward shot starting right at bounds.max_y (e.g. BesideCat near taskbar) -> snaps to TopFixed
        let anchor = Pos2::new(1470.0, 960.0);
        let pull = Pos2::new(1470.0, bounds.max_y);
        let (vel, _) =
            compute_aim_launch_vector(anchor, pull, bounds, EDGE_CHARGE_FULL_SECS).unwrap();
        assert!(vel.y < -1500.0);
        let (_, preview_up) = predict_trajectory_with_taskbar(pull, vel, bounds, 54, Some(&target));
        assert!(preview_up.is_none());

        let mut p = pull;
        let mut v = vel;
        let mut b = 0u32;
        let mut t = 0.0f32;
        let mut reached = FlightStepEvent::InFlight;
        for _ in 0..300 {
            let ev = step_flight_euler_with_taskbar(
                &mut p,
                &mut v,
                bounds,
                1.0 / 60.0,
                &mut b,
                &mut t,
                Some(&target),
            );
            assert!(!matches!(ev, FlightStepEvent::SnappedTaskbar(_)));
            if matches!(ev, FlightStepEvent::SnappedTop { .. }) {
                reached = ev;
                break;
            }
        }
        assert!(matches!(reached, FlightStepEvent::SnappedTop { .. }));

        // 2. Weak downward shot decaying below STOP_SPEED_PT before reaching bottom -> SettledFreeStay
        let mut p_weak = Pos2::new(1470.0, 140.0);
        let mut v_weak = Vec2::new(0.0, 420.0);
        let (_, preview_weak) =
            predict_trajectory_with_taskbar(p_weak, v_weak, bounds, 54, Some(&target));
        assert!(preview_weak.is_none());
        let mut bw = 0u32;
        let mut tw = 0.0f32;
        let mut weak_end = FlightStepEvent::InFlight;
        for _ in 0..420 {
            let ev = step_flight_euler_with_taskbar(
                &mut p_weak,
                &mut v_weak,
                bounds,
                1.0 / 60.0,
                &mut bw,
                &mut tw,
                Some(&target),
            );
            if !matches!(ev, FlightStepEvent::InFlight) {
                weak_end = ev;
                break;
            }
        }
        assert_eq!(weak_end, FlightStepEvent::SettledFreeStay);
        assert!(p_weak.y < bounds.max_y);

        // 3. Symmetric top-edge pull charging gives full downward launch power
        let top_anchor = Pos2::new(1470.0, 48.0);
        let top_pull = Pos2::new(1470.0, bounds.min_y);
        let (down_vel, down_power) =
            compute_aim_launch_vector(top_anchor, top_pull, bounds, EDGE_CHARGE_FULL_SECS)
                .unwrap();
        assert!(down_power >= 0.99);
        assert!(down_vel.y > 1800.0);
    }

    #[test]
    fn top_taskbar_docks_when_space_available_and_falls_back_to_top_fixed_when_crowded() {
        let mon_top = MonitorWorkArea {
            index: 0,
            work_area: (0, 48, 1920, 1080),
            scale_factor_x100: 100,
            primary: true,
        };
        let top_tb_avail = TaskbarFlightTarget {
            geom: TaskbarGeometry {
                taskbar_rect: (0, 0, 1920, 48),
                edge: TaskbarEdge::Top,
                free_band_x: (1200, 1680),
                alt_free_band_x: None,
                scale_factor_x100: 100,
                auto_hide: false,
            },
            capsule_w_pt: 200.0,
            capsule_h_pt: 36.0,
        };
        // Shoot upward into available top taskbar band (x=1440)
        let (preview_ok, settled_ok) =
            run_slingshot_to_settle(mon_top, (1440, 400), (1440, 560), Some(top_tb_avail));
        let slot = preview_ok.expect("available top taskbar should preview dock slot");
        assert_eq!(slot.edge, TaskbarEdge::Top);
        assert!(matches!(
            settled_ok,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                ..
            }
        ));

        // Crowded top taskbar -> falls back cleanly to TopFixed
        let mut top_tb_crowded = top_tb_avail;
        top_tb_crowded.geom.free_band_x = (1610, 1680);
        let (preview_bad, settled_bad) =
            run_slingshot_to_settle(mon_top, (1440, 400), (1440, 560), Some(top_tb_crowded));
        assert!(preview_bad.is_none());
        assert!(matches!(
            settled_bad,
            GestureOutcome::Settled {
                mode: PawAnchorMode::TopFixed,
                ..
            }
        ));
    }

    fn sample_secondary_win11_target() -> (MonitorWorkArea, TaskbarFlightTarget) {
        let mon = MonitorWorkArea {
            index: 1,
            work_area: (1920, 0, 3840, 1032),
            scale_factor_x100: 100,
            primary: false,
        };
        let geom = TaskbarGeometry {
            taskbar_rect: (1920, 1032, 3840, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (3188, 3748),
            alt_free_band_x: Some((1936, 2572)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        (
            mon,
            TaskbarFlightTarget {
                geom,
                capsule_w_pt: 200.0,
                capsule_h_pt: 36.0,
            },
        )
    }

    #[test]
    fn secondary_monitor_drag_snaps_to_taskbar_and_respects_missing_or_autohide_taskbar() {
        let (primary, mut primary_target) = sample_win11_target();
        let (secondary, sec_target) = sample_secondary_win11_target();
        let dual_mons = [primary, secondary];
        let t0 = Instant::now();

        // 1. Drag to bottom right band on secondary monitor (index 1, primary: false) -> Taskbar
        let mut gs = PawGestureState::default();
        gs.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
        let d0 = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((3460, 1048)),
            true,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(sec_target),
        );
        assert_eq!(d0, GestureOutcome::EnteredDrag);
        assert!(gs.is_snapping_to_taskbar(None, false));
        assert_eq!(gs.drag_status_hint(None, false), Some("松手嵌入任务栏"));
        assert!((gs.top_capsule_morph_t(false) - 1.0).abs() < 1e-4);

        let settled_r = gs.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((3460, 1048)),
            false,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(sec_target),
        );
        assert!(matches!(
            settled_r,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                monitor_index: 1,
                taskbar_use_alt_band: false,
                ..
            }
        ));

        // 2. Drag to bottom left alt band on secondary monitor -> Taskbar (alt band)
        let mut gs_alt = PawGestureState::default();
        gs_alt.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
        let _ = gs_alt.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((2240, 1048)),
            true,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(sec_target),
        );
        assert!(gs_alt.is_snapping_to_taskbar(None, false));
        let settled_l = gs_alt.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((2240, 1048)),
            false,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(sec_target),
        );
        assert!(matches!(
            settled_l,
            GestureOutcome::Settled {
                mode: PawAnchorMode::Taskbar,
                monitor_index: 1,
                taskbar_use_alt_band: true,
                ..
            }
        ));

        // 3. Secondary monitor WITHOUT taskbar (target = None) does NOT snap to bottom
        let mut gs_no_tb = PawGestureState::default();
        gs_no_tb.begin_press((2880, 520), (2880, 520), PawAnchorMode::FreeStay, secondary, t0);
        let _ = gs_no_tb.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((3460, 1048)),
            true,
            false,
            false,
            &dual_mons,
            None,
            false,
            None,
        );
        assert!(!gs_no_tb.is_snapping_to_taskbar(None, false));
        let settled_no_tb = gs_no_tb.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((3460, 1048)),
            false,
            false,
            false,
            &dual_mons,
            None,
            false,
            None,
        );
        assert!(matches!(
            settled_no_tb,
            GestureOutcome::Settled {
                mode: PawAnchorMode::FreeStay,
                monitor_index: 1,
                ..
            }
        ));

        // 4. Primary monitor with auto-hide taskbar does NOT snap to bottom
        primary_target.geom.auto_hide = true;
        let mut gs_auto = PawGestureState::default();
        gs_auto.begin_press((960, 520), (960, 520), PawAnchorMode::FreeStay, primary, t0);
        let _ = gs_auto.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(20),
            0.016,
            Some((1280, 1048)),
            true,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(primary_target),
        );
        assert!(!gs_auto.is_snapping_to_taskbar(None, false));
        let settled_auto = gs_auto.tick_buttons_with_taskbar(
            t0 + std::time::Duration::from_millis(40),
            0.016,
            Some((1280, 1048)),
            false,
            false,
            false,
            &dual_mons,
            None,
            false,
            Some(primary_target),
        );
        assert!(matches!(
            settled_auto,
            GestureOutcome::Settled {
                mode: PawAnchorMode::FreeStay,
                monitor_index: 0,
                ..
            }
        ));
    }

    #[test]
    fn secondary_monitor_slingshot_docks_directly_into_taskbar_bands() {
        let (sec_mon, sec_target) = sample_secondary_win11_target();

        // 1. Shoot straight down into secondary right free band (3188..3748)
        let (preview_r, settled_r) =
            run_slingshot_to_settle(sec_mon, (3468, 540), (3468, 380), Some(sec_target));
        let slot_r = preview_r.expect("aim preview should highlight secondary right taskbar slot");
        assert!(!slot_r.is_alt_band);
        match settled_r {
            GestureOutcome::Settled {
                mode,
                monitor_index,
                top_x,
                taskbar_use_alt_band,
                ..
            } => {
                assert_eq!(mode, PawAnchorMode::Taskbar);
                assert_eq!(monitor_index, 1);
                assert!(!taskbar_use_alt_band);
                assert!(
                    (top_x - slot_r.dock_x_frac).abs() < 1e-4,
                    "settled top_x {top_x} must match preview dock_x_frac {}",
                    slot_r.dock_x_frac
                );
            }
            other => panic!("expected Settled to secondary Taskbar right band, got {other:?}"),
        }

        // 2. Shoot straight down into secondary left alt band (1936..2572)
        let (preview_l, settled_l) =
            run_slingshot_to_settle(sec_mon, (2254, 540), (2254, 380), Some(sec_target));
        let slot_l = preview_l.expect("aim preview should highlight secondary left alt taskbar slot");
        assert!(slot_l.is_alt_band);
        match settled_l {
            GestureOutcome::Settled {
                mode,
                monitor_index,
                top_x,
                taskbar_use_alt_band,
                ..
            } => {
                assert_eq!(mode, PawAnchorMode::Taskbar);
                assert_eq!(monitor_index, 1);
                assert!(taskbar_use_alt_band);
                assert!(
                    (top_x - slot_l.dock_x_frac).abs() < 1e-4,
                    "settled top_x {top_x} must match preview dock_x_frac {}",
                    slot_l.dock_x_frac
                );
            }
            other => panic!("expected Settled to secondary Taskbar left alt band, got {other:?}"),
        }
    }
}
