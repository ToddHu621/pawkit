//! 进宝桌面陪伴核心编排层：串联姿态光流引擎、健康番茄钟、铲屎官管家、双城天气与零侵入办公轻助手。

use crate::assist::calendar::{CalendarConfig, CalendarService};
use crate::assist::lyrics::{LyricsConfig, LyricsService};
use crate::assist::mail_otp::MailOtpService;
use crate::assist::safe_clipboard::{
    copy_sensitive_otp, paste_back_to_window, ImageRestoreResult, SafeClipboardService,
};
use crate::assist::{
    discover_local_accounts, open_file_or_reveal, AiAccountStatus, AiDisplayMode, AiQuotaService,
    AiQuotaStateSnapshot, BluetoothCareService, MessengerFlashService, ShelfFilePicker, UnreadItem,
};
use crate::care::notify_queue::{
    NotifyAction, NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue,
};
use crate::care::reminders::{
    acknowledge_reminder_id, acknowledge_reminder_kind, dismiss_reminder_id,
    mark_reminder_presented, poll_due_snoozed_reminders_when, revert_presented_to_pending,
    snooze_reminder, todo_reminder_id, upsert_reminder, upsert_sedentary_reminder,
    upsert_todo_reminder, upsert_water_reminder, CalendarEventPhase, DEFAULT_CARE_VALID_SECS,
    DEFAULT_SNOOZE_SECS, DEFAULT_TODO_VALID_SECS,
};
use crate::care::{CompanionTrigger, DualWeatherService, HealthAndCareRuntime};
use crate::config::{
    Activity, AssetPaths, DailyState, PawAnchorMode, PawVisibility, PersistedReminderKind,
    Settings, SittingAction,
};
use crate::pet::behavior::{Behavior, Phase, StageEvaluator};
use crate::pet::jb6_book::Jb6Atlas;
use crate::pet::petpack::resolve_active_assets;
use crate::shell::env_sense::{screen_locked, MediaSenseService};
#[cfg(windows)]
use crate::shell::env_sense::foreground_overlaps_top_capsule;
use crate::shell::native_stage::{
    global_cursor_screen_px, is_escape_pressed,
    is_primary_mouse_down, is_secondary_mouse_down, last_external_foreground_hwnd, rect_to_px,
    resolve_desktop_paw_layout, resolve_desktop_placement_with_extra,
    resolve_free_stay_placement, resolved_cat_screen_anchor,
    set_desktop_gaze_watch, set_drawer_open_watch, take_drawer_escape, take_foreground_changed, take_outside_drawer_dismiss, AimOverlayStage,
    HitSnapshot, MonitorWorkAreaCache, PeekTransform, StageViewport, TaskbarGeometry, TopPawStage,
    COMPACT_STAGE_H, COMPACT_STAGE_W, COMPACT_X_OFFSET, WORLD_GROUND_Y,
};
use crate::shell::paw_physics::{
    monitor_for_screen_px, GestureOutcome, PawGestureState, PawPressKind,
};
use crate::shell::tray;
use crate::ui::paw_panel::{should_show_music_strip, TopFixedPawInput};
use crate::ui::settings_view::SettingsBookUi;
use crate::ui::share_card::{spawn_share_card_job, GeneratedCard};
use crate::ui::stage_view::{
    recommended_repaint_interval, ActiveDrawer, BubbleAction, PreviewShowcase, SpeechBubble,
    StageCommand, StageFrameOutput, StageRenderer,
};
use crate::ui::theme::{install_fonts_and_theme, stage_ui_scale};
use chrono::{Local, Timelike};
use eframe::egui::{self, Pos2, Rect, ViewportBuilder, ViewportClass, ViewportId};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

mod bag_play;
mod office_mode;
mod window_perch;
mod floating_paw;
mod frame_updates;
pub(crate) mod petpacks;
pub(crate) mod plugins;
#[cfg(test)]
mod stroll_tests;
mod system_alerts;

use floating_paw::FloatingPawFrame;
use frame_updates::FrameTime;
use petpacks::PetPackLoader;

const TOP_PAW_VIEWPORT_TITLE: &str = "PawkitTopPaw";
const SETTINGS_SAVE_DELAY: Duration = Duration::from_millis(400);
const SETTINGS_SAVE_RETRY: Duration = Duration::from_secs(3);

#[cfg(windows)]
fn read_system_battery() -> Option<(u8, bool)> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return None;
    }
    if s.BatteryFlag == 128 || s.BatteryLifePercent > 100 {
        return None;
    }
    let charging = s.ACLineStatus == 1 || (s.BatteryFlag & 8) != 0;
    Some((s.BatteryLifePercent, charging))
}

#[cfg(not(windows))]
fn read_system_battery() -> Option<(u8, bool)> {
    None
}

fn lyrics_config_from_settings(s: &Settings) -> LyricsConfig {
    LyricsConfig {
        enabled: s.lyrics_enabled,
        network_enabled: s.lyrics_network_enabled,
        show_translation: s.lyrics_show_translation,
        offset_ms: s.lyrics_offset_ms,
        local_dir: s.lyrics_local_dir.clone(),
    }
}

fn calendar_config_from_settings(s: &Settings) -> CalendarConfig {
    CalendarConfig {
        enabled: s.calendar_enabled,
        network_enabled: s.calendar_network_enabled,
        local_ics_path: s.calendar_local_ics_path.clone(),
        ics_url: s.calendar_ics_url.clone(),
        remind_mins: s.calendar_remind_mins,
    }
}

#[derive(Default)]
struct ReminderPresentation {
    hidden_pet: Option<Instant>,
}

/// 按需懒启动的双城天气服务：关闭时不创建后台线程，运行期切换开关即时启停。
pub struct LazyWeatherService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<DualWeatherService>>,
}

impl LazyWeatherService {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: std::sync::Mutex::new(None),
        }
    }

    pub fn sync_config_with_positions(
        &self,
        enabled: bool,
        office_city: &str,
        office_pos: Option<crate::care::GeoPosition>,
        home_city: &str,
        home_pos: Option<crate::care::GeoPosition>,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !enabled {
            *guard = None;
            return;
        }
        let svc = guard.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            DualWeatherService::start(move || ctx.request_repaint())
        });
        svc.sync_config_with_positions(enabled, office_city, office_pos, home_city, home_pos);
    }

    pub fn refresh_now(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.refresh_now();
        }
    }

    pub fn snapshot(&self) -> crate::care::WeatherPairSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.snapshot(),
            None => crate::care::WeatherPairSnapshot {
                availability: crate::care::WeatherAvailability::Disabled,
                status: "未开启".into(),
                ..Default::default()
            },
        }
    }
}

fn validate_local_directory_path(raw: &str) -> Option<std::path::PathBuf> {
    if raw.chars().any(|c| c.is_control()) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains("://")
    {
        return None;
    }
    let bytes = trimmed.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b':' {
            if idx != 1
                || !bytes[0].is_ascii_alphabetic()
                || !matches!(bytes.get(2), Some(b'\\' | b'/'))
            {
                return None;
            }
        }
    }
    let path = std::path::Path::new(trimmed);
    if !path.is_dir() {
        return None;
    }
    let canonical = std::fs::canonicalize(path).ok()?;
    if !canonical.is_dir() {
        return None;
    }
    #[cfg(windows)]
    {
        let s = canonical.to_string_lossy();
        if s.len() >= 8 && s[..8].eq_ignore_ascii_case(r"\\?\UNC\") {
            return None;
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            let clean = std::path::PathBuf::from(stripped);
            if clean.is_dir() {
                return Some(clean);
            }
        }
    }
    Some(canonical)
}

/// 按需懒启动的蓝牙外设守望服务：无需蓝牙提醒且未查看无线面板时停止 6s/15s 后台轮询线程。
pub struct LazyBluetoothCareService {
    ctx: egui::Context,
    inner: Option<BluetoothCareService>,
}

impl LazyBluetoothCareService {
    fn new(ctx: egui::Context) -> Self {
        Self { ctx, inner: None }
    }

    pub fn sync_enabled(&mut self, needed: bool) {
        if needed {
            if self.inner.is_none() {
                let ctx = self.ctx.clone();
                match BluetoothCareService::try_start(move || ctx.request_repaint()) {
                    Some(svc) => self.inner = Some(svc),
                    None => {
                        self.ctx
                            .request_repaint_after(Duration::from_millis(120));
                    }
                }
            }
        } else {
            self.inner = None;
        }
    }

    pub fn snapshot(&self) -> Vec<crate::assist::BtDevice> {
        self.inner.as_ref().map_or_else(Vec::new, BluetoothCareService::snapshot)
    }

    pub fn connected_observation(
        &self,
        after: Option<Instant>,
    ) -> Option<(Instant, u64, Vec<crate::assist::BtDevice>)> {
        self.inner
            .as_ref()
            .and_then(|svc| svc.connected_observation(after))
    }

    pub fn reset_low_battery_alerts(&mut self) {
        if let Some(svc) = self.inner.as_mut() {
            svc.reset_low_battery_alerts();
        }
    }

    pub fn poll_low_battery_alert(&mut self) -> Option<crate::assist::BtDevice> {
        self.inner
            .as_mut()
            .and_then(BluetoothCareService::poll_low_battery_alert)
    }
}

/// 按需懒启动的邮箱验证码服务：关闭时不创建后台线程，启用或点击测试连接时即时启动。
pub struct LazyMailOtpService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<MailOtpService>>,
}

impl LazyMailOtpService {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: std::sync::Mutex::new(None),
        }
    }

    fn ensure_started<'a>(
        &self,
        guard: &'a mut Option<MailOtpService>,
    ) -> &'a MailOtpService {
        guard.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            MailOtpService::start(move || ctx.request_repaint())
        })
    }

    pub fn sync_config(&self, cfg: crate::assist::mail_otp::MailOtpConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled {
            *guard = None;
            return;
        }
        self.ensure_started(&mut guard).sync_config(cfg);
    }

    pub fn test_connection(
        &self,
        cfg: crate::assist::mail_otp::MailOtpConfig,
        password_override: String,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .test_connection(cfg, password_override);
    }

    pub fn poll_now(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.poll_now();
        }
    }

    pub fn take_new_otp(&self) -> Option<crate::assist::mail_otp::OtpDelivery> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(MailOtpService::take_new_otp)
    }

    pub fn mark_copied(&self, code: &str) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.mark_copied(code);
        }
    }

    pub fn snapshot(&self) -> crate::assist::mail_otp::MailStatusSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.snapshot(),
            None => crate::assist::mail_otp::MailStatusSnapshot {
                phase: crate::assist::mail_otp::MailConnectionPhase::Disabled,
                badge_text: "已关闭".into(),
                detail_text: String::new(),
                status_text: "未启用邮箱验证码监听".into(),
                test_result: None,
                saved_credential_key: None,
                recent_otps: Vec::new(),
                recent_mails: Vec::new(),
                inbox_total: None,
            },
        }
    }
}

/// 按需懒启动的歌词同步服务：关闭时不创建后台线程。
pub struct LazyLyricsService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<LyricsService>>,
    disabled_snapshot: std::sync::Arc<crate::assist::LyricsSnapshot>,
}

impl LazyLyricsService {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: std::sync::Mutex::new(None),
            disabled_snapshot: std::sync::Arc::new(crate::assist::LyricsSnapshot {
                sync_state: crate::assist::SyncState::Disabled,
                status_message: "歌词已关闭".into(),
                ..Default::default()
            }),
        }
    }

    pub fn sync_config(&self, cfg: LyricsConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled {
            *guard = None;
            return;
        }
        let svc = guard.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            LyricsService::start(move || ctx.request_repaint())
        });
        svc.sync_config(cfg);
    }

    pub fn sync_media(&self, media: Option<&crate::shell::env_sense::MediaSnapshot>) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.sync_media(media);
        }
    }

    pub fn retry_current(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.retry_current();
        }
    }

    pub fn snapshot(&self) -> std::sync::Arc<crate::assist::LyricsSnapshot> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.snapshot(),
            None => std::sync::Arc::clone(&self.disabled_snapshot),
        }
    }
}

/// 按需懒启动的日程服务：关闭时不创建后台线程，启用或操作本地日程时即时启动。
pub struct LazyCalendarService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<CalendarService>>,
    disabled_snapshot: std::sync::Arc<crate::assist::CalendarSnapshot>,
}

impl LazyCalendarService {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: std::sync::Mutex::new(None),
            disabled_snapshot: std::sync::Arc::new(crate::assist::CalendarSnapshot {
                status: crate::assist::CalendarConnectionStatus::Disabled,
                status_message: "日程已关闭".into(),
                ..Default::default()
            }),
        }
    }

    fn ensure_started<'a>(
        &self,
        guard: &'a mut Option<CalendarService>,
    ) -> &'a CalendarService {
        guard.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            CalendarService::start(move || ctx.request_repaint())
        })
    }

    pub fn sync_config(&self, cfg: CalendarConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled {
            if let Some(svc) = guard.as_ref() {
                svc.sync_config(cfg);
            }
            return;
        }
        self.ensure_started(&mut guard).sync_config(cfg);
    }

    pub fn refresh_now(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.refresh_now();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_local_event(
        &self,
        uid: Option<String>,
        title: String,
        start_unix: i64,
        end_unix: Option<i64>,
        all_day: bool,
        location: String,
        reminder_mins: Option<u32>,
    ) -> Result<String, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard).upsert_local_event(
            uid,
            title,
            start_unix,
            end_unix,
            all_day,
            location,
            reminder_mins,
        )
    }

    pub fn remove_local_event(&self, uid: &str) -> Result<(), String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard).remove_local_event(uid)
    }

    pub fn poll_due_reminders(
        &self,
        now_unix: i64,
        default_remind_mins: u32,
    ) -> Vec<crate::assist::CalendarMeetingReminder> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.poll_due_reminders(now_unix, default_remind_mins),
            None => Vec::new(),
        }
    }

    pub fn snapshot(&self) -> std::sync::Arc<crate::assist::CalendarSnapshot> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.snapshot(),
            None => std::sync::Arc::clone(&self.disabled_snapshot),
        }
    }
}

