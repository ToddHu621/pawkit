use super::ime_hotkey::ImeHotkeyTracker;
use super::model::{
    ime_mode_from_status, is_chinese_lang_id, ImeMode, IMC_GETCONVERSIONMODE, IMC_GETOPENSTATUS,
};
use std::cell::Cell;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    OnceLock,
};
use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegCloseKey, HKEY};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, VK_CAPITAL, VK_NUMLOCK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, SendMessageTimeoutW,
    SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, SMTO_ABORTIFHUNG,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const WM_IME_CONTROL: u32 = 0x0283;
const IME_QUERY_TIMEOUT_MS: u32 = 35;

pub(super) static CAPS_ON: AtomicBool = AtomicBool::new(false);
static CAPS_DOWN: AtomicBool = AtomicBool::new(false);
pub(super) static NUM_ON: AtomicBool = AtomicBool::new(false);
static NUM_DOWN: AtomicBool = AtomicBool::new(false);
pub(super) static CAPS_WATCHING: AtomicBool = AtomicBool::new(false);
pub(super) static IME_WATCHING: AtomicBool = AtomicBool::new(false);
pub(super) static IME_HOTKEY_COUNTER: AtomicU64 = AtomicU64::new(0);
static WAKE_EVENT_RAW: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static IME_TRACKER: Cell<ImeHotkeyTracker> = const { Cell::new(ImeHotkeyTracker::new()) };
}

pub(super) struct WinEvent(HANDLE);

unsafe impl Send for WinEvent {}
unsafe impl Sync for WinEvent {}

impl WinEvent {
    pub(super) fn new(manual_reset: bool) -> Option<Self> {
        let handle = unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }.ok()?;
        Some(Self(handle))
    }

    pub(super) fn signal(&self) {
        unsafe {
            let _ = SetEvent(self.0);
        }
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0
    }

    pub(super) fn reset(&self) {
        unsafe {
            let _ = ResetEvent(self.0);
        }
    }

    pub(super) fn is_signaled(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for WinEvent {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub(super) struct RegKey(pub(super) HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub(super) struct ComApartment;

impl ComApartment {
    pub(super) fn open() -> Option<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(super) fn sync_caps_baseline() {
    unsafe {
        CAPS_ON.store(
            GetKeyState(i32::from(VK_CAPITAL.0)) & 1 != 0,
            Ordering::Relaxed,
        );
        CAPS_DOWN.store(
            GetAsyncKeyState(i32::from(VK_CAPITAL.0)) < 0,
            Ordering::Relaxed,
        );
        NUM_ON.store(
            GetKeyState(i32::from(VK_NUMLOCK.0)) & 1 != 0,
            Ordering::Relaxed,
        );
        NUM_DOWN.store(
            GetAsyncKeyState(i32::from(VK_NUMLOCK.0)) < 0,
            Ordering::Relaxed,
        );
    }
}

pub(super) fn reset_ime_tracker() {
    IME_TRACKER.with(|tracker| tracker.set(ImeHotkeyTracker::new()));
}

// 低级键盘钩子由已有 Win32 消息循环处理，同时观察 Caps Lock 与输入法切换快捷键。
// GetKeyState 只用来建立基线，无法单独观察发往其他进程的键盘消息。
pub(super) struct KeyboardHook(HHOOK);

impl KeyboardHook {
    pub(super) fn install(wake_event: HANDLE, watch_caps: bool, watch_ime: bool) -> Option<Self> {
        unsafe {
            if watch_caps {
                sync_caps_baseline();
            }
            if watch_ime {
                reset_ime_tracker();
            }
            WAKE_EVENT_RAW.store(wake_event.0 as usize, Ordering::Release);
            let module = HINSTANCE(GetModuleHandleW(None).ok()?.0);
            let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_event), module, 0) {
                Ok(hook) => hook,
                Err(_) => {
                    WAKE_EVENT_RAW.store(0, Ordering::Release);
                    return None;
                }
            };
            CAPS_WATCHING.store(watch_caps, Ordering::Release);
            IME_WATCHING.store(watch_ime, Ordering::Release);
            Some(Self(hook))
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        CAPS_WATCHING.store(false, Ordering::Release);
        IME_WATCHING.store(false, Ordering::Release);
        WAKE_EVENT_RAW.store(0, Ordering::Release);
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
    }
}

fn signal_worker_from_hook() {
    let raw = WAKE_EVENT_RAW.load(Ordering::Acquire);
    if raw != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(raw as *mut core::ffi::c_void));
        }
    }
}

