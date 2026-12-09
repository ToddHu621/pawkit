use super::registry;
use super::volume::resolve_app_icon_texture;
use super::*;
use crate::assist::audio_mixer::{AppIconRgba, AudioAppSession, AudioDeviceSnapshot, AudioMixerCommand};
use crate::assist::toolbox_data::{AnniversaryItem, AnniversaryKind, NoteColor, ToolboxTool};
use chrono::TimeZone;

fn grab_all_texts(out: &egui::FullOutput) -> Vec<String> {
    fn grab(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::epaint::Shape::Vec(ch) => ch.iter().for_each(|c| grab(c, out)),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for cs in &out.shapes {
        grab(&cs.shape, &mut texts);
    }
    texts
}

fn find_text_rect(shape: &egui::Shape, label: &str) -> Option<Rect> {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
        egui::Shape::Vec(ch) => ch.iter().find_map(|c| find_text_rect(c, label)),
        _ => None,
    }
}

fn rect_of(out: &egui::FullOutput, label: &str) -> Option<Rect> {
    out.shapes
        .iter()
        .find_map(|cs| find_text_rect(&cs.shape, label))
}

#[test]
fn toolbox_renders_all_four_mini_tools_cleanly_within_bounds() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 11, 30, 14, 30, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let settings = Settings::default();
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.store.add_note(
        "会议要点".into(),
        "确认百宝袋四款实用小工具".into(),
        NoteColor::Amber,
    );
    panel
        .toolbox_state
        .store
        .add_anniversary(AnniversaryItem {
            id: String::new(),
            title: "进宝回家日".into(),
            date: "2024-08-15".into(),
            repeat_yearly: true,
            kind: AnniversaryKind::Pet,
            pinned: true,
            note: String::new(),
        })
        .unwrap();
    panel.set_audio_mixer_snapshot(Arc::new(AudioMixerSnapshot {
        available: true,
        active_device_id: Some("dev-1".into()),
        devices: vec![AudioDeviceSnapshot {
            id: "dev-1".into(),
            full_name: "扬声器 (Realtek USB Audio)".into(),
            title: "扬声器".into(),
            subtitle: "(Realtek USB Audio)".into(),
            is_default: true,
            volume: 0.49,
            muted: false,
            peak: 0.65,
        }],
        apps: vec![
            AudioAppSession {
                device_id: "dev-bt-hfp".into(),
                device_tag: Some("蓝牙免提".into()),
                app_key: "c:\\program files\\tencent\\wechat\\wechat.exe".into(),
                display_name: "微信".into(),
                exe_path: None,
                is_system: false,
                volume: 0.85,
                muted: false,
                peak: 0.58,
                session_count: 1,
                active: true,
                icon: None,
            },
            AudioAppSession {
                device_id: "dev-1".into(),
                device_tag: None,
                app_key: "c:\\program files\\qqmusic\\qqmusic.exe".into(),
                display_name: "QQ音乐".into(),
                exe_path: None,
                is_system: false,
                volume: 0.70,
                muted: false,
                peak: 0.72,
                session_count: 1,
                active: true,
                icon: Some(Arc::new(AppIconRgba {
                    width: 4,
                    height: 4,
                    rgba: vec![255; 64],
                })),
            },
            AudioAppSession {
                device_id: "dev-1".into(),
                device_tag: None,
                app_key: "c:\\program files\\google\\chrome\\chrome.exe".into(),
                display_name: "Chrome".into(),
                exe_path: None,
                is_system: false,
                volume: 0.55,
                muted: false,
                peak: 0.44,
                session_count: 2,
                active: true,
                icon: None,
            },
            AudioAppSession {
                device_id: "dev-1".into(),
                device_tag: None,
                app_key: "__system_sounds__".into(),
                display_name: "系统声音".into(),
                exe_path: None,
                is_system: true,
                volume: 1.0,
                muted: false,
                peak: 0.0,
                session_count: 1,
                active: false,
                icon: None,
            },
        ],
    }));

    let mut daily = DailyState::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 104.0));

    let run_frame =
        |panel: &mut PawPanelState, settings: &Settings, daily: &mut DailyState| -> Vec<String> {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, settings, 14 * 60, false),
                    );
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let body = PawPanelBodyData {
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
                                bag: &bag,
                                unreads_count: 0,
                            };
                            let mut frame_out = PawFrameOutput::default();
                            let _ = panel.render_tab_toolbox(ui, &body, &mut frame_out);
                        });
                },
            );
            grab_all_texts(&out)
        };

    // 1. 默认一级页面（2 行 × 4 列舒展柔彩网格卡）：展示 7 款已安装工具，第 8 格留白，绝不渲染「预留」或「插件管理」
    assert_eq!(panel.toolbox_state.subview, ToolboxSubview::Launcher);
    let launcher_texts = run_frame(&mut panel, &settings, &mut daily);
    for exp in ["音量混音", "秒表", "便签", "纪念日", "每秒收入", "敲木鱼", "截图"] {
        assert!(
            launcher_texts.iter().any(|t| t.contains(exp)),
            "一级 4 列网格页应包含 {exp:?}，实际 {launcher_texts:?}"
        );
    }
    assert!(
        !launcher_texts.iter().any(|t| t.contains("预留")),
        "一级 4 列网格页不应再渲染空占位「预留」: {launcher_texts:?}"
    );
    assert!(
        !launcher_texts.iter().any(|t| t == "插件管理"),
        "「插件管理」已移至顶栏，一级网格不应再渲染它: {launcher_texts:?}"
    );

    // 卸载单个小工具插件（如 toolbox-notes）后，一级 App 网格应立即隐藏它而不影响其余工具
    let mut trimmed_settings = settings.clone();
    trimmed_settings
        .disabled_plugins
        .insert(ToolboxTool::Notes.plugin_id().to_string());
    let trimmed_texts = run_frame(&mut panel, &trimmed_settings, &mut daily);
    assert!(
        !trimmed_texts.iter().any(|t| t == "便签"),
        "移除 toolbox-notes 后一级 App 网格不应再展示便签图标: {trimmed_texts:?}"
    );
    assert!(!trimmed_texts.iter().any(|t| t.contains("预留")));
    assert!(trimmed_texts.iter().any(|t| t.contains("音量混音")));
    assert!(trimmed_texts.iter().any(|t| t.contains("每秒收入")));
    assert!(trimmed_texts.iter().any(|t| t.contains("敲木鱼")));

    // 2. 二级页面（插件管理）：2 列 × 3 行纯图标 + 名称 + 滑动开关（零描述文案、零「安装/移除」按钮文字）
    panel.toolbox_state.open_plugin_manager();
    let mgr_texts = run_frame(&mut panel, &trimmed_settings, &mut daily);
    for exp in [
        "应用音量混音",
        "精准秒表",
        "便签随手记",
        "纪念日与倒数",
        "实时每秒收入",
        "电子敲木鱼",
        "区域截图",
    ] {
        assert!(
            mgr_texts.iter().any(|t| t.contains(exp)),
            "小工具插件管理页应包含 {exp:?}，实际 {mgr_texts:?}"
        );
    }
    for forbidden in ["安装", "移除", "毫秒计时", "天花板", "按月薪", "随手记便签"] {
        assert!(
            !mgr_texts.iter().any(|t| t.contains(forbidden)),
            "插件管理页不应渲染描述详情或旧安装/移除文案 {forbidden:?}，实际 {mgr_texts:?}"
        );
    }

    // 3. 逐个进入 6 款独立小工具二级页验证视觉与文案（音量混音展示全部音频应用含「系统声音」，一页舒适展示 3 行）
    for (tool, expected_texts, forbidden_texts) in [
        (
            ToolboxTool::Volume,
            vec!["扬声器", "总音量", "49%", "微信·蓝牙免提", "QQ音乐", "Chrome", "系统声音"],
            vec!["规则"],
        ),
        (
            ToolboxTool::Stopwatch,
            vec!["就绪", "00:00", ".00", "空格", "启停", "开始", "计次"],
            vec!["百宝袋显示"],
        ),
        (
            ToolboxTool::Notes,
            vec!["便签 1", "+ 新建", "会议要点", "确认百宝袋四款实用小工具"],
            vec![],
        ),
        (
            ToolboxTool::Anniversary,
            vec!["共 1 个重要日子", "+ 添加", "进宝回家日", "还有 258 天"],
            vec!["百宝袋显示"],
        ),
        (
            ToolboxTool::Salary,
            vec!["今日已赚", "计薪中", "改薪", "¥", "/秒", "日薪", "时薪", "小时", "分"],
            vec!["百宝袋显示"],
        ),
        (
            ToolboxTool::Muyu,
            vec!["今日功德", "每次 +1", "自动敲", "音效 开", "清零"],
            vec!["百宝袋显示"],
        ),
    ] {
        panel.toolbox_state.open_tool(tool);
        let texts = run_frame(&mut panel, &settings, &mut daily);
        for exp in expected_texts {
            assert!(
                texts.iter().any(|t| t.contains(exp)),
                "二级工具页 {tool:?} 应渲染 {exp:?}，实际 {texts:?}"
            );
        }
        for bad in forbidden_texts {
            assert!(
                !texts.iter().any(|t| t.contains(bad)),
                "二级工具页 {tool:?} 正文不应渲染 {bad:?}，实际 {texts:?}"
            );
        }
    }

    // 4. 验证每秒收入内联薪资设置卡 + step_back 逐层返回（薪资设置 -> 每秒收入 -> App 桌面）
    panel.toolbox_state.open_tool(ToolboxTool::Salary);
    panel.toolbox_state.salary_settings_open = true;
    let salary_cfg_texts = run_frame(&mut panel, &settings, &mut daily);
    for exp in ["月薪", "保存", "加班继续计薪", "百宝袋显示"] {
        assert!(
            salary_cfg_texts.iter().any(|t| t.contains(exp)),
            "每秒收入薪资设置页应包含 {exp:?}，实际 {salary_cfg_texts:?}"
        );
    }
    assert!(
        !salary_cfg_texts.iter().any(|t| t.contains("胶囊常驻")),
        "薪资设置页旧文案「胶囊常驻」应统一替换为「百宝袋显示」: {salary_cfg_texts:?}"
    );
    assert!(panel.toolbox_state.step_back());
    assert!(!panel.toolbox_state.salary_settings_open);
    assert_eq!(
        panel.toolbox_state.subview,
        ToolboxSubview::Tool(ToolboxTool::Salary)
    );
    assert!(panel.toolbox_state.step_back());
    assert_eq!(panel.toolbox_state.subview, ToolboxSubview::Launcher);

    // 5. 验证音量二级页的内联规则设置面板（3 种算法 + 4 动作解除静音 + 上限天花板保护 + 底部「完成」）
    panel.toolbox_state.open_tool(ToolboxTool::Volume);
    panel.toolbox_state.volume_settings_open = true;
    let rule_texts = run_frame(&mut panel, &settings, &mut daily);
    for exp in [
        "百分比",
        "对数刻度",
        "固定 dB",
        "音量键",
        "应用音量",
        "滚轮",
        "面板滑条",
        "上限保护",
        "完成",
    ] {
        assert!(
            rule_texts.iter().any(|t| t.contains(exp)),
            "音量规则设置页应包含 {exp:?}，实际 {rule_texts:?}"
        );
    }

    assert!(panel.toolbox_state.step_back());
    assert!(!panel.toolbox_state.volume_settings_open);
    assert_eq!(
        panel.toolbox_state.subview,
        ToolboxSubview::Tool(ToolboxTool::Volume)
    );
    assert!(panel.toolbox_state.step_back());
    assert_eq!(panel.toolbox_state.subview, ToolboxSubview::Launcher);
}

