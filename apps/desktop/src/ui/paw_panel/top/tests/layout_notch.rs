use super::*;

#[test]
fn panel_pin_keeps_the_top_panel_open_outside_and_can_be_released() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let mut panel = PawPanelState::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip = SafeClipboardService::start(false, || {});
    let now = Local::now();
    let mut render = |panel: &mut PawPanelState, cursor: Option<Pos2>, pressed: Option<bool>, dt: f32| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                });
            }
        }
        ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
            panel.render_top_fixed(ctx, TopFixedPawInput {
                now, settings: &settings, daily: &mut daily, pomo: Pomodoro::Idle,
                sedentary_secs: 0.0, weather: &weather, clip_svc: &clip,
                recent_otps: &[], media: None, lyrics: None, calendar: None,
                unreads: &[], active_bubble_kind: None, gesture_owns_click: false,
                is_top_fixed_mode: true, top_presents: false, placement,
                cursor_in_window: cursor, pointer_pressed: pressed == Some(true),
                pointer_down: pressed == Some(true), dt_anim: dt, life_time: 3.0,
            });
        })
    };

    panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);
    let mut frame = render(&mut panel, None, None, 0.05);
    for _ in 0..4 {
        frame = render(&mut panel, None, None, 0.05);
    }
    let gear = frame.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == "⚙" => Some(text.visual_bounding_rect().center()),
        _ => None,
    }).expect("expanded header should contain settings");
    let scale = stage_ui_scale(settings.stage_scale).min(1.08);
    let pin = gear - Vec2::new(23.0 * scale, 0.0);
    for pressed in [true, false] {
        render(&mut panel, Some(pin), Some(pressed), 0.05);
    }
    assert!(panel.stays_open_on_dismiss(), "the button beside settings must pin the panel");

    let outside = Pos2::new(4.0, screen.bottom() - 4.0);
    for _ in 0..5 {
        render(&mut panel, Some(outside), None, 0.1);
    }
    render(&mut panel, Some(outside), Some(true), 0.1);
    render(&mut panel, Some(outside), Some(false), 0.1);
    assert!(panel.stays_open_on_dismiss(), "using an area outside must preserve the pinned panel");

    for pressed in [true, false] {
        render(&mut panel, Some(pin), Some(pressed), 0.05);
    }
    assert!(!panel.stays_open_on_dismiss());
    for _ in 0..5 {
        render(&mut panel, Some(outside), None, 0.1);
    }
    assert!(!panel.open, "unpinning should restore automatic collapse");
}

#[test]
fn compact_top_capsule_has_no_straight_specular_highlight() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        ..Default::default()
    };
    let rect = Rect::from_min_size(Pos2::new(8.0, 3.0), Vec2::new(110.0, 30.0));
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let weather = WeatherPairSnapshot::default();
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &[],
        sys_bat: None,
        ai_quota_snapshot: None,
        ai_low_quota_acked: None,
        ai_selected_windows: None,
        ai_sessions_snapshot: None,
        ai_session_completed_acked: None,
        stock_snapshot: None,
        plugin_capsules: &[],
        toolbox_state: None,
    };
    for skin in [DesktopSkinPalette::mocha_night(), DesktopSkinPalette::mist_mica()] {
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_top_island_capsule(
                &painter, rect, &style, &skin, 0.0, 1.0, true, 1.0, 0.0,
                Local::now(), &settings, Pomodoro::Idle, None, None, None, &bag, &extras,
                None, None, 0.0, None, 0.0, false, 1.0,
            );
        });
        assert!(output.shapes.iter().any(|shape| matches!(shape.shape, egui::Shape::Text(_))));
        assert!(!output.shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::LineSegment { points: [start, end], .. } => {
                start.y < rect.top() + 3.0
                    && (end.y - start.y).abs() < 0.1
                    && (end.x - start.x).abs() > rect.width() * 0.5
            }
            _ => false,
        }));
    }
}

#[test]
fn top_fixed_panel_stays_open_on_escape_and_outside_click_during_ime() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: crate::config::PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(
        0.5,
        None,
        &[crate::shell::native_stage::MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);

    let key_press = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let mut run = |events, cursor, pointer_pressed| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now: Local::now(),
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
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down: pointer_pressed,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
            },
        );
        panel.open
    };

    assert!(run(vec![], None, false));
    assert!(
        run(
            vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("zhong".into())),
                key_press(Key::Escape),
            ],
            None,
            false,
        ),
        "Escape during IME preedit must not close TopFixed panel"
    );
    assert!(
        run(vec![], Some(Pos2::new(2.0, 2.0)), true),
        "Outside click during IME composition must not close TopFixed panel"
    );
    assert!(
        run(
            vec![
                egui::Event::Ime(egui::ImeEvent::Disabled),
                key_press(Key::Escape),
            ],
            None,
            false,
        ),
        "Escape on IME closing frame must not close TopFixed panel"
    );
    assert!(
        !run(vec![key_press(Key::Escape)], None, false),
        "Plain Escape after IME finishes should close TopFixed panel"
    );
}

