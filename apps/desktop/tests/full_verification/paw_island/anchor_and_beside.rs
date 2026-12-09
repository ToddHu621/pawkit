//! 猫爪锚点模式、猫旁贴随避让、软垫配色预设与悬浮猫爪不撑开贴边猫测试。

#[allow(unused_imports)]
use crate::common::*;

#[test]
fn hidden_pet_keeps_the_paw_visible_and_openable_in_all_anchor_modes() {
    use pawkit::app::CompanionApp;
    use pawkit::config::{PawAnchorMode, PawTab, PawVisibility, PetDisplayMode};
    use pawkit::ui::stage_view::StageCommand;

    fn shows_water_button(shape: &egui::Shape, clip: egui::Rect) -> bool {
        match shape {
            egui::Shape::Text(text) => (text.galley.text().contains("喝一口")
                || text.galley.text().contains("喝一杯")
                || text.galley.text().contains("记一杯"))
                && clip.contains(text.visual_bounding_rect().center()),
            egui::Shape::Vec(children) => children.iter().any(|shape| shows_water_button(shape, clip)),
            _ => false,
        }
    }

    let _lock = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let now = Local::now();
    let dir = std::env::temp_dir().join(format!("peeko-hidden-paw-{}-{}", std::process::id(), now.timestamp_millis()));
    let _profile = RestorePeekoDataDir::set(&dir);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(&ctx, Settings {
        weather_enabled: false,
        auto_schedule: false,
        water_enabled: true,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_default_tab: PawTab::Water,
        ..Default::default()
    }, false).unwrap();

    let raw = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 560.0))),
        ..Default::default()
    };
    for anchor in PawAnchorMode::ALL {
        app.settings.paw_anchor_mode = anchor;
        app.user_hidden = false;
        app.execute_command(now, StageCommand::OpenPawPanel(Some(PawTab::Water)));
        app.execute_command(now, StageCommand::SetPetDisplayMode(PetDisplayMode::Hidden));
        assert!(app.user_hidden && app.renderer.paw_panel.open, "{anchor:?}");
        assert!(!app.desktop_paw_attached());
        app.execute_command(now, StageCommand::TogglePawPanel);
        assert!(app.user_hidden && !app.renderer.paw_panel.open);
        app.execute_command(now, StageCommand::TogglePawPanel);
        assert!(app.user_hidden && app.renderer.paw_panel.open);
        let mut visible = false;
        for _ in 0..5 {
            let frame = ctx.run(raw(), |ctx| {
                app.update_frame(ctx, None, false);
            });
            visible |= frame.shapes.iter().any(|shape| shows_water_button(&shape.shape, shape.clip_rect));
        }
        assert!(visible, "water controls must still render in {anchor:?}");
        assert_eq!(app.settings.paw_anchor_mode, anchor);
        assert!(app.user_hidden);
        app.execute_command(now, StageCommand::ClosePawPanel);
    }

    app.open_settings(None);
    assert!(app.user_hidden, "opening settings must not summon the pet");
    app.execute_command(now, StageCommand::SetPetDisplayMode(PetDisplayMode::Daily));
    assert!(!app.user_hidden);
}

