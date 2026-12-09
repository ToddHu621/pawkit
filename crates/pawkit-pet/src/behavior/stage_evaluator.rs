//! 选择当前画格、合成抚摸与视线形变，并同步可见道具。

use super::{
    eased_transition_progress, meal_frame, play_ball_offset, Behavior, PLAY_BALL_REST_OFFSET_X,
    CanonicalPose, Phase, PlayExit, TimedPose, WalkStage, CROUCH_ROLL_LEFT_KEYS,
    CROUCH_ROLL_RIGHT_KEYS, DRINK_DURATIONS_MS, DRINK_TOTAL_SECS, EAT_BEFORE_FIRST_BITE_SECS,
    EAT_HEAD_LIFT_FRAME, EAT_HEAD_LIFT_SECS, FOOD_LANDING_END, LEFT_SEATED_RECENTER,
    PLAY_BALL_SETTLE_SECS, PLAY_CONTACT_SECS, SEATED_LANDING_END, SIT_CROUCH_KEYS,
    SIT_ROLL_LEFT_KEYS, SIT_ROLL_RIGHT_KEYS, STAND_TO_SIT_START, STAND_TURN_SECS,
    WALK_HANDOFF_GAIT_TIME, WALK_PLANT_REMAINING_PX, WATER_LANDING_END,
};
use crate::jb6_book::{
    Jb6Atlas, PoseFrame, FRAME_BYTES, PLAY_ACTION_START_SECS, PLAY_CYCLE_SECS, ROLL_CYCLE_SECS,
    ROLL_END_SECS, ROLL_START_SECS,
};
use crate::petting::Petting;
use crate::window_perch::{PerchRest, RestFrame};
use crate::touch_deform::{surface_hit_256, AlphaMask128, TouchRenderer};
use pawkit_core::{Activity, SittingAction};
use std::sync::Arc;

/// 舞台姿态与物理触感合成器（实现五枢纽无缝过渡、迷糊睡姿抬头与静止物件分离）。
pub struct StageEvaluator {
    pub atlas: Jb6Atlas,
    pub behavior: Behavior,
    pub petting: Petting,
    pub window_perch: Option<crate::window_perch::WindowPerch>,
    pub bag_chase: Option<crate::bag_chase::BagChase>,
    pub touch: TouchRenderer,
    displayed: Option<Arc<PoseFrame>>,
    phase_from: Option<Arc<PoseFrame>>,
    phase_anchor: Option<Arc<PoseFrame>>,
    phase_start_name: String,
    phase_serial: u64,
    last_clean_pose_ptr: usize,
    last_deform_sig: (i32, i32, i32, i32, i32),
    /// 睡梦中被抚摸时的迷糊抬头进度 `0.0..=1.0`（驱动 `sleep-to-sit` 前三帧缓慢微抬脑袋，松手后乖乖缩回）。
    pub drowsy_head_lift: f64,
    /// 全局鼠标舞台坐标（供贴边探头等窗口外远端光标驱动 2.5D 眼神与歪头跟随）。
    pub gaze_cursor: Option<[f64; 2]>,
    pub pixels_revision: u64,
    pub life_time: f64,
    pub ball_x: f64,
    play_ball_clock: Option<f64>,
    pub hand_point: [f64; 2],
    pub hand_visible: bool,
    pub current_mask: AlphaMask128,
    pub current_pixels: Box<[u8; FRAME_BYTES]>,
}

impl StageEvaluator {
    pub fn new(atlas: Jb6Atlas, mut behavior: Behavior) -> Self {
        Self::configure_motion(&atlas, &mut behavior);
        let initial = atlas.key_frame(behavior.rest_clip(), 0, false);
        let mask = AlphaMask128::from_rgba_256(&initial.pixels, 72);
        let pixels = initial.pixels.clone();
        let ptr = Arc::as_ptr(&initial) as usize;
        let ball_x = behavior.prop_station_x(Activity::Play) + PLAY_BALL_REST_OFFSET_X;
        let mut touch = TouchRenderer::default();
        touch.set_frontal_landmark(atlas.key_frame("frontsit", 0, false).landmark.clone());
        let mut s = Self {
            atlas,
            behavior,
            petting: Petting::default(),
            window_perch: None,
            bag_chase: None,
            touch,
            displayed: Some(initial.clone()),
            phase_from: Some(initial.clone()),
            phase_anchor: Some(initial),
            phase_start_name: "frontsit".into(),
            phase_serial: 0,
            last_clean_pose_ptr: ptr,
            last_deform_sig: (0, 0, 0, 0, 0),
            drowsy_head_lift: 0.0,
            gaze_cursor: None,
            pixels_revision: 1,
            life_time: 0.0,
            ball_x,
            play_ball_clock: None,
            hand_point: [-1000.0, -1000.0],
            hand_visible: false,
            current_mask: mask,
            current_pixels: pixels,
        };
        s.step_frame(0.0, None, false);
        s
    }

    #[inline]
    pub fn display_position(&self) -> [f64; 2] {
        let mut position = [self.behavior.x, self.behavior.y];
        if let Some(chase) = self.bag_chase {
            let [dx, dy] = chase.offset();
            position[0] += dx;
            position[1] += dy;
            if let Some(angle) = chase.slope() {
                let (_, _, _, left) = chase.pose(self.behavior.walk_stride_stage_px, self.behavior.walk_cycle_secs);
                let [x, y] = angle.placement(left);
                position[0] += x;
                position[1] += y;
            }
        } else if let Some(perch) = &self.window_perch {
            let delta = perch.offset();
            position[0] += delta[0];
            position[1] += delta[1];
            if let Some(angle) = perch.bank() {
                let [dx, dy] = angle.placement_on_corner(perch.ground_left(), perch.corner_position());
                position[0] += dx;
                position[1] += dy;
            } else if perch.ground_pose(self.behavior.walk_stride_stage_px, self.behavior.walk_cycle_secs).is_none() {
                position[1] += crate::window_perch::SUPPORT_OFFSET;
                if perch.airborne_hop() {
                    let (index, left) = perch.pose(false);
                    let [dx, dy] = self.atlas.hop_registration(index, left);
                    position[0] += dx;
                    position[1] += dy;
                }
            }
        }
        position
    }

    /// Measure the leading solid toes on the character's actual contact frame.
    /// Coordinates use the same 256px sprite, 320pt canvas and foot registration as drawing.
    pub fn bag_swat_tip(&self) -> Option<[f64; 2]> {
        let frame = self.atlas.key_frame("play", crate::jb6_book::PLAY_CONTACT_FRAME, false);
        for x in (128..255).rev() {
            let mut y_sum = 0usize;
            let mut count = 0usize;
            for y in 174..248 {
                if frame.pixels[(y * 256 + x) * 4 + 3] > 160
                    && frame.pixels[(y * 256 + x - 2) * 4 + 3] > 160 {
                    y_sum += y;
                    count += 1;
                }
            }
            if count >= 3 {
                return Some([(x as f64 - 127.5) * 1.25, (y_sum as f64 / count as f64 + 0.5) * 1.25 - 300.0]);
            }
        }
        None
    }

    pub fn canonical_pose(&self) -> CanonicalPose {
        self.behavior.canonical_pose()
    }

    /// 返回当前实际显示画格所属的 `(动作名, 帧号)`，用于精密验收测试与调试。
    pub fn current_clip_tag(&self) -> Option<(String, usize)> {
        self.displayed_clip().map(|(name, frame)| (name.to_owned(), frame))
    }

    pub fn displayed_clip(&self) -> Option<(&str, usize)> {
        let p = self.displayed.as_ref()?.pose.as_ref()?;
        Some((p.name.as_str(), p.position.round().max(0.0) as usize))
    }

