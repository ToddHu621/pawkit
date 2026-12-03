use super::*;
use crate::shell::env_sense::perch::{self, WindowId};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};

pub(super) type Rect = [i32; 4];
pub(super) fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[2] > r[0] && r[3] > r[1]).then_some(r)
}
fn arr(r: RECT) -> Rect {
    [r.left, r.top, r.right, r.bottom]
}

#[derive(Clone)]
pub(super) struct Geometry {
    pub bounds: Rect,
    pub screen: Rect,
    pub anchor: HWND,
    pub dpi: u32,
    caption_start: i32,
    caption_bottom: i32,
    obstacles: Vec<Rect>,
}
pub(super) enum HostState {
    Withdrawn,
    Hidden,
    Visible(Geometry),
}

unsafe fn frame(hwnd: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        (&mut rect as *mut RECT).cast(),
        size_of::<RECT>() as _,
    )
    .is_err()
    {
        GetWindowRect(hwnd, &mut rect).ok()?;
    }
    (rect.right > rect.left && rect.bottom > rect.top).then(|| arr(rect))
}
unsafe fn cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut v as *mut u32).cast(), 4).is_ok() && v != 0
}
pub(crate) fn window_scale(handle: isize) -> f32 {
    (unsafe { monitor_dpi_for_window(HWND(handle as _)) }) as f32 / 96.0
}
unsafe fn monitor_dpi_for_window(hwnd: HWND) -> u32 {
    // A DPI-unaware host reports 96 even on a 150% display. Use the actual
    // screen scale for both contact input and painting.
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
    let mut dx = 0;
    let mut dy = 0;
    if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
        dx
    } else {
        GetDpiForWindow(hwnd).max(96)
    }
}
unsafe fn monitor_info(h: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(h, &mut info).as_bool().then_some(info)
}
unsafe fn app_obstacles(hwnd: HWND) -> Vec<Rect> {
    let mut result = Vec::new();
    let mut visited = HashSet::new();
    let mut above = GetWindow(hwnd, GW_HWNDPREV);
    while let Ok(h) = above {
        if !visited.insert(h.0 as isize) {
            break;
        }
        above = GetWindow(h, GW_HWNDPREV);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == std::process::id()
            || !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
            || cloaked(h)
        {
            continue;
        }
        if let Some(r) = frame(h) {
            result.push(r);
        }
    }
    result
}
unsafe fn desktop_anchor() -> HWND {
    // Explorer hosts the icon surface under Progman or a WorkerW, depending on Windows version.
    let shell = GetShellWindow();
    if FindWindowExW(shell, None, windows::core::w!("SHELLDLL_DefView"), None).is_ok() {
        return shell;
    }
    let mut after = HWND::default();
    while let Ok(worker) = FindWindowExW(None, after, windows::core::w!("WorkerW"), None) {
        if FindWindowExW(worker, None, windows::core::w!("SHELLDLL_DefView"), None).is_ok() {
            return worker;
        }
        after = worker;
    }
    shell
}
impl Geometry {
    pub(super) fn inspect(id: TrailHost) -> HostState {
        unsafe {
            match id {
                TrailHost::Ground { display } => {
                    let pt = POINT {
                        x: display[0] + (display[2] - display[0]) / 2,
                        y: display[1] + (display[3] - display[1]) / 2,
                    };
                    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONULL);
                    let Some(mi) = monitor_info(hmon) else {
                        return HostState::Hidden;
                    };
                    // A disconnected screen keeps its session history until it returns.
                    if arr(mi.rcWork) != display && arr(mi.rcMonitor) != display {
                        return HostState::Hidden;
                    }
                    let mut dpi = 96;
                    let mut dy = 96;
                    let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
                    HostState::Visible(Self {
                        bounds: display,
                        screen: display,
                        dpi: dpi.max(96),
                        anchor: desktop_anchor(),
                        caption_start: display[2],
                        caption_bottom: display[1],
                        obstacles: Vec::new(),
                    })
                }
                TrailHost::Window { handle, process } => {
                    let hwnd = HWND(handle as _);
                    if perch::withdrawn(WindowId { handle, process }) {
                        return HostState::Withdrawn;
                    }
                    if IsZoomed(hwnd).as_bool() {
                        return HostState::Hidden;
                    }
                    let (Some(r), Some(mon)) = (
                        frame(hwnd),
                        monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL)),
                    ) else {
                        return HostState::Hidden;
                    };
                    let m = arr(mon.rcMonitor);
                    if r[0] <= m[0] + 1 && r[1] <= m[1] + 1 && r[2] >= m[2] - 1 && r[3] >= m[3] - 1
                    {
                        return HostState::Hidden;
                    }
                    let dpi = monitor_dpi_for_window(hwnd);
                    let mut cap = RECT::default();
                    let mut full = RECT::default();
                    let system_buttons = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_SYSMENU.0 != 0;
                    let (caption_start, caption_bottom) = if system_buttons
                        && GetWindowRect(hwnd, &mut full).is_ok()
                        && DwmGetWindowAttribute(
                            hwnd,
                            DWMWA_CAPTION_BUTTON_BOUNDS,
                            (&mut cap as *mut RECT).cast(),
                            size_of::<RECT>() as _,
                        )
                        .is_ok()
                        && cap.right > cap.left
                        && cap.bottom > cap.top
                        && (r[0]..r[2]).contains(&(full.left + cap.left))
                    {
                        (full.left + cap.left, full.top + cap.bottom)
                    } else if system_buttons {
                        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                        let buttons = if style & (WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0) != 0 {
                            3
                        } else {
                            1
                        };
                        (
                            r[2] - 46 * buttons * dpi as i32 / 96,
                            r[1] + 32 * dpi as i32 / 96,
                        )
                    } else {
                        (r[2], r[1])
                    };
                    let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
                    let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
                    let screen = [
                        x,
                        y,
                        x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
                        y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
                    ];
                    HostState::Visible(Self {
                        bounds: r,
                        screen,
                        dpi,
                        anchor: hwnd,
                        caption_start,
                        caption_bottom,
                        obstacles: app_obstacles(hwnd),
                    })
                }
            }
        }
    }

    pub(super) fn origin(&self, surface: TrailSurface) -> [i32; 2] {
        [
            if surface == TrailSurface::Right {
                self.bounds[2]
            } else {
                self.bounds[0]
            },
            self.bounds[1],
        ]
    }
    pub(super) fn clip(&self, s: TrailSurface) -> Option<Rect> {
        let [l, t, r, b] = self.bounds;
        let inset = (3 * self.dpi as i32 / 96).max(2);
        let strip = match s {
            TrailSurface::Ground => self.bounds,
            TrailSurface::Top => [
                l + inset,
                self.screen[1],
                self.caption_start.min(r - inset),
                b,
            ],
            TrailSurface::Left => [self.screen[0], t + inset, r, b - inset],
            TrailSurface::Right => [
                l,
                self.caption_bottom.max(t + inset),
                self.screen[2],
                b - inset,
            ],
        };
        intersection(strip, self.screen)
    }
    // An occluder may cover the ledge but not the pixels above it. Project its
    // intersection with the *support* onto the decorative strip in that case.
    pub(super) fn masks(&self, s: TrailSurface, window: Rect) -> Vec<Rect> {
        let [l, t, r, _] = self.bounds;
        let mut cuts = Vec::new();
        for &[x, y, x2, y2] in &self.obstacles {
            let projected = match s {
                TrailSurface::Top if y <= t + 1 && y2 > t => [x, window[1], x2, window[3]],
                TrailSurface::Left if x <= l + 1 && x2 > l => [window[0], y, window[2], y2],
                TrailSurface::Right if x < r && x2 >= r - 1 => [window[0], y, window[2], y2],
                _ => continue,
            };
            if let Some([a, b, c, d]) = intersection(projected, window) {
                cuts.push([a - window[0], b - window[1], c - window[0], d - window[1]]);
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_clips_keep_caption_buttons_and_display_boundaries_clear() {
        let g = Geometry {
            bounds: [-96, 140, 604, 550],
            screen: [0, 0, 1200, 900],
            anchor: HWND::default(),
            dpi: 144,
            caption_start: 420,
            caption_bottom: 174,
            obstacles: vec![],
        };
        assert_eq!(g.origin(TrailSurface::Right), [604, 140]);
        assert_eq!(g.clip(TrailSurface::Top), Some([0, 0, 420, 550]));
        assert_eq!(g.clip(TrailSurface::Right), Some([0, 174, 1200, 546]));
    }

    #[test]
    fn occluding_the_support_masks_only_the_matching_portion_of_the_flowers() {
        let g = Geometry {
            bounds: [90, 110, 790, 520],
            screen: [0, 0, 1200, 900],
            anchor: HWND::default(),
            dpi: 96,
            caption_start: 650,
            caption_bottom: 142,
            obstacles: vec![
                [210, 110, 260, 400],
                [300, 160, 410, 490],
                [50, 70, 140, 100],
            ],
        };
        assert_eq!(
            g.masks(TrailSurface::Top, [180, 88, 330, 115]),
            vec![[30, 0, 80, 27]]
        );
    }
}
