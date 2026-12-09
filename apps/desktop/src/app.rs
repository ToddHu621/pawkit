//! 进宝桌面陪伴核心编排层：串联姿态光流引擎、健康番茄钟、铲屎官管家、双城天气与零侵入办公轻助手。

use crate::assist::calendar::CalendarConfig;
use crate::assist::lyrics::LyricsConfig;
use crate::assist::safe_clipboard::{ImageRestoreResult, SafeClipboardService};
use crate::assist::{open_file_or_reveal, MessengerFlashService, ShelfFilePicker, UnreadItem};
use crate::care::notify_queue::{
    NotifyAction, NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue,
};
use crate::care::reminders::{
    acknowledge_reminder_id, poll_due_snoozed_reminders_when, revert_presented_to_pending,
    CalendarEventPhase,
};
use crate::care::{CompanionTrigger, HealthAndCareRuntime};
use crate::config::{
    Activity, AssetPaths, DailyState, PawAnchorMode, PawVisibility, PersistedReminderKind,
    Settings, SittingAction,
};
use crate::pet::behavior::{Behavior, Phase, StageEvaluator};
use crate::pet::jb6_book::Jb6Atlas;
use crate::pet::petpack::resolve_active_assets;
#[cfg(windows)]
use crate::shell::env_sense::foreground_overlaps_top_capsule;
use crate::shell::env_sense::{screen_locked, MediaSenseService};
use crate::shell::native_stage::{
    global_cursor_screen_px, is_escape_pressed, is_primary_mouse_down, is_secondary_mouse_down,
    rect_to_px, resolve_desktop_paw_layout, resolve_desktop_placement_with_extra,
    resolve_free_stay_placement, resolved_cat_screen_anchor, set_desktop_gaze_watch,
    set_drawer_open_watch, take_drawer_escape, take_foreground_changed,
    take_outside_drawer_dismiss, AimOverlayStage, HitSnapshot, MonitorWorkArea,
    MonitorWorkAreaCache, PeekTransform, StageViewport, TaskbarGeometry, TopPawStage,
    COMPACT_STAGE_H, COMPACT_STAGE_W, COMPACT_X_OFFSET, WORLD_GROUND_Y,
};
use crate::shell::paw_physics::{
    monitor_for_screen_px, GestureOutcome, PawGestureState, PawPressKind,
};
use crate::shell::tray;
use crate::ui::paw_panel::{should_show_music_strip, TopFixedPawInput};
use crate::ui::settings_view::SettingsBookUi;
use crate::ui::share_card::GeneratedCard;
use crate::ui::stage_view::{
    recommended_repaint_interval, ActiveDrawer, BubbleAction, SpeechBubble, StageCommand,
    StageFrameOutput, StageRenderer,
};
use crate::ui::theme::{install_fonts_and_theme, stage_ui_scale};
use chrono::{Local, Timelike};
use eframe::egui::{self, Pos2, Rect, ViewportBuilder, ViewportClass, ViewportId};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

mod bag_play;
mod commands;
mod config_io_and_notice;
mod floating_paw;
mod frame_updates;
mod lazy_services;
mod office_mode;
pub(crate) mod petpacks;
pub(crate) mod plugins;
#[cfg(test)]
mod stroll_tests;
mod system_alerts;
mod triggers_and_bubbles;
pub(crate) mod updater;
mod window_perch;
mod pet_trails;

pub use lazy_services::{
    LazyAiQuotaService, LazyAiSessionService, LazyBluetoothCareService, LazyCalendarService,
    LazyLyricsService, LazyMailOtpService, LazyWeatherService,
};
pub(crate) use lazy_services::{LazyPerfMonitorService, LazyStockWatchService};

use config_io_and_notice::{calendar_config_from_settings, lyrics_config_from_settings};
use floating_paw::FloatingPawFrame;
use frame_updates::FrameTime;
use petpacks::PetPackLoader;

const TOP_PAW_VIEWPORT_TITLE: &str = "PawkitTopPaw";

#[cfg(windows)]
fn read_system_battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return None;
    }
    if (s.BatteryFlag & 128) != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return None;
    }
    let charging = s.ACLineStatus == 1 || (s.BatteryFlag & 8) != 0;
    Some((s.BatteryLifePercent, charging))
}

#[cfg(not(windows))]
fn read_system_battery() -> Option<(u8, bool)> {
    None
}

#[derive(Default)]
struct ReminderPresentation {
    hidden_pet: Option<Instant>,
}

type QuickTranslateMsg = (String, Result<(String, String), String>);

