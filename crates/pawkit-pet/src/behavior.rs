//! 进宝五枢纽统一姿态状态机、步幅锁定空间行走、连贯行为链与打断触感合成器。
//!
//! 统一以五种基础姿势作为所有动作与过渡的精确连接点：
//! 1. `FrontSit`（正面坐）
//! 2. `StandRight` / `StandLeft`（朝右站 / 镜像朝左站）
//! 3. `LieRight`（朝右趴 `crouch`）
//! 4. `SideLie`（侧卧 `roll`）
//! 5. `CurledSleep`（蜷缩睡 `sleep`）

#[cfg(test)]
use crate::jb6_book::{PLAY_CONTACT_FRAME, PLAY_CYCLE_SECS, ROLL_END_SECS};
use pawkit_core::{Activity, Personality, SittingAction};
use std::collections::VecDeque;

mod motion;
mod routing;
mod schedule;
mod stage_evaluator;
mod types;

#[cfg(test)]
mod prop_timeline_tests;

pub use stage_evaluator::StageEvaluator;
pub use types::{
    play_ball_home_x, CanonicalPose, ChainStep, DayPeriod, Phase, TimedPose, WalkStage,
    BED_STATION_X, DRINK_DURATIONS_MS, DRINK_TOTAL_SECS, EAT_STATION_X, MAX_AUTO_DRINKS_PER_DAY,
    MAX_AUTO_MEALS_PER_DAY, MIN_AUTO_DRINK_COOLDOWN_SECS, MIN_AUTO_MEAL_COOLDOWN_SECS,
    PLAY_BALL_DIAMETER, PLAY_BALL_MAX_OFFSET_X, PLAY_BALL_REST_OFFSET_X, PLAY_STATION_X,
    STROLL_CRUISE_SPEED, STROLL_MIN_DISTANCE, WATER_STATION_X,
};
use types::{
    eased_transition_progress, meal_frame, play_ball_offset, FloorTransition, PlayExit, SimpleRng,
    BED_REST_Y, BED_STEP_SPAN, CROUCH_ROLL_LEFT_KEYS, CROUCH_ROLL_RIGHT_KEYS,
    EAT_BEFORE_FIRST_BITE_SECS, EAT_HEAD_LIFT_FRAME, EAT_HEAD_LIFT_SECS, FLOOR_REST_Y,
    FOOD_LANDING_END, LEFT_SEATED_RECENTER, PLAY_BALL_SETTLE_SECS, PLAY_CONTACT_SECS,
    SEATED_LANDING_END, SIT_CROUCH_KEYS, SIT_ROLL_LEFT_KEYS, SIT_ROLL_RIGHT_KEYS,
    STAND_TO_SIT_START, STAND_TURN_SECS, WALK_CRUISE_SPEED, WALK_CYCLE_CLIP_SECS,
    WALK_HANDOFF_GAIT_TIME, WALK_PLANT_REMAINING_PX, WALK_START_SECS, WALK_STRIDE_STAGE_PX,
    WATER_LANDING_END,
};

pub struct Behavior {
    rng: SimpleRng,
    pub desired: Activity,
    landing: Activity,
    manual_hold_remaining: f64,
    pub auto_rest_remaining: f64,
    stretch_pending: bool,
    groom_pending: bool,
    sitting_action_pending: Option<SittingAction>,
    last_sitting_action: Option<SittingAction>,
    performing_interrupt: bool,
    performing_wind_down: Option<(String, Vec<usize>, f64)>,
    pub drink_pending: Option<f64>,
    drink_return_activity: Activity,
    departure_clip: Option<&'static str>,
    play_exit: Option<PlayExit>,
    floor_transition: Option<FloorTransition>,
    floor_links_available: bool,
    standing_turning: bool,
    standing_turn_from_left: bool,
    turn_walk_handoff: bool,
    walk_from_turn: bool,
    pub bowl_landing_available: bool,
    meal_bridge_available: bool,
    seated_handoffs_available: bool,
    roll_right: bool,
    right_roll_bridge_available: bool,
    stroll_remaining: i32,
    stroll_limits: Option<(f64, f64)>,
    prop_limits: Option<(f64, f64)>,
    prop_stations: [f64; 3],
    bed_station: f64,
    visible_props: [bool; 3],
    redirect_pending: bool,
    pending_x: f64,
    travel_duration: f64,
    walk_peak_speed: f64,
    walk_stage_elapsed: f64,
    walk_stage_dur: f64,
    walk_stop_from_x: f64,
    walk_stop_dist: f64,
    pub target_x: f64,
    target_y: f64,
    from_x: f64,
    from_y: f64,
    elapsed: f64,
    pub chain_queue: VecDeque<ChainStep>,

