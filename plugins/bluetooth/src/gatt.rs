//! BLE GATT 电池服务（BAS 1.0 `0x2A19` + BAS 1.1 `0x2BED`）解析与独立非阻塞轮询线程（`pawkit-bt-gatt`）。

use std::time::{Duration, Instant};

#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::sync::{mpsc, Arc, Mutex};

/// GATT 电量/充电读数在 180 秒内视为新鲜，优先于 Windows PnP 读数。
pub const GATT_FRESH_SECS: u64 = 180;

/// 单次 BLE GATT 电池服务读数快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GattReading {
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    pub read_at: Instant,
    pub updated_unix: i64,
}

impl GattReading {
    pub fn is_fresh(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.read_at) <= Duration::from_secs(GATT_FRESH_SECS)
    }
}

/// 解析 BLE GATT Battery Level Status (`0x2BED`, BAS 1.1) 特征值。
///
/// 布局：
/// - `bytes[0]`: Flags（bit0 = Identifier Present [2B], bit1 = Battery Level Present [1B]）
/// - `bytes[1..3]`: 16-bit LE Power State，充电位 `(power >> 5) & 3`：`1 => Some(true)`, `2 | 3 => Some(false)`
/// - 可选 Identifier (2B)
/// - 可选 Battery Level (1B, `0..=100`)
pub fn parse_bas_status_2bed(bytes: &[u8]) -> (Option<u8>, Option<bool>) {
    if bytes.len() < 3 {
        return (None, None);
    }
    let flags = bytes[0];
    let power = u16::from_le_bytes([bytes[1], bytes[2]]);
    let charging = match (power >> 5) & 0x03 {
        1 => Some(true),
        2 | 3 => Some(false),
        _ => None,
    };
    let mut idx = 3usize;
    if (flags & 0x01) != 0 {
        idx += 2;
    }
    let level = if (flags & 0x02) != 0 {
        bytes.get(idx).copied().filter(|&b| b <= 100)
    } else {
        None
    };
    (level, charging)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn merge_charging_states(current: Option<bool>, next: Option<bool>) -> Option<bool> {
    match (current, next) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), _) | (_, Some(false)) => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GattTarget {
    pub device_id: String,
    pub ble_winrt_id: String,
}

#[cfg(windows)]
enum GattControl {
    Wake,
    Stop,
}

#[cfg(windows)]
pub(crate) struct GattWorker {
    targets: Arc<Mutex<Vec<GattTarget>>>,
    readings: Arc<Mutex<HashMap<String, GattReading>>>,
    ctrl: mpsc::Sender<GattControl>,
}

