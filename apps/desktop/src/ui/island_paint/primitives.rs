use super::domain_colors::is_custom_palette;
use super::{fade_alpha, lerp_rgba, rgb};
use crate::ui::theme::{
    active_desktop_skin, ensure_contrast_over, mix_rgb, paint_crisp_galley, tfont,
    DesktopSkinPalette, Surface, TypeRole,
};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// ==================== 2. 双色调标题排版助手 ====================

/// 绘制灵动岛标志性双色调粗体页标题（如 `健康` 白 + `提醒` 蓝/绿），物理像素对齐并返回总包围盒。
#[allow(clippy::too_many_arguments)]
pub fn paint_dual_tone_title(
    painter: &egui::Painter,
    pos: Pos2,
    prefix: &str,
    highlight: &str,
    size: f32,
    s: f32,
    primary_ink: Color32,
    accent_ink: Color32,
) -> Rect {
    let role = if size >= 17.5 {
        TypeRole::Title1
    } else {
        TypeRole::Title2
    };
    let font = tfont(Surface::Panel, role, s);
    let mut cursor_x = pos.x;
    let mut max_h = font.size.max(1.0);

    if !prefix.is_empty() {
        let g1 = painter.layout_no_wrap(prefix.to_owned(), font.clone(), primary_ink);
        let sz = g1.size();
        max_h = max_h.max(sz.y);
        paint_crisp_galley(painter, Pos2::new(cursor_x, pos.y), g1, primary_ink);
        cursor_x += sz.x;
        if !highlight.is_empty() {
            cursor_x += 1.2 * s;
        }
    }

    if !highlight.is_empty() {
        let g2 = painter.layout_no_wrap(highlight.to_owned(), font, accent_ink);
        let sz = g2.size();
        max_h = max_h.max(sz.y);
        paint_crisp_galley(painter, Pos2::new(cursor_x, pos.y), g2, accent_ink);
        cursor_x += sz.x;
    }

    Rect::from_min_size(pos, Vec2::new((cursor_x - pos.x).max(0.0), max_h))
}

// ==================== 3. 灵动岛几何矢量图元库 ====================