#[test]
fn collapsed_capsule_file_drag_hover_opens_shelf_and_cancel_restores() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_default_tab: PawTab::Todo,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let bounds =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        active_tab: PawTab::Todo,
        ..Default::default()
    };
    let now = Local::now();

    let mut step = |panel: &mut PawPanelState,
                    hovered_files: Vec<egui::HoveredFile>,
                    dropped_files: Vec<egui::DroppedFile>,
                    t: f64| {
        let mut hit_count = 0usize;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(t),
                hovered_files,
                dropped_files,
                ..Default::default()
            },
            |ctx| {
                let frame = panel.render_top_fixed(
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
                        life_time: t as f32,
                    },
                );
                hit_count = frame.interactive_rects.len();
            },
        );
        hit_count
    };

    assert!(
        step(&mut panel, vec![], vec![], 0.0) > 0,
        "collapsed capsule must expose hit rect"
    );
    assert!(!panel.open);
    assert_eq!(panel.active_tab, PawTab::Todo);

    let hovered = vec![egui::HoveredFile {
        path: Some(std::path::PathBuf::from("C:/tmp/notes.pdf")),
        ..Default::default()
    }];
    assert!(step(&mut panel, hovered.clone(), vec![], 0.05) > 0);
    assert!(panel.open, "hovering OS files over collapsed capsule must open panel");
    assert_eq!(panel.active_tab, PawTab::Shelf);
    assert!(!panel.opened_by_hover);

    // Stay open while still hovering files
    assert!(step(&mut panel, hovered, vec![], 0.10) > 0);
    assert!(panel.open);
    assert_eq!(panel.active_tab, PawTab::Shelf);

    // Dragging away without dropping quietly collapses and restores previous tab
    assert!(step(&mut panel, vec![], vec![], 0.15) > 0);
    assert!(!panel.open, "cancelling file drag outside should collapse panel back");
    assert_eq!(panel.active_tab, PawTab::Todo);
}

#[test]
fn collapsed_capsule_file_drop_keeps_shelf_open() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_default_tab: PawTab::Todo,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let bounds =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        active_tab: PawTab::Todo,
        ..Default::default()
    };
    let now = Local::now();

    let mut step = |panel: &mut PawPanelState,
                    hovered_files: Vec<egui::HoveredFile>,
                    dropped_files: Vec<egui::DroppedFile>,
                    t: f64| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(t),
                hovered_files,
                dropped_files,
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
                        life_time: t as f32,
                    },
                );
            },
        );
    };

    step(
        &mut panel,
        vec![egui::HoveredFile {
            path: Some(std::path::PathBuf::from("C:/tmp/report.docx")),
            ..Default::default()
        }],
        vec![],
        0.05,
    );
    assert!(panel.open);
    assert_eq!(panel.active_tab, PawTab::Shelf);

    step(
        &mut panel,
        vec![],
        vec![egui::DroppedFile {
            path: Some(std::path::PathBuf::from("C:/tmp/report.docx")),
            ..Default::default()
        }],
        0.10,
    );
    assert!(panel.open);
    assert_eq!(panel.active_tab, PawTab::Shelf);

    // Subsequent idle frames after drop must keep Shelf open
    for i in 1..=4 {
        step(&mut panel, vec![], vec![], 0.10 + i as f64 * 0.1);
        assert!(panel.open, "Shelf must stay open after file drop");
        assert_eq!(panel.active_tab, PawTab::Shelf);
    }
}

#[test]
fn shrink_hover_guard_prevents_accidental_close_on_tall_to_short_tab_switch() {
    use crate::assist::safe_clipboard::SafeClipboardService;
    use crate::config::{PawAnchorMode, PawTab};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Default::default()
    };
    settings.stock_watch.enabled = true;
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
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
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.open_with_tab(Some(PawTab::Stock), PawTab::Stock);
    panel.opened_by_hover = true;

    let mut step = |panel: &mut PawPanelState, cursor: Option<Pos2>, t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
        }
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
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
                        cursor_in_window: cursor,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: t as f32,
                    },
                );
            },
        );
    };

    // 稳定展开股市页（高页面 ~256pt）
    let init_pos = Pos2::new(placement.paw_center_x_in_win, 120.0);
    for i in 0..8 {
        step(&mut panel, Some(init_pos), i as f64 * 0.025);
    }
    let tall_rect = panel.top_last_panel_rect.expect("stock panel rect");
    assert!(tall_rect.height() > 220.0, "tall stock rect={tall_rect:?}");

    // 鼠标停留在底部 Dock 位置，点击切换到较矮的音乐页（~158pt）
    let dock_pos = Pos2::new(tall_rect.center().x, tall_rect.bottom() - 12.0);
    step(&mut panel, Some(dock_pos), 0.25);
    let mut dummy_out = PawFrameOutput::default();
    panel.select_workbench_tab(PawTab::Music, &mut dummy_out);

    // 面板变矮后，鼠标静止在原底部位置 0.55 秒，不应误触自动收起
    for i in 0..22 {
        step(&mut panel, Some(dock_pos), 0.30 + i as f64 * 0.025);
    }
    let short_rect = panel.top_last_panel_rect.expect("music panel rect");
    assert!(
        short_rect.bottom() + 40.0 < tall_rect.bottom(),
        "music should be shorter than stock: short={short_rect:?}, tall={tall_rect:?}"
    );
    assert!(
        panel.open,
        "switching from tall tab to short tab must NOT auto-close while cursor stays in previous bottom Dock area"
    );

    // 主动将鼠标移出原高水位包络下方后，应正常自动收起
    let outside_pos = Pos2::new(tall_rect.center().x, tall_rect.bottom() + 40.0);
    for i in 0..20 {
        step(&mut panel, Some(outside_pos), 0.90 + i as f64 * 0.025);
    }
    assert!(
        !panel.open,
        "moving cursor outside high-water shrink guard must auto-close panel"
    );
}

