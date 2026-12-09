use super::{
    resolved_cat_screen_anchor, Activity, CompanionApp, Phase, StageCommand, COMPACT_X_OFFSET,
};
use crate::shell::env_sense::perch::{self, LedgeWindow, SupportChange, WindowId};
use pawkit_pet::window_perch::{Approach, Rail, WindowPerch, CLIP, FOREPAW_FROM_CENTER, MAX_DIRECT_RISE, MAX_WALL_GAP, STANCE};
use std::time::{Duration, Instant};

use crate::ui::stage_view::LedgeAction;
use pawkit_pet::window_perch::PerchRest;

const SETTLE: Duration = Duration::from_millis(600);
const OPEN_SETTLE: Duration = Duration::from_millis(280);
const OPEN_FRAME_WAIT: Duration = Duration::from_secs(2);
const OPEN_LIFETIME: Duration = Duration::from_secs(24);
const MAX_PENDING_OPENS: usize = 8;
const MOVE_INVITATION_LIFETIME: Duration = Duration::from_secs(12);
/// Window-edge paw inset (keeps both front and hind paws on the title bar).
const WINDOW_PAW_MARGIN: f64 = STANCE + 8.0;
/// Monitor-edge body margin so sitting (85pt), walking (100pt), crouching (99pt),
/// sleeping (94pt), and rolling (115pt) never clip past the left/right screen edges.
const SCREEN_BODY_MARGIN: f64 = 116.0;
/// Vertical headroom above a window's top edge when starting a new perch (`frontsit` ears ~192.5pt).
const SCREEN_TOP_MARGIN: f64 = 192.0;
/// Minimum headroom while already attached before a window pushed to the top releases the cat.
const ATTACHED_MIN_TOP_MARGIN: f64 = 128.0;
/// Side room outside a window edge needed to climb vertically without the body (~185pt) leaving screen.
const WALL_CLIMB_SIDE_MARGIN: f64 = 192.0;
/// Side room outside a low window edge needed for a ground takeoff jump without the walking body (100pt) leaving screen.
const JUMP_SIDE_MARGIN: f64 = FOREPAW_FROM_CENTER + 10.0 + 100.0;
const WALK_BODY_HALF: f64 = 100.0;

type ExcursionScreenSpan = ([f32; 2], (i32, i32, i32, i32));

#[derive(Clone, Copy)]
struct Anchor {
    window: WindowId,
    far_clearance: f64,
    left: bool,
    via_edge: bool,
}

#[derive(Clone, Copy)]
struct Landing {
    anchor: Anchor,
    rail: Rail,
    approach: Approach,
    contact: [i32; 2],
    work: [i32; 4],
    safe_x: [f64; 2],
}

fn choose_landing(
    w: LedgeWindow,
    ground: [i32; 2],
    scale: f64,
    anchor: Option<Anchor>,
    walking_x: f64,
    clear: impl FnMut(&Landing) -> bool,
) -> Option<Landing> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let [x, top, right, bottom] = w.bounds.map(f64::from);
    let [gx, gy] = ground.map(f64::from);
    let [wl, wt, wr, wb] = w.work.map(f64::from);
    let width = (right - x) / scale;
    let rise = (gy - top) / scale;
    if width <= 0.0 || bottom <= top || rise <= 0.0 || top >= wb {
        return None;
    }
    let attached = anchor.is_some();
    let visible = [x.max(wl), right.min(wr)];
    let clearance = (visible[1] - visible[0]) / scale;
    if !attached
        && (clearance < 2.0 * STANCE + 8.0
            || top - wt < SCREEN_TOP_MARGIN * scale
            || (bottom - top) < 42.0 * scale)
    {
        return None;
    }
    if attached && top - wt < ATTACHED_MIN_TOP_MARGIN * scale {
        return None;
    }
    let screen_min_x = wl + SCREEN_BODY_MARGIN * scale;
    let screen_max_x = wr - SCREEN_BODY_MARGIN * scale;
    if screen_min_x > screen_max_x {
        return None;
    }
    let inset = (WINDOW_PAW_MARGIN * scale).min((right - x) * 0.5);
    let rail_min = (x + inset).max(screen_min_x);
    let rail_max = (right - inset).min(screen_max_x);
    if rail_min > rail_max {
        return None;
    }
    let side_room = |left: bool| if left { wr - right } else { x - wl };
    let outside = FOREPAW_FROM_CENTER + 26.0;
    let via_edge = anchor.map_or(rise > MAX_DIRECT_RISE, |a| a.via_edge);
    let min_side_room = if via_edge {
        WALL_CLIMB_SIDE_MARGIN
    } else {
        JUMP_SIDE_MARGIN
    };
    let preferred_side_room = if via_edge {
        WALL_CLIMB_SIDE_MARGIN
    } else {
        outside + WALK_BODY_HALF
    };
    let safe_x = [(screen_min_x - gx) / scale, (screen_max_x - gx) / scale];
    let feet_x = gx + walking_x * scale;
    let preferred_left = (feet_x - right).abs() < (feet_x - x).abs();
    let route_to = |left| {
        let dir = if left { -1.0 } else { 1.0 };
        let edge = if left { right } else { x };
        // Keep both paws on the window AND the full body inside the monitor work area.
        let entry = (edge + dir * inset).clamp(rail_min, rail_max);
        let far_edge = if left { x } else { right };
        let far_limit = if left { rail_min } else { rail_max };
        let far_clearance = anchor.map_or_else(|| {
            ((far_edge - far_limit) * dir).max(WINDOW_PAW_MARGIN * scale) / scale
        }, |a| a.far_clearance);
        let far_raw = far_edge - dir * far_clearance * scale;
        let resting_x = if left {
            far_raw.clamp(rail_min, entry)
        } else {
            far_raw.clamp(entry, rail_max)
        };
        let edge_x = (edge - gx) / scale;
        let approach = if via_edge {
            Approach::Wall { edge_x }
        } else {
            // The ground run stops outside the frame while keeping the cat's body inside the screen.
            let max_jump = ((side_room(left) / scale) - WALK_BODY_HALF).max(0.0);
            Approach::Jump { from_x: edge_x - dir * outside.min(max_jump) }
        };
        let gap = (gy - bottom) / scale;
        let base_gap = if gap > MAX_WALL_GAP {
            (gap + 10.0).min((rise - 2.0 * STANCE - 12.0).max(0.0))
        } else {
            0.0
        };
        Landing {
            anchor: Anchor { window: w.id, far_clearance, left, via_edge },
            rail: Rail { entry_x: (entry - gx) / scale, rest: [(resting_x - gx) / scale, -rise], base_gap },
            approach,
            contact: [entry.round() as i32, w.bounds[1]],
            work: w.work,
            safe_x,
        }
    };
    if let Some(anchor) = anchor {
        return std::iter::once(route_to(anchor.left)).find(clear);
    }
    let first = if side_room(preferred_left) >= preferred_side_room * scale {
        preferred_left
    } else if side_room(!preferred_left) >= preferred_side_room * scale {
        !preferred_left
    } else {
        side_room(true) > side_room(false)
    };
    [first, !first].into_iter()
        .filter(|&left| side_room(left) >= min_side_room * scale)
        .map(route_to)
        .find(clear)
}

fn origin_at_feet(ground: [i32; 2], world_x: f32, ppp: f32) -> [f32; 2] {
    [
        ground[0] as f32 - (world_x * ppp).round(),
        ground[1] as f32 - (crate::shell::native_stage::WORLD_GROUND_Y * ppp).round(),
    ]
}

