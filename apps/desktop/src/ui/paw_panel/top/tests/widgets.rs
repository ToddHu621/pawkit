use super::*;

#[test]
fn chosen_wireless_devices_do_not_fill_with_unselected_devices_when_disconnected() {
    use crate::assist::bluetooth::{BatterySource, BtDeviceKind};

    let device = |id: &str, connected: bool, battery| BtDevice {
        id: id.into(), name: id.into(), battery, kind: BtDeviceKind::Mouse, charging: None,
        connected, source: BatterySource::default(), is_receiver_24g: false, updated_unix: 0,
        airpods_detail: None,
        tws_battery: None,
    };
    let pins = vec!["headphones".into()];
    let mut devices = vec![device("headphones", false, None), device("mouse", true, Some(0))];
    assert!(pick_capsule_wireless_devices(&devices, &pins, true).is_empty());
    let automatic = pick_capsule_wireless_devices(&devices, &pins, false);
    assert_eq!(automatic[0].battery, Some(0));
    devices[0].connected = true;
    let chosen = pick_capsule_wireless_devices(&devices, &pins, true);
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].id, "headphones");
    assert_eq!(chosen[0].battery, None);
}

#[test]
fn compact_lyrics_hover_opens_music_with_an_arrow_cursor() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_default_tab: PawTab::Water,
        paw_visibility: PawVisibility::Always,
        paw_music_bar_mode: PawMusicBarMode::LyricOrTitle,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let mut panel = PawPanelState::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let media = MediaSnapshot { title: "测试歌词".into(), playing: true, ..Default::default() };
    let now = Local::now();
    let cursor = Pos2::new(placement.paw_center_x_in_win + 27.0, 18.0);
    let mut saw_caption_hover = false;

    for frame in 0..14 {
        let pointer = (frame > 0).then_some(cursor);
        let output = ctx.run(egui::RawInput {
            screen_rect: Some(bounds), time: Some(frame as f64 * 0.024),
            events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
            ..Default::default()
        }, |ctx| {
            let out = panel.render_top_fixed(ctx, TopFixedPawInput {
                now, settings: &settings, daily: &mut daily, pomo: Pomodoro::Idle,
                sedentary_secs: 0.0, weather: &weather, clip_svc: &clip_svc,
                recent_otps: &[], media: Some(&media), lyrics: None, calendar: None,
                unreads: &[], active_bubble_kind: None, gesture_owns_click: false,
                is_top_fixed_mode: true, top_presents: true, placement,
                cursor_in_window: pointer, pointer_pressed: false, pointer_down: false,
                dt_anim: 0.024, life_time: frame as f32 * 0.024,
            });
            assert!(out.interactive_rects.iter().all(|r| !r.contains(Pos2::new(4.0, bounds.bottom() - 1.0))));
        });
        if frame > 2 && !panel.open {
            assert_eq!(output.platform_output.cursor_icon, CursorIcon::Default);
            saw_caption_hover = true;
        }
        if panel.open { break; }
    }

    assert!(saw_caption_hover && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::Music);
}