pub(super) fn stroke_arc(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    a0: f32,
    a1: f32,
    stroke_w: f32,
    color: Color32,
) {
    if r <= 0.1 || (a1 - a0).abs() <= 1e-4 {
        return;
    }
    let steps = (((a1 - a0).abs() / TAU) * 128.0).ceil().max(24.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
}

fn stroke_full_circle(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    stroke_w: f32,
    color: Color32,
) {
    if r <= 0.1 {
        return;
    }
    const STEPS: usize = 64;
    let pts: Vec<Pos2> = (0..STEPS)
        .map(|i| {
            let a = TAU * (i as f32 / STEPS as f32);
            Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::closed_line(pts, Stroke::new(stroke_w, color)));
}

pub(super) fn paint_radial_glow(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    if radius <= 0.5 || color.a() == 0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    let n = 64usize;
    let mid_col = fade_alpha(color, 0.45);
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let dir = Vec2::angled(a);
        mesh.colored_vertex(center + dir * (radius * 0.45), mid_col);
        mesh.colored_vertex(center + dir * radius, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let (m0, o0, m1, o1) = (1 + i * 2, 2 + i * 2, 3 + i * 2, 4 + i * 2);
        mesh.add_triangle(0, m0, m1);
        mesh.add_triangle(m0, o0, o1);
        mesh.add_triangle(m0, o1, m1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 两侧圆形翻页箭头按钮（`dir = -1.0` 左，`1.0` 右，纯三点折线无字体依赖）。
#[allow(clippy::too_many_arguments)]
pub fn paint_chevron_btn(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    dir: f32,
    hover_t: f32,
    press_t: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let ht = hover_t.clamp(0.0, 1.0);
    let pt = press_t.clamp(0.0, 1.0);
    let k = if skin.is_liquid_glass {
        1.0 + 0.05 * ht - 0.10 * pt
    } else {
        1.0 - 0.08 * pt
    };
    let r = (radius * k).max(2.0);
    let fg = if skin.is_dark && !is_custom_palette(skin) {
        Color32::WHITE
    } else {
        skin.text_primary
    };
    if skin.is_liquid_glass {
        let orb_rect = Rect::from_center_size(center, Vec2::splat(r * 2.0));
        crate::ui::theme::paint_ios26_glass_droplet(
            painter,
            orb_rect,
            r,
            ht,
            pt,
            false,
            0.94,
            s,
        );
    } else {
        let bg = if skin.is_dark && !is_custom_palette(skin) {
            mix_rgb(rgb(48, 48, 51), rgb(78, 78, 82), ht)
        } else {
            mix_rgb(skin.neutral_chip, skin.neutral_chip_hover, ht)
        };
        painter.circle_filled(center, r, bg);
    }

    let unit = (radius / 9.0).max(0.6 * s) * k;
    let d = if dir >= 0.0 { 1.0 } else { -1.0 };
    let cx = center.x + d * (0.8 * ht + 0.6) * unit;
    let arm = 2.7 * unit;
    let pts = vec![
        Pos2::new(cx - d * arm * 0.75, center.y - arm),
        Pos2::new(cx + d * arm * 0.45, center.y),
        Pos2::new(cx - d * arm * 0.75, center.y + arm),
    ];
    painter.add(egui::Shape::line(
        pts,
        Stroke::new((1.6 * unit).max(1.2), fg),
    ));
}

/// 常驻灵动岛右侧 5 根律动音柱（`1.9pt` 宽，`3.5..11.5pt` 动态包络）。
pub fn paint_playback_bars(
    painter: &egui::Painter,
    center: Pos2,
    time: f32,
    playing: bool,
    color: Color32,
    s: f32,
) {
    let bw = 1.9 * s;
    let cr = 0.95 * s;
    for i in 0..5 {
        let phase = if playing {
            time * (5.0 + i as f32 * 0.7)
        } else {
            0.0
        } + i as f32 * 1.6;
        let h = (if playing {
            3.5 + (phase.sin() * 0.5 + 0.5) * 8.0
        } else {
            3.5
        }) * s;
        let x = center.x + (-7.8 + i as f32 * 3.9) * s;
        let rect = Rect::from_min_size(Pos2::new(x, center.y - h * 0.5), Vec2::new(bw, h));
        painter.rect_filled(rect, cr, color);
    }
}

/// 无底圈实心播放 ↔ 暂停无缝形变图元（`pause_t = 0.0` 为单块无接缝实心三角，`1.0` 为双竖条）。
pub fn paint_play_pause_morph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    pause_t: f32,
    color: Color32,
) {
    let t = pause_t.clamp(0.0, 1.0);
    let (w, h) = (size * 0.86, size);
    let bw = w * 0.34;
    let dx = w * 0.08 * (1.0 - t);
    if t <= 0.001 {
        let tri = vec![
            Pos2::new(center.x - w * 0.5 + dx, center.y - h * 0.5),
            Pos2::new(center.x + w * 0.5 + dx, center.y),
            Pos2::new(center.x - w * 0.5 + dx, center.y + h * 0.5),
        ];
        painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
        return;
    }
    let l = |a: (f32, f32), b: (f32, f32)| -> Pos2 {
        Pos2::new(
            center.x + a.0 + (b.0 - a.0) * t,
            center.y + a.1 + (b.1 - a.1) * t,
        )
    };
    let left = vec![
        l((-w * 0.5 + dx, -h * 0.5), (-w * 0.5, -h * 0.5)),
        l((dx, -h * 0.25), (-w * 0.5 + bw, -h * 0.5)),
        l((dx, h * 0.25), (-w * 0.5 + bw, h * 0.5)),
        l((-w * 0.5 + dx, h * 0.5), (-w * 0.5, h * 0.5)),
    ];
    let right = vec![
        l((dx, -h * 0.25), (w * 0.5 - bw, -h * 0.5)),
        l((w * 0.5 + dx, -0.01), (w * 0.5, -h * 0.5)),
        l((w * 0.5 + dx, 0.01), (w * 0.5, h * 0.5)),
        l((dx, h * 0.25), (w * 0.5 - bw, h * 0.5)),
    ];
    painter.add(egui::Shape::convex_polygon(left, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(right, color, Stroke::NONE));
}

/// 双实心三角上一曲/下一曲图标（`dir = -1.0` 上一曲，`1.0` 下一曲）。
pub fn paint_skip_triangles(
    painter: &egui::Painter,
    center: Pos2,
    dir: f32,
    size: f32,
    color: Color32,
) {
    let u = size / 12.0;
    let d = if dir >= 0.0 { 1.0 } else { -1.0 };
    for side in [-1.0_f32, 1.0] {
        let x = center.x + side * 4.3 * u;
        let tri = vec![
            Pos2::new(x - d * 4.6 * u, center.y - 6.0 * u),
            Pos2::new(x + d * 4.6 * u, center.y),
            Pos2::new(x - d * 4.6 * u, center.y + 6.0 * u),
        ];
        painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
    }
}

/// 扬声器 + 双声波弧 / 静音叉号。
pub fn paint_speaker_icon(
    painter: &egui::Painter,
    center: Pos2,
    muted: bool,
    color: Color32,
    s: f32,
) {
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 7.0 * s, center.y - 2.8 * s),
            Vec2::new(4.0 * s, 5.6 * s),
        ),
        0.8 * s,
        color,
    );
    let cone = vec![
        Pos2::new(center.x - 4.0 * s, center.y - 2.8 * s),
        Pos2::new(center.x + 0.5 * s, center.y - 6.0 * s),
        Pos2::new(center.x + 0.5 * s, center.y + 6.0 * s),
        Pos2::new(center.x - 4.0 * s, center.y + 2.8 * s),
    ];
    painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));
    let sw = (1.4 * s).max(1.0);
    if muted {
        let st = Stroke::new(sw, color);
        painter.line_segment(
            [
                Pos2::new(center.x + 4.0 * s, center.y - 2.7 * s),
                Pos2::new(center.x + 9.0 * s, center.y + 2.7 * s),
            ],
            st,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + 4.0 * s, center.y + 2.7 * s),
                Pos2::new(center.x + 9.0 * s, center.y - 2.7 * s),
            ],
            st,
        );
    } else {
        let origin = Pos2::new(center.x - 0.8 * s, center.y);
        stroke_arc(painter, origin, 5.4 * s, -0.7, 0.7, sw, color);
        stroke_arc(painter, origin, 8.5 * s, -0.7, 0.7, sw, fade_alpha(color, 0.6));
    }
}

