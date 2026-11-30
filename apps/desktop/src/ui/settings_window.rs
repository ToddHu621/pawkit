//! 独立设置视口的位置与尺寸记忆：
//! - 仅记录普通窗口状态（忽略最小化 / 最大化），仅在关闭设置窗或退出客户端时原子落盘；
//! - 恢复时自动按当前多显示器工作区与 DPI 缩放比例裁剪适配，拔掉副屏也不会把窗口丢到屏幕外。

use crate::config::{atomic_write, config_dir};
use eframe::egui::{self, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;

pub const SETTINGS_DEFAULT_SIZE: [f32; 2] = [960.0, 680.0];
pub const SETTINGS_MIN_SIZE: [f32; 2] = [820.0, 560.0];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub position: [f32; 2],
    pub size: [f32; 2],
}

impl WindowPlacement {
    pub fn is_valid(self) -> bool {
        self.position.iter().all(|v| v.is_finite())
            && self.size.iter().all(|v| v.is_finite() && *v > 0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MonitorWorkArea {
    pub rect: Rect,
    pub scale: f32,
}

pub struct FittedPlacement {
    pub placement: WindowPlacement,
    pub scale: f32,
    pub min_size: Vec2,
}

pub fn fit_placement(
    saved: WindowPlacement,
    areas: &[MonitorWorkArea],
    frame_extra: Vec2,
) -> Option<FittedPlacement> {
    if !saved.is_valid() {
        return None;
    }
    let pos = Pos2::from(saved.position);
    let area = areas
        .iter()
        .find(|a| a.rect.contains(pos))
        .or_else(|| areas.first())?;
    if !area.scale.is_finite()
        || area.scale <= 0.0
        || !area.rect.is_finite()
        || !area.rect.is_positive()
    {
        return None;
    }
    let avail = (area.rect.size() / area.scale - frame_extra).max(Vec2::splat(1.0));
    let min_size = Vec2::from(SETTINGS_MIN_SIZE).min(avail);
    let size = Vec2::from(saved.size).max(min_size).min(avail);
    let limit = area.rect.max - (size + frame_extra) * area.scale;
    let clamped_pos = pos.clamp(area.rect.min, limit.max(area.rect.min));
    Some(FittedPlacement {
        placement: WindowPlacement {
            position: clamped_pos.into(),
            size: size.into(),
        },
        scale: area.scale,
        min_size,
    })
}

#[derive(Default)]
pub struct SettingsWindowMemory {
    path: Option<PathBuf>,
    saved: Option<WindowPlacement>,
    current: Option<WindowPlacement>,
    opened: bool,
}

impl SettingsWindowMemory {
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::load_at(config_dir().join("settings-window.json"))
    }

    pub fn load_at(path: PathBuf) -> Self {
        let saved = (|| {
            let mut bytes = Vec::new();
            std::fs::File::open(&path)
                .ok()?
                .take(4097)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > 4096 {
                return None;
            }
            serde_json::from_slice::<WindowPlacement>(&bytes)
                .ok()
                .filter(|p| p.is_valid())
        })();
        Self {
            path: Some(path),
            saved,
            current: saved,
            opened: false,
        }
    }

    /// 标记窗口打开；返回本次是否为从关闭态首次打开。
    pub fn mark_open(&mut self) -> bool {
        let first = !self.opened;
        self.opened = true;
        first
    }

    pub fn restore(&self, ctx: &egui::Context) -> bool {
        if self.current.or(self.saved).is_none() || ctx.viewport_id() == egui::ViewportId::ROOT {
            return false;
        }
        let mut areas = query_work_areas();
        for a in &mut areas {
            a.scale *= ctx.zoom_factor();
        }
        self.restore_in(ctx, &areas)
    }

    pub fn restore_in(&self, ctx: &egui::Context, areas: &[MonitorWorkArea]) -> bool {
        let Some(saved) = self.current.or(self.saved) else {
            return false;
        };
        let ppp = ctx.pixels_per_point().max(0.5);
        let frame = ctx
            .input(|i| {
                i.viewport()
                    .outer_rect
                    .zip(i.viewport().inner_rect)
                    .map(|(outer, inner)| (outer.size() - inner.size()).max(Vec2::ZERO))
            })
            .unwrap_or(egui::vec2(16.0, 40.0));
        let Some(fitted) = fit_placement(saved, areas, frame) else {
            return false;
        };
        let ratio = fitted.scale / ppp;
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
            Pos2::from(fitted.placement.position) / ppp,
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(fitted.min_size * ratio));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(
            Vec2::from(fitted.placement.size) * ratio,
        ));
        ctx.request_repaint();
        true
    }

