use super::{
    resolved_cat_screen_anchor, Activity, CompanionApp, Phase, StageCommand, COMPACT_X_OFFSET,
};
use crate::shell::env_sense::perch::{self, LedgeWindow, WindowId};
use pawkit_pet::window_perch::{Approach, Rail, WindowPerch, CLIP, FOREPAW_FROM_CENTER, MAX_DIRECT_RISE, MAX_WALL_GAP, STANCE};
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(600);
const OPEN_SETTLE: Duration = Duration::from_millis(280);
const COOLDOWN: Duration = Duration::from_secs(600);

#[derive(Clone, Copy)]
struct Anchor {
    window: WindowId,
    fraction: f64,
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
}

fn landing(
    w: LedgeWindow,
    ground: [i32; 2],
    work: [i32; 4],
    scale: f64,
    anchor: Option<Anchor>,
    walking_x: f64,
) -> Option<Landing> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let [x, top, right, bottom] = w.bounds.map(f64::from);
    let [gx, gy] = ground.map(f64::from);
    let [wl, wt, wr, _] = w.work.map(f64::from);
    let width = (right - x) / scale;
    let rise = (gy - top) / scale;
    if width <= 0.0 || bottom <= top {
        return None;
    }
    let attached = anchor.is_some();
    // A resting cat belongs to this window, including when it crosses monitors or
    // passes behind another app. Reachability is an entry condition only.
    let visible = [x.max(wl), right.min(wr)];
    let clearance = (visible[1] - visible[0]) / scale;
    if !attached && (work[2] <= work[0] || clearance < 2.0 * STANCE + 8.0
        || top - wt < 12.0 * scale || (bottom - top) < 42.0 * scale) {
        return None;
    }
    let margin = STANCE + 8.0;
    let side_room = |left: bool| if left { wr - right } else { x - wl };
    let outside = FOREPAW_FROM_CENTER + 26.0;
    let feet_x = gx + walking_x * scale;
    let preferred_left = (feet_x - right).abs() < (feet_x - x).abs();
    let left = if let Some(a) = anchor {
        a.left
    } else if side_room(preferred_left) >= outside * scale {
        preferred_left
    } else if side_room(!preferred_left) >= outside * scale {
        !preferred_left
    } else {
        // A cat may stand partly beyond the monitor; its takeoff feet must still be visible.
        let best = side_room(true) > side_room(false);
        if side_room(best) < (STANCE + 3.0) * scale { return None; }
        best
    };
    let dir = if left { -1.0 } else { 1.0 };
    let edge = if left { right } else { x };
    let run = (width - 2.0 * margin).clamp(0.0, 188.0);
    // Both feet fit first, then the cat strolls further along the top.
    let inset = margin.min(width * 0.5);
    let midpoint = (x + right) * 0.5;
    let entry = if width <= 2.0 * margin { midpoint } else { edge + dir * inset * scale };
    let resting_x = match anchor {
        Some(_) if width <= 2.0 * margin => midpoint,
        Some(a) => (x + a.fraction * (right - x)).clamp(x + inset * scale, right - inset * scale),
        None => {
            let limit = if left { visible[0] + inset * scale } else { visible[1] - inset * scale };
            let length = ((limit - entry) * dir / scale).clamp(0.0, run);
            entry + dir * length * scale
        }
    };
    let via_edge = anchor.map_or(rise > MAX_DIRECT_RISE, |a| a.via_edge);
    let edge_x = (edge - gx) / scale;
    let approach = if via_edge {
        Approach::Wall { edge_x }
    } else {
        // The ground run ends OUTSIDE the frame, regardless of where the rail walk finishes.
        Approach::Jump { from_x: edge_x - dir * outside.min(side_room(left).max(0.0) / scale) }
    };
    let gap = (gy - bottom) / scale;
    let base_gap = if gap > MAX_WALL_GAP {
        (gap + 10.0).min((rise - 2.0 * STANCE - 12.0).max(0.0))
    } else {
        0.0
    };
    Some(Landing {
        anchor: Anchor { window: w.id, fraction: (resting_x - x) / (right - x), left, via_edge },
        rail: Rail { entry_x: (entry - gx) / scale, rest: [(resting_x - gx) / scale, -rise], base_gap },
        approach,
        contact: [entry.round() as i32, w.bounds[1]],
        work: w.work,
    })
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
    settled_since: Option<Instant>,
    start_distance: Option<f64>,
    moved_closer: bool,
    user_moved: bool,
}
impl Invitation {
    fn from_native_move(now: Instant, window: LedgeWindow) -> Self {
        Self {
            previous: Some(window),
            settled_since: Some(now),
            user_moved: true,
            ..Default::default()
        }
    }

