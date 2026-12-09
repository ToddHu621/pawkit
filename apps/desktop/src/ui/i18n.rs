//! 零堆分配静态双语查表模块（简体中文 / English）：
//! - 编译期穷举校验 `TextKey`，保证所有文案在中英双语下均有完整映射；
//! - 通过 `egui::Context` 临时状态与 `Settings::locale` 同步，切换当帧立即生效并持久保存。

use chrono::{Datelike, NaiveDate};
use eframe::egui;
use serde::{Deserialize, Serialize};

/// 界面显示语言（默认简体中文，支持即时切换英文）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppLocale {
    #[default]
    #[serde(alias = "ZhCn", alias = "zh_CN", alias = "zh")]
    ZhCn,
    #[serde(alias = "EnUs", alias = "en_US", alias = "en")]
    EnUs,
}

impl AppLocale {
    pub const ALL: [Self; 2] = [Self::ZhCn, Self::EnUs];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::EnUs => "English",
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    pub const fn is_english(self) -> bool {
        matches!(self, Self::EnUs)
    }
}

const ACTIVE_LOCALE_KEY: &str = "pawkit_active_locale";

pub fn set_active_locale(ctx: &egui::Context, locale: AppLocale) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(ACTIVE_LOCALE_KEY), locale));
}

pub fn active_locale(ctx: &egui::Context) -> AppLocale {
    ctx.data(|d| d.get_temp::<AppLocale>(egui::Id::new(ACTIVE_LOCALE_KEY)))
        .unwrap_or(AppLocale::ZhCn)
}

/// 零堆分配内联双语选择（按当前 `egui::Context` 活动语言返回静态中/英文切片）。
#[inline]
pub fn l(ctx: &egui::Context, zh: &'static str, en: &'static str) -> &'static str {
    if active_locale(ctx).is_english() {
        en
    } else {
        zh
    }
}

/// 零堆分配内联双语选择（按显式 `AppLocale` 返回静态中/英文切片）。
#[inline]
pub const fn l_loc(locale: AppLocale, zh: &'static str, en: &'static str) -> &'static str {
    if locale.is_english() {
        en
    } else {
        zh
    }
}

/// 静态双语文案键（编译期穷举检查）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKey {
    // 系统托盘菜单
    TrayOpenBag,
    TrayCloseBag,
    TrayScreenshot,
    TrayGameMode,
    TraySettings,
    TrayShowPet,
    TrayHidePet,
    TrayResetPosition,
    TrayAutostart,
    TrayAbout,
    TrayExit,

    // 设置侧栏与通用返回
    SettingsBack,
    SettingsBackSearch,
    SettingsBackPrev,
    SettingsBackOverview,
    SettingsLanguageTitle,
    SettingsLanguageDesc,

    // 侧栏分类标题（与 CATEGORIES 索引一一对应）
    CatPet,
    CatBag,
    CatReminders,
    CatTools,
    CatMessagesDevices,
    CatOverviewLook,
    CatGeneralPlugins,

    // 百宝袋分页标题
    TabMusic,
    TabTodo,
    TabWater,
    TabFocus,
    TabSedentary,
    TabWeather,
    TabCalendar,
    TabShelf,
    TabClipboard,
    TabMail,
    TabAiQuota,
    TabAiHub,
    TabCare,
    TabWireless,
    TabStock,
    TabPerf,
    TabToolbox,

    // 天气 7 日 / 12 小时切换
    Weather7Days,
    Weather12Hours,
    WeatherHourlyEmpty,

    // 系统性能页
    PerfPausedTitle,
    PerfEnableBtn,
    PerfRam,
    PerfTemp,
    PerfPowerDash,
    PerfDiskDash,
    PerfActiveProcs,
    PerfProcCols,
    PerfSamplingProcs,

    // 时段问候
    GreetingMorning,
    GreetingNoon,
    GreetingAfternoon,
    GreetingEvening,
    GreetingLateNight,
}

