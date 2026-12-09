use super::*;
use crate::assist::ai_sessions::{
    AgentProvider, SessionKey, SessionNotice, SessionNoticeKind as Kind, SessionPhase,
    SessionTransition,
};
use crate::config::DesktopSkinPreset;
use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
use crate::ui::paw_panel::ai_notices::{AiNoticePopover, AiNoticeVisibility};

fn has_text(shapes: &[egui::epaint::ClippedShape], part: &str) -> bool {
    fn check(shape: &egui::Shape, part: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text().contains(part),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| check(shape, part)),
            _ => false,
        }
    }
    shapes.iter().any(|shape| check(&shape.shape, part))
}

#[test]
fn ai_preview_wakes_the_slim_capsule_without_opening_and_click_keeps_its_question() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_treasure_bag_events: true,
        paw_capsule_hover_expand: true,
        paw_top_auto_avoid: true,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1280, 900),
            scale_factor_x100: 150,
            primary: true,
        }],
    );
    let bounds = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(placement.win_w_pt, placement.win_h_pt),
    );
    let weather = WeatherPairSnapshot::default();
    let clips = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut time = 0.0;
    let mut run = |panel: &mut PawPanelState, cursor: Option<Pos2>, button: Option<bool>| {
        time += 0.1;
        let mut events = cursor
            .into_iter()
            .map(egui::Event::PointerMoved)
            .collect::<Vec<_>>();
        if let Some((pos, pressed)) = cursor.zip(button) {
            events.push(egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(time),
                events,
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
                        clip_svc: &clips,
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
                        pointer_pressed: button == Some(true),
                        pointer_down: button == Some(true),
                        dt_anim: 0.1,
                        life_time: time as f32,
                    },
                );
            },
        );
        (full, out)
    };
    let session_key = SessionKey::new(AgentProvider::ClaudeCode, "test-session");
    let question =
        SessionNotice::new(Kind::Question, Some("prompt-42"), Some("request-42")).with_text(Some(
            &format!("要保留现有配置吗？{}", "混合路径 /case/🐾 ".repeat(80)),
        ));
    let key = question.exact_key(&session_key).unwrap();
    let transition = SessionTransition {
        key: session_key,
        title: "示例".into(),
        project_name: String::new(),
        from: SessionPhase::Running,
        to: SessionPhase::Blocked,
        reason: None,
        notice: None,
        timestamp_ts: now.timestamp(),
    };

    for pure in [false, true] {
        let mut panel = PawPanelState {
            pure_capsule_mode: pure,
            ..Default::default()
        };
        panel.set_top_avoid_overlap(true);
        for _ in 0..3 {
            run(&mut panel, None, None);
        }
        assert!(panel.is_top_avoid_slim());
        assert!(panel.ai_notices.receive(
            key.clone(),
            &transition,
            question.clone(),
            None,
            AiNoticeVisibility {
                preview: true,
                explicit_summary: true,
            },
            now.timestamp()
        ));
        panel.reminder_dispatch_key = Some(key.clone());
        let (frame, out) = run(&mut panel, None, None);
        assert!(has_text(&frame.shapes, "Claude Code 等你回复"));
        assert!(!panel.is_top_avoid_slim());
        let point = out.interactive_rects[0].center();
        for _ in 0..4 {
            run(&mut panel, Some(point), None);
        }
        assert!(
            !panel.open,
            "hovering an AI banner must leave the bag collapsed"
        );
        run(&mut panel, Some(point), Some(true));
        run(&mut panel, Some(point), Some(false));
        assert!(
            matches!(&panel.ai_notices.popover, Some(AiNoticePopover::Detail(id)) if id == &key)
        );
        let (details, out) = run(&mut panel, Some(point), None);
        assert!(has_text(&details.shapes, "返回提醒"));
        assert!(
            out.interactive_rects.len() > 1,
            "popover must take native pointer hits"
        );
        assert!(!panel.open);
    }
}

