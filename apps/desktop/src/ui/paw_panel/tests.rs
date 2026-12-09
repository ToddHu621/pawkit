use super::*;

#[test]
fn top_avoidance_uses_the_regular_capsule_on_the_selected_screen() {
    use crate::shell::env_sense::rect_overlaps_top_zone;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let placement = resolve_top_paw_canvas(0.5, Some(1), &[
        MonitorWorkArea { index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 100, primary: true },
        MonitorWorkArea { index: 1, work_area: (-1920, -120, 0, 900), scale_factor_x100: 150, primary: false },
    ]);
    let mut state = PawPanelState::default();
    let compact = state.top_avoidance_screen_rect(placement, 1.0);
    state.capsule_anim_w = 340.0;
    let music = state.top_avoidance_screen_rect(placement, 1.0);
    assert!(music.0 < compact.0 && music.2 > compact.2 && music.2 < 0);
    assert!(rect_overlaps_top_zone((music.0, music.1, compact.0, music.3 + 40), music));
    assert!(!rect_overlaps_top_zone((0, -120, 1920, 925), music));
    assert!(!rect_overlaps_top_zone((music.0, music.3, music.2, music.3 + 40), music));
    state.top_avoid_slim_t = 1.0;
    assert_eq!(state.top_avoidance_screen_rect(placement, 1.0), music);
}

#[test]
fn top_capsule_bridge_only_applies_near_top_edge_when_morphed() {
    let cap = Rect::from_min_size(Pos2::new(40.0, 3.0), Vec2::new(236.0, 34.0));
    let bridge = top_capsule_hover_bridge_rect(0.0, cap, true, 1.0).expect("near top should bridge");
    assert_eq!(bridge.min.y, 0.0);
    assert_eq!(bridge.max.y, cap.max.y);
    assert_eq!(bridge.min.x, cap.min.x);

    let low = Rect::from_min_size(Pos2::new(40.0, 18.0), Vec2::new(236.0, 34.0));
    assert!(top_capsule_hover_bridge_rect(0.0, low, true, 1.0).is_none());
    assert!(top_capsule_hover_bridge_rect(0.0, cap, false, 1.0).is_none());
    assert!(top_capsule_hover_bridge_rect(0.0, cap, true, 0.05).is_none());
}

