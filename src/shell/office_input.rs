use std::time::{Duration, Instant};

pub const NUM_ENTER: u8 = 0x0e;
const KEY_FLASH: Duration = Duration::from_millis(150);
const POINTER_HOLD: Duration = Duration::from_millis(420);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveKey {
    pub code: u8,
    pub pressed_at: Instant,
    pub held: bool,
}

#[derive(Default)]
pub struct OfficeFrame {
    pub keys: Vec<ActiveKey>,
    pub mouse_buttons: [bool; 3],
    pub mouse_motion: [f32; 2],
    pub wheel: i8,
    pub pointer_active: bool,
    /// Stays available after the brief motion, click, or scroll effect expires.
    pub mouse_activity_at: Option<Instant>,
    pub private_input: bool,
    pub idle_long_enough_to_nap: bool,
}

#[derive(Clone, Copy, Default)]
struct Press {
    held: bool,
    started: Option<Instant>,
}

impl Press {
    fn update(&mut self, down: bool, now: Instant) -> bool {
        if self.held == down {
            return false;
        }
        self.held = down;
        if down {
            self.started = Some(now);
        }
        true
    }

    fn visible(self, now: Instant) -> bool {
        self.held || self.started.is_some_and(|start| now.saturating_duration_since(start) < KEY_FLASH)
    }
}

struct InputState {
    keys: [Press; 256],
    buttons: [Press; 3],
    last_move: Option<(Instant, [f32; 2])>,
    last_wheel: Option<(Instant, i8)>,
    mouse_activity_at: Option<Instant>,
    private_input: bool,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            keys: [Press::default(); 256],
            buttons: [Press::default(); 3],
            last_move: None,
            last_wheel: None,
            mouse_activity_at: None,
            private_input: true,
        }
    }
}

impl InputState {
    fn set_private_input(&mut self, private: bool) -> bool {
        if self.private_input == private {
            return false;
        }
        self.private_input = private;
        if private {
            self.keys.fill(Press::default());
        }
        true
    }

    fn key(&mut self, code: u8, down: bool, now: Instant) -> bool {
        !self.private_input && self.keys[usize::from(code)].update(down, now)
    }

    fn move_mouse(&mut self, motion: [f32; 2], now: Instant) {
        self.last_move = Some((now, motion));
        self.mouse_activity_at = Some(now);
    }

    fn mouse_button(&mut self, index: usize, down: bool, now: Instant) -> bool {
        let changed = self.buttons[index].update(down, now);
        if changed && down {
            self.mouse_activity_at = Some(now);
        }
        changed
    }

    fn scroll_mouse(&mut self, direction: i8, now: Instant) -> bool {
        if direction == 0 {
            return false;
        }
        self.last_wheel = Some((now, direction));
        self.mouse_activity_at = Some(now);
        true
    }

    fn frame(&mut self, now: Instant) -> OfficeFrame {
        let keys = self.keys.iter_mut().enumerate().filter_map(|(code, press)| {
            if !press.visible(now) {
                *press = Press::default();
                return None;
            }
            press.started.map(|pressed_at| ActiveKey {
                code: code as u8,
                pressed_at,
                held: press.held,
            })
        }).collect();
        let pointer = self.last_move.and_then(|(at, motion)| {
            let age = now.saturating_duration_since(at);
            (age < POINTER_HOLD).then_some(motion.map(|axis| {
                axis * (1.0 - age.as_secs_f32() / POINTER_HOLD.as_secs_f32())
            }))
        });
        let wheel = self.last_wheel.filter(|(at, _)| now.saturating_duration_since(*at) < KEY_FLASH)
            .map_or(0, |(_, direction)| direction);
        let mouse_buttons = std::array::from_fn(|index| {
            let button = &mut self.buttons[index];
            let visible = button.visible(now);
            if !visible {
                *button = Press::default();
            }
            visible
        });
        if pointer.is_none() { self.last_move = None; }
        if wheel == 0 { self.last_wheel = None; }
        OfficeFrame {
            keys, mouse_buttons, wheel, mouse_motion: pointer.unwrap_or_default(),
            pointer_active: pointer.is_some() || wheel != 0 || mouse_buttons.contains(&true),
            mouse_activity_at: self.mouse_activity_at,
            private_input: self.private_input,
            idle_long_enough_to_nap: false,
        }
    }
}

