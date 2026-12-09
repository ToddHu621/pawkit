//! 百宝袋窗口的样式、全屏避让与材质背板。

use super::super::hit_test::{top_paw_hit_state, HitSnapshot};
use super::super::monitors::note_monitor_layout_message;
use super::super::paw_layout::TopFixedPlacement;
use super::region::{empty_region, set_stage_region, StageRegion};
use super::{
    apply_window_style, enable_alpha_composition, ensure_topmost_if_buried,
    find_process_window_by_title, guard_windowpos_topmost, remove_from_taskbar,
    taskbar_generation, TOP_PAW_HWND, TOP_PAW_KEEP_ABOVE_TASKBAR, TOP_PAW_KEEP_TOPMOST,
    TOP_PAW_SUBCLASS_ID,
};
use eframe::egui::Pos2;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn top_paw_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    note_monitor_layout_message(msg);
    if msg == WM_WINDOWPOSCHANGING {
        guard_windowpos_topmost(lp, TOP_PAW_KEEP_TOPMOST.load(Ordering::Relaxed));
    }
    if matches!(
        msg,
        WM_DWMCOMPOSITIONCHANGED | WM_DISPLAYCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED
    ) || (msg == WM_SHOWWINDOW && wp.0 != 0)
    {
        let res = DefSubclassProc(hwnd, msg, wp, lp);
        let _ = enable_alpha_composition(hwnd);
        if TOP_PAW_KEEP_TOPMOST.load(Ordering::Relaxed) {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        return res;
    }
    if msg == WM_NCACTIVATE {
        return DefSubclassProc(hwnd, msg, wp, LPARAM(-1));
    }
    if msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_MOUSEACTIVATE
        && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_NOACTIVATE.0 as isize != 0
    {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCHITTEST {
        let sx = (lp.0 & 0xffff) as u16 as i16 as i32;
        let sy = ((lp.0 >> 16) & 0xffff) as u16 as i16 as i32;
        let mut wr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_ok() {
            let px = sx - wr.left;
            let py = sy - wr.top;
            let hit = top_paw_hit_state()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_window_px(px, py);
            return if hit {
                LRESULT(HTCLIENT as isize)
            } else {
                LRESULT(HTTRANSPARENT as isize)
            };
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// 管理顶部固定模式下独立透明猫爪/音乐栏/展开面板窗口的原生样式、点击穿透与全屏避让。
pub struct TopPawStage {
    hwnd: Option<HWND>,
    region: StageRegion,
    applied_topmost: Option<bool>,
    fullscreen_hidden: bool,
    was_hidden: bool,
    last_fs_check: Instant,
    backdrop: Option<crate::shell::backdrop::GlassBackdrop>,
    backdrop_failed: bool,
    backdrop_active: bool,
    vd_pin: super::VirtualDesktopPin,
    seen_taskbar_gen: u64,
    last_taskbar_monitor: isize,
}

impl Default for TopPawStage {
    fn default() -> Self {
        Self {
            hwnd: None,
            region: StageRegion::default(),
            applied_topmost: None,
            fullscreen_hidden: false,
            was_hidden: false,
            last_fs_check: Instant::now() - Duration::from_secs(2),
            backdrop: None,
            backdrop_failed: false,
            backdrop_active: false,
            vd_pin: super::VirtualDesktopPin::default(),
            seen_taskbar_gen: taskbar_generation(),
            last_taskbar_monitor: 0,
        }
    }
}

impl TopPawStage {
    pub fn detach(&mut self) {
        if let Some(bd) = &mut self.backdrop {
            bd.hide();
        }
        self.backdrop = None;
        self.backdrop_active = false;
        if let Some(h) = self.hwnd.take() {
            unsafe {
                if IsWindow(h).as_bool() {
                    let _ = set_stage_region(h, empty_region());
                    let _ =
                        RemoveWindowSubclass(h, Some(top_paw_subclass_proc), TOP_PAW_SUBCLASS_ID);
                }
            }
        }
        TOP_PAW_KEEP_TOPMOST.store(false, Ordering::Relaxed);
        TOP_PAW_KEEP_ABOVE_TASKBAR.store(false, Ordering::Relaxed);
        TOP_PAW_HWND.store(0, Ordering::Relaxed);
        self.region = StageRegion::default();
        self.applied_topmost = None;
        self.fullscreen_hidden = false;
        self.was_hidden = false;
        self.vd_pin.reset();
        self.last_taskbar_monitor = 0;
        *top_paw_hit_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = HitSnapshot::default();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        window_title: &str,
        placement: TopFixedPlacement,
        mut snapshot: HitSnapshot,
        editing: bool,
        topmost: bool,
        hide_in_fullscreen: bool,
        keep_above_taskbar: bool,
    ) -> bool {
        unsafe {
            if self.hwnd.is_some_and(|h| !IsWindow(h).as_bool()) {
                self.detach();
            }
            if self.hwnd.is_none() {
                if let Some(h) = find_process_window_by_title(window_title) {
                    let _ = set_stage_region(h, empty_region());
                    TOP_PAW_KEEP_TOPMOST.store(topmost, Ordering::Relaxed);
                    apply_window_style(h, false, topmost, true);
                    let _ = enable_alpha_composition(h);
                    let _ =
                        SetWindowSubclass(h, Some(top_paw_subclass_proc), TOP_PAW_SUBCLASS_ID, 0);
                    TOP_PAW_HWND.store(h.0 as isize, Ordering::Relaxed);
                    self.hwnd = Some(h);
                }
            }
        }

        let Some(hwnd) = self.hwnd else {
            TOP_PAW_KEEP_TOPMOST.store(false, Ordering::Relaxed);
            TOP_PAW_KEEP_ABOVE_TASKBAR.store(false, Ordering::Relaxed);
            *top_paw_hit_state()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = snapshot;
            return false;
        };

        if self.last_fs_check.elapsed() >= Duration::from_millis(500) {
            self.last_fs_check = Instant::now();
            self.fullscreen_hidden =
                hide_in_fullscreen && crate::shell::env_sense::fullscreen_covering_stage(hwnd);
        } else if !hide_in_fullscreen {
            self.fullscreen_hidden = false;
        }

        let effective_hidden = self.fullscreen_hidden;
        snapshot.hidden = effective_hidden;

        let ppp = placement.monitor_ppp;
        let w_px = (placement.win_w_pt * ppp).round().max(1.0) as i32;
        let h_px = (placement.win_h_pt * ppp).round().max(1.0) as i32;

        unsafe {
            let mut cur = RECT::default();
            let (need_move, size_changed) = if GetWindowRect(hwnd, &mut cur).is_ok() {
                let size_diff = (cur.right - cur.left) != w_px || (cur.bottom - cur.top) != h_px;
                let pos_diff = cur.left != placement.win_x_px || cur.top != placement.win_y_px;
                (pos_diff || size_diff, size_diff)
            } else {
                (true, true)
            };
            if need_move {
                let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
                if !size_changed {
                    flags |= SWP_NOSIZE;
                }
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    placement.win_x_px,
                    placement.win_y_px,
                    w_px,
                    h_px,
                    flags,
                );
            }

            self.region.sync(hwnd, &snapshot);

            let exited_hidden = self.was_hidden && !effective_hidden;
            self.was_hidden = effective_hidden;
            let keep_topmost = (topmost || keep_above_taskbar) && !effective_hidden;
            let guard_taskbar = keep_above_taskbar && !effective_hidden;
            TOP_PAW_KEEP_TOPMOST.store(keep_topmost, Ordering::Relaxed);
            TOP_PAW_KEEP_ABOVE_TASKBAR.store(guard_taskbar, Ordering::Relaxed);

            let force_z = self.applied_topmost != Some(topmost) || exited_hidden;
            self.applied_topmost = Some(topmost);
            apply_window_style(hwnd, editing && !effective_hidden, topmost, force_z);
            let tb_gen = taskbar_generation();
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as isize;
            if tb_gen != self.seen_taskbar_gen || mon != self.last_taskbar_monitor {
                self.seen_taskbar_gen = tb_gen;
                self.last_taskbar_monitor = mon;
                remove_from_taskbar(hwnd);
            }
            let want_click_through =
                super::TOP_PAW_CLICK_THROUGH.load(Ordering::Relaxed) && !editing && !effective_hidden;
            let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let has_trans = (cur_ex & WS_EX_TRANSPARENT.0 as isize) != 0;
            if want_click_through != has_trans {
                let next_ex = if want_click_through {
                    cur_ex | WS_EX_TRANSPARENT.0 as isize
                } else {
                    cur_ex & !(WS_EX_TRANSPARENT.0 as isize)
                };
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex);
            }
            if keep_topmost {
                let _ = ensure_topmost_if_buried(hwnd, guard_taskbar);
            }
            if !effective_hidden {
                self.vd_pin
                    .sync(hwnd, super::pin_across_virtual_desktops_enabled());
            }
        }

        if effective_hidden || snapshot.glass_blur_pieces.is_empty() {
            if let Some(bd) = &mut self.backdrop {
                bd.hide();
            }
            self.backdrop_active = false;
        } else {
            if self.backdrop.is_none() && !self.backdrop_failed {
                match crate::shell::backdrop::GlassBackdrop::new() {
                    Ok(bd) => self.backdrop = Some(bd),
                    Err(_) => self.backdrop_failed = true,
                }
            }
            if let Some(bd) = &mut self.backdrop {
                self.backdrop_active = bd
                    .show_with_morph(hwnd, &snapshot.glass_blur_pieces, snapshot.morphing)
                    .is_ok();
            }
        }

        *top_paw_hit_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = snapshot;
        effective_hidden
    }

    /// 查询顶部胶囊/百宝袋窗口所在显示器的真实物理刷新率（Hz）。
    pub fn monitor_refresh_hz(&self) -> Option<u32> {
        let hwnd = self.hwnd?;
        unsafe {
            if !IsWindow(hwnd).as_bool() {
                return None;
            }
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(mon, &mut mi.monitorInfo).as_bool() {
                return None;
            }
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if EnumDisplaySettingsW(
                windows::core::PCWSTR(mi.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
            )
            .as_bool()
                && dm.dmDisplayFrequency >= 50
            {
                Some(dm.dmDisplayFrequency)
            } else {
                None
            }
        }
    }

    pub fn has_live_glass_blur(&self) -> bool {
        self.backdrop_active || self.backdrop.is_some()
    }

    pub fn cursor_in_window(&self, ppp: f32) -> Option<Pos2> {
        let hwnd = self.hwnd?;
        unsafe {
            let mut pt = POINT::default();
            let mut wr = RECT::default();
            GetCursorPos(&mut pt).ok()?;
            GetWindowRect(hwnd, &mut wr).ok()?;
            Some(Pos2::new(
                (pt.x - wr.left) as f32 / ppp,
                (pt.y - wr.top) as f32 / ppp,
            ))
        }
    }

    pub fn is_fullscreen_hidden(&self) -> bool {
        self.fullscreen_hidden
    }

    pub fn has_hwnd(&self) -> bool {
        self.hwnd.is_some()
    }

    pub fn hwnd(&self) -> Option<HWND> {
        self.hwnd
    }
}

impl Drop for TopPawStage {
    fn drop(&mut self) {
        self.detach();
    }
}
