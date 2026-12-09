//! 截图悬浮工具栏、二级贴纸栏与分享菜单的 `24×24` 精雕矢量图标渲染引擎。
//!
//! 设计准则：
//! - 统一基于 `24×24` 标准网格（安全区 `3.5..20.5`）与精确三次贝塞尔圆弧建模；
//! - 正交水平/垂直线段按当前物理线宽奇偶自动对齐像素中心或像素边界，消除 `1x` / `1.25x` / `1.5x` 下的单侧发虚；
//! - 全矢量绘制「原位翻译（双叠卡 `文/A` + 离屏镂空遮挡）」与「离线识字（圆角取景框 + 矢量 `文`）」，彻底告别小字号位图字体糊边。

use super::annotations::{StickerPreset, ToolKind};
use super::overlay_ui::{SmartPopupHit, ToolbarAction};
use image::RgbaImage;
use std::f32::consts::PI;
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

/// 圆弧四段三次贝塞尔拟合常数 `(4 / 3) * tan(pi / 8)`。
const KAPPA_90: f32 = 0.552_284_8;

/// `24×24` 离屏矢量画布：将设计坐标映射到局部超清晰预乘 `Pixmap`，支持 `BlendMode::Clear` 镂空叠层。
struct IconCanvas {
    pixmap: Pixmap,
    pad: f32,
    unit: f32,
    stroke_px: f32,
}

impl IconCanvas {
    fn new(size_px: f32, dpi_scale: f32, viewbox_stroke: f32) -> Option<(Self, i32)> {
        let box_px = size_px.round().max(12.0);
        let pad = (2.0 * dpi_scale).ceil().max(2.0);
        let total = (box_px + pad * 2.0).round() as u32;
        let pixmap = Pixmap::new(total, total)?;
        let unit = box_px / 24.0;
        let stroke_px = (viewbox_stroke * unit).max(1.15);
        Some((
            Self {
                pixmap,
                pad,
                unit,
                stroke_px,
            },
            total as i32,
        ))
    }

    #[inline]
    fn x(&self, vx: f32) -> f32 {
        self.pad + vx * self.unit
    }

    #[inline]
    fn y(&self, vy: f32) -> f32 {
        self.pad + vy * self.unit
    }

    #[inline]
    fn r(&self, vr: f32) -> f32 {
        vr * self.unit
    }

    /// 正交边像素网格对齐：线宽接近奇数像素时对齐 `n + 0.5`，接近偶数像素时对齐 `n.0`，确保四边浓淡一致。
    #[inline]
    fn snap(&self, px: f32) -> f32 {
        snap_ortho_coord(px, self.stroke_px)
    }

    #[inline]
    fn sx(&self, vx: f32) -> f32 {
        self.snap(self.x(vx))
    }

    #[inline]
    fn sy(&self, vy: f32) -> f32 {
        self.snap(self.y(vy))
    }

