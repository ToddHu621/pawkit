use super::*;
use chrono::NaiveDate;
use std::path::PathBuf;

#[test]
fn legacy_settings_json_with_schedule_blocks_loads_cleanly() {
    let legacy = r#"{
        "auto_schedule": true,
        "overtime_companion": true,
        "schedule_blocks": [{"start_min": 600, "end_min": 635, "activity": "BedSleep", "label": "old"}]
    }"#;
    let parsed: Settings = serde_json::from_str(legacy).expect("旧版 settings.json 应平滑兼容反序列化");
    assert!(parsed.auto_schedule);
    assert_eq!(parsed.edge_dock, None);
    assert_eq!(parsed.last_edge_dock, EdgeDock::Right);
    assert!(parsed.auto_edge_dock_on_drag);
    assert!(parsed.wechat_tray_open);
    assert!(parsed.bluetooth_battery_remind);
    assert!(!parsed.cat_pawprints && !parsed.window_ledge_garden);
}

#[test]
fn trail_preferences_are_independent_and_saved() {
    for (paws, garden) in [(true, false), (false, true), (true, true), (false, false)] {
        let settings = Settings { cat_pawprints: paws, window_ledge_garden: garden, ..Default::default() };
        let reloaded: Settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!((reloaded.cat_pawprints, reloaded.window_ledge_garden), (paws, garden));
    }
}

#[test]
fn food_and_care_trackers_compute_days_accurately() {
    let open = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    let now = NaiveDate::from_ymd_opt(2026, 11, 11).unwrap();
    let food = FoodTracker {
        enabled: true,
        brand_note: "测试粮".into(),
        bag_grams: 1000,
        daily_grams: 80,
        opened_date: open.format("%Y-%m-%d").to_string(),
        warn_days_left: 3,
    };
    // 10 days * 80g = 800g eaten, 200g left => 2 days left <= 3 warn
    assert_eq!(food.remaining_grams_and_days(now), (200, 2));
    assert!(food.needs_restock(now));

    let mut task = CareTask {
        id: "deworm".into(),
        title: "体外驱虫".into(),
        cycle_days: 30,
        last_done: "2026-10-15".into(),
        enabled: true,
    };
    // Nov 13 is 29 days after Oct 15 => 1 day remaining => due soon
    let nov13 = NaiveDate::from_ymd_opt(2026, 11, 13).unwrap();
    assert_eq!(task.days_remaining(nov13), 1);
    assert!(task.is_due_soon(nov13));
    task.mark_done("2026-11-13");
    assert_eq!(task.days_remaining(nov13), 30);
    assert!(!task.is_due_soon(nov13));
}

#[test]
fn repeating_todos_auto_recover_next_day() {
    let mut item = TodoItem::new("给进宝铲屎换水".into(), 0b0111_1111);
    item.toggle("2026-11-13");
    assert!(item.is_done("2026-11-13"));
    assert!(!item.is_done("2026-11-14"), "跨天后重复待办应自动恢复未完成");
}

