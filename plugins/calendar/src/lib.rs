//! 独立日程与会议提醒服务：
//! - 支持小兜本机日程（`%APPDATA%\Pawkit\local-calendar.json`）、本地 `.ics` 文件、只读 ICS 订阅链接与 CalDAV 办公日历同步；
//! - 显式暴露连接/鉴权状态（`Disabled` / `Unconfigured` / `ConnectedLocal` / `ConnectedFeed` / `AuthRequired` / `Error`）；
//! - 提供「下一场安排」摘要与会议前提醒触发器，凭据仅存于 Windows 凭据管理器，绝不落盘密码；
//! - 功能或联网关闭时后台线程完全休眠，0 网络请求、0 空转。

pub mod caldav;
pub mod local_create;

pub use caldav::{CalDavAccountConfig, CalDavError, CalDavProvider};
pub use local_create::{
    compute_calendar_params_hash, create_local_event_at, format_event_receipt_summary,
    format_event_receipt_summary_for_event, load_local_json_events_at, remove_local_event_at,
    save_local_json_events_at, undo_external_local_event_at, zh_weekday, CalendarDeletionTombstone,
    CalendarOriginKey, CreateLocalEventError, CreateLocalEventOutcome, CreateLocalEventRequest,
    UndoLocalCalendarOutcome,
};

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_ICS_BYTES: usize = 4 * 1024 * 1024;
const FEED_SYNC_SECS: u64 = 300;
const MAX_NOTIFIED_KEYS: usize = 256;

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "calendar".into(),
        name: "日历与会议".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "本机日程、本地 .ics 与只读日历订阅同步，提供下一场安排胶囊与会前提醒"
            .into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::Efficiency,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: false,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "calendar".into(),
            "meeting".into(),
            "ics".into(),
            "日历".into(),
            "日程".into(),
            "会议".into(),
        ],
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarConfig {
    pub enabled: bool,
    pub network_enabled: bool,
    pub local_ics_path: String,
    pub ics_url: String,
    pub remind_mins: u32,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            network_enabled: false,
            local_ics_path: String::new(),
            ics_url: String::new(),
            remind_mins: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarConnectionStatus {
    #[default]
    Disabled,
    Unconfigured,
    ConnectedLocal,
    ConnectedFeed,
    Syncing,
    AuthRequired,
    Error,
}

impl CalendarConnectionStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "日程已关闭",
            Self::Unconfigured => "未配置日程源",
            Self::ConnectedLocal => "已加载本地日程",
            Self::ConnectedFeed => "已同步订阅源",
            Self::Syncing => "正在同步日程…",
            Self::AuthRequired => "订阅源需要认证",
            Self::Error => "日程同步失败",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalendarSource {
    LocalJson,
    LocalIcs,
    SubscribedIcs,
    CalDav,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeetingProvider {
    #[default]
    General,
    TencentMeeting,
}

impl MeetingProvider {
    fn from_invite(fields: &[&str]) -> Self {
        static TENCENT_INVITE: OnceLock<regex::Regex> = OnceLock::new();
        let pattern = TENCENT_INVITE.get_or_init(|| {
            regex::Regex::new(
                r#"(?i)(?:^|[\s<>"'(\[：:【，])https://meeting\.tencent\.com/(?:dm/[a-z0-9_-]+|pmi-detail\.html\?pmi_code=[0-9]+)(?:$|[\s<>"')\]】。，&#?])"#,
            )
            .expect("valid Tencent Meeting invite pattern")
        });
        if fields.iter().any(|field| pattern.is_match(field)) {
            Self::TencentMeeting
        } else {
            Self::General
        }
    }
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

/// 单条日程的提醒模式（完整覆盖「继承默认 / 关闭不提醒 / 准时 / 提前 N 分钟」四种语义）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalendarReminderChoice {
    /// 未单独指定，继承全局默认提前分钟数（`reminder_mins: None, remind_at_start: false`）。
    #[default]
    InheritDefault,
    /// 显式关闭提醒（`reminder_mins: Some(0), remind_at_start: false`，兼容外部接口 `0 = 关闭`）。
    Disabled,
    /// 准时到点提醒（`reminder_mins: Some(0), remind_at_start: true`）。
    OnTime,
    /// 提前指定分钟提醒（`1..=120`）。
    BeforeMinutes(u32),
}

impl CalendarReminderChoice {
    pub fn from_fields(reminder_mins: Option<u32>, remind_at_start: bool) -> Self {
        if remind_at_start {
            Self::OnTime
        } else {
            match reminder_mins {
                None => Self::InheritDefault,
                Some(0) => Self::Disabled,
                Some(m) => Self::BeforeMinutes(m.min(120)),
            }
        }
    }

    pub fn into_fields(self) -> (Option<u32>, bool) {
        match self {
            Self::InheritDefault => (None, false),
            Self::Disabled => (Some(0), false),
            Self::OnTime | Self::BeforeMinutes(0) => (Some(0), true),
            Self::BeforeMinutes(m) => (Some(m.min(120)), false),
        }
    }

    /// 解析实际提前触发的分钟数：`None` 表示不触发，`Some(0)` 表示准时触发，`Some(m)` 表示提前 `m` 分钟触发。
    pub fn effective_lead_mins(self, all_day: bool, default_remind_mins: u32) -> Option<u32> {
        if all_day {
            return None;
        }
        match self {
            Self::InheritDefault => {
                (default_remind_mins > 0).then_some(default_remind_mins.min(120))
            }
            Self::Disabled => None,
            Self::OnTime | Self::BeforeMinutes(0) => Some(0),
            Self::BeforeMinutes(m) => Some(m.min(120)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub uid: String,
    pub title: String,
    pub start_unix: i64,
    pub end_unix: Option<i64>,
    pub all_day: bool,
    pub location: String,
    pub source: CalendarSource,
    pub reminder_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub remind_at_start: bool,
    #[serde(default)]
    pub meeting_provider: MeetingProvider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_key: Option<CalendarOriginKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_modified: bool,
}

impl CalendarEvent {
    pub fn reminder_choice(&self) -> CalendarReminderChoice {
        CalendarReminderChoice::from_fields(self.reminder_mins, self.remind_at_start)
    }

    pub fn set_reminder_choice(&mut self, choice: CalendarReminderChoice) {
        let (mins, at_start) = choice.into_fields();
        self.reminder_mins = mins;
        self.remind_at_start = at_start;
    }

    pub fn effective_reminder_lead_mins(&self, default_remind_mins: u32) -> Option<u32> {
        self.reminder_choice()
            .effective_lead_mins(self.all_day, default_remind_mins)
    }
    pub fn meeting_provider(&self) -> MeetingProvider {
        if self.meeting_provider == MeetingProvider::General {
            MeetingProvider::from_invite(&[&self.location, &self.title])
        } else {
            self.meeting_provider
        }
    }

    pub fn time_label(&self) -> String {
        let Some(dt) = chrono::DateTime::from_timestamp(self.start_unix, 0) else {
            return String::new();
        };
        let local = dt.with_timezone(&Local);
        if self.all_day {
            local.format("%m-%d 全天").to_string()
        } else {
            local.format("%m-%d %H:%M").to_string()
        }
    }

    pub fn short_time(&self) -> String {
        if self.all_day {
            return "全天".into();
        }
        chrono::DateTime::from_timestamp(self.start_unix, 0)
            .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_default()
    }

    pub fn is_ongoing(&self, now_unix: i64) -> bool {
        let end = self.end_unix.unwrap_or(self.start_unix + 1800);
        now_unix >= self.start_unix && now_unix < end
    }

    pub fn summary_line(&self, now_unix: i64) -> String {
        let diff_mins = (self.start_unix - now_unix) / 60;
        if self.is_ongoing(now_unix) && !self.all_day {
            format!("进行中 · {}", self.title)
        } else if self.all_day {
            format!("{} · {}", self.time_label(), self.title)
        } else if (0..=60).contains(&diff_mins) {
            if diff_mins <= 0 {
                format!("即将开始 · {}", self.title)
            } else {
                format!("{} · {}（{} 分钟后）", self.short_time(), self.title, diff_mins)
            }
        } else {
            format!("{} · {}", self.time_label(), self.title)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CalendarSnapshot {
    pub status: CalendarConnectionStatus,
    pub status_message: String,
    pub events: Vec<CalendarEvent>,
    pub updated_at: Option<String>,
    pub last_error: Option<String>,
}

impl CalendarSnapshot {
    /// 返回当前正在进行中的非全天日程。
    pub fn ongoing_event(&self, now_unix: i64) -> Option<&CalendarEvent> {
        self.events
            .iter()
            .filter(|ev| !ev.all_day && ev.is_ongoing(now_unix))
            .min_by_key(|ev| ev.start_unix)
    }

    /// 返回当前进行中（非全天）或下一场即将开始的日程。
    pub fn next_event(&self, now_unix: i64) -> Option<&CalendarEvent> {
        if let Some(cur) = self.ongoing_event(now_unix) {
            return Some(cur);
        }
        self.events
            .iter()
            .filter(|ev| ev.start_unix >= now_unix || (ev.all_day && ev.is_ongoing(now_unix)))
            .min_by_key(|ev| ev.start_unix)
    }

    pub fn upcoming_events(&self, now_unix: i64, limit: usize) -> Vec<&CalendarEvent> {
        let mut list: Vec<&CalendarEvent> = self
            .events
            .iter()
            .filter(|ev| {
                let end = ev.end_unix.unwrap_or(ev.start_unix + 1800);
                end >= now_unix
            })
            .collect();
        list.sort_by_key(|ev| ev.start_unix);
        list.truncate(limit);
        list
    }

    pub fn next_event_summary(&self, now_unix: i64) -> Option<String> {
        self.next_event(now_unix).map(|e| e.summary_line(now_unix))
    }
}

// ==================== 月历网格与跨天日程纯函数 ====================

pub fn month_start(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date)
}

pub fn shift_month(month: NaiveDate, delta_months: i32) -> NaiveDate {
    let base = month_start(month);
    let total = base.year() * 12 + (base.month() as i32 - 1) + delta_months;
    let year = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u32;
    NaiveDate::from_ymd_opt(year, m, 1).unwrap_or(base)
}

pub fn month_grid(month: NaiveDate) -> [NaiveDate; 42] {
    let first = month_start(month);
    let start = first - ChronoDuration::days(first.weekday().num_days_from_monday() as i64);
    std::array::from_fn(|i| start + ChronoDuration::days(i as i64))
}

pub fn event_days(ev: &CalendarEvent) -> Option<(NaiveDate, NaiveDate)> {
    let start = chrono::DateTime::from_timestamp(ev.start_unix, 0)?
        .with_timezone(&Local)
        .date_naive();
    let last = ev
        .end_unix
        .map(|e| (e - 1).max(ev.start_unix))
        .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
        .map(|dt| dt.with_timezone(&Local).date_naive())
        .unwrap_or(start);
    Some((start, last.max(start)))
}

pub fn occurs_on(ev: &CalendarEvent, day: NaiveDate) -> bool {
    let Some((start, last)) = event_days(ev) else {
        return false;
    };
    start <= day && day <= last
}

pub fn events_on_day<'a>(events: &'a [CalendarEvent], day: NaiveDate) -> Vec<&'a CalendarEvent> {
    let mut list: Vec<&'a CalendarEvent> =
        events.iter().filter(|ev| occurs_on(ev, day)).collect();
    list.sort_by(|a, b| {
        (!a.all_day, a.start_unix, &a.title, &a.uid).cmp(&(
            !b.all_day,
            b.start_unix,
            &b.title,
            &b.uid,
        ))
    });
    list
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarMeetingReminder {
    pub uid: String,
    pub dedup_key: String,
    pub title: String,
    pub start_unix: i64,
    pub mins_left: i64,
    pub location: String,
    pub time_label: String,
    pub meeting_provider: MeetingProvider,
}

// ==================== 本机日程存储（独立隔离目录） ====================

fn local_calendar_path() -> PathBuf {
    pawkit_core::fs_util::config_dir().join("local-calendar.json")
}

pub fn load_local_json_events() -> Result<Vec<CalendarEvent>, String> {
    local_create::load_local_json_events_at(&local_calendar_path())
}

pub fn save_local_json_events(events: &[CalendarEvent]) -> Result<(), String> {
    local_create::save_local_json_events_at(&local_calendar_path(), events)
}

// ==================== ICS 解析与重复日程展开 ====================

/// 校验远程 ICS 订阅链接：仅允许 `https://` 或本机回环 `http://localhost` / `http://127.0.0.1`，禁止内嵌明文凭据。
pub fn validate_ics_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("订阅链接为空".into());
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("webcal://") {
        format!("https://{rest}")
    } else {
        trimmed.to_string()
    };
    let rest = if let Some(r) = normalized.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = normalized.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("仅支持 https:// 或 webcal:// 订阅链接".into());
    };
    let authority = rest.1.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("订阅链接无效或包含明文账号信息".into());
    }
    if !rest.0 {
        let host = authority.split(':').next().unwrap_or("");
        if host != "localhost" && host != "127.0.0.1" {
            return Err("远程订阅仅支持 HTTPS 加密链接".into());
        }
    }
    Ok(normalized)
}

/// 从 ICS 文本解析日程事件，并在 `[window_lo, window_hi]` 窗口内展开简单 RRULE（DAILY/WEEKLY/MONTHLY/YEARLY）。
pub fn parse_ics_events(
    ics: &str,
    source: CalendarSource,
    window_lo_unix: i64,
    window_hi_unix: i64,
) -> Result<Vec<CalendarEvent>, String> {
    if ics.len() > MAX_ICS_BYTES {
        return Err("日历文件超过 4MB 上限".into());
    }
    let unfolded = unfold_ical_lines(ics);
    if !unfolded
        .iter()
        .any(|l| l.eq_ignore_ascii_case("BEGIN:VCALENDAR") || l.eq_ignore_ascii_case("BEGIN:VEVENT"))
    {
        return Err("不是有效的 .ics 日历内容".into());
    }

    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut in_event = false;
    let mut nested = 0usize;
    let mut method_cancel = false;
    let mut fields: Vec<(String, String, Option<String>)> = Vec::new();

    for line in unfolded {
        let up = line.to_ascii_uppercase();
        if up == "BEGIN:VCALENDAR" {
            method_cancel = false;
            continue;
        }
        if !in_event && up == "METHOD:CANCEL" {
            method_cancel = true;
            continue;
        }
        if up == "BEGIN:VEVENT" {
            in_event = true;
            nested = 0;
            fields.clear();
            continue;
        }
        if up == "END:VEVENT" {
            if in_event && !method_cancel {
                for ev in expand_vevent(&fields, source, window_lo_unix, window_hi_unix) {
                    let key = format!("{}|{}", ev.uid, ev.start_unix);
                    if seen.insert(key) {
                        out.push(ev);
                    }
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        if up.starts_with("BEGIN:") {
            nested += 1;
            continue;
        }
        if up.starts_with("END:") {
            nested = nested.saturating_sub(1);
            continue;
        }
        if nested > 0 {
            continue;
        }
        let Some((head, val)) = line.split_once(':') else {
            continue;
        };
        let mut parts = head.split(';');
        let prop = parts.next().unwrap_or("").trim().to_ascii_uppercase();
        let tzid = parts.find_map(|p| {
            let (k, v) = p.split_once('=')?;
            if k.trim().eq_ignore_ascii_case("TZID") {
                Some(v.trim().trim_matches('"').to_string())
            } else {
                None
            }
        });
        fields.push((prop, val.trim().to_string(), tzid));
    }

    out.sort_by_key(|e| e.start_unix);
    Ok(out)
}

fn unfold_ical_lines(raw: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let line = line.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t')) && !lines.is_empty() {
            if let Some(last) = lines.last_mut() {
                last.push_str(&line[1..]);
            }
        } else {
            lines.push(line.to_string());
        }
    }
    lines
}

fn parse_ical_datetime(val: &str, tzid: Option<&str>) -> Option<(i64, bool)> {
    if let Some(utc_s) = val.strip_suffix('Z') {
        let naive = NaiveDateTime::parse_from_str(utc_s, "%Y%m%dT%H%M%S").ok()?;
        return Some((naive.and_utc().timestamp(), false));
    }
    if !val.contains('T') {
        let d = NaiveDate::parse_from_str(val, "%Y%m%d").ok()?;
        let dt = d.and_hms_opt(0, 0, 0)?.and_local_timezone(Local).earliest()?;
        return Some((dt.timestamp(), true));
    }
    let naive = NaiveDateTime::parse_from_str(val, "%Y%m%dT%H%M%S").ok()?;
    if let Some(tz_name) = tzid {
        if let Ok(zone) = tz_name.parse::<chrono_tz::Tz>() {
            if let Some(dt) = zone.from_local_datetime(&naive).earliest() {
                return Some((dt.timestamp(), false));
            }
        }
    }
    let dt = Local.from_local_datetime(&naive).earliest()?;
    Some((dt.timestamp(), false))
}

fn ics_unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

fn expand_vevent(
    fields: &[(String, String, Option<String>)],
    source: CalendarSource,
    window_lo_unix: i64,
    window_hi_unix: i64,
) -> Vec<CalendarEvent> {
    let get = |name: &str| {
        fields
            .iter()
            .find(|(k, _, _)| k == name)
            .map(|(_, v, tz)| (v.as_str(), tz.as_deref()))
    };
    if get("STATUS").is_some_and(|(v, _)| v.eq_ignore_ascii_case("CANCELLED")) {
        return Vec::new();
    }
    let Some((dtstart_val, dtstart_tz)) = get("DTSTART") else {
        return Vec::new();
    };
    let Some((base_start, all_day)) = parse_ical_datetime(dtstart_val, dtstart_tz) else {
        return Vec::new();
    };
    let base_end = get("DTEND")
        .and_then(|(v, tz)| parse_ical_datetime(v, tz))
        .map(|(ts, _)| ts)
        .filter(|ts| *ts > base_start)
        .or_else(|| {
            all_day.then(|| {
                chrono::DateTime::from_timestamp(base_start, 0)
                    .and_then(|dt| dt.with_timezone(&Local).date_naive().succ_opt())
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .and_then(|n| n.and_local_timezone(Local).earliest())
                    .map(|dt| dt.timestamp())
            })?
        });
    let duration = base_end.map(|e| e - base_start).unwrap_or(1800);
    let title = get("SUMMARY")
        .map(|(v, _)| ics_unescape(v))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "日程安排".to_string());
    let location = get("LOCATION")
        .map(|(v, _)| ics_unescape(v))
        .unwrap_or_default();
    let uid = get("UID")
        .map(|(v, _)| v.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("ics-{base_start}-{title}"));

    let mut exdates: HashSet<i64> = HashSet::new();
    for (k, v, tz) in fields {
        if k == "EXDATE" {
            for part in v.split(',') {
                if let Some((ts, _)) = parse_ical_datetime(part.trim(), tz.as_deref()) {
                    exdates.insert(ts);
                }
            }
        }
    }

    let description = get("DESCRIPTION").map(|(v, _)| ics_unescape(v)).unwrap_or_default();
    let url = get("URL").map(|(v, _)| v).unwrap_or_default();
    let meeting_provider = MeetingProvider::from_invite(&[url, &location, &description, &title]);
    let make_event = |start_unix: i64| CalendarEvent {
        uid: uid.clone(),
        title: title.clone(),
        start_unix,
        end_unix: base_end.map(|_| start_unix + duration),
        all_day,
        location: location.clone(),
        source,
        reminder_mins: None,
        remind_at_start: false,
        meeting_provider,
        origin_key: None,
        created_by: None,
        user_modified: false,
    };

    let Some((rrule_str, _)) = get("RRULE") else {
        if !exdates.contains(&base_start)
            && base_start < window_hi_unix
            && base_start + duration > window_lo_unix
        {
            return vec![make_event(base_start)];
        }
        return Vec::new();
    };

    // 简单安全的 RRULE 展开（DAILY / WEEKLY[含 BYDAY] / MONTHLY / YEARLY）
    let mut freq = "";
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until_unix: Option<i64> = None;
    let mut byday: Vec<chrono::Weekday> = Vec::new();
    for part in rrule_str.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => freq = v.trim(),
            "INTERVAL" => interval = v.trim().parse::<i64>().unwrap_or(1).clamp(1, 365),
            "COUNT" => count = v.trim().parse::<usize>().ok().map(|c| c.min(2000)),
            "UNTIL" => until_unix = parse_ical_datetime(v.trim(), None).map(|(t, _)| t),
            "BYDAY" => byday = parse_rrule_byday(v),
            _ => {}
        }
    }

    let mut out = Vec::new();
    let Some(base_dt) = chrono::DateTime::from_timestamp(base_start, 0)
        .map(|d| d.with_timezone(&Local))
    else {
        return out;
    };

    if freq.eq_ignore_ascii_case("WEEKLY") && !byday.is_empty() {
        const MAX_OCCURRENCES: usize = 2000;
        let base_naive = base_dt.naive_local();
        let base_date = base_naive.date();
        let base_time = base_naive.time();
        let base_offset = i64::from(base_date.weekday().num_days_from_monday());
        let Some(mut week_monday) =
            base_date.checked_sub_signed(ChronoDuration::days(base_offset))
        else {
            return out;
        };
        let mut generated = 0usize;
        'weeks: for _ in 0..=MAX_OCCURRENCES {
            for &wd in &byday {
                let Some(cand_date) = week_monday.checked_add_signed(ChronoDuration::days(
                    i64::from(wd.num_days_from_monday()),
                )) else {
                    break 'weeks;
                };
                let cand_dt = cand_date
                    .and_time(base_time)
                    .and_local_timezone(Local)
                    .earliest()
                    .unwrap_or_else(|| base_dt + cand_date.signed_duration_since(base_date));
                let ts = cand_dt.timestamp();
                if ts < base_start {
                    continue;
                }
                if generated >= MAX_OCCURRENCES || count.is_some_and(|max_c| generated >= max_c) {
                    break 'weeks;
                }
                if let Some(u) = until_unix {
                    if ts > u {
                        break 'weeks;
                    }
                }
                if ts >= window_hi_unix {
                    break 'weeks;
                }
                generated += 1;
                if !exdates.contains(&ts) && ts + duration > window_lo_unix {
                    out.push(make_event(ts));
                }
            }
            let Some(next_monday) =
                week_monday.checked_add_signed(ChronoDuration::weeks(interval))
            else {
                break;
            };
            if next_monday <= week_monday {
                break;
            }
            week_monday = next_monday;
        }
        return out;
    }

    let mut cur_dt = base_dt;
    for idx in 0..2000usize {
        if let Some(max_c) = count {
            if idx >= max_c {
                break;
            }
        }
        let ts = cur_dt.timestamp();
        if let Some(u) = until_unix {
            if ts > u {
                break;
            }
        }
        if ts >= window_hi_unix {
            break;
        }
        if !exdates.contains(&ts) && ts + duration > window_lo_unix {
            out.push(make_event(ts));
        }
        let next = match freq.to_ascii_uppercase().as_str() {
            "DAILY" => cur_dt + ChronoDuration::days(interval),
            "WEEKLY" => cur_dt + ChronoDuration::weeks(interval),
            "MONTHLY" => advance_months(cur_dt, interval as u32),
            "YEARLY" => advance_months(cur_dt, (interval * 12) as u32),
            _ => break,
        };
        if next <= cur_dt {
            break;
        }
        cur_dt = next;
    }
    out
}

