//! 配置、宠物档案、养宠护理任务与原子持久化。

use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod office_colors;
pub use office_colors::{OfficeColorPart, OfficeDeskColors, OfficeKeyboardColors, OfficeMouseColors};

pub use pawkit_core::fs_util::{atomic_write, config_dir};
pub use pawkit_core::pet_types::{
    Activity, AssetPaths, EdgeDock, Personality, PetProfile, SittingAction, BRIDGE_CLIPS,
    OPTIONAL_BRIDGE_CLIPS,
};

pub const SETTINGS_SCHEMA_VERSION: u32 = 2;

fn default_legacy_schema_version() -> u32 {
    1
}

fn deserialize_plugin_configs_lossy<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer).unwrap_or(serde_json::Value::Null);
    let mut out = BTreeMap::new();
    if let serde_json::Value::Object(map) = val {
        for (k, v) in map {
            let trimmed = k.trim();
            if !trimmed.is_empty() {
                out.insert(trimmed.to_string(), v);
            }
        }
    }
    Ok(out)
}

fn deserialize_string_set_lossy<'de, D>(deserializer: D) -> Result<BTreeSet<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer).unwrap_or(serde_json::Value::Null);
    let mut out = BTreeSet::new();
    if let serde_json::Value::Array(items) = val {
        for item in items {
            if let Some(s) = item.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    out.insert(trimmed.to_string());
                }
            }
        }
    }
    Ok(out)
}

fn deserialize_opt_nonempty_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer).unwrap_or(serde_json::Value::Null);
    Ok(val
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsTheme {
    #[default]
    CreamLight,
    MochaDark,
    System,
}

impl SettingsTheme {
    pub const ALL: [SettingsTheme; 3] = [
        SettingsTheme::CreamLight,
        SettingsTheme::MochaDark,
        SettingsTheme::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTheme::CreamLight => "奶油暖光",
            SettingsTheme::MochaDark => "暖咖夜色",
            SettingsTheme::System => "跟随系统",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SettingsTheme::CreamLight => "浅色",
            SettingsTheme::MochaDark => "深色",
            SettingsTheme::System => "系统",
        }
    }

    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            SettingsTheme::CreamLight => false,
            SettingsTheme::MochaDark => true,
            SettingsTheme::System => system_dark,
        }
    }
}

/// 桌面全域氛围皮肤（统一覆盖顶部灵动胶囊、百宝袋面板、提醒气泡与道具抽屉）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DesktopSkinPreset {
    #[serde(
        alias = "classic_black",
        alias = "classic",
        alias = "pitch_violet",
        alias = "PitchViolet",
        alias = "obsidian_violet"
    )]
    ClassicBlack,
    #[serde(alias = "warm_porcelain", alias = "cream")]
    WarmPorcelain,
    #[serde(alias = "mist_mica", alias = "glass_light", alias = "frosted_glass")]
    MistMica,
    #[default]
    #[serde(alias = "mocha_night", alias = "graphite_night", alias = "dark", alias = "glass_dark")]
    MochaNight,
    #[serde(alias = "fluid_cloud", alias = "fluid")]
    FluidCloud,
    #[serde(alias = "sakura_mist", alias = "sakura", alias = "blush")]
    SakuraMist,
    #[serde(
        alias = "liquid_glass",
        alias = "island_sea",
        alias = "coastal",
        alias = "IslandSea"
    )]
    LiquidGlass,
    #[serde(alias = "follow_daylight", alias = "system", alias = "auto")]
    FollowDaylight,
}

impl DesktopSkinPreset {
    pub const ALL: [DesktopSkinPreset; 8] = [
        DesktopSkinPreset::ClassicBlack,
        DesktopSkinPreset::WarmPorcelain,
        DesktopSkinPreset::MistMica,
        DesktopSkinPreset::MochaNight,
        DesktopSkinPreset::FluidCloud,
        DesktopSkinPreset::SakuraMist,
        DesktopSkinPreset::LiquidGlass,
        DesktopSkinPreset::FollowDaylight,
    ];

    pub fn id_key(self) -> &'static str {
        match self {
            DesktopSkinPreset::ClassicBlack => "classic_black",
            DesktopSkinPreset::WarmPorcelain => "warm_porcelain",
            DesktopSkinPreset::MistMica => "mist_mica",
            DesktopSkinPreset::MochaNight => "mocha_night",
            DesktopSkinPreset::FluidCloud => "fluid_cloud",
            DesktopSkinPreset::SakuraMist => "sakura_mist",
            DesktopSkinPreset::LiquidGlass => "liquid_glass",
            DesktopSkinPreset::FollowDaylight => "follow_daylight",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DesktopSkinPreset::ClassicBlack => "极夜纯黑",
            DesktopSkinPreset::WarmPorcelain => "奶油暖白",
            DesktopSkinPreset::MistMica => "晴雪磨砂",
            DesktopSkinPreset::MochaNight => "深空磨砂",
            DesktopSkinPreset::FluidCloud => "流光幻彩",
            DesktopSkinPreset::SakuraMist => "初樱柔粉",
            DesktopSkinPreset::LiquidGlass => "液态玻璃",
            DesktopSkinPreset::FollowDaylight => "晨昏自动",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            DesktopSkinPreset::ClassicBlack => "纯黑无界 · 经典灵动岛",
            DesktopSkinPreset::WarmPorcelain => "温润奶白 · 柔和护眼",
            DesktopSkinPreset::MistMica => "浅色磨砂 · 清爽透亮",
            DesktopSkinPreset::MochaNight => "深色磨砂 · 沉静护眼",
            DesktopSkinPreset::FluidCloud => "随音乐封面 · 灵动渐变",
            DesktopSkinPreset::SakuraMist => "柔雾樱粉 · 轻甜清雅",
            DesktopSkinPreset::LiquidGlass => "清透玻璃 · 轻盈悬浮",
            DesktopSkinPreset::FollowDaylight => "随时间与系统深浅自动切换",
        }
    }
}

/// 铲屎官周期护理提醒项（驱虫、疫苗、换滤芯、换砂、剪指甲等）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CareTask {
    pub id: String,
    pub title: String,
    pub cycle_days: u32,
    pub last_done: String, // YYYY-MM-DD
    pub enabled: bool,
}

impl CareTask {
    pub fn days_remaining(&self, today: NaiveDate) -> i64 {
        let Ok(last) = NaiveDate::parse_from_str(self.last_done.trim(), "%Y-%m-%d") else {
            return 0;
        };
        let elapsed = (today - last).num_days().max(0);
        self.cycle_days as i64 - elapsed
    }

    pub fn is_due_soon(&self, today: NaiveDate) -> bool {
        self.enabled && self.days_remaining(today) <= 2
    }

    pub fn mark_done(&mut self, today_str: &str) {
        self.last_done = today_str.to_string();
    }
}

pub fn default_care_tasks(today_str: &str) -> Vec<CareTask> {
    vec![
        CareTask {
            id: "outer_deworm".into(),
            title: "体外驱虫滴剂".into(),
            cycle_days: 30,
            last_done: today_str.into(),
            enabled: true,
        },
        CareTask {
            id: "inner_deworm".into(),
            title: "体内驱虫喂药".into(),
            cycle_days: 90,
            last_done: today_str.into(),
            enabled: true,
        },
        CareTask {
            id: "water_filter".into(),
            title: "饮水机清洗与换滤芯".into(),
            cycle_days: 14,
            last_done: today_str.into(),
            enabled: true,
        },
        CareTask {
            id: "litter_clean".into(),
            title: "猫砂盆整盆换砂刷洗".into(),
            cycle_days: 14,
            last_done: today_str.into(),
            enabled: true,
        },
        CareTask {
            id: "nails_brush".into(),
            title: "剪脚趾甲 & 梳开腹毛".into(),
            cycle_days: 7,
            last_done: today_str.into(),
            enabled: true,
        },
        CareTask {
            id: "annual_vaccine".into(),
            title: "年度疫苗 & 体检".into(),
            cycle_days: 365,
            last_done: today_str.into(),
            enabled: true,
        },
    ]
}

/// 口粮余量追踪器：按整袋克数与每日食量自动推算剩余天数。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FoodTracker {
    pub enabled: bool,
    pub brand_note: String,
    pub bag_grams: u32,
    pub daily_grams: u32,
    pub opened_date: String,
    pub warn_days_left: u32,
}

impl Default for FoodTracker {
    fn default() -> Self {
        let today = Local::now().format("%Y-%m-%d").to_string();
        Self {
            enabled: false,
            brand_note: "进宝主粮".to_string(),
            bag_grams: 5400,
            daily_grams: 75,
            opened_date: today,
            warn_days_left: 7,
        }
    }
}

impl FoodTracker {
    pub fn remaining_grams_and_days(&self, today: NaiveDate) -> (u32, u32) {
        let daily = self.daily_grams.max(1);
        let elapsed_days = NaiveDate::parse_from_str(self.opened_date.trim(), "%Y-%m-%d")
            .map(|d| (today - d).num_days().max(0) as u32)
            .unwrap_or(0);
        let eaten = elapsed_days.saturating_mul(daily);
        let rem_g = self.bag_grams.saturating_sub(eaten);
        let rem_days = rem_g / daily;
        (rem_g, rem_days)
    }

    pub fn needs_restock(&self, today: NaiveDate) -> bool {
        if !self.enabled {
            return false;
        }
        let (_, days) = self.remaining_grams_and_days(today);
        days <= self.warn_days_left
    }
}

/// 猫爪软垫配色预设（5 套布艺精选 + 自定义色）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PawPreset {
    #[default]
    SageGreen,
    CreamWhite,
    WarmApricot,
    HazeBlue,
    BeanPastePink,
    Custom,
}

impl PawPreset {
    pub const PRESETS: [PawPreset; 5] = [
        PawPreset::SageGreen,
        PawPreset::CreamWhite,
        PawPreset::WarmApricot,
        PawPreset::HazeBlue,
        PawPreset::BeanPastePink,
    ];

    pub const ALL: [PawPreset; 6] = [
        PawPreset::SageGreen,
        PawPreset::CreamWhite,
        PawPreset::WarmApricot,
        PawPreset::HazeBlue,
        PawPreset::BeanPastePink,
        PawPreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PawPreset::SageGreen => "鼠尾草绿",
            PawPreset::CreamWhite => "奶油白",
            PawPreset::WarmApricot => "暖杏色",
            PawPreset::HazeBlue => "雾霾蓝",
            PawPreset::BeanPastePink => "豆沙粉",
            PawPreset::Custom => "自定义",
        }
    }

    pub fn base_color(self) -> PawColor {
        match self {
            PawPreset::SageGreen => PawColor::new(146, 174, 142),
            PawPreset::CreamWhite => PawColor::new(247, 241, 230),
            PawPreset::WarmApricot => PawColor::new(236, 187, 140),
            PawPreset::HazeBlue => PawColor::new(146, 169, 191),
            PawPreset::BeanPastePink => PawColor::new(214, 152, 158),
            PawPreset::Custom => PawColor::default(),
        }
    }
}

/// 猫爪软垫自定义 RGB 颜色，内置通道校验、钳制与无效输入安全回退。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct PawColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Default for PawColor {
    fn default() -> Self {
        PawPreset::SageGreen.base_color()
    }
}

impl PawColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_rgb_clamped(r: i32, g: i32, b: i32) -> Self {
        Self {
            r: r.clamp(0, 255) as u8,
            g: g.clamp(0, 255) as u8,
            b: b.clamp(0, 255) as u8,
        }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        if s.len() != 6 || !s.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn from_hex_or_default(hex: &str) -> Self {
        Self::from_hex(hex).unwrap_or_default()
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn luma(self) -> f32 {
        (0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32) / 255.0
    }

    pub fn is_light(self) -> bool {
        self.luma() >= 0.72
    }
}

impl<'de> Deserialize<'de> for PawColor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PawColorVisitor;

        fn clamp_channel(v: serde_json::Value, fallback: u8) -> u8 {
            if let Some(n) = v.as_i64() {
                n.clamp(0, 255) as u8
            } else if let Some(n) = v.as_u64() {
                n.min(255) as u8
            } else if let Some(f) = v.as_f64() {
                if f.is_finite() {
                    f.round().clamp(0.0, 255.0) as u8
                } else {
                    fallback
                }
            } else {
                fallback
            }
        }

        impl<'de> serde::de::Visitor<'de> for PawColorVisitor {
            type Value = PawColor;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PawColor RGB struct or #RRGGBB hex string")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(PawColor::from_hex_or_default(v))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let def = PawColor::default();
                let mut r = def.r;
                let mut g = def.g;
                let mut b = def.b;
                while let Some(key) = map.next_key::<String>()? {
                    let val: serde_json::Value = map.next_value()?;
                    match key.as_str() {
                        "r" => r = clamp_channel(val, def.r),
                        "g" => g = clamp_channel(val, def.g),
                        "b" => b = clamp_channel(val, def.b),
                        _ => {}
                    }
                }
                Ok(PawColor { r, g, b })
            }
        }

        deserializer.deserialize_any(PawColorVisitor)
    }
}

/// 猫爪软垫入口可见性策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PawVisibility {
    #[default]
    Always,
    NearHover,
    Hidden,
}

impl PawVisibility {
    pub const ALL: [PawVisibility; 3] = [
        PawVisibility::Always,
        PawVisibility::NearHover,
        PawVisibility::Hidden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PawVisibility::Always => "始终显示",
            PawVisibility::NearHover => "靠近时显示",
            PawVisibility::Hidden => "隐藏入口",
        }
    }
}

/// 猫爪软垫锚定模式（猫旁跟随 / 桌面自由停留 / 屏幕顶部固定 / 任务栏停靠）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub enum PawAnchorMode {
    BesideCat,
    FreeStay,
    #[default]
    TopFixed,
    Taskbar,
}

impl<'de> Deserialize<'de> for PawAnchorMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PawAnchorModeVisitor;
        impl<'de> serde::de::Visitor<'de> for PawAnchorModeVisitor {
            type Value = PawAnchorMode;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PawAnchorMode variant string")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                let norm = v.trim().to_ascii_lowercase();
                Ok(match norm.as_str() {
                    "besidecat" | "beside_cat" | "beside-cat" => PawAnchorMode::BesideCat,
                    "freestay" | "free_stay" | "free-stay" => PawAnchorMode::FreeStay,
                    "topfixed" | "top_fixed" | "top-fixed" => PawAnchorMode::TopFixed,
                    "sideleft" | "side_left" | "side-left" | "sideright" | "side_right"
                    | "side-right" => PawAnchorMode::TopFixed,
                    "taskbar" => PawAnchorMode::Taskbar,
                    _ => PawAnchorMode::BesideCat,
                })
            }
        }
        deserializer.deserialize_any(PawAnchorModeVisitor)
    }
}

impl PawAnchorMode {
    pub const ALL: [PawAnchorMode; 4] = [
        PawAnchorMode::BesideCat,
        PawAnchorMode::FreeStay,
        PawAnchorMode::TopFixed,
        PawAnchorMode::Taskbar,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PawAnchorMode::BesideCat => "跟随进宝身旁",
            PawAnchorMode::FreeStay => "桌面自由停留",
            PawAnchorMode::TopFixed => "屏幕顶部固定",
            PawAnchorMode::Taskbar => "嵌入任务栏",
        }
    }

    pub fn is_taskbar(self) -> bool {
        matches!(self, PawAnchorMode::Taskbar)
    }

    pub fn is_docked(self) -> bool {
        matches!(self, PawAnchorMode::TopFixed | PawAnchorMode::Taskbar)
    }
}

