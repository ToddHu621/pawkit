use super::CompanionApp;
use crate::pet::behavior::Phase;
use crate::shell::trail_overlay::{window_scale, TrailHost, TrailOverlay};
use crate::shell::trail_scene::{TrailStyle, TrailSurface};
use pawkit_pet::window_perch::{PerchPhase, WindowPerch, CLIMB_CLIP, STANCE};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct PetTrails {
    overlay: TrailOverlay,
    epoch: Option<Instant>,
    motion_check: Option<(Instant, bool)>,
}

impl PetTrails {
    fn reduced(&mut self, now: Instant, preference: bool) -> bool {
        if preference {
            return true;
        }
        if let Some((last, reduced)) = self.motion_check {
            if now.saturating_duration_since(last) < Duration::from_secs(2) {
                return reduced;
            }
        }
        let reduced = system_reduces_motion();
        self.motion_check = Some((now, reduced));
        reduced
    }
}

#[cfg(windows)]
fn system_reduces_motion() -> bool {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };
    let mut enabled = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            Default::default(),
        )
        .is_ok()
            && !enabled.as_bool()
    }
}

#[cfg(not(windows))]
fn system_reduces_motion() -> bool {
    false
}

/// Enlarge pawprints and windowsill garden art so trails stay vivid across all pet zoom levels.
const TRAIL_VISUAL_SCALE: f32 = 1.65;
const TRAIL_MIN_VISUAL_SCALE: f32 = 0.85;
const TRAIL_MAX_VISUAL_SCALE: f32 = 2.20;

