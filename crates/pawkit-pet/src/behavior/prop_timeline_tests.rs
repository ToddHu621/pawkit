use super::*;
use crate::jb6_book::{Jb6Atlas, FRAME_BYTES};

#[test]
fn toy_ball_moves_only_after_the_paw_reaches_it_and_settles() {
    let contact = PLAY_CONTACT_SECS;
    assert_eq!(play_ball_offset(contact - 0.01, 8), 0.0);
    assert_eq!(play_ball_offset(contact, 8), 0.0);
    assert!(play_ball_offset(contact + 0.3, 8) > 0.0);
    assert_eq!(play_ball_offset(contact + 0.8, 8), 14.0);
    assert!(play_ball_offset(contact + 2.0, 8) < 14.0);
    assert_eq!(play_ball_offset(contact + 2.8, 8), 0.0);
    assert_eq!(play_ball_offset(contact + 0.3, 16), 0.0);
    assert_eq!(play_ball_offset(contact - 0.01 + PLAY_CYCLE_SECS, 8), 0.0);
}

#[test]
fn real_play_sequence_moves_the_ball_and_interruption_does_not_jump() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.request(Activity::Play);
    let mut stage = StageEvaluator::new(atlas, behavior);
    for _ in 0..4000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.current == Activity::Play && stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::Play);
    assert_eq!(stage.behavior.phase, Phase::Rest);
    let base = play_ball_home_x(false);
    let mut saw_contact = false;
    let mut saw_moving = false;
    for _ in 0..400 {
        stage.step_frame(1.0 / 60.0, None, false);
        saw_contact |= stage.current_clip_tag() == Some(("play".into(), PLAY_CONTACT_FRAME));
        if !saw_contact {
            assert!((stage.ball_x - base).abs() < 1e-6);
        } else if stage.ball_x - base > 5.0 {
            saw_moving = true;
            break;
        }
    }
    assert!(saw_moving, "拨爪后球应随动作滚动");
    let before = stage.ball_x;
    stage.behavior.request_gesture(false);
    stage.step_frame(1.0 / 60.0, None, false);
    assert!((0.0..=0.61).contains(&(stage.ball_x - before)), "已拨出的球应继续前滚");
    let mut play_exit = Vec::new();
    for _ in 0..240 {
        if let Some((clip, frame)) = stage.current_clip_tag() {
            if clip == "play" && play_exit.last() != Some(&frame) {
                play_exit.push(frame);
            }
        }
        if stage.behavior.phase == Phase::Grooming {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }
    assert_eq!(play_exit, [4, 5, 6, 7, 6, 0]);
    assert_eq!(stage.current_clip_tag(), Some(("groom".into(), 0)));
}

#[test]
fn finished_prop_actions_rise_and_walk_in_the_requested_direction() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let cases = [
        (Activity::Drink, Activity::BedSleep),
        (Activity::Drink, Activity::Eat),
        (Activity::Eat, Activity::Drink),
        (Activity::Eat, Activity::Play),
        (Activity::Play, Activity::Drink),
    ];
    for (from, to) in cases {
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut behavior = Behavior::new(17, Personality::Gentle);
        behavior.automatic = false;
        behavior.enter_rest(from);
        behavior.x = Behavior::initial_x(from);
        behavior.target_x = behavior.x;
        let mut stage = StageEvaluator::new(atlas, behavior);
        let mut finished_drink = None;
        if from == Activity::Drink {
            stage.trigger_drink();
            for _ in 0..240 {
                let previous = stage.current_clip_tag();
                let pixels = *stage.current_pixels;
                stage.step_frame(1.0 / 60.0, None, false);
                if stage.behavior.phase == Phase::Rest {
                    assert_eq!(previous, Some(("drink".into(), 12)));
                    assert_eq!(&pixels, stage.current_pixels.as_ref());
                    finished_drink = stage.current_clip_tag();
                    break;
                }
            }
            assert_eq!(finished_drink, Some(("frontsit".into(), 0)));
        } else {
            let finished_secs = if from == Activity::Eat {
                EAT_HEAD_LIFT_SECS
            } else {
                PLAY_CONTACT_SECS + PLAY_BALL_SETTLE_SECS
            };
            while stage.behavior.pose_time() < finished_secs {
                stage.step_frame(1.0 / 60.0, None, false);
            }
        }

        let departing_left = Behavior::initial_x(to) < stage.behavior.x;
        stage.behavior.request(to);
        let mut peak = 0.0_f64;
        let mut rose = false;
        let mut walked = false;
        for _ in 0..600 {
            let previous = *stage.current_pixels;
            stage.step_frame(1.0 / 60.0, None, false);
            rose |= stage.behavior.phase == Phase::Rising;
            assert!(!stage.behavior.standing_turning);
            if from == Activity::Eat && !departing_left {
                let (clip, _) = stage.current_clip_tag().unwrap();
                assert_ne!(clip, "frontsit", "顺向离开食碗时不应先坐回正面");
            }
            let delta = previous.iter().zip(stage.current_pixels.iter())
                .map(|(&a, &b)| u64::from(a.abs_diff(b))).sum::<u64>() as f64
                / FRAME_BYTES as f64;
            peak = peak.max(delta);
            if stage.behavior.phase == Phase::Walking {
                assert_eq!(stage.behavior.facing_left, departing_left);
                walked = true;
                break;
            }
        }
        assert!(rose && walked);
        assert!(peak < 17.0, "{from:?} -> {to:?} departure peak {peak:.2}/255");
        println!("{from:?} -> {to:?} departure peak {peak:.2}/255");
    }
}

