#[allow(unused_imports)]
use crate::common::*;

#[test]
fn full_tour_checks_frame_seams_and_bidirectional_walk() {
    use pawkit::pet::behavior::WalkStage;

    let paths = AssetPaths::discover().expect("应能发现进宝动作资产目录");
    let atlas = Jb6Atlas::load(&paths).expect("应成功加载全部新连贯原动图清晰关键帧");
    assert_eq!(atlas.total_frames, 206 + pawkit_pet::window_perch::FRAME_COUNT + pawkit_pet::window_perch::CLIMB_FRAMES);
    assert!(atlas.water_bowl.is_some());

    let mut b = Behavior::new(93, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    // 先收敛到静止起点
    for _ in 0..3000 {
        if stage.behavior.phase == Phase::Rest {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }
    // 精心设计的双向全覆盖巡游序列（涵盖全部 8 种状态、左右长短途穿梭、多段散步）
    let tour_sequence = [
        Activity::Eat,
        Activity::FrontSit,
        Activity::Play,
        Activity::BedSleep,
        Activity::Play,
        Activity::Roll,
        Activity::Crouch,
        Activity::GroundSleep,
        Activity::Eat,
        Activity::BedSleep,
        Activity::Stroll,
        Activity::FrontSit,
    ];

    let mut frame_costs_ms: Vec<f64> = Vec::with_capacity(24_000);
    let mut walk_costs_ms: Vec<f64> = Vec::with_capacity(8_000);
    let mut worst_seam = 0.0f64;
    let mut worst_seam_label = String::new();
    let mut max_non_walk_diff = 0.0f64;
    let mut max_non_walk_label = String::new();
    let mut max_walk_diff = 0.0f64;
    let mut max_walk_speed_delta = 0.0f64;
    let mut walk_pose_changes = 0usize;
    let mut walk_frames_seen = [0u16; 2];
    let mut max_semi_pixels = 0usize;
    let mut max_semi_phase = Phase::Rest;

    for &target in &tour_sequence {
        stage.behavior.request(target);
        let mut guard = 0usize;
        let mut prev_speed = stage.behavior.speed;
        let mut prev_cruise_frame = None;
        loop {
            let prev_serial = stage.behavior.phase_serial;
            let prev_phase = stage.behavior.phase;
            let prev_x = stage.behavior.x;
            let prev_pixels = stage.current_pixels.clone();

            let t0 = Instant::now();
            stage.step_frame(1.0 / 60.0, None, false);
            let cost_ms = t0.elapsed().as_secs_f64() * 1000.0;
            frame_costs_ms.push(cost_ms);
            if stage.behavior.phase == Phase::Walking {
                walk_costs_ms.push(cost_ms);
            }

            if stage.behavior.phase == Phase::Walking && stage.behavior.walk_stage == WalkStage::Cruising {
                let left = stage.behavior.facing_left;
                let expected_clip = if left { "walk-left" } else { "walk" };
                let (clip, frame) = stage.current_clip_tag().expect("巡航时应显示步态画格");
                assert_eq!(clip, expected_clip, "巡航画格应与行走朝向一致");
                assert!(frame < 16);
                walk_frames_seen[usize::from(left)] |= 1 << frame;
                if let Some((previous_left, previous_frame)) = prev_cruise_frame {
                    assert_eq!(left, previous_left, "巡航中应先收步再转身");
                    assert!(
                        frame == previous_frame || frame == (previous_frame + 1) % 16,
                        "{expected_clip} 巡航跳过画格：{previous_frame} → {frame}",
                    );
                }
                if prev_cruise_frame != Some((left, frame)) {
                    let authored = stage.atlas.key_frame("walk", frame, left);
                    assert!(
                        stage.current_pixels.as_ref() == authored.pixels.as_ref(),
                        "{expected_clip} 第 {frame} 帧应直接显示原始步态画格",
                    );
                }
                prev_cruise_frame = Some((left, frame));
            } else {
                prev_cruise_frame = None;
            }

            // 检查单帧位移与速度连续性（无突变跳格）
            let dx = (stage.behavior.x - prev_x).abs();
            assert!(
                dx <= 1.45,
                "60Hz 单帧水平位移过大（发生跳变）: dx={dx:.4} in {:?}",
                stage.behavior.phase
            );
            assert!(
                (130.0..=670.0).contains(&stage.behavior.x),
                "x 越出舞台边界: {}",
                stage.behavior.x
            );
            assert!(
                (267.0..=286.0).contains(&stage.behavior.y),
                "y 越出舞台边界: {}",
                stage.behavior.y
            );

            if prev_phase == Phase::Walking && stage.behavior.phase == Phase::Walking && !stage.behavior.is_strolling() {
                let dv = (stage.behavior.speed - prev_speed).abs();
                max_walk_speed_delta = max_walk_speed_delta.max(dv);
            }
            prev_speed = stage.behavior.speed;

            // 逐帧统计全过程（含区间内部、转身中段、走动剪刀腿与起卧桥接）的帧间像素差分，杜绝任何中段跳帧瞬移！
            let step_diff = pixel_diff(&prev_pixels, &stage.current_pixels);
            if prev_phase == Phase::Walking && stage.behavior.phase == Phase::Walking {
                max_walk_diff = max_walk_diff.max(step_diff);
            } else if step_diff > max_non_walk_diff {
                max_non_walk_diff = step_diff;
                max_non_walk_label = format!(
                    "{:?} -> {:?} (cur={:?}, target={:?}, p={:.3})",
                    prev_phase,
                    stage.behavior.phase,
                    stage.behavior.current,
                    target,
                    stage.behavior.progress()
                );
            }

            // 行走巡航段应按 walk.gif 16 帧离散步态周期切换画格，同时 x 连续推进
            if prev_phase == Phase::Walking
                && stage.behavior.phase == Phase::Walking
                && step_diff > 0.1
            {
                walk_pose_changes += 1;
            }

            // 逐帧统计半透明像素数 (25 <= alpha <= 220)，严防交叉叠化双头/六腿幻影（未修复前高达 8404！）
            let semi = stage
                .current_pixels
                .chunks_exact(4)
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            if semi > max_semi_pixels {
                max_semi_pixels = semi;
                max_semi_phase = stage.behavior.phase;
            }

            // Track phase boundaries separately from changes inside a clip.
            if prev_serial != stage.behavior.phase_serial && step_diff > worst_seam {
                worst_seam = step_diff;
                worst_seam_label = format!("{:?} -> {:?} (target {:?})", prev_phase, stage.behavior.phase, target);
            }

            guard += 1;
            assert!(guard < 60 * 180, "巡游切换超时卡死: target={target:?}, phase={:?}", stage.behavior.phase);
            if stage.behavior.phase == Phase::Rest && stage.behavior.current == target {
                break;
            }
        }
    }

    frame_costs_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    walk_costs_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |v: &[f64], p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];

    println!(
        "[Tour Benchmark] total_frames={}, walk_frames={}",
        frame_costs_ms.len(),
        walk_costs_ms.len()
    );
    println!(
        "[Tour CPU ms] median={:.3}ms, p95={:.3}ms, p99={:.3}ms, max={:.3}ms | walk_median={:.3}ms, walk_p99={:.3}ms",
        pct(&frame_costs_ms, 0.50),
        pct(&frame_costs_ms, 0.95),
        pct(&frame_costs_ms, 0.99),
        pct(&frame_costs_ms, 0.9999),
        pct(&walk_costs_ms, 0.50),
        pct(&walk_costs_ms, 0.99),
    );
    println!(
        "[Tour Continuity] max_non_walk_diff={:.4}/255 ({}), max_walk_diff={:.4}/255, worst_phase_seam={:.4}/255 ({}), max_walk_dv={:.3} px/s/frame, walk_pose_changes={}, max_semi_pixels={} ({:?})",
        max_non_walk_diff, max_non_walk_label, max_walk_diff, worst_seam, worst_seam_label, max_walk_speed_delta, walk_pose_changes, max_semi_pixels, max_semi_phase
    );

    // The current authored tour peaks at 15.64 at a phase boundary, 16.61
    // outside walking and 10.75 between walking frames, in 8-bit RGBA units.
    assert!(worst_seam <= 17.0, "阶段切换跳帧 {worst_seam:.2}/255 ({worst_seam_label})");
    assert!(max_non_walk_diff <= 18.0, "动作内跳帧 {max_non_walk_diff:.2}/255 ({max_non_walk_label})");
    assert!(max_walk_diff <= 12.0, "步行画格跳变 {max_walk_diff:.2}/255");
    assert_eq!(walk_frames_seen, [u16::MAX; 2], "双向巡航都应播放完整 16 帧");
    assert!(
        max_semi_pixels <= 1450,
        "检测到半透明叠化幻影帧: max_semi_pixels={max_semi_pixels} in {max_semi_phase:?}（清晰原动图毛边应 <= 1450）"
    );
    assert!(
        walk_pose_changes >= 24,
        "巡航走动期间应按 walk.gif 原生帧序列交替迈步: walk_pose_changes={walk_pose_changes}"
    );
    assert!(
        pct(&walk_costs_ms, 0.99) < 3.0,
        "行走单帧 p99 CPU 耗时过高 ({:.2}ms)，远低于 16.67ms 预算要求",
        pct(&walk_costs_ms, 0.99)
    );
}

#[test]
fn roll_to_water_redirects_to_yarn_and_wechat_leaves_the_paw_in_motion() {
    use pawkit::app::CompanionApp;
    use pawkit::pet::behavior::{play_ball_home_x, WalkStage, PLAY_STATION_X, WATER_STATION_X};
    use pawkit::pet::jb6_book::PLAY_CONTACT_FRAME;
    use pawkit::ui::stage_view::{BubbleKind, PreviewShowcase, StageCommand};

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let now = Local::now();
    let temp_dir = std::env::temp_dir().join(format!(
        "peeko-roll-yarn-test-{}-{}",
        std::process::id(),
        now.timestamp_millis(),
    ));
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(
        &ctx,
        Settings {
            compact_mode: false,
            office_mode: false,
            stage_scale: 1.0,
            auto_schedule: false,
            wechat_flash_enabled: false,
            bluetooth_battery_remind: false,
            weather_enabled: false,
            ..Default::default()
        },
        false,
    )
    .unwrap();

    let ball_home = play_ball_home_x(false);
    let step = |app: &mut CompanionApp| {
        let before = app.stage.behavior.x;
        app.stage.step_frame(1.0 / 60.0, None, false);
        assert!((app.stage.behavior.x - before).abs() <= 1.25, "猫的位置不应跳变");
    };

    app.execute_command(now, StageCommand::RequestActivity(Activity::Roll));
    let is_rolling = |app: &CompanionApp| {
        app.stage.current_clip_tag().is_some_and(|(clip, index)| {
            matches!(clip.as_str(), "roll" | "roll-left") && index == 3
        })
    };
    for _ in 0..900 {
        step(&mut app);
        if is_rolling(&app) {
            break;
        }
    }
    assert!(is_rolling(&app));
    let roll_x = app.stage.behavior.x;
    let water_midpoint = (roll_x + WATER_STATION_X) * 0.5;
    app.execute_command(now, StageCommand::RequestActivity(Activity::Drink));

    for _ in 0..600 {
        step(&mut app);
        assert!(!app.stage.behavior.drinking_active);
        assert_eq!(app.stage.ball_x, ball_home);
        if app.stage.behavior.walk_stage == WalkStage::Cruising
            && app.stage.behavior.x <= water_midpoint
        {
            break;
        }
    }
    assert_eq!(app.stage.behavior.phase, Phase::Walking);
    assert_eq!(app.stage.behavior.walk_stage, WalkStage::Cruising);
    assert!(app.stage.behavior.facing_left);
    assert!((app.stage.behavior.x - water_midpoint).abs() <= 1.25);
    app.execute_command(now, StageCommand::RequestActivity(Activity::Play));

    let mut stopped = false;
    let mut turned = false;
    let mut wechat_arrived = false;
    let mut turn_tail = Vec::new();
    let mut start_frame = None;
    let mut turn_peak = 0.0_f64;
    let mut start_seam = None;
    for _ in 0..900 {
        let previous_pixels = app.stage.current_pixels.clone();
        let previous_speed = app.stage.behavior.speed;
        let previous_x = app.stage.behavior.x;
        let was_turning = app.stage.behavior.is_standing_turning().0;
        step(&mut app);
        let turning = app.stage.behavior.is_standing_turning().0;
        if turning {
            assert_eq!(app.stage.behavior.x, previous_x, "转身时应保持脚下位置");
            let tag = app.stage.current_clip_tag().unwrap();
            if turn_tail.last() != Some(&tag) {
                turn_tail.push(tag);
            }
            turn_peak = turn_peak.max(pixel_diff(&previous_pixels, &app.stage.current_pixels));
        } else if was_turning && app.stage.behavior.phase == Phase::Walking {
            start_frame = app.stage.current_clip_tag();
            start_seam = Some(pixel_diff(&previous_pixels, &app.stage.current_pixels));
        }
        if turned && app.stage.behavior.phase == Phase::Walking {
            if app.stage.behavior.walk_stage == WalkStage::Starting {
                let (clip, _) = app.stage.current_clip_tag().unwrap();
                assert_eq!(clip, "walk", "转向后的起步必须沿用已确认的步态");
            }
        }
        assert!(!app.stage.behavior.drinking_active);
        assert_eq!(app.stage.behavior.desired, Activity::Play);
        assert!(app.stage.behavior.x > WATER_STATION_X + 30.0);
        if !stopped {
            assert!(app.stage.behavior.speed <= previous_speed + 1e-6);
            stopped = app.stage.behavior.phase == Phase::Arriving;
        }
        turned |= stopped && app.stage.behavior.is_standing_turning().0;
        if !wechat_arrived {
            if app.stage.behavior.phase == Phase::Rest
                && app.stage.current_clip_tag() == Some(("play".into(), PLAY_CONTACT_FRAME))
            {
                assert!((app.stage.behavior.x - PLAY_STATION_X).abs() < 0.01);
                let play_time = app.stage.behavior.pose_time();
                app.execute_command(now, StageCommand::TriggerPreview(PreviewShowcase::Messenger));
                assert_eq!(app.flash_svc.presented_unreads()[0].client, MessengerClient::WeChat);
                assert!(!app.bubble.as_ref().is_some_and(|b| b.visual_kind() == BubbleKind::Messenger));
                assert_eq!(app.stage.behavior.current, Activity::Play);
                assert_eq!(app.stage.behavior.pose_time(), play_time);
                wechat_arrived = true;
            } else {
                assert_eq!(app.stage.ball_x, ball_home);
            }
        } else {
            assert_eq!(app.stage.behavior.phase, Phase::Rest);
            assert_eq!(app.stage.behavior.current, Activity::Play);
            if app.stage.ball_x > ball_home + 5.0 {
                break;
            }
        }
    }
    assert!(stopped && turned && wechat_arrived);
    assert!(turn_tail.ends_with(&[
        ("turn-left-to-right".into(), 6),
        ("stop-to-sit".into(), 0),
        ("walk".into(), 0),
    ]));
    assert_eq!(start_frame, Some(("walk".into(), 0)));
    assert_eq!(start_seam, Some(0.0), "跨进起步的第一张图应等同于转身末帧");
    assert!(turn_peak < 19.0, "转身帧间差异过大：{turn_peak:.2}/255");
    assert!(app.stage.ball_x > ball_home + 5.0, "球应在拨爪和消息提醒后继续滚动");
    println!("Turn peak: {turn_peak:.2}/255. Turn-to-start seam: {:.2}/255.", start_seam.unwrap());

    drop(app);
    std::env::remove_var("PEEKO_DATA_DIR");
    let _ = std::fs::remove_dir(&temp_dir);
}

#[test]
fn mid_walk_braking_arrival_and_observing_interrupts_are_seamless() {
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2026, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    // 1. 先停在猫窝 (x=140)
    stage.behavior.request(Activity::BedSleep);
    for _ in 0..5000 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }
    let mut max_interrupt_non_walk_diff = 0.0f64;
    let mut max_interrupt_walk_diff = 0.0f64;
    let mut max_interrupt_label = String::new();
    let mut step_checked = |stage: &mut StageEvaluator, tag: &str| {
        let prev_px = stage.current_pixels.clone();
        let prev_x = stage.behavior.x;
        let prev_phase = stage.behavior.phase;
        stage.step_frame(1.0 / 60.0, None, false);
        assert!((stage.behavior.x - prev_x).abs() <= 1.45);
        let d = pixel_diff(&prev_px, &stage.current_pixels);
        if prev_phase == Phase::Walking && stage.behavior.phase == Phase::Walking {
            max_interrupt_walk_diff = max_interrupt_walk_diff.max(d);
        } else if d > max_interrupt_non_walk_diff {
            max_interrupt_non_walk_diff = d;
            max_interrupt_label = format!(
                "{tag}: {:?}->{:?} (p={:.3})",
                prev_phase,
                stage.behavior.phase,
                stage.behavior.progress()
            );
        }
    };

    // 2. 向右高速走向毛线球 (x=660)，半途巡航时突然改令回猫窝 (BedSleep)
    stage.behavior.request(Activity::Play);
    while !(stage.behavior.phase == Phase::Walking && stage.behavior.speed > 70.0) {
        step_checked(&mut stage, "walk_right_accel");
    }
    let v_before = stage.behavior.speed;
    stage.behavior.request(Activity::BedSleep);
    assert!(
        (stage.behavior.speed - v_before).abs() < 1e-4,
        "向右行走中途转向必须保持连续初速度平滑减速"
    );
    for _ in 0..6000 {
        step_checked(&mut stage, "brake_right_to_bed");
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::BedSleep);

    // 3. 再走到毛线球 (x=660)，然后向左走向猫窝途中突然改令去玩毛线球 (Play)
    stage.behavior.request(Activity::Play);
    for _ in 0..6000 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play {
            break;
        }
        step_checked(&mut stage, "to_play");
    }
    stage.behavior.request(Activity::BedSleep);
    while !(stage.behavior.phase == Phase::Walking && stage.behavior.facing_left && stage.behavior.speed > 70.0) {
        step_checked(&mut stage, "walk_left_accel");
    }
    let v_left = stage.behavior.speed;
    stage.behavior.request(Activity::Play);
    assert!((stage.behavior.speed - v_left).abs() < 1e-4);
    for _ in 0..6000 {
        step_checked(&mut stage, "brake_left_to_play");
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::Play);

    // 4. 在 Arriving 阶段与 Stroll Observing 阶段分别打断
    stage.behavior.request(Activity::BedSleep);
    while stage.behavior.phase != Phase::Arriving {
        step_checked(&mut stage, "to_arriving");
    }
    stage.behavior.request(Activity::Eat);
    for _ in 0..6000 {
        step_checked(&mut stage, "interrupt_arriving");
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Eat {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::Eat);

    stage.behavior.request(Activity::Stroll);
    while stage.behavior.phase != Phase::Observing {
        step_checked(&mut stage, "to_observing");
    }
    stage.behavior.request(Activity::FrontSit);
    for _ in 0..6000 {
        step_checked(&mut stage, "interrupt_observing");
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::FrontSit);
    println!(
        "[Interrupt Continuity] max_non_walk_diff={max_interrupt_non_walk_diff:.4}/255 ({max_interrupt_label}), max_walk_diff={max_interrupt_walk_diff:.4}/255"
    );
}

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
                .chunks_exact(4)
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
                .chunks_exact(4)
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
                .chunks_exact(4)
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

