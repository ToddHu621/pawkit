//! 独立透明窗口绘制猫咪瞄准覆盖层。

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

fn aim_overlay_class_name() -> Vec<u16> {
    "PawkitPawAimOverlayLayeredWnd\0".encode_utf16().collect()
}

unsafe extern "system" fn aim_overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn ensure_aim_overlay_class() -> bool {
    use std::sync::OnceLock;
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls_name = aim_overlay_class_name();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(aim_overlay_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: windows::core::PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc) != 0 || windows::Win32::Foundation::GetLastError().0 == 1410
    })
}

#[inline]
fn blend_premul_pixel(
    buf: &mut [u32],
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    r: u8,
    g: u8,
    b: u8,
    cov: f32,
) {
    if x < 0 || y < 0 || x >= w || y >= h || cov <= 0.002 {
        return;
    }
    let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u32;
    if a == 0 {
        return;
    }
    let idx = (y * w + x) as usize;
    let dst = buf[idx];
    let da = (dst >> 24) & 0xFF;
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;

    let sr = ((r as u32) * a + 127) / 255;
    let sg = ((g as u32) * a + 127) / 255;
    let sb = ((b as u32) * a + 127) / 255;
    let inv = 255 - a;

    let out_a = (a + (da * inv + 127) / 255).min(255);
    let out_r = (sr + (dr * inv + 127) / 255).min(255);
    let out_g = (sg + (dg * inv + 127) / 255).min(255);
    let out_b = (sb + (db * inv + 127) / 255).min(255);
    buf[idx] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
}

fn raster_aa_circle_fill(
    buf: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    rgb: [u8; 3],
    alpha: f32,
) {
    let x0 = ((cx - radius - 1.5).floor() as i32).max(0);
    let y0 = ((cy - radius - 1.5).floor() as i32).max(0);
    let x1 = ((cx + radius + 1.5).ceil() as i32).min(w - 1);
    let y1 = ((cy + radius + 1.5).ceil() as i32).min(h - 1);
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.65 - dist).clamp(0.0, 1.0) * alpha;
            if cov > 0.002 {
                blend_premul_pixel(buf, w, h, x, y, rgb[0], rgb[1], rgb[2], cov);
            }
        }
    }
}

fn raster_aa_ring(
    buf: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_w: f32,
    rgb: [u8; 3],
    alpha: f32,
) {
    let half_s = stroke_w * 0.5;
    let x0 = ((cx - radius - half_s - 1.5).floor() as i32).max(0);
    let y0 = ((cy - radius - half_s - 1.5).floor() as i32).max(0);
    let x1 = ((cx + radius + half_s + 1.5).ceil() as i32).min(w - 1);
    let y1 = ((cy + radius + half_s + 1.5).ceil() as i32).min(h - 1);
    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            let dist = ((dx * dx + dy * dy).sqrt() - radius).abs();
            let cov = (half_s + 0.65 - dist).clamp(0.0, 1.0) * alpha;
            if cov > 0.002 {
                blend_premul_pixel(buf, w, h, x, y, rgb[0], rgb[1], rgb[2], cov);
            }
        }
    }
}