/// 双八分音符（空专辑封面占位图元）。
pub fn paint_music_note_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let s = size;
    painter.circle_filled(
        Pos2::new(center.x - s * 0.24, center.y + s * 0.28),
        s * 0.14,
        color,
    );
    painter.circle_filled(
        Pos2::new(center.x + s * 0.26, center.y + s * 0.18),
        s * 0.14,
        color,
    );
    let stem = Stroke::new((s * 0.065).max(1.3), color);
    painter.line_segment(
        [
            Pos2::new(center.x - s * 0.11, center.y + s * 0.28),
            Pos2::new(center.x - s * 0.11, center.y - s * 0.30),
        ],
        stem,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + s * 0.39, center.y + s * 0.18),
            Pos2::new(center.x + s * 0.39, center.y - s * 0.42),
        ],
        stem,
    );
    let beam = vec![
        Pos2::new(center.x - s * 0.14, center.y - s * 0.30),
        Pos2::new(center.x + s * 0.42, center.y - s * 0.42),
        Pos2::new(center.x + s * 0.42, center.y - s * 0.30),
        Pos2::new(center.x - s * 0.14, center.y - s * 0.18),
    ];
    painter.add(egui::Shape::convex_polygon(beam, color, Stroke::NONE));
}

/// 专注环中心秒表图元（`hand_rad` 为指针顺时针弧度）。
pub fn paint_stopwatch_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    hand_rad: f32,
    color: Color32,
    s: f32,
) {
    let u = (r / 15.5).max(0.4 * s);
    let dial_c = Pos2::new(center.x, center.y + 2.0 * u);
    painter.circle_stroke(dial_c, r, Stroke::new((3.0 * u).max(1.4), color));
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 6.8 * u, center.y - r - 6.0 * u),
            Vec2::new(13.6 * u, 3.6 * u),
        ),
        1.6 * u,
        color,
    );
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 1.8 * u, center.y - r - 3.0 * u),
            Vec2::new(3.6 * u, 4.0 * u),
        ),
        1.0 * u,
        color,
    );
    let lug = (-FRAC_PI_2 + 0.78_f32).sin_cos();
    painter.line_segment(
        [
            Pos2::new(dial_c.x + lug.1 * (r + 2.5 * u), dial_c.y + lug.0 * (r + 2.5 * u)),
            Pos2::new(dial_c.x + lug.1 * (r + 6.0 * u), dial_c.y + lug.0 * (r + 6.0 * u)),
        ],
        Stroke::new((3.4 * u).max(1.5), color),
    );
    let a = -FRAC_PI_2 + hand_rad;
    painter.line_segment(
        [
            dial_c,
            Pos2::new(dial_c.x + a.cos() * r * 0.62, dial_c.y + a.sin() * r * 0.62),
        ],
        Stroke::new((3.0 * u).max(1.4), color),
    );
    painter.circle_filled(dial_c, (2.0 * u).max(1.1), color);
}