#[test]
fn interrupted_meal_finishes_the_current_bite_before_rising() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::Eat);
    behavior.x = EAT_STATION_X;
    behavior.target_x = EAT_STATION_X;
    let mut stage = StageEvaluator::new(atlas, behavior);
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("eat".into(), 3)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("eat".into(), 3)));
    stage.behavior.request(Activity::Drink);
    let mut release = Vec::new();
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Rising {
            break;
        }
        assert_eq!(stage.behavior.x, EAT_STATION_X);
        if let Some((clip, index)) = stage.current_clip_tag() {
            if clip == "eat" && release.last() != Some(&index) {
                release.push(index);
            }
        }
    }
    assert_eq!(release, [3, 4, 5, 6, 7]);
    assert_eq!(stage.current_clip_tag(), Some(("wake-to-sit".into(), 4)));
    assert!(stage.behavior.facing_left);
}

#[test]
fn drink_then_groom_finish_the_current_motion_before_changing_activities() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::Crouch);
    behavior.x = 500.0;
    behavior.target_x = 500.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.trigger_drink();

    for _ in 0..1200 {
        stage.step_frame(1.0 / 60.0, None, false);
        assert!(!stage.behavior.standing_turning, "向左到达后应直接坐下喝水");
        if stage.current_clip_tag() == Some(("drink".into(), 4)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("drink".into(), 4)));
    assert!((stage.behavior.x - WATER_STATION_X).abs() < 0.01);

    stage.behavior.request_gesture(false);
    let mut drink_exit = Vec::new();
    for _ in 0..240 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (clip, frame) = stage.current_clip_tag().unwrap();
        if clip == "drink" && drink_exit.last() != Some(&frame) {
            drink_exit.push(frame);
        }
        if clip == "groom" && frame == 4 {
            break;
        }
    }
    assert_eq!(drink_exit, [4, 10, 11, 12]);
    assert_eq!(stage.current_clip_tag(), Some(("groom".into(), 4)));

    stage.behavior.request(Activity::Roll);
    let mut groom_exit = Vec::new();
    for _ in 0..1200 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (clip, frame) = stage.current_clip_tag().unwrap();
        if clip == "groom" && groom_exit.last() != Some(&frame) {
            groom_exit.push(frame);
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Roll {
            break;
        }
    }
    assert_eq!(groom_exit, [4, 7, 8, 9]);
    assert_eq!(stage.behavior.current, Activity::Roll);
}

