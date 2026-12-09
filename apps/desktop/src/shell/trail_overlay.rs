//! Click-through window and desktop decorations; all state is session-local.
use super::trail_scene::{TrailScene, TrailStyle, TrailSurface};
use std::collections::HashMap;

#[cfg(windows)]
mod win;

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub(crate) enum TrailHost {
    Window { handle: isize, process: u32 },
    Ground { display: [i32; 4] },
}

#[derive(Default)]
pub(crate) struct TrailOverlay {
    hosts: HashMap<TrailHost, HostScene>,
    last: Option<TrailHost>,
    #[cfg(windows)]
    native: win::NativeTrails,
}

#[derive(Default)]
struct HostScene {
    scene: TrailScene,
    #[cfg(windows)]
    display: win::SceneDisplay,
}

impl TrailOverlay {
    pub fn discard_window(&mut self, window: super::env_sense::perch::WindowId) {
        let host = TrailHost::Window {
            handle: window.handle,
            process: window.process,
        };
        self.hosts.remove(&host);
        if self.last == Some(host) {
            self.last = None;
        }
    }

    #[cfg(windows)]
    pub fn observe_window_bounds(&mut self, host: TrailHost, bounds: [i32; 4]) {
        if let Some(record) = self.hosts.get_mut(&host) {
            record.display.observe_bounds(bounds);
        }
    }

    pub fn set_waker(&mut self, ctx: &eframe::egui::Context) {
        #[cfg(windows)]
        self.native.set_waker(ctx);
        #[cfg(not(windows))]
        let _ = ctx;
    }

    pub fn break_path(&mut self) {
        if let Some(record) = self.last.take().and_then(|id| self.hosts.get_mut(&id)) {
            record.scene.break_path();
        }
    }

    pub fn touch_active_path(&mut self, now: f64) {
        if let Some(record) = self.last.and_then(|id| self.hosts.get_mut(&id)) {
            record.scene.touch_active_path(now);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn segment(
        &mut self,
        host: TrailHost,
        surface: TrailSurface,
        from: [f32; 2],
        to: [f32; 2],
        style: TrailStyle,
        pet_scale: f32,
        now: f64,
        reduced: bool,
        retracing: bool,
    ) {
        if !style.paws && (!style.garden || surface != TrailSurface::Top) {
            self.break_path();
            return;
        }
        if self.last != Some(host) {
            self.break_path();
            self.last = Some(host);
        }
        let record = self.hosts.entry(host).or_default();
        record
            .scene
            .segment(surface, from, to, style, pet_scale, now, reduced, retracing);
    }

    pub fn next_print_expiry(&self) -> Option<f64> {
        self.hosts
            .values()
            .filter_map(|host| host.scene.next_print_expiry())
            .min_by(f64::total_cmp)
    }

    /// True only while a visible non-reduced plant animation needs another frame.
    pub fn sync(
        &mut self,
        style: TrailStyle,
        dark: bool,
        reduced: bool,
        locked: bool,
        now: f64,
    ) -> bool {
        if !style.paws && !style.garden {
            self.last = None;
            self.hosts.clear();
        }
        for host in self.hosts.values_mut() {
            host.scene.expire_prints(now);
        }
        #[cfg(windows)]
        {
            self.native.sync(
                &mut self.hosts,
                &mut self.last,
                win::SyncFrame {
                    style,
                    dark,
                    reduced,
                    locked,
                    now,
                },
            )
        }
        #[cfg(not(windows))]
        {
            let _ = (dark, reduced, locked, now);
            false
        }
    }
}

#[cfg(windows)]
pub(crate) use win::window_scale;
#[cfg(not(windows))]
pub(crate) fn window_scale(_: isize) -> f32 {
    1.0
}

#[cfg(all(test, windows))]
impl TrailOverlay {
    pub(super) fn test_uploads(&self) -> u64 {
        win::test_uploads()
    }
}
#[cfg(all(test, windows))]
mod native_tests;