    fn sample(&mut self, now: Instant, window: LedgeWindow, ground: [i32; 2], scale: f64) -> bool {
        let previous = self.previous.replace(window);
        let Some(previous) = previous.filter(|p| p.id == window.id) else {
            self.start_distance = None;
            self.settled_since = None;
            self.moved_closer = false;
            self.user_moved = window.moving;
            return false;
        };
        let distance = |r: [i32; 4]| {
            let x = (ground[0] as f64).clamp(r[0] as f64, r[2] as f64);
            (x - ground[0] as f64).hypot((r[1] - ground[1]) as f64)
        };
        self.user_moved |= window.moving || previous.moving;
        let moved = previous.bounds != window.bounds;
        if moved {
            let start = *self
                .start_distance
                .get_or_insert_with(|| distance(previous.bounds));
            // Width-only changes and switching to an already nearby window are not invitations.
            let translated =
                previous.bounds[0] != window.bounds[0] || previous.bounds[1] != window.bounds[1];
            let size = |r: [i32; 4]| (r[2] - r[0], r[3] - r[1]);
            if translated && size(previous.bounds) == size(window.bounds) {
                self.moved_closer = distance(window.bounds) + 10.0 * scale < start;
            }
            self.settled_since = Some(now);
        }
        if window.moving {
            self.settled_since = Some(now);
            return false;
        }
        if self
            .settled_since
            .is_some_and(|t| now.duration_since(t) >= SETTLE)
        {
            self.settled_since = None;
            self.start_distance = None;
            let moved = std::mem::take(&mut self.user_moved);
            return std::mem::take(&mut self.moved_closer) && moved;
        }
        false
    }
}

#[derive(Clone, Copy)]
struct PendingPerch {
    window: WindowId,
    until: Instant,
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

#[derive(Default)]
pub(super) struct PerchController {
    invitation: Invitation,
    opening: Option<OpenWindow>,
    anchor: Option<Anchor>,
    support_work: Option<[i32; 4]>,
    waiting: Option<PendingPerch>,
    last_sample: Option<Instant>,
    last_window: Option<LedgeWindow>,
    last_auto: Option<Instant>,
    deferred: Option<StageCommand>,
    dragging: bool,
}

impl CompanionApp {
    pub(super) fn preparing_window_perch(&self) -> bool {
        self.window_perch.waiting.is_some()
    }

