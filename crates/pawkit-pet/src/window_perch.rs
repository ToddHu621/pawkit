//! Window motion is expressed at the supporting surface, in stage points from the desktop feet.
pub const CLIP: &str = "window-perch";
pub const FRAME_COUNT: usize = 12;
pub const CLIMB_CLIP: &str = "window-climb";
pub const CLIMB_FRAMES: usize = 4;
pub const SUPPORT_OFFSET: f64 = (240.0 - 175.0) * 1.25;
pub const FOREPAW_FROM_CENTER: f64 = (184.0 - 128.0) * 1.25;
pub const MAX_DIRECT_RISE: f64 = 160.0;
pub const MAX_WALL_GAP: f64 = 82.0;
pub const STANCE: f64 = 56.0;
const DIRECT_REACH: f64 = 92.0;
const LIP_CLEARANCE: f64 = 14.0;
const CREST_SECS: f64 = 0.78;
const SETTLE_SECS: f64 = 0.82;

/// Geometry of the first supported landing and the resting place on the same real rail.
#[derive(Clone, Copy, Debug)]
pub struct Rail {
    pub entry_x: f64,
    pub rest: [f64; 2],
    pub base_gap: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Approach {
    Jump { from_x: f64 },
    Wall { edge_x: f64 },
}
impl Approach {
    pub fn direct(landing_x: f64) -> Self {
        Self::Jump {
            from_x: landing_x - landing_x.clamp(-DIRECT_REACH, DIRECT_REACH),
        }
    }
    fn takeoff_x(self, sign: f64) -> f64 {
        match self {
            Self::Jump { from_x } => from_x,
            Self::Wall { edge_x } => edge_x - sign * STANCE,
        }
    }
}

/// Roll the character's own walk cycle around a corner. Feet, face and hit mask use the same transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct WallAngle(pub(crate) u8);
impl WallAngle {
    pub const UPRIGHT: Self = Self(45);
    fn from_fraction(f: f64) -> Self {
        Self((45.0 * f.clamp(0.0, 1.0)).round() as u8)
    }
    pub(crate) fn trig(self) -> (f64, f64) {
        if self == Self::UPRIGHT {
            (1.0, 0.0)
        } else {
            (f64::from(self.0) * std::f64::consts::PI / 90.0).sin_cos()
        }
    }
    pub(crate) fn project(self, x: f64, y: f64) -> [f64; 2] {
        let (s, c) = self.trig();
        [
            127.5 + (x - 127.5) * c + (y - 168.0) * s,
            168.0 - 40.5 * s - (x - 127.5) * s + (y - 168.0) * c,
        ]
    }
    pub(crate) fn corner_bend(self, corner: Option<i16>) -> f64 {
        let (sin, cos) = self.trig();
        if corner.is_some() { (3.0 * sin * cos).min(1.0) } else { 0.0 }
    }
    pub(crate) fn placement_on_corner(self, left: bool, corner: Option<i16>) -> [f64; 2] {
        let mut offset = self.placement(left);
        if let Some(distance) = corner {
            let framing = CornerFrame::new(self.corner_bend(corner));
            let [foot_x, foot_y] = self.project(127.5, 238.0);
            let along = f64::from(distance);
            let edge = foot_x - along.max(0.0);
            let rail = foot_y - (-along).max(0.0);
            offset[0] += (edge - framing.fit(edge)) * 1.25 * if left { -1.0 } else { 1.0 };
            offset[1] += (rail - framing.fit(rail)) * 1.25;
        }
        offset
    }

    pub fn placement(self, left: bool) -> [f64; 2] {
        let [x, y] = self.project(127.5, 238.0);
        [
            (127.5 - x) * 1.25 * if left { -1.0 } else { 1.0 },
            (238.0 - y) * 1.25,
        ]
    }
}

/// Reserve room at the perimeter of the fixed 256px sprite while the gait bends.
#[derive(Clone, Copy, Default)]
pub(crate) struct CornerFrame {
    curvature: f64,
}
impl CornerFrame {
    pub(crate) fn new(bend: f64) -> Self {
        Self { curvature: 84.0 * bend / (63.5 * 63.5) }
    }