    fn stroke_with(&mut self, path: &Path, color: [u8; 4], width_scale: f32) {
        let paint = make_paint(color);
        let st = Stroke {
            width: (self.stroke_px * width_scale).max(1.05),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        self.pixmap
            .stroke_path(path, &paint, &st, Transform::identity(), None);
    }

    fn stroke(&mut self, path: &Path, color: [u8; 4]) {
        self.stroke_with(path, color, 1.0);
    }

    fn fill(&mut self, path: &Path, color: [u8; 4]) {
        let paint = make_paint(color);
        self.pixmap
            .fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    /// 从当前离屏图标图层中擦除指定闭合区域（用于双层叠卡的前后遮挡镂空，不影响底层按钮背景）。
    fn punch_out(&mut self, path: &Path) {
        let mut paint = Paint {
            anti_alias: true,
            blend_mode: BlendMode::Clear,
            ..Default::default()
        };
        paint.set_color_rgba8(0, 0, 0, 255);
        self.pixmap
            .fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    /// 将离屏预乘 `Pixmap` 按 `SrcOver` 精确合成至不透明 `patch` 的指定中心位置。
    fn composite_into(&self, patch: &mut RgbaImage, center: (f32, f32)) {
        let tw = self.pixmap.width() as i32;
        let th = self.pixmap.height() as i32;
        let x0 = (center.0 - tw as f32 * 0.5).round() as i32;
        let y0 = (center.1 - th as f32 * 0.5).round() as i32;
        let pw = patch.width() as i32;
        let ph = patch.height() as i32;
        let src = self.pixmap.data();

        for ly in 0..th {
            let dy = y0 + ly;
            if dy < 0 || dy >= ph {
                continue;
            }
            for lx in 0..tw {
                let dx = x0 + lx;
                if dx < 0 || dx >= pw {
                    continue;
                }
                let si = ((ly * tw + lx) * 4) as usize;
                let sa = u32::from(src[si + 3]);
                if sa == 0 {
                    continue;
                }
                let sr = u32::from(src[si]);
                let sg = u32::from(src[si + 1]);
                let sb = u32::from(src[si + 2]);
                let dst = patch.get_pixel_mut(dx as u32, dy as u32);
                if sa >= 255 {
                    dst.0 = [sr as u8, sg as u8, sb as u8, 255];
                } else {
                    let inv = 255 - sa;
                    let r = (sr + (u32::from(dst.0[0]) * inv + 127) / 255).min(255) as u8;
                    let g = (sg + (u32::from(dst.0[1]) * inv + 127) / 255).min(255) as u8;
                    let b = (sb + (u32::from(dst.0[2]) * inv + 127) / 255).min(255) as u8;
                    dst.0 = [r, g, b, 255];
                }
            }
        }
    }
}

#[inline]
fn snap_ortho_coord(v: f32, stroke_w: f32) -> f32 {
    let nearest = stroke_w.round();
    if (stroke_w - nearest).abs() < 0.28 {
        if (nearest as i32) % 2 == 1 {
            v.floor() + 0.5
        } else {
            v.round()
        }
    } else {
        (v * 2.0).round() * 0.5
    }
}

#[inline]
fn make_paint(c: [u8; 4]) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p
}

#[inline]
fn with_alpha(c: [u8; 4], alpha: u8) -> [u8; 4] {
    let a = ((u32::from(c[3]) * u32::from(alpha) + 127) / 255) as u8;
    [c[0], c[1], c[2], a]
}

/// 构造精确三次贝塞尔圆角矩形路径。
pub(super) fn rounded_rect_path(l: f32, t: f32, r: f32, b: f32, radius: f32) -> Option<Path> {
    if r - l < 0.5 || b - t < 0.5 {
        return None;
    }
    let rad = radius.min((r - l) * 0.5).min((b - t) * 0.5).max(0.0);
    if rad < 0.35 {
        let rect = tiny_skia::Rect::from_ltrb(l, t, r, b)?;
        let mut pb = PathBuilder::new();
        pb.push_rect(rect);
        return pb.finish();
    }
    let k = KAPPA_90 * rad;
    let mut pb = PathBuilder::new();
    pb.move_to(l + rad, t);
    pb.line_to(r - rad, t);
    pb.cubic_to(r - rad + k, t, r, t + rad - k, r, t + rad);
    pb.line_to(r, b - rad);
    pb.cubic_to(r, b - rad + k, r - rad + k, b, r - rad, b);
    pb.line_to(l + rad, b);
    pb.cubic_to(l + rad - k, b, l, b - rad + k, l, b - rad);
    pb.line_to(l, t + rad);
    pb.cubic_to(l, t + rad - k, l + rad - k, t, l + rad, t);
    pb.close();
    pb.finish()
}

/// 构造精确四段三次贝塞尔正圆路径。
fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    if r <= 0.15 {
        return None;
    }
    let k = KAPPA_90 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r, cy);
    pb.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    pb.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    pb.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    pb.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    pb.close();
    pb.finish()
}

/// 向 `PathBuilder` 追加任意角度区间的精确三次贝塞尔圆弧（支持分段 `<= 90°` 高精度逼近）。
fn push_arc_segments(
    pb: &mut PathBuilder,
    cx: f32,
    cy: f32,
    r: f32,
    start_rad: f32,
    sweep_rad: f32,
    move_to_start: bool,
) {
    let steps = ((sweep_rad.abs() / (PI * 0.5)).ceil() as usize).max(1);
    let seg = sweep_rad / (steps as f32);
    let k = (4.0 / 3.0) * (seg * 0.25).tan();

    let sx = cx + r * start_rad.cos();
    let sy = cy + r * start_rad.sin();
    if move_to_start {
        pb.move_to(sx, sy);
    } else {
        pb.line_to(sx, sy);
    }

    for i in 0..steps {
        let a0 = start_rad + seg * (i as f32);
        let a1 = a0 + seg;
        let (sin0, cos0) = a0.sin_cos();
        let (sin1, cos1) = a1.sin_cos();
        let p0x = cx + r * cos0;
        let p0y = cy + r * sin0;
        let p3x = cx + r * cos1;
        let p3y = cy + r * sin1;
        let c1x = p0x - k * r * sin0;
        let c1y = p0y + k * r * cos0;
        let c2x = p3x + k * r * sin1;
        let c2y = p3y - k * r * cos1;
        pb.cubic_to(c1x, c1y, c2x, c2y, p3x, p3y);
    }
}

