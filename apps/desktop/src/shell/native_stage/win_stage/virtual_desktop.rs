//! Windows 虚拟桌面视图级（View-Only）跨桌面常驻与任务栏隐藏异步 COM 调度器。
//!
//! 关键设计：
//! - 仅通过 `IVirtualDesktopPinnedApps::PinView` 固定桌宠舞台与顶部胶囊的 Shell View，
//!   绝不调用 `PinAppId`，因此设置窗口等普通子窗口仍保持标准单桌面行为；
//! - 所有跨进程 Shell COM RPC（`CLSID_ImmersiveShell` / `ITaskbarList::DeleteTab`）均在
//!   独立后台 STA 线程 `pawkit-shell-com` 执行，严禁在主 UI STA 线程上直接调用
//!   `CoCreateInstance`——否则 `combase!CoWaitForMultipleHandles` 的 STA 模态消息循环会
//!   以 `PeekMessageW(PM_REMOVE)` 吞掉任务栏点击发往设置窗口的 `WM_SYSCOMMAND(SC_RESTORE)`；
//! - 同时监听 `TaskbarCreated` 在 Explorer 重启后自动重连，接口不可用时按 `[2s..60s]` 指数退避。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{GUID, HRESULT};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

struct ComStaGuard {
    should_uninit: bool,
}

impl ComStaGuard {
    unsafe fn init() -> Self {
        // S_OK / S_FALSE 表示本调用递增了线程 COM 引用计数，Drop 时必须配对 CoUninitialize；
        // RPC_E_CHANGED_MODE 表示线程已以 MTA 初始化，不得反初始化。
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        Self {
            should_uninit: hr.is_ok(),
        }
    }
}

impl Drop for ComStaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// 校验 Windows 版本号（需 Windows 10 1607 / Build >= 14393），避免在过旧或不兼容内核上探测未公开 Shell COM 接口。
fn is_supported_virtual_desktop_build() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        #[repr(C)]
        struct RtlOsVersionInfoW {
            os_version_info_size: u32,
            major_version: u32,
            minor_version: u32,
            build_number: u32,
            platform_id: u32,
            csd_version: [u16; 128],
        }
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(lp_version_info: *mut RtlOsVersionInfoW) -> i32;
        }
        let mut info = RtlOsVersionInfoW {
            os_version_info_size: std::mem::size_of::<RtlOsVersionInfoW>() as u32,
            major_version: 0,
            minor_version: 0,
            build_number: 0,
            platform_id: 0,
            csd_version: [0; 128],
        };
        let status = unsafe { RtlGetVersion(&mut info) };
        status == 0 && info.major_version == 10 && info.build_number >= 14393
    })
}

static PIN_ENABLED: AtomicBool = AtomicBool::new(true);
static TASKBAR_GEN: AtomicU64 = AtomicU64::new(0);

pub fn set_pin_across_virtual_desktops(enabled: bool) {
    PIN_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn pin_across_virtual_desktops_enabled() -> bool {
    PIN_ENABLED.load(Ordering::Relaxed)
}

pub fn notify_taskbar_created() {
    TASKBAR_GEN.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn taskbar_generation() -> u64 {
    TASKBAR_GEN.load(Ordering::Relaxed)
}

// CLSID_ImmersiveShell = {C2F03A33-21F5-47FA-B4BB-156362A2F239}
const CLSID_IMMERSIVE_SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
// IID_IServiceProvider = {6D5140C1-7436-11CE-8034-00AA006009FA}
const IID_ISERVICE_PROVIDER: GUID = GUID::from_u128(0x6D5140C1_7436_11CE_8034_00AA006009FA);
// IID_IApplicationViewCollection = {1841C6D7-4F9D-42C0-AF41-8747538F10E5}
const IID_IAPPLICATION_VIEW_COLLECTION: GUID =
    GUID::from_u128(0x1841C6D7_4F9D_42C0_AF41_8747538F10E5);
// SID_VirtualDesktopPinnedApps = {B5A399E7-1C87-46B8-88E9-FC5747B171BD}
const SID_VIRTUAL_DESKTOP_PINNED_APPS: GUID =
    GUID::from_u128(0xB5A399E7_1C87_46B8_88E9_FC5747B171BD);
// IID_IVirtualDesktopPinnedApps = {4CE81583-1E4C-4632-A621-07A53543148F}
const IID_IVIRTUAL_DESKTOP_PINNED_APPS: GUID =
    GUID::from_u128(0x4CE81583_1E4C_4632_A621_07A53543148F);

#[repr(C)]
struct ComObject {
    vtable: *const *const c_void,
}

#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    let vtbl = (*(obj as *const ComObject)).vtable;
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtbl.add(2));
    let _ = release(obj);
}