/// 屏幕顶部百宝袋形态：悬浮胶囊态（默认）或贴顶凹肩刘海态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub enum PawTopShape {
    #[default]
    Capsule,
    Notch,
}

impl<'de> Deserialize<'de> for PawTopShape {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PawTopShapeVisitor;
        impl<'de> serde::de::Visitor<'de> for PawTopShapeVisitor {
            type Value = PawTopShape;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PawTopShape variant string")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                let norm = v.trim().to_ascii_lowercase();
                Ok(match norm.as_str() {
                    "notch" | "liuha" | "liuhai" => PawTopShape::Notch,
                    _ => PawTopShape::Capsule,
                })
            }
        }
        deserializer.deserialize_any(PawTopShapeVisitor)
    }
}

impl PawTopShape {
    pub const ALL: [PawTopShape; 2] = [PawTopShape::Capsule, PawTopShape::Notch];

    pub fn label(self) -> &'static str {
        match self {
            PawTopShape::Capsule => "胶囊态",
            PawTopShape::Notch => "刘海态",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            PawTopShape::Capsule => "悬浮在屏幕顶边下方，四角圆润，收起时是完整的胶囊。",
            PawTopShape::Notch => "贴着屏幕顶边，顶部两侧向外柔和过渡，像屏幕刘海。",
        }
    }
}

/// 播放音乐时猫爪旁精简音乐/歌词栏显示模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PawMusicBarMode {
    #[default]
    LyricOrTitle,
    SingleLineLyric,
    Hidden,
}

impl PawMusicBarMode {
    pub const ALL: [PawMusicBarMode; 3] = [
        PawMusicBarMode::LyricOrTitle,
        PawMusicBarMode::SingleLineLyric,
        PawMusicBarMode::Hidden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PawMusicBarMode::LyricOrTitle => "歌词/歌名简栏",
            PawMusicBarMode::SingleLineLyric => "纯单行歌词",
            PawMusicBarMode::Hidden => "隐藏音乐栏",
        }
    }
}

/// 百宝袋「小工具箱」专属分页配置（含最近打开的子工具与 Bolume 风格音量混音规则）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolboxConfig {
    pub last_tool: crate::assist::toolbox_data::ToolboxTool,
    pub volume: crate::assist::audio_mixer::VolumeMixerConfig,
}

impl ToolboxConfig {
    pub fn sanitize(&mut self) {
        self.volume.sanitize();
    }
}

/// 猫爪多功能面板默认与当前分页（15 个单一主题页，左右切换与圆点分页共用）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub enum PawTab {
    #[default]
    Music,
    Todo,
    Water,
    Focus,
    Sedentary,
    Weather,
    Calendar,
    Shelf,
    Clipboard,
    Mail,
    AiQuota,
    Care,
    Wireless,
    Stock,
    Toolbox,
}

impl<'de> Deserialize<'de> for PawTab {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PawTabVisitor;
        impl<'de> serde::de::Visitor<'de> for PawTabVisitor {
            type Value = PawTab;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("PawTab variant string")
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                let norm = v.trim().to_ascii_lowercase();
                Ok(match norm.as_str() {
                    "today" | "music" => PawTab::Music,
                    "todo" => PawTab::Todo,
                    "water" | "health" => PawTab::Water,
                    "focus" => PawTab::Focus,
                    "sedentary" => PawTab::Sedentary,
                    "weather" | "more" => PawTab::Weather,
                    "calendar" => PawTab::Calendar,
                    "shelf" => PawTab::Shelf,
                    "clipboard" => PawTab::Clipboard,
                    "mail" => PawTab::Mail,
                    "aiquota" | "ai_quota" | "ai-quota" | "quota" => PawTab::AiQuota,
                    "care" => PawTab::Care,
                    "wireless" | "bluetooth" | "bt" => PawTab::Wireless,
                    "stock" | "stock_watch" | "stock-watch" | "stocks" | "quote" | "行情" | "今日行情" | "股市行情" | "自选行情" => {
                        PawTab::Stock
                    }
                    "toolbox" | "tools" | "tool_box" | "tool-box" | "utility" | "小工具" | "工具" | "工具箱" | "百宝袋" => {
                        PawTab::Toolbox
                    }
                    _ => PawTab::Music,
                })
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(PawTab::ALL.get(v as usize).copied().unwrap_or(PawTab::Music))
            }
        }
        deserializer.deserialize_any(PawTabVisitor)
    }
}

impl PawTab {
    pub const ALL: [PawTab; 15] = [
        PawTab::Music,
        PawTab::Todo,
        PawTab::Water,
        PawTab::Focus,
        PawTab::Sedentary,
        PawTab::Weather,
        PawTab::Calendar,
        PawTab::Shelf,
        PawTab::Clipboard,
        PawTab::Mail,
        PawTab::AiQuota,
        PawTab::Care,
        PawTab::Wireless,
        PawTab::Stock,
        PawTab::Toolbox,
    ];

    pub const CORE_PRESET: [PawTab; 10] = [
        PawTab::Music,
        PawTab::Todo,
        PawTab::Water,
        PawTab::Focus,
        PawTab::Sedentary,
        PawTab::Weather,
        PawTab::Shelf,
        PawTab::Clipboard,
        PawTab::Wireless,
        PawTab::Toolbox,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PawTab::Music => "音乐",
            PawTab::Todo => "待办",
            PawTab::Water => "饮水",
            PawTab::Focus => "专注",
            PawTab::Sedentary => "久坐",
            PawTab::Weather => "天气",
            PawTab::Calendar => "日程",
            PawTab::Shelf => "收纳",
            PawTab::Clipboard => "剪贴板",
            PawTab::Mail => "邮箱",
            PawTab::AiQuota => "额度",
            PawTab::Care => "养宠",
            PawTab::Wireless => "无线设备",
            PawTab::Stock => "今日行情",
            PawTab::Toolbox => "小工具",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn prev(self) -> Self {
        self.prev_in(&Self::ALL)
    }

    pub fn next(self) -> Self {
        self.next_in(&Self::ALL)
    }

    pub fn prev_in(self, list: &[PawTab]) -> Self {
        if list.is_empty() {
            return self;
        }
        match list.iter().position(|&t| t == self) {
            Some(idx) => list[(idx + list.len() - 1) % list.len()],
            None => list[list.len() - 1],
        }
    }

    pub fn next_in(self, list: &[PawTab]) -> Self {
        if list.is_empty() {
            return self;
        }
        match list.iter().position(|&t| t == self) {
            Some(idx) => list[(idx + 1) % list.len()],
            None => list[0],
        }
    }
}

/// 顶部灵动胶囊可自定义排布的独立状态组件。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CapsuleWidget {
    Battery,
    Clock,
    Weather,
    AiQuota,
    Wireless,
    Music,
    Focus,
    Stock,
}

impl CapsuleWidget {
    pub const DEFAULT_ORDER: [Self; 8] = [
        Self::Battery,
        Self::Clock,
        Self::Weather,
        Self::AiQuota,
        Self::Wireless,
        Self::Music,
        Self::Focus,
        Self::Stock,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Battery => "本机电量",
            Self::Clock => "时间",
            Self::Weather => "天气",
            Self::AiQuota => "AI 额度",
            Self::Wireless => "无线设备电量",
            Self::Music => "音乐状态",
            Self::Focus => "专注",
            Self::Stock => "今日行情",
        }
    }
}

fn default_true_flag() -> bool {
    true
}

fn default_wechat_shortcut() -> String {
    "Ctrl+Alt+W".to_owned()
}

fn default_paw_panel_width_pt() -> f32 {
    420.0
}

fn default_paw_free_return_mins() -> u32 {
    3
}

fn default_paw_side_y() -> f32 {
    0.5
}

