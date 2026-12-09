use super::*;

#[test]
fn compact_system_banners_fit_caps_lock_and_long_bluetooth_names() {
    use crate::care::notify_queue::NotifyCategory;

    let settings = Settings {
        stage_scale: 1.0,
        paw_reduce_motion: true,
        paw_visibility: PawVisibility::Always,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let bounds =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let long_bt_name = "Professional Bluetooth Headphones with a very long model name";
    let long_bt_body = format!("{long_bt_name} · 电量 80%");
    for (category, title, summary, expected_primary, expected_secondary, max_width, expect_elided) in
        [
            (
                NotifyCategory::CapsLock,
                "大写锁定",
                "已开启",
                "大写锁定",
                "已开启",
                210.0,
                false,
            ),
            (
                NotifyCategory::CapsLock,
                "大写锁定",
                "已关闭",
                "大写锁定",
                "已关闭",
                210.0,
                false,
            ),
            (
                NotifyCategory::Bluetooth,
                "蓝牙已连接",
                long_bt_body.as_str(),
                long_bt_name,
                "80%",
                270.0,
                true,
            ),
            (
                NotifyCategory::Bluetooth,
                "蓝牙已断开",
                "通勤耳机",
                "通勤耳机",
                "已断开",
                210.0,
                false,
            ),
            (
                NotifyCategory::SystemVolume,
                "音量增大",
                "系统音量 36%",
                "36%",
                "36%",
                220.0,
                false,
            ),
            (
                NotifyCategory::SystemVolume,
                "已静音",
                "系统音量",
                "静音",
                "静音",
                220.0,
                false,
            ),
            (
                NotifyCategory::Power,
                "电源已连接",
                "正在充电 · 当前电量 84%",
                "电源已连接",
                "84%",
                270.0,
                false,
            ),
        ]
    {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut panel = PawPanelState::default();
        let bubble = SpeechBubble {
            title: title.into(),
            body: summary.into(),
            action_label: None,
            action: None,
            remaining_secs: 4.0,
            is_messenger_alert: false,
        };
        panel.sync_active_bubble(Some(&bubble), false, Some(category));
        let mut width = 0.0;
        let mut output = egui::FullOutput::default();
        for i in 0..3 {
            output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(i as f64 / 60.0),
                    ..Default::default()
                },
                |ctx| {
                    let frame = panel.render_top_fixed(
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 1.0 / 60.0,
                            life_time: i as f32 / 60.0,
                        },
                    );
                    width = frame.interactive_rects[0].width();
                },
            );
        }
        assert!(
            width >= 165.0 && width <= max_width,
            "{expected_primary}/{expected_secondary} HUD width out of range: {width}"
        );
        let labels = output
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                egui::Shape::Text(text) => Some(&text.galley),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            labels.iter().any(|label| label.text() == expected_primary),
            "expected HUD label {expected_primary:?}, got {:?}",
            labels.iter().map(|g| g.text()).collect::<Vec<_>>()
        );
        assert!(
            labels.iter().any(|label| label.text() == expected_secondary),
            "expected HUD secondary label {expected_secondary:?}, got {:?}",
            labels.iter().map(|g| g.text()).collect::<Vec<_>>()
        );
        if expect_elided {
            assert!(
                labels
                    .iter()
                    .any(|label| label.text() == expected_primary && label.elided),
                "long Bluetooth device name must elide cleanly"
            );
        }
    }
}

#[test]
fn slim_messenger_notice_shows_hairline_red_dot_and_hover_wakes_capsule() {
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::assist::safe_clipboard::SafeClipboardService;
    use crate::config::{PawAnchorMode, PawTab};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    fn count_red_dots(output: &egui::FullOutput) -> usize {
        output
            .shapes
            .iter()
            .filter(|cs| {
                matches!(
                    &cs.shape,
                    egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
                )
            })
            .count()
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        paw_top_auto_avoid: true,
        paw_capsule_hover_expand: true,
        paw_treasure_bag_events: true,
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
    let wechat = [UnreadItem::unidentified(MessengerClient::WeChat)];

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_top_avoid_overlap(true);

    let mut run = |panel: &mut PawPanelState, cursor: Option<Pos2>, pressed: Option<bool>, t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some(p) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: p,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut out_ret = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                out_ret = panel.render_top_fixed(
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
                        unreads: &wechat,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: pressed == Some(true),
                        pointer_down: pressed == Some(true),
                        dt_anim: 0.025,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, out_ret)
    };

    // 1. 进入细条避让态 + 微信未读：保持极窄细条（<= 12pt）并在横条内缀 1 颗红点，不塞缩小图标
    let mut slim_rect = Rect::NOTHING;
    let mut slim_full = egui::FullOutput::default();
    for i in 0..6 {
        let (full, out) = run(&mut panel, None, None, i as f64 * 0.025);
        slim_rect = out.interactive_rects[0];
        slim_full = full;
    }
    assert!(panel.is_top_avoid_slim(), "must enter slim mode with WeChat unread");
    assert!(
        slim_rect.height() <= 12.0,
        "slim hairline with pending reminder must stay thin (<= 12pt), got {}",
        slim_rect.height()
    );
    assert_eq!(
        count_red_dots(&slim_full),
        1,
        "slim hairline with pending reminder must render a single red dot"
    );

    // 2. 鼠标悬停细条：平滑唤回完整胶囊，且因冷却保护不瞬间抢展大面板
    let hover_pt = slim_rect.center();
    let mut woken_rect = Rect::NOTHING;
    for i in 0..6 {
        let (_, out) = run(&mut panel, Some(hover_pt), None, 0.20 + i as f64 * 0.025);
        woken_rect = out.interactive_rects[0];
    }
    assert!(
        !panel.is_top_avoid_slim(),
        "hovering slim hairline with pending reminder must wake the full capsule"
    );
    assert!(
        woken_rect.height() >= 30.0,
        "woken capsule should restore full capsule height: {woken_rect:?}"
    );
    assert!(
        !panel.open,
        "waking from slim hairline must NOT immediately hover-expand into big panel"
    );

    // 3. 点击唤回后的微信图标，应派发 OpenMessenger(WeChat)
    let wechat_pt = Pos2::new(woken_rect.left() + 22.0, woken_rect.center().y);
    let mut cmds = Vec::new();
    for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
        let (_, out) = run(&mut panel, Some(wechat_pt), p, 0.50 + idx as f64 * 0.025);
        cmds.extend(out.commands);
    }
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            StageCommand::OpenMessenger(Some(u)) if u.client == MessengerClient::WeChat
        )),
        "clicking woken WeChat reminder icon must open WeChat: {cmds:?}"
    );
}