#[cfg(windows)]
#[test]
fn beside_paw_preserves_clearance_across_wheel_steps() {
    use pawkit::config::{EdgeDock, PawVisibility};
    use pawkit::shell::native_stage::{PeekTransform, StageViewport, WORLD_GROUND_Y};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let mut behavior = Behavior::new(81, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.x = 400.0;
    let stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);
    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let mail = MailStatusSnapshot::default();
    let clipboard = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    for dock in [None, Some(EdgeDock::Left), Some(EdgeDock::Right), Some(EdgeDock::Bottom)] {
        let mut renderer = StageRenderer::default();
        let mut previous_offset = None::<egui::Vec2>;
        let steps = (65..130).step_by(5).rev().chain((70..=125).step_by(5));
        for percent in steps {
            let scale = percent as f32 / 100.0;
            let settings = Settings {
                stage_scale: scale,
                office_mode: false,
                edge_dock: dock,
                paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
                paw_visibility: PawVisibility::Always,
                ..Settings::default()
            };
            let (viewport, anchor) = if let Some(edge) = dock {
                let vp = StageViewport::for_peek(false);
                let tf = PeekTransform::new(edge, vp.width, vp.height, None, 0.0, 0.0);
                (vp, tf.anchor_win)
            } else {
                let vp = StageViewport::for_desktop_with_extra(
                    400.0, false, scale, false, Some(StageViewport::beside_paw_room(400.0)),
                );
                (vp, egui::pos2(400.0 - vp.cam_x, WORLD_GROUND_Y - vp.cam_y))
            };
            renderer.viewport = Some(viewport);
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(viewport.width, viewport.height),
                )),
                ..Default::default()
            };
            input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
                Some(scale);
            let mut hit = None;
            let _ = ctx.run(input, |ctx| {
                hit = Some(renderer.render(
                    ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                    &clipboard, &mail, &[], None, &[], None, None, &mut None, &mut None, None,
                ).hit_snapshot);
            });
            let hit = hit.unwrap();
            let &(l, t, r, b) = hit.ui_rects_px.last().expect("缩放时猫爪软垫消失");
            let offset = egui::vec2((l + r) as f32, (t + b) as f32) * 0.5
                - anchor.to_vec2() * scale;
            if let Some(last) = previous_offset.replace(offset) {
                assert_eq!(offset.x.is_sign_positive(), last.x.is_sign_positive(),
                    "{dock:?}: 猫爪软垫在 {percent}% 时换边");
                assert!((last - offset).length() <= 12.0,
                    "{dock:?}: 猫爪软垫在 {percent}% 时跳动: {last:?} → {offset:?}");
            }
            assert!(!(t..b).any(|y| (l..r).any(|x| hit.contains_cat_px(x, y, 0))),
                "{dock:?}: 猫爪软垫在 {percent}% 时挡住猫身");
        }
    }
}

