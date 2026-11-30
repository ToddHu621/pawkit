//! 系统托盘、单实例互斥锁与跨进程唤醒（独立互斥名 `Local\Peeko.SingleInstance` 与开机启动键 `Peeko`）。

#[cfg(not(windows))]
use std::sync::mpsc::{channel, Receiver, Sender};
#[cfg(not(windows))]
use std::sync::{Arc, Mutex};
#[cfg(not(windows))]
use std::thread::JoinHandle;
#[cfg(not(windows))]
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayState {
    pub pet_name: String,
    pub compact_mode: bool,
    pub edge_docked: bool,
    pub focusing: bool,
    pub hidden: bool,
    pub autostart: bool,
    pub paw_panel_open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Quit,
    OpenSettings,
    OpenAbout,
    WakeShow,
    TogglePawPanel,
    ToggleCompactMode,
    ToggleEdgeDock,
    ToggleFocus,
    RecordDrink,
    TriggerStroll,
    TriggerStretch,
    TriggerWave,
    GenerateShareCard,
    ResetPosition,
    ToggleHidden,
    ToggleAutostart,
}

#[cfg(windows)]
mod win_impl {
    use super::{TrayEvent, TrayState};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
        POINT, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ,
        REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
        NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_TRAY: u32 = WM_APP + 9;
    const WM_WAKE_SETTINGS: u32 = WM_APP + 4;
    const WM_WAKE_SHOW: u32 = WM_APP + 5;
    const WM_GRACEFUL_QUIT: u32 = WM_APP + 6;
    const TRAY_UID: u32 = 1;
    const TIMER_MENU: usize = 12;

    const CMD_OPEN_SETTINGS: u32 = 101;
    const CMD_TOGGLE_COMPACT: u32 = 102;
    const CMD_TOGGLE_FOCUS: u32 = 103;
    const CMD_DRINK_WATER: u32 = 104;
    const CMD_STROLL: u32 = 105;
    const CMD_STRETCH: u32 = 106;
    const CMD_RESET_POS: u32 = 107;
    const CMD_TOGGLE_HIDDEN: u32 = 108;
    const CMD_AUTOSTART: u32 = 109;
    const CMD_ABOUT: u32 = 110;
    const CMD_SHARE_CARD: u32 = 111;
    const CMD_TOGGLE_EDGE_DOCK: u32 = 112;
    const CMD_WAVE: u32 = 113;
    const CMD_TOGGLE_PAW_PANEL: u32 = 114;
    const CMD_EXIT: u32 = 199;

    const TRAY_CLASS: PCWSTR = w!("PawkitTray");
    const LEGACY_TRAY_CLASS: PCWSTR = w!("PeekoTray");
    const MUTEX_NAME: PCWSTR = w!("Local\\Peeko.SingleInstance");
    const STARTUP_NOTICE_MUTEX: PCWSTR = w!("Local\\Peeko.StartupNotice");
    const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const RUN_VALUE: PCWSTR = w!("Peeko");

    struct Ctx {
        tx: Sender<TrayEvent>,
        wake: Box<dyn Fn() + Send>,
        state: Arc<Mutex<TrayState>>,
        taskbar_msg: u32,
        hicon: HICON,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn fill_buf(dst: &mut [u16], s: &str) {
        let src = wide(s);
        let n = (dst.len() - 1).min(src.len());
        dst[..n].copy_from_slice(&src[..n]);
        dst[n] = 0;
    }

    fn load_resource_icon() -> Option<HICON> {
        unsafe {
            let module = GetModuleHandleW(None).ok()?;
            let cx = GetSystemMetrics(SM_CXSMICON);
            let handle = LoadImageW(
                module,
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                cx,
                cx,
                LR_DEFAULTCOLOR,
            )
            .ok()?;
            (!handle.is_invalid()).then_some(HICON(handle.0))
        }
    }