#[test]
fn health_quick_card_shows_one_action_and_leaves_other_reminders_in_the_inbox() {
    fn find_label(shape: &egui::Shape, label: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_label(shape, label)),
            _ => None,
        }
    }

    let items = [
        (PawBagIcon::Water, "water", "饮水提醒", "喝一杯", PawBagAction::DrinkWater),
        (PawBagIcon::Sedentary, "sit", "久坐提醒", "起身了", PawBagAction::DoStretch),
    ];
    let bag = PawBagSummary {
        icon: PawBagIcon::Water,
        has_more_dot: true,
        hover_tooltip: String::new(),
        items: items.into_iter().map(|(icon, key, title, action_label, action)| {
            PawBagPendingItem {
                key: key.to_owned(),
                icon,
                title: title.to_owned(),
                summary: String::new(),
                action_label: action_label.to_owned(),
                action,
                reminder_id: Some(key.to_owned()),
                can_snooze_bubble: false,
            }
        }).collect(),
    };
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(342.0, 228.0));
    let capsule = Rect::from_center_size(Pos2::new(171.0, 22.0), Vec2::new(170.0, 38.0));
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut state = PawPanelState {
        reminders_managed: true,
        ..Default::default()
    };
    let frame = |state: &mut PawPanelState, bag: &PawBagSummary, events| {
        let mut out = PawFrameOutput::default();
        let shapes = ctx.run(
            egui::RawInput { screen_rect: Some(bounds), events, ..Default::default() },
            |ctx| {
                let card = state.render_collapsed_notice_popover(
                    ctx, bounds, capsule, bag, PawTab::Music, 1.0, &mut false, &mut out,
                ).expect("reminder card fits inside the viewport");
                assert!(bounds.contains_rect(card));
                assert!((2.0..=6.0).contains(&(card.top() - capsule.bottom())),
                    "the reminder card should sit immediately below the entry: {card:?}");
            },
        ).shapes;
        (shapes, out.commands)
    };
    let click = |state: &mut PawPanelState, pos| {
        let mut commands = Vec::new();
        for pressed in [true, false] {
            let (_, actions) = frame(state, &bag, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            commands.extend(actions);
        }
        commands
    };
    let label_in = |shapes: &[egui::epaint::ClippedShape], label: &str| {
        shapes.iter().find_map(|shape| {
            find_label(&shape.shape, label).filter(|pos| shape.clip_rect.contains(*pos))
        })
    };

    state.toggle_notice_popover(Some("water"));
    let _ = frame(&mut state, &bag, vec![]);
    let (shapes, _) = frame(&mut state, &bag, vec![]);
    assert!(label_in(&shapes, "待处理提醒 (2)").is_none());
    assert!(label_in(&shapes, "起身了").is_none());
    let pos = label_in(&shapes, "喝一杯").expect("quick check-in button visible");
    let commands = click(&mut state, pos);
    assert!(matches!(commands.as_slice(),
        [StageCommand::ResolveReminder { key, action }]
            if key == "water" && matches!(action.as_ref(), StageCommand::DrinkWater)));
    assert!(!state.notice_popover_open);

    state.toggle_notice_popover(Some("sit"));
    let _ = frame(&mut state, &bag, vec![]);
    let (shapes, _) = frame(&mut state, &bag, vec![]);
    assert!(label_in(&shapes, "喝一杯").is_none());
    let pos = label_in(&shapes, "稍后").expect("quick snooze button visible");
    let commands = click(&mut state, pos);
    assert!(matches!(commands.as_slice(),
        [StageCommand::SnoozeReminder { id, .. }] if id == "sit"));
    assert!(!state.notice_popover_open);

    state.toggle_notice_popover(None);
    let mut out_none = PawFrameOutput::default();
    let _ = ctx.run(
        egui::RawInput { screen_rect: Some(bounds), ..Default::default() },
        |ctx| {
            let card = state.render_collapsed_notice_popover(
                ctx, bounds, capsule, &bag, PawTab::Music, 1.0, &mut false, &mut out_none,
            );
            assert!(
                card.is_none(),
                "多条「待处理提醒」下拉清单已移除，未指定单条时不得再弹出浮卡"
            );
        },
    );
    assert!(!state.notice_popover_open);

    let mut remaining = bag.clone();
    remaining.items.remove(0);
    let event = |pressed| vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
    ];
    state.toggle_notice_popover(Some("water"));
    frame(&mut state, &bag, vec![]);
    let (_, down) = frame(&mut state, &bag, event(true));
    assert!(down.is_empty());
    let mut out_up = PawFrameOutput::default();
    let _ = ctx.run(
        egui::RawInput { screen_rect: Some(bounds), events: event(false), ..Default::default() },
        |ctx| {
            let _ = state.render_collapsed_notice_popover(
                ctx, bounds, capsule, &remaining, PawTab::Music, 1.0, &mut false, &mut out_up,
            );
        },
    );
    assert!(out_up.commands.is_empty(), "按下一条提醒后，松手不能触发补位的下一条");
}

#[test]
fn same_process_messenger_windows_keep_distinct_row_ids() {
    let unreads = [
        UnreadItem { client: MessengerClient::Qq, pid: 200, window: 400 },
        UnreadItem { client: MessengerClient::Qq, pid: 200, window: 401 },
    ];
    let bag = resolve_paw_bag_summary_with_reminders(
        &Settings::default(), &[], Local::now(), 0.0, &[], None, &unreads, None, false, true,
    );
    assert_eq!(bag.items.len(), 1, "同一通讯软件多个未读窗口应合并为 1 个图标");
    assert_eq!(bag.items[0].icon, PawBagIcon::Qq);
    assert_eq!(bag.items[0].summary, "QQ · 2 个窗口");
    assert!(matches!(
        bag.items[0].action,
        PawBagAction::OpenMessenger(Some(target)) if target == unreads[1]
    ));

    // 未识别 toast (pid == 0) 在后时仍优先保留已识别目标且不分裂为两个 QQ 图标
    let mixed = [
        UnreadItem { client: MessengerClient::Qq, pid: 200, window: 400 },
        UnreadItem::unidentified(MessengerClient::Qq),
    ];
    let mixed_bag = resolve_paw_bag_summary_with_reminders(
        &Settings::default(), &[], Local::now(), 0.0, &[], None, &mixed, None, false, true,
    );
    assert_eq!(mixed_bag.items.len(), 1);
    assert!(matches!(
        mixed_bag.items[0].action,
        PawBagAction::OpenMessenger(Some(target)) if target == mixed[0]
    ));
}

