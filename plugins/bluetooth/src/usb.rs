//! 2.4GHz USB 无线接收器识别（内置 78 条主流 VID/PID 映射 + 共用 ID 安全消歧 + Present USB 根实例轻量枚举）。

use crate::hid::HidProtocolKind;
use crate::{BatterySource, BtDevice, BtDeviceKind};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsbReceiverSpec {
    pub vid: u16,
    pub pid: u16,
    pub label: &'static str,
    pub protocol: HidProtocolKind,
    /// 多型号共用同一 USB VID/PID（如 CompX / ATK / 迈从方案）：需结合 HID 产品名消歧，绝不盲猜型号。
    pub shared_id: bool,
}

const USB_RECEIVER_TABLE: &[UsbReceiverSpec] = &[
    // ==================== Logitech (23) ====================
    UsbReceiverSpec { vid: 0x046D, pid: 0xC548, label: "Logi Bolt 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC52B, label: "Logitech Unifying 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC532, label: "Logitech Unifying 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC539, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC53D, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC53F, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC541, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC543, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC545, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC547, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC54D, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC54E, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC552, label: "Logitech LIGHTSPEED 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC53A, label: "Logitech POWERPLAY 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC521, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC525, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC526, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC52E, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC52F, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC531, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC534, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC537, label: "Logitech Nano 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },
    UsbReceiverSpec { vid: 0x046D, pid: 0xC542, label: "Logitech 2.4G 接收器", protocol: HidProtocolKind::LogitechHidpp, shared_id: false },

    // ==================== CompX / VGN / VXE / ATK / RK / LEOBOG 共用方案 (13) ====================
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA07, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA08, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA10, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA23, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA61, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA67, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA70, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x25A7, pid: 0xFA7C, label: "2.4G 无线外设接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xF5D5, label: "ATK / VXE / VGN 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xF5F4, label: "ATK / VXE 4K/8K 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xF5F6, label: "VGN 蜻蜓 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xF5F7, label: "ATK / VXE 8K 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xFA09, label: "2.4G 无线键鼠接收器", protocol: HidProtocolKind::CompX, shared_id: true },

    // ==================== 迈从 MCHOSE / ATK (7) ====================
    UsbReceiverSpec { vid: 0x373B, pid: 0x1001, label: "迈从 MCHOSE 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x1018, label: "迈从 A7 / K7 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x1022, label: "迈从 G87 / G98 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x1030, label: "迈从 Z75 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x1040, label: "迈从 8K 无线接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x2001, label: "ATK 8K 无线接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x373B, pid: 0x2002, label: "VXE Mad R 2.4G 接收器", protocol: HidProtocolKind::CompX, shared_id: true },

    // ==================== 雷柏 Rapoo (7) ====================
    UsbReceiverSpec { vid: 0x24AE, pid: 0x2015, label: "雷柏 2.4G 接收器", protocol: HidProtocolKind::Rapoo, shared_id: true },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x4121, label: "雷柏 VT9 2.4G 接收器", protocol: HidProtocolKind::Rapoo, shared_id: false },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x4124, label: "雷柏 V2M 4K 接收器", protocol: HidProtocolKind::Rapoo, shared_id: false },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x4126, label: "雷柏 VT9 Pro / Air 接收器", protocol: HidProtocolKind::Rapoo, shared_id: true },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x4128, label: "雷柏 VT3 / VT1 8K 接收器", protocol: HidProtocolKind::Rapoo, shared_id: true },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x4071, label: "雷柏 MT760 2.4G 接收器", protocol: HidProtocolKind::Rapoo, shared_id: false },
    UsbReceiverSpec { vid: 0x24AE, pid: 0x1813, label: "雷柏无线键鼠接收器", protocol: HidProtocolKind::Rapoo, shared_id: true },

    // ==================== 华硕 ROG (6) ====================
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1988, label: "ROG 2.4G 无线接收器", protocol: HidProtocolKind::Rog, shared_id: true },
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1A68, label: "ROG Omni 无线接收器", protocol: HidProtocolKind::Rog, shared_id: true },
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1A93, label: "ROG Harpe Ace 2.4G 接收器", protocol: HidProtocolKind::Rog, shared_id: false },
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1ACE, label: "ROG Keris II 2.4G 接收器", protocol: HidProtocolKind::Rog, shared_id: false },
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1AA6, label: "ROG Azoth 2.4G 接收器", protocol: HidProtocolKind::Rog, shared_id: false },
    UsbReceiverSpec { vid: 0x0B05, pid: 0x1A2C, label: "ROG Gladius III 2.4G 接收器", protocol: HidProtocolKind::Rog, shared_id: false },

    // ==================== HyperX (5) ====================
    UsbReceiverSpec { vid: 0x03F0, pid: 0x0B97, label: "HyperX Pulsefire Haste 2 接收器", protocol: HidProtocolKind::HyperX, shared_id: false },
    UsbReceiverSpec { vid: 0x03F0, pid: 0x098D, label: "HyperX Cloud Alpha 无线接收器", protocol: HidProtocolKind::HyperX, shared_id: false },
    UsbReceiverSpec { vid: 0x03F0, pid: 0x05B7, label: "HyperX Cloud III 无线接收器", protocol: HidProtocolKind::HyperX, shared_id: false },
    UsbReceiverSpec { vid: 0x0951, pid: 0x1718, label: "HyperX Cloud II 无线接收器", protocol: HidProtocolKind::HyperX, shared_id: false },
    UsbReceiverSpec { vid: 0x0951, pid: 0x1727, label: "HyperX Pulsefire Dart 接收器", protocol: HidProtocolKind::HyperX, shared_id: false },

    // ==================== 赛睿 SteelSeries (5) ====================
    UsbReceiverSpec { vid: 0x1038, pid: 0x1838, label: "SteelSeries Aerox 3 接收器", protocol: HidProtocolKind::SteelSeries, shared_id: false },
    UsbReceiverSpec { vid: 0x1038, pid: 0x1852, label: "SteelSeries Aerox 5 接收器", protocol: HidProtocolKind::SteelSeries, shared_id: false },
    UsbReceiverSpec { vid: 0x1038, pid: 0x185A, label: "SteelSeries Aerox 9 接收器", protocol: HidProtocolKind::SteelSeries, shared_id: false },
    UsbReceiverSpec { vid: 0x1038, pid: 0x2202, label: "SteelSeries Arctis Nova 7 接收器", protocol: HidProtocolKind::SteelSeries, shared_id: false },
    UsbReceiverSpec { vid: 0x1038, pid: 0x12E0, label: "SteelSeries Arctis Nova Pro 接收器", protocol: HidProtocolKind::SteelSeries, shared_id: false },

    // ==================== Endgame Gear (4) ====================
    UsbReceiverSpec { vid: 0x3367, pid: 0x1903, label: "Endgame Gear XM2we 接收器", protocol: HidProtocolKind::EndgameGear, shared_id: false },
    UsbReceiverSpec { vid: 0x3367, pid: 0x1908, label: "Endgame Gear XM2w 4K 接收器", protocol: HidProtocolKind::EndgameGear, shared_id: false },
    UsbReceiverSpec { vid: 0x3367, pid: 0x1905, label: "Endgame Gear OP1we 接收器", protocol: HidProtocolKind::EndgameGear, shared_id: false },
    UsbReceiverSpec { vid: 0x3367, pid: 0x190A, label: "Endgame Gear OP1w 4K 接收器", protocol: HidProtocolKind::EndgameGear, shared_id: false },

    // ==================== NuPhy (3) ====================
    UsbReceiverSpec { vid: 0x19F5, pid: 0x3245, label: "NuPhy Air v2 2.4G 接收器", protocol: HidProtocolKind::NuPhy, shared_id: true },
    UsbReceiverSpec { vid: 0x19F5, pid: 0x3255, label: "NuPhy Halo v2 2.4G 接收器", protocol: HidProtocolKind::NuPhy, shared_id: true },
    UsbReceiverSpec { vid: 0x19F5, pid: 0x3265, label: "NuPhy Gem80 2.4G 接收器", protocol: HidProtocolKind::NuPhy, shared_id: false },

    // ==================== Razer 雷蛇 (4) ====================
    UsbReceiverSpec { vid: 0x1532, pid: 0x00A6, label: "Razer HyperSpeed 接收器", protocol: HidProtocolKind::Razer, shared_id: true },
    UsbReceiverSpec { vid: 0x1532, pid: 0x00B3, label: "Razer HyperPolling 4K/8K 接收器", protocol: HidProtocolKind::Razer, shared_id: true },
    UsbReceiverSpec { vid: 0x1532, pid: 0x00C1, label: "Razer Viper V3 Pro 接收器", protocol: HidProtocolKind::Razer, shared_id: false },
    UsbReceiverSpec { vid: 0x1532, pid: 0x00B7, label: "Razer DeathAdder V3 Pro 接收器", protocol: HidProtocolKind::Razer, shared_id: false },

    // ==================== 其他主流品牌 (6) ====================
    UsbReceiverSpec { vid: 0x2717, pid: 0x5055, label: "小米 2.4G 无线接收器", protocol: HidProtocolKind::Generic, shared_id: false },
    UsbReceiverSpec { vid: 0x045E, pid: 0x07A5, label: "Microsoft 2.4G 接收器", protocol: HidProtocolKind::Generic, shared_id: false },
    UsbReceiverSpec { vid: 0x045E, pid: 0x07B2, label: "Microsoft 2.4G 接收器", protocol: HidProtocolKind::Generic, shared_id: false },
    UsbReceiverSpec { vid: 0x3434, pid: 0xD030, label: "Keychron 2.4G 无线接收器", protocol: HidProtocolKind::Generic, shared_id: true },
    UsbReceiverSpec { vid: 0x3710, pid: 0x5402, label: "Pulsar 4K/8K 无线接收器", protocol: HidProtocolKind::CompX, shared_id: true },
    UsbReceiverSpec { vid: 0x3554, pid: 0xF58E, label: "Lamzu 4K 无线接收器", protocol: HidProtocolKind::CompX, shared_id: true },
];

