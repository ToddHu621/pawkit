//! Windows 手机连接（Phone Link / Link to Windows）只读手机电量解析器。
//!
//! 严格只读：仅读取 `%LOCALAPPDATA%\Packages\Microsoft.YourPhone_*\LocalState\StartMenu\StartMenuCompanion.json`，
//! 绝不写入第三方应用目录；通过 mtime 缓存实现未变化时零磁盘读取，
//! 并按「<30 分钟直信 / 30 分钟~2 小时校验 `PhoneExperienceHost.exe` 存活 / >2 小时过期」分层防脏数据。

use crate::{BatterySource, BtDevice, BtDeviceKind};
use pawkit_core::serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_CARD_AGE: Duration = Duration::from_secs(2 * 3600);
pub const UNVERIFIED_AGE: Duration = Duration::from_secs(30 * 60);
const SCAN_INTERVAL: Duration = Duration::from_secs(5 * 60);
const ALIVE_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhoneLinkReading {
    pub name: String,
    pub percent: u8,
    pub charging: bool,
}

#[inline]
pub fn card_is_expired(age: Duration) -> bool {
    age > MAX_CARD_AGE
}

#[inline]
pub fn card_needs_liveness(age: Duration) -> bool {
    age > UNVERIFIED_AGE
}

const TEXT_KEYS: [&str; 5] = ["text", "title", "tooltip", "altText", "speak"];

const NOT_CHARGING_WORDS: [&str; 8] = [
    "discharging",
    "not charging",
    "未充电",
    "未充電",
    "不充电",
    "没有充电",
    "放电",
    "放電",
];

const CHARGING_WORDS: [&str; 7] = [
    "charging",
    "正在充电",
    "正在充電",
    "充电中",
    "充電中",
    "已接通电源",
    "已接通電源",
];

const INTERFACE_ASCII_WORDS: [&str; 12] = [
    "phone link",
    "open",
    "settings",
    "battery",
    "bluetooth",
    "messages",
    "call",
    "photos",
    "send files",
    "recent",
    "features",
    "connect",
];

const INTERFACE_CJK_WORDS: [&str; 13] = [
    "手机连接",
    "打开",
    "设置",
    "电池",
    "蓝牙",
    "短信",
    "呼叫",
    "照片",
    "发送文件",
    "最近",
    "功能",
    "连接",
    "不可用",
];

/// 解析 Phone Link 的 Adaptive Card JSON，提取手机名称、电量百分比与充电状态。
pub fn parse_phone_link_card(json: &str) -> Option<PhoneLinkReading> {
    if json.trim().is_empty() {
        return None;
    }
    let root: Value = pawkit_core::serde_json::from_str(json).ok()?;
    let mut texts = Vec::new();
    let mut spoken = Vec::new();
    collect_texts(&root, &mut texts, &mut spoken);

    let percent = texts.iter().find_map(|t| parse_percent(t))?;
    let name = extract_phone_name(&texts, &spoken);
    let charging = detect_charging(&texts);
    Some(PhoneLinkReading {
        name,
        percent,
        charging,
    })
}

fn collect_texts(val: &Value, texts: &mut Vec<String>, spoken: &mut Vec<String>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if let Value::String(s) = v {
                    let trimmed = s.trim();
                    if !trimmed.is_empty()
                        && TEXT_KEYS.iter().any(|tk| tk.eq_ignore_ascii_case(k))
                    {
                        texts.push(trimmed.to_owned());
                        if k.eq_ignore_ascii_case("speak") {
                            spoken.push(trimmed.to_owned());
                        }
                    }
                } else {
                    collect_texts(v, texts, spoken);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_texts(item, texts, spoken);
            }
        }
        _ => {}
    }
}

fn parse_percent(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    let num = trimmed.strip_suffix('%')?.trim();
    if num.is_empty() || num.len() > 3 || !num.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: u16 = num.parse().ok()?;
    (v <= 100).then_some(v as u8)
}

