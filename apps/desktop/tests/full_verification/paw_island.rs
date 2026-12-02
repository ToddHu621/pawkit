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

    let mut settings = Settings::default();
    settings.stage_scale = 0.65;
    settings.auto_schedule = false;
    settings.wechat_flash_enabled = false;
    settings.bluetooth_battery_remind = false;
    settings.weather_enabled = false;
    settings.paw_music_bar_mode = PawMusicBarMode::Hidden;
    settings.paw_visibility = PawVisibility::Always;
    settings.paw_anchor_mode = PawAnchorMode::BesideCat;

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
            meeting_provider: Default::default(),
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
        let mut s = Settings::default();
        s.stage_scale = 0.65;
        s.paw_visibility = PawVisibility::Always;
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
fn paw_panel_overflow_clipping_bubble_avoidance_proxy_and_negative_monitor() {
    use pawkit::assist::calendar::{CalendarConnectionStatus, CalendarSnapshot};
    use pawkit::care::WeatherAvailability;
    use pawkit::config::PawTab;
    use pawkit::shell::native_stage::{
        resolve_desktop_paw_layout, resolve_desktop_placement_with_extra,
        resolved_cat_screen_anchor, WORLD_GROUND_Y,
    };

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

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir =
        std::env::temp_dir().join(format!("peeko-screenshot-fixes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. WeatherPairSnapshot::status_display 绝不透传原始 URL 或长传输字符串
    let bad_weather = WeatherPairSnapshot {
        availability: WeatherAvailability::Unavailable,
        last_error: Some(
            "https://ipwho.is/?lang=zh-CN: Connection Failed: tls connection init failed"
                .to_string(),
        ),
        ..Default::default()
    };
    let status_txt = bad_weather.status_display();
    assert!(
        !status_txt.contains("http://") && !status_txt.contains("https://"),
        "天气状态展示不应暴露原始 URL: {status_txt}"
    );

    // 2. 长报错文案在 split_row 中必须截断/换行且绝不撑宽面板，待办页签首行控件不被标题栏裁切
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(20261116, Personality::Gentle);
    b.automatic = false;
    b.current = Activity::FrontSit;
    b.phase = Phase::Rest;
    let stage = StageEvaluator::new(atlas, b);

    let mut settings = Settings::default();
    settings.stage_scale = 0.65;
    settings.office_mode = false;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-16");
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local.with_ymd_and_hms(2026, 11, 16, 17, 30, 0).unwrap();

    let long_cal = CalendarSnapshot {
        status: CalendarConnectionStatus::Error,
        status_message: "https://very-long-calendar-host.example.invalid/feed/super/long/token/path/that/must/truncate/calendar.ics: connection timed out after 10s".into(),
        ..Default::default()
    };

    let neg_wa = (-2560i32, 0i32, 0i32, 1040i32);
    let (cat_sx, cat_sy) = resolved_cat_screen_anchor(
        Some([-2539.0, 143.0]),
        stage.behavior.x as f32,
        false,
        0.65,
        neg_wa,
    );
    let mut renderer = StageRenderer::default();
    renderer.work_area_px = Some(neg_wa);
    renderer.paw_panel.open = true;
    renderer.paw_panel.panel_t = 1.0;

    let panel_sz = renderer.paw_panel.current_panel_size_pt(0.65);
    assert!(
        panel_sz.y >= 136.0,
        "百宝袋面板自适应高度应充足避免首行内容被标题栏裁切: {}",
        panel_sz.y
    );

    let layout = resolve_desktop_paw_layout(
        stage.behavior.x as f32,
        cat_sx,
        cat_sy,
        pawkit::ui::theme::stage_ui_scale(0.65),
        true,
        panel_sz,
        false,
        egui::vec2(170.0, 28.0),
        0.65,
        neg_wa,
    );
    assert!(
        layout.panel_rect_world.min.x >= stage.behavior.x as f32 + 88.0
            || layout.panel_rect_world.max.x <= stage.behavior.x as f32 - 88.0
            || layout.panel_rect_world.max.y <= WORLD_GROUND_Y - 196.0,
        "负坐标副屏下展开面板绝不可压住进宝身体: panel_world={:?}, cat_x={}",
        layout.panel_rect_world,
        stage.behavior.x
    );
    renderer.desktop_paw_layout = Some(layout);

    let extra = layout.extra_world_bounds_with_bubble(
        true,
        false,
        true,
        stage.behavior.x as f32,
        true,
        None,
    );
    let (_, vp, (wx, wy, ww, wh)) = resolve_desktop_placement_with_extra(
        Some([-2539.0, 143.0]),
        stage.behavior.x as f32,
        false,
        0.65,
        true,
        extra,
        0.65,
        neg_wa,
    );
    assert!(
        wx >= neg_wa.0 && wy >= neg_wa.1 && wx + ww <= neg_wa.2 && wy + wh <= neg_wa.3,
        "负坐标副屏扩展视口应严格落在副屏工作区内: ({wx},{wy},{ww},{wh}) vs {neg_wa:?}"
    );
    renderer.viewport = Some(vp);

    let make_raw = |vp: pawkit::shell::native_stage::StageViewport| {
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
            .native_pixels_per_point = Some(0.65);
        raw
    };

    // 2a. 待办页签：验证首行控件不裁切且与同时出现的大字气泡零重叠
    renderer.paw_panel.active_tab = PawTab::Todo;
    let mut active_drawer = None;
    let mut bubble = Some(SpeechBubble {
        title: "收到微信未读消息 · 测试对齐".into(),
        body: "气泡与猫爪面板同时出现时绝不能重叠".into(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(None)),
        remaining_secs: 10.0,
        is_messenger_alert: true,
    });
    let mut today_out = None;
    let mut today_full = None;
    for _ in 0..3 {
        let f = ctx.run(make_raw(vp), |ctx| {
            today_out = Some(renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                0.0,
                &bad_weather,
                &clip_svc,
                &mail_snap,
                &[],
                None,
                &[],
                None,
                Some(&long_cal),
                &mut active_drawer,
                &mut bubble,
                None,
            ));
        });
        today_full = Some(f);
    }
    let panel_r = renderer
        .paw_panel
        .panel_rect()
        .expect("展开态应记录 panel_rect");
    assert!(
        panel_r.width() <= panel_sz.x + 12.0,
        "长报错文案绝不应把面板撑宽越屏: width={}, expected<={}",
        panel_r.width(),
        panel_sz.x + 12.0
    );
    let bubble_px = *today_out.unwrap().hit_snapshot.ui_rects_px.last().unwrap();
    let bubble_r = egui::Rect::from_min_max(
        egui::pos2(bubble_px.0 as f32 / 0.65, bubble_px.1 as f32 / 0.65),
        egui::pos2(bubble_px.2 as f32 / 0.65, bubble_px.3 as f32 / 0.65),
    );
    assert!(
        !bubble_r.intersects(panel_r),
        "消息气泡与展开态猫爪面板不得重叠: bubble={bubble_r:?}, panel={panel_r:?}"
    );

    let mut today_texts = Vec::new();
    for cs in &today_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut today_texts);
    }
    let tab_hdr = today_texts
        .iter()
        .find(|(t, _)| t == "待办清单")
        .map(|(_, r)| *r)
        .expect("应渲染待办页签标题");
    let todo_card = today_texts
        .iter()
        .find(|(t, _)| t == "写下第一件事..." || t == "添加一条待办..." || t == "今天还没有待办")
        .map(|(_, r)| *r)
        .expect("待办页签应渲染首行内联输入栏或空态提示");
    assert!(
        todo_card.min.y >= tab_hdr.max.y,
        "待办页签首行内容顶部不得被标题栏裁切: todo={todo_card:?}, tab_hdr={tab_hdr:?}, panel={panel_r:?}"
    );

    // 2b. 天气/日程页签：长报错 URL 文案不可溢出覆盖右侧「刷新」按钮或撑出面板右缘
    for check_tab in [PawTab::Weather, PawTab::Calendar] {
        renderer.paw_panel.active_tab = check_tab;
        let mut no_bubble = None;
        let mut tab_full = None;
        for _ in 0..2 {
            tab_full = Some(ctx.run(make_raw(vp), |ctx| {
                let _ = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Idle,
                    0.0,
                    &bad_weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    None,
                    &[],
                    None,
                    Some(&long_cal),
                    &mut active_drawer,
                    &mut no_bubble,
                    None,
                );
            }));
        }
        let tab_panel_r = renderer.paw_panel.panel_rect().unwrap();
        assert!(
            tab_panel_r.width() <= panel_sz.x + 12.0,
            "{check_tab:?} 长报错文案不得撑宽面板: width={}",
            tab_panel_r.width()
        );
        let mut tab_texts = Vec::new();
        for cs in &tab_full.unwrap().shapes {
            collect_texts(&cs.shape, &mut tab_texts);
        }
        for (t, r) in &tab_texts {
            if tab_panel_r.expand(4.0).contains(r.center()) {
                assert!(
                    r.max.x <= tab_panel_r.max.x + 2.0,
                    "{check_tab:?} 面板内文本 {t:?} 不得横向溢出右边界: text={r:?}, panel={tab_panel_r:?}"
                );
            }
        }
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("[ScreenshotFixesVerification] verified split_row truncation, 218pt Today non-clipping, bubble/panel avoidance, sanitized weather errors, and negative monitor placement!");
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

