//! 后台任务进程级并发限额（`Lane`）、超时挂起请求回收（`PendingRequests`）、
//! 定长滚动诊断日志（`append_log`）、进程资源熔断守护（`Guard` / `ResourceMonitor`）
//! 与 Windows Runtime MTA 生命周期及有界异步等待辅助。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 进程级并发通道：保证任意慢速 Win32 / UIA / Shell / WinRT / 网络渲染调用都有严格线程上限，绝不无限堆积线程。
pub struct Lane {
    pub name: &'static str,
    limit: usize,
    active: AtomicUsize,
    started: AtomicUsize,
    denied: AtomicUsize,
}

impl Lane {
    pub const fn new(name: &'static str, limit: usize) -> Self {
        Self {
            name,
            limit,
            active: AtomicUsize::new(0),
            started: AtomicUsize::new(0),
            denied: AtomicUsize::new(0),
        }
    }

    pub fn acquire(&'static self) -> Option<Lease> {
        let mut cur = self.active.load(Ordering::Relaxed);
        loop {
            if cur >= self.limit {
                self.denied.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            match self.active.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
        self.started.fetch_add(1, Ordering::Relaxed);
        Some(Lease(self))
    }

    pub fn spawn(
        &'static self,
        run: impl FnOnce() + Send + 'static,
    ) -> Option<std::thread::JoinHandle<()>> {
        self.acquire()?.spawn(run)
    }

    pub fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }
}

pub struct Lease(&'static Lane);

impl Lease {
    pub fn spawn(
        self,
        run: impl FnOnce() + Send + 'static,
    ) -> Option<std::thread::JoinHandle<()>> {
        std::thread::Builder::new()
            .name(self.0.name.into())
            .spawn(move || {
                let _lease = self;
                run();
            })
            .ok()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::Release);
    }
}

pub static MESSENGER_OPEN: Lane = Lane::new("pawkit-messenger-open", 1);
pub static SHELL_OPEN: Lane = Lane::new("pawkit-shell-open", 2);
pub static FILE_DIALOG: Lane = Lane::new("pawkit-file-dialog", 1);
pub static SHELF_METADATA: Lane = Lane::new("pawkit-shelf-metadata", 1);
pub static AVOIDANCE_APP_SCAN: Lane = Lane::new("pawkit-avoidance-app-scan", 1);
pub static PETPACK_SCAN: Lane = Lane::new("pawkit-petpack-scan", 1);
pub static PETPACK_LOAD: Lane = Lane::new("pawkit-petpack-load", 1);
pub static SHARE_CARD: Lane = Lane::new("pawkit-share-card", 1);
pub static MEDIA_POLLER: Lane = Lane::new("pawkit-media-poller", 1);
pub static MEDIA_CONTROL: Lane = Lane::new("pawkit-media-control", 1);
pub static WINRT_ASYNC: Lane = Lane::new("pawkit-winrt-async", 8);
pub static BLUETOOTH: Lane = Lane::new("pawkit-bluetooth", 1);
pub static AI_SESSIONS: Lane = Lane::new("pawkit-ai-sessions", 1);
pub static PLUGIN_SCAN: Lane = Lane::new("pawkit-plugin-scan", 1);
pub static PLUGIN_IPC: Lane = Lane::new("pawkit-plugin-ipc", 2);
pub static THEME_SCAN: Lane = Lane::new("pawkit-theme-scan", 1);
static RESOURCE_MONITOR: Lane = Lane::new("pawkit-diagnostics", 1);

pub static TIMEOUTS: AtomicUsize = AtomicUsize::new(0);
pub static CONTROL_DROPPED: AtomicUsize = AtomicUsize::new(0);

struct Pending {
    _lease: Lease,
    is_done: Box<dyn FnMut() -> bool + Send>,
    deadline: Instant,
}

/// 持有已超时取消但尚未在系统侧真正结束的 WinRT 异步操作名额，防止挂死客户端耗尽系统句柄。
/// 系统侧操作一经结束即刻释放名额；若始终未结束则在安全上限 `deadline` 到期后强制回收。
pub struct PendingRequests(Mutex<Vec<Pending>>);

impl Default for PendingRequests {
    fn default() -> Self {
        Self::new()
    }
}

impl PendingRequests {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    pub fn retain(
        &self,
        lease: Lease,
        is_done: impl FnMut() -> bool + Send + 'static,
        deadline: Instant,
    ) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Pending {
                _lease: lease,
                is_done: Box::new(is_done),
                deadline,
            });
    }

    pub fn reap(&self, now: Instant) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain_mut(|pending| now < pending.deadline && !(pending.is_done)());
    }
}

pub static PENDING: PendingRequests = PendingRequests::new();

#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    pub private_bytes: usize,
    pub working_bytes: usize,
    pub handles: u32,
    pub threads: u32,
}

