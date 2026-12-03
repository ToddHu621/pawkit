//! AI 额度进度环绘制、空态矢量仪表与本地按钮/胶囊控件。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint, paint_sparkle_4pt};
use super::super::*;
use super::provider_logo::quota_semantic_color;
use crate::assist::ai_quota::AiDisplayMode;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 绘制抗锯齿同心双环额度仪表（保留外部签名兼容）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn paint_concentric_quota_rings(
    painter: &egui::Painter,
    center: Pos2,
    outer_radius: f32,
    rings: &[(String, f32)],
    mode: AiDisplayMode,
    brand_rgb: [u8; 3],
    depleted: bool,
    skin: &DesktopSkinPalette,
    s: f32,
    center_primary: &str,
    center_sub: &str,
) {
    let rem_pct = rings.first().map(|(_, p)| *p).unwrap_or(0.0);
    let used = (100.0 - rem_pct).clamp(0.0, 100.0);
    let shown = match mode {
        AiDisplayMode::Remaining => rem_pct.clamp(0.0, 100.0),
        AiDisplayMode::Used => used,
    };
    let alert_red = ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
    let arc_col = if depleted {
        alert_red
    } else {
        quota_semantic_color(used, brand_rgb, skin)
    };
    paint_hero_quota_ring(
        painter,
        center,
        outer_radius,
        5.8 * s,
        if rings.is_empty() { 0.0 } else { shown / 100.0 },
        arc_col,
        depleted,
        skin,
        s,
        center_primary,
        center_sub,
    );
}

/// 绘制主视图大号单环额度仪表：
/// - 柔和同色相浅底轨道（浅色 16% / 深色 22%）+ 12 点顺时针圆端主进度弧；
/// - 环心居中展示大号加粗百分比数字 + 基线对齐 `%` + 副标签（`可用额度` / `已用额度`）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_hero_quota_ring(
    painter: &egui::Painter,
    center: Pos2,
    outer_radius: f32,
    stroke_w: f32,
    fraction: f32,
    arc_col: Color32,
    depleted: bool,
    skin: &DesktopSkinPalette,
    s: f32,
    center_primary: &str,
    center_sub: &str,
) {
    let alert_red = ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
    let draw_arc_col = if depleted { alert_red } else { arc_col };
    let r = (outer_radius - stroke_w * 0.5).max(8.0 * s);
    let track_ratio = if skin.is_dark { 0.22 } else { 0.16 };
    let track_raw = mix_tint(skin.surface, draw_arc_col, track_ratio);
    let track_col = Color32::from_rgb(track_raw.r(), track_raw.g(), track_raw.b());

    painter.circle_stroke(center, r, Stroke::new(stroke_w, track_col));
    paint_ring_arc(painter, center, r, stroke_w, fraction, draw_arc_col);

    let inner_clear_w = ((outer_radius - stroke_w) * 2.0 - 6.0 * s).max(26.0 * s);
    let center_col = if depleted {
        alert_red
    } else {
        skin.text_primary
    };
    let sub_col = if depleted {
        alert_red
    } else {
        skin.text_secondary
    };

    let g_sub = if center_sub.is_empty() {
        None
    } else {
        Some(fit_single_line_galley(
            painter,
            center_sub,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            sub_col,
            inner_clear_w,
        ))
    };

    if let Some(num_str) = center_primary.strip_suffix('%') {
        let num_font = if num_str.len() >= 3 {
            tfont(Surface::Panel, TypeRole::Title2, s)
        } else {
            tfont(Surface::Panel, TypeRole::Numeral, s)
        };
        let g_num = painter.layout_no_wrap(num_str.to_string(), num_font, center_col);
        let g_pct = painter.layout_no_wrap(
            "%".to_string(),
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            center_col,
        );
        let gap_x = 1.0 * s;
        let total_w = g_num.size().x + gap_x + g_pct.size().x;
        if total_w <= inner_clear_w + 4.0 * s {
            let num_ink_h = g_num.mesh_bounds.height().max(g_num.size().y * 0.72);
            let (sub_ink_h, gap_y) = match &g_sub {
                Some(gs) => (gs.mesh_bounds.height().max(gs.size().y * 0.72), 3.0 * s),
                None => (0.0, 0.0),
            };
            let total_h = num_ink_h + gap_y + sub_ink_h;
            let top_ink_y = center.y - total_h * 0.5;
            let num_pos_y = top_ink_y - g_num.mesh_bounds.min.y;
            let baseline_y = num_pos_y + g_num.mesh_bounds.max.y;
            let pct_pos_y = baseline_y - g_pct.mesh_bounds.max.y;
            let left_x = center.x - total_w * 0.5;

            paint_crisp_galley(
                painter,
                Pos2::new(left_x, num_pos_y),
                g_num.clone(),
                center_col,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(left_x + g_num.size().x + gap_x, pct_pos_y),
                g_pct,
                center_col,
            );
            if let Some(gs) = g_sub {
                let sub_pos_y = (top_ink_y + num_ink_h + gap_y) - gs.mesh_bounds.min.y;
                paint_crisp_galley(
                    painter,
                    Pos2::new(center.x - gs.size().x * 0.5, sub_pos_y),
                    gs,
                    sub_col,
                );
            }
            return;
        }
    }

    let mut g_main = painter.layout_no_wrap(
        center_primary.to_string(),
        tfont(Surface::Panel, TypeRole::Title2, s),
        center_col,
    );
    for role in [TypeRole::Headline, TypeRole::Body, TypeRole::Callout, TypeRole::Caption] {
        if g_main.size().x <= inner_clear_w {
            break;
        }
        g_main = painter.layout_no_wrap(
            center_primary.to_string(),
            tfont_w(Surface::Panel, role, Weight::Bold, s),
            center_col,
        );
    }

    let main_ink_h = g_main.mesh_bounds.height().max(g_main.size().y * 0.72);
    let (sub_ink_h, gap_y) = match &g_sub {
        Some(gs) => (gs.mesh_bounds.height().max(gs.size().y * 0.72), 3.0 * s),
        None => (0.0, 0.0),
    };
    let total_h = main_ink_h + gap_y + sub_ink_h;
    let top_ink_y = center.y - total_h * 0.5;
    let main_pos_y = top_ink_y - g_main.mesh_bounds.min.y;
    paint_crisp_galley(
        painter,
        Pos2::new(center.x - g_main.size().x * 0.5, main_pos_y),
        g_main,
        center_col,
    );
    if let Some(gs) = g_sub {
        let sub_pos_y = (top_ink_y + main_ink_h + gap_y) - gs.mesh_bounds.min.y;
        paint_crisp_galley(
            painter,
            Pos2::new(center.x - gs.size().x * 0.5, sub_pos_y),
            gs,
            sub_col,
        );
    }
}

