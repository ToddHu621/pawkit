use super::model::{build_right_detail_model, hero_ring_metrics};
use super::strip::allocate_tab_widths;
use super::*;
use crate::assist::ai_quota::{
    AiAccount, AiAccountSnapshot, AiAccountStatus, AiDisplayMode, AiLocalTokenSummary,
    AiProvider, AiQuotaWindow, AiWalletSummary,
};
use chrono::TimeZone;
use eframe::egui::TextureId;

fn sample_window(label: &str, secs: Option<i64>, rem_pct: f32, reset: Option<i64>) -> AiQuotaWindow {
    AiQuotaWindow {
        label: label.to_string(),
        window_secs: secs,
        remaining_pct: rem_pct,
        reset_at_ts: reset,
        count_detail: None,
    }
}

#[test]
fn format_reset_schedule_formats_same_day_and_future_weekday() {
    let now_dt = Local.with_ymd_and_hms(2026, 11, 26, 20, 2, 0).single().unwrap();
    let same_day = Local.with_ymd_and_hms(2026, 11, 26, 23, 45, 0).single().unwrap();
    let next_wed = Local.with_ymd_and_hms(2026, 12, 2, 3, 41, 0).single().unwrap();

    assert_eq!(
        format_reset_schedule(Some(same_day.timestamp()), now_dt.timestamp()),
        "今日 23:45 重置"
    );
    assert_eq!(
        format_reset_schedule(Some(next_wed.timestamp()), now_dt.timestamp()),
        "周三 03:41 重置"
    );
    assert_eq!(format_reset_schedule(None, now_dt.timestamp()), "");
}

#[test]
fn select_primary_window_prefers_longest_unless_depleted() {
    let w5h = sample_window("5小时", Some(18_000), 82.0, None);
    let w7d = sample_window("7天", Some(604_800), 77.0, None);
    let normal_windows = [w5h.clone(), w7d.clone()];
    let picked = select_primary_window(&normal_windows).unwrap();
    assert_eq!(picked.label, "7天");
    assert_eq!(format_primary_window_title(picked), "7 天额度");

    let w5h_dep = sample_window("5小时", Some(18_000), 0.0, None);
    let depleted_windows = [w5h_dep, w7d];
    let picked_dep = select_primary_window(&depleted_windows).unwrap();
    assert_eq!(picked_dep.label, "5小时");
    assert_eq!(format_primary_window_title(picked_dep), "5 小时额度");
}

#[test]
fn format_strip_status_text_covers_all_states() {
    let dt = Local.with_ymd_and_hms(2026, 11, 26, 20, 1, 0).single().unwrap();
    let live = AiAccountStatus::Live(AiAccountSnapshot {
        updated_at_ts: dt.timestamp(),
        ..Default::default()
    });
    assert_eq!(
        format_strip_status_text(Some(&live), false, false),
        ("20:01 更新".to_string(), false)
    );
    assert_eq!(
        format_strip_status_text(Some(&live), true, false),
        ("同步中…".to_string(), false)
    );

    let stale = AiAccountStatus::Stale {
        snapshot: AiAccountSnapshot {
            updated_at_ts: dt.timestamp(),
            ..Default::default()
        },
        reason: "网络超时".to_string(),
    };
    assert_eq!(
        format_strip_status_text(Some(&stale), false, false),
        ("缓存 20:01".to_string(), true)
    );

    let live_no_ts = AiAccountStatus::Live(AiAccountSnapshot::default());
    assert_eq!(
        format_strip_status_text(Some(&live_no_ts), false, false),
        ("已同步".to_string(), false)
    );
}