impl TextKey {
    #[cfg(test)]
    pub const ALL: &'static [Self] = &[
        Self::TrayOpenBag,
        Self::TrayCloseBag,
        Self::TrayScreenshot,
        Self::TrayGameMode,
        Self::TraySettings,
        Self::TrayShowPet,
        Self::TrayHidePet,
        Self::TrayResetPosition,
        Self::TrayAutostart,
        Self::TrayAbout,
        Self::TrayExit,
        Self::SettingsBack,
        Self::SettingsBackSearch,
        Self::SettingsBackPrev,
        Self::SettingsBackOverview,
        Self::SettingsLanguageTitle,
        Self::SettingsLanguageDesc,
        Self::CatPet,
        Self::CatBag,
        Self::CatReminders,
        Self::CatTools,
        Self::CatMessagesDevices,
        Self::CatOverviewLook,
        Self::CatGeneralPlugins,
        Self::TabMusic,
        Self::TabTodo,
        Self::TabWater,
        Self::TabFocus,
        Self::TabSedentary,
        Self::TabWeather,
        Self::TabCalendar,
        Self::TabShelf,
        Self::TabClipboard,
        Self::TabMail,
        Self::TabAiQuota,
        Self::TabAiHub,
        Self::TabCare,
        Self::TabWireless,
        Self::TabStock,
        Self::TabPerf,
        Self::TabToolbox,
        Self::Weather7Days,
        Self::Weather12Hours,
        Self::WeatherHourlyEmpty,
        Self::PerfPausedTitle,
        Self::PerfEnableBtn,
        Self::PerfRam,
        Self::PerfTemp,
        Self::PerfPowerDash,
        Self::PerfDiskDash,
        Self::PerfActiveProcs,
        Self::PerfProcCols,
        Self::PerfSamplingProcs,
        Self::GreetingMorning,
        Self::GreetingNoon,
        Self::GreetingAfternoon,
        Self::GreetingEvening,
        Self::GreetingLateNight,
    ];
}

