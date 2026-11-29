//! 24 类无线外设精确分类：支持短词整词匹配、细粒度耳机形态识别、经典蓝牙 CoD 与 BLE Appearance 兜底。

use crate::BtDeviceKind;

fn has_word(lower: &str, token: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == token)
}

fn contains_any(lower: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| lower.contains(p))
}

/// 根据设备名称、传输协议（经典蓝牙 / BLE）及 CoD 或 BLE Appearance 值推断设备形态。
pub fn classify_device_kind(name: &str, classic: bool, class: Option<u32>) -> BtDeviceKind {
    use BtDeviceKind::*;
    let lower = name.to_lowercase();

    // 1. 2.4GHz 接收器
    if contains_any(
        &lower,
        &[
            "logi bolt",
            "bolt receiver",
            "unifying",
            "lightspeed receiver",
            "nano receiver",
            "2.4g",
            "dongle",
            "接收器",
        ],
    ) {
        return Receiver24G;
    }

    // 2. 开放式 / 耳夹式耳机（先于骨传导与普通耳塞判定，避免 Shokz OpenFit / Bose Open Earbuds 误归类）
    if contains_any(
        &lower,
        &[
            "openfit",
            "opendots",
            "freeclip",
            "ultra open",
            "open ear",
            "open-ear",
            "open earbuds",
            "earclip",
            "ear clip",
            "clip buds",
            "耳夹",
            "开放式",
            "挂耳",
        ],
    ) {
        return OpenEar;
    }

    // 3. 骨传导耳机
    if contains_any(
        &lower,
        &[
            "shokz",
            "aftershokz",
            "openrun",
            "openmove",
            "openswim",
            "opencomm",
            "骨传导",
        ],
    ) {
        return Bone;
    }

    // 4. 助听器
    if contains_any(
        &lower,
        &[
            "hearing aid",
            "助听器",
            "phonak",
            "oticon",
            "starkey",
            "resound",
            "signia",
            "widex",
        ],
    ) {
        return HearingAid;
    }

    // 5. 明确头戴式耳机型号（先于 AirPods / Earbuds 判定，避免 AirPods Max / WH 系列误归类）
    let is_earbud_word = contains_any(&lower, &["earbuds", "earbud", "buds"]);
    if contains_any(
        &lower,
        &[
            "airpods max",
            "wh-1000",
            "wh1000",
            "wh-ch",
            "studio3",
            "studio pro",
            "solo3",
            "solo 4",
            "momentum 4",
            "hd 450",
            "hd450",
            "major iv",
            "major v",
            "monitor ii",
            "头戴",
        ],
    ) || has_word(&lower, "wh")
        || (!is_earbud_word
            && contains_any(&lower, &["quietcomfort", "qc35", "qc45", "qc ultra"]))
    {
        return Headphones;
    }

    // 6. 带柄入耳耳塞（AirPods Pro / FreeBuds Pro 等带硅胶耳套款式）
    if contains_any(
        &lower,
        &[
            "airpods pro",
            "freebuds pro",
            "buds pro",
            "earbuds pro",
            "liberty 4",
            "nothing ear",
            "enco x",
            "realme buds air",
            "xiaomi buds",
            "redmi buds",
            "vivo tws",
            "oppo enco",
            "oneplus buds",
            "pixel buds pro",
            "jbl live beam",
            "jbl tour pro",
            "wf-1000",
            "wf1000",
        ],
    ) {
        return EarbudsStemTips;
    }

    // 7. 半入耳柄式耳塞（AirPods / FreeBuds）
    if contains_any(
        &lower,
        &["airpods", "freebuds", "earpods", "half-in-ear", "半入耳"],
    ) {
        return EarbudsStem;
    }

    // 8. 豆式 / 通用入耳耳塞
    if contains_any(
        &lower,
        &[
            "earbuds",
            "earbud",
            "galaxy buds",
            "pixel buds",
            "buds",
            "earphones",
            "earphone",
            "tws",
            "in-ear",
            "linkbuds",
            "powerbeats",
            "beats fit",
            "beats studio buds",
            "jabra elite",
            "wf-c",
            "入耳",
            "耳塞",
        ],
    ) || has_word(&lower, "wf")
    {
        return Earbuds;
    }

    // 9. 麦克风
    if contains_any(
        &lower,
        &[
            "microphone",
            "dji mic",
            "rode wireless",
            "lavalier",
            "麦克风",
            "话筒",
            "领夹麦",
        ],
    ) || has_word(&lower, "mic")
    {
        return Mic;
    }

    // 10. Joy-Con 与手柄
    if contains_any(&lower, &["joy-con", "joycon", "joy con"]) {
        return JoyCon;
    }
    if contains_any(
        &lower,
        &[
            "gamepad",
            "controller",
            "xbox",
            "dualsense",
            "dualshock",
            "pro controller",
            "8bitdo",
            "flydigi",
            "gamesir",
            "gulikit",
            "手柄",
        ],
    ) {
        return Gamepad;
    }

    // 11. 翻页笔与遥控器
    if contains_any(
        &lower,
        &["presenter", "spotlight", "clicker", "翻页笔", "演示器"],
    ) {
        return Presenter;
    }
    if contains_any(&lower, &["remote", "遥控器", "遥控"]) {
        return Remote;
    }

    // 12. 触控板与手写笔
    if contains_any(
        &lower,
        &["trackpad", "touchpad", "magic trackpad", "触控板", "触摸板"],
    ) {
        return Trackpad;
    }
    if contains_any(
        &lower,
        &[
            "pencil",
            "stylus",
            "s pen",
            "m-pencil",
            "surface pen",
            "slim pen",
            "wacom",
            "手写笔",
            "触控笔",
            "电容笔",
        ],
    ) || has_word(&lower, "pen")
    {
        return Pen;
    }

    // 13. 键盘与鼠标
    if contains_any(
        &lower,
        &[
            "keyboard",
            "keychron",
            "hhkb",
            "nuphy",
            "lofree",
            "mx keys",
            "mx mechanical",
            "k380",
            "k580",
            "k780",
            "magic keyboard",
            "filco",
            "leopold",
            "realforce",
            "键盘",
        ],
    ) {
        return Keyboard;
    }
    if contains_any(
        &lower,
        &[
            "mouse",
            "trackball",
            "mx master",
            "mx anywhere",
            "mx vertical",
            "mx ergo",
            "g pro",
            "g304",
            "g305",
            "g502",
            "g903",
            "pebble",
            "magic mouse",
            "deathadder",
            "viper",
            "basilisk",
            "orochi",
            "鼠标",
            "轨迹球",
        ],
    ) || (contains_any(&lower, &["logi", "logitech"]) && has_word(&lower, "lift"))
        || lower.trim() == "lift"
    {
        return Mouse;
    }

    // 14. 音箱
    if contains_any(
        &lower,
        &[
            "speaker",
            "soundlink",
            "soundbar",
            "homepod",
            "jbl flip",
            "jbl charge",
            "jbl clip",
            "jbl go",
            "jbl pulse",
            "marshall stanmore",
            "marshall acton",
            "marshall emberton",
            "marshall woburn",
            "sonos",
            "echo dot",
            "音箱",
            "音响",
            "小爱音箱",
            "天猫精灵",
        ],
    ) {
        return Speaker;
    }

    // 15. 智能手表、运动手环与健康设备
    if contains_any(
        &lower,
        &[
            "apple watch",
            "galaxy watch",
            "pixel watch",
            "huawei watch",
            "garmin",
            "suunto",
            "coros",
            "amazfit",
            "ticwatch",
            "手表",
        ],
    ) || has_word(&lower, "watch")
    {
        return Watch;
    }
    if contains_any(&lower, &["mi band", "smart band", "fitbit", "whoop", "手环"])
        || has_word(&lower, "band")
    {
        return Band;
    }
    if contains_any(
        &lower,
        &[
            "heart rate",
            "oximeter",
            "blood pressure",
            "thermometer",
            "glucose",
            "polar h10",
            "wahoo tickr",
            "心率",
            "血压",
            "血氧",
            "体脂秤",
            "体重秤",
            "血糖",
            "体温",
        ],
    ) {
        return Health;
    }

    // 16. 平板与手机
    if contains_any(
        &lower,
        &[
            "ipad",
            "galaxy tab",
            "matepad",
            "mipad",
            "xiaomi pad",
            "redmi pad",
            "surface pro",
            "tablet",
            "平板",
        ],
    ) {
        return Tablet;
    }
    if contains_any(
        &lower,
        &[
            "iphone",
            "smartphone",
            "galaxy s",
            "galaxy z",
            "huawei mate",
            "huawei p",
            "oppo find",
            "vivo x",
            "honor magic",
            "手机",
        ],
    ) || has_word(&lower, "phone")
    {
        return Phone;
    }

    // 17. Classic CoD / BLE Appearance 协议类型兜底
    if let Some(class) = class {
        if classic {
            let major = (class >> 8) & 0x1f;
            let minor = (class >> 2) & 0x3f;
            match major {
                1 if matches!(minor, 4 | 5) => return Tablet,
                2 => return Phone,
                4 => {
                    return match minor {
                        4 => Mic,
                        5 | 7 | 8 | 10 => Speaker,
                        _ => Headphones,
                    };
                }
                5 => {
                    let sub_low = (class >> 2) & 0x0f;
                    return match (class >> 6) & 3 {
                        1 | 3 => Keyboard,
                        2 => match sub_low {
                            1 | 2 => Gamepad,
                            3 => Remote,
                            5 => Pen,
                            _ => Mouse,
                        },
                        _ => match sub_low {
                            1 | 2 => Gamepad,
                            3 => Remote,
                            5 => Pen,
                            _ => Other,
                        },
                    };
                }
                7 => return if minor == 1 { Watch } else { Band },
                9 => return Health,
                _ => {}
            }
        } else {
            match (class >> 6, class & 0x3f) {
                (1, _) => return Phone,
                (2, 7) => return Tablet,
                (3, _) => return Watch,
                (6, _) => return Remote,
                (12..=14 | 16 | 49 | 50, _) => return Health,
                (15, 1) => return Keyboard,
                (15, 2) => return Mouse,
                (15, 3 | 4) => return Gamepad,
                (15, 5) => return Pen,
                (15, 9) => return Trackpad,
                (15, 10) => return Presenter,
                (17 | 18, _) => return Band,
                (33, 1..=3) => return Speaker,
                (33, 5) => return Earbuds,
                (33, _) => return Headphones,
                (34, _) => return Mic,
                (41, _) => return HearingAid,
                _ => {}
            }
        }
    }

    // 18. 通用耳机名称兜底
    if contains_any(&lower, &["headphone", "headset", "耳机", "耳麦"]) {
        Headphones
    } else {
        Other
    }
}