unsafe fn query_service(
    sp: *mut c_void,
    service: &GUID,
    iid: &GUID,
) -> Option<*mut c_void> {
    let vtbl = (*(sp as *const ComObject)).vtable;
    let qs: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT = std::mem::transmute(*vtbl.add(3));
    let mut out: *mut c_void = std::ptr::null_mut();
    let hr = qs(sp, service, iid, &mut out);
    if hr.is_ok() && !out.is_null() {
        Some(out)
    } else {
        None
    }
}

unsafe fn get_view_for_hwnd(views: *mut c_void, hwnd: HWND) -> Option<*mut c_void> {
    let vtbl = (*(views as *const ComObject)).vtable;
    // IUnknown(0,1,2), GetViews(3), GetViewsByZOrder(4), GetViewsByAppUserModelId(5), GetViewForHwnd(6)
    let f: unsafe extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT =
        std::mem::transmute(*vtbl.add(6));
    let mut view: *mut c_void = std::ptr::null_mut();
    let hr = f(views, hwnd, &mut view);
    if hr.is_ok() && !view.is_null() {
        Some(view)
    } else {
        None
    }
}

unsafe fn is_view_pinned(pins: *mut c_void, view: *mut c_void) -> Option<bool> {
    let vtbl = (*(pins as *const ComObject)).vtable;
    // IUnknown(0,1,2), IsAppIdPinned(3), PinAppId(4), UnpinAppId(5), IsViewPinned(6)
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut BOOL) -> HRESULT =
        std::mem::transmute(*vtbl.add(6));
    let mut pinned = BOOL(0);
    let hr = f(pins, view, &mut pinned);
    if hr.is_ok() {
        Some(pinned.as_bool())
    } else {
        None
    }
}

unsafe fn set_view_pin_state(pins: *mut c_void, view: *mut c_void, pin: bool) -> bool {
    let vtbl = (*(pins as *const ComObject)).vtable;
    // PinView(7), UnpinView(8)
    let slot = if pin { 7 } else { 8 };
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
        std::mem::transmute(*vtbl.add(slot));
    f(pins, view).is_ok()
}

/// 在后台 STA 线程上执行单次视图级虚拟桌面固定/取消固定。返回 `Ok(pinned_now)` 或 `Err(())`。
fn apply_view_pin_once_on_com_thread(hwnd: HWND, want_pin: bool) -> Result<bool, ()> {
    if hwnd.0.is_null() || !is_supported_virtual_desktop_build() {
        return Err(());
    }
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return Err(());
        }
        let shell_unk: windows::core::IUnknown =
            CoCreateInstance(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_ALL).map_err(|_| ())?;
        let mut sp: *mut c_void = std::ptr::null_mut();
        let hr = windows::core::Interface::query(&shell_unk, &IID_ISERVICE_PROVIDER, &mut sp);
        if hr.is_err() || sp.is_null() {
            return Err(());
        }

        let views = query_service(
            sp,
            &IID_IAPPLICATION_VIEW_COLLECTION,
            &IID_IAPPLICATION_VIEW_COLLECTION,
        );
        let pins = query_service(
            sp,
            &SID_VIRTUAL_DESKTOP_PINNED_APPS,
            &IID_IVIRTUAL_DESKTOP_PINNED_APPS,
        );
        com_release(sp);

        let (Some(views), Some(pins)) = (views, pins) else {
            if let Some(v) = views {
                com_release(v);
            }
            if let Some(p) = pins {
                com_release(p);
            }
            return Err(());
        };

        let result = (|| -> Result<bool, ()> {
            let view = get_view_for_hwnd(views, hwnd).ok_or(())?;
            let current = is_view_pinned(pins, view);
            let res = match current {
                Some(already) if already == want_pin => Ok(already),
                Some(_) => {
                    if set_view_pin_state(pins, view, want_pin) {
                        Ok(is_view_pinned(pins, view).unwrap_or(want_pin))
                    } else {
                        Err(())
                    }
                }
                None => Err(()),
            };
            com_release(view);
            res
        })();

        com_release(pins);
        com_release(views);
        result
    }
}

