//! 猫爪面板溢出裁剪与负坐标副屏、主控视口边界、短屏长列表滚底与顶部徽章下拉脱离测试。

#[allow(unused_imports)]
use crate::common::*;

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