#[test]
fn right_detail_model_covers_all_four_cases() {
    let acc = AiAccount::default();

    // Case A: local_tokens present -> 本机 Token
    let snap_a = AiAccountSnapshot {
        plan: "Prolite".into(),
        windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
        local_tokens: Some(AiLocalTokenSummary {
            today_tokens: 355_400_000,
            week_tokens: 2_600_000_000,
            ..Default::default()
        }),
        ..Default::default()
    };
    let m_a = build_right_detail_model(&acc, &snap_a, AiDisplayMode::Remaining);
    assert_eq!(m_a.title, "本机 Token");
    assert_eq!(m_a.rows[0].label, "今日");
    assert_eq!(m_a.rows[0].value, "355.4M");
    assert_eq!(m_a.rows[1].label, "近 7 天");
    assert_eq!(m_a.rows[1].value, "2.6B");

    // Case B: multi-window without local_tokens -> 窗口明细
    let snap_b = AiAccountSnapshot {
        windows: vec![
            sample_window("7天", Some(604_800), 77.0, None),
            sample_window("5小时", Some(18_000), 91.0, None),
        ],
        ..Default::default()
    };
    let m_b = build_right_detail_model(&acc, &snap_b, AiDisplayMode::Remaining);
    assert_eq!(m_b.title, "窗口明细");
    assert_eq!(m_b.rows[0].label, "5小时");
    assert_eq!(m_b.rows[0].value, "91%");
    assert_eq!(m_b.rows[1].label, "7天");
    assert_eq!(m_b.rows[1].value, "77%");

    // Case C: wallet -> 账户余额
    let snap_c = AiAccountSnapshot {
        wallet: Some(AiWalletSummary {
            currency_symbol: "¥".into(),
            remaining: 42.8,
            granted: Some(10.0),
            topped_up: Some(32.8),
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        ..Default::default()
    };
    let m_c = build_right_detail_model(&acc, &snap_c, AiDisplayMode::Remaining);
    assert_eq!(m_c.title, "账户余额");
    assert_eq!(m_c.rows[0].label, "当前余额");
    assert_eq!(m_c.rows[0].value, "¥42.80");
    assert_eq!(m_c.rows[1].label, "赠金");
    assert_eq!(m_c.rows[1].value, "¥10.00");

    // Case D: single window without local_tokens or wallet -> 配额详情
    let snap_d = AiAccountSnapshot {
        plan: "Pro".into(),
        windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
        ..Default::default()
    };
    let m_d = build_right_detail_model(&acc, &snap_d, AiDisplayMode::Remaining);
    assert_eq!(m_d.title, "配额详情");
    assert_eq!(m_d.rows[0].label, "已用占比");
    assert_eq!(m_d.rows[0].value, "23%");
    assert_eq!(m_d.rows[1].label, "当前方案");
    assert_eq!(m_d.rows[1].value, "Pro");
}

#[test]
fn hero_ring_metrics_switches_between_remaining_and_used() {
    let acc = AiAccount::default();
    let snap = AiAccountSnapshot {
        windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
        ..Default::default()
    };
    let (frac_r, _, main_r, sub_r, dep_r) =
        hero_ring_metrics(&snap, &acc, AiDisplayMode::Remaining);
    assert!((frac_r - 0.77).abs() < 0.01);
    assert_eq!(main_r, "77%");
    assert_eq!(sub_r, "可用额度");
    assert!(!dep_r);

    let (frac_u, _, main_u, sub_u, dep_u) =
        hero_ring_metrics(&snap, &acc, AiDisplayMode::Used);
    assert!((frac_u - 0.23).abs() < 0.01);
    assert_eq!(main_u, "23%");
    assert_eq!(sub_u, "已用额度");
    assert!(!dep_u);
}

#[test]
fn fig1_layout_renders_cleanly_across_all_8_skins_and_ring_toggles_mode() {
    use crate::assist::ai_quota::AiQuotaStateSnapshot;
    use crate::config::DesktopSkinPreset;
    use std::collections::HashMap;

    let now = Local.with_ymd_and_hms(2026, 11, 26, 20, 2, 0).single().unwrap();
    let updated = Local.with_ymd_and_hms(2026, 11, 26, 20, 1, 0).single().unwrap();
    let reset = Local.with_ymd_and_hms(2026, 12, 2, 3, 41, 0).single().unwrap();

    let acc_codex = AiAccount {
        id: "acc-codex".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        ..AiAccount::default()
    };
    let acc_claude = AiAccount {
        id: "acc-claude".into(),
        provider: AiProvider::Claude,
        alias: "Claude".into(),
        ..AiAccount::default()
    };
    let acc_kiro = AiAccount {
        id: "acc-kiro".into(),
        provider: AiProvider::Kiro,
        alias: "Kiro".into(),
        ..AiAccount::default()
    };

    let mut statuses = HashMap::new();
    statuses.insert(
        "acc-codex".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Prolite".into(),
            updated_at_ts: updated.timestamp(),
            windows: vec![
                sample_window("5小时", Some(18_000), 92.0, Some(now.timestamp() + 3600)),
                sample_window("7天", Some(604_800), 77.0, Some(reset.timestamp())),
            ],
            wallet: None,
            local_tokens: Some(AiLocalTokenSummary {
                today_tokens: 355_400_000,
                week_tokens: 2_600_000_000,
                ..Default::default()
            }),
        }),
    );
    let quota_snap = AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(updated.timestamp()),
    };

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let tab_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(368.0, 136.0));
    let screen = tab_rect;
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

    for preset in DesktopSkinPreset::ALL {
        let mut settings = Settings {
            desktop_skin: preset,
            paw_reduce_motion: true,
            ..Settings::default()
        };
        settings.ai_quota.enabled = true;
        settings.ai_quota.selected_account_id = "acc-codex".into();
        settings.ai_quota.accounts =
            vec![acc_codex.clone(), acc_claude.clone(), acc_kiro.clone()];

        let mut panel = PawPanelState::default();
        panel.set_ai_quota_snapshot(quota_snap.clone());
        let mut daily = DailyState::default();

        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                set_active_drawer_scale(ctx, 1.0);
                set_desktop_skin(
                    ctx,
                    resolve_effective_desktop_skin(ctx, &settings, 20 * 60, false),
                );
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
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        let mut close_now = false;
                        let mut out = PawFrameOutput::default();
                        panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                    });
            },
        );

        fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    let s = t.galley.text().to_string();
                    let tr = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                    out.push((s, tr));
                }
                egui::epaint::Shape::Vec(children) => {
                    for ch in children {
                        collect_texts(ch, out);
                    }
                }
                _ => {}
            }
        }

        let mut collected = Vec::new();
        for clipped in &output.shapes {
            collect_texts(&clipped.shape, &mut collected);
        }
        let mut texts = Vec::new();
        let mut num_center = None;
        for (s, tr) in collected {
            assert!(
                tab_rect.expand(4.0).contains_rect(tr),
                "skin={preset:?} 下文本 {s:?} 越界: tr={tr:?} tab={tab_rect:?}"
            );
            if s == "77" {
                num_center = Some(tr.center());
            }
            texts.push(s);
        }

        for expected in [
            "Codex",
            "Claude",
            "Kiro",
            "20:01 更新",
            "77",
            "%",
            "可用额度",
            "7 天额度",
            "Prolite",
            "周三 03:41 重置",
            "本机 Token",
            "今日",
            "355.4M",
            "近 7 天",
            "2.6B",
        ] {
            assert!(
                texts.iter().any(|t| t == expected),
                "skin={preset:?} 缺少预期元素 {expected:?}: {texts:?}"
            );
        }

        // 验证点击大圆环中心触发 Remaining / Used 切换
        let ring_pt = num_center.expect("应渲染 77 主数值");
        let mut cmds = Vec::new();
        for events in [
            vec![
                egui::Event::PointerMoved(ring_pt),
                egui::Event::PointerButton {
                    pos: ring_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            vec![egui::Event::PointerButton {
                pos: ring_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, &settings, 20 * 60, false),
                    );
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
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            let mut close_now = false;
                            let mut out = PawFrameOutput::default();
                            panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                            cmds.extend(out.commands);
                        });
                },
            );
        }
        assert!(
            cmds.iter()
                .any(|c| matches!(c, StageCommand::ToggleAiQuotaDisplayMode)),
            "skin={preset:?} 点击主圆环应发出 ToggleAiQuotaDisplayMode: {cmds:?}"
        );
    }
}