#[test]
fn play_and_roll_bridges_reach_the_existing_poses_in_both_directions() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.set_compact_mode(true);
    let mut stage = StageEvaluator::new(atlas, behavior);
    for (target, name, end_clip) in [
        (Activity::Play, "sit-to-play", "play"),
        (Activity::Roll, "sit-to-roll", "roll"),
    ] {
        stage.behavior.request(Activity::FrontSit);
        for _ in 0..3000 {
            stage.step_frame(1.0 / 60.0, None, false);
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
                break;
            }
        }
        let last = stage.atlas.clips[name].frame_count() - 1;
        assert_eq!(
            stage.atlas.key_frame(name, 0, false).pixels,
            stage.atlas.key_frame("frontsit", 0, false).pixels
        );
        assert_eq!(
            stage.atlas.key_frame(name, last, false).pixels,
            stage.atlas.key_frame(end_clip, 0, false).pixels
        );

        stage.behavior.request(target);
        let mut forward = Vec::new();
        let mut forward_tail = false;
        for _ in 0..3000 {
            stage.step_frame(1.0 / 60.0, None, false);
            if let Some((clip_name, frame)) = stage.current_clip_tag() {
                forward_tail |= clip_name == "sit-to-play-tail";
                if clip_name == name && forward.last() != Some(&frame) {
                    forward.push(frame);
                }
            }
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == target {
                break;
            }
        }
        assert_eq!(stage.behavior.current, target);
        assert_eq!(forward, (0..=last).collect::<Vec<_>>(), "前往 {target:?} 应按序播放完整过渡");
        if target == Activity::Play {
            assert!(forward_tail, "正向过渡应经过尾巴转向中间姿势");
        }

        stage.behavior.request(Activity::FrontSit);
        let mut reverse = Vec::new();
        let mut reverse_tail = false;
        for _ in 0..3000 {
            stage.step_frame(1.0 / 60.0, None, false);
            if let Some((clip_name, frame)) = stage.current_clip_tag() {
                reverse_tail |= clip_name == "sit-to-play-tail";
                if clip_name == name && reverse.last() != Some(&frame) {
                    reverse.push(frame);
                }
            }
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
                break;
            }
        }
        assert_eq!(stage.behavior.current, Activity::FrontSit);
        assert_eq!(reverse, (0..=last).rev().collect::<Vec<_>>(), "返回端坐应按序倒放完整过渡");
        if target == Activity::Play {
            assert!(reverse_tail, "反向过渡应经过尾巴转向中间姿势");
        }
    }

    // 完整舞台从别处走到玩具后，停步落座的末帧也必须接入玩球过渡。
    stage.behavior.set_compact_mode(false);
    stage.behavior.request(Activity::Play);
    let mut saw_stop = false;
    let mut after_walk = Vec::new();
    for _ in 0..4000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if let Some((clip_name, frame)) = stage.current_clip_tag() {
            saw_stop |= clip_name == "stop-to-sit";
            if clip_name == "sit-to-play" && after_walk.last() != Some(&frame) {
                after_walk.push(frame);
            }
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play {
            break;
        }
    }
    assert!(saw_stop, "走到玩具前应先停步坐稳");
    assert_eq!(after_walk, (0..10).collect::<Vec<_>>(), "停步后应播放完整玩球过渡");

    // 过渡中收到新动作请求时，从当前画格收回，再经端坐进入新动作。
    stage.behavior.set_compact_mode(true);
    stage.behavior.request(Activity::FrontSit);
    for _ in 0..3000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
            break;
        }
    }
    stage.behavior.request(Activity::Play);
    let mut interrupted = false;
    for _ in 0..3000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag().is_some_and(|(name, frame)| name == "sit-to-play" && frame == 4) {
            stage.behavior.request(Activity::Roll);
            interrupted = true;
            break;
        }
    }
    assert!(interrupted, "应在玩球过渡途中发出新请求");
    let retreat_start_ball = stage.ball_x;
    let mut retreat_frames = Vec::new();
    let mut saw_roll = false;
    for _ in 0..150 {
        stage.step_frame(1.0 / 60.0, None, false);
        assert_ne!(stage.behavior.current, Activity::Play);
        assert!((stage.ball_x - retreat_start_ball).abs() < 0.01);
        if let Some((name, frame)) = stage.current_clip_tag() {
            if name == "sit-to-play" && retreat_frames.last() != Some(&frame) {
                retreat_frames.push(frame);
            }
            if name == "sit-to-roll-left" && frame == 7 {
                saw_roll = true;
            }
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Roll {
            break;
        }
    }
    assert_eq!(retreat_frames, vec![4], "已伏低时应从当前姿势直接向右打滚");
    assert!(saw_roll, "中途切换应从当前准备姿势直接收尾并衔接打滚");
    assert_eq!(stage.behavior.current, Activity::Roll);
}

#[test]
fn rolls_from_the_current_side_and_keeps_it_while_drawing_the_paws_back() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    for (start, roll_clip) in [
        (Activity::FrontSit, "roll"),
        (Activity::Crouch, "roll-left"),
        (Activity::Play, "roll-left"),
    ] {
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut behavior = Behavior::new(17, Personality::Gentle);
        behavior.set_compact_mode(true);
        behavior.automatic = false;
        behavior.enter_rest(start);
        let mut stage = StageEvaluator::new(atlas, behavior);
        stage.behavior.request(Activity::Roll);
        let mut roll_frames = Vec::new();
        let mut frame_change = 0.0_f64;
        let mut previous_was_rolling = false;
        for _ in 0..480 {
            let before = *stage.current_pixels;
            stage.step_frame(1.0 / 60.0, None, false);
            assert_eq!(stage.behavior.x, 140.0);
            let (clip, index) = stage.current_clip_tag().unwrap();
            if start != Activity::FrontSit {
                assert_ne!(clip, "frontsit", "已经伏低的猫应直接接打滚");
            }
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Roll {
                assert_eq!(clip, roll_clip);
                if roll_frames.last() != Some(&index) {
                    roll_frames.push(index);
                }
                if previous_was_rolling {
                    let delta = before.iter().zip(stage.current_pixels.iter())
                        .map(|(&a, &b)| u64::from(a.abs_diff(b))).sum::<u64>() as f64
                        / FRAME_BYTES as f64;
                    frame_change = frame_change.max(delta);
                }
                previous_was_rolling = true;
                if stage.behavior.pose_time() >= ROLL_END_SECS {
                    break;
                }
            }
        }
        assert_eq!(roll_frames, [0, 7, 6, 5, 1, 2, 3, 5, 6, 7, 0]);
        assert!(frame_change < 15.0, "{roll_clip}: {frame_change:.2}/255");
        let mirror = start != Activity::FrontSit;
        assert_eq!(stage.current_pixels, stage.atlas.key_frame("roll", 0, mirror).pixels);
        println!("{start:?} -> {roll_clip}: peak {frame_change:.2}/255");

        stage.behavior.request(Activity::Roll);
        for _ in 0..180 {
            stage.step_frame(1.0 / 60.0, None, false);
            if stage.current_clip_tag() == Some((roll_clip.into(), 3)) {
                break;
            }
        }
        assert_eq!(stage.current_clip_tag(), Some((roll_clip.into(), 3)));
        stage.behavior.request(Activity::FrontSit);
        let mut release = Vec::new();
        for _ in 0..330 {
            stage.step_frame(1.0 / 60.0, None, false);
            let (clip, index) = stage.current_clip_tag().unwrap();
            if matches!(clip.as_str(), "roll" | "roll-left") {
                assert_eq!(clip, roll_clip, "收势期间必须保持同一侧");
                if release.last() != Some(&index) {
                    release.push(index);
                }
            }
            if stage.behavior.phase == Phase::Rest {
                break;
            }
        }
        assert_eq!(release, [3, 5, 6, 7, 0]);
        assert_eq!(stage.current_clip_tag(), Some(("frontsit".into(), 0)));
    }
}

