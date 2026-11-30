//! 系统主音量、静音、大写/数字锁定、音频输出切换、输入法中英文模式、麦克风/摄像头隐私占用、
//! 网络连接状态、本机电源电量及 USB 可移动磁盘插拔的本机观察。
//! 采样、WinRT/Win32 事件窗口与注册表监听均与界面线程分离。

use std::time::{Duration, Instant};

#[allow(dead_code)]
const WATCHER_RETRY_BACKOFF_SECS: [u64; 3] = [5, 15, 60];

#[allow(dead_code)]
fn watcher_retry_delay(failures: u32) -> Duration {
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
const IMC_GETCONVERSIONMODE: usize = 0x0001;
#[allow(dead_code)]
const IMC_GETOPENSTATUS: usize = 0x0005;
#[allow(dead_code)]
const IME_CMODE_NATIVE: usize = 0x0001;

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
fn strip_exe_suffix(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() > 4 && b[b.len() - 4..].eq_ignore_ascii_case(b".exe") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

#[allow(dead_code)]
fn normalize_privacy_apps(mut apps: Vec<String>) -> Vec<String> {
    apps.retain(|name| !name.is_empty());
    apps.sort();
    apps.dedup();
    apps
}

#[allow(dead_code)]
mod ime_hotkey {
    pub(crate) const VK_SHIFT: u32 = 0x10;
    pub(crate) const VK_CONTROL: u32 = 0x11;
    pub(crate) const VK_MENU: u32 = 0x12;
    pub(crate) const VK_SPACE: u32 = 0x20;
    pub(crate) const VK_LWIN: u32 = 0x5B;
    pub(crate) const VK_RWIN: u32 = 0x5C;
    pub(crate) const VK_LSHIFT: u32 = 0xA0;
    pub(crate) const VK_RSHIFT: u32 = 0xA1;
    pub(crate) const VK_LCONTROL: u32 = 0xA2;
    pub(crate) const VK_RCONTROL: u32 = 0xA3;
    pub(crate) const VK_LMENU: u32 = 0xA4;
    pub(crate) const VK_RMENU: u32 = 0xA5;

    const MAX_SHIFT_TAP_MS: u32 = 650;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Candidate {
        #[default]
        None,
        ShiftTap {
            vk: u32,
            down_time_ms: u32,
        },
        AltShift,
        CtrlShift,
        CtrlSpace,
        WinSpace,
    }

    /// 识别有意触发输入法切换的按键组合，过滤普通输入和窗口切换（如 Shift+A、Alt+Tab）。
    #[derive(Clone, Copy, Debug, Default)]
    pub(crate) struct ImeHotkeyTracker {
        lshift: bool,
        rshift: bool,
        lctrl: bool,
        rctrl: bool,
        lalt: bool,
        ralt: bool,
        lwin: bool,
        rwin: bool,
        dirty: bool,
        win_space_commit_on_win_up: bool,
        candidate: Candidate,
    }

    impl ImeHotkeyTracker {
        pub(crate) const fn new() -> Self {
            Self {
                lshift: false,
                rshift: false,
                lctrl: false,
                rctrl: false,
                lalt: false,
                ralt: false,
                lwin: false,
                rwin: false,
                dirty: false,
                win_space_commit_on_win_up: false,
                candidate: Candidate::None,
            }
        }

        fn shift_down(&self) -> bool {
            self.lshift || self.rshift
        }

        fn ctrl_down(&self) -> bool {
            self.lctrl || self.rctrl
        }

        fn alt_down(&self) -> bool {
            self.lalt || self.ralt
        }

        fn win_down(&self) -> bool {
            self.lwin || self.rwin
        }

        fn any_modifier_down(&self) -> bool {
            self.shift_down() || self.ctrl_down() || self.alt_down() || self.win_down()
        }

        /// 清理可能因 UAC / 锁屏安全桌面漏收抬起事件而卡住的修饰键状态。
        #[cfg(windows)]
        pub(crate) fn clear_stale_modifiers(&mut self, current_vk: u32, mut is_physically_down: impl FnMut(u32) -> bool) {
            let mut check = |flag: &mut bool, vk: u32| {
                if *flag && vk != current_vk && !is_physically_down(vk) {
                    *flag = false;
                }
            };
            check(&mut self.lshift, VK_LSHIFT);
            check(&mut self.rshift, VK_RSHIFT);
            check(&mut self.lctrl, VK_LCONTROL);
            check(&mut self.rctrl, VK_RCONTROL);
            check(&mut self.lalt, VK_LMENU);
            check(&mut self.ralt, VK_RMENU);
            check(&mut self.lwin, VK_LWIN);
            check(&mut self.rwin, VK_RWIN);
            if !self.any_modifier_down() {
                self.dirty = false;
                self.win_space_commit_on_win_up = false;
                self.candidate = Candidate::None;
            }
        }

        pub(crate) fn on_key(&mut self, vk: u32, is_down: bool, time_ms: u32) -> bool {
            if is_down {
                self.handle_down(vk, time_ms);
                false
            } else {
                self.handle_up(vk, time_ms)
            }
        }

        fn handle_down(&mut self, vk: u32, time_ms: u32) {
            match vk {
                VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                    let slot = if vk == VK_RSHIFT {
                        &mut self.rshift
                    } else {
                        &mut self.lshift
                    };
                    let was_down = *slot;
                    *slot = true;
                    if was_down {
                        if let Candidate::ShiftTap { down_time_ms, .. } = self.candidate {
                            if time_ms.wrapping_sub(down_time_ms) > MAX_SHIFT_TAP_MS {
                                self.candidate = Candidate::None;
                                self.dirty = true;
                            }
                        }
                        return;
                    }
                    if self.dirty {
                        self.candidate = Candidate::None;
                    } else if !self.ctrl_down() && !self.alt_down() && !self.win_down() {
                        if !(self.lshift && self.rshift) {
                            self.candidate = Candidate::ShiftTap {
                                vk,
                                down_time_ms: time_ms,
                            };
                        } else {
                            self.candidate = Candidate::None;
                            self.dirty = true;
                        }
                    } else if self.alt_down() && !self.ctrl_down() && !self.win_down() {
                        self.candidate = Candidate::AltShift;
                    } else if self.ctrl_down() && !self.alt_down() && !self.win_down() {
                        self.candidate = Candidate::CtrlShift;
                    } else {
                        self.candidate = Candidate::None;
                        self.dirty = true;
                    }
                }
                VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                    let slot = if vk == VK_RCONTROL {
                        &mut self.rctrl
                    } else {
                        &mut self.lctrl
                    };
                    let was_down = *slot;
                    *slot = true;
                    if was_down {
                        return;
                    }
                    if !self.dirty && self.shift_down() && !self.alt_down() && !self.win_down() {
                        self.candidate = Candidate::CtrlShift;
                    } else if self.alt_down() || self.win_down() {
                        self.candidate = Candidate::None;
                        self.dirty = true;
                    } else if self.candidate != Candidate::None {
                        self.candidate = Candidate::None;
                    }
                }
                VK_LMENU | VK_RMENU | VK_MENU => {
                    let slot = if vk == VK_RMENU {
                        &mut self.ralt
                    } else {
                        &mut self.lalt
                    };
                    let was_down = *slot;
                    *slot = true;
                    if was_down {
                        return;
                    }
                    if !self.dirty && self.shift_down() && !self.ctrl_down() && !self.win_down() {
                        self.candidate = Candidate::AltShift;
                    } else if self.ctrl_down() || self.win_down() {
                        self.candidate = Candidate::None;
                        self.dirty = true;
                    } else if self.candidate != Candidate::None {
                        self.candidate = Candidate::None;
                    }
                }
                VK_LWIN | VK_RWIN => {
                    let slot = if vk == VK_RWIN {
                        &mut self.rwin
                    } else {
                        &mut self.lwin
                    };
                    let was_down = *slot;
                    *slot = true;
                    if was_down {
                        return;
                    }
                    if self.shift_down() || self.ctrl_down() || self.alt_down() {
                        self.candidate = Candidate::None;
                        self.dirty = true;
                    } else {
                        self.candidate = Candidate::None;
                    }
                }
                VK_SPACE => {
                    if !self.dirty && self.ctrl_down() && !self.alt_down() && !self.win_down() && !self.shift_down() {
                        self.candidate = Candidate::CtrlSpace;
                    } else if !self.dirty && self.win_down() && !self.ctrl_down() && !self.alt_down() && !self.shift_down() {
                        self.candidate = Candidate::WinSpace;
                    } else {
                        self.candidate = Candidate::None;
                        if self.any_modifier_down() {
                            self.dirty = true;
                        }
                    }
                }
                _ => {
                    self.candidate = Candidate::None;
                    self.win_space_commit_on_win_up = false;
                    if self.any_modifier_down() {
                        self.dirty = true;
                    }
                }
            }
        }

        fn handle_up(&mut self, vk: u32, time_ms: u32) -> bool {
            let mut triggered = false;
            match vk {
                VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                    if vk == VK_RSHIFT {
                        self.rshift = false;
                    } else if vk == VK_LSHIFT {
                        self.lshift = false;
                    } else {
                        self.lshift = false;
                        self.rshift = false;
                    }
                    match self.candidate {
                        Candidate::ShiftTap {
                            vk: down_vk,
                            down_time_ms,
                        } if down_vk == vk || vk == VK_SHIFT => {
                            if time_ms.wrapping_sub(down_time_ms) <= MAX_SHIFT_TAP_MS {
                                triggered = true;
                            }
                            self.candidate = Candidate::None;
                        }
                        Candidate::AltShift | Candidate::CtrlShift => {
                            triggered = true;
                            self.candidate = Candidate::None;
                        }
                        _ => {}
                    }
                }
                VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                    if vk == VK_RCONTROL {
                        self.rctrl = false;
                    } else if vk == VK_LCONTROL {
                        self.lctrl = false;
                    } else {
                        self.lctrl = false;
                        self.rctrl = false;
                    }
                    if matches!(self.candidate, Candidate::CtrlShift | Candidate::CtrlSpace) {
                        triggered = true;
                        self.candidate = Candidate::None;
                    }
                }
                VK_LMENU | VK_RMENU | VK_MENU => {
                    if vk == VK_RMENU {
                        self.ralt = false;
                    } else if vk == VK_LMENU {
                        self.lalt = false;
                    } else {
                        self.lalt = false;
                        self.ralt = false;
                    }
                    if self.candidate == Candidate::AltShift {
                        triggered = true;
                        self.candidate = Candidate::None;
                    }
                }
                VK_LWIN | VK_RWIN => {
                    if vk == VK_RWIN {
                        self.rwin = false;
                    } else {
                        self.lwin = false;
                    }
                    if self.candidate == Candidate::WinSpace {
                        triggered = true;
                        self.candidate = Candidate::None;
                        self.win_space_commit_on_win_up = false;
                    } else if self.win_space_commit_on_win_up && !self.win_down() {
                        // Windows 10/11 的 Win+Space 切换器在松开 Win 键时提交目标布局。
                        triggered = true;
                        self.win_space_commit_on_win_up = false;
                    }
                }
                VK_SPACE => match self.candidate {
                    Candidate::CtrlSpace => {
                        triggered = true;
                        self.candidate = Candidate::None;
                    }
                    Candidate::WinSpace => {
                        triggered = true;
                        self.candidate = Candidate::None;
                        if self.win_down() {
                            self.win_space_commit_on_win_up = true;
                        }
                    }
                    _ => {}
                },
                _ => {}
            }

            if !self.any_modifier_down() {
                self.dirty = false;
                self.win_space_commit_on_win_up = false;
            }
            triggered
        }
    }
}