/// 休息阶段热茶杯与袅袅热气图元。
pub fn paint_teacup_break(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    time: f32,
    color: Color32,
    s: f32,
) {
    let u = (r / 7.2).max(0.5 * s);
    let cup_rect = Rect::from_min_size(
        Pos2::new(center.x - 5.6 * u, center.y - 1.5 * u),
        Vec2::new(10.0 * u, 7.5 * u),
    );
    painter.rect_filled(cup_rect, 2.7 * u, color);
    let tea_fill = mix_rgb(color, rgb(225, 170, 83), 0.72);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 4.4 * u, center.y - 0.8 * u),
            Vec2::new(7.6 * u, 2.0 * u),
        ),
        1.0 * u,
        tea_fill,
    );
    stroke_arc(
        painter,
        Pos2::new(center.x + 4.8 * u, center.y + 1.1 * u),
        2.7 * u,
        -FRAC_PI_2,
        FRAC_PI_2,
        (1.15 * u).max(1.0),
        color,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - 6.5 * u, center.y + 7.3 * u),
            Pos2::new(center.x + 6.5 * u, center.y + 7.3 * u),
        ],
        Stroke::new((0.95 * u).max(1.0), color),
    );
    let steam_col = fade_alpha(color, 0.65);
    for dx in [-2.8_f32, 1.0] {
        let lift = if time > 0.0 {
            (time * 0.85 + dx).sin() * 0.45 * u
        } else {
            0.0
        };
        let pts = vec![
            Pos2::new(center.x + dx * u, center.y - 3.5 * u),
            Pos2::new(center.x + (dx + 0.7) * u, center.y - 5.2 * u - lift),
            Pos2::new(center.x + dx * u, center.y - 7.5 * u - lift),
        ];
        painter.add(egui::Shape::line(
            pts,
            Stroke::new((0.85 * u).max(1.0), steam_col),
        ));
    }
}

/// 286° 开口重置圆弧 + 切向箭头（`spin_rad` 支持点击旋转一整圈）。
pub fn paint_reset_spin(
    painter: &egui::Painter,
    center: Pos2,
    spin_rad: f32,
    color: Color32,
    s: f32,
) {
    let r = 5.6 * s;
    let a0 = -1.1 + spin_rad;
    let a1 = a0 + 5.0;
    stroke_arc(painter, center, r, a0, a1, (1.8 * s).max(1.2), color);
    let (sn, cs) = a0.sin_cos();
    let tip = Pos2::new(center.x + cs * r, center.y + sn * r);
    let t = Vec2::new(sn, -cs);
    let n = Vec2::new(cs, sn);
    let tri = vec![
        tip + t * (3.4 * s),
        tip + n * (2.8 * s) - t * (0.6 * s),
        tip - n * (2.8 * s) - t * (0.6 * s),
    ];
    painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
}

/// 双轨横向滑块设置图标。
pub fn paint_sliders_icon(painter: &egui::Painter, center: Pos2, color: Color32, s: f32) {
    let st = Stroke::new((1.15 * s).max(1.0), color);
    for (dy, dx) in [(-2.4_f32, -2.0_f32), (2.4, 2.2)] {
        let y = center.y + dy * s;
        painter.line_segment(
            [Pos2::new(center.x - 5.0 * s, y), Pos2::new(center.x + 5.0 * s, y)],
            st,
        );
        painter.circle_filled(Pos2::new(center.x + dx * s, y), (1.9 * s).max(1.2), color);
    }
}

/// 相切连续几何水滴图元（尖顶 + 精确切角圆弧底）。
pub fn paint_droplet_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    if size <= 1.0 {
        return;
    }
    let r = size * 0.34;
    let bulb = Pos2::new(center.x, center.y + size * 0.5 - r);
    let tip = Pos2::new(center.x, center.y - size * 0.5);
    let d = (bulb.y - tip.y).max(r + 1e-3);
    let phi = (r / d).clamp(-1.0, 1.0).acos();
    let n = 36usize;
    let mut pts = Vec::with_capacity(n + 2);
    pts.push(tip);
    for i in 0..=n {
        let b = phi + (TAU - 2.0 * phi) * (i as f32 / n as f32);
        pts.push(Pos2::new(bulb.x + r * b.sin(), bulb.y - r * b.cos()));
    }
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// 人体工学办公转椅实心侧面剪影（靠背、坐垫、扶手、气压杆、底座与双滚轮）。
pub fn paint_chair_icon(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    let k = scale.max(0.15);
    let pt = |dx: f32, dy: f32| Pos2::new(center.x + dx * k, center.y + dy * k);
    let bar = |a: (f32, f32), b: (f32, f32), w: f32| {
        let pa = pt(a.0, a.1);
        let pb = pt(b.0, b.1);
        let sw = (w * k).max(1.0);
        painter.line_segment([pa, pb], Stroke::new(sw, color));
        painter.circle_filled(pa, sw * 0.5, color);
        painter.circle_filled(pb, sw * 0.5, color);
    };
    bar((-9.0, -13.0), (-7.0, 0.5), 5.0);
    bar((-7.0, 2.0), (8.5, 2.0), 4.6);
    bar((-4.0, -4.5), (5.0, -4.5), 2.2);
    bar((3.5, -4.5), (3.5, 0.0), 2.2);
    bar((0.5, 4.0), (0.5, 10.0), 2.6);
    bar((-9.0, 11.0), (10.0, 11.0), 2.4);
    for dx in [-9.0_f32, 10.0] {
        painter.circle_filled(Pos2::new(center.x + dx * k, center.y + 14.0 * k), (2.0 * k).max(1.0), color);
    }
}