fn default_notice_api_port() -> u16 {
    47921
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReminderRoute {
    #[default]
    Recommended,
    Bag,
    Pet,
    Both,
}

impl ReminderRoute {
    pub const ALL: [Self; 4] = [Self::Recommended, Self::Bag, Self::Pet, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recommended => "按类型推荐",
            Self::Bag => "仅百宝袋",
            Self::Pet => "仅进宝",
            Self::Both => "两者都提醒",
        }
    }

    pub fn targets(self, group: ReminderGroup, pet: bool, bag: bool) -> (bool, bool) {
        match self {
            Self::Bag => (false, bag),
            Self::Pet => (pet, false),
            Self::Both => (pet, bag),
            Self::Recommended => match group {
                ReminderGroup::Messages => (false, bag),
                ReminderGroup::Health => (pet, !pet && bag),
                ReminderGroup::Calendar => (pet, bag),
                ReminderGroup::Other => (!bag && pet, bag),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderGroup {
    Messages,
    Health,
    Calendar,
    Other,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderRouting {
    pub default: ReminderRoute,
    pub messages: Option<ReminderRoute>,
    pub health: Option<ReminderRoute>,
    pub calendar: Option<ReminderRoute>,
}

impl ReminderRouting {
    pub fn route(&self, group: ReminderGroup) -> ReminderRoute {
        match group {
            ReminderGroup::Messages => self.messages,
            ReminderGroup::Health => self.health,
            ReminderGroup::Calendar => self.calendar,
            ReminderGroup::Other => None,
        }
        .unwrap_or(self.default)
    }
}

/// 小窝中可直接选择的桌宠状态。贴边和临时隐藏会暂时覆盖日常或办公。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetDisplayMode {
    #[default]
    Daily,
    Office,
    Docked,
    Hidden,
}

impl PetDisplayMode {
    pub const ALL: [Self; 4] = [Self::Daily, Self::Office, Self::Docked, Self::Hidden];

    pub fn label(self) -> &'static str {
        match self {
            Self::Daily => "日常",
            Self::Office => "办公",
            Self::Docked => "贴边",
            Self::Hidden => "隐藏",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Daily => "回到桌面，按原设定陪伴",
            Self::Office => "安静端坐，键盘随输入活动亮起",
            Self::Docked => "到上一处屏幕边缘探头",
            Self::Hidden => "临时收起，能从托盘唤回",
        }
    }
}

/// 全局用户设置（持久化于 `settings.json`）。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // 舞台与外观
    pub compact_mode: bool,
    pub office_mode: bool,
    pub office_desk_colors: OfficeDeskColors,
    pub show_bed_when_sleeping: bool,
    pub edge_dock: Option<EdgeDock>,
    pub last_edge_dock: EdgeDock,
    pub auto_edge_dock_on_drag: bool,
    pub edge_dock_anchor_px: Option<[f32; 2]>,
    pub stage_scale: f32,
    pub full_pos: Option<[f32; 2]>,
    pub compact_pos: Option<[f32; 2]>,
    pub topmost: bool,
    #[serde(default)]
    pub paw_topmost: Option<bool>,
    pub hide_in_fullscreen: bool,
    pub render_compat: bool,
    pub render_compat_reason: String,
    pub settings_theme: SettingsTheme,
    #[serde(default)]
    pub desktop_skin: DesktopSkinPreset,

    // 猫爪软垫与面板外观
    pub paw_preset: PawPreset,
    pub paw_custom_color: PawColor,
    pub paw_visibility: PawVisibility,
    pub paw_anchor_mode: PawAnchorMode,
    #[serde(default)]
    pub paw_top_shape: PawTopShape,
    pub paw_top_x: f32,
    #[serde(default)]
    pub paw_taskbar_prefer_alt: bool,
    #[allow(dead_code)]
    #[serde(default = "default_paw_side_y")]
    pub paw_side_y: f32,
    pub paw_top_monitor: Option<usize>,
    pub paw_free_monitor: Option<usize>,
    pub paw_free_rel_pos: Option<[f32; 2]>,
    pub paw_slingshot_hint_shown: bool,
    #[serde(default = "default_true_flag")]
    pub paw_emphasis_enabled: bool,
    #[serde(default = "default_true_flag")]
    pub paw_top_auto_avoid: bool,
    pub paw_top_avoid_browsers: bool,
    pub paw_top_avoid_apps: Vec<String>,
    #[serde(default = "default_paw_free_return_mins")]
    pub paw_free_return_mins: u32,
    #[serde(default = "default_paw_panel_width_pt")]
    pub paw_panel_width_pt: f32,
    #[serde(default = "default_true_flag")]
    pub paw_capsule_hover_expand: bool,
    pub paw_music_bar_mode: PawMusicBarMode,
    pub paw_reduce_motion: bool,
    pub paw_default_tab: PawTab,
    #[serde(default = "Settings::default_paw_enabled_tabs")]
    pub paw_enabled_tabs: Vec<PawTab>,
    #[serde(default = "default_true_flag")]
    pub paw_treasure_bag_events: bool,
    pub reminder_routing: ReminderRouting,

    // 宠物档案与日常自主陪伴
    pub profile: PetProfile,
    pub auto_schedule: bool,
    pub window_perch_enabled: bool,
    pub window_perch_auto: bool,
    pub window_perch_on_open: bool,
    pub offwork_remind_enabled: bool,
    pub offwork_time: String, // "HH:MM"

    // 打工人健康守护（猫窝 & 水杯）
    pub water_enabled: bool,
    pub water_goal_cups: u32,
    pub water_cup_ml: u32,
    pub water_interval_mins: u32,
    pub sedentary_enabled: bool,
    pub sedentary_mins: u32,
    pub focus_default_mins: u32,
    pub focus_break_mins: u32,
    pub quiet_lunch_enabled: bool,
    pub quiet_lunch_start: String,
    pub quiet_lunch_end: String,

    // 铲屎官专属管家 & 双城天气
    pub care_tasks: Vec<CareTask>,
    pub food: FoodTracker,
    pub weather_enabled: bool,
    pub weather_alerts_enabled: bool,
    pub office_city: String,
    #[serde(default)]
    pub office_position: Option<crate::care::GeoPosition>,
    pub home_city: String,
    #[serde(default)]
    pub home_position: Option<crate::care::GeoPosition>,

    // 歌词与日程（默认开启本地优先 + 在线多源查词并缓存，日程默认关闭网络）
    pub lyrics_enabled: bool,
    pub lyrics_network_enabled: bool,
    pub lyrics_show_translation: bool,
    pub lyrics_offset_ms: i32,
    pub lyrics_local_dir: String,
    #[serde(default)]
    pub lyrics_online_default_v2: bool,
    pub calendar_enabled: bool,
    pub calendar_network_enabled: bool,
    pub calendar_local_ics_path: String,
    pub calendar_ics_url: String,
    pub calendar_remind_mins: u32,

    // 办公轻助手 & 多角色包
    pub wechat_flash_enabled: bool,
    pub wechat_tray_open: bool,
    #[serde(default = "default_true_flag")]
    pub wechat_shortcut_enabled: bool,
    #[serde(default = "default_wechat_shortcut")]
    pub wechat_shortcut: String,
    #[serde(
        default,
        deserialize_with = "deserialize_string_set_lossy",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub messenger_disabled_clients: BTreeSet<String>,
    pub system_status_remind: bool,
    #[serde(default = "default_true_flag")]
    pub ime_switch_remind: bool,
    #[serde(default = "default_true_flag")]
    pub privacy_device_remind: bool,
    #[serde(default = "default_true_flag")]
    pub network_status_remind: bool,
    #[serde(default = "default_true_flag")]
    pub power_status_remind: bool,
    #[serde(default = "default_true_flag")]
    pub audio_output_remind: bool,
    #[serde(default = "default_true_flag")]
    pub usb_device_remind: bool,
    #[serde(default = "default_true_flag")]
    pub display_change_remind: bool,
    pub bluetooth_connection_remind: bool,
    pub bluetooth_battery_remind: bool,
    pub safe_clipboard_enabled: bool,
    pub mail_otp: crate::assist::mail_otp::MailOtpConfig,
    #[serde(default)]
    pub ai_quota: crate::assist::ai_quota::AiQuotaConfig,
    #[serde(default)]
    pub ai_sessions: crate::assist::ai_sessions::AiSessionsConfig,
    #[serde(default)]
    pub stock_watch: crate::assist::stock_watch::StockWatchConfig,
    #[serde(default)]
    pub toolbox: ToolboxConfig,
    #[serde(default)]
    pub ai_quota_tab_migrated_v1: bool,
    #[serde(default)]
    pub wireless_tab_migrated_v1: bool,
    #[serde(default)]
    pub toolbox_tab_migrated_v1: bool,
    pub active_petpack_dir: String,

    // 顶部灵动胶囊组件编排与无线设备常驻配置
    #[serde(default = "Settings::default_capsule_order")]
    pub capsule_order: Vec<CapsuleWidget>,
    #[serde(default = "default_true_flag")]
    pub capsule_show_clock: bool,
    #[serde(default)]
    pub capsule_clock_show_seconds: bool,
    #[serde(default)]
    pub capsule_clock_show_date: bool,
    #[serde(default)]
    pub capsule_clock_show_year: bool,
    #[serde(default)]
    pub capsule_clock_show_lunar: bool,
    #[serde(default)]
    pub capsule_clock_show_tz: bool,
    #[serde(default = "default_true_flag")]
    pub capsule_show_battery: bool,
    #[serde(default = "default_true_flag")]
    pub capsule_show_weather: bool,
    #[serde(default = "default_true_flag")]
    pub capsule_show_wireless: bool,
    #[serde(default = "default_true_flag")]
    pub capsule_show_ai_quota: bool,
    #[serde(default)]
    pub capsule_show_stock: bool,
    #[serde(default)]
    pub capsule_wireless_ring_only: bool,
    #[serde(default)]
    pub capsule_wireless_pinned: Vec<String>,
    #[serde(default)]
    pub capsule_wireless_only_selected: bool,

    // 插件化架构 v2 扩展域（向后兼容 v1 无损升级）
    #[serde(default = "default_legacy_schema_version")]
    pub schema_version: u32,
    #[serde(
        default,
        deserialize_with = "deserialize_plugin_configs_lossy",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub plugin_configs: BTreeMap<String, serde_json::Value>,
    #[serde(
        default,
        deserialize_with = "deserialize_string_set_lossy",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub disabled_plugins: BTreeSet<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_string_set_lossy",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub enabled_external_plugins: BTreeSet<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_opt_nonempty_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub custom_theme_pack_id: Option<String>,

    // 平台化外壳扩展（OLED 像素偏移 / 玻璃背景亮度自适应 / 主题自定义透明度与模糊 / 本地通知接口）
    #[serde(default)]
    pub oled_pixel_shift: bool,
    #[serde(default = "default_true_flag")]
    pub backdrop_luma_adapt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_skin_opacity_pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_skin_blur_override: Option<bool>,
    #[serde(default)]
    pub notice_api_enabled: bool,
    #[serde(default = "default_notice_api_port")]
    pub notice_api_port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        let today = Local::now().format("%Y-%m-%d").to_string();
        Self {
            compact_mode: false,
            office_mode: true,
            office_desk_colors: OfficeDeskColors::default(),
            show_bed_when_sleeping: false,
            edge_dock: None,
            last_edge_dock: EdgeDock::Right,
            auto_edge_dock_on_drag: true,
            edge_dock_anchor_px: None,
            stage_scale: Self::DEFAULT_STAGE_SCALE,
            full_pos: None,
            compact_pos: None,
            topmost: true,
            paw_topmost: Some(true),
            hide_in_fullscreen: true,
            render_compat: false,
            render_compat_reason: String::new(),
            settings_theme: SettingsTheme::CreamLight,
            desktop_skin: DesktopSkinPreset::MochaNight,

            paw_preset: PawPreset::default(),
            paw_custom_color: PawColor::default(),
            paw_visibility: PawVisibility::default(),
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_top_shape: PawTopShape::Capsule,
            paw_top_x: 0.5,
            paw_taskbar_prefer_alt: false,
            paw_side_y: default_paw_side_y(),
            paw_top_monitor: None,
            paw_free_monitor: None,
            paw_free_rel_pos: None,
            paw_slingshot_hint_shown: false,
            paw_emphasis_enabled: true,
            paw_top_auto_avoid: true,
            paw_top_avoid_browsers: true,
            paw_top_avoid_apps: Vec::new(),
            paw_free_return_mins: default_paw_free_return_mins(),
            paw_panel_width_pt: default_paw_panel_width_pt(),
            paw_capsule_hover_expand: true,
            paw_music_bar_mode: PawMusicBarMode::default(),
            paw_reduce_motion: false,
            paw_default_tab: PawTab::default(),
            paw_enabled_tabs: Self::default_paw_enabled_tabs(),
            paw_treasure_bag_events: true,
            reminder_routing: ReminderRouting::default(),

            profile: PetProfile::default(),
            auto_schedule: true,
            window_perch_enabled: true,
            window_perch_auto: false,
            window_perch_on_open: true,
            offwork_remind_enabled: true,
            offwork_time: "18:00".to_string(),

            water_enabled: true,
            water_goal_cups: 8,
            water_cup_ml: 250,
            water_interval_mins: 60,
            sedentary_enabled: true,
            sedentary_mins: 60,
            focus_default_mins: 25,
            focus_break_mins: 5,
            quiet_lunch_enabled: true,
            quiet_lunch_start: "12:00".to_string(),
            quiet_lunch_end: "13:30".to_string(),

            care_tasks: default_care_tasks(&today),
            food: FoodTracker::default(),
            weather_enabled: true,
            weather_alerts_enabled: true,
            office_city: String::new(),
            office_position: None,
            home_city: String::new(),
            home_position: None,

            lyrics_enabled: true,
            lyrics_network_enabled: true,
            lyrics_show_translation: true,
            lyrics_offset_ms: 0,
            lyrics_local_dir: String::new(),
            lyrics_online_default_v2: true,
            calendar_enabled: false,
            calendar_network_enabled: false,
            calendar_local_ics_path: String::new(),
            calendar_ics_url: String::new(),
            calendar_remind_mins: 10,

            wechat_flash_enabled: true,
            wechat_tray_open: true,
            wechat_shortcut_enabled: true,
            wechat_shortcut: default_wechat_shortcut(),
            messenger_disabled_clients: BTreeSet::new(),
            system_status_remind: true,
            ime_switch_remind: true,
            privacy_device_remind: true,
            network_status_remind: true,
            power_status_remind: true,
            audio_output_remind: true,
            usb_device_remind: true,
            display_change_remind: true,
            bluetooth_connection_remind: true,
            bluetooth_battery_remind: true,
            safe_clipboard_enabled: true,
            mail_otp: crate::assist::mail_otp::MailOtpConfig::default(),
            ai_quota: crate::assist::ai_quota::AiQuotaConfig::default(),
            ai_sessions: crate::assist::ai_sessions::AiSessionsConfig::default(),
            stock_watch: crate::assist::stock_watch::StockWatchConfig::default(),
            toolbox: ToolboxConfig::default(),
            ai_quota_tab_migrated_v1: true,
            wireless_tab_migrated_v1: true,
            toolbox_tab_migrated_v1: true,
            active_petpack_dir: String::new(),
            capsule_order: Self::default_capsule_order(),
            capsule_show_clock: true,
            capsule_clock_show_seconds: false,
            capsule_clock_show_date: false,
            capsule_clock_show_year: false,
            capsule_clock_show_lunar: false,
            capsule_clock_show_tz: false,
            capsule_show_battery: true,
            capsule_show_weather: true,
            capsule_show_wireless: true,
            capsule_show_ai_quota: true,
            capsule_show_stock: false,
            capsule_wireless_ring_only: false,
            capsule_wireless_pinned: Vec::new(),
            capsule_wireless_only_selected: false,
            schema_version: SETTINGS_SCHEMA_VERSION,
            plugin_configs: BTreeMap::new(),
            disabled_plugins: BTreeSet::new(),
            enabled_external_plugins: BTreeSet::new(),
            custom_theme_pack_id: None,
            oled_pixel_shift: false,
            backdrop_luma_adapt: true,
            desktop_skin_opacity_pct: None,
            desktop_skin_blur_override: None,
            notice_api_enabled: false,
            notice_api_port: default_notice_api_port(),
        }
    }
}

impl Settings {
    pub fn messenger_client_enabled(&self, client: crate::assist::MessengerClient) -> bool {
        !self.messenger_disabled_clients.contains(client.id())
    }

    pub fn set_messenger_client_enabled(
        &mut self,
        client: crate::assist::MessengerClient,
        enabled: bool,
    ) {
        if enabled {
            self.messenger_disabled_clients.remove(client.id());
        } else {
            self.messenger_disabled_clients.insert(client.id().to_string());
        }
    }

    pub fn enabled_messenger_clients(&self) -> Vec<crate::assist::MessengerClient> {
        crate::assist::MessengerClient::ALL
            .into_iter()
            .filter(|&c| self.messenger_client_enabled(c))
            .collect()
    }
    pub const LYRICS_OFFSET_MS_RANGE: std::ops::RangeInclusive<i32> = -15_000..=15_000;
    pub const LYRICS_OFFSET_STEP_MS: i32 = 100;

    pub const STAGE_SCALE_RANGE: std::ops::RangeInclusive<i32> = 40..=125;
    pub const STAGE_SCALE_STEP: i32 = 5;
    pub const DEFAULT_STAGE_SCALE: f32 = 0.80;

    pub fn pet_display_mode(&self) -> PetDisplayMode {
        if self.edge_dock.is_some() {
            PetDisplayMode::Docked
        } else if self.office_mode {
            PetDisplayMode::Office
        } else {
            PetDisplayMode::Daily
        }
    }

    pub(crate) fn reminder_targets(&self, group: ReminderGroup, pet: bool, bag: bool) -> (bool, bool) {
        let route = self.reminder_routing.route(group);
        if route == ReminderRoute::Recommended && bag && self.pet_display_mode() == PetDisplayMode::Office {
            (false, true)
        } else {
            route.targets(group, pet, bag)
        }
    }

    pub fn stage_scale_percent(&self) -> i32 {
        (self.stage_scale * 100.0).round() as i32
    }

    pub fn set_stage_scale_percent(&mut self, percent: i32) -> bool {
        let range = Self::STAGE_SCALE_RANGE;
        let scale = percent.clamp(*range.start(), *range.end()) as f32 / 100.0;
        if self.stage_scale == scale {
            return false;
        }
        self.stage_scale = scale;
        true
    }

    pub fn default_paw_enabled_tabs() -> Vec<PawTab> {
        PawTab::CORE_PRESET.to_vec()
    }

    pub fn default_capsule_order() -> Vec<CapsuleWidget> {
        CapsuleWidget::DEFAULT_ORDER.to_vec()
    }

    pub fn effective_capsule_order(&self) -> Vec<CapsuleWidget> {
        let mut out = Vec::with_capacity(CapsuleWidget::DEFAULT_ORDER.len());
        for &w in &self.capsule_order {
            if !out.contains(&w) {
                out.push(w);
            }
        }
        for &w in &CapsuleWidget::DEFAULT_ORDER {
            if !out.contains(&w) {
                out.push(w);
            }
        }
        out
    }

    pub fn effective_paw_enabled_tabs(&self) -> Vec<PawTab> {
        let mut out = Vec::with_capacity(self.paw_enabled_tabs.len());
        for &t in &self.paw_enabled_tabs {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        if out.is_empty() {
            vec![PawTab::Music]
        } else {
            out
        }
    }

    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Self {
        Self::load_with_first_run().0
    }

    /// 读取设置并区分「全新首次安装」（磁盘上尚无 `settings.json`）与后续启动/老用户升级。
    /// 首次安装会立刻将默认配置落盘，确保仅在首次安装启动时自动打开设置概览页，后续重启不再重复弹出。
    pub fn load_with_first_run() -> (Self, bool) {
        let p = Self::path();
        let (s, should_save, is_first_run) = Self::load_from_path_with_first_run(&p);
        if should_save {
            let _ = s.save_checked();
        }
        (s, is_first_run)
    }

    #[cfg(test)]
    fn load_from_path(p: &std::path::Path) -> (Self, bool) {
        let (s, should_save, _) = Self::load_from_path_with_first_run(p);
        (s, should_save)
    }

    fn load_from_path_with_first_run(p: &std::path::Path) -> (Self, bool, bool) {
        if !p.exists() {
            let mut s = Self::default();
            s.sanitize();
            return (s, true, true);
        }
        let Ok(bytes) = std::fs::read(p) else {
            let mut s = Self::default();
            s.sanitize();
            return (s, false, false);
        };
        let mut s: Self = match serde_json::from_slice(&bytes) {
            Ok(parsed) => parsed,
            Err(_) => {
                if !bytes.is_empty() {
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let file_name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("settings.json");
                    let backup = p.with_file_name(format!("{file_name}.corrupt-{ts}.bak"));
                    let _ = std::fs::write(&backup, &bytes);
                }
                Self::default()
            }
        };
        let mut migrated = s.migrate_legacy();
        if let Some(active_dir) = p.parent() {
            migrated |= s.remap_legacy_data_paths(active_dir);
        }
        s.sanitize();
        (s, migrated, false)
    }

    /// 当用户数据目录由 `%APPDATA%\Peeko` 迁移至 `%APPDATA%\Pawkit` 后，
    /// 自动重写仍指向旧目录的角色包、歌词目录与本地日历路径，确保升级零断链。
    fn remap_legacy_data_paths(&mut self, active_data_dir: &std::path::Path) -> bool {
        let mut changed = false;
        for field in [
            &mut self.active_petpack_dir,
            &mut self.lyrics_local_dir,
            &mut self.calendar_local_ics_path,
        ] {
            if let Some(remapped) =
                pawkit_core::fs_util::remap_legacy_data_path(field, active_data_dir)
            {
                *field = remapped;
                changed = true;
            }
        }
        changed
    }

    pub fn paw_is_topmost(&self) -> bool {
        self.paw_topmost.unwrap_or(self.topmost)
    }

    /// 将共用的置顶设置拆成两项，并保留一次性歌词默认设置与全开页签升级迁移。
    pub fn migrate_legacy(&mut self) -> bool {
        let migrated_topmost = self.paw_topmost.is_none();
        self.paw_topmost.get_or_insert(self.topmost);
        let mut migrated_lyrics = false;
        if !self.lyrics_online_default_v2 {
            self.lyrics_online_default_v2 = true;
            if self.lyrics_enabled {
                self.lyrics_network_enabled = true;
                self.lyrics_show_translation = true;
            }
            migrated_lyrics = true;
        }
        let mut migrated_ai_tab = false;
        if !self.ai_quota_tab_migrated_v1 {
            self.ai_quota_tab_migrated_v1 = true;
            migrated_ai_tab = true;
            if self.paw_enabled_tabs.len() == 11
                && !self.paw_enabled_tabs.contains(&PawTab::AiQuota)
            {
                self.paw_enabled_tabs.push(PawTab::AiQuota);
            }
        }
        let mut migrated_wireless_tab = false;
        if !self.wireless_tab_migrated_v1 {
            self.wireless_tab_migrated_v1 = true;
            migrated_wireless_tab = true;
            if self.paw_enabled_tabs.len() == 12
                && !self.paw_enabled_tabs.contains(&PawTab::Wireless)
            {
                self.paw_enabled_tabs.push(PawTab::Wireless);
            }
        }
        let mut migrated_toolbox_tab = false;
        if !self.toolbox_tab_migrated_v1 {
            self.toolbox_tab_migrated_v1 = true;
            migrated_toolbox_tab = true;
            if !self.paw_enabled_tabs.contains(&PawTab::Toolbox) {
                self.paw_enabled_tabs.push(PawTab::Toolbox);
            }
        }
        let migrated_schema_v2 = self.schema_version < SETTINGS_SCHEMA_VERSION;
        if migrated_schema_v2 {
            self.schema_version = SETTINGS_SCHEMA_VERSION;
        }
        migrated_topmost
            || migrated_lyrics
            || migrated_ai_tab
            || migrated_wireless_tab
            || migrated_toolbox_tab
            || migrated_schema_v2
    }

    /// 归一化/钳制数值字段，确保旧配置或手工编辑配置不会产生越界值。
    pub fn sanitize(&mut self) {
        self.stage_scale = if self.stage_scale.is_finite() {
            let range = Self::STAGE_SCALE_RANGE;
            self.stage_scale.clamp(*range.start() as f32 / 100.0, *range.end() as f32 / 100.0)
        } else {
            Self::DEFAULT_STAGE_SCALE
        };
        self.water_goal_cups = self.water_goal_cups.clamp(1, 24);
        self.water_interval_mins = self.water_interval_mins.clamp(15, 240);
        self.sedentary_mins = self.sedentary_mins.clamp(20, 240);
        self.focus_default_mins = self.focus_default_mins.clamp(5, 120);
        self.focus_break_mins = self.focus_break_mins.clamp(1, 60);
        self.paw_top_x = if self.paw_top_x.is_finite() {
            self.paw_top_x.clamp(0.03, 0.97)
        } else {
            0.5
        };
        self.paw_side_y = if self.paw_side_y.is_finite() {
            self.paw_side_y.clamp(0.15, 0.85)
        } else {
            0.5
        };
        if self.notice_api_port < 1024 {
            self.notice_api_port = default_notice_api_port();
        }
        self.paw_free_return_mins = self.paw_free_return_mins.min(30);
        self.paw_panel_width_pt = if self.paw_panel_width_pt.is_finite() {
            self.paw_panel_width_pt.clamp(360.0, 520.0)
        } else {
            default_paw_panel_width_pt()
        };
        if let Some(pos) = self.paw_free_rel_pos {
            if pos[0].is_finite() && pos[1].is_finite() {
                self.paw_free_rel_pos = Some([pos[0].clamp(0.02, 0.98), pos[1].clamp(0.04, 0.96)]);
            } else {
                self.paw_free_rel_pos = None;
            }
        }
        let lyric_range = Self::LYRICS_OFFSET_MS_RANGE;
        self.lyrics_offset_ms = self.lyrics_offset_ms.clamp(*lyric_range.start(), *lyric_range.end());
        self.calendar_remind_mins = self.calendar_remind_mins.clamp(0, 60);
        self.ai_quota.sanitize();
        self.ai_sessions.sanitize();
        self.toolbox.sanitize();
        self.paw_enabled_tabs = self.effective_paw_enabled_tabs();
        if !self.paw_enabled_tabs.contains(&self.paw_default_tab) {
            self.paw_default_tab = self.paw_enabled_tabs[0];
        }
        self.capsule_order = self.effective_capsule_order();
        let mut pinned_dedup = Vec::with_capacity(self.capsule_wireless_pinned.len().min(2));
        for id in &self.capsule_wireless_pinned {
            let trimmed = id.trim();
            if !trimmed.is_empty() && !pinned_dedup.iter().any(|existing| existing == trimmed) {
                pinned_dedup.push(trimmed.to_owned());
                if pinned_dedup.len() >= 2 {
                    break;
                }
            }
        }
        self.capsule_wireless_pinned = pinned_dedup;
        self.plugin_configs.retain(|k, _| !k.trim().is_empty());
        self.disabled_plugins.retain(|k| !k.trim().is_empty());
        self.enabled_external_plugins
            .retain(|k| !k.trim().is_empty());
        self.custom_theme_pack_id = self
            .custom_theme_pack_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        self.desktop_skin_opacity_pct = self.desktop_skin_opacity_pct.map(|v| v.clamp(45, 100));
    }

    pub fn effective_paw_color(&self) -> PawColor {
        match self.paw_preset {
            PawPreset::Custom => self.paw_custom_color,
            preset => preset.base_color(),
        }
    }

    pub fn save(&self) {
        let _ = self.save_checked();
    }

    pub fn save_checked(&self) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| format!("序列化设置失败：{e}"))?;
        atomic_write(&Self::path(), &bytes).map_err(|e| format!("写入设置文件失败：{e}"))
    }

    /// 构造可跨设备迁移的便携配置快照（剔除仅属当前屏幕/显卡环境的临时坐标与诊断信息，绝不含密码/API 密钥）。
    pub fn export_portable_bundle(
        &self,
        now: chrono::DateTime<chrono::Local>,
        local_calendar_json: Option<serde_json::Value>,
    ) -> ConfigBackupBundle {
        let mut portable = self.clone();
        portable.full_pos = None;
        portable.compact_pos = None;
        portable.edge_dock_anchor_px = None;
        portable.paw_top_monitor = None;
        portable.paw_free_monitor = None;
        portable.render_compat_reason.clear();
        portable.sanitize();
        ConfigBackupBundle {
            format: CONFIG_BACKUP_FORMAT.to_owned(),
            version: CONFIG_BACKUP_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            exported_at: now.to_rfc3339(),
            settings: portable,
            local_calendar_json,
        }
    }

    pub fn parse_hhmm(s: &str) -> Option<u16> {
        pawkit_core::fs_util::parse_hhmm(s)
    }

    pub fn in_quiet_lunch(&self, hour: u32, minute: u32) -> bool {
        if !self.quiet_lunch_enabled {
            return false;
        }
        let Some(start) = Self::parse_hhmm(&self.quiet_lunch_start) else {
            return false;
        };
        let Some(end) = Self::parse_hhmm(&self.quiet_lunch_end) else {
            return false;
        };
        let now = (hour * 60 + minute) as u16;
        if start <= end {
            now >= start && now < end
        } else {
            now >= start || now < end
        }
    }
}

