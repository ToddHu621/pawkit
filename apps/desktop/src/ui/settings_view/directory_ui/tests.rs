use super::*;
use crate::assist::mail_otp::{MailConnectionPhase, MailStatusSnapshot};

#[test]
fn office_color_search_opens_the_drawer_and_leaving_the_page_closes_it() {
    let mut book = SettingsBookUi::default();
    for query in ["键盘颜色", "键帽", "鼠标颜色", "键鼠配色"] {
        book.search_query = query.into();
        let first = search_settings(query)[0];
        assert_eq!(first, SettingGroup::PetDisplay);
        book.open_setting_detail(first, None);
        assert!(book.office_colors.open);
        assert!(book.is_group_expanded(SettingGroup::PetDisplay));
        book.navigate_overview();
        assert!(!book.office_colors.open);
    }
}

#[test]
fn settings_search_and_related_pages_restore_the_previous_location() {
    let ctx = egui::Context::default();
    let mut book = SettingsBookUi::default();
    book.request_open(Some(4));
    book.search_query = "耳机".into();
    book.directory_scroll = 40.0;
    let result = search_settings(&book.search_query)[0];
    assert_eq!(result, SettingGroup::Devices);

    let result_id = egui::Id::new("earphone result");
    book.open_setting_detail(result, Some(result_id));
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 4);
    assert!(book.is_group_expanded(SettingGroup::Devices));
    assert_eq!(book.located_group, Some(SettingGroup::Devices));

    book.open_setting_detail(SettingGroup::Capsule, None);
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 5);
    assert!(book.is_group_expanded(SettingGroup::Capsule));
    assert_eq!(book.located_group, Some(SettingGroup::Capsule));

    book.directory_back(&ctx);
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 4);
    assert_eq!(book.located_group, Some(SettingGroup::Devices));
    assert!(book.is_group_expanded(SettingGroup::Devices));

    book.directory_back(&ctx);
    assert_eq!(book.active_tab, 4);
    assert_eq!(book.detail(), None);
    assert_eq!(book.located_group, None);
    assert_eq!(book.search_query, "耳机");
    assert_eq!(book.restore_scroll, Some(40.0));
    assert_eq!(book.directory_focus, Some(result_id));
}

#[test]
fn all_existing_settings_have_one_home_and_every_category_is_reachable() {
    assert_eq!(PAGES.len(), 14);
    let mut total = 0usize;
    let mut detail_count = 0usize;
    let mut plain_count = 0usize;
    let mut expand_count = 0usize;
    for legacy_page in PAGES {
        for entry in legacy_page.groups {
            total += 1;
            match entry.0.row_kind() {
                RowKind::DetailPage => detail_count += 1,
                RowKind::Plain => plain_count += 1,
                RowKind::InlineExpand => expand_count += 1,
            }
            let cat = category_for(page_for(entry.0), Some(entry.0));
            assert!(cat < CATEGORIES.len(), "{:?}", entry.0);
            let count = CATEGORIES
                .iter()
                .flat_map(|category| category.sections)
                .flat_map(|&(_, topics)| topics)
                .filter(|&&topic| topic == entry.0)
                .count();
            let is_non_section_home = matches!(
                entry.0,
                SettingGroup::BagAnimation
                    | SettingGroup::Today
                    | SettingGroup::QuietOverview
                    | SettingGroup::Profile
                    | SettingGroup::DesktopTheme
                    | SettingGroup::PawButton
            );
            assert_eq!(
                count,
                usize::from(!is_non_section_home),
                "{:?}",
                entry.0
            );
            let host = entry.0.canonical_host();
            assert_eq!(host.canonical_host(), host, "{:?}", entry.0);
        }
    }
    assert_eq!(total, 42);
    assert_eq!(detail_count, 0);
    assert_eq!(detail_count, SettingGroup::DETAIL_PAGE_COUNT);
    assert_eq!(SettingGroup::all_detail_groups().len(), SettingGroup::DETAIL_PAGE_COUNT);
    assert_eq!(plain_count, 11);
    assert_eq!(expand_count, 31);
    assert_eq!(CATEGORIES.len(), 7);
    assert!(CATEGORIES.iter().all(|category| category.title != "养宠记录"));
    assert_eq!(category_for(2, None), 0);
    for pet_group in [SettingGroup::Profile, SettingGroup::Care, SettingGroup::Food] {
        let cat = category_for(page_for(pet_group), Some(pet_group));
        assert_eq!(cat, 0, "{pet_group:?} 应归属桌宠分类");
        assert_eq!(CATEGORIES[cat].title, "桌宠");
    }
    for (index, category) in CATEGORIES.iter().enumerate() {
        assert_eq!(category_for(category.legacy_page, None), index);
    }
}

