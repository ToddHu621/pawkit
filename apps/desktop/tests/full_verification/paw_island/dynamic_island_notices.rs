//! 顶部灵动岛三段通知栈、溢出待办与音乐恢复、顶部避让细线唤醒及胶囊工具箱零抖动直跳测试。

#[allow(unused_imports)]
use crate::common::*;

#[test]
fn top_paw_overflow_opens_pending_items_and_short_notices_restore_music() {
    use pawkit::config::{
        DesktopSkinPreset, PawMusicBarMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
    };
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        desktop_skin: DesktopSkinPreset::MochaNight,
        paw_reduce_motion: true,
        paw_music_bar_mode: PawMusicBarMode::LyricOrTitle,
        ..Settings::default()
    };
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
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        ..Settings::default()
    };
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

    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_top_auto_avoid: true,
        paw_reduce_motion: true,
        ..Settings::default()
    };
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
