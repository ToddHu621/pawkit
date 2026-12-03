use super::ime_hotkey::{
    ImeHotkeyTracker, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RSHIFT, VK_SPACE,
};
use super::{
    friendly_privacy_app_name, ime_mode_from_status, is_chinese_lang_id, normalize_privacy_apps,
    ImeMode, PrivacyUsage, IME_CMODE_NATIVE,
};

#[test]
fn friendly_privacy_app_name_maps_known_non_packaged_and_packaged_apps() {
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files (x86)#Tencent#WeChat#WeChat.exe", true),
        "微信"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#Tencent#Weixin#Weixin.exe", true),
        "微信"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#Tencent#WeMeet#wemeetapp.exe", true),
        "腾讯会议"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#Google#Chrome#Application#chrome.exe", true),
        "Chrome"
    );
    assert_eq!(
        friendly_privacy_app_name(
            "C:#Program Files (x86)#Microsoft#Edge#Application#msedge.exe",
            true
        ),
        "Edge"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Users#dev#AppData#Local#Feishu#Feishu.exe", true),
        "飞书"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Users#dev#AppData#Local#Lark#Lark.exe", true),
        "飞书"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#DingDing#DingTalk.exe", true),
        "钉钉"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#Tencent#QQNT#QQ.exe", true),
        "QQ"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#obs-studio#bin#64bit#obs64.exe", true),
        "OBS"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Users#dev#Teams#ms-teams.exe", true),
        "Teams"
    );
    assert_eq!(
        friendly_privacy_app_name("C:#Users#dev#Zoom#bin#Zoom.exe", true),
        "Zoom"
    );
    assert_eq!(
        friendly_privacy_app_name("D:#Tools#MyVoiceRecorder.EXE", true),
        "MyVoiceRecorder"
    );

    assert_eq!(
        friendly_privacy_app_name("MSTeams_8wekyb3d8bbwe", false),
        "Teams"
    );
    assert_eq!(
        friendly_privacy_app_name("Microsoft.WindowsCamera_8wekyb3d8bbwe", false),
        "相机"
    );
    assert_eq!(
        friendly_privacy_app_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm", false),
        "WhatsAppDesktop"
    );
    assert_eq!(
        friendly_privacy_app_name("Clipchamp.Clipchamp_yxz26nhyzhsrt", false),
        "Clipchamp"
    );
}

#[test]
fn privacy_usage_deduplicates_sorts_and_diffs_cleanly() {
    let before = PrivacyUsage {
        mic_apps: normalize_privacy_apps(vec![
            "微信".into(),
            "Chrome".into(),
            "微信".into(),
            "".into(),
        ]),
        cam_apps: normalize_privacy_apps(vec!["腾讯会议".into()]),
    };
    assert_eq!(before.mic_apps, vec!["Chrome", "微信"]);
    assert_eq!(before.cam_apps, vec!["腾讯会议"]);

    let same = PrivacyUsage {
        mic_apps: normalize_privacy_apps(vec!["Chrome".into(), "微信".into()]),
        cam_apps: vec!["腾讯会议".into()],
    };
    assert_eq!(before, same);

    let after = PrivacyUsage {
        mic_apps: normalize_privacy_apps(vec!["Chrome".into()]),
        cam_apps: Vec::new(),
    };
    assert_ne!(before, after);
}

#[test]
fn ime_mode_parsing_handles_lang_ids_and_conversion_flags() {
    for zh in [0x0804_u16, 0x0404, 0x0C04, 0x1004, 0x1404] {
        assert!(is_chinese_lang_id(zh), "expected {zh:#06x} to be Chinese");
    }
    for non_zh in [0x0409_u16, 0x0809, 0x0411, 0x0412, 0x0000] {
        assert!(
            !is_chinese_lang_id(non_zh),
            "expected {non_zh:#06x} to be non-Chinese"
        );
    }

    assert_eq!(ime_mode_from_status(0, IME_CMODE_NATIVE), ImeMode::English);
    assert_eq!(ime_mode_from_status(1, 0), ImeMode::English);
    assert_eq!(ime_mode_from_status(1, 0x0400), ImeMode::English);
    assert_eq!(ime_mode_from_status(1, IME_CMODE_NATIVE), ImeMode::Chinese);
    assert_eq!(
        ime_mode_from_status(1, IME_CMODE_NATIVE | 0x0400),
        ImeMode::Chinese
    );
}

