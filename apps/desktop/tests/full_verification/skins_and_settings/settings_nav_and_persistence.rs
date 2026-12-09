//! 设置窗口持久化、双尺寸导航搜索、信息层级与卡片排版验收测试。
#[allow(unused_imports)]
use crate::common::*;

#[test]
fn settings_edits_coalesce_and_flush_on_close_or_exit() {
    use pawkit::app::CompanionApp;
    use pawkit::ui::stage_view::StageCommand;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    let data_dir = std::env::temp_dir().join(format!("peeko-settings-save-{}", std::process::id()));
    let _restore = RestorePeekoDataDir::set(&data_dir);
    let ctx = egui::Context::default();
    let mut settings = Settings {
        auto_schedule: false,
        wechat_flash_enabled: false,
        weather_enabled: false,
        paw_reduce_motion: true,
        ..Default::default()
    };
    settings.profile.name = "测试进宝".into();
    settings.save_checked().unwrap();
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    let frame = |app: &mut CompanionApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(1080.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| { app.update_frame(ctx, None, false); },
        )
    };
    let focus_name = |app: &mut CompanionApp| {
        app.settings_ui.request_open_section(pawkit::ui::settings_view::SettingsSection::PetProfile);
        frame(app, vec![]);
        frame(app, vec![]);
        let output = frame(app, vec![]);
        let mut labels = Vec::new();
        for shape in output.shapes {
            test_collect_texts_rec(&shape.shape, &mut labels);
        }
        let pos = labels.iter().find(|(text, rect)| {
            text == &app.settings.profile.name && labels.iter().any(|(label, label_rect)| {
                label == "昵称"
                    && rect.min.x >= label_rect.max.x
                    && (rect.center().y - label_rect.center().y).abs() < 8.0
            })
        }).expect("设置应在昵称标签右侧展示输入框").1.center();
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(app, vec![egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
    };
    focus_name(&mut app);
    for text in ["甲", "乙"] {
        frame(&mut app, vec![egui::Event::Text(text.into())]);
        assert!(
            app.settings.profile.name.contains(text),
            "输入={text}, 昵称={:?}, 搜索={:?}, 打开={}",
            app.settings.profile.name, app.settings_ui.search_query, app.settings_ui.open,
        );
        assert_eq!(Settings::load().profile.name, "测试进宝");
    }
    app.execute_command(
        Local::now(),
        StageCommand::SetPawTopPosition { top_x: 0.71, monitor: Some(0) },
    );
    std::thread::sleep(Duration::from_millis(450));
    frame(&mut app, vec![]);
    let saved = Settings::load();
    assert_eq!(saved.profile.name, app.settings.profile.name);
    assert!((saved.paw_top_x - 0.71).abs() < 1e-5);

    frame(&mut app, vec![egui::Event::Text("丙".into())]);
    assert!(app.settings.profile.name.contains('丙'));
    assert_eq!(Settings::load().profile.name, saved.profile.name);
    app.settings_ui.open = false;
    frame(&mut app, vec![]);
    assert_eq!(Settings::load().profile.name, app.settings.profile.name);

    focus_name(&mut app);
    frame(&mut app, vec![egui::Event::Text("丁".into())]);
    assert!(app.settings.profile.name.contains('丁'));
    assert!(!Settings::load().profile.name.contains('丁'));

    app.execute_command(Local::now(), StageCommand::SetStageScalePercent(130));
    assert_eq!(app.settings.stage_scale_percent(), 125);
    app.execute_command(Local::now(), StageCommand::SetStageScalePercent(115));
    assert_eq!(app.settings.stage_scale_percent(), 115);

    // A failed replacement leaves the edit pending for the next quit attempt.
    let settings_path = Settings::path();
    let backup = settings_path.with_extension("test-backup");
    std::fs::rename(&settings_path, &backup).unwrap();
    std::fs::create_dir(&settings_path).unwrap();
    assert!(app.flush_before_exit().is_err());
    std::fs::remove_dir(&settings_path).unwrap();
    std::fs::rename(&backup, &settings_path).unwrap();
    app.flush_before_exit().unwrap();
    let saved = Settings::load();
    assert_eq!(saved.profile.name, app.settings.profile.name);
    assert_eq!(saved.stage_scale_percent(), 115);
}

#[test]
fn settings_navigation_and_search_fit_both_window_sizes() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, PawAnchorMode, Settings, SettingsTheme};
    use pawkit::ui::settings_view::{SettingsBookUi, SETTINGS_PAGE_COUNT};
    use pawkit::ui::settings_window::{SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        ..Settings::default()
    };
    let mut daily = DailyState::load("2026-11-19");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local::now();

    fn collect_text_bounds(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let txt = ts.galley.text();
                let r = ts.visual_bounding_rect();
                if !txt.is_empty() && r.is_finite() {
                    out.push((txt.to_string(), r));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_text_bounds(s, out);
                }
            }
            _ => {}
        }
    }

    let mut ui_book = SettingsBookUi::default();
    ui_book.request_open(Some(4));

    // 1. 验证默认尺寸 (960x680) 与最小尺寸 (820x560) 下全部 5 个分页零水平溢出
    for [w, h] in [SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE] {
        let size_ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&size_ctx);
        for tab in 0..SETTINGS_PAGE_COUNT {
            ui_book.active_tab = tab;
            ui_book.search_query.clear();
            let mut last_shapes = Vec::new();
            for _ in 0..2 {
                let out = size_ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(w, h),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = ui_book.show_if_open(
                            ctx,
                            now,
                            &mut settings,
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
                last_shapes = out.shapes;
            }
            let mut texts = Vec::new();
            for cs in &last_shapes {
                collect_text_bounds(&cs.shape, &mut texts);
            }
            assert!(
                !texts.is_empty(),
                "设置分页 {tab} 在 {w}x{h} 下应正常渲染文字图元"
            );
            for (t, r) in &texts {
                assert!(
                    r.max.x <= w + 2.5,
                    "设置分页 {tab} 在 {w}x{h} 下文字「{t}」发生水平溢出: max.x={} > {w}",
                    r.max.x
                );
            }
            if tab == 4 {
                for label in ["位置与展开", "工具清单", "窗口避让"] {
                    assert!(texts.iter().any(|(text, _)| text == label), "百宝袋目录缺少 {label}");
                }
            }
            if tab == 9 {
                assert!(
                    texts.iter().any(|(text, _)| text == "概览与外观"),
                    "概览与外观页应呈现统一标题"
                );
                assert!(
                    texts.iter().any(|(text, _)| text == "百宝袋主题"),
                    "概览与外观页首屏应包含「百宝袋主题」"
                );
            }
        }
    }

    // 验证「百宝袋显示」完整归属统一的「概览与外观」页并可原地定位展开
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::Capsule);
    let mut cap_shapes = Vec::new();
    for _ in 0..2 {
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
                    ctx,
                    now,
                    &mut settings,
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
        cap_shapes = out.shapes;
    }
    let mut cap_texts = Vec::new();
    for cs in &cap_shapes {
        collect_text_bounds(&cs.shape, &mut cap_texts);
    }
    assert!(
        cap_texts.iter().any(|(text, _)| text == "概览与外观")
            && cap_texts.iter().any(|(text, _)| text == "当前收起时显示的信息"),
        "定位「百宝袋显示」应停留在统一的「概览与外观」页并原地展开详细样式"
    );

    // 搜索显示可点击的目的地（旧词「胶囊」仍作为搜索关键词保留，导向「百宝袋显示」）。
    ui_book.active_tab = 4;
    ui_book.search_query = "百宝袋".into();
    let mut tab4_shapes = Vec::new();
    for _ in 0..2 {
        let full_tab4 = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
                    ctx,
                    now,
                    &mut settings,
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
        tab4_shapes = full_tab4.shapes;
    }
    let mut tab4_texts = Vec::new();
    for cs in &tab4_shapes {
        collect_text_bounds(&cs.shape, &mut tab4_texts);
    }
    for must in ["工具清单", "百宝袋显示"] {
        assert!(
            tab4_texts.iter().any(|(t, _)| t.contains(must)),
            "百宝袋设置卡片应包含「{must}」"
        );
    }
    ui_book.search_query.clear();

    // 2. 八套桌面皮肤集中到主题页，保留跨页搜索和深色作用域隔离。
    settings.settings_theme = SettingsTheme::MochaDark;
    for (q, expected) in [("皮肤", "桌面主题"), ("初樱柔粉", "桌面主题"), ("形态", "形态与摆放"), ("耳机", "无线设备"), ("自动避让", "窗口避让"), ("胶囊", "百宝袋显示"), ("减少动画", "减少动画"), ("ICS", "日历与会前提醒")] {
        ui_book.search_query = q.into();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
                    ctx,
                    now,
                    &mut settings,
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
        assert!(!ctx.style().visuals.dark_mode, "暖咖夜色严禁污染透明桌面根视口");
        let mut labels = Vec::new();
        for shape in &out.shapes {
            collect_text_bounds(&shape.shape, &mut labels);
        }
        assert!(labels.iter().any(|(text, _)| text == expected), "搜索 {q:?} 应找到 {expected:?}");
        assert!(!labels.iter().any(|(text, _)| text == "保存并测试"), "搜索结果只展示导航入口");

    }

    // 3. 关闭设置窗口后再重新打开，之前展开的所有折叠项必须全部收起。
    ui_book.search_query.clear();
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::Calendar);
    assert!(
        ui_book.has_expanded_groups(),
        "深链打开日历设置时应自动展开日历配置区"
    );
    ui_book.open = false;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
            )),
            ..Default::default()
        },
        |ctx| {
            let _ = ui_book.show_if_open(
                ctx,
                now,
                &mut settings,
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
    ui_book.request_open(Some(6));
    assert!(
        !ui_book.has_expanded_groups(),
        "关闭设置页后再次打开，所有已展开项必须自动收起"
    );
}

#[test]
fn settings_pm_plan1_hierarchy_banners_pickers_validation_and_safety() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, DesktopSkinPreset, PawTab, Settings};
    use pawkit::ui::settings_view::SettingsBookUi;

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut daily = DailyState::default();
    let mut settings = Settings::default();
    settings.profile.name = "汤圆".into();
    settings.profile.birthday = "2026/11/25".into(); // 故意非法格式，验证即时报错
    settings.paw_enabled_tabs = vec![PawTab::Music, PawTab::Todo]; // 天气页未加入百宝袋
    settings.desktop_skin = DesktopSkinPreset::FollowDaylight;

    let mut book = SettingsBookUi::default();
    assert_eq!(
        book.new_todo_mask, 0,
        "新建待办默认重复掩码应为单次 (0)，避免临时任务误建为循环任务"
    );

    let run_page = |book: &mut SettingsBookUi,
                    settings: &mut Settings,
                    daily: &mut DailyState,
                    page: usize,
                    query: &str,
                    events: Vec<egui::Event>|
     -> Vec<(String, egui::Rect)> {
        book.open = true;
        book.active_tab = page;
        book.search_query = query.to_owned();
        let mut shapes = Vec::new();
        for pass in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 680.0),
                    )),
                    events: if pass == 0 { events.clone() } else { vec![] },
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
                        &mail_snap,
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
            test_collect_texts_rec(&cs.shape, &mut texts);
        }
        texts
    };

    // 1. 桌宠页：角色排首屏（无陪伴方案），互动动作默认折叠
    let p0 = run_page(&mut book, &mut settings, &mut daily, 0, "", vec![]);
    assert!(
        !p0.iter().any(|(t, _)| t == "陪伴方案"),
        "桌宠页不应再渲染陪伴方案"
    );
    let role_y = p0.iter().find(|(t, _)| t == "角色").expect("桌宠页应渲染桌宠角色").1.top();
    let display_y = p0
        .iter()
        .find(|(t, _)| t == "形态与摆放")
        .expect("桌宠页应渲染形态与摆放")
        .1
        .top();
    assert!(role_y < display_y, "角色应置顶于形态与摆放上方: {role_y} vs {display_y}");
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::PetActions);
    let actions = run_page(&mut book, &mut settings, &mut daily, 0, "", vec![]);
    assert!(
        actions.iter().any(|(t, _)| t.contains("点播 14 种动作")),
        "互动动作应默认收起为折叠抽屉"
    );

    // 1b. 今日行情展开页：保留常驻行情标的，不再渲染涨跌配色口径
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::StockWatch);
    let stock_page = run_page(&mut book, &mut settings, &mut daily, 13, "", vec![]);
    assert!(
        stock_page.iter().any(|(t, _)| t == "常驻行情标的"),
        "今日行情展开后应渲染常驻行情标的"
    );
    assert!(
        !stock_page.iter().any(|(t, _)| t.contains("涨跌配色")),
        "今日行情设置页不应再渲染涨跌配色口径"
    );

    // 2. 爱宠与护理页：合并基本资料 + 日期非法格式即时提示
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::PetProfile);
    let p2 = run_page(&mut book, &mut settings, &mut daily, 2, "", vec![]);
    assert!(p2.iter().any(|(t, _)| t == "基本资料"), "基本资料应归入爱宠与护理页");
    assert!(
        p2.iter().any(|(t, _)| t.contains("YYYY-MM-DD")),
        "非法出生日期应即时提示格式要求"
    );

    // 3. 工具页顶部统一百宝袋入口状态条（天气页当前未启用）
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Weather);
    let p8 = run_page(&mut book, &mut settings, &mut daily, 8, "", vec![]);
    assert!(
        p8.iter().any(|(t, _)| t == "尚未加入百宝袋")
            && p8.iter().any(|(t, _)| t == "加入百宝袋"),
        "未开启的工具页顶部应提示尚未加入百宝袋并提供一键加入按钮"
    );

    // 4. 歌词与日历页提供原生文件/文件夹选择入口
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Lyrics);
    let p5 = run_page(&mut book, &mut settings, &mut daily, 5, "", vec![]);
    assert!(p5.iter().any(|(t, _)| t == "选择文件夹"), "音乐与歌词页应提供选择文件夹按钮");
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Calendar);
    let p6 = run_page(&mut book, &mut settings, &mut daily, 6, "", vec![]);
    assert!(p6.iter().any(|(t, _)| t == "选择 .ics"), "待办与日程页应提供选择 .ics 文件按钮");

    // 5. 外观入口直接落到「概览与外观」页，8 套主题色卡与右侧实时桌面预览常驻展示（无冗余收起预览抽屉）
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::DesktopTheme);
    let p9 = run_page(&mut book, &mut settings, &mut daily, 9, "", vec![]);
    assert!(p9.iter().any(|(t, _)| t == "百宝袋主题"), "概览与外观页应直接展示百宝袋主题卡");
    for preset in pawkit::config::DesktopSkinPreset::ALL {
        assert!(
            p9.iter().any(|(t, _)| t == preset.label()),
            "概览与外观页应直接展示主题「{}」",
            preset.label()
        );
    }
    assert!(
        !p9.iter().any(|(t, _)| t == "收起预览" || t.contains("主题预览与主题包")),
        "概览与外观页不应再渲染冗余的主题预览抽屉入口"
    );

    // 6. 宽泛搜索「提醒」自动切换紧凑目录列表（避免 8 张巨卡刷屏）
    let broad = run_page(&mut book, &mut settings, &mut daily, 0, "提醒", vec![]);
    assert!(
        broad.iter().any(|(t, _)| t == "喝水提醒")
            && broad.iter().any(|(t, _)| t == "提醒与专注")
            && !broad.iter().any(|(t, _)| t == "保存并测试"),
        "宽泛搜索应展示结果及所在分类，不直接呈现编辑控件"
    );

    // 7. 通用设置页：免打扰总览 + 搜索「恢复默认」直达版本与更新并完成内联二次确认（保留个人档案）
    let p11 = run_page(&mut book, &mut settings, &mut daily, 11, "", vec![]);
    assert!(p11.iter().any(|(t, _)| t == "开机启动"));
    assert!(p11.iter().any(|(t, _)| t == "版本与更新"));

    let click_search_about = |book: &mut SettingsBookUi,
                              settings: &mut Settings,
                              daily: &mut DailyState,
                              pos: egui::Pos2|
     -> Vec<(String, egui::Rect)> {
        let _ = run_page(book, settings, daily, 11, "", vec![egui::Event::PointerMoved(pos)]);
        let _ = run_page(
            book,
            settings,
            daily,
            11,
            "",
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
        run_page(
            book,
            settings,
            daily,
            11,
            "",
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        )
    };
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::About);
    let about = run_page(&mut book, &mut settings, &mut daily, 11, "", vec![]);
    assert!(about.iter().any(|(t, _)| t == "关于小兜 · Pawkit"));
    let reset_pos = about
        .iter()
        .rfind(|(t, r)| t == "恢复默认" && r.min.x > 220.0)
        .expect("通用设置应提供恢复默认按钮")
        .1
        .center();
    let armed = click_search_about(&mut book, &mut settings, &mut daily, reset_pos);
    assert!(
        armed.iter().any(|(t, _)| t == "确认恢复？"),
        "点击恢复默认首次应进入内联二次确认状态: {:?}",
        armed.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    assert_eq!(settings.desktop_skin, DesktopSkinPreset::FollowDaylight);
    let confirm_pos = armed.iter().find(|(t, _)| t == "确认恢复？").unwrap().1.center();
    let _ = click_search_about(&mut book, &mut settings, &mut daily, confirm_pos);
    assert_eq!(settings.desktop_skin, DesktopSkinPreset::FluidCloud, "二次确认后应恢复默认皮肤");
    assert_eq!(settings.profile.name, "汤圆", "恢复默认设置必须保留用户的爱宠档案");
}

