//! 动效静默、零白光晕/异色套色卫生检查、几何布局与零品牌泄漏审计测试。
#[allow(unused_imports)]
use crate::common::*;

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