#[test]
fn ime_hotkey_tracker_detects_toggles_without_typing_or_window_switch_noise() {
    let mut tracker = ImeHotkeyTracker::new();

    // 1. Standalone Left Shift tap -> triggers on release.
    assert!(!tracker.on_key(VK_LSHIFT, true, 100));
    assert!(tracker.on_key(VK_LSHIFT, false, 220));

    // 2. Standalone Right Shift tap with auto-repeat within threshold -> triggers.
    assert!(!tracker.on_key(VK_RSHIFT, true, 1000));
    assert!(!tracker.on_key(VK_RSHIFT, true, 1300));
    assert!(tracker.on_key(VK_RSHIFT, false, 1400));

    // 3. Long Shift hold (e.g. Shift+drag or game sprint) -> does NOT trigger.
    assert!(!tracker.on_key(VK_LSHIFT, true, 2000));
    assert!(!tracker.on_key(VK_LSHIFT, false, 2900));

    // 4. Capital letter Shift+A -> does NOT trigger.
    assert!(!tracker.on_key(VK_LSHIFT, true, 3000));
    assert!(!tracker.on_key(0x41, true, 3040));
    assert!(!tracker.on_key(0x41, false, 3080));
    assert!(!tracker.on_key(VK_LSHIFT, false, 3120));

    // 5. Alt+Tab window switch -> does NOT trigger.
    assert!(!tracker.on_key(VK_LMENU, true, 4000));
    assert!(!tracker.on_key(0x09, true, 4040));
    assert!(!tracker.on_key(0x09, false, 4080));
    assert!(!tracker.on_key(VK_LMENU, false, 4120));

    // 6. Alt+Shift+Tab reverse window switch -> does NOT trigger.
    assert!(!tracker.on_key(VK_LMENU, true, 5000));
    assert!(!tracker.on_key(VK_LSHIFT, true, 5020));
    assert!(!tracker.on_key(0x09, true, 5050));
    assert!(!tracker.on_key(0x09, false, 5090));
    assert!(!tracker.on_key(VK_LSHIFT, false, 5120));
    assert!(!tracker.on_key(VK_LMENU, false, 5150));

    // 7. Ctrl+Shift+P shortcut -> does NOT trigger.
    assert!(!tracker.on_key(VK_LCONTROL, true, 6000));
    assert!(!tracker.on_key(VK_LSHIFT, true, 6020));
    assert!(!tracker.on_key(0x50, true, 6040));
    assert!(!tracker.on_key(0x50, false, 6080));
    assert!(!tracker.on_key(VK_LSHIFT, false, 6100));
    assert!(!tracker.on_key(VK_LCONTROL, false, 6120));

    // 8. Ctrl+Space -> triggers on Space release.
    assert!(!tracker.on_key(VK_LCONTROL, true, 7000));
    assert!(!tracker.on_key(VK_SPACE, true, 7040));
    assert!(tracker.on_key(VK_SPACE, false, 7090));
    assert!(!tracker.on_key(VK_LCONTROL, false, 7120));

    // 9. Alt+Shift (both orders) & standalone Ctrl+Shift -> trigger once on release.
    assert!(!tracker.on_key(VK_LMENU, true, 8000));
    assert!(!tracker.on_key(VK_LSHIFT, true, 8030));
    assert!(tracker.on_key(VK_LSHIFT, false, 8090));
    assert!(!tracker.on_key(VK_LMENU, false, 8120));

    assert!(!tracker.on_key(VK_LSHIFT, true, 8200));
    assert!(!tracker.on_key(VK_LMENU, true, 8230));
    assert!(tracker.on_key(VK_LMENU, false, 8290));
    assert!(!tracker.on_key(VK_LSHIFT, false, 8320));

    assert!(!tracker.on_key(VK_LCONTROL, true, 8400));
    assert!(!tracker.on_key(VK_LSHIFT, true, 8430));
    assert!(tracker.on_key(VK_LSHIFT, false, 8490));
    assert!(!tracker.on_key(VK_LCONTROL, false, 8520));

    // 10. Win+Space -> triggers on Space release AND commits on Win release.
    assert!(!tracker.on_key(VK_LWIN, true, 9000));
    assert!(!tracker.on_key(VK_SPACE, true, 9050));
    assert!(tracker.on_key(VK_SPACE, false, 9100));
    assert!(tracker.on_key(VK_LWIN, false, 9200));

    // 11. Win+D desktop toggle -> does NOT trigger.
    assert!(!tracker.on_key(VK_LWIN, true, 10000));
    assert!(!tracker.on_key(0x44, true, 10040));
    assert!(!tracker.on_key(0x44, false, 10080));
    assert!(!tracker.on_key(VK_LWIN, false, 10120));
}

#[test]
fn unitmask_decodes_drive_letters_cleanly() {
    use super::drive_letters_from_unitmask;
    assert!(drive_letters_from_unitmask(0).is_empty());
    // bit 4 = E:\, bit 6 = G:\
    assert_eq!(
        drive_letters_from_unitmask((1 << 4) | (1 << 6)),
        vec!["E:\\".to_owned(), "G:\\".to_owned()]
    );
}

#[test]
fn watcher_retry_delay_uses_exponential_backoff_capped_at_60s() {
    use super::watcher_retry_delay;
    use std::time::Duration;
    assert_eq!(watcher_retry_delay(1), Duration::from_secs(5));
    assert_eq!(watcher_retry_delay(2), Duration::from_secs(15));
    assert_eq!(watcher_retry_delay(3), Duration::from_secs(60));
    assert_eq!(watcher_retry_delay(4), Duration::from_secs(60));
    assert_eq!(watcher_retry_delay(99), Duration::from_secs(60));
}

#[test]
fn strip_exe_suffix_handles_utf8_cjk_names_without_panicking() {
    use super::strip_exe_suffix;
    assert_eq!(strip_exe_suffix("小黑盒"), "小黑盒");
    assert_eq!(strip_exe_suffix("微信.EXE"), "微信");
    assert_eq!(strip_exe_suffix("测试音频应用"), "测试音频应用");
    assert_eq!(strip_exe_suffix(".exe"), ".exe");
    assert_eq!(
        friendly_privacy_app_name("C:#Program Files#小黑盒", true),
        "小黑盒"
    );
}
