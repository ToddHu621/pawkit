//! 显式本机日程创建、本地时间权威解析、轻量幂等（记录内 `origin_key`）与旁路删除墓碑。
//!
//! 关键兼容性约束：
//! - `local-calendar.json` 根节点严格保持裸 JSON 数组 `Vec<CalendarEvent>`，仅在 `CalendarEvent` 上新增
//!   `#[serde(default)]` 字段，确保用户回退旧版二进制时原有本机日程仍可直接打开与编辑；
//! - 删除墓碑存放在旁路文件 `local-calendar-tombstones.json`（上限 100 条，保留 7 天），
//!   创建幂等仍在 `local-calendar.json` 单次原子写内闭环。

use crate::{
    CalendarEvent, CalendarReminderChoice, CalendarSource, MeetingProvider,
};
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, LocalResult, NaiveDate, NaiveTime,
    Offset, TimeZone, Utc, Weekday,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_TITLE_CHARS: usize = 200;
const MAX_LOCATION_CHARS: usize = 240;
const MAX_TOMBSTONES: usize = 100;
const TOMBSTONE_TTL_SECS: i64 = 7 * 86_400;

static LOCAL_UID_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarOriginKey {
    pub token_id: String,
    pub request_key: String,
    pub params_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarDeletionTombstone {
    pub token_id: String,
    pub request_key: String,
    pub params_hash: String,
    pub original_uid: String,
    pub deleted_at_unix: i64,
}

#[derive(Clone, Debug)]
pub struct CreateLocalEventRequest {
    pub title: String,
    pub date: Option<String>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub start_rfc3339: Option<String>,
    pub end_rfc3339: Option<String>,
    pub timezone: Option<String>,
    pub all_day: bool,
    pub location: String,
    pub remind_before_minutes: Option<i32>,
    pub origin_key: Option<CalendarOriginKey>,
    pub created_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateLocalEventOutcome {
    pub state: &'static str,
    pub uid: String,
    pub title: String,
    pub start_unix: i64,
    pub end_unix: Option<i64>,
    pub reminder_mins: Option<u32>,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateLocalEventError {
    InvalidArgument(String),
    UnsupportedValue(String),
    KeyConflict(String),
    SaveFailed(String),
}

impl CreateLocalEventError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidArgument(_) => "INVALID_ARGUMENT",
            Self::UnsupportedValue(_) => "UNSUPPORTED_VALUE",
            Self::KeyConflict(_) => "KEY_CONFLICT",
            Self::SaveFailed(_) => "SAVE_FAILED",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::InvalidArgument(m)
            | Self::UnsupportedValue(m)
            | Self::KeyConflict(m)
            | Self::SaveFailed(m) => m,
        }
    }
}

pub(crate) fn local_calendar_tombstones_path() -> PathBuf {
    pawkit_core::fs_util::config_dir().join("local-calendar-tombstones.json")
}

pub fn load_local_json_events_at(path: &Path) -> Result<Vec<CalendarEvent>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取本机日程失败：{e}")),
    };
    let mut events: Vec<CalendarEvent> =
        serde_json::from_slice(&bytes).map_err(|e| format!("解析本机日程失败：{e}"))?;
    for ev in &mut events {
        ev.source = CalendarSource::LocalJson;
    }
    Ok(events)
}

pub fn save_local_json_events_at(path: &Path, events: &[CalendarEvent]) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(events).map_err(|e| format!("序列化失败：{e}"))?;
    pawkit_core::fs_util::atomic_write(path, &data)
        .map_err(|e| format!("保存本机日程失败：{e}"))
}

fn load_tombstones_at(path: &Path) -> Result<Vec<CalendarDeletionTombstone>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取本机日程删除墓碑失败：{e}")),
    };
    serde_json::from_slice::<Vec<CalendarDeletionTombstone>>(&bytes)
        .map_err(|e| format!("解析本机日程删除墓碑失败：{e}"))
}

fn save_tombstones_at(path: &Path, tombstones: &[CalendarDeletionTombstone]) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(tombstones).map_err(|e| format!("序列化删除墓碑失败：{e}"))?;
    pawkit_core::fs_util::atomic_write(path, &bytes)
        .map_err(|e| format!("写入本机日程删除墓碑失败：{e}"))
}

fn prune_tombstones(list: &mut Vec<CalendarDeletionTombstone>, now_unix: i64) {
    list.retain(|t| now_unix.saturating_sub(t.deleted_at_unix) <= TOMBSTONE_TTL_SECS);
    if list.len() > MAX_TOMBSTONES {
        let excess = list.len() - MAX_TOMBSTONES;
        list.drain(..excess);
    }
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

pub fn zh_weekday(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    }
}