fn opaque_stage_point(stage: &StageEvaluator) -> [f64; 2] {
    let (left, top, right, bottom) = stage.current_mask.opaque_bounds_uv().unwrap();
    let x = stage.behavior.x - 160.0;
    let y = stage.behavior.y - 300.0;
    for v in [0.50, 0.55, 0.45, 0.65, 0.35, 0.75, 0.25] {
        for u in [0.50, 0.60, 0.40, 0.70, 0.30, 0.80, 0.20] {
            let point = [
                x + 320.0 * f64::from(left + (right - left) * u),
                y + 320.0 * f64::from(top + (bottom - top) * v),
            ];
            if stage.near_cat(point).0 {
                return point;
            }
        }
    }
    panic!("未找到猫身上的测试点 {:?}", stage.current_clip_tag());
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

fn verify_hover_to_bowls(paths: &AssetPaths) {
    use pawkit::pet::behavior::{WalkStage, EAT_STATION_X, WATER_STATION_X};

    for (activity, station_x, label) in [
        (Activity::Eat, EAT_STATION_X, "eat"),
        (Activity::Drink, WATER_STATION_X, "drink"),
    ] {
        let mut behavior = Behavior::new(117, Personality::Gentle);
        behavior.automatic = false;
        behavior.current = Activity::FrontSit;
        behavior.desired = Activity::FrontSit;
        behavior.phase = Phase::Rest;
        behavior.x = 420.0;
        let mut stage = StageEvaluator::new(Jb6Atlas::load(paths).unwrap(), behavior);

        let advance = |stage: &mut StageEvaluator| {
            let cursor = opaque_stage_point(stage);
            stage.step_frame(1.0 / 60.0, Some(cursor), false);
        };
        stage.behavior.request(Activity::Play);
        for _ in 0..420 {
            advance(&mut stage);
            if stage.behavior.phase == Phase::Walking
                && stage.behavior.walk_stage == WalkStage::Cruising
                && stage.behavior.x > 445.0
            {
                break;
            }
        }
        assert_eq!(stage.behavior.phase, Phase::Walking, "{label}: 未走到巡航阶段");
        assert!(!stage.behavior.facing_left);
        if activity == Activity::Drink {
            stage.trigger_drink();
        } else {
            stage.behavior.request(activity);
        }

        let mut saw_turn = false;
        let mut approached_bowl = false;
        let mut landed = false;
        let mut head_down = false;
        for _ in 0..1100 {
            let before_x = stage.behavior.x;
            advance(&mut stage);
            let b = &stage.behavior;
            assert!((b.x - before_x).abs() <= 1.6, "{label}: 行走衔接时位置跳动");
            if b.is_standing_turning().0 {
                assert!((b.x - before_x).abs() < 1e-6, "{label}: 转身时脚下滑动");
                saw_turn = true;
            }
            if saw_turn && b.phase == Phase::Walking && b.facing_left {
                approached_bowl = true;
                if b.walk_stage == WalkStage::Stopping {
                    assert!(!stage.petting.engaged);
                }
            }
            if approached_bowl && (b.x - station_x).abs() < 0.1 && b.speed == 0.0 {
                landed = true;
            }
            if let Some((clip, index)) = stage.current_clip_tag() {
                if clip == label && (2..=5).contains(&index) {
                    assert!(landed, "{label}: 尚未停稳便低头");
                    assert!(!stage.petting.engaged, "{label}: 低头时触发了顺毛");
                    head_down = true;
                }
            }
            if head_down && b.phase == Phase::Rest && stage.petting.engaged {
                break;
            }
        }
        assert!(saw_turn && approached_bowl && landed && head_down, "{label}: 未覆盖完整动作");
        assert!(stage.petting.engaged && stage.hand_visible, "{label}: 安静下来后顺毛未恢复");
    }
}

#[test]
fn four_personalities_autonomous_8h_simulation_and_locks() {
    let mut transitions_by_p = Vec::new();
    for p in [
        Personality::Playful,
        Personality::Gentle,
        Personality::Clingy,
        Personality::Aloof,
    ] {
        let mut b = Behavior::new(20261113, p);
        b.automatic = true;
        let mut visited = HashSet::new();
        visited.insert(b.current);
        let mut last_rest = b.current;

        // 推进 8 小时（28,800 秒）
        for _ in 0..(28_800 * 4) {
            let was_rest = b.phase == Phase::Rest;
            b.advance(0.25);
            if !was_rest && b.phase == Phase::Rest {
                assert_ne!(b.current, last_rest, "{p:?} 出现了连续重复的随机活动");
                if matches!(last_rest, Activity::BedSleep | Activity::GroundSleep) {
                    assert!(
                        !matches!(b.current, Activity::BedSleep | Activity::GroundSleep),
                        "{p:?} 刚睡醒不应立刻切去另一种睡觉"
                    );
                }
                last_rest = b.current;
                visited.insert(b.current);
            }
        }
        println!(
            "[Personality {p:?}] 8h transitions={}, visited={}/{}, stretches={}, grooms={}",
            b.auto_transitions,
            visited.len(),
            Activity::ALL.len(),
            b.stretch_count,
            b.groom_count
        );
        assert_eq!(
            visited.len(),
            Activity::ALL.len(),
            "{p:?} 在 8 小时内应自然覆盖全部 {} 种日常活动",
            Activity::ALL.len()
        );
        assert!(b.stretch_count >= 1 && b.groom_count >= 1, "{p:?} 应自然穿插睡醒伸懒腰与饭后理毛");
        transitions_by_p.push((p, b.auto_transitions));
    }
    // 元气贪玩切换频率应高于高冷主子
    let playful_n = transitions_by_p[0].1;
    let aloof_n = transitions_by_p[3].1;
    assert!(
        playful_n > aloof_n,
        "Playful 8h 活跃切换次数 ({playful_n}) 应明显高于 Aloof ({aloof_n})"
    );

    // 验证番茄专注锁定：开启专注后 45 分钟内绝不擅自乱跑
    let mut focus_cat = Behavior::new(99, Personality::Playful);
    focus_cat.focus_locked = true;
    focus_cat.request_for_secs(Activity::BedSleep, 45 * 60);
    for _ in 0..(50 * 60 * 4) {
        focus_cat.advance(0.25);
    }
    assert_eq!(focus_cat.current, Activity::BedSleep);
    assert_eq!(focus_cat.auto_transitions, 0, "番茄专注锁定期内不应触发随机跑动");

    // 验证精简模式锁定：坐标恒为 140，且绝不触发 Stroll
    let mut compact_cat = Behavior::new(88, Personality::Playful);
    compact_cat.set_compact_mode(true);
    for _ in 0..(7200 * 4) {
        compact_cat.advance(0.25);
        assert!((compact_cat.x - 140.0).abs() < 1e-5);
        assert_ne!(compact_cat.current, Activity::Stroll);
    }
}

#[test]
fn headless_egui_stage_subpixel_mesh_drawers_and_all_settings_tabs() {
    // 隔离测试数据目录，绝不污染本机真实 %APPDATA%\Peeko
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-full-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let _restore = RestorePeekoDataDir::set(&temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(101, Personality::Gentle);
    // 设置一个非整数亚像素坐标验证浮点 Mesh 不被取整吸附，并固定一般端坐态以验证默认零道具清爽舞台
    b.current = Activity::FrontSit;
    b.x = 345.37;
    b.y = 286.0;
    let stage = StageEvaluator::new(atlas, b);

    let mut settings = Settings::default();
    settings.office_mode = false;
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-13");
    daily.todos.push(TodoItem::new("测试待办".into(), 0b0111_1111));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let mut settings_ui = SettingsBookUi::default();
    let now = Local.with_ymd_and_hms(2026, 11, 13, 15, 30, 0).unwrap();

    // 1. 验证主舞台渲染与亚像素浮点 Mesh 顶点精度（x = 345.37 - 160 = 185.37）
    let sample_media = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        source: "CloudMusic.exe".into(),
        playing: true,
        ..Default::default()
    };
    let sample_unreads = [
        UnreadItem {
            client: MessengerClient::WeChat,
            pid: 1001,
            window: 0,
        },
        UnreadItem {
            client: MessengerClient::Feishu,
            pid: 1002,
            window: 0x2002,
        },
    ];
    let sample_bt = [BtDevice {
        id: "AA11BB22CC33".into(),
        name: "AirPods Pro".into(),
        battery: Some(18),
        kind: BtDeviceKind::Earbuds,
        connected: true,
        ..Default::default()
    }];

    let mut active_drawer = None;
    let mut bubble = Some(SpeechBubble {
        title: "测试气泡".into(),
        body: "测试内容".into(),
        action_label: None,
        action: None,
        remaining_secs: 5.0,
        is_messenger_alert: false,
    });
    let full_out = ctx.run(egui::RawInput::default(), |ctx| {
        let out = renderer.render(
            ctx,
            now,
            &stage,
            &settings,
            &mut daily,
            Pomodoro::Focusing {
                total_secs: 1500,
                remaining: 1200.0,
            },
            900.0,
            &weather,
            &clip_svc,
            &mail_snap,
            &sample_unreads,
            Some(&sample_media),
            &sample_bt,
            None,
            None,
            &mut active_drawer,
            &mut bubble,
            Some(egui::Pos2::new(345.0, 220.0)),
        );
        assert!(
            out.hit_snapshot.props.is_empty(),
            "一般端坐状态下不应常驻猫窝/猫碗/毛线球，保持桌面零杂物清爽"
        );
        assert!(
            !out.hit_snapshot.ui_rects_px.is_empty(),
            "气泡与悬停胶囊栏应注册可点击 UI 命中区"
        );
    });
    let found_subpixel_cat_quad = full_out.shapes.iter().any(|clipped| {
        if let egui::epaint::Shape::Mesh(mesh) = &clipped.shape {
            if mesh.vertices.len() == 4 {
                let lx = mesh.vertices[0].pos.x;
                return (lx - 185.37).abs() < 0.001;
            }
        }
        false
    });
    assert!(
        found_subpixel_cat_quad,
        "进宝本体 Mesh 顶点应精确保留 185.37 浮点亚像素坐标，不被整像素吸附"
    );

    // 2. 逐一渲染三大弹出抽屉（含迷你音乐条、蓝牙电量芯片、多账号未读条、剪贴板搜索）及按需道具淡入
    // A water reminder deliberately shows the bowl. Keep the clean idle case separate.
    let mut water_reminder = Some(SpeechBubble {
        title: "喝水提醒".into(),
        body: String::new(),
        action_label: Some("喝一杯".into()),
        action: Some(BubbleAction::DrinkWater),
        remaining_secs: 5.0,
        is_messenger_alert: false,
    });
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let out = renderer.render(
            ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0,
            &weather, &clip_svc, &mail_snap, &[], None, &[], None, None,
            &mut active_drawer, &mut water_reminder, None,
        );
        assert_eq!(out.hit_snapshot.props.len(), 1, "饮水提醒只展示水碗");
    });
    let mut renderer = StageRenderer::default();

    renderer.clip_search = "周报".into();
    let mut saw_on_demand_prop = false;
    for drawer in [ActiveDrawer::Bed, ActiveDrawer::Bowl, ActiveDrawer::Yarn] {
        for subtab in 0..3 {
            renderer.yarn_subtab = subtab;
            let mut d = Some(drawer);
            let mut b_none = None;
            let mut raw = egui::RawInput::default();
            raw.predicted_dt = 0.15;
            let _ = ctx.run(raw, |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Idle,
                    300.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &sample_unreads,
                    Some(&sample_media),
                    &sample_bt,
                    None,
                    None,
                    &mut d,
                    &mut b_none,
                    Some(egui::Pos2::new(200.0, 200.0)),
                );
                if !out.hit_snapshot.props.is_empty() {
                    saw_on_demand_prop = true;
                }
            });
        }
    }
    assert!(
        saw_on_demand_prop,
        "打开食碗/毛线球抽屉时对应道具应按需平滑浮现并进入命中快照"
    );
    renderer.clip_search.clear();

    // 精简模式渲染验证
    settings.compact_mode = true;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let mut d = None;
        let mut b_none = None;
        let _ = renderer.render(
            ctx,
            now,
            &stage,
            &settings,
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
            &mut d,
            &mut b_none,
            Some(egui::Pos2::new(170.0, 444.0)),
        );
    });
    settings.compact_mode = false;

    // 3. 逐一渲染「进宝的小本本」全部 5 个设置分页、三种主题（奶油暖光/暖咖夜色/跟随系统）与跨页即时搜索，
    //    并断言暖咖夜色主题严格限制在设置窗口内部 Scope，绝不污染透明桌面舞台的浅色 Visuals
    settings_ui.request_open(Some(0));
    for theme_mode in pawkit::config::SettingsTheme::ALL {
        settings.settings_theme = theme_mode;
        for tab in 0..5 {
            settings_ui.active_tab = tab;
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let _ = settings_ui.show_if_open(
                    ctx,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &sample_bt,
                    false,
                    false,
                );
            });
            assert!(
                !out.shapes.is_empty(),
                "设置窗口 [{theme_mode:?}] 第 {tab} 页签应正常生成绘制图元"
            );
            assert!(
                !ctx.style().visuals.dark_mode,
                "设置窗口切为 {theme_mode:?} 时绝不能污染根视口透明舞台的奶油浅色样式"
            );
        }
    }
    for q in ["微信", "蓝牙", "饮水", "探头", "不存在的设置关键字xyz"] {
        settings_ui.search_query = q.into();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let _ = settings_ui.show_if_open(
                ctx,
                now,
                &mut settings,
                &mut daily,
                &weather,
                &clip_svc,
                &mail_snap,
                &sample_bt,
                false,
                false,
            );
        });
        assert!(
            !out.shapes.is_empty(),
            "搜索查询 '{q}' 视图应正常生成绘制图元"
        );
    }
    settings_ui.search_query.clear();
    settings.settings_theme = pawkit::config::SettingsTheme::CreamLight;

    // 4. 验证自适应帧率调度策略
    assert_eq!(
        recommended_repaint_interval(&stage, false, false, Pomodoro::Idle, true),
        Duration::ZERO,
        "拖拽中必须返回 Duration::ZERO 直通 60Hz"
    );
    assert_eq!(
        recommended_repaint_interval(&stage, true, false, Pomodoro::Idle, false),
        Duration::from_millis(33),
        "静止但有气泡时应为 30fps (33ms)"
    );

    // 5. 验证健康与管家全事件触发闭环 + 高清陪班手账卡落盘
    let mut health = HealthAndCareRuntime::default();
    health.start_focus(25);
    let mut saw_focus_done = false;
    for _ in 0..301 {
        let trigs = health.tick(5.0, now, false, &settings, &mut daily, &weather);
        if trigs
            .iter()
            .any(|t| matches!(t, CompanionTrigger::FocusFinished { minutes: 25 }))
        {
            saw_focus_done = true;
        }
    }
    assert!(saw_focus_done, "番茄专注倒计时结束应触发 FocusFinished");
    assert_eq!(daily.focus_sessions, 1);
    assert_eq!(daily.focus_minutes, 25);

    // 休息 5 分钟结束应回归 Idle
    let mut saw_break_done = false;
    for _ in 0..61 {
        let trigs = health.tick(5.0, now, false, &settings, &mut daily, &weather);
        if trigs.iter().any(|t| matches!(t, CompanionTrigger::BreakFinished)) {
            saw_break_done = true;
        }
    }
    assert!(saw_break_done && health.pomo == Pomodoro::Idle);

    // 锁屏 -> 解锁归来问候 + 午休免打扰静默验证
    let _ = health.tick(1.0, now, true, &settings, &mut daily, &weather);
    let unlock_trigs = health.tick(1.0, now, false, &settings, &mut daily, &weather);
    assert!(
        unlock_trigs
            .iter()
            .any(|t| matches!(t, CompanionTrigger::ScreenUnlockedGreeting)),
        "锁屏解锁归来应触发迎接问候"
    );
    let lunch_time = Local.with_ymd_and_hms(2026, 11, 13, 12, 30, 0).unwrap();
    for _ in 0..800 {
        let lt = health.tick(5.0, lunch_time, false, &settings, &mut daily, &weather);
        assert!(
            !lt.iter().any(|t| matches!(t, CompanionTrigger::WaterDue | CompanionTrigger::SedentaryDue { .. })),
            "午休免打扰时段内绝不应弹出喝水或久坐打扰"
        );
    }

    let card = generate_daily_companion_card(
        &settings,
        &daily,
        Some(&paths),
        stage.current_pixels.as_slice(),
    )
    .expect("应成功生成高清陪班手账 PNG");
    assert!(card.path.is_file(), "手账卡 PNG 应已原子落盘");

    // 6. 验证 settings.json 序列化产物中绝不包含固定时间表字段
    settings.save();
    let saved_json = std::fs::read_to_string(Settings::path()).unwrap();
    assert!(
        !saved_json.contains("schedule_blocks") && !saved_json.contains("overtime_companion"),
        "新版 settings.json 不应再包含已删除的固定时间表字段"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn hidden_frames_count_real_time_and_exit_flushes_recent_changes() {
    use pawkit::app::CompanionApp;
    use pawkit::config::PersistedReminderKind;
    use pawkit::shell::native_stage::STAGE_Y_OFFSET;
    use pawkit::ui::stage_view::StageCommand;

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let now = Local::now();
    let temp = std::env::temp_dir().join(format!(
        "peeko-hidden-exit-{}-{}",
        std::process::id(),
        now.timestamp_millis(),
    ));
    let _restore = RestorePeekoDataDir::set(&temp);

    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(
        &ctx,
        Settings {
            compact_mode: false,
            office_mode: false,
            stage_scale: 1.0,
            auto_schedule: false,
            water_enabled: true,
            water_interval_mins: 30,
            sedentary_enabled: true,
            sedentary_mins: 60,
            quiet_lunch_enabled: false,
            weather_enabled: false,
            wechat_flash_enabled: false,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let frame = |app: &mut CompanionApp, cursor| {
        let _ = ctx.run(Default::default(), |ctx| {
            app.update_frame(ctx, cursor, false);
        });
    };

    app.user_hidden = true;
    frame(&mut app, None);
    app.health.start_focus(1);
    std::thread::sleep(Duration::from_millis(800));
    frame(&mut app, None);
    assert!(
        matches!(app.health.pomo, Pomodoro::Focusing { remaining, .. } if remaining <= 59.25),
        "番茄钟应按两帧间真实时间推进"
    );

    app.health.stop_focus();
    app.health.water_elapsed_secs = 30.0 * 60.0 - 0.5;
    app.health.sedentary_secs = 60.0 * 60.0 - 0.5;
    std::thread::sleep(Duration::from_millis(800));
    frame(&mut app, None);
    for kind in [PersistedReminderKind::Water, PersistedReminderKind::Sedentary] {
        assert!(app.daily.reminders.iter().any(|item| item.kind == kind));
    }
    assert!(app.stage.life_time < 1.0, "低频刷新不应让动画跳过真实帧");

    app.user_hidden = false;
    app.stage.behavior.resume_auto();
    app.stage.behavior.automatic = false;
    app.stage.behavior.request(Activity::FrontSit);
    for _ in 0..1200 {
        if app.stage.behavior.phase == Phase::Rest
            && app.stage.behavior.current == Activity::FrontSit
        {
            break;
        }
        app.stage.step_frame(1.0 / 60.0, None, false);
    }
    let face = app.stage.atlas.clips["frontsit"].frames[0].landmark.face;
    let x = app.stage.behavior.x as f32 - 160.0 + face[0] * 1.25;
    let y = app.stage.behavior.y as f32 - 300.0 + (face[1] - 12.0) * 1.25 + STAGE_Y_OFFSET;
    // Feed real pointer samples at a frame cadence after the simulated hidden interval.
    frame(&mut app, None);
    for dx in [-8.0, 8.0, -8.0, 8.0] {
        std::thread::sleep(Duration::from_millis(16));
        frame(&mut app, Some(egui::pos2(x + dx, y)));
    }
    assert_eq!(app.daily.pet_strokes, 2);
    assert_eq!(DailyState::load(&app.daily.today).pet_strokes, 0);
    app.execute_command(
        now,
        StageCommand::SetPawTopPosition {
            top_x: 0.71,
            monitor: Some(0),
        },
    );
    app.flush_before_exit().unwrap();
    assert_eq!(DailyState::load(&app.daily.today).pet_strokes, 2);
    let saved = Settings::load();
    assert!((saved.paw_top_x - 0.71).abs() < 1e-5);
    assert_eq!(saved.paw_top_monitor, Some(0));
}

#[test]
fn installed_petpacks_refresh_and_only_the_latest_load_can_switch_the_cat() {
    use pawkit::app::CompanionApp;
    use pawkit::pet::petpack::{PetPackManifest, MANIFEST_FILE};
    use pawkit::ui::stage_view::StageCommand;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let data_dir = std::env::temp_dir().join(format!("peeko-pack-load-{}", std::process::id()));
    let _restore = RestorePeekoDataDir::set(&data_dir);
    let assets = AssetPaths::discover().unwrap();
    let pack_dir = data_dir.join("petpacks").join("smoke.petpack");
    let keys_dir = pack_dir.join("keys");
    std::fs::create_dir_all(&keys_dir).unwrap();
    for entry in std::fs::read_dir(&assets.keys_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), keys_dir.join(entry.file_name())).unwrap();
        }
    }
    std::fs::copy(&assets.props_png, pack_dir.join("props.png")).unwrap();
    if let Some(landmarks) = &assets.landmarks_json {
        std::fs::copy(landmarks, pack_dir.join("landmarks.json")).unwrap();
    }
    let mut manifest = PetPackManifest::default();
    manifest.id = "orange-tabby-real-walk".into();
    manifest.profile.name = "后台角色包测试".into();
    std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&manifest).unwrap()).unwrap();
    let installed_dir = pack_dir.to_string_lossy().into_owned();

    let ctx = egui::Context::default();
    let settings = Settings {
        auto_schedule: false,
        weather_enabled: false,
        wechat_flash_enabled: false,
        paw_reduce_motion: true,
        ..Default::default()
    };
    settings.save_checked().unwrap();
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    let frame = |app: &mut CompanionApp| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1080.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| { app.update_frame(ctx, None, false); },
        )
    };
    let wait_until = |app: &mut CompanionApp, check: &dyn Fn(&CompanionApp, &egui::FullOutput) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let output = frame(app);
            if check(app, &output) {
                break;
            }
            assert!(Instant::now() < deadline, "角色包后台任务超时：{}", app.settings_ui.petpack_notice);
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    app.settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::PetCharacter);
    wait_until(&mut app, &|_, output| {
        let mut labels = Vec::new();
        for shape in &output.shapes {
            test_collect_texts_rec(&shape.shape, &mut labels);
        }
        labels.into_iter().any(|(label, _)| label == "已安装 2 款")
    });
    app.settings_ui.open = false;

    let switch = |app: &mut CompanionApp, dir| {
        app.execute_command(Local::now(), StageCommand::SwitchPetPack(dir));
    };
    switch(&mut app, installed_dir.clone());
    let _ = frame(&mut app);
    assert!(app.settings.active_petpack_dir.is_empty(), "加载开始的帧应保留当前角色");
    switch(&mut app, data_dir.join("missing.petpack").to_string_lossy().into_owned());
    wait_until(&mut app, &|app, _| app.settings_ui.petpack_notice.starts_with("角色包加载失败"));
    assert!(app.settings.active_petpack_dir.is_empty());
    assert!(Settings::load().active_petpack_dir.is_empty());

    switch(&mut app, installed_dir.clone());
    wait_until(&mut app, &|app, _| app.settings.active_petpack_dir == installed_dir);
    assert_eq!(app.settings.profile.name, manifest.profile.name);
    assert_eq!(app.active_assets.keys_dir, keys_dir);
    assert_eq!(Settings::load().active_petpack_dir, installed_dir);

    switch(&mut app, String::new());
    wait_until(&mut app, &|app, _| app.settings.active_petpack_dir.is_empty());
    assert_eq!(app.active_assets.keys_dir, assets.keys_dir);
    assert_eq!(app.settings.profile.name, "进宝");
    assert_eq!(app.settings_ui.petpack_notice, "已切换为进宝");
    assert_eq!(Settings::load().profile.name, "进宝");
}