#[test]
fn add_pending_notices_dedups_messenger_alert_against_passive_unread_and_arms_live_banner() {
    use crate::care::notify_queue::NotifyCategory;

    let ctx = egui::Context::default();
    let now = Local::now();
    let settings = Settings::default();
    let qq_unread = UnreadItem { client: MessengerClient::Qq, pid: 512, window: 900 };
    let mut state = PawPanelState {
        reminders_managed: true,
        bag_is_presenting: true,
        reminder_dispatch_key: Some("messenger-alert-Qq-512".to_owned()),
        ..Default::default()
    };

    let bubble = SpeechBubble {
        title: "QQ有新消息".to_owned(),
        body: String::new(),
        action_label: Some("查看".to_owned()),
        action: Some(BubbleAction::OpenMessenger(Some(qq_unread))),
        remaining_secs: 5.5,
        is_messenger_alert: true,
    };
    state.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));

    let mut bag = resolve_paw_bag_summary_with_reminders(
        &settings, &[], now, 0.0, &[], None, &[qq_unread], None, false, true,
    );
    state.add_pending_notices(&mut bag, &settings, now.timestamp());
    assert_eq!(
        bag.items.len(),
        1,
        "messenger-alert-Qq-* 绝不能在已有 im-Qq-* 时追加第二个 QQ 图标: {:?}",
        bag.items
    );
    assert!(bag.entry_shows_dot());

    // 新到达的 QQ 消息应触发 5.5s 灵动横幅，过期后不再重复弹出，但清空后再次到来仍会弹出
    let (live, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
    let live = live.expect("new QQ alert should trigger collapsed capsule live banner");
    assert_eq!(live.icon, PawBagIcon::Qq);
    assert_eq!(live.title, "QQ有新消息");
    assert_eq!(live.action_label, "查看");

    // 推进 6s 让横幅自然折叠
    let (after_expire, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 6.0, false, true);
    assert!(after_expire.is_none(), "live banner should fold back after 5.5s");
    // 同条通知尚在队列时不应反复重弹
    let (no_retrigger, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
    assert!(no_retrigger.is_none());

    // 清空后再来新 QQ 通知，应重新触发横幅
    state.sync_active_bubble(None, false, None);
    let _ = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
    state.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));
    let (re_arrived, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
    assert!(re_arrived.is_some(), "fresh QQ alert after clear must re-arm live banner");
}