#[test]
fn toolbox_ux_upgrades_four_col_launcher_playing_only_mixer_and_switch_plugin_mgr() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 12, 1, 14, 30, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let mut daily = DailyState::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 104.0));

    let run_ui = |panel: &mut PawPanelState,
                  settings: &Settings,
                  daily: &mut DailyState,
                  events: Vec<egui::Event>|
     -> (egui::FullOutput, PawFrameOutput) {
        let mut frame_out = PawFrameOutput::default();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                set_active_drawer_scale(ctx, 1.0);
                set_desktop_skin(
                    ctx,
                    resolve_effective_desktop_skin(ctx, settings, 14 * 60, false),
                );
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let body = PawPanelBodyData {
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
                            bag: &bag,
                            unreads_count: 0,
                        };
                        let _ = panel.render_tab_toolbox(ui, &body, &mut frame_out);
                    });
            },
        );
        (out, frame_out)
    };

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;

    // ── Upgrade #1: 4 列启动器，8 工具填满 2×4 网格，<=4 工具排成居中单行，全程零「预留」 ──
    let (out_8, _) = run_ui(&mut panel, &settings, &mut daily, vec![]);
    let r_vol = rect_of(&out_8, "音量混音").expect("row 0 col 0");
    let r_sw = rect_of(&out_8, "秒表").expect("row 0 col 1");
    let r_notes = rect_of(&out_8, "便签").expect("row 0 col 2");
    let r_anniv = rect_of(&out_8, "纪念日").expect("row 0 col 3");
    let r_sal = rect_of(&out_8, "每秒收入").expect("row 1 col 0");
    let r_muyu = rect_of(&out_8, "敲木鱼").expect("row 1 col 1");
    let r_shot = rect_of(&out_8, "截图").expect("row 1 col 2");
    let r_pin = rect_of(&out_8, "窗口图钉").expect("row 1 col 3");
    assert!(rect_of(&out_8, "预留").is_none());
    // 第 1 行 4 列共线且自左向右递增
    assert!((r_vol.center().y - r_sw.center().y).abs() < 2.0);
    assert!((r_sw.center().y - r_notes.center().y).abs() < 2.0);
    assert!((r_notes.center().y - r_anniv.center().y).abs() < 2.0);
    assert!(r_vol.center().x < r_sw.center().x);
    assert!(r_sw.center().x < r_notes.center().x);
    assert!(r_notes.center().x < r_anniv.center().x);
    // 第 2 行 4 列共线且严格对齐第 1 行 4 列
    assert!((r_sal.center().y - r_muyu.center().y).abs() < 2.0);
    assert!((r_muyu.center().y - r_shot.center().y).abs() < 2.0);
    assert!((r_shot.center().y - r_pin.center().y).abs() < 2.0);
    assert!(
        r_sal.center().y > r_vol.center().y + 30.0,
        "第 5 个工具「每秒收入」应换行到第 2 行（2×4 布局）"
    );
    assert!((r_sal.center().x - r_vol.center().x).abs() < 4.0);
    assert!((r_muyu.center().x - r_sw.center().x).abs() < 4.0);
    assert!((r_shot.center().x - r_notes.center().x).abs() < 4.0);
    assert!((r_pin.center().x - r_anniv.center().x).abs() < 4.0);
    assert_eq!(
        grab_all_texts(&out_8).len(),
        8,
        "2×4 启动器应完整渲染 8 个已安装工具标签"
    );

    // 仅安装 4 个工具时居中展示单行，且无「预留」
    let mut four_settings = settings.clone();
    for &t in &ToolboxTool::ALL[4..] {
        four_settings
            .disabled_plugins
            .insert(t.plugin_id().to_string());
    }
    let (out_4, _) = run_ui(&mut panel, &four_settings, &mut daily, vec![]);
    let r4_vol = rect_of(&out_4, "音量混音").expect("single-row col 0");
    let r4_sw = rect_of(&out_4, "秒表").expect("single-row col 1");
    let r4_notes = rect_of(&out_4, "便签").expect("single-row col 2");
    let r4_anniv = rect_of(&out_4, "纪念日").expect("single-row col 3");
    assert!(rect_of(&out_4, "预留").is_none());
    assert!((r4_vol.center().y - r4_sw.center().y).abs() < 2.0);
    assert!((r4_sw.center().y - r4_notes.center().y).abs() < 2.0);
    assert!((r4_notes.center().y - r4_anniv.center().y).abs() < 2.0);
    assert!(
        r4_vol.center().y > r_vol.center().y + 10.0,
        "仅 4 个工具时单行应纵向居中排布，避免挤在顶行"
    );

    // ── Upgrade #2: 音量混音展示全部音频应用（含空闲应用），且一页精确舒适展示 3 行，4+ 应用可滚动 ──
    let make_session = |key: &str, name: &str, active: bool, muted: bool, peak: f32| AudioAppSession {
        device_id: "dev-1".into(),
        device_tag: None,
        app_key: key.into(),
        display_name: name.into(),
        exe_path: None,
        is_system: false,
        volume: 0.7,
        muted,
        peak,
        session_count: 1,
        active,
        icon: None,
    };
    let dev = AudioDeviceSnapshot {
        id: "dev-1".into(),
        full_name: "扬声器".into(),
        title: "扬声器".into(),
        subtitle: String::new(),
        is_default: true,
        volume: 0.6,
        muted: false,
        peak: 0.3,
    };
    panel.set_audio_mixer_snapshot(Arc::new(AudioMixerSnapshot {
        available: true,
        active_device_id: Some("dev-1".into()),
        devices: vec![dev.clone()],
        apps: vec![
            make_session("music.exe", "正在播音乐", true, false, 0.4),
            make_session("idle_a.exe", "空闲静默应用", false, false, 0.0),
            make_session("muted_live.exe", "静音但在播", true, true, 0.0),
            make_session("idle_b.exe", "第四行滚动应用", false, false, 0.0),
        ],
    }));
    panel.toolbox_state.open_tool(ToolboxTool::Volume);
    let (vol_mixed_out, _) = run_ui(&mut panel, &settings, &mut daily, vec![]);
    let vol_mixed_texts = grab_all_texts(&vol_mixed_out);
    for expected in ["正在播音乐", "空闲静默应用", "静音但在播", "第四行滚动应用"] {
        assert!(
            vol_mixed_texts.iter().any(|t| t == expected),
            "音量混音应保留展示全部音频会话 {expected:?}，实际 {vol_mixed_texts:?}"
        );
    }
    let r_row0 = rect_of(&vol_mixed_out, "正在播音乐").expect("row 0");
    let r_row1 = rect_of(&vol_mixed_out, "空闲静默应用").expect("row 1");
    let r_row2 = rect_of(&vol_mixed_out, "静音但在播").expect("row 2");
    let r_row3 = rect_of(&vol_mixed_out, "第四行滚动应用").expect("row 3");
    let step01 = r_row1.center().y - r_row0.center().y;
    let step12 = r_row2.center().y - r_row1.center().y;
    assert!(
        step01 >= 20.0 && (step01 - step12).abs() < 1.0,
        "音量混音每页应按 3 行等距舒适排布: step01={step01:.2}, step12={step12:.2}"
    );
    assert!(
        r_row3.center().y - r_row0.center().y >= step01 * 2.9,
        "第 4 行应排在首屏 3 行之下通过滚动查看"
    );

    // 无任何音频会话时展示空态提示，同时顶部主设备条仍可交互展示
    panel.set_audio_mixer_snapshot(Arc::new(AudioMixerSnapshot {
        available: true,
        active_device_id: Some("dev-1".into()),
        devices: vec![dev],
        apps: vec![],
    }));
    let (vol_idle_out, _) = run_ui(&mut panel, &settings, &mut daily, vec![]);
    let vol_idle_texts = grab_all_texts(&vol_idle_out);
    assert!(
        vol_idle_texts
            .iter()
            .any(|t| t == "暂无发声应用，播放音乐、视频或语音通话时将自动列出"),
        "无音频应用时应显示提示，实际 {vol_idle_texts:?}"
    );
    assert!(vol_idle_texts.iter().any(|t| t == "扬声器"));
    assert!(vol_idle_texts.iter().any(|t| t == "总音量"));

    // ── Upgrade #3: 插件管理 2×3 极简网格，零描述文案，点击滑动开关发射 SetPluginEnabled ──
    settings
        .disabled_plugins
        .insert(ToolboxTool::Stopwatch.plugin_id().to_string());
    panel.toolbox_state.open_plugin_manager();
    let (pm_out, _) = run_ui(&mut panel, &settings, &mut daily, vec![]);
    let pm_texts = grab_all_texts(&pm_out);
    assert_eq!(
        pm_texts.len(),
        ToolboxTool::ALL.len(),
        "插件管理页应仅渲染 6 个工具名，零额外描述/按钮文字，实际 {pm_texts:?}"
    );
    let r_pm_vol = rect_of(&pm_out, "应用音量混音").expect("col 0 row 0");
    let r_pm_sw = rect_of(&pm_out, "精准秒表").expect("col 1 row 0");
    let r_pm_notes = rect_of(&pm_out, "便签随手记").expect("col 0 row 1");
    assert!(
        (r_pm_vol.center().y - r_pm_sw.center().y).abs() < 2.0,
        "2 列布局下前两个工具应位于同一行"
    );
    assert!(
        r_pm_sw.left() > screen.center().x,
        "第 2 个工具应位于右列"
    );
    assert!(
        r_pm_notes.center().y > r_pm_vol.center().y + 20.0,
        "第 3 个工具应位于第 2 行左列"
    );

    // 点击「应用音量混音」右侧的滑动开关（左列右缘内侧）应发出禁用命令
    let vol_switch_pos = Pos2::new(screen.center().x - 24.0, r_pm_vol.center().y);
    let _ = run_ui(
        &mut panel,
        &settings,
        &mut daily,
        vec![
            egui::Event::PointerMoved(vol_switch_pos),
            egui::Event::PointerButton {
                pos: vol_switch_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (_, disable_out) = run_ui(
        &mut panel,
        &settings,
        &mut daily,
        vec![
            egui::Event::PointerMoved(vol_switch_pos),
            egui::Event::PointerButton {
                pos: vol_switch_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        disable_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::SetPluginEnabled { plugin_id, enabled: false }
                if plugin_id == ToolboxTool::Volume.plugin_id()
        )),
        "点击已启用工具的滑动开关应发出 SetPluginEnabled(false)，实际 {:?}",
        disable_out.commands
    );

    // 点击「精准秒表」右侧的滑动开关（右列右缘内侧）应发出启用命令
    let sw_switch_pos = Pos2::new(screen.right() - 24.0, r_pm_sw.center().y);
    let _ = run_ui(
        &mut panel,
        &settings,
        &mut daily,
        vec![
            egui::Event::PointerMoved(sw_switch_pos),
            egui::Event::PointerButton {
                pos: sw_switch_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (_, enable_out) = run_ui(
        &mut panel,
        &settings,
        &mut daily,
        vec![
            egui::Event::PointerMoved(sw_switch_pos),
            egui::Event::PointerButton {
                pos: sw_switch_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        enable_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::SetPluginEnabled { plugin_id, enabled: true }
                if plugin_id == ToolboxTool::Stopwatch.plugin_id()
        )),
        "点击已关闭工具的滑动开关应发出 SetPluginEnabled(true)，实际 {:?}",
        enable_out.commands
    );

    // 验证静态注册表契约与 sizing 子状态无位冲突
    let mut seen_substates = std::collections::BTreeSet::new();
    let mut tb = ToolboxUiState::default();
    assert!(seen_substates.insert(tb.size_substate_low_byte()));
    tb.open_plugin_manager();
    assert!(seen_substates.insert(tb.size_substate_low_byte()));
    for tool in ToolboxTool::ALL {
        assert_eq!(registry::handler(tool).tool(), tool);
        tb.open_tool(tool);
        assert!(seen_substates.insert(tb.size_substate_low_byte()));
    }
    tb.open_tool(ToolboxTool::Volume);
    tb.volume_settings_open = true;
    assert!(seen_substates.insert(tb.size_substate_low_byte()));
    tb.open_tool(ToolboxTool::Salary);
    tb.salary_settings_open = true;
    assert!(seen_substates.insert(tb.size_substate_low_byte()));
}

#[test]
fn toolbox_secondary_views_own_wheel_and_never_flip_panel_tab() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 11, 30, 14, 30, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    settings.paw_enabled_tabs = vec![PawTab::Music, PawTab::Toolbox, PawTab::Todo];
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
    let mut daily = DailyState::default();

    let make_app = |key: &str, name: &str, vol: f32| AudioAppSession {
        device_id: "dev-1".into(),
        device_tag: None,
        app_key: key.into(),
        display_name: name.into(),
        exe_path: None,
        is_system: false,
        volume: vol,
        muted: false,
        peak: 0.35,
        session_count: 1,
        active: true,
        icon: None,
    };

    let mut panel = PawPanelState {
        open: true,
        panel_t: 1.0,
        active_tab: PawTab::Toolbox,
        ..Default::default()
    };
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.store.add_note(
        "滚轮回归".into(),
        "确认二级页面滚动不切走百宝袋页签".into(),
        NoteColor::Sky,
    );
    panel
        .toolbox_state
        .store
        .add_anniversary(AnniversaryItem {
            id: String::new(),
            title: "测试纪念日".into(),
            date: "2024-08-15".into(),
            repeat_yearly: true,
            kind: AnniversaryKind::Pet,
            pinned: true,
            note: String::new(),
        })
        .unwrap();
    panel.toolbox_state.stopwatch.start_or_pause();
    panel.toolbox_state.stopwatch.record_lap();
    panel.toolbox_state.stopwatch.record_lap();
    panel.toolbox_state.stopwatch.start_or_pause();
    panel.set_audio_mixer_snapshot(Arc::new(AudioMixerSnapshot {
        available: true,
        active_device_id: Some("dev-1".into()),
        devices: vec![AudioDeviceSnapshot {
            id: "dev-1".into(),
            full_name: "扬声器".into(),
            title: "扬声器".into(),
            subtitle: String::new(),
            is_default: true,
            volume: 0.55,
            muted: false,
            peak: 0.4,
        }],
        apps: vec![
            make_app("netease.exe", "网易云音乐", 0.8),
            make_app("chatgpt.exe", "ChatGPT", 0.6),
            make_app("chrome.exe", "Chrome", 0.5),
            make_app("wechat.exe", "微信", 0.9),
        ],
    }));

    let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 260.0));
    let anchor_pos = Pos2::new(240.0, 20.0);
    let mut clock_s = 1.0_f64;

    let mut run_panel =
        |panel: &mut PawPanelState, ptr: Pos2, wheel_y: f32| -> (Rect, bool, PawFrameOutput) {
            clock_s += 0.25;
            let mut events = vec![egui::Event::PointerMoved(ptr)];
            if wheel_y.abs() > 0.01 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, wheel_y),
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut close_now = false;
            let mut frame_out = PawFrameOutput::default();
            let mut panel_rect = Rect::NOTHING;
            let mut wheel_owned = false;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(stage_bounds),
                    time: Some(clock_s),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, &settings, 14 * 60, false),
                    );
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
                    panel_rect = panel.render_panel_area(
                        ctx,
                        stage_bounds,
                        anchor_pos,
                        egui::Align2::CENTER_TOP,
                        420.0,
                        178.0,
                        1.0,
                        &style,
                        None,
                        None,
                        false,
                        body,
                        &mut close_now,
                        &mut frame_out,
                        None,
                    );
                    wheel_owned = super::super::is_panel_wheel_owned(ctx);
                },
            );
            (panel_rect, wheel_owned, frame_out)
        };

    let (panel_rect, _, _) = run_panel(&mut panel, Pos2::new(240.0, 100.0), 0.0);
    let body_center = Pos2::new(panel_rect.center().x, panel_rect.top() + 92.0);

    type SecondaryCase = (&'static str, fn(&mut ToolboxUiState));
    let secondary_cases: [SecondaryCase; 9] = [
        ("VolumeMixer(4+apps)", |tb| tb.open_tool(ToolboxTool::Volume)),
        ("VolumeRules", |tb| {
            tb.open_tool(ToolboxTool::Volume);
            tb.volume_settings_open = true;
        }),
        ("StopwatchLaps", |tb| tb.open_tool(ToolboxTool::Stopwatch)),
        ("Notes", |tb| tb.open_tool(ToolboxTool::Notes)),
        ("Anniversaries", |tb| tb.open_tool(ToolboxTool::Anniversary)),
        ("Salary", |tb| tb.open_tool(ToolboxTool::Salary)),
        ("SalarySettings", |tb| {
            tb.open_tool(ToolboxTool::Salary);
            tb.salary_settings_open = true;
        }),
        ("Muyu", |tb| tb.open_tool(ToolboxTool::Muyu)),
        ("ManagePlugins", |tb| tb.open_plugin_manager()),
    ];

    for (label, setup) in secondary_cases {
        panel.active_tab = PawTab::Toolbox;
        setup(&mut panel.toolbox_state);
        let _ = run_panel(&mut panel, body_center, 0.0);
        let (_, wheel_owned, _) = run_panel(&mut panel, body_center, -48.0);
        assert!(
            wheel_owned,
            "小工具二级页 {label} 正文悬停时必须声明 is_panel_wheel_owned == true"
        );
        assert_eq!(
            panel.active_tab,
            PawTab::Toolbox,
            "小工具二级页 {label} 正文滚动绝不能误切走百宝袋主分页"
        );
    }

    // 音量混音超过 3 个播放中应用时，悬停任意应用滑条滚动必须平滑滚列表，不得误发 StepAppVolume
    panel.active_tab = PawTab::Toolbox;
    panel.toolbox_state.open_tool(ToolboxTool::Volume);
    let app_slider_pos = Pos2::new(panel_rect.center().x + 26.0, panel_rect.top() + 81.5);
    let _ = run_panel(&mut panel, app_slider_pos, 0.0);
    let (_, owned_on_slider, out_slider) = run_panel(&mut panel, app_slider_pos, -48.0);
    assert!(owned_on_slider);
    assert_eq!(panel.active_tab, PawTab::Toolbox);
    assert!(
        !out_slider.commands.iter().any(|cmd| matches!(
            cmd,
            StageCommand::AudioMixer(AudioMixerCommand::StepAppVolume { .. })
        )),
        "4+ 应用溢出列表下悬停应用滑条滚轮应滚动列表而非误调应用音量: {:?}",
        out_slider.commands
    );

    // 悬停面板顶栏滚动仍可正常翻页
    let top_hdr_pos = Pos2::new(panel_rect.center().x, panel_rect.top() + 14.0);
    let _ = run_panel(&mut panel, top_hdr_pos, 0.0);
    let _ = run_panel(&mut panel, top_hdr_pos, -48.0);
    assert_ne!(
        panel.active_tab,
        PawTab::Toolbox,
        "顶栏滚动仍应正常切换百宝袋分页"
    );
}