#[cfg(windows)]
#[test]
fn windows_high_res_waitable_timer_60hz_precision() {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CreateWaitableTimerExW, SetWaitableTimer, WaitForSingleObject,
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
    };

    let handle = unsafe {
        CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }
    .expect("Windows 10/11 应支持创建 CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 高精度节拍器");

    let budget = Duration::from_nanos(16_666_667);
    let start = Instant::now();
    let mut next_at = start + budget;
    let mut intervals_ms = Vec::with_capacity(24);
    let mut prev = start;

    for _ in 0..24 {
        let now = Instant::now();
        if next_at > now {
            let delay = next_at - now;
            let due_100ns = -((delay.as_nanos() / 100).max(1) as i64);
            unsafe {
                SetWaitableTimer(handle, &due_100ns, 0, None, None, false).unwrap();
                let _ = WaitForSingleObject(handle, 50);
            }
        }
        let tick = Instant::now();
        intervals_ms.push(tick.duration_since(prev).as_secs_f64() * 1000.0);
        prev = tick;
        next_at += budget;
    }
    unsafe {
        let _ = CloseHandle(handle);
    }

    let mean_ms: f64 = intervals_ms.iter().sum::<f64>() / intervals_ms.len() as f64;
    let max_err_ms = intervals_ms
        .iter()
        .map(|v| (v - 16.6667).abs())
        .fold(0.0f64, f64::max);
    println!(
        "[HighResPacer 60Hz] 24 frames mean={mean_ms:.3}ms (target 16.667ms), max_jitter={max_err_ms:.3}ms"
    );
    assert!(
        (mean_ms - 16.667).abs() < 0.8,
        "高精度帧节拍器平均周期偏离 60Hz: {mean_ms:.3}ms"
    );

    // 同时验证 165Hz（6.061ms，匹配本机 2560x1600@165Hz 高刷屏）下的节拍精度与帧率无关性
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(60), 60);
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(143), 143);
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(144), 144);
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(165), 165);
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(240), 240);
    assert_eq!(pawkit::shell::native_stage::ideal_motion_hz(360), 180);

    let handle_165 = unsafe {
        CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }
    .unwrap();
    let budget_165 = Duration::from_nanos(1_000_000_000 / 165);
    let s165 = Instant::now();
    let mut next_165 = s165 + budget_165;
    let mut prev_165 = s165;
    let mut dt_165 = Vec::with_capacity(30);
    for _ in 0..30 {
        let now = Instant::now();
        if next_165 > now {
            let due_100ns = -(((next_165 - now).as_nanos() / 100).max(1) as i64);
            unsafe {
                SetWaitableTimer(handle_165, &due_100ns, 0, None, None, false).unwrap();
                let _ = WaitForSingleObject(handle_165, 30);
            }
        }
        let tick = Instant::now();
        dt_165.push(tick.duration_since(prev_165).as_secs_f64() * 1000.0);
        prev_165 = tick;
        next_165 += budget_165;
    }
    unsafe {
        let _ = CloseHandle(handle_165);
    }
    let mean_165: f64 = dt_165.iter().sum::<f64>() / dt_165.len() as f64;
    println!("[HighResPacer 165Hz] 30 frames mean={mean_165:.3}ms (target 6.061ms)");
    assert!(
        (mean_165 - 6.061).abs() < 0.6,
        "165Hz 高刷节拍器平均周期偏离: {mean_165:.3}ms"
    );

    // 验证 60Hz / 144Hz / 165Hz 不同帧率下行走总耗时与落点严格一致（帧率无关性）
    let mut finish_times = Vec::new();
    for hz in [60.0f64, 144.0, 165.0] {
        let mut b = Behavior::new(512, Personality::Gentle);
        b.automatic = false;
        b.request(Activity::BedSleep);
        while !(b.phase == Phase::Rest && b.current == Activity::BedSleep) {
            b.advance(1.0 / hz);
        }
        b.request(Activity::Play);
        let mut t = 0.0;
        while !(b.phase == Phase::Rest && b.current == Activity::Play) {
            b.advance(1.0 / hz);
            t += 1.0 / hz;
        }
        assert!((b.x - 660.0).abs() < 1e-6);
        finish_times.push(t);
    }
    assert!(
        (finish_times[0] - finish_times[1]).abs() < 0.12
            && (finish_times[0] - finish_times[2]).abs() < 0.12,
        "不同屏幕刷新率下 6 阶段全程耗时应保持一致（误差仅限离散帧边界）: {finish_times:?}"
    );
}