    #[inline]
    fn smooth(v: f64) -> f64 {
        let v = v.clamp(0.0, 1.0);
        (v * v * (3.0 - 2.0 * v)).clamp(0.0, 1.0)
    }

    #[inline]
    pub fn play_ball_in_motion(&self) -> bool {
        self.play_ball_clock.is_some()
    }

    #[inline]
    pub fn touch_busy(&self) -> bool {
        self.petting.engaged || self.touch.strength > 0.0 || self.drowsy_head_lift > 0.005
    }

    #[inline]
    pub fn gaze_busy(&self) -> bool {
        self.touch.gaze_animating()
    }

    #[inline]
    fn accepts_hover_interaction(&self) -> bool {
        if self.bag_chase.is_some() { return false; }
        if let Some(perch) = &self.window_perch { return perch.accepts_touch(); }
        self.behavior.phase == Phase::Rest
            && match self.behavior.rest_clip() {
                "frontsit" | "crouch" | "sleep" => true,
                // The authored meal clip holds its last seated pose after lifting the head.
                "eat" => self.has_meal_bridge() && self.behavior.pose_time() > EAT_HEAD_LIFT_SECS + 0.10,
                _ => false,
            }
    }

    #[inline]
    fn seated_cat_detail(&self) -> Option<(&'static str, f64)> {
        if !self.behavior.automatic || self.behavior.focus_locked || self.behavior.edge_peek
            || self.behavior.phase != Phase::Rest || self.behavior.current != Activity::FrontSit
            || self.behavior.active_sitting_action.is_some() || self.touch_busy()
            || !self.atlas.has_clip(crate::window_perch::CLIMB_CLIP)
        {
            return None;
        }
        // Rest, listen with a slight head tilt, then blink once before settling.
        let t = self.behavior.pose_time().rem_euclid(53.0) - 7.0;
        let (clip, elapsed) = if (0.0..2.2).contains(&t) {
            ("head-tilt", t)
        } else if (2.55..3.99).contains(&t) {
            ("blink", t - 2.55)
        } else {
            return None;
        };
        self.atlas.has_clip(clip).then_some((clip, elapsed))
    }

    pub fn next_perch_rest(&mut self) -> PerchRest {
        let options = PerchRest::ARRIVALS;
        let from = self.behavior.rng.range_i32(0, options.len() as i32) as usize;
        options.iter().cycle().skip(from).take(options.len()).copied()
            .find(|action| self.atlas.has_clip(action.clip())).unwrap_or(PerchRest::Sit)
    }

    fn sample_perch_rest(&mut self, frame: RestFrame) -> Arc<PoseFrame> {
        let (action, to_sit, elapsed) = match frame {
            RestFrame::Playing(action, t) => (action, None, t),
            RestFrame::Bridge { action, to_sit, progress } => (action, Some(to_sit), progress),
        };
        if !self.atlas.has_clip(action.clip()) {
            return self.atlas.key_frame("frontsit", 0, false);
        }
        if let Some(to_sit) = to_sit {
            if action == PerchRest::Stretch {
                let bridge = if to_sit { "stop-to-sit" } else { "sit-to-stand" };
                if self.atlas.has_clip(bridge) {
                    return self.atlas.sample_clip(bridge, elapsed * 0.95, true, false, false);
                }
            }
            self.sample_sit_bridge(action.clip(), to_sit, elapsed)
        } else {
            let flip = action == PerchRest::Roll && self.behavior.roll_right;
            self.atlas.sample_clip(action.clip(), elapsed, false, false, flip)
        }
    }

    pub fn rest_clip_animating(&self) -> bool {
        if self.bag_chase.is_some() { return true; }
        if let Some(perch) = &self.window_perch { return perch.animating(); }
        if self.behavior.phase != Phase::Rest || self.play_ball_clock.is_some() {
            return true;
        }
        let t = self.behavior.pose_time();
        match self.behavior.rest_clip() {
            "frontsit" => self.seated_cat_detail().is_some() || (17.95..=18.90).contains(&t.rem_euclid(24.0)),
            "eat" if self.has_meal_bridge() => {
                (EAT_BEFORE_FIRST_BITE_SECS..=EAT_HEAD_LIFT_SECS + 0.10).contains(&t)
            }
            "eat" => (1.90..=7.05).contains(&t.rem_euclid(36.0)),
            "play" if self.atlas.clips["play"].frame_count() == 8 => {
                (PLAY_ACTION_START_SECS..=PLAY_CONTACT_SECS + PLAY_BALL_SETTLE_SECS)
                    .contains(&t.rem_euclid(PLAY_CYCLE_SECS))
            }
            "play" => (1.90..=7.05).contains(&t.rem_euclid(PLAY_CYCLE_SECS)),
            "roll" if self.atlas.clips["roll"].frame_count() == 8 => {
                (ROLL_START_SECS..=ROLL_END_SECS + 0.10).contains(&t.rem_euclid(ROLL_CYCLE_SECS))
            }
            "roll" => (1.90..=7.05).contains(&t.rem_euclid(ROLL_CYCLE_SECS)),
            _ => false,
        }
    }

    #[inline]
    pub fn current_pose_face_u(&self) -> f32 {
        self.displayed
            .as_ref()
            .map(|f| (f.landmark.face[0] / 256.0).clamp(0.28, 0.72))
            .unwrap_or(0.5)
    }

    fn sample_weighted_frames(
        &mut self,
        clip: &str,
        indices: &[usize],
        weights_ms: &[u32],
        u: f64,
        flip: bool,
    ) -> Arc<PoseFrame> {
        let total_ms: u32 = weights_ms.iter().copied().sum::<u32>().max(1);
        let t_ms = u.clamp(0.0, 1.0) * total_ms as f64;
        let mut acc = 0.0;
        let mut frame_idx = *indices.last().unwrap_or(&0);
        for (&idx, &w) in indices.iter().zip(weights_ms.iter()) {
            acc += w as f64;
            if t_ms < acc {
                frame_idx = idx;
                break;
            }
        }
        self.atlas.key_frame(clip, frame_idx, flip)
    }

    fn stand_pose_frame(&self, facing_left: bool) -> Arc<PoseFrame> {
        if self.atlas.has_clip("sit-to-stand") {
            let last = self.atlas.clips["sit-to-stand"]
                .frame_count()
                .saturating_sub(1);
            return self.atlas.key_frame("sit-to-stand", last, facing_left);
        }
        if self.atlas.has_clip("wake-to-stand") {
            let last = self.atlas.clips["wake-to-stand"]
                .frame_count()
                .saturating_sub(1);
            return self.atlas.key_frame("wake-to-stand", last, facing_left);
        }
        self.atlas.key_frame("settle", 0, facing_left)
    }

    fn planted_pose_frame(&self) -> Arc<PoseFrame> {
        let left = self.behavior.facing_left;
        if left && self.atlas.has_clip("stop-left-to-sit") {
            self.atlas.key_frame("stop-left-to-sit", 0, false)
        } else if self.atlas.has_clip("stop-to-sit") {
            self.atlas.key_frame("stop-to-sit", 0, left)
        } else {
            self.stand_pose_frame(left)
        }
    }

    fn anchor_for(&self, source: &Arc<PoseFrame>) -> Arc<PoseFrame> {
        let Some(p) = &source.pose else {
            return source.clone();
        };
        let (name, flip) = match p.name.strip_suffix("-left") {
            Some(base) => (base, true),
            None => (p.name.as_str(), false),
        };
        let Some(clip) = self.atlas.clips.get(name) else {
            return source.clone();
        };
        let mut idx = p.position.round() as isize;
        let fc = clip.frame_count().max(1) as isize;
        if name == "walk" {
            idx = idx.rem_euclid(fc);
        }
        let idx = idx.clamp(0, fc - 1) as usize;
        self.atlas.key_frame(name, idx, flip)
    }