#[test]
fn collapsed_capsule_pinned_stock_renders_clicks_into_detail_and_reclaims_when_unpinned() {
    use crate::assist::stock_watch::{
        DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
        StockStateSnapshot, TradingSession,
    };
    use std::sync::Arc;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let id = SecurityId::new(Market::Sh, "600519");
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_default_tab: PawTab::Todo,
        paw_reduce_motion: true,
        capsule_show_stock: true,
        ..Default::default()
    };
    settings.stock_watch.enabled = true;
    settings.stock_watch.add_security(id.clone());
    settings.stock_watch.set_pinned(Some(id.clone()));

    let mut snap = StockStateSnapshot {
        version: 1,
        session: TradingSession::Morning,
        ..Default::default()
    };
    snap.quotes.insert(
        id.clone(),
        QuoteSnapshot {
            id: id.clone(),
            name: "贵州茅台".to_string(),
            kind: SecurityKind::Stock,
            price: Some(1528.60),
            pre_close: Some(1509.73),
            open: Some(1512.00),
            high: Some(1532.00),
            low: Some(1510.00),
            pct_change: Some(1.25),
            volume_lots: Some(12345.0),
            amount_yuan: Some(1.88e9),
            market_time: Some("2026-11-26 10:30:00".to_string()),
            fetched_at_unix: 1_795_660_200,
            source: "tencent".to_string(),
            delayed: false,
            session: TradingSession::Morning,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        },
    );

    let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
    let bounds =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState::default();
    panel.set_stock_snapshot(Arc::new(snap));
    let now = Local::now();

    let mut run_frame = |panel: &mut PawPanelState,
                     settings: &Settings,
                     cursor: Option<Pos2>,
                     pressed: Option<bool>,
                     t: f64| {
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some(is_down) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: is_down,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                time: Some(t),
                events,
                ..Default::default()
            },
            |ctx| {
                paw_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings,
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
                        pointer_pressed: pressed == Some(true),
                        pointer_down: pressed == Some(true),
                        dt_anim: 1.0 / 60.0,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out)
    };

    let mut last_full = egui::FullOutput::default();
    let mut pinned_width = 0.0_f32;
    for i in 0..3 {
        let (full, out) = run_frame(&mut panel, &settings, None, None, i as f64 * 0.05);
        pinned_width = out.interactive_rects[0].width();
        last_full = full;
    }

    let mut name_center = None;
    let mut saw_price = false;
    let mut pct_center = None;
    for clipped in &last_full.shapes {
        if let egui::Shape::Text(text) = &clipped.shape {
            let s = text.galley.text();
            if s == "贵州茅台" {
                name_center = Some(text.visual_bounding_rect().center());
            } else if s == "1528.60" {
                saw_price = true;
            } else if s == "+1.25%" {
                pct_center = Some(text.visual_bounding_rect().center());
            }
        }
    }
    let name_pt = name_center.expect("pinned stock pill must render short name");
    assert!(!saw_price, "stacked stock pill should omit price to stay compact");
    let click_pos = pct_center.expect("pinned stock pill must render signed pct");
    assert!(
        click_pos.y > name_pt.y + 4.0,
        "stock pct must stack below stock name: name={name_pt:?}, pct={click_pos:?}"
    );

    let mut emitted = Vec::new();
    for (step_idx, pressed) in [Some(true), Some(false)].into_iter().enumerate() {
        let (_, out) = run_frame(
            &mut panel,
            &settings,
            Some(click_pos),
            pressed,
            0.25 + step_idx as f64 * 0.03,
        );
        emitted.extend(out.commands);
    }

    assert!(panel.open, "clicking pinned stock must open Paw panel");
    assert_eq!(panel.active_tab, PawTab::Stock);
    assert_eq!(
        panel.stock_state.subview,
        stock_tab::StockSubview::Detail(id.clone()),
        "clicking pinned stock must open directly into Daily K-line Detail"
    );
    assert!(
        emitted
            .iter()
            .any(|c| matches!(c, StageCommand::RequestStockKline(req_id) if req_id == &id)),
        "clicking pinned stock must emit StageCommand::RequestStockKline(id)"
    );
    assert!(
        emitted
            .iter()
            .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::Stock))),
        "clicking pinned stock must emit StageCommand::SetPawTab(PawTab::Stock)"
    );

    // Unpinning must reclaim capsule width and stop rendering stock text
    panel.close();
    settings.stock_watch.set_pinned(None);
    let mut unpinned_width = 0.0_f32;
    let mut unpinned_full = egui::FullOutput::default();
    for i in 0..4 {
        let (full, out) = run_frame(&mut panel, &settings, None, None, 0.5 + i as f64 * 0.05);
        unpinned_width = out.interactive_rects[0].width();
        unpinned_full = full;
    }
    assert!(
        unpinned_width + 20.0 < pinned_width,
        "unpinning stock must reclaim capsule width: pinned={pinned_width}, unpinned={unpinned_width}"
    );
    assert!(
        !unpinned_full.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => matches!(t.galley.text(), "贵州茅台" | "1528.60" | "+1.25%"),
            _ => false,
        }),
        "unpinned capsule must not render stock pill text"
    );
}