#[test]
fn speech_bubble_never_occludes_pet_head_across_all_poses_and_compact_mode() {
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-bubble-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2026, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    let mut settings = Settings::default();
    settings.office_mode = false;
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-13");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 13, 16, 0, 0).unwrap();

    for compact in [false, true] {
        settings.compact_mode = compact;
        stage.behavior.set_compact_mode(compact);
        for act in Activity::ALL {
            if compact && act == Activity::Stroll {
                continue;
            }
            stage.behavior.request(act);
            for _ in 0..6000 {
                if stage.behavior.phase == Phase::Rest && stage.behavior.current == act {
                    break;
                }
                stage.step_frame(1.0 / 60.0, None, false);
            }

            let mut active_drawer = None;
            let mut bubble = Some(SpeechBubble {
                title: "微信收到消息".into(),
                body: String::new(),
                action_label: Some("查看".into()),
                action: Some(BubbleAction::OpenMessenger(Some(UnreadItem {
                    client: MessengerClient::WeChat,
                    pid: 1234,
                    window: 12345,
                }))),
                remaining_secs: 8.0,
                is_messenger_alert: true,
            });

            // 连续两帧确保 egui Area pivot(CENTER_BOTTOM) 尺寸收敛到位
            let mut last_hit = None;
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput::default(), |ctx| {
                    let out = renderer.render(
                        ctx,
                        now,
                        &stage,
                        &settings,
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
                        None,
                    );
                    last_hit = Some(out.hit_snapshot);
                });
            }
            let snap = last_hit.unwrap();
            let bubble_rect_px = *snap
                .ui_rects_px
                .last()
                .expect("应生成头顶胶囊气泡命中框");
            let (cat_l, cat_t, _cat_r, cat_b) = snap.cat_rect_px;
            let top_v = stage.current_mask.top_opaque_v().unwrap();
            let cat_ear_top_px = cat_t + ((cat_b - cat_t) as f32 * top_v).round() as i32;

            println!(
                "[Bubble Geometry] compact={compact}, act={act:?}, bubble_rect={bubble_rect_px:?} (h={}), cat_ear_top_px={cat_ear_top_px}, cat_left={cat_l}",
                bubble_rect_px.3 - bubble_rect_px.1
            );

            assert!(
                bubble_rect_px.1 >= 0,
                "气泡顶部越出透明窗口上边界: compact={compact}, act={act:?}, rect={bubble_rect_px:?}"
            );
            assert!(
                bubble_rect_px.3 < cat_ear_top_px,
                "消息气泡遮挡了进宝头部！compact={compact}, act={act:?}, bubble_bottom={} >= ear_top={cat_ear_top_px}",
                bubble_rect_px.3
            );
            assert!(
                bubble_rect_px.3 - bubble_rect_px.1 <= 54,
                "极简消息胶囊高度应轻量紧凑 (<=54px): 实际 {}px",
                bubble_rect_px.3 - bubble_rect_px.1
            );
        }
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn edge_peek_dock_modes_transform_petting_and_non_occluding_bubbles() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{PeekTransform, COMPACT_STAGE_H, COMPACT_STAGE_W};

    // 1. 验证左 / 右 / 底三边 PeekTransform 正逆变换数学精确性与探头可见范围
    for dock in EdgeDock::ALL {
        let along = Some(match dock {
            EdgeDock::Bottom => 180.0,
            _ => 296.0,
        });
        for lean in [-0.55f32, 0.0, 0.5, 1.0] {
            let tf = PeekTransform::new(dock, COMPACT_STAGE_W, COMPACT_STAGE_H, along, lean, 1.25);
            for u in [0.28f32, 0.504, 0.72] {
                for v in [0.35f32, 0.455, 0.58] {
                    let p_win = tf.uv_to_window(u, v);
                    let (u2, v2) = tf.window_to_uv(p_win.x, p_win.y);
                    assert!(
                        (u - u2).abs() < 1e-4 && (v - v2).abs() < 1e-4,
                        "PeekTransform uv 正逆变换误差过大: dock={dock:?}, lean={lean}, ({u},{v}) -> ({u2},{v2})"
                    );
                }
            }
            let spt = [302.0f64, 152.0f64];
            let wpt = tf.stage_to_window(spt[0], spt[1], 300.0, 294.0);
            let spt2 = tf.window_to_stage(wpt.x, wpt.y, 300.0, 294.0);
            assert!(
                (spt[0] - spt2[0]).abs() < 1e-3 && (spt[1] - spt2[1]).abs() < 1e-3,
                "PeekTransform stage 正逆变换误差过大: dock={dock:?}, {spt:?} vs {spt2:?}"
            );
        }
    }

    // 2. 验证三边贴边探头渲染、轮廓穿透命中、消息气泡零遮挡、以及旋转逆变换摸头闭环
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-peek-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2027, Personality::Gentle);
    b.automatic = false;
    b.set_edge_peek(true);
    let mut stage = StageEvaluator::new(atlas, b);
    for _ in 0..8 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let (u0, v0, u1, v1) = stage.current_mask.opaque_bounds_uv().unwrap();
    let tight = pawkit::shell::native_stage::StageViewport::for_peek(false);
    for dock in EdgeDock::ALL {
        for lean in [0.0, 1.0] {
            for along in [None, Some(0.0), Some(1000.0)] {
                let tf = PeekTransform::new(dock, tight.width, tight.height, along, lean, 1.25);
                for (u, v) in [(u0, v0), (u1, v0), (u0, v1), (u1, v1)] {
                    let p = tf.uv_to_window(u, v);
                    assert!(
                        p.x >= 2.0 && p.x <= tight.width - 2.0
                            && p.y >= 2.0 && p.y <= tight.height - 2.0,
                        "Miniature must fit on screen, dock={dock:?}, lean={lean}, corner={p:?}"
                    );
                }
            }
        }
    }

    let mut settings = Settings::default();
    settings.office_mode = false;
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-13");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 13, 16, 30, 0).unwrap();

    for dock in EdgeDock::ALL {
        settings.edge_dock = Some(dock);
        renderer.peek_along_pt = Some(match dock {
            EdgeDock::Bottom => 180.0,
            _ => 296.0,
        });

        let mut active_drawer = None;
        let mut bubble = Some(SpeechBubble {
            title: "微信收到消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(UnreadItem {
                client: MessengerClient::WeChat,
                pid: 4321,
                window: 98765,
            }))),
            remaining_secs: 8.0,
            is_messenger_alert: true,
        });

        // 连续推进 24 帧使 peek_lean 收敛到 1.0 且 egui Area pivot 收敛
        let mut last_snap = None;
        for _ in 0..24 {
            stage.step_frame(1.0 / 60.0, None, false);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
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
                    None,
                );
                last_snap = Some(out.hit_snapshot);
            });
        }

        let snap = last_snap.unwrap();
        let tf = PeekTransform::new(
            dock,
            COMPACT_STAGE_W,
            COMPACT_STAGE_H,
            renderer.peek_along_pt,
            renderer.peek_lean,
            stage.life_time as f32,
        );
        let eye_px = tf.uv_to_window(0.504, 0.455);
        assert!(
            snap.contains_window_px(eye_px.x.round() as i32, eye_px.y.round() as i32),
            "贴边探头时小脑袋双眼位置必须命中交互区: dock={dock:?}, eye_px={eye_px:?}"
        );
        // 窗口内侧桌面空白区必须 100% 鼠标穿透，绝不拦截底层办公窗口
        assert!(
            !snap.contains_window_px(180, 48),
            "贴边探头窗口内侧空白区域必须保持 100% 穿透: dock={dock:?}"
        );

        let (u0, v0, u1, v1) = snap
            .cat_mask
            .opaque_bounds_uv()
            .expect("贴边探头变形遮罩应包含可见猫头轮廓");
        let (cl, ct, cr, cb) = snap.cat_rect_px;
        if stage.atlas.edge_peek_sprite(dock).is_some() {
            match dock {
                EdgeDock::Left => assert_eq!(cl, 0, "扶边素材应紧贴左边界"),
                EdgeDock::Right => assert_eq!(cr, COMPACT_STAGE_W as i32, "扶边素材应紧贴右边界"),
                EdgeDock::Bottom => assert_eq!(cb, COMPACT_STAGE_H as i32, "搭爪素材应紧贴底边界"),
            }
        }
        let vis_l = cl + ((cr - cl) as f32 * u0).round() as i32;
        let vis_t = ct + ((cb - ct) as f32 * v0).round() as i32;
        let vis_r = cl + ((cr - cl) as f32 * u1).round() as i32;
        let vis_b = ct + ((cb - ct) as f32 * v1).round() as i32;

        let bubble_rect = *snap.ui_rects_px.last().expect("贴边模式应生成内侧消息胶囊");
        println!(
            "[EdgePeek Geometry] dock={dock:?}, lean={:.2}, vis_cat=({vis_l},{vis_t},{vis_r},{vis_b}), bubble={bubble_rect:?}",
            renderer.peek_lean
        );

        assert!(
            bubble_rect.0 >= 0
                && bubble_rect.1 >= 0
                && bubble_rect.2 <= COMPACT_STAGE_W as i32
                && bubble_rect.3 <= COMPACT_STAGE_H as i32,
            "贴边消息气泡越出窗口边界: dock={dock:?}, bubble={bubble_rect:?}"
        );
        match dock {
            EdgeDock::Right => assert!(
                bubble_rect.2 < vis_l,
                "右贴边消息气泡遮挡了探出的小脑袋: bubble_right={} >= vis_cat_left={vis_l}",
                bubble_rect.2
            ),
            EdgeDock::Left => assert!(
                bubble_rect.0 > vis_r,
                "左贴边消息气泡遮挡了探出的小脑袋: bubble_left={} <= vis_cat_right={vis_r}",
                bubble_rect.0
            ),
            EdgeDock::Bottom => assert!(
                bubble_rect.3 < vis_t,
                "底贴边消息气泡遮挡了探出的小脑袋: bubble_bottom={} >= vis_cat_top={vis_t}",
                bubble_rect.3
            ),
        }
    }

    // 3. 验证贴边状态下无点击顺毛：光标沿旋转后的小脑袋轻抚，触发 pet-head 眯眼享受且绝不跳回横躺 Play
    let dock = EdgeDock::Right;
    let tf = PeekTransform::new(dock, COMPACT_STAGE_W, COMPACT_STAGE_H, Some(296.0), 1.0, 2.0);
    let mut engaged_head = false;
    for i in 0..90 {
        let phase = (i as f32 * 0.16).sin();
        let u = 0.504 + phase * 0.09;
        let v = 0.43;
        let win_pt = tf.uv_to_window(u, v);
        let stage_pt = tf.window_to_stage(
            win_pt.x,
            win_pt.y,
            stage.behavior.x,
            stage.behavior.y,
        );
        stage.step_frame(1.0 / 60.0, Some(stage_pt), false);
        if stage.petting.engaged {
            assert!(
                stage.petting.head,
                "贴边探头抚摸必须锁定为摸头(pet-head)，不能误入摸背横躺姿态"
            );
            engaged_head = true;
        }
        assert_eq!(stage.behavior.current, Activity::FrontSit);
    }
    assert!(engaged_head, "在旋转贴边探头的小脑袋上移动鼠标应顺畅触发无点击摸头享受");

    // 唤回桌面后应恢复原位与正常活动
    stage.behavior.set_edge_peek(false);
    assert!(!stage.behavior.edge_peek);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn edge_drag_lifts_full_pet_before_release() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{rect_to_px, reanchor_after_desktop_drag, StageViewport,
        WORLD_GROUND_Y};

    let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
    let mut behavior = Behavior::new(2027, Personality::Gentle);
    behavior.automatic = false;
    behavior.set_edge_peek(true);
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.step_frame(1.0 / 60.0, None, false);

    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut daily = DailyState::default();
    let now = Local::now();
    let vp = StageViewport::for_peek(false);
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vp.width, vp.height));

    for dock in EdgeDock::ALL {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut settings = Settings::default();
        settings.edge_dock = Some(dock);
        settings.paw_visibility = pawkit::config::PawVisibility::Hidden;
        let mut renderer = StageRenderer::default();
        renderer.viewport = Some(vp);
        let mut drawer = None;
        let mut bubble = None;
        let mut run = |events, cursor, native_down| {
            renderer.native_drag_button_down = native_down;
            let mut result = None;
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(canvas),
                events,
                ..Default::default()
            }, |ctx| {
                result = Some(renderer.render(
                    ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                    &clip_svc, &mail, &[], None, &[], None, None, &mut drawer, &mut bubble, cursor,
                ));
            });
            result.unwrap()
        };

        let peek = run(vec![], None, None);
        assert!(peek.edge_carry.is_none());
        let (l, t, r, b) = peek.hit_snapshot.cat_rect_px;
        let grab = (l..r).flat_map(|x| (t..b).map(move |y| (x, y)))
            .find(|&(x, y)| peek.hit_snapshot.contains_window_px(x, y)).unwrap();
        let grab = egui::pos2(grab.0 as f32, grab.1 as f32);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        let hover = run(vec![egui::Event::PointerMoved(grab)], Some(grab), None);
        assert!(hover.hit_snapshot.ui_rects_px.is_empty(), "{dock:?}: 悬停不应生成快捷栏");
        run(vec![button(grab, true)], Some(grab), None);
        run(vec![button(grab, false)], Some(grab), None);
        let after_tap = run(vec![], Some(grab), None);
        assert!(after_tap.hit_snapshot.ui_rects_px.is_empty(), "{dock:?}: 单击不应弹出唤回气泡");
        let press = run(vec![egui::Event::PointerMoved(grab), button(grab, true)], Some(grab), None);
        assert!(press.edge_carry.is_none(), "{dock:?}: press alone keeps the peek");
        let pulled = grab + egui::vec2(8.0, 0.0);
        let lift = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), None);
        assert!(lift.drag_started_this_frame, "{dock:?}");
        let carry = lift.edge_carry.expect("the first drag frame uses the full pet");
        assert_eq!(carry.sprite.width(), 320.0);
        assert!(canvas.contains_rect(carry.visible), "{dock:?}: {carry:?}");
        assert_eq!(lift.hit_snapshot.cat_rect_px, rect_to_px(carry.sprite, 1.0));
        assert_eq!(lift.hit_snapshot.cat_mask.bits, stage.current_mask.bits);
        assert_eq!(settings.edge_dock, Some(dock));

        let held = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), Some(true));
        assert!(held.dragging_window);
        assert_eq!(held.edge_carry.unwrap().sprite, carry.sprite);
        let release = run(vec![], Some(pulled), Some(false));
        assert!(release.drag_ended_this_frame && !release.dragging_window);
        assert_eq!(release.edge_carry.unwrap().sprite, carry.sprite);
        let no_restart = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), None);
        assert!(!no_restart.dragging_window, "丢失鼠标松开事件后不应重新开始拖拽");
        let restored_peek = run(vec![button(pulled, false)], None, None);
        assert_eq!(restored_peek.hit_snapshot.cat_rect_px, peek.hit_snapshot.cat_rect_px);

        let work = (-1680, -140, 0, 890);
        for ppp in [0.65, 1.0, 1.5] {
            let from = carry.window_origin((-880, 300), ppp);
            for (cx, cy) in [(-1679, 200), (-1, 200), (-850, 889), (15, 200)] {
                let to = carry.window_origin((cx, cy), ppp);
                assert_eq!((to.0 - from.0, to.1 - from.1), (cx + 880, cy - 300),
                    "{dock:?}: 靠边或跨屏时，拖住的进宝应完整跟随鼠标位移");
            }
            let cat_x = stage.behavior.x as f32;
            let origin = carry.window_origin((-880, 300), ppp);
            let drop_vp = carry.drop_viewport(cat_x, false, vp.width, vp.height);
            let (desktop, _) = reanchor_after_desktop_drag(
                origin, drop_vp, cat_x, false, false, ppp, work,
            );
            let held_x = origin.0 as f32 + carry.sprite.center().x * ppp;
            let held_y = origin.1 as f32 + (carry.sprite.top() + 300.0) * ppp;
            assert!((desktop[0] + cat_x * ppp - held_x).abs() <= 1.0);
            assert!((desktop[1] + WORLD_GROUND_Y * ppp - held_y).abs() <= 1.0);
        }
    }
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
                .chunks_exact(4)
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
fn new_cat_actions_play_once_and_connect_to_other_poses() {
    let paths = AssetPaths::discover().expect("应能发现进宝动作资产目录");
    assert!(
        paths.motion_jb6.is_none() || paths.keys_dir.is_dir(),
        "不依赖 280MB motion.jb6 即可独立加载原动图资产"
    );
    let atlas = Jb6Atlas::load(&paths).expect("应成功加载全部新连贯原动图清晰画格");
    assert_eq!(atlas.total_frames, 206 + pawkit_pet::window_perch::FRAME_COUNT + pawkit_pet::window_perch::CLIMB_FRAMES);
    assert_eq!(
        SittingAction::ALL.len(),
        4,
        "端坐原动图应包含 PetHead / Blink / HeadTilt / RaisePaw 共 4 种端坐动作"
    );
    for sa in SittingAction::ALL {
        assert!(
            atlas.has_clip(sa.clip_name()),
            "keys 应完整包含原动图动作 {}",
            sa.clip_name()
        );
        assert_eq!(
            atlas.clips[sa.clip_name()].frame_count(),
            sa.frame_durations_ms().len()
        );
    }

    // 验证纯 Rust GIF89a 直读解码器（逐帧解码 resources/actions 全部 10 份内置 v1 源 GIF 且自动 1px 抗锯齿）
    let raw_gif_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("resources")
        .join("actions");
    assert!(raw_gif_dir.is_dir(), "应存在内置 resources/actions 源 GIF 目录");
    {
        for (file, exp_fc) in [
            ("01-sit-blink.gif", 7usize),
            ("02-sleep-breathe.gif", 5usize),
            ("03-walk-right.gif", 16usize),
            ("04-wake-to-stand.gif", 8usize),
            ("05-stretch.gif", 16usize),
            ("06-groom.gif", 16usize),
            ("07-play.gif", 8usize),
            ("08-roll.gif", 8usize),
            ("09-petted-head.gif", 8usize),
            ("10-eat.gif", 8usize),
        ] {
            let clip = Jb6Atlas::load_gif_clip(&raw_gif_dir.join(file), file, &atlas.landmarks)
                .unwrap_or_else(|e| panic!("纯 Rust GIF 解码器应直接解码 {file}: {e}"));
            assert_eq!(clip.frame_count(), exp_fc, "{file} 帧数应与源 GIF 一致");
            for (fi, fr) in clip.frames.iter().enumerate() {
                let semi = fr
                    .pixels
                    .chunks_exact(4)
                    .filter(|px| (25..=220).contains(&px[3]))
                    .count();
                assert!(
                    semi <= 1450,
                    "{file} 第 {fi} 帧抗锯齿边缘半透明像素过多: semi={semi}"
                );
            }
        }
    }

    let mut b = Behavior::new(2026, Personality::Playful);
    b.automatic = false;
    b.request(Activity::FrontSit);
    let mut stage = StageEvaluator::new(atlas, b);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit) {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let mut max_semi_pixels = 0usize;

    // 1. 逐一触发端坐原动图（PetHead / Blink）：验证 100% 原始离散画格锐利度、单次播放一遍即回归安静端坐停顿
    for sa in SittingAction::ALL {
        let count_before = stage.behavior.sitting_action_count;
        stage.behavior.request_sitting_action(sa);
        assert_eq!(stage.behavior.phase, Phase::Performing);
        assert_eq!(stage.behavior.active_sitting_action, Some(sa));
        assert_eq!(
            recommended_repaint_interval(&stage, false, false, Pomodoro::Idle, false),
            Duration::ZERO,
            "{:?} 单次动作播放期间应直通 60Hz/165Hz 满帧刷新",
            sa
        );

        let fc = stage.atlas.clips[sa.clip_name()].frame_count();
        let key_frames: Vec<_> = (0..fc)
            .map(|k| stage.atlas.key_frame(sa.clip_name(), k, false))
            .collect();
        let fs0 = stage.atlas.key_frame("frontsit", 0, false);
        let mut seen_keys = vec![false; fc];

        let mut frames = 0usize;
        while stage.behavior.phase != Phase::Rest {
            stage.step_frame(1.0 / 60.0, None, false);
            frames += 1;
            let semi = stage
                .current_pixels
                .chunks_exact(4)
                .filter(|px| (25..=220).contains(&px[3]))
                .count();
            max_semi_pixels = max_semi_pixels.max(semi);

            if stage.behavior.phase == Phase::Performing {
                let mut matched_exact = pixel_diff(&stage.current_pixels, &fs0.pixels) < 1e-6;
                for (k, kf) in key_frames.iter().enumerate() {
                    if pixel_diff(&stage.current_pixels, &kf.pixels) < 1e-6 {
                        seen_keys[k] = true;
                        matched_exact = true;
                    }
                }
                assert!(
                    matched_exact,
                    "{:?} 第 {frames} 帧必须 100% 精确等于原动图关键帧（零光流模糊/零叠化）",
                    sa
                );
            }
            assert!(frames < 400, "{:?} 单次播放不应死循环", sa);
        }
        assert!(
            seen_keys.iter().all(|&v| v),
            "{:?} 应完整播放全部 {fc} 帧原动图序列: {:?}",
            sa,
            seen_keys
        );

        assert_eq!(stage.behavior.sitting_action_count, count_before + 1);
        assert_eq!(stage.behavior.current, Activity::FrontSit);
        assert_eq!(stage.behavior.active_sitting_action, None);
        // 播完后继续推进 3 秒，确认乖乖保持安静端坐停顿，绝不自动重播
        let stationary_ref = stage.current_pixels.clone();
        for _ in 0..180 {
            stage.step_frame(1.0 / 60.0, None, false);
            assert_eq!(stage.behavior.phase, Phase::Rest);
            assert!(pixel_diff(&stationary_ref, &stage.current_pixels) < 1e-6);
        }
    }

    // 2. 验证从猫窝熟睡唤起和表演途中切换进食、洗脸或伸懒腰的衔接。
    stage.behavior.request(Activity::BedSleep);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep) {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    // 从猫窝熟睡唤起撒娇：自动起身走去落座 -> 单次眯眼蹭蹭 -> 安静停顿
    let before_pet = stage.behavior.sitting_action_count;
    stage
        .behavior
        .request_sitting_action(SittingAction::PetHead);
    let mut guard = 0usize;
    while !(stage.behavior.phase == Phase::Rest
        && stage.behavior.sitting_action_count == before_pet + 1)
    {
        stage.step_frame(1.0 / 60.0, None, false);
        guard += 1;
        assert!(guard < 2400);
    }

    // 动作中途连续打断：眯眼蹭蹭中途切慢眨眼 -> 中途切舔毛 -> 慢眨眼中途切伸懒腰 -> 眯眼蹭蹭中途切吃猫粮
    let mut track_step = |stage: &mut StageEvaluator| {
        stage.step_frame(1.0 / 60.0, None, false);
        let semi = stage
            .current_pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        max_semi_pixels = max_semi_pixels.max(semi);
    };
    stage
        .behavior
        .request_sitting_action(SittingAction::PetHead);
    for _ in 0..60 {
        track_step(&mut stage);
    }
    stage.behavior.request_sitting_action(SittingAction::Blink);
    for _ in 0..80 {
        track_step(&mut stage);
    }
    stage.behavior.request_gesture(false); // 打断进入 Grooming
    for _ in 0..90 {
        track_step(&mut stage);
    }
    stage.behavior.request_sitting_action(SittingAction::Blink);
    let mut blk_wait = 0usize;
    while stage.behavior.phase != Phase::Performing {
        track_step(&mut stage);
        blk_wait += 1;
        assert!(blk_wait < 900);
    }
    for _ in 0..60 {
        track_step(&mut stage);
    }
    stage.behavior.request_gesture(true); // 打断进入 Stretching
    let mut str_wait = 0usize;
    while stage.behavior.phase != Phase::Rest {
        track_step(&mut stage);
        str_wait += 1;
        assert!(str_wait < 1200);
    }
    stage
        .behavior
        .request_sitting_action(SittingAction::PetHead);
    for _ in 0..60 {
        track_step(&mut stage);
    }
    stage.behavior.request(Activity::Eat);
    let mut eat_wait = 0usize;
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Eat) {
        track_step(&mut stage);
        eat_wait += 1;
        assert!(eat_wait < 1200);
    }

    assert!(
        max_semi_pixels <= 1450,
        "原动图动作播放期间不应出现半透明叠化重影: max_semi={max_semi_pixels}"
    );

    // 3. 验证趴卧 (Crouch) 5.6s 微幅胸背呼吸起伏（保持底部接地脚垫稳定）
    stage.behavior.request(Activity::Crouch);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Crouch) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    let crouch_base = stage.atlas.key_frame("crouch", 0, false);
    let mut max_breath_diff = 0.0f64;
    for _ in 0..340 {
        stage.step_frame(1.0 / 60.0, None, false);
        max_breath_diff = max_breath_diff.max(pixel_diff(&crouch_base.pixels, &stage.current_pixels));
        for y in 236..256 {
            let row = y * 256 * 4;
            assert_eq!(
                &stage.current_pixels[row..row + 256 * 4],
                &crouch_base.pixels[row..row + 256 * 4],
                "趴卧呼吸时底部接地毛发 y={y} 必须稳固不漂移"
            );
        }
    }
    assert!(
        max_breath_diff > 0.015 && max_breath_diff < 0.25,
        "趴卧应具备微幅自然呼吸起伏: max_breath_diff={max_breath_diff:.4}"
    );

    // 4. 验证地上睡觉 -> 慢眨眼（Blink）原地丝滑苏醒：绝不绕行侧面四脚站立（Rising/Standing/Lowering），<= 1.25s 进入动作
    stage.behavior.set_compact_mode(false);
    stage.behavior.request(Activity::GroundSleep);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::GroundSleep) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    stage.behavior.request_sitting_action(SittingAction::Blink);
    let mut wake_frames = 0usize;
    while stage.behavior.phase != Phase::Performing {
        stage.step_frame(1.0 / 60.0, None, false);
        wake_frames += 1;
        assert!(
            !matches!(
                stage.behavior.phase,
                Phase::Rising | Phase::Standing | Phase::Lowering
            ),
            "地上睡觉原地苏醒应经 wake-to-stand 坐起枢纽，绝不应绕行四脚站立阶段: {:?}",
            stage.behavior.phase
        );
        let semi = stage
            .current_pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        assert!(semi <= 1450, "苏醒桥接期间不应产生半透明叠化幻影: semi={semi}");
        assert!(wake_frames <= 125, "原地苏醒进入端坐动作耗时过长: {wake_frames} 帧");
    }
    assert_eq!(stage.behavior.active_sitting_action, Some(SittingAction::Blink));

    // 5. 验证动作播放中途切换另一动作（PetHead 中段 -> Blink）先平滑回正，不硬切瞬移
    stage
        .behavior
        .request_sitting_action(SittingAction::PetHead);
    for _ in 0..24 {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    stage.behavior.request_sitting_action(SittingAction::Blink);
    let mut switch_guard = 0usize;
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit) {
        stage.step_frame(1.0 / 60.0, None, false);
        let semi = stage
            .current_pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        assert!(semi <= 1450, "中途回正切换期间不应产生半透明叠化幻影: semi={semi}");
        switch_guard += 1;
        assert!(switch_guard < 500);
    }

    // 6. 验证 v1 规范桥接动图 (`wake-to-stand`) 与饮水/玩耍/端坐往返
    for &clip_name in &pawkit::config::BRIDGE_CLIPS {
        assert!(
            stage.atlas.has_clip(clip_name),
            "应已内置加载规范化桥接动图: {clip_name}"
        );
    }

    stage.behavior.request(Activity::GroundSleep);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::GroundSleep) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    stage.trigger_drink();
    let mut saw_drinking = false;
    for _ in 0..1600 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.drinking_active {
            saw_drinking = true;
        }
        if saw_drinking && stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert!(saw_drinking, "存在 eat 动图时应完整执行走到水碗低头喝水动画");

    stage.behavior.request(Activity::Play);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play) {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    stage.behavior.request(Activity::FrontSit);
    while !(stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit) {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    println!(
        "[OriginalGifActions] 10 v1 GIFs (13 clips, 116 frames) verified! fallback=0, max_semi={max_semi_pixels}, crouch_breath={max_breath_diff:.4}, wake_frames={wake_frames}"
    );
}

#[test]
fn canonical_five_hub_showcase_flows_stationary_props_and_runtime_resilience() {
    use pawkit::pet::behavior::{
        CanonicalPose, WalkStage, EAT_STATION_X, PLAY_STATION_X, WATER_STATION_X,
    };
    use pawkit::shell::native_stage::{clamp_stage_rect_to_work_area, COMPACT_STAGE_W, FULL_STAGE_W};
    use pawkit::ui::stage_view::stationary_prop_rects;

    let paths = AssetPaths::discover().expect("应发现进宝资产目录");
    let atlas = Jb6Atlas::load(&paths).expect("应成功加载 202 帧连贯动作图集与独立水碗");
    assert_eq!(atlas.total_frames, 206 + pawkit_pet::window_perch::FRAME_COUNT + pawkit_pet::window_perch::CLIMB_FRAMES);
    let wb = atlas.water_bowl.as_ref().expect("应加载独立水碗 water_bowl.png");
    assert_eq!((wb.width, wb.height), (93, 55));

    let mut b = Behavior::new(20261115, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    // ==================== 1. 样板核心流程：睡觉 → 醒来坐起 → 伸懒腰 → 站起来 → 散步 → 停下坐稳 ====================
    stage.behavior.request(Activity::GroundSleep);
    for _ in 0..3000 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::GroundSleep {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }
    assert_eq!(stage.canonical_pose(), CanonicalPose::CurledSleep);

    stage.behavior.request_wake_stroll_showcase();
    let mut clip_trace: Vec<String> = Vec::new();
    let mut saw_walk_stages = [false; 3];
    let mut max_showcase_semi = 0usize;
    let mut prev_x = stage.behavior.x;
    let mut prev_gait = stage.behavior.gait_time;
    let mut cruise_samples = 0usize;

    for _ in 0..3000 {
        let pre_phase = stage.behavior.phase;
        let pre_walk_stage = stage.behavior.walk_stage;
        stage.step_frame(1.0 / 60.0, None, false);
        let dx = (stage.behavior.x - prev_x).abs();

        // 非行走阶段（含醒来坐起、起身、站稳、落座、静息）身体横坐标必须绝对静止（0 滑移）
        if pre_phase != Phase::Walking && stage.behavior.phase != Phase::Walking {
            assert!(
                dx < 1e-6,
                "非行走阶段 {pre_phase:?}->{:?} 身体位置不应漂移: dx={dx}",
                stage.behavior.phase
            );
        }
        if stage.behavior.phase == Phase::Walking {
            match stage.behavior.walk_stage {
                WalkStage::Starting => saw_walk_stages[0] = true,
                WalkStage::Cruising => {
                    saw_walk_stages[1] = true;
                    if pre_phase == Phase::Walking
                        && pre_walk_stage == WalkStage::Cruising
                        && dx > 0.1
                    {
                        let dg = (stage.behavior.gait_time - prev_gait)
                            .rem_euclid(1.76);
                        let expected_dg = (dx / 56.0) * 1.76;
                        assert!(
                            (dg - expected_dg).abs() < 0.015,
                            "巡航步频必须与真实屏幕位移严格锁定以消除滑步: dg={dg:.4}, expected={expected_dg:.4}"
                        );
                        cruise_samples += 1;
                    }
                }
                WalkStage::Stopping => saw_walk_stages[2] = true,
            }
        }
        prev_x = stage.behavior.x;
        prev_gait = stage.behavior.gait_time;

        if let Some((cname, _)) = stage.current_clip_tag() {
            let base = cname.strip_suffix("-left").unwrap_or(&cname).to_string();
            if clip_trace.last() != Some(&base) {
                clip_trace.push(base);
            }
        }
        let semi = stage
            .current_pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        max_showcase_semi = max_showcase_semi.max(semi);

        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Stroll {
            break;
        }
    }

    assert_eq!(stage.behavior.phase, Phase::Rest);
    assert_eq!(stage.behavior.current, Activity::Stroll);
    assert_eq!(stage.canonical_pose(), CanonicalPose::FrontSit);
    assert!(
        saw_walk_stages == [true, true, true] && cruise_samples >= 20,
        "样板流程应完整经历迈步加速(Starting)、步幅锁定巡航(Cruising)与收步停稳(Stopping): stages={saw_walk_stages:?}, cruise={cruise_samples}"
    );
    // 验证样板流程严格按预期连接全部关键过渡动图
    let expected_chain = [
        "wake-to-sit",
        "stretch",
        "sit-to-stand",
        "stand-to-walk",
        "walk",
        "stop-to-sit",
        "frontsit",
    ];
    let mut cursor = 0usize;
    for seen in &clip_trace {
        if cursor < expected_chain.len() && seen == expected_chain[cursor] {
            cursor += 1;
        }
    }
    assert_eq!(
        cursor,
        expected_chain.len(),
        "样板流程动作序列应严格命中 [wake-to-sit -> stretch -> sit-to-stand -> stand-to-walk -> walk -> stop-to-sit -> frontsit]，实际轨迹: {clip_trace:?}"
    );
    assert!(
        max_showcase_semi <= 1450,
        "样板全流程应保持清晰抗锯齿边缘、零半透明叠化重影: max_semi={max_showcase_semi}"
    );

    // ==================== 2. 喝水 / 吃饭 / 玩耍完整接入 + 独立物件零跳动 + 180° 踏步调头 ====================
    let (bed_r0, bowl_r0, wb_r0, yarn_r0) = stationary_prop_rects(false, stage.ball_x);

    // (a) 走到水碗前 → 低头多口喝水 → 半途打断优雅抬头 → 走去食碗吃饭
    stage.behavior.request(Activity::Drink);
    let mut drink_frames_seen: Vec<usize> = Vec::new();
    for _ in 0..2500 {
        stage.step_frame(1.0 / 60.0, None, false);
        let (bed_r, bowl_r, wb_r, yarn_r) = stationary_prop_rects(false, stage.ball_x);
        assert_eq!(bed_r, bed_r0, "猫窝坐标绝不随猫走动跳变");
        assert_eq!(bowl_r, bowl_r0, "食碗坐标绝不随猫走动跳变");
        assert_eq!(wb_r, wb_r0, "水碗坐标绝不随猫走动跳变");
        assert_eq!(yarn_r, yarn_r0, "非拨球时刻毛线球坐标绝不随猫走动跳变");

        if stage.behavior.drinking_active {
            if let Some((cname, fidx)) = stage.current_clip_tag() {
                if cname == "drink" && drink_frames_seen.last().copied() != Some(fidx) {
                    drink_frames_seen.push(fidx);
                }
            }
        }
        if !drink_frames_seen.is_empty() && stage.behavior.phase == Phase::Rest {
            break;
        }
    }
    assert!(
        (stage.behavior.x - WATER_STATION_X).abs() < 0.5,
        "进宝应精准停在水碗工位前: x={}",
        stage.behavior.x
    );
    assert!(
        drink_frames_seen.len() == 13
            && drink_frames_seen.first() == Some(&0)
            && drink_frames_seen.contains(&5)
            && drink_frames_seen.contains(&6)
            && drink_frames_seen.contains(&12)
            && drink_frames_seen.last() == Some(&12),
        "喝水应完整播放专用连贯『端坐(0)→低头(1..2)→多口舔水(3..9)→抬头(10..11)→端坐(12)』13 帧序列: {drink_frames_seen:?}"
    );

    // 验证低头舔水半途切换去吃饭时，先抬头收尾再起身走向食碗
    stage.trigger_drink();
    for _ in 0..90 {
        stage.step_frame(1.0 / 60.0, None, false);
        if let Some((cname, fidx)) = stage.current_clip_tag() {
            if cname == "drink" && fidx >= 4 {
                break;
            }
        }
    }
    stage.behavior.request(Activity::Eat);
    let mut saw_head_lift_winddown = false;
    let mut saw_eat_arrived = false;
    for _ in 0..2500 {
        stage.step_frame(1.0 / 60.0, None, false);
        if let Some((cname, fidx)) = stage.current_clip_tag() {
            if stage.behavior.phase == Phase::Preparing && cname == "drink" && (10..=12).contains(&fidx) {
                saw_head_lift_winddown = true;
            }
            if stage.behavior.phase == Phase::Rest
                && stage.behavior.current == Activity::Eat
                && cname == "eat"
            {
                saw_eat_arrived = true;
                break;
            }
        }
    }
    assert!(saw_head_lift_winddown, "喝水中途打断应先抬头收尾而非直接瞬跳");
    assert!(saw_eat_arrived, "到达食碗应平滑进入 eat 俯身进食");
    assert!((stage.behavior.x - EAT_STATION_X).abs() < 0.5);

    // (b) 走去玩毛线球，且在半途反向切回猫窝，验证原地 180° 经端坐衔接转身的零滑移
    stage.behavior.request(Activity::Play);
    for _ in 0..600 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Walking
            && stage.behavior.walk_stage == WalkStage::Cruising
            && stage.behavior.x > 460.0
        {
            break;
        }
    }
    assert_eq!(stage.behavior.phase, Phase::Walking);
    stage.behavior.request(Activity::BedSleep);
    let mut saw_turn_180 = false;
    for _ in 0..3000 {
        let pre_x = stage.behavior.x;
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Standing && stage.behavior.is_standing_turning().0 {
            saw_turn_180 = true;
            assert!(
                (stage.behavior.x - pre_x).abs() < 1e-6,
                "180° 原地踏步调头期间绝不应横向滑移"
            );
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
            break;
        }
    }
    assert!(saw_turn_180, "行进中反向改道应执行停步 + 原地 180° 转身");

    // 验证玩毛线球完整接入
    stage.behavior.request(Activity::Play);
    let mut saw_play_arrived = false;
    for _ in 0..3000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play {
            saw_play_arrived = true;
            break;
        }
    }
    assert!(saw_play_arrived && (stage.behavior.x - PLAY_STATION_X).abs() < 0.5);

    // ==================== 3. 打断规则、拖动暂停、全屏恢复与多屏多缩放稳定性验证 ====================
    // (a) 悬停时端坐小动作继续播放，到安静端坐后才恢复顺毛。
    stage.behavior.request_sitting_action(SittingAction::PetHead);
    for _ in 0..180 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Performing {
            break;
        }
    }
    for _ in 0..25 {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    assert_eq!(stage.behavior.phase, Phase::Performing);
    let face = stage.atlas.clips["frontsit"].frames[0].landmark.face;
    let head_pt = [
        stage.behavior.x - 160.0 + face[0] as f64 * 1.25,
        stage.behavior.y - 300.0 + (face[1] as f64 - 10.0) * 1.25,
    ];
    for i in 0..45 {
        let sway = (i as f64 * 0.25).sin() * 8.0;
        stage.step_frame(1.0 / 60.0, Some([head_pt[0] + sway, head_pt[1]]), false);
        assert_eq!(stage.behavior.phase, Phase::Performing);
        assert!(!stage.petting.engaged);
    }
    for _ in 0..600 {
        stage.step_frame(1.0 / 60.0, Some(head_pt), false);
        if stage.behavior.phase == Phase::Rest && stage.petting.engaged {
            break;
        }
    }
    assert_eq!(stage.behavior.phase, Phase::Rest);
    assert!(stage.petting.engaged, "小动作播放完毕后应恢复顺毛");
    // 松开鼠标让抚摸形变回弹归零
    for _ in 0..60 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    // (b) 睡觉时被抚摸：先迷糊微抬小脑袋（连续亚像素形变零跳帧），保持身体静止绝不跳到坐姿/站姿，松手后缩回酣睡；唤醒时按序经 wake-to-stand 抬头坐起
    stage.behavior.request(Activity::GroundSleep);
    for _ in 0..2500 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::GroundSleep {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }
    let sleep_x = stage.behavior.x;
    let sleep_y = stage.behavior.y;
    let sleep_face = stage.atlas.clips["sleep"].frames[0].landmark.face;
    let sleep_head_pt = [
        sleep_x - 160.0 + sleep_face[0] as f64 * 1.25,
        sleep_y - 300.0 + sleep_face[1] as f64 * 1.25,
    ];
    let mut prev_sleep_pixels = stage.current_pixels.clone();
    let mut prev_sleep_pose =
        stage.atlas.sample_clip("sleep", stage.behavior.pose_time(), false, false, false);
    let mut max_drowsy_diff = 0.0f64;
    for i in 0..60 {
        let sway = (i as f64 * 0.3).sin() * 9.0;
        stage.step_frame(
            1.0 / 60.0,
            Some([sleep_head_pt[0] + sway, sleep_head_pt[1]]),
            false,
        );
        assert_eq!(stage.behavior.current, Activity::GroundSleep);
        assert_eq!(stage.behavior.phase, Phase::Rest);
        assert!((stage.behavior.x - sleep_x).abs() < 1e-6 && (stage.behavior.y - sleep_y).abs() < 1e-6);
        let sleep_pose =
            stage.atlas.sample_clip("sleep", stage.behavior.pose_time(), false, false, false);
        let touch_delta = pixel_diff(&prev_sleep_pixels, &stage.current_pixels)
            - pixel_diff(&prev_sleep_pose.pixels, &sleep_pose.pixels);
        assert!(touch_delta < 0.35, "睡姿上的抚摸反馈发生额外跳变: {touch_delta:.4}");
        max_drowsy_diff = max_drowsy_diff.max(pixel_diff(&sleep_pose.pixels, &stage.current_pixels));
        prev_sleep_pixels = stage.current_pixels.clone();
        prev_sleep_pose = sleep_pose;
        if let Some((cname, _)) = stage.current_clip_tag() {
            assert!(
                !(cname == "frontsit" || cname.starts_with("wake-to-sit") || cname.starts_with("wake-to-stand")),
                "睡觉抚摸不应突兀跳变到端坐或站姿: {cname}"
            );
        }
    }
    assert!(
        stage.drowsy_head_lift > 0.80 && max_drowsy_diff > 0.06,
        "睡觉被摸时应展现迷糊微抬小脑袋形变反应: lift={:.3}, diff={max_drowsy_diff:.4}",
        stage.drowsy_head_lift
    );
    for _ in 0..80 {
        stage.step_frame(1.0 / 60.0, None, false);
    }
    assert!(
        stage.current_clip_tag().is_some_and(|(c, _)| c == "sleep"),
        "松手后应平滑缩回睡姿继续睡觉: {:?}",
        stage.current_clip_tag()
    );
    // 再验证睡觉时若被主动唤醒去端坐，必先经 wake-to-sit 的抬头过渡再坐起，绝不直跳站姿
    stage.behavior.request(Activity::FrontSit);
    let mut saw_wake_head_lift = false;
    for _ in 0..200 {
        stage.step_frame(1.0 / 60.0, None, false);
        if let Some((cname, fidx)) = stage.current_clip_tag() {
            if cname == "wake-to-sit" && (1..=6).contains(&fidx) {
                saw_wake_head_lift = true;
            }
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit {
            break;
        }
    }
    assert!(saw_wake_head_lift, "从睡姿唤醒应先经过 wake-to-sit 迷糊抬头再坐稳");

    // (c) 窗口拖拽暂停/恢复 + 全屏隐藏长间隔恢复防跳帧
    stage.behavior.request(Activity::Eat);
    for _ in 0..400 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Walking && stage.behavior.speed > 25.0 {
            break;
        }
    }
    let drag_freeze_x = stage.behavior.x;
    for _ in 0..60 {
        stage.step_frame(1.0 / 60.0, Some([300.0, 220.0]), true);
        assert!(
            (stage.behavior.x - drag_freeze_x).abs() < 1e-6,
            "拖拽窗口移动时，窗口内猫咪应暂停走动保持位置稳定"
        );
    }
    // 松开拖拽 + 模拟全屏游戏隐藏 45 秒后恢复的超大单帧 dt，验证不越界不崩坏
    stage.step_frame(45.0, None, false);
    assert!((130.0..=670.0).contains(&stage.behavior.x));
    for _ in 0..2000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Eat {
            break;
        }
    }
    assert_eq!(stage.behavior.current, Activity::Eat);

    // (d) 多屏幕（含左侧负坐标副屏 -1920..0 与 4K 高分屏）及 65%..125% 舞台缩放 × DPI 边界钳制验证
    for &(wa_l, wa_t, wa_r, wa_b) in &[
        (0, 0, 1920, 1040),
        (-1920, -120, 0, 960),
        (1920, 0, 5760, 2100),
        (0, 0, 1366, 728),
    ] {
        for &stage_scale in &[0.65f32, 0.85, 1.0, 1.15, 1.25] {
            for &os_dpi in &[1.0f32, 1.25, 1.5, 2.0] {
                let ppp = stage_scale * os_dpi;
                for &compact in &[false, true] {
                    let lw = if compact { COMPACT_STAGE_W } else { FULL_STAGE_W };
                    let w = (lw * ppp).round() as i32;
                    let h = (470.0 * ppp).round() as i32;
                    for &(raw_x, raw_y) in &[(-99999, -99999), (99999, 99999), (wa_l + 100, wa_t + 80)] {
                        let (cx, cy) = clamp_stage_rect_to_work_area(
                            raw_x, raw_y, w, h, compact, ppp, wa_l, wa_t, wa_r, wa_b,
                        );
                        // 猫咪中心点物理坐标必须始终落在当前屏幕工作区内部
                        let cat_center_px = cx + ((if compact { 180.0 } else { 400.0 }) * ppp) as i32;
                        let cat_foot_py = cy + ((140.0 + 286.0) * ppp) as i32;
                        if wa_r - wa_l >= 400 {
                            assert!(
                                cat_center_px >= wa_l && cat_center_px <= wa_r,
                                "多屏/多缩放下猫中心越出工作区: cx={cx}, cat_x={cat_center_px}, wa={wa_l}..{wa_r}, ppp={ppp}"
                            );
                        }
                        if wa_b - wa_t >= 350 {
                            assert!(
                                cat_foot_py >= wa_t && cat_foot_py <= wa_b + 44,
                                "多屏/多缩放下猫落脚点越出工作区: cy={cy}, foot_y={cat_foot_py}, wa={wa_t}..{wa_b}, ppp={ppp}"
                            );
                        }
                    }
                }
            }
        }
    }

    println!(
        "[Canonical5HubShowcase] Flagship sleep->wake->stand->stroll->sit + Drink/Eat/Play + 0.0px stationary props + drowsy sleep pet + drag/fullscreen/DPI verified!"
    );
}

