//! 外部主题包（`PawThemePack`）清单协议、十六进制颜色解析与用户扩展目录定位。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn default_theme_schema() -> u32 {
    1
}

fn default_glass_alpha() -> u8 {
    228
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawThemePack {
    #[serde(default = "default_theme_schema")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub mode: ThemeMode,
    pub paper: String,
    pub ink: String,
    pub accent: String,
    #[serde(default)]
    pub primary_button_fill: Option<String>,
    #[serde(default = "default_glass_alpha")]
    pub glass_alpha: u8,
    #[serde(default)]
    pub uses_backdrop_blur: bool,
    #[serde(default)]
    pub is_borderless_black: bool,
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
}

/// 解析十六进制色值，支持 `#RGB`、`#RRGGBB`、`#RRGGBBAA`。
pub fn parse_hex_rgba(raw: &str) -> Option<[u8; 4]> {
    let hex = raw.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let b = hex.as_bytes();
            let r = hex_nibble(b[0])?;
            let g = hex_nibble(b[1])?;
            let bl = hex_nibble(b[2])?;
            Some([r * 17, g * 17, bl * 17, 255])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some([r, g, b, a])
        }
        _ => None,
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn is_valid_slug(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

impl PawThemePack {
    pub fn validate(&self) -> Result<(), String> {
        if !is_valid_slug(&self.id) {
            return Err("主题 id 必须为非空小写字母/数字/短横线/下划线 slug".into());
        }
        if self.name.trim().is_empty() {
            return Err("主题名称不能为空".into());
        }
        if parse_hex_rgba(&self.paper).is_none() {
            return Err(format!("无效的 paper 色值：{}", self.paper));
        }
        if parse_hex_rgba(&self.ink).is_none() {
            return Err(format!("无效的 ink 色值：{}", self.ink));
        }
        if parse_hex_rgba(&self.accent).is_none() {
            return Err(format!("无效的 accent 色值：{}", self.accent));
        }
        if let Some(fill) = &self.primary_button_fill {
            if parse_hex_rgba(fill).is_none() {
                return Err(format!("无效的 primary_button_fill 色值：{fill}"));
            }
        }
        for (key, value) in &self.overrides {
            if key.trim().is_empty() {
                return Err("overrides 存在空键名".into());
            }
            if parse_hex_rgba(value).is_none() {
                return Err(format!("overrides.{key} 色值无效：{value}"));
            }
        }
        Ok(())
    }
}

pub fn themes_dir() -> PathBuf {
    crate::fs_util::config_dir().join("themes")
}

pub fn plugins_dir() -> PathBuf {
    crate::fs_util::config_dir().join("plugins")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pack() -> PawThemePack {
        PawThemePack {
            schema_version: 1,
            id: "sakura-cream".into(),
            name: "樱花奶油".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: "柔和樱粉浅色主题".into(),
            mode: ThemeMode::Light,
            paper: "#FFF9FA".into(),
            ink: "#231B1E".into(),
            accent: "#E26D8A".into(),
            primary_button_fill: Some("#D45A79".into()),
            glass_alpha: 235,
            uses_backdrop_blur: true,
            is_borderless_black: false,
            overrides: BTreeMap::from([("card_border".into(), "#F2D5DDCC".into())]),
        }
    }

    #[test]
    fn parse_hex_rgba_supports_3_6_8_digit_formats_and_rejects_invalid() {
        assert_eq!(parse_hex_rgba("#f80"), Some([0xff, 0x88, 0x00, 0xff]));
        assert_eq!(parse_hex_rgba("#1E1b18"), Some([0x1e, 0x1b, 0x18, 0xff]));
        assert_eq!(
            parse_hex_rgba("  #1e1b1880  "),
            Some([0x1e, 0x1b, 0x18, 0x80])
        );

        assert_eq!(parse_hex_rgba("1e1b18"), None);
        assert_eq!(parse_hex_rgba("#12"), None);
        assert_eq!(parse_hex_rgba("#1234"), None);
        assert_eq!(parse_hex_rgba("#12345"), None);
        assert_eq!(parse_hex_rgba("#1234567"), None);
        assert_eq!(parse_hex_rgba("#123456789"), None);
        assert_eq!(parse_hex_rgba("#gggggg"), None);
        assert_eq!(parse_hex_rgba("#+12345"), None);
    }

    #[test]
    fn theme_pack_validate_checks_slug_name_and_all_colors() {
        let valid = sample_pack();
        assert!(valid.validate().is_ok());

        let mut bad_id = sample_pack();
        bad_id.id = "../escape".into();
        assert!(bad_id.validate().is_err());

        let mut upper_id = sample_pack();
        upper_id.id = "SakuraCream".into();
        assert!(upper_id.validate().is_err());

        let mut empty_name = sample_pack();
        empty_name.name = "   ".into();
        assert!(empty_name.validate().is_err());

        let mut bad_accent = sample_pack();
        bad_accent.accent = "pink".into();
        assert!(bad_accent.validate().is_err());

        let mut bad_btn = sample_pack();
        bad_btn.primary_button_fill = Some("#12345".into());
        assert!(bad_btn.validate().is_err());

        let mut bad_override = sample_pack();
        bad_override
            .overrides
            .insert("divider".into(), "#ZZZZZZ".into());
        assert!(bad_override.validate().is_err());
    }

    #[test]
    fn theme_pack_deserializes_with_defaults() {
        let json = r##"{
            "id": "midnight_ink",
            "name": "午夜墨色",
            "mode": "dark",
            "paper": "#141619",
            "ink": "#F2F4F8",
            "accent": "#66A3FF"
        }"##;
        let pack: PawThemePack = serde_json::from_str(json).unwrap();
        assert_eq!(pack.schema_version, 1);
        assert_eq!(pack.glass_alpha, 228);
        assert!(!pack.uses_backdrop_blur);
        assert!(!pack.is_borderless_black);
        assert!(pack.primary_button_fill.is_none());
        assert!(pack.overrides.is_empty());
        assert!(pack.validate().is_ok());
    }
}