#[test]
fn short_system_status_is_live_only_and_refreshes_in_place() {
    use crate::care::notify_queue::NotifyCategory;
    let ctx = egui::Context::default();
    let now = Local::now();
    let settings = Settings::default();
    let mut state = PawPanelState {
        reminders_managed: true,
        ..Default::default()
    };
    let bag = || resolve_paw_bag_summary_with_reminders(
        &settings, &[], now, 0.0, &[], None, &[], None, false, true,
    );
    let mut status = SpeechBubble {
        title: "音量增大".to_owned(), body: "系统音量 45%".to_owned(),
        action_label: None, action: None, remaining_secs: 3.4, is_messenger_alert: false,
    };
    state.reminder_dispatch_key = Some("system-volume".to_owned());
    state.sync_active_bubble(Some(&status), false, Some(NotifyCategory::SystemVolume));
    state.retain_one_shot_notice(now.date_naive());
    let mut passive = bag();
    state.add_pending_notices(&mut passive, &settings, now.timestamp());
    assert!(passive.items.is_empty());
    state.bag_is_presenting = true;
    let mut live_bag = bag();
    state.add_pending_notices(&mut live_bag, &settings, now.timestamp());
    let shown = state.step_notice_lifecycle(&ctx, &live_bag, true, 0.2, false, true).0.unwrap();
    assert_eq!(shown.icon, PawBagIcon::Volume);
    state.live_notice_remaining = 0.1;
    status.body = "系统音量 50%".to_owned();
    state.sync_active_bubble(Some(&status), false, Some(NotifyCategory::SystemVolume));
    let shown = state.step_notice_lifecycle(&ctx, &live_bag, true, 0.2, false, true).0.unwrap();
    assert_eq!(shown.key, "system-volume");
    assert_eq!(shown.summary, "系统音量 50%");
    state.sync_active_bubble(None, false, None);
    let mut finished = bag();
    state.add_pending_notices(&mut finished, &settings, now.timestamp());
    assert!(finished.items.is_empty());
}

#[test]
fn passive_pending_entry_survives_without_a_banner() {
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::{PersistedReminder, ReminderRoute};
    use crate::ui::stage_view::SpeechBubble;

    let ctx = egui::Context::default();
    let now = Local::now();
    let mut settings = Settings::default();
    settings.reminder_routing.default = ReminderRoute::Pet;
    let mut state = PawPanelState {
        reminders_managed: true,
        ..Default::default()
    };
    let water = [PersistedReminder {
        id: "water-due".to_owned(),
        summary: "喝口水".to_owned(),
        created_unix: now.timestamp(),
        expires_unix: now.timestamp() + 600,
        ..Default::default()
    }];
    let summary = |reminders| resolve_paw_bag_summary_with_reminders(
        &settings, reminders, now, 0.0, &[], None, &[], None, false, true,
    );

    let bubble = SpeechBubble {
        title: "外设需要充电".to_owned(),
        body: "无线外设低电量预警".to_owned(),
        action_label: None,
        action: None,
        remaining_secs: 18.0,
        is_messenger_alert: false,
    };
    state.reminder_dispatch_key = Some("low-battery".to_owned());
    state.sync_active_bubble(Some(&bubble), true, Some(NotifyCategory::Battery));
    state.retain_one_shot_notice(now.date_naive());
    state.update_routed_popover(true, Some(Instant::now()));
    assert!(!state.notice_popover_open);

    let mut bag = summary(&water[..]);
    state.add_pending_notices(&mut bag, &settings, now.timestamp());
    assert_eq!(bag.icon, PawBagIcon::Water);
    assert_eq!(bag.items.len(), 2);
    assert!(state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, true).0.is_none());
    state.toggle_notice_popover(Some("rem-water-due"));
    assert!(state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, false).0.is_none());
    assert!(state.notice_popover_open);

    // Another category can still present its own banner while water stays passive.
    state.toggle_notice_popover(Some("rem-water-due"));
    state.bag_is_presenting = true;
    let live = state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, true).0.unwrap();
    assert_eq!(live.key, "low-battery");
    assert_eq!(bag.items[0].key, "rem-water-due");

    state.sync_active_bubble(None, false, None);
    state.bag_is_presenting = false;
    let mut bag = summary(&water[..0]);
    state.add_pending_notices(&mut bag, &settings, now.timestamp());
    assert_eq!(bag.icon, PawBagIcon::Battery);
    assert_eq!(bag.items[0].action_label, "知道了");

    let mut out = PawFrameOutput::default();
    state.execute_reminder_item(bag.items[0].clone(), PawTab::Water, false, &mut false, &mut out);
    assert!(matches!(out.commands.as_slice(),
        [StageCommand::DismissReminder { id }] if id == "low-battery"));
    state.forget_retained_notice("low-battery");
    let mut bag = summary(&water[..0]);
    state.add_pending_notices(&mut bag, &settings, now.timestamp());
    assert!(bag.items.is_empty());
}

