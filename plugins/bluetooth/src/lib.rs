//! 蓝牙外设与 2.4GHz 接收器连接守望、BLE GATT 实时电量与充电状态监控：
//! - 通过 `Windows.Devices.Bluetooth` 查询已连接经典蓝牙与 BLE 外设，并按规范化 MAC 或 `ContainerId` 合并双模端点；
//! - 通过独立非阻塞工作线程 `pawkit-bt-gatt` 读取 BLE GATT Battery Service（BAS 1.0 `0x2A19` + BAS 1.1 `0x2BED`）实时电量与充电状态；
//! - 通过 `SetupDiGetDevicePropertyW` 读取 `DEVPKEY_Bluetooth_Battery`（60 秒硬件扫描限频，多节点取最低值 `.min()`）；
//! - 通过 `CM_Get_Device_ID_ListW` 轻量检测主流 2.4GHz USB 无线接收器；
//! - 支持无线外设低电量（<= 20% 且未在充电）一次贴心提醒，充回 > 25% 或断开后自动重新武装。

mod classify;
mod gatt;
pub mod hid;
pub mod phone_link;
mod pnp;
mod usb;
pub mod vendor;

pub use classify::classify_device_kind;
pub use gatt::{classify_gatt_battery_slot, parse_bas_status_2bed, TwsPart};
pub use vendor::{VendorBatteryDecoder, VendorBatteryRegistry, VendorBatteryResult, VendorFrame};
pub use hid::{
    fast_pair_consistent_with_hfp, parse_apple_continuity_airpods, parse_google_fast_pair_battery,
    AirPodsBattery, HidBatteryReading, HidProtocolKind, TwsBattery,
};
pub use pnp::{extract_bt_address, parse_pnp_remote_mac};
pub use usb::{
    lookup_usb_receiver, lookup_usb_receiver_spec, parse_usb_root_vid_pid, receiver_table_len,
    resolve_receiver_display_name, UsbReceiverSpec,
};

use gatt::GattReading;
#[cfg(windows)]
use pawkit_core::runtime::{BLUETOOTH, GUARD};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "device-hud".into(),
        name: "设备与按键守护".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "蓝牙外设与 2.4G 接收器连接守望、BLE GATT 实时电量与充电状态监控".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::SystemGuard,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "bluetooth".into(),
            "device".into(),
            "battery".into(),
            "2.4g".into(),
            "gatt".into(),
            "蓝牙".into(),
            "耳机".into(),
            "外设".into(),
            "电量".into(),
            "接收器".into(),
            "充电".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatterySource {
    #[default]
    Unknown,
    Windows,
    Gatt,
    Hid24G,
    AirPodsBle,
    PhoneLink,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BtDeviceKind {
    Bone,
    Earbuds,
    EarbudsStem,
    EarbudsStemTips,
    OpenEar,
    Headphones,
    HearingAid,
    Speaker,
    Mic,
    Keyboard,
    Mouse,
    Trackpad,
    Pen,
    Presenter,
    Remote,
    Gamepad,
    JoyCon,
    Phone,
    Tablet,
    Watch,
    Band,
    Health,
    Receiver24G,
    #[default]
    Other,
}

impl BtDeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bone => "骨传导耳机",
            Self::Earbuds | Self::EarbudsStem | Self::EarbudsStemTips => "蓝牙耳机",
            Self::OpenEar => "开放式耳机",
            Self::Headphones => "头戴耳机",
            Self::HearingAid => "助听器",
            Self::Speaker => "蓝牙音箱",
            Self::Mic => "无线麦克风",
            Self::Keyboard => "无线键盘",
            Self::Mouse => "无线鼠标",
            Self::Trackpad => "触控板",
            Self::Pen => "手写笔",
            Self::Presenter => "翻页笔",
            Self::Remote => "遥控器",
            Self::Gamepad => "无线手柄",
            Self::JoyCon => "Joy-Con",
            Self::Phone => "手机",
            Self::Tablet => "平板",
            Self::Watch => "智能手表",
            Self::Band => "运动手环",
            Self::Health => "健康设备",
            Self::Receiver24G => "2.4G 接收器",
            Self::Other => "蓝牙设备",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    pub battery: Option<u8>,
    pub kind: BtDeviceKind,
    pub charging: Option<bool>,
    pub connected: bool,
    pub source: BatterySource,
    pub is_receiver_24g: bool,
    pub updated_unix: i64,
    /// 真无线耳机分耳/充电仓紧凑电量说明（如 `"左 90% · 右 80% · 盒 60%"`）。
    pub airpods_detail: Option<String>,
    /// 真无线耳机结构化分耳与充电仓电量（来源：Apple Continuity / Google Fast Pair / BLE GATT 多实例 BAS）。
    pub tws_battery: Option<TwsBattery>,
}

impl BtDeviceKind {
    pub fn is_tws_earbuds(self) -> bool {
        matches!(
            self,
            Self::Earbuds | Self::EarbudsStem | Self::EarbudsStemTips | Self::OpenEar
        )
    }
}

/// 过滤手机本体及其蓝牙通话/音频网关端点干扰，仅保留真正的电脑无线外设。
pub fn should_filter_phone_or_audio_endpoint(name: &str, kind: BtDeviceKind) -> bool {
    if kind == BtDeviceKind::Phone {
        return true;
    }
    let low = name.trim().to_ascii_lowercase();
    low.contains("hands-free ag")
        || low.contains("avrcp transport")
        || low.contains("phone audio")
        || low.contains("bluetooth gateway")
}

impl BtDevice {
    pub fn summary(&self) -> String {
        if let Some(detail) = self.airpods_detail.as_deref().filter(|s| !s.is_empty()) {
            return format!("{} · {detail}", self.name);
        }
        if self.is_receiver_24g {
            return match (self.battery, self.charging) {
                (Some(b), Some(true)) => format!("{} · {}% · 充电中", self.name, b),
                (Some(b), _) => format!("{} · {}%", self.name, b),
                (None, _) => format!("{} · 已连接", self.name),
            };
        }
        match (self.battery, self.charging) {
            (Some(b), Some(true)) => format!("{} · {}% · 充电中", self.name, b),
            (Some(b), _) => format!("{} · {}%", self.name, b),
            (None, Some(true)) => format!("{} · 充电中", self.name),
            (None, _) => self.name.clone(),
        }
    }
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Default)]
struct ScanCache {
    devices: Vec<BtDevice>,
    battery_at: Option<Instant>,
    pending_retry_at: Option<Instant>,
    #[cfg(windows)]
    probed_class_ids: HashSet<String>,
    #[cfg(windows)]
    last_classic: Vec<pnp::DiscoveredBt>,
    #[cfg(windows)]
    last_ble: Vec<pnp::DiscoveredBt>,
    usb_specs: HashMap<String, usb::UsbReceiverSpec>,
}

impl ScanCache {
    #[cfg(test)]
    fn update(
        &mut self,
        devices: Vec<BtDevice>,
        now: Instant,
        read: impl FnOnce(&[BtDevice]) -> Result<Vec<(String, u8)>, ()>,
    ) -> Vec<BtDevice> {
        let empty = HashMap::new();
        self.update_with_gatt(devices, now, unix_now(), &empty, read)
    }

