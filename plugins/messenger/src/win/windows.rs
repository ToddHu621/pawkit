//! 五大通讯客户端主窗口类名/样式/尺寸判定规则、前台检测与安全置前辅助。

use super::verify::matches_client;
use super::wechat_tray::wechat_account_pid;
use crate::model::{MessengerClient, UnreadItem};
use std::time::Duration;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::*;

fn frame_style(class: &str, style: u32, extended: u32) -> bool {
    let frame = (WS_SYSMENU | WS_MINIMIZEBOX).0;
    let resizable = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX).0;
    (style & frame == frame
        || (class.starts_with("Qt") || class == "Chrome_WidgetWin_1")
            && style & resizable == resizable)
        && extended & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 == 0
}

pub(super) fn client_main_frame(
    client: MessengerClient,
    class: &str,
    style: u32,
    extended: u32,
) -> bool {
    if style & WS_CHILD.0 != 0 || extended & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
        return false;
    }
    match client {
        MessengerClient::WeChat => {
            (class == "WeChatMainWndForPC"
                || (class.starts_with("Qt") && class.ends_with("QWindowIcon")))
                && frame_style(class, style, extended)
        }
        MessengerClient::WeCom => class == "WeWorkWindow",
        MessengerClient::Feishu => {
            class == "Chrome_WidgetWin_1" && frame_style(class, style, extended)
        }
        MessengerClient::DingTalk => {
            (class == "StandardFrame_DingTalk"
                || (class.starts_with("Qt") && class.ends_with("QWindowIcon")))
                && frame_style(class, style, extended)
        }
        MessengerClient::Qq => {
            matches!(class, "Chrome_WidgetWin_1" | "TXGuiFoundation")
                && frame_style(class, style, extended)
        }
    }
}

pub(super) fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    if !hwnd.0.is_null() {
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
    }
    pid
}

pub(super) fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub(super) unsafe fn visible_main_frame(hwnd: HWND, client: MessengerClient) -> bool {
    if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
        return false;
    }
    client_main_frame(
        client,
        &class_name(hwnd),
        GetWindowLongW(hwnd, GWL_STYLE) as u32,
        GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
    )
}

pub(super) unsafe fn usable_main_frame(hwnd: HWND, client: MessengerClient) -> bool {
    if !visible_main_frame(hwnd, client) {
        return false;
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        (&mut cloaked as *mut u32).cast(),
        4,
    )
    .is_ok()
        && cloaked != 0
    {
        return false;
    }
    if IsIconic(hwnd).as_bool() {
        return true;
    }
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).is_ok()
        && r.right - r.left >= 300
        && r.bottom - r.top >= 300
        && !MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).0.is_null()
}

pub(super) const DINGTALK_FRAME: &str = "StandardFrame_DingTalk";
const FEISHU_TITLES: [&str; 3] = ["飞书", "Feishu", "Lark"];
const FEISHU_FRAME: &str = "Chrome_WidgetWin_1";

/// 最小化时按恢复尺寸（`GetWindowPlacement`）检查，排除任何状态下不足 300×300 的小弹窗。
unsafe fn window_sized(hwnd: HWND) -> bool {
    let mut rect = RECT::default();
    if IsIconic(hwnd).as_bool() {
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut placement).is_err() {
            return false;
        }
        rect = placement.rcNormalPosition;
    } else if GetWindowRect(hwnd, &mut rect).is_err() {
        return false;
    }
    rect.right - rect.left >= 300 && rect.bottom - rect.top >= 300
}

