//! 桌宠步行走廊与可选页签体验升级、猫爪弹射多屏与提醒闭环测试。

#[allow(unused_imports)]
use crate::common::*;

#[test]
fn ux_overhaul_walk_corridor_selectable_tabs_adaptive_and_settings() {
    use chrono::{Local, TimeZone};
    use pawkit::app::CompanionApp;
    use pawkit::assist::{
        mail_otp::MailStatusSnapshot,
        safe_clipboard::SafeClipboardService,
    };
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{Activity, AssetPaths, DailyState, PawTab, PawVisibility, Personality, Settings, TodoItem};
    use pawkit::pet::behavior::{Behavior, Phase, StageEvaluator};
    use pawkit::pet::jb6_book::Jb6Atlas;
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{StageViewport, STAGE_Y_OFFSET};
    use pawkit::ui::settings_view::SettingsBookUi;
    use pawkit::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};
    use pawkit::ui::stage_view::{StageCommand, StageRenderer};

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(list) => {
                for s in list {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir =
        std::env::temp_dir().join(format!("peeko-ux-overhaul-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. 校验 Settings 窗口新默认尺寸与最小尺寸，以及旧配置无损迁移（Today->Music / Health->Water / More->Weather）
    assert_eq!(SETTINGS_DEFAULT_SIZE, [960.0, 680.0]);
    assert_eq!(SETTINGS_MIN_SIZE, [820.0, 560.0]);
    let legacy_json = r#"{
        "compact_mode": true,
        "stage_scale": 0.9,
        "water_goal_cups": 7,
        "water_cup_ml": 320,
        "paw_default_tab": "Today",
        "paw_enabled_tabs": ["Today", "Health", "More", "Music"]
    }"#;
    let mut legacy_settings: Settings = serde_json::from_str(legacy_json).unwrap();
    legacy_settings.sanitize();
    assert!(legacy_settings.compact_mode);
    assert!((legacy_settings.stage_scale - 0.9).abs() < 1e-4);
    assert_eq!(legacy_settings.water_goal_cups, 7);
    assert_eq!(legacy_settings.water_cup_ml, 320);
    assert_eq!(legacy_settings.paw_default_tab, PawTab::Music);
    assert_eq!(
        legacy_settings.paw_enabled_tabs,
        vec![PawTab::Music, PawTab::Water, PawTab::Weather],
        "旧页签别名反序列化后应去重并按标准顺序规范化"
    );

    // 2. 验证多帧 Stroll 漫步过程中 walk_corridor_world 锁定视口 cam_x/width 恒定零抖动，
    //    打开 Paw Panel 期间暂停自主漫步，以及 FrontSit 多帧动画下 paw_center.x 稳定不左右跳动
    let mut walk_settings = Settings::default();
    walk_settings.compact_mode = false;
    walk_settings.stage_scale = 0.85;
    walk_settings.auto_schedule = true;
    walk_settings.office_mode = false;
    walk_settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    walk_settings.paw_visibility = PawVisibility::Always;
    walk_settings.wechat_flash_enabled = false;
    walk_settings.weather_enabled = false;
    walk_settings.bluetooth_battery_remind = false;
    walk_settings.lyrics_network_enabled = false;

    let app_ctx = egui::Context::default();
    let mut app = CompanionApp::new(&app_ctx, walk_settings, false).unwrap();
    app.notify_queue.dismiss_active();
    app.bubble = None;
    app.last_work_area_px = Some((0, 0, 1920, 1040));
    app.stage.behavior.x = 340.0;
    app.stage.behavior.request(Activity::Stroll);

    let mut cam_xs = Vec::new();
    let mut widths = Vec::new();
    let mut xs = Vec::new();
    for _frame in 0..160 {
        let vp_cur = StageViewport::for_desktop(
            app.stage.behavior.x as f32,
            false,
            app.settings.stage_scale,
            false,
        );
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vp_cur.width, vp_cur.height),
            )),
            predicted_dt: 1.0 / 30.0,
            ..Default::default()
        };
        app.stage.step_frame(1.0 / 30.0, None, false);
        let _ = app_ctx.run(raw, |ctx| {
            let _ = app.update_frame(ctx, None, false);
        });
        if app.walk_corridor_world.is_some() {
            let extra = app.desktop_paw_extra_bounds(false, 1.0);
            let latched_vp = StageViewport::for_desktop_with_extra(
                app.stage.behavior.x as f32,
                false,
                app.settings.stage_scale,
                false,
                extra,
            );
            cam_xs.push(latched_vp.cam_x);
            widths.push(latched_vp.width);
            xs.push(app.stage.behavior.x);
            if cam_xs.len() >= 15 && (xs.last().unwrap() - xs.first().unwrap()).abs() > 16.0 {
                break;
            }
        }
    }
    assert!(
        cam_xs.len() >= 10,
        "Stroll 漫步阶段应锁住 walk_corridor_world 并采集至少 10 帧: got {}",
        cam_xs.len()
    );
    let walk_dx = xs.last().unwrap() - xs.first().unwrap();
    assert!(
        walk_dx.abs() > 8.0,
        "漫步期间进宝世界坐标应持续移动: first={:?}, last={:?}",
        xs.first(),
        xs.last()
    );
    for (idx, (&cx, &w)) in cam_xs.iter().zip(widths.iter()).enumerate() {
        assert!(
            (cx - cam_xs[0]).abs() < 1e-3 && (w - widths[0]).abs() < 1e-3,
            "walk_corridor_world 锁定期间窗口 cam_x/width 必须逐帧零抖动: frame={idx}, cam_x={cx} vs {}, width={w} vs {}",
            cam_xs[0],
            widths[0]
        );
    }

    // 展开猫爪面板不应暂停进宝自主活动、也不应强制让行走中的进宝坐下（且多帧下 paw_center 稳定）
    let now = Local.with_ymd_and_hms(2026, 11, 16, 20, 0, 0).unwrap();
    app.stage.behavior.current = Activity::FrontSit;
    app.stage.behavior.phase = Phase::Rest;
    app.stage.behavior.x = 420.0;
    app.execute_command(now, StageCommand::OpenPawPanel(Some(PawTab::Music)));
    assert!(app.renderer.paw_panel.open);
    let mut paw_centers_x = Vec::new();
    for _ in 0..8 {
        let vp_open = StageViewport::for_desktop_with_extra(
            app.stage.behavior.x as f32,
            false,
            app.settings.stage_scale,
            false,
            app.desktop_paw_extra_bounds(false, 1.0),
        );
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vp_open.width, vp_open.height),
            )),
            predicted_dt: 1.0 / 30.0,
            ..Default::default()
        };
        let mut snap_opt = None;
        let _ = app_ctx.run(raw, |ctx| {
            snap_opt = Some(app.update_frame(ctx, None, false).0);
        });
        assert!(
            app.stage.behavior.automatic,
            "打开百宝袋面板时不应关闭猫咪自主活动开关"
        );
        if let Some(&(l, _, r, _)) = snap_opt.as_ref().and_then(|s| s.hit_snapshot.ui_rects_px.first()) {
            paw_centers_x.push((l + r) as f32 * 0.5);
        }
    }
    assert!(paw_centers_x.len() >= 4, "应连续记录猫爪软垫坐标");
    for &px in &paw_centers_x {
        assert!(
            (px - paw_centers_x[0]).abs() < 0.5,
            "FrontSit 多帧动画下 paw_center.x 应保持稳定不左右跳动: {:?}",
            paw_centers_x
        );
    }

    // 3. 验证 SetPawEnabledTab / ApplyPawTabPreset / >=1 保底约束，以及点选侧边栏 `<`/`>` 仅在启用分页内步进
    app.execute_command(
        now,
        StageCommand::ApplyPawTabPreset(vec![PawTab::Music, PawTab::Water]),
    );
    assert_eq!(
        app.settings.effective_paw_enabled_tabs(),
        vec![PawTab::Music, PawTab::Water]
    );
    // 试图关闭最后 1 个启用页签时必须保留 >= 1 个
    app.execute_command(
        now,
        StageCommand::SetPawEnabledTab {
            tab: PawTab::Music,
            enabled: false,
        },
    );
    app.execute_command(
        now,
        StageCommand::SetPawEnabledTab {
            tab: PawTab::Water,
            enabled: false,
        },
    );
    assert_eq!(
        app.settings.effective_paw_enabled_tabs(),
        vec![PawTab::Water],
        "至少应保留 1 个启用百宝袋页签"
    );
    app.execute_command(
        now,
        StageCommand::SetPawEnabledTab {
            tab: PawTab::Focus,
            enabled: true,
        },
    );
    let enabled_pair = app.settings.effective_paw_enabled_tabs();
    assert_eq!(enabled_pair, vec![PawTab::Water, PawTab::Focus]);
    assert_eq!(PawTab::Water.next_in(&enabled_pair), PawTab::Focus);
    assert_eq!(PawTab::Focus.next_in(&enabled_pair), PawTab::Water);
    assert_eq!(PawTab::Water.prev_in(&enabled_pair), PawTab::Focus);

    // 4. 验证顶栏可直接选择启用页签，以及各页的自适应高度。
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(20261118, Personality::Gentle);
    b.automatic = false;
    b.current = Activity::FrontSit;
    b.phase = Phase::Rest;
    let stage = StageEvaluator::new(atlas, b);
    let mut daily = DailyState::load("2026-11-16");
    for i in 0..4 {
        daily.todos.push(TodoItem::new(format!("测试待办事项 #{i}"), 0));
    }
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut panel_settings = Settings::default();
    panel_settings.stage_scale = 1.0;
    panel_settings.office_mode = false;
    panel_settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    panel_settings.paw_enabled_tabs = vec![PawTab::Water, PawTab::Focus, PawTab::Music, PawTab::Todo];

    let mut renderer = StageRenderer::default();
    renderer.viewport = Some(StageViewport {
        width: 760.0,
        height: 480.0,
        cam_x: 0.0,
        cam_y: STAGE_Y_OFFSET - 140.0,
    });
    renderer.work_area_px = Some((0, 0, 1920, 1040));
    renderer.paw_panel.open = true;
    renderer.paw_panel.panel_t = 1.0;
    renderer.paw_panel.active_tab = PawTab::Water;

    let make_panel_raw = |events: Vec<egui::Event>| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(760.0, 480.0),
        )),
        events,
        ..Default::default()
    };

    let media_playing = MediaSnapshot {
        title: "自适应高度测试曲目".into(),
        artist: "Peeko Band".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        ..Default::default()
    };

    // Water 页自适应尺寸 vs 展开歌词 Music 页 / 多条 Todo 页
    let render_panel = |
        renderer: &mut StageRenderer,
        daily: &mut DailyState,
        events: Vec<egui::Event>,
        cursor: Option<egui::Pos2>,
    | {
        ctx.run(make_panel_raw(events), |ctx| {
            let mut drawer = None;
            let mut bubble = None;
            renderer.render(
                ctx,
                now,
                &stage,
                &panel_settings,
                daily,
                Pomodoro::Idle,
                0.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_playing),
                &[],
                None,
                None,
                &mut drawer,
                &mut bubble,
                cursor,
            );
        })
    };
    let mut water_full = None;
    for _ in 0..3 {
        water_full = Some(render_panel(&mut renderer, &mut daily, Vec::new(), None));
    }
    let water_size = renderer.paw_panel.current_panel_size_pt(1.0);
    let panel_r = renderer.paw_panel.panel_rect().unwrap();
    let water_frame = water_full.unwrap();
    let mut water_texts = Vec::new();
    for shape in &water_frame.shapes {
        collect_texts(&shape.shape, &mut water_texts);
    }
    assert!(water_texts.iter().all(|(text, _)| text != "<" && text != ">"));
    let tabs = panel_settings.effective_paw_enabled_tabs();
    let strip = workbench_tab_strip(&water_frame, panel_r, &ctx);
    let next_pt = workbench_tab_point(&water_frame, &ctx, strip, &tabs, PawTab::Water, PawTab::Focus);
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(next_pt),
            egui::Event::PointerButton {
                pos: next_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        render_panel(&mut renderer, &mut daily, ev, Some(next_pt));
    }
    assert_eq!(renderer.paw_panel.active_tab, PawTab::Focus);
    let focus_frame = render_panel(&mut renderer, &mut daily, Vec::new(), None);
    let strip = workbench_tab_strip(&focus_frame, renderer.paw_panel.panel_rect().unwrap(), &ctx);
    let prev_pt = workbench_tab_point(&focus_frame, &ctx, strip, &tabs, PawTab::Focus, PawTab::Water);
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(prev_pt),
            egui::Event::PointerButton {
                pos: prev_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        render_panel(&mut renderer, &mut daily, ev, Some(prev_pt));
    }
    assert_eq!(renderer.paw_panel.active_tab, PawTab::Water);

    // 验证多条 Todo 与展开歌词 Music 的自适应高度显著大于紧凑 Focus/Water 页
    renderer.paw_panel.active_tab = PawTab::Todo;
    let todo_adaptive = renderer.paw_panel.compute_adaptive_panel_size_pt(
        &panel_settings,
        &daily,
        now,
        Pomodoro::Idle,
        &weather,
        &clip_svc,
        &[],
        Some(&media_playing),
        None,
        None,
    );
    renderer.paw_panel.active_tab = PawTab::Music;
    renderer.paw_panel.lyrics_expanded = true;
    let music_expanded_adaptive = renderer.paw_panel.compute_adaptive_panel_size_pt(
        &panel_settings,
        &daily,
        now,
        Pomodoro::Idle,
        &weather,
        &clip_svc,
        &[],
        Some(&media_playing),
        None,
        None,
    );
    assert!(
        todo_adaptive.y >= 168.0
            && todo_adaptive.y <= 184.0
            && music_expanded_adaptive.y > water_size.y + 12.0,
        "双栏待办 Todo({:?}) 应保持统一标准高度且展开歌词 Music({:?}) 应大于紧凑 Water({:?})",
        todo_adaptive,
        music_expanded_adaptive,
        water_size
    );

    // 5. 无头渲染 SettingsBookUi（外观与系统 + 搜索「形态」/「百宝袋」），验证无右缘越界与关键控件完整输出
    let settings_ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&settings_ctx);
    let mut settings_ui = SettingsBookUi::default();
    settings_ui.request_open(Some(4));
    let mut s_cfg = Settings::default();
    let mut s_daily = DailyState::load("2026-11-16");
    let mut tab4_full = None;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
            )),
            ..Default::default()
        };
        tab4_full = Some(settings_ctx.run(raw, |ctx| {
            let _ = settings_ui.show_if_open(
                ctx,
                now,
                &mut s_cfg,
                &mut s_daily,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                false,
                false,
            );
        }));
    }
    let mut tab4_texts = Vec::new();
    for cs in &tab4_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut tab4_texts);
    }
    assert!(
        tab4_texts.iter().any(|(t, _)| t == "位置与展开"),
        "百宝袋首屏应显示位置设置"
    );
    for (t, r) in &tab4_texts {
        if !t.is_empty() && r.is_finite() {
            assert!(
                r.max.x <= SETTINGS_DEFAULT_SIZE[0] + 2.0,
                "设置窗文本 {t:?} 超出窗口右缘: {r:?} vs width={}",
                SETTINGS_DEFAULT_SIZE[0]
            );
        }
    }

    // 旧关键词「形态」应匹配新版桌宠显示和四种陪伴方式。
    settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::PetDisplay);
    let mut mode_full = None;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
            )),
            ..Default::default()
        };
        mode_full = Some(settings_ctx.run(raw, |ctx| {
            let _ = settings_ui.show_if_open(
                ctx,
                now,
                &mut s_cfg,
                &mut s_daily,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                false,
                false,
            );
        }));
    }
    let mut mode_texts = Vec::new();
    for cs in &mode_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut mode_texts);
    }
    for expected_mode in ["大小与位置", "自由活动", "原地陪伴", "办公模式", "贴在屏幕边缘"] {
        assert!(
            mode_texts.iter().any(|(t, _)| t.contains(expected_mode)),
            "形态设置卡片应渲染文本 {expected_mode:?}"
        );
    }
    for (t, r) in &mode_texts {
        if !t.is_empty() && r.is_finite() {
            assert!(
                r.max.x <= SETTINGS_DEFAULT_SIZE[0] + 2.0,
                "形态设置卡片文本 {t:?} 超出窗口右缘: {r:?}"
            );
        }
    }

    // 搜索「百宝袋」验证工具选择和快速开启按钮可见。
    settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::BagPages);
    let mut search_full = None;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
            )),
            ..Default::default()
        };
        search_full = Some(settings_ctx.run(raw, |ctx| {
            let _ = settings_ui.show_if_open(
                ctx,
                now,
                &mut s_cfg,
                &mut s_daily,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                false,
                false,
            );
        }));
    }
    let mut search_texts = Vec::new();
    for cs in &search_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut search_texts);
    }
    for expected in ["选择要显示的工具", "常用工具", "全部工具"] {
        assert!(
            search_texts.iter().any(|(t, _)| t.contains(expected)),
            "百宝袋设置卡片应渲染控件 {expected:?}"
        );
    }
    for (t, r) in &search_texts {
        if !t.is_empty() && r.is_finite() {
            assert!(
                r.max.x <= SETTINGS_DEFAULT_SIZE[0] + 2.0,
                "百宝袋设置卡片文本 {t:?} 超出窗口右缘: {r:?}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("[UXOverhaul] verified walk_corridor_world zero-jitter, paw_panel non-intervention, stable paw_center, 11 tabs + selectable paw_enabled_tabs, side '<'/'>' pager, adaptive sizing, and Settings 960x680 UI!");
}

#[test]
fn paw_slingshot_multi_monitor_and_reminder_closed_loop() {
    use pawkit::care::reminders::{
        active_valid_reminders, mark_reminder_presented, poll_due_snoozed_reminders,
        revert_presented_to_pending, snooze_reminder, upsert_water_reminder,
    };
    use pawkit::config::{PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{
        resolve_free_stay_placement, resolve_top_fixed_placement, MonitorWorkArea,
    };
    use pawkit::shell::paw_physics::{
        GestureOutcome, PawGestureState, HOLD_AIM_SECS, TOP_UNSNAP_THRESHOLD_PT,
    };

    // 1. Settings UI 不再暴露位置锚定与多屏位置选择器，但保留配色与“回到进宝身边”入口
    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings::default();
    assert_eq!(settings.paw_anchor_mode, PawAnchorMode::TopFixed);
    assert!(settings.paw_emphasis_enabled);
    settings.paw_anchor_mode = PawAnchorMode::FreeStay;

    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local::now();
    let mut sui = SettingsBookUi::default();
    sui.request_open_section(pawkit::ui::settings_view::SettingsSection::BagPosition);
    let mut ui_shapes = Vec::new();
    for _ in 0..2 {
        let f = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 680.0),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = sui.show_if_open(
                    ctx,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    false,
                    false,
                );
            },
        );
        ui_shapes = f.shapes;
    }
    let mut stexts = Vec::new();
    fn gather_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    gather_texts(s, out);
                }
            }
            _ => {}
        }
    }
    for cs in &ui_shapes {
        gather_texts(&cs.shape, &mut stexts);
    }
    assert!(
        !stexts.iter().any(|t| t == "猫爪锚定方式" || t == "顶部软垫所在屏幕"),
        "新执行方案已取消设置内位置与显示器切换项: {stexts:?}"
    );
    assert!(
        stexts.iter().any(|t| t.contains("回到桌宠身边")),
        "非猫旁状态在设置中应提供回到桌宠身边快捷入口"
    );

    // 2. 跨双屏（负坐标高 DPI 副屏 + 主屏）与顶部拖拽解吸 / 弹射吸顶 / 拖回进宝身旁闭环
    let monitors = [
        MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        },
        MonitorWorkArea {
            index: 1,
            work_area: (-2560, 0, 0, 1390),
            scale_factor_x100: 150,
            primary: false,
        },
    ];
    let free_p = resolve_free_stay_placement(
        [0.5, 0.92],
        Some(1),
        None,
        &monitors,
        48.0,
        46.0,
        true,
        346.0,
        210.0,
        None,
    );
    assert_eq!(free_p.resolved_monitor, 1);
    assert!(free_p.panel_opens_upward, "靠近副屏底部自由停留时面板应向上展开避免裁切");
    assert!(
        free_p.win_y_px >= monitors[1].work_area.1
            && free_p.win_y_px + (free_p.win_h_pt * free_p.monitor_ppp).round() as i32
                <= monitors[1].work_area.3,
        "自由停留面板必须严格限制在副屏工作区内"
    );

    // 从顶部固定向下拖离 -> FreeStay；再拖回进宝身体附近 -> BesideCat
    let mut gs = PawGestureState::default();
    let t0 = Instant::now();
    gs.begin_press((960, 22), (960, 22), PawAnchorMode::TopFixed, monitors[0], t0);
    let d1 = gs.tick(
        t0 + Duration::from_millis(40),
        0.016,
        Some((960, 22 + (TOP_UNSNAP_THRESHOLD_PT as i32) + 35)),
        true,
        false,
        &monitors,
        Some((1650, 920)),
        true,
    );
    assert_eq!(d1, GestureOutcome::EnteredDrag);
    let d2 = gs.tick(
        t0 + Duration::from_millis(80),
        0.016,
        Some((960, 500)),
        false,
        false,
        &monitors,
        Some((1650, 920)),
        true,
    );
    assert!(matches!(
        d2,
        GestureOutcome::Settled {
            mode: PawAnchorMode::FreeStay,
            ..
        }
    ));

    // 从 FreeStay 拖回进宝附近（距离 < 72pt）-> 自动恢复 BesideCat
    gs.begin_press((960, 500), (960, 500), PawAnchorMode::FreeStay, monitors[0], t0);
    let _ = gs.tick(
        t0 + Duration::from_millis(30),
        0.016,
        Some((1200, 700)),
        true,
        false,
        &monitors,
        Some((1650, 920)),
        true,
    );
    let ret = gs.tick(
        t0 + Duration::from_millis(60),
        0.016,
        Some((1640, 915)),
        false,
        false,
        &monitors,
        Some((1650, 920)),
        true,
    );
    assert!(matches!(
        ret,
        GestureOutcome::Settled {
            mode: PawAnchorMode::BesideCat,
            ..
        }
    ));

    // 长按 > 0.52s 进入瞄准 + Esc 取消归位
    gs.begin_press((600, 600), (600, 600), PawAnchorMode::FreeStay, monitors[0], t0);
    let aim = gs.tick(
        t0 + Duration::from_secs_f32(HOLD_AIM_SECS + 0.05),
        0.016,
        Some((602, 602)),
        true,
        false,
        &monitors,
        None,
        true,
    );
    assert_eq!(aim, GestureOutcome::EnteredAiming);
    assert!(gs.aim_overlay_snapshot().is_some());
    let esc_out = gs.tick(
        t0 + Duration::from_millis(650),
        0.016,
        Some((550, 750)),
        true,
        true,
        &monitors,
        None,
        true,
    );
    assert!(matches!(
        esc_out,
        GestureOutcome::CanceledAim {
            restore_mode: PawAnchorMode::FreeStay,
            ..
        }
    ));
    assert!(gs.is_idle());

    // 3. 提醒闭环与未列入分页的临时访问：短气泡超时不丢提醒、稍后定时唤醒、允许临时跳至未勾选分页
    let mut rem_daily = DailyState::default();
    let t_unix = now.timestamp();
    upsert_water_reminder(&mut rem_daily, &settings, t_unix);
    assert!(mark_reminder_presented(&mut rem_daily, "water-due"));
    assert!(revert_presented_to_pending(&mut rem_daily, "water-due"));
    assert_eq!(active_valid_reminders(&rem_daily, t_unix + 20).len(), 1);

    assert!(snooze_reminder(&mut rem_daily, "water-due", t_unix, 300));
    assert!(active_valid_reminders(&rem_daily, t_unix + 100).is_empty());
    let woke = poll_due_snoozed_reminders(&mut rem_daily, t_unix + 305);
    assert_eq!(woke.len(), 1);
    assert_eq!(active_valid_reminders(&rem_daily, t_unix + 305).len(), 1);

    // 即使用户未将 Calendar 放入 paw_enabled_tabs，从百宝袋临时跳转后顶部渲染帧绝不得覆盖重置它
    settings.paw_enabled_tabs = vec![PawTab::Music];
    let mut panel_st = pawkit::ui::paw_panel::PawPanelState::default();
    panel_st.open_with_tab(Some(PawTab::Calendar), PawTab::Music);
    let tp = resolve_top_fixed_placement(0.5, Some(0), &monitors[..1], 48.0, 46.0, true, 346.0, 220.0, Some(1.0));
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(tp.win_w_pt, tp.win_h_pt),
            )),
            ..Default::default()
        },
        |ctx| {
            let _ = panel_st.render_top_fixed(
                ctx,
                pawkit::ui::paw_panel::TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut rem_daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: tp,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: 0.1,
                },
            );
        },
    );
    assert_eq!(
        panel_st.active_tab,
        PawTab::Calendar,
        "百宝袋临时打开未启用分页时，绝不能被默认启用分页强制踢回"
    );

    // 验证顶部胶囊在 morph_t=0.14..=1.0 与低缩放 stage_scale=0.65 下渲染绝不发生 clamp min>max panic
    let mut morph_settings = settings.clone();
    morph_settings.stage_scale = 0.65;
    for morph in [0.15f32, 0.28, 0.45, 0.62, 0.85, 1.0] {
        let mut mp = pawkit::ui::paw_panel::PawPanelState::default();
        mp.top_capsule_morph_t = Some(morph);
        let w_pt = 58.0 + (252.0 - 58.0) * morph;
        let mp_place = pawkit::shell::native_stage::TopFixedPlacement {
            resolved_monitor: 0,
            monitor_ppp: 1.0,
            work_area: (0, 0, 1920, 1040),
            win_x_px: 800,
            win_y_px: 2,
            win_w_pt: w_pt,
            win_h_pt: 52.0,
            paw_center_x_in_win: w_pt * 0.5,
            paw_center_y_in_win: 21.0,
            panel_opens_upward: false,
            clamped_top_x: 0.5,
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(mp_place.win_w_pt, mp_place.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = mp.render_top_fixed(
                    ctx,
                    pawkit::ui::paw_panel::TopFixedPawInput {
                        now,
                        settings: &morph_settings,
                        daily: &mut rem_daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: true,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: mp_place,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 0.1,
                    },
                );
            },
        );
    }

    println!("[ExecutionPlanStagesBCE] verified direct drag/top-unsnap/return-beside-cat, slingshot aim+Esc cancel, multi-monitor upward panel, reminder lifecycle, and unlisted tab navigation!");
}