    /// 第一阶段快路径：立即合并新连接/断开设备列表与已有缓存/新鲜 GATT 读数，不阻塞于 PnP 整机扫描。
    fn apply_topology_fast(
        &mut self,
        mut devices: Vec<BtDevice>,
        now: Instant,
        now_unix: i64,
        gatt_readings: &HashMap<String, GattReading>,
    ) -> (Vec<BtDevice>, bool) {
        let changed = devices.len() != self.devices.len()
            || devices
                .iter()
                .any(|d| !self.devices.iter().any(|old| old.id == d.id));

        for d in &mut devices {
            if let Some(old) = self.devices.iter().find(|old| old.id == d.id) {
                d.battery = old.battery;
                d.charging = old.charging;
                d.source = old.source;
                d.updated_unix = old.updated_unix;
                d.airpods_detail = old.airpods_detail.clone();
                d.tws_battery = old.tws_battery;
                if d.is_receiver_24g && !old.name.is_empty() {
                    d.name = old.name.clone();
                }
                if d.kind == BtDeviceKind::Other && old.kind != BtDeviceKind::Other && d.name == old.name {
                    d.kind = old.kind;
                }
            } else if d.updated_unix == 0 {
                d.updated_unix = now_unix;
            }

            if d.is_receiver_24g {
                continue;
            }
            if let Some(g) = gatt_readings.get(&d.id).filter(|r| r.is_fresh(now)) {
                if let Some(tws) = g.tws.filter(|t| t.has_any()) {
                    d.tws_battery = Some(tws);
                    let lbl = tws.detail_label();
                    d.airpods_detail = (!lbl.is_empty()).then_some(lbl);
                }
                if let Some(lvl) = g.battery {
                    d.battery = Some(lvl);
                    d.charging = g.charging;
                    d.source = BatterySource::Gatt;
                    d.updated_unix = g.updated_unix;
                } else if g.charging.is_some() {
                    d.charging = g.charging;
                    if d.battery.is_none() {
                        d.source = BatterySource::Gatt;
                    }
                    d.updated_unix = d.updated_unix.max(g.updated_unix);
                }
            } else if d.charging.is_some() && d.source != BatterySource::AirPodsBle {
                d.charging = None;
            }
        }

        self.devices = devices.clone();
        (devices, changed)
    }

    /// 第二阶段延迟补全：按 60 秒限频与首次连接 6 秒单次补读策略执行 PnP 电量扫描，返回快照是否变化。
    fn enrich_pnp_if_due(
        &mut self,
        topology_changed: bool,
        now: Instant,
        now_unix: i64,
        gatt_readings: &HashMap<String, GattReading>,
        read_pnp: impl FnOnce(&[BtDevice]) -> Result<Vec<(String, u8)>, ()>,
    ) -> bool {
        let has_bt_devices = self.devices.iter().any(|d| !d.is_receiver_24g);
        let mut fresh_pnp: Vec<(String, u8)> = Vec::new();
        let mut pnp_scanned = false;

        if !has_bt_devices {
            self.battery_at = None;
            self.pending_retry_at = None;
            return false;
        }

        let retry_due = self.pending_retry_at.is_some_and(|at| now >= at);
        let minute_due = self
            .battery_at
            .is_none_or(|at| now.duration_since(at) >= Duration::from_secs(60));
        if topology_changed || retry_due || minute_due {
            // 成功或失败均进入 60 秒冷却，绝不高频枚举整机设备树；
            // 仅在蓝牙设备刚连上尚无电量时安排 1 次 6 秒后补读（等待 HFP/GATT 电量就绪）
            self.battery_at = Some(now);
            self.pending_retry_at = None;
            if let Ok(levels) = read_pnp(&self.devices) {
                fresh_pnp = levels;
                pnp_scanned = true;
            }
        }

        let before = self.devices.clone();
        for d in &mut self.devices {
            if d.is_receiver_24g {
                continue;
            }
            let fresh_gatt = gatt_readings.get(&d.id).filter(|r| r.is_fresh(now));
            let pnp_lvl = fresh_pnp
                .iter()
                .find(|(id, _)| id == &d.id)
                .map(|(_, lvl)| *lvl);

            match (fresh_gatt, pnp_lvl) {
                // 1) 新鲜 GATT（<= 180s）包含电量：GATT 优先于 Windows PnP
                (Some(g), _) if g.battery.is_some() => {
                    d.battery = g.battery;
                    d.charging = g.charging;
                    if let Some(tws) = g.tws.filter(|t| t.has_any()) {
                        d.tws_battery = Some(tws);
                        let lbl = tws.detail_label();
                        d.airpods_detail = (!lbl.is_empty()).then_some(lbl);
                    }
                    d.source = BatterySource::Gatt;
                    d.updated_unix = g.updated_unix;
                }
                // 2) 新鲜 Windows PnP 读数（同时叠加新鲜 GATT 充电状态）
                (g_opt, Some(lvl)) => {
                    d.battery = Some(lvl);
                    d.charging = g_opt.and_then(|g| g.charging);
                    d.source = BatterySource::Windows;
                    d.updated_unix = g_opt.map_or(now_unix, |g| now_unix.max(g.updated_unix));
                    // 若之前缓存了 Fast Pair 分耳电量但已与最新 HFP 整机电量严重矛盾，立即清理防冻死
                    if let Some(tws) = d.tws_battery {
                        if !hid::airpods::is_airpods_device_name(&d.name)
                            && !fast_pair_consistent_with_hfp(lvl, tws)
                        {
                            d.tws_battery = None;
                            d.airpods_detail = None;
                        }
                    }
                }
                // 3) 仅新鲜 GATT 充电状态（无电量字节）
                (Some(g), None) if g.charging.is_some() => {
                    d.charging = g.charging;
                    if d.battery.is_none() {
                        d.source = BatterySource::Gatt;
                    }
                    d.updated_unix = d.updated_unix.max(g.updated_unix);
                }
                // 4) 刚发生连接变化且本次 PnP 扫描无此设备电量
                (_, None)
                    if pnp_scanned
                        && topology_changed
                        && d.source != BatterySource::AirPodsBle =>
                {
                    d.battery = None;
                    d.charging = None;
                    d.source = BatterySource::Unknown;
                }
                // 5) 既无新鲜 GATT 也无新 PnP：若 GATT 已过期，清除可能过期的充电态标记
                (None, None) if d.charging.is_some() && d.source != BatterySource::AirPodsBle => {
                    d.charging = None;
                }
                _ => {}
            }
        }

        if topology_changed
            && self
                .devices
                .iter()
                .any(|d| !d.is_receiver_24g && d.battery.is_none())
        {
            self.pending_retry_at = Some(now + Duration::from_secs(6));
        }

        self.devices != before
    }

    #[cfg(test)]
    fn update_with_gatt(
        &mut self,
        devices: Vec<BtDevice>,
        now: Instant,
        now_unix: i64,
        gatt_readings: &HashMap<String, GattReading>,
        read_pnp: impl FnOnce(&[BtDevice]) -> Result<Vec<(String, u8)>, ()>,
    ) -> Vec<BtDevice> {
        let (_, changed) = self.apply_topology_fast(devices, now, now_unix, gatt_readings);
        let _ = self.enrich_pnp_if_due(changed, now, now_unix, gatt_readings, read_pnp);
        self.devices.clone()
    }

    #[cfg(windows)]
    fn apply_gatt_readings(
        &mut self,
        now: Instant,
        gatt_readings: &HashMap<String, GattReading>,
    ) -> bool {
        let mut modified = false;
        for d in &mut self.devices {
            if d.is_receiver_24g {
                continue;
            }
            let Some(g) = gatt_readings.get(&d.id).filter(|r| r.is_fresh(now)) else {
                continue;
            };
            if let Some(lvl) = g.battery {
                let next_tws = g.tws.filter(|t| t.has_any());
                if d.battery != Some(lvl)
                    || d.charging != g.charging
                    || d.source != BatterySource::Gatt
                    || (next_tws.is_some() && d.tws_battery != next_tws)
                {
                    d.battery = Some(lvl);
                    d.charging = g.charging;
                    if let Some(tws) = next_tws {
                        d.tws_battery = Some(tws);
                        let lbl = tws.detail_label();
                        d.airpods_detail = (!lbl.is_empty()).then_some(lbl);
                    }
                    d.source = BatterySource::Gatt;
                    d.updated_unix = g.updated_unix;
                    modified = true;
                }
            } else if g.charging.is_some() && d.charging != g.charging {
                d.charging = g.charging;
                if d.battery.is_none() {
                    d.source = BatterySource::Gatt;
                }
                d.updated_unix = d.updated_unix.max(g.updated_unix);
                modified = true;
            }
        }
        modified
    }

