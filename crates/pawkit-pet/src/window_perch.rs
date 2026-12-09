//! Window motion is expressed at the supporting surface, in stage points from the desktop feet.
mod rest;
pub use rest::PerchRest;
pub(crate) use rest::RestFrame;
use rest::PerchIdle;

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
// Launch from the safe foot inset, clear the frame with the trailing paw, then fall.
const EXIT_TRAVEL: f64 = 2.0 * STANCE + 16.0;
const EXIT_RISE_TIME: f64 = 0.22;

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
    RailRise,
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
    rail_back: bool,
    rail_walk_requested: bool,
    idle: PerchIdle,
    arrival: PerchRest,
    approach: Approach,
    origin: [f64; 2],
    offset: [f64; 2],
    gait_distance: f64,
    travel_left: bool,
    left: bool,
    returning: bool,
    rail_obscured: bool,
    pause_on_rail: bool,
    fall_angle: Option<WallAngle>,
    outward_hop: bool,
    safe_x: Option<[f64; 2]>,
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
            rail_back: false,
            rail_walk_requested: false,
            idle: PerchIdle::default(),
            arrival: PerchRest::Sit,
            approach,
            origin: [0.0; 2],
            offset: [0.0; 2],
            gait_distance: 0.0,
            travel_left: approach.takeoff_x(sign) < 0.0,
            left,
            returning: false,
            rail_obscured: false,
            pause_on_rail: false,
            fall_angle: None,
            outward_hop: false,
            safe_x: None,
            landed: false,
        }
    }
    pub fn with_safe_x(mut self, safe_x: Option<[f64; 2]>) -> Self {
        self.set_safe_x(safe_x);
        self
    }
    pub fn set_safe_x(&mut self, safe_x: Option<[f64; 2]>) {
        self.safe_x = safe_x.filter(|[lo, hi]| lo.is_finite() && hi.is_finite());
    }
    fn clamp_safe_x(&self, x: f64) -> f64 {
        match self.safe_x {
            Some([lo, hi]) if lo <= hi => x.clamp(lo, hi),
            Some([lo, hi]) => (lo + hi) * 0.5,
            None => x,
        }
    }
    fn outward_hop_end(&self, launch_x: f64) -> f64 {
        let sign = if self.travel_left { -1.0 } else { 1.0 };
        self.clamp_safe_x(launch_x + sign * EXIT_TRAVEL)
    }
    fn dir(&self) -> f64 {
        if self.left {
            -1.0
        } else {
            1.0
        }
    }
    pub fn phase(&self) -> PerchPhase {
        self.phase
    }
    pub fn resting(&self) -> bool {
        self.phase == PerchPhase::Rest
    }
    pub fn with_arrival(mut self, action: PerchRest) -> Self {
        self.arrival = action;
        self
    }

    pub fn request_rest(&mut self, action: PerchRest) -> bool {
        if !self.resting() || self.returning { return false; }
        self.rail_walk_requested = false;
        self.idle.request(action);
        true
    }

    pub fn request_rail_walk(&mut self) -> bool {
        if !self.resting() || self.returning || (self.rail.rest[0] - self.rail.entry_x).abs() < 1.0 {
            return false;
        }
        self.rail_walk_requested = true;
        self.idle.request(PerchRest::Sit);
        true
    }

    pub fn sleeping(&self) -> bool {
        self.resting() && self.idle.holding(PerchRest::Sleep)
    }

    pub fn current_rest(&self) -> Option<PerchRest> {
        match self.rest_frame()? {
            RestFrame::Playing(action, _) => Some(action),
            RestFrame::Bridge { .. } => None,
        }
    }

    pub(crate) fn accepts_touch(&self) -> bool {
        self.resting() && !self.rail_obscured() && self.idle.accepts_touch()
    }

    pub(crate) fn animating(&self) -> bool {
        !self.paused_on_rail() && (!self.resting() || self.idle.animating())
    }

    pub(crate) fn rest_frame(&self) -> Option<RestFrame> {
        self.resting().then(|| self.idle.frame())
    }

    pub fn left(&self) -> bool {
        if self.phase == PerchPhase::StepIn { self.travel_left } else { self.left }
    }
    pub fn retracing_steps(&self) -> bool {
        self.phase == PerchPhase::Home || (self.phase == PerchPhase::StepIn && self.rail_back)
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
        self.outward_hop = false;
        self.rail_back = false;
        self.rail_walk_requested = false;
        self.idle = PerchIdle::default();
        self.returning = false;
        self.rail_obscured = false;
        self.pause_on_rail = false;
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
        self.outward_hop = false;
        let displacement = self.offset[0];
        self.offset[0] = 0.0;
        self.returning = true;
        self.rail_obscured = false;
        self.pause_on_rail = false;
        self.enter(if self.offset[1].abs() > 0.5 {
            PerchPhase::Drop
        } else {
            PerchPhase::Sit
        });
        displacement
    }

    pub fn on_rail(&self) -> bool {
        matches!(self.phase, PerchPhase::Catch | PerchPhase::StepIn | PerchPhase::RailRise | PerchPhase::Settle | PerchPhase::Rest | PerchPhase::Turn)
    }

    pub fn set_rail_obscured(&mut self, obscured: bool, keep_moving: bool) {
        self.rail_obscured = obscured;
        self.pause_on_rail = obscured && !keep_moving && !self.returning;
    }

    pub fn rail_obscured(&self) -> bool {
        self.on_rail() && self.rail_obscured
    }

    pub fn paused_on_rail(&self) -> bool {
        self.on_rail() && self.pause_on_rail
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
        if self.phase == PerchPhase::StepIn {
            let old_length = (self.rail.rest[0] - self.rail.entry_x).abs();
            let new_length = (rail.rest[0] - rail.entry_x).abs();
            if (old_length - new_length).abs() > 0.001 {
                // Preserve the distance already travelled from the end we started at.
                let travelled = if self.rail_back { 1.0 - self.along_rail } else { self.along_rail };
                let fraction = if new_length > 0.0 { (travelled * old_length / new_length).min(1.0) } else { 1.0 };
                self.along_rail = if self.rail_back { 1.0 - fraction } else { fraction };
            }
        }
        self.rail = rail;
        self.approach = approach;
        if self.on_rail() {
            self.place_on_rail();
        }
    }
    fn enter(&mut self, phase: PerchPhase) {
        if phase == PerchPhase::Turn {
            // Face the outside of the end just reached, unless the monitor edge blocks hopping
            // outward — in which case turn inward so the exit arc stays inside the screen.
            let outward_left = self.left != self.rail_back;
            if let Some([lo, hi]) = self.safe_x.filter(|[lo, hi]| lo <= hi) {
                let outward_room = if outward_left {
                    (self.offset[0] - lo).max(0.0)
                } else {
                    (hi - self.offset[0]).max(0.0)
                };
                let inward_room = if outward_left {
                    (hi - self.offset[0]).max(0.0)
                } else {
                    (self.offset[0] - lo).max(0.0)
                };
                self.travel_left = if outward_room < 48.0 && inward_room > outward_room {
                    !outward_left
                } else {
                    outward_left
                };
            } else {
                self.travel_left = outward_left;
            }
        }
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
        self.pause_on_rail = false;
        self.rail_walk_requested = false;
        if self.resting() {
            self.idle.request(PerchRest::Sit);
            if self.idle.holding(PerchRest::Sit) { self.enter(PerchPhase::Turn); }
        } else if !self.on_rail() && matches!(self.phase,
            PerchPhase::Look | PerchPhase::Stand | PerchPhase::Walk | PerchPhase::Face | PerchPhase::Coil)
        {
            self.lost_support();
        }
        // A cat with its paws on the wall or the rail finishes the current ascent
        // and walks to an end. Settle then turns it outward for a supported jump.
    }
    pub fn lost_support(&mut self) {
        if !self.tracking() {
            return;
        }
        self.outward_hop = false;
        self.returning = true;
        self.rail_obscured = false;
        self.pause_on_rail = false;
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
            Settle => Some(("stop-to-sit", 0.95 * (self.time / SETTLE_SECS).min(1.0), true)),
            Rest => Some(("frontsit", 0.0, false)), // Ground registration; the renderer samples rest_frame().
            Turn | RailRise => Some(("sit-to-stand", 0.95 * (self.time / 0.48).min(1.0), true)),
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

    /// During `PerchPhase::Crest`, returns the hind paw's vertical distance below the window's top
    /// lip (`> 0` while still climbing up the side edge toward the corner, `0` once it reaches the
    /// corner). Matches `Climb`'s `offset[1] + STANCE - rail.rest[1]` at `t = 0` with zero seam.
    pub fn crest_wall_drop(&self) -> Option<f64> {
        if self.phase != PerchPhase::Crest {
            return None;
        }
        let t = (self.time / CREST_SECS).min(1.0);
        let reach = STANCE + 12.0;
        let along = mix(-reach, (self.rail.entry_x - self.origin[0]) * self.dir(), ease(t));
        Some((STANCE - along).max(0.0))
    }

    pub fn airborne_hop(&self) -> bool {
        self.phase == PerchPhase::Spring || (self.phase == PerchPhase::Drop && self.outward_hop && self.time < EXIT_RISE_TIME)
    }
    pub fn travel_extents(&self) -> ([f64; 2], [f64; 2]) {
        if self.phase == PerchPhase::Turn || (self.phase == PerchPhase::Drop && self.outward_hop) {
            let launch = if self.phase == PerchPhase::Turn { self.offset } else { self.origin };
            let end = self.outward_hop_end(launch[0]);
            return (
                [0.0_f64.min(launch[0]).min(end), launch[1].min(0.) - LIP_CLEARANCE],
                [0.0_f64.max(launch[0]).max(end), launch[1].max(0.)],
            );
        }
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
            Stand | Walk | Face | Coil | Mount | Climb | Crest | StepIn | RailRise | Settle | Home => 1,
            Spring if self.time < 0.10 => 2,
            Spring => 3,
            Catch => 1,
            Rest if touched => 7,
            Rest => 6,
            Turn if self.time < 0.16 => 6,
            Turn => 1,
            Drop if self.outward_hop && self.time < 0.10 => 2,
            Drop if self.outward_hop && self.time < EXIT_RISE_TIME => 3,
            Drop => 9,
            Land => 10,
            Sit => 11,
        };
        let mirror = if self.outward_hop && matches!(self.phase, Drop | Land) {
            self.travel_left
        } else if matches!(self.phase, Drop | Land) {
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
        if self.paused_on_rail() || !dt.is_finite() || dt <= 0.0 {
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
                let end = if self.rail_back { 0.0 } else { 1.0 };
                let remaining = length * (end - self.along_rail).abs();
                let speed = (38.0 + 104.0 * self.time).min(82.0).min(26.0 + 1.8 * remaining);
                let step = remaining.min(dt * speed);
                self.gait_distance += step;
                self.along_rail = if remaining <= step { end } else { self.along_rail + (end - self.along_rail).signum() * step / length };
                self.place_on_rail();
                if remaining <= step {
                    self.enter(Settle);
                }
            }
            Settle if self.time >= SETTLE_SECS => {
                if self.returning {
                    self.enter(Turn);
                } else {
                    self.enter(Rest);
                    self.idle.request(self.arrival);
                }
            }
            Rest => {
                self.idle.advance(dt);
                if self.idle.holding(PerchRest::Sit) {
                    if self.returning {
                        self.enter(Turn);
                    } else if self.rail_walk_requested {
                        self.rail_walk_requested = false;
                        self.rail_back = !self.rail_back;
                        self.travel_left = self.left != self.rail_back;
                        self.enter(RailRise);
                    }
                }
            }
            RailRise if self.time >= 0.48 => self.enter(StepIn),
            Turn if self.time >= 0.48 => {
                self.outward_hop = true;
                self.enter(Drop);
            }
            Drop if self.outward_hop => {
                // The feet clear the outside edge before crossing below title-bar height.
                // The lateral push eases out as gravity takes over, clamped to screen-safe X.
                let duration = EXIT_RISE_TIME * (1. + ((self.origin[1].abs() + LIP_CLEARANCE) / LIP_CLEARANCE).sqrt());
                let t = (self.time / duration).min(1.);
                let across = (self.time / (2. * EXIT_RISE_TIME)).min(1.);
                let travel = self.outward_hop_end(self.origin[0]) - self.origin[0];
                self.offset = [
                    self.origin[0] + travel * across * (2. - across),
                    bound(self.origin[1], 0., t, LIP_CLEARANCE),
                ];
                if t >= 1. { self.enter(Land); }
            }
            Drop => {
                let t =
                    (self.time / (0.30 + self.origin[1].abs() / 740.0).clamp(0.34, 1.2)).min(1.0);
                let x = self.clamp_safe_x(self.origin[0] - self.origin[0].clamp(-64.0, 64.0));
                // A disappearing support gives no upward impulse.
                self.offset = [
                    self.clamp_safe_x(mix(self.origin[0], x, ease(t))),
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

    #[test]
    fn obscured_rail_holds_a_stride_and_still_follows_the_window() {
        let rail = Rail { entry_x: 164.0, rest: [610.0, -126.0], base_gap: 0.0 };
        let mut pet = WindowPerch::on_window(rail, false, Approach::direct(38.0));
        for _ in 0..1000 {
            assert!(pet.advance(1.0 / 60.0));
            if pet.phase() == PerchPhase::StepIn {
                break;
            }
        }
        assert_eq!(pet.phase(), PerchPhase::StepIn);
        pet.advance(0.1);
        let at = pet.offset();
        let stride = pet.gait_distance;
        pet.set_rail_obscured(true, false);
        pet.follow([rail.rest[0] + 80.0, rail.rest[1] + 17.0]);
        for _ in 0..600 {
            assert!(pet.advance(1.0 / 60.0));
        }
        assert_eq!(pet.phase(), PerchPhase::StepIn);
        assert!((pet.offset()[0] - (at[0] + 80.0)).abs() < 0.001);
        assert_eq!(pet.offset()[1], at[1] + 17.0);
        assert_eq!(pet.gait_distance, stride);
        assert!(pet.rail_obscured());

        // The same hidden rail can be traversed to leave for a new window.
        pet.set_rail_obscured(true, true);
        pet.advance(0.1);
        assert!(pet.rail_obscured());
        assert!(pet.gait_distance > stride);

        let stride = pet.gait_distance;
        pet.set_rail_obscured(true, false);
        pet.lost_support();
        assert_eq!(pet.phase(), PerchPhase::Drop);
        assert!(!pet.rail_obscured());
        let y = pet.offset()[1];
        pet.advance(0.1);
        assert!(pet.offset()[1] > y);
        assert_eq!(pet.gait_distance, stride);
    }

    #[test]
    fn leaving_an_obscured_rail_stays_unpaused_and_redirecting_clears_old_occlusion() {
        let rail = Rail { entry_x: 164.0, rest: [520.0, -120.0], base_gap: 0.0 };
        let mut leaving = WindowPerch::on_window(rail, false, Approach::direct(38.0));
        until(&mut leaving, Rest);
        leaving.set_rail_obscured(true, false);
        assert!(leaving.paused_on_rail());
        leaving.leave();
        // Once returning, a transient keep_moving=false must not freeze the cat mid-turn.
        leaving.set_rail_obscured(true, false);
        assert!(leaving.rail_obscured());
        assert!(!leaving.paused_on_rail());
        until(&mut leaving, Drop);
        assert!(!leaving.rail_obscured());

        // Dropping from an obscured rail and redirecting mid-Home must land cleanly un-obscured.
        let mut redirected = WindowPerch::on_window(rail, false, Approach::direct(38.0));
        until(&mut redirected, StepIn);
        redirected.set_rail_obscured(true, false);
        redirected.lost_support();
        until(&mut redirected, Home);
        let next = WindowPerch::on_window(
            Rail { entry_x: 200.0, rest: [480.0, -110.0], base_gap: 0.0 },
            false,
            Approach::direct(80.0),
        );
        assert!(redirected.redirect_on_ground(next.rail, false, next.approach));
        until(&mut redirected, Catch);
        assert!(!redirected.rail_obscured());
        assert!(!redirected.paused_on_rail());
    }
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
                    assert_eq!(p.ground_pose(70., 1.), Some(("frontsit", 0.0, false)));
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
    fn walks_to_the_far_end_even_if_the_window_is_dragged_and_resized() {
        for dir in [-1.0, 1.0] {
            let rail = Rail { entry_x: dir * 64., rest: [dir * 1650., -110.], base_gap: 0. };
            let approach = Approach::Jump { from_x: -dir * 96. };
            let mut p = WindowPerch::on_window(rail, dir < 0., approach);
            until(&mut p, StepIn);
            for _ in 0..100 { p.advance(1. / 120.); }
            let start = p.offset();
            let gait = p.gait_distance;
            let moved = Rail { entry_x: rail.entry_x + 141., rest: [rail.rest[0] + 141. + dir * 100., -150.], ..rail };
            p.follow_route(moved, approach);
            assert_eq!(p.phase, StepIn);
            assert_eq!(p.gait_distance, gait);
            assert!((p.offset()[0] - start[0] - 141.).abs() < 0.001);
            for _ in 0..4000 {
                if p.resting() { break; }
                p.advance(1. / 120.);
            }
            assert!(p.resting());
            assert_eq!(p.offset(), moved.rest);
            assert!(p.request_rail_walk());
            until(&mut p, StepIn);
            assert_eq!(p.left(), dir > 0.);
            for _ in 0..4000 {
                if p.resting() { break; }
                p.advance(1. / 120.);
            }
            assert!(p.resting());
            assert_eq!(p.offset(), [moved.entry_x, moved.rest[1]]);
        }
    }

    #[test]
    fn quiet_rail_poses_use_the_same_feet_and_return_through_sitting() {
        let mut p = WindowPerch::new([104., -90.], false).with_arrival(PerchRest::Crouch);
        assert!(!p.request_rest(PerchRest::Sleep));
        until(&mut p, Rest);
        for action in [PerchRest::Crouch, PerchRest::Sleep, PerchRest::Groom, PerchRest::Stretch, PerchRest::Roll,
                       PerchRest::Blink, PerchRest::RaisePaw, PerchRest::HeadTilt, PerchRest::PetHead, PerchRest::Sit] {
            assert!(p.request_rest(action));
            let mut saw = false;
            for _ in 0..600 {
                p.advance(1. / 60.);
                saw |= p.idle.holding(action);
                assert_eq!(p.offset(), [104., -90.]);
                assert_eq!(p.sleeping(), p.idle.holding(PerchRest::Sleep));
            }
            assert!(saw, "{action:?}");
            if !matches!(action, PerchRest::Crouch | PerchRest::Sleep) { assert!(p.idle.holding(PerchRest::Sit)); }
        }
        p.request_rest(PerchRest::Sleep);
        for _ in 0..120 { p.advance(1. / 60.); }
        assert!(p.sleeping());
        p.leave();
        assert_eq!(p.phase, Rest);
        assert!(!p.request_rest(PerchRest::Crouch));
        until(&mut p, Turn);
        assert!(p.idle.holding(PerchRest::Sit));
    }

    #[test]
    fn deliberate_departure_clears_the_end_reached_in_either_direction() {
        for sign in [-1., 1.] {
            for back in [false, true] {
                for height in [55., 280., 800.] {
                    let rail = Rail { entry_x: sign * 160., rest: [sign * 620., -height], base_gap: 0. };
                    let mut p = WindowPerch::on_window(rail, sign < 0., Approach::Wall { edge_x: sign * 96. });
                    until(&mut p, Rest);
                    if back {
                        assert!(p.request_rail_walk());
                        until(&mut p, StepIn);
                        until(&mut p, Rest);
                    }
                    let start = p.offset();
                    p.leave();
                    until(&mut p, Turn);
                    let (lo, hi) = p.travel_extents();
                    until(&mut p, Drop);
                    let outward = if back { -sign } else { sign };
                    let mut previous = start;
                    let mut lifted = false;
                    while p.phase == Drop {
                        p.advance(1. / 120.);
                        let at = p.offset();
                        assert!((at[0] - previous[0]) * outward >= -0.001);
                        assert!(lo[0] - 0.01 <= at[0] && at[0] <= hi[0] + 0.01);
                        assert!(lo[1] - 0.01 <= at[1] && at[1] <= hi[1] + 0.01);
                        lifted |= at[1] < start[1] - 5.;
                        if at[1] > start[1] { assert!((at[0] - start[0]) * outward >= 2. * STANCE + 8.); }
                        assert_eq!(p.pose(false).1, outward < 0.);
                        previous = at;
                    }
                    assert!(lifted);
                    assert_eq!(p.phase, Land);
                    assert!((p.offset()[0] - start[0] - outward * EXIT_TRAVEL).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn leaving_while_walking_finishes_the_rail_and_removed_support_cancels_the_push() {
        let rail = Rail { entry_x: 112., rest: [699., -180.], base_gap: 0. };
        let mut p = WindowPerch::on_window(rail, false, Approach::Wall { edge_x: 48. });
        until(&mut p, StepIn);
        p.leave();
        until(&mut p, Turn);
        assert_eq!(p.offset(), rail.rest);
        p.lost_support();
        assert_eq!(p.phase, Drop);
        let mut y = p.offset()[1];
        while p.phase == Drop {
            p.advance(1. / 60.);
            assert!(p.offset()[1] >= y);
            y = p.offset()[1];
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

    #[test]
    fn departure_from_screen_edge_turns_inward_and_stays_inside_safe_x() {
        for (left, safe_x, rail) in [
            (
                true,
                [-520.0, 200.0],
                Rail { entry_x: -120.0, rest: [-520.0, -240.0], base_gap: 0.0 },
            ),
            (
                false,
                [-200.0, 520.0],
                Rail { entry_x: 120.0, rest: [520.0, -240.0], base_gap: 0.0 },
            ),
        ] {
            let mut p = WindowPerch::on_window(
                rail,
                left,
                Approach::Jump { from_x: if left { -60.0 } else { 60.0 } },
            )
            .with_safe_x(Some(safe_x));
            until(&mut p, Rest);
            assert_eq!(p.offset(), rail.rest);
            p.leave();
            until(&mut p, Turn);
            // Sitting right at the screen boundary must flip inward instead of leaping off-screen.
            assert_eq!(p.travel_left, !left);
            let (lo, hi) = p.travel_extents();
            assert!(lo[0] >= safe_x[0] - 0.01 && hi[0] <= safe_x[1] + 0.01);
            while p.advance(1.0 / 120.0) {
                let x = p.offset()[0];
                assert!(
                    x >= safe_x[0] - 0.01 && x <= safe_x[1] + 0.01,
                    "offset x={x} escaped safe_x={safe_x:?} in phase {:?}",
                    p.phase()
                );
            }
            assert_eq!(p.offset(), [0.0, 0.0]);
        }
    }
}