/// 按需懒启动的 AI 额度服务：关闭时不创建后台线程、不读取磁盘缓存。
pub struct LazyAiQuotaService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<AiQuotaService>>,
}

impl LazyAiQuotaService {
    fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: std::sync::Mutex::new(None),
        }
    }

    fn ensure_started<'a>(&self, guard: &'a mut Option<AiQuotaService>) -> &'a AiQuotaService {
        guard.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            AiQuotaService::start(move || ctx.request_repaint())
        })
    }

    pub fn sync_config(&self, cfg: crate::assist::AiQuotaConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !cfg.enabled {
            *guard = None;
            return;
        }
        self.ensure_started(&mut guard).sync_config(cfg);
    }

    pub fn seed_verified_snapshot(
        &self,
        acc: &crate::assist::AiAccount,
        snapshot: crate::assist::AiAccountSnapshot,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .seed_verified_snapshot(acc, snapshot);
    }

    pub fn refresh_now(&self) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().is_some_and(AiQuotaService::refresh_now)
    }

    pub fn snapshot(&self) -> AiQuotaStateSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .map(AiQuotaService::snapshot)
            .unwrap_or_default()
    }
}

/// 按需懒启动的 AI 会话感知服务：关闭时不创建后台线程、不持目录句柄，快速启停自动重试。
pub struct LazyAiSessionService {
    ctx: egui::Context,
    inner: Option<crate::assist::ai_sessions::AiSessionService>,
    last_cfg: crate::assist::ai_sessions::AiSessionsConfig,
}

impl LazyAiSessionService {
    pub fn new(
        ctx: egui::Context,
        cfg: crate::assist::ai_sessions::AiSessionsConfig,
    ) -> Self {
        let inner = if cfg.enabled {
            let ctx_wake = ctx.clone();
            match crate::assist::ai_sessions::AiSessionService::try_start(
                cfg.clone(),
                move || ctx_wake.request_repaint(),
            ) {
                Some(svc) => Some(svc),
                None => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                    None
                }
            }
        } else {
            None
        };
        Self {
            ctx,
            inner,
            last_cfg: cfg,
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner.is_some()
    }

    pub fn sync(&mut self, cfg: &crate::assist::ai_sessions::AiSessionsConfig) {
        if !cfg.enabled {
            self.inner = None;
        } else if self.inner.is_none() {
            let ctx_wake = self.ctx.clone();
            match crate::assist::ai_sessions::AiSessionService::try_start(
                cfg.clone(),
                move || ctx_wake.request_repaint(),
            ) {
                Some(svc) => self.inner = Some(svc),
                None => {
                    self.ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        } else if let Some(svc) = self.inner.as_ref() {
            if *cfg != self.last_cfg {
                svc.update_config(cfg.clone());
            }
        }
        self.last_cfg = cfg.clone();
    }

    pub fn stop(&mut self) {
        self.inner = None;
    }

    pub fn snapshot(&self) -> std::sync::Arc<crate::assist::ai_sessions::AgentSessionSnapshot> {
        self.inner
            .as_ref()
            .map(crate::assist::ai_sessions::AiSessionService::snapshot)
            .unwrap_or_default()
    }

    pub fn drain_transitions(&self) -> Vec<crate::assist::ai_sessions::SessionTransition> {
        self.inner
            .as_ref()
            .map(crate::assist::ai_sessions::AiSessionService::drain_transitions)
            .unwrap_or_default()
    }

    pub fn ingest_hook_event(&self, event: crate::assist::ai_sessions::SessionHookEvent) {
        if let Some(svc) = self.inner.as_ref() {
            svc.ingest_hook_event(event);
        }
    }

    pub fn refresh_now(&self) {
        if let Some(svc) = self.inner.as_ref() {
            svc.refresh_now();
        }
    }
}

/// 按需懒启动的自选行情服务：关闭时不加载行情缓存、不创建后台线程、零 60s 定时唤醒。
pub(crate) struct LazyStockWatchService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<crate::assist::stock_watch::StockWatchService>>,
    last_visibility: std::sync::Mutex<Option<(bool, bool, i64)>>,
    empty_snapshot: std::sync::Arc<crate::assist::StockStateSnapshot>,
}

impl LazyStockWatchService {
    fn new(config: crate::assist::StockWatchConfig, ctx: egui::Context) -> Self {
        let started = if config.enabled {
            let ctx_wake = ctx.clone();
            Some(crate::assist::stock_watch::StockWatchService::start(
                config,
                move || ctx_wake.request_repaint(),
            ))
        } else {
            None
        };
        Self {
            ctx,
            inner: std::sync::Mutex::new(started),
            last_visibility: std::sync::Mutex::new(None),
            empty_snapshot: std::sync::Arc::new(crate::assist::StockStateSnapshot::default()),
        }
    }

    pub fn update_config(&self, config: crate::assist::StockWatchConfig) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !config.enabled {
            *guard = None;
            return;
        }
        if let Some(svc) = guard.as_ref() {
            svc.update_config(config);
        } else {
            let ctx_wake = self.ctx.clone();
            let svc = crate::assist::stock_watch::StockWatchService::start(config, move || {
                ctx_wake.request_repaint()
            });
            if let Some((pv, cv, ts)) = *self.last_visibility.lock().unwrap_or_else(|e| e.into_inner())
            {
                svc.set_visibility(pv, cv, ts);
            }
            *guard = Some(svc);
        }
    }

