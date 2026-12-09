//! 宿主插件协调中心：
//! - 注册全部 17 个内置 Pawkit 插件，并与现有 `Settings` 功能开关及后台服务双向同步；
//! - 按需启动/回收外部隔离插件宿主 `ExternalPluginHost`（绝不在 `CompanionApp::new` 中启动子进程）；
//! - 零空转同步外部插件通知、宠物互动信号、声明式面板/胶囊以及自定义外部主题包覆盖层。

use super::*;
use crate::config::PawTab;
use crate::ui::theme::{set_custom_theme_override, DesktopSkinPalette};
use pawkit_core::{
    NoticeRequest, PawkitPlugin, PetSignal, PluginCategory, PluginMeta, PluginOrigin,
    PluginRegistry, PluginRunState, PluginTickOutput,
};
use pawkit_ext::ExternalPluginHost;
use std::collections::BTreeSet;
use std::path::PathBuf;

struct BuiltinPluginAdapter {
    meta: PluginMeta,
    state: PluginRunState,
    status_text: String,
}

impl BuiltinPluginAdapter {
    fn new(meta: PluginMeta) -> Self {
        Self {
            meta,
            state: PluginRunState::Active,
            status_text: "运行中".into(),
        }
    }
}

impl PawkitPlugin for BuiltinPluginAdapter {
    fn meta(&self) -> PluginMeta {
        self.meta.clone()
    }

    fn on_load(&mut self, _config: &serde_json::Value) {
        self.state = PluginRunState::Active;
        self.status_text = "运行中".into();
    }

    fn on_unload(&mut self) {
        self.state = PluginRunState::Disabled;
        self.status_text = "已停用".into();
    }

    fn current_status(&self) -> (PluginRunState, String) {
        (self.state, self.status_text.clone())
    }
}

#[allow(clippy::too_many_arguments)]
fn inline_builtin_meta(
    id: &str,
    name: &str,
    description: &str,
    category: PluginCategory,
    has_panel: bool,
    has_capsule: bool,
    has_settings: bool,
    keywords: &[&str],
) -> PluginMeta {
    PluginMeta {
        id: id.into(),
        name: name.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: description.into(),
        author: "Pawkit".into(),
        category,
        origin: PluginOrigin::Builtin,
        default_enabled: true,
        has_panel,
        has_capsule,
        has_settings,
        keywords: keywords.iter().map(|kw| (*kw).to_string()).collect(),
    }
}

/// 判断「设备与按键守护」内置插件旗下任意提醒开关是否处于启用状态。
pub(super) fn device_hud_enabled(settings: &Settings) -> bool {
    settings.bluetooth_battery_remind
        || settings.bluetooth_connection_remind
        || settings.system_status_remind
        || settings.ime_switch_remind
        || settings.privacy_device_remind
        || settings.network_status_remind
        || settings.power_status_remind
        || settings.audio_output_remind
        || settings.usb_device_remind
        || settings.display_change_remind
}

/// 综合持久化 `disabled_plugins` 与各内置模块的独立开关，推导当前生效的停用插件集合。
pub(crate) fn effective_disabled_plugins(settings: &Settings) -> BTreeSet<String> {
    let mut disabled = settings.disabled_plugins.clone();
    let bridged = [
        ("music", settings.lyrics_enabled),
        ("water", settings.water_enabled),
        ("sedentary", settings.sedentary_enabled),
        ("weather", settings.weather_enabled),
        ("calendar", settings.calendar_enabled),
        ("clipboard", settings.safe_clipboard_enabled),
        ("mail-otp", settings.mail_otp.enabled),
        ("ai-quota", settings.ai_quota.enabled),
        ("ai-sessions", settings.ai_sessions.enabled),
        ("stock-watch", settings.stock_watch.enabled),
        ("perf-monitor", settings.perf_monitor_enabled),
        ("messenger", settings.wechat_flash_enabled),
        ("device-hud", device_hud_enabled(settings)),
        ("offwork", settings.offwork_remind_enabled),
    ];
    for (id, enabled) in bridged {
        if !enabled {
            disabled.insert(id.to_string());
        }
    }
    disabled
}

/// 保持指定内置插件在 `settings.disabled_plugins` 中的标记与其专属开关一致。
pub(super) fn sync_builtin_disabled_entry(settings: &mut Settings, plugin_id: &str, enabled: bool) {
    if enabled {
        settings.disabled_plugins.remove(plugin_id);
    } else {
        settings.disabled_plugins.insert(plugin_id.to_string());
    }
}