#[test]
fn collapsed_capsule_widget_hover_opens_matching_tab_and_preserves_notice_guards() {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
    use crate::assist::messenger::{MessengerClient, UnreadItem};
    use crate::assist::stock_watch::{
        DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
        StockStateSnapshot, TradingSession,
    };
    use crate::care::CityWeather;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use std::sync::Arc;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let stock_id = SecurityId::new(Market::Sh, "600519");

    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_default_tab: PawTab::Todo,
        paw_reduce_motion: true,
        paw_capsule_hover_expand: true,
        paw_treasure_bag_events: true,
        capsule_show_clock: false,
        capsule_show_weather: true,
        capsule_show_ai_quota: true,
        capsule_show_wireless: true,
        capsule_show_stock: true,
        weather_enabled: true,
        ..Settings::default()
    };
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    settings.ai_quota.enabled = true;
    settings.ai_quota.selected_account_id = "acc-codex".into();
    settings.ai_quota.accounts = vec![AiAccount {
        id: "acc-codex".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        ..AiAccount::default()
    }];
    settings.stock_watch.enabled = true;
    settings.stock_watch.add_security(stock_id.clone());
    settings.stock_watch.set_pinned(Some(stock_id.clone()));

    let mut stock_snap = StockStateSnapshot {
        version: 1,
        session: TradingSession::Morning,
        ..Default::default()
    };
    stock_snap.quotes.insert(
        stock_id.clone(),
        QuoteSnapshot {
            id: stock_id.clone(),
            name: "贵州茅台".to_string(),
            kind: SecurityKind::Stock,
            price: Some(1528.60),
            pre_close: Some(1509.73),
            open: Some(1512.00),
            high: Some(1532.00),
            low: Some(1510.00),
            pct_change: Some(1.25),
            volume_lots: Some(12345.0),
            amount_yuan: Some(1.88e9),
            market_time: Some("2026-11-27 10:30:00".to_string()),
            fetched_at_unix: 1_795_746_600,
            source: "tencent".to_string(),
            delayed: false,
            session: TradingSession::Morning,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        },
    );

    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "上海".into(),
            temp_c: 22.0,
            wmo_code: 0,
            is_day: Some(true),
            ..CityWeather::default()
        }),
        ..WeatherPairSnapshot::default()
    };
    let bt_devices = vec![BtDevice {
        id: "dev-mouse".into(),
        name: "办公鼠标".into(),
        battery: Some(68),
        kind: BtDeviceKind::Mouse,
        charging: Some(false),
        connected: true,
        source: BatterySource::default(),
        is_receiver_24g: false,
        updated_unix: 0,
        airpods_detail: None,
        tws_battery: None,
    }];
    super::set_active_bt_devices(&ctx, &bt_devices);
    let pomo = Pomodoro::Focusing {
        total_secs: 1500,
        remaining: 1120.0,
    };
    let wechat = [UnreadItem::unidentified(MessengerClient::WeChat)];
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    placement.win_w_pt = 640.0;
    placement.paw_center_x_in_win = 320.0;
    let screen =
        Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_stock_snapshot(Arc::new(stock_snap));

    let run_step = |panel: &mut PawPanelState,
                    settings: &Settings,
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
        } else {
            events.push(egui::Event::PointerGone);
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
                        settings,
                        daily,
                        pomo,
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
        paw_out
    };

    // 稳定收起态胶囊并解析各组件的真实命中矩形
    for i in 0..3 {
        let _ = run_step(&mut panel, &settings, &mut daily, &wechat, None, None, i as f64 * 0.05);
    }
    let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let skin = DesktopSkinPalette::mist_mica();
    let bag = resolve_paw_bag_summary_with_reminders(
        &settings,
        &daily.reminders,
        now,
        0.0,
        &[],
        None,
        &wechat,
        None,
        false,
        true,
    );
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &bt_devices,
        sys_bat: None,
        ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
        ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
        ai_selected_windows: Some(&panel.ai_selected_window_by_account),
        ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
        ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
        stock_snapshot: panel.stock_snapshot.as_deref(),
        plugin_capsules: &[],
        toolbox_state: None,
    };
    let mut zones = TopCapsuleZones::default();
    let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
        let painter = ctx.layer_painter(egui::LayerId::background());
        zones = paint_top_island_capsule(
            &painter,
            cap_rect,
            &style,
            &skin,
            0.0,
            1.0,
            false,
            1.0,
            0.0,
            now,
            &settings,
            pomo,
            None,
            None,
            None,
            &bag,
            &extras,
            None,
            None,
            0.0,
            None,
            0.0,
            false,
            1.0,
        );
    });

    let widget_pt = |tab: PawTab| {
        zones
            .widget_hits
            .iter()
            .find(|(_, t, _)| *t == tab)
            .map(|(r, _, _)| r.center())
            .unwrap_or_else(|| panic!("missing capsule widget hit for {tab:?}"))
    };
    let weather_pt = widget_pt(PawTab::Weather);
    let ai_pt = widget_pt(PawTab::AiQuota);
    let stock_pt = widget_pt(PawTab::Stock);
    let wireless_pt = zones
        .widget_hits
        .iter()
        .find(|(_, t, id)| *t == PawTab::Wireless && id.as_deref() == Some("dev-mouse"))
        .map(|(r, _, _)| r.center())
        .expect("missing capsule wireless device hit");
    let focus_pt = zones.slot_pill.map(|(r, _)| r.center()).expect("missing focus pill hit");
    let notice_pt = zones
        .notice_slots
        .first()
        .copied()
        .or(zones.event_icon)
        .expect("missing WeChat notice hit")
        .center();

    let mut clock_t = 0.30;
    let hover_at = |panel: &mut PawPanelState,
                    settings: &Settings,
                    daily: &mut DailyState,
                    clock_t: &mut f64,
                    pos: Pos2| {
        let mut cmds = Vec::new();
        for _ in 0..5 {
            let out = run_step(panel, settings, daily, &wechat, Some(pos), None, *clock_t);
            cmds.extend(out.commands);
            *clock_t += 0.05;
        }
        cmds
    };
    let reset_collapsed = |panel: &mut PawPanelState,
                           settings: &Settings,
                           daily: &mut DailyState,
                           clock_t: &mut f64| {
        panel.close();
        // 移出胶囊以重置 hover_rearm_needed
        let _ = run_step(panel, settings, daily, &wechat, None, None, *clock_t);
        *clock_t += 0.05;
    };

    // 1. 悬停天气 -> 直达天气页且标记为悬停展开
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, weather_pt);
    assert!(panel.open && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::Weather);
    reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

    // 2. 悬停 AI 额度 -> 直达 AI 额度页
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, ai_pt);
    assert!(panel.open && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::AiQuota);
    reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

    // 3. 悬停置顶个股 -> 直达股市个股详情并派发 K 线拉取命令
    let stock_cmds = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, stock_pt);
    assert!(panel.open && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::Stock);
    assert_eq!(
        panel.stock_state.subview,
        stock_tab::StockSubview::Detail(stock_id.clone())
    );
    assert!(
        stock_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::RequestStockKline(id) if id == &stock_id)),
        "hovering pinned stock must emit StageCommand::RequestStockKline: {stock_cmds:?}"
    );
    reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

    // 4. 悬停无线设备 -> 直达无线设备页并聚焦对应设备
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, wireless_pt);
    assert!(panel.open && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::Wireless);
    assert_eq!(panel.wireless_focus_id.as_deref(), Some("dev-mouse"));
    reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

    // 5. 悬停番茄钟专注胶囊 -> 直达专注页
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, focus_pt);
    assert!(panel.open && panel.opened_by_hover);
    assert_eq!(panel.active_tab, PawTab::Focus);
    reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

    // 6. 悬停未读微信图标及屏幕顶边桥接区上方均不得悬停抢展
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, notice_pt);
    assert!(
        !panel.open,
        "hovering unread WeChat notice icon must NOT hover-expand panel"
    );
    let bridge_above_notice = Pos2::new(notice_pt.x, 0.5);
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, bridge_above_notice);
    assert!(
        !panel.open,
        "hovering screen edge bridge directly above unread WeChat icon must NOT hover-expand"
    );

    // 7. 关闭悬停自动展开时：悬停天气不展开，单击天气仍可直达天气页
    settings.paw_capsule_hover_expand = false;
    let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, weather_pt);
    assert!(
        !panel.open,
        "with paw_capsule_hover_expand=false, hovering Weather must NOT expand"
    );
    for down in [Some(true), Some(false)] {
        let _ = run_step(
            &mut panel,
            &settings,
            &mut daily,
            &wechat,
            Some(weather_pt),
            down,
            clock_t,
        );
        clock_t += 0.05;
    }
    assert!(
        panel.open && !panel.opened_by_hover && panel.active_tab == PawTab::Weather,
        "clicking Weather with hover-expand disabled must still open Weather tab"
    );
}