#[cfg(windows)]
impl GattWorker {
    pub fn spawn(on_reading: impl Fn() + Send + 'static) -> Self {
        let targets: Arc<Mutex<Vec<GattTarget>>> = Arc::new(Mutex::new(Vec::new()));
        let readings: Arc<Mutex<HashMap<String, GattReading>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (ctrl_tx, ctrl_rx) = mpsc::channel::<GattControl>();

        let targets_bg = targets.clone();
        let readings_bg = readings.clone();
        let _ = std::thread::Builder::new()
            .name("pawkit-bt-gatt".into())
            .spawn(move || {
                let Ok(_apartment) = pawkit_core::runtime::Mta::enter() else {
                    return;
                };
                let mut next_attempt: HashMap<String, Instant> = HashMap::new();
                loop {
                    if !pawkit_core::runtime::GUARD.tripped() {
                        let snapshot = targets_bg
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let active_ids: Vec<&str> =
                            snapshot.iter().map(|t| t.device_id.as_str()).collect();
                        next_attempt.retain(|id, _| active_ids.contains(&id.as_str()));
                        if let Ok(mut map) = readings_bg.lock() {
                            map.retain(|id, _| active_ids.contains(&id.as_str()));
                        }

                        let mut any_updated = false;
                        for target in &snapshot {
                            // 每次慢速 BLE I/O 前都响应退出信号，避免退出卡顿
                            match ctrl_rx.try_recv() {
                                Ok(GattControl::Stop)
                                | Err(mpsc::TryRecvError::Disconnected) => return,
                                Ok(GattControl::Wake) | Err(mpsc::TryRecvError::Empty) => {}
                            }
                            let now = Instant::now();
                            if next_attempt
                                .get(&target.device_id)
                                .is_some_and(|&due| now < due)
                            {
                                continue;
                            }
                            if let Some((battery, charging)) =
                                read_ble_gatt_battery(&target.ble_winrt_id)
                            {
                                let read_at = Instant::now();
                                let reading = GattReading {
                                    battery,
                                    charging,
                                    read_at,
                                    updated_unix: crate::unix_now(),
                                };
                                next_attempt.insert(
                                    target.device_id.clone(),
                                    read_at + Duration::from_secs(60),
                                );
                                if let Ok(mut map) = readings_bg.lock() {
                                    let changed = map.get(&target.device_id).is_none_or(|old| {
                                        old.battery != reading.battery
                                            || old.charging != reading.charging
                                    });
                                    map.insert(target.device_id.clone(), reading);
                                    if changed {
                                        any_updated = true;
                                    }
                                }
                            } else {
                                // 不支持 BAS 或暂时不可达的 BLE 设备退避 90 秒
                                next_attempt.insert(
                                    target.device_id.clone(),
                                    Instant::now() + Duration::from_secs(90),
                                );
                            }
                        }
                        if any_updated {
                            on_reading();
                        }
                    }

                    match ctrl_rx.recv_timeout(Duration::from_secs(15)) {
                        Ok(GattControl::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break;
                        }
                        Ok(GattControl::Wake) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            });

        Self {
            targets,
            readings,
            ctrl: ctrl_tx,
        }
    }

    pub fn sync_targets(&self, next: Vec<GattTarget>) {
        let mut changed = false;
        if let Ok(mut guard) = self.targets.lock() {
            if *guard != next {
                *guard = next;
                changed = true;
            }
        }
        if changed {
            let _ = self.ctrl.send(GattControl::Wake);
        }
    }

    pub fn snapshot_readings(&self) -> HashMap<String, GattReading> {
        self.readings
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

#[cfg(windows)]
impl Drop for GattWorker {
    fn drop(&mut self) {
        let _ = self.ctrl.send(GattControl::Stop);
    }
}

#[cfg(windows)]
fn read_ble_gatt_battery(winrt_id: &str) -> Option<(Option<u8>, Option<bool>)> {
    use windows::core::{GUID, HSTRING};
    use windows::Devices::Bluetooth::GenericAttributeProfile::GattCommunicationStatus;
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
    use windows::Storage::Streams::{DataReader, IBuffer};

    const UUID_BAS: GUID = GUID::from_u128(0x0000180f_0000_1000_8000_00805f9b34fb);
    const UUID_BATTERY_LEVEL: GUID = GUID::from_u128(0x00002a19_0000_1000_8000_00805f9b34fb);
    const UUID_BATTERY_LEVEL_STATUS: GUID =
        GUID::from_u128(0x00002bed_0000_1000_8000_00805f9b34fb);

    fn read_buffer_bytes(buf: &IBuffer) -> Option<Vec<u8>> {
        let reader = DataReader::FromBuffer(buf).ok()?;
        let len = reader.UnconsumedBufferLength().ok()? as usize;
        let out = if len == 0 {
            Vec::new()
        } else {
            let mut bytes = vec![0u8; len];
            if reader.ReadBytes(&mut bytes).is_err() {
                let _ = reader.Close();
                return None;
            }
            bytes
        };
        let _ = reader.Close();
        Some(out)
    }

    let id = HSTRING::from(winrt_id);
    let op = BluetoothLEDevice::FromIdAsync(&id).ok()?;
    let dev = pawkit_core::runtime::wait_winrt_op_bounded(&op, 1500)?;

    let mut min_battery: Option<u8> = None;
    let mut charging: Option<bool> = None;

    let svc_result = dev
        .GetGattServicesForUuidWithCacheModeAsync(UUID_BAS, BluetoothCacheMode::Cached)
        .ok()
        .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 1500))
        .filter(|r| {
            r.Status() == Ok(GattCommunicationStatus::Success)
                && r.Services().is_ok_and(|s| s.Size().unwrap_or(0) > 0)
        })
        .or_else(|| {
            dev.GetGattServicesForUuidWithCacheModeAsync(UUID_BAS, BluetoothCacheMode::Uncached)
                .ok()
                .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 1500))
        });