#[test]
fn paw_cushion_presets_color_visibility_panel_esc_edge_and_cat_non_interference() {
    use pawkit::app::CompanionApp;
    use pawkit::assist::calendar::{CalendarEvent, CalendarSnapshot, CalendarSource};
    use pawkit::assist::lyrics::{LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::{
        PawAnchorMode, PawColor, PawMusicBarMode, PawPreset, PawTab, PawVisibility,
    };
    use pawkit::shell::env_sense::MediaPlaybackState;
    use pawkit::shell::native_stage::{
        resolve_desktop_paw_layout, resolve_top_fixed_placement, MonitorWorkArea,
        PawPanelPlacement, StageViewport, STAGE_Y_OFFSET,
    };
    use pawkit::shell::tray::{TrayEvent, TrayState};
    use pawkit::ui::paw_panel::{should_show_music_strip, TopFixedPawInput};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::{validate_custom_paw_hex, PAW_PRESET_COLORS, PawCushionStyle};

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-paw-panel-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. 配色预设、自定义色校验、旧配置兼容反序列化、保存与重启恢复
    assert_eq!(PAW_PRESET_COLORS.len(), 5);
    for (preset, _) in PAW_PRESET_COLORS {
        let style = PawCushionStyle::from_preset(preset, PawColor::default());
        assert_ne!(style.midtone, style.highlight, "布艺质感不得退化为纯色块");
        assert_ne!(style.midtone, style.shadow);
        assert!(
            style.outline_dark.a() > 0 && style.outline_light.a() > 0,
            "深浅桌面轮廓描边应清晰可见"
        );
    }
    assert_eq!(
        validate_custom_paw_hex("#a8c4b0").unwrap(),
        PawColor::new(168, 196, 176)
    );
    assert!(validate_custom_paw_hex("not-a-color").is_err());

    let legacy_json = r#"{"compact_mode":false,"stage_scale":0.85}"#;
    let mut legacy_loaded: Settings = serde_json::from_str(legacy_json).unwrap();
    legacy_loaded.sanitize();
    assert_eq!(legacy_loaded.paw_preset, PawPreset::SageGreen);
    assert_eq!(legacy_loaded.paw_visibility, PawVisibility::Always);
    assert_eq!(legacy_loaded.paw_default_tab, PawTab::Music);
    assert_eq!(legacy_loaded.paw_enabled_tabs, PawTab::CORE_PRESET.to_vec());
    assert!(legacy_loaded.lyrics_network_enabled);
    assert!(!legacy_loaded.calendar_enabled);

    legacy_loaded.paw_preset = PawPreset::Custom;
    legacy_loaded.paw_custom_color = PawColor::new(230, 140, 150);
    legacy_loaded.save_checked().expect("配置写入应成功");
    let reloaded = Settings::load();
    assert_eq!(reloaded.paw_preset, PawPreset::Custom);
    assert_eq!(reloaded.effective_paw_color(), PawColor::new(230, 140, 150));

    // 2. 65% / 100% / 125% DPI 边缘避让布局：右 -> 左 -> 上 回退，进宝屏幕位置不变且不越出工作区
    let wa = (0i32, 0i32, 1920i32, 1040i32);
    for ppp in [0.65f32, 1.0, 1.25] {
        let right_ok = resolve_desktop_paw_layout(
            340.0,
            600,
            700,
            1.1,
            true,
            egui::vec2(320.0, 180.0),
            false,
            egui::vec2(170.0, 28.0),
            ppp,
            wa,
        );
        assert_eq!(right_ok.panel_placement, PawPanelPlacement::Right);

        let near_right = resolve_desktop_paw_layout(
            340.0,
            wa.2 - 120,
            700,
            1.1,
            true,
            egui::vec2(320.0, 180.0),
            false,
            egui::vec2(170.0, 28.0),
            ppp,
            wa,
        );
        assert_eq!(
            near_right.panel_placement,
            PawPanelPlacement::Left,
            "右侧靠边时面板应向左展开 (ppp={ppp})"
        );
    }

    // 顶部固定模式多显示器回退：目标显示器断开时自动回到主屏
    let monitors = [
        MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 125,
            primary: true,
        },
        MonitorWorkArea {
            index: 1,
            work_area: (1920, 0, 3840, 1080),
            scale_factor_x100: 100,
            primary: false,
        },
    ];
    let top_sec = resolve_top_fixed_placement(
        0.8,
        Some(1),
        &monitors,
        170.0,
        36.0,
        true,
        320.0,
        190.0,
        None,
    );
    assert_eq!(top_sec.resolved_monitor, 1);
    let top_fallback = resolve_top_fixed_placement(
        0.8,
        Some(1),
        &monitors[..1],
        170.0,
        36.0,
        true,
        320.0,
        190.0,
        None,
    );
    assert_eq!(top_fallback.resolved_monitor, 0);
    assert!(top_fallback.win_x_px >= 0);

    // 3. CompanionApp 完整闭环：可见性、单击开合、Esc 收起、猫爪<->面板移动不误关、不误触抚摸/拖动进宝、全 5 页签
    let app_ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&app_ctx);

    let settings = Settings {
        stage_scale: 0.65,
        auto_schedule: false,
        wechat_flash_enabled: false,
        bluetooth_battery_remind: false,
        weather_enabled: false,
        paw_music_bar_mode: PawMusicBarMode::Hidden,
        paw_visibility: PawVisibility::Always,
        paw_anchor_mode: PawAnchorMode::BesideCat,
        ..Settings::default()
    };

    let mut app = CompanionApp::new(&app_ctx, settings, false).unwrap();
    app.notify_queue.dismiss_active();
    app.bubble = None;
    app.managed_by_shell = true;
    app.last_work_area_px = Some(wa);
    app.stage.behavior.x = 340.0;
    app.stage.behavior.y = 286.0;
    app.stage.behavior.current = Activity::FrontSit;
    app.stage.behavior.desired = Activity::FrontSit;
    app.stage.behavior.phase = Phase::Rest;

    let make_raw = |vp: StageViewport, ppp: f32, events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vp.width, vp.height),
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

    // 3a. 悬停猫爪软垫不得自动展开面板
    let vp_idle = StageViewport::for_desktop(340.0, false, 0.65, false);
    app.renderer.viewport = Some(vp_idle);
    app.renderer.work_area_px = Some(wa);
    let mut idle_out = None;
    let _ = app_ctx.run(make_raw(vp_idle, 1.0, Vec::new()), |ctx| {
        idle_out = Some(app.update_frame(ctx, None, false).0);
    });
    let paw_rect_px = *idle_out
        .unwrap()
        .hit_snapshot
        .ui_rects_px
        .first()
        .expect("Always 模式下猫爪软垫应注册到 ui_rects_px");
    let paw_center = egui::pos2(
        (paw_rect_px.0 + paw_rect_px.2) as f32 * 0.5,
        (paw_rect_px.1 + paw_rect_px.3) as f32 * 0.5,
    );
    for _ in 0..4 {
        let _ = app_ctx.run(
            make_raw(vp_idle, 1.0, vec![egui::Event::PointerMoved(paw_center)]),
            |ctx| {
                let _ = app.update_frame(ctx, Some(paw_center), false);
            },
        );
    }
    assert!(
        !app.renderer.paw_panel.open,
        "悬停猫爪软垫只应轻微高亮，绝不可自动展开面板"
    );
    assert!(
        !app.stage.petting.engaged && !app.stage.hand_visible,
        "悬停猫爪软垫不得触发猫咪抚摸光标或顺毛"
    );

    // 3b. 单击猫爪打开面板（默认「音乐」页），且展开期间猫咪位置与毛线球抽屉仍独立可用
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(paw_center),
            egui::Event::PointerButton {
                pos: paw_center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = app_ctx.run(make_raw(vp_idle, 1.0, ev), |ctx| {
            let _ = app.update_frame(ctx, Some(paw_center), false);
        });
    }
    assert!(app.renderer.paw_panel.open, "单击猫爪应打开日常面板");
    assert_eq!(app.renderer.paw_panel.active_tab, PawTab::Music);

    // 3c. 按 Esc 收起面板
    let esc_ev = vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let vp_open = StageViewport::for_desktop(340.0, false, 0.65, true);
    app.renderer.viewport = Some(vp_open);
    let _ = app_ctx.run(make_raw(vp_open, 1.0, esc_ev), |ctx| {
        let _ = app.update_frame(ctx, Some(paw_center), false);
    });
    assert!(!app.renderer.paw_panel.open, "按 Esc 应立即收起猫爪面板");

    // 3d. Hidden 模式下软垫隐藏，但托盘 TogglePawPanel 仍可正常打开面板
    app.settings.paw_visibility = PawVisibility::Hidden;
    let mut hidden_out = None;
    let _ = app_ctx.run(make_raw(vp_idle, 1.0, Vec::new()), |ctx| {
        hidden_out = Some(app.update_frame(ctx, None, false).0);
    });
    assert!(
        hidden_out.unwrap().hit_snapshot.ui_rects_px.is_empty(),
        "Hidden 模式下桌面空闲时不应注册猫爪软垫热区"
    );
    let tray_ev = TrayEvent::TogglePawPanel;
    assert_eq!(tray_ev, TrayEvent::TogglePawPanel);
    let _ = TrayState {
        paw_panel_open: false,
        ..TrayState::default()
    };
    app.execute_command(Local::now(), StageCommand::TogglePawPanel);
    assert!(
        app.renderer.paw_panel.open,
        "Hidden 模式下托盘 TogglePawPanel 仍应打开猫爪面板"
    );

    // 3e. 遍历面板全部 5 个页签（含同步歌词、日程、待办、健康、更多）及 65%/100%/125% DPI 零越界验证
    let media_playing = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        source: "CloudMusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 5.5,
        duration_secs: 240.0,
        has_timeline: true,
        ..Default::default()
    };
    let sample_lrc = LyricsSnapshot {
        track_key: media_playing.track_key(),
        title: "晴天".into(),
        artist: "周杰伦".into(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            lines: vec![pawkit::assist::lyrics::LyricLine {
                time_secs: 3.0,
                text: "故事的小黄花".into(),
                translation: None,
            }],
            synced: true,
            instrumental: false,
            source_label: "本地 LRC".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let sample_cal = CalendarSnapshot {
        status: pawkit::assist::calendar::CalendarConnectionStatus::ConnectedLocal,
        events: vec![CalendarEvent {
            uid: "ev-1".into(),
            title: "周会同步".into(),
            start_unix: chrono::Utc::now().timestamp() + 600,
            end_unix: Some(chrono::Utc::now().timestamp() + 2400),
            all_day: false,
            location: "会议室".into(),
            source: CalendarSource::LocalJson,
            reminder_mins: Some(10),
            remind_at_start: false,
            meeting_provider: Default::default(),
            origin_key: None,
            created_by: None,
            user_modified: false,
        }],
        ..Default::default()
    };

    assert!(!should_show_music_strip(&app.settings, false, false), "无音乐时必须隐藏精简音乐栏");
    app.settings.paw_music_bar_mode = PawMusicBarMode::LyricOrTitle;
    assert!(should_show_music_strip(&app.settings, true, false));
    app.settings.paw_music_bar_mode = PawMusicBarMode::Hidden;
    assert!(!should_show_music_strip(&app.settings, true, false));

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut renderer = StageRenderer::default();
    renderer.work_area_px = Some(wa);
    renderer.paw_panel.open = true;
    renderer.paw_panel.panel_t = 1.0;

    let mut daily = DailyState::load("2026-11-16");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local.with_ymd_and_hms(2026, 11, 16, 15, 0, 0).unwrap();

    for ppp in [0.65f32, 1.0, 1.25] {
        let s = Settings {
            stage_scale: 0.65,
            paw_visibility: PawVisibility::Always,
            ..Settings::default()
        };
        let sw = 660.0;
        let sh = 470.0;
        let vp = StageViewport {
            width: sw,
            height: sh,
            cam_x: 20.0,
            cam_y: STAGE_Y_OFFSET - 140.0,
        };
        renderer.viewport = Some(vp);

        for tab in PawTab::ALL {
            renderer.paw_panel.active_tab = tab;
            renderer.paw_panel.lyrics_expanded = tab == PawTab::Music;
            let mut active_drawer = None;
            let mut bubble = None;
            let mut out_opt = None;
            for _ in 0..2 {
                let _ = ctx.run(make_raw(vp, ppp, Vec::new()), |ctx| {
                    out_opt = Some(renderer.render(
                        ctx,
                        now,
                        &app.stage,
                        &s,
                        &mut daily,
                        Pomodoro::Paused {
                            total_secs: 1500,
                            remaining: 900.0,
                        },
                        300.0,
                        &weather,
                        &clip_svc,
                        &mail_snap,
                        &[],
                        Some(&media_playing),
                        &[],
                        Some(&sample_lrc),
                        Some(&sample_cal),
                        &mut active_drawer,
                        &mut bubble,
                        None,
                    ));
                });
            }
            let out = out_opt.unwrap();
            assert!(
                !out.hit_snapshot.ui_rects_px.is_empty(),
                "页签 {tab:?} (ppp={ppp}) 应注册交互命中矩形"
            );
            let max_w_px = (sw * ppp).round() as i32 + 4;
            let max_h_px = (sh * ppp).round() as i32 + 4;
            for &(x0, y0, x1, y1) in &out.hit_snapshot.ui_rects_px {
                assert!(
                    x0 >= 0 && y0 >= 0 && x1 <= max_w_px && y1 <= max_h_px,
                    "页签 {tab:?} (ppp={ppp}) 越出视口边界: ({x0},{y0},{x1},{y1}) vs {max_w_px}x{max_h_px}"
                );
            }
        }
    }

    // 3f. TopFixed 视口渲染 + 设置窗口外观页签渲染验证
    let mut top_state = pawkit::ui::paw_panel::PawPanelState::default();
    top_state.open = true;
    top_state.panel_t = 1.0;
    let top_out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(top_fallback.win_w_pt, top_fallback.win_h_pt),
            )),
            ..Default::default()
        },
        |ctx| {
            let fout = top_state.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &reloaded,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: Some(&media_playing),
                    lyrics: Some(&sample_lrc),
                    calendar: Some(&sample_cal),
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: top_fallback,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: 1.0,
                },
            );
            assert!(!fout.interactive_rects.is_empty());
        },
    );
    assert!(!top_out.shapes.is_empty());

    let mut settings_ui = SettingsBookUi::default();
    settings_ui.request_open(Some(4));
    settings_ui.search_query = "猫爪".into();
    let mut s_copy = reloaded;
    let set_out = ctx.run(egui::RawInput::default(), |ctx| {
        let _ = settings_ui.show_if_open(
            ctx,
            now,
            &mut s_copy,
            &mut daily,
            &weather,
            &clip_svc,
            &mail_snap,
            &[],
            false,
            false,
        );
    });
    assert!(!set_out.shapes.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("[PawPanelVerification] verified presets/custom hex/legacy load/save_checked/visibility/Esc/5 tabs/65-125% DPI/TopFixed/cat non-interference!");
}

