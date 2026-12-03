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

/// 职场常用定时待办一键预设（仅定时提醒，不含周报生成）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoPreset {
    /// 上下班打卡（工作日 上班时间 + 下班时间，持续催办）
    WorkClockInOut,
    /// 周五交周报（每周五 16:30，持续催办）
    FridayWeeklyReport,
}

/// 轻量待办事项（支持 7 位星期重复掩码、可选定时提醒与持续温和催办，跨天纯函数恢复）。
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
    /// 到点未完成时是否持续挂胶囊/百宝袋并周期温和催办，直到当天勾选完成
    #[serde(default)]
    pub nag_until_done: bool,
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
        }
    }

    pub fn normalized_remind_time(&self) -> Option<String> {
        self.remind_minutes()
            .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
    }

    pub fn remind_minutes(&self) -> Option<u16> {
        self.remind_time.as_deref().and_then(Settings::parse_hhmm)
    }

    pub fn is_due_undone(&self, today: NaiveDate, today_str: &str, now_minutes: u16) -> bool {
        if !self.scheduled_on(today) || self.is_done(today_str) {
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
            return true;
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

    pub fn apply_workplace_todo_preset(
        &mut self,
        preset: TodoPreset,
        work_start: &str,
        offwork_time: &str,
    ) -> usize {
        let normalize_or = |raw: &str, fallback: &str| -> String {
            Settings::parse_hhmm(raw.trim())
                .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                .unwrap_or_else(|| fallback.to_owned())
        };
        let mut to_add = Vec::new();
        match preset {
            TodoPreset::WorkClockInOut => {
                let start = normalize_or(work_start, "09:00");
                let end = normalize_or(offwork_time, "18:00");
                if !self.todos.iter().any(|t| t.text.trim() == "上班打卡") {
                    to_add.push(TodoItem::new_scheduled(
                        "上班打卡".to_owned(),
                        0b0001_1111,
                        Some(start),
                        true,
                    ));
                }
                if !self.todos.iter().any(|t| t.text.trim() == "下班打卡") {
                    to_add.push(TodoItem::new_scheduled(
                        "下班打卡".to_owned(),
                        0b0001_1111,
                        Some(end),
                        true,
                    ));
                }
            }
            TodoPreset::FridayWeeklyReport => {
                if !self
                    .todos
                    .iter()
                    .any(|t| matches!(t.text.trim(), "周五交周报" | "提交周报"))
                {
                    to_add.push(TodoItem::new_scheduled(
                        "周五交周报".to_owned(),
                        0b0001_0000,
                        Some("16:30".to_owned()),
                        true,
                    ));
                }
            }
        }

        let added = to_add.len();
        for mut item in to_add {
            while item.id.trim().is_empty()
                || self.todos.iter().any(|existing| existing.id == item.id)
            {
                item.id = generate_todo_id();
            }
            self.todos.push(item);
        }
        if added > 0 {
            self.save();
        }
        added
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
                            let todo_id = item.id.clone();
                            item.text = text.to_owned();
                            item.repeat_mask = repeat_mask;
                            item.remind_time = normalized_time.clone();
                            item.nag_until_done = effective_nag;
                            if normalized_time.is_none() || time_changed {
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
            if item.remind_time.is_none() {
                item.nag_until_done = false;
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
