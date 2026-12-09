//! 伸展理毛手势、静息顺毛抚摸、悬停不打断、视线追踪与紧致视口严格悬停测试。

#[allow(unused_imports)]
use crate::common::*;

use super::{opaque_stage_point, verify_hover_to_bowls};

#[test]
fn stretch_and_groom_gestures_from_all_activities() {
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(77, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    let mut max_gesture_diff = 0.0f64;
    let mut max_gesture_walk_diff = 0.0f64;
    let mut max_gesture_label = String::new();
    let mut max_gesture_semi = 0usize;

    // 从全部日常活动触发伸懒腰，检查准备、起身和伸展的顺序与连续性。
    for start_act in Activity::ALL {
        stage.behavior.request(start_act);
        for _ in 0..6000 {
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == start_act {
                break;
            }
            stage.step_frame(1.0 / 60.0, None, false);
        }
        assert_eq!(stage.behavior.current, start_act);

        let before_stretches = stage.behavior.stretch_count;
        let before_grooms = stage.behavior.groom_count;
        stage.behavior.request_gesture(true);

        let mut saw_stretching = false;
        for _ in 0..6000 {
            let prev_px = stage.current_pixels.clone();
            let prev_phase = stage.behavior.phase;
            stage.step_frame(1.0 / 60.0, None, false);
            let d = pixel_diff(&prev_px, &stage.current_pixels);
            if prev_phase == Phase::Walking && stage.behavior.phase == Phase::Walking {
                max_gesture_walk_diff = max_gesture_walk_diff.max(d);
            } else if d > max_gesture_diff {
                max_gesture_diff = d;
                max_gesture_label = format!(
                    "Stretch({start_act:?}): {:?}->{:?} p={:.3}",
                    prev_phase,
                    stage.behavior.phase,
                    stage.behavior.progress()
                );
            }
            let semi = stage
                .current_pixels
                .as_chunks::<4>().0.iter()
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            max_gesture_semi = max_gesture_semi.max(semi);

            if stage.behavior.phase == Phase::Stretching {
                saw_stretching = true;
            }
            if saw_stretching && stage.behavior.phase == Phase::Rest {
                break;
            }
        }
        assert!(saw_stretching, "从 {start_act:?} 点击伸懒腰应确实执行 Stretching 阶段");
        assert_eq!(stage.behavior.stretch_count, before_stretches + 1);
        assert_eq!(
            stage.behavior.groom_count, before_grooms,
            "从 {start_act:?} 主动点击伸懒腰不应先被随机舔毛拖延 15 秒"
        );
    }

    // 从全部 8 种日常活动（含窝睡、地上睡唤醒后自动理毛）触发「舔爪洗脸」
    for act in Activity::ALL {
        stage.behavior.request(act);
        for _ in 0..6000 {
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == act {
                break;
            }
            stage.step_frame(1.0 / 60.0, None, false);
        }
        let g0 = stage.behavior.groom_count;
        stage.behavior.request_gesture(false);
        let mut saw_groom = stage.behavior.phase == Phase::Grooming;
        let mut saw_unnecessary_stand = false;
        for _ in 0..8000 {
            let prev_px = stage.current_pixels.clone();
            let prev_phase = stage.behavior.phase;
            stage.step_frame(1.0 / 60.0, None, false);
            let d = pixel_diff(&prev_px, &stage.current_pixels);
            if prev_phase == Phase::Walking && stage.behavior.phase == Phase::Walking {
                max_gesture_walk_diff = max_gesture_walk_diff.max(d);
            } else if d > max_gesture_diff {
                max_gesture_diff = d;
                max_gesture_label = format!(
                    "Groom({act:?}): {:?}->{:?} p={:.3}",
                    prev_phase,
                    stage.behavior.phase,
                    stage.behavior.progress()
                );
            }
            let semi = stage
                .current_pixels
                .as_chunks::<4>().0.iter()
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            max_gesture_semi = max_gesture_semi.max(semi);

            if stage.behavior.phase == Phase::Grooming {
                saw_groom = true;
            }
            if act == Activity::FrontSit
                && matches!(stage.behavior.phase, Phase::Rising | Phase::Standing)
            {
                saw_unnecessary_stand = true;
            }
            if saw_groom && stage.behavior.phase == Phase::Rest {
                break;
            }
        }
        assert!(saw_groom, "从 {act:?} 触发舔爪洗脸应确实执行 Grooming");
        assert!(
            !saw_unnecessary_stand,
            "端坐(FrontSit)原地理毛结束后应直接平滑回到端坐，不应再站起来再蹲下"
        );
        assert_eq!(stage.behavior.groom_count, g0 + 1);
    }

    // 验证精简模式原地切换地面姿态（Eat -> Play -> Roll -> Crouch -> Eat）不发生无意义站起蹲下跳动
    stage.behavior.set_compact_mode(true);
    stage.behavior.request(Activity::Eat);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Eat) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    for next_floor in [Activity::Play, Activity::Roll, Activity::Crouch, Activity::Eat] {
        stage.behavior.request(next_floor);
        for _ in 0..1200 {
            stage.step_frame(1.0 / 60.0, None, false);
            assert!(
                !matches!(stage.behavior.phase, Phase::Rising | Phase::Standing),
                "原地地面姿态切换 (-> {next_floor:?}) 不应无故站立再趴下"
            );
            let semi = stage
                .current_pixels
                .as_chunks::<4>().0.iter()
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            assert!(
                semi <= 1450,
                "原地地面姿态切换 (-> {next_floor:?}) 不应产生半透明混合幻影: semi={semi}"
            );
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == next_floor {
                break;
            }
        }
        assert_eq!(stage.behavior.current, next_floor);
    }
    stage.behavior.set_compact_mode(false);

    // 验证静息态单次眨眼/干饭/拨球/翻肚皮完整周期逐帧连续，且在动态帧窗口直通 Duration::ZERO 60Hz/165Hz 满帧刷新
    let mut max_rest_clip_diff = 0.0f64;
    for (act, cycle_secs) in [
        (Activity::FrontSit, 25),
        (Activity::Eat, 37),
        (Activity::Play, 39),
        (Activity::Roll, 37),
    ] {
        stage.behavior.request(act);
        while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == act) {
            stage.step_frame(1.0 / 60.0, None, false);
        }
        let mut saw_zero_repaint = false;
        let mut saw_idle_repaint = false;
        for _ in 0..(cycle_secs * 60) {
            let prev_px = stage.current_pixels.clone();
            stage.step_frame(1.0 / 60.0, None, false);
            let d = pixel_diff(&prev_px, &stage.current_pixels);
            max_rest_clip_diff = max_rest_clip_diff.max(d);
            let interval = recommended_repaint_interval(&stage, false, false, Pomodoro::Idle, false);
            if d > 1e-4 {
                assert_eq!(
                    interval,
                    Duration::ZERO,
                    "{act:?} 静息动态帧播放期间必须直通高刷重绘，不应降为 5.5fps 卡顿跳帧 (t={:.2})",
                    stage.behavior.pose_time()
                );
            }
            if interval == Duration::ZERO {
                saw_zero_repaint = true;
            } else if interval == Duration::from_millis(180) {
                saw_idle_repaint = true;
            }
        }
        assert!(
            saw_zero_repaint && saw_idle_repaint,
            "{act:?} 静息周期应精准兼顾动态满帧与静态省电"
        );
    }

    println!(
        "[Gesture & Rest Continuity] max_gesture_non_walk_diff={max_gesture_diff:.4}/255 ({max_gesture_label}), max_gesture_walk_diff={max_gesture_walk_diff:.4}/255, max_gesture_semi={max_gesture_semi}, max_rest_clip_diff={max_rest_clip_diff:.4}/255"
    );
    assert!(
        max_gesture_semi <= 1450,
        "伸懒腰或理毛原动图逐帧播放不应出现半透明双头/重影幻影: max_semi={max_gesture_semi}"
    );
}

