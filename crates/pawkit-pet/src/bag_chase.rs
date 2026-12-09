//! One round of fetch. Distances are in the cat's stage space, relative to its desktop feet.
use crate::jb6_book::PLAY_CONTACT_FRAME;
use crate::window_perch::WallAngle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Stand,
    Out,
    Brake,
    Reach,
    Swat,
    Retract,
    Turn,
    Back,
    Sit,
    Done,
}

#[derive(Clone, Copy, Debug)]
pub struct BagChase {
    phase: Phase,
    clock: f64,
    offset: [f64; 2],
    destination: [f64; 2],
    leg_start: [f64; 2],
    stride_distance: f64,
    leg_speed: f64,
    outward_left: bool,
    attack_left: bool,
    impact: bool,
    struck: bool,
}

impl BagChase {
    /// The far edge of the extended forepaw meets the near, upper edge of the orb.
    /// If there is no room behind the paw on the preferred side, approach from the other side.
    pub fn new(bag: [f64; 2], radius: f64, tip: [f64; 2], horizontal_room: [f64; 2]) -> Self {
        let reach = tip[0] + 0.82 * radius;
        let prefer_left = bag[0] < 0.0;
        let needed = reach + 104.0;
        let attack_left = if prefer_left {
            horizontal_room[1] >= needed || horizontal_room[0] < needed
        } else {
            horizontal_room[0] < needed && horizontal_room[1] >= needed
        };
        let destination = [
            bag[0] + if attack_left { reach } else { -reach },
            bag[1] - 0.56 * radius - tip[1],
        ];
        let length = destination[0].hypot(destination[1]);
        // A near toy gets a walk. Large desktops get a faster trot, with no change in travel direction.
        let leg_speed = (106.0 + (length - 125.0).max(0.0) * 0.46).min(360.0);
        Self {
            phase: Phase::Stand,
            clock: 0.0,
            offset: [0.0; 2],
            leg_start: [0.0; 2],
            destination,
            stride_distance: 0.0,
            leg_speed,
            outward_left: destination[0] < 0.0,
            attack_left,
            impact: false,
            struck: false,
        }
    }

    pub fn walking(self) -> bool {
        matches!(self.phase, Phase::Out | Phase::Back)
    }

    pub fn retracing_steps(self) -> bool {
        self.phase == Phase::Back
    }
    pub fn offset(self) -> [f64; 2] {
        self.offset
    }
    pub fn destination(self) -> [f64; 2] {
        self.destination
    }
    pub fn take_impact(&mut self) -> bool {
        std::mem::take(&mut self.impact)
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.clock = 0.0;
    }

    pub fn return_home(&mut self) {
        self.impact = false;
        if !matches!(
            self.phase,
            Phase::Turn | Phase::Back | Phase::Sit | Phase::Done
        ) {
            self.leg_start = self.offset;
            self.enter(if self.offset[0].hypot(self.offset[1]) < 1.0 {
                Phase::Sit
            } else {
                Phase::Turn
            });
        }
    }

    fn travel(&mut self, back: bool) {
        let (from, to) = if back {
            (self.leg_start, [0.0; 2])
        } else {
            ([0.0; 2], self.destination)
        };
        let delta = [to[0] - from[0], to[1] - from[1]];
        let length = delta[0].hypot(delta[1]);
        let speed = if back {
            self.leg_speed * 0.86
        } else {
            self.leg_speed
        };
        // Accelerate and brake for half a stride. The middle of a long run stays at a steady pace.
        let ramp = (length / speed).min(0.24);
        let duration = (length / speed + ramp).max(0.01);
        let t = self.clock.min(duration);
        let remaining = duration - t;
        let travelled = if ramp <= 0.0 {
            length
        } else if t < ramp {
            speed * t * t / (2.0 * ramp)
        } else if remaining < ramp {
            length - speed * remaining * remaining / (2.0 * ramp)
        } else {
            speed * (t - ramp * 0.5)
        };
        let fraction = (travelled / length.max(0.001)).clamp(0.0, 1.0);
        let next = if t >= duration {
            to
        } else {
            [from[0] + delta[0] * fraction, from[1] + delta[1] * fraction]
        };
        self.stride_distance += (next[0] - self.offset[0]).hypot(next[1] - self.offset[1]);
        self.offset = next;
        if t >= duration {
            self.enter(if back { Phase::Sit } else { Phase::Brake });
        }
    }

    pub fn advance(&mut self, dt: f64) -> bool {
        self.clock += dt;
        match self.phase {
            Phase::Stand if self.clock >= 0.36 => self.enter(Phase::Out),
            Phase::Out => self.travel(false),
            Phase::Brake if self.clock >= 0.30 => self.enter(Phase::Reach),
            Phase::Reach if self.clock >= 0.28 => self.enter(Phase::Swat),
            Phase::Retract if self.clock >= 0.28 => self.enter(Phase::Turn),
            Phase::Swat => {
                if !self.struck && self.clock >= Self::CONTACT {
                    self.struck = true;
                    self.impact = true;
                } else if self.clock >= 0.88 {
                    self.leg_start = self.offset;
                    self.enter(Phase::Retract);
                }
            }
            Phase::Turn if self.clock >= 0.40 => self.enter(Phase::Back),
            Phase::Back => self.travel(true),
            Phase::Sit if self.clock >= 0.36 => self.enter(Phase::Done),
            _ => {}
        }
        self.phase != Phase::Done
    }

