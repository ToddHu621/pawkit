use eframe::egui::{
    self, Color32, Mesh, Painter, Pos2, Rect, Shape, TextureId, Vec2,
};

// Distances in the same desk coordinates as the projected key caps.
const GAZE_RANGE: f32 = 43.0;
const EYE_WIDTH: f32 = 7.5;
const EYE_HEIGHT: f32 = 5.5;
const GRID: usize = 8;
const MAX_PUPIL_TRAVEL: Vec2 = Vec2::new(2.7, 1.0);

#[derive(Default)]
pub(crate) struct OfficeGaze {
    horizontal: f32,
    target: f32,
}

impl OfficeGaze {
    pub(crate) fn key_direction(key_x: f32, face_x: f32) -> f32 {
        ((key_x - face_x) / GAZE_RANGE).clamp(-1.0, 1.0)
    }

    pub(crate) fn horizontal(&self) -> f32 {
        self.horizontal
    }

    /// A short typing gap keeps the most recent gaze. After the pause, return to the centre.
    pub(crate) fn advance(&mut self, key_direction: Option<f32>, hold: bool, dt: f32) -> bool {
        if let Some(direction) = key_direction {
            self.target = direction;
        } else if !hold {
            self.target = 0.0;
        }

        let previous = self.horizontal;
        let approach_rate = if key_direction.is_some() || hold { 20.0 } else { 11.0 };
        let amount = 1.0 - (-approach_rate * dt.clamp(0.0, 1.0 / 30.0)).exp();
        self.horizontal += (self.target - self.horizontal) * amount;
        if (self.target - self.horizontal).abs() <= 0.008 {
            self.horizontal = self.target;
        }
        self.horizontal != previous
    }
}

/// Draw one texture, deforming its original pupils inside the eye windows. Each pixel is painted
/// once, so the same mesh also works for translucent transitions between the two head poses.
/// `eyes` uses pixel-centre coordinates on the source canvas, the same as `.petpack` landmarks.
pub(crate) fn paint_portrait(
    painter: &Painter,
    texture: TextureId,
    sprite: Rect,
    source_size: Vec2,
    eyes: &[[f32; 2]],
    direction: Vec2,
    tint: Color32,
) {
    painter.add(Shape::mesh(portrait_mesh(texture, sprite, source_size, eyes, direction, tint)));
}

fn portrait_mesh(
    texture: TextureId,
    sprite: Rect,
    source_size: Vec2,
    eyes: &[[f32; 2]],
    direction: Vec2,
    tint: Color32,
) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    let entire_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if eyes.len() != 2 || direction.length_sq() < 0.0001 {
        mesh.add_rect_with_uv(sprite, entire_uv, tint);
        return mesh;
    }
    let mut centers = [eyes[0], eyes[1]].map(|eye| Pos2::new(eye[0] + 0.5, eye[1] + 0.5));
    if centers[0].x > centers[1].x {
        centers.swap(0, 1);
    }
    let radii = Vec2::new(EYE_WIDTH, EYE_HEIGHT);
    let eye_bounds = centers.map(|center| Rect::from_center_size(center, radii * 2.0));
    let source_rect = Rect::from_min_size(Pos2::ZERO, source_size);
    if eye_bounds[0].right() >= eye_bounds[1].left() || !eye_bounds.iter().all(|eye| source_rect.contains_rect(*eye)) {
        mesh.add_rect_with_uv(sprite, entire_uv, tint);
        return mesh;
    }

    let travel = direction.clamp(-Vec2::splat(1.0), Vec2::splat(1.0)) * MAX_PUPIL_TRAVEL;
    let split_x = (eye_bounds[0].right() + eye_bounds[1].left()) * 0.5;
    for (side, (min_x, max_x)) in [(0.0, split_x), (split_x, source_size.x)].into_iter().enumerate() {
        let eye = eye_bounds[side];
        let regions = [
            Rect::from_min_max(Pos2::new(min_x, 0.0), Pos2::new(max_x, eye.top())),
            Rect::from_min_max(Pos2::new(min_x, eye.bottom()), Pos2::new(max_x, source_size.y)),
            Rect::from_min_max(Pos2::new(min_x, eye.top()), eye.left_bottom()),
            Rect::from_min_max(eye.right_top(), Pos2::new(max_x, eye.bottom())),
        ];
        for region in regions {
            let uv = |point: Pos2| (point.to_vec2() / source_size).to_pos2();
            let dst = |point: Pos2| sprite.min + (point.to_vec2() / source_size) * sprite.size();
            mesh.add_rect_with_uv(
                Rect::from_min_max(dst(region.min), dst(region.max)),
                Rect::from_min_max(uv(region.min), uv(region.max)),
                tint,
            );
        }
        add_eye_grid(&mut mesh, sprite, source_size, centers[side], travel, tint);
    }
    mesh
}

