//! 可扩展蓝牙厂商私有电量协议解码器框架（支持 Apple AirPods、Google Fast Pair、Bose BMAPI、Sony MDR 等分耳/充电仓协议）。
//!
//! 新增厂商私有协议时仅需实现 [`VendorBatteryDecoder`] 并注册到 [`VendorBatteryRegistry`]，
//! 即可在不改动核心蓝牙枚举循环的情况下输出统一的 [`VendorBatteryResult`]（左耳 / 右耳 / 充电仓与充电标志）。

use crate::hid::{parse_apple_continuity_airpods, parse_google_fast_pair_battery, TwsBattery};

/// 厂商私有电量协议承载帧类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VendorFrame<'a> {
    /// BLE 广播 Manufacturer Specific Data（AD Type `0xFF`）。
    BleManufacturerData { company_id: u16, payload: &'a [u8] },
    /// BLE 广播 Service Data（16-bit UUID，AD Type `0x16`）。
    BleServiceData16 { service_uuid: u16, payload: &'a [u8] },
    /// 经典蓝牙 RFCOMM / SPP 或私有 GATT Characteristic 负载帧。
    VendorPayload { vendor_hint: &'a str, payload: &'a [u8] },
}

/// 统一厂商私有电量解码结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorBatteryResult {
    pub vendor: &'static str,
    pub overall_pct: Option<u8>,
    pub charging: Option<bool>,
    pub tws: TwsBattery,
}

/// 厂商私有电量协议解码器扩展点。
pub trait VendorBatteryDecoder: Send + Sync {
    fn id(&self) -> &'static str;
    fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult>;
}

/// Apple AirPods / Beats BLE Proximity Pairing（Company ID `0x004C`）。
pub struct AppleAirPodsDecoder;

impl VendorBatteryDecoder for AppleAirPodsDecoder {
    fn id(&self) -> &'static str {
        "apple-airpods"
    }

    fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult> {
        let VendorFrame::BleManufacturerData {
            company_id: 0x004C,
            payload,
        } = frame
        else {
            return None;
        };
        let parsed = parse_apple_continuity_airpods(payload)?;
        let tws = TwsBattery {
            left: parsed.left,
            right: parsed.right,
            case: parsed.case,
            left_charging: parsed.left_charging,
            right_charging: parsed.right_charging,
            case_charging: parsed.case_charging,
        };
        let overall = [parsed.left, parsed.right]
            .into_iter()
            .flatten()
            .min()
            .or(parsed.case);
        let charging = Some(parsed.left_charging || parsed.right_charging);
        Some(VendorBatteryResult {
            vendor: "Apple",
            overall_pct: overall,
            charging,
            tws,
        })
    }
}

/// Google Fast Pair BLE 广播电量帧（Service UUID `0xFE2C`）。
pub struct GoogleFastPairDecoder;

impl VendorBatteryDecoder for GoogleFastPairDecoder {
    fn id(&self) -> &'static str {
        "google-fast-pair"
    }

    fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult> {
        let VendorFrame::BleServiceData16 {
            service_uuid: 0xFE2C,
            payload,
        } = frame
        else {
            return None;
        };
        let tws = parse_google_fast_pair_battery(payload)?;
        let overall = [tws.left, tws.right].into_iter().flatten().min().or(tws.case);
        let charging = Some(tws.left_charging || tws.right_charging);
        Some(VendorBatteryResult {
            vendor: "Google Fast Pair",
            overall_pct: overall,
            charging,
            tws,
        })
    }
}

/// Bose BMAPI 电池状态帧解码器（适用于 Bose QuietComfort / Open Earbuds Ultra 等 RFCOMM/BLE BMAPI 通道）：
/// - 单机帧：`[0x02, 0x02, 0x03, 0x01, level]`（FunctionBlock=0x02 Status, Function=0x02 BatteryLevel, Op=0x03 Status）
/// - 分耳/仓帧：`[0x02, 0x02, 0x03, len>=3, left, right, case, (optional charging_mask)]`（0xFF 表示未在仓/未知）
pub struct BoseBmapiDecoder;

impl VendorBatteryDecoder for BoseBmapiDecoder {
    fn id(&self) -> &'static str {
        "bose-bmapi"
    }

    fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult> {
        let VendorFrame::VendorPayload {
            vendor_hint,
            payload,
        } = frame
        else {
            return None;
        };
        if !vendor_hint.to_ascii_lowercase().contains("bose") {
            return None;
        }
        if payload.len() < 5 || payload[0] != 0x02 || payload[1] != 0x02 || payload[2] != 0x03 {
            return None;
        }
        let data_len = payload[3] as usize;
        let data = payload.get(4..4 + data_len)?;
        let pct_opt = |b: u8| (b <= 100).then_some(b);
        if data_len == 1 {
            let level = pct_opt(data[0])?;
            return Some(VendorBatteryResult {
                vendor: "Bose",
                overall_pct: Some(level),
                charging: None,
                tws: TwsBattery::default(),
            });
        }
        if data_len >= 3 {
            let left = pct_opt(data[0]);
            let right = pct_opt(data[1]);
            let case = pct_opt(data[2]);
            let flags = data.get(3).copied();
            let tws = TwsBattery {
                left,
                right,
                case,
                left_charging: flags.is_some_and(|f| (f & 0x01) != 0),
                right_charging: flags.is_some_and(|f| (f & 0x02) != 0),
                case_charging: flags.is_some_and(|f| (f & 0x04) != 0),
            };
            if tws.left.is_none() && tws.right.is_none() && tws.case.is_none() {
                return None;
            }
            let overall = [tws.left, tws.right].into_iter().flatten().min().or(tws.case);
            let charging = flags.map(|f| (f & 0x03) != 0);
            return Some(VendorBatteryResult {
                vendor: "Bose",
                overall_pct: overall,
                charging,
                tws,
            });
        }
        None
    }
}

