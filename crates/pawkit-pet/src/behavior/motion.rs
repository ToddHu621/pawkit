//! 动作收尾（wind-down）、喝水与端坐表演子状态、静息落地、状态描述与主推进循环。

use super::types::{
    hub_bridge_secs, meal_frame, Phase, WalkStage, ARRIVE_POISE_SECS, BODY_WIND_DOWN_STEP_SECS,
    DRINK_DURATIONS_MS, DRINK_TOTAL_SECS, EAT_HEAD_LIFT_FRAME, FLOOR_NAP_BRIDGE_SECS, GROOM_SECS,
    HUB_BRIDGE_SECS, INPLACE_POISE_SECS, OBSERVE_POISE_SECS, RISE_BRIDGE_SECS, SETTLE_POISE_SECS,
    SLEEP_BRIDGE_SECS, STAND_POISE_SECS, WALK_STOP_SECS, WIND_DOWN_STEP_SECS,
};
use super::{Behavior, BED_STEP_SPAN};
use crate::jb6_book::{
    play_frame, play_release_frames, roll_frame, GROOM_DURATIONS_MS, STRETCH_DURATIONS_MS,
};
use pawkit_core::{Activity, SittingAction};

impl Behavior {
    pub(super) fn wind_down_secs(&self) -> f64 {
        self.performing_wind_down.as_ref().map_or(0.0, |(_, _, secs)| *secs)
    }

    pub(super) fn wind_down_frame(&self) -> Option<(&str, usize)> {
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

    pub(super) fn capture_performing_wind_down(&mut self) -> f64 {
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

    pub(super) fn start_performing(&mut self, action: SittingAction, interrupted: bool) {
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

    pub(super) fn start_drinking(&mut self, clip_secs: f64, return_activity: Activity, interrupted: bool) {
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

    pub fn advance(&mut self, mut seconds: f64) {
        if seconds <= 0.0 || !seconds.is_finite() {
            return;
        }
        while seconds > 0.0 {
            let dt = seconds.min(1.0 / 60.0);
            seconds -= dt;
            self.step_bio_drives(dt);

            if self.phase == Phase::Rest {
                self.advance_rest(dt);
            } else if self.phase == Phase::Walking {
                self.advance_walking(dt);
            } else if self.elapsed >= self.phase_duration {
                self.finish_timed_phase();
            }
        }
    }

    fn step_bio_drives(&mut self, dt: f64) {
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
    }

    fn advance_rest(&mut self, dt: f64) {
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
    }

    fn advance_walking(&mut self, dt: f64) {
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
    }

    fn finish_timed_phase(&mut self) {
        match self.phase {
            Phase::Performing => self.finish_performing(),
            Phase::Grooming => self.finish_grooming(),
            Phase::Preparing => self.finish_preparing(),
            Phase::Rising => self.finish_rising(),
            Phase::Stretching => self.finish_stretching(),
            Phase::Standing => self.finish_standing(),
            Phase::Arriving => self.finish_arriving(),
            Phase::Observing => self.finish_observing(),
            Phase::Lowering => self.finish_lowering(),
            Phase::Settling | Phase::Rest | Phase::Walking => self.finish_settling(),
        }
    }

    fn finish_performing(&mut self) {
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

    fn finish_grooming(&mut self) {
        self.performing_wind_down = None;
        self.departure_clip = Some("frontsit");
        if !self.will_travel() && !self.stretch_pending {
            self.landing = self.desired;
            let dst = self.desired.rest_clip();
            let dur = if dst == "frontsit" {
                SETTLE_POISE_SECS
            } else {
                hub_bridge_secs(dst)
            };
            self.begin_settling_from("frontsit", dur);
        } else {
            self.begin(Phase::Preparing, INPLACE_POISE_SECS);
        }
    }

    fn finish_preparing(&mut self) {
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

    fn finish_rising(&mut self) {
        if self.stretch_pending {
            self.standing_turning = false;
            self.begin(Phase::Standing, STAND_POISE_SECS);
        } else {
            self.begin_standing_for_target();
        }
    }

    fn finish_stretching(&mut self) {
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

    fn finish_standing(&mut self) {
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

    fn finish_arriving(&mut self) {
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

    fn finish_observing(&mut self) {
        if self.stroll_remaining > 0 {
            self.target_x = self.destination(Activity::Stroll);
            self.begin_standing_for_target();
        } else {
            self.begin_lowering();
        }
    }

    fn finish_lowering(&mut self) {
        self.facing_left = false;
        if self.stretch_pending && self.landing == Activity::FrontSit {
            self.start_pending_stretch();
            return;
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
            return;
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

    fn finish_settling(&mut self) {
        self.performing_wind_down = None;
        let land = self.landing;
        if self.stretch_pending && land.rest_clip() == "frontsit" {
            self.start_pending_stretch();
            return;
        }
        if self.groom_pending && land.rest_clip() == "frontsit" {
            self.groom_pending = false;
            self.departure_clip = Some("groom");
            self.groom_count += 1;
            self.current = Activity::FrontSit;
            self.desired = Activity::FrontSit;
            self.target_x = self.x;
            self.begin(Phase::Grooming, GROOM_SECS);
            return;
        }
        if land.rest_clip() == "frontsit"
            && self.desired.rest_clip() == "frontsit"
            && !self.stretch_pending
        {
            if let Some(sa) = self.sitting_action_pending.take() {
                self.start_performing(sa, false);
                return;
            }
            if let Some(secs) = self.drink_pending.take() {
                let ret = if self.desired == Activity::Drink {
                    Activity::Drink
                } else {
                    Activity::FrontSit
                };
                self.start_drinking(secs, ret, false);
                return;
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