#[test]
fn all_capsule_widgets_enabled_widen_adaptively_and_render_every_widget_without_dropping() {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
    use crate::assist::stock_watch::{
        DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
        StockStateSnapshot, TradingSession,
    };
    use crate::care::CityWeather;
    use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
    use chrono::TimeZone;
    use std::sync::Arc;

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
    let now = Local
        .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
        .earliest()
        .expect("valid local datetime");

    let stock_id = SecurityId::new(Market::Sh, "600519");
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        capsule_show_clock: true,
        capsule_clock_show_seconds: true,
        capsule_clock_show_date: true,
        capsule_clock_show_year: false,
        capsule_clock_show_lunar: true,
        capsule_show_battery: true,
        capsule_show_weather: true,
        capsule_show_wireless: true,
        capsule_show_ai_quota: true,
        capsule_show_stock: true,
        weather_enabled: true,
        ..Default::default()
    };
    settings.ai_quota.enabled = true;
    settings.ai_quota.accounts.push(AiAccount {
        id: "acc-1".into(),
        provider: AiProvider::default(),
        alias: "Codex".into(),
        enabled: true,
        ..Default::default()
    });
    settings.stock_watch.enabled = true;
    settings.stock_watch.add_security(stock_id.clone());
    settings.stock_watch.set_pinned(Some(stock_id.clone()));

    let mut stock_snap = StockStateSnapshot {
        version: 1,
        session: TradingSession::Morning,
        ..Default::default()
    };
    stock_snap.quotes.insert(
        stock_id.clone(),
        QuoteSnapshot {
            id: stock_id,
            name: "贵州茅台".to_string(),
            kind: SecurityKind::Stock,
            price: Some(1528.60),
            pre_close: Some(1509.73),
            open: Some(1512.00),
            high: Some(1532.00),
            low: Some(1510.00),
            pct_change: Some(1.25),
            volume_lots: Some(12345.0),
            amount_yuan: Some(1.88e9),
            market_time: Some("2026-11-28 10:30:00".to_string()),
            fetched_at_unix: 1_795_833_000,
            source: "tencent".to_string(),
            delayed: false,
            session: TradingSession::Morning,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        },
    );

    let bt_devs = vec![
        BtDevice {
            id: "mouse-1".into(),
            name: "Mouse 1".into(),
            battery: Some(85),
            kind: BtDeviceKind::Mouse,
            charging: None,
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        },
        BtDevice {
            id: "mouse-2".into(),
            name: "Mouse 2".into(),
            battery: Some(62),
            kind: BtDeviceKind::Mouse,
            charging: None,
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        },
    ];
    set_active_bt_devices(&ctx, &bt_devs);
    set_active_system_battery(&ctx, Some((20, false)));

    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "杭州".into(),
            temp_c: 18.0,
            apparent_c: 17.0,
            wmo_code: 1,
            is_day: Some(true),
            humidity_pct: Some(55),
            wind_kmh: Some(8.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    let media = MediaSnapshot {
        title: "夜空中最亮的星".into(),
        playing: true,
        ..Default::default()
    };
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_stock_snapshot(Arc::new(stock_snap));

    let monitors = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];

    // Frame 1 on baseline canvas measures full desired capsule width
    let init_placement = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors, false, 0.0);
    let init_screen = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(init_placement.win_w_pt, init_placement.win_h_pt),
    );
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(init_screen),
            time: Some(0.1),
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
                    media: Some(&media),
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: false,
                    placement: init_placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: 0.1,
                },
            );
        },
    );

    let desired_w = panel.desired_top_capsule_width_pt();
    assert!(
        desired_w > 560.0,
        "enabling all widgets + extended clock should demand adaptive width > 560pt, got {desired_w:.1}pt"
    );

    // Frame 2 on adaptive canvas renders EVERY widget including rightmost Stock without dropping
    let adaptive_placement =
        resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors, false, desired_w);
    assert!(
        adaptive_placement.win_w_pt >= desired_w + 15.9,
        "adaptive canvas should accommodate full desired width: win_w={}, desired={}",
        adaptive_placement.win_w_pt,
        desired_w
    );
    let adaptive_screen = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(adaptive_placement.win_w_pt, adaptive_placement.win_h_pt),
    );
    let mut paw_out = PawFrameOutput::default();
    let full = ctx.run(
        egui::RawInput {
            screen_rect: Some(adaptive_screen),
            time: Some(0.2),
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
                    media: Some(&media),
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: false,
                    placement: adaptive_placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: 0.2,
                },
            );
        },
    );
    let cap_rect = panel
        .top_last_paw_rect
        .expect("collapsed adaptive capsule rect");
    assert!(
        cap_rect.width() >= desired_w - 1.0,
        "rendered capsule should span full desired width without clipping: cap={cap_rect:?}, desired={desired_w:.1}"
    );
    assert!(!paw_out.interactive_rects.is_empty());

    let mut texts = Vec::new();
    for cs in &full.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let find_text = |needle: &str| {
        texts
            .iter()
            .find(|(s, _)| s == needle || s.contains(needle))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| {
                panic!("expected widget label `{needle}` to render, got: {texts:?}")
            })
    };

    let bat_r = find_text("20%");
    let time_r = find_text("21:51:37");
    let date_r = find_text("11月28日");
    let lunar_r = find_text("十月二十");
    let weather_r = find_text("18°");
    let bt_low_r = find_text("62%");
    let bt_high_r = find_text("85%");
    let music_r = find_text("夜空中最亮的星");
    let stock_name_r = find_text("贵州茅台");
    let stock_pct_r = find_text("+1.25%");

    for (label, r) in [
        ("20%", bat_r),
        ("21:51:37", time_r),
        ("11月28日", date_r),
        ("十月二十", lunar_r),
        ("18°", weather_r),
        ("62%", bt_low_r),
        ("85%", bt_high_r),
        ("夜空中最亮的星", music_r),
        ("贵州茅台", stock_name_r),
        ("+1.25%", stock_pct_r),
    ] {
        assert!(
            cap_rect.expand(1.0).contains_rect(r),
            "widget `{label}` must render completely inside adaptive capsule: r={r:?}, cap={cap_rect:?}"
        );
    }
    assert!(
        bat_r.right() < time_r.left()
            && date_r.right() < weather_r.left()
            && weather_r.right() + 20.0 < bt_low_r.left()
            && bt_low_r.right() < bt_high_r.left()
            && bt_high_r.right() < music_r.left()
            && music_r.right() < stock_name_r.left(),
        "widgets must sit strictly left-to-right without overlap"
    );
}