#[test]
fn ai_quota_multi_account_stays_within_114pt_body_and_178pt_unified_panel_height() {
    use crate::assist::ai_quota::AiQuotaStateSnapshot;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use std::collections::HashMap;

    let now = Local
        .with_ymd_and_hms(2026, 11, 26, 14, 25, 0)
        .single()
        .unwrap();
    let reset = Local
        .with_ymd_and_hms(2026, 12, 2, 3, 41, 0)
        .single()
        .unwrap();

    let acc_codex = AiAccount {
        id: "acc-codex".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        enabled: true,
        ..AiAccount::default()
    };
    let acc_kiro = AiAccount {
        id: "acc-kiro".into(),
        provider: AiProvider::Kiro,
        alias: "Kiro".into(),
        enabled: true,
        ..AiAccount::default()
    };
    let acc_claude = AiAccount {
        id: "acc-claude".into(),
        provider: AiProvider::Claude,
        alias: "Claude".into(),
        enabled: true,
        ..AiAccount::default()
    };

    let mut statuses = HashMap::new();
    statuses.insert(
        "acc-codex".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Prolite".into(),
            updated_at_ts: now.timestamp(),
            windows: vec![
                sample_window("5小时", Some(18_000), 92.0, Some(now.timestamp() + 3600)),
                sample_window("7天", Some(604_800), 50.0, Some(reset.timestamp())),
            ],
            wallet: None,
            local_tokens: Some(AiLocalTokenSummary {
                today_tokens: 355_400_000,
                week_tokens: 2_600_000_000,
                ..Default::default()
            }),
        }),
    );
    let quota_snap = AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(now.timestamp()),
    };

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});

    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        paw_default_tab: PawTab::AiQuota,
        paw_reduce_motion: true,
        ..Settings::default()
    };
    settings.ai_quota.enabled = true;
    settings.ai_quota.selected_account_id = "acc-codex".into();
    settings.ai_quota.accounts = vec![acc_codex, acc_kiro, acc_claude];

    // 1. 直接实测主体高度 <= 112pt（严格低于 114pt 预算）
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let mut body_h = 0.0_f32;
    let mut daily = DailyState::default();
    let mut panel = PawPanelState::default();
    panel.set_ai_quota_snapshot(quota_snap.clone());
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(348.0, 140.0))),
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
                        let mut close_now = false;
                        let mut out = PawFrameOutput::default();
                        panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                    });
                    body_h = resp.response.rect.height();
                });
        },
    );
    assert!(
        body_h <= 112.0,
        "多账号 AI 额度主体高度应 <= 112pt，实际 {body_h:.2}pt"
    );

    // 2. 经完整 TopFixed 面板渲染实测，含 3 账号切页条后总面板高度仍稳锁 178pt（168 + 10）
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
    panel.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);
    panel.panel_t = 1.0;
    for step in 0..4 {
        let t = 0.1 + step as f64 * 0.05;
        let _ = ctx.run(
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
        &[],
        None,
        None,
        None,
    );
    assert!(
        (actual.y - 178.0).abs() <= 0.6,
        "多账号 AI 额度页总面板高度不得撑破 178pt，实际 {:.2}pt",
        actual.y
    );
}

