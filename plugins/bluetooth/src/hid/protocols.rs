//! 主流 2.4GHz 无线外设只读 HID 电量协议编解码（零配置写入，纯函数解析 + 全协议脱敏夹具单测）：
//! - 罗技 HID++ 2.0（`0x1004` Unified Battery / `0x1000` Battery Status / `0x1001` Battery Voltage）
//! - CompX / VXE / VGN / 迈从 MCHOSE / ATK / RK / LEOBOG
//! - 雷柏 Rapoo（`0x24AE`）
//! - 华硕 ROG（`0x0B05`）
//! - HyperX（`0x03F0` / `0x0951`）
//! - 赛睿 SteelSeries（`0x1038`）
//! - Endgame Gear（`0x3367`）
//! - NuPhy（`0x19F5`）
//! - 雷蛇 Razer（`0x1532`）

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HidProtocolKind {
    LogitechHidpp,
    CompX,
    Rapoo,
    Rog,
    HyperX,
    SteelSeries,
    EndgameGear,
    NuPhy,
    Razer,
    Generic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HidBatteryReading {
    pub percent: u8,
    pub charging: Option<bool>,
}

/// 罗技 HID++ 2.0：根据功能号（`0x1004` / `0x1000` / `0x1001`）构造 IRoot 功能索引查询短报（7 字节）。
pub fn build_logitech_feature_index_query(device_index: u8, feature_id: u16, sw_id: u8) -> [u8; 7] {
    let hi = (feature_id >> 8) as u8;
    let lo = (feature_id & 0xFF) as u8;
    [0x10, device_index, 0x00, sw_id & 0x0F, hi, lo, 0x00]
}

/// 解析罗技 IRoot 功能索引查询回包，返回非零 `feature_index`。
pub fn parse_logitech_feature_index_reply(reply: &[u8], expected_dev_idx: u8) -> Option<u8> {
    if reply.len() < 7 {
        return None;
    }
    if (reply[0] != 0x10 && reply[0] != 0x11) || reply[1] != expected_dev_idx || reply[2] != 0x00 {
        return None;
    }
    let idx = reply[4];
    (idx != 0).then_some(idx)
}

/// 构造罗技 HID++ 2.0 电量只读查询短报（功能索引 `feature_index`，函数 0）。
pub fn build_logitech_battery_query(device_index: u8, feature_index: u8, sw_id: u8) -> [u8; 7] {
    [0x10, device_index, feature_index, sw_id & 0x0F, 0x00, 0x00, 0x00]
}

/// 解析罗技 `0x1004` Unified Battery 状态回包。
/// 布局：`[rep_id, dev_idx, feat_idx, fn_sw, level(0..=100), next_level, status(0=discharging,1..=3=charging/full)]`
pub fn parse_logitech_unified_battery_1004(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 7 || (reply[0] != 0x10 && reply[0] != 0x11) {
        return None;
    }
    let level = reply[4];
    if level > 100 {
        return None;
    }
    let status = reply[6];
    let charging = match status {
        0 => Some(false),
        1..=3 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 解析罗技 `0x1000` Battery Status 回包。
/// 布局：`[rep_id, dev_idx, feat_idx, fn_sw, level(0..=100), next_level, status(0=discharging,1=recharging,2=almost_full,3=charged)]`
pub fn parse_logitech_battery_status_1000(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 7 || (reply[0] != 0x10 && reply[0] != 0x11) {
        return None;
    }
    let level = reply[4];
    if level > 100 {
        return None;
    }
    let charging = match reply[6] {
        0 => Some(false),
        1..=3 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 解析罗技 `0x1001` Battery Voltage 回包（锂电电压 mV 近似曲线，3400..=4180 mV）。
pub fn parse_logitech_battery_voltage_1001(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 7 || (reply[0] != 0x10 && reply[0] != 0x11) {
        return None;
    }
    let mv = u16::from_be_bytes([reply[4], reply[5]]);
    if !(3000..=4500).contains(&mv) {
        return None;
    }
    let flags = reply[6];
    let charging = Some((flags & 0x80) != 0);
    let pct = voltage_mv_to_percent(mv);
    Some(HidBatteryReading {
        percent: pct,
        charging,
    })
}

fn voltage_mv_to_percent(mv: u16) -> u8 {
    // 典型单节 3.7V LiPo 放电分段线性表（与 Solaar/OpenRGB 一致）
    const TABLE: &[(u16, u8)] = &[
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3500, 1),
    ];
    if mv >= TABLE[0].0 {
        return 100;
    }
    for win in TABLE.windows(2) {
        let (hi_v, hi_p) = win[0];
        let (lo_v, lo_p) = win[1];
        if mv >= lo_v {
            let num = (mv - lo_v) as u32 * (hi_p - lo_p) as u32;
            let den = (hi_v - lo_v).max(1) as u32;
            return (lo_p as u32 + num / den).min(100) as u8;
        }
    }
    0
}

/// CompX / VGN / VXE / ATK / 迈从 MCHOSE 2.4G 只读电量查询帧（17 字节：Report ID `0x08` + 命令 `0x04` + 校验和）。
pub fn build_compx_battery_query() -> [u8; 17] {
    let mut pkt = [0u8; 17];
    pkt[0] = 0x08;
    pkt[1] = 0x04;
    // CompX 校验字节：`0x55 - sum(pkt[1..16])`
    let sum: u8 = pkt[1..16].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    pkt[16] = 0x55u8.wrapping_sub(sum);
    pkt
}

/// 解析 CompX 2.4G 电量回包（Report ID `0x08`，命令 `0x04`：`pkt[6]` = 电量 `0..=100`，`pkt[7]` = 充电标志）。
pub fn parse_compx_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 17 || reply[0] != 0x08 || reply[1] != 0x04 {
        return None;
    }
    let sum: u8 = reply[1..16].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    let expected_crc = 0x55u8.wrapping_sub(sum);
    if reply[16] != expected_crc {
        return None;
    }
    let level = reply[6];
    if level == 0 || level > 100 {
        return None;
    }
    let charging = match reply[7] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 雷柏 Rapoo 2.4G（VT9 / VT3 / VT1 / 4K/8K 接收器）只读电量查询帧（Report ID `0x0A`）。
pub fn build_rapoo_battery_query() -> [u8; 17] {
    let mut pkt = [0u8; 17];
    pkt[0] = 0x0A;
    pkt[1] = 0x01;
    pkt[2] = 0x03;
    pkt
}

/// 解析雷柏 Rapoo 2.4G 电量回包（`reply[0] == 0x0A`，`reply[3]` = 电量 `0..=100`，`reply[4]` = 充电状态）。
pub fn parse_rapoo_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 8 || reply[0] != 0x0A || reply[1] != 0x01 || reply[2] != 0x03 {
        return None;
    }
    let level = reply[3];
    if level > 100 {
        return None;
    }
    let charging = match reply[4] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 华硕 ROG Omni / 2.4G 只读电量查询帧（Report ID `0x00` + `0x12 0x07`）。
pub fn build_rog_battery_query() -> [u8; 65] {
    let mut pkt = [0u8; 65];
    pkt[0] = 0x00;
    pkt[1] = 0x12;
    pkt[2] = 0x07;
    pkt
}

/// 解析华硕 ROG 电量回包（`reply[1] == 0x12 && reply[2] == 0x07`，`reply[4]` = 电量，`reply[5]` = 充电状态）。
pub fn parse_rog_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 8 || reply[1] != 0x12 || reply[2] != 0x07 {
        return None;
    }
    let level = reply[4];
    if level > 100 {
        return None;
    }
    let charging = match reply[5] {
        0 => Some(false),
        1..=2 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// HyperX（Pulsefire / Cloud Wireless）只读电量查询帧。
pub fn build_hyperx_battery_query() -> [u8; 65] {
    let mut pkt = [0u8; 65];
    pkt[0] = 0x06;
    pkt[1] = 0xFF;
    pkt[2] = 0xBB;
    pkt[3] = 0x02;
    pkt
}

/// 解析 HyperX 电量回包（支持 0x06/0xFF/0xBB 头，`reply[7]` = 电量，`reply[8]` = 充电标志）。
pub fn parse_hyperx_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 9 || reply[0] != 0x06 || reply[1] != 0xFF || reply[2] != 0xBB {
        return None;
    }
    let level = reply[7];
    if level > 100 {
        return None;
    }
    let charging = match reply[8] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 赛睿 SteelSeries（Aerox / Prime / Arctis Nova 7）只读电量查询帧（命令 `0xD2` / `0xB0`）。
pub fn build_steelseries_battery_query() -> [u8; 65] {
    let mut pkt = [0u8; 65];
    pkt[0] = 0x00;
    pkt[1] = 0xB0;
    pkt
}

/// 解析赛睿 SteelSeries 电量回包：支持百分比直出（`0..=100`）或 0..=4 格电量映射。
pub fn parse_steelseries_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 5 {
        return None;
    }
    if reply[1] == 0xB0 {
        let raw = reply[2];
        let percent = if raw <= 4 {
            raw * 25
        } else if raw <= 100 {
            raw
        } else {
            return None;
        };
        let charging = match reply[3] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        return Some(HidBatteryReading { percent, charging });
    }
    None
}

/// Endgame Gear（XM2we / OP1w 4K）只读电量查询帧。
pub fn build_endgame_battery_query() -> [u8; 65] {
    let mut pkt = [0u8; 65];
    pkt[0] = 0x04;
    pkt[1] = 0x02;
    pkt[2] = 0x01;
    pkt
}

/// 解析 Endgame Gear 电量回包（`reply[0] == 0x04 && reply[1] == 0x02`，`reply[3]` = 电量，`reply[4]` = 充电标志）。
pub fn parse_endgame_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 6 || reply[0] != 0x04 || reply[1] != 0x02 {
        return None;
    }
    let level = reply[3];
    if level > 100 {
        return None;
    }
    let charging = match reply[4] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// NuPhy 2.4G 键盘只读电量查询帧（Report ID `0x06`, 命令 `0x83`）。
pub fn build_nuphy_battery_query() -> [u8; 65] {
    let mut pkt = [0u8; 65];
    pkt[0] = 0x06;
    pkt[1] = 0x83;
    pkt
}

/// 解析 NuPhy 2.4G 键盘电量回包。
pub fn parse_nuphy_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 6 || reply[0] != 0x06 || reply[1] != 0x83 {
        return None;
    }
    let level = reply[3];
    if level > 100 {
        return None;
    }
    let charging = match reply[4] {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    Some(HidBatteryReading {
        percent: level,
        charging,
    })
}

/// 雷蛇 Razer 2.4G（90 字节标准控制帧，class=0x07, cmd=0x80 只读电量查询）。
pub fn build_razer_battery_query() -> [u8; 91] {
    let mut pkt = [0u8; 91];
    pkt[0] = 0x00; // report id
    pkt[1] = 0x00; // status = new command
    pkt[2] = 0x1F; // transaction id
    pkt[6] = 0x02; // data size
    pkt[7] = 0x07; // command class: power
    pkt[8] = 0x80; // command id: get battery level
    let mut crc = 0u8;
    for &b in &pkt[3..89] {
        crc ^= b;
    }
    pkt[89] = crc;
    pkt
}

/// 解析雷蛇 Razer 电量回包（`reply[1] == 0x02` 成功，`reply[7] == 0x07 && reply[8] == 0x80`，`reply[10]` 为 `0..=255` 缩放至 `0..=100%`）。
pub fn parse_razer_battery_reply(reply: &[u8]) -> Option<HidBatteryReading> {
    if reply.len() < 91 || reply[1] != 0x02 || reply[7] != 0x07 || reply[8] != 0x80 {
        return None;
    }
    let raw = reply[10] as u32;
    let percent = ((raw * 100 + 127) / 255).min(100) as u8;
    Some(HidBatteryReading {
        percent,
        charging: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logitech_hidpp_unified_status_and_voltage_fixtures_parse_accurately() {
        let q = build_logitech_feature_index_query(0x01, 0x1004, 0x0A);
        assert_eq!(q, [0x10, 0x01, 0x00, 0x0A, 0x10, 0x04, 0x00]);
        assert_eq!(
            parse_logitech_feature_index_reply(&[0x10, 0x01, 0x00, 0x0A, 0x07, 0x00, 0x00], 0x01),
            Some(0x07)
        );
        assert_eq!(
            parse_logitech_unified_battery_1004(&[0x11, 0x01, 0x07, 0x0A, 85, 50, 0x00]),
            Some(HidBatteryReading {
                percent: 85,
                charging: Some(false),
            })
        );
        assert_eq!(
            parse_logitech_battery_status_1000(&[0x10, 0x01, 0x05, 0x0A, 42, 30, 0x01]),
            Some(HidBatteryReading {
                percent: 42,
                charging: Some(true),
            })
        );
        let volt = parse_logitech_battery_voltage_1001(&[0x10, 0x01, 0x06, 0x0A, 0x0F, 0x95, 0x80])
            .expect("3989mV");
        assert_eq!(volt.percent, 80);
        assert_eq!(volt.charging, Some(true));
        // Invalid >100% must be rejected
        assert_eq!(
            parse_logitech_unified_battery_1004(&[0x11, 0x01, 0x07, 0x0A, 150, 0, 0]),
            None
        );
    }

    #[test]
    fn compx_rapoo_rog_hyperx_steelseries_endgame_nuphy_razer_fixtures_parse() {
        // CompX with checksum validation
        let mut compx = [0u8; 17];
        compx[0] = 0x08;
        compx[1] = 0x04;
        compx[6] = 73;
        compx[7] = 1;
        let sum: u8 = compx[1..16].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        compx[16] = 0x55u8.wrapping_sub(sum);
        assert_eq!(
            parse_compx_battery_reply(&compx),
            Some(HidBatteryReading {
                percent: 73,
                charging: Some(true),
            })
        );
        compx[16] ^= 0xFF;
        assert_eq!(parse_compx_battery_reply(&compx), None, "bad checksum rejected");

        // Rapoo
        assert_eq!(
            parse_rapoo_battery_reply(&[0x0A, 0x01, 0x03, 64, 0, 0, 0, 0]),
            Some(HidBatteryReading {
                percent: 64,
                charging: Some(false),
            })
        );

        // ROG
        assert_eq!(
            parse_rog_battery_reply(&[0x00, 0x12, 0x07, 0x00, 91, 1, 0, 0]),
            Some(HidBatteryReading {
                percent: 91,
                charging: Some(true),
            })
        );

        // HyperX
        assert_eq!(
            parse_hyperx_battery_reply(&[0x06, 0xFF, 0xBB, 0x02, 0, 0, 0, 58, 0]),
            Some(HidBatteryReading {
                percent: 58,
                charging: Some(false),
            })
        );

        // SteelSeries (both bar 0..=4 and direct pct)
        assert_eq!(
            parse_steelseries_battery_reply(&[0x00, 0xB0, 3, 0, 0]),
            Some(HidBatteryReading {
                percent: 75,
                charging: Some(false),
            })
        );
        assert_eq!(
            parse_steelseries_battery_reply(&[0x00, 0xB0, 88, 1, 0]),
            Some(HidBatteryReading {
                percent: 88,
                charging: Some(true),
            })
        );

        // Endgame Gear
        assert_eq!(
            parse_endgame_battery_reply(&[0x04, 0x02, 0x01, 47, 0, 0]),
            Some(HidBatteryReading {
                percent: 47,
                charging: Some(false),
            })
        );

        // NuPhy
        assert_eq!(
            parse_nuphy_battery_reply(&[0x06, 0x83, 0x00, 95, 1, 0]),
            Some(HidBatteryReading {
                percent: 95,
                charging: Some(true),
            })
        );

        // Razer (128 / 255 ≈ 50%)
        let mut razer = [0u8; 91];
        razer[1] = 0x02;
        razer[7] = 0x07;
        razer[8] = 0x80;
        razer[10] = 128;
        assert_eq!(
            parse_razer_battery_reply(&razer),
            Some(HidBatteryReading {
                percent: 50,
                charging: None,
            })
        );
    }
}