pub struct CompanionApp {
    pub egui_ctx: egui::Context,
    pub settings: Settings,
    pub daily: DailyState,
    pub active_assets: AssetPaths,
    pub stage: StageEvaluator,
    pub health: HealthAndCareRuntime,
    pub weather_svc: LazyWeatherService,
    pub flash_svc: MessengerFlashService,
    pub bt_svc: LazyBluetoothCareService,
    system_alerts: Option<system_alerts::SystemAlertRuntime>,
    pub clip_svc: SafeClipboardService,
    pub mail_svc: LazyMailOtpService,
    pub media_svc: MediaSenseService,
    pub lyrics_svc: LazyLyricsService,
    pub calendar_svc: LazyCalendarService,
    pub ai_quota_svc: LazyAiQuotaService,
    pub ai_sessions_svc: LazyAiSessionService,
    ai_session_jump_rx: std::sync::mpsc::Receiver<(String, Result<(), String>)>,
    ai_session_jump_tx: std::sync::mpsc::Sender<(String, Result<(), String>)>,
    pub(super) ai_session_transition_meta:
        std::collections::HashMap<(String, String), (Option<String>, Option<String>)>,
    pub(crate) stock_svc: LazyStockWatchService,
    last_stock_visibility: Option<(bool, bool)>,
    pub(crate) perf_svc: LazyPerfMonitorService,
    pub(crate) audio_mixer_svc: crate::assist::audio_mixer::AudioMixerService,
    pub(crate) screenshot_svc: crate::assist::screenshot::ScreenshotService,
    pub window_pin_svc: crate::assist::window_pin::WindowPinService,
    pub(crate) quick_trigger_svc: crate::shell::quick_trigger::QuickTriggerService,
    context_tracker: crate::shell::context_actions::ContextSuggestionTracker,
    quick_translate_tx: std::sync::mpsc::Sender<QuickTranslateMsg>,
    quick_translate_rx: std::sync::mpsc::Receiver<QuickTranslateMsg>,
    selection_grab_tx: std::sync::mpsc::Sender<Option<String>>,
    selection_grab_rx: std::sync::mpsc::Receiver<Option<String>>,
    pub(crate) island_sound: crate::assist::island_sound::IslandSoundCoordinator,
    updater: updater::AppUpdateManager,
    pub plugin_registry: pawkit_core::PluginRegistry,
    external_plugins: Option<pawkit_ext::ExternalPluginHost>,
    pub theme_packs: pawkit_ext::ThemePackRegistry,
    last_plugin_sync_sig: (
        std::collections::BTreeSet<String>,
        std::collections::BTreeMap<String, serde_json::Value>,
    ),
    last_theme_pack_id: Option<String>,
    pub notify_queue: NotifyQueue,
    pub file_picker: ShelfFilePicker,
    pub renderer: StageRenderer,
    pub settings_ui: SettingsBookUi,
    pub active_drawer: Option<ActiveDrawer>,
    office_input: office_mode::OfficeInputMonitor,
    window_perch: window_perch::PerchController,
    trails: pet_trails::PetTrails,
    bag_play: bag_play::BagPlay,
    pub bubble: Option<SpeechBubble>,
    pub autostart: bool,
    pub compat_running: bool,
    pub user_hidden: bool,
    pub main_fullscreen_hidden: bool,
    pub top_paw_animating: bool,
    pub desktop_window_pos_px: Option<(i32, i32)>,
    beside_paw_screen_center_px: Option<(i32, i32)>,
    pub top_paw_stage: TopPawStage,
    pub panel_keyboard: crate::shell::native_stage::panel_keyboard::PanelKeyboardFocus,
    pub aim_overlay_stage: AimOverlayStage,
    pub paw_gesture: PawGestureState,
    paw_gesture_hw_down: bool,
    pub want_reset_pos: bool,
    pub want_quick_dock_anchor: bool,
    pub last_work_area_px: Option<(i32, i32, i32, i32)>,
    monitor_areas: MonitorWorkAreaCache,
    pub viewport_expanded: bool,
    pub managed_by_shell: bool,
    share_card_rx: Option<Receiver<Result<GeneratedCard, String>>>,
    clipboard_image_rx: Option<Receiver<ImageRestoreResult>>,
    config_export_rx: Option<Receiver<Option<std::path::PathBuf>>>,
    config_import_rx: Option<Receiver<Option<std::path::PathBuf>>>,
    diagnostics_export_rx: Option<Receiver<Option<std::path::PathBuf>>>,
    petpack_loader: PetPackLoader,
    last_music_sig: Option<(String, bool)>,
    music_primed: bool,
    last_tick: Instant,
    smoothed_dt: f64,
    stroke_save_accum: u32,
    post_drawer_shield: Option<(Option<Pos2>, Instant, Instant)>,
    paw_panel_anchor_world_x: Option<f32>,
    pub walk_corridor_world: Option<(f32, f32)>,
    projected_queue_key: Option<String>,
    reviewed_reminder: Option<(String, SpeechBubble)>,
    notice_presentation: ReminderPresentation,
    last_lyrics_cfg: LyricsConfig,
    last_calendar_cfg: CalendarConfig,
    last_calendar_poll: Instant,
    settings_save_at: Option<Instant>,
    free_stay_idle_started: Option<Instant>,
    last_top_overlap_check: Instant,
    cached_top_overlap: bool,
    cached_taskbar_geom: Option<(Instant, usize, Vec<TaskbarGeometry>)>,
    taskbar_expanded_capsule_w: Option<f32>,
    last_sys_battery_poll: Option<Instant>,
    cached_sys_battery: Option<(u8, bool)>,
    notice_server: crate::shell::notice_server::NoticeServerManager,
    notice_api_capsules: Vec<(String, pawkit_core::CapsuleSummary, Instant)>,
    oled_shift: crate::shell::oled_shift::OledShiftState,
    backdrop_luma_sampler: Option<crate::shell::backdrop_luma::BackdropLumaSampler>,
    material_backdrop_worker: Option<crate::shell::material::backdrop::BackdropCaptureWorker>,
    pub pure_capsule_mode: bool,
    pure_mode_prev_pet_mode: Option<crate::config::PetDisplayMode>,
    messenger_preview_banner: Option<(Instant, Instant, UnreadItem)>,
}