/// 在指定矩形区域内绘制纯矢量汉字 `文`（顶圆点 + 横梁 + 舒展撇捺曲线，零字体引擎糊边）。
fn build_vector_wen_path(ic: &IconCanvas, cx_v: f32, cy_v: f32, half_v: f32) -> Option<Path> {
    let cx = ic.x(cx_v);
    let cy = ic.y(cy_v);
    let h = ic.r(half_v);
    let bar_y = ic.snap(cy - h * 0.48);

    let mut pb = PathBuilder::new();
    // 顶部微斜点画
    pb.move_to(cx - h * 0.06, cy - h * 0.94);
    pb.line_to(cx + h * 0.07, bar_y - h * 0.16);
    // 横画
    pb.move_to(cx - h * 0.94, bar_y);
    pb.line_to(cx + h * 0.94, bar_y);
    // 撇画（自横画偏右顺滑向左下舒展）
    pb.move_to(cx + h * 0.52, bar_y);
    pb.cubic_to(
        cx + h * 0.38,
        cy + h * 0.24,
        cx - h * 0.10,
        cy + h * 0.68,
        cx - h * 0.92,
        cy + h * 0.94,
    );
    // 捺画（自左上向右下平稳收笔）
    pb.move_to(cx - h * 0.56, bar_y + h * 0.24);
    pb.cubic_to(
        cx - h * 0.18,
        cy + h * 0.34,
        cx + h * 0.28,
        cy + h * 0.72,
        cx + h * 0.92,
        cy + h * 0.94,
    );
    pb.finish()
}

