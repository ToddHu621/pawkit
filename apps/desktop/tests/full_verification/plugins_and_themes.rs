//! 插件化微内核、外部沙箱插件、声明式主题包与设置插件中心端到端验收测试。

use crate::common::*;

#[test]
fn settings_v2_lossless_migration_and_fault_tolerant_deserialization() {
    use pawkit::config::{DesktopSkinPreset, Settings, SETTINGS_SCHEMA_VERSION};

    // 1. v1 历史 JSON 无损升级至 v2 且 migrate_legacy 幂等
    let v1_json = r#"{
        "compact_mode": true,
        "desktop_skin": "SakuraMist",
        "water_goal_cups": 10
    }"#;
    let mut s: Settings = serde_json::from_str(v1_json).expect("v1 配置应解析成功");
    assert_eq!(s.schema_version, 1);
    assert!(s.compact_mode);
    assert_eq!(s.desktop_skin, DesktopSkinPreset::SakuraMist);
    assert_eq!(s.water_goal_cups, 10);
    assert!(s.plugin_configs.is_empty());
    assert!(s.disabled_plugins.is_empty());
    assert!(s.enabled_external_plugins.is_empty());
    assert!(s.custom_theme_pack_id.is_none());

    assert!(s.migrate_legacy(), "首次升级应标记 migrated = true");
    assert_eq!(s.schema_version, SETTINGS_SCHEMA_VERSION);
    s.sanitize();

    let saved = serde_json::to_string_pretty(&s).unwrap();
    let mut reloaded: Settings = serde_json::from_str(&saved).unwrap();
    assert!(!reloaded.migrate_legacy(), "再次加载后 migrate_legacy 应幂等返回 false");
    assert_eq!(reloaded.water_goal_cups, 10);
    assert_eq!(reloaded.desktop_skin, DesktopSkinPreset::SakuraMist);

    // 2. 畸形 v2 字段不得拖垮整个 Settings 退回默认值
    let broken_v2 = r#"{
        "schema_version": 2,
        "water_goal_cups": 12,
        "plugin_configs": "not-an-object",
        "disabled_plugins": 42,
        "enabled_external_plugins": 99,
        "custom_theme_pack_id": "   "
    }"#;
    let mut tolerant: Settings = serde_json::from_str(broken_v2).expect("畸形 v2 扩展域应容错降级");
    tolerant.sanitize();
    assert_eq!(tolerant.water_goal_cups, 12, "已有 v1 字段必须完整保留");
    assert!(tolerant.plugin_configs.is_empty());
    assert!(tolerant.disabled_plugins.is_empty());
    assert!(tolerant.enabled_external_plugins.is_empty());
    assert!(tolerant.custom_theme_pack_id.is_none());

    // 3. v2 插件配置与主题包 ID 确定性往返
    tolerant
        .plugin_configs
        .insert("hello-status".into(), serde_json::json!({ "interval": 15 }));
    tolerant.disabled_plugins.insert("mail-otp".into());
    tolerant.enabled_external_plugins.insert("hello-status".into());
    tolerant.custom_theme_pack_id = Some("midnight-amber".into());
    let v2_saved = serde_json::to_string_pretty(&tolerant).unwrap();
    let v2_back: Settings = serde_json::from_str(&v2_saved).unwrap();
    assert_eq!(v2_back.custom_theme_pack_id.as_deref(), Some("midnight-amber"));
    assert!(v2_back.disabled_plugins.contains("mail-otp"));
    assert!(v2_back.enabled_external_plugins.contains("hello-status"));
    assert_eq!(v2_back.plugin_configs["hello-status"]["interval"], 15);
}