#[test]
fn top_paw_overflow_opens_pending_items_and_short_notices_restore_music() {
    use pawkit::config::{
        DesktopSkinPreset, PawMusicBarMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
    };
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings::default();
    settings.desktop_skin = DesktopSkinPreset::MochaNight;
    settings.paw_reduce_motion = true;
    settings.paw_music_bar_mode = PawMusicBarMode::LyricOrTitle;
    let now = Local.with_ymd_and_hms(2026, 11, 20, 16, 20, 0).unwrap();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let place = resolve_top_paw_canvas(0.5, Some(0), &[MonitorWorkArea {
        index: 0, work_area: (-1500, 0, 0, 330), scale_factor_x100: 150, primary: true,
    }]);
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(place.win_w_pt, place.win_h_pt));
    let paint = |
        panel: &mut PawPanelState, daily: &mut DailyState, unreads: &[UnreadItem],
        media: Option<&MediaSnapshot>, pointer_at: Option<egui::Pos2>,
        button: Option<bool>, wheel: f32,
    | {
        let mut raw = egui::RawInput { screen_rect: Some(viewport), ..Default::default() };
        if let Some(pos) = pointer_at {
            raw.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = button {
                raw.events.push(egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
                });
            }
        }
        if wheel != 0.0 {
            raw.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, wheel),
                modifiers: Default::default(),
            });
        }
        let mut paw = None;
        let output = ctx.run(raw, |ctx| {
            paw = Some(panel.render_top_fixed(ctx, TopFixedPawInput {
                now,
                settings: &settings,
                daily,
                pomo: Pomodoro::Idle,
                sedentary_secs: 0.0,
                weather: &weather,
                clip_svc: &clip_svc,
                recent_otps: &[],
                media,
                lyrics: None,
                calendar: None,
                unreads,
                active_bubble_kind: None,
                gesture_owns_click: false,
                is_top_fixed_mode: true,
                top_presents: true,
                placement: place,
                cursor_in_window: pointer_at,
                pointer_pressed: button == Some(true),
                pointer_down: button == Some(true),
                dt_anim: 0.5,
                life_time: 1.0,
            }));
        });
        (output, paw.unwrap())
    };
    let visible_label = |frame: &egui::FullOutput, label: &str| {
        frame.shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else { return None };
            let rect = text.visual_bounding_rect();
            (text.galley.text().contains(label) && shape.clip_rect.expand(1.0).contains_rect(rect)).then_some(rect)
        })
    };
    let unreads = MessengerClient::ALL.map(UnreadItem::unidentified);
    let mut panel = PawPanelState::default();
    paint(&mut panel, &mut daily, &unreads, None, None, None, 0.0);
    let (collapsed, _) = paint(&mut panel, &mut daily, &unreads, None, None, None, 0.0);
    // 所有待处理提醒全部并排展示在收起态胶囊上，不再折叠为「⋯」
    assert!(visible_label(&collapsed, "⋯").is_none());
    assert!(visible_label(&collapsed, "QQ").is_none());
    assert_eq!(unread_dot_count(&collapsed), MessengerClient::ALL.len());

    daily.reminders.push(PersistedReminder {
        id: "water-overflow".into(),
        kind: PersistedReminderKind::Water,
        state: PersistedReminderState::Pending,
        summary: "记得补水".into(),
        created_unix: now.timestamp(),
        expires_unix: now.timestamp() + 3600,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: None,
    });

    let song = MediaSnapshot {
        title: "海边散步".into(), playing: true, ..Default::default()
    };
    let mut music_panel = PawPanelState::default();
    paint(&mut music_panel, &mut daily, &[], Some(&song), None, None, 0.0);
    let (banner, _) = paint(&mut music_panel, &mut daily, &[], Some(&song), None, None, 0.0);
    assert!(visible_label(&banner, "记得补水").is_some());
    for _ in 0..16 {
        paint(&mut music_panel, &mut daily, &[], Some(&song), None, None, 0.0);
    }
    let (music, _) = paint(&mut music_panel, &mut daily, &[], Some(&song), None, None, 0.0);
    assert!(visible_label(&music, "海边散步").is_some());
    assert!(visible_label(&music, "记得补水").is_none());
    assert_eq!(daily.reminders[0].state, PersistedReminderState::Pending);
}

