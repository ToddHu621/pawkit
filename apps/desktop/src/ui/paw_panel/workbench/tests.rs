use super::*;
use super::super::tab_helpers::galley_baseline_y;

#[test]
fn header_settings_route_to_the_current_function() {
    use SettingsSection::*;
    let destinations = [
        Lyrics, Todos, Hydration, FocusTimer, Sedentary, Weather,
        Calendar, Shelf, Clipboard, Mail, AiQuota, PetCare, Wireless, StockWatch, PerfMonitor,
        Plugins,
    ];
    assert_eq!(PawTab::ALL.len(), destinations.len());
    for (tab, destination) in PawTab::ALL.into_iter().zip(destinations) {
        assert!(matches!(
            workbench_settings_command(tab, None, false),
            StageCommand::OpenSettingsSection(section) if section == destination
        ));
    }
    assert!(matches!(
        workbench_settings_command(PawTab::Weather, None, true),
        StageCommand::OpenSettingsSection(ReminderRouting)
    ));
    assert!(matches!(
        workbench_settings_command(PawTab::Music, Some("hello-status"), false),
        StageCommand::OpenPluginSettings(plugin) if plugin == "hello-status"
    ));
}

#[test]
fn expanded_headers_align_date_and_time_on_one_baseline() {
    use chrono::TimeZone;
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        weather_enabled: true,
        calendar_enabled: true,
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 25, 22, 3, 0).unwrap();
    let mut panel = PawPanelState::default();
    let mut reference = None;
    for tab in PawTab::ALL {
        panel.active_tab = tab;
        let out = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let mut body = PawPanelBodyData {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &service,
                    recent_otps: &[],
                    media: Some(&media),
                    lyrics: None,
                    calendar: None,
                    bag: &bag,
                    unreads_count: 1,
                };
                panel.render_workbench_header(
                    ui, &PawTab::ALL, &mut body, &style, true, false,
                    &mut false, &mut PawFrameOutput::default(),
                );
            });
        });
        let text = |value: &str| out.shapes.iter().find_map(|entry| match &entry.shape {
            egui::Shape::Text(text) if text.galley.text() == value => Some(text),
            _ => None,
        }).unwrap_or_else(|| panic!("{tab:?} 缺少顶栏文字 {value}"));
        let date = text("11月25日 周三");
        let time = text("22:03");
        let baseline_y = |text: &egui::epaint::TextShape|
            text.pos.y + galley_baseline_y(&text.galley);
        assert!((baseline_y(date) - baseline_y(time)).abs() < 0.01, "{tab:?}");
        let positions = (date.pos, time.pos);
        assert_eq!(*reference.get_or_insert(positions), positions, "{tab:?}");
        if tab == PawTab::Todo {
            assert_eq!(text("待办清单").galley.job.sections.len(), 1);
        }
        if tab == PawTab::Calendar {
            let title = text("日程");
            let add = text("＋ 新增");
            assert!(add.pos.x > title.pos.x && add.pos.x < date.pos.x);
        }
    }
}

#[test]
fn visual_pages_keep_health_and_storage_tabs_independent() {
    let pages = build_visual_pages(&PawTab::ALL, None, PawTab::Music);
    assert_eq!(
        pages.iter().map(|page| page.representative).collect::<Vec<_>>(),
        PawTab::ALL,
    );

    for (first, second) in [
        (PawTab::Water, PawTab::Sedentary),
        (PawTab::Shelf, PawTab::Clipboard),
    ] {
        let enabled = [first, PawTab::Music];
        let pages = build_visual_pages(&enabled, Some(second), second);
        assert_eq!(pages.len(), 3);
        assert!(pages[0].contains(first) && !pages[0].contains(second));
        assert!(pages[2].contains(second));
        assert_eq!(step_visual_page(&enabled, Some(second), second, true), first);
        assert_eq!(step_visual_page(&enabled, Some(second), first, false), second);
        assert_eq!(visual_pages_for(&enabled, Some(first), first), enabled);
    }
}

#[test]
fn workbench_stepping_cycles_across_builtin_tabs_and_plugin_panels() {
    let mut state = PawPanelState {
        active_tab: PawTab::Music,
        ..Default::default()
    };
    let enabled = [PawTab::Music, PawTab::Todo];
    state.set_plugin_panels(
        vec![
            pawkit_core::PluginPanelSnapshot {
                plugin_id: "alpha".into(),
                name: "阿尔法".into(),
                tree: pawkit_core::WidgetTree::default(),
                status_text: "就绪".into(),
            },
            pawkit_core::PluginPanelSnapshot {
                plugin_id: "beta".into(),
                name: "贝塔".into(),
                tree: pawkit_core::WidgetTree::default(),
                status_text: "就绪".into(),
            },
        ],
        Vec::new(),
    );

    let mut out = PawFrameOutput::default();
    // Music -> Todo -> alpha -> beta -> Music
    state.step_workbench_page(&enabled, true, &mut out);
    assert_eq!(state.active_tab, PawTab::Todo);
    assert_eq!(state.active_plugin_id, None);

    state.step_workbench_page(&enabled, true, &mut out);
    assert_eq!(state.active_plugin_id.as_deref(), Some("alpha"));

    state.step_workbench_page(&enabled, true, &mut out);
    assert_eq!(state.active_plugin_id.as_deref(), Some("beta"));

    state.step_workbench_page(&enabled, true, &mut out);
    assert_eq!(state.active_tab, PawTab::Music);
    assert_eq!(state.active_plugin_id, None);

    // Music -> backward -> beta
    state.step_workbench_page(&enabled, false, &mut out);
    assert_eq!(state.active_plugin_id.as_deref(), Some("beta"));

    // Selecting active_tab clears active_plugin_id even when active_tab matches
    state.select_workbench_tab(PawTab::Music, &mut out);
    assert_eq!(state.active_tab, PawTab::Music);
    assert_eq!(state.active_plugin_id, None);
}