#[test]
fn retargeted_rise_turns_after_standing_and_left_landing_recenters_before_rest() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::FrontSit);
    behavior.x = 500.0;
    behavior.target_x = 500.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.behavior.request(Activity::Drink);
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("sit-to-stand-left".into(), 3)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("sit-to-stand-left".into(), 3)));
    stage.behavior.request(Activity::Play);
    let mut turned = false;
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (clip, _) = stage.current_clip_tag().unwrap();
        if stage.behavior.phase == Phase::Rising {
            assert_eq!(clip, "sit-to-stand-left");
        } else if clip == "turn-left-to-right" {
            turned = true;
            break;
        }
    }
    assert!(turned);

    // Start on the right so either of the normal crouch destinations is to the left.
    stage.behavior.enter_rest(Activity::FrontSit);
    stage.behavior.x = 660.0;
    stage.behavior.target_x = 660.0;
    stage.step_frame(1.0 / 60.0, None, false);
    stage.behavior.request(Activity::Crouch);
    let mut landing = Vec::new();
    for _ in 0..720 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Lowering {
            let tag = stage.current_clip_tag().unwrap();
            if landing.last() != Some(&tag) {
                landing.push(tag);
            }
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Crouch {
            break;
        }
    }
    assert!(landing.starts_with(&[("stop-to-sit-left".into(), 0)]));
    assert!(landing.ends_with(&[
        ("sit-to-stand-left".into(), 1),
        ("wake-to-sit".into(), 5),
        ("wake-to-sit".into(), 6),
        ("frontsit".into(), 0),
    ]));
    assert_eq!(stage.behavior.current, Activity::Crouch);
}

#[test]
fn walk_to_both_bowls_shares_the_landing_pose_and_finishes_each_action() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    for activity in [Activity::Drink, Activity::Eat] {
        for start_x in [150.0, 550.0] {
            let atlas = Jb6Atlas::load(&paths).unwrap();
            assert_eq!(atlas.clips["walk"].frame_count(), 16);
            let mut behavior = Behavior::new(17, Personality::Gentle);
            behavior.automatic = false;
            behavior.enter_rest(Activity::Crouch);
            behavior.x = start_x;
            behavior.target_x = start_x;
            let mut stage = StageEvaluator::new(atlas, behavior);
            stage.behavior.request(activity);

            let action_clip = if activity == Activity::Drink { "drink" } else { "eat" };
            let station = Behavior::initial_x(activity);
            let mut previous = stage.current_clip_tag().unwrap();
            let mut clips = Vec::new();
            let mut action_frames = Vec::new();
            let mut lowering_start = None;
            let mut peak_landing_difference = 0.0_f64;
            for _ in 0..1_200 {
                let prev_phase = stage.behavior.phase;
                let before = *stage.current_pixels;
                stage.step_frame(1.0 / 60.0, None, false);
                let phase = stage.behavior.phase;
                let tag = stage.current_clip_tag().unwrap();
                let clip = tag.0.trim_end_matches("-left");
                if clips.last().is_none_or(|last| last != clip) {
                    clips.push(clip.to_string());
                }
                if phase == Phase::Lowering && prev_phase != Phase::Lowering {
                    lowering_start = Some(stage.life_time);
                    let stop = if start_x > station { "stop-to-sit-left" } else { "stop-to-sit" };
                    assert_eq!(tag, (stop.into(), 0));
                    assert_eq!(tag, previous, "落脚与下蹲应使用同一张图");
                }
                if prev_phase == Phase::Arriving {
                    assert!(matches!(phase, Phase::Arriving | Phase::Lowering), "落脚后只能直接进入下蹲");
                    assert!(!stage.behavior.standing_turning, "不应在碗边掉头");
                }
                if matches!(prev_phase, Phase::Arriving | Phase::Lowering) {
                    let delta = before.iter().zip(stage.current_pixels.iter())
                        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                        .sum::<u64>() as f64 / FRAME_BYTES as f64;
                    peak_landing_difference = peak_landing_difference.max(delta);
                }
                if clip == action_clip {
                    assert!((stage.behavior.x - station).abs() < 0.01);
                    assert_eq!(stage.behavior.speed, 0.0);
                    if action_frames.is_empty() {
                        assert!(stage.life_time - lowering_start.unwrap() < 1.4);
                    }
                    if action_frames.last() != Some(&tag.1) {
                        action_frames.push(tag.1);
                    }
                }
                if stage.behavior.current == activity && phase == Phase::Rest {
                    if activity == Activity::Drink
                        || stage.behavior.pose_time() >= EAT_HEAD_LIFT_SECS + 0.4
                    {
                        break;
                    }
                }
                previous = tag;
            }
            let mut expected = vec!["crouch", "wake-to-sit", "frontsit"];
            if start_x > station {
                expected.push("wake-to-sit");
            }
            expected.extend(["sit-to-stand", "stand-to-walk", "walk", "stop-to-sit"]);
            expected.extend(["stand-to-walk", "sit-to-stand"]);
            if activity == Activity::Eat || start_x > station {
                expected.push("wake-to-sit");
            }
            if activity == Activity::Drink && start_x > station {
                expected.push("frontsit");
            }
            expected.push(action_clip);
            if activity == Activity::Drink {
                expected.push("frontsit");
            }
            assert_eq!(clips, expected);
            let last = if activity == Activity::Drink {
                DRINK_DURATIONS_MS.len() - 1
            } else {
                assert_eq!(stage.behavior.auto_meals_today, 1);
                EAT_HEAD_LIFT_FRAME
            };
            assert_eq!(action_frames, (0..=last).collect::<Vec<_>>());
            assert!(peak_landing_difference < 19.0, "碗边帧间变化 {peak_landing_difference:.2}/255");
            println!("{activity:?} from x={start_x}: landing peak {peak_landing_difference:.2}/255");
        }
    }
}