#[test]
fn tactile_petting_while_resting_remains_smooth() {
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(47, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);
    let mut baseline_behavior = Behavior::new(47, Personality::Gentle);
    baseline_behavior.automatic = false;
    let mut baseline = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), baseline_behavior);
    let mut natural_before = baseline.current_pixels.clone();
    let mut natural_delta = |baseline: &mut StageEvaluator| {
        natural_before.copy_from_slice(baseline.current_pixels.as_slice());
        baseline.step_frame(1.0 / 60.0, None, false);
        pixel_diff(&natural_before, &baseline.current_pixels)
    };

    // 对照自然睡姿和端坐画格，测量顺毛额外引入的像素变化。
    let mut max_release_jump = 0.0f64;
    let mut max_decay_step_diff = 0.0f64;
    for state in [Activity::BedSleep, Activity::FrontSit] {
        stage.behavior.request(state);
        baseline.behavior.request(state);
        for _ in 0..6000 {
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == state {
                break;
            }
            stage.step_frame(1.0 / 60.0, None, false);
            baseline.step_frame(1.0 / 60.0, None, false);
        }
        let key_idx = 0;
        let face = stage.atlas.clips[state.rest_clip()].frames[key_idx].landmark.face;
        let head_center = [
            stage.behavior.x - 160.0 + face[0] as f64 * 1.25,
            stage.behavior.y - 300.0 + (face[1] as f64 - 12.0) * 1.25,
        ];
        let (near, is_head) = stage.near_cat(head_center);
        assert!(near && is_head, "{state:?} 额头命中失败");

        let before_px = stage.current_pixels.clone();
        let mut total_strokes = 0u32;
        for i in 0..360 {
            let hand = [
                head_center[0] + 8.0 * (i as f64 / 60.0 * 3.0).sin(),
                head_center[1],
            ];
            let prev_px = stage.current_pixels.clone();
            total_strokes += stage.step_frame(1.0 / 60.0, Some(hand), false);
            let step_d = pixel_diff(&prev_px, &stage.current_pixels);
            let extra_delta = step_d - natural_delta(&mut baseline);
            assert!(extra_delta < 0.35, "{state:?} 摸头额外跳变: {extra_delta:.4}");
        }
        assert!(stage.petting.engaged && total_strokes >= 2, "{state:?} 未识别到顺毛次数");
        assert!(
            stage.touch.strength > 0.99 && pixel_diff(&before_px, &stage.current_pixels) > 0.03,
            "{state:?} 抚摸形变无可见反馈"
        );

        // 搜索真实可见的后背非头部像素并平移过去
        let mut back_pt = None;
        'search: for yy in (125..225).step_by(5) {
            for xx in (35..225).step_by(5) {
                let cand = [
                    stage.behavior.x - 160.0 + xx as f64 * 1.25,
                    stage.behavior.y - 300.0 + yy as f64 * 1.25,
                ];
                let (n, h) = stage.near_cat(cand);
                if n && !h {
                    back_pt = Some(cand);
                    break 'search;
                }
            }
        }
        let back_pt = back_pt.expect("应找到有效后背触感区");
        for _ in 0..180 {
            let prev_px = stage.current_pixels.clone();
            stage.step_frame(1.0 / 60.0, Some(back_pt), false);
            let step_d = pixel_diff(&prev_px, &stage.current_pixels);
            let extra_delta = step_d - natural_delta(&mut baseline);
            assert!(extra_delta < 0.35, "{state:?} 摸头切摸背额外跳变: {extra_delta:.4}");
        }
        assert!(stage.petting.engaged && !stage.petting.head, "{state:?} 摸头切摸背失败");

        // 移开鼠标，验证释放首帧与 0.32s Petting::clear() 边界均无跳变，且平滑完全回弹
        let end_touch_px = stage.current_pixels.clone();
        stage.step_frame(1.0 / 60.0, None, false);
        let release_jump =
            pixel_diff(&end_touch_px, &stage.current_pixels) - natural_delta(&mut baseline);
        max_release_jump = max_release_jump.max(release_jump);
        assert!(
            release_jump < 0.15,
            "{state:?} 松开顺毛瞬间姿态跳变过大: {release_jump:.4}"
        );
        for _ in 0..360 {
            let prev_px = stage.current_pixels.clone();
            let was_busy = stage.touch_busy();
            stage.step_frame(1.0 / 60.0, None, false);
            let idle_delta = natural_delta(&mut baseline);
            if was_busy {
                let d = pixel_diff(&prev_px, &stage.current_pixels) - idle_delta;
                max_decay_step_diff = max_decay_step_diff.max(d);
                assert!(
                    d < 0.25,
                    "{state:?} 顺毛回弹衰减中出现单帧跳变: {d:.4}"
                );
            }
        }
        assert!(!stage.touch_busy(), "{state:?} 顺毛结束后未平滑回归日常");
    }
    println!(
        "[Petting Continuity] max_release_jump={max_release_jump:.4}/255, max_decay_step_diff={max_decay_step_diff:.4}/255"
    );

}