/// 置物架双层立体收纳盒 + 下落箭头图元（`drop_offset` 支持拖入悬停弹跳）。
pub fn paint_tray_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    drop_offset: f32,
    color: Color32,
    shade: Color32,
) {
    let u = (size / 30.0).max(0.2);
    let ay = center.y - 13.0 * u + drop_offset * u;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(center.x - 1.8 * u, ay), Vec2::new(3.6 * u, 8.0 * u)),
        1.0 * u,
        color,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 6.0 * u, ay + 6.5 * u),
            Pos2::new(center.x + 6.0 * u, ay + 6.5 * u),
            Pos2::new(center.x, ay + 12.5 * u),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 10.0 * u, center.y + 1.0 * u),
            Pos2::new(center.x + 10.0 * u, center.y + 1.0 * u),
            Pos2::new(center.x + 13.5 * u, center.y + 8.5 * u),
            Pos2::new(center.x - 13.5 * u, center.y + 8.5 * u),
        ],
        shade,
        Stroke::NONE,
    ));
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 14.0 * u, center.y + 8.0 * u),
            Vec2::new(28.0 * u, 8.5 * u),
        ),
        1.8 * u,
        color,
    );
    let notch: Vec<Pos2> = (0..=32)
        .map(|i| {
            let a = PI * (i as f32 / 32.0);
            Pos2::new(
                center.x + 4.6 * u * a.cos(),
                center.y + 8.0 * u + 3.6 * u * a.sin(),
            )
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(notch, shade, Stroke::NONE));
}

/// 渐进式打勾笔迹（`progress` `0.0..=1.0`）。
pub fn paint_check_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    progress: f32,
    stroke_w: f32,
    color: Color32,
) {
    let t = progress.clamp(0.0, 1.0);
    let t1 = (t / 0.4).clamp(0.0, 1.0);
    if t1 <= 0.0 {
        return;
    }
    let a = Pos2::new(center.x - size * 0.45, center.y + size * 0.02);
    let b = Pos2::new(center.x - size * 0.12, center.y + size * 0.34);
    let d = Pos2::new(center.x + size * 0.48, center.y - size * 0.32);
    let t2 = ((t - 0.4) / 0.6).clamp(0.0, 1.0);
    let st = Stroke::new(stroke_w.max(1.0), color);
    if t2 <= 0.0 {
        let p1 = a + (b - a) * t1;
        painter.line_segment([a, p1], st);
    } else {
        let p2 = b + (d - b) * t2;
        painter.add(egui::Shape::line(vec![a, b, p2], st));
    }
}

/// 待办空状态三行勾选清单底板图元。
pub fn paint_checklist_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    ink: Color32,
    plate: Color32,
) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    painter.rect_filled(rect, size * 0.26, plate);
    let sw = (size * 0.05).max(1.4);
    for dy in [-0.24_f32, 0.0, 0.24] {
        let y = center.y + dy * size;
        paint_check_icon(
            painter,
            Pos2::new(center.x - size * 0.17, y),
            size * 0.20,
            1.0,
            sw,
            ink,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + size * 0.04, y),
                Pos2::new(center.x + size * 0.28, y),
            ],
            Stroke::new(sw, ink),
        );
    }
}