#[test]
fn collapsed_capsule_icons_share_water_radius_and_show_red_dots_on_reminders_and_alerts() {
    use crate::assist::ai_quota::{
        AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
        AiQuotaWindow,
    };
    use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
    use crate::config::{
        PawAnchorMode, PawVisibility, PersistedReminder, PersistedReminderKind,
        PersistedReminderState,
    };
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    // 1. QQ/微信/企微/飞书/钉钉/腾讯会议在收起态与喝水图标保持一致尺寸
    for icon in [
        PawBagIcon::Qq,
        PawBagIcon::WeChat,
        PawBagIcon::WeCom,
        PawBagIcon::Feishu,
        PawBagIcon::DingTalk,
        PawBagIcon::TencentMeeting,
    ] {
        assert_eq!(
            compact_notice_radius(icon, 10.0, 1.0),
            compact_notice_radius(PawBagIcon::Water, 10.0, 1.0),
            "{icon:?} compact radius must match Water"
        );
    }

    // 2. 喝水提醒 + 低电量无线设备 + 低额度 AI 额度均展示右上角红点
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        capsule_show_clock: true,
        capsule_show_wireless: true,
        capsule_show_ai_quota: true,
        ..Settings::default()
    };
    settings.ai_quota.enabled = true;
    settings.ai_quota.low_quota_threshold_pct = 20;
    settings.ai_quota.selected_account_id = "acc-low".into();
    settings.ai_quota.accounts = vec![AiAccount {
        id: "acc-low".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        ..AiAccount::default()
    }];

    let mut ai_state = AiQuotaStateSnapshot::default();
    ai_state.statuses.insert(
        "acc-low".into(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Pro".into(),
            updated_at_ts: now.timestamp(),
            windows: vec![AiQuotaWindow {
                label: "5h".into(),
                window_secs: Some(18000),
                remaining_pct: 12.0,
                reset_at_ts: None,
                count_detail: None,
            }],
            wallet: None,
            local_tokens: None,
        }),
    );

    let bt_devices = vec![BtDevice {
        id: "dev-low".into(),
        name: "低电耳机".into(),
        battery: Some(15),
        kind: BtDeviceKind::Headphones,
        charging: Some(false),
        connected: true,
        source: BatterySource::default(),
        is_receiver_24g: false,
        updated_unix: 0,
        airpods_detail: None,
        tws_battery: None,
    }];
    super::set_active_bt_devices(&ctx, &bt_devices);

    let mut daily = DailyState::default();
    daily.reminders.push(PersistedReminder {
        id: "water-dot".into(),
        kind: PersistedReminderKind::Water,
        state: PersistedReminderState::Pending,
        summary: "喝口温水".into(),
        created_unix: now.timestamp(),
        expires_unix: now.timestamp() + 3600,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: None,
    });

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
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ai_quota_snapshot: Some(ai_state),
        ..Default::default()
    };

    let mut full = egui::FullOutput::default();
    for i in 0..3 {
        full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(i as f64 * 0.05),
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
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.05,
                        life_time: i as f32 * 0.05,
                    },
                );
            },
        );
    }
    let red_dots = full
        .shapes
        .iter()
        .filter(|cs| {
            matches!(
                &cs.shape,
                egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
            )
        })
        .count();
    assert_eq!(
        red_dots, 3,
        "Water reminder + low-battery Wireless + low-quota AI Quota should render 3 red dots"
    );
}

