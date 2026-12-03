use crate::jb6_book::{GROOM_DURATIONS_MS, ROLL_END_SECS, STRETCH_DURATIONS_MS};
use pawkit_core::SittingAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerchRest {
    Sit, Crouch, Sleep, Roll, Groom, Stretch, Blink, HeadTilt, RaisePaw, PetHead,
}

impl PerchRest {
    pub const ARRIVALS: [Self; 9] = [
        Self::Sit, Self::Crouch, Self::Groom, Self::Sleep, Self::HeadTilt,
        Self::Stretch, Self::Blink, Self::Roll, Self::RaisePaw,
    ];

    pub fn clip(self) -> &'static str {
        match self {
            Self::Sit => "frontsit", Self::Crouch => "crouch", Self::Sleep => "sleep",
            Self::Roll => "roll", Self::Groom => "groom", Self::Stretch => "stretch",
            Self::Blink => SittingAction::Blink.clip_name(),
            Self::HeadTilt => SittingAction::HeadTilt.clip_name(),
            Self::RaisePaw => SittingAction::RaisePaw.clip_name(),
            Self::PetHead => SittingAction::PetHead.clip_name(),
        }
    }

    fn duration(self) -> Option<f64> {
        Some(match self {
            Self::Sit | Self::Crouch | Self::Sleep => return None,
            Self::Roll => ROLL_END_SECS,
            Self::Groom => GROOM_DURATIONS_MS.iter().sum::<u32>() as f64 / 1000.,
            Self::Stretch => STRETCH_DURATIONS_MS.iter().sum::<u32>() as f64 / 1000.,
            other => SittingAction::from_clip_name(other.clip())?.natural_clip_secs(),
        })
    }

    fn bridge_seconds(self) -> f64 {
        match self {
            Self::Crouch => 0.65,
            Self::Sleep => 1.6,
            Self::Roll => 0.85,
            Self::Groom => 0.45,
            Self::Stretch => 0.42,
            _ => 0.0, // Seated gestures already start and finish at frontsit.
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RestFrame {
    Playing(PerchRest, f64),
    Bridge { action: PerchRest, to_sit: bool, progress: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase { Into, Play, Out }

#[derive(Clone, Copy, Debug)]
pub(super) struct PerchIdle {
    action: PerchRest,
    phase: Phase,
    elapsed: f64,
    next: Option<PerchRest>,
}

impl Default for PerchIdle {
    fn default() -> Self {
        Self { action: PerchRest::Sit, phase: Phase::Play, elapsed: 0.0, next: None }
    }
}

impl PerchIdle {
    pub fn request(&mut self, action: PerchRest) {
        self.next = Some(action);
        if self.phase == Phase::Play && self.action.duration().is_none() {
            self.finish_play();
        }
    }

    fn begin(&mut self, action: PerchRest) {
        self.action = action;
        self.phase = if action.bridge_seconds() > 0.0 { Phase::Into } else { Phase::Play };
        self.elapsed = 0.0;
    }

    fn finish_play(&mut self) {
        if self.next == Some(self.action) && self.action.duration().is_none() {
            self.next = None;
        } else if self.action.bridge_seconds() > 0.0 {
            self.phase = Phase::Out;
            self.elapsed = 0.0;
        } else {
            let next = self.next.take().unwrap_or(PerchRest::Sit);
            self.begin(next);
        }
    }

    pub fn advance(&mut self, dt: f64) {
        self.elapsed += dt;
        match self.phase {
            Phase::Into if self.elapsed >= self.action.bridge_seconds() => {
                self.phase = Phase::Play;
                self.elapsed = 0.0;
                if self.next.is_some() && self.action.duration().is_none() { self.finish_play(); }
            }
            Phase::Out if self.elapsed >= self.action.bridge_seconds() => {
                let next = self.next.take().unwrap_or(PerchRest::Sit);
                self.begin(next);
            }
            Phase::Play if self.action.duration().is_some_and(|end| self.elapsed >= end) => self.finish_play(),
            _ => {}
        }
    }

    pub fn holding(&self, action: PerchRest) -> bool {
        self.phase == Phase::Play && self.action == action
    }

    pub fn accepts_touch(&self) -> bool {
        self.phase == Phase::Play && self.action.duration().is_none()
    }

    pub fn animating(&self) -> bool {
        !self.accepts_touch() || (self.holding(PerchRest::Sit) && (17.95..=18.9).contains(&self.elapsed.rem_euclid(24.)))
    }

    pub fn frame(&self) -> RestFrame {
        match self.phase {
            Phase::Play => RestFrame::Playing(self.action, self.elapsed),
            direction => RestFrame::Bridge {
                action: self.action,
                to_sit: direction == Phase::Out,
                progress: (self.elapsed / self.action.bridge_seconds()).clamp(0.0, 1.0),
            }
        }
    }
}
