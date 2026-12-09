//! 通用 Windows 通知中心 / WPN AI Toast 监听器（零隐私入侵、只读元数据）：
//! - 复刻 `plugins/messenger/src/qq_toasts.rs` 的安全架构：后台 MTA 线程 + `UserNotificationListener::Current()`；
//! - 仅在系统已授权（`Allowed`）且插件启用时每 2.5 秒轮询，未授权时降频至 15 秒，不可用时完全静默空操作；
//! - 基于 `NotificationCursor` 按启动时间戳与 `(id, arrival_time)` 去重，绝不回放历史通知；
//! - 结合 `ReadOnlySqlite` 只读查询 `wpndatabase.db` 的 `PrimaryId` 与 `Payload` XML，
//!   将 Antigravity / Kiro / Trae / WorkBuddy / Windsurf / Cursor / Claude 通知转换为 `SessionHookEvent`。

use crate::model::{
    fnv1a_64_str, sanitize_thread_id, truncate_chars, AgentProvider, SessionHookEvent,
    SessionHookKind, SessionKey,
};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassifiedAiToast {
    pub provider: AgentProvider,
    pub kind: SessionHookKind,
    pub title: String,
    pub reason: Option<String>,
}

/// 根据 Windows 通知的 `PrimaryId`（或 AUMID）识别对应的 AI 编程工具。
/// 注意：刻意跳过 `OpenAI.Codex*`（Codex 已有 Tier-1 rollout 日志 + 轮次去重，避免重复弹窗）。
pub fn match_ai_primary_id(primary_id: &str) -> Option<AgentProvider> {
    let trimmed = primary_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Codex 已有高精度 rollout 监听与 turn_id 去重，此处刻意忽略以免重复提醒
    if lower.contains("openai.codex") || lower == "codex" {
        return None;
    }

    if lower == "electron.app.antigravity"
        || lower == "google.antigravityide"
        || lower.contains("antigravity")
    {
        return Some(AgentProvider::Antigravity);
    }
    if lower == "kiro"
        || lower.ends_with(".kiro")
        || lower.contains("kiro.dev")
        || lower.contains("amazon.kiro")
    {
        return Some(AgentProvider::Kiro);
    }
    if lower == "bytedance.trae"
        || lower.starts_with("bytedance.trae")
        || lower.ends_with(".trae")
        || lower == "trae"
        || lower.contains("trae.cn")
        || lower.contains("trae_cn")
    {
        return Some(AgentProvider::Trae);
    }
    if lower.contains("workbuddy") || lower.contains("codebuddy") {
        return Some(AgentProvider::WorkBuddy);
    }
    if lower.contains("windsurf") {
        return Some(AgentProvider::Windsurf);
    }
    if lower.contains("cursor") || lower.contains("230313mzl4w4u92") {
        return Some(AgentProvider::CursorAgent);
    }
    if lower == "claude_pzs8sxrjxfjjc!claude"
        || lower == "claude"
        || lower.starts_with("claude_")
        || lower.contains("anthropic.claude")
    {
        return Some(AgentProvider::ClaudeCode);
    }
    None
}

/// 反转义常见 XML 实体（严格最后处理 `&amp;`，防止双重解码）。
pub fn unescape_xml_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#x2F;", "/")
        .replace("&amp;", "&")
}

/// 从 Windows Toast XML 负载中安全提取所有 `<text ...>...</text>` 节点文本。
pub fn extract_toast_texts(xml_payload: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = xml_payload.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel_start) = lower[pos..].find("<text") {
        let tag_start = pos + rel_start;
        let after_name = tag_start + 5;
        // 确保是 `<text>` 或 `<text ...>` 而不是 `<textarea>`
        if let Some(next_b) = lower.as_bytes().get(after_name) {
            if !matches!(next_b, b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n') {
                pos = after_name;
                continue;
            }
        } else {
            break;
        }
        let Some(rel_gt) = lower[after_name..].find('>') else {
            break;
        };
        let open_end = after_name + rel_gt;
        // 自闭合标签 `<text .../>` 无正文
        if xml_payload.as_bytes().get(open_end.saturating_sub(1)) == Some(&b'/') {
            pos = open_end + 1;
            continue;
        }
        let content_start = open_end + 1;
        let Some(rel_close) = lower[content_start..].find("</text>") else {
            break;
        };
        let content_end = content_start + rel_close;
        let raw_inner = &xml_payload[content_start..content_end];
        let decoded = unescape_xml_entities(raw_inner);
        let cleaned = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() {
            out.push(cleaned);
        }
        pos = content_end + 7;
    }
    out
}

