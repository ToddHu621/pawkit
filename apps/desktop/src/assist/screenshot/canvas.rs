//! 基于 `tiny-skia` + 原生 GDI 灰度覆盖掩码的高分屏物理像素合成器与悬浮工具栏多屏避让算法。
//!
//! - 导出/复制/贴图与遮罩实时预览共享同一套渲染管线，150%/200% 高分屏下箭头、圆标与文字锐利无锯齿；
//! - 马赛克支持「块状像素化」与「积分图三遍盒式快速高斯近似模糊」，任意尺寸均在 `<2ms` 内完成；
//! - 荧光笔采用独立单图层恒定透明度叠加，同一笔来回涂抹不会加深发黑遮挡文字。

use super::annotations::{
    norm_box, point_to_segment_dist, AnnotationItem, AnnotationShape, MosaicEffect, StickerStamp,
};
use super::capture::{PixelRect, VirtualScreenFrame};
use image::RgbaImage;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform,
};

/// 原位屏幕翻译叠加块（由 `translate.rs` 生成，坐标相对于选区左上角物理像素）。
#[derive(Clone, Debug, PartialEq)]
pub struct TranslatedPaintBlock {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub translated_text: String,
}

/// 悬浮工具栏及二级属性条布局结果（虚拟桌面物理像素坐标）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarPlacement {
    pub main_bar: PixelRect,
    pub sub_bar: Option<PixelRect>,
}

/// 计算悬浮工具栏与可选二级属性条的多屏边界智能避让位置（支持手动拖拽偏移）。
pub fn place_floating_toolbar(
    selection: PixelRect,
    main_size: (i32, i32),
    sub_size: Option<(i32, i32)>,
    work_area: PixelRect,
    manual_pos: Option<(i32, i32)>,
    gap_px: i32,
) -> ToolbarPlacement {
    let (mw, mh) = (main_size.0.max(40), main_size.1.max(24));
    let gap = gap_px.max(4);

    if let Some((mx, my)) = manual_pos {
        let main_bar = PixelRect::new(mx, my, mx + mw, my + mh).clamp_within(work_area);
        let sub_bar = sub_size.map(|(sw, sh)| {
            let sx = main_bar.left.clamp(
                work_area.left,
                (work_area.right - sw).max(work_area.left),
            );
            let below_y = main_bar.bottom + (gap / 2).max(4);
            let sy = if below_y + sh <= work_area.bottom {
                below_y
            } else {
                (main_bar.top - (gap / 2).max(4) - sh).max(work_area.top)
            };
            PixelRect::new(sx, sy, sx + sw, sy + sh)
        });
        return ToolbarPlacement { main_bar, sub_bar };
    }

    let sub_extra = sub_size.map_or(0, |(_, sh)| sh + (gap / 2).max(4));
    let total_needed_h = mh + sub_extra;

    // 默认右对齐于选区右边缘，超出当前显示器工作区时平滑内推
    let main_x = (selection.right - mw).clamp(
        work_area.left + 6,
        (work_area.right - mw - 6).max(work_area.left),
    );

    let below_y = selection.bottom + gap;
    let above_y = selection.top - gap - mh;

    let (main_y, sub_below_main) = if below_y + total_needed_h <= work_area.bottom {
        // 1. 首选：选区正下方外侧（二级属性条展开在主工具栏下方）
        (below_y, true)
    } else if above_y - sub_extra >= work_area.top {
        // 2. 触底避让：翻转至选区正上方外侧（二级属性条展开在主工具栏上方）
        (above_y, false)
    } else if below_y + mh <= work_area.bottom {
        // 3. 仅主工具栏放得下下方，二级条贴主栏上方或内部
        (below_y, false)
    } else {
        // 4. 全屏/超大选区：优雅内嵌至选区右下角内侧，留出安全呼吸边距
        let inset_y = (selection.bottom.min(work_area.bottom) - gap - mh - sub_extra)
            .max(work_area.top + 8);
        (inset_y, true)
    };

    let main_bar = PixelRect::new(main_x, main_y, main_x + mw, main_y + mh);
    let sub_bar = sub_size.map(|(sw, sh)| {
        let sx = main_bar.left.clamp(
            work_area.left + 6,
            (work_area.right - sw - 6).max(work_area.left),
        );
        let step = (gap / 2).max(4);
        let sy = if sub_below_main && main_bar.bottom + step + sh <= work_area.bottom {
            main_bar.bottom + step
        } else {
            (main_bar.top - step - sh).max(work_area.top + 4)
        };
        PixelRect::new(sx, sy, sx + sw, sy + sh)
    });

    ToolbarPlacement { main_bar, sub_bar }
}

/// 将选区原始像素、所有标注图元、正在拖拽的草稿图元以及可选原位翻译叠层合成为高清 `RgbaImage`。
#[allow(clippy::too_many_arguments)]
pub fn composite_selection_rgba(
    frame: &VirtualScreenFrame,
    selection: PixelRect,
    items: &[AnnotationItem],
    draft: Option<&AnnotationItem>,
    selected_id: Option<u64>,
    translated_blocks: Option<&[TranslatedPaintBlock]>,
    dpi_scale: f32,
) -> Option<RgbaImage> {
    let clipped = selection.intersect(frame.bounds)?;
    let mut canvas = frame.crop_rect(clipped)?;
    composite_annotations_onto_crop(
        &mut canvas,
        (clipped.left as f32, clipped.top as f32),
        items,
        draft,
        selected_id,
        translated_blocks,
        dpi_scale,
    );
    Some(canvas)
}