#[test]
fn left_approach_to_yarn_lowers_directly_and_moves_the_ball_only_on_contact() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::FrontSit);
    behavior.x = 670.0;
    behavior.target_x = 670.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.behavior.request(Activity::Play);
    let home = play_ball_home_x(false);
    let mut walked_left = false;
    let mut stopped_left = false;
    let mut contacted = false;
    for _ in 0..600 {
        let previous = stage.behavior.phase;
        stage.step_frame(1.0 / 60.0, None, false);
        let phase = stage.behavior.phase;
        walked_left |= phase == Phase::Walking && stage.behavior.facing_left;
        if previous == Phase::Arriving && phase != Phase::Arriving {
            assert_eq!(phase, Phase::Lowering);
            assert_eq!(stage.current_clip_tag(), Some(("stop-to-sit-left".into(), 0)));
            stopped_left = true;
        }
        assert!(!stage.behavior.standing_turning);
        if stage.current_clip_tag() == Some(("play".into(), PLAY_CONTACT_FRAME)) {
            contacted = true;
        }
        if !contacted {
            assert_eq!(stage.ball_x, home);
        } else if stage.ball_x > home + 5.0 {
            break;
        }
    }
    assert!(walked_left && stopped_left && contacted,
        "left walk={walked_left}, landed={stopped_left}, contact={contacted}, phase={:?}, x={}, clip={:?}",
        stage.behavior.phase, stage.behavior.x, stage.current_clip_tag());
    assert!(stage.ball_x > home + 5.0);
    assert_eq!(stage.behavior.x, PLAY_STATION_X);
}

#[test]
fn cancel_bowl_landing_before_the_first_sip_routes_to_the_new_activity() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::Crouch);
    behavior.x = 150.0;
    behavior.target_x = 150.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.trigger_drink();
    for _ in 0..900 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Lowering {
            break;
        }
    }
    assert_eq!(stage.behavior.phase, Phase::Lowering);
    stage.behavior.request(Activity::Eat);
    for _ in 0..900 {
        stage.step_frame(1.0 / 60.0, None, false);
        assert!(!stage.behavior.drinking_active);
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Eat {
            break;
        }
    }
    assert_eq!(stage.behavior.phase, Phase::Rest);
    assert_eq!(stage.behavior.current, Activity::Eat);
    assert_eq!(stage.behavior.x, EAT_STATION_X);
    assert_eq!(stage.behavior.auto_drinks_today, 0);
    assert_eq!(stage.behavior.auto_meals_today, 1);
}

