//! 零第三方依赖目录变更监听器：
//! - Windows 平台：基于 `CreateFileW(FILE_LIST_DIRECTORY | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)`、
//!   `ReadDirectoryChangesW`、`OVERLAPPED`、`WaitForMultipleObjects` 与 `CancelIoEx`，
//!   实现事件驱动监听、缺失目录 2 秒轻量重试、以及毫秒级零句柄泄漏关停；
//! - 非 Windows 平台：基于 `Condvar` 的轻量回退等待。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    FsChanged,
    Command,
    Timeout,
    DirectoryRetry,
    Stopped,
}

#[cfg(windows)]
mod imp {
    use super::WatchEvent;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
        FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects,
    };

    const NOTIFY_BUF_BYTES: usize = 64 * 1024;
    const MISSING_DIR_RETRY: Duration = Duration::from_secs(2);
    const PARTIAL_MISSING_DIR_RETRY: Duration = Duration::from_secs(15);
    /// Win32 `MAXIMUM_WAIT_OBJECTS = 64`；扣除 `stop_event` 与 `wake_event` 后保留余量，硬上限 60 个目录。
    pub(crate) const MAX_WATCH_DIRS: usize = 60;

    struct OwnedHandle(HANDLE);

    // 独占所有权的 Win32 内核句柄可安全移交至单个后台监听线程使用。
    unsafe impl Send for OwnedHandle {}

    impl OwnedHandle {
        fn raw(&self) -> HANDLE {
            self.0
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct WinSignalEvents {
        stop_event: HANDLE,
        wake_event: HANDLE,
        stopped: AtomicBool,
    }

    // Win32 Event 内核句柄支持跨线程安全地调用 SetEvent 与 WaitForMultipleObjects。
    unsafe impl Send for WinSignalEvents {}
    unsafe impl Sync for WinSignalEvents {}

    impl WinSignalEvents {
        fn new() -> Option<Self> {
            unsafe {
                let stop_event = CreateEventW(None, true, false, PCWSTR::null()).ok()?;
                let wake_event = match CreateEventW(None, false, false, PCWSTR::null()) {
                    Ok(h) => h,
                    Err(_) => {
                        let _ = CloseHandle(stop_event);
                        return None;
                    }
                };
                Some(Self {
                    stop_event,
                    wake_event,
                    stopped: AtomicBool::new(false),
                })
            }
        }
    }

    impl Drop for WinSignalEvents {
        fn drop(&mut self) {
            unsafe {
                if !self.stop_event.is_invalid() {
                    let _ = CloseHandle(self.stop_event);
                }
                if !self.wake_event.is_invalid() {
                    let _ = CloseHandle(self.wake_event);
                }
            }
        }
    }

    #[derive(Clone)]
    pub struct WatcherControl {
        events: Arc<WinSignalEvents>,
    }

    impl WatcherControl {
        pub fn wake(&self) {
            unsafe {
                let _ = SetEvent(self.events.wake_event);
            }
        }

        pub fn stop(&self) {
            self.events.stopped.store(true, Ordering::Release);
            unsafe {
                let _ = SetEvent(self.events.stop_event);
            }
        }

        pub fn is_stopped(&self) -> bool {
            self.events.stopped.load(Ordering::Acquire)
        }
    }

    struct WatchSlot {
        watch_dir: PathBuf,
        io_event: OwnedHandle,
        dir_handle: Option<OwnedHandle>,
        io_pending: bool,
        overlapped: Box<OVERLAPPED>,
        buf: Box<[u8; NOTIFY_BUF_BYTES]>,
    }

    unsafe impl Send for WatchSlot {}

    impl WatchSlot {
        fn new(watch_dir: PathBuf) -> Option<Self> {
            let io_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()).ok()? };
            Some(Self {
                watch_dir,
                io_event: OwnedHandle(io_event),
                dir_handle: None,
                io_pending: false,
                overlapped: Box::new(OVERLAPPED::default()),
                buf: Box::new([0u8; NOTIFY_BUF_BYTES]),
            })
        }

        fn cancel_and_drain(&mut self) {
            if self.io_pending {
                if let Some(ref dir) = self.dir_handle {
                    unsafe {
                        let _ = CancelIoEx(dir.raw(), Some(&*self.overlapped));
                        let mut transferred = 0u32;
                        let _ = GetOverlappedResult(
                            dir.raw(),
                            &*self.overlapped,
                            &mut transferred,
                            true,
                        );
                    }
                }
                self.io_pending = false;
            }
        }

        fn ensure_armed(&mut self) -> bool {
            let mut newly_opened = false;
            if self.dir_handle.is_none() {
                if let Some(h) = open_watch_dir(&self.watch_dir) {
                    self.dir_handle = Some(h);
                    newly_opened = true;
                } else {
                    return false;
                }
            }
            if !self.io_pending {
                if let Some(ref dir) = self.dir_handle {
                    unsafe {
                        let _ = ResetEvent(self.io_event.raw());
                        *self.overlapped = OVERLAPPED::default();
                        self.overlapped.hEvent = self.io_event.raw();
                        let res = ReadDirectoryChangesW(
                            dir.raw(),
                            self.buf.as_mut_ptr() as *mut c_void,
                            self.buf.len() as u32,
                            true,
                            FILE_NOTIFY_CHANGE_FILE_NAME
                                | FILE_NOTIFY_CHANGE_DIR_NAME
                                | FILE_NOTIFY_CHANGE_SIZE
                                | FILE_NOTIFY_CHANGE_LAST_WRITE,
                            None,
                            Some(&mut *self.overlapped),
                            None,
                        );
                        if res.is_ok() {
                            self.io_pending = true;
                        } else {
                            self.dir_handle = None;
                            return false;
                        }
                    }
                }
            }
            newly_opened
        }
    }

    impl Drop for WatchSlot {
        fn drop(&mut self) {
            self.cancel_and_drain();
        }
    }

    pub struct DirWatcher {
        events: Arc<WinSignalEvents>,
        slots: Vec<WatchSlot>,
    }

    // DirWatcher 创建时尚未发起任何重叠 I/O，整体移交至单个后台工作线程独占驱动。
    unsafe impl Send for DirWatcher {}

    pub fn create_watcher_pair(watch_dir: Option<PathBuf>) -> Option<(WatcherControl, DirWatcher)> {
        create_multi_watcher_pair(watch_dir.into_iter().collect())
    }

    pub fn create_multi_watcher_pair(
        watch_dirs: Vec<PathBuf>,
    ) -> Option<(WatcherControl, DirWatcher)> {
        let events = Arc::new(WinSignalEvents::new()?);
        let deduped = dedup_and_cap_watch_dirs(watch_dirs, MAX_WATCH_DIRS);
        let mut slots = Vec::with_capacity(deduped.len());
        for dir in deduped {
            slots.push(WatchSlot::new(dir)?);
        }
        let control = WatcherControl {
            events: Arc::clone(&events),
        };
        let watcher = DirWatcher { events, slots };
        Some((control, watcher))
    }

    fn dedup_and_cap_watch_dirs(watch_dirs: Vec<PathBuf>, cap: usize) -> Vec<PathBuf> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::with_capacity(watch_dirs.len().min(cap));
        for dir in watch_dirs {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let key = dir.to_string_lossy().to_ascii_lowercase();
            if seen.insert(key) {
                out.push(dir);
                if out.len() >= cap {
                    break;
                }
            }
        }
        out
    }

    fn open_watch_dir(dir: &Path) -> Option<OwnedHandle> {
        if !dir.is_dir() {
            return None;
        }
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            )
            .ok()?
        };
        if handle.is_invalid() {
            return None;
        }
        Some(OwnedHandle(handle))
    }

    impl DirWatcher {
        pub fn is_stopped(&self) -> bool {
            self.events.stopped.load(Ordering::Acquire)
        }

        fn cancel_and_drain(&mut self) {
            for slot in &mut self.slots {
                slot.cancel_and_drain();
            }
        }

        /// 等待目录变更、控制命令或超时；若有缺失目录则以 2 秒步进在 `stop_event` 上休眠重试。
        pub fn wait(&mut self, timeout: Duration, watch_enabled: bool) -> WatchEvent {
            if self.is_stopped() {
                return WatchEvent::Stopped;
            }

            if !watch_enabled {
                self.cancel_and_drain();
                for slot in &mut self.slots {
                    slot.dir_handle = None;
                }
                return self.wait_control_only(timeout);
            }

            let mut any_newly_opened = false;
            let mut any_missing = false;
            for slot in &mut self.slots {
                if slot.ensure_armed() {
                    any_newly_opened = true;
                }
                if !slot.io_pending {
                    any_missing = true;
                }
            }
            if any_newly_opened {
                // 目录刚出现并成功挂载监控，立刻通知上层扫描一次
                return WatchEvent::FsChanged;
            }

            let mut handles: Vec<HANDLE> = Vec::with_capacity(2 + self.slots.len());
            let mut slot_indices: Vec<usize> = Vec::with_capacity(self.slots.len());
            handles.push(self.events.stop_event);
            handles.push(self.events.wake_event);
            for (idx, slot) in self.slots.iter().enumerate() {
                if handles.len() >= 64 {
                    break;
                }
                if slot.io_pending {
                    handles.push(slot.io_event.raw());
                    slot_indices.push(idx);
                }
            }

            if slot_indices.is_empty() {
                let capped = timeout.min(MISSING_DIR_RETRY);
                return match self.wait_control_only(capped) {
                    WatchEvent::Timeout => WatchEvent::DirectoryRetry,
                    other => other,
                };
            }

            let effective_timeout = if any_missing {
                timeout.min(PARTIAL_MISSING_DIR_RETRY)
            } else {
                timeout
            };
            let ms = effective_timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
            let wait_res = unsafe { WaitForMultipleObjects(&handles, false, ms) };

            if wait_res == WAIT_OBJECT_0 || self.is_stopped() {
                WatchEvent::Stopped
            } else if wait_res == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                WatchEvent::Command
            } else if wait_res.0 >= WAIT_OBJECT_0.0 + 2
                && (wait_res.0 - WAIT_OBJECT_0.0 - 2) < slot_indices.len() as u32
            {
                let slot_idx = slot_indices[(wait_res.0 - WAIT_OBJECT_0.0 - 2) as usize];
                let slot = &mut self.slots[slot_idx];
                slot.io_pending = false;
                if let Some(ref dir) = slot.dir_handle {
                    let mut transferred = 0u32;
                    let ok = unsafe {
                        GetOverlappedResult(dir.raw(), &*slot.overlapped, &mut transferred, false)
                    };
                    if ok.is_err() {
                        // 目录可能被删除或句柄失效：清理句柄，下次迭代自动重试
                        slot.dir_handle = None;
                    }
                }
                WatchEvent::FsChanged
            } else if wait_res == WAIT_TIMEOUT {
                WatchEvent::Timeout
            } else {
                // 异常返回时重置目录监控句柄并回退
                self.cancel_and_drain();
                for slot in &mut self.slots {
                    slot.dir_handle = None;
                }
                WatchEvent::Timeout
            }
        }

        fn wait_control_only(&self, timeout: Duration) -> WatchEvent {
            let handles = [self.events.stop_event, self.events.wake_event];
            let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
            let wait_res = unsafe { WaitForMultipleObjects(&handles, false, ms) };
            if wait_res == WAIT_OBJECT_0 || self.is_stopped() {
                WatchEvent::Stopped
            } else if wait_res == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                WatchEvent::Command
            } else {
                WatchEvent::Timeout
            }
        }
    }

    impl Drop for DirWatcher {
        fn drop(&mut self) {
            // 必须在 overlapped 与 buf 字段销毁前取消并排空内核重叠 I/O！
            self.cancel_and_drain();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::WatchEvent;
    use std::path::PathBuf;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    struct FallbackState {
        stopped: bool,
        woken: bool,
    }

    #[derive(Clone)]
    pub struct WatcherControl {
        inner: Arc<(Mutex<FallbackState>, Condvar)>,
    }

    impl WatcherControl {
        pub fn wake(&self) {
            let (lock, cv) = &*self.inner;
            if let Ok(mut st) = lock.lock() {
                st.woken = true;
                cv.notify_all();
            }
        }

        pub fn stop(&self) {
            let (lock, cv) = &*self.inner;
            if let Ok(mut st) = lock.lock() {
                st.stopped = true;
                cv.notify_all();
            }
        }

        pub fn is_stopped(&self) -> bool {
            self.inner
                .0
                .lock()
                .map(|st| st.stopped)
                .unwrap_or(true)
        }
    }

    pub struct DirWatcher {
        _watch_dir: Option<PathBuf>,
        inner: Arc<(Mutex<FallbackState>, Condvar)>,
    }

    pub fn create_watcher_pair(watch_dir: Option<PathBuf>) -> Option<(WatcherControl, DirWatcher)> {
        create_multi_watcher_pair(watch_dir.into_iter().collect())
    }

    pub fn create_multi_watcher_pair(
        watch_dirs: Vec<PathBuf>,
    ) -> Option<(WatcherControl, DirWatcher)> {
        let inner = Arc::new((
            Mutex::new(FallbackState {
                stopped: false,
                woken: false,
            }),
            Condvar::new(),
        ));
        Some((
            WatcherControl {
                inner: Arc::clone(&inner),
            },
            DirWatcher {
                _watch_dir: watch_dirs.into_iter().next(),
                inner,
            },
        ))
    }

    impl DirWatcher {
        pub fn is_stopped(&self) -> bool {
            self.inner
                .0
                .lock()
                .map(|st| st.stopped)
                .unwrap_or(true)
        }

        pub fn wait(&mut self, timeout: Duration, watch_enabled: bool) -> WatchEvent {
            let effective = if watch_enabled {
                timeout.min(Duration::from_secs(2))
            } else {
                timeout
            };
            let (lock, cv) = &*self.inner;
            let Ok(mut st) = lock.lock() else {
                return WatchEvent::Stopped;
            };
            if st.stopped {
                return WatchEvent::Stopped;
            }
            if st.woken {
                st.woken = false;
                return WatchEvent::Command;
            }
            let (mut st, res) = match cv.wait_timeout(st, effective) {
                Ok(pair) => pair,
                Err(_) => return WatchEvent::Stopped,
            };
            if st.stopped {
                WatchEvent::Stopped
            } else if st.woken {
                st.woken = false;
                WatchEvent::Command
            } else if res.timed_out() {
                if watch_enabled {
                    WatchEvent::FsChanged
                } else {
                    WatchEvent::Timeout
                }
            } else {
                WatchEvent::Timeout
            }
        }
    }
}

pub use imp::{create_multi_watcher_pair, create_watcher_pair, DirWatcher, WatcherControl};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    struct TempWatchDir(PathBuf);

    impl TempWatchDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-ai-sessions-watch-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for TempWatchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn watcher_detects_nested_write_and_stops_immediately_even_when_dir_missing() {
        // 1. 缺失目录时 stop() 必须立即唤醒退出，绝不卡满 2 秒重试周期
        let missing = TempWatchDir::new("missing");
        let (ctrl_m, mut watcher_m) = create_watcher_pair(Some(missing.0.clone())).unwrap();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            ctrl_m.stop();
        });
        let t0 = Instant::now();
        let ev = watcher_m.wait(Duration::from_secs(5), true);
        stopper.join().unwrap();
        assert_eq!(ev, WatchEvent::Stopped);
        assert!(t0.elapsed() < Duration::from_secs(1));

        // 2. 真实子目录写入触发事件通知，且 Drop 取消挂起重叠 I/O 干净退出
        let existing = TempWatchDir::new("existing");
        let nested = existing.0.join("sessions");
        std::fs::create_dir_all(&nested).unwrap();
        let (ctrl, mut watcher) = create_watcher_pair(Some(existing.0.clone())).unwrap();
        // 首次调用挂载目录监听句柄并通知扫描一次
        assert_eq!(watcher.wait(Duration::from_millis(50), true), WatchEvent::FsChanged);

        let target = nested.join("rollout-live.jsonl");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            std::fs::write(&target, "{\"type\":\"event_msg\"}\n").unwrap();
        });
        let ev2 = watcher.wait(Duration::from_secs(3), true);
        writer.join().unwrap();
        assert_eq!(ev2, WatchEvent::FsChanged);

        ctrl.stop();
        drop(watcher);
    }

    #[test]
    fn multi_watcher_caps_above_win32_wait_limit_cleanly() {
        let base = TempWatchDir::new("cap64");
        let mut dirs = Vec::new();
        for i in 0..75 {
            let p = base.0.join(format!("d{i}"));
            if i < 5 {
                std::fs::create_dir_all(&p).unwrap();
            }
            dirs.push(p);
        }
        let (ctrl, mut watcher) = create_multi_watcher_pair(dirs).unwrap();
        assert_eq!(
            watcher.wait(Duration::from_millis(50), true),
            WatchEvent::FsChanged
        );
        // 有部分目录存在、部分目录缺失时，等待超时返回 Timeout 而不触发错误或死循环
        assert_eq!(
            watcher.wait(Duration::from_millis(60), true),
            WatchEvent::Timeout
        );
        ctrl.stop();
        drop(watcher);
    }
}