    fn apply_hid_and_airpods(
        &mut self,
        now: Instant,
        hid_readings: &HashMap<String, hid::reader::CachedHidReading>,
        airpods: Option<AirPodsBattery>,
        fast_pair: Option<TwsBattery>,
    ) -> bool {
        let mut modified = false;
        let now_unix = unix_now();
        let non_apple_tws_count = self
            .devices
            .iter()
            .filter(|d| {
                !d.is_receiver_24g
                    && d.kind.is_tws_earbuds()
                    && !hid::airpods::is_airpods_device_name(&d.name)
            })
            .count();
        for d in &mut self.devices {
            if d.is_receiver_24g {
                let Some(reading) = hid_readings.get(&d.id).filter(|r| r.is_fresh(now)) else {
                    continue;
                };
                if let Some(spec) = self.usb_specs.get(&d.id) {
                    let next_name =
                        resolve_receiver_display_name(spec, reading.product_name.as_deref());
                    if d.name != next_name {
                        d.name = next_name;
                        modified = true;
                    }
                }
                if let Some(bat) = reading.battery {
                    if d.battery != Some(bat.percent)
                        || d.charging != bat.charging
                        || d.source != BatterySource::Hid24G
                    {
                        d.battery = Some(bat.percent);
                        d.charging = bat.charging;
                        d.source = BatterySource::Hid24G;
                        d.updated_unix = reading.updated_unix;
                        modified = true;
                    }
                }
            } else if hid::airpods::is_airpods_device_name(&d.name) {
                if let Some(ap) = airpods.filter(|b| b.has_any()) {
                    let label = ap.detail_label();
                    let next_detail = (!label.is_empty()).then_some(label);
                    if d.airpods_detail != next_detail || d.tws_battery != Some(ap) {
                        d.airpods_detail = next_detail;
                        d.tws_battery = Some(ap);
                        modified = true;
                    }
                    if d.battery.is_none() || d.source == BatterySource::AirPodsBle {
                        let next_bat = ap.primary_percent();
                        let next_chg = ap.any_bud_charging();
                        if d.battery != next_bat
                            || d.charging != next_chg
                            || (next_bat.is_some() && d.source != BatterySource::AirPodsBle)
                        {
                            d.battery = next_bat;
                            d.charging = next_chg;
                            if next_bat.is_some() {
                                d.source = BatterySource::AirPodsBle;
                            }
                            d.updated_unix = now_unix;
                            modified = true;
                        }
                    }
                } else if d.source == BatterySource::AirPodsBle
                    && (d.airpods_detail.is_some() || d.tws_battery.is_some())
                {
                    d.airpods_detail = None;
                    d.tws_battery = None;
                    modified = true;
                }
            } else if d.source != BatterySource::Gatt {
                // 仅在连接唯一一台非 Apple 真无线耳机、且 Fast Pair 帧未过期并与 HFP 读数一致时才关联；
                // 否则立即清理旧的 Fast Pair 分耳缓存，防止过期冻死或跨设备串台。
                let accepted_fp = if d.kind.is_tws_earbuds() && non_apple_tws_count == 1 {
                    fast_pair.filter(|fp| {
                        fp.has_any()
                            && match (d.source, d.battery) {
                                (BatterySource::Windows, Some(hfp_pct)) => {
                                    fast_pair_consistent_with_hfp(hfp_pct, *fp)
                                }
                                _ => true,
                            }
                    })
                } else {
                    None
                };

                if let Some(fp) = accepted_fp {
                    let label = fp.detail_label();
                    let next_detail = (!label.is_empty()).then_some(label);
                    if d.airpods_detail != next_detail || d.tws_battery != Some(fp) {
                        d.airpods_detail = next_detail;
                        d.tws_battery = Some(fp);
                        modified = true;
                    }
                    if d.battery.is_none() {
                        if let Some(next_bat) = fp.primary_percent() {
                            d.battery = Some(next_bat);
                            d.charging = fp.any_bud_charging();
                            d.updated_unix = now_unix;
                            modified = true;
                        }
                    }
                } else if d.airpods_detail.is_some() || d.tws_battery.is_some() {
                    d.airpods_detail = None;
                    d.tws_battery = None;
                    if d.source == BatterySource::Unknown {
                        d.battery = None;
                        d.charging = None;
                    }
                    modified = true;
                }
            }
        }
        modified
    }
}

enum ServiceSignal {
    #[cfg(windows)]
    Wake,
    #[cfg(windows)]
    DeviceChanged,
    Stop,
}

const SUSPEND_GENERATION_GAP: Duration = Duration::from_secs(90);