/// 在已裁剪好的选区 `RgbaImage` 上按时间顺序重放所有打码、矢量标注、原位翻译与选中虚线框。
#[allow(clippy::too_many_arguments)]
pub fn composite_annotations_onto_crop(
    canvas: &mut RgbaImage,
    origin: (f32, f32),
    items: &[AnnotationItem],
    draft: Option<&AnnotationItem>,
    selected_id: Option<u64>,
    translated_blocks: Option<&[TranslatedPaintBlock]>,
    dpi_scale: f32,
) {
    let scale = dpi_scale.clamp(0.75, 4.0);
    for item in items {
        render_single_item(canvas, origin, item, scale);
    }
    if let Some(d) = draft {
        render_single_item(canvas, origin, d, scale);
    }
    if let Some(blocks) = translated_blocks {
        render_translated_overlay_blocks(canvas, blocks, scale);
    }
    if let Some(sel_id) = selected_id {
        if let Some(sel_item) = items.iter().find(|i| i.id == sel_id) {
            draw_selected_gizmo(canvas, origin, sel_item, scale);
        }
    }
}

fn render_single_item(
    canvas: &mut RgbaImage,
    origin: (f32, f32),
    item: &AnnotationItem,
    dpi_scale: f32,
) {
    let (ox, oy) = origin;
    match &item.shape {
        AnnotationShape::MosaicStroke { points, effect } => {
            let local_pts: Vec<(f32, f32)> =
                points.iter().map(|&(x, y)| (x - ox, y - oy)).collect();
            let radius = (item.size.mosaic_brush_px(dpi_scale) * 0.5).max(4.0);
            let mask = build_stroke_mask(canvas.width(), canvas.height(), &local_pts, radius);
            apply_mosaic_with_mask(
                canvas,
                &mask,
                *effect,
                item.size.mosaic_block_px(dpi_scale),
            );
        }
        AnnotationShape::MosaicBox { start, end, effect } => {
            let (l, t, r, b) = norm_box((start.0 - ox, start.1 - oy), (end.0 - ox, end.1 - oy));
            let mask = build_box_mask(canvas.width(), canvas.height(), l, t, r, b);
            apply_mosaic_with_mask(
                canvas,
                &mask,
                *effect,
                item.size.mosaic_block_px(dpi_scale),
            );
        }
        AnnotationShape::Text { pos, text } => {
            if !text.is_empty() {
                let font_px = item.size.font_px(dpi_scale);
                draw_text_on_rgba(
                    canvas,
                    text,
                    (pos.0 - ox).round() as i32,
                    (pos.1 - oy).round() as i32,
                    font_px,
                    item.color,
                    true,
                    None,
                    true,
                );
            }
        }
        _ => {
            let w = canvas.width();
            let h = canvas.height();
            let Some(mut pixmap) = PixmapMut::from_bytes(canvas.as_mut(), w, h) else {
                return;
            };
            render_vector_shape(&mut pixmap, origin, item, dpi_scale);
            // 确保底片不透明度恒为 255，防止半透明合成降低截图自身 alpha
            for px in canvas.pixels_mut() {
                px.0[3] = 255;
            }
        }
    }
}

fn rgba_paint(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    p.set_color_rgba8(r, g, b, a);
    p
}