/// 剪贴板空状态夹板图元。
pub fn paint_clipboard_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    shade: Color32,
) {
    let u = (size / 22.0).max(0.25);
    let body = Rect::from_min_size(
        Pos2::new(center.x - 9.0 * u, center.y - 9.0 * u),
        Vec2::new(18.0 * u, 22.0 * u),
    );
    painter.rect_filled(body, 3.0 * u, shade);
    painter.rect_stroke(
        body,
        3.0 * u,
        Stroke::new((1.3 * u).max(1.0), color),
        StrokeKind::Middle,
    );
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 4.5 * u, center.y - 11.5 * u),
            Vec2::new(9.0 * u, 5.0 * u),
        ),
        1.6 * u,
        color,
    );
    for (i, w) in [11.0_f32, 8.0, 10.0].into_iter().enumerate() {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(center.x - 5.5 * u, center.y - 1.5 * u + i as f32 * 4.5 * u),
                Vec2::new(w * u, (1.4 * u).max(1.0)),
            ),
            0.7 * u,
            color,
        );
    }
}

/// 实心圆底加号按钮图标（如 `[⊕ 加一个]`）。
pub fn paint_plus_circle(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    fill: Color32,
    ink: Color32,
    s: f32,
) {
    painter.circle_filled(center, r, fill);
    let st = Stroke::new((1.35 * s).max(1.1), ink);
    let arm = r * 0.5;
    painter.line_segment(
        [Pos2::new(center.x - arm, center.y), Pos2::new(center.x + arm, center.y)],
        st,
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - arm), Pos2::new(center.x, center.y + arm)],
        st,
    );
}

/// 斜置铅笔编辑图标（如 `[✎ 改一下]`）。
pub fn paint_pencil_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = size;
    let body = vec![
        Pos2::new(center.x - s * 0.30, center.y + s * 0.14),
        Pos2::new(center.x + s * 0.22, center.y - s * 0.38),
        Pos2::new(center.x + s * 0.40, center.y - s * 0.20),
        Pos2::new(center.x - s * 0.12, center.y + s * 0.32),
    ];
    let tip = vec![
        Pos2::new(center.x - s * 0.40, center.y + s * 0.42),
        Pos2::new(center.x - s * 0.30, center.y + s * 0.14),
        Pos2::new(center.x - s * 0.12, center.y + s * 0.32),
    ];
    painter.add(egui::Shape::convex_polygon(body, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(tip, color, Stroke::NONE));
}

/// 剪贴板置顶图钉图标。
pub fn paint_pin_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let u = (size / 10.0).max(0.25);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 2.4 * u, center.y - 5.0 * u),
            Vec2::new(4.8 * u, 4.2 * u),
        ),
        1.0 * u,
        color,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 4.2 * u, center.y - 1.2 * u),
            Pos2::new(center.x + 4.2 * u, center.y - 1.2 * u),
            Pos2::new(center.x + 2.6 * u, center.y + 1.0 * u),
            Pos2::new(center.x - 2.6 * u, center.y + 1.0 * u),
        ],
        color,
        Stroke::NONE,
    ));
    painter.line_segment(
        [
            Pos2::new(center.x, center.y + 1.0 * u),
            Pos2::new(center.x, center.y + 5.2 * u),
        ],
        Stroke::new((1.1 * u).max(1.0), color),
    );
}

/// 顶栏常驻固定斜置图钉图标（`active = 0.0` 斜置描边，`1.0` 回正实心填充）。
pub fn paint_hold_pin_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    active: f32,
    color: Color32,
) {
    let active = active.clamp(0.0, 1.0);
    let k = (size / 12.0).max(0.4);
    let angle = (1.0 - active) * 0.55;
    let (sin, cos) = angle.sin_cos();
    let pt = |x: f32, y: f32| {
        Pos2::new(
            center.x + (x * cos - y * sin) * k,
            center.y + (x * sin + y * cos) * k,
        )
    };
    let head = [
        pt(-2.7, -5.8),
        pt(2.7, -5.8),
        pt(2.0, -4.5),
        pt(2.0, -0.8),
        pt(3.9, 1.5),
        pt(-3.9, 1.5),
        pt(-2.0, -0.8),
        pt(-2.0, -4.5),
    ];
    if active > 0.01 {
        let fill = color.gamma_multiply(active);
        for quad in [[0, 1, 2, 7], [7, 2, 3, 6], [6, 3, 4, 5]] {
            painter.add(egui::Shape::convex_polygon(
                quad.map(|i| head[i]).to_vec(),
                fill,
                Stroke::NONE,
            ));
        }
    }
    let sw = (1.15 * k).max(0.95);
    let stroke = Stroke::new(sw, color);
    for i in 0..head.len() {
        painter.line_segment([head[i], head[(i + 1) % head.len()]], stroke);
    }
    let needle_start = pt(0.0, 1.5);
    let needle_tip = pt(0.0, 6.0);
    painter.line_segment([needle_start, needle_tip], stroke);
    painter.circle_filled(needle_tip, sw * 0.45, color);
}

