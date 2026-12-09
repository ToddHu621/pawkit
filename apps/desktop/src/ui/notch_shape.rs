//! 贴顶凹肩刘海态几何轮廓：顶部向外翻的凹形肩部 + 竖直侧边 + 底部大圆角。
//!
//! 轮廓左右对称、自上而下单调，按水平行切分为梯形条填充（原生支持顶部凹肩外翻），
//! 再沿开放 U 形外轮廓（跳过紧贴屏幕顶边的水平上沿）追加 1 物理像素的斜接羽化抗锯齿带，
//! 保证 `y = rect.top()` 紧贴屏幕上沿锐利无渗边、侧边与底部圆角顺滑无锯齿。

use crate::shell::backdrop::GlassBlurPiece;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::f32::consts::FRAC_PI_2;

/// 收起态刘海顶部单侧外翻肩宽（逻辑点）。
pub const NOTCH_COLLAPSED_FLARE: f32 = 5.0;
/// 展开态刘海顶部单侧外翻肩宽（逻辑点）。
pub const NOTCH_EXPANDED_FLARE: f32 = 17.6;
/// 收起态刘海肩部向下收敛高度（逻辑点）。
pub const NOTCH_COLLAPSED_FLARE_H: f32 = 8.0;
/// 展开态刘海肩部向下收敛高度（逻辑点）。
pub const NOTCH_EXPANDED_FLARE_H: f32 = 16.0;
/// 收起态刘海底部圆角半径（逻辑点）。
pub const NOTCH_COLLAPSED_RADIUS: f32 = 12.5;
/// 展开态刘海底部圆角半径（逻辑点，确保单页与多页底部留白内零裁剪）。
pub const NOTCH_EXPANDED_RADIUS: f32 = 28.0;

const N_FLARE: usize = 14;
const N_CORNER: usize = 20;

/// 生成贴顶凹肩刘海轮廓的水平截面行表 `(y, left_x, right_x)`。
///
/// 顶部凹肩按 `wing = flare * (1 - t)^2.4` 从 `x0 - flare .. x1 + flare` 平滑收敛至竖直侧边，
/// 随后沿竖直侧壁向下并过渡到底部四分之一圆弧。
pub fn notch_sections(rect: Rect, flare: f32, flare_h: f32, radius: f32) -> Vec<(f32, f32, f32)> {
    if !rect.is_positive() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Vec::new();
    }
    let (x0, y0, x1, y1) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let flare = flare.max(0.0);
    let r = radius.min(rect.height() * 0.5).min(rect.width() * 0.5).max(0.0);
    let fh = flare_h.min(rect.height() * 0.5).max(0.5);

    let mut rows = Vec::with_capacity(N_FLARE + N_CORNER + 4);
    for i in 0..=N_FLARE {
        let t = i as f32 / N_FLARE as f32;
        let wing = flare * (1.0 - t).powf(2.4);
        rows.push((y0 + fh * t, x0 - wing, x1 + wing));
    }
    if y1 - r > y0 + fh + 1e-4 {
        rows.push((y1 - r, x0, x1));
    }
    if r > 0.01 {
        for i in 1..=N_CORNER {
            let a = i as f32 / N_CORNER as f32 * FRAC_PI_2;
            rows.push((
                y1 - r + r * a.sin(),
                x0 + r - r * a.cos(),
                x1 - r + r * a.cos(),
            ));
        }
    } else if y1 > y0 + fh + 1e-4 {
        rows.push((y1, x0, x1));
    }
    rows
}