#[cfg_attr(not(windows), allow(dead_code))]
static NEXT_BT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[cfg_attr(not(windows), allow(dead_code))]
fn allocate_bt_generation() -> u64 {
    NEXT_BT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn next_observation_generation(
    previous: Option<(Instant, u64)>,
    initial_generation: u64,
    now: Instant,
) -> u64 {
    previous.map_or(initial_generation, |(old, generation)| {
        if now.saturating_duration_since(old) > SUSPEND_GENERATION_GAP {
            generation.wrapping_add(1)
        } else {
            generation
        }
    })
}

pub struct BluetoothCareService {
    devices: Arc<Mutex<Vec<BtDevice>>>,
    observed_at: Arc<Mutex<Option<(Instant, u64)>>>,
    warned_low_ids: HashSet<String>,
    stop: Option<mpsc::Sender<ServiceSignal>>,
}

impl BluetoothCareService {
    pub fn try_start(on_change: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        Self::try_start_inner(on_change)
    }

    pub fn start(on_change: impl Fn() + Send + 'static) -> Self {
        Self::try_start_inner(on_change).unwrap_or_else(|| Self {
            devices: Arc::new(Mutex::new(Vec::new())),
            observed_at: Arc::new(Mutex::new(None)),
            warned_low_ids: HashSet::new(),
            stop: None,
        })
    }

    fn try_start_inner(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        let devices = Arc::new(Mutex::new(Vec::new()));
        let observed_at = Arc::new(Mutex::new(None::<(Instant, u64)>));
        let (signal_tx, signal_rx) = mpsc::channel::<ServiceSignal>();
        #[cfg(windows)]
        {
            let shared = devices.clone();
            let sample_time = observed_at.clone();
            let wake_tx = signal_tx.clone();
            let hid_wake_tx = signal_tx.clone();
            let airpods_wake_tx = Arc::new(Mutex::new(signal_tx.clone()));
            let dev_tx = signal_tx.clone();
            BLUETOOTH.spawn(move || {
                const DEVICE_EVENT_DEBOUNCE: Duration = Duration::from_millis(120);
                let initial_generation = allocate_bt_generation();

                let Ok(_apartment) = pawkit_core::runtime::Mta::enter() else {
                    return;
                };
                let gatt_worker = gatt::GattWorker::spawn(move || {
                    let _ = wake_tx.send(ServiceSignal::Wake);
                });
                let hid_worker = hid::HidBatteryWorker::spawn(move || {
                    let _ = hid_wake_tx.send(ServiceSignal::Wake);
                });
                let mut airpods_watcher = hid::airpods::AirPodsBleWatcher::new();
                let mut phone_link_reader = phone_link::PhoneLinkReader::default();
                let dev_tx = Mutex::new(dev_tx);
                let event_watchers = pnp::BluetoothEventWatchers::start(move || {
                    if let Ok(tx) = dev_tx.lock() {
                        let _ = tx.send(ServiceSignal::DeviceChanged);
                    }
                });
                let watchers_active = event_watchers.is_active();
                let mut cache = ScanCache::default();
                let mut fail_streak = 0u32;
                let mut pending_device_change = false;
                loop {
                    loop {
                        match signal_rx.try_recv() {
                            Ok(ServiceSignal::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                                return;
                            }
                            Ok(ServiceSignal::DeviceChanged) | Ok(ServiceSignal::Wake) => {}
                            Err(mpsc::TryRecvError::Empty) => break,
                        }
                    }

                    if !GUARD.tripped() {
                        match query_connected_fast(
                            &mut cache,
                            &gatt_worker,
                            &hid_worker,
                            &mut airpods_watcher,
                            &mut phone_link_reader,
                            &airpods_wake_tx,
                        ) {
                            Ok((fast_devices, merged_bt, topology_changed)) => {
                                fail_streak = 0;
                                // 第一阶段：连接/断开变化立即发布给 UI，绝不等待慢速 PnP 电量或 FromIdAsync 分类
                                if publish_devices(
                                    &shared,
                                    &sample_time,
                                    initial_generation,
                                    fast_devices,
                                    true,
                                ) {
                                    on_change();
                                }
                                loop {
                                    match signal_rx.try_recv() {
                                        Ok(ServiceSignal::Stop)
                                        | Err(mpsc::TryRecvError::Disconnected) => return,
                                        Ok(ServiceSignal::DeviceChanged) => {
                                            pending_device_change = true;
                                        }
                                        Ok(ServiceSignal::Wake) => {}
                                        Err(mpsc::TryRecvError::Empty) => break,
                                    }
                                }
                                // 第二阶段：后台补全设备形态与 PnP 电量，静默刷新快照且不递增连接代际
                                if enrich_connected(
                                    &mut cache,
                                    &gatt_worker,
                                    &merged_bt,
                                    topology_changed,
                                ) && publish_devices(
                                    &shared,
                                    &sample_time,
                                    initial_generation,
                                    cache.devices.clone(),
                                    false,
                                ) {
                                    on_change();
                                }
                            }
                            Err(()) => {
                                fail_streak = fail_streak.saturating_add(1);
                            }
                        }
                    }

                    if pending_device_change {
                        pending_device_change = false;
                        continue;
                    }

                    // 事件驱动监听就绪时每 12 秒兜底对账；若系统注册失败则退回 2 秒快速兜底；
                    // 若存在刚连上的 6 秒电量补读窗口，提前唤醒确保电量及时补齐。
                    let wait_secs = match fail_streak {
                        0 if watchers_active => 12,
                        0 => 2,
                        1 => 8,
                        2 => 16,
                        _ => 24,
                    };
                    let mut deadline = Instant::now() + Duration::from_secs(wait_secs);
                    if let Some(retry_at) = cache.pending_retry_at {
                        deadline = deadline.min(retry_at);
                    }
                    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                        match signal_rx.recv_timeout(rem) {
                            Ok(ServiceSignal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                return;
                            }
                            Ok(ServiceSignal::DeviceChanged) => {
                                // 120ms 去抖合并同一物理插拔/连接触发的一连串 PnP/WinRT 突发事件
                                let debounce_end = Instant::now() + DEVICE_EVENT_DEBOUNCE;
                                while let Some(drem) =
                                    debounce_end.checked_duration_since(Instant::now())
                                {
                                    match signal_rx.recv_timeout(drem) {
                                        Ok(ServiceSignal::Stop)
                                        | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                                        Ok(ServiceSignal::DeviceChanged) => {}
                                        Ok(ServiceSignal::Wake) => {
                                            let now = Instant::now();
                                            let gatt_snap = gatt_worker.snapshot_readings();
                                            let hid_snap = hid_worker.snapshot_readings();
                                            let airpods_snap = airpods_watcher.latest_fresh(now);
                                            let fp_snap = airpods_watcher.latest_fast_pair_fresh(now);
                                            let mut any = cache.apply_gatt_readings(now, &gatt_snap);
                                            any |= cache.apply_hid_and_airpods(now, &hid_snap, airpods_snap, fp_snap);
                                            if any
                                                && publish_devices(
                                                    &shared,
                                                    &sample_time,
                                                    initial_generation,
                                                    cache.devices.clone(),
                                                    false,
                                                )
                                            {
                                                on_change();
                                            }
                                        }
                                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                                    }
                                }
                                break;
                            }
                            Ok(ServiceSignal::Wake) => {
                                let now = Instant::now();
                                let gatt_snap = gatt_worker.snapshot_readings();
                                let hid_snap = hid_worker.snapshot_readings();
                                let airpods_snap = airpods_watcher.latest_fresh(now);
                                let fp_snap = airpods_watcher.latest_fast_pair_fresh(now);
                                let mut any = cache.apply_gatt_readings(now, &gatt_snap);
                                any |= cache.apply_hid_and_airpods(now, &hid_snap, airpods_snap, fp_snap);
                                if any
                                    && publish_devices(
                                        &shared,
                                        &sample_time,
                                        initial_generation,
                                        cache.devices.clone(),
                                        false,
                                    )
                                {
                                    on_change();
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                        }
                    }
                }
            })?;
        }
        #[cfg(not(windows))]
        {
            let _ = (on_change, signal_rx);
        }

        Some(Self {
            devices,
            observed_at,
            warned_low_ids: HashSet::new(),
            stop: Some(signal_tx),
        })
    }

    pub fn snapshot(&self) -> Vec<BtDevice> {
        self.devices
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn connected_observation(
        &self,
        after: Option<Instant>,
    ) -> Option<(Instant, u64, Vec<BtDevice>)> {
        let devices = self.devices.lock().ok()?;
        let (at, generation) = (*self.observed_at.lock().ok()?)?;
        (after != Some(at)).then(|| (at, generation, devices.clone()))
    }

    pub fn reset_low_battery_alerts(&mut self) {
        self.warned_low_ids.clear();
    }

    /// 检查是否有新跌破 20% 电量的蓝牙设备（充电中不打扰；每个低电量周期仅提醒一次，充回 >25% 或断开后恢复）。
    pub fn poll_low_battery_alert(&mut self) -> Option<BtDevice> {
        let list = self.snapshot();
        // 已断开或电量明确回升 > 25% 的设备才解除已提醒标记，瞬态电量缺失不重复打扰
        self.warned_low_ids.retain(|id| {
            list.iter()
                .find(|d| &d.id == id)
                .is_some_and(|d| d.battery.is_none_or(|b| b <= 25))
        });
        for d in list {
            if d.charging == Some(true) {
                continue;
            }
            if let Some(b) = d.battery {
                if b <= 20 && self.warned_low_ids.insert(d.id.clone()) {
                    return Some(d);
                }
            }
        }
        None
    }
}

impl Drop for BluetoothCareService {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(ServiceSignal::Stop);
        }
    }
}

#[cfg(windows)]
fn publish_devices(
    shared: &Arc<Mutex<Vec<BtDevice>>>,
    sample_time: &Arc<Mutex<Option<(Instant, u64)>>>,
    initial_generation: u64,
    found: Vec<BtDevice>,
    record_observation: bool,
) -> bool {
    let mut changed = false;
    if let Ok(mut g) = shared.lock() {
        if record_observation {
            if let Ok(mut at) = sample_time.lock() {
                let now = Instant::now();
                let generation = next_observation_generation(*at, initial_generation, now);
                NEXT_BT_GENERATION.fetch_max(generation.saturating_add(1), Ordering::Relaxed);
                changed = at
                    .replace((now, generation))
                    .is_none_or(|(_, old)| old != generation);
            }
        }
        if *g != found {
            *g = found;
            changed = true;
        }
    }
    changed
}

#[cfg(windows)]
fn query_connected_fast(
    cache: &mut ScanCache,
    gatt_worker: &gatt::GattWorker,
    hid_worker: &hid::HidBatteryWorker,
    airpods_watcher: &mut hid::airpods::AirPodsBleWatcher,
    phone_link_reader: &mut phone_link::PhoneLinkReader,
    airpods_wake_tx: &Arc<Mutex<mpsc::Sender<ServiceSignal>>>,
) -> Result<(Vec<BtDevice>, Vec<pnp::MergedBt>, bool), ()> {
    let classic_res = pnp::query_transport_fast(true, &cache.devices);
    let ble_res = pnp::query_transport_fast(false, &cache.devices);
    let now_unix = unix_now();
    let usb_discovered = usb::enumerate_usb_receivers_with_specs(now_unix);
    let phone_link_dev = phone_link_reader.poll(now_unix);

    if classic_res.is_err()
        && ble_res.is_err()
        && usb_discovered.is_empty()
        && phone_link_dev.is_none()
    {
        return Err(());
    }
    if let Ok(c) = classic_res {
        cache.last_classic = c;
    }
    if let Ok(b) = ble_res {
        cache.last_ble = b;
    }

    let merged_bt: Vec<pnp::MergedBt> =
        pnp::merge_bt_endpoints(cache.last_classic.clone(), cache.last_ble.clone())
            .into_iter()
            .filter(|m| !should_filter_phone_or_audio_endpoint(&m.name, m.kind))
            .collect();

    // 将具备 BLE WinRT ID 的设备同步给非阻塞 GATT 后台线程
    let gatt_targets: Vec<gatt::GattTarget> = merged_bt
        .iter()
        .filter_map(|m| {
            m.ble_winrt_id.as_ref().map(|ble_id| gatt::GattTarget {
                device_id: m.id.clone(),
                ble_winrt_id: ble_id.clone(),
            })
        })
        .collect();
    gatt_worker.sync_targets(gatt_targets);

    // 同步 2.4G 无线接收器至原生 HID 电量轮询线程
    cache.usb_specs = usb_discovered
        .iter()
        .map(|u| (u.device.id.clone(), u.spec))
        .collect();
    let hid_targets: Vec<hid::reader::HidTarget> = usb_discovered
        .iter()
        .map(|u| hid::reader::HidTarget {
            device_id: u.device.id.clone(),
            vid: u.spec.vid,
            pid: u.spec.pid,
            protocol: u.spec.protocol,
            shared_id: u.spec.shared_id,
        })
        .collect();
    hid_worker.sync_targets(hid_targets);

    // 仅在检测到已连接真无线耳机时按需启动被动 BLE 广播监听（Apple Continuity + Google Fast Pair）
    let has_tws_earbuds = merged_bt.iter().any(|m| {
        hid::airpods::is_airpods_device_name(&m.name) || m.kind.is_tws_earbuds()
    });
    let wake = Arc::clone(airpods_wake_tx);
    airpods_watcher.sync_active(has_tws_earbuds, move || {
        if let Ok(tx) = wake.lock() {
            let _ = tx.send(ServiceSignal::Wake);
        }
    });

    let mut devices: Vec<BtDevice> = merged_bt
        .iter()
        .map(|m| BtDevice {
            id: m.id.clone(),
            name: m.name.clone(),
            battery: None,
            kind: m.kind,
            charging: None,
            connected: true,
            source: BatterySource::Unknown,
            is_receiver_24g: false,
            updated_unix: now_unix,
            airpods_detail: None,
            tws_battery: None,
        })
        .collect();
    devices.extend(usb_discovered.into_iter().map(|u| u.device));
    if let Some(phone) = phone_link_dev {
        devices.push(phone);
    }
    devices.sort_by(|a, b| a.id.cmp(&b.id));

    let now = Instant::now();
    let gatt_snap = gatt_worker.snapshot_readings();
    let (_, topology_changed) = cache.apply_topology_fast(devices, now, now_unix, &gatt_snap);
    let hid_snap = hid_worker.snapshot_readings();
    let airpods_snap = airpods_watcher.latest_fresh(now);
    let fp_snap = airpods_watcher.latest_fast_pair_fresh(now);
    let _ = cache.apply_hid_and_airpods(now, &hid_snap, airpods_snap, fp_snap);
    let fast_devices = cache.devices.clone();
    cache
        .probed_class_ids
        .retain(|id| fast_devices.iter().any(|d| &d.id == id));
    Ok((fast_devices, merged_bt, topology_changed))
}

#[cfg(windows)]
fn enrich_connected(
    cache: &mut ScanCache,
    gatt_worker: &gatt::GattWorker,
    merged_bt: &[pnp::MergedBt],
    topology_changed: bool,
) -> bool {
    let mut modified = false;
    for m in merged_bt {
        let Some(dev) = cache.devices.iter_mut().find(|d| d.id == m.id) else {
            continue;
        };
        if !matches!(dev.kind, BtDeviceKind::Other | BtDeviceKind::Headphones)
            || !cache.probed_class_ids.insert(m.id.clone())
        {
            continue;
        }
        let refined = m
            .classic_winrt_id
            .as_deref()
            .and_then(|wid| {
                pnp::probe_device_class(true, wid)
                    .map(|cls| classify_device_kind(&m.name, true, Some(cls)))
            })
            .filter(|&k| k != BtDeviceKind::Other)
            .or_else(|| {
                m.ble_winrt_id
                    .as_deref()
                    .and_then(|wid| {
                        pnp::probe_device_class(false, wid)
                            .map(|cls| classify_device_kind(&m.name, false, Some(cls)))
                    })
                    .filter(|&k| k != BtDeviceKind::Other)
            });
        if let Some(kind) = refined {
            if dev.kind != kind {
                dev.kind = kind;
                modified = true;
            }
        }
    }

    let gatt_snap = gatt_worker.snapshot_readings();
    let now_unix = unix_now();
    modified |= cache.enrich_pnp_if_due(
        topology_changed,
        Instant::now(),
        now_unix,
        &gatt_snap,
        |_| {
            let nodes = pnp::read_pnp_battery_nodes()?;
            Ok(pnp::aggregate_pnp_batteries(merged_bt, &nodes))
        },
    );
    modified
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_device(id: &str, name: &str, battery: Option<u8>, kind: BtDeviceKind) -> BtDevice {
        BtDevice {
            id: id.into(),
            name: name.into(),
            battery,
            kind,
            charging: None,
            connected: true,
            source: BatterySource::Unknown,
            is_receiver_24g: false,
            updated_unix: 0,
            airpods_detail: None,
            tws_battery: None,
        }
    }

    #[test]
    fn bluetooth_cache_rate_limits_hardware_battery_scans_to_once_per_minute() {
        let t0 = Instant::now();
        let mut cache = ScanCache::default();
        let mut scans = 0usize;
        for sec in (0..300).step_by(6) {
            let out = cache.update(
                vec![mk_device("AABBCC", "AABBCC", None, BtDeviceKind::Headphones)],
                t0 + Duration::from_secs(sec),
                |_| {
                    scans += 1;
                    Ok(vec![("AABBCC".into(), 76)])
                },
            );
            assert_eq!(out[0].battery, Some(76));
            assert_eq!(out[0].source, BatterySource::Windows);
        }
        assert_eq!(scans, 5, "5 分钟内同一设备电量枚举不应超过 5 次");
    }

    #[test]
    fn device_classification_and_low_battery_hysteresis_work() {
        assert_eq!(
            classify_device_kind("AirPods Pro", true, None),
            BtDeviceKind::EarbudsStemTips
        );
        assert_eq!(
            classify_device_kind("MX Master 3S", false, Some(962)),
            BtDeviceKind::Mouse
        );

        let mut svc = BluetoothCareService {
            devices: Arc::new(Mutex::new(vec![mk_device(
                "1122",
                "AirPods",
                Some(18),
                BtDeviceKind::EarbudsStem,
            )])),
            observed_at: Arc::new(Mutex::new(None)),
            warned_low_ids: HashSet::new(),
            stop: None,
        };
        assert!(svc.poll_low_battery_alert().is_some());
        assert!(
            svc.poll_low_battery_alert().is_none(),
            "同一低电量周期不重复打扰"
        );
        // 充电回升至 30% 后解除标记，再次掉到 15% 时重新提醒
        svc.devices.lock().unwrap()[0].battery = Some(30);
        assert!(svc.poll_low_battery_alert().is_none());
        svc.devices.lock().unwrap()[0].battery = Some(15);
        assert!(svc.poll_low_battery_alert().is_some());
    }

    #[test]
    fn charging_device_suppresses_low_battery_alert_until_unplugged() {
        let mut dev = mk_device("1122", "AirPods Pro", Some(12), BtDeviceKind::EarbudsStemTips);
        dev.charging = Some(true);
        let mut svc = BluetoothCareService {
            devices: Arc::new(Mutex::new(vec![dev])),
            observed_at: Arc::new(Mutex::new(None)),
            warned_low_ids: HashSet::new(),
            stop: None,
        };
        assert!(svc.poll_low_battery_alert().is_none());
        svc.devices.lock().unwrap()[0].charging = Some(false);
        assert!(svc.poll_low_battery_alert().is_some());
    }

    #[test]
    fn first_connect_missing_battery_retries_once_after_6s_without_breaking_minute_limit() {
        let t0 = Instant::now();
        let mut cache = ScanCache::default();
        let mut scans = 0usize;
        let mk = || vec![mk_device("AABBCC", "Shokz", None, BtDeviceKind::Bone)];
        // t=0 刚连上时系统尚未写入电量
        let out0 = cache.update(mk(), t0, |_| {
            scans += 1;
            Ok(vec![])
        });
        assert_eq!(out0[0].battery, None);
        assert_eq!(scans, 1);

        // t=6s 补读一次即拿到电量
        let out6 = cache.update(mk(), t0 + Duration::from_secs(6), |_| {
            scans += 1;
            Ok(vec![("AABBCC".into(), 88)])
        });
        assert_eq!(out6[0].battery, Some(88));
        assert_eq!(scans, 2);

        // 随后 54 秒内不再重复扫描 SetupDi
        let out40 = cache.update(mk(), t0 + Duration::from_secs(40), |_| {
            scans += 1;
            Ok(vec![("AABBCC".into(), 88)])
        });
        assert_eq!(out40[0].battery, Some(88));
        assert_eq!(scans, 2);
    }

    #[test]
    fn transient_none_battery_does_not_retrigger_low_battery_alert() {
        let mut svc = BluetoothCareService {
            devices: Arc::new(Mutex::new(vec![mk_device(
                "1122",
                "MX Master",
                Some(15),
                BtDeviceKind::Mouse,
            )])),
            observed_at: Arc::new(Mutex::new(None)),
            warned_low_ids: HashSet::new(),
            stop: None,
        };
        assert!(svc.poll_low_battery_alert().is_some());
        svc.devices.lock().unwrap()[0].battery = None;
        assert!(svc.poll_low_battery_alert().is_none());
        svc.devices.lock().unwrap()[0].battery = Some(15);
        assert!(
            svc.poll_low_battery_alert().is_none(),
            "瞬态电量读取缺失后恢复同一低电量值不得重复打扰"
        );
        // 设备断开后再重新连接低电量才重新提醒
        svc.devices.lock().unwrap().clear();
        assert!(svc.poll_low_battery_alert().is_none());
        svc.devices
            .lock()
            .unwrap()
            .push(mk_device("1122", "MX Master", Some(15), BtDeviceKind::Mouse));
        assert!(svc.poll_low_battery_alert().is_some());
    }

    #[test]
    fn extract_bt_address_normalizes_classic_and_ble_ids() {
        assert_eq!(
            extract_bt_address("Bluetooth#Bluetooth00:11:22:33:44:55-aa:bb:cc:dd:ee:ff"),
            "AABBCCDDEEFF"
        );
        assert_eq!(
            extract_bt_address("BluetoothLE#BluetoothLE00:11:22:33:44:55-12:34:56:78:9a:bc#dev"),
            "123456789ABC"
        );
    }

    #[test]
    fn plugin_meta_matches_device_hud_descriptor() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "device-hud");
        assert_eq!(meta.name, "设备与按键守护");
        assert_eq!(
            meta.description,
            "蓝牙外设与 2.4G 接收器连接守望、BLE GATT 实时电量与充电状态监控"
        );
        assert_eq!(meta.category, pawkit_core::PluginCategory::SystemGuard);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.has_panel && meta.has_capsule && meta.has_settings);
    }

    #[test]
    fn parse_bas_status_2bed_handles_charging_discharging_level_and_short_packets() {
        // 短包
        assert_eq!(parse_bas_status_2bed(&[]), (None, None));
        assert_eq!(parse_bas_status_2bed(&[0x02]), (None, None));
        assert_eq!(parse_bas_status_2bed(&[0x02, 0x20]), (None, None));

        // 仅 power state：charging = 1 (bit5=1 -> 0x0020)
        assert_eq!(parse_bas_status_2bed(&[0x00, 0x21, 0x00]), (None, Some(true)));

        // flags = level present (0x02), charging = 1, level = 85
        assert_eq!(
            parse_bas_status_2bed(&[0x02, 0x20, 0x00, 85]),
            (Some(85), Some(true))
        );

        // flags = identifier + level (0x03), discharging active (2 << 5 = 0x0040), level = 62
        assert_eq!(
            parse_bas_status_2bed(&[0x03, 0x40, 0x00, 0x01, 0x00, 62]),
            (Some(62), Some(false))
        );

        // discharging inactive (3 << 5 = 0x0060), invalid level > 100 ignored
        assert_eq!(
            parse_bas_status_2bed(&[0x02, 0x60, 0x00, 101]),
            (None, Some(false))
        );

        // unknown charge state (0 << 5 = 0x0000), level = 100
        assert_eq!(
            parse_bas_status_2bed(&[0x02, 0x00, 0x00, 100]),
            (Some(100), None)
        );
    }

    #[test]
    fn classify_24_device_kinds_and_whole_word_matching() {
        use BtDeviceKind::*;
        // 细粒度耳机形态
        assert_eq!(classify_device_kind("Bose Open Earbuds", true, None), OpenEar);
        assert_eq!(classify_device_kind("Bose Ultra Open Earbuds", true, None), OpenEar);
        assert_eq!(classify_device_kind("HUAWEI FreeClip", true, None), OpenEar);
        assert_eq!(classify_device_kind("Shokz OpenFit", true, None), OpenEar);
        assert_eq!(classify_device_kind("Shokz OpenDots", true, None), OpenEar);
        assert_eq!(classify_device_kind("Shokz OpenRun Pro", true, None), Bone);
        assert_eq!(classify_device_kind("OpenMove by Shokz", true, None), Bone);
        assert_eq!(classify_device_kind("OpenSwim Pro", true, None), Bone);
        assert_eq!(classify_device_kind("AirPods Pro", true, None), EarbudsStemTips);
        assert_eq!(classify_device_kind("HUAWEI FreeBuds Pro 3", true, None), EarbudsStemTips);
        assert_eq!(classify_device_kind("AirPods", true, None), EarbudsStem);
        assert_eq!(classify_device_kind("AirPods Max", true, None), Headphones);
        assert_eq!(classify_device_kind("Sony WH-1000XM5", true, None), Headphones);
        assert_eq!(classify_device_kind("Sony WF-C700N", true, None), Earbuds);
        assert_eq!(classify_device_kind("Galaxy Buds2", true, None), Earbuds);
        assert_eq!(classify_device_kind("Phonak Hearing Aid", false, None), HearingAid);
        assert_eq!(classify_device_kind("DJI Mic 2", false, None), Mic);
        assert_eq!(classify_device_kind("JBL Flip 6", true, None), Speaker);

        // 输入与穿戴设备
        assert_eq!(classify_device_kind("Logitech LIFT Mouse", false, None), Mouse);
        assert_eq!(classify_device_kind("Keychron K3", false, None), Keyboard);
        assert_eq!(classify_device_kind("Apple Magic Trackpad", false, None), Trackpad);
        assert_eq!(classify_device_kind("Surface Pen", false, None), Pen);
        assert_eq!(classify_device_kind("Logitech Spotlight Presenter", false, None), Presenter);
        assert_eq!(classify_device_kind("Apple TV Remote", false, None), Remote);
        assert_eq!(classify_device_kind("Joy-Con (L)", true, None), JoyCon);
        assert_eq!(classify_device_kind("Xbox Wireless Controller", false, None), Gamepad);
        assert_eq!(classify_device_kind("iPhone 16 Pro", true, None), Phone);
        assert_eq!(classify_device_kind("iPad Air", true, None), Tablet);
        assert_eq!(classify_device_kind("Apple Watch Ultra", false, None), Watch);
        assert_eq!(classify_device_kind("Mi Band 8", false, None), Band);
        assert_eq!(classify_device_kind("Polar H10 Heart Rate", false, None), Health);
        assert_eq!(classify_device_kind("Logi Bolt 接收器", false, None), Receiver24G);

        // 短词整词保护：子串不得误判
        assert_eq!(classify_device_kind("Dynamic Speaker", true, None), Speaker);
        assert_eq!(classify_device_kind("Expandable Hub", false, None), Other);
        assert_eq!(classify_device_kind("OpenHub", false, None), Other);

        // BLE Appearance / Classic CoD 兜底
        assert_eq!(classify_device_kind("Custom HID", false, Some((15 << 6) | 9)), Trackpad);
        assert_eq!(classify_device_kind("Custom HID", false, Some((15 << 6) | 10)), Presenter);
        assert_eq!(classify_device_kind("Custom HID", false, Some((15 << 6) | 5)), Pen);
        assert_eq!(classify_device_kind("Audio Device", true, Some((4 << 8) | (4 << 2))), Mic);
        assert_eq!(classify_device_kind("Wearable", true, Some((7 << 8) | (1 << 2))), Watch);

        // 全 24 种标签均非空
        let all_kinds = [
            Bone,
            Earbuds,
            EarbudsStem,
            EarbudsStemTips,
            OpenEar,
            Headphones,
            HearingAid,
            Speaker,
            Mic,
            Keyboard,
            Mouse,
            Trackpad,
            Pen,
            Presenter,
            Remote,
            Gamepad,
            JoyCon,
            Phone,
            Tablet,
            Watch,
            Band,
            Health,
            Receiver24G,
            Other,
        ];
        assert_eq!(all_kinds.len(), 24);
        for kind in all_kinds {
            assert!(!kind.label().is_empty());
        }
    }

    #[test]
    fn usb_receiver_table_and_root_instance_parser_work() {
        assert_eq!(lookup_usb_receiver(0x046D, 0xC548), Some("Logi Bolt 接收器"));
        assert_eq!(
            lookup_usb_receiver(0x046D, 0xC52B),
            Some("Logitech Unifying 接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x046D, 0xC532),
            Some("Logitech Unifying 接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x046D, 0xC547),
            Some("Logitech LIGHTSPEED 接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x046D, 0xC53A),
            Some("Logitech POWERPLAY 接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x046D, 0xC52F),
            Some("Logitech Nano 接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x2717, 0x5055),
            Some("小米 2.4G 无线接收器")
        );
        assert_eq!(
            lookup_usb_receiver(0x045E, 0x07A5),
            Some("Microsoft 2.4G 接收器")
        );
        assert_eq!(lookup_usb_receiver(0x1234, 0x5678), None);

        // 跳过 MI_* 复合子接口，仅解析 USB 根实例
        assert_eq!(
            parse_usb_root_vid_pid("USB\\VID_046D&PID_C548\\6&1A2B3C4D&0&2"),
            Some((0x046D, 0xC548, "6&1A2B3C4D&0&2".into()))
        );
        assert_eq!(
            parse_usb_root_vid_pid("USB\\VID_046D&PID_C548&MI_00\\7&1A2B3C4D&0&0000"),
            None
        );

        let receivers = usb::collect_usb_receivers_from_ids(
            [
                "USB\\VID_046D&PID_C548\\6&1A2B&0&1",
                "USB\\VID_046D&PID_C548&MI_01\\7&1A2B&0&0001",
                "USB\\VID_2717&PID_5055\\5&9988&0&3",
            ],
            1700000000,
        );
        assert_eq!(receivers.len(), 2);
        assert_eq!(receivers[0].id, "usb:6&1A2B&0&1");
        assert_eq!(receivers[0].kind, BtDeviceKind::Receiver24G);
        assert!(receivers[0].is_receiver_24g && receivers[0].connected);
        assert_eq!(receivers[0].summary(), "Logi Bolt 接收器 · 已连接");
        assert_eq!(receivers[1].id, "usb:5&9988&0&3");
        assert_eq!(receivers[1].name, "小米 2.4G 无线接收器");
    }

    #[test]
    fn parse_pnp_remote_mac_handles_all_four_patterns_strictly() {
        assert_eq!(
            parse_pnp_remote_mac("BTHENUM\\DEV_AABBCCDDEEFF\\7&1234&0&BLUETOOTHDEVICE_AABBCCDDEEFF"),
            Some("AABBCCDDEEFF".into())
        );
        assert_eq!(
            parse_pnp_remote_mac("BTHLE\\DEV_112233445566\\8&5678&0&112233445566"),
            Some("112233445566".into())
        );
        assert_eq!(
            parse_pnp_remote_mac(
                "BTHLEDEVICE\\{0000180F-0000-1000-8000-00805F9B34FB}_DEV_VID&02004C_PID&2014_REV&0001_AABBCCDDEEFF\\9&1234&0&0010"
            ),
            Some("AABBCCDDEEFF".into())
        );
        assert_eq!(
            parse_pnp_remote_mac(
                "BTHENUM\\{0000111E-0000-1000-8000-00805F9B34FB}_LOCALMFG&000F\\7&12345678&0&DEADBEEF1234_C00000000"
            ),
            Some("DEADBEEF1234".into())
        );
        assert_eq!(parse_pnp_remote_mac("USB\\VID_046D&PID_C548\\5&1234&0&1"), None);
        assert_eq!(
            parse_pnp_remote_mac("BTHENUM\\DEV_000000000000\\7&1234&0&BLUETOOTHDEVICE_000000000000"),
            None
        );
    }

    #[test]
    fn dual_mode_identity_merging_and_pnp_min_battery_aggregation_work() {
        let classic = vec![pnp::DiscoveredBt {
            mac: "AABBCCDDEEFF".into(),
            winrt_id: "Bluetooth#00-aa:bb:cc:dd:ee:ff".into(),
            container_id: Some("11112222333344445555666677778888".into()),
            name: "AirPods Pro".into(),
            kind: BtDeviceKind::EarbudsStemTips,
        }];
        let ble = vec![pnp::DiscoveredBt {
            mac: "112233445566".into(),
            winrt_id: "BluetoothLE#00-11:22:33:44:55:66".into(),
            container_id: Some("11112222333344445555666677778888".into()),
            name: "LE-AirPods Pro".into(),
            kind: BtDeviceKind::Other,
        }];
        let merged = pnp::merge_bt_endpoints(classic, ble);
        assert_eq!(merged.len(), 1, "共享 ContainerId 的双模端点应合并为单条设备");
        assert_eq!(merged[0].id, "AABBCCDDEEFF");
        assert_eq!(merged[0].macs, vec!["AABBCCDDEEFF", "112233445566"]);
        assert_eq!(
            merged[0].ble_winrt_id.as_deref(),
            Some("BluetoothLE#00-11:22:33:44:55:66")
        );

        let nodes = vec![
            pnp::PnpBatteryNode {
                mac: Some("AABBCCDDEEFF".into()),
                container_id: None,
                battery: 90,
            },
            pnp::PnpBatteryNode {
                mac: Some("112233445566".into()),
                container_id: None,
                battery: 65,
            },
            pnp::PnpBatteryNode {
                mac: None,
                container_id: Some("11112222333344445555666677778888".into()),
                battery: 58,
            },
        ];
        let agg = pnp::aggregate_pnp_batteries(&merged, &nodes);
        assert_eq!(agg, vec![("AABBCCDDEEFF".into(), 58)]);
    }

    #[test]
    fn gatt_precedence_wins_when_fresh_and_yields_to_pnp_when_stale() {
        let t0 = Instant::now();
        let mut cache = ScanCache::default();
        let mut gatt = HashMap::new();
        gatt.insert(
            "AABBCC".into(),
            GattReading {
                battery: Some(72),
                charging: Some(true),
                tws: None,
                read_at: t0,
                updated_unix: 1000,
            },
        );
        // 新鲜 GATT（<= 180s）优先于 Windows PnP
        let out_fresh = cache.update_with_gatt(
            vec![mk_device("AABBCC", "MX Master", None, BtDeviceKind::Mouse)],
            t0 + Duration::from_secs(60),
            1060,
            &gatt,
            |_| Ok(vec![("AABBCC".into(), 80)]),
        );
        assert_eq!(out_fresh[0].battery, Some(72));
        assert_eq!(out_fresh[0].charging, Some(true));
        assert_eq!(out_fresh[0].source, BatterySource::Gatt);
        assert_eq!(out_fresh[0].summary(), "MX Master · 72% · 充电中");

        // 超过 180s 后 GATT 过期，退回新鲜 Windows PnP
        let out_stale = cache.update_with_gatt(
            vec![mk_device("AABBCC", "MX Master", None, BtDeviceKind::Mouse)],
            t0 + Duration::from_secs(200),
            1200,
            &gatt,
            |_| Ok(vec![("AABBCC".into(), 68)]),
        );
        assert_eq!(out_stale[0].battery, Some(68));
        assert_eq!(out_stale[0].charging, None);
        assert_eq!(out_stale[0].source, BatterySource::Windows);
    }

    #[test]
    fn fast_topology_publish_precedes_pnp_enrichment_and_generation_tolerates_brief_gaps() {
        let t0 = Instant::now();
        let mut cache = ScanCache::default();
        let empty = HashMap::new();

        // 第一阶段：刚连接设备立即可见，不必等待 PnP 扫描
        let (fast, changed) = cache.apply_topology_fast(
            vec![mk_device("AABBCC", "AirPods Pro", None, BtDeviceKind::EarbudsStemTips)],
            t0,
            1000,
            &empty,
        );
        assert!(changed);
        assert_eq!(fast.len(), 1);
        assert_eq!(fast[0].battery, None);

        // 第二阶段：静默补全 PnP 电量
        let enriched = cache.enrich_pnp_if_due(changed, t0, 1000, &empty, |_| {
            Ok(vec![("AABBCC".into(), 84)])
        });
        assert!(enriched);
        assert_eq!(cache.devices[0].battery, Some(84));

        // 短暂抖动/退避（例如 35 秒）不得递增连接代际，只有超过 90 秒的长休眠间隔才递增；
        // 且每次重启服务都必须通过全局递增计数器获取严格新鲜的初始代际，避免与旧 previous_generation 碰撞。
        let g1 = allocate_bt_generation();
        let g2 = allocate_bt_generation();
        assert!(g2 > g1, "重启蓝牙服务必须分配严格递增的新代际");
        assert_eq!(next_observation_generation(None, g1, t0), g1);
        assert_eq!(next_observation_generation(None, g2, t0), g2);
        assert_ne!(
            next_observation_generation(None, g2, t0),
            next_observation_generation(None, g1, t0)
        );
        assert_eq!(
            next_observation_generation(Some((t0, g1)), g1, t0 + Duration::from_secs(35)),
            g1
        );
        assert_eq!(
            next_observation_generation(Some((t0, g1)), g1, t0 + Duration::from_secs(91)),
            g1.wrapping_add(1)
        );

        // CM 符号链接过滤精准匹配蓝牙与 USB 接口
        let to_u16 = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert!(pnp::is_relevant_cm_symbolic_link(&to_u16(
            "\\\\?\\BTHENUM#Dev_AABBCCDDEEFF#7&1234"
        )));
        assert!(pnp::is_relevant_cm_symbolic_link(&to_u16(
            "\\\\?\\USB#VID_046D&PID_C548#6&1A2B"
        )));
        assert!(!pnp::is_relevant_cm_symbolic_link(&to_u16(
            "\\\\?\\PCI#VEN_8086&DEV_1234#3&11583659"
        )));
    }

    #[test]
    fn phone_audio_filter_and_hid_airpods_enrichment_work() {
        assert!(should_filter_phone_or_audio_endpoint(
            "iPhone 16 Pro",
            BtDeviceKind::Phone
        ));
        assert!(should_filter_phone_or_audio_endpoint(
            "Pixel Hands-Free AG Audio",
            BtDeviceKind::Other
        ));
        assert!(!should_filter_phone_or_audio_endpoint(
            "AirPods Pro",
            BtDeviceKind::EarbudsStemTips
        ));
        assert!(!should_filter_phone_or_audio_endpoint(
            "GPW Superlight 2",
            BtDeviceKind::Mouse
        ));

        let now = Instant::now();
        let mut cache = ScanCache::default();
        let spec = *lookup_usb_receiver_spec(0x25A7, 0xFA67).expect("compx spec");
        cache.usb_specs.insert("usb:INST1".into(), spec);

        let mut dongle = mk_device(
            "usb:INST1",
            spec.label,
            None,
            BtDeviceKind::Receiver24G,
        );
        dongle.is_receiver_24g = true;
        let airpods = mk_device("AP01", "AirPods Pro", None, BtDeviceKind::EarbudsStemTips);
        let empty = HashMap::new();
        let _ = cache.apply_topology_fast(vec![dongle, airpods], now, 1000, &empty);

        let mut hid_map = HashMap::new();
        hid_map.insert(
            "usb:INST1".into(),
            hid::reader::CachedHidReading {
                battery: Some(HidBatteryReading {
                    percent: 78,
                    charging: Some(true),
                }),
                product_name: Some("VXE R1 Pro Max".into()),
                read_at: now,
                updated_unix: 1001,
            },
        );
        let ap_bat = AirPodsBattery {
            left: Some(90),
            right: Some(80),
            case: Some(60),
            left_charging: false,
            right_charging: true,
            case_charging: true,
        };
        assert!(cache.apply_hid_and_airpods(now, &hid_map, Some(ap_bat), None));

        let d0 = cache.devices.iter().find(|d| d.id == "usb:INST1").unwrap();
        assert_eq!(d0.name, "VXE R1 Pro Max");
        assert_eq!(d0.battery, Some(78));
        assert_eq!(d0.charging, Some(true));
        assert_eq!(d0.source, BatterySource::Hid24G);
        assert_eq!(d0.summary(), "VXE R1 Pro Max · 78% · 充电中");

        let d1 = cache.devices.iter().find(|d| d.id == "AP01").unwrap();
        assert_eq!(d1.battery, Some(80));
        assert_eq!(d1.charging, Some(true));
        assert_eq!(d1.source, BatterySource::AirPodsBle);
        assert_eq!(
            d1.airpods_detail.as_deref(),
            Some("左 90% · 右 80%⚡ · 盒 60%⚡")
        );
        assert_eq!(d1.summary(), "AirPods Pro · 左 90% · 右 80%⚡ · 盒 60%⚡");
        assert_eq!(d1.tws_battery, Some(ap_bat));
    }

    #[test]
    fn fast_pair_attaches_split_tws_battery_to_open_ear_earbuds() {
        let now = Instant::now();
        let mut cache = ScanCache::default();
        let bose = mk_device(
            "35F93DFF113C",
            "Bose Open Earbuds Ultra",
            Some(60),
            BtDeviceKind::OpenEar,
        );
        let empty = HashMap::new();
        let _ = cache.apply_topology_fast(vec![bose], now, 1000, &empty);
        let fp = TwsBattery {
            left: Some(85),
            right: Some(75),
            case: Some(60),
            left_charging: false,
            right_charging: false,
            case_charging: true,
        };
        assert!(cache.apply_hid_and_airpods(now, &HashMap::new(), None, Some(fp)));
        let dev = &cache.devices[0];
        assert_eq!(dev.tws_battery, Some(fp));
        assert_eq!(dev.airpods_detail.as_deref(), Some("左 85% · 右 75% · 盒 60%⚡"));
    }

    #[test]
    fn fast_pair_rejects_hfp_crosstalk_and_clears_stale_tws_battery_on_expiry() {
        let t0 = Instant::now();
        let mut cache = ScanCache::default();
        let empty = HashMap::new();
        let bose = mk_device(
            "35F93DFF113C",
            "Bose Open Earbuds Ultra",
            None,
            BtDeviceKind::OpenEar,
        );
        // 1. Windows HFP 上报真实整机电量 80%
        let out = cache.update_with_gatt(vec![bose], t0, 1000, &empty, |_| {
            Ok(vec![("35F93DFF113C".into(), 80)])
        });
        assert_eq!(out[0].battery, Some(80));
        assert_eq!(out[0].source, BatterySource::Windows);

        // 2. 附近他人 Fast Pair 串台帧（左耳未知，右耳 66%，仓 50%，与 HFP 80% 偏差 14% > 12%）必须被拒收
        let crosstalk_fp = TwsBattery {
            left: None,
            right: Some(66),
            case: Some(50),
            ..Default::default()
        };
        assert!(!cache.apply_hid_and_airpods(t0, &HashMap::new(), None, Some(crosstalk_fp)));
        assert_eq!(cache.devices[0].tws_battery, None);
        assert_eq!(cache.devices[0].airpods_detail, None);

        // 3. 与 HFP 一致的自有 Fast Pair 帧（左 80%、右 78%、仓 50%）正常关联
        let genuine_fp = TwsBattery {
            left: Some(80),
            right: Some(78),
            case: Some(50),
            ..Default::default()
        };
        assert!(cache.apply_hid_and_airpods(t0, &HashMap::new(), None, Some(genuine_fp)));
        assert_eq!(cache.devices[0].tws_battery, Some(genuine_fp));
        assert_eq!(
            cache.devices[0].airpods_detail.as_deref(),
            Some("左 80% · 右 78% · 盒 50%")
        );

        // 4. 超过 180 秒未收到新帧（fast_pair == None）时，必须自动清空过期分耳缓存并保留 HFP 整机电量
        assert!(cache.apply_hid_and_airpods(
            t0 + Duration::from_secs(200),
            &HashMap::new(),
            None,
            None
        ));
        assert_eq!(cache.devices[0].tws_battery, None);
        assert_eq!(cache.devices[0].airpods_detail, None);
        assert_eq!(cache.devices[0].battery, Some(80));
        assert_eq!(cache.devices[0].source, BatterySource::Windows);
    }

    #[cfg(windows)]
    #[test]
    fn try_start_returns_none_when_bluetooth_lane_is_busy() {
        let _lease = BLUETOOTH.acquire().expect("bluetooth lane should be free");
        assert!(BluetoothCareService::try_start(|| {}).is_none());
    }
}