#[test]
fn stage_typography_clarity_contrast_and_65pct_scale_non_clipping() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{COMPACT_STAGE_H, COMPACT_STAGE_W, FULL_STAGE_W};
    use pawkit::ui::theme::{
        SettingsPalette, Weight, stage_font, stage_ui_scale, COCOA_TEXT, CREAM_CARD, MUTED_TEXT,
        OATMEAL_BG,
    };

    fn wcag_luminance(c: egui::Color32) -> f64 {
        let lin = |u: u8| {
            let s = u as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    fn contrast_ratio(a: egui::Color32, b: egui::Color32) -> f64 {
        let (l1, l2) = (wcag_luminance(a), wcag_luminance(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    // 1. 验证舞台与双色设置面板文字对比度全面达到 WCAG AA+/AAA 级
    let cr_stage_main = contrast_ratio(COCOA_TEXT, CREAM_CARD);
    let cr_stage_muted = contrast_ratio(MUTED_TEXT, OATMEAL_BG);
    let light_pal = SettingsPalette::cream_light();
    let dark_pal = SettingsPalette::mocha_dark();
    let cr_light_muted = contrast_ratio(light_pal.muted, light_pal.card_bg);
    let cr_dark_muted = contrast_ratio(dark_pal.muted, dark_pal.card_bg);
    assert!(
        cr_stage_main >= 12.0,
        "舞台主文字对比度必须达到 AAA 级 (>=12.0): 实际 {cr_stage_main:.2}"
    );
    assert!(
        cr_stage_muted >= 4.8 && cr_light_muted >= 5.0 && cr_dark_muted >= 5.5,
        "舞台与深浅设置本的次要说明字对比度均须 >=4.8: stage={cr_stage_muted:.2}, light={cr_light_muted:.2}, dark={cr_dark_muted:.2}"
    );

    // 2. 验证在任意舞台缩放（尤其 65% 小猫模式）下，桌面状态条与底部胶囊文字始终保持 >=13.0 原生 pt 清晰大字
    for &scale in &[0.65f32, 0.75, 0.85, 1.0, 1.15, 1.25] {
        let ui_s = stage_ui_scale(scale);
        let pill_fid = stage_font(12.2, Weight::Semibold, ui_s);
        let cap_fid = stage_font(12.6, Weight::Semibold, ui_s);
        let eff_pill_pt = pill_fid.size * scale;
        let eff_cap_pt = cap_fid.size * scale;
        assert!(
            eff_pill_pt >= 13.0 && eff_cap_pt >= 13.3,
            "scale={scale} 下底部胶囊与状态条真实字号过小: pill={eff_pill_pt:.2}pt, cap={eff_cap_pt:.2}pt"
        );
    }

    // 3. 在 65% 小猫缩放 × 100% / 150% 系统 DPI 下全量运行无头舞台，验证零越界裁切与零猫头遮挡
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-typo-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2028, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);
    for _ in 0..8 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let mut settings = Settings::default();
    settings.stage_scale = 0.65;
    settings.office_mode = false;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-14");
    daily.todos.push(TodoItem::new("给进宝添纯净水".into(), 0));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 14, 15, 20, 0).unwrap();

    for &os_dpi in &[1.0f32, 1.5] {
        let ppp = settings.stage_scale * os_dpi;
        for &compact in &[false, true] {
            settings.compact_mode = compact;
            settings.edge_dock = None;
            stage.behavior.set_compact_mode(compact);
            stage.step_frame(1.0 / 60.0, Some([stage.behavior.x, stage.behavior.y - 80.0]), false);

            let sw_pt = if compact { COMPACT_STAGE_W } else { FULL_STAGE_W };
            let sh_pt = COMPACT_STAGE_H;
            let sw_px = (sw_pt * ppp).round() as i32;
            let sh_px = (sh_pt * ppp).round() as i32;
            let ox = if compact {
                pawkit::shell::native_stage::COMPACT_X_OFFSET
            } else {
                0.0
            };
            let hover_cursor = Some(egui::pos2(
                stage.behavior.x as f32 + ox,
                stage.behavior.y as f32 + 140.0 - 80.0,
            ));

            // (a) 悬停耳边状态胶囊 + 专注徽章 + 猫爪软垫（无底部 5 胶囊栏）
            let mut active_drawer = None;
            let mut bubble = None;
            let mut snap_hover = None;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(sw_pt, sh_pt),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let hover_full = ctx.run(raw.clone(), |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Focusing {
                        total_secs: 1500,
                        remaining: 1234.0,
                    },
                    1800.0,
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
                    hover_cursor,
                );
                snap_hover = Some(out.hit_snapshot);
            });
            fn collect_hover_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
                    egui::epaint::Shape::Vec(v) => {
                        for s in v {
                            collect_hover_texts(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut hover_texts = Vec::new();
            for cs in &hover_full.shapes {
                collect_hover_texts(&cs.shape, &mut hover_texts);
            }
            for forbidden in ["动作", "饮水", "收纳", "贴边", "设置"] {
                assert!(
                    !hover_texts.iter().any(|t| t == forbidden),
                    "桌面悬停不得再出现旧底部胶囊按钮 {forbidden:?}: {hover_texts:?}"
                );
            }
            let snap_hover = snap_hover.unwrap();
            assert!(
                snap_hover.ui_rects_px.len() >= 2,
                "65% 缩放悬停时应生成猫爪软垫与专注徽章交互区"
            );
            for &(l, t, r, b_px) in &snap_hover.ui_rects_px {
                assert!(
                    l >= -2 && t >= -2 && r <= sw_px + 2 && b_px <= sh_px + 2,
                    "65% 缩放下猫爪/徽章越出窗口: compact={compact}, ppp={ppp}, rect=({l},{t},{r},{b_px}) vs {sw_px}x{sh_px}"
                );
            }

            // (b) 65% 缩放下的大字号头顶消息气泡（含主标题 + 副标题 + 按钮）零遮挡猫耳、零越顶边界
            let mut b_test = Some(SpeechBubble {
                title: "该喝口温水啦~".into(),
                body: "进宝陪你小小抿一口补充水分".into(),
                action_label: Some("+ 喝一杯".into()),
                action: Some(BubbleAction::DrinkWater),
                remaining_secs: 8.0,
                is_messenger_alert: false,
            });
            let mut snap_b = None;
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    let out = renderer.render(
                        ctx,
                        now,
                        &stage,
                        &settings,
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
                        &mut b_test,
                        None,
                    );
                    snap_b = Some(out.hit_snapshot);
                });
            }
            let snap_b = snap_b.unwrap();
            let b_rect = *snap_b.ui_rects_px.last().unwrap();
            let (_, cat_t, _, cat_b) = snap_b.cat_rect_px;
            let ear_top_px = cat_t
                + ((cat_b - cat_t) as f32 * stage.current_mask.top_opaque_v().unwrap()).round()
                    as i32;
            assert!(
                b_rect.0 >= 0 && b_rect.1 >= 0 && b_rect.2 <= sw_px,
                "65% 缩放下大字气泡越出窗口边界: compact={compact}, rect={b_rect:?}, sw_px={sw_px}"
            );
            assert!(
                b_rect.3 < ear_top_px,
                "65% 缩放下大字气泡遮挡了猫耳: compact={compact}, bubble_bot={} >= ear_top={ear_top_px}",
                b_rect.3
            );

            // (c) 65% 缩放下三大弹出抽屉均完整落于舞台窗口内，绝不纵向或横向溢出
            for d_kind in [ActiveDrawer::Bed, ActiveDrawer::Bowl, ActiveDrawer::Yarn] {
                let mut open_d = Some(d_kind);
                let mut no_b = None;
                let mut snap_d = None;
                for _ in 0..2 {
                    let _ = ctx.run(raw.clone(), |ctx| {
                        let out = renderer.render(
                            ctx,
                            now,
                            &stage,
                            &settings,
                            &mut daily,
                            Pomodoro::Idle,
                            2400.0,
                            &weather,
                            &clip_svc,
                            &mail_snap,
                            &[UnreadItem {
                                client: MessengerClient::WeChat,
                                pid: 100,
                                window: 200,
                            }],
                            Some(&MediaSnapshot {
                                playing: true,
                                title: "Sunny Afternoon Jazz".into(),
                                artist: "Jinbao Trio".into(),
                                source: "Spotify.exe".into(),
                                ..Default::default()
                            }),
                            &[BtDevice {
                                id: "AA11BB22CC33".into(),
                                name: "AirPods Pro".into(),
                                kind: BtDeviceKind::Earbuds,
                                battery: Some(85),
                                connected: true,
                                ..Default::default()
                            }],
                            None,
                            None,
                            &mut open_d,
                            &mut no_b,
                            None,
                        );
                        snap_d = Some(out.hit_snapshot);
                    });
                }
                let d_rect = *snap_d.unwrap().ui_rects_px.last().unwrap();
                assert!(
                    d_rect.0 >= 0 && d_rect.1 >= 0 && d_rect.2 <= sw_px + 2 && d_rect.3 <= sh_px + 2,
                    "65% 缩放下抽屉 {d_kind:?} 越出窗口: compact={compact}, ppp={ppp}, d_rect={d_rect:?} vs {sw_px}x{sh_px}"
                );
            }
        }

        // (d) 65% 缩放下三边贴边探头微胶囊栏全部严格落在 360x470 逻辑视口内
        settings.compact_mode = false;
        stage.behavior.set_compact_mode(false);
        stage.behavior.set_edge_peek(true);
        for dock in EdgeDock::ALL {
            settings.edge_dock = Some(dock);
            renderer.peek_along_pt = Some(match dock {
                EdgeDock::Bottom => 180.0,
                _ => 296.0,
            });
            let sw_px = (COMPACT_STAGE_W * ppp).round() as i32;
            let sh_px = (COMPACT_STAGE_H * ppp).round() as i32;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(COMPACT_STAGE_W, COMPACT_STAGE_H),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let mut active_drawer = None;
            let mut no_b = None;
            let mut snap_p = None;
            for _ in 0..16 {
                stage.step_frame(1.0 / 60.0, None, false);
                let tf = pawkit::shell::native_stage::PeekTransform::new(
                    dock,
                    COMPACT_STAGE_W,
                    COMPACT_STAGE_H,
                    renderer.peek_along_pt,
                    renderer.peek_lean,
                    stage.life_time as f32,
                );
                let hover_eye = Some(tf.uv_to_window(0.504, 0.455));
                let _ = ctx.run(raw.clone(), |ctx| {
                    let out = renderer.render(
                        ctx,
                        now,
                        &stage,
                        &settings,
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
                        &mut no_b,
                        hover_eye,
                    );
                    snap_p = Some(out.hit_snapshot);
                });
            }
            let snap_p = snap_p.unwrap();
            let bar_r = *snap_p.ui_rects_px.last().expect("贴边悬停应生成微胶囊栏");
            assert!(
                bar_r.0 >= 0 && bar_r.1 >= 0 && bar_r.2 <= sw_px + 4 && bar_r.3 <= sh_px + 4,
                "65% 缩放贴边微胶囊越界: dock={dock:?}, ppp={ppp}, bar={bar_r:?} vs {sw_px}x{sh_px}"
            );
        }
        stage.behavior.set_edge_peek(false);
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[TypographyClarity] Contrast AAA={cr_stage_main:.2}:1, 65% scale effective pill >=13.2pt, zero clipping across Full/Compact/Peek/Drawers verified!"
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

#[cfg(windows)]
#[test]
fn nest_keeps_its_size_and_wheel_zooms_only_on_the_pet() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawVisibility, PetDisplayMode};
    use pawkit::shell::native_stage::StageViewport;
    use pawkit::ui::stage_view::StageCommand;

    let paths = AssetPaths::discover().unwrap();
    let mut behavior = Behavior::new(77, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.set_compact_mode(true);
    behavior.x = 180.0;
    behavior.y = 286.0;
    let stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let mail = MailStatusSnapshot::default();
    let clipboard = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut renderer = StageRenderer::default();
    let mut settings = Settings::default();
    settings.compact_mode = true;
    settings.office_mode = false;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_visibility = PawVisibility::Hidden;
    settings.paw_reduce_motion = true;

    fn visible_rect(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        label: &str,
    ) -> Option<egui::Rect> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                let rect = text.visual_bounding_rect();
                clip.expand(0.5).contains_rect(rect).then_some(rect)
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter()
                .find_map(|shape| visible_rect(shape, clip, label)),
            _ => None,
        }
    }

    let action_rects = |frame: &egui::FullOutput| {
        Activity::ALL.into_iter().map(Activity::short_label)
            .chain(SittingAction::INTERACTIVE_MENU.into_iter().map(SittingAction::short_label))
            .chain(PetDisplayMode::ALL.into_iter().map(PetDisplayMode::label))
            .chain(["互动动作", "端坐小动作", "舔爪洗脸", "伸个懒腰", "睡醒散步"])
            .map(|label| frame.shapes.iter()
                .find_map(|shape| visible_rect(&shape.shape, shape.clip_rect, label))
                .unwrap_or_else(|| panic!("小窝中「{label}」没有完整绘制")))
            .collect::<Vec<_>>()
    };

    let mut previous_scale = None;
    let mut render = |settings: &Settings, drawer: &mut Option<ActiveDrawer>, dpi, wheel| {
        let viewport = StageViewport::for_desktop(
            stage.behavior.x as f32, true, settings.stage_scale, drawer.is_some(),
        );
        renderer.viewport = Some(viewport);
        let old_scale = previous_scale.replace(settings.stage_scale).unwrap_or(settings.stage_scale);
        let raw_size = egui::vec2(viewport.width, viewport.height)
            * (old_scale / settings.stage_scale).min(1.0);
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, raw_size,
            )),
            ..Default::default()
        };
        input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
            Some(dpi * settings.stage_scale);
        let mut cursor = None;
        if let Some((position, delta)) = wheel {
            cursor = Some(position);
            input.events.push(egui::Event::PointerMoved(position));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, delta),
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut output = None;
        let frame = ctx.run(input, |ctx| {
            output = Some(renderer.render(
                ctx, now, &stage, settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                &clipboard, &mail, &[], None, &[], None, None, drawer, &mut None, cursor,
            ));
        });
        (output.unwrap(), frame)
    };

    let mut drawer = Some(ActiveDrawer::Bed);
    for theme in [DesktopSkinPreset::WarmPorcelain, DesktopSkinPreset::MochaNight] {
        settings.desktop_skin = theme;
        for dpi in [1.0, 1.5] {
            let (expected_width, expected_height) = (226.0 * dpi, 180.0 * dpi);
            for scale in [0.4, 0.45, 0.55, 0.65, 0.75, 1.0, 1.25] {
                settings.stage_scale = scale;
                let (mut output, mut frame) = render(&settings, &mut drawer, dpi, None);
                if scale != 0.4 {
                    let (l, t, r, b) = *output.hit_snapshot.ui_rects_px.last()
                        .expect("小窝应在缩放后的第一帧继续展示");
                    assert!(((r - l) as f32 - 3.0 * dpi - expected_width).abs() <= 2.0);
                    assert!(((b - t) as f32 - 3.0 * dpi - expected_height).abs() <= 2.0);
                }
                for _ in 0..4 {
                    (output, frame) = render(&settings, &mut drawer, dpi, None);
                }
                let (left, top, right, bottom) = *output.hit_snapshot.ui_rects_px.last().unwrap();
                let hit_padding = 3.0 * dpi;
                assert!(
                    ((right - left) as f32 - hit_padding - expected_width).abs() <= 2.0
                        && ((bottom - top) as f32 - hit_padding - expected_height).abs() <= 2.0,
                    "小窝改变大小: {scale} / {dpi}, hit rect: {left} {top} {right} {bottom}"
                );

                let ppp = dpi * scale;
                let over_drawer = egui::pos2((left + right) as f32 / (2.0 * ppp), (top + bottom) as f32 / (2.0 * ppp));
                let all_actions_before = action_rects(&frame);
                for (index, rect) in all_actions_before.iter().enumerate() {
                    assert!(
                        all_actions_before[..index].iter().all(|other| !rect.intersects(*other)),
                        "小窝中有文字重叠: {theme:?}，{scale} / {dpi}"
                    );
                }
                for direction in [-6.0, 6.0] {
                    let (output, frame) = render(&settings, &mut drawer, dpi, Some((over_drawer, direction)));
                    assert!(!output.commands.iter().any(|c| matches!(c, StageCommand::ZoomPetAtPointer { .. })));
                    assert_eq!(action_rects(&frame), all_actions_before, "小窝内容不应随滚轮移动");
                }
            }
        }
    }

    drawer = None;
    for (scale, delta, expected) in [
        (0.65, 1.0, Some(70)),
        (0.65, -1.0, Some(60)),
        (0.4, 1.0, Some(45)),
        (0.4, -1.0, None),
        (1.0, 1.0, Some(105)),
        (1.0, 2.0, Some(110)),
        (1.0, -1.0, Some(95)),
        (1.25, 1.0, None),
    ] {
        settings.stage_scale = scale;
        let (output, _) = render(&settings, &mut drawer, 1.0, None);
        let (l, t, r, b) = output.hit_snapshot.cat_rect_px;
        let hit = (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).find(|&(x, y)| {
            output.hit_snapshot.contains_cat_px(x, y, 0)
                && !output.hit_snapshot.contains_ui_or_prop_px(x, y)
        }).unwrap();
        let position = egui::pos2((hit.0 as f32 + 0.5) / scale, (hit.1 as f32 + 0.5) / scale);
        let (output, _) = render(&settings, &mut drawer, 1.0, Some((position, delta)));
        assert_eq!(output.commands.iter().find_map(|c| match c {
            StageCommand::ZoomPetAtPointer { percent, .. } => Some(*percent),
            _ => None,
        }), expected);

        for part in 1..=4 {
            let (output, _) = render(&settings, &mut drawer, 1.0, Some((position, -0.25)));
            let target = output.commands.iter().find_map(|cmd| match cmd {
                StageCommand::ZoomPetAtPointer { percent, .. } => Some(*percent),
                _ => None,
            });
            let expected = (scale > 0.40 && part == 4)
                .then_some(settings.stage_scale_percent() - 5);
            assert_eq!(target, expected, "滚轮零碎增量应累加为一格");
        }

        let backdrop = egui::pos2(2.0, 2.0);
        let (output, _) = render(&settings, &mut drawer, 1.0, Some((backdrop, delta)));
        assert!(!output.commands.iter().any(|c| matches!(c, StageCommand::ZoomPetAtPointer { .. })));
    }
}

