#[allow(unused_imports)]
use crate::common::*;

#[test]
fn todos_sync_between_settings_paw_and_yarn_drawer() {
    use pawkit::app::CompanionApp;
    use pawkit::config::PawTab;
    use pawkit::ui::stage_view::ActiveDrawer;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let data_dir = std::env::temp_dir().join(format!("peeko-todo-sync-{}", std::process::id()));
    let _restore = RestorePeekoDataDir::set(&data_dir);

    let ctx = egui::Context::default();
    let settings = Settings {
        auto_schedule: false,
        weather_enabled: false,
        wechat_flash_enabled: false,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080.0, 800.0));
    let frame_with_rects = |app: &mut CompanionApp, events| {
        let output = ctx.run(
            egui::RawInput { screen_rect: Some(screen), events, ..Default::default() },
            |ctx| {
                let cursor = ctx.input(|input| input.pointer.hover_pos());
                app.update_frame(ctx, cursor, false);
            },
        );
        let mut labels = Vec::new();
        let mut rects = Vec::new();
        for shape in output.shapes {
            let mut text = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut text);
            labels.extend(text.into_iter().filter(|(_, rect)| shape.clip_rect.contains(rect.center())));
            if let egui::Shape::Rect(r) = &shape.shape {
                if shape.clip_rect.contains(r.rect.center()) {
                    rects.push(r.rect);
                }
            }
        }
        (labels, rects)
    };
    let frame = |app: &mut CompanionApp, events| frame_with_rects(app, events).0;
    let settle = |app: &mut CompanionApp| {
        frame(app, vec![]);
        frame(app, vec![]);
        frame(app, vec![])
    };
    let click = |app: &mut CompanionApp, pos| {
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    };
    let find_label = |labels: &[(String, egui::Rect)], label: &str| {
        labels.iter().find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("未找到 {label:?}，可见文字：{labels:?}")).1.center()
    };

    // Add a repeating task from Settings, then mark it done from the paw panel.
    app.settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::Todos);
    app.settings_ui.new_todo_text = "  三处同步待办  ".into();
    app.settings_ui.new_todo_mask = 0b0111_1111;
    let labels = settle(&mut app);
    click(&mut app, find_label(&labels, "+ 添加"));
    assert_eq!(app.daily.todos.len(), 1);
    assert_eq!(app.daily.todos[0].text, "三处同步待办");
    assert_eq!(app.daily.todos[0].repeat_mask, 0b0111_1111);

    app.settings_ui.open = false;
    app.renderer.paw_panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);
    let labels = settle(&mut app);
    click(&mut app, find_label(&labels, "三处同步待办"));
    assert!(app.daily.todos[0].is_done(&app.daily.today));
    assert!(DailyState::load(&app.daily.today).todos[0].is_done(&app.daily.today));

    let labels = settle(&mut app);
    let original_row = find_label(&labels, "三处同步待办");
    let (_, rects) = frame_with_rects(&mut app, vec![egui::Event::PointerMoved(original_row)]);
    let row_rect = rects
        .iter()
        .copied()
        .filter(|r| (20.0..=34.0).contains(&r.height()) && r.width() > 140.0 && r.contains(original_row))
        .min_by(|a, b| a.width().total_cmp(&b.width()))
        .unwrap_or_else(|| panic!("悬停待办行应绘制行底板，rects={rects:?}"));
    // 单列待办行末「⋯」位于行右侧内边距 4pt、宽 24pt 的区域内
    let more_pos = egui::pos2(row_rect.right() - 16.0, row_rect.center().y);
    click(&mut app, more_pos);
    let labels = settle(&mut app);
    click(&mut app, find_label(&labels, "编辑"));
    let labels = settle(&mut app);
    let inline_editor = find_label(&labels, "三处同步待办");
    let _ = find_label(&labels, "保存");
    let _ = find_label(&labels, "每15分催");
    let _ = find_label(&labels, "工作日");
    assert!(
        inline_editor.y <= original_row.y + 4.0,
        "点击编辑后应在顶部统一编辑区展开，inline_editor={inline_editor:?}, original_row={original_row:?}"
    );
    let select_all = egui::Modifiers { ctrl: true, command: true, ..egui::Modifiers::NONE };
    frame(&mut app, vec![
        egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: select_all },
        egui::Event::Text("待办修改后同步".into()),
    ]);
    let _ = settle(&mut app);
    frame(&mut app, vec![
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
    ]);
    let _ = settle(&mut app);
    let saved = DailyState::load(&app.daily.today);
    assert_eq!(saved.todos[0].text, "待办修改后同步");
    assert_eq!(saved.todos[0].repeat_mask, 0b0111_1111);
    assert!(saved.todos[0].is_done(&app.daily.today));

    // Return to a daily schedule so the shared drawer shows the task on weekends too.
    app.daily.todos[0].repeat_mask = 0b0111_1111;
    app.renderer.paw_panel.close();
    app.active_drawer = Some(ActiveDrawer::Yarn);
    let labels = settle(&mut app);
    let row = find_label(&labels, "待办修改后同步");
    let remove = labels.iter()
        .filter(|(label, _)| label == "×")
        .min_by(|(_, a), (_, b)| (a.center().y - row.y).abs().total_cmp(&(b.center().y - row.y).abs()))
        .expect("毛线球抽屉应提供待办删除按钮").1.center();
    click(&mut app, remove);
    assert!(app.daily.todos.is_empty());
    assert!(DailyState::load(&app.daily.today).todos.is_empty());

    app.active_drawer = None;
    app.settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::Todos);
    let labels = settle(&mut app);
    assert!(!labels.iter().any(|(label, _)| label == "待办修改后同步"));
}