impl CompanionApp {
    pub fn new(
        ctx: &egui::Context,
        settings: Settings,
        compat_running: bool,
    ) -> Result<Self, String> {
        install_fonts_and_theme(ctx);

        let paths = resolve_active_assets(&settings.active_petpack_dir)?;
        let atlas = Jb6Atlas::load(&paths)?;
        let now = crate::shell::system_clock::local_now();
        let seed = (now.timestamp_millis() as u64) ^ 0x5A17_BA01;
        let today_str = now.format("%Y-%m-%d").to_string();
        let daily = DailyState::load(&today_str);
        let mut health = HealthAndCareRuntime::default();
        health.restore_from_daily(&daily, &settings, now.timestamp());

        let mut behavior = Behavior::new(seed, settings.profile.personality);
        behavior.automatic = settings.auto_schedule && settings.pet_display_mode() == crate::config::PetDisplayMode::Daily;
        behavior.set_use_bed_prop(settings.show_bed_when_sleeping);
        behavior.set_compact_mode(settings.compact_mode);
        behavior.set_edge_peek(settings.edge_dock.is_some());
        behavior.sync_real_clock((now.hour() * 60 + now.minute()) as u16, &today_str);
        behavior.restore_daily_pet_quotas(&today_str, daily.pet_meals_today, daily.pet_drinks_today);
        if settings.edge_dock.is_none() {
            if settings.office_mode {
                behavior.enter_office();
            } else if behavior.current == Activity::FrontSit {
                // 初次唤醒端坐时眯眼蹭蹭向主人撒娇问好，播完一遍立即进入安静陪伴停顿
                behavior.request_sitting_action_for_secs(SittingAction::PetHead, 45);
            }
        }
        let stage = StageEvaluator::new(atlas, behavior);

        let weather_svc = LazyWeatherService::new(ctx.clone());
        weather_svc.sync_config_with_positions(
            settings.weather_enabled && !settings.disabled_plugins.contains("weather"),
            &settings.office_city,
            settings.office_position.clone(),
            &settings.home_city,
            settings.home_position.clone(),
        );

        let ctx_f = ctx.clone();
        let flash_svc = MessengerFlashService::start(move || ctx_f.request_repaint());

        let mut bt_svc = LazyBluetoothCareService::new(ctx.clone());
        bt_svc.sync_enabled(
            !settings.disabled_plugins.contains("device-hud")
                && (settings.bluetooth_battery_remind
                    || settings.bluetooth_connection_remind
                    || (settings.capsule_show_wireless
                        && !settings.capsule_wireless_pinned.is_empty())),
        );

        let ctx_c = ctx.clone();
        let clip_svc = SafeClipboardService::start(
            settings.safe_clipboard_enabled && !settings.disabled_plugins.contains("clipboard"),
            move || ctx_c.request_repaint(),
        );
        clip_svc.set_policy(
            &settings.clipboard_ignored_apps,
            settings.clipboard_retention_days,
        );

        let mail_svc = LazyMailOtpService::new(ctx.clone());
        let mut init_mail_cfg = settings.mail_otp.clone();
        if settings.disabled_plugins.contains("mail-otp") {
            init_mail_cfg.enabled = false;
        }
        mail_svc.sync_config(init_mail_cfg);

        let ctx_hk = ctx.clone();
        crate::shell::native_stage::panel_keyboard::ensure_paw_hotkey_listener(move || {
            ctx_hk.request_repaint();
        });
        crate::shell::native_stage::panel_keyboard::set_paw_hotkey_enabled(
            settings.paw_hotkey_enabled,
        );

        let ctx_media = ctx.clone();
        let media_svc = MediaSenseService::start(move || ctx_media.request_repaint());
        media_svc.set_source_policy(
            settings.music_pinned_app.clone(),
            settings.music_ignored_apps.clone(),
        );

        let lyrics_cfg = lyrics_config_from_settings(&settings);
        let lyrics_svc = LazyLyricsService::new(ctx.clone());
        lyrics_svc.sync_config(lyrics_cfg.clone());

        let calendar_cfg = calendar_config_from_settings(&settings);
        let calendar_svc = LazyCalendarService::new(ctx.clone());
        calendar_svc.sync_config(calendar_cfg.clone());

        let ai_quota_svc = LazyAiQuotaService::new(ctx.clone());
        let mut init_ai_quota_cfg = settings.ai_quota.clone();
        if settings.disabled_plugins.contains("ai-quota") {
            init_ai_quota_cfg.enabled = false;
        }
        ai_quota_svc.sync_config(init_ai_quota_cfg);

        let mut ai_sessions_effective_cfg = settings.ai_sessions.clone();
        ai_sessions_effective_cfg.enabled =
            settings.ai_sessions.enabled && !settings.disabled_plugins.contains("ai-sessions");
        let ai_sessions_svc = LazyAiSessionService::new(ctx.clone(), ai_sessions_effective_cfg);
        let (ai_session_jump_tx, ai_session_jump_rx) = std::sync::mpsc::channel();

        let mut init_stock_cfg = settings.stock_watch.clone();
        if settings.disabled_plugins.contains("stock-watch") {
            init_stock_cfg.enabled = false;
        }
        let stock_svc = LazyStockWatchService::new(init_stock_cfg, ctx.clone());

        let audio_ctx = ctx.clone();
        let audio_vol_installed = crate::assist::toolbox_data::ToolboxTool::Volume
            .is_installed(&settings.disabled_plugins);
        let audio_mixer_svc = crate::assist::audio_mixer::AudioMixerService::start(
            settings.toolbox.volume.clone(),
            audio_vol_installed,
            move || audio_ctx.request_repaint(),
        );
        let shot_ctx = ctx.clone();
        let screenshot_svc = crate::assist::screenshot::ScreenshotService::new_disabled(
            move || shot_ctx.request_repaint(),
        );
        let pin_ctx = ctx.clone();
        let window_pin_svc = crate::assist::window_pin::WindowPinService::new_disabled(
            move || pin_ctx.request_repaint(),
        );
        let qt_ctx = ctx.clone();
        let quick_trigger_svc = crate::shell::quick_trigger::QuickTriggerService::new_disabled(
            move || qt_ctx.request_repaint(),
        );
        let (quick_translate_tx, quick_translate_rx) = std::sync::mpsc::channel();
        let (selection_grab_tx, selection_grab_rx) = std::sync::mpsc::channel();
        crate::shell::diagnostics::set_verbose_logging(settings.debug_logging_enabled);
        crate::shell::dnd::sync_runtime_policy(
            settings.game_mode_enabled,
            settings.ignore_hotkeys_on_fullscreen,
            &settings.wakeup_blacklist_apps,
        );

        let plugin_registry = plugins::build_builtin_registry(&settings);
        let theme_packs = pawkit_ext::ThemePackRegistry::scan(&plugins::theme_search_roots());
        let last_plugin_sync_sig = (
            plugins::effective_disabled_plugins(&settings),
            settings.plugin_configs.clone(),
        );
        let last_theme_pack_id = settings.custom_theme_pack_id.clone();

        let autostart = tray::autostart_enabled();

        let mut renderer = StageRenderer::default();
        renderer.paw_panel.active_tab = settings.paw_default_tab;
        renderer.paw_panel.toolbox_state.ensure_loaded();
        renderer.paw_panel.toolbox_state.window_pin_show_in_capsule =
            settings.toolbox.window_pin.show_in_capsule;

        let mut notify_queue = NotifyQueue::new();
        let mut greeting_item = NotifyItem::simple(
            "startup-greeting",
            NotifyCategory::Greeting,
            NotifyPriority::Low,
            "来陪你啦",
            "",
            4.5,
        );
        greeting_item.can_snooze = false;
        notify_queue.push(greeting_item);

        let mut app = Self {
            egui_ctx: ctx.clone(),
            settings,
            daily,
            active_assets: paths,
            stage,
            health,
            weather_svc,
            flash_svc,
            bt_svc,
            system_alerts: None,
            clip_svc,
            mail_svc,
            media_svc,
            lyrics_svc,
            calendar_svc,
            ai_quota_svc,
            ai_sessions_svc,
            ai_session_jump_rx,
            ai_session_jump_tx,
            ai_session_transition_meta: std::collections::HashMap::new(),
            stock_svc,
            last_stock_visibility: None,
            perf_svc: LazyPerfMonitorService::new(ctx.clone()),
            audio_mixer_svc,
            screenshot_svc,
            window_pin_svc,
            quick_trigger_svc,
            context_tracker: crate::shell::context_actions::ContextSuggestionTracker::new(),
            quick_translate_tx,
            quick_translate_rx,
            selection_grab_tx,
            selection_grab_rx,
            island_sound: crate::assist::island_sound::IslandSoundCoordinator::new(),
            updater: updater::AppUpdateManager::default(),
            plugin_registry,
            external_plugins: None,
            theme_packs,
            last_plugin_sync_sig,
            last_theme_pack_id,
            notify_queue,
            file_picker: ShelfFilePicker::default(),
            renderer,
            settings_ui: SettingsBookUi::default(),
            active_drawer: None,
            office_input: office_mode::OfficeInputMonitor::default(),
            window_perch: Default::default(),
            trails: Default::default(),
            bag_play: Default::default(),
            bubble: None,
            autostart,
            compat_running,
            user_hidden: false,
            main_fullscreen_hidden: false,
            top_paw_animating: false,
            desktop_window_pos_px: None,
            beside_paw_screen_center_px: None,
            top_paw_stage: TopPawStage::default(),
            panel_keyboard: Default::default(),
            aim_overlay_stage: AimOverlayStage::default(),
            paw_gesture: PawGestureState::default(),
            paw_gesture_hw_down: false,
            want_reset_pos: false,
            want_quick_dock_anchor: false,
            last_work_area_px: None,
            monitor_areas: MonitorWorkAreaCache::new(),
            viewport_expanded: false,
            managed_by_shell: false,
            share_card_rx: None,
            clipboard_image_rx: None,
            config_export_rx: None,
            config_import_rx: None,
            diagnostics_export_rx: None,
            petpack_loader: PetPackLoader::default(),
            last_music_sig: None,
            music_primed: false,
            last_tick: Instant::now(),
            smoothed_dt: 1.0 / 60.0,
            stroke_save_accum: 0,
            post_drawer_shield: None,
            paw_panel_anchor_world_x: None,
            walk_corridor_world: None,
            projected_queue_key: None,
            reviewed_reminder: None,
            notice_presentation: ReminderPresentation::default(),
            last_lyrics_cfg: lyrics_cfg,
            last_calendar_cfg: calendar_cfg,
            last_calendar_poll: Instant::now() - Duration::from_secs(15),
            settings_save_at: None,
            free_stay_idle_started: None,
            last_top_overlap_check: Instant::now() - Duration::from_secs(5),
            cached_top_overlap: false,
            cached_taskbar_geom: None,
            taskbar_expanded_capsule_w: None,
            last_sys_battery_poll: None,
            cached_sys_battery: None,
            notice_server: crate::shell::notice_server::NoticeServerManager::new(),
            notice_api_capsules: Vec::new(),
            oled_shift: crate::shell::oled_shift::OledShiftState::default(),
            backdrop_luma_sampler: None,
            material_backdrop_worker: None,
            pure_capsule_mode: false,
            pure_mode_prev_pet_mode: None,
            messenger_preview_banner: None,
        };
        app.sync_bubble_from_queue();
        app.apply_active_theme_pack(ctx);
        app.push_plugin_and_theme_snapshots();
        app.publish_settings_cat_preview(ctx);
        Ok(app)
    }