/// 零堆分配静态双语查表。
pub const fn tr(locale: AppLocale, key: TextKey) -> &'static str {
    match (locale, key) {
        // 托盘菜单（ZhCn 严格保持原有精确文案）
        (AppLocale::ZhCn, TextKey::TrayOpenBag) => "打开百宝袋",
        (AppLocale::EnUs, TextKey::TrayOpenBag) => "Open Paw Bag",
        (AppLocale::ZhCn, TextKey::TrayCloseBag) => "收起百宝袋",
        (AppLocale::EnUs, TextKey::TrayCloseBag) => "Hide Paw Bag",
        (AppLocale::ZhCn, TextKey::TrayScreenshot) => "区域截图",
        (AppLocale::EnUs, TextKey::TrayScreenshot) => "Region Screenshot",
        (AppLocale::ZhCn, TextKey::TrayGameMode) => "游戏 / 勿扰模式",
        (AppLocale::EnUs, TextKey::TrayGameMode) => "Game / DND Mode",
        (AppLocale::ZhCn, TextKey::TraySettings) => "设置…",
        (AppLocale::EnUs, TextKey::TraySettings) => "Settings…",
        (AppLocale::ZhCn, TextKey::TrayShowPet) => "显示桌宠",
        (AppLocale::EnUs, TextKey::TrayShowPet) => "Show Pet",
        (AppLocale::ZhCn, TextKey::TrayHidePet) => "隐藏桌宠",
        (AppLocale::EnUs, TextKey::TrayHidePet) => "Hide Pet",
        (AppLocale::ZhCn, TextKey::TrayResetPosition) => "重置桌宠位置",
        (AppLocale::EnUs, TextKey::TrayResetPosition) => "Reset Pet Position",
        (AppLocale::ZhCn, TextKey::TrayAutostart) => "开机启动",
        (AppLocale::EnUs, TextKey::TrayAutostart) => "Launch at Startup",
        (AppLocale::ZhCn, TextKey::TrayAbout) => "关于小兜",
        (AppLocale::EnUs, TextKey::TrayAbout) => "About Pawkit",
        (AppLocale::ZhCn, TextKey::TrayExit) => "退出",
        (AppLocale::EnUs, TextKey::TrayExit) => "Quit",

        // 设置导航与语言设置
        (AppLocale::ZhCn, TextKey::SettingsBack) => "‹ 返回设置",
        (AppLocale::EnUs, TextKey::SettingsBack) => "‹ Back to Settings",
        (AppLocale::ZhCn, TextKey::SettingsBackSearch) => "‹ 返回搜索结果",
        (AppLocale::EnUs, TextKey::SettingsBackSearch) => "‹ Back to Search",
        (AppLocale::ZhCn, TextKey::SettingsBackPrev) => "‹ 返回上一项",
        (AppLocale::EnUs, TextKey::SettingsBackPrev) => "‹ Back",
        (AppLocale::ZhCn, TextKey::SettingsBackOverview) => "‹ 概览与外观",
        (AppLocale::EnUs, TextKey::SettingsBackOverview) => "‹ Overview & Look",
        (AppLocale::ZhCn, TextKey::SettingsLanguageTitle) => "界面语言",
        (AppLocale::EnUs, TextKey::SettingsLanguageTitle) => "Language",
        (AppLocale::ZhCn, TextKey::SettingsLanguageDesc) => "即时切换简体中文与英文界面，重启后保持",
        (AppLocale::EnUs, TextKey::SettingsLanguageDesc) => {
            "Switch between Chinese and English instantly"
        }

        // 侧栏分类
        (AppLocale::ZhCn, TextKey::CatPet) => "桌宠",
        (AppLocale::EnUs, TextKey::CatPet) => "Pet",
        (AppLocale::ZhCn, TextKey::CatBag) => "百宝袋",
        (AppLocale::EnUs, TextKey::CatBag) => "Paw Bag",
        (AppLocale::ZhCn, TextKey::CatReminders) => "提醒与专注",
        (AppLocale::EnUs, TextKey::CatReminders) => "Reminders",
        (AppLocale::ZhCn, TextKey::CatTools) => "常用工具",
        (AppLocale::EnUs, TextKey::CatTools) => "Tools",
        (AppLocale::ZhCn, TextKey::CatMessagesDevices) => "消息与设备",
        (AppLocale::EnUs, TextKey::CatMessagesDevices) => "Alerts & Devices",
        (AppLocale::ZhCn, TextKey::CatOverviewLook) => "概览与外观",
        (AppLocale::EnUs, TextKey::CatOverviewLook) => "Overview & Look",
        (AppLocale::ZhCn, TextKey::CatGeneralPlugins) => "通用与扩展",
        (AppLocale::EnUs, TextKey::CatGeneralPlugins) => "General & Plugins",

        // 百宝袋分页标题
        (AppLocale::ZhCn, TextKey::TabMusic) => "音乐",
        (AppLocale::EnUs, TextKey::TabMusic) => "Music",
        (AppLocale::ZhCn, TextKey::TabTodo) => "待办",
        (AppLocale::EnUs, TextKey::TabTodo) => "Todo",
        (AppLocale::ZhCn, TextKey::TabWater) => "饮水",
        (AppLocale::EnUs, TextKey::TabWater) => "Water",
        (AppLocale::ZhCn, TextKey::TabFocus) => "专注",
        (AppLocale::EnUs, TextKey::TabFocus) => "Focus",
        (AppLocale::ZhCn, TextKey::TabSedentary) => "久坐",
        (AppLocale::EnUs, TextKey::TabSedentary) => "Stretch",
        (AppLocale::ZhCn, TextKey::TabWeather) => "天气",
        (AppLocale::EnUs, TextKey::TabWeather) => "Weather",
        (AppLocale::ZhCn, TextKey::TabCalendar) => "日程",
        (AppLocale::EnUs, TextKey::TabCalendar) => "Calendar",
        (AppLocale::ZhCn, TextKey::TabShelf) => "收纳",
        (AppLocale::EnUs, TextKey::TabShelf) => "Shelf",
        (AppLocale::ZhCn, TextKey::TabClipboard) => "剪贴板",
        (AppLocale::EnUs, TextKey::TabClipboard) => "Clipboard",
        (AppLocale::ZhCn, TextKey::TabMail) => "邮箱",
        (AppLocale::EnUs, TextKey::TabMail) => "Mail",
        (AppLocale::ZhCn, TextKey::TabAiQuota) => "AI 额度",
        (AppLocale::EnUs, TextKey::TabAiQuota) => "AI Quota",
        (AppLocale::ZhCn, TextKey::TabAiHub) => "AI",
        (AppLocale::EnUs, TextKey::TabAiHub) => "AI",
        (AppLocale::ZhCn, TextKey::TabCare) => "养宠",
        (AppLocale::EnUs, TextKey::TabCare) => "Pet Care",
        (AppLocale::ZhCn, TextKey::TabWireless) => "无线设备",
        (AppLocale::EnUs, TextKey::TabWireless) => "Wireless",
        (AppLocale::ZhCn, TextKey::TabStock) => "今日行情",
        (AppLocale::EnUs, TextKey::TabStock) => "Markets",
        (AppLocale::ZhCn, TextKey::TabPerf) => "系统性能",
        (AppLocale::EnUs, TextKey::TabPerf) => "System Perf",
        (AppLocale::ZhCn, TextKey::TabToolbox) => "小工具",
        (AppLocale::EnUs, TextKey::TabToolbox) => "Toolbox",

        // 天气分段
        (AppLocale::ZhCn, TextKey::Weather7Days) => "7日",
        (AppLocale::EnUs, TextKey::Weather7Days) => "7D",
        (AppLocale::ZhCn, TextKey::Weather12Hours) => "12时",
        (AppLocale::EnUs, TextKey::Weather12Hours) => "12H",
        (AppLocale::ZhCn, TextKey::WeatherHourlyEmpty) => "暂未获取到未来 12 小时预报，点击刷新重试",
        (AppLocale::EnUs, TextKey::WeatherHourlyEmpty) => {
            "No 12-hour forecast yet — click Refresh to retry"
        }

        // 性能监控
        (AppLocale::ZhCn, TextKey::PerfPausedTitle) => "系统性能监控已暂停",
        (AppLocale::EnUs, TextKey::PerfPausedTitle) => "Performance monitor paused",
        (AppLocale::ZhCn, TextKey::PerfEnableBtn) => "开启系统性能",
        (AppLocale::EnUs, TextKey::PerfEnableBtn) => "Enable Monitor",
        (AppLocale::ZhCn, TextKey::PerfRam) => "内存",
        (AppLocale::EnUs, TextKey::PerfRam) => "RAM",
        (AppLocale::ZhCn, TextKey::PerfTemp) => "温度",
        (AppLocale::EnUs, TextKey::PerfTemp) => "Temp",
        (AppLocale::ZhCn, TextKey::PerfPowerDash) => "功耗 --",
        (AppLocale::EnUs, TextKey::PerfPowerDash) => "Pwr --",
        (AppLocale::ZhCn, TextKey::PerfDiskDash) => "盘 --",
        (AppLocale::EnUs, TextKey::PerfDiskDash) => "Disk --",
        (AppLocale::ZhCn, TextKey::PerfActiveProcs) => "活跃进程",
        (AppLocale::EnUs, TextKey::PerfActiveProcs) => "Top Procs",
        (AppLocale::ZhCn, TextKey::PerfProcCols) => "CPU / 内存",
        (AppLocale::EnUs, TextKey::PerfProcCols) => "CPU / RAM",
        (AppLocale::ZhCn, TextKey::PerfSamplingProcs) => "正在采集进程…",
        (AppLocale::EnUs, TextKey::PerfSamplingProcs) => "Sampling…",

        // 时段问候
        (AppLocale::ZhCn, TextKey::GreetingMorning) => "早安",
        (AppLocale::EnUs, TextKey::GreetingMorning) => "Good morning",
        (AppLocale::ZhCn, TextKey::GreetingNoon) => "午安",
        (AppLocale::EnUs, TextKey::GreetingNoon) => "Good noon",
        (AppLocale::ZhCn, TextKey::GreetingAfternoon) => "下午好",
        (AppLocale::EnUs, TextKey::GreetingAfternoon) => "Good afternoon",
        (AppLocale::ZhCn, TextKey::GreetingEvening) => "晚上好",
        (AppLocale::EnUs, TextKey::GreetingEvening) => "Good evening",
        (AppLocale::ZhCn, TextKey::GreetingLateNight) => "夜深了",
        (AppLocale::EnUs, TextKey::GreetingLateNight) => "Late night",
    }
}

