//! 桌面提醒生命周期状态机与历法/健康事件可靠性辅助：
//! - 显式跟踪 `Pending` / `Presented` / `Snoozed` / `Acknowledged` / `Dismissed` / `Expired`；
//! - 短气泡倒计时结束仅表示展示窗口结束（`Presented -> Pending`），绝不误判为用户已完成或已查看；
//! - 支持饮水、久坐、护理与日程的真实状态查询，避免过期日程伪装成准时提醒。

use crate::config::{
    DailyState, PersistedReminder, PersistedReminderKind, PersistedReminderState, Settings,
};

pub const DEFAULT_WATER_VALID_SECS: i64 = 75 * 60;
pub const DEFAULT_SEDENTARY_VALID_SECS: i64 = 120 * 60;
pub const DEFAULT_CARE_VALID_SECS: i64 = 6 * 3600;
pub const DEFAULT_TODO_VALID_SECS: i64 = 12 * 3600;
pub const DEFAULT_SNOOZE_SECS: i64 = 10 * 60;

pub fn todo_reminder_id(todo_id: &str) -> String {
    format!("todo-due-{todo_id}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarEventPhase {
    Upcoming { mins_left: i64 },
    Ongoing { elapsed_mins: i64 },
    Expired,
}

impl CalendarEventPhase {
    pub fn classify(now_unix: i64, start_unix: i64, end_unix: Option<i64>, all_day: bool) -> Self {
        let end = end_unix.unwrap_or(if all_day {
            start_unix + 86_400
        } else {
            start_unix + 1800
        });
        if now_unix >= end {
            Self::Expired
        } else if now_unix >= start_unix {
            Self::Ongoing {
                elapsed_mins: ((now_unix - start_unix) / 60).max(0),
            }
        } else {
            Self::Upcoming {
                mins_left: ((start_unix - now_unix + 59) / 60).max(1),
            }
        }
    }

    pub fn honest_prefix(self) -> &'static str {
        match self {
            Self::Upcoming { .. } => "即将开始",
            Self::Ongoing { .. } => "进行中",
            Self::Expired => "已结束",
        }
    }
}

pub fn upsert_reminder(
    daily: &mut DailyState,
    id: impl Into<String>,
    kind: PersistedReminderKind,
    summary: impl Into<String>,
    now_unix: i64,
    valid_secs: i64,
    care_task_id: Option<String>,
) -> bool {
    let id = id.into();
    let summary = summary.into();
    let expires_unix = now_unix + valid_secs.max(60);
    daily.prune_expired_reminders(now_unix);

    if let Some(existing) = daily.reminders.iter_mut().find(|r| r.id == id) {
        if existing.state == PersistedReminderState::Snoozed {
            // The snooze timer owns the next delivery, including the frame it expires.
            return false;
        }
        existing.summary = summary;
        existing.expires_unix = expires_unix;
        existing.care_task_id = care_task_id;
        if existing.state == PersistedReminderState::Expired {
            existing.state = PersistedReminderState::Pending;
            existing.snooze_until_unix = None;
        }
    } else {
        daily.reminders.push(PersistedReminder {
            id,
            kind,
            state: PersistedReminderState::Pending,
            summary,
            created_unix: now_unix,
            expires_unix,
            snooze_until_unix: None,
            care_task_id,
            todo_id: None,
        });
    }
    daily.save();
    true
}

