//! 提醒队列气泡映射、AI 低额度告警与陪伴事件触发分发。

use super::CompanionApp;
use crate::assist::{AiAccountStatus, AiQuotaStateSnapshot, UnreadItem};
use crate::care::notify_queue::{NotifyAction, NotifyCategory, NotifyItem, NotifyPriority};
use crate::care::reminders::{
    mark_reminder_presented, todo_reminder_id, upsert_reminder, upsert_sedentary_reminder,
    upsert_todo_reminder, upsert_water_reminder, DEFAULT_CARE_VALID_SECS,
    DEFAULT_TODO_VALID_SECS,
};
use crate::care::CompanionTrigger;
use crate::config::{Activity, PersistedReminderKind, SittingAction};
use crate::ui::stage_view::{ActiveDrawer, BubbleAction, SpeechBubble};
use chrono::Local;

impl CompanionApp {
    pub(super) fn notify_action_to_bubble(act: &NotifyAction) -> Option<BubbleAction> {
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
            NotifyAction::ContextAction(action) => Some(BubbleAction::ContextAction(action.clone())),
        }
    }

    pub(super) fn bubble_action_to_notify(act: Option<BubbleAction>) -> NotifyAction {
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
            Some(BubbleAction::ContextAction(action)) => NotifyAction::ContextAction(action),
        }
    }

    pub(super) fn sync_bubble_from_queue(&mut self) {
        if let Some(active) = self.notify_queue.active() {
            let item = &active.item;
            let dedup_key = item.dedup_key.clone();
            let category = item.category;
            let dispatched_at = active.dispatched_at;
            self.projected_queue_key = Some(dedup_key.clone());
            self.renderer.bubble_can_snooze =
                item.can_snooze && item.category != NotifyCategory::MailOtp;
            if matches!(
                category,
                NotifyCategory::Hydration
                    | NotifyCategory::Sedentary
                    | NotifyCategory::Care
                    | NotifyCategory::Todo
            ) {
                let _ = mark_reminder_presented(&mut self.daily, &dedup_key);
            }
            self.bubble = Some(SpeechBubble {
                title: item.title.clone(),
                body: item.body.clone(),
                action_label: item.action_label.clone(),
                action: Self::notify_action_to_bubble(&item.action),
                remaining_secs: active.remaining_secs,
                is_messenger_alert: item.is_messenger_alert,
            });
            let locked = crate::shell::env_sense::screen_locked()
                || crate::shell::env_sense::display_powered_off();
            let fullscreen_hidden = if self.desktop_paw_attached() {
                self.main_fullscreen_hidden
            } else {
                self.top_paw_stage.is_fullscreen_hidden()
            };
            let (pet, bag) = self.reminder_surfaces(locked);
            let surface_active = category.reminder_group().is_none_or(|group| {
                let (pet_target, bag_target) = self.settings.reminder_targets(group, pet, bag);
                pet_target || bag_target
            });
            let _ = self.island_sound.observe_active(
                &dedup_key,
                dispatched_at,
                category,
                &self.settings.island_sound,
                surface_active,
                locked,
                fullscreen_hidden,
                std::time::Instant::now(),
            );
        } else if self.projected_queue_key.take().is_some() {
            self.renderer.bubble_can_snooze = false;
            self.bubble = None;
        } else if self.bubble.is_none() {
            self.renderer.bubble_can_snooze = false;
        }
    }

    pub(super) fn push_notify_item(&mut self, item: NotifyItem) {
        self.notify_queue.push(item);
        self.sync_bubble_from_queue();
    }

    pub(super) fn set_preview_bubble(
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

    /// 当通知或新消息到来时（桌面陪伴模式下），让进宝抬头端坐或轻蹭撒娇提醒主人，避免打断干饭/喝水。
    pub(super) fn nudge_sit_up_alert(&mut self, hold_secs: i64) {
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

    pub(super) fn check_low_ai_quota_alerts(&mut self, snap_map: &AiQuotaStateSnapshot) {
        use crate::assist::ai_quota::QuotaAlert;

        let cfg = &self.settings.ai_quota;
        if !cfg.enabled || !cfg.low_quota_remind {
            return;
        }
        let history = &mut self.daily.ai_quota_alerts;
        let mut changed = history.retain_accounts(&cfg.accounts);
        let mut notifications = Vec::new();
        for acc in cfg.accounts.iter().filter(|acc| acc.enabled) {
            let Some(AiAccountStatus::Live(snapshot)) = snap_map.statuses.get(&acc.id) else {
                continue;
            };
            let (updated, alert) = history.observe(&acc.id, &acc.selected_window_label, snapshot);
            changed |= updated;
            let Some(alert) = alert else { continue };
            let name = acc.display_name();
            let (key, title, body) = match alert {
                QuotaAlert::Window { window, threshold } => (
                    format!("ai-quota-low-{}-{}-{threshold}", acc.id, window.label),
                    format!("{name} 剩余额度仅 {:.0}%", window.remaining_pct.clamp(0.0, 100.0)),
                    "点击百宝袋查看重置时间或切换账号",
                ),
                QuotaAlert::EmptyWallet => (
                    format!("ai-quota-wallet-empty-{}", acc.id),
                    format!("{name} 余额已耗尽"),
                    "点击百宝袋切换账号或查看充值",
                ),
            };
            let mut item = NotifyItem::simple(
                key, NotifyCategory::AiSession, NotifyPriority::Normal, title, body, 10.0,
            );
            item.can_snooze = false;
            item.action_label = Some("查看额度".into());
            item.action = NotifyAction::OpenAiQuota;
            notifications.push(item);
        }
        if changed {
            self.daily.save();
        }
        for notification in notifications {
            self.push_notify_item(notification);
        }
    }

    pub(super) fn pet_reminder_enabled(&self, group: crate::config::ReminderGroup) -> bool {
        let (pet, bag) = self.reminder_surfaces(false);
        self.settings.reminder_targets(group, pet, bag).0
    }

    pub(super) fn handle_companion_trigger(&mut self, now: chrono::DateTime<Local>, trig: CompanionTrigger) {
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
                if self
                    .daily
                    .record_fired_todo_slot(&todo_id, &now.date_naive().to_string(), &remind_time)
                {
                    self.daily.save();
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
}
