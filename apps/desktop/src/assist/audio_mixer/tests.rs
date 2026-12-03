use super::*;

#[test]
fn volume_algorithms_percentage_logarithmic_and_fixed_db_behave_accurately() {
    // 1. 百分比算法（线性步进）
    let mut cfg = VolumeMixerConfig {
        algorithm: VolumeStepAlgorithm::Percentage,
        step_percent: 5,
        ..Default::default()
    };
    assert!((step_scalar_volume(0.45, 1, &cfg, None) - 0.50).abs() < 1e-4);
    assert!((step_scalar_volume(0.45, -1, &cfg, None) - 0.40).abs() < 1e-4);
    assert_eq!(step_scalar_volume(0.02, -1, &cfg, None), 0.0);

    // 2. 跟随对数刻度（-40..0 dB 感知曲线，来回互逆且低音量区更细腻）
    cfg.algorithm = VolumeStepAlgorithm::Logarithmic;
    cfg.log_step_db = 2.0;
    let mid_scalar = from_log_display(0.5); // -20 dB -> 0.10
    assert!((mid_scalar - 0.10).abs() < 1e-3);
    assert!((to_log_display(mid_scalar) - 0.5).abs() < 1e-3);
    let up = step_scalar_volume(mid_scalar, 1, &cfg, None); // -18 dB -> ~0.1259
    assert!((amplitude_to_db(up) - (-18.0)).abs() < 0.05);
    let down = step_scalar_volume(up, -1, &cfg, None);
    assert!((down - mid_scalar).abs() < 1e-3);

    // 3. 固定 dB 算法（直接按 ±fixed_db_step 缩放幅度，-6 dB 约为一半幅度）
    cfg.algorithm = VolumeStepAlgorithm::FixedDb;
    cfg.fixed_db_step = 6.0;
    let half = step_scalar_volume(1.0, -1, &cfg, None);
    assert!((half - 0.5012).abs() < 0.01);
    let back = step_scalar_volume(half, 1, &cfg, None);
    assert!((back - 1.0).abs() < 0.01);
    // 静音 0.0 向上一步从 -40 dB 起跳
    let from_zero = step_scalar_volume(0.0, 1, &cfg, None);
    assert!(from_zero > 0.01 && from_zero < 0.05);
}

#[test]
fn volume_ceiling_clamps_both_specific_and_global_devices() {
    let mut cfg = VolumeMixerConfig::default();
    cfg.upsert_ceiling(String::new(), "全部播放设备".into(), 85, true);
    cfg.upsert_ceiling("dev-headset".into(), "耳机".into(), 60, true);

    // 独立设备天花板优先于全局天花板
    assert_eq!(cfg.ceiling_percent_for("dev-headset"), Some(60));
    assert_eq!(cfg.ceiling_percent_for("dev-speaker"), Some(85));

    let cap = cfg.ceiling_for("dev-headset");
    assert!((slider_to_scalar(1.0, VolumeStepAlgorithm::Percentage, cap) - 0.60).abs() < 1e-4);
    assert!((step_scalar_volume(0.58, 1, &cfg, cap) - 0.60).abs() < 1e-4);
    assert!((step_scalar_volume(0.75, 1, &cfg, cap) - 0.60).abs() < 1e-4);

    // 禁用规则后不再限制
    cfg.upsert_ceiling("dev-headset".into(), "耳机".into(), 60, false);
    assert_eq!(cfg.ceiling_percent_for("dev-headset"), Some(85));
}

#[test]
fn unmute_on_adjust_switches_work_independently_per_action() {
    let mut u = UnmuteOnAdjustConfig::default();
    assert!(u.allows(VolumeAdjustSource::VolumeKeys));
    assert!(u.allows(VolumeAdjustSource::AppVolume));
    assert!(u.allows(VolumeAdjustSource::Wheel));
    assert!(u.allows(VolumeAdjustSource::PanelSlider));

    u.wheel = false;
    u.app_volume = false;
    assert!(u.allows(VolumeAdjustSource::VolumeKeys));
    assert!(!u.allows(VolumeAdjustSource::AppVolume));
    assert!(!u.allows(VolumeAdjustSource::Wheel));
    assert!(u.allows(VolumeAdjustSource::PanelSlider));
}