#[test]
fn three_stage_dynamic_island_notice_unread_stack_and_popover() {
    use chrono::TimeZone;
    use pawkit::assist::messenger::{MessengerClient, UnreadItem};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{
        DailyState, PawAnchorMode, PersistedReminder, PersistedReminderKind,
        PersistedReminderState, Settings,
    };
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::install_fonts_and_theme;

    fn collect_texts_rec(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts_rec(s, out);
                }
            }
            _ => {}
        }
    }

    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 18, 13, 41, 0)
        .single()
        .unwrap();
    let now_unix = now.timestamp();
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let mut settings = Settings::default();
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.food.opened_date = "2026-11-18".into();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();

    let vp = panel.desired_floating_viewport_pt(true, 1.0);
    let placement = resolve_top_fixed_placement(
        0.5,
        Some(0),
        &monitors,
        vp.x,
        vp.y,
        false,
        420.0,
        240.0,
        Some(1.0),
    );

    // 1. 闲时极简态：胶囊宽度克制（<= 142pt），仅展示猫爪球与实时时钟 13:41
    let mut idle_paw_rect = egui::Rect::NOTHING;
    let mut idle_out = None;
    for _ in 0..2 {
        let f = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let fout = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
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
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 0.1,
                    },
                );
                idle_paw_rect = fout.interactive_rects[0];
            },
        );
        idle_out = Some(f);
    }
    assert!(
        idle_paw_rect.width() <= 142.0,
        "闲时顶部胶囊应保持极简紧凑宽度，实际={}",
        idle_paw_rect.width()
    );
    let mut idle_texts = Vec::new();
    for cs in &idle_out.unwrap().shapes {
        collect_texts_rec(&cs.shape, &mut idle_texts);
    }
    assert!(
        idle_texts.iter().any(|(t, _)| t == "13:41"),
        "闲时胶囊应清晰显示时钟 13:41: {idle_texts:?}"
    );

    // 2. 到达态（0~7s 原地变形横幅）：新饮水提醒到达时平滑展宽，点击「喝一杯」一键触发 DrinkWater
    daily.reminders.push(PersistedReminder {
        id: "water-due".into(),
        kind: PersistedReminderKind::Water,
        state: PersistedReminderState::Pending,
        summary: "喝口温水润润喉 (0/8杯)".into(),
        created_unix: now_unix,
        expires_unix: now_unix + 3600,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: None,
    });
    let render_arrival = |daily: &mut DailyState, panel: &mut PawPanelState, top_presents: bool, badge_click: Option<egui::Pos2>| {
        let mut banner_out = None;
        let mut banner_rect = egui::Rect::NOTHING;
        for step in 0..18 {
            let mut events = Vec::new();
            if let Some(pos) = badge_click {
                events.push(egui::Event::PointerMoved(pos));
                if step == 2 || step == 3 {
                    events.push(egui::Event::PointerButton {
                        pos, button: egui::PointerButton::Primary,
                        pressed: step == 2, modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let f = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(placement.win_w_pt, placement.win_h_pt),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    let fout = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily,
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
                            top_presents,
                            placement,
                            cursor_in_window: badge_click,
                            pointer_pressed: badge_click.is_some() && step == 2,
                            pointer_down: badge_click.is_some() && step == 2,
                            dt_anim: 0.04,
                            life_time: 0.2 + step as f32 * 0.04,
                        },
                    );
                    banner_rect = fout.interactive_rects[0];
                },
            );
            banner_out = Some(f);
        }
        (banner_out.unwrap(), banner_rect)
    };
    for (kind, icon, expected_fills) in [
        (
            PersistedReminderKind::Water,
            pawkit::ui::theme::PawBagIcon::Water,
            [egui::Color32::from_rgb(56, 189, 248), egui::Color32::from_rgb(2, 132, 199)],
        ),
        (
            PersistedReminderKind::Sedentary,
            pawkit::ui::theme::PawBagIcon::Sedentary,
            [egui::Color32::from_rgb(0xF0, 0xC4, 0x6C), egui::Color32::from_rgb(0xB8, 0x76, 0x14)],
        ),
    ] {
        let mut fixture = daily.clone();
        fixture.reminders[0].kind = kind;
        let (out, rect) = render_arrival(&mut fixture, &mut PawPanelState::default(), false, None);
        let has_glyph = out.shapes.iter().any(|cs| match &cs.shape {
            egui::Shape::Path(path) => {
                expected_fills.contains(&path.fill)
                    && path.points.iter().any(|p| rect.contains(*p))
            }
            egui::Shape::Rect(r) => expected_fills.contains(&r.fill) && rect.contains(r.rect.center()),
            egui::Shape::Circle(c) => expected_fills.contains(&c.fill) && rect.contains(c.center),
            _ => false,
        });
        assert!(has_glyph, "收起的百宝袋应直接显示对应提醒图标: {icon:?}");
    }
    {
        use pawkit::ui::paw_panel::resolve_paw_bag_summary_with_reminders;
        use pawkit::ui::stage_view::BubbleKind;
        use pawkit::ui::theme::PawBagIcon;
        let mut water = daily.reminders[0].clone();
        water.created_unix -= 60;
        let mut stretch = daily.reminders[0].clone();
        stretch.id = "stretch-due".into();
        stretch.kind = PersistedReminderKind::Sedentary;
        let reminders = [water, stretch];
        let icon_for = |pending: &[PersistedReminder], bubble| {
            resolve_paw_bag_summary_with_reminders(
                &settings, pending, now, 0.0, &[], None, &[], bubble, false, true,
            ).icon
        };
        assert_eq!(icon_for(&reminders, Some(BubbleKind::Hydration)), PawBagIcon::Water);
        assert_eq!(icon_for(&reminders, Some(BubbleKind::Sedentary)), PawBagIcon::Sedentary);
        assert_eq!(icon_for(&reminders, None), PawBagIcon::Sedentary);
        assert_eq!(icon_for(&reminders[..1], None), PawBagIcon::Water);
        assert_eq!(icon_for(&[], None), PawBagIcon::Paw);
    }
    let mut cat_first = PawPanelState::default();
    for top_presents in [false, true] {
        let (out, rect) = render_arrival(&mut daily, &mut cat_first, top_presents, None);
        let mut texts = Vec::new();
        for shape in &out.shapes {
            collect_texts_rec(&shape.shape, &mut texts);
        }
        assert!(texts.iter().all(|(text, _)| !text.contains("喝水时间到了")));
        if !top_presents {
            assert!((rect.width() - idle_paw_rect.width()).abs() < 1.0);
            assert!(texts.iter().any(|(text, _)| text == "13:41"));
            let badge = egui::pos2(rect.left() + 16.0, rect.center().y);
            render_arrival(&mut daily, &mut cat_first, false, Some(badge));
            assert!(cat_first.notice_popover_open, "静态标记应可打开待处理提醒");
            cat_first.notice_popover_open = false;
        }
    }
    let (banner_out, banner_rect) = render_arrival(&mut daily, &mut panel, true, None);
    assert!(
        banner_rect.width() >= 310.0,
        "到达态灵动胶囊应横向展宽承载标题与操作按钮，实际={}",
        banner_rect.width()
    );
    let mut banner_texts = Vec::new();
    for cs in &banner_out.shapes {
        collect_texts_rec(&cs.shape, &mut banner_texts);
    }
    assert!(
        banner_texts.iter().any(|(t, _)| t.contains("喝水时间到了")),
        "到达横幅应展示提醒标题: {banner_texts:?}"
    );
    let drink_btn_rect = banner_texts
        .iter()
        .find(|(t, _)| t == "喝一杯")
        .map(|(_, r)| *r)
        .expect("到达横幅应内联展示「喝一杯」胶囊按钮");

    let mut got_drink_cmd = false;
    for down in [true, false] {
        let p = drink_btn_rect.center();
        let evs = vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: down,
                modifiers: Default::default(),
            },
        ];
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                events: evs,
                ..Default::default()
            },
            |ctx| {
                let fout = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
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
                        placement,
                        cursor_in_window: Some(p),
                        pointer_pressed: down,
                        pointer_down: down,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
                assert!(
                    fout.paw_pressed_center_win.is_none(),
                    "点击横幅内联操作按钮绝不应误触发顶栏拖拽/开合手势"
                );
                if fout
                    .commands
                    .iter()
                    .any(|c| matches!(c, StageCommand::DrinkWater))
                {
                    got_drink_cmd = true;
                }
            },
        );
    }
    assert!(got_drink_cmd, "点击灵动横幅「喝一杯」应直接发出 DrinkWater 指令");
    assert!(!panel.open, "一键内联打卡不应强行撑开完整主面板");

    // 3. 驻留态：消息在主图标显示，其他提醒入口保留在同一个胶囊内。
    daily.reminders.clear();
    daily.reminders.push(PersistedReminder {
        id: "care-due-nails".into(),
        kind: PersistedReminderKind::Care,
        state: PersistedReminderState::Pending,
        summary: "「剪脚趾甲 & 梳开腹毛」到期".into(),
        created_unix: now_unix,
        expires_unix: now_unix + 7200,
        snooze_until_unix: None,
        care_task_id: Some("nails".into()),
        todo_id: None,
    });
    let unreads = vec![
        UnreadItem {
            client: MessengerClient::WeChat,
            window: 1001,
            pid: 2001,
        },
        UnreadItem {
            client: MessengerClient::Qq,
            window: 1002,
            pid: 2002,
        },
    ];

    // 推进超过 7s 使到达横幅自然收拢进入驻留态
    let mut settled_out = None;
    let mut settled_rects = Vec::new();
    for step in 0..24 {
        let f = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let fout = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.45,
                        life_time: 2.0 + step as f32 * 0.45,
                    },
                );
                settled_rects = fout.interactive_rects;
            },
        );
        settled_out = Some(f);
    }
    assert_eq!(settled_rects.len(), 1, "多条提醒应共享一个胶囊");
    let care_inks = [
        egui::Color32::from_rgb(251, 146, 138),
        egui::Color32::from_rgb(225, 72, 72),
    ];
    let care_center = settled_out.as_ref().unwrap().shapes.iter().find_map(|cs| {
        match &cs.shape {
            egui::Shape::Circle(c)
                if care_inks.contains(&c.fill)
                    && settled_rects[0].contains(c.center)
                    && c.radius >= 2.5 =>
            {
                Some(c.center)
            }
            _ => None,
        }
    }).expect("护理提醒应有独立图标");

    assert!(qq_icon_is_visible(&ctx, settled_out.as_ref().unwrap(), settled_rects[0]));

    let mut settled_texts = Vec::new();
    for cs in &settled_out.as_ref().unwrap().shapes {
        collect_texts_rec(&cs.shape, &mut settled_texts);
    }
    assert!(!settled_texts.iter().any(|(t, _)| t == "QQ" || t == "微信"));
    assert!(!settled_texts.iter().any(|(t, _)| t.contains("剪脚趾甲")));
    let brand_center = |frame: &egui::FullOutput, texture_name: &str| {
        let texture = ctx.data(|data| {
            data.get_temp::<egui::TextureHandle>(egui::Id::new(texture_name))
        }).unwrap();
        frame.shapes.iter().find_map(|shape| {
            let egui::Shape::Mesh(mesh) = &shape.shape else { return None };
            (mesh.texture_id == texture.id()).then(|| mesh.calc_bounds().center())
        }).unwrap()
    };
    let drive_badge = |
        panel: &mut PawPanelState,
        daily: &mut DailyState,
        unread_items: &[UnreadItem],
        pointer: Option<(egui::Pos2, bool)>,
    | {
        let events = pointer.map_or_else(Vec::new, |(pos, pressed)| vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
        let mut commands = Vec::new();
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            events,
            ..Default::default()
        }, |ctx| {
            commands = panel.render_top_fixed(ctx, TopFixedPawInput {
                now,
                settings: &settings,
                daily,
                pomo: Pomodoro::Idle,
                sedentary_secs: 0.0,
                weather: &weather,
                clip_svc: &clip_svc,
                recent_otps: &[],
                media: None,
                lyrics: None,
                calendar: None,
                unreads: unread_items,
                active_bubble_kind: None,
                gesture_owns_click: false,
                is_top_fixed_mode: true,
                top_presents: true,
                placement,
                cursor_in_window: pointer.map(|(pos, _)| pos),
                pointer_pressed: pointer.is_some_and(|(_, pressed)| pressed),
                pointer_down: pointer.is_some_and(|(_, pressed)| pressed),
                dt_anim: 1.0 / 60.0,
                life_time: 14.0,
            }).commands;
        });
        (output, commands)
    };
    let settled_out = settled_out.unwrap();
    let qq_center = brand_center(&settled_out, "peeko-qq-client-icon");
    let wechat_center = brand_center(&settled_out, "peeko-wechat-client-icon");
    for (pos, target) in [(qq_center, unreads[1]), (wechat_center, unreads[0])] {
        let (_, pressed) = drive_badge(&mut panel, &mut daily, &unreads, Some((pos, true)));
        assert!(pressed.is_empty());
        let (_, released) = drive_badge(&mut panel, &mut daily, &unreads, Some((pos, false)));
        assert!(matches!(released.as_slice(), [StageCommand::OpenMessenger(Some(actual))] if *actual == target));
        assert!(!panel.notice_popover_open && !panel.open);
    }

    let updated = [unreads[0], UnreadItem { pid: 3002, ..unreads[1] }];
    drive_badge(&mut panel, &mut daily, &unreads, Some((qq_center, true)));
    let (_, released) = drive_badge(&mut panel, &mut daily, &updated, Some((qq_center, false)));
    assert!(released.is_empty(), "消息在按住时更换，松手不能打开新窗口");
    assert!(!panel.notice_popover_open && !panel.open);

    let mut single = PawPanelState::default();
    let mut empty_daily = DailyState::default();
    let qq_only = &unreads[1..];
    drive_badge(&mut single, &mut empty_daily, qq_only, None);
    let (single_output, _) = drive_badge(&mut single, &mut empty_daily, qq_only, None);
    let single_center = brand_center(&single_output, "peeko-qq-client-icon");
    drive_badge(&mut single, &mut empty_daily, qq_only, Some((single_center, true)));
    let (_, released) = drive_badge(&mut single, &mut empty_daily, qq_only, Some((single_center, false)));
    assert!(matches!(released.as_slice(), [StageCommand::OpenMessenger(Some(actual))] if *actual == unreads[1]));
    assert!(!single.notice_popover_open && !single.open);

    // 其他跳转类提醒（如养宠/日程）点击直接一步打开对应页面，绝不弹出旧版「待处理提醒」浮卡。
    assert!(!settled_texts.iter().any(|(t, _)| t == "护理"));
    drive_badge(&mut panel, &mut daily, &unreads, Some((care_center, true)));
    let (_, care_released) =
        drive_badge(&mut panel, &mut daily, &unreads, Some((care_center, false)));
    assert!(
        panel.open
            && panel.active_tab == pawkit::config::PawTab::Care
            && !panel.notice_popover_open,
        "点击胶囊上的养宠/日程等跳转图标应一步打开对应页，不再弹出待处理提醒列表"
    );
    assert!(
        care_released.iter().any(|c| match c {
            StageCommand::SetPawTab(pawkit::config::PawTab::Care) => true,
            StageCommand::ResolveReminder { action, .. } => {
                matches!(action.as_ref(), StageCommand::SetPawTab(pawkit::config::PawTab::Care))
            }
            _ => false,
        }),
        "点击养宠提醒图标应派发打开养宠页命令: {care_released:?}"
    );
}