    pub fn set_visibility(&self, panel_visible: bool, capsule_visible: bool, now_unix: i64) {
        *self
            .last_visibility
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((panel_visible, capsule_visible, now_unix));
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.set_visibility(panel_visible, capsule_visible, now_unix);
        }
    }

    pub fn request_refresh(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.request_refresh();
        }
    }

    pub fn request_kline(&self, id: crate::assist::SecurityId) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map_or(0, |svc| svc.request_kline(id))
    }

    pub fn request_kline_period(
        &self,
        id: crate::assist::SecurityId,
        period: crate::assist::stock_watch::KlinePeriod,
    ) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .map_or(0, |svc| svc.request_kline_period(id, period))
    }

    pub fn request_intraday(&self, id: crate::assist::SecurityId) -> u64 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map_or(0, |svc| svc.request_intraday(id))
    }

    pub fn request_search(&self, query: String) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.request_search(query);
        }
    }

    pub fn snapshot_arc(&self) -> std::sync::Arc<crate::assist::StockStateSnapshot> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(svc) => svc.snapshot_arc(),
            None => std::sync::Arc::clone(&self.empty_snapshot),
        }
    }
}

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
    pub(crate) audio_mixer_svc: crate::assist::audio_mixer::AudioMixerService,
    pub plugin_registry: pawkit_core::PluginRegistry,
    external_plugins: Option<pawkit_ext::ExternalPluginHost>,
    pub theme_packs: pawkit_ext::ThemePackRegistry,
    last_plugin_sync_sig: (
        std::collections::BTreeSet<String>,
        std::collections::BTreeMap<String, serde_json::Value>,
    ),
    last_theme_pack_id: Option<String>,
    warned_low_ai_accounts: std::collections::HashMap<String, Option<i64>>,
    pub notify_queue: NotifyQueue,
    pub file_picker: ShelfFilePicker,
    pub renderer: StageRenderer,
    pub settings_ui: SettingsBookUi,
    pub active_drawer: Option<ActiveDrawer>,
    office_input: office_mode::OfficeInputMonitor,
    window_perch: window_perch::PerchController,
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

        let mail_svc = LazyMailOtpService::new(ctx.clone());
        let mut init_mail_cfg = settings.mail_otp.clone();
        if settings.disabled_plugins.contains("mail-otp") {
            init_mail_cfg.enabled = false;
        }
        mail_svc.sync_config(init_mail_cfg);

        let ctx_media = ctx.clone();
        let media_svc = MediaSenseService::start(move || ctx_media.request_repaint());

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
            audio_mixer_svc,
            plugin_registry,
            external_plugins: None,
            theme_packs,
            last_plugin_sync_sig,
            last_theme_pack_id,
            warned_low_ai_accounts: std::collections::HashMap::new(),
            notify_queue,
            file_picker: ShelfFilePicker::default(),
            renderer,
            settings_ui: SettingsBookUi::default(),
            active_drawer: None,
            office_input: office_mode::OfficeInputMonitor::default(),
            window_perch: Default::default(),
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

    pub fn refresh_monitor_work_areas(&mut self) -> bool {
        if !self.monitor_areas.refresh() {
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
            .and_then(|active| active.item.category.reminder_group().map(|group| (active, group)))
            .is_none_or(|(active, group)| {
                let (pet, bag) = self.reminder_surfaces(false);
                self.notice_presentation.hidden_pet != Some(active.dispatched_at)
                    && self.settings.reminder_targets(group, pet, bag).0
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

    fn persist_settings(&mut self) -> Result<(), String> {
        let result = self.settings.save_checked();
        self.settings_save_at = result.is_err().then(|| Instant::now() + SETTINGS_SAVE_RETRY);
        result
    }

    pub fn save_settings_with_feedback(&mut self) {
        let result = self.persist_settings();
        if self.settings_ui.open {
            self.settings_ui.report_save_result(&result);
        } else if let Err(err) = result {
            self.say_bubble("设置保存失败", err, None, None, 6.0);
        }
    }

    fn queue_settings_save(&mut self) {
        self.settings_save_at = Some(Instant::now() + SETTINGS_SAVE_DELAY);
    }

    fn sync_lyrics_and_calendar_configs_if_changed(&mut self) {
        let cur_lyr = lyrics_config_from_settings(&self.settings);
        if cur_lyr != self.last_lyrics_cfg {
            self.last_lyrics_cfg = cur_lyr.clone();
            self.lyrics_svc.sync_config(cur_lyr);
            self.egui_ctx.request_repaint();
        }
        let cur_cal = calendar_config_from_settings(&self.settings);
        if cur_cal != self.last_calendar_cfg {
            self.last_calendar_cfg = cur_cal.clone();
            self.calendar_svc.sync_config(cur_cal);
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

    pub(super) fn open_ai_session(&mut self, provider: String, thread_id: String) {
        let tx = self.ai_session_jump_tx.clone();
        let ctx = self.egui_ctx.clone();
        let tid = thread_id.clone();
        let snap = self.ai_sessions_svc.snapshot();
        let target_provider = crate::assist::ai_sessions::AgentProvider::from_id_str(&provider);
        let matched = snap.sessions.iter().find(|s| {
            s.key.thread_id == thread_id
                && (s.key.provider.id_str() == provider
                    || target_provider == Some(s.key.provider))
        });
        let canonical_provider = target_provider
            .map(|p| p.id_str().to_string())
            .unwrap_or_else(|| provider.clone());
        let cached_meta = self
            .ai_session_transition_meta
            .get(&(canonical_provider, thread_id.clone()))
            .or_else(|| {
                self.ai_session_transition_meta
                    .get(&(provider.clone(), thread_id.clone()))
            });
        let cwd = matched
            .and_then(|s| s.cwd.clone().filter(|c| !c.trim().is_empty()))
            .or_else(|| {
                matched
                    .map(|s| s.project_name.trim().to_string())
                    .filter(|p| !p.is_empty())
            })
            .or_else(|| cached_meta.and_then(|(c, _)| c.clone()));
        let title = matched
            .map(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| cached_meta.and_then(|(_, t)| t.clone()));
        if let Err(msg) = crate::shell::ai_session_jump::open_ai_session_with_context_async(
            provider,
            thread_id.clone(),
            cwd,
            title,
            move |res| {
                let _ = tx.send((tid, res));
                ctx.request_repaint();
            },
        ) {
            self.renderer
                .paw_panel
                .set_ai_session_jump_feedback(thread_id, msg);
            self.egui_ctx.request_repaint();
        }
    }

    fn notify_action_to_bubble(act: &NotifyAction) -> Option<BubbleAction> {
        match act {
            NotifyAction::None => None,
            NotifyAction::DrinkWater => Some(BubbleAction::DrinkWater),
            NotifyAction::DoStretch => Some(BubbleAction::DoStretch),
            NotifyAction::MarkCareTask(id) => Some(BubbleAction::MarkCareTask(id.clone())),
            NotifyAction::CompleteTodo(id) => Some(BubbleAction::CompleteTodo(id.clone())),
            NotifyAction::OpenCalendar(provider) => Some(BubbleAction::OpenCalendar(*provider)),
            NotifyAction::OpenYarnDrawer => Some(BubbleAction::OpenDrawer(ActiveDrawer::Yarn)),
            NotifyAction::OpenBowlDrawer => Some(BubbleAction::OpenDrawer(ActiveDrawer::Bowl)),
            NotifyAction::OpenMessenger {
                client_tag,
                pid,
                window,
            } => {
                use crate::assist::MessengerClient;
                let client = match client_tag.as_str() {
                    "WeCom" => Some(MessengerClient::WeCom),
                    "Feishu" => Some(MessengerClient::Feishu),
                    "DingTalk" => Some(MessengerClient::DingTalk),
                    "Qq" => Some(MessengerClient::Qq),
                    "WeChat" => Some(MessengerClient::WeChat),
                    _ => None,
                };
                if let Some(client) = client {
                    Some(BubbleAction::OpenMessenger(Some(UnreadItem {
                        client,
                        pid: *pid,
                        window: *window,
                    })))
                } else {
                    Some(BubbleAction::OpenMessenger(None))
                }
            }
            NotifyAction::CopyOtp(code) => Some(BubbleAction::CopyOtp(code.clone())),
            NotifyAction::OpenLocalPath(path) => Some(BubbleAction::OpenLocalPath(path.clone())),
            NotifyAction::UndockFromEdge => Some(BubbleAction::UndockFromEdge),
            NotifyAction::PluginAction {
                plugin_id,
                action_id,
                payload,
            } => Some(BubbleAction::PluginAction {
                plugin_id: plugin_id.clone(),
                action_id: action_id.clone(),
                payload: payload.clone(),
            }),
            NotifyAction::OpenAiSession {
                provider,
                thread_id,
            } => Some(BubbleAction::OpenAiSession {
                provider: provider.clone(),
                thread_id: thread_id.clone(),
            }),
            NotifyAction::OpenAiQuota => Some(BubbleAction::OpenAiQuota),
        }
    }

    fn bubble_action_to_notify(act: Option<BubbleAction>) -> NotifyAction {
        match act {
            None => NotifyAction::None,
            Some(BubbleAction::DrinkWater) => NotifyAction::DrinkWater,
            Some(BubbleAction::DoStretch) => NotifyAction::DoStretch,
            Some(BubbleAction::MarkCareTask(id)) => NotifyAction::MarkCareTask(id),
            Some(BubbleAction::CompleteTodo(id)) => NotifyAction::CompleteTodo(id),
            Some(BubbleAction::OpenDrawer(ActiveDrawer::Yarn)) => NotifyAction::OpenYarnDrawer,
            Some(BubbleAction::OpenDrawer(ActiveDrawer::Bowl)) => NotifyAction::OpenBowlDrawer,
            Some(BubbleAction::OpenDrawer(ActiveDrawer::Bed)) => NotifyAction::None,
            Some(BubbleAction::OpenMessenger(Some(u))) => NotifyAction::OpenMessenger {
                client_tag: format!("{:?}", u.client),
                pid: u.pid,
                window: u.window,
            },
            Some(BubbleAction::OpenMessenger(None)) => NotifyAction::OpenMessenger {
                client_tag: String::new(),
                pid: 0,
                window: 0,
            },
            Some(BubbleAction::OpenCalendar(provider)) => NotifyAction::OpenCalendar(provider),
            Some(BubbleAction::CopyOtp(code)) => NotifyAction::CopyOtp(code),
            Some(BubbleAction::OpenLocalPath(path)) => NotifyAction::OpenLocalPath(path),
            Some(BubbleAction::UndockFromEdge) => NotifyAction::UndockFromEdge,
            Some(BubbleAction::PluginAction {
                plugin_id,
                action_id,
                payload,
            }) => NotifyAction::PluginAction {
                plugin_id,
                action_id,
                payload,
            },
            Some(BubbleAction::OpenAiSession {
                provider,
                thread_id,
            }) => NotifyAction::OpenAiSession {
                provider,
                thread_id,
            },
            Some(BubbleAction::OpenAiQuota) => NotifyAction::OpenAiQuota,
        }
    }

    fn sync_bubble_from_queue(&mut self) {
        if let Some(active) = self.notify_queue.active() {
            let item = &active.item;
            self.projected_queue_key = Some(item.dedup_key.clone());
            self.renderer.bubble_can_snooze =
                item.can_snooze && item.category != NotifyCategory::MailOtp;
            if matches!(
                item.category,
                NotifyCategory::Hydration
                    | NotifyCategory::Sedentary
                    | NotifyCategory::Care
                    | NotifyCategory::Todo
            ) {
                let _ = mark_reminder_presented(&mut self.daily, &item.dedup_key);
            }
            self.bubble = Some(SpeechBubble {
                title: item.title.clone(),
                body: item.body.clone(),
                action_label: item.action_label.clone(),
                action: Self::notify_action_to_bubble(&item.action),
                remaining_secs: active.remaining_secs,
                is_messenger_alert: item.is_messenger_alert,
            });
        } else if self.projected_queue_key.take().is_some() {
            self.renderer.bubble_can_snooze = false;
            self.bubble = None;
        } else if self.bubble.is_none() {
            self.renderer.bubble_can_snooze = false;
        }
    }

    fn push_notify_item(&mut self, item: NotifyItem) {
        self.notify_queue.push(item);
        self.sync_bubble_from_queue();
    }

    fn set_preview_bubble(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        action_label: Option<&str>,
        action: Option<BubbleAction>,
        remaining_secs: f64,
        is_messenger_alert: bool,
    ) {
        self.projected_queue_key = None;
        self.reviewed_reminder = None;
        self.bubble = Some(SpeechBubble {
            title: title.into(),
            body: body.into(),
            action_label: action_label.map(|s| s.to_string()),
            action,
            remaining_secs,
            is_messenger_alert,
        });
    }

    fn daily_pet_actions(&self) -> bool {
        self.settings.pet_display_mode() == crate::config::PetDisplayMode::Daily
            && !self.user_hidden && !self.pure_capsule_mode
    }

    /// 当通知或新消息到来时（桌面陪伴模式下），让进宝抬头端坐或轻蹭撒娇提醒主人，避免打断干饭/喝水。
    fn nudge_sit_up_alert(&mut self, hold_secs: i64) {
        if !self.daily_pet_actions() || self.stage.window_perch.is_some() || self.bag_play.busy() {
            return;
        }
        if self.stage.behavior.current == Activity::FrontSit {
            self.stage
                .behavior
                .request_sitting_action_for_secs(SittingAction::HeadTilt, hold_secs);
        } else if !matches!(
            self.stage.behavior.current,
            Activity::Eat | Activity::Drink
        ) {
            self.stage
                .behavior
                .request_for_secs(Activity::FrontSit, hold_secs);
        }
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

    pub fn say_bubble(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        action_label: Option<&str>,
        action: Option<BubbleAction>,
        secs: f64,
    ) {
        let title_str = title.into();
        let body_str = body.into();
        let dedup_key = format!("bubble:{title_str}");
        let mut item = NotifyItem::simple(
            dedup_key,
            NotifyCategory::System,
            NotifyPriority::Normal,
            title_str,
            body_str,
            secs,
        );
        item.action_label = action_label.map(|s| s.to_string());
        item.action = Self::bubble_action_to_notify(action);
        item.can_snooze = false;
        self.push_notify_item(item);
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
        let locked = screen_locked();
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

        self.sync_bag_chase(locked, currently_dragging);
        self.sync_window_perch(now_inst, locked, currently_dragging);
        let raw_stage_pos = self.advance_pet(
            frame_time, cursor_in_window, currently_dragging, locked, closed_before_render,
            media_playing,
        );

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
        self.renderer
            .paw_panel
            .set_audio_mixer_snapshot(self.audio_mixer_svc.snapshot());
        self.sync_plugins_and_themes_if_changed(ctx);
        self.poll_plugins_and_push_ui(ctx);
        self.poll_notice_api(ctx, now_inst);
        self.poll_ai_sessions_and_push_ui();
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
        let route = notice_category.and_then(|category| category.reminder_group()).map(|group| {
            self.settings.reminder_targets(group, pet_available, bag_available)
        });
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
            self.settings_ui.saved_monitor_available = self.settings.paw_top_monitor
                .map(|saved| monitors.iter().any(|monitor| monitor.index == saved));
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

    fn should_warn_low_ai_window(
        warned: &mut std::collections::HashMap<String, Option<i64>>,
        account_id: &str,
        reset_at_ts: Option<i64>,
    ) -> bool {
        match warned.get_mut(account_id) {
            None => {
                warned.insert(account_id.to_owned(), reset_at_ts);
                true
            }
            Some(prev_reset) => match (*prev_reset, reset_at_ts) {
                (Some(old_ts), Some(new_ts)) if new_ts.abs_diff(old_ts) > 600 => {
                    *prev_reset = Some(new_ts);
                    true
                }
                (None, Some(new_ts)) => {
                    *prev_reset = Some(new_ts);
                    false
                }
                _ => false,
            },
        }
    }

    fn check_low_ai_quota_alerts(&mut self, snap_map: &AiQuotaStateSnapshot) {
        let cfg = &self.settings.ai_quota;
        if !cfg.enabled || !cfg.low_quota_remind {
            return;
        }
        let thresh = cfg.low_quota_threshold_pct as f32;
        let mut to_notify = Vec::new();
        for acc in cfg.accounts.iter().filter(|a| a.enabled) {
            let Some(AiAccountStatus::Live(snap)) = snap_map.statuses.get(&acc.id) else {
                continue;
            };
            if snap.windows.is_empty() {
                if let Some(w) = &snap.wallet {
                    if !w.unlimited && w.remaining <= 0.0 {
                        if !self.warned_low_ai_accounts.contains_key(&acc.id) {
                            self.warned_low_ai_accounts.insert(acc.id.clone(), None);
                            to_notify.push((acc.id.clone(), acc.display_name().to_string(), 0.0, true));
                        }
                    } else if w.unlimited || w.remaining > 1.0 {
                        self.warned_low_ai_accounts.remove(&acc.id);
                    }
                }
                continue;
            }
            let Some(critical_win) = snap.selected_or_critical_window(Some(&acc.selected_window_label)) else {
                continue;
            };
            let rem_pct = critical_win.remaining_pct.clamp(0.0, 100.0);
            if rem_pct <= thresh {
                if Self::should_warn_low_ai_window(
                    &mut self.warned_low_ai_accounts,
                    &acc.id,
                    critical_win.reset_at_ts,
                ) {
                    to_notify.push((acc.id.clone(), acc.display_name().to_string(), rem_pct, false));
                }
            } else if rem_pct >= thresh + 5.0 {
                self.warned_low_ai_accounts.remove(&acc.id);
            }
        }
        for (id, name, rem_pct, wallet_depleted) in to_notify {
            let (title, body) = if wallet_depleted {
                (
                    format!("{name} 余额已耗尽"),
                    "点击百宝袋切换账号或查看充值".to_string(),
                )
            } else {
                (
                    format!("{name} 剩余额度仅 {:.0}%", rem_pct.max(0.0)),
                    "点击百宝袋查看重置时间或切换账号".to_string(),
                )
            };
            let mut item = NotifyItem::simple(
                format!("ai-quota-low-{id}"),
                NotifyCategory::AiSession,
                NotifyPriority::Normal,
                title,
                body,
                10.0,
            );
            item.cooldown_secs = 1800.0;
            item.can_snooze = false;
            item.action_label = Some("查看额度".into());
            item.action = NotifyAction::OpenAiQuota;
            self.push_notify_item(item);
        }
    }

    fn pet_reminder_enabled(&self, group: crate::config::ReminderGroup) -> bool {
        let (pet, bag) = self.reminder_surfaces(false);
        self.settings.reminder_targets(group, pet, bag).0
    }

    fn handle_companion_trigger(&mut self, now: chrono::DateTime<Local>, trig: CompanionTrigger) {
        let animate_pet = self.daily_pet_actions();
        let now_unix = now.timestamp();
        match trig {
            CompanionTrigger::WaterDue => {
                if !upsert_water_reminder(&mut self.daily, &self.settings, now_unix) {
                    return;
                }
                if self.pet_reminder_enabled(crate::config::ReminderGroup::Health) {
                    self.renderer.trigger_water_cup(35.0);
                    self.nudge_sit_up_alert(75);
                }
                let ml_today = self.daily.water_cups * self.settings.water_cup_ml;
                let mut item = NotifyItem::simple(
                    "water-due",
                    NotifyCategory::Hydration,
                    NotifyPriority::Normal,
                    format!(
                        "该喝水啦 ({}/{})",
                        self.daily.water_cups, self.settings.water_goal_cups
                    ),
                    format!("今日已喝 {ml_today} ml · 喝口温水"),
                    35.0,
                );
                item.cooldown_secs = 120.0;
                item.action_label = Some("喝了一杯".to_string());
                item.action = NotifyAction::DrinkWater;
                self.push_notify_item(item);
            }
            CompanionTrigger::SedentaryDue { minutes } => {
                if !upsert_sedentary_reminder(&mut self.daily, minutes, now_unix) {
                    return;
                }
                if animate_pet && self.pet_reminder_enabled(crate::config::ReminderGroup::Health) {
                    self.stage.behavior.request_gesture(true);
                }
                let mut item = NotifyItem::simple(
                    "sedentary-due",
                    NotifyCategory::Sedentary,
                    NotifyPriority::Normal,
                    format!("连续办公 {minutes} 分钟啦"),
                    format!("舒展一下肩颈 · 今日已活动 {} 次", self.daily.stretch_breaks),
                    35.0,
                );
                item.cooldown_secs = 180.0;
                item.action_label = Some("我已活动".to_string());
                item.action = NotifyAction::DoStretch;
                self.push_notify_item(item);
            }
            CompanionTrigger::FocusFinished { minutes } => {
                self.stage.behavior.focus_locked = false;
                self.stage.behavior.release_manual_hold();
                if animate_pet && self.pet_reminder_enabled(crate::config::ReminderGroup::Other) {
                    self.stage.behavior.request_gesture(true);
                }
                let mut item = NotifyItem::simple(
                    "focus-finished",
                    NotifyCategory::Focus,
                    NotifyPriority::High,
                    format!("专注 {minutes} 分钟完成"),
                    format!(
                        "今日累计 {} 分钟 · 歇一歇眼睛",
                        self.daily.focus_minutes
                    ),
                    16.0,
                );
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::BreakFinished => {
                let mut item = NotifyItem::simple(
                    "break-finished",
                    NotifyCategory::Focus,
                    NotifyPriority::Normal,
                    "休息结束啦",
                    "随时开启下一段专注",
                    10.0,
                );
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::OffWorkSoon { mins_left } => {
                let mut item = NotifyItem::simple(
                    "offwork-soon",
                    NotifyCategory::OffWork,
                    NotifyPriority::Normal,
                    format!("还有 {mins_left} 分钟下班"),
                    "提前保存手头工作",
                    15.0,
                );
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::OffWorkNow => {
                if animate_pet && self.pet_reminder_enabled(crate::config::ReminderGroup::Other) {
                    self.stage.behavior.request_gesture(true);
                }
                let mut item = NotifyItem::simple(
                    "offwork-now",
                    NotifyCategory::OffWork,
                    NotifyPriority::High,
                    "到点下班啦~",
                    "今天辛苦啦，准备收工吧",
                    20.0,
                );
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::ScreenUnlockedGreeting => {
                self.nudge_sit_up_alert(60);
                let mut item = NotifyItem::simple(
                    "unlock-greeting",
                    NotifyCategory::Greeting,
                    NotifyPriority::Low,
                    "欢迎回来",
                    "",
                    6.5,
                );
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::CareDueSummary { text, task_id } => {
                let care_id = format!("care-due-{}", task_id.as_deref().unwrap_or("food"));
                if !upsert_reminder(
                    &mut self.daily,
                    &care_id,
                    PersistedReminderKind::Care,
                    text.clone(),
                    now_unix,
                    DEFAULT_CARE_VALID_SECS,
                    task_id.clone(),
                ) {
                    return;
                }
                let (lbl, act) = match &task_id {
                    Some(id) => (
                        Some("今日已做".to_string()),
                        NotifyAction::MarkCareTask(id.clone()),
                    ),
                    None => (
                        Some("查看护理".to_string()),
                        NotifyAction::OpenBowlDrawer,
                    ),
                };
                let mut item = NotifyItem::simple(
                    care_id,
                    NotifyCategory::Care,
                    NotifyPriority::Normal,
                    text,
                    "完成后可一键打卡复位",
                    25.0,
                );
                item.cooldown_secs = 1800.0;
                item.action_label = lbl;
                item.action = act;
                self.push_notify_item(item);
            }
            CompanionTrigger::HomeWeatherAlert { text } => {
                let mut item = NotifyItem::simple(
                    format!("weather-alert-{text}"),
                    NotifyCategory::Weather,
                    NotifyPriority::Normal,
                    text,
                    "留意关窗与室内温度",
                    20.0,
                );
                item.cooldown_secs = 1800.0;
                item.can_snooze = false;
                self.push_notify_item(item);
            }
            CompanionTrigger::TodoDue {
                todo_id,
                title,
                remind_time,
                nag_until_done,
                is_renudge,
            } => {
                let valid_secs = now
                    .date_naive()
                    .and_hms_opt(23, 59, 59)
                    .and_then(|end_naive| end_naive.and_local_timezone(Local).earliest())
                    .map(|end_dt| end_dt.timestamp().saturating_sub(now_unix).max(1800))
                    .unwrap_or(DEFAULT_TODO_VALID_SECS);
                if !upsert_todo_reminder(
                    &mut self.daily,
                    &todo_id,
                    &title,
                    &remind_time,
                    now_unix,
                    valid_secs,
                ) {
                    return;
                }
                if self.pet_reminder_enabled(crate::config::ReminderGroup::Calendar) {
                    self.nudge_sit_up_alert(60);
                    if self.settings.paw_emphasis_enabled
                        && !self.settings.paw_reduce_motion
                        && !self.main_fullscreen_hidden
                    {
                        self.renderer.trigger_gentle_emphasis();
                    }
                }
                let heading = if is_renudge {
                    format!("待办还在等你 · {remind_time}")
                } else {
                    format!("到点待办 · {remind_time}")
                };
                let mut item = NotifyItem::simple(
                    todo_reminder_id(&todo_id),
                    NotifyCategory::Todo,
                    NotifyPriority::Normal,
                    heading,
                    title,
                    25.0,
                );
                item.cooldown_secs = if nag_until_done { 60.0 } else { 300.0 };
                item.action_label = Some("已完成".to_string());
                item.action = NotifyAction::CompleteTodo(todo_id);
                item.can_snooze = true;
                self.push_notify_item(item);
            }
        }
    }

    fn zoom_pet(&mut self, percent: i32, offset_from_anchor: egui::Vec2) {
        let previous_scale = self.settings.stage_scale;
        if !self.settings.set_stage_scale_percent(percent) {
            return;
        }
        #[cfg(windows)]
        {
            let old_ppp = self.egui_ctx.pixels_per_point();
            let new_ppp = old_ppp * self.settings.stage_scale / previous_scale;
            let pivot_shift = offset_from_anchor * (old_ppp - new_ppp);
            if let Some(edge) = self.settings.edge_dock {
                if let Some([x, y]) = self.settings.edge_dock_anchor_px.as_mut() {
                    // Keep the perpendicular axis pinned to the screen edge.
                    match edge {
                        crate::config::EdgeDock::Left | crate::config::EdgeDock::Right => {
                            *y += pivot_shift.y;
                        }
                        crate::config::EdgeDock::Bottom => *x += pivot_shift.x,
                    }
                }
            } else if let Some(work_area) = self.last_work_area_px {
                let compact = self.settings.compact_mode;
                let world_x = self.stage.behavior.x as f32
                    + if compact { COMPACT_X_OFFSET } else { 0.0 };
                let origin = if compact {
                    &mut self.settings.compact_pos
                } else {
                    &mut self.settings.full_pos
                };
                let (screen_x, screen_y) =
                    resolved_cat_screen_anchor(*origin, world_x, compact, old_ppp, work_area);
                // Preserve the fractional origin between detents to prevent cumulative
                // rounding drift. Reset an axis to the visible position when clamped.
                let residual = |saved: f32, world: f32, visible: i32| {
                    if saved.round() + (world * old_ppp).round() == visible as f32 {
                        saved - saved.round()
                    } else {
                        0.0
                    }
                };
                let (fraction_x, fraction_y) = origin.map_or((0.0, 0.0), |[x, y]| {
                    (residual(x, world_x, screen_x), residual(y, WORLD_GROUND_Y, screen_y))
                });
                *origin = Some([
                    screen_x as f32 + fraction_x + pivot_shift.x - (world_x * new_ppp).round(),
                    screen_y as f32 + fraction_y + pivot_shift.y - (WORLD_GROUND_Y * new_ppp).round(),
                ]);
            }
        }
        #[cfg(not(windows))]
        let _ = (previous_scale, offset_from_anchor);
        self.queue_settings_save();
        self.egui_ctx.request_repaint();
    }

    pub fn execute_command(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        if !self.daily_pet_actions() && matches!(cmd,
            StageCommand::RequestActivity(_) | StageCommand::RequestSittingAction(_)
            | StageCommand::RequestWakeStrollShowcase | StageCommand::TriggerCatStretchOnly
            | StageCommand::RequestGroom) {
            return;
        }
        self.interrupt_bag_command(&cmd);
        if self.intercept_perch_command(&cmd) { return; }
        match cmd {
            StageCommand::RequestActivity(act) => {
                let starting_travel = matches!(act, Activity::Stroll | Activity::Eat | Activity::Drink | Activity::Play);
                self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), starting_travel);
                if self.stage.behavior.can_request_prop(act) {
                    self.renderer.acknowledge_prop_action(act);
                    self.stage.behavior.request(act);
                }
            }
            StageCommand::RequestSittingAction(sa) => {
                self.stage.behavior.request_sitting_action(sa);
            }
            StageCommand::RequestWakeStrollShowcase => {
                self.stage.behavior.request_wake_stroll_showcase();
            }
            StageCommand::TriggerCatStretchOnly => {
                self.stage.behavior.request_gesture(true);
            }
            command @ (StageCommand::RequestStretch
            | StageCommand::ConfirmUserStretched
            | StageCommand::RecordSedentaryStand) => {
                match self.health.record_sedentary_stand(&mut self.daily, Instant::now()) {
                    Ok(true) => {
                        self.notify_queue.clear_category(NotifyCategory::Sedentary);
                        self.sync_bubble_from_queue();
                        if self.daily_pet_actions() {
                            self.execute_command(now, StageCommand::TriggerCatStretchOnly);
                        }
                        if matches!(command, StageCommand::ConfirmUserStretched) {
                            self.say_bubble(
                                format!("已记录活动伸展（今日 {} 次）", self.daily.stretch_breaks),
                                "", None, None, 4.0,
                            );
                        }
                        self.egui_ctx.request_repaint();
                    }
                    Ok(false) => {}
                    Err(error) => self.say_bubble("起身记录保存失败", error, None, None, 4.0),
                }
            }
            StageCommand::UndoSedentaryStand => {
                match self.health.undo_sedentary_stand(
                    &mut self.daily, Instant::now(), now.timestamp(), self.settings.sedentary_enabled,
                ) {
                    Ok(true) => self.egui_ctx.request_repaint(),
                    Ok(false) => {}
                    Err(error) => self.say_bubble("撤销起身记录失败", error, None, None, 4.0),
                }
            }
            StageCommand::RequestGroom => {
                self.stage.behavior.request_gesture(false);
            }
            StageCommand::ResumeAutoSchedule => {
                self.settings.auto_schedule = true;
                self.save_settings_with_feedback();
                if self.daily_pet_actions() { self.stage.behavior.resume_auto(); }
            }
            StageCommand::StartFocus(mins) => {
                self.health.start_focus(mins);
                self.stage.behavior.focus_locked = true;
                if self.daily_pet_actions() {
                    self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), true);
                    let sleep_act = if self.settings.show_bed_when_sleeping {
                        Activity::BedSleep
                    } else {
                        Activity::GroundSleep
                    };
                    self.stage
                        .behavior
                        .request_for_secs(sleep_act, (mins as i64) * 60);
                }
                self.say_bubble(format!("开始专注 {mins} 分钟"), "", None, None, 4.0);
            }
            StageCommand::StartBreak(mins) => {
                let was_focusing = self.health.pomo.focus_session_active();
                self.health.start_break(mins);
                self.stage.behavior.focus_locked = false;
                if was_focusing {
                    self.stage.behavior.release_manual_hold();
                }
            }
            StageCommand::StopFocus => {
                let was_focusing = self.health.pomo.focus_session_active();
                self.health.stop_focus();
                self.stage.behavior.focus_locked = false;
                if was_focusing {
                    self.stage.behavior.release_manual_hold();
                }
            }
            StageCommand::ToggleFocusPause => {
                self.health.toggle_focus_pause();
                self.stage.behavior.focus_locked = self.health.pomo.focus_session_active();
            }
            StageCommand::SetFocusDuration { is_break, mins } => {
                let changed = if is_break {
                    let clamped = mins.clamp(1, 60);
                    if self.settings.focus_break_mins != clamped {
                        self.settings.focus_break_mins = clamped;
                        true
                    } else {
                        false
                    }
                } else {
                    let clamped = mins.clamp(5, 120);
                    if self.settings.focus_default_mins != clamped {
                        self.settings.focus_default_mins = clamped;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    self.save_settings_with_feedback();
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::OpenLocalPath(path) => {
                if let Some(target) = validate_local_directory_path(&path) {
                    let _ = crate::shell::resources::SHELL_OPEN.spawn(move || {
                        #[cfg(windows)]
                        unsafe {
                            use std::os::windows::ffi::OsStrExt;
                            use windows::core::{w, PCWSTR};
                            use windows::Win32::System::Com::{
                                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
                                COINIT_DISABLE_OLE1DDE,
                            };
                            use windows::Win32::UI::Shell::{
                                ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
                                SHELLEXECUTEINFOW,
                            };
                            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

                            let com = CoInitializeEx(
                                None,
                                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                            )
                            .is_ok();
                            let dir_w: Vec<u16> =
                                target.as_os_str().encode_wide().chain(Some(0)).collect();
                            let mut info = SHELLEXECUTEINFOW {
                                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                                fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
                                lpVerb: w!("explore"),
                                lpFile: PCWSTR(dir_w.as_ptr()),
                                nShow: SW_SHOWNORMAL.0,
                                ..Default::default()
                            };
                            let _ = ShellExecuteExW(&mut info);
                            if com {
                                CoUninitialize();
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = target;
                        }
                    });
                }
            }
            StageCommand::DrinkWater => {
                self.health.record_drink(&mut self.daily, now);
                let _ = acknowledge_reminder_kind(&mut self.daily, PersistedReminderKind::Water);
                self.notify_queue.clear_category(NotifyCategory::Hydration);
                if self.daily_pet_actions() {
                    self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), true);
                    if self.stage.behavior.can_request_prop(Activity::Drink) {
                        self.renderer.acknowledge_prop_action(Activity::Drink);
                        if !self.intercept_perch_command(&StageCommand::RequestActivity(Activity::Drink)) {
                            self.stage.trigger_drink();
                        }
                    }
                } else {
                    self.renderer.trigger_water_cup(5.0);
                }
                self.say_bubble(
                    format!(
                        "已喝水 {}/{} 杯",
                        self.daily.water_cups, self.settings.water_goal_cups
                    ),
                    "",
                    None,
                    None,
                    4.0,
                );
            }
            StageCommand::UndoDrinkWater => {
                if self.health.undo_drink(&mut self.daily, now) {
                    self.say_bubble("已撤销这次饮水记录", "", None, None, 2.8);
                }
            }
            StageCommand::SetWaterEnabled(enabled) => {
                if self.settings.water_enabled != enabled {
                    self.settings.water_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "water", enabled);
                    if !enabled {
                        self.health.water_elapsed_secs = 0.0;
                        self.notify_queue.clear_category(NotifyCategory::Hydration);
                        self.sync_bubble_from_queue();
                    }
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::SetSedentaryEnabled(enabled) => {
                if self.settings.sedentary_enabled != enabled {
                    self.settings.sedentary_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "sedentary", enabled);
                    if !enabled {
                        self.health.reset_sedentary_timer();
                        self.notify_queue.clear_category(NotifyCategory::Sedentary);
                        self.sync_bubble_from_queue();
                    }
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::SetWeatherEnabled(enabled) => {
                if self.settings.weather_enabled != enabled {
                    self.settings.weather_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "weather", enabled);
                    self.weather_svc.sync_config_with_positions(
                        self.settings.weather_enabled,
                        &self.settings.office_city,
                        self.settings.office_position.clone(),
                        &self.settings.home_city,
                        self.settings.home_position.clone(),
                    );
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::SetCalendarEnabled(enabled) => {
                if self.settings.calendar_enabled != enabled {
                    self.settings.calendar_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "calendar", enabled);
                    self.sync_lyrics_and_calendar_configs_if_changed();
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::SetSafeClipboardEnabled(enabled) => {
                if self.settings.safe_clipboard_enabled != enabled {
                    self.settings.safe_clipboard_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "clipboard", enabled);
                    self.clip_svc.set_enabled(enabled);
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::MarkCareDone(id) => {
                let today_str = now.format("%Y-%m-%d").to_string();
                let mut done_title = None;
                for t in &mut self.settings.care_tasks {
                    if t.id == id {
                        t.mark_done(&today_str);
                        done_title = Some(t.title.clone());
                    }
                }
                let _ = acknowledge_reminder_id(&mut self.daily, &format!("care-due-{id}"));
                self.save_settings_with_feedback();
                if let Some(title) = done_title {
                    self.say_bubble(format!("已完成「{title}」"), "", None, None, 4.5);
                }
            }
            StageCommand::CompleteTodo(id) => {
                let today_str = now.format("%Y-%m-%d").to_string();
                let done_title = self.daily.complete_todo_by_id(&id, &today_str);
                let rem_id = todo_reminder_id(&id);
                let _ = acknowledge_reminder_id(&mut self.daily, &rem_id);
                self.renderer.paw_panel.forget_retained_notice(&rem_id);
                self.reviewed_reminder.take_if(|(rk, _)| rk == &rem_id);
                self.notify_queue.clear_key(&rem_id);
                self.sync_bubble_from_queue();
                if let Some(t) = done_title {
                    self.say_bubble(format!("已完成「{t}」"), "", None, None, 4.0);
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::ResetFoodBag => {
                self.settings.food.opened_date = now.format("%Y-%m-%d").to_string();
                let _ = acknowledge_reminder_id(&mut self.daily, "care-due-food");
                self.save_settings_with_feedback();
                self.say_bubble("已记录新粮开袋", "", None, None, 4.5);
            }
            StageCommand::ToggleCompactMode => {
                self.settings.edge_dock = None;
                self.stage.behavior.set_edge_peek(false);
                self.settings.compact_mode = !self.settings.compact_mode;
                self.save_settings_with_feedback();
                self.active_drawer = None;
            }
            StageCommand::SetPetDisplayMode(mode) => {
                self.set_pet_display_mode(now, mode);
            }
            StageCommand::SetStageScalePercent(percent) => {
                self.zoom_pet(percent, egui::Vec2::ZERO);
            }
            StageCommand::ZoomPetAtPointer { percent, offset_from_anchor } => {
                self.zoom_pet(percent, offset_from_anchor);
            }
            StageCommand::SetEdgeDock(target) => {
                if let Some(edge) = target {
                    if edge != self.settings.last_edge_dock {
                        self.settings.edge_dock_anchor_px = None;
                    }
                    self.settings.last_edge_dock = edge;
                    if self.settings.edge_dock_anchor_px.is_none() {
                        self.want_quick_dock_anchor = true;
                    }
                }
                self.settings.edge_dock = target;
                self.stage.behavior.set_edge_peek(target.is_some());
                self.active_drawer = None;
                self.save_settings_with_feedback();
            }
            StageCommand::ToggleEdgeDock => {
                let next = if self.settings.edge_dock.is_some() {
                    None
                } else {
                    Some(self.settings.last_edge_dock)
                };
                self.execute_command(now, StageCommand::SetEdgeDock(next));
            }
            StageCommand::OpenSettings(tab) => {
                self.open_settings(tab);
            }
            StageCommand::OpenSettingsSection(section) => {
                self.prepare_settings_window();
                self.settings_ui.request_open_section(section);
            }
            StageCommand::OpenPluginSettings(plugin_id) => {
                self.prepare_settings_window();
                if plugin_id == "ai-sessions" {
                    self.settings_ui
                        .request_open_section(crate::ui::settings_view::SettingsSection::AiQuota);
                } else {
                    self.settings_ui.request_open_plugin(plugin_id);
                }
            }
            StageCommand::OpenMessenger(target_opt) => {
                if self.flash_svc.dismiss_preview(target_opt) {
                    self.messenger_preview_banner = None;
                    return;
                }
                if target_opt.is_none() && self.flash_svc.unreads().is_empty() {
                    self.say_bubble(
                        "已演练微信唤起流程",
                        "真实收到未读消息时点击即可直达聊天窗口",
                        None,
                        None,
                        5.0,
                    );
                } else {
                    let ctx_wake = self.egui_ctx.clone();
                    let allow_tray = self.settings.wechat_tray_open;
                    let wechat_hk = self
                        .settings
                        .wechat_shortcut_enabled
                        .then_some(self.settings.wechat_shortcut.as_str())
                        .filter(|s| !s.trim().is_empty());
                    if let Err(msg) = self.flash_svc.request_open_with_hotkey(
                        target_opt,
                        allow_tray,
                        wechat_hk,
                        move || ctx_wake.request_repaint(),
                    ) {
                        let body = if self.flash_svc.unreads().is_empty() {
                            ""
                        } else {
                            "未读提醒已保留"
                        };
                        let mut item = NotifyItem::simple(
                            "messenger-open-error",
                            NotifyCategory::System,
                            NotifyPriority::Urgent,
                            msg,
                            body,
                            5.5,
                        );
                        item.can_snooze = false;
                        self.push_notify_item(item);
                    }
                }
            }
            StageCommand::IgnoreMessenger(target_opt) => {
                let effective_target =
                    target_opt.or_else(|| self.flash_svc.presented_unreads().last().copied());
                let _ = self.flash_svc.ignore_unread(target_opt);
                if target_opt.is_none() && self.flash_svc.unreads().is_empty() {
                    let _ = self.flash_svc.dismiss_preview(effective_target);
                }
                let clear_preview = match (self.messenger_preview_banner, target_opt) {
                    (Some(_), None) => true,
                    (Some((_, _, banner_unread)), Some(target)) => {
                        banner_unread == target || banner_unread.client == target.client
                    }
                    (None, _) => false,
                };
                if clear_preview || self.flash_svc.presented_unreads().is_empty() {
                    self.messenger_preview_banner = None;
                }
                match effective_target {
                    Some(u) => {
                        let key = format!("messenger-alert-{:?}-{}", u.client, u.pid);
                        self.notify_queue.clear_key(&key);
                        self.renderer.paw_panel.forget_retained_notice(&key);
                        self.reviewed_reminder.take_if(|(rk, _)| rk == &key);
                        if self.flash_svc.presented_unreads().is_empty() {
                            self.notify_queue.clear_category(NotifyCategory::Messenger);
                        } else if let Some(active_key) = self
                            .notify_queue
                            .active()
                            .filter(|a| a.item.category == NotifyCategory::Messenger)
                            .filter(|a| match &a.item.action {
                                NotifyAction::OpenMessenger {
                                    client_tag, pid, ..
                                } => {
                                    client_tag == &format!("{:?}", u.client)
                                        && (*pid == u.pid || u.pid == 0)
                                }
                                _ => false,
                            })
                            .map(|a| a.item.dedup_key.clone())
                        {
                            self.notify_queue.clear_key(&active_key);
                            self.renderer.paw_panel.forget_retained_notice(&active_key);
                        }
                    }
                    None => {
                        self.notify_queue.clear_category(NotifyCategory::Messenger);
                        self.reviewed_reminder.take_if(|(_, b)| b.is_messenger_alert);
                    }
                }
                self.sync_bubble_from_queue();
                self.egui_ctx.request_repaint();
            }
            StageCommand::PickShelfFiles => {
                let ctx_wake = self.egui_ctx.clone();
                let _ = self
                    .file_picker
                    .request_pick(move || ctx_wake.request_repaint());
            }
            StageCommand::MediaControl(cmd) => {
                self.media_svc.control(cmd);
            }
            StageCommand::RefreshWeather => {
                self.weather_svc.sync_config_with_positions(
                    self.settings.weather_enabled,
                    &self.settings.office_city,
                    self.settings.office_position.clone(),
                    &self.settings.home_city,
                    self.settings.home_position.clone(),
                );
                self.weather_svc.refresh_now();
            }
            StageCommand::CopyOtp(code) => {
                let _ = copy_sensitive_otp(&code);
                self.mail_svc.mark_copied(&code);
                self.say_bubble("验证码已复制", "", None, None, 3.5);
            }
            StageCommand::GenerateShareCard => {
                if self.share_card_rx.is_some() {
                    self.say_bubble("正在绘制陪班手账卡…", "", None, None, 3.0);
                } else {
                    let ctx_wake = self.egui_ctx.clone();
                    match spawn_share_card_job(
                        self.settings.clone(),
                        self.daily.clone(),
                        Some(self.active_assets.clone()),
                        self.stage.current_pixels.to_vec(),
                        move || ctx_wake.request_repaint(),
                    ) {
                        Some(rx) => {
                            self.share_card_rx = Some(rx);
                            self.say_bubble("正在生成陪班手账卡…", "", None, None, 3.5);
                        }
                        None => {
                            self.say_bubble("正在绘制陪班手账卡…", "", None, None, 3.0);
                        }
                    }
                }
            }
            StageCommand::SwitchPetPack(dir) => {
                self.petpack_loader.request(dir, &self.egui_ctx);
                self.settings_ui.petpack_loading = true;
                self.settings_ui.petpack_notice = "正在读取角色包…".into();
            }
            StageCommand::TestMailConnection(pwd) => {
                self.mail_svc
                    .test_connection(self.settings.mail_otp.clone(), pwd);
            }
            StageCommand::PollMailNow => {
                self.mail_svc.poll_now();
            }
            StageCommand::NotifyCopied(msg) => {
                self.say_bubble(msg, "", None, None, 2.8);
            }
            StageCommand::RestoreClipboardImage { image, paste } => {
                if self.clipboard_image_rx.is_none() {
                    let ctx = self.egui_ctx.clone();
                    let target = paste.then(last_external_foreground_hwnd);
                    self.clipboard_image_rx = self.clip_svc.restore_image(image, target, move || ctx.request_repaint());
                    if self.clipboard_image_rx.is_none() {
                        self.say_bubble("图片复制失败，请重试", "", None, None, 2.6);
                    }
                }
            }
            StageCommand::PasteBackClipboard(txt) => {
                let target_hwnd = last_external_foreground_hwnd();
                let pasted = paste_back_to_window(target_hwnd, &txt);
                self.say_bubble(
                    if pasted {
                        "已贴回原窗口~"
                    } else {
                        "已复制剪贴板内容~"
                    },
                    "",
                    None,
                    None,
                    2.6,
                );
            }
            StageCommand::TogglePawPanel => {
                self.active_drawer = None;
                let enabled = self.settings.effective_paw_enabled_tabs();
                let default_tab = if enabled.contains(&self.settings.paw_default_tab) {
                    self.settings.paw_default_tab
                } else {
                    enabled[0]
                };
                self.renderer.paw_panel.toggle(default_tab);
            }
            StageCommand::TogglePureCapsuleMode => {
                self.active_drawer = None;
                if !self.pure_capsule_mode {
                    let prev_mode = if self.user_hidden {
                        crate::config::PetDisplayMode::Hidden
                    } else {
                        self.settings.pet_display_mode()
                    };
                    self.pure_mode_prev_pet_mode = Some(prev_mode);
                    self.pure_capsule_mode = true;
                    self.renderer.paw_panel.pure_capsule_mode = true;
                    self.renderer.paw_panel.collapse_for_pure_mode();
                    self.user_hidden = true;
                } else {
                    self.pure_capsule_mode = false;
                    self.renderer.paw_panel.pure_capsule_mode = false;
                    self.renderer.paw_panel.collapse_for_pure_mode();
                    let prev_mode = self
                        .pure_mode_prev_pet_mode
                        .take()
                        .unwrap_or(crate::config::PetDisplayMode::Daily);
                    if prev_mode != crate::config::PetDisplayMode::Hidden {
                        self.user_hidden = false;
                    }
                }
            }
            StageCommand::OpenPawPanel(tab) => {
                self.active_drawer = None;
                let enabled = self.settings.effective_paw_enabled_tabs();
                let default_tab = if enabled.contains(&self.settings.paw_default_tab) {
                    self.settings.paw_default_tab
                } else {
                    enabled[0]
                };
                self.renderer.paw_panel.open_with_tab(tab, default_tab);
            }
            StageCommand::ClosePawPanel => {
                self.renderer.paw_panel.close();
            }
            StageCommand::SetPawTab(tab) => {
                self.renderer.paw_panel.remember_active_tab(tab);
            }
            StageCommand::SetPawEnabledTab { tab, enabled } => {
                if enabled {
                    if !self.settings.paw_enabled_tabs.contains(&tab) {
                        self.settings.paw_enabled_tabs.push(tab);
                    }
                } else if self.settings.paw_enabled_tabs.len() > 1 {
                    self.settings.paw_enabled_tabs.retain(|t| *t != tab);
                }
                self.settings.sanitize();
                let eff = self.settings.effective_paw_enabled_tabs();
                if !eff.contains(&self.renderer.paw_panel.active_tab) {
                    self.renderer.paw_panel.active_tab = self.settings.paw_default_tab;
                }
                self.save_settings_with_feedback();
            }
            StageCommand::ApplyPawTabPreset(tabs) => {
                self.settings.paw_enabled_tabs = tabs;
                self.settings.sanitize();
                let eff = self.settings.effective_paw_enabled_tabs();
                if !eff.contains(&self.renderer.paw_panel.active_tab) {
                    self.renderer.paw_panel.active_tab = self.settings.paw_default_tab;
                }
                self.save_settings_with_feedback();
            }
            StageCommand::SetPawTopPosition { top_x, monitor } => {
                self.settings.paw_top_x = if top_x.is_finite() {
                    top_x.clamp(0.03, 0.97)
                } else {
                    0.5
                };
                if monitor.is_some() {
                    self.settings.paw_top_monitor = monitor;
                }
                self.queue_settings_save();
            }
            StageCommand::SetLyricsOffsetMs(ms) => {
                let range = Settings::LYRICS_OFFSET_MS_RANGE;
                let ms = ms.clamp(*range.start(), *range.end());
                if self.settings.lyrics_offset_ms != ms {
                    self.settings.lyrics_offset_ms = ms;
                    self.sync_lyrics_and_calendar_configs_if_changed();
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::RetryLyricsLookup => {
                self.lyrics_svc.retry_current();
            }
            StageCommand::EnableOnlineLyricsAndRetry => {
                self.settings.lyrics_enabled = true;
                self.settings.lyrics_network_enabled = true;
                plugins::sync_builtin_disabled_entry(&mut self.settings, "music", true);
                self.sync_lyrics_and_calendar_configs_if_changed();
                self.save_settings_with_feedback();
                self.lyrics_svc.retry_current();
            }
            StageCommand::RefreshCalendar => {
                self.calendar_svc.refresh_now();
            }
            StageCommand::UpsertLocalCalendarEvent {
                uid,
                title,
                start_unix,
                end_unix,
                all_day,
                location,
                reminder_mins,
            } => {
                if !self.settings.calendar_enabled {
                    self.settings.calendar_enabled = true;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "calendar", true);
                    self.sync_lyrics_and_calendar_configs_if_changed();
                    self.save_settings_with_feedback();
                }
                match self.calendar_svc.upsert_local_event(
                    uid,
                    title,
                    start_unix,
                    end_unix,
                    all_day,
                    location,
                    reminder_mins,
                ) {
                    Ok(_) => {
                        self.egui_ctx.request_repaint();
                    }
                    Err(err) => {
                        self.say_bubble("保存日程失败", err, None, None, 3.5);
                    }
                }
            }
            StageCommand::RemoveLocalCalendarEvent(uid) => {
                match self.calendar_svc.remove_local_event(&uid) {
                    Ok(()) => {
                        let prefix = format!("cal:{uid}|");
                        if let Some(active_key) = self
                            .notify_queue
                            .active()
                            .map(|a| a.item.dedup_key.clone())
                            .filter(|k| k.starts_with(&prefix))
                        {
                            self.notify_queue.clear_key(&active_key);
                            self.sync_bubble_from_queue();
                        }
                        self.egui_ctx.request_repaint();
                    }
                    Err(err) => {
                        self.say_bubble("删除日程失败", err, None, None, 3.5);
                    }
                }
            }
            StageCommand::RefreshAiQuota => {
                if !self.ai_quota_svc.refresh_now() {
                    self.say_bubble("刚刚刷新过额度啦，请稍候片刻~", "", None, None, 2.6);
                }
            }
            StageCommand::DiscoverAiQuotaAccounts => {
                let discovered = discover_local_accounts(&self.settings.ai_quota.accounts);
                if discovered.is_empty() {
                    self.settings_ui
                        .request_open_section(crate::ui::settings_view::SettingsSection::AiQuota);
                    self.say_bubble(
                        "暂未发现本机 CLI 凭据",
                        "已打开 AI 设置，可手动接入 API",
                        None,
                        None,
                        4.0,
                    );
                } else {
                    let names: Vec<String> = discovered.iter().map(|a| a.alias.clone()).collect();
                    if self.settings.ai_quota.selected_account_id.is_empty() {
                        if let Some(first) = discovered.first() {
                            self.settings.ai_quota.selected_account_id = first.id.clone();
                        }
                    }
                    self.settings.ai_quota.accounts.extend(discovered);
                    if !self.settings.paw_enabled_tabs.contains(&crate::config::PawTab::AiQuota) {
                        self.settings.paw_enabled_tabs.push(crate::config::PawTab::AiQuota);
                        self.settings.sanitize();
                    }
                    self.ai_quota_svc.sync_config(self.settings.ai_quota.clone());
                    self.save_settings_with_feedback();
                    self.say_bubble(
                        format!("已连接 {}", names.join("、")),
                        "正在后台同步最新 AI 额度",
                        None,
                        None,
                        3.8,
                    );
                }
            }
            StageCommand::SelectAiQuotaAccount(account_id) => {
                if self.settings.ai_quota.selected_account_id != account_id {
                    self.settings.ai_quota.selected_account_id = account_id;
                    self.queue_settings_save();
                }
            }
            StageCommand::SelectAiQuotaWindow {
                account_id,
                window_label,
            } => {
                if let Some(acc) = self
                    .settings
                    .ai_quota
                    .accounts
                    .iter_mut()
                    .find(|a| a.id == account_id)
                {
                    if acc.selected_window_label != window_label {
                        acc.selected_window_label = window_label;
                        self.warned_low_ai_accounts.remove(&account_id);
                        self.queue_settings_save();
                    }
                }
            }
            StageCommand::ToggleAiQuotaDisplayMode => {
                self.settings.ai_quota.display_mode = match self.settings.ai_quota.display_mode {
                    AiDisplayMode::Remaining => AiDisplayMode::Used,
                    AiDisplayMode::Used => AiDisplayMode::Remaining,
                };
                self.queue_settings_save();
            }
            StageCommand::SeedAiQuotaVerified(acc, snap) => {
                self.ai_quota_svc.seed_verified_snapshot(&acc, snap);
                self.renderer
                    .paw_panel
                    .set_ai_quota_snapshot(self.ai_quota_svc.snapshot());
            }
            StageCommand::ReviewPetReminder(item) => {
                use crate::ui::paw_panel::PawBagAction;
                let key = item.reminder_id.unwrap_or(item.key);
                let action = match item.action {
                    PawBagAction::DrinkWater => Some(BubbleAction::DrinkWater),
                    PawBagAction::DoStretch => Some(BubbleAction::DoStretch),
                    PawBagAction::MarkCareDone(id) => Some(BubbleAction::MarkCareTask(id)),
                    PawBagAction::CompleteTodo(id) => Some(BubbleAction::CompleteTodo(id)),
                    PawBagAction::OpenTab(crate::config::PawTab::Calendar) => Some(BubbleAction::OpenCalendar(
                        if item.icon == crate::ui::theme::PawBagIcon::TencentMeeting {
                            crate::assist::calendar::MeetingProvider::TencentMeeting
                        } else {
                            crate::assist::calendar::MeetingProvider::General
                        },
                    )),
                    PawBagAction::OpenTab(tab) => {
                        self.execute_command(now, StageCommand::OpenPawPanel(Some(tab)));
                        return;
                    }
                    PawBagAction::CopyOtp(code) => Some(BubbleAction::CopyOtp(code)),
                    PawBagAction::OpenLocalPath(path) => Some(BubbleAction::OpenLocalPath(path)),
                    PawBagAction::OpenMessenger(target) => Some(BubbleAction::OpenMessenger(target)),
                    PawBagAction::PluginAction {
                        plugin_id,
                        action_id,
                        payload,
                    } => Some(BubbleAction::PluginAction {
                        plugin_id,
                        action_id,
                        payload,
                    }),
                    PawBagAction::OpenAiSession {
                        provider,
                        thread_id,
                    } => Some(BubbleAction::OpenAiSession {
                        provider,
                        thread_id,
                    }),
                    PawBagAction::DismissOnly => None,
                };
                self.reviewed_reminder = Some((key, SpeechBubble {
                    title: item.title,
                    body: item.summary,
                    action_label: Some(item.action_label),
                    action,
                    remaining_secs: 15.0,
                    is_messenger_alert: false,
                }));
            }
            StageCommand::ResolveReminder { key, action } => {
                let active = self.notify_queue.active()
                    .is_some_and(|entry| entry.item.dedup_key == key);
                let persisted = crate::care::reminders::active_valid_reminders(&self.daily, now.timestamp())
                    .iter().any(|reminder| reminder.id == key);
                let calendar = key.starts_with("cal:");
                if !active && !persisted && !calendar {
                    return;
                }
                self.reviewed_reminder.take_if(|(review_key, _)| review_key.as_str() == key);
                if matches!(*action, StageCommand::SnoozeActiveBubble) {
                    if active && self.projected_queue_key.as_deref() == Some(key.as_str()) {
                        self.execute_command(now, *action);
                    } else if persisted {
                        self.execute_command(now, StageCommand::SnoozeReminder { id: key, secs: DEFAULT_SNOOZE_SECS });
                    }
                    return;
                }
                if calendar && !self.renderer.paw_panel.acknowledge_calendar(&key) {
                    return;
                }
                if matches!(*action, StageCommand::DismissActiveReminder) {
                    self.execute_command(now, StageCommand::DismissReminder { id: key });
                    return;
                }
                if active {
                    self.notify_queue.clear_key(&key);
                    self.sync_bubble_from_queue();
                }
                self.execute_command(now, *action);
            }
            StageCommand::SnoozeActiveBubble => {
                if let Some(key) = &self.projected_queue_key {
                    self.renderer.paw_panel.forget_retained_notice(key);
                }
                if let Some(active) = self.notify_queue.active().filter(|active| {
                    active.item.category == NotifyCategory::CalendarMeeting
                        && active.item.can_snooze
                }) {
                    self.renderer.paw_panel.snooze_calendar(
                        &active.item.dedup_key, now.timestamp() + DEFAULT_SNOOZE_SECS,
                    );
                }
                let saved = self.projected_queue_key.as_deref().filter(|k| {
                    snooze_reminder(&mut self.daily, k, now.timestamp(), DEFAULT_SNOOZE_SECS)
                });
                if let Some(key) = saved {
                    self.notify_queue.clear_key(key);
                } else if !self.notify_queue.snooze_active(DEFAULT_SNOOZE_SECS as f64) {
                    self.bubble = None;
                }
                self.sync_bubble_from_queue();
            }
            StageCommand::DismissActiveReminder => {
                if let Some(k) = self.projected_queue_key.as_deref() {
                    self.renderer.paw_panel.forget_retained_notice(k);
                    let _ = dismiss_reminder_id(&mut self.daily, k);
                }
                self.bubble = None;
                self.notify_queue.dismiss_active();
                self.sync_bubble_from_queue();
            }
            StageCommand::SnoozeReminder { id, secs } => {
                let pending = crate::care::reminders::active_valid_reminders(&self.daily, now.timestamp())
                    .iter().any(|reminder| reminder.id == id);
                if pending && snooze_reminder(&mut self.daily, &id, now.timestamp(), secs) {
                    self.reviewed_reminder.take_if(|(review_key, _)| review_key.as_str() == id);
                    self.notify_queue.clear_key(&id);
                    self.sync_bubble_from_queue();
                }
            }
            StageCommand::AcknowledgeReminder { id }
            | StageCommand::DismissReminder { id } => {
                self.renderer.paw_panel.forget_retained_notice(&id);
                self.reviewed_reminder.take_if(|(review_key, _)| review_key.as_str() == id);
                let _ = dismiss_reminder_id(&mut self.daily, &id);
                self.notify_queue.clear_key(&id);
                self.sync_bubble_from_queue();
            }
            StageCommand::ReturnPawToCat => {
                self.paw_gesture = PawGestureState::Idle;
                self.aim_overlay_stage.detach();
                self.taskbar_expanded_capsule_w = None;
                self.settings.paw_anchor_mode = PawAnchorMode::BesideCat;
                self.renderer.paw_panel.show_context_menu = false;
                self.save_settings_with_feedback();
            }
            StageCommand::SnapPawToTop => {
                self.paw_gesture = PawGestureState::Idle;
                self.aim_overlay_stage.detach();
                self.taskbar_expanded_capsule_w = None;
                self.settings.paw_anchor_mode = PawAnchorMode::TopFixed;
                self.renderer.paw_panel.show_context_menu = false;
                self.save_settings_with_feedback();
            }
            StageCommand::SnapPawToTaskbar => {
                self.paw_gesture = PawGestureState::Idle;
                self.aim_overlay_stage.detach();
                self.cached_taskbar_geom = None;
                self.taskbar_expanded_capsule_w = None;
                self.settings.paw_taskbar_prefer_alt = false;
                self.settings.paw_anchor_mode = PawAnchorMode::Taskbar;
                self.renderer.paw_panel.show_context_menu = false;
                self.save_settings_with_feedback();
            }
            StageCommand::RegenerateNoticeApiToken => {
                match self.notice_server.regenerate_token() {
                    Ok(_) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble("已重置 Notice API 令牌", "请更新外部脚本中的 token", None, None, 4.0);
                    }
                    Err(err) => {
                        self.say_bubble("重置令牌失败", err, None, None, 4.5);
                    }
                }
            }
            StageCommand::ExportConfigBackup => {
                if self.config_export_rx.is_none() {
                    let ctx_wake = self.egui_ctx.clone();
                    let default_name = format!("pawkit-config-{}.json", now.format("%Y-%m-%d"));
                    self.config_export_rx = crate::assist::spawn_save_single_file(
                        "导出小兜配置",
                        default_name,
                        "json",
                        "小兜配置文件 (*.json)",
                        "*.json",
                        move || ctx_wake.request_repaint(),
                    );
                }
            }
            StageCommand::ImportConfigBackup => {
                if self.config_import_rx.is_none() {
                    let ctx_wake = self.egui_ctx.clone();
                    self.config_import_rx = crate::assist::spawn_pick_single_file(
                        "导入小兜配置",
                        "小兜配置文件 (*.json)",
                        "*.json",
                        move || ctx_wake.request_repaint(),
                    );
                }
            }
            StageCommand::TriggerPreview(showcase) => {
                self.user_hidden = false;
                self.active_drawer = None;
                let animate_pet = self.daily_pet_actions();
                match showcase {
                    PreviewShowcase::Messenger => {
                        self.flash_svc.preview();
                        let preview_unread = self
                            .flash_svc
                            .presented_unreads()
                            .last()
                            .copied()
                            .unwrap_or_else(|| {
                                UnreadItem::unidentified(crate::assist::MessengerClient::WeChat)
                            });
                        let now_inst = Instant::now();
                        self.messenger_preview_banner = Some((
                            now_inst,
                            now_inst + Duration::from_secs_f32(5.5),
                            preview_unread,
                        ));
                    }
                    PreviewShowcase::Hydration => {
                        self.renderer.trigger_water_cup(35.0);
                        self.nudge_sit_up_alert(75);
                        let ml_today = self.daily.water_cups * self.settings.water_cup_ml;
                        self.set_preview_bubble(
                            format!(
                                "该喝水啦 ({}/{})",
                                self.daily.water_cups, self.settings.water_goal_cups
                            ),
                            format!("今日已喝 {ml_today} ml · 喝口温水"),
                            Some("喝了一杯"),
                            Some(BubbleAction::DrinkWater),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::Sedentary => {
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        let mins = self.settings.sedentary_mins;
                        self.set_preview_bubble(
                            format!("连续办公 {mins} 分钟啦"),
                            format!("舒展一下肩颈 · 今日已活动 {} 次", self.daily.stretch_breaks),
                            Some("我已活动"),
                            Some(BubbleAction::DoStretch),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::FocusFinished => {
                        let mins = self.settings.focus_default_mins;
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        self.set_preview_bubble(
                            format!("专注 {mins} 分钟完成"),
                            format!(
                                "今日累计 {} 分钟 · 歇一歇眼睛",
                                self.daily.focus_minutes
                            ),
                            None,
                            None,
                            16.0,
                            false,
                        );
                    }
                    PreviewShowcase::MailOtp => {
                        self.nudge_sit_up_alert(75);
                        self.set_preview_bubble(
                            "叼来验证码 842916",
                            "60 秒后自动打码",
                            Some("复制验证码"),
                            Some(BubbleAction::CopyOtp("842916".to_string())),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::LowBattery => {
                        let bt = self.bt_svc.snapshot();
                        let dev_name = bt
                            .first()
                            .map(|d| d.name.as_str())
                            .unwrap_or("无线降噪耳机");
                        let pct = bt.first().and_then(|d| d.battery).unwrap_or(18).min(20);
                        self.set_preview_bubble(
                            format!("「{dev_name}」电量仅剩 {pct}%"),
                            "外设电量偏低，记得充电",
                            None,
                            None,
                            16.0,
                            false,
                        );
                    }
                    PreviewShowcase::CareDue => {
                        let sample_title = self
                            .settings
                            .care_tasks
                            .iter()
                            .find(|t| t.enabled)
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| "定期驱虫护理".to_string());
                        self.set_preview_bubble(
                            format!("「{sample_title}」今天到期"),
                            "完成后可一键打卡复位",
                            Some("查看护理"),
                            Some(BubbleAction::OpenDrawer(ActiveDrawer::Bowl)),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::WeatherAlert => {
                        self.set_preview_bubble(
                            "家里稍后有雷阵雨",
                            "留意关窗与室内温度",
                            None,
                            None,
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::OffWork => {
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        self.set_preview_bubble(
                            "到点下班啦~",
                            "今天辛苦啦，准备收工吧",
                            None,
                            None,
                            18.0,
                            false,
                        );
                    }
                }
            }
            StageCommand::SetPluginEnabled { plugin_id, enabled } => {
                plugins::apply_builtin_plugin_toggle(&mut self.settings, &plugin_id, enabled);
                self.plugin_registry.set_enabled(&plugin_id, enabled);
                self.sync_builtin_service_for_plugin(&plugin_id);
                let ctx = self.egui_ctx.clone();
                self.sync_plugins_and_themes_if_changed(&ctx);
                self.push_plugin_and_theme_snapshots();
                self.queue_settings_save();
                self.egui_ctx.request_repaint();
            }
            StageCommand::ReloadPlugins => {
                if let Some(host) = &self.external_plugins {
                    host.reload();
                }
                let ctx = self.egui_ctx.clone();
                self.sync_plugins_and_themes_if_changed(&ctx);
                self.push_plugin_and_theme_snapshots();
                self.egui_ctx.request_repaint();
            }
            StageCommand::OpenPluginPanel(plugin_id) => {
                if let Some(tab) = plugins::builtin_plugin_paw_tab(&plugin_id) {
                    self.execute_command(now, StageCommand::OpenPawPanel(Some(tab)));
                } else {
                    self.active_drawer = None;
                    self.renderer.paw_panel.open_plugin_panel(plugin_id);
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::InvokePluginAction {
                plugin_id,
                action_id,
                payload,
            } => {
                if let Some(output) = self.plugin_registry.dispatch_action(
                    &plugin_id,
                    &action_id,
                    payload.as_deref(),
                ) {
                    self.apply_plugin_tick_output(&plugin_id, output);
                    self.push_plugin_and_theme_snapshots();
                    self.egui_ctx.request_repaint();
                } else if let Some(host) = &self.external_plugins {
                    host.dispatch_action(plugin_id, action_id, payload);
                }
            }
            StageCommand::SelectThemePack(pack_id) => {
                let normalized = pack_id
                    .map(|id| id.trim().to_string())
                    .filter(|id| !id.is_empty());
                if self.settings.custom_theme_pack_id != normalized
                    || self.last_theme_pack_id != normalized
                {
                    self.settings.custom_theme_pack_id = normalized;
                    let ctx = self.egui_ctx.clone();
                    self.apply_active_theme_pack(&ctx);
                    self.queue_settings_save();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::ReloadThemePacks => {
                self.theme_packs.reload();
                let ctx = self.egui_ctx.clone();
                self.apply_active_theme_pack(&ctx);
                self.settings_ui.theme_packs = self.theme_packs.packs().to_vec();
                self.settings_ui.theme_load_errors = self.theme_packs.load_errors().to_vec();
                self.egui_ctx.request_repaint();
            }
            StageCommand::ExportSampleThemePack => {
                match pawkit_ext::ThemePackRegistry::export_sample_theme(&pawkit_core::themes_dir())
                {
                    Ok(path) => {
                        self.theme_packs.reload();
                        let ctx = self.egui_ctx.clone();
                        self.apply_active_theme_pack(&ctx);
                        self.settings_ui.theme_packs = self.theme_packs.packs().to_vec();
                        self.settings_ui.theme_load_errors = self.theme_packs.load_errors().to_vec();
                        self.say_bubble(
                            "已导出示例主题包",
                            path.display().to_string(),
                            None,
                            None,
                            5.0,
                        );
                        self.egui_ctx.request_repaint();
                    }
                    Err(err) => {
                        self.say_bubble("导出示例主题包失败", err, None, None, 5.5);
                    }
                }
            }
            StageCommand::ToggleWirelessPin(id) => {
                let id = id.trim().to_string();
                if !id.is_empty() {
                    if let Some(pos) = self
                        .settings
                        .capsule_wireless_pinned
                        .iter()
                        .position(|existing| existing == &id)
                    {
                        self.settings.capsule_wireless_pinned.remove(pos);
                    } else {
                        self.settings.capsule_wireless_pinned.push(id);
                        while self.settings.capsule_wireless_pinned.len() > 2 {
                            self.settings.capsule_wireless_pinned.remove(0);
                        }
                    }
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::SetStockWatchEnabled(enabled) => {
                self.settings.stock_watch.enabled = enabled;
                plugins::sync_builtin_disabled_entry(&mut self.settings, "stock-watch", enabled);
                if enabled {
                    if !self.settings.paw_enabled_tabs.contains(&crate::config::PawTab::Stock) {
                        self.settings.paw_enabled_tabs.push(crate::config::PawTab::Stock);
                    }
                } else if self.settings.paw_enabled_tabs.len() > 1 {
                    self.settings
                        .paw_enabled_tabs
                        .retain(|t| *t != crate::config::PawTab::Stock);
                }
                self.settings.sanitize();
                let eff = self.settings.effective_paw_enabled_tabs();
                if !eff.contains(&self.renderer.paw_panel.active_tab) {
                    self.renderer.paw_panel.active_tab = self.settings.paw_default_tab;
                }
                self.stock_svc
                    .update_config(self.settings.stock_watch.clone());
                self.save_settings_with_feedback();
                self.egui_ctx.request_repaint();
            }
            StageCommand::RefreshStockWatch => {
                self.stock_svc.request_refresh();
            }
            StageCommand::RequestStockKline(id) => {
                let gen = self.stock_svc.request_kline(id);
                self.renderer.paw_panel.stock_state.active_kline_gen = gen;
            }
            StageCommand::RequestStockKlinePeriod(id, period) => {
                let gen = self.stock_svc.request_kline_period(id, period);
                self.renderer.paw_panel.stock_state.active_kline_gen = gen;
            }
            StageCommand::RequestStockIntraday(id) => {
                let gen = self.stock_svc.request_intraday(id);
                self.renderer.paw_panel.stock_state.active_kline_gen = gen;
            }
            StageCommand::SearchStockSecurities(query) => {
                self.stock_svc.request_search(query);
            }
            StageCommand::AddStockWatchlist(ids) => {
                let mut changed = false;
                for id in ids {
                    changed |= self.settings.stock_watch.add_security(id);
                }
                if changed {
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::RemoveStockWatchlist(id) => {
                let was_pinned = self.settings.stock_watch.pinned.as_ref() == Some(&id);
                let removed = self.settings.stock_watch.remove_security(&id);
                if self.settings.stock_watch.pinned.is_none() && was_pinned {
                    self.settings.capsule_show_stock = false;
                }
                if removed || was_pinned {
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::UpsertStockHolding(holding) => {
                if self.settings.stock_watch.upsert_holding(holding) {
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::RemoveStockHolding(id) => {
                if self.settings.stock_watch.remove_holding(&id) {
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::MoveStockWatchlist { id, up } => {
                let moved = if up {
                    self.settings.stock_watch.move_up(&id)
                } else {
                    self.settings.stock_watch.move_down(&id)
                };
                if moved {
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::PinStockToCapsule(opt) => {
                self.settings.stock_watch.set_pinned(opt.clone());
                self.settings.capsule_show_stock = opt.is_some();
                self.stock_svc
                    .update_config(self.settings.stock_watch.clone());
                self.save_settings_with_feedback();
                self.egui_ctx.request_repaint();
            }
            StageCommand::SetStockColorScheme(scheme) => {
                if self.settings.stock_watch.color_scheme != scheme {
                    self.settings.stock_watch.color_scheme = scheme;
                    self.stock_svc
                        .update_config(self.settings.stock_watch.clone());
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::OpenAiSession {
                provider,
                thread_id,
            } => {
                self.open_ai_session(provider, thread_id);
            }
            StageCommand::RefreshAiSessions => {
                self.ai_sessions_svc.refresh_now();
            }
            StageCommand::CopyAiSessionId(id) => {
                if !id.is_empty() {
                    self.egui_ctx.copy_text(id.clone());
                    self.renderer
                        .paw_panel
                        .set_ai_session_jump_feedback(id, "已复制会话 ID".to_string());
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::SendTestAiReminder => {
                let mut item = NotifyItem::simple(
                    format!("ai-session:test:{}", now.timestamp_millis()),
                    NotifyCategory::AiSession,
                    NotifyPriority::High,
                    "AI 任务已完成（测试提醒）",
                    "顶部胶囊与桌宠提醒链路工作正常 · 点击查看 AI 面板",
                    10.0,
                );
                item.cooldown_secs = 0.0;
                item.can_snooze = false;
                item.action_label = Some("查看 AI".into());
                item.action = NotifyAction::OpenAiQuota;
                self.push_notify_item(item);
                self.nudge_sit_up_alert(6);
                self.egui_ctx.request_repaint();
            }
            StageCommand::UpdateToolboxConfig(cfg) => {
                let mut next = *cfg;
                next.sanitize();
                if self.settings.toolbox != next {
                    let vol_changed = self.settings.toolbox.volume != next.volume;
                    self.settings.toolbox = next;
                    if vol_changed {
                        self.audio_mixer_svc
                            .update_config(self.settings.toolbox.volume.clone());
                    }
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::AudioMixer(cmd) => {
                self.audio_mixer_svc.send(cmd);
                self.egui_ctx.request_repaint();
            }
        }
    }
}

impl CompanionApp {
    fn poll_config_backup_dialogs(&mut self, ctx: &egui::Context, now: chrono::DateTime<Local>) {
        if let Some(rx) = self.config_export_rx.as_ref() {
            match rx.try_recv() {
                Ok(picked) => {
                    self.config_export_rx = None;
                    if let Some(dest) = picked {
                        match crate::config::export_config_bundle_to_path(&self.settings, &dest, now)
                        {
                            Ok(()) => {
                                let name = dest
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("pawkit-config.json");
                                let msg = format!("已导出配置至 {name}");
                                self.settings_ui.set_save_feedback(true, msg.clone());
                                self.say_bubble("配置已导出", msg, None, None, 3.6);
                            }
                            Err(err) => {
                                self.settings_ui
                                    .set_save_feedback(false, format!("导出失败：{err}"));
                                self.say_bubble("导出配置失败", err, None, None, 4.5);
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.config_export_rx = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = self.config_import_rx.as_ref() {
            match rx.try_recv() {
                Ok(picked) => {
                    self.config_import_rx = None;
                    if let Some(src) = picked {
                        match crate::config::import_config_bundle_from_path(&src) {
                            Ok((imported, local_cal)) => {
                                let backup_path =
                                    crate::config::backup_current_settings_before_import(now);
                                self.apply_imported_config(ctx, imported, local_cal, now);
                                let msg = if backup_path.is_some() {
                                    "已导入配置并立即生效（旧配置已自动备份）"
                                } else {
                                    "已导入配置并立即生效"
                                };
                                self.settings_ui.set_save_feedback(true, msg);
                                self.say_bubble("配置已导入", msg, None, None, 4.0);
                            }
                            Err(err) => {
                                self.settings_ui
                                    .set_save_feedback(false, format!("导入失败：{err}"));
                                self.say_bubble("导入配置失败", err, None, None, 4.8);
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.config_import_rx = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn apply_imported_config(
        &mut self,
        ctx: &egui::Context,
        mut imported: Settings,
        local_calendar_json: Option<serde_json::Value>,
        now: chrono::DateTime<Local>,
    ) {
        // 跨设备角色包路径自动重匹配：若原设备角色路径在本机不存在，按包文件夹名在已安装角色中自动绑定，否则回退内置进宝。
        if !imported.active_petpack_dir.is_empty()
            && !std::path::Path::new(&imported.active_petpack_dir).is_dir()
        {
            let target_name = std::path::Path::new(&imported.active_petpack_dir)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase());
            let remapped = target_name.and_then(|want| {
                crate::app::petpacks::discover_installed_packs()
                    .into_iter()
                    .filter_map(|pack| pack.pack_dir)
                    .find(|dir| {
                        dir.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase() == want)
                    })
                    .map(|dir| dir.to_string_lossy().into_owned())
            });
            imported.active_petpack_dir = remapped.unwrap_or_default();
        }

        if let Some(cal_val) = local_calendar_json {
            if let Ok(bytes) = serde_json::to_vec_pretty(&cal_val) {
                let cal_path = crate::config::config_dir().join("local-calendar.json");
                let _ = pawkit_core::fs_util::atomic_write(&cal_path, &bytes);
            }
        }

        let prev_petpack = self.settings.active_petpack_dir.clone();
        self.settings = imported;
        self.settings_ui.sync_drafts_from_settings(&self.settings);
        self.save_settings_with_feedback();

        // 同步桌宠舞台状态与行为参数
        self.stage.behavior.automatic = self.settings.auto_schedule && self.daily_pet_actions();
        self.stage.behavior.set_use_bed_prop(self.settings.show_bed_when_sleeping);
        self.stage.behavior.set_compact_mode(self.settings.compact_mode);
        self.stage.behavior.set_edge_peek(self.settings.edge_dock.is_some());
        if self.settings.active_petpack_dir != prev_petpack {
            self.petpack_loader
                .request(self.settings.active_petpack_dir.clone(), ctx);
        }

        // 同步全部领域服务与插件状态
        self.weather_svc.sync_config_with_positions(
            self.settings.weather_enabled && !self.settings.disabled_plugins.contains("weather"),
            &self.settings.office_city,
            self.settings.office_position.clone(),
            &self.settings.home_city,
            self.settings.home_position.clone(),
        );
        let mut mail_cfg = self.settings.mail_otp.clone();
        if self.settings.disabled_plugins.contains("mail-otp") {
            mail_cfg.enabled = false;
        }
        self.mail_svc.sync_config(mail_cfg);
        self.clip_svc.set_enabled(
            self.settings.safe_clipboard_enabled
                && !self.settings.disabled_plugins.contains("clipboard"),
        );
        let mut ai_q_cfg = self.settings.ai_quota.clone();
        if self.settings.disabled_plugins.contains("ai-quota") {
            ai_q_cfg.enabled = false;
        }
        self.ai_quota_svc.sync_config(ai_q_cfg);
        let effective_ai_sessions = self.effective_ai_sessions_config();
        self.ai_sessions_svc.sync(&effective_ai_sessions);
        if !effective_ai_sessions.enabled {
            self.notify_queue.clear_category(NotifyCategory::AiSession);
            self.sync_bubble_from_queue();
            self.renderer.paw_panel.set_ai_sessions_snapshot(None);
            self.settings_ui.ai_sessions_snap = Default::default();
        }
        let mut stock_cfg = self.settings.stock_watch.clone();
        if self.settings.disabled_plugins.contains("stock-watch") {
            stock_cfg.enabled = false;
        }
        self.stock_svc.update_config(stock_cfg);
        self.audio_mixer_svc
            .update_config(self.settings.toolbox.volume.clone());
        let vol_installed = crate::assist::toolbox_data::ToolboxTool::Volume
            .is_installed(&self.settings.disabled_plugins);
        self.audio_mixer_svc.set_enabled(vol_installed);
        self.renderer
            .paw_panel
            .toolbox_state
            .ensure_subview_installed(&self.settings.disabled_plugins);
        self.bt_svc.sync_enabled(
            !self.settings.disabled_plugins.contains("device-hud")
                && (self.settings.bluetooth_battery_remind
                    || self.settings.bluetooth_connection_remind
                    || (self.settings.capsule_show_wireless
                        && !self.settings.capsule_wireless_pinned.is_empty())),
        );
        self.sync_lyrics_and_calendar_configs_if_changed();
        self.calendar_svc.refresh_now();
        self.sync_plugins_and_themes_if_changed(ctx);
        self.push_plugin_and_theme_snapshots();
        self.apply_active_theme_pack(ctx);
        self.sync_backdrop_luma_sampler(ctx);
        self.execute_command(
            now,
            StageCommand::ApplyPawTabPreset(self.settings.effective_paw_enabled_tabs()),
        );
        ctx.request_repaint();
    }

    fn sync_backdrop_luma_sampler(&mut self, ctx: &egui::Context) {
        let now = crate::shell::system_clock::local_now();
        let minute = (now.hour() * 60 + now.minute()) as u16;
        let skin = crate::ui::theme::resolve_effective_desktop_skin(
            ctx,
            &self.settings,
            minute,
            crate::ui::theme::system_prefers_dark(ctx),
        );
        if skin.uses_backdrop_blur
            && !skin.custom_opacity
            && self.settings.backdrop_luma_adapt
            && !cfg!(test)
        {
            let sampler = self
                .backdrop_luma_sampler
                .get_or_insert_with(crate::shell::backdrop_luma::BackdropLumaSampler::start);
            crate::shell::backdrop_luma::set_backdrop_luma_color(ctx, sampler.color());
        } else {
            self.backdrop_luma_sampler = None;
            crate::shell::backdrop_luma::set_backdrop_luma_color(ctx, None);
        }
    }

    fn poll_notice_api(&mut self, ctx: &egui::Context, now_inst: Instant) {
        let ai_sessions_active = self.settings.ai_sessions.enabled
            && !self.settings.disabled_plugins.contains("ai-sessions");
        let server_enabled = self.settings.notice_api_enabled || ai_sessions_active;
        self.notice_server.sync_with_fallback(
            server_enabled,
            self.settings.notice_api_port,
            !self.settings.notice_api_enabled,
            ctx,
        );
        crate::shell::notice_server::set_ui_snapshot(
            ctx,
            self.notice_server.snapshot(self.settings.notice_api_port),
        );

        let events = self.notice_server.drain_events();
        for ev in events {
            match ev {
                crate::shell::notice_server::NoticeApiEvent::Notify {
                    id,
                    title,
                    body,
                    category,
                } => {
                    let mut item = NotifyItem::simple(
                        format!("notice-api:{category}:{id}"),
                        NotifyCategory::Plugin,
                        NotifyPriority::Normal,
                        title,
                        body,
                        12.0,
                    );
                    item.can_snooze = false;
                    self.push_notify_item(item);
                }
                crate::shell::notice_server::NoticeApiEvent::StatusUpdate {
                    id,
                    text,
                    tone,
                    ttl_seconds,
                } => {
                    let key = format!("notice-api:{id}");
                    let expires = now_inst + Duration::from_secs(ttl_seconds);
                    let summary = pawkit_core::CapsuleSummary {
                        text,
                        tone: tone.to_widget_tone(),
                    };
                    if let Some(existing) = self
                        .notice_api_capsules
                        .iter_mut()
                        .find(|(k, _, _)| k == &key)
                    {
                        existing.1 = summary;
                        existing.2 = expires;
                    } else {
                        self.notice_api_capsules.push((key, summary, expires));
                    }
                }
                crate::shell::notice_server::NoticeApiEvent::StatusClear { id } => {
                    let key = format!("notice-api:{id}");
                    self.notice_api_capsules.retain(|(k, _, _)| k != &key);
                }
                crate::shell::notice_server::NoticeApiEvent::PetSignal { signal } => {
                    use crate::shell::notice_server::NoticePetSignal;
                    let can_animate = self.daily_pet_actions()
                        && !self.user_hidden
                        && !self.main_fullscreen_hidden;
                    match signal {
                        NoticePetSignal::Celebrate => {
                            if can_animate {
                                if self.stage.behavior.current == Activity::FrontSit {
                                    self.stage
                                        .behavior
                                        .request_sitting_action_for_secs(SittingAction::PetHead, 30);
                                } else {
                                    self.stage.behavior.request_gesture(true);
                                }
                            }
                            self.say_bubble("外部任务顺利完成~", "", None, None, 4.5);
                        }
                        NoticePetSignal::Alert => {
                            if can_animate {
                                self.nudge_sit_up_alert(45);
                            }
                        }
                        NoticePetSignal::Focus => {
                            if can_animate && self.stage.behavior.current == Activity::FrontSit {
                                self.stage
                                    .behavior
                                    .request_sitting_action_for_secs(SittingAction::Blink, 30);
                            }
                        }
                        NoticePetSignal::Rest => {
                            if can_animate {
                                self.stage.behavior.request_gesture(true);
                            }
                            self.say_bubble("该稍作休息啦~", "", None, None, 4.5);
                        }
                    }
                }
                crate::shell::notice_server::NoticeApiEvent::AiSessionEvent {
                    provider,
                    thread_id,
                    turn_id,
                    event,
                    title,
                    cwd,
                    reason,
                } => {
                    if self.settings.ai_sessions.enabled
                        && !self.settings.disabled_plugins.contains("ai-sessions")
                    {
                        use crate::assist::ai_sessions::{
                            AgentProvider, SessionHookEvent, SessionHookKind, SessionKey,
                        };
                        let kind = match event.as_str() {
                            "turn_started" => Some(SessionHookKind::TurnStarted),
                            "approval_required" => Some(SessionHookKind::ApprovalRequired),
                            "question_pending" => Some(SessionHookKind::QuestionPending),
                            "turn_complete" => Some(SessionHookKind::TurnComplete),
                            "turn_aborted" => Some(SessionHookKind::TurnAborted),
                            _ => None,
                        };
                        if let (Some(prov), Some(kind)) =
                            (AgentProvider::from_id_str(&provider), kind)
                        {
                            self.ai_sessions_svc.ingest_hook_event(SessionHookEvent {
                                key: SessionKey::new(prov, thread_id),
                                turn_id,
                                kind,
                                title,
                                cwd,
                                reason,
                                timestamp_ts: chrono::Utc::now().timestamp(),
                            });
                        }
                    }
                }
            }
        }

        self.notice_api_capsules
            .retain(|(_, _, expires)| *expires > now_inst);
        if !self.notice_api_capsules.is_empty() {
            if let Some(soonest) = self.notice_api_capsules.iter().map(|(_, _, e)| *e).min() {
                ctx.request_repaint_after(soonest.saturating_duration_since(now_inst));
            }
            let panels = self.renderer.paw_panel.plugin_panels().to_vec();
            let mut capsules = self.renderer.paw_panel.plugin_capsules().to_vec();
            for (key, summary, _) in &self.notice_api_capsules {
                capsules.push((key.clone(), summary.clone()));
            }
            self.renderer.paw_panel.set_plugin_panels(panels, capsules);
        }
    }

    fn save_pending_strokes(&mut self) -> Result<(), String> {
        if self.stroke_save_accum > 0 {
            self.daily.save_checked()?;
            self.stroke_save_accum = 0;
        }
        Ok(())
    }

    pub fn flush_before_exit(&mut self) -> Result<(), String> {
        let records = self.save_pending_strokes();
        let settings = if self.settings_save_at.is_some() {
            self.persist_settings()
        } else {
            Ok(())
        };
        let outcome = records.and(settings);
        if outcome.is_ok() {
            self.shutdown_external_plugins();
        }
        outcome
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

#[cfg(test)]
mod open_local_path_tests {
    use super::validate_local_directory_path;

    #[test]
    fn open_local_path_validator_accepts_local_dir_and_rejects_unsafe_inputs() {
        let dir = std::env::temp_dir().join(format!(
            "pawkit-open-local-path-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        let file = dir.join("not_a_dir.bat");
        std::fs::write(&file, b"@echo off\n").expect("create temp test file");

        let dir_str = dir.to_string_lossy().to_string();
        let accepted = validate_local_directory_path(&dir_str);
        assert!(
            accepted.as_ref().is_some_and(|p| p.is_dir()),
            "valid existing local directory should be accepted: {dir_str}"
        );

        let file_str = file.to_string_lossy().to_string();
        assert!(
            validate_local_directory_path(&file_str).is_none(),
            "regular file / .bat must be rejected"
        );

        for bad in [
            "",
            "   ",
            r"\\evil\share",
            "//evil/share",
            "/select,foo",
            "-flag",
            "calc.exe",
            "ms-msdt:foo",
            "https://example.com",
            "file:///C:/Windows",
            "C:\\Windows\n",
            "C:\\Windows\0",
            "C:relative",
        ] {
            assert!(
                validate_local_directory_path(bad).is_none(),
                "unsafe path must be rejected: {bad:?}"
            );
        }

        let missing = dir.join("does-not-exist-subdir");
        assert!(
            validate_local_directory_path(&missing.to_string_lossy()).is_none(),
            "non-existent directory must be rejected"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn low_ai_quota_warning_renotifies_only_after_reset_window_shift() {
        let mut warned = std::collections::HashMap::new();
        assert!(super::CompanionApp::should_warn_low_ai_window(
            &mut warned,
            "acc-1",
            Some(1_760_000_000),
        ));
        assert!(!super::CompanionApp::should_warn_low_ai_window(
            &mut warned,
            "acc-1",
            Some(1_760_000_300),
        ));
        assert!(super::CompanionApp::should_warn_low_ai_window(
            &mut warned,
            "acc-1",
            Some(1_760_018_000),
        ));
        assert!(!super::CompanionApp::should_warn_low_ai_window(
            &mut warned,
            "acc-1",
            None,
        ));
    }
}
