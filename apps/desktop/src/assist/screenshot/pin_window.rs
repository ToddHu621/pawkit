//! 独立无边框置顶桌面贴图窗口管理器（`PawkitPinWindow`）。
//!
//! 功能特性：
//! - 每张贴图为独立轻量 `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` 原生窗口，带柔和投影与翠绿/琥珀细描边；
//! - 左键自由拖拽、滚轮以鼠标所在点为中心平滑缩放（`25% ~ 400%`，始终从原始高清图像重采样，反复缩放零画质损失）；
//! - `Ctrl + 滚轮` 调整不透明度（`20% ~ 100%`）；双击或按 `Esc` 快速关闭；
//! - 右键原生菜单支持：复制图像、另存为、放入毛线球文件架、重置大小与透明度、锁定鼠标穿透、关闭当前/全部贴图；
//! - 原子维护全局存活贴图数量，实时驱动百宝袋「小工具 -> 截图」图标右上角的数量角标与一键解锁/闪烁/全关管理。

use super::capture::PixelRect;
use super::clipboard_out::{
    copy_rgba_to_clipboard, prompt_save_screenshot_dialog, save_rgba_to_path,
    save_rgba_to_staging_shelf_dir,
};
use super::ScreenshotEvent;
use image::RgbaImage;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc::Sender, Arc, Mutex, OnceLock};

static ACTIVE_PIN_COUNT: AtomicUsize = AtomicUsize::new(0);
static NEXT_PIN_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct PinHandle {
    pub id: u64,
    pub hwnd: isize,
    pub base_w: u32,
    pub base_h: u32,
}

fn pin_registry() -> &'static Mutex<Vec<PinHandle>> {
    static REG: OnceLock<Mutex<Vec<PinHandle>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Vec::new()))
}

/// 当前桌面上存活的贴图窗口数量（零锁原子读取，供每帧 UI 角标渲染使用）。
pub fn active_pin_count() -> usize {
    ACTIVE_PIN_COUNT.load(Ordering::Relaxed)
}