#[test]
fn collapsed_capsule_drags_strictly_from_paw_orb_and_disables_orb_click() {
    use crate::config::{PawAnchorMode, PawTab, PawVisibility};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: false,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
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
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let mut run = |panel: &mut PawPanelState,
                   cursor: Option<Pos2>,
                   button: Option<(egui::PointerButton, bool)>,
                   t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some((btn, pressed)) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: btn,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut out = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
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
                        pointer_pressed: matches!(button, Some((egui::PointerButton::Primary, true))),
                        pointer_down: matches!(button, Some((egui::PointerButton::Primary, true))),
                        dt_anim: 0.025,
                        life_time: t as f32,
                    },
                );
            },
        );
        out
    };

    let init = run(&mut panel, None, None, 0.0);
    let cap = init.interactive_rects[0];
    let orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);
    let clock_pt = Pos2::new(cap.right() - 24.0, cap.center().y);

    // 1. 按压时钟/空白区不得触发胶囊拖动或右键弹弓
    let clock_pri = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Primary, true)), 0.05);
    assert!(
        clock_pri.paw_pressed_center_win.is_none(),
        "pressing clock area must NOT trigger capsule drag"
    );
    let _ = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Primary, false)), 0.08);
    assert!(!panel.open, "clicking collapsed capsule blank/clock area must NOT toggle panel");

    let clock_sec = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Secondary, true)), 0.12);
    assert!(
        clock_sec.paw_pressed_center_win.is_none(),
        "secondary pressing clock area must NOT trigger slingshot drag"
    );
    let _ = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Secondary, false)), 0.15);
    assert!(panel.show_context_menu, "right-clicking capsule outside orb still toggles context menu");
    panel.show_context_menu = false;

    // 2. 按压左侧百宝袋球必须正常发出拖动/弹弓信号
    let orb_pri = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Primary, true)), 0.20);
    assert!(orb_pri.paw_pressed_center_win.is_some());
    assert_eq!(orb_pri.paw_pressed_kind, Some(PawPressKind::Primary));
    let orb_rel = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Primary, false)), 0.23);
    assert!(!panel.open, "clicking paw orb must NOT toggle/open panel");
    assert!(
        !orb_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "clicking paw orb must NOT emit TogglePureCapsuleMode"
    );

    let orb_sec = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Secondary, true)), 0.28);
    assert!(orb_sec.paw_pressed_center_win.is_some());
    assert_eq!(orb_sec.paw_pressed_kind, Some(PawPressKind::Secondary));
    let _ = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Secondary, false)), 0.31);
}

#[test]
fn expanded_panel_drags_strictly_from_paw_orb_and_double_click_toggles_pure_mode() {
    use crate::config::{PawAnchorMode, PawTab, PawVisibility};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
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
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let mut run = |panel: &mut PawPanelState,
                   cursor: Option<Pos2>,
                   button: Option<(egui::PointerButton, bool)>,
                   pointer_down: bool,
                   gesture_owns_click: bool,
                   t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some((btn, pressed)) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: btn,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut out = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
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
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: matches!(button, Some((egui::PointerButton::Primary, true))),
                        pointer_down,
                        dt_anim: 0.025,
                        life_time: t as f32,
                    },
                );
            },
        );
        out
    };

    // 1. 收起态双击左侧百宝袋球触发 TogglePureCapsuleMode（单击不触发）
    let init = run(&mut panel, None, None, false, false, 0.0);
    let cap = init.interactive_rects[0];
    let cap_orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);
    let c1_press = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, 0.05);
    assert!(
        c1_press.paw_pressed_center_win.is_some(),
        "first press on collapsed paw orb at {cap_orb_pt:?} (cap={cap:?}, last_press_was_paw_orb={}) must register orb press",
        panel.last_press_was_paw_orb
    );
    let c1_rel = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, 0.08);
    assert!(
        !c1_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "first click on collapsed paw orb must NOT emit TogglePureCapsuleMode"
    );
    assert!(
        panel.last_paw_orb_click_at.is_some(),
        "first click release on collapsed paw orb must arm double-click timestamp (open={}, last_press_was_paw_orb={}, dragging_top_paw={}, cap={cap:?})",
        panel.open,
        panel.last_press_was_paw_orb,
        panel.dragging_top_paw
    );
    let c2_press = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, 0.14);
    assert!(
        c2_press.paw_pressed_center_win.is_some(),
        "second press on collapsed paw orb must register orb press (open={}, last_paw_orb_click_at={:?})",
        panel.open,
        panel.last_paw_orb_click_at
    );
    let c2_rel = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, 0.17);
    assert!(
        c2_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "second click on collapsed paw orb within 500ms must emit TogglePureCapsuleMode (open={}, last_paw_orb_click_at={:?}, cmds={:?})",
        panel.open,
        panel.last_paw_orb_click_at,
        c2_rel.commands
    );

    // 2. 展开态：非百宝袋区（顶栏空白、底部 Dock/页码条、卡片正文）均不得触发拖动；仅左上角百宝袋球触发拖动
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    panel.panel_t = 1.0;
    let _ = run(&mut panel, None, None, false, false, 0.25);
    let open_rect = panel.top_last_panel_rect.expect("expanded panel rect");

    let non_orb_points = [
        ("top blank header", Pos2::new(open_rect.center().x, open_rect.top() + 8.0), Vec2::new(0.0, 18.0)),
        ("card body", open_rect.center(), Vec2::new(16.0, 14.0)),
        ("bottom dock strip", Pos2::new(open_rect.center().x, open_rect.bottom() - 10.0), Vec2::new(18.0, -4.0)),
        ("bottom dock corner", Pos2::new(open_rect.left() + 36.0, open_rect.bottom() - 8.0), Vec2::new(18.0, -4.0)),
    ];
    let mut t = 0.30;
    for (label, pt, delta) in non_orb_points {
        let press_out = run(&mut panel, Some(pt), Some((egui::PointerButton::Primary, true)), true, false, t);
        t += 0.03;
        assert!(
            press_out.paw_pressed_center_win.is_none(),
            "pressing {label} on expanded panel must NOT initiate drag"
        );
        let drag_pt = pt + delta;
        let drag_out = run(&mut panel, Some(drag_pt), None, true, false, t);
        t += 0.03;
        assert!(
            drag_out.paw_pressed_center_win.is_none(),
            "dragging {label} on expanded panel must NOT initiate drag"
        );
        let _ = run(&mut panel, Some(drag_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
        t += 0.03;
    }
    assert!(panel.open, "panel must stay open across non-orb drag probes");

    // 3. 展开态按压左上角百宝袋球触发拖动，连续双击触发 TogglePureCapsuleMode
    let open_orb_pt = Pos2::new(open_rect.left() + 24.0, open_rect.top() + 19.0);
    let orb_p1 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, t);
    t += 0.03;
    assert!(orb_p1.paw_pressed_center_win.is_some());
    assert_eq!(orb_p1.paw_pressed_kind, Some(PawPressKind::Primary));
    let orb_r1 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
    t += 0.05;
    assert!(
        !orb_r1.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "single click on expanded paw orb must NOT emit TogglePureCapsuleMode"
    );
    let orb_p2 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, t);
    t += 0.03;
    assert!(orb_p2.paw_pressed_center_win.is_some());
    let orb_r2 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
    assert!(
        orb_r2.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "double click on expanded paw orb must emit TogglePureCapsuleMode"
    );

    // 4. 外层手势引擎路径 consume_paw_orb_double_click + collapse_for_pure_mode 防悬停秒重开
    let mut state = PawPanelState {
        open: true,
        opened_by_hover: true,
        ..Default::default()
    };
    state.note_paw_orb_press(true);
    assert!(!state.consume_paw_orb_double_click(), "first click records timestamp");
    state.note_paw_orb_press(false);
    state.note_paw_orb_press(true);
    assert!(
        !state.consume_paw_orb_double_click(),
        "non-orb press between clicks must reset double-click chain"
    );
    state.note_paw_orb_press(true);
    assert!(
        state.consume_paw_orb_double_click(),
        "second paw-orb click within 500ms must trigger double click"
    );
    state.collapse_for_pure_mode();
    assert!(!state.open);
    assert!(!state.opened_by_hover);
    assert!(
        state.hover_rearm_needed,
        "collapse_for_pure_mode must arm hover_rearm_needed so stationary cursor does not immediately reopen"
    );
}