#[test]
fn hovering_does_not_interrupt_actions_or_props() {
    const STEP: f64 = 1.0 / 30.0;

    let new_stage = || {
        let mut behavior = Behavior::new(47, Personality::Gentle);
        behavior.automatic = false;
        StageEvaluator::new(Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap(), behavior)
    };
    let mut hovered = new_stage();
    let mut baseline = new_stage();
    let mut clips = HashSet::new();
    let mut ball_moved = false;
    let mut walked = [false; 2];

    let mut compare = |hovered: &mut StageEvaluator, baseline: &mut StageEvaluator,
                       label: &str, frames: usize| {
        let mut fixed_pointer = None;
        for frame in 0..frames {
            let cursor = match frame % 150 {
                0..=89 => {
                    let point = opaque_stage_point(hovered);
                    fixed_pointer = Some(point);
                    Some(point)
                }
                90..=119 => fixed_pointer,
                _ => None,
            };
            let strokes = hovered.step_frame(STEP, cursor, false);
            baseline.step_frame(STEP, None, false);

            let actual = &hovered.behavior;
            let expected = &baseline.behavior;
            assert_eq!(actual.phase, expected.phase, "{label} 第 {frame} 帧的阶段不同");
            assert_eq!(actual.current, expected.current, "{label} 被悬停打断");
            assert!((actual.pose_time() - expected.pose_time()).abs() < 1e-9,
                "{label} 第 {frame} 帧动作计时不同");
            assert!((actual.x - expected.x).abs() < 1e-9 &&
                (actual.gait_time - expected.gait_time).abs() < 1e-9,
                "{label} 第 {frame} 帧位置或步态不同");
            assert!((hovered.ball_x - baseline.ball_x).abs() < 1e-9,
                "{label} 第 {frame} 帧毛线球计时不同");

            let actual_clip = hovered.current_clip_tag();
            let finished_meal = actual.current == Activity::Eat
                && !hovered.rest_clip_animating()
                && actual_clip.as_ref().is_some_and(|(clip, index)| clip == "eat" && *index == 7);
            let active = actual.phase != Phase::Rest
                || matches!(actual.current, Activity::Play | Activity::Roll)
                || (actual.current == Activity::Eat && !finished_meal);
            if active {
                assert_eq!(actual_clip, baseline.current_clip_tag(), "{label} 动作画格不同");
                assert!(hovered.current_pixels == baseline.current_pixels,
                    "{label} 第 {frame} 帧动作画面被鼠标改变");
                assert!(!hovered.touch_busy() && !hovered.hand_visible && strokes == 0,
                    "{label} 播放中触发了抚摸");
                if let Some((clip, _)) = actual_clip {
                    clips.insert(clip.strip_suffix("-left").unwrap_or(&clip).to_owned());
                }
                if actual.phase == Phase::Walking {
                    walked[usize::from(actual.facing_left)] = true;
                }
                ball_moved |= hovered.play_ball_in_motion();
            }
        }
    };

    // Start an action while the pointer is already petting the idle cat.
    compare(&mut hovered, &mut baseline, "端坐", 12);
    assert!(hovered.petting.engaged);
    for activity in [
        Activity::Stroll, Activity::Eat, Activity::Drink, Activity::Play,
        Activity::Roll, Activity::Crouch, Activity::GroundSleep,
    ] {
        for stage in [&mut hovered, &mut baseline] {
            if activity == Activity::Drink {
                stage.trigger_drink();
            } else {
                stage.behavior.request(activity);
            }
        }
        compare(&mut hovered, &mut baseline, activity.short_label(), 720);
    }
    for stage in [&mut hovered, &mut baseline] {
        stage.behavior.request_wake_stroll_showcase();
    }
    compare(&mut hovered, &mut baseline, "睡醒散步", 720);

    for stretch in [true, false] {
        for stage in [&mut hovered, &mut baseline] {
            stage.behavior.request_gesture(stretch);
        }
        let name = if stretch { "伸懒腰" } else { "洗脸" };
        compare(&mut hovered, &mut baseline, name, 360);
    }
    for action in SittingAction::ALL {
        for stage in [&mut hovered, &mut baseline] {
            stage.behavior.request_sitting_action(action);
        }
        compare(&mut hovered, &mut baseline, action.short_label(), 240);
    }

    for name in [
        "walk", "eat", "drink", "play", "roll", "groom", "stretch", "wake-to-sit",
        "pet-head", "blink", "head-tilt", "raise-paw",
    ] {
        assert!(clips.contains(name), "未覆盖动作 {name}: {clips:?}");
    }
    assert!(walked.into_iter().all(|direction| direction), "未覆盖双向步行");
    assert!(ball_moved, "未覆盖毛线球被拨动");
}