impl Snapshot {
    pub fn abnormal(&self) -> bool {
        self.private_bytes >= 768 * 1024 * 1024 || self.threads >= 128 || self.handles >= 4096
    }

    /// 远超正常范围（持续泄漏时触发后台媒体/外设轮询熔断，保护用户整机流畅）。
    pub fn severe(&self) -> bool {
        self.private_bytes >= 1792 * 1024 * 1024 || self.threads >= 400 || self.handles >= 16384
    }
}

/// 连续两次采样均严重超标时触发一次性熔断，单次瞬时峰值不误判。
pub struct Guard {
    strikes: AtomicUsize,
    tripped: AtomicBool,
}

impl Default for Guard {
    fn default() -> Self {
        Self::new()
    }
}

impl Guard {
    pub const fn new() -> Self {
        Self {
            strikes: AtomicUsize::new(0),
            tripped: AtomicBool::new(false),
        }
    }

    pub fn observe(&self, value: &Snapshot) -> bool {
        if !value.severe() {
            self.strikes.store(0, Ordering::Relaxed);
            return false;
        }
        self.strikes.fetch_add(1, Ordering::Relaxed) + 1 >= 2
            && !self.tripped.swap(true, Ordering::AcqRel)
    }

    pub fn tripped(&self) -> bool {
        self.tripped.load(Ordering::Acquire)
    }
}

pub static GUARD: Guard = Guard::new();

#[cfg(windows)]
pub fn snapshot() -> Option<Snapshot> {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        working: usize,
        paged_peak: usize,
        paged: usize,
        nonpaged_peak: usize,
        nonpaged: usize,
        pagefile: usize,
        pagefile_peak: usize,
        private: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Thread {
        size: u32,
        usage: u32,
        id: u32,
        owner: u32,
        base: i32,
        delta: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, memory: *mut Memory, size: u32) -> i32;
        fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut Thread) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut Thread) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    unsafe {
        let mut memory = Memory {
            size: std::mem::size_of::<Memory>() as u32,
            ..Default::default()
        };
        let mut handles = 0u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, memory.size) == 0
            || GetProcessHandleCount(GetCurrentProcess(), &mut handles) == 0
        {
            return None;
        }
        let snap = CreateToolhelp32Snapshot(4, 0);
        if snap as isize == -1 {
            return None;
        }
        let mut entry = Thread {
            size: std::mem::size_of::<Thread>() as u32,
            ..Default::default()
        };
        let mut threads = 0u32;
        let my_pid = GetCurrentProcessId();
        let mut valid = Thread32First(snap, &mut entry);
        while valid != 0 {
            if entry.owner == my_pid {
                threads += 1;
            }
            valid = Thread32Next(snap, &mut entry);
        }
        CloseHandle(snap);
        Some(Snapshot {
            private_bytes: memory.private,
            working_bytes: memory.working,
            handles,
            threads,
        })
    }
}

#[cfg(not(windows))]
pub fn snapshot() -> Option<Snapshot> {
    None
}

const RESOURCE_LOG_LIMIT: u64 = 512 * 1024;

