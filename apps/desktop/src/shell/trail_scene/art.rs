use super::*;
use std::f32::consts::{PI, TAU};
use tiny_skia::{FillRule, LineCap, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

// Design colors and flower shapes match the approved windowsill demo.
struct Palette {
    leaf: u32,
    grass: u32,
    lime: u32,
    cream: u32,
    rose: u32,
    gold: u32,
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                leaf: 0x88a988,
                grass: 0xa3bc87,
                lime: 0xbcc991,
                cream: 0xd8c7a7,
                rose: 0xe29d8d,
                gold: 0xe1ac58,
            }
        } else {
            Self {
                leaf: 0x6d946c,
                grass: 0x91ad74,
                lime: 0xb9c887,
                cream: 0xf2dcb3,
                rose: 0xcd847e,
                gold: 0xdda547,
            }
        }
    }
}

fn paint(rgb: u32, alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, alpha);
    paint.anti_alias = true;
    paint
}

fn fill(dst: &mut Pixmap, path: PathBuilder, rgb: u32, t: Transform) {
    if let Some(shape) = path.finish() {
        dst.fill_path(&shape, &paint(rgb, 255), FillRule::Winding, t, None);
    }
}

fn stroke(dst: &mut Pixmap, path: PathBuilder, width: f32, rgb: u32, t: Transform) {
    if let Some(shape) = path.finish() {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        dst.stroke_path(&shape, &paint(rgb, 255), &stroke, t, None);
    }
}

fn ellipse(
    dst: &mut Pixmap,
    circle: &Path,
    t: Transform,
    pos: [f32; 2],
    radius: [f32; 2],
    angle: f32,
    color: u32,
) {
    let pose = t
        .pre_translate(pos[0], pos[1])
        .pre_rotate(angle.to_degrees())
        .pre_scale(radius[0], radius[1]);
    dst.fill_path(circle, &paint(color, 255), FillRule::Winding, pose, None);
}

fn sprout(dst: &mut Pixmap, circle: &Path, t: Transform, id: i32, opened: f32, p: &Palette) {
    // Keep size, arrangement and colors anchored to the window, including on a return pass.
    let k = id.rem_euclid(60);
    for j in 0..7 {
        let px = (j - 3) as f32 * 2.8;
        let h = (5 + (k * 11 + j * 7) % 10) as f32;
        let dx = (if j % 2 == 1 { 1.0 } else { -1.0 }) * (2 + j % 4) as f32;
        let mut blade = PathBuilder::new();
        blade.move_to(px, 0.0);
        blade.quad_to(px + dx, -3.0, px + dx, -h);
        blade.quad_to(px + dx - 1.0, -h + 6.0, px + 1.0, 0.0);
        blade.close();
        fill(dst, blade, if j % 2 == 1 { p.grass } else { p.leaf }, t);
    }
    if k % 4 == 2 {
        return;
    }
    let count = if k % 3 == 0 { 3 } else { 1 };
    let petal = [p.cream, p.rose, p.gold][(k % 3) as usize];
    let bloom = 0.12 + 0.88 * ((opened - 0.44) / 0.56).clamp(0.0, 1.0);
    for n in 0..count {
        let x = (n - (count - 1) / 2) as f32 * 7.0;
        let h = (14 + (k * 3 + n * 5) % 10) as f32;
        let mut stem = PathBuilder::new();
        stem.move_to(x - 3.0, 0.0);
        stem.quad_to(x + 1.0, -9.0, x, -h);
        stroke(dst, stem, 1.1, p.leaf, t);
        ellipse(
            dst,
            circle,
            t,
            [x - 2.0, -h * 0.48],
            [3.3, 1.4],
            -0.72,
            p.grass,
        );
        for j in 0..5 {
            let angle = j as f32 * TAU / 5.0;
            let center = [
                x + angle.cos() * 2.2 * bloom,
                -h + angle.sin() * 2.2 * bloom,
            ];
            ellipse(
                dst,
                circle,
                t,
                center,
                [2.1 * bloom, 1.4 * bloom],
                angle,
                petal,
            );
        }
        ellipse(dst, circle, t, [x, -h], [1.4, 1.4], 0.0, p.gold);
    }
}

struct GardenView {
    view: [f32; 2],
    dpi: f32,
    dark: bool,
    reduced: bool,
    now: f64,
}

