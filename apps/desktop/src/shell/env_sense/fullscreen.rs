//! 分屏判断真正盖住显示器的全屏窗口，处理附属浮窗和前台切换。

#[cfg(windows)]
use super::is_desktop_wallpaper_process;
#[cfg(windows)]
use std::sync::Mutex;

/// 当前前台窗口所属应用的轻量化身份信息（不含窗口标题，用于勿扰/游戏模式与进程黑名单判定）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForegroundAppInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub exe_name: String,
    pub class_name: String,
}

/// 显示器边界（虚拟桌面物理像素坐标），用于多屏精确隔离全屏避让。
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MonitorBounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[cfg(windows)]
impl MonitorBounds {
    #[inline]
    fn from_rect(r: windows::Win32::Foundation::RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// 判断两个显示器范围是否为同一块屏幕（避免副屏全屏误隐藏主屏舞台，或反之）。
#[cfg(any(windows, test))]
#[inline]
fn monitor_bounds_match(a: MonitorBounds, b: MonitorBounds) -> bool {
    a == b
}

/// 前台窗口在全屏判定里需要的信息。
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Foreground {
    hwnd: isize,
    pid: u32,
    /// 最终所有者窗口（没有所有者时是它自己）。
    root_owner: isize,
    /// 会在任务栏单独显示按钮的普通程序窗口（不是工具窗口、对话框或浮动面板）。
    app_window: bool,
}

/// 前台从全屏窗口切到别的窗口时，是否仍按原来的全屏处理（舞台保持隐藏）。
///
/// 3ds Max、Photoshop 等软件全屏时，插件面板、浮动工具条、属性对话框都是同一程序的附属窗口；
/// 只要原来的全屏窗口仍盖满屏幕，而新的前台是它的附属窗口（被它拥有，或同进程内不单独占任务栏的窗口），
/// 或处于激活切换瞬间的前台空窗期，就继续保持隐藏，避免反复闪现。
/// 切到另一个程序、桌面外壳、自身进程或同一程序另开的普通应用窗口时恢复显示。
#[cfg(any(windows, test))]
fn keeps_fullscreen(last: Foreground, still_covers: bool, now: Option<Foreground>) -> bool {
    if !still_covers {
        return false;
    }
    match now {
        None => true,
        Some(now) => {
            now.hwnd == last.hwnd
                || now.root_owner == last.hwnd
                || (now.pid == last.pid && !now.app_window)
        }
    }
}

#[cfg(windows)]
unsafe fn foreground_info(hwnd: windows::Win32::Foundation::HWND) -> Foreground {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, GA_ROOTOWNER,
        GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let root = GetAncestor(hwnd, GA_ROOTOWNER);
    let root_owner = if root.0.is_null() {
        hwnd.0 as isize
    } else {
        root.0 as isize
    };
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    let owned = !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null();
    let app_window =
        ex & WS_EX_APPWINDOW.0 as isize != 0 || (!owned && ex & WS_EX_TOOLWINDOW.0 as isize == 0);
    Foreground {
        hwnd: hwnd.0 as isize,
        pid,
        root_owner,
        app_window,
    }
}

/// 客户区（不含标题栏和边框）是否盖满整块屏幕；同时返回转换后的屏幕客户区边界供诊断记录使用。
#[cfg(windows)]
unsafe fn client_screen_rect(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<windows::Win32::Foundation::RECT> {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    let mut c = RECT::default();
    if GetClientRect(hwnd, &mut c).is_err() {
        return None;
    }
    let (mut tl, mut br) = (
        POINT {
            x: c.left,
            y: c.top,
        },
        POINT {
            x: c.right,
            y: c.bottom,
        },
    );
    if !ClientToScreen(hwnd, &mut tl).as_bool() || !ClientToScreen(hwnd, &mut br).as_bool() {
        return None;
    }
    Some(RECT {
        left: tl.x,
        top: tl.y,
        right: br.x,
        bottom: br.y,
    })
}

#[cfg(windows)]
fn rect_covers_monitor(
    rect: &windows::Win32::Foundation::RECT,
    monitor: &windows::Win32::Foundation::RECT,
) -> bool {
    rect.left <= monitor.left
        && rect.top <= monitor.top
        && rect.right >= monitor.right
        && rect.bottom >= monitor.bottom
}

/// 仅记录脱敏几何与样式信息（绝不记录窗口标题），用于排查普通最大化窗与无边框全屏判定边界。
#[cfg(all(windows, not(test)))]
unsafe fn log_maximized_non_fullscreen(
    hwnd: windows::Win32::Foundation::HWND,
    win_rect: &windows::Win32::Foundation::RECT,
    client_rect: Option<&windows::Win32::Foundation::RECT>,
    monitor: &windows::Win32::Foundation::RECT,
    ex_style: u32,
) {
    if !crate::shell::diagnostics::verbose_logging_enabled() {
        return;
    }
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetWindowLongPtrW, GWL_STYLE};

    static LAST_SIG: Mutex<Option<String>> = Mutex::new(None);
    let mut cls = [0u16; 96];
    let n = GetClassNameW(hwnd, &mut cls);
    let class_name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
    let client_desc = match client_rect {
        Some(c) => format!("{},{},{},{}", c.left, c.top, c.right, c.bottom),
        None => "none".to_owned(),
    };
    let sig = format!(
        "class={class_name} style={style:#010x} ex={ex_style:#010x} win={},{},{},{} client={client_desc} mon={},{},{},{}",
        win_rect.left, win_rect.top, win_rect.right, win_rect.bottom,
        monitor.left, monitor.top, monitor.right, monitor.bottom
    );
    let mut last = LAST_SIG.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(sig.as_str()) {
        return;
    }
    *last = Some(sig.clone());
    drop(last);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    crate::shell::diagnostics::append_bounded_log(
        "fullscreen.log",
        &format!("[{ts}] maximized-non-fullscreen {sig}"),
        128 * 1024,
    );
}

#[cfg(all(windows, test))]
unsafe fn log_maximized_non_fullscreen(
    _hwnd: windows::Win32::Foundation::HWND,
    _win_rect: &windows::Win32::Foundation::RECT,
    _client_rect: Option<&windows::Win32::Foundation::RECT>,
    _monitor: &windows::Win32::Foundation::RECT,
    _ex_style: u32,
) {
}

#[cfg(windows)]
fn is_desktop_shell_class(cls_name: &str) -> bool {
    matches!(
        cls_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
    )
}

#[cfg(windows)]
unsafe fn window_class_name(hwnd: windows::Win32::Foundation::HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

    let mut cls = [0u16; 256];
    let n = GetClassNameW(hwnd, &mut cls);
    String::from_utf16_lossy(&cls[..n.max(0) as usize])
}

#[cfg(windows)]
unsafe fn is_desktop_shell_window(hwnd: windows::Win32::Foundation::HWND) -> bool {
    is_desktop_shell_class(&window_class_name(hwnd))
}

/// 根据进程 PID 查询可执行文件 basename（如 `"chrome.exe"`），仅申请受限查询权限。
#[cfg(windows)]
pub fn query_process_exe_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return None;
    }
    unsafe {
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut pbuf = [0u16; 1024];
        let mut plen = pbuf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(pbuf.as_mut_ptr()),
            &mut plen,
        )
        .is_ok();
        let _ = CloseHandle(proc);
        if !ok || plen == 0 {
            return None;
        }
        let len = (plen as usize).min(pbuf.len());
        let full = String::from_utf16_lossy(&pbuf[..len]);
        let exe = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
        (!exe.is_empty()).then(|| exe.to_owned())
    }
}