#[test]
fn taskbar_docked_capsule_anchors_at_bottom_and_expands_panel_upward() {
    use crate::config::{PawAnchorMode, PawVisibility, Settings};
    use crate::shell::native_stage::{
        resolve_taskbar_docked_placement, MonitorWorkArea, TaskbarEdge, TaskbarGeometry,
    };

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::Taskbar,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        ..Default::default()
    };

    let monitor = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1032),
        scale_factor_x100: 100,
        primary: true,
    };
    let geom = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1260, 1612),
        alt_free_band_x: Some((120, 520)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let placement = resolve_taskbar_docked_placement(
        Some(&geom),
        &[monitor],
        Some(0),
        0.5,
        260.0,
        34.0,
        true,
        408.0,
        336.0,
        None,
    );
    assert!(placement.panel_opens_upward);

    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let mut run = |panel: &mut PawPanelState, t: f64| {
        let mut paw_out = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                paw_out = panel.render_top_fixed(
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
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.05,
                        life_time: t as f32,
                    },
                );
            },
        );
        paw_out
    };

    let collapsed = run(&mut panel, 0.1);
    let cap_r = collapsed.interactive_rects[0];
    assert!(
        cap_r.center().y > screen.height() - 56.0,
        "taskbar capsule must sit near bottom of canvas: cap={cap_r:?}, h={}",
        screen.height()
    );

    panel.open = true;
    let expanded = run(&mut panel, 0.2);
    let panel_r = expanded
        .interactive_rects
        .iter()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .copied()
        .expect("expanded panel rect");
    assert!(
        panel_r.bottom() <= cap_r.top() + 4.0 && panel_r.top() >= 0.0,
        "taskbar expanded panel must open UPWARD above capsule: panel={panel_r:?}, cap={cap_r:?}"
    );
}