    // The central 128 pixels retain their scale. This smooth, monotone pair of
    // transforms fits the tail and paws back inside the bitmap at the corner.
    pub(crate) fn expand(self, at: f64) -> f64 {
        let x = at - 127.5;
        let extra = (x.abs() - 64.0).max(0.0);
        at + x.signum() * self.curvature * extra * extra
    }
    pub(crate) fn fit(self, at: f64) -> f64 {
        let x = at - 127.5;
        let extra = (x.abs() - 64.0).max(0.0);
        let fitted = 2.0 * extra / (1.0 + (1.0 + 4.0 * self.curvature * extra).sqrt());
        at + x.signum() * (fitted - extra)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PerchPhase {
    Look,
    Stand,
    Walk,
    Face,
    Coil,
    Spring,
    Mount,
    Climb,
    Crest,
    StepIn,
    Catch,
    Settle,
    Rest,
    Turn,
    Drop,
    Land,
    Home,
    Sit,
}
#[derive(Clone, Copy, Debug)]
pub struct WindowPerch {
    phase: PerchPhase,
    time: f64,
    rail: Rail,
    along_rail: f64,
    approach: Approach,
    origin: [f64; 2],
    offset: [f64; 2],
    gait_distance: f64,
    travel_left: bool,
    left: bool,
    returning: bool,
    fall_angle: Option<WallAngle>,
    pub landed: bool,
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// One ballistic arc with a single apex a little above the destination.
fn bound(y0: f64, y1: f64, t: f64, clearance: f64) -> f64 {
    let apex = y0.min(y1) - clearance;
    let curvature = ((y0 - apex).sqrt() + (y1 - apex).sqrt()).powi(2);
    mix(y0, y1, t) - curvature * t * (1.0 - t)
}

impl WindowPerch {
    pub fn new(target: [f64; 2], left: bool) -> Self {
        Self::route(target, left, Approach::direct(target[0]))
    }
    pub fn route(target: [f64; 2], left: bool, approach: Approach) -> Self {
        let entry_x = match approach {
            Approach::Jump { .. } => target[0],
            Approach::Wall { edge_x } => edge_x + (target[0] - edge_x).clamp(-70.0, 70.0),
        };
        Self::on_window(Rail { entry_x, rest: target, base_gap: 0.0 }, left, approach)
    }

    pub fn on_window(rail: Rail, left: bool, approach: Approach) -> Self {
        let sign = if left { -1.0 } else { 1.0 };
        Self {
            phase: PerchPhase::Look,
            time: 0.0,
            rail,
            along_rail: 0.0,
            approach,
            origin: [0.0; 2],
            offset: [0.0; 2],
            gait_distance: 0.0,
            travel_left: approach.takeoff_x(sign) < 0.0,
            left,
            returning: false,
            fall_angle: None,
            landed: false,
        }
    }
    fn dir(&self) -> f64 {
        if self.left {
            -1.0
        } else {
            1.0
        }
    }
    pub fn resting(&self) -> bool {
        self.phase == PerchPhase::Rest
    }
    pub fn left(&self) -> bool {
        self.left
    }
    pub fn target(&self) -> [f64; 2] {
        self.rail.rest
    }
    pub fn offset(&self) -> [f64; 2] {
        self.offset
    }
    pub fn tracking(&self) -> bool {
        !matches!(
            self.phase,
            PerchPhase::Drop | PerchPhase::Land | PerchPhase::Home | PerchPhase::Sit
        )
    }
    pub fn follow(&mut self, target: [f64; 2]) {
        let rail = Rail {
            entry_x: self.rail.entry_x + target[0] - self.rail.rest[0],
            rest: target,
            ..self.rail
        };
        self.follow_route(rail, self.approach);
    }

    /// Keep the planted feet and stride when a different window becomes the destination.
    /// Airborne cats can take another route once they have a foothold again.
    pub fn redirect_on_ground(&mut self, rail: Rail, left: bool, approach: Approach) -> bool {
        use PerchPhase::*;
        if !matches!(self.phase, Look | Stand | Walk | Face | Coil | Home) {
            return false;
        }
        self.rail = rail;
        self.approach = approach;
        self.left = left;
        self.along_rail = 0.0;
        self.returning = false;
        self.landed = false;
        if self.phase == Look {
            self.travel_left = self.approach.takeoff_x(self.dir()) < self.offset[0];
        } else if !matches!(self.phase, Stand | Face) {
            self.walk_or_turn();
        }
        true
    }

    /// The desktop owner adopts this horizontal displacement as the new resting spot.
    /// A cat already off the ground finishes a vertical landing at the same spot.
    pub fn stop_at_current_x(&mut self) -> f64 {
        let displacement = self.offset[0];
        self.offset[0] = 0.0;
        self.returning = true;
        self.enter(if self.offset[1].abs() > 0.5 {
            PerchPhase::Drop
        } else {
            PerchPhase::Sit
        });
        displacement
    }

    pub fn on_rail(&self) -> bool {
        matches!(self.phase, PerchPhase::Catch | PerchPhase::StepIn | PerchPhase::Settle | PerchPhase::Rest | PerchPhase::Turn)
    }

    fn place_on_rail(&mut self) {
        self.offset = [mix(self.rail.entry_x, self.rail.rest[0], self.along_rail), self.rail.rest[1]];
    }

    pub fn follow_route(&mut self, rail: Rail, approach: Approach) {
        let moved = (self.rail.entry_x - rail.entry_x).abs() > 0.01
            || (self.rail.rest[0] - rail.rest[0]).abs() > 0.01
            || (self.rail.rest[1] - rail.rest[1]).abs() > 0.01;
        if moved && matches!(self.phase, PerchPhase::Climb | PerchPhase::Crest) {
            if let (Approach::Wall { edge_x: old }, Approach::Wall { edge_x: new }) = (self.approach, approach) {
                let dy = rail.rest[1] - self.rail.rest[1];
                self.origin[0] += new - old;
                self.offset[0] += new - old;
                self.origin[1] += dy;
                self.offset[1] += dy;
            }
        }
        self.rail = rail;
        self.approach = approach;
        if self.on_rail() {
            self.place_on_rail();
            // Settle at the current point when the user carries the window away.
            if moved && matches!(self.phase, PerchPhase::Catch | PerchPhase::StepIn) {
                self.enter(PerchPhase::Settle);
            }
        }
    }
    fn enter(&mut self, phase: PerchPhase) {
        if phase == PerchPhase::Drop {
            self.fall_angle = self.bank();
        }
        self.phase = phase;
        self.time = 0.0;
        self.origin = self.offset;
        if phase == PerchPhase::Home {
            self.travel_left = self.offset[0] > 0.0;
            self.gait_distance = 0.0;
        }
    }
    pub fn leave(&mut self) {
        if self.returning {
            return;
        }
        self.returning = true;
        if self.on_rail() {
            self.enter(PerchPhase::Turn)
        } else if self.tracking() {
            self.lost_support()
        }
    }
    pub fn lost_support(&mut self) {
        if !self.tracking() {
            return;
        }
        self.returning = true;
        self.enter(if self.offset[1].abs() > 0.5 {
            PerchPhase::Drop
        } else if self.offset[0].abs() > 2.0 {
            PerchPhase::Home
        } else {
            PerchPhase::Sit
        });
    }
    pub fn ground_pose(&self, stride: f64, cycle: f64) -> Option<(&'static str, f64, bool)> {
        use PerchPhase::*;
        match self.phase {
            Stand => Some(("sit-to-stand", self.time / 0.38, true)),
            Face => Some(("turn-right-to-left", self.time / 0.34, true)),
            Settle => Some(("wake-to-stand", 0.95 * (1.0 - (self.time / SETTLE_SECS).min(1.0)), true)),
            Rest => Some(("sleep", 0.0, true)),
            Turn => Some(("wake-to-stand", 0.95 * (self.time / 0.48).min(1.0), true)),
            Walk | Mount | Climb | Crest | StepIn | Catch | Home => {
                Some(("walk", self.gait_distance / stride.max(1.0) * cycle, false))
            }
            Drop if self.fall_angle.is_some() => {
                Some(("walk", self.gait_distance / stride.max(1.0) * cycle, false))
            }
            Sit => Some(("stop-to-sit", self.time / 0.37, true)),
            _ => None,
        }
    }
    pub fn ground_left(&self) -> bool {
        self.travel_left
    }
    pub fn bank(&self) -> Option<WallAngle> {
        use PerchPhase::*;
        match self.phase {
            Mount => Some(WallAngle::from_fraction(ease(self.time / self.mount_duration()))),
            Climb => Some(WallAngle::UPRIGHT),
            Crest => Some(WallAngle::from_fraction(1.0 - ease(self.time / CREST_SECS))),
            Drop => self.fall_angle.map(|a| {
                WallAngle::from_fraction(f64::from(a.0) / 45.0 * (1.0 - ease(self.time / 0.35)))
            }),
            _ => None,
        }
    }
    fn mount_duration(&self) -> f64 {
        0.54 + 0.030 * self.rail.base_gap.sqrt()
    }

    /// Bend the lead and trailing halves of the gait at different times around the upper corner.
    pub fn corner_position(&self) -> Option<i16> {
        if self.phase != PerchPhase::Crest { return None; }
        let t = (self.time / CREST_SECS).min(1.0);
        let distance = mix(-(STANCE + 12.0), (self.rail.entry_x - self.origin[0]) * self.dir(), ease(t));
        Some((distance / 1.25).round() as i16)
    }

    pub fn airborne_hop(&self) -> bool {
        self.phase == PerchPhase::Spring
    }
    pub fn travel_extents(&self) -> ([f64; 2], [f64; 2]) {
        if !self.tracking() {
            return (
                [0.0_f64.min(self.offset[0]).min(self.origin[0]), 0.0_f64.min(self.offset[1]).min(self.origin[1])],
                [0.0_f64.max(self.offset[0]).max(self.origin[0]), 0.0_f64.max(self.offset[1]).max(self.origin[1])],
            );
        }
        let mut x = self.approach.takeoff_x(self.dir());
        if let Approach::Wall { edge_x } = self.approach {
            x = edge_x - self.dir() * 96.0;
        }
        (
            [
                0.0_f64.min(x).min(self.rail.entry_x).min(self.rail.rest[0]).min(self.offset[0]),
                0.0_f64
                    .min(self.rail.rest[1] - LIP_CLEARANCE)
                    .min(self.offset[1]),
            ],
            [
                0.0_f64.max(x).max(self.rail.entry_x).max(self.rail.rest[0]).max(self.offset[0]),
                0.0_f64.max(self.rail.rest[1]).max(self.offset[1]),
            ],
        )
    }
    pub fn pose(&self, touched: bool) -> (usize, bool) {
        use PerchPhase::*;
        let frame = match self.phase {
            Look => 0,
            Stand | Walk | Face | Coil | Mount | Climb | Crest | StepIn | Settle | Home => 1,
            Spring if self.time < 0.10 => 2,
            Spring => 3,
            Catch => 1,
            Rest if touched => 7,
            Rest => 6,
            Turn if self.time < 0.16 => 6,
            Turn => 1,
            Drop => 9,
            Land => 10,
            Sit => 11,
        };
        let mirror = if matches!(self.phase, Drop | Land) {
            !self.left
        } else {
            self.left
        };
        (frame, mirror && !matches!(frame, 0 | 11))
    }
    fn walk_towards(&mut self, x: f64, dt: f64) -> bool {
        let gap = x - self.offset[0];
        let speed = (56.0 + self.time * 290.0)
            .min(200.0)
            .min(54.0 + gap.abs() * 3.0);
        let step = (speed * dt).min(gap.abs());
        self.gait_distance += step;
        self.offset[0] += step * gap.signum();
        step >= gap.abs()
    }
    fn walk_or_turn(&mut self) {
        use PerchPhase::*;
        let gap = self.approach.takeoff_x(self.dir()) - self.offset[0];
        let at_edge = gap.abs() < 0.01;
        let face_left = if at_edge { self.left } else { gap < 0.0 };
        if self.travel_left != face_left {
            self.enter(Face);
        } else if at_edge {
            self.at_base();
        } else if self.phase != Walk {
            self.enter(Walk);
        }
    }

    fn at_base(&mut self) {
        self.travel_left = self.left;
        self.enter(match self.approach {
            Approach::Wall { .. } => PerchPhase::Mount,
            Approach::Jump { .. } => PerchPhase::Coil,
        });
    }
    pub fn advance(&mut self, dt: f64) -> bool {
        if !dt.is_finite() || dt <= 0.0 {
            return true;
        }
        self.time += dt;
        use PerchPhase::*;
        let dir = self.dir();
        match self.phase {
            Look if self.time >= 0.32 => {
                let from = self.approach.takeoff_x(dir);
                if (from - self.offset[0]).abs() > 4.0 || matches!(self.approach, Approach::Wall { .. }) {
                    self.enter(Stand);
                } else {
                    self.at_base();
                }
            }
            Stand if self.time >= 0.38 => self.walk_or_turn(),
            Walk => {
                if self.walk_towards(self.approach.takeoff_x(dir), dt) {
                    self.walk_or_turn();
                }
            }
            Face if self.time >= 0.34 => {
                self.travel_left = !self.travel_left;
                self.walk_or_turn();
            }
            Coil if self.time >= 0.17 => self.enter(Spring),
            Spring => {
                let height = (self.origin[1] - self.rail.rest[1]).abs();
                let duration = ((height + LIP_CLEARANCE).sqrt() + LIP_CLEARANCE.sqrt()) * 0.035;
                let t = (self.time / duration.max(0.31)).min(1.0);
                self.offset = [
                    mix(self.origin[0], self.rail.entry_x, t * (0.74 + 0.26 * t)),
                    bound(self.origin[1], self.rail.rest[1], t, LIP_CLEARANCE),
                ];
                if t >= 1.0 {
                    self.landed = true;
                    self.enter(Catch);
                }
            }
            Mount => {
                let Approach::Wall { edge_x } = self.approach else {
                    return false;
                };
                let (sin, cos) = self.bank().unwrap().trig();
                // Front paws reach the wall while the rear pair still bear weight on the floor.
                let u = (self.time / self.mount_duration()).min(1.0);
                // A floating window is reached from the floor in one push, up to its real lower edge.
                let lift = self.rail.base_gap * u * (2.0 - u);
                self.offset = [edge_x - dir * STANCE * cos, -STANCE * sin - lift];
                self.gait_distance += dt * 95.0;
                if u >= 1.0 {
                    self.enter(Climb);
                }
            }
            Climb => {
                let Approach::Wall { edge_x } = self.approach else {
                    return false;
                };
                let last_foothold = self.rail.rest[1] + STANCE + 12.0;
                let rise = (self.offset[1] - last_foothold).max(0.0).min(148.0 * dt);
                self.offset = [edge_x, self.offset[1] - rise];
                self.gait_distance += rise;
                if self.offset[1] <= last_foothold + 0.01 {
                    self.enter(Crest);
                }
            }
            Crest => {
                let t = (self.time / CREST_SECS).min(1.0);
                // The front paws round the lip first. The hindquarters push once from the wall.
                let reach = STANCE + 12.0;
                let along = mix(-reach, (self.rail.entry_x - self.origin[0]) * dir, ease(t));
                let push = ((t - 0.42) / 0.58).clamp(0.0, 1.0);
                let lift = 8.0 * (std::f64::consts::PI * push).sin().powi(2);
                let old = self.offset;
                self.offset = [
                    self.origin[0] + dir * along.max(0.0),
                    self.rail.rest[1] + (-along).max(0.0) - lift,
                ];
                self.gait_distance += (self.offset[0] - old[0]).hypot(self.offset[1] - old[1]);
                if t >= 1.0 {
                    self.landed = true;
                    self.enter(Catch);
                }
            }
            Catch => {
                self.place_on_rail();
                if self.time >= 0.12 {
                    self.enter(StepIn);
                }
            }
            StepIn => {
                let length = (self.rail.rest[0] - self.rail.entry_x).abs();
                let remaining = length * (1.0 - self.along_rail);
                let speed = (38.0 + 104.0 * self.time).min(82.0).min(26.0 + 1.8 * remaining);
                let step = remaining.min(dt * speed);
                self.gait_distance += step;
                self.along_rail = if remaining <= step { 1.0 } else { self.along_rail + step / length };
                self.place_on_rail();
                if self.along_rail >= 1.0 {
                    self.enter(Settle);
                }
            }
            Settle if self.time >= SETTLE_SECS => self.enter(Rest),
            Turn if self.time >= 0.48 => self.enter(Drop),
            Drop => {
                let t =
                    (self.time / (0.30 + self.origin[1].abs() / 740.0).clamp(0.34, 1.2)).min(1.0);
                let x = self.origin[0] - self.origin[0].clamp(-64.0, 64.0);
                // A disappearing support gives no upward impulse.
                self.offset = [
                    mix(self.origin[0], x, ease(t)),
                    mix(self.origin[1], 0.0, t * t),
                ];
                if t >= 1.0 {
                    self.enter(Land);
                }
            }
            Land if self.time >= 0.21 => {
                if self.offset[0].abs() > 2.0 {
                    self.enter(Home)
                } else {
                    self.enter(Sit)
                }
            }
            Home => {
                if self.walk_towards(0.0, dt) {
                    self.enter(Sit)
                }
            }
            Sit if self.time >= 0.37 => return false,
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PerchPhase::*;
    fn until(p: &mut WindowPerch, phase: PerchPhase) {
        for _ in 0..2000 {
            if p.phase == phase {
                return;
            }
            assert!(p.advance(1.0 / 120.0));
        }
        panic!("never reached {phase:?}");
    }

    #[test]
    fn replacement_window_continues_the_stride_or_turns_from_the_current_feet() {
        for (destination, left) in [(750.0, false), (-300.0, true)] {
            let mut p = WindowPerch::new([410.0, -80.0], false);
            until(&mut p, Walk);
            while p.offset()[0] < 100.0 { p.advance(1.0 / 60.0); }
            let feet = p.offset();
            let stride = p.gait_distance;
            let new = WindowPerch::new([destination, -100.0], left);
            assert!(p.redirect_on_ground(new.rail, left, new.approach));
            assert_eq!(feet, p.offset());
            assert_eq!(stride, p.gait_distance);
            if left {
                assert_eq!(p.phase, Face);
                assert_eq!(p.ground_pose(100.0, 1.0).unwrap().0, "turn-right-to-left");
                until(&mut p, Walk);
                assert_eq!(p.offset(), feet);
            } else {
                assert_eq!(p.phase, Walk);
            }
            let mut prev = p.offset()[0];
            while p.phase == Walk {
                p.advance(1.0 / 60.0);
                let x = p.offset()[0];
                assert!(if left { x <= prev } else { x >= prev });
                prev = x;
            }
            until(&mut p, Rest);
            assert_eq!(p.offset(), new.rail.rest);
        }
    }

    #[test]
    fn third_window_supersedes_a_target_even_while_turning() {
        let mut p = WindowPerch::new([410.0, -80.0], false);
        until(&mut p, Walk);
        while p.offset()[0] < 100.0 { p.advance(1.0 / 60.0); }
        let feet = p.offset();
        let behind = WindowPerch::new([-240.0, -80.0], true);
        assert!(p.redirect_on_ground(behind.rail, true, behind.approach));
        p.advance(0.08);
        let latest = WindowPerch::new([690.0, -120.0], false);
        assert!(p.redirect_on_ground(latest.rail, false, latest.approach));
        until(&mut p, Walk);
        assert_eq!(p.offset(), feet);
        assert!(!p.travel_left);
        until(&mut p, Rest);
        assert_eq!(p.offset(), latest.rail.rest);
    }

    #[test]
    fn withdrawn_window_stops_at_the_reached_x_on_the_ground_or_wall_or_mid_jump() {
        for phase in [Walk, Spring, Climb] {
            let mut p = if phase == Climb {
                WindowPerch::route([620.0, -340.0], false, Approach::Wall { edge_x: 520.0 })
            } else {
                WindowPerch::new([510.0, -95.0], false)
            };
            until(&mut p, phase);
            for _ in 0..12 { p.advance(1.0 / 60.0); }
            let [x, mut y] = p.offset();
            assert!(x > 5.0);
            assert_eq!(p.stop_at_current_x(), x);
            assert_eq!(p.offset(), [0.0, y]);
            for _ in 0..300 {
                if !p.advance(1.0 / 60.0) { break }
                assert_eq!(p.offset()[0], 0.0);
                assert!(p.offset()[1] >= y);
                assert!(matches!(p.phase, Drop | Land | Sit));
                y = p.offset()[1];
            }
            assert_eq!(p.phase, Sit);
            assert_eq!(p.offset(), [0.0, 0.0]);
        }
    }

    #[test]
    fn low_windows_have_one_takeoff_and_one_apex_at_any_horizontal_distance() {
        for hz in [30., 60., 144.] {
            for dx in [-480.0, -45., 0., 55., 435.] {
                for rise in [22., 110., MAX_DIRECT_RISE] {
                    let mut p = WindowPerch::new([dx, -rise], dx < 0.);
                    let mut transitions = Vec::new();
                    let mut air = Vec::new();
                    for _ in 0..(hz * 12.) as usize {
                        let prev = p.phase;
                        assert!(p.advance(1. / hz));
                        if p.phase != prev {
                            transitions.push(p.phase);
                        }
                        if p.phase == Spring {
                            air.push(p.offset[1]);
                            assert!((p.rail.rest[0] - p.origin[0]).abs() <= DIRECT_REACH + 0.01);
                        } else if !p.landed && p.phase != Catch {
                            assert_eq!(p.offset[1], 0.0);
                        }
                        if p.resting() {
                            break;
                        }
                    }
                    assert!(p.landed);
                    assert_eq!(transitions.iter().filter(|v| **v == Spring).count(), 1);
                    assert!(!transitions.contains(&Mount) && !transitions.contains(&Climb));
                    assert_eq!(
                        air.windows(3)
                            .filter(|ys| ys[1] < ys[0] && ys[1] <= ys[2])
                            .count(),
                        1
                    );
                    assert!(air.iter().copied().fold(0.0, f64::min) < -rise - 9.0);
                    let last = p.offset();
                    p.follow([dx + 2., -rise - 3.]);
                    p.advance(1. / hz);
                    assert_eq!(p.offset(), [last[0] + 2., last[1] - 3.]);
                    assert_eq!(p.ground_pose(70., 1.), Some(("sleep", 0.0, true)));
                    p.leave();
                    while p.advance(1. / hz) {}
                    assert_eq!(p.offset(), [0., 0.]);
                }
            }
        }
    }

    #[test]
    fn high_windows_keep_a_surface_under_the_paws_until_the_single_lip_hop() {
        for dir in [-1., 1.] {
            for hz in [30., 60., 144.] {
                let edge = 260. * dir;
                let mut p = WindowPerch::route(
                    [edge + 100. * dir, -310.],
                    dir < 0.,
                    Approach::Wall { edge_x: edge },
                );
                let mut changes = Vec::new();
                let mut arc = Vec::new();
                let mut last = [0., 0.];
                for _ in 0..(hz * 15.) as usize {
                    let prev = p.phase;
                    assert!(p.advance(1. / hz));
                    if prev != p.phase {
                        changes.push(p.phase);
                    }
                    let at = p.offset();
                    assert!((at[0] - last[0]).abs() < 20. && (at[1] - last[1]).abs() < 21.);
                    match p.phase {
                        Look | Stand | Walk | Face => assert_eq!(at[1], 0.),
                        Mount => {
                            let (s, c) = p.bank().unwrap().trig();
                            assert!((at[0] + dir * STANCE * c - edge).abs() < 0.01);
                            assert!((at[1] + STANCE * s).abs() < 0.01);
                        }
                        Climb => {
                            assert!((at[0] - edge).abs() < 0.01 && at[1] <= last[1]);
                            assert_eq!(p.bank(), Some(WallAngle::UPRIGHT));
                        }
                        Crest => {
                            assert!((p.origin[0] - edge).abs() < 0.01);
                            assert!((p.origin[1] - (p.rail.rest[1] + STANCE + 12.)).abs() < 0.01);
                            arc.push(at[1]);
                        }
                        StepIn => assert!(at[1] == p.rail.rest[1] && (at[0] - edge) * dir >= STANCE),
                        _ => {}
                    }
                    last = at;
                    if p.resting() {
                        break;
                    }
                }
                assert!(p.landed);
                assert_eq!(changes.iter().filter(|v| **v == Crest).count(), 1);
                assert!(
                    changes.contains(&Walk)
                        && changes.contains(&Mount)
                        && changes.contains(&Climb)
                        && changes.contains(&StepIn)
                );
                assert!(!changes.contains(&Spring) && !changes.contains(&Coil));
                assert_eq!(
                    arc.windows(3)
                        .filter(|ys| ys[1] < ys[0] && ys[1] <= ys[2])
                        .count(),
                    1
                );
            }
        }
    }

    #[test]
    fn walks_on_the_rail_then_lies_down_and_is_carried_during_a_drag() {
        for dir in [-1.0, 1.0] {
            for move_while_walking in [false, true] {
                let rail = Rail { entry_x: dir * 64., rest: [dir * 252., -110.], base_gap: 0. };
                let approach = Approach::Jump { from_x: -dir * 96. };
                let mut p = WindowPerch::on_window(rail, dir < 0., approach);
                until(&mut p, StepIn);
                assert_eq!(p.offset(), [rail.entry_x, rail.rest[1]]);
                for _ in 0..100 { p.advance(1. / 120.); }
                let walked = (p.offset()[0] - rail.entry_x) * dir;
                assert!((30.0..100.0).contains(&walked));
                assert_eq!(p.offset()[1], rail.rest[1]);
                assert_eq!(p.ground_pose(75., 1.).unwrap().0, "walk");
                if !move_while_walking {
                    until(&mut p, Rest);
                    assert_eq!(p.offset(), rail.rest);
                }
                let local = p.offset();
                for (dx, dy) in [(160., -62.), (-90., 45.), (330., -110.)] {
                    let carried = Rail { entry_x: rail.entry_x + dx, rest: [rail.rest[0] + dx, rail.rest[1] + dy], ..rail };
                    p.follow_route(carried, approach);
                    assert_eq!(p.offset(), [local[0] + dx, local[1] + dy]);
                    until(&mut p, Rest);
                    assert_eq!(p.ground_pose(75., 1.), Some(("sleep", 0., true)));
                    assert_eq!(p.offset(), [local[0] + dx, local[1] + dy]);
                }
            }
        }
    }

    #[test]
    fn disappearing_support_cannot_kick_the_cat_upward() {
        for phase in [Coil, Spring, Mount, Climb, Crest, StepIn, Rest] {
            let approach = if matches!(phase, Coil | Spring) {
                Approach::direct(80.)
            } else {
                Approach::Wall { edge_x: 170. }
            };
            let mut p = WindowPerch::route(
                if matches!(phase, Coil | Spring) {
                    [80., -110.]
                } else {
                    [270., -300.]
                },
                false,
                approach,
            );
            until(&mut p, phase);
            for _ in 0..7 {
                p.advance(1. / 120.);
            }
            let before = p.offset();
            let angle = p.bank();
            p.lost_support();
            assert_eq!(before, p.offset());
            if before[1] < -0.5 {
                assert_eq!(angle, p.bank());
            }
            let mut y = before[1];
            while p.advance(1. / 120.) {
                assert!(p.offset()[1] >= y - 0.01);
                assert!(!matches!(p.phase, Coil | Spring | Crest));
                y = p.offset()[1];
            }
            assert_eq!(p.offset(), [0., 0.]);
        }
    }

    #[test]
    fn native_stage_can_cover_the_ledge_before_the_first_paw_moves() {
        for sign in [-1., 1.] {
            let p = WindowPerch::route(
                [410. * sign, -246.],
                sign < 0.,
                Approach::Wall {
                    edge_x: 310. * sign,
                },
            );
            let (lo, hi) = p.travel_extents();
            assert!(lo[1] <= -246. - LIP_CLEARANCE && hi[1] >= 0.);
            assert!(lo[0] <= 0.0_f64.min(410. * sign) && hi[0] >= 0.0_f64.max(410. * sign));
        }
    }
}
