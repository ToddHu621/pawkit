//! 敲木鱼互动舞台上的精雕矢量禅意暖檀木鱼与联动敲击木鱼槌绘制。

use super::super::*;
use std::f32::consts::TAU;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_muyu_stage_artwork(
    painter: &egui::Painter,
    fc: Pos2,
    scale_x: f32,
    scale_y: f32,
    mallet_strike_t: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let rx = 33.5 * s * scale_x;
    let ry = 24.0 * s * scale_y;

    // 1. 底部柔和接触投影椭圆
    let mut shadow_pts = Vec::with_capacity(20);
    let sh_c = Pos2::new(fc.x, fc.y + 22.8 * s);
    for i in 0..20 {
        let a = (i as f32 / 20.0) * TAU;
        shadow_pts.push(Pos2::new(
            sh_c.x + a.cos() * rx * 0.86,
            sh_c.y + a.sin() * 4.6 * s,
        ));
    }
    painter.add(egui::Shape::convex_polygon(
        shadow_pts,
        Color32::from_black_alpha(if skin.is_dark { 64 } else { 24 }),
        Stroke::NONE,
    ));

    // 2. 檀木鱼身轮廓（外层深胡桃木底 + 内层暖檀木亮面）
    let mut outer_pts = Vec::with_capacity(32);
    let mut inner_pts = Vec::with_capacity(32);
    for i in 0..32 {
        let a = (i as f32 / 32.0) * TAU;
        let ca = a.cos();
        let sa = a.sin();
        let top_taper = 1.0 - 0.06 * (-sa).max(0.0);
        let bot_flat = if sa > 0.0 { 0.90_f32 } else { 1.0_f32 };
        let ox = ca * rx * top_taper;
        let oy = sa * ry * bot_flat;
        outer_pts.push(Pos2::new(fc.x + ox, fc.y + oy));
        inner_pts.push(Pos2::new(
            fc.x + ox * 0.86 - 1.3 * s,
            fc.y + oy * 0.82 - 2.0 * s,
        ));
    }
    let wood_base = if skin.is_dark {
        Color32::from_rgb(0xB8, 0x72, 0x36)
    } else {
        Color32::from_rgb(0xC7, 0x7E, 0x3E)
    };
    let wood_rim = Color32::from_rgb(0x6E, 0x3D, 0x16);
    let wood_hi = Color32::from_rgba_unmultiplied(
        0xF5,
        0xC6,
        0x86,
        if skin.is_dark { 74 } else { 94 },
    );

    painter.add(egui::Shape::convex_polygon(
        outer_pts,
        wood_base,
        Stroke::new(1.55 * s, wood_rim),
    ));
    painter.add(egui::Shape::convex_polygon(inner_pts, wood_hi, Stroke::NONE));

    // 3. 漆面左上温润高光弧 + 鱼尾禅意刻纹
    let mut sheen = Vec::with_capacity(8);
    for i in 0..8 {
        let t = i as f32 / 7.0;
        let a = -2.42 + 1.22 * t;
        sheen.push(Pos2::new(
            fc.x + a.cos() * rx * 0.72,
            fc.y + a.sin() * ry * 0.70,
        ));
    }
    painter.add(egui::Shape::line(
        sheen,
        Stroke::new(2.3 * s, Color32::from_rgba_unmultiplied(255, 248, 228, 160)),
    ));

    let mut carve = Vec::with_capacity(7);
    for i in 0..7 {
        let t = i as f32 / 6.0;
        let a = 2.30 + 1.45 * t;
        carve.push(Pos2::new(
            fc.x - 4.4 * s + a.cos() * rx * 0.48,
            fc.y + 1.1 * s + a.sin() * ry * 0.44,
        ));
    }
    painter.add(egui::Shape::line(
        carve,
        Stroke::new(
            1.35 * s,
            Color32::from_rgba_unmultiplied(0x5A, 0x2F, 0x10, 120),
        ),
    ));

    // 4. 右侧弧形中空音槽与圆润共鸣音孔
    let cavity = Color32::from_rgb(0x3D, 0x1F, 0x0B);
    let slot_pts = vec![
        Pos2::new(fc.x + rx * 0.94, fc.y + 1.3 * s * scale_y),
        Pos2::new(fc.x + rx * 0.56, fc.y + 4.0 * s * scale_y),
        Pos2::new(fc.x + rx * 0.14, fc.y + 3.1 * s * scale_y),
    ];
    painter.add(egui::Shape::line(
        slot_pts,
        Stroke::new(4.5 * s * scale_y, cavity),
    ));
    let hole_c = Pos2::new(fc.x + rx * 0.11, fc.y + 2.9 * s * scale_y);
    painter.circle_filled(hole_c, 5.6 * s * scale_y, cavity);
    painter.circle_stroke(
        hole_c,
        5.9 * s * scale_y,
        Stroke::new(1.05 * s, Color32::from_rgba_unmultiplied(0xE8, 0xB4, 0x74, 155)),
    );

    // 5. 右上联动敲击木鱼槌（绕右端握柄旋转轻敲鱼顶）
    let p_end = Pos2::new(fc.x + 51.0 * s, fc.y - 28.5 * s);
    let arm_len = 41.5 * s;
    let angle = egui::lerp(3.16_f32..=2.93_f32, mallet_strike_t.clamp(0.0, 1.0));
    let tip = Pos2::new(
        p_end.x + arm_len * angle.cos(),
        p_end.y + arm_len * angle.sin(),
    );
    let handle_col = Color32::from_rgb(0xD8, 0x9C, 0x60);
    let head_fill = Color32::from_rgb(0xFD, 0xE6, 0xB8);
    painter.line_segment([p_end, tip], Stroke::new(3.6 * s, wood_rim));
    painter.line_segment([p_end, tip], Stroke::new(2.3 * s, handle_col));
    painter.circle_filled(p_end, 2.3 * s, handle_col);
    painter.circle_filled(tip, 5.7 * s, head_fill);
    painter.circle_stroke(tip, 5.7 * s, Stroke::new(1.2 * s, wood_rim));
    painter.circle_filled(
        Pos2::new(tip.x - 1.6 * s, tip.y - 1.6 * s),
        1.8 * s,
        Color32::from_rgba_unmultiplied(255, 255, 255, 200),
    );
}