#[test]
fn continuous_hover_through_turn_and_bowls_allows_petting_at_rest() {
    verify_hover_to_bowls(&AssetPaths::discover().unwrap());
}

#[test]
fn single_action_pause_and_mouse_gaze_head_eye_tracking() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{PeekTransform, COMPACT_STAGE_H, COMPACT_STAGE_W};

    // 1. 验证「一次只做一个动作 + 做完必有安静停顿」状态机不变量（零动作串联、单段散步、每动作后 >=25s 静息停顿）
    for p in [Personality::Playful, Personality::Gentle] {
        let mut b = Behavior::new(20261114, p);
        b.automatic = true;
        let mut in_action = b.phase != Phase::Rest;
        let mut ep_walks = 0u32;
        let mut ep_stretches = 0u32;
        let mut ep_grooms = 0u32;
        let mut prev_legs = b.stroll_legs;
        let mut prev_stretches = b.stretch_count;
        let mut prev_grooms = b.groom_count;
        let mut saw_walk_phase = false;
        let mut rest_secs = 0.0f64;
        let mut min_rest_pause = f64::INFINITY;
        let mut completed_episodes = 0u32;

        for _ in 0..(28_800 * 10) {
            let dt = 0.1;
            let was_rest = b.phase == Phase::Rest;
            if was_rest {
                rest_secs += dt;
            }
            b.advance(dt);
            if was_rest && b.phase != Phase::Rest {
                if completed_episodes > 0 {
                    min_rest_pause = min_rest_pause.min(rest_secs);
                }
                rest_secs = 0.0;
                in_action = true;
                ep_walks = 0;
                ep_stretches = 0;
                ep_grooms = 0;
                saw_walk_phase = false;
            }
            if in_action {
                if b.phase == Phase::Walking && !saw_walk_phase {
                    saw_walk_phase = true;
                    ep_walks += 1;
                } else if b.phase != Phase::Walking {
                    saw_walk_phase = false;
                }
                if b.stroll_legs > prev_legs {
                    prev_legs = b.stroll_legs;
                }
                if b.stretch_count > prev_stretches {
                    ep_stretches += b.stretch_count - prev_stretches;
                    prev_stretches = b.stretch_count;
                }
                if b.groom_count > prev_grooms {
                    ep_grooms += b.groom_count - prev_grooms;
                    prev_grooms = b.groom_count;
                }
                if b.phase == Phase::Rest {
                    assert!(
                        ep_walks <= 2,
                        "{p:?} 单次连贯行为故事不应超过两段位移（如走到水碗喝水再离开）: ep_walks={ep_walks}"
                    );
                    assert!(
                        ep_stretches <= 1 && ep_grooms <= 1,
                        "{p:?} 单次行为故事内伸懒腰或舔毛不应重复触发"
                    );
                    assert!(
                        ep_walks + ep_stretches + ep_grooms <= 3,
                        "{p:?} 单次连贯故事步数应受控收敛: walks={ep_walks}, stretches={ep_stretches}, grooms={ep_grooms}"
                    );
                    in_action = false;
                    completed_episodes += 1;
                }
            }
        }
        println!(
            "[CoherentChains {p:?}] episodes={completed_episodes}, chained={}, min_rest_pause={min_rest_pause:.1}s, stretches={}, grooms={}",
            b.chained_episodes, b.stretch_count, b.groom_count
        );
        assert!(completed_episodes >= 40);
        assert!(
            b.chained_episodes >= 8,
            "{p:?} 应自然组合出多轮连贯行为故事（睡醒散步/喝水离开/饭后舔毛/困倦哈欠），实际 {}",
            b.chained_episodes
        );
        assert!(
            min_rest_pause >= 25.0,
            "{p:?} 做完动作后的停顿时间过短: min_rest_pause={min_rest_pause:.2}s"
        );
    }

    // 2. 验证静息片段内「一次只做一个微动作 + >=20s 纯静止停顿」（消除重复双吃/双拨球/双翻滚与左右乱甩头）
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    for (clip_name, period, min_still_secs) in [
        ("frontsit", 24.0f64, 21.0f64),
        ("eat", 36.0, 29.0),
        ("play", 38.0, 32.0),
        ("roll", 36.0, 27.5),
    ] {
        let clip = &atlas.clips[clip_name];
        let base_pos = 0.0;
        let mut active_runs = 0usize;
        let mut in_run = false;
        let mut still_steps = 0usize;
        let total_steps = (period * 20.0) as usize;
        for s in 0..total_steps {
            let t = s as f64 * 0.05;
            let (ia, ib, mix) = clip.sample(t, false, false);
            let pos = ia as f64 + (ib as f64 - ia as f64) * mix;
            let moving = (pos - base_pos).abs() > 1e-4;
            if moving {
                if !in_run {
                    active_runs += 1;
                    in_run = true;
                }
            } else {
                in_run = false;
                still_steps += 1;
            }
        }
        let still_secs = still_steps as f64 * 0.05;
        assert_eq!(
            active_runs, 1,
            "{clip_name} 每个周期应严格只执行 1 次动作，实际 {active_runs} 次"
        );
        assert!(
            still_secs >= min_still_secs,
            "{clip_name} 动作后的安静停顿不足: still_secs={still_secs:.1}s < {min_still_secs:.1}s"
        );
    }

    // 3. 验证 2.5D 跟随鼠标摇头与眼珠转动（眼神先导、左右/上下对称响应、脚掌零漂移、静止后 0% CPU 保持并在 >4.6s 后柔和归中）
    let mut b = Behavior::new(47, Personality::Gentle);
    b.automatic = false;
    b.request(Activity::FrontSit);
    let mut stage = StageEvaluator::new(atlas, b);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    let neutral_px = stage.current_pixels.clone();
    let cx = stage.behavior.x;
    let cy = stage.behavior.y - 150.0;

    // 首帧阶跃向右看：验证蓝宝石眼珠角速度明显快于头部歪转（eye-lead）
    let far_right = [cx + 340.0, cy - 20.0];
    stage.step_frame(1.0 / 60.0, Some(far_right), false);
    assert!(
        stage.touch.eye_gaze[0] > stage.touch.head_gaze[0] * 1.6 && stage.touch.head_gaze[0] > 0.0,
        "眼神应先于猫头快速转向光标: eye={:.4}, head={:.4}",
        stage.touch.eye_gaze[0],
        stage.touch.head_gaze[0]
    );
    assert!(
        !stage.petting.engaged,
        "远处移动鼠标仅触发眼神歪头跟随，绝不能误触发顺毛"
    );
    assert_eq!(
        recommended_repaint_interval(&stage, false, false, Pomodoro::Idle, false),
        Duration::ZERO,
        "眼神/头部追随运动期间应直通 60Hz/165Hz 满帧刷新"
    );

    let mut max_gaze_step_diff = 0.0f64;
    let mut max_gaze_semi = 0usize;
    let mut sample_dir = |stage: &mut StageEvaluator, target: [f64; 2]| -> Box<[u8; FRAME_BYTES]> {
        for _ in 0..75 {
            let prev = stage.current_pixels.clone();
            stage.step_frame(1.0 / 60.0, Some(target), false);
            max_gaze_step_diff = max_gaze_step_diff.max(pixel_diff(&prev, &stage.current_pixels));
            let semi = stage
                .current_pixels
                .as_chunks::<4>().0.iter()
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            max_gaze_semi = max_gaze_semi.max(semi);
        }
        stage.current_pixels.clone()
    };

    let px_right = sample_dir(&mut stage, [cx + 340.0, cy]);
    let px_left = sample_dir(&mut stage, [cx - 340.0, cy]);
    let px_up = sample_dir(&mut stage, [cx, cy - 260.0]);
    let px_down = sample_dir(&mut stage, [cx, cy + 190.0]);

    // 环绕进宝 360° 连续画圈移动鼠标，验证全程丝滑零撕裂且地面肉垫 (y >= 239) 绝对不动
    for i in 0..180 {
        let ang = (i as f64 / 180.0) * std::f64::consts::TAU;
        let pt = [cx + 300.0 * ang.cos(), cy + 200.0 * ang.sin()];
        let prev = stage.current_pixels.clone();
        stage.step_frame(1.0 / 60.0, Some(pt), false);
        max_gaze_step_diff = max_gaze_step_diff.max(pixel_diff(&prev, &stage.current_pixels));
        for y in 239..256 {
            let row = y * 256 * 4;
            assert_eq!(
                &stage.current_pixels[row..row + 256 * 4],
                &neutral_px[row..row + 256 * 4],
                "摇头转动眼睛时脚掌接地行 y={y} 必须 100% 稳固零漂移"
            );
        }
    }

    let lr_diff = pixel_diff(&px_left, &px_right);
    let ud_diff = pixel_diff(&px_up, &px_down);
    println!(
        "[MouseGaze 2.5D] lr_diff={lr_diff:.4}/255, ud_diff={ud_diff:.4}/255, max_step_diff={max_gaze_step_diff:.4}/255, max_semi={max_gaze_semi}"
    );
    assert!(lr_diff > 0.15, "左右摇头与眼珠转动响应幅度不足: {lr_diff:.4}");
    assert!(ud_diff > 0.06, "上下抬头低头与视线响应幅度不足: {ud_diff:.4}");
    assert!(
        max_gaze_step_diff < 0.30,
        "鼠标快速环绕时出现单帧跳变: {max_gaze_step_diff:.4}/255"
    );
    assert!(
        max_gaze_semi <= 1450,
        "摇头或眼珠转动产生半透明模糊残影: max_semi={max_gaze_semi}"
    );

    // 鼠标停住不动：约 1.8s 二阶临界阻尼收敛后应立即退出高刷 (gaze_busy == false) 且零拷贝复用像素；继续静止 >4.8s 后柔和收回目光归零
    let hold_pt = [cx + 280.0, cy - 90.0];
    for _ in 0..115 {
        stage.step_frame(1.0 / 60.0, Some(hold_pt), false);
    }
    assert!(
        !stage.gaze_busy(),
        "鼠标静止收敛后 gaze_busy 应降为 false 以回归低功耗休眠"
    );
    let rev_settled = stage.pixels_revision;
    stage.step_frame(1.0 / 60.0, Some(hold_pt), false);
    assert_eq!(
        stage.pixels_revision, rev_settled,
        "注视保持静止期间应 100% 命中状态签名缓存，零像素重算与零纹理上传"
    );
    for _ in 0..280 {
        let prev = stage.current_pixels.clone();
        stage.step_frame(1.0 / 60.0, Some(hold_pt), false);
        assert!(pixel_diff(&prev, &stage.current_pixels) < 0.12);
    }
    assert!(
        !stage.touch.has_visual_offset() && pixel_diff(&neutral_px, &stage.current_pixels) < 1e-6,
        "鼠标长时间静止后进宝应柔和收回目光回到端坐原姿"
    );

    // 4. 验证贴边探头 (EdgeDock) 下屏幕远端鼠标同样能驱动探出的小脑袋歪头与眼珠跟随，且不误触发跨屏顺毛
    stage.behavior.set_edge_peek(true);
    let tf = PeekTransform::new(
        EdgeDock::Right,
        COMPACT_STAGE_W,
        COMPACT_STAGE_H,
        Some(268.0),
        0.0,
        0.0,
    );
    let remote_gaze = tf.window_to_stage(-620.0, 80.0, stage.behavior.x, stage.behavior.y);
    for _ in 0..45 {
        stage.gaze_cursor = Some(remote_gaze);
        stage.step_frame(1.0 / 60.0, None, false);
    }
    assert!(
        stage.touch.has_visual_offset() && !stage.petting.engaged,
        "贴边探头时在屏幕远端移动鼠标应驱动探头眼神跟随且不误触发顺毛"
    );
}