/// 按固定规范顺序返回全部内置 Pawkit 插件的元数据清单（17 项核心能力 + 百宝袋独立小工具插件，共 23 项）。
pub(crate) fn builtin_plugin_metas() -> Vec<PluginMeta> {
    let mut list = vec![
        // 1. music
        crate::assist::lyrics::plugin_meta(),
        // 2. todo
        inline_builtin_meta(
            "todo",
            "待办清单",
            "每日与周期重复待办管理，支持快速勾选与跨界面同步",
            PluginCategory::Efficiency,
            true,
            false,
            true,
            &["todo", "task", "待办", "清单", "任务"],
        ),
        // 3. water
        inline_builtin_meta(
            "water",
            "喝水提醒",
            "定时补水提醒与每日饮水目标打卡追踪",
            PluginCategory::Health,
            true,
            false,
            true,
            &["water", "hydrate", "drink", "喝水", "饮水", "补水"],
        ),
        // 4. focus
        inline_builtin_meta(
            "focus",
            "专注",
            "沉浸式专注与休息倒计时，百宝袋实时展示进度",
            PluginCategory::Health,
            true,
            true,
            true,
            &["focus", "pomodoro", "timer", "专注", "番茄专注", "番茄钟"],
        ),
        // 5. sedentary
        inline_builtin_meta(
            "sedentary",
            "久坐提醒",
            "连续办公计时与起身伸展提醒，呵护肩颈与腰椎健康",
            PluginCategory::Health,
            true,
            false,
            true,
            &["sedentary", "stretch", "stand", "久坐", "伸展", "起身"],
        ),
        // 6. weather
        crate::care::plugin_meta(),
        // 7. calendar
        crate::assist::calendar::plugin_meta(),
        // 8. shelf
        inline_builtin_meta(
            "shelf",
            "毛线球置物架",
            "常用文件快捷暂存架，支持拖入暂存与只读拖出分享",
            PluginCategory::Efficiency,
            true,
            false,
            true,
            &["shelf", "file", "drag", "毛线球", "置物架", "收纳", "文件"],
        ),
        // 9. clipboard
        crate::assist::safe_clipboard::plugin_meta(),
        // 10. mail-otp
        crate::assist::mail_otp::plugin_meta(),
        // 11. ai-quota
        crate::assist::ai_quota::plugin_meta(),
        // 12. pet-care
        inline_builtin_meta(
            "pet-care",
            "爱宠与护理",
            "养宠周期护理任务打卡与口粮开袋余量追踪",
            PluginCategory::PetCare,
            true,
            false,
            true,
            &["pet", "care", "food", "爱宠", "养宠", "护理", "口粮"],
        ),
        // 13. messenger
        crate::assist::messenger::plugin_meta(),
        // 14. device-hud
        crate::assist::bluetooth::plugin_meta(),
        // 15. offwork
        inline_builtin_meta(
            "offwork",
            "下班守望",
            "临近下班与到点收工温柔提醒，帮你准时结束一天工作",
            PluginCategory::Health,
            false,
            false,
            true,
            &["offwork", "clock", "下班", "守望", "收工"],
        ),
        // 16. stock-watch
        crate::assist::stock_watch::plugin_meta(),
        // 17. ai-sessions
        crate::assist::ai_sessions::plugin_meta(),
        // 18. perf-monitor
        crate::assist::perf_monitor::plugin_meta(),
    ];
    // 18..=23. 百宝袋独立小工具插件（自由安装/移除，启用后在「小工具」页以 App 图标呈现）
    for tool in crate::assist::toolbox_data::ToolboxTool::ALL {
        list.push(tool.plugin_meta());
    }
    list
}

/// 按固定顺序构建全部 17 个内置 Pawkit 插件的微内核注册表。
pub(super) fn build_builtin_registry(settings: &Settings) -> PluginRegistry {
    let mut registry = PluginRegistry::new();
    for meta in builtin_plugin_metas() {
        let _ = registry.register(Box::new(BuiltinPluginAdapter::new(meta)));
    }
    registry.sync_configs(&settings.plugin_configs);
    registry.sync_disabled_set(&effective_disabled_plugins(settings));
    registry
}

/// 外部插件搜索根目录：`[用户配置目录/plugins, 可执行文件同级/plugins]`。
pub(super) fn plugin_search_roots() -> Vec<PathBuf> {
    let mut roots = vec![pawkit_core::plugins_dir()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let bundled = exe_dir.join("plugins");
            if !roots.contains(&bundled) {
                roots.push(bundled);
            }
        }
    }
    roots
}

/// 外部主题包搜索根目录：`[用户配置目录/themes, 可执行文件同级/themes]`。
pub(super) fn theme_search_roots() -> Vec<PathBuf> {
    let mut roots = vec![pawkit_core::themes_dir()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let bundled = exe_dir.join("themes");
            if !roots.contains(&bundled) {
                roots.push(bundled);
            }
        }
    }
    roots
}

/// 判断给定插件 ID 是否属于宿主内置插件（17 项核心能力 + 百宝袋独立小工具）。
pub(crate) fn is_builtin_plugin_id(plugin_id: &str) -> bool {
    matches!(
        plugin_id,
        "music"
            | "todo"
            | "water"
            | "focus"
            | "sedentary"
            | "weather"
            | "calendar"
            | "shelf"
            | "clipboard"
            | "mail-otp"
            | "ai-quota"
            | "pet-care"
            | "messenger"
            | "device-hud"
            | "offwork"
            | "stock-watch"
            | "ai-sessions"
            | "perf-monitor"
    ) || crate::assist::toolbox_data::ToolboxTool::is_toolbox_plugin_id(plugin_id)
}

