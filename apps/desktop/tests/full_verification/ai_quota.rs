#[allow(unused_imports)]
use crate::common::*;

#[test]
fn ai_quota_concentric_rings_multi_account_settings_and_commands_work_end_to_end() {
    use chrono::TimeZone;
    use pawkit::assist::ai_quota::{
        AiAccount, AiAccountSnapshot, AiAccountStatus, AiDisplayMode, AiLocalTokenSummary,
        AiProvider, AiQuotaStateSnapshot, AiQuotaWindow, AiWalletSummary,
    };
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::settings_view::{SettingsBookUi, SettingsSection};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::install_fonts_and_theme;
    use std::collections::HashMap;

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 24, 15, 30, 0)
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let codex_acc = AiAccount {
        id: "acc-codex".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        enabled: true,
        ..AiAccount::default()
    };
    let ds_acc = AiAccount {
        id: "acc-deepseek".into(),
        provider: AiProvider::DeepSeek,
        alias: "DeepSeek".into(),
        enabled: true,
        target_balance: 100.0,
        ..AiAccount::default()
    };

    let mut statuses = HashMap::new();
    statuses.insert(
        "acc-codex".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Plus".into(),
            updated_at_ts: now.timestamp() - 30,
            windows: vec![
                AiQuotaWindow {
                    label: "5小时".into(),
                    window_secs: Some(18_000),
                    remaining_pct: 78.0,
                    reset_at_ts: Some(now.timestamp() + 7_800),
                    count_detail: None,
                },
                AiQuotaWindow {
                    label: "7天".into(),
                    window_secs: Some(604_800),
                    remaining_pct: 91.0,
                    reset_at_ts: Some(now.timestamp() + 180_000),
                    count_detail: None,
                },
            ],
            wallet: None,
            local_tokens: Some(AiLocalTokenSummary {
                today_tokens: 142_500,
                week_tokens: 3_800_000,
                ..Default::default()
            }),
        }),
    );
    statuses.insert(
        "acc-deepseek".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "API 钱包".into(),
            updated_at_ts: now.timestamp() - 15,
            windows: Vec::new(),
            wallet: Some(AiWalletSummary {
                currency_symbol: "¥".into(),
                remaining: 42.80,
                granted: Some(10.0),
                topped_up: Some(32.80),
                today_spend: None,
                month_spend: None,
                unlimited: false,
            }),
            local_tokens: None,
        }),
    );
    let quota_snap = AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(now.timestamp()),
    };

    for skin in [
        DesktopSkinPreset::SakuraMist,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::MistMica,
        DesktopSkinPreset::WarmPorcelain,
    ] {
        let mut settings = Settings {
            desktop_skin: skin,
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_enabled_tabs: PawTab::ALL.to_vec(),
            paw_default_tab: PawTab::AiQuota,
            paw_reduce_motion: true,
            ..Settings::default()
        };
        settings.ai_quota.enabled = true;
        settings.ai_quota.selected_account_id = "acc-codex".into();
        settings.ai_quota.accounts = vec![codex_acc.clone(), ds_acc.clone()];

        let mut panel = PawPanelState::default();
        panel.set_ai_quota_snapshot(quota_snap.clone());
        panel.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);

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

        let mut last_output = None;
        let mut panel_rect = egui::Rect::NOTHING;
        for step in 0..4 {
            let mut raw = egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.0);
            last_output = Some(ctx.run(raw, |ctx| {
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
                        dt_anim: 1.0 / 60.0,
                        life_time: step as f32 * 0.1,
                    },
                );
                panel_rect = out.interactive_rects.last().copied().unwrap_or(egui::Rect::NOTHING);
            }));
        }

        let output = last_output.unwrap();
        let mut all_texts = Vec::new();
        let mut deepseek_pill_center = None;
        let mut mode_pill_center = None;
        for clipped in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &clipped.shape {
                let s = text.galley.text().to_string();
                let tr = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                if tr.width() > 1.0 && tr.height() > 1.0 && text.override_text_color != Some(egui::Color32::TRANSPARENT) {
                    assert!(
                        panel_rect.expand(2.0).contains_rect(tr),
                        "skin={skin:?} 下 AI 额度页文字 {s:?} 越出面板边界: text={tr:?} panel={panel_rect:?}"
                    );
                }
                if s == "DeepSeek" {
                    deepseek_pill_center = Some(tr.center());
                }
                if s == "可用额度" {
                    mode_pill_center = Some(tr.center());
                }
                all_texts.push(s);
            }
        }
        assert!(
            all_texts.iter().any(|t| t == "91") && all_texts.iter().any(|t| t == "%"),
            "应显示主周期 7天 91% 可用读数: {all_texts:?}"
        );
        assert!(all_texts.iter().any(|t| t == "Plus"), "应显示 Plus 套餐徽章: {all_texts:?}");
        assert!(
            all_texts.iter().any(|t| t == "本机 Token")
                && all_texts.iter().any(|t| t == "今日")
                && all_texts.iter().any(|t| t == "142.5K"),
            "右侧应显示本机 JSONL Token 统计: {all_texts:?}"
        );

        // 验证点击圆环切换为「已用」指令，点击「DeepSeek」胶囊切换账号指令
        let mode_pt = mode_pill_center.expect("应渲染圆环中心「可用额度」切换区");
        let mut mode_cmds = Vec::new();
        for (pressed, events) in [
            (
                true,
                vec![
                    egui::Event::PointerMoved(mode_pt),
                    egui::Event::PointerButton {
                        pos: mode_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                false,
                vec![egui::Event::PointerButton {
                    pos: mode_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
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
                            cursor_in_window: Some(mode_pt),
                            pointer_pressed: pressed,
                            pointer_down: pressed,
                            dt_anim: 1.0 / 60.0,
                            life_time: 0.5,
                        },
                    );
                    mode_cmds.extend(out.commands);
                },
            );
        }
        assert!(
            mode_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::ToggleAiQuotaDisplayMode)),
            "点击「剩余」胶囊应发出 ToggleAiQuotaDisplayMode: {mode_cmds:?}"
        );
        settings.ai_quota.display_mode = AiDisplayMode::Used;

        let ds_pt = deepseek_pill_center.expect("应渲染 DeepSeek 账号胶囊");
        let mut acc_cmds = Vec::new();
        for (pressed, events) in [
            (
                true,
                vec![
                    egui::Event::PointerMoved(ds_pt),
                    egui::Event::PointerButton {
                        pos: ds_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            ),
            (
                false,
                vec![egui::Event::PointerButton {
                    pos: ds_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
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
                            cursor_in_window: Some(ds_pt),
                            pointer_pressed: pressed,
                            pointer_down: pressed,
                            dt_anim: 1.0 / 60.0,
                            life_time: 0.6,
                        },
                    );
                    acc_cmds.extend(out.commands);
                },
            );
        }
        assert!(
            acc_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::SelectAiQuotaAccount(id) if id == "acc-deepseek")),
            "点击 DeepSeek 账号胶囊应发出 SelectAiQuotaAccount(\"acc-deepseek\"): {acc_cmds:?}"
        );

        // 切换到 DeepSeek 钱包账号后应渲染 ¥42.80 金额与赠金/充值明细
        settings.ai_quota.selected_account_id = "acc-deepseek".into();
        let ds_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ctx| {
                panel.render_top_fixed(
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
                        life_time: 0.7,
                    },
                );
            },
        );
        let ds_texts: Vec<String> = ds_out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(
            ds_texts.iter().any(|t| t == "¥42.80"),
            "切换到 DeepSeek 账号应显示 ¥42.80 余额: {ds_texts:?}"
        );
    }

    // 验证设置中心 SettingsSection::AiQuota 与关键词搜索正常渲染
    let mut book = SettingsBookUi::default();
    book.ai_quota_snap = quota_snap;
    book.request_open_section(SettingsSection::AiQuota);
    let mut s = Settings::default();
    s.ai_quota.accounts = vec![codex_acc, ds_acc];
    let mail_snap = MailStatusSnapshot::default();
    let settings_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 680.0));
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(settings_rect),
            ..Default::default()
        },
        |ctx| {
            let _ = book.show_if_open(
                ctx,
                now,
                &mut s,
                &mut daily,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                false,
                false,
            );
        },
    );
    assert_eq!(book.active_tab, 10);
}