    fn load_embedded_icon() -> Option<HICON> {
        let ico: &[u8] = include_bytes!("../../../../resources/pawkit.ico");
        if ico.len() < 6 {
            return None;
        }
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        let mut best: Option<(i32, u32, u32)> = None;
        for i in 0..count {
            let at = 6 + i * 16;
            if at + 16 > ico.len() {
                break;
            }
            let entry = &ico[at..at + 16];
            let w = if entry[0] == 0 { 256 } else { entry[0] as i32 };
            let bytes = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
            let off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
            if off as usize + bytes as usize > ico.len() {
                continue;
            }
            let score = (w - 32).abs();
            if best.is_none_or(|(s, _, _)| score < s) {
                best = Some((score, bytes, off));
            }
        }
        let (_, bytes, off) = best?;
        let data = &ico[off as usize..(off + bytes) as usize];
        unsafe { CreateIconFromResourceEx(data, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR).ok() }
    }

    fn load_icon() -> Option<HICON> {
        load_resource_icon().or_else(load_embedded_icon)
    }

    fn format_tip(pet_name: &str) -> String {
        let pet = if pet_name.trim().is_empty() {
            "萌宠"
        } else {
            pet_name.trim()
        };
        format!("小兜 · Pawkit · 正在陪班：{pet}")
    }

