use super::flight::{
    compute_aim_launch_vector, predict_trajectory_with_taskbar, step_flight_euler_with_taskbar,
    FlightStepEvent, TaskbarFlightTarget,
};
use super::{
    monitor_for_screen_px, MonitorBoundsPt, AIR_DRAG, BOTTOM_UNSNAP_THRESHOLD_PT,
    CAT_RETURN_RADIUS_PT, DRAG_THRESHOLD_PT, EDGE_CHARGE_FULL_SECS, FLOATING_PAW_RADIUS_PT,
    HOLD_AIM_SECS, MAX_PULL_PT, SECONDARY_AIM_THRESHOLD_PT, TASKBAR_IMPACT_TOLERANCE_PT,
    TOP_UNSNAP_THRESHOLD_PT,
};
use crate::config::PawAnchorMode;
use crate::shell::native_stage::{
    resolve_taskbar_slot_for_impact, taskbar_belongs_to_monitor, MonitorWorkArea, TaskbarDockSlot,
    TaskbarEdge,
};
use eframe::egui::{Pos2, Vec2};
use std::time::Instant;

pub const CENTER_APPROACH_RADIUS_PT: f32 = 24.0;
pub const CENTER_SNAP_ENGAGE_PT: f32 = 8.0;
pub const CENTER_SNAP_RELEASE_PT: f32 = 18.0;

/// 拖动顶部/任务栏胶囊靠近屏幕水平中轴时的无文字磁吸反馈快照。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CenterSnapFeedback {
    pub active: bool,
    pub proximity: f32,
    pub snapped: bool,
    pub snapped_elapsed: f32,
    pub axis_offset_x_pt: f32,
}