/// 绘制主悬浮工具栏 18 枚精雕矢量图标。
pub fn paint_toolbar_vector_icon(
    patch: &mut RgbaImage,
    action: ToolbarAction,
    center: (f32, f32),
    size_px: f32,
    color: [u8; 4],
    dpi_scale: f32,
    selected: bool,
) {
    let base_vb_stroke = match action {
        ToolbarAction::Confirm => 2.05,
        ToolbarAction::Cancel => 1.92,
        _ => 1.72,
    };
    let Some((mut ic, _)) = IconCanvas::new(size_px, dpi_scale, base_vb_stroke) else {
        return;
    };
    let wash = with_alpha(color, if selected { 34 } else { 18 });

    match action {
        ToolbarAction::Tool(ToolKind::Select) => {
            // 现代设计工具（Figma / Lucide MousePointer2）流线四点选择指针：1x/1.5x 零细柄粘连、棱角利落
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(4.8), ic.y(4.8));
            pb.line_to(ic.x(10.5), ic.y(19.4));
            pb.line_to(ic.x(13.2), ic.y(13.2));
            pb.line_to(ic.x(19.4), ic.y(10.5));
            pb.close();
            if let Some(p) = pb.finish() {
                ic.fill(&p, wash);
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Tool(ToolKind::Rect) => {
            // 1:1 像素对齐圆角方框（与圆框/笑脸/马赛克/文字严格处于同一水平视觉基线）
            let l = ic.sx(4.0);
            let t = ic.sy(4.0);
            let r = ic.sx(20.0);
            let b = ic.sy(20.0);
            if let Some(p) = rounded_rect_path(l, t, r, b, ic.r(2.4)) {
                if selected {
                    ic.fill(&p, wash);
                }
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Tool(ToolKind::Ellipse) => {
            // 光学等重正圆
            if let Some(p) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(7.95)) {
                if selected {
                    ic.fill(&p, wash);
                }
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Tool(ToolKind::Sticker) => {
            // 饱满圆脸 + 双圆眼 + 自然上扬微笑圆弧
            if let Some(face) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.15)) {
                if selected {
                    ic.fill(&face, wash);
                }
                ic.stroke(&face, color);
            }
            let eye_r = ic.r(1.12).max(1.0);
            for vx in [9.1f32, 14.9f32] {
                if let Some(eye) = circle_path(ic.x(vx), ic.y(9.75), eye_r) {
                    ic.fill(&eye, color);
                }
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(8.35), ic.y(13.65));
            pb.cubic_to(
                ic.x(9.45),
                ic.y(16.45),
                ic.x(14.55),
                ic.y(16.45),
                ic.x(15.65),
                ic.y(13.65),
            );
            if let Some(mouth) = pb.finish() {
                ic.stroke_with(&mouth, color, 0.95);
            }
        }
        ToolbarAction::Tool(ToolKind::Arrow) => {
            // 黄金比例右上斜箭头（杆长与翼展协调呼吸）
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(5.8), ic.y(18.2));
            pb.line_to(ic.x(17.9), ic.y(6.1));
            pb.move_to(ic.x(9.6), ic.sy(6.0));
            pb.line_to(ic.sx(18.0), ic.sy(6.0));
            pb.line_to(ic.sx(18.0), ic.y(14.4));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Tool(ToolKind::Brush) => {
            // 精雕 45° 铅笔：饱满笔杆与圆框/方框等视觉体量 + 半圆橡皮顶帽 + 金属箍环线 + 锥形笔尖
            let w = 2.48f32;
            let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
            let nx = w * inv_sqrt2;
            let ny = w * inv_sqrt2;
            let sx_c = 7.35f32;
            let sy_c = 16.65f32;
            let ex_c = 16.85f32;
            let ey_c = 7.15f32;

            let mut body = PathBuilder::new();
            body.move_to(ic.x(3.85), ic.y(20.15));
            body.line_to(ic.x(sx_c - nx), ic.y(sy_c - ny));
            // 沿上侧笔杆直达半圆顶帽切点 (-135° -> +45°)
            push_arc_segments(
                &mut body,
                ic.x(ex_c),
                ic.y(ey_c),
                ic.r(w),
                -0.75 * PI,
                PI,
                false,
            );
            body.line_to(ic.x(sx_c + nx), ic.y(sy_c + ny));
            body.close();
            if let Some(p) = body.finish() {
                if selected {
                    ic.fill(&p, wash);
                }
                ic.stroke_with(&p, color, 0.96);
            }

            // 橡皮金属箍分隔线
            let cx_col = 14.55f32;
            let cy_col = 9.45f32;
            let mut collar = PathBuilder::new();
            collar.move_to(ic.x(cx_col - nx), ic.y(cy_col - ny));
            collar.line_to(ic.x(cx_col + nx), ic.y(cy_col + ny));
            if let Some(p) = collar.finish() {
                ic.stroke_with(&p, color, 0.92);
            }
        }
        ToolbarAction::Tool(ToolKind::Mosaic) => {
            // 外层圆角方框 + 内缩留白 4×4 精细像素棋盘格（彻底消除黑块与边框粘连）
            let l = ic.sx(3.8);
            let t = ic.sy(3.8);
            let r = ic.sx(20.2);
            let b = ic.sy(20.2);
            if let Some(frame) = rounded_rect_path(l, t, r, b, ic.r(2.4)) {
                ic.stroke(&frame, color);
            }
            let inner_l = ic.x(6.35);
            let inner_t = ic.y(6.35);
            let inner_span = ic.x(17.65) - inner_l;
            let cell = inner_span / 4.0;
            let tile_col = with_alpha(color, 224);
            let tile_rad = ic.r(0.42);
            for row in 0..4 {
                for col in 0..4 {
                    if (row + col) % 2 == 0 {
                        let x0 = inner_l + col as f32 * cell;
                        let y0 = inner_t + row as f32 * cell;
                        if let Some(sq) =
                            rounded_rect_path(x0, y0, x0 + cell, y0 + cell, tile_rad)
                        {
                            ic.fill(&sq, tile_col);
                        }
                    }
                }
            }
        }
        ToolbarAction::Tool(ToolKind::Text) => {
            // 圆角方框 + 衬线排版大写 `T`（顶栏短衬线垂耳 + 底部基座衬线）
            let l = ic.sx(3.8);
            let t = ic.sy(3.8);
            let r = ic.sx(20.2);
            let b = ic.sy(20.2);
            if let Some(frame) = rounded_rect_path(l, t, r, b, ic.r(2.4)) {
                if selected {
                    ic.fill(&frame, wash);
                }
                ic.stroke(&frame, color);
            }
            let mut pb = PathBuilder::new();
            let top_y = ic.sy(7.75);
            let tick_y = ic.y(9.35);
            let bot_y = ic.sy(16.45);
            let mid_x = ic.sx(12.0);
            pb.move_to(ic.sx(7.85), tick_y);
            pb.line_to(ic.sx(7.85), top_y);
            pb.line_to(ic.sx(16.15), top_y);
            pb.line_to(ic.sx(16.15), tick_y);
            pb.move_to(mid_x, top_y);
            pb.line_to(mid_x, bot_y);
            pb.move_to(ic.x(10.15), bot_y);
            pb.line_to(ic.x(13.85), bot_y);
            if let Some(p) = pb.finish() {
                ic.stroke_with(&p, color, 0.94);
            }
        }
        ToolbarAction::Translate => {
            // 双叠卡翻译图标：后置右上 `A` 字卡 + 离屏镂空遮挡 + 前置左下 `文` 字卡（100% 纯矢量无杂点）
            let back_l = ic.sx(9.5);
            let back_t = ic.sy(3.0);
            let back_r = ic.sx(21.0);
            let back_b = ic.sy(14.5);
            if let Some(back_card) = rounded_rect_path(back_l, back_t, back_r, back_b, ic.r(2.2)) {
                ic.stroke_with(&back_card, color, 0.90);
            }
            // 后卡矢量 `A`
            let mut a_pb = PathBuilder::new();
            a_pb.move_to(ic.x(13.35), ic.y(11.45));
            a_pb.line_to(ic.x(15.55), ic.y(5.75));
            a_pb.line_to(ic.x(17.75), ic.y(11.45));
            a_pb.move_to(ic.x(14.05), ic.sy(9.80));
            a_pb.line_to(ic.x(17.05), ic.sy(9.80));
            if let Some(ap) = a_pb.finish() {
                ic.stroke_with(&ap, color, 0.82);
            }

            // 镂空前卡外扩保护圈，使后卡边框在前卡边缘干净断开
            let halo = ic.r(1.20);
            let front_l = ic.sx(3.0);
            let front_t = ic.sy(9.5);
            let front_r = ic.sx(14.5);
            let front_b = ic.sy(21.0);
            if let Some(ko) = rounded_rect_path(
                front_l - halo,
                front_t - halo,
                front_r + halo,
                front_b + halo,
                ic.r(2.8),
            ) {
                ic.punch_out(&ko);
            }

            // 前置左下 `文` 字卡
            if let Some(front_card) =
                rounded_rect_path(front_l, front_t, front_r, front_b, ic.r(2.2))
            {
                if selected {
                    ic.fill(&front_card, wash);
                }
                ic.stroke_with(&front_card, color, 0.92);
            }
            if let Some(wen) = build_vector_wen_path(&ic, 8.75, 15.35, 3.20) {
                ic.stroke_with(&wen, color, 0.80);
            }
        }
        ToolbarAction::Ocr => {
            // 四角圆弧扫描取景框 + 中央悬空纯矢量 `文`
            let l = ic.sx(3.6);
            let t = ic.sy(3.6);
            let r = ic.sx(20.4);
            let b = ic.sy(20.4);
            let arm = ic.r(4.3);
            let rad = ic.r(2.1);
            let k = KAPPA_90 * rad;

            let mut pb = PathBuilder::new();
            // 左上角
            pb.move_to(l, t + arm);
            pb.line_to(l, t + rad);
            pb.cubic_to(l, t + rad - k, l + rad - k, t, l + rad, t);
            pb.line_to(l + arm, t);
            // 右上角
            pb.move_to(r - arm, t);
            pb.line_to(r - rad, t);
            pb.cubic_to(r - rad + k, t, r, t + rad - k, r, t + rad);
            pb.line_to(r, t + arm);
            // 右下角
            pb.move_to(r, b - arm);
            pb.line_to(r, b - rad);
            pb.cubic_to(r, b - rad + k, r - rad + k, b, r - rad, b);
            pb.line_to(r - arm, b);
            // 左下角
            pb.move_to(l + arm, b);
            pb.line_to(l + rad, b);
            pb.cubic_to(l + rad - k, b, l, b - rad + k, l, b - rad);
            pb.line_to(l, b - arm);

            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
            if let Some(wen) = build_vector_wen_path(&ic, 12.0, 12.1, 4.45) {
                ic.stroke_with(&wen, color, 0.88);
            }
        }
        ToolbarAction::LongCapture => {
            // 上下圆角封顶 + 左右清晰分段虚线导轨 + 中央双向垂直箭头（1x 下留白断口依然分明）
            let l = ic.sx(4.9);
            let r = ic.sx(19.1);
            let t = ic.sy(3.6);
            let b = ic.sy(20.4);
            let rad = ic.r(2.1);
            let k = KAPPA_90 * rad;

            let mut frame = PathBuilder::new();
            // 顶部圆角帽
            frame.move_to(l, ic.y(6.7));
            frame.line_to(l, t + rad);
            frame.cubic_to(l, t + rad - k, l + rad - k, t, l + rad, t);
            frame.line_to(r - rad, t);
            frame.cubic_to(r - rad + k, t, r, t + rad - k, r, t + rad);
            frame.line_to(r, ic.y(6.7));
            // 底部圆角帽
            frame.move_to(l, ic.y(17.3));
            frame.line_to(l, b - rad);
            frame.cubic_to(l, b - rad + k, l + rad - k, b, l + rad, b);
            frame.line_to(r - rad, b);
            frame.cubic_to(r - rad + k, b, r, b - rad + k, r, b - rad);
            frame.line_to(r, ic.y(17.3));
            // 中段左右延伸导轨（上下各留 3.9 单位清晰断口，消除圆头粘连）
            frame.move_to(l, ic.y(10.6));
            frame.line_to(l, ic.y(13.4));
            frame.move_to(r, ic.y(10.6));
            frame.line_to(r, ic.y(13.4));
            if let Some(fp) = frame.finish() {
                ic.stroke_with(&fp, color, 0.94);
            }

            let mid_x = ic.sx(12.0);
            let mut arr = PathBuilder::new();
            arr.move_to(mid_x, ic.y(7.3));
            arr.line_to(mid_x, ic.y(16.7));
            arr.move_to(ic.x(9.5), ic.y(9.8));
            arr.line_to(mid_x, ic.y(7.3));
            arr.line_to(ic.x(14.5), ic.y(9.8));
            arr.move_to(ic.x(9.5), ic.y(14.2));
            arr.line_to(mid_x, ic.y(16.7));
            arr.line_to(ic.x(14.5), ic.y(14.2));
            if let Some(ap) = arr.finish() {
                ic.stroke_with(&ap, color, 0.92);
            }
        }
        ToolbarAction::Undo => {
            paint_uturn_arrow(&mut ic, color, false);
        }
        ToolbarAction::Redo => {
            paint_uturn_arrow(&mut ic, color, true);
        }
        ToolbarAction::Save => {
            // 圆角 U 型托盘 + 悬空清晰下箭头
            let l = ic.sx(4.4);
            let r = ic.sx(19.6);
            let b = ic.sy(19.5);
            let top_tray = ic.y(14.8);
            let rad = ic.r(2.0);
            let k = KAPPA_90 * rad;

            let mut pb = PathBuilder::new();
            pb.move_to(l, top_tray);
            pb.line_to(l, b - rad);
            pb.cubic_to(l, b - rad + k, l + rad - k, b, l + rad, b);
            pb.line_to(r - rad, b);
            pb.cubic_to(r - rad + k, b, r, b - rad + k, r, b - rad);
            pb.line_to(r, top_tray);

            let mid_x = ic.sx(12.0);
            pb.move_to(mid_x, ic.y(4.2));
            pb.line_to(mid_x, ic.y(14.3));
            pb.move_to(ic.x(8.2), ic.y(10.6));
            pb.line_to(mid_x, ic.y(14.4));
            pb.line_to(ic.x(15.8), ic.y(10.6));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Pin => {
            // 标准图钉：外挑圆润顶帽 + 收腰颈部 + S 曲线钟形裙边 + 利落钢针
            let cap_y = ic.sy(4.5);
            let skirt_y = ic.sy(14.3);
            let mid_x = ic.sx(12.0);

            let mut body = PathBuilder::new();
            body.move_to(ic.sx(9.4), cap_y);
            body.line_to(ic.sx(14.6), cap_y);
            body.line_to(ic.sx(14.6), ic.y(9.6));
            body.cubic_to(
                ic.x(14.6),
                ic.y(11.3),
                ic.x(17.6),
                ic.y(11.9),
                ic.x(17.6),
                skirt_y,
            );
            body.line_to(ic.x(6.4), skirt_y);
            body.cubic_to(
                ic.x(6.4),
                ic.y(11.9),
                ic.x(9.4),
                ic.y(11.3),
                ic.sx(9.4),
                ic.y(9.6),
            );
            body.close();
            if let Some(bp) = body.finish() {
                ic.fill(&bp, wash);
                ic.stroke_with(&bp, color, 0.95);
            }

            let mut pins = PathBuilder::new();
            // 顶帽外挑檐
            pins.move_to(ic.x(7.7), cap_y);
            pins.line_to(ic.x(16.3), cap_y);
            // 底部图钉针尖
            pins.move_to(mid_x, skirt_y);
            pins.line_to(mid_x, ic.y(20.0));
            if let Some(pp) = pins.finish() {
                ic.stroke(&pp, color);
            }
        }
        ToolbarAction::ShareMenu => {
            // 双轮廓空心流线转发箭头（对齐微信/ZTools 分享造型）
            if let Some(p) = build_contoured_share_arrow(&ic) {
                ic.fill(&p, wash);
                ic.stroke_with(&p, color, 0.95);
            }
        }
        ToolbarAction::Cancel => {
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(6.8), ic.y(6.8));
            pb.line_to(ic.x(17.2), ic.y(17.2));
            pb.move_to(ic.x(17.2), ic.y(6.8));
            pb.line_to(ic.x(6.8), ic.y(17.2));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
        ToolbarAction::Confirm => {
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(5.0), ic.y(12.4));
            pb.line_to(ic.x(9.7), ic.y(17.1));
            pb.line_to(ic.x(19.0), ic.y(7.4));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
    }

    ic.composite_into(patch, center);
}

/// 精确半圆弧 U 型撤销 / 重做箭头（`mirror = false` 为撤销，`true` 为重做）。
fn paint_uturn_arrow(ic: &mut IconCanvas, color: [u8; 4], mirror: bool) {
    let mx = |vx: f32| if mirror { 24.0 - vx } else { vx };
    let top_y = ic.sy(9.6);
    let arc_cy = (top_y + ic.sy(18.0)) * 0.5;
    let arc_r = (ic.sy(18.0) - top_y) * 0.5;

    let mut pb = PathBuilder::new();
    // 箭头折翼
    pb.move_to(ic.x(mx(8.8)), ic.y(5.5));
    pb.line_to(ic.x(mx(4.6)), top_y);
    pb.line_to(ic.x(mx(8.8)), ic.y(13.7));

    // 顶横杆 + 180° 正半圆回弯 + 底部收尾段
    pb.move_to(ic.x(mx(5.0)), top_y);
    let arc_cx = ic.x(mx(14.5));
    pb.line_to(arc_cx, top_y);
    let sweep = if mirror { -PI } else { PI };
    push_arc_segments(&mut pb, arc_cx, arc_cy, arc_r, -0.5 * PI, sweep, false);
    pb.line_to(ic.x(mx(9.6)), arc_cy + arc_r);

    if let Some(p) = pb.finish() {
        ic.stroke(&p, color);
    }
}

fn build_contoured_share_arrow(ic: &IconCanvas) -> Option<Path> {
    let neck_x = ic.sx(13.5);
    let mut pb = PathBuilder::new();
    pb.move_to(neck_x, ic.y(8.8));
    pb.line_to(neck_x, ic.y(5.0));
    pb.line_to(ic.x(20.4), ic.y(11.6));
    pb.line_to(neck_x, ic.y(18.2));
    pb.line_to(neck_x, ic.y(14.3));
    pb.cubic_to(
        ic.x(9.2),
        ic.y(14.3),
        ic.x(6.1),
        ic.y(15.8),
        ic.x(3.8),
        ic.y(18.8),
    );
    pb.cubic_to(
        ic.x(4.6),
        ic.y(12.8),
        ic.x(7.9),
        ic.y(9.1),
        neck_x,
        ic.y(8.8),
    );
    pb.close();
    pb.finish()
}

/// 绘制二级属性条中的 6 枚精雕贴纸预设小图标（步骤圆标 `①`、对勾、叉号、感叹、小兜猫爪、微笑）。
pub fn paint_sticker_preset_mini_icon(
    patch: &mut RgbaImage,
    preset: StickerPreset,
    center: (f32, f32),
    size_px: f32,
    color: [u8; 4],
    dpi_scale: f32,
) {
    let Some((mut ic, _)) = IconCanvas::new(size_px, dpi_scale, 1.85) else {
        return;
    };
    let wash = with_alpha(color, 24);

    match preset {
        StickerPreset::StepNumber => {
            if let Some(ring) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.4)) {
                ic.fill(&ring, wash);
                ic.stroke_with(&ring, color, 0.92);
            }
            // 居中矢量数字 `1`（带斜挑鼻与底座横衬）
            let mid_x = ic.sx(12.2);
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(10.1), ic.y(9.4));
            pb.line_to(mid_x, ic.y(7.7));
            pb.line_to(mid_x, ic.sy(16.3));
            pb.move_to(ic.x(10.0), ic.sy(16.3));
            pb.line_to(ic.x(14.4), ic.sy(16.3));
            if let Some(p) = pb.finish() {
                ic.stroke_with(&p, color, 0.95);
            }
        }
        StickerPreset::Check => {
            if let Some(ring) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.4)) {
                ic.fill(&ring, wash);
                ic.stroke_with(&ring, color, 0.90);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(8.2), ic.y(12.3));
            pb.line_to(ic.x(10.9), ic.y(15.0));
            pb.line_to(ic.x(16.0), ic.y(9.5));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
        StickerPreset::Cross => {
            if let Some(ring) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.4)) {
                ic.fill(&ring, wash);
                ic.stroke_with(&ring, color, 0.90);
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(9.2), ic.y(9.2));
            pb.line_to(ic.x(14.8), ic.y(14.8));
            pb.move_to(ic.x(14.8), ic.y(9.2));
            pb.line_to(ic.x(9.2), ic.y(14.8));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
        }
        StickerPreset::Warn => {
            if let Some(ring) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.4)) {
                ic.fill(&ring, wash);
                ic.stroke_with(&ring, color, 0.90);
            }
            let mid_x = ic.sx(12.0);
            let mut pb = PathBuilder::new();
            pb.move_to(mid_x, ic.y(7.7));
            pb.line_to(mid_x, ic.y(13.0));
            if let Some(p) = pb.finish() {
                ic.stroke(&p, color);
            }
            if let Some(dot) = circle_path(mid_x, ic.y(16.1), ic.r(1.15).max(1.0)) {
                ic.fill(&dot, color);
            }
        }
        StickerPreset::Paw => {
            // 小兜特色猫爪肉垫（饱满心形三瓣主掌垫 + 4 颗圆润扇形肉豆）
            let mut pad = PathBuilder::new();
            pad.move_to(ic.x(12.0), ic.y(11.3));
            pad.cubic_to(ic.x(14.6), ic.y(11.3), ic.x(17.0), ic.y(13.5), ic.x(16.8), ic.y(16.1));
            pad.cubic_to(ic.x(16.6), ic.y(18.1), ic.x(14.5), ic.y(18.7), ic.x(12.0), ic.y(18.2));
            pad.cubic_to(ic.x(9.5), ic.y(18.7), ic.x(7.4), ic.y(18.1), ic.x(7.2), ic.y(16.1));
            pad.cubic_to(ic.x(7.0), ic.y(13.5), ic.x(9.4), ic.y(11.3), ic.x(12.0), ic.y(11.3));
            pad.close();
            if let Some(p) = pad.finish() {
                ic.fill(&p, color);
            }
            for (tx, ty, tr) in [
                (5.8f32, 10.2f32, 1.72f32),
                (9.6, 7.0, 1.82),
                (14.4, 7.0, 1.82),
                (18.2, 10.2, 1.72),
            ] {
                if let Some(bean) = circle_path(ic.x(tx), ic.y(ty), ic.r(tr)) {
                    ic.fill(&bean, color);
                }
            }
        }
        StickerPreset::Smile => {
            if let Some(face) = circle_path(ic.x(12.0), ic.y(12.0), ic.r(8.4)) {
                ic.fill(&face, wash);
                ic.stroke_with(&face, color, 0.90);
            }
            let er = ic.r(1.15).max(0.95);
            for vx in [9.1f32, 14.9f32] {
                if let Some(eye) = circle_path(ic.x(vx), ic.y(9.8), er) {
                    ic.fill(&eye, color);
                }
            }
            let mut pb = PathBuilder::new();
            pb.move_to(ic.x(8.5), ic.y(13.7));
            pb.cubic_to(
                ic.x(9.6),
                ic.y(16.3),
                ic.x(14.4),
                ic.y(16.3),
                ic.x(15.5),
                ic.y(13.7),
            );
            if let Some(p) = pb.finish() {
                ic.stroke_with(&p, color, 0.92);
            }
        }
    }

    ic.composite_into(patch, center);
}

