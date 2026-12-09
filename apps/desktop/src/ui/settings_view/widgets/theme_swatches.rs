//! 概览「百宝袋主题」材质渐变色卡、四角圆角遮罩与主题选择条。

use super::super::SettingsSyncFlags;
use super::v3_expand::layout_ellipsized_line;
use crate::config::{DesktopSkinPreset, Settings};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    ensure_contrast_over, linear_premul, mix_rgb, paint_crisp_galley, paint_selection_check_badge,
    sfont_w, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

/// 四角平滑圆角遮罩：用外部底色覆盖矩形四角外沿，并附 1 物理像素内侧透明 AA 羽化裙边，消除无 MSAA 圆角锯齿。
pub(super) fn paint_rounded_corner_mask(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    outer_bg: Color32,
) {
    let r = radius
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5)
        .max(0.0);
    if r <= 0.5 {
        return;
    }
    const SEGS: usize = 16;
    let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
    let aa = (0.95 * px).min(r * 0.35);
    let r_inner = (r - aa).max(0.2);
    let mut mesh = egui::Mesh::default();
    let pad = 0.75_f32;
    let corners = [
        // NW
        (
            Pos2::new(rect.left() - pad, rect.top() - pad),
            Pos2::new(rect.left() + r, rect.top() + r),
            std::f32::consts::PI,
            std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        ),
        // NE
        (
            Pos2::new(rect.right() + pad, rect.top() - pad),
            Pos2::new(rect.right() - r, rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        // SE
        (
            Pos2::new(rect.right() + pad, rect.bottom() + pad),
            Pos2::new(rect.right() - r, rect.bottom() - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        // SW
        (
            Pos2::new(rect.left() - pad, rect.bottom() + pad),
            Pos2::new(rect.left() + r, rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
    ];
    for (corner, arc_center, a0, a1) in corners {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, outer_bg);
        for i in 0..=SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / SEGS as f32);
            let dir = Vec2::new(a.cos(), a.sin());
            mesh.colored_vertex(arc_center + dir * r, outer_bg);
            mesh.colored_vertex(arc_center + dir * r_inner, Color32::TRANSPARENT);
        }
        for i in 0..SEGS as u32 {
            let o0 = base + 1 + i * 2;
            let f0 = o0 + 1;
            let o1 = o0 + 2;
            let f1 = o0 + 3;
            mesh.add_triangle(base, o0, o1);
            mesh.add_triangle(o0, f0, f1);
            mesh.add_triangle(o0, f1, o1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}


fn paint_swatch_gradient_2x2(
    clip: &egui::Painter,
    rect: Rect,
    tl: Color32,
    tr: Color32,
    bl: Color32,
    br: Color32,
) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), tl);
    mesh.colored_vertex(rect.right_top(), tr);
    mesh.colored_vertex(rect.left_bottom(), bl);
    mesh.colored_vertex(rect.right_bottom(), br);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    clip.add(egui::Shape::mesh(mesh));
}

fn paint_swatch_gradient_3x3(
    clip: &egui::Painter,
    rect: Rect,
    colors: &[[Color32; 3]; 3],
) {
    let mut mesh = egui::Mesh::default();
    let xs = [rect.left(), rect.center().x, rect.right()];
    let ys = [rect.top(), rect.center().y, rect.bottom()];
    for row in 0..3 {
        for col in 0..3 {
            mesh.colored_vertex(Pos2::new(xs[col], ys[row]), colors[row][col]);
        }
    }
    for row in 0..2u32 {
        for col in 0..2u32 {
            let tl = row * 3 + col;
            let tr = tl + 1;
            let bl = tl + 3;
            let br = bl + 1;
            mesh.add_triangle(tl, tr, bl);
            mesh.add_triangle(tr, br, bl);
        }
    }
    clip.add(egui::Shape::mesh(mesh));
}

struct ThemeSwatchStyle {
    center_bg: Color32,
    preferred_ink: Color32,
    border: Color32,
    text_pill: Option<Color32>,
}

fn paint_theme_swatch_visual(
    painter: &egui::Painter,
    rect: Rect,
    preset: DesktopSkinPreset,
    pal: &SettingsPalette,
) -> ThemeSwatchStyle {
    let rad = 10.0_f32;
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let style = match preset {
        DesktopSkinPreset::ClassicBlack => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0x1C, 0x1F, 0x26),
                Color32::from_rgb(0x18, 0x1B, 0x22),
                Color32::from_rgb(0x15, 0x17, 0x1C),
                Color32::from_rgb(0x12, 0x14, 0x18),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x17, 0x19, 0x1F),
                preferred_ink: Color32::from_rgb(248, 250, 252),
                border: Color32::from_rgb(56, 61, 72),
                text_pill: None,
            }
        }
        DesktopSkinPreset::WarmPorcelain => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xFB, 0xF3, 0xE6),
                Color32::from_rgb(0xF9, 0xEF, 0xDF),
                Color32::from_rgb(0xF4, 0xE7, 0xD4),
                Color32::from_rgb(0xF2, 0xE4, 0xCE),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xF7, 0xEB, 0xDA),
                preferred_ink: Color32::from_rgb(64, 50, 38),
                border: Color32::from_rgb(224, 206, 182),
                text_pill: None,
            }
        }
        DesktopSkinPreset::MistMica => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xF4, 0xF7, 0xFB),
                Color32::from_rgb(0xEE, 0xF3, 0xF9),
                Color32::from_rgb(0xE8, 0xEE, 0xF6),
                Color32::from_rgb(0xE4, 0xEB, 0xF4),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xEC, 0xF1, 0xF8),
                preferred_ink: Color32::from_rgb(42, 54, 70),
                border: Color32::from_rgb(202, 214, 228),
                text_pill: None,
            }
        }
        DesktopSkinPreset::MochaNight => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0x26, 0x35, 0x3D),
                Color32::from_rgb(0x22, 0x30, 0x38),
                Color32::from_rgb(0x1E, 0x2B, 0x32),
                Color32::from_rgb(0x1B, 0x27, 0x2E),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x20, 0x2E, 0x35),
                preferred_ink: Color32::from_rgb(240, 246, 249),
                border: Color32::from_rgb(64, 84, 95),
                text_pill: None,
            }
        }
        DesktopSkinPreset::FluidCloud => {
            let aurora = [
                [
                    Color32::from_rgb(0x1E, 0x2B, 0x58),
                    Color32::from_rgb(0x36, 0x40, 0x84),
                    Color32::from_rgb(0x29, 0x6B, 0x8C),
                ],
                [
                    Color32::from_rgb(0x2A, 0x36, 0x70),
                    Color32::from_rgb(0x3B, 0x43, 0x88),
                    Color32::from_rgb(0x32, 0x60, 0x8E),
                ],
                [
                    Color32::from_rgb(0x20, 0x44, 0x78),
                    Color32::from_rgb(0x44, 0x3E, 0x84),
                    Color32::from_rgb(0x22, 0x4E, 0x74),
                ],
            ];
            paint_swatch_gradient_3x3(&clip, rect, &aurora);
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x3B, 0x43, 0x88),
                preferred_ink: Color32::from_rgb(250, 252, 255),
                border: Color32::from_rgb(88, 100, 164),
                text_pill: None,
            }
        }
        DesktopSkinPreset::SakuraMist => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xFC, 0xEB, 0xF0),
                Color32::from_rgb(0xFA, 0xE5, 0xEC),
                Color32::from_rgb(0xF6, 0xDD, 0xE6),
                Color32::from_rgb(0xF4, 0xD8, 0xE2),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xF8, 0xE2, 0xE9),
                preferred_ink: Color32::from_rgb(92, 42, 62),
                border: Color32::from_rgb(232, 198, 210),
                text_pill: None,
            }
        }
        DesktopSkinPreset::LiquidGlass => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xEF, 0xF6, 0xFC),
                Color32::from_rgb(0xE8, 0xF3, 0xFB),
                Color32::from_rgb(0xE2, 0xEF, 0xF9),
                Color32::from_rgb(0xDD, 0xEC, 0xF8),
            );
            // 顶部细微玻璃高光线，表达液态玻璃通透质感
            clip.line_segment(
                [
                    Pos2::new(rect.left() + rad * 0.85, rect.top() + 1.5),
                    Pos2::new(rect.right() - rad * 0.85, rect.top() + 1.5),
                ],
                Stroke::new(1.0_f32, Color32::from_rgb(252, 254, 255)),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xE6, 0xF1, 0xFA),
                preferred_ink: Color32::from_rgb(30, 52, 74),
                border: Color32::from_rgb(186, 210, 232),
                text_pill: None,
            }
        }
        DesktopSkinPreset::FollowDaylight => {
            let daylight = [
                [
                    Color32::from_rgb(0xF6, 0xDF, 0xC2),
                    Color32::from_rgb(0xA4, 0xA6, 0xB8),
                    Color32::from_rgb(0x36, 0x48, 0x66),
                ],
                [
                    Color32::from_rgb(0xD6, 0xBE, 0xAE),
                    Color32::from_rgb(0x7B, 0x8B, 0xA8),
                    Color32::from_rgb(0x26, 0x34, 0x4B),
                ],
                [
                    Color32::from_rgb(0x98, 0x98, 0xAC),
                    Color32::from_rgb(0x52, 0x62, 0x80),
                    Color32::from_rgb(0x1E, 0x2A, 0x40),
                ],
            ];
            paint_swatch_gradient_3x3(&clip, rect, &daylight);
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x26, 0x34, 0x4B),
                preferred_ink: Color32::from_rgb(250, 252, 255),
                border: Color32::from_rgb(138, 148, 168),
                text_pill: Some(linear_premul(Color32::from_rgb(18, 26, 40), 0.70)),
            }
        }
    };
    paint_rounded_corner_mask(painter, rect, rad, pal.card_bg);
    painter.rect_stroke(rect, rad, Stroke::new(1.0_f32, style.border), StrokeKind::Inside);
    style
}