#[test]
fn companion_notifications_65pct_zero_clipping_persistent_unread_and_previews() {
    use pawkit::app::CompanionApp;
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{
        resolve_desktop_placement, StageViewport, PEEK_TIGHT_H, PEEK_TIGHT_W,
    };
    use pawkit::ui::stage_view::{BubbleKind, PreviewShowcase, StageCommand};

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

    fn extract_texts(full: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        for cs in &full.shapes {
            collect_texts(&cs.shape, &mut out);
        }
        out
    }

    fn px_to_rect(r: (i32, i32, i32, i32), ppp: f32) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(r.0 as f32 / ppp, r.1 as f32 / ppp),
            egui::pos2(r.2 as f32 / ppp, r.3 as f32 / ppp),
        )
    }

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!(
        "peeko-notifications-showcase-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let now = Local.with_ymd_and_hms(2026, 11, 15, 16, 30, 0).unwrap();
    let app_ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&app_ctx);

    let base_settings = Settings {
        stage_scale: 0.65,
        compact_mode: false,
        office_mode: false,
        paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
        edge_dock: None,
        auto_schedule: false,
        water_goal_cups: 8,
        ..Settings::default()
    };

    let mut app = CompanionApp::new(&app_ctx, base_settings, false).unwrap();
    app.managed_by_shell = true;
    app.last_work_area_px = Some((0, 0, 1920, 1040));
    app.stage.behavior.request(Activity::BedSleep);
    for _ in 0..10 {
        app.stage.step_frame(1.0 / 60.0, None, false);
    }

    let showcases = [
        (PreviewShowcase::Hydration, BubbleKind::Hydration),
        (PreviewShowcase::Sedentary, BubbleKind::Sedentary),
        (PreviewShowcase::FocusFinished, BubbleKind::Focus),
        (PreviewShowcase::MailOtp, BubbleKind::Otp),
        (PreviewShowcase::LowBattery, BubbleKind::Battery),
        (PreviewShowcase::CareDue, BubbleKind::Care),
        (PreviewShowcase::WeatherAlert, BubbleKind::Weather),
        (PreviewShowcase::OffWork, BubbleKind::OffWork),
    ];

    app.execute_command(now, StageCommand::TriggerPreview(PreviewShowcase::Messenger));
    assert_eq!(app.flash_svc.presented_unreads()[0].client, MessengerClient::WeChat);
    assert!(!app.bubble.as_ref().is_some_and(|b| b.visual_kind() == BubbleKind::Messenger));
    let preview = app.flash_svc.presented_unreads()[0];
    app.execute_command(now, StageCommand::OpenMessenger(Some(preview)));
    assert!(app.flash_svc.presented_unreads().is_empty());

    // 1. 验证其他提醒预览的语义分类和视口尺寸
    let mut built_bubbles: Vec<(PreviewShowcase, BubbleKind, SpeechBubble)> = Vec::new();
    for (showcase, expected_kind) in showcases {
        app.execute_command(now, StageCommand::TriggerPreview(showcase));
        let b = app
            .bubble
            .clone()
            .unwrap_or_else(|| panic!("TriggerPreview({showcase:?}) 应立刻生成前台卡片"));
        assert_eq!(
            b.visual_kind(),
            expected_kind,
            "预览 {showcase:?} 的语义视觉主题不匹配: {:?}",
            b
        );
        assert!(
            app.wants_expanded_viewport(),
            "触发通知卡片 {showcase:?} 后应自动请求展开透明桌面视口，防止窄框截断"
        );
        built_bubbles.push((showcase, expected_kind, b));
    }

    // 2. 验证 65% 与 100% 缩放下，桌面完整/精简/三边贴边/屏幕四角（含贴顶下沉布局）均零裁切、零文本按钮碰撞
    let mut settings = Settings {
        auto_schedule: false,
        water_goal_cups: 8,
        ..Settings::default()
    };
    let mut daily = DailyState::load("2026-11-15");
    daily.water_cups = 3;
    daily.stretch_breaks = 2;
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let wa = (0i32, 0i32, 1920i32, 1040i32);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut beh = Behavior::new(42, Personality::Gentle);
    beh.automatic = false;
    beh.current = Activity::FrontSit;
    beh.desired = Activity::FrontSit;
    beh.phase = Phase::Rest;
    beh.x = 500.0;
    beh.y = 286.0;
    let mut stage = StageEvaluator::new(atlas, beh);
    let mut renderer = StageRenderer::default();

    let make_raw_vp = |w: f32, h: f32, ppp: f32, events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        raw
    };

    for scale in [0.65_f32, 1.0_f32] {
        settings.stage_scale = scale;
        let ppp = 1.0_f32;

        // 2a. 桌面模式（完整/精简 × 中心/左上角贴顶/右下角 × 扩窗/首帧紧致过渡）
        for compact in [false, true] {
            settings.compact_mode = compact;
            settings.edge_dock = None;
            stage.behavior.set_compact_mode(compact);
            stage.behavior.set_edge_peek(false);

            let placements: [(&str, Option<[f32; 2]>, bool); 4] = [
                ("center_expanded", None, true),
                ("top_left_expanded", Some([-450.0, -500.0]), true),
                ("bottom_right_expanded", Some([1920.0, 1040.0]), true),
                ("center_tight_transition", None, false),
            ];

            for (pos_name, saved_origin, expanded) in placements {
                let (_, vp, (_, _, w_px, h_px)) = resolve_desktop_placement(
                    saved_origin,
                    stage.behavior.x as f32,
                    compact,
                    scale,
                    expanded,
                    ppp,
                    wa,
                );
                renderer.viewport = Some(vp);

                for (showcase, _, proto_bubble) in &built_bubbles {
                    let mut active_drawer = None;
                    let mut b_opt = Some(proto_bubble.clone());
                    let mut out_opt = None;
                    let mut full_opt = None;
                    for _ in 0..2 {
                        let f = ctx.run(
                            make_raw_vp(vp.width, vp.height, ppp, Vec::new()),
                            |ctx| {
                                out_opt = Some(renderer.render(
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
                                    &mut active_drawer,
                                    &mut b_opt,
                                    None,
                                ));
                            },
                        );
                        full_opt = Some(f);
                    }
                    let out = out_opt.unwrap();
                    let full = full_opt.unwrap();
                    assert!(
                        !out.hit_snapshot.ui_rects_px.is_empty(),
                        "桌面通知 {showcase:?} ({pos_name}, compact={compact}, scale={scale}) 应注册交互区"
                    );
                    for &(x0, y0, x1, y1) in &out.hit_snapshot.ui_rects_px {
                        assert!(
                            x0 >= 0 && y0 >= 0 && x1 <= w_px + 1 && y1 <= h_px + 1,
                            "通知卡片 {showcase:?} 在 {pos_name} (compact={compact}, scale={scale}) 越出视口边界: rect=({x0},{y0},{x1},{y1}) vs {w_px}x{h_px}"
                        );
                    }

                    // 扩窗态下校验所有按钮与主副标题文本水平/垂直零重叠
                    if expanded {
                        let b_rect = px_to_rect(*out.hit_snapshot.ui_rects_px.last().unwrap(), ppp);
                        let texts = extract_texts(&full);
                        if let Some(close_r) = texts
                            .iter()
                            .filter(|(t, r)| t == "×" && b_rect.expand(4.0).contains(r.center()))
                            .map(|(_, r)| *r)
                            .next()
                        {
                            for (txt, tr) in &texts {
                                if tr.center().y <= close_r.max.y + 3.0
                                    && tr.min.y >= b_rect.min.y
                                    && txt != "×"
                                    && b_rect.expand(4.0).contains(tr.center())
                                {
                                    assert!(
                                        tr.max.x <= close_r.min.x + 2.0,
                                        "首行文案与关闭按钮重叠 ({showcase:?}, {pos_name}): {txt:?}={tr:?} vs close={close_r:?}"
                                    );
                                }
                            }
                        }
                        if let Some(btn_lbl) = &proto_bubble.action_label {
                            if let Some(btn_r) = texts
                                .iter()
                                .filter(|(t, r)| {
                                    t == btn_lbl && b_rect.expand(4.0).contains(r.center())
                                })
                                .map(|(_, r)| *r)
                                .next()
                            {
                                if !proto_bubble.body.is_empty() {
                                    if let Some(sub_r) = texts
                                        .iter()
                                        .filter(|(t, r)| {
                                            t != btn_lbl
                                                && t != "×"
                                                && r.center().y >= btn_r.min.y - 4.0
                                                && r.center().y <= btn_r.max.y + 4.0
                                                && b_rect.expand(4.0).contains(r.center())
                                        })
                                        .map(|(_, r)| *r)
                                        .next()
                                    {
                                        assert!(
                                            sub_r.max.x <= btn_r.min.x + 2.0,
                                            "副标题与行动按钮碰撞 ({showcase:?}, {pos_name}): sub={sub_r:?} vs btn={btn_r:?}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2b. 三边贴边探头紧致视口（PEEK_TIGHT_W x PEEK_TIGHT_H）零裁切
        settings.compact_mode = false;
        stage.behavior.set_compact_mode(false);
        stage.behavior.set_edge_peek(true);
        for dock in EdgeDock::ALL {
            settings.edge_dock = Some(dock);
            renderer.peek_along_pt = Some(match dock {
                EdgeDock::Bottom => 168.0,
                _ => 176.0,
            });
            renderer.viewport = Some(StageViewport::for_peek(false));
            let w_px = (PEEK_TIGHT_W * ppp).round() as i32;
            let h_px = (PEEK_TIGHT_H * ppp).round() as i32;

            for (showcase, _, proto_bubble) in &built_bubbles {
                let mut active_drawer = None;
                let mut b_opt = Some(proto_bubble.clone());
                let mut out_opt = None;
                for _ in 0..2 {
                    let _ = ctx.run(
                        make_raw_vp(PEEK_TIGHT_W, PEEK_TIGHT_H, ppp, Vec::new()),
                        |ctx| {
                            out_opt = Some(renderer.render(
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
                                &mut active_drawer,
                                &mut b_opt,
                                None,
                            ));
                        },
                    );
                }
                let out = out_opt.unwrap();
                assert!(
                    !out.hit_snapshot.ui_rects_px.is_empty(),
                    "贴边模式 {dock:?} 下通知 {showcase:?} (scale={scale}) 应注册交互区"
                );
                for &(x0, y0, x1, y1) in &out.hit_snapshot.ui_rects_px {
                    assert!(
                        x0 >= 0 && y0 >= 0 && x1 <= w_px + 1 && y1 <= h_px + 1,
                        "贴边通知 {showcase:?} ({dock:?}, scale={scale}) 越出紧致视口: ({x0},{y0},{x1},{y1}) vs {w_px}x{h_px}"
                    );
                }
            }
        }
    }

    // 3. 桌面与贴边模式的未读微信只显示在百宝袋里。
    settings.stage_scale = 0.65;
    settings.compact_mode = false;
    settings.office_mode = false;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let wechat_unreads = [UnreadItem {
        client: MessengerClient::WeChat,
        pid: 4242,
        window: 9001,
    }];

    for dock_opt in [None, Some(EdgeDock::Right)] {
        settings.edge_dock = dock_opt;
        stage.behavior.set_edge_peek(dock_opt.is_some());
        let (vp_w, vp_h) = match dock_opt {
            None => {
                let vp = StageViewport::for_desktop(stage.behavior.x as f32, false, 0.65, false);
                renderer.viewport = Some(vp);
                (vp.width, vp.height)
            }
            Some(_) => {
                renderer.peek_along_pt = Some(176.0);
                let vp = StageViewport::for_peek(false);
                renderer.viewport = Some(vp);
                (vp.width, vp.height)
            }
        };

        let mut active_drawer = None;
        let mut no_bubble = None;
        let mut out_opt = None;
        let mut full_opt = None;
        for _ in 0..3 {
            let f = ctx.run(make_raw_vp(vp_w, vp_h, 1.0, Vec::new()), |ctx| {
                out_opt = Some(renderer.render(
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
                    &wechat_unreads,
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut no_bubble,
                    None,
                ));
            });
            full_opt = Some(f);
        }
        let out = out_opt.unwrap();
        let full = full_opt.unwrap();
        assert!(
            !out.hit_snapshot.ui_rects_px.is_empty(),
            "未读微信的百宝袋入口应可点击 (dock={dock_opt:?})"
        );
        let texts = extract_texts(&full);
        assert!(!texts.iter().any(|(text, _)| text.contains("微信") && text.contains("提醒")));
        let (l, t, r, b) = out.hit_snapshot.ui_rects_px[0];
        let pill_center = egui::pos2((l + r) as f32 * 0.5, (t + b) as f32 * 0.5);
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pill_center),
                egui::Event::PointerButton {
                    pos: pill_center,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = ctx.run(make_raw_vp(vp_w, vp_h, 1.0, events), |ctx| {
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
                    &wechat_unreads,
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut no_bubble,
                    Some(pill_center),
                );
            });
        }
        assert!(renderer.paw_panel.open && !renderer.paw_panel.reminders_page_open);
        renderer.paw_panel.close();
    }

    // 4. 喝水提醒互动验证：睡姿唤醒端坐、随猫旁独立水杯淡入且在任意站位都不与猫身重合
    settings.edge_dock = None;
    settings.compact_mode = false;
    stage.behavior.set_edge_peek(false);
    stage.behavior.set_compact_mode(false);
    for test_x in [340.0_f64, 500.0_f64] {
        app.stage.behavior.x = test_x;
        app.stage.behavior.current = Activity::BedSleep;
        app.stage.behavior.desired = Activity::BedSleep;
        app.execute_command(now, StageCommand::TriggerPreview(PreviewShowcase::Hydration));
        assert_eq!(
            app.stage.behavior.desired,
            Activity::FrontSit,
            "喝水提醒弹出时应柔和唤醒睡姿进宝坐起陪伴"
        );

        let vp = StageViewport::for_desktop(test_x as f32, false, 0.65, true);
        app.renderer.viewport = Some(vp);
        app.viewport_expanded = true;
        app.renderer.water_alpha = 0.0;
        let mut water_out = None;
        for _ in 0..8 {
            app.stage.step_frame(1.0 / 30.0, None, false);
            let _ = ctx.run(make_raw_vp(vp.width, vp.height, 1.0, Vec::new()), |ctx| {
                water_out = Some(app.renderer.render(
                    ctx,
                    now,
                    &app.stage,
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
                    &mut app.active_drawer,
                    &mut app.bubble,
                    None,
                ));
            });
        }
        assert!(
            app.renderer.water_alpha > 0.25,
            "喝水提醒期间水杯道具应柔和淡入 (x={test_x}): alpha={}",
            app.renderer.water_alpha
        );
        let rects = water_out.unwrap().hit_snapshot.ui_rects_px;
        assert!(rects.len() >= 2, "喝水提醒期应同时存在独立水杯热区与提醒卡片");
        let wb_r = px_to_rect(rects[0], 1.0);
        let cat_win_x = test_x as f32 - vp.cam_x;
        let overlaps_chest = wb_r.max.x > cat_win_x - 30.0 && wb_r.min.x < cat_win_x + 30.0;
        assert!(
            !overlaps_chest,
            "桌面喝水提醒水杯不应叠在进宝胸口正前方 (x={test_x}): wb={wb_r:?}, cat_win_x={cat_win_x}"
        );
        assert!(
            wb_r.min.x >= 0.0 && wb_r.max.x <= vp.width,
            "水杯应完整位于展开视口内: wb={wb_r:?}, vp_w={}",
            vp.width
        );
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[NotificationsShowcase] verified all 9 notification cards at 65%/100%, 4 desktop corners (incl. top-edge flip), 3 EdgeDocks, persistent WeChat unread pill & non-overlapping hydration cup!"
    );
}

#[test]
fn weather_disabled_zero_spin_and_notify_queue_priority_dedup() {
    use pawkit::care::{
        DualWeatherService, NotifyAction, NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue,
        WeatherAvailability,
    };

    // 1. 验证 weather_enabled == false 时零后台空转且清除虚假天气数据
    let svc = DualWeatherService::start(|| {});
    svc.sync_config(false, "Shanghai", "Beijing");
    std::thread::sleep(Duration::from_millis(60));
    let c1 = svc.poll_cycles();
    std::thread::sleep(Duration::from_millis(180));
    let c2 = svc.poll_cycles();
    assert_eq!(
        c1, c2,
        "weather_enabled == false 时必须阻塞休眠，绝不可后台空转: c1={c1}, c2={c2}"
    );
    let snap = svc.snapshot();
    assert_eq!(snap.availability, WeatherAvailability::Disabled);
    assert!(!snap.has_data(), "关闭天气后不应保留或展示旧城市/虚构天气");

    // 2. 验证 NotifyQueue 优先级抢占保留、去重、冷却与稍后提醒
    let mut q = NotifyQueue::new();
    let t0 = Instant::now();

    let mut low = NotifyItem::simple(
        "water-due",
        NotifyCategory::Hydration,
        NotifyPriority::Normal,
        "记得喝水",
        "补充一口温水",
        10.0,
    );
    low.cooldown_secs = 20.0;
    assert!(q.push_at(low.clone(), t0));
    assert_eq!(q.active().unwrap().item.dedup_key, "water-due");

    // 同 dedup_key 不重复排队
    assert!(q.push_at(low, t0 + Duration::from_secs(1)));
    assert_eq!(q.pending_len(), 0);

    // 推进 4 秒后，更高优先级日程会议抢占展示，原喝水提醒保存剩余 6 秒压回队列
    q.tick_at(4.0, t0 + Duration::from_secs(4));
    let urgent = NotifyItem {
        dedup_key: "meeting-standup".into(),
        category: NotifyCategory::CalendarMeeting,
        priority: NotifyPriority::Urgent,
        title: "站会即将开始".into(),
        body: "10:00".into(),
        action_label: Some("查看".into()),
        action: NotifyAction::OpenCalendar(pawkit::assist::calendar::MeetingProvider::General),
        duration_secs: 8.0,
        cooldown_secs: 30.0,
        is_messenger_alert: false,
        can_snooze: true,
    };
    assert!(q.push_at(urgent, t0 + Duration::from_secs(4)));
    assert_eq!(q.active().unwrap().item.dedup_key, "meeting-standup");
    assert_eq!(q.pending_len(), 1);

    // 稍后提醒 (Snooze) 站会 5 秒：立即让出槽位并恢复被抢占的喝水提醒
    assert!(q.snooze_active(5.0));
    assert_eq!(q.snoozed_len(), 1);
    assert_eq!(q.active().unwrap().item.dedup_key, "water-due");
    assert!(
        (q.active().unwrap().remaining_secs - 6.0).abs() < 0.1,
        "被抢占的气泡恢复时应保留剩余展示时长"
    );

    // 关闭喝水提醒进入冷却期，冷却期内再次推送同 key 应被抑制
    q.dismiss_active();
    let low_again = NotifyItem::simple(
        "water-due",
        NotifyCategory::Hydration,
        NotifyPriority::Normal,
        "记得喝水",
        "再次推送",
        10.0,
    );
    assert!(
        !q.push_at(low_again, t0 + Duration::from_secs(5)),
        "冷却期内的同 key 提醒应被去重抑制"
    );

    // 到期后稍后提醒重新出队
    q.tick_at(0.1, t0 + Duration::from_secs(10));
    assert_eq!(q.active().unwrap().item.dedup_key, "meeting-standup");
}

#[test]
fn branded_reminders_and_tencent_calendar_invites() {
    use pawkit::assist::calendar::{parse_ics_events, CalendarSnapshot, CalendarSource, MeetingProvider};
    use pawkit::ui::paw_panel::resolve_paw_bag_summary;
    use pawkit::ui::theme::{paint_semantic_event_badge, PawBagIcon};

    let brands = [
        PawBagIcon::WeChat, PawBagIcon::Qq, PawBagIcon::WeCom, PawBagIcon::Feishu,
        PawBagIcon::DingTalk, PawBagIcon::TencentMeeting,
    ];
    let ctx = egui::Context::default();
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(240.0, 44.0));
    let output = ctx.run(egui::RawInput { screen_rect: Some(bounds), ..Default::default() }, |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        for (i, brand) in brands.into_iter().enumerate() {
            paint_semantic_event_badge(&painter, egui::pos2(18.0 + i as f32 * 36.0, 20.0),
                11.0, brand, 1.0, false);
        }
    });
    let textures: std::collections::HashSet<_> = output.shapes.iter().filter_map(|shape| {
        let egui::Shape::Mesh(mesh) = &shape.shape else { return None; };
        assert!(mesh.vertices.iter().all(|vertex| vertex.color == egui::Color32::WHITE));
        assert!(mesh.calc_bounds().width() > 19.0);
        Some(mesh.texture_id)
    }).collect();
    assert_eq!(textures.len(), brands.len());
    for texture in textures {
        let (_, delta) = output.textures_delta.set.iter().find(|(id, _)| *id == texture).unwrap();
        let egui::ImageData::Color(image) = &delta.image else { panic!("expected color logo") };
        assert!(image.pixels.iter().any(|c| c.a() == 255 && (c.r() != c.g() || c.g() != c.b())));
    }

    let now = Local.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap();
    let start = (now + chrono::Duration::minutes(5)).with_timezone(&chrono::Utc);
    let settings = Settings {
        calendar_enabled: true,
        ..Settings::default()
    };
    for (fields, expected) in [
        ("DESCRIPTION:入会链接：\\nhttps://meeting.tencent.com/dm/ExampleId\n", MeetingProvider::TencentMeeting),
        ("URL:https://meeting.tencent.com/pmi-detail.html?pmi_code=123456\n", MeetingProvider::TencentMeeting),
        ("LOCATION:https://meeting.tencent.com.evil.invalid/dm/ExampleId\n", MeetingProvider::General),
        ("DESCRIPTION:https://example.org/?url=https://meeting.tencent.com/dm/ExampleId\n", MeetingProvider::General),
        ("LOCATION:https://meeting.tencent.com/support/\n", MeetingProvider::General),
        ("LOCATION:一号会议室\n", MeetingProvider::General),
    ] {
        let ics = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:meet-1\nSUMMARY:私人项目评审\nDTSTART:{}\n{}END:VEVENT\nEND:VCALENDAR\n",
            start.format("%Y%m%dT%H%M%SZ"), fields);
        let events = parse_ics_events(&ics, CalendarSource::LocalIcs, now.timestamp(),
            now.timestamp() + 3600).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].meeting_provider(), expected, "{fields}");
        let snapshot = CalendarSnapshot { events, ..Default::default() };
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], Some(&snapshot), &[], None, false, true);
        assert_eq!(bag.icon, PawBagIcon::from(expected));
        assert!(!bag.items[0].title.contains("私人项目评审"));
        assert!(!bag.items[0].summary.contains("https://"));
    }

    let legacy_json = serde_json::json!({
        "uid":"old", "title":"旧日程", "start_unix":start.timestamp(),
        "end_unix":null, "all_day":false, "location":"https://meeting.tencent.com/dm/ExampleId",
        "source":"LocalJson", "reminder_mins":5
    });
    let legacy: pawkit::assist::calendar::CalendarEvent = serde_json::from_value(legacy_json).unwrap();
    assert_eq!(legacy.meeting_provider(), MeetingProvider::TencentMeeting);
}