fn raster_aa_segment(
    buf: &mut [u32],
    w: i32,
    h: i32,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    stroke_w: f32,
    rgb: [u8; 3],
    alpha: f32,
) {
    let half_s = stroke_w * 0.5;
    let vx = bx - ax;
    let vy = by - ay;
    let len_sq = vx * vx + vy * vy;
    let x0 = ((ax.min(bx) - half_s - 1.5).floor() as i32).max(0);
    let y0 = ((ay.min(by) - half_s - 1.5).floor() as i32).max(0);
    let x1 = ((ax.max(bx) + half_s + 1.5).ceil() as i32).min(w - 1);
    let y1 = ((ay.max(by) + half_s + 1.5).ceil() as i32).min(h - 1);
    for y in y0..=y1 {
        let py = y as f32 + 0.5;
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let t = if len_sq > 1e-4 {
                (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let dx = px - (ax + vx * t);
            let dy = py - (ay + vy * t);
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (half_s + 0.65 - dist).clamp(0.0, 1.0) * alpha;
            if cov > 0.002 {
                blend_premul_pixel(buf, w, h, x, y, rgb[0], rgb[1], rgb[2], cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_aa_rounded_rect(
    buf: &mut [u32],
    w: i32,
    h: i32,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    radius: f32,
    fill_rgb: [u8; 3],
    fill_alpha: f32,
    stroke_w: f32,
    stroke_rgb: [u8; 3],
    stroke_alpha: f32,
) {
    if max_x <= min_x || max_y <= min_y {
        return;
    }
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let hx = ((max_x - min_x) * 0.5).max(0.5);
    let hy = ((max_y - min_y) * 0.5).max(0.5);
    let r = radius.clamp(0.0, hx.min(hy));
    let bx = hx - r;
    let by = hy - r;
    let half_s = stroke_w.max(0.0) * 0.5;
    let pad = half_s + 2.0;

    let x0 = ((min_x - pad).floor() as i32).max(0);
    let y0 = ((min_y - pad).floor() as i32).max(0);
    let x1 = ((max_x + pad).ceil() as i32).min(w - 1);
    let y1 = ((max_y + pad).ceil() as i32).min(h - 1);

    for y in y0..=y1 {
        let py = y as f32 + 0.5;
        let qy = (py - cy).abs() - by;
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - bx;
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let inside = qx.max(qy).min(0.0);
            let sdf = outside + inside - r;

            if fill_alpha > 0.002 {
                let fill_cov = (0.65 - sdf).clamp(0.0, 1.0) * fill_alpha;
                if fill_cov > 0.002 {
                    blend_premul_pixel(
                        buf,
                        w,
                        h,
                        x,
                        y,
                        fill_rgb[0],
                        fill_rgb[1],
                        fill_rgb[2],
                        fill_cov,
                    );
                }
            }
            if stroke_alpha > 0.002 && stroke_w > 0.0 {
                let stroke_cov = (half_s + 0.65 - sdf.abs()).clamp(0.0, 1.0) * stroke_alpha;
                if stroke_cov > 0.002 {
                    blend_premul_pixel(
                        buf,
                        w,
                        h,
                        x,
                        y,
                        stroke_rgb[0],
                        stroke_rgb[1],
                        stroke_rgb[2],
                        stroke_cov,
                    );
                }
            }
        }
    }
}

/// 原生纯 Win32 分层点击穿透叠加层：用 `CreateDIBSection + UpdateLayeredWindow` 在百宝球局部脏矩形内绘制抗锯齿弹弓线与预览轨迹，
/// 彻底零 OpenGL 上下文创建、零焦点抢占、零鼠标消息阻塞。
pub struct AimOverlayStage {
    hwnd: Option<HWND>,
    hdc_mem: Option<HDC>,
    hbmp: Option<HBITMAP>,
    old_obj: Option<HGDIOBJ>,
    bits: *mut u32,
    buf_w: i32,
    buf_h: i32,
    visible: bool,
    applied_topmost: Option<bool>,
}

impl Default for AimOverlayStage {
    fn default() -> Self {
        Self {
            hwnd: None,
            hdc_mem: None,
            hbmp: None,
            old_obj: None,
            bits: std::ptr::null_mut(),
            buf_w: 0,
            buf_h: 0,
            visible: false,
            applied_topmost: None,
        }
    }
}

impl AimOverlayStage {
    pub fn has_hwnd(&self) -> bool {
        self.hwnd.is_some()
    }

    pub fn hwnd(&self) -> Option<HWND> {
        self.hwnd
    }

    fn release_dib(&mut self) {
        unsafe {
            if let (Some(hdc), Some(old)) = (self.hdc_mem, self.old_obj.take()) {
                let _ = SelectObject(hdc, old);
            }
            if let Some(bmp) = self.hbmp.take() {
                let _ = DeleteObject(bmp);
            }
            if let Some(hdc) = self.hdc_mem.take() {
                let _ = DeleteDC(hdc);
            }
        }
        self.bits = std::ptr::null_mut();
        self.buf_w = 0;
        self.buf_h = 0;
    }

    pub fn hide(&mut self) {
        if self.visible {
            if let Some(hwnd) = self.hwnd {
                unsafe {
                    if IsWindow(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                }
            }
            self.visible = false;
        }
    }

    pub fn detach(&mut self) {
        self.hide();
        self.release_dib();
        if let Some(hwnd) = self.hwnd.take() {
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
        self.applied_topmost = None;
    }

    fn ensure_window(&mut self, topmost: bool) -> Option<HWND> {
        unsafe {
            if let Some(h) = self.hwnd {
                if IsWindow(h).as_bool() {
                    return Some(h);
                }
                self.hwnd = None;
            }
            if !ensure_aim_overlay_class() {
                return None;
            }
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cls_name = aim_overlay_class_name();
            let title: Vec<u16> = "PawkitPawAimOverlay\0".encode_utf16().collect();
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | if topmost {
                    WS_EX_TOPMOST
                } else {
                    WINDOW_EX_STYLE(0)
                };
            let hwnd = CreateWindowExW(
                ex_style,
                windows::core::PCWSTR(cls_name.as_ptr()),
                windows::core::PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;
            self.hwnd = Some(hwnd);
            self.applied_topmost = Some(topmost);
            Some(hwnd)
        }
    }

    fn ensure_dib(&mut self, req_w: i32, req_h: i32) -> bool {
        if !self.bits.is_null() && self.buf_w >= req_w && self.buf_h >= req_h {
            return true;
        }
        let need_w = ((req_w.max(1) + 63) & !63).max(self.buf_w);
        let need_h = ((req_h.max(1) + 63) & !63).max(self.buf_h);
        self.release_dib();
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.0.is_null() {
                ReleaseDC(None, screen_dc);
                return false;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: need_w,
                    biHeight: -need_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(hbmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return false;
            };
            ReleaseDC(None, screen_dc);
            if bits_ptr.is_null() {
                let _ = DeleteObject(hbmp);
                let _ = DeleteDC(mem_dc);
                return false;
            }
            let old = SelectObject(mem_dc, hbmp);
            if old.0.is_null() {
                let _ = DeleteObject(hbmp);
                let _ = DeleteDC(mem_dc);
                return false;
            }
            self.hdc_mem = Some(mem_dc);
            self.hbmp = Some(hbmp);
            self.old_obj = Some(old);
            self.bits = bits_ptr as *mut u32;
            self.buf_w = need_w;
            self.buf_h = need_h;
            true
        }
    }

    pub fn render(
        &mut self,
        snap: &crate::shell::paw_physics::AimOverlaySnapshot,
        reduce_motion: bool,
        topmost: bool,
    ) {
        let wa = snap.monitor.work_area;
        let ppp = snap.ppp.clamp(0.25, 4.0);
        let to_screen_px = |p: eframe::egui::Pos2| -> (f32, f32) {
            (wa.0 as f32 + p.x * ppp, wa.1 as f32 + p.y * ppp)
        };
        let (ax, ay) = to_screen_px(snap.anchor_pt);
        let (px, py) = to_screen_px(snap.pull_pt);

        let mut min_x = ax.min(px);
        let mut min_y = ay.min(py);
        let mut max_x = ax.max(px);
        let mut max_y = ay.max(py);
        let mut clamp_bounds = wa;
        let dock_slot = if snap.canceled_zone {
            None
        } else {
            snap.taskbar_dock_preview
        };
        if !snap.canceled_zone {
            for &pt in &snap.trajectory_pts {
                let (tx, ty) = to_screen_px(pt);
                min_x = min_x.min(tx);
                min_y = min_y.min(ty);
                max_x = max_x.max(tx);
                max_y = max_y.max(ty);
            }
            if let Some(slot) = dock_slot {
                let (sl, st, sr, sb) = slot.slot_rect_px;
                let glow_pad = (6.0 * ppp).ceil() as i32;
                min_x = min_x.min(sl as f32);
                min_y = min_y.min(st as f32);
                max_x = max_x.max(sr as f32);
                max_y = max_y.max(sb as f32);
                clamp_bounds = (
                    clamp_bounds.0.min(sl - glow_pad),
                    clamp_bounds.1.min(st - glow_pad),
                    clamp_bounds.2.max(sr + glow_pad),
                    clamp_bounds.3.max(sb + glow_pad),
                );
            }
        }
        let pad = (22.0 * ppp).ceil();
        let rx0 = ((min_x - pad).floor() as i32).max(clamp_bounds.0);
        let ry0 = ((min_y - pad).floor() as i32).max(clamp_bounds.1);
        let rx1 = ((max_x + pad).ceil() as i32).min(clamp_bounds.2);
        let ry1 = ((max_y + pad).ceil() as i32).min(clamp_bounds.3);
        let w_px = (rx1 - rx0).max(2);
        let h_px = (ry1 - ry0).max(2);

        let Some(hwnd) = self.ensure_window(topmost) else {
            return;
        };
        if !self.ensure_dib(w_px, h_px) {
            return;
        }
        // A dirty rectangle may use just part of the DIB. Its rows still
        // advance by the allocated bitmap width.
        let stride = self.buf_w;
        let buf_len = (stride as usize) * (h_px as usize);
        let slice = unsafe { std::slice::from_raw_parts_mut(self.bits, buf_len) };
        slice.fill(0);

        let lx0 = rx0 as f32;
        let ly0 = ry0 as f32;
        let lax = ax - lx0;
        let lay = ay - ly0;
        let lpx = px - lx0;
        let lpy = py - ly0;

        let band_rgb: [u8; 3] = if snap.canceled_zone {
            [146, 134, 122]
        } else {
            [214, 128, 54]
        };
        let dx = lpx - lax;
        let dy = lpy - lay;
        let dist = (dx * dx + dy * dy).sqrt();
        let (perpx, perpy) = if dist > 1.0 {
            ((-dy / dist) * 7.5 * ppp, (dx / dist) * 7.5 * ppp)
        } else {
            (6.0 * ppp, 0.0)
        };

        raster_aa_ring(
            slice,
            stride,
            h_px,
            lax,
            lay,
            6.2 * ppp,
            1.8 * ppp,
            band_rgb,
            0.92,
        );
        raster_aa_segment(
            slice,
            stride,
            h_px,
            lax + perpx,
            lay + perpy,
            lpx,
            lpy,
            2.2 * ppp,
            band_rgb,
            0.90,
        );
        raster_aa_segment(
            slice,
            stride,
            h_px,
            lax - perpx,
            lay - perpy,
            lpx,
            lpy,
            2.2 * ppp,
            band_rgb,
            0.90,
        );

        let clear_r = 21.0 * ppp;
        if !snap.canceled_zone && !snap.trajectory_pts.is_empty() {
            let count = snap.trajectory_pts.len().max(1) as f32;
            let dot_rgb: [u8; 3] = if dock_slot.is_some() {
                [108, 212, 162]
            } else {
                [118, 166, 114]
            };
            for (i, &pt) in snap.trajectory_pts.iter().enumerate() {
                let (sx, sy) = to_screen_px(pt);
                let ltx = sx - lx0;
                let lty = sy - ly0;
                let d_ball = ((ltx - lpx).powi(2) + (lty - lpy).powi(2)).sqrt();
                if d_ball <= clear_r {
                    continue;
                }
                let fade = 1.0 - (i as f32 / count) * 0.72;
                let r = if reduce_motion {
                    2.5 * ppp
                } else {
                    (3.1 * fade + 1.2) * ppp
                };
                raster_aa_circle_fill(
                    slice,
                    stride,
                    h_px,
                    ltx,
                    lty,
                    r,
                    dot_rgb,
                    0.85 * fade,
                );
            }
        }

        if let Some(slot) = dock_slot {
            let (sl, st, sr, sb) = slot.slot_rect_px;
            let lsl = sl as f32 - lx0;
            let lst = st as f32 - ly0;
            let lsr = sr as f32 - lx0;
            let lsb = sb as f32 - ly0;
            let slot_r = ((lsb - lst) * 0.5).max(4.0 * ppp);
            let lscx = (lsl + lsr) * 0.5;
            let lscy = (lst + lsb) * 0.5;

            // 外圈柔和薄荷青辉光 + 半透明胶囊停靠目标槽位
            raster_aa_rounded_rect(
                slice,
                stride,
                h_px,
                lsl - 1.5 * ppp,
                lst - 1.5 * ppp,
                lsr + 1.5 * ppp,
                lsb + 1.5 * ppp,
                slot_r + 1.5 * ppp,
                [0, 0, 0],
                0.0,
                4.6 * ppp,
                [98, 232, 174],
                0.28,
            );
            raster_aa_rounded_rect(
                slice,
                stride,
                h_px,
                lsl,
                lst,
                lsr,
                lsb,
                slot_r,
                [76, 206, 152],
                0.28,
                2.0 * ppp,
                [142, 246, 198],
                0.94,
            );
            raster_aa_circle_fill(
                slice,
                stride,
                h_px,
                lscx,
                lscy,
                3.0 * ppp,
                [172, 252, 214],
                0.86,
            );

            // 从轨迹末端平滑过渡 2 颗引导圆点进入任务栏目标槽位中心
            if let Some(&last_pt) = snap.trajectory_pts.last() {
                let (ex, ey) = to_screen_px(last_pt);
                let lex = ex - lx0;
                let ley = ey - ly0;
                let seg_dist = ((lscx - lex).powi(2) + (lscy - ley).powi(2)).sqrt();
                if seg_dist > 6.0 * ppp {
                    for &(t, r_scale, alpha) in &[(0.42_f32, 2.5_f32, 0.82_f32), (0.78, 2.2, 0.90)] {
                        let gx = lex + (lscx - lex) * t;
                        let gy = ley + (lscy - ley) * t;
                        let d_ball = ((gx - lpx).powi(2) + (gy - lpy).powi(2)).sqrt();
                        if d_ball > clear_r {
                            raster_aa_circle_fill(
                                slice,
                                stride,
                                h_px,
                                gx,
                                gy,
                                r_scale * ppp,
                                [134, 240, 192],
                                alpha,
                            );
                        }
                    }
                }
            }
        }

        unsafe {
            let dst_pt = POINT { x: rx0, y: ry0 };
            let src_pt = POINT { x: 0, y: 0 };
            let wnd_sz = SIZE { cx: w_px, cy: h_px };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            if let Some(mem_dc) = self.hdc_mem {
                let _ = UpdateLayeredWindow(
                    hwnd,
                    None,
                    Some(&dst_pt),
                    Some(&wnd_sz),
                    mem_dc,
                    Some(&src_pt),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
            let force_z = self.applied_topmost != Some(topmost);
            if force_z || !self.visible {
                self.applied_topmost = Some(topmost);
                let z = if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(
                    hwnd,
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            if !self.visible {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
                self.visible = true;
            }
            if dock_slot.is_some() || topmost {
                let _ = super::ensure_topmost_if_buried(hwnd, dock_slot.is_some());
            }
        }
    }
}

impl Drop for AimOverlayStage {
    fn drop(&mut self) {
        self.detach();
    }
}
