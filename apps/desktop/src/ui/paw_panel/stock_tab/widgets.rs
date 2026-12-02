//! 今日行情专属矢量图标、均线/虚线/渐层面积与分时迷你走势绘制原语、雾蓝/中性胶囊按钮与自选表列宽计算器。

use super::palette_fmt::{opaque_rgb, StockPalette};
use super::super::tab_helpers::fit_single_line_galley;
use super::super::*;
use crate::assist::stock_watch::{DailyBar, IntradaySeries};
use crate::ui::theme::{tfont_w, Surface, TypeRole, Weight};

pub(super) fn paint_candlestick_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    pal: StockPalette,
    s: f32,
) {
    let u = size / 24.0;
    let wick_w = (1.3 * s).max(1.0);
    let candles = [
        (-6.2 * u, -6.5 * u, 6.5 * u, -2.5 * u, 3.8 * u, pal.down_candle),
        (0.0, -9.0 * u, 5.2 * u, -5.8 * u, 1.8 * u, pal.up_candle),
        (6.2 * u, -4.5 * u, 8.2 * u, -1.6 * u, 5.4 * u, pal.up_candle),
    ];
    for (dx, high, low, top, bot, col) in candles {
        let x = center.x + dx;
        painter.line_segment(
            [Pos2::new(x, center.y + high), Pos2::new(x, center.y + low)],
            Stroke::new(wick_w, col),
        );
        let body = Rect::from_min_max(
            Pos2::new(x - 2.0 * u, center.y + top),
            Pos2::new(x + 2.0 * u, center.y + bot),
        );
        painter.rect_filled(body, 1.0 * u, col);
    }
}

pub(super) fn paint_search_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let r = size * 0.34;
    let c = center + Vec2::new(-size * 0.10, -size * 0.10);
    let st = Stroke::new((1.25 * s).max(1.0), color);
    painter.circle_stroke(c, r, st);
    let start = c + Vec2::splat(r * 0.72);
    let end = start + Vec2::splat(size * 0.26);
    painter.line_segment([start, end], st);
}

pub(super) fn paint_refresh_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle_offset: f32,
    color: Color32,
    s: f32,
) {
    let st = Stroke::new((1.25 * s).clamp(1.05, 1.65), color);
    let start_a = -std::f32::consts::FRAC_PI_4 + angle_offset;
    let sweep = std::f32::consts::TAU * 0.78;
    let steps = 18usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start_a + sweep * (i as f32 / steps as f32);
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    let tip = *pts.last().unwrap_or(&center);
    let end_a = start_a + sweep;
    // Tangent along clockwise arc at end_a is (-sin(end_a), cos(end_a))
    let tx = -end_a.sin();
    let ty = end_a.cos();
    let nx = end_a.cos();
    let ny = end_a.sin();
    let head = radius * 0.56;
    let wing_a = Pos2::new(
        tip.x - tx * head + nx * head * 0.45,
        tip.y - ty * head + ny * head * 0.45,
    );
    let wing_b = Pos2::new(
        tip.x - tx * head * 0.85 - nx * head * 0.65,
        tip.y - ty * head * 0.85 - ny * head * 0.65,
    );
    painter.add(egui::Shape::line(pts, st));
    painter.add(egui::Shape::line(vec![wing_a, tip, wing_b], st));
}

pub(super) fn paint_edit_pencil_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.15 * s).clamp(0.95, 1.5), color);
    // Diagonal body from bottom-left to top-right
    let p_bl = Pos2::new(center.x - 3.6 * u, center.y + 3.6 * u);
    let p_tr = Pos2::new(center.x + 3.4 * u, center.y - 3.4 * u);
    let body = vec![
        Pos2::new(center.x - 1.4 * u, center.y + 3.6 * u),
        p_bl,
        Pos2::new(center.x - 3.6 * u, center.y + 1.4 * u),
        Pos2::new(center.x + 1.6 * u, center.y - 3.8 * u),
        Pos2::new(center.x + 3.8 * u, center.y - 1.6 * u),
        Pos2::new(center.x - 1.4 * u, center.y + 3.6 * u),
    ];
    painter.add(egui::Shape::line(body, st));
    // Subtle collar near tip
    let _ = p_tr;
    painter.line_segment(
        [
            Pos2::new(center.x + 0.5 * u, center.y - 2.6 * u),
            Pos2::new(center.x + 2.6 * u, center.y - 0.5 * u),
        ],
        Stroke::new((0.95 * s).max(0.85), color),
    );
}

pub(super) fn paint_stock_back_arrow(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.5 * s).clamp(1.2, 2.0), color);
    painter.line_segment(
        [
            Pos2::new(center.x + 4.3 * u, center.y),
            Pos2::new(center.x - 3.4 * u, center.y),
        ],
        st,
    );
    let head = vec![
        Pos2::new(center.x - 0.5 * u, center.y - 3.5 * u),
        Pos2::new(center.x - 4.1 * u, center.y),
        Pos2::new(center.x - 0.5 * u, center.y + 3.5 * u),
    ];
    painter.add(egui::Shape::line(head, st));
}