#[cfg(windows)]
pub(crate) use windows_observer::SystemStatusObserver;

#[cfg(not(windows))]
pub(crate) struct SystemStatusObserver;

#[cfg(not(windows))]
impl SystemStatusObserver {
    pub fn start(_: impl Fn() + Send + 'static) -> Self {
        Self
    }
    pub fn set_enabled(&mut self, _: bool) {}
    #[allow(dead_code)]
    pub fn set_features(&mut self, _: bool, _: bool, _: bool) {}
    pub fn set_watch_config(&mut self, _: SystemWatchConfig) {}
    pub fn snapshot(&self) -> Option<SystemObservation> {
        None
    }
    #[allow(dead_code)]
    pub fn extended_snapshot(&self) -> Option<ExtendedSystemObservation> {
        None
    }
    pub fn env_snapshot(&self) -> SystemEnvSnapshot {
        SystemEnvSnapshot::default()
    }
}

#[cfg(windows)]
mod windows_observer {
    use super::ime_hotkey::ImeHotkeyTracker;
    use super::{
        drive_letters_from_unitmask, friendly_privacy_app_name, ime_mode_from_status,
        is_chinese_lang_id, normalize_privacy_apps, watcher_retry_delay, AudioOutput,
        ExtendedSystemObservation, ImeMode, NetworkKind, NetworkState, PowerSnapshot, PrivacyUsage,
        SystemEnvSnapshot, SystemObservation, SystemStatus, SystemWatchConfig, UsbDriveEvent,
        IMC_GETCONVERSIONMODE, IMC_GETOPENSTATUS,
    };
    use std::cell::{Cell, RefCell};
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    };
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};
    use windows::core::{s, w, GUID, PCWSTR, PWSTR};
    use windows::Foundation::EventRegistrationToken;
    use windows::Networking::Connectivity::{
        ConnectionProfile, NetworkConnectivityLevel, NetworkInformation,
        NetworkStatusChangedEventHandler,
    };
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, HINSTANCE, HWND,
        LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM,
    };
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Power::{
        GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification,
        HPOWERNOTIFY, SYSTEM_POWER_STATUS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegNotifyChangeKeyValue, RegOpenKeyExW, RegQueryValueExW,
        HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
        REG_NOTIFY_CHANGE_NAME, REG_QWORD, REG_VALUE_TYPE,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, SetEvent, WaitForSingleObject, INFINITE,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, GetKeyboardLayout, VK_CAPITAL, VK_NUMLOCK,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetForegroundWindow, GetWindowThreadProcessId, MsgWaitForMultipleObjects, PeekMessageW,
        RegisterClassW, SendMessageTimeoutW, SetWindowsHookExW, TranslateMessage,
        UnhookWindowsHookEx, DBTF_MEDIA, DBTF_NET, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE,
        DBT_DEVTYP_VOLUME, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_HDR, DEV_BROADCAST_VOLUME,
        HHOOK, KBDLLHOOKSTRUCT, MSG, PBT_APMPOWERSTATUSCHANGE, PBT_POWERSETTINGCHANGE, PM_REMOVE,
        QS_ALLINPUT, SMTO_ABORTIFHUNG, WH_KEYBOARD_LL, WM_DEVICECHANGE, WM_KEYDOWN, WM_KEYUP,
        WM_POWERBROADCAST, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    const WM_IME_CONTROL: u32 = 0x0283;
    const IME_QUERY_TIMEOUT_MS: u32 = 35;
    const IME_HOTKEY_FOLLOWUP_DELAY: Duration = Duration::from_millis(45);
    const IME_HOTKEY_RECHECK_DELAY: Duration = Duration::from_millis(75);
    const POLL_INTERVAL_MS: u32 = 240;
    const PRIVACY_HEARTBEAT_MS: u32 = 1_000;
    const NET_DEBOUNCE_DELAY: Duration = Duration::from_millis(350);
    const POWER_HEARTBEAT_SECS: u64 = 15;
    const MAX_USB_EVENT_RING: usize = 16;

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    // GUID_ACDC_POWER_SOURCE {5D3E9A59-E9D5-4B00-A6BD-FF34FF516548}
    const GUID_ACDC_POWER_SOURCE: GUID = GUID::from_u128(0x5d3e9a59_e9d5_4b00_a6bd_ff34ff516548);
    // GUID_BATTERY_PERCENTAGE_REMAINING {A7AD8041-B45A-4CAE-87A3-EECBB468A9E1}
    const GUID_BATTERY_PERCENTAGE_REMAINING: GUID =
        GUID::from_u128(0xa7ad8041_b45a_4cae_87a3_eecbb468a9e1);
    // PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, pid 14
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    const FLAG_SYSTEM_ALERTS: u8 = 1 << 0;
    const FLAG_IME: u8 = 1 << 1;
    const FLAG_PRIVACY: u8 = 1 << 2;
    const FLAG_AUDIO_OUTPUT: u8 = 1 << 3;
    const FLAG_NETWORK: u8 = 1 << 4;
    const FLAG_POWER: u8 = 1 << 5;
    const FLAG_USB: u8 = 1 << 6;

    const MIC_CONSENT_PATH: PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone");
    const CAM_CONSENT_PATH: PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam");
    const LAST_USED_START: PCWSTR = w!("LastUsedTimeStart");
    const LAST_USED_STOP: PCWSTR = w!("LastUsedTimeStop");

    static CAPS_ON: AtomicBool = AtomicBool::new(false);
    static CAPS_DOWN: AtomicBool = AtomicBool::new(false);
    static NUM_ON: AtomicBool = AtomicBool::new(false);
    static NUM_DOWN: AtomicBool = AtomicBool::new(false);
    static CAPS_WATCHING: AtomicBool = AtomicBool::new(false);
    static IME_WATCHING: AtomicBool = AtomicBool::new(false);
    static IME_HOTKEY_COUNTER: AtomicU64 = AtomicU64::new(0);
    static WAKE_EVENT_RAW: AtomicUsize = AtomicUsize::new(0);

    struct PendingWindowEvents {
        power_changed: bool,
        usb_queue: Vec<(bool, String)>,
    }

    thread_local! {
        static IME_TRACKER: Cell<ImeHotkeyTracker> = const { Cell::new(ImeHotkeyTracker::new()) };
        static WINDOW_EVENTS: RefCell<PendingWindowEvents> = const {
            RefCell::new(PendingWindowEvents {
                power_changed: false,
                usb_queue: Vec::new(),
            })
        };
    }

    struct WinEvent(HANDLE);

    unsafe impl Send for WinEvent {}
    unsafe impl Sync for WinEvent {}

    impl WinEvent {
        fn new(manual_reset: bool) -> Option<Self> {
            let handle = unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }.ok()?;
            Some(Self(handle))
        }

        fn signal(&self) {
            unsafe {
                let _ = SetEvent(self.0);
            }
        }

        fn handle(&self) -> HANDLE {
            self.0
        }

        fn reset(&self) {
            unsafe {
                let _ = ResetEvent(self.0);
            }
        }

        fn is_signaled(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
        }
    }

    impl Drop for WinEvent {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    struct RegKey(HKEY);

    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    fn sync_caps_baseline() {
        unsafe {
            CAPS_ON.store(
                GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0,
                Ordering::Relaxed,
            );
            CAPS_DOWN.store(
                GetAsyncKeyState(i32::from(VK_CAPITAL.0)) < 0,
                Ordering::Relaxed,
            );
            NUM_ON.store(
                GetKeyState(i32::from(VK_NUMLOCK.0)) & 1 != 0,
                Ordering::Relaxed,
            );
            NUM_DOWN.store(
                GetAsyncKeyState(i32::from(VK_NUMLOCK.0)) < 0,
                Ordering::Relaxed,
            );
        }
    }

    fn reset_ime_tracker() {
        IME_TRACKER.with(|tracker| tracker.set(ImeHotkeyTracker::new()));
    }

    // 低级键盘钩子由已有 Win32 消息循环处理，同时观察 Caps Lock 与输入法切换快捷键。
    // GetKeyState 只用来建立基线，无法单独观察发往其他进程的键盘消息。
    struct KeyboardHook(HHOOK);

    impl KeyboardHook {
        fn install(wake_event: HANDLE, watch_caps: bool, watch_ime: bool) -> Option<Self> {
            unsafe {
                if watch_caps {
                    sync_caps_baseline();
                }
                if watch_ime {
                    reset_ime_tracker();
                }
                WAKE_EVENT_RAW.store(wake_event.0 as usize, Ordering::Release);
                let module = HINSTANCE(GetModuleHandleW(None).ok()?.0);
                let hook =
                    match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_event), module, 0) {
                        Ok(hook) => hook,
                        Err(_) => {
                            WAKE_EVENT_RAW.store(0, Ordering::Release);
                            return None;
                        }
                    };
                CAPS_WATCHING.store(watch_caps, Ordering::Release);
                IME_WATCHING.store(watch_ime, Ordering::Release);
                Some(Self(hook))
            }
        }
    }

    impl Drop for KeyboardHook {
        fn drop(&mut self) {
            CAPS_WATCHING.store(false, Ordering::Release);
            IME_WATCHING.store(false, Ordering::Release);
            WAKE_EVENT_RAW.store(0, Ordering::Release);
            unsafe {
                let _ = UnhookWindowsHookEx(self.0);
            }
        }
    }

    fn signal_worker_from_hook() {
        let raw = WAKE_EVENT_RAW.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(raw as *mut core::ffi::c_void));
            }
        }
    }

    unsafe extern "system" fn keyboard_event(
        code: i32,
        message: WPARAM,
        data: LPARAM,
    ) -> LRESULT {
        if code == 0 && data.0 != 0 {
            let event = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
            let msg = message.0 as u32;
            let is_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);

            if CAPS_WATCHING.load(Ordering::Acquire) {
                if event.vkCode == u32::from(VK_CAPITAL.0) {
                    if is_down {
                        if !CAPS_DOWN.swap(true, Ordering::Relaxed) {
                            CAPS_ON.fetch_xor(true, Ordering::Relaxed);
                            signal_worker_from_hook();
                        }
                    } else if is_up {
                        CAPS_DOWN.store(false, Ordering::Relaxed);
                    }
                } else if event.vkCode == u32::from(VK_NUMLOCK.0) {
                    if is_down {
                        if !NUM_DOWN.swap(true, Ordering::Relaxed) {
                            NUM_ON.fetch_xor(true, Ordering::Relaxed);
                            signal_worker_from_hook();
                        }
                    } else if is_up {
                        NUM_DOWN.store(false, Ordering::Relaxed);
                    }
                }
            }

            if (is_down || is_up) && IME_WATCHING.load(Ordering::Acquire) {
                let triggered = IME_TRACKER.with(|cell| {
                    let mut tracker = cell.get();
                    if is_down {
                        tracker.clear_stale_modifiers(event.vkCode, |vk| unsafe {
                            GetAsyncKeyState(vk as i32) < 0
                        });
                    }
                    let triggered = tracker.on_key(event.vkCode, is_down, event.time);
                    cell.set(tracker);
                    triggered
                });
                if triggered {
                    IME_HOTKEY_COUNTER.fetch_add(1, Ordering::AcqRel);
                    signal_worker_from_hook();
                }
            }
        }
        unsafe { CallNextHookEx(None, code, message, data) }
    }

    type ImmGetDefaultImeWndFn = unsafe extern "system" fn(HWND) -> HWND;

    fn imm_get_default_ime_wnd() -> Option<ImmGetDefaultImeWndFn> {
        static FN_PTR: OnceLock<Option<ImmGetDefaultImeWndFn>> = OnceLock::new();
        *FN_PTR.get_or_init(|| unsafe {
            let module = GetModuleHandleW(w!("imm32.dll"))
                .or_else(|_| LoadLibraryW(w!("imm32.dll")))
                .ok()?;
            let proc = GetProcAddress(module, s!("ImmGetDefaultIMEWnd"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                ImmGetDefaultImeWndFn,
            >(proc))
        })
    }

    fn read_foreground_ime_mode() -> Option<ImeMode> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let tid = GetWindowThreadProcessId(hwnd, None);
            if tid == 0 {
                return None;
            }
            let hkl = GetKeyboardLayout(tid);
            if hkl.0.is_null() {
                return None;
            }
            let lang_id = ((hkl.0 as usize) & 0xFFFF) as u16;
            if !is_chinese_lang_id(lang_id) {
                return Some(ImeMode::English);
            }

            let get_ime_wnd = imm_get_default_ime_wnd()?;
            let ime_hwnd = get_ime_wnd(hwnd);
            if ime_hwnd.0.is_null() {
                return None;
            }

            let mut open_res = 0_usize;
            let open_ok = SendMessageTimeoutW(
                ime_hwnd,
                WM_IME_CONTROL,
                WPARAM(IMC_GETOPENSTATUS),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                IME_QUERY_TIMEOUT_MS,
                Some(&mut open_res),
            );
            if open_ok.0 == 0 {
                return None;
            }
            if open_res == 0 {
                return Some(ImeMode::English);
            }

            let mut conv_res = 0_usize;
            let conv_ok = SendMessageTimeoutW(
                ime_hwnd,
                WM_IME_CONTROL,
                WPARAM(IMC_GETCONVERSIONMODE),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                IME_QUERY_TIMEOUT_MS,
                Some(&mut conv_res),
            );
            if conv_ok.0 == 0 {
                return None;
            }
            Some(ime_mode_from_status(open_res, conv_res))
        }
    }

    fn eq_wide_ascii_ignore_case(wide: &[u16], ascii: &str) -> bool {
        wide.len() == ascii.len()
            && wide.iter().zip(ascii.bytes()).all(|(&w, b)| {
                u8::try_from(w).is_ok_and(|wb| wb.eq_ignore_ascii_case(&b))
            })
    }

    unsafe fn read_reg_qword(key: HKEY, name: PCWSTR) -> Option<u64> {
        let mut value_type = REG_VALUE_TYPE::default();
        let mut buf = [0_u8; 8];
        let mut size = buf.len() as u32;
        let rc = RegQueryValueExW(
            key,
            name,
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        if rc == ERROR_SUCCESS && value_type == REG_QWORD && size == 8 {
            Some(u64::from_le_bytes(buf))
        } else {
            None
        }
    }

    unsafe fn is_consent_subkey_active(subkey: HKEY) -> bool {
        let Some(start) = read_reg_qword(subkey, LAST_USED_START) else {
            return false;
        };
        if start == 0 {
            return false;
        }
        read_reg_qword(subkey, LAST_USED_STOP) == Some(0)
    }

    unsafe fn scan_consent_group(parent: HKEY, non_packaged: bool, out: &mut Vec<String>) {
        let mut index = 0_u32;
        let mut name_buf = [0_u16; 512];
        loop {
            let mut name_len = name_buf.len() as u32;
            let rc = RegEnumKeyExW(
                parent,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            index = index.wrapping_add(1);
            if rc == ERROR_MORE_DATA {
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            let slice = &name_buf[..name_len as usize];
            if !non_packaged && eq_wide_ascii_ignore_case(slice, "NonPackaged") {
                let mut child = HKEY::default();
                if RegOpenKeyExW(parent, PCWSTR(name_buf.as_ptr()), 0, KEY_READ, &mut child)
                    == ERROR_SUCCESS
                {
                    let _guard = RegKey(child);
                    scan_consent_group(child, true, out);
                }
                continue;
            }

            let mut subkey = HKEY::default();
            if RegOpenKeyExW(
                parent,
                PCWSTR(name_buf.as_ptr()),
                0,
                KEY_QUERY_VALUE,
                &mut subkey,
            ) != ERROR_SUCCESS
            {
                continue;
            }
            let _guard = RegKey(subkey);
            if is_consent_subkey_active(subkey) {
                let raw_name = String::from_utf16_lossy(slice);
                let friendly = friendly_privacy_app_name(&raw_name, non_packaged);
                if !friendly.is_empty() {
                    out.push(friendly);
                }
            }
        }
    }

    struct ConsentKeyWatch {
        path: PCWSTR,
        key: Option<RegKey>,
        event: Option<WinEvent>,
        armed: bool,
    }

    impl ConsentKeyWatch {
        fn open(path: PCWSTR) -> Self {
            let mut watch = Self {
                path,
                key: None,
                // 手动重置事件：WaitForMultipleObjects 返回后事件保持触发态，
                // 避免与 WaitForSingleObject(0) 二次检查产生竞态丢失通知。
                event: WinEvent::new(true),
                armed: false,
            };
            watch.ensure_open_and_armed();
            watch
        }

        fn ensure_open_and_armed(&mut self) {
            if self.key.is_none() {
                let mut hkey = HKEY::default();
                let rc = unsafe {
                    RegOpenKeyExW(
                        HKEY_CURRENT_USER,
                        self.path,
                        0,
                        KEY_READ | KEY_NOTIFY,
                        &mut hkey,
                    )
                };
                if rc == ERROR_SUCCESS {
                    self.key = Some(RegKey(hkey));
                }
            }
            if !self.armed {
                self.arm();
            }
        }

        fn arm(&mut self) {
            let (Some(key), Some(event)) = (self.key.as_ref(), self.event.as_ref()) else {
                self.armed = false;
                return;
            };
            let rc = unsafe {
                RegNotifyChangeKeyValue(
                    key.0,
                    true,
                    REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                    event.handle(),
                    true,
                )
            };
            self.armed = rc == ERROR_SUCCESS;
            if !self.armed {
                self.key = None;
            }
        }

        fn wait_handle(&self) -> Option<HANDLE> {
            self.armed.then(|| self.event.as_ref().map(WinEvent::handle)).flatten()
        }

        fn consume_if_signaled(&mut self) -> bool {
            let signaled = self
                .event
                .as_ref()
                .is_some_and(WinEvent::is_signaled);
            if signaled {
                // 先重置事件再重新布防，最后读取注册表，保证读取窗口内的后续写入不会被吞掉。
                if let Some(event) = self.event.as_ref() {
                    event.reset();
                }
                self.arm();
            }
            signaled
        }

        fn read_active_apps(&mut self) -> Vec<String> {
            self.ensure_open_and_armed();
            let Some(key) = self.key.as_ref() else {
                return Vec::new();
            };
            let mut apps = Vec::new();
            unsafe {
                scan_consent_group(key.0, false, &mut apps);
            }
            normalize_privacy_apps(apps)
        }
    }

    struct PrivacyWatcher {
        mic: ConsentKeyWatch,
        cam: ConsentKeyWatch,
    }

    impl PrivacyWatcher {
        fn open() -> Self {
            Self {
                mic: ConsentKeyWatch::open(MIC_CONSENT_PATH),
                cam: ConsentKeyWatch::open(CAM_CONSENT_PATH),
            }
        }

        fn read_all(&mut self) -> PrivacyUsage {
            PrivacyUsage {
                mic_apps: self.mic.read_active_apps(),
                cam_apps: self.cam.read_active_apps(),
            }
        }

        fn refresh_signaled(&mut self, current: &mut PrivacyUsage) -> bool {
            let mut updated = false;
            if self.mic.consume_if_signaled() || !self.mic.armed {
                current.mic_apps = self.mic.read_active_apps();
                updated = true;
            }
            if self.cam.consume_if_signaled() || !self.cam.armed {
                current.cam_apps = self.cam.read_active_apps();
                updated = true;
            }
            updated
        }
    }

    enum WorkerApartment {
        Mta(pawkit_core::runtime::Mta),
        Com(ComApartment),
    }

    impl WorkerApartment {
        fn enter() -> Option<Self> {
            pawkit_core::runtime::Mta::enter()
                .ok()
                .map(Self::Mta)
                .or_else(|| ComApartment::open().map(Self::Com))
        }
    }

    struct ComApartment;

    impl ComApartment {
        fn open() -> Option<Self> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .is_ok()
                .then_some(Self)
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn classify_network_kind(profile: &ConnectionProfile) -> NetworkKind {
        if profile.IsWlanConnectionProfile() == Ok(true) {
            return NetworkKind::WiFi;
        }
        if profile.IsWwanConnectionProfile() == Ok(true) {
            return NetworkKind::Cellular;
        }
        match profile
            .NetworkAdapter()
            .ok()
            .and_then(|adapter| adapter.IanaInterfaceType().ok())
        {
            Some(71) => NetworkKind::WiFi,
            Some(6 | 26 | 62 | 69 | 117) => NetworkKind::Ethernet,
            Some(243 | 244) => NetworkKind::Cellular,
            _ => NetworkKind::Other,
        }
    }

    fn read_network_state() -> NetworkState {
        let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
            return NetworkState::Disconnected;
        };
        let Ok(level) = profile.GetNetworkConnectivityLevel() else {
            return NetworkState::Disconnected;
        };
        if level == NetworkConnectivityLevel::None {
            return NetworkState::Disconnected;
        }
        let kind = classify_network_kind(&profile);
        if level == NetworkConnectivityLevel::InternetAccess {
            let name = if kind == NetworkKind::WiFi {
                profile
                    .WlanConnectionProfileDetails()
                    .ok()
                    .and_then(|details| details.GetConnectedSsid().ok())
                    .map(|ssid| ssid.to_string().trim().to_owned())
                    .filter(|ssid| !ssid.is_empty())
                    .or_else(|| {
                        profile
                            .ProfileName()
                            .ok()
                            .map(|n| n.to_string().trim().to_owned())
                            .filter(|n| !n.is_empty())
                    })
                    .unwrap_or_default()
            } else {
                profile
                    .ProfileName()
                    .ok()
                    .map(|n| n.to_string().trim().to_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_default()
            };
            NetworkState::Connected { kind, name }
        } else {
            NetworkState::LocalOnly { kind }
        }
    }

    struct NetworkWatcher {
        token: EventRegistrationToken,
    }

    impl NetworkWatcher {
        fn register(wake: Arc<WinEvent>, dirty: Arc<AtomicBool>) -> Option<Self> {
            let handler = NetworkStatusChangedEventHandler::new(move |_| {
                dirty.store(true, Ordering::Release);
                wake.signal();
                Ok(())
            });
            let token = NetworkInformation::NetworkStatusChanged(&handler).ok()?;
            Some(Self { token })
        }
    }

    impl Drop for NetworkWatcher {
        fn drop(&mut self) {
            let _ = NetworkInformation::RemoveNetworkStatusChanged(self.token);
        }
    }

    fn read_power_snapshot() -> Option<PowerSnapshot> {
        let mut status = SYSTEM_POWER_STATUS::default();
        unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
        if status.ACLineStatus == 255 && status.BatteryFlag == 255 {
            return None;
        }
        let ac_online = status.ACLineStatus == 1;
        let has_battery = status.BatteryFlag != 128 && status.BatteryFlag != 255;
        let battery_percent =
            (has_battery && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);
        let charging = has_battery && (ac_online || (status.BatteryFlag & 8) != 0);
        Some(PowerSnapshot {
            ac_online,
            has_battery,
            battery_percent,
            charging,
        })
    }

    fn read_drive_type(drive: &str) -> u32 {
        let wide: Vec<u16> = drive.encode_utf16().chain(Some(0)).collect();
        unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) }
    }

    fn read_volume_label(drive: &str) -> String {
        let wide: Vec<u16> = drive.encode_utf16().chain(Some(0)).collect();
        let mut buf = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                PCWSTR(wide.as_ptr()),
                Some(&mut buf),
                None,
                None,
                None,
                None,
            )
            .is_ok()
        };
        if !ok {
            return String::new();
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_owned()
    }

    unsafe extern "system" fn status_event_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_POWERBROADCAST => {
                let ev = wparam.0 as u32;
                if ev == PBT_APMPOWERSTATUSCHANGE || ev == PBT_POWERSETTINGCHANGE {
                    WINDOW_EVENTS.with(|cell| {
                        cell.borrow_mut().power_changed = true;
                    });
                    return LRESULT(1);
                }
            }
            WM_DEVICECHANGE => {
                let ev = wparam.0 as u32;
                if (ev == DBT_DEVICEARRIVAL || ev == DBT_DEVICEREMOVECOMPLETE) && lparam.0 != 0 {
                    let hdr = &*(lparam.0 as *const DEV_BROADCAST_HDR);
                    if hdr.dbch_devicetype == DBT_DEVTYP_VOLUME
                        && (hdr.dbch_size as usize) >= std::mem::size_of::<DEV_BROADCAST_VOLUME>()
                    {
                        let vol = &*(lparam.0 as *const DEV_BROADCAST_VOLUME);
                        if (vol.dbcv_flags.0 & (DBTF_MEDIA.0 | DBTF_NET.0)) == 0 {
                            let arrived = ev == DBT_DEVICEARRIVAL;
                            let drives = drive_letters_from_unitmask(vol.dbcv_unitmask);
                            if !drives.is_empty() {
                                WINDOW_EVENTS.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    for drive in drives {
                                        state.usb_queue.push((arrived, drive));
                                    }
                                });
                            }
                        }
                    }
                    return LRESULT(1);
                }
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    struct DeviceAndPowerWindow {
        hwnd: HWND,
        ac_notify: Option<HPOWERNOTIFY>,
        bat_notify: Option<HPOWERNOTIFY>,
    }

    impl DeviceAndPowerWindow {
        fn create(watch_power: bool) -> Option<Self> {
            unsafe {
                let hinst = HINSTANCE(GetModuleHandleW(None).ok()?.0);
                let class = w!("PawkitSystemStatusEvents");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(status_event_wndproc),
                    hInstance: hinst,
                    lpszClassName: class,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
                // 隐藏顶层无激活工具窗，确保能接收系统广播的 WM_DEVICECHANGE / WM_POWERBROADCAST；
                // 不调用 ShowWindow，无可见像素、不入任务栏、不抢焦点。
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    hinst,
                    None,
                )
                .ok()?;
                let mut win = Self {
                    hwnd,
                    ac_notify: None,
                    bat_notify: None,
                };
                win.set_power_notifications(watch_power);
                Some(win)
            }
        }

        fn set_power_notifications(&mut self, enable: bool) {
            unsafe {
                if enable {
                    if self.ac_notify.is_none() {
                        self.ac_notify = RegisterPowerSettingNotification(
                            HANDLE(self.hwnd.0),
                            &GUID_ACDC_POWER_SOURCE,
                            DEVICE_NOTIFY_WINDOW_HANDLE,
                        )
                        .ok();
                    }
                    if self.bat_notify.is_none() {
                        self.bat_notify = RegisterPowerSettingNotification(
                            HANDLE(self.hwnd.0),
                            &GUID_BATTERY_PERCENTAGE_REMAINING,
                            DEVICE_NOTIFY_WINDOW_HANDLE,
                        )
                        .ok();
                    }
                } else {
                    if let Some(h) = self.ac_notify.take() {
                        let _ = UnregisterPowerSettingNotification(h);
                    }
                    if let Some(h) = self.bat_notify.take() {
                        let _ = UnregisterPowerSettingNotification(h);
                    }
                }
            }
        }
    }

    impl Drop for DeviceAndPowerWindow {
        fn drop(&mut self) {
            self.set_power_notifications(false);
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            WINDOW_EVENTS.with(|cell| {
                let mut state = cell.borrow_mut();
                state.power_changed = false;
                state.usb_queue.clear();
            });
        }
    }

    fn pump_thread_messages() {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn drain_window_events() -> (bool, Vec<(bool, String)>) {
        WINDOW_EVENTS.with(|cell| {
            let mut state = cell.borrow_mut();
            let power_changed = std::mem::take(&mut state.power_changed);
            let usb_queue = std::mem::take(&mut state.usb_queue);
            (power_changed, usb_queue)
        })
    }

    fn has_pending_window_events() -> bool {
        WINDOW_EVENTS.with(|cell| {
            let state = cell.borrow();
            state.power_changed || !state.usb_queue.is_empty()
        })
    }

    struct CachedOutput {
        id: String,
        friendly_name: String,
        volume: IAudioEndpointVolume,
        bluetooth: bool,
    }

    #[derive(Default)]
    struct AudioReader {
        enumerator: Option<IMMDeviceEnumerator>,
        endpoint: Option<CachedOutput>,
    }

    fn owned_com_string(value: PWSTR) -> Option<String> {
        let text = unsafe { value.to_string().ok() };
        unsafe { CoTaskMemFree(Some(value.0.cast())) };
        text
    }

    fn read_endpoint_friendly_name(device: &IMMDevice) -> String {
        unsafe {
            let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                return String::new();
            };
            let Ok(prop) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
                return String::new();
            };
            prop.to_string().trim().to_owned()
        }
    }

    fn bluetooth_endpoint(device: &IMMDevice) -> bool {
        let adapter_id = unsafe {
            device
                .Activate::<IDeviceTopology>(CLSCTX_ALL, None)
                .ok()
                .and_then(|topology| topology.GetConnector(0).ok())
                .and_then(|connector| connector.GetDeviceIdConnectedTo().ok())
        }
        .and_then(owned_com_string);
        adapter_id.is_some_and(|id| {
            id.to_ascii_uppercase()
                .split(['\\', '#'])
                .any(|segment| {
                    matches!(
                        segment,
                        "BTHENUM" | "BTHHFENUM" | "BTHLEDEVICE" | "BTHA2DP" | "BTHLEAUDIO"
                    )
                })
        })
    }

    impl AudioReader {
        fn read(&mut self) -> Option<AudioOutput> {
            if self.enumerator.is_none() {
                self.enumerator =
                    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok() };
            }
            let Some(device) = self.enumerator.as_ref().and_then(|enumerator| unsafe {
                enumerator
                    .GetDefaultAudioEndpoint(eRender, eMultimedia)
                    .ok()
            }) else {
                self.enumerator = None;
                self.endpoint = None;
                return None;
            };
            let id = owned_com_string(unsafe { device.GetId().ok()? })?;
            if self
                .endpoint
                .as_ref()
                .is_none_or(|endpoint| endpoint.id != id)
            {
                self.endpoint = None;
                let friendly_name = read_endpoint_friendly_name(&device);
                self.endpoint = Some(CachedOutput {
                    id,
                    friendly_name,
                    volume: unsafe { device.Activate(CLSCTX_ALL, None).ok()? },
                    bluetooth: bluetooth_endpoint(&device),
                });
            }
            let endpoint = self.endpoint.as_ref()?;
            let percent = unsafe { endpoint.volume.GetMasterVolumeLevelScalar() }
                .ok()
                .filter(|sample| sample.is_finite());
            let muted = unsafe { endpoint.volume.GetMute() }.ok();
            if let (Some(percent), Some(muted)) = (percent, muted) {
                Some(AudioOutput {
                    endpoint: endpoint.id.clone(),
                    friendly_name: endpoint.friendly_name.clone(),
                    percent: (percent.clamp(0.0, 1.0) * 100.0).round() as u8,
                    muted: muted.as_bool(),
                    bluetooth: endpoint.bluetooth,
                })
            } else {
                self.endpoint = None;
                None
            }
        }
    }

    pub(crate) struct SystemStatusObserver {
        latest: Arc<Mutex<Option<SystemObservation>>>,
        extended: Arc<Mutex<Option<ExtendedSystemObservation>>>,
        env: Arc<Mutex<SystemEnvSnapshot>>,
        features: Arc<AtomicU8>,
        network_retry_reset: Arc<AtomicBool>,
        dev_win_retry_reset: Arc<AtomicBool>,
        keyboard_hook: Option<KeyboardHook>,
        worker: Option<JoinHandle<()>>,
        stop_event: Option<Arc<WinEvent>>,
        wake_event: Option<Arc<WinEvent>>,
    }

    impl SystemStatusObserver {
        pub fn start(on_change: impl Fn() + Send + 'static) -> Self {
            let latest = Arc::new(Mutex::new(None::<SystemObservation>));
            let extended = Arc::new(Mutex::new(None::<ExtendedSystemObservation>));
            let env = Arc::new(Mutex::new(SystemEnvSnapshot::default()));
            let features = Arc::new(AtomicU8::new(0));
            let network_retry_reset = Arc::new(AtomicBool::new(false));
            let dev_win_retry_reset = Arc::new(AtomicBool::new(false));
            let Some(stop_event) = WinEvent::new(true).map(Arc::new) else {
                return Self {
                    latest,
                    extended,
                    env,
                    features,
                    network_retry_reset,
                    dev_win_retry_reset,
                    keyboard_hook: None,
                    worker: None,
                    stop_event: None,
                    wake_event: None,
                };
            };
            let Some(wake_event) = WinEvent::new(false).map(Arc::new) else {
                return Self {
                    latest,
                    extended,
                    env,
                    features,
                    network_retry_reset,
                    dev_win_retry_reset,
                    keyboard_hook: None,
                    worker: None,
                    stop_event: Some(stop_event),
                    wake_event: None,
                };
            };

            let legacy_out = latest.clone();
            let ext_out = extended.clone();
            let env_out = env.clone();
            let feature_flags = features.clone();
            let network_retry_reset_wait = network_retry_reset.clone();
            let dev_win_retry_reset_wait = dev_win_retry_reset.clone();
            let stop_wait = stop_event.clone();
            let wake_wait = wake_event.clone();

            let worker = thread::Builder::new()
                .name("pawkit-system-status".into())
                .spawn(move || {
                    let apartment = WorkerApartment::enter();
                    let mut audio = AudioReader::default();
                    let mut generation = 0_u64;
                    let mut last_reliable = None::<Instant>;

                    let mut ext_generation = 0_u64;
                    let mut last_ext_reliable = None::<Instant>;
                    let mut privacy_watcher: Option<PrivacyWatcher> = None;
                    let mut cached_privacy = PrivacyUsage::default();
                    let mut cached_ime_mode: Option<ImeMode> = None;
                    let mut ime_was_enabled = false;
                    let mut seen_ime_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                    let mut published_ime_hotkey = seen_ime_hotkey;
                    let mut ime_followup_due: Option<Instant> = None;
                    let mut ime_recheck_due: Option<Instant> = None;
                    let mut pre_hotkey_ime: Option<ImeMode> = None;
                    let mut last_ime_poll: Option<Instant> = None;
                    let mut last_legacy_poll: Option<Instant> = None;

                    let mut network_watcher: Option<NetworkWatcher> = None;
                    let mut network_retry_failures = 0_u32;
                    let mut next_network_retry: Option<Instant> = None;
                    let net_dirty = Arc::new(AtomicBool::new(false));
                    let mut net_debounce_due: Option<Instant> = None;
                    let mut cached_network: Option<NetworkState> = None;

                    let mut event_window: Option<DeviceAndPowerWindow> = None;
                    let mut dev_win_retry_failures = 0_u32;
                    let mut next_dev_win_retry: Option<Instant> = None;
                    let mut cached_power: Option<PowerSnapshot> = None;
                    let mut last_power_poll: Option<Instant> = None;
                    let mut usb_seq = 0_u64;
                    let mut cached_usb_events: Vec<UsbDriveEvent> = Vec::new();

                    loop {
                        if stop_wait.is_signaled() {
                            break;
                        }
                        pump_thread_messages();

                        let flags = feature_flags.load(Ordering::Acquire);
                        let guard_tripped = crate::shell::resources::GUARD.tripped();
                        let want_caps_num = (flags & FLAG_SYSTEM_ALERTS) != 0 && !guard_tripped;
                        let want_audio =
                            (flags & (FLAG_SYSTEM_ALERTS | FLAG_AUDIO_OUTPUT)) != 0
                                && !guard_tripped;
                        let want_ime = (flags & FLAG_IME) != 0 && !guard_tripped;
                        let want_privacy = (flags & FLAG_PRIVACY) != 0 && !guard_tripped;
                        let want_network = (flags & FLAG_NETWORK) != 0 && !guard_tripped;
                        let want_power = (flags & FLAG_POWER) != 0 && !guard_tripped;
                        let want_usb = (flags & FLAG_USB) != 0 && !guard_tripped;
                        let now = Instant::now();
                        let mut notify_ui = false;

                        if want_audio {
                            let legacy_due = last_legacy_poll.is_none_or(|prev| {
                                now.saturating_duration_since(prev)
                                    >= Duration::from_millis(u64::from(POLL_INTERVAL_MS))
                            });
                            let lock_watching = want_caps_num && CAPS_WATCHING.load(Ordering::Acquire);
                            let caps_now = lock_watching.then(|| CAPS_ON.load(Ordering::Relaxed));
                            let num_now = lock_watching.then(|| NUM_ON.load(Ordering::Relaxed));
                            let lock_changed = legacy_out
                                .lock()
                                .ok()
                                .and_then(|v| {
                                    v.as_ref()
                                        .map(|o| (o.status.caps_lock, o.status.num_lock))
                                })
                                != Some((caps_now, num_now));

                            if legacy_due || lock_changed {
                                let status = SystemStatus {
                                    output: apartment.as_ref().and_then(|_| audio.read()),
                                    caps_lock: caps_now,
                                    num_lock: num_now,
                                };
                                let sampled_at = Instant::now();
                                if last_reliable.is_none_or(|previous| {
                                    sampled_at.saturating_duration_since(previous)
                                        > Duration::from_secs(2)
                                }) {
                                    generation = generation.wrapping_add(1);
                                }
                                last_reliable = Some(sampled_at);
                                last_legacy_poll = Some(sampled_at);
                                let changed = legacy_out
                                    .lock()
                                    .map(|mut value| {
                                        let changed = value.as_ref().is_none_or(|previous| {
                                            previous.status != status
                                                || previous.generation != generation
                                        });
                                        *value = Some(SystemObservation {
                                            status,
                                            sampled_at,
                                            generation,
                                        });
                                        changed
                                    })
                                    .unwrap_or(false);
                                notify_ui |= changed;
                            }
                        } else {
                            last_reliable = None;
                            last_legacy_poll = None;
                            audio = AudioReader::default();
                            if let Ok(mut value) = legacy_out.lock() {
                                *value = None;
                            }
                        }

                        if want_ime || want_privacy {
                            if want_privacy {
                                if privacy_watcher.is_none() {
                                    let mut watcher = PrivacyWatcher::open();
                                    cached_privacy = watcher.read_all();
                                    privacy_watcher = Some(watcher);
                                } else if let Some(watcher) = privacy_watcher.as_mut() {
                                    watcher.refresh_signaled(&mut cached_privacy);
                                }
                            } else {
                                privacy_watcher = None;
                                cached_privacy = PrivacyUsage::default();
                            }

                            if want_ime {
                                if !ime_was_enabled {
                                    ime_was_enabled = true;
                                    seen_ime_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                                    published_ime_hotkey = seen_ime_hotkey;
                                    ime_followup_due = None;
                                    ime_recheck_due = None;
                                    cached_ime_mode = read_foreground_ime_mode();
                                    last_ime_poll = Some(now);
                                } else {
                                    let raw_hotkey = IME_HOTKEY_COUNTER.load(Ordering::Acquire);
                                    if raw_hotkey != seen_ime_hotkey {
                                        seen_ime_hotkey = raw_hotkey;
                                        pre_hotkey_ime = cached_ime_mode;
                                        ime_followup_due = Some(now + IME_HOTKEY_FOLLOWUP_DELAY);
                                        ime_recheck_due = None;
                                    }

                                    if ime_followup_due.is_some_and(|due| now >= due) {
                                        ime_followup_due = None;
                                        cached_ime_mode = read_foreground_ime_mode();
                                        last_ime_poll = Some(now);
                                        if cached_ime_mode == pre_hotkey_ime {
                                            ime_recheck_due = Some(now + IME_HOTKEY_RECHECK_DELAY);
                                        } else {
                                            published_ime_hotkey = seen_ime_hotkey;
                                        }
                                    } else if ime_recheck_due.is_some_and(|due| now >= due) {
                                        ime_recheck_due = None;
                                        cached_ime_mode = read_foreground_ime_mode();
                                        published_ime_hotkey = seen_ime_hotkey;
                                        last_ime_poll = Some(now);
                                    } else if ime_followup_due.is_none()
                                        && last_ime_poll.is_none_or(|prev| {
                                            now.saturating_duration_since(prev)
                                                >= Duration::from_millis(u64::from(POLL_INTERVAL_MS))
                                        })
                                    {
                                        cached_ime_mode = read_foreground_ime_mode();
                                        last_ime_poll = Some(now);
                                    }
                                }
                            } else {
                                ime_was_enabled = false;
                                cached_ime_mode = None;
                                ime_followup_due = None;
                                ime_recheck_due = None;
                                last_ime_poll = None;
                            }

                            let sampled_at = Instant::now();
                            if last_ext_reliable.is_none_or(|previous| {
                                sampled_at.saturating_duration_since(previous)
                                    > Duration::from_secs(3)
                            }) {
                                ext_generation = ext_generation.wrapping_add(1);
                            }
                            last_ext_reliable = Some(sampled_at);
                            let next_ext = ExtendedSystemObservation {
                                ime_mode: cached_ime_mode,
                                ime_hotkey_triggered: published_ime_hotkey,
                                privacy: cached_privacy.clone(),
                                sampled_at,
                                generation: ext_generation,
                            };
                            let changed = ext_out
                                .lock()
                                .map(|mut value| {
                                    let changed = value.as_ref().is_none_or(|previous| {
                                        previous.ime_mode != next_ext.ime_mode
                                            || previous.ime_hotkey_triggered
                                                != next_ext.ime_hotkey_triggered
                                            || previous.privacy != next_ext.privacy
                                            || previous.generation != next_ext.generation
                                    });
                                    *value = Some(next_ext);
                                    changed
                                })
                                .unwrap_or(false);
                            notify_ui |= changed;
                        } else {
                            last_ext_reliable = None;
                            privacy_watcher = None;
                            cached_privacy = PrivacyUsage::default();
                            cached_ime_mode = None;
                            ime_was_enabled = false;
                            ime_followup_due = None;
                            ime_recheck_due = None;
                            last_ime_poll = None;
                            if let Ok(mut value) = ext_out.lock() {
                                *value = None;
                            }
                        }

                        // 事件驱动网络状态观察（350ms 去抖合并 DHCP / 网卡切换抖动；注册失败按 5s->15s->60s 退避）
                        if want_network {
                            if network_retry_reset_wait.swap(false, Ordering::AcqRel) {
                                network_retry_failures = 0;
                                next_network_retry = None;
                            }
                            if network_watcher.is_none()
                                && next_network_retry.is_none_or(|due| now >= due)
                            {
                                network_watcher = NetworkWatcher::register(
                                    wake_wait.clone(),
                                    net_dirty.clone(),
                                );
                                cached_network = Some(read_network_state());
                                if network_watcher.is_some() {
                                    network_retry_failures = 0;
                                    next_network_retry = None;
                                } else {
                                    network_retry_failures =
                                        network_retry_failures.saturating_add(1);
                                    next_network_retry =
                                        Some(now + watcher_retry_delay(network_retry_failures));
                                }
                            }
                            if net_dirty.swap(false, Ordering::AcqRel) {
                                net_debounce_due = Some(now + NET_DEBOUNCE_DELAY);
                            }
                            if net_debounce_due.is_some_and(|due| now >= due) {
                                net_debounce_due = None;
                                cached_network = Some(read_network_state());
                            }
                        } else {
                            network_watcher = None;
                            network_retry_failures = 0;
                            next_network_retry = None;
                            network_retry_reset_wait.store(false, Ordering::Release);
                            net_dirty.store(false, Ordering::Release);
                            net_debounce_due = None;
                            cached_network = None;
                        }

                        // 事件驱动隐藏窗口：监听本机电源状态广播与 USB 可移动磁盘插拔广播（创建失败按 5s->15s->60s 退避）
                        if want_power || want_usb {
                            if dev_win_retry_reset_wait.swap(false, Ordering::AcqRel) {
                                dev_win_retry_failures = 0;
                                next_dev_win_retry = None;
                            }
                            if let Some(win) = event_window.as_mut() {
                                win.set_power_notifications(want_power);
                            } else if next_dev_win_retry.is_none_or(|due| now >= due) {
                                event_window = DeviceAndPowerWindow::create(want_power);
                                if event_window.is_some() {
                                    dev_win_retry_failures = 0;
                                    next_dev_win_retry = None;
                                } else {
                                    dev_win_retry_failures =
                                        dev_win_retry_failures.saturating_add(1);
                                    next_dev_win_retry =
                                        Some(now + watcher_retry_delay(dev_win_retry_failures));
                                }
                            }
                        } else {
                            event_window = None;
                            dev_win_retry_failures = 0;
                            next_dev_win_retry = None;
                            dev_win_retry_reset_wait.store(false, Ordering::Release);
                        }

                        let (power_event_fired, usb_raw_events) = drain_window_events();
                        if want_power {
                            let heartbeat_due = last_power_poll.is_none_or(|prev| {
                                now.saturating_duration_since(prev)
                                    >= Duration::from_secs(POWER_HEARTBEAT_SECS)
                            });
                            if power_event_fired || heartbeat_due || cached_power.is_none() {
                                cached_power = read_power_snapshot();
                                last_power_poll = Some(now);
                            }
                        } else {
                            cached_power = None;
                            last_power_poll = None;
                        }

                        if want_usb {
                            for (arrived, drive) in usb_raw_events {
                                if arrived {
                                    let dt = read_drive_type(&drive);
                                    if dt != DRIVE_REMOVABLE && dt != DRIVE_FIXED {
                                        continue;
                                    }
                                    let label = read_volume_label(&drive);
                                    usb_seq = usb_seq.wrapping_add(1).max(1);
                                    cached_usb_events.push(UsbDriveEvent {
                                        seq: usb_seq,
                                        arrived: true,
                                        drive,
                                        label,
                                    });
                                } else {
                                    usb_seq = usb_seq.wrapping_add(1).max(1);
                                    cached_usb_events.push(UsbDriveEvent {
                                        seq: usb_seq,
                                        arrived: false,
                                        drive,
                                        label: String::new(),
                                    });
                                }
                            }
                            if cached_usb_events.len() > MAX_USB_EVENT_RING {
                                let excess = cached_usb_events.len() - MAX_USB_EVENT_RING;
                                cached_usb_events.drain(0..excess);
                            }
                        } else {
                            cached_usb_events.clear();
                        }

                        let next_env = SystemEnvSnapshot {
                            network: cached_network.clone(),
                            power: cached_power,
                            usb_events: cached_usb_events.clone(),
                        };
                        let env_changed = env_out
                            .lock()
                            .map(|mut value| {
                                if *value != next_env {
                                    *value = next_env;
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        notify_ui |= env_changed;

                        if notify_ui {
                            on_change();
                        }

                        pump_thread_messages();
                        if has_pending_window_events() || net_dirty.load(Ordering::Acquire) {
                            continue;
                        }

                        let timeout_ms = if flags == 0 {
                            INFINITE
                        } else if guard_tripped {
                            500
                        } else {
                            let mut wait_ms = INFINITE;
                            if want_audio || want_ime {
                                wait_ms = wait_ms.min(POLL_INTERVAL_MS);
                            } else if want_privacy {
                                wait_ms = wait_ms.min(PRIVACY_HEARTBEAT_MS);
                            }
                            if want_power {
                                let power_due = last_power_poll.map_or(now, |prev| {
                                    prev + Duration::from_secs(POWER_HEARTBEAT_SECS)
                                });
                                let rem = power_due.saturating_duration_since(Instant::now()).as_millis();
                                wait_ms = wait_ms.min(u32::try_from(rem).unwrap_or(u32::MAX));
                            }
                            let now = Instant::now();
                            for due in [
                                ime_followup_due,
                                ime_recheck_due,
                                net_debounce_due,
                                next_network_retry,
                                next_dev_win_retry,
                            ]
                            .into_iter()
                            .flatten()
                            {
                                let rem = due.saturating_duration_since(now).as_millis();
                                wait_ms = wait_ms.min(u32::try_from(rem).unwrap_or(u32::MAX));
                            }
                            wait_ms
                        };

                        let mut handles = [HANDLE::default(); 4];
                        let mut count = 0_usize;
                        handles[count] = stop_wait.handle();
                        count += 1;
                        handles[count] = wake_wait.handle();
                        count += 1;
                        if let Some(watcher) = privacy_watcher.as_ref() {
                            if let Some(h) = watcher.mic.wait_handle() {
                                handles[count] = h;
                                count += 1;
                            }
                            if let Some(h) = watcher.cam.wait_handle() {
                                handles[count] = h;
                                count += 1;
                            }
                        }

                        let wait_res = unsafe {
                            MsgWaitForMultipleObjects(
                                Some(&handles[..count]),
                                false,
                                timeout_ms,
                                QS_ALLINPUT,
                            )
                        };
                        if wait_res == WAIT_OBJECT_0 {
                            break;
                        }
                    }

                    drop(network_watcher);
                    drop(event_window);
                    drop(privacy_watcher);
                    drop(audio);
                    drop(apartment);
                })
                .ok();

            Self {
                latest,
                extended,
                env,
                features,
                network_retry_reset,
                dev_win_retry_reset,
                keyboard_hook: None,
                worker,
                stop_event: Some(stop_event),
                wake_event: Some(wake_event),
            }
        }

        #[allow(dead_code)]
        pub fn set_enabled(&mut self, enabled: bool) {
            self.set_features(enabled, false, false);
        }

        #[allow(dead_code)]
        pub fn set_features(&mut self, system_alerts: bool, ime: bool, privacy: bool) {
            self.set_watch_config(SystemWatchConfig {
                system_status: system_alerts,
                ime,
                privacy,
                ..SystemWatchConfig::default()
            });
        }

        pub fn set_watch_config(&mut self, cfg: SystemWatchConfig) {
            let next = (u8::from(cfg.system_status) * FLAG_SYSTEM_ALERTS)
                | (u8::from(cfg.ime) * FLAG_IME)
                | (u8::from(cfg.privacy) * FLAG_PRIVACY)
                | (u8::from(cfg.audio_output) * FLAG_AUDIO_OUTPUT)
                | (u8::from(cfg.network) * FLAG_NETWORK)
                | (u8::from(cfg.power) * FLAG_POWER)
                | (u8::from(cfg.usb) * FLAG_USB);
            let prev = self.features.swap(next, Ordering::AcqRel);
            if next == prev {
                return;
            }
            if cfg.network && (prev & FLAG_NETWORK) == 0 {
                self.network_retry_reset.store(true, Ordering::Release);
            }
            if (cfg.power || cfg.usb) && (prev & (FLAG_POWER | FLAG_USB)) == 0 {
                self.dev_win_retry_reset.store(true, Ordering::Release);
            }

            let need_hook = cfg.system_status || cfg.ime;
            if need_hook {
                if self.keyboard_hook.is_none() {
                    if let Some(wake) = self.wake_event.as_ref() {
                        self.keyboard_hook =
                            KeyboardHook::install(wake.handle(), cfg.system_status, cfg.ime);
                    }
                } else {
                    let prev_caps = (prev & FLAG_SYSTEM_ALERTS) != 0;
                    let prev_ime = (prev & FLAG_IME) != 0;
                    if cfg.system_status && !prev_caps {
                        sync_caps_baseline();
                    }
                    if cfg.ime && !prev_ime {
                        reset_ime_tracker();
                    }
                    CAPS_WATCHING.store(cfg.system_status, Ordering::Release);
                    IME_WATCHING.store(cfg.ime, Ordering::Release);
                }
            } else {
                self.keyboard_hook = None;
            }

            if !cfg.system_status && !cfg.audio_output {
                if let Ok(mut value) = self.latest.lock() {
                    *value = None;
                }
            }
            if !cfg.ime && !cfg.privacy {
                if let Ok(mut value) = self.extended.lock() {
                    *value = None;
                }
            }
            if let Some(wake) = self.wake_event.as_ref() {
                wake.signal();
            }
        }

        pub fn snapshot(&self) -> Option<SystemObservation> {
            let sample = self.latest.lock().ok()?.clone()?;
            (sample.sampled_at.elapsed() <= Duration::from_secs(2)).then_some(sample)
        }

        #[allow(dead_code)]
        pub fn extended_snapshot(&self) -> Option<ExtendedSystemObservation> {
            let sample = self.extended.lock().ok()?.clone()?;
            (sample.sampled_at.elapsed() <= Duration::from_secs(3)).then_some(sample)
        }

        pub fn env_snapshot(&self) -> SystemEnvSnapshot {
            self.env.lock().map(|g| g.clone()).unwrap_or_default()
        }
    }

    impl Drop for SystemStatusObserver {
        fn drop(&mut self) {
            self.keyboard_hook = None;
            if let Some(stop) = self.stop_event.as_ref() {
                stop.signal();
            }
            // 音频设备异常时不在界面线程等待 COM 返回。
            if let Some(worker) = self.worker.take().filter(JoinHandle::is_finished) {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ime_hotkey::{
        ImeHotkeyTracker, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RSHIFT, VK_SPACE,
    };
    use super::{
        friendly_privacy_app_name, ime_mode_from_status, is_chinese_lang_id,
        normalize_privacy_apps, ImeMode, PrivacyUsage, IME_CMODE_NATIVE,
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
            friendly_privacy_app_name("C:#Program Files (x86)#Microsoft#Edge#Application#msedge.exe", true),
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
}