#[test]
fn taskbar_upward_tab_switch_anchors_bottom_on_frame_one_without_teleport() {
    use crate::shell::native_stage::{
        resolve_taskbar_docked_placement, MonitorWorkArea, TaskbarEdge, TaskbarGeometry,
    };

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::Taskbar,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    settings.stock_watch.enabled = true;

    let monitor = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1032),
        scale_factor_x100: 100,
        primary: true,
    };
    let geom = TaskbarGeometry {
        taskbar_rect: (0, 1032, 1920, 1080),
        edge: TaskbarEdge::Bottom,
        free_band_x: (1260, 1612),
        alt_free_band_x: Some((120, 520)),
        scale_factor_x100: 100,
        auto_hide: false,
    };
    let placement = resolve_taskbar_docked_placement(
        Some(&geom),
        &[monitor],
        Some(0),
        0.5,
        260.0,
        34.0,
        true,
        436.0,
        360.0,
        None,
    );
    assert!(placement.panel_opens_upward);

    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        taskbar_capsule_max_w_pt: Some(220.0),
        ..Default::default()
    };

    let mut step = |panel: &mut PawPanelState, cursor: Option<Pos2>, t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
        }
        let mut paw_out = PawFrameOutput::default();
        let _ = ctx.run(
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
                        dt_anim: 0.025,
                        life_time: t as f32,
                    },
                );
            },
        );
        paw_out
    };

    // 先验证 taskbar_capsule_max_w_pt 主动截断超出任务栏空闲带的收起态胶囊宽度，再测量收起态胶囊顶边
    panel.taskbar_capsule_max_w_pt = Some(86.0);
    let _ = step(&mut panel, None, 0.0);
    let clamped_cap = panel.top_last_paw_rect.expect("clamped taskbar collapsed capsule");
    assert!(
        clamped_cap.width() <= 80.5,
        "taskbar capsule must actively clamp to taskbar_capsule_max_w_pt - 6: {clamped_cap:?}"
    );
    panel.taskbar_capsule_max_w_pt = Some(220.0);
    let _ = step(&mut panel, None, 0.025);
    let cap_rect = panel.top_last_paw_rect.expect("taskbar collapsed capsule");
    assert!(
        cap_rect.width() <= 220.0,
        "taskbar capsule must respect taskbar_capsule_max_w_pt: {cap_rect:?}"
    );
    let expected_bottom = cap_rect.top() - 6.0;

    // 展开高页签（股市）并核对首帧及稳定态底边严格贴合锚点
    panel.open_with_tab(Some(PawTab::Stock), PawTab::Stock);
    panel.opened_by_hover = true;
    let _ = step(&mut panel, Some(cap_rect.center()), 0.05);
    let stock_f1 = panel.top_last_panel_rect.expect("stock frame 1 rect");
    assert!(
        (stock_f1.bottom() - expected_bottom).abs() <= 0.5,
        "Stock frame 1 bottom must anchor cleanly without teleport: got={}, expected={expected_bottom}",
        stock_f1.bottom()
    );
    for i in 1..6 {
        let _ = step(&mut panel, Some(stock_f1.center()), 0.05 + i as f64 * 0.025);
    }
    let tall_rect = panel.top_last_panel_rect.expect("settled stock rect");
    assert!(tall_rect.height() > 220.0, "tall stock rect={tall_rect:?}");
    assert!((tall_rect.bottom() - expected_bottom).abs() <= 0.5);

    // 鼠标停在高页签原顶边附近，直接切到矮页签（音乐）
    let former_top_cursor = Pos2::new(tall_rect.center().x, tall_rect.top() + 10.0);
    let _ = step(&mut panel, Some(former_top_cursor), 0.25);
    let mut dummy_out = PawFrameOutput::default();
    panel.select_workbench_tab(PawTab::Music, &mut dummy_out);

    // 切到矮页签后的第一帧：底边必须零跳动贴合锚点
    let _ = step(&mut panel, Some(former_top_cursor), 0.275);
    let music_f1 = panel.top_last_panel_rect.expect("music frame 1 rect");
    assert!(
        (music_f1.bottom() - expected_bottom).abs() <= 0.5,
        "Music frame 1 after tall->short switch must NOT teleport vertically: got={}, expected={expected_bottom}, rect={music_f1:?}",
        music_f1.bottom()
    );
    assert!(
        music_f1.top() > tall_rect.top() + 40.0,
        "Music top edge must sit clearly lower than tall Stock top: music={music_f1:?}, stock={tall_rect:?}"
    );

    // 鼠标继续停留在高页签原顶边处 0.55s：向上高水位保护必须防止误收起
    for i in 0..22 {
        let _ = step(&mut panel, Some(former_top_cursor), 0.30 + i as f64 * 0.025);
        assert!(
            panel.open,
            "upward shrink guard must keep hover-opened taskbar panel open while cursor rests near former top edge (frame {i})"
        );
        let cur = panel.top_last_panel_rect.expect("music held rect");
        assert!((cur.bottom() - expected_bottom).abs() <= 0.5);
    }

    // 再由矮页签（音乐）直接切回高页签（股市）：首帧底边依然零跳动且命中每页缓存高度
    panel.select_workbench_tab(PawTab::Stock, &mut dummy_out);
    let _ = step(&mut panel, Some(former_top_cursor), 0.90);
    let stock_back_f1 = panel.top_last_panel_rect.expect("stock back frame 1 rect");
    assert!(
        (stock_back_f1.bottom() - expected_bottom).abs() <= 0.5,
        "Stock frame 1 after short->tall switch must NOT teleport vertically: got={}, expected={expected_bottom}, rect={stock_back_f1:?}",
        stock_back_f1.bottom()
    );
    assert!(
        (stock_back_f1.height() - tall_rect.height()).abs() <= 1.0,
        "returning to cached Stock tab must restore height on frame 1 without frame N+2 jump: back={}, prev={}",
        stock_back_f1.height(),
        tall_rect.height()
    );

    // 再次切矮并将鼠标主动移出原高水位顶边上方，确认保护解除后可正常自动收起
    panel.select_workbench_tab(PawTab::Music, &mut dummy_out);
    let _ = step(&mut panel, Some(former_top_cursor), 0.95);
    let outside_above = Pos2::new(tall_rect.center().x, (tall_rect.top() - 40.0).max(0.0));
    for i in 0..20 {
        let _ = step(&mut panel, Some(outside_above), 1.00 + i as f64 * 0.025);
    }
    assert!(
        !panel.open,
        "moving cursor outside upward shrink guard must auto-close hover-opened panel"
    );
}

