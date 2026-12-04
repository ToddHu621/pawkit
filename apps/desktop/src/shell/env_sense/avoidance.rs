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
    use super::{matches_avoidance_rule, same_avoidance_app, AvoidanceApp};
    use crate::config::Settings;
    use crate::shell::env_sense::rect_overlaps_top_zone;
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
        EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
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

    /// Own settings and transient lack of focus preserve the previous avoidance state.
    pub(crate) fn foreground_overlaps_top_capsule(
        capsule_rect: (i32, i32, i32, i32), settings: &Settings,
    ) -> Option<bool> {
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
            if IsIconic(foreground).as_bool() || !is_external_app_window(foreground) {
                return Some(false);
            }
            let mut rect = RECT::default();
            let got_bounds = DwmGetWindowAttribute(
                foreground, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut rect as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            ).is_ok() || GetWindowRect(foreground, &mut rect).is_ok();
            if !got_bounds || !rect_overlaps_top_zone((rect.left, rect.top, rect.right, rect.bottom), capsule_rect) {
                return Some(false);
            }
            Some(process_path(pid).is_some_and(|path| matches_avoidance_rule(&path, settings)))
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
}