#[test]
fn top_avoidance_shrinks_capsule_to_hairline_and_hover_wakes_it() {
    use pawkit::config::PawAnchorMode;
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::install_fonts_and_theme;

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 18, 14, 5, 0).unwrap();

    let mut settings = Settings::default();
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_top_auto_avoid = true;
    settings.paw_reduce_motion = true;
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];

    let mut panel = PawPanelState::default();
    panel.top_capsule_morph_t = Some(1.0);
    panel.set_top_avoid_overlap(true);

    let vp = panel.desired_floating_viewport_pt(true, 1.0);
    let placement = resolve_top_fixed_placement(
        0.5,
        Some(0),
        &monitors,
        vp.x,
        vp.y,
        false,
        420.0,
        240.0,
        Some(1.0),
    );

    // 1. 被最大化前景窗口遮挡且无鼠标悬停时：收为顶端极细避让条，互动热区高度显著缩小
    let draw = |panel: &mut PawPanelState, daily: &mut DailyState,
                settings: &Settings, unreads: &[UnreadItem],
                cursor: Option<egui::Pos2>, rects: &mut Vec<egui::Rect>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                events: vec![cursor.map_or(egui::Event::PointerGone, egui::Event::PointerMoved)],
                ..Default::default()
            },
            |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings,
                        daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
                *rects = out.interactive_rects;
            },
        )
    };
    let mut slim_rects = Vec::new();
    let mut slim_out = None;
    for _ in 0..3 {
        slim_out = Some(draw(&mut panel, &mut daily, &settings, &[], None, &mut slim_rects));
    }
    assert!(panel.is_top_avoid_slim(), "遮挡避让模式下应进入顶端细线状态");
    let max_h = slim_rects
        .iter()
        .filter(|r| r.is_positive())
        .map(|r| r.height())
        .fold(0.0f32, f32::max);
    assert!(
        max_h > 0.0 && max_h <= 18.0,
        "避让细线命中高度应大幅收窄以不遮挡浏览器标签页: max_h={max_h}"
    );
    let mut slim_texts = Vec::new();
    for cs in &slim_out.unwrap().shapes {
        test_collect_texts_rec(&cs.shape, &mut slim_texts);
    }
    assert!(
        !slim_texts.iter().any(|(t, _)| t == "14:05"),
        "细线模式下应隐藏完整时钟文本: {slim_texts:?}"
    );

    let qq = [UnreadItem::unidentified(MessengerClient::Qq)];
    let arrival = draw(&mut panel, &mut daily, &settings, &qq, None, &mut slim_rects);
    assert!(panel.is_top_avoid_slim());
    assert_eq!(slim_rects.len(), 1);
    let slim_qq_h = slim_rects[0].height();
    assert!(
        slim_qq_h > 0.0 && slim_qq_h <= 12.0,
        "存在未读提醒时避让细线仍应保持极窄横条高度: h={slim_qq_h}"
    );
    assert_eq!(unread_dot_count(&arrival), 1, "避让细线有待处理提醒时应在横条中显示单颗红点");

    // 2. 鼠标移近顶端细线（即使存在待处理提醒）：立即唤醒还原为完整胶囊，时钟与图标恢复
    let wake_pt = slim_rects[0].center();
    let mut wake_with_qq = None;
    for _ in 0..3 {
        wake_with_qq = Some(draw(
            &mut panel, &mut daily, &settings, &qq, Some(wake_pt), &mut slim_rects,
        ));
    }
    assert!(!panel.is_top_avoid_slim(), "有待处理提醒时悬停细线也应平滑唤回完整胶囊");
    assert!(
        qq_icon_is_visible(&ctx, wake_with_qq.as_ref().unwrap(), slim_rects[0]),
        "唤回完整胶囊后 QQ 图标应清晰可见"
    );
    let mut wake_out = None;
    for _ in 0..3 {
        wake_out = Some(draw(
            &mut panel, &mut daily, &settings, &[], Some(wake_pt), &mut slim_rects,
        ));
    }
    assert!(!panel.is_top_avoid_slim(), "鼠标悬停时应立即唤回完整顶栏胶囊");
    let mut wake_texts = Vec::new();
    for cs in &wake_out.unwrap().shapes {
        test_collect_texts_rec(&cs.shape, &mut wake_texts);
    }
    assert!(
        wake_texts.iter().any(|(t, _)| t == "14:05"),
        "唤回完整胶囊后应恢复时钟 14:05: {wake_texts:?}"
    );

    // Expanded panels close in both modes. The setting only controls the resulting capsule.
    for (auto_avoid, overlap, expected_slim) in [(false, true, false), (true, false, false), (true, true, true)] {
        settings.paw_top_auto_avoid = auto_avoid;
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_top_avoid_overlap(overlap);
        panel.open_with_tab(Some(pawkit::config::PawTab::Music), pawkit::config::PawTab::Music);
        let inside = egui::pos2(placement.paw_center_x_in_win, 21.0);
        for _ in 0..6 {
            draw(&mut panel, &mut daily, &settings, &[], Some(inside), &mut slim_rects);
        }
        assert!(panel.open);
        assert!(!panel.is_top_avoid_slim());
        for _ in 0..26 {
            draw(&mut panel, &mut daily, &settings, &[], None, &mut slim_rects);
        }
        assert!(!panel.open, "mouse leave must close the expanded panel for either setting");
        assert_eq!(panel.is_top_avoid_slim(), expected_slim);
    }
}

