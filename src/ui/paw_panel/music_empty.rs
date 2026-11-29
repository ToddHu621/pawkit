//! 无曲目信息时的静态封套插图。

use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};

use super::music_theme::MusicEmptyTheme;
use crate::ui::island_paint::paint_music_note_icon;
use crate::ui::theme::{build_rounded_vgrad_mesh, mix_rgb};

/// 在左侧封面槽 `cover_rect` 内按等比绘制黑胶露出封套插图（不越界、带柔影与不透明边线）。
pub(super) fn paint_cover_in_rect(
    painter: &egui::Painter,
    cover_rect: Rect,
    s: f32,
    theme: MusicEmptyTheme,
) {
    if !cover_rect.is_positive() {
        return;
    }
    let unit = cover_rect.width().min(cover_rect.height());
    if unit < 16.0 {
        return;
    }

    // 唱片封套与右侧探出的哑光黑胶整体居中落于 cover_rect 内，左右留出羽化安全边距。
    let sleeve_sz = unit * 0.71;
    let record_r = sleeve_sz * 0.485;
    let record_dx = sleeve_sz * 0.365;
    let peek = (record_dx + record_r - sleeve_sz * 0.5).max(0.0);
    let sleeve_center = Pos2::new(
        cover_rect.center().x - peek * 0.5,
        cover_rect.center().y - unit * 0.025,
    );
    let sleeve = Rect::from_center_size(sleeve_center, Vec2::splat(sleeve_sz));

    let shadow_center = Pos2::new(cover_rect.center().x, sleeve.bottom() + unit * 0.012);
    for (rx_ratio, ry_ratio, alpha) in [
        (0.46, 0.050, 10),
        (0.40, 0.034, 16),
        (0.33, 0.021, 24),
    ] {
        painter.add(egui::Shape::ellipse_filled(
            shadow_center,
            Vec2::new(unit * rx_ratio, unit * ry_ratio),
            Color32::from_black_alpha(alpha),
        ));
    }

    paint_record(painter, sleeve.center() + Vec2::new(record_dx, 0.0), record_r);

    let corner = (sleeve_sz * 0.085).max(2.0);
    painter.rect_filled(sleeve, corner, theme.sleeve_bottom);
    let inset = (0.5 * s).min(sleeve_sz * 0.04);
    let face = sleeve.shrink(inset);
    if let Some(gradient) = build_rounded_vgrad_mesh(
        face,
        (corner - inset).max(1.0),
        theme.sleeve_top,
        theme.sleeve_bottom,
        face.height(),
        false,
    ) {
        painter.add(gradient);
    }
    painter.rect_stroke(
        sleeve,
        corner,
        Stroke::new((1.0 * s).max(1.0), theme.sleeve_rim),
        StrokeKind::Inside,
    );

    let note_sz = sleeve_sz * 0.38;
    let note_center = sleeve.center() - Vec2::new(sleeve_sz * 0.011, 0.0);
    paint_music_note_icon(
        painter,
        note_center + Vec2::new(0.0, sleeve_sz * 0.011),
        note_sz,
        mix_rgb(theme.note, theme.sleeve_top, 0.38),
    );
    paint_music_note_icon(painter, note_center, note_sz, theme.note);
}

fn paint_record(painter: &egui::Painter, center: Pos2, radius: f32) {
    // 纹路随角度反光，浅色中心标签从封套右侧露出一点。
    const SEGMENTS: u32 = 64;
    const GROOVES: [(f32, f32); 13] = [
        (0.32, 29.0),
        (0.41, 24.0),
        (0.47, 37.0),
        (0.50, 23.0),
        (0.57, 36.0),
        (0.61, 24.0),
        (0.68, 36.0),
        (0.71, 24.0),
        (0.79, 34.0),
        (0.82, 22.0),
        (0.91, 29.0),
        (0.965, 17.0),
        (1.0, 40.0),
    ];
    let light = Vec2::angled(-0.70);
    let feather = 0.75 / painter.ctx().pixels_per_point();
    let rings = GROOVES.len() as u32 + 1;
    let mut record = egui::Mesh::default();
    for segment in 0..=SEGMENTS {
        let dir = Vec2::angled(std::f32::consts::TAU * segment as f32 / SEGMENTS as f32);
        let toward_light = dir.dot(light);
        let sheen = 54.0 * toward_light.max(0.0).powi(12)
            + 19.0 * (-toward_light).max(0.0).powi(10);
        for (fraction, shade) in GROOVES {
            let gray = (shade + sheen * (0.7 + 0.3 * fraction)).round() as u8;
            record.colored_vertex(
                center + dir * (radius * fraction),
                Color32::from_rgb(gray.saturating_sub(2), gray, gray + 3),
            );
        }
        record.colored_vertex(center + dir * (radius + feather), Color32::TRANSPARENT);
        if segment > 0 {
            let start = (segment - 1) * rings;
            for ring in 0..rings - 1 {
                let inner = start + ring;
                let next = inner + rings;
                record.add_triangle(inner, inner + 1, next);
                record.add_triangle(next, inner + 1, next + 1);
            }
        }
    }
    painter.add(egui::Shape::mesh(record));
    painter.circle_filled(center, radius * 0.37, Color32::from_rgb(209, 201, 190));
    painter.circle_filled(
        center - Vec2::new(radius * 0.025, radius * 0.03),
        radius * 0.33,
        Color32::from_rgb(248, 244, 237),
    );
}