pub fn upsert_todo_reminder(
    daily: &mut DailyState,
    todo_id: &str,
    title: &str,
    remind_time: &str,
    now_unix: i64,
    valid_secs: i64,
) -> bool {
    let todo_id = todo_id.trim();
    if todo_id.is_empty() {
        return false;
    }
    let id = todo_reminder_id(todo_id);
    let summary = format!("{} · {}", title.trim(), remind_time.trim());
    let expires_unix = now_unix + valid_secs.max(1800);
    daily.prune_expired_reminders(now_unix);

    if let Some(existing) = daily.reminders.iter_mut().find(|r| r.id == id) {
        match existing.state {
            PersistedReminderState::Snoozed
                if existing.snooze_until_unix.is_none_or(|u| u > now_unix) =>
            {
                return false;
            }
            PersistedReminderState::Dismissed | PersistedReminderState::Acknowledged => {
                return false;
            }
            PersistedReminderState::Expired | PersistedReminderState::Snoozed => {
                existing.state = PersistedReminderState::Pending;
                existing.snooze_until_unix = None;
            }
            PersistedReminderState::Pending | PersistedReminderState::Presented => {}
        }
        existing.kind = PersistedReminderKind::Todo;
        existing.summary = summary;
        existing.created_unix = now_unix;
        existing.expires_unix = expires_unix;
        existing.todo_id = Some(todo_id.to_string());
    } else {
        daily.reminders.push(PersistedReminder {
            id,
            kind: PersistedReminderKind::Todo,
            state: PersistedReminderState::Pending,
            summary,
            created_unix: now_unix,
            expires_unix,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: Some(todo_id.to_string()),
        });
    }
    daily.save();
    true
}

pub fn upsert_water_reminder(daily: &mut DailyState, settings: &Settings, now_unix: i64) -> bool {
    let valid_secs = ((settings.water_interval_mins as i64) * 60)
        .max(45 * 60)
        .min(DEFAULT_WATER_VALID_SECS);
    upsert_reminder(
        daily,
        "water-due",
        PersistedReminderKind::Water,
        format!(
            "今日已喝 {}/{} 杯",
            daily.water_cups, settings.water_goal_cups
        ),
        now_unix,
        valid_secs,
        None,
    )
}

pub fn upsert_sedentary_reminder(
    daily: &mut DailyState,
    minutes: u32,
    now_unix: i64,
) -> bool {
    upsert_reminder(
        daily,
        "sedentary-due",
        PersistedReminderKind::Sedentary,
        format!("连续办公 {minutes} 分钟 · 活动一下"),
        now_unix,
        DEFAULT_SEDENTARY_VALID_SECS,
        None,
    )
}

pub fn mark_reminder_presented(daily: &mut DailyState, id: &str) -> bool {
    let Some(r) = daily.reminders.iter_mut().find(|r| r.id == id) else {
        return false;
    };
    if r.state == PersistedReminderState::Pending {
        r.state = PersistedReminderState::Presented;
        return true;
    }
    false
}

/// 气泡自动超时消失时调用：将 `Presented` 退回 `Pending`，保证百宝袋入口不会丢提醒。
pub fn revert_presented_to_pending(daily: &mut DailyState, id: &str) -> bool {
    let Some(r) = daily.reminders.iter_mut().find(|r| r.id == id) else {
        return false;
    };
    if r.state == PersistedReminderState::Presented {
        r.state = PersistedReminderState::Pending;
        daily.save();
        return true;
    }
    false
}

pub fn snooze_reminder(daily: &mut DailyState, id: &str, now_unix: i64, delay_secs: i64) -> bool {
    let Some(r) = daily.reminders.iter_mut().find(|r| r.id == id) else {
        return false;
    };
    let delay = delay_secs.clamp(60, 7200);
    r.state = PersistedReminderState::Snoozed;
    r.snooze_until_unix = Some(now_unix + delay);
    if r.expires_unix < now_unix + delay + 600 {
        r.expires_unix = now_unix + delay + 600;
    }
    daily.save();
    true
}

pub fn acknowledge_reminder_kind(daily: &mut DailyState, kind: PersistedReminderKind) -> bool {
    let before = daily.reminders.len();
    daily.reminders.retain(|r| r.kind != kind);
    let changed = daily.reminders.len() != before;
    if changed {
        daily.save();
    }
    changed
}

