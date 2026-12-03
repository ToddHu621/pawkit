//! 界面主题、桌面皮肤预设、养宠护理任务、口粮追踪与提醒路由配置。

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};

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