#[cfg(windows)]
#[test]
fn repeated_wheel_zoom_preserves_desktop_and_dock_pivots() {
    use pawkit::app::CompanionApp;
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{resolved_cat_screen_anchor, WORLD_GROUND_Y};
    use pawkit::ui::stage_view::StageCommand;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp = std::env::temp_dir().join(format!("peeko-wheel-pivot-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let _restore = RestorePeekoDataDir::set(&temp);
    let ctx = egui::Context::default();
    let mut settings = Settings::default();
    settings.stage_scale = 1.25;
    settings.full_pos = Some([-1050.0, 220.0]);
    settings.weather_enabled = false;
    settings.wechat_flash_enabled = false;
    settings.bluetooth_battery_remind = false;
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    app.stage.behavior.x = 400.0;
    let work_area = (-1920, 0, 0, 1080);
    app.last_work_area_px = Some(work_area);

    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let os_dpi = 1.5;
    let offset = egui::vec2(-46.0, -115.0);
    let zoom_steps = (40..125).step_by(5).rev().chain((45..=125).step_by(5));
    let anchor = |app: &CompanionApp| {
        let ppp = app.settings.stage_scale * os_dpi;
        let (x, y) = resolved_cat_screen_anchor(
            app.settings.full_pos, 400.0, false, ppp, work_area,
        );
        egui::pos2(x as f32, y as f32) + offset * ppp
    };
    let pivot = anchor(&app);
    for target in zoom_steps.clone() {
        let mut raw = egui::RawInput::default();
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
            Some(app.settings.stage_scale * os_dpi);
        let _ = ctx.run(raw, |_| {
            app.execute_command(now, StageCommand::ZoomPetAtPointer {
                percent: target,
                offset_from_anchor: offset,
            });
        });
        assert_eq!(app.settings.stage_scale_percent(), target);
        assert!(anchor(&app).distance(pivot) <= 2.0, "缩放累计移动了指针下的猫身");
    }

    // A previously clamped saved origin must start the next zoom at the visible cat.
    app.settings.full_pos = Some([-450.0, 220.0]);
    let old = resolved_cat_screen_anchor(app.settings.full_pos, 400.0, false, 1.875, work_area);
    let mut raw = egui::RawInput::default();
    raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(1.875);
    let _ = ctx.run(raw, |_| {
        app.execute_command(now, StageCommand::SetStageScalePercent(65));
    });
    let new = resolved_cat_screen_anchor(app.settings.full_pos, 400.0, false, 0.975, work_area);
    assert_eq!(old, new);
    assert_eq!(
        new.1,
        app.settings.full_pos.unwrap()[1].round() as i32 + (WORLD_GROUND_Y * 0.975).round() as i32,
    );

    for (edge, original, pinned) in [
        (EdgeDock::Left, [-1918.0, 460.0], 0),
        (EdgeDock::Right, [-2.0, 460.0], 0),
        (EdgeDock::Bottom, [-880.0, 1078.0], 1),
    ] {
        app.settings.stage_scale = 1.25;
        app.settings.edge_dock = Some(edge);
        app.settings.edge_dock_anchor_px = Some(original);
        let along = 1 - pinned;
        let pointer_offset = if along == 0 { offset.x } else { offset.y };
        let pivot = original[along] + pointer_offset * 1.25 * os_dpi;
        for target in zoom_steps.clone() {
            let mut raw = egui::RawInput::default();
            raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
                Some(app.settings.stage_scale * os_dpi);
            let _ = ctx.run(raw, |_| {
                app.execute_command(now, StageCommand::ZoomPetAtPointer {
                    percent: target,
                    offset_from_anchor: offset,
                });
            });
            let current = app.settings.edge_dock_anchor_px.unwrap();
            assert_eq!(current[pinned], original[pinned]);
            let cursor = current[along] + pointer_offset * app.settings.stage_scale * os_dpi;
            assert!((cursor - pivot).abs() <= 0.01, "{edge:?} 沿边位置改变");
        }
    }
}

#[test]
fn drawer_auto_close_non_overlap_no_clipping_and_post_click_shield() {
    use pawkit::app::CompanionApp;
    use pawkit::shell::native_stage::{
        COMPACT_X_OFFSET, STAGE_Y_OFFSET, StageViewport, COMPACT_STAGE_H, COMPACT_STAGE_W,
    };
    use pawkit::ui::stage_view::StageCommand;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    fn extract_texts(full: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        for cs in &full.shapes {
            collect_texts(&cs.shape, &mut out);
        }
        out
    }

    fn find_text_rect(texts: &[(String, egui::Rect)], needle: &str) -> Option<egui::Rect> {
        texts
            .iter()
            .find(|(t, _)| t.contains(needle))
            .map(|(_, r)| *r)
    }

    fn px_to_rect(r: (i32, i32, i32, i32), ppp: f32) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(r.0 as f32 / ppp, r.1 as f32 / ppp),
            egui::pos2(r.2 as f32 / ppp, r.3 as f32 / ppp),
        )
    }

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!(
        "peeko-drawer-ux-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ppp = 1.0_f32;
    let scale = 0.65_f32;
    let sw_pt = COMPACT_STAGE_W;
    let sh_pt = COMPACT_STAGE_H;

    let make_raw = |events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(sw_pt, sh_pt),
            )),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        raw
    };

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(77, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.set_compact_mode(true);
    behavior.x = 180.0;
    behavior.y = 286.0;
    let stage = StageEvaluator::new(atlas, behavior);

    let mut settings = Settings::default();
    settings.compact_mode = true;
    settings.office_mode = false;
    settings.stage_scale = scale;
    let mut daily = DailyState::load("2026-11-15");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    clip_svc.lock().push("测试剪贴板复用内容", "15:30");
    let mail_snap = MailStatusSnapshot::default();
    let media_sample = MediaSnapshot {
        title: "很长很长的背景轻音乐曲目标题测试溢出截断".into(),
        artist: "Peeko Quartet".into(),
        source: "Spotify.exe".into(),
        playing: true,
        ..Default::default()
    };
    let bt_sample = [BtDevice {
        id: "AA11BB22CC33".into(),
        name: "LIFT".into(),
        battery: Some(40),
        kind: BtDeviceKind::Mouse,
        connected: true,
        ..Default::default()
    }];
    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();

    let mut renderer = StageRenderer::default();
    renderer.viewport = Some(StageViewport::for_desktop(
        stage.behavior.x as f32,
        true,
        scale,
        true,
    ));

    let cat_chest = egui::pos2(180.0, 286.0 + STAGE_Y_OFFSET - 75.0);

    // 1. 65% 缩放时验证互动动作与位置入口的布局。
    let mut active_drawer = Some(ActiveDrawer::Bed);
    let mut bubble: Option<SpeechBubble> = None;
    let mut bed_snap = None;
    let mut bed_full = None;
    for _ in 0..4 {
        let f = ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            let out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_sample),
                &bt_sample,
                None,
                None,
                &mut active_drawer,
                &mut bubble,
                Some(cat_chest),
            );
            bed_snap = Some(out.hit_snapshot);
        });
        bed_full = Some(f);
    }
    let bed_snap = bed_snap.unwrap();
    let bed_full = bed_full.unwrap();
    assert!(
        !bed_snap.ui_rects_px.is_empty(),
        "65% 缩放下展开动作抽屉时应存在抽屉交互区域: {:?}",
        bed_snap.ui_rects_px
    );
    let drawer_rect = px_to_rect(*bed_snap.ui_rects_px.last().unwrap(), ppp);
    assert!(
        drawer_rect.min.y >= 0.0 && drawer_rect.max.y <= sh_pt,
        "抽屉必须完整位于视口内且不超顶/不裁底: drawer={drawer_rect:?}, sh_pt={sh_pt}"
    );

    let texts = extract_texts(&bed_full);
    let hdr_left = find_text_rect(&texts, "桌宠互动").expect("应渲染抽屉标题");
    let hdr_btn = find_text_rect(&texts, "⚙").expect("应渲染设置齿轮");
    assert!(
        hdr_left.max.x <= hdr_btn.min.x + 0.5,
        "顶栏标题不得与右侧设置按钮碰撞重叠: left={hdr_left:?}, btn={hdr_btn:?}"
    );
    for label in [
        "健康", "已喝一杯", "今日专注", "番茄钟与工具", "无线外设", "设置",
        "桌宠大小", "动作已固定", "自由陪伴", "恢复自由活动", "贴边停靠", "65%", "−", "+",
    ] {
        assert!(find_text_rect(&texts, label).is_none(), "桌宠互动不应展示「{label}」");
    }

    // 辅助闭包：真实按下并松开某个文案控件，并返回触发的全部 StageCommand
    let click_label = |ctx: &egui::Context,
                       renderer: &mut StageRenderer,
                       stage: &StageEvaluator,
                       settings: &Settings,
                       daily: &mut DailyState,
                       active_drawer: &mut Option<ActiveDrawer>,
                       bubble: &mut Option<SpeechBubble>,
                       texts: &[(String, egui::Rect)],
                       needle: &str|
     -> Vec<StageCommand> {
        let r = find_text_rect(texts, needle)
            .unwrap_or_else(|| panic!("未找到待点击文案: {needle}"));
        let pos = r.center();
        let mut all_cmds = Vec::new();
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = ctx.run(make_raw(events), |ctx| {
                let mut out = renderer.render(
                    ctx,
                    now,
                    stage,
                    settings,
                    daily,
                    Pomodoro::Idle,
                    960.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    Some(&media_sample),
                    &bt_sample,
                    None,
                    None,
                    active_drawer,
                    bubble,
                    Some(pos),
                );
                all_cmds.append(&mut out.commands);
            });
        }
        all_cmds
    };

    let action_labels = Activity::ALL.into_iter().map(Activity::short_label)
        .chain(SittingAction::INTERACTIVE_MENU.into_iter().map(SittingAction::short_label))
        .chain(["互动动作", "端坐小动作", "舔爪洗脸", "伸个懒腰", "睡醒散步"]);
    for label in action_labels {
        let rect = find_text_rect(&texts, label)
            .unwrap_or_else(|| panic!("互动页应显示「{label}」"));
        assert!(drawer_rect.contains_rect(rect), "「{label}」应完整显示在互动页内");
    }
    let gear_cmds = click_label(
        &ctx, &mut renderer, &stage, &settings, &mut daily,
        &mut active_drawer, &mut bubble, &texts, "⚙",
    );
    assert!(gear_cmds.iter().any(|cmd| matches!(cmd, StageCommand::OpenSettings(Some(0)))));
    assert!(active_drawer.is_none(), "打开设置后应收起桌宠互动");
    active_drawer = Some(ActiveDrawer::Bed);

    // 验证桌宠互动顶栏右侧仅保留设置齿轮（无 × 关闭按钮），且点击左上角百宝袋图标可弹出胶囊并收起抽屉
    let d_s = 0.69 / settings.stage_scale;
    assert!(
        find_text_rect(&texts, "×").is_none(),
        "桌宠互动顶栏不应渲染 × 关闭按钮"
    );
    assert!(
        drawer_rect.max.x - hdr_btn.center().x < 32.0 * d_s,
        "桌宠互动顶栏右侧应仅保留设置齿轮、无 × 关闭按钮: drawer={drawer_rect:?}, gear={hdr_btn:?}"
    );
    let bag_orb_center = egui::pos2(
        hdr_left.min.x - (6.5 + 10.5) * d_s,
        hdr_btn.center().y,
    );
    assert!(
        drawer_rect.contains(bag_orb_center),
        "顶栏左上角百宝袋图标应位于抽屉内: drawer={drawer_rect:?}, orb={bag_orb_center:?}"
    );
    let mut bag_cmds = Vec::new();
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(bag_orb_center),
            egui::Event::PointerButton {
                pos: bag_orb_center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            let mut out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_sample),
                &bt_sample,
                None,
                None,
                &mut active_drawer,
                &mut bubble,
                Some(bag_orb_center),
            );
            bag_cmds.append(&mut out.commands);
        });
    }
    assert!(
        bag_cmds.iter().any(|cmd| matches!(cmd, StageCommand::TogglePawPanel)),
        "点击左上角百宝袋图标应触发 TogglePawPanel: {bag_cmds:?}"
    );
    assert!(active_drawer.is_none(), "点击左上角百宝袋后应收起桌宠互动");
    active_drawer = Some(ActiveDrawer::Bed);

    let bed_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &texts,
        "打个滚",
    );
    assert!(
        active_drawer.is_none(),
        "点击「打个滚」后动作抽屉应立即自动关闭"
    );
    assert!(
        bed_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::RequestActivity(Activity::Roll))),
        "点击「打个滚」应发出切换 Roll 指令: {bed_cmds:?}"
    );

    active_drawer = Some(ActiveDrawer::Bowl);
    let mut bowl_full = None;
    for _ in 0..4 {
        bowl_full = Some(ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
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
        }));
    }
    let bowl_texts = extract_texts(&bowl_full.unwrap());
    let bowl_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &bowl_texts,
        "+ 喝一杯",
    );
    assert!(active_drawer.is_none(), "点击「+ 喝一杯」后应自动关闭饮水抽屉");
    assert!(
        bowl_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::DrinkWater)),
        "点击「+ 喝一杯」应发出 DrinkWater 指令"
    );

    renderer.yarn_subtab = 1;
    active_drawer = Some(ActiveDrawer::Yarn);
    let mut yarn_full = None;
    for _ in 0..4 {
        yarn_full = Some(ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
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
        }));
    }
    let yarn_texts = extract_texts(&yarn_full.unwrap());
    let yarn_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &yarn_texts,
        "测试剪贴板复用内容",
    );
    assert!(active_drawer.is_none(), "点击剪贴板项复用后应自动关闭收纳抽屉");
    assert!(
        yarn_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::NotifyCopied(_))),
        "点击剪贴板项应发出 NotifyCopied 轻量提示指令"
    );

    // 3. 右键进宝身体切换开关 Bed 抽屉（桌面已移除旧底部「动作」胶囊栏），且按下不提前关闭、松手稳稳切换
    renderer.clear_hover_grace();
    let cat_lower = egui::pos2(180.0, 286.0 + STAGE_Y_OFFSET - 32.0);
    let hover_full = ctx.run(
        make_raw(vec![egui::Event::PointerMoved(cat_chest)]),
        |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
        },
    );
    let hover_texts = extract_texts(&hover_full);
    assert!(
        find_text_rect(&hover_texts, "动作").is_none(),
        "桌面已移除底部 5 胶囊栏，悬停猫身不得出现「动作」胶囊"
    );
    // 第一次右键点击猫身打开 Bed 抽屉
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
                Some(cat_lower),
            );
        });
    }
    assert_eq!(active_drawer, Some(ActiveDrawer::Bed), "首次右键猫身应展开 Bed 抽屉");
    // 预热挂载
    for _ in 0..4 {
        let _ = ctx.run(
            make_raw(vec![egui::Event::PointerMoved(cat_lower)]),
            |ctx| {
                renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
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
                    Some(cat_lower),
                );
            },
        );
    }
    // 第二次右键点击猫身关闭：按下瞬间不提前收起，松手稳定变为 None
    let _ = ctx.run(
        make_raw(vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]),
        |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
                Some(cat_lower),
            );
        },
    );
    assert_eq!(
        active_drawer,
        Some(ActiveDrawer::Bed),
        "右键按下瞬间不应提前收起抽屉"
    );
    let _ = ctx.run(
        make_raw(vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]),
        |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
                Some(cat_lower),
            );
        },
    );
    assert!(
        active_drawer.is_none(),
        "右键松开后应稳稳关闭抽屉且不再重开"
    );

    // 4. 点击抽屉外猫咪身体收起抽屉：绝不误触发「喵了一声~」气泡
    active_drawer = Some(ActiveDrawer::Bed);
    bubble = None;
    let mut cat_click_snap = None;
    for _ in 0..4 {
        let _ = ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            let out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
            cat_click_snap = Some(out.hit_snapshot);
        });
    }
    let mounted_rects = cat_click_snap.unwrap().ui_rects_px;
    let mounted_drawer = px_to_rect(*mounted_rects.last().unwrap(), ppp);
    // 取一只落在抽屉下方且命中猫咪剪影的点
    assert!(
        !mounted_drawer.expand(8.0).contains(cat_lower)
            && stage
                .near_cat([(cat_lower.x) as f64, (cat_lower.y - STAGE_Y_OFFSET) as f64])
                .0,
        "测试点 cat_lower={cat_lower:?} 应在抽屉之外并命中进宝身体: drawer={mounted_drawer:?}"
    );
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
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
                Some(cat_lower),
            );
        });
    }
    assert!(active_drawer.is_none(), "点在抽屉外猫咪身上应立即收起抽屉");
    assert!(
        bubble.is_none(),
        "点在猫身上用于收起抽屉的这一击不得顺带弹出喵叫气泡: {bubble:?}"
    );

    // 5. CompanionApp 完整闭环：抽屉打开与关闭后静止光标护盾期间，绝不触发 PetHead / 显露悬停条
    let _ = pawkit::shell::native_stage::take_foreground_changed();
    let _ = pawkit::shell::native_stage::take_outside_drawer_dismiss();
    let app_ctx = egui::Context::default();
    let mut app_settings = Settings::default();
    app_settings.compact_mode = true;
    app_settings.office_mode = false;
    app_settings.stage_scale = scale;
    app_settings.auto_schedule = false;
    app_settings.offwork_remind_enabled = false;
    app_settings.water_enabled = false;
    app_settings.sedentary_enabled = false;
    app_settings.system_status_remind = false;
    app_settings.wechat_flash_enabled = false;
    app_settings.bluetooth_battery_remind = false;
    app_settings.weather_enabled = false;
    app_settings.paw_visibility = pawkit::config::PawVisibility::Hidden;
    let mut app = CompanionApp::new(&app_ctx, app_settings, false).unwrap();
    app.last_work_area_px = Some((0, 0, 1920, 1040));
    app.stage.behavior.x = 140.0;
    app.stage.behavior.y = 286.0;
    app.stage.behavior.current = Activity::FrontSit;
    app.stage.behavior.desired = Activity::FrontSit;
    app.stage.behavior.phase = Phase::Rest;
    app.stage.behavior.active_sitting_action = None;
    app.notify_queue.dismiss_active();
    app.bubble = None;
    app.active_drawer = Some(ActiveDrawer::Bed);

    let ox = COMPACT_X_OFFSET;
    let head_win = egui::pos2(
        app.stage.behavior.x as f32 + ox,
        app.stage.behavior.y as f32 + STAGE_Y_OFFSET - 115.0,
    );
    let mut app_full = None;
    for _ in 0..4 {
        app_full = Some(app_ctx.run(make_raw(vec![egui::Event::PointerMoved(head_win)]), |ctx| {
            let _ = app.update_frame(ctx, Some(head_win), false);
        }));
    }
    assert_ne!(
        app.stage.behavior.active_sitting_action,
        Some(SittingAction::PetHead),
        "抽屉打开期间静止悬停头顶不得触发顺毛 PetHead"
    );
    assert!(!app.stage.hand_visible, "抽屉打开期间不得显示猫爪手形光标");

    // 从当前抽屉内找一枚落进 near_cat 热区的动作芯片点击关闭，并在原地静止停留光标
    let app_texts = extract_texts(&app_full.unwrap());
    let open_vp = app.renderer.viewport.expect("open viewport");
    let chip_pos = [
        "慢眨眼",
        "正面端坐",
        "舔爪洗脸",
        "打个滚",
        "趴着陪我",
        "地上睡",
        "慢慢散步",
        "去喝水",
        "睡醒散步",
        "回窝睡",
        "去吃饭",
        "玩毛线球",
        "喝水",
    ]
    .iter()
    .filter_map(|lbl| find_text_rect(&app_texts, lbl).map(|r| r.center()))
    .find(|pos| {
        let stage_pt = [
            (pos.x - (ox - open_vp.cam_x)) as f64,
            (pos.y - (STAGE_Y_OFFSET - open_vp.cam_y)) as f64,
        ];
        app.stage.near_cat(stage_pt).0
    })
    .unwrap_or_else(|| panic!(
        "抽屉中至少应有一枚芯片投影落在猫身命中区内: x={}, y={}, vp={open_vp:?}, texts={app_texts:?}",
        app.stage.behavior.x, app.stage.behavior.y
    ));

    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(chip_pos),
            egui::Event::PointerButton {
                pos: chip_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = app_ctx.run(make_raw(events), |ctx| {
            let _ = app.update_frame(ctx, Some(chip_pos), false);
        });
    }
    assert!(app.active_drawer.is_none(), "CompanionApp 点击抽屉动作芯片应关闭抽屉");
    assert!(
        app.renderer.suppress_hover_ui,
        "关闭瞬间应立即激活 post_drawer_shield 抑制悬停 UI"
    );

    // 首帧闭合前 viewport 仍为 open_vp，故先按 chip_pos 喂入一帧完成 open_vp -> closed_vp 过渡，再锁定 stationary_pos
    let mut step0_out = None;
    let _ = app_ctx.run(make_raw(vec![egui::Event::PointerMoved(chip_pos)]), |ctx| {
        step0_out = Some(app.update_frame(ctx, Some(chip_pos), false).0);
    });
    let step0_out = step0_out.unwrap();
    assert!(app.renderer.suppress_hover_ui, "首帧过渡期静止护盾应持续生效");
    assert!(
        step0_out.hit_snapshot.ui_rects_px.is_empty(),
        "首帧过渡期底部悬停胶囊栏不应自动重现: {:?}",
        step0_out.hit_snapshot.ui_rects_px
    );
    assert_ne!(
        app.stage.behavior.active_sitting_action,
        Some(SittingAction::PetHead),
        "首帧过渡期原地光标绝不可立即抢断刚点的动作"
    );
    assert!(!app.stage.hand_visible, "首帧过渡期不得亮出猫爪手形");

    let closed_vp = app.renderer.viewport.expect("closed viewport");
    let stationary_pos = egui::pos2(
        chip_pos.x + (open_vp.cam_x - closed_vp.cam_x),
        chip_pos.y + (open_vp.cam_y - closed_vp.cam_y),
    );
    for _ in 0..3 {
        let mut out_opt = None;
        let _ = app_ctx.run(make_raw(vec![egui::Event::PointerMoved(stationary_pos)]), |ctx| {
            out_opt = Some(app.update_frame(ctx, Some(stationary_pos), false).0);
        });
        let out = out_opt.unwrap();
        assert!(
            app.renderer.suppress_hover_ui,
            "关闭后原地未移动光标时，静止护盾应持续生效"
        );
        assert!(
            out.hit_snapshot.ui_rects_px.is_empty(),
            "静止护盾生效期间底部悬停胶囊栏不应自动重现: {:?}",
            out.hit_snapshot.ui_rects_px
        );
        assert_ne!(
            app.stage.behavior.active_sitting_action,
            Some(SittingAction::PetHead),
            "静止护盾期间原地光标绝不可立即抢断刚点的动作"
        );
        assert!(!app.stage.hand_visible, "静止护盾期间不得亮出猫爪手形");
    }

    // 等待越过最短去抖窗并移动光标，验证护盾解除后仍尊重当前动作。
    std::thread::sleep(Duration::from_millis(160));
    let head_after_close = egui::pos2(
        app.stage.behavior.x as f32 + ox - closed_vp.cam_x,
        app.stage.behavior.y as f32 + STAGE_Y_OFFSET - closed_vp.cam_y - 115.0,
    );
    let chest_after_close = egui::pos2(head_after_close.x, head_after_close.y + 40.0);
    let moved_head = if head_after_close.distance(stationary_pos) >= 18.0 {
        head_after_close
    } else {
        chest_after_close
    };
    let mut final_out = None;
    for _ in 0..2 {
        let _ = app_ctx.run(
            make_raw(vec![egui::Event::PointerMoved(moved_head)]),
            |ctx| {
                final_out = Some(app.update_frame(ctx, Some(moved_head), false).0);
            },
        );
    }
    assert!(
        !app.renderer.suppress_hover_ui,
        "明确移动光标超过阈值后，post_drawer_shield 应立刻解除"
    );
    assert!(final_out.is_some());
    if app.stage.behavior.phase != Phase::Rest {
        assert!(!app.stage.hand_visible, "鼠标移回猫身后，正在播放的动作仍应继续");
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[DrawerUX] verified 65% zero-clipping & non-overlap, Bed/Bowl/Yarn auto-close, pill toggle, cat-click dismiss without meow, and PetHead post-drawer shield!"
    );
}