/// 绘制分享快捷菜单的前置引导小图标（系统分享箭头 vs 毛线球文件架文件夹）。
pub fn paint_share_menu_row_icon(
    patch: &mut RgbaImage,
    kind: SmartPopupHit,
    center: (f32, f32),
    size_px: f32,
    color: [u8; 4],
    dpi_scale: f32,
) {
    let Some((mut ic, _)) = IconCanvas::new(size_px, dpi_scale, 1.85) else {
        return;
    };
    let wash = with_alpha(color, 26);

    match kind {
        SmartPopupHit::ShareNative => {
            if let Some(p) = build_contoured_share_arrow(&ic) {
                ic.fill(&p, wash);
                ic.stroke(&p, color);
            }
        }
        SmartPopupHit::ShareToYarnShelf => {
            // 经典左上折耳文件夹（与百宝袋「毛线球文件架」标签图标一脉相承）
            let mut pb = PathBuilder::new();
            pb.move_to(ic.sx(3.6), ic.sy(7.2));
            pb.line_to(ic.sx(3.6), ic.sy(18.2));
            pb.line_to(ic.sx(20.4), ic.sy(18.2));
            pb.line_to(ic.sx(20.4), ic.sy(8.4));
            pb.line_to(ic.x(12.2), ic.sy(8.4));
            pb.line_to(ic.x(10.0), ic.sy(5.8));
            pb.line_to(ic.sx(4.8), ic.sy(5.8));
            pb.close();
            if let Some(p) = pb.finish() {
                ic.fill(&p, wash);
                ic.stroke_with(&p, color, 0.95);
            }
            let mut crease = PathBuilder::new();
            crease.move_to(ic.sx(3.8), ic.sy(11.0));
            crease.line_to(ic.sx(20.2), ic.sy(11.0));
            if let Some(cp) = crease.finish() {
                ic.stroke_with(&cp, with_alpha(color, 185), 0.82);
            }
        }
        _ => {}
    }

    ic.composite_into(patch, center);
}