unsafe extern "system" fn keyboard_event(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == 0 && data.0 != 0 {
        let event = unsafe { &*(data.0 as *const KBDLLHOOKSTRUCT) };
        let msg = message.0 as u32;
        let is_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        let is_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);

        if CAPS_WATCHING.load(Ordering::Acquire) {
            if event.vkCode == u32::from(VK_CAPITAL.0) {
                if is_down {
                    if !CAPS_DOWN.swap(true, Ordering::Relaxed) {
                        CAPS_ON.fetch_xor(true, Ordering::Relaxed);
                        signal_worker_from_hook();
                    }
                } else if is_up {
                    CAPS_DOWN.store(false, Ordering::Relaxed);
                }
            } else if event.vkCode == u32::from(VK_NUMLOCK.0) {
                if is_down {
                    if !NUM_DOWN.swap(true, Ordering::Relaxed) {
                        NUM_ON.fetch_xor(true, Ordering::Relaxed);
                        signal_worker_from_hook();
                    }
                } else if is_up {
                    NUM_DOWN.store(false, Ordering::Relaxed);
                }
            }
        }

        if (is_down || is_up) && IME_WATCHING.load(Ordering::Acquire) {
            let triggered = IME_TRACKER.with(|cell| {
                let mut tracker = cell.get();
                if is_down {
                    tracker.clear_stale_modifiers(event.vkCode, |vk| unsafe {
                        GetAsyncKeyState(vk as i32) < 0
                    });
                }
                let triggered = tracker.on_key(event.vkCode, is_down, event.time);
                cell.set(tracker);
                triggered
            });
            if triggered {
                IME_HOTKEY_COUNTER.fetch_add(1, Ordering::AcqRel);
                signal_worker_from_hook();
            }
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

type ImmGetDefaultImeWndFn = unsafe extern "system" fn(HWND) -> HWND;

fn imm_get_default_ime_wnd() -> Option<ImmGetDefaultImeWndFn> {
    static FN_PTR: OnceLock<Option<ImmGetDefaultImeWndFn>> = OnceLock::new();
    *FN_PTR.get_or_init(|| unsafe {
        let module = GetModuleHandleW(w!("imm32.dll"))
            .or_else(|_| LoadLibraryW(w!("imm32.dll")))
            .ok()?;
        let proc = GetProcAddress(module, s!("ImmGetDefaultIMEWnd"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            ImmGetDefaultImeWndFn,
        >(proc))
    })
}

pub(super) fn read_foreground_ime_mode() -> Option<ImeMode> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let tid = GetWindowThreadProcessId(hwnd, None);
        if tid == 0 {
            return None;
        }
        let hkl = GetKeyboardLayout(tid);
        if hkl.0.is_null() {
            return None;
        }
        let lang_id = ((hkl.0 as usize) & 0xFFFF) as u16;
        if !is_chinese_lang_id(lang_id) {
            return Some(ImeMode::English);
        }

        let get_ime_wnd = imm_get_default_ime_wnd()?;
        let ime_hwnd = get_ime_wnd(hwnd);
        if ime_hwnd.0.is_null() {
            return None;
        }

        let mut open_res = 0_usize;
        let open_ok = SendMessageTimeoutW(
            ime_hwnd,
            WM_IME_CONTROL,
            WPARAM(IMC_GETOPENSTATUS),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            IME_QUERY_TIMEOUT_MS,
            Some(&mut open_res),
        );
        if open_ok.0 == 0 {
            return None;
        }
        if open_res == 0 {
            return Some(ImeMode::English);
        }

        let mut conv_res = 0_usize;
        let conv_ok = SendMessageTimeoutW(
            ime_hwnd,
            WM_IME_CONTROL,
            WPARAM(IMC_GETCONVERSIONMODE),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            IME_QUERY_TIMEOUT_MS,
            Some(&mut conv_res),
        );
        if conv_ok.0 == 0 {
            return None;
        }
        Some(ime_mode_from_status(open_res, conv_res))
    }
}
