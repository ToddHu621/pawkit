//! 多屏混合 DPI 虚拟桌面物理像素瞬时锁帧（`<8ms`）与顶层可见窗口智能吸附枚举引擎。
//!
//! 关键工程细节：
//! - 统一使用虚拟桌面物理像素有符号坐标系（`SM_XVIRTUALSCREEN..`），天然支持副屏在主屏左侧/上方的负坐标（如 `-1920..0`）；
//! - 借鉴 ZTools 原生窗口枚举经验，显式过滤 `Progman`、`WorkerW`、`Shell_TrayWnd`、`Shell_SecondaryTrayWnd`、
//!   `DWMWA_CLOAKED != 0` 隐藏挂起窗、全透明穿透窗以及本进程舞台/遮罩窗，优先读取 `DWMWA_EXTENDED_FRAME_BOUNDS` 去除阴影白边。

use image::RgbaImage;
use std::sync::Arc;
use std::time::Instant;

/// 虚拟桌面有符号物理像素矩形（左闭右开：`left < right`, `top < bottom`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn from_points(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            left: a.0.min(b.0),
            top: a.1.min(b.1),
            right: a.0.max(b.0),
            bottom: a.1.max(b.1),
        }
    }

    pub const fn width(self) -> i32 {
        let d = self.right - self.left;
        if d > 0 { d } else { 0 }
    }

    pub const fn height(self) -> i32 {
        let d = self.bottom - self.top;
        if d > 0 { d } else { 0 }
    }

    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub const fn contains(self, pt: (i32, i32)) -> bool {
        pt.0 >= self.left && pt.0 < self.right && pt.1 >= self.top && pt.1 < self.bottom
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let l = self.left.max(other.left);
        let t = self.top.max(other.top);
        let r = self.right.min(other.right);
        let b = self.bottom.min(other.bottom);
        (r > l && b > t).then_some(Self::new(l, t, r, b))
    }

    pub fn clamp_within(self, bounds: Self) -> Self {
        if bounds.is_empty() {
            return self;
        }
        let w = self.width().min(bounds.width());
        let h = self.height().min(bounds.height());
        let l = self.left.clamp(bounds.left, (bounds.right - w).max(bounds.left));
        let t = self.top.clamp(bounds.top, (bounds.bottom - h).max(bounds.top));
        Self::new(l, t, l + w, t + h)
    }

    pub fn translate(self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.left.saturating_add(dx),
            self.top.saturating_add(dy),
            self.right.saturating_add(dx),
            self.bottom.saturating_add(dy),
        )
    }
}

/// 单块显示器的物理像素边界、工作区与 DPI。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorTopology {
    pub bounds: PixelRect,
    pub work_area: PixelRect,
    pub dpi: u32,
}

/// 可供截图悬停自动吸附的顶层窗口信息（按 Z 序从顶到底排列）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnappableWindow {
    pub hwnd: isize,
    pub rect: PixelRect,
    pub title: String,
    pub class_name: String,
}

/// 一次性冻结的全虚拟桌面快照底片。
#[derive(Clone, Debug)]
pub struct VirtualScreenFrame {
    pub bounds: PixelRect,
    pub monitors: Vec<MonitorTopology>,
    pub windows: Vec<SnappableWindow>,
    /// RGBA8 物理像素图像（宽高对应 `bounds.width() × bounds.height()`）。
    pub rgba: Arc<RgbaImage>,
    pub captured_at: Instant,
}

impl VirtualScreenFrame {
    /// 读取虚拟桌面物理坐标 `pt` 处的像素颜色 `[R, G, B, A]`。
    pub fn sample_rgba(&self, pt: (i32, i32)) -> Option<[u8; 4]> {
        if !self.bounds.contains(pt) {
            return None;
        }
        let x = (pt.0 - self.bounds.left) as u32;
        let y = (pt.1 - self.bounds.top) as u32;
        if x < self.rgba.width() && y < self.rgba.height() {
            Some(self.rgba.get_pixel(x, y).0)
        } else {
            None
        }
    }