/// 纯函数分类器：根据 `PrimaryId` 与 Toast XML 负载判断是否为需要转发的 AI 会话事件。
pub fn classify_ai_toast(primary_id: &str, xml_payload: &str) -> Option<ClassifiedAiToast> {
    let provider = match_ai_primary_id(primary_id)?;
    let texts = extract_toast_texts(xml_payload);
    classify_ai_toast_texts(provider, &texts)
}

pub(crate) fn classify_ai_toast_texts(
    provider: AgentProvider,
    texts: &[String],
) -> Option<ClassifiedAiToast> {
    if texts.is_empty() {
        return None;
    }
    let joined = texts.join(" · ");
    let lower = joined.to_ascii_lowercase();

    // 过滤明显的客户端更新/重启提示，避免误报为会话完成
    if lower.contains("update available")
        || lower.contains("new version")
        || lower.contains("restart to update")
        || lower.contains("更新可用")
        || lower.contains("发现新版本")
    {
        return None;
    }

    let kind = if lower.contains("approval required")
        || lower.contains("needs approval")
        || lower.contains("permission required")
        || lower.contains("等待审批")
        || lower.contains("需要批准")
    {
        SessionHookKind::ApprovalRequired
    } else if lower.contains("question for you")
        || lower.contains("needs your input")
        || lower.contains("waiting for your input")
        || lower.contains("waiting for input")
        || lower.contains("需要你的输入")
        || lower.contains("等待你的输入")
        || lower.contains("向你提问")
    {
        SessionHookKind::QuestionPending
    } else if lower.contains("cancelled")
        || lower.contains("canceled")
        || lower.contains("aborted")
        || lower.contains("task failed")
        || lower.contains("已取消")
        || lower.contains("执行失败")
    {
        SessionHookKind::TurnAborted
    } else if lower.contains("agent finished")
        || lower.contains("agent execution complete")
        || lower.contains("task completed")
        || lower.contains("task complete")
        || lower.contains("cascade finished")
        || lower.contains("response ready")
        || lower.contains("任务已完成")
        || lower.contains("执行完成")
    {
        SessionHookKind::TurnComplete
    } else {
        SessionHookKind::ApplicationNotice
    };

    let title = truncate_chars(&derive_toast_title(provider, texts), 48);
    let reason = match kind {
        SessionHookKind::ApprovalRequired | SessionHookKind::QuestionPending => {
            let detail = texts
                .get(1)
                .or_else(|| texts.first())
                .map(|s| truncate_chars(s, 72))
                .filter(|s| !s.is_empty());
            detail.or_else(|| Some("等待你的确认或输入".into()))
        }
        _ => None,
    };

    Some(ClassifiedAiToast {
        provider,
        kind,
        title,
        reason,
    })
}

fn derive_toast_title(provider: AgentProvider, texts: &[String]) -> String {
    for line in texts {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(idx) = lower.find("agent finished:") {
            let after = trimmed[idx + "agent finished:".len()..].trim();
            if !after.is_empty() {
                return after.to_string();
            }
        }
    }
    if texts.len() >= 2 {
        let first_lower = texts[0].to_ascii_lowercase();
        if first_lower == provider.label().to_ascii_lowercase()
            || first_lower.contains("agent finished")
            || first_lower.contains("question for you")
            || first_lower.contains("requires your attention")
        {
            return texts[1].clone();
        }
    }
    texts
        .first()
        .cloned()
        .unwrap_or_else(|| provider.label().to_string())
}

