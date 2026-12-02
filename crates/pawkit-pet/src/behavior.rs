//! 进宝五枢纽统一姿态状态机、步幅锁定空间行走、连贯行为链与打断触感合成器。
//!
//! 统一以五种基础姿势作为所有动作与过渡的精确连接点：
//! 1. `FrontSit`（正面坐）
//! 2. `StandRight` / `StandLeft`（朝右站 / 镜像朝左站）
//! 3. `LieRight`（朝右趴 `crouch`）
//! 4. `SideLie`（侧卧 `roll`）
//! 5. `CurledSleep`（蜷缩睡 `sleep`）

use crate::jb6_book::{
    play_frame, play_release_frames, roll_frame, GROOM_DURATIONS_MS, PLAY_ACTION_START_SECS,
    PLAY_CONTACT_FRAME, PLAY_CYCLE_SECS, PLAY_FRAME_SECS, ROLL_CYCLE_SECS, ROLL_END_SECS,
    STRETCH_DURATIONS_MS,
};
use pawkit_core::{Activity, Personality, SittingAction};
use std::collections::VecDeque;

mod stage_evaluator;
pub use stage_evaluator::StageEvaluator;

#[cfg(test)]
mod prop_timeline_tests;

#[inline]
fn eased_transition_progress(progress: f64) -> f64 {
    Behavior::cruise_profile(progress, 0.14).0
}

/// 五种统一基础连接姿势（镜像区分左右站立朝向，确保起步、收步与 180° 踏步转身脚位严丝合缝）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CanonicalPose {
    FrontSit,    // 正面端坐
    StandRight,  // 朝右四脚站立
    StandLeft,   // 朝左四脚站立
    LieRight,    // 朝右趴卧
    SideLie,     // 侧卧翻肚
    CurledSleep, // 蜷缩酣睡
}

/// 行走阶段的三段式真实步态：迈步加速 (`stand-to-walk`) → 步频锁定巡航 (`walk`) → 收步停稳 (`walk-to-stand`)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkStage {
    Starting,
    Cruising,
    Stopping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Rest,
    Preparing,
    Rising,
    Standing,
    Walking,
    Arriving,
    Lowering,
    Settling,
    Stretching,
    Grooming,
    Observing,
    Performing,
}

/// 连贯行为故事中的下一步动作节点（避免生硬随机单跳，组成“醒来→坐起→打哈欠→散步→坐稳”、“喝水→离开”等自然行为链）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainStep {
    Activity(Activity),
    WakeStroll,
    Sitting(SittingAction),
    Stretch,
    Groom,
}

#[derive(Clone, Copy, Debug)]
enum PlayExit {
    Sit { clip: &'static str, from: f64 },
    RollRight,
}

/// 完整舞台下的固定物件工位横坐标（物件与猫咪完全解耦，猫动碗不动）。
pub const BED_STATION_X: f64 = 140.0;
const BED_REST_Y: f64 = 267.0;
const FLOOR_REST_Y: f64 = 286.0;
const BED_STEP_SPAN: f64 = 42.0;
const WALK_PLANT_REMAINING_PX: f64 = 0.35;
pub const WATER_STATION_X: f64 = 258.0;
pub const EAT_STATION_X: f64 = 360.0;
pub const PLAY_STATION_X: f64 = 660.0;
pub const PLAY_BALL_REST_OFFSET_X: f64 = 110.0;
pub const PLAY_BALL_MAX_OFFSET_X: f64 = 14.0;
pub const PLAY_BALL_DIAMETER: f32 = 46.25;

const PLAY_CONTACT_SECS: f64 = PLAY_ACTION_START_SECS + PLAY_CONTACT_FRAME as f64 * PLAY_FRAME_SECS;
const PLAY_BALL_SETTLE_SECS: f64 = 2.8;

pub fn play_ball_home_x(compact: bool) -> f64 {
    let station = if compact { 140.0 } else { PLAY_STATION_X };
    station + PLAY_BALL_REST_OFFSET_X
}

/// 画格 4 的爪尖落在球边，球随后减速滚出。其他帧数的素材沿用静止道具。
fn play_ball_offset(time: f64, frame_count: usize) -> f64 {
    if frame_count != 8 {
        return 0.0;
    }
    let t = time.rem_euclid(PLAY_CYCLE_SECS) - PLAY_CONTACT_SECS;
    let ease = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        v * v * (3.0 - 2.0 * v)
    };
    if !(0.0..PLAY_BALL_SETTLE_SECS).contains(&t) {
        0.0
    } else if t < 0.7 {
        PLAY_BALL_MAX_OFFSET_X * (1.0 - (1.0 - t / 0.7).powi(2))
    } else if t < 1.75 {
        PLAY_BALL_MAX_OFFSET_X
    } else {
        PLAY_BALL_MAX_OFFSET_X * (1.0 - ease((t - 1.75) / (PLAY_BALL_SETTLE_SECS - 1.75)))
    }
}

/// 端坐喝水多口舔水离散帧时长（对应 `10-drink-cat-only-preview` / `11-drink-with-fixed-bowl-preview` 13 帧原动图）。
pub const DRINK_DURATIONS_MS: [u32; 13] = [
    200, 250, 250, 180, 180, 180, 180, 180, 180, 180, 250, 250, 450,
];
pub const DRINK_TOTAL_SECS: f64 = 2.91;

const INPLACE_POISE_SECS: f64 = 0.14;
const HUB_BRIDGE_SECS: f64 = 0.88;
const CROUCH_BRIDGE_SECS: f64 = 1.10;
const FLOOR_NAP_BRIDGE_SECS: f64 = 0.90;
const EAT_BRIDGE_SECS: f64 = 0.98;
const EAT_BEFORE_FIRST_BITE_SECS: f64 = 0.36;
const EAT_HEAD_LIFT_FRAME: usize = 7;
const EAT_HEAD_LIFT_SECS: f64 =
    EAT_BEFORE_FIRST_BITE_SECS + EAT_HEAD_LIFT_FRAME as f64 * PLAY_FRAME_SECS;

fn meal_frame(time: f64) -> usize {
    let time = (time - EAT_BEFORE_FIRST_BITE_SECS).max(0.0);
    ((time / PLAY_FRAME_SECS) as usize).min(EAT_HEAD_LIFT_FRAME)
}
/// 玩球与打滚的专用姿势衔接按完整离散画格播放。
const PLAY_ROLL_BRIDGE_SECS: f64 = 1.26;