    /// 按虚拟桌面坐标安全裁剪出选区物理像素 `RgbaImage`。
    pub fn crop_rect(&self, selection: PixelRect) -> Option<RgbaImage> {
        let clipped = selection.intersect(self.bounds)?;
        let x0 = (clipped.left - self.bounds.left) as u32;
        let y0 = (clipped.top - self.bounds.top) as u32;
        let w = clipped.width() as u32;
        let h = clipped.height() as u32;
        if w == 0 || h == 0 || x0 + w > self.rgba.width() || y0 + h > self.rgba.height() {
            return None;
        }
        let mut out = RgbaImage::new(w, h);
        for row in 0..h {
            for col in 0..w {
                out.put_pixel(col, row, *self.rgba.get_pixel(x0 + col, y0 + row));
            }
        }
        Some(out)
    }

    /// 查找给定点所在的显示器拓扑（若落在界外则取中心距离最近的一块显示器）。
    pub fn monitor_at(&self, pt: (i32, i32)) -> MonitorTopology {
        if let Some(&m) = self.monitors.iter().find(|m| m.bounds.contains(pt)) {
            return m;
        }
        self.monitors
            .iter()
            .copied()
            .min_by_key(|m| {
                let cx = (m.bounds.left + m.bounds.right) / 2;
                let cy = (m.bounds.top + m.bounds.bottom) / 2;
                let dx = i64::from(pt.0 - cx);
                let dy = i64::from(pt.1 - cy);
                dx * dx + dy * dy
            })
            .unwrap_or(MonitorTopology {
                bounds: self.bounds,
                work_area: self.bounds,
                dpi: 96,
            })
    }
}

/// 判断给定窗口类名是否属于不参与截图悬停吸附的系统桌面/任务栏外壳黑名单（借鉴 ZTools）。
pub fn is_excluded_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "MultitaskingViewFrame"
            | "ForegroundStaging"
            | "PawkitScreenshotOverlay"
            | "PawkitPinWindow"
            | "PawkitDragCopyHint"
            | "PawkitShareHost"
    )
}

/// 按 Z 序（顶层优先）命中光标所在的外部可见窗口矩形（已被更高层窗口遮挡的底层窗不会穿透误中）。
pub fn hit_test_snappable_window(
    windows: &[SnappableWindow],
    pt: (i32, i32),
    virtual_bounds: PixelRect,
) -> Option<&SnappableWindow> {
    windows
        .iter()
        .find(|w| w.rect.contains(pt) && w.rect.intersect(virtual_bounds).is_some())
}

/// 实时抓取虚拟桌面指定物理矩形区域的当前画面（供双向滚动长截图在镂空选区内采样最新帧）。
#[cfg(windows)]
pub fn capture_virtual_subrect_live(rect: PixelRect) -> Option<RgbaImage> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
    };

    let w = rect.width();
    let h = rect.height();
    if w <= 0 || h <= 0 || w > 16_384 || h > 16_384 {
        return None;
    }

    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return None;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return None;
        };
        if dib.is_invalid() || bits.is_null() {
            if !dib.is_invalid() {
                let _ = DeleteObject(dib);
            }
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return None;
        }

        let old = SelectObject(mem_dc, dib);
        let ok = BitBlt(
            mem_dc,
            0,
            0,
            w,
            h,
            screen_dc,
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        )
        .is_ok();

        let out = if ok {
            let byte_len = (w as usize) * (h as usize) * 4;
            let src = std::slice::from_raw_parts(bits as *const u8, byte_len);
            let mut rgba_bytes = vec![0u8; byte_len];
            for (dst_px, src_px) in rgba_bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = 255;
            }
            RgbaImage::from_raw(w as u32, h as u32, rgba_bytes)
        } else {
            None
        };

        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        out
    }
}

#[cfg(not(windows))]
pub fn capture_virtual_subrect_live(_rect: PixelRect) -> Option<RgbaImage> {
    None
}