#[test]
fn inline_quick_notice_morphs_single_top_capsule_without_detached_popover() {
    use crate::assist::mail_otp::OtpDelivery;
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::config::{
        PawAnchorMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
    };
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let now_unix = now.timestamp();
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_treasure_bag_events: true,
        ..Default::default()
    };
    settings.mail_otp.enabled = true;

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
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});

    let water_reminder = PersistedReminder {
        id: "water-due".into(),
        kind: PersistedReminderKind::Water,
        state: PersistedReminderState::Pending,
        summary: "喝口温水润润喉".into(),
        created_unix: now_unix,
        expires_unix: now_unix + 3600,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: None,
    };
    let mut daily = DailyState::default();
    daily.reminders.push(water_reminder.clone());

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let run = |panel: &mut PawPanelState,
               daily: &mut DailyState,
               otps: &[OtpDelivery],
               unreads: &[UnreadItem],
               cursor: Option<Pos2>,
               pressed: Option<bool>,
               esc: bool,
               t: f64|
     -> (egui::FullOutput, PawFrameOutput) {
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
        } else {
            events.push(egui::Event::PointerGone);
        }
        if esc {
            events.push(egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut paw_out = PawFrameOutput::default();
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
                        now,
                        settings: &settings,
                        daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: otps,
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads,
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

    // 1. 初始收起态 + 单个喝水提醒打开 notice_popover_open：原地变形为单一顶部胶囊，零第二浮卡
    panel.notice_popover_open = true;
    let mut inline_full = egui::FullOutput::default();
    let mut inline_out = PawFrameOutput::default();
    for i in 0..3 {
        let (full, out) = run(&mut panel, &mut daily, &[], &[], None, None, false, i as f64 * 0.05);
        inline_full = full;
        inline_out = out;
    }
    assert!(panel.notice_popover_open);
    assert!(
        panel.top_last_popover_rect.is_none(),
        "single quick notice on top capsule must NOT render a detached second popover below"
    );
    assert_eq!(
        inline_out.interactive_rects.len(),
        1,
        "inline quick notice must have exactly one unified capsule rect: {:?}",
        inline_out.interactive_rects
    );
    let capsule_rect = inline_out.interactive_rects[0];
    assert!(
        capsule_rect.height() <= 42.0,
        "unified inline quick notice capsule height must stay <= 42pt, got {}",
        capsule_rect.height()
    );

    let mut texts = Vec::new();
    for cs in &inline_full.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let title_r = texts
        .iter()
        .find(|(t, _)| t == "喝水时间到了")
        .map(|(_, r)| *r)
        .expect("inline capsule must show 喝水时间到了");
    let snooze_r = texts
        .iter()
        .find(|(t, _)| t == "稍后")
        .map(|(_, r)| *r)
        .expect("inline capsule must show 稍后");
    let drink_r = texts
        .iter()
        .find(|(t, _)| t == "喝一杯")
        .map(|(_, r)| *r)
        .expect("inline capsule must show 喝一杯");
    for (label, rect) in [
        ("喝水时间到了", title_r),
        ("稍后", snooze_r),
        ("喝一杯", drink_r),
    ] {
        assert!(
            capsule_rect.expand(1.5).contains_rect(rect),
            "{label} ({rect:?}) must render inside the single capsule rect ({capsule_rect:?})"
        );
    }
    assert!(
        title_r.right() < snooze_r.left() && snooze_r.right() < drink_r.left(),
        "inline quick notice layout must order [title] [稍后] [喝一杯] without overlap: title={title_r:?}, snooze={snooze_r:?}, drink={drink_r:?}"
    );

    // 2. 悬停在内联轻提醒胶囊上超过 0.3s 绝不得误触自动展开大面板
    for i in 0..8 {
        let _ = run(
            &mut panel,
            &mut daily,
            &[],
            &[],
            Some(drink_r.center()),
            None,
            false,
            0.20 + i as f64 * 0.05,
        );
    }
    assert!(
        !panel.open && panel.notice_popover_open,
        "hovering inline quick notice must NOT auto-expand the workbench drawer"
    );

    // 3. 点击「喝一杯」直接派发 StageCommand::DrinkWater 并平滑收起回正常胶囊
    let mut cmds = Vec::new();
    for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
        let (_, out) = run(
            &mut panel,
            &mut daily,
            &[],
            &[],
            Some(drink_r.center()),
            p,
            false,
            0.70 + idx as f64 * 0.05,
        );
        assert!(
            out.paw_pressed_center_win.is_none(),
            "clicking inline action button must not trigger paw drag/toggle"
        );
        cmds.extend(out.commands);
    }
    assert!(
        cmds.iter().any(|c| matches!(c, StageCommand::DrinkWater)),
        "clicking 喝一杯 in inline capsule must emit StageCommand::DrinkWater: {cmds:?}"
    );
    assert!(
        !panel.notice_popover_open && !panel.open,
        "clicking 喝一杯 should collapse inline notice without opening workbench"
    );

    // 4. 再次打开并点击「稍后」派发 SnoozeReminder
    panel.toggle_notice_popover(Some("rem-water-due"));
    let (snooze_full, _) = run(&mut panel, &mut daily, &[], &[], None, None, false, 0.90);
    let mut snooze_texts = Vec::new();
    for cs in &snooze_full.shapes {
        collect_texts(&cs.shape, &mut snooze_texts);
    }
    let snooze_pt = snooze_texts
        .iter()
        .find(|(t, _)| t == "稍后")
        .expect("稍后 button visible")
        .1
        .center();
    let mut snooze_cmds = Vec::new();
    for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
        let (_, out) = run(
            &mut panel,
            &mut daily,
            &[],
            &[],
            Some(snooze_pt),
            p,
            false,
            1.0 + idx as f64 * 0.05,
        );
        snooze_cmds.extend(out.commands);
    }
    assert!(
        snooze_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::SnoozeReminder { id, .. } if id == "water-due")),
        "clicking 稍后 must emit SnoozeReminder: {snooze_cmds:?}"
    );
    assert!(!panel.notice_popover_open);

    // 5. 按 Esc 与点击外部空白均能优雅收起内联轻提醒
    panel.toggle_notice_popover(Some("rem-water-due"));
    let _ = run(&mut panel, &mut daily, &[], &[], None, None, false, 1.20);
    assert!(panel.notice_popover_open);
    let _ = run(&mut panel, &mut daily, &[], &[], None, None, true, 1.25);
    assert!(!panel.notice_popover_open, "Esc must dismiss inline quick notice");

    panel.toggle_notice_popover(Some("rem-water-due"));
    let _ = run(&mut panel, &mut daily, &[], &[], None, None, false, 1.30);
    let outside = Pos2::new(4.0, screen.bottom() - 4.0);
    let _ = run(&mut panel, &mut daily, &[], &[], Some(outside), Some(true), false, 1.35);
    let _ = run(&mut panel, &mut daily, &[], &[], Some(outside), Some(false), false, 1.40);
    assert!(!panel.notice_popover_open, "clicking outside must dismiss inline quick notice");

    // 6. 单条邮箱验证码同样原地变形在胶囊内，点击「复制」派发 CopyOtp
    daily.reminders.clear();
    let otp = [OtpDelivery {
        code: "123456".into(),
        sender: "Test".into(),
        subject: "Login".into(),
        received_hhmm: "12:00".into(),
        arrived_at: Instant::now(),
        copied: false,
    }];
    panel.notice_popover_open = true;
    panel.notice_popover_item = None;
    let (otp_full, otp_out) = run(&mut panel, &mut daily, &otp, &[], None, None, false, 1.50);
    assert!(panel.top_last_popover_rect.is_none());
    assert_eq!(otp_out.interactive_rects.len(), 1);
    let otp_cap = otp_out.interactive_rects[0];
    assert!(otp_cap.height() <= 42.0);
    let mut otp_texts = Vec::new();
    for cs in &otp_full.shapes {
        collect_texts(&cs.shape, &mut otp_texts);
    }
    assert!(
        otp_texts.iter().any(|(t, r)| t == "邮箱验证码 123456" && otp_cap.expand(1.5).contains_rect(*r)),
        "single OTP inline capsule must display 邮箱验证码 123456 inside capsule: {otp_texts:?}"
    );
    let copy_pt = otp_texts
        .iter()
        .find(|(t, r)| t == "复制" && otp_cap.expand(1.5).contains_rect(*r))
        .expect("single OTP inline capsule must display 复制 inside capsule")
        .1
        .center();
    let mut otp_cmds = Vec::new();
    for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
        let (_, out) = run(
            &mut panel,
            &mut daily,
            &otp,
            &[],
            Some(copy_pt),
            p,
            false,
            1.60 + idx as f64 * 0.05,
        );
        otp_cmds.extend(out.commands);
    }
    assert!(
        otp_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::CopyOtp(code) if code == "123456")),
        "clicking 复制 must emit StageCommand::CopyOtp: {otp_cmds:?}"
    );

    // 7. 多条提醒并存时：旧版「待处理提醒 (N)」下拉浮卡彻底关闭；
    //    点击单条轻提醒仍原地变形在胶囊内，未指定单条不再弹出第二浮卡
    daily.reminders.push(water_reminder);
    let unreads = [UnreadItem::unidentified(MessengerClient::WeChat)];
    panel.toggle_notice_popover(None);
    let (list_full, list_out) =
        run(&mut panel, &mut daily, &[], &unreads, None, None, false, 1.80);
    assert!(
        panel.top_last_popover_rect.is_none() && !panel.notice_popover_open,
        "multi-item legacy 待处理提醒 dropdown popover must stay disabled"
    );
    assert_eq!(list_out.interactive_rects.len(), 1);
    let mut list_texts = Vec::new();
    for cs in &list_full.shapes {
        collect_texts(&cs.shape, &mut list_texts);
    }
    assert!(
        list_texts.iter().all(|(t, _)| !t.contains("待处理提醒")),
        "must never render legacy 待处理提醒 header: {list_texts:?}"
    );

    // 多条提醒并存下，选中单条喝水提醒仍在胶囊本体内原地变形，零下拉浮卡
    panel.toggle_notice_popover(Some("rem-water-due"));
    let (multi_inline_full, multi_inline_out) =
        run(&mut panel, &mut daily, &[], &unreads, None, None, false, 1.90);
    assert!(
        panel.top_last_popover_rect.is_none() && multi_inline_out.interactive_rects.len() == 1,
        "selecting water notice with multiple pending items must morph inline inside capsule"
    );
    let mut multi_inline_texts = Vec::new();
    for cs in &multi_inline_full.shapes {
        collect_texts(&cs.shape, &mut multi_inline_texts);
    }
    assert!(
        multi_inline_texts.iter().any(|(t, _)| t == "喝一杯"),
        "inline quick notice must show action button inside capsule: {multi_inline_texts:?}"
    );
    assert!(
        multi_inline_texts.iter().all(|(t, _)| !t.contains("待处理提醒")),
        "inline quick notice must never render 待处理提醒: {multi_inline_texts:?}"
    );
}

