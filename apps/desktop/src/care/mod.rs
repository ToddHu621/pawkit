//! 打工人健康陪伴（猫窝番茄钟、久坐伸懒腰、猫碗饮水打卡、下班盼归）与铲屎官管家（周期护理、口粮余量、双城天气守望）。

pub mod lunar;
pub mod notify_queue;
pub mod reminders;

pub use notify_queue::{
    NotifyAction, NotifyCategory, NotifyItem, NotifyPriority, NotifyQueue,
};
pub use pawkit_plugin_weather::{
    plugin_meta, wmo_desc, CitySearch, CityWeather, DualWeatherService, GeoPosition,
    HourlyForecastPoint, SunTimes, WeatherAvailability, WeatherDay, WeatherPairSnapshot,
    WeatherSource,
};
pub use reminders::CalendarEventPhase;

use crate::config::{
    DailyState, PersistedReminder, PersistedReminderKind, PersistedReminderState, Settings,
};
use chrono::{DateTime, Local, Timelike};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const TODO_RENUDGE_INTERVAL_SECS: i64 = 15 * 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pomodoro {
    Idle,
    Focusing { total_secs: u32, remaining: f64 },
    Paused { total_secs: u32, remaining: f64 },
    Break { total_secs: u32, remaining: f64 },
    BreakPaused { total_secs: u32, remaining: f64 },
}

impl Pomodoro {
    pub fn is_focusing(&self) -> bool {
        matches!(self, Pomodoro::Focusing { .. })
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, Pomodoro::Paused { .. } | Pomodoro::BreakPaused { .. })
    }

    pub fn is_break(&self) -> bool {
        matches!(self, Pomodoro::Break { .. } | Pomodoro::BreakPaused { .. })
    }

    pub fn focus_session_active(&self) -> bool {
        matches!(self, Self::Focusing { .. } | Self::Paused { .. })
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Focusing { .. } | Self::Break { .. })
    }

    pub fn remaining_seconds(&self) -> Option<u32> {
        match *self {
            Self::Idle => None,
            Self::Focusing { remaining, .. }
            | Self::Paused { remaining, .. }
            | Self::Break { remaining, .. }
            | Self::BreakPaused { remaining, .. } => Some(remaining.max(0.0).ceil() as u32),
        }
    }
}

#[derive(Clone, Debug)]
pub enum CompanionTrigger {
    WaterDue,
    SedentaryDue { minutes: u32 },
    FocusFinished { minutes: u32 },
    BreakFinished,
    OffWorkSoon { mins_left: u32 },
    OffWorkNow,
    ScreenUnlockedGreeting,
    CareDueSummary { text: String, task_id: Option<String> },
    HomeWeatherAlert { text: String },
    TodoDue {
        todo_id: String,
        title: String,
        remind_time: String,
        nag_until_done: bool,
        is_renudge: bool,
    },
}

const STAND_UNDO_WINDOW: Duration = Duration::from_secs(6);

struct SedentaryStandReceipt {
    day: String,
    count: u32,
    expires: Instant,
    previous_elapsed: f64,
    reminders: Vec<PersistedReminder>,
}

pub struct HealthAndCareRuntime {
    sedentary_stand_receipt: Option<SedentaryStandReceipt>,
    pub pomo: Pomodoro,
    pub sedentary_secs: f64,
    pub water_elapsed_secs: f64,
    offwork_soon_fired_day: String,
    offwork_now_fired_day: String,
    care_notified_day: String,
    todo_fired_day: String,
    todo_last_nudged_unix: HashMap<String, i64>,
    todo_last_remind_time: HashMap<String, String>,
    was_locked: bool,
    last_weather_alert_key: String,
}

impl Default for HealthAndCareRuntime {
    fn default() -> Self {
        Self {
            sedentary_stand_receipt: None,
            pomo: Pomodoro::Idle,
            sedentary_secs: 0.0,
            water_elapsed_secs: 0.0,
            offwork_soon_fired_day: String::new(),
            offwork_now_fired_day: String::new(),
            care_notified_day: String::new(),
            todo_fired_day: String::new(),
            todo_last_nudged_unix: HashMap::new(),
            todo_last_remind_time: HashMap::new(),
            was_locked: false,
            last_weather_alert_key: String::new(),
        }
    }
}

impl HealthAndCareRuntime {
    /// 启动时从 `DailyState` 无缝续接当日久坐与喝水倒计时进度（短重启/热更新不丢失计时，离开超 15 分钟自动重算连续久坐）。
    pub fn restore_from_daily(
        &mut self,
        daily: &DailyState,
        settings: &Settings,
        now_unix: i64,
    ) {
        if daily.timers_saved_unix <= 0 || now_unix < daily.timers_saved_unix {
            return;
        }
        let gap_secs = (now_unix - daily.timers_saved_unix) as f64;
        let sed_limit = (settings.sedentary_mins.max(1) as f64) * 60.0;
        let wat_limit = (settings.water_interval_mins.max(1) as f64) * 60.0;

        if gap_secs <= 15.0 * 60.0 {
            self.sedentary_secs = (daily.sedentary_secs.max(0.0) + gap_secs)
                .min((sed_limit - 1.0).max(0.0));
        } else {
            self.sedentary_secs = 0.0;
        }

        if gap_secs <= 4.0 * 3600.0 {
            self.water_elapsed_secs = (daily.water_elapsed_secs.max(0.0) + gap_secs.min(15.0 * 60.0))
                .min((wat_limit - 1.0).max(0.0));
        } else {
            self.water_elapsed_secs = 0.0;
        }
    }

    pub fn start_focus(&mut self, mins: u32) {
        let secs = mins.clamp(1, 180) * 60;
        self.pomo = Pomodoro::Focusing {
            total_secs: secs,
            remaining: secs as f64,
        };
    }

    pub fn start_break(&mut self, mins: u32) {
        let total_secs = mins.clamp(1, 60) * 60;
        self.pomo = Pomodoro::Break {
            total_secs,
            remaining: f64::from(total_secs),
        };
    }

    pub fn stop_focus(&mut self) {
        self.pomo = Pomodoro::Idle;
    }