pub fn receiver_table_len() -> usize {
    USB_RECEIVER_TABLE.len()
}

pub fn lookup_usb_receiver_spec(vid: u16, pid: u16) -> Option<&'static UsbReceiverSpec> {
    USB_RECEIVER_TABLE.iter().find(|s| s.vid == vid && s.pid == pid)
}

/// 查询内置 78 条 2.4GHz USB 接收器 VID/PID 映射表。
pub fn lookup_usb_receiver(vid: u16, pid: u16) -> Option<&'static str> {
    lookup_usb_receiver_spec(vid, pid).map(|s| s.label)
}

/// 共用 USB ID 安全消歧：优先使用可辨识的 HID 产品字符串，屏蔽无意义占位符，信息不足时回退到中性通用接收器名。
pub fn resolve_receiver_display_name(
    spec: &UsbReceiverSpec,
    hid_product: Option<&str>,
) -> String {
    if spec.shared_id {
        if let Some(raw) = hid_product.map(str::trim).filter(|s| s.len() >= 3) {
            let low = raw.to_ascii_lowercase();
            let generic_placeholder = low == "2.4g wireless receiver"
                || low == "usb receiver"
                || low == "wireless receiver"
                || low == "compx 2.4g receiver"
                || low == "compx"
                || low == "gaming mouse"
                || low == "2.4g receiver";
            if !generic_placeholder {
                return raw.chars().take(36).collect();
            }
        }
    }
    spec.label.to_owned()
}