fn trail_art_scale(pet_ppp: f32, dpi: f32) -> f32 {
    if !pet_ppp.is_finite() || !dpi.is_finite() || dpi <= 0.0 {
        return 1.0;
    }
    ((pet_ppp / dpi) * TRAIL_VISUAL_SCALE).clamp(TRAIL_MIN_VISUAL_SCALE, TRAIL_MAX_VISUAL_SCALE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gait {
    Daily,
    Fetch,
    PerchGround,
    Ledge(TrailSurface),
}

#[derive(Clone, Copy, PartialEq)]
struct Projection {
    host: TrailHost,
    surface: TrailSurface,
    bounds: [i32; 4],
    dpi: f32,
    pet_ppp: f32,
}

struct Step {
    frame: Projection,
    from: [f32; 2],
    to: [f32; 2],
}

impl Projection {
    fn ledge_step(self, from: [f32; 2], to: [f32; 2]) -> Step {
        let local = |p: [f32; 2]| match self.surface {
            TrailSurface::Top => [(p[0] - self.bounds[0] as f32) / self.dpi, 0.0],
            _ => [0.0, (p[1] - self.bounds[1] as f32) / self.dpi],
        };
        Step {
            frame: self,
            from: local(from),
            to: local(to),
        }
    }
}

fn perch_gait(p: WindowPerch, paws: bool) -> Option<(Gait, [f32; 2])> {
    match p.phase() {
        PerchPhase::Walk | PerchPhase::Home if paws => Some((Gait::PerchGround, [0.0; 2])),
        // Follow the same contact line back after the cat turns at the end of the rail.
        PerchPhase::StepIn => Some((
            Gait::Ledge(TrailSurface::Top),
            [
                if p.left() != p.retracing_steps() {
                    STANCE as f32
                } else {
                    -STANCE as f32
                },
                0.0,
            ],
        )),
        PerchPhase::Climb | PerchPhase::Crest if paws => Some((
            Gait::Ledge(if p.left() {
                TrailSurface::Right
            } else {
                TrailSurface::Left
            }),
            [0.0, STANCE as f32],
        )),
        _ => None,
    }
}

/// Captured after the support has been repositioned and just before one motion tick.
pub(super) struct Contact {
    gait: Gait,
    retracing: bool,
    feet: [f32; 2],
    rear_offset: [f32; 2],
    window: Option<(TrailHost, [i32; 4], f32)>,
    pet_ppp: f32,
}

impl CompanionApp {
    fn trail_style(&self) -> TrailStyle {
        TrailStyle {
            paws: self.settings.cat_pawprints,
            garden: self.settings.window_perch_enabled && self.settings.window_ledge_garden,
        }
    }

    pub(super) fn discard_window_trails(&mut self, window: crate::shell::env_sense::perch::WindowId) {
        self.trails.overlay.discard_window(window);
    }

    pub(super) fn begin_trail_step(&self, blocked: bool) -> Option<Contact> {
        let style = self.trail_style();
        if (!style.paws && !style.garden)
            || blocked
            || !self.daily_pet_actions()
            || self.main_fullscreen_hidden
            || !self.stage.atlas.has_clip(CLIMB_CLIP)
        {
            return None;
        }
        let mut rear_offset = [0.0; 2];
        let mut window = None;
        let mut retracing = false;
        let gait = if let Some(chase) = self.stage.bag_chase {
            if !style.paws || !chase.walking() {
                return None;
            }
            retracing = chase.retracing_steps();
            Gait::Fetch
        } else if let Some(p) = self.stage.window_perch {
            if p.rail_obscured() {
                return None;
            }
            let (gait, offset) = perch_gait(p, style.paws)?;
            rear_offset = offset;
            retracing = p.retracing_steps();
            if let Gait::Ledge(_) = gait {
                let w = self.window_perch.trail_support()?;
                window = Some((
                    TrailHost::Window {
                        handle: w.id.handle,
                        process: w.id.process,
                    },
                    w.bounds,
                    window_scale(w.id.handle),
                ));
            }
            gait
        } else if style.paws && self.stage.behavior.phase == Phase::Walking {
            Gait::Daily
        } else {
            return None;
        };
        let pet_ppp = self.egui_ctx.pixels_per_point();
        let feet = self.trail_feet(gait, rear_offset)?;
        Some(Contact {
            gait,
            retracing,
            feet,
            rear_offset,
            window,
            pet_ppp,
        })
    }

    fn trail_feet(&self, gait: Gait, rear_offset: [f32; 2]) -> Option<[f32; 2]> {
        let (ground, _, scale) = self.perch_world()?;
        if let Gait::Ledge(TrailSurface::Left | TrailSurface::Right) = gait {
            let perch = self.stage.window_perch?;
            if matches!(perch.phase(), PerchPhase::Crest | PerchPhase::Catch) {
                // 翻越窗角期间继续沿竖边向上补齐脚印直至转角附近，同时为顶角首枚脚印留出柔和净距防叠印/裁剪。
                let drop = perch.crest_wall_drop().unwrap_or(0.0);
                let top_y = ground[1] as f32 + perch.target()[1] as f32 * scale as f32;
                let y = top_y + (drop as f32 * scale as f32);
                let x = ground[0] as f32 + (perch.offset()[0] as f32 + rear_offset[0]) * scale as f32;
                return Some([x, y]);
            }
        }
        let offset = match gait {
            Gait::Daily => [0.0; 2],
            Gait::Fetch => self.stage.bag_chase?.offset(),
            Gait::PerchGround | Gait::Ledge(_) => self.stage.window_perch?.offset(),
        };
        Some(std::array::from_fn(|i| {
            ground[i] as f32 + (offset[i] as f32 + rear_offset[i]) * scale as f32
        }))
    }

    pub(super) fn finish_trail_step(
        &mut self,
        before: Option<Contact>,
        now: Instant,
        locked: bool,
    ) {
        let style = self.trail_style();
        if !style.paws && !style.garden && self.trails.epoch.is_none() {
            return;
        }
        let enabled = style.paws || style.garden;
        let seconds = now
            .saturating_duration_since(*self.trails.epoch.get_or_insert(now))
            .as_secs_f64();
        let reduced = enabled && self.trails.reduced(now, self.settings.paw_reduce_motion);
        if enabled {
            self.trails.overlay.set_waker(&self.egui_ctx);
        }
        if let Some((contact, end)) = before.and_then(|contact| {
            let end = self.trail_feet(contact.gait, contact.rear_offset)?;
            Some((contact, end))
        }) {
            let mut emit = |step: Step| {
                self.trails.overlay.segment(
                    step.frame.host,
                    step.frame.surface,
                    step.from,
                    step.to,
                    style,
                    trail_art_scale(step.frame.pet_ppp, step.frame.dpi),
                    seconds,
                    reduced,
                    contact.retracing,
                );
            };
            match (contact.gait, contact.window) {
                (Gait::Ledge(surface), Some((host, bounds, dpi))) => {
                    let frame = Projection {
                        host,
                        surface,
                        bounds,
                        dpi,
                        pet_ppp: contact.pet_ppp,
                    };
                    let mut step = frame.ledge_step(contact.feet, end);
                    if matches!(surface, TrailSurface::Left | TrailSurface::Right) {
                        // 转角顶沿首枚脚印居中在 y ≈ 4*art_scale，侧边脚印停在 11*art_scale 处恰好衔接成匀称步距且不与顶角叠印。
                        let art_s = trail_art_scale(frame.pet_ppp, frame.dpi);
                        let corner_clear = 11.0 * art_s;
                        step.from[1] = step.from[1].max(corner_clear);
                        step.to[1] = step.to[1].max(corner_clear);
                    }
                    emit(step);
                }
                _ => {
                    let monitors = self.monitor_areas.snapshot();
                    for monitor in monitors.iter() {
                        let (l, t, r, b) = monitor.work_area;
                        let bounds = [l, t, r, b];
                        if let Some((a, z)) = clip_walk(contact.feet, end, bounds) {
                            let dpi = monitor.scale_factor_x100.max(1) as f32 / 100.0;
                            let local =
                                |p: [f32; 2]| [(p[0] - l as f32) / dpi, (p[1] - t as f32) / dpi];
                            emit(Step {
                                frame: Projection {
                                    host: TrailHost::Ground { display: bounds },
                                    surface: TrailSurface::Ground,
                                    bounds,
                                    dpi,
                                    pet_ppp: contact.pet_ppp,
                                },
                                from: local(a),
                                to: local(z),
                            });
                        }
                    }
                }
            }
        } else {
            let preserve_paused_rail_path = self.stage.window_perch.is_some_and(|p| {
                p.phase() == PerchPhase::StepIn
                    && (p.paused_on_rail() || self.main_fullscreen_hidden)
            });
            if preserve_paused_rail_path {
                self.trails.overlay.touch_active_path(seconds);
            } else {
                self.trails.overlay.break_path();
            }
        }
        let dark = self
            .settings
            .settings_theme
            .is_dark(crate::ui::theme::system_prefers_dark(&self.egui_ctx));
        #[cfg(windows)]
        if let Some(window) = self.window_perch.trail_support() {
            let host = TrailHost::Window {
                handle: window.id.handle,
                process: window.id.process,
            };
            self.trails
                .overlay
                .observe_window_bounds(host, window.bounds);
        }
        if self
            .trails
            .overlay
            .sync(style, dark, reduced, locked, seconds)
        {
            self.egui_ctx
                .request_repaint_after(Duration::from_millis(16));
        }
        if let Some(at) = self.trails.overlay.next_print_expiry() {
            self.egui_ctx
                .request_repaint_after(Duration::from_secs_f64((at - seconds).max(0.0)));
        }
        if !enabled {
            self.trails = Default::default();
        }
    }
}

/// Clip each physical step separately on each display. A diagonal walk can cross both an
/// origin change and a DPI boundary in one frame, and leave and re-enter the work area.
fn clip_walk(from: [f32; 2], to: [f32; 2], bounds: [i32; 4]) -> Option<([f32; 2], [f32; 2])> {
    let mut enter = 0.0_f32;
    let mut exit = 1.0_f32;
    let delta = [to[0] - from[0], to[1] - from[1]];
    for i in 0..2 {
        let lo = bounds[i] as f32;
        let hi = bounds[i + 2] as f32;
        if delta[i].abs() <= f32::EPSILON {
            if from[i] < lo || from[i] >= hi {
                return None;
            }
        } else {
            let a = (lo - from[i]) / delta[i];
            let b = (hi - from[i]) / delta[i];
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    if enter >= exit {
        return None;
    }
    let lerp = |t| std::array::from_fn(|i| from[i] + t * delta[i]);
    Some((lerp(enter), lerp(exit)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pawkit_pet::window_perch::{Approach, Rail};

    #[test]
    fn first_and_last_top_steps_end_at_the_hind_paw_and_the_air_is_empty() {
        for (left, high, dt) in [
            (false, false, 1.0 / 60.0),
            (true, false, 0.1),
            (false, true, 0.083),
            (true, true, 0.1),
        ] {
            let sign = if left { -1.0 } else { 1.0 };
            let height = if high { -340.0 } else { -110.0 };
            let rail = Rail {
                entry_x: 150.0 * sign,
                rest: [1110.0 * sign, height],
                base_gap: 0.0,
            };
            let route = if high {
                Approach::Wall {
                    edge_x: 82.0 * sign,
                }
            } else {
                Approach::Jump {
                    from_x: 30.0 * sign,
                }
            };
            let mut pet = WindowPerch::on_window(rail, left, route);
            let mut length: f64 = 0.0;
            let mut first = None;
            let mut last = None;
            let mut final_step = 0.0;
            let mut wall = false;
            for _ in 0..10000 {
                let prev = pet;
                let from = pet.offset();
                pet.advance(dt);
                let to = pet.offset();
                let sampled = perch_gait(prev, true);
                match prev.phase() {
                    PerchPhase::Walk | PerchPhase::Home => {
                        assert_eq!(sampled.map(|s| s.0), Some(Gait::PerchGround))
                    }
                    PerchPhase::StepIn => {
                        let (gait, rear) = sampled.unwrap();
                        assert_eq!(gait, Gait::Ledge(TrailSurface::Top));
                        assert_eq!(perch_gait(prev, false), sampled);
                        assert_eq!((from[1], to[1]), (height, height));
                        let a = from[0] + f64::from(rear[0]);
                        let b = to[0] + f64::from(rear[0]);
                        if let Some(end) = last {
                            assert_eq!(a, end);
                        }
                        first.get_or_insert(a);
                        last = Some(b);
                        length += (b - a).abs();
                        if pet.phase() == PerchPhase::Settle {
                            final_step = (b - a).abs();
                        }
                    }
                    PerchPhase::Climb | PerchPhase::Crest => {
                        assert_eq!(
                            sampled.map(|s| s.0),
                            Some(Gait::Ledge(if left {
                                TrailSurface::Right
                            } else {
                                TrailSurface::Left
                            }))
                        );
                        assert!(perch_gait(prev, false).is_none());
                        wall = true;
                    }
                    _ => assert!(sampled.is_none()),
                }
                if pet.resting() {
                    break;
                }
            }
            assert!(pet.resting());
            assert_eq!(wall, high);
            assert!(
                final_step > 0.0 && (length - (rail.rest[0] - rail.entry_x).abs()).abs() < 0.001
            );
            assert_eq!(first, Some(rail.entry_x - sign * STANCE));
            assert_eq!(last, Some(rail.rest[0] - sign * STANCE));
            pet.leave();
            while pet.phase() != PerchPhase::Home && pet.advance(dt) {
                assert!(!matches!(perch_gait(pet, false), Some((Gait::Ledge(_), _))));
            }
        }
    }

    #[test]
    fn carried_or_rescaled_support_reprojects_both_feet_in_the_new_frame() {
        let a = Projection {
            host: TrailHost::Window {
                handle: 4,
                process: 2,
            },
            surface: TrailSurface::Top,
            bounds: [130, 340, 730, 640],
            dpi: 1.,
            pet_ppp: 1.,
        };
        let b = Projection {
            bounds: [-1900, 75, -1000, 525],
            dpi: 1.5,
            pet_ppp: 1.5,
            ..a
        };
        assert!(a != b);
        let held = b.ledge_step([-1780., 75.], [-1780., 75.]);
        assert_eq!(held.from, held.to);
        let before = a.ledge_step([210., 340.], [222., 340.]);
        let after = b.ledge_step([-1780., 75.], [-1762., 75.]);
        assert_eq!((before.from, before.to), (after.from, after.to));
        let resized = Projection {
            bounds: [130, 340, 630, 640],
            ..a
        };
        assert!(resized != a);
        let right = Projection {
            surface: TrailSurface::Right,
            ..b
        };
        let step = right.ledge_step([-1000., 225.], [-1000., 210.]);
        assert_eq!((step.from, step.to), ([0., 100.], [0., 90.]));
    }

    #[test]
    fn diagonal_crossing_uses_real_support_on_both_sides_of_the_seam() {
        let a = [-30.0, 40.0];
        let b = [30.0, 10.0];
        assert_eq!(clip_walk(a, b, [-1920, 0, 0, 1040]), Some((a, [0.0, 25.0])));
        assert_eq!(clip_walk(a, b, [0, 0, 1920, 1040]), Some(([0.0, 25.0], b)));
        assert_eq!(clip_walk(a, b, [0, 35, 500, 600]), None);
    }

    #[test]
    fn walking_on_a_dragged_window_has_the_same_stride_as_a_stationary_window() {
        use crate::shell::trail_scene::TrailScene;
        let style = TrailStyle {
            paws: true,
            garden: false,
        };
        for surface in [TrailSurface::Top, TrailSurface::Left, TrailSurface::Right] {
            let render_walk = |dragging: bool, walking: bool| {
                let mut scene = TrailScene::default();
                for tick in 0..160 {
                    let x = if dragging { 300 - tick * 5 } else { 300 };
                    let y = if dragging { 120 + tick * 2 } else { 120 };
                    let frame = Projection {
                        host: TrailHost::Window {
                            handle: 4,
                            process: 2,
                        },
                        surface,
                        bounds: [x, y, x + 480, y + 360],
                        dpi: 1.25,
                        pet_ppp: 1.25,
                    };
                    let feet = |i: i32| {
                        let advances = if walking { i as f32 * 1.25 } else { 0. };
                        match surface {
                            TrailSurface::Top => [x as f32 + advances, y as f32],
                            _ => [x as f32, y as f32 + advances],
                        }
                    };
                    let step = frame.ledge_step(feet(tick), feet(tick + 1));
                    scene.segment(
                        surface,
                        step.from,
                        step.to,
                        style,
                        1.,
                        f64::from(tick) / 60.,
                        true,
                        false,
                    );
                }
                scene.render(surface, [-12., -12.], 190, 190, 1., false, true, 3.)
            };
            let walking = render_walk(false, true);
            assert!(walking.iter().any(|p| *p != 0));
            assert_eq!(render_walk(true, true), walking);
            assert!(render_walk(true, false).iter().all(|p| *p == 0));
        }
    }

    #[test]
    fn rail_turns_retrace_the_whole_outbound_paw_line_in_both_directions() {
        use crate::shell::trail_scene::TrailScene;
        let style = TrailStyle {
            paws: true,
            garden: false,
        };
        for sign in [-1., 1.] {
            let rail = Rail {
                entry_x: 150. * sign,
                rest: [451. * sign, -100.],
                base_gap: 0.,
            };
            let mut pet =
                WindowPerch::on_window(rail, sign < 0., Approach::Jump { from_x: 30. * sign });
            let mut scene = TrailScene::default();
            let mut turned = false;
            let mut returning = false;
            for tick in 0..10000 {
                let prev = pet;
                pet.advance(1. / 60.);
                if let Some((Gait::Ledge(surface), rear)) = perch_gait(prev, true) {
                    let foot = |p: WindowPerch| [p.offset()[0] as f32 + rear[0], 0.];
                    scene.segment(
                        surface,
                        foot(prev),
                        foot(pet),
                        style,
                        1.,
                        tick as f64 / 60.,
                        true,
                        prev.retracing_steps(),
                    );
                    returning |= prev.retracing_steps();
                } else {
                    scene.break_path();
                }
                if pet.resting() {
                    if returning {
                        break;
                    }
                    if !turned {
                        assert!(scene.bounds(TrailSurface::Top).is_some());
                        assert!(pet.request_rail_walk());
                        turned = true;
                    }
                }
            }
            assert!(returning && pet.resting());
            assert!(scene.is_empty());
        }
    }

    #[test]
    fn enlarged_trail_art_scale_renders_unclipped_across_pet_zooms() {
        use crate::shell::trail_scene::TrailScene;
        for (zoom, dpi) in [(0.4, 1.0), (0.5, 1.5), (0.8, 1.25), (1.0, 1.0), (1.25, 1.5)] {
            let scale = trail_art_scale(zoom * dpi, dpi);
            assert!(scale > zoom, "trail scale {scale} should enlarge zoom {zoom}");
            assert!((TRAIL_MIN_VISUAL_SCALE..=TRAIL_MAX_VISUAL_SCALE).contains(&scale));
            let mut scene = TrailScene::default();
            let style = TrailStyle {
                paws: true,
                garden: true,
            };
            scene.segment(TrailSurface::Top, [20.0, 0.0], [260.0, 0.0], style, scale, 0.0, true, false);
            let bounds = scene.bounds(TrailSurface::Top).expect("top bounds");
            let w = (bounds[2] - bounds[0]).ceil() as u32;
            let h = (bounds[3] - bounds[1]).ceil() as u32;
            let pixels = scene.render(TrailSurface::Top, [bounds[0], bounds[1]], w, h, 1.0, false, true, 1.0);
            assert!(pixels.iter().any(|&px| px != 0));
            // Top & bottom border rows of bounds stay clear (no vertical clipping).
            assert!(pixels[..w as usize].iter().all(|&px| px == 0));
            assert!(pixels[(h as usize - 1) * w as usize..].iter().all(|&px| px == 0));
        }
    }
}