fn draw_garden(
    dst: &mut Pixmap,
    circle: &Path,
    garden: &Garden,
    t: Transform,
    frame: GardenView,
) {
    let GardenView {
        view,
        dpi,
        dark,
        reduced,
        now,
    } = frame;
    if garden.intervals.is_empty() {
        return;
    }
    let s = garden.scale;
    let left = view[0];
    let right = left + dst.width() as f32 / dpi;
    let p = Palette::new(dark);
    // Clip the outside fringe as well as the roots. Separately visited stretches leave a real gap.
    let mut walked = PathBuilder::new();
    let first = garden.intervals.partition_point(|i| i.1 <= left);
    for &(lo, hi) in garden.intervals[first..].iter().take_while(|i| i.0 < right) {
        let start = lo.max(left);
        let end = hi.min(right);
        if let Some(rect) = Rect::from_ltrb(
            (start - left) * dpi,
            0.0,
            (end - left) * dpi,
            dst.height() as f32,
        ) {
            walked.push_rect(rect);
        }
        let mut root = PathBuilder::new();
        root.move_to(start, -0.8 * s);
        root.line_to(end, -0.8 * s);
        stroke(dst, root, 2.6 * s, p.grass, t);
        let spacing = 4.7 * s;
        for i in
            ((start - 2.0 * s) / spacing).floor() as i32..=((end + 2.0 * s) / spacing).ceil() as i32
        {
            let x = i as f32 * spacing;
            if x < lo || x > hi {
                continue;
            }
            let h = 2.0 + (i as f32 * 1.71).sin().abs() * 4.0;
            let mut leaf = PathBuilder::new();
            leaf.move_to(x, -0.25 * s);
            leaf.line_to(
                x + if i % 2 == 0 { -0.9 * s } else { 1.7 * s },
                (-h - 0.25) * s,
            );
            stroke(
                dst,
                leaf,
                1.25 * s,
                if i % 3 == 0 { p.lime } else { p.grass },
                t,
            );
        }
    }
    let Some(walked) = walked.finish() else {
        return;
    };
    let spacing = 18.0 * s;
    let start = ((left - 17.0 * s) / spacing - 0.5).floor() as i32;
    let end = ((right + 17.0 * s) / spacing - 0.5).ceil() as i32;
    for (&id, plant) in garden.clumps.range(start..=end) {
        let age = if reduced {
            1.0
        } else {
            ((now - plant.born) / GROW).clamp(0.0, 1.0) as f32
        };
        let mut bend = 0.0;
        if let Some((began, dir)) = plant.bend.filter(|_| !reduced) {
            let phase = ((now - began) / SWAY) as f32;
            if (0.0..1.0).contains(&phase) {
                bend = dir * 0.26 * (phase * TAU).sin() * (phase * PI).sin();
            }
        }
        let x = (id as f32 + 0.5) * spacing;
        let pose = t
            .pre_translate(x, -0.5 * s)
            .pre_scale(s, s * (0.06 + 0.94 * age))
            .pre_rotate(bend.to_degrees());
        sprout(dst, circle, pose, id, age, &p);
    }
    if let Some(mut mask) = tiny_skia::Mask::new(dst.width(), dst.height()) {
        mask.fill_path(&walked, FillRule::Winding, true, Transform::identity());
        dst.apply_mask(&mask);
    }
}

fn paw_shape() -> Path {
    let mut paw = PathBuilder::new();
    // One connected, three-lobed metacarpal pad and four separate toe pads.
    paw.move_to(-3.7, 1.1);
    paw.cubic_to(-3.2, -0.1, -2.1, -0.6, -1.35, -1.6);
    paw.cubic_to(-0.6, -2.8, 0.55, -2.8, 1.35, -1.55);
    paw.cubic_to(2.15, -0.65, 3.75, 0.1, 3.85, 1.65);
    paw.cubic_to(4.15, 4.0, 2.05, 4.25, 0.7, 3.5);
    paw.cubic_to(-0.2, 3.05, -1.0, 3.9, -2.05, 3.9);
    paw.cubic_to(-3.6, 4.0, -4.3, 2.7, -3.7, 1.1);
    paw.close();
    let circle = PathBuilder::from_circle(0.0, 0.0, 1.0).unwrap();
    for (x, y, rx, ry, tilt) in [
        (-4.0, -1.65, 1.28, 1.76, -0.55_f32),
        (-1.85, -4.0, 1.32, 1.85, -0.2),
        (1.0, -4.32, 1.35, 1.84, 0.16),
        (3.7, -2.75, 1.27, 1.7, 0.5),
    ] {
        let pose = Transform::from_translate(x, y)
            .pre_rotate(tilt.to_degrees())
            .pre_scale(rx, ry);
        paw.push_path(&circle.clone().transform(pose).unwrap());
    }
    paw.finish().unwrap()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    scene: &TrailScene,
    surface: TrailSurface,
    view: [f32; 2],
    width: u32,
    height: u32,
    dpi: f32,
    dark: bool,
    reduced: bool,
    now: f64,
) -> Vec<u32> {
    if !dpi.is_finite() || dpi <= 0.0 || !view.iter().all(|x| x.is_finite()) {
        return vec![];
    }
    let Some(mut dst) = Pixmap::new(width, height) else {
        return vec![];
    };
    let screen = Transform::from_row(dpi, 0.0, 0.0, dpi, -view[0] * dpi, -view[1] * dpi);
    if surface == TrailSurface::Top && scene.style.garden {
        let circle = PathBuilder::from_circle(0.0, 0.0, 1.0).unwrap();
        draw_garden(
            &mut dst,
            &circle,
            &scene.garden,
            screen,
            GardenView {
                view,
                dpi,
                dark,
                reduced,
                now,
            },
        );
    }
    if scene.style.paws {
        let prints = &scene.prints[surface.index()];
        let paw = paw_shape();
        let pigment = if dark {
            paint(0xe8b096, 203)
        } else {
            paint(0x95664b, 202)
        };
        let rim = if dark {
            paint(0x593d34, 165)
        } else {
            paint(0xffe8cc, 177)
        };
        let stroke = Stroke {
            width: 0.65,
            ..Default::default()
        };
        // 4 is the maximum stamp scale, including the bounds of the antialiased ink stroke.
        let pad = 7.0 * 4.0 + 1.0;
        let y0 = bucket(view[1] - pad);
        let y1 = bucket(view[1] + height as f32 / dpi + pad);
        for x in bucket(view[0] - pad)..=bucket(view[0] + width as f32 / dpi + pad) {
            for stamps in prints.buckets.range((x, y0)..=(x, y1)).map(|(_, s)| s) {
                for print in stamps {
                    let pose = screen
                        .pre_translate(print.center[0], print.center[1])
                        .pre_rotate(print.angle.to_degrees())
                        .pre_scale(print.scale, print.scale);
                    dst.stroke_path(&paw, &rim, &stroke, pose, None);
                    dst.fill_path(&paw, &pigment, FillRule::Winding, pose, None);
                }
            }
        }
    }
    dst.pixels()
        .iter()
        .map(|c| u32::from_le_bytes([c.blue(), c.green(), c.red(), c.alpha()]))
        .collect()
}