    pub fn pause_focus(&mut self) {
        self.pomo = match self.pomo {
            Pomodoro::Focusing {
                total_secs,
                remaining,
            } => Pomodoro::Paused {
                total_secs,
                remaining,
            },
            Pomodoro::Break {
                total_secs,
                remaining,
            } => Pomodoro::BreakPaused {
                total_secs,
                remaining,
            },
            other => other,
        };
    }

    pub fn resume_focus(&mut self) {
        self.pomo = match self.pomo {
            Pomodoro::Paused {
                total_secs,
                remaining,
            } => Pomodoro::Focusing {
                total_secs,
                remaining,
            },
            Pomodoro::BreakPaused {
                total_secs,
                remaining,
            } => Pomodoro::Break {
                total_secs,
                remaining,
            },
            other => other,
        };
    }

    pub fn toggle_focus_pause(&mut self) {
        if self.pomo.is_paused() {
            self.resume_focus();
        } else {
            self.pause_focus();
        }
    }

    pub fn record_drink(&mut self, daily: &mut DailyState, now: DateTime<Local>) {
        daily.water_cups = daily.water_cups.saturating_add(1);
        let h = (now.hour() as usize).min(23);
        daily.water_hours[h] = daily.water_hours[h].saturating_add(1);
        self.water_elapsed_secs = 0.0;
        daily.sync_health_timers(self.sedentary_secs, self.water_elapsed_secs, now.timestamp(), 0.0, true);
        daily.save();
    }

    pub fn undo_drink(&mut self, daily: &mut DailyState, now: DateTime<Local>) -> bool {
        if daily.water_cups == 0 {
            return false;
        }
        daily.water_cups = daily.water_cups.saturating_sub(1);
        let h = (now.hour() as usize).min(23);
        if daily.water_hours[h] > 0 {
            daily.water_hours[h] -= 1;
        } else if daily.water_hours.iter().sum::<u32>() > daily.water_cups {
            if let Some(prev_h) = (0..=h)
                .rev()
                .chain((h + 1..24).rev())
                .find(|&idx| daily.water_hours[idx] > 0)
            {
                daily.water_hours[prev_h] -= 1;
            }
        }
        daily.sync_health_timers(self.sedentary_secs, self.water_elapsed_secs, now.timestamp(), 0.0, true);
        daily.save();
        true
    }

    pub fn record_stretch(&mut self, daily: &mut DailyState) {
        self.sedentary_stand_receipt = None;
        daily.stretch_breaks = daily.stretch_breaks.saturating_add(1);
        self.sedentary_secs = 0.0;
        daily.sync_health_timers(
            self.sedentary_secs,
            self.water_elapsed_secs,
            crate::shell::system_clock::local_now().timestamp(),
            0.0,
            true,
        );
        daily.save();
    }

    pub fn note_todo_nudged(&mut self, todo_id: &str, now_unix: i64) {
        let todo_id = todo_id.trim();
        if todo_id.is_empty() {
            return;
        }
        if self.todo_fired_day.is_empty() {
            use chrono::TimeZone;
            let day_dt = Local
                .timestamp_opt(now_unix, 0)
                .single()
                .unwrap_or_else(crate::shell::system_clock::local_now);
            self.todo_fired_day = day_dt.format("%Y-%m-%d").to_string();
        }
        self.todo_last_nudged_unix
            .insert(todo_id.to_string(), now_unix);
    }

    pub(crate) fn reset_sedentary_timer(&mut self) {
        self.sedentary_secs = 0.0;
        if let Some(receipt) = &mut self.sedentary_stand_receipt {
            receipt.previous_elapsed = 0.0;
            receipt.reminders.clear();
        }
    }

    pub fn sedentary_stand_feedback(&self, daily: &DailyState, now: Instant) -> bool {
        self.sedentary_stand_receipt.as_ref().is_some_and(|receipt| {
            now < receipt.expires
                && daily.today == receipt.day
                && daily.stretch_breaks == receipt.count
        })
    }

    pub fn record_sedentary_stand(
        &mut self,
        daily: &mut DailyState,
        now: Instant,
    ) -> Result<bool, String> {
        self.record_stand_with(daily, now, DailyState::save_checked)
    }

    fn record_stand_with(
        &mut self,
        daily: &mut DailyState,
        now: Instant,
        save: impl FnOnce(&DailyState) -> Result<(), String>,
    ) -> Result<bool, String> {
        if self.sedentary_stand_feedback(daily, now) || daily.stretch_breaks == u32::MAX {
            return Ok(false);
        }

        let mut updated = daily.clone();
        updated.stretch_breaks += 1;
        updated.sync_health_timers(
            0.0,
            self.water_elapsed_secs,
            crate::shell::system_clock::local_now().timestamp(),
            0.0,
            true,
        );
        let mut reminders = Vec::new();
        updated.reminders.retain(|reminder| {
            if reminder.kind == PersistedReminderKind::Sedentary {
                reminders.push(reminder.clone());
                false
            } else {
                true
            }
        });
        save(&updated)?;

        self.sedentary_stand_receipt = Some(SedentaryStandReceipt {
            day: updated.today.clone(),
            count: updated.stretch_breaks,
            expires: now + STAND_UNDO_WINDOW,
            previous_elapsed: self.sedentary_secs,
            reminders,
        });
        self.sedentary_secs = 0.0;
        *daily = updated;
        Ok(true)
    }

    pub fn undo_sedentary_stand(
        &mut self,
        daily: &mut DailyState,
        now: Instant,
        now_unix: i64,
        enabled: bool,
    ) -> Result<bool, String> {
        self.undo_stand_with(daily, now, now_unix, enabled, DailyState::save_checked)
    }

