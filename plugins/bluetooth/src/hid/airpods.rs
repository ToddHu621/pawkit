//! TWS 真无线耳机分耳/充电仓被动 BLE 广播解析：
//! - 支持 Apple Continuity Proximity Pairing（厂商 ID `0x004C`，类型 `0x07`，覆盖 AirPods / Beats）；
//! - 支持 Google Fast Pair Service Data（16-bit UUID `0xFE2C`，`0x33`/`0x34` 电池块，覆盖 Bose / Sony / Pixel / JBL / Nothing / OnePlus 等支持 Fast Pair 的 TWS 耳机）；
//! - 仅在检测到已连接真无线耳机时按需启动被动 BLE 监听（无耳机时 0 后台扫描）。

use std::time::Instant;

pub const APPLE_COMPANY_ID: u16 = 0x004C;
pub const GOOGLE_FAST_PAIR_UUID16_LE: [u8; 2] = [0x2C, 0xFE];
/// 被动 BLE 广播超时时长（超过 180 秒未收到新帧即视为过期并清空分耳缓存）。
pub const BLE_ADV_TTL_SECS: u64 = 180;
/// Apple AirPods 被动广播近场 RSSI 门槛（过滤远处办公室其他设备串台）。
pub const AIRPODS_MIN_RSSI_DBM: i16 = -65;
/// Google Fast Pair 被动广播近场 RSSI 门槛（更严格，减少周围他人耳机开盖串台）。
pub const FAST_PAIR_MIN_RSSI_DBM: i16 = -58;
/// 当 Windows HFP 已有整机电量时，Fast Pair 任一耳机读数与 HFP 允许的最大偏差（兼容 10% 步进取整与短暂同步延迟）。
pub const FAST_PAIR_HFP_MAX_DELTA: u8 = 12;

const PROXIMITY_LOCK_SECS: u64 = 15;
const PROXIMITY_RSSI_MARGIN_DBM: i16 = 8;

/// 校验被动采集到的 Google Fast Pair 分耳电量是否与 Windows HFP 整机电量一致。
///
/// - 若蓝牙耳机正通过 HFP 活跃连接，至少应包含一只耳机（左/右）的有效读数，纯充电仓广播无法归属；
/// - 至少有一只已上报耳机的电量与 HFP 读数偏差 `<= FAST_PAIR_HFP_MAX_DELTA`（12%），避免把附近他人耳机电量串到当前耳机。
pub fn fast_pair_consistent_with_hfp(hfp_pct: u8, fp: TwsBattery) -> bool {
    let buds = [fp.left, fp.right];
    if buds.iter().all(Option::is_none) {
        return false;
    }
    buds.into_iter()
        .flatten()
        .any(|bud| bud.abs_diff(hfp_pct) <= FAST_PAIR_HFP_MAX_DELTA)
}

#[derive(Clone, Copy, Debug)]
struct BleProximitySample<T: Copy> {
    value: T,
    rssi: i16,
    bt_addr: u64,
    seen_at: Instant,
}

/// 带近场 RSSI 门槛、强信号优先防串台与 TTL 过期清理的被动 BLE 缓存槽。
#[derive(Clone, Copy, Debug)]
pub(crate) struct BleProximitySlot<T: Copy + PartialEq> {
    min_rssi: i16,
    ttl_secs: u64,
    sample: Option<BleProximitySample<T>>,
}

impl<T: Copy + PartialEq> BleProximitySlot<T> {
    pub fn new(min_rssi: i16) -> Self {
        Self {
            min_rssi,
            ttl_secs: BLE_ADV_TTL_SECS,
            sample: None,
        }
    }

    pub fn clear(&mut self) {
        self.sample = None;
    }