pub(super) fn paint_stock_chevron_left(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.55 * s).clamp(1.25, 2.1), color);
    let pts = vec![
        Pos2::new(center.x + 1.8 * u, center.y - 3.6 * u),
        Pos2::new(center.x - 2.0 * u, center.y),
        Pos2::new(center.x + 1.8 * u, center.y + 3.6 * u),
    ];
    painter.add(egui::Shape::line(pts, st));
}

pub(super) fn holding_save_button_colors(pal: StockPalette, ready: bool, hovered: bool) -> (Color32, Color32) {
    if ready {
        let bg = opaque_rgb(if hovered {
            mix_rgb(
                pal.accent,
                if pal.is_dark { Color32::WHITE } else { Color32::BLACK },
                0.08,
            )
        } else {
            pal.accent
        });
        let dark_ink = Color32::from_rgb(0x0E, 0x17, 0x20);
        let light_ink = Color32::WHITE;
        let base_ink = if crate::ui::theme::wcag_contrast(dark_ink, bg)
            >= crate::ui::theme::wcag_contrast(light_ink, bg)
        {
            dark_ink
        } else {
            light_ink
        };
        let fg = ensure_contrast_over(base_ink, bg, 4.6);
        (bg, fg)
    } else {
        let bg = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_muted,
            if hovered { 0.30 } else { 0.24 },
        ));
        let fg = ensure_contrast_over(pal.text_secondary, bg, 4.5);
        (bg, fg)
    }
}

pub(super) fn compute_sma(all_bars: &[DailyBar], visible_start: usize, period: usize) -> Vec<Option<f64>> {
    let n = all_bars.len();
    if period == 0 || visible_start >= n {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n - visible_start);
    for idx in visible_start..n {
        if idx + 1 < period {
            out.push(None);
            continue;
        }
        let window = &all_bars[(idx + 1 - period)..=idx];
        let mut sum = 0.0;
        let mut valid = true;
        for b in window {
            if b.close.is_finite() {
                sum += b.close;
            } else {
                valid = false;
                break;
            }
        }
        out.push(valid.then_some(sum / period as f64));
    }
    out
}

pub(super) fn paint_ma_curve(
    painter: &egui::Painter,
    vals: &[Option<f64>],
    bar_x: impl Fn(usize) -> f32,
    price_to_y: impl Fn(f64) -> f32,
    stroke: Stroke,
) {
    let mut seg: Vec<Pos2> = Vec::with_capacity(vals.len());
    for (i, val) in vals.iter().enumerate() {
        if let Some(p) = val.filter(|v| v.is_finite()) {
            let pt = Pos2::new(bar_x(i), price_to_y(p));
            if pt.x.is_finite() && pt.y.is_finite() {
                seg.push(pt);
            }
        } else if seg.len() >= 2 {
            painter.add(egui::Shape::line(std::mem::take(&mut seg), stroke));
        } else {
            seg.clear();
        }
    }
    if seg.len() >= 2 {
        painter.add(egui::Shape::line(seg, stroke));
    }
}

pub(super) fn paint_dashed_hline(
    painter: &egui::Painter,
    x_range: egui::Rangef,
    y: f32,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    if !y.is_finite() || !x_range.min.is_finite() || !x_range.max.is_finite() {
        return;
    }
    let step = (dash + gap).max(1.0);
    let mut x = x_range.min;
    while x < x_range.max {
        let x2 = (x + dash).min(x_range.max);
        painter.line_segment([Pos2::new(x, y), Pos2::new(x2, y)], stroke);
        x += step;
    }
}

pub(super) fn paint_dashed_vline(
    painter: &egui::Painter,
    x: f32,
    y_range: egui::Rangef,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    if !x.is_finite() || !y_range.min.is_finite() || !y_range.max.is_finite() {
        return;
    }
    let step = (dash + gap).max(1.0);
    let mut y = y_range.min;
    while y < y_range.max {
        let y2 = (y + dash).min(y_range.max);
        painter.line_segment([Pos2::new(x, y), Pos2::new(x, y2)], stroke);
        y += step;
    }
}