#[test]
fn wake_stretch_and_walk_step_off_the_bed_before_crossing_the_floor() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.set_use_bed_prop(true);
    behavior.enter_rest(Activity::BedSleep);
    behavior.x = BED_STATION_X;
    behavior.target_x = BED_STATION_X;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.behavior.request_wake_stroll_showcase();
    let mut saw_floor = false;
    let mut stretch_frames = Vec::new();
    for _ in 0..1800 {
        let before = stage.behavior.phase;
        let x_before = stage.behavior.x;
        let pixels_before = *stage.current_pixels;
        let tag_before = stage.current_clip_tag().unwrap();
        stage.step_frame(1.0 / 60.0, None, false);
        let behavior = &stage.behavior;
        let (clip, frame) = stage.current_clip_tag().unwrap();
        if behavior.phase == Phase::Stretching {
            assert_eq!(clip, "stretch");
            if before != Phase::Stretching {
                assert_eq!(tag_before, ("wake-to-sit".into(), 7));
                assert_eq!(&pixels_before, stage.current_pixels.as_ref());
            }
            if stretch_frames.last() != Some(&frame) {
                stretch_frames.push(frame);
            }
            assert_eq!(behavior.x, BED_STATION_X);
            assert!(behavior.on_bed_level());
        }
        if before == Phase::Stretching && behavior.phase == Phase::Rising {
            assert_eq!(tag_before, ("stretch".into(), 8));
        }
        assert!(!behavior.standing_turning);
        if behavior.phase == Phase::Walking {
            assert!(!behavior.facing_left);
            if behavior.x >= BED_STATION_X + BED_STEP_SPAN {
                saw_floor = true;
                assert_eq!(behavior.y, FLOOR_REST_Y, "走出窝边后脚应处在同一平面");
            }
        } else if before != Phase::Walking {
            assert_eq!(behavior.x, x_before);
        }
        if behavior.phase == Phase::Rest && behavior.current == Activity::Stroll {
            break;
        }
    }
    assert!(saw_floor);
    assert_eq!(stretch_frames, (0..=8).collect::<Vec<_>>());
    assert_eq!(stage.behavior.current, Activity::Stroll);

    stage.behavior.request(Activity::BedSleep);
    for _ in 0..1200 {
        stage.step_frame(1.0 / 60.0, None, false);
        let behavior = &stage.behavior;
        if behavior.phase == Phase::Walking && behavior.x >= BED_STATION_X + BED_STEP_SPAN {
            assert_eq!(behavior.y, FLOOR_REST_Y, "只在接近窝边时抬高脚步");
        }
        if behavior.phase == Phase::Rest && behavior.current == Activity::BedSleep {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::BedSleep);
    assert_eq!(stage.behavior.x, BED_STATION_X);
    assert_eq!(stage.behavior.y, BED_REST_Y);
}

#[test]
fn nap_after_a_leftward_stroll_uses_the_actual_endpoint() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    for request_while_walking in [false, true] {
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut behavior = Behavior::new(17, Personality::Gentle);
        behavior.automatic = false;
        behavior.enter_rest(Activity::FrontSit);
        behavior.x = 610.0;
        behavior.target_x = 610.0;
        let mut stage = StageEvaluator::new(atlas, behavior);
        stage.behavior.request(Activity::Stroll);
        for _ in 0..900 {
            stage.step_frame(1.0 / 60.0, None, false);
            let behavior = &stage.behavior;
            if request_while_walking {
                if behavior.phase == Phase::Walking && behavior.walk_stage == WalkStage::Cruising {
                    break;
                }
            } else if behavior.phase == Phase::Rest && behavior.current == Activity::Stroll {
                break;
            }
        }
        let endpoint = if request_while_walking {
            assert!(stage.behavior.facing_left && stage.behavior.phase == Phase::Walking);
            stage.behavior.target_x
        } else {
            assert_eq!(stage.behavior.current, Activity::Stroll);
            stage.behavior.x
        };
        assert!(endpoint < 440.0);
        stage.behavior.request(Activity::GroundSleep);
        let mut sleep_poses = Vec::new();
        for _ in 0..900 {
            let prior_x = stage.behavior.x;
            let (prior_clip, _) = stage.current_clip_tag().unwrap();
            stage.step_frame(1.0 / 60.0, None, false);
            let behavior = &stage.behavior;
            assert!(!behavior.standing_turning);
            assert!(behavior.x <= prior_x + 1e-6);
            if prior_clip == "stop-to-sit-left" && behavior.phase == Phase::Walking {
                assert!((endpoint - behavior.x).abs() <= WALK_PLANT_REMAINING_PX);
            }
            let (clip, frame) = stage.current_clip_tag().unwrap();
            if clip == "sit-to-sleep" && sleep_poses.last() != Some(&frame) {
                sleep_poses.push(frame);
            }
            if behavior.phase == Phase::Rest && behavior.current == Activity::GroundSleep {
                break;
            }
        }
        assert_eq!(sleep_poses, (0..=7).collect::<Vec<_>>());
        assert_eq!(stage.behavior.current, Activity::GroundSleep);
        assert!((stage.behavior.x - endpoint).abs() < 1e-6);
        assert_eq!(stage.behavior.y, FLOOR_REST_Y);
    }
}

#[test]
fn stretch_requested_mid_rise_starts_after_the_cat_sits_back_down() {
    let atlas = Jb6Atlas::load(&pawkit_core::AssetPaths::discover().unwrap()).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::FrontSit);
    behavior.x = 500.0;
    behavior.target_x = 500.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.behavior.request(Activity::Drink);
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("sit-to-stand-left".into(), 4)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("sit-to-stand-left".into(), 4)));
    stage.behavior.request_gesture(true);
    let mut lowered = false;
    for _ in 0..180 {
        let previous = stage.current_clip_tag().unwrap();
        stage.step_frame(1.0 / 60.0, None, false);
        assert_eq!(stage.behavior.x, 500.0);
        lowered |= stage.behavior.phase == Phase::Lowering;
        if stage.behavior.phase == Phase::Stretching {
            assert_eq!(previous, ("frontsit".into(), 0));
            break;
        }
    }
    assert!(lowered);
    assert_eq!(stage.current_clip_tag(), Some(("stretch".into(), 0)));
    assert_eq!(stage.behavior.stretch_count, 1);
}