/// 判断指定插件在 `Settings` 中是否处于生效启用状态（内置插件同时校验独立开关与 `disabled_plugins`，外部插件校验显式白名单）。
pub(crate) fn plugin_enabled_in_settings(settings: &Settings, plugin_id: &str) -> bool {
    if !is_builtin_plugin_id(plugin_id) {
        return settings.enabled_external_plugins.contains(plugin_id);
    }
    if settings.disabled_plugins.contains(plugin_id) {
        return false;
    }
    match plugin_id {
        "music" => settings.lyrics_enabled,
        "water" => settings.water_enabled,
        "sedentary" => settings.sedentary_enabled,
        "weather" => settings.weather_enabled,
        "calendar" => settings.calendar_enabled,
        "clipboard" => settings.safe_clipboard_enabled,
        "mail-otp" => settings.mail_otp.enabled,
        "ai-quota" => settings.ai_quota.enabled,
        "ai-sessions" => settings.ai_sessions.enabled,
        "stock-watch" => settings.stock_watch.enabled,
        "perf-monitor" => settings.perf_monitor_enabled,
        "messenger" => settings.wechat_flash_enabled,
        "device-hud" => device_hud_enabled(settings),
        "offwork" => settings.offwork_remind_enabled,
        _ => true,
    }
}

/// 统一设置插件启停状态并保持 `disabled_plugins`、模块独立 `.enabled` 开关与百宝袋分页可见性严格同步。
pub(crate) fn set_plugin_enabled_in_settings(
    settings: &mut Settings,
    plugin_id: &str,
    enabled: bool,
) {
    if !is_builtin_plugin_id(plugin_id) {
        if enabled {
            settings.enabled_external_plugins.insert(plugin_id.to_string());
        } else {
            settings.enabled_external_plugins.remove(plugin_id);
        }
        settings.disabled_plugins.remove(plugin_id);
        return;
    }
    sync_builtin_disabled_entry(settings, plugin_id, enabled);
    match plugin_id {
        "mail-otp" => settings.mail_otp.enabled = enabled,
        "ai-quota" => settings.ai_quota.enabled = enabled,
        "ai-sessions" => {
            settings.ai_sessions.enabled = enabled;
            if enabled && !settings.paw_enabled_tabs.contains(&PawTab::AiQuota) {
                settings.paw_enabled_tabs.push(PawTab::AiQuota);
                settings.sanitize();
            }
        }
        "stock-watch" => {
            settings.stock_watch.enabled = enabled;
            if enabled {
                if !settings.paw_enabled_tabs.contains(&PawTab::Stock) {
                    settings.paw_enabled_tabs.push(PawTab::Stock);
                }
            } else if settings.paw_enabled_tabs.len() > 1 {
                settings.paw_enabled_tabs.retain(|t| *t != PawTab::Stock);
            }
            settings.sanitize();
        }
        "perf-monitor" => {
            settings.perf_monitor_enabled = enabled;
            if enabled {
                if !settings.paw_enabled_tabs.contains(&PawTab::Perf) {
                    if let Some(tb_idx) = settings
                        .paw_enabled_tabs
                        .iter()
                        .position(|t| *t == PawTab::Toolbox)
                    {
                        settings.paw_enabled_tabs.insert(tb_idx, PawTab::Perf);
                    } else {
                        settings.paw_enabled_tabs.push(PawTab::Perf);
                    }
                }
            } else if settings.paw_enabled_tabs.len() > 1 {
                settings.paw_enabled_tabs.retain(|t| *t != PawTab::Perf);
            }
            settings.sanitize();
        }
        "weather" => settings.weather_enabled = enabled,
        "calendar" => settings.calendar_enabled = enabled,
        "clipboard" => settings.safe_clipboard_enabled = enabled,
        "music" => settings.lyrics_enabled = enabled,
        "water" => settings.water_enabled = enabled,
        "sedentary" => settings.sedentary_enabled = enabled,
        "messenger" => settings.wechat_flash_enabled = enabled,
        "device-hud" => {
            settings.bluetooth_battery_remind = enabled;
            settings.bluetooth_connection_remind = enabled;
            settings.system_status_remind = enabled;
            settings.ime_switch_remind = enabled;
            settings.privacy_device_remind = enabled;
            settings.network_status_remind = enabled;
            settings.power_status_remind = enabled;
            settings.audio_output_remind = enabled;
            settings.usb_device_remind = enabled;
            settings.display_change_remind = enabled;
        }
        "offwork" => settings.offwork_remind_enabled = enabled,
        _ => {}
    }
}

/// 在插件中心启停插件时同步持久化状态（委派至统一的 `set_plugin_enabled_in_settings`）。
pub(super) fn apply_builtin_plugin_toggle(
    settings: &mut Settings,
    plugin_id: &str,
    enabled: bool,
) {
    set_plugin_enabled_in_settings(settings, plugin_id, enabled);
}

