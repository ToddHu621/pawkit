#[allow(unused_imports)]
use crate::common::*;

#[test]
fn settings_edits_coalesce_and_flush_on_close_or_exit() {
    use pawkit::app::CompanionApp;
    use pawkit::ui::stage_view::StageCommand;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let data_dir = std::env::temp_dir().join(format!("peeko-settings-save-{}", std::process::id()));
    let _restore = RestorePeekoDataDir::set(&data_dir);
    let ctx = egui::Context::default();
    let mut settings = Settings {
        auto_schedule: false,
        wechat_flash_enabled: false,
        weather_enabled: false,
        paw_reduce_motion: true,
        ..Default::default()
    };
    settings.profile.name = "测试进宝".into();
    settings.save_checked().unwrap();
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    let frame = |app: &mut CompanionApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(1080.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| { app.update_frame(ctx, None, false); },
        )
    };
    let focus_name = |app: &mut CompanionApp| {
        app.settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::PetProfile);
        frame(app, vec![]);
        frame(app, vec![]);
        let output = frame(app, vec![]);
        let mut labels = Vec::new();
        for shape in output.shapes {
            test_collect_texts_rec(&shape.shape, &mut labels);
        }
        let pos = labels.iter().find(|(text, rect)| {
            text == &app.settings.profile.name && labels.iter().any(|(label, label_rect)| {
                label == "昵称"
                    && rect.min.x >= label_rect.max.x
                    && (rect.center().y - label_rect.center().y).abs() < 8.0
            })
        }).expect("设置应在昵称标签右侧展示输入框").1.center();
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, vec![egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    focus_name(&mut app);
    for text in ["甲", "乙"] {
        frame(&mut app, vec![egui::Event::Text(text.into())]);
        assert!(
            app.settings.profile.name.contains(text),
            "输入={text}, 昵称={:?}, 搜索={:?}, 打开={}",
            app.settings.profile.name, app.settings_ui.search_query, app.settings_ui.open,
        );
        assert_eq!(Settings::load().profile.name, "测试进宝");
    }
    app.execute_command(
        Local::now(),
        StageCommand::SetPawTopPosition { top_x: 0.71, monitor: Some(0) },
    );
    std::thread::sleep(Duration::from_millis(450));
    frame(&mut app, vec![]);
    let saved = Settings::load();
    assert_eq!(saved.profile.name, app.settings.profile.name);
    assert!((saved.paw_top_x - 0.71).abs() < 1e-5);

    frame(&mut app, vec![egui::Event::Text("丙".into())]);
    assert!(app.settings.profile.name.contains('丙'));
    assert_eq!(Settings::load().profile.name, saved.profile.name);
    app.settings_ui.open = false;
    frame(&mut app, vec![]);
    assert_eq!(Settings::load().profile.name, app.settings.profile.name);

    focus_name(&mut app);
    frame(&mut app, vec![egui::Event::Text("丁".into())]);
    assert!(app.settings.profile.name.contains('丁'));
    assert!(!Settings::load().profile.name.contains('丁'));

    app.execute_command(Local::now(), StageCommand::SetStageScalePercent(130));
    assert_eq!(app.settings.stage_scale_percent(), 125);
    app.execute_command(Local::now(), StageCommand::SetStageScalePercent(115));
    assert_eq!(app.settings.stage_scale_percent(), 115);

    // A failed replacement leaves the edit pending for the next quit attempt.
    let settings_path = Settings::path();
    let backup = settings_path.with_extension("test-backup");
    std::fs::rename(&settings_path, &backup).unwrap();
    std::fs::create_dir(&settings_path).unwrap();
    assert!(app.flush_before_exit().is_err());
    std::fs::remove_dir(&settings_path).unwrap();
    std::fs::rename(&backup, &settings_path).unwrap();
    app.flush_before_exit().unwrap();
    let saved = Settings::load();
    assert_eq!(saved.profile.name, app.settings.profile.name);
    assert_eq!(saved.stage_scale_percent(), 115);
}

#[test]
fn desktop_skin_presets_apply_mocha_night_and_island_sea_end_to_end() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::{active_desktop_skin, install_fonts_and_theme, wcag_contrast};

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 18, 22, 15, 0).unwrap();

    let mut settings = Settings::default();
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_reduce_motion = true;
    settings.desktop_skin = DesktopSkinPreset::MochaNight;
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
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    let sz = panel.current_panel_size_pt(1.0);
    let placement = resolve_top_fixed_placement(
        0.5,
        Some(0),
        &monitors,
        196.0,
        46.0,
        true,
        sz.x + 24.0,
        sz.y + 12.0,
        Some(1.0),
    );

    let mut rendered = None;
    for _ in 0..2 {
        rendered = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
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
                        life_time: 1.0,
                    },
                );
            },
        ));
    }
    let night_skin = active_desktop_skin(&ctx);
    assert!(night_skin.is_dark, "MochaNight 应同步激活深色皮肤令牌");
    assert!(
        wcag_contrast(night_skin.text_primary, night_skin.surface) >= 7.0,
        "MochaNight 主文字对比度须达到 7.0+"
    );
    let mut texts = Vec::new();
    for cs in &rendered.unwrap().shapes {
        test_collect_texts_rec(&cs.shape, &mut texts);
    }
    assert!(
        texts.iter().any(|(t, _)| t.contains("健康") || t.contains("喝一口") || t.contains("今日饮水") || t.contains("记一杯")),
        "暗夜皮肤下面板应正常渲染分页内容: {texts:?}"
    );

    // 切换液态玻璃皮肤：is_liquid_glass / uses_backdrop_blur / 浅色高对比均生效
    settings.desktop_skin = DesktopSkinPreset::LiquidGlass;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            ..Default::default()
        },
        |ctx| {
            let _ = panel.render_top_fixed(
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
                    life_time: 1.2,
                },
            );
        },
    );
    let glass_skin = active_desktop_skin(&ctx);
    assert!(
        glass_skin.is_liquid_glass
            && !glass_skin.uses_backdrop_blur
            && !glass_skin.is_dark
            && glass_skin.surface_glass.a() == 115
    );
}

#[test]
fn twelve_ui_motions_end_to_end_and_idle_zero_cpu_settlement() {
    use chrono::TimeZone;
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, MonitorWorkArea};
    use pawkit::ui::motion::{
        animate_count_up, compute_card_25d_tilt, hover_lift_factor, magnetic_pull_offset,
        paint_25d_tilted_card_bg, paint_border_beam, paint_horizontal_edge_fade,
        paint_shimmer_sweep, poll_one_shot, step_stagger_group, trigger_one_shot,
        typewriter_companion_job,
    };
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let mut settings = Settings::default();
    settings.desktop_skin = DesktopSkinPreset::MochaNight;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_reduce_motion = false;

    let mut daily = DailyState::load("2026-11-19");
    daily.water_cups = 7;
    settings.water_goal_cups = 8;

    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let mut panel = PawPanelState::default();
    let placement = resolve_top_fixed_placement(
        0.5,
        Some(0),
        &monitors,
        220.0,
        46.0,
        false,
        360.0,
        320.0,
        Some(1.0),
    );

    let t0 = Local.with_ymd_and_hms(2026, 11, 19, 13, 41, 0).unwrap();
    let t1 = Local.with_ymd_and_hms(2026, 11, 19, 13, 42, 0).unwrap();

    // 1. 顶栏时钟跨分钟翻页 (Count Up Odometer) + 磁吸球体 + 深色聚光灯：动画后自动归于 0% 静止
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            ..Default::default()
        },
        |ctx| {
            let _ = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now: t0,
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
                    life_time: 1.0,
                },
            );
        },
    );

    let mut saw_clock_flip = false;
    let mut settled_idle = false;
    for step in 0..80 {
        let mut frame_anim = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now: t1,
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
                        life_time: 1.0 + step as f32 * (1.0 / 60.0),
                    },
                );
                frame_anim = out.animating;
            },
        );
        if frame_anim {
            saw_clock_flip = true;
        } else if saw_clock_flip {
            settled_idle = true;
            break;
        }
    }
    assert!(saw_clock_flip, "跨分钟 13:41 -> 13:42 应触发翻页滚字动效");
    assert!(settled_idle, "时钟翻页结束后顶栏胶囊应自动归于 0% 静默");

    // 2. 展开饮水页并完成第 8 杯达标：验证 Spring 展开 + Stagger 错峰 + CountUp 递增 + Shimmer 水光 + Border Beam 达标单圈流光 -> 最终落定 0% 静默
    panel.open_with_tab(Some(PawTab::Water), PawTab::Water);
    let mut saw_goal_beam = false;
    let mut panel_settled = false;
    for step in 0..160 {
        if step == 4 {
            daily.water_cups = 8; // 触发 7 -> 8 满杯达标
        }
        let mut frame_anim = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now: t1,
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
                        life_time: 3.0 + step as f32 * (1.0 / 60.0),
                    },
                );
                frame_anim = out.animating;
            },
        );
        if step >= 5 && frame_anim {
            saw_goal_beam = true;
        } else if step > 10 && saw_goal_beam && !frame_anim {
            panel_settled = true;
            break;
        }
    }
    assert!(saw_goal_beam, "饮水满杯达标应触发递增、流光与边缘流光");
    assert!(panel_settled, "单圈流光与递增播完后面板必须自动停止重绘 (0% CPU)");

    // 3. 验证其余核心原语：磁吸偏移、悬停上浮、2.5D 倾斜、边缘羽化、聚光灯、打字机陪伴气泡
    let test_rect = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(180.0, 90.0));
    let near_ptr = Some(egui::pos2(160.0, 40.0));
    let mut mag_moved = false;
    let mut tilt_moved = false;
    let mut lift_moved = false;
    for _ in 0..8 {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (mo, _) = magnetic_pull_offset(
                    ctx,
                    egui::Id::new("v_mag"),
                    egui::pos2(150.0, 40.0),
                    near_ptr,
                    36.0,
                    3.0,
                    false,
                );
                if mo.x > 0.1 {
                    mag_moved = true;
                }
                let (lf, _) = hover_lift_factor(ctx, egui::Id::new("v_lift"), true, false, false);
                if lf > 0.2 {
                    lift_moved = true;
                }
                let tilt = compute_card_25d_tilt(ctx, egui::Id::new("v_tilt"), test_rect, near_ptr, false);
                if tilt.is_tilted() {
                    tilt_moved = true;
                }
                paint_25d_tilted_card_bg(
                    ui.painter(),
                    test_rect,
                    12.0,
                    egui::Color32::from_rgb(40, 36, 34),
                    egui::Stroke::new(1.0_f32, egui::Color32::WHITE),
                    egui::Color32::from_rgb(210, 140, 80),
                    true,
                    tilt,
                );
                paint_horizontal_edge_fade(
                    ui.painter(),
                    test_rect,
                    9.0,
                    egui::Color32::from_rgb(40, 36, 34),
                    true,
                    true,
                );
                paint_border_beam(
                    ui.painter(),
                    test_rect,
                    12.0,
                    0.45,
                    egui::Color32::from_rgb(210, 140, 80),
                    1.6,
                );
                paint_shimmer_sweep(
                    ui.painter(),
                    test_rect,
                    12.0,
                    0.5,
                    egui::Color32::WHITE,
                    0.22,
                );
                let (_, _) = animate_count_up(ctx, egui::Id::new("v_cu"), 826.0, 0.4, false);
                let (_, _) = step_stagger_group(ctx, egui::Id::new("v_stag"), 1, 4, false);
                trigger_one_shot(ctx, egui::Id::new("v_os"), 0.3);
                let _ = poll_one_shot(ctx, egui::Id::new("v_os"), false);
                let (job, _) = typewriter_companion_job(
                    ctx,
                    egui::Id::new("v_tw"),
                    "进宝乖乖陪着你～",
                    egui::FontId::proportional(12.0),
                    egui::Color32::WHITE,
                    false,
                );
                assert_eq!(job.text, "进宝乖乖陪着你～");
            });
        });
    }
    assert!(mag_moved && lift_moved && tilt_moved);
}