#[test]
fn asymmetric_panel_anim_and_size_formatting() {
    let mut t_open = 0.0;
    step_panel_anim(&mut t_open, true, 0.04, false);
    let mut t_close = 1.0;
    step_panel_anim(&mut t_close, false, 0.04, false);
    // Close advances faster than open for identical dt.
    assert!((1.0 - t_close) > t_open);
    assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-5);
    assert_eq!(format_file_size_short(512), "512 B");
    assert_eq!(format_file_size_short(2048), "2 KB");
    assert_eq!(format_file_size_short(1_572_864), "1.5 MB");
}

#[test]
fn plugin_panel_state_lifecycle_bubble_action_and_height_clamping() {
    let mut state = PawPanelState::default();
    assert_eq!(state.active_plugin_id, None);
    assert!(state.plugin_panels().is_empty());
    assert!(state.plugin_capsules().is_empty());

    let snap = pawkit_core::PluginPanelSnapshot {
        plugin_id: "sample-ext".into(),
        name: "示例扩展".into(),
        tree: pawkit_core::WidgetTree {
            title: "示例扩展".into(),
            subtitle: None,
            nodes: vec![
                pawkit_core::WidgetNode::Header {
                    text: "状态".into(),
                    subtitle: None,
                },
                pawkit_core::WidgetNode::Banner {
                    text: "一切正常".into(),
                    tone: pawkit_core::WidgetTone::Sage,
                },
            ],
        },
        status_text: "运行中".into(),
    };
    let capsule = (
        "sample-ext".to_owned(),
        pawkit_core::CapsuleSummary {
            text: "OK".into(),
            tone: pawkit_core::WidgetTone::Sage,
        },
    );
    state.set_plugin_panels(vec![snap], vec![capsule]);
    assert_eq!(state.plugin_panels().len(), 1);
    assert_eq!(state.plugin_capsules().len(), 1);

    state.open_plugin_panel("sample-ext".into());
    assert!(state.open);
    assert_eq!(state.active_plugin_id.as_deref(), Some("sample-ext"));

    let settings = Settings::default();
    let daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let sz = state.compute_adaptive_panel_size_for_bag_pt(
        &settings,
        &daily,
        Local::now(),
        Pomodoro::Idle,
        &weather,
        &clip_svc,
        &[],
        None,
        None,
        None,
        0,
    );
    let d_s = stage_ui_scale(settings.stage_scale).min(1.08);
    assert!(sz.y >= 156.0 * d_s && sz.y <= 260.0 * d_s);
    assert!(sz.y <= 320.0 * d_s);

    // set_reminders_page(true), open_with_tab, close, and plugin removal all clear active_plugin_id
    state.set_reminders_page(true);
    assert_eq!(state.active_plugin_id, None);
    assert!(!state.reminders_page_open, "待处理提醒页面已移除，不再切入收件箱页");

    // 首次打开采用默认页；切页收起后再次打开应记住上次页面，不再重置到第一页
    let mut remember = PawPanelState::default();
    remember.toggle(PawTab::Music);
    assert!(remember.open);
    assert_eq!(remember.active_tab, PawTab::Music);
    remember.remember_active_tab(PawTab::Calendar);
    remember.close();
    assert!(!remember.open);
    remember.toggle(PawTab::Music);
    assert!(remember.open);
    assert_eq!(remember.active_tab, PawTab::Calendar);
    remember.open_with_tab(Some(PawTab::AiQuota), PawTab::Music);
    remember.close();
    remember.open_with_tab(None, PawTab::Music);
    assert_eq!(remember.active_tab, PawTab::AiQuota);

    state.open_plugin_panel("sample-ext".into());
    state.open_with_tab(Some(PawTab::Todo), PawTab::Music);
    assert_eq!(state.active_plugin_id, None);

    state.open_plugin_panel("sample-ext".into());
    state.close();
    assert_eq!(state.active_plugin_id, None);

    state.open_plugin_panel("sample-ext".into());
    state.set_plugin_panels(Vec::new(), Vec::new());
    assert_eq!(state.active_plugin_id, None);

    // BubbleAction::PluginAction <-> PawBagAction::PluginAction <-> StageCommand::InvokePluginAction
    let bubble = SpeechBubble {
        title: "外部插件通知".into(),
        body: "检测到新事件".into(),
        action_label: Some("处理".into()),
        action: Some(BubbleAction::PluginAction {
            plugin_id: "sample-ext".into(),
            action_id: "ack".into(),
            payload: Some("42".into()),
        }),
        remaining_secs: 8.0,
        is_messenger_alert: false,
    };
    state.sync_active_bubble(Some(&bubble), false, None);
    let synced = state
        .synced_bubble_notice
        .clone()
        .expect("plugin bubble should sync into paw bag");
    assert_eq!(
        synced.action,
        PawBagAction::PluginAction {
            plugin_id: "sample-ext".into(),
            action_id: "ack".into(),
            payload: Some("42".into()),
        }
    );
    let mut out = PawFrameOutput::default();
    state.execute_bag_action(synced.action, PawTab::Music, false, &mut false, &mut out);
    assert!(matches!(
        out.commands.as_slice(),
        [StageCommand::InvokePluginAction { plugin_id, action_id, payload }]
            if plugin_id == "sample-ext" && action_id == "ack" && payload.as_deref() == Some("42")
    ));
}