#[test]
fn legacy_settings_migration_auto_adds_toolbox_tab_once() {
    let legacy = r#"{"paw_enabled_tabs":["Music","Todo"],"ai_quota_tab_migrated_v1":true,"wireless_tab_migrated_v1":true}"#;
    let mut s: Settings = serde_json::from_str(legacy).unwrap();
    assert!(!s.paw_enabled_tabs.contains(&PawTab::Toolbox));
    assert!(s.migrate_legacy());
    assert!(s.paw_enabled_tabs.contains(&PawTab::Toolbox));
    assert!(s.toolbox_tab_migrated_v1);
    s.paw_enabled_tabs.retain(|&t| t != PawTab::Toolbox);
    assert!(!s.migrate_legacy());
    assert!(!s.paw_enabled_tabs.contains(&PawTab::Toolbox));
}

#[test]
fn resolve_app_icon_texture_caches_without_deadlock_and_rejects_invalid_rgba() {
    let ctx = egui::Context::default();
    let valid = AppIconRgba {
        width: 4,
        height: 4,
        rgba: vec![255; 64],
    };
    let first = resolve_app_icon_texture(&ctx, "app::qqmusic", &valid)
        .expect("valid RGBA icon should upload texture without deadlocking");
    let second = resolve_app_icon_texture(&ctx, "app::qqmusic", &valid)
        .expect("cached texture lookup should succeed");
    assert_eq!(first, second);

    let bad_len = AppIconRgba {
        width: 4,
        height: 4,
        rgba: vec![255; 12],
    };
    assert!(resolve_app_icon_texture(&ctx, "app::broken", &bad_len).is_none());

    let zero_dim = AppIconRgba {
        width: 0,
        height: 4,
        rgba: vec![],
    };
    assert!(resolve_app_icon_texture(&ctx, "app::zero", &zero_dim).is_none());
}