#[test]
fn provider_logo_mask_cache_bounds_gpu_textures_across_dynamic_tints() {
    use std::collections::HashSet;

    fn collect_mesh_tex_ids(shape: &egui::epaint::Shape, out: &mut HashSet<TextureId>) {
        match shape {
            egui::epaint::Shape::Mesh(mesh) => {
                out.insert(mesh.texture_id);
            }
            egui::epaint::Shape::Vec(children) => {
                for ch in children {
                    collect_mesh_tex_ids(ch, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0));
    let mut expected_ids = HashSet::new();

    // Frame 1: warm both monochrome mask buckets (dark ink + light ink) and multi-color brand logo.
    let out1 = ctx.run(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for i in 0..20u8 {
                let dark_fg = Color32::from_rgb(16 + i * 3, 22 + i * 2, 30 + i * 3);
                let light_fg = Color32::from_rgb(200 + i * 2, 205 + i, 215 + i);
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(20.0, 20.0),
                    14.0,
                    AiProvider::Codex,
                    dark_fg,
                    1.0,
                ));
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(50.0, 20.0),
                    14.0,
                    AiProvider::Codex,
                    light_fg,
                    0.85,
                ));
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(80.0, 20.0),
                    14.0,
                    AiProvider::Kiro,
                    dark_fg,
                    1.0,
                ));
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(110.0, 20.0),
                    14.0,
                    AiProvider::Kiro,
                    light_fg,
                    0.9,
                ));
            }
            let codex_dark = provider_logo_mask_texture(ctx, AiProvider::Codex, 14.0, false)
                .expect("codex dark mask");
            let codex_light = provider_logo_mask_texture(ctx, AiProvider::Codex, 14.0, true)
                .expect("codex light mask");
            let kiro_dark = provider_logo_mask_texture(ctx, AiProvider::Kiro, 14.0, false)
                .expect("kiro brand logo");
            let kiro_light = provider_logo_mask_texture(ctx, AiProvider::Kiro, 14.0, true)
                .expect("kiro brand logo ignores light flag");
            assert_eq!(
                kiro_dark.id(),
                kiro_light.id(),
                "多色品牌标不得按深浅前景色重复创建纹理"
            );
            expected_ids.insert(codex_dark.id());
            expected_ids.insert(codex_light.id());
            expected_ids.insert(kiro_dark.id());
        },
    );
    let mut frame1_ids = HashSet::new();
    for cs in &out1.shapes {
        collect_mesh_tex_ids(&cs.shape, &mut frame1_ids);
    }
    assert_eq!(
        frame1_ids, expected_ids,
        "单色双桶 + 多色单桶最多复用 3 张纹理，实得 {frame1_ids:?}"
    );

    // Frame 2: 30 brand-new animated RGB tints must allocate ZERO additional GPU textures.
    let out2 = ctx.run(
        egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for i in 0..30u8 {
                let anim_dark = Color32::from_rgb(5 + i * 2, 40 + i * 2, 80 + i);
                let anim_light = Color32::from_rgb(170 + i * 2, 185 + i * 2, 200 + i);
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(20.0, 60.0),
                    14.0,
                    AiProvider::Codex,
                    anim_dark,
                    0.75,
                ));
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(50.0, 60.0),
                    14.0,
                    AiProvider::Codex,
                    anim_light,
                    0.65,
                ));
                assert!(paint_pixel_snapped_logo_tinted(
                    &painter,
                    ctx,
                    Pos2::new(80.0, 60.0),
                    14.0,
                    AiProvider::Kiro,
                    anim_light,
                    0.95,
                ));
            }
        },
    );
    let new_logo_uploads = out2
        .textures_delta
        .set
        .iter()
        .filter(|(id, _)| *id != TextureId::Managed(0))
        .count();
    assert_eq!(
        new_logo_uploads, 0,
        "动态切色/动画帧不得触发任何额外 GPU 纹理上传"
    );
    let mut frame2_ids = HashSet::new();
    for cs in &out2.shapes {
        collect_mesh_tex_ids(&cs.shape, &mut frame2_ids);
    }
    assert_eq!(frame2_ids, expected_ids);
}