pub(crate) fn classified_toast_to_hook_event(
    classified: ClassifiedAiToast,
    key: ToastKey,
    now_ts: i64,
) -> SessionHookEvent {
    use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
    let provider_slug = classified.provider.id_str().replace('_', "-");
    let seed = format!(
        "wpn:{}:{}",
        classified.provider.id_str(),
        classified.title.to_ascii_lowercase()
    );
    let raw_tid = format!("wpn-{provider_slug}-{:012x}", fnv1a_64_str(&seed) & 0xffff_ffff_ffff);
    let thread_id = sanitize_thread_id(&raw_tid, &seed);
    let turn_id = format!("wpn-{}-{}", key.0, key.1);
    let kind = match classified.kind {
        SessionHookKind::ApprovalRequired => Kind::Approval,
        SessionHookKind::QuestionPending => Kind::Waiting,
        SessionHookKind::TurnComplete => Kind::Completed,
        SessionHookKind::TurnAborted => Kind::Interrupted,
        _ => Kind::Application,
    };
    SessionHookEvent {
        key: SessionKey::new(classified.provider, thread_id),
        turn_id: Some(turn_id.clone()),
        kind: classified.kind,
        title: Some(classified.title),
        cwd: None,
        reason: None,
        notice: Some(SessionNotice::new(kind, Some(&turn_id), None)),
        timestamp_ts: now_ts,
    }
}

type ToastKey = (u32, i64);

#[derive(Debug)]
struct NotificationCursor {
    started: i64,
    seen: HashSet<ToastKey>,
}

impl NotificationCursor {
    fn new(started: i64) -> Self {
        Self {
            started,
            seen: HashSet::new(),
        }
    }

    /// 若该通知早于启动时间或已处理则忽略；
    /// `inspect` 返回 `None` 表示元数据尚未落盘（下次轮询重试），
    /// 返回 `Some(event_opt)` 表示已完成判定（无论是否命中 AI 应用均记入 `seen` 避免重复查询）。
    fn observe<T>(
        &mut self,
        key: ToastKey,
        inspect: impl FnOnce() -> Option<Option<T>>,
    ) -> Option<T> {
        if key.1 <= self.started || self.seen.contains(&key) {
            return None;
        }
        let resolved = inspect()?;
        self.seen.insert(key);
        resolved
    }
}

#[cfg(windows)]
mod imp {
    use super::{
        classified_toast_to_hook_event, classify_ai_toast, classify_ai_toast_texts,
        match_ai_primary_id, ClassifiedAiToast, NotificationCursor, ToastKey,
    };
    use crate::model::SessionHookEvent;
    use crate::sqlite_ro::{ReadOnlySqlite, SqlParam};
    use chrono::Utc;
    use pawkit_core::runtime::wait_winrt_op_bounded;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::{
        NotificationKinds, UserNotification, UserNotificationChangedEventArgs,
    };

    const POLL_ALLOWED: Duration = Duration::from_millis(2500);
    const POLL_DENIED: Duration = Duration::from_secs(15);
    const POLL_DISABLED: Duration = Duration::from_secs(5);
    const WAKE_COALESCE_WINDOW: Duration = Duration::from_millis(80);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum LoopSignal {
        Wake,
        Stop,
    }