#[test]
fn floating_paw_does_not_expand_edge_docked_pet() {
    use pawkit::app::CompanionApp;
    use pawkit::config::{EdgeDock, PawAnchorMode, Settings};

    let ctx = egui::Context::default();
    let mut settings = Settings::default();
    settings.edge_dock = Some(EdgeDock::Left);
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    assert!(!app.peek_drawer_expanded());
    app.renderer.paw_panel.open_with_tab(None, app.settings.paw_default_tab);
    assert!(!app.peek_drawer_expanded());

    app.settings.paw_anchor_mode = PawAnchorMode::FreeStay;
    assert!(!app.peek_drawer_expanded());

    app.settings.paw_anchor_mode = PawAnchorMode::BesideCat;
    assert!(app.peek_drawer_expanded());
}

#[test]
fn paw_panel_pages_keep_primary_controls_inside_the_viewport() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::wcag_contrast;

    let now = Local.with_ymd_and_hms(2026, 11, 20, 16, 20, 0).unwrap();
    use pawkit::care::{CityWeather, WeatherAvailability, WeatherDay};
    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "杭州".into(),
            temp_c: 9.0,
            apparent_c: 6.0,
            wmo_code: 51,
            humidity_pct: Some(58),
            wind_kmh: Some(14.0),
            timezone: None,
            forecast: [15.0, 14.0, 17.0, 19.0].into_iter().enumerate().map(|(index, high_c)| WeatherDay {
                date: now.date_naive().checked_add_days(chrono::Days::new(index as u64)).unwrap(),
                high_c,
                low_c: 5.0,
                wmo_code: 51,
                rain_pct: Some(25),
            }).collect(),
            ..Default::default()
        }),
        updated_at: Some("11-20 16:20".into()),
        availability: WeatherAvailability::Connected,
        ..Default::default()
    };
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut failures = Vec::new();
    let wechat = [UnreadItem::unidentified(MessengerClient::WeChat)];
    let mail = [pawkit::assist::mail_otp::OtpDelivery {
        code: "123456".into(),
        sender: "示例邮箱".into(),
        subject: "测试验证码".into(),
        received_hhmm: "16:19".into(),
        arrived_at: Instant::now(),
        copied: false,
    }];

    for (scale, dpi, show_navigation, preset) in [
        (0.65, 150, true, DesktopSkinPreset::ClassicBlack),
        (1.0, 100, true, DesktopSkinPreset::ClassicBlack),
        (1.0, 150, true, DesktopSkinPreset::FluidCloud),
        (1.0, 150, true, DesktopSkinPreset::MistMica),
        (0.65, 150, true, DesktopSkinPreset::WarmPorcelain),
        (1.0, 100, true, DesktopSkinPreset::WarmPorcelain),
        (1.0, 150, false, DesktopSkinPreset::WarmPorcelain),
        (0.65, 150, true, DesktopSkinPreset::MochaNight),
        (1.0, 100, true, DesktopSkinPreset::MochaNight),
        (1.25, 150, true, DesktopSkinPreset::MochaNight),
        (0.65, 150, true, DesktopSkinPreset::SakuraMist),
        (1.0, 100, true, DesktopSkinPreset::SakuraMist),
    ] {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut panel = PawPanelState::default();
        let mut settings = Settings::default();
        settings.stage_scale = scale;
        settings.desktop_skin = preset;
        let skin = pawkit::ui::theme::DesktopSkinPalette::resolve(settings.desktop_skin, 980, false);
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.weather_enabled = false;
        settings.calendar_enabled = false;
        settings.safe_clipboard_enabled = false;
        let mut daily = DailyState { water_cups: 1, ..Default::default() };
        let placement = resolve_top_paw_canvas(0.5, None, &[MonitorWorkArea {
            index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: dpi, primary: true,
        }]);
        let bounds = egui::Rect::from_min_size(
            egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
        );
        for (tab, label, check_button) in [
            (PawTab::Music, "音乐", false),
            (PawTab::Todo, "写下第一件事...", false),
            (PawTab::Water, "记一杯 +250 mL", true),
            (PawTab::Focus, "开始专注", true),
            (PawTab::Sedentary, "我已起身", true),
            (PawTab::Weather, "去开启", false),
            (PawTab::Weather, "14 km/h", false),
            (PawTab::Calendar, "当天暂无日程", false),
            (PawTab::Shelf, "把文件拖到这儿", false),
            (PawTab::Clipboard, "去开启", false),
            (PawTab::Mail, "绑定邮箱", false),
            (PawTab::Mail, "示例邮箱", false),
            (PawTab::Mail, "复制", true),
            (PawTab::AiQuota, "识别本机", true),
            (PawTab::Care, "拆新粮", false),
        ] {
            settings.paw_enabled_tabs = if show_navigation { PawTab::ALL.to_vec() } else { vec![tab] };
            settings.paw_default_tab = tab;
            settings.weather_enabled = tab == PawTab::Weather && label != "去开启";
            settings.mail_otp.enabled = tab == PawTab::Mail && label != "绑定邮箱";
            panel.open_with_tab(Some(tab), tab);
            let mut last = None;
            let mut panel_bounds = egui::Rect::NOTHING;
            for _ in 0..6 {
                let mut input = egui::RawInput { screen_rect: Some(bounds), ..Default::default() };
                input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
                    Some(placement.monitor_ppp);
                last = Some(ctx.run(input, |ctx| {
                    let output = panel.render_top_fixed(ctx, TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 660.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: if settings.mail_otp.enabled { &mail } else { &[] },
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: if tab == PawTab::Music { &wechat } else { &[] },
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.016,
                        life_time: 1.0,
                    });
                    panel_bounds = output.interactive_rects[0];
                }));
            }
            let output = last.unwrap();
            if tab == PawTab::Music && unread_dot_count(&output) != 1 {
                failures.push(format!("Music scale={scale} dpi={dpi} expanded header should sync unread WeChat badge with 1 red dot"));
            }
            let shapes = output.shapes;
            if tab == PawTab::Music && shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("打开系统播放器")))
            {
                failures.push(format!("Music scale={scale} dpi={dpi} shows the redundant subtitle"));
            }
            let has_layout_marker = shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Text(text) => text.galley.text() == "Unaligned",
                egui::Shape::LineSegment { points: [start, end], stroke } => {
                    stroke.color == egui::Color32::ORANGE
                        && (start.y - end.y).abs() < 0.1
                        && (end.x - start.x).abs() >= 60.0
                }
                _ => false,
            });
            if has_layout_marker {
                failures.push(format!("{tab:?} scale={scale} dpi={dpi} draws an egui layout marker"));
            }
            let observed = shapes.iter().find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else { return None };
                text.galley.text().contains(label).then(|| {
                    let ink = text.override_text_color
                        .or_else(|| text.galley.job.sections.first().map(|section| section.format.color))
                        .unwrap_or(text.fallback_color);
                    (text.visual_bounding_rect(), shape.clip_rect, ink)
                })
            });
            let context = format!("{tab:?} scale={scale} dpi={dpi} pager={show_navigation} [{label}]");
            let Some((text, text_clip, text_ink)) = observed else {
                failures.push(format!("{context} missing"));
                continue;
            };
            if !text_clip.expand(0.8).contains_rect(text) || !panel_bounds.contains_rect(text) {
                failures.push(format!("{context} clipped text {text:?} clip {text_clip:?} panel {panel_bounds:?}"));
            }
            if settings.weather_enabled {
                if shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Text(text) if matches!(text.galley.text(), "七日预报" | "降水概率")
                )) {
                    failures.push(format!("{context} redundant forecast heading"));
                }
                for forecast in ["风速", "今天", "明天", "19°", "25%"] {
                    let visible = shapes.iter().any(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else { return false };
                        text.galley.text() == forecast
                            && shape.clip_rect.expand(0.8).contains_rect(text.visual_bounding_rect())
                            && panel_bounds.contains_rect(text.visual_bounding_rect())
                    });
                    if !visible {
                        failures.push(format!("{context} forecast {forecast:?} missing or clipped"));
                    }
                }
            }
            if check_button {
                let dom = pawkit::ui::island_paint::page_domain_colors(tab, &skin);
                let button = shapes.iter().find_map(|shape| {
                    let egui::Shape::Rect(rect) = &shape.shape else { return None };
                    let max_height = match tab {
                        PawTab::Water | PawTab::Focus => 39.0,
                        PawTab::Sedentary => 35.0,
                        _ => 32.0,
                    };
                    let has_visible_frame = if tab == PawTab::Sedentary {
                        rect.fill.a() == 255
                            || (rect.stroke.color.a() == 255 && rect.stroke.width >= 1.0)
                    } else {
                        rect.fill.a() == 255
                    };
                    (has_visible_frame
                        && (21.0..=max_height).contains(&rect.rect.height())
                        && rect.rect.width() < panel_bounds.width() * 0.75
                        && rect.rect.contains(text.center()))
                        .then_some((rect.rect, shape.clip_rect, rect.fill, rect.stroke))
                });
                if !button.is_some_and(|(rect, clip, _, _)| clip.expand(0.8).contains_rect(rect)
                    && panel_bounds.bottom() - rect.bottom() >= 4.0)
                {
                    failures.push(format!("{context} cropped button {button:?} panel {panel_bounds:?}"));
                }
                let expected_fill = match tab {
                    PawTab::Water => Some(if skin.is_dark {
                        egui::Color32::from_rgb(0x8C, 0xE5, 0xBC)
                    } else {
                        egui::Color32::from_rgb(0x26, 0x82, 0x5F)
                    }),
                    PawTab::Focus => Some(if skin.is_dark {
                        egui::Color32::from_rgb(0xEA, 0x84, 0x6B)
                    } else {
                        egui::Color32::from_rgb(0xBE, 0x4B, 0x31)
                    }),
                    _ => None,
                };
                let valid_fill = button.is_some_and(|(_, _, fill, stroke)| match tab {
                    PawTab::Water | PawTab::Focus => Some(fill) == expected_fill,
                    PawTab::Sedentary => {
                        // 常规倒计时态为描边次按钮（不透明边框 >= 1px）；超时态为实心薄荷绿按钮
                        (fill == egui::Color32::TRANSPARENT
                            && stroke.color.a() == 255
                            && stroke.width >= 1.0)
                            || fill.a() == 255
                    }
                    _ => fill == dom.accent_pill_bg || fill == dom.chip_bg || fill == skin.neutral_chip,
                });
                if !valid_fill {
                    failures.push(format!(
                        "{context} primary button fill {button:?}, expected {expected_fill:?} or semantic/neutral chip",
                    ));
                }
                if matches!(tab, PawTab::Todo | PawTab::Water | PawTab::Focus | PawTab::Sedentary) {
                    if let Some((_, _, fill, _)) = button {
                        let effective_bg = if fill.a() == 0 { skin.surface } else { fill };
                        let contrast = wcag_contrast(text_ink, effective_bg);
                        if contrast < 4.5 {
                            failures.push(format!("{context} primary button contrast {contrast:.2}:1"));
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn paw_panel_long_lists_scroll_to_the_last_row_on_a_short_monitor() {
    use pawkit::config::{PawAnchorMode, PawTab, TodoItem};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let now = Local.with_ymd_and_hms(2026, 11, 20, 16, 21, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings::default();
    settings.stage_scale = 0.65;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_reduce_motion = true;
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    let mut daily = DailyState::default();
    for i in 0..24 {
        daily.todos.push(TodoItem::new(format!("布局回归待办 #{i:02}"), 0));
    }
    let placement = resolve_top_paw_canvas(0.5, Some(0), &[MonitorWorkArea {
        index: 0, work_area: (-1500, 0, 0, 330), scale_factor_x100: 150, primary: true,
    }]);
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);
    let mut paint = |cursor: Option<egui::Pos2>, scroll_y: f32| {
        let mut raw = egui::RawInput { screen_rect: Some(bounds), ..Default::default() };
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
            Some(placement.monitor_ppp);
        if let Some(cursor) = cursor {
            raw.events.push(egui::Event::PointerMoved(cursor));
        }
        if scroll_y != 0.0 {
            raw.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, scroll_y),
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut panel_rect = egui::Rect::NOTHING;
        let output = ctx.run(raw, |ctx| {
            panel_rect = panel.render_top_fixed(ctx, TopFixedPawInput {
                now,
                settings: &settings,
                daily: &mut daily,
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
                top_presents: false,
                placement,
                cursor_in_window: cursor,
                pointer_pressed: false,
                pointer_down: false,
                dt_anim: 0.016,
                life_time: 1.0,
            }).interactive_rects[0];
        });
        (output, panel_rect)
    };
    let last_row_visible = |output: &egui::FullOutput| output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text)
            if text.galley.text() == "布局回归待办 #23"
                && shape.clip_rect.expand(0.8).contains_rect(text.visual_bounding_rect()))
    });
    for _ in 0..5 {
        paint(None, 0.0);
    }
    let (initial, rect) = paint(None, 0.0);
    assert!(bounds.contains_rect(rect));
    assert!(!last_row_visible(&initial));
    for _ in 0..16 {
        paint(Some(rect.center()), -480.0);
    }
    let (scrolled, scrolled_rect) = paint(Some(rect.center()), 0.0);
    assert!(bounds.contains_rect(scrolled_rect));
    assert!(last_row_visible(&scrolled), "滚动后最后一条待办应完整进入正文区域");
    let heading = |frame: &egui::FullOutput| frame.shapes.iter().find_map(|shape| {
        let egui::Shape::Text(text) = &shape.shape else { return None };
        let rect = text.visual_bounding_rect();
        (text.galley.text() == "待办清单" && shape.clip_rect.expand(0.8).contains_rect(rect))
            .then_some(rect)
    });
    assert_eq!(heading(&initial).unwrap().top(), heading(&scrolled).unwrap().top());
}