#[test]
fn overview_is_default_for_generic_open_and_restores_on_back() {
    let ctx = egui::Context::default();
    let mut book = SettingsBookUi::default();
    book.request_open(None);
    assert!(book.on_overview);
    assert_eq!(book.detail(), None);

    book.open_setting_detail(SettingGroup::Water, None);
    assert!(!book.on_overview);
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 2);
    assert!(book.is_group_expanded(SettingGroup::Water));
    assert_eq!(book.located_group, Some(SettingGroup::Water));
    assert_eq!(book.recent_details, vec![SettingGroup::Water]);

    book.directory_back(&ctx);
    assert!(book.on_overview, "从概览进入定位展开项后返回应回到概览");
    assert_eq!(book.detail(), None);
    assert_eq!(book.located_group, None);

    book.request_open_section(SettingsSection::Wireless);
    assert!(!book.on_overview);
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 4);
    assert!(book.is_group_expanded(SettingGroup::Devices));
    assert_eq!(book.located_group, Some(SettingGroup::Devices));

    book.request_open_section(SettingsSection::Calendar);
    assert!(!book.on_overview);
    assert_eq!(book.detail(), None);
    assert_eq!(category_for(book.active_tab, None), 3);
    assert_eq!(book.active_tab, page_for(SettingGroup::Calendar));
    assert!(book.is_group_expanded(SettingGroup::Calendar));
    assert_eq!(book.located_group, Some(SettingGroup::Calendar));
    assert!(book.shows_calendar_settings());

    book.open_setting_detail(SettingGroup::BagAnimation, None);
    assert_eq!(category_for(book.active_tab, None), 1);
    assert!(book.is_group_expanded(SettingGroup::BagPosition));
    assert_eq!(book.located_group, Some(SettingGroup::BagPosition));

    book.open_setting_detail(SettingGroup::QuietOverview, None);
    assert_eq!(category_for(book.active_tab, None), 2);
    assert_eq!(book.detail(), None);
    assert_eq!(book.located_group, Some(SettingGroup::Fullscreen));

    book.open_setting_detail(SettingGroup::PawButton, None);
    assert_eq!(category_for(book.active_tab, None), 5);
    assert!(book.paw_custom_color_open);
    assert_eq!(book.located_group, Some(SettingGroup::PawButton));

    for pet_group in [SettingGroup::Profile, SettingGroup::Care, SettingGroup::Food] {
        book.open_setting_detail(pet_group, None);
        assert_eq!(category_for(book.active_tab, None), 0);
        assert_eq!(CATEGORIES[0].title, "桌宠");
        assert!(book.is_group_expanded(pet_group));
        assert_eq!(book.located_group, Some(pet_group));
    }
}

#[test]
fn locate_effect_scrolls_once_and_expires() {
    let mut book = SettingsBookUi::default();
    book.navigate_to_group(SettingGroup::Water);
    assert!(book.is_group_expanded(SettingGroup::Water));
    assert_eq!(book.located_group, Some(SettingGroup::Water));
    assert_eq!(book.detail(), None);

    assert_eq!(book.locate_effect_for(SettingGroup::Sedentary), (None, false));

    let (t1, scroll1) = book.locate_effect_for(SettingGroup::Water);
    assert!(t1.is_some());
    assert!(scroll1);

    let (t2, scroll2) = book.locate_effect_for(SettingGroup::Water);
    assert!(t2.is_some());
    assert!(!scroll2);

    book.pending_locate = Some((
        SettingGroup::Water,
        std::time::Instant::now() - std::time::Duration::from_secs(2),
        false,
    ));
    assert_eq!(book.locate_effect_for(SettingGroup::Water), (None, false));
    assert!(book.pending_locate.is_none());
}

#[test]
fn overview_alerts_hidden_when_healthy_and_shown_on_mail_error() {
    let now = Local::now();
    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let healthy_mail = MailStatusSnapshot::default();
    let mut flags = SettingsSyncFlags::default();
    let book = SettingsBookUi::default();

    let data = SettingsContent {
        now,
        settings: &mut settings,
        daily: &mut daily,
        weather: &weather,
        clip_svc: &clip_svc,
        mail: &healthy_mail,
        devices: &[],
        autostart: false,
        compat_running: false,
        flags: &mut flags,
    };
    assert!(
        book.collect_actionable_alerts(&data).is_empty(),
        "全部正常时不应展示异常提示"
    );

    // 模拟邮箱授权失败
    settings.mail_otp.enabled = true;
    let err_mail = MailStatusSnapshot {
        phase: MailConnectionPhase::Error,
        detail_text: "授权码失效".into(),
        ..Default::default()
    };
    let data_err = SettingsContent {
        now,
        settings: &mut settings,
        daily: &mut daily,
        weather: &weather,
        clip_svc: &clip_svc,
        mail: &err_mail,
        devices: &[],
        autostart: false,
        compat_running: false,
        flags: &mut flags,
    };
    let alerts = book.collect_actionable_alerts(&data_err);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].target, SettingGroup::Mail);
}