/// 瞬时抓取整个虚拟桌面物理像素底片 + 多屏拓扑 + 可吸附顶层窗口列表。
#[cfg(windows)]
pub fn capture_virtual_screen(exclude_own_process: bool) -> Option<VirtualScreenFrame> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::Win32::UI::HiDpi::{
        GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        MDT_EFFECTIVE_DPI,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    unsafe {
        let prev_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let bounds = PixelRect::new(vx, vy, vx + vw, vy + vh);

        let mut monitors: Vec<MonitorTopology> = Vec::new();
        unsafe extern "system" fn mon_proc(
            hmon: HMONITOR,
            _hdc: HDC,
            _rc: *mut RECT,
            lparam: LPARAM,
        ) -> BOOL {
            let list = &mut *(lparam.0 as *mut Vec<MonitorTopology>);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let mut dpi_x = 96u32;
                let mut dpi_y = 96u32;
                let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
                list.push(MonitorTopology {
                    bounds: PixelRect::new(
                        mi.rcMonitor.left,
                        mi.rcMonitor.top,
                        mi.rcMonitor.right,
                        mi.rcMonitor.bottom,
                    ),
                    work_area: PixelRect::new(
                        mi.rcWork.left,
                        mi.rcWork.top,
                        mi.rcWork.right,
                        mi.rcWork.bottom,
                    ),
                    dpi: dpi_x.max(96),
                });
            }
            BOOL(1)
        }

        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(mon_proc),
            LPARAM((&mut monitors as *mut Vec<MonitorTopology>) as isize),
        );
        if monitors.is_empty() && !bounds.is_empty() {
            monitors.push(MonitorTopology {
                bounds,
                work_area: bounds,
                dpi: 96,
            });
        }

        let windows = enumerate_snappable_windows(bounds, exclude_own_process);
        let rgba = capture_virtual_subrect_live(bounds)?;

        if !prev_dpi.0.is_null() {
            let _ = SetThreadDpiAwarenessContext(prev_dpi);
        }

        let _ = HWND::default();
        Some(VirtualScreenFrame {
            bounds,
            monitors,
            windows,
            rgba: Arc::new(rgba),
            captured_at: Instant::now(),
        })
    }
}

#[cfg(not(windows))]
pub fn capture_virtual_screen(_exclude_own_process: bool) -> Option<VirtualScreenFrame> {
    let bounds = PixelRect::new(0, 0, 100, 100);
    Some(VirtualScreenFrame {
        bounds,
        monitors: vec![MonitorTopology {
            bounds,
            work_area: bounds,
            dpi: 96,
        }],
        windows: Vec::new(),
        rgba: Arc::new(RgbaImage::from_pixel(100, 100, image::Rgba([0, 0, 0, 255]))),
        captured_at: Instant::now(),
    })
}

#[cfg(windows)]
fn enumerate_snappable_windows(
    virtual_bounds: PixelRect,
    exclude_own_process: bool,
) -> Vec<SnappableWindow> {
    use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetLayeredWindowAttributes, GetWindowLongW, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
        LWA_ALPHA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    };

    struct EnumCtx {
        virtual_bounds: PixelRect,
        own_pid: u32,
        exclude_own: bool,
        out: Vec<SnappableWindow>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }

        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }

        if ctx.exclude_own {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == ctx.own_pid {
                return BOOL(1);
            }
        }

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TRANSPARENT.0) != 0 && (ex_style & WS_EX_LAYERED.0) != 0 {
            return BOOL(1);
        }
        if (ex_style & WS_EX_LAYERED.0) != 0 {
            let mut key = COLORREF(0);
            let mut alpha = 255u8;
            let mut flags = windows::Win32::UI::WindowsAndMessaging::LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            if GetLayeredWindowAttributes(hwnd, Some(&mut key), Some(&mut alpha), Some(&mut flags))
                .is_ok()
                && (flags.0 & LWA_ALPHA.0) != 0
                && alpha < 12
            {
                return BOOL(1);
            }
        }

        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(hwnd, &mut class_buf) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
        if is_excluded_shell_class(&class_name) {
            return BOOL(1);
        }

        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rc as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut rc).is_err()
        {
            return BOOL(1);
        }

        let rect = PixelRect::new(rc.left, rc.top, rc.right, rc.bottom);
        if rect.width() < 24 || rect.height() < 24 {
            return BOOL(1);
        }
        let Some(clipped) = rect.intersect(ctx.virtual_bounds) else {
            return BOOL(1);
        };

        // 跳过未承载真实子窗口的全屏空壳 ApplicationFrameWindow
        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf) as usize;
        let title = String::from_utf16_lossy(&title_buf[..title_len]);
        if class_name == "ApplicationFrameWindow" && title.trim().is_empty() {
            return BOOL(1);
        }

        ctx.out.push(SnappableWindow {
            hwnd: hwnd.0 as isize,
            rect: clipped,
            title,
            class_name,
        });
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        virtual_bounds,
        own_pid: std::process::id(),
        exclude_own: exclude_own_process,
        out: Vec::with_capacity(32),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM((&mut ctx as *mut EnumCtx) as isize));
    }
    ctx.out
}