#[test]
fn toolbox_capsule_pin_helpers_and_salary_draft_preserve_show_in_capsule() {
    let mut tb = ToolboxUiState {
        store_loaded: true,
        ..Default::default()
    };
    assert!(ToolboxUiState::supports_capsule_pin(ToolboxTool::Salary));
    assert!(ToolboxUiState::supports_capsule_pin(ToolboxTool::Stopwatch));
    assert!(ToolboxUiState::supports_capsule_pin(ToolboxTool::Muyu));
    assert!(ToolboxUiState::supports_capsule_pin(
        ToolboxTool::Anniversary
    ));
    assert!(!ToolboxUiState::supports_capsule_pin(ToolboxTool::Volume));
    assert!(!ToolboxUiState::supports_capsule_pin(ToolboxTool::Notes));

    for tool in [
        ToolboxTool::Salary,
        ToolboxTool::Stopwatch,
        ToolboxTool::Muyu,
        ToolboxTool::Anniversary,
    ] {
        assert!(!tb.is_pinned_in_capsule(tool));
        assert!(tb.toggle_pinned_in_capsule(tool));
        assert!(tb.is_pinned_in_capsule(tool));
        tb.set_pinned_in_capsule(tool, false);
        assert!(!tb.is_pinned_in_capsule(tool));
    }
    assert!(!tb.toggle_pinned_in_capsule(ToolboxTool::Volume));
    assert!(!tb.is_pinned_in_capsule(ToolboxTool::Volume));

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 11, 30, 14, 30, 0)
        .single()
        .unwrap();
    let settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let mut daily = DailyState::default();

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;
    panel
        .toolbox_state
        .set_pinned_in_capsule(ToolboxTool::Salary, true);
    panel.toolbox_state.open_tool(ToolboxTool::Salary);
    panel.toolbox_state.salary_settings_open = true;

    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 104.0));
    let mut run_salary_cfg =
        |panel: &mut PawPanelState, events: Vec<egui::Event>| -> egui::FullOutput {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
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
                            let mut frame_out = PawFrameOutput::default();
                            let _ = panel.render_tab_toolbox(ui, &body, &mut frame_out);
                        });
                },
            )
        };

    let first = run_salary_cfg(&mut panel, vec![]);
    panel
        .toolbox_state
        .salary_draft
        .as_mut()
        .expect("draft initialized")
        .monthly_salary = "28000".into();

    fn find_btn(shape: &egui::Shape, label: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).center())
            }
            egui::Shape::Vec(ch) => ch.iter().find_map(|c| find_btn(c, label)),
            _ => None,
        }
    }
    let save_pos = first
        .shapes
        .iter()
        .find_map(|cs| find_btn(&cs.shape, "保存"))
        .expect("应渲染「保存」按钮");

    for pressed in [true, false] {
        let _ = run_salary_cfg(
            &mut panel,
            vec![
                egui::Event::PointerMoved(save_pos),
                egui::Event::PointerButton {
                    pos: save_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }

    assert!(!panel.toolbox_state.salary_settings_open);
    assert_eq!(panel.toolbox_state.store.salary.monthly_salary, 28_000.0);
    assert!(
        panel.toolbox_state.store.salary.show_in_capsule,
        "保存薪资配置后绝不能重置 show_in_capsule"
    );
}

#[test]
fn toolbox_in_page_controls_work_and_muyu_full_stage_clicks_cleanly() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 12, 1, 14, 21, 0)
        .single()
        .unwrap();
    let settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let mut daily = DailyState::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 104.0));

    let run_ui = |panel: &mut PawPanelState,
                  daily: &mut DailyState,
                  events: Vec<egui::Event>|
     -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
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
                        let body = PawPanelBodyData {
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
                            bag: &bag,
                            unreads_count: 0,
                        };
                        let mut frame_out = PawFrameOutput::default();
                        let _ = panel.render_tab_toolbox(ui, &body, &mut frame_out);
                    });
            },
        )
    };

    let click_at = |panel: &mut PawPanelState, daily: &mut DailyState, pos: Pos2| {
        for pressed in [true, false] {
            let _ = run_ui(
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

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;
    panel.set_audio_mixer_snapshot(Arc::new(AudioMixerSnapshot {
        available: true,
        active_device_id: Some("dev-1".into()),
        devices: vec![AudioDeviceSnapshot {
            id: "dev-1".into(),
            full_name: "蓝牙耳机 (AirPods Pro)".into(),
            title: "蓝牙耳机".into(),
            subtitle: "(AirPods Pro)".into(),
            is_default: true,
            volume: 0.5,
            muted: false,
            peak: 0.2,
        }],
        apps: vec![
            AudioAppSession {
                device_id: "dev-1".into(),
                device_tag: None,
                app_key: "qq.exe".into(),
                display_name: "QQ".into(),
                exe_path: None,
                is_system: false,
                volume: 0.6,
                muted: false,
                peak: 0.1,
                session_count: 1,
                active: true,
                icon: None,
            },
            AudioAppSession {
                device_id: "dev-1".into(),
                device_tag: None,
                app_key: "wechat.exe".into(),
                display_name: "微信".into(),
                exe_path: None,
                is_system: false,
                volume: 0.8,
                muted: false,
                peak: 0.1,
                session_count: 1,
                active: true,
                icon: None,
            },
        ],
    }));

    // 1. 每秒收入
    panel.toolbox_state.open_tool(ToolboxTool::Salary);
    let sal_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&sal_out, "百宝袋显示").is_none());
    let sal_cfg_r = rect_of(&sal_out, "改薪").expect("每秒收入页内应渲染「改薪」");
    assert!(sal_cfg_r.right() <= screen.right());
    click_at(&mut panel, &mut daily, sal_cfg_r.center());
    assert!(panel.toolbox_state.salary_settings_open);

    // 2. 敲木鱼
    panel.toolbox_state.open_tool(ToolboxTool::Muyu);
    panel.toolbox_state.store.muyu.sound_enabled = true;
    assert_eq!(panel.toolbox_state.store.muyu.today_count, 0);
    let muyu_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&muyu_out, "百宝袋显示").is_none());
    let merit_r = rect_of(&muyu_out, "今日功德").expect("敲木鱼右卡应渲染「今日功德」");
    assert!(merit_r.left() > 160.0);
    click_at(&mut panel, &mut daily, Pos2::new(24.0, 16.0));
    assert_eq!(panel.toolbox_state.store.muyu.today_count, 1);
    click_at(&mut panel, &mut daily, Pos2::new(88.0, 56.0));
    assert_eq!(panel.toolbox_state.store.muyu.today_count, 2);

    let phrase_r = rect_of(&muyu_out, "每次 +1 ▾").expect("默认文案胶囊应显示「每次 +1 ▾」");
    click_at(&mut panel, &mut daily, phrase_r.center());
    assert_eq!(panel.toolbox_state.store.muyu.phrase(), "Bug -1");

    let auto_r = rect_of(&muyu_out, "自动敲").expect("右卡应渲染「自动敲」");
    click_at(&mut panel, &mut daily, auto_r.center());
    assert!(panel.toolbox_state.muyu_auto_enabled);
    panel.toolbox_state.muyu_auto_enabled = false;

    let snd_r = rect_of(&muyu_out, "音效 开").expect("音效开启时应渲染「音效 开」");
    click_at(&mut panel, &mut daily, snd_r.center());
    assert!(!panel.toolbox_state.store.muyu.sound_enabled);

    let rst_r = rect_of(&muyu_out, "清零").expect("右卡右下角应渲染「清零」");
    click_at(&mut panel, &mut daily, rst_r.center());
    assert_eq!(panel.toolbox_state.store.muyu.today_count, 0);

    // 3. 秒表
    panel.toolbox_state.open_tool(ToolboxTool::Stopwatch);
    let sw_idle_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&sw_idle_out, "就绪").is_some());
    assert!(rect_of(&sw_idle_out, "00:00").is_some());
    assert!(rect_of(&sw_idle_out, ".00").is_some());
    assert!(rect_of(&sw_idle_out, "空格").is_some());
    assert!(rect_of(&sw_idle_out, "开始").is_some());
    assert!(rect_of(&sw_idle_out, "计次").is_some());
    let _ = run_ui(
        &mut panel,
        &mut daily,
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(panel.toolbox_state.stopwatch.running, "秒表应支持空格键启停");
    panel.toolbox_state.stopwatch.record_lap();
    panel.toolbox_state.stopwatch.start_or_pause();
    let sw_laps_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&sw_laps_out, "百宝袋显示").is_none());
    let sw_copy_r = rect_of(&sw_laps_out, "复制").expect("有计次时秒表顶栏应渲染「复制」");
    click_at(&mut panel, &mut daily, sw_copy_r.center());
    assert_eq!(
        panel.toolbox_state.active_copy_feedback(),
        Some("已复制 ✓")
    );

    // 4. 纪念日
    panel.toolbox_state.open_tool(ToolboxTool::Anniversary);
    let anniv_empty_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&anniv_empty_out, "+ 添加纪念日").is_some());
    assert!(rect_of(&anniv_empty_out, "百宝袋显示").is_none());
    panel
        .toolbox_state
        .store
        .add_anniversary(AnniversaryItem {
            id: String::new(),
            title: "项目发布日".into(),
            date: "2026-12-20".into(),
            repeat_yearly: false,
            kind: AnniversaryKind::Love,
            pinned: true,
            note: String::new(),
        })
        .unwrap();
    let anniv_list_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&anniv_list_out, "百宝袋显示").is_none());
    assert!(rect_of(&anniv_list_out, "共 1 个重要日子").is_some());
    let anniv_add_r = rect_of(&anniv_list_out, "+ 添加").expect("纪念日列表顶部应渲染「+ 添加」");
    click_at(&mut panel, &mut daily, anniv_add_r.center());
    assert!(panel.toolbox_state.anniversary_composer.is_some());

    // 5. 便签
    panel
        .toolbox_state
        .store
        .add_note("初始便签".into(), "内容".into(), NoteColor::Default);
    panel.toolbox_state.open_tool(ToolboxTool::Notes);
    let notes_out = run_ui(&mut panel, &mut daily, vec![]);
    let note_add_r = rect_of(&notes_out, "+ 新建").expect("便签左栏顶部应渲染「+ 新建」");
    click_at(&mut panel, &mut daily, note_add_r.center());
    assert_eq!(panel.toolbox_state.store.notes.len(), 2);

    // 6. 音量混音：主设备条与应用行滑条严格同列对齐，音量规则页「完成」可返回混音页
    panel.toolbox_state.open_tool(ToolboxTool::Volume);
    let vol_out = run_ui(&mut panel, &mut daily, vec![]);
    assert!(rect_of(&vol_out, "规则").is_none());
    let mut tracks_by_y: std::collections::BTreeMap<i32, Rect> = std::collections::BTreeMap::new();
    fn collect_tracks(shape: &egui::Shape, out: &mut std::collections::BTreeMap<i32, Rect>) {
        match shape {
            egui::Shape::Rect(r)
                if (r.rect.height() - 4.2).abs() < 0.3 && r.rect.width() > 80.0 =>
            {
                let y_key = (r.rect.top() * 10.0).round() as i32;
                out.entry(y_key)
                    .and_modify(|cur| {
                        if r.rect.width() > cur.width() {
                            *cur = r.rect;
                        }
                    })
                    .or_insert(r.rect);
            }
            egui::Shape::Vec(ch) => ch.iter().for_each(|c| collect_tracks(c, out)),
            _ => {}
        }
    }
    for cs in &vol_out.shapes {
        collect_tracks(&cs.shape, &mut tracks_by_y);
    }
    let slider_tracks: Vec<Rect> = tracks_by_y.into_values().collect();
    assert_eq!(
        slider_tracks.len(),
        3,
        "主设备条与 2 个播放中应用行应各自渲染 1 条完整轨道，实际 {slider_tracks:?}"
    );
    let ref_track = slider_tracks[0];
    for t in &slider_tracks[1..] {
        assert!(
            (t.left() - ref_track.left()).abs() < 0.1 && (t.right() - ref_track.right()).abs() < 0.1,
            "主设备条与应用行滑条左右端必须严格像素垂直对齐: ref={ref_track:?}, other={t:?}"
        );
    }

    panel.toolbox_state.volume_settings_open = true;
    let rules_cfg_out = run_ui(&mut panel, &mut daily, vec![]);
    let done_r = rect_of(&rules_cfg_out, "完成").expect("音量规则页底栏右侧应渲染「完成」");
    click_at(&mut panel, &mut daily, done_r.center());
    assert!(!panel.toolbox_state.volume_settings_open);
}