#[test]
fn all_42_live_topic_summaries_are_non_empty() {
    let now = Local::now();
    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut flags = SettingsSyncFlags::default();
    let data = SettingsContent {
        now,
        settings: &mut settings,
        daily: &mut daily,
        weather: &weather,
        clip_svc: &clip_svc,
        mail: &mail,
        devices: &[],
        autostart: false,
        compat_running: false,
        flags: &mut flags,
    };
    for page in PAGES {
        for entry in page.groups {
            let s = super::super::overview_ui::live_topic_summary(entry.0, &data);
            assert!(!s.trim().is_empty(), "{:?} 摘要不能为空", entry.0);
        }
    }
}

#[test]
fn overview_renders_zero_overflow_at_both_window_sizes() {
    use crate::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.request_open(None);

    fn collect_bounds(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_bounds(s, out);
                }
            }
            _ => {}
        }
    }

    for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        &mut settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &mail,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            collect_bounds(&cs.shape, &mut texts);
        }
        assert!(texts.iter().any(|(t, _)| t == "概览与外观"));
        assert!(
            !texts.iter().any(|(t, _)| t == "外观"),
            "侧栏不应再保留重复的独立「外观」入口"
        );
        assert!(texts.iter().any(|(t, _)| t == "喝水提醒"));
        assert!(texts.iter().any(|(t, _)| t == "蓝牙设备"));
        assert!(
            !texts.iter().any(|(t, _)| t == "已连外设"),
            "概览页第 3 项 KPI 应改名为「蓝牙设备」"
        );
        assert!(
            !texts.iter().any(|(t, _)| t == "桌宠置顶"),
            "概览页「桌宠与百宝袋」不应再显示冗余的「桌宠置顶」行"
        );
        for (t, r) in &texts {
            assert!(
                r.max.x <= w + 2.5,
                "概览页在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                r.max.x
            );
        }
    }

    // 定位并滚动到已合入的「猫爪配色与动效」/「减少动画」区域，确认同页定位展开且零溢出
    book.open_setting_detail(SettingGroup::Motion, None);
    assert!(book.on_overview, "定位外观类分组应停留在统一「概览与外观」页");
    let mut bottom_shapes = Vec::new();
    for frame in 0..3 {
        if frame == 1 {
            book.restore_scroll = Some(1150.0);
        }
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
        bottom_shapes = out.shapes;
    }
    let mut bottom_texts = Vec::new();
    for cs in &bottom_shapes {
        collect_bounds(&cs.shape, &mut bottom_texts);
    }
    assert!(
        bottom_texts.iter().any(|(t, _)| t == "猫爪配色与动效"),
        "概览与外观页底部应包含合并后的「猫爪配色与动效」卡片"
    );
    assert!(
        bottom_texts.iter().any(|(t, _)| t == "减少动画"),
        "概览与外观页底部应包含合并后的「减少动画」开关"
    );
}