pub fn format_event_receipt_summary(
    start_unix: i64,
    end_unix: Option<i64>,
    all_day: bool,
    reminder_mins: Option<u32>,
    default_remind_mins: u32,
) -> String {
    format_event_receipt_summary_with_choice(
        start_unix,
        end_unix,
        all_day,
        CalendarReminderChoice::from_fields(reminder_mins, false),
        default_remind_mins,
    )
}

pub fn format_event_receipt_summary_for_event(
    ev: &CalendarEvent,
    default_remind_mins: u32,
) -> String {
    format_event_receipt_summary_with_choice(
        ev.start_unix,
        ev.end_unix,
        ev.all_day,
        ev.reminder_choice(),
        default_remind_mins,
    )
}

pub fn format_event_receipt_summary_with_choice(
    start_unix: i64,
    end_unix: Option<i64>,
    all_day: bool,
    choice: CalendarReminderChoice,
    default_remind_mins: u32,
) -> String {
    let Some(start_dt) = DateTime::from_timestamp(start_unix, 0).map(|d| d.with_timezone(&Local))
    else {
        return String::new();
    };
    let start_wd = zh_weekday(start_dt.weekday());
    if all_day {
        return format!(
            "{}（{}）全天，不提醒",
            start_dt.format("%Y-%m-%d"),
            start_wd
        );
    }
    let span = if let Some(end_dt) =
        end_unix.and_then(|u| DateTime::from_timestamp(u, 0).map(|d| d.with_timezone(&Local)))
    {
        if end_dt.date_naive() == start_dt.date_naive() {
            format!(
                "{}（{}）{}-{}",
                start_dt.format("%Y-%m-%d"),
                start_wd,
                start_dt.format("%H:%M"),
                end_dt.format("%H:%M")
            )
        } else {
            let end_wd = zh_weekday(end_dt.weekday());
            format!(
                "{}（{}）{} - {}（{}）{}",
                start_dt.format("%Y-%m-%d"),
                start_wd,
                start_dt.format("%H:%M"),
                end_dt.format("%Y-%m-%d"),
                end_wd,
                end_dt.format("%H:%M")
            )
        }
    } else {
        format!(
            "{}（{}）{}",
            start_dt.format("%Y-%m-%d"),
            start_wd,
            start_dt.format("%H:%M")
        )
    };
    match choice.effective_lead_mins(all_day, default_remind_mins) {
        None => format!("{span}，不提醒"),
        Some(0) => format!("{span}，{} 准时提醒", start_dt.format("%H:%M")),
        Some(m) => {
            let remind_dt = start_dt - ChronoDuration::minutes(i64::from(m));
            format!("{span}，{} 提醒", remind_dt.format("%H:%M"))
        }
    }
}

fn parse_hhmm(raw: &str) -> Option<NaiveTime> {
    let trimmed = raw.trim();
    NaiveTime::parse_from_str(trimmed, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(trimmed, "%H:%M:%S"))
        .ok()
}

fn resolve_local_result<Tz: TimeZone>(
    res: LocalResult<DateTime<Tz>>,
    label: &str,
) -> Result<i64, CreateLocalEventError> {
    match res {
        LocalResult::Single(dt) => Ok(dt.timestamp()),
        LocalResult::Ambiguous(_, _) => Err(CreateLocalEventError::InvalidArgument(format!(
            "{label} 处于夏令时重复时刻，请改传带时区偏移的 RFC3339 时间戳"
        ))),
        LocalResult::None => Err(CreateLocalEventError::InvalidArgument(format!(
            "{label} 处于夏令时跳变不存在的本地时刻，请确认时间"
        ))),
    }
}