fn detect_charging(texts: &[String]) -> bool {
    for t in texts {
        let lower = t.to_lowercase();
        if NOT_CHARGING_WORDS.iter().any(|w| lower.contains(w)) {
            return false;
        }
    }
    for t in texts {
        let lower = t.to_lowercase();
        if CHARGING_WORDS.iter().any(|w| lower.contains(w)) {
            return true;
        }
    }
    false
}

fn extract_phone_name(texts: &[String], spoken: &[String]) -> String {
    for line in spoken {
        for sep in [" - ", " – "] {
            if let Some(pos) = line.find(sep) {
                let candidate = line[..pos].trim();
                if looks_like_phone_name(candidate) {
                    return candidate.to_owned();
                }
            }
        }
    }
    for t in texts {
        if looks_like_phone_name(t) {
            return t.clone();
        }
    }
    "手机".to_owned()
}

fn looks_like_phone_name(text: &str) -> bool {
    let char_count = text.chars().count();
    if !(2..=60).contains(&char_count) || parse_percent(text).is_some() {
        return false;
    }
    if matches!(text.chars().last(), Some('。' | '.' | '!' | '！')) {
        return false;
    }
    let lower = text.to_lowercase();
    if CHARGING_WORDS.iter().any(|w| lower.contains(w))
        || NOT_CHARGING_WORDS.iter().any(|w| lower.contains(w))
    {
        return false;
    }
    if is_interface_text(&lower) {
        return false;
    }
    text.chars().any(char::is_alphanumeric)
}

fn is_interface_text(lower: &str) -> bool {
    let letters = lower.chars().filter(|c| c.is_alphanumeric()).count();
    if letters == 0 {
        return true;
    }
    let mut claimed = 0usize;
    for w in INTERFACE_CJK_WORDS {
        if lower.contains(w) {
            claimed += w.chars().count();
        }
    }
    for w in INTERFACE_ASCII_WORDS {
        if contains_ascii_word(lower, w) {
            claimed += w.chars().filter(|c| c.is_alphanumeric()).count();
        }
    }
    claimed > 0 && claimed * 2 >= letters
}

fn contains_ascii_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after_idx = idx + nlen;
        let after_ok = after_idx >= bytes.len() || !bytes[after_idx].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub fn phone_link_device_id(name: &str) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if slug.is_empty() {
        "phonelink:phone".to_owned()
    } else {
        format!("phonelink:{slug}")
    }
}

/// 带 mtime / 进程存活缓存的 Phone Link 手机电量读取器。
#[derive(Default)]
pub struct PhoneLinkReader {
    cached_path: Option<PathBuf>,
    last_scan: Option<Instant>,
    last_mtime: Option<SystemTime>,
    cached_device: Option<BtDevice>,
    last_alive_check: Option<Instant>,
    last_alive: bool,
}

