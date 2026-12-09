//! Contact history in host-local logical coordinates. Window movement and DPI do not change the art.
use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;

mod art;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrailStyle {
    pub paws: bool,
    pub garden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrailSurface {
    Ground,
    Top,
    Left,
    Right,
}

impl TrailSurface {
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Print {
    path: u64,
    anchor: [f32; 2],
    center: [f32; 2],
    angle: f32,
    scale: f32,
}

type Bounds = [f32; 4];

impl Print {
    fn bounds(self) -> Bounds {
        let [x, y] = self.center;
        let r = 7.0 * self.scale + 1.0;
        [x - r, y - r, x + r, y + r]
    }
}

fn union(a: Option<Bounds>, b: Bounds) -> Bounds {
    match a {
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
        None => b,
    }
}

const PRINT_IDLE_SECONDS: f64 = 8.0;
const BUCKET: f32 = 96.0;
pub const GROUND_TILE: f32 = 256.0;
fn bucket(x: f32) -> i32 {
    (x / BUCKET).floor() as i32
}

#[derive(Default)]
struct GroundTile {
    count: usize,
    revision: u64,
}

#[derive(Default)]
struct PrintPath {
    count: usize,
    expires_at: f64,
}

#[derive(Default)]
struct Prints {
    buckets: BTreeMap<(i32, i32), Vec<Print>>,
    bounds: Option<Bounds>,
    ground_tiles: BTreeMap<[i32; 2], GroundTile>,
    paths: BTreeMap<u64, PrintPath>,
}

impl Prints {
    fn release_print(&mut self, path: u64) {
        if let Some(record) = self.paths.get_mut(&path) {
            record.count -= 1;
            if record.count == 0 {
                self.paths.remove(&path);
            }
        }
    }

    fn touch_path(&mut self, path: u64, now: f64) {
        if let Some(record) = self.paths.get_mut(&path) {
            record.expires_at = now + PRINT_IDLE_SECONDS;
        }
    }

    fn expire_paths(&mut self, now: f64, ground: bool, revision: u64) -> bool {
        if !self.paths.values().any(|path| path.expires_at <= now) {
            return false;
        }
        if self.paths.values().all(|path| path.expires_at <= now) {
            *self = Self::default();
            return true;
        }
        let expired: Vec<_> = self
            .buckets
            .values()
            .flatten()
            .filter(|p| self.paths[&p.path].expires_at <= now)
            .copied()
            .collect();
        self.remove(&expired, ground, revision);
        true
    }

    fn update_ground_tiles(&mut self, print: Print, revision: u64, adding: bool) {
        let tile = |v: f32| (v / GROUND_TILE).floor() as i32;
        let [l, t, r, b] = print.bounds();
        for x in tile(l)..=tile(r) {
            for y in tile(t)..=tile(b) {
                if adding {
                    let entry = self.ground_tiles.entry([x, y]).or_default();
                    entry.count += 1;
                    entry.revision = revision;
                } else if let Some(entry) = self.ground_tiles.get_mut(&[x, y]) {
                    entry.count -= 1;
                    entry.revision = revision;
                    if entry.count == 0 {
                        self.ground_tiles.remove(&[x, y]);
                    }
                }
            }
        }
    }

    fn nearby(&self, a: [f32; 2], b: [f32; 2], radius: f32) -> impl Iterator<Item = &Print> {
        // Buckets use the visible center, which is offset from the foot contact line.
        let pad = radius + 5.6 * 4.0;
        let y0 = bucket(a[1].min(b[1]) - pad);
        let y1 = bucket(a[1].max(b[1]) + pad);
        (bucket(a[0].min(b[0]) - pad)..=bucket(a[0].max(b[0]) + pad))
            .flat_map(move |x| self.buckets.range((x, y0)..=(x, y1)))
            .flat_map(|(_, prints)| prints)
    }

    fn remove(&mut self, prints: &[Print], ground: bool, revision: u64) {
        if prints.is_empty() {
            return;
        }
        for &print in prints {
            self.release_print(print.path);
            let [x, y] = print.center;
            let key = (bucket(x), bucket(y));
            if let Some(group) = self.buckets.get_mut(&key) {
                group.retain(|p| *p != print);
                if group.is_empty() {
                    self.buckets.remove(&key);
                }
            }
            if ground {
                self.update_ground_tiles(print, revision, false);
            }
        }
        self.bounds = self
            .buckets
            .values()
            .flatten()
            .fold(None, |bounds, p| Some(union(bounds, p.bounds())));
    }

