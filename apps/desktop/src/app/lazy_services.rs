//! 按需懒启动的后台辅助服务封装：关闭时不创建后台线程，运行期即时启停。

use crate::assist::calendar::{CalendarConfig, CalendarService};
use crate::assist::lyrics::{LyricsConfig, LyricsService};
use crate::assist::mail_otp::MailOtpService;
use crate::assist::{AiQuotaService, AiQuotaStateSnapshot, BluetoothCareService};
use crate::care::DualWeatherService;
use eframe::egui;
use std::time::{Duration, Instant};

/// 按需懒启动的双城天气服务：关闭时不创建后台线程，运行期切换开关即时启停。
pub struct LazyWeatherService {
    ctx: egui::Context,
    inner: std::sync::Mutex<Option<DualWeatherService>>,
}

impl LazyWeatherService {
    pub(super) fn new(ctx: egui::Context) -> Self {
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

/// 按需懒启动的蓝牙外设守望服务：无需蓝牙提醒且未查看无线面板时停止 6s/15s 后台轮询线程。
pub struct LazyBluetoothCareService {
    ctx: egui::Context,
    inner: Option<BluetoothCareService>,
}

impl LazyBluetoothCareService {
    pub(super) fn new(ctx: egui::Context) -> Self {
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
    pub(super) fn new(ctx: egui::Context) -> Self {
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
    pub(super) fn new(ctx: egui::Context) -> Self {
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

    pub fn clear_for_track_skip(&self) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(svc) = guard.as_ref() {
            svc.clear_for_track_skip();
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
    pub(super) fn new(ctx: egui::Context) -> Self {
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

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_local_event_with_choice(
        &self,
        uid: Option<String>,
        title: String,
        start_unix: i64,
        end_unix: Option<i64>,
        all_day: bool,
        location: String,
        reminder_choice: crate::assist::calendar::CalendarReminderChoice,
    ) -> Result<String, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .upsert_local_event_with_choice(
                uid,
                title,
                start_unix,
                end_unix,
                all_day,
                location,
                reminder_choice,
            )
    }

    pub fn undo_external_local_event(
        &self,
        uid: &str,
        force: bool,
        default_remind_mins: u32,
    ) -> Result<crate::assist::calendar::UndoLocalCalendarOutcome, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .undo_external_local_event(uid, force, default_remind_mins)
    }

    pub fn create_local_event(
        &self,
        req: crate::assist::calendar::CreateLocalEventRequest,
        default_remind_mins: u32,
    ) -> Result<
        crate::assist::calendar::CreateLocalEventOutcome,
        crate::assist::calendar::CreateLocalEventError,
    > {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .create_local_event(req, default_remind_mins)
    }

    pub fn remove_local_event(&self, uid: &str) -> Result<(), String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard).remove_local_event(uid)
    }

    pub fn remove_local_event_returning_title(&self, uid: &str) -> Result<Option<String>, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.ensure_started(&mut guard)
            .remove_local_event_returning_title(uid)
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
    pub(super) fn new(ctx: egui::Context) -> Self {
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
    pub(super) fn new(config: crate::assist::StockWatchConfig, ctx: egui::Context) -> Self {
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

/// 按需懒启动的系统性能监测服务：关闭且无常驻指标时不创建任何后台线程。
pub struct LazyPerfMonitorService {
    ctx: egui::Context,
    inner: Option<crate::assist::PerfMonitorService>,
    last_demand: crate::assist::PerfSampleDemand,
    cached_snapshot: std::sync::Arc<crate::assist::PerfSnapshot>,
}

impl LazyPerfMonitorService {
    pub(super) fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            inner: None,
            last_demand: crate::assist::PerfSampleDemand::default(),
            cached_snapshot: std::sync::Arc::new(crate::assist::PerfSnapshot::default()),
        }
    }

    pub fn sync_demand(&mut self, demand: crate::assist::PerfSampleDemand) {
        if demand.is_idle() {
            self.inner = None;
            self.last_demand = demand;
            return;
        }
        let need_sync = self.inner.is_none() || self.last_demand != demand;
        let svc = self.inner.get_or_insert_with(|| {
            let ctx = self.ctx.clone();
            crate::assist::PerfMonitorService::start(move || {
                ctx.request_repaint();
                ctx.request_repaint_of(egui::ViewportId::from_hash_of("peeko_top_paw_v1"));
            })
        });
        if need_sync {
            svc.sync_demand(demand.clone());
            self.last_demand = demand;
        }
    }

    pub fn snapshot_arc(&mut self) -> std::sync::Arc<crate::assist::PerfSnapshot> {
        if let Some(svc) = self.inner.as_ref() {
            let latest = svc.snapshot();
            if *self.cached_snapshot != latest {
                self.cached_snapshot = std::sync::Arc::new(latest);
            }
        }
        std::sync::Arc::clone(&self.cached_snapshot)
    }
}