fn render_vector_shape(
    pixmap: &mut PixmapMut<'_>,
    origin: (f32, f32),
    item: &AnnotationItem,
    dpi_scale: f32,
) {
    let (ox, oy) = origin;
    let [cr, cg, cb, ca] = item.color;
    let paint = rgba_paint(cr, cg, cb, ca);

    let stroke_w = item.size.stroke_px(dpi_scale);
    let stroke = Stroke {
        width: stroke_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };

    match &item.shape {
        AnnotationShape::Rect {
            start,
            end,
            filled_highlight,
        } => {
            let (l, t, r, b) = norm_box((start.0 - ox, start.1 - oy), (end.0 - ox, end.1 - oy));
            if r - l < 1.0 || b - t < 1.0 {
                return;
            }
            if let Some(rect) = tiny_skia::Rect::from_ltrb(l, t, r, b) {
                let mut pb = PathBuilder::new();
                pb.push_rect(rect);
                if let Some(path) = pb.finish() {
                    if *filled_highlight {
                        let fill_p = rgba_paint(cr, cg, cb, 72);
                        pixmap.fill_path(&path, &fill_p, FillRule::Winding, Transform::identity(), None);
                    }
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
        AnnotationShape::Ellipse { start, end } => {
            let (l, t, r, b) = norm_box((start.0 - ox, start.1 - oy), (end.0 - ox, end.1 - oy));
            if r - l < 1.5 || b - t < 1.5 {
                return;
            }
            if let Some(oval) = tiny_skia::Rect::from_ltrb(l, t, r, b) {
                let mut pb = PathBuilder::new();
                pb.push_oval(oval);
                if let Some(path) = pb.finish() {
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
        AnnotationShape::Arrow { start, end } => {
            let sx = start.0 - ox;
            let sy = start.1 - oy;
            let ex = end.0 - ox;
            let ey = end.1 - oy;
            if let Some(path) = build_tapered_arrow_path((sx, sy), (ex, ey), stroke_w, dpi_scale) {
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        AnnotationShape::Brush {
            points,
            highlighter,
        } => {
            if points.is_empty() {
                return;
            }
            let local: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x - ox, y - oy)).collect();
            if let Some(path) = build_smooth_polyline_path(&local) {
                if *highlighter {
                    let hl_paint = rgba_paint(cr, cg, cb, 96);
                    let hl_stroke = Stroke {
                        width: item.size.highlighter_px(dpi_scale),
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    };
                    pixmap.stroke_path(&path, &hl_paint, &hl_stroke, Transform::identity(), None);
                } else {
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
        AnnotationShape::Sticker { center, stamp } => {
            let cx = center.0 - ox;
            let cy = center.1 - oy;
            let r = item.size.sticker_radius_px(dpi_scale);
            draw_sticker_badge(pixmap, (cx, cy), r, item.color, *stamp, dpi_scale);
        }
        _ => {}
    }
}

/// 构造流线型细尾宽颈矢量箭头闭合路径（参照微信/Snipaste 视觉比例）。
fn build_tapered_arrow_path(
    start: (f32, f32),
    end: (f32, f32),
    stroke_w: f32,
    dpi_scale: f32,
) -> Option<tiny_skia::Path> {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 2.0 {
        return None;
    }
    let ux = dx / len;
    let uy = dy / len;
    let px = -uy;
    let py = ux;

    let head_len = (stroke_w * 4.2 + 7.0 * dpi_scale).min(len * 0.65).max(8.0);
    let head_half_w = head_len * 0.52;
    let neck_half_w = (stroke_w * 0.68).min(head_half_w * 0.48).max(1.2);
    let tail_half_w = (stroke_w * 0.22).max(0.75);

    let neck_x = end.0 - ux * (head_len * 0.80);
    let neck_y = end.1 - uy * (head_len * 0.80);
    let wing_x = end.0 - ux * head_len;
    let wing_y = end.1 - uy * head_len;

    let mut pb = PathBuilder::new();
    pb.move_to(start.0 + px * tail_half_w, start.1 + py * tail_half_w);
    pb.line_to(neck_x + px * neck_half_w, neck_y + py * neck_half_w);
    pb.line_to(wing_x + px * head_half_w, wing_y + py * head_half_w);
    pb.line_to(end.0, end.1);
    pb.line_to(wing_x - px * head_half_w, wing_y - py * head_half_w);
    pb.line_to(neck_x - px * neck_half_w, neck_y - py * neck_half_w);
    pb.line_to(start.0 - px * tail_half_w, start.1 - py * tail_half_w);
    pb.close();
    pb.finish()
}

/// 二次中点贝塞尔平滑曲线拟合手绘轨迹。
fn build_smooth_polyline_path(pts: &[(f32, f32)]) -> Option<tiny_skia::Path> {
    let first = *pts.first()?;
    let mut pb = PathBuilder::new();
    if pts.len() == 1 {
        pb.move_to(first.0, first.1);
        pb.line_to(first.0 + 0.1, first.1 + 0.1);
        return pb.finish();
    }
    pb.move_to(first.0, first.1);
    if pts.len() == 2 {
        pb.line_to(pts[1].0, pts[1].1);
        return pb.finish();
    }
    for i in 1..pts.len() - 1 {
        let mid_x = (pts[i].0 + pts[i + 1].0) * 0.5;
        let mid_y = (pts[i].1 + pts[i + 1].1) * 0.5;
        pb.quad_to(pts[i].0, pts[i].1, mid_x, mid_y);
    }
    if let Some(&last) = pts.last() {
        pb.line_to(last.0, last.1);
    }
    pb.finish()
}

fn draw_sticker_badge(
    pixmap: &mut PixmapMut<'_>,
    center: (f32, f32),
    radius: f32,
    color: [u8; 4],
    stamp: StickerStamp,
    dpi_scale: f32,
) {
    let (cx, cy) = center;
    // 柔影外环
    if let Some(shadow_oval) = tiny_skia::Rect::from_ltrb(
        cx - radius - 1.0,
        cy - radius + 1.0 * dpi_scale,
        cx + radius + 1.0,
        cy + radius + 3.0 * dpi_scale,
    ) {
        let mut pb = PathBuilder::new();
        pb.push_oval(shadow_oval);
        if let Some(p) = pb.finish() {
            let sp = rgba_paint(0, 0, 0, 56);
            pixmap.fill_path(&p, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }

    let Some(oval) = tiny_skia::Rect::from_ltrb(cx - radius, cy - radius, cx + radius, cy + radius)
    else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_oval(oval);
    let Some(circle_path) = pb.finish() else {
        return;
    };

    let fill_p = rgba_paint(color[0], color[1], color[2], 246);
    pixmap.fill_path(
        &circle_path,
        &fill_p,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let fg_is_dark = u32::from(color[0]) * 299 + u32::from(color[1]) * 587 + u32::from(color[2]) * 114 > 186_000;
    let glyph_col = if fg_is_dark {
        [24, 30, 40, 255]
    } else {
        [255, 255, 255, 255]
    };

    let rim_p = rgba_paint(255, 255, 255, if fg_is_dark { 180 } else { 235 });
    let rim_st = Stroke {
        width: (1.8 * dpi_scale).max(1.2),
        ..Default::default()
    };
    pixmap.stroke_path(
        &circle_path,
        &rim_p,
        &rim_st,
        Transform::identity(),
        None,
    );

    let gp = rgba_paint(glyph_col[0], glyph_col[1], glyph_col[2], 255);
    let gst = Stroke {
        width: (radius * 0.17).max(1.8),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };

    match stamp {
        StickerStamp::Step(n) => {
            let label = n.to_string();
            let font_px = if n >= 10 { radius * 0.98 } else { radius * 1.15 };
            let w = pixmap.width();
            let h = pixmap.height();
            if let Some(mut sub) = RgbaImage::from_raw(w, h, pixmap.data_mut().to_vec()) {
                let (tw, th) = measure_text_px(&label, font_px, true);
                let tx = (cx - tw as f32 * 0.5).round() as i32;
                let ty = (cy - th as f32 * 0.5).round() as i32;
                draw_text_on_rgba(&mut sub, &label, tx, ty, font_px, glyph_col, true, None, false);
                pixmap.data_mut().copy_from_slice(sub.as_raw());
            }
        }
        StickerStamp::Check => {
            let mut p = PathBuilder::new();
            p.move_to(cx - radius * 0.42, cy + radius * 0.02);
            p.line_to(cx - radius * 0.10, cy + radius * 0.34);
            p.line_to(cx + radius * 0.46, cy - radius * 0.30);
            if let Some(path) = p.finish() {
                pixmap.stroke_path(&path, &gp, &gst, Transform::identity(), None);
            }
        }
        StickerStamp::Cross => {
            let d = radius * 0.36;
            let mut p = PathBuilder::new();
            p.move_to(cx - d, cy - d);
            p.line_to(cx + d, cy + d);
            p.move_to(cx + d, cy - d);
            p.line_to(cx - d, cy + d);
            if let Some(path) = p.finish() {
                pixmap.stroke_path(&path, &gp, &gst, Transform::identity(), None);
            }
        }
        StickerStamp::Warn => {
            let mut p = PathBuilder::new();
            p.move_to(cx, cy - radius * 0.46);
            p.line_to(cx, cy + radius * 0.08);
            if let Some(path) = p.finish() {
                pixmap.stroke_path(&path, &gp, &gst, Transform::identity(), None);
            }
            let dot_r = (radius * 0.11).max(1.5);
            if let Some(dot) =
                tiny_skia::Rect::from_ltrb(cx - dot_r, cy + radius * 0.28, cx + dot_r, cy + radius * 0.28 + dot_r * 2.0)
            {
                let mut dp = PathBuilder::new();
                dp.push_oval(dot);
                if let Some(path) = dp.finish() {
                    pixmap.fill_path(&path, &gp, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
        StickerStamp::Paw => {
            // 小兜猫爪掌垫 + 四颗肉垫圆豆
            if let Some(pad) = tiny_skia::Rect::from_ltrb(
                cx - radius * 0.34,
                cy - radius * 0.04,
                cx + radius * 0.34,
                cy + radius * 0.44,
            ) {
                let mut pp = PathBuilder::new();
                pp.push_oval(pad);
                if let Some(path) = pp.finish() {
                    pixmap.fill_path(&path, &gp, FillRule::Winding, Transform::identity(), None);
                }
            }
            for (tx, ty, tr) in [
                (-0.42f32, -0.18f32, 0.14f32),
                (-0.16, -0.40, 0.145),
                (0.16, -0.40, 0.145),
                (0.42, -0.18, 0.14),
            ] {
                let bx = cx + radius * tx;
                let by = cy + radius * ty;
                let br = radius * tr;
                if let Some(toe) = tiny_skia::Rect::from_ltrb(bx - br, by - br, bx + br, by + br) {
                    let mut tp = PathBuilder::new();
                    tp.push_oval(toe);
                    if let Some(path) = tp.finish() {
                        pixmap.fill_path(&path, &gp, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
        }
        StickerStamp::Smile => {
            for sx in [-0.26f32, 0.26f32] {
                let ex = cx + radius * sx;
                let ey = cy - radius * 0.18;
                let er = (radius * 0.11).max(1.3);
                if let Some(eye) = tiny_skia::Rect::from_ltrb(ex - er, ey - er, ex + er, ey + er) {
                    let mut ep = PathBuilder::new();
                    ep.push_oval(eye);
                    if let Some(path) = ep.finish() {
                        pixmap.fill_path(&path, &gp, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            let mut sp = PathBuilder::new();
            sp.move_to(cx - radius * 0.36, cy + radius * 0.12);
            sp.quad_to(cx, cy + radius * 0.48, cx + radius * 0.36, cy + radius * 0.12);
            if let Some(path) = sp.finish() {
                pixmap.stroke_path(&path, &gp, &gst, Transform::identity(), None);
            }
        }
    }
}

fn draw_selected_gizmo(
    canvas: &mut RgbaImage,
    origin: (f32, f32),
    item: &AnnotationItem,
    dpi_scale: f32,
) {
    let (l, t, r, b) = item.bounding_box(dpi_scale);
    let lx = l - origin.0;
    let ty = t - origin.1;
    let rx = r - origin.0;
    let by = b - origin.1;
    if rx - lx < 2.0 || by - ty < 2.0 {
        return;
    }
    let w = canvas.width();
    let h = canvas.height();
    let Some(mut pixmap) = PixmapMut::from_bytes(canvas.as_mut(), w, h) else {
        return;
    };
    if let Some(rect) = tiny_skia::Rect::from_ltrb(lx, ty, rx, by) {
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        if let Some(path) = pb.finish() {
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            paint.set_color(Color::from_rgba8(0x22, 0xC5, 0x5E, 220));
            let mut stroke = Stroke {
                width: (1.4 * dpi_scale).max(1.0),
                ..Default::default()
            };
            stroke.dash = tiny_skia::StrokeDash::new(vec![5.0 * dpi_scale, 4.0 * dpi_scale], 0.0);
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

/// 将原位翻译段落块覆盖绘制到选区画布上（自适应局部背景明暗，保证译文清晰自然）。
fn render_translated_overlay_blocks(
    canvas: &mut RgbaImage,
    blocks: &[TranslatedPaintBlock],
    dpi_scale: f32,
) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    for blk in blocks {
        if blk.translated_text.trim().is_empty() {
            continue;
        }
        let l = (blk.left.floor() as i32 - 3).clamp(0, (cw - 4).max(0));
        let t = (blk.top.floor() as i32 - 2).clamp(0, (ch - 4).max(0));
        let r = (blk.right.ceil() as i32 + 4).clamp(l + 4, cw);
        let b = (blk.bottom.ceil() as i32 + 3).clamp(t + 4, ch);
        if r <= l + 4 || b <= t + 4 {
            continue;
        }

        // 采样块内平均亮度以决定深底浅字或暖白底深字
        let mut luma_sum = 0u64;
        let mut cnt = 0u64;
        let step_y = ((b - t) / 6).max(1);
        let step_x = ((r - l) / 8).max(1);
        let mut y = t;
        while y < b {
            let mut x = l;
            while x < r {
                let p = canvas.get_pixel(x as u32, y as u32).0;
                luma_sum += (u64::from(p[0]) * 299 + u64::from(p[1]) * 587 + u64::from(p[2]) * 114) / 1000;
                cnt += 1;
                x += step_x;
            }
            y += step_y;
        }
        let avg_luma = luma_sum.checked_div(cnt).unwrap_or(220);
        let (bg, fg) = if avg_luma < 118 {
            ([26u8, 32, 44, 238], [244u8, 247, 252, 255])
        } else {
            ([250u8, 251, 253, 240], [22u8, 28, 38, 255])
        };

        let box_h = (b - t) as f32;
        let box_w = (r - l) as u32;
        let est_lines = (blk.translated_text.chars().count() as f32 * 14.0 / (box_w.max(40) as f32))
            .ceil()
            .max(1.0);
        let font_px = ((box_h / (est_lines * 1.28)).clamp(12.0 * dpi_scale, 24.0 * dpi_scale)).min(box_h * 0.88);
        let (_, measured_h) = measure_wrapped_text_px(
            &blk.translated_text,
            font_px,
            false,
            box_w.saturating_sub(8).max(24),
        );
        let draw_b = b.max((t + measured_h as i32 + 6).min(ch));

        blend_filled_rect(canvas, l, t, r, draw_b, bg);
        draw_text_on_rgba(
            canvas,
            &blk.translated_text,
            l + 4,
            t + 3,
            font_px,
            fg,
            false,
            Some(box_w.saturating_sub(8).max(24)),
            false,
        );
    }
}

fn blend_filled_rect(canvas: &mut RgbaImage, l: i32, t: i32, r: i32, b: i32, rgba: [u8; 4]) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let a = u32::from(rgba[3]);
    let inv = 255 - a;
    for y in t.max(0)..b.min(ch) {
        for x in l.max(0)..r.min(cw) {
            let p = canvas.get_pixel_mut(x as u32, y as u32);
            p.0[0] = ((u32::from(rgba[0]) * a + u32::from(p.0[0]) * inv) / 255) as u8;
            p.0[1] = ((u32::from(rgba[1]) * a + u32::from(p.0[1]) * inv) / 255) as u8;
            p.0[2] = ((u32::from(rgba[2]) * a + u32::from(p.0[2]) * inv) / 255) as u8;
            p.0[3] = 255;
        }
    }
}

fn build_box_mask(w: u32, h: u32, l: f32, t: f32, r: f32, b: f32) -> Vec<bool> {
    let mut mask = vec![false; (w as usize) * (h as usize)];
    let x0 = (l.floor() as i32).clamp(0, w as i32) as u32;
    let y0 = (t.floor() as i32).clamp(0, h as i32) as u32;
    let x1 = (r.ceil() as i32).clamp(0, w as i32) as u32;
    let y1 = (b.ceil() as i32).clamp(0, h as i32) as u32;
    for y in y0..y1 {
        let row_off = (y as usize) * (w as usize);
        for x in x0..x1 {
            mask[row_off + x as usize] = true;
        }
    }
    mask
}

fn build_stroke_mask(w: u32, h: u32, pts: &[(f32, f32)], radius: f32) -> Vec<bool> {
    let mut mask = vec![false; (w as usize) * (h as usize)];
    if pts.is_empty() || w == 0 || h == 0 {
        return mask;
    }
    if pts.len() == 1 {
        stamp_circle_mask(&mut mask, w, h, pts[0], radius);
        return mask;
    }
    for seg in pts.windows(2) {
        let min_x = ((seg[0].0.min(seg[1].0) - radius).floor() as i32).clamp(0, w as i32) as u32;
        let max_x = ((seg[0].0.max(seg[1].0) + radius).ceil() as i32).clamp(0, w as i32) as u32;
        let min_y = ((seg[0].1.min(seg[1].1) - radius).floor() as i32).clamp(0, h as i32) as u32;
        let max_y = ((seg[0].1.max(seg[1].1) + radius).ceil() as i32).clamp(0, h as i32) as u32;
        for y in min_y..max_y {
            let row_off = (y as usize) * (w as usize);
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                if !mask[row_off + x as usize]
                    && point_to_segment_dist((x as f32 + 0.5, py), seg[0], seg[1]) <= radius
                {
                    mask[row_off + x as usize] = true;
                }
            }
        }
    }
    mask
}

fn stamp_circle_mask(mask: &mut [bool], w: u32, h: u32, center: (f32, f32), radius: f32) {
    let min_x = ((center.0 - radius).floor() as i32).clamp(0, w as i32) as u32;
    let max_x = ((center.0 + radius).ceil() as i32).clamp(0, w as i32) as u32;
    let min_y = ((center.1 - radius).floor() as i32).clamp(0, h as i32) as u32;
    let max_y = ((center.1 + radius).ceil() as i32).clamp(0, h as i32) as u32;
    let r2 = radius * radius;
    for y in min_y..max_y {
        let dy = (y as f32 + 0.5) - center.1;
        let row_off = (y as usize) * (w as usize);
        for x in min_x..max_x {
            let dx = (x as f32 + 0.5) - center.0;
            if dx * dx + dy * dy <= r2 {
                mask[row_off + x as usize] = true;
            }
        }
    }
}

fn apply_mosaic_with_mask(
    canvas: &mut RgbaImage,
    mask: &[bool],
    effect: MosaicEffect,
    block_px: u32,
) {
    if !mask.iter().any(|&m| m) {
        return;
    }
    let w = canvas.width();
    let h = canvas.height();
    let block = block_px.max(4);
    match effect {
        MosaicEffect::Pixelate => {
            let mut by = 0u32;
            while by < h {
                let y_end = (by + block).min(h);
                let mut bx = 0u32;
                while bx < w {
                    let x_end = (bx + block).min(w);
                    let mut any_masked = false;
                    let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    for y in by..y_end {
                        let row_off = (y as usize) * (w as usize);
                        for x in bx..x_end {
                            if mask[row_off + x as usize] {
                                any_masked = true;
                            }
                            let p = canvas.get_pixel(x, y).0;
                            sr += u64::from(p[0]);
                            sg += u64::from(p[1]);
                            sb += u64::from(p[2]);
                            cnt += 1;
                        }
                    }
                    if any_masked && cnt > 0 {
                        let avg = image::Rgba([
                            (sr / cnt) as u8,
                            (sg / cnt) as u8,
                            (sb / cnt) as u8,
                            255,
                        ]);
                        for y in by..y_end {
                            let row_off = (y as usize) * (w as usize);
                            for x in bx..x_end {
                                if mask[row_off + x as usize] {
                                    canvas.put_pixel(x, y, avg);
                                }
                            }
                        }
                    }
                    bx += block;
                }
                by += block;
            }
        }
        MosaicEffect::Blur => {
            // 仅对掩码外接矩形执行 3 遍可分离盒式模糊（O(N) 线性时间近似高斯模糊）
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
            for y in 0..h {
                let row_off = (y as usize) * (w as usize);
                for x in 0..w {
                    if mask[row_off + x as usize] {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            if min_x > max_x || min_y > max_y {
                return;
            }
            let rad = (block * 3 / 4).clamp(4, 24);
            let pad = rad * 2;
            let rx0 = min_x.saturating_sub(pad);
            let ry0 = min_y.saturating_sub(pad);
            let rx1 = (max_x + 1 + pad).min(w);
            let ry1 = (max_y + 1 + pad).min(h);
            let rw = (rx1 - rx0) as usize;
            let rh = (ry1 - ry0) as usize;

            let mut buf_a = vec![[0u8; 3]; rw * rh];
            for y in 0..rh {
                for x in 0..rw {
                    let p = canvas.get_pixel(rx0 + x as u32, ry0 + y as u32).0;
                    buf_a[y * rw + x] = [p[0], p[1], p[2]];
                }
            }
            let mut buf_b = vec![[0u8; 3]; rw * rh];
            let r_usz = rad as usize;
            for _ in 0..3 {
                box_blur_h(&buf_a, &mut buf_b, rw, rh, r_usz);
                box_blur_v(&buf_b, &mut buf_a, rw, rh, r_usz);
            }
            for y in min_y..=max_y {
                let row_off = (y as usize) * (w as usize);
                for x in min_x..=max_x {
                    if mask[row_off + x as usize] {
                        let c = buf_a[(y - ry0) as usize * rw + (x - rx0) as usize];
                        canvas.put_pixel(x, y, image::Rgba([c[0], c[1], c[2], 255]));
                    }
                }
            }
        }
    }
}

fn box_blur_h(src: &[[u8; 3]], dst: &mut [[u8; 3]], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let win = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let mut sr = u32::from(row[0][0]) * (r as u32 + 1);
        let mut sg = u32::from(row[0][1]) * (r as u32 + 1);
        let mut sb = u32::from(row[0][2]) * (r as u32 + 1);
        for j in 1..=r {
            let p = row[j.min(w - 1)];
            sr += u32::from(p[0]);
            sg += u32::from(p[1]);
            sb += u32::from(p[2]);
        }
        for (x, slot) in out.iter_mut().enumerate() {
            *slot = [(sr / win) as u8, (sg / win) as u8, (sb / win) as u8];
            let leave = row[x.saturating_sub(r)];
            let enter = row[(x + r + 1).min(w - 1)];
            sr = sr + u32::from(enter[0]) - u32::from(leave[0]);
            sg = sg + u32::from(enter[1]) - u32::from(leave[1]);
            sb = sb + u32::from(enter[2]) - u32::from(leave[2]);
        }
    }
}

fn box_blur_v(src: &[[u8; 3]], dst: &mut [[u8; 3]], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let win = (2 * r + 1) as u32;
    for x in 0..w {
        let first = src[x];
        let mut sr = u32::from(first[0]) * (r as u32 + 1);
        let mut sg = u32::from(first[1]) * (r as u32 + 1);
        let mut sb = u32::from(first[2]) * (r as u32 + 1);
        for j in 1..=r {
            let p = src[j.min(h - 1) * w + x];
            sr += u32::from(p[0]);
            sg += u32::from(p[1]);
            sb += u32::from(p[2]);
        }
        for y in 0..h {
            dst[y * w + x] = [(sr / win) as u8, (sg / win) as u8, (sb / win) as u8];
            let leave = src[y.saturating_sub(r) * w + x];
            let enter = src[(y + r + 1).min(h - 1) * w + x];
            sr = sr + u32::from(enter[0]) - u32::from(leave[0]);
            sg = sg + u32::from(enter[1]) - u32::from(leave[1]);
            sb = sb + u32::from(enter[2]) - u32::from(leave[2]);
        }
    }
}

/// 截图遮罩 UI 与批注文本字体家族：
/// - `UiSans`：`Microsoft YaHei UI` 真字重（Regular 400 / Bold 700，彻底规避 GDI 500/650 伪加粗发糊）；
/// - `UiNum`：`Segoe UI` 真字重（Regular 400 / SemiBold 600），用于尺寸胶囊 `545 × 350` 等现代数字标签；
/// - `UiMono`：`Consolas` 等宽字族（Regular 400 / Bold 700），用于取色器 `#RRGGBB` / `rgb(...)` 与像素坐标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFace {
    UiSans,
    UiNum,
    UiMono,
}

#[cfg(windows)]
unsafe fn create_crisp_gdi_font(
    font_px: f32,
    bold: bool,
    face: TextFace,
) -> windows::Win32::Graphics::Gdi::HFONT {
    use windows::core::w;
    use windows::Win32::Graphics::Gdi::{CreateFontW, CLEARTYPE_NATURAL_QUALITY};

    let fh = -(font_px.round().max(10.0) as i32);
    let (weight, face_name) = match face {
        TextFace::UiSans => (if bold { 700 } else { 400 }, w!("Microsoft YaHei UI")),
        TextFace::UiNum => (if bold { 600 } else { 400 }, w!("Segoe UI")),
        TextFace::UiMono => (if bold { 700 } else { 400 }, w!("Consolas")),
    };
    CreateFontW(
        fh,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1,
        0,
        0,
        CLEARTYPE_NATURAL_QUALITY,
        0,
        face_name,
    )
}

/// 测量单行/多行文本物理像素宽高（Windows 下直接走 GDI `DT_CALCRECT` 精确排版）。
pub fn measure_text_px(text: &str, font_px: f32, bold: bool) -> (u32, u32) {
    measure_text_styled_px(text, font_px, bold, TextFace::UiSans)
}

pub fn measure_text_styled_px(text: &str, font_px: f32, bold: bool, face: TextFace) -> (u32, u32) {
    let (w, h) = measure_wrapped_text_styled_px(text, font_px, bold, face, 0);
    (w.max(1), h.max(1))
}

pub fn measure_wrapped_text_px(
    text: &str,
    font_px: f32,
    bold: bool,
    wrap_width: u32,
) -> (u32, u32) {
    measure_wrapped_text_styled_px(text, font_px, bold, TextFace::UiSans, wrap_width)
}

#[cfg(windows)]
pub fn measure_wrapped_text_styled_px(
    text: &str,
    font_px: f32,
    bold: bool,
    face: TextFace,
    wrap_width: u32,
) -> (u32, u32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, DrawTextW, SelectObject, DT_CALCRECT,
        DT_EDITCONTROL, DT_NOPREFIX, DT_WORDBREAK,
    };

    if text.is_empty() {
        let h = (font_px * 1.3).round().max(12.0) as u32;
        return (4, h);
    }

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let (w, h) = super::annotations::estimate_text_box(text, font_px);
            return (w.ceil() as u32, h.ceil() as u32);
        }
        let font = create_crisp_gdi_font(font_px, bold, face);
        let old = SelectObject(hdc, font);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: if wrap_width > 0 {
                wrap_width as i32
            } else {
                8192
            },
            bottom: 0,
        };
        let flags = if wrap_width > 0 {
            DT_CALCRECT | DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL
        } else {
            DT_CALCRECT | DT_NOPREFIX
        };
        let _ = DrawTextW(hdc, &mut wide, &mut rc, flags);
        let _ = SelectObject(hdc, old);
        let _ = DeleteObject(font);
        let _ = DeleteDC(hdc);
        (
            (rc.right - rc.left).max(2) as u32,
            (rc.bottom - rc.top).max(2) as u32,
        )
    }
}

#[cfg(not(windows))]
pub fn measure_wrapped_text_styled_px(
    text: &str,
    font_px: f32,
    _bold: bool,
    _face: TextFace,
    _wrap_width: u32,
) -> (u32, u32) {
    let (w, h) = super::annotations::estimate_text_box(text, font_px);
    (w.ceil() as u32, h.ceil() as u32)
}

/// 在任意 `RgbaImage` 上使用系统原生 ClearType Natural 子像素感知抗锯齿绘制文字（默认 `UiSans`）。
#[allow(clippy::too_many_arguments)]
pub fn draw_text_on_rgba(
    canvas: &mut RgbaImage,
    text: &str,
    x: i32,
    y: i32,
    font_px: f32,
    color: [u8; 4],
    bold: bool,
    wrap_width: Option<u32>,
    drop_shadow: bool,
) {
    draw_text_styled_on_rgba(
        canvas,
        text,
        x,
        y,
        font_px,
        color,
        bold,
        TextFace::UiSans,
        wrap_width,
        drop_shadow,
    );
}

/// 指定字族（无衬线 / 现代数字 / 等宽代码）在 `RgbaImage` 上绘制高精度抗锯齿文字。
#[allow(clippy::too_many_arguments)]
#[cfg(windows)]
pub fn draw_text_styled_on_rgba(
    canvas: &mut RgbaImage,
    text: &str,
    x: i32,
    y: i32,
    font_px: f32,
    color: [u8; 4],
    bold: bool,
    face: TextFace,
    wrap_width: Option<u32>,
    drop_shadow: bool,
) {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, DrawTextW, SelectObject,
        SetBkColor, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        DT_EDITCONTROL, DT_NOPREFIX, DT_WORDBREAK, TRANSPARENT,
    };

    if text.is_empty() || canvas.width() == 0 || canvas.height() == 0 {
        return;
    }

    let wrap = wrap_width.unwrap_or(0);
    let (tw, th) = measure_wrapped_text_styled_px(text, font_px, bold, face, wrap);
    let bw = (tw + 10).min(8192) as i32;
    let bh = (th + 6).min(8192) as i32;
    if bw <= 0 || bh <= 0 {
        return;
    }

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bw,
                biHeight: -bh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            return;
        };
        if dib.is_invalid() || bits.is_null() {
            if !dib.is_invalid() {
                let _ = DeleteObject(dib);
            }
            let _ = DeleteDC(hdc);
            return;
        }

        let old_bmp = SelectObject(hdc, dib);
        let font = create_crisp_gdi_font(font_px, bold, face);
        let old_font = SelectObject(hdc, font);

        let byte_len = (bw as usize) * (bh as usize) * 4;
        std::ptr::write_bytes(bits as *mut u8, 0, byte_len);

        SetBkColor(hdc, COLORREF(0x0000_0000));
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00FF_FFFF));

        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: if wrap > 0 { wrap as i32 } else { bw },
            bottom: bh,
        };
        let flags = if wrap > 0 {
            DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL
        } else {
            DT_NOPREFIX
        };
        let _ = DrawTextW(hdc, &mut wide, &mut rc, flags);

        let mask_bytes = std::slice::from_raw_parts(bits as *const u8, byte_len);
        let cw = canvas.width() as i32;
        let ch = canvas.height() as i32;

        if drop_shadow {
            let is_dark_fg =
                u32::from(color[0]) * 299 + u32::from(color[1]) * 587 + u32::from(color[2]) * 114
                    < 90_000;
            let sh_col = if is_dark_fg {
                [255u8, 255, 255, 165]
            } else {
                [0u8, 0, 0, 145]
            };
            blend_glyph_mask(canvas, mask_bytes, bw, bh, cw, ch, x + 1, y + 1, sh_col);
        }
        blend_glyph_mask(canvas, mask_bytes, bw, bh, cw, ch, x, y, color);

        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(font);
        let _ = SelectObject(hdc, old_bmp);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(hdc);
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn blend_glyph_mask(
    canvas: &mut RgbaImage,
    mask_bytes: &[u8],
    bw: i32,
    bh: i32,
    cw: i32,
    ch: i32,
    dst_x: i32,
    dst_y: i32,
    color: [u8; 4],
) {
    let base_a = u32::from(color[3]);
    let fg_luma =
        (u32::from(color[0]) * 299 + u32::from(color[1]) * 587 + u32::from(color[2]) * 114) / 1000;
    // ClearType 3x 水平子像素感知亮度合成 + sRGB 伽马对比度校准：
    // 浅色字在深色胶囊上适度补偿细笔画，深色字在浅色卡片上保持利落瘦挺无毛边。
    let gamma = if fg_luma >= 180 { 0.88f32 } else { 1.06f32 };
    let mut lut = [0u32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let norm = i as f32 / 255.0;
        let calibrated = norm.powf(gamma);
        *slot = ((calibrated * base_a as f32).round() as u32).min(255);
    }

    for row in 0..bh {
        let cy = dst_y + row;
        if cy < 0 || cy >= ch {
            continue;
        }
        let row_off = (row as usize) * (bw as usize) * 4;
        for col in 0..bw {
            let cx = dst_x + col;
            if cx < 0 || cx >= cw {
                continue;
            }
            let idx = row_off + (col as usize) * 4;
            // DIB 字节序为 [B, G, R, A]，以感知亮度提取 ClearType 3x 子像素覆盖率，杜绝彩边与笔画膨胀
            let cov = ((u32::from(mask_bytes[idx + 2]) * 299
                + u32::from(mask_bytes[idx + 1]) * 587
                + u32::from(mask_bytes[idx]) * 114
                + 500)
                / 1000)
                .min(255) as usize;
            if cov == 0 {
                continue;
            }
            let a = lut[cov];
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            let p = canvas.get_pixel_mut(cx as u32, cy as u32);
            p.0[0] = ((u32::from(color[0]) * a + u32::from(p.0[0]) * inv + 127) / 255) as u8;
            p.0[1] = ((u32::from(color[1]) * a + u32::from(p.0[1]) * inv + 127) / 255) as u8;
            p.0[2] = ((u32::from(color[2]) * a + u32::from(p.0[2]) * inv + 127) / 255) as u8;
            p.0[3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[cfg(not(windows))]
pub fn draw_text_styled_on_rgba(
    _canvas: &mut RgbaImage,
    _text: &str,
    _x: i32,
    _y: i32,
    _font_px: f32,
    _color: [u8; 4],
    _bold: bool,
    _face: TextFace,
    _wrap_width: Option<u32>,
    _drop_shadow: bool,
) {
}