/// 概览「百宝袋主题」响应式材质主题色卡条（宽窗 1×8 单行紧凑排布，窄窗回落 2×4，纯材质渐变 + 居中主题名 + 松绿选中外框与对勾）。
pub(in crate::ui::settings_view) fn render_overview_theme_swatches(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
    col_gap: f32,
    row_gap: f32,
    swatch_h: f32,
) {
    let presets = DesktopSkinPreset::ALL;
    let avail_w = ui.available_width().max(120.0);
    let cols = if avail_w >= 540.0 { 8usize } else { 4usize };
    let eff_col_gap = if cols == 8 { col_gap.min(6.0) } else { col_gap };
    let eff_swatch_h = if cols == 8 {
        44.0_f32
    } else {
        swatch_h.max(46.0)
    };
    let tile_w = ((avail_w - eff_col_gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(48.0);
    let role = if cols == 8 || tile_w < 72.0 {
        TypeRole::Caption
    } else {
        TypeRole::Callout
    };

    for (row_idx, chunk) in presets.chunks(cols).enumerate() {
        if row_idx > 0 {
            ui.add_space(row_gap);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = eff_col_gap;
            for &preset in chunk {
                let selected =
                    settings.desktop_skin == preset && settings.custom_theme_pack_id.is_none();
                let (sw, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, eff_swatch_h), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        selected,
                        preset.label(),
                    )
                });
                let painter = ui.painter();
                let style = paint_theme_swatch_visual(painter, sw, preset, pal);

                let lbl_col = ensure_contrast_over(style.preferred_ink, style.center_bg, 4.5);
                let g = layout_ellipsized_line(
                    painter,
                    preset.label(),
                    sfont_w(role, if selected { Weight::Bold } else { Weight::Medium }),
                    lbl_col,
                    (tile_w - 6.0).max(24.0),
                );
                let text_pos = Pos2::new(
                    sw.center().x - g.size().x * 0.5,
                    sw.center().y - g.size().y * 0.5,
                );
                let clip = painter.clip_rect().intersect(sw.shrink(1.0));
                let inner_p = painter.with_clip_rect(clip);
                if let Some(pill_fill) = style.text_pill {
                    let pill_w = (g.size().x + 10.0).min(sw.width() - 4.0);
                    let pill_h = (g.size().y + 5.0).min(sw.height() - 8.0);
                    let pill_r = Rect::from_center_size(sw.center(), Vec2::new(pill_w, pill_h));
                    inner_p.rect_filled(pill_r, 6.0, pill_fill);
                }
                paint_crisp_galley(&inner_p, text_pos, g, lbl_col);

                if selected {
                    painter.rect_stroke(
                        sw.expand(1.5),
                        11.0,
                        Stroke::new(2.0_f32, pal.caramel),
                        StrokeKind::Inside,
                    );
                    let badge_r = if eff_swatch_h <= 46.0 { 5.0 } else { 5.8 };
                    let badge_inset = if eff_swatch_h <= 46.0 { 7.5 } else { 8.5 };
                    paint_selection_check_badge(
                        painter,
                        Pos2::new(sw.right() - badge_inset, sw.top() + badge_inset),
                        badge_r,
                        pal.caramel,
                    );
                } else if resp.hovered() || resp.has_focus() {
                    painter.rect_stroke(
                        sw.expand(1.2),
                        10.8,
                        Stroke::new(1.5_f32, mix_rgb(pal.card_bg, pal.caramel, 0.72)),
                        StrokeKind::Inside,
                    );
                }

                if resp.clicked() && !selected {
                    settings.desktop_skin = preset;
                    settings.custom_theme_pack_id = None;
                    settings.desktop_skin_opacity_pct = None;
                    settings.desktop_skin_blur_override = None;
                    flags.extra_commands.push(StageCommand::SelectThemePack(None));
                    flags.theme_pack_changed = true;
                    flags.settings_changed = true;
                }
            }
        });
    }
}