#[test]
fn walk_16_frame_pipeline_stride_durations_and_transitions() {
    use pawkit::pet::behavior::WalkStage;

    let paths = AssetPaths::discover().expect("应发现进宝资产目录");
    let raw_gif = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("resources")
        .join("actions")
        .join("03-walk-right.gif");
    let atlas = Jb6Atlas::load(&paths).expect("应成功加载 202 帧全图集");
    assert_eq!(atlas.total_frames, 206 + pawkit_pet::window_perch::FRAME_COUNT + pawkit_pet::window_perch::CLIMB_FRAMES);

    let gif_clip = Jb6Atlas::load_gif_clip(&raw_gif, "walk", &atlas.landmarks)
        .expect("应成功解码 03-walk-right.gif");
    assert_eq!(gif_clip.frame_count(), 16, "03-walk-right.gif 必须包含 16 帧");
    assert_eq!(
        gif_clip.durations_ms,
        vec![110u32; 16],
        "03-walk-right.gif 应完整保留每帧 110ms 真实时长"
    );
    assert!(
        (gif_clip.total_duration_secs() - 1.76).abs() < 1e-4,
        "16 帧总时长应为 1.76s: 实际 {}",
        gif_clip.total_duration_secs()
    );

    let walk_clip = &atlas.clips["walk"];
    assert_eq!(walk_clip.frame_count(), 16);
    assert_eq!(walk_clip.durations_ms, vec![110u32; 16]);
    assert!((walk_clip.total_duration_secs() - 1.76).abs() < 1e-4);

    // 验证 16 帧均无白底/浅色方框且边缘半透明像素收敛
    for (fi, fr) in walk_clip.frames.iter().enumerate() {
        let semi = fr
            .pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        assert!(
            semi <= 1450,
            "walk 第 {fi} 帧半透明毛边像素过多: semi={semi}"
        );
        // 四周 8px 外缘不应出现浅色矩形残留
        for y in 0..256usize {
            for x in 0..256usize {
                if x < 8 || x >= 248 || y < 8 || y >= 248 {
                    let a = fr.pixels[(y * 256 + x) * 4 + 3];
                    assert_eq!(a, 0, "walk 第 {fi} 帧外缘 ({x},{y}) 应完全透明");
                }
            }
        }
        // 地标索引覆盖全部 16 帧
        let lm = atlas
            .landmarks
            .query("walk", fi as f64)
            .expect("walk 每帧应有地标记录");
        assert!(lm.face[0] > 40.0 && lm.face[1] > 40.0);
    }

    // 验证 16 帧步态周期时间采样（0.25s 对应第 2 帧）
    let right_f = walk_clip.sample(0.25, false, false);
    assert_eq!(right_f.0, 2);
    let fr_r = &walk_clip.frames[right_f.0];
    assert_eq!(fr_r.pixels.len(), FRAME_BYTES);

    // 验证从睡觉 -> 唤醒 -> 起立 -> 起步 -> 行走(右 & 左) -> 停步 -> 端坐全流程与 1.76s 步态周期
    let mut b = Behavior::new(20261116, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);
    assert!((stage.behavior.walk_cycle_secs - 1.76).abs() < 1e-4);

    stage.behavior.request(Activity::BedSleep);
    for _ in 0..3000 {
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
            break;
        }
        stage.step_frame(1.0 / 60.0, None, false);
    }

    stage.behavior.request(Activity::Play);
    let mut saw_starting = false;
    let mut saw_walking_right = false;
    let mut walk_x0 = None;
    let mut walk_t0 = 0.0;
    let mut walk_x1 = 0.0;
    let mut walk_t1 = 0.0;
    for _ in 0..4000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Walking {
            if stage.behavior.walk_stage == WalkStage::Starting {
                saw_starting = true;
            }
            if stage.behavior.walk_stage == WalkStage::Cruising && !stage.behavior.facing_left {
                saw_walking_right = true;
                if walk_x0.is_none() {
                    walk_x0 = Some(stage.behavior.x);
                    walk_t0 = stage.behavior.gait_time;
                }
                walk_x1 = stage.behavior.x;
                walk_t1 = stage.behavior.gait_time;
            }
        }
        let semi = stage
            .current_pixels
            .chunks_exact(4)
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        assert!(semi <= 1450, "过渡/行走中不得出现幻影叠化: semi={semi}");
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::Play {
            break;
        }
    }
    assert!(saw_starting && saw_walking_right);
    let dt_walk = walk_t1 - walk_t0;
    if dt_walk > 0.5 {
        let expected_speed = 56.0 / 1.76;
        let actual_speed = (walk_x1 - walk_x0.unwrap()) / dt_walk;
        assert!(
            (actual_speed - expected_speed).abs() < 6.0,
            "16 帧步态位移与周期应保持足底防滑锁步: actual={actual_speed:.2}, expected={expected_speed:.2}"
        );
    }

    // 向左走回猫窝
    stage.behavior.request(Activity::BedSleep);
    let mut saw_walking_left = false;
    for _ in 0..4000 {
        stage.step_frame(1.0 / 60.0, None, false);
        if stage.behavior.phase == Phase::Walking && stage.behavior.facing_left {
            saw_walking_left = true;
        }
        if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::BedSleep {
            break;
        }
    }
    assert!(saw_walking_left);
}