/// 生成开放 U 形外轮廓点列（从右上肩顶 `x1 + flare, y0` 沿右侧向下、绕底边、沿左侧向上至左上肩顶 `x0 - flare, y0`）。
///
/// 不包含顶部水平边，便于 `Shape::line` 与菲涅尔折光边跳过屏幕顶边。
pub fn notch_outline(rect: Rect, flare: f32, flare_h: f32, radius: f32) -> Vec<Pos2> {
    let rows = notch_sections(rect, flare, flare_h, radius);
    if rows.is_empty() {
        return Vec::new();
    }
    let mut pts: Vec<Pos2> = Vec::with_capacity(rows.len() * 2);
    for &(y, _, r) in &rows {
        let p = Pos2::new(r, y);
        if pts.last().is_none_or(|&prev| (prev - p).length_sq() > 1e-6_f32) {
            pts.push(p);
        }
    }
    for &(y, l, _) in rows.iter().rev() {
        let p = Pos2::new(l, y);
        if pts.last().is_none_or(|&prev| (prev - p).length_sq() > 1e-6_f32) {
            pts.push(p);
        }
    }
    pts
}

/// 计算开放 U 形折线上顶点 `i` 处的斜接外法线（两端点仅取肩部切线，不受顶部水平边扭曲）。
pub(crate) fn notch_edge_normal(pts: &[Pos2], i: usize) -> Vec2 {
    let n = pts.len();
    if n < 2 {
        return Vec2::ZERO;
    }
    let seg_normal = |a: Pos2, b: Pos2| -> Vec2 {
        let diff = b - a;
        let len = diff.length();
        if len <= 1e-6 {
            return Vec2::ZERO;
        }
        let d = diff / len;
        Vec2::new(d.y, -d.x)
    };
    if i == 0 {
        return seg_normal(pts[0], pts[1]);
    }
    if i >= n - 1 {
        return seg_normal(pts[n - 2], pts[n - 1]);
    }
    let prev = seg_normal(pts[i - 1], pts[i]);
    let next = seg_normal(pts[i], pts[i + 1]);
    let denom = 1.0 + prev.dot(next);
    if denom <= 0.25 {
        let sum = prev + next;
        if sum.length_sq() > 1e-8 {
            sum.normalized()
        } else {
            prev
        }
    } else {
        (prev + next) / denom
    }
}

/// 预乘颜色的线性插值（保证透明渐变边缘无暗边发灰）。
#[inline]
fn lerp_premul_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_premultiplied(
        ch(a.r(), b.r()),
        ch(a.g(), b.g()),
        ch(a.b(), b.b()),
        ch(a.a(), b.a()),
    )
}

/// 构建刘海纵向渐变填充网格（顶部为 `top_color`，向下 `span` 逻辑点过渡至 `bot_color`，并沿开放 U 形轮廓附加宽 `feather` 的抗锯齿羽化带）。
///
/// 顶部水平边（`y <= rect.top() + 0.01`）不羽化，确保与屏幕顶边齐平锐利。
#[allow(clippy::too_many_arguments)]
pub fn notch_gradient_mesh(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    top_color: Color32,
    bot_color: Color32,
    span: f32,
    feather: f32,
) -> egui::Mesh {
    let rows = notch_sections(rect, flare, flare_h, radius);
    let mut mesh = egui::Mesh::default();
    if rows.len() < 2 {
        return mesh;
    }

    let use_grad = span > 0.0 && top_color != bot_color;
    let at = |y: f32| {
        if !use_grad {
            top_color
        } else {
            lerp_premul_color(top_color, bot_color, (y - rect.top()) / span)
        }
    };

    mesh.vertices.reserve(rows.len() * 12);
    mesh.indices.reserve(rows.len() * 18);

    // 1. 实心梯形条（支持顶部凹肩外翻与底部大圆角）
    for w in rows.windows(2) {
        let (ya, la, ra) = w[0];
        let (yb, lb, rb) = w[1];
        let ca = at(ya);
        let cb = at(yb);
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(la, ya), ca);
        mesh.colored_vertex(Pos2::new(ra, ya), ca);
        mesh.colored_vertex(Pos2::new(rb, yb), cb);
        mesh.colored_vertex(Pos2::new(lb, yb), cb);
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i, i + 2, i + 3);
    }

    // 2. 开放 U 形外轮廓斜接羽化带（严格跳过贴顶边）
    if feather > 0.0 {
        let pts = notch_outline(rect, flare, flare_h, radius);
        if pts.len() >= 2 {
            let clear = Color32::TRANSPARENT;
            for i in 0..pts.len() - 1 {
                let (a, b) = (pts[i], pts[i + 1]);
                if a.y <= rect.top() + 0.01 && b.y <= rect.top() + 0.01 {
                    continue;
                }
                let na = notch_edge_normal(&pts, i);
                let nb = notch_edge_normal(&pts, i + 1);
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, at(a.y));
                mesh.colored_vertex(b, at(b.y));
                mesh.colored_vertex(b + nb * feather, clear);
                mesh.colored_vertex(a + na * feather, clear);
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }
    }

    mesh
}