#[test]
fn mail_otp_long_error_wraps_inside_card_without_horizontal_overflow() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::{MailConnectionPhase, MailProvider, MailStatusSnapshot};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::WeatherPairSnapshot;
    use pawkit::config::{DailyState, Settings};
    use pawkit::ui::settings_view::SettingsBookUi;

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut settings = Settings::default();
    settings.mail_otp.enabled = true;
    settings.mail_otp.provider = MailProvider::Qq;
    settings.mail_otp.email = "123456@qq.com".into();

    // 模拟真实长报错（含用户截图中的原始长错误文案），验证标题栏只显示短徽章且正文完整折行不撑宽页面
    let long_err = "QQ 邮箱提示账号状态异常或 IMAP 未启用。请在邮箱网页版「设置 → 账号与安全」确认已开启 IMAP 并重新生成 16 位授权码；如开启了代理或 VPN，可暂时关闭后重试。";
    let fail_snap = MailStatusSnapshot {
        saved_credential_key: None,
        phase: MailConnectionPhase::Error,
        badge_text: "连接未通过".into(),
        detail_text: long_err.into(),
        status_text: format!("连接测试未通过：{long_err}"),
        test_result: Some(Err(long_err.into())),
        recent_otps: Vec::new(),
        ..Default::default()
    };

    let mut book = SettingsBookUi::default();
    book.request_open_section(pawkit::ui::settings_view::SettingsSection::Mail);

    for (w, h) in [(960.0_f32, 680.0_f32), (820.0_f32, 560.0_f32)] {
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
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
                        &fail_snap,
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
            test_collect_texts_rec(&cs.shape, &mut texts);
        }

        let overflows: Vec<_> = texts
            .iter()
            .filter(|(_, r)| r.max.x > w + 2.5)
            .map(|(t, r)| (t.clone(), r.max.x))
            .collect();
        assert!(
            overflows.is_empty(),
            "邮箱报错状态在 {w}x{h} 下严禁撑宽页面导致横向溢出: {overflows:?}"
        );

        for required in ["邮箱验证码", "连接未通过", "修改连接"] {
            let found = texts.iter().find(|(t, _)| t == required);
            assert!(
                found.is_some_and(|(_, r)| r.max.x <= w + 2.5),
                "{w}x{h} 下「{required}」必须完整可见且不被挤出右侧: {:?}",
                texts.iter().map(|(t, _)| t).collect::<Vec<_>>()
            );
        }
        assert!(
            !texts.iter().any(|(t, _)| t == "试看效果"),
            "设置页中不得再展示「试看效果」按钮"
        );
        assert!(
            texts.iter().any(|(t, _)| t.contains("IMAP") && t.contains("授权码")),
            "{w}x{h} 下卡片正文应折行展示中文排障建议"
        );
    }

    // 校验错选服务商时点击「测试并保存」会就地提示错误且不清空用户刚输入的授权码草稿
    settings.mail_otp.provider = MailProvider::Qq;
    settings.mail_otp.email = "mismatch@163.com".into();
    book.mail_password_draft = "my-draft-secret-16".into();
    let empty_snap = MailStatusSnapshot::default();
    let mut render_mail = |events: Vec<egui::Event>| -> Vec<(String, egui::Rect)> {
        let mut shapes = Vec::new();
        for pass in 0..2 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 680.0),
                    )),
                    events: if pass == 0 { events.clone() } else { vec![] },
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
                        &empty_snap,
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
            test_collect_texts_rec(&cs.shape, &mut texts);
        }
        texts
    };
    let settings_page = render_mail(vec![]);
    let edit_pos = settings_page.iter().find(|(text, _)| text == "修改连接")
        .expect("设置页应提供修改连接入口").1.center();
    for pressed in [true, false] {
        render_mail(vec![
            egui::Event::PointerMoved(edit_pos),
            egui::Event::PointerButton {
                pos: edit_pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    let dialog = render_mail(vec![]);
    for field in ["邮箱类型", "邮箱地址", "邮箱授权码"] {
        assert!(dialog.iter().any(|(text, _)| text == field));
    }
    let test_pos = dialog.iter().find(|(text, _)| text == "测试并保存")
        .expect("连接弹窗应提供测试并保存").1.center();
    let mut after = Vec::new();
    for pressed in [true, false] {
        after = render_mail(vec![
            egui::Event::PointerMoved(test_pos),
            egui::Event::PointerButton {
                pos: test_pos, pressed, button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(
        book.mail_password_draft, "my-draft-secret-16",
        "本地邮箱校验未通过时不应清空用户已输入的授权码草稿"
    );
    assert!(
        after.iter().any(|(t, _)| t.contains("163 邮箱") && t.contains("QQ 邮箱")),
        "服务商与邮箱后缀不匹配时应展示折行校验提示: {:?}",
        after.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
}