#[test]
fn privacy_dots_expand_capsule_width_and_render_orange_and_green_dots() {
    use crate::config::{PawAnchorMode, PawVisibility, Settings};
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use crate::shell::system_status::PrivacyUsage;

    fn collect_circle_fills(shape: &egui::Shape, out: &mut Vec<Color32>) {
        match shape {
            egui::Shape::Circle(c) => out.push(c.fill),
            egui::Shape::Vec(list) => {
                for child in list {
                    collect_circle_fills(child, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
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
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    let run = |panel: &mut PawPanelState, daily: &mut DailyState, t: f64| {
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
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
                        dt_anim: 0.05,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out)
    };

    super::set_active_privacy_usage(&ctx, PrivacyUsage::default());
    let (_, base_out) = run(&mut panel, &mut daily, 0.1);
    let base_w = base_out.interactive_rects[0].width();

    super::set_active_privacy_usage(
        &ctx,
        PrivacyUsage {
            mic_apps: vec!["腾讯会议".into()],
            cam_apps: vec!["腾讯会议".into()],
        },
    );
    let (priv_full, priv_out) = run(&mut panel, &mut daily, 0.2);
    let priv_w = priv_out.interactive_rects[0].width();
    assert!(
        priv_w > base_w + 15.0,
        "active mic+cam privacy dots must expand capsule width: base={base_w}, with_dots={priv_w}"
    );

    let mut fills = Vec::new();
    for cs in &priv_full.shapes {
        collect_circle_fills(&cs.shape, &mut fills);
    }
    let has_orange = fills.iter().any(|c| c.r() == 255 && c.g() == 149 && c.b() == 0 && c.a() > 200);
    let has_green = fills.iter().any(|c| c.r() == 48 && c.g() == 209 && c.b() == 88 && c.a() > 200);
    assert!(has_orange, "collapsed capsule must render persistent orange mic dot");
    assert!(has_green, "collapsed capsule must render persistent green cam dot");
}

#[test]
fn messenger_arrival_shows_compact_single_line_live_banner_and_opens_on_click() {
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::{
        PawAnchorMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
    };
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    fn count_red_dots(output: &egui::FullOutput) -> usize {
        fn visit(shape: &egui::Shape, count: &mut usize) {
            match shape {
                egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48) => {
                    *count += 1;
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit(child, count);
                    }
                }
                _ => {}
            }
        }
        let mut count = 0;
        for cs in &output.shapes {
            visit(&cs.shape, &mut count);
        }
        count
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let now_unix = now.timestamp();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_treasure_bag_events: true,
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
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let run = |panel: &mut PawPanelState,
               daily: &mut DailyState,
               unreads: &[UnreadItem],
               cursor: Option<Pos2>,
               pressed: Option<bool>,
               dt: f32,
               t: f64|
     -> (egui::FullOutput, PawFrameOutput) {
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
        } else {
            events.push(egui::Event::PointerGone);
        }
        let mut paw_out = PawFrameOutput::default();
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
                        unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: pressed == Some(true),
                        pointer_down: pressed == Some(true),
                        dt_anim: dt,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out)
    };

    // 1. 微信新消息到达：收起态原地变形为紧凑单行横幅（图2风格），宽度自适应且远窄于 348pt，~5.5s 后自然收起并保留未读图标
    let wechat = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 101,
        window: 201,
    };
    let wechat_bubble = SpeechBubble {
        title: "微信有新消息".into(),
        body: String::new(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(Some(wechat))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        reminders_managed: true,
        bag_is_presenting: true,
        reminder_dispatch_key: Some("messenger-alert-WeChat-101".into()),
        ..Default::default()
    };
    panel.sync_active_bubble(Some(&wechat_bubble), false, Some(NotifyCategory::Messenger));
    let stamp1 = Instant::now();
    panel.update_routed_popover(false, Some(stamp1));

    let mut t = 0.0_f64;
    let mut live_full = egui::FullOutput::default();
    let mut live_out = PawFrameOutput::default();
    for _ in 0..3 {
        let (full, out) = run(&mut panel, &mut daily, &[wechat], None, None, 0.05, t);
        live_full = full;
        live_out = out;
        t += 0.05;
    }
    assert_eq!(
        panel.live_notice_key.as_deref(),
        Some("messenger-alert-WeChat-101")
    );
    assert!(panel.top_last_popover_rect.is_none());
    assert_eq!(live_out.interactive_rects.len(), 1);
    let cap = live_out.interactive_rects[0];
    let drawn_paw = panel.top_last_paw_rect.expect("compact live banner rect");
    assert!(
        cap.width() >= 190.0 && cap.width() <= 260.0,
        "compact WeChat arrival banner must auto-fit cleanly below 260pt (far narrower than 348pt), got {}",
        cap.width()
    );
    assert!(
        drawn_paw.height() <= 39.0 && cap.height() <= 42.0,
        "compact WeChat arrival banner height must match single-line pill: paw={drawn_paw:?}, hit={cap:?}"
    );

    let mut texts = Vec::new();
    for cs in &live_full.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let title_r = texts
        .iter()
        .find(|(s, _)| s == "微信有新消息")
        .map(|(_, r)| *r)
        .expect("WeChat live banner must render 微信有新消息");
    let view_r = texts
        .iter()
        .find(|(s, _)| s == "查看")
        .map(|(_, r)| *r)
        .expect("WeChat live banner must render 查看 button");
    assert!(
        cap.expand(1.5).contains_rect(title_r) && cap.expand(1.5).contains_rect(view_r),
        "banner text and button must stay inside single capsule: cap={cap:?}, title={title_r:?}, btn={view_r:?}"
    );
    assert!(
        title_r.right() < view_r.left(),
        "title and 查看 must not overlap: title={title_r:?}, btn={view_r:?}"
    );

    // 悬停在消息横幅上不得误触自动展开大面板
    for _ in 0..8 {
        let _ = run(
            &mut panel,
            &mut daily,
            &[wechat],
            Some(view_r.center()),
            None,
            0.05,
            t,
        );
        t += 0.05;
    }
    assert!(
        !panel.open,
        "hovering messenger live banner must NOT auto-expand big panel"
    );

    // 移开鼠标并推进超过 5.5s，横幅自动折叠回常态收起胶囊且保留微信未读图标与红点
    let mut expired_full = egui::FullOutput::default();
    let mut expired_out = PawFrameOutput::default();
    for _ in 0..120 {
        let (full, out) = run(&mut panel, &mut daily, &[wechat], None, None, 0.05, t);
        expired_full = full;
        expired_out = out;
        t += 0.05;
    }
    assert!(
        panel.live_notice_key.is_none(),
        "WeChat arrival banner must expire after ~5.5s"
    );
    let mut expired_texts = Vec::new();
    for cs in &expired_full.shapes {
        collect_texts(&cs.shape, &mut expired_texts);
    }
    assert!(
        !expired_texts.iter().any(|(s, _)| s == "查看" || s == "微信有新消息"),
        "expired capsule must fold back without banner labels: {expired_texts:?}"
    );
    assert!(
        expired_out.interactive_rects[0].width() <= 120.0,
        "expired capsule must return to normal collapsed width, got {}",
        expired_out.interactive_rects[0].width()
    );
    assert!(
        count_red_dots(&expired_full) >= 1,
        "expired capsule must keep unread WeChat badge red dot"
    );

    // 2. QQ 新消息到达并点击「查看」：派发 OpenMessenger(QQ) 且立即清除横幅
    let qq = UnreadItem {
        client: MessengerClient::Qq,
        pid: 202,
        window: 302,
    };
    let qq_bubble = SpeechBubble {
        title: "QQ有新消息".into(),
        body: String::new(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(Some(qq))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    panel.reminder_dispatch_key = Some("messenger-alert-Qq-202".into());
    panel.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));
    panel.update_routed_popover(false, Some(stamp1 + std::time::Duration::from_secs(7)));

    let mut qq_full = egui::FullOutput::default();
    let mut qq_out = PawFrameOutput::default();
    for _ in 0..3 {
        let (full, out) = run(&mut panel, &mut daily, &[wechat, qq], None, None, 0.05, t);
        qq_full = full;
        qq_out = out;
        t += 0.05;
    }
    assert!(
        qq_out.interactive_rects[0].width() <= 260.0,
        "QQ compact arrival banner must stay compact, got {}",
        qq_out.interactive_rects[0].width()
    );
    let mut qq_texts = Vec::new();
    for cs in &qq_full.shapes {
        collect_texts(&cs.shape, &mut qq_texts);
    }
    assert!(
        qq_texts.iter().any(|(s, _)| s == "QQ有新消息"),
        "QQ banner must render QQ有新消息: {qq_texts:?}"
    );
    let qq_view_pt = qq_texts
        .iter()
        .find(|(s, _)| s == "查看")
        .expect("QQ banner must render 查看 button")
        .1
        .center();

    let mut cmds = Vec::new();
    for down in [Some(true), Some(false)] {
        let (_, out) = run(
            &mut panel,
            &mut daily,
            &[wechat, qq],
            Some(qq_view_pt),
            down,
            0.05,
            t,
        );
        cmds.extend(out.commands);
        t += 0.05;
    }
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            StageCommand::ResolveReminder { key, action }
                if key == "messenger-alert-Qq-202"
                    && matches!(action.as_ref(), StageCommand::OpenMessenger(Some(u)) if *u == qq)
        )),
        "clicking 查看 on managed QQ live banner must emit ResolveReminder(OpenMessenger(QQ)): {cmds:?}"
    );
    assert!(
        panel.live_notice_key.is_none() && !panel.open,
        "clicking 查看 must clear live banner without expanding panel"
    );

    // 3. 独立/非托管模式下多条提醒并存时，新到达并同步的 QQ 通知同样展示紧凑横幅，点击「查看」直接发出 OpenMessenger
    let mut standalone = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    daily.reminders.push(PersistedReminder {
        id: "water-due".into(),
        kind: PersistedReminderKind::Water,
        state: PersistedReminderState::Pending,
        summary: "喝口温水润润喉".into(),
        created_unix: now_unix,
        expires_unix: now_unix + 3600,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: None,
    });
    for _ in 0..160 {
        let _ = run(&mut standalone, &mut daily, &[], None, None, 0.05, t);
        t += 0.05;
    }
    assert!(standalone.live_notice_key.is_none());
    standalone.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));

    let mut multi_full = egui::FullOutput::default();
    let mut multi_out = PawFrameOutput::default();
    for _ in 0..3 {
        let (full, out) = run(&mut standalone, &mut daily, &[qq], None, None, 0.05, t);
        multi_full = full;
        multi_out = out;
        t += 0.05;
    }
    assert!(
        standalone.live_notice_key.is_some(),
        "new QQ unread must show live banner even alongside existing Water reminder"
    );
    assert!(multi_out.interactive_rects[0].width() <= 260.0);
    let mut multi_texts = Vec::new();
    for cs in &multi_full.shapes {
        collect_texts(&cs.shape, &mut multi_texts);
    }
    let multi_view_pt = multi_texts
        .iter()
        .find(|(s, _)| s == "查看")
        .expect("standalone QQ live banner must render 查看 button")
        .1
        .center();
    let mut direct_cmds = Vec::new();
    for down in [Some(true), Some(false)] {
        let (_, out) = run(
            &mut standalone,
            &mut daily,
            &[qq],
            Some(multi_view_pt),
            down,
            0.05,
            t,
        );
        direct_cmds.extend(out.commands);
        t += 0.05;
    }
    assert!(
        direct_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::OpenMessenger(Some(u)) if *u == qq)),
        "clicking 查看 in standalone mode must emit OpenMessenger(QQ): {direct_cmds:?}"
    );
    assert!(standalone.live_notice_key.is_none());
}

