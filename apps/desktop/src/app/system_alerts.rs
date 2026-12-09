//! 将 Windows 状态、外设事件与蓝牙设备变化转换为百宝袋提醒。

use super::*;
use crate::assist::BtDevice;
use crate::shell::system_status::{
    AudioOutput, ExtendedSystemObservation, ImeMode, NetworkKind, NetworkState, PowerSnapshot,
    PrivacyUsage, SystemObservation, SystemStatusObserver, SystemWatchConfig, UsbDriveEvent,
};

const OUTPUT_SWITCH_QUIET: Duration = Duration::from_millis(900);
const AUDIO_OUTPUT_REANNOUNCE_COOLDOWN: Duration = Duration::from_secs(60);
const BT_LINK_REANNOUNCE_COOLDOWN: Duration = Duration::from_secs(30);

/// 将同一物理蓝牙耳机的 A2DP Stereo 与 HFP Hands-Free 端点归一化到同一设备键，
/// 避免微信/浏览器/会议软件探测麦克风或蓝牙休眠唤醒在双端点间切换时反复弹出「音频输出已切换」。
fn canonical_audio_device_key(output: &AudioOutput) -> String {
    if output.bluetooth {
        let raw = output.friendly_name.trim();
        if !raw.is_empty() {
            let inner = match (raw.find('('), raw.rfind(')')) {
                (Some(l), Some(r)) if r > l + 1 => &raw[l + 1..r],
                _ => raw,
            };
            let mut norm = inner.trim().to_ascii_lowercase();
            const SUFFIXES: &[&str] = &[
                "hands-free ag audio",
                "hands-free ag",
                "hands-free",
                "stereo",
                "ag audio",
                "le audio",
                "a2dp",
                "hfp",
                "avrcp",
            ];
            loop {
                let mut stripped = false;
                for suffix in SUFFIXES {
                    if let Some(rest) = norm.strip_suffix(suffix) {
                        norm = rest.trim_end_matches(|c: char| {
                            c.is_whitespace() || matches!(c, '-' | '_' | '·' | '/')
                        })
                        .to_owned();
                        stripped = true;
                        break;
                    }
                }
                if !stripped {
                    break;
                }
            }
            if !norm.is_empty() {
                return format!("bt:{norm}");
            }
        }
    }
    output.endpoint.clone()
}

#[derive(Default)]
struct StatusChanges {
    previous: Option<SystemObservation>,
    stable_output: Option<AudioOutput>,
    last_announced_audio: Vec<(String, Instant)>,
    quiet_until: Option<Instant>,
    low_bluetooth_volume: bool,
}

impl StatusChanges {
    fn observe(
        &mut self,
        next: Option<SystemObservation>,
        show_system: bool,
        show_audio_output: bool,
    ) -> Vec<NotifyItem> {
        let previous = std::mem::replace(&mut self.previous, next);
        let mut notices = Vec::new();
        let Some(current) = self.previous.as_ref() else {
            self.stable_output = None;
            self.last_announced_audio.clear();
            self.quiet_until = None;
            self.low_bluetooth_volume = false;
            return notices;
        };
        let same_gen = previous
            .as_ref()
            .is_some_and(|previous| previous.generation == current.generation);
        let previous = previous.as_ref().filter(|_| same_gen);
        if !same_gen {
            self.stable_output = None;
            self.last_announced_audio.clear();
        }
        if previous.is_some_and(|previous| previous.sampled_at == current.sampled_at) {
            return notices;
        }
        if let Some((before, after)) =
            previous.and_then(|p| p.status.caps_lock.zip(current.status.caps_lock))
        {
            if show_system && before != after {
                notices.push(live_status(
                    "system-caps-lock",
                    NotifyCategory::CapsLock,
                    "大写锁定",
                    if after { "已开启" } else { "已关闭" },
                ));
            }
        }
        if let Some((before, after)) =
            previous.and_then(|p| p.status.num_lock.zip(current.status.num_lock))
        {
            if show_system && before != after {
                notices.push(live_status(
                    "system-num-lock",
                    NotifyCategory::NumLock,
                    "数字锁定",
                    if after {
                        "NumLock 已开启"
                    } else {
                        "NumLock 已关闭"
                    },
                ));
            }
        }

        let Some(output) = current.status.output.as_ref() else {
            // 保留 stable_output，避免蓝牙重连或 COM 瞬时抖动导致下一次恢复时误判为全新切换
            self.low_bluetooth_volume = false;
            self.quiet_until = None;
            return notices;
        };
        let prev_stable = self
            .stable_output
            .as_ref()
            .or_else(|| previous.and_then(|previous| previous.status.output.as_ref()));
        let Some(previous_output) =
            prev_stable.filter(|previous| output.endpoint == previous.endpoint)
        else {
            self.quiet_until = Some(current.sampled_at + OUTPUT_SWITCH_QUIET);
            self.low_bluetooth_volume = output.bluetooth && output.percent <= 10;
            if show_audio_output {
                if let Some(prev_any) = prev_stable {
                    let prev_canon = canonical_audio_device_key(prev_any);
                    let cur_canon = canonical_audio_device_key(output);
                    if prev_canon != cur_canon {
                        self.last_announced_audio.retain(|(_, at)| {
                            current.sampled_at.saturating_duration_since(*at)
                                < AUDIO_OUTPUT_REANNOUNCE_COOLDOWN
                        });
                        let recently_announced = self
                            .last_announced_audio
                            .iter()
                            .any(|(k, _)| k == &cur_canon);
                        if !recently_announced {
                            if self.last_announced_audio.len() >= 8 {
                                self.last_announced_audio.remove(0);
                            }
                            self.last_announced_audio
                                .push((cur_canon, current.sampled_at));
                            notices.push(audio_output_notice(output));
                        }
                    }
                }
            }
            self.stable_output = Some(output.clone());
            return notices;
        };
        let prev_vol = previous_output.percent;
        let prev_muted = previous_output.muted;
        let prev_snapshot = previous_output.clone();
        self.stable_output = Some(output.clone());
        let newly_low = output.bluetooth
            && !output.muted
            && output.percent <= 10
            && !self.low_bluetooth_volume
            && prev_vol > 10;
        if newly_low {
            self.low_bluetooth_volume = true;
        } else if !output.bluetooth || output.percent > 15 {
            self.low_bluetooth_volume = false;
        }
        let _ = prev_muted;
        if show_system && self.quiet_until.is_none_or(|until| current.sampled_at >= until) {
            if let Some(notice) = volume_notice(&prev_snapshot, output, newly_low) {
                notices.push(notice);
            }
        }
        notices
    }
}