    pub(super) fn wait_for_loop_signal(
        rx: &mpsc::Receiver<LoopSignal>,
        wait: Duration,
        coalesce: Duration,
    ) -> bool {
        match rx.recv_timeout(wait) {
            Ok(LoopSignal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => false,
            Err(mpsc::RecvTimeoutError::Timeout) => true,
            Ok(LoopSignal::Wake) => {
                // 合并短时间内连续到达的通知变化事件，避免一次弹出多条通知时重复扫描 SQLite
                let deadline = std::time::Instant::now() + coalesce;
                loop {
                    let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                        return true;
                    };
                    match rx.recv_timeout(rem) {
                        Ok(LoopSignal::Wake) => continue,
                        Ok(LoopSignal::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return false;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => return true,
                    }
                }
            }
        }
    }

    pub struct WpnAiToastWatcher {
        enabled: Arc<AtomicBool>,
        stop_flag: Arc<AtomicBool>,
        signal_tx: mpsc::Sender<LoopSignal>,
    }

    impl WpnAiToastWatcher {
        pub fn start(
            enabled: bool,
            on_event: impl Fn(SessionHookEvent) + Send + 'static,
            on_access: impl Fn(bool) + Send + 'static,
        ) -> Self {
            let (signal_tx, signal_rx) = mpsc::channel();
            let event_tx = signal_tx.clone();
            let enabled_flag = Arc::new(AtomicBool::new(enabled));
            let stop_flag = Arc::new(AtomicBool::new(false));
            let watch_enabled = Arc::clone(&enabled_flag);
            let watch_stop = Arc::clone(&stop_flag);
            let started = notification_time_now();
            let _ = std::thread::Builder::new()
                .name("pawkit-ai-wpn-toasts".into())
                .spawn(move || {
                    run_loop(
                        signal_rx,
                        event_tx,
                        watch_enabled,
                        watch_stop,
                        on_event,
                        on_access,
                        started,
                    );
                });
            Self {
                enabled: enabled_flag,
                stop_flag,
                signal_tx,
            }
        }

        pub fn set_enabled(&self, enabled: bool) {
            let prev = self.enabled.swap(enabled, Ordering::Relaxed);
            if enabled && !prev {
                let _ = self.signal_tx.send(LoopSignal::Wake);
            }
        }
    }

    impl Drop for WpnAiToastWatcher {
        fn drop(&mut self) {
            // 与 `plugins/messenger/src/qq_toasts.rs` 对齐：置位原子退出标志并发送退出信号，
            // 绝不在 Drop 中阻塞等待最长 750ms+150ms 的 WinRT/SQLite 轮询。
            self.enabled.store(false, Ordering::Relaxed);
            self.stop_flag.store(true, Ordering::Release);
            let _ = self.signal_tx.send(LoopSignal::Stop);
        }
    }

    fn notification_time_now() -> i64 {
        const WINDOWS_EPOCH_OFFSET: i64 = 116_444_736_000_000_000;
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|time| i64::try_from(time.as_nanos() / 100).ok())
            .map_or(i64::MAX, |ticks| ticks.saturating_add(WINDOWS_EPOCH_OFFSET))
    }

    fn toast_key(notification: &UserNotification) -> windows::core::Result<ToastKey> {
        Ok((notification.Id()?, notification.CreationTime()?.UniversalTime))
    }

    fn wpn_db_path() -> Option<PathBuf> {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        Some(local.join("Microsoft/Windows/Notifications/wpndatabase.db"))
    }

    fn lookup_wpn_db(db_path: &Path, (id, arrival_time): ToastKey) -> Option<(String, String)> {
        let db = ReadOnlySqlite::open(db_path)?;
        let mut found = None;
        let ok = db.query_rows_params(
            "SELECT h.PrimaryId, CAST(n.Payload AS TEXT) \
             FROM Notification n \
             JOIN NotificationHandler h ON h.RecordId = n.HandlerId \
             WHERE n.Id = ?1 AND n.ArrivalTime = ?2 AND n.Type = 'toast' \
             LIMIT 1",
            &[SqlParam::Int64(id as i64), SqlParam::Int64(arrival_time)],
            |row| {
                if let (Some(pid), Some(payload)) = (row.text(0), row.text(1)) {
                    found = Some((pid, payload));
                }
            },
        );
        if ok {
            found
        } else {
            None
        }
    }

