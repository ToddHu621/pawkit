//! 配置持久化、备份导入导出、本地通知 API、背景亮度采样与路径校验。

use super::CompanionApp;
use crate::assist::calendar::CalendarConfig;
use crate::assist::lyrics::LyricsConfig;
use crate::care::notify_queue::{NotifyCategory, NotifyItem, NotifyPriority};
use crate::config::{Activity, Settings, SittingAction};
use crate::ui::stage_view::StageCommand;
use chrono::{Local, Timelike};
use eframe::egui;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

const SETTINGS_SAVE_DELAY: Duration = Duration::from_millis(400);
const SETTINGS_SAVE_RETRY: Duration = Duration::from_secs(3);

pub(super) fn lyrics_config_from_settings(s: &Settings) -> LyricsConfig {
    LyricsConfig {
        enabled: s.lyrics_enabled,
        network_enabled: s.lyrics_network_enabled,
        show_translation: s.lyrics_show_translation,
        offset_ms: s.lyrics_offset_ms,
        local_dir: s.lyrics_local_dir.clone(),
    }
}

pub(super) fn calendar_config_from_settings(s: &Settings) -> CalendarConfig {
    CalendarConfig {
        enabled: s.calendar_enabled,
        network_enabled: s.calendar_network_enabled,
        local_ics_path: s.calendar_local_ics_path.clone(),
        ics_url: s.calendar_ics_url.clone(),
        remind_mins: s.calendar_remind_mins,
    }
}

pub(super) fn validate_local_directory_path(raw: &str) -> Option<std::path::PathBuf> {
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

impl CompanionApp {
    pub(super) fn persist_settings(&mut self) -> Result<(), String> {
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

    pub(super) fn queue_settings_save(&mut self) {
        self.settings_save_at = Some(Instant::now() + SETTINGS_SAVE_DELAY);
    }

    pub(super) fn sync_lyrics_and_calendar_configs_if_changed(&mut self) {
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

    pub(super) fn poll_config_backup_dialogs(&mut self, ctx: &egui::Context, now: chrono::DateTime<Local>) {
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

    pub(super) fn apply_imported_config(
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

    pub(super) fn sync_backdrop_luma_sampler(&mut self, ctx: &egui::Context) {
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

    pub(super) fn poll_notice_api(&mut self, ctx: &egui::Context, now_inst: Instant) {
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

    pub(super) fn save_pending_strokes(&mut self) -> Result<(), String> {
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
}