    pub(super) fn publish_settings_cat_preview(&self, ctx: &egui::Context) {
        let frame = self.stage.atlas.key_frame("frontsit", 0, false);
        let size = crate::pet::jb6_book::FRAME_SIZE;
        let image = egui::ColorImage::from_rgba_premultiplied([size, size], &frame.pixels[..]);
        let handle = ctx.load_texture(
            "pawkit_settings_cat_preview",
            image,
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| {
            d.insert_temp::<Option<egui::TextureHandle>>(
                egui::Id::new("pawkit_settings_cat_preview"),
                Some(handle),
            );
        });
    }

    pub fn pet_drag_monitor(
        &self,
        cursor: (i32, i32),
        cursor_area: Option<(i32, i32, i32, i32)>,
        previous: Option<MonitorWorkArea>,
    ) -> MonitorWorkArea {
        self.monitor_areas.pet_drag_monitor(cursor, cursor_area, previous)
    }

    fn saved_paw_display(&self) -> (Option<usize>, Option<bool>) {
        self.monitor_areas.saved_display(
            self.settings.paw_top_monitor,
            self.settings.paw_top_display_id.as_deref(),
        )
    }

    fn remember_paw_display(&mut self, index: usize) {
        self.settings.paw_top_monitor = Some(index);
        self.settings.paw_top_display_id = self.monitor_areas.display_id(index).map(str::to_owned);
    }

    pub fn refresh_monitor_work_areas(&mut self) -> bool {
        let changed = self.monitor_areas.refresh();
        if self.settings.paw_top_display_id.is_none() {
            if let Some(id) = self.settings.paw_top_monitor
                .and_then(|index| self.monitor_areas.display_id(index))
            {
                self.settings.paw_top_display_id = Some(id.to_owned());
                self.queue_settings_save();
            }
        }
        if !changed {
            return false;
        }
        self.last_top_overlap_check = Instant::now() - Duration::from_secs(2);
        self.cached_taskbar_geom = None;
        true
    }

    fn bluetooth_service_needed(&self) -> bool {
        if self.settings.disabled_plugins.contains("device-hud") {
            return false;
        }
        self.settings.bluetooth_battery_remind
            || self.settings.bluetooth_connection_remind
            || (self.settings.capsule_show_wireless
                && !self.settings.capsule_wireless_pinned.is_empty())
            || (self.settings_ui.open
                && (self.settings_ui.on_overview || matches!(self.settings_ui.active_tab, 3 | 4 | 9)))
            || (self.renderer.paw_panel.open
                && self.renderer.paw_panel.active_tab == crate::config::PawTab::Wireless)
    }

    fn poll_system_battery(&mut self, now_inst: Instant) -> Option<(u8, bool)> {
        if self
            .last_sys_battery_poll
            .is_none_or(|t| now_inst.saturating_duration_since(t) >= Duration::from_secs(15))
        {
            self.last_sys_battery_poll = Some(now_inst);
            self.cached_sys_battery = read_system_battery();
        }
        self.cached_sys_battery
    }

    pub fn open_settings(&mut self, tab: Option<usize>) {
        self.prepare_settings_window();
        self.settings_ui.request_open(tab);
    }

    pub fn open_settings_section(
        &mut self,
        section: crate::ui::settings_view::SettingsSection,
    ) {
        self.prepare_settings_window();
        self.settings_ui.request_open_section(section);
    }

    fn prepare_settings_window(&mut self) {
        self.active_drawer = None;
        self.renderer.paw_panel.close();
    }

    fn reminder_surfaces(&self, locked: bool) -> (bool, bool) {
        let pet = !locked && !self.user_hidden && !self.main_fullscreen_hidden;
        let bag_window_visible = if self.desktop_paw_attached() {
            pet
        } else {
            !locked && !self.top_paw_stage.is_fullscreen_hidden()
        };
        let bag = bag_window_visible
            && self.settings.paw_visibility != PawVisibility::Hidden
            && self.settings.paw_treasure_bag_events;
        (pet, bag)
    }

    pub fn wants_expanded_viewport(&self) -> bool {
        if self.active_drawer.is_some() || self.reviewed_reminder.is_some() {
            return true;
        }
        self.bubble.is_some() && self.notify_queue.active()
            .filter(|active| self.projected_queue_key.as_deref() == Some(active.item.dedup_key.as_str()))
            .and_then(|active| {
                if active.item.category == NotifyCategory::ContextSuggestion {
                    return Some((active, None));
                }
                active.item.category.reminder_group().map(|group| (active, Some(group)))
            })
            .is_none_or(|(active, group)| {
                let (pet, bag) = self.reminder_surfaces(false);
                if self.notice_presentation.hidden_pet == Some(active.dispatched_at) {
                    return false;
                }
                match group {
                    Some(g) => self.settings.reminder_targets(g, pet, bag).0,
                    None => !bag && pet,
                }
            })
    }

    pub fn desktop_paw_attached(&self) -> bool {
        !self.user_hidden
            && self.settings.paw_anchor_mode == PawAnchorMode::BesideCat
            && !self.paw_gesture.is_active_floating()
    }

    pub fn peek_drawer_expanded(&self) -> bool {
        self.active_drawer.is_some()
            || (self.desktop_paw_attached() && self.renderer.paw_panel.open)
    }