    fn add_icon(hwnd: HWND, hicon: HICON, pet_name: &str) -> bool {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: hicon,
            ..Default::default()
        };
        fill_buf(&mut nid.szTip, &format_tip(pet_name));
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                return Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool();
            }
            true
        }
    }

    fn update_tip(hwnd: HWND, pet_name: &str) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        fill_buf(&mut nid.szTip, &format_tip(pet_name));
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn remove_icon(hwnd: HWND) {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn build_popup_menu(state: &TrayState) -> windows::core::Result<HMENU> {
        unsafe {
            let root = CreatePopupMenu()?;
            let populate = || -> windows::core::Result<()> {
                let append = |menu, id: u32, title: &str, checked| {
                    let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                    let title = wide(title);
                    AppendMenuW(menu, flags, id as usize, PCWSTR(title.as_ptr()))
                };
                let panel = if state.paw_panel_open { "收起百宝袋" } else { "打开百宝袋" };
                let visibility = if state.hidden { "显示桌宠" } else { "隐藏桌宠" };
                append(root, CMD_TOGGLE_PAW_PANEL, panel, false)?;
                append(root, CMD_OPEN_SETTINGS, "设置…", false)?;
                append(root, CMD_TOGGLE_HIDDEN, visibility, false)?;
                append(root, CMD_RESET_POS, "重置桌宠位置", false)?;
                AppendMenuW(root, MF_SEPARATOR, 0, PCWSTR::null())?;

                append(root, CMD_AUTOSTART, "开机启动", state.autostart)?;
                append(root, CMD_ABOUT, "关于小兜", false)?;

                AppendMenuW(root, MF_SEPARATOR, 0, PCWSTR::null())?;
                append(root, CMD_EXIT, "退出", false)
            };
            if let Err(error) = populate() {
                let _ = DestroyMenu(root);
                return Err(error);
            }
            Ok(root)
        }
    }

    #[test]
    fn tray_menu_is_flat_with_expected_items_and_labels() {
        let state = TrayState::default();
        let root = build_popup_menu(&state).unwrap();
        unsafe {
            let read_text = |menu, index| -> String {
                let mut buf = [0u16; 64];
                let len = GetMenuStringW(menu, index as u32, Some(&mut buf), MF_BYPOSITION) as usize;
                String::from_utf16_lossy(&buf[..len])
            };
            let entry_count = GetMenuItemCount(root);
            let mut root_commands = Vec::new();
            let mut labels = Vec::new();
            for index in 0..entry_count {
                assert!(
                    GetSubMenu(root, index).is_invalid(),
                    "托盘菜单应为平铺一级项，不再包含子菜单"
                );
                let id = GetMenuItemID(root, index);
                if id != 0 && id != u32::MAX {
                    root_commands.push(id);
                    labels.push(read_text(root, index));
                }
            }
            let _ = DestroyMenu(root);

            assert_eq!(entry_count, 9);
            assert_eq!(
                root_commands,
                [
                    CMD_TOGGLE_PAW_PANEL,
                    CMD_OPEN_SETTINGS,
                    CMD_TOGGLE_HIDDEN,
                    CMD_RESET_POS,
                    CMD_AUTOSTART,
                    CMD_ABOUT,
                    CMD_EXIT
                ]
            );
            assert_eq!(
                labels,
                [
                    "打开百宝袋",
                    "设置…",
                    "隐藏桌宠",
                    "重置桌宠位置",
                    "开机启动",
                    "关于小兜",
                    "退出"
                ]
            );
        }

        let open_state = TrayState {
            paw_panel_open: true,
            hidden: true,
            ..Default::default()
        };
        let open_root = build_popup_menu(&open_state).unwrap();
        unsafe {
            let mut buf = [0u16; 64];
            let len = GetMenuStringW(open_root, 0, Some(&mut buf), MF_BYPOSITION) as usize;
            let first = String::from_utf16_lossy(&buf[..len]);
            let len2 = GetMenuStringW(open_root, 2, Some(&mut buf), MF_BYPOSITION) as usize;
            let third = String::from_utf16_lossy(&buf[..len2]);
            let _ = DestroyMenu(open_root);
            assert_eq!(first, "收起百宝袋");
            assert_eq!(third, "显示桌宠");
        }
    }

    #[test]
    fn startup_guard_blocks_other_launches_until_dropped() {
        let name = wide(&format!("Local\\Peeko.Test.Startup.{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        let first = create_instance_guard(name).unwrap().unwrap();
        assert!(create_instance_guard(name).unwrap().is_none());
        drop(first);
        assert!(create_instance_guard(name).unwrap().is_some());
    }

    #[test]
    fn extract_run_command_exe_path_handles_quoted_and_unquoted_values() {
        assert_eq!(
            extract_run_command_exe_path(r#""C:\Program Files\Pawkit\pawkit.exe""#),
            Some(r"C:\Program Files\Pawkit\pawkit.exe")
        );
        assert_eq!(
            extract_run_command_exe_path(r#""C:\Program Files\Pawkit\pawkit.exe" --settings"#),
            Some(r"C:\Program Files\Pawkit\pawkit.exe")
        );
        assert_eq!(
            extract_run_command_exe_path(r"D:\Apps\Pawkit\pawkit.exe --settings"),
            Some(r"D:\Apps\Pawkit\pawkit.exe")
        );
        assert_eq!(
            extract_run_command_exe_path(r"D:\软件\小兜\pawkit.exe --settings"),
            Some(r"D:\软件\小兜\pawkit.exe")
        );
        assert_eq!(extract_run_command_exe_path("   \0"), None);
    }

    fn show_menu(hwnd: HWND, ctx: &Ctx) {
        let state = ctx.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Ok(menu) = build_popup_menu(&state) else {
            return;
        };
        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetTimer(hwnd, TIMER_MENU, 16, None);
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            )
            .0 as u32;
            let _ = KillTimer(hwnd, TIMER_MENU);
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            let ev = match cmd {
                CMD_OPEN_SETTINGS => Some(TrayEvent::OpenSettings),
                CMD_TOGGLE_PAW_PANEL => Some(TrayEvent::TogglePawPanel),
                CMD_TOGGLE_COMPACT => Some(TrayEvent::ToggleCompactMode),
                CMD_TOGGLE_EDGE_DOCK => Some(TrayEvent::ToggleEdgeDock),
                CMD_TOGGLE_FOCUS => Some(TrayEvent::ToggleFocus),
                CMD_DRINK_WATER => Some(TrayEvent::RecordDrink),
                CMD_STROLL => Some(TrayEvent::TriggerStroll),
                CMD_STRETCH => Some(TrayEvent::TriggerStretch),
                CMD_WAVE => Some(TrayEvent::TriggerWave),
                CMD_SHARE_CARD => Some(TrayEvent::GenerateShareCard),
                CMD_RESET_POS => Some(TrayEvent::ResetPosition),
                CMD_TOGGLE_HIDDEN => Some(TrayEvent::ToggleHidden),
                CMD_AUTOSTART => Some(TrayEvent::ToggleAutostart),
                CMD_ABOUT => Some(TrayEvent::OpenAbout),
                CMD_EXIT => Some(TrayEvent::Quit),
                _ => None,
            };
            if let Some(e) = ev {
                let _ = ctx.tx.send(e);
                (ctx.wake)();
            }
        }
    }

    unsafe extern "system" fn wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ctx;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let ctx = &*ptr;
        if msg == WM_TRAY {
            let mouse = (lp.0 as u32) & 0xffff;
            if mouse == WM_LBUTTONDBLCLK {
                let _ = ctx.tx.send(TrayEvent::OpenSettings);
                (ctx.wake)();
            } else if mouse == WM_LBUTTONUP {
                let _ = ctx.tx.send(TrayEvent::WakeShow);
                (ctx.wake)();
            } else if mouse == WM_RBUTTONUP {
                show_menu(hwnd, ctx);
            }
            return LRESULT(0);
        }
        if msg == WM_WAKE_SETTINGS {
            let _ = ctx.tx.send(TrayEvent::OpenSettings);
            (ctx.wake)();
            return LRESULT(1);
        }
        if msg == WM_WAKE_SHOW {
            let _ = ctx.tx.send(TrayEvent::WakeShow);
            (ctx.wake)();
            return LRESULT(1);
        }
        if msg == WM_GRACEFUL_QUIT {
            let _ = ctx.tx.send(TrayEvent::Quit);
            (ctx.wake)();
            return LRESULT(1);
        }
        const WM_SETTINGCHANGE: u32 = 0x001A;
        const WM_TIMECHANGE: u32 = 0x001E;
        if msg == WM_TIMECHANGE || msg == WM_SETTINGCHANGE {
            (ctx.wake)();
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        if ctx.taskbar_msg != 0 && msg == ctx.taskbar_msg {
            let pet_name = ctx
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pet_name
                .clone();
            let _ = add_icon(hwnd, ctx.hicon, &pet_name);
            return LRESULT(0);
        }
        match msg {
            WM_CLOSE => {
                remove_icon(hwnd);
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    pub struct Tray {
        hwnd: HWND,
        events: Receiver<TrayEvent>,
        state: Arc<Mutex<TrayState>>,
        _thread: JoinHandle<()>,
    }

    impl Tray {
        pub fn start(initial: TrayState, wake: impl Fn() + Send + 'static) -> Option<Self> {
            let init_pet_name = initial.pet_name.clone();
            let shared = Arc::new(Mutex::new(initial));
            let (event_tx, event_rx) = channel();
            let (ready_tx, ready_rx) = channel();
            let thread_state = shared.clone();

            let thread = std::thread::Builder::new()
                .name("pawkit-tray".into())
                .spawn(move || unsafe {
                    let Ok(module) = GetModuleHandleW(None) else {
                        let _ = ready_tx.send(Err("GetModuleHandleW 失败"));
                        return;
                    };
                    let hinst = HINSTANCE(module.0);
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(wndproc),
                        hInstance: hinst,
                        lpszClassName: TRAY_CLASS,
                        ..Default::default()
                    };
                    let _ = RegisterClassW(&wc);
                    let hwnd = match CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        TRAY_CLASS,
                        w!("小兜托盘"),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        hinst,
                        None,
                    ) {
                        Ok(h) => h,
                        Err(_) => {
                            let _ = ready_tx.send(Err("创建托盘窗口失败"));
                            return;
                        }
                    };
                    let Some(hicon) = load_icon() else {
                        let _ = DestroyWindow(hwnd);
                        let _ = ready_tx.send(Err("加载小兜图标失败"));
                        return;
                    };
                    let ctx = Box::new(Ctx {
                        tx: event_tx,
                        wake: Box::new(wake),
                        state: thread_state,
                        taskbar_msg: RegisterWindowMessageW(w!("TaskbarCreated")),
                        hicon,
                    });
                    let ctx_ptr = Box::into_raw(ctx);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);
                    let _ = add_icon(hwnd, hicon, &init_pet_name);
                    let _ = ready_tx.send(Ok(hwnd.0 as isize));

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    remove_icon(hwnd);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let _ = DestroyIcon(hicon);
                    drop(Box::from_raw(ctx_ptr));
                })
                .ok()?;

            let hwnd_val = ready_rx.recv_timeout(Duration::from_secs(3)).ok()?.ok()?;
            Some(Self {
                hwnd: HWND(hwnd_val as *mut _),
                events: event_rx,
                state: shared,
                _thread: thread,
            })
        }

        pub fn sync(&self, state: TrayState) {
            let mut tip_changed: Option<String> = None;
            {
                let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if g.pet_name != state.pet_name {
                    tip_changed = Some(state.pet_name.clone());
                }
                if *g != state {
                    *g = state;
                }
            }
            if let Some(name) = tip_changed {
                update_tip(self.hwnd, &name);
            }
        }

        pub fn poll(&self) -> Vec<TrayEvent> {
            let mut out = Vec::new();
            while let Ok(ev) = self.events.try_recv() {
                out.push(ev);
            }
            out
        }

        #[allow(dead_code)]
        pub fn balloon_quiet(&self, title: &str, body: &str) {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                uFlags: NIF_INFO,
                dwInfoFlags: NIIF_INFO,
                ..Default::default()
            };
            nid.dwInfoFlags.0 |= 0x10; // NIIF_NOSOUND
            fill_buf(&mut nid.szInfoTitle, title);
            fill_buf(&mut nid.szInfo, body);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

    }

    impl Drop for Tray {
        fn drop(&mut self) {
            unsafe {
                remove_icon(self.hwnd);
                let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub struct InstanceGuard(HANDLE);

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn create_instance_guard(name: PCWSTR) -> windows::core::Result<Option<InstanceGuard>> {
        unsafe {
            let handle = CreateMutexW(None, false, name)?;
            let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let guard = InstanceGuard(handle);
            Ok((!already_exists).then_some(guard))
        }
    }

    fn find_existing_tray_window() -> Option<HWND> {
        unsafe {
            FindWindowW(TRAY_CLASS, None)
                .or_else(|_| FindWindowW(LEGACY_TRAY_CLASS, None))
                .ok()
                .filter(|h| !h.is_invalid())
        }
    }

    fn wake_existing_window(hwnd: HWND) {
        let want_settings = std::env::args().any(|a| a == "--settings");
        let msg = if want_settings {
            WM_WAKE_SETTINGS
        } else {
            WM_WAKE_SHOW
        };
        unsafe {
            let _ = PostMessageW(hwnd, msg, WPARAM(0), LPARAM(0));
        }
    }

    pub fn acquire_single_instance_or_wake() -> Option<InstanceGuard> {
        if let Some(existing) = find_existing_tray_window() {
            wake_existing_window(existing);
            return None;
        }
        let message = match create_instance_guard(MUTEX_NAME) {
            Ok(Some(guard)) => return Some(guard),
            Ok(None) => {
                if let Some(existing) = find_existing_tray_window() {
                    wake_existing_window(existing);
                    return None;
                }
                w!("小兜正在启动，请稍候。启动完成后可通过任务栏通知区域的猫爪图标打开小兜。")
            }
            Err(_) => w!("暂时无法确认小兜的运行状态，请在任务栏通知区域检查后再试。"),
        };
        // Repeated launches share one notice while the first instance is still starting up.
        let Ok(Some(_notice)) = create_instance_guard(STARTUP_NOTICE_MUTEX) else {
            return None;
        };
        unsafe {
            let _ = MessageBoxW(
                None,
                message,
                w!("小兜 · Pawkit"),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
            if let Some(existing) = find_existing_tray_window() {
                wake_existing_window(existing);
            }
        }
        None
    }

    fn extract_run_command_exe_path(raw: &str) -> Option<&str> {
        let s = raw.trim().trim_end_matches('\0').trim();
        if s.is_empty() {
            return None;
        }
        if let Some(rest) = s.strip_prefix('"') {
            let end = rest.find('"')?;
            let path = rest[..end].trim();
            return (!path.is_empty()).then_some(path);
        }
        if std::path::Path::new(s).is_file() {
            return Some(s);
        }
        if let Some(exe_end) = s.to_ascii_lowercase().find(".exe") {
            let end = exe_end + 4;
            if s.as_bytes()
                .get(end)
                .is_none_or(|b| b.is_ascii_whitespace())
            {
                let path = s[..end].trim();
                return (!path.is_empty()).then_some(path);
            }
        }
        Some(s)
    }

    fn open_run_key() -> Option<HKEY> {
        unsafe {
            let mut key = HKEY::default();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                None,
                &mut key,
                None,
            );
            (rc.0 == 0).then_some(key)
        }
    }

    pub fn autostart_enabled() -> bool {
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_QUERY_VALUE, &mut key).0 != 0 {
                return false;
            }
            let mut reg_type = REG_VALUE_TYPE(0);
            let mut size = 0u32;
            let rc = RegQueryValueExW(
                key,
                RUN_VALUE,
                None,
                Some(&mut reg_type),
                None,
                Some(&mut size),
            );
            if rc.0 != 0
                || size < 2
                || size > 65_536
                || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ)
            {
                let _ = RegCloseKey(key);
                return false;
            }
            let mut buf = vec![0u16; (size as usize).div_ceil(2)];
            let mut buf_bytes = (buf.len() * 2) as u32;
            let rc2 = RegQueryValueExW(
                key,
                RUN_VALUE,
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut buf_bytes),
            );
            let _ = RegCloseKey(key);
            if rc2.0 != 0 || buf_bytes < 2 {
                return false;
            }
            let wchar_len = ((buf_bytes as usize) / 2).min(buf.len());
            let end = buf[..wchar_len]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(wchar_len);
            let raw = String::from_utf16_lossy(&buf[..end]);
            let Some(exe_path) = extract_run_command_exe_path(&raw) else {
                return false;
            };
            std::path::Path::new(exe_path).is_file()
        }
    }

    pub fn set_autostart(on: bool) -> Result<(), String> {
        unsafe {
            if on {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let val = format!("\"{}\"", exe.display());
                let utf16 = wide(&val);
                let bytes =
                    std::slice::from_raw_parts(utf16.as_ptr() as *const u8, utf16.len() * 2);
                let key = open_run_key().ok_or_else(|| "无法打开注册表启动项".to_string())?;
                let rc = RegSetValueExW(key, RUN_VALUE, 0, REG_SZ, Some(bytes));
                let _ = RegCloseKey(key);
                if rc.0 != 0 {
                    return Err(format!("写入开机启动失败：{}", rc.0));
                }
            } else {
                let mut key = HKEY::default();
                if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key).0 == 0 {
                    let _ = RegDeleteValueW(key, RUN_VALUE);
                    let _ = RegCloseKey(key);
                }
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use win_impl::{acquire_single_instance_or_wake, autostart_enabled, set_autostart, Tray};

#[cfg(not(windows))]
pub struct Tray;
#[cfg(not(windows))]
impl Tray {
    pub fn start(_initial: TrayState, _wake: impl Fn() + Send + 'static) -> Option<Self> {
        None
    }
    pub fn sync(&self, _state: TrayState) {}
    pub fn poll(&self) -> Vec<TrayEvent> {
        let (_tx, _rx): (Sender<TrayEvent>, Receiver<TrayEvent>) = channel();
        let _ = (Arc::new(Mutex::new(0)), Duration::from_secs(0));
        let _: Option<JoinHandle<()>> = None;
        Vec::new()
    }
}
#[cfg(not(windows))]
pub fn acquire_single_instance_or_wake() -> Option<()> {
    Some(())
}
#[cfg(not(windows))]
pub fn autostart_enabled() -> bool {
    false
}
#[cfg(not(windows))]
pub fn set_autostart(_on: bool) -> Result<(), String> {
    Ok(())
}
