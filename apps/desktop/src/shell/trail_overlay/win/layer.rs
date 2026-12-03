use super::geometry::Rect;
use super::*;
use std::{ffi::c_void, ptr::NonNull, sync::OnceLock};
use windows::Win32::Foundation::{COLORREF, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

const CLASS: windows::core::PCWSTR = windows::core::w!("PawkitTrailDecoration");
#[cfg(test)]
thread_local! { pub(super) static UPLOADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as i32 as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
fn ensure_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as _,
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpfnWndProc: Some(proc),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class) != 0 || windows::Win32::Foundation::GetLastError().0 == 1410
    })
}
struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: NonNull<u32>,
    width: i32,
    height: i32,
}
impl Bitmap {
    fn new(w: i32, h: i32) -> Option<Self> {
        let width = (w + 31) & !31;
        let height = (h + 15) & !15;
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.0.is_null() {
                return None;
            }
            let header = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut addr: *mut c_void = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(dc, &header, DIB_RGB_COLORS, &mut addr, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            let Some(bits) = NonNull::new(addr.cast()) else {
                let _ = DeleteObject(bitmap);
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap);
            if old.0.is_null() || old.0 as isize == -1 {
                let _ = DeleteObject(bitmap);
                let _ = DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                old,
                bits,
                width,
                height,
            })
        }
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Key {
    pub revision: u64,
    pub relative: Rect,
    pub dpi: u32,
    pub dark: bool,
    pub reduced: bool,
    pub masks: Vec<Rect>,
}
pub(super) struct Layer {
    hwnd: HWND,
    bitmap: Option<Bitmap>,
    pub key: Option<Key>,
    pub animated: bool,
    pub visible: bool,
    pub location: Option<Rect>,
}
impl Layer {
    pub fn new() -> Option<Self> {
        if !ensure_class() {
            return None;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                CLASS,
                CLASS,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                GetModuleHandleW(None).ok()?,
                None,
            )
            .ok()?
        };
        Some(Self {
            hwnd,
            bitmap: None,
            key: None,
            animated: false,
            visible: false,
            location: None,
        })
    }
    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }
    pub fn position(&mut self, box_: Rect, anchor: HWND, reorder: bool) {
        unsafe {
            let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSIZE;
            if self
                .location
                .is_some_and(|r| r[0] == box_[0] && r[1] == box_[1])
            {
                flags |= SWP_NOMOVE;
            }
            let mut insertion = HWND::default();
            if reorder || !self.visible {
                let own_top = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
                let target_top = !anchor.0.is_null()
                    && GetWindowLongW(anchor, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
                if own_top != target_top {
                    let strength = if target_top {
                        HWND_TOPMOST
                    } else {
                        HWND_NOTOPMOST
                    };
                    let _ = SetWindowPos(
                        self.hwnd,
                        strength,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                // Inserting directly above the host lets DWM handle partial overlap and other apps' menus.
                let prev = if anchor.0.is_null() {
                    Some(HWND_BOTTOM)
                } else {
                    GetWindow(anchor, GW_HWNDPREV).ok()
                };
                insertion = match prev {
                    Some(h) if h == self.hwnd => {
                        flags |= SWP_NOZORDER;
                        HWND::default()
                    }
                    Some(h)
                        if !target_top
                            && h != HWND_BOTTOM
                            && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 =>
                    {
                        HWND_TOP
                    }
                    Some(h) => h,
                    None if target_top => HWND_TOPMOST,
                    None => HWND_TOP,
                };
                // All bands of one host may be adjacent. Avoid shuffling them every sync.
                if !anchor.0.is_null() {
                    let mut p = prev;
                    while let Some(h) = p {
                        if h == self.hwnd {
                            flags |= SWP_NOZORDER;
                            break;
                        }
                        let mut class = [0u16; 64];
                        let len = GetClassNameW(h, &mut class);
                        if len == 0
                            || !class[..len as usize]
                                .iter()
                                .copied()
                                .eq("PawkitTrailDecoration".encode_utf16())
                        {
                            break;
                        }
                        p = GetWindow(h, GW_HWNDPREV).ok();
                    }
                }
            } else {
                flags |= SWP_NOZORDER;
            }
            if !self.visible {
                flags |= SWP_SHOWWINDOW;
            }
            if flags.contains(SWP_NOZORDER | SWP_NOMOVE) && self.visible {
                self.location = Some(box_);
                return;
            }
            if SetWindowPos(self.hwnd, insertion, box_[0], box_[1], 0, 0, flags).is_ok() {
                self.visible = true;
                self.location = Some(box_);
            }
        }
    }
    pub fn upload(&mut self, r: Rect, mut pixels: Vec<u32>, cuts: &[Rect]) -> bool {
        let w = r[2] - r[0];
        let h = r[3] - r[1];
        if w <= 0 || h <= 0 || pixels.len() != w as usize * h as usize {
            return false;
        }
        for &[a, b, c, d] in cuts {
            for y in b..d {
                let offset = (y * w) as usize;
                pixels[offset + a as usize..offset + c as usize].fill(0);
            }
        }
        if self
            .bitmap
            .as_ref()
            .is_none_or(|b| b.width < w || b.height < h)
        {
            self.bitmap = Bitmap::new(w, h);
        }
        let Some(b) = &mut self.bitmap else {
            return false;
        };
        unsafe {
            let out = std::slice::from_raw_parts_mut(
                b.bits.as_ptr(),
                b.width as usize * b.height as usize,
            );
            for (src, dst) in pixels
                .chunks_exact(w as usize)
                .zip(out.chunks_exact_mut(b.width as usize))
            {
                dst[..src.len()].copy_from_slice(src);
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as _,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as _,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT { x: r[0], y: r[1] }),
                Some(&SIZE { cx: w, cy: h }),
                b.dc,
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            #[cfg(test)]
            if ok {
                UPLOADS.with(|count| count.set(count.get() + 1));
            }
            ok
        }
    }
}
impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