    if let Some(svc_res) = svc_result {
        if svc_res.Status() == Ok(GattCommunicationStatus::Success) {
            if let Ok(services) = svc_res.Services() {
                let svc_count = services.Size().unwrap_or(0);
                for idx in 0..svc_count {
                    let Ok(svc) = services.GetAt(idx) else {
                        continue;
                    };

                    // 1) BAS 1.0 Battery Level (0x2A19)
                    if let Some(ch_res) = svc
                        .GetCharacteristicsForUuidWithCacheModeAsync(
                            UUID_BATTERY_LEVEL,
                            BluetoothCacheMode::Cached,
                        )
                        .ok()
                        .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 1000))
                    {
                        if ch_res.Status() == Ok(GattCommunicationStatus::Success) {
                            if let Ok(chars) = ch_res.Characteristics() {
                                for c_idx in 0..chars.Size().unwrap_or(0) {
                                    let Ok(ch) = chars.GetAt(c_idx) else {
                                        continue;
                                    };
                                    if let Some(val_res) = ch
                                        .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
                                        .ok()
                                        .and_then(|op| {
                                            pawkit_core::runtime::wait_winrt_op_bounded(&op, 1500)
                                        })
                                    {
                                        if val_res.Status() == Ok(GattCommunicationStatus::Success)
                                        {
                                            if let Some(bytes) = val_res
                                                .Value()
                                                .ok()
                                                .and_then(|buf| read_buffer_bytes(&buf))
                                            {
                                                if let Some(&lvl) =
                                                    bytes.first().filter(|&&b| b <= 100)
                                                {
                                                    min_battery = Some(
                                                        min_battery.map_or(lvl, |m| m.min(lvl)),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 2) BAS 1.1 Battery Level Status (0x2BED)
                    if let Some(ch_res) = svc
                        .GetCharacteristicsForUuidWithCacheModeAsync(
                            UUID_BATTERY_LEVEL_STATUS,
                            BluetoothCacheMode::Cached,
                        )
                        .ok()
                        .and_then(|op| pawkit_core::runtime::wait_winrt_op_bounded(&op, 1000))
                    {
                        if ch_res.Status() == Ok(GattCommunicationStatus::Success) {
                            if let Ok(chars) = ch_res.Characteristics() {
                                for c_idx in 0..chars.Size().unwrap_or(0) {
                                    let Ok(ch) = chars.GetAt(c_idx) else {
                                        continue;
                                    };
                                    if let Some(val_res) = ch
                                        .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
                                        .ok()
                                        .and_then(|op| {
                                            pawkit_core::runtime::wait_winrt_op_bounded(&op, 1500)
                                        })
                                    {
                                        if val_res.Status() == Ok(GattCommunicationStatus::Success)
                                        {
                                            if let Some(bytes) = val_res
                                                .Value()
                                                .ok()
                                                .and_then(|buf| read_buffer_bytes(&buf))
                                            {
                                                let (lvl_opt, chg_opt) =
                                                    parse_bas_status_2bed(&bytes);
                                                if let Some(lvl) = lvl_opt {
                                                    min_battery = Some(
                                                        min_battery.map_or(lvl, |m| m.min(lvl)),
                                                    );
                                                }
                                                charging =
                                                    merge_charging_states(charging, chg_opt);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let _ = svc.Close();
                }
            }
        }
    }

    let _ = dev.Close();
    if min_battery.is_some() || charging.is_some() {
        Some((min_battery, charging))
    } else {
        None
    }
}