#[test]
fn settings_navigation_and_search_fit_both_window_sizes() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, PawAnchorMode, Settings, SettingsTheme};
    use pawkit::ui::settings_view::{SettingsBookUi, SETTINGS_PAGE_COUNT};
    use pawkit::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let mut settings = Settings::default();
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    let mut daily = DailyState::load("2026-11-19");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local::now();

    fn collect_text_bounds(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let txt = ts.galley.text();
                let r = ts.visual_bounding_rect();
                if !txt.is_empty() && r.is_finite() {
                    out.push((txt.to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_text_bounds(s, out);
                }
            }
            _ => {}
        }
    }

    let mut ui_book = SettingsBookUi::default();
    ui_book.request_open(Some(4));

    // 1. 验证默认尺寸 (960x680) 与最小尺寸 (820x560) 下全部 5 个分页零水平溢出
    for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
        let size_ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&size_ctx);
        for tab in 0..SETTINGS_PAGE_COUNT {
            ui_book.active_tab = tab;
            ui_book.search_query.clear();
            let mut last_shapes = Vec::new();
            for _ in 0..2 {
                let out = size_ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = ui_book.show_if_open(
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
                last_shapes = out.shapes;
            }
            let mut texts = Vec::new();
            for cs in &last_shapes {
                collect_text_bounds(&cs.shape, &mut texts);
            }
            assert!(
                !texts.is_empty(),
                "设置分页 {tab} 在 {w}x{h} 下应正常渲染文字图元"
            );
            for (t, r) in &texts {
                assert!(
                    r.max.x <= w + 2.5,
                    "设置分页 {tab} 在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                    r.max.x
                );
            }
            if tab == 4 {
                for label in ["位置与展开", "工具清单", "窗口避让"] {
                    assert!(texts.iter().any(|(text, _)| text == label), "百宝袋目录缺少 {label}");
                }
            }
            if tab == 9 {
                assert!(
                    texts.iter().any(|(text, _)| text == "概览与外观"),
                    "概览与外观页应呈现统一标题"
                );
                assert!(
                    texts.iter().any(|(text, _)| text == "百宝袋主题"),
                    "概览与外观页首屏应包含「百宝袋主题」"
                );
            }
        }
    }

    // 验证「百宝袋显示」完整归属统一的「概览与外观」页并可原地定位展开
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::Capsule);
    let mut cap_shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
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
        cap_shapes = out.shapes;
    }
    let mut cap_texts = Vec::new();
    for cs in &cap_shapes {
        collect_text_bounds(&cs.shape, &mut cap_texts);
    }
    assert!(
        cap_texts.iter().any(|(text, _)| text == "概览与外观")
            && cap_texts.iter().any(|(text, _)| text == "当前收起时显示的信息"),
        "定位「百宝袋显示」应停留在统一的「概览与外观」页并原地展开详细样式"
    );

    // 搜索显示可点击的目的地（旧词「胶囊」仍作为搜索关键词保留，导向「百宝袋显示」）。
    ui_book.active_tab = 4;
    ui_book.search_query = "百宝袋".into();
    let mut tab4_shapes = Vec::new();
    for _ in 0..2 {
        let full_tab4 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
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
        tab4_shapes = full_tab4.shapes;
    }
    let mut tab4_texts = Vec::new();
    for cs in &tab4_shapes {
        collect_text_bounds(&cs.shape, &mut tab4_texts);
    }
    for must in ["工具清单", "百宝袋显示"] {
        assert!(
            tab4_texts.iter().any(|(t, _)| t.contains(must)),
            "百宝袋设置卡片应包含「{must}」"
        );
    }
    ui_book.search_query.clear();

    // 2. 八套桌面皮肤集中到主题页，保留跨页搜索和深色作用域隔离。
    settings.settings_theme = SettingsTheme::MochaDark;
    for (q, expected) in [("皮肤", "桌面主题"), ("初樱柔粉", "桌面主题"), ("形态", "形态与摆放"), ("耳机", "无线设备"), ("自动避让", "窗口避让"), ("胶囊", "百宝袋显示"), ("减少动画", "减少动画"), ("ICS", "日历与会前提醒")] {
        ui_book.search_query = q.into();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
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
        assert!(!ctx.style().visuals.dark_mode, "暖咖夜色严禁污染透明桌面根视口");
        let mut labels = Vec::new();
        for shape in &out.shapes {
            collect_text_bounds(&shape.shape, &mut labels);
        }
        assert!(labels.iter().any(|(text, _)| text == expected), "搜索 {q:?} 应找到 {expected:?}");
        assert!(!labels.iter().any(|(text, _)| text == "保存并测试"), "搜索结果只展示导航入口");

    }

    // 3. 关闭设置窗口后再重新打开，之前展开的所有折叠项必须全部收起。
    ui_book.search_query.clear();
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::Calendar);
    assert!(
        ui_book.has_expanded_groups(),
        "深链打开日历设置时应自动展开日历配置区"
    );
    ui_book.open = false;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
            )),
            ..Default::default()
        },
        |ctx| {
            let _ = ui_book.show_if_open(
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
    ui_book.request_open(Some(6));
    assert!(
        !ui_book.has_expanded_groups(),
        "关闭设置页后再次打开，所有已展开项必须自动收起"
    );
}

#[test]
fn overhaul_six_skins_music_inline_expanded_and_shelf_dropzone() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab, SettingsTheme};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput};
    use pawkit::ui::settings_window::SETTINGS_DEFAULT_SIZE;
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::{
        active_desktop_skin, install_fonts_and_theme, wcag_contrast, DesktopSkinPalette,
    };

    fn srgb_luminance(c: egui::Color32) -> f64 {
        let ch = |v: u8| {
            let x = v as f64 / 255.0;
            if x <= 0.03928 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn collect_shape_bounds_rec(
        shape: &egui::Shape,
        clip: egui::Rect,
        texts: &mut Vec<(String, egui::Rect, egui::Rect)>,
        solids: &mut Vec<(egui::Rect, egui::Rect)>,
        dash_segments: &mut usize,
    ) {
        match shape {
            egui::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    texts.push((ts.galley.text().to_owned(), r, clip));
                }
            }
            egui::Shape::Rect(rs) => {
                if rs.rect.is_finite() && rs.fill.a() >= 180 {
                    solids.push((rs.rect, clip));
                }
            }
            egui::Shape::Circle(cs) => {
                let r = egui::Rect::from_center_size(
                    cs.center,
                    egui::Vec2::splat(cs.radius * 2.0),
                );
                if r.is_finite() && cs.fill.a() >= 180 {
                    solids.push((r, clip));
                }
            }
            egui::Shape::LineSegment { points: [a, b], stroke } => {
                let len = (*b - *a).length();
                if stroke.width > 0.3 && (1.5..=10.0).contains(&len) {
                    *dash_segments += 1;
                }
            }
            egui::Shape::Path(path) if !path.closed => {
                let len = path
                    .points
                    .windows(2)
                    .map(|w| (w[1] - w[0]).length())
                    .sum::<f32>();
                if path.stroke.width > 0.3 && (1.5..=14.0).contains(&len) {
                    *dash_segments += 1;
                }
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_shape_bounds_rec(child, clip, texts, solids, dash_segments);
                }
            }
            _ => {}
        }
    }

    // 1. 验证 8 套 DesktopSkinPreset（含 ClassicBlack「玄墨纯黑」、FluidCloud「流彩云境」、SakuraMist「绯樱轻雾」与 MochaNight「夜幕暗璃」）WCAG、胶囊抬升与设置搜索
    assert_eq!(DesktopSkinPreset::ALL.len(), 8);
    assert_eq!(DesktopSkinPreset::SakuraMist.label(), "初樱柔粉");
    assert_eq!(DesktopSkinPreset::SakuraMist.id_key(), "sakura_mist");
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""sakura_mist""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""pitch_violet""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );

    let sakura = DesktopSkinPalette::sakura_mist();
    assert!(!sakura.is_dark, "SakuraMist 应为浅色樱花瓷纸皮肤");
    assert_eq!(sakura.surface, egui::Color32::from_rgb(0xFD, 0xF2, 0xF5));
    assert!(
        sakura.caramel.r() > sakura.caramel.b() && sakura.caramel.b() > sakura.caramel.g(),
        "SakuraMist 强调色应为绯樱梅红而非橙色: {:?}",
        sakura.caramel
    );
    assert!(
        sakura.primary_button_fill.r() > sakura.primary_button_fill.b()
            && sakura.primary_button_fill.b() > sakura.primary_button_fill.g(),
        "SakuraMist 主按钮底色应为绯梅玫瑰红: {:?}",
        sakura.primary_button_fill
    );

    let mocha = DesktopSkinPalette::mocha_night();
    assert!(mocha.is_dark, "MochaNight 应为冷调石墨深色皮肤");
    assert!(
        mocha.caramel.b() > mocha.caramel.g() && mocha.caramel.g() > mocha.caramel.r(),
        "MochaNight 强调色必须彻底去橙色、采用晴空蓝: {:?}",
        mocha.caramel
    );
    assert!(
        mocha.primary_button_fill.b() > mocha.primary_button_fill.r(),
        "MochaNight 主按钮必须零橙色: {:?}",
        mocha.primary_button_fill
    );

    let crisp_white = egui::Color32::from_rgb(0xFC, 0xFD, 0xFF);
    for (name, skin) in [("SakuraMist", sakura), ("MochaNight", mocha)] {
        assert!(
            wcag_contrast(skin.text_primary, skin.surface) >= 7.0,
            "{name} text_primary 对比度不足"
        );
        assert!(
            wcag_contrast(skin.text_secondary, skin.surface) >= 4.5,
            "{name} text_secondary 对比度不足"
        );
        assert!(
            wcag_contrast(skin.text_muted, skin.surface) >= 4.5
                && wcag_contrast(skin.text_muted, skin.stage_card) >= 4.5,
            "{name} text_muted 在面板与卡片上均须满足 WCAG >= 4.5"
        );
        assert!(
            wcag_contrast(skin.caramel, skin.surface) >= 4.5
                && wcag_contrast(skin.caramel, skin.selected_pill) >= 4.5,
            "{name} 强调色在面板与悬浮胶囊上均须满足 WCAG >= 4.5"
        );
        assert!(
            wcag_contrast(crisp_white, skin.primary_button_fill) >= 4.5,
            "{name} 主操作按钮白字对比度须满足 WCAG >= 4.5"
        );
        assert!(
            srgb_luminance(skin.selected_pill) > srgb_luminance(skin.segmented_well) + 0.008
                && srgb_luminance(skin.selected_pill) > srgb_luminance(skin.surface) + 0.005
                && skin.selected_pill_border != egui::Color32::TRANSPARENT,
            "{name} selected_pill ({:?}) 应清晰悬浮高于凹槽 segmented_well ({:?}) 与底面 ({:?})",
            skin.selected_pill,
            skin.segmented_well,
            skin.surface
        );
    }

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 24, 2, 45, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();

    let mut ui_book = SettingsBookUi::default();
    ui_book.request_open(Some(4));
    let mut cfg_for_search = Settings {
        desktop_skin: DesktopSkinPreset::SakuraMist,
        settings_theme: SettingsTheme::MochaDark,
        ..Default::default()
    };
    let mut search_daily = DailyState::default();
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::DesktopTheme);
    let mut search_out = egui::FullOutput::default();
    for _ in 0..2 {
        search_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
                    ctx,
                    now,
                    &mut cfg_for_search,
                    &mut search_daily,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    false,
                    false,
                );
            },
        );
    }
    let mut skin_search_texts = Vec::new();
    for cs in &search_out.shapes {
        test_collect_texts_rec(&cs.shape, &mut skin_search_texts);
    }
    for preset in DesktopSkinPreset::ALL {
        assert!(
            skin_search_texts.iter().any(|(t, _)| t.contains(preset.label())),
            "桌面主题详情应完整展示预设 {:?}",
            preset.label()
        );
    }

    // 2. 所有主题共用音乐布局，歌手与音源同排，展开歌词和播控均完整显示。
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let paused_media = MediaSnapshot {
        title: "山海有归期".into(),
        artist: "高骏生/陆怡雯、吕帅".into(),
        source: "cloudmusic.exe".into(),
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        has_timeline: true,
        position_secs: 129.0,
        duration_secs: 177.0,
        volume: Some((96, false)),
        ..Default::default()
    };
    let rich_lyrics = LyricsSnapshot {
        track_key: paused_media.track_key(),
        title: paused_media.title.clone(),
        artist: paused_media.artist.clone(),
        sync_state: SyncState::Synced,
        show_translation: true,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "网易云".into(),
            lines: vec![
                LyricLine {
                    time_secs: 120.0,
                    text: "穿过晚风吹拂的长街".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 126.0,
                    text: "把漫长旅途里的星光都写成同一首歌唱给你听".into(),
                    translation: Some("Writing every starlight into one song".into()),
                },
                LyricLine {
                    time_secs: 135.0,
                    text: "下一段旋律轻轻响起".into(),
                    translation: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut shared_panel_sizes = [None, None];
    for preset in DesktopSkinPreset::ALL {
        for (scale_index, scale) in [1.0_f32, 0.65_f32].into_iter().enumerate() {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.lyrics_expanded = true;
            let settings = Settings {
                stage_scale: scale,
                desktop_skin: preset,
                paw_anchor_mode: PawAnchorMode::TopFixed,
                paw_enabled_tabs: PawTab::ALL.to_vec(),
                paw_default_tab: PawTab::Music,
                paw_reduce_motion: true,
                lyrics_enabled: true,
                ..Default::default()
            };
            let mut daily = DailyState::default();
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..4 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        out = panel.render_top_fixed(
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
                                media: Some(&paused_media),
                                lyrics: Some(&rich_lyrics),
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
                                life_time: 1.0,
                            },
                        );
                    },
                );
            }
            let active_skin = active_desktop_skin(&ctx);
            assert_eq!(active_skin.surface, DesktopSkinPalette::resolve(preset, 165, false).surface);

            let panel_bounds = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("展开态音乐页应输出面板边界");

            let panel_size = panel_bounds.size();
            let expected_size = shared_panel_sizes[scale_index].get_or_insert(panel_size);
            assert!(
                (panel_size - *expected_size).length() <= 0.9,
                "更换主题应保持音乐布局尺寸 ({preset:?}, scale={scale}): {panel_size:?} != {expected_size:?}"
            );

            let mut texts = Vec::new();
            let mut solids = Vec::new();
            let mut dashes = 0usize;
            for cs in &frame.shapes {
                collect_shape_bounds_rec(&cs.shape, cs.clip_rect, &mut texts, &mut solids, &mut dashes);
            }

            assert!(
                !texts
                    .iter()
                    .any(|(t, _, _)| t.contains("已暂停") || t.contains("播放中")),
                "音乐页严禁渲染「已暂停」或「播放中」徽标 ({preset:?}, scale={scale})"
            );

            assert!(
                texts.iter().any(|(t, _, _)| t == "高骏生 / 陆怡雯 / 吕帅 · 网易云音乐"),
                "音乐来源应与歌手合并为一行 ({preset:?}, scale={scale})"
            );
            assert!(
                !texts.iter().any(|(t, _, _)| t.contains("时间偏移")),
                "展开歌词只展示歌词内容 ({preset:?}, scale={scale})"
            );

            for must in [
                "穿过晚风吹拂的长街",
                "把漫长旅途里的星光都写成同一首歌",
                "下一段旋律轻轻响起",
                "02:09",
                "-00:48",
                "歌词",
                "96%",
            ] {
                assert!(
                    texts.iter().any(|(t, _, _)| t.contains(must)),
                    "展开歌词态应完整渲染「{must}」({preset:?}, scale={scale})"
                );
            }

            // 校验面板内 100% 文字与实体控件图元完全落在自适应面板与裁剪框内，零底部截断
            for (txt, rect, clip) in &texts {
                if rect.top() >= panel_bounds.top() - 1.0 {
                    assert!(
                        clip.expand(0.9).contains_rect(*rect)
                            && panel_bounds.expand(0.9).contains_rect(*rect),
                        "展开歌词态文字「{txt}」发生裁切或越界 ({preset:?}, scale={scale}): rect={rect:?}, clip={clip:?}, panel={panel_bounds:?}"
                    );
                }
            }
            for (rect, clip) in &solids {
                if panel_bounds.contains(rect.center()) && rect.width() < panel_bounds.width() - 2.0 {
                    assert!(
                        rect.bottom() <= panel_bounds.bottom() + 0.9
                            && clip.expand(1.0).contains_rect(*rect),
                        "展开歌词态控件图元底部被截断 ({preset:?}, scale={scale}): rect={rect:?}, clip={clip:?}, panel={panel_bounds:?}"
                    );
                }
            }
            assert!(
                !solids.iter().any(|(rect, _)| {
                    rect.width() <= 14.0
                        && rect.height() >= 28.0
                        && rect.left() > panel_bounds.right() - 18.0
                        && panel_bounds.contains_rect(*rect)
                }),
                "展开歌词态自适应高度应精确容纳全部内容，不应出现右侧滚动条 ({preset:?}, scale={scale})"
            );
        }
    }

    // 3. 验证 PawTab::Shelf 空态渲染极简虚线投递区「把文件拖到这儿」，点击触发 StageCommand::PickShelfFiles
    let mut shelf_panel = PawPanelState::default();
    shelf_panel.open_with_tab(Some(PawTab::Shelf), PawTab::Shelf);
    let shelf_settings = Settings {
        desktop_skin: DesktopSkinPreset::SakuraMist,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        paw_default_tab: PawTab::Shelf,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let mut shelf_daily = DailyState::default();
    assert!(shelf_daily.shelf_files.is_empty());

    let mut shelf_frame = egui::FullOutput::default();
    let mut shelf_out = PawFrameOutput::default();
    for _ in 0..3 {
        shelf_frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ctx| {
                shelf_out = shelf_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &shelf_settings,
                        daily: &mut shelf_daily,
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
                        life_time: 1.0,
                    },
                );
            },
        );
    }
    let shelf_bounds = shelf_out
        .interactive_rects
        .iter()
        .copied()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("暂存页应输出面板边界");
    let mut shelf_texts = Vec::new();
    let mut shelf_solids = Vec::new();
    let mut shelf_dashes = 0usize;
    for cs in &shelf_frame.shapes {
        collect_shape_bounds_rec(
            &cs.shape,
            cs.clip_rect,
            &mut shelf_texts,
            &mut shelf_solids,
            &mut shelf_dashes,
        );
    }
    let drop_title_rect = shelf_texts
        .iter()
        .find(|(t, _, _)| t == "把文件拖到这儿")
        .map(|(_, r, _)| *r)
        .expect("空暂存页应渲染「把文件拖到这儿」主标题");
    assert!(
        shelf_bounds.contains_rect(drop_title_rect),
        "「把文件拖到这儿」应完整位于暂存面板内部"
    );
    assert!(
        shelf_texts
            .iter()
            .any(|(t, _, _)| t.contains("只记位置，不复制文件")),
        "空暂存页应渲染副标题说明"
    );
    assert!(
        shelf_dashes >= 24,
        "空暂存页应绘制圆角虚线投递框外框线段，实测段数={shelf_dashes}"
    );

    let click_pt = drop_title_rect.center();
    let mut shelf_cmds = Vec::new();
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                events: vec![
                    egui::Event::PointerMoved(click_pt),
                    egui::Event::PointerButton {
                        pos: click_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let click_out = shelf_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &shelf_settings,
                        daily: &mut shelf_daily,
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
                        cursor_in_window: Some(click_pt),
                        pointer_pressed: pressed,
                        pointer_down: pressed,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.05,
                    },
                );
                shelf_cmds.extend(click_out.commands);
            },
        );
    }
    assert!(
        shelf_cmds
            .iter()
            .any(|cmd| matches!(cmd, StageCommand::PickShelfFiles)),
        "点击空暂存虚线投递区应发出 StageCommand::PickShelfFiles，实得 {shelf_cmds:?}"
    );

    // 全量百宝袋源码严禁出现任何悬浮提示弹窗（截断文件名通过顶栏内联展示，防止透明视口裁切）
    // 必须递归扫描 src/ui/paw_panel/**，避免后续拆分子目录后护栏静默失效。
    fn collect_paw_panel_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("应能读取百宝袋源码目录 {dir:?}: {e}"))
        {
            let path = entry.expect("目录项").path();
            if path.is_dir() {
                collect_paw_panel_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paw_sources = vec![manifest_dir.join("src").join("ui").join("paw_panel.rs")];
    collect_paw_panel_rs(
        &manifest_dir.join("src").join("ui").join("paw_panel"),
        &mut paw_sources,
    );
    assert!(paw_sources.len() >= 6, "应覆盖全部百宝袋子模块文件");
    for src_path in paw_sources {
        let content = std::fs::read_to_string(&src_path).expect("读取源码文件");
        assert!(
            !content.contains(".on_hover_text"),
            "{:?} 不应使用 .on_hover_text 悬浮提示",
            src_path.file_name()
        );
        assert!(!content.contains(".on_disabled_hover_text"));
        assert!(
            !content.contains("show_tooltip_for"),
            "{:?} 不应弹出 egui 原生 tooltip",
            src_path.file_name()
        );
    }
}

#[test]
fn buttons_and_capsules_have_zero_white_halos_or_unfeathered_sheen_meshes() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::{CREAM_CARD, DesktopSkinPalette};

    fn flatten_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(list) => {
                for item in list {
                    flatten_shapes(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let now = Local.with_ymd_and_hms(2026, 11, 24, 9, 11, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let qq_unread = [UnreadItem::unidentified(MessengerClient::Qq)];
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );

    for preset in [
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::SakuraMist,
        DesktopSkinPreset::WarmPorcelain,
        DesktopSkinPreset::MistMica,
    ] {
        let skin = DesktopSkinPalette::resolve(preset, 9 * 60 + 11, preset == DesktopSkinPreset::ClassicBlack);
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.desktop_skin = preset;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);

        // 1. 顶部收起胶囊 `[QQ 09:11]`：零未羽化高光网格、深色红点切边绝不用纯白 CREAM_CARD
        let mut collapsed_out = None;
        for _ in 0..4 {
            let mut input = egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            };
            input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(1.0);
            collapsed_out = Some(ctx.run(input, |ctx| {
                panel.render_top_fixed(ctx, TopFixedPawInput {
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
                    unreads: &qq_unread,
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.05,
                    life_time: 2.0,
                });
            }));
        }
        let collapsed = collapsed_out.unwrap();
        let mut flat = Vec::new();
        for cs in &collapsed.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        assert!(
            !flat.iter().any(|s| matches!(s, egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default())),
            "{preset:?} 收起胶囊不应包含未羽化纯色渐变 Mesh（会导致边缘锯齿白点）"
        );
        if skin.is_dark {
            let red_dot_center = flat.iter().find_map(|s| match s {
                egui::Shape::Circle(c) if c.fill == egui::Color32::from_rgb(255, 59, 48) => Some(c.center),
                _ => None,
            }).expect("应渲染 QQ 未读红点");
            let has_white_cutout = flat.iter().any(|s| matches!(
                s,
                egui::Shape::Circle(c)
                    if (c.center - red_dot_center).length() < 0.5 && c.fill == CREAM_CARD
            ));
            assert!(
                !has_white_cutout,
                "{preset:?} 深色胶囊未读红点切边不得使用纯白 CREAM_CARD"
            );
        }

        // 2. 展开『待办』（单列内联输入栏）与『日程』（＋ 新增按钮）：实心主按钮零描边、面板内胶囊/输入栏描边全不透明且 >= 1px
        for (tab, btn_label) in [(PawTab::Todo, None), (PawTab::Calendar, Some("＋ 新增"))] {
            panel.open_with_tab(Some(tab), tab);
            let mut expanded_out = None;
            for _ in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                };
                input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(1.0);
                expanded_out = Some(ctx.run(input, |ctx| {
                    panel.render_top_fixed(ctx, TopFixedPawInput {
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
                        unreads: &qq_unread,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.05,
                        life_time: 3.0,
                    });
                }));
            }
            let out = expanded_out.unwrap();
            let mut shapes = Vec::new();
            for cs in &out.shapes {
                flatten_shapes(&cs.shape, &mut shapes);
            }
            if let Some(btn_label) = btn_label {
                let btn_text_center = shapes
                    .iter()
                    .find_map(|s| match s {
                        egui::Shape::Text(t) if t.galley.text() == btn_label => {
                            Some(t.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{preset:?} {tab:?} 应渲染『{btn_label}』"));

                // 覆盖主按钮中心点的所有小尺寸 Rect 中：填充必须完全不透明，且不得附带半透明亮白描边
                let btn_rects: Vec<_> = shapes
                    .iter()
                    .filter_map(|s| match s {
                        egui::Shape::Rect(r)
                            if r.rect.width() < 200.0
                                && (20.0..=30.0).contains(&r.rect.height())
                                && r.rect.contains(btn_text_center) =>
                        {
                            Some(r)
                        }
                        _ => None,
                    })
                    .collect();
                assert!(!btn_rects.is_empty(), "{preset:?} {tab:?} 应找到『{btn_label}』底框");
                for r in &btn_rects {
                    assert_eq!(
                        r.stroke.width, 0.0,
                        "{preset:?} {tab:?} 实心按钮『{btn_label}』常态不应绘制描边（防止白边白点）: {:?}",
                        r.stroke
                    );
                }
                assert!(
                    !shapes.iter().any(|s| matches!(
                        s,
                        egui::Shape::Mesh(m)
                            if m.texture_id == egui::TextureId::default()
                                && m.calc_bounds().contains(btn_text_center)
                    )),
                    "{preset:?} {tab:?} 实心按钮『{btn_label}』不应叠加未羽化白色高光 Mesh"
                );
            } else {
                assert!(
                    shapes.iter().any(|s| matches!(
                        s,
                        egui::Shape::Text(t)
                            if t.galley.text() == "写下第一件事..."
                                || t.galley.text() == "添加一条待办..."
                    )),
                    "{preset:?} {tab:?} 应渲染首行内联待办输入提示"
                );
            }
            for s in &shapes {
                if let egui::Shape::Rect(r) = s {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "{preset:?} {tab:?} 内部胶囊/卡片描边必须 >=1px 且完全不透明以杜绝半圆接缝白点: rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn paper_ink_single_axis_and_deboxed_canvas_have_zero_foreign_color_nesting() {
    use chrono::TimeZone;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::DesktopSkinPalette;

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

    fn channel_spread(c: egui::Color32) -> u8 {
        let hi = c.r().max(c.g()).max(c.b());
        let lo = c.r().min(c.g()).min(c.b());
        hi - lo
    }

    // 1. 冷白/纯黑/深碳/海岛主题的中性容器层严禁混入高饱和蓝紫青色偏（零异色套色）
    for preset in [
        DesktopSkinPreset::MistMica,
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::LiquidGlass,
    ] {
        let skin = DesktopSkinPalette::resolve(preset, 10 * 60, preset == DesktopSkinPreset::ClassicBlack);
        for (layer_name, col) in [
            ("stage_card", skin.stage_card),
            ("segmented_well", skin.segmented_well),
            ("neutral_chip", skin.neutral_chip),
            ("selected_pill", skin.selected_pill),
        ] {
            assert!(
                channel_spread(col) <= 10,
                "{preset:?} 中性容器层 `{layer_name}` 必须保持单轴低彩度纸墨中性色，实测={col:?} spread={}",
                channel_spread(col)
            );
        }
    }

    // 2. 展开态面板验证：激活页签文字使用 Ink (`text_primary`)，静息态不画顶部/底部抓手横条，音乐与暂存空状态零全宽异色底框
    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 24, 10, 30, 0)
        .single()
        .unwrap();
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();

    for preset in [
        DesktopSkinPreset::MistMica,
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::SakuraMist,
        DesktopSkinPreset::WarmPorcelain,
    ] {
        let skin = DesktopSkinPalette::resolve(preset, 10 * 60 + 30, preset == DesktopSkinPreset::ClassicBlack);
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.desktop_skin = preset;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);

        for tab in [PawTab::Music, PawTab::Shelf] {
            panel.open_with_tab(Some(tab), tab);
            let mut panel_bounds = egui::Rect::NOTHING;
            let mut last_frame = None;
            for _ in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(1.0);
                last_frame = Some(ctx.run(input, |ctx| {
                    let out = panel.render_top_fixed(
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
                            dt_anim: 0.05,
                            life_time: 3.0,
                        },
                    );
                    panel_bounds = out.interactive_rects[0];
                }));
            }
            let frame = last_frame.unwrap();
            let mut flat = Vec::new();
            for cs in &frame.shapes {
                flatten_shapes(&cs.shape, &mut flat);
            }

            // 顶栏标题使用当前页面的主文字色。
            let expected_hdr_text = if tab == PawTab::Shelf { "置物架" } else { "音乐" };
            let tab_lbl = flat.iter().find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == expected_hdr_text => Some(t),
                _ => None,
            }).expect("应渲染当前激活页标题或分段标签");
            let rendered_col = tab_lbl
                .override_text_color
                .or_else(|| tab_lbl.galley.job.sections.first().map(|sec| sec.format.color))
                .unwrap();
            let expected_col = match (tab, preset) {
                (PawTab::Shelf, DesktopSkinPreset::ClassicBlack) => egui::Color32::from_rgb(0xF3, 0xF5, 0xF0),
                (PawTab::Shelf, DesktopSkinPreset::WarmPorcelain) => egui::Color32::from_rgb(0x36, 0x2B, 0x25),
                (PawTab::Shelf, DesktopSkinPreset::MistMica) => egui::Color32::from_rgb(0x20, 0x28, 0x32),
                (PawTab::Shelf, DesktopSkinPreset::FluidCloud) => egui::Color32::from_rgb(0xF2, 0xF8, 0xF7),
                _ => skin.text_primary,
            };
            assert_eq!(rendered_col, expected_col, "{preset:?} {tab:?} 应使用指定主文字色");

            // 静息态不应绘制顶部或底部短抓手横条（宽 20..=42, 高 1.5..=4.0）
            let has_rest_grip_bar = flat.iter().any(|s| match s {
                egui::Shape::Rect(r) => {
                    (20.0..=42.0).contains(&r.rect.width())
                        && (1.5..=4.0).contains(&r.rect.height())
                        && (r.rect.center().x - panel_bounds.center().x).abs() < 4.0
                        && ((r.rect.top() - panel_bounds.top()).abs() < 8.0
                            || (panel_bounds.bottom() - r.rect.bottom()).abs() < 8.0)
                }
                _ => false,
            });
            assert!(
                !has_rest_grip_bar,
                "{preset:?} {tab:?} 静息态不应常驻绘制顶部或底部抓手横条"
            );

            // 空状态不应在主面板壳体内再叠涂整宽实心底盒（宽 > 65% 面板宽 且 < 面板全宽 - 6pt, 高 > 45pt）
            let has_nested_full_bleed_slab = flat.iter().any(|s| match s {
                egui::Shape::Rect(r) => {
                    r.fill.a() > 0
                        && r.rect.width() > panel_bounds.width() * 0.65
                        && r.rect.width() < panel_bounds.width() - 6.0
                        && r.rect.height() > 45.0
                        && panel_bounds.contains(r.rect.center())
                }
                _ => false,
            });
            assert!(
                !has_nested_full_bleed_slab,
                "{preset:?} {tab:?} 空状态严禁在主画布内套涂整宽实心内盒"
            );
        }
    }
}

#[test]
fn classic_black_fluid_cloud_and_all_pages_world_class_verification() {
    use chrono::TimeZone;
    use pawkit::assist::ai_quota::{
        AiAccent, AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
        AiWalletSummary,
    };
    use pawkit::assist::calendar::{
        month_grid, CalendarConnectionStatus, CalendarEvent, CalendarSnapshot, CalendarSource,
        MeetingProvider,
    };
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{CityWeather, Pomodoro, WeatherAvailability, WeatherDay, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{build_visual_pages, PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::DesktopSkinPalette;
    use std::collections::HashMap;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    // 1. 验证默认皮肤为 MochaNight（深空磨砂），且 ClassicBlack (#000000 零外边框) 与 FluidCloud 特性正常
    assert_eq!(Settings::default().desktop_skin, DesktopSkinPreset::MochaNight);
    let classic = DesktopSkinPalette::classic_black();
    assert_eq!(classic.surface, egui::Color32::BLACK);
    assert!(classic.is_borderless_black && !classic.uses_backdrop_blur);
    assert_eq!(classic.outer_border, egui::Color32::TRANSPARENT);
    assert_eq!(classic.inner_rim, egui::Color32::TRANSPARENT);

    let fluid = DesktopSkinPalette::fluid_cloud();
    assert!(fluid.is_fluid_cloud && !fluid.uses_backdrop_blur && fluid.surface_glass.a() == 115);
    assert_eq!(fluid.outer_border, egui::Color32::TRANSPARENT);
    assert_eq!(fluid.inner_rim, egui::Color32::TRANSPARENT);

    let vpages = build_visual_pages(&PawTab::ALL, None, PawTab::Music);
    assert_eq!(vpages.len(), PawTab::ALL.len());

    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 24, 12, 52, 0)
        .single()
        .unwrap();
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    assert!(
        placement.win_w_pt >= 450.0 && placement.win_h_pt >= 380.0,
        "TopFixed 画布必须容纳 419pt 灵动岛展开宽度与高度: {placement:?}"
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "上海".into(),
            temp_c: 18.0,
            apparent_c: 17.0,
            wmo_code: 1,
            humidity_pct: Some(54),
            wind_kmh: Some(11.0),
            is_day: Some(true),
            sunrise: Some("2026-11-24T06:21".into()),
            sunset: Some("2026-11-24T16:55".into()),
            forecast: (0..7)
                .map(|i| WeatherDay {
                    date: now
                        .date_naive()
                        .checked_add_days(chrono::Days::new(i))
                        .unwrap(),
                    high_c: 18.0 + (i % 3) as f32,
                    low_c: 10.0 + (i % 2) as f32,
                    wmo_code: if i % 2 == 0 { 0 } else { 2 },
                    rain_pct: Some(10 + i as u8 * 5),
                })
                .collect(),
            ..Default::default()
        }),
        updated_at: Some("11-24 12:50".into()),
        availability: WeatherAvailability::Connected,
        ..Default::default()
    };
    let cal_snap = CalendarSnapshot {
        status: CalendarConnectionStatus::ConnectedLocal,
        status_message: "已就绪".into(),
        events: vec![CalendarEvent {
            uid: "local-demo-1".into(),
            title: "产品设计走查".into(),
            start_unix: now.timestamp() + 1800,
            end_unix: Some(now.timestamp() + 5400),
            all_day: false,
            location: "线上会议室".into(),
            source: CalendarSource::LocalJson,
            reminder_mins: Some(10),
            meeting_provider: MeetingProvider::General,
        }],
        updated_at: Some("12:50".into()),
        last_error: None,
    };
    let media = MediaSnapshot {
        title: "空空如也".into(),
        artist: "任然".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        has_timeline: true,
        position_secs: 42.0,
        duration_secs: 213.0,
        ..Default::default()
    };

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings::default();
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_reduce_motion = true;
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    settings.weather_enabled = true;
    settings.calendar_enabled = true;
    settings.safe_clipboard_enabled = true;
    settings.ai_quota.enabled = true;
    let acc = AiAccount {
        id: "ds-green".into(),
        provider: AiProvider::DeepSeek,
        alias: "DeepSeek 绿".into(),
        enabled: true,
        target_balance: 100.0,
        accent: AiAccent::Green,
        ..AiAccount::default()
    };
    settings.ai_quota.selected_account_id = acc.id.clone();
    settings.ai_quota.accounts = vec![acc];

    let mut daily = DailyState {
        water_cups: 2,
        ..Default::default()
    };
    let mut panel = PawPanelState::default();
    let mut statuses = HashMap::new();
    statuses.insert(
        "ds-green".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "API 钱包".into(),
            updated_at_ts: now.timestamp() - 10,
            windows: Vec::new(),
            wallet: Some(AiWalletSummary {
                currency_symbol: "¥".into(),
                remaining: 88.0,
                granted: Some(18.0),
                topped_up: Some(70.0),
                today_spend: None,
                month_spend: None,
                unlimited: false,
            }),
            local_tokens: None,
        }),
    );
    panel.set_ai_quota_snapshot(AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(now.timestamp()),
    });

    let run_frame = |panel: &mut PawPanelState,
                         settings: &Settings,
                         daily: &mut DailyState,
                         events: Vec<egui::Event>,
                         cursor: Option<egui::Pos2>|
     -> (egui::FullOutput, egui::Rect) {
        let mut p_rect = egui::Rect::NOTHING;
        let mut raw = egui::RawInput {
            screen_rect: Some(bounds),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.0);
        let out_f = ctx.run(raw, |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings,
                    daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 600.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: Some(&media),
                    lyrics: None,
                    calendar: Some(&cal_snap),
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement,
                    cursor_in_window: cursor,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.02,
                    life_time: 2.0,
                },
            );
            p_rect = fout
                .interactive_rects
                .last()
                .copied()
                .unwrap_or(egui::Rect::NOTHING);
        });
        (out_f, p_rect)
    };

    // 验证 ClassicBlack 展开宽度，以及置物架和剪贴板的独立页码。
    panel.open_with_tab(Some(PawTab::Shelf), PawTab::Music);
    let mut last = None;
    let mut p_rect = egui::Rect::NOTHING;
    for _ in 0..4 {
        let (f, r) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        last = Some(f);
        p_rect = r;
    }
    assert!(
        (415.0..=425.0).contains(&p_rect.width()),
        "标准舞台下灵动岛展开宽度应精确保持 419pt，实测={:?}",
        p_rect.width()
    );
    let f_shelf = last.unwrap();
    let mut flat = Vec::new();
    for cs in &f_shelf.shapes {
        flatten(&cs.shape, &mut flat);
    }
    assert!(flat.iter().any(|shape| matches!(
        shape,
        egui::Shape::Text(text) if text.galley.text() == "置物架"
    )));
    assert!(!flat.iter().any(|shape| matches!(
        shape,
        egui::Shape::Text(text) if text.galley.text() == "剪贴板"
    )));
    let strip = workbench_tab_strip(&f_shelf, p_rect, &ctx);
    let clip_dot_center = workbench_tab_point(
        &f_shelf, &ctx, strip, &PawTab::ALL, PawTab::Shelf, PawTab::Clipboard,
    );
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(clip_dot_center),
            egui::Event::PointerButton {
                pos: clip_dot_center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(clip_dot_center));
    }
    assert_eq!(panel.active_tab, PawTab::Clipboard);

    // 每个分页都使用相同的流彩网格壳层（显式开启背景模糊时统一登记 Win11 实时毛玻璃区域）。
    settings.desktop_skin = DesktopSkinPreset::FluidCloud;
    settings.desktop_skin_blur_override = Some(true);
    pawkit::ui::theme::set_live_glass_blur(&ctx, true);
    for tab in PawTab::ALL {
        panel.open_with_tab(Some(tab), PawTab::Music);
        let (mut frame, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        for _ in 0..2 {
            pawkit::ui::theme::begin_glass_blur_frame(&ctx);
            (frame, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        }
        let panel_blurred = pawkit::ui::theme::take_glass_blur_pieces(&ctx)
            .iter()
            .any(|piece| piece.w > 360.0 && piece.h > 100.0);
        assert!(
            panel_blurred,
            "{tab:?} 流彩云境应统一登记 Win11 实时毛玻璃模糊区域"
        );
        let mut flat = Vec::new();
        for cs in &frame.shapes {
            flatten(&cs.shape, &mut flat);
        }
        assert!(
            flat.iter().any(|s| matches!(
                s,
                egui::Shape::Mesh(mesh)
                    if mesh.texture_id == egui::TextureId::default()
                        && mesh.vertices.len() >= 100
                        && mesh.calc_bounds().width() > 360.0
            )),
            "{tab:?} 应使用有羽化边缘的流彩网格壳层"
        );
    }

    pawkit::ui::theme::set_live_glass_blur(&ctx, false);

    // 5. 验证天气页点击「日出」磁贴进入正弦弧日照轨迹子页，再点「← 返回」返回
    settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
    panel.open_with_tab(Some(PawTab::Weather), PawTab::Music);
    let mut weather_f = None;
    for _ in 0..3 {
        let (f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        weather_f = Some(f);
    }
    let weather_out = weather_f.unwrap();
    let mut w_flat = Vec::new();
    for cs in &weather_out.shapes {
        flatten(&cs.shape, &mut w_flat);
    }
    let sunrise_pt = w_flat
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().starts_with("日出") => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("天气页实况卡应显示可点击的「日出 HH:MM」入口");
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(sunrise_pt),
            egui::Event::PointerButton {
                pos: sunrise_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(sunrise_pt));
    }
    let (solar_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut s_flat = Vec::new();
    for cs in &solar_f.shapes {
        flatten(&cs.shape, &mut s_flat);
    }
    assert!(
        s_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("日照已过")
        )),
        "点击日出磁贴后应进入日出日落正弦弧轨迹子页"
    );
    let back_pt = s_flat
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().contains("← 返回") => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("日照子页应显示「← 返回」按钮");
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(back_pt),
            egui::Event::PointerButton {
                pos: back_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(back_pt));
    }

    // 6. 验证 7x6 月历网格与 AI 额度自定义配色渲染
    assert_eq!(month_grid(now.date_naive()).len(), 42);
    panel.open_with_tab(Some(PawTab::Calendar), PawTab::Music);
    let (cal_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut cal_flat = Vec::new();
    for cs in &cal_f.shapes {
        flatten(&cs.shape, &mut cal_flat);
    }
    assert!(
        cal_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("产品设计走查")
        )),
        "日程月历右侧日程流应展示当天本机日程「产品设计走查」"
    );

    panel.open_with_tab(Some(PawTab::AiQuota), PawTab::Music);
    let (ai_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut ai_flat = Vec::new();
    for cs in &ai_f.shapes {
        flatten(&cs.shape, &mut ai_flat);
    }
    assert!(
        ai_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("¥88.00")
        )),
        "AI 额度页应渲染自定义配色账号余额读数"
    );
}