/// Sony MDR 协议电池通知帧解码器（`[0xA1, 0x01, left, l_chg, right, r_chg, case, c_chg]`）。
pub struct SonyMdrDecoder;

impl VendorBatteryDecoder for SonyMdrDecoder {
    fn id(&self) -> &'static str {
        "sony-mdr"
    }

    fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult> {
        let VendorFrame::VendorPayload {
            vendor_hint,
            payload,
        } = frame
        else {
            return None;
        };
        let hint = vendor_hint.to_ascii_lowercase();
        if !hint.contains("sony") && !hint.contains("wf-") && !hint.contains("wh-") {
            return None;
        }
        // MDR V1/V2 BATTERY_RET / NTFY 载荷：`[0xA1, 0x01 (LeftRightCradle), l_pct, l_chg, r_pct, r_chg, c_pct, c_chg]`
        if payload.len() < 8 || payload[0] != 0xA1 || payload[1] != 0x01 {
            return None;
        }
        let pct_opt = |b: u8| (b <= 100).then_some(b);
        let left = pct_opt(payload[2]);
        let right = pct_opt(payload[4]);
        let case = pct_opt(payload[6]);
        if left.is_none() && right.is_none() && case.is_none() {
            return None;
        }
        let tws = TwsBattery {
            left,
            right,
            case,
            left_charging: left.is_some() && payload[3] != 0,
            right_charging: right.is_some() && payload[5] != 0,
            case_charging: case.is_some() && payload[7] != 0,
        };
        let overall = [left, right].into_iter().flatten().min().or(case);
        let charging = Some(tws.left_charging || tws.right_charging);
        Some(VendorBatteryResult {
            vendor: "Sony",
            overall_pct: overall,
            charging,
            tws,
        })
    }
}

/// 统一厂商私有协议解码器注册表。
pub struct VendorBatteryRegistry {
    decoders: Vec<Box<dyn VendorBatteryDecoder>>,
}

impl Default for VendorBatteryRegistry {
    fn default() -> Self {
        Self::with_builtin_decoders()
    }
}

impl VendorBatteryRegistry {
    pub fn with_builtin_decoders() -> Self {
        Self {
            decoders: vec![
                Box::new(AppleAirPodsDecoder),
                Box::new(GoogleFastPairDecoder),
                Box::new(BoseBmapiDecoder),
                Box::new(SonyMdrDecoder),
            ],
        }
    }

    pub fn register(&mut self, decoder: Box<dyn VendorBatteryDecoder>) {
        self.decoders.push(decoder);
    }

    pub fn decode(&self, frame: VendorFrame<'_>) -> Option<VendorBatteryResult> {
        self.decoders.iter().find_map(|d| d.decode(frame))
    }

    pub fn decoder_ids(&self) -> Vec<&'static str> {
        self.decoders.iter().map(|d| d.id()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bose_bmapi_decoder_parses_single_and_dual_earbud_frames() {
        let reg = VendorBatteryRegistry::with_builtin_decoders();
        let single = reg
            .decode(VendorFrame::VendorPayload {
                vendor_hint: "Bose Open Earbuds Ultra",
                payload: &[0x02, 0x02, 0x03, 0x01, 78],
            })
            .expect("single Bose battery frame");
        assert_eq!(single.overall_pct, Some(78));
        assert_eq!(single.vendor, "Bose");

        let dual = reg
            .decode(VendorFrame::VendorPayload {
                vendor_hint: "Bose Open Earbuds Ultra",
                payload: &[0x02, 0x02, 0x03, 0x04, 85, 80, 62, 0x04],
            })
            .expect("dual Bose battery frame");
        assert_eq!(dual.overall_pct, Some(80));
        assert_eq!(dual.tws.left, Some(85));
        assert_eq!(dual.tws.right, Some(80));
        assert_eq!(dual.tws.case, Some(62));
        assert!(dual.tws.case_charging);
        assert_eq!(dual.charging, Some(false));
    }

    #[test]
    fn sony_mdr_decoder_parses_left_right_case_battery() {
        let reg = VendorBatteryRegistry::with_builtin_decoders();
        let res = reg
            .decode(VendorFrame::VendorPayload {
                vendor_hint: "WF-1000XM5",
                payload: &[0xA1, 0x01, 90, 0, 88, 1, 70, 0],
            })
            .expect("Sony MDR frame");
        assert_eq!(res.overall_pct, Some(88));
        assert_eq!(res.tws.left, Some(90));
        assert_eq!(res.tws.right, Some(88));
        assert_eq!(res.tws.case, Some(70));
        assert!(res.tws.right_charging);
        assert_eq!(res.charging, Some(true));
    }

    #[test]
    fn registry_decodes_airpods_and_rejects_mismatched_vendor() {
        let reg = VendorBatteryRegistry::with_builtin_decoders();
        assert!(reg.decoder_ids().contains(&"bose-bmapi"));
        assert!(reg.decoder_ids().contains(&"apple-airpods"));
        assert!(reg
            .decode(VendorFrame::VendorPayload {
                vendor_hint: "Generic Speaker",
                payload: &[0x02, 0x02, 0x03, 0x01, 50],
            })
            .is_none());
    }
}
