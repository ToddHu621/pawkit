//! QQ can post a Windows notification while its main window is in the tray.
use super::{trace_event, win_impl, MessengerClient};
use pawkit_core::runtime::wait_winrt_op_bounded;
use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{NotificationKinds, UserNotification};

const QQ: MessengerClient = MessengerClient::Qq;
type ToastKey = (u32, i64);

pub(super) struct Watcher {
    enabled: Arc<AtomicBool>,
    _stop: mpsc::Sender<()>,
}

impl Watcher {
    pub(super) fn start(
        enabled: bool,
        shared: Arc<Mutex<win_impl::SharedHookState>>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (stop, stopped) = mpsc::channel();
        let enabled = Arc::new(AtomicBool::new(enabled));
        let watch_enabled = enabled.clone();
        let started = notification_time_now();
        let _ = std::thread::Builder::new()
            .name("pawkit-qq-notifications".into())
            .spawn(move || {
                run(stopped, watch_enabled, shared, wake, started);
            });
        Self { enabled, _stop: stop }
    }

    pub(super) fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
}

struct NotificationCursor {
    started: i64,
    seen: HashSet<ToastKey>,
}

impl NotificationCursor {
    fn new(started: i64) -> Self {
        Self { started, seen: HashSet::new() }
    }

    fn observe(&mut self, key: ToastKey, identify: impl FnOnce() -> Option<bool>) -> bool {
        if key.1 <= self.started || self.seen.contains(&key) {
            return false;
        }
        let Some(qq) = identify() else {
            return false;
        };
        self.seen.insert(key);
        qq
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

fn is_qq_notification(notification: &UserNotification, key: ToastKey) -> Option<bool> {
    if let Some(app_id) = notification.AppInfo().ok()
        .and_then(|app| app.AppUserModelId().ok())
        .map(|id| id.to_string())
        .filter(|id| !id.trim().is_empty())
    {
        return Some(app_id.trim().eq_ignore_ascii_case("QQ"));
    }
    // Some desktop notifications omit AppInfo. Match only the source metadata
    // for this notification already returned by the authorized Windows API.
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    fallback_sender(&local.join("Microsoft/Windows/Notifications/wpndatabase.db"), key)
}

fn run(
    stopped: mpsc::Receiver<()>,
    enabled: Arc<AtomicBool>,
    shared: Arc<Mutex<win_impl::SharedHookState>>,
    wake: impl Fn(),
    started: i64,
) {
    let Ok(_apartment) = pawkit_core::runtime::Mta::enter() else {
        return;
    };
    let Ok(listener) = UserNotificationListener::Current() else {
        trace_event("QQ Windows 通知监听不可用");
        return;
    };
    let mut cursor = Some(NotificationCursor::new(started));
    let mut last_access = None;
    loop {
        let mut wait = Duration::from_secs(5);
        if enabled.load(Ordering::Relaxed) {
            let allowed = listener.GetAccessStatus().ok()
                == Some(UserNotificationListenerAccessStatus::Allowed);
            if last_access != Some(allowed) {
                trace_event(format!("QQ Windows 通知监听授权={allowed}"));
                last_access = Some(allowed);
            }
            if allowed {
                wait = Duration::from_millis(2500);
                let cursor = cursor.get_or_insert_with(|| NotificationCursor::new(notification_time_now()));
                if read_notifications(&listener, cursor) && enabled.load(Ordering::Relaxed) {
                    let paths = win_impl::client_paths(QQ);
                    let unread = win_impl::qq_notification_target(&paths);
                    let foreground = unsafe { win_impl::foreground_main_pid(QQ, &paths) };
                    let skip_for_fg = foreground.is_some_and(|fg_pid| {
                        unread.pid == 0
                            || fg_pid == unread.pid
                            || win_impl::qq_same_instance(fg_pid, unread.pid, &paths)
                    });
                    if !skip_for_fg {
                        let queued = shared.lock()
                            .is_ok_and(|mut state| state.record_flash(unread, Instant::now()));
                        if queued {
                            trace_event("QQ Windows 新通知已进入百宝袋");
                            wake();
                        }
                    }
                }
            } else {
                wait = Duration::from_secs(10);
                cursor = None;
            }
        } else {
            cursor = None;
        }

        if stopped.recv_timeout(wait) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
    }
}

fn read_notifications(listener: &UserNotificationListener, cursor: &mut NotificationCursor) -> bool {
    let Some(items) = listener.GetNotificationsAsync(NotificationKinds::Toast).ok()
        .and_then(|op| wait_winrt_op_bounded(&op, 750))
    else {
        return false;
    };
    let Ok(size) = items.Size() else { return false };
    let mut active = HashSet::new();
    let mut complete = true;
    let mut arrived = false;
    for index in 0..size {
        let Ok(notification) = items.GetAt(index) else {
            complete = false;
            continue;
        };
        let Ok(key) = toast_key(&notification) else {
            complete = false;
            continue;
        };
        active.insert(key);
        arrived |= cursor.observe(key, || is_qq_notification(&notification, key));
    }
    if complete {
        cursor.seen.retain(|key| active.contains(key));
    }
    arrived
}

#[link(name = "winsqlite3")]
extern "C" {
    fn sqlite3_open_v2(
        filename: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: Option<unsafe extern "C" fn(
            *mut c_void, c_int, *mut *mut c_char, *mut *mut c_char,
        ) -> c_int>,
        data: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

fn fallback_sender(path: &std::path::Path, (id, created): ToastKey) -> Option<bool> {
    unsafe extern "C" fn found(
        output: *mut c_void, count: c_int, values: *mut *mut c_char, _: *mut *mut c_char,
    ) -> c_int {
        if count == 1 && !values.is_null() && !(*values).is_null() {
            *output.cast::<Option<bool>>() = Some(**values == b'1' as c_char);
        }
        0
    }
    let path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let sql = CString::new(format!(
        "SELECT h.PrimaryId = 'QQ' COLLATE NOCASE FROM Notification n          JOIN NotificationHandler h ON h.RecordId=n.HandlerId          WHERE n.Id={id} AND n.ArrivalTime={created} AND n.Type='toast' LIMIT 1"
    )).ok()?;
    let mut db = ptr::null_mut();
    let mut sender: Option<bool> = None;
    unsafe {
        let opened = sqlite3_open_v2(path.as_ptr(), &mut db, 1, ptr::null()) == 0;
        let ok = opened && sqlite3_exec(
            db, sql.as_ptr(), Some(found), (&mut sender as *mut Option<bool>).cast(), ptr::null_mut(),
        ) == 0;
        if !db.is_null() { sqlite3_close(db); }
        if ok { sender } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qq_notification_cursor_ignores_history_and_deduplicates_changes() {
        let mut cursor = NotificationCursor::new(100);
        assert!(!cursor.observe((1, 100), || panic!("Old toasts should not be read")));
        assert!(!cursor.observe((2, 101), || Some(false)));
        assert!(cursor.observe((3, 102), || Some(true)));
        assert!(!cursor.observe((3, 102), || panic!("Toast already seen")));
        assert!(!cursor.observe((3, 103), || None));
        assert!(cursor.observe((3, 103), || Some(true)));
    }

    #[test]
    #[ignore = "Requires authorized Windows notification access and a QQ toast on this machine"]
    fn qq_live_windows_metadata() {
        let _apartment = pawkit_core::runtime::Mta::enter().unwrap();
        {
            let listener = UserNotificationListener::Current().unwrap();
            assert_eq!(listener.GetAccessStatus().unwrap(), UserNotificationListenerAccessStatus::Allowed);
            let mut cursor = NotificationCursor::new(0);
            assert!(read_notifications(&listener, &mut cursor), "Expected a real QQ notification in Windows");
            assert!(!read_notifications(&listener, &mut cursor), "The same QQ notification must not be replayed");
        }
    }
}