#[test]
fn office_and_docked_health_actions_keep_the_pet_in_its_mode() {
    use pawkit::app::CompanionApp;
    use pawkit::config::PetDisplayMode;
    use pawkit::ui::stage_view::StageCommand;
    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp = std::env::temp_dir().join(format!("pawkit-daily-only-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let _restore = RestorePeekoDataDir::set(&temp);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(&ctx, Settings { weather_enabled:false, auto_schedule:false, ..Settings::default() }, false).unwrap();
    let now = Local::now();
    for mode in [PetDisplayMode::Office, PetDisplayMode::Docked] {
        app.execute_command(now, StageCommand::SetPetDisplayMode(mode));
        let drinks=app.daily.water_cups;
        for cmd in [StageCommand::DrinkWater, StageCommand::RequestStretch, StageCommand::RequestActivity(Activity::Drink),
            StageCommand::TriggerCatStretchOnly, StageCommand::RequestGroom] {
            app.execute_command(now,cmd);
        }
        assert_eq!(app.daily.water_cups,drinks+1);
        assert_eq!(app.settings.pet_display_mode(),mode);
        for _ in 0..120 {
            app.stage.step_frame(1.0/60.0,None,false);
            assert_eq!(app.stage.behavior.current,Activity::FrontSit);
            assert!(!matches!(app.stage.behavior.phase,Phase::Stretching | Phase::Grooming | Phase::Walking));
            assert!(app.stage.window_perch.is_none());
        }
    }
}

#[test]
fn real_fur_has_one_jump_arc_and_planted_paws_on_both_window_sides() {
    use pawkit_pet::window_perch::{Approach, WallAngle, WindowPerch};

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut stage = StageEvaluator::new(atlas, Behavior::new(93, Personality::Gentle));
    stage.behavior.automatic = false;
    for dir in [-1.0, 1.0] {
        let base_x = stage.behavior.x;
        let edge = 180.0 * dir;
        for direct in [true, false] {
            let target = if direct {
                [65.0 * dir, -115.0]
            } else {
                [edge + 100.0 * dir, -280.0]
            };
            let approach = if direct {
                Approach::direct(target[0])
            } else {
                Approach::Wall { edge_x: edge }
            };
            stage.window_perch = Some(WindowPerch::route(target, dir < 0.0, approach));
            let mut samples = 0;
            let mut level = None;
            let mut two_paws = false;
            let mut corner_frames = 0;
            for _ in 0..850 {
                stage.step_frame(1.0 / 60.0, None, false);
                let route = stage.window_perch.unwrap();
                if route.resting() {
                    break;
                }
                if route.corner_position().is_some() {
                    let outer_alpha = (0..256).flat_map(|i| [i, 255 * 256 + i, i * 256, i * 256 + 255])
                        .map(|index| stage.current_pixels[4 * index + 3]).max().unwrap_or(0);
                    assert!(outer_alpha < 24, "a paw, ear or tail was cropped at the corner: {outer_alpha}");
                    corner_frames += 1;
                }
                // Once the corner starts, support is shared by the side and top.
                let climbing = route.bank() == Some(WallAngle::UPRIGHT) && route.corner_position().is_none()
                    && (route.offset()[0] - edge).abs() < 0.01;
                if !route.airborne_hop() && !climbing {
                    continue;
                }
                let [px, py] = stage.display_position();
                let mut side = f64::NEG_INFINITY;
                let (mut first, mut last) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut mass, mut moment) = (0.0, 0.0);
                for (i, pixel) in stage.current_pixels.chunks_exact(4).enumerate() {
                    let alpha = f64::from(pixel[3]);
                    let x = px + (i as f64 % 256.0 - 128.0) * 1.25;
                    let y = py + ((i / 256) as f64 - 240.0) * 1.25;
                    mass += alpha;
                    moment += alpha * y;
                    if alpha > 145.0 {
                        side = side.max((x - base_x - edge) * dir);
                        if (x - base_x - edge).abs() < 6.0 {
                            first = first.min(y);
                            last = last.max(y);
                        }
                    }
                }
                assert!(mass > 1000.0);
                if climbing {
                    assert!(
                        side.abs() < 5.5,
                        "visible paws missed the side by {side} points"
                    );
                    two_paws |= last - first > 44.0;
                } else {
                    let relative = moment / mass - route.offset()[1];
                    let registered = level.get_or_insert(relative);
                    assert!(
                        (relative - *registered).abs() < 1.1,
                        "visible body jumped on a sprite change"
                    );
                }
                samples += 1;
            }
            assert!(stage.window_perch.unwrap().resting());
            assert!(stage.current_clip_tag().unwrap().0.starts_with("sleep"));
            assert!(if direct { samples > 10 } else { samples > 45 && two_paws && corner_frames > 35 });
        }
    }
}