    fn has_meal_bridge(&self) -> bool {
        self.behavior.meal_bridge_available
    }

    fn sample_floor_sit_bridge(
        &self,
        clip: &str,
        to_frontsit: bool,
        progress: f64,
    ) -> Option<Arc<PoseFrame>> {
        let steps = match clip {
            "crouch" => &[2, 3, 4, 5, 6][..],
            "eat" if self.has_meal_bridge() => &[4, 5, 6][..],
            _ => return None,
        };
        if self.atlas.clips.get("wake-to-sit")?.frame_count() < 7 {
            return None;
        }
        // Reuse the planted-paw part of the rise, with the real activity poses at both ends.
        let u = if to_frontsit { progress } else { 1.0 - progress };
        let step = (u * (steps.len() + 1) as f64).round() as usize;
        let (name, index) = if step == 0 {
            (clip, if clip == "eat" && to_frontsit { EAT_HEAD_LIFT_FRAME } else { 0 })
        } else if let Some(&index) = steps.get(step - 1) {
            ("wake-to-sit", index)
        } else {
            ("frontsit", 0)
        };
        Some(self.atlas.key_frame(name, index, false))
    }

    /// 在基础动作与正面端坐之间选择已有的过渡画格。
    fn sample_sit_bridge(&mut self, spoke_clip: &str, to_frontsit: bool, u: f64) -> Arc<PoseFrame> {
        let u = u.clamp(0.0, 1.0);
        if let Some(pose) = self.sample_floor_sit_bridge(spoke_clip, to_frontsit, u) {
            return pose;
        }
        let transition = match spoke_clip {
            "play" => Some("sit-to-play"),
            "roll" => Some("sit-to-roll"),
            _ => None,
        };
        if let Some(name) = transition {
            if let Some(clip) = self.atlas.clips.get(name) {
                let last = clip.frame_count().saturating_sub(1);
                if last > 0 {
                    if spoke_clip == "roll" && self.behavior.roll_right && last == 7
                        && self.atlas.has_clip("sit-to-play-tail")
                        && self.atlas.clips.get("sit-to-play").is_some_and(|c| c.frame_count() >= 3)
                    {
                        // The play lead-in provides the tail movement from the canonical seated pose.
                        return self.sample_roll_bridge(SIT_ROLL_RIGHT_KEYS, to_frontsit, u);
                    }
                    let has_tail_bridge = name == "sit-to-play"
                        && last == 9
                        && self.atlas.has_clip("sit-to-play-tail");
                    let virtual_last = last + usize::from(has_tail_bridge);
                    let step = (u * virtual_last as f64).round() as usize;
                    let logical = if to_frontsit { virtual_last - step } else { step };
                    if has_tail_bridge && logical == 3 {
                        return self.atlas.key_frame("sit-to-play-tail", 0, false);
                    }
                    let frame = if has_tail_bridge && logical > 3 { logical - 1 } else { logical };
                    let flip = spoke_clip == "roll" && self.behavior.roll_right && frame != 0;
                    return self.atlas.key_frame(name, frame, flip);
                }
            }
        }
        let groom_end = self
            .atlas
            .clips
            .get("groom")
            .map(|c| c.frame_count().saturating_sub(1))
            .unwrap_or(0);
        if spoke_clip == "sleep" {
            if to_frontsit && self.atlas.has_clip("wake-to-sit") {
                return self.sample_weighted_frames(
                    "wake-to-sit",
                    &[0, 1, 2, 3, 4, 5, 6, 7],
                    &[100, 260, 260, 260, 280, 210, 200, 120],
                    u,
                    false,
                );
            }
            if !to_frontsit && self.atlas.has_clip("sit-to-sleep") {
                return self.sample_weighted_frames(
                    "sit-to-sleep",
                    &[0, 1, 2, 3, 4, 5, 6, 7],
                    &[100, 200, 210, 280, 260, 260, 260, 120],
                    u,
                    false,
                );
            }
        }
        let has_wts = self.atlas.has_clip("wake-to-stand");
        let mid: (&str, usize) = if has_wts {
            ("wake-to-stand", 2)
        } else {
            ("frontsit", 0)
        };
        let steps_buf: [(&str, usize); 4];
        let steps: &[(&str, usize)] = match spoke_clip {
            "sleep" => {
                steps_buf = if to_frontsit {
                    if has_wts {
                        [
                            ("wake-to-stand", 0),
                            ("wake-to-stand", 1),
                            ("wake-to-stand", 2),
                            ("frontsit", 0),
                        ]
                    } else {
                        [("sleep", 0), ("settle", 1), ("settle", 2), ("frontsit", 0)]
                    }
                } else if has_wts {
                    [
                        ("frontsit", 0),
                        ("wake-to-stand", 2),
                        ("wake-to-stand", 1),
                        ("sleep", 0),
                    ]
                } else {
                    [("frontsit", 0), ("settle", 2), ("settle", 1), ("sleep", 0)]
                };
                &steps_buf[..4]
            }
            "groom" => {
                steps_buf = if to_frontsit {
                    [
                        ("groom", groom_end),
                        ("groom", 0),
                        ("frontsit", 0),
                        ("frontsit", 0),
                    ]
                } else {
                    [("frontsit", 0), ("groom", 0), ("groom", 0), ("groom", 0)]
                };
                if to_frontsit {
                    &steps_buf[..3]
                } else {
                    &steps_buf[..2]
                }
            }
            _ => {
                steps_buf = if to_frontsit {
                    [(spoke_clip, 0), mid, ("frontsit", 0), ("frontsit", 0)]
                } else {
                    [("frontsit", 0), mid, (spoke_clip, 0), (spoke_clip, 0)]
                };
                &steps_buf[..3]
            }
        };
        let idx = ((u * (steps.len() - 1) as f64).round() as usize).min(steps.len() - 1);
        let (name, frame_idx) = steps[idx];
        if self.atlas.has_clip(name) {
            self.atlas.key_frame(name, frame_idx, name == "roll" && self.behavior.roll_right)
        } else {
            self.atlas.key_frame("frontsit", 0, false)
        }
    }

    fn sample_roll_bridge(
        &self,
        steps: &[(&str, usize, bool)],
        reverse: bool,
        progress: f64,
    ) -> Arc<PoseFrame> {
        let last = steps.len() - 1;
        let step = (progress * last as f64).round() as usize;
        let (clip, index, flip) = steps[if reverse { last - step } else { step }];
        self.atlas.key_frame(clip, index, flip)
    }

    fn sample_timed_poses<'a>(
        &self,
        poses: impl Iterator<Item = (&'a TimedPose, bool)>,
        mut time_ms: f64,
        tail: &[TimedPose],
    ) -> Arc<PoseFrame> {
        for (&(clip, index, hold_ms), flip) in poses {
            if time_ms < f64::from(hold_ms) {
                return self.atlas.key_frame(clip, index, flip);
            }
            time_ms -= f64::from(hold_ms);
        }
        let &(clip, index, _) = tail.last().expect("lowering sequence has a final pose");
        self.atlas.key_frame(clip, index, false)
    }