/// 构建刘海抗锯齿填充网格（`1.0 / ppp` 物理像素斜接羽化，顶边不羽化）。
pub fn notch_fill_mesh(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    top_color: Color32,
    bot_color: Color32,
    ppp: f32,
) -> egui::Mesh {
    let feather = 1.0 / ppp.max(0.5);
    let span = if top_color == bot_color {
        0.0
    } else {
        rect.height().max(1.0)
    };
    notch_gradient_mesh(rect, flare, flare_h, radius, top_color, bot_color, span, feather)
}

/// 生成贴顶刘海 4 层柔和落影：`rect.top()` 严格齐平不向上溢出，仅水平向外扩 `grow * 0.6`、向下扩 `grow`。
pub fn notch_shadow_shapes(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    strength: f32,
    ppp: f32,
) -> Vec<egui::Shape> {
    if strength <= 0.01 || !rect.is_positive() || rect.width() < 2.0 || rect.height() < 2.0 {
        return Vec::new();
    }
    let min_feather = 1.0 / ppp.max(0.5);
    let mut shapes = Vec::with_capacity(4);
    for (grow, a) in [(10.0f32, 0.035f32), (6.5, 0.05), (3.5, 0.07), (1.5, 0.09)] {
        let r = Rect::from_min_max(
            Pos2::new(rect.left() - grow * 0.6, rect.top()),
            Pos2::new(rect.right() + grow * 0.6, rect.bottom() + grow),
        );
        let c = Color32::from_black_alpha((255.0 * a * strength).round().clamp(0.0, 255.0) as u8);
        let mesh = notch_gradient_mesh(
            r,
            flare,
            flare_h,
            radius + grow * 0.8,
            c,
            c,
            0.0,
            (grow * 0.9).max(min_feather),
        );
        if !mesh.vertices.is_empty() {
            shapes.push(egui::Shape::mesh(mesh));
        }
    }
    shapes
}

/// 将贴顶刘海轮廓拆分为 Windows 11 实时合成模糊块：
/// - 主体向上平移一个底圆角半径 `(x0, y0 - r, w, h + r, r)`，使顶圆角落在窗口之上、仅保留底圆角；
/// - 顶部凹肩按物理像素 1px 步进生成 `(1 - t)^2.4` 横条（合并同宽相邻行，`radius = 0.0`）。
pub fn notch_blur_pieces(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    ppp: f32,
) -> Vec<GlassBlurPiece> {
    if !rect.is_positive() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Vec::new();
    }
    let ppp = ppp.max(0.5);
    let flare = flare.max(0.0);
    let r = radius.min(rect.height() * 0.5).min(rect.width() * 0.5).max(0.0) * ppp;
    let fh = flare_h.min(rect.height() * 0.5).max(0.5) * ppp;
    let x0 = (rect.left() * ppp).round();
    let x1 = (rect.right() * ppp).round();
    let y0 = (rect.top() * ppp).round();
    let y1 = (rect.bottom() * ppp).round();
    if x1 <= x0 || y1 <= y0 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(24);
    out.push(GlassBlurPiece {
        x: x0,
        y: y0 - r,
        w: x1 - x0,
        h: (y1 - y0) + r,
        radius: r,
    });

    if flare > 0.05 {
        let rows = fh.ceil() as i32;
        let mut i = 0;
        while i < rows {
            let wing = |row: i32| {
                (flare * ppp * (1.0 - ((row as f32 + 0.5) / fh).min(1.0)).powf(2.4)).round()
            };
            let w = wing(i);
            if w < 1.0 {
                break;
            }
            let mut h = 1;
            while i + h < rows && wing(i + h) == w {
                h += 1;
            }
            let y = y0 + i as f32;
            out.push(GlassBlurPiece {
                x: x0 - w,
                y,
                w,
                h: h as f32,
                radius: 0.0,
            });
            out.push(GlassBlurPiece {
                x: x1,
                y,
                w,
                h: h as f32,
                radius: 0.0,
            });
            i += h;
        }
    }

    out
}