#[cfg(windows)]
unsafe fn is_desktop_wallpaper_window(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    query_process_exe_name(pid).is_some_and(|exe| is_desktop_wallpaper_process(&exe))
}

/// 候选窗口全屏几何与非全屏排除检查（不含自身进程过滤，供本进程窗口单元测试复用）。
#[cfg(windows)]
unsafe fn covering_monitor_ignoring_own_pid(
    hwnd: windows::Win32::Foundation::HWND,
) -> Option<MonitorBounds> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
        GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
    };

    if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return None;
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_ok()
        && cloaked != 0
    {
        return None;
    }
    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let passthrough = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE).0;
    if ex_style & passthrough == passthrough {
        return None;
    }
    if is_desktop_shell_window(hwnd) || is_desktop_wallpaper_window(hwnd) {
        return None;
    }

    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
        return None;
    }
    let covers = r.left <= info.rcMonitor.left
        && r.top <= info.rcMonitor.top
        && r.right >= info.rcMonitor.right
        && r.bottom >= info.rcMonitor.bottom;
    // 任务栏自动隐藏时，普通最大化窗口的外框也可能覆盖整屏，但标题栏会占掉客户区顶部。
    // 以客户区是否盖满整屏为准，而不是仅看样式位：部分游戏全屏时保留 WS_CAPTION 与最大化标志、
    // 实际不绘制标题栏（客户区覆盖整屏），因此仍能被准确识别为全屏。
    if covers && IsZoomed(hwnd).as_bool() {
        let client = client_screen_rect(hwnd);
        if !client
            .as_ref()
            .is_some_and(|c| rect_covers_monitor(c, &info.rcMonitor))
        {
            log_maximized_non_fullscreen(hwnd, &r, client.as_ref(), &info.rcMonitor, ex_style);
            return None;
        }
    }
    covers.then_some(MonitorBounds::from_rect(info.rcMonitor))
}