/// 水平居中磁吸状态机（8pt 吸附 / 18pt 脱手滞回 / 24pt 接近引导区）。
pub fn step_horizontal_center_snap(
    raw_x_pt: f32,
    screen_mid_x_pt: f32,
    was_snapped: bool,
) -> (f32, bool, f32, f32) {
    let dx = screen_mid_x_pt - raw_x_pt;
    let abs_dx = dx.abs();
    let snapped = if was_snapped {
        abs_dx <= CENTER_SNAP_RELEASE_PT
    } else {
        abs_dx <= CENTER_SNAP_ENGAGE_PT
    };
    if snapped {
        (screen_mid_x_pt, true, 1.0, 0.0)
    } else if abs_dx <= CENTER_APPROACH_RADIUS_PT {
        let proximity = (1.0 - abs_dx / CENTER_APPROACH_RADIUS_PT).clamp(0.0, 1.0);
        (raw_x_pt, false, proximity, dx)
    } else {
        (raw_x_pt, false, 0.0, dx)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PawPressKind {
    Primary,
    Secondary,
}

#[derive(Clone, Debug)]
#[derive(Default)]
pub enum PawGestureState {
    #[default]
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
        center_snapped: bool,
        center_snapped_at: Option<Instant>,
        center_feedback: CenterSnapFeedback,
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

    /// 若当前处于左键短按等待期（`Pending`），返回距按下时刻的已过时长，供同帧连击合帧判定使用。
    pub fn pending_primary_elapsed(&self, now: Instant) -> Option<std::time::Duration> {
        match self {
            Self::Pending { pressed_at, .. } => Some(now.saturating_duration_since(*pressed_at)),
            _ => None,
        }
    }

    pub fn is_active_floating(&self) -> bool {
        matches!(
            self,
            Self::Dragging { .. } | Self::Aiming { .. } | Self::Flying { .. }
        )
    }

    pub fn center_snap_feedback(&self, now: Instant) -> Option<CenterSnapFeedback> {
        let Self::Dragging {
            center_feedback,
            center_snapped_at,
            ..
        } = self
        else {
            return None;
        };
        if !center_feedback.active {
            return None;
        }
        let mut fb = *center_feedback;
        if fb.snapped {
            fb.snapped_elapsed = center_snapped_at
                .map(|at| now.saturating_duration_since(at).as_secs_f32())
                .unwrap_or(0.0);
        }
        Some(fb)
    }

    /// A paw strike starts an ordinary, grabbable flight, without a new player launch event.
    pub fn swat(&mut self, monitor: MonitorWorkArea, center_px: (i32, i32), angle: f32) -> bool {
        if !self.is_idle() {
            return false;
        }
        let bounds = MonitorBoundsPt::from_monitor(monitor, FLOATING_PAW_RADIUS_PT);
        let center = bounds.clamp_center(bounds.px_to_local_pt(center_px.0, center_px.1));
        let (sin, cos) = angle.sin_cos();
        let mut velocity = Vec2::new(cos, sin) * 740.0;
        // A swat close to a screen edge sends the toy back into reach.
        if (center.x < bounds.min_x + 36.0 && velocity.x < 0.0)
            || (center.x > bounds.max_x - 36.0 && velocity.x > 0.0)
        {
            velocity.x = -velocity.x;
        }
        if (center.y < bounds.top_snap_y + 25.0 && velocity.y < 0.0)
            || (center.y > bounds.max_y - 36.0 && velocity.y > 0.0)
        {
            velocity.y = -velocity.y;
        }
        *self = Self::Flying {
            locked_monitor: monitor,
            bounds,
            pos_pt: center,
            vel_pt_s: velocity,
            bounces: 0,
            elapsed_secs: 0.0,
            spin_angle: 0.0,
            angular_vel: if velocity.x < 0.0 { -22.0 } else { 22.0 },
            taskbar_target: None,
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
                } else if current_local_pt.y <= b.top_snap_y
                    || (*can_snap_bottom && current_local_pt.y >= b.bottom_snap_y)
                {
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
                center_snapped: false,
                center_snapped_at: None,
                center_feedback: CenterSnapFeedback::default(),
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
            Self::Pending { .. } | Self::PendingSecondary { .. } => self.tick_pending(
                now,
                cursor_px,
                primary_down,
                secondary_down,
                monitors,
                taskbar_target,
            ),
            Self::Dragging { .. } => self.tick_dragging(
                now,
                cursor_px,
                primary_down,
                secondary_down,
                monitors,
                cat_center_px,
                cat_visible,
                taskbar_target,
            ),
            Self::Aiming { .. } => self.tick_aiming(
                dt,
                cursor_px,
                primary_down,
                secondary_down,
                taskbar_target,
            ),
            Self::Flying { .. } => self.tick_flying(dt, taskbar_target),
        }
    }

    fn tick_pending(
        &mut self,
        now: Instant,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        secondary_down: bool,
        monitors: &[MonitorWorkArea],
        taskbar_target: Option<TaskbarFlightTarget>,
    ) -> GestureOutcome {
        match self {
            Self::Pending {
                press_px,
                pressed_at,
                paw_center_px,
                start_mode,
                start_monitor,
            } => {
                let elapsed = now.saturating_duration_since(*pressed_at).as_secs_f32();
                let start_ppp = start_monitor.scale_factor_x100 as f32 / 100.0;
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
                    let along_dock_bar = near_top
                        || near_bottom
                        || clamped.y <= b.top_snap_y
                        || (mon_can_snap_bottom && clamped.y >= b.bottom_snap_y);
                    let (center_snapped, center_snapped_at, center_feedback) = if along_dock_bar {
                        let (snapped_x, snapped, proximity, axis_dx) =
                            step_horizontal_center_snap(clamped.x, b.w_pt * 0.5, false);
                        clamped.x = snapped_x.clamp(b.min_x, b.max_x);
                        (
                            snapped,
                            snapped.then_some(now),
                            CenterSnapFeedback {
                                active: snapped || proximity > 0.0,
                                proximity,
                                snapped,
                                snapped_elapsed: 0.0,
                                axis_offset_x_pt: axis_dx,
                            },
                        )
                    } else {
                        (false, None, CenterSnapFeedback::default())
                    };
                    *self = Self::Dragging {
                        grab_offset_pt: grab,
                        current_monitor: mon,
                        current_local_pt: clamped,
                        start_mode: mode_copy,
                        started_near_top: near_top,
                        started_near_bottom: near_bottom,
                        can_snap_bottom: mon_can_snap_bottom,
                        center_snapped,
                        center_snapped_at,
                        center_feedback,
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
                    let anchor_pt =
                        b.clamp_center(b.px_to_local_pt(paw_center_px.0, paw_center_px.1));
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
                let start_ppp = start_monitor.scale_factor_x100 as f32 / 100.0;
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
                            center_snapped: false,
                            center_snapped_at: None,
                            center_feedback: CenterSnapFeedback::default(),
                        };
                        return GestureOutcome::EnteredDrag;
                    }
                    let mon = *start_monitor;
                    let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
                    let anchor_pt =
                        b.clamp_center(b.px_to_local_pt(paw_center_px.0, paw_center_px.1));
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

            _ => GestureOutcome::None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_dragging(
        &mut self,
        now: Instant,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        secondary_down: bool,
        monitors: &[MonitorWorkArea],
        cat_center_px: Option<(i32, i32)>,
        cat_visible: bool,
        taskbar_target: Option<TaskbarFlightTarget>,
    ) -> GestureOutcome {
        let Self::Dragging {
            grab_offset_pt,
            current_monitor,
            current_local_pt,
            started_near_top,
            started_near_bottom,
            can_snap_bottom,
            center_snapped,
            center_snapped_at,
            center_feedback,
            ..
        } = self
        else {
            return GestureOutcome::None;
        };

        if let Some(cur_px) = cursor_px {
            let mon = monitor_for_screen_px(monitors, cur_px.0, cur_px.1);
            let b = MonitorBoundsPt::from_monitor(mon, FLOATING_PAW_RADIUS_PT);
            let local_cursor = b.px_to_local_pt(cur_px.0, cur_px.1);
            let raw_center = local_cursor + *grab_offset_pt;
            *current_monitor = mon;
            let mon_can_snap_bottom = monitor_can_snap_bottom(mon, taskbar_target.as_ref());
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
                    let t = ((pull_up - 22.0) / (BOTTOM_UNSNAP_THRESHOLD_PT - 22.0).max(8.0))
                        .clamp(0.0, 1.0);
                    clamped.y =
                        (b.max_y - 2.0 - (pull_up - 22.0) * (0.38 + 0.62 * t)).max(b.min_y);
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
            let along_dock_bar = !near_cat
                && (*started_near_top
                    || *started_near_bottom
                    || clamped.y <= b.top_snap_y
                    || (mon_can_snap_bottom && clamped.y >= b.bottom_snap_y));
            if along_dock_bar {
                let mid_x = b.w_pt * 0.5;
                let (snapped_x, now_snapped, proximity, axis_dx) =
                    step_horizontal_center_snap(clamped.x, mid_x, *center_snapped);
                if now_snapped && !*center_snapped {
                    *center_snapped_at = Some(now);
                } else if !now_snapped {
                    *center_snapped_at = None;
                }
                *center_snapped = now_snapped;
                clamped.x = snapped_x.clamp(b.min_x, b.max_x);
                *center_feedback = CenterSnapFeedback {
                    active: now_snapped || proximity > 0.0,
                    proximity,
                    snapped: now_snapped,
                    snapped_elapsed: center_snapped_at
                        .map(|at| now.saturating_duration_since(at).as_secs_f32())
                        .unwrap_or(0.0),
                    axis_offset_x_pt: axis_dx,
                };
            } else {
                *center_snapped = false;
                *center_snapped_at = None;
                *center_feedback = CenterSnapFeedback::default();
            }
            *current_local_pt = clamped;
        } else {
            *can_snap_bottom = monitor_can_snap_bottom(*current_monitor, taskbar_target.as_ref());
        }

        if !(primary_down || secondary_down) {
            let mon = *current_monitor;
            let mon_can_snap_bottom = *can_snap_bottom;
            let settled_centered = *center_snapped;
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
            let mut top_x = if settled_centered && mode.is_docked() {
                0.5
            } else {
                rel[0].clamp(0.03, 0.97)
            };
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

    fn tick_aiming(
        &mut self,
        dt: f32,
        cursor_px: Option<(i32, i32)>,
        primary_down: bool,
        secondary_down: bool,
        taskbar_target: Option<TaskbarFlightTarget>,
    ) -> GestureOutcome {
        let Self::Aiming {
            locked_monitor,
            bounds,
            anchor_pt,
            pull_pt,
            edge_hold_secs,
            return_mode_on_cancel,
            taskbar_target: stored_target,
            ..
        } = self
        else {
            return GestureOutcome::None;
        };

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
                let mon = *locked_monitor;
                let b = *bounds;
                *self = Self::Flying {
                    locked_monitor: mon,
                    bounds: b,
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

    fn tick_flying(
        &mut self,
        dt: f32,
        taskbar_target: Option<TaskbarFlightTarget>,
    ) -> GestureOutcome {
        let Self::Flying {
            locked_monitor,
            bounds,
            pos_pt,
            vel_pt_s,
            bounces,
            elapsed_secs,
            spin_angle,
            angular_vel,
            taskbar_target: stored_target,
        } = self
        else {
            return GestureOutcome::None;
        };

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
