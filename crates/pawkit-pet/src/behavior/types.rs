//! 行为状态机共用姿态枚举、站位/时序常量、地面衔接表、生物钟时段与轻量随机源。

use super::Behavior;
use crate::jb6_book::{
    PLAY_ACTION_START_SECS, PLAY_CONTACT_FRAME, PLAY_CYCLE_SECS, PLAY_FRAME_SECS,
};
use pawkit_core::{Activity, SittingAction};

#[inline]
pub(super) fn eased_transition_progress(progress: f64) -> f64 {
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
pub(super) enum PlayExit {
    Sit { clip: &'static str, from: f64 },
    RollRight,
}

/// 完整舞台下的固定物件工位横坐标（物件与猫咪完全解耦，猫动碗不动）。
pub const BED_STATION_X: f64 = 140.0;
pub(super) const BED_REST_Y: f64 = 267.0;
pub(super) const FLOOR_REST_Y: f64 = 286.0;
pub(super) const BED_STEP_SPAN: f64 = 42.0;
pub(super) const WALK_PLANT_REMAINING_PX: f64 = 0.35;
pub const WATER_STATION_X: f64 = 258.0;
pub const EAT_STATION_X: f64 = 360.0;
pub const PLAY_STATION_X: f64 = 660.0;
pub const PLAY_BALL_REST_OFFSET_X: f64 = 110.0;
pub const PLAY_BALL_MAX_OFFSET_X: f64 = 14.0;
pub const PLAY_BALL_DIAMETER: f32 = 46.25;

pub(super) const PLAY_CONTACT_SECS: f64 = PLAY_ACTION_START_SECS + PLAY_CONTACT_FRAME as f64 * PLAY_FRAME_SECS;
pub(super) const PLAY_BALL_SETTLE_SECS: f64 = 2.8;

pub fn play_ball_home_x(compact: bool) -> f64 {
    let station = if compact { 140.0 } else { PLAY_STATION_X };
    station + PLAY_BALL_REST_OFFSET_X
}

/// 画格 4 的爪尖落在球边，球随后减速滚出。其他帧数的素材沿用静止道具。
pub(super) fn play_ball_offset(time: f64, frame_count: usize) -> f64 {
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

pub(super) const INPLACE_POISE_SECS: f64 = 0.14;
pub(super) const HUB_BRIDGE_SECS: f64 = 0.88;
pub(super) const CROUCH_BRIDGE_SECS: f64 = 1.10;
pub(super) const FLOOR_NAP_BRIDGE_SECS: f64 = 0.90;
pub(super) const EAT_BRIDGE_SECS: f64 = 0.98;
pub(super) const EAT_BEFORE_FIRST_BITE_SECS: f64 = 0.36;
pub(super) const EAT_HEAD_LIFT_FRAME: usize = 7;
pub(super) const EAT_HEAD_LIFT_SECS: f64 =
    EAT_BEFORE_FIRST_BITE_SECS + EAT_HEAD_LIFT_FRAME as f64 * PLAY_FRAME_SECS;

pub(super) fn meal_frame(time: f64) -> usize {
    let time = (time - EAT_BEFORE_FIRST_BITE_SECS).max(0.0);
    ((time / PLAY_FRAME_SECS) as usize).min(EAT_HEAD_LIFT_FRAME)
}
/// 玩球与打滚的专用姿势衔接按完整离散画格播放。
pub(super) const PLAY_ROLL_BRIDGE_SECS: f64 = 1.26;

pub(super) fn hub_bridge_secs(clip: &str) -> f64 {
    match clip {
        "sleep" => SLEEP_BRIDGE_SECS,
        "crouch" => CROUCH_BRIDGE_SECS,
        "eat" => EAT_BRIDGE_SECS,
        "play" | "roll" => PLAY_ROLL_BRIDGE_SECS,
        _ => HUB_BRIDGE_SECS,
    }
}
/// `wake-to-sit` 与 `sit-to-sleep` 原生 6 帧过渡节奏之和（[300,280,300,320,250,240]ms = 1.69s）。
pub(super) const SLEEP_BRIDGE_SECS: f64 = 1.69;
/// `sit-to-stand` 起立过渡节奏之和（[180,200,220,220,200,180,180]ms = 1.38s）。
pub(super) const RISE_BRIDGE_SECS: f64 = 1.38;
/// `stop-to-sit` 停步落座过渡节奏之和（[160,140,140,160,180,180,200,220]ms = 1.38s）。
pub(super) const LOWER_BRIDGE_SECS: f64 = 1.38;
pub type TimedPose = (&'static str, usize, u32);

pub(super) const STAND_TO_SIT_START: &[TimedPose] = &[
    ("stop-to-sit", 0, 80),
    ("stand-to-walk", 4, 100),
    ("sit-to-stand", 7, 100),
    ("sit-to-stand", 6, 110),
    ("sit-to-stand", 5, 120),
    ("sit-to-stand", 4, 140),
];
pub(super) const SEATED_LANDING_END: &[TimedPose] = &[
    ("sit-to-stand", 3, 120),
    ("sit-to-stand", 2, 110),
    ("sit-to-stand", 1, 110),
];
pub(super) const LEFT_SEATED_RECENTER: &[TimedPose] = &[
    ("wake-to-sit", 5, 115),
    ("wake-to-sit", 6, 90),
    ("frontsit", 0, 65),
];
pub(super) const WATER_LANDING_END: &[TimedPose] = &[
    ("sit-to-stand", 3, 120),
    ("sit-to-stand", 2, 110),
    ("sit-to-stand", 1, 110),
    ("drink", 0, 80),
];
pub(super) const FOOD_LANDING_END: &[TimedPose] = &[
    ("wake-to-sit", 5, 140),
    ("wake-to-sit", 4, 140),
    ("eat", 0, 100),
];

pub(super) const STAND_POISE_SECS: f64 = 0.08;
/// `turn-right-to-left` 原地 180° 转身节奏之和（[120,180×6,120]ms = 1.32s）。
pub(super) const STAND_TURN_SECS: f64 = 1.32;
pub(super) const ARRIVE_POISE_SECS: f64 = 0.08;
pub(super) const OBSERVE_POISE_SECS: f64 = 0.42;
pub(super) const SETTLE_POISE_SECS: f64 = 0.14;
pub(super) const WIND_DOWN_STEP_SECS: f64 = 0.09;
pub(super) const BODY_WIND_DOWN_STEP_SECS: f64 = 0.14;
/// `12-sit-stretch-sit-preview` 端坐伸懒腰完整节奏（[350,240,240,300,750,300,240,240,600]ms = 3.26s）。
pub(super) const STRETCH_SECS: f64 = 3.26;
/// `23-sit-groom-sit-preview` 端坐舔爪洗脸，包括落爪后坐稳的末帧停留。
// 时长来自 3140 毫秒的梳毛动作。
pub(super) const GROOM_SECS: f64 = 3140.0 / 1000.0;

pub(super) type FloorKey = (&'static str, usize, bool);

pub(super) const SIT_CROUCH_KEYS: &[FloorKey] = &[
    ("frontsit", 0, false), ("wake-to-sit", 6, false), ("wake-to-sit", 5, false),
    ("wake-to-sit", 4, false), ("wake-to-sit", 3, false), ("wake-to-sit", 2, false),
    ("crouch", 0, false),
];
pub(super) const SIT_ROLL_LEFT_KEYS: &[FloorKey] = &[
    ("sit-to-roll", 0, false), ("sit-to-roll", 1, false), ("sit-to-roll", 2, false),
    ("sit-to-roll", 3, false), ("sit-to-roll", 4, false), ("sit-to-roll", 5, false),
    ("sit-to-roll", 6, false), ("sit-to-roll", 7, false),
];
pub(super) const SIT_ROLL_RIGHT_KEYS: &[FloorKey] = &[
    ("frontsit", 0, false), ("sit-to-play", 1, false), ("sit-to-play", 2, false),
    ("sit-to-play-tail", 0, false), ("sit-to-roll", 3, true), ("sit-to-roll", 4, true),
    ("sit-to-roll", 5, true), ("sit-to-roll", 6, true), ("sit-to-roll", 7, true),
];
pub(super) const CROUCH_ROLL_LEFT_KEYS: &[FloorKey] = &[
    ("crouch", 0, false), ("wake-to-sit", 2, false), ("wake-to-sit", 3, false),
    ("wake-to-sit", 4, false), ("wake-to-sit", 5, false), ("wake-to-sit", 6, false),
    ("frontsit", 0, false), ("sit-to-roll", 1, false), ("sit-to-roll", 2, false),
    ("sit-to-roll", 3, false), ("sit-to-roll", 4, false), ("sit-to-roll", 5, false),
    ("sit-to-roll", 6, false), ("sit-to-roll", 7, false),
];
pub(super) const CROUCH_ROLL_RIGHT_KEYS: &[FloorKey] = &[
    ("crouch", 0, false), ("sit-to-roll", 4, true), ("sit-to-roll", 5, true),
    ("sit-to-roll", 6, true), ("roll", 0, true),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct FloorTransition {
    pub(super) ends: [Activity; 2],
    pub(super) keys: &'static [FloorKey],
    pub(super) seat: Option<usize>,
    pub(super) from: usize,
    pub(super) to: usize,
}

impl FloorTransition {
    pub(super) fn between(from: Activity, to: Activity, roll_right: bool) -> Option<Self> {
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

    pub(super) fn frame(&self, progress: f64) -> usize {
        let p = eased_transition_progress(progress);
        (self.from as f64 + (self.to as f64 - self.from as f64) * p).round() as usize
    }

    pub(super) fn retarget(self, progress: f64, desired: Activity) -> Self {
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

    pub(super) fn landing(&self) -> Activity {
        if self.seat == Some(self.to) {
            Activity::FrontSit
        } else {
            self.ends[usize::from(self.to != 0)]
        }
    }
}

pub const STROLL_CRUISE_SPEED: f64 = 56.0;
pub const STROLL_MIN_DISTANCE: f64 = 24.0;
pub(super) const WALK_CRUISE_SPEED: f64 = 73.0;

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
pub(super) const WALK_START_SECS: f64 = 1.02;
pub(super) const TURN_WALK_START_SECS: f64 = 0.56;
pub(super) const WALK_STOP_SECS: f64 = 0.56;
/// 单轮 `walk` 周期（16 帧 × 110ms = 1.76s）对应的舞台真实跨步像素，确保脚掌落点与屏幕位移严格锁定零滑行。
pub(super) const WALK_CYCLE_CLIP_SECS: f64 = 1.76;
pub(super) const WALK_STRIDE_STAGE_PX: f64 = 56.0;
/// 起步加速收尾交接至巡航步态的 `gait_time` 锚点（16 帧 `110ms/f` 下对应 `walk-02` 起步）。
pub(super) const WALK_HANDOFF_GAIT_TIME: f64 = 0.22;

/// 确定性轻量伪随机数生成器（驱动自然行为故事与散步路径）。
#[derive(Clone, Debug)]
pub(super) struct SimpleRng(u64);

impl SimpleRng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub(super) fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 32) as u32
    }
    pub(super) fn next_f64(&mut self) -> f64 {
        (self.next_u32() as f64) / (u32::MAX as f64 + 1.0)
    }
    pub(super) fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }
    pub(super) fn range_i32(&mut self, lo: i32, hi_exclusive: i32) -> i32 {
        if hi_exclusive <= lo {
            return lo;
        }
        let span = (hi_exclusive - lo) as u32;
        lo + (self.next_u32() % span) as i32
    }
}