/// 将拥有专属百宝袋标签页的内置插件 ID 映射至对应 `PawTab`。
pub(super) fn builtin_plugin_paw_tab(plugin_id: &str) -> Option<PawTab> {
    match plugin_id {
        "music" => Some(PawTab::Music),
        "todo" => Some(PawTab::Todo),
        "water" => Some(PawTab::Water),
        "focus" => Some(PawTab::Focus),
        "sedentary" => Some(PawTab::Sedentary),
        "weather" => Some(PawTab::Weather),
        "calendar" => Some(PawTab::Calendar),
        "shelf" => Some(PawTab::Shelf),
        "clipboard" => Some(PawTab::Clipboard),
        "mail-otp" => Some(PawTab::Mail),
        "ai-quota" => Some(PawTab::AiQuota),
        "ai-sessions" => Some(PawTab::AiQuota),
        "pet-care" => Some(PawTab::Care),
        "device-hud" => Some(PawTab::Wireless),
        "stock-watch" => Some(PawTab::Stock),
        "perf-monitor" => Some(PawTab::Perf),
        id if crate::assist::toolbox_data::ToolboxTool::is_toolbox_plugin_id(id) => {
            Some(PawTab::Toolbox)
        }
        _ => None,
    }
}

/// 将插件发出的 `NoticeRequest` 转换为统一通知队列 `NotifyItem`。
pub(super) fn notice_request_to_notify_item(
    fallback_plugin_id: &str,
    req: NoticeRequest,
) -> NotifyItem {
    let plugin_id = if req.plugin_id.trim().is_empty() {
        fallback_plugin_id.to_string()
    } else {
        req.plugin_id
    };
    let raw_key = req.dedup_key.trim();
    let dedup_key = if raw_key.is_empty() {
        format!("plugin:{plugin_id}:{}", req.title)
    } else {
        format!("plugin:{plugin_id}:{raw_key}")
    };
    let priority = if req.urgent {
        NotifyPriority::High
    } else {
        NotifyPriority::Normal
    };
    let duration_secs = f64::from(req.duration_secs.clamp(2, 60));

    let mut item = NotifyItem::simple(
        dedup_key,
        NotifyCategory::Plugin,
        priority,
        req.title,
        req.body,
        duration_secs,
    );
    if let Some(action_id) = req
        .action_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        item.action_label = req
            .action_label
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| Some("执行".to_string()));
        item.action = NotifyAction::PluginAction {
            plugin_id,
            action_id,
            payload: req.action_payload,
        };
    }
    item
}

impl CompanionApp {
    /// 仅由原生桌面外壳 `Shell::new` 启动外部隔离插件后台宿主，保证无头测试与 `CompanionApp::new` 零子进程开销。
    pub fn start_external_plugins(&mut self) {
        if self.external_plugins.is_some() {
            return;
        }
        let ctx = self.egui_ctx.clone();
        let host = ExternalPluginHost::start_with_enabled(
            plugin_search_roots(),
            self.settings.enabled_external_plugins.clone(),
            move || {
                ctx.request_repaint();
            },
        );
        host.sync_state_if_changed(
            &self.settings.enabled_external_plugins,
            &self.settings.plugin_configs,
        );
        self.external_plugins = Some(host);
    }

    /// 立即同步受指定内置插件开关影响的后台服务状态。
    pub(super) fn sync_builtin_service_for_plugin(&mut self, plugin_id: &str) {
        match plugin_id {
            "mail-otp" => {
                self.mail_svc.sync_config(self.settings.mail_otp.clone());
            }
            "ai-quota" => {
                let mut cfg = self.settings.ai_quota.clone();
                if self.settings.disabled_plugins.contains("ai-quota") {
                    cfg.enabled = false;
                }
                self.ai_quota_svc.sync_config(cfg);
            }
            "ai-sessions" => {
                let enabled = self.settings.ai_sessions.enabled
                    && !self.settings.disabled_plugins.contains("ai-sessions");
                self.settings.ai_sessions.enabled = enabled;
                sync_builtin_disabled_entry(&mut self.settings, "ai-sessions", enabled);
                let mut cfg = self.settings.ai_sessions.clone();
                cfg.enabled = enabled;
                self.ai_sessions_svc.sync(&cfg);
                if !enabled {
                    self.notify_queue.clear_category(NotifyCategory::AiSession);
                    self.sync_bubble_from_queue();
                    self.renderer.paw_panel.set_ai_sessions_snapshot(None);
                    self.settings_ui.ai_sessions_snap = Default::default();
                }
            }
            "stock-watch" => {
                let mut stock_cfg = self.settings.stock_watch.clone();
                if self.settings.disabled_plugins.contains("stock-watch") {
                    stock_cfg.enabled = false;
                }
                self.stock_svc.update_config(stock_cfg);
                let eff = self.settings.effective_paw_enabled_tabs();
                if !eff.contains(&self.renderer.paw_panel.active_tab) {
                    self.renderer.paw_panel.active_tab = self.settings.paw_default_tab;
                }
            }
            "weather" => {
                self.weather_svc.sync_config_with_positions(
                    self.settings.weather_enabled,
                    &self.settings.office_city,
                    self.settings.office_position.clone(),
                    &self.settings.home_city,
                    self.settings.home_position.clone(),
                );
            }
            "calendar" | "music" => {
                self.sync_lyrics_and_calendar_configs_if_changed();
            }
            "clipboard" => {
                self.clip_svc
                    .set_enabled(self.settings.safe_clipboard_enabled);
            }
            "water" => {
                if !self.settings.water_enabled {
                    self.health.water_elapsed_secs = 0.0;
                    self.notify_queue.clear_category(NotifyCategory::Hydration);
                    self.sync_bubble_from_queue();
                }
            }
            "sedentary" => {
                if !self.settings.sedentary_enabled {
                    self.health.reset_sedentary_timer();
                    self.notify_queue.clear_category(NotifyCategory::Sedentary);
                    self.sync_bubble_from_queue();
                }
            }
            "messenger" => {
                if !self.settings.wechat_flash_enabled {
                    self.notify_queue.clear_category(NotifyCategory::Messenger);
                    self.sync_bubble_from_queue();
                }
            }
            "offwork" => {
                if !self.settings.offwork_remind_enabled {
                    self.notify_queue.clear_category(NotifyCategory::OffWork);
                    self.sync_bubble_from_queue();
                }
            }
            id if crate::assist::toolbox_data::ToolboxTool::is_toolbox_plugin_id(id) => {
                let vol_installed = crate::assist::toolbox_data::ToolboxTool::Volume
                    .is_installed(&self.settings.disabled_plugins);
                self.audio_mixer_svc.set_enabled(vol_installed);
                let shot_installed = crate::assist::toolbox_data::ToolboxTool::Screenshot
                    .is_installed(&self.settings.disabled_plugins);
                if !shot_installed {
                    crate::assist::screenshot::close_all_pins();
                }
                let pin_installed = crate::assist::toolbox_data::ToolboxTool::WindowPin
                    .is_installed(&self.settings.disabled_plugins);
                if !pin_installed {
                    self.window_pin_svc.restore_all_managed();
                }
                if self.managed_by_shell {
                    self.screenshot_svc.sync_hotkey_config(
                        shot_installed,
                        &self.settings.toolbox.screenshot,
                    );
                    self.window_pin_svc.sync_hotkey_config(
                        pin_installed,
                        &self.settings.toolbox.window_pin,
                    );
                }
                self.renderer
                    .paw_panel
                    .toolbox_state
                    .ensure_subview_installed(&self.settings.disabled_plugins);
            }
            _ => {}
        }
    }