fn append_rotating(directory: &Path, name: &str, limit: u64, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    if line.len() as u64 > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "diagnostic line exceeds limit",
        ));
    }
    std::fs::create_dir_all(directory)?;
    let path = directory.join(format!("{name}.log"));
    if std::fs::metadata(&path).map_or(0, |m| m.len()) + line.len() as u64 > limit {
        let previous = directory.join(format!("{name}.previous.log"));
        if previous.exists() {
            let _ = std::fs::remove_file(&previous);
        }
        let _ = std::fs::rename(&path, previous);
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// 隐私安全的功能诊断滚动日志（单份上限 256 KB，单行截断 2048 字符，绝不阻塞主流程）。
pub fn append_log(directory: &Path, file: &str, line: &str) {
    let name = file.strip_suffix(".log").unwrap_or(file);
    let ts = chrono::Local::now().format("%H:%M:%S%.3f");
    let mut formatted: String = format!("{ts} {}", line.trim_end())
        .chars()
        .take(2048)
        .collect();
    formatted.push('\n');
    let _ = append_rotating(directory, name, 256 * 1024, &formatted);
}

fn format_resource_record(value: Snapshot) -> String {
    use std::fmt::Write;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut line = format!(
        "time={now} ver={} pid={} private={} working={} handles={} threads={} abnormal={} timeouts={} ctrl_dropped={}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        value.private_bytes,
        value.working_bytes,
        value.handles,
        value.threads,
        value.abnormal(),
        TIMEOUTS.load(Ordering::Relaxed),
        CONTROL_DROPPED.load(Ordering::Relaxed),
    );
    for lane in [
        &MESSENGER_OPEN,
        &SHELL_OPEN,
        &FILE_DIALOG,
        &SHELF_METADATA,
        &AVOIDANCE_APP_SCAN,
        &PETPACK_SCAN,
        &PETPACK_LOAD,
        &SHARE_CARD,
        &MEDIA_POLLER,
        &MEDIA_CONTROL,
        &WINRT_ASYNC,
        &BLUETOOTH,
        &AI_SESSIONS,
        &PLUGIN_SCAN,
        &PLUGIN_IPC,
        &THEME_SCAN,
        &RESOURCE_MONITOR,
    ] {
        let _ = write!(
            line,
            " {}={}/{}/{}/{}",
            lane.name,
            lane.active(),
            lane.limit,
            lane.started.load(Ordering::Relaxed),
            lane.denied.load(Ordering::Relaxed)
        );
    }
    line.push('\n');
    line
}

/// 持有期间每 30 秒采样一次进程句柄/线程/内存；销毁时立即唤醒退出。
pub struct ResourceMonitor {
    _stop: std::sync::mpsc::Sender<()>,
}

impl ResourceMonitor {
    pub fn start(directory: PathBuf) -> Option<Self> {
        let (stop, rx) = std::sync::mpsc::channel();
        RESOURCE_MONITOR.spawn(move || loop {
            let mut interval = Duration::from_secs(30);
            if let Some(val) = snapshot() {
                let line = format_resource_record(val);
                let _ = append_rotating(&directory, "resources", RESOURCE_LOG_LIMIT, &line);
                if val.abnormal() {
                    let _ = std::fs::write(directory.join("last-resource-anomaly.log"), &line);
                    interval = Duration::from_secs(5);
                }
                if GUARD.observe(&val) {
                    let _ = std::fs::write(
                        directory.join("resource-guard.log"),
                        format!("已触发后台资源保护熔断，自动暂停媒体与蓝牙轮询\n{line}"),
                    );
                }
            }
            if rx.recv_timeout(interval) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                break;
            }
        })?;
        Some(Self { _stop: stop })
    }
}

/// Windows Runtime 多线程套间（MTA）生命周期守卫，保障短生命周期工作线程安全访问 WinRT 工厂。
#[cfg(windows)]
pub struct Mta(std::marker::PhantomData<std::rc::Rc<()>>);

#[cfg(windows)]
impl Mta {
    pub fn enter() -> windows::core::Result<Self> {
        use std::sync::OnceLock;
        use windows::core::{Error, HRESULT};
        use windows::Win32::System::Com::CoIncrementMTAUsage;
        use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

        // windows-core retains agile activation factories for the entire process. Keep one
        // matching MTA reference so its DLLs remain loaded when the last worker exits.
        static PROCESS_USAGE: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();

        // Balance each thread separately. Do not let the guard move to another thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let apartment = Self(std::marker::PhantomData);
        let usage = *PROCESS_USAGE.get_or_init(|| unsafe {
            CoIncrementMTAUsage().map(|_| ()).map_err(|error| error.code())
        });
        usage.map_err(Error::from_hresult)?;
        Ok(apartment)
    }
}

#[cfg(windows)]
impl Drop for Mta {
    fn drop(&mut self) {
        use windows::Win32::System::WinRT::RoUninitialize;
        unsafe { RoUninitialize() };
    }
}

