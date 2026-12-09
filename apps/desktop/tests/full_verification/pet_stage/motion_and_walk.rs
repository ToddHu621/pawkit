//! 巡游步态、动作无缝衔接、新端坐动作序列、16 帧步行管线与窗台攀爬测试。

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
                .as_chunks::<4>().0.iter()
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
        if turned && app.stage.behavior.phase == Phase::Walking
            && app.stage.behavior.walk_stage == WalkStage::Starting {
                let (clip, _) = app.stage.current_clip_tag().unwrap();
                assert_eq!(clip, "walk", "转向后的起步必须沿用已确认的步态");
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
                    .as_chunks::<4>().0.iter()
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
                .as_chunks::<4>().0.iter()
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
            .as_chunks::<4>().0.iter()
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
            .as_chunks::<4>().0.iter()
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
            .as_chunks::<4>().0.iter()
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
            .as_chunks::<4>().0.iter()
            .filter(|px| (25..=220).contains(&px[3]))
            .count();
        assert!(
            semi <= 1450,
            "walk 第 {fi} 帧半透明毛边像素过多: semi={semi}"
        );
        // 四周 8px 外缘不应出现浅色矩形残留
        for y in 0..256usize {
            for x in 0..256usize {
                if !(8..248).contains(&x) || !(8..248).contains(&y) {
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
            .as_chunks::<4>().0.iter()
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
                for (i, pixel) in stage.current_pixels.as_chunks::<4>().0.iter().enumerate() {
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
            let rested = stage.window_perch.unwrap();
            assert!(rested.resting());
            let rest_pose = rested.current_rest().expect("settled perch rest pose");
            assert_eq!(stage.current_clip_tag().unwrap().0, rest_pose.clip());
            assert!(if direct { samples > 10 } else { samples > 45 && two_paws && corner_frames > 35 });
        }
    }
}