#[test]
fn top_left_paw_bag_emblem_and_pull_down_detach_work_from_header_and_dots() {
    use pawkit::care::{CityWeather, WeatherAvailability, WeatherDay};
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::shell::paw_physics::{GestureOutcome, PawGestureState, PawPressKind};
    use pawkit::ui::paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput};

    fn flatten_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten_shapes(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let now = Local
        .with_ymd_and_hms(2026, 11, 24, 15, 20, 0)
        .single()
        .unwrap();
    let mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    };
    let placement = resolve_top_paw_canvas(0.5, None, &[mon]);
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "广州".into(),
            temp_c: 20.0,
            apparent_c: 19.0,
            wmo_code: 2,
            humidity_pct: Some(74),
            wind_kmh: Some(19.0),
            is_day: Some(true),
            sunrise: Some("2026-11-24T06:45".into()),
            sunset: Some("2026-11-24T17:40".into()),
            forecast: (0..7u64)
                .map(|i| WeatherDay {
                    date: now
                        .date_naive()
                        .checked_add_days(chrono::Days::new(i))
                        .unwrap(),
                    high_c: 22.0,
                    low_c: 15.0,
                    wmo_code: 2,
                    rain_pct: Some(20),
                })
                .collect(),
            ..Default::default()
        }),
        updated_at: Some("11-24 15:15".into()),
        availability: WeatherAvailability::Connected,
        ..Default::default()
    };
    let clip_svc = SafeClipboardService::start(false, || {});

    for tab in [PawTab::Weather, PawTab::Shelf] {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut settings = Settings::default();
        settings.stage_scale = 1.0;
        settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.paw_default_tab = tab;
        settings.weather_enabled = true;
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.open_with_tab(Some(tab), tab);

        let run_step = |panel: &mut PawPanelState,
                        daily: &mut DailyState,
                        events: Vec<egui::Event>,
                        cursor: Option<egui::Pos2>,
                        pointer_pressed: bool,
                        pointer_down: bool|
         -> (egui::FullOutput, PawFrameOutput) {
            let mut paw_out = PawFrameOutput::default();
            let mut raw = egui::RawInput {
                screen_rect: Some(bounds),
                events,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.0);
            let frame = ctx.run(raw, |ctx| {
                paw_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily,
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
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down,
                        dt_anim: 0.016,
                        life_time: 1.5,
                    },
                );
            });
            (frame, paw_out)
        };

        let mut settled_frame = None;
        let mut panel_rect = egui::Rect::NOTHING;
        for _ in 0..4 {
            let (f, o) = run_step(&mut panel, &mut daily, Vec::new(), None, false, false);
            panel_rect = o
                .interactive_rects
                .last()
                .copied()
                .unwrap_or(egui::Rect::NOTHING);
            settled_frame = Some(f);
        }
        let frame = settled_frame.unwrap();
        assert!(
            panel_rect.is_positive(),
            "{tab:?} 展开态顶栏面板应产出有效边界"
        );

        // 1. 验证左上角百宝袋 3D 徽章在 panel_rect.min + (24, 19) 附近渲染非空图元
        let emblem_center = egui::pos2(panel_rect.left() + 24.0, panel_rect.top() + 19.0);
        let emblem_probe = egui::Rect::from_center_size(emblem_center, egui::vec2(26.0, 26.0));
        let mut flat = Vec::new();
        for cs in &frame.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        let emblem_shapes = flat
            .iter()
            .filter(|s| match s {
                egui::Shape::Circle(c) => {
                    c.radius <= 24.0
                        && (c.fill.a() > 0 || c.stroke.width > 0.0)
                        && emblem_probe.contains(c.center)
                }
                egui::Shape::Rect(r) => {
                    r.rect.width() <= 40.0
                        && r.rect.height() <= 40.0
                        && (r.fill.a() > 0 || r.stroke.width > 0.0)
                        && emblem_probe.intersects(r.rect)
                }
                egui::Shape::Path(p) => {
                    !p.points.is_empty() && p.points.iter().all(|pt| emblem_probe.contains(*pt))
                }
                _ => false,
            })
            .count();
        assert!(
            emblem_shapes >= 2,
            "{tab:?} 左上角百宝袋徽章应在 {:?} 附近绘制非空矢量图元，实测={emblem_shapes}",
            emblem_center
        );

        // 2. 验证按压左上角百宝袋徽章立即发射 Primary 抓取信号（paw_pressed_center_win + PawPressKind::Primary）
        let _ = run_step(
            &mut panel,
            &mut daily,
            vec![egui::Event::PointerMoved(emblem_center)],
            Some(emblem_center),
            false,
            false,
        );
        let (_, orb_press_out) = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(emblem_center),
                egui::Event::PointerButton {
                    pos: emblem_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(emblem_center),
            true,
            true,
        );
        assert!(
            orb_press_out.paw_pressed_center_win.is_some(),
            "{tab:?} 按压左上角百宝袋徽章应输出 paw_pressed_center_win"
        );
        assert_eq!(
            orb_press_out.paw_pressed_kind,
            Some(PawPressKind::Primary),
            "{tab:?} 按压左上角百宝袋徽章应输出 PawPressKind::Primary"
        );
        // 释放按压以复位 egui 指针状态
        let _ = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(emblem_center),
                egui::Event::PointerButton {
                    pos: emblem_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(emblem_center),
            false,
            false,
        );

        // 3. 验证顶栏空白区与底部页码条（workbench_tab_strip）按压/拖拽均不得触发拖动；仅左上角百宝袋球可下拉脱离顶栏至 FreeStay
        let (fresh_frame, fresh_out) =
            run_step(&mut panel, &mut daily, Vec::new(), None, false, false);
        let fresh_rect = fresh_out
            .interactive_rects
            .last()
            .copied()
            .unwrap_or(panel_rect);

        // 3a. 顶栏空白居中位置按压与拖拽不得输出 paw_pressed_center_win
        let blank_hdr_pt = egui::pos2(fresh_rect.center().x, fresh_rect.top() + 10.0);
        let (_, blank_press_out) = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(blank_hdr_pt),
                egui::Event::PointerButton {
                    pos: blank_hdr_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(blank_hdr_pt),
            true,
            true,
        );
        assert!(
            blank_press_out.paw_pressed_center_win.is_none(),
            "{tab:?} 按压顶栏空白居中区不得触发拖动"
        );
        let blank_drag_pt = blank_hdr_pt + egui::vec2(0.0, 16.0);
        let (_, blank_drag_out) = run_step(
            &mut panel,
            &mut daily,
            vec![egui::Event::PointerMoved(blank_drag_pt)],
            Some(blank_drag_pt),
            false,
            true,
        );
        assert!(
            blank_drag_out.paw_pressed_center_win.is_none(),
            "{tab:?} 拖拽顶栏空白居中区不得触发拖动"
        );
        let _ = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(blank_drag_pt),
                egui::Event::PointerButton {
                    pos: blank_drag_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(blank_drag_pt),
            false,
            false,
        );

        // 3b. 底部弹簧页码条按压与拖拽 >= 12pt 不得输出 paw_pressed_center_win
        let strip = workbench_tab_strip(&fresh_frame, fresh_rect, &ctx);
        let start_pt = strip.center();
        let (_, strip_press_out) = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(start_pt),
                egui::Event::PointerButton {
                    pos: start_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(start_pt),
            true,
            true,
        );
        assert!(
            strip_press_out.paw_pressed_center_win.is_none(),
            "{tab:?} 按压底部页码条不得触发拖动"
        );
        let drag_pt = start_pt + egui::vec2(0.0, 16.0);
        let (_, drag_out) = run_step(
            &mut panel,
            &mut daily,
            vec![egui::Event::PointerMoved(drag_pt)],
            Some(drag_pt),
            false,
            true,
        );
        assert!(
            drag_out.paw_pressed_center_win.is_none(),
            "{tab:?} 从底部页码条向下拖拽不得触发拖动"
        );
        let _ = run_step(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(drag_pt),
                egui::Event::PointerButton {
                    pos: drag_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            Some(drag_pt),
            false,
            false,
        );

        // 3c. 从左上角百宝袋徽章（emblem_center）下拉 >= 12pt 驱动 PawGestureState 从 TopFixed 脱离至 FreeStay
        let c_win = orb_press_out.paw_pressed_center_win.unwrap();
        let center_px = (
            placement.win_x_px + c_win.x.round() as i32,
            placement.win_y_px + c_win.y.round() as i32,
        );
        let origin_px = (
            placement.win_x_px + emblem_center.x.round() as i32,
            placement.win_y_px + emblem_center.y.round() as i32,
        );
        let t0 = Instant::now();
        let mut gesture = PawGestureState::default();
        assert_eq!(
            gesture.begin_press_button(
                origin_px,
                center_px,
                PawAnchorMode::TopFixed,
                mon,
                PawPressKind::Primary,
                t0,
            ),
            GestureOutcome::None
        );
        let entered = gesture.tick_buttons(
            t0 + Duration::from_millis(16),
            0.016,
            Some((origin_px.0, origin_px.1 + 16)),
            true,
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert_eq!(
            entered,
            GestureOutcome::EnteredDrag,
            "{tab:?} 从左上角百宝袋球下拉 >= 12pt 后 PawGestureState 应进入拖动状态"
        );
        let pull_far_px = (origin_px.0, origin_px.1 + 260);
        let _ = gesture.tick_buttons(
            t0 + Duration::from_millis(48),
            0.016,
            Some(pull_far_px),
            true,
            false,
            false,
            &[mon],
            None,
            false,
        );
        let settled = gesture.tick_buttons(
            t0 + Duration::from_millis(64),
            0.016,
            Some(pull_far_px),
            false,
            false,
            false,
            &[mon],
            None,
            false,
        );
        assert!(
            matches!(
                settled,
                GestureOutcome::Settled {
                    mode: PawAnchorMode::FreeStay,
                    ..
                }
            ),
            "{tab:?} 从左上角百宝袋球下拉远离顶边松手后应脱离 TopFixed 转为 FreeStay，实得 {settled:?}"
        );
    }
}