    fn retrace(&mut self, a: [f32; 2], b: [f32; 2], ground: bool, revision: u64, now: f64) -> bool {
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let length = dx.hypot(dy);
        let (vx, vy) = (dx / length, dy / length);
        let crossed: Vec<_> = self
            .nearby(a, b, 2.0)
            .filter(|p| {
                let (x, y) = (p.anchor[0] - a[0], p.anchor[1] - a[1]);
                let along = (x * vx + y * vy).clamp(0.0, length);
                (x - along * vx).hypot(y - along * vy) <= 1.25 * p.scale
                    && (p.angle - FRAC_PI_2 - vy.atan2(vx)).cos().abs() > 0.8
            })
            .copied()
            .collect();
        for p in &crossed {
            self.touch_path(p.path, now);
        }
        self.remove(&crossed, ground, revision);
        !crossed.is_empty()
    }

    fn stamp(&mut self, print: Print, ground: bool, revision: u64, now: f64) -> bool {
        let [x, y] = print.anchor;
        let radius = 10.5 * print.scale;
        let (vy, vx) = (print.angle - FRAC_PI_2).sin_cos();
        // An ordinary desktop walk can also double back without a scripted return phase.
        let overlap = self
            .nearby(print.anchor, print.anchor, radius)
            .filter_map(|old| {
                let (dx, dy) = (old.anchor[0] - x, old.anchor[1] - y);
                let facing = (old.angle - print.angle).cos();
                let distance = dx.hypot(dy);
                (distance <= radius
                    && (dy * vx - dx * vy).abs() <= 3.5 * print.scale
                    && facing.abs() > 0.8)
                    .then_some((distance, facing, *old))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, facing, old)) = overlap {
            if facing < 0.0 {
                self.touch_path(old.path, now);
                self.remove(&[old], ground, revision);
                return true;
            }
            // Reuse this impression on the new walk without extending the previous walk's tail.
            if old.path != print.path {
                let key = (bucket(old.center[0]), bucket(old.center[1]));
                if let Some(existing) = self
                    .buckets
                    .get_mut(&key)
                    .and_then(|group| group.iter_mut().find(|p| **p == old))
                {
                    existing.path = print.path;
                    self.release_print(old.path);
                    self.paths.entry(print.path).or_default().count += 1;
                }
            }
            return false;
        }
        self.paths.entry(print.path).or_default().count += 1;
        self.bounds = Some(union(self.bounds, print.bounds()));
        if ground {
            self.update_ground_tiles(print, revision, true);
        }
        let [x, y] = print.center;
        self.buckets
            .entry((bucket(x), bucket(y)))
            .or_default()
            .push(print);
        true
    }
}

#[derive(Clone, Copy)]
struct Sprout {
    born: f64,
    bend: Option<(f64, f32)>,
}

#[derive(Default)]
struct Garden {
    intervals: Vec<(f32, f32)>,
    clumps: BTreeMap<i32, Sprout>,
    scale: f32,
    animate_until: f64,
}

const GROW: f64 = 0.5;
const SWAY: f64 = 0.4;

impl Garden {
    fn cover(&mut self, lo: f32, hi: f32) -> bool {
        let first = self.intervals.partition_point(|p| p.1 < lo);
        let after = self.intervals.partition_point(|p| p.0 <= hi);
        if first < after && self.intervals[first].0 <= lo && self.intervals[first].1 >= hi {
            return false;
        }
        let merged = if first < after {
            (
                lo.min(self.intervals[first].0),
                hi.max(self.intervals[after - 1].1),
            )
        } else {
            (lo, hi)
        };
        self.intervals.splice(first..after, [merged]);
        true
    }

    fn step(
        &mut self,
        from: f32,
        to: f32,
        scale: f32,
        now: f64,
        reduced: bool,
        new_pass: bool,
    ) -> bool {
        if self.intervals.is_empty() {
            self.scale = scale;
        }
        let s = self.scale;
        let spacing = 18.0 * s;
        let lo = from.min(to);
        let hi = from.max(to);
        let direction = (to - from).signum();
        let mut changed = self.cover(lo, hi);
        let first = ((lo - 32.0 * s) / spacing - 0.5).ceil() as i32;
        let last = ((hi + 32.0 * s) / spacing - 0.5).floor() as i32;
        for id in first..=last {
            let at = (id as f32 + 0.5) * spacing;
            if let Some(plant) = self.clumps.get_mut(&id) {
                // Enter the 45-unit brush zone once, from either direction. A chain of samples
                // while the foot stays in that zone must not restart the same movement.
                let before = (from - at) * direction / s;
                let after = (to - at) * direction / s;
                let entered = before < -13.0 && after >= -13.0;
                let started_inside = new_pass && (-13.0..32.0).contains(&before);
                if !reduced && now - plant.born >= GROW && (entered || started_inside) {
                    plant.bend = Some((now, direction));
                    self.animate_until = self.animate_until.max(now + SWAY);
                    changed = true;
                }
            } else if (lo..=hi).contains(&at) {
                self.clumps.insert(
                    id,
                    Sprout {
                        born: if reduced { now - GROW } else { now },
                        bend: None,
                    },
                );
                if !reduced {
                    self.animate_until = self.animate_until.max(now + GROW);
                }
                changed = true;
            }
        }
        changed
    }

