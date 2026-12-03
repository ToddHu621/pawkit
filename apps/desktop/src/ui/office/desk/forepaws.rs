use super::kinematics::PawPose;
use super::MOUSE_PAW;
use crate::pet::behavior::StageEvaluator;
use crate::pet::jb6_book::FRAME_SIZE;
use crate::pet::office::PawSample;
use eframe::egui::{
    self, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureOptions,
    Vec2,
};

const JINBAO_PAWS: [PawSample; 2] = [
    PawSample {
        origin: [91, 200], size: [29, 41],
        edges: [(10.0, 24.0), (8.0, 25.0), (7.0, 25.0), (5.0, 25.0), (3.5, 25.5), (6.0, 24.0)],
    },
    PawSample {
        origin: [114, 200], size: [29, 42],
        edges: [(6.0, 25.0), (5.0, 25.5), (5.0, 25.0), (4.0, 24.0), (3.5, 26.0), (5.0, 25.0)],
    },
];

const TABBY_PAWS: [PawSample; 2] = [
    PawSample {
        origin: [114, 198], size: [27, 44],
        edges: [(9.0, 23.0), (8.0, 23.0), (7.0, 24.0), (7.0, 24.0), (6.0, 23.0), (9.0, 20.0)],
    },
    PawSample {
        origin: [133, 198], size: [26, 44],
        edges: [(7.0, 22.0), (6.0, 22.0), (5.0, 22.0), (5.0, 21.0), (5.0, 22.0), (6.0, 19.0)],
    },
];

pub(super) fn front_paw_textures(painter: &Painter, stage: &StageEvaluator, tabby: bool) -> [TextureHandle; 2] {
    let frame = stage.atlas.key_frame("frontsit", 0, false);
    let samples = stage.atlas.office.as_ref()
        .map(|office| office.paws)
        .unwrap_or(if tabby { TABBY_PAWS } else { JINBAO_PAWS });
    samples.map(|sample| {
        let [width, height] = sample.size;
        let [x, y] = sample.origin;
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let at = 5.0 * row as f32 / (height - 1) as f32;
            let edge = (at.floor() as usize).min(4);
            let ((l0, r0), (l1, r1)) = (sample.edges[edge], sample.edges[edge + 1]);
            let left = egui::lerp(l0..=l1, at - edge as f32);
            let right = egui::lerp(r0..=r1, at - edge as f32);
            let wrist_fade = (row as f32 / 5.5).clamp(0.0, 1.0);
            for col in 0..width {
                let u = col as f32 + 0.5;
                let edge_fade = ((u - left).min(right - u) / 1.8).clamp(0.0, 1.0);
                let fade = edge_fade * wrist_fade;
                let offset = ((y + row) * FRAME_SIZE + x + col) * 4;
                pixels.extend(frame.pixels[offset..offset + 4].iter().map(|value| {
                    (f32::from(*value) * fade).round() as u8
                }));
            }
        }
        let art = ColorImage::from_rgba_premultiplied(sample.size, &pixels);
        painter.ctx().load_texture("office-front-paw", art, TextureOptions::LINEAR)
    })
}

fn paw_hit_radius(half_width: f32, scale: f32) -> f32 {
    (half_width * 0.78).max(7.0) * scale
}

pub(super) type PawBands = [(Pos2, f32, f32); 6];

pub(super) struct Forepaw {
    pub(super) bands: PawBands,
    pub(super) pose: PawPose,
    pub(super) contact: Pos2,
    pub(super) pressure: f32,
}

pub(super) fn compress_toes(bands: &mut PawBands, pressure: f32) {
    // The fur spreads at the pad while the planted toe and shoulder stay put.
    let toe = bands[5].0;
    for (idx, (row, spread)) in bands[3..].iter_mut().zip([0.035_f32, 0.10, 0.075]).enumerate() {
        if idx < 2 {
            row.0 = row.0.lerp(toe, 0.16 * pressure);
        }
        row.2 *= 1.0 + spread * pressure;
    }
}

pub(super) fn paw_bounds(paws: &[Forepaw; 2], scale: f32) -> Rect {
    let mut bounds = Rect::NOTHING;
    for paw in paws {
        for &(center, _, width) in &paw.bands {
            let diameter = 2.0 * paw_hit_radius(width, scale);
            bounds = bounds.union(Rect::from_center_size(center, Vec2::splat(diameter)));
        }
    }
    bounds
}

pub(super) fn paws_contain(paws: &[Forepaw; 2], scale: f32, point: Pos2) -> bool {
    paws.iter().any(|paw| paw.bands.windows(2).any(|pair| {
        let (a, _, wa) = pair[0];
        let (b, _, wb) = pair[1];
        point_in_capsule(point, a, paw_hit_radius(wa, scale), b, paw_hit_radius(wb, scale))
    }))
}

