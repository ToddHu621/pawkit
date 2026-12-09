//! 全局用户设置模型与读写持久化。

use super::{
    atomic_write, config_dir, default_care_tasks, CapsuleWidget, CareTask, ConfigBackupBundle,
    DesktopSkinPreset, EdgeDock, FoodTracker, IslandSoundConfig, OfficeDeskColors, PawAnchorMode,
    PawColor, PawMusicBarMode, PawPreset, PawTab, PawTopShape, PawVisibility, PerfCoreDisplayMode,
    PetDisplayMode, PetProfile, ReminderGroup, ReminderRoute, ReminderRouting, SettingsTheme,
    ToolboxConfig, CONFIG_BACKUP_FORMAT, CONFIG_BACKUP_VERSION,
};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub const SETTINGS_SCHEMA_VERSION: u32 = 2;

fn default_legacy_schema_version() -> u32 {
    1
}

fn default_clipboard_retention_days() -> u16 {
    30
}

fn default_wireless_warn_pct() -> u8 {
    25
}

fn default_wireless_critical_pct() -> u8 {
    15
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

fn default_true_flag() -> bool {
    true
}

fn default_wechat_shortcut() -> String {
    "Ctrl+Alt+W".to_owned()
}

pub(super) fn default_paw_panel_width_pt() -> f32 {
    420.0
}

fn default_paw_free_return_mins() -> u32 {
    3
}

fn default_paw_side_y() -> f32 {
    0.5
}

pub(super) fn default_notice_api_port() -> u16 {
    47921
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
    #[serde(default)]
    pub render_prefer_vulkan: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paw_top_display_id: Option<String>,
    pub paw_free_monitor: Option<usize>,
    pub paw_free_rel_pos: Option<[f32; 2]>,
    pub paw_slingshot_hint_shown: bool,
    #[serde(default = "default_true_flag")]
    pub paw_emphasis_enabled: bool,
    #[serde(default = "default_true_flag")]
    pub paw_top_auto_avoid: bool,
    #[serde(default)]
    pub paw_avoid_full_hide: bool,
    #[serde(default)]
    pub paw_click_through_mode: bool,
    #[serde(default = "default_true_flag")]
    pub paw_hotkey_enabled: bool,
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
    #[serde(default)]
    pub island_sound: IslandSoundConfig,

    // 宠物档案与日常自主陪伴
    pub profile: PetProfile,
    pub auto_schedule: bool,
    pub window_perch_enabled: bool,
    pub cat_pawprints: bool,
    pub window_ledge_garden: bool,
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
    #[serde(default)]
    pub weather_source: crate::care::WeatherSource,
    #[serde(default)]
    pub qweather_api_host: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_pinned_app: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub music_ignored_apps: Vec<String>,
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
    #[serde(default = "default_true_flag")]
    pub clipboard_click_to_paste: bool,
    #[serde(default = "default_clipboard_retention_days")]
    pub clipboard_retention_days: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clipboard_ignored_apps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clipboard_snippets: Vec<crate::assist::safe_clipboard::ClipSnippet>,
    #[serde(default)]
    pub shelf_swap_drag_buttons: bool,
    pub mail_otp: crate::assist::mail_otp::MailOtpConfig,
    #[serde(default)]
    pub ai_quota: crate::assist::ai_quota::AiQuotaConfig,
    #[serde(default)]
    pub ai_sessions: crate::assist::ai_sessions::AiSessionsConfig,
    #[serde(default)]
    pub stock_watch: crate::assist::stock_watch::StockWatchConfig,
    #[serde(default = "default_true_flag")]
    pub perf_monitor_enabled: bool,
    #[serde(default)]
    pub perf_core_display: PerfCoreDisplayMode,
    #[serde(default)]
    pub perf_show_remaining: bool,
    #[serde(default)]
    pub perf_traffic_period_days: u8,
    #[serde(default)]
    pub toolbox: ToolboxConfig,
    #[serde(default)]
    pub ai_quota_tab_migrated_v1: bool,
    #[serde(default)]
    pub wireless_tab_migrated_v1: bool,
    #[serde(default)]
    pub toolbox_tab_migrated_v1: bool,
    #[serde(default)]
    pub perf_tab_migrated_v1: bool,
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
    pub capsule_show_input_lamp: bool,
    #[serde(default)]
    pub capsule_perf_metrics: Vec<crate::assist::PerfMetricKind>,
    #[serde(default)]
    pub capsule_wireless_ring_only: bool,
    #[serde(default)]
    pub capsule_wireless_pinned: Vec<String>,
    #[serde(default)]
    pub capsule_wireless_only_selected: bool,
    #[serde(default = "default_wireless_warn_pct")]
    pub wireless_warn_pct: u8,
    #[serde(default = "default_wireless_critical_pct")]
    pub wireless_critical_pct: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wireless_device_aliases: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wireless_hidden_devices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wireless_device_order: Vec<String>,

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
    pub pin_across_virtual_desktops: bool,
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
    #[serde(default)]
    pub mcp_enabled: bool,
    #[serde(default = "default_true_flag")]
    pub mcp_allow_notify: bool,
    #[serde(default = "default_true_flag")]
    pub mcp_allow_calendar_create: bool,
    #[serde(default = "default_true_flag")]
    pub mcp_allow_todo_add: bool,
    #[serde(default = "default_true_flag")]
    pub mcp_allow_todo_manage: bool,
    #[serde(default = "default_true_flag")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub auto_install_update_on_exit: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ignored_update_version: String,
    #[serde(default)]
    pub locale: crate::ui::i18n::AppLocale,

    // 全屏防打扰、双击修饰键唤起、灵动岛上下文感知与按需调试日志（v3 原生交互升级）
    #[serde(default)]
    pub game_mode_enabled: bool,
    #[serde(default = "default_true_flag")]
    pub ignore_hotkeys_on_fullscreen: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wakeup_blacklist_apps: Vec<String>,
    #[serde(default)]
    pub double_tap_modifier: crate::shell::quick_trigger::DoubleTapModifier,
    #[serde(default)]
    pub double_tap_action: crate::shell::quick_trigger::DoubleTapAction,
    #[serde(default = "default_true_flag")]
    pub context_capsule_enabled: bool,
    #[serde(default)]
    pub debug_logging_enabled: bool,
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
            render_prefer_vulkan: false,
            render_compat_reason: String::new(),
            settings_theme: SettingsTheme::CreamLight,
            desktop_skin: DesktopSkinPreset::FluidCloud,

            paw_preset: PawPreset::default(),
            paw_custom_color: PawColor::default(),
            paw_visibility: PawVisibility::default(),
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_top_shape: PawTopShape::Capsule,
            paw_top_x: 0.5,
            paw_taskbar_prefer_alt: false,
            paw_side_y: default_paw_side_y(),
            paw_top_monitor: None,
            paw_top_display_id: None,
            paw_free_monitor: None,
            paw_free_rel_pos: None,
            paw_slingshot_hint_shown: false,
            paw_emphasis_enabled: true,
            paw_top_auto_avoid: true,
            paw_avoid_full_hide: false,
            paw_click_through_mode: false,
            paw_hotkey_enabled: true,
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
            island_sound: IslandSoundConfig::default(),

            profile: PetProfile::default(),
            auto_schedule: true,
            window_perch_enabled: true,
            cat_pawprints: false,
            window_ledge_garden: false,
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
            weather_source: crate::care::WeatherSource::OpenMeteo,
            qweather_api_host: String::new(),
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
            music_pinned_app: None,
            music_ignored_apps: Vec::new(),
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
            clipboard_click_to_paste: true,
            clipboard_retention_days: default_clipboard_retention_days(),
            clipboard_ignored_apps: Vec::new(),
            clipboard_snippets: Vec::new(),
            shelf_swap_drag_buttons: false,
            mail_otp: crate::assist::mail_otp::MailOtpConfig::default(),
            ai_quota: crate::assist::ai_quota::AiQuotaConfig::default(),
            ai_sessions: crate::assist::ai_sessions::AiSessionsConfig::default(),
            stock_watch: crate::assist::stock_watch::StockWatchConfig::default(),
            perf_monitor_enabled: true,
            perf_core_display: PerfCoreDisplayMode::Auto,
            perf_show_remaining: false,
            perf_traffic_period_days: 0,
            toolbox: ToolboxConfig::default(),
            ai_quota_tab_migrated_v1: true,
            wireless_tab_migrated_v1: true,
            toolbox_tab_migrated_v1: true,
            perf_tab_migrated_v1: true,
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
            capsule_show_input_lamp: false,
            capsule_perf_metrics: Vec::new(),
            capsule_wireless_ring_only: false,
            capsule_wireless_pinned: Vec::new(),
            capsule_wireless_only_selected: false,
            wireless_warn_pct: default_wireless_warn_pct(),
            wireless_critical_pct: default_wireless_critical_pct(),
            wireless_device_aliases: BTreeMap::new(),
            wireless_hidden_devices: Vec::new(),
            wireless_device_order: Vec::new(),
            schema_version: SETTINGS_SCHEMA_VERSION,
            plugin_configs: BTreeMap::new(),
            disabled_plugins: BTreeSet::new(),
            enabled_external_plugins: BTreeSet::new(),
            custom_theme_pack_id: None,
            oled_pixel_shift: false,
            pin_across_virtual_desktops: true,
            backdrop_luma_adapt: true,
            desktop_skin_opacity_pct: None,
            desktop_skin_blur_override: None,
            notice_api_enabled: false,
            notice_api_port: default_notice_api_port(),
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            auto_check_updates: true,
            auto_install_update_on_exit: false,
            ignored_update_version: String::new(),
            locale: crate::ui::i18n::AppLocale::ZhCn,
            game_mode_enabled: false,
            ignore_hotkeys_on_fullscreen: true,
            wakeup_blacklist_apps: Vec::new(),
            double_tap_modifier: crate::shell::quick_trigger::DoubleTapModifier::default(),
            double_tap_action: crate::shell::quick_trigger::DoubleTapAction::default(),
            context_capsule_enabled: true,
            debug_logging_enabled: false,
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

    /// 按用户自定义隐藏名单、别名与排序整理已连接的无线设备列表。
    pub fn apply_wireless_device_prefs(
        &self,
        raw: Vec<crate::assist::BtDevice>,
    ) -> Vec<crate::assist::BtDevice> {
        let mut out: Vec<crate::assist::BtDevice> = raw
            .into_iter()
            .filter(|d| !self.wireless_hidden_devices.iter().any(|id| id == &d.id))
            .map(|mut d| {
                if let Some(alias) = self
                    .wireless_device_aliases
                    .get(&d.id)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    d.name = alias.to_owned();
                }
                d
            })
            .collect();
        if !self.wireless_device_order.is_empty() {
            out.sort_by_key(|d| {
                self.wireless_device_order
                    .iter()
                    .position(|id| id == &d.id)
                    .unwrap_or(usize::MAX)
            });
        }
        out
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
    pub(super) fn load_from_path(p: &std::path::Path) -> (Self, bool) {
        let (s, should_save, _) = Self::load_from_path_with_first_run(p);
        (s, should_save)
    }

    pub(super) fn load_from_path_with_first_run(p: &std::path::Path) -> (Self, bool, bool) {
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

    pub fn paw_is_topmost(&self) -> bool {
        self.paw_topmost.unwrap_or(self.topmost)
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
        portable.paw_top_display_id = None;
        portable.paw_free_monitor = None;
        portable.render_prefer_vulkan = false;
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