#[test]
fn allocate_tab_widths_preserves_short_tabs_and_shares_remaining_budget() {
    // 预算充裕时，所有页签拿到 100% 自然宽度（Antigravity CLI 绝不被均分截断）
    let ample = allocate_tab_widths(&[46.0, 34.0, 96.0], 240.0, 36.0);
    assert_eq!(ample, vec![46.0, 34.0, 96.0]);

    // 预算紧张时，短页签保持完整，长页签平分全部剩余空间
    let tight = allocate_tab_widths(&[46.0, 34.0, 96.0, 86.0], 220.0, 36.0);
    assert_eq!(tight[0], 46.0);
    assert_eq!(tight[1], 34.0);
    assert!((tight[2] - 70.0).abs() < 0.01);
    assert!((tight[3] - 70.0).abs() < 0.01);
    assert!((tight.iter().sum::<f32>() - 220.0).abs() < 0.01);
}

#[test]
fn antigravity_four_window_layout_shows_gemini_weekly_and_full_names_without_truncation() {
    use crate::assist::ai_quota::{AiQuotaStateSnapshot, AiWalletSummary};
    use std::collections::HashMap;

    let now = Local
        .with_ymd_and_hms(2026, 11, 30, 12, 27, 0)
        .single()
        .unwrap();
    let updated = Local
        .with_ymd_and_hms(2026, 11, 30, 12, 25, 0)
        .single()
        .unwrap();
    let reset_cg = Local
        .with_ymd_and_hms(2026, 12, 2, 16, 32, 0)
        .single()
        .unwrap();
    let reset_gem_w = Local
        .with_ymd_and_hms(2026, 12, 3, 15, 1, 0)
        .single()
        .unwrap();
    let reset_gem_5h = Local
        .with_ymd_and_hms(2026, 11, 30, 16, 36, 0)
        .single()
        .unwrap();

    let acc_codex = AiAccount {
        id: "local-codex".into(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        enabled: true,
        ..AiAccount::default()
    };
    let acc_kiro = AiAccount {
        id: "local-kiro".into(),
        provider: AiProvider::Kiro,
        alias: "Kiro".into(),
        enabled: true,
        ..AiAccount::default()
    };
    let acc_agy = AiAccount {
        id: "local-antigravity".into(),
        provider: AiProvider::Antigravity,
        alias: "Antigravity CLI".into(),
        enabled: true,
        ..AiAccount::default()
    };

    let snap = AiAccountSnapshot {
        plan: "CLI".into(),
        updated_at_ts: updated.timestamp(),
        windows: vec![
            sample_window(
                "Claude/GPT 本周",
                Some(604_800),
                5.52,
                Some(reset_cg.timestamp()),
            ),
            sample_window(
                "Gemini 本周",
                Some(604_800),
                60.37,
                Some(reset_gem_w.timestamp()),
            ),
            sample_window(
                "Gemini 5 小时",
                Some(18_000),
                96.09,
                Some(reset_gem_5h.timestamp()),
            ),
            sample_window("Claude/GPT 5 小时", Some(18_000), 100.0, None),
        ],
        wallet: Some(AiWalletSummary {
            currency_symbol: "✦".into(),
            remaining: 0.0,
            granted: None,
            topped_up: None,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    };

    // 1. 数据模型：左环为 Claude/GPT 本周，右栏「窗口明细」包含其余 3 个窗口且 Gemini 本周排首位
    let primary = select_primary_window(&snap.windows).expect("primary window");
    assert_eq!(primary.label, "Claude/GPT 本周");
    assert_eq!(format_primary_window_title(primary), "Claude/GPT 本周");

    let detail = build_right_detail_model(&acc_agy, &snap, AiDisplayMode::Remaining);
    assert_eq!(detail.title, "窗口明细");
    let labels: Vec<&str> = detail.rows.iter().map(|r| r.label.as_str()).collect();
    let vals: Vec<&str> = detail.rows.iter().map(|r| r.value.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Gemini 本周", "Gemini 5 小时", "Claude/GPT 5 小时"]
    );
    assert_eq!(vals, vec!["60%", "96%", "100%"]);

    // 2. 真实无头渲染校验：348pt 紧致宽与 368pt 常规宽下均无任何名称截断、越界或行重叠
    let mut statuses = HashMap::new();
    statuses.insert("local-antigravity".to_string(), AiAccountStatus::Live(snap));
    let quota_snap = AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(updated.timestamp()),
    };

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    settings.ai_quota.enabled = true;
    settings.ai_quota.selected_account_id = "local-antigravity".into();
    settings.ai_quota.accounts = vec![acc_codex, acc_kiro, acc_agy];
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                let s = t.galley.text().to_string();
                let tr = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                out.push((s, tr));
            }
            egui::epaint::Shape::Vec(children) => {
                for ch in children {
                    collect_texts(ch, out);
                }
            }
            _ => {}
        }
    }

    for width in [348.0_f32, 368.0_f32] {
        let tab_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 136.0));
        let mut panel = PawPanelState::default();
        panel.set_ai_quota_snapshot(quota_snap.clone());
        let mut daily = DailyState::default();
        let mut run_frame =
            |events: Vec<egui::Event>| -> (f32, Vec<(String, Rect)>, Vec<StageCommand>) {
                let mut body_h = 0.0_f32;
                let mut cmds = Vec::new();
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(tab_rect),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        set_active_drawer_scale(ctx, 1.0);
                        set_desktop_skin(
                            ctx,
                            resolve_effective_desktop_skin(ctx, &settings, 12 * 60 + 27, false),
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
                                    let mut close_now = false;
                                    let mut out = PawFrameOutput::default();
                                    panel.render_tab_ai_quota(
                                        ui,
                                        &body,
                                        &mut close_now,
                                        &mut out,
                                    );
                                    cmds.extend(out.commands);
                                });
                                body_h = resp.response.rect.height();
                            });
                    },
                );
                let mut collected = Vec::new();
                for clipped in &output.shapes {
                    collect_texts(&clipped.shape, &mut collected);
                }
                (body_h, collected, cmds)
            };

        let (body_h, collected, _) = run_frame(Vec::new());
        assert!(
            body_h <= 112.0,
            "width={width} 时 4 窗口 Antigravity 页主体高度应 <= 112pt，实际 {body_h:.2}pt"
        );

        for (txt, tr) in &collected {
            assert!(
                tab_rect.expand(4.0).contains_rect(*tr),
                "width={width} 下文本 {txt:?} 越界: tr={tr:?} tab={tab_rect:?}"
            );
            assert!(
                !txt.contains('…') && !txt.contains("..."),
                "width={width} 下文本 {txt:?} 不应被省略号截断: {collected:?}"
            );
        }
        let texts: Vec<&str> = collected.iter().map(|(s, _)| s.as_str()).collect();
        for expected in [
            "Codex",
            "Kiro",
            "Antigravity CLI",
            "12:25 更新",
            "6",
            "%",
            "可用额度",
            "Claude/GPT 本周",
            "周三 16:32 重置",
            "Claude/GPT",
            "Gemini",
            "窗口明细",
            "Gemini 本周",
            "60%",
            "Gemini 5 小时",
            "96%",
            "Claude/GPT 5 小时",
            "100%",
        ] {
            assert!(
                texts.contains(&expected),
                "width={width} 缺少完整元素 {expected:?}: {texts:?}"
            );
        }

        // 校验右栏 3 行在垂直方向严格递增、无重叠
        let find_rect = |items: &[(String, Rect)], needle: &str| {
            items
                .iter()
                .find(|(s, _)| s == needle)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("width={width} 未找到 {needle:?}"))
        };
        let r_gw = find_rect(&collected, "Gemini 本周");
        let r_g5 = find_rect(&collected, "Gemini 5 小时");
        let r_c5 = find_rect(&collected, "Claude/GPT 5 小时");
        assert!(
            r_gw.bottom() <= r_g5.top() + 0.5 && r_g5.bottom() <= r_c5.top() + 0.5,
            "width={width} 右栏 3 行发生垂直重叠: gw={r_gw:?}, g5={r_g5:?}, c5={r_c5:?}"
        );

        // 3. 点击左栏「Gemini」切换胶囊 -> 左环切换为 Gemini 本周（60% + 周四 15:01 重置），右栏换入 Claude/GPT 本周（6%）
        let gemini_chip_pt = find_rect(&collected, "Gemini").center();
        let _ = run_frame(vec![
            egui::Event::PointerMoved(gemini_chip_pt),
            egui::Event::PointerButton {
                pos: gemini_chip_pt,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let (_, _, release_cmds) = run_frame(vec![egui::Event::PointerButton {
            pos: gemini_chip_pt,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(
            release_cmds.iter().any(|c| matches!(
                c,
                StageCommand::SelectAiQuotaWindow { account_id, window_label }
                    if account_id == "local-antigravity" && window_label == "Gemini 本周"
            )),
            "width={width} 点击左栏 Gemini 胶囊应发出持久化命令 SelectAiQuotaWindow: {release_cmds:?}"
        );
        let (_, after_gemini, _) = run_frame(Vec::new());
        let after_gemini_texts: Vec<&str> =
            after_gemini.iter().map(|(s, _)| s.as_str()).collect();
        for expected in [
            "60",
            "Gemini 本周",
            "周四 15:01 重置",
            "CLI",
            "Claude/GPT 本周",
            "6%",
            "Gemini 5 小时",
            "96%",
            "Claude/GPT 5 小时",
            "100%",
        ] {
            assert!(
                after_gemini_texts.contains(&expected),
                "width={width} 点击左栏 Gemini 后缺少 {expected:?}: {after_gemini_texts:?}"
            );
        }

        // 4. 点击右栏「Gemini 5 小时」行 -> 左环切换为 96% + 今日 16:36 重置，右栏保留两项周额度
        let g5_pt = find_rect(&after_gemini, "Gemini 5 小时").center();
        let _ = run_frame(vec![
            egui::Event::PointerMoved(g5_pt),
            egui::Event::PointerButton {
                pos: g5_pt,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let _ = run_frame(vec![egui::Event::PointerButton {
            pos: g5_pt,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let (_, after_g5, _) = run_frame(Vec::new());
        let after_g5_texts: Vec<&str> = after_g5.iter().map(|(s, _)| s.as_str()).collect();
        for expected in [
            "96",
            "Gemini 5 小时",
            "今日 16:36 重置",
            "Claude/GPT 本周",
            "6%",
            "Gemini 本周",
            "60%",
        ] {
            assert!(
                after_g5_texts.contains(&expected),
                "width={width} 点击右栏 Gemini 5 小时后缺少 {expected:?}: {after_g5_texts:?}"
            );
        }
    }
}