#[test]
fn desktop_and_paw_topmost_preferences_migrate_and_remain_independent() {
    for previous_topmost in [false, true] {
        let legacy = format!(r#"{{"topmost":{previous_topmost},"lyrics_online_default_v2":true}}"#);
        let mut settings: Settings = serde_json::from_str(&legacy).unwrap();
        assert_eq!(settings.paw_topmost, None);
        assert!(settings.migrate_legacy());
        assert_eq!(settings.paw_is_topmost(), previous_topmost);
        settings.topmost = !previous_topmost;
        assert_eq!(settings.paw_is_topmost(), previous_topmost);
        let mut reloaded: Settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(!reloaded.migrate_legacy());
        assert_eq!((reloaded.topmost, reloaded.paw_is_topmost()), (!previous_topmost, previous_topmost));
    }
}

#[test]
fn paw_settings_defaults_validation_and_backward_compat() {
    let legacy = r#"{"auto_schedule": false}"#;
    let mut s: Settings = serde_json::from_str(legacy).unwrap();
    s.sanitize();
    assert_eq!(s.paw_preset, PawPreset::SageGreen);
    assert_eq!(s.paw_visibility, PawVisibility::Always);
    assert_eq!(s.paw_anchor_mode, PawAnchorMode::TopFixed);
    assert_eq!(s.paw_top_shape, PawTopShape::Capsule);
    assert!(s.office_mode);
    assert_eq!(s.stage_scale_percent(), 80);
    assert_eq!(s.paw_music_bar_mode, PawMusicBarMode::LyricOrTitle);
    assert_eq!(s.paw_default_tab, PawTab::Music);
    assert_eq!(s.paw_enabled_tabs, Settings::default_paw_enabled_tabs());
    assert_eq!(s.paw_enabled_tabs.len(), 10);
    assert!(s.paw_enabled_tabs.contains(&PawTab::Toolbox));
    assert!(s.paw_treasure_bag_events);
    assert!(!s.paw_reduce_motion);
    assert!(s.lyrics_network_enabled);
    assert!(!s.calendar_enabled);
    assert!(!s.calendar_network_enabled);
    assert_eq!(s.effective_paw_color(), PawPreset::SageGreen.base_color());
    assert_eq!(s.desktop_skin, DesktopSkinPreset::FluidCloud);
    assert_eq!(s.desktop_skin_opacity_pct, None);
    assert_eq!(s.desktop_skin_blur_override, None);
    assert!(s.backdrop_luma_adapt);
    assert_eq!(DesktopSkinPreset::ALL.len(), 8);
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""classic_black""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""classic""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""ClassicBlack""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""fluid_cloud""#).unwrap(),
        DesktopSkinPreset::FluidCloud
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""fluid""#).unwrap(),
        DesktopSkinPreset::FluidCloud
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""glass_dark""#).unwrap(),
        DesktopSkinPreset::MochaNight
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""sakura_mist""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""sakura""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""blush""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""SakuraMist""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""pitch_violet""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""PitchViolet""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""obsidian_violet""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""WarmPorcelain""#).unwrap(),
        DesktopSkinPreset::WarmPorcelain
    );
    assert_eq!(DesktopSkinPreset::ClassicBlack.label(), "极夜纯黑");
    assert_eq!(DesktopSkinPreset::WarmPorcelain.label(), "奶油暖白");
    assert_eq!(DesktopSkinPreset::MistMica.label(), "晴雪磨砂");
    assert_eq!(DesktopSkinPreset::MochaNight.label(), "深空磨砂");
    assert_eq!(DesktopSkinPreset::FluidCloud.label(), "流光幻彩");
    assert_eq!(DesktopSkinPreset::SakuraMist.id_key(), "sakura_mist");
    assert_eq!(DesktopSkinPreset::SakuraMist.label(), "初樱柔粉");
    assert_eq!(DesktopSkinPreset::LiquidGlass.id_key(), "liquid_glass");
    assert_eq!(DesktopSkinPreset::LiquidGlass.label(), "液态玻璃");
    assert_eq!(DesktopSkinPreset::FollowDaylight.label(), "晨昏自动");
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""liquid_glass""#).unwrap(),
        DesktopSkinPreset::LiquidGlass
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""LiquidGlass""#).unwrap(),
        DesktopSkinPreset::LiquidGlass
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""island_sea""#).unwrap(),
        DesktopSkinPreset::LiquidGlass
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""IslandSea""#).unwrap(),
        DesktopSkinPreset::LiquidGlass
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""coastal""#).unwrap(),
        DesktopSkinPreset::LiquidGlass
    );
    assert_eq!(DesktopSkinPreset::FollowDaylight.label(), "晨昏自动");
    assert_eq!(PawTab::ALL.len(), 15);
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""AiQuota""#).unwrap(),
        PawTab::AiQuota
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""wireless""#).unwrap(),
        PawTab::Wireless
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""bluetooth""#).unwrap(),
        PawTab::Wireless
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""bt""#).unwrap(),
        PawTab::Wireless
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""toolbox""#).unwrap(),
        PawTab::Toolbox
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""小工具""#).unwrap(),
        PawTab::Toolbox
    );
    assert_eq!(PawTab::Wireless.label(), "无线设备");
    assert_eq!(PawTab::Stock.label(), "今日行情");
    assert_eq!(PawTab::Toolbox.label(), "小工具");
    assert!((s.paw_panel_width_pt - 420.0).abs() < 1e-5);
    assert!(s.paw_capsule_hover_expand);
    assert_eq!(PawTab::Music.prev(), PawTab::Toolbox);
    assert_eq!(PawTab::Wireless.next(), PawTab::Stock);
    assert_eq!(PawTab::Stock.next(), PawTab::Toolbox);
    assert_eq!(PawTab::Toolbox.next(), PawTab::Music);
    assert_eq!(s.effective_capsule_order(), CapsuleWidget::DEFAULT_ORDER.to_vec());
    assert!(s.capsule_show_clock);
    assert!(s.capsule_show_battery);
    assert!(s.capsule_show_weather);
    assert!(s.capsule_show_wireless);
    assert!(s.capsule_show_ai_quota);
    assert!(!s.capsule_show_stock);
    assert!(!s.stock_watch.enabled);
    assert!(!s.capsule_wireless_ring_only);
    assert!(s.capsule_wireless_pinned.is_empty());
    assert_eq!(PawTab::Music.prev_in(&PawTab::CORE_PRESET), PawTab::Toolbox);
    assert_eq!(PawTab::Toolbox.next_in(&PawTab::CORE_PRESET), PawTab::Music);
    let legacy_today: Settings =
        serde_json::from_str(r#"{"paw_default_tab":"Today","auto_schedule":false}"#).unwrap();
    assert_eq!(legacy_today.paw_default_tab, PawTab::Music);
    assert!(!legacy_today.auto_schedule);
    let legacy_tabs: Settings =
        serde_json::from_str(r#"{"paw_default_tab":"Health"}"#).unwrap();
    assert_eq!(legacy_tabs.paw_default_tab, PawTab::Water);
    let legacy_more: Settings =
        serde_json::from_str(r#"{"paw_default_tab":"More"}"#).unwrap();
    assert_eq!(legacy_more.paw_default_tab, PawTab::Weather);
    let mut empty_tabs = Settings::default();
    empty_tabs.paw_enabled_tabs.clear();
    empty_tabs.sanitize();
    assert_eq!(empty_tabs.paw_enabled_tabs, vec![PawTab::Music]);
    assert_eq!(empty_tabs.paw_default_tab, PawTab::Music);

    // Custom color hex validation + fallback + out-of-range clamping
    assert_eq!(PawColor::from_hex("#a1b2c3"), Some(PawColor::new(0xA1, 0xB2, 0xC3)));
    assert_eq!(PawColor::from_hex("bad-hex"), None);
    assert_eq!(PawColor::from_hex_or_default("bad"), PawColor::default());
    assert_eq!(
        PawColor::from_rgb_clamped(300, -20, 128),
        PawColor::new(255, 0, 128)
    );

    let noisy = r#"{
        "paw_preset": "Custom",
        "paw_custom_color": {"r": 999, "g": -5, "b": 42},
        "paw_top_x": 2.5,
        "paw_free_rel_pos": [-1.2, 5.0],
        "paw_panel_width_pt": 999.0,
        "lyrics_offset_ms": 999999,
        "calendar_remind_mins": 500
    }"#;
    let mut parsed: Settings = serde_json::from_str(noisy).unwrap();
    parsed.sanitize();
    assert_eq!(parsed.paw_custom_color, PawColor::new(255, 0, 42));
    assert!((parsed.paw_top_x - 0.97).abs() < 1e-5);
    assert_eq!(parsed.paw_free_rel_pos, Some([0.02, 0.96]));
    assert!((parsed.paw_panel_width_pt - 520.0).abs() < 1e-5);
    assert!(parsed.paw_capsule_hover_expand);
    assert!(parsed.paw_emphasis_enabled);
    assert_eq!(parsed.paw_free_return_mins, 3);
    assert!(!parsed.paw_slingshot_hint_shown);
    assert_eq!(parsed.lyrics_offset_ms, 15_000);
    assert_eq!(parsed.calendar_remind_mins, 60);

    let mut d = DailyState::default();
    d.reminders = vec![
        PersistedReminder {
            id: "valid-water".into(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: "喝水".into(),
            created_unix: 1000,
            expires_unix: 2000,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: None,
        },
        PersistedReminder {
            id: "expired-water".into(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: "过期".into(),
            created_unix: 1000,
            expires_unix: 1400,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: None,
        },
        PersistedReminder {
            id: "dismissed-sit".into(),
            kind: PersistedReminderKind::Sedentary,
            state: PersistedReminderState::Dismissed,
            summary: "忽略".into(),
            created_unix: 1000,
            expires_unix: 3000,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: None,
        },
    ];
    d.prune_expired_reminders(1500);
    assert_eq!(d.reminders.len(), 1);
    assert_eq!(d.reminders[0].id, "valid-water");
}

#[test]
fn legacy_offline_lyrics_settings_auto_migrate_once_and_respect_manual_opt_out() {
    // 旧版 settings.json 无 `lyrics_online_default_v2` 且 `lyrics_network_enabled: false`
    let mut legacy: Settings = serde_json::from_str(
        r#"{"lyrics_enabled":true,"lyrics_network_enabled":false,"lyrics_show_translation":false}"#,
    )
    .unwrap();
    assert!(!legacy.lyrics_online_default_v2);
    assert!(legacy.migrate_legacy());
    assert!(legacy.lyrics_online_default_v2);
    assert!(legacy.lyrics_network_enabled);
    assert!(legacy.lyrics_show_translation);

    // 用户在升级后主动关闭联网查词并保存，重新加载时不再强制覆盖
    legacy.lyrics_network_enabled = false;
    let saved = serde_json::to_string(&legacy).unwrap();
    let mut reloaded: Settings = serde_json::from_str(&saved).unwrap();
    assert!(!reloaded.migrate_legacy());
    assert!(!reloaded.lyrics_network_enabled);
}

#[test]
fn wireless_tab_migrates_for_full_12_tab_users_and_capsule_order_dedups() {
    let legacy_full_12 = r#"{
        "ai_quota_tab_migrated_v1": true,
        "paw_enabled_tabs": [
            "Music","Todo","Water","Focus","Sedentary","Weather",
            "Calendar","Shelf","Clipboard","Mail","AiQuota","Care"
        ],
        "capsule_order": ["Clock", "Clock", "Wireless"]
    }"#;
    let mut s: Settings = serde_json::from_str(legacy_full_12).unwrap();
    assert!(s.migrate_legacy());
    s.sanitize();
    assert_eq!(s.paw_enabled_tabs.len(), 14);
    assert!(s.paw_enabled_tabs.contains(&PawTab::Wireless));
    assert!(s.paw_enabled_tabs.contains(&PawTab::Toolbox));
    let order = s.effective_capsule_order();
    assert_eq!(order.len(), CapsuleWidget::DEFAULT_ORDER.len());
    assert_eq!(order[0], CapsuleWidget::Clock);
    assert_eq!(order[1], CapsuleWidget::Wireless);
}

#[test]
fn stock_watch_legacy_migration_and_tab_deserialization() {
    // Legacy numeric indices 0..=12 remain 100% stable; index 13 maps to PawTab::Stock.
    let expected_legacy = [
        PawTab::Music,
        PawTab::Todo,
        PawTab::Water,
        PawTab::Focus,
        PawTab::Sedentary,
        PawTab::Weather,
        PawTab::Calendar,
        PawTab::Shelf,
        PawTab::Clipboard,
        PawTab::Mail,
        PawTab::AiQuota,
        PawTab::Care,
        PawTab::Wireless,
        PawTab::Stock,
    ];
    for (idx, expected) in expected_legacy.iter().enumerate() {
        let parsed: PawTab = serde_json::from_str(&idx.to_string()).unwrap();
        assert_eq!(parsed, *expected, "numeric index {idx} should match {expected:?}");
    }

    for alias in [
        "Stock",
        "stock",
        "stock_watch",
        "stock-watch",
        "stocks",
        "quote",
        "行情",
        "今日行情",
        "股市行情",
    ] {
        let parsed: PawTab = serde_json::from_str(&format!(r#""{alias}""#)).unwrap();
        assert_eq!(parsed, PawTab::Stock, "alias {alias:?} should map to PawTab::Stock");
    }

    // Legacy settings JSON without stock_watch defaults to disabled and does not clutter enabled tabs.
    let legacy_json = r#"{"auto_schedule": true, "paw_default_tab": "Music"}"#;
    let mut s: Settings = serde_json::from_str(legacy_json).unwrap();
    s.migrate_legacy();
    s.sanitize();
    assert!(!s.stock_watch.enabled);
    assert!(s.stock_watch.watchlist.is_empty());
    assert_eq!(s.stock_watch.pinned, None);
    assert_eq!(
        s.stock_watch.color_scheme,
        crate::assist::stock_watch::StockColorScheme::RedUpGreenDown
    );
    assert!(!s.capsule_show_stock);
    assert!(!s.paw_enabled_tabs.contains(&PawTab::Stock));
    assert_eq!(CapsuleWidget::Focus.label(), "专注");
    assert_eq!(CapsuleWidget::Stock.label(), "今日行情");
}

#[test]
fn paw_anchor_mode_deserializes_legacy_side_dock_as_top_fixed() {
    assert_eq!(PawAnchorMode::ALL.len(), 4);
    for legacy in ["side_left", "side_right", "SideLeft", "SideRight"] {
        let parsed: PawAnchorMode = serde_json::from_str(&format!(r#""{legacy}""#)).unwrap();
        assert_eq!(parsed, PawAnchorMode::TopFixed, "legacy {legacy} must migrate to TopFixed");
    }
    for (raw, expected) in [
        ("beside_cat", PawAnchorMode::BesideCat),
        ("BesideCat", PawAnchorMode::BesideCat),
        ("free_stay", PawAnchorMode::FreeStay),
        ("FreeStay", PawAnchorMode::FreeStay),
        ("top_fixed", PawAnchorMode::TopFixed),
        ("TopFixed", PawAnchorMode::TopFixed),
        ("taskbar", PawAnchorMode::Taskbar),
        ("Taskbar", PawAnchorMode::Taskbar),
        ("unknown_mode", PawAnchorMode::BesideCat),
    ] {
        let parsed: PawAnchorMode = serde_json::from_str(&format!(r#""{raw}""#)).unwrap();
        assert_eq!(parsed, expected, "raw {raw} should deserialize to {expected:?}");
    }
    for mode in PawAnchorMode::ALL {
        let json = serde_json::to_string(&mode).unwrap();
        let roundtrip: PawAnchorMode = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip, mode);
    }
    let legacy_settings: Settings =
        serde_json::from_str(r#"{"paw_anchor_mode":"SideLeft","paw_side_y":0.35}"#).unwrap();
    assert_eq!(legacy_settings.paw_anchor_mode, PawAnchorMode::TopFixed);
    assert!((legacy_settings.paw_side_y - 0.35).abs() < 1e-5);
}

#[test]
fn corrupt_settings_file_is_backed_up_before_falling_back_to_default() {
    let dir = std::env::temp_dir().join(format!(
        "pawkit-corrupt-settings-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("settings.json");
    let raw = br#"{"broken_json": "#;
    std::fs::write(&path, raw).expect("write corrupt file");

    let (loaded, _migrated) = Settings::load_from_path(&path);
    assert_eq!(loaded.desktop_skin, DesktopSkinPreset::FluidCloud);

    let backups: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("settings.json.corrupt-") && n.ends_with(".bak"))
        })
        .collect();
    assert_eq!(backups.len(), 1, "expected exactly one corrupt backup file");
    assert_eq!(std::fs::read(&backups[0]).unwrap(), raw);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_from_path_remaps_legacy_peeko_active_petpack_dir_to_pawkit() {
    let root = std::env::temp_dir().join(format!("pawkit-cfg-remap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let new_root = root.join("Pawkit");
    let legacy_root = root.join("Peeko");
    let pack_new = new_root.join("petpacks").join("siamese-seal-point.petpack");
    std::fs::create_dir_all(&pack_new).unwrap();

    let mut raw = Settings::default();
    raw.active_petpack_dir = legacy_root
        .join("petpacks")
        .join("siamese-seal-point.petpack")
        .to_string_lossy()
        .into_owned();
    let settings_path = new_root.join("settings.json");
    std::fs::write(&settings_path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

    let (loaded, should_save) = Settings::load_from_path(&settings_path);
    assert!(should_save, "重映射旧 Peeko 路径后应触发回写 settings.json");
    assert_eq!(loaded.active_petpack_dir, pack_new.to_string_lossy());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn first_run_clean_install_defaults_and_once_only_settings_open() {
    let dir = std::env::temp_dir().join(format!(
        "pawkit-first-run-defaults-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("settings.json");

    // 首次安装：磁盘上尚无 settings.json，应返回 is_first_run=true 且命中全部固化默认项
    let (first, should_save, is_first_run) = Settings::load_from_path_with_first_run(&path);
    assert!(is_first_run, "全新安装首次加载必须标记为首次运行以自动打开设置概览页");
    assert!(should_save, "首次安装必须立即落盘默认配置，防止后续重启重复弹设置");
    assert_eq!(first.active_petpack_dir, "", "默认使用内置布偶猫进宝");
    assert_eq!(first.profile.name, "进宝");
    assert!(first.office_mode, "默认以办公敲键盘模式启动");
    assert_eq!(first.stage_scale_percent(), 80, "默认缩放应为 80%");
    assert_eq!(first.desktop_skin, DesktopSkinPreset::FluidCloud, "默认皮肤应为流光幻彩");
    assert_eq!(first.desktop_skin_opacity_pct, None, "默认不透明度应跟随主题默认（45%）");
    assert_eq!(first.desktop_skin_blur_override, None, "默认背景模糊应跟随主题（关闭）");
    assert!(first.backdrop_luma_adapt, "毛玻璃亮度自适应应默认开启");
    assert_eq!(first.paw_anchor_mode, PawAnchorMode::TopFixed, "默认顶部固定灵动岛");
    assert_eq!(first.paw_top_shape, PawTopShape::Capsule, "默认悬浮胶囊态");
    assert_eq!(first.paw_default_tab, PawTab::Music);
    assert_eq!(
        first.paw_enabled_tabs,
        vec![
            PawTab::Music,
            PawTab::Todo,
            PawTab::Water,
            PawTab::Focus,
            PawTab::Sedentary,
            PawTab::Weather,
            PawTab::Shelf,
            PawTab::Clipboard,
            PawTab::Wireless,
            PawTab::Toolbox,
        ],
        "默认百宝袋页签应固定为精选 10 项（含小工具箱）"
    );

    // 模拟首次启动落盘后再次重启：不应再视为首次运行
    let bytes = serde_json::to_vec_pretty(&first).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let (second, second_save, second_first_run) = Settings::load_from_path_with_first_run(&path);
    assert!(!second_first_run, "落盘后再次启动绝不应重复触发首次安装弹出设置");
    assert!(!second_save, "最新格式二次加载无需冗余写盘");
    assert_eq!(second.desktop_skin, DesktopSkinPreset::FluidCloud);
    assert_eq!(second.paw_enabled_tabs, first.paw_enabled_tabs);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn portable_config_export_and_import_round_trip_and_sanitizes_machine_paths() {
    let mut settings = Settings::default();
    settings.desktop_skin = DesktopSkinPreset::LiquidGlass;
    settings.desktop_skin_opacity_pct = Some(72);
    settings.capsule_clock_show_date = true;
    settings.capsule_clock_show_tz = true;
    settings.full_pos = Some([-999.0, 420.0]);
    settings.compact_pos = Some([1200.0, 800.0]);
    settings.edge_dock_anchor_px = Some([2.0, 500.0]);
    settings.paw_top_monitor = Some(2);
    settings.paw_top_display_id = Some("test-display".into());
    settings.render_compat_reason = "old gpu driver".into();
    settings.lyrics_local_dir = r"Z:\definitely-nonexistent-lyrics-dir-pawkit".into();
    settings.calendar_local_ics_path = r"Z:\definitely-nonexistent.ics".into();
    settings.profile.name = "团子".into();
    settings.enabled_external_plugins.insert("hello-status".into());

    let now = crate::shell::system_clock::local_now();
    let cal = serde_json::json!({ "events": [{ "title": "站会" }] });
    let bundle = settings.export_portable_bundle(now, Some(cal.clone()));
    assert_eq!(bundle.format, CONFIG_BACKUP_FORMAT);
    assert_eq!(bundle.version, CONFIG_BACKUP_VERSION);
    assert!(bundle.settings.full_pos.is_none());
    assert!(bundle.settings.compact_pos.is_none());
    assert!(bundle.settings.paw_top_monitor.is_none());
    assert!(bundle.settings.paw_top_display_id.is_none());
    assert!(bundle.settings.render_compat_reason.is_empty());
    assert!(bundle.settings.enabled_external_plugins.contains("hello-status"));

    let bytes = serde_json::to_vec_pretty(&bundle).unwrap();
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(&bytes);
    let (imported, imported_cal) = import_config_bundle_from_bytes(&with_bom).unwrap();
    assert_eq!(imported.desktop_skin, DesktopSkinPreset::LiquidGlass);
    assert_eq!(imported.desktop_skin_opacity_pct, Some(72));
    assert!(imported.capsule_clock_show_date);
    assert!(imported.capsule_clock_show_tz);
    assert_eq!(imported.profile.name, "团子");
    assert!(imported.enabled_external_plugins.contains("hello-status"));
    assert!(imported.lyrics_local_dir.is_empty());
    assert!(imported.calendar_local_ics_path.is_empty());
    assert_eq!(imported_cal, Some(cal));

    // 同时兼容直接导入原始 settings.json
    let raw_settings_bytes = serde_json::to_vec(&settings).unwrap();
    let (raw_imported, raw_cal) = import_config_bundle_from_bytes(&raw_settings_bytes).unwrap();
    assert_eq!(raw_imported.profile.name, "团子");
    assert!(raw_imported.enabled_external_plugins.contains("hello-status"));
    assert!(raw_imported.full_pos.is_none());
    assert!(raw_cal.is_none());

    // 拒绝非小兜 JSON、空内容与超前版本
    assert!(import_config_bundle_from_bytes(b"").is_err());
    assert!(import_config_bundle_from_bytes(br#"{"hello":"world"}"#).is_err());
    assert!(import_config_bundle_from_bytes(
        br#"{"format":"pawkit-config-backup","version":999,"settings":{}}"#
    )
    .is_err());
}

fn unique_daily_test_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "pawkit-daily-state-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn list_corrupt_daily_backups(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("daily-state.json.corrupt-") && n.ends_with(".bak")
            })
        })
        .collect();
    out.sort();
    out
}

#[test]
fn daily_state_first_launch_creates_last_good_and_recovers_missing_primary() {
    let dir = unique_daily_test_dir("first-launch");
    let path = dir.join("daily-state.json");
    let last_good = DailyState::last_good_path(&path);

    // 场景 A1：全新目录首次启动，自动创建主文件与 last-good 备份
    let mut first = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(first.today, "2026-11-30");
    assert_eq!(first.companion_days, 1);
    assert!(path.is_file());
    assert!(last_good.is_file());

    first.water_cups = 3;
    first.todos.push(TodoItem::new("买猫砂".into(), 0));
    first.shelf_files.push(PathBuf::from("C:/demo/spec.md"));
    first.save_to_path(&path).unwrap();

    // 场景 A2：主文件丢失但 sibling last-good 存在，无缝恢复用户数据并重建主文件
    std::fs::remove_file(&path).unwrap();
    assert!(!path.exists());
    let recovered = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(recovered.today, "2026-11-30");
    assert_eq!(recovered.water_cups, 3);
    assert_eq!(recovered.companion_days, 1);
    assert_eq!(recovered.todos.len(), 1);
    assert_eq!(recovered.todos[0].text, "买猫砂");
    assert_eq!(recovered.shelf_files, vec![PathBuf::from("C:/demo/spec.md")]);
    assert!(path.is_file(), "从 last-good 恢复后应自动补齐主文件");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daily_state_corrupt_without_last_good_preserves_bak_and_never_clobbers_original() {
    // 场景 C1：损坏 JSON 且无 last-good 备份
    let dir = unique_daily_test_dir("corrupt-no-backup");
    let path = dir.join("daily-state.json");
    let last_good = DailyState::last_good_path(&path);
    let raw_corrupt = br#"{"today":"2026-11-30","water_cups": "#;
    std::fs::write(&path, raw_corrupt).unwrap();

    let (raw_state, allow_save) = DailyState::load_raw_from_path(&path);
    assert!(!allow_save, "无 last-good 备份时损坏文件绝不允许启动回写覆盖");
    assert!(raw_state.todos.is_empty());

    let loaded = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(loaded.today, "2026-11-30");
    assert_eq!(loaded.companion_days, 0);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        raw_corrupt,
        "无 last-good 备份时原损坏文件不得被空 JSON 静默覆写"
    );
    assert!(!last_good.exists(), "损坏回退不应写入空白 last-good 备份");
    let baks = list_corrupt_daily_backups(&dir);
    assert_eq!(baks.len(), 2, "重复损坏读取应生成不冲突的 .corrupt-*.bak 文件");
    for bak in &baks {
        assert_eq!(std::fs::read(bak).unwrap(), raw_corrupt);
    }
    let _ = std::fs::remove_dir_all(&dir);

    // 场景 C2：0 字节截断文件且无 last-good 备份
    let zero_dir = unique_daily_test_dir("zero-no-backup");
    let zero_path = zero_dir.join("daily-state.json");
    std::fs::write(&zero_path, b"").unwrap();

    let loaded_zero = DailyState::load_from_path(&zero_path, "2026-11-30");
    assert_eq!(loaded_zero.today, "2026-11-30");
    assert_eq!(loaded_zero.companion_days, 0);
    assert!(
        std::fs::read(&zero_path).unwrap().is_empty(),
        "无 last-good 备份时 0 字节截断文件不得被静默覆盖"
    );
    assert!(!DailyState::last_good_path(&zero_path).exists());
    let zero_baks = list_corrupt_daily_backups(&zero_dir);
    assert_eq!(zero_baks.len(), 1);
    assert!(std::fs::read(&zero_baks[0]).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&zero_dir);
}

#[test]
fn daily_state_corrupt_and_zero_byte_with_last_good_recovers_data_and_preserves_bak() {
    let dir = unique_daily_test_dir("corrupt-with-last-good");
    let path = dir.join("daily-state.json");
    let last_good = DailyState::last_good_path(&path);

    let good = DailyState {
        today: "2026-11-30".into(),
        water_cups: 6,
        companion_days: 12,
        todos: vec![TodoItem::new("体检预约".into(), 0)],
        shelf_files: vec![PathBuf::from("C:/docs/plan.md")],
        ..Default::default()
    };
    good.save_to_path(&path).unwrap();
    assert!(last_good.is_file());

    // 1) 主文件被写坏（JSON 损坏）-> 保留 .corrupt-*.bak 并从 last-good 无损恢复
    let raw_corrupt = br#"{"today":"2026-11-30", BROKEN"#;
    std::fs::write(&path, raw_corrupt).unwrap();
    let recovered = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(recovered.today, "2026-11-30");
    assert_eq!(recovered.water_cups, 6);
    assert_eq!(recovered.companion_days, 12);
    assert_eq!(recovered.todos.len(), 1);
    assert_eq!(recovered.todos[0].text, "体检预约");
    assert_eq!(recovered.shelf_files, vec![PathBuf::from("C:/docs/plan.md")]);

    // 2) 主文件被截断为 0 字节 -> 追加新 .corrupt-*.bak 并从 last-good 无损恢复
    std::fs::write(&path, b"").unwrap();
    let recovered_zero = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(recovered_zero.water_cups, 6);
    assert_eq!(recovered_zero.companion_days, 12);
    assert_eq!(recovered_zero.todos.len(), 1);
    assert_eq!(recovered_zero.todos[0].text, "体检预约");
    assert_eq!(recovered_zero.shelf_files, vec![PathBuf::from("C:/docs/plan.md")]);

    let baks = list_corrupt_daily_backups(&dir);
    assert_eq!(baks.len(), 2, "损坏与 0 字节两次事故应分别留存 .corrupt-*.bak");
    let bak_contents: Vec<Vec<u8>> = baks.iter().map(|p| std::fs::read(p).unwrap()).collect();
    assert!(bak_contents.iter().any(|b| b.as_slice() == raw_corrupt));
    assert!(bak_contents.iter().any(|b| b.is_empty()));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daily_state_unreadable_locked_path_returns_default_without_clobbering() {
    let dir = unique_daily_test_dir("unreadable");
    let path = dir.join("daily-state.json");
    let last_good = DailyState::last_good_path(&path);

    let good = DailyState {
        today: "2026-11-29".into(),
        water_cups: 4,
        companion_days: 9,
        todos: vec![TodoItem::new("不丢数据".into(), 0)],
        ..Default::default()
    };
    good.save_to_path(&path).unwrap();

    let orig_primary = std::fs::read(&path).unwrap();
    let orig_backup = std::fs::read(&last_good).unwrap();

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .expect("acquire exclusive lock on daily-state.json");

        let (raw_state, allow_save) = DailyState::load_raw_from_path(&path);
        assert!(!allow_save, "文件被独占锁占用时绝不允许回写覆盖");
        assert!(raw_state.todos.is_empty());

        let loaded = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(loaded.today, "2026-11-30");
        assert_eq!(loaded.companion_days, 0);
        assert!(loaded.todos.is_empty());
    }

    #[cfg(not(windows))]
    {
        let dir_as_file = dir.join("locked-daily-state.json");
        std::fs::create_dir_all(&dir_as_file).unwrap();
        let (_raw_state, allow_save) = DailyState::load_raw_from_path(&dir_as_file);
        assert!(!allow_save, "路径不可读时绝不允许回写覆盖");
        let loaded = DailyState::load_from_path(&dir_as_file, "2026-11-30");
        assert_eq!(loaded.today, "2026-11-30");
        assert!(dir_as_file.is_dir());
    }

    assert_eq!(
        std::fs::read(&path).unwrap(),
        orig_primary,
        "暂时不可读场景下主文件必须完整保留"
    );
    assert_eq!(
        std::fs::read(&last_good).unwrap(),
        orig_backup,
        "暂时不可读场景下 last-good 备份必须完整保留"
    );
    assert!(
        list_corrupt_daily_backups(&dir).is_empty(),
        "暂时不可读并非 JSON 损坏，不应生成 .corrupt-*.bak"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daily_state_normal_day_rollover_resets_counters_keeps_todos_and_updates_last_good() {
    let dir = unique_daily_test_dir("rollover");
    let path = dir.join("daily-state.json");
    let last_good = DailyState::last_good_path(&path);

    let mut water_hours = [0; 24];
    water_hours[9] = 2;
    let day1 = DailyState {
        today: "2026-11-29".into(),
        water_cups: 5,
        water_hours,
        stretch_breaks: 3,
        focus_sessions: 4,
        focus_minutes: 100,
        sedentary_secs: 1800.0,
        water_elapsed_secs: 900.0,
        companion_days: 7,
        todos: vec![TodoItem::new("写周报".into(), 0)],
        shelf_files: vec![PathBuf::from("C:/work/notes.txt")],
        ..Default::default()
    };
    day1.save_to_path(&path).unwrap();

    let rolled = DailyState::load_from_path(&path, "2026-11-30");
    assert_eq!(rolled.today, "2026-11-30");
    assert_eq!(rolled.water_cups, 0);
    assert_eq!(rolled.water_hours, [0; 24]);
    assert_eq!(rolled.stretch_breaks, 0);
    assert_eq!(rolled.focus_sessions, 0);
    assert_eq!(rolled.focus_minutes, 0);
    assert_eq!(rolled.sedentary_secs, 0.0);
    assert_eq!(rolled.water_elapsed_secs, 0.0);
    assert_eq!(rolled.companion_days, 8);
    assert_eq!(rolled.todos.len(), 1);
    assert_eq!(rolled.todos[0].text, "写周报");
    assert_eq!(rolled.shelf_files, vec![PathBuf::from("C:/work/notes.txt")]);

    // 主文件与 last-good 备份应同步更新为次日翻转后的健康快照
    for file in [&path, &last_good] {
        let saved: DailyState =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(saved.today, "2026-11-30");
        assert_eq!(saved.water_cups, 0);
        assert_eq!(saved.stretch_breaks, 0);
        assert_eq!(saved.sedentary_secs, 0.0);
        assert_eq!(saved.companion_days, 8);
        assert_eq!(saved.todos.len(), 1);
        assert_eq!(saved.todos[0].text, "写周报");
        assert_eq!(saved.shelf_files, vec![PathBuf::from("C:/work/notes.txt")]);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_todo_json_deserializes_and_sanitize_backfills_ids_and_drops_orphan_reminders() {
    let legacy_json = r#"{
        "today": "2026-11-27",
        "todos": [
            {"text": "旧版单次待办", "repeat_mask": 0, "done_once": false, "done_on": null},
            {"text": "已勾完的重复待办", "repeat_mask": 31, "done_once": false, "done_on": "2026-11-27", "remind_time": "9:5", "nag_until_done": true},
            {"id": "dup-id", "text": "重复 ID 首条", "repeat_mask": 0, "remind_time": "bad-time", "nag_until_done": true},
            {"id": "dup-id", "text": "重复 ID 次条", "repeat_mask": 0, "remind_time": "09:30", "nag_until_done": true}
        ],
        "reminders": [
            {"id": "todo-due-todo-legacy-0", "kind": "Todo", "state": "Pending", "summary": "旧版单次待办 · 09:00", "created_unix": 1000, "expires_unix": 9000, "todo_id": "todo-legacy-0"},
            {"id": "todo-due-todo-legacy-1", "kind": "Todo", "state": "Pending", "summary": "已完成应清理", "created_unix": 1000, "expires_unix": 9000, "todo_id": "todo-legacy-1"},
            {"id": "todo-due-ghost", "kind": "Todo", "state": "Pending", "summary": "孤儿待办", "created_unix": 1000, "expires_unix": 9000, "todo_id": "ghost"}
        ]
    }"#;
    let mut state: DailyState = serde_json::from_str(legacy_json).expect("legacy DailyState JSON");
    state.sanitize_loaded();

    assert_eq!(state.todos[0].id, "todo-legacy-0");
    assert_eq!(state.todos[0].remind_time, None);
    assert!(!state.todos[0].nag_until_done);

    assert_eq!(state.todos[1].id, "todo-legacy-1");
    assert_eq!(state.todos[1].remind_time.as_deref(), Some("09:05"));
    assert!(state.todos[1].nag_until_done);

    assert_eq!(state.todos[2].id, "dup-id");
    assert_eq!(state.todos[2].remind_time, None);
    assert!(!state.todos[2].nag_until_done, "无效时刻应关闭持续催办");

    assert_eq!(state.todos[3].id, "todo-legacy-3");
    assert_eq!(state.todos[3].remind_time.as_deref(), Some("09:30"));

    assert_eq!(state.reminders.len(), 1);
    assert_eq!(state.reminders[0].id, "todo-due-todo-legacy-0");
}

#[test]
fn todo_past_time_guard_and_edit_todos_at_prune_stale_reminders() {
    let today = "2026-11-27";
    let fri = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
    let sat = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();

    // 1. 10:00 新建 09:00 每日待办：今日自动静音避免立即补弹，次日恢复触发
    let past_daily = TodoItem::new_scheduled(
        "晨会检查".into(),
        0b0111_1111,
        Some("09:00".into()),
        true,
    )
    .with_today_past_guard(today, 10 * 60);
    assert_eq!(past_daily.mute_remind_on.as_deref(), Some(today));
    assert!(past_daily.is_muted_today(today));
    assert!(!past_daily.is_due_undone(fri, today, 10 * 60));
    assert!(!past_daily.is_muted_today("2026-11-28"));
    assert!(past_daily.is_due_undone(sat, "2026-11-28", 9 * 60));

    // 2. 10:00 新建 14:00 待办：未过期，正常触发
    let future_item = TodoItem::new_scheduled(
        "下午评审".into(),
        0,
        Some("14:00".into()),
        false,
    )
    .with_today_past_guard(today, 10 * 60);
    assert_eq!(future_item.mute_remind_on, None);
    assert!(future_item.is_due_undone(fri, today, 14 * 60));

    // 3. edit_todos_at：修改时间为已过时刻应设今日静音；改为未来时刻解除静音；
    // 修改 repeat_mask 或开启 nag_until_done 应清理旧 Dismissed 提醒避免继续静默
    let mut daily = DailyState {
        today: today.into(),
        todos: vec![future_item],
        ..Default::default()
    };
    let tid = daily.todos[0].id.clone();
    let rem_id = format!("todo-due-{tid}");
    daily.reminders.push(PersistedReminder {
        id: rem_id.clone(),
        kind: PersistedReminderKind::Todo,
        state: PersistedReminderState::Dismissed,
        summary: "下午评审 · 14:00".into(),
        created_unix: 100,
        expires_unix: 2000,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: Some(tid.clone()),
    });

    // 仅将 repeat_mask 从 0 改为工作日（时刻未变），应清理旧 Dismissed 提醒
    daily.edit_todos_at(
        today,
        Some(10 * 60),
        vec![TodoEdit::Update {
            index: 0,
            text: "下午评审".into(),
            repeat_mask: 0b0001_1111,
            remind_time: Some("14:00".into()),
            nag_until_done: false,
        }],
    );
    assert!(
        daily.reminders.iter().all(|r| r.id != rem_id),
        "修改重复周期应清理旧的已忽略提醒"
    );
    assert_eq!(daily.todos[0].mute_remind_on, None);

    // 重新写入 Dismissed，然后开启 nag_until_done（时刻未变）-> 也应清理旧提醒
    daily.reminders.push(PersistedReminder {
        id: rem_id.clone(),
        kind: PersistedReminderKind::Todo,
        state: PersistedReminderState::Dismissed,
        summary: "下午评审 · 14:00".into(),
        created_unix: 100,
        expires_unix: 2000,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: Some(tid.clone()),
    });
    daily.edit_todos_at(
        today,
        Some(10 * 60),
        vec![TodoEdit::Update {
            index: 0,
            text: "下午评审".into(),
            repeat_mask: 0b0001_1111,
            remind_time: Some("14:00".into()),
            nag_until_done: true,
        }],
    );
    assert!(
        daily.reminders.iter().all(|r| r.id != rem_id),
        "开启每15分催办应清理旧的已忽略提醒"
    );

    // 10:00 将时刻改为 09:30 -> 今日静音；再改为 15:00 -> 解除静音
    daily.edit_todos_at(
        today,
        Some(10 * 60),
        vec![TodoEdit::Update {
            index: 0,
            text: "下午评审".into(),
            repeat_mask: 0b0001_1111,
            remind_time: Some("09:30".into()),
            nag_until_done: true,
        }],
    );
    assert_eq!(daily.todos[0].mute_remind_on.as_deref(), Some(today));

    daily.edit_todos_at(
        today,
        Some(10 * 60),
        vec![TodoEdit::Update {
            index: 0,
            text: "下午评审".into(),
            repeat_mask: 0b0001_1111,
            remind_time: Some("15:00".into()),
            nag_until_done: true,
        }],
    );
    assert_eq!(daily.todos[0].mute_remind_on, None);
}

#[test]
fn complete_todo_by_id_and_edit_todos_clean_persisted_todo_reminders() {
    let today = "2026-11-27";
    let fri = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
    let mut daily = DailyState {
        today: today.into(),
        ..Default::default()
    };
    let t1 = TodoItem::new_scheduled("上班打卡".into(), 0b0001_1111, Some("09:00".into()), true);
    let t2 = TodoItem::new_scheduled("单次提交材料".into(), 0, Some("14:00".into()), true);
    let t3 = TodoItem::new_scheduled("下班打卡".into(), 0b0001_1111, Some("18:00".into()), true);
    let id1 = t1.id.clone();
    let id2 = t2.id.clone();
    let id3 = t3.id.clone();
    assert!(t1.is_due_undone(fri, today, 9 * 60));
    assert!(!t1.is_due_undone(fri, today, 8 * 60 + 59));

    daily.add_todo_item(t1);
    daily.add_todo_item(t2);
    daily.add_todo_item(t3);
    for (tid, summary) in [
        (&id1, "上班打卡 · 09:00"),
        (&id2, "单次提交材料 · 14:00"),
        (&id3, "下班打卡 · 18:00"),
    ] {
        daily.reminders.push(PersistedReminder {
            id: format!("todo-due-{tid}"),
            kind: PersistedReminderKind::Todo,
            state: PersistedReminderState::Pending,
            summary: summary.into(),
            created_unix: 1000,
            expires_unix: 5000,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: Some(tid.clone()),
        });
    }

    // 1. complete_todo_by_id 完成重复待办并清理对应持久化提醒
    assert_eq!(daily.complete_todo_by_id(&id1, today).as_deref(), Some("上班打卡"));
    assert!(daily.todos[0].is_done(today));
    assert!(!daily.todos[0].is_due_undone(fri, today, 10 * 60));
    assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id1.as_str())));

    // 2. edit_todos(Update) 清除定时时刻时立即清理对应持久化提醒
    daily.edit_todos(
        today,
        [TodoEdit::Update {
            index: 1,
            text: "单次提交材料".into(),
            repeat_mask: 0,
            remind_time: None,
            nag_until_done: true,
        }],
    );
    assert_eq!(daily.todos[1].remind_time, None);
    assert!(!daily.todos[1].nag_until_done);
    assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id2.as_str())));

    // 3. edit_todos(Toggle -> done) 与 Remove 均立即清理对应持久化提醒
    daily.edit_todos(today, [TodoEdit::Toggle(2)]);
    assert!(daily.todos[2].is_done(today));
    assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id3.as_str())));

    // 重新放入一条提醒后测试 Remove 清理
    daily.reminders.push(PersistedReminder {
        id: format!("todo-due-{id3}"),
        kind: PersistedReminderKind::Todo,
        state: PersistedReminderState::Pending,
        summary: "下班打卡 · 18:00".into(),
        created_unix: 1000,
        expires_unix: 5000,
        snooze_until_unix: None,
        care_task_id: None,
        todo_id: Some(id3.clone()),
    });
    daily.edit_todos(today, [TodoEdit::Remove(2)]);
    assert!(daily.reminders.is_empty());
}

#[test]
fn settings_parse_hhmm_normalizes_fullwidth_colon_and_rejects_extra_segments() {
    assert_eq!(Settings::parse_hhmm("9:00"), Some(540));
    assert_eq!(Settings::parse_hhmm("9:5"), Some(545));
    assert_eq!(Settings::parse_hhmm("09:30"), Some(570));
    assert_eq!(Settings::parse_hhmm("09：30"), Some(570));
    assert_eq!(Settings::parse_hhmm("09:30:extra"), None);
    assert_eq!(Settings::parse_hhmm("09:30:00"), None);

    let valid = TodoItem::new_scheduled("晨会".into(), 0, Some("09：30".into()), true);
    assert_eq!(valid.remind_time.as_deref(), Some("09:30"));
    assert!(valid.nag_until_done);

    let rejected = TodoItem::new_scheduled("异常时间".into(), 0, Some("09:30:extra".into()), true);
    assert_eq!(rejected.remind_time, None);
    assert!(!rejected.nag_until_done);
}
