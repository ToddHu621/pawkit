//! 2.4GHz USB 无线接收器识别（内置 23 条主流 VID/PID 映射 + Present USB 根实例轻量枚举）。

use crate::{BatterySource, BtDevice, BtDeviceKind};
use std::collections::HashSet;

const USB_RECEIVER_TABLE: &[(u16, u16, &str)] = &[
    // Logitech Bolt (1)
    (0x046D, 0xC548, "Logi Bolt 接收器"),
    // Logitech Unifying (2)
    (0x046D, 0xC52B, "Logitech Unifying 接收器"),
    (0x046D, 0xC532, "Logitech Unifying 接收器"),
    // Logitech LIGHTSPEED (8)
    (0x046D, 0xC539, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC53D, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC53F, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC541, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC543, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC545, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC547, "Logitech LIGHTSPEED 接收器"),
    (0x046D, 0xC54D, "Logitech LIGHTSPEED 接收器"),
    // Logitech POWERPLAY (1)
    (0x046D, 0xC53A, "Logitech POWERPLAY 接收器"),
    // Logitech Nano (8)
    (0x046D, 0xC521, "Logitech Nano 接收器"),
    (0x046D, 0xC525, "Logitech Nano 接收器"),
    (0x046D, 0xC526, "Logitech Nano 接收器"),
    (0x046D, 0xC52E, "Logitech Nano 接收器"),
    (0x046D, 0xC52F, "Logitech Nano 接收器"),
    (0x046D, 0xC531, "Logitech Nano 接收器"),
    (0x046D, 0xC534, "Logitech Nano 接收器"),
    (0x046D, 0xC537, "Logitech Nano 接收器"),
    // Xiaomi (1)
    (0x2717, 0x5055, "小米 2.4G 无线接收器"),
    // Microsoft (2)
    (0x045E, 0x07A5, "Microsoft 2.4G 接收器"),
    (0x045E, 0x07B2, "Microsoft 2.4G 接收器"),
];

/// 查询内置 23 条 2.4GHz USB 接收器 VID/PID 映射表。
pub fn lookup_usb_receiver(vid: u16, pid: u16) -> Option<&'static str> {
    USB_RECEIVER_TABLE
        .iter()
        .find(|&&(v, p, _)| v == vid && p == pid)
        .map(|&(_, _, name)| name)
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

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn collect_usb_receivers_from_ids<'a>(
    instance_ids: impl IntoIterator<Item = &'a str>,
    now_unix: i64,
) -> Vec<BtDevice> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in instance_ids {
        let Some((vid, pid, inst)) = parse_usb_root_vid_pid(raw) else {
            continue;
        };
        let Some(label) = lookup_usb_receiver(vid, pid) else {
            continue;
        };
        let id = format!("usb:{inst}");
        if !seen.insert(id.clone()) {
            continue;
        }
        out.push(BtDevice {
            id,
            name: label.to_string(),
            battery: None,
            kind: BtDeviceKind::Receiver24G,
            charging: None,
            connected: true,
            source: BatterySource::Unknown,
            is_receiver_24g: true,
            updated_unix: now_unix,
        });
    }
    out
}

#[cfg(windows)]
pub(crate) fn enumerate_usb_receivers(now_unix: i64) -> Vec<BtDevice> {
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
    collect_usb_receivers_from_ids(ids.iter().map(String::as_str), now_unix)
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn enumerate_usb_receivers(_now_unix: i64) -> Vec<BtDevice> {
    Vec::new()
}