#[test]
fn ordinary_user_recursive_stress_12_tabs_5_ai_accounts_otp_privacy_care_and_820_settings() {
    use chrono::TimeZone;
    use pawkit::assist::ai_quota::{
        AiAccount, AiAccountSnapshot, AiAccountStatus, AiLocalTokenSummary, AiProvider,
        AiQuotaStateSnapshot, AiQuotaWindow, AiWalletSummary, RelayFlavor,
    };
    use pawkit::assist::mail_otp::{MailStatusSnapshot, OtpDelivery};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::assist::{MessengerClient, UnreadItem};
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DesktopSkinPreset, EdgeDock, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{
        resolve_top_paw_canvas, MonitorWorkArea, StageViewport, STAGE_Y_OFFSET,
    };
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::settings_view::SettingsSection;
    use pawkit::ui::stage_view::StageCommand;

    fn collect_text_shapes(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(String, egui::Rect, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                let rect = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                out.push((t.galley.text().to_string(), rect, clip));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_text_shapes(s, clip, out);
                }
            }
            _ => {}
        }
    }

    // 0. 验证旧版 11/11「全部开启」用户升级后自动平滑获得新增页签（AI 额度 / 无线），而默认精简 6 页签保持不变
    let mut legacy_all: Settings = serde_json::from_str(
        r#"{
            "paw_enabled_tabs": [
                "Music","Todo","Water","Focus","Sedentary",
                "Weather","Calendar","Shelf","Clipboard","Mail","Care"
            ],
            "lyrics_online_default_v2": true
        }"#,
    )
    .expect("应反序列化旧版 11 页签配置");
    assert!(legacy_all.migrate_legacy());
    legacy_all.sanitize();
    assert_eq!(legacy_all.paw_enabled_tabs.len(), 15);
    assert!(legacy_all.paw_enabled_tabs.contains(&PawTab::AiQuota));
    assert!(legacy_all.paw_enabled_tabs.contains(&PawTab::Wireless));
    assert!(legacy_all.paw_enabled_tabs.contains(&PawTab::Perf));
    assert!(legacy_all.paw_enabled_tabs.contains(&PawTab::Toolbox));
    assert_eq!(Settings::default().paw_enabled_tabs.len(), 11);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 24, 14, 30, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let unreads = [UnreadItem {
        client: MessengerClient::WeChat,
        pid: 4242,
        window: 1001,
    }];

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(20261124, Personality::Gentle);
    b.automatic = false;
    b.current = Activity::FrontSit;
    b.phase = Phase::Rest;
    let stage = StageEvaluator::new(atlas, b);
    let wa = (0i32, 0i32, 1920i32, 1040i32);

    // 1. 12 页签全开跨缩放 (0.65 / 1.0 / 1.25) + 待处理提醒铃铛 + 窄窗贴边 (EdgeDock) 零溢出与滚轮切页验证
    for &scale in &[0.65_f32, 1.0, 1.25] {
        let mut settings = Settings {
            stage_scale: scale,
            office_mode: false,
            paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
            paw_reduce_motion: true,
            paw_enabled_tabs: PawTab::ALL.to_vec(),
            paw_default_tab: PawTab::Clipboard,
            desktop_skin: DesktopSkinPreset::SakuraMist,
            ..Settings::default()
        };
        let mut daily = DailyState::default();
        let mut active_drawer = None;
        let mut bubble = None;

        // 1a. BesideCat 标准宽度 + 右侧同时出现 🔔 / ⚙ / ×
        let mut renderer = StageRenderer::default();
        let vp_open = StageViewport {
            width: 720.0,
            height: 470.0,
            cam_x: 0.0,
            cam_y: STAGE_Y_OFFSET - 140.0,
        };
        renderer.viewport = Some(vp_open);
        renderer.work_area_px = Some(wa);
        renderer.paw_panel.open_with_tab(Some(PawTab::Clipboard), PawTab::Clipboard);
        renderer.paw_panel.panel_t = 1.0;

        let stage_bounds = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(vp_open.width, vp_open.height),
        );
        let mut out_frame = None;
        for _ in 0..3 {
            out_frame = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(stage_bounds),
                    ..Default::default()
                },
                |ctx| {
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
                        &unreads,
                        None,
                        &[],
                        None,
                        None,
                        &mut active_drawer,
                        &mut bubble,
                        None,
                    );
                },
            ));
        }
        let frame = out_frame.unwrap();
        let panel_rect = renderer.paw_panel.panel_rect().expect("面板应展开");
        let strip = workbench_tab_strip(&frame, panel_rect, &ctx);
        let mut texts = Vec::new();
        for c in &frame.shapes {
            collect_text_shapes(&c.shape, c.clip_rect, &mut texts);
        }
        let gear_x = texts
            .iter()
            .find(|(t, r, _)| t == "⚙" && panel_rect.expand(2.0).contains(r.center()))
            .map(|(_, r, _)| r.left())
            .expect("应渲染设置齿轮定位锚点");
        assert!(
            strip.right() <= gear_x + 2.0,
            "scale={scale} 12 页签导航轨右缘 {:?} 不得侵入右侧控制按钮 {gear_x}",
            strip.right()
        );
        for &tab in &PawTab::ALL {
            let pt = workbench_tab_point(&frame, &ctx, strip, &PawTab::ALL, PawTab::Clipboard, tab);
            assert!(
                strip.contains(pt),
                "scale={scale} 页签 {tab:?} 点击中心 {pt:?} 必须严格位于导航轨 {strip:?} 内部"
            );
        }

        // 1b. 窄窗贴边 (EdgeDock::Right) 下 12 页签同样绝不溢出，且支持滚轮切页
        settings.edge_dock = Some(EdgeDock::Right);
        let vp_peek = StageViewport::for_peek(true);
        renderer.viewport = Some(vp_peek);
        let peek_bounds = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(vp_peek.width, vp_peek.height),
        );
        let mut narrow_frame = None;
        for _ in 0..3 {
            narrow_frame = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(peek_bounds),
                    ..Default::default()
                },
                |ctx| {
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
                        &unreads,
                        None,
                        &[],
                        None,
                        None,
                        &mut active_drawer,
                        &mut bubble,
                        None,
                    );
                },
            ));
        }
        let n_frame = narrow_frame.unwrap();
        let narrow_panel_rect = renderer.paw_panel.panel_rect().expect("贴边面板应展开");
        let n_strip = workbench_tab_strip(&n_frame, narrow_panel_rect, &ctx);
        assert!(
            n_strip.right() < narrow_panel_rect.right() - 36.0,
            "scale={scale} 窄窗贴边 12 页签导航轨 {n_strip:?} 不得溢出面板 {narrow_panel_rect:?}"
        );
        // 在导航轨上滚动鼠标滚轮应顺滑切换到下一页签 (Clipboard -> Mail)
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(peek_bounds),
                events: vec![
                    egui::Event::PointerMoved(n_strip.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -24.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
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
                    &unreads,
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut bubble,
                    Some(n_strip.center()),
                );
            },
        );
        assert_eq!(
            renderer.paw_panel.active_tab,
            PawTab::Mail,
            "scale={scale} 滚轮下滚应切换到相邻页签 Mail"
        );
    }

    // 2. AI 额度 5 账号中文长别名分页器 + 余额耗尽告警 + Stale 与本地 Token 共存 + 纯本地会话卡片验证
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
    let top_bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let mut ai_settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Settings::default()
    };
    ai_settings.ai_quota.enabled = true;
    let accs: Vec<AiAccount> = [
        ("acc-1", AiProvider::Relay, "公司主力中转站 Sub2API"),
        ("acc-2", AiProvider::Claude, "Claude Code 本地会话"),
        ("acc-3", AiProvider::DeepSeek, "DeepSeek 生产钱包"),
        ("acc-4", AiProvider::Glm, "智谱 GLM 包月"),
        ("acc-5", AiProvider::OpenRouter, "OpenRouter 备用"),
    ]
    .into_iter()
    .map(|(id, provider, alias)| AiAccount {
        id: id.into(),
        provider,
        alias: alias.into(),
        relay_flavor: RelayFlavor::Sub2Api,
        enabled: true,
        ..AiAccount::default()
    })
    .collect();
    ai_settings.ai_quota.selected_account_id = "acc-1".into();
    ai_settings.ai_quota.accounts = accs;

    let mut quota_snap = AiQuotaStateSnapshot {
        refreshing: false,
        last_refresh_ts: Some(now.timestamp()),
        statuses: std::collections::HashMap::new(),
    };
    // acc-1: 余额耗尽 ($0.00)
    quota_snap.statuses.insert(
        "acc-1".into(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Sub2API PayGo".into(),
            updated_at_ts: now.timestamp(),
            windows: vec![],
            wallet: Some(AiWalletSummary {
                currency_symbol: "$".into(),
                remaining: 0.0,
                granted: Some(50.0),
                topped_up: None,
                unlimited: false,
                today_spend: Some(3.2),
                month_spend: None,
            }),
            local_tokens: None,
        }),
    );
    // acc-2: Stale 态同时携带本机 Token 统计
    quota_snap.statuses.insert(
        "acc-2".into(),
        AiAccountStatus::Stale {
            snapshot: AiAccountSnapshot {
                plan: "Claude Max".into(),
                updated_at_ts: now.timestamp() - 300,
                windows: vec![AiQuotaWindow {
                    label: "5h 窗口".into(),
                    window_secs: Some(18_000),
                    remaining_pct: 60.0,
                    reset_at_ts: Some(now.timestamp() + 3600),
                    count_detail: None,
                }],
                wallet: None,
                local_tokens: Some(AiLocalTokenSummary {
                    today_tokens: 185_000,
                    week_tokens: 1_240_000,
                    ..Default::default()
                }),
            },
            reason: "网络波动已回退缓存".into(),
        },
    );
    // acc-4: 纯本机 Token（无窗口、无钱包）
    quota_snap.statuses.insert(
        "acc-4".into(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "本机日志统计".into(),
            updated_at_ts: now.timestamp(),
            windows: vec![],
            wallet: None,
            local_tokens: Some(AiLocalTokenSummary {
                today_tokens: 42_500,
                week_tokens: 310_000,
                ..Default::default()
            }),
        }),
    );

    let mut ai_panel = PawPanelState::default();
    ai_panel.set_ai_quota_snapshot(quota_snap.clone());
    ai_panel.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);
    let mut daily = DailyState::default();
    let mut ai_panel_bounds = egui::Rect::NOTHING;
    let mut ai_out = None;
    for _ in 0..4 {
        ai_out = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(top_bounds),
                ..Default::default()
            },
            |ctx| {
                let out = ai_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &ai_settings,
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
                        dt_anim: 0.016,
                        life_time: 1.0,
                    },
                );
                ai_panel_bounds = out.interactive_rects[0];
            },
        ));
    }
    let ai_frame = ai_out.unwrap();
    let mut ai_texts = Vec::new();
    for c in &ai_frame.shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut ai_texts);
    }
    assert!(
        ai_texts.iter().any(|(t, _, _)| t.contains("已耗尽")),
        "$0.00 钱包应明确展示『已耗尽』状态: {:?}",
        ai_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );
    let (_, next_arrow_rect, _) = ai_texts
        .iter()
        .find(|(t, _, _)| t == "›")
        .expect("5 个长名称账号应展示右翻页箭头 ›");
    assert!(
        ai_panel_bounds.contains_rect(*next_arrow_rect),
        "右翻页箭头 › 必须完整位于面板内部，不得被长中文账号名挤出边界: arrow={next_arrow_rect:?}, panel={ai_panel_bounds:?}"
    );

    // 切换到 acc-2 验证 Stale 提示与今日 Token 同时保留
    ai_settings.ai_quota.selected_account_id = "acc-2".into();
    let stale_frame = ctx.run(
        egui::RawInput {
            screen_rect: Some(top_bounds),
            ..Default::default()
        },
        |ctx| {
            let _ = ai_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &ai_settings,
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
                    dt_anim: 0.016,
                    life_time: 1.2,
                },
            );
        },
    );
    let mut stale_texts = Vec::new();
    for c in &stale_frame.shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut stale_texts);
    }
    assert!(
        stale_texts.iter().any(|(t, _, _)| t == "185.0K")
            && stale_texts.iter().any(|(t, _, _)| t == "今日")
            && stale_texts.iter().any(|(t, _, _)| t.contains("缓存")),
        "Stale 状态应同时保留本机 Token 用量与缓存状态标识: {:?}",
        stale_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );

    // 切换到 acc-4 验证纯本机 Token 卡片友好展示『本机会话』而非空白报错
    ai_settings.ai_quota.selected_account_id = "acc-4".into();
    let tok_frame = ctx.run(
        egui::RawInput {
            screen_rect: Some(top_bounds),
            ..Default::default()
        },
        |ctx| {
            let _ = ai_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &ai_settings,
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
                    dt_anim: 0.016,
                    life_time: 1.3,
                },
            );
        },
    );
    let mut tok_texts = Vec::new();
    for c in &tok_frame.shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut tok_texts);
    }
    assert!(
        tok_texts.iter().any(|(t, _, _)| t.contains("纯本地统计"))
            && tok_texts.iter().any(|(t, _, _)| t == "本机 Token")
            && tok_texts.iter().any(|(t, _, _)| t == "42.5K"),
        "纯本机 Token 快照应展示纯本地统计卡片: {:?}",
        tok_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );

    // 3. 护理页 0 天口粮绝不误标『余粮充足』，且默认 6 项护理任务全部可达
    let mut care_settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    care_settings.food.enabled = false;
    care_settings.food.opened_date = "2020-01-01".into();
    assert_eq!(care_settings.care_tasks.len(), 6);
    let mut care_panel = PawPanelState::default();
    care_panel.open_with_tab(Some(PawTab::Care), PawTab::Care);
    let mut care_panel_bounds = egui::Rect::NOTHING;
    let mut care_frame = None;
    for _ in 0..4 {
        care_frame = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(top_bounds),
                ..Default::default()
            },
            |ctx| {
                let out = care_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &care_settings,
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
                        dt_anim: 0.016,
                        life_time: 1.0,
                    },
                );
                care_panel_bounds = out.interactive_rects[0];
            },
        ));
    }
    let mut care_texts = Vec::new();
    for c in &care_frame.unwrap().shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut care_texts);
    }
    assert!(
        care_texts.iter().any(|(t, _, _)| t == "已吃完")
            && !care_texts.iter().any(|(t, _, _)| t == "余粮充足"),
        "0 天口粮即使关闭提醒也必须显示『已吃完』而非『余粮充足』: {:?}",
        care_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );
    // 模拟用户在护理列表内向下滚动鼠标滚轮，验证第 6 项默认护理任务『年度疫苗 & 体检』可滚动触达
    let scroll_pt = care_panel_bounds.center() + egui::vec2(0.0, 24.0);
    let mut scrolled_care = None;
    for step in 0..10 {
        let events = if (1..=8).contains(&step) {
            vec![
                egui::Event::PointerMoved(scroll_pt),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -240.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        } else {
            vec![egui::Event::PointerMoved(scroll_pt)]
        };
        scrolled_care = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(top_bounds),
                events,
                ..Default::default()
            },
            |ctx| {
                let _ = care_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &care_settings,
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
                        cursor_in_window: Some(scroll_pt),
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.016,
                        life_time: 1.1 + step as f32 * 0.1,
                    },
                );
            },
        ));
    }
    let mut scrolled_care_texts = Vec::new();
    for c in &scrolled_care.unwrap().shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut scrolled_care_texts);
    }
    assert!(
        scrolled_care_texts
            .iter()
            .any(|(t, _, _)| t.contains("年度疫苗")),
        "向下滚动后第 6 项默认护理任务『年度疫苗 & 体检』应完整滚入视野: {:?}",
        scrolled_care_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );

    // 4. 验证码顶栏横幅防窥脱敏 + 邮件页超时打码后『显码』按钮切换验证
    let mut otp_panel = PawPanelState::default();
    let otp_bubble = SpeechBubble {
        title: "叼来验证码 482910".into(),
        body: "点击一键复制".into(),
        action_label: Some("复制验证码".into()),
        action: Some(BubbleAction::CopyOtp("482910".into())),
        remaining_secs: 15.0,
        is_messenger_alert: false,
    };
    otp_panel.sync_active_bubble(Some(&otp_bubble), false, None);
    let mut otp_settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    otp_settings.mail_otp.enabled = true;
    let mut banner_frame = None;
    for _ in 0..3 {
        banner_frame = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(top_bounds),
                ..Default::default()
            },
            |ctx| {
                let _ = otp_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &otp_settings,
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
                        life_time: 1.0,
                    },
                );
            },
        ));
    }
    let mut banner_texts = Vec::new();
    for c in &banner_frame.unwrap().shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut banner_texts);
    }
    assert!(
        banner_texts.iter().any(|(t, _, _)| t.contains("收到新登录验证码"))
            && !banner_texts.iter().any(|(t, _, _)| t.contains("482910")),
        "屏幕顶部横幅应隐藏明文验证码防窥: {:?}",
        banner_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
    );

    let aged_otp = [OtpDelivery {
        code: "482910".into(),
        sender: "GitHub".into(),
        subject: "Sign in verification".into(),
        received_hhmm: "14:20".into(),
        arrived_at: Instant::now() - Duration::from_secs(120),
        copied: false,
    }];
    otp_panel.open_with_tab(Some(PawTab::Mail), PawTab::Mail);
    let mut mail_frame = None;
    for _ in 0..3 {
        mail_frame = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(top_bounds),
                ..Default::default()
            },
            |ctx| {
                let _ = otp_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &otp_settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &aged_otp,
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
                        dt_anim: 0.016,
                        life_time: 1.5,
                    },
                );
            },
        ));
    }
    let mut mail_texts = Vec::new();
    for c in &mail_frame.unwrap().shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut mail_texts);
    }
    let (_, reveal_rect, _) = mail_texts
        .iter()
        .find(|(t, _, _)| t == "显码")
        .expect("超时打码的验证码应提供『显码』按钮");
    assert!(!mail_texts.iter().any(|(t, _, _)| t == "482910"));
    let reveal_pt = reveal_rect.center();
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(top_bounds),
            events: vec![
                egui::Event::PointerMoved(reveal_pt),
                egui::Event::PointerButton {
                    pos: reveal_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: reveal_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let _ = otp_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &otp_settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &aged_otp,
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement,
                    cursor_in_window: Some(reveal_pt),
                    pointer_pressed: true,
                    pointer_down: false,
                    dt_anim: 0.016,
                    life_time: 1.6,
                },
            );
        },
    );
    let after_reveal = ctx.run(
        egui::RawInput {
            screen_rect: Some(top_bounds),
            ..Default::default()
        },
        |ctx| {
            let _ = otp_panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &otp_settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &aged_otp,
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
                    dt_anim: 0.016,
                    life_time: 1.7,
                },
            );
        },
    );
    let mut after_texts = Vec::new();
    for c in &after_reveal.shapes {
        collect_text_shapes(&c.shape, c.clip_rect, &mut after_texts);
    }
    assert!(
        after_texts.iter().any(|(t, _, _)| t == "482910"),
        "点击『显码』后应临时展示完整验证码 482910"
    );

    // 5. 820×560 最小设置窗口全页面与所有 Section 扫描 + AI 额度编辑按钮验证
    let settings_ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&settings_ctx);
    let mut book = SettingsBookUi::default();
    book.ai_quota_snap = quota_snap;
    let min_win = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 560.0));
    for page in 0..5 {
        book.request_open(Some(page));
        let out = settings_ctx.run(
            egui::RawInput {
                screen_rect: Some(min_win),
                ..Default::default()
            },
            |ctx| {
                let _ = book.show_if_open(
                    ctx,
                    now,
                    &mut ai_settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    false,
                    false,
                );
            },
        );
        let mut page_texts = Vec::new();
        for c in &out.shapes {
            collect_text_shapes(&c.shape, c.clip_rect, &mut page_texts);
        }
        assert!(
            !page_texts.iter().any(|(t, _, _)| t == "Unaligned"),
            "820×560 最小窗口 page={page} 出现 Unaligned 布局异常"
        );
    }
    for sec in [
        SettingsSection::Weather,
        SettingsSection::Mail,
        SettingsSection::LyricsAndCalendar,
        SettingsSection::Clipboard,
        SettingsSection::TasksAndFiles,
        SettingsSection::AiQuota,
    ] {
        let sec_ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&sec_ctx);
        book.request_open_section(sec);
        let check_rect = if sec == SettingsSection::AiQuota {
            // Headless Embedded 模式额外叠加了标题栏+顶栏搜索与主Tab (约170pt)，补偿后等价于真实桌面 820×560 视口高度
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 720.0))
        } else {
            min_win
        };
        let mut last_out = None;
        for _ in 0..2 {
            last_out = Some(sec_ctx.run(
                egui::RawInput {
                    screen_rect: Some(check_rect),
                    ..Default::default()
                },
                |ctx| {
                    let flags = book.show_if_open(
                        ctx,
                        now,
                        &mut ai_settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &mail_snap,
                        &[],
                        false,
                        false,
                    );
                    let _ = StageCommand::RefreshAiQuota;
                    let _ = flags;
                },
            ));
        }
        let out = last_out.unwrap();
        let mut sec_texts = Vec::new();
        for c in &out.shapes {
            collect_text_shapes(&c.shape, c.clip_rect, &mut sec_texts);
        }
        assert!(
            !sec_texts.iter().any(|(t, _, _)| t == "Unaligned"),
            "820 窄窗 section={sec:?} 出现 Unaligned 布局异常"
        );
        if sec == SettingsSection::AiQuota {
            let (_, edit_rect, _) = sec_texts
                .iter()
                .find(|(t, _, _)| t == "编辑")
                .unwrap_or_else(|| {
                    panic!(
                        "AI 额度设置页在 820pt 窄窗下应渲染『编辑』按钮: {:?}",
                        sec_texts.iter().map(|x| &x.0).collect::<Vec<_>>()
                    )
                });
            assert!(
                edit_rect.right() <= 820.0,
                "820pt 窄窗下『编辑』按钮不得横向越界: {edit_rect:?}"
            );
        }
    }
}
