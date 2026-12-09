//! Per-host layered windows are cached between visits. Their z-order follows the
//! external application, so neither keyboard focus nor mouse hit-testing changes.
use super::super::trail_scene::GROUND_TILE;
use super::{HostScene, TrailHost, TrailScene, TrailStyle, TrailSurface};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

mod events;
mod geometry;
mod layer;

use events::Hooks;
pub(crate) use geometry::window_scale;
use geometry::{intersection, Geometry, HostState};
use layer::{Key, Layer};

const CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[cfg(test)]
pub(super) fn test_uploads() -> u64 {
    layer::UPLOADS.with(std::cell::Cell::get)
}

#[derive(Default)]
pub(super) struct NativeTrails {
    ctx: Option<eframe::egui::Context>,
    hooks: Option<Hooks>,
    checked: Option<Instant>,
}
#[derive(Default)]
pub(super) struct SceneDisplay {
    state: Option<HostState>,
    layers: HashMap<(TrailSurface, [i32; 2]), Layer>,
}

impl SceneDisplay {
    pub(super) fn observe_bounds(&mut self, bounds: [i32; 4]) {
        // The perch can observe a drag before Windows delivers the location-change event.
        // Re-read the frame and occlusion together on this same paint.
        if matches!(&self.state, Some(HostState::Visible(frame)) if frame.bounds != bounds) {
            self.state = None;
        }
    }
}

pub(super) struct SyncFrame {
    pub(super) style: TrailStyle,
    pub(super) dark: bool,
    pub(super) reduced: bool,
    pub(super) locked: bool,
    pub(super) now: f64,
}

impl NativeTrails {
    pub(super) fn set_waker(&mut self, ctx: &eframe::egui::Context) {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
    }
    pub(super) fn sync(
        &mut self,
        hosts: &mut HashMap<TrailHost, HostScene>,
        last: &mut Option<TrailHost>,
        frame: SyncFrame,
    ) -> bool {
        let SyncFrame {
            style,
            dark,
            reduced,
            locked,
            now,
        } = frame;
        if hosts.is_empty() {
            self.hooks = None;
            self.checked = None;
            return false;
        }
        let hooks = self
            .hooks
            .get_or_insert_with(|| Hooks::start(self.ctx.clone()));
        let (events, withdrawn) = hooks.poll(hosts);
        // Recheck briefly when only a settled garden is visible, even if the host's event is lost.
        let refresh = events || self.checked.is_none_or(|at| at.elapsed() >= CHECK_INTERVAL);
        if refresh {
            self.checked = Some(Instant::now());
        }
        let mut moving = false;
        hosts.retain(|id, host| {
            // A hide and show can both arrive before the next frame, especially for tray apps.
            if matches!(id, TrailHost::Window { handle, .. } if withdrawn.contains(handle)) {
                return false;
            }
            let watch = refresh || host.display.state.is_none();
            if watch {
                host.display.state = Some(Geometry::inspect(*id));
            }
            if matches!(host.display.state, Some(HostState::Withdrawn)) {
                return false;
            }
            host.scene.set_style(style);
            if host.scene.is_empty() && Some(*id) != *last {
                return false;
            }
            if let Some(HostState::Visible(frame)) = host.display.state.as_ref().filter(|_| !locked)
            {
                moving |= display(
                    &host.scene,
                    &mut host.display.layers,
                    frame,
                    *id,
                    dark,
                    reduced,
                    now,
                    watch,
                );
            } else {
                for layer in host.display.layers.values_mut() {
                    layer.hide();
                }
                host.scene.break_path();
            }
            true
        });
        if last.is_some_and(|id| !hosts.contains_key(&id)) {
            *last = None;
        }
        if hosts.is_empty() {
            self.hooks = None;
            self.checked = None;
        } else if hosts
            .keys()
            .any(|id| matches!(id, TrailHost::Window { .. }))
        {
            if let (Some(ctx), Some(checked)) = (&self.ctx, self.checked) {
                ctx.request_repaint_after(CHECK_INTERVAL.saturating_sub(checked.elapsed()));
            }
        }
        moving
    }
}

#[allow(clippy::too_many_arguments)]
fn display(
    scene: &TrailScene,
    layers: &mut HashMap<(TrailSurface, [i32; 2]), Layer>,
    frame: &Geometry,
    host: TrailHost,
    dark: bool,
    reduced: bool,
    now: f64,
    reorder: bool,
) -> bool {
    let mut seen = HashSet::new();
    let mut growing = false;
    let mut update = |surface: TrailSurface, tile: [i32; 2], bounds: [f32; 4], revision: u64| {
        let id = (surface, tile);
        let origin = frame.origin(surface);
        let dpi = frame.dpi as f32 / 96.0;
        let full = [
            origin[0] + (bounds[0] * dpi).floor() as i32,
            origin[1] + (bounds[1] * dpi).floor() as i32,
            origin[0] + (bounds[2] * dpi).ceil() as i32,
            origin[1] + (bounds[3] * dpi).ceil() as i32,
        ];
        let Some(region) = frame
            .clip(surface)
            .and_then(|clip| intersection(full, clip))
        else {
            return;
        };
        let masks = frame.masks(surface, region);
        let width = region[2] - region[0];
        let height = region[3] - region[1];
        if masks.contains(&[0, 0, width, height]) {
            return;
        }
        let relative = [
            region[0] - origin[0],
            region[1] - origin[1],
            region[2] - origin[0],
            region[3] - origin[1],
        ];
        let key = Key {
            revision,
            relative,
            dpi: frame.dpi,
            dark,
            reduced,
            masks,
        };
        seen.insert(id);
        let layer = match layers.entry(id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => match Layer::new() {
                Some(l) => e.insert(l),
                None => return,
            },
        };
        let anim = surface == TrailSurface::Top && !reduced && scene.animating(now);
        if anim || layer.animated || layer.key.as_ref() != Some(&key) {
            let view = [relative[0] as f32 / dpi, relative[1] as f32 / dpi];
            let pixels = scene.render(
                surface,
                view,
                width as u32,
                height as u32,
                dpi,
                dark,
                reduced,
                now,
            );
            if !layer.upload(region, pixels, &key.masks) {
                layer.hide();
                return;
            }
            layer.key = Some(key);
            layer.animated = anim;
        }
        layer.position(region, frame.anchor, reorder);
        growing |= anim && layer.visible;
    };
    match host {
        TrailHost::Ground { .. } => {
            for ([x, y], rev) in scene.ground_tiles() {
                update(
                    TrailSurface::Ground,
                    [x, y],
                    [
                        x as f32 * GROUND_TILE,
                        y as f32 * GROUND_TILE,
                        (x + 1) as f32 * GROUND_TILE,
                        (y + 1) as f32 * GROUND_TILE,
                    ],
                    rev,
                );
            }
        }
        TrailHost::Window { .. } => {
            for surface in [TrailSurface::Top, TrailSurface::Left, TrailSurface::Right] {
                if let Some(bounds) = scene.bounds(surface) {
                    update(surface, [0; 2], bounds, scene.revision());
                }
            }
        }
    }
    layers.retain(|id, _| seen.contains(id));
    growing
}