#[test]
fn notch_mode_renders_flush_top_expands_visual_ears_collapses_slim_and_switches_cleanly() {
    use crate::config::{DesktopSkinPreset, PawAnchorMode, PawTopShape};
    use crate::shell::native_stage::{resolve_top_paw_canvas_with_shape, MonitorWorkArea};

    fn collect_mesh_x_bounds(shape: &egui::Shape, out: &mut Option<(f32, f32)>) {
        match shape {
            egui::Shape::Mesh(m) => {
                for v in &m.vertices {
                    assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
                    *out = Some(match *out {
                        Some((lo, hi)) => (lo.min(v.pos.x), hi.max(v.pos.x)),
                        None => (v.pos.x, v.pos.x),
                    });
                }
            }
            egui::Shape::Vec(children) => {
                for c in children {
                    collect_mesh_x_bounds(c, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let monitors = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let notch_placement = resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, true);
    let capsule_placement = resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, false);
    assert_eq!(notch_placement.win_w_pt, 604.0);
    assert_eq!(notch_placement.win_y_px, 0);
    assert_eq!(capsule_placement.win_w_pt, 564.0);

    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_top_shape: PawTopShape::Notch,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_top_auto_avoid: true,
        ..Default::default()
    };

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let run_once = |panel: &mut PawPanelState,
                    settings: &Settings,
                    daily: &mut DailyState,
                    placement: TopFixedPlacement,
                    t: f64|
     -> (egui::FullOutput, PawFrameOutput, Vec<crate::shell::backdrop::GlassBlurPiece>) {
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(placement.win_w_pt, placement.win_h_pt),
        );
        let mut paw_out = PawFrameOutput::default();
        let mut blur_pieces = Vec::new();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                crate::ui::theme::begin_glass_blur_frame(ctx);
                paw_out = panel.render_top_fixed(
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
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: t as f32,
                    },
                );
                blur_pieces = crate::ui::theme::take_glass_blur_pieces(ctx);
            },
        );
        (full, paw_out, blur_pieces)
    };

    // 1. Collapsed Notch renders flush at y == 0.0 and widens visual_extra_rects for ears.
    let (full_c, out_c, _) = run_once(&mut panel, &settings, &mut daily, notch_placement, 0.1);
    let hit_c = out_c.interactive_rects[0];
    let drawn_c = panel.top_last_paw_rect.expect("collapsed notch rect");
    assert!(
        drawn_c.min.y.abs() < 1e-3 && hit_c.min.y.abs() < 1e-3,
        "collapsed Notch must sit flush at y=0: drawn={drawn_c:?}, hit={hit_c:?}"
    );
    assert_eq!(out_c.visual_extra_rects.len(), 1);
    let ear_c = out_c.visual_extra_rects[0];
    assert!(
        ear_c.min.x <= drawn_c.min.x - crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE
            && ear_c.max.x >= drawn_c.max.x + crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE,
        "visual_extra_rects must widen HRGN bounds for collapsed notch ears: ear={ear_c:?}, drawn={drawn_c:?}"
    );
    let mut mesh_x = None;
    for cs in &full_c.shapes {
        collect_mesh_x_bounds(&cs.shape, &mut mesh_x);
    }
    let (mx0, mx1) = mesh_x.expect("collapsed notch must emit mesh geometry");
    assert!(
        mx0 < drawn_c.min.x - 4.0 && mx1 > drawn_c.max.x + 4.0,
        "collapsed notch ears must extend beyond paw_rect unclipped: mesh=({mx0}, {mx1}), drawn={drawn_c:?}"
    );

    // 2. Slim avoidance mode collapses flare to 0 and keeps y == 0.0 flush with no ear expansion.
    panel.set_top_avoid_overlap(true);
    let (full_slim, out_slim, _) =
        run_once(&mut panel, &settings, &mut daily, notch_placement, 0.2);
    assert!(panel.is_top_avoid_slim());
    let slim_drawn = panel.top_last_paw_rect.expect("slim notch rect");
    assert!(slim_drawn.min.y.abs() < 1e-3, "slim notch must remain flush at y=0");
    assert!(
        out_slim.visual_extra_rects.is_empty(),
        "slim avoidance bar must collapse flare to 0 with zero ear HRGN expansion: {:?}",
        out_slim.visual_extra_rects
    );
    let mut slim_mesh_x = None;
    for cs in &full_slim.shapes {
        collect_mesh_x_bounds(&cs.shape, &mut slim_mesh_x);
    }
    if let Some((sx0, sx1)) = slim_mesh_x {
        assert!(
            sx0 >= slim_drawn.min.x - 2.0 && sx1 <= slim_drawn.max.x + 2.0,
            "slim avoidance bar must not protrude ears: mesh=({sx0}, {sx1}), rect={slim_drawn:?}"
        );
    }
    panel.set_top_avoid_overlap(false);

    // 3. Expanded Notch renders flush at y == 0.0 across all skins; default blur OFF records 0 pieces,
    //    and explicitly enabling blur records body + ear blur pieces cleanly.
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    for (idx, preset) in DesktopSkinPreset::ALL.into_iter().enumerate() {
        settings.desktop_skin = preset;
        settings.desktop_skin_blur_override = None;
        let (_, out_e, blur_default) = run_once(
            &mut panel,
            &settings,
            &mut daily,
            notch_placement,
            0.3 + idx as f64 * 0.05,
        );
        assert!(
            blur_default.is_empty(),
            "default blur OFF should record 0 blur pieces on {preset:?}, got {}",
            blur_default.len()
        );
        let pr = panel.top_last_panel_rect.expect("expanded notch panel rect");
        assert!(
            pr.min.y.abs() < 1e-3,
            "expanded Notch panel must sit flush at y=0 for {preset:?}: {pr:?}"
        );
        assert!(
            out_e.visual_extra_rects.iter().any(|er| {
                er.min.x <= pr.min.x - crate::ui::notch_shape::NOTCH_EXPANDED_FLARE
                    && er.max.x >= pr.max.x + crate::ui::notch_shape::NOTCH_EXPANDED_FLARE
            }),
            "expanded Notch must widen visual_extra_rects for 17.6pt ears on {preset:?}: {:?}, panel={pr:?}",
            out_e.visual_extra_rects
        );
        if matches!(
            preset,
            DesktopSkinPreset::MistMica
                | DesktopSkinPreset::MochaNight
                | DesktopSkinPreset::FluidCloud
                | DesktopSkinPreset::LiquidGlass
        ) {
            settings.desktop_skin_blur_override = Some(true);
            let (_, _, blur_e) = run_once(
                &mut panel,
                &settings,
                &mut daily,
                notch_placement,
                0.32 + idx as f64 * 0.05,
            );
            assert!(
                blur_e.len() >= 3,
                "frosted/glass/fluid Notch must record body + ear blur pieces when blur enabled on {preset:?}, got {}",
                blur_e.len()
            );
        }
    }
    settings.desktop_skin_blur_override = None;

    // 4. Switching back to Capsule restores top gap and clears visual_extra_rects cleanly.
    panel.close();
    settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
    settings.paw_top_shape = PawTopShape::Capsule;
    let (_, out_cap, _) = run_once(&mut panel, &settings, &mut daily, capsule_placement, 1.0);
    let cap_drawn = panel.top_last_paw_rect.expect("capsule rect");
    assert!(
        cap_drawn.min.y >= 2.5,
        "Capsule mode must restore floating top pad (~3pt), got {cap_drawn:?}"
    );
    assert!(
        out_cap.visual_extra_rects.is_empty(),
        "Capsule mode must emit zero visual_extra_rects: {:?}",
        out_cap.visual_extra_rects
    );
}