pub fn acknowledge_reminder_id(daily: &mut DailyState, id: &str) -> bool {
    let before = daily.reminders.len();
    daily.reminders.retain(|r| r.id != id);
    let changed = daily.reminders.len() != before;
    if changed {
        daily.save();
    }
    changed
}

pub fn dismiss_reminder_id(daily: &mut DailyState, id: &str) -> bool {
    if let Some(rem) = daily
        .reminders
        .iter_mut()
        .find(|r| r.id == id && r.kind == PersistedReminderKind::Todo)
    {
        if rem.state == PersistedReminderState::Dismissed {
            return false;
        }
        rem.state = PersistedReminderState::Dismissed;
        rem.snooze_until_unix = None;
        rem.expires_unix = rem
            .expires_unix
            .max(rem.created_unix.saturating_add(86_400));
        daily.save();
        return true;
    }
    acknowledge_reminder_id(daily, id)
}

/// 唤醒所有已到期的 `Snoozed` 提醒，同时清理过期条目。
pub fn poll_due_snoozed_reminders(daily: &mut DailyState, now_unix: i64) -> Vec<PersistedReminder> {
    poll_due_snoozed_reminders_when(daily, now_unix, |_| true)
}

pub(crate) fn poll_due_snoozed_reminders_when(
    daily: &mut DailyState,
    now_unix: i64,
    can_wake: impl Fn(&PersistedReminderKind) -> bool,
) -> Vec<PersistedReminder> {
    daily.prune_expired_reminders(now_unix);
    let mut woke = Vec::new();
    let mut dirty = false;
    for r in &mut daily.reminders {
        if r.state == PersistedReminderState::Snoozed
            && can_wake(&r.kind)
            && r.snooze_until_unix.is_some_and(|u| u <= now_unix)
        {
            r.state = PersistedReminderState::Pending;
            r.snooze_until_unix = None;
            woke.push(r.clone());
            dirty = true;
        }
    }
    if dirty {
        daily.save();
    }
    woke
}