#[test]
fn overview_live_preview_mirrors_capsule_widgets_office_desk_and_notch() {
    use crate::assist::stock_watch::{
        DataFreshness, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
        StockStateSnapshot, TradingSession,
    };
    use crate::care::{CityWeather, WeatherPairSnapshot};
    use crate::config::{DesktopSkinPreset, PawAnchorMode, PawTopShape};
    use crate::ui::settings_window::SETTINGS_DEFAULT_SIZE;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.desktop_skin = DesktopSkinPreset::LiquidGlass;
    settings.office_mode = true;
    settings.edge_dock = None;
    settings.capsule_show_battery = true;
    settings.capsule_show_clock = true;
    settings.capsule_show_weather = true;
    settings.weather_enabled = true;
    settings.capsule_show_stock = true;
    settings.stock_watch.enabled = true;
    let idx = SecurityId::parse_prefixed("sh000001").expect("valid index id");
    settings.stock_watch.pinned = Some(idx.clone());

    let mut stock_snap = StockStateSnapshot::default();
    stock_snap.quotes.insert(
        idx.clone(),
        QuoteSnapshot {
            id: idx,
            name: "上证指数".into(),
            kind: SecurityKind::Index,
            price: Some(3400.0),
            pre_close: Some(3277.7),
            open: Some(3290.0),
            high: Some(3410.0),
            low: Some(3288.0),
            pct_change: Some(3.73),
            volume_lots: None,
            amount_yuan: None,
            market_time: None,
            fetched_at_unix: now.timestamp(),
            source: "test".into(),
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
            temp_c: 20.0,
            apparent_c: 20.0,
            wmo_code: 0,
            is_day: Some(true),
            humidity_pct: Some(50),
            wind_kmh: Some(8.0),
            timezone: None,
            sunrise: None,
            sunset: None,
            sun_times: None,
            forecast: Vec::new(),
        }),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.stock_snap = std::sync::Arc::new(stock_snap);
    book.request_open(None);

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let [w, h] = SETTINGS_DEFAULT_SIZE;
    for shape_mode in [PawTopShape::Capsule, PawTopShape::Notch] {
        settings.paw_top_shape = shape_mode;
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        &mut settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &mail,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|(t, _)| t == "20°"),
            "{shape_mode:?} 预览应联动显示真实天气温度"
        );
        assert!(
            texts.iter().any(|(t, _)| t == "上证指数"),
            "{shape_mode:?} 预览应联动显示真实股市名称"
        );
        assert!(
            texts.iter().any(|(t, _)| t == "+3.73%"),
            "{shape_mode:?} 预览应联动显示真实股市涨跌幅"
        );
        for (t, r) in &texts {
            assert!(
                r.max.x <= w + 2.5,
                "{shape_mode:?} 预览下文字「{t}」水平溢出: max.x={} > {w}",
                r.max.x
            );
        }
    }

    // 验证可直接在实时桌面预览胶囊内左右拖动调整项目顺序
    settings.paw_top_shape = PawTopShape::Capsule;
    settings.capsule_order = crate::config::CapsuleWidget::DEFAULT_ORDER.to_vec();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
        shapes = out.shapes;
    }
    let mut texts = Vec::new();
    for cs in &shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let weather_pos = texts
        .iter()
        .find(|(t, _)| t == "20°")
        .map(|(_, r)| r.center())
        .expect("preview should render weather slot");
    let stock_pos = texts
        .iter()
        .find(|(t, _)| t == "上证指数")
        .map(|(_, r)| r.center())
        .expect("preview should render stock slot");

    let drag_steps = [
        vec![
            egui::Event::PointerMoved(weather_pos),
            egui::Event::PointerButton {
                pos: weather_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![egui::Event::PointerMoved(Pos2::new(
            (weather_pos.x + stock_pos.x) * 0.5,
            weather_pos.y,
        ))],
        vec![egui::Event::PointerMoved(Pos2::new(
            stock_pos.x + 8.0,
            weather_pos.y,
        ))],
        vec![egui::Event::PointerButton {
            pos: Pos2::new(stock_pos.x + 8.0, weather_pos.y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ];
    for events in drag_steps {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                events,
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
    }
    let order = settings.effective_capsule_order();
    let weather_idx = order
        .iter()
        .position(|&w| w == crate::config::CapsuleWidget::Weather)
        .unwrap();
    let stock_idx = order
        .iter()
        .position(|&w| w == crate::config::CapsuleWidget::Stock)
        .unwrap();
    assert!(
        weather_idx > stock_idx,
        "在桌面预览胶囊内将天气拖到股市右侧后顺序应同步更新: {order:?}"
    );
}

#[test]
fn level1_inline_switch_toggles_without_navigating_and_row_text_opens_detail() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    settings.water_enabled = true;
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.request_open(Some(1)); // 提醒与专注

    let mut run_frame = |book: &mut SettingsBookUi,
                         settings: &mut Settings,
                         events: Vec<egui::Event>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 680.0))),
                events,
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        )
    };

    let _ = run_frame(&mut book, &mut settings, vec![]);
    let out = run_frame(&mut book, &mut settings, vec![]);
    let mut water_rect = None;
    fn find_water(shape: &egui::epaint::Shape, out: &mut Option<Rect>) {
        match shape {
            egui::epaint::Shape::Text(ts) if ts.galley.text() == "喝水提醒" => {
                *out = Some(ts.visual_bounding_rect());
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    find_water(s, out);
                }
            }
            _ => {}
        }
    }
    for cs in &out.shapes {
        find_water(&cs.shape, &mut water_rect);
    }
    let water_r = water_rect.expect("提醒与专注一级页应渲染喝水提醒行");

    // 点击行右侧独立开关热区（卡片右缘向左约 60px），应只切开关、不进入详情
    let mut click_at = |book: &mut SettingsBookUi, settings: &mut Settings, pos: Pos2| {
        let _ = run_frame(book, settings, vec![egui::Event::PointerMoved(pos)]);
        let _ = run_frame(
            book,
            settings,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            book,
            settings,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    };

    // 960 窗口下中央内容右缘约 210 + 26 + 698 = 934，卡片内右缘约 922，开关中心在 922 - 26 - 9 - 25 ≈ 862
    let sw_pos = Pos2::new(862.0, water_r.center().y + 6.0);
    click_at(&mut book, &mut settings, sw_pos);
    assert!(
        !settings.water_enabled,
        "点击一级行内开关应直接关闭喝水提醒"
    );
    assert_eq!(
        book.detail(),
        None,
        "点击一级行内开关热区不得误触发进入详情页"
    );
    assert!(
        !book.is_group_expanded(SettingGroup::Water),
        "点击一级行内开关热区不得误触发展开喝水提醒"
    );

    // 点击行文字区应原地展开喝水提醒（不进入二级详情页）
    let text_pos = water_r.center();
    click_at(&mut book, &mut settings, text_pos);
    assert_eq!(
        book.detail(),
        None,
        "点击喝水提醒文字区应原地展开而非进入二级详情页"
    );
    assert!(
        book.is_group_expanded(SettingGroup::Water),
        "点击喝水提醒文字区应原地展开"
    );
}