    pub fn observe(&mut self, ctx: &egui::Context) {
        if ctx.viewport_id() == egui::ViewportId::ROOT {
            return;
        }
        let ppp = ctx.pixels_per_point().max(0.5);
        let placement = ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) || v.maximized == Some(true) {
                return None;
            }
            Some(WindowPlacement {
                position: (v.outer_rect?.min * ppp).into(),
                size: v.inner_rect?.size().into(),
            })
        });
        if let Some(p) = placement.filter(|p| p.is_valid()) {
            self.current = Some(p);
        }
    }

    pub fn mark_closed(&mut self) -> bool {
        if self.opened {
            self.opened = false;
            self.persist();
            return true;
        }
        false
    }

    fn persist(&mut self) {
        if self.current == self.saved {
            return;
        }
        let (Some(path), Some(current)) = (&self.path, self.current) else {
            return;
        };
        if let Ok(bytes) = serde_json::to_vec(&current) {
            if atomic_write(path, &bytes).is_ok() {
                self.saved = Some(current);
            }
        }
    }
}

impl Drop for SettingsWindowMemory {
    fn drop(&mut self) {
        self.persist();
    }
}

#[cfg(windows)]
fn query_work_areas() -> Vec<MonitorWorkArea> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

    unsafe extern "system" fn visit(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() {
                dx = 96;
            }
            let r = info.rcWork;
            let list = &mut *(data.0 as *mut Vec<(bool, MonitorWorkArea)>);
            list.push((
                info.dwFlags & 1 != 0,
                MonitorWorkArea {
                    rect: Rect::from_min_max(
                        egui::pos2(r.left as f32, r.top as f32),
                        egui::pos2(r.right as f32, r.bottom as f32),
                    ),
                    scale: (dx as f32 / 96.0).max(0.5),
                },
            ));
        }
        true.into()
    }

    let mut list: Vec<(bool, MonitorWorkArea)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM((&mut list as *mut Vec<(bool, MonitorWorkArea)>) as isize),
        );
    }
    list.sort_by_key(|(primary, _)| !*primary);
    list.into_iter().map(|(_, a)| a).collect()
}

#[cfg(not(windows))]
fn query_work_areas() -> Vec<MonitorWorkArea> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, w: f32, h: f32, scale: f32) -> MonitorWorkArea {
        MonitorWorkArea {
            rect: Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)),
            scale,
        }
    }

    #[test]
    fn multi_monitor_fit_clamps_offscreen_and_dpi_scales_cleanly() {
        let screens = [
            area(0.0, 0.0, 1920.0, 1040.0, 1.0),
            area(-2560.0, -400.0, 2560.0, 1400.0, 1.5),
        ];
        let saved = WindowPlacement {
            position: [-2200.0, -200.0],
            size: [880.0, 640.0],
        };
        let restored = fit_placement(saved, &screens, egui::vec2(16.0, 40.0)).unwrap();
        assert_eq!(restored.placement, saved);
        assert_eq!(restored.scale, 1.5);

        let unplugged = fit_placement(saved, &screens[..1], egui::vec2(16.0, 40.0)).unwrap();
        assert_eq!(unplugged.placement.position, [0.0, 0.0]);

        for bad in [[f32::NAN, 640.0], [880.0, -10.0]] {
            assert!(fit_placement(WindowPlacement { size: bad, ..saved }, &screens, Vec2::ZERO).is_none());
        }
    }

    #[test]
    fn memory_persists_only_normal_state_at_close() {
        let path = std::env::temp_dir().join(format!("peeko-win-mem-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut mem = SettingsWindowMemory::load_at(path.clone());
        assert!(mem.mark_open());
        assert!(!mem.mark_open());

        let ctx = egui::Context::default();
        let vid = egui::ViewportId::from_hash_of("peeko-win-mem-test");
        let run_obs = |mem: &mut SettingsWindowMemory, min: bool, max: bool| {
            let info = egui::ViewportInfo {
                native_pixels_per_point: Some(1.25),
                inner_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(880.0, 640.0))),
                outer_rect: Some(Rect::from_min_size(egui::pos2(120.0, 80.0), egui::vec2(896.0, 680.0))),
                minimized: Some(min),
                maximized: Some(max),
                ..Default::default()
            };
            let raw = egui::RawInput {
                viewport_id: vid,
                viewports: std::iter::once((vid, info)).collect(),
                ..Default::default()
            };
            let _ = ctx.run(raw, |c| mem.observe(c));
        };

        run_obs(&mut mem, false, false);
        assert!(!path.exists(), "拖动期间不应频繁刷写磁盘");
        let normal = mem.current;
        assert_eq!(normal.unwrap().position, [150.0, 100.0]);

        run_obs(&mut mem, true, false);
        run_obs(&mut mem, false, true);
        assert_eq!(mem.current, normal, "最小化/最大化不应污染常规尺寸记忆");

        mem.mark_closed();
        assert!(path.exists());
        assert_eq!(SettingsWindowMemory::load_at(path.clone()).saved, normal);
        let _ = std::fs::remove_file(&path);
    }
}
