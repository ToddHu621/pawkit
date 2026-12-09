//! 统一桌面提醒队列：优先级调度、去重、冷却/稍后提醒（Snooze）与单气泡串行分发，
//! 确保同一时刻到来的多项提醒有序排队展示，互不覆盖丢失。

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// 提醒优先级（数值越大越优先）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotifyPriority {
    Low = 0,
    Normal = 1,
    High = 2,
    Urgent = 3,
}

/// 提醒来源分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyCategory {
    Greeting,
    Messenger,
    MailOtp,
    CalendarMeeting,
    Todo,
    Battery,
    Bluetooth,
    SystemVolume,
    CapsLock,
    NumLock,
    ImeSwitch,
    PrivacyMic,
    PrivacyCam,
    Network,
    Power,
    AudioDevice,
    UsbDevice,
    DisplayChange,
    Focus,
    Hydration,
    Sedentary,
    Care,
    Weather,
    OffWork,
    FileShelf,
    Plugin,
    AiSession,
    ContextSuggestion,
    System,
}

impl NotifyCategory {
    fn transient_timeout(self) -> Option<Duration> {
        match self {
            Self::ImeSwitch => Some(Duration::from_secs(2)),
            Self::SystemVolume
            | Self::CapsLock
            | Self::NumLock
            | Self::PrivacyMic
            | Self::PrivacyCam => Some(Duration::from_secs(3)),
            Self::Network
            | Self::Power
            | Self::AudioDevice
            | Self::UsbDevice
            | Self::DisplayChange => Some(Duration::from_secs(6)),
            Self::Bluetooth => Some(Duration::from_secs(8)),
            Self::ContextSuggestion => Some(Duration::from_secs(9)),
            _ => None,
        }
    }

    pub fn reminder_group(self) -> Option<crate::config::ReminderGroup> {
        use crate::config::ReminderGroup;
        match self {
            Self::Messenger => Some(ReminderGroup::Messages),
            Self::Hydration | Self::Sedentary => Some(ReminderGroup::Health),
            Self::CalendarMeeting | Self::Todo => Some(ReminderGroup::Calendar),
            Self::MailOtp
            | Self::Battery
            | Self::Bluetooth
            | Self::SystemVolume
            | Self::CapsLock
            | Self::NumLock
            | Self::ImeSwitch
            | Self::PrivacyMic
            | Self::PrivacyCam
            | Self::Network
            | Self::Power
            | Self::AudioDevice
            | Self::UsbDevice
            | Self::DisplayChange
            | Self::Focus
            | Self::Care
            | Self::Weather
            | Self::OffWork
            | Self::Plugin
            | Self::AiSession
            | Self::ContextSuggestion => Some(ReminderGroup::Other),
            Self::Greeting | Self::FileShelf | Self::System => None,
        }
    }
}

/// 与界面解耦的提醒动作意图（由 `app.rs` 映射为气泡交互指令）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotifyAction {
    None,
    DrinkWater,
    DoStretch,
    MarkCareTask(String),
    CompleteTodo(String),
    OpenCalendar(crate::assist::calendar::MeetingProvider),
    OpenYarnDrawer,
    OpenBowlDrawer,
    OpenMessenger {
        client_tag: String,
        pid: u32,
        window: isize,
    },
    CopyOtp(String),
    OpenLocalPath(String),
    UndockFromEdge,
    PluginAction {
        plugin_id: String,
        action_id: String,
        payload: Option<String>,
    },
    OpenAiSession {
        provider: String,
        thread_id: String,
    },
    OpenAiQuota,
    ContextAction(crate::shell::context_actions::ContextAction),
}

/// 入队提醒条目。
#[derive(Clone, Debug)]
pub struct NotifyItem {
    pub dedup_key: String,
    pub category: NotifyCategory,
    pub priority: NotifyPriority,
    pub title: String,
    pub body: String,
    pub action_label: Option<String>,
    pub action: NotifyAction,
    pub duration_secs: f64,
    pub cooldown_secs: f64,
    pub is_messenger_alert: bool,
    pub can_snooze: bool,
}

