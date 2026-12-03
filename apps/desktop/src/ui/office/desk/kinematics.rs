use super::super::gaze::OfficeGaze;
use super::{
    DeskLayout, Key, OfficeDesk, COMFORTABLE_REACH, DESK_SCALE, HEAD_LOWER_SECS, HEAD_RAISE_SECS,
    KEYS, KEY_SEAT_SECS, MAX_PAW_REACH, MOUSE_PAW, MOUSE_REACH, NAP_LOWER_SECS, NAP_WAKE_SECS,
    PET_CENTER_X, PRESSED_CAP_LIFT, RAISED_CAP_LIFT, SHOULDER_FORWARD, TYPING_GRACE_SECS, UNIT_X,
    WRIST_SWAY,
};
use crate::shell::office_input::OfficeFrame;
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::time::Instant;

impl DeskLayout {
    pub(super) fn paw_wrist(index: usize) -> Pos2 {
        Pos2::new(Self::board_x(Self::paw_column(index), 0.0), -5.5 / DESK_SCALE)
    }

    pub(super) fn paw_home(index: usize) -> Pos2 {
        Self::board_point(Self::paw_column(index), 12.0)
    }

    pub(super) fn paw_nap(index: usize) -> Pos2 {
        Self::board_point(Self::paw_column(index), 24.0)
    }

    fn paw_column(index: usize) -> f32 {
        let side = if index == 0 { -1.0 } else { 1.0 };
        PET_CENTER_X + side * 1.9 * UNIT_X
    }

    pub(super) fn paw_placement(self, index: usize, pose: PawPose, body_x: f32) -> (Pos2, Pos2) {
        let shift = Vec2::new(body_x, 0.0);
        let scale = self.cat_scale();
        let contact = self.to_screen(pose.contact() + shift * (1.0 - pose.extension));
        let root = self.to_screen(Self::paw_wrist(index) + shift);
        let offset = (contact - root) / scale;
        // Let the forearm articulate freely around a planted shoulder within its working area.
        // Only the extending side of the chest rolls slightly forward on a long reach.
        let long_reach = crate::ui::motion::smoothstep(((offset.length() - 36.0) / 17.0).clamp(0.0, 1.0));
        let grip = pose.mouse_grip();
        let mouse_sway = (offset.x.abs() - 18.0).clamp(0.0, WRIST_SWAY);
        let key_sway = WRIST_SWAY * long_reach * (offset.x.abs() / 24.0).min(1.0);
        let sway = egui::lerp(key_sway..=mouse_sway, grip);
        let forward = SHOULDER_FORWARD * long_reach * (1.0 - grip) * pose.extension;
        let wrist = root + Vec2::new(offset.x.signum() * sway, forward) * scale;
        let lift = Vec2::new(0.0, pose.lift * scale);
        let reach = contact - lift - wrist;
        // During a change between distant controls, keep the returning paw attached to the body.
        let limit = MAX_PAW_REACH * scale;
        let toe = wrist + reach * (limit / reach.length().max(limit));
        (wrist, toe + lift)
    }
}

impl OfficeDesk {
    pub(crate) fn set_input(&mut self, input: OfficeFrame) {
        // A pointer effect can span many frames, even after a newer key took over.
        // Remember the yielded mouse event without keeping any key past its visual lifetime.
        self.mouse_yielded_at = input.mouse_activity_at.filter(|&mouse_at| {
            self.mouse_yielded_at == Some(mouse_at)
                || (!input.private_input && input.keys.iter().any(|key| {
                    key.pressed_at >= mouse_at && office_key(key.code).is_some()
                }))
        });
        self.input = input;
    }

    pub(super) fn paw_pose(&self, index: usize) -> PawPose {
        self.paws[index]
            .pose
            .unwrap_or_else(|| PawPose::rest(DeskLayout::paw_home(index)))
    }

    pub(super) fn contacted_keys(&self, layout: DeskLayout) -> [Option<u8>; 2] {
        std::array::from_fn(|index| match self.paws[index].strike {
            Some(Strike::Key(_, code)) if self.key_pressure(index, layout) > 0.0 => Some(code),
            _ => None,
        })
    }

    pub(super) fn key_pressure(&self, index: usize, layout: DeskLayout) -> f32 {
        let paw = &self.paws[index];
        if self.input.private_input || self.nap_progress > 0.0 || !matches!(paw.strike, Some(Strike::Key(..))) {
            return 0.0;
        }
        let Some(pose) = paw.pose.filter(|pose| pose.pressure > 0.0) else { return 0.0; };
        // The reach clamp can leave the fingertips short of a distant key even after the
        // travel animation finishes. Only a paw physically on the cap operates its switch.
        let (_, landing) = layout.paw_placement(index, pose, self.body_x);
        let error = landing.distance(layout.to_screen(pose.contact())) / layout.cat_scale();
        pose.pressure * (1.0 - error / 1.25).clamp(0.0, 1.0)
    }