enum ShellComTask {
    DeleteTaskbarTab {
        hwnd_raw: isize,
    },
    PinView {
        hwnd_raw: isize,
        want_pin: bool,
        reply: mpsc::Sender<Result<bool, ()>>,
    },
}

fn shell_com_sender() -> Option<&'static mpsc::Sender<ShellComTask>> {
    static WORKER: OnceLock<Option<mpsc::Sender<ShellComTask>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<ShellComTask>();
            let spawned = std::thread::Builder::new()
                .name("pawkit-shell-com".into())
                .spawn(move || unsafe {
                    let _com_guard = ComStaGuard::init();
                    while let Ok(task) = rx.recv() {
                        match task {
                            ShellComTask::DeleteTaskbarTab { hwnd_raw } => {
                                let hwnd = HWND(hwnd_raw as *mut _);
                                if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
                                    if let Ok(list) = CoCreateInstance::<_, ITaskbarList>(
                                        &TaskbarList,
                                        None,
                                        CLSCTX_ALL,
                                    ) {
                                        if list.HrInit().is_ok() {
                                            let _ = list.DeleteTab(hwnd);
                                        }
                                    }
                                }
                            }
                            ShellComTask::PinView {
                                hwnd_raw,
                                want_pin,
                                reply,
                            } => {
                                let hwnd = HWND(hwnd_raw as *mut _);
                                let res = apply_view_pin_once_on_com_thread(hwnd, want_pin);
                                let _ = reply.send(res);
                            }
                        }
                    }
                });
            spawned.ok().map(|_| tx)
        })
        .as_ref()
}

/// 异步在后台 STA 线程调用 `ITaskbarList::DeleteTab`，避免主 UI 线程进入 COM 模态消息泵。
pub(super) fn schedule_remove_from_taskbar(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    if let Some(tx) = shell_com_sender() {
        let _ = tx.send(ShellComTask::DeleteTaskbarTab {
            hwnd_raw: hwnd.0 as isize,
        });
    }
}

fn dispatch_pin_view(hwnd: HWND, want_pin: bool) -> Option<mpsc::Receiver<Result<bool, ()>>> {
    let tx = shell_com_sender()?;
    let (reply, rx) = mpsc::channel();
    tx.send(ShellComTask::PinView {
        hwnd_raw: hwnd.0 as isize,
        want_pin,
        reply,
    })
    .ok()?;
    Some(rx)
}

/// 每个常驻叠加窗独立持有的视图级虚拟桌面固定器（异步后台 COM + 指数退避 + Explorer 重启恢复）。
pub(super) struct VirtualDesktopPin {
    applied_enabled: Option<bool>,
    attempted_enabled: Option<bool>,
    seen_taskbar_gen: u64,
    next_check: Instant,
    fail_backoff_secs: u64,
    in_flight: Option<(bool, mpsc::Receiver<Result<bool, ()>>)>,
}