    fn daily_pose(&mut self) -> Arc<PoseFrame> {
        let phase_from = self.phase_from.clone().unwrap();
        let phase_anchor = self.phase_anchor.clone().unwrap();
        match self.behavior.phase {
            Phase::Preparing => {
                let t = self.behavior.pose_time();
                let wd_offset = self.behavior.wind_down_secs();
                if let Some((clip, frame)) = self.behavior.wind_down_frame() {
                    if self.atlas.has_clip(clip) {
                        let flip = clip == "roll" && self.behavior.roll_right;
                        return self.atlas.key_frame(clip, frame, flip);
                    }
                }
                let rem_dur = (self.behavior.phase_duration - wd_offset).max(0.02);
                let p = ((t - wd_offset).max(0.0) / rem_dur).clamp(0.0, 1.0);
                let dep = self.behavior.departure_clip();
                let traveling = self.behavior.will_travel() || self.behavior.stretch_pending;
                if dep == "eat" && self.has_meal_bridge() && !self.behavior.stretch_pending
                    && (!traveling || self.behavior.seated_handoffs_available)
                {
                    return self.atlas.key_frame("eat", EAT_HEAD_LIFT_FRAME, false);
                }

                // 若接下来要起身行走或伸懒腰，且当前处于非 FrontSit 姿态，先通过五枢纽桥接平滑回到 FrontSit
                if traveling && dep != "frontsit" {
                    return self.sample_sit_bridge(dep, true, eased_transition_progress(p));
                }

                let clean_idx = if dep == "frontsit" {
                    0
                } else if dep == "groom" {
                    self.atlas
                        .clips
                        .get("groom")
                        .map(|c| c.frame_count().saturating_sub(1))
                        .unwrap_or(0)
                } else {
                    0
                };
                let dst = if self.atlas.has_clip(dep) {
                    self.atlas.key_frame(dep, clean_idx, dep == "roll" && self.behavior.roll_right)
                } else {
                    self.atlas.key_frame("frontsit", 0, false)
                };
                let base = if wd_offset > 0.0 { dst.clone() } else { phase_from };
                self.atlas.between(&base, &dst, Self::smooth(p))
            }
            Phase::Rising => {
                let p = eased_transition_progress(self.behavior.progress());
                let flip = self.behavior.facing_left;
                let meal_rise = self.behavior.departure_clip() == "eat" && self.has_meal_bridge()
                    && self.behavior.seated_handoffs_available;
                let has_left_rise = self.atlas.has_clip("sit-to-stand-leftward");
                let has_meal_exit = meal_rise && (!flip || has_left_rise)
                    && self.atlas.clips.get("eat-to-sit").is_some_and(|clip| clip.frame_count() == 3);
                if has_meal_exit && p < 0.23 {
                    return self.sample_weighted_frames(
                        "eat-to-sit",
                        &[0, 1, 2],
                        &[65, 150, 100],
                        p / 0.23,
                        false,
                    );
                }
                if has_meal_exit || (flip && !meal_rise && has_left_rise) {
                    let clip = if flip { "sit-to-stand-leftward" } else { "sit-to-stand" };
                    let p = if has_meal_exit { (p - 0.23) / 0.77 } else { p };
                    return self.sample_weighted_frames(
                        clip,
                        &[0, 1, 2, 3, 4, 5, 6, 7],
                        &[75, 165, 195, 200, 205, 195, 175, 170],
                        p,
                        false,
                    );
                }
                let p = if meal_rise {
                    // Lift from the fed pose into the intended direction without an upright reset.
                    if p < 0.27 {
                        let index = if p < 0.13 { 4 } else { 5 };
                        return self.atlas.key_frame("wake-to-sit", index, false);
                    }
                    (p - 0.27) / 0.73
                } else if flip && self.behavior.seated_handoffs_available {
                    if p < 0.19 {
                        let index = if p < 0.08 { 6 } else { 5 };
                        return self.atlas.key_frame("wake-to-sit", index, false);
                    }
                    (p - 0.19) / 0.81
                } else {
                    p
                };
                if self.atlas.has_clip("sit-to-stand") {
                    let (indices, holds): (&[usize], &[u32]) = if meal_rise && !flip {
                        (&[4, 5, 6, 7], &[220, 200, 180, 180])
                    } else {
                        (&[1, 2, 3, 4, 5, 6, 7], &[180, 200, 220, 220, 200, 180, 180])
                    };
                    self.sample_weighted_frames(
                        "sit-to-stand",
                        indices,
                        holds,
                        p,
                        flip,
                    )
                } else if self.atlas.has_clip("wake-to-stand") {
                    const RISE_FRAMES: [usize; 6] = [2, 3, 4, 5, 6, 7];
                    let step =
                        ((p * (RISE_FRAMES.len() - 1) as f64).round() as usize).min(RISE_FRAMES.len() - 1);
                    self.atlas
                        .key_frame("wake-to-stand", RISE_FRAMES[step], flip)
                } else {
                    self.atlas.sample_clip("settle", p * 0.95, true, true, flip)
                }
            }
            Phase::Stretching => {
                let t = self.behavior.pose_time();
                let count = self
                    .atlas
                    .clips
                    .get("stretch")
                    .map(|c| c.frame_count())
                    .unwrap_or(0);
                if count == 9 {
                    return self.atlas.sample_clip("stretch", t, false, false, false);
                }
                let stand_r = self.stand_pose_frame(false);
                if t < 0.15 {
                    return stand_r;
                }
                if t < 4.31 {
                    return self
                        .atlas
                        .sample_clip("stretch", t - 0.15, false, false, false);
                }
                stand_r
            }
            Phase::Grooming => {
                if let Some((clip, frame)) = self.behavior.wind_down_frame() {
                    if self.atlas.has_clip(clip) {
                        let flip = clip == "roll" && self.behavior.roll_right;
                        return self.atlas.key_frame(clip, frame, flip);
                    }
                }
                let tg = (self.behavior.pose_time() - self.behavior.wind_down_secs()).max(0.0);
                let count = self
                    .atlas
                    .clips
                    .get("groom")
                    .map(|c| c.frame_count())
                    .unwrap_or(0);
                if count == 10 {
                    return self.atlas.sample_clip("groom", tg, false, false, false);
                }
                if tg < 0.45 {
                    return self.sample_sit_bridge("groom", false, tg / 0.45);
                }
                self.atlas
                    .sample_clip("groom", tg - 0.45, false, false, false)
            }
            Phase::Standing => {
                let (turning, from_left) = self.behavior.is_standing_turning();
                if turning {
                    let u = eased_transition_progress(self.behavior.progress());
                    if self.behavior.walk_from_turn && u >= 1.0 - 0.12 / STAND_TURN_SECS {
                        let flip = self.behavior.facing_left;
                        if self.atlas.landmarks.walk_stride_stage_px().is_some()
                            || self.behavior.pose_time() >= STAND_TURN_SECS - 0.06
                        {
                            return self.atlas.key_frame("walk", 0, flip);
                        }
                        return self.atlas.key_frame("stop-to-sit", 0, flip);
                    }
                    if from_left && self.atlas.has_clip("turn-left-to-right") {
                        return self.sample_weighted_frames(
                            "turn-left-to-right",
                            &[0, 1, 2, 3, 4, 5, 6, 7],
                            &[120, 180, 180, 180, 180, 180, 180, 120],
                            u,
                            false,
                        );
                    }
                    if self.atlas.has_clip("turn-right-to-left") {
                        let seq: &[usize] = if from_left {
                            &[7, 6, 5, 4, 3, 2, 1, 0]
                        } else {
                            &[0, 1, 2, 3, 4, 5, 6, 7]
                        };
                        return self.sample_weighted_frames(
                            "turn-right-to-left",
                            seq,
                            &[120, 180, 180, 180, 180, 180, 180, 120],
                            u,
                            false,
                        );
                    }
                    if self.atlas.has_clip("wake-to-stand") {
                        if u < 0.42 {
                            const HALF1: [usize; 3] = [7, 5, 3];
                            let s = ((u / 0.42) * 2.0).round().clamp(0.0, 2.0) as usize;
                            return self.atlas.key_frame("wake-to-stand", HALF1[s], from_left);
                        } else if u <= 0.58 {
                            return self.atlas.key_frame("frontsit", 0, false);
                        } else {
                            const HALF2: [usize; 3] = [3, 5, 7];
                            let s = (((u - 0.58) / 0.42) * 2.0).round().clamp(0.0, 2.0) as usize;
                            return self.atlas.key_frame("wake-to-stand", HALF2[s], !from_left);
                        }
                    }
                    return self.stand_pose_frame(self.behavior.facing_left);
                }
                self.stand_pose_frame(self.behavior.facing_left)
            }
            Phase::Walking => {
                let flip = self.behavior.facing_left;
                match self.behavior.walk_stage {
                    WalkStage::Starting => {
                        let u = self.behavior.walk_stage_progress();
                        if self.behavior.walk_from_turn {
                            self.atlas.sample_clip("walk", self.behavior.gait_time, false, false, flip)
                        } else if self.atlas.has_clip("stand-to-walk") {
                            self.sample_weighted_frames(
                                "stand-to-walk",
                                &[0, 1, 2, 3, 4, 5, 6, 7],
                                &[180, 120, 120, 120, 120, 120, 120, 140],
                                u,
                                flip,
                            )
                        } else if u < 0.18 {
                            self.stand_pose_frame(flip)
                        } else {
                            self.atlas.sample_clip(
                                "walk",
                                self.behavior.gait_time,
                                false,
                                false,
                                flip,
                            )
                        }
                    }
                    WalkStage::Cruising => self.atlas.sample_clip(
                        "walk",
                        self.behavior.gait_time,
                        false,
                        false,
                        flip,
                    ),
                    WalkStage::Stopping => {
                        if (self.behavior.target_x - self.behavior.x).abs() > WALK_PLANT_REMAINING_PX {
                            self.atlas.sample_clip(
                                "walk",
                                self.behavior.gait_time,
                                false,
                                false,
                                flip,
                            )
                        } else {
                            self.planted_pose_frame()
                        }
                    }
                }
            }
            Phase::Arriving | Phase::Observing => self.planted_pose_frame(),
            Phase::Lowering => {
                let bowl_landing = self.behavior.bowl_landing_at(self.behavior.landing);
                if self.atlas.has_clip("stop-left-to-sit") && self.atlas.has_clip("stop-to-sit") {
                    let mut p = eased_transition_progress(self.behavior.progress());
                    if bowl_landing.is_some() && self.behavior.landing == Activity::Eat {
                        if p >= 0.88 {
                            return self.atlas.key_frame("eat", 0, false);
                        }
                        p /= 0.88;
                    }
                    let clip = if self.behavior.facing_left { "stop-left-to-sit" } else { "stop-to-sit" };
                    let (indices, holds): (&[usize], &[u32]) = if self.atlas.landmarks.walk_stride_stage_px().is_some()
                        && self.atlas.clips[clip].frame_count() == 8
                    {
                        // Preserve the authored weight transfer between planting and lowering.
                        (&[0, 1, 2, 3, 4, 5, 6, 7], &[110, 120, 145, 160, 165, 170, 145, 150])
                    } else {
                        (&[0, 2, 3, 4, 5, 6, 7], &[145, 165, 175, 175, 190, 135, 150])
                    };
                    return self.sample_weighted_frames(clip, indices, holds, p, false);
                }
                if let Some(tail) = bowl_landing {
                    // Keep the arrival direction through the landing. The last poses align the
                    // head with the fixed bowl while the cat is already lowering itself.
                    let flip = self.behavior.facing_left;
                    let seated = if flip { SEATED_LANDING_END } else { &[] };
                    let body = STAND_TO_SIT_START.iter().chain(seated);
                    let poses = body.map(|pose| (pose, flip))
                        .chain(tail.iter().map(|pose| (pose, false)));
                    let time_ms = self.behavior.pose_time() * 1_000.0;
                    return self.sample_timed_poses(poses, time_ms, tail);
                }
                let p = eased_transition_progress(self.behavior.progress());
                let flip = self.behavior.facing_left;
                if self.behavior.seated_handoffs_available {
                    let tail = if flip {
                        LEFT_SEATED_RECENTER
                    } else {
                        &[("frontsit", 0, 80)]
                    };
                    let stand = if flip { "sit-to-stand-left" } else { "sit-to-stand" };
                    let start = if phase_from.pose.as_ref()
                        .is_some_and(|pose| pose.name == stand && pose.position == 7.0)
                    {
                        &STAND_TO_SIT_START[2..]
                    } else {
                        STAND_TO_SIT_START
                    };
                    let body = start.iter().chain(SEATED_LANDING_END);
                    let total_ms: u32 = body.clone().chain(tail).map(|pose| pose.2).sum();
                    let poses = body.map(|pose| (pose, flip))
                        .chain(tail.iter().map(|pose| (pose, false)));
                    return self.sample_timed_poses(poses, p * f64::from(total_ms), tail);
                }
                if matches!(self.behavior.landing, Activity::Eat | Activity::Drink | Activity::Play)
                    && self.atlas.clips.get("sit-to-stand").is_some_and(|c| c.frame_count() == 8)
                {
                    // Older packs can still lower in their arrival direction.
                    self.sample_weighted_frames(
                        "sit-to-stand",
                        &[7, 6, 5, 4, 3, 2, 1, 0],
                        &[180, 180, 180, 200, 220, 220, 200, 180],
                        p,
                        flip,
                    )
                } else if self.atlas.has_clip("stop-to-sit") {
                    self.sample_weighted_frames(
                        "stop-to-sit",
                        &[0, 1, 2, 3, 4, 5, 6, 7],
                        &[160, 140, 140, 160, 180, 180, 200, 220],
                        p,
                        flip,
                    )
                } else if self.atlas.has_clip("wake-to-stand") {
                    const LOWER_FRAMES: [usize; 6] = [7, 6, 5, 4, 3, 2];
                    let step =
                        ((p * (LOWER_FRAMES.len() - 1) as f64).round() as usize).min(LOWER_FRAMES.len() - 1);
                    self.atlas
                        .key_frame("wake-to-stand", LOWER_FRAMES[step], flip)
                } else {
                    self.atlas.sample_clip("settle", p * 0.95, true, false, flip)
                }
            }
            Phase::Settling => {
                if let Some(link) = self.behavior.floor_transition {
                    let (clip, index, flip) = link.keys[link.frame(self.behavior.progress())];
                    return self.atlas.key_frame(clip, index, flip);
                }
                if let Some(exit) = self.behavior.play_exit {
                    let p = eased_transition_progress(self.behavior.progress());
                    match exit {
                        PlayExit::Sit { clip, from } => {
                            return self.sample_sit_bridge(clip, true, from + (1.0 - from) * p);
                        }
                        PlayExit::RollRight => {
                            if p < 0.20 {
                                return phase_from;
                            }
                            return self.sample_roll_bridge(&[
                                ("sit-to-roll", 4, true),
                                ("sit-to-roll", 5, true),
                                ("sit-to-roll", 6, true),
                                ("sit-to-roll", 7, true),
                            ], false, (p - 0.20) / 0.80);
                        }
                    }
                }
                if self.behavior.performing_wind_down.is_some() {
                    if let Some((clip, frame)) = self.behavior.wind_down_frame() {
                        if self.atlas.has_clip(clip) {
                            let flip = clip == "roll" && self.behavior.roll_right;
                            return self.atlas.key_frame(clip, frame, flip);
                        }
                    }
                    return self.atlas.key_frame("frontsit", 0, false);
                }

                let p = self.behavior.progress();
                let land = self.behavior.landing_clip();
                if self.behavior.is_floor_nap_transition()
                    && self.atlas.clips.get("wake-to-sit").is_some_and(|clip| clip.frame_count() >= 3)
                {
                    let u = eased_transition_progress(p);
                    let u = if land == "sleep" { u } else { 1.0 - u };
                    let index = (u * 3.0).round() as usize;
                    let (clip, frame) = [
                        ("crouch", 0), ("wake-to-sit", 2), ("wake-to-sit", 1), ("sleep", 0),
                    ][index];
                    return self.atlas.key_frame(clip, frame, false);
                }
                let dst = self.atlas.key_frame(land, 0, land == "roll" && self.behavior.roll_right);
                let start_base = self
                    .phase_start_name
                    .strip_suffix("-left")
                    .unwrap_or(&self.phase_start_name)
                    .to_string();

                if SittingAction::from_clip_name(&start_base).is_some() && land == "frontsit" {
                    let lead = if Arc::ptr_eq(&phase_from, &phase_anchor) {
                        0.0
                    } else {
                        0.64
                    };
                    if lead > 0.0 && p < lead {
                        return self
                            .atlas
                            .between(&phase_from, &phase_anchor, eased_transition_progress(p / lead));
                    }
                    return self.atlas.between(
                        &phase_anchor,
                        &dst,
                        eased_transition_progress((p - lead) / (1.0 - lead)),
                    );
                }

                let started_from_frontsit = matches!(
                    start_base.as_str(),
                    "frontsit" | "wake-to-stand" | "settle" | "stop-to-sit" | "stop-left-to-sit"
                ) || (start_base == "sit-to-stand"
                    && phase_from.pose.as_ref().is_some_and(|pose| pose.position == 0.0))
                    || (matches!(start_base.as_str(), "groom" | "stretch")
                    && self.behavior.departure_clip() == "frontsit");
                if started_from_frontsit
                    && matches!(land, "sleep" | "crouch" | "eat" | "play" | "roll")
                {
                    return self.sample_sit_bridge(land, false, eased_transition_progress(p));
                }

                if land == "frontsit"
                    && matches!(
                        start_base.as_str(),
                        "sleep" | "crouch" | "eat" | "play" | "roll" | "groom"
                    )
                {
                    return self.sample_sit_bridge(&start_base, true, eased_transition_progress(p));
                }

                if matches!(
                    start_base.as_str(),
                    "sleep" | "crouch" | "eat" | "play" | "roll" | "groom"
                ) && matches!(land, "sleep" | "crouch" | "eat" | "play" | "roll")
                    && start_base != land
                {
                    let u = eased_transition_progress(p);
                    if self.behavior.roll_right && (land == "roll" || start_base == "roll") {
                        let ground = if land == "roll" { start_base.as_str() } else { land };
                        if matches!(ground, "play" | "crouch")
                            && self.behavior.right_roll_bridge_available
                        {
                            return self.sample_roll_bridge(&[
                                (ground, 0, false),
                                ("sit-to-roll", 4, true),
                                ("sit-to-roll", 5, true),
                                ("sit-to-roll", 6, true),
                                ("roll", 0, true),
                            ], land != "roll", u);
                        }
                    }
                    if u < 0.5 {
                        return self.sample_sit_bridge(&start_base, true, u * 2.0);
                    }
                    return self.sample_sit_bridge(land, false, (u - 0.5) * 2.0);
                }

                self.atlas.between(&phase_from, &dst, Self::smooth(p))
            }
            Phase::Performing => {
                let fs0 = self.atlas.key_frame("frontsit", 0, false);
                if let Some((clip, frame)) = self.behavior.wind_down_frame() {
                    if self.atlas.has_clip(clip) {
                        let flip = clip == "roll" && self.behavior.roll_right;
                        return self.atlas.key_frame(clip, frame, flip);
                    }
                }
                let clip_t = (self.behavior.pose_time() - self.behavior.wind_down_secs()).max(0.0);
                if self.behavior.drinking_active {
                    if self.atlas.has_clip("drink") {
                        return self.atlas.sample_clip("drink", clip_t, false, false, false);
                    }
                    if self.atlas.has_clip("eat") {
                        return self.atlas.sample_clip("eat", clip_t, false, false, false);
                    }
                    if self.atlas.has_clip("blink") {
                        return self
                            .atlas
                            .sample_clip("blink", clip_t, false, false, false);
                    }
                    return fs0;
                }
                let Some(sa) = self.behavior.active_sitting_action else {
                    return fs0;
                };
                let clip_name = sa.clip_name();
                if !self.atlas.has_clip(clip_name) {
                    return fs0;
                }
                self.atlas
                    .sample_clip(clip_name, clip_t, false, false, false)
            }
            Phase::Rest => {
                let rest = self.behavior.rest_clip();
                if rest == "frontsit" {
                    if let Some((clip, elapsed)) = self.seated_cat_detail() {
                        return self.atlas.sample_clip(clip, elapsed, false, false, false);
                    }
                }
                if rest == "crouch" {
                    let c0 = self.atlas.key_frame("crouch", 0, false);
                    self.atlas.breathe_crouch(&c0, self.life_time)
                } else if rest == "eat" && self.has_meal_bridge() {
                    self.atlas.key_frame("eat", meal_frame(self.behavior.pose_time()), false)
                } else {
                    self.atlas
                        .sample_clip(rest, self.behavior.pose_time(), false, false,
                            rest == "roll" && self.behavior.roll_right)
                }
            }
        }
    }

