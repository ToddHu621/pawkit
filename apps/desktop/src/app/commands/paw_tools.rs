//! 百宝袋面板、软垫锚定、剪贴板、本地路径、小工具箱与提醒生命周期命令。

use crate::app::config_io_and_notice::validate_local_directory_path;
use crate::app::{plugins, CompanionApp};
use crate::care::notify_queue::NotifyCategory;
use crate::care::reminders::{dismiss_reminder_id, snooze_reminder, DEFAULT_SNOOZE_SECS};
use crate::config::PawAnchorMode;
use crate::shell::native_stage::last_external_foreground_hwnd;
use crate::shell::paw_physics::PawGestureState;
use crate::ui::stage_view::{BubbleAction, SpeechBubble, StageCommand};
use chrono::Local;

impl CompanionApp {
    pub(super) fn handle_paw_cmd(&mut self, cmd: StageCommand) {
        match cmd {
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
            StageCommand::SetSafeClipboardEnabled(enabled) => {
                if self.settings.safe_clipboard_enabled != enabled {
                    self.settings.safe_clipboard_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "clipboard", enabled);
                    self.clip_svc.set_enabled(enabled);
                    self.save_settings_with_feedback();
                }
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
                        .request_open_section(crate::ui::settings_view::SettingsSection::AiSessions);
                } else {
                    self.settings_ui.request_open_plugin(plugin_id);
                }
            }
            StageCommand::PickShelfFiles => {
                let ctx_wake = self.egui_ctx.clone();
                let _ = self
                    .file_picker
                    .request_pick(move || ctx_wake.request_repaint());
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
                let msg = match crate::assist::safe_clipboard::paste_back_to_window_checked(
                    target_hwnd,
                    &txt,
                ) {
                    crate::assist::safe_clipboard::PasteOutcome::Pasted => "已直接贴回原窗口~",
                    crate::assist::safe_clipboard::PasteOutcome::ElevatedTargetBlocked => {
                        "目标为管理员窗口，已复制，请手动 Ctrl+V"
                    }
                    crate::assist::safe_clipboard::PasteOutcome::CopiedOnly => "已复制剪贴板内容~",
                    crate::assist::safe_clipboard::PasteOutcome::Failed => "复制失败，请重试",
                };
                self.say_bubble(msg, "", None, None, 2.8);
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
                self.egui_ctx.request_repaint();
                self.egui_ctx.request_repaint_of(
                    eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"),
                );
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
                if let Some(index) = monitor {
                    self.remember_paw_display(index);
                }
                self.queue_settings_save();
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
            StageCommand::UpdateToolboxConfig(cfg) => {
                let mut next = *cfg;
                next.sanitize();
                if self.settings.toolbox != next {
                    let vol_changed = self.settings.toolbox.volume != next.volume;
                    let shot_changed = self.settings.toolbox.screenshot != next.screenshot;
                    let pin_changed = self.settings.toolbox.window_pin != next.window_pin;
                    self.settings.toolbox = next;
                    if vol_changed {
                        self.audio_mixer_svc
                            .update_config(self.settings.toolbox.volume.clone());
                    }
                    if shot_changed && self.managed_by_shell {
                        let shot_installed = crate::assist::toolbox_data::ToolboxTool::Screenshot
                            .is_installed(&self.settings.disabled_plugins);
                        self.screenshot_svc.sync_hotkey_config(
                            shot_installed,
                            &self.settings.toolbox.screenshot,
                        );
                    }
                    if pin_changed {
                        self.renderer.paw_panel.toolbox_state.window_pin_show_in_capsule =
                            self.settings.toolbox.window_pin.show_in_capsule;
                        if self.managed_by_shell {
                            let pin_installed =
                                crate::assist::toolbox_data::ToolboxTool::WindowPin
                                    .is_installed(&self.settings.disabled_plugins);
                            self.window_pin_svc.sync_hotkey_config(
                                pin_installed,
                                &self.settings.toolbox.window_pin,
                            );
                        }
                    }
                    self.save_settings_with_feedback();
                    self.egui_ctx.request_repaint();
                }
            }
            StageCommand::AudioMixer(cmd) => {
                self.audio_mixer_svc.send(cmd);
                self.egui_ctx.request_repaint();
            }
            StageCommand::WindowPinAction(mut cmd) => {
                if let crate::assist::window_pin::WindowPinCommand::ToggleForegroundPin {
                    fallback_hwnd,
                } = &mut cmd
                {
                    if *fallback_hwnd == 0 {
                        *fallback_hwnd = last_external_foreground_hwnd();
                    }
                }
                self.window_pin_svc.execute(cmd);
                self.renderer
                    .paw_panel
                    .set_window_pin_snapshot(self.window_pin_svc.snapshot());
                self.egui_ctx.request_repaint();
                self.egui_ctx.request_repaint_of(
                    eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"),
                );
            }
            StageCommand::StartScreenshot { mode, delay_ms } => {
                let was_panel_open = self.renderer.paw_panel.open || self.active_drawer.is_some();
                self.active_drawer = None;
                if self.renderer.paw_panel.open {
                    self.renderer.paw_panel.close();
                }
                let eff_delay = if delay_ms > 0 {
                    delay_ms
                } else if was_panel_open {
                    // 给 DWM 留出约 3 帧合成窗口收起，避免刚展开的百宝袋面板遮挡屏幕底片
                    60
                } else {
                    0
                };
                let prev_fg = last_external_foreground_hwnd();
                let _ = self.screenshot_svc.launch_capture(
                    mode,
                    eff_delay,
                    self.settings.toolbox.screenshot.clone(),
                    self.settings.ai_quota.clone(),
                    prev_fg,
                );
                self.egui_ctx.request_repaint();
            }
            StageCommand::ManagePinWindows {
                unlock_and_flash,
                close_all,
            } => {
                if close_all {
                    crate::assist::screenshot::close_all_pins();
                } else if unlock_and_flash {
                    crate::assist::screenshot::unlock_and_flash_all_pins();
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::ToggleGameMode => {
                self.settings.game_mode_enabled = !self.settings.game_mode_enabled;
                crate::shell::dnd::sync_runtime_policy(
                    self.settings.game_mode_enabled,
                    self.settings.ignore_hotkeys_on_fullscreen,
                    &self.settings.wakeup_blacklist_apps,
                );
                self.save_settings_with_feedback();
                let title = if self.settings.game_mode_enabled {
                    "已开启游戏 / 勿扰模式"
                } else {
                    "已关闭游戏 / 勿扰模式"
                };
                let body = if self.settings.game_mode_enabled {
                    "全局热键与非紧急气泡将保持静默"
                } else {
                    "已恢复快捷键与灵动岛建议"
                };
                self.say_bubble(title, body, None, None, 2.8);
                self.egui_ctx.request_repaint();
            }
            StageCommand::ExecuteContextAction(action) => {
                use crate::care::notify_queue::{NotifyItem, NotifyPriority};
                use crate::shell::context_actions::{execute_direct_action, ContextAction};
                match action {
                    ContextAction::TranslateText(text) => {
                        self.notify_queue
                            .clear_category(NotifyCategory::ContextSuggestion);
                        let mut busy = NotifyItem::simple(
                            "ctx:tr-busy",
                            NotifyCategory::ContextSuggestion,
                            NotifyPriority::Normal,
                            "正在翻译…",
                            String::new(),
                            6.0,
                        );
                        busy.can_snooze = false;
                        self.push_notify_item(busy);
                        self.spawn_quick_text_translation(text);
                    }
                    other => {
                        self.notify_queue
                            .clear_category(NotifyCategory::ContextSuggestion);
                        let (title, duration) = match execute_direct_action(&other) {
                            Ok(msg) => (msg, 2.4),
                            Err(err) => (format!("操作未完成 · {err}"), 3.2),
                        };
                        let mut receipt = NotifyItem::simple(
                            "ctx:done",
                            NotifyCategory::ContextSuggestion,
                            NotifyPriority::Normal,
                            title,
                            String::new(),
                            duration,
                        );
                        receipt.can_snooze = false;
                        self.push_notify_item(receipt);
                    }
                }
                self.egui_ctx.request_repaint();
                self.egui_ctx.request_repaint_of(
                    eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"),
                );
            }
            StageCommand::DownloadOfflineTranslateModel => {
                let ctx_wake = self.egui_ctx.clone();
                let model_dir = self.settings.toolbox.screenshot.offline_model_dir.clone();
                let started = crate::assist::offline_translate::start_download(
                    &model_dir,
                    move || ctx_wake.request_repaint(),
                );
                if started {
                    self.say_bubble(
                        "正在直拉上游 CDN 下载离线翻译模型…",
                        "仅按需存至本地模型目录，不增大安装包",
                        None,
                        None,
                        3.4,
                    );
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::ClearOfflineTranslateModel => {
                let model_dir = self.settings.toolbox.screenshot.offline_model_dir.clone();
                match crate::assist::offline_translate::clear_model_cache(&model_dir) {
                    Ok(()) => {
                        if self.settings.toolbox.screenshot.offline_translate_enabled {
                            self.settings.toolbox.screenshot.offline_translate_enabled = false;
                            self.save_settings_with_feedback();
                        }
                        self.say_bubble("已清理离线翻译模型缓存", "", None, None, 2.8);
                    }
                    Err(err) => {
                        self.say_bubble("清理模型缓存失败", err, None, None, 3.2);
                    }
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::CyclePerfTrafficPeriod => {
                self.settings.perf_traffic_period_days = match self.settings.perf_traffic_period_days {
                    0 => 7,
                    7 => 30,
                    _ => 0,
                };
                self.save_settings_with_feedback();
                self.egui_ctx.request_repaint();
            }
            StageCommand::TogglePerfShowRemaining => {
                self.settings.perf_show_remaining = !self.settings.perf_show_remaining;
                self.save_settings_with_feedback();
                self.egui_ctx.request_repaint();
            }
            StageCommand::PreviewIslandSound => {
                if let Some(fallback) = self.island_sound.preview(&self.settings.island_sound) {
                    if self.settings_ui.open {
                        self.settings_ui
                            .set_save_feedback(false, format!("已自动回退内置音效试听：{fallback}"));
                    }
                }
            }
            StageCommand::OpenSoundsFolder => {
                let dir = pawkit_core::sounds_dir();
                let _ = std::fs::create_dir_all(&dir);
                crate::assist::open_file_or_reveal(&dir, false);
            }
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }

    pub(super) fn handle_reminder_cmd(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        match cmd {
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
                    PawBagAction::ContextAction(action) => {
                        Some(BubbleAction::ContextAction(action))
                    }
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
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }
}