#[test]
fn messenger_arrival_wakes_top_avoid_slim_banner_and_refolds_after_expiry() {
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::PawAnchorMode;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    fn count_red_dots(output: &egui::FullOutput) -> usize {
        output
            .shapes
            .iter()
            .filter(|cs| {
                matches!(
                    &cs.shape,
                    egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
                )
            })
            .count()
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    // 关闭 reduce_motion 以验证真实弹簧唤醒路径不会在第 1 帧把到达横幅吞掉
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: false,
        paw_top_auto_avoid: true,
        paw_treasure_bag_events: true,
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
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_top_avoid_overlap(true);
    panel.reminders_managed = true;

    let run = |panel: &mut PawPanelState,
               daily: &mut DailyState,
               unreads: &[UnreadItem],
               dt: f32,
               t: f64|
     -> (egui::FullOutput, PawFrameOutput) {
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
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
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: dt,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out)
    };

    // 1. 最大化遮挡下进入细条避让态
    let mut t = 0.0_f64;
    let mut slim_rect = Rect::NOTHING;
    for _ in 0..30 {
        let (_, out) = run(&mut panel, &mut daily, &[], 0.025, t);
        slim_rect = out.interactive_rects[0];
        t += 0.025;
    }
    assert!(panel.is_top_avoid_slim(), "must start in slim hairline mode");
    assert!(slim_rect.height() <= 12.0, "slim rect={slim_rect:?}");

    // 2. 微信新消息到达：临时唤醒细条展示紧凑单行横幅
    let wechat = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 501,
        window: 601,
    };
    let bubble = SpeechBubble {
        title: "微信有新消息".into(),
        body: String::new(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(Some(wechat))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    let stamp1 = Instant::now();
    panel.bag_is_presenting = true;
    panel.reminder_dispatch_key = Some("messenger-alert-WeChat-501".into());
    panel.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));
    panel.update_routed_popover(false, Some(stamp1));

    let mut woken_full = egui::FullOutput::default();
    let mut woken_out = PawFrameOutput::default();
    for _ in 0..32 {
        let (full, out) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
        woken_full = full;
        woken_out = out;
        t += 0.025;
    }
    assert!(
        !panel.is_top_avoid_slim(),
        "incoming WeChat arrival must temporarily wake top capsule out of slim hairline"
    );
    assert_eq!(
        panel.live_notice_key.as_deref(),
        Some("messenger-alert-WeChat-501")
    );
    let woken_cap = woken_out.interactive_rects[0];
    assert!(
        woken_cap.width() <= 260.0 && woken_cap.height() >= 32.0,
        "woken WeChat banner must render at compact pill dimensions: {woken_cap:?}"
    );
    let mut woken_texts = Vec::new();
    for cs in &woken_full.shapes {
        collect_texts(&cs.shape, &mut woken_texts);
    }
    assert!(
        woken_texts.iter().any(|(s, _)| s == "微信有新消息")
            && woken_texts.iter().any(|(s, _)| s == "查看"),
        "woken WeChat banner must show title and 查看: {woken_texts:?}"
    );

    // 3. 5.5s 到期后自动折回细条避让态并保留红点提示
    let mut refold_full = egui::FullOutput::default();
    let mut refold_rect = Rect::NOTHING;
    for _ in 0..260 {
        let (full, out) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
        refold_full = full;
        refold_rect = out.interactive_rects[0];
        t += 0.025;
    }
    assert!(panel.live_notice_key.is_none());
    assert!(
        panel.is_top_avoid_slim() && refold_rect.height() <= 12.0,
        "top capsule must fold back into slim hairline after 5.5s expiry: slim_t={}, rect={refold_rect:?}",
        panel.top_avoid_slim_t
    );
    assert_eq!(
        count_red_dots(&refold_full),
        1,
        "refolded slim hairline must retain red dot for unread WeChat"
    );

    // 4. 同账号再次收到新消息（display_stamp 刷新）时，seen_notice_keys 不得拦截，须再次唤醒横幅
    panel.update_routed_popover(false, Some(stamp1 + std::time::Duration::from_secs(7)));
    let mut second_full = egui::FullOutput::default();
    for _ in 0..32 {
        let (full, _) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
        second_full = full;
        t += 0.025;
    }
    assert!(
        !panel.is_top_avoid_slim()
            && panel.live_notice_key.as_deref() == Some("messenger-alert-WeChat-501"),
        "fresh WeChat dispatch must wake slim hairline again for another 5.5s banner"
    );
    let mut second_texts = Vec::new();
    for cs in &second_full.shapes {
        collect_texts(&cs.shape, &mut second_texts);
    }
    assert!(
        second_texts.iter().any(|(s, _)| s == "微信有新消息")
            && second_texts.iter().any(|(s, _)| s == "查看"),
        "second WeChat dispatch must render compact banner again: {second_texts:?}"
    );
}

