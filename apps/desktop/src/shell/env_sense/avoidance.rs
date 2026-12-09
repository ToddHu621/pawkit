//! Foreground app identity and geometry for the top capsule.

pub(crate) struct AvoidanceApp {
    pub(crate) path: String,
    pub(crate) title: String,
}

pub(crate) fn avoidance_exe_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub(crate) fn same_avoidance_app(first: &str, second: &str) -> bool {
    first.replace('/', "\\").to_lowercase() == second.replace('/', "\\").to_lowercase()
}

pub(crate) fn is_avoidance_browser(exe: &str) -> bool {
    [
        "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "vivaldi.exe", "opera.exe",
        "arc.exe", "zen.exe", "chromium.exe", "librewolf.exe", "floorp.exe", "waterfox.exe",
        "duckduckgo.exe", "360se.exe", "360chrome.exe", "qqbrowser.exe", "sogouexplorer.exe",
        "quark.exe",
    ].iter().any(|browser| exe.eq_ignore_ascii_case(browser))
}

#[cfg(any(windows, test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct AvoidanceHost {
    hwnd: isize,
    pid: u32,
    path: String,
}

/// 当被避让应用弹出同进程工具条/浮动面板或被其拥有的对话框时，只要主窗口仍遮挡顶栏就继续保持避让，避免反复弹回。
#[cfg(any(windows, test))]
fn keeps_avoidance_for_subwindow(
    host: &AvoidanceHost,
    host_still_overlaps: bool,
    fg_pid: u32,
    fg_root_owner: isize,
    fg_is_app_window: bool,
) -> bool {
    if !host_still_overlaps {
        return false;
    }
    fg_root_owner == host.hwnd || (fg_pid == host.pid && !fg_is_app_window)
}

#[cfg(any(windows, test))]
fn matches_avoidance_rule(path: &str, settings: &crate::config::Settings) -> bool {
    settings.paw_top_auto_avoid
        && (settings.paw_top_avoid_browsers && is_avoidance_browser(avoidance_exe_name(path))
            || settings.paw_top_avoid_apps.iter().any(|app| same_avoidance_app(app, path)))
}

#[cfg(windows)]
pub(crate) use native::{
    foreground_overlaps_top_capsule, is_app_window_candidate, is_external_app_window,
    running_avoidance_apps,
};

#[cfg(not(windows))]
pub(crate) fn running_avoidance_apps() -> Vec<AvoidanceApp> {
    Vec::new()
}