    fn bounds(&self) -> Option<Bounds> {
        Some([
            self.intervals.first()?.0,
            -30.0 * self.scale - 1.0,
            self.intervals.last()?.1,
            1.5 * self.scale + 1.0,
        ])
    }
}

#[derive(Clone, Copy)]
struct Contact {
    path: u64,
    surface: TrailSurface,
    position: [f32; 2],
    scale: f32,
    distance_to_print: f32,
    right: bool,
    garden_direction: f32,
}

#[derive(Default)]
pub struct TrailScene {
    // The actual ground covered, including the unfinished stride before a U-turn.
    ground_walk: Option<GroundWalk>,
    next_path: u64,
    prints: [Prints; 4],
    garden: Garden,
    contact: Option<Contact>,
    style: TrailStyle,
    revision: u64,
}

struct GroundWalk {
    start: eframe::egui::Pos2,
    tip: eframe::egui::Pos2,
}

impl GroundWalk {
    /// Returns the end of the part of this step that goes back over the last straight walk.
    /// A pause resets the gait clock, but does not move either end of the walk.
    fn advance(previous: &mut Option<Self>, from: [f32; 2], to: [f32; 2]) -> Option<[f32; 2]> {
        let from = eframe::egui::Pos2::from(from);
        let to = eframe::egui::Pos2::from(to);
        let step = to - from;
        if step.length() < 0.01 {
            return None;
        }
        if let Some(track) = previous
            .as_mut()
            .filter(|run| run.tip.distance(from) < 0.05)
        {
            let axis = (from - track.start).normalized();
            let cross = (axis.x * step.y - axis.y * step.x).abs();
            if cross <= 0.02 * step.length() + 0.001 && axis.length_sq() > 0.0 {
                track.tip = to;
                if step.dot(axis) >= 0.0 {
                    return None;
                }
                if (to - track.start).dot(axis) > 0.0 {
                    return Some(to.into());
                }
                return Some(track.start.into());
            }
        }
        *previous = Some(Self {
            start: from,
            tip: to,
        });
        None
    }
}

impl TrailScene {
    pub fn set_style(&mut self, style: TrailStyle) {
        if self.style == style {
            return;
        }
        if self.style.paws && !style.paws {
            self.prints = Default::default();
            self.ground_walk = None;
        }
        if self.style.garden && !style.garden {
            self.garden = Default::default();
        }
        self.contact = None;
        self.style = style;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn break_path(&mut self) {
        self.contact = None;
    }

    /// 窗沿漫步因瞬时遮挡或临时全屏截图暂停时，续期当前正在走的路径，避免同一趟前半段脚印中途提前过期消失。
    pub fn touch_active_path(&mut self, now: f64) {
        if let Some(contact) = self.contact.filter(|_| now.is_finite()) {
            self.prints[contact.surface.index()].touch_path(contact.path, now);
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn ground_tiles(&self) -> impl Iterator<Item = ([i32; 2], u64)> + '_ {
        self.prints[TrailSurface::Ground.index()]
            .ground_tiles
            .iter()
            .map(|(&tile, entry)| (tile, entry.revision))
    }

    pub fn next_print_expiry(&self) -> Option<f64> {
        self.prints
            .iter()
            .flat_map(|p| p.paths.values().map(|path| path.expires_at))
            .min_by(f64::total_cmp)
    }

    pub fn expire_prints(&mut self, now: f64) {
        for (i, prints) in self.prints.iter_mut().enumerate() {
            let revision = self.revision.wrapping_add(1);
            if prints.expire_paths(now, i == TrailSurface::Ground.index(), revision) {
                self.revision = revision;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.garden.intervals.is_empty() && self.prints.iter().all(|p| p.bounds.is_none())
    }

    pub fn animating(&self, now: f64) -> bool {
        now < self.garden.animate_until
    }

    pub fn bounds(&self, surface: TrailSurface) -> Option<Bounds> {
        let prints = self.prints[surface.index()].bounds;
        if surface == TrailSurface::Top {
            if let Some(garden) = self.garden.bounds() {
                return Some(union(prints, garden));
            }
        }
        prints
    }

    /// Both endpoints are relative to the same support after it has moved. Only a real
    /// discontinuity in that local coordinate system starts a new stride.
    #[allow(clippy::too_many_arguments)]
    pub fn segment(
        &mut self,
        surface: TrailSurface,
        from: [f32; 2],
        to: [f32; 2],
        style: TrailStyle,
        scale: f32,
        now: f64,
        reduced: bool,
        retracing: bool,
    ) {
        self.expire_prints(now);
        let joins = self.contact.is_some_and(|p| {
            p.surface == surface
                && (p.position[0] - from[0]).abs() < 0.05
                && (p.position[1] - from[1]).abs() < 0.05
        });
        if !joins {
            self.break_path();
        }
        self.sample(surface, from, style, scale, now, reduced, retracing);
        if surface == TrailSurface::Ground && style.paws {
            if retracing || self.contact.is_none() || !to.iter().all(|v| v.is_finite()) {
                self.ground_walk = None;
            } else if let Some(turn) = GroundWalk::advance(&mut self.ground_walk, from, to) {
                self.sample(surface, turn, style, scale, now, reduced, true);
                if turn == to {
                    return;
                }
                // Overshot the old starting point. A new outgoing stride starts here.
                self.break_path();
                self.sample(surface, turn, style, scale, now, reduced, false);
            }
        }
        self.sample(surface, to, style, scale, now, reduced, retracing);
    }

    #[allow(clippy::too_many_arguments)]
    fn sample(
        &mut self,
        surface: TrailSurface,
        position: [f32; 2],
        style: TrailStyle,
        scale: f32,
        now: f64,
        reduced: bool,
        retracing: bool,
    ) {
        self.set_style(style);
        if (!style.paws && !(style.garden && surface == TrailSurface::Top))
            || !position.iter().all(|x| x.is_finite())
            || !scale.is_finite()
            || !now.is_finite()
        {
            self.break_path();
            return;
        }
        let scale = scale.clamp(0.25, 4.0);
        let stride = 18.0 * scale;
        let Some(mut old) = self
            .contact
            .filter(|p| p.surface == surface && (p.scale - scale).abs() < 0.001)
        else {
            self.next_path = self.next_path.wrapping_add(1);
            self.contact = Some(Contact {
                path: self.next_path,
                surface,
                position,
                scale,
                distance_to_print: stride * 0.25,
                right: false,
                garden_direction: 0.0,
            });
            return;
        };
        let dx = position[0] - old.position[0];
        let dy = position[1] - old.position[1];
        let length = dx.hypot(dy);
        if length < 0.01 {
            return;
        }
        let dir = dx.signum();
        let mut changed = false;
        if style.garden && surface == TrailSurface::Top && dx.abs() >= 0.01 {
            changed = self.garden.step(
                old.position[0],
                position[0],
                scale,
                now,
                reduced,
                dir != old.garden_direction,
            );
            old.garden_direction = dir;
        }
        let ground = surface == TrailSurface::Ground;
        let revision = self.revision.wrapping_add(1);
        let prints = &mut self.prints[surface.index()];
        if style.paws && retracing {
            changed |= prints.retrace(old.position, position, ground, revision, now);
        } else if style.paws {
            let vx = dx / length;
            let vy = dy / length;
            while old.distance_to_print <= length {
                let gait = if old.right { 1.0 } else { -1.0 };
                let offset = gait * 1.6 * scale;
                let x = old.position[0] + vx * old.distance_to_print;
                let y = old.position[1] + vy * old.distance_to_print;
                let center = match surface {
                    TrailSurface::Ground => [x - vy * offset, y + vx * offset],
                    TrailSurface::Top => [x, y + 4.0 * scale + offset],
                    TrailSurface::Left => [x + 4.0 * scale + offset, y],
                    TrailSurface::Right => [x - 4.0 * scale - offset, y],
                };
                changed |= prints.stamp(
                    Print {
                        path: old.path,
                        anchor: [x, y],
                        center,
                        scale,
                        angle: vy.atan2(vx) + FRAC_PI_2 + gait * 0.12,
                    },
                    ground,
                    revision,
                    now,
                );
                old.distance_to_print += stride;
                old.right = !old.right;
            }
            old.distance_to_print -= length;
        }
        prints.touch_path(old.path, now);
        old.position = position;
        self.contact = Some(old);
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// A clipped part of one surface. Pixels are premultiplied ARGB32 (BGRA bytes on Windows).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        surface: TrailSurface,
        view: [f32; 2],
        width: u32,
        height: u32,
        dpi: f32,
        dark: bool,
        reduced: bool,
        now: f64,
    ) -> Vec<u32> {
        art::render(self, surface, view, width, height, dpi, dark, reduced, now)
    }
}

#[cfg(test)]
mod tests;