    pub personality: Personality,
    pub focus_locked: bool,
    pub compact_mode: bool,
    pub use_bed_prop: bool,
    pub edge_peek: bool,
    pub automatic: bool,
    pub current: Activity,
    pub phase: Phase,
    pub walk_stage: WalkStage,
    pub x: f64,
    pub y: f64,
    pub speed: f64,
    pub gait_time: f64,
    pub walk_cycle_secs: f64,
    walk_stride_stage_px: f64,
    walk_handoff_gait_time: f64,
    pub phase_duration: f64,
    pub facing_left: bool,
    pub phase_serial: u64,
    pub stroll_legs: u32,
    pub stroll_stops: u32,
    pub stretch_count: u32,
    pub groom_count: u32,
    pub active_sitting_action: Option<SittingAction>,
    pub drinking_active: bool,
    pub sitting_action_count: u32,
    pub auto_transitions: u32,
    pub completed_activities: u32,
    pub chained_episodes: u32,

    // 生命节律与人宠共生驱力
    sim_clock_secs: f64,
    wall_minute_of_day: Option<u16>,
    bio_day_key: String,
    pub hunger: f32,
    pub thirst: f32,
    pub energy: f32,
    pub auto_meals_today: u32,
    pub auto_drinks_today: u32,
    last_meal_at_sim_secs: Option<f64>,
    last_drink_at_sim_secs: Option<f64>,
    pub owner_focusing: bool,
    pub owner_quiet_lunch: bool,
    pub owner_music_playing: bool,
    just_ate_pending: bool,
    just_drank_pending: bool,
}

impl Behavior {
    pub fn new(seed: u64, personality: Personality) -> Self {
        let mut rng = SimpleRng::new(seed);
        let boot_pool = [
            Activity::FrontSit,
            Activity::FrontSit,
            Activity::FrontSit,
            Activity::Crouch,
            Activity::Crouch,
            Activity::Play,
        ];
        let initial = boot_pool[rng.range_i32(0, boot_pool.len() as i32) as usize];
        let ix = Self::initial_x(initial);
        let iy = 286.0;
        let first_wait = rng.range_f64(35.0, 75.0);
        let mut b = Self {
            rng,
            desired: initial,
            landing: initial,
            manual_hold_remaining: 0.0,
            auto_rest_remaining: first_wait,
            stretch_pending: false,
            groom_pending: false,
            sitting_action_pending: None,
            last_sitting_action: None,
            performing_interrupt: false,
            performing_wind_down: None,
            drink_pending: None,
            drink_return_activity: Activity::FrontSit,
            departure_clip: None,
            play_exit: None,
            floor_transition: None,
            floor_links_available: false,
            standing_turning: false,
            standing_turn_from_left: false,
            turn_walk_handoff: false,
            walk_from_turn: false,
            bowl_landing_available: false,
            meal_bridge_available: false,
            seated_handoffs_available: false,
            roll_right: false,
            right_roll_bridge_available: false,
            stroll_remaining: 0,
            stroll_limits: None,
            prop_limits: None,
            prop_stations: [EAT_STATION_X, WATER_STATION_X, PLAY_STATION_X],
            bed_station: BED_STATION_X,
            visible_props: [false; 3],
            redirect_pending: false,
            pending_x: ix,
            travel_duration: 0.0,
            walk_peak_speed: WALK_CRUISE_SPEED,
            walk_stage_elapsed: 0.0,
            walk_stage_dur: WALK_START_SECS,
            walk_stop_from_x: ix,
            walk_stop_dist: 0.0,
            target_x: ix,
            target_y: iy,
            from_x: ix,
            from_y: iy,
            elapsed: 0.0,
            chain_queue: VecDeque::with_capacity(4),

            personality,
            focus_locked: false,
            compact_mode: false,
            use_bed_prop: false,
            edge_peek: false,
            automatic: true,
            current: initial,
            phase: Phase::Rest,
            walk_stage: WalkStage::Starting,
            x: ix,
            y: iy,
            speed: 0.0,
            gait_time: 0.0,
            walk_cycle_secs: WALK_CYCLE_CLIP_SECS,
            walk_stride_stage_px: WALK_STRIDE_STAGE_PX,
            walk_handoff_gait_time: WALK_HANDOFF_GAIT_TIME,
            phase_duration: 0.0,
            facing_left: false,
            phase_serial: 1,
            stroll_legs: 0,
            stroll_stops: 0,
            stretch_count: 0,
            groom_count: 0,
            active_sitting_action: None,
            drinking_active: false,
            sitting_action_count: 0,
            auto_transitions: 0,
            completed_activities: 0,
            chained_episodes: 0,
            sim_clock_secs: 10.0 * 3600.0,
            wall_minute_of_day: None,
            bio_day_key: String::new(),
            hunger: 0.44,
            thirst: 0.28,
            energy: 0.78,
            auto_meals_today: 0,
            auto_drinks_today: 0,
            last_meal_at_sim_secs: None,
            last_drink_at_sim_secs: None,
            owner_focusing: false,
            owner_quiet_lunch: false,
            owner_music_playing: false,
            just_ate_pending: false,
            just_drank_pending: false,
        };
        if initial == Activity::Stroll {
            b.request_core(Activity::Stroll);
        }
        b
    }