#[test]
fn toolbox_text_inputs_focus_and_accept_typing_under_noactivate_unfocused_viewport() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 12, 1, 14, 30, 0)
        .single()
        .unwrap();
    let settings = Settings {
        paw_reduce_motion: true,
        ..Settings::default()
    };
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
    let mut daily = DailyState::default();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(396.0, 104.0));

    fn find_text_rect_contains(shape: &egui::Shape, needle: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                Some(t.visual_bounding_rect())
            }
            egui::Shape::Vec(ch) => ch
                .iter()
                .find_map(|c| find_text_rect_contains(c, needle)),
            _ => None,
        }
    }
    let rect_contains = |out: &egui::FullOutput, needle: &str| -> Option<Rect> {
        out.shapes
            .iter()
            .find_map(|cs| find_text_rect_contains(&cs.shape, needle))
    };

    let run_frame = |panel: &mut PawPanelState,
                     daily: &mut DailyState,
                     focused: bool,
                     events: Vec<egui::Event>|
     -> (egui::FullOutput, bool) {
        let mut editing = false;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                focused,
                events,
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
                        let body = PawPanelBodyData {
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
                            bag: &bag,
                            unreads_count: 0,
                        };
                        let mut frame_out = PawFrameOutput::default();
                        editing = panel.render_tab_toolbox(ui, &body, &mut frame_out);
                    });
            },
        );
        (out, editing)
    };

    let click_unfocused = |panel: &mut PawPanelState, daily: &mut DailyState, pos: Pos2| -> bool {
        let (_, ed_down) = run_frame(
            panel,
            daily,
            false,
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
        let (_, ed_up) = run_frame(
            panel,
            daily,
            false,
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
        ed_down || ed_up
    };

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;

    // 1. 便签
    let note_id =
        panel
            .toolbox_state
            .store
            .add_note(String::new(), String::new(), NoteColor::Default);
    panel.toolbox_state.selected_note_id = Some(note_id.clone());
    panel.toolbox_state.open_tool(ToolboxTool::Notes);
    let (notes_out, _) = run_frame(&mut panel, &mut daily, false, vec![]);
    let title_r = rect_contains(&notes_out, "标题（可选）").expect("便签应渲染标题占位提示");
    let body_r = rect_contains(&notes_out, "随手记下灵感").expect("便签应渲染正文占位提示");

    assert!(
        click_unfocused(&mut panel, &mut daily, title_r.center()),
        "WS_EX_NOACTIVATE (focused=false) 下点击便签标题必须立刻返回 editing_text == true"
    );
    let (_, still_ed) = run_frame(
        &mut panel,
        &mut daily,
        true,
        vec![egui::Event::Text("测试标题".into())],
    );
    assert!(still_ed);
    assert_eq!(panel.toolbox_state.store.notes[0].title, "测试标题");

    let body_click_pos = Pos2::new(
        body_r.center().x,
        (body_r.bottom() + 14.0).min(screen.bottom() - 8.0),
    );
    assert!(
        click_unfocused(&mut panel, &mut daily, body_click_pos),
        "WS_EX_NOACTIVATE (focused=false) 下点击便签正文区必须立刻返回 editing_text == true"
    );
    let (_, _) = run_frame(
        &mut panel,
        &mut daily,
        true,
        vec![egui::Event::Text("正文已成功输入".into())],
    );
    assert_eq!(panel.toolbox_state.store.notes[0].content, "正文已成功输入");

    // 2. 薪资设置
    panel.toolbox_state.open_tool(ToolboxTool::Salary);
    panel.toolbox_state.salary_settings_open = true;
    let (sal_out, auto_ed) = run_frame(&mut panel, &mut daily, false, vec![]);
    assert!(
        auto_ed,
        "打开薪资设置首帧自动聚焦月薪框，即使 focused=false 也必须返回 editing_text == true"
    );
    let monthly_lbl_r = rect_contains(&sal_out, "月薪(元)").expect("应渲染月薪标签");
    let monthly_box_pos = Pos2::new(monthly_lbl_r.right() + 24.0, monthly_lbl_r.center().y);
    assert!(
        click_unfocused(&mut panel, &mut daily, monthly_box_pos),
        "WS_EX_NOACTIVATE (focused=false) 下点击月薪输入框必须返回 editing_text == true"
    );
    let (_, _) = run_frame(
        &mut panel,
        &mut daily,
        true,
        vec![egui::Event::Text("5".into())],
    );
    assert!(
        panel
            .toolbox_state
            .salary_draft
            .as_ref()
            .expect("salary draft")
            .monthly_salary
            .contains('5'),
        "激活后打字必须写入月薪输入框"
    );

    // 3. 纪念日表单
    panel.toolbox_state.open_tool(ToolboxTool::Anniversary);
    let (anniv_empty_out, _) = run_frame(&mut panel, &mut daily, false, vec![]);
    let add_r = rect_contains(&anniv_empty_out, "+ 添加纪念日").expect("空状态应渲染「+ 添加纪念日」");
    assert!(click_unfocused(&mut panel, &mut daily, add_r.center()));
    assert!(panel.toolbox_state.anniversary_composer.is_some());
    let (comp_out, comp_auto_ed) = run_frame(&mut panel, &mut daily, false, vec![]);
    assert!(
        comp_auto_ed,
        "纪念日表单首帧自动聚焦名称框，即使 focused=false 也必须返回 editing_text == true"
    );
    let (_, _) = run_frame(
        &mut panel,
        &mut daily,
        true,
        vec![egui::Event::Text("入职周年".into())],
    );
    assert_eq!(
        panel
            .toolbox_state
            .anniversary_composer
            .as_ref()
            .unwrap()
            .title,
        "入职周年"
    );
    let name_r = rect_contains(&comp_out, "纪念日名称").expect("表单应渲染名称提示");
    assert!(
        click_unfocused(
            &mut panel,
            &mut daily,
            Pos2::new(name_r.left() - 2.0, name_r.center().y),
        ),
        "点击纪念日名称输入框外缘 padding 必须透传聚焦并返回 editing_text == true"
    );
}

#[test]
fn screenshot_toolbox_mini_app_renders_launchpad_settings_and_emits_commands() {
    use crate::assist::screenshot::ScreenshotTriggerMode;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 12, 8, 11, 0, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let settings = Settings::default();
    let mut daily = DailyState::default();
    let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);

    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.open_tool(ToolboxTool::Screenshot);
    assert_eq!(panel.toolbox_state.header_title(), "区域截图");

    let mut run_ui =
        |panel: &mut PawPanelState, events: Vec<egui::Event>| -> (egui::FullOutput, PawFrameOutput) {
            let mut raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 168.0))),
                events,
                ..Default::default()
            };
            raw.time = Some(1.0);
            let mut out = PawFrameOutput::default();
            let full = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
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
                    let _ = panel.render_tab_toolbox(ui, &body, &mut out);
                });
            });
            (full, out)
        };

    let (full, _) = run_ui(&mut panel, vec![]);
    let texts = grab_all_texts(&full);
    assert!(
        texts.iter().any(|t| t == "立即截图 (Alt+S)"),
        "默认快捷键应显示为 Alt+S，实际 {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "延时 3 秒"));
    assert!(texts.iter().any(|t| t == "取色"));

    let btn_r = rect_of(&full, "立即截图 (Alt+S)").expect("立即截图按钮");
    let (_, click_out) = run_ui(
        &mut panel,
        vec![
            egui::Event::PointerMoved(btn_r.center()),
            egui::Event::PointerButton {
                pos: btn_r.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: btn_r.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ],
    );
    assert!(
        click_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::StartScreenshot {
                mode: ScreenshotTriggerMode::Region,
                delay_ms: 0
            }
        )),
        "点击主按钮应发出区域截图指令，实际 {:?}",
        click_out.commands
    );

    // 切入设置子视图并按 Esc 退回
    panel.toolbox_state.on_header_right_click();
    assert_eq!(panel.toolbox_state.header_title(), "截图设置");
    let (cfg_full, _) = run_ui(&mut panel, vec![]);
    let cfg_texts = grab_all_texts(&cfg_full);
    assert!(cfg_texts.iter().any(|t| t == "全局快捷键"));
    assert!(cfg_texts.iter().any(|t| t == "Alt+S"));
    assert!(panel.toolbox_state.step_back());
    assert_eq!(panel.toolbox_state.header_title(), "区域截图");
}