    pub fn desktop_paw_extra_bounds(&self, _media_playing: bool, ppp: f32) -> Option<Rect> {
        if self.settings.edge_dock.is_some() {
            return None;
        }
        let corridor_rect = self.walk_corridor_world.map(|(lo, hi)| {
            Rect::from_min_max(
                Pos2::new(lo, WORLD_GROUND_Y - 240.0),
                Pos2::new(hi, WORLD_GROUND_Y + 14.0),
            )
        });
        let base_ox = if self.settings.compact_mode { COMPACT_X_OFFSET } else { 0.0 };
        let cur_world_cat_x = self.stage.behavior.x as f32 + base_ox;
        let corridor_rect = if let Some(perch) = self.stage.window_perch {
            let (near, far) = perch.travel_extents();
            let flight = Rect::from_min_max(
                Pos2::new(cur_world_cat_x + near[0] as f32 - 158.0, WORLD_GROUND_Y + near[1] as f32 - 216.0),
                Pos2::new(cur_world_cat_x + far[0] as f32 + 158.0, WORLD_GROUND_Y + far[1] as f32 + 182.0),
            );
            Some(corridor_rect.map_or(flight, |corridor| corridor.union(flight)))
        } else if let Some(chase) = self.stage.bag_chase {
            let [dx, dy] = chase.destination().map(|n| n as f32);
            let route = Rect::from_min_max(
                Pos2::new(cur_world_cat_x + dx.min(0.0) - 160.0, WORLD_GROUND_Y + dy.min(0.0) - 250.0),
                Pos2::new(cur_world_cat_x + dx.max(0.0) + 160.0, WORLD_GROUND_Y + dy.max(0.0) + 22.0),
            );
            Some(corridor_rect.map_or(route, |corridor| corridor.union(route)))
        } else if self.settings.office_mode {
            let desk = crate::ui::office::desk::world_bounds(
                cur_world_cat_x, self.stage.atlas.office_scene_scale(),
            );
            Some(corridor_rect.map_or(desk, |corridor| corridor.union(desk)))
        } else {
            corridor_rect
        };
        let corridor_rect = match (
            corridor_rect,
            self.renderer.nearby_prop_world_bounds(&self.stage, self.settings.compact_mode),
        ) {
            (Some(corridor), Some(prop)) => Some(corridor.union(prop)),
            (corridor, prop) => corridor.or(prop),
        };
        if !self.desktop_paw_attached() {
            return corridor_rect;
        }
        let panel_open = self.renderer.paw_panel.open;
        let show_music_bar = false;
        let show_paw = self.settings.paw_visibility != PawVisibility::Hidden;
        let extra = if show_paw {
            let room = StageViewport::beside_paw_room(cur_world_cat_x);
            Some(corridor_rect.map_or(room, |corridor| corridor.union(room)))
        } else {
            corridor_rect
        };
        if !panel_open {
            return extra;
        }
        let anchor_world_cat_x = if panel_open {
            self.paw_panel_anchor_world_x.unwrap_or(cur_world_cat_x)
        } else {
            cur_world_cat_x
        };
        let wa = self.last_work_area_px.unwrap_or((0, 0, 1920, 1040));
        let ppp = ppp.clamp(0.25, 4.0);
        let saved = if self.settings.compact_mode {
            self.settings.compact_pos
        } else {
            self.settings.full_pos
        };
        let (cat_screen_x_px, cat_screen_ground_y_px) = resolved_cat_screen_anchor(
            saved,
            anchor_world_cat_x,
            self.settings.compact_mode,
            ppp,
            wa,
        );
        let layout = resolve_desktop_paw_layout(
            anchor_world_cat_x,
            cat_screen_x_px,
            cat_screen_ground_y_px,
            stage_ui_scale(self.settings.stage_scale),
            panel_open,
            self.renderer
                .paw_panel
                .current_panel_size_pt(self.settings.stage_scale),
            show_music_bar,
            self.renderer.paw_panel.desired_music_bar_size_pt(
                self.settings.stage_scale,
                self.settings.paw_music_bar_mode,
            ),
            ppp,
            wa,
        );
        let wa_world_rect = Rect::from_min_max(
            Pos2::new(
                anchor_world_cat_x - (cat_screen_x_px - wa.0) as f32 / ppp,
                WORLD_GROUND_Y - (cat_screen_ground_y_px - wa.1) as f32 / ppp,
            ),
            Pos2::new(
                anchor_world_cat_x + (wa.2 - cat_screen_x_px) as f32 / ppp,
                WORLD_GROUND_Y + (wa.3 - cat_screen_ground_y_px) as f32 / ppp,
            ),
        );
        let paw_extra = layout.extra_world_bounds_with_bubble(
            show_paw,
            show_music_bar,
            panel_open,
            anchor_world_cat_x,
            self.bubble.is_some(),
            Some(wa_world_rect),
        );
        match (extra, paw_extra) {
            (Some(c), Some(p)) => Some(c.union(p)),
            (Some(c), None) => Some(c),
            (None, p) => p,
        }
    }

    fn update_desktop_travel_limits(&mut self, ppp: f32, starting_travel: bool) {
        let Some((origin, work_area)) = self.settings.full_pos.zip(self.last_work_area_px)
            .filter(|_| !self.settings.compact_mode && self.settings.edge_dock.is_none())
        else {
            let visible_props = self.renderer.prop_station_visibility(
                &self.stage, self.settings.compact_mode, None,
            );
            self.stage.behavior.set_stroll_limits(None);
            self.stage.behavior.set_prop_limits(None, visible_props);
            return;
        };
        let ppp = ppp.clamp(0.25, 4.0);
        let cat_x = self.stage.behavior.x as f32;
        let (visible_x, _) = resolved_cat_screen_anchor(Some(origin), cat_x, false, ppp, work_area);
        // Native placement already draws with this clamped origin. Adopt it
        // before a new route without moving the visible pet or its existing props.
        let visible_origin_x = visible_x as f32 - (cat_x * ppp).round();
        let may_reanchor = starting_travel || self.stage.behavior.is_strolling()
            || self.can_relocate_stationary_x();
        let prop_origin_x = if may_reanchor && visible_origin_x != origin[0].round() {
            self.settings.full_pos = Some([visible_origin_x, origin[1]]);
            visible_origin_x
        } else {
            origin[0].round()
        };
        self.stage.behavior.set_stroll_limits(Some(
            crate::shell::native_stage::desktop_stroll_limits(visible_origin_x, ppp, work_area),
        ));
        let margin = crate::shell::native_stage::DESKTOP_WALK_HALF_SPAN;
        // Preserve an inverted range: the monitor cannot fit the whole station.
        let prop_limits = (
            f64::from((work_area.0 as f32 - prop_origin_x) / ppp + margin),
            f64::from((work_area.2 as f32 - prop_origin_x) / ppp - margin),
        );
        let rendered_work_area = (
            (work_area.0 as f32 - visible_origin_x) / ppp,
            (work_area.2 as f32 - visible_origin_x) / ppp,
        );
        let visible_props = self.renderer.prop_station_visibility(
            &self.stage, false, Some(rendered_work_area),
        );
        self.stage.behavior.set_prop_limits(Some(prop_limits), visible_props);
    }

    fn update_walk_corridor_latch(&mut self) {
        if self.settings.compact_mode || self.settings.edge_dock.is_some() {
            self.walk_corridor_world = None;
            return;
        }
        let traveling = self.stage.behavior.will_travel()
            || matches!(
                self.stage.behavior.phase,
                Phase::Preparing | Phase::Rising | Phase::Standing | Phase::Walking | Phase::Arriving
            );
        if traveling {
            let (lo, hi) = self.stage.behavior.horizontal_path();
            let pad = if self.settings.paw_anchor_mode == PawAnchorMode::BesideCat
                && self.settings.paw_visibility != PawVisibility::Hidden
            {
                StageViewport::BESIDE_PAW_HALF_SPAN
            } else {
                crate::shell::native_stage::DESKTOP_WALK_HALF_SPAN
            };
            self.walk_corridor_world = Some(match self.walk_corridor_world {
                Some((cmin, cmax)) => (cmin.min(lo - pad), cmax.max(hi + pad)),
                None => (lo - pad, hi + pad),
            });
        } else if self.stage.behavior.phase == Phase::Rest {
            self.walk_corridor_world = None;
        }
    }

    pub(super) fn effective_ai_sessions_config(
        &self,
    ) -> crate::assist::ai_sessions::AiSessionsConfig {
        let mut cfg = self.settings.ai_sessions.clone();
        cfg.enabled = self.settings.ai_sessions.enabled
            && !self.settings.disabled_plugins.contains("ai-sessions");
        cfg
    }

    fn daily_pet_actions(&self) -> bool {
        self.settings.pet_display_mode() == crate::config::PetDisplayMode::Daily
            && !self.user_hidden && !self.pure_capsule_mode
    }

    pub fn can_relocate_stationary_x(&self) -> bool {
        !self.settings.compact_mode
            && self.settings.edge_dock.is_none()
            && self.stage.behavior.phase == crate::pet::behavior::Phase::Rest
            && !matches!(
                self.stage.behavior.current,
                Activity::BedSleep | Activity::Eat | Activity::Drink | Activity::Play
            )
    }