fn resolve_event_timestamps(
    req: &CreateLocalEventRequest,
) -> Result<(i64, Option<i64>), CreateLocalEventError> {
    let has_local_fields = req.date.as_deref().is_some_and(|s| !s.trim().is_empty())
        || req.start_time.as_deref().is_some_and(|s| !s.trim().is_empty())
        || req.end_time.as_deref().is_some_and(|s| !s.trim().is_empty());
    let has_rfc3339 = req.start_rfc3339.as_deref().is_some_and(|s| !s.trim().is_empty())
        || req.end_rfc3339.as_deref().is_some_and(|s| !s.trim().is_empty());

    if has_local_fields && has_rfc3339 {
        return Err(CreateLocalEventError::InvalidArgument(
            "请勿同时传入本地日期时刻（date/start_time/end_time）与 RFC3339 时间戳（start/end）"
                .into(),
        ));
    }

    let parsed_tz: Option<chrono_tz::Tz> = match req
        .timezone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(tz_str) => Some(tz_str.parse::<chrono_tz::Tz>().map_err(|_| {
            CreateLocalEventError::InvalidArgument(format!("无效的 IANA 时区：{tz_str}"))
        })?),
        None => None,
    };

    if has_rfc3339 {
        if req.all_day {
            return Err(CreateLocalEventError::InvalidArgument(
                "全天日程请传入 date（YYYY-MM-DD）".into(),
            ));
        }
        let start_str = req
            .start_rfc3339
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CreateLocalEventError::InvalidArgument("缺少开始时间 start".into()))?;
        let end_str = req
            .end_rfc3339
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CreateLocalEventError::InvalidArgument("缺少结束时间 end".into()))?;
        let start_dt = DateTime::parse_from_rfc3339(start_str).map_err(|_| {
            CreateLocalEventError::InvalidArgument(format!("start 不是合法的 RFC3339 时间：{start_str}"))
        })?;
        let end_dt = DateTime::parse_from_rfc3339(end_str).map_err(|_| {
            CreateLocalEventError::InvalidArgument(format!("end 不是合法的 RFC3339 时间：{end_str}"))
        })?;
        if let Some(tz) = parsed_tz {
            let start_tz_offset = start_dt.with_timezone(&tz).offset().fix().local_minus_utc();
            if start_tz_offset != start_dt.offset().local_minus_utc() {
                return Err(CreateLocalEventError::InvalidArgument(format!(
                    "start 的时区偏移与 timezone（{tz}）冲突，请统一时区或改传本地日期与时刻"
                )));
            }
            let end_tz_offset = end_dt.with_timezone(&tz).offset().fix().local_minus_utc();
            if end_tz_offset != end_dt.offset().local_minus_utc() {
                return Err(CreateLocalEventError::InvalidArgument(format!(
                    "end 的时区偏移与 timezone（{tz}）冲突，请统一时区或改传本地日期与时刻"
                )));
            }
        }
        let start_unix = start_dt.timestamp();
        let end_unix = end_dt.timestamp();
        if end_unix <= start_unix {
            return Err(CreateLocalEventError::InvalidArgument(
                "日程结束时刻必须晚于开始时刻".into(),
            ));
        }
        return Ok((start_unix, Some(end_unix)));
    }

    let date_str = req
        .date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CreateLocalEventError::InvalidArgument("缺少日程日期 date（格式 YYYY-MM-DD）".into())
        })?;
    let date = NaiveDate::parse_from_str(date_str, "%Y-%m-%d").map_err(|_| {
        CreateLocalEventError::InvalidArgument(format!("date 格式错误（需 YYYY-MM-DD）：{date_str}"))
    })?;

    if req.all_day {
        let next_day = date.succ_opt().ok_or_else(|| {
            CreateLocalEventError::InvalidArgument("日期超出范围".into())
        })?;
        let s_naive = date.and_hms_opt(0, 0, 0).unwrap();
        let e_naive = next_day.and_hms_opt(0, 0, 0).unwrap();
        let (start_unix, end_unix) = match parsed_tz {
            Some(tz) => (
                resolve_local_result(tz.from_local_datetime(&s_naive), "开始日期")?,
                resolve_local_result(tz.from_local_datetime(&e_naive), "结束日期")?,
            ),
            None => (
                resolve_local_result(Local.from_local_datetime(&s_naive), "开始日期")?,
                resolve_local_result(Local.from_local_datetime(&e_naive), "结束日期")?,
            ),
        };
        return Ok((start_unix, Some(end_unix)));
    }

    let start_t_str = req
        .start_time
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CreateLocalEventError::InvalidArgument("缺少开始时刻 start_time（格式 HH:MM）".into())
        })?;
    let end_t_str = req
        .end_time
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CreateLocalEventError::InvalidArgument("缺少结束时刻 end_time（格式 HH:MM）".into())
        })?;
    let start_t = parse_hhmm(start_t_str).ok_or_else(|| {
        CreateLocalEventError::InvalidArgument(format!(
            "start_time 格式错误（需 24 小时制 HH:MM）：{start_t_str}"
        ))
    })?;
    let end_t = parse_hhmm(end_t_str).ok_or_else(|| {
        CreateLocalEventError::InvalidArgument(format!(
            "end_time 格式错误（需 24 小时制 HH:MM）：{end_t_str}"
        ))
    })?;
    if end_t <= start_t {
        return Err(CreateLocalEventError::InvalidArgument(
            "日程结束时刻必须晚于开始时刻（跨午夜日程请使用 RFC3339 的 start/end）".into(),
        ));
    }
    let s_naive = date.and_time(start_t);
    let e_naive = date.and_time(end_t);
    let (start_unix, end_unix) = match parsed_tz {
        Some(tz) => (
            resolve_local_result(tz.from_local_datetime(&s_naive), "开始时刻")?,
            resolve_local_result(tz.from_local_datetime(&e_naive), "结束时刻")?,
        ),
        None => (
            resolve_local_result(Local.from_local_datetime(&s_naive), "开始时刻")?,
            resolve_local_result(Local.from_local_datetime(&e_naive), "结束时刻")?,
        ),
    };
    if end_unix <= start_unix {
        return Err(CreateLocalEventError::InvalidArgument(
            "日程结束时刻必须晚于开始时刻".into(),
        ));
    }
    Ok((start_unix, Some(end_unix)))
}