fn physical_key(vk: u32, scan: u32, extended: bool) -> Option<u8> {
    // Match printed physical positions even when the active Windows layout remaps a letter.
    if !extended {
        let position = match scan {
            0x02..=0x0d => b"1234567890\xbd\xbb"[(scan - 0x02) as usize],
            0x10..=0x1b => b"QWERTYUIOP\xdb\xdd"[(scan - 0x10) as usize],
            0x1e..=0x29 => b"ASDFGHJKL\xba\xde\xc0"[(scan - 0x1e) as usize],
            0x2b..=0x35 => b"\xdcZXCVBNM\xbc\xbe\xbf"[(scan - 0x2b) as usize],
            _ => 0,
        };
        if position != 0 {
            return Some(position);
        }
    }
    let code = match (vk, scan, extended) {
        (0x10, 0x36, _) => 0xa1,
        (0x10, _, _) => 0xa0,
        (0x11, _, true) => 0xa3,
        (0x11, _, false) => 0xa2,
        (0x12, _, true) => 0xa5,
        (0x12, _, false) => 0xa4,
        (0x0d, _, true) => NUM_ENTER,
        (0x21..=0x28 | 0x2d | 0x2e | 0x0c, scan, false) => match scan {
            0x47 => 0x67,
            0x48 => 0x68,
            0x49 => 0x69,
            0x4b => 0x64,
            0x4c => 0x65,
            0x4d => 0x66,
            0x4f => 0x61,
            0x50 => 0x62,
            0x51 => 0x63,
            0x52 => 0x60,
            0x53 => 0x6e,
            _ => u8::try_from(vk).ok()?,
        },
        _ => u8::try_from(vk).ok()?,
    };
    (code != 0).then_some(code)
}

#[cfg(windows)]
pub(crate) use windows_input::OfficeInput;

#[cfg(not(windows))]
pub(crate) struct OfficeInput;

#[cfg(not(windows))]
impl OfficeInput {
    pub(crate) fn start(_: eframe::egui::Context) -> Option<Self> { None }
    pub(crate) fn frame(&self, _: Instant) -> OfficeFrame { OfficeFrame::default() }
}