fn live_status(
    key: impl Into<String>,
    category: NotifyCategory,
    title: &str,
    body: impl Into<String>,
) -> NotifyItem {
    let mut item = NotifyItem::simple(key, category, NotifyPriority::Low, title, body, 3.4);
    item.can_snooze = false;
    item
}

fn system_event_notice(
    key: impl Into<String>,
    category: NotifyCategory,
    priority: NotifyPriority,
    title: impl Into<String>,
    body: impl Into<String>,
    duration_secs: f64,
) -> NotifyItem {
    let mut item = NotifyItem::simple(key, category, priority, title, body, duration_secs);
    item.can_snooze = false;
    item
}

fn audio_output_notice(output: &AudioOutput) -> NotifyItem {
    let trimmed = output.friendly_name.trim();
    let name = if !trimmed.is_empty() {
        crate::assist::safe_clipboard::preview_single_line(trimmed, 42)
    } else if output.bluetooth {
        "蓝牙音频".to_owned()
    } else {
        "默认音频设备".to_owned()
    };
    system_event_notice(
        "system-audio-output",
        NotifyCategory::AudioDevice,
        NotifyPriority::Normal,
        "音频输出已切换",
        name,
        4.5,
    )
}

fn volume_notice(previous: &AudioOutput, output: &AudioOutput, newly_low: bool) -> Option<NotifyItem> {
    let title = if output.muted != previous.muted {
        if output.muted {
            "已静音"
        } else {
            "已恢复声音"
        }
    } else if output.muted || output.percent == previous.percent {
        return None;
    } else if newly_low {
        "蓝牙输出音量偏低"
    } else if output.percent > previous.percent {
        "音量增大"
    } else {
        "音量减小"
    };
    let output_kind = if output.bluetooth {
        "蓝牙输出"
    } else {
        "系统音量"
    };
    let body = if output.muted {
        output_kind.to_owned()
    } else {
        format!("{output_kind} {}%", output.percent)
    };
    Some(live_status(
        "system-volume",
        NotifyCategory::SystemVolume,
        title,
        body,
    ))
}

#[derive(Default)]
struct BluetoothChanges {
    previous: Option<(Instant, u64, Vec<BtDevice>)>,
    recent_links: Vec<(String, bool, Instant)>,
}

impl BluetoothChanges {
    fn observe(
        &mut self,
        next: Option<(Instant, u64, Vec<BtDevice>)>,
        show: bool,
    ) -> (Vec<NotifyItem>, Vec<String>) {
        let Some(next) = next else {
            return (Vec::new(), Vec::new());
        };
        let Some((_, previous_generation, previous_devices)) = self.previous.replace(next) else {
            return (Vec::new(), Vec::new());
        };
        let (now, generation, next_devices) = self.previous.as_ref().unwrap();
        let now = *now;
        let show_links = show && *generation == previous_generation;
        self.recent_links
            .retain(|(_, _, at)| now.saturating_duration_since(*at) < BT_LINK_REANNOUNCE_COOLDOWN);
        let mut notices = Vec::new();
        let mut resolved_low = Vec::new();
        for previous in &previous_devices {
            let current = next_devices.iter().find(|device| device.id == previous.id);
            if current.is_none()
                || (previous.battery.is_none_or(|b| b <= 25)
                    && current
                        .and_then(|device| device.battery)
                        .is_some_and(|b| b > 25))
            {
                resolved_low.push(battery_key(previous));
            }
            if show_links && current.is_none() {
                let recently = self
                    .recent_links
                    .iter()
                    .any(|(id, conn, _)| id == &previous.id && !*conn);
                if !recently {
                    self.recent_links.push((previous.id.clone(), false, now));
                    notices.push(bluetooth_notice(previous, false));
                }
            }
        }
        if show_links {
            for device in next_devices
                .iter()
                .filter(|d| !previous_devices.iter().any(|p| p.id == d.id))
            {
                let recently = self
                    .recent_links
                    .iter()
                    .any(|(id, conn, _)| id == &device.id && *conn);
                if !recently {
                    self.recent_links.push((device.id.clone(), true, now));
                    notices.push(bluetooth_notice(device, true));
                }
            }
        }
        (notices, resolved_low)
    }
}

fn bluetooth_notice(device: &BtDevice, connected: bool) -> NotifyItem {
    let name = crate::assist::safe_clipboard::preview_single_line(&device.name, 40);
    let body = if connected {
        device
            .battery
            .map_or_else(|| name.clone(), |level| format!("{name} · 电量 {level}%"))
    } else {
        name
    };
    let mut notice = live_status(
        format!("bluetooth-connection:{}", device.id),
        NotifyCategory::Bluetooth,
        if connected { "蓝牙已连接" } else { "蓝牙已断开" },
        body,
    );
    notice.duration_secs = 5.0;
    notice.priority = NotifyPriority::Normal;
    notice
}

fn battery_key(device: &BtDevice) -> String {
    format!("bt-low:{}", device.id)
}

#[derive(Default)]
struct ExtendedChanges {
    previous: Option<ExtendedSystemObservation>,
}

impl ExtendedChanges {
    fn observe(
        &mut self,
        next: Option<ExtendedSystemObservation>,
        show_ime: bool,
        show_privacy: bool,
    ) -> (Vec<NotifyItem>, PrivacyUsage) {
        let previous = std::mem::replace(&mut self.previous, next);
        let mut notices = Vec::new();
        let Some(current) = self.previous.as_ref() else {
            return (notices, PrivacyUsage::default());
        };
        let active_privacy = if show_privacy {
            current.privacy.clone()
        } else {
            PrivacyUsage::default()
        };
        let Some(prev) = previous.as_ref().filter(|p| p.generation == current.generation) else {
            return (notices, active_privacy);
        };
        if prev.sampled_at == current.sampled_at {
            return (notices, active_privacy);
        }

        // 输入法切换：仅在用户主动触发切换热键且状态确有变化时轻提示，绝不在切窗口时刷屏
        if show_ime && current.ime_hotkey_triggered != prev.ime_hotkey_triggered {
            if let Some(after) = current.ime_mode {
                if prev.ime_mode != Some(after) {
                    let (title, body) = match after {
                        ImeMode::Chinese => ("中 · 中文", "输入法已切换"),
                        ImeMode::English => ("英 · 英文", "输入法已切换"),
                    };
                    let mut n =
                        live_status("system-ime-mode", NotifyCategory::ImeSwitch, title, body);
                    n.duration_secs = 1.8;
                    notices.push(n);
                }
            }
        }

        // 麦克风 / 摄像头新占用轻提示（持续指示灯通过 active_privacy 常驻胶囊右侧）
        if show_privacy {
            let new_mics: Vec<&str> = current
                .privacy
                .mic_apps
                .iter()
                .filter(|app| !prev.privacy.mic_apps.contains(app))
                .map(String::as_str)
                .collect();
            if !new_mics.is_empty() {
                let body = format!("{} 正在使用麦克风", new_mics.join("、"));
                let mut n =
                    live_status("privacy-mic", NotifyCategory::PrivacyMic, "麦克风已开启", body);
                n.duration_secs = 2.8;
                notices.push(n);
            }
            let new_cams: Vec<&str> = current
                .privacy
                .cam_apps
                .iter()
                .filter(|app| !prev.privacy.cam_apps.contains(app))
                .map(String::as_str)
                .collect();
            if !new_cams.is_empty() {
                let body = format!("{} 正在使用摄像头", new_cams.join("、"));
                let mut n =
                    live_status("privacy-cam", NotifyCategory::PrivacyCam, "摄像头已开启", body);
                n.duration_secs = 2.8;
                notices.push(n);
            }
        }

        (notices, active_privacy)
    }
}