    const CONTACT: f64 = 0.31;

    pub(crate) fn pose(self, stride: f64, cycle: f64) -> (&'static str, f64, bool, bool) {
        match self.phase {
            Phase::Stand => ("sit-to-stand", self.clock / 0.36, true, self.outward_left),
            Phase::Out | Phase::Back => (
                "walk",
                self.stride_distance / stride.max(1.0) * cycle,
                false,
                if self.phase == Phase::Out {
                    self.outward_left
                } else {
                    self.leg_start[0] > 0.0
                },
            ),
            Phase::Brake => ("stop-to-sit", self.clock / 0.30, true, self.outward_left),
            Phase::Reach => ("sit-to-play", self.clock / 0.28, true, self.attack_left),
            Phase::Retract => (
                "sit-to-play",
                (1.0 - self.clock / 0.28).max(0.0),
                true,
                self.attack_left,
            ),
            Phase::Swat => {
                // Discrete original keyframes: weight shift, wind-up, contact, recoil and retract.
                let frame = match self.clock {
                    t if t < 0.09 => 0,
                    t if t < 0.17 => 1,
                    t if t < 0.24 => 2,
                    t if t < Self::CONTACT => 3,
                    t if t < 0.44 => PLAY_CONTACT_FRAME,
                    t if t < 0.57 => 5,
                    t if t < 0.70 => 6,
                    _ => 7,
                };
                ("play", frame as f64, false, self.attack_left)
            }
            Phase::Turn => (
                "sit-to-stand",
                self.clock / 0.40,
                true,
                self.leg_start[0] > 0.0,
            ),
            Phase::Sit | Phase::Done => (
                "stop-to-sit",
                self.clock / 0.36,
                true,
                self.leg_start[0] > 0.0,
            ),
        }
    }

    /// Along a rising desktop diagonal the gait leans gently into the slope.
    pub(crate) fn slope(self) -> Option<WallAngle> {
        let leg = match self.phase {
            Phase::Out => self.destination,
            Phase::Back => [-self.leg_start[0], -self.leg_start[1]],
            _ => return None,
        };
        let length = leg[0].hypot(leg[1]);
        let remaining = if self.phase == Phase::Out {
            (leg[0] - self.offset[0]).hypot(leg[1] - self.offset[1])
        } else {
            self.offset[0].hypot(self.offset[1])
        };
        let ease = (remaining.min((length - remaining).max(0.0)) / 30.0).clamp(0.0, 1.0);
        let degrees = ((-leg[1] / length.max(1.0)).clamp(0.0, 1.0) * 12.0 * ease).round() as u8;
        (degrees >= 2).then_some(WallAngle(degrees / 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagonal_stride_stops_at_orb_then_strikes_once_and_returns() {
        for (bag, room) in [
            ([490., -235.], [520., 390.]),
            ([-420., 140.], [20., 790.]),
            ([3., -80.], [300., 300.]),
        ] {
            let tip = [94., -28.];
            let mut cat = BagChase::new(bag, 22., tip, room);
            let mut hits = 0;
            let mut went_diagonal = false;
            let mut prev = [0.; 2];
            for _ in 0..3000 {
                let alive = cat.advance(1.0 / 60.0);
                let here = cat.offset();
                let dx = (here[0] - prev[0]).abs();
                let dy = (here[1] - prev[1]).abs();
                assert!(dx.hypot(dy) < 6.1);
                went_diagonal |= dx > 0.01 && dy > 0.01;
                if cat.take_impact() {
                    hits += 1;
                    assert_eq!(here, cat.destination());
                    let (clip, idx, _, mirrored) = cat.pose(48., 1.);
                    assert_eq!((clip, idx as usize), ("play", PLAY_CONTACT_FRAME));
                    let x = here[0] + if mirrored { -tip[0] } else { tip[0] };
                    assert!(((x - bag[0]).hypot(here[1] + tip[1] - bag[1]) - 22.0).abs() < 0.4);
                }
                prev = here;
                if !alive {
                    break;
                }
            }
            assert!(went_diagonal);
            assert_eq!(hits, 1);
            assert_eq!(cat.offset(), [0.; 2]);
        }
    }

    #[test]
    fn picking_up_the_bag_mid_chase_retracts_without_a_late_hit() {
        let mut cat = BagChase::new([620., -400.], 22., [93., -40.], [700., 300.]);
        for _ in 0..80 {
            cat.advance(1.0 / 60.0);
        }
        let from = cat.offset();
        cat.return_home();
        assert_eq!(cat.offset(), from);
        for _ in 0..2000 {
            if !cat.advance(1.0 / 60.0) {
                break;
            }
            assert!(!cat.take_impact());
        }
        assert_eq!(cat.offset(), [0.; 2]);
    }
}