#[cfg(windows)]
mod windows_input {
    use super::{physical_key, InputState, OfficeFrame};
    use eframe::egui::Context;
    use std::cell::RefCell;
    use std::sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    };
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::core::Interface;
    use windows::Win32::{
        Foundation::{HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation, IUIAutomation2, SetWinEventHook, UnhookWinEvent,
                HWINEVENTHOOK,
            },
            WindowsAndMessaging::*,
        },
    };

    const FOCUS_TIMEOUT: Duration = Duration::from_millis(400);
    const PRIVACY_POLL: Duration = Duration::from_millis(120);

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Focus {
        foreground: usize,
        control: usize,
        epoch: u32,
    }

    struct VerifiedFocus {
        focus: Focus,
        checked_at: Instant,
    }

    #[derive(Default)]
    struct Shared {
        running: AtomicBool,
        thread_id: AtomicU32,
        focus_epoch: AtomicU32,
        verified_focus: Mutex<Option<VerifiedFocus>>,
        input: Mutex<InputState>,
    }

    pub(crate) struct OfficeInput(Arc<Shared>);

    impl OfficeInput {
        pub(crate) fn start(ctx: Context) -> Option<Self> {
            let shared = Arc::new(Shared::default());
            shared.running.store(true, Ordering::Release);
            let events = Arc::clone(&shared);
            thread::Builder::new().name("pawkit-office-input".into())
                .spawn(move || run_input(events, ctx)).ok()?;
            Some(Self(shared))
        }

        pub(crate) fn frame(&self, now: Instant) -> OfficeFrame {
            let allowed = self.0.keys_allowed(now);
            self.0.input.lock().map_or_else(|_| OfficeFrame::default(), |mut input| {
                input.set_private_input(!allowed);
                input.frame(now)
            })
        }
    }

    impl Drop for OfficeInput {
        fn drop(&mut self) {
            self.0.running.store(false, Ordering::Release);
            let thread_id = self.0.thread_id.load(Ordering::Acquire);
            if thread_id != 0 {
                unsafe {
                    let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    impl Shared {
        fn focus(&self) -> Option<Focus> {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            unsafe {
                let foreground = GetForegroundWindow();
                GetGUIThreadInfo(0, &mut info).ok()?;
                if foreground.0.is_null() || info.hwndFocus.0.is_null() {
                    return None;
                }
                // Traditional Edit fields can signal password protection directly.
                if GetWindowLongW(info.hwndFocus, GWL_STYLE) & ES_PASSWORD as i32 != 0 {
                    let mut class = [0u16; 16];
                    let count = GetClassNameW(info.hwndFocus, &mut class);
                    if count == 4 && class[..4].iter().copied().eq("Edit".encode_utf16()) {
                        return None;
                    }
                }
                Some(Focus {
                    foreground: foreground.0 as usize,
                    control: info.hwndFocus.0 as usize,
                    epoch: self.focus_epoch.load(Ordering::Acquire),
                })
            }
        }

        fn keys_allowed(&self, now: Instant) -> bool {
            if !self.running.load(Ordering::Acquire) {
                return false;
            }
            self.focus().is_some_and(|focus| {
                self.verified_focus.lock().is_ok_and(|verified| {
                    verified.as_ref().is_some_and(|verified| {
                        verified.focus == focus && now.saturating_duration_since(verified.checked_at) < FOCUS_TIMEOUT
                    })
                })
            })
        }
    }

    struct HookState {
        shared: Arc<Shared>,
        cursor: Option<[i32; 2]>,
        repaint_timer: usize,
    }

    impl HookState {
        fn request_repaint(&mut self, changed: bool) {
            if changed && self.repaint_timer == 0 {
                self.repaint_timer = unsafe { SetTimer(HWND::default(), 0, 16, None) };
            }
        }
    }

    thread_local! {
        static HOOK_STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
    }

    fn with_hook_state(f: impl FnOnce(&mut HookState)) {
        HOOK_STATE.with(|slot| {
            if let Ok(mut slot) = slot.try_borrow_mut() {
                if let Some(state) = slot.as_mut() {
                    if state.shared.running.load(Ordering::Acquire) {
                        f(state);
                    }
                }
            }
        });
    }

    unsafe extern "system" fn on_keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
        if code >= 0 && data.0 != 0 {
            let down = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(message.0 as u32, WM_KEYUP | WM_SYSKEYUP);
            if down || up {
                let event = &*(data.0 as *const KBDLLHOOKSTRUCT);
                if let Some(key) = physical_key(event.vkCode, event.scanCode, event.flags.0 & 1 != 0) {
                    with_hook_state(|state| {
                        let now = Instant::now();
                        let allowed = state.shared.keys_allowed(now);
                        let changed = state.shared.input.lock().is_ok_and(|mut input| {
                            let privacy_changed = input.set_private_input(!allowed);
                            input.key(key, down, now) || privacy_changed
                        });
                        if key == 0x09 && down {
                            state.shared.focus_epoch.fetch_add(1, Ordering::AcqRel);
                        }
                        state.request_repaint(changed);
                    });
                }
            }
        }
        CallNextHookEx(HHOOK::default(), code, message, data)
    }

    unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
        if code >= 0 && data.0 != 0 {
            let event = &*(data.0 as *const MSLLHOOKSTRUCT);
            with_hook_state(|state| {
                let message = message.0 as u32;
                let now = Instant::now();
                if message == WM_LBUTTONDOWN {
                    state.shared.focus_epoch.fetch_add(1, Ordering::AcqRel);
                }
                let changed = if let Ok(mut input) = state.shared.input.lock() {
                    match message {
                        WM_MOUSEMOVE => {
                            let pos = [event.pt.x, event.pt.y];
                            let previous = state.cursor.replace(pos);
                            if previous == Some(pos) {
                                false
                            } else {
                                let delta = previous.map_or([0.0; 2], |previous| {
                                    std::array::from_fn(|axis| {
                                        (pos[axis].saturating_sub(previous[axis]) as f32 / 12.0).clamp(-1.0, 1.0)
                                    })
                                });
                                input.move_mouse(delta, now);
                                true
                            }
                        }
                        WM_LBUTTONDOWN | WM_LBUTTONUP => input.mouse_button(0, message == WM_LBUTTONDOWN, now),
                        WM_RBUTTONDOWN | WM_RBUTTONUP => input.mouse_button(1, message == WM_RBUTTONDOWN, now),
                        WM_MBUTTONDOWN | WM_MBUTTONUP => input.mouse_button(2, message == WM_MBUTTONDOWN, now),
                        WM_MOUSEWHEEL => input.scroll_mouse(((event.mouseData >> 16) as i16).signum() as i8, now),
                        _ => false,
                    }
                } else { false };
                state.request_repaint(changed);
            });
        }
        CallNextHookEx(HHOOK::default(), code, message, data)
    }

    unsafe extern "system" fn on_focus(
        _: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32,
    ) {
        with_hook_state(|state| {
            state.shared.focus_epoch.fetch_add(1, Ordering::AcqRel);
            let changed = state.shared.input.lock().is_ok_and(|mut input| input.set_private_input(true));
            state.request_repaint(changed);
        });
    }

    fn run_input(shared: Arc<Shared>, ctx: Context) {
        unsafe {
            // Create the message queue before publishing the thread ID to the shutdown path.
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, HWND::default(), 0, 0, PM_NOREMOVE);
            shared.thread_id.store(GetCurrentThreadId(), Ordering::Release);
            if shared.running.load(Ordering::Acquire) {
                run_hooks(&shared, &ctx, &mut message);
            }
            shared.running.store(false, Ordering::Release);
            shared.thread_id.store(0, Ordering::Release);
            ctx.request_repaint();
        }
    }

    unsafe fn run_hooks(shared: &Arc<Shared>, ctx: &Context, message: &mut MSG) {
        let Ok(module) = GetModuleHandleW(None) else { return; };
        let module = HINSTANCE(module.0);
        let Ok(keyboard) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_keyboard), module, 0) else {
            return;
        };
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0);
        let focus = SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS,
            HMODULE::default(), Some(on_focus), 0, 0, WINEVENT_OUTOFCONTEXT);
        if mouse.is_ok() {
            HOOK_STATE.with(|slot| *slot.borrow_mut() = Some(HookState {
                shared: Arc::clone(shared), cursor: None, repaint_timer: 0,
            }));
            if !focus.0.is_null() {
                let privacy = Arc::clone(shared);
                let ctx = ctx.clone();
                let _ = thread::Builder::new().name("pawkit-office-privacy".into())
                    .spawn(move || check_focus(privacy, ctx));
            }
            while shared.running.load(Ordering::Acquire) && GetMessageW(message, HWND::default(), 0, 0).0 > 0 {
                if message.message == WM_TIMER {
                    let mut repaint = false;
                    with_hook_state(|state| {
                        if state.repaint_timer != 0 && message.wParam.0 == state.repaint_timer {
                            let _ = KillTimer(HWND::default(), std::mem::take(&mut state.repaint_timer));
                            repaint = true;
                        }
                    });
                    if repaint {
                        ctx.request_repaint();
                    }
                } else {
                    DispatchMessageW(message);
                }
            }
            if let Some(state) = HOOK_STATE.with(|slot| slot.borrow_mut().take()) {
                if state.repaint_timer != 0 {
                    let _ = KillTimer(HWND::default(), state.repaint_timer);
                }
            }
        }
        if !focus.0.is_null() {
            let _ = UnhookWinEvent(focus);
        }
        if let Ok(mouse) = mouse {
            let _ = UnhookWindowsHookEx(mouse);
        }
        let _ = UnhookWindowsHookEx(keyboard);
    }

    fn check_focus(shared: Arc<Shared>, ctx: Context) {
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            // The automation worker reads only the password flag. A slow provider cannot
            // block the hooks, and an unavailable or stale answer never enables key feedback.
            if let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) {
                if let Ok(timeouts) = uia.cast::<IUIAutomation2>() {
                    let _ = timeouts.SetConnectionTimeout(100);
                    let _ = timeouts.SetTransactionTimeout(100);
                }
                let mut previous_allowed = false;
                while shared.running.load(Ordering::Acquire) {
                    let verified = shared.focus().and_then(|focus| {
                        let element = uia.GetFocusedElement().ok()?;
                        let safe = element.CurrentHasKeyboardFocus().ok()?.as_bool()
                            && !element.CurrentIsPassword().ok()?.as_bool();
                        (safe && shared.focus() == Some(focus)).then_some(VerifiedFocus {
                            focus, checked_at: Instant::now(),
                        })
                    });
                    let allowed = verified.is_some();
                    if let Ok(mut slot) = shared.verified_focus.lock() {
                        *slot = verified;
                    }
                    if allowed != previous_allowed {
                        ctx.request_repaint();
                        previous_allowed = allowed;
                    }
                    thread::sleep(PRIVACY_POLL);
                }
            }
            CoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_input_maps_extended_keys_and_numpad_without_num_lock() {
        assert_eq!(physical_key(0x0d, 0x1c, false), Some(0x0d));
        assert_eq!(physical_key(0x0d, 0x1c, true), Some(NUM_ENTER));
        assert_eq!(physical_key(0x10, 0x36, false), Some(0xa1));
        assert_eq!(physical_key(0x11, 0x1d, true), Some(0xa3));
        assert_eq!(physical_key(0x24, 0x47, true), Some(0x24));
        assert_eq!(physical_key(0x24, 0x47, false), Some(0x67));
        assert_eq!(physical_key(0x2e, 0x53, false), Some(0x6e));
        assert_eq!(physical_key(u32::from(b'Q'), 0x1e, false), Some(b'A'));
    }

    #[test]
    fn office_input_flashes_a_quick_tap_then_clears_on_privacy() {
        let mut input = InputState::default();
        let start = Instant::now();
        assert!(!input.key(b'A', true, start));
        input.set_private_input(false);
        assert!(input.key(b'A', true, start));
        assert!(!input.key(b'A', true, start));
        assert!(input.key(b'A', false, start));
        assert_eq!(input.frame(start).keys[0].code, b'A');
        assert!(input.frame(start + KEY_FLASH).keys.is_empty());
        input.key(b'B', true, start);
        input.set_private_input(true);
        assert!(input.frame(start).keys.is_empty());
        input.set_private_input(false);
        assert!(input.frame(start).keys.is_empty());
    }

    #[test]
    fn office_input_click_scroll_and_motion_expire_independently() {
        let mut input = InputState::default();
        let start = Instant::now();
        input.move_mouse([1.0, -0.5], start);
        let scroll = start + Duration::from_millis(10);
        let click = start + Duration::from_millis(20);
        assert!(input.scroll_mouse(-1, scroll));
        assert!(input.mouse_button(1, true, click));
        let active = input.frame(click);
        assert_eq!(active.wheel, -1);
        assert_eq!(active.mouse_buttons, [false, true, false]);
        assert_eq!(active.mouse_activity_at, Some(click));

        let late = start + POINTER_HOLD;
        assert_eq!(input.frame(late).mouse_motion, [0.0; 2]);
        assert!(input.frame(late).pointer_active);
        assert!(input.mouse_button(1, false, late));
        let idle = input.frame(late);
        assert!(!idle.pointer_active);
        assert_eq!(idle.mouse_activity_at, Some(click));
        assert_eq!(input.frame(late + Duration::from_secs(60)).mouse_activity_at, Some(click));
    }
}