#[test]
fn calendar_composer_and_weather_solar_headers_match_subpage_chrome() {
    use chrono::TimeZone;
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        weather_enabled: true,
        calendar_enabled: true,
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 26, 20, 15, 0).unwrap();
    let mut panel = PawPanelState::default();

    let render_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let has_text = |out: &egui::FullOutput, label: &str| {
        out.shapes.iter().any(|entry| {
            matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == label)
        })
    };

    // 1. Calendar full-page composer header
    panel.active_tab = PawTab::Calendar;
    panel.calendar_composer_open = true;
    let cal_out = render_hdr(&mut panel, &mut daily);
    assert!(has_text(&cal_out, "新建日程"));
    assert!(has_text(&cal_out, "仅保存在本机"));
    assert!(!has_text(&cal_out, "＋ 新增"));
    assert!(!has_text(&cal_out, "收起"));

    // 2. Weather solar subpage header back pill
    panel.active_tab = PawTab::Weather;
    panel.weather_solar_open = true;
    let weather_out = render_hdr(&mut panel, &mut daily);
    assert!(has_text(&weather_out, "日出日落"));
    assert!(has_text(&weather_out, "← 返回"));

    // 3. Top-left paw orb in expanded header must not paint an extra outer colored halo ring at rest
    let orb_r = 17.0 * (19.5 / 40.0);
    let has_extra_outer_ring = weather_out.shapes.iter().any(|entry| {
        matches!(
            &entry.shape,
            egui::Shape::Circle(circle)
                if circle.center.x < 30.0
                    && circle.stroke.width > 0.5
                    && circle.fill == Color32::TRANSPARENT
                    && circle.radius > orb_r + 0.6
        )
    });
    assert!(
        !has_extra_outer_ring,
        "展开态顶栏左上角百宝袋静止时不得绘制额外外圈描边"
    );
}

#[test]
fn dock_idle_icon_ink_stays_crisp_across_all_skins_including_frosted_backdrops() {
    use crate::config::DesktopSkinPreset;
    use crate::ui::theme::{wcag_contrast, DesktopSkinPalette};

    for preset in DesktopSkinPreset::ALL {
        for (minute, sys_dark) in [(10 * 60, false), (22 * 60, true)] {
            let skin = DesktopSkinPalette::resolve(preset, minute, sys_dark);
            let idle = dock_idle_icon_ink(&skin);
            assert!(
                wcag_contrast(idle, skin.surface) >= 4.5,
                "{preset:?} 底部 Dock 未选中图标在主底面上对比度不足: {idle:?} over {:?}",
                skin.surface
            );
            if skin.uses_backdrop_blur {
                let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.55, 0.92);
                if skin.is_dark {
                    let worst_bright =
                        mix_rgb(Color32::WHITE, skin.surface, (alpha * 0.90).min(0.76));
                    assert!(
                        wcag_contrast(idle, worst_bright) >= 3.8,
                        "{preset:?} 深色毛玻璃叠白底时底部 Dock 图标对比度不足: {idle:?} over {worst_bright:?}"
                    );
                } else {
                    let worst_dark = mix_rgb(Color32::BLACK, skin.surface, alpha);
                    assert!(
                        wcag_contrast(idle, worst_dark) >= 4.5,
                        "{preset:?} 浅色毛玻璃叠黑底时底部 Dock 图标对比度不足: {idle:?} over {worst_dark:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn ios26_liquid_glass_dock_lens_glides_and_settles_to_zero_cpu() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    crate::ui::theme::set_desktop_skin(&ctx, DesktopSkinPalette::liquid_glass());
    let pages = build_visual_pages(&PawTab::CORE_PRESET, None, PawTab::Music);
    let mut panel = PawPanelState {
        active_tab: PawTab::Music,
        ..Default::default()
    };
    let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 180.0));

    let run_dock = |panel: &mut PawPanelState| -> PawFrameOutput {
        let mut out = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(panel_rect),
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = panel.render_workbench_pager_chrome(
                            ui,
                            panel_rect,
                            36.0,
                            &PawTab::CORE_PRESET,
                            &pages,
                            None,
                            true,
                            false,
                            1.0,
                            &mut out,
                        );
                    });
            },
        );
        out
    };

    // 首帧初始化在 Music，随后切至 Focus 触发弹簧滑动与速度拉伸
    let _ = run_dock(&mut panel);
    panel.active_tab = PawTab::Focus;
    let first_glide = run_dock(&mut panel);
    assert!(first_glide.animating, "液态玻璃底部透镜切页时应触发弹簧平滑滑动");

    let mut settled = false;
    for _ in 0..160 {
        let o = run_dock(&mut panel);
        if !o.animating {
            settled = true;
            break;
        }
    }
    assert!(settled, "液态玻璃底部透镜落定后必须收敛至静止 0% CPU");
}