    /// 触发走到水碗前低头喝水反馈（使用专用连贯 `drink` 13 帧端坐俯身舔水序列）。
    pub fn trigger_drink(&mut self) {
        let dur = (self.atlas.has_clip("drink") || self.atlas.has_clip("eat"))
            .then_some(DRINK_TOTAL_SECS);
        self.behavior.request_drink(dur);
    }

    /// 检测舞台逻辑坐标 `point` 是否靠近进宝真实可见轮廓，并区分摸头或摸背。
    pub fn near_cat(&self, point: [f64; 2]) -> (bool, bool) {
        let Some(disp) = &self.displayed else {
            return (false, false);
        };
        let [cx, cy] = self.display_position();
        let x = (point[0] - (cx - 160.0)) * 0.8;
        let y = (point[1] - (cy - 300.0)) * 0.8;
        if !(-6.0..262.0).contains(&x) || !(-6.0..262.0).contains(&y) {
            return (false, false);
        }
        let face = disp.landmark.face;
        let head = if self.behavior.edge_peek {
            true
        } else {
            ((x - face[0] as f64) / 39.0).powi(2)
                + ((y - face[1] as f64 + 5.0) / 37.0).powi(2)
                < 1.0
        };
        let near = surface_hit_256(&disp.pixels, x, y, 2);
        (near, head)
    }