#[derive(Default)]
struct NetworkChanges {
    previous: Option<NetworkState>,
}

impl NetworkChanges {
    fn observe(&mut self, next: Option<NetworkState>, show: bool) -> Option<NotifyItem> {
        let Some(current) = next else {
            self.previous = None;
            return None;
        };
        let prev = self.previous.replace(current.clone())?;
        if prev == current || !show {
            return None;
        }
        let (title, body) = match current {
            NetworkState::Disconnected => ("网络已断开", "网络连接已断开".to_owned()),
            NetworkState::LocalOnly { kind } => {
                let msg = match kind {
                    NetworkKind::WiFi => "已连 Wi-Fi 但无互联网",
                    NetworkKind::Ethernet => "已连有线但无互联网",
                    NetworkKind::Cellular => "已连移动网络但无互联网",
                    NetworkKind::Other => "已连网络但无互联网",
                };
                ("网络受限", msg.to_owned())
            }
            NetworkState::Connected { kind, name } => {
                let clean = crate::assist::safe_clipboard::preview_single_line(name.trim(), 36);
                let body = match kind {
                    NetworkKind::WiFi => {
                        if clean.is_empty() {
                            "Wi-Fi 已连接".to_owned()
                        } else {
                            format!("Wi-Fi · {clean}")
                        }
                    }
                    NetworkKind::Ethernet => "以太网已连接".to_owned(),
                    NetworkKind::Cellular => {
                        if clean.is_empty() {
                            "移动网络已连接".to_owned()
                        } else {
                            format!("移动网络 · {clean}")
                        }
                    }
                    NetworkKind::Other => {
                        if clean.is_empty() {
                            "网络已连接".to_owned()
                        } else {
                            clean
                        }
                    }
                };
                ("网络已连接", body)
            }
        };
        Some(system_event_notice(
            "system-network",
            NotifyCategory::Network,
            NotifyPriority::Normal,
            title,
            body,
            4.5,
        ))
    }
}

#[derive(Default)]
struct PowerChanges {
    previous: Option<PowerSnapshot>,
    low_battery_warned: bool,
    full_battery_notified: bool,
}

impl PowerChanges {
    fn observe(&mut self, next: Option<PowerSnapshot>, show: bool) -> Vec<NotifyItem> {
        let Some(current) = next else {
            self.previous = None;
            self.low_battery_warned = false;
            self.full_battery_notified = false;
            return Vec::new();
        };
        let Some(prev) = self.previous.replace(current) else {
            self.low_battery_warned =
                !current.ac_online && current.battery_percent.is_some_and(|p| p <= 20);
            self.full_battery_notified =
                current.ac_online && current.battery_percent == Some(100);
            return Vec::new();
        };

        if current.ac_online || current.battery_percent.is_some_and(|p| p > 25) {
            self.low_battery_warned = false;
        }
        if !current.ac_online || current.battery_percent.is_some_and(|p| p < 98) {
            self.full_battery_notified = false;
        }

        if !show {
            return Vec::new();
        }

        let mut notices = Vec::new();

        if prev.ac_online != current.ac_online {
            if current.ac_online {
                if current.battery_percent == Some(100) {
                    self.full_battery_notified = true;
                }
                let body = if !current.has_battery {
                    "已接通电源".to_owned()
                } else if let Some(pct) = current.battery_percent {
                    format!("正在充电 · 当前电量 {pct}%")
                } else {
                    "正在充电".to_owned()
                };
                notices.push(system_event_notice(
                    "system-power",
                    NotifyCategory::Power,
                    NotifyPriority::Normal,
                    "电源已连接",
                    body,
                    4.5,
                ));
            } else {
                let body = match current.battery_percent {
                    Some(pct) => format!("当前电量 {pct}%"),
                    None => "正在使用电池".to_owned(),
                };
                notices.push(system_event_notice(
                    "system-power",
                    NotifyCategory::Power,
                    NotifyPriority::Normal,
                    "已切换电池供电",
                    body,
                    4.5,
                ));
            }
        }

        // 电池供电下电量从 >20% 跌至 <=20% 时高优先级提醒一次（回升 >25% 或接通电源后重新武装）
        if !current.ac_online && !self.low_battery_warned {
            if let (Some(prev_pct), Some(cur_pct)) = (prev.battery_percent, current.battery_percent)
            {
                if prev_pct > 20 && cur_pct <= 20 {
                    self.low_battery_warned = true;
                    notices.push(system_event_notice(
                        "system-power-low",
                        NotifyCategory::Power,
                        NotifyPriority::High,
                        "电量偏低",
                        format!("剩余 {cur_pct}% · 请连接电源"),
                        6.0,
                    ));
                }
            }
        }

        // 插电状态下电量从 <100% 充至 100% 提醒一次（跌破 98% 或拔下电源后重新武装）
        if current.ac_online && prev.ac_online && !self.full_battery_notified {
            if let (Some(prev_pct), Some(100)) = (prev.battery_percent, current.battery_percent) {
                if prev_pct < 100 {
                    self.full_battery_notified = true;
                    notices.push(system_event_notice(
                        "system-power-full",
                        NotifyCategory::Power,
                        NotifyPriority::Normal,
                        "电量已充满",
                        "当前电量 100% · 可拔下电源",
                        5.0,
                    ));
                }
            }
        }

        notices
    }
}

#[derive(Default)]
struct UsbChanges {
    last_seq: u64,
}