/// 获取当前存活的贴图摘要列表。
pub fn list_active_pins() -> Vec<PinHandle> {
    pin_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[cfg(windows)]
const WM_PIN_CLOSE_ALL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 41;
#[cfg(windows)]
const WM_PIN_UNLOCK_FLASH: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 42;

/// 一键关闭桌面上所有贴图窗口。
pub fn close_all_pins() {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let handles = list_active_pins();
        for h in handles {
            unsafe {
                let _ = PostMessageW(HWND(h.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// 解除所有贴图的「鼠标穿透锁定」并闪烁翠绿边框定位（防止用户开启穿透后找不到关闭入口）。
pub fn unlock_and_flash_all_pins() {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let handles = list_active_pins();
        for h in handles {
            unsafe {
                let _ = PostMessageW(
                    HWND(h.hwnd as *mut _),
                    WM_PIN_UNLOCK_FLASH,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

/// 在屏幕原选区位置生成一张独立置顶桌面贴图窗。
pub fn spawn_pin_window(
    image: RgbaImage,
    initial_rect: PixelRect,
    event_tx: Sender<ScreenshotEvent>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
) -> bool {
    if image.width() < 2 || image.height() < 2 {
        return false;
    }
    #[cfg(windows)]
    {
        let id = NEXT_PIN_ID.fetch_add(1, Ordering::Relaxed);
        std::thread::Builder::new()
            .name(format!("pawkit-pin-{id}"))
            .spawn(move || {
                win_pin::run_pin_window(id, image, initial_rect, event_tx, wake_ui);
            })
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (initial_rect, event_tx, wake_ui);
        false
    }
}

#[cfg(windows)]
mod win_pin {
    use super::*;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, DIB_RGB_COLORS, GetDC,
        ReleaseDC, SelectObject,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
        VK_C, VK_CONTROL, VK_ESCAPE, VK_S,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    const SHADOW_PAD: i32 = 8;
    const TIMER_FLASH: usize = 0x701;
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

    const CMD_COPY: u32 = 2001;
    const CMD_SAVE: u32 = 2002;
    const CMD_SHELF: u32 = 2003;
    const CMD_RESET: u32 = 2004;
    const CMD_CLICK_THROUGH: u32 = 2005;
    const CMD_CLOSE: u32 = 2006;
    const CMD_CLOSE_ALL: u32 = 2007;

    struct PinState {
        base_img: RgbaImage,
        win_x: i32,
        win_y: i32,
        scale: f32,
        opacity: u8,
        hovered: bool,
        click_through: bool,
        flash_ticks: u8,
        dragging: bool,
        drag_start_cursor: (i32, i32),
        drag_start_pos: (i32, i32),
        event_tx: Sender<ScreenshotEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync>,
    }

    impl PinState {
        fn content_size(&self) -> (u32, u32) {
            let w = ((self.base_img.width() as f32 * self.scale).round() as u32).clamp(24, 8192);
            let h = ((self.base_img.height() as f32 * self.scale).round() as u32).clamp(24, 8192);
            (w, h)
        }

        fn total_window_size(&self) -> (i32, i32) {
            let (cw, ch) = self.content_size();
            (cw as i32 + SHADOW_PAD * 2, ch as i32 + SHADOW_PAD * 2)
        }
    }

    pub(super) fn run_pin_window(
        id: u64,
        image: RgbaImage,
        initial_rect: PixelRect,
        event_tx: Sender<ScreenshotEvent>,
        wake_ui: Arc<dyn Fn() + Send + Sync>,
    ) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let Ok(module) = GetModuleHandleW(None) else {
                return;
            };
            let hinst = HINSTANCE(module.0);
            let class_name = w!("PawkitPinWindow");
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(pin_wndproc),
                hInstance: hinst,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let base_w = image.width();
            let base_h = image.height();
            let win_x = initial_rect.left - SHADOW_PAD;
            let win_y = initial_rect.top - SHADOW_PAD;
            let total_w = base_w as i32 + SHADOW_PAD * 2;
            let total_h = base_h as i32 + SHADOW_PAD * 2;

            let state = Box::new(PinState {
                base_img: image,
                win_x,
                win_y,
                scale: 1.0,
                opacity: 255,
                hovered: false,
                click_through: false,
                flash_ticks: 0,
                dragging: false,
                drag_start_cursor: (0, 0),
                drag_start_pos: (win_x, win_y),
                event_tx,
                wake_ui: wake_ui.clone(),
            });
            let state_ptr = Box::into_raw(state);

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name,
                w!("小兜贴图"),
                WS_POPUP,
                win_x,
                win_y,
                total_w,
                total_h,
                None,
                None,
                hinst,
                None,
            ) else {
                drop(Box::from_raw(state_ptr));
                return;
            };

            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            register_pin_handle(PinHandle {
                id,
                hwnd: hwnd.0 as isize,
                base_w,
                base_h,
            });
            (wake_ui)();

            present_pin_layered(hwnd, &*state_ptr);
            let _ = ShowWindow(hwnd, SW_SHOW);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            unregister_pin_handle(id);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let st = Box::from_raw(state_ptr);
            (st.wake_ui)();
        }
    }

    fn register_pin_handle(handle: PinHandle) {
        let mut g = pin_registry().lock().unwrap_or_else(|e| e.into_inner());
        g.push(handle);
        ACTIVE_PIN_COUNT.store(g.len(), Ordering::Relaxed);
    }

    fn unregister_pin_handle(id: u64) {
        let mut g = pin_registry().lock().unwrap_or_else(|e| e.into_inner());
        g.retain(|h| h.id != id);
        ACTIVE_PIN_COUNT.store(g.len(), Ordering::Relaxed);
    }

    unsafe fn set_pin_click_through(hwnd: HWND, st: &mut PinState, enabled: bool) {
        st.click_through = enabled;
        let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if enabled {
            ex |= WS_EX_TRANSPARENT.0;
        } else {
            ex &= !WS_EX_TRANSPARENT.0;
        }
        let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        present_pin_layered(hwnd, st);
    }

    unsafe fn present_pin_layered(hwnd: HWND, st: &PinState) {
        let (cw, ch) = st.content_size();
        let (tw, th) = st.total_window_size();
        if tw <= 0 || th <= 0 {
            return;
        }

        let scaled = if cw == st.base_img.width() && ch == st.base_img.height() {
            st.base_img.clone()
        } else {
            image::imageops::resize(
                &st.base_img,
                cw,
                ch,
                image::imageops::FilterType::Triangle,
            )
        };

        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw,
                biHeight: -th,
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
            return;
        };
        if dib.is_invalid() || bits.is_null() {
            if !dib.is_invalid() {
                let _ = DeleteObject(dib);
            }
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return;
        }

        let buf = std::slice::from_raw_parts_mut(bits as *mut u8, (tw as usize) * (th as usize) * 4);
        buf.fill(0);

        let pad = SHADOW_PAD;
        let op = u32::from(st.opacity);

        // 1. 绘制柔和外围环境阴影
        for y in 0..th {
            for x in 0..tw {
                let in_content = x >= pad && x < pad + cw as i32 && y >= pad && y < pad + ch as i32;
                if in_content {
                    continue;
                }
                let dx = if x < pad {
                    pad - x
                } else if x >= pad + cw as i32 {
                    x - (pad + cw as i32 - 1)
                } else {
                    0
                };
                let dy = if y < pad {
                    (pad - y) + 1
                } else if y >= pad + ch as i32 {
                    (y - (pad + ch as i32 - 1)).saturating_sub(1)
                } else {
                    0
                };
                let dist = ((dx * dx + dy * dy) as f32).sqrt();
                if dist < pad as f32 {
                    let falloff = (1.0 - dist / (pad as f32)).powi(2);
                    let sa = ((68.0 * falloff) as u32 * op) / 255;
                    let idx = ((y as usize) * (tw as usize) + (x as usize)) * 4;
                    buf[idx + 3] = sa as u8;
                }
            }
        }

        // 2. 写入贴图正文像素（预乘 Alpha BGRA）
        for y in 0..ch {
            let dst_y = (y as i32 + pad) as usize;
            for x in 0..cw {
                let dst_x = (x as i32 + pad) as usize;
                let p = scaled.get_pixel(x, y).0;
                let a = (u32::from(p[3]) * op) / 255;
                let idx = (dst_y * (tw as usize) + dst_x) * 4;
                buf[idx] = ((u32::from(p[2]) * a) / 255) as u8;
                buf[idx + 1] = ((u32::from(p[1]) * a) / 255) as u8;
                buf[idx + 2] = ((u32::from(p[0]) * a) / 255) as u8;
                buf[idx + 3] = a as u8;
            }
        }

        // 3. 精致 1.5px 状态描边：闪烁态亮翠绿、穿透锁定态琥珀色、悬停态柔和翠绿、静息态微透白边
        let border_rgba = if st.flash_ticks % 2 == 1 {
            [0x22u8, 0xC5, 0x5E, 255]
        } else if st.click_through {
            [0xF5, 0x9E, 0x0B, 210]
        } else if st.hovered {
            [0x22, 0xC5, 0x5E, 230]
        } else {
            [0xFF, 0xFF, 0xFF, 145]
        };
        let ba = (u32::from(border_rgba[3]) * op) / 255;
        let put_border = |buf: &mut [u8], bx: i32, by: i32| {
            if bx >= 0 && bx < tw && by >= 0 && by < th {
                let idx = ((by as usize) * (tw as usize) + (bx as usize)) * 4;
                buf[idx] = ((u32::from(border_rgba[2]) * ba) / 255) as u8;
                buf[idx + 1] = ((u32::from(border_rgba[1]) * ba) / 255) as u8;
                buf[idx + 2] = ((u32::from(border_rgba[0]) * ba) / 255) as u8;
                buf[idx + 3] = ba as u8;
            }
        };
        let l = pad - 1;
        let t = pad - 1;
        let r = pad + cw as i32;
        let b = pad + ch as i32;
        for x in l..=r {
            put_border(buf, x, t);
            put_border(buf, x, b);
        }
        for y in t..=b {
            put_border(buf, l, y);
            put_border(buf, r, y);
        }

        let old = SelectObject(mem_dc, dib);
        let pt_dst = POINT {
            x: st.win_x,
            y: st.win_y,
        };
        let size = SIZE { cx: tw, cy: th };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            screen_dc,
            Some(&pt_dst),
            Some(&size),
            mem_dc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );

        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }

    unsafe fn show_pin_context_menu(hwnd: HWND, st: &mut PinState) {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let add_item = |id: u32, text: &str, checked: bool| {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let flags = if checked {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(wide.as_ptr()));
        };

        let pct = (st.scale * 100.0).round() as i32;
        let op_pct = ((u32::from(st.opacity) * 100) / 255) as i32;
        add_item(CMD_COPY, "复制图像\tCtrl+C", false);
        add_item(CMD_SAVE, "另存为…\tCtrl+S", false);
        add_item(CMD_SHELF, "放入毛线球文件架", false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add_item(
            CMD_RESET,
            &format!("重置缩放与透明度 ({pct}% · {op_pct}%)"),
            false,
        );
        add_item(
            CMD_CLICK_THROUGH,
            "锁定并鼠标穿透（可在小工具面板解锁）",
            st.click_through,
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add_item(CMD_CLOSE, "关闭此贴图\tEsc / 双击", false);
        if active_pin_count() > 1 {
            add_item(CMD_CLOSE_ALL, "关闭全部贴图", false);
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        )
        .0 as u32;
        let _ = DestroyMenu(menu);

        match cmd {
            CMD_COPY => {
                if copy_rgba_to_clipboard(&st.base_img).is_ok() {
                    let _ = st.event_tx.send(ScreenshotEvent::CopiedToClipboard {
                        width: st.base_img.width(),
                        height: st.base_img.height(),
                        auto_saved: None,
                    });
                    (st.wake_ui)();
                }
            }
            CMD_SAVE => {
                if let Some(path) = prompt_save_screenshot_dialog(Some(hwnd.0 as isize)) {
                    if let Ok(saved) = save_rgba_to_path(&st.base_img, &path) {
                        let _ = st.event_tx.send(ScreenshotEvent::SavedToFile(saved));
                        (st.wake_ui)();
                    }
                }
            }
            CMD_SHELF => {
                if let Ok(staged) = save_rgba_to_staging_shelf_dir(&st.base_img) {
                    let _ = st.event_tx.send(ScreenshotEvent::AddToShelf(staged));
                    (st.wake_ui)();
                }
            }
            CMD_RESET => {
                st.scale = 1.0;
                st.opacity = 255;
                present_pin_layered(hwnd, st);
            }
            CMD_CLICK_THROUGH => {
                let next = !st.click_through;
                set_pin_click_through(hwnd, st, next);
                if next {
                    let _ = st.event_tx.send(ScreenshotEvent::Notice {
                        title: "贴图已开启鼠标穿透".into(),
                        body: "可在百宝袋「小工具 -> 截图」中一键解除穿透".into(),
                    });
                    (st.wake_ui)();
                }
            }
            CMD_CLOSE => {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            CMD_CLOSE_ALL => {
                close_all_pins();
            }
            _ => {}
        }
    }

    unsafe extern "system" fn pin_wndproc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PinState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let st = &mut *ptr;

        match msg {
            WM_SETCURSOR => {
                let hit_area = (lp.0 as u32) & 0xFFFF;
                if hit_area != HTCLIENT {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                let icon = if st.dragging { IDC_SIZEALL } else { IDC_ARROW };
                if let Ok(cur) = LoadCursorW(None, icon) {
                    let _ = SetCursor(cur);
                }
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                if !st.hovered {
                    st.hovered = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    present_pin_layered(hwnd, st);
                }
                if st.dragging {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        st.win_x = st.drag_start_pos.0 + (pt.x - st.drag_start_cursor.0);
                        st.win_y = st.drag_start_pos.1 + (pt.y - st.drag_start_cursor.1);
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            st.win_x,
                            st.win_y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                if st.hovered {
                    st.hovered = false;
                    present_pin_layered(hwnd, st);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let _ = SetForegroundWindow(hwnd);
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    st.dragging = true;
                    st.drag_start_cursor = (pt.x, pt.y);
                    st.drag_start_pos = (st.win_x, st.win_y);
                    let _ = SetCapture(hwnd);
                    if let Ok(cur) = LoadCursorW(None, IDC_SIZEALL) {
                        let _ = SetCursor(cur);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if st.dragging {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    if let Ok(cur) = LoadCursorW(None, IDC_ARROW) {
                        let _ = SetCursor(cur);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                show_pin_context_menu(hwnd, st);
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as i16;
                let ctrl_held = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                if ctrl_held {
                    let step = if delta > 0 { 18i32 } else { -18i32 };
                    st.opacity = (i32::from(st.opacity) + step).clamp(52, 255) as u8;
                    present_pin_layered(hwnd, st);
                } else {
                    let old_scale = st.scale;
                    let factor = if delta > 0 { 1.10f32 } else { 1.0 / 1.10f32 };
                    let next_scale = (old_scale * factor).clamp(0.25, 4.0);
                    if (next_scale - old_scale).abs() > 0.001 {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let rel_x = (pt.x - (st.win_x + SHADOW_PAD)) as f32;
                        let rel_y = (pt.y - (st.win_y + SHADOW_PAD)) as f32;
                        let ratio = next_scale / old_scale;
                        st.win_x = (pt.x as f32 - rel_x * ratio).round() as i32 - SHADOW_PAD;
                        st.win_y = (pt.y as f32 - rel_y * ratio).round() as i32 - SHADOW_PAD;
                        st.scale = next_scale;
                        present_pin_layered(hwnd, st);
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wp.0 as u16;
                let ctrl_held = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                if vk == VK_ESCAPE.0 {
                    let _ = DestroyWindow(hwnd);
                } else if ctrl_held && vk == VK_C.0 {
                    if copy_rgba_to_clipboard(&st.base_img).is_ok() {
                        let _ = st.event_tx.send(ScreenshotEvent::CopiedToClipboard {
                            width: st.base_img.width(),
                            height: st.base_img.height(),
                            auto_saved: None,
                        });
                        (st.wake_ui)();
                    }
                } else if ctrl_held && vk == VK_S.0 {
                    if let Some(path) = prompt_save_screenshot_dialog(Some(hwnd.0 as isize)) {
                        if let Ok(saved) = save_rgba_to_path(&st.base_img, &path) {
                            let _ = st.event_tx.send(ScreenshotEvent::SavedToFile(saved));
                            (st.wake_ui)();
                        }
                    }
                }
                LRESULT(0)
            }
            WM_PIN_UNLOCK_FLASH => {
                if st.click_through {
                    set_pin_click_through(hwnd, st, false);
                }
                st.flash_ticks = 6;
                let _ = SetTimer(hwnd, TIMER_FLASH, 140, None);
                present_pin_layered(hwnd, st);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_FLASH => {
                if st.flash_ticks > 0 {
                    st.flash_ticks -= 1;
                    present_pin_layered(hwnd, st);
                } else {
                    let _ = KillTimer(hwnd, TIMER_FLASH);
                }
                LRESULT(0)
            }
            WM_PIN_CLOSE_ALL | WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(hwnd, TIMER_FLASH);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
