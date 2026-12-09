use super::{
    MonitorBoundsPt, AIR_DRAG, CANCEL_PULL_PT, EDGE_CHARGE_FULL_SECS, GRAVITY_PT, MAX_BOUNCES,
    MAX_FLIGHT_SECS, MAX_LAUNCH_SPEED_PT, MAX_PULL_PT, MIN_LAUNCH_SPEED_PT, STOP_SPEED_PT,
    TASKBAR_IMPACT_TOLERANCE_PT, WALL_RESTITUTION,
};
use crate::shell::native_stage::{
    resolve_taskbar_slot_for_impact, TaskbarDockSlot, TaskbarEdge, TaskbarGeometry,
};
use eframe::egui::{Pos2, Vec2};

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
                let impact_x_px = bounds.work_area.0 + (pos.x * bounds.ppp).round() as i32;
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
                let impact_x_px = bounds.work_area.0 + (pos.x * bounds.ppp).round() as i32;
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
        if (ticks.is_multiple_of(2) || !matches!(ev, FlightStepEvent::InFlight)) && pts.len() < max_points {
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
                    if ticks.is_multiple_of(2) || !matches!(bev, FlightStepEvent::InFlight) {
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