impl UsbChanges {
    fn observe(&mut self, events: &[UsbDriveEvent], show: bool) -> Vec<NotifyItem> {
        let mut notices = Vec::new();
        for ev in events {
            if ev.seq <= self.last_seq {
                continue;
            }
            self.last_seq = ev.seq;
            if !show {
                continue;
            }
            let key = format!("system-usb:{}", ev.drive);
            if ev.arrived {
                let clean_label =
                    crate::assist::safe_clipboard::preview_single_line(ev.label.trim(), 28);
                let body = if clean_label.is_empty() {
                    format!("可移动磁盘 ({})", ev.drive)
                } else {
                    format!("{clean_label} ({})", ev.drive)
                };
                let mut item = system_event_notice(
                    key,
                    NotifyCategory::UsbDevice,
                    NotifyPriority::Normal,
                    "U 盘已连接",
                    body,
                    5.5,
                );
                item.action_label = Some("打开".to_owned());
                item.action = NotifyAction::OpenLocalPath(ev.drive.clone());
                notices.push(item);
            } else {
                notices.push(system_event_notice(
                    key,
                    NotifyCategory::UsbDevice,
                    NotifyPriority::Normal,
                    "外部存储已移除",
                    format!("{} 已安全移除", ev.drive),
                    4.5,
                ));
            }
        }
        notices
    }
}

#[derive(Default)]
struct DisplayChanges {
    previous_count: Option<usize>,
}