    /// 立即解析并应用当前选中的外部主题包覆盖色板（主题重载或切换后务必调用）。
    pub(super) fn apply_active_theme_pack(&mut self, ctx: &egui::Context) {
        self.last_theme_pack_id = self.settings.custom_theme_pack_id.clone();
        let palette = self
            .settings
            .custom_theme_pack_id
            .as_deref()
            .and_then(|id| self.theme_packs.get(id))
            .map(DesktopSkinPalette::from_theme_pack);
        set_custom_theme_override(ctx, palette);
    }

    /// 检测插件启停集合、插件配置与外部主题包选择变化并按需同步（无变化时零分配/零通信）。
    pub(super) fn sync_plugins_and_themes_if_changed(&mut self, ctx: &egui::Context) {
        let cur_disabled = effective_disabled_plugins(&self.settings);
        if cur_disabled != self.last_plugin_sync_sig.0
            || self.settings.plugin_configs != self.last_plugin_sync_sig.1
        {
            self.plugin_registry
                .sync_configs(&self.settings.plugin_configs);
            self.plugin_registry.sync_disabled_set(&cur_disabled);
            let vol_installed = crate::assist::toolbox_data::ToolboxTool::Volume
                .is_installed(&self.settings.disabled_plugins);
            self.audio_mixer_svc.set_enabled(vol_installed);
            self.renderer
                .paw_panel
                .toolbox_state
                .ensure_subview_installed(&self.settings.disabled_plugins);
            self.last_plugin_sync_sig = (cur_disabled, self.settings.plugin_configs.clone());
        }

        if let Some(host) = &self.external_plugins {
            host.sync_state_if_changed(
                &self.settings.enabled_external_plugins,
                &self.settings.plugin_configs,
            );
        }

        if self.settings.custom_theme_pack_id != self.last_theme_pack_id {
            self.apply_active_theme_pack(ctx);
        }
    }

    /// 消费单次插件输出：投递通知到统一队列并按当前模式翻译宠物互动信号。
    pub(super) fn apply_plugin_tick_output(&mut self, plugin_id: &str, output: PluginTickOutput) {
        for notice in output.notices {
            let item = notice_request_to_notify_item(plugin_id, notice);
            self.push_notify_item(item);
        }
        for signal in output.pet_signals {
            self.apply_pet_signal(signal);
        }
    }

    fn apply_pet_signal(&mut self, signal: PetSignal) {
        if self.settings.edge_dock.is_some()
            || self.settings.office_mode
            || self.health.pomo.focus_session_active()
            || self.user_hidden
            || self.main_fullscreen_hidden
        {
            return;
        }
        match signal {
            PetSignal::AlertPeek => {
                self.nudge_sit_up_alert(60);
            }
            PetSignal::Celebrate => {
                if self.stage.behavior.phase == Phase::Rest
                    && self.stage.behavior.active_sitting_action.is_none()
                {
                    if self.stage.behavior.current == Activity::FrontSit {
                        self.stage
                            .behavior
                            .request_sitting_action_for_secs(SittingAction::PetHead, 45);
                    } else if self.stage.behavior.can_request_prop(Activity::Play)
                        && !matches!(
                            self.stage.behavior.current,
                            Activity::Eat | Activity::Drink | Activity::BedSleep
                        )
                    {
                        self.stage.behavior.request_for_secs(Activity::Play, 45);
                    }
                }
            }
            PetSignal::Stretch => {
                if self.stage.behavior.phase == Phase::Rest
                    && !matches!(self.stage.behavior.current, Activity::Eat | Activity::Drink)
                {
                    self.stage.behavior.request_gesture(true);
                }
            }
            PetSignal::WarmGreet => {
                if self.stage.behavior.current == Activity::FrontSit
                    && self.stage.behavior.active_sitting_action.is_none()
                {
                    self.stage
                        .behavior
                        .request_sitting_action_for_secs(SittingAction::Blink, 45);
                }
            }
        }
    }

