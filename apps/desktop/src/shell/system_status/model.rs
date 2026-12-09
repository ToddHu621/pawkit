use std::time::{Duration, Instant};

#[allow(dead_code)]
const WATCHER_RETRY_BACKOFF_SECS: [u64; 3] = [5, 15, 60];

#[allow(dead_code)]
pub(super) fn watcher_retry_delay(failures: u32) -> Duration {
    let idx = (failures.saturating_sub(1) as usize).min(WATCHER_RETRY_BACKOFF_SECS.len() - 1);
    Duration::from_secs(WATCHER_RETRY_BACKOFF_SECS[idx])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioOutput {
    pub endpoint: String,
    pub friendly_name: String,
    pub percent: u8,
    pub muted: bool,
    pub bluetooth: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SystemStatus {
    pub output: Option<AudioOutput>,
    pub caps_lock: Option<bool>,
    pub num_lock: Option<bool>,
}

#[derive(Clone, Debug)]
pub(crate) struct SystemObservation {
    pub status: SystemStatus,
    pub sampled_at: Instant,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetworkKind {
    WiFi,
    Ethernet,
    Cellular,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NetworkState {
    Disconnected,
    LocalOnly { kind: NetworkKind },
    Connected { kind: NetworkKind, name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PowerSnapshot {
    pub ac_online: bool,
    pub has_battery: bool,
    pub battery_percent: Option<u8>,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UsbDriveEvent {
    pub seq: u64,
    pub arrived: bool,
    pub drive: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SystemEnvSnapshot {
    pub network: Option<NetworkState>,
    pub power: Option<PowerSnapshot>,
    pub usb_events: Vec<UsbDriveEvent>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SystemWatchConfig {
    pub system_status: bool,
    pub audio_output: bool,
    pub ime: bool,
    pub privacy: bool,
    pub network: bool,
    pub power: bool,
    pub usb: bool,
}

/// 将 `DEV_BROADCAST_VOLUME::dbcv_unitmask` 位掩码解码为标准盘符列表（例如 `["E:\\"]`）。
#[allow(dead_code)]
pub(crate) fn drive_letters_from_unitmask(unitmask: u32) -> Vec<String> {
    let mut out = Vec::new();
    for bit in 0..26u32 {
        if (unitmask & (1u32 << bit)) != 0 {
            let ch = (b'A' + bit as u8) as char;
            out.push(format!("{ch}:\\"));
        }
    }
    out
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImeMode {
    Chinese,
    English,
}

/// 收起态胶囊原生常驻「中 / 英 + 大写/数字锁定」轻量只读状态灯快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InputLampState {
    pub ime: Option<ImeMode>,
    pub caps_lock: bool,
    pub num_lock: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PrivacyUsage {
    pub mic_apps: Vec<String>,
    pub cam_apps: Vec<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExtendedSystemObservation {
    pub ime_mode: Option<ImeMode>,
    pub ime_hotkey_triggered: u64,
    pub privacy: PrivacyUsage,
    pub sampled_at: Instant,
    pub generation: u64,
}

#[allow(dead_code)]
pub(super) const IMC_GETCONVERSIONMODE: usize = 0x0001;
#[allow(dead_code)]
pub(super) const IMC_GETOPENSTATUS: usize = 0x0005;
#[allow(dead_code)]
pub(super) const IME_CMODE_NATIVE: usize = 0x0001;

/// 判断 `HKL` 低 16 位语言标识符是否属于中文键盘布局。
#[allow(dead_code)]
pub(crate) fn is_chinese_lang_id(lang_id: u16) -> bool {
    matches!(
        lang_id,
        0x0804 | 0x0404 | 0x0C04 | 0x1004 | 0x1404 | 0x7804 | 0x7C04
    ) || (lang_id & 0x03FF) == 0x0004
}

/// 根据 `IMC_GETOPENSTATUS` 与 `IMC_GETCONVERSIONMODE` 返回值解析中/英文模式。
#[allow(dead_code)]
pub(crate) fn ime_mode_from_status(open_status: usize, conversion_mode: usize) -> ImeMode {
    if open_status != 0 && (conversion_mode & IME_CMODE_NATIVE) != 0 {
        ImeMode::Chinese
    } else {
        ImeMode::English
    }
}

/// 将 Windows `ConsentStore` 注册表子键名规范化为易读的应用名称。
#[allow(dead_code)]
pub(crate) fn friendly_privacy_app_name(subkey: &str, non_packaged: bool) -> String {
    let trimmed = subkey.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if non_packaged {
        let leaf = trimmed
            .rsplit(['#', '\\', '/'])
            .find(|segment| !segment.is_empty())
            .unwrap_or(trimmed)
            .trim();
        let lower = leaf.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "wechat.exe" | "weixin.exe" => Some("微信"),
            "wemeetapp.exe" | "wemeet.exe" => Some("腾讯会议"),
            "chrome.exe" => Some("Chrome"),
            "msedge.exe" => Some("Edge"),
            "feishu.exe" | "lark.exe" => Some("飞书"),
            "dingtalk.exe" => Some("钉钉"),
            "qq.exe" => Some("QQ"),
            "obs64.exe" | "obs32.exe" | "obs.exe" => Some("OBS"),
            "teams.exe" | "ms-teams.exe" => Some("Teams"),
            "zoom.exe" => Some("Zoom"),
            "wxwork.exe" => Some("企业微信"),
            "firefox.exe" => Some("Firefox"),
            "discord.exe" => Some("Discord"),
            "slack.exe" => Some("Slack"),
            "telegram.exe" => Some("Telegram"),
            _ => None,
        };
        if let Some(name) = mapped {
            return name.to_owned();
        }
        return strip_exe_suffix(leaf).to_owned();
    }

    // UWP / Packaged 应用：`PackageName_PublisherId`
    let without_publisher = match trimmed.rsplit_once('_') {
        Some((prefix, suffix))
            if !prefix.is_empty()
                && !suffix.is_empty()
                && suffix.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            prefix
        }
        _ => trimmed,
    };
    let lower = without_publisher.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "msteams" | "microsoftteams" | "microsoft.teams" => Some("Teams"),
        "microsoft.microsoftedge" => Some("Edge"),
        "microsoft.windowscamera" => Some("相机"),
        "microsoft.windowssoundrecorder" | "microsoft.soundrecorder" => Some("录音机"),
        _ if lower.starts_with("tencentwechat") => Some("微信"),
        _ => None,
    };
    if let Some(name) = mapped {
        return name.to_owned();
    }
    without_publisher
        .rsplit('.')
        .find(|segment| !segment.is_empty())
        .unwrap_or(without_publisher)
        .to_owned()
}

#[allow(dead_code)]
pub(super) fn strip_exe_suffix(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() > 4 && b[b.len() - 4..].eq_ignore_ascii_case(b".exe") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

#[allow(dead_code)]
pub(super) fn normalize_privacy_apps(mut apps: Vec<String>) -> Vec<String> {
    apps.retain(|name| !name.is_empty());
    apps.sort();
    apps.dedup();
    apps
}