    /// 推进一帧行为与触感形变，返回新增的顺毛次数。
    pub fn step_frame(
        &mut self,
        dt: f64,
        cursor_stage: Option<[f64; 2]>,
        dragging: bool,
    ) -> u32 {
        let raw_gaze_pt = self.gaze_cursor.take().or(cursor_stage);
        self.step_frame_with_gaze(dt, cursor_stage, dragging, raw_gaze_pt)
    }

    pub fn step_frame_without_cursor_gaze(
        &mut self,
        dt: f64,
        cursor_stage: Option<[f64; 2]>,
        dragging: bool,
    ) -> u32 {
        self.gaze_cursor = None;
        self.step_frame_with_gaze(dt, cursor_stage, dragging, None)
    }

    fn step_frame_with_gaze(
        &mut self,
        dt: f64,
        cursor_stage: Option<[f64; 2]>,
        dragging: bool,
        raw_gaze_pt: Option<[f64; 2]>,
    ) -> u32 {
        let dt = dt.clamp(0.0, 0.1);
        self.life_time += dt;

        let was_resting = self.accepts_hover_interaction();
        if !dragging {
            if let Some(chase) = &mut self.bag_chase {
                if !chase.advance(dt) { self.bag_chase = None; }
            } else if let Some(perch) = &mut self.window_perch {
                if !perch.advance(dt) { self.window_perch = None; }
            } else {
                self.behavior.advance(dt);
            }
        }

        // Hover feedback can decorate an idle pose, while the action timeline keeps running.
        let accepts_hover = !dragging && was_resting && self.accepts_hover_interaction();
        let local_pt = cursor_stage.unwrap_or([-1000.0, -1000.0]);
        let (near, head) = if accepts_hover && cursor_stage.is_some() {
            self.near_cat(local_pt)
        } else {
            (false, false)
        };
        self.hand_point = local_pt;
        self.hand_visible = near;

        let new_strokes = if accepts_hover {
            self.petting.update(local_pt, near, head, false, dt)
        } else {
            self.petting.clear();
            self.touch.reset();
            self.drowsy_head_lift = 0.0;
            0
        };
        let active_pet = self.petting.engaged;
        let sleeping = self.window_perch.map_or_else(|| self.behavior.phase == Phase::Rest && self.behavior.rest_clip() == "sleep", |perch| perch.sleeping());
        if sleeping && active_pet {
            self.drowsy_head_lift = (self.drowsy_head_lift + dt * 2.1).min(1.0);
        } else {
            self.drowsy_head_lift = (self.drowsy_head_lift - dt * 1.5).max(0.0);
        }

        if self.phase_serial != self.behavior.phase_serial {
            let from = self
                .displayed
                .clone()
                .unwrap_or_else(|| self.atlas.key_frame(self.behavior.rest_clip(), 0, false));
            self.phase_serial = self.behavior.phase_serial;
            self.phase_start_name = from
                .pose
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "frontsit".into());
            let mut anchor = self.anchor_for(&from);
            if SittingAction::from_clip_name(&self.phase_start_name).is_some()
                && self.atlas.has_clip(&self.phase_start_name)
            {
                let pos = from.pose.as_ref().map(|p| p.position).unwrap_or(0.0);
                let last_sa_idx = self.atlas.clips[&self.phase_start_name]
                    .frame_count()
                    .saturating_sub(1);
                let end_idx = if pos >= (last_sa_idx as f64 * 0.5) {
                    last_sa_idx
                } else {
                    0
                };
                anchor = self.atlas.key_frame(&self.phase_start_name, end_idx, false);
            }
            if matches!(self.behavior.phase, Phase::Grooming | Phase::Performing)
                && self.phase_start_name == "frontsit"
            {
                anchor = self.atlas.key_frame("frontsit", 0, false);
            }
            self.phase_from = Some(from);
            self.phase_anchor = Some(anchor);
        }