pub fn compute_calendar_params_hash(
    title: &str,
    start_unix: i64,
    end_unix: Option<i64>,
    all_day: bool,
    location: &str,
    reminder_mins: Option<u32>,
) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    feed(title.as_bytes());
    feed(&start_unix.to_le_bytes());
    feed(&end_unix.unwrap_or(-1).to_le_bytes());
    feed(&[u8::from(all_day)]);
    feed(location.as_bytes());
    feed(&reminder_mins.map_or(-1i64, i64::from).to_le_bytes());
    format!("{h:016x}")
}

/// 在指定文件路径上显式创建本机日程（不走 upsert 语义，支持轻量 `origin_key` 幂等与旁路删除墓碑）。
pub fn create_local_event_at(
    events_path: &Path,
    tombstones_path: &Path,
    req: CreateLocalEventRequest,
    default_remind_mins: u32,
    now_unix: i64,
) -> Result<(CreateLocalEventOutcome, Vec<CalendarEvent>), CreateLocalEventError> {
    let title = sanitize_single_line(&req.title, MAX_TITLE_CHARS);
    if title.is_empty() {
        return Err(CreateLocalEventError::InvalidArgument(
            "请填写日程标题 title".into(),
        ));
    }
    let location = sanitize_single_line(&req.location, MAX_LOCATION_CHARS);

    let reminder_mins = match req.remind_before_minutes {
        None => None,
        Some(0) => Some(0),
        Some(m) if (1..=120).contains(&m) => {
            if req.all_day {
                return Err(CreateLocalEventError::UnsupportedValue(
                    "全天日程暂不支持定时提前提醒，请将 remind_before_minutes 设为 0 或改用定时日程"
                        .into(),
                ));
            }
            Some(m as u32)
        }
        Some(m) => {
            return Err(CreateLocalEventError::UnsupportedValue(format!(
                "提前提醒仅支持 0（关闭）或 1–120 分钟，收到：{m}"
            )));
        }
    };

    let (start_unix, end_unix) = resolve_event_timestamps(&req)?;
    let params_hash = compute_calendar_params_hash(
        &title,
        start_unix,
        end_unix,
        req.all_day,
        &location,
        reminder_mins,
    );

    let mut events = load_local_json_events_at(events_path)
        .map_err(CreateLocalEventError::SaveFailed)?;

    let resolved_origin = req.origin_key.map(|mut ok| {
        ok.params_hash = params_hash.clone();
        ok
    });

    if let Some(ref ok) = resolved_origin {
        if let Some(existing) = events.iter().find(|ev| {
            ev.origin_key.as_ref().is_some_and(|eok| {
                eok.token_id == ok.token_id && eok.request_key == ok.request_key
            })
        }) {
            let existing_hash = existing
                .origin_key
                .as_ref()
                .map(|eok| eok.params_hash.as_str())
                .unwrap_or("");
            if existing_hash != ok.params_hash {
                return Err(CreateLocalEventError::KeyConflict(format!(
                    "request_key '{}' 已被另一条不同参数的日程使用",
                    ok.request_key
                )));
            }
            let summary = format_event_receipt_summary(
                existing.start_unix,
                existing.end_unix,
                existing.all_day,
                existing.reminder_mins,
                default_remind_mins,
            );
            return Ok((
                CreateLocalEventOutcome {
                    state: "replayed",
                    uid: existing.uid.clone(),
                    title: existing.title.clone(),
                    start_unix: existing.start_unix,
                    end_unix: existing.end_unix,
                    reminder_mins: existing.reminder_mins,
                    summary,
                },
                events,
            ));
        }

        let mut tombstones = load_tombstones_at(tombstones_path).unwrap_or_default();
        prune_tombstones(&mut tombstones, now_unix);
        if let Some(tomb) = tombstones
            .iter()
            .find(|t| t.token_id == ok.token_id && t.request_key == ok.request_key)
        {
            if tomb.params_hash != ok.params_hash {
                return Err(CreateLocalEventError::KeyConflict(format!(
                    "request_key '{}' 曾对应不同参数的已删除日程",
                    ok.request_key
                )));
            }
            let summary = format_event_receipt_summary(
                start_unix,
                end_unix,
                req.all_day,
                reminder_mins,
                default_remind_mins,
            );
            return Ok((
                CreateLocalEventOutcome {
                    state: "deleted",
                    uid: tomb.original_uid.clone(),
                    title,
                    start_unix,
                    end_unix,
                    reminder_mins,
                    summary,
                },
                events,
            ));
        }
    }

    let seq = LOCAL_UID_SEQ.fetch_add(1, Ordering::Relaxed);
    let new_uid = format!(
        "peeko-local-{}-{}-{seq}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(start_unix)
    );
    let meeting_provider = MeetingProvider::from_invite(&[location.as_str(), title.as_str()]);
    events.push(CalendarEvent {
        uid: new_uid.clone(),
        title: title.clone(),
        start_unix,
        end_unix,
        all_day: req.all_day,
        location,
        source: CalendarSource::LocalJson,
        reminder_mins,
        remind_at_start: false,
        meeting_provider,
        origin_key: resolved_origin,
        created_by: req.created_by,
        user_modified: false,
    });
    events.sort_by_key(|e| e.start_unix);
    save_local_json_events_at(events_path, &events)
        .map_err(CreateLocalEventError::SaveFailed)?;

    let summary = format_event_receipt_summary(
        start_unix,
        end_unix,
        req.all_day,
        reminder_mins,
        default_remind_mins,
    );
    Ok((
        CreateLocalEventOutcome {
            state: "saved",
            uid: new_uid,
            title,
            start_unix,
            end_unix,
            reminder_mins,
            summary,
        },
        events,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoLocalCalendarOutcome {
    Removed {
        uid: String,
        title: String,
    },
    UserModified {
        uid: String,
        title: String,
        summary: String,
    },
    NotFound,
}

/// 删除本机日程；若被删记录带 `origin_key`，必须先持久化旁路删除墓碑再提交主文件删除，
/// 确保墓碑写盘失败或中途崩溃时绝不产生“返回删除成功却可被旧键重放复活”的不一致状态。
pub fn remove_local_event_at(
    events_path: &Path,
    tombstones_path: &Path,
    uid: &str,
    now_unix: i64,
) -> Result<(Option<String>, Vec<CalendarEvent>), String> {
    let mut events = load_local_json_events_at(events_path)?;
    let Some(pos) = events.iter().position(|e| e.uid == uid) else {
        return Ok((None, events));
    };
    let removed = events.remove(pos);
    let prev_tombstones = if let Some(ok) = &removed.origin_key {
        let prev = load_tombstones_at(tombstones_path)?;
        let mut next = prev.clone();
        prune_tombstones(&mut next, now_unix);
        next.retain(|t| !(t.token_id == ok.token_id && t.request_key == ok.request_key));
        next.push(CalendarDeletionTombstone {
            token_id: ok.token_id.clone(),
            request_key: ok.request_key.clone(),
            params_hash: ok.params_hash.clone(),
            original_uid: removed.uid.clone(),
            deleted_at_unix: now_unix,
        });
        prune_tombstones(&mut next, now_unix);
        save_tombstones_at(tombstones_path, &next)?;
        Some(prev)
    } else {
        None
    };

    if let Err(err) = save_local_json_events_at(events_path, &events) {
        if let Some(prev) = prev_tombstones {
            let _ = save_tombstones_at(tombstones_path, &prev);
        }
        return Err(err);
    }
    Ok((Some(removed.title), events))
}

/// 按具体 `uid` 撤销外部创建的本机日程；若用户已手动改期/改名且 `force == false`，返回当前记录摘要以供二次确认。
pub fn undo_external_local_event_at(
    events_path: &Path,
    tombstones_path: &Path,
    uid: &str,
    force: bool,
    default_remind_mins: u32,
    now_unix: i64,
) -> Result<(UndoLocalCalendarOutcome, Vec<CalendarEvent>), String> {
    let events = load_local_json_events_at(events_path)?;
    let Some(ev) = events.iter().find(|e| e.uid == uid) else {
        return Ok((UndoLocalCalendarOutcome::NotFound, events));
    };
    if !force && ev.user_modified {
        let summary = format_event_receipt_summary_for_event(ev, default_remind_mins);
        return Ok((
            UndoLocalCalendarOutcome::UserModified {
                uid: ev.uid.clone(),
                title: ev.title.clone(),
                summary,
            },
            events,
        ));
    }
    let target_uid = ev.uid.clone();
    let (removed_title, remaining) =
        remove_local_event_at(events_path, tombstones_path, &target_uid, now_unix)?;
    match removed_title {
        Some(title) => Ok((
            UndoLocalCalendarOutcome::Removed {
                uid: target_uid,
                title,
            },
            remaining,
        )),
        None => Ok((UndoLocalCalendarOutcome::NotFound, remaining)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_pair(tag: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "pawkit-cal-local-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&base);
        let evs = base.join("local-calendar.json");
        let tombs = base.join("local-calendar-tombstones.json");
        let _ = std::fs::remove_file(&evs);
        let _ = std::fs::remove_file(&tombs);
        (evs, tombs)
    }

    #[test]
    fn create_local_event_idempotency_conflict_tombstone_and_legacy_rollback_readability() {
        let (evs_path, tombs_path) = temp_pair("idemp-rollback");
        let now = 1_800_000_000i64;

        let make_req = |title: &str, remind: Option<i32>, key: Option<&str>| CreateLocalEventRequest {
            title: title.into(),
            date: Some("2026-12-08".into()),
            start_time: Some("15:00".into()),
            end_time: Some("15:30".into()),
            start_rfc3339: None,
            end_rfc3339: None,
            timezone: None,
            all_day: false,
            location: "会议室 A".into(),
            remind_before_minutes: remind,
            origin_key: key.map(|k| CalendarOriginKey {
                token_id: "mcp".into(),
                request_key: k.into(),
                params_hash: String::new(),
            }),
            created_by: Some("Codex / MCP".into()),
        };

        // 1. Create with request_key -> saved + weekday receipt
        let (out1, list1) =
            create_local_event_at(&evs_path, &tombs_path, make_req("发布评审", Some(10), Some("rev-1")), 10, now)
                .expect("create event");
        assert_eq!(out1.state, "saved");
        assert_eq!(list1.len(), 1);
        assert!(out1.summary.contains("2026-12-08（周二）15:00-15:30"));
        assert!(out1.summary.contains("14:50 提醒"));

        // 2. Same key + same params (lost receipt retry) -> replayed with exact same UID, still 1 event
        let (out2, list2) =
            create_local_event_at(&evs_path, &tombs_path, make_req("发布评审", Some(10), Some("rev-1")), 10, now + 2)
                .expect("replay event");
        assert_eq!(out2.state, "replayed");
        assert_eq!(out2.uid, out1.uid);
        assert_eq!(list2.len(), 1);

        // 3. Same key + different params -> KEY_CONFLICT
        let err = create_local_event_at(
            &evs_path,
            &tombs_path,
            make_req("改名后的评审", Some(10), Some("rev-1")),
            10,
            now + 3,
        )
        .unwrap_err();
        assert_eq!(err.code(), "KEY_CONFLICT");

        // 4. Legacy rollback readability: older binary deserializing bare Vec<LegacyCalendarEvent> succeeds!
        #[derive(Deserialize)]
        struct LegacyCalendarEvent {
            uid: String,
            title: String,
            start_unix: i64,
            #[allow(dead_code)]
            end_unix: Option<i64>,
            #[allow(dead_code)]
            all_day: bool,
            #[allow(dead_code)]
            location: String,
            #[allow(dead_code)]
            source: CalendarSource,
            #[allow(dead_code)]
            reminder_mins: Option<u32>,
            #[serde(default)]
            #[allow(dead_code)]
            meeting_provider: MeetingProvider,
        }
        let raw_bytes = std::fs::read(&evs_path).unwrap();
        let legacy_parsed: Vec<LegacyCalendarEvent> =
            serde_json::from_slice(&raw_bytes).expect("legacy binary must parse local-calendar.json as bare JSON array");
        assert_eq!(legacy_parsed.len(), 1);
        assert_eq!(legacy_parsed[0].uid, out1.uid);
        assert_eq!(legacy_parsed[0].title, "发布评审");
        assert_eq!(legacy_parsed[0].start_unix, out1.start_unix);

        // 5. Same title without request_key creates a second event (never deduplicate by title!)
        let (out_dup_title, list_dup) =
            create_local_event_at(&evs_path, &tombs_path, make_req("发布评审", Some(0), None), 10, now + 4)
                .expect("duplicate title allowed");
        assert_eq!(out_dup_title.state, "saved");
        assert_ne!(out_dup_title.uid, out1.uid);
        assert!(out_dup_title.summary.contains("不提醒"));
        assert_eq!(list_dup.len(), 2);

        // 6. Manual delete writes sidecar tombstone; replaying old request_key must NOT resurrect it!
        let (removed_title, after_rm) =
            remove_local_event_at(&evs_path, &tombs_path, &out1.uid, now + 5).unwrap();
        assert_eq!(removed_title.as_deref(), Some("发布评审"));
        assert_eq!(after_rm.len(), 1);

        let (out_after_del, after_replay) =
            create_local_event_at(&evs_path, &tombs_path, make_req("发布评审", Some(10), Some("rev-1")), 10, now + 6)
                .expect("deleted replay should not resurrect");
        assert_eq!(out_after_del.state, "deleted");
        assert_eq!(out_after_del.uid, out1.uid);
        assert_eq!(after_replay.len(), 1);

        let _ = std::fs::remove_dir_all(evs_path.parent().unwrap());
    }

    #[test]
    fn reminder_bounds_and_timezone_conflict_validation_are_strict() {
        let (evs_path, tombs_path) = temp_pair("validation");
        let now = 1_800_000_000i64;

        // Reminder > 120 or < 0 -> UNSUPPORTED_VALUE (never silently coerced)
        for bad_remind in [-1, 121, 1440] {
            let req = CreateLocalEventRequest {
                title: "越界提醒".into(),
                date: Some("2026-12-08".into()),
                start_time: Some("15:00".into()),
                end_time: Some("15:30".into()),
                start_rfc3339: None,
                end_rfc3339: None,
                timezone: None,
                all_day: false,
                location: String::new(),
                remind_before_minutes: Some(bad_remind),
                origin_key: None,
                created_by: None,
            };
            let err = create_local_event_at(&evs_path, &tombs_path, req, 10, now).unwrap_err();
            assert_eq!(err.code(), "UNSUPPORTED_VALUE");
        }

        // Conflicting RFC3339 offset (+08:00) vs IANA timezone (America/New_York) -> INVALID_ARGUMENT
        let conflict_tz = CreateLocalEventRequest {
            title: "时区冲突".into(),
            date: None,
            start_time: None,
            end_time: None,
            start_rfc3339: Some("2026-12-08T15:00:00+08:00".into()),
            end_rfc3339: Some("2026-12-08T15:30:00+08:00".into()),
            timezone: Some("America/New_York".into()),
            all_day: false,
            location: String::new(),
            remind_before_minutes: Some(10),
            origin_key: None,
            created_by: None,
        };
        assert_eq!(
            create_local_event_at(&evs_path, &tombs_path, conflict_tz, 10, now)
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );

        // Matching RFC3339 + Asia/Shanghai across midnight succeeds
        let cross_midnight = CreateLocalEventRequest {
            title: "跨午夜发布".into(),
            date: None,
            start_time: None,
            end_time: None,
            start_rfc3339: Some("2026-12-08T23:30:00+08:00".into()),
            end_rfc3339: Some("2026-12-09T00:30:00+08:00".into()),
            timezone: Some("Asia/Shanghai".into()),
            all_day: false,
            location: String::new(),
            remind_before_minutes: Some(0),
            origin_key: None,
            created_by: None,
        };
        let (ok_mid, _) =
            create_local_event_at(&evs_path, &tombs_path, cross_midnight, 10, now).unwrap();
        assert_eq!(ok_mid.state, "saved");
        assert!(ok_mid.summary.contains("不提醒"));

        let _ = std::fs::remove_dir_all(evs_path.parent().unwrap());
    }

    #[test]
    fn reminder_four_modes_tombstone_failure_atomicity_and_modified_event_safe_undo() {
        let (evs_path, tombs_path) = temp_pair("ai-02-05-06");
        let now = 1_800_000_000i64;

        // ── AI-02: 分别验证继承默认、关闭（含外部传 0）、准时、提前提醒四种语义（全局默认提前 10 分钟） ──
        let default_remind = 10u32;
        assert_eq!(
            CalendarReminderChoice::InheritDefault.effective_lead_mins(false, default_remind),
            Some(10)
        );
        assert_eq!(
            CalendarReminderChoice::Disabled.effective_lead_mins(false, default_remind),
            None
        );
        assert_eq!(
            CalendarReminderChoice::OnTime.effective_lead_mins(false, default_remind),
            Some(0)
        );
        assert_eq!(
            CalendarReminderChoice::BeforeMinutes(15).effective_lead_mins(false, default_remind),
            Some(15)
        );
        // 外部接口传 0 -> reminder_mins: Some(0), remind_at_start: false -> Disabled -> None
        let ext_zero = CalendarReminderChoice::from_fields(Some(0), false);
        assert_eq!(ext_zero, CalendarReminderChoice::Disabled);
        assert_eq!(ext_zero.effective_lead_mins(false, default_remind), None);

        // ── AI-06: 墓碑写入失败时删除必须报错且不得删除主记录，重试旧键绝不复活新 ID ──
        let mk_req = || CreateLocalEventRequest {
            title: "架构评审".into(),
            date: Some("2026-12-08".into()),
            start_time: Some("16:00".into()),
            end_time: Some("16:30".into()),
            start_rfc3339: None,
            end_rfc3339: None,
            timezone: None,
            all_day: false,
            location: String::new(),
            remind_before_minutes: Some(10),
            origin_key: Some(CalendarOriginKey {
                token_id: "named:codex".into(),
                request_key: "cal-tomb-fail-1".into(),
                params_hash: String::new(),
            }),
            created_by: Some("Codex / MCP".into()),
        };
        let (created, _) =
            create_local_event_at(&evs_path, &tombs_path, mk_req(), default_remind, now).unwrap();
        assert_eq!(created.state, "saved");

        // 将 tombstones_path 建为目录，使墓碑文件无法写入
        std::fs::create_dir_all(&tombs_path).unwrap();
        let del_err = remove_local_event_at(&evs_path, &tombs_path, &created.uid, now + 1);
        assert!(
            del_err.is_err(),
            "墓碑写入失败时删除必须返回错误，不可返回成功"
        );
        // 同请求重试应命中原记录返回 replayed 与原 ID，绝不能返回 saved + 新 ID！
        let (replayed, _) =
            create_local_event_at(&evs_path, &tombs_path, mk_req(), default_remind, now + 2)
                .unwrap();
        assert_eq!(replayed.state, "replayed");
        assert_eq!(replayed.uid, created.uid);

        // 解除墓碑目录阻塞后：测试 AI-05 手动改期后的撤销保护
        std::fs::remove_dir_all(&tombs_path).unwrap();
        let mut loaded = load_local_json_events_at(&evs_path).unwrap();
        loaded[0].title = "架构评审（已改期）".into();
        loaded[0].start_unix += 1800;
        loaded[0].end_unix = loaded[0].end_unix.map(|e| e + 1800);
        loaded[0].user_modified = true;
        save_local_json_events_at(&evs_path, &loaded).unwrap();

        let (undo_soft, after_soft) = undo_external_local_event_at(
            &evs_path,
            &tombs_path,
            &created.uid,
            false,
            default_remind,
            now + 3,
        )
        .unwrap();
        match undo_soft {
            UndoLocalCalendarOutcome::UserModified {
                uid,
                title,
                summary,
            } => {
                assert_eq!(uid, created.uid);
                assert_eq!(title, "架构评审（已改期）");
                assert!(summary.contains("16:30"));
            }
            other => panic!("expected UserModified confirmation, got {other:?}"),
        }
        assert_eq!(after_soft.len(), 1, "未确认前不得直接删除用户修改过的日程");

        let (undo_force, after_force) = undo_external_local_event_at(
            &evs_path,
            &tombs_path,
            &created.uid,
            true,
            default_remind,
            now + 4,
        )
        .unwrap();
        assert!(matches!(
            undo_force,
            UndoLocalCalendarOutcome::Removed { .. }
        ));
        assert!(after_force.is_empty());

        // 确认删除后，旧请求重试返回 deleted，永不复活
        let (after_del_replay, final_list) =
            create_local_event_at(&evs_path, &tombs_path, mk_req(), default_remind, now + 5)
                .unwrap();
        assert_eq!(after_del_replay.state, "deleted");
        assert_eq!(after_del_replay.uid, created.uid);
        assert!(final_list.is_empty());

        let _ = std::fs::remove_dir_all(evs_path.parent().unwrap());
    }
}
