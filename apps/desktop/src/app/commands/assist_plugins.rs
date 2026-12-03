//! 办公轻助手（消息/媒体/歌词/天气/日程/邮箱）、插件主题、配置备份与在线更新命令。

use crate::app::{plugins, CompanionApp};
use crate::assist::safe_clipboard::copy_sensitive_otp;
use crate::care::notify_queue::{NotifyAction, NotifyCategory, NotifyItem, NotifyPriority};
use crate::config::Settings;
use crate::ui::stage_view::StageCommand;
use chrono::Local;

impl CompanionApp {
    pub(super) fn handle_assist_cmd(&mut self, cmd: StageCommand) {
        match cmd {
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
            StageCommand::TestMailConnection(pwd) => {
                self.mail_svc
                    .test_connection(self.settings.mail_otp.clone(), pwd);
            }
            StageCommand::PollMailNow => {
                self.mail_svc.poll_now();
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
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }

    pub(super) fn handle_plugin_cmd(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        match cmd {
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
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }

    pub(super) fn handle_updater_cmd(&mut self, cmd: StageCommand) {
        match cmd {
            StageCommand::CheckForUpdates => {
                self.updater.trigger_check(&self.egui_ctx, true);
                self.settings_ui.update_snap = self.updater.snapshot();
            }
            StageCommand::StartUpdateDownload => {
                self.updater.start_download(&self.egui_ctx);
                self.settings_ui.update_snap = self.updater.snapshot();
            }
            StageCommand::CancelUpdateDownload => {
                self.updater.cancel_download();
                self.settings_ui.update_snap = self.updater.snapshot();
            }
            StageCommand::InstallDownloadedUpdate => match self.updater.launch_ready_update() {
                Ok(msg) => self.settings_ui.set_save_feedback(true, msg),
                Err(err) => self.settings_ui.set_save_feedback(false, err),
            },
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }
}