#[test]
fn split_device_friendly_name_extracts_title_and_adapter() {
    assert_eq!(
        split_device_friendly_name("扬声器 (Realtek USB Audio)"),
        ("扬声器".to_string(), "(Realtek USB Audio)".to_string())
    );
    assert_eq!(
        split_device_friendly_name("AirPods Pro"),
        ("AirPods Pro".to_string(), String::new())
    );
    assert_eq!(
        short_device_adapter_tag("(2- Realtek(R) Audio)"),
        Some("Realtek".to_string())
    );
    assert_eq!(
        short_device_adapter_tag("(ToDesk Virtual Audio)"),
        Some("ToDesk".to_string())
    );
    assert_eq!(
        short_device_adapter_tag("(Hands-Free AG Audio)"),
        Some("免提".to_string())
    );
}

#[cfg(windows)]
#[test]
fn windows_friendly_app_names_and_wasapi_session_isolation_work() {
    use windows::Win32::Foundation::{S_FALSE, S_OK};

    // 回归验证：IsSystemSoundsSession() 返回 S_FALSE 表示普通应用，而 S_FALSE.is_ok() 为 true，
    // 因此必须严格比较 == S_OK，绝不能用 .is_ok()！
    assert_ne!(S_OK, S_FALSE);
    assert!(S_FALSE.is_ok());

    assert_eq!(
        platform_win::friendly_app_name(
            Some(&PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
            ""
        ),
        "微信"
    );
    assert_eq!(
        platform_win::friendly_app_name(
            Some(&PathBuf::from(r"C:\Program Files\Tencent\Weixin\Weixin.exe")),
            ""
        ),
        "微信"
    );
    assert_eq!(
        platform_win::friendly_app_name(
            Some(&PathBuf::from(r"C:\Program Files\QQMusic\QQMusic.exe")),
            ""
        ),
        "QQ音乐"
    );
    assert_eq!(
        platform_win::friendly_app_name(
            Some(&PathBuf::from(r"C:\Program Files\Google\Chrome\chrome.exe")),
            ""
        ),
        "Chrome"
    );
    assert_eq!(
        platform_win::friendly_app_name(
            Some(&PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\msedge.exe")),
            ""
        ),
        "Edge"
    );

    // 在本机真实 WASAPI 环境下枚举一次，确认不会崩溃且任何带可执行路径的应用都不会被误归类为系统声音
    let snap = platform_win::probe_once_for_test();
    for app in &snap.apps {
        if app.exe_path.is_some() {
            assert!(
                !app.is_system && app.app_key != platform_win::SYSTEM_SOUNDS_KEY,
                "带进程路径的应用 {:?} 不应被误归类为系统声音",
                app.display_name
            );
        }
        assert!(
            !app.device_id.is_empty(),
            "应用 {:?} 应绑定到具体音频设备 ID",
            app.display_name
        );
    }
    eprintln!(
        "[WASAPI 实测] 设备数={}，会话数={}，设备={:?}，应用={:?}",
        snap.devices.len(),
        snap.apps.len(),
        snap.devices
            .iter()
            .map(|d| format!("{}{}(默认={})", d.title, d.subtitle, d.is_default))
            .collect::<Vec<_>>(),
        snap.apps
            .iter()
            .map(|a| format!(
                "{}(sys={}, active={}, vol={}%, dev_tag={:?})",
                a.display_name,
                a.is_system,
                a.active,
                (a.volume * 100.0).round() as u32,
                a.device_tag
            ))
            .collect::<Vec<_>>()
    );
}