fn perch_desktop_span(
    home: (i32, i32, i32, i32),
    support: [i32; 4],
    ground: [i32; 2],
    world_x: f32,
    ppp: f32,
) -> ([f32; 2], (i32, i32, i32, i32)) {
    let origin = origin_at_feet(ground, world_x, ppp);
    let span = (
        home.0.min(support[0]), home.1.min(support[1]),
        home.2.max(support[2]), home.3.max(support[3]),
    );
    (origin, span)
}

#[derive(Default)]
struct Invitation {
    previous: Option<LedgeWindow>,
    origin: Option<LedgeWindow>,
    settled_since: Option<Instant>,
    ready_until: Option<Instant>,
}
impl Invitation {
    fn from_native_move(now: Instant, window: LedgeWindow) -> Self {
        Self {
            previous: Some(window),
            origin: Some(window),
            settled_since: Some(now),
            ..Default::default()
        }
    }

    fn window(&self) -> Option<WindowId> {
        if self.origin.is_some() || self.ready_until.is_some() {
            self.previous.map(|window| window.id)
        } else {
            None
        }
    }

    fn sample(&mut self, now: Instant, window: LedgeWindow, ground: [i32; 2], scale: f64) -> bool {
        let previous = self.previous.replace(window);
        let Some(previous) = previous.filter(|p| p.id == window.id) else {
            *self = if window.moving {
                Self::from_native_move(now, window)
            } else {
                Self { previous: Some(window), ..Default::default() }
            };
            return false;
        };
        if window.moving && self.origin.is_none() {
            self.origin = Some(previous);
        }
        if window.moving || window.bounds != previous.bounds {
            self.settled_since = self.origin.map(|_| now);
            self.ready_until = None;
            return false;
        }
        if self
            .settled_since
            .is_some_and(|t| now.saturating_duration_since(t) >= SETTLE)
        {
            self.settled_since = None;
            self.ready_until = self.origin.take()
                .filter(|start| moved_toward_pet(*start, window, ground, scale))
                .map(|_| now + MOVE_INVITATION_LIFETIME);
        }
        self.ready_until = self.ready_until.filter(|until| now < *until);
        self.ready_until.is_some()
    }
}

fn moved_toward_pet(start: LedgeWindow, end: LedgeWindow, feet: [i32; 2], scale: f64) -> bool {
    let [left, top, right, bottom] = start.bounds;
    let [new_left, new_top, new_right, new_bottom] = end.bounds;
    if left == new_left && top == new_top {
        return false;
    }
    // Cross-monitor DPI changes can resize a dragged window. Resizing in place is not a move.
    let same_size = ((right - left) - (new_right - new_left)).abs() <= 2
        && ((bottom - top) - (new_bottom - new_top)).abs() <= 2;
    if !same_size && start.work == end.work {
        return false;
    }
    let distances = |[left, top, right, _]: [i32; 4]| {
        let along_top = feet[0] - feet[0].clamp(left, right);
        // A horizontal move can also bring the takeoff side closer to a cat already under the rail.
        let side = (left - feet[0]).abs().min((right - feet[0]).abs());
        let rise = f64::from(top - feet[1]);
        [f64::from(along_top).hypot(rise), f64::from(side).hypot(rise)]
    };
    distances(end.bounds).into_iter().zip(distances(start.bounds))
        .any(|(after, before)| after + 10.0 * scale < before)
}

#[derive(Clone, Copy)]
enum PerchTrigger {
    Open,
    Move,
}

#[derive(Clone, Copy)]
struct PendingPerch {
    window: WindowId,
    until: Instant,
    trigger: PerchTrigger,
}

fn idle_for_invitation(phase: Phase, activity: Activity) -> bool {
    phase == Phase::Rest
        && matches!(
            activity,
            Activity::FrontSit | Activity::Crouch | Activity::Stroll
        )
}

#[derive(Clone, Copy)]
struct OpenWindow {
    id: WindowId,
    bounds: Option<[i32; 4]>,
    stable: Instant,
    expires: Instant,
}

impl OpenWindow {
    fn new(id: WindowId, now: Instant) -> Self {
        Self {
            id,
            bounds: None,
            stable: now,
            expires: now + OPEN_LIFETIME,
        }
    }

    fn settled(&mut self, now: Instant, observed: Option<LedgeWindow>) -> Option<LedgeWindow> {
        let Some(window) = observed else {
            // SHOW can arrive before the application's final styles or frame bounds.
            self.bounds = None;
            if now.saturating_duration_since(self.stable) >= OPEN_FRAME_WAIT {
                self.expires = now;
            }
            return None;
        };
        if self.bounds != Some(window.bounds) || window.moving {
            self.bounds = Some(window.bounds);
            self.stable = now;
            return None;
        }
        (now.saturating_duration_since(self.stable) >= OPEN_SETTLE).then_some(window)
    }
}

fn newest_usable_opening(
    openings: &mut Vec<OpenWindow>,
    now: Instant,
    mut observe: impl FnMut(WindowId) -> Option<LedgeWindow>,
    mut landing: impl FnMut(LedgeWindow) -> Option<Landing>,
) -> Option<(LedgeWindow, Landing)> {
    let mut latest = None;
    openings.retain_mut(|opening| {
        if now >= opening.expires {
            return false;
        }
        if let Some(window) = opening.settled(now, observe(opening.id)) {
            if let Some(target) = landing(window) {
                latest = Some((window, target));
            }
        }
        now < opening.expires
    });
    latest
}

#[derive(Default)]
pub(super) struct PerchController {
    invitation: Invitation,
    openings: Vec<OpenWindow>,
    anchor: Option<Anchor>,
    support_work: Option<[i32; 4]>,
    waiting: Option<PendingPerch>,
    last_sample: Option<Instant>,
    last_window: Option<LedgeWindow>,
    support_moved: Option<(WindowId, Instant)>,
    deferred: Option<StageCommand>,
    dragging: bool,
}

/// After takeoff, covering the active window does not remove the surface under the paws.
fn committed_to_support(pet: WindowPerch) -> bool {
    use pawkit_pet::window_perch::PerchPhase::*;
    pet.on_rail() || matches!(pet.phase(), Spring | Mount | Climb | Crest)
}

fn rail_contact_rect(window: LedgeWindow, ground_x: i32, scale: f64, offset_x: f64) -> [i32; 4] {
    let [left, top, right, _] = window.bounds;
    let foot_x = (f64::from(ground_x) + offset_x * scale).round() as i32;
    let x = foot_x.clamp(left, (right - 1).max(left));
    [x, top, x + 1, top + 1]
}

fn wall_contact_rect(window: LedgeWindow, ground: [i32; 2], scale: f64, offset: [f64; 2]) -> [i32; 4] {
    let [left, top, right, bottom] = window.bounds;
    let foot_x = (f64::from(ground[0]) + offset[0] * scale).round() as i32;
    let foot_y = (f64::from(ground[1]) + offset[1] * scale).round() as i32;
    let x = foot_x.clamp(left, (right - 1).max(left));
    let y = foot_y.clamp(top, (bottom - 1).max(top));
    [x, y, x + 1, y + 1]
}

fn spring_contact_rect(window: LedgeWindow, contact: [i32; 2]) -> [i32; 4] {
    let [left, top, right, bottom] = window.bounds;
    let x = contact[0].clamp(left, (right - 1).max(left));
    let y = contact[1].clamp(top, (bottom - 1).max(top));
    [x, y, x + 1, y + 1]
}

/// A new invitation can redirect a grounded stride immediately. Otherwise finish the current
/// ascent and rail walk, turn from the resting pose, and redirect at the next ground contact.
fn transfer_when_grounded(pet: &mut WindowPerch, target: Landing) -> bool {
    if pet.redirect_on_ground(target.rail, target.anchor.left, target.approach) {
        pet.set_safe_x(Some(target.safe_x));
        return true;
    }
    if pet.resting() {
        pet.leave();
    }
    false
}