#[test]
fn capsule_clock_renders_seconds_solar_date_lunar_and_optional_year_without_overlap() {
    use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
    use chrono::TimeZone;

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

    fn collect_vertical_lines(shape: &egui::Shape, out: &mut Vec<(f32, f32, f32)>) {
        match shape {
            egui::Shape::LineSegment {
                points: [a, b], ..
            } => {
                if (a.x - b.x).abs() < 0.5 && (b.y - a.y).abs() >= 10.0 {
                    out.push((a.x, a.y.min(b.y), a.y.max(b.y)));
                }
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_vertical_lines(child, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
        .earliest()
        .expect("valid local datetime");
    let monitors = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        capsule_show_clock: true,
        capsule_clock_show_seconds: true,
        capsule_clock_show_date: true,
        capsule_clock_show_year: false,
        capsule_clock_show_lunar: true,
        capsule_show_battery: false,
        capsule_show_weather: false,
        capsule_show_wireless: false,
        capsule_show_ai_quota: false,
        capsule_show_stock: false,
        ..Default::default()
    };

    let run_clock = |panel: &mut PawPanelState,
                     settings: &Settings,
                     daily: &mut DailyState,
                     t: f64|
     -> (egui::FullOutput, Rect) {
        let placement = resolve_top_paw_canvas_adaptive(
            0.5,
            Some(0),
            &monitors,
            false,
            panel.desired_top_capsule_width_pt(),
        );
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(placement.win_w_pt, placement.win_h_pt),
        );
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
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
            },
        );
        (full, panel.top_last_paw_rect.expect("clock capsule rect"))
    };

    // 1. seconds + solar month/day + lunar month/day (matches visual spec: 21:51:37 | 11月28日 / 十月二十)
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    let _ = run_clock(&mut panel, &settings, &mut daily, 0.1);
    let (full_md, cap_md) = run_clock(&mut panel, &settings, &mut daily, 0.2);
    assert!(
        cap_md.width() > 140.0,
        "extended clock must bypass 103pt fast-path width, got {:.1}pt",
        cap_md.width()
    );

    let mut texts_md = Vec::new();
    let mut vlines_md = Vec::new();
    for cs in &full_md.shapes {
        collect_texts(&cs.shape, &mut texts_md);
        collect_vertical_lines(&cs.shape, &mut vlines_md);
    }
    let time_r = texts_md
        .iter()
        .find(|(s, _)| s == "21:51:37")
        .map(|(_, r)| *r)
        .expect("must render HH:MM:SS time `21:51:37`");
    let date_r = texts_md
        .iter()
        .find(|(s, _)| s == "11月28日")
        .map(|(_, r)| *r)
        .expect("must render solar date `11月28日`");
    let lunar_r = texts_md
        .iter()
        .find(|(s, _)| s == "十月二十")
        .map(|(_, r)| *r)
        .expect("must render lunar date `十月二十`");

    assert!(
        time_r.right() < date_r.left() && time_r.right() < lunar_r.left(),
        "time must sit strictly left of date/lunar stack: time={time_r:?}, date={date_r:?}, lunar={lunar_r:?}"
    );
    assert!(
        date_r.bottom() <= lunar_r.top() + 0.5,
        "solar date must sit cleanly above lunar date with zero overlap: date={date_r:?}, lunar={lunar_r:?}"
    );
    assert!(
        cap_md.expand(0.5).contains_rect(time_r)
            && cap_md.expand(0.5).contains_rect(date_r)
            && cap_md.expand(0.5).contains_rect(lunar_r),
        "clock text must fit cleanly inside capsule without clipping: cap={cap_md:?}, time={time_r:?}, date={date_r:?}, lunar={lunar_r:?}"
    );
    assert!(
        vlines_md
            .iter()
            .any(|&(lx, _, _)| lx > time_r.right() && lx < date_r.left().min(lunar_r.left())),
        "vertical hairline divider must appear between time and date/lunar stack: lines={vlines_md:?}"
    );

    // 2. Enabling year renders `2026年11月28日` cleanly without overlap or clipping
    settings.capsule_clock_show_year = true;
    let _ = run_clock(&mut panel, &settings, &mut daily, 0.3);
    let (full_ymd, cap_ymd) = run_clock(&mut panel, &settings, &mut daily, 0.4);
    assert!(
        cap_ymd.width() > cap_md.width(),
        "enabling year prefix should widen capsule cleanly: ymd={:.1}, md={:.1}",
        cap_ymd.width(),
        cap_md.width()
    );
    let mut texts_ymd = Vec::new();
    for cs in &full_ymd.shapes {
        collect_texts(&cs.shape, &mut texts_ymd);
    }
    let year_date_r = texts_ymd
        .iter()
        .find(|(s, _)| s == "2026年11月28日")
        .map(|(_, r)| *r)
        .expect("must render full solar date `2026年11月28日` when show_year is true");
    let year_lunar_r = texts_ymd
        .iter()
        .find(|(s, _)| s == "十月二十")
        .map(|(_, r)| *r)
        .expect("must keep lunar date `十月二十` alongside year date");
    assert!(year_date_r.bottom() <= year_lunar_r.top() + 0.5);
    assert!(
        cap_ymd.expand(0.5).contains_rect(year_date_r)
            && cap_ymd.expand(0.5).contains_rect(year_lunar_r),
        "year+date+lunar must stay inside capsule: cap={cap_ymd:?}, date={year_date_r:?}, lunar={year_lunar_r:?}"
    );

    // 3. Pure capsule mode also respects extended clock width instead of 103pt hardcode
    panel.pure_capsule_mode = true;
    settings.capsule_clock_show_year = false;
    let _ = run_clock(&mut panel, &settings, &mut daily, 0.5);
    let (full_pure, cap_pure) = run_clock(&mut panel, &settings, &mut daily, 0.6);
    assert!(
        cap_pure.width() > 140.0,
        "pure_capsule_mode with extended clock must measure actual width, got {:.1}pt",
        cap_pure.width()
    );
    let mut texts_pure = Vec::new();
    for cs in &full_pure.shapes {
        collect_texts(&cs.shape, &mut texts_pure);
    }
    assert!(texts_pure.iter().any(|(s, _)| s == "21:51:37"));
    assert!(texts_pure.iter().any(|(s, _)| s == "11月28日"));
    assert!(texts_pure.iter().any(|(s, _)| s == "十月二十"));
}