/// 钉钉 9.x 的 Qt 主窗口无系统标题栏，但具备完整窗口控制样式；同进程的隐藏 Qt 对话框带 `WS_CAPTION`。
pub(crate) fn dingtalk_frameless_main_style(style: u32) -> bool {
    let frame = (WS_POPUP | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
    style & (frame | WS_CAPTION.0) == frame
}

/// 优先选择可见 Qt 主窗口；全部隐藏（收进托盘）时仅优先无标题栏的主窗口样式，避免被隐藏对话框干扰。
unsafe fn has_preferred_dingtalk_qt(pid: u32, visible_only: bool) -> bool {
    struct Search {
        pid: u32,
        visible_only: bool,
        found: bool,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        let search = &mut *(data.0 as *mut Search);
        if window_pid(window) == search.pid && GetWindow(window, GW_OWNER).is_err() {
            let cls = class_name(window);
            let style = GetWindowLongW(window, GWL_STYLE) as u32;
            let ex = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            if cls.starts_with("Qt")
                && cls.ends_with("QWindowIcon")
                && (IsWindowVisible(window).as_bool()
                    || (!search.visible_only && dingtalk_frameless_main_style(style)))
                && client_main_frame(MessengerClient::DingTalk, &cls, style, ex)
                && window_sized(window)
            {
                search.found = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut search = Search {
        pid,
        visible_only,
        found: false,
    };
    let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
    search.found
}

/// 新版钉钉主窗口为 `StandardFrame_DingTalk` 且满足主窗口尺寸；同进程中的 Qt 窗口仅为对话框，不计作第二个主窗口。
unsafe fn has_dingtalk_frame(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        let search = &mut *(data.0 as *mut Search);
        if window_pid(window) == search.pid
            && class_name(window) == DINGTALK_FRAME
            && GetWindow(window, GW_OWNER).is_err()
            && client_main_frame(
                MessengerClient::DingTalk,
                DINGTALK_FRAME,
                GetWindowLongW(window, GWL_STYLE) as u32,
                GetWindowLongW(window, GWL_EXSTYLE) as u32,
            )
            && window_sized(window)
        {
            search.found = true;
            return false.into();
        }
        true.into()
    }
    let mut search = Search { pid, found: false };
    let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
    search.found
}

/// 钉钉 9.x 扫码前的竖版登录窗（固定尺寸无边框弹窗，实测宽高比约 600:798），登录成功后另建主窗口。
pub(super) unsafe fn dingtalk_login_window(window: HWND) -> bool {
    let cls = class_name(window);
    let style = GetWindowLongW(window, GWL_STYLE) as u32;
    let fixed_popup = (WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_MINIMIZEBOX).0;
    if !cls.starts_with("Qt")
        || !cls.ends_with("QWindowIcon")
        || GetWindowLongW(window, GWL_EXSTYLE) != 0
        || style & !(WS_VISIBLE | WS_MINIMIZE).0 != fixed_popup
    {
        return false;
    }
    let mut placement = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if GetWindowPlacement(window, &mut placement).is_err() {
        return false;
    }
    let rect = placement.rcNormalPosition;
    let (width, height) = (
        i64::from(rect.right - rect.left),
        i64::from(rect.bottom - rect.top),
    );
    width > 0 && (height * 600 - width * 798).abs() <= 1200
}

pub(super) fn feishu_title(title: &str) -> bool {
    FEISHU_TITLES
        .iter()
        .any(|name| name.eq_ignore_ascii_case(title.trim()))
}

pub(super) fn window_title(hwnd: HWND) -> String {
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..n])
}

unsafe fn feishu_frame(hwnd: HWND) -> bool {
    class_name(hwnd) == FEISHU_FRAME
        && GetWindow(hwnd, GW_OWNER).is_err()
        && client_main_frame(
            MessengerClient::Feishu,
            FEISHU_FRAME,
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        )
}

/// 同进程内唯一一个以应用名为标题且满足主窗口尺寸的飞书主窗口；不存在或存在多个时不猜。
unsafe fn feishu_main_frame(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        let search = &mut *(data.0 as *mut Search);
        if window_pid(window) == search.pid
            && feishu_frame(window)
            && feishu_title(&window_title(window))
            && window_sized(window)
        {
            search.found.push(window);
        }
        true.into()
    }
    let mut search = Search {
        pid,
        found: Vec::new(),
    };
    let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
    match search.found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// 飞书「在独立窗口打开」的会话/文档窗闪动时，归属到同进程的唯一主窗口，不跨账号。
pub(super) unsafe fn feishu_owner(hwnd: HWND) -> Option<HWND> {
    if !feishu_frame(hwnd) || feishu_title(&window_title(hwnd)) {
        return None;
    }
    feishu_main_frame(window_pid(hwnd))
}

/// 办公客户端闪动无法对应到唯一主窗口时写入诊断日志：仅记录类名、样式、尺寸、可见/最小化状态，绝不记录标题。
pub(crate) fn describe_process_windows(client: MessengerClient, pid: u32) -> String {
    unsafe {
        struct Search {
            pid: u32,
            windows: Vec<HWND>,
        }
        unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if window_pid(window) == search.pid && GetWindow(window, GW_OWNER).is_err() {
                search.windows.push(window);
            }
            true.into()
        }
        let mut search = Search {
            pid,
            windows: Vec::new(),
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        let total = search.windows.len();
        let mut lines = search
            .windows
            .iter()
            .take(12)
            .map(|&window| {
                let mut rect = RECT::default();
                let _ = GetWindowRect(window, &mut rect);
                format!(
                    "{:#x} {} 样式 {:#010x}/{:#x} {}×{}{}{}{}",
                    window.0 as usize,
                    class_name(window),
                    GetWindowLongW(window, GWL_STYLE) as u32,
                    GetWindowLongW(window, GWL_EXSTYLE) as u32,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    if IsWindowVisible(window).as_bool() {
                        ""
                    } else {
                        " 隐藏"
                    },
                    if IsIconic(window).as_bool() {
                        " 最小化"
                    } else {
                        ""
                    },
                    if office_main_window(window, client) {
                        " 主窗口"
                    } else {
                        ""
                    }
                )
            })
            .collect::<Vec<_>>();
        if total > 12 {
            lines.push(format!("另有 {} 个", total - 12));
        }
        format!("进程 {pid} 顶层窗口 {total} 个：{}", lines.join("；"))
    }
}

pub(crate) unsafe fn office_main_window(hwnd: HWND, client: MessengerClient) -> bool {
    if !IsWindow(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
        return false;
    }
    let cls = class_name(hwnd);
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if !client_main_frame(client, &cls, style, ex) {
        return false;
    }
    if client == MessengerClient::DingTalk && cls != DINGTALK_FRAME {
        let pid = window_pid(hwnd);
        if has_dingtalk_frame(pid)
            || (!IsWindowVisible(hwnd).as_bool()
                && has_preferred_dingtalk_qt(pid, dingtalk_frameless_main_style(style)))
        {
            return false;
        }
    }
    if client == MessengerClient::Feishu
        && !feishu_title(&window_title(hwnd))
        && feishu_main_frame(window_pid(hwnd)).is_some()
    {
        return false;
    }
    window_sized(hwnd)
}

pub(super) unsafe fn try_foreground_with_assist(target: HWND, restored_from_iconic: bool) -> bool {
    if SetForegroundWindow(target).as_bool() {
        return true;
    }
    if restored_from_iconic {
        // 刚从最小化异步恢复时给客户端线程极短的布局时间再尝试一次置前，绝不调用阻塞式 ShowWindow
        std::thread::sleep(Duration::from_millis(45));
        if SetForegroundWindow(target).as_bool() {
            return true;
        }
    }
    if IsHungAppWindow(target).as_bool() {
        return false;
    }
    let target_pid = window_pid(target);
    if target_pid != 0 {
        let _ = AllowSetForegroundWindow(target_pid);
    }
    let fg = GetForegroundWindow();
    if !fg.0.is_null() && !IsHungAppWindow(fg).as_bool() {
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = GetCurrentThreadId();
        if fg_tid != 0 && fg_tid != cur_tid {
            let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let ok = SetForegroundWindow(target).as_bool();
            let _ = BringWindowToTop(target);
            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
            if ok || GetForegroundWindow() == target {
                return true;
            }
        }
    }
    let _ = SetWindowPos(
        target,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
    );
    SetForegroundWindow(target).as_bool() || GetForegroundWindow() == target
}

pub(super) unsafe fn visible_main_window_of(
    pid: u32,
    client: MessengerClient,
    paths: &[String],
) -> Option<HWND> {
    struct Find<'a> {
        pid: u32,
        client: MessengerClient,
        paths: &'a [String],
        best: Option<(i64, HWND)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let find = &mut *(data.0 as *mut Find);
        if window_pid(hwnd) == find.pid
            && usable_main_frame(hwnd, find.client)
            && matches_client(hwnd, find.client, find.paths)
        {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let area = if IsIconic(hwnd).as_bool() {
                0
            } else {
                i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
            };
            if find.best.is_none_or(|(old, _)| area > old) {
                find.best = Some((area, hwnd));
            }
        }
        true.into()
    }
    let mut find = Find {
        pid,
        client,
        paths,
        best: None,
    };
    let _ = EnumWindows(Some(visit), LPARAM((&mut find as *mut Find) as isize));
    find.best.map(|(_, h)| h)
}