impl Default for VirtualDesktopPin {
    fn default() -> Self {
        Self {
            applied_enabled: None,
            attempted_enabled: None,
            seen_taskbar_gen: TASKBAR_GEN.load(Ordering::Relaxed),
            next_check: Instant::now(),
            fail_backoff_secs: 2,
            in_flight: None,
        }
    }
}

impl VirtualDesktopPin {
    pub fn reset(&mut self) {
        self.applied_enabled = None;
        self.attempted_enabled = None;
        self.fail_backoff_secs = 2;
        self.next_check = Instant::now();
        self.in_flight = None;
    }

    fn apply_outcome(&mut self, now: Instant, req_enabled: bool, outcome: Result<bool, ()>) {
        match outcome {
            Ok(is_pinned) => {
                self.applied_enabled = Some(req_enabled);
                self.fail_backoff_secs = 2;
                let interval = if is_pinned == req_enabled { 60 } else { 2 };
                self.next_check = now + Duration::from_secs(interval);
            }
            Err(()) => {
                self.next_check = now + Duration::from_secs(self.fail_backoff_secs);
                self.fail_backoff_secs = (self.fail_backoff_secs * 2).min(60);
            }
        }
    }

    pub fn sync(&mut self, hwnd: HWND, enabled: bool) {
        self.sync_with(
            Instant::now(),
            TASKBAR_GEN.load(Ordering::Relaxed),
            hwnd,
            enabled,
            dispatch_pin_view,
        );
    }

