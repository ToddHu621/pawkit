//! 每日陪伴统计、待办清单、持久化提醒与 last-good 损坏恢复。

use super::{atomic_write, config_dir, Settings};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// 生成稳定的全局唯一待办 ID（毫秒十六进制 + 进程内原子递增序号）。
pub fn generate_todo_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("todo-{millis:x}-{seq}")
}

const MAX_TODO_TOMBSTONES: usize = 100;
const TODO_TOMBSTONE_TTL_SECS: i64 = 7 * 86_400;
const MAX_EXTERNAL_TODO_CHARS: usize = 200;
pub const MAX_TODO_BATCH_ITEMS: usize = 20;
const MAX_FIRED_TODO_SLOTS: usize = 200;

/// 生成批量待办批次 ID（毫秒十六进制 + 进程内原子递增序号）。
pub fn generate_todo_batch_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static BATCH_SEQ: AtomicU64 = AtomicU64::new(1);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seq = BATCH_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("batch-{millis:x}-{seq}")
}

/// 外部写入待办的轻量幂等凭据（随记录同文件原子持久化，兼容旧版存档）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TodoOriginKey {
    pub token_id: String,
    pub request_key: String,
    pub params_hash: String,
}

/// 已删除外部待办的有界墓碑（保存在 `daily-state.json` 同文件内，防止手动删除后旧键重放复活）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TodoDeletionTombstone {
    pub token_id: String,
    pub request_key: String,
    pub params_hash: String,
    pub original_id: String,
    pub deleted_at_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTodoInput {
    pub title: String,
    pub due_date: Option<String>,
    pub remind_time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTodoAddOutcome {
    pub state: &'static str, // "saved" | "replayed" | "deleted"
    pub id: String,
    pub text: String,
    pub due_date: Option<String>,
    pub remind_time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTodoBatchItemOutcome {
    pub id: String,
    pub text: String,
    pub due_date: Option<String>,
    pub remind_time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTodoBatchOutcome {
    pub state: &'static str, // "saved" | "replayed" | "deleted"
    pub batch_id: String,
    pub items: Vec<ExternalTodoBatchItemOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteTodoOutcome {
    pub id: String,
    pub text: String,
    pub already_done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoBatchOutcome {
    pub batch_id: String,
    pub removed_ids: Vec<String>,
    pub skipped_user_modified_ids: Vec<String>,
    pub skipped_other_token_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TodoListCounts {
    pub all: usize,
    pub today: usize,
    pub upcoming: usize,
    pub missed: usize,
    pub done: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TodoListItemSummary {
    pub id: String,
    pub title: String,
    pub done: bool,
    pub status: &'static str, // "today" | "upcoming" | "missed" | "done"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remind_time: Option<String>,
    pub repeat: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    pub user_modified: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TodoListPage {
    pub view: String,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub has_more: bool,
    pub counts: TodoListCounts,
    pub items: Vec<TodoListItemSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalTodoError {
    InvalidArgument(String),
    UnsupportedValue(String),
    KeyConflict(String),
    NotFound(String),
    SaveFailed(String),
}

impl ExternalTodoError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidArgument(_) => "INVALID_ARGUMENT",
            Self::UnsupportedValue(_) => "UNSUPPORTED_VALUE",
            Self::KeyConflict(_) => "KEY_CONFLICT",
            Self::NotFound(_) => "NOT_FOUND",
            Self::SaveFailed(_) => "SAVE_FAILED",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::InvalidArgument(m)
            | Self::UnsupportedValue(m)
            | Self::KeyConflict(m)
            | Self::NotFound(m)
            | Self::SaveFailed(m) => m,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoExternalTodoOutcome {
    Removed { id: String, text: String },
    UserModified { text: String },
    NotFound,
}

fn fnv1a_feed(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn compute_todo_params_hash(
    text: &str,
    due_date: Option<&str>,
    remind_time: Option<&str>,
) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    fnv1a_feed(&mut h, text.as_bytes());
    if due_date.is_some() || remind_time.is_some() {
        fnv1a_feed(&mut h, &[0x1f]);
        if let Some(d) = due_date {
            fnv1a_feed(&mut h, d.as_bytes());
        }
        fnv1a_feed(&mut h, &[0x1f]);
        if let Some(t) = remind_time {
            fnv1a_feed(&mut h, t.as_bytes());
        }
    }
    format!("{h:016x}")
}

fn compute_todo_batch_params_hash(items: &[(String, Option<String>, Option<String>)]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (text, due_date, remind_time) in items {
        fnv1a_feed(&mut h, text.as_bytes());
        fnv1a_feed(&mut h, &[0x1f]);
        if let Some(d) = due_date {
            fnv1a_feed(&mut h, d.as_bytes());
        }
        fnv1a_feed(&mut h, &[0x1f]);
        if let Some(t) = remind_time {
            fnv1a_feed(&mut h, t.as_bytes());
        }
        fnv1a_feed(&mut h, &[0x1e]);
    }
    format!("{h:016x}")
}

fn normalize_external_todo_input(
    raw_text: &str,
    raw_due_date: Option<&str>,
    raw_remind_time: Option<&str>,
) -> Result<(String, Option<String>, Option<String>), ExternalTodoError> {
    let cleaned: String = raw_text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_EXTERNAL_TODO_CHARS)
        .collect();
    if cleaned.is_empty() {
        return Err(ExternalTodoError::InvalidArgument(
            "待办标题不能为空".into(),
        ));
    }
    let due_date = match raw_due_date.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => {
            let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| {
                ExternalTodoError::InvalidArgument(format!(
                    "due_date 格式错误（需 YYYY-MM-DD）：{raw}"
                ))
            })?;
            Some(parsed.format("%Y-%m-%d").to_string())
        }
    };
    let remind_time = match raw_remind_time.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => {
            let mins = Settings::parse_hhmm(raw).ok_or_else(|| {
                ExternalTodoError::InvalidArgument(format!(
                    "remind_time 格式错误（需 24 小时制 HH:MM）：{raw}"
                ))
            })?;
            Some(format!("{:02}:{:02}", mins / 60, mins % 60))
        }
    };
    Ok((cleaned, due_date, remind_time))
}

/// 轻量待办事项（支持 7 位星期重复掩码、可选定时提醒与每 15 分钟催办，跨天纯函数恢复）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TodoItem {
    #[serde(default)]
    pub id: String,
    pub text: String,
    /// 0 = 单次；bit 0..6 = 周一..周日
    #[serde(default)]
    pub repeat_mask: u8,
    #[serde(default)]
    pub done_once: bool,
    #[serde(default)]
    pub done_on: Option<String>,
    /// 可选定时提醒时刻（"HH:MM"，24 小时制）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_time: Option<String>,
    /// 到点未完成时是否每 15 分钟再提醒一次，直到当天勾选完成
    #[serde(default)]
    pub nag_until_done: bool,
    /// 当天创建的时刻已早于当前时间时记录当日日期，避免保存瞬间误弹过期提醒（次日自动失效）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute_remind_on: Option<String>,
    /// 可选单次目标日期（"YYYY-MM-DD"，仅对单次待办 `repeat_mask == 0` 生效；旧版回退可安全忽略）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_date: Option<String>,
    /// 外部写入幂等键（可选，仅传入 `request_key` 时记录）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_key: Option<TodoOriginKey>,
    /// 服务端赋予的不可伪造来源标签（如 `"Codex / MCP"`、`"本地脚本"`）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// 创建该条目的令牌 ID（供 `todo_undo_batch` 校验令牌归属，不存密钥明文）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_token_id: Option<String>,
    /// 批量创建批次 ID（仅 `todo_add_batch` 写入，供 `todo_undo_batch` 精确撤回整批）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    /// 用户是否在桌面端手动编辑过此条目（用于按 ID / 批次撤销保护）
    #[serde(default)]
    pub user_modified: bool,
}

impl TodoItem {
    pub fn new(text: String, repeat_mask: u8) -> Self {
        Self::new_scheduled(text, repeat_mask, None, false)
    }

    pub fn new_scheduled(
        text: String,
        repeat_mask: u8,
        remind_time: Option<String>,
        nag_until_done: bool,
    ) -> Self {
        let normalized_time = remind_time
            .as_deref()
            .and_then(Settings::parse_hhmm)
            .map(|m| format!("{:02}:{:02}", m / 60, m % 60));
        let nag = normalized_time.is_some() && nag_until_done;
        Self {
            id: generate_todo_id(),
            text,
            repeat_mask: repeat_mask & 0b0111_1111,
            done_once: false,
            done_on: None,
            remind_time: normalized_time,
            nag_until_done: nag,
            mute_remind_on: None,
            due_date: None,
            origin_key: None,
            created_by: None,
            created_token_id: None,
            batch_id: None,
            user_modified: false,
        }
    }

    pub fn due_naive_date(&self) -> Option<NaiveDate> {
        if self.is_repeating() {
            return None;
        }
        self.due_date
            .as_deref()
            .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
    }

    /// 供界面展示的简洁日期标签（同年份显示 `MM-DD`，跨年显示 `YYYY-MM-DD`）。
    pub fn short_due_date_label(&self, today: NaiveDate) -> Option<String> {
        let d = self.due_naive_date()?;
        if d.year() == today.year() {
            Some(d.format("%m-%d").to_string())
        } else {
            Some(d.format("%Y-%m-%d").to_string())
        }
    }

    /// 是否属于「即将」视图（未来日期的单次待办，或非今日执行的重复计划）。
    pub fn is_upcoming_on(&self, today: NaiveDate) -> bool {
        if self.is_repeating() {
            !self.scheduled_on(today)
        } else {
            !self.done_once && self.due_naive_date().is_some_and(|d| d > today)
        }
    }

    /// 是否属于「已错过」归档（跨日未完成的指定日期单次待办，或当日定时单次待办因休眠/离屏错过提醒窗口且非催办模式）。
    pub fn is_missed_on(&self, today: NaiveDate, today_str: &str, now_minutes: u16) -> bool {
        if self.is_repeating() || self.done_once {
            return false;
        }
        let Some(d) = self.due_naive_date() else {
            return false;
        };
        if d < today {
            return true;
        }
        if d == today && !self.nag_until_done && !self.is_muted_today(today_str) {
            return self
                .remind_minutes()
                .is_some_and(|target| now_minutes > target.saturating_add(15));
        }
        false
    }

    /// 若在新建/修改时设定的提醒时刻已经早于当前时间，标记今日静默，避免保存瞬间误弹过期催办。
    pub fn with_today_past_guard(mut self, today_str: &str, now_minutes: u16) -> Self {
        if self
            .remind_minutes()
            .is_some_and(|target| target < now_minutes)
        {
            self.mute_remind_on = Some(today_str.to_owned());
        } else {
            self.mute_remind_on = None;
        }
        self
    }

    pub fn is_muted_today(&self, today_str: &str) -> bool {
        self.mute_remind_on.as_deref() == Some(today_str)
    }

    pub fn normalized_remind_time(&self) -> Option<String> {
        self.remind_minutes()
            .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
    }

    pub fn remind_minutes(&self) -> Option<u16> {
        self.remind_time.as_deref().and_then(Settings::parse_hhmm)
    }

    pub fn is_due_undone(&self, today: NaiveDate, today_str: &str, now_minutes: u16) -> bool {
        if !self.scheduled_on(today) || self.is_done(today_str) || self.is_muted_today(today_str) {
            return false;
        }
        self.remind_minutes()
            .is_some_and(|target| now_minutes >= target)
    }

    pub fn is_repeating(&self) -> bool {
        self.repeat_mask != 0
    }

    pub fn schedule_label(&self) -> String {
        let m = self.repeat_mask & 0b0111_1111;
        match m {
            0 => "单次".into(),
            0b0111_1111 => "每天".into(),
            0b0001_1111 => "工作日".into(),
            0b0110_0000 => "周末".into(),
            _ => {
                const NAMES: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
                let parts: Vec<&str> = (0..7)
                    .filter(|b| (m & (1 << b)) != 0)
                    .map(|b| NAMES[b])
                    .collect();
                format!("周{}", parts.join("·"))
            }
        }
    }

    pub fn scheduled_on(&self, date: NaiveDate) -> bool {
        if !self.is_repeating() {
            return match self.due_naive_date() {
                Some(d) => d == date,
                None => true,
            };
        }
        let bit = date.weekday().num_days_from_monday() as u8;
        (self.repeat_mask & (1 << bit)) != 0
    }

    pub fn is_done(&self, today_str: &str) -> bool {
        if self.is_repeating() {
            self.done_on.as_deref() == Some(today_str)
        } else {
            self.done_once
        }
    }

    pub fn toggle(&mut self, today_str: &str) {
        if self.is_repeating() {
            if self.done_on.as_deref() == Some(today_str) {
                self.done_on = None;
            } else {
                self.done_on = Some(today_str.to_string());
            }
        } else {
            self.done_once = !self.done_once;
        }
    }
}

/// 可在每日状态中受控持久化并在过期后自动失效的轻量提醒种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersistedReminderKind {
    Water,
    Sedentary,
    Care,
    Todo,
}

/// 提醒生命周期状态（短气泡消失只代表弹窗结束，不代表用户已完成或忽略）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PersistedReminderState {
    Pending,
    Presented,
    Snoozed,
    Acknowledged,
    Dismissed,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedReminder {
    pub id: String,
    pub kind: PersistedReminderKind,
    pub state: PersistedReminderState,
    pub summary: String,
    pub created_unix: i64,
    pub expires_unix: i64,
    pub snooze_until_unix: Option<i64>,
    pub care_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_id: Option<String>,
}

impl Default for PersistedReminder {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: String::new(),
            created_unix: 0,
            expires_unix: 0,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: None,
        }
    }
}

/// 每日陪伴统计与毛线球置物架数据（持久化于 `daily-state.json`）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DailyState {
    pub today: String,
    pub water_cups: u32,
    pub water_hours: [u32; 24],
    pub stretch_breaks: u32,
    pub focus_sessions: u32,
    pub focus_minutes: u32,
    pub pet_strokes: u32,
    pub pet_meals_today: u32,
    pub pet_drinks_today: u32,
    pub companion_days: u32,
    /// 今日连续久坐已累计秒数（热更新/短重启自动续接，避免更新后久坐计时清零）。
    pub sedentary_secs: f64,
    /// 距离上次喝水或喝水提醒已过秒数（热更新/短重启自动续接）。
    pub water_elapsed_secs: f64,
    /// 最近一次落盘健康计时器的 Unix 秒时间戳。
    pub timers_saved_unix: i64,
    pub todos: Vec<TodoItem>,
    pub shelf_files: Vec<PathBuf>,
    /// 已发出的 AI 额度提醒按额度周期保留，可跨天和重新启动。
    pub ai_quota_alerts: crate::assist::ai_quota::QuotaAlertHistory,
    pub reminders: Vec<PersistedReminder>,
    /// 已删除外部待办的有界墓碑（同文件原子写，防重放复活）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todo_tombstones: Vec<TodoDeletionTombstone>,
    /// 已触发的待办计划槽位（格式 `"{todo_id}@{YYYY-MM-DD}T{HH:MM}"`，有界保留防跨日/休眠/重启重复响铃）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fired_todo_slots: Vec<String>,
}