#[test]
fn dock_omits_active_indicator_dot_and_stock_detail_header_omits_back_pill() {
    use crate::assist::stock_watch::{Market, SecurityId};
    use crate::config::DesktopSkinPreset;
    use chrono::TimeZone;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let pages = build_visual_pages(&PawTab::CORE_PRESET, None, PawTab::Music);
    let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 180.0));
    // dock_cy = bottom - 13.5, cell_rect.bottom = bottom - 4.0; removed dot lived at bottom - 5.6..5.7
    let dock_bottom_band = Rect::from_min_max(
        Pos2::new(0.0, panel_rect.bottom() - 6.8),
        Pos2::new(panel_rect.right(), panel_rect.bottom()),
    );

    for preset in [DesktopSkinPreset::LiquidGlass, DesktopSkinPreset::WarmPorcelain, DesktopSkinPreset::ClassicBlack] {
        let skin = DesktopSkinPalette::resolve(preset, 600, false);
        crate::ui::theme::set_desktop_skin(&ctx, skin);
        let mut panel = PawPanelState {
            active_tab: PawTab::Music,
            ..Default::default()
        };
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(panel_rect),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = panel.render_workbench_pager_chrome(
                            ui,
                            panel_rect,
                            36.0,
                            &PawTab::CORE_PRESET,
                            &pages,
                            None,
                            true,
                            true,
                            1.0,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        );
        let has_active_dot = full.shapes.iter().any(|entry| {
            matches!(
                &entry.shape,
                egui::Shape::Circle(c)
                    if c.fill == skin.caramel
                        && c.radius <= 2.2
                        && dock_bottom_band.contains(c.center)
            )
        });
        assert!(
            !has_active_dot,
            "{preset:?} 底部 Dock 选中图标下方不得绘制圆形指示点"
        );
    }

    // Verify StockSubview::Detail omits "← 返回" in workbench header, while Add keeps it
    let mut settings = Settings {
        paw_reduce_motion: true,
        ..Default::default()
    };
    settings.stock_watch.enabled = true;
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 26, 14, 30, 0).unwrap();
    let mut panel = PawPanelState {
        active_tab: PawTab::Stock,
        ..Default::default()
    };

    let render_stock_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let has_text = |out: &egui::FullOutput, label: &str| {
        out.shapes.iter().any(|entry| {
            matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == label)
        })
    };

    panel.stock_state.subview =
        stock_tab::StockSubview::Detail(SecurityId::new(Market::Sz, "300308"));
    let detail_hdr = render_stock_hdr(&mut panel, &mut daily);
    assert!(has_text(&detail_hdr, "个股详情"));
    assert!(
        !has_text(&detail_hdr, "← 返回"),
        "个股详情页顶栏右上角不得再绘制「← 返回」胶囊"
    );

    panel.stock_state.subview = stock_tab::StockSubview::Add;
    let add_hdr = render_stock_hdr(&mut panel, &mut daily);
    assert!(has_text(&add_hdr, "添加自选"));
    assert!(
        has_text(&add_hdr, "← 返回"),
        "添加自选子页仍需保留顶栏返回入口"
    );
}