pub(super) fn paint_area_fill(
    painter: &egui::Painter,
    pts: &[Pos2],
    bottom_y: f32,
    top_color: Color32,
    bottom_color: Color32,
) {
    if pts.len() < 2 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    mesh.vertices.reserve(pts.len() * 2);
    mesh.indices.reserve((pts.len() - 1) * 6);
    for (i, &p) in pts.iter().enumerate() {
        let base_idx = (i * 2) as u32;
        mesh.colored_vertex(p, top_color);
        mesh.colored_vertex(Pos2::new(p.x, bottom_y), bottom_color);
        if i > 0 {
            let prev = base_idx - 2;
            mesh.add_triangle(prev, prev + 1, base_idx);
            mesh.add_triangle(prev + 1, base_idx + 1, base_idx);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

pub(super) fn paint_trash_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let u = size / 12.0;
    let st = Stroke::new((1.15 * s).max(0.95), color);
    // Lid bar
    painter.line_segment(
        [
            Pos2::new(center.x - 4.2 * u, center.y - 3.0 * u),
            Pos2::new(center.x + 4.2 * u, center.y - 3.0 * u),
        ],
        st,
    );
    // Lid handle
    painter.line_segment(
        [
            Pos2::new(center.x - 1.6 * u, center.y - 4.6 * u),
            Pos2::new(center.x + 1.6 * u, center.y - 4.6 * u),
        ],
        st,
    );
    // Tapered bin outline
    let bin = vec![
        Pos2::new(center.x - 3.3 * u, center.y - 3.0 * u),
        Pos2::new(center.x - 2.7 * u, center.y + 4.2 * u),
        Pos2::new(center.x + 2.7 * u, center.y + 4.2 * u),
        Pos2::new(center.x + 3.3 * u, center.y - 3.0 * u),
    ];
    painter.add(egui::Shape::line(bin, st));
    // Inner subtle vertical ribs
    let rib_st = Stroke::new((0.95 * s).max(0.85), color);
    for dx in [-1.15 * u, 1.15 * u] {
        painter.line_segment(
            [
                Pos2::new(center.x + dx, center.y - 1.1 * u),
                Pos2::new(center.x + dx * 0.9, center.y + 2.4 * u),
            ],
            rib_st,
        );
    }
}

pub(super) fn paint_intraday_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    intraday: Option<&IntradaySeries>,
    trend_col: Color32,
    pal: StockPalette,
    s: f32,
) {
    let sp = painter.with_clip_rect(rect);
    let points = intraday.map_or(&[][..], |series| series.points.as_slice());
    if points.len() < 2 {
        let faint = Color32::from_rgba_unmultiplied(
            pal.text_muted.r(),
            pal.text_muted.g(),
            pal.text_muted.b(),
            84,
        );
        paint_dashed_hline(
            &sp,
            rect.x_range(),
            rect.center().y,
            2.8 * s,
            2.4 * s,
            Stroke::new((0.85 * s).max(0.8), faint),
        );
        return;
    }

    let pre_close = intraday
        .map(|series| series.pre_close)
        .filter(|p| p.is_finite() && *p > 0.0)
        .unwrap_or(points[0].price);

    let mut raw_min = pre_close;
    let mut raw_max = pre_close;
    for pt in points {
        if pt.price.is_finite() {
            raw_min = raw_min.min(pt.price);
            raw_max = raw_max.max(pt.price);
        }
    }
    let (y_min, y_max) = if (raw_max - raw_min).abs() < 1e-6 {
        let pad = (pre_close.abs() * 0.005).max(0.02);
        (pre_close - pad, pre_close + pad)
    } else {
        let pad = (raw_max - raw_min) * 0.10;
        (raw_min - pad, raw_max + pad)
    };

    let pad_y = 1.5 * s;
    let usable_h = (rect.height() - pad_y * 2.0).max(4.0);
    let price_to_y = |p: f64| -> f32 {
        let ratio = ((p - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32;
        rect.bottom() - pad_y - ratio * usable_h
    };

    // Dotted/dashed pre_close reference line
    let ref_y = price_to_y(pre_close);
    let ref_col = Color32::from_rgba_unmultiplied(
        pal.text_muted.r(),
        pal.text_muted.g(),
        pal.text_muted.b(),
        108,
    );
    paint_dashed_hline(
        &sp,
        rect.x_range(),
        ref_y,
        2.2 * s,
        2.0 * s,
        Stroke::new((0.8 * s).max(0.75), ref_col),
    );

    let n = points.len();
    let denom = (n - 1).max(1) as f32;
    let mut pts = Vec::with_capacity(n);
    for (i, pt) in points.iter().enumerate() {
        let x = rect.left() + (i as f32 / denom) * rect.width();
        let y = price_to_y(pt.price);
        pts.push(Pos2::new(x, y));
    }

    let ribbon_col = Color32::from_rgba_unmultiplied(trend_col.r(), trend_col.g(), trend_col.b(), 26);
    paint_area_fill(&sp, &pts, rect.bottom(), ribbon_col, ribbon_col);
    sp.add(egui::Shape::line(
        pts,
        Stroke::new((1.25 * s).max(1.0), trend_col),
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stock_primary_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    role: TypeRole,
    pal: StockPalette,
    enabled: bool,
    s: f32,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, id, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let pressed = enabled && resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let (bg, fg) = if !enabled {
            (pal.chip_bg, pal.text_muted)
        } else if resp.hovered() || resp.has_focus() {
            (pal.primary_btn_hover, pal.primary_btn_fg)
        } else {
            (pal.primary_btn_bg, pal.primary_btn_fg)
        };
        // Zero rect_stroke on primary accent buttons!
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line_galley(
            ui.painter(),
            label,
            tfont_w(Surface::Panel, role, Weight::Medium, s),
            fg,
            (draw.width() - 6.0 * s).max(12.0),
        );
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stock_neutral_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    role: TypeRole,
    active: bool,
    danger: bool,
    enabled: bool,
    pal: StockPalette,
    s: f32,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, id, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let pressed = enabled && resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.4 * s) } else { rect };
        let hovered = enabled && (resp.hovered() || resp.has_focus());
        let (bg, fg) = if !enabled {
            (pal.chip_bg, pal.text_muted)
        } else if danger {
            (
                if hovered { pal.danger_hover } else { pal.danger_bg },
                pal.danger_fg,
            )
        } else if active {
            (pal.pin_bg, pal.pin_fg)
        } else if hovered {
            (pal.chip_hover, pal.text_primary)
        } else {
            (pal.chip_bg, pal.text_secondary)
        };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line_galley(
            ui.painter(),
            label,
            tfont_w(
                Surface::Panel,
                role,
                if active { Weight::Bold } else { Weight::Medium },
                s,
            ),
            fg,
            (draw.width() - 6.0 * s).max(10.0),
        );
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

pub(super) fn measure_pill_w(
    ui: &egui::Ui,
    label: &str,
    role: TypeRole,
    weight: Weight,
    pad_x: f32,
    s: f32,
) -> f32 {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        Color32::WHITE,
    );
    g.size().x + pad_x * 2.0
}

pub(super) fn configure_floating_scroll_style(ui: &mut egui::Ui, pal: StockPalette, s: f32) {
    let style = ui.style_mut();
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    let bar_w = (3.0 * s).max(2.2);
    style.spacing.scroll.bar_width = bar_w;
    style.spacing.scroll.floating_width = bar_w;
    style.spacing.scroll.floating_allocated_width = 0.0;
    style.spacing.scroll.bar_inner_margin = 1.5 * s;
    style.spacing.scroll.bar_outer_margin = 0.5 * s;
    style.visuals.widgets.inactive.bg_fill = pal.text_secondary.gamma_multiply(0.30);
    style.visuals.widgets.hovered.bg_fill = pal.text_secondary.gamma_multiply(0.55);
    style.visuals.widgets.active.bg_fill = pal.accent.gamma_multiply(0.75);
}

#[derive(Clone, Copy)]
pub(super) struct WatchlistColumns {
    pub(super) left_x: f32,
    pub(super) left_max_x: f32,
    pub(super) spark_x: Option<(f32, f32)>,
    pub(super) price_right_x: f32,
    pub(super) pct_left_x: f32,
    pub(super) pct_w: f32,
    pub(super) del_left_x: f32,
    pub(super) del_sz: f32,
}

impl WatchlistColumns {
    pub(super) fn compute(row_w: f32, s: f32) -> Self {
        let del_sz = 17.0 * s;
        let del_left_x = (row_w - del_sz - 1.0 * s).max(40.0 * s);
        let pct_w = if row_w < 305.0 * s { 52.0 * s } else { 58.0 * s };
        let pct_right_x = (del_left_x - 3.0 * s).max(pct_w);
        let pct_left_x = (pct_right_x - pct_w).max(0.0);
        let price_right_x = (pct_left_x - 8.0 * s).max(40.0 * s);
        let price_reserve = if row_w < 305.0 * s { 46.0 * s } else { 54.0 * s };
        let price_min_left = (price_right_x - price_reserve).max(40.0 * s);
        let left_x = 4.0 * s;

        let preferred_left_w = ((price_min_left - left_x) * 0.48).clamp(74.0 * s, 118.0 * s);
        let spark_avail = price_min_left - (left_x + preferred_left_w) - 10.0 * s;
        let (left_max_x, spark_x) = if spark_avail >= 34.0 * s {
            let spark_w = spark_avail.min(90.0 * s);
            let spark_r = price_min_left - 6.0 * s;
            let spark_l = (spark_r - spark_w).max(left_x + 56.0 * s);
            ((spark_l - 6.0 * s).max(left_x + 42.0 * s), Some((spark_l, spark_r)))
        } else {
            ((price_min_left - 6.0 * s).max(left_x + 42.0 * s), None)
        };

        Self {
            left_x,
            left_max_x,
            spark_x,
            price_right_x,
            pct_left_x,
            pct_w,
            del_left_x,
            del_sz,
        }
    }
}