pub const CONFIG_BACKUP_FORMAT: &str = "pawkit-config-backup";
pub const CONFIG_BACKUP_VERSION: u32 = 1;
pub const MAX_CONFIG_IMPORT_BYTES: usize = 4 * 1024 * 1024;

/// 跨设备迁移用的自包含配置备份结构（纯配置与本地日程，绝不含凭据管理器中的密码与 API 密钥）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigBackupBundle {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub exported_at: String,
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_calendar_json: Option<serde_json::Value>,
}

/// 将当前用户配置（以及可选的本机日程 `local-calendar.json`）原子导出到指定 JSON 文件。
pub fn export_config_bundle_to_path(
    settings: &Settings,
    dest: &std::path::Path,
    now: chrono::DateTime<chrono::Local>,
) -> Result<(), String> {
    let local_cal_path = config_dir().join("local-calendar.json");
    let local_calendar_json = std::fs::read(&local_cal_path)
        .ok()
        .filter(|b| b.len() <= 1024 * 1024)
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let bundle = settings.export_portable_bundle(now, local_calendar_json);
    let bytes =
        serde_json::to_vec_pretty(&bundle).map_err(|e| format!("序列化配置备份失败：{e}"))?;
    atomic_write(dest, &bytes).map_err(|e| format!("写入导出文件失败：{e}"))
}

/// 校验并解析配置导入内容：同时兼容标准 `ConfigBackupBundle` 与直接导入的原始 `settings.json`。
pub fn import_config_bundle_from_bytes(
    raw: &[u8],
) -> Result<(Settings, Option<serde_json::Value>), String> {
    if raw.is_empty() {
        return Err("配置文件为空".into());
    }
    if raw.len() > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    let body = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    let root: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("配置文件 JSON 格式无效：{e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("所选文件不是有效的小兜配置文件".into());
    };

    let (mut settings, local_calendar_json) =
        if obj.get("format").and_then(|v| v.as_str()) == Some(CONFIG_BACKUP_FORMAT) {
            let bundle: ConfigBackupBundle = serde_json::from_value(root)
                .map_err(|e| format!("解析小兜配置备份失败：{e}"))?;
            if bundle.version == 0 || bundle.version > CONFIG_BACKUP_VERSION {
                return Err(format!(
                    "备份格式版本 v{} 高于当前客户端支持上限，请先升级小兜",
                    bundle.version
                ));
            }
            (bundle.settings, bundle.local_calendar_json)
        } else {
            let looks_like_settings = [
                "desktop_skin",
                "paw_anchor_mode",
                "capsule_order",
                "paw_enabled_tabs",
                "profile",
                "ai_quota",
                "stock_watch",
                "schema_version",
            ]
            .iter()
            .any(|k| obj.contains_key(*k));
            if !looks_like_settings {
                return Err("所选 JSON 文件不是有效的小兜配置备份".into());
            }
            let parsed: Settings = serde_json::from_value(root)
                .map_err(|e| format!("解析原始设置文件失败：{e}"))?;
            (parsed, None)
        };

    settings.migrate_legacy();
    settings.full_pos = None;
    settings.compact_pos = None;
    settings.edge_dock_anchor_px = None;
    settings.paw_top_monitor = None;
    settings.paw_free_monitor = None;
    settings.render_compat_reason.clear();
    if !settings.lyrics_local_dir.is_empty()
        && !std::path::Path::new(&settings.lyrics_local_dir).is_dir()
    {
        settings.lyrics_local_dir.clear();
    }
    if !settings.calendar_local_ics_path.is_empty()
        && !std::path::Path::new(&settings.calendar_local_ics_path).is_file()
    {
        settings.calendar_local_ics_path.clear();
    }
    settings.sanitize();
    Ok((settings, local_calendar_json))
}

pub fn import_config_bundle_from_path(
    src: &std::path::Path,
) -> Result<(Settings, Option<serde_json::Value>), String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("无法访问所选配置文件：{e}"))?;
    if !meta.is_file() {
        return Err("请选择有效的配置文件".into());
    }
    if meta.len() as usize > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    let bytes = std::fs::read(src).map_err(|e| format!("读取配置文件失败：{e}"))?;
    import_config_bundle_from_bytes(&bytes)
}

/// 在覆盖导入配置前自动把本机现有 `settings.json` 留存到 `backups/` 目录，方便随时回滚。
pub fn backup_current_settings_before_import(now: chrono::DateTime<chrono::Local>) -> Option<PathBuf> {
    let src = Settings::path();
    let bytes = std::fs::read(&src).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let dir = config_dir().join("backups");
    let _ = std::fs::create_dir_all(&dir);
    let dest = dir.join(format!(
        "settings-before-import-{}.json",
        now.format("%Y%m%d-%H%M%S")
    ));
    atomic_write(&dest, &bytes).ok()?;
    Some(dest)
}

/// 生成稳定的全局唯一待办 ID（毫秒十六进制 + 进程内原子递增序号）。
pub fn generate_todo_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("todo-{millis:x}-{seq}")
}

/// 职场常用定时待办一键预设（仅定时提醒，不含周报生成）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoPreset {
    /// 上下班打卡（工作日 上班时间 + 下班时间，持续催办）
    WorkClockInOut,
    /// 周五交周报（每周五 16:30，持续催办）
    FridayWeeklyReport,
}

/// 轻量待办事项（支持 7 位星期重复掩码、可选定时提醒与持续温和催办，跨天纯函数恢复）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TodoItem {
    #[serde(default)]
    pub id: String,
    pub text: String,
    /// 0 = 单次；bit 0..6 = 周一..周日
    #[serde(default)]
    pub repeat_mask: u8,
    #[serde(default)]
    pub done_once: bool,
    #[serde(default)]
    pub done_on: Option<String>,
    /// 可选定时提醒时刻（"HH:MM"，24 小时制）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_time: Option<String>,
    /// 到点未完成时是否持续挂胶囊/百宝袋并周期温和催办，直到当天勾选完成
    #[serde(default)]
    pub nag_until_done: bool,
}

impl TodoItem {
    pub fn new(text: String, repeat_mask: u8) -> Self {
        Self::new_scheduled(text, repeat_mask, None, false)
    }

    pub fn new_scheduled(
        text: String,
        repeat_mask: u8,
        remind_time: Option<String>,
        nag_until_done: bool,
    ) -> Self {
        let normalized_time = remind_time
            .as_deref()
            .and_then(Settings::parse_hhmm)
            .map(|m| format!("{:02}:{:02}", m / 60, m % 60));
        let nag = normalized_time.is_some() && nag_until_done;
        Self {
            id: generate_todo_id(),
            text,
            repeat_mask: repeat_mask & 0b0111_1111,
            done_once: false,
            done_on: None,
            remind_time: normalized_time,
            nag_until_done: nag,
        }
    }

    pub fn normalized_remind_time(&self) -> Option<String> {
        self.remind_minutes()
            .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
    }

    pub fn remind_minutes(&self) -> Option<u16> {
        self.remind_time.as_deref().and_then(Settings::parse_hhmm)
    }

    pub fn is_due_undone(&self, today: NaiveDate, today_str: &str, now_minutes: u16) -> bool {
        if !self.scheduled_on(today) || self.is_done(today_str) {
            return false;
        }
        self.remind_minutes()
            .is_some_and(|target| now_minutes >= target)
    }

    pub fn is_repeating(&self) -> bool {
        self.repeat_mask != 0
    }

    pub fn schedule_label(&self) -> String {
        let m = self.repeat_mask & 0b0111_1111;
        match m {
            0 => "单次".into(),
            0b0111_1111 => "每天".into(),
            0b0001_1111 => "工作日".into(),
            0b0110_0000 => "周末".into(),
            _ => {
                const NAMES: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
                let parts: Vec<&str> = (0..7)
                    .filter(|b| (m & (1 << b)) != 0)
                    .map(|b| NAMES[b])
                    .collect();
                format!("周{}", parts.join("·"))
            }
        }
    }

    pub fn scheduled_on(&self, date: NaiveDate) -> bool {
        if !self.is_repeating() {
            return true;
        }
        let bit = date.weekday().num_days_from_monday() as u8;
        (self.repeat_mask & (1 << bit)) != 0
    }

    pub fn is_done(&self, today_str: &str) -> bool {
        if self.is_repeating() {
            self.done_on.as_deref() == Some(today_str)
        } else {
            self.done_once
        }
    }

    pub fn toggle(&mut self, today_str: &str) {
        if self.is_repeating() {
            if self.done_on.as_deref() == Some(today_str) {
                self.done_on = None;
            } else {
                self.done_on = Some(today_str.to_string());
            }
        } else {
            self.done_once = !self.done_once;
        }
    }
}

/// 可在每日状态中受控持久化并在过期后自动失效的轻量提醒种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersistedReminderKind {
    Water,
    Sedentary,
    Care,
    Todo,
}

/// 提醒生命周期状态（短气泡消失只代表弹窗结束，不代表用户已完成或忽略）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersistedReminderState {
    Pending,
    Presented,
    Snoozed,
    Acknowledged,
    Dismissed,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedReminder {
    pub id: String,
    pub kind: PersistedReminderKind,
    pub state: PersistedReminderState,
    pub summary: String,
    pub created_unix: i64,
    pub expires_unix: i64,
    pub snooze_until_unix: Option<i64>,
    pub care_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_id: Option<String>,
}