/// 干净叉号图元。
pub fn paint_close_x(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    stroke_w: f32,
    color: Color32,
) {
    let st = Stroke::new(stroke_w.max(1.0), color);
    painter.line_segment(
        [Pos2::new(center.x - r, center.y - r), Pos2::new(center.x + r, center.y + r)],
        st,
    );
    painter.line_segment(
        [Pos2::new(center.x - r, center.y + r), Pos2::new(center.x + r, center.y - r)],
        st,
    );
}

fn paint_mini_bell_glyph(painter: &egui::Painter, center: Pos2, u: f32, color: Color32) {
    let mut pts = Vec::with_capacity(29);
    for i in 0..=24 {
        let a = PI + PI * (i as f32 / 24.0);
        pts.push(Pos2::new(
            center.x + 3.4 * u * a.cos(),
            center.y - 0.6 * u + 3.4 * u * a.sin(),
        ));
    }
    pts.push(Pos2::new(center.x + 3.6 * u, center.y + 2.4 * u));
    pts.push(Pos2::new(center.x + 4.6 * u, center.y + 3.2 * u));
    pts.push(Pos2::new(center.x - 4.6 * u, center.y + 3.2 * u));
    pts.push(Pos2::new(center.x - 3.6 * u, center.y + 2.4 * u));
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    painter.circle_filled(Pos2::new(center.x, center.y + 4.6 * u), (1.2 * u).max(0.8), color);
}