        let pose = if let Some(chase) = self.bag_chase {
            let (clip, time, bridge, left) = chase.pose(self.behavior.walk_stride_stage_px, self.behavior.walk_cycle_secs);
            if let Some(angle) = chase.slope() {
                self.atlas.wall_stride(time, angle, left)
            } else if clip == "play" {
                self.atlas.key_frame(clip, time as usize, left)
            } else if self.atlas.has_clip(clip) {
                self.atlas.sample_clip(clip, time, bridge, false, left)
            } else {
                self.atlas.key_frame("frontsit", 0, false)
            }
        } else if let Some(perch) = self.window_perch {
            if let Some(frame) = perch.rest_frame() {
                self.sample_perch_rest(frame)
            } else if let Some((clip, t, bridge)) = perch.ground_pose(self.behavior.walk_stride_stage_px, self.behavior.walk_cycle_secs) {
                if let Some(angle) = perch.bank() {
                    self.atlas.window_stride(t, angle, perch.ground_left(), perch.corner_position())
                } else if let Some(authored) = match (clip, perch.ground_left()) {
                    ("stop-to-sit", true) => Some("stop-left-to-sit"),
                    ("sit-to-stand", true) => Some("sit-to-stand-leftward"),
                    _ => None,
                }.filter(|name| self.atlas.has_clip(name)) {
                    // Authored left transitions end on the same unmirrored sitting portrait.
                    self.atlas.sample_clip(authored, t, bridge, false, false)
                } else if self.atlas.has_clip(clip) {
                    self.atlas.sample_clip(clip, t, bridge, false, perch.ground_left())
                } else if clip == "stop-to-sit" || clip == "sit-to-stand" {
                    let settling = clip == "stop-to-sit";
                    self.atlas.sample_clip("settle", t, true, !settling, perch.ground_left())
                } else {
                    self.atlas.key_frame("walk", 0, perch.ground_left())
                }
            } else {
                let (index, mirror) = perch.pose(self.petting.engaged && head);
                self.atlas.key_frame(crate::window_perch::CLIP, index, mirror)
            }
        } else {
            self.daily_pose()
        };
        self.displayed = Some(pose.clone());

        let [pose_x, pose_y] = self.display_position();
        let local_hand = [
            self.hand_point[0] - (pose_x - 160.0),
            self.hand_point[1] - (pose_y - 300.0),
        ];

        let gaze_target = if accepts_hover && !sleeping {
            raw_gaze_pt.map(|pt| {
                let mx = (pt[0] - (pose_x - 160.0)) * 0.8;
                let my = (pt[1] - (pose_y - 300.0)) * 0.8;
                let face = if self.window_perch.is_none() && self.behavior.rest_clip() == "frontsit" {
                    self.atlas.key_frame("frontsit", 0, false).landmark.face
                } else {
                    pose.landmark.face
                };
                let (cx, cy) = (f64::from(face[0]), f64::from(face[1]) - 8.0);
                [((mx - cx) / 210.0).tanh(), ((my - cy) / 170.0).tanh()]
            })
        } else {
            None
        };

        if accepts_hover {
            self.touch
                .step_dynamics(crate::touch_deform::TouchDynamicsInput {
                    active: active_pet,
                    head: self.petting.head,
                    energy: self.petting.energy,
                    local_hand,
                    gaze_target,
                    face_x_hint: pose.landmark.face[0] as f64,
                    dt,
                    sleeping,
                });
        }

        let pose_ptr = Arc::as_ptr(&pose) as usize;
        let deform_sig = self.touch.state_signature();
        let touch_was_active =
            self.touch.strength > 0.0 || active_pet || self.drowsy_head_lift > 0.005;
        if !touch_was_active
            && pose_ptr == self.last_clean_pose_ptr
            && deform_sig == self.last_deform_sig
        {
            // 姿态与视线均未变化且无抚摸形变：零拷贝跳过 256KB 像素复制与 GPU 纹理上传
        } else {
            let deformed = self.touch.render_deformed(&pose, sleeping);
            self.current_pixels.copy_from_slice(deformed);
            self.current_mask = AlphaMask128::from_rgba_256(&self.current_pixels, 92);
            self.pixels_revision = self.pixels_revision.wrapping_add(1);
            if !touch_was_active {
                self.last_clean_pose_ptr = pose_ptr;
                self.last_deform_sig = deform_sig;
            } else {
                self.last_clean_pose_ptr = 0;
                self.last_deform_sig = (i32::MIN, 0, 0, 0, 0);
            }
        }