    fn advance_typing_head(&mut self, typing: bool, mouse_parked: bool, dt: f32, reduced_motion: bool) -> bool {
        let typing = typing && !reduced_motion && !mouse_parked;
        // The previous frame may have been idle before the first keystroke woke the renderer.
        let dt = if typing && self.typing_grace_secs == 0.0 {
            dt.min(1.0 / 60.0)
        } else {
            dt
        };
        self.typing_grace_secs = if reduced_motion || self.input.private_input || mouse_parked {
            0.0
        } else if typing {
            TYPING_GRACE_SECS
        } else {
            (self.typing_grace_secs - dt).max(0.0)
        };

        let previous = self.head_dip;
        self.head_dip = if reduced_motion {
            0.0
        } else if self.typing_grace_secs > 0.0 {
            (previous + dt / HEAD_LOWER_SECS).min(1.0)
        } else {
            (previous - dt / HEAD_RAISE_SECS).max(0.0)
        };
        self.head_dip != previous || (!typing && self.typing_grace_secs > 0.0)
    }

    pub(crate) fn advance(&mut self, layout: DeskLayout, dt: f32, reduced_motion: bool) -> bool {
        let napping = self.nap_portraits.is_some() && self.input.idle_long_enough_to_nap
            && self.input.keys.is_empty() && !self.input.pointer_active;
        let previous_nap = self.nap_progress;
        self.nap_progress = if reduced_motion {
            if napping { 1.0 } else { 0.0 }
        } else if napping {
            (previous_nap + dt / NAP_LOWER_SECS).min(1.0)
        } else {
            (previous_nap - dt / NAP_WAKE_SECS).max(0.0)
        };
        if napping {
            // A mouse contact from before falling asleep is no longer active after waking.
            self.mouse_yielded_at = self.input.mouse_activity_at;
        }
        let nap = crate::ui::motion::smoothstep(self.nap_progress);
        let rest_on_mouse = self.jinbao_art() && self.last_typing_press.is_none() && self.input.mouse_activity_at.is_none()
            && self.input.keys.is_empty() && self.typing_grace_secs == 0.0 && !self.input.private_input;
        let finishing_key = self.paws.iter().any(|paw| paw.committed_key.is_some());
        let mouse_parked = !napping && ((rest_on_mouse && !finishing_key) || (self.input.mouse_activity_at.is_some()
            && self.mouse_yielded_at != self.input.mouse_activity_at));
        let requested = reach_targets(layout, &self.input, mouse_parked);
        let mut targets = std::array::from_fn(|index| {
            self.paws[index].choose_target(requested[index], &self.input, napping, reduced_motion)
        });
        let [first, second] = if mouse_parked { [MOUSE_PAW, 1 - MOUSE_PAW] } else { contact_order(targets) };
        if let (Some(lead), Some(other)) = (targets[first], targets[second]) {
            let lead = lean_range(first, lead.pose());
            let other = lean_range(second, other.pose());
            if intersect_ranges(lead, layout.body_limits)
                .and_then(|range| intersect_ranges(range, other)).is_none()
            {
                // Two widely separated controls still light up, but the paws share one posture.
                targets[second] = None;
            }
        }
        let mut moving = self.nap_progress != previous_nap
            || self.input.pointer_active
            || self.input.keys.iter().any(|key| !key.held);
        let poses: [_; 2] = std::array::from_fn(|index| {
            let home = DeskLayout::paw_home(index).lerp(DeskLayout::paw_nap(index), nap);
            let (pose, animating) = self.paws[index].step(
                targets[index], home, dt, reduced_motion,
            );
            moving |= animating;
            pose
        });
        let jinbao = self.jinbao_art();
        // Prepare only as much torso travel as the planted wrists actually require.
        // Adjacent keys inside the current reach leave the chest where it is.
        let reach = |index: usize| {
            let pose = if jinbao { targets[index].map(PawContact::pose).unwrap_or(poses[index]) }
                else { poses[index] };
            lean_range(index, pose)
        };
        let lead_range = reach(first);
        let limits = layout.body_limits;
        let range = intersect_ranges(limits, lead_range).unwrap_or_else(|| {
            let edge = 0.0_f32.clamp(lead_range[0], lead_range[1]).clamp(limits[0], limits[1]);
            [edge, edge]
        });
        let range = intersect_ranges(range, reach(second)).unwrap_or(range);
        let keyboard = targets.iter().flatten().any(|contact| matches!(contact.strike, Strike::Key(..)));
        let using_mouse = targets[MOUSE_PAW].is_some_and(|contact| !matches!(contact.strike, Strike::Key(..)));
        let neutral = if jinbao && (using_mouse || napping) { -54.0 }
            else if keyboard || jinbao { self.body_x } else { 0.0 };
        let goal = neutral.clamp(range[0], range[1]);
        let previous_x = self.body_x;
        self.body_x = if reduced_motion || !jinbao { goal } else {
            let delta = goal - previous_x;
            let travel = if using_mouse { 360.0 } else { 280.0 } * dt;
            previous_x + delta.clamp(-travel, travel)
        };
        let shifting = (self.body_x - goal).abs() > 0.01;
        moving |= jinbao && !reduced_motion && shifting;
        for (index, pose) in poses.iter().enumerate() {
            if self.paws[index].committed_key.is_some() && pose.pressure >= 1.0 {
                // A first reach from the mouse can outlast the wrist arc. Finish the one
                // stroke in flight when it actually lands, or once the edge prevents reaching it.
                if self.key_pressure(index, layout) >= 0.99 || (!shifting && self.nap_progress == 0.0) {
                    self.paws[index].committed_key = None;
                    moving |= !reduced_motion;
                }
            }
        }

        let latest_key = (!self.input.private_input).then(|| {
            self.input.keys.iter().filter_map(|press| office_key(press.code).map(|key| (press.pressed_at, key)))
                .max_by_key(|(pressed_at, _)| *pressed_at)
        }).flatten();
        // Released keys stay in the input frame for their glow. Count a quick tap
        // once, so that afterglow does not add a second delay before looking up.
        let new_press = latest_key.is_some_and(|(at, _)| self.last_typing_press.is_none_or(|seen| at > seen));
        if new_press {
            self.last_typing_press = latest_key.map(|(at, _)| at);
        }
        let typing = self.nap_progress == 0.0 && (new_press || (!self.input.private_input
            && self.input.keys.iter().any(|press| press.held && office_key(press.code).is_some())));
        moving |= self.advance_typing_head(typing, mouse_parked, dt, reduced_motion);
        if reduced_motion {
            self.gaze = OfficeGaze::default();
        } else {
            let direction = latest_key.filter(|_| !mouse_parked).map(|(_, key)| {
                let center = layout.cap(*key).center();
                let cap_x = DeskLayout::board_x(center.x, center.y);
                let face_x = DeskLayout::board_x(PET_CENTER_X, 0.0) + self.body_x;
                OfficeGaze::key_direction(cap_x, face_x)
            });
            moving |= self.gaze.advance(direction, self.typing_grace_secs > 0.0, dt);
        }
        moving
    }
}