    pub fn update_frame(
        &mut self,
        ctx: &egui::Context,
        cursor_in_window: Option<Pos2>,
        currently_dragging: bool,
    ) -> (StageFrameOutput, Duration) {
        if !self.managed_by_shell {
            self.refresh_monitor_work_areas();
        }
        let now_inst = Instant::now();
        let elapsed_secs = now_inst.duration_since(self.last_tick).as_secs_f64();
        let raw_dt = elapsed_secs.min(0.25);
        self.last_tick = now_inst;
        let dt = if (0.003..=0.028).contains(&raw_dt) && (0.003..=0.028).contains(&self.smoothed_dt)
        {
            self.smoothed_dt * 0.72 + raw_dt * 0.28
        } else {
            raw_dt
        };
        self.smoothed_dt = dt;
        let now = crate::shell::system_clock::local_now();
        let frame_time = FrameTime { now, now_inst, elapsed_secs, dt };

        self.sync_lyrics_and_calendar_configs_if_changed();

        let (fg_changed, closed_before_render) = self.dismiss_external_popups();
        if fg_changed {
            self.last_top_overlap_check = now_inst - Duration::from_secs(2);
        }
        self.poll_share_card();
        self.poll_config_backup_dialogs(ctx, now);
        let image_result = self.clipboard_image_rx.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => Some(ImageRestoreResult::Failed),
            Err(TryRecvError::Empty) => None,
        });
        if let Some(result) = image_result {
            self.clipboard_image_rx = None;
            let message = match result {
                ImageRestoreResult::Copied => "已复制图片",
                ImageRestoreResult::Pasted => "已贴回图片",
                ImageRestoreResult::Failed => "图片复制失败，请重试",
            };
            self.say_bubble(message, "", None, None, 2.6);
        }
        self.poll_petpack_load(ctx);
        if !currently_dragging {
            self.update_desktop_travel_limits(ctx.pixels_per_point(), false);
        }
        self.accept_desktop_file_drops(ctx, cursor_in_window);
        if cursor_in_window.is_some() {
            crate::shell::env_sense::mark_display_active();
        }
        crate::shell::native_stage::set_pin_across_virtual_desktops(
            self.settings.pin_across_virtual_desktops,
        );
        crate::shell::native_stage::panel_keyboard::set_paw_hotkey_enabled(
            self.settings.paw_hotkey_enabled,
        );
        if crate::shell::native_stage::panel_keyboard::take_paw_hotkey_fired() {
            let enabled = self.settings.effective_paw_enabled_tabs();
            let default_tab = if enabled.contains(&self.settings.paw_default_tab) {
                self.settings.paw_default_tab
            } else {
                enabled[0]
            };
            let was_open = self.renderer.paw_panel.open;
            self.renderer.paw_panel.toggle(default_tab);
            #[cfg(windows)]
            let top_raw = self
                .top_paw_stage
                .hwnd()
                .map_or(0isize, |h| h.0 as isize);
            #[cfg(not(windows))]
            let top_raw = 0isize;
            if !was_open && self.renderer.paw_panel.open {
                self.panel_keyboard.take(top_raw);
            } else if was_open && !self.renderer.paw_panel.open {
                self.panel_keyboard.release(top_raw, true);
            }
        }
        if !self.renderer.paw_panel.open && self.panel_keyboard.is_holding() {
            #[cfg(windows)]
            let top_raw = self
                .top_paw_stage
                .hwnd()
                .map_or(0isize, |h| h.0 as isize);
            #[cfg(not(windows))]
            let top_raw = 0isize;
            self.panel_keyboard.release(top_raw, true);
        }
        let locked = screen_locked() || crate::shell::env_sense::display_powered_off();
        self.update_office_input(now_inst, locked, cursor_in_window, currently_dragging);
        self.advance_notifications(dt, locked);
        // 3. 推进健康陪伴、养宠管家与天气事件
        let weather = self.weather_svc.snapshot();

        self.advance_health_and_calendar(frame_time, locked, &weather);
        self.renderer.paw_panel.set_sedentary_stand_feedback(
            self.health.sedentary_stand_feedback(&self.daily, now_inst),
        );

        self.poll_service_alerts(fg_changed);
        let bt_needed = self.bluetooth_service_needed();
        self.bt_svc.sync_enabled(bt_needed);
        let monitor_count = self.monitor_areas.snapshot().len();
        self.poll_system_alerts(locked, monitor_count);
        let media_snap = self.media_svc.snapshot();
        self.sync_music(media_snap.as_ref());
        let media_playing = media_snap.as_ref().is_some_and(|m| m.playing);
        let want_spectrum = !locked
            && media_playing
            && !self.settings.paw_reduce_motion
            && (self.settings.paw_anchor_mode.is_docked()
                || (self.renderer.paw_panel.open
                    && self.renderer.paw_panel.active_tab == crate::config::PawTab::Music));
        crate::shell::env_sense::sync_spectrum_demand(
            want_spectrum,
            media_snap.as_ref().map_or("", |m| m.source.as_str()),
        );
        crate::ui::paw_panel::set_active_media_sources(ctx, &self.media_svc.available_sources());

        self.sync_bag_chase(locked, currently_dragging);
        self.sync_window_perch(now_inst, locked, currently_dragging);
        let trail_step = self.begin_trail_step(locked || currently_dragging);
        let raw_stage_pos = self.advance_pet(
            frame_time, cursor_in_window, currently_dragging, locked, closed_before_render,
            media_playing,
        );

        self.finish_trail_step(trail_step, now_inst, locked);

        // Update placement after the animation has advanced and before painting.
        let cursor_for_render =
            self.update_desktop_layout(ctx, cursor_in_window, currently_dragging, media_playing);

        // 6. 渲染桌面透明舞台与道具弹出抽屉
        let mail_snap = self.mail_svc.snapshot();
        let bt_devices = self.bt_svc.snapshot();
        let lyrics_snap = self.lyrics_svc.snapshot();
        let calendar_snap = self.calendar_svc.snapshot();
        let ai_quota_snap = self.ai_quota_svc.snapshot();
        self.renderer
            .paw_panel
            .set_ai_quota_snapshot(ai_quota_snap.clone());
        self.settings_ui.ai_quota_snap = ai_quota_snap.clone();
        self.check_low_ai_quota_alerts(&ai_quota_snap);
        let stock_snap = self.stock_svc.snapshot_arc();
        self.renderer
            .paw_panel
            .set_stock_snapshot(std::sync::Arc::clone(&stock_snap));
        self.settings_ui.stock_snap = stock_snap;
        self.updater.tick(
            ctx,
            self.settings.auto_check_updates,
            self.settings.auto_install_update_on_exit,
            &self.settings.ignored_update_version,
        );
        self.settings_ui.update_snap = self.updater.snapshot();
        self.renderer
            .paw_panel
            .set_audio_mixer_snapshot(self.audio_mixer_svc.snapshot());
        self.renderer
            .paw_panel
            .set_window_pin_snapshot(self.window_pin_svc.snapshot());
        self.renderer.paw_panel.toolbox_state.window_pin_show_in_capsule =
            self.settings.toolbox.window_pin.show_in_capsule;
        self.sync_plugins_and_themes_if_changed(ctx);
        self.poll_plugins_and_push_ui(ctx);
        self.poll_notice_api(ctx, now_inst);
        self.poll_ai_sessions_and_push_ui(now.timestamp(), locked);
        self.sync_backdrop_luma_sampler(ctx);
        let monitors = self.monitor_areas.snapshot();
        let main_ppp = ctx.pixels_per_point().max(0.25);
        let main_wa = self.last_work_area_px.unwrap_or_else(|| {
            monitors
                .first()
                .map(|m| m.work_area)
                .unwrap_or((0, 0, 1920, 1040))
        });
        let main_saved = if self.settings.compact_mode {
            self.settings.compact_pos
        } else {
            self.settings.full_pos
        };
        let main_base_ox = if self.settings.compact_mode {
            COMPACT_X_OFFSET
        } else {
            0.0
        };
        let cat_world_x = self.stage.behavior.x as f32 + main_base_ox;
        let (cat_sx_px, cat_sy_px) = resolved_cat_screen_anchor(
            main_saved,
            cat_world_x,
            self.settings.compact_mode,
            main_ppp,
            main_wa,
        );
        let cat_body_center_px = (cat_sx_px, cat_sy_px - (68.0 * main_ppp).round() as i32);
        let cat_visible_for_paw =
            !self.user_hidden && !self.main_fullscreen_hidden && self.settings.edge_dock.is_none();

        self.renderer.stowing_ground_props = self.preparing_window_perch() || self.stage.window_perch.is_some();
        self.renderer.suppress_hover_ui = self.post_drawer_shield.is_some();
        self.renderer.hide_beside_paw = !self.desktop_paw_attached();
        self.renderer.paw_gesture_owns_click = !self.paw_gesture.is_idle();
        self.renderer.paw_panel.pending_charge_ratio =
            self.paw_gesture.pending_charge_ratio(now_inst);
        self.renderer.paw_panel.aiming_ring_active = self.paw_gesture.is_aiming();
        self.renderer.paw_panel.drag_dock_hint = None;
        self.renderer.paw_panel.top_capsule_morph_t = Some(
            self.paw_gesture
                .top_capsule_morph_t(self.settings.paw_anchor_mode.is_docked()),
        );
        self.renderer.paw_panel.near_cat_return_glow = self
            .paw_gesture
            .is_dragging_near_cat(Some(cat_body_center_px), cat_visible_for_paw);
        self.renderer.paw_panel.sphere_spin_rad = self.paw_gesture.sphere_spin_rad();
        let drawer_open_before_render = self.active_drawer.is_some();
        let paw_open_before_render = self.renderer.paw_panel.open;
        let (pet_available, bag_available) = self.reminder_surfaces(locked);
        let active = self.notify_queue.active()
            .filter(|active| self.projected_queue_key.as_deref() == Some(active.item.dedup_key.as_str()));
        let notice_category = active.map(|active| active.item.category);
        let route = if notice_category == Some(NotifyCategory::ContextSuggestion) {
            Some((!bag_available && pet_available, bag_available))
        } else {
            notice_category
                .and_then(|category| category.reminder_group())
                .map(|group| {
                    self.settings
                        .reminder_targets(group, pet_available, bag_available)
                })
        };
        let (pet_presents, mut top_presents) = route.unwrap_or((pet_available, false));
        let pet_hidden_for_dispatch = active.is_some_and(|active| {
            self.notice_presentation.hidden_pet == Some(active.dispatched_at)
        });
        let queued_notice = route.is_some();
        if self
            .messenger_preview_banner
            .is_some_and(|(_, until, _)| now_inst >= until || self.flash_svc.presented_unreads().is_empty())
        {
            self.messenger_preview_banner = None;
        }
        let preview_messenger_banner = (!queued_notice && bag_available)
            .then_some(self.messenger_preview_banner)
            .flatten();
        let preview_messenger_bubble = preview_messenger_banner.map(|(_, _, unread)| SpeechBubble {
            title: format!("{}有新消息", unread.client.name()),
            body: String::new(),
            action_label: Some("查看".to_string()),
            action: Some(BubbleAction::OpenMessenger(Some(unread))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        });
        if preview_messenger_bubble.is_some() {
            top_presents = true;
        }
        let reviewed = pet_available && self.reviewed_reminder.is_some();
        let mut projected_pet_bubble = (queued_notice && pet_presents && !pet_hidden_for_dispatch && !reviewed)
            .then(|| self.bubble.clone()).flatten();
        let was_projected_to_pet = projected_pet_bubble.is_some();
        let display_stamp = active
            .map(|active| active.dispatched_at)
            .or_else(|| preview_messenger_banner.map(|(stamp, _, _)| stamp));
        let event_key = active.map(|active| active.item.dedup_key.clone());
        self.renderer.paw_panel.reminders_managed = true;
        self.renderer.paw_panel.reminder_dispatch_key = event_key.clone().or_else(|| {
            preview_messenger_banner.map(|(_, _, u)| format!("messenger-preview-{:?}", u.client))
        });
        self.renderer.paw_panel.bag_is_presenting = top_presents;
        self.renderer.paw_panel.sync_active_bubble(
            if queued_notice {
                self.bubble.as_ref()
            } else {
                preview_messenger_bubble.as_ref()
            },
            if queued_notice {
                self.renderer.bubble_can_snooze
            } else {
                false
            },
            if queued_notice {
                notice_category
            } else {
                preview_messenger_bubble.as_ref().map(|_| NotifyCategory::Messenger)
            },
        );
        self.renderer.paw_panel.retain_one_shot_notice(now.date_naive());
        self.renderer.paw_panel.update_routed_popover(
            !self.settings.paw_anchor_mode.is_docked(),
            display_stamp,
        );
        self.renderer.pet_reminder_key = if reviewed {
            self.reviewed_reminder.as_ref().map(|(key, _)| key.clone())
        } else if was_projected_to_pet {
            event_key
        } else {
            None
        };
        self.renderer.pet_reminder_surfaces = Some((pet_available, bag_available));
        let mut review_bubble = self.reviewed_reminder.as_ref()
            .filter(|_| reviewed)
            .map(|(_, bubble)| bubble.clone());
        let sys_bat = self.poll_system_battery(now_inst);
        let queue_can_snooze = self.renderer.bubble_can_snooze;
        let stage_bubble = if reviewed {
            self.renderer.bubble_can_snooze = self.renderer.pet_reminder_key.as_deref()
                .is_some_and(|key| {
                    (queue_can_snooze && self.projected_queue_key.as_deref() == Some(key))
                        || self.daily.reminders.iter().any(|r| r.id == key)
                });
            &mut review_bubble
        } else if queued_notice {
            &mut projected_pet_bubble
        } else {
            &mut self.bubble
        };
        crate::ui::theme::begin_glass_blur_frame(ctx);
        crate::ui::paw_panel::set_active_bt_devices(ctx, &bt_devices);
        crate::ui::paw_panel::set_active_system_battery(ctx, sys_bat);
        crate::ui::paw_panel::set_active_perf_snapshot(ctx, self.perf_svc.snapshot_arc());
        let mut stage_out = self.renderer.render(
            ctx,
            now,
            &self.stage,
            &self.settings,
            &mut self.daily,
            self.health.pomo,
            self.health.sedentary_secs,
            &weather,
            &self.clip_svc,
            &mail_snap,
            self.flash_svc.presented_unreads(),
            media_snap.as_ref(),
            &bt_devices,
            Some(&lyrics_snap),
            Some(&calendar_snap),
            &mut self.active_drawer,
            stage_bubble,
            cursor_for_render,
        );
        self.renderer.bubble_can_snooze = queue_can_snooze;
        if reviewed && review_bubble.is_none() {
            self.reviewed_reminder = None;
        }
        if was_projected_to_pet && projected_pet_bubble.is_none() {
            self.notice_presentation.hidden_pet = display_stamp;
        }
        if !queued_notice && self.projected_queue_key.is_some() && self.bubble.is_none() {
            if let Some(k) = self.projected_queue_key.clone() {
                let _ = revert_presented_to_pending(&mut self.daily, &k);
            }
            self.notify_queue.dismiss_active();
            self.sync_bubble_from_queue();
        }
        if !drawer_open_before_render && self.active_drawer.is_some() {
            self.renderer.paw_panel.close();
        }
        if (drawer_open_before_render && self.active_drawer.is_none())
            || (paw_open_before_render && !self.renderer.paw_panel.open)
        {
            self.post_drawer_shield = Some((
                raw_stage_pos,
                now_inst + Duration::from_millis(120),
                now_inst + Duration::from_millis(1250),
            ));
            self.renderer.clear_hover_grace();
            self.renderer.suppress_hover_ui = true;
        }

        let desktop_to_screen = |point: Pos2| {
            if let Some((x, y)) = self.desktop_window_pos_px {
                return (x + (point.x * main_ppp).round() as i32,
                    y + (point.y * main_ppp).round() as i32);
            }
            let (cat_win_x, cat_win_ground) = match self.renderer.viewport {
                Some(viewport) if self.settings.edge_dock.is_none() => {
                    (cat_world_x - viewport.cam_x, WORLD_GROUND_Y - viewport.cam_y)
                }
                _ => (cat_world_x, WORLD_GROUND_Y),
            };
            (
                cat_sx_px + ((point.x - cat_win_x) * main_ppp).round() as i32,
                cat_sy_px + ((point.y - cat_win_ground) * main_ppp).round() as i32,
            )
        };
        if pet_available && self.desktop_paw_attached() {
            if let Some(center) = self.renderer.paw_panel.beside_paw_center() {
                self.beside_paw_screen_center_px = Some(desktop_to_screen(center));
            }
        }
        if let Some(press_win) = stage_out.paw_press_center_win {
            if self.paw_gesture.is_idle() || self.paw_gesture.is_flying() {
                let (paw_sx, paw_sy) = desktop_to_screen(press_win);
                let mon = monitor_for_screen_px(&monitors, paw_sx, paw_sy);
                let cur_px = global_cursor_screen_px().unwrap_or((paw_sx, paw_sy));
                let kind = stage_out.paw_press_kind.unwrap_or(PawPressKind::Primary);
                let o = self.paw_gesture.begin_press_button(
                    cur_px,
                    (paw_sx, paw_sy),
                    PawAnchorMode::BesideCat,
                    mon,
                    kind,
                    now_inst,
                );
                self.paw_gesture_hw_down = match kind {
                    PawPressKind::Primary => is_primary_mouse_down(),
                    PawPressKind::Secondary => is_secondary_mouse_down(),
                };
                if o == GestureOutcome::EnteredDrag {
                    self.renderer.paw_panel.close();
                }
            }
        }

        crate::ui::paw_panel::set_active_mail_status(ctx, &mail_snap);
        crate::ui::paw_panel::set_active_bt_devices(ctx, &bt_devices);
        crate::ui::paw_panel::set_active_system_battery(ctx, sys_bat);
        let top_paw_animating = self.update_floating_paw(
            ctx,
            FloatingPawFrame {
                time: frame_time,
                locked,
                monitors: &monitors,
                cat_center: cat_body_center_px,
                cat_visible: cat_visible_for_paw,
                top_presents,
                weather: &weather,
                recent_otps: &mail_snap.recent_otps,
                media: media_snap.as_ref(),
                lyrics: &lyrics_snap,
                calendar: &calendar_snap,
            },
            &mut stage_out,
        );
        if self.settings_ui.open {
            self.settings_ui.capsule_timer = self.health.pomo.remaining_seconds();
            self.settings_ui.capsule_media_playing = media_playing;
            if self.settings_ui.shows_calendar_settings() {
                use pawkit_plugin_calendar::CalendarConnectionStatus as CalendarStatus;
                self.settings_ui.calendar_sync_summary = match calendar_snap.status {
                    CalendarStatus::Syncing => Some("正在同步日历…".into()),
                    CalendarStatus::Error | CalendarStatus::AuthRequired => {
                        Some("最近一次日历同步失败，请检查来源或重新连接账号。".into())
                    }
                    CalendarStatus::ConnectedLocal | CalendarStatus::ConnectedFeed => {
                        calendar_snap.updated_at.as_ref().map(|stamp| {
                            if calendar_snap.events.is_empty() {
                                format!("最近同步 {stamp} · 当前没有可显示的日程")
                            } else {
                                format!("最近同步 {stamp}")
                            }
                        })
                    }
                    _ => None,
                };
            }
        }
        self.apply_settings_and_commands(ctx, now, &weather, &mail_snap, &bt_devices, &mut stage_out);

        self.top_paw_animating = top_paw_animating;
        let has_drawer_or_panel = self.active_drawer.is_some() || self.renderer.paw_panel.open;
        let repaint = if top_paw_animating
            || (!self.user_hidden
                && (stage_out.peek_animating || self.renderer.paw_panel.is_animating()))
        {
            Duration::ZERO
        } else if self.user_hidden {
            if self.renderer.paw_panel.open || self.renderer.paw_panel.notice_popover_open {
                if media_playing {
                    Duration::from_millis(33)
                } else {
                    Duration::from_millis(250)
                }
            } else {
                Duration::from_millis(1000)
            }
        } else {
            let pomo_for_repaint = if has_drawer_or_panel || self.bubble.is_some() {
                self.health.pomo
            } else {
                crate::care::Pomodoro::Idle
            };
            let mut interval = recommended_repaint_interval(
                &self.stage,
                self.bubble.is_some(),
                has_drawer_or_panel,
                pomo_for_repaint,
                stage_out.dragging_window,
            );
            if self.health.pomo.is_running() && !interval.is_zero() {
                interval = interval.min(Duration::from_millis(250));
            } else if interval >= Duration::from_millis(180)
                && self.stage.behavior.phase == Phase::Rest
                && self.stage.behavior.rest_clip() == "frontsit"
                && self.stage.behavior.active_sitting_action.is_none()
                && self.settings.edge_dock.is_none()
                && !self.settings.office_mode
            {
                let t_mod = self.stage.behavior.pose_time().rem_euclid(24.0);
                let until_blink = if t_mod < 17.95 {
                    17.95 - t_mod
                } else {
                    24.0 - t_mod + 17.95
                };
                if until_blink > 0.70 {
                    interval = Duration::from_millis(400);
                }
            }
            interval
        };
        (stage_out, repaint)
    }
}

impl Drop for CompanionApp {
    fn drop(&mut self) {
        self.backdrop_luma_sampler = None;
        self.notice_server.stop();
        self.ai_sessions_svc.stop();
        self.aim_overlay_stage.detach();
        self.top_paw_stage.detach();
        set_drawer_open_watch(false);
        set_desktop_gaze_watch(false);
        let _ = self.flush_before_exit();
        self.shutdown_external_plugins();
    }
}