    fn sync_with<F>(&mut self, now: Instant, gen: u64, hwnd: HWND, enabled: bool, dispatch: F)
    where
        F: FnOnce(HWND, bool) -> Option<mpsc::Receiver<Result<bool, ()>>>,
    {
        if let Some((req_enabled, rx)) = &self.in_flight {
            match rx.try_recv() {
                Ok(outcome) => {
                    let req = *req_enabled;
                    self.in_flight = None;
                    self.apply_outcome(now, req, outcome);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let req = *req_enabled;
                    self.in_flight = None;
                    self.apply_outcome(now, req, Err(()));
                }
            }
        }

        if gen != self.seen_taskbar_gen {
            self.seen_taskbar_gen = gen;
            self.applied_enabled = None;
            self.attempted_enabled = None;
            self.fail_backoff_secs = 2;
            self.next_check = now;
        }

        // 用 attempted_enabled（而非仅成功的 applied_enabled）判断设置是否切换：
        // 避免接口在无 Shell View 的 WS_EX_TOOLWINDOW 上持续返回 Err 时绕过指数退避、每帧重入 COM。
        let want_changed = self.attempted_enabled != Some(enabled);
        if !want_changed && now < self.next_check {
            return;
        }

        // 未启用且此前也从未固定过时，完全不调用 Shell COM
        if !enabled && self.applied_enabled.is_none() {
            self.applied_enabled = Some(false);
            self.attempted_enabled = Some(false);
            self.next_check = now + Duration::from_secs(60);
            return;
        }

        self.attempted_enabled = Some(enabled);
        match dispatch(hwnd, enabled) {
            Some(rx) => match rx.try_recv() {
                Ok(outcome) => self.apply_outcome(now, enabled, outcome),
                Err(mpsc::TryRecvError::Empty) => {
                    self.in_flight = Some((enabled, rx));
                }
                Err(mpsc::TryRecvError::Disconnected) => self.apply_outcome(now, enabled, Err(())),
            },
            None => self.apply_outcome(now, enabled, Err(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn immediate_dispatch(
        outcome: Result<bool, ()>,
        calls: &mut usize,
    ) -> impl FnMut(HWND, bool) -> Option<mpsc::Receiver<Result<bool, ()>>> + '_ {
        move |_hwnd, _enabled| {
            *calls += 1;
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(outcome);
            Some(rx)
        }
    }

    #[test]
    fn backoff_honors_failure_intervals_and_resets_on_toggle_or_taskbar_restart() {
        let mut pin = VirtualDesktopPin::default();
        let t0 = Instant::now();
        pin.next_check = t0;
        let gen0 = pin.seen_taskbar_gen;
        let mut calls = 0usize;

        // First attempt fails -> backoff becomes 2s, next_check = t0 + 2s.
        pin.sync_with(t0, gen0, HWND::default(), true, immediate_dispatch(Err(()), &mut calls));
        assert_eq!(calls, 1);

        // Rapid subsequent frames before 2s MUST NOT re-invoke COM.
        for ms in [16u64, 50, 500, 1999] {
            pin.sync_with(
                t0 + Duration::from_millis(ms),
                gen0,
                HWND::default(),
                true,
                immediate_dispatch(Err(()), &mut calls),
            );
        }
        assert_eq!(calls, 1, "failed pin must honor 2s backoff instead of retrying every frame");

        // At t0 + 2s: second attempt fails -> backoff doubles to 4s (next_check = t0 + 6s).
        let t1 = t0 + Duration::from_secs(2);
        pin.sync_with(t1, gen0, HWND::default(), true, immediate_dispatch(Err(()), &mut calls));
        assert_eq!(calls, 2);

        pin.sync_with(
            t1 + Duration::from_secs(3),
            gen0,
            HWND::default(),
            true,
            immediate_dispatch(Err(()), &mut calls),
        );
        assert_eq!(calls, 2, "second failure must wait full 4s backoff");

        // Explorer restart (gen bump) bypasses backoff immediately.
        let t2 = t1 + Duration::from_secs(3);
        pin.sync_with(
            t2,
            gen0 + 1,
            HWND::default(),
            true,
            immediate_dispatch(Ok(true), &mut calls),
        );
        assert_eq!(calls, 3, "TaskbarCreated must immediately retry");
        assert_eq!(pin.applied_enabled, Some(true));

        // User toggling off bypasses the 60s steady-state interval immediately.
        pin.sync_with(
            t2 + Duration::from_millis(100),
            gen0 + 1,
            HWND::default(),
            false,
            immediate_dispatch(Ok(false), &mut calls),
        );
        assert_eq!(calls, 4, "toggling pin setting must apply immediately");
        assert_eq!(pin.applied_enabled, Some(false));
    }

    #[test]
    fn shell_com_helpers_never_swallow_posted_wm_syscommand_on_ui_sta_thread() {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, IsIconic, PeekMessageW,
            PostMessageW, ShowWindow, TranslateMessage, MSG, PM_REMOVE, SC_RESTORE, SW_MINIMIZE,
            WINDOW_EX_STYLE, WM_SYSCOMMAND, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        unsafe {
            let _sta = ComStaGuard::init();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("STATIC"),
                windows::core::w!("PawkitSysCmdPreservationTest"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                -3200,
                -3200,
                160,
                100,
                None,
                None,
                None,
                None,
            )
            .expect("create minimized test window");

            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            assert!(IsIconic(hwnd).as_bool(), "precondition: window starts minimized");

            // Simulate Windows taskbar clicking a minimized window: Explorer posts WM_SYSCOMMAND(SC_RESTORE).
            PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0))
                .expect("post SC_RESTORE");

            // Run both Shell COM helpers on the UI STA thread while SC_RESTORE is queued.
            let mut pin = VirtualDesktopPin::default();
            pin.sync(hwnd, true);
            schedule_remove_from_taskbar(hwnd);

            // Wait briefly for the background worker to exercise COM off-thread, then pump our UI queue.
            std::thread::sleep(Duration::from_millis(50));

            let mut saw_syscommand = false;
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_SYSCOMMAND && (msg.wParam.0 & 0xFFF0) == SC_RESTORE as usize {
                    saw_syscommand = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            assert!(
                saw_syscommand,
                "UI thread message queue must still receive posted WM_SYSCOMMAND(SC_RESTORE)"
            );
            assert!(
                !IsIconic(hwnd).as_bool(),
                "dispatching posted WM_SYSCOMMAND(SC_RESTORE) must restore the minimized window"
            );

            let _ = DestroyWindow(hwnd);
        }
    }
}