/// 返回当前有效且处于待处理/展示中的提醒（不包含尚未到期的 `Snoozed` 与已过期条目）。
pub fn active_valid_reminders<'a>(
    daily: &'a DailyState,
    now_unix: i64,
) -> Vec<&'a PersistedReminder> {
    daily
        .reminders
        .iter()
        .filter(|r| {
            r.expires_unix > now_unix
                && matches!(
                    r.state,
                    PersistedReminderState::Pending | PersistedReminderState::Presented
                )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_timeout_reverts_presented_to_pending_instead_of_completing() {
        let mut daily = DailyState::default();
        let settings = Settings::default();
        let t0 = 1_760_000_000;
        upsert_water_reminder(&mut daily, &settings, t0);
        assert_eq!(active_valid_reminders(&daily, t0 + 1).len(), 1);
        assert!(mark_reminder_presented(&mut daily, "water-due"));
        assert!(revert_presented_to_pending(&mut daily, "water-due"));
        let active = active_valid_reminders(&daily, t0 + 60);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].state, PersistedReminderState::Pending);
    }

    #[test]
    fn snooze_hides_until_due_then_wakes_back_to_pending() {
        let mut daily = DailyState::default();
        let t0 = 1_760_000_000;
        upsert_sedentary_reminder(&mut daily, 60, t0);
        assert!(snooze_reminder(&mut daily, "sedentary-due", t0, 300));
        assert!(!upsert_sedentary_reminder(&mut daily, 62, t0 + 120));
        assert!(active_valid_reminders(&daily, t0 + 120).is_empty());
        assert!(poll_due_snoozed_reminders(&mut daily, t0 + 299).is_empty());
        let woke = poll_due_snoozed_reminders(&mut daily, t0 + 301);
        assert_eq!(woke.len(), 1);
        assert_eq!(woke[0].kind, PersistedReminderKind::Sedentary);
        assert!(upsert_sedentary_reminder(&mut daily, 65, t0 + 301));
        assert_eq!(active_valid_reminders(&daily, t0 + 301).len(), 1);

        assert!(acknowledge_reminder_kind(&mut daily, PersistedReminderKind::Sedentary));
        assert!(active_valid_reminders(&daily, t0 + 302).is_empty());
    }

    #[test]
    fn calendar_phase_distinguishes_upcoming_ongoing_and_expired_honestly() {
        assert_eq!(
            CalendarEventPhase::classify(1000, 1600, Some(3400), false),
            CalendarEventPhase::Upcoming { mins_left: 10 }
        );
        assert_eq!(
            CalendarEventPhase::classify(1900, 1600, Some(3400), false),
            CalendarEventPhase::Ongoing { elapsed_mins: 5 }
        );
        assert_eq!(
            CalendarEventPhase::classify(3400, 1600, Some(3400), false),
            CalendarEventPhase::Expired
        );
    }

    #[test]
    fn todo_reminder_upsert_snooze_dismiss_and_acknowledge_lifecycle() {
        let mut daily = DailyState::default();
        let t0 = 1_760_000_000;
        let todo_id = "todo-clockin";
        let rem_id = todo_reminder_id(todo_id);
        assert_eq!(rem_id, "todo-due-todo-clockin");

        // 1. Upsert creates Pending Todo reminder with >= 1800s lifetime
        assert!(upsert_todo_reminder(&mut daily, todo_id, "上班打卡", "09:00", t0, 600));
        let active = active_valid_reminders(&daily, t0 + 10);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, rem_id);
        assert_eq!(active[0].kind, PersistedReminderKind::Todo);
        assert_eq!(active[0].todo_id.as_deref(), Some(todo_id));
        assert_eq!(active[0].summary, "上班打卡 · 09:00");
        assert_eq!(active[0].expires_unix, t0 + 1800);

        // 2. Snooze strictly suppresses upsert until snooze expires
        assert!(snooze_reminder(&mut daily, &rem_id, t0 + 10, 600));
        assert!(active_valid_reminders(&daily, t0 + 120).is_empty());
        assert!(!upsert_todo_reminder(
            &mut daily,
            todo_id,
            "上班打卡（不应覆盖）",
            "09:00",
            t0 + 120,
            3600
        ));
        assert_eq!(daily.reminders[0].summary, "上班打卡 · 09:00");
        assert_eq!(daily.reminders[0].state, PersistedReminderState::Snoozed);

        // Waking snooze restores Pending and allows update
        let woke = poll_due_snoozed_reminders(&mut daily, t0 + 615);
        assert_eq!(woke.len(), 1);
        assert_eq!(woke[0].kind, PersistedReminderKind::Todo);
        assert!(upsert_todo_reminder(&mut daily, todo_id, "上班打卡", "09:00", t0 + 615, 3600));
        assert_eq!(active_valid_reminders(&daily, t0 + 620).len(), 1);

        // 3. Dismiss marks Dismissed, hides from active_valid_reminders, and blocks re-upsert today
        assert!(dismiss_reminder_id(&mut daily, &rem_id));
        assert!(active_valid_reminders(&daily, t0 + 700).is_empty());
        assert!(!upsert_todo_reminder(
            &mut daily,
            todo_id,
            "上班打卡（不应复活）",
            "09:00",
            t0 + 700,
            3600
        ));
        assert_eq!(daily.reminders[0].state, PersistedReminderState::Dismissed);

        // 4. Acknowledged state also suppresses upsert, and acknowledge_reminder_id cleans up completely
        daily.reminders[0].state = PersistedReminderState::Acknowledged;
        assert!(!upsert_todo_reminder(&mut daily, todo_id, "上班打卡", "09:00", t0 + 800, 3600));
        assert!(acknowledge_reminder_id(&mut daily, &rem_id));
        assert!(daily.reminders.is_empty());
    }
}