#[test]
fn hovering_collapsed_paw_orb_does_not_hover_expand_and_allows_double_click() {
    use crate::config::{PawAnchorMode, PawTab, PawVisibility};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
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
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let mut run = |panel: &mut PawPanelState,
                   cursor: Option<Pos2>,
                   button: Option<(egui::PointerButton, bool)>,
                   dt: f32,
                   t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some((btn, pressed)) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: btn,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut out = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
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
                        pointer_pressed: matches!(
                            button,
                            Some((egui::PointerButton::Primary, true))
                        ),
                        pointer_down: matches!(button, Some((egui::PointerButton::Primary, true))),
                        dt_anim: dt,
                        life_time: t as f32,
                    },
                );
            },
        );
        out
    };

    let init = run(&mut panel, None, None, 0.025, 0.0);
    let cap = init.interactive_rects[0];
    let orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);

    // 1. 悬停猫爪球 210ms（< 320ms）不抢手弹开，保证快双击稳定命中并切换纯胶囊模式
    for i in 1..=6 {
        let _ = run(&mut panel, Some(orb_pt), None, 0.035, i as f64 * 0.035);
    }
    assert!(
        !panel.open,
        "briefly hovering collapsed paw orb (< 320ms) must keep capsule collapsed for double-click"
    );

    let _ = run(
        &mut panel,
        Some(orb_pt),
        Some((egui::PointerButton::Primary, true)),
        0.025,
        0.24,
    );
    let r1 = run(
        &mut panel,
        Some(orb_pt),
        Some((egui::PointerButton::Primary, false)),
        0.025,
        0.27,
    );
    assert!(
        !r1.commands
            .iter()
            .any(|c| matches!(c, StageCommand::TogglePureCapsuleMode))
    );
    let _ = run(
        &mut panel,
        Some(orb_pt),
        Some((egui::PointerButton::Primary, true)),
        0.025,
        0.33,
    );
    let r2 = run(
        &mut panel,
        Some(orb_pt),
        Some((egui::PointerButton::Primary, false)),
        0.025,
        0.36,
    );
    assert!(
        r2.commands
            .iter()
            .any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
        "fast double-click on collapsed paw orb must emit TogglePureCapsuleMode, got {:?}",
        r2.commands
    );

    // 2. 持续悬停猫爪球 >= 320ms（无点击）平滑恢复自动展开面板
    panel.hover_rearm_needed = false;
    let mut t = 0.50;
    for _ in 0..10 {
        let _ = run(&mut panel, Some(orb_pt), None, 0.035, t);
        t += 0.035;
    }
    assert!(
        panel.open,
        "resting cursor on collapsed paw orb for >= 320ms must still hover-expand panel"
    );

    // 3. 收起后移到胶囊右侧时钟/组件区悬停 210ms（>= 180ms）保持轻快展开
    panel.close();
    panel.panel_t = 0.0;
    panel.hover_rearm_needed = false;
    let clock_pt = Pos2::new(cap.right() - 20.0, cap.center().y);
    for _ in 0..6 {
        let _ = run(&mut panel, Some(clock_pt), None, 0.035, t);
        t += 0.035;
    }
    assert!(
        panel.open,
        "hovering non-orb capsule body/clock area must still hover-expand swiftly at 180ms"
    );
}