/// 窗口盖满其所在整块屏幕，且不属于自身进程、DWM 隐藏窗、鼠标穿透浮层、桌面外壳或动态壁纸时，返回该屏幕范围。
#[cfg(windows)]
unsafe fn covering_monitor(hwnd: windows::Win32::Foundation::HWND) -> Option<MonitorBounds> {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == GetCurrentProcessId() {
        return None;
    }
    covering_monitor_ignoring_own_pid(hwnd)
}

/// 检测当前是否存在真实全屏应用，并返回被其覆盖的显示器范围；
/// 当全屏应用弹出浮动插件面板、工具条、属性对话框或处于瞬时焦点空窗期时沿用原全屏状态。
#[cfg(windows)]
fn fullscreen_covering_monitor() -> Option<MonitorBounds> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    static LAST: Mutex<Option<Foreground>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let hwnd = GetForegroundWindow();
        let now = (!hwnd.0.is_null()).then(|| foreground_info(hwnd));
        if let Some(info) = now {
            if info.pid == 0 || info.pid == GetCurrentProcessId() {
                *last = None;
                return None;
            }
            if is_desktop_shell_window(hwnd) {
                *last = None;
                return None;
            }
            if let Some(bounds) = covering_monitor(hwnd) {
                *last = Some(info);
                return Some(bounds);
            }
        }
        if let Some(previous) = *last {
            let bounds = covering_monitor(HWND(previous.hwnd as *mut _));
            if keeps_fullscreen(previous, bounds.is_some(), now) {
                return bounds;
            }
        }
        *last = None;
        None
    }
}

/// 检测进宝所在屏幕是否正有其他真实全屏应用运行（游戏、全屏电影、PPT 放映），
/// 严格排除 `DWMWA_CLOAKED` 后台挂起窗口、鼠标穿透浮层、桌面外壳与 Wallpaper Engine 等动态壁纸宿主，
/// 并在多屏场景下仅当被全屏覆盖的显示器与舞台所在显示器一致时才返回 `true`。
#[cfg(windows)]
pub fn fullscreen_covering_stage(stage_hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };

    if stage_hwnd.0.is_null() {
        return false;
    }
    let Some(covered) = fullscreen_covering_monitor() else {
        return false;
    };
    unsafe {
        let stage_mon = MonitorFromWindow(stage_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(stage_mon, &mut mi).as_bool() {
            return false;
        }
        monitor_bounds_match(covered, MonitorBounds::from_rect(mi.rcMonitor))
    }
}