pub const fn localized_category_title(
    locale: AppLocale,
    index: usize,
    fallback: &'static str,
) -> &'static str {
    match index {
        0 => tr(locale, TextKey::CatPet),
        1 => tr(locale, TextKey::CatBag),
        2 => tr(locale, TextKey::CatReminders),
        3 => tr(locale, TextKey::CatTools),
        4 => tr(locale, TextKey::CatMessagesDevices),
        5 => tr(locale, TextKey::CatOverviewLook),
        6 => tr(locale, TextKey::CatGeneralPlugins),
        _ => fallback,
    }
}

pub fn format_short_date(locale: AppLocale, date: NaiveDate) -> String {
    match locale {
        AppLocale::ZhCn => format!("{}月{}日", date.month(), date.day()),
        AppLocale::EnUs => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m = MONTHS
                .get(date.month().saturating_sub(1) as usize)
                .copied()
                .unwrap_or("Jan");
            format!("{m} {}", date.day())
        }
    }
}

pub const fn format_time_of_day_greeting(locale: AppLocale, hour: u32) -> &'static str {
    let key = match hour {
        5..=11 => TextKey::GreetingMorning,
        12..=13 => TextKey::GreetingNoon,
        14..=17 => TextKey::GreetingAfternoon,
        18..=22 => TextKey::GreetingEvening,
        _ => TextKey::GreetingLateNight,
    };
    tr(locale, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_key_has_non_empty_zh_and_en_translations_and_locale_switches_instantly() {
        for &key in TextKey::ALL {
            let zh = tr(AppLocale::ZhCn, key);
            let en = tr(AppLocale::EnUs, key);
            assert!(!zh.trim().is_empty(), "ZhCn missing for {key:?}");
            assert!(!en.trim().is_empty(), "EnUs missing for {key:?}");
        }

        let ctx = egui::Context::default();
        assert_eq!(active_locale(&ctx), AppLocale::ZhCn);
        assert_eq!(l(&ctx, "设置", "Settings"), "设置");
        assert_eq!(l_loc(AppLocale::ZhCn, "开启", "Enable"), "开启");
        set_active_locale(&ctx, AppLocale::EnUs);
        assert_eq!(active_locale(&ctx), AppLocale::EnUs);
        assert_eq!(l(&ctx, "设置", "Settings"), "Settings");
        assert_eq!(l_loc(AppLocale::EnUs, "开启", "Enable"), "Enable");

        let d = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(format_short_date(AppLocale::ZhCn, d), "12月5日");
        assert_eq!(format_short_date(AppLocale::EnUs, d), "Dec 5");
        assert_eq!(format_time_of_day_greeting(AppLocale::ZhCn, 9), "早安");
        assert_eq!(
            format_time_of_day_greeting(AppLocale::EnUs, 9),
            "Good morning"
        );

        let json = serde_json::to_string(&AppLocale::EnUs).unwrap();
        assert_eq!(serde_json::from_str::<AppLocale>(&json).unwrap(), AppLocale::EnUs);
        assert_eq!(
            serde_json::from_str::<AppLocale>(r#""zh_CN""#).unwrap(),
            AppLocale::ZhCn
        );
    }
}
