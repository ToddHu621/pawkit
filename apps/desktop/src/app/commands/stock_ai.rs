//! AI 额度、AI 会话跳转与自选行情相关命令。

use crate::app::{plugins, CompanionApp};
use crate::assist::{discover_local_accounts, AiDisplayMode};
use crate::care::notify_queue::{NotifyAction, NotifyCategory, NotifyItem, NotifyPriority};
use crate::ui::stage_view::StageCommand;
use chrono::Local;

impl CompanionApp {
    pub(crate) fn open_ai_session(&mut self, provider: String, thread_id: String) {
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

    pub(super) fn handle_stock_ai_cmd(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        match cmd {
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
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }
}