impl Default for PersistedReminder {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: String::new(),
            created_unix: 0,
            expires_unix: 0,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: None,
        }
    }
}

/// 每日陪伴统计与毛线球置物架数据（持久化于 `daily-state.json`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyState {
    pub today: String,
    pub water_cups: u32,
    pub water_hours: [u32; 24],
    pub stretch_breaks: u32,
    pub focus_sessions: u32,
    pub focus_minutes: u32,
    pub pet_strokes: u32,
    pub pet_meals_today: u32,
    pub pet_drinks_today: u32,
    pub companion_days: u32,
    /// 今日连续久坐已累计秒数（热更新/短重启自动续接，避免更新后久坐计时清零）。
    pub sedentary_secs: f64,
    /// 距离上次喝水或喝水提醒已过秒数（热更新/短重启自动续接）。
    pub water_elapsed_secs: f64,
    /// 最近一次落盘健康计时器的 Unix 秒时间戳。
    pub timers_saved_unix: i64,
    pub todos: Vec<TodoItem>,
    pub shelf_files: Vec<PathBuf>,
    pub reminders: Vec<PersistedReminder>,
}

pub(crate) enum TodoEdit {
    Toggle(usize),
    Remove(usize),
    Update {
        index: usize,
        text: String,
        repeat_mask: u8,
        remind_time: Option<String>,
        nag_until_done: bool,
    },
}

impl DailyState {
    fn prune_todo_reminders_for_id(&mut self, todo_id: &str) -> bool {
        let todo_id = todo_id.trim();
        if todo_id.is_empty() {
            return false;
        }
        let expected_rem_id = format!("todo-due-{todo_id}");
        let before = self.reminders.len();
        self.reminders.retain(|r| {
            !(r.kind == PersistedReminderKind::Todo
                && (r.todo_id.as_deref() == Some(todo_id) || r.id == expected_rem_id))
        });
        self.reminders.len() != before
    }

    pub fn add_todo_item(&mut self, mut item: TodoItem) {
        let trimmed = item.text.trim();
        if trimmed.is_empty() {
            return;
        }
        item.text = trimmed.to_owned();
        item.repeat_mask &= 0b0111_1111;
        item.remind_time = item.normalized_remind_time();
        if item.remind_time.is_none() {
            item.nag_until_done = false;
        }
        let trimmed_id = item.id.trim().to_owned();
        if trimmed_id.is_empty() || self.todos.iter().any(|existing| existing.id == trimmed_id) {
            let mut next_id = generate_todo_id();
            while self.todos.iter().any(|existing| existing.id == next_id) {
                next_id = generate_todo_id();
            }
            item.id = next_id;
        } else {
            item.id = trimmed_id;
        }
        self.todos.push(item);
        self.save();
    }

    pub fn complete_todo_by_id(&mut self, id: &str, today_str: &str) -> Option<String> {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        let title = {
            let item = self.todos.iter_mut().find(|t| t.id == id)?;
            if item.is_repeating() {
                item.done_on = Some(today_str.to_owned());
            } else {
                item.done_once = true;
            }
            item.text.clone()
        };
        self.prune_todo_reminders_for_id(id);
        self.save();
        Some(title)
    }

    pub fn apply_workplace_todo_preset(
        &mut self,
        preset: TodoPreset,
        work_start: &str,
        offwork_time: &str,
    ) -> usize {
        let normalize_or = |raw: &str, fallback: &str| -> String {
            Settings::parse_hhmm(raw.trim())
                .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                .unwrap_or_else(|| fallback.to_owned())
        };
        let mut to_add = Vec::new();
        match preset {
            TodoPreset::WorkClockInOut => {
                let start = normalize_or(work_start, "09:00");
                let end = normalize_or(offwork_time, "18:00");
                if !self.todos.iter().any(|t| t.text.trim() == "上班打卡") {
                    to_add.push(TodoItem::new_scheduled(
                        "上班打卡".to_owned(),
                        0b0001_1111,
                        Some(start),
                        true,
                    ));
                }
                if !self.todos.iter().any(|t| t.text.trim() == "下班打卡") {
                    to_add.push(TodoItem::new_scheduled(
                        "下班打卡".to_owned(),
                        0b0001_1111,
                        Some(end),
                        true,
                    ));
                }
            }
            TodoPreset::FridayWeeklyReport => {
                if !self
                    .todos
                    .iter()
                    .any(|t| matches!(t.text.trim(), "周五交周报" | "提交周报"))
                {
                    to_add.push(TodoItem::new_scheduled(
                        "周五交周报".to_owned(),
                        0b0001_0000,
                        Some("16:30".to_owned()),
                        true,
                    ));
                }
            }
        }

        let added = to_add.len();
        for mut item in to_add {
            while item.id.trim().is_empty()
                || self.todos.iter().any(|existing| existing.id == item.id)
            {
                item.id = generate_todo_id();
            }
            self.todos.push(item);
        }
        if added > 0 {
            self.save();
        }
        added
    }

    pub(crate) fn add_todo(&mut self, draft: &mut String, repeat_mask: u8) -> bool {
        let text = draft.trim();
        if text.is_empty() {
            return false;
        }
        self.add_todo_item(TodoItem::new(text.to_owned(), repeat_mask));
        draft.clear();
        true
    }