#[test]
fn capsule_clock_reflects_pc_clock_date_and_optional_timezone_offset() {
    use chrono::{FixedOffset, NaiveDate};

    let offset = FixedOffset::west_opt(5 * 3600).unwrap();
    let naive_local = NaiveDate::from_ymd_opt(2026, 11, 30)
        .unwrap()
        .and_hms_opt(22, 15, 42)
        .unwrap();
    let dt = DateTime::<Local>::from_naive_utc_and_offset(naive_local - offset, offset);

    let mut settings = Settings {
        capsule_clock_show_date: true,
        capsule_clock_show_year: true,
        capsule_clock_show_lunar: false,
        capsule_clock_show_tz: true,
        ..Default::default()
    };
    let layout = format_capsule_clock(dt, &settings);
    assert_eq!(layout.time_str, "22:15");
    assert_eq!(layout.date_line.as_deref(), Some("2026年11月30日"));
    assert_eq!(layout.lunar_line.as_deref(), Some("UTC-5"));
    assert!(clock_has_extended_display(&settings));

    // 公历 + 农历 + 时区同时开启：次行合并为「农历 · 时区」保持两行紧凑布局
    settings.capsule_clock_show_lunar = true;
    let layout_all = format_capsule_clock(dt, &settings);
    assert_eq!(layout_all.date_line.as_deref(), Some("2026年11月30日"));
    assert!(
        layout_all
            .lunar_line
            .as_deref()
            .is_some_and(|s| s.ends_with(" · UTC-5")),
        "期望包含农历与 UTC-5 偏移，实际 {:?}",
        layout_all.lunar_line
    );

    // 仅开启时区偏移
    settings.capsule_clock_show_date = false;
    settings.capsule_clock_show_lunar = false;
    let layout_tz_only = format_capsule_clock(dt, &settings);
    assert_eq!(layout_tz_only.date_line.as_deref(), Some("UTC-5"));
    assert_eq!(layout_tz_only.lunar_line, None);
}