#[cfg(windows)]
mod native {
    use super::{
        keeps_avoidance_for_subwindow, matches_avoidance_rule, same_avoidance_app, AvoidanceApp,
        AvoidanceHost,
    };
    use crate::config::Settings;
    use crate::shell::env_sense::rect_overlaps_top_zone;
    use std::sync::Mutex;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongW,
        GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, GA_ROOTOWNER, GWL_EXSTYLE, GW_OWNER, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    fn process_path(pid: u32) -> Option<String> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            let result = QueryFullProcessImageNameW(
                process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len,
            );
            let _ = CloseHandle(process);
            result.ok()?;
            Some(String::from_utf16_lossy(&path[..len as usize]))
        }
    }

    pub(crate) fn is_app_window_candidate(hwnd: HWND) -> bool {
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let passthrough = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE).0;
            if style & passthrough == passthrough || style & WS_EX_TOOLWINDOW.0 != 0 {
                return false;
            }
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, &mut class).max(0) as usize;
            !matches!(String::from_utf16_lossy(&class[..len]).as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow")
        }
    }

    pub(crate) fn is_external_app_window(hwnd: HWND) -> bool {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || !is_app_window_candidate(hwnd) {
                return false;
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            cloaked == 0
        }
    }

    unsafe fn window_overlaps_capsule(hwnd: HWND, capsule_rect: (i32, i32, i32, i32)) -> bool {
        if !IsWindow(hwnd).as_bool() || IsIconic(hwnd).as_bool() || !is_external_app_window(hwnd) {
            return false;
        }
        let mut rect = RECT::default();
        let got_bounds = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
            || GetWindowRect(hwnd, &mut rect).is_ok();
        got_bounds && rect_overlaps_top_zone((rect.left, rect.top, rect.right, rect.bottom), capsule_rect)
    }

    unsafe fn is_taskbar_app_window(hwnd: HWND) -> bool {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let owned = !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null();
        (ex & WS_EX_APPWINDOW.0 != 0) || (!owned && (ex & WS_EX_TOOLWINDOW.0 == 0))
    }

    /// Own settings and transient lack of focus preserve the previous avoidance state.
    pub(crate) fn foreground_overlaps_top_capsule(
        capsule_rect: (i32, i32, i32, i32),
        settings: &Settings,
    ) -> Option<bool> {
        static LAST_HOST: Mutex<Option<AvoidanceHost>> = Mutex::new(None);
        unsafe {
            let foreground = GetForegroundWindow();
            if foreground.0.is_null() {
                return None;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(foreground, Some(&mut pid));
            if pid == 0 || pid == GetCurrentProcessId() {
                return None;
            }

            let mut last_host = LAST_HOST.lock().unwrap_or_else(|e| e.into_inner());
            if window_overlaps_capsule(foreground, capsule_rect) {
                if let Some(path) = process_path(pid) {
                    if matches_avoidance_rule(&path, settings) {
                        *last_host = Some(AvoidanceHost {
                            hwnd: foreground.0 as isize,
                            pid,
                            path,
                        });
                        return Some(true);
                    }
                }
                *last_host = None;
                return Some(false);
            }

            // 当前台切到同进程附属工具窗（如 3ds Max / Photoshop 浮动面板、属性对话框）时，
            // 只要原宿主窗口仍可见且遮挡顶栏并命中避让规则，就延续避让状态不闪烁。
            if let Some(host) = last_host.as_ref() {
                let host_hwnd = HWND(host.hwnd as *mut _);
                let host_still_overlaps = matches_avoidance_rule(&host.path, settings)
                    && window_overlaps_capsule(host_hwnd, capsule_rect);
                let root_owner = {
                    let r = GetAncestor(foreground, GA_ROOTOWNER);
                    if r.0.is_null() {
                        foreground.0 as isize
                    } else {
                        r.0 as isize
                    }
                };
                let fg_is_app = is_taskbar_app_window(foreground);
                if keeps_avoidance_for_subwindow(
                    host,
                    host_still_overlaps,
                    pid,
                    root_owner,
                    fg_is_app,
                ) {
                    return Some(true);
                }
            }
            *last_host = None;
            Some(false)
        }
    }

    pub(crate) fn running_avoidance_apps() -> Vec<AvoidanceApp> {
        unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 || pid == GetCurrentProcessId() || !is_external_app_window(window) {
                return BOOL(1);
            }
            let mut title = [0u16; 512];
            let len = GetWindowTextW(window, &mut title).max(0) as usize;
            if len == 0 {
                return BOOL(1);
            }
            if let Some(path) = process_path(pid) {
                let apps = &mut *(data.0 as *mut Vec<AvoidanceApp>);
                if !apps.iter().any(|app| same_avoidance_app(&app.path, &path)) {
                    apps.push(AvoidanceApp {
                        path,
                        title: String::from_utf16_lossy(&title[..len]),
                    });
                }
            }
            BOOL(1)
        }

        let mut apps: Vec<AvoidanceApp> = Vec::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM((&mut apps as *mut Vec<AvoidanceApp>) as isize)) };
        apps.sort_by_cached_key(|app| super::avoidance_exe_name(&app.path).to_lowercase());
        apps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    #[test]
    fn top_avoidance_respects_browser_and_exact_app_rules() {
        let mut settings = Settings::default();
        assert!(matches_avoidance_rule("C:/Programs/Quark/QUARK.EXE", &settings));
        assert!(!matches_avoidance_rule("C:/Windows/msedgewebview2.exe", &settings));
        settings.paw_top_avoid_browsers = false;
        settings.paw_top_avoid_apps.push(r"D:\Tools\Editor.exe".into());
        assert!(!matches_avoidance_rule("C:/Programs/Quark/QUARK.EXE", &settings));
        assert!(matches_avoidance_rule("d:/tools/EDITOR.EXE", &settings));
        assert!(!matches_avoidance_rule("C:/Other/Editor.exe", &settings));
        let saved = serde_json::to_string(&settings).unwrap();
        let mut restored: Settings = serde_json::from_str(&saved).unwrap();
        assert!(matches_avoidance_rule("d:/tools/EDITOR.EXE", &restored));
        restored.paw_top_auto_avoid = false;
        assert!(!matches_avoidance_rule("d:/tools/EDITOR.EXE", &restored));
    }

    #[test]
    fn avoidance_keeps_state_for_same_process_tool_and_owned_windows() {
        let host = AvoidanceHost {
            hwnd: 1000,
            pid: 42,
            path: r"C:\Program Files\3dsMax\3dsmax.exe".into(),
        };
        assert!(keeps_avoidance_for_subwindow(&host, true, 42, 2000, false));
        assert!(keeps_avoidance_for_subwindow(&host, true, 99, 1000, false));
        assert!(keeps_avoidance_for_subwindow(&host, true, 42, 1000, true));
        assert!(!keeps_avoidance_for_subwindow(&host, true, 42, 2000, true));
        assert!(!keeps_avoidance_for_subwindow(&host, true, 99, 2000, false));
        assert!(!keeps_avoidance_for_subwindow(&host, false, 42, 1000, false));
    }
}