pub(crate) unsafe fn foreground_main_pid(
    client: MessengerClient,
    paths: &[String],
) -> Option<u32> {
    let hwnd = GetForegroundWindow();
    if IsIconic(hwnd).as_bool()
        || !visible_main_frame(hwnd, client)
        || !matches_client(hwnd, client, paths)
    {
        return None;
    }
    if MessengerClient::OFFICE.contains(&client)
        && !office_main_window(hwnd, client)
        && !(client == MessengerClient::Feishu && feishu_owner(hwnd).is_some())
    {
        return None;
    }
    let pid = window_pid(hwnd);
    Some(if client == MessengerClient::WeChat {
        wechat_account_pid(pid, paths)
    } else {
        pid
    })
}

pub(crate) fn foreground_check_clients(
    unreads: &[UnreadItem],
    changed: bool,
    poll_due: bool,
) -> Vec<MessengerClient> {
    let mut clients = Vec::new();
    if changed || poll_due {
        for unread in unreads {
            // 办公客户端的前台激活事件可能早于最小化/托盘恢复完成，
            // 在 1 秒轮询中复查前台主窗口，避免窗口恢复后提醒残留。
            if !changed
                && (unread.pid == 0 || !MessengerClient::OFFICE.contains(&unread.client))
            {
                continue;
            }
            if !clients.contains(&unread.client) {
                clients.push(unread.client);
            }
        }
    }
    clients
}