/// 返回顶部凹肩外翻区域的可视包围矩形（供原生窗口 HRGN 并集防裁剪，绝不扩大鼠标命中矩形）。
#[inline]
pub fn notch_ear_visual_rect(rect: Rect, flare: f32, flare_h: f32) -> Rect {
    if !rect.is_positive() || flare <= 0.05 {
        return Rect::NOTHING;
    }
    let pad_x = flare.ceil() + 2.0;
    let band_h = (flare_h.max(0.0).ceil() + 10.0).min(rect.height());
    Rect::from_min_max(
        Pos2::new(rect.min.x - pad_x, rect.min.y),
        Pos2::new(rect.max.x + pad_x, rect.min.y + band_h),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notch_ears_protrude_at_top_and_converge_to_vertical_sides() {
        let rect = Rect::from_min_size(Pos2::new(40.0, 0.0), Vec2::new(420.0, 168.0));
        let rows = notch_sections(
            rect,
            NOTCH_EXPANDED_FLARE,
            NOTCH_EXPANDED_FLARE_H,
            NOTCH_EXPANDED_RADIUS,
        );
        assert!(rows.len() > N_FLARE + N_CORNER);
        let first = rows[0];
        assert!((first.0 - rect.top()).abs() < 1e-4);
        assert!((first.1 - (rect.left() - NOTCH_EXPANDED_FLARE)).abs() < 1e-3);
        assert!((first.2 - (rect.right() + NOTCH_EXPANDED_FLARE)).abs() < 1e-3);

        // At the end of the flare transition, shoulders converge flush to body sides.
        let converged = rows[N_FLARE];
        assert!((converged.0 - NOTCH_EXPANDED_FLARE_H).abs() < 1e-3);
        assert!((converged.1 - rect.left()).abs() < 1e-3);
        assert!((converged.2 - rect.right()).abs() < 1e-3);

        // Bottom row reaches rect.bottom() inset by radius on both sides.
        let last = *rows.last().unwrap();
        assert!((last.0 - rect.bottom()).abs() < 1e-3);
        assert!((last.1 - (rect.left() + NOTCH_EXPANDED_RADIUS)).abs() < 1e-2);
        assert!((last.2 - (rect.right() - NOTCH_EXPANDED_RADIUS)).abs() < 1e-2);
    }

    #[test]
    fn notch_outline_is_open_u_contour_skipping_top_edge() {
        let rect = Rect::from_min_size(Pos2::new(30.0, 0.0), Vec2::new(160.0, 33.0));
        let pts = notch_outline(
            rect,
            NOTCH_COLLAPSED_FLARE,
            NOTCH_COLLAPSED_FLARE_H,
            NOTCH_COLLAPSED_RADIUS,
        );
        assert!(pts.len() >= 10);
        // Starts at top-right ear tip and ends at top-left ear tip.
        let first = pts[0];
        let last = *pts.last().unwrap();
        assert!((first.y - rect.top()).abs() < 1e-4);
        assert!((first.x - (rect.right() + NOTCH_COLLAPSED_FLARE)).abs() < 1e-3);
        assert!((last.y - rect.top()).abs() < 1e-4);
        assert!((last.x - (rect.left() - NOTCH_COLLAPSED_FLARE)).abs() < 1e-3);

        // No consecutive segment lies flat along the top edge y = rect.top().
        for seg in pts.windows(2) {
            assert!(
                !(seg[0].y <= rect.top() + 0.01 && seg[1].y <= rect.top() + 0.01),
                "open U-contour must skip horizontal top edge: {seg:?}"
            );
        }
    }

    #[test]
    fn notch_fill_mesh_and_shadow_have_zero_nan_vertices_and_keep_top_flush() {
        let rect = Rect::from_min_size(Pos2::new(36.0, 0.0), Vec2::new(420.0, 178.0));
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            let mesh = notch_fill_mesh(
                rect,
                NOTCH_EXPANDED_FLARE,
                NOTCH_EXPANDED_FLARE_H,
                NOTCH_EXPANDED_RADIUS,
                Color32::from_rgb(24, 24, 28),
                Color32::from_rgb(16, 16, 20),
                ppp,
            );
            assert!(!mesh.vertices.is_empty() && !mesh.indices.is_empty());
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()),
                "all mesh vertices must be finite at ppp={ppp}"
            );
            assert!(
                mesh.vertices.iter().all(|v| v.pos.y >= rect.top() - 1e-3),
                "top edge must remain flush with zero upward feather bleed at ppp={ppp}"
            );
            assert!(
                mesh.vertices.iter().any(|v| v.color.a() == 0),
                "AA feather ring must emit alpha=0 outer vertices"
            );

            let shadows = notch_shadow_shapes(
                rect,
                NOTCH_EXPANDED_FLARE,
                NOTCH_EXPANDED_FLARE_H,
                NOTCH_EXPANDED_RADIUS,
                0.85,
                ppp,
            );
            assert_eq!(shadows.len(), 4);
            for shape in shadows {
                let egui::Shape::Mesh(sm) = shape else {
                    panic!("shadow layer must be a Mesh");
                };
                assert!(
                    sm.vertices
                        .iter()
                        .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite() && v.pos.y >= rect.top() - 1e-3),
                    "shadow vertices must be finite and flush with rect.top()"
                );
            }
        }
    }

    #[test]
    fn notch_blur_pieces_match_body_and_merged_ear_strips() {
        let rect = Rect::from_min_size(Pos2::new(40.0, 0.0), Vec2::new(420.0, 168.0));
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            let pieces = notch_blur_pieces(
                rect,
                NOTCH_EXPANDED_FLARE,
                NOTCH_EXPANDED_FLARE_H,
                NOTCH_EXPANDED_RADIUS,
                ppp,
            );
            assert!(pieces.len() >= 3, "must include body + left/right ear strips");
            let body = pieces[0];
            let r_px = NOTCH_EXPANDED_RADIUS * ppp;
            assert!((body.x - (rect.left() * ppp).round()).abs() < 1e-3);
            assert!((body.y - ((rect.top() * ppp).round() - r_px)).abs() < 1e-3);
            assert!((body.h - ((rect.height() * ppp).round() + r_px)).abs() < 1e-3);
            assert!((body.radius - r_px).abs() < 1e-3);

            // Ear strips come in symmetric left/right pairs with radius == 0.0 and w,h >= 1.0.
            let ears = &pieces[1..];
            assert_eq!(ears.len() % 2, 0);
            for pair in ears.as_chunks::<2>().0 {
                let (left, right) = (pair[0], pair[1]);
                assert_eq!(left.radius, 0.0);
                assert_eq!(right.radius, 0.0);
                assert!(left.w >= 1.0 && left.h >= 1.0);
                assert_eq!(left.w, right.w);
                assert_eq!(left.h, right.h);
                assert_eq!(left.y, right.y);
                assert!((left.x + left.w - body.x).abs() < 1e-3);
                assert!((right.x - (body.x + body.w)).abs() < 1e-3);
            }
        }

        // Zero flare yields only the upward-shifted body piece.
        let slim_pieces = notch_blur_pieces(
            Rect::from_min_size(Pos2::new(100.0, 0.0), Vec2::new(112.0, 8.5)),
            0.0,
            0.5,
            4.25,
            1.0,
        );
        assert_eq!(slim_pieces.len(), 1);
    }
}