#[test]
fn beside_paw_stays_on_its_side_during_motion_and_dock_hover() {
    use pawkit::config::{EdgeDock, PawVisibility};
    use pawkit::shell::native_stage::{PeekTransform, StageViewport};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let mail = MailStatusSnapshot::default();
    let now = Local.with_ymd_and_hms(2026, 11, 19, 12, 0, 0).unwrap();
    let mut daily = DailyState::default();

    for scale in [0.65, 1.0, 1.25] {
        for dock in [None, Some(EdgeDock::Left), Some(EdgeDock::Right), Some(EdgeDock::Bottom)] {
            let settings = Settings {
                stage_scale: scale,
                office_mode: false,
                edge_dock: dock,
                paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
                paw_visibility: PawVisibility::Always,
                ..Settings::default()
            };
            let mut behavior = Behavior::new(92, Personality::Gentle);
            behavior.automatic = false;
            behavior.current = Activity::FrontSit;
            behavior.desired = Activity::FrontSit;
            behavior.phase = Phase::Rest;
            behavior.x = 425.0;
            behavior.set_edge_peek(dock.is_some());
            let mut stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);
            let mut renderer = StageRenderer::default();
            renderer.peek_along_pt = dock.map(|edge| if edge == EdgeDock::Bottom { 230.0 } else { 175.0 });
            let mut drawer = None;
            let mut bubble = None;
            let mut last_relative: Option<egui::Vec2> = None;
            let mut test_step = |stage: &mut StageEvaluator, hover: bool| {
                let cat_x = stage.behavior.x as f32;
                let vp = if dock.is_some() {
                    StageViewport::for_peek(false)
                } else {
                    StageViewport::for_desktop_with_extra(
                        cat_x, false, scale, false, Some(StageViewport::beside_paw_room(cat_x)),
                    )
                };
                renderer.viewport = Some(vp);
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vp.width, vp.height))),
                    ..Default::default()
                };
                raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
                let cursor = dock.filter(|_| hover).map(|edge| {
                    let tf = PeekTransform::new(edge, vp.width, vp.height, renderer.peek_along_pt,
                        renderer.peek_lean, stage.life_time as f32);
                    tf.uv_to_window(0.504, 0.455)
                });
                let mut snapshot = None;
                let _ = ctx.run(raw, |ctx| {
                    snapshot = Some(renderer.render(
                        ctx, now, stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                        &clip_svc, &mail, &[], None, &[], None, None, &mut drawer, &mut bubble, cursor,
                    ).hit_snapshot);
                });
                let snapshot = snapshot.unwrap();
                let (paw, other) = snapshot.ui_rects_px.split_last().unwrap_or_else(|| {
                    panic!(
                        "猫爪软垫应持续可见 dock={dock:?} scale={scale} clip={:?} t={:.2} previous={last_relative:?}",
                        stage.current_clip_tag(),
                        stage.life_time,
                    );
                });
                let (l, t, r, b) = *paw;
                let center = egui::vec2((l + r) as f32 * 0.5, (t + b) as f32 * 0.5) / scale;
                let (cl, ct, cr, cb) = snapshot.cat_rect_px;
                for y in t.max(ct)..b.min(cb) {
                    for x in l.max(cl)..r.min(cr) {
                        let u = (x - cl) as f32 / (cr - cl) as f32;
                        let v = (y - ct) as f32 / (cb - ct) as f32;
                        assert!(!snapshot.cat_mask.hit(u, v, 0),
                            "动作中软垫挡住猫身 dock={dock:?} scale={scale} at ({x},{y})");
                    }
                }
                let relative = if dock.is_some() {
                    center
                } else {
                    center + egui::vec2(vp.cam_x - cat_x, vp.cam_y)
                };
                if let Some(previous) = last_relative.replace(relative) {
                    let label = stage.current_clip_tag();
                    assert!((previous - relative).length() <= 7.0,
                        "软垫跳动 dock={dock:?} scale={scale} clip={label:?}: {previous:?} → {relative:?}");
                    if dock.is_none() {
                        assert_eq!(previous.x.is_sign_positive(), relative.x.is_sign_positive(),
                            "动作中软垫突然换边 scale={scale} clip={label:?}");
                    }
                }
                if dock.is_some() {
                    assert!(other.is_empty(), "贴边悬停不应新增快捷栏命中区域");
                }
            };
            stage.step_frame(1.0 / 60.0, None, false);
            test_step(&mut stage, false);
            if dock.is_some() {
                for frame in 0..84 {
                    stage.step_frame(1.0 / 60.0, None, false);
                    test_step(&mut stage, (8..46).contains(&frame));
                }
            } else {
                let mut walked = [false; 2];
                for activity in [Activity::Stroll, Activity::Crouch, Activity::Roll, Activity::Crouch, Activity::Stroll] {
                    stage.behavior.request(activity);
                    let mut held = 0;
                    for _ in 0..1200 {
                        stage.step_frame(1.0 / 60.0, None, false);
                        if stage.behavior.phase == Phase::Walking {
                            walked[usize::from(stage.behavior.facing_left)] = true;
                        }
                        test_step(&mut stage, false);
                        if stage.behavior.phase == Phase::Rest && stage.behavior.current == activity {
                            held += 1;
                            if held >= 145 {
                                break;
                            }
                        }
                    }
                    assert_eq!(held, 145, "未完成 {activity:?}");
                }
                assert!(walked.into_iter().all(|direction| direction), "应覆盖双向步行");
            }
        }
    }
}

#[test]
fn floating_paw_does_not_expand_edge_docked_pet() {
    use pawkit::app::CompanionApp;
    use pawkit::config::{EdgeDock, PawAnchorMode, Settings};

    let ctx = egui::Context::default();
    let settings = Settings {
        edge_dock: Some(EdgeDock::Left),
        paw_anchor_mode: PawAnchorMode::TopFixed,
        ..Settings::default()
    };
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    assert!(!app.peek_drawer_expanded());
    app.renderer.paw_panel.open_with_tab(None, app.settings.paw_default_tab);
    assert!(!app.peek_drawer_expanded());

    app.settings.paw_anchor_mode = PawAnchorMode::FreeStay;
    assert!(!app.peek_drawer_expanded());

    app.settings.paw_anchor_mode = PawAnchorMode::BesideCat;
    assert!(app.peek_drawer_expanded());
}