#[test]
fn messenger_live_banner_renders_ignore_and_view_and_emits_ignore_messenger() {
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::PawAnchorMode;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        ..Settings::default()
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
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let run = |panel: &mut PawPanelState,
               daily: &mut DailyState,
               unreads: &[UnreadItem],
               cursor: Option<Pos2>,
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
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                events,
                ..Default::default()
            },
            |ctx| {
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
                        unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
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

    // 1. Managed QQ live banner renders both「忽略」and「查看」, clicking「忽略」emits ResolveReminder(IgnoreMessenger(QQ))
    let qq = UnreadItem {
        client: MessengerClient::Qq,
        pid: 707,
        window: 808,
    };
    let qq_bubble = SpeechBubble {
        title: "QQ有新消息".into(),
        body: String::new(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(Some(qq))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        reminders_managed: true,
        bag_is_presenting: true,
        reminder_dispatch_key: Some("messenger-alert-Qq-707".into()),
        ..Default::default()
    };
    panel.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));

    let mut t = 0.0_f64;
    let mut full = egui::FullOutput::default();
    let mut out = PawFrameOutput::default();
    for _ in 0..3 {
        let res = run(&mut panel, &mut daily, &[qq], None, None, t);
        full = res.0;
        out = res.1;
        t += 0.05;
    }
    assert!(
        out.interactive_rects[0].width() <= 260.0,
        "QQ banner with 忽略 + 查看 must stay compact <= 260pt, got {}",
        out.interactive_rects[0].width()
    );
    let mut texts = Vec::new();
    for cs in &full.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let title_r = texts
        .iter()
        .find(|(s, _)| s == "QQ有新消息")
        .expect("QQ banner title")
        .1;
    let ignore_r = texts
        .iter()
        .find(|(s, _)| s == "忽略")
        .expect("QQ banner must render 忽略 chip")
        .1;
    let view_r = texts
        .iter()
        .find(|(s, _)| s == "查看")
        .expect("QQ banner must render 查看 button")
        .1;
    assert!(
        title_r.right() < ignore_r.left() && ignore_r.right() < view_r.left(),
        "layout must order title < 忽略 < 查看 without overlap: title={title_r:?}, ign={ignore_r:?}, view={view_r:?}"
    );

    let mut cmds = Vec::new();
    for down in [Some(true), Some(false)] {
        let (_, frame_out) = run(
            &mut panel,
            &mut daily,
            &[qq],
            Some(ignore_r.center()),
            down,
            t,
        );
        cmds.extend(frame_out.commands);
        t += 0.05;
    }
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            StageCommand::ResolveReminder { key, action }
                if key == "messenger-alert-Qq-707"
                    && matches!(action.as_ref(), StageCommand::IgnoreMessenger(Some(u)) if *u == qq)
        )),
        "clicking 忽略 on managed QQ live banner must emit ResolveReminder(IgnoreMessenger(QQ)): {cmds:?}"
    );
    assert!(
        panel.live_notice_key.is_none() && !panel.open,
        "clicking 忽略 must clear live banner without expanding panel"
    );

    // 2. Standalone WeChat live banner emits direct IgnoreMessenger(WeChat)
    let wechat = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 909,
        window: 1010,
    };
    let wx_bubble = SpeechBubble {
        title: "微信有新消息".into(),
        body: String::new(),
        action_label: Some("查看".into()),
        action: Some(BubbleAction::OpenMessenger(Some(wechat))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    let mut standalone = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    standalone.sync_active_bubble(Some(&wx_bubble), false, Some(NotifyCategory::Messenger));
    let mut wx_full = egui::FullOutput::default();
    for _ in 0..3 {
        let (f, _) = run(&mut standalone, &mut daily, &[wechat], None, None, t);
        wx_full = f;
        t += 0.05;
    }
    let mut wx_texts = Vec::new();
    for cs in &wx_full.shapes {
        collect_texts(&cs.shape, &mut wx_texts);
    }
    let wx_ign_pt = wx_texts
        .iter()
        .find(|(s, _)| s == "忽略")
        .expect("WeChat live banner must render 忽略 chip")
        .1
        .center();
    let mut direct_cmds = Vec::new();
    for down in [Some(true), Some(false)] {
        let (_, frame_out) = run(
            &mut standalone,
            &mut daily,
            &[wechat],
            Some(wx_ign_pt),
            down,
            t,
        );
        direct_cmds.extend(frame_out.commands);
        t += 0.05;
    }
    assert!(
        direct_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::IgnoreMessenger(Some(u)) if *u == wechat)),
        "clicking 忽略 in standalone mode must emit direct IgnoreMessenger(WeChat): {direct_cmds:?}"
    );
    assert!(standalone.live_notice_key.is_none());
}

