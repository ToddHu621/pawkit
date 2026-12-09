//! 液态玻璃背景底片低频抓屏器（带抓屏超时/异常时的末帧保留与指数退避恢复）：
//! - 仅当用户选择 `LiquidGlass` 皮肤且运行于 `wgpu` 后端时按需启动；
//! - 默认皮肤与其他皮肤下不创建任何后台线程与抓屏句柄（零额外开销）。

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropRegion {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl BackdropRegion {
    pub fn clamped(x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
        if w < 16 || h < 16 {
            return None;
        }
        Some(Self {
            x,
            y,
            w: (w as u32).clamp(16, 1920),
            h: (h as u32).clamp(16, 640),
        })
    }
}

#[derive(Clone, Debug)]
pub struct BackdropFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub captured_at: Instant,
    pub generation: u64,
}

/// 抓屏失败退避调度器（失败时保留上一有效帧，不闪黑，并指数退避重试）。
pub fn retry_backoff_for_failures(consecutive_failures: u32) -> Duration {
    match consecutive_failures {
        0 => Duration::from_millis(250),
        1 => Duration::from_millis(600),
        2 => Duration::from_millis(1500),
        _ => Duration::from_millis(4000),
    }
}

enum CaptureMsg {
    SetRegion(Option<BackdropRegion>),
    Stop,
}

pub struct BackdropCaptureWorker {
    latest: Arc<Mutex<Option<Arc<BackdropFrame>>>>,
    region: Arc<Mutex<Option<BackdropRegion>>>,
    ctrl: mpsc::Sender<CaptureMsg>,
}

impl BackdropCaptureWorker {
    pub fn spawn(on_frame: impl Fn() + Send + 'static) -> Self {
        let latest: Arc<Mutex<Option<Arc<BackdropFrame>>>> = Arc::new(Mutex::new(None));
        let region: Arc<Mutex<Option<BackdropRegion>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = mpsc::channel::<CaptureMsg>();

        #[cfg(windows)]
        {
            let latest_bg = Arc::clone(&latest);
            let _ = std::thread::Builder::new()
                .name("pawkit-glass-backdrop".into())
                .spawn(move || {
                    let mut cur_region: Option<BackdropRegion> = None;
                    let mut gen = 0u64;
                    let mut failures = 0u32;
                    loop {
                        if cur_region.is_none() {
                            match rx.recv() {
                                Ok(CaptureMsg::SetRegion(r)) => {
                                    cur_region = r;
                                    continue;
                                }
                                Ok(CaptureMsg::Stop) | Err(_) => return,
                            }
                        }

                        // 排干最新抓屏区域变更
                        while let Ok(msg) = rx.try_recv() {
                            match msg {
                                CaptureMsg::SetRegion(r) => cur_region = r,
                                CaptureMsg::Stop => return,
                            }
                        }
                        let Some(reg) = cur_region else {
                            continue;
                        };

                        match win_capture::capture_region_rgba(reg) {
                            Some((w, h, rgba)) => {
                                failures = 0;
                                gen = gen.wrapping_add(1).max(1);
                                let frame = Arc::new(BackdropFrame {
                                    width: w,
                                    height: h,
                                    rgba,
                                    captured_at: Instant::now(),
                                    generation: gen,
                                });
                                if let Ok(mut g) = latest_bg.lock() {
                                    *g = Some(frame);
                                }
                                on_frame();
                            }
                            None => {
                                // 抓屏失败/超时：保留上一有效帧，防止玻璃闪烁黑框，并记录一次诊断日志
                                failures = failures.saturating_add(1);
                                if failures == 3 {
                                    crate::shell::diagnostics::append_bounded_log(
                                        "material.log",
                                        "backdrop region capture failed 3 times consecutively; retaining last valid frame and backing off",
                                        64 * 1024,
                                    );
                                }
                            }
                        }

                        let wait = retry_backoff_for_failures(failures);
                        match rx.recv_timeout(wait) {
                            Ok(CaptureMsg::SetRegion(r)) => cur_region = r,
                            Ok(CaptureMsg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                return;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                });
        }
        #[cfg(not(windows))]
        {
            let _ = (rx, on_frame);
        }

        Self {
            latest,
            region,
            ctrl: tx,
        }
    }

    pub fn set_region(&self, next: Option<BackdropRegion>) {
        let changed = self
            .region
            .lock()
            .map(|mut g| {
                if *g != next {
                    *g = next;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if changed {
            let _ = self.ctrl.send(CaptureMsg::SetRegion(next));
        }
    }

    pub fn latest_frame(&self) -> Option<Arc<BackdropFrame>> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for BackdropCaptureWorker {
    fn drop(&mut self) {
        let _ = self.ctrl.send(CaptureMsg::Stop);
    }
}

#[cfg(windows)]
mod win_capture {
    use super::BackdropRegion;
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };

    /// 以 1/2 分辨率轻量抓取桌面底片并转换 BGRA -> RGBA（低带宽、自带平滑预滤波）。
    pub(super) fn capture_region_rgba(reg: BackdropRegion) -> Option<(u32, u32, Vec<u8>)> {
        let dst_w = (reg.w / 2).clamp(16, 480);
        let dst_h = (reg.h / 2).clamp(16, 240);
        unsafe {
            let screen_dc = GetDC(HWND(std::ptr::null_mut()));
            if screen_dc.is_invalid() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return None;
            }
            let bmp = CreateCompatibleBitmap(screen_dc, dst_w as i32, dst_h as i32);
            if bmp.is_invalid() {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return None;
            }
            let old = SelectObject(mem_dc, bmp);
            let _ = SetStretchBltMode(mem_dc, HALFTONE);
            let ok = StretchBlt(
                mem_dc,
                0,
                0,
                dst_w as i32,
                dst_h as i32,
                screen_dc,
                reg.x,
                reg.y,
                reg.w as i32,
                reg.h as i32,
                SRCCOPY,
            )
            .as_bool();

            let mut out = if ok {
                let mut bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: dst_w as i32,
                        biHeight: -(dst_h as i32), // top-down
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut pixels = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
                let rows = GetDIBits(
                    mem_dc,
                    bmp,
                    0,
                    dst_h,
                    Some(pixels.as_mut_ptr() as *mut c_void),
                    &mut bi,
                    DIB_RGB_COLORS,
                );
                if rows > 0 {
                    // BGRA -> RGBA（不透明底片）
                    for px in pixels.as_chunks_mut::<4>().0 {
                        px.swap(0, 2);
                        px[3] = 255;
                    }
                    Some((dst_w, dst_h, pixels))
                } else {
                    None
                }
            } else {
                None
            };

            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
            out.take()
        }
    }
}