impl PhoneLinkReader {
    pub fn poll(&mut self, now_unix: i64) -> Option<BtDevice> {
        let path = self.locate_card()?;
        let meta = std::fs::metadata(&path).ok()?;
        let mtime = meta.modified().ok()?;
        let age = SystemTime::now().duration_since(mtime).unwrap_or_default();

        if card_is_expired(age) || (card_needs_liveness(age) && !self.phone_link_alive()) {
            self.last_mtime = None;
            self.cached_device = None;
            return None;
        }

        if self.last_mtime == Some(mtime) {
            if let Some(mut dev) = self.cached_device.clone() {
                dev.updated_unix = now_unix;
                return Some(dev);
            }
            return None;
        }

        let json = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => {
                // 第三方进程正在替换文件：保留上一帧有效读数直到达到最大有效期
                return self.cached_device.clone();
            }
        };
        self.last_mtime = Some(mtime);
        let Some(reading) = parse_phone_link_card(&json) else {
            self.cached_device = None;
            return None;
        };
        let dev = BtDevice {
            id: phone_link_device_id(&reading.name),
            name: reading.name,
            battery: Some(reading.percent.min(100)),
            kind: BtDeviceKind::Phone,
            charging: Some(reading.charging),
            connected: true,
            source: BatterySource::PhoneLink,
            is_receiver_24g: false,
            updated_unix: now_unix,
            airpods_detail: None,
            tws_battery: None,
        };
        self.cached_device = Some(dev.clone());
        Some(dev)
    }

    fn locate_card(&mut self) -> Option<PathBuf> {
        if let Some(ref p) = self.cached_path {
            if p.is_file() {
                return Some(p.clone());
            }
            self.cached_path = None;
        }
        if self
            .last_scan
            .is_some_and(|at| at.elapsed() < SCAN_INTERVAL)
        {
            return None;
        }
        self.last_scan = Some(Instant::now());
        let local_app = std::env::var_os("LOCALAPPDATA")?;
        let packages = PathBuf::from(local_app).join("Packages");
        let entries = std::fs::read_dir(&packages).ok()?;
        let mut newest: Option<(SystemTime, PathBuf)> = None;
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else { continue };
            if !name.starts_with("Microsoft.YourPhone_") {
                continue;
            }
            let candidate = entry
                .path()
                .join("LocalState")
                .join("StartMenu")
                .join("StartMenuCompanion.json");
            if let Ok(meta) = std::fs::metadata(&candidate) {
                if meta.is_file() {
                    let mt = meta.modified().unwrap_or(UNIX_EPOCH);
                    if newest.as_ref().is_none_or(|(prev, _)| mt > *prev) {
                        newest = Some((mt, candidate));
                    }
                }
            }
        }
        self.cached_path = newest.map(|(_, p)| p);
        self.cached_path.clone()
    }

    fn phone_link_alive(&mut self) -> bool {
        if self
            .last_alive_check
            .is_some_and(|at| at.elapsed() < ALIVE_INTERVAL)
        {
            return self.last_alive;
        }
        self.last_alive_check = Some(Instant::now());
        self.last_alive = is_phone_experience_host_running();
        self.last_alive
    }
}

#[cfg(windows)]
fn is_phone_experience_host_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("PhoneExperienceHost.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
fn is_phone_experience_host_running() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chinese_and_english_phone_link_cards_and_negation() {
        let card = r#"{
            "type": "AdaptiveCard",
            "speak": "Xiaomi 14 Ultra - 已连接到你的电脑",
            "body": [
                { "type": "TextBlock", "text": "手机连接" },
                { "type": "TextBlock", "text": "Xiaomi 14 Ultra" },
                { "type": "TextBlock", "text": "87%", "tooltip": "正在充电" }
            ]
        }"#;
        let reading = parse_phone_link_card(card).expect("should parse card");
        assert_eq!(reading.name, "Xiaomi 14 Ultra");
        assert_eq!(reading.percent, 87);
        assert!(reading.charging);
        assert_eq!(phone_link_device_id(&reading.name), "phonelink:xiaomi14ultra");

        // "discharging" 包含 "charging"，必须先判否定词
        let discharging = r#"{
            "body": [
                { "text": "OnePlus Open" },
                { "text": "42%", "tooltip": "Battery discharging" }
            ]
        }"#;
        let r2 = parse_phone_link_card(discharging).expect("should parse english card");
        assert_eq!(r2.name, "OnePlus Open");
        assert_eq!(r2.percent, 42);
        assert!(!r2.charging);

        // 断开连接时无百分比 -> None
        let away = r#"{"body": [{"text": "手机连接"}, {"text": "未连接"}]}"#;
        assert!(parse_phone_link_card(away).is_none());
    }

    #[test]
    fn card_age_thresholds_match_30m_and_2h_rules() {
        assert!(!card_needs_liveness(Duration::from_secs(29 * 60)));
        assert!(card_needs_liveness(Duration::from_secs(31 * 60)));
        assert!(!card_is_expired(Duration::from_secs(119 * 60)));
        assert!(card_is_expired(Duration::from_secs(121 * 60)));
    }
}