pub(crate) enum TodoEdit {
    Toggle(usize),
    Remove(usize),
    Update {
        index: usize,
        text: String,
        repeat_mask: u8,
        remind_time: Option<String>,
        nag_until_done: bool,
    },
}

impl DailyState {
    fn prune_todo_reminders_for_id(&mut self, todo_id: &str) -> bool {
        let todo_id = todo_id.trim();
        if todo_id.is_empty() {
            return false;
        }
        let expected_rem_id = format!("todo-due-{todo_id}");
        let before = self.reminders.len();
        self.reminders.retain(|r| {
            !(r.kind == PersistedReminderKind::Todo
                && (r.todo_id.as_deref() == Some(todo_id) || r.id == expected_rem_id))
        });
        self.reminders.len() != before
    }

    fn prune_todo_tombstones(&mut self, now_unix: i64) {
        self.todo_tombstones
            .retain(|t| now_unix.saturating_sub(t.deleted_at_unix) <= TODO_TOMBSTONE_TTL_SECS);
        if self.todo_tombstones.len() > MAX_TODO_TOMBSTONES {
            let excess = self.todo_tombstones.len() - MAX_TODO_TOMBSTONES;
            self.todo_tombstones.drain(..excess);
        }
    }

    fn record_todo_tombstone(&mut self, removed: &TodoItem, now_unix: i64) {
        let Some(ok) = &removed.origin_key else {
            return;
        };
        self.prune_todo_tombstones(now_unix);
        self.todo_tombstones
            .retain(|t| !(t.token_id == ok.token_id && t.request_key == ok.request_key));
        self.todo_tombstones.push(TodoDeletionTombstone {
            token_id: ok.token_id.clone(),
            request_key: ok.request_key.clone(),
            params_hash: ok.params_hash.clone(),
            original_id: removed.id.clone(),
            deleted_at_unix: now_unix,
        });
        self.prune_todo_tombstones(now_unix);
    }