#[test]
fn transient_reminders_have_badges_while_pet_presents() {
    use pawkit::care::notify_queue::NotifyCategory;
    use pawkit::shell::native_stage::resolve_top_paw_canvas;
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::{event_icon_colors, PawBagIcon};

    let settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let now = Local.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap();
    let placement = resolve_top_paw_canvas(0.5, None, &[]);
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    for (category, icon) in [
        (NotifyCategory::Battery, PawBagIcon::Battery),
        (NotifyCategory::Weather, PawBagIcon::Weather),
        (NotifyCategory::Focus, PawBagIcon::Focus),
        (NotifyCategory::OffWork, PawBagIcon::OffWork),
    ] {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut panel = PawPanelState::default();
        let bubble = SpeechBubble {
            title: "测试事件".to_string(),
            body: String::new(),
            action_label: None,
            action: None,
            remaining_secs: 12.0,
            is_messenger_alert: false,
        };
        panel.sync_active_bubble(Some(&bubble), false, Some(category));
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                ..Default::default()
            }, |ctx| {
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
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: false,
                    placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.02,
                    life_time: 1.0,
                });
            }));
        }
        let expected_colors: [egui::Color32; 2] = match icon {
            PawBagIcon::Battery => [
                egui::Color32::from_rgb(248, 113, 113),
                egui::Color32::from_rgb(220, 38, 38),
            ],
            PawBagIcon::Weather => [
                egui::Color32::from_rgb(251, 191, 36),
                egui::Color32::from_rgb(234, 150, 12),
            ],
            PawBagIcon::Focus => [
                egui::Color32::from_rgb(192, 132, 252),
                egui::Color32::from_rgb(126, 34, 206),
            ],
            PawBagIcon::OffWork => [
                egui::Color32::from_rgb(52, 211, 153),
                egui::Color32::from_rgb(5, 150, 105),
            ],
            _ => [event_icon_colors(icon).0, event_icon_colors(icon).1],
        };
        assert!(
            output.unwrap().shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Circle(c) => {
                    expected_colors.contains(&c.fill) || expected_colors.contains(&c.stroke.color)
                }
                egui::Shape::Rect(r) => {
                    expected_colors.contains(&r.fill) || expected_colors.contains(&r.stroke.color)
                }
                egui::Shape::Path(p) => {
                    expected_colors.contains(&p.fill)
                        || matches!(
                            p.stroke.color,
                            egui::epaint::ColorMode::Solid(c) if expected_colors.contains(&c)
                        )
                }
                egui::Shape::LineSegment { stroke, .. } => {
                    expected_colors.contains(&stroke.color)
                }
                _ => false,
            }),
            "expected a distinct badge for {category:?}"
        );
    }
}