fn point_in_capsule(point: Pos2, a: Pos2, ra: f32, b: Pos2, rb: f32) -> bool {
    let ab = b - a;
    let len_sq = ab.length_sq();
    let t = if len_sq > 1e-6 {
        ((point - a).dot(ab) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = a + ab * t;
    let radius = egui::lerp(ra..=rb, t);
    point.distance_sq(closest) <= radius * radius
}

pub(super) fn paw_bands(
    index: usize,
    wrist: Pos2,
    contact: Pos2,
    scale: f32,
    pose: PawPose,
) -> [(Pos2, f32, f32); 6] {
    let toe = contact - Vec2::new(0.0, pose.lift * scale);
    let direction = (toe - wrist).normalized();
    let grip = pose.mouse_grip();
    // The foreleg comes out of the chest. Let the paw turn toward the mouse buttons at the wrist.
    let palm_axis = egui::lerp(direction..=Vec2::new(0.0, 1.0), 0.86 * grip).normalized();
    let end = toe + palm_axis * ((3.5 - 1.1 * grip) * scale);
    let start = wrist - direction * ((1.5 + 4.0 * grip) * scale);
    let pad_length = ((15.8 - 2.2 * pose.pressure - 2.8 * grip) * scale)
        .min(start.distance(end) * 0.65);
    let pad_root = end - palm_axis * pad_length;
    let side = if index == 0 { 1.0 } else { -1.0 };
    let across = Vec2::new(-direction.y, direction.x);
    let elbow = start.lerp(pad_root, 0.50)
        + across * side * (4.3 + 2.7 * grip + pose.lift * 0.38) * scale;
    let foreleg = |t| start.lerp(elbow, t).lerp(elbow.lerp(pad_root, t), t);
    [
        (start, 0.0, 11.5 + 1.3 * grip),
        (foreleg(0.32), 0.20, 11.7 + 0.9 * grip),
        (foreleg(0.67), 0.42, 10.5),
        (pad_root, 0.62, 11.2 - 1.6 * grip),
        (pad_root.lerp(end, 0.58), 0.82, 15.2 + pose.pressure - 2.8 * grip),
        (end, 1.0, 12.4 + pose.pressure - 4.4 * grip),
    ]
}

pub(super) fn jinbao_paw_bands(
    index: usize,
    wrist: Pos2,
    contact: Pos2,
    scale: f32,
    pose: PawPose,
) -> [(Pos2, f32, f32); 6] {
    // The portrait ends at the back of the keyboard. Bring each leg out of the lower
    // flank here, even when the head dips or the striking paw lifts off a key.
    let side = if index == MOUSE_PAW { -1.0 } else { 1.0 };
    let root = wrist + Vec2::new(side * 8.5, -4.0) * scale;
    let toe = contact + Vec2::new(0.0, (3.6 - pose.lift) * scale);
    let palm_depth = ((11.0 - pose.pressure) * scale).min((toe.y - root.y) * 0.58);
    let palm_lean = ((toe.x - root.x) * 0.24).clamp(-3.8 * scale, 3.8 * scale);
    let pad = toe - Vec2::new(palm_lean, palm_depth);
    // Most of the sideways reach is in the forearm. The paw rolls gently onto the keys.
    let bend = Pos2::new(
        egui::lerp(root.x..=pad.x, 0.72) + side * 1.5 * scale,
        egui::lerp(root.y..=pad.y, 0.31),
    );
    let forearm = |t| root.lerp(bend, t).lerp(bend.lerp(pad, t), t);
    [
        (root, 0.0, 12.4),
        (forearm(0.34), 0.22, 11.2),
        (forearm(0.68), 0.42, 10.0),
        (pad, 0.62, 9.4),
        (pad.lerp(toe, 0.57), 0.83, 10.2 + 0.5 * pose.pressure),
        (toe, 1.0, 9.1),
    ]
}

// The curved foreleg leads into a short paw whose size stays close to its resting size.
pub(super) fn paint_front_paw(
    painter: &Painter,
    texture: &TextureHandle,
    paw: &Forepaw,
    face_down: bool,
    scale: f32,
) {
    let bands = &paw.bands;
    let grip = paw.pose.mouse_grip();
    let pressure = paw.pressure;
    let shadow = (43.0 - 3.5 * paw.pose.lift).clamp(19.0, 43.0) + 55.0 * pressure;
    painter.add(Shape::ellipse_filled(
        paw.contact + Vec2::new(0.0, (2.1 - 0.6 * grip + 0.9 * pressure) * scale),
        Vec2::new(9.6 - 2.8 * grip - 1.1 * pressure, 3.3 - 0.9 * grip - 1.1 * pressure) * scale,
        Color32::from_black_alpha(shadow as u8),
    ));
    let mut mesh = Mesh::with_texture(texture.id());
    for (index, &(center, v, half_width)) in bands.iter().enumerate() {
        let before = bands[index.saturating_sub(1)].0;
        let after = bands[(index + 1).min(bands.len() - 1)].0;
        let tangent = (after - before).normalized();
        let (across, color) = if face_down {
            // Blend only the short overlap with the chest fur. The toes keep their
            // full texture contrast and still land at the input contact.
            let overlap = ((center.y - bands[0].0.y) / (7.0 * scale)).clamp(0.0, 1.0);
            let tint = Color32::WHITE.gamma_multiply(crate::ui::motion::smoothstep(overlap));
            (Vec2::new(-1.0, tangent.x * 0.26).normalized(), tint)
        } else {
            (Vec2::new(-tangent.y, tangent.x), Color32::WHITE)
        };
        let offset = across * half_width * scale;
        for (pos, u) in [(center + offset, 0.0), (center - offset, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: Pos2::new(u, v), color });
        }
        if index > 0 {
            let start = (index as u32 - 1) * 2;
            mesh.add_triangle(start, start + 1, start + 2);
            mesh.add_triangle(start + 1, start + 3, start + 2);
        }
    }
    painter.add(Shape::mesh(mesh));
}
