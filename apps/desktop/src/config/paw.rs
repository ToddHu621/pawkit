//! 猫爪软垫外观、锚定形态、页签与顶部胶囊组件配置。

use serde::{Deserialize, Serialize};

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

/// 百宝袋「小工具箱」专属分页配置（含最近打开的子工具、Bolume 风格音量混音规则与区域截图偏好）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolboxConfig {
    pub last_tool: crate::assist::toolbox_data::ToolboxTool,
    pub volume: crate::assist::audio_mixer::VolumeMixerConfig,
    pub screenshot: crate::assist::screenshot::ScreenshotConfig,
    pub window_pin: crate::assist::window_pin::WindowPinConfig,
}

impl ToolboxConfig {
    pub fn sanitize(&mut self) {
        self.volume.sanitize();
        self.screenshot.sanitize();
        self.window_pin.sanitize();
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
    Perf,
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
                    "perf" | "perf_monitor" | "perf-monitor" | "performance" | "性能" | "系统性能" => {
                        PawTab::Perf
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
    pub const ALL: [PawTab; 16] = [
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
        PawTab::Perf,
        PawTab::Toolbox,
    ];

    pub const CORE_PRESET: [PawTab; 11] = [
        PawTab::Music,
        PawTab::Todo,
        PawTab::Water,
        PawTab::Focus,
        PawTab::Sedentary,
        PawTab::Weather,
        PawTab::Shelf,
        PawTab::Clipboard,
        PawTab::Wireless,
        PawTab::Perf,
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
            PawTab::Perf => "性能",
            PawTab::Toolbox => "小工具",
        }
    }

    pub fn label_for(self, locale: crate::ui::i18n::AppLocale) -> &'static str {
        use crate::ui::i18n::{tr, TextKey};
        match self {
            PawTab::Music => tr(locale, TextKey::TabMusic),
            PawTab::Todo => tr(locale, TextKey::TabTodo),
            PawTab::Water => tr(locale, TextKey::TabWater),
            PawTab::Focus => tr(locale, TextKey::TabFocus),
            PawTab::Sedentary => tr(locale, TextKey::TabSedentary),
            PawTab::Weather => tr(locale, TextKey::TabWeather),
            PawTab::Calendar => tr(locale, TextKey::TabCalendar),
            PawTab::Shelf => tr(locale, TextKey::TabShelf),
            PawTab::Clipboard => tr(locale, TextKey::TabClipboard),
            PawTab::Mail => tr(locale, TextKey::TabMail),
            PawTab::AiQuota => tr(locale, TextKey::TabAiQuota),
            PawTab::Care => tr(locale, TextKey::TabCare),
            PawTab::Wireless => tr(locale, TextKey::TabWireless),
            PawTab::Stock => tr(locale, TextKey::TabStock),
            PawTab::Perf => tr(locale, TextKey::TabPerf),
            PawTab::Toolbox => tr(locale, TextKey::TabToolbox),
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
    Perf,
}

impl CapsuleWidget {
    pub const DEFAULT_ORDER: [Self; 9] = [
        Self::Battery,
        Self::Clock,
        Self::Weather,
        Self::AiQuota,
        Self::Wireless,
        Self::Music,
        Self::Focus,
        Self::Stock,
        Self::Perf,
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
            Self::Perf => "系统性能",
        }
    }
}

/// CPU 多核负载图展示模式（Auto 在逻辑核 > 36 时自动切换为紧凑热力点阵）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PerfCoreDisplayMode {
    #[default]
    Auto,
    Bars,
    Matrix,
}

impl PerfCoreDisplayMode {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Bars, Self::Matrix];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动 (>36核矩阵)",
            Self::Bars => "柱状图",
            Self::Matrix => "热力矩阵",
        }
    }

    pub fn use_matrix(self, core_count: usize) -> bool {
        match self {
            Self::Auto => core_count > 36,
            Self::Bars => false,
            Self::Matrix => true,
        }
    }
}