    /// 汇总内置插件注册表、外部插件宿主与主题包快照并推送到 UI 状态（不主动触发重绘，保持静息零 CPU）。
    pub(super) fn push_plugin_and_theme_snapshots(&mut self) {
        let mut merged = self.plugin_registry.snapshot();
        let mail_snap = self.mail_svc.snapshot();
        for info in &mut merged.plugins {
            if !info.enabled {
                continue;
            }
            match info.meta.id.as_str() {
                "mail-otp" => {
                    use crate::assist::mail_otp::MailConnectionPhase;
                    match mail_snap.phase {
                        MailConnectionPhase::Error => {
                            info.state = PluginRunState::Error;
                            info.status_text = if mail_snap.badge_text.trim().is_empty() {
                                "连接异常".into()
                            } else {
                                mail_snap.badge_text.clone()
                            };
                        }
                        MailConnectionPhase::NeedsConfig => {
                            info.state = PluginRunState::NeedsConfig;
                            info.status_text = if mail_snap.badge_text.trim().is_empty() {
                                "待配置邮箱".into()
                            } else {
                                mail_snap.badge_text.clone()
                            };
                        }
                        MailConnectionPhase::Testing => {
                            info.state = PluginRunState::Active;
                            info.status_text = "测试中…".into();
                        }
                        MailConnectionPhase::Connected => {
                            info.state = PluginRunState::Active;
                            info.status_text = "守望中".into();
                        }
                        MailConnectionPhase::Disabled => {
                            if self.settings.mail_otp.email.trim().is_empty() {
                                info.state = PluginRunState::NeedsConfig;
                                info.status_text = "待配置邮箱".into();
                            }
                        }
                    }
                }
                "ai-quota" if self.settings.ai_quota.accounts.is_empty() => {
                    info.state = PluginRunState::NeedsConfig;
                    info.status_text = "待接入账号".into();
                }
                "ai-sessions" => {
                    let snap = self.ai_sessions_svc.snapshot();
                    if let Some(err) = snap
                        .last_error
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                    {
                        info.state = PluginRunState::Error;
                        info.status_text = err.to_string();
                    } else if snap.last_scan_ts.is_some()
                        && !snap.has_any_root()
                        && snap.sessions.is_empty()
                    {
                        info.state = PluginRunState::NeedsConfig;
                        info.status_text = "未检测到本地会话目录".into();
                    } else if snap.blocked_count > 0 {
                        info.state = PluginRunState::Active;
                        info.status_text = format!("{} 个等待操作", snap.blocked_count);
                    } else if snap.active_count > 0 {
                        info.state = PluginRunState::Active;
                        info.status_text = format!("{} 个进行中", snap.active_count);
                    } else if snap.last_scan_ts.is_none() {
                        info.state = PluginRunState::Active;
                        info.status_text = "扫描中…".into();
                    } else {
                        info.state = PluginRunState::Active;
                        info.status_text = "守望中".into();
                    }
                }
                _ => {}
            }
        }

        let ext = self
            .external_plugins
            .as_ref()
            .map(ExternalPluginHost::snapshot)
            .unwrap_or_default();

        merged.plugins.extend(ext.plugins);
        merged.active_panels.extend(ext.panels.clone());
        merged.active_capsules.extend(ext.capsules.clone());

        self.settings_ui.plugins_snap = merged;
        self.settings_ui.plugin_load_errors = ext.load_errors;
        self.settings_ui.theme_packs = self.theme_packs.packs().to_vec();
        self.settings_ui.theme_load_errors = self.theme_packs.load_errors().to_vec();
        self.renderer
            .paw_panel
            .set_plugin_panels(ext.panels, ext.capsules);
    }

    /// 排空外部插件事件并推送最新插件与主题快照至设置页与百宝袋（严禁无条件 `request_repaint`）。
    pub(super) fn poll_plugins_and_push_ui(&mut self, _ctx: &egui::Context) {
        let external_events = self
            .external_plugins
            .as_ref()
            .map(ExternalPluginHost::drain_events)
            .unwrap_or_default();
        for (plugin_id, output) in external_events {
            self.apply_plugin_tick_output(&plugin_id, output);
        }
        self.push_plugin_and_theme_snapshots();
    }