/// 受 `WINRT_ASYNC` 并发配额与 `PENDING` 超时挂起回收保护的 WinRT 异步等待辅助函数。
#[cfg(windows)]
pub fn wait_winrt_op_bounded<T: windows::core::RuntimeType + 'static>(
    op: &windows::Foundation::IAsyncOperation<T>,
    timeout_ms: u64,
) -> Option<T> {
    use windows::Foundation::AsyncStatus;

    let now = Instant::now();
    PENDING.reap(now);
    let lease = WINRT_ASYNC.acquire()?;
    let start = Instant::now();
    while !op.Status().is_ok_and(|st| st != AsyncStatus::Started) {
        if start.elapsed() >= Duration::from_millis(timeout_ms) {
            let _ = op.Cancel();
            TIMEOUTS.fetch_add(1, Ordering::Relaxed);
            let op_clone = op.clone();
            let deadline = Instant::now() + Duration::from_secs(30);
            PENDING.retain(
                lease,
                move || {
                    let finished = match op_clone.Status() {
                        Ok(st) => st != AsyncStatus::Started,
                        Err(_) => true,
                    };
                    if finished {
                        let _ = op_clone.Close();
                        true
                    } else {
                        false
                    }
                },
                deadline,
            );
            return None;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let res = op.GetResults().ok();
    let _ = op.Close();
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lane_enforces_strict_concurrency_cap_and_releases_cleanly() {
        static TEST_LANE: Lane = Lane::new("pawkit-lane-test", 2);
        let (tx1, rx1) = std::sync::mpsc::channel::<()>();
        let (tx2, rx2) = std::sync::mpsc::channel::<()>();
        let h1 = TEST_LANE
            .spawn(move || {
                let _ = rx1.recv();
            })
            .unwrap();
        let h2 = TEST_LANE
            .spawn(move || {
                let _ = rx2.recv();
            })
            .unwrap();
        for _ in 0..500 {
            assert!(TEST_LANE.spawn(|| panic!("不得突破并发上限")).is_none());
        }
        assert_eq!(TEST_LANE.active(), 2);
        drop((tx1, tx2));
        h1.join().unwrap();
        h2.join().unwrap();
        assert_eq!(TEST_LANE.active(), 0);
    }

    #[test]
    fn pending_requests_releases_lease_immediately_when_done_or_after_ttl() {
        use std::sync::Arc;

        static TEST_PENDING_LANE: Lane = Lane::new("pawkit-pending-test", 2);
        let pending = PendingRequests::new();
        let t0 = Instant::now();

        let done = Arc::new(AtomicBool::new(false));
        let done_flag = Arc::clone(&done);
        let lease1 = TEST_PENDING_LANE.acquire().unwrap();
        pending.retain(
            lease1,
            move || done_flag.load(Ordering::Acquire),
            t0 + Duration::from_secs(30),
        );
        assert_eq!(TEST_PENDING_LANE.active(), 1);
        pending.reap(t0 + Duration::from_millis(10));
        assert_eq!(TEST_PENDING_LANE.active(), 1);

        // 异步操作取消完成后应立即释放名额，不必苦等 30 秒
        done.store(true, Ordering::Release);
        pending.reap(t0 + Duration::from_millis(20));
        assert_eq!(TEST_PENDING_LANE.active(), 0);

        // 若系统侧操作始终未结束，达到安全上限 TTL 后强制释放
        let lease2 = TEST_PENDING_LANE.acquire().unwrap();
        pending.retain(lease2, || false, t0 + Duration::from_secs(30));
        assert_eq!(TEST_PENDING_LANE.active(), 1);
        pending.reap(t0 + Duration::from_secs(29));
        assert_eq!(TEST_PENDING_LANE.active(), 1);
        pending.reap(t0 + Duration::from_secs(30));
        assert_eq!(TEST_PENDING_LANE.active(), 0);
    }

    #[test]
    fn guard_trips_only_on_two_consecutive_severe_samples() {
        let guard = Guard::new();
        let ok = Snapshot {
            private_bytes: 320 * 1024 * 1024,
            threads: 28,
            handles: 520,
            ..Default::default()
        };
        let bad = Snapshot {
            threads: 600,
            handles: 20_000,
            ..ok
        };
        assert!(!guard.observe(&bad));
        assert!(!guard.observe(&ok));
        assert!(!guard.observe(&bad));
        assert!(guard.observe(&bad));
        assert!(guard.tripped());
        assert!(!guard.observe(&bad));
    }

    #[test]
    fn resource_record_includes_plugin_and_theme_lanes() {
        let line = format_resource_record(Snapshot::default());
        assert!(line.contains("pawkit-ai-sessions="));
        assert!(line.contains("pawkit-plugin-scan="));
        assert!(line.contains("pawkit-plugin-ipc="));
        assert!(line.contains("pawkit-theme-scan="));
    }

    #[test]
    fn rotating_logs_cap_file_size_and_line_length() {
        let dir = std::env::temp_dir().join(format!("pawkit-core-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for _ in 0..260 {
            append_log(&dir, "messenger-events.log", &"测".repeat(3000));
        }
        for name in ["messenger-events.log", "messenger-events.previous.log"] {
            let p = dir.join(name);
            let txt = std::fs::read_to_string(&p).unwrap();
            assert!(txt.len() <= 256 * 1024);
            assert!(txt.lines().all(|l| l.chars().count() <= 2048));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn mta_can_enter_and_exit_cleanly_across_worker_threads() {
        for _ in 0..8 {
            std::thread::spawn(|| {
                let _apartment = Mta::enter().unwrap();
            })
            .join()
            .unwrap();
        }
    }

    #[cfg(windows)]
    #[test]
    fn resource_snapshot_does_not_leak_handles() {
        let min_growth = (0..3)
            .map(|_| {
                let before = snapshot().unwrap();
                for _ in 0..80 {
                    let s = snapshot().unwrap();
                    assert!(s.threads > 0 && s.private_bytes > 0);
                }
                snapshot().unwrap().handles.saturating_sub(before.handles)
            })
            .min()
            .unwrap();
        assert!(min_growth <= 8, "80 次采样后句柄增长异常: {min_growth}");
    }
}