#[test]
fn leading_paw_orb_remains_visible_with_multiple_notices_in_capsule_and_notch() {
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::config::{PawAnchorMode, PawTopShape};
    use crate::shell::native_stage::{resolve_top_paw_canvas_with_shape, MonitorWorkArea};

    let now = Local::now();
    let monitors = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let unreads = [
        UnreadItem {
            client: MessengerClient::WeChat,
            pid: 111,
            window: 222,
        },
        UnreadItem {
            client: MessengerClient::Qq,
            pid: 333,
            window: 444,
        },
    ];

    for shape in [PawTopShape::Capsule, PawTopShape::Notch] {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let placement = resolve_top_paw_canvas_with_shape(
            0.5,
            Some(0),
            &monitors,
            shape == PawTopShape::Notch,
        );
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_top_shape: shape,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            ..Settings::default()
        };
        let mut panel = PawPanelState {
            top_capsule_morph_t: Some(1.0),
            ..Default::default()
        };
        let mut paw_rect = Rect::NOTHING;
        for i in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(i as f64 * 0.05),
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
                            unreads: &unreads,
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
                    paw_rect = panel.top_last_paw_rect.expect("capsule rect");
                },
            );
        }
        let orb_pt = Pos2::new(paw_rect.left() + 23.0, paw_rect.center().y);
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.25),
                events: vec![
                    egui::Event::PointerMoved(orb_pt),
                    egui::Event::PointerButton {
                        pos: orb_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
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
                        unreads: &unreads,
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: Some(orb_pt),
                        pointer_pressed: true,
                        pointer_down: true,
                        dt_anim: 0.05,
                        life_time: 0.25,
                    },
                );
            },
        );
    assert!(
        panel.last_press_was_paw_orb,
        "{shape:?} mode with 2+ notices must still render leftmost clickable/draggable Paw orb at {orb_pt:?} inside {paw_rect:?}"
    );
    }
}