    /// 干净关闭外部插件后台线程并等待其退出。
    pub(super) fn shutdown_external_plugins(&mut self) {
        if let Some(host) = self.external_plugins.take() {
            host.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_registry_registers_all_17_plugins_in_exact_order() {
        let settings = Settings::default();
        let metas = builtin_plugin_metas();
        let meta_ids: Vec<&str> = metas.iter().map(|m| m.id.as_str()).collect();
        let reg = build_builtin_registry(&settings);
        let snap = reg.snapshot();

        let ids: Vec<&str> = snap.plugins.iter().map(|p| p.meta.id.as_str()).collect();
        assert_eq!(meta_ids, ids);
        assert_eq!(
            ids,
            vec![
                "music",
                "todo",
                "water",
                "focus",
                "sedentary",
                "weather",
                "calendar",
                "shelf",
                "clipboard",
                "mail-otp",
                "ai-quota",
                "pet-care",
                "messenger",
                "device-hud",
                "offwork",
                "stock-watch",
                "ai-sessions",
                "perf-monitor",
                "toolbox-volume",
                "toolbox-stopwatch",
                "toolbox-notes",
                "toolbox-anniversary",
                "toolbox-salary",
                "toolbox-muyu",
                "toolbox-screenshot",
                "toolbox-window-pin",
            ]
        );
        assert_eq!(reg.len(), 26);
        for info in &snap.plugins {
            assert_eq!(info.meta.origin, PluginOrigin::Builtin);
            assert!(is_builtin_plugin_id(&info.meta.id));
            assert!(!info.meta.name.trim().is_empty());
            assert!(!info.meta.description.trim().is_empty());
        }
        assert!(!is_builtin_plugin_id("external-demo"));

        // 默认配置下 calendar、mail-otp、stock-watch 与 ai-sessions 处于停用态，其余 13 项处于启用态
        assert!(!reg.is_enabled("calendar"));
        assert!(!reg.is_enabled("mail-otp"));
        assert!(!reg.is_enabled("stock-watch"));
        assert!(!reg.is_enabled("ai-sessions"));
        assert!(reg.is_enabled("music"));
        assert!(reg.is_enabled("focus"));
        assert!(reg.is_enabled("weather"));
        assert!(reg.is_enabled("device-hud"));

        assert_eq!(builtin_plugin_paw_tab("music"), Some(PawTab::Music));
        assert_eq!(builtin_plugin_paw_tab("pet-care"), Some(PawTab::Care));
        assert_eq!(builtin_plugin_paw_tab("messenger"), None);
        assert_eq!(builtin_plugin_paw_tab("device-hud"), Some(PawTab::Wireless));
        assert_eq!(builtin_plugin_paw_tab("stock-watch"), Some(PawTab::Stock));
        assert_eq!(builtin_plugin_paw_tab("ai-sessions"), Some(PawTab::AiQuota));
        assert_eq!(builtin_plugin_paw_tab("toolbox-volume"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-stopwatch"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-notes"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-anniversary"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-salary"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-muyu"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-screenshot"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("toolbox-window-pin"), Some(PawTab::Toolbox));
        assert_eq!(builtin_plugin_paw_tab("offwork"), None);
        assert_eq!(builtin_plugin_paw_tab("external-demo"), None);
    }

    #[test]
    fn apply_builtin_plugin_toggle_bridges_all_feature_switches_and_disabled_set() {
        let mut s = Settings::default();

        apply_builtin_plugin_toggle(&mut s, "mail-otp", true);
        assert!(s.mail_otp.enabled);
        assert!(!s.disabled_plugins.contains("mail-otp"));

        apply_builtin_plugin_toggle(&mut s, "calendar", true);
        assert!(s.calendar_enabled);
        assert!(!s.disabled_plugins.contains("calendar"));

        apply_builtin_plugin_toggle(&mut s, "ai-quota", false);
        assert!(!s.ai_quota.enabled);
        assert!(s.disabled_plugins.contains("ai-quota"));

        s.paw_enabled_tabs.retain(|t| *t != PawTab::AiQuota);
        apply_builtin_plugin_toggle(&mut s, "ai-sessions", true);
        assert!(s.ai_sessions.enabled);
        assert!(!s.disabled_plugins.contains("ai-sessions"));
        assert!(!effective_disabled_plugins(&s).contains("ai-sessions"));
        assert!(s.paw_enabled_tabs.contains(&PawTab::AiQuota));
        apply_builtin_plugin_toggle(&mut s, "ai-sessions", false);
        assert!(!s.ai_sessions.enabled);
        assert!(s.disabled_plugins.contains("ai-sessions"));
        assert!(effective_disabled_plugins(&s).contains("ai-sessions"));

        s.stock_watch
            .add_security(crate::assist::SecurityId::new(crate::assist::Market::Sh, "600519"));
        apply_builtin_plugin_toggle(&mut s, "stock-watch", true);
        assert!(s.stock_watch.enabled);
        assert!(!s.disabled_plugins.contains("stock-watch"));
        assert!(s.paw_enabled_tabs.contains(&PawTab::Stock));
        apply_builtin_plugin_toggle(&mut s, "stock-watch", false);
        assert!(!s.stock_watch.enabled);
        assert!(s.disabled_plugins.contains("stock-watch"));
        assert!(!s.paw_enabled_tabs.contains(&PawTab::Stock));
        assert_eq!(s.stock_watch.watchlist.len(), 1);

        apply_builtin_plugin_toggle(&mut s, "weather", false);
        assert!(!s.weather_enabled);
        assert!(s.disabled_plugins.contains("weather"));

        apply_builtin_plugin_toggle(&mut s, "clipboard", false);
        assert!(!s.safe_clipboard_enabled);

        apply_builtin_plugin_toggle(&mut s, "music", false);
        assert!(!s.lyrics_enabled);

        apply_builtin_plugin_toggle(&mut s, "water", false);
        assert!(!s.water_enabled);

        apply_builtin_plugin_toggle(&mut s, "sedentary", false);
        assert!(!s.sedentary_enabled);

        apply_builtin_plugin_toggle(&mut s, "messenger", false);
        assert!(!s.wechat_flash_enabled);

        apply_builtin_plugin_toggle(&mut s, "device-hud", false);
        assert!(!s.bluetooth_battery_remind);
        assert!(!s.bluetooth_connection_remind);
        assert!(!s.system_status_remind);
        assert!(!s.ime_switch_remind);
        assert!(!s.privacy_device_remind);
        assert!(!s.network_status_remind);
        assert!(!s.power_status_remind);
        assert!(!s.audio_output_remind);
        assert!(!s.usb_device_remind);
        assert!(!s.display_change_remind);

        apply_builtin_plugin_toggle(&mut s, "offwork", false);
        assert!(!s.offwork_remind_enabled);

        assert!(s.enabled_external_plugins.is_empty());
        s.disabled_plugins.insert("my-external-plugin".into());
        apply_builtin_plugin_toggle(&mut s, "my-external-plugin", true);
        assert!(s.enabled_external_plugins.contains("my-external-plugin"));
        assert!(
            !s.disabled_plugins.contains("my-external-plugin"),
            "外部插件走显式白名单，不得残留在 disabled_plugins"
        );
        apply_builtin_plugin_toggle(&mut s, "my-external-plugin", false);
        assert!(!s.enabled_external_plugins.contains("my-external-plugin"));
        assert!(!s.disabled_plugins.contains("my-external-plugin"));

        let eff = effective_disabled_plugins(&s);
        assert!(eff.contains("device-hud"));
        assert!(!eff.contains("my-external-plugin"));
        assert!(!eff.contains("calendar"));
        assert!(!eff.contains("mail-otp"));

        // 仅重新开启 device-hud 中的某一项时仍视为已启用
        s.disabled_plugins.remove("device-hud");
        s.bluetooth_battery_remind = true;
        assert!(!effective_disabled_plugins(&s).contains("device-hud"));
        s.bluetooth_battery_remind = false;
        s.network_status_remind = true;
        assert!(!effective_disabled_plugins(&s).contains("device-hud"));
    }

    #[test]
    fn notice_request_conversion_preserves_plugin_action_and_namespaces_dedup_key() {
        let req = NoticeRequest {
            plugin_id: "demo-ext".into(),
            dedup_key: "alert-1".into(),
            title: "外部事件".into(),
            body: "检测到任务完成".into(),
            urgent: false,
            action_label: Some("查看详情".into()),
            action_id: Some("open_detail".into()),
            action_payload: Some("id=42".into()),
            duration_secs: 12,
        };
        let item = notice_request_to_notify_item("fallback", req);
        assert_eq!(item.dedup_key, "plugin:demo-ext:alert-1");
        assert_eq!(item.category, NotifyCategory::Plugin);
        assert_eq!(item.priority, NotifyPriority::Normal);
        assert_eq!(item.duration_secs, 12.0);
        assert_eq!(item.action_label.as_deref(), Some("查看详情"));
        assert_eq!(
            item.action,
            NotifyAction::PluginAction {
                plugin_id: "demo-ext".into(),
                action_id: "open_detail".into(),
                payload: Some("id=42".into()),
            }
        );

        let urgent_no_label = NoticeRequest {
            plugin_id: String::new(),
            dedup_key: String::new(),
            title: "紧急通知".into(),
            body: "请立即处理".into(),
            urgent: true,
            action_label: None,
            action_id: Some("ack".into()),
            action_payload: None,
            duration_secs: 999,
        };
        let item2 = notice_request_to_notify_item("fallback-id", urgent_no_label);
        assert_eq!(item2.dedup_key, "plugin:fallback-id:紧急通知");
        assert_eq!(item2.priority, NotifyPriority::High);
        assert_eq!(item2.duration_secs, 60.0);
        assert_eq!(item2.action_label.as_deref(), Some("执行"));
        assert_eq!(
            item2.action,
            NotifyAction::PluginAction {
                plugin_id: "fallback-id".into(),
                action_id: "ack".into(),
                payload: None,
            }
        );
    }

    #[test]
    fn search_roots_include_user_config_subdirs_without_duplicates() {
        let _env_guard = crate::config::TEST_DATA_DIR_ENV_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let plugin_roots = plugin_search_roots();
        assert_eq!(plugin_roots.first(), Some(&pawkit_core::plugins_dir()));
        let unique_plugins: BTreeSet<&PathBuf> = plugin_roots.iter().collect();
        assert_eq!(unique_plugins.len(), plugin_roots.len());

        let theme_roots = theme_search_roots();
        assert_eq!(theme_roots.first(), Some(&pawkit_core::themes_dir()));
        let unique_themes: BTreeSet<&PathBuf> = theme_roots.iter().collect();
        assert_eq!(unique_themes.len(), theme_roots.len());
    }
}