#[test]
fn crouch_roll_and_groom_handoffs_stay_put_and_release_the_visible_pose() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let cases = [
        (Activity::Crouch, Activity::Roll, true),
        (Activity::Crouch, Activity::FrontSit, true),
        (Activity::Roll, Activity::Crouch, false),
        (Activity::Roll, Activity::FrontSit, true),
        (Activity::FrontSit, Activity::Crouch, false),
        (Activity::FrontSit, Activity::Roll, false),
    ];
    let location = 230.0;
    for (source, target, mirrored) in cases {
        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut behavior = Behavior::new(17, Personality::Gentle);
        behavior.automatic = false;
        behavior.enter_rest(source);
        behavior.roll_right = mirrored;
        behavior.x = location;
        behavior.target_x = location;
        let mut stage = StageEvaluator::new(atlas, behavior);
        let mid_pose = match source {
            Activity::Roll => (if mirrored { "roll-left" } else { "roll" }, 3),
            Activity::FrontSit => {
                stage.behavior.request_gesture(false);
                ("groom", 4)
            }
            _ => ("crouch", 0),
        };
        let mid_pose = Some((mid_pose.0.to_owned(), mid_pose.1));
        for _ in 0..240 {
            stage.step_frame(1.0 / 60.0, None, false);
            if stage.current_clip_tag() == mid_pose {
                break;
            }
        }
        assert_eq!(stage.current_clip_tag(), mid_pose);
        if target == Activity::FrontSit {
            stage.behavior.request_gesture(false);
        } else {
            stage.behavior.request(target);
        }
        stage.step_frame(1.0 / 60.0, None, false);
        assert_eq!(stage.current_clip_tag(), mid_pose, "应从已显示的姿势开始切换");

        let mut reached = false;
        let mut peak = 0.0_f64;
        let mut wash_release = Vec::new();
        for _ in 0..360 {
            let (clip, frame) = stage.current_clip_tag().unwrap();
            if source == Activity::FrontSit && clip == "groom" && wash_release.last() != Some(&frame) {
                wash_release.push(frame);
            }
            let before = *stage.current_pixels;
            stage.step_frame(1.0 / 60.0, None, false);
            assert_eq!(stage.behavior.x, location);
            assert_eq!(stage.behavior.speed, 0.0);
            assert!(!stage.behavior.standing_turning);
            let delta = before.iter().zip(stage.current_pixels.iter())
                .map(|(&a, &b)| u64::from(a.abs_diff(b))).sum::<u64>() as f64
                / FRAME_BYTES as f64;
            peak = peak.max(delta);
            let behavior = &stage.behavior;
            reached = if target == Activity::FrontSit {
                behavior.phase == Phase::Grooming
            } else {
                behavior.phase == Phase::Rest && behavior.current == target
            };
            if reached {
                break;
            }
        }
        assert!(reached, "{source:?} -> {target:?}");
        assert!(peak < 16.0, "{source:?} -> {target:?}: {peak:.2}/255");
        if source == Activity::FrontSit {
            assert_eq!(wash_release, [4, 7, 8, 9]);
        }
    }
}

#[test]
fn repeated_floor_picks_retarget_the_visible_frame_and_cancel_an_unstarted_wash() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::Crouch);
    behavior.x = 230.0;
    behavior.target_x = 230.0;
    let mut stage = StageEvaluator::new(atlas, behavior);

    stage.behavior.request_gesture(false);
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("wake-to-sit".into(), 4)) {
            break;
        }
    }
    let halfway = stage.current_clip_tag();
    assert_eq!(halfway, Some(("wake-to-sit".into(), 4)));
    stage.behavior.request(Activity::Roll);
    stage.step_frame(1.0 / 60.0, None, false);
    assert_eq!(halfway, stage.current_clip_tag());
    assert!(!stage.behavior.groom_pending);

    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("sit-to-roll-left".into(), 5)) {
            break;
        }
    }
    let halfway = stage.current_clip_tag();
    assert_eq!(halfway, Some(("sit-to-roll-left".into(), 5)));
    stage.behavior.request(Activity::Crouch);
    stage.step_frame(1.0 / 60.0, None, false);
    assert_eq!(halfway, stage.current_clip_tag());
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        assert_eq!(stage.behavior.x, 230.0);
        if stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::Crouch);
    assert_eq!(stage.behavior.groom_count, 0);
    assert_eq!(stage.current_clip_tag(), Some(("crouch".into(), 0)));
}