#[test]
fn v4_zero_detail_pages_and_all_42_topics_flatten_cleanly() {
    use super::super::navigation::{RowKind, DETAIL_PAGE_COUNT};

    let detail_groups = SettingGroup::all_detail_groups();
    assert!(detail_groups.is_empty());
    assert_eq!(DETAIL_PAGE_COUNT, 0);

    let mut book = SettingsBookUi::default();
    assert!(
        book.expanded_groups.is_empty(),
        "所有展开行默认应处于收起状态"
    );

    let mut flattened_count = 0usize;
    for page in PAGES {
        for entry in page.groups {
            let group = entry.0;
            let host = group.canonical_host();
            let expected_cat = category_for(page_for(host), Some(host));
            book.open_setting_detail(group, None);
            flattened_count += 1;
            assert_eq!(
                book.detail(),
                None,
                "全部收平后主题 {group:?} 不得再打开二级详情页"
            );
            assert_eq!(
                category_for(book.active_tab, None),
                expected_cat,
                "定位主题 {group:?} 时必须落到对应分类 {expected_cat}"
            );
            if host.row_kind() == RowKind::InlineExpand {
                assert!(
                    book.is_group_expanded(host),
                    "定位展开行 {group:?} 时应自动展开宿主 {host:?}"
                );
            }
            assert!(
                book.pending_locate.is_some(),
                "定位主题 {group:?} 时应触发滚动与高亮闪烁"
            );
        }
    }
    assert_eq!(
        flattened_count, 42,
        "全部 42 个主题都应收平到一级纯行或原地展开行"
    );

    // 保留既有测试对 active_tab 编号的兼容断言
    book.request_open_section(SettingsSection::AiQuota);
    assert_eq!(book.active_tab, 10);
    assert_eq!(book.detail(), None);
    assert!(book.is_group_expanded(SettingGroup::Ai));

    book.request_open_section(SettingsSection::Plugins);
    assert_eq!(book.active_tab, 12);
    assert_eq!(book.detail(), None);
    assert!(book.is_group_expanded(SettingGroup::PluginManager));

    book.request_open_section(SettingsSection::DesktopTheme);
    assert_eq!(book.active_tab, 9);
    assert_eq!(book.detail(), None);
    assert_eq!(book.located_group, Some(SettingGroup::DesktopTheme));
}

#[test]
fn v3_all_eight_categories_render_zero_overflow_collapsed_and_expanded() {
    use crate::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    fn collect_bounds(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_bounds(s, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();

    for expand_all in [false, true] {
        let mut book = SettingsBookUi::default();
        if expand_all {
            for page in PAGES {
                for entry in page.groups {
                    let host = entry.0.canonical_host();
                    if host.row_kind() == super::super::navigation::RowKind::InlineExpand {
                        book.expand_group(host);
                    }
                }
            }
            book.paw_custom_color_open = true;
        }
        for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
            for cat in CATEGORIES {
                book.request_open(Some(cat.legacy_page));
                let mut shapes = Vec::new();
                for _ in 0..2 {
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                            ..Default::default()
                        },
                        |c| {
                            let _ = book.show_if_open(
                                c,
                                now,
                                &mut settings,
                                &mut daily,
                                &weather,
                                &clip_svc,
                                &mail,
                                &[],
                                false,
                                false,
                            );
                        },
                    );
                    shapes = out.shapes;
                }
                let mut texts = Vec::new();
                for cs in &shapes {
                    collect_bounds(&cs.shape, &mut texts);
                }
                if !expand_all {
                    if cat.title == "桌宠" {
                        assert!(
                            texts.iter().any(|(t, _)| t == "养宠记录"),
                            "桌宠分类下应渲染「养宠记录」区块"
                        );
                    } else if cat.title == "概览与外观" {
                        assert!(
                            !texts.iter().any(|(t, _)| t == "养宠记录"),
                            "左侧导航不应再保留独立的「养宠记录」分类"
                        );
                    }
                }
                for (t, r) in &texts {
                    assert!(
                        r.max.x <= w + 2.5,
                        "分类「{}」(expand_all={expand_all}) 在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                        cat.title,
                        r.max.x
                    );
                }
            }
        }
    }
}