    pub fn todo_fire_slot(todo_id: &str, date_str: &str, remind_time: &str) -> String {
        format!("{}@{}T{}", todo_id.trim(), date_str.trim(), remind_time.trim())
    }

    pub fn has_fired_todo_slot(&self, todo_id: &str, date_str: &str, remind_time: &str) -> bool {
        let slot = Self::todo_fire_slot(todo_id, date_str, remind_time);
        self.fired_todo_slots.iter().any(|s| s == &slot)
    }

    pub fn record_fired_todo_slot(&mut self, todo_id: &str, date_str: &str, remind_time: &str) -> bool {
        let slot = Self::todo_fire_slot(todo_id, date_str, remind_time);
        if self.fired_todo_slots.iter().any(|s| s == &slot) {
            return false;
        }
        self.fired_todo_slots.push(slot);
        if self.fired_todo_slots.len() > MAX_FIRED_TODO_SLOTS {
            let excess = self.fired_todo_slots.len() - MAX_FIRED_TODO_SLOTS;
            self.fired_todo_slots.drain(..excess);
        }
        true
    }

    /// 供外部 API / MCP 与桌面统一调用的持久化校验新增入口：
    /// 写盘失败时回滚内存修改，绝不保留半条记录或发回成功回执。
    pub fn add_external_todo_checked(
        &mut self,
        raw_text: &str,
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoAddOutcome, ExternalTodoError> {
        self.add_external_todo_with_schedule_at(
            &Self::path(),
            ExternalTodoInput {
                title: raw_text.to_owned(),
                due_date: None,
                remind_time: None,
            },
            created_by,
            token_id,
            request_key,
            now_unix,
        )
    }

    pub fn add_external_todo_with_schedule(
        &mut self,
        input: ExternalTodoInput,
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoAddOutcome, ExternalTodoError> {
        self.add_external_todo_with_schedule_at(
            &Self::path(),
            input,
            created_by,
            token_id,
            request_key,
            now_unix,
        )
    }

    pub fn add_external_todo_checked_at(
        &mut self,
        path: &std::path::Path,
        raw_text: &str,
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoAddOutcome, ExternalTodoError> {
        self.add_external_todo_with_schedule_at(
            path,
            ExternalTodoInput {
                title: raw_text.to_owned(),
                due_date: None,
                remind_time: None,
            },
            created_by,
            token_id,
            request_key,
            now_unix,
        )
    }

    pub fn add_external_todo_with_schedule_at(
        &mut self,
        path: &std::path::Path,
        input: ExternalTodoInput,
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoAddOutcome, ExternalTodoError> {
        let (cleaned, due_date, remind_time) = normalize_external_todo_input(
            &input.title,
            input.due_date.as_deref(),
            input.remind_time.as_deref(),
        )?;
        let params_hash =
            compute_todo_params_hash(&cleaned, due_date.as_deref(), remind_time.as_deref());
        let normalized_token_id = token_id.map(str::trim).filter(|s| !s.is_empty());
        let origin_key = match (
            normalized_token_id,
            request_key.map(str::trim).filter(|s| !s.is_empty()),
        ) {
            (Some(tid), Some(rk)) => Some(TodoOriginKey {
                token_id: tid.to_owned(),
                request_key: rk.chars().take(128).collect(),
                params_hash: params_hash.clone(),
            }),
            _ => None,
        };

        self.prune_todo_tombstones(now_unix);
        if let Some(ref ok) = origin_key {
            if let Some(existing) = self.todos.iter().find(|t| {
                t.origin_key.as_ref().is_some_and(|eok| {
                    eok.token_id == ok.token_id && eok.request_key == ok.request_key
                })
            }) {
                let existing_hash = existing
                    .origin_key
                    .as_ref()
                    .map(|eok| eok.params_hash.as_str())
                    .unwrap_or("");
                if existing_hash != ok.params_hash {
                    return Err(ExternalTodoError::KeyConflict(format!(
                        "request_key '{}' 已被另一条不同内容的待办使用",
                        ok.request_key
                    )));
                }
                return Ok(ExternalTodoAddOutcome {
                    state: "replayed",
                    id: existing.id.clone(),
                    text: existing.text.clone(),
                    due_date: existing.due_date.clone(),
                    remind_time: existing.normalized_remind_time(),
                });
            }
            if let Some(tomb) = self
                .todo_tombstones
                .iter()
                .find(|t| t.token_id == ok.token_id && t.request_key == ok.request_key)
            {
                if tomb.params_hash != ok.params_hash {
                    return Err(ExternalTodoError::KeyConflict(format!(
                        "request_key '{}' 曾对应不同内容的已删除待办",
                        ok.request_key
                    )));
                }
                return Ok(ExternalTodoAddOutcome {
                    state: "deleted",
                    id: tomb.original_id.clone(),
                    text: cleaned,
                    due_date,
                    remind_time,
                });
            }
        }

        let mut item = TodoItem::new_scheduled(cleaned.clone(), 0, remind_time.clone(), false);
        let mut next_id = generate_todo_id();
        while self.todos.iter().any(|existing| existing.id == next_id) {
            next_id = generate_todo_id();
        }
        item.id = next_id.clone();
        item.due_date = due_date.clone();
        item.origin_key = origin_key;
        item.created_by = created_by;
        item.created_token_id = normalized_token_id.map(str::to_owned);
        self.todos.push(item);

        if let Err(err) = self.save_to_path(path) {
            self.todos.pop();
            return Err(ExternalTodoError::SaveFailed(err));
        }
        Ok(ExternalTodoAddOutcome {
            state: "saved",
            id: next_id,
            text: cleaned,
            due_date,
            remind_time,
        })
    }

    /// 阶段 2 批量原子写入待办（单批 1..=20 条，全校验、整批写盘、失败自动回滚，支持 `request_key` 幂等）。
    pub fn add_external_todo_batch_checked(
        &mut self,
        inputs: &[ExternalTodoInput],
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoBatchOutcome, ExternalTodoError> {
        self.add_external_todo_batch_checked_at(
            &Self::path(),
            inputs,
            created_by,
            token_id,
            request_key,
            now_unix,
        )
    }

    pub fn add_external_todo_batch_checked_at(
        &mut self,
        path: &std::path::Path,
        inputs: &[ExternalTodoInput],
        created_by: Option<String>,
        token_id: Option<&str>,
        request_key: Option<&str>,
        now_unix: i64,
    ) -> Result<ExternalTodoBatchOutcome, ExternalTodoError> {
        if inputs.is_empty() {
            return Err(ExternalTodoError::InvalidArgument(
                "批量待办 items 不能为空".into(),
            ));
        }
        if inputs.len() > MAX_TODO_BATCH_ITEMS {
            return Err(ExternalTodoError::UnsupportedValue(format!(
                "单批最多支持 {MAX_TODO_BATCH_ITEMS} 条待办，收到 {} 条",
                inputs.len()
            )));
        }

        let mut normalized = Vec::with_capacity(inputs.len());
        for (idx, item) in inputs.iter().enumerate() {
            let entry = normalize_external_todo_input(
                &item.title,
                item.due_date.as_deref(),
                item.remind_time.as_deref(),
            )
            .map_err(|err| {
                let msg = format!("第 {} 条待办无效：{}", idx + 1, err.message());
                match err {
                    ExternalTodoError::UnsupportedValue(_) => {
                        ExternalTodoError::UnsupportedValue(msg)
                    }
                    _ => ExternalTodoError::InvalidArgument(msg),
                }
            })?;
            normalized.push(entry);
        }

        let batch_hash = compute_todo_batch_params_hash(&normalized);
        let normalized_token_id = token_id.map(str::trim).filter(|s| !s.is_empty());
        let batch_rk = request_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|rk| rk.chars().take(128).collect::<String>());

        self.prune_todo_tombstones(now_unix);
        if let (Some(tid), Some(rk)) = (normalized_token_id, batch_rk.as_deref()) {
            let existing: Vec<&TodoItem> = self
                .todos
                .iter()
                .filter(|t| {
                    t.origin_key
                        .as_ref()
                        .is_some_and(|eok| eok.token_id == tid && eok.request_key == rk)
                })
                .collect();
            if !existing.is_empty() {
                let first_hash = existing[0]
                    .origin_key
                    .as_ref()
                    .map(|ok| ok.params_hash.as_str())
                    .unwrap_or("");
                if first_hash != batch_hash {
                    return Err(ExternalTodoError::KeyConflict(format!(
                        "request_key '{rk}' 已被另一批不同内容的待办使用"
                    )));
                }
                let batch_id = existing[0].batch_id.clone().unwrap_or_default();
                let items = existing
                    .iter()
                    .map(|t| ExternalTodoBatchItemOutcome {
                        id: t.id.clone(),
                        text: t.text.clone(),
                        due_date: t.due_date.clone(),
                        remind_time: t.normalized_remind_time(),
                    })
                    .collect();
                return Ok(ExternalTodoBatchOutcome {
                    state: "replayed",
                    batch_id,
                    items,
                });
            }
            if let Some(tomb) = self
                .todo_tombstones
                .iter()
                .find(|t| t.token_id == tid && t.request_key == rk)
            {
                if tomb.params_hash != batch_hash {
                    return Err(ExternalTodoError::KeyConflict(format!(
                        "request_key '{rk}' 曾对应另一批已删除待办"
                    )));
                }
                return Ok(ExternalTodoBatchOutcome {
                    state: "deleted",
                    batch_id: String::new(),
                    items: Vec::new(),
                });
            }
        }

        let batch_id = generate_todo_batch_id();
        let before_len = self.todos.len();
        let mut created_outcomes = Vec::with_capacity(normalized.len());

        for (text, due_date, remind_time) in normalized {
            let mut item = TodoItem::new_scheduled(text.clone(), 0, remind_time.clone(), false);
            let mut next_id = generate_todo_id();
            while self.todos.iter().any(|existing| existing.id == next_id) {
                next_id = generate_todo_id();
            }
            item.id = next_id.clone();
            item.due_date = due_date.clone();
            item.batch_id = Some(batch_id.clone());
            item.created_by = created_by.clone();
            item.created_token_id = normalized_token_id.map(str::to_owned);
            if let (Some(tid), Some(rk)) = (normalized_token_id, batch_rk.as_deref()) {
                item.origin_key = Some(TodoOriginKey {
                    token_id: tid.to_owned(),
                    request_key: rk.to_owned(),
                    params_hash: batch_hash.clone(),
                });
            }
            self.todos.push(item);
            created_outcomes.push(ExternalTodoBatchItemOutcome {
                id: next_id,
                text,
                due_date,
                remind_time,
            });
        }

        if let Err(err) = self.save_to_path(path) {
            self.todos.truncate(before_len);
            return Err(ExternalTodoError::SaveFailed(err));
        }

        Ok(ExternalTodoBatchOutcome {
            state: "saved",
            batch_id,
            items: created_outcomes,
        })
    }

    /// 阶段 2 分页查询待办（支持 `all` / `today` / `upcoming` / `missed` / `done` 视图）。
    pub fn list_todos_paginated(
        &self,
        today: NaiveDate,
        today_str: &str,
        now_minutes: u16,
        view: &str,
        offset: usize,
        limit: usize,
    ) -> Result<TodoListPage, ExternalTodoError> {
        let view_norm = match view.trim().to_ascii_lowercase().as_str() {
            "" | "all" => "all",
            "today" => "today",
            "upcoming" => "upcoming",
            "missed" => "missed",
            "done" => "done",
            other => {
                return Err(ExternalTodoError::InvalidArgument(format!(
                    "不支持的 view：'{other}'（可选 all / today / upcoming / missed / done）"
                )));
            }
        };
        let clamped_limit = limit.clamp(1, 50);

        let mut counts = TodoListCounts {
            all: self.todos.len(),
            today: 0,
            upcoming: 0,
            missed: 0,
            done: 0,
        };
        let mut classified: Vec<TodoListItemSummary> = Vec::with_capacity(self.todos.len());
        for item in &self.todos {
            let done = item.is_done(today_str);
            let status = if done {
                counts.done += 1;
                "done"
            } else if item.is_missed_on(today, today_str, now_minutes) {
                counts.missed += 1;
                "missed"
            } else if item.is_upcoming_on(today) {
                counts.upcoming += 1;
                "upcoming"
            } else {
                counts.today += 1;
                "today"
            };
            classified.push(TodoListItemSummary {
                id: item.id.clone(),
                title: item.text.clone(),
                done,
                status,
                due_date: item.due_date.clone(),
                remind_time: item.normalized_remind_time(),
                repeat: item.schedule_label(),
                created_by: item.created_by.clone(),
                batch_id: item.batch_id.clone(),
                user_modified: item.user_modified,
            });
        }

        let filtered: Vec<TodoListItemSummary> = classified
            .into_iter()
            .filter(|item| view_norm == "all" || item.status == view_norm)
            .collect();
        let total = filtered.len();
        let start = offset.min(total);
        let end = start.saturating_add(clamped_limit).min(total);
        let page_items = filtered[start..end].to_vec();
        Ok(TodoListPage {
            view: view_norm.to_owned(),
            total,
            offset: start,
            limit: clamped_limit,
            has_more: end < total,
            counts,
            items: page_items,
        })
    }

    /// 阶段 2 按 ID 校验完成待办（写盘失败回滚，未找到返回 `NOT_FOUND`）。
    pub fn complete_todo_by_id_checked(
        &mut self,
        id: &str,
        today_str: &str,
    ) -> Result<CompleteTodoOutcome, ExternalTodoError> {
        self.complete_todo_by_id_checked_at(&Self::path(), id, today_str)
    }

    pub fn complete_todo_by_id_checked_at(
        &mut self,
        path: &std::path::Path,
        id: &str,
        today_str: &str,
    ) -> Result<CompleteTodoOutcome, ExternalTodoError> {
        let id = id.trim();
        if id.is_empty() {
            return Err(ExternalTodoError::InvalidArgument("待办 id 不能为空".into()));
        }
        let Some(pos) = self.todos.iter().position(|t| t.id == id) else {
            return Err(ExternalTodoError::NotFound(format!("未找到待办：{id}")));
        };
        let prev_item = self.todos[pos].clone();
        let prev_reminders = self.reminders.clone();
        let already_done = prev_item.is_done(today_str);
        if !already_done {
            if self.todos[pos].is_repeating() {
                self.todos[pos].done_on = Some(today_str.to_owned());
            } else {
                self.todos[pos].done_once = true;
            }
            self.prune_todo_reminders_for_id(id);
            if let Err(err) = self.save_to_path(path) {
                self.todos[pos] = prev_item;
                self.reminders = prev_reminders;
                return Err(ExternalTodoError::SaveFailed(err));
            }
        }
        Ok(CompleteTodoOutcome {
            id: self.todos[pos].id.clone(),
            text: self.todos[pos].text.clone(),
            already_done,
        })
    }

    /// 阶段 2 整批撤销待办：仅撤销同 `batch_id`、同 `token_id` 且用户未手改的条目；写盘失败原子回滚。
    pub fn undo_external_todo_batch_checked(
        &mut self,
        batch_id: &str,
        token_id: &str,
        now_unix: i64,
    ) -> Result<UndoBatchOutcome, ExternalTodoError> {
        self.undo_external_todo_batch_checked_at(&Self::path(), batch_id, token_id, now_unix)
    }

    pub fn undo_external_todo_batch_checked_at(
        &mut self,
        path: &std::path::Path,
        batch_id: &str,
        token_id: &str,
        now_unix: i64,
    ) -> Result<UndoBatchOutcome, ExternalTodoError> {
        let batch_id = batch_id.trim();
        let token_id = token_id.trim();
        if batch_id.is_empty() {
            return Err(ExternalTodoError::InvalidArgument(
                "batch_id 不能为空".into(),
            ));
        }
        if !self
            .todos
            .iter()
            .any(|t| t.batch_id.as_deref() == Some(batch_id))
        {
            return Err(ExternalTodoError::NotFound(format!(
                "未找到批次待办：{batch_id}"
            )));
        }

        let prev_todos = self.todos.clone();
        let prev_tombstones = self.todo_tombstones.clone();
        let prev_reminders = self.reminders.clone();

        let mut removed_ids = Vec::new();
        let mut skipped_user_modified_ids = Vec::new();
        let mut skipped_other_token_count = 0usize;
        let mut removed_items = Vec::new();

        let mut kept = Vec::with_capacity(self.todos.len());
        for item in self.todos.drain(..) {
            if item.batch_id.as_deref() != Some(batch_id) {
                kept.push(item);
                continue;
            }
            let owner_matches = item.created_token_id.as_deref() == Some(token_id)
                || item
                    .origin_key
                    .as_ref()
                    .is_some_and(|ok| ok.token_id == token_id);
            if !owner_matches {
                skipped_other_token_count += 1;
                kept.push(item);
                continue;
            }
            if item.user_modified {
                skipped_user_modified_ids.push(item.id.clone());
                kept.push(item);
                continue;
            }
            removed_ids.push(item.id.clone());
            removed_items.push(item);
        }
        self.todos = kept;

        for rem in &removed_items {
            self.record_todo_tombstone(rem, now_unix);
            self.prune_todo_reminders_for_id(&rem.id);
        }

        if !removed_ids.is_empty() {
            if let Err(err) = self.save_to_path(path) {
                self.todos = prev_todos;
                self.todo_tombstones = prev_tombstones;
                self.reminders = prev_reminders;
                return Err(ExternalTodoError::SaveFailed(err));
            }
        }

        Ok(UndoBatchOutcome {
            batch_id: batch_id.to_owned(),
            removed_ids,
            skipped_user_modified_ids,
            skipped_other_token_count,
        })
    }

    /// 二次确认后强制按 ID 撤销已手动编辑的外部待办。
    pub fn force_undo_external_todo_by_id(
        &mut self,
        id: &str,
        now_unix: i64,
    ) -> Result<UndoExternalTodoOutcome, String> {
        self.force_undo_external_todo_by_id_at(&Self::path(), id, now_unix)
    }

    pub fn force_undo_external_todo_by_id_at(
        &mut self,
        path: &std::path::Path,
        id: &str,
        now_unix: i64,
    ) -> Result<UndoExternalTodoOutcome, String> {
        let id = id.trim();
        let Some(pos) = self.todos.iter().position(|t| t.id == id) else {
            return Ok(UndoExternalTodoOutcome::NotFound);
        };
        let removed = self.todos.remove(pos);
        let prev_tombstones = self.todo_tombstones.clone();
        self.record_todo_tombstone(&removed, now_unix);
        self.prune_todo_reminders_for_id(&removed.id);
        if let Err(err) = self.save_to_path(path) {
            self.todos.insert(pos, removed);
            self.todo_tombstones = prev_tombstones;
            return Err(err);
        }
        Ok(UndoExternalTodoOutcome::Removed {
            id: removed.id,
            text: removed.text,
        })
    }

    /// 按具体记录 `id` 精确撤销外部创建的待办；若用户已手动编辑则不静默覆盖。
    pub fn undo_external_todo_by_id(
        &mut self,
        id: &str,
        now_unix: i64,
    ) -> Result<UndoExternalTodoOutcome, String> {
        self.undo_external_todo_by_id_at(&Self::path(), id, now_unix)
    }

    pub fn undo_external_todo_by_id_at(
        &mut self,
        path: &std::path::Path,
        id: &str,
        now_unix: i64,
    ) -> Result<UndoExternalTodoOutcome, String> {
        let id = id.trim();
        let Some(pos) = self.todos.iter().position(|t| t.id == id) else {
            return Ok(UndoExternalTodoOutcome::NotFound);
        };
        if self.todos[pos].user_modified {
            return Ok(UndoExternalTodoOutcome::UserModified {
                text: self.todos[pos].text.clone(),
            });
        }
        let removed = self.todos.remove(pos);
        let prev_tombstones = self.todo_tombstones.clone();
        self.record_todo_tombstone(&removed, now_unix);
        self.prune_todo_reminders_for_id(&removed.id);
        if let Err(err) = self.save_to_path(path) {
            self.todos.insert(pos, removed);
            self.todo_tombstones = prev_tombstones;
            return Err(err);
        }
        Ok(UndoExternalTodoOutcome::Removed {
            id: removed.id,
            text: removed.text,
        })
    }

    pub fn add_todo_item(&mut self, mut item: TodoItem) {
        let trimmed = item.text.trim();
        if trimmed.is_empty() {
            return;
        }
        item.text = trimmed.to_owned();
        item.repeat_mask &= 0b0111_1111;
        item.remind_time = item.normalized_remind_time();
        if item.remind_time.is_none() {
            item.nag_until_done = false;
            item.mute_remind_on = None;
        }
        let trimmed_id = item.id.trim().to_owned();
        if trimmed_id.is_empty() || self.todos.iter().any(|existing| existing.id == trimmed_id) {
            let mut next_id = generate_todo_id();
            while self.todos.iter().any(|existing| existing.id == next_id) {
                next_id = generate_todo_id();
            }
            item.id = next_id;
        } else {
            item.id = trimmed_id;
        }
        self.todos.push(item);
        self.save();
    }

    pub fn complete_todo_by_id(&mut self, id: &str, today_str: &str) -> Option<String> {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        let title = {
            let item = self.todos.iter_mut().find(|t| t.id == id)?;
            if item.is_repeating() {
                item.done_on = Some(today_str.to_owned());
            } else {
                item.done_once = true;
            }
            item.text.clone()
        };
        self.prune_todo_reminders_for_id(id);
        self.save();
        Some(title)
    }

    pub(crate) fn add_todo(&mut self, draft: &mut String, repeat_mask: u8) -> bool {
        let text = draft.trim();
        if text.is_empty() {
            return false;
        }
        self.add_todo_item(TodoItem::new(text.to_owned(), repeat_mask));
        draft.clear();
        true
    }

    pub(crate) fn edit_todos(
        &mut self,
        today: &str,
        edits: impl IntoIterator<Item = TodoEdit>,
    ) {
        self.edit_todos_at(today, None, edits);
    }

    pub(crate) fn edit_todos_at(
        &mut self,
        today: &str,
        now_minutes: Option<u16>,
        edits: impl IntoIterator<Item = TodoEdit>,
    ) {
        let mut changed = false;
        for edit in edits {
            match edit {
                TodoEdit::Toggle(index) => {
                    if let Some(item) = self.todos.get_mut(index) {
                        item.toggle(today);
                        let done_now = item.is_done(today);
                        let todo_id = item.id.clone();
                        if done_now {
                            self.prune_todo_reminders_for_id(&todo_id);
                        }
                        changed = true;
                    }
                }
                TodoEdit::Remove(index) if index < self.todos.len() => {
                    let removed = self.todos.remove(index);
                    let now_unix = crate::shell::system_clock::local_now().timestamp();
                    self.record_todo_tombstone(&removed, now_unix);
                    self.prune_todo_reminders_for_id(&removed.id);
                    changed = true;
                }
                TodoEdit::Remove(_) => {}
                TodoEdit::Update {
                    index,
                    text,
                    repeat_mask,
                    remind_time,
                    nag_until_done,
                } => {
                    if let Some(item) = self.todos.get_mut(index) {
                        let text = text.trim();
                        let repeat_mask = repeat_mask & 0b0111_1111;
                        let normalized_time = remind_time
                            .as_deref()
                            .and_then(Settings::parse_hhmm)
                            .map(|m| format!("{:02}:{:02}", m / 60, m % 60));
                        let effective_nag = normalized_time.is_some() && nag_until_done;
                        if !text.is_empty()
                            && (item.text != text
                                || item.repeat_mask != repeat_mask
                                || item.remind_time != normalized_time
                                || item.nag_until_done != effective_nag)
                        {
                            let was_done = item.is_done(today);
                            if item.is_repeating() != (repeat_mask != 0) {
                                item.done_once = repeat_mask == 0 && was_done;
                                item.done_on =
                                    (repeat_mask != 0 && was_done).then(|| today.to_owned());
                            }
                            let time_changed = item.remind_time != normalized_time;
                            let repeat_changed = item.repeat_mask != repeat_mask;
                            let nag_enabled = !item.nag_until_done && effective_nag;
                            let todo_id = item.id.clone();
                            item.text = text.to_owned();
                            item.repeat_mask = repeat_mask;
                            if repeat_mask != 0 {
                                item.due_date = None;
                            }
                            item.remind_time = normalized_time.clone();
                            item.nag_until_done = effective_nag;
                            item.user_modified = true;
                            if normalized_time.is_none() {
                                item.mute_remind_on = None;
                            } else if time_changed {
                                let muted_today = now_minutes.is_some_and(|now_m| {
                                    normalized_time
                                        .as_deref()
                                        .and_then(Settings::parse_hhmm)
                                        .is_some_and(|target| target < now_m)
                                });
                                item.mute_remind_on = muted_today.then(|| today.to_owned());
                            }
                            if normalized_time.is_none()
                                || time_changed
                                || repeat_changed
                                || nag_enabled
                            {
                                self.prune_todo_reminders_for_id(&todo_id);
                            } else if let Some(rt) = &normalized_time {
                                let expected_rem_id = format!("todo-due-{todo_id}");
                                for rem in &mut self.reminders {
                                    if rem.kind == PersistedReminderKind::Todo
                                        && (rem.todo_id.as_deref() == Some(todo_id.as_str())
                                            || rem.id == expected_rem_id)
                                    {
                                        rem.summary = format!("{text} · {rt}");
                                    }
                                }
                            }
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            self.save();
        }
    }

    pub fn path() -> PathBuf {
        config_dir().join("daily-state.json")
    }

    pub(super) fn last_good_path(path: &std::path::Path) -> PathBuf {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("daily-state");
        path.with_file_name(format!("{stem}.last-good.json"))
    }

    fn preserve_corrupt_backup(path: &std::path::Path, bytes: &[u8]) {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("daily-state.json");
        let mut backup = path.with_file_name(format!("{file_name}.corrupt-{ts}.bak"));
        if backup.exists() {
            for seq in 1u32..=1000 {
                let candidate =
                    path.with_file_name(format!("{file_name}.corrupt-{ts}-{seq}.bak"));
                if !candidate.exists() {
                    backup = candidate;
                    break;
                }
            }
        }
        let _ = std::fs::write(&backup, bytes);
    }

    pub(super) fn sanitize_loaded(&mut self) {
        if !self.sedentary_secs.is_finite() || self.sedentary_secs < 0.0 {
            self.sedentary_secs = 0.0;
        }
        if !self.water_elapsed_secs.is_finite() || self.water_elapsed_secs < 0.0 {
            self.water_elapsed_secs = 0.0;
        }
        let mut seen_ids = BTreeSet::new();
        for (idx, item) in self.todos.iter_mut().enumerate() {
            item.repeat_mask &= 0b0111_1111;
            item.remind_time = item.normalized_remind_time();
            if item.is_repeating() {
                item.due_date = None;
            } else {
                item.due_date = item
                    .due_naive_date()
                    .map(|d| d.format("%Y-%m-%d").to_string());
            }
            if item.remind_time.is_none() {
                item.nag_until_done = false;
                item.mute_remind_on = None;
            }
            let trimmed = item.id.trim().to_owned();
            if trimmed.is_empty() || !seen_ids.insert(trimmed.clone()) {
                let mut candidate = format!("todo-legacy-{idx}");
                let mut suffix = 1usize;
                while !seen_ids.insert(candidate.clone()) {
                    candidate = format!("todo-legacy-{idx}-{suffix}");
                    suffix += 1;
                }
                item.id = candidate;
            } else {
                item.id = trimmed;
            }
        }
        let today = self.today.clone();
        let valid_todos: BTreeMap<String, bool> = self
            .todos
            .iter()
            .map(|t| {
                let is_done = if t.is_repeating() {
                    !today.is_empty() && t.is_done(&today)
                } else {
                    t.done_once
                };
                (t.id.clone(), is_done)
            })
            .collect();
        self.reminders.retain(|r| {
            if r.kind != PersistedReminderKind::Todo {
                return true;
            }
            let tid = r
                .todo_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| r.id.strip_prefix("todo-due-").filter(|s| !s.trim().is_empty()));
            match tid.and_then(|id| valid_todos.get(id)) {
                Some(&is_done_today) => !is_done_today,
                None => false,
            }
        });
        if self.fired_todo_slots.len() > MAX_FIRED_TODO_SLOTS {
            let excess = self.fired_todo_slots.len() - MAX_FIRED_TODO_SLOTS;
            self.fired_todo_slots.drain(..excess);
        }
    }

    fn try_load_last_good(path: &std::path::Path) -> Option<Self> {
        let backup_path = Self::last_good_path(path);
        let bytes = std::fs::read(&backup_path).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let mut parsed = serde_json::from_slice::<Self>(&bytes).ok()?;
        if parsed.today.trim().is_empty() {
            return None;
        }
        parsed.sanitize_loaded();
        Some(parsed)
    }

    pub fn load(today_str: &str) -> Self {
        Self::load_from_path(&Self::path(), today_str)
    }

    pub(super) fn load_from_path(path: &std::path::Path, today_str: &str) -> Self {
        let (mut state, allow_rollover_save, recovered_from_backup) =
            Self::load_raw_from_path_detailed(path);
        if allow_rollover_save {
            let rolled = state.rollover_if_needed_at(path, today_str);
            if !rolled && recovered_from_backup {
                // 同日从 last-good 备份恢复：损坏原文件已另存为 .corrupt-*.bak，立即写回健康主文件
                let _ = state.save_to_path(path);
            }
        } else if state.today.is_empty() {
            state.today = today_str.to_string();
        }
        state.prune_expired_reminders(crate::shell::system_clock::local_now().timestamp());
        state
    }

    #[cfg(test)]
    pub(super) fn load_raw_from_path(path: &std::path::Path) -> (Self, bool) {
        let (state, allow_save, _) = Self::load_raw_from_path_detailed(path);
        (state, allow_save)
    }

    fn load_raw_from_path_detailed(path: &std::path::Path) -> (Self, bool, bool) {
        let mut last_bytes = None;
        let mut not_found = false;
        for attempt in 0..5 {
            match std::fs::read(path) {
                Ok(b) => {
                    last_bytes = Some(b);
                    break;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    not_found = true;
                    break;
                }
                Err(_) if attempt < 4 => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
        if not_found {
            // 场景 A：首次启动或主文件缺失；若存在有效 last-good 备份则优先恢复
            if let Some(recovered) = Self::try_load_last_good(path) {
                return (recovered, true, true);
            }
            return (Self::default(), true, false);
        }
        let Some(bytes) = last_bytes else {
            // 场景 B：文件存在但暂时被占用/不可读（5×20ms 均失败），绝不用空白默认值覆盖磁盘记录
            return (Self::default(), false, false);
        };
        if bytes.is_empty() {
            // 场景 C（0 字节截断）：先留存备份再尝试从 last-good 恢复；无有效备份时禁止启动覆盖原文件
            Self::preserve_corrupt_backup(path, &bytes);
            if let Some(recovered) = Self::try_load_last_good(path) {
                return (recovered, true, true);
            }
            return (Self::default(), false, false);
        }
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut parsed) => {
                // 场景 D：主文件 JSON 合法
                parsed.sanitize_loaded();
                (parsed, true, false)
            }
            Err(_) => {
                // 场景 C（JSON 损坏）：先留存备份再尝试从 last-good 恢复；无有效备份时禁止启动覆盖原文件
                Self::preserve_corrupt_backup(path, &bytes);
                if let Some(recovered) = Self::try_load_last_good(path) {
                    return (recovered, true, true);
                }
                (Self::default(), false, false)
            }
        }
    }

    /// 同步运行中的久坐/喝水计时器到持久化结构；当变化超过 `min_delta_secs` 或 `force` 时返回 `true`。
    pub fn sync_health_timers(
        &mut self,
        sedentary_secs: f64,
        water_elapsed_secs: f64,
        now_unix: i64,
        min_delta_secs: f64,
        force: bool,
    ) -> bool {
        let sed = if sedentary_secs.is_finite() {
            sedentary_secs.max(0.0)
        } else {
            0.0
        };
        let wat = if water_elapsed_secs.is_finite() {
            water_elapsed_secs.max(0.0)
        } else {
            0.0
        };
        let sed_diff = (self.sedentary_secs - sed).abs();
        let wat_diff = (self.water_elapsed_secs - wat).abs();
        if !force && self.timers_saved_unix > 0 && sed_diff < min_delta_secs && wat_diff < min_delta_secs
        {
            return false;
        }
        self.sedentary_secs = sed;
        self.water_elapsed_secs = wat;
        self.timers_saved_unix = now_unix;
        true
    }

    pub fn prune_expired_reminders(&mut self, now_unix: i64) {
        self.reminders.retain(|r| {
            let state_keepable = matches!(
                r.state,
                PersistedReminderState::Pending
                    | PersistedReminderState::Presented
                    | PersistedReminderState::Snoozed
            ) || (r.kind == PersistedReminderKind::Todo
                && matches!(
                    r.state,
                    PersistedReminderState::Dismissed | PersistedReminderState::Acknowledged
                ));
            state_keepable && r.expires_unix > now_unix && r.created_unix <= now_unix + 300
        });
    }

    pub fn rollover_if_needed(&mut self, today_str: &str) {
        self.rollover_if_needed_at(&Self::path(), today_str);
    }

    fn rollover_if_needed_at(&mut self, path: &std::path::Path, today_str: &str) -> bool {
        if self.today != today_str {
            let was_empty = self.today.is_empty();
            self.today = today_str.to_string();
            if !was_empty {
                self.water_cups = 0;
                self.water_hours = [0; 24];
                self.stretch_breaks = 0;
                self.focus_sessions = 0;
                self.focus_minutes = 0;
                self.pet_strokes = 0;
                self.pet_meals_today = 0;
                self.pet_drinks_today = 0;
                self.sedentary_secs = 0.0;
                self.water_elapsed_secs = 0.0;
                self.timers_saved_unix = 0;
                self.reminders.clear();
            }
            self.companion_days = self.companion_days.saturating_add(1);
            let _ = self.save_to_path(path);
            true
        } else {
            false
        }
    }

    pub fn save(&self) {
        let _ = self.save_checked();
    }

    pub fn save_checked(&self) -> Result<(), String> {
        self.save_to_path(&Self::path())
    }

    pub(super) fn save_to_path(&self, path: &std::path::Path) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| format!("序列化陪伴记录失败：{e}"))?;
        atomic_write(path, &bytes).map_err(|e| format!("写入陪伴记录失败：{e}"))?;
        if !self.today.trim().is_empty() {
            let backup_path = Self::last_good_path(path);
            let _ = atomic_write(&backup_path, &bytes);
        }
        Ok(())
    }
}