    fn undo_stand_with(
        &mut self,
        daily: &mut DailyState,
        now: Instant,
        now_unix: i64,
        enabled: bool,
        save: impl FnOnce(&DailyState) -> Result<(), String>,
    ) -> Result<bool, String> {
        let Some(receipt) = self
            .sedentary_stand_receipt
            .as_ref()
            .filter(|_| self.sedentary_stand_feedback(daily, now))
        else {
            return Ok(false);
        };

        let mut updated = daily.clone();
        updated.stretch_breaks -= 1;
        if enabled {
            for reminder in &receipt.reminders {
                if reminder.expires_unix <= now_unix
                    || updated
                        .reminders
                        .iter()
                        .any(|existing| existing.id == reminder.id)
                {
                    continue;
                }

                let mut reminder = reminder.clone();
                if reminder.state == PersistedReminderState::Presented {
                    reminder.state = PersistedReminderState::Pending;
                }
                updated.reminders.push(reminder);
            }
        }
        save(&updated)?;

        if enabled {
            self.sedentary_secs += receipt.previous_elapsed;
        }
        *daily = updated;
        self.sedentary_stand_receipt = None;
        Ok(true)
    }

    pub fn tick(
        &mut self,
        dt: f64,
        now: DateTime<Local>,
        screen_locked: bool,
        settings: &Settings,
        daily: &mut DailyState,
        weather: &WeatherPairSnapshot,
    ) -> Vec<CompanionTrigger> {
        let mut out = Vec::new();
        let mut dt = dt.max(0.0);
        let today_str = now.format("%Y-%m-%d").to_string();
        daily.rollover_if_needed(&today_str);

        // 1. 锁屏感知与归来迎接
        if screen_locked {
            self.was_locked = true;
            self.reset_sedentary_timer();
            return out;
        } else if self.was_locked {
            self.was_locked = false;
            self.sedentary_secs = 0.0;
            // The last sample was locked. Begin counting again from this one.
            dt = 0.0;
            if (9..=21).contains(&now.hour()) {
                out.push(CompanionTrigger::ScreenUnlockedGreeting);
            }
        }

        // 2. 猫窝番茄专注钟推进
        let mut sedentary_dt = dt;
        match &mut self.pomo {
            Pomodoro::Focusing {
                total_secs,
                remaining,
            } => {
                *remaining -= dt;
                if *remaining <= 0.0 {
                    sedentary_dt = -*remaining;
                    let mins = (*total_secs / 60).max(1);
                    daily.focus_sessions = daily.focus_sessions.saturating_add(1);
                    daily.focus_minutes = daily.focus_minutes.saturating_add(mins);
                    daily.save();
                    self.start_break(settings.focus_break_mins);
                    if let Pomodoro::Break { remaining, .. } = &mut self.pomo {
                        *remaining -= sedentary_dt;
                    }
                    self.reset_sedentary_timer();
                    out.push(CompanionTrigger::FocusFinished { minutes: mins });
                }
            }
            Pomodoro::Break { remaining, .. } => {
                *remaining -= dt;
            }
            Pomodoro::Paused { .. } | Pomodoro::BreakPaused { .. } | Pomodoro::Idle => {}
        }
        if matches!(self.pomo, Pomodoro::Break { remaining, .. } if remaining <= 0.0) {
            self.pomo = Pomodoro::Idle;
            out.push(CompanionTrigger::BreakFinished);
        }

        let in_lunch = settings.in_quiet_lunch(now.hour(), now.minute());
        let focusing = self.pomo.focus_session_active();

        // 3. 久坐护腰计时（专注与午休期间暂缓打扰）
        if settings.sedentary_enabled && !in_lunch {
            self.sedentary_secs += sedentary_dt;
            let limit = settings.sedentary_mins as f64 * 60.0;
            if !focusing && self.sedentary_secs >= limit {
                self.sedentary_secs = 0.0;
                out.push(CompanionTrigger::SedentaryDue {
                    minutes: settings.sedentary_mins,
                });
            }
        }

        // 4. 饮水打卡计时
        if settings.water_enabled && !in_lunch && daily.water_cups < settings.water_goal_cups {
            self.water_elapsed_secs += dt;
            let limit = settings.water_interval_mins as f64 * 60.0;
            if !focusing && self.water_elapsed_secs >= limit {
                self.water_elapsed_secs = 0.0;
                out.push(CompanionTrigger::WaterDue);
            }
        }

        // 5. 准点下班盼归提醒
        if settings.offwork_remind_enabled {
            if let Some(off_min) = Settings::parse_hhmm(&settings.offwork_time) {
                let cur_min = (now.hour() * 60 + now.minute()) as i32;
                let diff = off_min as i32 - cur_min;
                if (9..=10).contains(&diff) && self.offwork_soon_fired_day != today_str {
                    self.offwork_soon_fired_day = today_str.clone();
                    out.push(CompanionTrigger::OffWorkSoon {
                        mins_left: diff as u32,
                    });
                } else if (-2..=0).contains(&diff) && self.offwork_now_fired_day != today_str {
                    self.offwork_now_fired_day = today_str.clone();
                    out.push(CompanionTrigger::OffWorkNow);
                }
            }
        }

        // 6. 每日一次铲屎官周期护理 / 猫粮补货主动检查（10:15 后）
        if !focusing && now.hour() >= 10 && self.care_notified_day != today_str {
            let today_date = now.date_naive();
            if let Some(task) = settings.care_tasks.iter().find(|t| t.is_due_soon(today_date)) {
                self.care_notified_day = today_str.clone();
                let rem = task.days_remaining(today_date);
                let msg = if rem <= 0 {
                    format!("「{}」今天到期", task.title)
                } else {
                    format!("「{}」还有 {} 天到期", task.title, rem)
                };
                out.push(CompanionTrigger::CareDueSummary {
                    text: msg,
                    task_id: Some(task.id.clone()),
                });
            } else if settings.food.needs_restock(today_date) {
                self.care_notified_day = today_str.clone();
                let (_rem_g, rem_d) = settings.food.remaining_grams_and_days(today_date);
                out.push(CompanionTrigger::CareDueSummary {
                    text: format!("余粮约够 {} 天，记得补货", rem_d),
                    task_id: None,
                });
            }
        }

        // 7. 家里城市异常天气宠物守望提醒
        if settings.weather_enabled && settings.weather_alerts_enabled && !focusing {
            if let Some(home) = weather.home.as_ref().or(weather.office.as_ref()) {
                let alert = if home.temp_c >= 30.0 {
                    Some((
                        format!("{today_str}-hot"),
                        format!("{} {:.0}°C 偏热，注意通风", home.city, home.temp_c),
                    ))
                } else if home.temp_c <= 7.0 {
                    Some((
                        format!("{today_str}-cold"),
                        format!("{} {:.0}°C 降温，注意保暖", home.city, home.temp_c),
                    ))
                } else if home.wmo_code >= 95 || (65..=67).contains(&home.wmo_code) {
                    Some((
                        format!("{today_str}-storm"),
                        format!("{} {}，留意关窗", home.city, wmo_desc(home.wmo_code)),
                    ))
                } else {
                    None
                };
                if let Some((key, text)) = alert {
                    if self.last_weather_alert_key != key {
                        self.last_weather_alert_key = key;
                        out.push(CompanionTrigger::HomeWeatherAlert { text });
                    }
                }
            }
        }

        // 8. 定时待办到点触发与未完成周期温和催办（nag_until_done）
        if self.todo_fired_day != today_str {
            self.todo_fired_day = today_str.clone();
            self.todo_last_nudged_unix.clear();
            self.todo_last_remind_time.clear();
        }
        let today_date = now.date_naive();
        let cur_min = (now.hour() * 60 + now.minute()) as u16;
        let now_unix = now.timestamp();

        for todo_id in self.todo_last_nudged_unix.keys() {
            if !self.todo_last_remind_time.contains_key(todo_id) {
                if let Some(rt) = daily
                    .todos
                    .iter()
                    .find(|t| &t.id == todo_id)
                    .and_then(|t| t.normalized_remind_time())
                {
                    self.todo_last_remind_time.insert(todo_id.clone(), rt);
                }
            }
        }
        self.todo_last_nudged_unix.retain(|todo_id, _| {
            daily.todos.iter().any(|t| {
                t.id == *todo_id
                    && t.scheduled_on(today_date)
                    && !t.is_done(&today_str)
                    && !t.is_muted_today(&today_str)
                    && t.normalized_remind_time().is_some_and(|rt| {
                        self.todo_last_remind_time
                            .get(todo_id)
                            .is_some_and(|prev| prev == &rt)
                    })
            })
        });
        self.todo_last_remind_time
            .retain(|todo_id, _| self.todo_last_nudged_unix.contains_key(todo_id));

        for todo in &daily.todos {
            if todo.id.trim().is_empty()
                || !todo.scheduled_on(today_date)
                || todo.is_done(&today_str)
                || todo.is_muted_today(&today_str)
            {
                continue;
            }
            let Some(rt) = todo.normalized_remind_time() else {
                continue;
            };
            let Some(target_min) = Settings::parse_hhmm(&rt) else {
                continue;
            };
            if cur_min < target_min || focusing || in_lunch {
                continue;
            }
            if !todo.nag_until_done && daily.has_fired_todo_slot(&todo.id, &today_str, &rt) {
                continue;
            }
            let rem_id = reminders::todo_reminder_id(&todo.id);
            let suppressed = daily.reminders.iter().any(|r| {
                r.id == rem_id
                    && match r.state {
                        PersistedReminderState::Snoozed => {
                            r.snooze_until_unix.is_none_or(|u| u > now_unix)
                        }
                        PersistedReminderState::Dismissed
                        | PersistedReminderState::Acknowledged => true,
                        _ => false,
                    }
            });
            if suppressed {
                continue;
            }

            let existing_active = daily.reminders.iter().find(|r| {
                r.id == rem_id
                    && r.kind == PersistedReminderKind::Todo
                    && (r.expires_unix == 0 || r.expires_unix > now_unix)
                    && matches!(
                        r.state,
                        PersistedReminderState::Pending | PersistedReminderState::Presented
                    )
            });
            let existing_active_reminder_present = existing_active.is_some();
            if !self.todo_last_nudged_unix.contains_key(&todo.id) {
                if let Some(existing) = existing_active {
                    let seeded_ts = existing.created_unix.min(now_unix);
                    if !todo.nag_until_done
                        || now_unix.saturating_sub(seeded_ts) < TODO_RENUDGE_INTERVAL_SECS
                    {
                        self.todo_last_nudged_unix
                            .insert(todo.id.clone(), seeded_ts);
                        self.todo_last_remind_time
                            .insert(todo.id.clone(), rt.clone());
                        continue;
                    }
                    self.todo_last_nudged_unix
                        .insert(todo.id.clone(), seeded_ts);
                    self.todo_last_remind_time
                        .insert(todo.id.clone(), rt.clone());
                }
            }

            let deferred_by_lunch = settings.quiet_lunch_enabled
                && settings.in_quiet_lunch((target_min / 60) as u32, (target_min % 60) as u32)
                && Settings::parse_hhmm(&settings.quiet_lunch_end)
                    .is_some_and(|end_m| cur_min >= end_m && cur_min.saturating_sub(end_m) <= 15);

            if let Some(&last_ts) = self.todo_last_nudged_unix.get(&todo.id) {
                if todo.nag_until_done
                    && now_unix.saturating_sub(last_ts) >= TODO_RENUDGE_INTERVAL_SECS
                {
                    self.todo_last_nudged_unix.insert(todo.id.clone(), now_unix);
                    out.push(CompanionTrigger::TodoDue {
                        todo_id: todo.id.clone(),
                        title: todo.text.clone(),
                        remind_time: rt,
                        nag_until_done: true,
                        is_renudge: true,
                    });
                }
            } else if todo.nag_until_done
                || cur_min.saturating_sub(target_min) <= 15
                || deferred_by_lunch
            {
                let is_renudge = (cur_min.saturating_sub(target_min) > 15 && !deferred_by_lunch)
                    || existing_active_reminder_present;
                self.todo_last_nudged_unix.insert(todo.id.clone(), now_unix);
                self.todo_last_remind_time
                    .insert(todo.id.clone(), rt.clone());
                out.push(CompanionTrigger::TodoDue {
                    todo_id: todo.id.clone(),
                    title: todo.text.clone(),
                    remind_time: rt,
                    nag_until_done: todo.nag_until_done,
                    is_renudge,
                });
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn focus_and_configured_rest_pause_resume_and_finish() {
        let now = Local.with_ymd_and_hms(2026, 11, 25, 10, 0, 0).unwrap();
        let settings = Settings {
            focus_break_mins: 7,
            ..Default::default()
        };
        let mut daily = DailyState {
            today: now.date_naive().to_string(),
            ..Default::default()
        };
        let mut health = HealthAndCareRuntime::default();
        let weather = WeatherPairSnapshot::default();
        health.start_break(settings.focus_break_mins);
        health.tick(10.0, now, false, &settings, &mut daily, &weather);
        health.toggle_focus_pause();
        let paused = Pomodoro::BreakPaused {
            total_secs: 420,
            remaining: 410.0,
        };
        assert_eq!(health.pomo, paused);
        assert!(health.pomo.is_break() && health.pomo.is_paused());
        health.tick(20.0, now, false, &settings, &mut daily, &weather);
        assert_eq!(health.pomo, paused);
        health.toggle_focus_pause();
        assert_eq!(
            health.pomo,
            Pomodoro::Break {
                total_secs: 420,
                remaining: 410.0
            }
        );
        health.stop_focus();
        assert_eq!(health.pomo, Pomodoro::Idle);
        assert_eq!(daily.focus_sessions, 0);

        health.start_focus(25);
        let triggers = health.tick(1502.0, now, false, &settings, &mut daily, &weather);
        assert!(triggers
            .iter()
            .any(|t| matches!(t, CompanionTrigger::FocusFinished { minutes: 25 })));
        assert_eq!(daily.focus_sessions, 1);
        assert_eq!(daily.focus_minutes, 25);
        assert_eq!(
            health.pomo,
            Pomodoro::Break {
                total_secs: 420,
                remaining: 418.0
            }
        );
        let triggers = health.tick(418.0, now, false, &settings, &mut daily, &weather);
        assert!(triggers
            .iter()
            .any(|t| matches!(t, CompanionTrigger::BreakFinished)));
        assert_eq!(health.pomo, Pomodoro::Idle);
    }

    #[test]
    fn sedentary_stand_undo_restores_count_clock_and_pending_reminder() {
        let now = Instant::now();
        let reminder = PersistedReminder {
            id: "sedentary-due".into(),
            kind: PersistedReminderKind::Sedentary,
            state: PersistedReminderState::Presented,
            created_unix: 990,
            expires_unix: 1500,
            ..Default::default()
        };
        let mut daily = DailyState {
            today: "2026-11-25".into(),
            stretch_breaks: 4,
            reminders: vec![reminder.clone()],
            ..Default::default()
        };
        let mut health = HealthAndCareRuntime {
            sedentary_secs: 1500.0,
            ..Default::default()
        };

        assert!(health
            .record_stand_with(&mut daily, now, |_| Ok(()))
            .unwrap());
        assert_eq!(daily.stretch_breaks, 5);
        assert_eq!(health.sedentary_secs, 0.0);
        assert!(daily.reminders.is_empty());
        assert!(health.sedentary_stand_feedback(&daily, now));
        assert!(!health
            .record_stand_with(&mut daily, now, |_| Ok(()))
            .unwrap());

        health.sedentary_secs = 2.0;
        assert!(health
            .undo_stand_with(&mut daily, now + Duration::from_secs(2), 1002, true, |_| {
                Ok(())
            })
            .unwrap());
        assert_eq!(daily.stretch_breaks, 4);
        assert_eq!(health.sedentary_secs, 1502.0);
        assert_eq!(
            daily.reminders,
            vec![PersistedReminder {
                state: PersistedReminderState::Pending,
                ..reminder
            }]
        );
        assert!(!health
            .undo_stand_with(&mut daily, now, 1002, true, |_| Ok(()))
            .unwrap());

        assert!(health
            .record_stand_with(&mut daily, now, |_| Ok(()))
            .unwrap());
        let expired = now + STAND_UNDO_WINDOW;
        assert!(!health.sedentary_stand_feedback(&daily, expired));
        assert!(!health
            .undo_stand_with(&mut daily, expired, 1006, true, |_| Ok(()))
            .unwrap());
        assert_eq!(daily.stretch_breaks, 5);
    }

    #[test]
    fn water_undo_decrements_cups_and_hourly_histogram_cleanly() {
        let mut rt = HealthAndCareRuntime::default();
        let mut daily = DailyState::default();
        let now = Local.with_ymd_and_hms(2026, 11, 24, 14, 10, 0).unwrap();
        rt.record_drink(&mut daily, now);
        assert_eq!(daily.water_cups, 1);
        assert_eq!(daily.water_hours[14], 1);
        assert!(rt.undo_drink(&mut daily, now));
        assert_eq!(daily.water_cups, 0);
        assert_eq!(daily.water_hours[14], 0);
        assert!(!rt.undo_drink(&mut daily, now));
    }

    #[test]
    fn health_timers_restore_across_quick_update_restart_without_losing_progress() {
        let settings = Settings::default(); // sedentary=60min, water_interval=60min
        let mut daily = DailyState {
            today: "2026-11-30".into(),
            water_cups: 4,
            stretch_breaks: 2,
            companion_days: 18,
            ..Default::default()
        };
        assert!(daily.sync_health_timers(2400.0, 1800.0, 1_700_000_000, 30.0, true));

        // 1. 模拟热更新重启耗时 20 秒：无缝续接久坐与喝水倒计时，所有今日计数完整保留
        let mut rt = HealthAndCareRuntime::default();
        rt.restore_from_daily(&daily, &settings, 1_700_000_020);
        assert!((rt.sedentary_secs - 2420.0).abs() < 1e-3);
        assert!((rt.water_elapsed_secs - 1820.0).abs() < 1e-3);
        assert_eq!(daily.water_cups, 4);
        assert_eq!(daily.stretch_breaks, 2);
        assert_eq!(daily.companion_days, 18);

        // 2. 模拟离席 30 分钟后重开：久坐计时自动清零，但当日喝水/起身计数不受影响
        let mut rt_away = HealthAndCareRuntime::default();
        rt_away.restore_from_daily(&daily, &settings, 1_700_001_800);
        assert_eq!(rt_away.sedentary_secs, 0.0);
        assert!(rt_away.water_elapsed_secs >= 1800.0);
    }

    #[test]
    fn scheduled_todo_initial_trigger_catchup_window_and_renudge() {
        use crate::config::TodoItem;
        let weather = WeatherPairSnapshot::default();
        let settings = Settings {
            water_enabled: false,
            sedentary_enabled: false,
            offwork_remind_enabled: false,
            weather_alerts_enabled: false,
            quiet_lunch_enabled: true,
            quiet_lunch_start: "12:00".into(),
            quiet_lunch_end: "13:30".into(),
            ..Default::default()
        };

        // 2026-11-27 is Friday
        let t_before = Local.with_ymd_and_hms(2026, 11, 27, 8, 59, 0).unwrap();
        let t_due = Local.with_ymd_and_hms(2026, 11, 27, 9, 0, 0).unwrap();
        let t_mid = Local.with_ymd_and_hms(2026, 11, 27, 9, 10, 0).unwrap();
        let t_renudge = Local.with_ymd_and_hms(2026, 11, 27, 9, 15, 0).unwrap();

        let clock_in = TodoItem::new_scheduled("上班打卡".into(), 0b0001_1111, Some("09:00".into()), true);
        let clock_id = clock_in.id.clone();
        let mut daily = DailyState {
            today: "2026-11-27".into(),
            todos: vec![clock_in],
            ..Default::default()
        };
        let mut rt = HealthAndCareRuntime::default();

        // 08:59 -> 未到点
        assert!(rt.tick(1.0, t_before, false, &settings, &mut daily, &weather).is_empty());

        // 09:00 -> 首次触发 is_renudge = false
        let trigs = rt.tick(1.0, t_due, false, &settings, &mut daily, &weather);
        assert_eq!(trigs.len(), 1);
        assert!(matches!(
            &trigs[0],
            CompanionTrigger::TodoDue {
                todo_id,
                title,
                remind_time,
                nag_until_done: true,
                is_renudge: false,
            } if todo_id == &clock_id && title == "上班打卡" && remind_time == "09:00"
        ));

        // 09:10 -> 不足 15 分钟不重复催办
        assert!(rt.tick(1.0, t_mid, false, &settings, &mut daily, &weather).is_empty());

        // 09:15 -> 满 15 分钟触发温和再提醒 is_renudge = true
        let trigs = rt.tick(1.0, t_renudge, false, &settings, &mut daily, &weather);
        assert_eq!(trigs.len(), 1);
        assert!(matches!(
            &trigs[0],
            CompanionTrigger::TodoDue {
                todo_id,
                is_renudge: true,
                ..
            } if todo_id == &clock_id
        ));

        // 迟到启动补触发：nag_until_done = true 超过 15 分钟仍补触发；nag_until_done = false 超过 15 分钟跳过、15 分钟内触发一次
        let mut late_rt = HealthAndCareRuntime::default();
        let nag_item = TodoItem::new_scheduled("迟到补发".into(), 0, Some("09:00".into()), true);
        let nag_id = nag_item.id.clone();
        let non_nag_late = TodoItem::new_scheduled("已过期单次".into(), 0, Some("09:00".into()), false);
        let non_nag_in_window = TodoItem::new_scheduled("窗口内单次".into(), 0, Some("10:20".into()), false);
        let win_id = non_nag_in_window.id.clone();
        let mut late_daily = DailyState {
            today: "2026-11-27".into(),
            todos: vec![nag_item, non_nag_late, non_nag_in_window],
            ..Default::default()
        };
        let t_late = Local.with_ymd_and_hms(2026, 11, 27, 10, 35, 0).unwrap();
        let late_trigs = late_rt.tick(1.0, t_late, false, &settings, &mut late_daily, &weather);
        let fired: Vec<(&str, bool)> = late_trigs
            .iter()
            .filter_map(|t| match t {
                CompanionTrigger::TodoDue {
                    todo_id,
                    is_renudge,
                    ..
                } => Some((todo_id.as_str(), *is_renudge)),
                _ => None,
            })
            .collect();
        assert_eq!(fired, vec![(nag_id.as_str(), true), (win_id.as_str(), false)]);

        // 15 分钟后仅 nag_until_done 会再提醒，非 nag 项不重复催办
        let t_late_plus = Local.with_ymd_and_hms(2026, 11, 27, 10, 50, 0).unwrap();
        let renudge_trigs = late_rt.tick(1.0, t_late_plus, false, &settings, &mut late_daily, &weather);
        assert_eq!(renudge_trigs.len(), 1);
        assert!(matches!(
            &renudge_trigs[0],
            CompanionTrigger::TodoDue { todo_id, is_renudge: true, .. } if todo_id == &nag_id
        ));
    }

    #[test]
    fn scheduled_todo_respects_focus_lunch_completion_and_dismiss() {
        use crate::config::TodoItem;
        let weather = WeatherPairSnapshot::default();
        let settings = Settings {
            water_enabled: false,
            sedentary_enabled: false,
            offwork_remind_enabled: false,
            weather_alerts_enabled: false,
            quiet_lunch_enabled: true,
            quiet_lunch_start: "12:00".into(),
            quiet_lunch_end: "13:30".into(),
            ..Default::default()
        };
        let item = TodoItem::new_scheduled("交材料".into(), 0b0001_1111, Some("11:50".into()), true);
        let tid = item.id.clone();
        let mut daily = DailyState {
            today: "2026-11-27".into(),
            todos: vec![item],
            ..Default::default()
        };
        let mut rt = HealthAndCareRuntime::default();

        // 11:50 首次触发并写入持久化提醒
        let t0 = Local.with_ymd_and_hms(2026, 11, 27, 11, 50, 0).unwrap();
        assert_eq!(rt.tick(1.0, t0, false, &settings, &mut daily, &weather).len(), 1);
        assert!(reminders::upsert_todo_reminder(
            &mut daily,
            &tid,
            "交材料",
            "11:50",
            t0.timestamp(),
            3600 * 6
        ));

        // 12:10 午休免打扰 -> 不催办
        let t_lunch = Local.with_ymd_and_hms(2026, 11, 27, 12, 10, 0).unwrap();
        assert!(rt.tick(1.0, t_lunch, false, &settings, &mut daily, &weather).is_empty());

        // 13:35 专注中 -> 不催办
        rt.start_focus(25);
        let t_focus = Local.with_ymd_and_hms(2026, 11, 27, 13, 35, 0).unwrap();
        assert!(rt.tick(1.0, t_focus, false, &settings, &mut daily, &weather).is_empty());
        rt.stop_focus();

        // 13:36 专注结束 -> 恢复催办
        let t_after = Local.with_ymd_and_hms(2026, 11, 27, 13, 36, 0).unwrap();
        let trigs = rt.tick(1.0, t_after, false, &settings, &mut daily, &weather);
        assert_eq!(trigs.len(), 1);
        assert!(matches!(&trigs[0], CompanionTrigger::TodoDue { is_renudge: true, .. }));

        // 点击忽略后今日彻底停止催办
        let rem_id = reminders::todo_reminder_id(&tid);
        assert!(reminders::dismiss_reminder_id(&mut daily, &rem_id));
        let t_later = Local.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        assert!(rt.tick(1.0, t_later, false, &settings, &mut daily, &weather).is_empty());

        // 勾选完成后同样彻底停止
        let item2 = TodoItem::new_scheduled("发周报".into(), 0b0001_0000, Some("16:30".into()), true);
        let tid2 = item2.id.clone();
        daily.todos.push(item2);
        let t_fri = Local.with_ymd_and_hms(2026, 11, 27, 16, 30, 0).unwrap();
        assert_eq!(rt.tick(1.0, t_fri, false, &settings, &mut daily, &weather).len(), 1);
        assert_eq!(daily.complete_todo_by_id(&tid2, "2026-11-27").as_deref(), Some("发周报"));
        let t_fri_later = Local.with_ymd_and_hms(2026, 11, 27, 16, 50, 0).unwrap();
        assert!(rt.tick(1.0, t_fri_later, false, &settings, &mut daily, &weather).is_empty());
    }

    #[test]
    fn late_launch_marks_renudge_and_restart_throttles_active_todo_reminders() {
        use crate::config::TodoItem;
        let weather = WeatherPairSnapshot::default();
        let settings = Settings {
            water_enabled: false,
            sedentary_enabled: false,
            offwork_remind_enabled: false,
            weather_alerts_enabled: false,
            quiet_lunch_enabled: false,
            ..Default::default()
        };

        // 1. 14:30 首次启动且 09:00 nag 任务未完成 -> 标记 is_renudge = true（诚实提示“待办还在等你”）
        let clock_in = TodoItem::new_scheduled("上班打卡".into(), 0b0001_1111, Some("09:00".into()), true);
        let clock_id = clock_in.id.clone();
        let mut daily = DailyState {
            today: "2026-11-27".into(),
            todos: vec![clock_in],
            ..Default::default()
        };
        let mut rt_late = HealthAndCareRuntime::default();
        let t_1430 = Local.with_ymd_and_hms(2026, 11, 27, 14, 30, 0).unwrap();
        let trigs = rt_late.tick(1.0, t_1430, false, &settings, &mut daily, &weather);
        assert_eq!(trigs.len(), 1);
        assert!(matches!(
            &trigs[0],
            CompanionTrigger::TodoDue {
                todo_id,
                is_renudge: true,
                ..
            } if todo_id == &clock_id
        ));

        // 写入持久化 Pending 提醒（模拟 14:30 已弹出过提醒）
        assert!(reminders::upsert_todo_reminder(
            &mut daily,
            &clock_id,
            "上班打卡",
            "09:00",
            t_1430.timestamp(),
            3600 * 6,
        ));

        // 2. 14:35 重启应用（距 14:30 不足 15 分钟）-> 续接冷却，不重复弹气泡
        let mut rt_restarted = HealthAndCareRuntime::default();
        let t_1435 = Local.with_ymd_and_hms(2026, 11, 27, 14, 35, 0).unwrap();
        assert!(rt_restarted
            .tick(1.0, t_1435, false, &settings, &mut daily, &weather)
            .is_empty());

        // 3. 14:45（距上次 14:30 满 15 分钟）-> 正常触发下一次温和催办
        let t_1445 = Local.with_ymd_and_hms(2026, 11, 27, 14, 45, 0).unwrap();
        let renudge = rt_restarted.tick(1.0, t_1445, false, &settings, &mut daily, &weather);
        assert_eq!(renudge.len(), 1);
        assert!(matches!(
            &renudge[0],
            CompanionTrigger::TodoDue {
                todo_id,
                is_renudge: true,
                ..
            } if todo_id == &clock_id
        ));

        // 4. note_todo_nudged 显式记录后，15 分钟内不重复催办
        let mut rt_noted = HealthAndCareRuntime::default();
        let t_1500 = Local.with_ymd_and_hms(2026, 11, 27, 15, 0, 0).unwrap();
        rt_noted.note_todo_nudged(&clock_id, t_1500.timestamp());
        let t_1505 = Local.with_ymd_and_hms(2026, 11, 27, 15, 5, 0).unwrap();
        assert!(rt_noted
            .tick(1.0, t_1505, false, &settings, &mut daily, &weather)
            .is_empty());
        let t_1515 = Local.with_ymd_and_hms(2026, 11, 27, 15, 15, 0).unwrap();
        assert_eq!(
            rt_noted
                .tick(1.0, t_1515, false, &settings, &mut daily, &weather)
                .len(),
            1
        );
    }

    #[test]
    fn past_time_guard_mutes_today_and_lunch_or_focus_defers_first_fire_cleanly() {
        use crate::config::TodoItem;
        let weather = WeatherPairSnapshot::default();
        let settings = Settings {
            water_enabled: false,
            sedentary_enabled: false,
            offwork_remind_enabled: false,
            weather_alerts_enabled: false,
            quiet_lunch_enabled: true,
            quiet_lunch_start: "12:00".into(),
            quiet_lunch_end: "13:30".into(),
            ..Default::default()
        };

        // 1. 10:00 新建 09:00 每日待办：今日静音不立刻补弹，次日 09:00 正常触发
        let muted_today = TodoItem::new_scheduled(
            "晨间复盘".into(),
            0b0111_1111,
            Some("09:00".into()),
            true,
        )
        .with_today_past_guard("2026-11-27", 10 * 60);
        let muted_id = muted_today.id.clone();

        // 2. 午休期间 (12:15) 的一次性提醒：午休中静默，13:30 午休结束后 15 分钟内补发一次且不重复
        let lunch_oneshot = TodoItem::new_scheduled(
            "收快递".into(),
            0,
            Some("12:15".into()),
            false,
        );
        let lunch_id = lunch_oneshot.id.clone();

        // 3. 14:00 一次性提醒在专注期间首次触发也被静默，专注结束后 15 分钟窗口内正常弹出
        let focus_oneshot = TodoItem::new_scheduled(
            "打个电话".into(),
            0,
            Some("14:00".into()),
            false,
        );
        let focus_id = focus_oneshot.id.clone();

        let mut daily = DailyState {
            today: "2026-11-27".into(),
            todos: vec![muted_today, lunch_oneshot, focus_oneshot],
            ..Default::default()
        };
        let mut rt = HealthAndCareRuntime::default();

        // 10:05：晨间复盘因今日静音不得弹出
        let t_1005 = Local.with_ymd_and_hms(2026, 11, 27, 10, 5, 0).unwrap();
        assert!(rt.tick(1.0, t_1005, false, &settings, &mut daily, &weather).is_empty());

        // 12:20：午休期间不得弹出
        let t_1220 = Local.with_ymd_and_hms(2026, 11, 27, 12, 20, 0).unwrap();
        assert!(rt.tick(1.0, t_1220, false, &settings, &mut daily, &weather).is_empty());

        // 13:31：午休刚结束 -> 补发 12:15 一次性提醒，且之后不再重复
        let t_1331 = Local.with_ymd_and_hms(2026, 11, 27, 13, 31, 0).unwrap();
        let after_lunch = rt.tick(1.0, t_1331, false, &settings, &mut daily, &weather);
        assert_eq!(after_lunch.len(), 1);
        assert!(matches!(
            &after_lunch[0],
            CompanionTrigger::TodoDue { todo_id, is_renudge: false, .. } if todo_id == &lunch_id
        ));
        let t_1340 = Local.with_ymd_and_hms(2026, 11, 27, 13, 40, 0).unwrap();
        assert!(rt.tick(1.0, t_1340, false, &settings, &mut daily, &weather).is_empty());

        // 14:00：专注期间首次触发也被静默；14:05 结束专注后正常触发
        rt.start_focus(25);
        let t_1400 = Local.with_ymd_and_hms(2026, 11, 27, 14, 0, 0).unwrap();
        assert!(rt.tick(1.0, t_1400, false, &settings, &mut daily, &weather).is_empty());
        rt.stop_focus();
        let t_1405 = Local.with_ymd_and_hms(2026, 11, 27, 14, 5, 0).unwrap();
        let after_focus = rt.tick(1.0, t_1405, false, &settings, &mut daily, &weather);
        assert_eq!(after_focus.len(), 1);
        assert!(matches!(
            &after_focus[0],
            CompanionTrigger::TodoDue { todo_id, .. } if todo_id == &focus_id
        ));

        // 次日 09:00：晨间复盘恢复正常触发
        let t_next_day = Local.with_ymd_and_hms(2026, 11, 28, 9, 0, 0).unwrap();
        let next_trigs = rt.tick(1.0, t_next_day, false, &settings, &mut daily, &weather);
        assert_eq!(next_trigs.len(), 1);
        assert!(matches!(
            &next_trigs[0],
            CompanionTrigger::TodoDue { todo_id, is_renudge: false, .. } if todo_id == &muted_id
        ));
    }

    #[test]
    fn fired_todo_slot_prevents_duplicate_reminder_after_restart_and_past_due_archives_without_firing() {
        use crate::config::TodoItem;

        let settings = Settings {
            quiet_lunch_enabled: false,
            ..Default::default()
        };
        let weather = WeatherPairSnapshot::default();

        let mut dated_today = TodoItem::new_scheduled("今天 10:00 开会".into(), 0, Some("10:00".into()), false);
        dated_today.due_date = Some("2026-12-07".into());
        let today_id = dated_today.id.clone();

        let mut dated_yesterday = TodoItem::new_scheduled("昨天未做事项".into(), 0, Some("10:00".into()), false);
        dated_yesterday.due_date = Some("2026-12-06".into());

        let mut daily = DailyState {
            today: "2026-12-07".into(),
            todos: vec![dated_today, dated_yesterday],
            ..Default::default()
        };

        // 1. First runtime fires today's 10:00 todo at 10:02; yesterday's past-due todo does NOT fire stale alarm
        let mut rt1 = HealthAndCareRuntime::default();
        let t_1002 = Local.with_ymd_and_hms(2026, 12, 7, 10, 2, 0).unwrap();
        let trigs = rt1.tick(1.0, t_1002, false, &settings, &mut daily, &weather);
        assert_eq!(trigs.len(), 1);
        assert!(matches!(&trigs[0], CompanionTrigger::TodoDue { todo_id, .. } if todo_id == &today_id));

        // Simulate persisting the fired slot (as triggers_and_bubbles.rs does on firing)
        assert!(daily.record_fired_todo_slot(&today_id, "2026-12-07", "10:00"));

        // 2. Simulate app restart / wake from sleep at 10:08 with fresh runtime & cleared ephemeral reminders
        daily.reminders.clear();
        let mut rt2 = HealthAndCareRuntime::default();
        let t_1008 = Local.with_ymd_and_hms(2026, 12, 7, 10, 8, 0).unwrap();
        let after_restart = rt2.tick(1.0, t_1008, false, &settings, &mut daily, &weather);
        assert!(
            after_restart.is_empty(),
            "persisted fired_todo_slot must prevent duplicate chime after restart/sleep"
        );
    }
}