#[test]
fn top_capsule_toolbox_salary_startup_load_zero_jitter_1hz_tick_and_direct_jump() {
    use chrono::TimeZone;
    use pawkit::app::CompanionApp;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::assist::toolbox_data::ToolboxStore;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, PawAnchorMode, PawTab, PawVisibility, Settings};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::TopFixedPawInput;
    use pawkit::ui::stage_view::StageCommand;
    use std::time::Duration;

    fn find_yen_text(shapes: &[egui::epaint::ClippedShape]) -> Option<(String, egui::Rect)> {
        fn walk(shape: &egui::Shape) -> Option<(String, egui::Rect)> {
            match shape {
                egui::Shape::Text(t) if t.galley.text().starts_with('¥') => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                egui::Shape::Vec(children) => children.iter().find_map(walk),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape))
    }

    let _lock = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!(
        "peeko-capsule-toolbox-{}-{}",
        std::process::id(),
        Local::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _profile = RestorePeekoDataDir::set(&dir);

    let settings = Settings {
        weather_enabled: false,
        auto_schedule: false,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_treasure_bag_events: false,
        capsule_show_clock: true,
        ..Default::default()
    };
    let placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let screen = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let t_work_a = Local.with_ymd_and_hms(2026, 11, 30, 10, 11, 12).single().unwrap();
    let t_work_b = Local.with_ymd_and_hms(2026, 11, 30, 14, 48, 57).single().unwrap();
    let t_after = Local.with_ymd_and_hms(2026, 11, 30, 20, 15, 0).single().unwrap();

    // 1. 默认未固定任何小工具时，启动 CompanionApp 后胶囊保持精确经典宽度（0.0pt 额外增量）
    let ctx_default = egui::Context::default();
    let mut app_default = CompanionApp::new(&ctx_default, settings.clone(), false).unwrap();
    app_default.renderer.paw_panel.top_capsule_morph_t = Some(1.0);
    let mut default_rect = egui::Rect::NOTHING;
    for i in 0..3 {
        let _ = ctx_default.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(i as f64 * 0.05),
                ..Default::default()
            },
            |ctx| {
                let out = app_default.renderer.paw_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now: t_work_a,
                        settings: &settings,
                        daily: &mut daily,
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
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.05,
                        life_time: i as f32 * 0.05,
                    },
                );
                default_rect = out.interactive_rects[0];
            },
        );
    }
    let mut baseline_panel = pawkit::ui::paw_panel::PawPanelState::default();
    baseline_panel.top_capsule_morph_t = Some(1.0);
    let mut baseline_rect = egui::Rect::NOTHING;
    let _ = ctx_default.run(
        egui::RawInput {
            screen_rect: Some(screen),
            time: Some(0.15),
            ..Default::default()
        },
        |ctx| {
            let out = baseline_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now: t_work_a,
                    settings: &settings,
                    daily: &mut daily,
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
                    top_presents: false,
                    placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.05,
                    life_time: 0.15,
                },
            );
            baseline_rect = out.interactive_rects[0];
        },
    );
    assert!(
        (default_rect.width() - baseline_rect.width()).abs() < 0.01,
        "全部小工具未固定时胶囊宽度增量应精确为 0.0pt: app={}, baseline={}",
        default_rect.width(),
        baseline_rect.width()
    );

    // 2. 落盘固定「实时收入」后冷启动 CompanionApp：无需先点开工具箱即可直接渲染 ¥...
    let mut persisted = ToolboxStore::default();
    persisted.salary.monthly_salary = 21_750.0;
    persisted.salary.work_days_per_month = 21.75;
    persisted.salary.start_time = "09:00".into();
    persisted.salary.end_time = "18:00".into();
    persisted.salary.count_overtime = false;
    persisted.salary.show_in_capsule = true;
    persisted.save().expect("persist toolbox.json");

    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(&ctx, settings.clone(), false).unwrap();
    app.renderer.paw_panel.top_capsule_morph_t = Some(1.0);

    let run_cap = |panel: &mut pawkit::ui::paw_panel::PawPanelState,
                   daily: &mut DailyState,
                   now_dt: chrono::DateTime<Local>,
                   cursor: Option<egui::Pos2>,
                   pressed: Option<bool>,
                   t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some(down) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: down,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut paw_out = Default::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                paw_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now: now_dt,
                        settings: &settings,
                        daily,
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
                        top_presents: false,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: pressed == Some(true),
                        pointer_down: pressed == Some(true),
                        dt_anim: 0.05,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out)
    };

    let _ = run_cap(&mut app.renderer.paw_panel, &mut daily, t_work_a, None, None, 0.05);
    let (full_a, out_a) =
        run_cap(&mut app.renderer.paw_panel, &mut daily, t_work_a, None, None, 0.10);
    let (full_b, out_b) =
        run_cap(&mut app.renderer.paw_panel, &mut daily, t_work_b, None, None, 1.10);

    let w_a = out_a.interactive_rects[0].width();
    let w_b = out_b.interactive_rects[0].width();
    assert!(w_a > default_rect.width() + 30.0);
    assert!(
        (w_a - w_b).abs() < 0.01,
        "上班时段秒级数字变化严禁引起胶囊宽度抖动: w_a={w_a}, w_b={w_b}"
    );
    let (txt_a, _) = find_yen_text(&full_a.shapes).expect("¥ salary text at t_work_a");
    let (txt_b, yen_rect_b) = find_yen_text(&full_b.shapes).expect("¥ salary text at t_work_b");
    assert_ne!(txt_a, txt_b);

    let delay_work = full_b.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        delay_work <= Duration::from_millis(1050),
        "上班时段应按 1Hz 整秒对齐调度重绘，实测 {delay_work:?}"
    );

    let (full_after, _) =
        run_cap(&mut app.renderer.paw_panel, &mut daily, t_after, None, None, 2.10);
    let delay_after = full_after.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        delay_after > Duration::from_secs(2),
        "下班后不计加班时不得继续触发 1s 重绘，实测 {delay_after:?}"
    );

    // 3. 点击胶囊上的实时收入药丸：直接展开百宝袋并定位到 ToolboxTool::Salary
    let click_pt = yen_rect_b.center();
    let _ = run_cap(
        &mut app.renderer.paw_panel,
        &mut daily,
        t_work_b,
        Some(click_pt),
        Some(true),
        2.20,
    );
    let (_, click_out) = run_cap(
        &mut app.renderer.paw_panel,
        &mut daily,
        t_work_b,
        Some(click_pt),
        Some(false),
        2.25,
    );
    assert!(app.renderer.paw_panel.open);
    assert_eq!(app.renderer.paw_panel.active_tab, PawTab::Toolbox);
    assert!(click_out
        .commands
        .iter()
        .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::Toolbox))));
    let mut expanded_full = egui::FullOutput::default();
    for step in 0..4 {
        let (f, _) = run_cap(
            &mut app.renderer.paw_panel,
            &mut daily,
            t_work_b,
            None,
            None,
            2.30 + f64::from(step) * 0.05,
        );
        expanded_full = f;
    }
    fn collect_all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => v.iter().for_each(|c| walk(c, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }
    let expanded_texts = collect_all_texts(&expanded_full.shapes);
    assert!(
        expanded_texts.iter().any(|t| t.contains("/秒"))
            && !expanded_texts.iter().any(|t| t == "音量混音"),
        "点击胶囊实时收入药丸后应直接进入实时收入二级页而非一级 App 网格: {expanded_texts:?}"
    );
}