    fn perch_available(&self) -> bool {
        self.settings.window_perch_enabled
            && self.stage.atlas.has_clip(CLIP)
            && self.daily_pet_actions()
            && !self.user_hidden
            && !self.main_fullscreen_hidden
            && !self.pure_capsule_mode
            && !self.health.pomo.focus_session_active()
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
    pub fn pet_excursion_screen_span(&self) -> Option<([f32; 2], (i32, i32, i32, i32))> {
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
        let walking_x = self.stage.window_perch.map_or(0.0, |p| p.offset()[0]);
        let spot = landing(window, ground, work, scale, anchor, walking_x)?;
        if anchor.is_some() && self.stage.window_perch.is_some_and(|p| p.on_rail()) {
            return Some(spot);
        }
        let [x, y] = spot.contact;
        let side = (18.0 * scale).ceil() as i32;
        if !perch::exposed(window.id, [x - side, y - side, x + side, y + 3]) { return None; }
        if matches!(spot.approach, Approach::Wall { .. }) {
            let edge = if spot.anchor.left { window.bounds[2] } else { window.bounds[0] };
            let bottom = window.bounds[3].min(ground[1]);
            if !perch::exposed(window.id, [edge - 2, y + 2, edge + 2, bottom]) { return None; }
        }
        Some(spot)
    }

    pub(super) fn leave_perch_for_bag(&mut self) {
        self.window_perch.opening = None;
        self.window_perch.waiting = None;
        if let Some(perch) = &mut self.stage.window_perch { perch.leave(); }
    }

    fn start_perch(&mut self, target: Landing) {
        self.stage.window_perch = Some(WindowPerch::on_window(target.rail, target.anchor.left, target.approach));
        self.bind_perch(target);
    }

    fn bind_perch(&mut self, target: Landing) {
        self.window_perch.last_sample = None;
        self.window_perch.anchor = Some(target.anchor);
        self.window_perch.support_work = Some(target.work);
        self.window_perch.waiting = None;
        self.window_perch.last_auto = Some(Instant::now());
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

    fn ready_for_perch(&self) -> bool {
        self.stage.behavior.phase == Phase::Rest
            && self.stage.behavior.current == Activity::FrontSit
            && self.stage.behavior.active_sitting_action.is_none()
    }

    fn approach_perch(&mut self, target: Landing, now: Instant) {
        if self.ready_for_perch() {
            self.start_perch(target);
        } else {
            let already_preparing = self.window_perch.waiting.is_some();
            self.window_perch.waiting = Some(PendingPerch {
                window: target.anchor.window,
                until: now + Duration::from_secs(28),
            });
            if !already_preparing {
                self.stage.behavior.prepare_for_window_perch();
            }
        }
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
                self.window_perch.opening = None;
                if let Some(p) = &mut self.stage.window_perch {
                    self.window_perch.deferred = Some(cmd.clone());
                    p.leave();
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
        let last_auto = self.window_perch.last_auto;
        self.stage.window_perch = None;
        self.window_perch = PerchController {
            last_auto,
            ..Default::default()
        };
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

    /// A newly shown application window can invite the cat even when a different window
    /// was just visited. Replace the destination as soon as the feet can change course.
    fn sync_new_window(&mut self, now: Instant) {
        if let Some(id) = perch::take_new_window() {
            if !self.window_perch.anchor.is_some_and(|a| a.window == id)
                && !self.window_perch.waiting.is_some_and(|w| w.window == id)
                && !self.window_perch.opening.is_some_and(|w| w.id == id)
            {
                self.window_perch.opening = Some(OpenWindow {
                    id,
                    bounds: None,
                    stable: now,
                    expires: now + Duration::from_secs(24),
                });
            }
        }
        let Some(mut opening) = self.window_perch.opening else {
            return;
        };
        // Remember a new window during an explicitly invited game; finish the paw stroke first.
        if self.bag_play.busy() {
            opening.expires = now + Duration::from_secs(24);
            self.window_perch.opening = Some(opening);
            return;
        }
        self.egui_ctx
            .request_repaint_after(Duration::from_millis(80));
        if now >= opening.expires {
            self.window_perch.opening = None;
            return;
        }
        // SHOW can precede the application's final styles and DWM frame bounds.
        let Some(w) = perch::observe(Some(opening.id), None) else {
            if now.saturating_duration_since(opening.stable) > Duration::from_secs(2) {
                self.window_perch.opening = None;
            }
            return;
        };
        if opening.bounds != Some(w.bounds) || w.moving {
            opening.bounds = Some(w.bounds);
            opening.stable = now;
            self.window_perch.opening = Some(opening);
            return;
        }
        if now.duration_since(opening.stable) < OPEN_SETTLE
            || self.active_drawer.is_some()
            || self.settings_ui.open
        {
            return;
        }
        // Native observation already excludes maximized, fullscreen and tool windows.
        let Some(t) = self.visible_landing(w, None) else {
            // The owner may still be restoring its size or z-order.
            return;
        };
        // Let the previous landing's deferred user action take priority.
        if self.window_perch.deferred.is_some() {
            self.window_perch.opening = None;
            return;
        }
        if let Some(p) = &mut self.stage.window_perch {
            if p.redirect_on_ground(t.rail, t.anchor.left, t.approach) {
                self.bind_perch(t);
            } else {
                // A jump or a descent must finish before the feet can take a new route.
                opening.expires = now + Duration::from_secs(24);
                self.window_perch.opening = Some(opening);
                if p.landed {
                    p.leave();
                } else if p.tracking() {
                    self.stop_approach_here();
                }
                return;
            }
        } else {
            self.approach_perch(t, now);
        }
        self.window_perch.opening = None;
        self.window_perch.last_window = Some(w);
    }

    pub(super) fn sync_window_perch(&mut self, now: Instant, locked: bool, dragging: bool) {
        let available = !locked && self.perch_available();
        let automatic = self.settings.window_perch_auto && !self.bag_play.busy();
        let on_open = available && self.settings.window_perch_on_open && !dragging;
        perch::watch_new_windows(on_open);
        if !on_open {
            self.window_perch.opening = None;
        }
        let watch_moves = available
            && automatic
            && !dragging
            && self.stage.window_perch.is_none()
            && self.window_perch.waiting.is_none();
        let native_moves = perch::watch_window_moves(watch_moves);
        if !available {
            self.clear_window_perch();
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
        if self.stage.window_perch.is_none() && self.window_perch.anchor.take().is_some() {
            perch::watch_support(None);
            self.window_perch.invitation = Invitation::default();
            if let Some(cmd) = self.window_perch.deferred.take() {
                self.execute_command(chrono::Local::now(), cmd);
            }
        }
        if on_open {
            self.sync_new_window(now);
        }
        if !automatic && !on_open {
            self.window_perch.waiting = None;
        }
        let active = self.stage.window_perch.is_some();
        let pending = self.window_perch.waiting.is_some();
        if !active && !pending && !automatic {
            self.window_perch.invitation = Invitation::default();
            return;
        }
        if !active && !pending && native_moves {
            if let Some(origin) = perch::take_move_start() {
                self.window_perch.invitation = Invitation::from_native_move(now, origin);
                self.window_perch.last_sample = None;
            } else if self.window_perch.invitation.settled_since.is_none() {
                // A stationary window needs no geometry probes and no extra redraws.
                return;
            }
        }
        let stable = self.stage.window_perch.is_some_and(|p| p.resting())
            && self.window_perch.last_window.is_none_or(|w| !w.moving);
        let interval = Duration::from_millis(if stable {
            80
        } else if active || pending {
            16
        } else {
            220
        });
        self.egui_ctx.request_repaint_after(interval);
        let elapsed = self
            .window_perch
            .last_sample
            .map_or(interval, |t| now.saturating_duration_since(t));
        if !perch::take_support_change() && elapsed < interval {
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
        let observed = perch::observe(pinned, previous.map(|w| w.id));
        self.window_perch.last_window = observed;
        if pinned.is_some() {
            let target = observed.and_then(|w| self.visible_landing(w, self.window_perch.anchor));
            // A new window can briefly cover the old edge before its own frame stabilizes.
            if target.is_none() && observed.is_some() && self.window_perch.opening.is_some_and(|next|
                Some(next.id) != pinned && now.saturating_duration_since(next.stable) < OPEN_SETTLE
            ) {
                return;
            }
            if let Some(p) = &mut self.stage.window_perch {
                if let Some(t) = target {
                    self.window_perch.support_work = Some(t.work);
                    p.follow_route(t.rail, t.approach);
                } else if p.landed {
                    p.lost_support();
                } else {
                    self.stop_approach_here();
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
        let Some(w) = observed else {
            self.window_perch.invitation = Invitation::default();
            return;
        };
        let Some((ground, _, scale)) = self.perch_world() else {
            return;
        };
        if self.window_perch.invitation.sample(now, w, ground, scale)
            && idle_for_invitation(self.stage.behavior.phase, self.stage.behavior.current)
            && self.stage.behavior.active_sitting_action.is_none()
            && self.active_drawer.is_none()
            && !self.settings_ui.open
            && self
                .window_perch
                .last_auto
                .is_none_or(|last| now.duration_since(last) >= COOLDOWN)
        {
            if let Some(s) = self.visible_landing(w, None) {
                self.approach_perch(s, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn replacement_window_chooses_its_nearest_edge_from_the_walking_cat() {
        for scale in [0.4, 1.0, 1.5] {
            let (w, mut ground) = fixture(scale, -1600);
            ground[0] = w.bounds[0] - (80.0 * scale) as i32;
            let old = landing(w, ground, w.work, scale, None, 0.0).unwrap();
            let new = landing(w, ground, w.work, scale, None, 710.0).unwrap();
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
                let l = landing(w, g, w.work, dpi, None, 0.0).unwrap();
                w.bounds[1] += 4;
                w.bounds[0] += 3;
                w.bounds[2] += 9;
                let next = landing(w, g, w.work, dpi, Some(l.anchor), 0.0).unwrap();
                let entry = f64::from(g[0]) + next.rail.entry_x * dpi;
                assert!((entry - f64::from(next.contact[0])).abs() <= 1.0);
                assert_eq!((f64::from(g[1]) + next.rail.rest[1] * dpi).round() as i32, w.bounds[1]);
                assert!((l.anchor.fraction - next.anchor.fraction).abs() < 0.004);
            }
        }
    }
    #[test]
    fn ground_takeoff_precedes_the_outer_frame_on_both_sides_at_all_pet_sizes() {
        for scale in [0.4, 0.6, 1.0, 1.5] {
            let mut window = fixture(1., 0).0;
            window.bounds = [230, 270, 700, 510];
            for gx in [40, 310, 640, 900] {
                let ground = [gx, 300];
                let landing = landing(window, ground, window.work, scale, None, 0.0).unwrap();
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
                matches!(landing(w,g,w.work,dpi,None,0.0).unwrap().approach,Approach::Jump{from_x}
                    if f64::from(g[0]) + (from_x + FOREPAW_FROM_CENTER) * dpi < f64::from(w.bounds[0]))
            );
            w.bounds[1] = px(200.);
            let high = landing(w, g, w.work, dpi, None, 0.0).unwrap();
            assert!(
                matches!(high.approach,Approach::Wall{edge_x} if (edge_x-(f64::from(w.bounds[0]-g[0])/dpi)).abs()<0.01)
            );
            w.bounds[3] = px(310.);
            assert!(landing(w, g, w.work, dpi, None, 0.0).unwrap().rail.base_gap > 0.0);
            // Raising an occupied window does not take the rail away from a resting cat.
            assert!(landing(w, g, w.work, dpi, Some(high.anchor), 0.0).is_some());
            w.bounds = [origin, px(200.), origin + px(1000.), px(665.)];
            assert!(landing(w, g, w.work, dpi, None, 0.0).is_none());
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
        assert!(!i.sample(now + Duration::from_secs(5), w, g, 1.0));
        w.id.handle = 2;
        assert!(!i.sample(now + Duration::from_secs(8), w, g, 1.0));
        w.bounds[1] += 18;
        w.bounds[3] += 18;
        assert!(!i.sample(now + Duration::from_secs(9), w, g, 1.0));
        assert!(!i.sample(now + Duration::from_secs(10), w, g, 1.0));
    }
}