#[test]
fn leading_paw_orb_stays_visible_during_music_playback_with_modular_widgets() {
    use crate::assist::bluetooth::{BatterySource, BtDeviceKind};
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let settings = Settings {
        capsule_show_clock: true,
        capsule_show_battery: true,
        capsule_show_weather: true,
        capsule_show_wireless: true,
        weather_enabled: true,
        ..Default::default()
    };

    let weather = WeatherPairSnapshot {
        office: Some(crate::care::CityWeather {
            city: "测试城".into(),
            temp_c: 25.0,
            wmo_code: 0,
            is_day: Some(true),
            ..Default::default()
        }),
        ..WeatherPairSnapshot::default()
    };
    let bt_devices = vec![
        BtDevice {
            id: "mouse-1".into(),
            name: "Mouse".into(),
            battery: Some(35),
            kind: BtDeviceKind::Mouse,
            charging: Some(false),
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        },
        BtDevice {
            id: "headset-1".into(),
            name: "Headset".into(),
            battery: Some(60),
            kind: BtDeviceKind::Headphones,
            charging: Some(false),
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        },
    ];
    let media = MediaSnapshot {
        playing: true,
        title: "~~WAVE~~".into(),
        artist: "Artist".into(),
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &bt_devices,
        sys_bat: Some((88, true)),
        ai_quota_snapshot: None,
        ai_low_quota_acked: None,
        ai_selected_windows: None,
        ai_sessions_snapshot: None,
        ai_session_completed_acked: None,
        stock_snapshot: None,
        plugin_capsules: &[],
        toolbox_state: None,
    };
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let skin = DesktopSkinPalette::warm_porcelain();

    let mut zones = TopCapsuleZones::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let w = compute_modular_capsule_width(
            ctx,
            now,
            &settings,
            Pomodoro::Idle,
            true,
            false,
            &bag,
            &extras,
            false,
            1.0,
        );
        let rect = Rect::from_min_size(Pos2::new(10.0, 4.0), Vec2::new(w, 34.0));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                zones = paint_top_island_capsule_with_surface(
                    ui.painter(),
                    ui.painter(),
                    rect,
                    &style,
                    &skin,
                    0.0,
                    1.0,
                    true,
                    1.0,
                    0.0,
                    None,
                    now,
                    &settings,
                    Pomodoro::Idle,
                    Some(&media),
                    None,
                    None,
                    &bag,
                    &extras,
                    None,
                    None,
                    0.0,
                    None,
                    0.5,
                    false,
                    None,
                    0,
                    1.0,
                );
            });
    });

    let orb = zones
        .paw_orb
        .expect("播放音乐且多组件并存时，最左侧猫爪百宝袋按钮绝不能消失");
    let music = zones
        .music_caption
        .expect("音乐歌词/歌名模块应正常渲染");
    assert!(
        orb.right() < music.left(),
        "猫爪百宝袋应稳居最左侧且不与音乐区重叠: orb={orb:?}, music={music:?}"
    );
}