    fn extract_winrt_visual_texts(notification: &UserNotification) -> Vec<String> {
        let mut texts = Vec::new();
        let Ok(inner) = notification.Notification() else {
            return texts;
        };
        let Ok(visual) = inner.Visual() else {
            return texts;
        };
        let Ok(bindings) = visual.Bindings() else {
            return texts;
        };
        let Ok(b_len) = bindings.Size() else {
            return texts;
        };
        for bi in 0..b_len {
            let Ok(binding) = bindings.GetAt(bi) else {
                continue;
            };
            let Ok(elems) = binding.GetTextElements() else {
                continue;
            };
            let Ok(e_len) = elems.Size() else {
                continue;
            };
            for ei in 0..e_len {
                if let Ok(el) = elems.GetAt(ei) {
                    if let Ok(t) = el.Text() {
                        let s = t.to_string();
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            texts.push(trimmed.to_string());
                        }
                    }
                }
            }
        }
        texts
    }

    fn inspect_notification(
        notification: &UserNotification,
        key: ToastKey,
        db_path: Option<&Path>,
    ) -> Option<Option<ClassifiedAiToast>> {
        let app_id = notification
            .AppInfo()
            .ok()
            .and_then(|app| app.AppUserModelId().ok())
            .map(|id| id.to_string())
            .filter(|id| !id.trim().is_empty());

        // 若 WinRT 明确提供了非 AI 应用的 AUMID，直接快速跳过且不触碰 wpndatabase.db
        if let Some(ref aid) = app_id {
            if match_ai_primary_id(aid).is_none() {
                return Some(None);
            }
        }

        // 优先从 wpndatabase.db 读取精确 PrimaryId 与原始 XML Payload
        if let Some(path) = db_path {
            if let Some((primary_id, xml_payload)) = lookup_wpn_db(path, key) {
                return Some(classify_ai_toast(&primary_id, &xml_payload));
            }
        }

        // 若 wpndatabase.db 暂未刷新但 WinRT 已有 AppInfo 与 Visual 文本，直接提取分类
        if let Some(aid) = app_id {
            if let Some(provider) = match_ai_primary_id(&aid) {
                let texts = extract_winrt_visual_texts(notification);
                if !texts.is_empty() {
                    return Some(classify_ai_toast_texts(provider, &texts));
                }
            }
        }

        None
    }

    fn poll_once(
        listener: &UserNotificationListener,
        cursor: &mut NotificationCursor,
        db_path: Option<&Path>,
        stop_flag: &AtomicBool,
        on_event: &impl Fn(SessionHookEvent),
    ) {
        if stop_flag.load(Ordering::Acquire) {
            return;
        }
        let Some(items) = listener
            .GetNotificationsAsync(NotificationKinds::Toast)
            .ok()
            .and_then(|op| wait_winrt_op_bounded(&op, 750))
        else {
            return;
        };
        if stop_flag.load(Ordering::Acquire) {
            return;
        }
        let Ok(size) = items.Size() else {
            return;
        };
        let mut active = HashSet::new();
        let mut complete = true;
        let now_ts = Utc::now().timestamp();
        for index in 0..size {
            if stop_flag.load(Ordering::Acquire) {
                return;
            }
            let Ok(notification) = items.GetAt(index) else {
                complete = false;
                continue;
            };
            let Ok(key) = toast_key(&notification) else {
                complete = false;
                continue;
            };
            active.insert(key);
            if let Some(classified) = cursor.observe(key, || {
                inspect_notification(&notification, key, db_path)
            }) {
                if stop_flag.load(Ordering::Acquire) {
                    return;
                }
                let ev = classified_toast_to_hook_event(classified, key, now_ts);
                on_event(ev);
            }
        }
        if complete {
            cursor.seen.retain(|k| active.contains(k));
        }
    }

    fn run_loop(
        signals: mpsc::Receiver<LoopSignal>,
        event_tx: mpsc::Sender<LoopSignal>,
        enabled: Arc<AtomicBool>,
        stop_flag: Arc<AtomicBool>,
        on_event: impl Fn(SessionHookEvent),
        on_access: impl Fn(bool),
        started: i64,
    ) {
        let Ok(_apartment) = pawkit_core::runtime::Mta::enter() else {
            on_access(false);
            return;
        };
        let Ok(listener) = UserNotificationListener::Current() else {
            on_access(false);
            return;
        };

        // 优先订阅 WinRT NotificationChanged 事件实现即时唤醒；若系统不支持或权限尚未就绪则平滑退回定时检查。
        let event_token = listener
            .NotificationChanged(&TypedEventHandler::<
                UserNotificationListener,
                UserNotificationChangedEventArgs,
            >::new(move |_, _| {
                let _ = event_tx.send(LoopSignal::Wake);
                Ok(())
            }))
            .ok();

        let db_path = wpn_db_path();
        let mut cursor = Some(NotificationCursor::new(started));
        let mut last_access = None;

        while !stop_flag.load(Ordering::Acquire) {
            let wait = if enabled.load(Ordering::Relaxed) {
                let allowed = listener.GetAccessStatus().ok()
                    == Some(UserNotificationListenerAccessStatus::Allowed);
                if last_access != Some(allowed) {
                    on_access(allowed);
                    last_access = Some(allowed);
                }
                if allowed {
                    let cur = cursor
                        .get_or_insert_with(|| NotificationCursor::new(notification_time_now()));
                    poll_once(&listener, cur, db_path.as_deref(), &stop_flag, &on_event);
                    POLL_ALLOWED
                } else {
                    cursor = None;
                    POLL_DENIED
                }
            } else {
                cursor = None;
                POLL_DISABLED
            };

            if stop_flag.load(Ordering::Acquire)
                || !wait_for_loop_signal(&signals, wait, WAKE_COALESCE_WINDOW)
            {
                break;
            }
        }

        if let Some(token) = event_token {
            let _ = listener.RemoveNotificationChanged(token);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use crate::model::SessionHookEvent;

    pub struct WpnAiToastWatcher;

    impl WpnAiToastWatcher {
        pub fn start(
            _enabled: bool,
            _on_event: impl Fn(SessionHookEvent) + Send + 'static,
            _on_access: impl Fn(bool) + Send + 'static,
        ) -> Self {
            Self
        }

        pub fn set_enabled(&self, _enabled: bool) {}
    }
}

pub use imp::WpnAiToastWatcher;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::validate_thread_id;

    #[test]
    fn unknown_trae_toast_is_application_level() {
        let toast = classify_ai_toast(
            "ByteDance.Trae",
            "<toast><visual><binding><text>要继续看吗？</text></binding></visual></toast>",
        ).unwrap();
        assert_eq!(toast.kind, SessionHookKind::ApplicationNotice);
        let event = classified_toast_to_hook_event(toast, (1, 2), 42);
        assert!(event.key.thread_id.starts_with("wpn-"));
        assert!(event.notice.unwrap().text.is_none());
    }

    #[test]
    fn classify_ai_toast_handles_all_supported_apps_and_xml_entities() {
        // Antigravity finished
        let agy_done = classify_ai_toast(
            "electron.app.Antigravity",
            r#"<toast><visual><binding template="ToastGeneric"><text>Agent finished: Fix &amp; verify &lt;auth&gt;</text></binding></visual></toast>"#,
        )
        .expect("antigravity finished");
        assert_eq!(agy_done.provider, AgentProvider::Antigravity);
        assert_eq!(agy_done.kind, SessionHookKind::TurnComplete);
        assert_eq!(agy_done.title, "Fix & verify <auth>");

        // Antigravity question / attention
        let agy_q = classify_ai_toast(
            "Google.AntigravityIDE",
            r#"<toast><visual><binding><text id="1">Antigravity</text><text id="2">Agent has a question for you about DB schema</text></binding></visual></toast>"#,
        )
        .expect("antigravity question");
        assert_eq!(agy_q.provider, AgentProvider::Antigravity);
        assert_eq!(agy_q.kind, SessionHookKind::QuestionPending);
        assert!(agy_q.reason.is_some());

        // Antigravity approval
        let agy_app = classify_ai_toast(
            "electron.app.Antigravity",
            r#"<toast><visual><binding><text>Approval required</text><text>Run cargo test</text></binding></visual></toast>"#,
        )
        .expect("antigravity approval");
        assert_eq!(agy_app.kind, SessionHookKind::ApprovalRequired);

        // Kiro
        let kiro = classify_ai_toast(
            "Kiro",
            r#"<toast><visual><binding><text>Task completed</text><text>Refactored auth</text></binding></visual></toast>"#,
        )
        .expect("kiro");
        assert_eq!(kiro.provider, AgentProvider::Kiro);
        assert_eq!(kiro.kind, SessionHookKind::TurnComplete);

        // Trae
        let trae = classify_ai_toast(
            "ByteDance.Trae",
            r#"<toast><visual><binding><text>Builder 任务已完成</text><text>新增单测全部通过</text></binding></visual></toast>"#,
        )
        .expect("trae");
        assert_eq!(trae.provider, AgentProvider::Trae);
        assert_eq!(trae.kind, SessionHookKind::TurnComplete);

        // WorkBuddy
        let wb = classify_ai_toast(
            "Tencent.WorkBuddy.Desktop",
            r#"<toast><visual><binding><text>WorkBuddy</text><text>需要你的输入以继续</text></binding></visual></toast>"#,
        )
        .expect("workbuddy");
        assert_eq!(wb.provider, AgentProvider::WorkBuddy);
        assert_eq!(wb.kind, SessionHookKind::QuestionPending);

        // Windsurf
        let ws = classify_ai_toast(
            "Codeium.Windsurf",
            r#"<toast><visual><binding><text>Cascade finished</text></binding></visual></toast>"#,
        )
        .expect("windsurf");
        assert_eq!(ws.provider, AgentProvider::Windsurf);
        assert_eq!(ws.kind, SessionHookKind::TurnComplete);

        // Cursor (包括数字前缀包名)
        let cur = classify_ai_toast(
            "230313Mzl4w4u92!Cursor",
            r#"<toast><visual><binding><text>Agent finished: Update CSS</text></binding></visual></toast>"#,
        )
        .expect("cursor");
        assert_eq!(cur.provider, AgentProvider::CursorAgent);
        assert_eq!(cur.kind, SessionHookKind::TurnComplete);

        // Claude Desktop
        let claude = classify_ai_toast(
            "Claude_pzs8sxrjxfjjc!Claude",
            r#"<toast><visual><binding><text>Claude</text><text>Response ready</text></binding></visual></toast>"#,
        )
        .expect("claude");
        assert_eq!(claude.provider, AgentProvider::ClaudeCode);
        assert_eq!(claude.kind, SessionHookKind::TurnComplete);

        // 非 AI 应用与 Codex 必须返回 None
        for ignored in [
            "QQ",
            "WeChat",
            "Microsoft.Windows.Explorer",
            "Chrome",
            "OpenAI.Codex_2p2nqsd0c76g0!App",
        ] {
            assert_eq!(
                classify_ai_toast(
                    ignored,
                    "<toast><visual><binding><text>Task completed</text></binding></visual></toast>"
                ),
                None,
                "must ignore {ignored}"
            );
        }

        // 客户端更新提示不误报
        assert_eq!(
            classify_ai_toast(
                "ByteDance.Trae",
                "<toast><visual><binding><text>Update available</text><text>Restart to update</text></binding></visual></toast>"
            ),
            None
        );

        // 转换生成的 SessionHookEvent thread_id 必过安全校验，且每条通知拥有唯一 turn_id
        let ev = classified_toast_to_hook_event(trae.clone(), (42, 134_090_000_001), 1_796_000_000);
        assert!(validate_thread_id(&ev.key.thread_id));
        assert!(ev.key.thread_id.starts_with("wpn-trae-"));
        assert_eq!(ev.turn_id.as_deref(), Some("wpn-42-134090000001"));

        let ev2 = classified_toast_to_hook_event(trae, (43, 134_090_000_050), 1_796_000_005);
        assert_eq!(ev.key, ev2.key, "same provider+title maps to same synthetic thread_id");
        assert_ne!(ev.turn_id, ev2.turn_id, "distinct toast keys must produce distinct turn_ids");
    }

    #[test]
    fn notification_cursor_never_replays_history_and_dedups_seen() {
        let mut cursor = NotificationCursor::new(1000);
        assert!(cursor
            .observe((1, 1000), || -> Option<Option<u32>> {
                panic!("old notification must not be inspected")
            })
            .is_none());
        assert!(cursor.observe((2, 1001), || Some(None::<u32>)).is_none());
        // 已判定非 AI 后不应再重复检查
        assert!(cursor
            .observe((2, 1001), || -> Option<Option<u32>> {
                panic!("already seen")
            })
            .is_none());
        // 元数据暂未就绪（None）允许下轮重试
        assert!(cursor.observe((3, 1002), || None::<Option<u32>>).is_none());
        assert_eq!(cursor.observe((3, 1002), || Some(Some(42))), Some(42));
        assert!(cursor
            .observe((3, 1002), || -> Option<Option<u32>> {
                panic!("already seen")
            })
            .is_none());
    }

    #[cfg(windows)]
    #[test]
    fn wpn_loop_signal_coalesces_wake_bursts_and_honors_stop() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(imp::LoopSignal::Wake).unwrap();
        tx.send(imp::LoopSignal::Wake).unwrap();
        assert!(imp::wait_for_loop_signal(
            &rx,
            std::time::Duration::from_secs(5),
            std::time::Duration::from_millis(20),
        ));

        tx.send(imp::LoopSignal::Wake).unwrap();
        tx.send(imp::LoopSignal::Stop).unwrap();
        assert!(!imp::wait_for_loop_signal(
            &rx,
            std::time::Duration::from_secs(5),
            std::time::Duration::from_millis(50),
        ));
    }
}