#[test]
fn codebase_has_zero_reference_brand_leaks_and_fixes_weather_and_care_geometry() {
    use pawkit::care::{CityWeather, WeatherAvailability, WeatherDay};
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("应能读取源码目录 {dir:?}: {e}"))
        {
            let path = entry.expect("目录项").path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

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

    // 1. 源码与测试目录零参考品牌标识泄漏守卫（递归扫描 src/ 与 tests/ 全部 .rs 文件）
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut rs_files = Vec::new();
    collect_rs_files(&manifest_dir.join("src"), &mut rs_files);
    collect_rs_files(&manifest_dir.join("tests"), &mut rs_files);
    assert!(
        rs_files.len() >= 40,
        "应递归扫描 src/ 与 tests/ 下全部 .rs 文件，实测仅 {} 个",
        rs_files.len()
    );

    let forbidden_ascii = concat!("dao", "zai");
    let forbidden_cn = concat!("岛", "仔");
    let mut leaks = Vec::new();
    for path in &rs_files {
        let rel = path.strip_prefix(manifest_dir).unwrap_or(path);
        let rel_str = rel.to_string_lossy();
        if rel_str.to_ascii_lowercase().contains(forbidden_ascii)
            || rel_str.contains(forbidden_cn)
        {
            leaks.push(format!("文件路径命中禁止词: {rel_str}"));
        }
        let content = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("读取 {rel_str} 失败: {e}"));
        for (idx, line) in content.lines().enumerate() {
            if line.to_ascii_lowercase().contains(forbidden_ascii)
                || line.contains(forbidden_cn)
            {
                leaks.push(format!("{rel_str}:{}: {}", idx + 1, line.trim()));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "src/ 与 tests/ 严禁残留参考品牌标识，命中 {} 处:\n{}",
        leaks.len(),
        leaks.join("\n")
    );

    // 2. 天气页几何守卫（scale = 1.0 与 0.65）：Hero 温度/天气文案零碰撞、刷新最多 1 处、右侧磁贴对齐 7 日预报右缘
    let now = Local
        .with_ymd_and_hms(2026, 11, 24, 14, 15, 0)
        .single()
        .unwrap();
    let forecast_days: Vec<WeatherDay> = (0..7u64)
        .map(|i| WeatherDay {
            date: now
                .date_naive()
                .checked_add_days(chrono::Days::new(i))
                .unwrap(),
            high_c: if i == 0 { 22.0 } else { 22.0 + (i % 3) as f32 },
            low_c: if i == 0 { 15.0 } else { 14.0 + (i % 3) as f32 },
            wmo_code: if i == 0 { 2 } else { (i % 3) as u32 },
            rain_pct: match i {
                1 => Some(0),
                3 => None,
                _ => Some(25 + (i as u8 * 5) % 40),
            },
        })
        .collect();
    let last_day_date_str = forecast_days
        .last()
        .unwrap()
        .date
        .format("%m/%d")
        .to_string();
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
            forecast: forecast_days,
            ..Default::default()
        }),
        updated_at: Some("11-24 14:10".into()),
        availability: WeatherAvailability::Connected,
        ..Default::default()
    };
    let clip_svc = SafeClipboardService::start(false, || {});
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );

    for scale in [1.0_f32, 0.65_f32] {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut settings = Settings::default();
        settings.stage_scale = scale;
        settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.paw_default_tab = PawTab::Weather;
        settings.weather_enabled = true;
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.open_with_tab(Some(PawTab::Weather), PawTab::Weather);

        let mut panel_rect = egui::Rect::NOTHING;
        let mut last_frame = None;
        for _ in 0..5 {
            let mut raw = egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.0);
            last_frame = Some(ctx.run(raw, |ctx| {
                let out = panel.render_top_fixed(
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
                        dt_anim: 0.02,
                        life_time: 1.0,
                    },
                );
                panel_rect = out
                    .interactive_rects
                    .last()
                    .copied()
                    .unwrap_or(egui::Rect::NOTHING);
            }));
        }
        let frame = last_frame.unwrap();
        let mut flat = Vec::new();
        for cs in &frame.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }

        let mut texts: Vec<(String, egui::Rect)> = Vec::new();
        let mut filled_rects: Vec<egui::Rect> = Vec::new();
        let mut segments: Vec<(egui::Pos2, egui::Pos2)> = Vec::new();
        for s in &flat {
            match s {
                egui::Shape::Text(ts) if !ts.galley.text().is_empty() => {
                    texts.push((ts.galley.text().to_owned(), ts.visual_bounding_rect()));
                }
                egui::Shape::Rect(rs) if rs.fill.a() > 0 && rs.rect.is_finite() => {
                    filled_rects.push(rs.rect);
                }
                egui::Shape::LineSegment { points: [a, b], .. } => {
                    segments.push((*a, *b));
                }
                _ => {}
            }
        }

        let temp_rect = texts
            .iter()
            .filter(|(t, _)| t == "20°")
            .map(|(_, r)| *r)
            .max_by(|a, b| a.height().total_cmp(&b.height()))
            .unwrap_or_else(|| panic!("scale={scale} 天气页应渲染「20°」实况主温"));
        let desc_rect = texts
            .iter()
            .find(|(t, _)| t.contains("多云"))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("scale={scale} 天气页应渲染「多云」天气文案"));

        let metric_label = |label: &str| -> egui::Rect {
            texts
                .iter()
                .find(|(t, _)| t.starts_with(label))
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("scale={scale} 应渲染「{label}」"))
        };
        let feel_label = metric_label("体感");
        let hum_label = metric_label("湿度");
        let wind_label = metric_label("风速");
        let sunrise_label = metric_label("日出");
        let metrics_card = filled_rects
            .iter()
            .copied()
            .find(|rect| {
                rect.width() < panel_rect.width() * 0.7
                    && [feel_label, hum_label, wind_label, sunrise_label]
                        .iter()
                        .all(|&label| rect.contains_rect(label))
            })
            .unwrap_or_else(|| panic!("scale={scale} 体感、湿度、风速和日照应共用实况卡"));
        assert!(feel_label.center().x < hum_label.center().x
            && hum_label.center().x < wind_label.center().x);
        assert!(
            !temp_rect.intersects(metrics_card) && !desc_rect.intersects(metrics_card),
            "scale={scale} 主温和天气描述应位于实况卡左侧"
        );

        let refresh_count = texts.iter().filter(|(t, _)| t.trim() == "刷新").count();
        assert!(
            refresh_count <= 1,
            "scale={scale} 天气页不应重复出现多枚「刷新」按钮，实测={refresh_count}"
        );

        let today_rect = texts
            .iter()
            .find(|(t, _)| t == "今天")
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("scale={scale} 应渲染 7 日预报「今天」列"));
        let forecast_right_x = segments
            .iter()
            .filter(|(a, b)| {
                (a.y - b.y).abs() <= 1.5
                    && (b.x - a.x).abs() >= panel_rect.width() * 0.65
                    && a.y <= today_rect.top() + 2.0
                    && a.y >= metrics_card.bottom() - 2.0
            })
            .map(|(a, b)| a.x.max(b.x))
            .max_by(|a, b| a.total_cmp(b))
            .or_else(|| {
                let last_day_cx = texts
                    .iter()
                    .find(|(t, _)| t == &last_day_date_str)
                    .map(|(_, r)| r.center().x)?;
                let col_w = (last_day_cx - today_rect.center().x) / 6.0;
                (col_w > 10.0).then_some(last_day_cx + col_w * 0.5)
            })
            .unwrap_or_else(|| panic!("scale={scale} 应定位 7 日预报区右缘"));

        assert!(
            (metrics_card.right() - forecast_right_x).abs() <= 2.5,
            "scale={scale} 实况卡右侧与七日预报右侧应对齐"
        );

        let zero = metric_label("0%");
        assert!(zero.top() > today_rect.bottom());
        assert!(texts.iter().any(|(label, rect)| label == "—"
            && (rect.center().y - zero.center().y).abs() < 2.0
            && rect.center().x > zero.center().x));

        let points = |color, filled| {
            let mut centers: Vec<_> = flat.iter().filter_map(|shape| match shape {
                egui::Shape::Circle(circle)
                    if circle.center.y > zero.bottom()
                        && if filled {
                            circle.fill == color
                        } else {
                            circle.fill == egui::Color32::TRANSPARENT && circle.stroke.color == color
                        } =>
                {
                    Some(circle.center)
                }
                _ => None,
            }).collect();
            centers.sort_by(|a, b| a.x.total_cmp(&b.x));
            centers
        };
        let high = points(egui::Color32::from_rgb(0xFF, 0xC4, 0x77), true);
        let low = points(egui::Color32::from_rgb(0x8D, 0xC8, 0xFF), false);
        assert_eq!(high.len(), 7, "七个实心高温点 (scale={scale})");
        assert_eq!(low.len(), 7, "七个空心低温点 (scale={scale})");
        for (hi, lo) in high.iter().zip(&low) {
            assert!((hi.x - lo.x).abs() < 0.5 && hi.y < lo.y);
        }
        assert!((high[0].y - high[3].y).abs() < 0.5, "相同最高温共用同一高度");
        assert!((low[0].y - low[1].y).abs() < 0.5, "相同最低温共用同一高度");
        assert!(high[2].y < high[1].y && high[1].y < high[0].y);

    }

    // 3. 养护页 6 项任务在 scroll=0 下严禁第 5 行半截「已做」按钮露头
    let care_ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&care_ctx);
    let mut care_settings = Settings::default();
    care_settings.stage_scale = 1.0;
    care_settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
    care_settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    care_settings.paw_reduce_motion = true;
    care_settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    care_settings.paw_default_tab = PawTab::Care;
    assert_eq!(
        care_settings.care_tasks.iter().filter(|t| t.enabled).count(),
        6,
        "默认养护任务应启用 6 项"
    );
    let mut care_daily = DailyState::default();
    let mut care_panel = PawPanelState::default();
    care_panel.open_with_tab(Some(PawTab::Care), PawTab::Care);

    let mut care_frame = None;
    for _ in 0..5 {
        let mut raw = egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.0);
        care_frame = Some(care_ctx.run(raw, |ctx| {
            let _ = care_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &care_settings,
                    daily: &mut care_daily,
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
                    dt_anim: 0.02,
                    life_time: 1.0,
                },
            );
        }));
    }
    let mut care_texts = Vec::new();
    for cs in &care_frame.unwrap().shapes {
        test_collect_texts_rec(&cs.shape, &mut care_texts);
    }
    let done_btns: Vec<egui::Rect> = care_texts
        .iter()
        .filter(|(t, _)| t == "已做")
        .map(|(_, r)| *r)
        .collect();
    assert_eq!(
        done_btns.len(),
        4,
        "6 项养护任务在 scroll=0 下应仅发射 4 枚完整可见的「已做」按钮，严禁第 5 行露头: {done_btns:?}"
    );
}