#[test]
fn toolbox_window_pin_ui_renders_rows_emits_commands_and_capsule_pill() {
    use crate::assist::window_pin::{ManagedWindowEntry, WindowPinCommand, WindowPinSnapshot};

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = chrono::Local::now();
    let settings = Settings::default();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut panel = PawPanelState::default();
    panel.toolbox_state.store_loaded = true;
    panel.toolbox_state.open_tool(ToolboxTool::WindowPin);
    panel.set_window_pin_snapshot(std::sync::Arc::new(WindowPinSnapshot {
        windows: vec![
            ManagedWindowEntry {
                hwnd: 1001,
                pid: 42,
                title: "微信音视频通话".into(),
                app_name: "Weixin".into(),
                icon: None,
                pinned: true,
                opacity_pct: 80,
                click_through: false,
                is_foreground: true,
                modified_by_pawkit: true,
            },
            ManagedWindowEntry {
                hwnd: 1002,
                pid: 43,
                title: "文字版".into(),
                app_name: "explorer".into(),
                icon: None,
                pinned: false,
                opacity_pct: 100,
                click_through: false,
                is_foreground: false,
                modified_by_pawkit: false,
            },
            ManagedWindowEntry {
                hwnd: 1003,
                pid: 44,
                title: "2026-10".into(),
                app_name: "explorer".into(),
                icon: None,
                pinned: false,
                opacity_pct: 100,
                click_through: false,
                is_foreground: false,
                modified_by_pawkit: false,
            },
        ],
        pinned_count: 1,
        modified_count: 1,
        click_through_count: 0,
    }));

    let pills = super::capsule::resolve_capsule_toolbox_pills(
        &settings,
        Some(&panel.toolbox_state),
        now,
        false,
    );
    assert!(
        pills
            .iter()
            .any(|p| p.tool == ToolboxTool::WindowPin && p.text == "置顶 1"),
        "已置顶 1 个窗口时顶部灵动岛应出现「置顶 1」药丸，实际 {:?}",
        pills.iter().map(|p| (&p.tool, &p.text)).collect::<Vec<_>>()
    );

    // 贴合标准面板正文区高度（118pt）：三排紧凑左列表 + 右详情区
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(376.0, 122.0));
    let mut run_ui = |panel: &mut PawPanelState, events: Vec<egui::Event>| {
        let mut frame_out = PawFrameOutput::default();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let bag = PawBagSummary {
                            icon: PawBagIcon::Paw,
                            has_more_dot: false,
                            hover_tooltip: String::new(),
                            items: Vec::new(),
                        };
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
                        panel.render_tab_toolbox(ui, &body, &mut frame_out);
                    });
            },
        );
        (out, frame_out)
    };

    // 1. 未选中态：完整展示 3 排窗口 + 右侧柔光引导文案
    let (full, _) = run_ui(&mut panel, vec![]);
    let texts = grab_all_texts(&full);
    for exp in ["微信音视频通话", "文字版", "2026-10", "从左侧选择窗口", "可设置不透明度和鼠标穿透"] {
        assert!(
            texts.iter().any(|t| t.contains(exp)),
            "窗口图钉双栏未选中态应渲染 {exp:?}，实际 {texts:?}"
        );
    }

    // 2. 点击左侧第一排选中窗口 -> 右侧切换为该窗口的不透明度滑条、鼠标穿透开关与还原按钮
    let first_row_r = rect_of(&full, "微信音视频通话").expect("第一排窗口行");
    let (sel_full, _) = run_ui(
        &mut panel,
        vec![
            egui::Event::PointerMoved(first_row_r.center()),
            egui::Event::PointerButton {
                pos: first_row_r.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: first_row_r.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ],
    );
    let sel_texts = grab_all_texts(&sel_full);
    for exp in ["不透明度", "80%", "鼠标穿透", "还原"] {
        assert!(
            sel_texts.iter().any(|t| t == exp),
            "选中窗口后右栏应渲染 {exp:?}，实际 {sel_texts:?}"
        );
    }

    // 3. 点击右栏「还原」发出 RestoreWindow，点击顶部「全部恢复」发出 RestoreAll
    let single_rst = rect_of(&sel_full, "还原").expect("右栏单窗口还原按钮");
    let (_, rst_out) = run_ui(
        &mut panel,
        vec![
            egui::Event::PointerMoved(single_rst.center()),
            egui::Event::PointerButton {
                pos: single_rst.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: single_rst.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ],
    );
    assert!(
        rst_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::WindowPinAction(WindowPinCommand::RestoreWindow { hwnd: 1001 })
        )),
        "点击右栏还原应发出 RestoreWindow(1001)，实际 {:?}",
        rst_out.commands
    );

    let restore_btn = rect_of(&sel_full, "全部恢复").expect("全部恢复按钮");
    let (_, click_out) = run_ui(
        &mut panel,
        vec![
            egui::Event::PointerMoved(restore_btn.center()),
            egui::Event::PointerButton {
                pos: restore_btn.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
            egui::Event::PointerButton {
                pos: restore_btn.center(),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
        ],
    );
    assert!(
        click_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::WindowPinAction(WindowPinCommand::RestoreAll))),
        "点击全部恢复应发出 RestoreAll 指令，实际 {:?}",
        click_out.commands
    );

    // 切入图钉设置子视图并按 step_back 返回
    panel.toolbox_state.on_header_right_click();
    assert_eq!(panel.toolbox_state.header_title(), "图钉设置");
    let (cfg_full, _) = run_ui(&mut panel, vec![]);
    let cfg_texts = grab_all_texts(&cfg_full);
    assert!(
        cfg_texts.iter().any(|t| t == "Alt+T"),
        "设置页应展示默认全局置顶快捷键 Alt+T，实际 {cfg_texts:?}"
    );
    assert!(panel.toolbox_state.step_back());
    assert_eq!(panel.toolbox_state.header_title(), "窗口图钉");
}