fn parse_rrule_weekday(token: &str) -> Option<chrono::Weekday> {
    let upper = token.trim().to_ascii_uppercase();
    let rest = upper.trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
    let prefix = &upper[..upper.len() - rest.len()];
    if !prefix.is_empty() {
        let digits = prefix
            .strip_prefix('+')
            .or_else(|| prefix.strip_prefix('-'))
            .unwrap_or(prefix);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    match rest {
        "MO" => Some(chrono::Weekday::Mon),
        "TU" => Some(chrono::Weekday::Tue),
        "WE" => Some(chrono::Weekday::Wed),
        "TH" => Some(chrono::Weekday::Thu),
        "FR" => Some(chrono::Weekday::Fri),
        "SA" => Some(chrono::Weekday::Sat),
        "SU" => Some(chrono::Weekday::Sun),
        _ => None,
    }
}

fn parse_rrule_byday(raw: &str) -> Vec<chrono::Weekday> {
    let mut days: Vec<chrono::Weekday> = raw.split(',').filter_map(parse_rrule_weekday).collect();
    days.sort_by_key(|d| d.num_days_from_monday());
    days.dedup();
    days
}

fn advance_months(dt: chrono::DateTime<Local>, months: u32) -> chrono::DateTime<Local> {
    let naive = dt.naive_local();
    let total_months = naive.year() * 12 + (naive.month() as i32 - 1) + months as i32;
    let year = total_months.div_euclid(12);
    let month = (total_months.rem_euclid(12) + 1) as u32;
    let day = naive.day().min(days_in_month(year, month));
    NaiveDate::from_ymd_opt(year, month, day)
        .and_then(|d| d.and_time(naive.time()).and_local_timezone(Local).earliest())
        .unwrap_or(dt + ChronoDuration::days(30 * months as i64))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next_month
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

// ==================== 后台日程服务 ====================

type ActiveServiceList = Mutex<Vec<(u64, Sender<CalendarCmd>)>>;

static NEXT_SERVICE_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_SERVICES: OnceLock<ActiveServiceList> = OnceLock::new();

fn register_service_sender(id: u64, tx: Sender<CalendarCmd>) {
    let list = ACTIVE_SERVICES.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = list.lock() {
        guard.push((id, tx));
    }
}

fn unregister_service_sender(id: u64) {
    let Some(list) = ACTIVE_SERVICES.get() else {
        return;
    };
    if let Ok(mut guard) = list.lock() {
        guard.retain(|(entry_id, _)| *entry_id != id);
    }
}

/// 当设置页保存或断开 CalDAV 账号后调用，立即唤醒后台日历服务执行一次同步。
pub fn notify_caldav_config_changed() {
    let Some(list) = ACTIVE_SERVICES.get() else {
        return;
    };
    if let Ok(mut guard) = list.lock() {
        guard.retain(|(_, tx)| tx.send(CalendarCmd::RefreshNow).is_ok());
    }
}

fn has_network_source(cfg: &CalendarConfig) -> bool {
    cfg.network_enabled
        && (!cfg.ics_url.trim().is_empty() || caldav::is_configured_and_enabled())
}

fn prune_notified_keys(notified: &mut HashSet<String>, events: &[CalendarEvent], now_unix: i64) {
    if notified.is_empty() {
        return;
    }
    let active: HashSet<String> = events
        .iter()
        .filter(|ev| !ev.all_day && ev.start_unix >= now_unix - 3600)
        .map(|ev| format!("cal:{}|{}", ev.uid, ev.start_unix))
        .collect();
    notified.retain(|k| active.contains(k));
    if notified.len() > MAX_NOTIFIED_KEYS {
        let mut by_ts: Vec<(i64, String)> = notified
            .iter()
            .map(|k| {
                let ts = k
                    .rsplit_once('|')
                    .and_then(|(_, s)| s.parse::<i64>().ok())
                    .unwrap_or(i64::MIN);
                (ts, k.clone())
            })
            .collect();
        by_ts.sort_by_key(|(ts, _)| *ts);
        let drop_count = by_ts.len() - MAX_NOTIFIED_KEYS;
        for (_, key) in by_ts.into_iter().take(drop_count) {
            notified.remove(&key);
        }
    }
}

enum CalendarCmd {
    Config(CalendarConfig),
    RefreshNow,
    Shutdown,
}

static LOCAL_CALENDAR_IO_LOCK: Mutex<()> = Mutex::new(());

pub struct CalendarService {
    id: u64,
    shared: Arc<Mutex<Arc<CalendarSnapshot>>>,
    current_cfg: Mutex<CalendarConfig>,
    cmd_tx: Sender<CalendarCmd>,
    notified_keys: Arc<Mutex<HashSet<String>>>,
    network_requests: Arc<AtomicU64>,
    poll_cycles: Arc<AtomicU64>,
}

impl Drop for CalendarService {
    fn drop(&mut self) {
        unregister_service_sender(self.id);
        let _ = self.cmd_tx.send(CalendarCmd::Shutdown);
    }
}

impl CalendarService {
    pub fn start(on_update: impl Fn() + Send + 'static) -> Self {
        let id = NEXT_SERVICE_ID.fetch_add(1, Ordering::Relaxed);
        let shared = Arc::new(Mutex::new(Arc::new(CalendarSnapshot {
            status: CalendarConnectionStatus::Disabled,
            status_message: "日程已关闭".into(),
            ..Default::default()
        })));
        let shared_bg = shared.clone();
        let (tx, rx) = mpsc::channel::<CalendarCmd>();
        register_service_sender(id, tx.clone());
        let notified_keys = Arc::new(Mutex::new(HashSet::new()));
        let notified_bg = notified_keys.clone();
        let network_requests = Arc::new(AtomicU64::new(0));
        let net_bg = network_requests.clone();
        let poll_cycles = Arc::new(AtomicU64::new(0));
        let cycles_bg = poll_cycles.clone();

        std::thread::Builder::new()
            .name("pawkit-calendar".into())
            .spawn(move || {
                let mut cfg = CalendarConfig::default();
                let mut next_sync: Option<Instant> = None;

                loop {
                    cycles_bg.fetch_add(1, Ordering::Relaxed);
                    let cmd = match next_sync {
                        Some(at) if cfg.enabled && has_network_source(&cfg) => {
                            let wait = at.saturating_duration_since(Instant::now());
                            match rx.recv_timeout(wait) {
                                Ok(c) => Some(c),
                                Err(RecvTimeoutError::Timeout) => None,
                                Err(RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        _ => match rx.recv() {
                            Ok(c) => Some(c),
                            Err(_) => break,
                        },
                    };

                    let mut should_sync = false;
                    let mut shutdown = false;
                    if let Some(first) = cmd {
                        let mut handle = |c: CalendarCmd| match c {
                            CalendarCmd::Config(new_cfg) => {
                                if new_cfg != cfg {
                                    cfg = new_cfg;
                                    should_sync = true;
                                }
                            }
                            CalendarCmd::RefreshNow => {
                                should_sync = true;
                            }
                            CalendarCmd::Shutdown => {
                                shutdown = true;
                            }
                        };
                        handle(first);
                        while let Ok(more) = rx.try_recv() {
                            handle(more);
                        }
                        if shutdown {
                            break;
                        }
                        if !should_sync {
                            continue;
                        }
                    }

                    if !cfg.enabled {
                        next_sync = None;
                        if let Ok(mut notified) = notified_bg.lock() {
                            notified.clear();
                        }
                        if let Ok(mut g) = shared_bg.lock() {
                            *g = Arc::new(CalendarSnapshot {
                                status: CalendarConnectionStatus::Disabled,
                                status_message: "日程已关闭".into(),
                                events: Vec::new(),
                                updated_at: None,
                                last_error: None,
                            });
                        }
                        on_update();
                        continue;
                    }

                    let snap = sync_calendar_once(&cfg, &net_bg);
                    if let Ok(mut notified) = notified_bg.lock() {
                        prune_notified_keys(&mut notified, &snap.events, Local::now().timestamp());
                    }
                    if let Ok(mut g) = shared_bg.lock() {
                        *g = Arc::new(snap);
                    }
                    on_update();

                    next_sync = if has_network_source(&cfg) {
                        Some(Instant::now() + Duration::from_secs(FEED_SYNC_SECS))
                    } else {
                        None
                    };
                }
            })
            .ok();

        Self {
            id,
            shared,
            current_cfg: Mutex::new(CalendarConfig::default()),
            cmd_tx: tx,
            notified_keys,
            network_requests,
            poll_cycles,
        }
    }

    pub fn sync_config(&self, cfg: CalendarConfig) {
        if let Ok(mut guard) = self.current_cfg.lock() {
            *guard = cfg.clone();
        }
        let _ = self.cmd_tx.send(CalendarCmd::Config(cfg));
    }

    pub fn refresh_now(&self) {
        let _ = self.cmd_tx.send(CalendarCmd::RefreshNow);
    }

    fn apply_local_events_immediate(&self, local_events: &[CalendarEvent]) {
        let enabled = self
            .current_cfg
            .lock()
            .map(|c| c.enabled)
            .unwrap_or(false);
        if !enabled {
            return;
        }
        let now_dt = Local::now();
        let window_lo = (now_dt - ChronoDuration::days(180)).timestamp();
        let window_hi = (now_dt + ChronoDuration::days(370)).timestamp();
        let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let prev = (**guard).clone();
        let mut merged: Vec<CalendarEvent> = prev
            .events
            .into_iter()
            .filter(|ev| ev.source != CalendarSource::LocalJson)
            .collect();
        let mut seen: HashSet<String> = merged
            .iter()
            .map(|ev| format!("{}|{}", ev.uid, ev.start_unix))
            .collect();
        for ev in local_events {
            if ev.end_unix.unwrap_or(ev.start_unix + 1800) >= window_lo
                && ev.start_unix < window_hi
                && seen.insert(format!("{}|{}", ev.uid, ev.start_unix))
            {
                merged.push(ev.clone());
            }
        }
        merged.sort_by_key(|e| e.start_unix);
        let status = match prev.status {
            CalendarConnectionStatus::ConnectedFeed => CalendarConnectionStatus::ConnectedFeed,
            _ if !local_events.is_empty() || !merged.is_empty() => {
                CalendarConnectionStatus::ConnectedLocal
            }
            _ => CalendarConnectionStatus::Unconfigured,
        };
        let status_message = match status {
            CalendarConnectionStatus::ConnectedFeed => format!("已同步 {} 条日程", merged.len()),
            CalendarConnectionStatus::ConnectedLocal => {
                format!("已加载 {} 条本地日程", merged.len())
            }
            _ => "未配置本地 ICS 或订阅源".into(),
        };
        if let Ok(mut notified) = self.notified_keys.lock() {
            prune_notified_keys(&mut notified, &merged, now_dt.timestamp());
        }
        *guard = Arc::new(CalendarSnapshot {
            status,
            status_message,
            events: merged,
            updated_at: Some(now_dt.format("%m-%d %H:%M").to_string()),
            last_error: prev.last_error,
        });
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
        let choice = CalendarReminderChoice::from_fields(reminder_mins, false);
        self.upsert_local_event_with_choice(
            uid,
            title,
            start_unix,
            end_unix,
            all_day,
            location,
            choice,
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
        reminder_choice: CalendarReminderChoice,
    ) -> Result<String, String> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err("请填写日程标题".into());
        }
        let location = location.trim().to_string();
        let end_unix = end_unix.filter(|e| *e > start_unix).or_else(|| {
            if all_day {
                chrono::DateTime::from_timestamp(start_unix, 0)
                    .and_then(|dt| dt.with_timezone(&Local).date_naive().succ_opt())
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .and_then(|n| n.and_local_timezone(Local).earliest())
                    .map(|dt| dt.timestamp())
            } else {
                None
            }
        });
        let (reminder_mins, remind_at_start) = reminder_choice.into_fields();
        let meeting_provider = MeetingProvider::from_invite(&[location.as_str(), title.as_str()]);
        let _write_guard = LOCAL_CALENDAR_IO_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut events = load_local_json_events()?;
        let target_uid = uid.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        let resolved_uid = if let Some(existing_uid) = target_uid {
            if let Some(ev) = events.iter_mut().find(|e| e.uid == existing_uid) {
                let is_external = ev.origin_key.is_some() || ev.created_by.is_some();
                let changed = ev.title != title
                    || ev.start_unix != start_unix
                    || ev.end_unix != end_unix
                    || ev.all_day != all_day
                    || ev.location != location
                    || ev.reminder_choice() != reminder_choice;
                if is_external && changed {
                    ev.user_modified = true;
                }
                ev.title = title;
                ev.start_unix = start_unix;
                ev.end_unix = end_unix;
                ev.all_day = all_day;
                ev.location = location;
                ev.source = CalendarSource::LocalJson;
                ev.reminder_mins = reminder_mins;
                ev.remind_at_start = remind_at_start;
                ev.meeting_provider = meeting_provider;
            } else {
                events.push(CalendarEvent {
                    uid: existing_uid.clone(),
                    title,
                    start_unix,
                    end_unix,
                    all_day,
                    location,
                    source: CalendarSource::LocalJson,
                    reminder_mins,
                    remind_at_start,
                    meeting_provider,
                    origin_key: None,
                    created_by: None,
                    user_modified: false,
                });
            }
            existing_uid
        } else {
            let new_uid = format!(
                "peeko-local-{}-{}",
                std::process::id(),
                Utc::now().timestamp_nanos_opt().unwrap_or(start_unix)
            );
            events.push(CalendarEvent {
                uid: new_uid.clone(),
                title,
                start_unix,
                end_unix,
                all_day,
                location,
                source: CalendarSource::LocalJson,
                reminder_mins,
                remind_at_start,
                meeting_provider,
                origin_key: None,
                created_by: None,
                user_modified: false,
            });
            new_uid
        };
        events.sort_by_key(|e| e.start_unix);
        save_local_json_events(&events)?;
        if let Ok(mut notified) = self.notified_keys.lock() {
            let prefix = format!("cal:{resolved_uid}|");
            notified.retain(|k| !k.starts_with(&prefix));
        }
        self.apply_local_events_immediate(&events);
        self.refresh_now();
        Ok(resolved_uid)
    }

    pub fn add_local_event(
        &self,
        title: String,
        start_unix: i64,
        end_unix: Option<i64>,
        all_day: bool,
        location: String,
        reminder_mins: Option<u32>,
    ) -> Result<(), String> {
        self.upsert_local_event(
            None,
            title,
            start_unix,
            end_unix,
            all_day,
            location,
            reminder_mins,
        )
        .map(|_| ())
    }

    /// 显式创建一条本机日程（串行加锁、不走 upsert 语义、支持 `origin_key` 幂等与星期回执）。
    pub fn create_local_event(
        &self,
        req: CreateLocalEventRequest,
        default_remind_mins: u32,
    ) -> Result<CreateLocalEventOutcome, CreateLocalEventError> {
        let _write_guard = LOCAL_CALENDAR_IO_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (outcome, events) = local_create::create_local_event_at(
            &local_calendar_path(),
            &local_create::local_calendar_tombstones_path(),
            req,
            default_remind_mins,
            Utc::now().timestamp(),
        )?;
        if outcome.state == "saved" {
            if let Ok(mut notified) = self.notified_keys.lock() {
                let prefix = format!("cal:{}|", outcome.uid);
                notified.retain(|k| !k.starts_with(&prefix));
            }
            self.apply_local_events_immediate(&events);
            self.refresh_now();
        }
        Ok(outcome)
    }

    pub fn remove_local_event(&self, uid: &str) -> Result<(), String> {
        self.remove_local_event_returning_title(uid).map(|_| ())
    }

    pub fn remove_local_event_returning_title(&self, uid: &str) -> Result<Option<String>, String> {
        let _write_guard = LOCAL_CALENDAR_IO_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (removed_title, events) = local_create::remove_local_event_at(
            &local_calendar_path(),
            &local_create::local_calendar_tombstones_path(),
            uid,
            Utc::now().timestamp(),
        )?;
        if removed_title.is_some() {
            if let Ok(mut notified) = self.notified_keys.lock() {
                let prefix = format!("cal:{uid}|");
                notified.retain(|k| !k.starts_with(&prefix));
            }
            self.apply_local_events_immediate(&events);
            self.refresh_now();
        }
        Ok(removed_title)
    }

    pub fn undo_external_local_event(
        &self,
        uid: &str,
        force: bool,
        default_remind_mins: u32,
    ) -> Result<UndoLocalCalendarOutcome, String> {
        let _write_guard = LOCAL_CALENDAR_IO_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (outcome, events) = local_create::undo_external_local_event_at(
            &local_calendar_path(),
            &local_create::local_calendar_tombstones_path(),
            uid,
            force,
            default_remind_mins,
            Utc::now().timestamp(),
        )?;
        if matches!(outcome, UndoLocalCalendarOutcome::Removed { .. }) {
            if let Ok(mut notified) = self.notified_keys.lock() {
                let prefix = format!("cal:{uid}|");
                notified.retain(|k| !k.starts_with(&prefix));
            }
            self.apply_local_events_immediate(&events);
            self.refresh_now();
        }
        Ok(outcome)
    }

    pub fn snapshot(&self) -> Arc<CalendarSnapshot> {
        Arc::clone(&self.shared.lock().unwrap_or_else(|err| err.into_inner()))
    }

    /// 检查当前是否有到点需要提前提醒的日程（每条日程按 `uid|start_unix` 去重只触发一次）。
    pub fn poll_due_reminders(
        &self,
        now_unix: i64,
        default_remind_mins: u32,
    ) -> Vec<CalendarMeetingReminder> {
        let snap = self.snapshot();
        if snap.status == CalendarConnectionStatus::Disabled {
            return Vec::new();
        }
        let mut notified = self
            .notified_keys
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        prune_notified_keys(&mut notified, &snap.events, now_unix);
        let mut due = Vec::new();
        for ev in &snap.events {
            let Some(lead_u32) = ev.effective_reminder_lead_mins(default_remind_mins) else {
                continue;
            };
            let lead_mins = i64::from(lead_u32);
            let secs_left = ev.start_unix - now_unix;
            if secs_left <= lead_mins * 60 && secs_left >= -60 {
                let dedup_key = format!("cal:{}|{}", ev.uid, ev.start_unix);
                if notified.insert(dedup_key.clone()) {
                    due.push(CalendarMeetingReminder {
                        uid: ev.uid.clone(),
                        dedup_key,
                        title: ev.title.clone(),
                        start_unix: ev.start_unix,
                        mins_left: (secs_left.max(0) + 59) / 60,
                        location: ev.location.clone(),
                        time_label: ev.short_time(),
                        meeting_provider: ev.meeting_provider(),
                    });
                }
            }
        }
        if notified.len() > MAX_NOTIFIED_KEYS {
            prune_notified_keys(&mut notified, &snap.events, now_unix);
        }
        due
    }

    pub fn network_requests_count(&self) -> u64 {
        self.network_requests.load(Ordering::Relaxed)
    }

    pub fn poll_cycles(&self) -> u64 {
        self.poll_cycles.load(Ordering::Relaxed)
    }
}

fn sync_calendar_once(cfg: &CalendarConfig, net_counter: &AtomicU64) -> CalendarSnapshot {
    let now_dt = Local::now();
    let window_lo = (now_dt - ChronoDuration::days(180)).timestamp();
    let window_hi = (now_dt + ChronoDuration::days(370)).timestamp();

    let mut events = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut has_local_source = false;
    let mut has_ics_feed_source = false;
    let mut caldav_synced: Option<(CalDavProvider, usize)> = None;
    let mut last_err: Option<String> = None;
    let mut auth_required = false;

    let local_evs_res = {
        let _io_guard = LOCAL_CALENDAR_IO_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        load_local_json_events()
    };
    if let Ok(local_evs) = local_evs_res {
        if !local_evs.is_empty() {
            has_local_source = true;
        }
        for ev in local_evs {
            if ev.end_unix.unwrap_or(ev.start_unix + 1800) >= window_lo
                && ev.start_unix < window_hi
                && seen.insert(format!("{}|{}", ev.uid, ev.start_unix))
            {
                events.push(ev);
            }
        }
    }

    let local_ics = cfg.local_ics_path.trim();
    if !local_ics.is_empty() {
        match std::fs::read_to_string(local_ics) {
            Ok(raw) => match parse_ics_events(&raw, CalendarSource::LocalIcs, window_lo, window_hi) {
                Ok(parsed) => {
                    has_local_source = true;
                    for ev in parsed {
                        if seen.insert(format!("{}|{}", ev.uid, ev.start_unix)) {
                            events.push(ev);
                        }
                    }
                }
                Err(e) => last_err = Some(e),
            },
            Err(e) => last_err = Some(format!("无法读取本地 ICS：{e}")),
        }
    }

    let feed_url = cfg.ics_url.trim();
    if cfg.network_enabled && !feed_url.is_empty() {
        match validate_ics_url(feed_url) {
            Ok(valid_url) => match fetch_ics_feed(&valid_url, net_counter) {
                Ok(raw) => match parse_ics_events(&raw, CalendarSource::SubscribedIcs, window_lo, window_hi) {
                    Ok(parsed) => {
                        has_ics_feed_source = true;
                        for ev in parsed {
                            if seen.insert(format!("{}|{}", ev.uid, ev.start_unix)) {
                                events.push(ev);
                            }
                        }
                    }
                    Err(e) => last_err = Some(e),
                },
                Err((is_auth, e)) => {
                    auth_required |= is_auth;
                    last_err = Some(e);
                }
            },
            Err(e) => last_err = Some(e),
        }
    }

    let caldav_cfg = caldav::load_config().filter(|c| c.is_ready());
    if cfg.network_enabled {
        if let Some(mut account) = caldav_cfg.clone() {
            let server_url = account.server_url.as_deref().unwrap_or("");
            match caldav::secrets::load_password(account.provider, server_url, &account.username) {
                Ok(password) if !password.is_empty() => {
                    match caldav::fetch_events(&account, &password, Some(net_counter)) {
                        Ok((discovered, parsed)) => {
                            if discovered.is_some() && discovered != account.discovered_href {
                                account.discovered_href = discovered;
                                let _ = caldav::save_config(&account);
                            }
                            let count = parsed.len();
                            for ev in parsed {
                                if seen.insert(format!("{}|{}", ev.uid, ev.start_unix)) {
                                    events.push(ev);
                                }
                            }
                            caldav_synced = Some((account.provider, count));
                        }
                        Err(err) => {
                            auth_required |= err.is_auth;
                            last_err = Some(err.message);
                        }
                    }
                }
                _ => {
                    auth_required = true;
                    last_err = Some(format!(
                        "{}日历缺少已保存密码，请在设置中重新连接",
                        account.provider.label()
                    ));
                }
            }
        }
    }

    events.sort_by_key(|e| e.start_unix);

    let (status, status_message) = if auth_required {
        (
            CalendarConnectionStatus::AuthRequired,
            last_err
                .clone()
                .unwrap_or_else(|| "日历同步需要认证或无权访问".into()),
        )
    } else if let Some((provider, caldav_count)) = caldav_synced {
        let msg = if has_ics_feed_source {
            format!("已同步{}日历与订阅源（共 {} 条）", provider.label(), events.len())
        } else {
            format!("已同步{}日历（{} 条）", provider.label(), caldav_count)
        };
        (CalendarConnectionStatus::ConnectedFeed, msg)
    } else if has_ics_feed_source {
        (
            CalendarConnectionStatus::ConnectedFeed,
            format!("已同步 {} 条日程", events.len()),
        )
    } else if has_local_source {
        if let Some(err) = &last_err {
            (
                CalendarConnectionStatus::Error,
                format!("部分源异常：{err}"),
            )
        } else {
            (
                CalendarConnectionStatus::ConnectedLocal,
                format!("已加载 {} 条本地日程", events.len()),
            )
        }
    } else if let Some(err) = &last_err {
        (CalendarConnectionStatus::Error, err.clone())
    } else if (!feed_url.is_empty() || caldav_cfg.is_some()) && !cfg.network_enabled {
        (
            CalendarConnectionStatus::Unconfigured,
            "已配置网络日历，但网络同步未开启".into(),
        )
    } else {
        (
            CalendarConnectionStatus::Unconfigured,
            "未配置本地 ICS 或网络日历".into(),
        )
    };

    CalendarSnapshot {
        status,
        status_message,
        events,
        updated_at: Some(now_dt.format("%m-%d %H:%M").to_string()),
        last_error: last_err,
    }
}

fn build_ics_https_agents() -> Vec<ureq::Agent> {
    let connect_timeout = Duration::from_secs(5);
    let timeout = Duration::from_secs(10);
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(true)
        .redirects(3)
        .timeout_connect(connect_timeout)
        .timeout(timeout)
        .build();
    let proxy = pawkit_core::net::system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|p| {
            ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .https_only(true)
                .redirects(3)
                .timeout_connect(connect_timeout)
                .timeout(timeout)
                .proxy(p)
                .build()
        });
    match proxy {
        Some(p) => vec![p, direct],
        None => vec![direct],
    }
}

fn fetch_ics_feed(url: &str, net_counter: &AtomicU64) -> Result<String, (bool, String)> {
    let agents = build_ics_https_agents();
    let mut last_err = (false, "连接超时，请检查网络或代理".to_string());
    for agent in &agents {
        net_counter.fetch_add(1, Ordering::Relaxed);
        let res = agent
            .get(url)
            .set(
                "User-Agent",
                concat!("Pawkit/", env!("CARGO_PKG_VERSION"), " (Windows)"),
            )
            .set("Accept", "text/calendar, text/plain, */*")
            .call();
        match res {
            Ok(resp) => {
                let mut text = String::new();
                resp.into_reader()
                    .take((MAX_ICS_BYTES + 1) as u64)
                    .read_to_string(&mut text)
                    .map_err(|_| (false, "读取日程内容失败".to_string()))?;
                if text.len() > MAX_ICS_BYTES {
                    return Err((false, "远程 ICS 超过 4MB 上限".into()));
                }
                return Ok(text);
            }
            Err(ureq::Error::Status(401 | 403, _)) => {
                return Err((true, "订阅链接返回未授权 (401/403)".to_string()));
            }
            Err(ureq::Error::Status(code, _)) => {
                return Err((false, format!("订阅服务器返回 HTTP {code}")));
            }
            Err(ureq::Error::Transport(_)) => {
                last_err = (false, "连接超时，请检查网络或代理".to_string());
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ics_events_including_rrule_and_all_day() {
        let ics = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:meet-1\r
DTSTART:20261116T070000Z\r
DTEND:20261116T080000Z\r
SUMMARY:产品周会\r
LOCATION:线上会议室\r
RRULE:FREQ=WEEKLY;COUNT=2\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:cancelled-1\r
DTSTART:20261116T090000Z\r
STATUS:CANCELLED\r
SUMMARY:已取消\r
END:VEVENT\r
END:VCALENDAR\r
";
        let lo = Utc.with_ymd_and_hms(2026, 11, 15, 0, 0, 0).unwrap().timestamp();
        let hi = Utc.with_ymd_and_hms(2026, 11, 30, 0, 0, 0).unwrap().timestamp();
        let events = parse_ics_events(ics, CalendarSource::LocalIcs, lo, hi).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].title, "产品周会");
        assert_eq!(events[0].location, "线上会议室");
        assert_eq!(events[1].start_unix - events[0].start_unix, 7 * 86400);
    }

    #[test]
    fn expands_weekly_rrule_byday_with_count_and_exdate() {
        let local_ts = |day: u32, hour: u32| {
            Local
                .with_ymd_and_hms(2026, 11, day, hour, 0, 0)
                .earliest()
                .unwrap()
                .timestamp()
        };

        let ics = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:standup-mon-wed\r
DTSTART:20261102T090000\r
DTEND:20261102T093000\r
SUMMARY:周一三站会\r
RRULE:FREQ=WEEKLY;BYDAY=WE,MO;COUNT=5\r
EXDATE:20261109T090000\r
END:VEVENT\r
END:VCALENDAR\r
";
        let lo = local_ts(1, 0);
        let hi = local_ts(30, 23);
        let events = parse_ics_events(ics, CalendarSource::LocalIcs, lo, hi).unwrap();
        let starts: Vec<i64> = events.iter().map(|e| e.start_unix).collect();
        // COUNT=5 生成 11-02(Mon), 11-04(Wed), 11-09(Mon, excluded), 11-11(Wed), 11-16(Mon)
        assert_eq!(
            starts,
            vec![
                local_ts(2, 9),
                local_ts(4, 9),
                local_ts(11, 9),
                local_ts(16, 9),
            ]
        );
        assert!(events.iter().all(|e| e.title == "周一三站会"));

        // 无 EXDATE 时完整输出全部 5 场
        let ics_all = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:standup-all\r
DTSTART:20261102T090000\r
DTEND:20261102T093000\r
SUMMARY:周一三站会\r
RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=5\r
END:VEVENT\r
END:VCALENDAR\r
";
        let all_events = parse_ics_events(ics_all, CalendarSource::LocalIcs, lo, hi).unwrap();
        let all_starts: Vec<i64> = all_events.iter().map(|e| e.start_unix).collect();
        assert_eq!(
            all_starts,
            vec![
                local_ts(2, 9),
                local_ts(4, 9),
                local_ts(9, 9),
                local_ts(11, 9),
                local_ts(16, 9),
            ]
        );

        // 校验带序数前缀、重复星期、周中起始与 INTERVAL=2：从周三 11-04 开始跳过同周周一 11-02
        let ics_biweekly = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:biweekly-byday\r
DTSTART:20261104T090000\r
DTEND:20261104T093000\r
SUMMARY:双周同步\r
RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=1MO,WE,MO;COUNT=3\r
END:VEVENT\r
END:VCALENDAR\r
";
        let biweekly = parse_ics_events(ics_biweekly, CalendarSource::LocalIcs, lo, hi).unwrap();
        let biweekly_starts: Vec<i64> = biweekly.iter().map(|e| e.start_unix).collect();
        assert_eq!(
            biweekly_starts,
            vec![local_ts(4, 9), local_ts(16, 9), local_ts(18, 9)]
        );
    }

    #[test]
    fn disabled_calendar_service_makes_zero_network_requests_and_does_not_spin() {
        let svc = CalendarService::start(|| {});
        svc.sync_config(CalendarConfig {
            enabled: false,
            network_enabled: true,
            local_ics_path: String::new(),
            ics_url: "https://example.com/calendar.ics".into(),
            remind_mins: 10,
        });
        std::thread::sleep(Duration::from_millis(50));
        let c1 = svc.poll_cycles();
        std::thread::sleep(Duration::from_millis(160));
        let c2 = svc.poll_cycles();
        assert_eq!(c1, c2, "日历关闭时后台线程应阻塞，0 空转");
        assert_eq!(svc.network_requests_count(), 0);
        let disabled = svc.snapshot();
        assert_eq!(disabled.status, CalendarConnectionStatus::Disabled);
        assert!(Arc::ptr_eq(&disabled, &svc.snapshot()));

        svc.sync_config(CalendarConfig { enabled: true, ..Default::default() });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let updated = svc.snapshot();
            if !Arc::ptr_eq(&disabled, &updated) {
                assert_ne!(updated.status, CalendarConnectionStatus::Disabled);
                assert!(Arc::ptr_eq(&updated, &svc.snapshot()));
                break;
            }
            assert!(Instant::now() < deadline, "calendar snapshot was not published");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(disabled.status, CalendarConnectionStatus::Disabled);
        assert!(disabled.events.is_empty());
    }

    #[test]
    fn validates_ics_url_and_blocks_insecure_or_credential_urls() {
        assert!(validate_ics_url("https://cal.example.com/team.ics").is_ok());
        assert!(validate_ics_url("webcal://cal.example.com/team.ics")
            .unwrap()
            .starts_with("https://"));
        assert!(validate_ics_url("http://127.0.0.1:8080/test.ics").is_ok());
        assert!(validate_ics_url("http://example.com/team.ics").is_err());
        assert!(validate_ics_url("https://user:pass@example.com/team.ics").is_err());
        assert!(validate_ics_url("file:///C:/secret.ics").is_err());
    }

    #[test]
    fn month_grid_and_all_day_event_days_do_not_bleed_across_midnight() {
        let nov = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        assert_eq!(month_start(nov), NaiveDate::from_ymd_opt(2026, 11, 1).unwrap());
        assert_eq!(shift_month(nov, -1), NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
        assert_eq!(shift_month(nov, 2), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());

        let grid = month_grid(nov);
        assert_eq!(grid.len(), 42);
        assert_eq!(grid[0].weekday(), chrono::Weekday::Mon);
        // 2026-11-01 is Sunday, so Monday-first grid starts on 2026-10-26
        assert_eq!(grid[0], NaiveDate::from_ymd_opt(2026, 10, 26).unwrap());
        assert_eq!(grid[6], NaiveDate::from_ymd_opt(2026, 11, 1).unwrap());

        let day_start = Local.with_ymd_and_hms(2026, 11, 24, 0, 0, 0).unwrap().timestamp();
        let next_day_start = Local.with_ymd_and_hms(2026, 11, 25, 0, 0, 0).unwrap().timestamp();
        let all_day_ev = CalendarEvent {
            uid: "ad-1".into(),
            title: "全天复盘".into(),
            start_unix: day_start,
            end_unix: Some(next_day_start),
            all_day: true,
            location: String::new(),
            source: CalendarSource::LocalJson,
            reminder_mins: None,
            remind_at_start: false,
            meeting_provider: MeetingProvider::General,
            origin_key: None,
            created_by: None,
            user_modified: false,
        };
        let timed_ev = CalendarEvent {
            uid: "tm-1".into(),
            title: "晨会".into(),
            start_unix: Local.with_ymd_and_hms(2026, 11, 24, 9, 30, 0).unwrap().timestamp(),
            end_unix: Some(Local.with_ymd_and_hms(2026, 11, 24, 10, 0, 0).unwrap().timestamp()),
            all_day: false,
            location: String::new(),
            source: CalendarSource::LocalJson,
            reminder_mins: Some(10),
            remind_at_start: false,
            meeting_provider: MeetingProvider::General,
            origin_key: None,
            created_by: None,
            user_modified: false,
        };
        assert_eq!(event_days(&all_day_ev), Some((nov, nov)));
        assert!(occurs_on(&all_day_ev, nov));
        assert!(!occurs_on(&all_day_ev, NaiveDate::from_ymd_opt(2026, 11, 25).unwrap()));

        let sample_evs = [timed_ev, all_day_ev];
        let list = events_on_day(&sample_evs, nov);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].uid, "ad-1");
        assert_eq!(list[1].uid, "tm-1");
    }

    #[test]
    fn plugin_meta_reports_expected_metadata() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "calendar");
        assert_eq!(meta.name, "日历与会议");
        assert_eq!(meta.category, pawkit_core::PluginCategory::Efficiency);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.has_panel);
        assert!(meta.has_capsule);
        assert!(meta.has_settings);
    }

    #[test]
    fn drop_unregisters_service_and_shuts_down_worker_and_prunes_notified_keys() {
        let svc = CalendarService::start(|| {});
        let svc_id = svc.id;
        assert!(ACTIVE_SERVICES
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .iter()
            .any(|(id, _)| *id == svc_id));
        drop(svc);
        assert!(!ACTIVE_SERVICES
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .iter()
            .any(|(id, _)| *id == svc_id));

        let now = 1_800_000_000i64;
        let mut notified = HashSet::new();
        let mut events = Vec::new();
        notified.insert("cal:removed|1800000100".to_string());
        notified.insert(format!("cal:past|{}", now - 7200));
        for i in 0..300i64 {
            let start = now + i * 60;
            let uid = format!("ev-{i}");
            notified.insert(format!("cal:{uid}|{start}"));
            events.push(CalendarEvent {
                uid,
                title: "sync".into(),
                start_unix: start,
                end_unix: Some(start + 1800),
                all_day: false,
                location: String::new(),
                source: CalendarSource::LocalJson,
                reminder_mins: Some(10),
                remind_at_start: false,
                meeting_provider: MeetingProvider::General,
                origin_key: None,
                created_by: None,
                user_modified: false,
            });
        }
        prune_notified_keys(&mut notified, &events, now);
        assert!(!notified.contains("cal:removed|1800000100"));
        assert!(!notified.contains(&format!("cal:past|{}", now - 7200)));
        assert!(notified.len() <= MAX_NOTIFIED_KEYS);
    }
}