#[test]
fn renamed_headers_stock_status_pill_and_dock_mist_blue_highlight_render_cleanly() {
    use crate::assist::stock_watch::{StockStateSnapshot, TradingSession};
    use crate::config::DesktopSkinPreset;
    use chrono::TimeZone;
    use std::sync::Arc;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings {
        paw_reduce_motion: true,
        weather_enabled: true,
        ..Default::default()
    };
    settings.stock_watch.enabled = true;
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 20, 54, 0).unwrap();
    let mut panel = PawPanelState::default();

    let render_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter().find_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        })
    };

    // 1. Verify all 4 renamed titles
    for (tab, expected, legacy) in [
        (PawTab::Focus, "专注", "番茄专注"),
        (PawTab::Weather, "天气", "当地天气"),
        (PawTab::Mail, "邮箱", "守护邮箱"),
        (PawTab::Stock, "今日行情", "股市行情"),
    ] {
        panel.active_tab = tab;
        panel.weather_solar_open = false;
        panel.stock_state.subview = stock_tab::StockSubview::Home;
        let out = render_hdr(&mut panel, &mut daily);
        assert!(
            find_text_rect(&out, expected).is_some(),
            "{tab:?} 顶栏应渲染重命名后的标题「{expected}」"
        );
        assert!(
            find_text_rect(&out, legacy).is_none(),
            "{tab:?} 顶栏不得残留旧标题「{legacy}」"
        );
    }

    // 2. Verify header market status pill ("休市" / "交易中" / "连接异常") renders cleanly without colliding with date
    panel.active_tab = PawTab::Stock;
    panel.stock_state.subview = stock_tab::StockSubview::Home;

    panel.stock_snapshot = None;
    let closed_out = render_hdr(&mut panel, &mut daily);
    let title_r = find_text_rect(&closed_out, "今日行情").expect("应渲染「今日行情」");
    let closed_r = find_text_rect(&closed_out, "休市").expect("休市态应渲染「休市」状态徽章");
    let date_r = find_text_rect(&closed_out, "11月28日 周六").expect("应渲染日期");
    assert!(
        closed_r.left() > title_r.right() && closed_r.right() < date_r.left(),
        "「休市」状态徽章应位于标题与日期之间且零重叠: title={title_r:?} pill={closed_r:?} date={date_r:?}"
    );

    panel.stock_snapshot = Some(Arc::new(StockStateSnapshot {
        session: TradingSession::Morning,
        ..Default::default()
    }));
    let live_out = render_hdr(&mut panel, &mut daily);
    let live_r = find_text_rect(&live_out, "交易中").expect("盘中态应渲染「交易中」状态徽章");
    let live_date_r = find_text_rect(&live_out, "11月28日 周六").expect("应渲染日期");
    assert!(
        live_r.left() > title_r.right() && live_r.right() < live_date_r.left(),
        "「交易中」状态徽章不得与标题或日期重叠: pill={live_r:?} date={live_date_r:?}"
    );

    panel.stock_snapshot = Some(Arc::new(StockStateSnapshot {
        session: TradingSession::Morning,
        last_error: Some("timeout".into()),
        ..Default::default()
    }));
    let err_out = render_hdr(&mut panel, &mut daily);
    let err_r = find_text_rect(&err_out, "连接异常").expect("异常态应渲染「连接异常」告警徽章");
    let err_date_r = find_text_rect(&err_out, "11月28日 周六").expect("应渲染日期");
    assert!(
        err_r.left() > title_r.right() && err_r.right() < err_date_r.left(),
        "「连接异常」告警徽章不得与标题或日期重叠: pill={err_r:?} date={err_date_r:?}"
    );

    // 3. Verify active Dock cell renders a distinct mist-blue highlight pill on both light & dark skins
    //    with fully opaque >= 1px border (zero corner-seam white-halo artifacts).
    let pages = build_visual_pages(&PawTab::ALL, None, PawTab::Stock);
    let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(419.0, 180.0));
    for preset in [
        DesktopSkinPreset::WarmPorcelain,
        DesktopSkinPreset::MistMica,
        DesktopSkinPreset::SakuraMist,
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::FluidCloud,
    ] {
        let skin = DesktopSkinPalette::resolve(preset, 600, false);
        crate::ui::theme::set_desktop_skin(&ctx, skin);
        let (expected_bg, expected_border, _) = dock_active_pill_style(&skin);
        assert_eq!(
            expected_bg.a(),
            255,
            "{preset:?} 非液态玻璃激活态 Dock 底色必须完全不透明以杜绝深色磨砂过曝发白"
        );
        assert_eq!(expected_border.a(), 255, "{preset:?} 激活态 Dock 描边必须完全不透明");
        assert_ne!(
            expected_bg, skin.surface,
            "{preset:?} 激活态 Dock 高亮底色必须明显区别于面板底色"
        );
        if !skin.is_dark {
            assert_eq!(expected_bg, Color32::from_rgb(228, 240, 250));
            assert_ne!(expected_bg, skin.selected_pill);
        }

        let mut dock_panel = PawPanelState {
            active_tab: PawTab::Stock,
            ..Default::default()
        };
        let dock_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(panel_rect),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = dock_panel.render_workbench_pager_chrome(
                            ui,
                            panel_rect,
                            36.0,
                            &PawTab::ALL,
                            &pages,
                            None,
                            true,
                            true,
                            1.0,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        );
        let mut flat = Vec::new();
        for entry in &dock_out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        let has_bg = flat.iter().any(|shape| {
            matches!(
                shape,
                egui::Shape::Rect(r)
                    if r.fill == expected_bg
                        && r.rect.height() >= 18.0
                        && r.rect.height() <= 21.0
                        && r.rect.center().y > panel_rect.bottom() - 22.0
            )
        });
        let has_opaque_border = flat.iter().any(|shape| {
            matches!(
                shape,
                egui::Shape::Rect(r)
                    if r.stroke.width >= 0.99
                        && r.stroke.color == expected_border
                        && r.stroke.color.a() == 255
                        && r.rect.height() >= 18.0
                        && r.rect.height() <= 21.0
                        && r.rect.center().y > panel_rect.bottom() - 22.0
            )
        });
        assert!(has_bg, "{preset:?} 底部 Dock 当前激活项应绘制雾蓝高亮底色");
        assert!(
            has_opaque_border,
            "{preset:?} 底部 Dock 当前激活项应绘制 >=1px 完全不透明雾蓝内描边"
        );
    }
}

#[test]
fn todo_header_renders_progress_beside_title_only_when_tasks_exist() {
    use crate::config::TodoItem;
    use chrono::TimeZone;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    // 2026-11-28 is Saturday (weekday bit 5)
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 21, 43, 0).unwrap();
    let today_str = now.date_naive().to_string();
    let mut panel = PawPanelState {
        active_tab: PawTab::Todo,
        ..Default::default()
    };

    let render_todo_hdr = |panel: &mut PawPanelState, daily: &mut DailyState| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter().find_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        })
    };
    let has_prefix = |out: &egui::FullOutput, prefix: &str| -> bool {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter().any(|shape| match shape {
            egui::Shape::Text(text) => text.galley.text().starts_with(prefix),
            _ => false,
        })
    };

    // 0 tasks -> omit progress text beside "待办清单"
    let mut empty_daily = DailyState::default();
    let empty_out = render_todo_hdr(&mut panel, &mut empty_daily);
    assert!(find_text_rect(&empty_out, "待办清单").is_some());
    assert!(
        !has_prefix(&empty_out, "已完成"),
        "今日无待办任务时，顶栏「待办清单」右侧不得显示进度文本"
    );

    // 3 tasks scheduled today (1 done) + 1 weekday-only task (not scheduled on Saturday)
    let mut daily = DailyState::default();
    let mut t1 = TodoItem::new("写周报".into(), 0);
    t1.toggle(&today_str);
    let t2 = TodoItem::new("买猫粮".into(), 0);
    let t3 = TodoItem::new("每日喝水打卡".into(), 0b0111_1111);
    let t_weekday_only = TodoItem::new("周一例会".into(), 0b0000_0001);
    daily.todos = vec![t1, t2, t3, t_weekday_only];

    let active_out = render_todo_hdr(&mut panel, &mut daily);
    let title_r = find_text_rect(&active_out, "待办清单").expect("应渲染「待办清单」");
    let prog_r = find_text_rect(&active_out, "已完成 1/3")
        .expect("3 项待办完成 1 项时应在标题右侧渲染「已完成 1/3」");
    let date_r = find_text_rect(&active_out, "11月28日 周六").expect("应渲染日期");
    assert!(
        prog_r.left() > title_r.right() && prog_r.right() < date_r.left(),
        "「已完成 1/3」应位于「待办清单」与日期之间且零重叠: title={title_r:?} prog={prog_r:?} date={date_r:?}"
    );
}