#[test]
fn overview_reduce_motion_subtitle_renders_completely_without_truncation_at_both_sizes() {
    use crate::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    fn collect_clipped_texts(
        shape: &egui::epaint::Shape,
        clip_rect: Rect,
        out: &mut Vec<(String, Rect, Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r, clip_rect));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_clipped_texts(s, clip_rect, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.request_open(None);

    for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
        let mut shapes = Vec::new();
        for frame in 0..3 {
            if frame == 1 {
                book.restore_scroll = Some(1200.0);
            }
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        &mut settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                        &mail,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        for cs in &shapes {
            collect_clipped_texts(&cs.shape, cs.clip_rect, &mut texts);
        }
        let found = texts
            .iter()
            .find(|(t, _, _)| t == "减弱胶囊变形、弹窗与微动效");
        let (_, r, clip) = found.unwrap_or_else(|| {
            panic!("在 {w}x{h} 下「减少动画」副标题应完整显示「减弱胶囊变形、弹窗与微动效」")
        });
        assert!(
            r.max.x <= clip.max.x + 0.5,
            "在 {w}x{h} 下「减少动画」副标题被裁切: text.max.x={} > clip.max.x={}",
            r.max.x,
            clip.max.x
        );
        assert!(
            r.max.x <= w + 2.5,
            "在 {w}x{h} 下「减少动画」副标题水平溢出: max.x={} > {w}",
            r.max.x
        );
    }
}

#[test]
fn expand_control_row_middle_blank_area_toggles_expansion_while_dropdown_does_not() {
    use crate::config::PawAnchorMode;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.request_open(Some(4)); // 百宝袋（包含位置与展开 BagPosition）

    let mut run_frame = |book: &mut SettingsBookUi,
                         settings: &mut Settings,
                         events: Vec<egui::Event>| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 680.0))),
                events,
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        )
    };

    let _ = run_frame(&mut book, &mut settings, vec![]);
    let out = run_frame(&mut book, &mut settings, vec![]);

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for cs in &out.shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let title_r = texts
        .iter()
        .find(|(t, _)| t == "位置与展开")
        .map(|(_, r)| *r)
        .expect("百宝袋分类页应渲染「位置与展开」展开行");
    let drop_r = texts
        .iter()
        .find(|(t, r)| t == "固定顶部" && (r.center().y - title_r.center().y).abs() < 28.0)
        .map(|(_, r)| *r)
        .expect("「位置与展开」右侧应渲染「固定顶部」下拉触发器");

    let mut click_at = |book: &mut SettingsBookUi, settings: &mut Settings, pos: Pos2| {
        let _ = run_frame(book, settings, vec![egui::Event::PointerMoved(pos)]);
        let _ = run_frame(
            book,
            settings,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            book,
            settings,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    };

    assert!(!book.is_group_expanded(SettingGroup::BagPosition));
    let mid_pos = Pos2::new(
        (title_r.left() + 290.0 + drop_r.left() - 16.0) * 0.5,
        drop_r.center().y,
    );
    assert!(
        mid_pos.x > title_r.left() + 290.0 && mid_pos.x < drop_r.left() - 24.0,
        "中间留白点击坐标应位于原固定 label_w 与右侧下拉框之间的留白区域: mid_pos={mid_pos:?}, title_r={title_r:?}, drop_r={drop_r:?}"
    );

    // 点击中间留白区应触发展开，再点一次应收起
    click_at(&mut book, &mut settings, mid_pos);
    assert!(
        book.is_group_expanded(SettingGroup::BagPosition),
        "点击「位置与展开」中间留白区应展开"
    );
    click_at(&mut book, &mut settings, mid_pos);
    assert!(
        !book.is_group_expanded(SettingGroup::BagPosition),
        "再次点击「位置与展开」中间留白区应收起"
    );

    // 点击右侧行内下拉框「固定顶部」不得误触发展开/收起
    click_at(&mut book, &mut settings, drop_r.center());
    assert!(
        !book.is_group_expanded(SettingGroup::BagPosition),
        "点击右侧「固定顶部」行内下拉框不得误触发展开"
    );
}

