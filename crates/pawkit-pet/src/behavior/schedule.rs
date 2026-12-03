//! 生物钟同步、每日饮食配额、自主活动权重挑选与连贯行为故事调度。

use super::types::{
    ChainStep, DayPeriod, Phase, INPLACE_POISE_SECS, MAX_AUTO_DRINKS_PER_DAY,
    MAX_AUTO_MEALS_PER_DAY, MIN_AUTO_DRINK_COOLDOWN_SECS, MIN_AUTO_MEAL_COOLDOWN_SECS,
};
use super::Behavior;
use pawkit_core::{Activity, Personality, SittingAction};

impl Behavior {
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

    pub(super) fn record_meal_completed(&mut self) {
        self.auto_meals_today = self.auto_meals_today.saturating_add(1);
        self.last_meal_at_sim_secs = Some(self.sim_clock_secs);
        self.hunger = 0.0;
        self.just_ate_pending = true;
    }

    pub(super) fn record_drink_completed(&mut self) {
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
    pub(super) fn pick_sitting_action(&mut self, from_activity: Activity) -> SittingAction {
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

    /// 每种活动自然停留的随机时长（秒），结合生物钟与精力动态调节。
    pub(super) fn random_rest_duration(&mut self, activity: Activity) -> f64 {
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
    pub(super) fn trigger_autonomous_episode(&mut self) {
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
}