#[test]
fn ai_workbench_header_keeps_14_tabs_hides_pill_when_disabled_and_switches_subtab_when_enabled() {
    use chrono::TimeZone;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    assert_eq!(PawTab::ALL.len(), 16, "AI 会话合并入 AI 页签，加上性能监控与百宝袋小工具箱共维持 16 项");

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local.with_ymd_and_hms(2026, 11, 28, 21, 45, 0).unwrap();
    let bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let mut daily = DailyState::default();

    let render_ai_hdr = |panel: &mut PawPanelState,
                         settings: &Settings,
                         daily: &mut DailyState,
                         events: Vec<egui::Event>| {
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let find_text_rect = |out: &egui::FullOutput, label: &str| -> Option<Rect> {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter().find_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.visual_bounding_rect())
            }
            _ => None,
        })
    };

    // 1. Default disabled state -> title stays "AI 额度", no "会话" pill, effective subtab = Quota
    let mut settings = Settings {
        paw_reduce_motion: true,
        ..Default::default()
    };
    let mut panel = PawPanelState {
        active_tab: PawTab::AiQuota,
        ..Default::default()
    };
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
    let out_off = render_ai_hdr(&mut panel, &settings, &mut daily, vec![]);
    assert!(find_text_rect(&out_off, "AI 额度").is_some());
    assert!(find_text_rect(&out_off, "会话").is_none());

    // 2. Enabled ai-sessions with ai-quota disabled -> auto-selects Sessions, shows "AI" + "会话" | "额度"
    settings.ai_sessions.enabled = true;
    settings.ai_quota.enabled = false;
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);
    let out_on = render_ai_hdr(&mut panel, &settings, &mut daily, vec![]);
    let title_r = find_text_rect(&out_on, "AI").expect("启用 AI 会话时顶栏标题应为「AI」");
    let sess_r = find_text_rect(&out_on, "会话").expect("应渲染「会话」分段");
    let quota_r = find_text_rect(&out_on, "额度").expect("应渲染「额度」分段");
    assert!(
        sess_r.left() > title_r.right() && quota_r.left() > sess_r.right(),
        "「会话 | 额度」分段胶囊应位于标题「AI」右侧且不重叠"
    );

    // 3. Clicking "额度" persists user choice
    let click_pos = quota_r.center();
    for pressed in [true, false] {
        let _ = render_ai_hdr(
            &mut panel,
            &settings,
            &mut daily,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(panel.ai_subtab, AiSubTab::Quota);
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
}

#[test]
fn effective_ai_subtab_defaults_to_sessions_when_zero_quota_accounts_and_respects_manual_choice() {
    let mut settings = Settings::default();
    crate::app::plugins::set_plugin_enabled_in_settings(&mut settings, "ai-sessions", true);
    crate::app::plugins::set_plugin_enabled_in_settings(&mut settings, "ai-quota", true);
    assert!(settings.ai_quota.accounts.is_empty());

    let mut panel = PawPanelState::default();
    // Zero quota accounts + active AI Sessions -> defaults directly to Sessions
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);

    // Once quota has at least one account and user hasn't chosen, respects panel.ai_subtab (default Quota)
    settings
        .ai_quota
        .accounts
        .push(crate::assist::ai_quota::AiAccount::default());
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);

    // If user explicitly chooses Quota even with 0 accounts, honor user choice
    settings.ai_quota.accounts.clear();
    panel.ai_subtab = AiSubTab::Quota;
    panel.ai_subtab_user_chosen = true;
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Quota);
}