#[test]
fn paw_entry_shows_red_dot_for_each_unread_messenger_until_cleared() {
    use pawkit::shell::native_stage::resolve_top_paw_canvas;
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let now = Local.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap();
    let settings = Settings {
        paw_visibility: pawkit::config::PawVisibility::Always,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let placement = resolve_top_paw_canvas(0.5, None, &[]);
    let pending = [
        UnreadItem::unidentified(MessengerClient::Qq),
        UnreadItem::unidentified(MessengerClient::WeChat),
    ];

    for is_top_fixed_mode in [true, false] {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let mut panel = PawPanelState::default();
        let counts = if is_top_fixed_mode { [0, 1, 2, 0] } else { [0, 1, 1, 0] };
        for (unreads, count) in [&pending[..0], &pending[..1], &pending[..], &pending[..0]]
            .into_iter()
            .zip(counts)
        {
            let mut dots = 0;
            for _ in 0..2 {
                let output = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
                    )),
                    ..Default::default()
                }, |ctx| {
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
                        unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode,
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.016,
                        life_time: 0.1,
                    });
                });
                dots = unread_dot_count(&output);
            }
            assert_eq!(dots, count, "top={is_top_fixed_mode}, unreads={unreads:?}");
        }
    }
}

#[test]
fn reminder_routes_keep_exclusive_modes_and_resume_a_hidden_event() {
    use pawkit::care::notify_queue::{NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue};
    use pawkit::config::{ReminderGroup, ReminderRoute};
    use pawkit::ui::paw_panel::resolve_paw_bag_summary;
    use pawkit::ui::theme::PawBagIcon;

    let now = Local::now();
    let qq = [UnreadItem::unidentified(MessengerClient::Qq)];
    let mut settings: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(settings.reminder_routing.default, ReminderRoute::Recommended);
    for (route, pet, bag) in [
        (ReminderRoute::Recommended, false, true),
        (ReminderRoute::Bag, false, true),
        (ReminderRoute::Pet, true, false),
        (ReminderRoute::Both, true, true),
    ] {
        settings.reminder_routing.default = route;
        let group = ReminderGroup::Messages;
        assert_eq!(settings.reminder_routing.route(group).targets(group, true, true), (pet, bag));
        let summary = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &qq, None, false, true);
        assert_eq!(summary.icon, PawBagIcon::Qq, "被动未读入口与主动提醒位置无关");
        assert_eq!(summary.items.len(), 1);
    }
    let health = ReminderGroup::Health;
    let calendar = ReminderGroup::Calendar;
    assert_eq!(ReminderRoute::Recommended.targets(health, true, true), (true, false));
    assert_eq!(ReminderRoute::Recommended.targets(health, false, true), (false, true));
    assert_eq!(ReminderRoute::Recommended.targets(calendar, true, true), (true, true));
    assert_eq!(ReminderRoute::Pet.targets(health, false, true), (false, false));
    settings.reminder_routing.health = Some(ReminderRoute::Pet);
    let saved = serde_json::to_string(&settings).unwrap();
    let restored: Settings = serde_json::from_str(&saved).unwrap();
    assert_eq!(restored.reminder_routing.route(health), ReminderRoute::Pet);
    assert_eq!(restored.reminder_routing.route(calendar), ReminderRoute::Both);

    let mut queue = NotifyQueue::default();
    let start = Instant::now();
    queue.push_at(NotifyItem::simple("water", NotifyCategory::Hydration, NotifyPriority::High,
        "喝水", "", 12.0), start);
    queue.push_at(NotifyItem::simple("battery", NotifyCategory::Battery, NotifyPriority::Normal,
        "电量", "", 8.0), start);
    queue.tick_visible_at(2.0, start + Duration::from_secs(2), |_| true);
    queue.tick_visible_at(30.0, start + Duration::from_secs(32), |category| category == NotifyCategory::Battery);
    assert_eq!(queue.active().unwrap().item.dedup_key, "battery");
    queue.tick_visible_at(0.0, start + Duration::from_secs(32), |category| category == NotifyCategory::Hydration);
    let resumed = queue.active().unwrap();
    assert_eq!(resumed.item.dedup_key, "water");
    assert_eq!(resumed.remaining_secs, 10.0);
}