#[test]
fn external_hello_status_plugin_and_theme_pack_work_end_to_end_in_paw_panel_and_settings() {
    use chrono::Local;
    use eframe::egui;
    use pawkit::assist::mail_otp::MailStatusSnapshot;
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::pawkit_core::{PetSignal, PluginRunState, WidgetTree};
    use pawkit::pawkit_ext::{
        discover_plugin_manifests_with_errors, run_plugin_once, ExternalPluginHost,
        ExternalPluginManifest, ExternalPluginRequest, ThemePackRegistry,
    };
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::settings_view::{SettingsBookUi, SettingsSection, SETTINGS_PAGE_COUNT};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::{
        install_fonts_and_theme, resolve_effective_desktop_skin, set_custom_theme_override,
        DesktopSkinPalette,
    };
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();

    // 1. 加载官方示例声明式主题包 samples/themes/midnight-amber.pawtheme.json
    let theme_reg = ThemePackRegistry::scan(&[workspace_root.join("samples").join("themes")]);
    assert!(
        theme_reg.load_errors().is_empty(),
        "示例主题包不应有加载错误: {:?}",
        theme_reg.load_errors()
    );
    let amber = theme_reg
        .get("midnight-amber")
        .expect("应扫描到示例主题包 midnight-amber");
    let amber_palette = DesktopSkinPalette::from_theme_pack(amber);
    assert!(amber_palette.is_dark);
    assert_eq!(amber_palette.bubble_surface.a(), 255);

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        paw_reduce_motion: true,
        custom_theme_pack_id: Some("midnight-amber".into()),
        ..Default::default()
    };
    set_custom_theme_override(&ctx, Some(amber_palette));
    let eff = resolve_effective_desktop_skin(&ctx, &settings, 600, false);
    assert_eq!(eff.surface, amber_palette.surface);

    // 2. 验证外部插件安全边界：拒绝绝对路径/UNC/盘符/路径穿越，且禁止 PATH 回退执行宿主外部程序
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let test_root = std::env::temp_dir().join(format!(
        "pawkit-fv-ext-plugins-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&test_root);
    let _temp_guard = TempDirGuard(test_root.clone());

    let bad_root = test_root.join("bad_plugins");
    for (idx, bad_entry) in [
        r"C:\Windows\System32\cmd.exe",
        r"\Windows\cmd.exe",
        r"C:evil.exe",
        r"\\server\share\x.exe",
        "../escape.exe",
    ]
    .iter()
    .enumerate()
    {
        let pdir = bad_root.join(format!("bad_{idx}"));
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.json"),
            serde_json::to_string(&serde_json::json!({
                "id": format!("bad_plugin_{idx}"),
                "name": "非法入口插件",
                "entry": bad_entry
            }))
            .unwrap(),
        )
        .unwrap();
    }
    let (bad_found, bad_errs) = discover_plugin_manifests_with_errors(&[bad_root]);
    assert!(
        bad_found.is_empty(),
        "含绝对/UNC/穿越路径的外部插件不得被加载: {bad_found:?}"
    );
    assert_eq!(bad_errs.len(), 5, "每个非法入口清单均应产出校验错误: {bad_errs:?}");

    // 无本地入口文件时禁止回退 PATH 执行 powershell.exe
    let example_hello_dir = workspace_root.join("samples").join("plugins").join("hello-status");
    let no_path_dir = test_root.join("no_path_fallback");
    std::fs::create_dir_all(&no_path_dir).unwrap();
    let no_path_manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
        "id": "no-path-fallback",
        "name": "禁止 PATH 回退探针",
        "entry": "powershell.exe"
    }))
    .unwrap();
    assert!(
        !no_path_manifest.to_plugin_meta().default_enabled,
        "外部插件元数据必须默认关闭（default_enabled = false）"
    );
    let path_fallback_res = run_plugin_once(
        &no_path_dir,
        &no_path_manifest,
        &ExternalPluginRequest {
            op: "poll".into(),
            plugin_id: no_path_manifest.id.clone(),
            action_id: None,
            payload: None,
            config: serde_json::Value::Null,
            now_unix: 1_700_000_000,
        },
    );
    assert!(
        path_fallback_res.is_err(),
        "目录内不存在入口文件时禁止通过 PATH 回退执行"
    );

    // 2b. 将示例插件脚本与目录内入口封装到临时插件目录，并显式启用启动外部沙箱宿主
    let staged_plugins_root = test_root.join("staged_plugins");
    let staged_hello_dir = staged_plugins_root.join("hello-status");
    std::fs::create_dir_all(&staged_hello_dir).unwrap();
    std::fs::copy(
        example_hello_dir.join("run.ps1"),
        staged_hello_dir.join("run.ps1"),
    )
    .unwrap();
    std::fs::write(
        staged_hello_dir.join("run.cmd"),
        "@echo off\r\n\"%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -NoProfile -ExecutionPolicy Bypass -File \"%~dp0run.ps1\"\r\n",
    )
    .unwrap();
    std::fs::write(
        staged_hello_dir.join("plugin.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "schema_version": 1,
            "id": "hello-status",
            "name": "工位状态示例",
            "version": "0.1.0",
            "description": "演示外部插件通过 JSON 协议输出声明式百宝袋卡片、顶部摘要与交互按钮",
            "author": "Pawkit",
            "category": "external",
            "entry": "run.cmd",
            "args": [],
            "poll_secs": 30,
            "timeout_ms": 15000,
            "has_panel": true,
            "has_capsule": true,
            "keywords": ["示例", "状态", "工位", "外部插件"],
            "permissions": ["notify"]
        }))
        .unwrap(),
    )
    .unwrap();

    let host = ExternalPluginHost::start(vec![staged_plugins_root], || {});

    // 首次发现时启用白名单为空：外部插件必须保持 Disabled，零执行、无面板与胶囊输出
    let discover_deadline = Instant::now() + Duration::from_secs(5);
    let mut discovered_snap = host.snapshot();
    while discovered_snap.plugins.is_empty() && Instant::now() < discover_deadline {
        std::thread::sleep(Duration::from_millis(60));
        discovered_snap = host.snapshot();
    }
    assert!(
        discovered_snap.plugins.iter().any(|p| {
            p.meta.id == "hello-status"
                && !p.meta.default_enabled
                && !p.enabled
                && p.state == PluginRunState::Disabled
        }),
        "未显式授权前外部插件必须保持 Disabled 态: {:?}",
        discovered_snap.plugins
    );
    std::thread::sleep(Duration::from_millis(200));
    let pre_opt_in_snap = host.snapshot();
    assert!(
        pre_opt_in_snap.panels.is_empty() && pre_opt_in_snap.capsules.is_empty(),
        "未显式授权前严禁自动执行外部插件或产出面板/胶囊"
    );

    // 显式加入启用白名单后才启动子进程轮询
    settings
        .enabled_external_plugins
        .insert("hello-status".into());
    host.sync_state(
        settings.enabled_external_plugins.clone(),
        Default::default(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut ext_snap = host.snapshot();
    while ext_snap.panels.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(80));
        ext_snap = host.snapshot();
    }
    assert!(
        ext_snap.load_errors.is_empty(),
        "示例外部插件不应有清单错误: {:?}",
        ext_snap.load_errors
    );
    assert!(
        ext_snap.plugins.iter().any(|p| {
            p.meta.id == "hello-status"
                && !p.meta.default_enabled
                && p.enabled
                && p.state == PluginRunState::Active
        }),
        "外部插件显式启用后 default_enabled 仍须保持 false 且进入 Active 态: {:?}",
        ext_snap.plugins
    );
    assert!(
        ext_snap.panels.iter().any(|p| p.plugin_id == "hello-status"),
        "外部示例插件 hello-status 应输出声明式 WidgetTree: {:?}",
        ext_snap.plugins
    );
    assert!(
        ext_snap
            .capsules
            .iter()
            .any(|(id, c)| id == "hello-status" && !c.text.is_empty()),
        "hello-status 应输出顶部胶囊摘要"
    );

    // 3. 将外部插件面板渲染到百宝袋顶部固定岛，验证零横向溢出与按钮交互回流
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
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut panel = PawPanelState::default();
    panel.set_plugin_panels(ext_snap.panels.clone(), ext_snap.capsules.clone());
    panel.open_plugin_panel("hello-status".into());

    let mut run_paw = |events: Vec<egui::Event>| -> (egui::FullOutput, Vec<StageCommand>) {
        let mut out_cmds = Vec::new();
        let mut frame = egui::FullOutput::default();
        for pass in 0..2 {
            frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events: if pass == 0 { events.clone() } else { vec![] },
                    ..Default::default()
                },
                |c| {
                    let res = panel.render_top_fixed(
                        c,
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
                            dt_anim: 1.0 / 60.0,
                            life_time: 1.0,
                        },
                    );
                    out_cmds.extend(res.commands);
                },
            );
        }
        (frame, out_cmds)
    };

    let (first_frame, _) = run_paw(vec![]);
    let mut paw_texts = Vec::new();
    for cs in &first_frame.shapes {
        test_collect_texts_rec(&cs.shape, &mut paw_texts);
    }
    assert!(
        paw_texts.iter().any(|(t, _)| t.contains("工位状态示例")),
        "百宝袋外部插件页应渲染标题: {:?}",
        paw_texts.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    let btn_pos = paw_texts
        .iter()
        .find(|(t, _)| t == "向小兜打个招呼")
        .expect("应渲染外部插件声明式按钮")
        .1
        .center();
    let (_, press_cmds) = run_paw(vec![
        egui::Event::PointerMoved(btn_pos),
        egui::Event::PointerButton {
            pos: btn_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let (_, rel_cmds) = run_paw(vec![
        egui::Event::PointerMoved(btn_pos),
        egui::Event::PointerButton {
            pos: btn_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let all_cmds: Vec<_> = press_cmds.into_iter().chain(rel_cmds).collect();
    assert!(
        all_cmds.iter().any(|c| matches!(
            c,
            StageCommand::InvokePluginAction { plugin_id, action_id, .. }
                if plugin_id == "hello-status" && action_id == "ping"
        )),
        "点击声明式按钮应发出 InvokePluginAction(hello-status, ping): {all_cmds:?}"
    );

    // 4. 将 ping 动作回传外部插件进程，验证返回提醒通知与宠物庆祝信号
    host.dispatch_action("hello-status".into(), "ping".into(), Some("ping".into()));
    let act_deadline = Instant::now() + Duration::from_secs(20);
    let mut got_notice = false;
    let mut got_celebrate = false;
    while !(got_notice && got_celebrate) && Instant::now() < act_deadline {
        for (pid, ev) in host.drain_events() {
            if pid == "hello-status" {
                if !ev.notices.is_empty() {
                    got_notice = true;
                }
                if ev.pet_signals.contains(&PetSignal::Celebrate) {
                    got_celebrate = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    host.shutdown();
    assert!(got_notice, "ping 动作应让外部插件返回 NoticeRequest");
    assert!(got_celebrate, "ping 动作应让外部插件返回 PetSignal::Celebrate");

    // 5. 验证设置中心第 13 页「自选行情」、第 12 页「插件与扩展」及第 9 页「外观」在 960x680 与 820x560 双尺寸零横向溢出
    assert_eq!(SETTINGS_PAGE_COUNT, 14, "插件管理页保持在索引 12，自选行情追加在索引 13（共 14 页）");
    let mail_snap = MailStatusSnapshot::default();
    let mut book = SettingsBookUi::default();
    book.request_open_section(SettingsSection::Plugins);
    assert_eq!(book.active_tab, 12);
    book.plugins_snap = pawkit::pawkit_core::PluginRegistrySnapshot {
        plugins: ext_snap.plugins.clone(),
        active_panels: ext_snap.panels.clone(),
        active_capsules: ext_snap.capsules.clone(),
    };
    book.theme_packs = theme_reg.packs().to_vec();

    for page in [13usize, 12usize, 9usize] {
        book.request_open_section(match page {
            13 => SettingsSection::StockWatch,
            12 => SettingsSection::Plugins,
            _ => SettingsSection::DesktopTheme,
        });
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
            let overflows: Vec<_> = texts
                .iter()
                .filter(|(_, r)| r.max.x > w + 2.5)
                .map(|(t, r)| (t.clone(), r.max.x))
                .collect();
            assert!(
                overflows.is_empty(),
                "设置页 {page} 在 {w}x{h} 下严禁横向溢出: {overflows:?}"
            );
            if page == 12 {
                assert!(texts.iter().any(|(t, _)| t == "插件管理"));
                assert!(texts.iter().any(|(t, _)| t.contains("工位状态示例")));
                assert!(texts.iter().any(|(t, _)| t.contains("午夜琥珀")));
            } else if page == 13 {
                assert!(texts.iter().any(|(t, _)| t.contains("今日行情")));
            } else {
                assert!(texts.iter().any(|(t, _)| t.contains("午夜琥珀")));
            }
        }
    }

    // 确认取消主题包后回落内置预设
    settings.custom_theme_pack_id = None;
    let fallback = resolve_effective_desktop_skin(&ctx, &settings, 600, false);
    assert_eq!(
        fallback.surface,
        DesktopSkinPalette::resolve(DesktopSkinPreset::FluidCloud, 600, false).surface
    );
    let _empty_tree = WidgetTree::default();
}