    /// 记录一帧新广播；返回 `true` 表示读数有效且相较上次缓存发生变化。
    pub fn record(&mut self, value: T, rssi: i16, bt_addr: u64, now: Instant) -> bool {
        if rssi < self.min_rssi || rssi > 20 {
            return false;
        }
        if let Some(prev) = self.sample {
            let age = now.saturating_duration_since(prev.seen_at).as_secs();
            if age <= PROXIMITY_LOCK_SECS
                && prev.bt_addr != bt_addr
                && prev.rssi > rssi.saturating_add(PROXIMITY_RSSI_MARGIN_DBM)
            {
                return false;
            }
            let changed = prev.value != value;
            self.sample = Some(BleProximitySample {
                value,
                rssi,
                bt_addr,
                seen_at: now,
            });
            return changed;
        }
        self.sample = Some(BleProximitySample {
            value,
            rssi,
            bt_addr,
            seen_at: now,
        });
        true
    }

    pub fn fresh(&self, now: Instant) -> Option<T> {
        let s = self.sample?;
        (now.saturating_duration_since(s.seen_at).as_secs() <= self.ttl_secs).then_some(s.value)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AirPodsBattery {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
    pub left_charging: bool,
    pub right_charging: bool,
    pub case_charging: bool,
}

/// 通用真无线耳机分耳/充电仓电量结构（与 `AirPodsBattery` 同源兼容）。
pub type TwsBattery = AirPodsBattery;

impl AirPodsBattery {
    pub fn has_any(&self) -> bool {
        self.left.is_some() || self.right.is_some() || self.case.is_some()
    }

    /// 用于蓝牙卡片/胶囊主环的综合最低有效耳机电量（若双耳均在盒外取最低，若单耳取单耳，最后回退充电盒）。
    pub fn primary_percent(&self) -> Option<u8> {
        match (self.left, self.right) {
            (Some(l), Some(r)) => Some(l.min(r)),
            (Some(l), None) => Some(l),
            (None, Some(r)) => Some(r),
            (None, None) => self.case,
        }
    }

    pub fn any_bud_charging(&self) -> Option<bool> {
        if self.left.is_none() && self.right.is_none() {
            return self.case.map(|_| self.case_charging);
        }
        Some(self.left_charging || self.right_charging)
    }

    /// 紧凑分耳展示文案（如 `"左 90% · 右 80% · 盒 60%"`）。
    pub fn detail_label(&self) -> String {
        let mut parts = Vec::with_capacity(3);
        if let Some(l) = self.left {
            parts.push(if self.left_charging {
                format!("左 {l}%⚡")
            } else {
                format!("左 {l}%")
            });
        }
        if let Some(r) = self.right {
            parts.push(if self.right_charging {
                format!("右 {r}%⚡")
            } else {
                format!("右 {r}%")
            });
        }
        if let Some(c) = self.case {
            parts.push(if self.case_charging {
                format!("盒 {c}%⚡")
            } else {
                format!("盒 {c}%")
            });
        }
        parts.join(" · ")
    }
}

/// 解析 Apple Continuity Proximity Pairing（`data[0] == 0x07`, `data[1] >= 0x19`）广播中的 AirPods / Beats 电量。
pub fn parse_apple_continuity_airpods(data: &[u8]) -> Option<AirPodsBattery> {
    if data.len() < 16 || data[0] != 0x07 || data[1] < 0x19 {
        return None;
    }
    // 校验常见 AirPods / Beats TWS 型号标识
    let model = u16::from_be_bytes([data[3], data[4]]);
    let known_airpods = matches!(
        model,
        0x0220
            | 0x0F20
            | 0x1320
            | 0x1920
            | 0x0E20
            | 0x1420
            | 0x2420
            | 0x0A20
            | 0x1B20
            | 0x1F20
            | 0x0B20 // Powerbeats Pro
            | 0x1120 // Beats Studio Buds
            | 0x1220 // Beats Fit Pro
            | 0x1620 // Beats Studio Buds+
    );
    if !known_airpods {
        return None;
    }
    let status_flags = data[5];
    let flipped = (status_flags & 0x20) == 0;
    let buds_byte = data[6];
    let case_chg_byte = data[7];

    let decode_nibble = |n: u8| -> Option<u8> {
        if n <= 10 {
            Some((n * 10).min(100))
        } else {
            None
        }
    };

    let hi_bud = decode_nibble((buds_byte >> 4) & 0x0F);
    let lo_bud = decode_nibble(buds_byte & 0x0F);
    let case = decode_nibble(case_chg_byte & 0x0F);
    let chg_flags = (case_chg_byte >> 4) & 0x0F;

    let (left, right, left_charging, right_charging) = if flipped {
        (
            hi_bud,
            lo_bud,
            (chg_flags & 0x02) != 0,
            (chg_flags & 0x01) != 0,
        )
    } else {
        (
            lo_bud,
            hi_bud,
            (chg_flags & 0x01) != 0,
            (chg_flags & 0x02) != 0,
        )
    };
    let case_charging = (chg_flags & 0x04) != 0;

    if left.is_none() && right.is_none() && case.is_none() {
        return None;
    }
    Some(AirPodsBattery {
        left,
        right,
        case,
        left_charging,
        right_charging,
        case_charging,
    })
}

/// 解析 Google Fast Pair Service Data（`0xFE2C` 去除 2 字节 UUID 后的负载）中的左耳/右耳/充电仓电量。
///
/// 严格按 GFPS Account Data 规范校验：
/// - `data[0] == 0x00`（版本 `0`，Flags 保留位均为 `0`）；
/// - 后续全部为合法 LTV 字段 `(len << 4) | type`，`type` 须落在规范集合 `0x00..=0x06` 且必须精确消耗完整负载（无截断或尾部脏字节）；
/// - `type == 0x03`（Show UI）或 `0x04`（Hide UI），且 `len == 3`：依次为 `[left, right, case]`；
/// - 每字节 bit7 为充电标志，bits 0..6 仅允许 `0..=100` 或显式未知哨兵 `0x7F`（`101..=126` 属于非法值，直接拒收整帧以防非电量广播误解析）。
pub fn parse_google_fast_pair_battery(payload: &[u8]) -> Option<TwsBattery> {
    if payload.len() < 5 || payload[0] != 0x00 {
        return None;
    }
    let decode_battery_byte = |b: u8| -> Result<(Option<u8>, bool), ()> {
        let charging = (b & 0x80) != 0;
        let level = b & 0x7F;
        if level == 0x7F {
            Ok((None, false))
        } else if level <= 100 {
            Ok((Some(level), charging))
        } else {
            Err(())
        }
    };

    let mut idx = 1usize;
    let mut battery: Option<TwsBattery> = None;
    while idx < payload.len() {
        let hdr = payload[idx];
        idx += 1;
        let field_len = ((hdr >> 4) & 0x0F) as usize;
        let field_type = hdr & 0x0F;
        // 仅允许规范 GFPS Account Data TLV 类型（0x00..=0x06），且不得越界
        if field_type > 0x06 || idx + field_len > payload.len() {
            return None;
        }
        if matches!(field_type, 0x03 | 0x04) {
            if field_len == 3 {
                let (left, left_charging) = decode_battery_byte(payload[idx]).ok()?;
                let (right, right_charging) = decode_battery_byte(payload[idx + 1]).ok()?;
                let (case, case_charging) = decode_battery_byte(payload[idx + 2]).ok()?;
                let parsed = TwsBattery {
                    left,
                    right,
                    case,
                    left_charging,
                    right_charging,
                    case_charging,
                };
                if battery.is_some() {
                    return None;
                }
                battery = Some(parsed);
            } else if field_len == 1 {
                // 单体设备电池块：校验合法性但不映射为 TWS 分耳
                let _ = decode_battery_byte(payload[idx]).ok()?;
            } else {
                return None;
            }
        }
        idx += field_len;
    }
    if idx != payload.len() {
        return None;
    }
    battery.filter(TwsBattery::has_any)
}

pub fn is_airpods_device_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.contains("airpods") || low.contains("powerbeats") || low.contains("beats ")
}

#[cfg(windows)]
pub(crate) struct AirPodsBleWatcher {
    latest_apple: std::sync::Arc<std::sync::Mutex<BleProximitySlot<AirPodsBattery>>>,
    latest_fast_pair: std::sync::Arc<std::sync::Mutex<BleProximitySlot<TwsBattery>>>,
    watcher: Option<windows::Devices::Bluetooth::Advertisement::BluetoothLEAdvertisementWatcher>,
}

#[cfg(windows)]
impl AirPodsBleWatcher {
    pub fn new() -> Self {
        Self {
            latest_apple: std::sync::Arc::new(std::sync::Mutex::new(BleProximitySlot::new(
                AIRPODS_MIN_RSSI_DBM,
            ))),
            latest_fast_pair: std::sync::Arc::new(std::sync::Mutex::new(BleProximitySlot::new(
                FAST_PAIR_MIN_RSSI_DBM,
            ))),
            watcher: None,
        }
    }