/// 解析 `USB\VID_XXXX&PID_YYYY\<inst>` 根实例（自动跳过 `MI_*` 复合子接口）。
pub fn parse_usb_root_vid_pid(instance_id: &str) -> Option<(u16, u16, String)> {
    let upper = instance_id.trim().to_ascii_uppercase();
    let mut parts = upper.split('\\');
    if parts.next()? != "USB" {
        return None;
    }
    let hw = parts.next()?;
    let inst = parts.next()?;
    if inst.is_empty() || parts.next().is_some() {
        return None;
    }
    let mut vid = None;
    let mut pid = None;
    for token in hw.split('&') {
        if token.starts_with("MI_") {
            return None;
        }
        if let Some(hex) = token.strip_prefix("VID_") {
            if hex.len() == 4 {
                vid = u16::from_str_radix(hex, 16).ok();
            }
        } else if let Some(hex) = token.strip_prefix("PID_") {
            if hex.len() == 4 {
                pid = u16::from_str_radix(hex, 16).ok();
            }
        }
    }
    Some((vid?, pid?, inst.to_string()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiscoveredUsbReceiver {
    pub device: BtDevice,
    pub spec: UsbReceiverSpec,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn collect_usb_receivers_with_specs<'a>(
    instance_ids: impl IntoIterator<Item = &'a str>,
    now_unix: i64,
) -> Vec<DiscoveredUsbReceiver> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in instance_ids {
        let Some((vid, pid, inst)) = parse_usb_root_vid_pid(raw) else {
            continue;
        };
        let Some(&spec) = lookup_usb_receiver_spec(vid, pid) else {
            continue;
        };
        let id = format!("usb:{inst}");
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(DiscoveredUsbReceiver {
            device: BtDevice {
                id,
                name: spec.label.to_string(),
                battery: None,
                kind: BtDeviceKind::Receiver24G,
                charging: None,
                connected: true,
                source: BatterySource::Unknown,
                is_receiver_24g: true,
                updated_unix: now_unix,
                airpods_detail: None,
                tws_battery: None,
            },
            spec,
        });
    }
    out
}

#[cfg(test)]
pub(crate) fn collect_usb_receivers_from_ids<'a>(
    instance_ids: impl IntoIterator<Item = &'a str>,
    now_unix: i64,
) -> Vec<BtDevice> {
    collect_usb_receivers_with_specs(instance_ids, now_unix)
        .into_iter()
        .map(|d| d.device)
        .collect()
}

#[cfg(windows)]
pub(crate) fn enumerate_usb_receivers_with_specs(now_unix: i64) -> Vec<DiscoveredUsbReceiver> {
    use windows::core::PCWSTR;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_GETIDLIST_FILTER_ENUMERATOR,
        CM_GETIDLIST_FILTER_PRESENT, CR_SUCCESS,
    };

    let filter: Vec<u16> = "USB\0".encode_utf16().collect();
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    let ok = unsafe {
        CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) == CR_SUCCESS
    };
    if !ok || len <= 1 {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    let ok = unsafe {
        CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) == CR_SUCCESS
    };
    if !ok {
        return Vec::new();
    }

    let mut ids = Vec::new();
    for slice in buf.split(|&c| c == 0) {
        if slice.is_empty() {
            break;
        }
        ids.push(String::from_utf16_lossy(slice));
    }
    collect_usb_receivers_with_specs(ids.iter().map(String::as_str), now_unix)
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn enumerate_usb_receivers_with_specs(_now_unix: i64) -> Vec<DiscoveredUsbReceiver> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_table_covers_75_plus_models_and_disambiguates_shared_ids() {
        assert!(
            receiver_table_len() >= 75,
            "expected >= 75 2.4G receiver entries, got {}",
            receiver_table_len()
        );
        let bolt = lookup_usb_receiver_spec(0x046D, 0xC548).expect("bolt");
        assert_eq!(bolt.protocol, HidProtocolKind::LogitechHidpp);
        let compx = lookup_usb_receiver_spec(0x25A7, 0xFA67).expect("compx");
        assert!(compx.shared_id);
        assert_eq!(
            resolve_receiver_display_name(compx, Some("MCHOSE A7 Pro 8K")),
            "MCHOSE A7 Pro 8K"
        );
        assert_eq!(
            resolve_receiver_display_name(compx, Some("2.4G Wireless Receiver")),
            "2.4G 无线外设接收器",
            "generic placeholder must fall back to neutral receiver label"
        );
        assert_eq!(
            resolve_receiver_display_name(compx, None),
            "2.4G 无线外设接收器"
        );
    }
}