/// 全屏避让（如截图遮罩、临时全屏视频）期间暂挂窗沿停靠，返回 `true` 表示原宿主窗已真实关闭/最小化需要清理。
fn suspend_perch_during_fullscreen(
    pet: &mut Option<WindowPerch>,
    support_change: SupportChange,
) -> bool {
    if support_change == SupportChange::Withdrawn {
        return true;
    }
    if let Some(p) = pet.as_mut() {
        if p.on_rail() {
            p.set_rail_obscured(true, false);
        }
    }
    false
}

impl PerchController {
    pub(super) fn trail_support(&self) -> Option<LedgeWindow> {
        let anchor = self.anchor?;
        self.last_window.filter(|w| w.id == anchor.window)
    }
}

impl CompanionApp {
    pub(super) fn preparing_window_perch(&self) -> bool {
        self.window_perch.waiting.is_some()
    }

    fn perch_enabled(&self) -> bool {
        self.settings.window_perch_enabled
            && self.stage.atlas.has_clip(CLIP)
            && self.daily_pet_actions()
            && !self.health.pomo.focus_session_active()
    }

    /// Keep one backing surface through both title-bar drags and custom window moves.
    pub fn carrying_window_perch(&self) -> bool {
        let Some(support) = self.window_perch.trail_support() else { return false };
        self.stage.window_perch.is_some_and(|pet| pet.tracking())
            && (support.moving || self.window_perch.support_moved.is_some_and(|(id, at)| {
                id == support.id && at.elapsed() < Duration::from_millis(140)
            }))
    }

    pub(super) fn perch_world(&self) -> Option<([i32; 2], [i32; 4], f64)> {
        let work = self.last_work_area_px?;
        let scale = self.egui_ctx.pixels_per_point();
        let compact = self.settings.compact_mode;
        let saved = if compact {
            self.settings.compact_pos
        } else {
            self.settings.full_pos
        };
        let x = self.stage.behavior.x as f32 + if compact { COMPACT_X_OFFSET } else { 0.0 };
        let (gx, gy) = resolved_cat_screen_anchor(saved, x, compact, scale, work);
        Some(([gx, gy], [work.0, work.1, work.2, work.3], f64::from(scale)))
    }

    /// Allow the native stage to paint on the supporting monitor without changing the
    /// saved desktop position to which the cat returns when that window closes.
    pub fn pet_excursion_screen_span(&self) -> Option<ExcursionScreenSpan> {
        let support = if self.stage.bag_chase.is_some() {
            self.bag_play.monitor_area()?
        } else {
            self.stage.window_perch.as_ref()?;
            self.window_perch.support_work?
        };
        let home = self.last_work_area_px?;
        if [home.0, home.1, home.2, home.3] == support {
            return None;
        }
        let (ground, _, scale) = self.perch_world()?;
        let world_x = self.stage.behavior.x as f32
            + if self.settings.compact_mode { COMPACT_X_OFFSET } else { 0.0 };
        Some(perch_desktop_span(home, support, ground, world_x, scale as f32))
    }

    fn visible_landing(&self, window: LedgeWindow, anchor: Option<Anchor>) -> Option<Landing> {
        let (ground, work, scale) = self.perch_world()?;
        if anchor.is_none() && work[2] <= work[0] {
            return None;
        }
        let walking_x = self.stage.window_perch.map_or(0.0, |p| p.offset()[0]);
        let side_guard = anchor.is_some()
            && self.stage.window_perch.is_some_and(|p| {
                !p.on_rail()
                    && !matches!(
                        p.phase(),
                        pawkit_pet::window_perch::PerchPhase::Spring
                            | pawkit_pet::window_perch::PerchPhase::Crest
                    )
            });
        let committed = anchor.is_some() && self.stage.window_perch.is_some_and(committed_to_support);
        choose_landing(window, ground, scale, anchor, walking_x, |spot| {
            if side_guard {
                let side_px = if spot.anchor.left {
                    f64::from(window.work[2] - window.bounds[2])
                } else {
                    f64::from(window.bounds[0] - window.work[0])
                };
                let min_px = if committed {
                    120.0 * scale
                } else if spot.anchor.via_edge {
                    WALL_CLIMB_SIDE_MARGIN * scale
                } else {
                    JUMP_SIDE_MARGIN * scale
                };
                if side_px < min_px {
                    return false;
                }
            }
            if committed {
                return true;
            }
            let [x, y] = spot.contact;
            let side = (18.0 * scale).ceil() as i32;
            if !perch::exposed(window.id, [x - side, y - side, x + side, y + 3]) {
                return false;
            }
            if matches!(spot.approach, Approach::Wall { .. }) {
                let edge = if spot.anchor.left { window.bounds[2] } else { window.bounds[0] };
                let bottom = window.bounds[3].min(ground[1]);
                return perch::exposed(window.id, [edge - 2, y + 2, edge + 2, bottom]);
            }
            true
        })
    }

    pub(super) fn leave_perch_for_bag(&mut self) {
        self.window_perch.openings.clear();
        self.window_perch.waiting = None;
        if let Some(perch) = &mut self.stage.window_perch { perch.leave(); }
    }

    fn start_perch(&mut self, target: Landing) {
        let rest = self.stage.next_perch_rest();
        self.stage.window_perch = Some(
            WindowPerch::on_window(target.rail, target.anchor.left, target.approach)
                .with_safe_x(Some(target.safe_x))
                .with_arrival(rest),
        );
        self.bind_perch(target);
    }

    fn bind_perch(&mut self, target: Landing) {
        self.window_perch.last_sample = None;
        self.window_perch.anchor = Some(target.anchor);
        self.window_perch.support_work = Some(target.work);
        self.window_perch.waiting = None;
        perch::watch_support(Some(target.anchor.window));
        self.egui_ctx.request_repaint();
    }

    /// Adopt the reached desktop position before the relative perch animation is removed.
    fn stop_approach_here(&mut self) {
        let Some((mut feet, _, scale)) = self.perch_world() else {
            return;
        };
        let Some(p) = &mut self.stage.window_perch else { return };
        let dx = p.stop_at_current_x();
        self.stage.behavior.auto_rest_remaining = self.stage.behavior.auto_rest_remaining.max(5.0);
        if dx.abs() > f64::EPSILON {
            feet[0] += (dx * scale).round() as i32;
            let reached_x = self.stage.behavior.x + dx;
            self.stage.behavior.relocate_stationary_x(reached_x);
            let compact = self.settings.compact_mode;
            let world_x = self.stage.behavior.x as f32 + if compact { COMPACT_X_OFFSET } else { 0.0 };
            let origin = origin_at_feet(feet, world_x, scale as f32);
            if compact {
                self.settings.compact_pos = Some(origin);
            } else {
                self.settings.full_pos = Some(origin);
            }
            let monitors = self.monitor_areas.snapshot();
            if !monitors.is_empty() {
                let area = crate::shell::paw_physics::monitor_for_screen_px(&monitors, feet[0], feet[1]).work_area;
                self.last_work_area_px = Some(area);
                self.window_perch.support_work = Some([area.0, area.1, area.2, area.3]);
            }
            // The native stage updates its frame next tick. Keep this frame at the same pixel too.
            if let Some(view) = &mut self.renderer.viewport {
                view.cam_x -= (reached_x - self.stage.behavior.x) as f32;
            }
            self.want_reset_pos = true;
            self.save_settings_with_feedback();
        }
        self.egui_ctx.request_repaint();
    }