impl NotifyItem {
    pub fn simple(
        dedup_key: impl Into<String>,
        category: NotifyCategory,
        priority: NotifyPriority,
        title: impl Into<String>,
        body: impl Into<String>,
        duration_secs: f64,
    ) -> Self {
        Self {
            dedup_key: dedup_key.into(),
            category,
            priority,
            title: title.into(),
            body: body.into(),
            action_label: None,
            action: NotifyAction::None,
            duration_secs: duration_secs.max(1.0),
            cooldown_secs: 0.0,
            is_messenger_alert: false,
            can_snooze: true,
        }
    }
}

/// 当前正在舞台单气泡槽位展示的提醒。
#[derive(Clone, Debug)]
pub struct ActiveDispatch {
    pub item: NotifyItem,
    pub remaining_secs: f64,
    pub dispatched_at: Instant,
}

#[derive(Clone, Debug)]
struct QueuedEntry {
    item: NotifyItem,
    seq: u64,
    remaining_override: Option<f64>,
    queued_at: Instant,
}

#[derive(Clone, Debug)]
struct SnoozedEntry {
    item: NotifyItem,
    wake_at: Instant,
}

/// 统一提醒分发队列：同一时刻只允许一条活跃气泡，其余按优先级与到达顺序排队。
pub struct NotifyQueue {
    active: Option<ActiveDispatch>,
    active_seq: u64,
    pending: VecDeque<QueuedEntry>,
    snoozed: Vec<SnoozedEntry>,
    cooldowns: HashMap<String, Instant>,
    next_seq: u64,
    max_pending: usize,
}

impl Default for NotifyQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl NotifyQueue {
    pub fn new() -> Self {
        Self {
            active: None,
            active_seq: 0,
            pending: VecDeque::new(),
            snoozed: Vec::new(),
            cooldowns: HashMap::new(),
            next_seq: 1,
            max_pending: 32,
        }
    }