#[test]
fn toolbox_headers_render_single_contextual_action_and_keep_clock_centered() {
    use crate::assist::toolbox_data::{AnniversaryKind, ToolboxTool};
    use chrono::TimeZone;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        ..Default::default()
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::Water,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: vec![PawBagPendingItem {
            key: "water".into(),
            icon: PawBagIcon::Water,
            title: "饮水提醒".into(),
            summary: String::new(),
            action_label: "喝一杯".into(),
            action: PawBagAction::DrinkWater,
            reminder_id: Some("water".into()),
            can_snooze_bubble: false,
        }],
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local
        .with_ymd_and_hms(2026, 12, 1, 14, 21, 0)
        .single()
        .unwrap();
    let mut daily = DailyState::default();

    let render_hdr = |panel: &mut PawPanelState,
                      daily: &mut DailyState,
                      events: Vec<egui::Event>|
     -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &service,
                            recent_otps: &[],
                            media: Some(&media),
                            lyrics: None,
                            calendar: None,
                            bag: &bag,
                            unreads_count: 0,
                        };
                        panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut false,
                            &mut PawFrameOutput::default(),
                        );
                    });
            },
        )
    };
    let collect_texts = |out: &egui::FullOutput| -> Vec<(String, Rect, f32)> {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if t.fallback_color != Color32::TRANSPARENT => {
                    let base_y = t.pos.y + galley_baseline_y(&t.galley);
                    Some((
                        t.galley.text().to_string(),
                        t.visual_bounding_rect(),
                        base_y,
                    ))
                }
                _ => None,
            })
            .collect()
    };

    let mut ref_panel = PawPanelState {
        active_tab: PawTab::Music,
        ..Default::default()
    };
    let ref_texts = collect_texts(&render_hdr(&mut ref_panel, &mut daily, vec![]));
    let (ref_date, ref_date_base) = ref_texts
        .iter()
        .find_map(|(t, r, b)| (t == "12月1日 周二").then_some((*r, *b)))
        .expect("参考页应渲染日期");
    let (ref_time, ref_time_base) = ref_texts
        .iter()
        .find_map(|(t, r, b)| (t == "14:21").then_some((*r, *b)))
        .expect("参考页应渲染时间");

    let mut panel = PawPanelState {
        active_tab: PawTab::Toolbox,
        ..Default::default()
    };
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.stopwatch.start_or_pause();
    panel.toolbox_state.stopwatch.record_lap();
    panel
        .toolbox_state
        .set_pinned_in_capsule(ToolboxTool::Salary, true);

    type ToolboxSubpageCase = (
        &'static str,
        bool,
        Option<&'static str>,
        fn(&mut toolbox_tab::ToolboxUiState),
    );
    let subpage_cases: [ToolboxSubpageCase; 11] = [
        ("小工具", false, Some("插件管理"), |tb| tb.return_launcher()),
        ("插件管理", true, None, |tb| tb.open_plugin_manager()),
        ("应用音量", true, Some("规则"), |tb| {
            tb.open_tool(ToolboxTool::Volume)
        }),
        ("调音规则", true, Some("完成"), |tb| {
            tb.open_tool(ToolboxTool::Volume);
            tb.volume_settings_open = true;
        }),
        ("秒表", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Stopwatch)
        }),
        ("便签", true, None, |tb| tb.open_tool(ToolboxTool::Notes)),
        ("纪念日", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Anniversary)
        }),
        ("新增纪念日", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Anniversary);
            tb.anniversary_composer = Some(toolbox_tab::AnniversaryDraft {
                editing_id: None,
                title: String::new(),
                date: "2026-12-01".into(),
                repeat_yearly: true,
                kind: AnniversaryKind::Love,
                error: None,
            });
        }),
        ("每秒收入", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Salary)
        }),
        ("薪资设置", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Salary);
            tb.salary_settings_open = true;
        }),
        ("敲木鱼", true, Some("百宝袋显示"), |tb| {
            tb.open_tool(ToolboxTool::Muyu);
            tb.muyu_auto_enabled = true;
        }),
    ];

    let forbidden_hdr_pills = [
        "挂胶囊",
        "已挂胶囊",
        "胶囊常驻",
        "改薪",
        "自动敲",
        "停自动",
        "复制",
        "+ 新建",
        "+ 添加",
        "列表",
        "扩展中心",
    ];

    for (expected_title, expect_back, expected_right_action, setup) in subpage_cases {
        setup(&mut panel.toolbox_state);
        let texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
        let (date_r, date_base) = texts
            .iter()
            .find_map(|(t, r, b)| (t == "12月1日 周二").then_some((*r, *b)))
            .unwrap_or_else(|| panic!("「{expected_title}」顶栏日期不应被挤没: {texts:?}"));
        let (time_r, time_base) = texts
            .iter()
            .find_map(|(t, r, b)| (t == "14:21").then_some((*r, *b)))
            .unwrap_or_else(|| panic!("「{expected_title}」顶栏时钟不应被挤歪: {texts:?}"));

        assert!(
            texts
                .iter()
                .any(|(t, r, _)| t == expected_title && r.right() <= date_r.left()),
            "Toolbox 顶栏左侧应渲染标题「{expected_title}」且不与日期重叠，实际 {texts:?}"
        );
        assert_eq!(
            texts.iter().any(|(t, _, _)| t == "←"),
            expect_back,
            "Toolbox 子页「{expected_title}」左侧返回按钮状态不符"
        );

        let right_texts: Vec<&str> = texts
            .iter()
            .filter(|(_, r, _)| r.left() >= time_r.right())
            .map(|(t, _, _)| t.as_str())
            .collect();
        match expected_right_action {
            Some(action) => {
                assert_eq!(
                    right_texts,
                    vec![action],
                    "Toolbox 子页「{expected_title}」顶栏右侧应仅展示单一动作「{action}」，实际 {right_texts:?}"
                );
            }
            None => {
                assert!(
                    right_texts.is_empty(),
                    "Toolbox 子页「{expected_title}」顶栏右侧不应渲染多余操作胶囊，实际 {right_texts:?}"
                );
            }
        }

        for bad in forbidden_hdr_pills {
            assert!(
                !texts.iter().any(|(t, _, _)| t == bad),
                "Toolbox 顶栏「{expected_title}」不得再挤占展示操作胶囊「{bad}」: {texts:?}"
            );
        }

        assert!(
            (date_r.left() - ref_date.left()).abs() < 0.5
                && (time_r.left() - ref_time.left()).abs() < 0.5
                && (date_base - ref_date_base).abs() < 0.05
                && (time_base - ref_time_base).abs() < 0.05,
            "「{expected_title}」顶栏日期与时钟必须保持居中零偏移且基线一致: date={date_r:?}({date_base}) vs {ref_date:?}({ref_date_base}), time={time_r:?}({time_base}) vs {ref_time:?}({ref_time_base})"
        );
    }

    // Verify clicking right-side contextual actions works end-to-end
    let click_at = |panel: &mut PawPanelState, daily: &mut DailyState, pos: Pos2| {
        for pressed in [true, false] {
            let _ = render_hdr(
                panel,
                daily,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };

    // 1. Launcher 「插件管理」 -> ManagePlugins
    panel.toolbox_state.return_launcher();
    let launcher_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
    let pm_rect = launcher_texts
        .iter()
        .find(|(t, _, _)| t == "插件管理")
        .expect("小工具首页应渲染「插件管理」")
        .1;
    click_at(&mut panel, &mut daily, pm_rect.center());
    assert_eq!(
        panel.toolbox_state.subview,
        toolbox_tab::ToolboxSubview::ManagePlugins
    );

    // 2. Volume 「规则」 -> toggles volume_settings_open to true («完成»)
    panel.toolbox_state.open_tool(ToolboxTool::Volume);
    let vol_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
    let rules_rect = vol_texts
        .iter()
        .find(|(t, _, _)| t == "规则")
        .expect("应用音量页应渲染「规则」")
        .1;
    click_at(&mut panel, &mut daily, rules_rect.center());
    assert!(panel.toolbox_state.volume_settings_open);

    // 3. Salary 「百宝袋显示」 -> toggles is_pinned_in_capsule
    panel.toolbox_state.open_tool(ToolboxTool::Salary);
    assert!(panel
        .toolbox_state
        .is_pinned_in_capsule(ToolboxTool::Salary));
    let sal_texts = collect_texts(&render_hdr(&mut panel, &mut daily, vec![]));
    let pin_rect = sal_texts
        .iter()
        .find(|(t, _, _)| t == "百宝袋显示")
        .expect("每秒收入页应渲染「百宝袋显示」")
        .1;
    click_at(&mut panel, &mut daily, pin_rect.center());
    assert!(!panel
        .toolbox_state
        .is_pinned_in_capsule(ToolboxTool::Salary));
}

#[test]
fn header_notice_icon_collapses_into_inline_reminder_and_keeps_messenger_direct() {
    use chrono::TimeZone;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let settings = Settings {
        paw_reduce_motion: true,
        paw_treasure_bag_events: true,
        ..Default::default()
    };
    let wechat = UnreadItem {
        client: MessengerClient::WeChat,
        pid: 4242,
        window: 9001,
    };
    let weather_notice = PawBagPendingItem {
        key: "weather-alert".into(),
        icon: PawBagIcon::Weather,
        title: "恶劣天气提醒".into(),
        summary: "广州明日有雷阵雨，出门记得带伞".into(),
        action_label: String::new(),
        action: PawBagAction::DismissOnly,
        reminder_id: Some("weather-alert".into()),
        can_snooze_bubble: false,
    };
    let bag = PawBagSummary {
        icon: PawBagIcon::WeChat,
        has_more_dot: true,
        hover_tooltip: String::new(),
        items: vec![
            PawBagPendingItem {
                key: "im-wechat".into(),
                icon: PawBagIcon::WeChat,
                title: "微信新消息".into(),
                summary: String::new(),
                action_label: "查看".into(),
                action: PawBagAction::OpenMessenger(Some(wechat)),
                reminder_id: None,
                can_snooze_bubble: false,
            },
            weather_notice.clone(),
        ],
    };
    let media = MediaSnapshot::default();
    let service = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let now = chrono::Local
        .with_ymd_and_hms(2026, 12, 6, 13, 45, 0)
        .single()
        .unwrap();
    let mut daily = DailyState::default();
    let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 168.0));

    let mut panel = PawPanelState {
        open: true,
        active_tab: PawTab::Perf,
        reminders_managed: true,
        ..Default::default()
    };
    panel.retained_notices.push(weather_notice.clone());

    let run_header_frame = |panel: &mut PawPanelState,
                            daily: &mut DailyState,
                            events: Vec<egui::Event>|
     -> (egui::FullOutput, Vec<Rect>, PawFrameOutput) {
        let mut controls = Vec::new();
        let mut frame_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(panel_rect),
                events,
                ..Default::default()
            },
            |ctx| {
                let mut hdr_sep_y = 0.0_f32;
                let mut hovered_notice = None;
                let mut close_now = false;
                let mut body = PawPanelBodyData {
                    now,
                    settings: &settings,
                    daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &service,
                    recent_otps: &[],
                    media: Some(&media),
                    lyrics: None,
                    calendar: None,
                    bag: &bag,
                    unreads_count: 1,
                };
                egui::Area::new(Id::new("test_hdr_notice_panel"))
                    .order(Order::Foreground)
                    .fixed_pos(panel_rect.min)
                    .default_size(panel_rect.size())
                    .show(ctx, |ui| {
                        ui.set_width(panel_rect.width());
                        let zones = panel.render_workbench_header(
                            ui,
                            &PawTab::ALL,
                            &mut body,
                            &style,
                            true,
                            false,
                            &mut close_now,
                            &mut frame_out,
                        );
                        hdr_sep_y = ui.cursor().top() + 2.5;
                        hovered_notice = zones.hovered_notice;
                        controls = zones.controls;
                    });
                if panel.open {
                    panel.render_header_notice_hover_pill(
                        ctx,
                        panel_rect,
                        hdr_sep_y,
                        &body,
                        hovered_notice.as_ref(),
                        1.0,
                    );
                }
            },
        );
        (full, controls, frame_out)
    };

    let collect_texts = |out: &egui::FullOutput| -> Vec<(String, Rect)> {
        let mut flat = Vec::new();
        for entry in &out.shapes {
            flatten(&entry.shape, &mut flat);
        }
        flat.into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if t.fallback_color != Color32::TRANSPARENT => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect()
    };

    // 1. 预热两帧完成 egui Area 首次测算；控件顺序为 gear(0)、pin(1)、天气提醒(2)、微信提醒(3)
    let _ = run_header_frame(&mut panel, &mut daily, vec![]);
    let (_, controls, _) = run_header_frame(&mut panel, &mut daily, vec![]);
    assert!(controls.len() >= 4, "顶栏应绘制齿轮、固定与两个提醒图标");
    let weather_pos = controls[2].center();
    let wechat_pos = controls[3].center();

    // 2. 悬停天气图标：展示极简预览胶囊「恶劣天气提醒 · 点击查看」
    let (hover_out, _, _) = run_header_frame(
        &mut panel,
        &mut daily,
        vec![egui::Event::PointerMoved(weather_pos)],
    );
    let hover_texts = collect_texts(&hover_out);
    assert!(
        hover_texts.iter().any(|(t, _)| t == "恶劣天气提醒")
            && hover_texts.iter().any(|(t, _)| t == "· 点击查看"),
        "悬停天气提醒图标应渲染轻量预览胶囊: {hover_texts:?}"
    );

    // 3. 点击天气图标：不得静默消除，应立即收起面板并切入该条提醒的收起态胶囊提醒
    for pressed in [true, false] {
        let (_, _, click_out) = run_header_frame(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(weather_pos),
                egui::Event::PointerButton {
                    pos: weather_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            click_out.commands.is_empty(),
            "点击非聊天提醒图标时不应直接静默消除: {:?}",
            click_out.commands
        );
    }
    assert!(!panel.open, "点击展开态顶栏提醒图标应直接收起主面板");
    assert!(panel.notice_popover_open, "收起后应立即激活收起态提醒展示");
    assert_eq!(panel.notice_popover_item.as_deref(), Some("weather-alert"));
    assert!(panel.hover_rearm_needed, "收起后应要求鼠标重新入界，避免误触再展开");

    // 4. 收起态顶部胶囊立即切入该条天气内联提醒，并提供「知道了」确认按钮
    let stage_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 260.0));
    let placement = TopFixedPlacement {
        resolved_monitor: 0,
        monitor_ppp: 1.0,
        work_area: (0, 0, 1920, 1040),
        win_x_px: 680,
        win_y_px: 0,
        win_w_pt: stage_rect.width(),
        win_h_pt: stage_rect.height(),
        paw_center_x_in_win: stage_rect.width() * 0.5,
        paw_center_y_in_win: 22.0,
        panel_opens_upward: false,
        clamped_top_x: 0.5,
    };
    let run_top_frame = |panel: &mut PawPanelState,
                         daily: &mut DailyState,
                         cursor: Option<Pos2>,
                         pointer_pressed: bool,
                         pointer_down: bool,
                         events: Vec<egui::Event>|
     -> (egui::FullOutput, PawFrameOutput) {
        let mut frame_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(stage_rect),
                events,
                ..Default::default()
            },
            |ctx| {
                frame_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &service,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: None,
                        calendar: None,
                        unreads: &[wechat],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down,
                        dt_anim: 0.016,
                        life_time: 1.0,
                    },
                );
            },
        );
        (full, frame_out)
    };

    // 让收起动画（reduce_motion=true）稳定落位并渲染收起态提醒胶囊
    let _ = run_top_frame(&mut panel, &mut daily, None, false, false, vec![]);
    let (collapsed_out, _) = run_top_frame(&mut panel, &mut daily, None, false, false, vec![]);
    let collapsed_texts = collect_texts(&collapsed_out);
    assert!(
        collapsed_texts.iter().any(|(t, _)| t == "恶劣天气提醒"),
        "收起态胶囊应展示对应天气提醒标题: {collapsed_texts:?}"
    );
    let ack_rect = collapsed_texts
        .iter()
        .find(|(t, _)| t == "知道了")
        .expect("收起态 DismissOnly 提醒胶囊应展示「知道了」按钮")
        .1;

    // 5. 点击收起态胶囊「知道了」：派发 DismissReminder 并收起内联提醒条
    let mut ack_cmds = Vec::new();
    for (pressed, down) in [(true, true), (false, false)] {
        let (_, o) = run_top_frame(
            &mut panel,
            &mut daily,
            Some(ack_rect.center()),
            pressed,
            down,
            vec![
                egui::Event::PointerMoved(ack_rect.center()),
                egui::Event::PointerButton {
                    pos: ack_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        ack_cmds.extend(o.commands);
    }
    assert!(!panel.notice_popover_open, "点击「知道了」后应退出收起态提醒条");
    assert!(
        ack_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::DismissReminder { id } if id == "weather-alert")),
        "点击收起态「知道了」应正式消除提醒: {ack_cmds:?}"
    );

    // 6. 聊天软件图标保持一键直达：重新展开后悬停显示「点击打开」，左键直接派发 OpenMessenger
    panel.open = true;
    let _ = run_header_frame(&mut panel, &mut daily, vec![]);
    let (im_hover, _, _) = run_header_frame(
        &mut panel,
        &mut daily,
        vec![egui::Event::PointerMoved(wechat_pos)],
    );
    let im_hover_texts = collect_texts(&im_hover);
    assert!(
        im_hover_texts.iter().any(|(t, _)| t == "微信新消息")
            && im_hover_texts.iter().any(|(t, _)| t == "· 点击打开"),
        "悬停微信图标应展示「微信新消息 · 点击打开」: {im_hover_texts:?}"
    );
    let mut im_cmds = Vec::new();
    for pressed in [true, false] {
        let (_, _, o) = run_header_frame(
            &mut panel,
            &mut daily,
            vec![
                egui::Event::PointerMoved(wechat_pos),
                egui::Event::PointerButton {
                    pos: wechat_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        im_cmds.extend(o.commands);
    }
    assert!(
        im_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::OpenMessenger(Some(u)) if *u == wechat)),
        "左键点击微信图标应直接拉起聊天窗口: {im_cmds:?}"
    );
}