#[test]
fn context_suggestion_english_capsule_renders_live_banner_and_emits_translate_action() {
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::{PawAnchorMode, PawTab, PawVisibility};
    use crate::shell::context_actions::ContextAction;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use crate::ui::stage_view::{BubbleAction, SpeechBubble};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_treasure_bag_events: true,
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
        reminders_managed: true,
        bag_is_presenting: true,
        reminder_dispatch_key: Some("ctx:translate:001".into()),
        ..Default::default()
    };

    let bubble = SpeechBubble {
        title: "英文 · Hello world".into(),
        body: "Hello world".into(),
        action_label: Some("翻译".into()),
        action: Some(BubbleAction::ContextAction(ContextAction::TranslateText(
            "Hello world".into(),
        ))),
        remaining_secs: 8.0,
        is_messenger_alert: false,
    };
    panel.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::ContextSuggestion));
    assert!(
        panel.synced_bubble_notice.is_some(),
        "ContextSuggestion bubble must be accepted by sync_active_bubble"
    );

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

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
        let full = ctx.run(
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
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed: matches!(
                            button,
                            Some((egui::PointerButton::Primary, true))
                        ),
                        pointer_down: matches!(button, Some((egui::PointerButton::Primary, true))),
                        dt_anim: 0.05,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, out)
    };

    let mut full = egui::FullOutput::default();
    for step in 0..3 {
        let (f, _) = run(&mut panel, None, None, 0.05 * (step + 1) as f64);
        full = f;
    }
    assert_eq!(
        panel.live_notice_key.as_deref(),
        Some("ctx:translate:001"),
        "ContextSuggestion must enter Top Island live banner immediately"
    );
    let mut texts = Vec::new();
    for cs in &full.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    assert!(
        texts.iter().any(|(s, _)| s.contains("Hello world")),
        "Top Island context capsule must render English preview, got {texts:?}"
    );
    let action_btn_pt = texts
        .iter()
        .find(|(s, _)| s == "翻译")
        .unwrap_or_else(|| panic!("Top Island context capsule must render 翻译 button, got {texts:?}"))
        .1
        .center();
    let _ = run(
        &mut panel,
        Some(action_btn_pt),
        Some((egui::PointerButton::Primary, true)),
        0.22,
    );
    let (_, rel) = run(
        &mut panel,
        Some(action_btn_pt),
        Some((egui::PointerButton::Primary, false)),
        0.26,
    );
    let emitted_translate = rel.commands.iter().any(|cmd| match cmd {
        StageCommand::ExecuteContextAction(ContextAction::TranslateText(t)) => t == "Hello world",
        StageCommand::ResolveReminder { action, .. } => matches!(
            action.as_ref(),
            StageCommand::ExecuteContextAction(ContextAction::TranslateText(t)) if t == "Hello world"
        ),
        _ => false,
    });
    assert!(
        emitted_translate,
        "clicking 翻译 pill on Top Island context capsule must emit TranslateText command, got {:?}",
        rel.commands
    );
}