    fn lose_perch_support(&mut self) {
        let Some(pet) = &mut self.stage.window_perch else { return };
        if !pet.tracking() {
            return;
        }
        if pet.landed {
            pet.lost_support();
        } else {
            self.stop_approach_here();
        }
    }

    fn ready_for_perch(&self) -> bool {
        self.stage.behavior.phase == Phase::Rest
            && self.stage.behavior.current == Activity::FrontSit
            && self.stage.behavior.active_sitting_action.is_none()
            && self.renderer.ground_props_stowed()
    }

    fn approach_perch(&mut self, target: Landing, now: Instant, trigger: PerchTrigger) {
        if self.ready_for_perch() {
            self.start_perch(target);
        } else {
            let already_preparing = self.window_perch.waiting.is_some();
            self.window_perch.waiting = Some(PendingPerch {
                window: target.anchor.window,
                until: now + Duration::from_secs(28),
                trigger,
            });
            if !already_preparing {
                self.stage.behavior.prepare_for_window_perch();
            }
        }
    }

    /// Requests made in mid-climb wait for the paws to be planted. Only actions
    /// involving ground props (including the bed) start the return trip.
    fn route_perch_action(&mut self, cmd: StageCommand) {
        let Some(pet) = &mut self.stage.window_perch else { return };
        if pet.resting() {
            match cmd.ledge_action() {
                Some(LedgeAction::Rest(action)) => {
                    let pose = if self.stage.atlas.has_clip(action.clip()) { action } else { PerchRest::Sit };
                    if pet.request_rest(pose) { return; }
                }
                Some(LedgeAction::Walk) => {
                    // A rail that has shrunk to a single foothold has nowhere to walk.
                    pet.request_rail_walk();
                    return;
                }
                None => pet.leave(),
            }
        } else if !committed_to_support(*pet) {
            pet.leave();
        }
        self.window_perch.deferred = Some(cmd);
    }

    pub(super) fn intercept_perch_command(&mut self, cmd: &StageCommand) -> bool {
        use StageCommand::*;
        match cmd {
            RequestActivity(_)
            | RequestSittingAction(_)
            | RequestWakeStrollShowcase
            | TriggerCatStretchOnly
            | RequestGroom => {
                self.window_perch.waiting = None;
                self.window_perch.openings.clear();
                if self.stage.window_perch.is_some() {
                    self.window_perch.deferred = None;
                    self.route_perch_action(cmd.clone());
                    self.egui_ctx.request_repaint();
                    return true;
                }
            }
            SwitchPetPack(_)
            | SetPetDisplayMode(_)
            | SetEdgeDock(_)
            | ToggleEdgeDock
            | StartFocus(_)
            | StartBreak(_)
            | TogglePureCapsuleMode
            | ToggleCompactMode => self.clear_window_perch(),
            SetStageScalePercent(_) | ZoomPetAtPointer { .. } => {
                // A resize changes the display scale; remeasure the same rail on the next frame.
                self.window_perch.last_sample = None;
            }
            _ => {}
        }
        false
    }

    fn clear_window_perch(&mut self) {
        perch::watch_support(None);
        self.stage.window_perch = None;
        self.window_perch = PerchController::default();
    }

    pub fn take_perch_drag_offset(&mut self) -> [f32; 2] {
        let offset = self
            .stage
            .window_perch
            .map_or([0.0; 2], |p| p.offset().map(|v| v as f32));
        self.clear_window_perch();
        let carried = self.stage.bag_chase.take().map(|c| c.offset().map(|n| n as f32));
        self.bag_play = Default::default();
        carried.unwrap_or(offset)
    }

    /// Returns true while an eligible new window is waiting for the cat to leave its current rail.
    fn sync_new_window(&mut self, now: Instant) -> bool {
        let mut openings = std::mem::take(&mut self.window_perch.openings);
        for id in perch::take_new_windows() {
            let still_attached = self.stage.window_perch.is_some_and(|p| p.tracking())
                && self.window_perch.anchor.is_some_and(|a| a.window == id);
            if still_attached
                || self.window_perch.waiting.is_some_and(|w| w.window == id)
                || openings.iter().any(|w| w.id == id)
            {
                continue;
            }
            if openings.len() >= MAX_PENDING_OPENS {
                openings.remove(0);
            }
            openings.push(OpenWindow::new(id, now));
        }
        if openings.is_empty() {
            return false;
        }

        self.egui_ctx.request_repaint_after(Duration::from_millis(80));
        // Finish an explicitly invited game before leaving for a window.
        if self.bag_play.busy() {
            for opening in &mut openings {
                opening.expires = now + OPEN_LIFETIME;
            }
            self.window_perch.openings = openings;
            return false;
        }

        let can_approach = self.active_drawer.is_none();
        let target = newest_usable_opening(
            &mut openings,
            now,
            |id| perch::observe(Some(id), None),
            |window| can_approach.then_some(window).and_then(|w| self.visible_landing(w, None)),
        );
        self.window_perch.openings = openings;
        let Some((window, target)) = target else {
            return false;
        };
        let Some(selected) = self.window_perch.openings.iter().position(|open| open.id == window.id) else {
            return false;
        };

        // A deferred interaction on the current ledge takes priority.
        if self.window_perch.deferred.is_some() {
            self.window_perch.openings.drain(..=selected);
            return false;
        }
        if let Some(pet) = &mut self.stage.window_perch {
            if !transfer_when_grounded(pet, target) {
                self.window_perch.openings[selected].expires = now + OPEN_LIFETIME;
                return true;
            }
            let rest = self.stage.next_perch_rest();
            self.stage.window_perch = self.stage.window_perch.map(|pet| pet.with_arrival(rest));
            self.bind_perch(target);
        } else {
            self.approach_perch(target, now, PerchTrigger::Open);
        }
        self.window_perch.openings.drain(..=selected);
        self.window_perch.last_window = Some(window);
        false
    }