        // 玩具球和猫使用同一动作时间线；球留在玩具工位，不跟随走路中的猫。
        if !dragging {
            let count = self.atlas.clips["play"].frame_count();
            let t = if self.behavior.phase == Phase::Rest && self.behavior.current == Activity::Play {
                Some(self.behavior.pose_time().rem_euclid(PLAY_CYCLE_SECS))
            } else {
                // 已拨出的球继续减速，换动作时不会在爪尖下立即倒退。
                self.play_ball_clock.map(|time| time + dt)
            };
            let home = self.behavior.prop_station_x(Activity::Play) + PLAY_BALL_REST_OFFSET_X;
            self.play_ball_clock = t.filter(|t| {
                count == 8 && (PLAY_CONTACT_SECS..PLAY_CONTACT_SECS + PLAY_BALL_SETTLE_SECS).contains(t)
            });
            self.ball_x = home + self.play_ball_clock.map_or(0.0, |time| play_ball_offset(time, count));
        }
        new_strokes
    }

    pub fn caption_text(&self, music_title: Option<&str>) -> String {
        if self.petting.engaged {
            let sleeping =
                self.window_perch.map_or_else(|| self.behavior.rest_clip() == "sleep" && self.behavior.phase == Phase::Rest, |perch| perch.sleeping());
            if sleeping {
                "唔，梦里蹭蹭".into()
            } else if self.petting.head {
                if self.petting.energy > 0.2 {
                    "舒服得眯眼".into()
                } else {
                    "蹭蹭你的手".into()
                }
            } else if self.petting.energy > 0.2 {
                "顺毛好舒服".into()
            } else {
                "轻轻靠着你".into()
            }
        } else {
            self.behavior.description(music_title)
        }
    }

    fn configure_motion(atlas: &Jb6Atlas, behavior: &mut Behavior) {
        let walk = &atlas.clips["walk"];
        behavior.set_walk_cycle_secs(walk.total_duration_secs());
        let authored_stride = atlas.landmarks.walk_stride_stage_px();
        behavior.walk_stride_stage_px = authored_stride.unwrap_or(super::WALK_STRIDE_STAGE_PX);
        // Custom start sequences may end at a different point in the walk cycle.
        // Use the shared pose when handing off to displacement-driven sampling.
        behavior.walk_handoff_gait_time = authored_stride
            .and_then(|_| atlas.clips.get("stand-to-walk"))
            .filter(|clip| clip.frame_count() == 8)
            .and_then(|_| {
                let target = atlas.key_frame("stand-to-walk", 7, false);
                (0..walk.frame_count())
                    .position(|index| atlas.key_frame("walk", index, false).pixels == target.pixels)
            })
            .map_or(WALK_HANDOFF_GAIT_TIME, |index| {
                let offset_ms: u32 = walk.durations_ms.iter().take(index).map(|span| (*span).max(20)).sum();
                let span_ms = walk.durations_ms.get(index).copied().unwrap_or(20).max(20);
                let next_step_ms = span_ms - 16;
                f64::from(offset_ms + next_step_ms) / 1_000.0
            });
        // The turn starts on a planted pose and ends on the first stride in the new direction.
        let walk_right = atlas.key_frame("walk", 0, false);
        let walk_left = atlas.key_frame("walk", 0, true);
        behavior.turn_walk_handoff = (walk.frame_count() == 16 || authored_stride.is_some())
            && atlas.clips.contains_key("stop-to-sit")
            && atlas.clips.get("turn-right-to-left").is_some_and(|turn| {
                turn.frame_count() == 8
                    && (atlas.key_frame("turn-right-to-left", 0, false).pixels == walk_right.pixels
                        || atlas.key_frame("turn-right-to-left", 0, false).pixels
                            == atlas.key_frame("stop-to-sit", 0, false).pixels)
                    && atlas.key_frame("turn-right-to-left", 7, false).pixels == walk_left.pixels
            })
            && atlas.clips.get("turn-left-to-right").is_none_or(|turn| {
                turn.frame_count() == 8
                    && (atlas.key_frame("turn-left-to-right", 0, false).pixels == walk_left.pixels
                        || atlas.key_frame("turn-left-to-right", 0, false).pixels
                            == atlas.key_frame("stop-to-sit", 0, true).pixels)
                    && atlas.key_frame("turn-left-to-right", 7, false).pixels == walk_right.pixels
            });
        behavior.walk_from_turn &= behavior.turn_walk_handoff;
        behavior.meal_bridge_available = atlas.clips["eat"].frame_count() == EAT_HEAD_LIFT_FRAME + 1
            && atlas.clips.get("wake-to-sit").is_some_and(|c| c.frame_count() >= 7);
        behavior.bowl_landing_available = atlas.clips.get("drink").is_some_and(|clip| clip.frame_count() == DRINK_DURATIONS_MS.len())
            && atlas.clips["eat"].frame_count() == EAT_HEAD_LIFT_FRAME + 1
            && STAND_TO_SIT_START.iter().chain(WATER_LANDING_END).chain(FOOD_LANDING_END)
                .chain(LEFT_SEATED_RECENTER)
                .all(|&(clip, index, _)| atlas.clips.get(clip).is_some_and(|c| c.frame_count() > index))
            && atlas.key_frame("sit-to-stand", 0, false).pixels == atlas.key_frame("drink", 0, false).pixels;
        behavior.right_roll_bridge_available = atlas.clips.get("sit-to-roll")
            .is_some_and(|clip| clip.frame_count() == 8
                && atlas.key_frame("sit-to-roll", 7, false).pixels == atlas.key_frame("roll", 0, false).pixels);
        behavior.floor_links_available = behavior.right_roll_bridge_available
            && SIT_CROUCH_KEYS.iter().chain(SIT_ROLL_LEFT_KEYS)
                .chain(SIT_ROLL_RIGHT_KEYS).chain(CROUCH_ROLL_RIGHT_KEYS)
                .chain(CROUCH_ROLL_LEFT_KEYS)
                .all(|&(clip, index, _)| atlas.clips.get(clip).is_some_and(|c| c.frame_count() > index))
            && atlas.key_frame("sit-to-roll", 0, false).pixels == atlas.key_frame("frontsit", 0, false).pixels;
        if !behavior.floor_links_available {
            behavior.floor_transition = None;
        }
        behavior.seated_handoffs_available = STAND_TO_SIT_START.iter()
            .chain(SEATED_LANDING_END)
            .chain(LEFT_SEATED_RECENTER)
            .all(|&(clip, index, _)| atlas.clips.get(clip).is_some_and(|c| c.frame_count() > index))
            && atlas.key_frame("sit-to-stand", 0, false).pixels == atlas.key_frame("frontsit", 0, false).pixels;
    }

    /// 热重载 `.petpack` 动作与道具图集（保留当前舞台位置与日常状态）。
    pub fn reload_atlas(&mut self, atlas: Jb6Atlas) {
        self.window_perch = None;
        self.bag_chase = None;
        Self::configure_motion(&atlas, &mut self.behavior);
        self.atlas = atlas;
        self.displayed = None;
        self.phase_from = None;
        self.phase_anchor = None;
        self.phase_serial = 0;
        self.drowsy_head_lift = 0.0;
        self.last_clean_pose_ptr = 0;
        self.last_deform_sig = (i32::MIN, 0, 0, 0, 0);
        self.touch.reset();
        self.touch.set_frontal_landmark(self.atlas.key_frame("frontsit", 0, false).landmark.clone());
        let _ = self.step_frame(0.016, None, false);
    }
}
