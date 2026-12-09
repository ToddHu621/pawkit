//! 四人格 8 小时自主模拟、无头渲染与全设置页、隐藏帧时钟落盘、宠物包热切换、60Hz 计时器与五中心主流程测试。

#[allow(unused_imports)]
use crate::common::*;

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

    let mut settings = Settings {
        office_mode: false,
        stage_scale: 1.0,
        paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
        ..Settings::default()
    };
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
            let raw = egui::RawInput {
                predicted_dt: 0.15,
                ..Default::default()
            };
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
    let mut manifest = PetPackManifest {
        id: "orange-tabby-real-walk".into(),
        ..Default::default()
    };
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
    assert_eq!(
        std::fs::canonicalize(&app.active_assets.keys_dir).unwrap(),
        std::fs::canonicalize(&keys_dir).unwrap()
    );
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
            .as_chunks::<4>().0.iter()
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