#[test]
fn desktop_paw_panel_stays_open_on_escape_and_outside_click_during_ime() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::BesideCat,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mask = AlphaMask128::default();
    let now = Local::now();
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 420.0));
    let cat_rect = Rect::from_min_size(Pos2::new(20.0, 260.0), Vec2::new(110.0, 120.0));

    let mut state = PawPanelState::default();
    state.open_with_tab(Some(PawTab::Todo), PawTab::Todo);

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
                let _ = state.render_desktop_paw(
                    ctx,
                    PawDesktopInput {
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
                        floating_owns_paw: false,
                        gesture_owns_click: false,
                        stage_bounds: bounds,
                        cat_win_x: cat_rect.center().x,
                        cat_world_x: cat_rect.center().x,
                        cam_shift: Vec2::ZERO,
                        cat_rect,
                        visible_cat_rect: cat_rect,
                        cat_mask_rect: cat_rect,
                        cat_mask: &mask,
                        dock_paw_anchor: None,
                        roll_clearance: false,
                        cat_at_rest: true,
                        ground_in_win: cat_rect.bottom(),
                        docked: None,
                        near_cat: true,
                        paw_avoid_rects: &[],
                        desktop_paw_layout: None,
                        approaching_right_edge: false,
                        work_area_px: None,
                        ppp: 1.0,
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down: pointer_pressed,
                        hover_suppressed: false,
                        dt_anim: 0.016,
                        life_time: 1.0,
                        ui_s: 1.0,
                    },
                );
            },
        );
        state.open
    };

    assert!(run(vec![], None, false));

    assert!(
        run(
            vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("ni".into())),
                key_press(Key::Escape),
            ],
            None,
            false,
        ),
        "Escape during IME preedit must not collapse panel"
    );

    assert!(
        run(vec![], Some(Pos2::new(2.0, 2.0)), true),
        "Outside click during IME composition must not collapse panel"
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
        "Escape on the IME closing frame must not collapse panel"
    );

    assert!(
        !run(vec![key_press(Key::Escape)], None, false),
        "Plain Escape after IME ends should close panel"
    );
}