#[test]
fn overview_hero_stage_renders_all_eight_captions_live_data_drag_and_zero_overflow() {
    use crate::assist::stock_watch::{
        DataFreshness, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
        StockStateSnapshot, TradingSession,
    };
    use crate::care::{CityWeather, WeatherPairSnapshot};
    use crate::config::{CapsuleWidget, PawAnchorMode, PawTopShape};
    use crate::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let mut settings = Settings::default();
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_top_shape = PawTopShape::Capsule;
    settings.office_mode = true;
    settings.edge_dock = None;
    settings.capsule_show_weather = true;
    settings.weather_enabled = true;
    settings.capsule_show_stock = true;
    settings.stock_watch.enabled = true;
    let idx = SecurityId::parse_prefixed("sh000001").expect("valid index id");
    settings.stock_watch.pinned = Some(idx.clone());

    let mut stock_snap = StockStateSnapshot::default();
    stock_snap.quotes.insert(
        idx.clone(),
        QuoteSnapshot {
            id: idx,
            name: "上证指数".into(),
            kind: SecurityKind::Index,
            price: Some(3400.0),
            pre_close: Some(3277.7),
            open: Some(3290.0),
            high: Some(3410.0),
            low: Some(3288.0),
            pct_change: Some(3.73),
            volume_lots: None,
            amount_yuan: None,
            market_time: None,
            fetched_at_unix: now.timestamp(),
            source: "test".into(),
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
            temp_c: 20.0,
            apparent_c: 20.0,
            wmo_code: 0,
            is_day: Some(true),
            humidity_pct: Some(50),
            wind_kmh: Some(8.0),
            timezone: None,
            sunrise: None,
            sunset: None,
            sun_times: None,
            forecast: Vec::new(),
        }),
        ..Default::default()
    };
    let mut daily = DailyState::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.stock_snap = std::sync::Arc::new(stock_snap);
    book.request_open(None);

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    out.push((ts.galley.text().to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let expected_captions = [
        "本机电量",
        "时间",
        "天气",
        "AI 额度",
        "无线电量",
        "音乐",
        "专注",
        "今日行情",
    ];

    for expand_capsule in [false, true] {
        if expand_capsule {
            book.expand_group(SettingGroup::Capsule);
        } else {
            book.expanded_groups.clear();
        }
        for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
            book.restore_scroll = Some(0.0);
            let mut shapes = Vec::new();
            for _ in 0..2 {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                        ..Default::default()
                    },
                    |c| {
                        let _ = book.show_if_open(
                            c,
                            now,
                            &mut settings,
                            &mut daily,
                            &weather,
                            &clip_svc,
                            &mail,
                            &[],
                            false,
                            false,
                        );
                    },
                );
                shapes = out.shapes;
            }
            let mut texts = Vec::new();
            for cs in &shapes {
                collect_texts(&cs.shape, &mut texts);
            }

            // 验证实况数据渲染
            assert!(texts.iter().any(|(t, _)| t == "20°"));
            assert!(texts.iter().any(|(t, _)| t == "上证指数"));
            assert!(texts.iter().any(|(t, _)| t == "+3.73%"));

            // 验证全部 8 个大屏胶囊下方标签齐全且互不重叠
            let stock_cap_y = texts
                .iter()
                .find(|(t, _)| t == "今日行情")
                .map(|(_, r)| r.center().y)
                .unwrap_or_else(|| panic!("在 {w}x{h} 下大屏应渲染「今日行情」标签"));
            let mut row_caps: Vec<(&str, Rect)> = Vec::new();
            for cap_lbl in expected_captions {
                let r = texts
                    .iter()
                    .find(|(t, r)| t == cap_lbl && (r.center().y - stock_cap_y).abs() < 6.0)
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| {
                        panic!("在 {w}x{h} (expand={expand_capsule}) 下大屏缺少标签「{cap_lbl}」")
                    });
                row_caps.push((cap_lbl, r));
            }
            row_caps.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
            for pair in row_caps.windows(2) {
                assert!(
                    pair[0].1.max.x <= pair[1].1.min.x + 0.5,
                    "在 {w}x{h} 下大屏标签「{}」与「{}」发生水平重叠: {:?} vs {:?}",
                    pair[0].0,
                    pair[1].0,
                    pair[0].1,
                    pair[1].1
                );
            }

            // 严禁横向溢出
            for (t, r) in &texts {
                assert!(
                    r.max.x <= w + 2.5,
                    "概览大屏 (expand={expand_capsule}) 在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                    r.max.x
                );
            }

            // 展开「百宝袋显示」后不再出现重复的深色示例图
            if expand_capsule {
                book.restore_scroll = Some(360.0);
                let mut drawer_shapes = Vec::new();
                for _ in 0..2 {
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                            ..Default::default()
                        },
                        |c| {
                            let _ = book.show_if_open(
                                c,
                                now,
                                &mut settings,
                                &mut daily,
                                &weather,
                                &clip_svc,
                                &mail,
                                &[],
                                false,
                                false,
                            );
                        },
                    );
                    drawer_shapes = out.shapes;
                }
                let mut drawer_texts = Vec::new();
                for cs in &drawer_shapes {
                    collect_texts(&cs.shape, &mut drawer_texts);
                }
                assert!(
                    !drawer_texts.iter().any(|(t, _)| t == "调整顺序 · 示例图"),
                    "展开「百宝袋显示」抽屉后不应再出现重复的「调整顺序 · 示例图」"
                );
                for (t, r) in &drawer_texts {
                    assert!(
                        r.max.x <= w + 2.5,
                        "展开「百宝袋显示」抽屉在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                        r.max.x
                    );
                }
            }
        }
    }

    // 验证大屏拖动排序与标题栏「恢复默认顺序」按钮
    book.expanded_groups.clear();
    book.restore_scroll = Some(0.0);
    settings.capsule_order = CapsuleWidget::DEFAULT_ORDER.to_vec();
    let [w, h] = SETTINGS_DEFAULT_SIZE;
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
        shapes = out.shapes;
    }
    let mut texts = Vec::new();
    for cs in &shapes {
        collect_texts(&cs.shape, &mut texts);
    }
    let weather_pos = texts
        .iter()
        .find(|(t, _)| t == "20°")
        .map(|(_, r)| r.center())
        .expect("hero stage should render weather slot");
    let stock_pos = texts
        .iter()
        .find(|(t, _)| t == "上证指数")
        .map(|(_, r)| r.center())
        .expect("hero stage should render stock slot");

    let drag_steps = [
        vec![
            egui::Event::PointerMoved(weather_pos),
            egui::Event::PointerButton {
                pos: weather_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![egui::Event::PointerMoved(Pos2::new(
            (weather_pos.x + stock_pos.x) * 0.5,
            weather_pos.y,
        ))],
        vec![egui::Event::PointerMoved(Pos2::new(
            stock_pos.x + 8.0,
            weather_pos.y,
        ))],
        vec![egui::Event::PointerButton {
            pos: Pos2::new(stock_pos.x + 8.0, weather_pos.y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    ];
    for events in drag_steps {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                events,
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
    }
    assert_ne!(
        settings.effective_capsule_order().as_slice(),
        CapsuleWidget::DEFAULT_ORDER,
        "在大屏拖动后胶囊顺序应发生变更"
    );

    // 此时标题栏应出现「恢复默认顺序」按钮，点击后恢复默认顺序
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
            ..Default::default()
        },
        |c| {
            let _ = book.show_if_open(
                c,
                now,
                &mut settings,
                &mut daily,
                &weather,
                &clip_svc,
                &mail,
                &[],
                false,
                false,
            );
        },
    );
    let mut after_texts = Vec::new();
    for cs in &out.shapes {
        collect_texts(&cs.shape, &mut after_texts);
    }
    let reset_pos = after_texts
        .iter()
        .find(|(t, _)| t == "恢复默认顺序")
        .map(|(_, r)| r.center())
        .expect("调整顺序后「百宝袋主题」标题右侧应出现「恢复默认顺序」按钮");
    for events in [
        vec![egui::Event::PointerMoved(reset_pos)],
        vec![
            egui::Event::PointerMoved(reset_pos),
            egui::Event::PointerButton {
                pos: reset_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        vec![
            egui::Event::PointerMoved(reset_pos),
            egui::Event::PointerButton {
                pos: reset_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    ] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                events,
                ..Default::default()
            },
            |c| {
                let _ = book.show_if_open(
                    c,
                    now,
                    &mut settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                    &mail,
                    &[],
                    false,
                    false,
                );
            },
        );
    }
    assert_eq!(
        settings.effective_capsule_order().as_slice(),
        CapsuleWidget::DEFAULT_ORDER,
        "点击「恢复默认顺序」应立即重置为默认顺序"
    );
}

#[test]
fn settings_update_red_dot_and_about_panel_flow_work_end_to_end() {
    use crate::app::updater::{InstallKind, UpdateReleaseInfo, UpdateUiPhase, UpdateUiSnapshot};

    assert_eq!(search_settings("检查更新")[0], SettingGroup::About);
    assert_eq!(search_settings("版本与恢复")[0], SettingGroup::About);

    let mut book = SettingsBookUi::default();
    book.open = true;
    book.navigate_to(CATEGORIES[6].legacy_page, None);
    book.expand_group(SettingGroup::About);
    book.update_snap = UpdateUiSnapshot {
        install_kind: InstallKind::Installed,
        phase: UpdateUiPhase::Available(UpdateReleaseInfo {
            version: "9.9.9".into(),
            tag: "v9.9.9".into(),
            release_url: "https://github.com/ToddHu621/pawkit/releases/tag/v9.9.9".into(),
            notes: "新增应用内更新检查".into(),
            asset_name: "Pawkit-Setup-v9.9.9-x64.exe".into(),
            asset_url: "https://github.com/ToddHu621/pawkit/releases/download/v9.9.9/Pawkit-Setup-v9.9.9-x64.exe".into(),
            sums_url: "https://github.com/ToddHu621/pawkit/releases/download/v9.9.9/SHA256SUMS.txt".into(),
            asset_size_bytes: Some(19_400_000),
            expected_sha256: Some("8acbbabf17b05a45ecc067580a6789213c729414e821d316628c4bb50c799d94".into()),
            install_kind: InstallKind::Installed,
        }),
    };

    let mut settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let now = Local::now();
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);

    let render_texts = |book: &mut SettingsBookUi,
                        settings: &mut Settings,
                        daily: &mut DailyState|
     -> Vec<String> {
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820.0, 680.0))),
                    ..Default::default()
                },
                |c| {
                    let _ = book.show_if_open(
                        c,
                        now,
                        settings,
                        daily,
                        &weather,
                        &clip_svc,
                        &mail,
                        &[],
                        false,
                        false,
                    );
                },
            );
            shapes = out.shapes;
        }
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for s in &shapes {
            walk(&s.shape, &mut texts);
        }
        texts
    };

    let texts = render_texts(&mut book, &mut settings, &mut daily);
    assert!(
        texts.iter().any(|t| t.contains("有新版本 v9.9.9")),
        "expected update pill in texts: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "立即下载更新"),
        "expected download button in texts: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "含 SHA-256 校验"));
    assert!(texts.iter().any(|t| t == "忽略此版本"));

    // 忽略该版本后红点与新版本胶囊均应消失
    settings.ignored_update_version = "9.9.9".into();
    let texts_ignored = render_texts(&mut book, &mut settings, &mut daily);
    assert!(!texts_ignored.iter().any(|t| t.contains("有新版本 v9.9.9")));
    assert!(texts_ignored.iter().any(|t| t == "已忽略红点"));
}