fn hub_bridge_secs(clip: &str) -> f64 {
    match clip {
        "sleep" => SLEEP_BRIDGE_SECS,
        "crouch" => CROUCH_BRIDGE_SECS,
        "eat" => EAT_BRIDGE_SECS,
        "play" | "roll" => PLAY_ROLL_BRIDGE_SECS,
        _ => HUB_BRIDGE_SECS,
    }
}
/// `wake-to-sit` 与 `sit-to-sleep` 原生 6 帧过渡节奏之和（[300,280,300,320,250,240]ms = 1.69s）。
const SLEEP_BRIDGE_SECS: f64 = 1.69;
/// `sit-to-stand` 起立过渡节奏之和（[180,200,220,220,200,180,180]ms = 1.38s）。
const RISE_BRIDGE_SECS: f64 = 1.38;
/// `stop-to-sit` 停步落座过渡节奏之和（[160,140,140,160,180,180,200,220]ms = 1.38s）。
const LOWER_BRIDGE_SECS: f64 = 1.38;
pub type TimedPose = (&'static str, usize, u32);

const STAND_TO_SIT_START: &[TimedPose] = &[
    ("stop-to-sit", 0, 80),
    ("stand-to-walk", 4, 100),
    ("sit-to-stand", 7, 100),
    ("sit-to-stand", 6, 110),
    ("sit-to-stand", 5, 120),
    ("sit-to-stand", 4, 140),
];
const SEATED_LANDING_END: &[TimedPose] = &[
    ("sit-to-stand", 3, 120),
    ("sit-to-stand", 2, 110),
    ("sit-to-stand", 1, 110),
];
const LEFT_SEATED_RECENTER: &[TimedPose] = &[
    ("wake-to-sit", 5, 115),
    ("wake-to-sit", 6, 90),
    ("frontsit", 0, 65),
];
const WATER_LANDING_END: &[TimedPose] = &[
    ("sit-to-stand", 3, 120),
    ("sit-to-stand", 2, 110),
    ("sit-to-stand", 1, 110),
    ("drink", 0, 80),
];
const FOOD_LANDING_END: &[TimedPose] = &[
    ("wake-to-sit", 5, 140),
    ("wake-to-sit", 4, 140),
    ("eat", 0, 100),
];

const STAND_POISE_SECS: f64 = 0.08;
/// `turn-right-to-left` 原地 180° 转身节奏之和（[120,180×6,120]ms = 1.32s）。
const STAND_TURN_SECS: f64 = 1.32;
const ARRIVE_POISE_SECS: f64 = 0.08;
const OBSERVE_POISE_SECS: f64 = 0.42;
const SETTLE_POISE_SECS: f64 = 0.14;
const WIND_DOWN_STEP_SECS: f64 = 0.09;
const BODY_WIND_DOWN_STEP_SECS: f64 = 0.14;
/// `12-sit-stretch-sit-preview` 端坐伸懒腰完整节奏（[350,240,240,300,750,300,240,240,600]ms = 3.26s）。
const STRETCH_SECS: f64 = 3.26;
/// `23-sit-groom-sit-preview` 端坐舔爪洗脸，包括落爪后坐稳的末帧停留。
// 时长来自 3140 毫秒的梳毛动作。
const GROOM_SECS: f64 = 3140.0 / 1000.0;

type FloorKey = (&'static str, usize, bool);

const SIT_CROUCH_KEYS: &[FloorKey] = &[
    ("frontsit", 0, false), ("wake-to-sit", 6, false), ("wake-to-sit", 5, false),
    ("wake-to-sit", 4, false), ("wake-to-sit", 3, false), ("wake-to-sit", 2, false),
    ("crouch", 0, false),
];
const SIT_ROLL_LEFT_KEYS: &[FloorKey] = &[
    ("sit-to-roll", 0, false), ("sit-to-roll", 1, false), ("sit-to-roll", 2, false),
    ("sit-to-roll", 3, false), ("sit-to-roll", 4, false), ("sit-to-roll", 5, false),
    ("sit-to-roll", 6, false), ("sit-to-roll", 7, false),
];
const SIT_ROLL_RIGHT_KEYS: &[FloorKey] = &[
    ("frontsit", 0, false), ("sit-to-play", 1, false), ("sit-to-play", 2, false),
    ("sit-to-play-tail", 0, false), ("sit-to-roll", 3, true), ("sit-to-roll", 4, true),
    ("sit-to-roll", 5, true), ("sit-to-roll", 6, true), ("sit-to-roll", 7, true),
];
const CROUCH_ROLL_LEFT_KEYS: &[FloorKey] = &[
    ("crouch", 0, false), ("wake-to-sit", 2, false), ("wake-to-sit", 3, false),
    ("wake-to-sit", 4, false), ("wake-to-sit", 5, false), ("wake-to-sit", 6, false),
    ("frontsit", 0, false), ("sit-to-roll", 1, false), ("sit-to-roll", 2, false),
    ("sit-to-roll", 3, false), ("sit-to-roll", 4, false), ("sit-to-roll", 5, false),
    ("sit-to-roll", 6, false), ("sit-to-roll", 7, false),
];
const CROUCH_ROLL_RIGHT_KEYS: &[FloorKey] = &[
    ("crouch", 0, false), ("sit-to-roll", 4, true), ("sit-to-roll", 5, true),
    ("sit-to-roll", 6, true), ("roll", 0, true),
];

#[derive(Clone, Copy, Debug)]
struct FloorTransition {
    ends: [Activity; 2],
    keys: &'static [FloorKey],
    seat: Option<usize>,
    from: usize,
    to: usize,
}

impl FloorTransition {
    fn between(from: Activity, to: Activity, roll_right: bool) -> Option<Self> {
        use Activity::{Crouch, FrontSit, Roll};
        let (ends, keys, seat) = match (from, to) {
            (FrontSit, Crouch) | (Crouch, FrontSit) => ([FrontSit, Crouch], SIT_CROUCH_KEYS, None),
            (FrontSit, Roll) | (Roll, FrontSit) => {
                let keys = if roll_right { SIT_ROLL_RIGHT_KEYS } else { SIT_ROLL_LEFT_KEYS };
                ([FrontSit, Roll], keys, None)
            }
            (Crouch, Roll) | (Roll, Crouch) if roll_right => {
                ([Crouch, Roll], CROUCH_ROLL_RIGHT_KEYS, None)
            }
            (Crouch, Roll) | (Roll, Crouch) => ([Crouch, Roll], CROUCH_ROLL_LEFT_KEYS, Some(6)),
            _ => return None,
        };
        let edge = keys.len() - 1;
        let (from, to) = if from == ends[0] { (0, edge) } else { (edge, 0) };
        Some(Self { ends, keys, seat, from, to })
    }

    fn frame(&self, progress: f64) -> usize {
        let p = eased_transition_progress(progress);
        (self.from as f64 + (self.to as f64 - self.from as f64) * p).round() as usize
    }

    fn retarget(self, progress: f64, desired: Activity) -> Self {
        let from = self.frame(progress);
        let end = self.keys.len() - 1;
        let to = if desired == self.ends[0] {
            0
        } else if desired == self.ends[1] {
            end
        } else {
            let closer_end = if from > end - from { end } else { 0 };
            if desired == Activity::FrontSit {
                self.seat.unwrap_or(closer_end)
            } else {
                closer_end
            }
        };
        Self { from, to, ..self }
    }

    fn landing(&self) -> Activity {
        if self.seat == Some(self.to) {
            Activity::FrontSit
        } else {
            self.ends[usize::from(self.to != 0)]
        }
    }
}

pub const STROLL_CRUISE_SPEED: f64 = 56.0;
pub const STROLL_MIN_DISTANCE: f64 = 24.0;
const WALK_CRUISE_SPEED: f64 = 73.0;

/// 生理节律与进食/饮水上限约束（杜绝无脑随机每天吃几十顿饭）：
pub const MAX_AUTO_MEALS_PER_DAY: u32 = 4;
pub const MIN_AUTO_MEAL_COOLDOWN_SECS: f64 = 10_800.0; // >= 3 小时才允许自主再进食
pub const MAX_AUTO_DRINKS_PER_DAY: u32 = 6;
pub const MIN_AUTO_DRINK_COOLDOWN_SECS: f64 = 2_400.0; // >= 40 分钟才允许自主再喝水

/// 24 小时生物钟时段（用于调整活跃度、睡意、进食窗口与夜间静谧）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayPeriod {
    Morning,   // 06:00 - 11:29：元气清醒，早餐窗口
    Midday,    // 11:30 - 14:29：午间饭点 + 晒太阳午睡
    Afternoon, // 14:30 - 17:59：下午稳重陪班
    Evening,   // 18:00 - 22:29：晚饭 + 傍晚轻微活跃
    LateNight, // 22:30 - 05:59：深夜静谧（高概率酣睡/趴卧，禁止跑酷与自主宵夜）
}

impl DayPeriod {
    pub fn from_minute_of_day(minute: u16) -> Self {
        let m = minute % 1440;
        if (360..690).contains(&m) {
            Self::Morning
        } else if (690..870).contains(&m) {
            Self::Midday
        } else if (870..1080).contains(&m) {
            Self::Afternoon
        } else if (1080..1350).contains(&m) {
            Self::Evening
        } else {
            Self::LateNight
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Morning => "清晨醒神",
            Self::Midday => "午间慵懒",
            Self::Afternoon => "工位陪班",
            Self::Evening => "傍晚放松",
            Self::LateNight => "深夜静谧",
        }
    }
}
/// `03-stand-to-walk-transparent-preview` 起步加速节奏之和（[180,120×6,140]ms = 1.02s）。
const WALK_START_SECS: f64 = 1.02;
const TURN_WALK_START_SECS: f64 = 0.56;
const WALK_STOP_SECS: f64 = 0.56;
/// 单轮 `walk` 周期（16 帧 × 110ms = 1.76s）对应的舞台真实跨步像素，确保脚掌落点与屏幕位移严格锁定零滑行。
const WALK_CYCLE_CLIP_SECS: f64 = 1.76;
const WALK_STRIDE_STAGE_PX: f64 = 56.0;
/// 起步加速收尾交接至巡航步态的 `gait_time` 锚点（16 帧 `110ms/f` 下对应 `walk-02` 起步）。
const WALK_HANDOFF_GAIT_TIME: f64 = 0.22;

/// 确定性轻量伪随机数生成器（驱动自然行为故事与散步路径）。
#[derive(Clone, Debug)]
struct SimpleRng(u64);

impl SimpleRng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 32) as u32
    }
    fn next_f64(&mut self) -> f64 {
        (self.next_u32() as f64) / (u32::MAX as f64 + 1.0)
    }
    fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }
    fn range_i32(&mut self, lo: i32, hi_exclusive: i32) -> i32 {
        if hi_exclusive <= lo {
            return lo;
        }
        let span = (hi_exclusive - lo) as u32;
        lo + (self.next_u32() % span) as i32
    }
}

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

    /// 当前有效的一天内分钟数（优先使用宿主同步的真实时间，纯离线单测按虚拟时钟推进）。
    #[inline]
    pub fn effective_minute_of_day(&self) -> u16 {
        self.wall_minute_of_day
            .unwrap_or_else(|| ((self.sim_clock_secs / 60.0).floor() as u64 % 1440) as u16)
    }

    #[inline]
    pub fn day_period(&self) -> DayPeriod {
        DayPeriod::from_minute_of_day(self.effective_minute_of_day())
    }

    /// 是否处于自然干饭时段窗口（早 07:30-10:00、午 11:30-13:30、晚 17:30-20:30、晚间加餐 21:00-22:15）。
    pub fn in_meal_window(&self) -> bool {
        let m = self.effective_minute_of_day();
        (450..=600).contains(&m)
            || (690..=810).contains(&m)
            || (1050..=1230).contains(&m)
            || (1260..=1335).contains(&m)
    }

    pub fn sync_real_clock(&mut self, minute_of_day: u16, day_key: &str) {
        self.wall_minute_of_day = Some(minute_of_day % 1440);
        if self.bio_day_key != day_key {
            self.bio_day_key = day_key.to_string();
            self.auto_meals_today = 0;
            self.auto_drinks_today = 0;
            self.last_meal_at_sim_secs = None;
            self.last_drink_at_sim_secs = None;
        }
    }

    pub fn restore_daily_pet_quotas(&mut self, day_key: &str, meals: u32, drinks: u32) {
        self.bio_day_key = day_key.to_string();
        self.auto_meals_today = meals;
        self.auto_drinks_today = drinks;
        if meals > 0 && self.last_meal_at_sim_secs.is_none() {
            // 重启恢复时赋予半个冷却周期保护，防止刚开机就连续吃第 N+1 顿
            self.last_meal_at_sim_secs = Some(self.sim_clock_secs - MIN_AUTO_MEAL_COOLDOWN_SECS * 0.35);
            self.hunger = self.hunger.min(0.18);
        }
        if drinks > 0 && self.last_drink_at_sim_secs.is_none() {
            self.last_drink_at_sim_secs = Some(self.sim_clock_secs - MIN_AUTO_DRINK_COOLDOWN_SECS * 0.4);
            self.thirst = self.thirst.min(0.20);
        }
    }

    pub fn set_owner_context(&mut self, focusing: bool, quiet_lunch: bool, music_playing: bool) {
        self.owner_focusing = focusing;
        self.owner_quiet_lunch = quiet_lunch;
        self.owner_music_playing = music_playing;
    }

    pub fn can_auto_eat(&self) -> bool {
        if self.auto_meals_today >= MAX_AUTO_MEALS_PER_DAY
            || self.day_period() == DayPeriod::LateNight
            || self.owner_focusing
        {
            return false;
        }
        let cooldown_ok = self
            .last_meal_at_sim_secs
            .is_none_or(|t| self.sim_clock_secs - t >= MIN_AUTO_MEAL_COOLDOWN_SECS);
        if !cooldown_ok {
            return false;
        }
        self.hunger >= 0.48 || (self.in_meal_window() && self.hunger >= 0.24)
    }

    pub fn can_auto_drink(&self) -> bool {
        if self.auto_drinks_today >= MAX_AUTO_DRINKS_PER_DAY || self.owner_focusing {
            return false;
        }
        let cooldown_ok = self
            .last_drink_at_sim_secs
            .is_none_or(|t| self.sim_clock_secs - t >= MIN_AUTO_DRINK_COOLDOWN_SECS);
        cooldown_ok && self.thirst >= 0.34
    }

    pub fn take_just_ate(&mut self) -> bool {
        std::mem::take(&mut self.just_ate_pending)
    }

    pub fn take_just_drank(&mut self) -> bool {
        std::mem::take(&mut self.just_drank_pending)
    }

    pub fn bio_status_summary(&self) -> &'static str {
        if self.owner_focusing || self.focus_locked {
            "安静陪读"
        } else if self.day_period() == DayPeriod::LateNight
            || matches!(self.current, Activity::BedSleep | Activity::GroundSleep)
        {
            if self.day_period() == DayPeriod::LateNight {
                "深夜好梦"
            } else {
                "小憩养神"
            }
        } else if self.current == Activity::Eat {
            "认真干饭"
        } else if self.drinking_active || self.current == Activity::Drink {
            "咕嘟补水"
        } else if self.owner_music_playing && self.current == Activity::FrontSit {
            "竖耳听歌"
        } else if self.hunger < 0.22 && self.last_meal_at_sim_secs.is_some() {
            "吃饱满足"
        } else if self.energy >= 0.65 {
            "元气陪班"
        } else {
            "悠闲打盹"
        }
    }

    fn record_meal_completed(&mut self) {
        self.auto_meals_today = self.auto_meals_today.saturating_add(1);
        self.last_meal_at_sim_secs = Some(self.sim_clock_secs);
        self.hunger = 0.0;
        self.just_ate_pending = true;
    }

    fn record_drink_completed(&mut self) {
        let already_counted = self
            .last_drink_at_sim_secs
            .is_some_and(|t| (self.sim_clock_secs - t) < 30.0);
        if !already_counted {
            self.auto_drinks_today = self.auto_drinks_today.saturating_add(1);
            self.last_drink_at_sim_secs = Some(self.sim_clock_secs);
            self.thirst = 0.0;
            self.just_drank_pending = true;
        }
    }

    /// 根据性格、生物钟时段、生理驱力与主人同频状态挑选下一个不重复的日常活动。
    pub fn pick_next_activity(&mut self) -> Activity {
        let base_weights: [(Activity, u32); 9] = match self.personality {
            Personality::Gentle => [
                (Activity::BedSleep, 11),
                (Activity::Eat, 12),
                (Activity::Drink, 10),
                (Activity::Play, 11),
                (Activity::Roll, 9),
                (Activity::Crouch, 16),
                (Activity::GroundSleep, 10),
                (Activity::FrontSit, 16),
                (Activity::Stroll, 11),
            ],
            Personality::Clingy => [
                (Activity::BedSleep, 8),
                (Activity::Eat, 11),
                (Activity::Drink, 10),
                (Activity::Play, 11),
                (Activity::Roll, 11),
                (Activity::Crouch, 17),
                (Activity::GroundSleep, 8),
                (Activity::FrontSit, 20),
                (Activity::Stroll, 10),
            ],
            Personality::Aloof => [
                (Activity::BedSleep, 16),
                (Activity::Eat, 10),
                (Activity::Drink, 9),
                (Activity::Play, 7),
                (Activity::Roll, 7),
                (Activity::Crouch, 18),
                (Activity::GroundSleep, 15),
                (Activity::FrontSit, 13),
                (Activity::Stroll, 8),
            ],
            Personality::Playful => [
                (Activity::BedSleep, 7),
                (Activity::Eat, 14),
                (Activity::Drink, 11),
                (Activity::Play, 18),
                (Activity::Roll, 13),
                (Activity::Crouch, 9),
                (Activity::GroundSleep, 7),
                (Activity::FrontSit, 11),
                (Activity::Stroll, 16),
            ],
        };

        let period = self.day_period();
        let was_sleeping = matches!(self.current, Activity::BedSleep | Activity::GroundSleep);
        let allow_eat = self.can_auto_eat();
        let allow_drink = self.can_auto_drink();
        let mut candidates: Vec<(Activity, u32)> = Vec::with_capacity(9);
        let mut total = 0u32;
        for (act, base_w) in base_weights {
            if act == self.current {
                continue;
            }
            if (self.compact_mode && act == Activity::Stroll) || !self.can_request_prop(act) {
                continue;
            }
            if was_sleeping && matches!(act, Activity::BedSleep | Activity::GroundSleep) {
                continue;
            }
            if act == Activity::Eat && !allow_eat {
                continue;
            }
            if act == Activity::Drink && !allow_drink {
                continue;
            }

            let mut w = base_w as f64;
            match period {
                DayPeriod::Morning => {
                    if matches!(act, Activity::FrontSit | Activity::Stroll | Activity::Play) {
                        w *= 1.35;
                    }
                    if matches!(act, Activity::BedSleep | Activity::GroundSleep) {
                        w *= 0.70;
                    }
                }
                DayPeriod::Midday => {
                    if matches!(act, Activity::BedSleep | Activity::GroundSleep | Activity::Crouch) {
                        w *= 1.55;
                    }
                    if matches!(act, Activity::Play | Activity::Stroll) {
                        w *= 0.65;
                    }
                }
                DayPeriod::Afternoon => {}
                DayPeriod::Evening => {
                    if matches!(act, Activity::Play | Activity::Roll | Activity::FrontSit) {
                        w *= 1.25;
                    }
                }
                DayPeriod::LateNight => {
                    match act {
                        Activity::BedSleep | Activity::GroundSleep => w *= 3.2,
                        Activity::Crouch => w *= 2.0,
                        Activity::Play | Activity::Stroll | Activity::Roll => w = 0.0,
                        Activity::FrontSit => w *= 0.55,
                        _ => {}
                    }
                }
            }

            if self.owner_quiet_lunch && matches!(act, Activity::BedSleep | Activity::GroundSleep | Activity::Crouch) {
                w *= 1.45;
            }
            if self.owner_music_playing && matches!(act, Activity::FrontSit | Activity::Crouch) {
                w *= 1.45;
            }
            if self.energy < 0.35 && matches!(act, Activity::BedSleep | Activity::GroundSleep | Activity::Crouch) {
                w *= 1.45;
            } else if self.energy < 0.30 && matches!(act, Activity::Play | Activity::Stroll) {
                w *= 0.50;
            }
            if act == Activity::Eat && allow_eat && (self.in_meal_window() || self.hunger > 0.65) {
                w *= 1.65;
            }
            if act == Activity::Drink && allow_drink && self.thirst > 0.60 {
                w *= 1.45;
            }

            let wi = w.round().max(0.0) as u32;
            if wi > 0 {
                candidates.push((act, wi));
                total += wi;
            }
        }
        if total == 0 {
            return Activity::FrontSit;
        }
        let mut pick = self.rng.next_u32() % total;
        for (act, w) in candidates {
            if pick < w {
                return act;
            }
            pick -= w;
        }
        Activity::FrontSit
    }

    /// 根据进宝性格与前序状态挑选一个不重复的端坐单次小动作。
    fn pick_sitting_action(&mut self, from_activity: Activity) -> SittingAction {
        let base_weights: [(SittingAction, u32); 4] = match self.personality {
            Personality::Gentle => [
                (SittingAction::PetHead, 10),
                (SittingAction::Blink, 12),
                (SittingAction::HeadTilt, 10),
                (SittingAction::RaisePaw, 8),
            ],
            Personality::Clingy => [
                (SittingAction::PetHead, 16),
                (SittingAction::Blink, 8),
                (SittingAction::HeadTilt, 10),
                (SittingAction::RaisePaw, 14),
            ],
            Personality::Aloof => [
                (SittingAction::PetHead, 6),
                (SittingAction::Blink, 14),
                (SittingAction::HeadTilt, 12),
                (SittingAction::RaisePaw, 6),
            ],
            Personality::Playful => [
                (SittingAction::PetHead, 12),
                (SittingAction::Blink, 8),
                (SittingAction::HeadTilt, 12),
                (SittingAction::RaisePaw, 14),
            ],
        };

        let was_sleeping = matches!(from_activity, Activity::BedSleep | Activity::GroundSleep);
        let mut candidates: Vec<(SittingAction, u32)> = Vec::with_capacity(4);
        let mut total = 0u32;
        for (sa, mut w) in base_weights {
            if Some(sa) == self.last_sitting_action {
                continue;
            }
            if was_sleeping && sa == SittingAction::Blink {
                w += 8;
            }
            candidates.push((sa, w));
            total += w;
        }
        if total == 0 {
            return if was_sleeping {
                SittingAction::Blink
            } else {
                SittingAction::HeadTilt
            };
        }
        let mut pick = self.rng.next_u32() % total;
        for (sa, w) in candidates {
            if pick < w {
                return sa;
            }
            pick -= w;
        }
        SittingAction::PetHead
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

    fn wind_down_secs(&self) -> f64 {
        self.performing_wind_down.as_ref().map_or(0.0, |(_, _, secs)| *secs)
    }

    fn wind_down_frame(&self) -> Option<(&str, usize)> {
        let (clip, steps, secs) = self.performing_wind_down.as_ref()?;
        if self.elapsed >= *secs {
            return None;
        }
        let step = (self.elapsed / secs * steps.len() as f64) as usize;
        steps.get(step).map(|&frame| (clip.as_str(), frame))
    }

    /// 计算当前画格，供打断时从原姿势自然收尾。
    fn current_action_frame(&self) -> Option<(&str, usize)> {
        if let Some(frame) = self.wind_down_frame() {
            return Some(frame);
        }
        let clip_t = (self.elapsed - self.wind_down_secs()).max(0.0);
        let (clip, durs) = match self.phase {
            Phase::Rest if self.current == Activity::Play => {
                return Some(("play", play_frame(clip_t)));
            }
            Phase::Rest if self.current == Activity::Roll => {
                return Some(("roll", roll_frame(clip_t)));
            }
            Phase::Rest if self.current == Activity::Eat && self.meal_bridge_available => {
                return Some(("eat", meal_frame(clip_t)));
            }
            Phase::Lowering if self.current == Activity::Eat && self.landing == Activity::Eat
                && self.bowl_landing_at(Activity::Eat).is_some() =>
            {
                return Some(("eat", 0));
            }
            Phase::Stretching => ("stretch", STRETCH_DURATIONS_MS.as_slice()),
            Phase::Grooming => ("groom", GROOM_DURATIONS_MS.as_slice()),
            Phase::Performing if self.drinking_active => ("drink", DRINK_DURATIONS_MS.as_slice()),
            Phase::Performing => {
                let sa = self.active_sitting_action?;
                (sa.clip_name(), sa.frame_durations_ms())
            }
            _ => return None,
        };
        let t_ms = clip_t * 1000.0;
        let mut acc = 0.0;
        for (idx, &d) in durs.iter().enumerate() {
            let span = d.max(20) as f64;
            if t_ms < acc + span {
                return Some((clip, idx));
            }
            acc += span;
        }
        Some((clip, durs.len().saturating_sub(1)))
    }

    fn capture_performing_wind_down(&mut self) -> f64 {
        let Some((clip, cur_idx)) = self.current_action_frame() else {
            self.performing_wind_down = None;
            return 0.0;
        };
        let prev_clip = clip.to_owned();
        let last_idx = match clip {
            "blink" => 4,
            "drink" => DRINK_DURATIONS_MS.len() - 1,
            "pet-head" => SittingAction::PetHead.frame_durations_ms().len() - 1,
            _ => 7,
        };
        let steps: Vec<usize> = if prev_clip == "drink" {
            if cur_idx == 0 || cur_idx >= last_idx {
                Vec::new()
            } else if cur_idx < 3 {
                (0..=cur_idx).rev().collect()
            } else if cur_idx < 10 {
                vec![cur_idx, 10, 11, 12]
            } else {
                (cur_idx..=last_idx).collect()
            }
        } else if prev_clip == "pet-head" {
            if cur_idx == 0 || cur_idx >= last_idx {
                Vec::new()
            } else if cur_idx <= last_idx / 2 {
                (0..=cur_idx).rev().collect()
            } else {
                (cur_idx..=last_idx).collect()
            }
        } else if prev_clip == "roll" {
            match cur_idx {
                0 => Vec::new(),
                1..=3 => vec![cur_idx, 5, 6, 7, 0],
                _ => (cur_idx..=7).chain([0]).collect(),
            }
        } else if prev_clip == "stretch" {
            match cur_idx {
                0 | 8 => Vec::new(),
                1..=3 => (0..=cur_idx).rev().collect(),
                _ => (cur_idx..=8).collect(),
            }
        } else if prev_clip == "groom" {
            match cur_idx {
                0 | 9 => Vec::new(),
                1..=2 => (0..=cur_idx).rev().collect(),
                3..=6 => vec![cur_idx, 7, 8, 9],
                _ => (cur_idx..=9).collect(),
            }
        } else if prev_clip == "play" {
            play_release_frames(self.elapsed)
        } else if prev_clip == "eat" {
            match cur_idx {
                0..=2 => vec![cur_idx, 6, EAT_HEAD_LIFT_FRAME],
                EAT_HEAD_LIFT_FRAME => Vec::new(),
                _ => (cur_idx..=EAT_HEAD_LIFT_FRAME).collect(),
            }
        } else if cur_idx == 0 || cur_idx >= last_idx {
            Vec::new()
        } else if cur_idx <= last_idx / 2 {
            (0..cur_idx).rev().collect()
        } else {
            ((cur_idx + 1)..=last_idx).collect()
        };
        if steps.is_empty() {
            self.performing_wind_down = None;
            0.0
        } else {
            let step_secs = if matches!(
                prev_clip.as_str(),
                "roll" | "stretch" | "drink" | "eat" | "play" | "groom"
            ) {
                BODY_WIND_DOWN_STEP_SECS
            } else {
                WIND_DOWN_STEP_SECS
            };
            let secs = steps.len() as f64 * step_secs;
            self.performing_wind_down = Some((prev_clip, steps, secs));
            secs
        }
    }

    fn start_performing(&mut self, action: SittingAction, interrupted: bool) {
        let lead_secs = if interrupted {
            self.capture_performing_wind_down()
        } else {
            self.performing_wind_down = None;
            0.0
        };
        self.sitting_action_pending = None;
        self.drink_pending = None;
        self.drinking_active = false;
        self.stretch_pending = false;
        self.groom_pending = false;
        self.stroll_remaining = 0;
        self.current = Activity::FrontSit;
        self.desired = Activity::FrontSit;
        self.landing = Activity::FrontSit;
        self.target_x = self.x;
        self.speed = 0.0;
        self.facing_left = false;
        self.departure_clip = None;
        self.active_sitting_action = Some(action);
        self.last_sitting_action = Some(action);
        self.performing_interrupt = interrupted && lead_secs > 0.0;
        self.sitting_action_count += 1;
        self.begin(Phase::Performing, action.natural_clip_secs() + lead_secs);
    }

    fn start_drinking(&mut self, clip_secs: f64, return_activity: Activity, interrupted: bool) {
        let lead_secs = if interrupted {
            self.capture_performing_wind_down()
        } else {
            self.performing_wind_down = None;
            0.0
        };
        self.sitting_action_pending = None;
        self.drink_pending = None;
        self.stretch_pending = false;
        self.groom_pending = false;
        self.stroll_remaining = 0;
        self.drink_return_activity = return_activity;
        self.current = return_activity;
        self.desired = return_activity;
        self.landing = return_activity;
        self.target_x = self.x;
        self.speed = 0.0;
        self.facing_left = false;
        self.departure_clip = None;
        self.active_sitting_action = None;
        self.drinking_active = true;
        self.record_drink_completed();
        self.performing_interrupt = interrupted && lead_secs > 0.0;
        self.begin(Phase::Performing, clip_secs.max(1.2) + lead_secs);
    }

    pub fn next_swat_angle(&mut self) -> f32 {
        self.rng.range_f64(0.0, std::f64::consts::TAU) as f32
    }

    /// 每种活动自然停留的随机时长（秒），结合生物钟与精力动态调节。
    fn random_rest_duration(&mut self, activity: Activity) -> f64 {
        let mut scale = match self.personality {
            Personality::Playful => 0.82,
            Personality::Aloof => 1.22,
            Personality::Gentle | Personality::Clingy => 1.0,
        };
        if self.day_period() == DayPeriod::LateNight
            && matches!(activity, Activity::BedSleep | Activity::GroundSleep | Activity::Crouch)
        {
            scale *= 1.38;
        } else if self.day_period() == DayPeriod::Midday
            && matches!(activity, Activity::BedSleep | Activity::GroundSleep)
        {
            scale *= 1.18;
        }
        let (lo, hi) = match activity {
            Activity::Roll => (38.0, 75.0),
            Activity::Drink => (42.0, 82.0),
            Activity::Eat => (60.0, 115.0),
            Activity::Stroll => (70.0, 140.0),
            Activity::Play => (90.0, 175.0),
            Activity::FrontSit => (115.0, 225.0),
            Activity::Crouch => (135.0, 260.0),
            Activity::GroundSleep => (170.0, 310.0),
            Activity::BedSleep => (200.0, 360.0),
        };
        self.rng.range_f64(lo * scale, hi * scale)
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

    #[inline]
    fn prepare_duration(&self, wd_secs: f64) -> f64 {
        let dep = self.departure_clip();
        if dep == "eat" && self.meal_bridge_available && !self.stretch_pending
            && (self.seated_handoffs_available || !self.will_travel())
        {
            return wd_secs + INPLACE_POISE_SECS;
        }
        if (self.will_travel() || self.stretch_pending) && dep != "frontsit" {
            let bridge = hub_bridge_secs(dep);
            wd_secs + bridge
        } else {
            wd_secs.max(INPLACE_POISE_SECS)
        }
    }

    fn prepare_from_rest(&mut self) {
        let wd_secs = self.capture_performing_wind_down();
        self.departure_clip = Some(self.current.rest_clip());
        self.begin(Phase::Preparing, self.prepare_duration(wd_secs));
    }

    pub fn set_compact_mode(&mut self, compact: bool) {
        if self.compact_mode == compact {
            return;
        }
        self.compact_mode = compact;
        self.chain_queue.clear();
        if self.edge_peek {
            return;
        }
        if compact {
            self.x = 140.0;
            self.target_x = 140.0;
            self.y = 286.0;
            self.target_y = 286.0;
            self.facing_left = false;
            self.speed = 0.0;
            if self.phase == Phase::Walking {
                self.enter_rest(if self.desired == Activity::Stroll {
                    Activity::FrontSit
                } else {
                    self.desired
                });
            }
        } else {
            let dest = self.destination(self.current);
            self.x = dest;
            self.target_x = dest;
            self.y = self.rest_y_for(self.current);
            self.target_y = self.y;
        }
    }

    /// 当用户将进宝拖放到屏幕边缘/角落松手时，若当前处于无绑定物件的自由静息态，
    /// 将虚拟跑道横坐标平滑对齐至屏幕内侧区间 `[140..660]`，保证松手零跳变且后续散步始终朝屏幕内展开。
    pub fn relocate_stationary_x(&mut self, new_x: f64) {
        if self.compact_mode
            || self.edge_peek
            || self.phase != Phase::Rest
            || matches!(
                self.current,
                Activity::BedSleep | Activity::Drink | Activity::Eat | Activity::Play
            )
        {
            return;
        }
        let clamped = new_x.clamp(140.0, 660.0);
        self.x = clamped;
        self.target_x = clamped;
        self.from_x = clamped;
        self.pending_x = clamped;
    }

    /// 控制睡觉时是否使用软垫猫窝道具（默认关闭，睡觉直接落在 `y = 286` 地面）。
    pub fn set_use_bed_prop(&mut self, use_bed: bool) {
        if self.use_bed_prop == use_bed {
            return;
        }
        self.use_bed_prop = use_bed;
        if !self.compact_mode
            && !self.edge_peek
            && self.current == Activity::BedSleep
            && self.phase == Phase::Rest
        {
            self.y = self.rest_y_for(Activity::BedSleep);
            self.target_y = self.y;
        }
    }

    /// 切换屏幕贴边探头状态：贴边时锁定为正面端坐 `FrontSit` 静止态，唤回桌面时恢复对应工位坐标。
    pub fn set_edge_peek(&mut self, peek: bool) {
        if self.edge_peek == peek {
            return;
        }
        self.edge_peek = peek;
        self.chain_queue.clear();
        if peek {
            self.x = 140.0;
            self.target_x = 140.0;
            self.y = 286.0;
            self.target_y = 286.0;
            self.facing_left = false;
            self.clear_daily_motion();
        } else if self.compact_mode {
            self.x = 140.0;
            self.target_x = 140.0;
            self.y = 286.0;
            self.target_y = 286.0;
        } else {
            let dest = self.destination(self.current);
            self.x = dest;
            self.target_x = dest;
            self.y = self.rest_y_for(self.current);
            self.target_y = self.y;
        }
    }

    /// Enter a stationary mode without finishing an earlier meal, stretch or queued walk.
    fn clear_daily_motion(&mut self) {
        self.chain_queue.clear();
        self.speed = 0.0;
        self.redirect_pending = false;
        self.stretch_pending = false;
        self.groom_pending = false;
        self.sitting_action_pending = None;
        self.drink_pending = None;
        self.active_sitting_action = None;
        self.drinking_active = false;
        self.performing_interrupt = false;
        self.performing_wind_down = None;
        self.desired = Activity::FrontSit;
        self.landing = Activity::FrontSit;
        if self.current != Activity::FrontSit || self.phase != Phase::Rest {
            self.enter_rest(Activity::FrontSit);
        }
    }

    pub fn enter_office(&mut self) {
        self.automatic = false;
        self.clear_daily_motion();
        self.request_sitting_action_for_secs(SittingAction::Blink, 5);
    }

    pub fn description(&self, music_title: Option<&str>) -> String {
        if self.phase == Phase::Performing {
            if self.drinking_active {
                return "咕嘟，喝口水".into();
            }
            if let Some(sa) = self.active_sitting_action {
                return sa.caption().into();
            }
        }
        if self.phase == Phase::Stretching {
            return "伸个懒腰".into();
        }
        if self.phase == Phase::Grooming {
            return "舔爪洗脸".into();
        }
        if self.phase == Phase::Preparing {
            if matches!(self.current, Activity::BedSleep | Activity::GroundSleep) {
                return "刚睡醒".into();
            }
            return "换个姿势".into();
        }
        if self.phase == Phase::Observing {
            return "停下看看".into();
        }
        if self.phase == Phase::Walking && self.is_strolling() {
            return match self.walk_stage {
                WalkStage::Starting => "出发散步".into(),
                WalkStage::Cruising => "慢慢溜达".into(),
                WalkStage::Stopping => "走累啦".into(),
            };
        }
        if self.phase == Phase::Walking {
            return match self.desired {
                Activity::Drink => "去喝水".into(),
                Activity::Eat => "去吃饭".into(),
                Activity::BedSleep => {
                    if self.use_bed_prop {
                        "回窝睡觉".into()
                    } else {
                        "找个地方睡".into()
                    }
                }
                Activity::Play => "去玩球".into(),
                _ => "走过去".into(),
            };
        }
        if self.phase == Phase::Rising {
            return "起身啦".into();
        }
        if self.phase == Phase::Standing || self.phase == Phase::Arriving {
            if self.standing_turning {
                return "转个身".into();
            }
            return "站稳啦".into();
        }
        if self.phase == Phase::Lowering || self.phase == Phase::Settling {
            if matches!(
                self.desired,
                Activity::FrontSit | Activity::Stroll | Activity::Drink
            ) {
                return "坐稳啦".into();
            }
            return "慢慢趴下".into();
        }
        if music_title.is_some() && self.current == Activity::FrontSit {
            return "陪你听歌".into();
        }
        match self.current {
            Activity::BedSleep => {
                if self.use_bed_prop {
                    "窝里做梦".into()
                } else {
                    "在桌角做梦".into()
                }
            }
            Activity::Drink => "喝完啦".into(),
            Activity::Eat => "咔嚓吃饭".into(),
            Activity::Play => "拨拨毛线球".into(),
            Activity::Roll => "翻个肚皮".into(),
            Activity::Crouch => "揣手陪你".into(),
            Activity::GroundSleep => "趴着打个盹".into(),
            Activity::FrontSit => "安静陪你".into(),
            Activity::Stroll => "散完步啦".into(),
        }
    }

    pub fn request(&mut self, activity: Activity) {
        if !self.can_request_prop(activity) {
            return;
        }
        self.chain_queue.clear();
        self.manual_hold_remaining = 240.0;
        self.groom_pending = false;
        self.stretch_pending = false;
        self.request_core(activity);
    }

    pub fn request_for_secs(&mut self, activity: Activity, hold_secs: i64) {
        if !self.can_request_prop(activity) {
            return;
        }
        self.chain_queue.clear();
        self.manual_hold_remaining = (hold_secs.max(5)) as f64;
        self.request_core(activity);
    }

    /// 触发样板完整流程：睡醒抬头 → 坐起伸懒腰 → 起身散步 → 停下坐稳。
    /// 若当前处于其他姿态，先平滑进入蜷缩睡姿小憩片刻，再自动走完醒来散步全链路。
    pub fn request_wake_stroll_showcase(&mut self) {
        if self.edge_peek {
            return;
        }
        self.chain_queue.clear();
        self.manual_hold_remaining = 0.0;
        if self.phase == Phase::Rest
            && matches!(self.current, Activity::BedSleep | Activity::GroundSleep)
        {
            self.chained_episodes += 1;
            self.manual_hold_remaining = 180.0;
            self.stretch_pending = true;
            self.request_core(Activity::Stroll);
        } else {
            self.chain_queue.push_back(ChainStep::WakeStroll);
            self.chained_episodes += 1;
            self.route_to_activity(Activity::GroundSleep);
            self.auto_rest_remaining = 2.5;
        }
    }

    pub fn ready_to_resume_office(&self) -> bool {
        !self.edge_peek
            && self.phase == Phase::Rest
            && self.current != Activity::FrontSit
            && self.manual_hold_remaining <= 0.0
            && self.chain_queue.is_empty()
    }

    /// 请求执行一次指定的正面端坐小动作（若在睡觉/趴卧则先经中心桥接坐起，再播放一遍回到安静端坐）。
    pub fn request_sitting_action(&mut self, action: SittingAction) {
        self.request_sitting_action_for_secs(action, 150);
    }

    pub fn request_sitting_action_for_secs(&mut self, action: SittingAction, hold_secs: i64) {
        if self.edge_peek {
            return;
        }
        self.chain_queue.clear();
        self.manual_hold_remaining = (hold_secs.max(5)) as f64;
        self.drink_pending = None;
        self.stretch_pending = false;
        self.groom_pending = false;
        self.stroll_remaining = 0;
        if self.phase == Phase::Rest
            && matches!(
                self.current,
                Activity::FrontSit | Activity::Stroll | Activity::Drink
            )
        {
            self.start_performing(action, false);
        } else if self.phase == Phase::Performing {
            if !self.drinking_active && self.active_sitting_action == Some(action) {
                return;
            }
            self.start_performing(action, true);
        } else {
            self.sitting_action_pending = Some(action);
            let stay_in_place = self.phase == Phase::Rest;
            if stay_in_place {
                self.desired = Activity::FrontSit;
                self.target_x = self.x;
                self.prepare_from_rest();
            } else {
                self.route_to_activity(Activity::FrontSit);
            }
        }
    }

    /// 请求走到水碗前低头喝水（`走到水碗前 → 低头喝水 → 抬头 → 端坐`，若已在水碗前则直接端坐低头喝水）。
    pub fn request_drink(&mut self, drink_clip_secs: Option<f64>) {
        if self.edge_peek || !self.lock_prop_station(Activity::Drink) {
            return;
        }
        self.chain_queue.clear();
        let secs = drink_clip_secs.unwrap_or(DRINK_TOTAL_SECS).max(1.2);
        self.manual_hold_remaining = self.manual_hold_remaining.max(90.0);
        self.sitting_action_pending = None;
        self.stretch_pending = false;
        self.groom_pending = false;
        self.stroll_remaining = 0;

        let station_x = self.prop_station_x(Activity::Drink);
        let at_station = (self.x - station_x).abs() <= 2.0;
        if self.phase == Phase::Rest && self.current.rest_clip() == "frontsit" && at_station {
            self.start_drinking(secs, Activity::Drink, false);
        } else if self.phase == Phase::Performing && at_station {
            if self.drinking_active {
                return;
            }
            self.start_drinking(secs, Activity::Drink, true);
        } else {
            self.drink_pending = Some(secs);
            self.route_to_activity(Activity::Drink);
        }
    }

    pub fn resume_auto(&mut self) {
        self.automatic = true;
        self.release_manual_hold();
    }

    pub fn release_manual_hold(&mut self) {
        self.manual_hold_remaining = 0.0;
        if self.phase == Phase::Rest && self.auto_rest_remaining > 25.0 {
            self.auto_rest_remaining = self.rng.range_f64(8.0, 22.0);
        }
    }

    fn gesture_floor_x(&self) -> f64 {
        if self.compact_mode || !self.use_bed_prop || (self.x - self.bed_station).abs() >= 165.0 {
            return self.x;
        }
        let right = self.bed_station + 185.0;
        let left = self.bed_station - 185.0;
        if let Some((lo, hi)) = self.stroll_limits {
            if right <= hi {
                right.max(lo)
            } else if left >= lo {
                left.min(hi)
            } else if self.bed_station - lo > hi - self.bed_station {
                lo
            } else {
                hi
            }
        } else {
            right
        }
    }

    pub fn request_gesture(&mut self, stretch: bool) {
        if self.edge_peek
            || matches!((stretch, self.phase), (true, Phase::Stretching) | (false, Phase::Grooming))
        {
            return;
        }
        self.chain_queue.clear();
        self.sitting_action_pending = None;
        self.drink_pending = None;
        self.manual_hold_remaining = 180.0;
        let floor_x = self.gesture_floor_x();
        if stretch {
            self.groom_pending = false;
            self.stretch_pending = true;
            self.stroll_remaining = 0;
            if self.phase == Phase::Performing {
                let wd_secs = self.capture_performing_wind_down();
                self.active_sitting_action = None;
                self.drinking_active = false;
                self.performing_interrupt = false;
                self.departure_clip = Some("frontsit");
                self.desired = Activity::FrontSit;
                self.target_x = floor_x;
                self.begin(Phase::Preparing, self.prepare_duration(wd_secs));
            } else if self.phase == Phase::Rest {
                if floor_x == self.x {
                    self.desired = if matches!(
                        self.current,
                        Activity::BedSleep
                            | Activity::GroundSleep
                            | Activity::Stroll
                            | Activity::Drink
                    ) {
                        Activity::FrontSit
                    } else {
                        self.current
                    };
                    self.target_x = self.x;
                } else {
                    self.desired = Activity::FrontSit;
                    self.target_x = floor_x;
                }
                self.prepare_from_rest();
            } else {
                self.route_to_activity(Activity::FrontSit);
            }
        } else if self.phase == Phase::Performing {
            let wd_secs = self.capture_performing_wind_down();
            self.active_sitting_action = None;
            self.drinking_active = false;
            self.performing_interrupt = false;
            self.stretch_pending = false;
            self.groom_pending = false;
            self.stroll_remaining = 0;
            self.departure_clip = Some("groom");
            self.groom_count += 1;
            self.desired = Activity::FrontSit;
            self.target_x = self.x;
            self.begin(Phase::Grooming, GROOM_SECS + wd_secs);
        } else if self.phase == Phase::Rest {
            self.performing_wind_down = None;
            self.stretch_pending = false;
            self.groom_pending = false;
            self.stroll_remaining = 0;
            if self.current.rest_clip() == "frontsit" {
                self.departure_clip = Some("groom");
                self.groom_count += 1;
                self.desired = self.current;
                self.target_x = self.x;
                self.begin(Phase::Grooming, GROOM_SECS);
            } else {
                // 先从睡姿/趴姿/吃粮姿经五枢纽桥接坐回 FrontSit，再无缝进入 sit-to-groom → groom
                self.groom_pending = true;
                self.desired = Activity::FrontSit;
                self.target_x = if !self.compact_mode
                    && self.use_bed_prop
                    && self.current == Activity::BedSleep
                {
                    floor_x
                } else {
                    self.x
                };
                self.prepare_from_rest();
            }
        } else {
            self.stretch_pending = false;
            self.groom_pending = true;
            self.stroll_remaining = 0;
            self.route_to_activity(Activity::FrontSit);
        }
    }

    /// Settle at the current feet before a window walk, including when its invitation is withdrawn.
    pub fn prepare_for_window_perch(&mut self) {
        self.request_for_secs(Activity::FrontSit, 5);
        if self.phase == Phase::Walking {
            if self.walk_stage != WalkStage::Stopping {
                self.enter_walk_stopping(0.5 * self.speed * WALK_STOP_SECS);
            }
        } else {
            self.target_x = self.x;
        }
        self.redirect_pending = false;
        self.pending_x = self.target_x;
    }

    pub fn request_core(&mut self, activity: Activity) {
        if !self.can_request_prop(activity) {
            return;
        }
        self.sitting_action_pending = None;
        if activity != Activity::Drink {
            self.drink_pending = None;
        }
        self.route_to_activity(activity);
    }

    fn enter_walk_stopping(&mut self, rem_dist: f64) {
        let dir = if self.facing_left { -1.0 } else { 1.0 };
        let remaining = ((self.target_x - self.x) * dir).max(0.0);
        let d_stop = rem_dist.clamp(0.0, remaining);
        if d_stop <= f64::EPSILON {
            self.target_x = self.x;
            self.speed = 0.0;
            self.begin(Phase::Arriving, ARRIVE_POISE_SECS);
            return;
        }
        let v0 = self.speed.max(18.0);
        let stop_dur = if d_stop > 0.8 {
            (2.0 * d_stop / v0).clamp(0.34, 0.78)
        } else {
            0.34
        };
        self.walk_stage = WalkStage::Stopping;
        self.walk_stage_elapsed = 0.0;
        self.walk_stage_dur = stop_dur;
        self.walk_stop_from_x = self.x;
        self.walk_stop_dist = d_stop;
        self.target_x = self.x + dir * d_stop;
    }

    fn route_to_activity(&mut self, mut activity: Activity) {
        if self.edge_peek {
            self.sitting_action_pending = None;
            self.drink_pending = None;
            self.active_sitting_action = None;
            self.drinking_active = false;
            self.performing_interrupt = false;
            self.performing_wind_down = None;
            self.desired = Activity::FrontSit;
            if self.current != Activity::FrontSit || self.phase != Phase::Rest {
                self.enter_rest(Activity::FrontSit);
            }
            return;
        }
        if self.compact_mode && activity == Activity::Stroll {
            activity = Activity::FrontSit;
        }
        if !self.lock_prop_station(activity) {
            return;
        }
        if activity == Activity::Drink && self.drink_pending.is_none() {
            self.drink_pending = Some(DRINK_TOTAL_SECS);
        }
        if activity == Activity::Roll
            && self.current != Activity::Roll
            && self.desired != Activity::Roll
            && !(self.phase == Phase::Settling && self.landing == Activity::Roll)
            && !self.floor_transition.is_some_and(|link| link.ends.contains(&Activity::Roll))
        {
            self.roll_right = match self.phase {
                Phase::Rising | Phase::Standing | Phase::Walking | Phase::Arriving
                | Phase::Lowering | Phase::Observing => !self.facing_left,
                _ => matches!(self.current, Activity::Crouch | Activity::GroundSleep
                    | Activity::BedSleep | Activity::Play | Activity::Eat)
                    || (self.phase == Phase::Settling && self.landing == Activity::Play)
                    || self.floor_transition.is_some_and(|link| link.ends.contains(&Activity::Crouch)),
            };
        }
        let floor_switch = matches!(activity, Activity::Crouch | Activity::Roll)
            || (activity == Activity::FrontSit && self.groom_pending);
        let destination = if floor_switch && self.is_at_floor_activity() {
            self.x
        } else if activity == Activity::GroundSleep
            && (self.is_strolling() || self.current == Activity::Stroll)
        {
            match self.phase {
                Phase::Preparing | Phase::Rising | Phase::Standing | Phase::Walking | Phase::Arriving
                    if self.is_strolling() => self.target_x,
                _ => self.x,
            }
        } else {
            self.destination(activity)
        };
        if activity == Activity::Stroll && (destination - self.x).abs() <= 0.5 {
            activity = Activity::FrontSit;
        }
        self.desired = activity;
        self.stroll_remaining = i32::from(activity == Activity::Stroll);

        if self.phase == Phase::Walking {
            let dir = if self.facing_left { -1.0 } else { 1.0 };
            let ahead = (destination - self.x) * dir;
            if self.walk_stage != WalkStage::Stopping
                && ahead >= 0.5 * self.speed.max(20.0) * WALK_STOP_SECS
            {
                // The new station is on the same path. Keep the active gait and stride.
                self.target_x = destination;
                let destination_y = self.rest_y_for(activity);
                if self.target_y != destination_y {
                    self.from_x = self.x;
                    self.from_y = self.y;
                    self.target_y = destination_y;
                }
                self.redirect_pending = false;
            } else {
                if self.walk_stage == WalkStage::Cruising {
                    self.enter_walk_stopping(0.5 * self.speed * WALK_STOP_SECS);
                }
                self.pending_x = destination;
                self.redirect_pending = (destination - self.target_x).abs() > 0.5;
            }
            return;
        }
        if self.phase == Phase::Arriving {
            self.pending_x = destination;
            self.redirect_pending = (destination - self.target_x).abs() > 0.5;
            return;
        }

        self.target_x = destination;
        if let Some(link) = self.floor_transition {
            if floor_switch && !self.will_travel() && activity != self.landing {
                self.start_floor_transition(link.retarget(self.progress(), activity));
                return;
            }
        }
        if self.phase == Phase::Settling
            && self.landing == Activity::Play
            && activity != Activity::Play
        {
            // 播到哪一格就从哪一格收回，避免先完整趴到球旁再掉头。
            let progress = eased_transition_progress(self.progress());
            let departure = self.departure_clip();
            let play_progress = if departure == "frontsit" { progress } else { 2.0 * progress - 1.0 };
            if activity == Activity::Roll && self.right_roll_bridge_available
                && !self.will_travel() && play_progress >= 0.45
            {
                self.roll_right = true;
                self.landing = Activity::Roll;
                self.begin(Phase::Settling, 0.76);
                self.play_exit = Some(PlayExit::RollRight);
                return;
            }
            let (clip, from) = if departure == "frontsit" {
                ("play", 1.0 - progress)
            } else if progress < 0.5 {
                (departure, progress * 2.0)
            } else {
                ("play", (1.0 - progress) * 2.0)
            };
            self.landing = Activity::FrontSit;
            self.begin(Phase::Settling, ((1.0 - from) * hub_bridge_secs(clip)).max(0.06));
            self.play_exit = Some(PlayExit::Sit { clip, from });
            return;
        }
        if self.phase == Phase::Performing {
            if activity == Activity::Drink && self.drinking_active && !self.will_travel() {
                self.drink_pending = None;
                return;
            }
            let wd_secs = self.capture_performing_wind_down();
            self.active_sitting_action = None;
            self.drinking_active = false;
            self.performing_interrupt = false;
            if activity == Activity::Drink && !self.will_travel() && !self.stretch_pending {
                let secs = self.drink_pending.take().unwrap_or(DRINK_TOTAL_SECS);
                self.start_drinking(secs, Activity::Drink, false);
                return;
            }
            if activity == Activity::FrontSit && !self.will_travel() && !self.stretch_pending {
                self.landing = Activity::FrontSit;
                self.begin(Phase::Settling, SETTLE_POISE_SECS.max(wd_secs));
            } else {
                self.departure_clip = Some("frontsit");
                self.begin(Phase::Preparing, self.prepare_duration(wd_secs));
            }
            return;
        }
        if self.phase == Phase::Observing {
            if self.will_travel() {
                self.begin_standing_for_target();
            } else {
                self.begin_lowering();
            }
            return;
        }
        if matches!(self.phase, Phase::Grooming | Phase::Stretching) {
            let wd_secs = self.capture_performing_wind_down();
            self.departure_clip = Some("frontsit");
            self.begin(Phase::Preparing, self.prepare_duration(wd_secs));
            return;
        }
        if self.phase == Phase::Rest {
            self.performing_wind_down = None;
            if self.current == activity && activity != Activity::Stroll && !self.will_travel() {
                if activity == Activity::Eat && self.elapsed >= EAT_HEAD_LIFT_SECS {
                    self.elapsed = 0.0;
                } else if activity == Activity::Play
                    && self.elapsed.rem_euclid(PLAY_CYCLE_SECS)
                        >= PLAY_CONTACT_SECS + PLAY_BALL_SETTLE_SECS
                {
                    self.elapsed = 0.0;
                } else if activity == Activity::Roll
                    && self.elapsed.rem_euclid(ROLL_CYCLE_SECS) >= ROLL_END_SECS
                {
                    self.elapsed = 0.0;
                }
                if activity.rest_clip() == "frontsit" {
                    if let Some(sa) = self.sitting_action_pending.take() {
                        self.start_performing(sa, false);
                        return;
                    }
                    if let Some(secs) = self.drink_pending.take() {
                        self.start_drinking(secs, activity, false);
                        return;
                    }
                }
                self.auto_rest_remaining = self.random_rest_duration(activity);
                return;
            }
            self.prepare_from_rest();
        }
    }

    fn is_at_floor_activity(&self) -> bool {
        self.phase == Phase::Grooming
            || self.floor_transition.is_some()
            || (matches!(self.phase, Phase::Rest | Phase::Preparing | Phase::Settling)
                && (matches!(self.current, Activity::Crouch | Activity::Roll)
                    || self.performing_wind_down.as_ref().is_some_and(|(clip, _, _)| clip == "groom")))
    }

    fn start_floor_transition(&mut self, link: FloorTransition) {
        self.landing = link.landing();
        let steps = link.from.abs_diff(link.to);
        self.begin(Phase::Settling, (steps as f64 * BODY_WIND_DOWN_STEP_SECS).max(0.10));
        self.floor_transition = Some(link);
    }

    fn begin_settling_from(&mut self, from: &'static str, seconds: f64) {
        let source = match from {
            "crouch" => Activity::Crouch,
            "roll" => Activity::Roll,
            "frontsit" => Activity::FrontSit,
            _ => {
                self.begin(Phase::Settling, seconds);
                return;
            }
        };
        if self.floor_links_available && !self.will_travel() {
            if let Some(link) = FloorTransition::between(source, self.landing, self.roll_right) {
                self.start_floor_transition(link);
                return;
            }
        }
        self.begin(Phase::Settling, seconds);
    }

    pub fn set_stroll_limits(&mut self, limits: Option<(f64, f64)>) {
        let limits = limits.filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi);
        if self.stroll_limits == limits {
            return;
        }
        self.stroll_limits = limits;
        let Some((lo, hi)) = limits.filter(|_| self.is_strolling()) else { return };
        if self.redirect_pending {
            self.pending_x = self.pending_x.clamp(lo, hi);
        }
        if (lo..=hi).contains(&self.target_x) {
            return;
        }

        let target = self.target_x.clamp(lo, hi);
        match self.phase {
            Phase::Preparing | Phase::Rising | Phase::Standing | Phase::Stretching => {
                self.target_x = self.stroll_destination(lo, hi);
            }
            Phase::Walking => {
                let dir = if self.facing_left { -1.0 } else { 1.0 };
                let remaining = (target - self.x) * dir;
                self.target_x = target;
                if remaining <= 0.5 {
                    let destination = self.stroll_destination(lo, hi);
                    self.enter_walk_stopping(0.0);
                    self.pending_x = destination;
                    self.redirect_pending = (destination - self.x).abs() > 0.5;
                } else if self.walk_stage == WalkStage::Stopping {
                    self.enter_walk_stopping(remaining);
                }
            }
            _ => {}
        }
    }

    fn stroll_destination(&mut self, lo: f64, hi: f64) -> f64 {
        // A very narrow working area can have room to stand but not enough for a stride.
        if hi - lo < STROLL_MIN_DISTANCE {
            return self.x;
        }
        let left = (self.x - lo).max(0.0);
        let right = (hi - self.x).max(0.0);
        let walk_left = match (left >= STROLL_MIN_DISTANCE, right >= STROLL_MIN_DISTANCE) {
            (false, false) => return self.x,
            (true, false) => true,
            (false, true) => false,
            (true, true) => self.rng.next_f64() < left / (left + right),
        };
        let (dir, room, to_inner_edge) = if walk_left {
            (-1.0, left, (self.x - hi).max(0.0))
        } else {
            (1.0, right, (lo - self.x).max(0.0))
        };
        let minimum = (to_inner_edge + STROLL_MIN_DISTANCE).min(room);
        let fraction = self.rng.next_f64();
        // Occasionally use the whole available route, while most walks finish sooner.
        let distance = if fraction >= 0.88 {
            room
        } else {
            minimum + (room - minimum) * fraction
        };
        (self.x + dir * distance).clamp(lo, hi)
    }

    fn prop_station_index(activity: Activity) -> Option<usize> {
        match activity {
            Activity::Eat => Some(0),
            Activity::Drink => Some(1),
            Activity::Play => Some(2),
            _ => None,
        }
    }

    pub fn set_prop_limits(&mut self, limits: Option<(f64, f64)>, visible: [bool; 3]) {
        self.prop_limits = limits;
        self.visible_props = visible;
    }

    pub fn prop_station_x(&self, activity: Activity) -> f64 {
        if self.compact_mode {
            140.0
        } else if activity == Activity::BedSleep {
            self.bed_station
        } else {
            Self::prop_station_index(activity).map_or_else(|| Self::initial_x(activity), |i| {
                self.prop_stations[i]
            })
        }
    }

    fn prop_station_for_request(&self, slot: usize) -> Option<f64> {
        let old = self.prop_stations[slot];
        if self.compact_mode {
            return Some(old);
        }
        let Some((lo, hi)) = self.prop_limits else { return Some(old) };
        if lo > hi {
            return None;
        }
        let lane = lo..=hi;
        if lane.contains(&old) {
            return Some(old);
        }
        if self.visible_props[slot] {
            // A previous drink/snack/rolling ball may still be visible.
            // Never rehome it while its old placement is on screen.
            return None;
        }

        let near_end = old.clamp(lo, hi);
        if (near_end - self.x).abs() >= STROLL_MIN_DISTANCE {
            return Some(near_end);
        }
        let left_room = self.x - lo;
        let right_room = hi - self.x;
        if left_room.max(right_room) >= STROLL_MIN_DISTANCE {
            // If the nearest end would give us just a fraction of a step, take
            // an inward step instead of shuffling toward the old offscreen spot.
            let toward_room = if right_room >= left_room { 1.0 } else { -1.0 };
            return Some((self.x + toward_room * STROLL_MIN_DISTANCE).clamp(lo, hi));
        }
        lane.contains(&self.x).then_some(self.x)
    }

    pub fn can_request_prop(&self, activity: Activity) -> bool {
        Self::prop_station_index(activity).is_none_or(|i| self.prop_station_for_request(i).is_some())
    }

    fn lock_prop_station(&mut self, activity: Activity) -> bool {
        if activity == Activity::BedSleep && !self.compact_mode {
            if let Some((lo, hi)) = self.prop_limits {
                self.bed_station = if lo <= hi {
                    self.bed_station.clamp(lo, hi)
                } else {
                    self.x
                };
            }
        }
        let Some(index) = Self::prop_station_index(activity) else { return true };
        let Some(x) = self.prop_station_for_request(index) else { return false };
        self.prop_stations[index] = x;
        true
    }

    fn destination(&mut self, activity: Activity) -> f64 {
        if self.compact_mode {
            return 140.0;
        }
        match activity {
            Activity::BedSleep | Activity::Drink | Activity::Eat | Activity::Play => self.prop_station_x(activity),
            Activity::Stroll => {
                if let Some((lo, hi)) = self.stroll_limits {
                    self.stroll_destination(lo, hi)
                } else if self.x < 430.0 {
                    self.rng.range_i32(520, 656) as f64
                } else {
                    self.rng.range_i32(315, 406) as f64
                }
            }
            Activity::FrontSit | Activity::GroundSleep | Activity::Crouch | Activity::Roll
                if !(130.0..=670.0).contains(&self.x) => self.x,
            Activity::FrontSit => {
                if self.x >= 320.0 && (self.x - self.prop_station_x(Activity::Drink)).abs() > 28.0 {
                    self.x
                } else {
                    500.0
                }
            }
            Activity::GroundSleep if self.current == Activity::Crouch => self.x,
            Activity::Crouch if self.current == Activity::GroundSleep => self.x,
            Activity::Roll | Activity::GroundSleep => {
                if self.x >= 440.0
                    && !matches!(self.current, Activity::Eat | Activity::Drink)
                {
                    self.x
                } else {
                    610.0
                }
            }
            Activity::Crouch => {
                if self.rng.range_i32(0, 2) == 0 {
                    445.0
                } else {
                    590.0
                }
            }
        }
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

    fn begin_standing_turn(&mut self, face_left: bool) {
        self.standing_turning = true;
        self.standing_turn_from_left = self.facing_left;
        self.walk_from_turn = self.turn_walk_handoff && self.will_travel();
        self.facing_left = face_left;
        self.begin(Phase::Standing, STAND_TURN_SECS);
    }

    pub fn bowl_landing_at(&self, activity: Activity) -> Option<&'static [TimedPose]> {
        if !self.bowl_landing_available || (self.x - self.prop_station_x(activity)).abs() > 0.5 {
            return None;
        }
        match activity {
            Activity::Drink if self.facing_left => Some(LEFT_SEATED_RECENTER),
            Activity::Drink => Some(WATER_LANDING_END),
            Activity::Eat => Some(FOOD_LANDING_END),
            _ => None,
        }
    }

    fn begin_lowering(&mut self) {
        self.landing = if self.stretch_pending { Activity::FrontSit } else { self.desired };
        if self.landing == Activity::Roll {
            self.roll_right = !self.facing_left;
        }
        let duration = self.bowl_landing_at(self.landing).map_or(LOWER_BRIDGE_SECS, |tail| {
            let seated = if self.facing_left { SEATED_LANDING_END } else { &[] };
            let ms: u32 = STAND_TO_SIT_START.iter().chain(seated).chain(tail).map(|pose| pose.2).sum();
            f64::from(ms) / 1_000.0
        });
        self.begin(Phase::Lowering, duration);
    }

    fn begin_standing_for_target(&mut self) {
        if !self.will_travel() {
            self.standing_turning = false;
            self.begin(Phase::Standing, STAND_POISE_SECS);
            return;
        }
        let want_left = self.target_x < self.x;
        if want_left != self.facing_left {
            self.begin_standing_turn(want_left);
        } else {
            self.standing_turning = false;
            self.begin(Phase::Standing, STAND_POISE_SECS);
        }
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

    fn start_pending_stretch(&mut self) {
        self.stretch_pending = false;
        self.stretch_count += 1;
        self.facing_left = false;
        self.departure_clip = Some("frontsit");
        self.begin(Phase::Stretching, STRETCH_SECS);
    }

    fn update_walk_height(&mut self) {
        let t = if self.target_y < self.from_y {
            let run = (self.from_x - self.target_x).abs().clamp(1.0, BED_STEP_SPAN);
            1.0 - (self.x - self.target_x).abs() / run
        } else if self.target_y > self.from_y {
            let run = (self.target_x - self.from_x).abs().clamp(1.0, BED_STEP_SPAN);
            (self.x - self.from_x).abs() / run
        } else {
            self.y = self.target_y;
            return;
        };
        self.y = self.from_y + (self.target_y - self.from_y) * Self::smoothstep(t);
    }

    fn begin_walk(&mut self) {
        self.from_x = self.x;
        self.from_y = self.y;
        self.target_y = self.rest_y_for(self.desired);
        self.speed = 0.0;
        self.walk_from_turn &= self.standing_turning;
        self.standing_turning = false;

        let dist = (self.target_x - self.x).abs().max(1.0);
        let base_cruise = if self.is_strolling() {
            STROLL_CRUISE_SPEED
        } else {
            WALK_CRUISE_SPEED
        };
        let start_secs = if self.walk_from_turn { TURN_WALK_START_SECS } else { WALK_START_SECS };
        let min_full_ramp_dist = 0.5 * base_cruise * (start_secs + WALK_STOP_SECS);
        self.walk_peak_speed = if dist < min_full_ramp_dist {
            (base_cruise * (dist / min_full_ramp_dist).sqrt()).max(22.0)
        } else {
            base_cruise
        };
        self.walk_stage = WalkStage::Starting;
        self.walk_stage_elapsed = 0.0;
        self.walk_stage_dur = if dist < min_full_ramp_dist {
            (dist / self.walk_peak_speed).clamp(0.32, start_secs)
        } else {
            start_secs
        };
        self.travel_duration = dist / self.walk_peak_speed + 0.65;

        if self.is_strolling() {
            self.stroll_legs += 1;
            self.stroll_remaining = (self.stroll_remaining - 1).max(0);
        }
        self.gait_time = 0.0;
        self.begin(Phase::Walking, 0.0);
    }

    pub fn enter_rest(&mut self, activity: Activity) {
        self.current = activity;
        self.active_sitting_action = None;
        self.drinking_active = false;
        self.performing_interrupt = false;
        self.performing_wind_down = None;
        self.standing_turning = false;
        self.facing_left = false;
        self.y = self.rest_y_for(activity);
        self.target_y = self.y;
        self.begin(Phase::Rest, 0.0);
        self.departure_clip = None;
        self.speed = 0.0;
        self.completed_activities += 1;
        if activity == Activity::Eat {
            self.record_meal_completed();
        } else if activity == Activity::Drink {
            self.record_drink_completed();
        }
        if self.chain_queue.is_empty() {
            self.auto_rest_remaining = self.random_rest_duration(activity);
        } else {
            // 仅在显式展示样板预睡眠时允许极短停顿；自主模式下全部通过连续阶段完成无短暂停顿跳跃
            self.auto_rest_remaining = self.auto_rest_remaining.max(2.2);
        }
    }

    /// 执行连贯行为链中的下一个步骤，返回 `true` 表示已成功接续下一环节（不落地 `Rest`）。
    pub fn dispatch_next_chain_step(&mut self) -> bool {
        let Some(step) = self.chain_queue.pop_front() else {
            return false;
        };
        match step {
            ChainStep::Activity(act) => {
                if !self.can_request_prop(act) {
                    self.auto_rest_remaining = self.random_rest_duration(self.current);
                    return false;
                }
                self.route_to_activity(act);
                true
            }
            ChainStep::WakeStroll => {
                self.manual_hold_remaining = 180.0;
                self.stretch_pending = true;
                self.request_core(Activity::Stroll);
                true
            }
            ChainStep::Sitting(sa) => {
                if self.current.rest_clip() == "frontsit" && !self.will_travel() {
                    self.start_performing(sa, false);
                } else {
                    self.sitting_action_pending = Some(sa);
                    self.desired = Activity::FrontSit;
                    self.target_x = self.x;
                    self.departure_clip = Some(self.current.rest_clip());
                    self.begin(Phase::Preparing, self.prepare_duration(0.0));
                }
                true
            }
            ChainStep::Stretch => {
                self.stretch_pending = true;
                self.departure_clip = Some(self.current.rest_clip());
                self.desired = Activity::FrontSit;
                self.target_x = self.x;
                self.begin(Phase::Preparing, self.prepare_duration(0.0));
                true
            }
            ChainStep::Groom => {
                self.groom_pending = true;
                self.departure_clip = Some(self.current.rest_clip());
                self.desired = Activity::FrontSit;
                self.target_x = self.x;
                self.begin(Phase::Preparing, self.prepare_duration(0.0));
                true
            }
        }
    }

    /// 自主陪伴触发器：将单动作组合为自然的小故事（如“睡醒→坐起→打哈欠/伸懒腰→散步→坐稳”、“喝水→离开”、“饭后舔爪洗脸”）。
    fn trigger_autonomous_episode(&mut self) {
        self.auto_transitions += 1;
        if self.dispatch_next_chain_step() {
            return;
        }

        let prev_act = self.current;
        let was_sleeping = matches!(prev_act, Activity::BedSleep | Activity::GroundSleep);

        // 故事 1：睡醒连贯链 —— 睡觉 → 醒来坐起 → (打哈欠 / 伸懒腰) → 站起来 → 散步 → 停下坐稳
        if was_sleeping && !self.compact_mode && self.rng.next_f64() < 0.58 {
            self.chained_episodes += 1;
            if self.rng.next_f64() < 0.45 {
                self.stretch_pending = true;
                self.departure_clip = Some("sleep");
                self.route_to_activity(Activity::Stroll);
            } else {
                self.chain_queue.push_back(ChainStep::Activity(Activity::Stroll));
                self.sitting_action_pending = Some(SittingAction::Blink);
                self.desired = Activity::FrontSit;
                self.target_x = self.x;
                self.departure_clip = Some("sleep");
                self.begin(Phase::Preparing, INPLACE_POISE_SECS);
            }
            return;
        }

        // 故事 2：饭后满足舔爪洗脸 —— 吃粮 → 收回端坐 → 舔爪洗脸 → 端坐/溜达休息
        if prev_act == Activity::Eat && self.rng.next_f64() < 0.52 {
            self.chained_episodes += 1;
            self.groom_pending = true;
            self.departure_clip = Some("eat");
            self.desired = Activity::FrontSit;
            self.target_x = if self.compact_mode { 140.0 } else { self.x };
            if !self.compact_mode && self.rng.next_f64() < 0.45 {
                self.chain_queue.push_back(ChainStep::Activity(Activity::FrontSit));
            }
            self.prepare_from_rest();
            return;
        }

        let next = self.pick_next_activity();

        // 故事 3：水碗饮水完整链 —— 走到水碗前 → 低头喝水 → 抬头 → 离开回到工位端坐
        if next == Activity::Drink
            && !self.compact_mode
            && prev_act != Activity::FrontSit
            && self.rng.next_f64() < 0.65
        {
            self.chained_episodes += 1;
            self.chain_queue.push_back(ChainStep::Activity(Activity::FrontSit));
            self.route_to_activity(Activity::Drink);
            return;
        }

        // 故事 4：困倦入睡前奏 —— 正面端坐先慢眨眼 → 再走去/伏低蜷缩睡觉
        if prev_act == Activity::FrontSit
            && matches!(next, Activity::BedSleep | Activity::GroundSleep)
            && self.rng.next_f64() < 0.55
        {
            self.chained_episodes += 1;
            self.chain_queue.push_back(ChainStep::Activity(next));
            self.start_performing(SittingAction::Blink, false);
            return;
        }

        if next == Activity::FrontSit
            && (self.compact_mode || self.x >= 320.0)
            && self.rng.next_f64() < 0.72
        {
            self.sitting_action_pending = Some(self.pick_sitting_action(prev_act));
            self.route_to_activity(next);
        } else {
            self.request_core(next);
        }
    }

    pub fn advance(&mut self, mut seconds: f64) {
        if seconds <= 0.0 || !seconds.is_finite() {
            return;
        }
        while seconds > 0.0 {
            let dt = seconds.min(1.0 / 60.0);
            seconds -= dt;
            self.elapsed += dt;
            let prev_sim_day = (self.sim_clock_secs / 86_400.0).floor() as u64;
            self.sim_clock_secs += dt;
            let cur_sim_day = (self.sim_clock_secs / 86_400.0).floor() as u64;
            if cur_sim_day > prev_sim_day && self.wall_minute_of_day.is_none() {
                self.auto_meals_today = 0;
                self.auto_drinks_today = 0;
            }
            // 生理驱力慢速自然演化（约 3.5 小时积满饥饿、约 1.8 小时积满口渴）
            self.hunger = (self.hunger + (dt / 12_600.0) as f32).clamp(0.0, 1.0);
            self.thirst = (self.thirst + (dt / 6_400.0) as f32).clamp(0.0, 1.0);
            let e_delta = match self.current {
                Activity::BedSleep | Activity::GroundSleep => dt / 4_200.0,
                Activity::Crouch | Activity::Eat => dt / 8_000.0,
                Activity::Play | Activity::Stroll => -(dt / 2_800.0),
                _ => -(dt / 18_000.0),
            };
            self.energy = (self.energy + e_delta as f32).clamp(0.10, 1.0);

            if self.phase == Phase::Rest {
                if self.manual_hold_remaining > 0.0 {
                    self.manual_hold_remaining = (self.manual_hold_remaining - dt).max(0.0);
                } else if !self.chain_queue.is_empty() && !self.focus_locked && !self.edge_peek {
                    self.auto_rest_remaining -= dt;
                    if self.auto_rest_remaining <= 0.0 {
                        let _ = self.dispatch_next_chain_step();
                    }
                } else if self.automatic && !self.focus_locked && !self.edge_peek {
                    self.auto_rest_remaining -= dt;
                    if self.auto_rest_remaining <= 0.0 {
                        self.trigger_autonomous_episode();
                    }
                }
            } else if self.phase == Phase::Walking {
                let dir = if self.facing_left { -1.0 } else { 1.0 };
                let old_x = self.x;
                self.walk_stage_elapsed += dt;

                match self.walk_stage {
                    WalkStage::Starting => {
                        let u = self.walk_stage_progress();
                        self.speed = self.walk_peak_speed * Self::smoothstep(u);
                        let target_in_direction = (self.target_x - self.x) * dir;
                        self.x += dir * (self.speed * dt).min(target_in_direction.max(0.0));
                        if self.walk_from_turn {
                            let dx = (self.x - old_x).abs();
                            self.gait_time += dx / self.walk_stride_stage_px * self.walk_cycle_secs;
                        } else {
                            self.gait_time = if u < 0.18 {
                                0.0
                            } else {
                                self.walk_handoff_gait_time * ((u - 0.18) / 0.82)
                            };
                        }
                        let rem = (self.target_x - self.x) * dir;
                        let stop_thresh = 0.5 * self.speed.max(20.0) * WALK_STOP_SECS;
                        if rem <= stop_thresh {
                            self.enter_walk_stopping(rem.max(0.0));
                        } else if u >= 1.0 {
                            self.walk_stage = WalkStage::Cruising;
                            self.walk_stage_elapsed = 0.0;
                            self.speed = self.walk_peak_speed;
                            if !self.walk_from_turn {
                                self.gait_time = self.walk_handoff_gait_time;
                            }
                        }
                    }
                    WalkStage::Cruising => {
                        self.speed = self.walk_peak_speed;
                        let target_in_direction = (self.target_x - self.x) * dir;
                        self.x += dir * (self.speed * dt).min(target_in_direction.max(0.0));
                        let dx = (self.x - old_x).abs();
                        self.gait_time += (dx / self.walk_stride_stage_px) * self.walk_cycle_secs;
                        let rem = (self.target_x - self.x) * dir;
                        let stop_thresh = 0.5 * self.speed * WALK_STOP_SECS;
                        if self.redirect_pending {
                            self.enter_walk_stopping(stop_thresh.min(rem.max(0.0)));
                        } else if rem <= stop_thresh {
                            self.enter_walk_stopping(rem.max(0.0));
                        }
                    }
                    WalkStage::Stopping => {
                        let u = self.walk_stage_progress();
                        let progress_pos = 1.0 - (1.0 - u) * (1.0 - u);
                        self.x = self.walk_stop_from_x + dir * self.walk_stop_dist * progress_pos;
                        let dx = (self.x - old_x).abs();
                        self.gait_time += (dx / self.walk_stride_stage_px) * self.walk_cycle_secs;
                        self.speed = if self.walk_stop_dist > 0.8 && self.walk_stage_dur > 0.05 {
                            (2.0 * self.walk_stop_dist / self.walk_stage_dur) * (1.0 - u)
                        } else {
                            0.0
                        };
                        if u >= 1.0 {
                            self.x = self.target_x;
                            self.speed = 0.0;
                            self.begin(Phase::Arriving, ARRIVE_POISE_SECS);
                        }
                    }
                }

                self.update_walk_height();
            } else if self.elapsed >= self.phase_duration {
                match self.phase {
                    Phase::Performing => {
                        let ret_act = if self.drinking_active {
                            self.drink_return_activity
                        } else {
                            Activity::FrontSit
                        };
                        self.active_sitting_action = None;
                        self.drinking_active = false;
                        self.performing_interrupt = false;
                        self.performing_wind_down = None;
                        self.current = ret_act;
                        if !self.dispatch_next_chain_step() {
                            self.enter_rest(ret_act);
                        }
                    }
                    Phase::Grooming => {
                        self.performing_wind_down = None;
                        self.departure_clip = Some("frontsit");
                        if !self.will_travel() && !self.stretch_pending {
                            self.landing = self.desired;
                            let dst = self.desired.rest_clip();
                            let dur = if dst == "frontsit" { SETTLE_POISE_SECS } else { hub_bridge_secs(dst) };
                            self.begin_settling_from("frontsit", dur);
                        } else {
                            self.begin(Phase::Preparing, INPLACE_POISE_SECS);
                        }
                    }
                    Phase::Preparing => {
                        self.performing_wind_down = None;
                        if self.stretch_pending {
                            self.start_pending_stretch();
                        } else if !self.will_travel() {
                            self.landing = self.desired;
                            let dep = self.departure_clip();
                            let dst = self.desired.rest_clip();
                            let dur = if self.is_floor_nap_transition() {
                                FLOOR_NAP_BRIDGE_SECS
                            } else if dep == dst {
                                SETTLE_POISE_SECS
                            } else if dep != "frontsit" && dst != "frontsit" {
                                if matches!(dep, "play" | "roll" | "eat" | "crouch")
                                    || matches!(dst, "play" | "roll" | "eat" | "crouch")
                                {
                                    hub_bridge_secs(dep) + hub_bridge_secs(dst)
                                } else if dep == "sleep" || dst == "sleep" {
                                    SLEEP_BRIDGE_SECS + HUB_BRIDGE_SECS * 0.75
                                } else {
                                    HUB_BRIDGE_SECS * 1.75
                                }
                            } else {
                                hub_bridge_secs(if dep == "frontsit" { dst } else { dep })
                            };
                            self.begin_settling_from(dep, dur);
                        } else {
                            if self.departure_clip() != "eat"
                                || !self.meal_bridge_available
                                || !self.seated_handoffs_available
                            {
                                self.departure_clip = Some("frontsit");
                            }
                            self.begin(Phase::Rising, RISE_BRIDGE_SECS);
                        }
                    }
                    Phase::Rising => {
                        if self.stretch_pending {
                            self.standing_turning = false;
                            self.begin(Phase::Standing, STAND_POISE_SECS);
                        } else {
                            self.begin_standing_for_target();
                        }
                    }
                    Phase::Stretching => {
                        if self.will_travel() {
                            self.departure_clip = Some("frontsit");
                            self.begin(Phase::Rising, RISE_BRIDGE_SECS);
                        } else {
                            self.landing = self.desired;
                            self.departure_clip = Some("frontsit");
                            let dst = self.desired.rest_clip();
                            let dur = if dst == "frontsit" {
                                SETTLE_POISE_SECS
                            } else {
                                hub_bridge_secs(dst)
                            };
                            self.begin_settling_from("frontsit", dur);
                        }
                    }
                    Phase::Standing => {
                        if self.stretch_pending || !self.will_travel() {
                            self.standing_turning = false;
                            self.begin_lowering();
                        } else if (self.target_x < self.x) != self.facing_left
                            && (self.target_x - self.x).abs() > 1.0
                        {
                            self.begin_standing_for_target();
                        } else {
                            self.begin_walk();
                        }
                    }
                    Phase::Arriving => {
                        if self.redirect_pending {
                            self.target_x = self.pending_x;
                            self.redirect_pending = false;
                            self.begin_standing_for_target();
                        } else if self.is_strolling() {
                            self.stroll_stops += 1;
                            self.begin(Phase::Observing, OBSERVE_POISE_SECS);
                        } else {
                            self.begin_lowering();
                        }
                    }
                    Phase::Observing => {
                        if self.stroll_remaining > 0 {
                            self.target_x = self.destination(Activity::Stroll);
                            self.begin_standing_for_target();
                        } else {
                            self.begin_lowering();
                        }
                    }
                    Phase::Lowering => {
                        self.facing_left = false;
                        if self.stretch_pending && self.landing == Activity::FrontSit {
                            self.start_pending_stretch();
                            continue;
                        }
                        if self.bowl_landing_at(self.landing).is_some() {
                            if self.desired != self.landing {
                                // Continue from the actual landed pose without starting the superseded action.
                                self.current = self.landing;
                                self.prepare_from_rest();
                            } else if self.landing == Activity::Drink {
                                let secs = self.drink_pending.take().unwrap_or(DRINK_TOTAL_SECS);
                                self.start_drinking(secs, Activity::Drink, false);
                            } else {
                                self.enter_rest(Activity::Eat);
                            }
                            continue;
                        }
                        self.departure_clip = Some("frontsit");
                        let dst = self.landing.rest_clip();
                        let settle_dur = if dst == "frontsit" {
                            SETTLE_POISE_SECS
                        } else {
                            hub_bridge_secs(dst)
                        };
                        self.begin_settling_from("frontsit", settle_dur);
                    }
                    Phase::Settling | Phase::Rest | Phase::Walking => {
                        self.performing_wind_down = None;
                        let land = self.landing;
                        if self.stretch_pending && land.rest_clip() == "frontsit" {
                            self.start_pending_stretch();
                            continue;
                        }
                        if self.groom_pending && land.rest_clip() == "frontsit" {
                            self.groom_pending = false;
                            self.departure_clip = Some("groom");
                            self.groom_count += 1;
                            self.current = Activity::FrontSit;
                            self.desired = Activity::FrontSit;
                            self.target_x = self.x;
                            self.begin(Phase::Grooming, GROOM_SECS);
                            continue;
                        }
                        if land.rest_clip() == "frontsit"
                            && self.desired.rest_clip() == "frontsit"
                            && !self.stretch_pending
                        {
                            if let Some(sa) = self.sitting_action_pending.take() {
                                self.start_performing(sa, false);
                                continue;
                            }
                            if let Some(secs) = self.drink_pending.take() {
                                let ret = if self.desired == Activity::Drink {
                                    Activity::Drink
                                } else {
                                    Activity::FrontSit
                                };
                                self.start_drinking(secs, ret, false);
                                continue;
                            }
                        }
                        self.enter_rest(land);
                        if self.current != self.desired && self.chain_queue.is_empty() {
                            self.departure_clip = Some(self.current.rest_clip());
                            self.begin(Phase::Preparing, self.prepare_duration(0.0));
                        } else if !self.chain_queue.is_empty() && land == Activity::FrontSit {
                            let _ = self.dispatch_next_chain_step();
                        }
                    }
                }
            }
        }
    }
}
