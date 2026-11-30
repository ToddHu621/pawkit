use crate::pet::jb6_book::EdgeEye;
use eframe::egui::{self, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureId};
use std::time::Duration;

// Unequal gaps keep the paired eyelids from looking like a ticking status light.
fn blink_at(time: f64) -> (f32, Duration) {
    let phase = time.rem_euclid(14.0);
    for start in [3.4, 8.6, 12.8] {
        if phase < start {
            return (0.0, Duration::from_secs_f64(start - phase));
        }
        let elapsed = phase - start;
        if elapsed < 0.24 {
            let closed = if elapsed < 0.085 { elapsed / 0.085 }
                else if elapsed <= 0.115 { 1.0 }
                else { (0.24 - elapsed) / 0.125 };
            return (crate::ui::motion::smoothstep(closed as f32), Duration::from_millis(16));
        }
    }
    (0.0, Duration::from_secs_f64(17.4 - phase))
}

pub(super) fn paint(painter: &Painter, texture: TextureId, rect: Rect, eyes: &[EdgeEye; 2], mirrored: bool) {
    let (closed, next) = blink_at(painter.ctx().input(|i| i.time));
    painter.ctx().request_repaint_after(next);
    if closed == 0.0 { return; }
    paint_lids(painter, texture, rect, eyes, mirrored, closed);
}

pub(crate) fn paint_lids(painter: &Painter, texture: TextureId, rect: Rect, eyes: &[EdgeEye; 2], mirrored: bool, closed: f32) {
    let screen = |uv: Pos2| Pos2::new(rect.left() + (if mirrored { 1.0 - uv.x } else { uv.x }) * rect.width(),
                                     rect.top() + uv.y * rect.height());
    let mut mesh = Mesh::with_texture(texture);
    let mut creases = Vec::new();
    for eye in eyes {
        let uv = |u: f32, v: f32| Pos2::new(eye.x + u * eye.rx, eye.y + u * eye.slant + v * eye.ry);
        let mut crease = Vec::new();
        for col in 0..=16 {
            let u = (col as f32 - 8.0) / 8.0;
            let h = (1.0 - u * u).max(0.0).sqrt();
            let seam = 0.28 * h * h;
            let lid = |v: f32| egui::lerp(v..=seam, closed * 0.99);
            let first = mesh.vertices.len() as u32;
            // Fixed outer samples supply fur on each side. Only the iris band contracts.
            for (from, to) in [(-2.0, -2.0), (-h, lid(-h)), (h, lid(h)), (2.0, 2.0)] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: screen(uv(u, to)), uv: uv(u, from), color: Color32::WHITE,
                });
            }
            if col > 0 {
                for row in 0..3 {
                    let i = first + row;
                    mesh.add_triangle(i - 4, i, i + 1);
                    mesh.add_triangle(i - 4, i + 1, i - 3);
                }
            }
            if u.abs() <= 0.875 { crease.push(screen(uv(u, lid(-h)))); }
        }
        creases.push(crease);
    }
    painter.add(Shape::mesh(mesh));
    for crease in creases {
        painter.add(Shape::line(crease, Stroke::new(0.7_f32, Color32::from_black_alpha((115.0 * closed * closed) as u8))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blink_closes_reopens_and_sleeps_between_events() {
        assert_eq!(blink_at(1.0).0, 0.0);
        assert!(blink_at(1.0).1 > Duration::from_secs(2));
        for start in [3.4, 8.6, 12.8] {
            assert!(blink_at(start + 0.04).0 > 0.0);
            assert_eq!(blink_at(start + 0.10).0, 1.0);
            assert!(blink_at(start + 0.20).0 < 0.5);
            assert_eq!(blink_at(start + 0.25).0, 0.0);
        }
    }
}
