//! 外部行为请求入口、活动路由、散步走廊与道具工位锁定、起身/转身/落座衔接。

use super::types::{
    eased_transition_progress, hub_bridge_secs, ChainStep, FloorTransition, Phase, PlayExit,
    TimedPose, WalkStage, ARRIVE_POISE_SECS, BODY_WIND_DOWN_STEP_SECS, DRINK_TOTAL_SECS,
    EAT_HEAD_LIFT_SECS, FOOD_LANDING_END, GROOM_SECS, INPLACE_POISE_SECS, LEFT_SEATED_RECENTER,
    LOWER_BRIDGE_SECS, PLAY_BALL_SETTLE_SECS, PLAY_CONTACT_SECS, SEATED_LANDING_END,
    SETTLE_POISE_SECS, STAND_POISE_SECS, STAND_TO_SIT_START, STAND_TURN_SECS, STRETCH_SECS,
    STROLL_CRUISE_SPEED, STROLL_MIN_DISTANCE, TURN_WALK_START_SECS, WALK_CRUISE_SPEED,
    WALK_START_SECS, WALK_STOP_SECS, WATER_LANDING_END,
};
use super::Behavior;
use crate::jb6_book::{PLAY_CYCLE_SECS, ROLL_CYCLE_SECS, ROLL_END_SECS};
use pawkit_core::{Activity, SittingAction};

impl Behavior {
    #[inline]
    pub(super) fn prepare_duration(&self, wd_secs: f64) -> f64 {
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

    pub(super) fn prepare_from_rest(&mut self) {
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

    pub(super) fn enter_walk_stopping(&mut self, rem_dist: f64) {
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

    pub(super) fn route_to_activity(&mut self, mut activity: Activity) {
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
                let restart_cycle = (activity == Activity::Eat
                    && self.elapsed >= EAT_HEAD_LIFT_SECS)
                    || (activity == Activity::Play
                        && self.elapsed.rem_euclid(PLAY_CYCLE_SECS)
                            >= PLAY_CONTACT_SECS + PLAY_BALL_SETTLE_SECS)
                    || (activity == Activity::Roll
                        && self.elapsed.rem_euclid(ROLL_CYCLE_SECS) >= ROLL_END_SECS);
                if restart_cycle {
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

    pub(super) fn begin_settling_from(&mut self, from: &'static str, seconds: f64) {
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
        let strolling = self.is_strolling();
        let non_prop_route = strolling
            || matches!(
                self.desired,
                Activity::FrontSit | Activity::GroundSleep | Activity::Crouch | Activity::Roll
            );
        let Some((lo, hi)) = limits.filter(|_| non_prop_route) else { return };
        if self.redirect_pending {
            self.pending_x = self.pending_x.clamp(lo, hi);
        }
        if (lo..=hi).contains(&self.target_x) {
            return;
        }

        let target = self.target_x.clamp(lo, hi);
        match self.phase {
            Phase::Preparing | Phase::Rising | Phase::Standing | Phase::Stretching => {
                self.target_x = if strolling {
                    self.stroll_destination(lo, hi)
                } else {
                    target
                };
            }
            Phase::Walking => {
                let dir = if self.facing_left { -1.0 } else { 1.0 };
                let remaining = (target - self.x) * dir;
                self.target_x = target;
                if remaining <= 0.5 {
                    self.enter_walk_stopping(0.0);
                    if strolling {
                        let destination = self.stroll_destination(lo, hi);
                        self.pending_x = destination;
                        self.redirect_pending = (destination - self.x).abs() > 0.5;
                    }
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

    pub(super) fn destination(&mut self, activity: Activity) -> f64 {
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
            Activity::FrontSit | Activity::GroundSleep | Activity::Crouch | Activity::Roll => {
                let raw = if !(130.0..=670.0).contains(&self.x) {
                    self.x
                } else {
                    match activity {
                        Activity::FrontSit => {
                            if self.x >= 320.0
                                && (self.x - self.prop_station_x(Activity::Drink)).abs() > 28.0
                            {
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
                        _ => self.x,
                    }
                };
                if let Some((lo, hi)) = self.stroll_limits {
                    raw.clamp(lo, hi)
                } else {
                    raw
                }
            }
        }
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

    pub(super) fn begin_lowering(&mut self) {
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

    pub(super) fn begin_standing_for_target(&mut self) {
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

    pub(super) fn start_pending_stretch(&mut self) {
        self.stretch_pending = false;
        self.stretch_count += 1;
        self.facing_left = false;
        self.departure_clip = Some("frontsit");
        self.begin(Phase::Stretching, STRETCH_SECS);
    }

    pub(super) fn begin_walk(&mut self) {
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
}