#[test]
fn dual_reminder_actions_acknowledge_water_and_snooze_once() {
    use pawkit::app::CompanionApp;
    use pawkit::care::notify_queue::{NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue};
    use pawkit::config::{PersistedReminder, ReminderRoute};
    use pawkit::ui::stage_view::StageCommand;

    let mut settings = Settings::default();
    settings.reminder_routing.default = ReminderRoute::Both;
    let mut app = CompanionApp::new(&egui::Context::default(), settings, false).unwrap();
    let now = Local::now();
    app.daily.water_cups = 0;
    let pending_water = |id: &str| PersistedReminder {
        id: id.to_owned(),
        created_unix: now.timestamp(),
        expires_unix: now.timestamp() + 1800,
        ..Default::default()
    };
    app.daily.reminders = vec![pending_water("dual-water")];
    let acknowledge = StageCommand::ResolveReminder {
        key: "dual-water".to_owned(),
        action: Box::new(StageCommand::DrinkWater),
    };
    app.execute_command(now, acknowledge.clone());
    app.execute_command(now, acknowledge);
    assert_eq!(app.daily.water_cups, 1);
    assert!(app.daily.reminders.is_empty());

    app.daily.reminders = vec![pending_water("dual-snooze")];
    let snooze = StageCommand::ResolveReminder {
        key: "dual-snooze".to_owned(),
        action: Box::new(StageCommand::SnoozeActiveBubble),
    };
    app.execute_command(now, snooze.clone());
    let until = app.daily.reminders[0].snooze_until_unix.unwrap();
    assert!(until > now.timestamp());
    app.execute_command(now + chrono::Duration::seconds(5), snooze);
    assert_eq!(app.daily.reminders[0].snooze_until_unix, Some(until));

    app.daily.reminders = vec![pending_water("ignore-this")];
    app.notify_queue = NotifyQueue::default();
    app.notify_queue.push(NotifyItem::simple("ignore-this", NotifyCategory::Hydration,
        NotifyPriority::High, "喝水", "", 12.0));
    app.notify_queue.push(NotifyItem::simple("keep-next", NotifyCategory::Battery,
        NotifyPriority::Normal, "电量", "", 8.0));
    app.execute_command(now, StageCommand::ResolveReminder {
        key: "ignore-this".to_owned(),
        action: Box::new(StageCommand::DismissActiveReminder),
    });
    assert!(app.daily.reminders.is_empty());
    assert_eq!(app.notify_queue.active().unwrap().item.dedup_key, "keep-next");
}