// Later variants take precedence when the two paws cannot reach both controls at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Strike {
    MoveMouse,
    Key(Instant, u8),
    ClickMouse(usize),
    ScrollMouse(i8),
}

#[derive(Clone, Copy)]
pub(super) struct PawContact {
    pub(super) strike: Strike,
    pub(super) point: Pos2,
    pub(super) pressure: f32,
}

impl PawContact {
    pub(super) fn pose(self) -> PawPose {
        PawPose { point: self.point, lift: 0.0, pressure: self.pressure, extension: 1.0 }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PawPose {
    pub(super) point: Pos2,
    pub(super) lift: f32,
    pub(super) pressure: f32,
    pub(super) extension: f32,
}

impl PawPose {
    pub(super) fn rest(point: Pos2) -> Self {
        Self { point, lift: 0.0, pressure: 0.0, extension: 0.0 }
    }

    pub(super) fn contact(self) -> Pos2 {
        self.point - Vec2::new(0.0, PRESSED_CAP_LIFT * self.pressure)
    }

    pub(super) fn mouse_grip(self) -> f32 {
        crate::ui::motion::smoothstep((-self.point.x / 12.0).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct PawMotion {
    pub(super) strike: Option<Strike>,
    pub(super) pose: Option<PawPose>,
    from: Option<PawPose>,
    elapsed: f32,
    pub(super) committed_key: Option<PawContact>,
    newest_key_at: Option<Instant>,
}

impl PawMotion {
    fn choose_target(
        &mut self, requested: Option<PawContact>, input: &OfficeFrame, napping: bool, reduced_motion: bool,
    ) -> Option<PawContact> {
        if napping || input.private_input {
            self.committed_key = None;
            self.newest_key_at = None;
            return requested.filter(|contact| !matches!(contact.strike, Strike::Key(..)));
        }
        if reduced_motion { self.committed_key = None; }
        let Some(contact) = requested else {
            self.newest_key_at = None;
            return self.committed_key;
        };
        let Strike::Key(at, code) = contact.strike else {
            self.committed_key = None;
            self.newest_key_at = None;
            return Some(contact);
        };
        let fresh = self.newest_key_at.is_none_or(|latest| at > latest);
        if fresh { self.newest_key_at = Some(at); }
        // An input frame also carries short taps after key-up to keep their light visible.
        // Start a fresh tap once; while a stroke lands, only the latest still-held key can follow.
        let down = self.newest_key_at == Some(at) && input.keys.iter().any(|key| key.code == code && key.held);
        self.committed_key.or_else(|| (fresh || down).then_some(contact))
    }

    pub(super) fn step(
        &mut self,
        target: Option<PawContact>,
        home: Pos2,
        dt: f32,
        reduced_motion: bool,
    ) -> (PawPose, bool) {
        let resting = PawPose::rest(home);
        let strike = target.map(|contact| contact.strike);
        let new_strike = self.strike != strike;
        let key = matches!(strike, Some(Strike::Key(..)));
        if new_strike {
            self.from = self.pose;
            self.strike = strike;
            self.elapsed = 0.0;
            self.committed_key = target.filter(|_| key);
        }

        let from = self.from.unwrap_or(resting);
        let goal = target.map_or(resting, PawContact::pose);
        let travel = from.point.distance(goal.point);
        let from_mouse = from.point.x < 0.0;
        let to_mouse = goal.point.x < 0.0;
        let leaving_mouse = from_mouse && !to_mouse;
        let (duration, arc_height) = match strike {
            Some(Strike::Key(..)) => {
                let cap = if leaving_mouse { 0.146 } else { 0.122 };
                ((0.092 + travel * 0.00024).min(cap), 5.8)
            }
            Some(Strike::MoveMouse) => ((0.108 + travel * 0.00052).min(0.202), 4.2),
            Some(Strike::ClickMouse(_) | Strike::ScrollMouse(_)) => (
                // An initial reach takes longer than the short slide between buttons.
                (0.086 + travel * 0.00028).min(0.142),
                2.4 + 2.4 * (1.0 - from.extension),
            ),
            None => {
                let duration = if leaving_mouse { (0.14 + travel * 0.0004).min(0.21) } else { 0.14 };
                (duration, 3.8)
            }
        };
        let total = if key { duration + KEY_SEAT_SECS } else { duration };
        self.elapsed = if reduced_motion || (self.pose.is_none() && !new_strike) {
            total
        } else {
            // The first frame after an idle repaint can contain the whole idle interval.
            let elapsed = if key && new_strike { dt.min(1.0 / 60.0) } else { dt };
            (self.elapsed + elapsed).min(total)
        };
        let t = (self.elapsed / duration).min(1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        // A paw already on the mouse slides between its buttons, wheel and resting contact.
        let arc_fraction = if from_mouse && to_mouse {
            0.0
        } else {
            (std::f32::consts::PI * t).sin().max(0.0)
        };
        let pressure = if !key {
            egui::lerp(from.pressure..=goal.pressure, eased) * (1.0 - 0.64 * arc_fraction)
        } else if self.elapsed >= total {
            1.0
        } else {
            crate::ui::motion::smoothstep(((self.elapsed - duration) / KEY_SEAT_SECS).clamp(0.0, 1.0))
        };
        // Arrive at the raised top first, then follow the cap down into its seat.
        let cap_lift = if key { RAISED_CAP_LIFT * DESK_SCALE * eased * (1.0 - pressure) } else { 0.0 };
        let pose = PawPose {
            point: from.point.lerp(goal.point, eased),
            lift: from.lift * (1.0 - eased) + arc_fraction * arc_height + cap_lift,
            pressure,
            extension: egui::lerp(from.extension..=goal.extension, eased),
        };
        self.pose = Some(pose);
        (pose, self.elapsed < total)
    }
}

pub(super) fn office_key(code: u8) -> Option<&'static Key> {
    KEYS.iter().find(|key| code != 0 && key.code == code)
}

pub(super) fn reach_targets(layout: DeskLayout, input: &OfficeFrame, mouse_parked: bool) -> [Option<PawContact>; 2] {
    let mut targets: [Option<PawContact>; 2] = [None, None];
    if !input.private_input {
        for press in &input.keys {
            let Some(key) = office_key(press.code) else { continue; };
            let center = layout.cap(*key).center();
            let side = key.typing_paw();
            let strike = Strike::Key(press.pressed_at, press.code);
            if targets[side].is_none_or(|old| strike >= old.strike) {
                targets[side] = Some(PawContact {
                    strike, point: DeskLayout::board_point(center.x, center.y), pressure: 1.0,
                });
            }
        }
    }
    let transient_pointer = input.mouse_activity_at.is_none() && input.pointer_active;
    if mouse_parked || transient_pointer {
        let mouse = MousePose::new(layout, input).contact(layout, input);
        if mouse_parked || targets[MOUSE_PAW].is_none_or(|old| mouse.strike > old.strike) {
            targets[MOUSE_PAW] = Some(mouse);
        }
    }
    targets
}

fn contact_order(targets: [Option<PawContact>; 2]) -> [usize; 2] {
    if targets[1].map(|target| target.strike) > targets[0].map(|target| target.strike) {
        [1, 0]
    } else {
        [0, 1]
    }
}

fn lean_range(index: usize, pose: PawPose) -> [f32; 2] {
    if pose.extension < 0.001 {
        return [f32::NEG_INFINITY, f32::INFINITY];
    }
    let wrist = DeskLayout::paw_wrist(index);
    let toe = pose.contact() - Vec2::new(0.0, pose.lift / DESK_SCALE);
    // A paw resting outside the keyboard on the mouse needs a shorter, bent foreleg.
    let reach = egui::lerp(COMFORTABLE_REACH..=MOUSE_REACH, pose.mouse_grip()) / DESK_SCALE;
    let dy = toe.y - wrist.y;
    let available_x = (reach * reach - dy * dy).max(0.0).sqrt() + WRIST_SWAY / DESK_SCALE;
    let dx = toe.x - wrist.x;
    // The part of the pose still at rest follows the body as it shifts along the keyboard.
    [(dx - available_x) / pose.extension, (dx + available_x) / pose.extension]
}

fn intersect_ranges(a: [f32; 2], b: [f32; 2]) -> Option<[f32; 2]> {
    let lo = a[0].max(b[0]);
    let hi = a[1].min(b[1]);
    (lo <= hi).then_some([lo, hi])
}

pub(super) fn turn_device_rect(rect: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        Pos2::new(size.x - rect.right(), size.y - rect.bottom()),
        Pos2::new(size.x - rect.left(), size.y - rect.top()),
    )
}

#[derive(Clone, Copy)]
pub(super) struct MousePose {
    pub(super) body: Rect,
    scale: f32,
}

impl MousePose {
    const SIZE: Vec2 = Vec2::new(22.0, 30.0);

    pub(super) fn new(layout: DeskLayout, input: &OfficeFrame) -> Self {
        let motion = Vec2::new(input.mouse_motion[0], input.mouse_motion[1]);
        let center = layout.mouse.center() + motion.clamp(Vec2::splat(-1.0), Vec2::splat(1.0)) * 2.8 * layout.scale;
        Self { body: Rect::from_center_size(center, Self::SIZE * layout.scale), scale: layout.scale }
    }

    pub(super) fn part(self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let part = turn_device_rect(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)), Self::SIZE);
        Rect::from_min_max(
            self.body.min + part.min.to_vec2() * self.scale,
            self.body.min + part.max.to_vec2() * self.scale,
        )
    }

    pub(super) fn button(self, index: usize, down: bool) -> Rect {
        self.part([1.8, 11.4][index], if down { 2.9 } else { 2.0 }, 8.8, 12.0)
    }

    pub(super) fn wheel(self, direction: i8) -> Rect {
        self.part(9.9, 4.8 - 1.15 * f32::from(direction.signum()), 2.2, 3.4)
    }

    pub(super) fn contact(self, layout: DeskLayout, input: &OfficeFrame) -> PawContact {
        let (strike, point, pressure) = if input.wheel != 0 {
            (Strike::ScrollMouse(input.wheel.signum()), self.wheel(input.wheel).center(), 0.72)
        } else if let Some(button) = input.mouse_buttons.iter().position(|down| *down) {
            let control = if button == 2 { self.wheel(0) } else { self.button(button, true) };
            (Strike::ClickMouse(button), control.center(), 1.0)
        } else {
            // Leave the buttons visible while the palm holds the back of the mouse.
            (Strike::MoveMouse, self.part(7.9, 13.5, 6.2, 4.0).center(), 0.4)
        };
        PawContact { strike, point: layout.to_desk(point), pressure }
    }
}