/// 检测当前前台是否存在真实全屏应用（不限定具体显示器，供热键与弹窗勿扰策略使用）。
#[cfg(windows)]
pub fn foreground_is_fullscreen() -> bool {
    fullscreen_covering_monitor().is_some()
}

#[cfg(not(windows))]
pub fn foreground_is_fullscreen() -> bool {
    false
}

/// 获取当前前台窗口的应用身份信息（忽略空句柄、自身进程与桌面外壳窗口，绝不读取窗口标题）。
#[cfg(windows)]
pub fn foreground_app_info() -> Option<ForegroundAppInfo> {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        let class_name = window_class_name(hwnd);
        if is_desktop_shell_class(&class_name) {
            return None;
        }
        let exe_name = query_process_exe_name(pid).unwrap_or_default();
        Some(ForegroundAppInfo {
            hwnd: hwnd.0 as isize,
            pid,
            exe_name,
            class_name,
        })
    }
}

#[cfg(not(windows))]
pub fn foreground_app_info() -> Option<ForegroundAppInfo> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_keeps_fullscreen_matrix() {
        const HOST: Foreground = Foreground {
            hwnd: 100,
            pid: 7,
            root_owner: 100,
            app_window: true,
        };
        // 同一主窗口本身
        assert!(keeps_fullscreen(HOST, true, Some(HOST)));
        // 被全屏主窗口拥有的插件面板 / 对话框
        let owned = Foreground {
            hwnd: 200,
            pid: 7,
            root_owner: 100,
            app_window: false,
        };
        assert!(keeps_fullscreen(HOST, true, Some(owned)));
        // 独立进程插件但挂靠在主窗口下
        let foreign_owned = Foreground {
            hwnd: 202,
            pid: 9,
            root_owner: 100,
            app_window: false,
        };
        assert!(keeps_fullscreen(HOST, true, Some(foreign_owned)));
        // 同进程不占任务栏的浮动工具窗（未设置所有者）
        let tool = Foreground {
            hwnd: 201,
            pid: 7,
            root_owner: 201,
            app_window: false,
        };
        assert!(keeps_fullscreen(HOST, true, Some(tool)));
        // 激活切换瞬间的前台空窗期
        assert!(keeps_fullscreen(HOST, true, None));

        // 切到其他应用 -> 退出全屏隐藏
        let other_app = Foreground {
            hwnd: 300,
            pid: 9,
            root_owner: 300,
            app_window: true,
        };
        assert!(!keeps_fullscreen(HOST, true, Some(other_app)));
        // 同进程另开的第二个普通任务栏窗口 -> 退出全屏隐藏
        let second_app_window = Foreground {
            hwnd: 301,
            pid: 7,
            root_owner: 301,
            app_window: true,
        };
        assert!(!keeps_fullscreen(HOST, true, Some(second_app_window)));
        // 原全屏主窗口已不再覆盖整屏 -> 无论前台是谁都退出全屏隐藏
        assert!(!keeps_fullscreen(HOST, false, Some(owned)));
        assert!(!keeps_fullscreen(HOST, false, None));
    }

    #[cfg(windows)]
    #[test]
    fn maximized_browser_and_borderless_fullscreen_at_the_same_bounds_are_distinct() {
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowLongPtrW, IsZoomed, SetWindowLongPtrW,
            SetWindowPos, GWL_STYLE, HWND_BOTTOM, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW,
            WS_CAPTION, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZE, WS_OVERLAPPEDWINDOW,
            WS_THICKFRAME,
        };

        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert!(
                GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
            );
            let r = info.rcMonitor;
            let cover = || {
                SetWindowPos(
                    hwnd,
                    HWND_BOTTOM,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                )
                .unwrap();
            };
            cover();
            assert!(IsZoomed(hwnd).as_bool());
            let maximized = covering_monitor_ignoring_own_pid(hwnd);

            // 模拟浏览器进入 F11 无边框全屏：移除标题栏和可调边框，可能保留最大化标志
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                style & !((WS_CAPTION | WS_THICKFRAME).0 as isize),
            );
            cover();
            let fullscreen = covering_monitor_ignoring_own_pid(hwnd);
            let own_pid_filtered = covering_monitor(hwnd);
            DestroyWindow(hwnd).unwrap();

            assert!(
                maximized.is_none(),
                "普通最大化窗口即便盖满屏幕也不应误判为全屏"
            );
            assert!(
                fullscreen.is_some(),
                "无边框全屏窗口应被识别为全屏并触发避让"
            );
            assert!(
                own_pid_filtered.is_none(),
                "本进程自身窗口必须被 covering_monitor 排除"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn game_that_keeps_caption_style_but_draws_no_caption_is_detected_as_fullscreen() {
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, IsZoomed,
            RegisterClassW, SetWindowPos, GWL_STYLE, HWND_BOTTOM, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_SHOWWINDOW, WM_NCCALCSIZE, WNDCLASSW, WS_CAPTION, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_MAXIMIZE, WS_OVERLAPPEDWINDOW,
        };

        unsafe extern "system" fn captionless_proc(
            h: HWND,
            m: u32,
            w: WPARAM,
            l: LPARAM,
        ) -> LRESULT {
            // 不留非客户区：样式里保留 WS_CAPTION，但客户区铺满整个窗口（模拟无边框全屏游戏）
            if m == WM_NCCALCSIZE && w.0 != 0 {
                return LRESULT(0);
            }
            DefWindowProcW(h, m, w, l)
        }

        unsafe {
            let class = windows::core::w!("PawkitCaptionlessGame");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(captionless_proc),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class,
                windows::core::w!(""),
                WS_OVERLAPPEDWINDOW | WS_MAXIMIZE,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            assert!(
                GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
            );
            let r = info.rcMonitor;
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
            )
            .unwrap();
            let zoomed = IsZoomed(hwnd).as_bool();
            let captioned =
                GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            let result = covering_monitor_ignoring_own_pid(hwnd);
            DestroyWindow(hwnd).unwrap();

            assert!(zoomed && captioned, "复现条件：最大化且保留标题栏样式位");
            assert!(
                result.is_some(),
                "客户区铺满整屏的标题栏样式全屏游戏应被识别为全屏"
            );
        }
    }

    #[test]
    fn dual_monitor_fullscreen_isolation_only_hides_matching_monitor() {
        let primary = MonitorBounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let right_secondary = MonitorBounds {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1080,
        };
        let left_secondary = MonitorBounds {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };

        assert!(monitor_bounds_match(primary, primary));
        assert!(monitor_bounds_match(right_secondary, right_secondary));
        assert!(
            !monitor_bounds_match(primary, right_secondary),
            "主屏全屏不应隐藏位于右侧副屏的舞台窗口"
        );
        assert!(
            !monitor_bounds_match(primary, left_secondary),
            "主屏全屏不应隐藏位于左侧副屏的舞台窗口"
        );
        assert!(!monitor_bounds_match(right_secondary, left_secondary));
    }

    #[cfg(windows)]
    #[test]
    fn query_process_exe_name_returns_basename_for_current_process_and_none_for_zero() {
        assert_eq!(query_process_exe_name(0), None);
        let exe = query_process_exe_name(std::process::id()).expect("current process exe name");
        assert!(!exe.is_empty());
        assert!(!exe.contains('\\') && !exe.contains('/'));
        assert!(exe.to_ascii_lowercase().ends_with(".exe"));
    }
}