/// 饮水/久坐右上角 `38×20 * s` iOS 胶囊提醒开关（白圆滑块内嵌精致矢量小铃铛）。
pub fn paint_ios_bell_switch(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    on: bool,
    accent: Color32,
    s: f32,
) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let size = Vec2::new(38.0 * s, 20.0 * s);
    let (hit_rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "提醒开关"));

    let ctx = ui.ctx();
    let on_t = ctx.animate_bool_with_time(id.with("on"), on, 0.18);
    let hover_t = ctx.animate_bool_with_time(id.with("hv"), resp.hovered(), 0.12);

    let skin = active_desktop_skin(ctx);
    let off_track = if skin.is_dark && !crate::ui::theme::is_custom_theme_active(ctx) {
        rgb(58, 58, 62)
    } else {
        mix_rgb(skin.surface, skin.text_primary, 0.20)
    };
    let track_base = mix_rgb(off_track, accent, on_t);
    let track_fill = mix_rgb(track_base, Color32::WHITE, hover_t * 0.08);
    let track_rect = Rect::from_center_size(hit_rect.center(), Vec2::new(34.0 * s, 20.0 * s));

    let painter = ui.painter();
    painter.rect_filled(track_rect, 10.0 * s, track_fill);

    let kx = track_rect.left() + (10.0 + 14.0 * on_t) * s;
    let ky = track_rect.center().y;
    painter.circle_filled(Pos2::new(kx, ky), 8.0 * s, Color32::WHITE);

    let bell_ink = ensure_contrast_over(
        mix_rgb(Color32::from_gray(105), accent, on_t), Color32::WHITE, 3.0,
    );
    paint_mini_bell_glyph(painter, Pos2::new(kx, ky), 0.90 * s, bell_ink);

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 通用进度圆环（兼容 360° 专注呼吸柔光渐变环与 276° 底部开口圆头饮水/久坐环）。
#[allow(clippy::too_many_arguments)]
pub fn paint_progress_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_w: f32,
    start_angle: f32,
    sweep_max: f32,
    frac: f32,
    track_col: Color32,
    col_start: Color32,
    col_end: Color32,
    glow_alpha: f32,
) {
    if radius <= 1.0 || stroke_w <= 0.2 {
        return;
    }
    let f = frac.clamp(0.0, 1.0);
    let is_full_circle = sweep_max >= TAU - 0.02;

    if glow_alpha > 0.004 {
        paint_radial_glow(
            painter,
            center,
            radius * 1.5,
            fade_alpha(col_end, glow_alpha.clamp(0.0, 1.0)),
        );
    }

    if is_full_circle {
        if f >= 0.998 {
            // 满格环不画底轨，杜绝深色底轨抗锯齿羽化从彩环外缘透出灰黑边
            if col_start == col_end {
                stroke_full_circle(painter, center, radius, stroke_w, col_start);
            } else {
                let steps = 128usize;
                let mut prev = Pos2::new(
                    center.x + radius * start_angle.cos(),
                    center.y + radius * start_angle.sin(),
                );
                for i in 1..=steps {
                    let a = start_angle + TAU * (i as f32 / steps as f32);
                    let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
                    let grad_t = (((prev.y + next.y) * 0.5 - (center.y - radius)) / (2.0 * radius))
                        .clamp(0.0, 1.0);
                    painter.line_segment(
                        [prev, next],
                        Stroke::new(stroke_w, lerp_rgba(col_start, col_end, grad_t)),
                    );
                    prev = next;
                }
            }
            return;
        }
        if f <= 0.002 {
            stroke_full_circle(painter, center, radius, stroke_w, track_col);
            return;
        }
        let sweep = sweep_max * f;
        let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
        let rem_sweep = (TAU - sweep).max(0.0);
        // 仅绘制未填充剩余弧段的底轨，并对两端微收半个羽化宽以防与彩弧端帽重叠起包
        let track_inset = ((0.55 * px) / radius).min(rem_sweep * 0.25);
        if rem_sweep > track_inset * 2.0 + 0.01 {
            stroke_arc(
                painter,
                center,
                radius,
                start_angle + sweep + track_inset,
                start_angle + TAU - track_inset,
                stroke_w,
                track_col,
            );
        }
        let p_start = Pos2::new(
            center.x + radius * start_angle.cos(),
            center.y + radius * start_angle.sin(),
        );
        let p_end = Pos2::new(
            center.x + radius * (start_angle + sweep).cos(),
            center.y + radius * (start_angle + sweep).sin(),
        );
        // 细环（<= 3pt）直接使用 epaint 原生羽化折线端帽，避免叠加 circle_filled 二次混合凸出 3×3 亮块
        let draw_round_caps = stroke_w > 3.0;
        if col_start == col_end {
            stroke_arc(
                painter,
                center,
                radius,
                start_angle,
                start_angle + sweep,
                stroke_w,
                col_start,
            );
            if draw_round_caps {
                painter.circle_filled(p_start, stroke_w * 0.5, col_start);
                painter.circle_filled(p_end, stroke_w * 0.5, col_start);
            }
        } else {
            let steps = (128.0 * (sweep / TAU)).ceil().max(24.0) as usize;
            let mut prev = p_start;
            if draw_round_caps {
                painter.circle_filled(prev, stroke_w * 0.5, col_start);
            }
            for i in 1..=steps {
                let u = i as f32 / steps as f32;
                let a = start_angle + sweep * u;
                let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
                let grad_t = (((prev.y + next.y) * 0.5 - (center.y - radius)) / (2.0 * radius))
                    .clamp(0.0, 1.0);
                painter.line_segment(
                    [prev, next],
                    Stroke::new(stroke_w, lerp_rgba(col_start, col_end, grad_t)),
                );
                prev = next;
            }
            if draw_round_caps {
                let end_t = ((prev.y - (center.y - radius)) / (2.0 * radius)).clamp(0.0, 1.0);
                painter.circle_filled(prev, stroke_w * 0.5, lerp_rgba(col_start, col_end, end_t));
            }
        }
        return;
    }

    stroke_arc(
        painter,
        center,
        radius,
        start_angle,
        start_angle + sweep_max,
        stroke_w,
        track_col,
    );
    let p0 = Pos2::new(
        center.x + radius * start_angle.cos(),
        center.y + radius * start_angle.sin(),
    );
    let end_track = start_angle + sweep_max;
    let p1 = Pos2::new(
        center.x + radius * end_track.cos(),
        center.y + radius * end_track.sin(),
    );
    let draw_open_caps = stroke_w > 3.0;
    if draw_open_caps {
        painter.circle_filled(p0, stroke_w * 0.5, track_col);
        painter.circle_filled(p1, stroke_w * 0.5, track_col);
        // 饮水/久坐环即使 0% 也在起点留一颗亮珠标记起跑点
        painter.circle_filled(p0, stroke_w * 0.55, col_start);
    }

    if f > 0.002 {
        let sweep = sweep_max * f;
        let steps = (128.0 * (sweep / TAU)).ceil().max(24.0) as usize;
        let mut prev = p0;
        for i in 1..=steps {
            let u = i as f32 / steps as f32;
            let a = start_angle + sweep * u;
            let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
            painter.line_segment([prev, next], Stroke::new(stroke_w, lerp_rgba(col_start, col_end, u)));
            prev = next;
        }
        if draw_open_caps {
            painter.circle_filled(prev, stroke_w * 0.5, col_end);
        }
    }
}