fn add_eye_grid(mesh: &mut Mesh, sprite: Rect, source_size: Vec2, center: Pos2, travel: Vec2, tint: Color32) {
    let base = mesh.vertices.len() as u32;
    let stride = (GRID + 1) as u32;
    for row in 0..=GRID {
        let y = row as f32 * 2.0 / GRID as f32 - 1.0;
        for column in 0..=GRID {
            let x = column as f32 * 2.0 / GRID as f32 - 1.0;
            let inside = (1.0 - x * x - y * y).max(0.0);
            let source = center + Vec2::new(x * EYE_WIDTH, y * EYE_HEIGHT);
            let destination = source + inside * inside * travel;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: sprite.min + destination.to_vec2() / source_size * sprite.size(),
                uv: (source.to_vec2() / source_size).to_pos2(),
                color: tint,
            });
            if row < GRID && column < GRID {
                let vertex = base + row as u32 * stride + column as u32;
                mesh.add_triangle(vertex, vertex + 1, vertex + stride);
                mesh.add_triangle(vertex + 1, vertex + stride + 1, vertex + stride);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_eyes_follow_the_latest_key_and_hold_across_a_pause() {
        let mut gaze = OfficeGaze::default();
        assert_eq!(OfficeGaze::key_direction(100.0, 143.0), -1.0);
        assert_eq!(OfficeGaze::key_direction(186.0, 143.0), 1.0);
        for _ in 0..20 {
            gaze.advance(Some(-1.0), true, 1.0 / 60.0);
        }
        assert!(gaze.horizontal() < -0.98);
        for _ in 0..8 {
            gaze.advance(None, true, 1.0 / 60.0);
        }
        assert_eq!(gaze.horizontal(), -1.0);
        for _ in 0..20 {
            gaze.advance(Some(1.0), true, 1.0 / 60.0);
        }
        assert!(gaze.horizontal() > 0.98);
        for _ in 0..45 {
            gaze.advance(None, false, 1.0 / 60.0);
        }
        assert_eq!(gaze.horizontal(), 0.0);
        assert!(!gaze.advance(None, false, 1.0 / 60.0));
    }

    #[test]
    fn office_eyes_leave_eyelid_boundaries_in_place() {
        let source_size = Vec2::splat(256.0);
        let sprite = Rect::from_min_size(Pos2::ZERO, source_size);
        let center = Pos2::new(133.5, 142.5);
        let texture = TextureId::Managed(0);
        let mut left = Mesh::with_texture(texture);
        let mut right = Mesh::with_texture(texture);
        add_eye_grid(&mut left, sprite, source_size, center, Vec2::new(-2.7, 1.0), Color32::WHITE);
        add_eye_grid(&mut right, sprite, source_size, center, Vec2::new(2.7, 1.0), Color32::WHITE);
        let middle = GRID / 2 * (GRID + 1) + GRID / 2;
        assert!(left.vertices[middle].pos.x < center.x && right.vertices[middle].pos.x > center.x);
        for (index, (a, b)) in left.vertices.iter().zip(&right.vertices).enumerate() {
            if index / (GRID + 1) == 0 || index / (GRID + 1) == GRID
                || index % (GRID + 1) == 0 || index % (GRID + 1) == GRID
            {
                assert_eq!(a.pos, b.pos);
            }
            assert_eq!(a.uv, b.uv);
        }
    }

    #[test]
    fn office_eye_mesh_covers_a_translucent_pose_once() {
        let source_size = Vec2::splat(256.0);
        let sprite = Rect::from_min_size(Pos2::ZERO, source_size);
        let tint = Color32::from_rgba_premultiplied(128, 128, 128, 128);
        let eyes = [[110.2, 126.3], [127.8, 125.7]];
        let mesh = portrait_mesh(TextureId::Managed(0), sprite, source_size, &eyes, Vec2::X, tint);
        assert!(mesh.is_valid());
        assert!(mesh.vertices.iter().all(|vertex| vertex.color == tint));
        let area: f32 = mesh.indices.as_chunks::<3>().0.iter().map(|triangle| {
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.vertices[i as usize].pos);
            let (ab, ac) = (b - a, c - a);
            (ab.x * ac.y - ab.y * ac.x).abs() * 0.5
        }).sum();
        assert!((area - sprite.area()).abs() < 0.5);
    }
}
