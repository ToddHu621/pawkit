mod daily_tab_tests {
    use super::super::*;
    use crate::config::DesktopSkinPreset;
    use chrono::TimeZone;

    type TextRect = (String, Rect);
    type PaintedRect = (Rect, Color32, Stroke);
    type CollectedShapes = (Vec<TextRect>, Vec<PaintedRect>);

    fn collect_texts_and_rects(shapes: &[egui::epaint::ClippedShape]) -> CollectedShapes {
        fn visit(
            shape: &egui::Shape,
            texts: &mut Vec<(String, Rect)>,
            rects: &mut Vec<(Rect, Color32, Stroke)>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    texts.push((
                        t.galley.text().to_owned(),
                        t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                    ));
                }
                egui::Shape::Rect(r) => rects.push((r.rect, r.fill, r.stroke)),
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit(child, texts, rects);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        let mut rects = Vec::new();
        for cs in shapes {
            visit(&cs.shape, &mut texts, &mut rects);
        }
        (texts, rects)
    }

    fn assert_opaque_inner_strokes(rects: &[(Rect, Color32, Stroke)]) {
        for &(rect, _, stroke) in rects {
            if stroke.width > 0.0 && rect.width() >= 22.0 && rect.width() < 360.0 {
                assert!(
                    stroke.width >= 0.99 && stroke.color.a() == 255,
                    "rect_stroke invariant violated: rect={rect:?} stroke={stroke:?}",
                );
            }
        }
    }

    #[test]
    fn focus_tab_idle_and_active_copy_commands_and_invariants() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 28, 0)
            .single()
            .unwrap();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(
            &Settings::default(),
            now,
            0.0,
            &[],
            None,
            &[],
            None,
            true,
            true,
        );

        for width in [310.0_f32, 348.0] {
            for preset in [
                DesktopSkinPreset::ClassicBlack,
                DesktopSkinPreset::WarmPorcelain,
                DesktopSkinPreset::MistMica,
                DesktopSkinPreset::FluidCloud,
            ] {
                let ctx = egui::Context::default();
                crate::ui::theme::install_fonts_and_theme(&ctx);
                let settings = Settings {
                    desktop_skin: preset,
                    paw_reduce_motion: true,
                    focus_default_mins: 45,
                    focus_break_mins: 10,
                    ..Settings::default()
                };
                let mut daily = DailyState::default();
                let mut panel = PawPanelState::default();
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));

                let mut render_focus = |pomo: Pomodoro, events: Vec<egui::Event>| {
                    let mut used_h = 0.0_f32;
                    let mut cmds = Vec::new();
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            set_active_drawer_scale(ctx, 1.0);
                            set_desktop_skin(
                                ctx,
                                resolve_effective_desktop_skin(ctx, &settings, 14 * 60, false),
                            );
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ctx, |ui| {
                                    let resp = ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(4.5, 3.0);
                                        let body = PawPanelBodyData {
                                            now,
                                            settings: &settings,
                                            daily: &mut daily,
                                            pomo,
                                            sedentary_secs: 0.0,
                                            weather: &weather,
                                            clip_svc: &clip_svc,
                                            recent_otps: &[],
                                            media: None,
                                            lyrics: None,
                                            calendar: None,
                                            bag: &bag,
                                            unreads_count: 0,
                                        };
                                        let mut frame_out = PawFrameOutput::default();
                                        panel.render_tab_focus(ui, &body, &mut frame_out);
                                        cmds = frame_out.commands;
                                    });
                                    used_h = resp.response.rect.height();
                                });
                        },
                    );
                    (used_h, out.shapes, cmds)
                };

                // 1. 空闲态：不显示「已用」与「番茄专注」，CTA 实心按钮零描边；左下显示快捷时长预设
                let (used_h, shapes, _) = render_focus(Pomodoro::Idle, vec![]);
                assert!(used_h <= 113.0, "width={width} skin={preset:?} focus height {used_h}");
                let (labels, rects) = collect_texts_and_rects(&shapes);
                assert_opaque_inner_strokes(&rects);
                for forbidden in ["已用", "已专注", "番茄专注", "−", "+"] {
                    assert!(
                        !labels.iter().any(|(t, _)| t.contains(forbidden)),
                        "idle focus must not contain {forbidden:?}: {labels:?}"
                    );
                }
                for expected in [
                    "待开始",
                    "45:00",
                    "专注",
                    "休息",
                    "开始专注",
                    "共 45 分钟",
                    "25分",
                    "45分",
                    "60分",
                ] {
                    let r = labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let preset60_rect = labels.iter().find(|(t, _)| t == "60分").unwrap().1;
                let total_rect = labels.iter().find(|(t, _)| t == "共 45 分钟").unwrap().1;
                assert!(
                    preset60_rect.right() < total_rect.left(),
                    "presets must not overlap total duration at width={width}: {preset60_rect:?} vs {total_rect:?}"
                );
                let start_center = labels
                    .iter()
                    .find(|(t, _)| t == "开始专注")
                    .unwrap()
                    .1
                    .center();
                let start_rect = rects
                    .iter()
                    .find(|(rect, fill, _)| fill.a() == 255 && rect.contains(start_center))
                    .expect("开始专注 should have solid opaque CTA pill");
                assert_eq!(start_rect.2.width, 0.0, "开始专注 must have Stroke::NONE");
                let start_cta_rect = start_rect.0;

                // 点击「60分」预设应发出 SetFocusDuration { is_break: false, mins: 60 }
                let preset60_pos = preset60_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset60_pos),
                        egui::Event::PointerButton {
                            pos: preset60_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, preset60_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset60_pos),
                        egui::Event::PointerButton {
                            pos: preset60_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    preset60_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 60
                        }
                    )),
                    "clicking 60分 should emit SetFocusDuration(false, 60): {preset60_cmds:?}"
                );

                // 悬停大倒计时显现「−」「+」，点击 + (45->50) 与 − (45->40)，滚轮上滚 (45->50)
                let clock_rect = labels.iter().find(|(t, _)| t == "45:00").unwrap().1;
                let clock_center = clock_rect.center();
                let (hover_h, hover_shapes, _) =
                    render_focus(Pomodoro::Idle, vec![egui::Event::PointerMoved(clock_center)]);
                assert!(hover_h <= 113.0, "hovered idle focus height {hover_h}");
                let (hover_labels, hover_rects) = collect_texts_and_rects(&hover_shapes);
                assert_opaque_inner_strokes(&hover_rects);
                let minus_rect = hover_labels
                    .iter()
                    .find(|(t, _)| t == "−")
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("hovering clock should reveal −: {hover_labels:?}"));
                let plus_rect = hover_labels
                    .iter()
                    .find(|(t, _)| t == "+")
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("hovering clock should reveal +: {hover_labels:?}"));
                for (name, r) in [("−", minus_rect), ("+", plus_rect)] {
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "stepper {name:?} clipped at width={width}: {r:?}"
                    );
                    assert!(
                        r.right() < start_cta_rect.left(),
                        "stepper {name:?} must not overlap CTA at width={width}: {r:?} vs {start_cta_rect:?}"
                    );
                }

                let plus_pos = plus_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(plus_pos),
                        egui::Event::PointerButton {
                            pos: plus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, plus_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(plus_pos),
                        egui::Event::PointerButton {
                            pos: plus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    plus_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 50
                        }
                    )),
                    "clicking + should emit SetFocusDuration(false, 50): {plus_cmds:?}"
                );

                let minus_pos = minus_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(minus_pos),
                        egui::Event::PointerButton {
                            pos: minus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, minus_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(minus_pos),
                        egui::Event::PointerButton {
                            pos: minus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    minus_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 40
                        }
                    )),
                    "clicking − should emit SetFocusDuration(false, 40): {minus_cmds:?}"
                );

                super::super::super::clear_panel_wheel_owned(&ctx);
                let (_, _, wheel_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(clock_center),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Line,
                            delta: Vec2::new(0.0, 1.0),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    super::super::super::is_panel_wheel_owned(&ctx),
                    "hovering clock with wheel should mark panel wheel owned"
                );
                assert!(
                    wheel_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 50
                        }
                    )),
                    "scrolling up on clock should emit SetFocusDuration(false, 50): {wheel_cmds:?}"
                );

                // 切换「休息」标签、校验休息预设并点击「15分」与「开始休息」
                let break_tab_pos = labels.iter().find(|(t, _)| t == "休息").unwrap().1.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(break_tab_pos),
                        egui::Event::PointerButton {
                            pos: break_tab_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(break_tab_pos),
                        egui::Event::PointerButton {
                            pos: break_tab_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, break_idle_shapes, _) = render_focus(Pomodoro::Idle, vec![]);
                let (break_labels, break_rects) = collect_texts_and_rects(&break_idle_shapes);
                assert_opaque_inner_strokes(&break_rects);
                for expected in ["10:00", "开始休息", "共 10 分钟", "5分", "10分", "15分"] {
                    let r = break_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {break_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "break idle {expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let preset15_rect = break_labels.iter().find(|(t, _)| t == "15分").unwrap().1;
                let break_total_rect =
                    break_labels.iter().find(|(t, _)| t == "共 10 分钟").unwrap().1;
                assert!(
                    preset15_rect.right() < break_total_rect.left(),
                    "break presets must not overlap total duration at width={width}: {preset15_rect:?} vs {break_total_rect:?}"
                );
                let preset15_pos = preset15_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset15_pos),
                        egui::Event::PointerButton {
                            pos: preset15_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, preset15_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset15_pos),
                        egui::Event::PointerButton {
                            pos: preset15_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    preset15_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: true,
                            mins: 15
                        }
                    )),
                    "clicking 15分 should emit SetFocusDuration(true, 15): {preset15_cmds:?}"
                );

                let start_break_pos = break_labels
                    .iter()
                    .find(|(t, _)| t == "开始休息")
                    .unwrap()
                    .1
                    .center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(start_break_pos),
                        egui::Event::PointerButton {
                            pos: start_break_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, start_break_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(start_break_pos),
                        egui::Event::PointerButton {
                            pos: start_break_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    start_break_cmds
                        .iter()
                        .any(|c| matches!(c, StageCommand::StartBreak(10))),
                    "clicking 开始休息 should emit StartBreak(10): {start_break_cmds:?}"
                );

                // 2. 专注运行中（总 45 分钟，剩 30 分钟 -> 已专注 15 分钟），隐藏预设且时钟不可调
                let active = Pomodoro::Focusing {
                    total_secs: 45 * 60,
                    remaining: 30.0 * 60.0,
                };
                let (used_h, active_shapes, _) =
                    render_focus(active, vec![egui::Event::PointerMoved(clock_center)]);
                assert!(used_h <= 113.0, "active focus height {used_h}");
                let (active_labels, active_rects) = collect_texts_and_rects(&active_shapes);
                assert_opaque_inner_strokes(&active_rects);
                for forbidden in [
                    "番茄专注",
                    "已用",
                    "25分",
                    "45分",
                    "60分",
                    "5分",
                    "10分",
                    "15分",
                    "−",
                    "+",
                ] {
                    assert!(
                        !active_labels.iter().any(|(t, _)| t.contains(forbidden)),
                        "active focus must hide {forbidden:?}: {active_labels:?}"
                    );
                }
                for expected in ["专注中", "30:00", "暂停", "结束本轮", "已专注 15 分钟", "共 45 分钟"] {
                    let r = active_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {active_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }

                // 3. 专注已暂停与休息运行中
                let paused = Pomodoro::Paused {
                    total_secs: 45 * 60,
                    remaining: 30.0 * 60.0,
                };
                let (_, paused_shapes, _) = render_focus(paused, vec![]);
                let (paused_labels, _) = collect_texts_and_rects(&paused_shapes);
                for expected in ["已暂停", "30:00", "继续", "结束本轮", "已专注 15 分钟", "共 45 分钟"] {
                    assert!(
                        paused_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {paused_labels:?}"
                    );
                }

                let resting = Pomodoro::Break {
                    total_secs: 10 * 60,
                    remaining: 7.0 * 60.0,
                };
                let (_, rest_shapes, _) = render_focus(resting, vec![]);
                let (rest_labels, _) = collect_texts_and_rects(&rest_shapes);
                for expected in ["休息中", "07:00", "暂停", "已休息 3 分钟", "共 10 分钟"] {
                    assert!(
                        rest_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {rest_labels:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn sedentary_tab_normal_overdue_and_disabled_stay_within_budget() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 28, 0)
            .single()
            .unwrap();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(
            &Settings::default(),
            now,
            0.0,
            &[],
            None,
            &[],
            None,
            true,
            true,
        );

        for width in [310.0_f32, 348.0] {
            for preset in [
                DesktopSkinPreset::ClassicBlack,
                DesktopSkinPreset::WarmPorcelain,
                DesktopSkinPreset::MistMica,
                DesktopSkinPreset::FluidCloud,
            ] {
                let ctx = egui::Context::default();
                crate::ui::theme::install_fonts_and_theme(&ctx);
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));
                let mut panel = PawPanelState::default();

                let mut render_sed = |enabled: bool, sedentary_secs: f64| {
                    let settings = Settings {
                        desktop_skin: preset,
                        paw_reduce_motion: true,
                        sedentary_enabled: enabled,
                        sedentary_mins: 60,
                        ..Settings::default()
                    };
                    let mut daily = DailyState {
                        stretch_breaks: 3,
                        ..DailyState::default()
                    };
                    let mut used_h = 0.0_f32;
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        },
                        |ctx| {
                            set_active_drawer_scale(ctx, 1.0);
                            set_desktop_skin(
                                ctx,
                                resolve_effective_desktop_skin(ctx, &settings, 14 * 60, false),
                            );
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ctx, |ui| {
                                    let resp = ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(4.5, 3.0);
                                        let body = PawPanelBodyData {
                                            now,
                                            settings: &settings,
                                            daily: &mut daily,
                                            pomo: Pomodoro::Idle,
                                            sedentary_secs,
                                            weather: &weather,
                                            clip_svc: &clip_svc,
                                            recent_otps: &[],
                                            media: None,
                                            lyrics: None,
                                            calendar: None,
                                            bag: &bag,
                                            unreads_count: 0,
                                        };
                                        let mut frame_out = PawFrameOutput::default();
                                        panel.render_tab_sedentary(ui, &body, &mut frame_out);
                                    });
                                    used_h = resp.response.rect.height();
                                });
                        },
                    );
                    (used_h, out.shapes)
                };

                // 1. 正常倒计时（已坐 12 分钟 -> 剩 48 分钟 -> 预计 22:16 提醒）
                let (used_h, normal_shapes) = render_sed(true, 720.0);
                assert!(
                    used_h <= 113.0,
                    "width={width} skin={preset:?} sedentary body height {used_h} exceeds budget"
                );
                let (labels, rects) = collect_texts_and_rects(&normal_shapes);
                assert_opaque_inner_strokes(&rects);
                let rect_of = |name: &str| {
                    labels
                        .iter()
                        .find(|(t, _)| t == name)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {name:?} in {labels:?}"))
                };
                for expected in [
                    "48",
                    "分钟后",
                    "预计 22:16 提醒",
                    "我已起身",
                    "今日起身 3 次",
                    "每 60 分钟 ›",
                ] {
                    let r = rect_of(expected);
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let mins_r = rect_of("分钟后");
                let stand_r = rect_of("我已起身");
                assert!(mins_r.right() < stand_r.left(), "分钟后与我已起身重叠");

                // 2. 超时态（sedentary_secs = 3900.0 -> 您已久坐 65 分钟，实心按钮零描边）
                let (used_h, due_shapes) = render_sed(true, 3900.0);
                assert!(used_h <= 113.0, "overdue sedentary height {used_h}");
                let (due_labels, due_rects) = collect_texts_and_rects(&due_shapes);
                assert_opaque_inner_strokes(&due_rects);
                assert!(
                    !due_labels
                        .iter()
                        .any(|(t, _)| t.contains("本轮已坐满") || t.contains("本轮已满")),
                    "overdue sedentary must not render old copy: {due_labels:?}"
                );
                for expected in ["该起身了", "您已久坐 65 分钟", "我已起身"] {
                    let r = due_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {due_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let due_btn_center = due_labels
                    .iter()
                    .find(|(t, _)| t == "我已起身")
                    .unwrap()
                    .1
                    .center();
                let due_btn_rect = due_rects
                    .iter()
                    .find(|(rect, fill, _)| fill.a() == 255 && rect.contains(due_btn_center))
                    .expect("overdue 我已起身 should have solid opaque fill");
                assert_eq!(
                    due_btn_rect.2.width, 0.0,
                    "overdue 我已起身 must have Stroke::NONE"
                );

                // 3. 关闭提醒态
                let (used_h, off_shapes) = render_sed(false, 720.0);
                assert!(used_h <= 113.0, "disabled sedentary height {used_h}");
                let (off_labels, _) = collect_texts_and_rects(&off_shapes);
                for expected in ["提醒已暂停", "开启下方开关后开始计时"] {
                    assert!(
                        off_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {off_labels:?}"
                    );
                }
            }
        }
    }
}