    pub(crate) fn edit_todos(
        &mut self,
        today: &str,
        edits: impl IntoIterator<Item = TodoEdit>,
    ) {
        let mut changed = false;
        for edit in edits {
            match edit {
                TodoEdit::Toggle(index) => {
                    if let Some(item) = self.todos.get_mut(index) {
                        item.toggle(today);
                        let done_now = item.is_done(today);
                        let todo_id = item.id.clone();
                        if done_now {
                            self.prune_todo_reminders_for_id(&todo_id);
                        }
                        changed = true;
                    }
                }
                TodoEdit::Remove(index) if index < self.todos.len() => {
                    let removed = self.todos.remove(index);
                    self.prune_todo_reminders_for_id(&removed.id);
                    changed = true;
                }
                TodoEdit::Remove(_) => {}
                TodoEdit::Update {
                    index,
                    text,
                    repeat_mask,
                    remind_time,
                    nag_until_done,
                } => {
                    if let Some(item) = self.todos.get_mut(index) {
                        let text = text.trim();
                        let repeat_mask = repeat_mask & 0b0111_1111;
                        let normalized_time = remind_time
                            .as_deref()
                            .and_then(Settings::parse_hhmm)
                            .map(|m| format!("{:02}:{:02}", m / 60, m % 60));
                        let effective_nag = normalized_time.is_some() && nag_until_done;
                        if !text.is_empty()
                            && (item.text != text
                                || item.repeat_mask != repeat_mask
                                || item.remind_time != normalized_time
                                || item.nag_until_done != effective_nag)
                        {
                            let was_done = item.is_done(today);
                            if item.is_repeating() != (repeat_mask != 0) {
                                item.done_once = repeat_mask == 0 && was_done;
                                item.done_on =
                                    (repeat_mask != 0 && was_done).then(|| today.to_owned());
                            }
                            let time_changed = item.remind_time != normalized_time;
                            let todo_id = item.id.clone();
                            item.text = text.to_owned();
                            item.repeat_mask = repeat_mask;
                            item.remind_time = normalized_time.clone();
                            item.nag_until_done = effective_nag;
                            if normalized_time.is_none() || time_changed {
                                self.prune_todo_reminders_for_id(&todo_id);
                            } else if let Some(rt) = &normalized_time {
                                let expected_rem_id = format!("todo-due-{todo_id}");
                                for rem in &mut self.reminders {
                                    if rem.kind == PersistedReminderKind::Todo
                                        && (rem.todo_id.as_deref() == Some(todo_id.as_str())
                                            || rem.id == expected_rem_id)
                                    {
                                        rem.summary = format!("{text} · {rt}");
                                    }
                                }
                            }
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            self.save();
        }
    }

    pub fn path() -> PathBuf {
        config_dir().join("daily-state.json")
    }

    fn last_good_path(path: &std::path::Path) -> PathBuf {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("daily-state");
        path.with_file_name(format!("{stem}.last-good.json"))
    }

    fn preserve_corrupt_backup(path: &std::path::Path, bytes: &[u8]) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("daily-state.json");
        let mut backup = path.with_file_name(format!("{file_name}.corrupt-{ts}.bak"));
        if backup.exists() {
            for seq in 1u32..=1000 {
                let candidate =
                    path.with_file_name(format!("{file_name}.corrupt-{ts}-{seq}.bak"));
                if !candidate.exists() {
                    backup = candidate;
                    break;
                }
            }
        }
        let _ = std::fs::write(&backup, bytes);
    }

    fn sanitize_loaded(&mut self) {
        if !self.sedentary_secs.is_finite() || self.sedentary_secs < 0.0 {
            self.sedentary_secs = 0.0;
        }
        if !self.water_elapsed_secs.is_finite() || self.water_elapsed_secs < 0.0 {
            self.water_elapsed_secs = 0.0;
        }
        let mut seen_ids = BTreeSet::new();
        for (idx, item) in self.todos.iter_mut().enumerate() {
            item.repeat_mask &= 0b0111_1111;
            item.remind_time = item.normalized_remind_time();
            if item.remind_time.is_none() {
                item.nag_until_done = false;
            }
            let trimmed = item.id.trim().to_owned();
            if trimmed.is_empty() || !seen_ids.insert(trimmed.clone()) {
                let mut candidate = format!("todo-legacy-{idx}");
                let mut suffix = 1usize;
                while !seen_ids.insert(candidate.clone()) {
                    candidate = format!("todo-legacy-{idx}-{suffix}");
                    suffix += 1;
                }
                item.id = candidate;
            } else {
                item.id = trimmed;
            }
        }
        let today = self.today.clone();
        let valid_todos: BTreeMap<String, bool> = self
            .todos
            .iter()
            .map(|t| {
                let is_done = if t.is_repeating() {
                    !today.is_empty() && t.is_done(&today)
                } else {
                    t.done_once
                };
                (t.id.clone(), is_done)
            })
            .collect();
        self.reminders.retain(|r| {
            if r.kind != PersistedReminderKind::Todo {
                return true;
            }
            let tid = r
                .todo_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| r.id.strip_prefix("todo-due-").filter(|s| !s.trim().is_empty()));
            match tid.and_then(|id| valid_todos.get(id)) {
                Some(&is_done_today) => !is_done_today,
                None => false,
            }
        });
    }

    fn try_load_last_good(path: &std::path::Path) -> Option<Self> {
        let backup_path = Self::last_good_path(path);
        let bytes = std::fs::read(&backup_path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let mut parsed = serde_json::from_slice::<Self>(&bytes).ok()?;
        if parsed.today.trim().is_empty() {
            return None;
        }
        parsed.sanitize_loaded();
        Some(parsed)
    }

    pub fn load(today_str: &str) -> Self {
        Self::load_from_path(&Self::path(), today_str)
    }

    fn load_from_path(path: &std::path::Path, today_str: &str) -> Self {
        let (mut state, allow_rollover_save, recovered_from_backup) =
            Self::load_raw_from_path_detailed(path);
        if allow_rollover_save {
            let rolled = state.rollover_if_needed_at(path, today_str);
            if !rolled && recovered_from_backup {
                // 同日从 last-good 备份恢复：损坏原文件已另存为 .corrupt-*.bak，立即写回健康主文件
                let _ = state.save_to_path(path);
            }
        } else if state.today.is_empty() {
            state.today = today_str.to_string();
        }
        state.prune_expired_reminders(crate::shell::system_clock::local_now().timestamp());
        state
    }

    #[cfg(test)]
    fn load_raw_from_path(path: &std::path::Path) -> (Self, bool) {
        let (state, allow_save, _) = Self::load_raw_from_path_detailed(path);
        (state, allow_save)
    }

    fn load_raw_from_path_detailed(path: &std::path::Path) -> (Self, bool, bool) {
        let mut last_bytes = None;
        let mut not_found = false;
        for attempt in 0..5 {
            match std::fs::read(path) {
                Ok(b) => {
                    last_bytes = Some(b);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    not_found = true;
                    break;
                }
                Err(_) if attempt < 4 => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        if not_found {
            // 场景 A：首次启动或主文件缺失；若存在有效 last-good 备份则优先恢复
            if let Some(recovered) = Self::try_load_last_good(path) {
                return (recovered, true, true);
            }
            return (Self::default(), true, false);
        }
        let Some(bytes) = last_bytes else {
            // 场景 B：文件存在但暂时被占用/不可读（5×20ms 均失败），绝不用空白默认值覆盖磁盘记录
            return (Self::default(), false, false);
        };
        if bytes.is_empty() {
            // 场景 C（0 字节截断）：先留存备份再尝试从 last-good 恢复；无有效备份时禁止启动覆盖原文件
            Self::preserve_corrupt_backup(path, &bytes);
            if let Some(recovered) = Self::try_load_last_good(path) {
                return (recovered, true, true);
            }
            return (Self::default(), false, false);
        }
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut parsed) => {
                // 场景 D：主文件 JSON 合法
                parsed.sanitize_loaded();
                (parsed, true, false)
            }
            Err(_) => {
                // 场景 C（JSON 损坏）：先留存备份再尝试从 last-good 恢复；无有效备份时禁止启动覆盖原文件
                Self::preserve_corrupt_backup(path, &bytes);
                if let Some(recovered) = Self::try_load_last_good(path) {
                    return (recovered, true, true);
                }
                (Self::default(), false, false)
            }
        }
    }

    /// 同步运行中的久坐/喝水计时器到持久化结构；当变化超过 `min_delta_secs` 或 `force` 时返回 `true`。
    pub fn sync_health_timers(
        &mut self,
        sedentary_secs: f64,
        water_elapsed_secs: f64,
        now_unix: i64,
        min_delta_secs: f64,
        force: bool,
    ) -> bool {
        let sed = if sedentary_secs.is_finite() {
            sedentary_secs.max(0.0)
        } else {
            0.0
        };
        let wat = if water_elapsed_secs.is_finite() {
            water_elapsed_secs.max(0.0)
        } else {
            0.0
        };
        let sed_diff = (self.sedentary_secs - sed).abs();
        let wat_diff = (self.water_elapsed_secs - wat).abs();
        if !force && self.timers_saved_unix > 0 && sed_diff < min_delta_secs && wat_diff < min_delta_secs
        {
            return false;
        }
        self.sedentary_secs = sed;
        self.water_elapsed_secs = wat;
        self.timers_saved_unix = now_unix;
        true
    }

    pub fn prune_expired_reminders(&mut self, now_unix: i64) {
        self.reminders.retain(|r| {
            let state_keepable = matches!(
                r.state,
                PersistedReminderState::Pending
                    | PersistedReminderState::Presented
                    | PersistedReminderState::Snoozed
            ) || (r.kind == PersistedReminderKind::Todo
                && matches!(
                    r.state,
                    PersistedReminderState::Dismissed | PersistedReminderState::Acknowledged
                ));
            state_keepable && r.expires_unix > now_unix && r.created_unix <= now_unix + 300
        });
    }

    pub fn rollover_if_needed(&mut self, today_str: &str) {
        self.rollover_if_needed_at(&Self::path(), today_str);
    }

    fn rollover_if_needed_at(&mut self, path: &std::path::Path, today_str: &str) -> bool {
        if self.today != today_str {
            let was_empty = self.today.is_empty();
            self.today = today_str.to_string();
            if !was_empty {
                self.water_cups = 0;
                self.water_hours = [0; 24];
                self.stretch_breaks = 0;
                self.focus_sessions = 0;
                self.focus_minutes = 0;
                self.pet_strokes = 0;
                self.pet_meals_today = 0;
                self.pet_drinks_today = 0;
                self.sedentary_secs = 0.0;
                self.water_elapsed_secs = 0.0;
                self.timers_saved_unix = 0;
                self.reminders.clear();
            }
            self.companion_days = self.companion_days.saturating_add(1);
            let _ = self.save_to_path(path);
            true
        } else {
            false
        }
    }

    pub fn save(&self) {
        let _ = self.save_checked();
    }

    pub fn save_checked(&self) -> Result<(), String> {
        self.save_to_path(&Self::path())
    }

    fn save_to_path(&self, path: &std::path::Path) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| format!("序列化陪伴记录失败：{e}"))?;
        atomic_write(path, &bytes).map_err(|e| format!("写入陪伴记录失败：{e}"))?;
        if !self.today.trim().is_empty() {
            let backup_path = Self::last_good_path(path);
            let _ = atomic_write(&backup_path, &bytes);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_json_with_schedule_blocks_loads_cleanly() {
        let legacy = r#"{
            "auto_schedule": true,
            "overtime_companion": true,
            "schedule_blocks": [{"start_min": 600, "end_min": 635, "activity": "BedSleep", "label": "old"}]
        }"#;
        let parsed: Settings = serde_json::from_str(legacy).expect("旧版 settings.json 应平滑兼容反序列化");
        assert!(parsed.auto_schedule);
        assert_eq!(parsed.edge_dock, None);
        assert_eq!(parsed.last_edge_dock, EdgeDock::Right);
        assert!(parsed.auto_edge_dock_on_drag);
        assert!(parsed.wechat_tray_open);
        assert!(parsed.bluetooth_battery_remind);
    }

    #[test]
    fn food_and_care_trackers_compute_days_accurately() {
        let open = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let now = NaiveDate::from_ymd_opt(2026, 11, 11).unwrap();
        let food = FoodTracker {
            enabled: true,
            brand_note: "测试粮".into(),
            bag_grams: 1000,
            daily_grams: 80,
            opened_date: open.format("%Y-%m-%d").to_string(),
            warn_days_left: 3,
        };
        // 10 days * 80g = 800g eaten, 200g left => 2 days left <= 3 warn
        assert_eq!(food.remaining_grams_and_days(now), (200, 2));
        assert!(food.needs_restock(now));

        let mut task = CareTask {
            id: "deworm".into(),
            title: "体外驱虫".into(),
            cycle_days: 30,
            last_done: "2026-10-15".into(),
            enabled: true,
        };
        // Nov 13 is 29 days after Oct 15 => 1 day remaining => due soon
        let nov13 = NaiveDate::from_ymd_opt(2026, 11, 13).unwrap();
        assert_eq!(task.days_remaining(nov13), 1);
        assert!(task.is_due_soon(nov13));
        task.mark_done("2026-11-13");
        assert_eq!(task.days_remaining(nov13), 30);
        assert!(!task.is_due_soon(nov13));
    }

    #[test]
    fn repeating_todos_auto_recover_next_day() {
        let mut item = TodoItem::new("给进宝铲屎换水".into(), 0b0111_1111);
        item.toggle("2026-11-13");
        assert!(item.is_done("2026-11-13"));
        assert!(!item.is_done("2026-11-14"), "跨天后重复待办应自动恢复未完成");
    }

    #[test]
    fn desktop_and_paw_topmost_preferences_migrate_and_remain_independent() {
        for previous_topmost in [false, true] {
            let legacy = format!(r#"{{"topmost":{previous_topmost},"lyrics_online_default_v2":true}}"#);
            let mut settings: Settings = serde_json::from_str(&legacy).unwrap();
            assert_eq!(settings.paw_topmost, None);
            assert!(settings.migrate_legacy());
            assert_eq!(settings.paw_is_topmost(), previous_topmost);
            settings.topmost = !previous_topmost;
            assert_eq!(settings.paw_is_topmost(), previous_topmost);
            let mut reloaded: Settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
            assert!(!reloaded.migrate_legacy());
            assert_eq!((reloaded.topmost, reloaded.paw_is_topmost()), (!previous_topmost, previous_topmost));
        }
    }

    #[test]
    fn paw_settings_defaults_validation_and_backward_compat() {
        let legacy = r#"{"auto_schedule": false}"#;
        let mut s: Settings = serde_json::from_str(legacy).unwrap();
        s.sanitize();
        assert_eq!(s.paw_preset, PawPreset::SageGreen);
        assert_eq!(s.paw_visibility, PawVisibility::Always);
        assert_eq!(s.paw_anchor_mode, PawAnchorMode::TopFixed);
        assert_eq!(s.paw_top_shape, PawTopShape::Capsule);
        assert!(s.office_mode);
        assert_eq!(s.stage_scale_percent(), 80);
        assert_eq!(s.paw_music_bar_mode, PawMusicBarMode::LyricOrTitle);
        assert_eq!(s.paw_default_tab, PawTab::Music);
        assert_eq!(s.paw_enabled_tabs, Settings::default_paw_enabled_tabs());
        assert_eq!(s.paw_enabled_tabs.len(), 10);
        assert!(s.paw_enabled_tabs.contains(&PawTab::Toolbox));
        assert!(s.paw_treasure_bag_events);
        assert!(!s.paw_reduce_motion);
        assert!(s.lyrics_network_enabled);
        assert!(!s.calendar_enabled);
        assert!(!s.calendar_network_enabled);
        assert_eq!(s.effective_paw_color(), PawPreset::SageGreen.base_color());
        assert_eq!(s.desktop_skin, DesktopSkinPreset::MochaNight);
        assert_eq!(DesktopSkinPreset::ALL.len(), 8);
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""classic_black""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""classic""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""ClassicBlack""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""fluid_cloud""#).unwrap(),
            DesktopSkinPreset::FluidCloud
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""fluid""#).unwrap(),
            DesktopSkinPreset::FluidCloud
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""glass_dark""#).unwrap(),
            DesktopSkinPreset::MochaNight
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""sakura_mist""#).unwrap(),
            DesktopSkinPreset::SakuraMist
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""sakura""#).unwrap(),
            DesktopSkinPreset::SakuraMist
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""blush""#).unwrap(),
            DesktopSkinPreset::SakuraMist
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""SakuraMist""#).unwrap(),
            DesktopSkinPreset::SakuraMist
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""pitch_violet""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""PitchViolet""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""obsidian_violet""#).unwrap(),
            DesktopSkinPreset::ClassicBlack
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""WarmPorcelain""#).unwrap(),
            DesktopSkinPreset::WarmPorcelain
        );
        assert_eq!(DesktopSkinPreset::ClassicBlack.label(), "极夜纯黑");
        assert_eq!(DesktopSkinPreset::WarmPorcelain.label(), "奶油暖白");
        assert_eq!(DesktopSkinPreset::MistMica.label(), "晴雪磨砂");
        assert_eq!(DesktopSkinPreset::MochaNight.label(), "深空磨砂");
        assert_eq!(DesktopSkinPreset::FluidCloud.label(), "流光幻彩");
        assert_eq!(DesktopSkinPreset::SakuraMist.id_key(), "sakura_mist");
        assert_eq!(DesktopSkinPreset::SakuraMist.label(), "初樱柔粉");
        assert_eq!(DesktopSkinPreset::LiquidGlass.id_key(), "liquid_glass");
        assert_eq!(DesktopSkinPreset::LiquidGlass.label(), "液态玻璃");
        assert_eq!(DesktopSkinPreset::FollowDaylight.label(), "晨昏自动");
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""liquid_glass""#).unwrap(),
            DesktopSkinPreset::LiquidGlass
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""LiquidGlass""#).unwrap(),
            DesktopSkinPreset::LiquidGlass
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""island_sea""#).unwrap(),
            DesktopSkinPreset::LiquidGlass
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""IslandSea""#).unwrap(),
            DesktopSkinPreset::LiquidGlass
        );
        assert_eq!(
            serde_json::from_str::<DesktopSkinPreset>(r#""coastal""#).unwrap(),
            DesktopSkinPreset::LiquidGlass
        );
        assert_eq!(DesktopSkinPreset::FollowDaylight.label(), "晨昏自动");
        assert_eq!(PawTab::ALL.len(), 15);
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""AiQuota""#).unwrap(),
            PawTab::AiQuota
        );
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""wireless""#).unwrap(),
            PawTab::Wireless
        );
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""bluetooth""#).unwrap(),
            PawTab::Wireless
        );
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""bt""#).unwrap(),
            PawTab::Wireless
        );
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""toolbox""#).unwrap(),
            PawTab::Toolbox
        );
        assert_eq!(
            serde_json::from_str::<PawTab>(r#""小工具""#).unwrap(),
            PawTab::Toolbox
        );
        assert_eq!(PawTab::Wireless.label(), "无线设备");
        assert_eq!(PawTab::Stock.label(), "今日行情");
        assert_eq!(PawTab::Toolbox.label(), "小工具");
        assert!((s.paw_panel_width_pt - 420.0).abs() < 1e-5);
        assert!(s.paw_capsule_hover_expand);
        assert_eq!(PawTab::Music.prev(), PawTab::Toolbox);
        assert_eq!(PawTab::Wireless.next(), PawTab::Stock);
        assert_eq!(PawTab::Stock.next(), PawTab::Toolbox);
        assert_eq!(PawTab::Toolbox.next(), PawTab::Music);
        assert_eq!(s.effective_capsule_order(), CapsuleWidget::DEFAULT_ORDER.to_vec());
        assert!(s.capsule_show_clock);
        assert!(s.capsule_show_battery);
        assert!(s.capsule_show_weather);
        assert!(s.capsule_show_wireless);
        assert!(s.capsule_show_ai_quota);
        assert!(!s.capsule_show_stock);
        assert!(!s.stock_watch.enabled);
        assert!(!s.capsule_wireless_ring_only);
        assert!(s.capsule_wireless_pinned.is_empty());
        assert_eq!(PawTab::Music.prev_in(&PawTab::CORE_PRESET), PawTab::Toolbox);
        assert_eq!(PawTab::Toolbox.next_in(&PawTab::CORE_PRESET), PawTab::Music);
        let legacy_today: Settings =
            serde_json::from_str(r#"{"paw_default_tab":"Today","auto_schedule":false}"#).unwrap();
        assert_eq!(legacy_today.paw_default_tab, PawTab::Music);
        assert!(!legacy_today.auto_schedule);
        let legacy_tabs: Settings =
            serde_json::from_str(r#"{"paw_default_tab":"Health"}"#).unwrap();
        assert_eq!(legacy_tabs.paw_default_tab, PawTab::Water);
        let legacy_more: Settings =
            serde_json::from_str(r#"{"paw_default_tab":"More"}"#).unwrap();
        assert_eq!(legacy_more.paw_default_tab, PawTab::Weather);
        let mut empty_tabs = Settings::default();
        empty_tabs.paw_enabled_tabs.clear();
        empty_tabs.sanitize();
        assert_eq!(empty_tabs.paw_enabled_tabs, vec![PawTab::Music]);
        assert_eq!(empty_tabs.paw_default_tab, PawTab::Music);

        // Custom color hex validation + fallback + out-of-range clamping
        assert_eq!(PawColor::from_hex("#a1b2c3"), Some(PawColor::new(0xA1, 0xB2, 0xC3)));
        assert_eq!(PawColor::from_hex("bad-hex"), None);
        assert_eq!(PawColor::from_hex_or_default("bad"), PawColor::default());
        assert_eq!(
            PawColor::from_rgb_clamped(300, -20, 128),
            PawColor::new(255, 0, 128)
        );

        let noisy = r#"{
            "paw_preset": "Custom",
            "paw_custom_color": {"r": 999, "g": -5, "b": 42},
            "paw_top_x": 2.5,
            "paw_free_rel_pos": [-1.2, 5.0],
            "paw_panel_width_pt": 999.0,
            "lyrics_offset_ms": 999999,
            "calendar_remind_mins": 500
        }"#;
        let mut parsed: Settings = serde_json::from_str(noisy).unwrap();
        parsed.sanitize();
        assert_eq!(parsed.paw_custom_color, PawColor::new(255, 0, 42));
        assert!((parsed.paw_top_x - 0.97).abs() < 1e-5);
        assert_eq!(parsed.paw_free_rel_pos, Some([0.02, 0.96]));
        assert!((parsed.paw_panel_width_pt - 520.0).abs() < 1e-5);
        assert!(parsed.paw_capsule_hover_expand);
        assert!(parsed.paw_emphasis_enabled);
        assert_eq!(parsed.paw_free_return_mins, 3);
        assert!(!parsed.paw_slingshot_hint_shown);
        assert_eq!(parsed.lyrics_offset_ms, 15_000);
        assert_eq!(parsed.calendar_remind_mins, 60);

        let mut d = DailyState::default();
        d.reminders = vec![
            PersistedReminder {
                id: "valid-water".into(),
                kind: PersistedReminderKind::Water,
                state: PersistedReminderState::Pending,
                summary: "喝水".into(),
                created_unix: 1000,
                expires_unix: 2000,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: None,
            },
            PersistedReminder {
                id: "expired-water".into(),
                kind: PersistedReminderKind::Water,
                state: PersistedReminderState::Pending,
                summary: "过期".into(),
                created_unix: 1000,
                expires_unix: 1400,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: None,
            },
            PersistedReminder {
                id: "dismissed-sit".into(),
                kind: PersistedReminderKind::Sedentary,
                state: PersistedReminderState::Dismissed,
                summary: "忽略".into(),
                created_unix: 1000,
                expires_unix: 3000,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: None,
            },
        ];
        d.prune_expired_reminders(1500);
        assert_eq!(d.reminders.len(), 1);
        assert_eq!(d.reminders[0].id, "valid-water");
    }

    #[test]
    fn legacy_offline_lyrics_settings_auto_migrate_once_and_respect_manual_opt_out() {
        // 旧版 settings.json 无 `lyrics_online_default_v2` 且 `lyrics_network_enabled: false`
        let mut legacy: Settings = serde_json::from_str(
            r#"{"lyrics_enabled":true,"lyrics_network_enabled":false,"lyrics_show_translation":false}"#,
        )
        .unwrap();
        assert!(!legacy.lyrics_online_default_v2);
        assert!(legacy.migrate_legacy());
        assert!(legacy.lyrics_online_default_v2);
        assert!(legacy.lyrics_network_enabled);
        assert!(legacy.lyrics_show_translation);

        // 用户在升级后主动关闭联网查词并保存，重新加载时不再强制覆盖
        legacy.lyrics_network_enabled = false;
        let saved = serde_json::to_string(&legacy).unwrap();
        let mut reloaded: Settings = serde_json::from_str(&saved).unwrap();
        assert!(!reloaded.migrate_legacy());
        assert!(!reloaded.lyrics_network_enabled);
    }

    #[test]
    fn wireless_tab_migrates_for_full_12_tab_users_and_capsule_order_dedups() {
        let legacy_full_12 = r#"{
            "ai_quota_tab_migrated_v1": true,
            "paw_enabled_tabs": [
                "Music","Todo","Water","Focus","Sedentary","Weather",
                "Calendar","Shelf","Clipboard","Mail","AiQuota","Care"
            ],
            "capsule_order": ["Clock", "Clock", "Wireless"]
        }"#;
        let mut s: Settings = serde_json::from_str(legacy_full_12).unwrap();
        assert!(s.migrate_legacy());
        s.sanitize();
        assert_eq!(s.paw_enabled_tabs.len(), 14);
        assert!(s.paw_enabled_tabs.contains(&PawTab::Wireless));
        assert!(s.paw_enabled_tabs.contains(&PawTab::Toolbox));
        let order = s.effective_capsule_order();
        assert_eq!(order.len(), CapsuleWidget::DEFAULT_ORDER.len());
        assert_eq!(order[0], CapsuleWidget::Clock);
        assert_eq!(order[1], CapsuleWidget::Wireless);
    }

    #[test]
    fn stock_watch_legacy_migration_and_tab_deserialization() {
        // Legacy numeric indices 0..=12 remain 100% stable; index 13 maps to PawTab::Stock.
        let expected_legacy = [
            PawTab::Music,
            PawTab::Todo,
            PawTab::Water,
            PawTab::Focus,
            PawTab::Sedentary,
            PawTab::Weather,
            PawTab::Calendar,
            PawTab::Shelf,
            PawTab::Clipboard,
            PawTab::Mail,
            PawTab::AiQuota,
            PawTab::Care,
            PawTab::Wireless,
            PawTab::Stock,
        ];
        for (idx, expected) in expected_legacy.iter().enumerate() {
            let parsed: PawTab = serde_json::from_str(&idx.to_string()).unwrap();
            assert_eq!(parsed, *expected, "numeric index {idx} should match {expected:?}");
        }

        for alias in [
            "Stock",
            "stock",
            "stock_watch",
            "stock-watch",
            "stocks",
            "quote",
            "行情",
            "今日行情",
            "股市行情",
        ] {
            let parsed: PawTab = serde_json::from_str(&format!(r#""{alias}""#)).unwrap();
            assert_eq!(parsed, PawTab::Stock, "alias {alias:?} should map to PawTab::Stock");
        }

        // Legacy settings JSON without stock_watch defaults to disabled and does not clutter enabled tabs.
        let legacy_json = r#"{"auto_schedule": true, "paw_default_tab": "Music"}"#;
        let mut s: Settings = serde_json::from_str(legacy_json).unwrap();
        s.migrate_legacy();
        s.sanitize();
        assert!(!s.stock_watch.enabled);
        assert!(s.stock_watch.watchlist.is_empty());
        assert_eq!(s.stock_watch.pinned, None);
        assert_eq!(
            s.stock_watch.color_scheme,
            crate::assist::stock_watch::StockColorScheme::RedUpGreenDown
        );
        assert!(!s.capsule_show_stock);
        assert!(!s.paw_enabled_tabs.contains(&PawTab::Stock));
        assert_eq!(CapsuleWidget::Focus.label(), "专注");
        assert_eq!(CapsuleWidget::Stock.label(), "今日行情");
    }

    #[test]
    fn paw_anchor_mode_deserializes_legacy_side_dock_as_top_fixed() {
        assert_eq!(PawAnchorMode::ALL.len(), 4);
        for legacy in ["side_left", "side_right", "SideLeft", "SideRight"] {
            let parsed: PawAnchorMode = serde_json::from_str(&format!(r#""{legacy}""#)).unwrap();
            assert_eq!(parsed, PawAnchorMode::TopFixed, "legacy {legacy} must migrate to TopFixed");
        }
        for (raw, expected) in [
            ("beside_cat", PawAnchorMode::BesideCat),
            ("BesideCat", PawAnchorMode::BesideCat),
            ("free_stay", PawAnchorMode::FreeStay),
            ("FreeStay", PawAnchorMode::FreeStay),
            ("top_fixed", PawAnchorMode::TopFixed),
            ("TopFixed", PawAnchorMode::TopFixed),
            ("taskbar", PawAnchorMode::Taskbar),
            ("Taskbar", PawAnchorMode::Taskbar),
            ("unknown_mode", PawAnchorMode::BesideCat),
        ] {
            let parsed: PawAnchorMode = serde_json::from_str(&format!(r#""{raw}""#)).unwrap();
            assert_eq!(parsed, expected, "raw {raw} should deserialize to {expected:?}");
        }
        for mode in PawAnchorMode::ALL {
            let json = serde_json::to_string(&mode).unwrap();
            let roundtrip: PawAnchorMode = serde_json::from_str(&json).unwrap();
            assert_eq!(roundtrip, mode);
        }
        let legacy_settings: Settings =
            serde_json::from_str(r#"{"paw_anchor_mode":"SideLeft","paw_side_y":0.35}"#).unwrap();
        assert_eq!(legacy_settings.paw_anchor_mode, PawAnchorMode::TopFixed);
        assert!((legacy_settings.paw_side_y - 0.35).abs() < 1e-5);
    }

    #[test]
    fn corrupt_settings_file_is_backed_up_before_falling_back_to_default() {
        let dir = std::env::temp_dir().join(format!(
            "pawkit-corrupt-settings-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("settings.json");
        let raw = br#"{"broken_json": "#;
        std::fs::write(&path, raw).expect("write corrupt file");

        let (loaded, _migrated) = Settings::load_from_path(&path);
        assert_eq!(loaded.desktop_skin, DesktopSkinPreset::MochaNight);

        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("settings.json.corrupt-") && n.ends_with(".bak"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "expected exactly one corrupt backup file");
        assert_eq!(std::fs::read(&backups[0]).unwrap(), raw);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_from_path_remaps_legacy_peeko_active_petpack_dir_to_pawkit() {
        let root = std::env::temp_dir().join(format!("pawkit-cfg-remap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let new_root = root.join("Pawkit");
        let legacy_root = root.join("Peeko");
        let pack_new = new_root.join("petpacks").join("siamese-seal-point.petpack");
        std::fs::create_dir_all(&pack_new).unwrap();

        let mut raw = Settings::default();
        raw.active_petpack_dir = legacy_root
            .join("petpacks")
            .join("siamese-seal-point.petpack")
            .to_string_lossy()
            .into_owned();
        let settings_path = new_root.join("settings.json");
        std::fs::write(&settings_path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

        let (loaded, should_save) = Settings::load_from_path(&settings_path);
        assert!(should_save, "重映射旧 Peeko 路径后应触发回写 settings.json");
        assert_eq!(loaded.active_petpack_dir, pack_new.to_string_lossy());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn first_run_clean_install_defaults_and_once_only_settings_open() {
        let dir = std::env::temp_dir().join(format!(
            "pawkit-first-run-defaults-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("settings.json");

        // 首次安装：磁盘上尚无 settings.json，应返回 is_first_run=true 且命中全部固化默认项
        let (first, should_save, is_first_run) = Settings::load_from_path_with_first_run(&path);
        assert!(is_first_run, "全新安装首次加载必须标记为首次运行以自动打开设置概览页");
        assert!(should_save, "首次安装必须立即落盘默认配置，防止后续重启重复弹设置");
        assert_eq!(first.active_petpack_dir, "", "默认使用内置布偶猫进宝");
        assert_eq!(first.profile.name, "进宝");
        assert!(first.office_mode, "默认以办公敲键盘模式启动");
        assert_eq!(first.stage_scale_percent(), 80, "默认缩放应为 80%");
        assert_eq!(first.desktop_skin, DesktopSkinPreset::MochaNight, "默认皮肤应为深空磨砂");
        assert_eq!(first.paw_anchor_mode, PawAnchorMode::TopFixed, "默认顶部固定灵动岛");
        assert_eq!(first.paw_top_shape, PawTopShape::Capsule, "默认悬浮胶囊态");
        assert_eq!(first.paw_default_tab, PawTab::Music);
        assert_eq!(
            first.paw_enabled_tabs,
            vec![
                PawTab::Music,
                PawTab::Todo,
                PawTab::Water,
                PawTab::Focus,
                PawTab::Sedentary,
                PawTab::Weather,
                PawTab::Shelf,
                PawTab::Clipboard,
                PawTab::Wireless,
                PawTab::Toolbox,
            ],
            "默认百宝袋页签应固定为精选 10 项（含小工具箱）"
        );

        // 模拟首次启动落盘后再次重启：不应再视为首次运行
        let bytes = serde_json::to_vec_pretty(&first).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let (second, second_save, second_first_run) = Settings::load_from_path_with_first_run(&path);
        assert!(!second_first_run, "落盘后再次启动绝不应重复触发首次安装弹出设置");
        assert!(!second_save, "最新格式二次加载无需冗余写盘");
        assert_eq!(second.desktop_skin, DesktopSkinPreset::MochaNight);
        assert_eq!(second.paw_enabled_tabs, first.paw_enabled_tabs);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_config_export_and_import_round_trip_and_sanitizes_machine_paths() {
        let mut settings = Settings::default();
        settings.desktop_skin = DesktopSkinPreset::LiquidGlass;
        settings.desktop_skin_opacity_pct = Some(72);
        settings.capsule_clock_show_date = true;
        settings.capsule_clock_show_tz = true;
        settings.full_pos = Some([-999.0, 420.0]);
        settings.compact_pos = Some([1200.0, 800.0]);
        settings.edge_dock_anchor_px = Some([2.0, 500.0]);
        settings.paw_top_monitor = Some(2);
        settings.render_compat_reason = "old gpu driver".into();
        settings.lyrics_local_dir = r"Z:\definitely-nonexistent-lyrics-dir-pawkit".into();
        settings.calendar_local_ics_path = r"Z:\definitely-nonexistent.ics".into();
        settings.profile.name = "团子".into();
        settings.enabled_external_plugins.insert("hello-status".into());

        let now = crate::shell::system_clock::local_now();
        let cal = serde_json::json!({ "events": [{ "title": "站会" }] });
        let bundle = settings.export_portable_bundle(now, Some(cal.clone()));
        assert_eq!(bundle.format, CONFIG_BACKUP_FORMAT);
        assert_eq!(bundle.version, CONFIG_BACKUP_VERSION);
        assert!(bundle.settings.full_pos.is_none());
        assert!(bundle.settings.compact_pos.is_none());
        assert!(bundle.settings.paw_top_monitor.is_none());
        assert!(bundle.settings.render_compat_reason.is_empty());
        assert!(bundle.settings.enabled_external_plugins.contains("hello-status"));

        let bytes = serde_json::to_vec_pretty(&bundle).unwrap();
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(&bytes);
        let (imported, imported_cal) = import_config_bundle_from_bytes(&with_bom).unwrap();
        assert_eq!(imported.desktop_skin, DesktopSkinPreset::LiquidGlass);
        assert_eq!(imported.desktop_skin_opacity_pct, Some(72));
        assert!(imported.capsule_clock_show_date);
        assert!(imported.capsule_clock_show_tz);
        assert_eq!(imported.profile.name, "团子");
        assert!(imported.enabled_external_plugins.contains("hello-status"));
        assert!(imported.lyrics_local_dir.is_empty());
        assert!(imported.calendar_local_ics_path.is_empty());
        assert_eq!(imported_cal, Some(cal));

        // 同时兼容直接导入原始 settings.json
        let raw_settings_bytes = serde_json::to_vec(&settings).unwrap();
        let (raw_imported, raw_cal) = import_config_bundle_from_bytes(&raw_settings_bytes).unwrap();
        assert_eq!(raw_imported.profile.name, "团子");
        assert!(raw_imported.enabled_external_plugins.contains("hello-status"));
        assert!(raw_imported.full_pos.is_none());
        assert!(raw_cal.is_none());

        // 拒绝非小兜 JSON、空内容与超前版本
        assert!(import_config_bundle_from_bytes(b"").is_err());
        assert!(import_config_bundle_from_bytes(br#"{"hello":"world"}"#).is_err());
        assert!(import_config_bundle_from_bytes(
            br#"{"format":"pawkit-config-backup","version":999,"settings":{}}"#
        )
        .is_err());
    }

    fn unique_daily_test_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-daily-state-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn list_corrupt_daily_backups(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with("daily-state.json.corrupt-") && n.ends_with(".bak")
                })
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn daily_state_first_launch_creates_last_good_and_recovers_missing_primary() {
        let dir = unique_daily_test_dir("first-launch");
        let path = dir.join("daily-state.json");
        let last_good = DailyState::last_good_path(&path);

        // 场景 A1：全新目录首次启动，自动创建主文件与 last-good 备份
        let mut first = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(first.today, "2026-11-30");
        assert_eq!(first.companion_days, 1);
        assert!(path.is_file());
        assert!(last_good.is_file());

        first.water_cups = 3;
        first.todos.push(TodoItem::new("买猫砂".into(), 0));
        first.shelf_files.push(PathBuf::from("C:/demo/spec.md"));
        first.save_to_path(&path).unwrap();

        // 场景 A2：主文件丢失但 sibling last-good 存在，无缝恢复用户数据并重建主文件
        std::fs::remove_file(&path).unwrap();
        assert!(!path.exists());
        let recovered = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(recovered.today, "2026-11-30");
        assert_eq!(recovered.water_cups, 3);
        assert_eq!(recovered.companion_days, 1);
        assert_eq!(recovered.todos.len(), 1);
        assert_eq!(recovered.todos[0].text, "买猫砂");
        assert_eq!(recovered.shelf_files, vec![PathBuf::from("C:/demo/spec.md")]);
        assert!(path.is_file(), "从 last-good 恢复后应自动补齐主文件");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_state_corrupt_without_last_good_preserves_bak_and_never_clobbers_original() {
        // 场景 C1：损坏 JSON 且无 last-good 备份
        let dir = unique_daily_test_dir("corrupt-no-backup");
        let path = dir.join("daily-state.json");
        let last_good = DailyState::last_good_path(&path);
        let raw_corrupt = br#"{"today":"2026-11-30","water_cups": "#;
        std::fs::write(&path, raw_corrupt).unwrap();

        let (raw_state, allow_save) = DailyState::load_raw_from_path(&path);
        assert!(!allow_save, "无 last-good 备份时损坏文件绝不允许启动回写覆盖");
        assert!(raw_state.todos.is_empty());

        let loaded = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(loaded.today, "2026-11-30");
        assert_eq!(loaded.companion_days, 0);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            raw_corrupt,
            "无 last-good 备份时原损坏文件不得被空 JSON 静默覆写"
        );
        assert!(!last_good.exists(), "损坏回退不应写入空白 last-good 备份");
        let baks = list_corrupt_daily_backups(&dir);
        assert_eq!(baks.len(), 2, "重复损坏读取应生成不冲突的 .corrupt-*.bak 文件");
        for bak in &baks {
            assert_eq!(std::fs::read(bak).unwrap(), raw_corrupt);
        }
        let _ = std::fs::remove_dir_all(&dir);

        // 场景 C2：0 字节截断文件且无 last-good 备份
        let zero_dir = unique_daily_test_dir("zero-no-backup");
        let zero_path = zero_dir.join("daily-state.json");
        std::fs::write(&zero_path, b"").unwrap();

        let loaded_zero = DailyState::load_from_path(&zero_path, "2026-11-30");
        assert_eq!(loaded_zero.today, "2026-11-30");
        assert_eq!(loaded_zero.companion_days, 0);
        assert!(
            std::fs::read(&zero_path).unwrap().is_empty(),
            "无 last-good 备份时 0 字节截断文件不得被静默覆盖"
        );
        assert!(!DailyState::last_good_path(&zero_path).exists());
        let zero_baks = list_corrupt_daily_backups(&zero_dir);
        assert_eq!(zero_baks.len(), 1);
        assert!(std::fs::read(&zero_baks[0]).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&zero_dir);
    }

    #[test]
    fn daily_state_corrupt_and_zero_byte_with_last_good_recovers_data_and_preserves_bak() {
        let dir = unique_daily_test_dir("corrupt-with-last-good");
        let path = dir.join("daily-state.json");
        let last_good = DailyState::last_good_path(&path);

        let good = DailyState {
            today: "2026-11-30".into(),
            water_cups: 6,
            companion_days: 12,
            todos: vec![TodoItem::new("体检预约".into(), 0)],
            shelf_files: vec![PathBuf::from("C:/docs/plan.md")],
            ..Default::default()
        };
        good.save_to_path(&path).unwrap();
        assert!(last_good.is_file());

        // 1) 主文件被写坏（JSON 损坏）-> 保留 .corrupt-*.bak 并从 last-good 无损恢复
        let raw_corrupt = br#"{"today":"2026-11-30", BROKEN"#;
        std::fs::write(&path, raw_corrupt).unwrap();
        let recovered = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(recovered.today, "2026-11-30");
        assert_eq!(recovered.water_cups, 6);
        assert_eq!(recovered.companion_days, 12);
        assert_eq!(recovered.todos.len(), 1);
        assert_eq!(recovered.todos[0].text, "体检预约");
        assert_eq!(recovered.shelf_files, vec![PathBuf::from("C:/docs/plan.md")]);

        // 2) 主文件被截断为 0 字节 -> 追加新 .corrupt-*.bak 并从 last-good 无损恢复
        std::fs::write(&path, b"").unwrap();
        let recovered_zero = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(recovered_zero.water_cups, 6);
        assert_eq!(recovered_zero.companion_days, 12);
        assert_eq!(recovered_zero.todos.len(), 1);
        assert_eq!(recovered_zero.todos[0].text, "体检预约");
        assert_eq!(recovered_zero.shelf_files, vec![PathBuf::from("C:/docs/plan.md")]);

        let baks = list_corrupt_daily_backups(&dir);
        assert_eq!(baks.len(), 2, "损坏与 0 字节两次事故应分别留存 .corrupt-*.bak");
        let bak_contents: Vec<Vec<u8>> = baks.iter().map(|p| std::fs::read(p).unwrap()).collect();
        assert!(bak_contents.iter().any(|b| b.as_slice() == raw_corrupt));
        assert!(bak_contents.iter().any(|b| b.is_empty()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_state_unreadable_locked_path_returns_default_without_clobbering() {
        let dir = unique_daily_test_dir("unreadable");
        let path = dir.join("daily-state.json");
        let last_good = DailyState::last_good_path(&path);

        let good = DailyState {
            today: "2026-11-29".into(),
            water_cups: 4,
            companion_days: 9,
            todos: vec![TodoItem::new("不丢数据".into(), 0)],
            ..Default::default()
        };
        good.save_to_path(&path).unwrap();

        let orig_primary = std::fs::read(&path).unwrap();
        let orig_backup = std::fs::read(&last_good).unwrap();

        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _lock = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&path)
                .expect("acquire exclusive lock on daily-state.json");

            let (raw_state, allow_save) = DailyState::load_raw_from_path(&path);
            assert!(!allow_save, "文件被独占锁占用时绝不允许回写覆盖");
            assert!(raw_state.todos.is_empty());

            let loaded = DailyState::load_from_path(&path, "2026-11-30");
            assert_eq!(loaded.today, "2026-11-30");
            assert_eq!(loaded.companion_days, 0);
            assert!(loaded.todos.is_empty());
        }

        #[cfg(not(windows))]
        {
            let dir_as_file = dir.join("locked-daily-state.json");
            std::fs::create_dir_all(&dir_as_file).unwrap();
            let (_raw_state, allow_save) = DailyState::load_raw_from_path(&dir_as_file);
            assert!(!allow_save, "路径不可读时绝不允许回写覆盖");
            let loaded = DailyState::load_from_path(&dir_as_file, "2026-11-30");
            assert_eq!(loaded.today, "2026-11-30");
            assert!(dir_as_file.is_dir());
        }

        assert_eq!(
            std::fs::read(&path).unwrap(),
            orig_primary,
            "暂时不可读场景下主文件必须完整保留"
        );
        assert_eq!(
            std::fs::read(&last_good).unwrap(),
            orig_backup,
            "暂时不可读场景下 last-good 备份必须完整保留"
        );
        assert!(
            list_corrupt_daily_backups(&dir).is_empty(),
            "暂时不可读并非 JSON 损坏，不应生成 .corrupt-*.bak"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_state_normal_day_rollover_resets_counters_keeps_todos_and_updates_last_good() {
        let dir = unique_daily_test_dir("rollover");
        let path = dir.join("daily-state.json");
        let last_good = DailyState::last_good_path(&path);

        let mut water_hours = [0; 24];
        water_hours[9] = 2;
        let day1 = DailyState {
            today: "2026-11-29".into(),
            water_cups: 5,
            water_hours,
            stretch_breaks: 3,
            focus_sessions: 4,
            focus_minutes: 100,
            sedentary_secs: 1800.0,
            water_elapsed_secs: 900.0,
            companion_days: 7,
            todos: vec![TodoItem::new("写周报".into(), 0)],
            shelf_files: vec![PathBuf::from("C:/work/notes.txt")],
            ..Default::default()
        };
        day1.save_to_path(&path).unwrap();

        let rolled = DailyState::load_from_path(&path, "2026-11-30");
        assert_eq!(rolled.today, "2026-11-30");
        assert_eq!(rolled.water_cups, 0);
        assert_eq!(rolled.water_hours, [0; 24]);
        assert_eq!(rolled.stretch_breaks, 0);
        assert_eq!(rolled.focus_sessions, 0);
        assert_eq!(rolled.focus_minutes, 0);
        assert_eq!(rolled.sedentary_secs, 0.0);
        assert_eq!(rolled.water_elapsed_secs, 0.0);
        assert_eq!(rolled.companion_days, 8);
        assert_eq!(rolled.todos.len(), 1);
        assert_eq!(rolled.todos[0].text, "写周报");
        assert_eq!(rolled.shelf_files, vec![PathBuf::from("C:/work/notes.txt")]);

        // 主文件与 last-good 备份应同步更新为次日翻转后的健康快照
        for file in [&path, &last_good] {
            let saved: DailyState =
                serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            assert_eq!(saved.today, "2026-11-30");
            assert_eq!(saved.water_cups, 0);
            assert_eq!(saved.stretch_breaks, 0);
            assert_eq!(saved.sedentary_secs, 0.0);
            assert_eq!(saved.companion_days, 8);
            assert_eq!(saved.todos.len(), 1);
            assert_eq!(saved.todos[0].text, "写周报");
            assert_eq!(saved.shelf_files, vec![PathBuf::from("C:/work/notes.txt")]);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_todo_json_deserializes_and_sanitize_backfills_ids_and_drops_orphan_reminders() {
        let legacy_json = r#"{
            "today": "2026-11-27",
            "todos": [
                {"text": "旧版单次待办", "repeat_mask": 0, "done_once": false, "done_on": null},
                {"text": "已勾完的重复待办", "repeat_mask": 31, "done_once": false, "done_on": "2026-11-27", "remind_time": "9:5", "nag_until_done": true},
                {"id": "dup-id", "text": "重复 ID 首条", "repeat_mask": 0, "remind_time": "bad-time", "nag_until_done": true},
                {"id": "dup-id", "text": "重复 ID 次条", "repeat_mask": 0, "remind_time": "09:30", "nag_until_done": true}
            ],
            "reminders": [
                {"id": "todo-due-todo-legacy-0", "kind": "Todo", "state": "Pending", "summary": "旧版单次待办 · 09:00", "created_unix": 1000, "expires_unix": 9000, "todo_id": "todo-legacy-0"},
                {"id": "todo-due-todo-legacy-1", "kind": "Todo", "state": "Pending", "summary": "已完成应清理", "created_unix": 1000, "expires_unix": 9000, "todo_id": "todo-legacy-1"},
                {"id": "todo-due-ghost", "kind": "Todo", "state": "Pending", "summary": "孤儿待办", "created_unix": 1000, "expires_unix": 9000, "todo_id": "ghost"}
            ]
        }"#;
        let mut state: DailyState = serde_json::from_str(legacy_json).expect("legacy DailyState JSON");
        state.sanitize_loaded();

        assert_eq!(state.todos[0].id, "todo-legacy-0");
        assert_eq!(state.todos[0].remind_time, None);
        assert!(!state.todos[0].nag_until_done);

        assert_eq!(state.todos[1].id, "todo-legacy-1");
        assert_eq!(state.todos[1].remind_time.as_deref(), Some("09:05"));
        assert!(state.todos[1].nag_until_done);

        assert_eq!(state.todos[2].id, "dup-id");
        assert_eq!(state.todos[2].remind_time, None);
        assert!(!state.todos[2].nag_until_done, "无效时刻应关闭持续催办");

        assert_eq!(state.todos[3].id, "todo-legacy-3");
        assert_eq!(state.todos[3].remind_time.as_deref(), Some("09:30"));

        assert_eq!(state.reminders.len(), 1);
        assert_eq!(state.reminders[0].id, "todo-due-todo-legacy-0");
    }

    #[test]
    fn workplace_todo_presets_are_idempotent_and_normalize_times() {
        let mut daily = DailyState {
            today: "2026-11-27".into(),
            ..Default::default()
        };
        let added = daily.apply_workplace_todo_preset(TodoPreset::WorkClockInOut, "8:45", "invalid");
        assert_eq!(added, 2);
        assert_eq!(daily.todos.len(), 2);
        assert_eq!(daily.todos[0].text, "上班打卡");
        assert_eq!(daily.todos[0].repeat_mask, 0b0001_1111);
        assert_eq!(daily.todos[0].remind_time.as_deref(), Some("08:45"));
        assert!(daily.todos[0].nag_until_done);
        assert_eq!(daily.todos[1].text, "下班打卡");
        assert_eq!(daily.todos[1].repeat_mask, 0b0001_1111);
        assert_eq!(daily.todos[1].remind_time.as_deref(), Some("18:00"));
        assert!(daily.todos[1].nag_until_done);

        // 再次应用上下班打卡应幂等去重
        assert_eq!(
            daily.apply_workplace_todo_preset(TodoPreset::WorkClockInOut, "09:00", "18:30"),
            0
        );
        assert_eq!(daily.todos.len(), 2);

        // 周五交周报预设：每周五 16:30，持续催办，且与「提交周报」互斥去重
        assert_eq!(
            daily.apply_workplace_todo_preset(TodoPreset::FridayWeeklyReport, "09:00", "18:00"),
            1
        );
        let fri_item = daily.todos.last().unwrap();
        assert_eq!(fri_item.text, "周五交周报");
        assert_eq!(fri_item.repeat_mask, 0b0001_0000);
        assert_eq!(fri_item.remind_time.as_deref(), Some("16:30"));
        assert!(fri_item.nag_until_done);
        assert_eq!(
            daily.apply_workplace_todo_preset(TodoPreset::FridayWeeklyReport, "09:00", "18:00"),
            0
        );

        let mut alt = DailyState::default();
        alt.add_todo_item(TodoItem::new("提交周报".into(), 0b0001_0000));
        assert_eq!(
            alt.apply_workplace_todo_preset(TodoPreset::FridayWeeklyReport, "09:00", "18:00"),
            0
        );
    }

    #[test]
    fn complete_todo_by_id_and_edit_todos_clean_persisted_todo_reminders() {
        let today = "2026-11-27";
        let fri = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let mut daily = DailyState {
            today: today.into(),
            ..Default::default()
        };
        let t1 = TodoItem::new_scheduled("上班打卡".into(), 0b0001_1111, Some("09:00".into()), true);
        let t2 = TodoItem::new_scheduled("单次提交材料".into(), 0, Some("14:00".into()), true);
        let t3 = TodoItem::new_scheduled("下班打卡".into(), 0b0001_1111, Some("18:00".into()), true);
        let id1 = t1.id.clone();
        let id2 = t2.id.clone();
        let id3 = t3.id.clone();
        assert!(t1.is_due_undone(fri, today, 9 * 60));
        assert!(!t1.is_due_undone(fri, today, 8 * 60 + 59));

        daily.add_todo_item(t1);
        daily.add_todo_item(t2);
        daily.add_todo_item(t3);
        for (tid, summary) in [
            (&id1, "上班打卡 · 09:00"),
            (&id2, "单次提交材料 · 14:00"),
            (&id3, "下班打卡 · 18:00"),
        ] {
            daily.reminders.push(PersistedReminder {
                id: format!("todo-due-{tid}"),
                kind: PersistedReminderKind::Todo,
                state: PersistedReminderState::Pending,
                summary: summary.into(),
                created_unix: 1000,
                expires_unix: 5000,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: Some(tid.clone()),
            });
        }

        // 1. complete_todo_by_id 完成重复待办并清理对应持久化提醒
        assert_eq!(daily.complete_todo_by_id(&id1, today).as_deref(), Some("上班打卡"));
        assert!(daily.todos[0].is_done(today));
        assert!(!daily.todos[0].is_due_undone(fri, today, 10 * 60));
        assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id1.as_str())));

        // 2. edit_todos(Update) 清除定时时刻时立即清理对应持久化提醒
        daily.edit_todos(
            today,
            [TodoEdit::Update {
                index: 1,
                text: "单次提交材料".into(),
                repeat_mask: 0,
                remind_time: None,
                nag_until_done: true,
            }],
        );
        assert_eq!(daily.todos[1].remind_time, None);
        assert!(!daily.todos[1].nag_until_done);
        assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id2.as_str())));

        // 3. edit_todos(Toggle -> done) 与 Remove 均立即清理对应持久化提醒
        daily.edit_todos(today, [TodoEdit::Toggle(2)]);
        assert!(daily.todos[2].is_done(today));
        assert!(!daily.reminders.iter().any(|r| r.todo_id.as_deref() == Some(id3.as_str())));

        // 重新放入一条提醒后测试 Remove 清理
        daily.reminders.push(PersistedReminder {
            id: format!("todo-due-{id3}"),
            kind: PersistedReminderKind::Todo,
            state: PersistedReminderState::Pending,
            summary: "下班打卡 · 18:00".into(),
            created_unix: 1000,
            expires_unix: 5000,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: Some(id3.clone()),
        });
        daily.edit_todos(today, [TodoEdit::Remove(2)]);
        assert!(daily.reminders.is_empty());
    }

    #[test]
    fn settings_parse_hhmm_normalizes_fullwidth_colon_and_rejects_extra_segments() {
        assert_eq!(Settings::parse_hhmm("9:00"), Some(540));
        assert_eq!(Settings::parse_hhmm("9:5"), Some(545));
        assert_eq!(Settings::parse_hhmm("09:30"), Some(570));
        assert_eq!(Settings::parse_hhmm("09：30"), Some(570));
        assert_eq!(Settings::parse_hhmm("09:30:extra"), None);
        assert_eq!(Settings::parse_hhmm("09:30:00"), None);

        let valid = TodoItem::new_scheduled("晨会".into(), 0, Some("09：30".into()), true);
        assert_eq!(valid.remind_time.as_deref(), Some("09:30"));
        assert!(valid.nag_until_done);

        let rejected = TodoItem::new_scheduled("异常时间".into(), 0, Some("09:30:extra".into()), true);
        assert_eq!(rejected.remind_time, None);
        assert!(!rejected.nag_until_done);
    }
}