#[test]
fn settings_pm_plan1_hierarchy_banners_pickers_validation_and_safety() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, DesktopSkinPreset, PawTab, Settings};
    use pawkit::ui::settings_view::SettingsBookUi;

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut daily = DailyState::default();
    let mut settings = Settings::default();
    settings.profile.name = "汤圆".into();
    settings.profile.birthday = "2026/11/25".into(); // 故意非法格式，验证即时报错
    settings.paw_enabled_tabs = vec![PawTab::Music, PawTab::Todo]; // 天气页未加入百宝袋
    settings.desktop_skin = DesktopSkinPreset::FollowDaylight;

    let mut book = SettingsBookUi::default();
    assert_eq!(
        book.new_todo_mask, 0,
        "新建待办默认重复掩码应为单次 (0)，避免临时任务误建为循环任务"
    );

    let run_page = |book: &mut SettingsBookUi,
                    settings: &mut Settings,
                    daily: &mut DailyState,
                    page: usize,
                    query: &str,
                    events: Vec<egui::Event>|
     -> Vec<(String, egui::Rect)> {
        book.open = true;
        book.active_tab = page;
        book.search_query = query.to_owned();
        let mut shapes = Vec::new();
        for pass in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 680.0),
                    )),
                    events: if pass == 0 { events.clone() } else { vec![] },
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        settings,
                        daily,
                        &weather,
                        &clip_svc,
                        &mail_snap,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            test_collect_texts_rec(&cs.shape, &mut texts);
        }
        texts
    };

    // 1. 桌宠页：角色排首屏（无陪伴方案），互动动作默认折叠
    let p0 = run_page(&mut book, &mut settings, &mut daily, 0, "", vec![]);
    assert!(
        !p0.iter().any(|(t, _)| t == "陪伴方案"),
        "桌宠页不应再渲染陪伴方案"
    );
    let role_y = p0.iter().find(|(t, _)| t == "角色").expect("桌宠页应渲染桌宠角色").1.top();
    let display_y = p0
        .iter()
        .find(|(t, _)| t == "形态与摆放")
        .expect("桌宠页应渲染形态与摆放")
        .1
        .top();
    assert!(role_y < display_y, "角色应置顶于形态与摆放上方: {role_y} vs {display_y}");
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::PetActions);
    let actions = run_page(&mut book, &mut settings, &mut daily, 0, "", vec![]);
    assert!(
        actions.iter().any(|(t, _)| t.contains("点播 14 种动作")),
        "互动动作应默认收起为折叠抽屉"
    );

    // 1b. 今日行情展开页：保留常驻行情标的，不再渲染涨跌配色口径
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::StockWatch);
    let stock_page = run_page(&mut book, &mut settings, &mut daily, 13, "", vec![]);
    assert!(
        stock_page.iter().any(|(t, _)| t == "常驻行情标的"),
        "今日行情展开后应渲染常驻行情标的"
    );
    assert!(
        !stock_page.iter().any(|(t, _)| t.contains("涨跌配色")),
        "今日行情设置页不应再渲染涨跌配色口径"
    );

    // 2. 爱宠与护理页：合并基本资料 + 日期非法格式即时提示
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::PetProfile);
    let p2 = run_page(&mut book, &mut settings, &mut daily, 2, "", vec![]);
    assert!(p2.iter().any(|(t, _)| t == "基本资料"), "基本资料应归入爱宠与护理页");
    assert!(
        p2.iter().any(|(t, _)| t.contains("YYYY-MM-DD")),
        "非法出生日期应即时提示格式要求"
    );

    // 3. 工具页顶部统一百宝袋入口状态条（天气页当前未启用）
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Weather);
    let p8 = run_page(&mut book, &mut settings, &mut daily, 8, "", vec![]);
    assert!(
        p8.iter().any(|(t, _)| t == "尚未加入百宝袋")
            && p8.iter().any(|(t, _)| t == "加入百宝袋"),
        "未开启的工具页顶部应提示尚未加入百宝袋并提供一键加入按钮"
    );

    // 4. 歌词与日历页提供原生文件/文件夹选择入口
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Lyrics);
    let p5 = run_page(&mut book, &mut settings, &mut daily, 5, "", vec![]);
    assert!(p5.iter().any(|(t, _)| t == "选择文件夹"), "音乐与歌词页应提供选择文件夹按钮");
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Calendar);
    let p6 = run_page(&mut book, &mut settings, &mut daily, 6, "", vec![]);
    assert!(p6.iter().any(|(t, _)| t == "选择 .ics"), "待办与日程页应提供选择 .ics 文件按钮");

    // 5. 外观入口直接落到「概览与外观」页，8 套主题色卡与右侧实时桌面预览常驻展示（无冗余收起预览抽屉）
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::DesktopTheme);
    let p9 = run_page(&mut book, &mut settings, &mut daily, 9, "", vec![]);
    assert!(p9.iter().any(|(t, _)| t == "百宝袋主题"), "概览与外观页应直接展示百宝袋主题卡");
    for preset in pawkit::config::DesktopSkinPreset::ALL {
        assert!(
            p9.iter().any(|(t, _)| t == preset.label()),
            "概览与外观页应直接展示主题「{}」",
            preset.label()
        );
    }
    assert!(
        !p9.iter().any(|(t, _)| t == "收起预览" || t.contains("主题预览与主题包")),
        "概览与外观页不应再渲染冗余的主题预览抽屉入口"
    );

    // 6. 宽泛搜索「提醒」自动切换紧凑目录列表（避免 8 张巨卡刷屏）
    let broad = run_page(&mut book, &mut settings, &mut daily, 0, "提醒", vec![]);
    assert!(
        broad.iter().any(|(t, _)| t == "喝水提醒")
            && broad.iter().any(|(t, _)| t == "提醒与专注")
            && !broad.iter().any(|(t, _)| t == "保存并测试"),
        "宽泛搜索应展示结果及所在分类，不直接呈现编辑控件"
    );

    // 7. 通用设置页：免打扰总览 + 搜索「恢复默认」直达关于与恢复默认并完成内联二次确认（保留个人档案）
    let p11 = run_page(&mut book, &mut settings, &mut daily, 11, "", vec![]);
    assert!(p11.iter().any(|(t, _)| t == "开机启动"));
    assert!(p11.iter().any(|(t, _)| t == "版本与恢复"));

    let click_search_about = |book: &mut SettingsBookUi,
                              settings: &mut Settings,
                              daily: &mut DailyState,
                              pos: egui::Pos2|
     -> Vec<(String, egui::Rect)> {
        let _ = run_page(book, settings, daily, 11, "", vec![egui::Event::PointerMoved(pos)]);
        let _ = run_page(
            book,
            settings,
            daily,
            11,
            "",
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_page(
            book,
            settings,
            daily,
            11,
            "",
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
    };
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::About);
    let about = run_page(&mut book, &mut settings, &mut daily, 11, "", vec![]);
    assert!(about.iter().any(|(t, _)| t == "关于小兜 · Pawkit"));
    let reset_pos = about
        .iter()
        .rfind(|(t, r)| t == "恢复默认" && r.min.x > 220.0)
        .expect("通用设置应提供恢复默认按钮")
        .1
        .center();
    let armed = click_search_about(&mut book, &mut settings, &mut daily, reset_pos);
    assert!(
        armed.iter().any(|(t, _)| t == "确认恢复？"),
        "点击恢复默认首次应进入内联二次确认状态: {:?}",
        armed.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    assert_eq!(settings.desktop_skin, DesktopSkinPreset::FollowDaylight);
    let confirm_pos = armed.iter().find(|(t, _)| t == "确认恢复？").unwrap().1.center();
    let _ = click_search_about(&mut book, &mut settings, &mut daily, confirm_pos);
    assert_eq!(settings.desktop_skin, DesktopSkinPreset::MochaNight, "二次确认后应恢复默认皮肤");
    assert_eq!(settings.profile.name, "汤圆", "恢复默认设置必须保留用户的爱宠档案");
}

#[test]
fn mail_otp_long_error_wraps_inside_card_without_horizontal_overflow() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::{MailConnectionPhase, MailProvider, MailStatusSnapshot};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, Settings};
    use pawkit::ui::settings_view::SettingsBookUi;

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut settings = Settings::default();
    settings.mail_otp.enabled = true;
    settings.mail_otp.provider = MailProvider::Qq;
    settings.mail_otp.email = "123456@qq.com".into();

    // 模拟真实长报错（含用户截图中的原始长错误文案），验证标题栏只显示短徽章且正文完整折行不撑宽页面
    let long_err = "QQ 邮箱提示账号状态异常或 IMAP 未启用。请在邮箱网页版「设置 → 账号与安全」确认已开启 IMAP 并重新生成 16 位授权码；如开启了代理或 VPN，可暂时关闭后重试。";
    let fail_snap = MailStatusSnapshot {
        saved_credential_key: None,
        phase: MailConnectionPhase::Error,
        badge_text: "连接未通过".into(),
        detail_text: long_err.into(),
        status_text: format!("连接测试未通过：{long_err}"),
        test_result: Some(Err(long_err.into())),
        recent_otps: Vec::new(),
        ..Default::default()
    };

    let mut book = SettingsBookUi::default();
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Mail);

    for (w, h) in [(960.0_f32, 680.0_f32), (820.0_f32, 560.0_f32)] {
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        &mut settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &fail_snap,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            test_collect_texts_rec(&cs.shape, &mut texts);
        }

        let overflows: Vec<_> = texts
            .iter()
            .filter(|(_, r)| r.max.x > w + 2.5)
            .map(|(t, r)| (t.clone(), r.max.x))
            .collect();
        assert!(
            overflows.is_empty(),
            "邮箱报错状态在 {w}x{h} 下严禁撑宽页面导致横向溢出: {overflows:?}"
        );

        for required in ["邮箱验证码", "连接未通过", "修改连接"] {
            let found = texts.iter().find(|(t, _)| t == required);
            assert!(
                found.is_some_and(|(_, r)| r.max.x <= w + 2.5),
                "{w}x{h} 下「{required}」必须完整可见且不被挤出右侧: {:?}",
                texts.iter().map(|(t, _)| t).collect::<Vec<_>>()
            );
        }
        assert!(
            !texts.iter().any(|(t, _)| t == "试看效果"),
            "设置页中不得再展示「试看效果」按钮"
        );
        assert!(
            texts.iter().any(|(t, _)| t.contains("IMAP") && t.contains("授权码")),
            "{w}x{h} 下卡片正文应折行展示中文排障建议"
        );
    }

    // 校验错选服务商时点击「测试并保存」会就地提示错误且不清空用户刚输入的授权码草稿
    settings.mail_otp.provider = MailProvider::Qq;
    settings.mail_otp.email = "mismatch@163.com".into();
    book.mail_password_draft = "my-draft-secret-16".into();
    let empty_snap = MailStatusSnapshot::default();
    let mut render_mail = |events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
        let mut shapes = Vec::new();
        for pass in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 680.0),
                    )),
                    events: if pass == 0 { events.clone() } else { vec![] },
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        &mut settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &empty_snap,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            test_collect_texts_rec(&cs.shape, &mut texts);
        }
        texts
    };
    let settings_page = render_mail(vec![]);
    let edit_pos = settings_page.iter().find(|(text, _)| text == "修改连接")
        .expect("设置页应提供修改连接入口").1.center();
    for pressed in [true, false] {
        render_mail(vec![
            egui::Event::PointerMoved(edit_pos),
            egui::Event::PointerButton {
                pos: edit_pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    let dialog = render_mail(vec![]);
    for field in ["邮箱类型", "邮箱地址", "邮箱授权码"] {
        assert!(dialog.iter().any(|(text, _)| text == field));
    }
    let test_pos = dialog.iter().find(|(text, _)| text == "测试并保存")
        .expect("连接弹窗应提供测试并保存").1.center();
    let mut after = Vec::new();
    for pressed in [true, false] {
        after = render_mail(vec![
            egui::Event::PointerMoved(test_pos),
            egui::Event::PointerButton {
                pos: test_pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(
        book.mail_password_draft, "my-draft-secret-16",
        "本地邮箱校验未通过时不应清空用户已输入的授权码草稿"
    );
    assert!(
        after.iter().any(|(t, _)| t.contains("163 邮箱") && t.contains("QQ 邮箱")),
        "服务商与邮箱后缀不匹配时应展示折行校验提示: {:?}",
        after.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
}