#[test]
fn capsule_toolbox_pills_zero_delta_when_unpinned_zero_jitter_1hz_tick_and_direct_tool_jump() {
    use crate::assist::toolbox_data::ToolboxTool;
    use chrono::TimeZone;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_treasure_bag_events: false,
        capsule_show_clock: true,
        ..Settings::default()
    };
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let empty_bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };

    let t_work_1 = Local.with_ymd_and_hms(2026, 11, 30, 11, 11, 11).single().unwrap();
    let t_work_2 = Local.with_ymd_and_hms(2026, 11, 30, 12, 38, 59).single().unwrap();
    let t_before = Local.with_ymd_and_hms(2026, 11, 30, 8, 30, 0).single().unwrap();
    let t_after = Local.with_ymd_and_hms(2026, 11, 30, 19, 30, 0).single().unwrap();

    // 1. 默认全部未固定时，胶囊宽度与无 toolbox_state 完全一致（0.0pt 增量，0Hz 刷新）
    let default_tb = crate::ui::paw_panel::toolbox_tab::ToolboxUiState::default();
    let mut w_none = 0.0_f32;
    let mut w_unpinned = 0.0_f32;
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let ex_none = CapsuleExtras {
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
        let ex_unpinned = CapsuleExtras {
            toolbox_state: Some(&default_tb),
            ..ex_none
        };
        w_none = compute_modular_capsule_width(
            ctx, t_work_1, &settings, Pomodoro::Idle, false, false, &empty_bag, &ex_none, false, 1.0,
        );
        w_unpinned = compute_modular_capsule_width(
            ctx,
            t_work_1,
            &settings,
            Pomodoro::Idle,
            false,
            false,
            &empty_bag,
            &ex_unpinned,
            false,
            1.0,
        );
    });
    assert!(
        (w_unpinned - w_none).abs() < 1e-4,
        "未固定任何小工具时胶囊宽度增量必须精确为 0.0pt: none={w_none}, unpinned={w_unpinned}"
    );

    // 2. 固定「实时收入」后：上班时段渲染 ¥...，跨秒跳变零宽度抖动，1Hz 整秒对齐唤醒，下班后停止 1Hz
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.store.salary.monthly_salary = 21_750.0;
    panel.toolbox_state.store.salary.work_days_per_month = 21.75;
    panel.toolbox_state.store.salary.start_time = "09:00".into();
    panel.toolbox_state.store.salary.end_time = "18:00".into();
    panel.toolbox_state.store.salary.count_overtime = false;
    assert_eq!(panel.collapsed_capsule_toolbox_tick_wait(t_work_1, &settings), None);

    panel.toolbox_state.store.salary.show_in_capsule = true;
    let wait_work = panel
        .collapsed_capsule_toolbox_tick_wait(t_work_1, &settings)
        .expect("上班时段固定实时收入应请求整秒对齐唤醒");
    assert!(wait_work <= Duration::from_millis(1020), "wait_work={wait_work:?}");
    let wait_before = panel
        .collapsed_capsule_toolbox_tick_wait(t_before, &settings)
        .expect("上班前仅请求到岗时刻单次唤醒");
    assert_eq!(wait_before, Duration::from_secs(1800));
    assert_eq!(
        panel.collapsed_capsule_toolbox_tick_wait(t_after, &settings),
        None,
        "下班且不计加班时应回落至 0Hz"
    );

    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, t_work_1, &weather, &clip_svc, None, None, 0.05,
    );
    let (full_w1, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, t_work_1, &weather, &clip_svc, None, None, 0.10,
    );
    let rect_w1 = panel.top_last_paw_rect.expect("capsule rect at t_work_1");
    let repaint_w1 = full_w1.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        repaint_w1 <= Duration::from_millis(1050),
        "上班时段折叠胶囊应调度 <= ~1s 重绘，实际 {repaint_w1:?}"
    );

    let (full_w2, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, t_work_2, &weather, &clip_svc, None, None, 1.10,
    );
    let rect_w2 = panel.top_last_paw_rect.expect("capsule rect at t_work_2");
    assert!(
        (rect_w1.width() - rect_w2.width()).abs() < 0.01,
        "等宽数字模板测量下秒级收入数字跳变不得产生任何胶囊宽度抖动: w1={}, w2={}",
        rect_w1.width(),
        rect_w2.width()
    );

    fn find_yen_rect(shapes: &[egui::epaint::ClippedShape]) -> Option<(String, Rect)> {
        fn walk(s: &egui::Shape) -> Option<(String, Rect)> {
            match s {
                egui::Shape::Text(t) if t.galley.text().starts_with('¥') => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                egui::Shape::Vec(v) => v.iter().find_map(walk),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape))
    }

    let (yen_1, _) = find_yen_rect(&full_w1.shapes).expect("capsule should render ¥ salary pill");
    let (yen_2, yen_2_rect) =
        find_yen_rect(&full_w2.shapes).expect("capsule should render updated ¥ salary pill");
    assert_ne!(yen_1, yen_2, "不同时刻收入文本应实时跳变更新");

    let (full_after, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, t_after, &weather, &clip_svc, None, None, 2.10,
    );
    let repaint_after = full_after.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    assert!(
        repaint_after > Duration::from_secs(2),
        "下班结算后不得继续触发 1s 高频重绘，实际 {repaint_after:?}"
    );

    // 3. 点击胶囊上的实时收入药丸：直接展开百宝袋并进入 ToolboxTool::Salary 二级页
    let click_pt = yen_2_rect.center();
    let _ = run_ai_quota_top_frame(
        &ctx,
        &mut panel,
        &settings,
        &mut daily,
        t_work_2,
        &weather,
        &clip_svc,
        Some(click_pt),
        Some(true),
        2.20,
    );
    let (_, click_out) = run_ai_quota_top_frame(
        &ctx,
        &mut panel,
        &settings,
        &mut daily,
        t_work_2,
        &weather,
        &clip_svc,
        Some(click_pt),
        Some(false),
        2.25,
    );
    assert!(panel.open);
    assert_eq!(panel.active_tab, PawTab::Toolbox);
    assert_eq!(panel.toolbox_state.active_tool(), Some(ToolboxTool::Salary));
    assert!(click_out
        .commands
        .iter()
        .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::Toolbox))));
}