#[test]
fn floor_nap_stays_at_the_same_spot_and_nuzzle_matches_seated_endpoints() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let sit = atlas.key_frame("frontsit", 0, false);
    assert_eq!(atlas.clips["pet-head"].frame_count(), 12);
    assert_eq!(atlas.key_frame("pet-head", 0, false).pixels, sit.pixels);
    assert_eq!(atlas.key_frame("pet-head", 11, false).pixels, sit.pixels);

    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.enter_rest(Activity::Crouch);
    behavior.x = 420.0;
    behavior.target_x = 420.0;
    let mut stage = StageEvaluator::new(atlas, behavior);
    for (activity, expected) in [
        (Activity::GroundSleep, [("crouch", 0), ("wake-to-sit", 2), ("wake-to-sit", 1), ("sleep", 0)]),
        (Activity::Crouch, [("sleep", 0), ("wake-to-sit", 1), ("wake-to-sit", 2), ("crouch", 0)]),
    ] {
        stage.behavior.request(activity);
        let mut seen = Vec::new();
        for _ in 0..76 {
            stage.step_frame(1.0 / 60.0, None, false);
            assert_eq!(stage.behavior.x, 420.0);
            let tag = stage.current_clip_tag().unwrap();
            if seen.last() != Some(&tag) {
                seen.push(tag);
            }
            if stage.behavior.phase == Phase::Rest {
                break;
            }
        }
        assert_eq!(stage.behavior.phase, Phase::Rest);
        assert_eq!(stage.behavior.current, activity);
        assert_eq!(seen, expected.map(|(clip, frame)| (clip.to_owned(), frame)));
    }
}

#[test]
fn roll_and_stretch_release_in_their_visible_order() {
    let paths = pawkit_core::AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(17, Personality::Gentle);
    behavior.automatic = false;
    behavior.set_compact_mode(true);
    let mut stage = StageEvaluator::new(atlas, behavior);

    stage.behavior.request(Activity::Roll);
    for _ in 0..600 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("roll".into(), 3)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("roll".into(), 3)));
    stage.behavior.request(Activity::FrontSit);
    let mut frames = Vec::new();
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (clip, index) = stage.current_clip_tag().unwrap();
        if clip == "roll" && frames.last() != Some(&index) {
            frames.push(index);
        }
        if stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert_eq!(frames, [3, 5, 6, 7, 0]);
    assert_eq!(stage.behavior.current, Activity::FrontSit);

    stage.behavior.request_gesture(true);
    for _ in 0..240 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.current_clip_tag() == Some(("stretch".into(), 4)) {
            break;
        }
    }
    assert_eq!(stage.current_clip_tag(), Some(("stretch".into(), 4)));
    stage.behavior.request(Activity::Crouch);
    let mut stretch_exit = Vec::new();
    let mut saw_crouching_bridge = false;
    for _ in 0..130 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (clip, index) = stage.current_clip_tag().unwrap();
        if clip == "stretch" && stretch_exit.last() != Some(&index) {
            stretch_exit.push(index);
        }
        saw_crouching_bridge |= clip == "wake-to-sit" && index == 4;
        if stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert_eq!(stretch_exit, [4, 5, 6, 7, 8]);
    assert!(saw_crouching_bridge);
    assert_eq!(stage.behavior.current, Activity::Crouch);
}

#[test]
fn bio_rhythm_caps_daily_meals_enforces_cooldown_and_quiet_late_night() {
    let mut b = Behavior::new(42, Personality::Playful);
    b.automatic = true;
    let mut meal_times: Vec<f64> = Vec::new();
    let mut was_eat = b.current == Activity::Eat && b.phase == Phase::Rest;

    // 模拟 14 小时日间连续运转（10:00 -> 24:00），统计真实进食触发时机
    let mut sim_t = 0.0f64;
    while sim_t < 14.0 * 3600.0 {
        let step = 0.25;
        b.advance(step);
        sim_t += step;
        let is_eat = b.current == Activity::Eat && b.phase == Phase::Rest;
        if is_eat && !was_eat {
            meal_times.push(sim_t);
        }
        was_eat = is_eat;
    }
    assert!(
        meal_times.len() <= MAX_AUTO_MEALS_PER_DAY as usize,
        "一天自主干饭不应超过 {MAX_AUTO_MEALS_PER_DAY} 次，实际 {} 次: {:?}",
        meal_times.len(),
        meal_times
    );
    assert!(
        b.auto_drinks_today <= MAX_AUTO_DRINKS_PER_DAY,
        "一天自主喝水不应超过上限: {}",
        b.auto_drinks_today
    );
    for pair in meal_times.windows(2) {
        assert!(
            pair[1] - pair[0] >= MIN_AUTO_MEAL_COOLDOWN_SECS - 1.0,
            "相邻两顿猫粮间隔应 >= 3 小时: {:?}",
            pair
        );
    }

    // 验证深夜 23:30 进入静谧休眠节律：不乱吃饭、不跑酷散步/玩球
    let mut night = Behavior::new(77, Personality::Playful);
    night.automatic = true;
    night.hunger = 0.95;
    night.sync_real_clock(23 * 60 + 30, "2026-11-18");
    assert_eq!(night.day_period(), DayPeriod::LateNight);
    assert!(!night.can_auto_eat(), "深夜应禁止自主干饭");
    for _ in 0..40 {
        let act = night.pick_next_activity();
        assert!(
            !matches!(act, Activity::Eat | Activity::Play | Activity::Stroll | Activity::Roll),
            "深夜不应随机挑选活跃跑酷或进食动作: {:?}",
            act
        );
        night.current = act;
    }

    // 验证新的一天跨天重置餐次额度
    night.sync_real_clock(8 * 60 + 15, "2026-11-19");
    assert_eq!(night.day_period(), DayPeriod::Morning);
    assert_eq!(night.auto_meals_today, 0);
    assert!(night.can_auto_eat());
}