    pub(super) fn sync_window_perch(&mut self, now: Instant, locked: bool, dragging: bool) {
        let enabled = !locked && self.perch_enabled();
        let available = enabled && !self.main_fullscreen_hidden;
        let automatic = self.settings.window_perch_auto && !self.bag_play.busy();
        // Keep listening while fullscreen avoidance is settling, so a new normal window
        // can still invite the cat once the desktop stage becomes visible.
        let on_open = enabled && self.settings.window_perch_on_open && !dragging;
        perch::watch_new_windows(on_open);
        if !on_open {
            self.window_perch.openings.clear();
        }
        let watch_moves = available
            && automatic
            && !dragging
            && self.stage.window_perch.is_none()
            && self.window_perch.waiting.is_none();
        let native_moves = perch::watch_window_moves(watch_moves);
        if !watch_moves {
            self.window_perch.invitation = Invitation::default();
        }
        if !enabled {
            let openings = std::mem::take(&mut self.window_perch.openings);
            self.clear_window_perch();
            self.window_perch.openings = openings;
            return;
        }
        if self.main_fullscreen_hidden {
            // 微信/QQ/系统截图等临时全屏遮罩会触发全屏隐藏：此时保留当前窗沿停靠，
            // 退出截图后猫咪继续留在窗沿上，不会突然瞬移回桌面。若原窗确实关闭/最小化则同步清理。
            self.window_perch.waiting = None;
            if suspend_perch_during_fullscreen(
                &mut self.stage.window_perch,
                perch::take_support_change(),
            ) {
                if let Some(anchor) = self.window_perch.anchor {
                    self.discard_window_trails(anchor.window);
                }
                let openings = std::mem::take(&mut self.window_perch.openings);
                self.clear_window_perch();
                self.window_perch.openings = openings;
            } else {
                // 退出全屏后的第一帧立即重新采样宿主窗位置与可见性。
                self.window_perch.last_sample = None;
            }
            return;
        }
        if dragging {
            self.window_perch.waiting = None;
            self.window_perch.deferred = None;
            self.window_perch.dragging = true;
            return;
        }
        if std::mem::take(&mut self.window_perch.dragging) {
            self.clear_window_perch();
        }
        let support_change = perch::take_support_change();
        if support_change == SupportChange::Withdrawn {
            if let Some(anchor) = self.window_perch.anchor {
                self.discard_window_trails(anchor.window);
                self.window_perch.last_window = None;
                self.window_perch.support_moved = None;
                self.lose_perch_support();
            }
        }
        if self.stage.window_perch.is_none() && self.window_perch.anchor.take().is_some() {
            perch::watch_support(None);
            self.window_perch.invitation = Invitation::default();
            if let Some(cmd) = self.window_perch.deferred.take() {
                self.execute_command(chrono::Local::now(), cmd);
            }
        }
        if self.stage.window_perch.is_some_and(|pet| pet.resting()) {
            if let Some(cmd) = self.window_perch.deferred.take() {
                self.route_perch_action(cmd);
            }
        }
        let transferring = on_open && self.sync_new_window(now);
        if self.window_perch.waiting.is_some_and(|pending| match pending.trigger {
            PerchTrigger::Open => !on_open,
            PerchTrigger::Move => !automatic,
        }) {
            self.window_perch.waiting = None;
        }
        let active = self.stage.window_perch.is_some();
        let pending = self.window_perch.waiting.is_some();
        if !active && !pending && !automatic {
            self.window_perch.invitation = Invitation::default();
            return;
        }
        if watch_moves {
            if let Some(origin) = perch::take_move_start() {
                self.window_perch.invitation = Invitation::from_native_move(now, origin);
                self.window_perch.last_sample = None;
            } else if native_moves && self.window_perch.invitation.window().is_none() {
                // A stationary window needs no geometry probes and no extra redraws.
                return;
            }
        }
        let stable = self.stage.window_perch.is_some_and(|p| p.resting() || p.paused_on_rail())
            && self.window_perch.last_window.is_none_or(|w| !w.moving);
        let interval = Duration::from_millis(if stable {
            80
        } else if active || pending {
            16
        } else if self.window_perch.invitation.window().is_some() {
            100
        } else {
            220
        });
        self.egui_ctx.request_repaint_after(interval);
        let elapsed = self
            .window_perch
            .last_sample
            .map_or(interval, |t| now.saturating_duration_since(t));
        if support_change == SupportChange::None && elapsed < interval {
            return;
        }
        self.window_perch.last_sample = Some(now);
        if self.stage.window_perch.is_some_and(|p| !p.tracking()) {
            return;
        }
        let pinned = self
            .window_perch
            .anchor
            .map(|a| a.window)
            .or(self.window_perch.waiting.map(|p| p.window));
        let previous = self.window_perch.last_window;
        let move_window = self.window_perch.invitation.window();
        let observed = perch::observe(pinned.or(move_window), previous.map(|w| w.id));
        if let (Some(old), Some(new)) = (previous, observed) {
            if pinned == Some(new.id) && new.id == old.id && new.bounds != old.bounds {
                self.window_perch.support_moved = Some((new.id, now));
            }
        }
        self.window_perch.last_window = observed;
        if let Some(window_id) = pinned {
            let target = observed.and_then(|w| self.visible_landing(w, self.window_perch.anchor));
            // A new window can briefly cover the old edge before its own frame stabilizes.
            if target.is_none()
                && observed.is_some()
                && self.window_perch.openings.iter().any(|next| {
                    Some(next.id) != pinned && now.saturating_duration_since(next.stable) < OPEN_SETTLE
                })
            {
                return;
            }
            let ground = self.perch_world();
            if let Some(p) = &mut self.stage.window_perch {
                if let Some(t) = target {
                    self.window_perch.support_work = Some(t.work);
                    p.set_safe_x(Some(t.safe_x));
                    p.follow_route(t.rail, t.approach);
                    if committed_to_support(*p) {
                        let contact_obscured =
                            observed.zip(ground).is_some_and(|(window, (feet, _, scale))| {
                                let contact = if p.on_rail() {
                                    rail_contact_rect(window, feet[0], scale, p.offset()[0])
                                } else if p.phase() == pawkit_pet::window_perch::PerchPhase::Spring {
                                    spring_contact_rect(window, t.contact)
                                } else {
                                    wall_contact_rect(window, feet, scale, p.offset())
                                };
                                !perch::exposed(window.id, contact)
                            });
                        if p.on_rail() {
                            let leaving = transferring
                                || self.bag_play.busy()
                                || self.window_perch.deferred.is_some();
                            p.set_rail_obscured(contact_obscured, leaving);
                        } else if contact_obscured {
                            self.lose_perch_support();
                        }
                    }
                } else {
                    if observed.is_none() && perch::withdrawn(window_id) {
                        self.discard_window_trails(window_id);
                    }
                    self.lose_perch_support();
                }
            } else if let Some(pending) = self.window_perch.waiting {
                if let Some(t) = target.filter(|_| now < pending.until) {
                    if self.ready_for_perch() {
                        self.start_perch(t);
                    }
                } else {
                    self.window_perch.waiting = None;
                }
            }
            return;
        }
        let Some(mut w) = observed else {
            self.window_perch.invitation = Invitation::default();
            perch::release_window_move();
            return;
        };
        let Some((ground, _, scale)) = self.perch_world() else {
            return;
        };
        w.moving |= self.window_perch.invitation.origin.is_some()
            && crate::shell::native_stage::is_primary_mouse_down();
        let confirmed = self.window_perch.invitation.sample(now, w, ground, scale);
        if confirmed
            && idle_for_invitation(self.stage.behavior.phase, self.stage.behavior.current)
            && self.stage.behavior.active_sitting_action.is_none()
            && self.active_drawer.is_none()
        {
            if let Some(s) = self.visible_landing(w, None) {
                self.window_perch.invitation = Invitation::default();
                self.approach_perch(s, now, PerchTrigger::Move);
            }
        }
        if self.window_perch.invitation.window().is_none() {
            perch::release_window_move();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unobstructed_landing(
        window: LedgeWindow,
        ground: [i32; 2],
        scale: f64,
        anchor: Option<Anchor>,
        walking_x: f64,
    ) -> Option<Landing> {
        choose_landing(window, ground, scale, anchor, walking_x, |_| true)
    }

    fn fixture(dpi: f64, left: i32) -> (LedgeWindow, [i32; 2]) {
        let p = |v: f64| (v * dpi).round() as i32;
        (
            LedgeWindow {
                id: WindowId {
                    handle: 1,
                    process: 2,
                },
                bounds: [left + p(100.0), p(430.0), left + p(630.0), p(680.0)],
                work: [left, 0, left + p(1000.0), p(800.0)],
                moving: false,
            },
            [left + p(420.0), p(550.0)],
        )
    }
    #[test]
    fn an_obstructed_near_edge_can_use_the_other_side() {
        let (mut window, _) = fixture(1.0, 0);
        window.bounds = [240, 200, 760, 640];
        let feet = [200, 530];
        let preferred = unobstructed_landing(window, feet, 1.0, None, 0.0).unwrap();
        assert!(!preferred.anchor.left);

        let route = choose_landing(window, feet, 1.0, None, 0.0, |spot| spot.anchor.left).unwrap();
        assert!(route.anchor.left);
        assert!(matches!(route.approach, Approach::Wall { .. }));
        assert!(route.rail.rest[0] < route.rail.entry_x);

        assert!(choose_landing(window, feet, 1.0, Some(preferred.anchor), 0.0, |spot| {
            spot.anchor.left
        }).is_none());
        assert!(choose_landing(window, feet, 1.0, None, 0.0, |_| false).is_none());
    }

    #[test]
    fn opening_a_transient_panel_keeps_the_normal_window_available() {
        let now = Instant::now();
        let (normal, feet) = fixture(1.0, 0);
        let popup = LedgeWindow {
            id: WindowId { handle: 2, ..normal.id },
            ..normal
        };
        let mut openings = vec![OpenWindow::new(normal.id, now), OpenWindow::new(popup.id, now)];
        let observe = |id| (id == normal.id).then_some(normal);
        let route = |window| unobstructed_landing(window, feet, 1.0, None, 0.0);

        assert!(newest_usable_opening(&mut openings, now, observe, route).is_none());
        let (selected, _) = newest_usable_opening(&mut openings, now + OPEN_SETTLE, observe, route)
            .unwrap();
        assert_eq!(selected.id, normal.id);
        assert_eq!(openings.len(), 2);
        newest_usable_opening(&mut openings, now + OPEN_FRAME_WAIT, observe, route).unwrap();
        assert_eq!(openings.len(), 1);
    }

    #[test]
    fn the_newest_settled_reachable_window_is_preferred() {
        let now = Instant::now();
        let (first, feet) = fixture(1.0, 0);
        let mut latest = LedgeWindow {
            id: WindowId { handle: 2, ..first.id },
            moving: true,
            ..first
        };
        let mut openings = vec![OpenWindow::new(first.id, now), OpenWindow::new(latest.id, now)];
        let route = |window| unobstructed_landing(window, feet, 1.0, None, 0.0);
        let observe = |id| Some(if id == first.id { first } else { latest });

        assert!(newest_usable_opening(&mut openings, now, observe, route).is_none());
        let (selected, _) = newest_usable_opening(&mut openings, now + OPEN_SETTLE, observe, route)
            .unwrap();
        assert_eq!(selected.id, first.id);
        latest.moving = false;
        let observe = |id| Some(if id == first.id { first } else { latest });
        let (selected, _) = newest_usable_opening(
            &mut openings, now + OPEN_SETTLE * 2, observe, route,
        ).unwrap();
        assert_eq!(selected.id, latest.id);
    }

    #[test]
    fn opening_another_window_finishes_the_ascent_and_walk_before_leaving() {
        use pawkit_pet::window_perch::PerchPhase::*;
        for phase in [Spring, Mount, Climb, Crest, Catch, StepIn, Settle] {
            let approach = if phase == Spring {
                Approach::direct(220.0)
            } else {
                Approach::Wall { edge_x: 170.0 }
            };
            let rail = Rail { entry_x: 220.0, rest: [620.0, -250.0], base_gap: 0.0 };
            let mut pet = WindowPerch::on_window(rail, false, approach);
            let (window, feet) = fixture(1.0, 0);
            let target = unobstructed_landing(window, feet, 1.0, None, 0.0).unwrap();
            for _ in 0..2000 {
                if pet.phase() == phase { break; }
                assert!(pet.advance(1.0 / 60.0));
            }
            assert_eq!(pet.phase(), phase);
            assert!(committed_to_support(pet));
            assert!(!transfer_when_grounded(&mut pet, target));
            assert_eq!(pet.phase(), phase);
            let mut reached_end = false;
            let mut redirected = false;
            for _ in 0..3000 {
                if pet.resting() {
                    assert_eq!(pet.offset(), rail.rest);
                    reached_end = true;
                }
                if transfer_when_grounded(&mut pet, target) {
                    assert!(reached_end && pet.offset()[1].abs() < 0.01);
                    redirected = true;
                    break;
                }
                assert!(pet.advance(1.0 / 60.0));
            }
            assert!(redirected, "failed to transfer after {phase:?}");
        }
    }

    #[test]
    fn replacement_window_chooses_its_nearest_edge_from_the_walking_cat() {
        for scale in [0.4, 1.0, 1.5] {
            let (mut w, mut ground) = fixture(scale, -1600);
            let shift = (100.0 * scale).round() as i32;
            w.bounds[0] += shift;
            w.bounds[2] += shift;
            ground[0] = w.bounds[0] - (80.0 * scale) as i32;
            let old = unobstructed_landing(w, ground, scale, None, 0.0).unwrap();
            let new = unobstructed_landing(w, ground, scale, None, 710.0).unwrap();
            assert!(!old.anchor.left && new.anchor.left);
            assert!(new.rail.entry_x > old.rail.entry_x);
        }
    }

    #[test]
    fn withdrawn_invitation_does_not_send_a_resting_cat_to_its_usual_station() {
        use pawkit_pet::behavior::Behavior;
        let mut b = Behavior::new(17, pawkit_core::Personality::Gentle);
        b.automatic = false;
        b.request(Activity::FrontSit);
        b.advance(30.0);
        b.relocate_stationary_x(180.0);
        assert_eq!(b.x, 180.0);
        b.prepare_for_window_perch();
        for _ in 0..400 {
            b.advance(1.0 / 60.0);
            assert!((b.x - 180.0).abs() < 1.0);
        }
        assert_eq!(b.phase, Phase::Rest);
        assert_eq!(b.current, Activity::FrontSit);
    }

    #[test]
    fn paws_lock_on_same_physical_rail_for_either_side_and_negative_monitors() {
        for (dpi, origin) in [(1.0, 0), (1.5, -1800), (1.25, -1440)] {
            for x in [205.0, 460.0] {
                let (mut w, mut g) = fixture(dpi, origin);
                g[0] = origin + (x * dpi) as i32;
                let l = unobstructed_landing(w, g, dpi, None, 0.0).unwrap();
                w.bounds[1] += 4;
                w.bounds[0] += 3;
                w.bounds[2] += 9;
                let next = unobstructed_landing(w, g, dpi, Some(l.anchor), 0.0).unwrap();
                let entry = f64::from(g[0]) + next.rail.entry_x * dpi;
                assert!((entry - f64::from(next.contact[0])).abs() <= 1.0);
                assert_eq!((f64::from(g[1]) + next.rail.rest[1] * dpi).round() as i32, w.bounds[1]);
                let far = if next.anchor.left { w.bounds[0] } else { w.bounds[2] };
                let rest_x = f64::from(g[0]) + next.rail.rest[0] * dpi;
                assert!(((rest_x - f64::from(far)).abs() / dpi - (STANCE + 8.)).abs() < 0.01);
            }
        }
    }
    #[test]
    fn rail_reaches_the_far_visible_end_even_on_wide_windows() {
        for scale in [0.4, 1., 1.75] {
            for left in [false, true] {
                let mut w = fixture(1., 0).0;
                w.work = [-2400, 0, 0, 1600];
                w.bounds = [-2040, 350, -360, 910];
                let ground = [if left { -180 } else { -2220 }, 600];
                let full = unobstructed_landing(w, ground, scale, None, 0.).unwrap();
                assert_eq!(full.anchor.left, left);
                assert!(((full.rail.entry_x - full.rail.rest[0]).abs() - (1680. / scale - 2. * (STANCE + 8.))).abs() < 0.01);
                if left { w.bounds[0] -= 800; } else { w.bounds[2] += 800; }
                let clipped = unobstructed_landing(w, ground, scale, None, 0.).unwrap();
                let expected = if left { -2400. + SCREEN_BODY_MARGIN * scale } else { -SCREEN_BODY_MARGIN * scale };
                assert!((f64::from(ground[0]) + clipped.rail.rest[0] * scale - expected).abs() < 0.01);
                // Dragging the clipped window inward carries the cat smoothly with it.
                let inward = if left { 35 } else { -35 };
                w.bounds[0] += inward;
                w.bounds[2] += inward;
                let carried = unobstructed_landing(w, ground, scale, Some(clipped.anchor), 0.).unwrap();
                assert!(((carried.rail.rest[0] - clipped.rail.rest[0]) * scale - f64::from(inward)).abs() < 0.01);
                // Dragging the window further off-screen clamps the cat inside the monitor work area.
                let outward = -inward * 3;
                w.bounds[0] += outward;
                w.bounds[2] += outward;
                let clamped = unobstructed_landing(w, ground, scale, Some(clipped.anchor), 0.).unwrap();
                let clamped_x = f64::from(ground[0]) + clamped.rail.rest[0] * scale;
                assert!(clamped_x >= -2400. + SCREEN_BODY_MARGIN * scale - 0.01);
                assert!(clamped_x <= -SCREEN_BODY_MARGIN * scale + 0.01);
            }
        }
    }
    #[test]
    fn ground_takeoff_precedes_the_outer_frame_on_both_sides_at_all_pet_sizes() {
        for scale in [0.4, 0.6, 1.0, 1.5] {
            let mut window = fixture(1., 0).0;
            window.bounds = [230, 300, 700, 540];
            for gx in [40, 310, 640, 900] {
                let ground = [gx, 330];
                let landing = unobstructed_landing(window, ground, scale, None, 0.0).unwrap();
                let dir = if landing.anchor.left { -1. } else { 1. };
                let edge = if landing.anchor.left { 700. } else { 230. };
                let Approach::Jump { from_x } = landing.approach else { panic!("low ledge") };
                let toe = f64::from(gx) + (from_x + dir * FOREPAW_FROM_CENTER) * scale;
                assert!((edge - toe) * dir >= 25.9 * scale);
                assert!((landing.rail.rest[0] - landing.rail.entry_x) * dir >= 100.0);
            }
        }
    }

    #[test]
    fn height_selects_the_motion_and_high_windows_need_a_real_reachable_side() {
        for (dpi, origin) in [(1.0, 0), (1.5, -1800)] {
            let (mut w, mut g) = fixture(dpi, origin);
            let px = |p: f64| (p * dpi).round() as i32;
            g[0] = origin + px(85.);
            w.bounds = [origin + px(530.), px(430.), origin + px(960.), px(665.)];
            assert!(
                matches!(unobstructed_landing(w, g, dpi,None,0.0).unwrap().approach,Approach::Jump{from_x}
                    if f64::from(g[0]) + (from_x + FOREPAW_FROM_CENTER) * dpi < f64::from(w.bounds[0]))
            );
            w.bounds[1] = px(200.);
            let high = unobstructed_landing(w, g, dpi, None, 0.0).unwrap();
            assert!(
                matches!(high.approach,Approach::Wall{edge_x} if (edge_x-(f64::from(w.bounds[0]-g[0])/dpi)).abs()<0.01)
            );
            w.bounds[3] = px(310.);
            assert!(unobstructed_landing(w, g, dpi, None, 0.0).unwrap().rail.base_gap > 0.0);
            // Raising an occupied window does not take the rail away from a resting cat.
            assert!(unobstructed_landing(w, g, dpi, Some(high.anchor), 0.0).is_some());
            w.bounds = [origin, px(200.), origin + px(1000.), px(665.)];
            assert!(unobstructed_landing(w, g, dpi, None, 0.0).is_none());
        }
    }

    #[test]
    fn moving_a_ledge_across_two_screens_keeps_its_feet_at_the_physical_window() {
        use crate::shell::native_stage::{resolve_desktop_placement_with_extra, WORLD_GROUND_Y};
        use eframe::egui::{pos2, Rect};
        let home = (0, 0, 1920, 1040);
        let ground = [900, 670];
        let world_x = 410.0;
        for ppp in [0.4f32, 1., 1.5] {
            for (monitor, feet) in [
                ([-1600, -90, 0, 810], [-510, 220]),
                ([1920, 50, 3200, 1030], [2380, 340]),
            ] {
                let (origin, span) = perch_desktop_span(home, monitor, ground, world_x, ppp);
                let x = world_x + (feet[0] - ground[0]) as f32 / ppp;
                let y = WORLD_GROUND_Y + (feet[1] - ground[1]) as f32 / ppp;
                let fur = Rect::from_min_max(pos2(x - 145., y - 205.), pos2(x + 145., y + 6.));
                let (_, view, (l, t, w, h)) = resolve_desktop_placement_with_extra(
                    Some(origin), world_x, false, ppp.min(1.25), false, Some(fur), ppp, span,
                );
                assert!(l <= feet[0] && feet[0] < l+w && t <= feet[1] && feet[1] < t+h);
                let painted = [l + ((x-view.cam_x)*ppp).round() as i32, t + ((y-view.cam_y)*ppp).round() as i32];
                assert!((painted[0]-feet[0]).abs() <= 1 && (painted[1]-feet[1]).abs() <= 1);
            }
        }
    }

    #[test]
    fn calm_awake_poses_can_accept_invitations_without_interrupting_an_activity() {
        use Activity::*;
        for activity in [FrontSit, Crouch, Stroll] {
            assert!(idle_for_invitation(Phase::Rest, activity));
            assert!(!idle_for_invitation(Phase::Walking, activity));
            assert!(!idle_for_invitation(Phase::Performing, activity));
        }
        for activity in [Drink, Eat, Play, Roll, BedSleep, GroundSleep] {
            assert!(!idle_for_invitation(Phase::Rest, activity));
        }
    }

    #[test]
    fn prop_free_menu_commands_can_be_performed_on_the_window() {
        use crate::config::SittingAction;
        use StageCommand::*;
        for (activity, pose) in [
            (Activity::Crouch, PerchRest::Crouch), (Activity::GroundSleep, PerchRest::Sleep),
            (Activity::FrontSit, PerchRest::Sit), (Activity::Roll, PerchRest::Roll),
        ] {
            assert_eq!(RequestActivity(activity).ledge_action(), Some(LedgeAction::Rest(pose)));
        }
        for action in SittingAction::ALL {
            let Some(LedgeAction::Rest(pose)) = RequestSittingAction(action).ledge_action() else { panic!("missing gesture") };
            assert_eq!(pose.clip(), action.clip_name());
        }
        assert_eq!(RequestGroom.ledge_action(), Some(LedgeAction::Rest(PerchRest::Groom)));
        assert_eq!(TriggerCatStretchOnly.ledge_action(), Some(LedgeAction::Rest(PerchRest::Stretch)));
        assert_eq!(RequestWakeStrollShowcase.ledge_action(), Some(LedgeAction::Walk));
        assert_eq!(RequestActivity(Activity::Stroll).ledge_action(), Some(LedgeAction::Walk));
        for action in [Activity::Drink, Activity::Eat, Activity::Play, Activity::BedSleep] {
            assert!(RequestActivity(action).ledge_action().is_none());
        }
        assert!(DrinkWater.ledge_action().is_none());
        assert!(RequestStretch.ledge_action().is_none());
    }

    #[test]
    fn short_native_drag_still_invites_and_a_click_without_travel_stays_idle() {
        let now = Instant::now();
        let (origin, g) = fixture(1.0, 0);
        let mut drag = Invitation::from_native_move(now, origin);
        let mut end = origin;
        end.bounds[1] += 60;
        end.bounds[3] += 60;
        assert!(!drag.sample(now + Duration::from_millis(120), end, g, 1.0));
        assert!(drag.sample(now + Duration::from_millis(721), end, g, 1.0));
        assert!(drag.settled_since.is_none());
        assert_eq!(drag.window(), Some(origin.id));
        assert!(drag.sample(now + Duration::from_secs(3), end, g, 1.0));
        assert!(!drag.sample(now + Duration::from_secs(13), end, g, 1.0));
        assert_eq!(drag.window(), None);

        let mut click = Invitation::from_native_move(now, origin);
        assert!(!click.sample(now + SETTLE, origin, g, 1.0));
        assert!(click.settled_since.is_none());
    }

    #[test]
    fn only_moving_closer_then_settling_invites_once() {
        let now = Instant::now();
        let (mut w, g) = fixture(1.0, 0);
        let mut i = Invitation::default();
        assert!(!i.sample(now, w, g, 1.0));
        assert!(!i.sample(now + Duration::from_secs(2), w, g, 1.0));
        w.bounds[1] += 30;
        w.bounds[3] += 30;
        w.moving = true;
        assert!(!i.sample(now + Duration::from_secs(3), w, g, 1.0));
        w.moving = false;
        assert!(!i.sample(now + Duration::from_millis(3500), w, g, 1.0));
        assert!(i.sample(now + Duration::from_millis(3601), w, g, 1.0));
        assert!(i.sample(now + Duration::from_secs(5), w, g, 1.0));
        w.id.handle = 2;
        assert!(!i.sample(now + Duration::from_secs(8), w, g, 1.0));
        w.bounds[1] += 18;
        w.bounds[3] += 18;
        assert!(!i.sample(now + Duration::from_secs(9), w, g, 1.0));
        assert!(!i.sample(now + Duration::from_secs(10), w, g, 1.0));
    }

    #[test]
    fn horizontal_drag_can_invite_a_cat_that_is_already_below_the_window() {
        let now = Instant::now();
        let (origin, g) = fixture(1.0, 0);
        let mut end = origin;
        end.bounds[0] += 150;
        end.bounds[2] += 150;
        assert!((origin.bounds[0]..origin.bounds[2]).contains(&g[0]));
        assert!((end.bounds[0]..end.bounds[2]).contains(&g[0]));
        assert!(moved_toward_pet(origin, end, g, 1.0));
        assert!(!moved_toward_pet(end, origin, g, 1.0));

        let key_up = now + Duration::from_millis(700);
        let mut drag = Invitation::from_native_move(now, origin);
        end.moving = true;
        assert!(!drag.sample(now + Duration::from_millis(100), end, g, 1.0));
        assert!(!drag.sample(key_up, end, g, 1.0));
        end.moving = false;
        assert!(!drag.sample(key_up + Duration::from_millis(50), end, g, 1.0));
        assert!(drag.sample(key_up + SETTLE, end, g, 1.0));
        end.bounds[2] += 100;
        assert!(!moved_toward_pet(origin, end, g, 1.0));
    }

    #[test]
    fn wall_and_spring_contact_rects_clamp_to_window_frame() {
        let (window, ground) = fixture(1.0, 0);
        // bounds = [100, 430, 630, 680], ground = [420, 550]
        assert_eq!(
            wall_contact_rect(window, ground, 1.0, [-400.0, 200.0]),
            [100, 679, 101, 680]
        );
        assert_eq!(
            wall_contact_rect(window, ground, 1.0, [400.0, -400.0]),
            [629, 430, 630, 431]
        );
        assert_eq!(
            wall_contact_rect(window, ground, 1.0, [-320.0, -50.0]),
            [100, 500, 101, 501]
        );
        assert_eq!(
            spring_contact_rect(window, [630, 430]),
            [629, 430, 630, 431]
        );
    }

    #[test]
    fn temporary_fullscreen_overlay_suspends_perch_without_dropping_unless_host_withdrawn() {
        let rail = Rail {
            entry_x: -100.0,
            rest: [-600.0, -200.0],
            base_gap: 0.0,
        };
        let mut pet = Some(WindowPerch::on_window(
            rail,
            true,
            Approach::Jump { from_x: 0.0 },
        ));
        // Advance until the cat is resting on the top-left of the window.
        for _ in 0..2000 {
            if pet.as_ref().is_some_and(WindowPerch::resting) {
                break;
            }
            assert!(pet.as_mut().unwrap().advance(1.0 / 60.0));
        }
        assert!(pet.as_ref().unwrap().resting());
        let saved_offset = pet.as_ref().unwrap().offset();

        // Screenshot fullscreen overlay appears: perch is preserved and paused on rail, not cleared.
        assert!(!suspend_perch_during_fullscreen(&mut pet, SupportChange::ZOrder));
        assert!(pet.is_some());
        assert!(pet.as_ref().unwrap().paused_on_rail());
        assert!(pet.as_mut().unwrap().advance(0.5));
        assert_eq!(pet.as_ref().unwrap().offset(), saved_offset);

        // Screenshot overlay closes: un-obscuring resumes seamlessly in place.
        pet.as_mut().unwrap().set_rail_obscured(false, false);
        assert!(pet.as_ref().unwrap().resting());
        assert_eq!(pet.as_ref().unwrap().offset(), saved_offset);

        // Only if the underlying host window was actually closed/minimized should we clear.
        assert!(suspend_perch_during_fullscreen(&mut pet, SupportChange::Withdrawn));
    }

    #[test]
    fn window_against_screen_edge_keeps_full_cat_body_inside_work_area_even_while_dragged_offscreen() {
        let scale = 1.05;
        let work = [0, 0, 2560, 1528];
        let ground = [1975, 1148];
        // Window flush against the left monitor edge (like WeChat snapped/placed on the left).
        let mut w = LedgeWindow {
            id: WindowId { handle: 9, process: 3 },
            bounds: [0, 240, 1300, 1100],
            work,
            moving: false,
        };
        let landing = unobstructed_landing(w, ground, scale, None, 0.0).unwrap();
        // Must climb from the open right edge rather than squeezing off the left edge.
        assert!(landing.anchor.left);
        let rest_px = f64::from(ground[0]) + landing.rail.rest[0] * scale;
        let min_safe_px = SCREEN_BODY_MARGIN * scale;
        let max_safe_px = 2560.0 - SCREEN_BODY_MARGIN * scale;
        assert!((rest_px - min_safe_px).abs() < 0.01);

        // Dragging the same window partially past the left screen edge while perched must not
        // push the cat outside the monitor.
        w.bounds = [-140, 240, 1160, 1100];
        let dragged = unobstructed_landing(w, ground, scale, Some(landing.anchor), 0.0).unwrap();
        let dragged_rest_px = f64::from(ground[0]) + dragged.rail.rest[0] * scale;
        let dragged_entry_px = f64::from(ground[0]) + dragged.rail.entry_x * scale;
        assert!(dragged_rest_px >= min_safe_px - 0.01);
        assert!(dragged_entry_px <= max_safe_px + 0.01);

        // Dragging the window almost completely off-screen releases the perch cleanly.
        w.bounds = [-1150, 240, 150, 1100];
        assert!(unobstructed_landing(w, ground, scale, Some(landing.anchor), 0.0).is_none());

        // Pushing a window too close to the top of the monitor prevents clipping the cat's head.
        w.bounds = [300, 120, 1500, 900];
        assert!(unobstructed_landing(w, ground, scale, None, 0.0).is_none());
        w.bounds = [300, 80, 1500, 900];
        assert!(unobstructed_landing(w, ground, scale, Some(landing.anchor), 0.0).is_none());

        // Symmetric check against the right monitor edge.
        w.bounds = [1260, 240, 2560, 1100];
        let right_landing = unobstructed_landing(w, ground, scale, None, 0.0).unwrap();
        assert!(!right_landing.anchor.left);
        let right_rest_px = f64::from(ground[0]) + right_landing.rail.rest[0] * scale;
        assert!((right_rest_px - max_safe_px).abs() < 0.01);
    }
}