#[test]
fn paw_orb_double_click_survives_delayed_wm_lbuttonup_after_gesture_release() {
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    // 回归测试：真实 Windows 上 GetAsyncKeyState 往往比 WM_LBUTTONUP 早一帧松手，
    // 外层 PawGestureState 会先调用 consume_paw_orb_double_click() 消费第一击并回到 Idle；
    // 下一帧 WM_LBUTTONUP 到达 egui（此时 gesture_owns_click == false）时，
    // 收起态/展开态的兜底释放路径绝不可因 last_press_was_paw_orb 已被取走而清空 last_paw_orb_click_at。
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_capsule_hover_expand: true,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let now = Local::now();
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

    let mut run = |panel: &mut PawPanelState,
                   cursor: Option<Pos2>,
                   button: Option<(egui::PointerButton, bool)>,
                   gesture_owns: bool,
                   t: f64| {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(placement.win_w_pt, placement.win_h_pt),
            )),
            time: Some(t),
            predicted_dt: 1.0 / 60.0,
            ..Default::default()
        };
        if let Some(pos) = cursor {
            raw.events.push(egui::Event::PointerMoved(pos));
            if let Some((btn, pressed)) = button {
                raw.events.push(egui::Event::PointerButton {
                    pos,
                    button: btn,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut out = PawFrameOutput::default();
        let _ = ctx.run(raw, |egui_ctx| {
            out = panel.render_top_fixed(
                egui_ctx,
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
                    gesture_owns_click: gesture_owns,
                    is_top_fixed_mode: true,
                    top_presents: false,
                    placement,
                    cursor_in_window: cursor,
                    pointer_pressed: matches!(button, Some((egui::PointerButton::Primary, true))),
                    pointer_down: matches!(button, Some((egui::PointerButton::Primary, true))),
                    dt_anim: 1.0 / 60.0,
                    life_time: t as f32,
                },
            );
        });
        out
    };

    // --- A. 收起态：模拟硬件早一帧松手 + 下一帧延迟 WM_LBUTTONUP ---
    let init = run(&mut panel, None, None, false, 0.0);
    let cap = init.interactive_rects[0];
    let cap_orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);

    let p1 = run(
        &mut panel,
        Some(cap_orb_pt),
        Some((egui::PointerButton::Primary, true)),
        false,
        0.05,
    );
    assert!(p1.paw_pressed_center_win.is_some());
    assert!(panel.last_press_was_paw_orb);

    // 硬件按键先松手：外层 floating_paw 消费第一击，记录时间戳并回到 Idle
    assert!(!panel.consume_paw_orb_double_click());
    assert!(panel.last_paw_orb_click_at.is_some());

    // 下一帧延迟 WM_LBUTTONUP 到达 egui（此时 gesture_owns_click == false）
    let late_r1 = run(
        &mut panel,
        Some(cap_orb_pt),
        Some((egui::PointerButton::Primary, false)),
        false,
        0.07,
    );
    assert!(
        !late_r1
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::TogglePureCapsuleMode))
    );
    assert!(
        panel.last_paw_orb_click_at.is_some(),
        "delayed WM_LBUTTONUP in collapsed state must NOT wipe armed first-click timestamp"
    );

    // 第二击按下并由外层硬件松手结算 -> 必须成功触发双击
    let p2 = run(
        &mut panel,
        Some(cap_orb_pt),
        Some((egui::PointerButton::Primary, true)),
        false,
        0.16,
    );
    assert!(p2.paw_pressed_center_win.is_some());
    assert!(
        panel.consume_paw_orb_double_click(),
        "second click on collapsed paw orb must complete double-click after delayed WM_LBUTTONUP"
    );

    // --- B. 展开态：同样模拟硬件早一帧松手 + 下一帧延迟 WM_LBUTTONUP ---
    panel.collapse_for_pure_mode();
    panel.open_with_tab(Some(PawTab::Weather), PawTab::Music);
    panel.panel_t = 1.0;
    let exp_init = run(&mut panel, None, None, false, 0.30);
    let panel_rect = exp_init.interactive_rects[0];
    let exp_orb_pt = Pos2::new(panel_rect.left() + 24.0, panel_rect.top() + 21.0);

    let ep1 = run(
        &mut panel,
        Some(exp_orb_pt),
        Some((egui::PointerButton::Primary, true)),
        false,
        0.35,
    );
    assert!(ep1.paw_pressed_center_win.is_some());
    assert!(panel.last_press_was_paw_orb);

    assert!(!panel.consume_paw_orb_double_click());
    assert!(panel.last_paw_orb_click_at.is_some());

    let late_er1 = run(
        &mut panel,
        Some(exp_orb_pt),
        Some((egui::PointerButton::Primary, false)),
        false,
        0.37,
    );
    assert!(
        !late_er1
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::TogglePureCapsuleMode))
    );
    assert!(
        panel.last_paw_orb_click_at.is_some(),
        "delayed WM_LBUTTONUP in expanded state must NOT wipe armed first-click timestamp"
    );

    let ep2 = run(
        &mut panel,
        Some(exp_orb_pt),
        Some((egui::PointerButton::Primary, true)),
        false,
        0.46,
    );
    assert!(ep2.paw_pressed_center_win.is_some());
    assert!(
        panel.consume_paw_orb_double_click(),
        "second click on expanded paw orb must complete double-click after delayed WM_LBUTTONUP"
    );
}
