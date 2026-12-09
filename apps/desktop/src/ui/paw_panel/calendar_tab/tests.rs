mod calendar_layout_tests {
    use super::super::*;

    fn find_text_rect_in_shape(shape: &egui::Shape, label: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.galley.mesh_bounds.translate(text.pos.to_vec2()))
            }
            egui::Shape::Vec(items) => items
                .iter()
                .find_map(|item| find_text_rect_in_shape(item, label)),
            _ => None,
        }
    }

    fn find_text_rect(frame: &egui::FullOutput, label: &str) -> Option<Rect> {
        frame
            .shapes
            .iter()
            .find_map(|clipped| find_text_rect_in_shape(&clipped.shape, label))
    }

    fn text_rect(frame: &egui::FullOutput, label: &str) -> Rect {
        find_text_rect(frame, label).unwrap_or_else(|| panic!("missing calendar label {label}"))
    }

    fn find_text_center(frame: &egui::FullOutput, label: &str) -> Option<Pos2> {
        find_text_rect(frame, label).map(|rect| rect.center())
    }

    fn text_center(frame: &egui::FullOutput, label: &str) -> Pos2 {
        find_text_center(frame, label)
            .unwrap_or_else(|| panic!("missing calendar label {label}"))
    }

    #[test]
    fn parse_hm_clamped_accepts_flexible_time_formats() {
        assert_eq!(parse_hm_clamped("18", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("19", 10, 30), (19, 0));
        assert_eq!(parse_hm_clamped("9", 10, 30), (9, 0));
        assert_eq!(parse_hm_clamped("930", 10, 30), (9, 30));
        assert_eq!(parse_hm_clamped("1830", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18.30", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18点", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("18点30分", 9, 30), (18, 30));
        assert_eq!(parse_hm_clamped("18时05分", 9, 30), (18, 5));
        assert_eq!(parse_hm_clamped("１８：１５", 9, 30), (18, 15));
        assert_eq!(parse_hm_clamped("18:", 9, 30), (18, 0));
        assert_eq!(parse_hm_clamped("25:75", 9, 30), (23, 59));
        assert_eq!(parse_hm_clamped("", 9, 30), (9, 30));
        assert_eq!(parse_hm_clamped("abc", 9, 30), (9, 30));
    }

    #[test]
    fn parse_ymd_or_fallback_supports_flexible_date_formats() {
        let fb = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        assert_eq!(
            parse_ymd_or_fallback("2026-11-26", fb),
            NaiveDate::from_ymd_opt(2026, 11, 26).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026/12/03", fb),
            NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026.1.5", fb),
            NaiveDate::from_ymd_opt(2026, 1, 5).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("12-08", fb),
            NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("09/15", fb),
            NaiveDate::from_ymd_opt(2026, 9, 15).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("2026年11月30日", fb),
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("２０２６－１１－２８", fb),
            NaiveDate::from_ymd_opt(2026, 11, 28).unwrap()
        );
        assert_eq!(
            parse_ymd_or_fallback("20261129", fb),
            NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()
        );
        assert_eq!(parse_ymd_or_fallback("2026-02-30", fb), fb);
        assert_eq!(parse_ymd_or_fallback("", fb), fb);
        assert_eq!(parse_ymd_or_fallback("not-a-date", fb), fb);
    }

    #[test]
    fn remind_chip_mapping_covers_all_five_presets() {
        use crate::assist::calendar::CalendarReminderChoice as C;
        assert_eq!(
            REMIND_CHIPS,
            [
                ("不提醒", C::Disabled),
                ("准时", C::OnTime),
                ("提前5分", C::BeforeMinutes(5)),
                ("提前15分", C::BeforeMinutes(15)),
                ("提前30分", C::BeforeMinutes(30)),
            ]
        );
        assert_eq!(snap_new_default_remind_choice(0), C::Disabled);
        assert_eq!(snap_new_default_remind_choice(5), C::BeforeMinutes(5));
        assert_eq!(snap_new_default_remind_choice(10), C::BeforeMinutes(15));
        assert_eq!(snap_new_default_remind_choice(15), C::BeforeMinutes(15));
        assert_eq!(snap_new_default_remind_choice(30), C::BeforeMinutes(30));
        assert_eq!(snap_new_default_remind_choice(45), C::BeforeMinutes(30));

        // AI-07 回归验证：打开已有日程编辑器时保留原始提醒分钟数（10 / 60 / 120 / 继承默认），不强行吸附到预设档位
        let fb_day = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        for mins in [Some(10), Some(60), Some(120), None] {
            let ev = CalendarEvent {
                uid: "keep-rem".into(),
                title: "评审".into(),
                start_unix: local_day_hms_ts(fb_day, 15, 0),
                end_unix: Some(local_day_hms_ts(fb_day, 15, 30)),
                all_day: false,
                location: String::new(),
                source: CalendarSource::LocalJson,
                reminder_mins: mins,
                remind_at_start: false,
                meeting_provider: Default::default(),
                origin_key: None,
                created_by: Some("Codex / MCP".into()),
                user_modified: false,
            };
            let draft = CalendarComposerDraft::for_event(&ev, fb_day);
            assert_eq!(draft.remind_choice.into_fields(), (mins, false));
        }
    }

    #[test]
    fn calendar_reference_states_keep_actions_fixed_and_add_to_selected_day() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let today = now.date_naive();
        let next = today.succ_opt().unwrap();
        let event_on = |day: NaiveDate, title: &str, hour, minute| CalendarEvent {
            uid: title.into(),
            title: title.into(),
            start_unix: local_day_hms_ts(day, hour, minute),
            end_unix: Some(local_day_hms_ts(
                day,
                hour + u32::from(minute == 30),
                (minute + 30) % 60,
            )),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: None,
            remind_at_start: false,
            meeting_provider: Default::default(),
            origin_key: None,
            created_by: None,
            user_modified: false,
        };
        let calendar = CalendarSnapshot {
            events: vec![
                event_on(next, "项目例会", 9, 30),
                event_on(next, "设计评审", 11, 0),
                event_on(next, "核对报价单", 15, 0),
                event_on(next, "周报同步", 17, 0),
            ],
            ..Default::default()
        };
        let ended_calendar = CalendarSnapshot {
            events: vec![
                event_on(today, "晨会复盘", 9, 0),
                event_on(today, "下午评审", 16, 0),
            ],
            ..Default::default()
        };
        for preset in [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::MistMica,
        ] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(preset, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            let settings = Settings {
                desktop_skin: preset,
                calendar_enabled: true,
                ..Default::default()
            };
            let mut panel = PawPanelState::default();
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut render_with =
                |panel: &mut PawPanelState, cal: &CalendarSnapshot, events| {
                    let mut result = PawFrameOutput::default();
                    let frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(365.0, 186.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut result);
                            });
                        },
                    );
                    (frame, result)
                };
            let (empty, _) = render_with(&mut panel, &calendar, vec![]);
            let agenda_heading = text_center(&empty, "今天 · 11月26日");
            text_center(&empty, "当天暂无日程");
            // 紧凑月历列：年月与翻月按钮、7 列星期与两位日期均完整不截断，且为右侧日程腾出更宽空间
            let yr_pos = text_center(&empty, "2026年");
            let mo_pos = text_center(&empty, "11月");
            let prev_pos = text_center(&empty, "‹");
            let next_pos = text_center(&empty, "›");
            assert!(
                yr_pos.x < mo_pos.x && mo_pos.x < prev_pos.x && prev_pos.x < next_pos.x,
                "{preset:?} compact month header order"
            );
            let wd_xs: Vec<f32> = ["一", "二", "三", "四", "五", "六", "日"]
                .iter()
                .map(|wd| text_center(&empty, wd).x)
                .collect();
            assert!(
                wd_xs.windows(2).all(|w| w[0] < w[1]),
                "{preset:?} 7 weekday columns strictly left-to-right: {wd_xs:?}"
            );
            assert!(
                next_pos.x < 145.0 && wd_xs[6] < 145.0,
                "{preset:?} compact month grid stays inside 0.37 left column"
            );
            assert!(
                agenda_heading.x > next_pos.x,
                "{preset:?} agenda heading sits to the right of compact calendar"
            );
            text_center(&empty, "26");
            text_center(&empty, "30");
            assert!(
                find_text_center(&empty, "连接日历").is_none(),
                "{preset:?} should not render removed footer 连接日历"
            );
            assert!(
                find_text_center(&empty, "＋ 添加日程").is_none(),
                "{preset:?} should not render removed footer ＋ 添加日程"
            );
            let theme = calendar_page_theme(preset, &skin);
            assert_eq!(
                theme.panel.a(),
                if preset == DesktopSkinPreset::FluidCloud {
                    108
                } else {
                    255
                }
            );
            assert_eq!(theme.line.a(), 255);

            // 切换到次日：4 条日程同时完整展示、无截断，且显示单行「↶ 回今天」
            panel.calendar_selected_day = Some(next);
            let (list, _) = render_with(&mut panel, &calendar, vec![]);
            text_center(&list, "11月27日 周五");
            text_center(&list, "09:30 – 10:00");
            let back_today = text_center(&list, "↶ 回今天");
            let y1 = text_center(&list, "项目例会").y;
            let y2 = text_center(&list, "设计评审").y;
            let y3 = text_center(&list, "核对报价单").y;
            let y4 = text_center(&list, "周报同步").y;
            assert!(y1 < y2 && y2 < y3 && y3 < y4, "{preset:?} 4 events order");
            assert!(y4 < 150.0, "{preset:?} 4th event should sit inside visible card: y4={y4}");

            // 顶栏「＋ 新增」切入全页新建表单时自动落到当前选中日期
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            assert!(panel.calendar_composer_open);
            let draft = ctx
                .data(|data| {
                    data.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID))
                })
                .unwrap();
            let expected_ymd = next.format("%Y-%m-%d").to_string();
            assert_eq!(draft.start_date, expected_ymd);
            assert_eq!(draft.end_date, expected_ymd);

            // 全页新建表单：5 行清晰排布、无月历网格、无「全天」、无底部格式提示、无「地点或会议链接」
            let (composer_frame, _) = render_with(&mut panel, &calendar, vec![]);
            text_center(&composer_frame, "名称");
            text_center(&composer_frame, "开始");
            text_center(&composer_frame, "结束");
            text_center(&composer_frame, "提醒");
            text_center(&composer_frame, "取消");
            text_center(&composer_frame, "保存到本机");
            assert!(find_text_center(&composer_frame, "全天").is_none());
            assert!(find_text_center(&composer_frame, "日期 年-月-日 · 时间 时:分").is_none());
            let r1 = text_center(&composer_frame, "不提醒");
            let r2 = text_center(&composer_frame, "准时");
            let r3 = text_center(&composer_frame, "提前5分");
            let r4 = text_center(&composer_frame, "提前15分");
            let r5 = text_center(&composer_frame, "提前30分");
            assert!((r1.y - r5.y).abs() < 2.0, "{preset:?} 5 remind chips on one row");
            assert!(
                r1.x < r2.x && r2.x < r3.x && r3.x < r4.x && r4.x < r5.x,
                "{preset:?} 5 remind chips left-to-right"
            );
            assert!(find_text_center(&composer_frame, "地点或会议链接（选填）").is_none());
            assert!(find_text_center(&composer_frame, "新建本机日程").is_none());
            assert!(find_text_center(&composer_frame, "11月27日").is_none());
            assert!(find_text_center(&composer_frame, "一").is_none());

            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            assert!(!panel.calendar_composer_open);
            // 先渲染一帧恢复月历与议程视图，再点击「↶ 回今天」
            render_with(&mut panel, &calendar, vec![]);

            // 点击「↶ 回今天」切回当天
            let pointer = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            render_with(
                &mut panel,
                &calendar,
                vec![egui::Event::PointerMoved(back_today), pointer(back_today, true)],
            );
            render_with(&mut panel, &calendar, vec![pointer(back_today, false)]);
            assert_eq!(panel.calendar_selected_day, Some(today));

            // 当天存在已结束日程时，「显示已结束」/「隐藏已结束」按实测宽度展示且不被截断省略
            let (with_ended, _) = render_with(&mut panel, &ended_calendar, vec![]);
            let show_ended_btn = text_center(&with_ended, "显示已结束");
            render_with(
                &mut panel,
                &ended_calendar,
                vec![
                    egui::Event::PointerMoved(show_ended_btn),
                    pointer(show_ended_btn, true),
                ],
            );
            render_with(&mut panel, &ended_calendar, vec![pointer(show_ended_btn, false)]);
            assert!(panel.calendar_show_ended);
            let (expanded_ended, _) = render_with(&mut panel, &ended_calendar, vec![]);
            text_center(&expanded_ended, "隐藏已结束");
            text_center(&expanded_ended, "晨会复盘");
        }
    }

    #[test]
    fn calendar_narrow_width_fits_all_scales_without_clipping() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let today = now.date_naive();
        let next = today.succ_opt().unwrap();
        let ended_ev = CalendarEvent {
            uid: "ended".into(),
            title: "晨会复盘".into(),
            start_unix: local_day_hms_ts(today, 9, 0),
            end_unix: Some(local_day_hms_ts(today, 9, 30)),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: None,
            remind_at_start: false,
            meeting_provider: Default::default(),
            origin_key: None,
            created_by: None,
            user_modified: false,
        };
        let next_ev = CalendarEvent {
            uid: "next".into(),
            title: "项目例会".into(),
            start_unix: local_day_hms_ts(next, 10, 0),
            end_unix: Some(local_day_hms_ts(next, 11, 0)),
            source: CalendarSource::LocalJson,
            location: String::new(),
            all_day: false,
            reminder_mins: Some(15),
            remind_at_start: false,
            meeting_provider: Default::default(),
            origin_key: None,
            created_by: None,
            user_modified: false,
        };
        let cal = CalendarSnapshot {
            events: vec![ended_ev, next_ev],
            ..Default::default()
        };

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            // Compact and large pages follow the shared width rule, including before the first frame.
            let expected_desired_w = (420.0 * d_s).clamp(360.0, 540.0);

            let mut panel = PawPanelState {
                active_tab: PawTab::Calendar,
                ..Default::default()
            };
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_adaptive_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };

            // Verify sizing.rs uses unified width across Calendar / Stock / Todo / plugin / reminders
            assert!(
                (panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01,
                "scale={scale} desired unified calendar width"
            );
            assert!(
                (panel
                    .compute_adaptive_panel_size_pt(
                        &settings,
                        &daily,
                        now,
                        Pomodoro::Idle,
                        &weather,
                        &clip,
                        &[],
                        None,
                        None,
                        Some(&cal),
                    )
                    .x
                    - expected_adaptive_w)
                    .abs()
                    < 0.01,
                "scale={scale} adaptive unified calendar width"
            );

            panel.reminders_page_open = true;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.reminders_page_open = false;

            panel.active_plugin_id = Some("demo".into());
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_plugin_id = None;

            panel.active_tab = PawTab::Todo;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_tab = PawTab::Stock;
            assert!((panel.desired_panel_size_pt(scale).x - expected_desired_w).abs() < 0.01);
            panel.active_tab = PawTab::Calendar;

            // Render inside the compact unified Calendar body width (panel_w - chevron_pad * 2)
            let chevron_pad = if expected_adaptive_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_adaptive_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut render_frame = |panel: &mut PawPanelState| {
                let mut out = PawFrameOutput::default();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                )
            };

            // 1. Month grid + Today agenda (with 「显示已结束」)
            let today_frame = render_frame(&mut panel);
            let yr = text_rect(&today_frame, "2026年");
            let mo = text_rect(&today_frame, "11月");
            let prev = text_rect(&today_frame, "‹");
            let next_btn = text_rect(&today_frame, "›");
            assert!(
                yr.right() <= mo.left() + 0.5
                    && mo.right() <= prev.left() + 1.0
                    && prev.right() <= next_btn.left() + 1.0,
                "scale={scale} month header non-overlapping: yr={yr:?} mo={mo:?} prev={prev:?} next={next_btn:?}"
            );
            let wd_rects: Vec<Rect> = ["一", "二", "三", "四", "五", "六", "日"]
                .iter()
                .map(|wd| text_rect(&today_frame, wd))
                .collect();
            assert!(
                wd_rects.windows(2).all(|w| w[0].right() <= w[1].left() + 0.5),
                "scale={scale} 7 weekday columns non-overlapping"
            );
            text_rect(&today_frame, "26");
            text_rect(&today_frame, "30");
            let today_hdr = text_rect(&today_frame, "今天 · 11月26日");
            let show_ended = text_rect(&today_frame, "显示已结束");
            assert!(
                today_hdr.right() <= show_ended.left() + 0.5 && show_ended.right() <= body_w,
                "scale={scale} agenda heading & 显示已结束 fit without clipping: hdr={today_hdr:?} btn={show_ended:?} body_w={body_w}"
            );

            // 2. Next day agenda (with 「↶ 回今天」)
            panel.calendar_selected_day = Some(next);
            let next_frame = render_frame(&mut panel);
            let next_hdr = text_rect(&next_frame, "11月27日 周五");
            let back_btn = text_rect(&next_frame, "↶ 回今天");
            assert!(
                next_hdr.right() <= back_btn.left() + 0.5 && back_btn.right() <= body_w,
                "scale={scale} next-day heading & ↶ 回今天 fit without clipping"
            );

            // 3. Composer: no 「全天」, no format hint, all 5 reminder chips fit cleanly on Row 4
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);
            let comp_frame = render_frame(&mut panel);
            assert!(find_text_center(&comp_frame, "全天").is_none());
            assert!(find_text_center(&comp_frame, "日期 年-月-日 · 时间 时:分").is_none());
            let chips: Vec<Rect> = ["不提醒", "准时", "提前5分", "提前15分", "提前30分"]
                .iter()
                .map(|lbl| text_rect(&comp_frame, lbl))
                .collect();
            assert!(
                chips.windows(2).all(|w| (w[0].center().y - w[1].center().y).abs() < 2.0),
                "scale={scale} 5 remind chips on one row"
            );
            assert!(
                chips.windows(2).all(|w| w[0].right() < w[1].left()),
                "scale={scale} 5 remind chips strictly separated: {chips:?}"
            );
            assert!(
                chips[4].right() <= body_w - 10.0 * d_s + 0.5,
                "scale={scale} 5th remind chip stays inside composer inner right: chip={:?} inner_right={}",
                chips[4],
                body_w - 10.0 * d_s
            );
            let save_rect = text_rect(&comp_frame, "保存到本机");
            assert!(
                save_rect.bottom() <= 146.0 * d_s,
                "scale={scale} composer footer fits inside 146pt height: save_rect={save_rect:?}"
            );
        }
    }

    fn collect_all_texts_in_shape(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                let s = text.galley.text();
                if !s.is_empty() {
                    out.push((
                        s.to_owned(),
                        text.galley.mesh_bounds.translate(text.pos.to_vec2()),
                    ));
                }
            }
            egui::Shape::Vec(items) => {
                for item in items {
                    collect_all_texts_in_shape(item, out);
                }
            }
            _ => {}
        }
    }

    fn collect_all_texts(frame: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for clipped in &frame.shapes {
            collect_all_texts_in_shape(&clipped.shape, &mut out);
        }
        out
    }

    fn start_row_picker_button_centers(body_w: f32, d_s: f32, start_row_y: f32) -> (Pos2, Pos2) {
        let inner_left = 10.0 * d_s;
        let w = body_w - 20.0 * d_s;
        let label_w = 32.0 * d_s;
        let label_gap = 4.0 * d_s;
        let fields_left = inner_left + label_w + label_gap;
        let fields_w = (w - label_w - label_gap).max(160.0 * d_s);
        let col_gap = 6.0 * d_s;
        let date_w = (fields_w - col_gap) * 0.56;
        let time_w = (fields_w - col_gap - date_w).max(60.0 * d_s);
        let start_date_right = fields_left + date_w;
        let start_time_right = start_date_right + col_gap + time_w;
        (
            Pos2::new(start_date_right - 11.5 * d_s, start_row_y),
            Pos2::new(start_time_right - 11.5 * d_s, start_row_y),
        )
    }

    fn click_composer_pos(
        render: &mut impl FnMut(&mut PawPanelState, Vec<egui::Event>) -> egui::FullOutput,
        panel: &mut PawPanelState,
        pos: Pos2,
    ) -> egui::FullOutput {
        let ptr = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = render(panel, vec![egui::Event::PointerMoved(pos)]);
        let _ = render(panel, vec![egui::Event::PointerMoved(pos), ptr(true)]);
        let _ = render(panel, vec![egui::Event::PointerMoved(pos), ptr(false)]);
        render(panel, vec![])
    }

    #[test]
    fn calendar_composer_date_picker_selects_day_and_fits_without_overflow() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let initial_day = NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let cal = CalendarSnapshot::default();

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let chevron_pad = if expected_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut panel = PawPanelState {
                active_tab: PawTab::Calendar,
                calendar_selected_day: Some(initial_day),
                ..Default::default()
            };
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

            let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
                let mut out = PawFrameOutput::default();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                )
            };

            let comp_frame = render_events(&mut panel, vec![]);
            let start_y = text_center(&comp_frame, "开始").y;
            let (date_btn_pos, _) = start_row_picker_button_centers(body_w, d_s, start_y);

            // 点击「开始」行 📅 打开月历日期选择器
            let picker_frame = click_composer_pos(&mut render_events, &mut panel, date_btn_pos);
            text_rect(&picker_frame, "开始日期");
            text_rect(&picker_frame, "2026年11月");
            text_rect(&picker_frame, "今天");
            text_rect(&picker_frame, "取消");
            for (txt, rect) in collect_all_texts(&picker_frame) {
                assert!(
                    rect.bottom() <= 146.0 * d_s + 0.5 && rect.right() <= body_w + 0.5,
                    "scale={scale} date picker text {txt:?} overflowed: {rect:?} limit=({body_w}, {})",
                    146.0 * d_s
                );
            }

            // 点击 20 日（2026年11月网格中唯一出现），更新 start_date 并自动推进 end_date 后关闭选择器
            let day20_pos = text_center(&picker_frame, "20");
            let _ = click_composer_pos(&mut render_events, &mut panel, day20_pos);
            let draft = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft.start_date, "2026-11-20");
            assert_eq!(draft.end_date, "2026-11-20");
            assert!(draft.picker.is_none());
            assert!(panel.calendar_composer_open);
        }
    }

    #[test]
    fn calendar_composer_time_wheel_picker_steps_via_click_and_wheel_and_fits() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let cal = CalendarSnapshot::default();

        for scale in [0.65_f32, 1.0, 1.25] {
            let d_s = stage_ui_scale(scale).min(1.08);
            let settings = Settings {
                stage_scale: scale,
                calendar_enabled: true,
                ..Default::default()
            };
            let expected_w =
                (settings.paw_panel_width_pt.clamp(360.0, 520.0) * d_s).clamp(360.0, 540.0);
            let chevron_pad = if expected_w >= 380.0 {
                36.0 * d_s
            } else {
                25.0 * d_s
            };
            let body_w = expected_w - chevron_pad * 2.0;

            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
            crate::ui::theme::set_desktop_skin(&ctx, skin);
            set_active_drawer_scale(&ctx, d_s);

            let mut panel = PawPanelState {
                active_tab: PawTab::Calendar,
                ..Default::default()
            };
            let mut daily = DailyState::default();
            let weather = WeatherPairSnapshot::default();
            let clip = SafeClipboardService::start(false, || {});
            let bag = PawBagSummary {
                icon: PawBagIcon::Paw,
                has_more_dot: false,
                hover_tooltip: String::new(),
                items: Vec::new(),
            };
            let mut toggle_out = PawFrameOutput::default();
            panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

            let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
                let mut out = PawFrameOutput::default();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(body_w, 160.0 * d_s),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: Some(&cal),
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                            });
                    },
                )
            };

            let comp_frame = render_events(&mut panel, vec![]);
            let start_y = text_center(&comp_frame, "开始").y;
            let (_, time_btn_pos) = start_row_picker_button_centers(body_w, d_s, start_y);

            // 点击「开始」行 🕐 打开双列时间滚轮（默认 15:00）
            let wheel_frame = click_composer_pos(&mut render_events, &mut panel, time_btn_pos);
            text_rect(&wheel_frame, "开始时间");
            text_rect(&wheel_frame, "小时");
            text_rect(&wheel_frame, "分钟");
            text_rect(&wheel_frame, ":");
            text_rect(&wheel_frame, "取消");
            text_rect(&wheel_frame, "完成");
            for h_lbl in ["13", "14", "15", "16", "17"] {
                text_rect(&wheel_frame, h_lbl);
            }
            for m_lbl in ["58", "59", "00", "01", "02"] {
                text_rect(&wheel_frame, m_lbl);
            }
            for (txt, rect) in collect_all_texts(&wheel_frame) {
                assert!(
                    rect.bottom() <= 146.0 * d_s + 0.5 && rect.right() <= body_w + 0.5,
                    "scale={scale} time wheel text {txt:?} overflowed: {rect:?} limit=({body_w}, {})",
                    146.0 * d_s
                );
            }

            // 1. 点击小时列可见行 "17" -> 直接步进到 17 时
            let hour17_pos = text_center(&wheel_frame, "17");
            let wheel_after_hour = click_composer_pos(&mut render_events, &mut panel, hour17_pos);
            let draft_mid = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_mid.picker.unwrap().draft_hour, 17);

            // 2. 在分钟列上向下滚动滚轮 -> 分钟由 00 步进至 01
            let min00_pos = text_center(&wheel_after_hour, "00");
            let _ = render_events(&mut panel, vec![egui::Event::PointerMoved(min00_pos)]);
            let wheel_after_min = render_events(
                &mut panel,
                vec![
                    egui::Event::PointerMoved(min00_pos),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0.0, -1.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let draft_min = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_min.picker.unwrap().draft_minute, 1);

            // 3. 点击「完成」写回 start_hm = "17:01"，同日自动推进 end_hm = "18:01" 并关闭选择器
            let done_pos = text_center(&wheel_after_min, "完成");
            let _ = click_composer_pos(&mut render_events, &mut panel, done_pos);
            let draft_done = ctx
                .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
                .unwrap();
            assert_eq!(draft_done.start_hm, "17:01");
            assert_eq!(draft_done.end_hm, "18:01");
            assert!(draft_done.picker.is_none());
            assert!(panel.calendar_composer_open);
        }
    }

    #[test]
    fn calendar_composer_picker_escape_closes_only_picker_and_preserves_composer() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 48, 0)
            .single()
            .unwrap();
        let cal = CalendarSnapshot::default();
        let body_w = 348.0;
        let d_s = 1.0;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let skin = DesktopSkinPalette::resolve(DesktopSkinPreset::ClassicBlack, 888, false);
        crate::ui::theme::set_desktop_skin(&ctx, skin);
        set_active_drawer_scale(&ctx, d_s);

        let settings = Settings {
            calendar_enabled: true,
            ..Default::default()
        };
        let mut panel = PawPanelState {
            active_tab: PawTab::Calendar,
            ..Default::default()
        };
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip = SafeClipboardService::start(false, || {});
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let mut toggle_out = PawFrameOutput::default();
        panel.toggle_calendar_composer(&ctx, now, &settings, &mut toggle_out);

        let mut render_events = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
            let mut out = PawFrameOutput::default();
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(body_w, 160.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: Some(&cal),
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_tab_calendar(ui, &body, &mut false, &mut out);
                        });
                },
            )
        };

        let esc_ev = || egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        let comp_frame = render_events(&mut panel, vec![]);
        let start_y = text_center(&comp_frame, "开始").y;
        let (date_btn_pos, time_btn_pos) = start_row_picker_button_centers(body_w, d_s, start_y);

        // 打开日期选择器 -> 按 Escape 仅关闭选择器，保留编辑表单
        let _ = click_composer_pos(&mut render_events, &mut panel, date_btn_pos);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_some());
        let after_esc1 = render_events(&mut panel, vec![esc_ev()]);
        assert!(panel.calendar_composer_open);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_none());
        text_rect(&after_esc1, "保存到本机");

        // 打开时间滚轮 -> 按 Escape 仅关闭选择器，保留编辑表单
        let _ = click_composer_pos(&mut render_events, &mut panel, time_btn_pos);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_some());
        let after_esc2 = render_events(&mut panel, vec![esc_ev()]);
        assert!(panel.calendar_composer_open);
        assert!(ctx
            .data(|d| d.get_temp::<CalendarComposerDraft>(Id::new(CALENDAR_COMPOSER_DRAFT_ID)))
            .unwrap()
            .picker
            .is_none());
        text_rect(&after_esc2, "保存到本机");

        // 无选择器时按 Escape 关闭编辑表单
        let _ = render_events(&mut panel, vec![esc_ev()]);
        assert!(!panel.calendar_composer_open);
    }
}
