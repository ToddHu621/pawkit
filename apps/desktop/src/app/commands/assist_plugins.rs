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
            StageCommand::SetMusicPinnedSource(src) => {
                let next = src.filter(|s| !s.trim().is_empty());
                self.settings.music_pinned_app = next.clone();
                self.media_svc.set_source_policy(
                    self.settings.music_pinned_app.clone(),
                    self.settings.music_ignored_apps.clone(),
                );
                self.save_settings_with_feedback();
                if let Some(s) = next {
                    self.say_bubble("已切换并锁定播放器", &s, None, None, 2.4);
                } else {
                    self.say_bubble("已恢复自动跟随播放器", "", None, None, 2.2);
                }
            }
            StageCommand::ToggleMusicIgnoredSource(src) => {
                let trimmed = src.trim().to_string();
                if !trimmed.is_empty() {
                    let removed = if let Some(pos) = self
                        .settings
                        .music_ignored_apps
                        .iter()
                        .position(|s| s.eq_ignore_ascii_case(&trimmed))
                    {
                        self.settings.music_ignored_apps.remove(pos);
                        true
                    } else {
                        self.settings.music_ignored_apps.push(trimmed.clone());
                        if self
                            .settings
                            .music_pinned_app
                            .as_deref()
                            .is_some_and(|p| p.eq_ignore_ascii_case(&trimmed))
                        {
                            self.settings.music_pinned_app = None;
                        }
                        false
                    };
                    self.media_svc.set_source_policy(
                        self.settings.music_pinned_app.clone(),
                        self.settings.music_ignored_apps.clone(),
                    );
                    self.save_settings_with_feedback();
                    self.say_bubble(
                        if removed {
                            "已恢复显示该媒体来源"
                        } else {
                            "已忽略该媒体来源（可在设置恢复）"
                        },
                        &trimmed,
                        None,
                        None,
                        2.6,
                    );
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
                if matches!(
                    cmd,
                    pawkit_core::media::MediaTransport::Next
                        | pawkit_core::media::MediaTransport::Prev
                ) {
                    self.lyrics_svc.clear_for_track_skip();
                }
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
                reminder_choice,
            } => {
                if !self.settings.calendar_enabled
                    || self.settings.disabled_plugins.contains("calendar")
                {
                    self.settings.calendar_enabled = true;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "calendar", true);
                    self.sync_lyrics_and_calendar_configs_if_changed();
                    self.save_settings_with_feedback();
                }
                match self.calendar_svc.upsert_local_event_with_choice(
                    uid,
                    title,
                    start_unix,
                    end_unix,
                    all_day,
                    location,
                    reminder_choice,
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
                        self.say_bubble("已重置 Notice API 令牌", "请更新外部程序中的主令牌", None, None, 4.0);
                    }
                    Err(err) => {
                        self.say_bubble("重置令牌失败", err, None, None, 4.5);
                    }
                }
            }
            StageCommand::RegenerateScriptNotifyToken => {
                match self.notice_server.regenerate_script_notify_token() {
                    Ok(_) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble("已重置脚本通知令牌", "请更新构建或自动化脚本中的 token", None, None, 4.0);
                    }
                    Err(err) => {
                        self.say_bubble("重置脚本令牌失败", err, None, None, 4.5);
                    }
                }
            }
            StageCommand::RegenerateMcpToken => {
                match self.notice_server.regenerate_mcp_token() {
                    Ok(_) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble("已重置 MCP 令牌", "请更新 Codex 等客户端中的环境变量或配置", None, None, 4.0);
                    }
                    Err(err) => {
                        self.say_bubble("重置 MCP 令牌失败", err, None, None, 4.5);
                    }
                }
            }
            StageCommand::CreateNamedApiToken {
                name,
                allow_notify,
                allow_calendar_create,
                allow_todo_add,
                allow_todo_manage,
            } => {
                match self.notice_server.create_named_token(
                    &name,
                    allow_notify,
                    allow_calendar_create,
                    allow_todo_add,
                    allow_todo_manage,
                ) {
                    Ok(rec) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble(
                            "已创建命名分权令牌",
                            format!("令牌「{}」已保存并受本机账户权限保护", rec.name),
                            None,
                            None,
                            4.0,
                        );
                    }
                    Err(err) => {
                        self.say_bubble("创建命名令牌失败", err, None, None, 4.5);
                    }
                }
            }
            StageCommand::SetNamedApiTokenPaused { name, paused } => {
                match self.notice_server.set_named_token_paused(&name, paused) {
                    Ok(()) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        let title = if paused { "已暂停命名令牌" } else { "已恢复命名令牌" };
                        self.say_bubble(title, format!("令牌「{name}」已实时生效"), None, None, 3.0);
                    }
                    Err(err) => {
                        self.say_bubble("更新令牌状态失败", err, None, None, 4.0);
                    }
                }
            }
            StageCommand::UpdateNamedApiTokenCaps {
                name,
                allow_notify,
                allow_calendar_create,
                allow_todo_add,
                allow_todo_manage,
            } => {
                match self.notice_server.update_named_token_caps(
                    &name,
                    allow_notify,
                    allow_calendar_create,
                    allow_todo_add,
                    allow_todo_manage,
                ) {
                    Ok(()) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                    }
                    Err(err) => {
                        self.say_bubble("更新令牌权限失败", err, None, None, 4.0);
                    }
                }
            }
            StageCommand::RegenerateNamedApiToken(name) => {
                match self.notice_server.regenerate_named_token(&name) {
                    Ok(_) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble("已重置命名令牌", format!("令牌「{name}」已生成新密钥"), None, None, 3.5);
                    }
                    Err(err) => {
                        self.say_bubble("重置命名令牌失败", err, None, None, 4.0);
                    }
                }
            }
            StageCommand::RevokeNamedApiToken(name) => {
                match self.notice_server.revoke_named_token(&name) {
                    Ok(()) => {
                        let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                        crate::shell::notice_server::set_ui_snapshot(&self.egui_ctx, snap);
                        self.say_bubble("已撤销命名令牌", format!("令牌「{name}」已彻底移除，不影响其他令牌"), None, None, 3.5);
                    }
                    Err(err) => {
                        self.say_bubble("撤销命名令牌失败", err, None, None, 4.0);
                    }
                }
            }
            StageCommand::TestMcpConnection => {
                let snap = self.notice_server.snapshot(self.settings.notice_api_port);
                if !self.settings.mcp_enabled {
                    self.say_bubble("MCP 尚未开启", "请先打开「启用 MCP 让 AI 控制小兜」开关", None, None, 3.5);
                } else if !snap.running {
                    let msg = snap.error.unwrap_or_else(|| "本地回环服务未监听".into());
                    self.say_bubble("MCP 连通测试失败", msg, None, None, 4.0);
                } else {
                    let today = now.format("%Y-%m-%d").to_string();
                    let wd = crate::assist::calendar::zh_weekday(chrono::Datelike::weekday(&now));
                    self.say_bubble(
                        "MCP 服务就绪（只读检测）",
                        format!("监听 http://{}/mcp · 本机日期 {}（{}）", snap.bind_addr, today, wd),
                        None,
                        None,
                        4.5,
                    );
                }
            }
            StageCommand::ExportConfigBackup => {
                if self.config_export_rx.is_none() {
                    let ctx_wake = self.egui_ctx.clone();
                    let default_name = format!("pawkit-backup-{}.zip", now.format("%Y-%m-%d"));
                    self.config_export_rx = crate::assist::spawn_save_single_file(
                        "导出小兜配置备份（含自定义主题）",
                        default_name,
                        "zip",
                        "小兜配置备份包 (*.zip)",
                        "*.zip",
                        move || ctx_wake.request_repaint(),
                    );
                }
            }
            StageCommand::ImportConfigBackup => {
                if self.config_import_rx.is_none() {
                    let ctx_wake = self.egui_ctx.clone();
                    self.config_import_rx = crate::assist::spawn_pick_single_file(
                        "导入小兜配置备份",
                        "小兜配置备份 (*.zip;*.json)",
                        "*.zip;*.json",
                        move || ctx_wake.request_repaint(),
                    );
                }
            }
            StageCommand::ExportDiagnosticsZip => {
                if self.diagnostics_export_rx.is_none() {
                    let ctx_wake = self.egui_ctx.clone();
                    let default_name =
                        format!("pawkit-diagnostics-{}.zip", now.format("%Y-%m-%d"));
                    self.diagnostics_export_rx = crate::assist::spawn_save_single_file(
                        "导出小兜诊断包",
                        default_name,
                        "zip",
                        "诊断压缩包 (*.zip)",
                        "*.zip",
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
                if plugin_id == "pawkit-external" {
                    let now_unix = now.timestamp();
                    match (action_id.as_str(), payload.as_deref()) {
                        ("undo_todo", Some(todo_id)) => {
                            match self.daily.undo_external_todo_by_id(todo_id, now_unix) {
                                Ok(crate::config::UndoExternalTodoOutcome::Removed {
                                    text, ..
                                }) => {
                                    let add_key = format!("ext-todo-add:{todo_id}");
                                    self.notify_queue.clear_key(&add_key);
                                    self.renderer.paw_panel.forget_retained_notice(&add_key);
                                    self.sync_bubble_from_queue();
                                    self.say_bubble(
                                        "已撤销外部待办",
                                        format!("已移除「{text}」"),
                                        None,
                                        None,
                                        3.5,
                                    );
                                    self.egui_ctx.request_repaint();
                                }
                                Ok(crate::config::UndoExternalTodoOutcome::UserModified {
                                    text,
                                }) => {
                                    let mut confirm_item = crate::care::notify_queue::NotifyItem::simple(
                                        format!("ext-todo-force-undo:{todo_id}"),
                                        crate::care::notify_queue::NotifyCategory::Todo,
                                        crate::care::notify_queue::NotifyPriority::Normal,
                                        "待办已手动修改 · 请确认是否强制撤销",
                                        format!("「{text}」已被手动编辑，仍要删除请点击确认"),
                                        12.0,
                                    );
                                    confirm_item.can_snooze = false;
                                    confirm_item.action_label = Some("确认强制撤销".into());
                                    confirm_item.action =
                                        crate::care::notify_queue::NotifyAction::PluginAction {
                                            plugin_id: "pawkit-external".into(),
                                            action_id: "force_undo_todo".into(),
                                            payload: Some(todo_id.to_owned()),
                                        };
                                    self.push_notify_item(confirm_item);
                                }
                                Ok(crate::config::UndoExternalTodoOutcome::NotFound) => {
                                    self.say_bubble("该条待办已不存在", "", None, None, 2.5);
                                }
                                Err(err) => {
                                    self.say_bubble("撤销待办失败", err, None, None, 4.0);
                                }
                            }
                        }
                        ("force_undo_todo", Some(todo_id)) => {
                            match self.daily.force_undo_external_todo_by_id(todo_id, now_unix) {
                                Ok(crate::config::UndoExternalTodoOutcome::Removed {
                                    text, ..
                                }) => {
                                    for key in [
                                        format!("ext-todo-add:{todo_id}"),
                                        format!("ext-todo-force-undo:{todo_id}"),
                                    ] {
                                        self.notify_queue.clear_key(&key);
                                        self.renderer.paw_panel.forget_retained_notice(&key);
                                    }
                                    self.sync_bubble_from_queue();
                                    self.say_bubble(
                                        "已强制撤销外部待办",
                                        format!("已移除「{text}」"),
                                        None,
                                        None,
                                        3.5,
                                    );
                                    self.egui_ctx.request_repaint();
                                }
                                Ok(_) => {
                                    self.say_bubble("该条待办已不存在", "", None, None, 2.5);
                                }
                                Err(err) => {
                                    self.say_bubble("强制撤销失败", err, None, None, 4.0);
                                }
                            }
                        }
                        ("undo_todo_batch", Some(spec)) => {
                            if let Some((token_id, batch_id)) = spec.split_once('|') {
                                match self
                                    .daily
                                    .undo_external_todo_batch_checked(batch_id, token_id, now_unix)
                                {
                                    Ok(out) => {
                                        let batch_key = format!("ext-todo-batch:{batch_id}");
                                        self.notify_queue.clear_key(&batch_key);
                                        self.renderer.paw_panel.forget_retained_notice(&batch_key);
                                        self.sync_bubble_from_queue();
                                        let removed = out.removed_ids.len();
                                        let skipped = out.skipped_user_modified_ids.len();
                                        let body = if skipped > 0 {
                                            format!("已移除 {removed} 条，保留 {skipped} 条已手改待办")
                                        } else {
                                            format!("已移除该批次共 {removed} 条待办")
                                        };
                                        self.say_bubble("已撤销批量待办", body, None, None, 4.0);
                                        self.egui_ctx.request_repaint();
                                    }
                                    Err(err) => {
                                        self.say_bubble("撤销批量待办失败", err.message(), None, None, 4.0);
                                    }
                                }
                            }
                        }
                        ("undo_calendar", Some(uid)) => {
                            match self.calendar_svc.undo_external_local_event(
                                uid,
                                false,
                                self.settings.calendar_remind_mins,
                            ) {
                                Ok(crate::assist::calendar::UndoLocalCalendarOutcome::Removed {
                                    title,
                                    ..
                                }) => {
                                    let add_key = format!("ext-cal-add:{uid}");
                                    self.notify_queue.clear_key(&add_key);
                                    self.renderer.paw_panel.forget_retained_notice(&add_key);
                                    let prefix = format!("cal:{uid}|");
                                    if let Some(active_key) = self
                                        .notify_queue
                                        .active()
                                        .map(|a| a.item.dedup_key.clone())
                                        .filter(|k| k.starts_with(&prefix))
                                    {
                                        self.notify_queue.clear_key(&active_key);
                                    }
                                    self.sync_bubble_from_queue();
                                    self.say_bubble(
                                        "已撤销外部日程",
                                        format!("已移除「{title}」"),
                                        None,
                                        None,
                                        3.5,
                                    );
                                    self.egui_ctx.request_repaint();
                                }
                                Ok(
                                    crate::assist::calendar::UndoLocalCalendarOutcome::UserModified {
                                        title,
                                        summary,
                                        ..
                                    },
                                ) => {
                                    let mut confirm_item =
                                        crate::care::notify_queue::NotifyItem::simple(
                                            format!("ext-cal-force-undo:{uid}"),
                                            crate::care::notify_queue::NotifyCategory::CalendarMeeting,
                                            crate::care::notify_queue::NotifyPriority::Normal,
                                            "日程已手动修改 · 请确认是否强制撤销",
                                            format!(
                                                "当前为「{title} · {summary}」，仍要删除请点击确认"
                                            ),
                                            12.0,
                                        );
                                    confirm_item.can_snooze = false;
                                    confirm_item.action_label = Some("确认强制撤销".into());
                                    confirm_item.action =
                                        crate::care::notify_queue::NotifyAction::PluginAction {
                                            plugin_id: "pawkit-external".into(),
                                            action_id: "force_undo_calendar".into(),
                                            payload: Some(uid.to_owned()),
                                        };
                                    self.push_notify_item(confirm_item);
                                }
                                Ok(crate::assist::calendar::UndoLocalCalendarOutcome::NotFound) => {
                                    self.say_bubble("该条日程已不存在", "", None, None, 2.5);
                                }
                                Err(err) => {
                                    self.say_bubble("撤销日程失败", err, None, None, 4.0);
                                }
                            }
                        }
                        ("force_undo_calendar", Some(uid)) => {
                            match self.calendar_svc.undo_external_local_event(
                                uid,
                                true,
                                self.settings.calendar_remind_mins,
                            ) {
                                Ok(crate::assist::calendar::UndoLocalCalendarOutcome::Removed {
                                    title,
                                    ..
                                }) => {
                                    for key in [
                                        format!("ext-cal-add:{uid}"),
                                        format!("ext-cal-force-undo:{uid}"),
                                    ] {
                                        self.notify_queue.clear_key(&key);
                                        self.renderer.paw_panel.forget_retained_notice(&key);
                                    }
                                    let prefix = format!("cal:{uid}|");
                                    if let Some(active_key) = self
                                        .notify_queue
                                        .active()
                                        .map(|a| a.item.dedup_key.clone())
                                        .filter(|k| k.starts_with(&prefix))
                                    {
                                        self.notify_queue.clear_key(&active_key);
                                    }
                                    self.sync_bubble_from_queue();
                                    self.say_bubble(
                                        "已强制撤销外部日程",
                                        format!("已移除「{title}」"),
                                        None,
                                        None,
                                        3.5,
                                    );
                                    self.egui_ctx.request_repaint();
                                }
                                Ok(_) => {
                                    self.say_bubble("该条日程已不存在", "", None, None, 2.5);
                                }
                                Err(err) => {
                                    self.say_bubble("强制撤销日程失败", err, None, None, 4.0);
                                }
                            }
                        }
                        _ => {}
                    }
                    return;
                }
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