#[test]
fn tight_viewport_edge_sitting_walking_translation_and_strict_hover() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{
        classify_drag_edge_preview, reanchor_after_desktop_drag, resolve_desktop_placement,
        DragEdgePreview, StageViewport, COMPACT_STAGE_H, COMPACT_STAGE_W, PEEK_TIGHT_H,
        PEEK_TIGHT_W, WORLD_GROUND_Y,
    };

    let wa = (0i32, 0i32, 1920i32, 1040i32);
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-tight-vp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. 紧致外框物理面积验证：65% 缩放下桌面常态窗 <= 210x225 px（较旧版 585x306 px 缩小 > 73%），贴边探头收窄为 336x264 pt
    let ppp_65 = 0.65f32;
    let vp_65 = StageViewport::for_desktop(340.0, false, 0.65, false);
    let w65_px = (vp_65.width * ppp_65).round() as i32;
    let h65_px = (vp_65.height * ppp_65).round() as i32;
    assert!(
        w65_px <= 210 && h65_px <= 225,
        "65% 缩放常态紧致窗口仍过大: {w65_px}x{h65_px} px (期望 <= 210x225)"
    );
    let area_ratio = (w65_px * h65_px) as f32 / (585.0 * 306.0);
    assert!(
        area_ratio < 0.28,
        "紧致视口面积缩减幅度不足: ratio={area_ratio:.3} ({w65_px}x{h65_px})"
    );
    let peek_tight = StageViewport::for_peek(false);
    assert_eq!((peek_tight.width, peek_tight.height), (PEEK_TIGHT_W, PEEK_TIGHT_H));
    let peek_drawer = StageViewport::for_peek(true);
    assert_eq!((peek_drawer.width, peek_drawer.height), (COMPACT_STAGE_W, COMPACT_STAGE_H));

    // 2. 允许紧靠屏幕四边/四角端坐 + 防误吸贴边探头 + 左右靠边向屏幕内侧重构散步走廊
    let right_dock = classify_drag_edge_preview((1917, 500), wa, 1.0, None, true);
    let right_near_no_dock = classify_drag_edge_preview((1860, 500), wa, 1.0, None, true);
    let left_near_no_dock = classify_drag_edge_preview((60, 500), wa, 1.0, None, true);
    let bot_near_no_dock = classify_drag_edge_preview((960, 998), wa, 1.0, None, true);
    assert_eq!(right_dock, Some(DragEdgePreview::Dock(EdgeDock::Right)));
    assert_eq!(right_near_no_dock, None, "距右边 60px 端坐不应误吸成贴边探头");
    assert_eq!(left_near_no_dock, None, "距左边 60px 端坐不应误吸成贴边探头");
    assert_eq!(bot_near_no_dock, None, "距底边 42px 端坐不应误吸成贴边探头");

    // 抓着进宝紧贴工作区左上角与右下角松手，验证毛发边距 <= 6px 且自由散步基准横向内移到安全边界 [140 / 660]
    let corner_vp = StageViewport::for_desktop(340.0, false, 1.0, false);
    let top_left_hwnd = (-80, -80);
    let (tl_origin, tl_reloc) =
        reanchor_after_desktop_drag(top_left_hwnd, corner_vp, 340.0, false, true, 1.0, wa);
    assert_eq!(tl_reloc, Some(140.0), "紧贴左缘落座应把散步基准对齐到走廊左端 140.0");
    let tl_bx = tl_reloc.unwrap_or(340.0) as f32;
    let (_, tl_vp, (tl_wx, tl_wy, tl_ww, tl_wh)) =
        resolve_desktop_placement(Some(tl_origin), tl_bx, false, 1.0, false, 1.0, wa);
    assert!(
        tl_wx >= wa.0 && tl_wy >= wa.1 && tl_wx + tl_ww <= wa.2 && tl_wy + tl_wh <= wa.3,
        "左上角极限端坐窗口越出工作区"
    );
    let tl_fur_left = tl_origin[0] + (tl_bx - 90.0);
    let tl_fur_top = tl_origin[1] + (WORLD_GROUND_Y - 204.0);
    assert!(
        (tl_fur_left - wa.0 as f32).abs() <= 6.0 && (tl_fur_top - wa.1 as f32).abs() <= 6.0,
        "左上角未能紧贴屏幕边框端坐: fur_left={tl_fur_left}, fur_top={tl_fur_top}"
    );

    let bot_right_hwnd = (wa.2 - 120, wa.3 - 120);
    let (br_origin, br_reloc) =
        reanchor_after_desktop_drag(bot_right_hwnd, corner_vp, 340.0, false, true, 1.0, wa);
    assert_eq!(br_reloc, Some(660.0), "紧贴右缘落座应把散步基准对齐到走廊右端 660.0");
    let br_bx = br_reloc.unwrap_or(340.0) as f32;
    let (_, br_vp, (br_wx, br_wy, br_ww, br_wh)) =
        resolve_desktop_placement(Some(br_origin), br_bx, false, 1.0, false, 1.0, wa);
    assert!(
        br_wx >= wa.0 && br_wy >= wa.1 && br_wx + br_ww <= wa.2 && br_wy + br_wh <= wa.3,
        "右下角极限端坐窗口越出工作区"
    );
    let br_fur_right = br_origin[0] + (br_bx + 90.0);
    let br_fur_bot = br_origin[1] + (WORLD_GROUND_Y + 6.0);
    assert!(
        (wa.2 as f32 - br_fur_right).abs() <= 6.0 && (wa.3 as f32 - br_fur_bot).abs() <= 6.0,
        "右下角未能紧贴屏幕边框端坐: fur_right={br_fur_right}, fur_bot={br_fur_bot}"
    );

    // 3. 散步窗口平滑平移（宽高恒定）+ 展开/收起抽屉猫咪屏幕物理坐标 0.00 px 零跳变
    let mid_origin = [700.0f32, 300.0f32];
    let mut prev_hwnd_x = None;
    let mut fixed_size = None;
    for step in 0..=38 {
        let bx = 200.0 + step as f32 * 10.0;
        let (_, vp, (hx, hy, hw, hh)) =
            resolve_desktop_placement(Some(mid_origin), bx, false, 0.65, false, ppp_65, wa);
        if let Some(sz) = fixed_size {
            assert_eq!(sz, (hw, hh), "散步期间物理窗口宽高必须严格恒定");
        }
        fixed_size = Some((hw, hh));
        if let Some(px) = prev_hwnd_x {
            assert!(hx >= px, "向右散步时物理窗口应单调右移跟随: prev={px}, cur={hx}");
        }
        prev_hwnd_x = Some(hx);
        let cat_screen_x = hx as f32 + (bx - vp.cam_x) * ppp_65;
        let cat_screen_y = hy as f32 + (WORLD_GROUND_Y - vp.cam_y) * ppp_65;
        assert!(
            (cat_screen_x - (mid_origin[0] + bx * ppp_65)).abs() < 0.02
                && (cat_screen_y - (mid_origin[1] + WORLD_GROUND_Y * ppp_65)).abs() < 0.02,
            "散步亚像素相机偏移未能精确抵消整像素平移: {cat_screen_x}, {cat_screen_y}"
        );
    }
    for &(origin, bx) in &[(mid_origin, 340.0f32), (br_origin, br_bx), (tl_origin, tl_bx)] {
        let (_, vp_c, (hxc, hyc, _, _)) =
            resolve_desktop_placement(Some(origin), bx, false, 0.65, false, ppp_65, wa);
        let (_, vp_d, (hxd, hyd, hwd, hhd)) =
            resolve_desktop_placement(Some(origin), bx, false, 0.65, true, ppp_65, wa);
        assert!(
            hxd >= wa.0 && hyd >= wa.1 && hxd + hwd <= wa.2 && hyd + hhd <= wa.3,
            "角落打开抽屉窗口越出工作区"
        );
        let sx_c = hxc as f32 + (bx - vp_c.cam_x) * ppp_65;
        let sy_c = hyc as f32 + (WORLD_GROUND_Y - vp_c.cam_y) * ppp_65;
        let sx_d = hxd as f32 + (bx - vp_d.cam_x) * ppp_65;
        let sy_d = hyd as f32 + (WORLD_GROUND_Y - vp_d.cam_y) * ppp_65;
        assert!(
            (sx_c - sx_d).abs() < 0.02 && (sy_c - sy_d).abs() < 0.02,
            "打开抽屉导致进宝屏幕坐标跳变: closed=({sx_c},{sy_c}), drawer=({sx_d},{sy_d})"
        );
    }

    // 4. 紧致视口无头渲染与“仅碰触猫身才唤醒胶囊栏/猫爪”（扫过脚下或两侧空白绝不误唤醒）
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(4049, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);
    for _ in 0..8 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let settings_65 = Settings {
        stage_scale: 0.65,
        paw_visibility: pawkit::config::PawVisibility::Hidden,
        ..Settings::default()
    };
    let mut daily = DailyState::load("2026-11-15");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local.with_ymd_and_hms(2026, 11, 15, 13, 0, 0).unwrap();

    for &scale in &[0.65f32, 1.0] {
        let mut renderer = StageRenderer::default();
        let (_, vp, (_, _, _, _)) = resolve_desktop_placement(
            Some(mid_origin),
            stage.behavior.x as f32,
            false,
            scale,
            false,
            scale,
            wa,
        );
        renderer.viewport = Some(vp);

        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vp.width, vp.height),
            )),
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);

        // 先扫过猫身左/右侧空白与脚下贴边空区（当前 bottom_pad=14pt，取距底边 2pt 处的空区）：绝不应亮起猫爪光标
        let blank_probes = [
            egui::pos2(12.0, vp.height - 60.0),
            egui::pos2(vp.width - 12.0, vp.height - 60.0),
            egui::pos2(stage.behavior.x as f32 - vp.cam_x, vp.height - 2.0),
        ];
        for probe in blank_probes {
            let spt = [(probe.x + vp.cam_x) as f64, (probe.y - (140.0 - vp.cam_y)) as f64];
            stage.step_frame(1.0 / 60.0, Some(spt), false);
            assert!(
                !stage.hand_visible,
                "空白或脚下空区不应亮起猫爪光标: scale={scale}, probe={probe:?}"
            );
            let mut active_drawer = None;
            let mut bubble = None;
            let mut snap_out = None;
            let _ = ctx.run(raw.clone(), |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings_65_with_scale(&settings_65, scale),
                    &mut daily,
                    Pomodoro::Idle,
                    0.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut bubble,
                    Some(probe),
                );
                snap_out = Some(out.hit_snapshot);
            });
            let snap_out = snap_out.unwrap();
            assert!(
                snap_out.ui_rects_px.is_empty(),
                "空白或脚下未碰猫不应误唤醒底部胶囊栏: scale={scale}, probe={probe:?}, ui={:?}",
                snap_out.ui_rects_px
            );
        }

        // 移动到进宝胸口：立刻唤醒猫爪光标与耳边轻量状态胶囊（无旧底部 5 胶囊栏）
        let cat_chest = egui::pos2(
            stage.behavior.x as f32 - vp.cam_x,
            stage.behavior.y as f32 + (140.0 - vp.cam_y) - 80.0,
        );
        let spt_chest = [(cat_chest.x + vp.cam_x) as f64, (cat_chest.y - (140.0 - vp.cam_y)) as f64];
        stage.step_frame(1.0 / 60.0, Some(spt_chest), false);
        assert!(stage.hand_visible, "碰触猫身必须亮起猫爪光标");
        let mut active_drawer = None;
        let mut bubble = None;
        let mut snap_chest = None;
        let chest_full = ctx.run(raw.clone(), |ctx| {
            let out = renderer.render(
                ctx,
                now,
                &stage,
                &settings_65_with_scale(&settings_65, scale),
                &mut daily,
                Pomodoro::Idle,
                0.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                None,
                &[],
                None,
                None,
                &mut active_drawer,
                &mut bubble,
                Some(cat_chest),
            );
            snap_chest = Some(out.hit_snapshot);
        });
        let snap_chest = snap_chest.unwrap();
        assert!(
            snap_chest.ui_rects_px.is_empty(),
            "隐藏猫爪模式下悬停猫身不应弹出旧底部 5 胶囊栏: {:?}",
            snap_chest.ui_rects_px
        );
        let mut chest_has_hover_capsule = false;
        let mut chest_has_old_pill = false;
        for cs in &chest_full.shapes {
            if let egui::epaint::Shape::Text(t) = &cs.shape {
                let s = t.galley.text();
                if matches!(s, "动作" | "饮水" | "收纳" | "贴边" | "设置") {
                    chest_has_old_pill = true;
                }
                if s == stage.caption_text(None) {
                    chest_has_hover_capsule = true;
                }
            }
        }
        assert!(!chest_has_old_pill, "悬停猫身不得渲染旧底部 5 胶囊栏文案");
        assert!(chest_has_hover_capsule, "悬停猫身仍应渲染耳边轻量状态胶囊");
    }

    fn settings_65_with_scale(base: &Settings, scale: f32) -> Settings {
        let mut s = base.clone();
        s.stage_scale = scale;
        s
    }

    let _ = tl_vp;
    let _ = br_vp;
    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[TightViewport] 65% tight window={w65_px}x{h65_px}px (ratio={area_ratio:.2}), 4-edge sitting + walking translation + 0.0px drawer + strict cat-only hover verified!"
    );
}