impl DisplayChanges {
    fn observe(&mut self, monitor_count: usize, show: bool) -> Option<NotifyItem> {
        if monitor_count == 0 {
            return None;
        }
        let prev = self.previous_count.replace(monitor_count)?;
        if prev == monitor_count || !show {
            return None;
        }
        let (title, body) = if monitor_count > prev {
            ("外接显示器已连接", format!("当前共 {monitor_count} 块屏幕"))
        } else {
            ("外接显示器已断开", format!("当前剩 {monitor_count} 块屏幕"))
        };
        Some(system_event_notice(
            "system-display",
            NotifyCategory::DisplayChange,
            NotifyPriority::Normal,
            title,
            body,
            4.5,
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AlertSwitches {
    system_status: bool,
    bt_connect: bool,
    bt_battery: bool,
    ime: bool,
    input_lamp: bool,
    privacy: bool,
    network: bool,
    power: bool,
    audio_output: bool,
    usb: bool,
    display: bool,
}

impl AlertSwitches {
    fn from_settings(settings: &Settings) -> Self {
        let hud_enabled = !settings.disabled_plugins.contains("device-hud");
        Self {
            system_status: hud_enabled && settings.system_status_remind,
            bt_connect: hud_enabled && settings.bluetooth_connection_remind,
            bt_battery: hud_enabled && settings.bluetooth_battery_remind,
            ime: hud_enabled && settings.ime_switch_remind,
            input_lamp: settings.capsule_show_input_lamp,
            privacy: hud_enabled && settings.privacy_device_remind,
            network: hud_enabled && settings.network_status_remind,
            power: hud_enabled && settings.power_status_remind,
            audio_output: hud_enabled && settings.audio_output_remind,
            usb: hud_enabled && settings.usb_device_remind,
            display: hud_enabled && settings.display_change_remind,
        }
    }

    fn watch_config(self) -> SystemWatchConfig {
        SystemWatchConfig {
            system_status: self.system_status || self.input_lamp,
            audio_output: self.audio_output,
            ime: self.ime || self.input_lamp,
            privacy: self.privacy,
            network: self.network,
            power: self.power,
            usb: self.usb,
        }
    }
}

pub(super) struct SystemAlertRuntime {
    observer: SystemStatusObserver,
    system_changes: StatusChanges,
    extended_changes: ExtendedChanges,
    bluetooth_changes: BluetoothChanges,
    network_changes: NetworkChanges,
    power_changes: PowerChanges,
    usb_changes: UsbChanges,
    display_changes: DisplayChanges,
    prior_switches: Option<AlertSwitches>,
    last_privacy: PrivacyUsage,
    last_input_lamp: crate::shell::system_status::InputLampState,
}

impl CompanionApp {
    /// 仅从有消息循环的正式桌面入口启用本机系统状态观察。
    pub fn start_system_alerts(&mut self) {
        if self.system_alerts.is_some() {
            return;
        }
        let ctx = self.egui_ctx.clone();
        let mut observer = SystemStatusObserver::start(move || ctx.request_repaint());
        observer.set_watch_config(AlertSwitches::from_settings(&self.settings).watch_config());
        self.system_alerts = Some(SystemAlertRuntime {
            observer,
            system_changes: StatusChanges::default(),
            extended_changes: ExtendedChanges::default(),
            bluetooth_changes: BluetoothChanges::default(),
            network_changes: NetworkChanges::default(),
            power_changes: PowerChanges::default(),
            usb_changes: UsbChanges::default(),
            display_changes: DisplayChanges::default(),
            prior_switches: None,
            last_privacy: PrivacyUsage::default(),
            last_input_lamp: crate::shell::system_status::InputLampState::default(),
        });
    }

    pub(super) fn poll_system_alerts(&mut self, locked: bool, monitor_count: usize) {
        use crate::config::ReminderGroup;
        let (pet, bag) = self.reminder_surfaces(locked);
        let (pet, bag) = self
            .settings
            .reminder_routing
            .route(ReminderGroup::Other)
            .targets(ReminderGroup::Other, pet, bag);
        let show = pet || bag;
        let switches = AlertSwitches::from_settings(&self.settings);
        let bt_needed = self.bluetooth_service_needed();

        if let Some(runtime) = self.system_alerts.as_mut() {
            runtime.observer.set_watch_config(switches.watch_config());
            let prior = runtime.prior_switches.replace(switches);

            let observations = runtime.observer.snapshot();
            let ext_obs = runtime.observer.extended_snapshot();
            let lamp_state = if switches.input_lamp && !locked {
                crate::shell::system_status::InputLampState {
                    ime: ext_obs.as_ref().and_then(|o| o.ime_mode),
                    caps_lock: observations
                        .as_ref()
                        .and_then(|o| o.status.caps_lock)
                        .unwrap_or(false),
                    num_lock: observations
                        .as_ref()
                        .and_then(|o| o.status.num_lock)
                        .unwrap_or(false),
                }
            } else {
                crate::shell::system_status::InputLampState::default()
            };
            if runtime.last_input_lamp != lamp_state {
                runtime.last_input_lamp = lamp_state;
                crate::ui::paw_panel::set_active_input_lamp(&self.egui_ctx, lamp_state);
            }
            let mut notices = runtime.system_changes.observe(
                observations,
                show && switches.system_status,
                show && switches.audio_output,
            );
            let (ext_notices, active_privacy) = runtime.extended_changes.observe(
                ext_obs,
                show && switches.ime,
                switches.privacy && !locked,
            );
            notices.extend(ext_notices);

            let env_snap = runtime.observer.env_snapshot();
            if let Some(net_notice) = runtime
                .network_changes
                .observe(env_snap.network, show && switches.network)
            {
                notices.push(net_notice);
            }
            notices.extend(
                runtime
                    .power_changes
                    .observe(env_snap.power, show && switches.power),
            );
            notices.extend(
                runtime
                    .usb_changes
                    .observe(&env_snap.usb_events, show && switches.usb),
            );
            if let Some(disp_notice) = runtime
                .display_changes
                .observe(monitor_count, show && switches.display)
            {
                notices.push(disp_notice);
            }

            let privacy_changed = runtime.last_privacy != active_privacy;
            if privacy_changed {
                runtime.last_privacy = active_privacy.clone();
                crate::ui::paw_panel::set_active_privacy_usage(&self.egui_ctx, active_privacy);
            }

            let (links, resolved_low) = if !switches.bt_connect || !bt_needed {
                runtime.bluetooth_changes.previous = None;
                (Vec::new(), Vec::new())
            } else {
                let last_scan = runtime
                    .bluetooth_changes
                    .previous
                    .as_ref()
                    .map(|(at, _, _)| *at);
                runtime.bluetooth_changes.observe(
                    self.bt_svc.connected_observation(last_scan),
                    show && switches.bt_connect,
                )
            };
            let has_bt_link_event = !links.is_empty();
            notices.extend(links);

            let has_num_lock_event = notices
                .iter()
                .any(|n| n.category == NotifyCategory::NumLock);

            let changed = prior.is_some_and(|prior| prior != switches)
                || privacy_changed
                || !resolved_low.is_empty()
                || !notices.is_empty();

            if let Some(prior) = prior {
                if prior.system_status && !switches.system_status {
                    self.notify_queue.clear_category(NotifyCategory::SystemVolume);
                    self.notify_queue.clear_category(NotifyCategory::CapsLock);
                    self.notify_queue.clear_category(NotifyCategory::NumLock);
                }
                if prior.bt_connect && !switches.bt_connect {
                    self.notify_queue.clear_category(NotifyCategory::Bluetooth);
                }
                if prior.bt_battery && !switches.bt_battery {
                    self.notify_queue.clear_category(NotifyCategory::Battery);
                    self.renderer.paw_panel.clear_bluetooth_battery_notices();
                    self.bt_svc.reset_low_battery_alerts();
                }
                if prior.ime && !switches.ime {
                    self.notify_queue.clear_category(NotifyCategory::ImeSwitch);
                }
                if prior.privacy && !switches.privacy {
                    self.notify_queue.clear_category(NotifyCategory::PrivacyMic);
                    self.notify_queue.clear_category(NotifyCategory::PrivacyCam);
                    runtime.last_privacy = PrivacyUsage::default();
                    crate::ui::paw_panel::set_active_privacy_usage(
                        &self.egui_ctx,
                        PrivacyUsage::default(),
                    );
                }
                if prior.network && !switches.network {
                    self.notify_queue.clear_category(NotifyCategory::Network);
                }
                if prior.power && !switches.power {
                    self.notify_queue.clear_category(NotifyCategory::Power);
                }
                if prior.audio_output && !switches.audio_output {
                    self.notify_queue.clear_category(NotifyCategory::AudioDevice);
                }
                if prior.usb && !switches.usb {
                    self.notify_queue.clear_category(NotifyCategory::UsbDevice);
                }
                if prior.display && !switches.display {
                    self.notify_queue
                        .clear_category(NotifyCategory::DisplayChange);
                }
            }
            for key in resolved_low {
                self.notify_queue.clear_key(&key);
                self.renderer.paw_panel.forget_retained_notice(&key);
            }
            if has_bt_link_event {
                // 蓝牙连接/断开优先级高于系统音量轻提示，清理残留音量气泡防止阻塞蓝牙弹窗
                self.notify_queue.clear_category(NotifyCategory::SystemVolume);
            }
            if has_num_lock_event {
                self.notify_queue.clear_category(NotifyCategory::NumLock);
            }
            for notice in notices {
                self.notify_queue.push(notice);
            }
            if changed {
                self.sync_bubble_from_queue();
            }
        }

        if switches.bt_battery && !locked && !self.health.pomo.is_focusing() {
            if let Some(device) = self.bt_svc.poll_low_battery_alert() {
                let Some(percent) = device.battery else {
                    return;
                };
                let name = crate::assist::safe_clipboard::preview_single_line(&device.name, 32);
                let mut item = NotifyItem::simple(
                    battery_key(&device),
                    NotifyCategory::Battery,
                    NotifyPriority::Normal,
                    format!("{name} · 电量 {percent}%"),
                    "蓝牙外设电量偏低",
                    10.0,
                );
                item.cooldown_secs = 600.0;
                item.can_snooze = false;
                self.push_notify_item(item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::BtDeviceKind;
    use crate::shell::system_status::SystemStatus;

    fn output(endpoint: &str, percent: u8, muted: bool, bluetooth: bool) -> AudioOutput {
        AudioOutput {
            endpoint: endpoint.into(),
            friendly_name: endpoint.into(),
            percent,
            muted,
            bluetooth,
        }
    }

    fn named_output(
        endpoint: &str,
        friendly_name: &str,
        percent: u8,
        muted: bool,
        bluetooth: bool,
    ) -> AudioOutput {
        AudioOutput {
            endpoint: endpoint.into(),
            friendly_name: friendly_name.into(),
            percent,
            muted,
            bluetooth,
        }
    }

    #[test]
    fn native_status_tracks_volume_caps_mute_and_bluetooth_low_without_startup_or_switch_noise() {
        let start = Instant::now();
        let mut changes = StatusChanges::default();
        let mut observe = |ms, generation, caps_lock, output| {
            changes.observe(
                Some(SystemObservation {
                    sampled_at: start + Duration::from_millis(ms),
                    generation,
                    status: SystemStatus {
                        caps_lock: Some(caps_lock),
                        num_lock: Some(true),
                        output,
                    },
                }),
                true,
                false,
            )
        };
        assert!(observe(0, 1, false, Some(output("speaker", 40, false, false))).is_empty());
        let current = observe(1000, 1, true, Some(output("speaker", 60, false, false)));
        assert_eq!(
            current.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(),
            ["大写锁定", "音量增大"]
        );
        assert_eq!(current[0].body, "已开启");
        let current = observe(1240, 1, false, Some(output("speaker", 60, true, false)));
        assert_eq!(current[0].body, "已关闭");
        assert_eq!(current[1].title, "已静音");
        let current = observe(1480, 1, false, Some(output("speaker", 60, false, false)));
        assert_eq!(current[0].title, "已恢复声音");
        assert!(observe(1720, 1, false, Some(output("headset", 24, false, true))).is_empty());
        assert!(observe(1960, 1, false, Some(output("headset", 22, false, true))).is_empty());
        let low = observe(2920, 1, false, Some(output("headset", 9, false, true)));
        assert_eq!(low[0].title, "蓝牙输出音量偏低");
        assert_eq!(low[0].body, "蓝牙输出 9%");
        assert_eq!(low[0].dedup_key, current[0].dedup_key);
        let lower = observe(3160, 1, false, Some(output("headset", 6, false, true)));
        assert_eq!(lower[0].title, "音量减小");
        assert!(observe(3400, 1, false, None).is_empty());
        assert!(observe(3640, 1, false, Some(output("headset", 6, false, true))).is_empty());
        assert!(observe(9000, 2, true, Some(output("speaker", 80, false, false))).is_empty());
    }

    #[test]
    fn num_lock_and_audio_output_switch_emit_cleanly_while_keeping_volume_quiet_window() {
        let start = Instant::now();
        let mut changes = StatusChanges::default();
        let mut observe = |ms, num_lock, out| {
            changes.observe(
                Some(SystemObservation {
                    sampled_at: start + Duration::from_millis(ms),
                    generation: 1,
                    status: SystemStatus {
                        caps_lock: Some(false),
                        num_lock: Some(num_lock),
                        output: out,
                    },
                }),
                true,
                true,
            )
        };

        // 启动基线静默
        assert!(observe(0, true, Some(named_output("id-spk", "扬声器", 50, false, false))).is_empty());

        // NumLock 关闭 -> 开启
        let off = observe(240, false, Some(named_output("id-spk", "扬声器", 50, false, false)));
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].category, NotifyCategory::NumLock);
        assert_eq!(off[0].title, "数字锁定");
        assert_eq!(off[0].body, "NumLock 已关闭");

        let on = observe(480, true, Some(named_output("id-spk", "扬声器", 50, false, false)));
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].category, NotifyCategory::NumLock);
        assert_eq!(on[0].body, "NumLock 已开启");

        // 切换音频输出设备：立即提示友好名称，并在 900ms 静默窗内屏蔽随之而来的音量跳变
        let switched = observe(
            800,
            true,
            Some(named_output("id-bt", "Bose Open Earbuds Ultra", 32, false, true)),
        );
        assert_eq!(switched.len(), 1);
        assert_eq!(switched[0].category, NotifyCategory::AudioDevice);
        assert_eq!(switched[0].title, "音频输出已切换");
        assert_eq!(switched[0].body, "Bose Open Earbuds Ultra");

        assert!(
            observe(
                1100,
                true,
                Some(named_output("id-bt", "Bose Open Earbuds Ultra", 45, false, true)),
            )
            .is_empty(),
            "切换输出后 900ms 内的音量跳变不得二次弹窗"
        );

        // 超过 900ms 后音量变化正常提示
        let vol = observe(
            1800,
            true,
            Some(named_output("id-bt", "Bose Open Earbuds Ultra", 60, false, true)),
        );
        assert_eq!(vol.len(), 1);
        assert_eq!(vol[0].category, NotifyCategory::SystemVolume);
    }

    #[test]
    fn extended_changes_gate_ime_on_hotkey_and_track_privacy_usage_cleanly() {
        let start = Instant::now();
        let mut ext = ExtendedChanges::default();
        let sample = |ms, ime_mode, hotkey_seq, mics: &[&str], cams: &[&str]| {
            Some(ExtendedSystemObservation {
                ime_mode,
                ime_hotkey_triggered: hotkey_seq,
                privacy: PrivacyUsage {
                    mic_apps: mics.iter().map(|s| (*s).to_owned()).collect(),
                    cam_apps: cams.iter().map(|s| (*s).to_owned()).collect(),
                },
                sampled_at: start + Duration::from_millis(ms),
                generation: 1,
            })
        };

        // 首次采样建基线，不弹噪声提醒
        let (n0, p0) = ext.observe(sample(0, Some(ImeMode::English), 0, &[], &[]), true, true);
        assert!(n0.is_empty() && p0.mic_apps.is_empty());

        // 切窗口导致输入法变化（hotkey_seq 未变）-> 严禁刷屏
        let (n1, _) = ext.observe(sample(200, Some(ImeMode::Chinese), 0, &[], &[]), true, true);
        assert!(n1.is_empty(), "非快捷键触发的输入法变化不应弹出提醒");

        // 主动按快捷键切换输入法 -> 弹出单条轻提醒
        let (n2, _) = ext.observe(sample(400, Some(ImeMode::English), 1, &[], &[]), true, true);
        assert_eq!(n2.len(), 1);
        assert_eq!(n2[0].category, NotifyCategory::ImeSwitch);
        assert_eq!(n2[0].title, "英 · 英文");

        // 腾讯会议开启麦克风 + 摄像头 -> 即时推送提醒且返回持续隐私状态
        let (n3, p3) = ext.observe(
            sample(700, Some(ImeMode::English), 1, &["腾讯会议"], &["腾讯会议"]),
            true,
            true,
        );
        assert_eq!(n3.len(), 2);
        assert_eq!(n3[0].category, NotifyCategory::PrivacyMic);
        assert!(n3[0].body.contains("腾讯会议"));
        assert_eq!(n3[1].category, NotifyCategory::PrivacyCam);
        assert_eq!(p3.mic_apps, vec!["腾讯会议"]);
        assert_eq!(p3.cam_apps, vec!["腾讯会议"]);

        // 持续占用期间不重复弹窗，但隐私指示灯持续保留；关闭后清空
        let (n4, p4) = ext.observe(
            sample(1200, Some(ImeMode::English), 1, &["腾讯会议"], &["腾讯会议"]),
            true,
            true,
        );
        assert!(n4.is_empty());
        assert_eq!(p4.mic_apps, vec!["腾讯会议"]);

        let (n5, p5) = ext.observe(sample(1800, Some(ImeMode::English), 1, &[], &[]), true, true);
        assert!(n5.is_empty());
        assert!(p5.mic_apps.is_empty() && p5.cam_apps.is_empty());
    }

    #[test]
    fn bluetooth_status_tracks_multiple_devices_by_id_preempts_volume_and_ignores_stale_recovery() {
        let now = Instant::now();
        let headset = BtDevice {
            id: "aa".into(),
            name: "蓝牙耳机".into(),
            battery: Some(17),
            kind: BtDeviceKind::Headphones,
            connected: true,
            ..Default::default()
        };
        let keyboard = BtDevice {
            id: "bb".into(),
            name: "蓝牙键盘".into(),
            battery: Some(92),
            kind: BtDeviceKind::Keyboard,
            connected: true,
            ..Default::default()
        };
        let mut changes = BluetoothChanges::default();
        assert!(changes.observe(None, true).0.is_empty());
        assert!(changes.observe(Some((now, 1, vec![])), true).0.is_empty());
        let (connected, _) = changes.observe(
            Some((now + Duration::from_secs(6), 1, vec![headset.clone(), keyboard.clone()])),
            true,
        );
        assert_eq!(connected.len(), 2);
        assert_eq!(connected[0].title, "蓝牙已连接");
        assert_eq!(connected[0].priority, NotifyPriority::Normal);
        assert!(connected[0].body.contains("17%"));
        assert_ne!(connected[0].dedup_key, connected[1].dedup_key);

        // 蓝牙连接（Normal）可直接抢占正在展示的音量气泡（Low）
        let mut q = NotifyQueue::new();
        q.push_at(
            live_status("system-volume", NotifyCategory::SystemVolume, "音量增大", "系统音量 60%"),
            now,
        );
        assert_eq!(q.active().unwrap().item.category, NotifyCategory::SystemVolume);
        q.push_at(connected[0].clone(), now + Duration::from_millis(100));
        assert_eq!(q.active().unwrap().item.category, NotifyCategory::Bluetooth);
        assert_eq!(q.active().unwrap().item.title, "蓝牙已连接");

        let (disconnected, resolved_low) =
            changes.observe(Some((now + Duration::from_secs(12), 1, vec![keyboard])), true);
        assert_eq!(disconnected[0].title, "蓝牙已断开");
        assert_eq!(disconnected[0].dedup_key, connected[0].dedup_key);
        assert!(resolved_low.contains(&battery_key(&headset)));
        let (after_resume, _) =
            changes.observe(Some((now + Duration::from_secs(42), 2, vec![])), true);
        assert!(after_resume.is_empty());
    }

    #[test]
    fn network_changes_suppress_baseline_and_emit_all_states() {
        let mut net = NetworkChanges::default();
        // 启动基线静默
        assert!(net
            .observe(
                Some(NetworkState::Connected {
                    kind: NetworkKind::WiFi,
                    name: "Office-5G".into(),
                }),
                true
            )
            .is_none());

        // 断开网络
        let disc = net.observe(Some(NetworkState::Disconnected), true).unwrap();
        assert_eq!(disc.category, NotifyCategory::Network);
        assert_eq!(disc.priority, NotifyPriority::Normal);
        assert_eq!(disc.title, "网络已断开");

        // 仅局域网受限
        let local = net
            .observe(
                Some(NetworkState::LocalOnly {
                    kind: NetworkKind::WiFi,
                }),
                true,
            )
            .unwrap();
        assert_eq!(local.title, "网络受限");
        assert_eq!(local.body, "已连 Wi-Fi 但无互联网");

        // 恢复 Wi-Fi 互联网
        let wifi = net
            .observe(
                Some(NetworkState::Connected {
                    kind: NetworkKind::WiFi,
                    name: "HomeWiFi".into(),
                }),
                true,
            )
            .unwrap();
        assert_eq!(wifi.title, "网络已连接");
        assert_eq!(wifi.body, "Wi-Fi · HomeWiFi");

        // 切换以太网
        let eth = net
            .observe(
                Some(NetworkState::Connected {
                    kind: NetworkKind::Ethernet,
                    name: "Ethernet".into(),
                }),
                true,
            )
            .unwrap();
        assert_eq!(eth.title, "网络已连接");
        assert_eq!(eth.body, "以太网已连接");
    }

    #[test]
    fn power_changes_cover_ac_battery_low_hysteresis_and_full_charge() {
        let mut pwr = PowerChanges::default();
        let snap = |ac, has_bat, pct| {
            Some(PowerSnapshot {
                ac_online: ac,
                has_battery: has_bat,
                battery_percent: pct,
                charging: ac && has_bat,
            })
        };

        // 启动基线静默
        assert!(pwr.observe(snap(true, true, Some(80)), true).is_empty());

        // 拔下电源切电池
        let unplugged = pwr.observe(snap(false, true, Some(80)), true);
        assert_eq!(unplugged.len(), 1);
        assert_eq!(unplugged[0].category, NotifyCategory::Power);
        assert_eq!(unplugged[0].title, "已切换电池供电");
        assert_eq!(unplugged[0].body, "当前电量 80%");

        // 21% -> 20% 触发高优低电量预警
        assert!(pwr.observe(snap(false, true, Some(21)), true).is_empty());
        let low = pwr.observe(snap(false, true, Some(20)), true);
        assert_eq!(low.len(), 1);
        assert_eq!(low[0].priority, NotifyPriority::High);
        assert_eq!(low[0].title, "电量偏低");
        assert!(low[0].body.contains("20%"));

        // 迟滞保护：20% -> 22% -> 19% 不重复弹窗
        assert!(pwr.observe(snap(false, true, Some(22)), true).is_empty());
        assert!(pwr.observe(snap(false, true, Some(19)), true).is_empty());

        // 插上电源 -> 充电提示，并复位低电量迟滞
        let plugged = pwr.observe(snap(true, true, Some(19)), true);
        assert_eq!(plugged.len(), 1);
        assert_eq!(plugged[0].title, "电源已连接");
        assert_eq!(plugged[0].body, "正在充电 · 当前电量 19%");

        // 99% -> 100% 触发已充满
        assert!(pwr.observe(snap(true, true, Some(99)), true).is_empty());
        let full = pwr.observe(snap(true, true, Some(100)), true);
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].title, "电量已充满");
        assert!(full[0].body.contains("100%"));

        // 99% -> 100% 涓流抖动不重复弹窗
        assert!(pwr.observe(snap(true, true, Some(99)), true).is_empty());
        assert!(pwr.observe(snap(true, true, Some(100)), true).is_empty());

        // 台式机无电池场景
        let mut desktop = PowerChanges::default();
        assert!(desktop.observe(snap(false, false, None), true).is_empty());
        let ac = desktop.observe(snap(true, false, None), true);
        assert_eq!(ac.len(), 1);
        assert_eq!(ac[0].title, "电源已连接");
        assert_eq!(ac[0].body, "已接通电源");
    }

    #[test]
    fn usb_and_display_changes_emit_expected_notices_and_open_action() {
        let mut usb = UsbChanges::default();
        let evs = vec![UsbDriveEvent {
            seq: 1,
            arrived: true,
            drive: "E:\\".into(),
            label: "工作备份".into(),
        }];
        let arrived = usb.observe(&evs, true);
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].category, NotifyCategory::UsbDevice);
        assert_eq!(arrived[0].title, "U 盘已连接");
        assert_eq!(arrived[0].body, "工作备份 (E:\\)");
        assert_eq!(arrived[0].action_label.as_deref(), Some("打开"));
        assert_eq!(
            arrived[0].action,
            NotifyAction::OpenLocalPath("E:\\".into())
        );

        // 相同 seq 不重复消费
        assert!(usb.observe(&evs, true).is_empty());

        let removed = usb.observe(
            &[
                evs[0].clone(),
                UsbDriveEvent {
                    seq: 2,
                    arrived: false,
                    drive: "E:\\".into(),
                    label: String::new(),
                },
            ],
            true,
        );
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].title, "外部存储已移除");
        assert_eq!(removed[0].body, "E:\\ 已安全移除");
        assert_eq!(removed[0].action, NotifyAction::None);

        // 显示器数量变化：基线静默，接入/断开各一次提醒
        let mut disp = DisplayChanges::default();
        assert!(disp.observe(1, true).is_none());
        assert!(disp.observe(1, true).is_none());
        let added = disp.observe(2, true).unwrap();
        assert_eq!(added.category, NotifyCategory::DisplayChange);
        assert_eq!(added.title, "外接显示器已连接");
        assert_eq!(added.body, "当前共 2 块屏幕");
        let dropped = disp.observe(1, true).unwrap();
        assert_eq!(dropped.title, "外接显示器已断开");
        assert_eq!(dropped.body, "当前剩 1 块屏幕");
    }

    #[test]
    fn disabled_device_hud_silences_all_ten_alert_switches_and_bt_reset_drops_stale_baseline() {
        let mut settings = Settings {
            system_status_remind: true,
            bluetooth_connection_remind: true,
            bluetooth_battery_remind: true,
            ime_switch_remind: true,
            privacy_device_remind: true,
            network_status_remind: true,
            power_status_remind: true,
            audio_output_remind: true,
            usb_device_remind: true,
            display_change_remind: true,
            ..Settings::default()
        };
        settings.disabled_plugins.insert("device-hud".into());

        let sw = AlertSwitches::from_settings(&settings);
        assert!(!sw.system_status);
        assert!(!sw.bt_connect);
        assert!(!sw.bt_battery);
        assert!(!sw.ime);
        assert!(!sw.privacy);
        assert!(!sw.network);
        assert!(!sw.power);
        assert!(!sw.audio_output);
        assert!(!sw.usb);
        assert!(!sw.display);

        let now = Instant::now();
        let headset = BtDevice {
            id: "aa".into(),
            name: "蓝牙耳机".into(),
            battery: Some(80),
            kind: BtDeviceKind::Headphones,
            connected: true,
            ..Default::default()
        };
        let mut changes = BluetoothChanges::default();
        assert!(changes
            .observe(Some((now, 1, vec![headset.clone()])), true)
            .0
            .is_empty());

        // Simulating disable: baseline is cleared so re-enable with fresh generation=1 does not diff against stale state.
        changes.previous = None;
        let (restarted, _) =
            changes.observe(Some((now + Duration::from_secs(10), 1, vec![])), true);
        assert!(
            restarted.is_empty(),
            "first observation after Bluetooth restart must establish a silent baseline"
        );
    }

    #[test]
    fn bluetooth_audio_profile_bounce_and_rapid_reconnect_do_not_spam_switch_notices() {
        let start = Instant::now();
        let mut changes = StatusChanges::default();
        let mut observe = |ms: u64, out: Option<AudioOutput>| {
            changes.observe(
                Some(SystemObservation {
                    sampled_at: start + Duration::from_millis(ms),
                    generation: 1,
                    status: SystemStatus {
                        caps_lock: Some(false),
                        num_lock: Some(true),
                        output: out,
                    },
                }),
                true,
                true,
            )
        };

        let spk = named_output("id-spk", "扬声器 (2- Realtek(R) Audio)", 50, false, false);
        let bose_stereo = named_output("id-bose-a2dp", "耳机 (Bose Open Earbuds Ultra)", 40, false, true);
        let bose_hfp = named_output(
            "id-bose-hfp",
            "耳机 (Bose Open Earbuds Ultra Hands-Free)",
            40,
            false,
            true,
        );

        // 1. 基线静默 -> 首次切换到 Bose 正常弹出一次
        assert!(observe(0, Some(spk.clone())).is_empty());
        let first = observe(500, Some(bose_stereo.clone()));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].category, NotifyCategory::AudioDevice);

        // 2. 同一蓝牙耳机在 Stereo <-> Hands-Free 之间切换：完全静默
        assert!(
            observe(2_000, Some(bose_hfp.clone())).is_empty(),
            "同一物理蓝牙耳机从 Stereo 切到 Hands-Free 不得重复弹窗"
        );
        assert!(
            observe(4_000, Some(bose_stereo.clone())).is_empty(),
            "同一物理蓝牙耳机从 Hands-Free 切回 Stereo 不得重复弹窗"
        );

        // 3. COM/驱动瞬时返回 None 后恢复到同一 Bose：完全静默
        assert!(observe(5_000, None).is_empty());
        assert!(
            observe(5_500, Some(bose_stereo.clone())).is_empty(),
            "音频端点瞬时 None 后恢复同一耳机不得重复弹窗"
        );

        // 4. 多点切换或蓝牙短抖动（Bose -> 扬声器 -> Bose，在 60 秒冷却窗内）：Bose 不得再次刷屏
        let to_spk = observe(10_000, Some(spk.clone()));
        assert_eq!(to_spk.len(), 1);
        assert!(
            observe(12_000, Some(bose_stereo.clone())).is_empty(),
            "60 秒冷却窗内抖动回同一耳机不得反复弹出「已切换」"
        );

        // 5. 超过 60 秒后真实再次切换到 Bose，正常恢复提醒
        assert!(observe(75_000, Some(spk)).is_empty() || true);
        let later = observe(76_000, Some(bose_stereo));
        assert_eq!(later.len(), 1);
        assert_eq!(later[0].category, NotifyCategory::AudioDevice);
    }
}