#[test]
fn eleven_standard_tabs_share_unified_168pt_height_without_overflow_stretch() {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    use crate::assist::mail_otp::{MailProvider, OtpDelivery};
    use crate::assist::safe_clipboard::ClipEntry;
    use crate::care::CityWeather;
    use crate::config::TodoItem;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();

    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        safe_clipboard_enabled: true,
        ..Default::default()
    };
    settings.mail_otp.enabled = true;
    settings.mail_otp.provider = MailProvider::Qq;
    settings.mail_otp.email = "demo@qq.com".into();
    settings.ai_quota.enabled = true;
    settings.ai_quota.accounts.push(AiAccount {
        id: "acc-1".into(),
        provider: AiProvider::default(),
        alias: "Codex".into(),
        enabled: true,
        ..Default::default()
    });
    settings.weather_enabled = true;
    settings.stock_watch.enabled = true;

    let mut daily = DailyState::default();
    for idx in 1..=5 {
        daily.todos.push(TodoItem::new(format!("测试待办 #{idx}"), 0));
    }
    for idx in 1..=4 {
        daily
            .shelf_files
            .push(std::path::PathBuf::from(format!("C:\\temp\\doc_{idx}.txt")));
    }

    let clip_svc = SafeClipboardService::start(true, || {});
    {
        let mut st = clip_svc.lock();
        for idx in 1..=6 {
            st.items.push(ClipEntry {
                text: format!("剪贴板历史条目 #{idx} - 用于验证三行紧凑列表"),
                at: "13:50".into(),
                pinned: idx == 1,
                source_app: String::new(),
                copied_at: Some(now.timestamp() - idx * 10),
                image: None,
            });
        }
    }

    let otps: Vec<OtpDelivery> = (1..=4)
        .map(|idx| OtpDelivery {
            code: format!("48291{idx}"),
            sender: format!("GitHub #{idx}"),
            subject: "Verification code".into(),
            received_hhmm: "13:50".into(),
            arrived_at: Instant::now(),
            copied: false,
        })
        .collect();
    let media = MediaSnapshot {
        title: "新·与天齐".into(),
        artist: "Echo艾歌".into(),
        source: "网易云音乐".into(),
        playing: true,
        has_timeline: true,
        position_secs: 110.0,
        duration_secs: 135.0,
        volume: Some((88, false)),
        ..Default::default()
    };
    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "杭州".into(),
            temp_c: 17.0,
            apparent_c: 16.0,
            wmo_code: 1,
            is_day: Some(true),
            humidity_pct: Some(60),
            wind_kmh: Some(8.0),
            ..Default::default()
        }),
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

    let standard_tabs = [
        PawTab::Music,
        PawTab::Todo,
        PawTab::Water,
        PawTab::Focus,
        PawTab::Sedentary,
        PawTab::Shelf,
        PawTab::Clipboard,
        PawTab::Mail,
        PawTab::AiQuota,
        PawTab::Care,
        PawTab::Wireless,
        PawTab::Toolbox,
    ];
    let expected_h = 168.0 + 10.0;

    let mut panel = PawPanelState {
        open: true,
        panel_t: 1.0,
        ..Default::default()
    };

    for tab in standard_tabs {
        panel.active_tab = tab;
        panel.lyrics_expanded = false;
        panel.music_volume_open = false;
        panel.water_beads_view = false;
        panel.current_panel_size_pt = None;

        for step in 0..3 {
            let t = 0.1 + step as f64 * 0.05;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |c| {
                    let _ = panel.render_top_fixed(
                        c,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &otps,
                            media: Some(&media),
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
        }

        let actual = panel.compute_adaptive_panel_size_pt(
            &settings,
            &daily,
            now,
            Pomodoro::Idle,
            &weather,
            &clip_svc,
            &otps,
            Some(&media),
            None,
            None,
        );
        assert!(
            (actual.y - expected_h).abs() <= 0.6,
            "标准页面 {tab:?} 渲染实测后应稳定在统一高度 {expected_h}pt，实际为 {:.2}pt",
            actual.y
        );
    }

    // 天气 / 日程 / 股市保持各自高页高度（小工具页与音乐等标准页保持统一高度）
    for (tab, min_h) in [
        (PawTab::Calendar, 200.0),
        (PawTab::Weather, 240.0),
        (PawTab::Stock, 250.0),
    ] {
        panel.active_tab = tab;
        let sz = panel.compute_adaptive_panel_size_pt(
            &settings,
            &daily,
            now,
            Pomodoro::Idle,
            &weather,
            &clip_svc,
            &otps,
            Some(&media),
            None,
            None,
        );
        assert!(
            sz.y >= min_h,
            "保留高页 {tab:?} 高度应 >= {min_h}pt，实际 {:.2}pt",
            sz.y
        );
    }
}