    fn initial_x(a: Activity) -> f64 {
        match a {
            Activity::BedSleep => BED_STATION_X,
            Activity::Drink => WATER_STATION_X,
            Activity::Eat => EAT_STATION_X,
            Activity::Play => PLAY_STATION_X,
            _ => 500.0,
        }
    }

    /// 返回当前行为状态对应的五种统一基础连接姿势。
    pub fn canonical_pose(&self) -> CanonicalPose {
        match self.phase {
            Phase::Rising => {
                if self.progress() < 0.5 {
                    CanonicalPose::FrontSit
                } else if self.facing_left {
                    CanonicalPose::StandLeft
                } else {
                    CanonicalPose::StandRight
                }
            }
            Phase::Stretching => CanonicalPose::FrontSit,
            Phase::Standing | Phase::Walking | Phase::Arriving | Phase::Observing => {
                if self.facing_left {
                    CanonicalPose::StandLeft
                } else {
                    CanonicalPose::StandRight
                }
            }
            Phase::Lowering => {
                if self.progress() < 0.5 {
                    if self.facing_left {
                        CanonicalPose::StandLeft
                    } else {
                        CanonicalPose::StandRight
                    }
                } else {
                    CanonicalPose::FrontSit
                }
            }
            Phase::Performing | Phase::Grooming => CanonicalPose::FrontSit,
            Phase::Preparing => {
                if self.progress() >= 0.65 && (self.will_travel() || self.stretch_pending) {
                    CanonicalPose::FrontSit
                } else {
                    Self::clip_to_canonical_pose(self.departure_clip())
                }
            }
            Phase::Settling => {
                if self.progress() < 0.5 {
                    CanonicalPose::FrontSit
                } else {
                    Self::clip_to_canonical_pose(self.landing_clip())
                }
            }
            Phase::Rest => Self::clip_to_canonical_pose(self.rest_clip()),
        }
    }

    #[inline]
    fn clip_to_canonical_pose(clip: &str) -> CanonicalPose {
        match clip {
            "sleep" => CanonicalPose::CurledSleep,
            "crouch" => CanonicalPose::LieRight,
            "roll" => CanonicalPose::SideLie,
            _ => CanonicalPose::FrontSit,
        }
    }

    #[inline]
    fn rest_y_for(&self, act: Activity) -> f64 {
        if !self.compact_mode && self.use_bed_prop && act == Activity::BedSleep {
            BED_REST_Y
        } else {
            FLOOR_REST_Y
        }
    }

    pub fn on_bed_level(&self) -> bool {
        !self.compact_mode && self.use_bed_prop && self.y < FLOOR_REST_Y - 0.5
    }