#[test]
fn bio_rhythm_quotas_persist_in_daily_state_and_rollover_resets() {
    let daily = DailyState {
        today: "2026-11-18".into(),
        pet_meals_today: 3,
        pet_drinks_today: 5,
        ..DailyState::default()
    };

    let raw = serde_json::to_string(&daily).expect("DailyState 应正常序列化");
    let decoded: DailyState = serde_json::from_str(&raw).expect("DailyState 应正常反序列化");
    assert_eq!(decoded.pet_meals_today, 3);
    assert_eq!(decoded.pet_drinks_today, 5);

    let mut behavior = Behavior::new(42, Personality::Gentle);
    behavior.sync_real_clock(18 * 60, "2026-11-18");
    behavior.restore_daily_pet_quotas("2026-11-18", decoded.pet_meals_today, decoded.pet_drinks_today);
    assert_eq!(behavior.auto_meals_today, 3);
    assert_eq!(behavior.auto_drinks_today, 5);

    // 跨日翻转清零今日自主进食与饮水次数
    let mut rolled = decoded;
    rolled.rollover_if_needed("2026-11-19");
    assert_eq!(rolled.today, "2026-11-19");
    assert_eq!(rolled.pet_meals_today, 0);
    assert_eq!(rolled.pet_drinks_today, 0);
}