    pub fn active(&self) -> Option<&ActiveDispatch> {
        self.active.as_ref()
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn snoozed_len(&self) -> usize {
        self.snoozed.len()
    }

    #[cfg(test)]
    pub(crate) fn debug_items(&self) -> Vec<&NotifyItem> {
        let mut out = Vec::new();
        if let Some(a) = &self.active {
            out.push(&a.item);
        }
        out.extend(self.pending.iter().map(|e| &e.item));
        out.extend(self.snoozed.iter().map(|e| &e.item));
        out
    }

    /// 推送新提醒。若当前已有同优先级或更高优先级的气泡在展示，新提醒会安全进入队列而非覆盖前者；
    /// 若新提醒优先级严格更高，会把当前气泡压回队列保存剩余时长并立即展示高优先级提醒。
    pub fn push(&mut self, item: NotifyItem) -> bool {
        self.push_at(item, Instant::now())
    }

    pub(crate) fn push_with_active_held(&mut self, item: NotifyItem, active_held: bool) -> bool {
        self.push_with_policy(item, Instant::now(), active_held)
    }

    pub fn push_at(&mut self, item: NotifyItem, now: Instant) -> bool {
        self.push_with_policy(item, now, false)
    }

    fn push_with_policy(&mut self, mut item: NotifyItem, now: Instant, active_held: bool) -> bool {
        item.duration_secs = item.duration_secs.max(1.0);
        self.prune_cooldowns(now);
        self.prune_transient(now);

        if let Some(until) = self.cooldowns.get(&item.dedup_key) {
            if *until > now {
                return false;
            }
        }

        // 若正处于活跃状态且 dedup_key 相同：原地刷新内容与分发时间戳，不重复排队。
        if let Some(active) = &mut self.active {
            if active.item.dedup_key == item.dedup_key {
                active.remaining_secs = item.duration_secs;
                active.dispatched_at = now;
                active.item = item;
                return true;
            }
        }

        // 若已经在待分发或稍后提醒列表中且 dedup_key 相同：更新内容，避免重复项。
        if let Some(existing) = self
            .pending
            .iter_mut()
            .find(|e| e.item.dedup_key == item.dedup_key)
        {
            if item.priority >= existing.item.priority || item.category.transient_timeout().is_some() {
                existing.item = item;
                existing.queued_at = now;
            }
            return true;
        }
        if let Some(snoozed) = self
            .snoozed
            .iter_mut()
            .find(|e| e.item.dedup_key == item.dedup_key)
        {
            if item.priority > snoozed.item.priority {
                // 更高优先级的同 key 更新可直接唤醒
                self.snoozed.retain(|e| e.item.dedup_key != item.dedup_key);
            } else {
                snoozed.item = item;
                return true;
            }
        }

        // 若无活跃气泡：直接激活展示
        if self.active.is_none() {
            self.active_seq = self.alloc_seq();
            self.active = Some(ActiveDispatch {
                remaining_secs: item.duration_secs,
                item,
                dispatched_at: now,
            });
            return true;
        }

        // 若新提醒优先级严格高于当前活跃气泡：保留原 seq 压回队列保存剩余时长并立即展示高优先级提醒
        if let Some(current) = self.active.take() {
            if item.priority > current.item.priority && !active_held {
                let preempted_seq = self.active_seq;
                if current.item.category.transient_timeout().is_none() {
                    self.pending.push_front(QueuedEntry {
                        item: current.item,
                        seq: preempted_seq,
                        remaining_override: Some(current.remaining_secs.max(2.0)),
                        queued_at: current.dispatched_at,
                    });
                }
                self.active_seq = self.alloc_seq();
                self.active = Some(ActiveDispatch {
                    remaining_secs: item.duration_secs,
                    item,
                    dispatched_at: now,
                });
                self.trim_pending();
                return true;
            } else {
                self.active = Some(current);
            }
        }

        let seq = self.alloc_seq();
        self.pending.push_back(QueuedEntry {
            item,
            seq,
            remaining_override: None,
            queued_at: now,
        });
        self.trim_pending();
        true
    }

    /// 推进活跃气泡倒计时、唤醒到期的稍后提醒，并在空闲时按优先级出队下一条。
    pub fn tick(&mut self, dt: f64) {
        self.tick_at(dt, Instant::now());
    }

    pub fn tick_at(&mut self, dt: f64, now: Instant) {
        self.tick_visible_at(dt, now, |_| true);
    }

    pub fn tick_visible_at(&mut self, dt: f64, now: Instant, visible: impl Fn(NotifyCategory) -> bool + Copy) {
        let dt = dt.max(0.0);
        if self.active.as_ref().is_some_and(|active| !visible(active.item.category)) {
            let active = self.active.take().unwrap();
            if active.item.category.transient_timeout().is_none() {
                self.pending.push_back(QueuedEntry {
                    item: active.item,
                    seq: self.active_seq,
                    remaining_override: Some(active.remaining_secs),
                    queued_at: active.dispatched_at,
                });
            }
        }
        if let Some(active) = &mut self.active {
            active.remaining_secs -= dt;
            if active.remaining_secs <= 0.0 {
                let finished = self.active.take().unwrap();
                self.record_cooldown(&finished.item, now);
            }
        }

        // 唤醒到期 snooze 项
        let mut i = 0;
        while i < self.snoozed.len() {
            if self.snoozed[i].wake_at <= now {
                let entry = self.snoozed.remove(i);
                let seq = self.alloc_seq();
                self.pending.push_back(QueuedEntry {
                    item: entry.item,
                    seq,
                    remaining_override: None,
                    queued_at: now,
                });
            } else {
                i += 1;
            }
        }

        if self.active.is_none() {
            self.dispatch_next_visible(now, visible);
        }
    }

    /// 用户手动关闭当前气泡，并按其 `cooldown_secs` 进入冷却。
    pub fn dismiss_active(&mut self) {
        self.dismiss_active_at(Instant::now());
    }

    pub fn dismiss_active_at(&mut self, now: Instant) {
        if let Some(active) = self.active.take() {
            self.record_cooldown(&active.item, now);
        }
        self.dispatch_next(now);
    }

    /// 将当前活跃气泡稍后提醒（例如 300 秒后再次弹出），并立即出队下一条提醒。
    pub fn snooze_active(&mut self, snooze_secs: f64) -> bool {
        self.snooze_active_at(snooze_secs, Instant::now())
    }

    pub fn snooze_active_at(&mut self, snooze_secs: f64, now: Instant) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        if !active.item.can_snooze {
            self.record_cooldown(&active.item, now);
            self.dispatch_next(now);
            return false;
        }
        let secs = if snooze_secs.is_finite() {
            snooze_secs.clamp(5.0, 86_400.0)
        } else {
            300.0
        };
        let wake_at = now + Duration::from_secs_f64(secs);
        self.snoozed.push(SnoozedEntry {
            item: active.item,
            wake_at,
        });
        self.dispatch_next(now);
        true
    }