fn paint_ring_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_w: f32,
    fraction: f32,
    color: Color32,
) {
    let f = fraction.clamp(0.0, 1.0);
    if f <= 0.004 {
        return;
    }
    if f >= 0.996 {
        painter.circle_stroke(center, radius, Stroke::new(stroke_w, color));
        return;
    }
    let steps = ((f * 64.0).ceil() as usize).clamp(12, 64);
    let sweep = TAU * f;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = -FRAC_PI_2 + sweep * (i as f32 / steps as f32);
        pts.push(center + Vec2::new(radius * a.cos(), radius * a.sin()));
    }
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        painter.circle_filled(first, stroke_w * 0.5, color);
        painter.circle_filled(last, stroke_w * 0.5, color);
    }
    painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
}

pub(super) fn paint_ai_empty_gauge_art(painter: &egui::Painter, rect: Rect, skin: &DesktopSkinPalette, s: f32) {
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.42).max(11.0 * s);
    painter.circle_stroke(
        c,
        r,
        Stroke::new((2.2 * s).max(1.2), skin.rail_track),
    );
    paint_ring_arc(painter, c, r, 2.6 * s, 0.72, skin.text_secondary);
    paint_ring_arc(
        painter,
        c,
        (r - 4.8 * s).max(4.5 * s),
        2.0 * s,
        0.48,
        skin.text_muted,
    );
    paint_sparkle_4pt(painter, c, 4.4 * s, skin.text_primary);
    paint_sparkle_4pt(
        painter,
        c + Vec2::new(r * 0.72, -r * 0.68),
        2.5 * s,
        skin.text_muted,
    );
}

/// 主操作胶囊：严格使用 `skin.neutral_chip` 不透明填充、`0` 描边、高度夹在 `22.5..=29.0pt`。
pub(super) fn quota_primary_pill(ui: &mut egui::Ui, label: &str, s: f32) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let fg = skin.text_primary;
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
        fg,
    );
    let h = (24.5 * s).clamp(22.5, 29.0);
    let sz = Vec2::new(g.size().x + 18.0 * s, h);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            mix_tint(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(
            rect,
            sz.y * 0.5,
            Color32::from_rgb(bg.r(), bg.g(), bg.b()),
        );
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 紧凑辅助胶囊（翻页箭头 / 异常重试 / 检查配置，零描边）。
pub(super) fn quota_compact_chip(ui: &mut egui::Ui, label: &str, active: bool, s: f32) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let base_fg = if active {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        base_fg,
    );
    let sz = Vec2::new((g.size().x + 12.0 * s).max(22.0 * s), 22.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let r = sz.y * 0.5;
        let fg = if active || resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let bg = if active {
            skin.selected_pill
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter()
            .rect_filled(rect, r, Color32::from_rgb(bg.r(), bg.g(), bg.b()));
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 顶栏右侧圆形矢量刷新按钮（20pt 工具条内紧凑对齐，刷新中连续旋转）。
pub(super) fn quota_refresh_icon_btn(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    s: f32,
    spin_rad: f32,
    spinning: bool,
) -> egui::Response {
    let sz = Vec2::splat(19.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "刷新额度")
    });
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            let bg = if resp.is_pointer_button_down_on() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            ui.painter().circle_filled(
                rect.center(),
                sz.x * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
        }
        let icon_col = if resp.hovered() || spinning {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        island_paint::paint_reset_spin(
            ui.painter(),
            rect.center(),
            spin_rad,
            icon_col,
            0.82 * s,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 顶栏 20pt 账号分页翻页轻按钮（‹ / ›）。
pub(super) fn quota_strip_nav_btn(
    ui: &mut egui::Ui,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let sz = Vec2::splat(18.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            let bg = if resp.is_pointer_button_down_on() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            ui.painter().circle_filled(
                rect.center(),
                sz.x * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
        }
        let fg = if resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let g = ui.painter().layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
            fg,
        );
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