    pub fn next_swat_angle(&mut self) -> f32 {
        self.rng.range_f64(0.0, std::f64::consts::TAU) as f32
    }

    #[inline]
    pub fn set_walk_cycle_secs(&mut self, secs: f64) {
        if secs.is_finite() && secs >= 0.25 {
            self.walk_cycle_secs = secs;
        }
    }

    #[inline]
    pub fn pose_time(&self) -> f64 {
        self.elapsed
    }

    #[inline]
    pub fn progress(&self) -> f64 {
        if self.phase_duration <= 0.0 {
            0.0
        } else {
            (self.elapsed / self.phase_duration).clamp(0.0, 1.0)
        }
    }

    #[inline]
    pub fn walk_stage_progress(&self) -> f64 {
        if self.walk_stage_dur <= 0.0 {
            1.0
        } else {
            (self.walk_stage_elapsed / self.walk_stage_dur).clamp(0.0, 1.0)
        }
    }

    #[inline]
    pub fn is_standing_turning(&self) -> (bool, bool) {
        (self.standing_turning, self.standing_turn_from_left)
    }

    #[inline]
    pub fn is_strolling(&self) -> bool {
        self.desired == Activity::Stroll
    }

    #[inline]
    pub fn will_travel(&self) -> bool {
        (self.target_x - self.x).abs() > 0.5
    }

    pub fn horizontal_path(&self) -> (f32, f32) {
        let mut left = self.x.min(self.target_x);
        let mut right = self.x.max(self.target_x);
        if self.redirect_pending {
            left = left.min(self.pending_x);
            right = right.max(self.pending_x);
        }
        (left as f32, right as f32)
    }

    pub fn remaining_rightward_travel(&self) -> f32 {
        if matches!(self.phase, Phase::Preparing | Phase::Rising | Phase::Standing | Phase::Walking) {
            (self.target_x - self.x).max(0.0) as f32
        } else {
            0.0
        }
    }

    #[inline]
    pub fn walk_duration(&self) -> f64 {
        self.travel_duration
    }

    #[inline]
    pub fn departure_clip(&self) -> &'static str {
        self.departure_clip.unwrap_or_else(|| self.current.rest_clip())
    }

    #[inline]
    pub fn target_clip(&self) -> &'static str {
        self.desired.rest_clip()
    }

    #[inline]
    pub fn rest_clip(&self) -> &'static str {
        self.current.rest_clip()
    }

    #[inline]
    pub fn landing_clip(&self) -> &'static str {
        self.landing.rest_clip()
    }

    fn is_floor_nap_transition(&self) -> bool {
        self.departure_clip() == self.rest_clip()
            && matches!(
                (self.current, self.landing),
                (Activity::Crouch, Activity::GroundSleep) | (Activity::GroundSleep, Activity::Crouch)
            )
    }

    fn begin(&mut self, phase: Phase, duration: f64) {
        if phase == Phase::Rising {
            self.facing_left = self.will_travel() && !self.stretch_pending && self.target_x < self.x;
        }
        self.phase = phase;
        self.elapsed = 0.0;
        self.phase_duration = duration;
        self.play_exit = None;
        self.floor_transition = None;
        self.phase_serial += 1;
    }

    #[inline]
    fn smoothstep(t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// C¹ 连续余弦加减速 + 匀速巡航曲线（供姿态时间平滑推进复用）。
    #[inline]
    pub fn cruise_profile(u: f64, alpha: f64) -> (f64, f64) {
        let u = u.clamp(0.0, 1.0);
        let a = alpha.clamp(0.05, 0.5);
        let norm = (1.0 - a).max(1e-6);
        let pi = std::f64::consts::PI;
        let (integral, weight) = if u < a {
            let theta = pi * u / a;
            (0.5 * (u - (a / pi) * theta.sin()), 0.5 * (1.0 - theta.cos()))
        } else if u <= 1.0 - a {
            (u - 0.5 * a, 1.0)
        } else {
            let r = 1.0 - u;
            let theta = pi * r / a;
            (
                norm - 0.5 * (r - (a / pi) * theta.sin()),
                0.5 * (1.0 - theta.cos()),
            )
        };
        ((integral / norm).clamp(0.0, 1.0), weight / norm)
    }
}