#[test]
fn ai_popover_uses_dark_skin_buttons_mutual_exclusion_and_full_width_hit_when_zero_badge() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        desktop_skin: DesktopSkinPreset::FluidCloud,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_treasure_bag_events: true,
        paw_capsule_hover_expand: true,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1280, 900),
            scale_factor_x100: 150,
            primary: true,
        }],
    );
    let bounds = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(placement.win_w_pt, placement.win_h_pt),
    );
    let weather = WeatherPairSnapshot::default();
    let clips = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut time = 0.0;
    let mut run = |panel: &mut PawPanelState, cursor: Option<Pos2>, button: Option<bool>| {
        time += 0.1;
        let mut events = cursor
            .into_iter()
            .map(egui::Event::PointerMoved)
            .collect::<Vec<_>>();
        if let Some((pos, pressed)) = cursor.zip(button) {
            events.push(egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(time),
                events,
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
                        clip_svc: &clips,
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
                        pointer_pressed: button == Some(true),
                        pointer_down: button == Some(true),
                        dt_anim: 0.1,
                        life_time: time as f32,
                    },
                );
            },
        );
        (full, out)
    };

    let session_key = SessionKey::new(AgentProvider::Codex, "dark-skin-session");
    let done = SessionNotice::new(Kind::Completed, Some("turn-1"), None)
        .with_text(Some("暗色皮肤按钮与右侧命中区测试。"));
    let key = done.exact_key(&session_key).unwrap();
    let transition = SessionTransition {
        key: session_key,
        title: "测试任务".into(),
        project_name: String::new(),
        from: SessionPhase::Running,
        to: SessionPhase::Completed,
        reason: None,
        notice: None,
        timestamp_ts: now.timestamp(),
    };

    let mut panel = PawPanelState {
        notice_popover_open: true,
        ..Default::default()
    };
    assert!(panel.ai_notices.receive(
        key.clone(),
        &transition,
        done,
        None,
        AiNoticeVisibility {
            preview: true,
            explicit_summary: true,
        },
        now.timestamp()
    ));
    panel.reminder_dispatch_key = Some(key.clone());

    let (_, out0) = run(&mut panel, None, None);
    let capsule = out0.interactive_rects[0];
    // With ai_notice_count == 0, clicking just left of the dismiss button (36pt from right)
    // must hit ai_notice_summary cleanly with no dead gutter.
    let near_right_summary = Pos2::new(capsule.right() - 36.0, capsule.center().y);
    run(&mut panel, Some(near_right_summary), Some(true));
    run(&mut panel, Some(near_right_summary), Some(false));
    assert!(
        matches!(&panel.ai_notices.popover, Some(AiNoticePopover::Detail(id)) if id == &key),
        "area next to dismiss button on zero-badge AI banner must open detail popover"
    );
    assert!(
        !panel.notice_popover_open,
        "opening AI notice popover must close legacy notice_popover_open"
    );

    // Render popover in FluidCloud dark skin and assert zero light-cream button fills bleed through.
    panel.ai_notices.popover = Some(AiNoticePopover::List);
    let (list_frame, _) = run(&mut panel, None, None);
    fn has_light_cream_rect(shapes: &[egui::epaint::ClippedShape]) -> bool {
        fn check(shape: &egui::Shape) -> bool {
            match shape {
                egui::Shape::Rect(r) if r.fill.a() > 200 => {
                    // Reject light cream WARM_SURFACE / CREAM_CARD fills on dark skin.
                    r.fill.r() > 220 && r.fill.g() > 210 && r.fill.b() > 195
                }
                egui::Shape::Vec(v) => v.iter().any(check),
                _ => false,
            }
        }
        shapes.iter().any(|s| check(&s.shape))
    }
    assert!(
        !has_light_cream_rect(&list_frame.shapes),
        "AI notice list popover on FluidCloud dark skin must never paint light-cream egui default buttons"
    );
}

#[test]
fn ai_banner_dismiss_button_clears_active_notice_immediately_without_waiting() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        desktop_skin: DesktopSkinPreset::FluidCloud,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_treasure_bag_events: true,
        paw_capsule_hover_expand: true,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1280, 900),
            scale_factor_x100: 150,
            primary: true,
        }],
    );
    let bounds = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(placement.win_w_pt, placement.win_h_pt),
    );
    let weather = WeatherPairSnapshot::default();
    let clips = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut time = 0.0;
    let mut run = |panel: &mut PawPanelState, cursor: Option<Pos2>, button: Option<bool>| {
        time += 0.1;
        let mut events = cursor
            .into_iter()
            .map(egui::Event::PointerMoved)
            .collect::<Vec<_>>();
        if let Some((pos, pressed)) = cursor.zip(button) {
            events.push(egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(time),
                events,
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
                        clip_svc: &clips,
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
                        pointer_pressed: button == Some(true),
                        pointer_down: button == Some(true),
                        dt_anim: 0.1,
                        life_time: time as f32,
                    },
                );
            },
        );
        (full, out)
    };

    for pure in [false, true] {
        let session_key = SessionKey::new(AgentProvider::Codex, format!("dismiss-session-{pure}"));
        let done = SessionNotice::new(Kind::Completed, Some("turn-dismiss"), None)
            .with_text(Some("生成猫咪动作动图"));
        let key = done.exact_key(&session_key).unwrap();
        let transition = SessionTransition {
            key: session_key,
            title: "生成猫咪动作动图".into(),
            project_name: String::new(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            notice: None,
            timestamp_ts: now.timestamp(),
        };

        let mut panel = PawPanelState {
            pure_capsule_mode: pure,
            ..Default::default()
        };
        assert!(panel.ai_notices.receive(
            key.clone(),
            &transition,
            done,
            None,
            AiNoticeVisibility {
                preview: true,
                explicit_summary: true,
            },
            now.timestamp()
        ));
        panel.reminder_dispatch_key = Some(key.clone());
        panel.ai_notices.popover = Some(AiNoticePopover::Detail(key.clone()));

        let _ = run(&mut panel, None, None);
        let (frame0, out0) = run(&mut panel, None, None);
        assert!(
            has_text(&frame0.shapes, "Codex 已完成"),
            "expected AI notice banner text to render (pure={pure})"
        );
        let capsule = out0.interactive_rects[0];
        let dismiss_pt = Pos2::new(capsule.right() - 18.0, capsule.center().y);

        run(&mut panel, Some(dismiss_pt), Some(true));
        let (_, release_out) = run(&mut panel, Some(dismiss_pt), Some(false));

        assert!(
            release_out.commands.iter().any(|cmd| matches!(
                cmd,
                StageCommand::DismissReminder { id } if id == &key
            )),
            "clicking AI notice dismiss button must emit StageCommand::DismissReminder"
        );
        assert!(
            panel.reminder_dispatch_key.is_none(),
            "dismiss button must clear active reminder_dispatch_key immediately"
        );
        assert!(
            panel.ai_notices.popover.is_none(),
            "dismiss button must close matching detail popover"
        );
        assert!(
            panel.ai_notices.hold_key.is_none(),
            "dismiss button must release banner hold_key"
        );
        assert!(!panel.open, "dismissing AI banner must not open Paw Bag");

        let (after_frame, _) = run(&mut panel, None, None);
        assert!(
            !has_text(&after_frame.shapes, "Codex 已完成"),
            "AI notice banner must disappear immediately on the next frame"
        );
    }
}