    /// 移除某一类别的活跃与排队提醒（例如用户切到微信窗口后自动清除未读消息气泡）。
    pub fn clear_category(&mut self, category: NotifyCategory) {
        self.clear_category_at(category, Instant::now());
    }

    pub fn clear_key(&mut self, key: &str) {
        self.pending.retain(|entry| entry.item.dedup_key != key);
        self.snoozed.retain(|entry| entry.item.dedup_key != key);
        if self.active.as_ref().is_some_and(|a| a.item.dedup_key == key) {
            self.active = None;
            self.dispatch_next(Instant::now());
        }
    }

    pub fn clear_category_at(&mut self, category: NotifyCategory, now: Instant) {
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.item.category == category)
        {
            self.active = None;
        }
        self.pending.retain(|e| e.item.category != category);
        self.snoozed.retain(|e| e.item.category != category);
        if self.active.is_none() {
            self.dispatch_next(now);
        }
    }

    pub fn retain_category(
        &mut self,
        category: NotifyCategory,
        mut keep: impl FnMut(&str) -> bool,
    ) -> bool {
        let mut removed = false;
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.item.category == category && !keep(&active.item.dedup_key))
        {
            self.active = None;
            removed = true;
        }
        let pending_before = self.pending.len();
        self.pending
            .retain(|entry| entry.item.category != category || keep(&entry.item.dedup_key));
        if self.pending.len() != pending_before {
            removed = true;
        }
        let snoozed_before = self.snoozed.len();
        self.snoozed
            .retain(|entry| entry.item.category != category || keep(&entry.item.dedup_key));
        if self.snoozed.len() != snoozed_before {
            removed = true;
        }
        if self.active.is_none() && removed {
            self.dispatch_next(Instant::now());
        }
        removed
    }

    /// 若当前正展示某类别的气泡则原地更新；否则按正常优先级入队。
    pub fn upsert_category_active_or_push(&mut self, item: NotifyItem, now: Instant) -> bool {
        if let Some(active) = &mut self.active {
            if active.item.category == item.category {
                active.remaining_secs = item.duration_secs.max(1.0);
                active.item = item;
                return true;
            }
        }
        self.pending.retain(|e| e.item.category != item.category);
        self.push_at(item, now)
    }

    fn dispatch_next(&mut self, now: Instant) {
        self.dispatch_next_visible(now, |_| true);
    }

    fn dispatch_next_visible(&mut self, now: Instant, visible: impl Fn(NotifyCategory) -> bool) {
        self.prune_transient(now);
        if self.pending.is_empty() {
            return;
        }
        // 选择最高优先级中 seq 最小的一条
        let best_idx = self
            .pending
            .iter()
            .enumerate()
            .filter(|(_, entry)| visible(entry.item.category))
            .max_by(|(_, a), (_, b)| {
                a.item
                    .priority
                    .cmp(&b.item.priority)
                    .then_with(|| b.seq.cmp(&a.seq))
            })
            .map(|(i, _)| i);

        if let Some(idx) = best_idx {
            if let Some(entry) = self.pending.remove(idx) {
                let dur = entry
                    .remaining_override
                    .unwrap_or(entry.item.duration_secs)
                    .max(1.0);
                self.active_seq = entry.seq;
                self.active = Some(ActiveDispatch {
                    item: entry.item,
                    remaining_secs: dur,
                    dispatched_at: now,
                });
            }
        }
    }

    fn prune_transient(&mut self, now: Instant) {
        self.pending.retain(|entry| entry.item.category.transient_timeout().is_none_or(|ttl| {
            now.saturating_duration_since(entry.queued_at) < ttl
        }));
    }

    fn record_cooldown(&mut self, item: &NotifyItem, now: Instant) {
        let cd = if item.cooldown_secs.is_finite() {
            item.cooldown_secs.clamp(0.0, 86_400.0 * 7.0)
        } else {
            0.0
        };
        if cd > 0.0 {
            let until = now + Duration::from_secs_f64(cd);
            self.cooldowns.insert(item.dedup_key.clone(), until);
        }
    }

    fn prune_cooldowns(&mut self, now: Instant) {
        self.cooldowns.retain(|_, until| *until > now);
    }

    fn alloc_seq(&mut self) -> u64 {
        let s = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        s
    }

    fn trim_pending(&mut self) {
        while self.pending.len() > self.max_pending {
            // 丢弃最低优先级中最旧的
            if let Some(worst_idx) = self
                .pending
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    a.item
                        .priority
                        .cmp(&b.item.priority)
                        .then_with(|| a.seq.cmp(&b.seq))
                })
                .map(|(i, _)| i)
            {
                self.pending.remove(worst_idx);
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_reminders_queue_without_overwriting_and_respect_priority() {
        let mut q = NotifyQueue::new();
        let t0 = Instant::now();

        assert!(q.push_at(
            NotifyItem::simple("water", NotifyCategory::Hydration, NotifyPriority::Normal, "喝水", "喝一口", 10.0),
            t0
        ));
        assert!(q.push_at(
            NotifyItem::simple("stretch", NotifyCategory::Sedentary, NotifyPriority::Normal, "伸懒腰", "活动肩颈", 10.0),
            t0
        ));
        assert!(q.push_at(
            NotifyItem::simple("meeting-1", NotifyCategory::CalendarMeeting, NotifyPriority::High, "周会", "5分钟后开始", 12.0),
            t0
        ));

        // High 优先抢占 Normal 展示，但被抢占的 water 保留在队列中不丢失
        assert_eq!(q.active().unwrap().item.dedup_key, "meeting-1");
        assert_eq!(q.pending_len(), 2);

        // meeting 结束 -> water 恢复展示
        q.tick_at(12.5, t0 + Duration::from_secs(12));
        assert_eq!(q.active().unwrap().item.dedup_key, "water");
        assert_eq!(q.pending_len(), 1);

        // water 结束 -> stretch 展示
        q.tick_at(11.0, t0 + Duration::from_secs(24));
        assert_eq!(q.active().unwrap().item.dedup_key, "stretch");
        assert_eq!(q.pending_len(), 0);
    }

    #[test]
    fn deduplication_and_cooldown_prevent_spam() {
        let mut q = NotifyQueue::new();
        let t0 = Instant::now();
        let mut item = NotifyItem::simple(
            "bt-low-1",
            NotifyCategory::Battery,
            NotifyPriority::High,
            "耳机电量低",
            "剩 15%",
            8.0,
        );
        item.cooldown_secs = 60.0;
        assert!(q.push_at(item.clone(), t0));

        // 相同 key 不会新增第二个待展示项
        assert!(q.push_at(item.clone(), t0 + Duration::from_secs(1)));
        assert_eq!(q.pending_len(), 0);

        // 关闭后进入 60s 冷却
        q.dismiss_active_at(t0 + Duration::from_secs(2));
        assert!(q.active().is_none());
        assert!(!q.push_at(item.clone(), t0 + Duration::from_secs(10)));
        assert!(q.push_at(item, t0 + Duration::from_secs(65)));
    }

    #[test]
    fn system_status_deduplicates_and_does_not_replay_after_important_alerts() {
        let mut queue = NotifyQueue::new();
        let now = Instant::now();
        let volume = |body| NotifyItem::simple(
            "system-volume", NotifyCategory::SystemVolume, NotifyPriority::Low, "系统音量", body, 3.0,
        );
        queue.push_at(volume("42%"), now);
        queue.push_at(volume("44%"), now + Duration::from_millis(240));
        assert_eq!(queue.active().unwrap().item.body, "44%");
        assert_eq!(queue.pending_len(), 0);
        queue.push_at(NotifyItem::simple(
            "meeting", NotifyCategory::CalendarMeeting, NotifyPriority::High, "开会", "", 10.0,
        ), now + Duration::from_millis(480));
        assert_eq!(queue.active().unwrap().item.dedup_key, "meeting");
        assert_eq!(queue.pending_len(), 0);
        queue.push_at(volume("46%"), now + Duration::from_secs(1));
        queue.tick_at(11.0, now + Duration::from_secs(12));
        assert!(queue.active().is_none());
        assert_eq!(queue.pending_len(), 0);
        queue.push_at(volume("50%"), now + Duration::from_secs(14));
        queue.tick_visible_at(0.1, now + Duration::from_secs(15), |_| false);
        assert!(queue.active().is_none());
        assert_eq!(queue.pending_len(), 0);
    }

    #[test]
    fn bluetooth_reconnection_replaces_a_pending_disconnect_for_the_same_device() {
        let mut queue = NotifyQueue::new();
        let now = Instant::now();
        queue.push_at(NotifyItem::simple(
            "meeting", NotifyCategory::CalendarMeeting, NotifyPriority::High, "开会", "", 12.0,
        ), now);
        for (elapsed, priority, title) in [
            (1, NotifyPriority::Normal, "蓝牙已断开"),
            (7, NotifyPriority::Low, "蓝牙已连接"),
        ] {
            queue.push_at(NotifyItem::simple(
                "bluetooth-connection:aa", NotifyCategory::Bluetooth, priority, title, "耳机", 5.0,
            ), now + Duration::from_secs(elapsed));
        }
        assert_eq!(queue.pending_len(), 1);
        queue.dismiss_active_at(now + Duration::from_secs(8));
        assert_eq!(queue.active().unwrap().item.title, "蓝牙已连接");
    }

    #[test]
    fn snooze_defers_active_and_requeues_after_delay() {
        let mut q = NotifyQueue::new();
        let t0 = Instant::now();
        assert!(q.push_at(
            NotifyItem::simple("water", NotifyCategory::Hydration, NotifyPriority::Normal, "喝水", "", 20.0),
            t0
        ));
        assert!(q.push_at(
            NotifyItem::simple("care", NotifyCategory::Care, NotifyPriority::Normal, "护理", "", 10.0),
            t0
        ));

        assert!(q.snooze_active_at(120.0, t0 + Duration::from_secs(1)));
        assert_eq!(q.active().unwrap().item.dedup_key, "care");
        assert_eq!(q.snoozed_len(), 1);

        // care 结束，water 尚未到期
        q.tick_at(11.0, t0 + Duration::from_secs(15));
        assert!(q.active().is_none());
        assert_eq!(q.snoozed_len(), 1);

        // 到期后重新激活 water
        q.tick_at(0.1, t0 + Duration::from_secs(125));
        assert_eq!(q.active().unwrap().item.dedup_key, "water");
        assert_eq!(q.snoozed_len(), 0);
    }

    #[test]
    fn ai_session_category_is_non_transient_and_grouped_under_other() {
        assert_eq!(NotifyCategory::AiSession.transient_timeout(), None);
        assert_eq!(
            NotifyCategory::AiSession.reminder_group(),
            Some(crate::config::ReminderGroup::Other)
        );
        let mut item = NotifyItem::simple(
            "ai-session:codex:thr_1",
            NotifyCategory::AiSession,
            NotifyPriority::High,
            "AI 会话等待确认",
            "请确认命令执行",
            12.0,
        );
        item.action = NotifyAction::OpenAiSession {
            provider: "codex".into(),
            thread_id: "thr_1".into(),
        };
        let mut q = NotifyQueue::new();
        let t0 = Instant::now();
        assert!(q.push_at(item, t0));
        assert_eq!(
            q.active().unwrap().item.action,
            NotifyAction::OpenAiSession {
                provider: "codex".into(),
                thread_id: "thr_1".into(),
            }
        );
    }

    #[test]
    fn non_finite_snooze_and_cooldown_never_panic() {
        let t0 = Instant::now();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -10.0, 1e12] {
            let mut q = NotifyQueue::new();
            let mut item = NotifyItem::simple(
                "non-finite-test",
                NotifyCategory::Hydration,
                NotifyPriority::Normal,
                "喝水",
                "",
                10.0,
            );
            item.cooldown_secs = bad;
            assert!(q.push_at(item.clone(), t0));
            assert!(q.snooze_active_at(bad, t0 + Duration::from_secs(1)));
            assert_eq!(q.snoozed_len(), 1);

            let mut q2 = NotifyQueue::new();
            assert!(q2.push_at(item, t0));
            q2.dismiss_active_at(t0 + Duration::from_secs(1));
            assert!(q2.active().is_none());
        }
    }

    #[test]
    fn todo_category_is_non_transient_and_grouped_under_calendar() {
        assert_eq!(NotifyCategory::Todo.transient_timeout(), None);
        assert_eq!(
            NotifyCategory::Todo.reminder_group(),
            Some(crate::config::ReminderGroup::Calendar)
        );
        let mut item = NotifyItem::simple(
            "todo-due-todo-1",
            NotifyCategory::Todo,
            NotifyPriority::High,
            "上班打卡",
            "定时 09:00 · 未完成",
            20.0,
        );
        item.action_label = Some("已完成".into());
        item.action = NotifyAction::CompleteTodo("todo-1".into());
        let mut q = NotifyQueue::new();
        assert!(q.push_at(item, Instant::now()));
        assert_eq!(
            q.active().unwrap().item.action,
            NotifyAction::CompleteTodo("todo-1".into())
        );
    }

    #[test]
    fn retain_category_prunes_stale_entries_across_active_pending_and_snoozed_and_refreshes_dispatch_time() {
        let mut q = NotifyQueue::new();
        let t0 = Instant::now();
        assert!(q.push_at(
            NotifyItem::simple("todo-due-t1", NotifyCategory::Todo, NotifyPriority::High, "任务1", "09:00", 20.0),
            t0
        ));
        // 原地更新同一活跃 dedup_key 时必须刷新 dispatched_at
        let t_refresh = t0 + Duration::from_secs(5);
        assert!(q.push_at(
            NotifyItem::simple("todo-due-t1", NotifyCategory::Todo, NotifyPriority::High, "任务1（更新）", "09:00", 20.0),
            t_refresh
        ));
        assert_eq!(q.active().unwrap().dispatched_at, t_refresh);

        // 将 t1 稍后提醒，再压入 t2（活跃）、t3（排队）与一条饮水提醒
        assert!(q.snooze_active_at(300.0, t_refresh + Duration::from_secs(1)));
        assert!(q.push_at(
            NotifyItem::simple("todo-due-t2", NotifyCategory::Todo, NotifyPriority::High, "任务2", "10:00", 20.0),
            t_refresh + Duration::from_secs(2)
        ));
        assert!(q.push_at(
            NotifyItem::simple("todo-due-t3", NotifyCategory::Todo, NotifyPriority::High, "任务3", "10:30", 20.0),
            t_refresh + Duration::from_secs(2)
        ));
        assert!(q.push_at(
            NotifyItem::simple("water-due", NotifyCategory::Hydration, NotifyPriority::Normal, "喝水", "喝一杯", 15.0),
            t_refresh + Duration::from_secs(2)
        ));
        assert_eq!(q.active().unwrap().item.dedup_key, "todo-due-t2");
        assert_eq!(q.pending_len(), 2);
        assert_eq!(q.snoozed_len(), 1);

        // 仅保留 todo-due-t3：清除活跃 t2 与 snoozed t1，自动出队 t3，且保留非 Todo 分类
        assert!(q.retain_category(NotifyCategory::Todo, |key| key == "todo-due-t3"));
        assert_eq!(q.active().unwrap().item.dedup_key, "todo-due-t3");
        assert_eq!(q.pending_len(), 1);
        assert_eq!(q.snoozed_len(), 0);
        assert!(!q.retain_category(NotifyCategory::Todo, |key| key == "todo-due-t3"));

        // 清除全部 Todo 后自动切到排队中的 water-due
        assert!(q.retain_category(NotifyCategory::Todo, |_| false));
        assert_eq!(q.active().unwrap().item.dedup_key, "water-due");
    }
}