    /// 仅在存在已连接真无线耳机时启动被动 BLE 监听；无耳机时立即停止，保证 0 后台扫描开销。
    pub fn sync_active(&mut self, active: bool, on_reading: impl Fn() + Send + Sync + 'static) {
        if !active {
            if let Some(w) = self.watcher.take() {
                let _ = w.Stop();
            }
            if let Ok(mut g) = self.latest_apple.lock() {
                g.clear();
            }
            if let Ok(mut g) = self.latest_fast_pair.lock() {
                g.clear();
            }
            return;
        }
        if self.watcher.is_some() {
            return;
        }
        use windows::Devices::Bluetooth::Advertisement::{
            BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
            BluetoothLEScanningMode,
        };
        use windows::Foundation::TypedEventHandler;
        use windows::Storage::Streams::DataReader;

        let Ok(watcher) = BluetoothLEAdvertisementWatcher::new() else {
            return;
        };
        let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Passive);
        let latest_apple = std::sync::Arc::clone(&self.latest_apple);
        let latest_fp = std::sync::Arc::clone(&self.latest_fast_pair);
        let _ = watcher.Received(&TypedEventHandler::<
            BluetoothLEAdvertisementWatcher,
            BluetoothLEAdvertisementReceivedEventArgs,
        >::new(move |_, args_opt| {
            let Some(args) = args_opt else {
                return Ok(());
            };
            let Ok(adv) = args.Advertisement() else {
                return Ok(());
            };
            let rssi = args.RawSignalStrengthInDBm().unwrap_or(i16::MIN);
            let bt_addr = args.BluetoothAddress().unwrap_or(0);
            let now = Instant::now();
            let mut changed = false;

            // 1) Apple Continuity Manufacturer Data (0x004C)
            if rssi >= AIRPODS_MIN_RSSI_DBM {
                if let Ok(mfrs) = adv.ManufacturerData() {
                    let len = mfrs.Size().unwrap_or(0);
                    for i in 0..len {
                        let Ok(item) = mfrs.GetAt(i) else { continue };
                        if item.CompanyId().ok() != Some(APPLE_COMPANY_ID) {
                            continue;
                        }
                        let Ok(buf) = item.Data() else { continue };
                        let Ok(blen) = buf.Length() else { continue };
                        if !(16..=64).contains(&blen) {
                            continue;
                        }
                        let Ok(reader) = DataReader::FromBuffer(&buf) else {
                            continue;
                        };
                        let mut raw = vec![0u8; blen as usize];
                        if reader.ReadBytes(&mut raw).is_err() {
                            continue;
                        }
                        if let Some(parsed) = parse_apple_continuity_airpods(&raw) {
                            if let Ok(mut g) = latest_apple.lock() {
                                if g.record(parsed, rssi, bt_addr, now) {
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }

            // 2) Google Fast Pair Service Data (DataType 0x16, 16-bit UUID 0xFE2C LE=[0x2C, 0xFE])
            if rssi >= FAST_PAIR_MIN_RSSI_DBM {
                if let Ok(sections) = adv.DataSections() {
                    let len = sections.Size().unwrap_or(0);
                    for i in 0..len {
                        let Ok(sec) = sections.GetAt(i) else { continue };
                        if sec.DataType().ok() != Some(0x16) {
                            continue;
                        }
                        let Ok(buf) = sec.Data() else { continue };
                        let Ok(blen) = buf.Length() else { continue };
                        if !(7..=64).contains(&blen) {
                            continue;
                        }
                        let Ok(reader) = DataReader::FromBuffer(&buf) else {
                            continue;
                        };
                        let mut raw = vec![0u8; blen as usize];
                        if reader.ReadBytes(&mut raw).is_err() {
                            continue;
                        }
                        if raw.len() >= 7 && raw[0..2] == GOOGLE_FAST_PAIR_UUID16_LE {
                            if let Some(parsed) = parse_google_fast_pair_battery(&raw[2..]) {
                                if let Ok(mut g) = latest_fp.lock() {
                                    if g.record(parsed, rssi, bt_addr, now) {
                                        changed = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if changed {
                on_reading();
            }
            Ok(())
        }));
        if watcher.Start().is_ok() {
            self.watcher = Some(watcher);
        }
    }

    pub fn latest_fresh(&self, now: Instant) -> Option<AirPodsBattery> {
        self.latest_apple.lock().ok()?.fresh(now)
    }

    pub fn latest_fast_pair_fresh(&self, now: Instant) -> Option<TwsBattery> {
        self.latest_fast_pair.lock().ok()?.fresh(now)
    }
}

#[cfg(windows)]
impl Drop for AirPodsBleWatcher {
    fn drop(&mut self) {
        if let Some(w) = self.watcher.take() {
            let _ = w.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_continuity_airpods_parses_left_right_case_and_charging() {
        // AirPods Pro 2 (0x1420), flipped bit clear => hi=left(90%), lo=right(80%), case=60%, right charging(0x01) + case charging(0x04)
        let mut raw = [0u8; 27];
        raw[0] = 0x07;
        raw[1] = 0x19;
        raw[3] = 0x14;
        raw[4] = 0x20;
        raw[5] = 0x00; // flipped == true
        raw[6] = 0x98; // left=9 (90%), right=8 (80%)
        raw[7] = 0x56; // chg=0x05 (right+case charging), case=6 (60%)

        let parsed = parse_apple_continuity_airpods(&raw).expect("valid airpods");
        assert_eq!(parsed.left, Some(90));
        assert_eq!(parsed.right, Some(80));
        assert_eq!(parsed.case, Some(60));
        assert!(!parsed.left_charging);
        assert!(parsed.right_charging);
        assert!(parsed.case_charging);
        assert_eq!(parsed.primary_percent(), Some(80));
        assert_eq!(parsed.detail_label(), "左 90% · 右 80%⚡ · 盒 60%⚡");

        // Unknown Apple continuity model rejected
        raw[3] = 0xFF;
        assert_eq!(parse_apple_continuity_airpods(&raw), None);
    }

    #[test]
    fn google_fast_pair_parses_left_right_case_and_unknown_sentinel() {
        // Flags=0x00, AccountKeyFilter (len=4, type=0 => 0x40, 4 bytes), Salt (len=2, type=1 => 0x21, 2 bytes),
        // Battery ShowUI (len=3, type=3 => 0x33): L=85% not charging (0x55), R=70% charging (0x80|70=0xC6), Case=unknown (0x7F)
        let payload = [
            0x00, 0x40, 0xAA, 0xBB, 0xCC, 0xDD, 0x21, 0x12, 0x34, 0x33, 85, 0x80 | 70, 0x7F,
        ];
        let parsed = parse_google_fast_pair_battery(&payload).expect("valid fast pair battery");
        assert_eq!(parsed.left, Some(85));
        assert_eq!(parsed.right, Some(70));
        assert_eq!(parsed.case, None);
        assert!(!parsed.left_charging);
        assert!(parsed.right_charging);
        assert!(!parsed.case_charging);
        assert_eq!(parsed.primary_percent(), Some(70));
        assert_eq!(parsed.detail_label(), "左 85% · 右 70%⚡");

        // Hide-UI (0x34) with all three parts present
        let hide_ui = [0x00, 0x34, 100, 95, 0x80 | 50];
        let p2 = parse_google_fast_pair_battery(&hide_ui).expect("hide-ui battery");
        assert_eq!(p2.left, Some(100));
        assert_eq!(p2.right, Some(95));
        assert_eq!(p2.case, Some(50));
        assert!(p2.case_charging);

        // Truncated or model-id frame rejected
        assert_eq!(parse_google_fast_pair_battery(&[0x12, 0x34, 0x56]), None);
        assert_eq!(parse_google_fast_pair_battery(&[0x00, 0x33, 0x7F, 0x7F, 0x7F]), None);

        // Strict GFPS checks: non-zero flags, invalid battery byte (101..=126), unknown TLV type, trailing garbage
        assert_eq!(parse_google_fast_pair_battery(&[0x01, 0x33, 80, 80, 50]), None);
        assert_eq!(parse_google_fast_pair_battery(&[0x00, 0x33, 110, 66, 50]), None);
        assert_eq!(parse_google_fast_pair_battery(&[0x00, 0x33, 0x80 | 120, 66, 50]), None);
        assert_eq!(parse_google_fast_pair_battery(&[0x00, 0x19, 0xAA, 0x33, 80, 80, 50]), None);
        assert_eq!(parse_google_fast_pair_battery(&[0x00, 0x33, 80, 80, 50, 0xFF]), None);
    }

    #[test]
    fn proximity_slot_filters_far_crosstalk_and_expires_after_ttl() {
        use std::time::Duration;
        let t0 = Instant::now();
        let mut slot = BleProximitySlot::<TwsBattery>::new(FAST_PAIR_MIN_RSSI_DBM);
        let own = TwsBattery {
            left: Some(80),
            right: Some(80),
            case: Some(60),
            ..Default::default()
        };
        let neighbor = TwsBattery {
            left: None,
            right: Some(66),
            case: Some(50),
            ..Default::default()
        };
        // 远距离邻居（-70 dBm < -58 dBm）直接丢弃
        assert!(!slot.record(neighbor, -70, 0xAAAA, t0));
        assert_eq!(slot.fresh(t0), None);

        // 近场自有设备（-40 dBm）接受
        assert!(slot.record(own, -40, 0x1111, t0));
        assert_eq!(slot.fresh(t0), Some(own));

        // 15 秒内另一台较远设备（-55 dBm，比 -40 dBm 弱 15 dB）不得覆盖近场设备
        assert!(!slot.record(neighbor, -55, 0x2222, t0 + Duration::from_secs(5)));
        assert_eq!(slot.fresh(t0 + Duration::from_secs(5)), Some(own));

        // 超过 180 秒 TTL 后自动过期
        assert_eq!(
            slot.fresh(t0 + Duration::from_secs(BLE_ADV_TTL_SECS + 1)),
            None
        );
    }

    #[test]
    fn fast_pair_hfp_consistency_blocks_mismatched_crosstalk_and_case_only_frames() {
        // 真实 10% 步进取整（HFP 80%，分耳 75%/85%）允许通过
        let matching = TwsBattery {
            left: Some(85),
            right: Some(75),
            case: Some(50),
            ..Default::default()
        };
        assert!(fast_pair_consistent_with_hfp(80, matching));

        // 串台帧（HFP 80%，但广播仅报右耳 66%，偏差 14% > 12%）必须拦截
        let crosstalk = TwsBattery {
            left: None,
            right: Some(66),
            case: Some(50),
            ..Default::default()
        };
        assert!(!fast_pair_consistent_with_hfp(80, crosstalk));

        // 纯充电仓广播（无左/右耳）无法与 HFP 耳机匹配
        let case_only = TwsBattery {
            left: None,
            right: None,
            case: Some(80),
            ..Default::default()
        };
        assert!(!fast_pair_consistent_with_hfp(80, case_only));
    }
}
