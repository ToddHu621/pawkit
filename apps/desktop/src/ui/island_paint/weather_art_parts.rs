use super::primitives::paint_radial_glow;
use super::weather_art::{CloudStyle, WeatherPalette, WeatherTier};
use super::{fade_alpha, lerp_rgba};
use eframe::egui::{self, Color32, Pos2, Stroke, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// 渲染球面方向渐变发光盘（带 1 物理像素抗锯齿羽化外裙，零锯齿、立体感强）。
#[allow(clippy::too_many_arguments)]
fn paint_shaded_disc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    core_col: Color32,
    mid_col: Color32,
    rim_col: Color32,
    segments: usize,
) {
    if radius <= 0.4 {
        return;
    }
    let n = segments.max(16);
    let aa = (0.8 / painter.ctx().pixels_per_point().max(0.5)).min(radius * 0.14);
    let focal = center + Vec2::new(-radius * 0.24, -radius * 0.24);
    let light_dir = Vec2::new(-0.62, -0.78);

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(focal, core_col);

    for i in 0..=n {
        let a = TAU * (i as f32 / n as f32);
        let dir = Vec2::new(a.cos(), a.sin());
        let lit = (dir.dot(light_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
        let inner_p = focal.lerp(center + dir * radius, 0.56);
        let outer_p = center + dir * radius;
        let feather_p = center + dir * (radius + aa);
        let inner_col = lerp_rgba(mid_col, core_col, 0.25 + 0.45 * lit);
        let outer_col = lerp_rgba(rim_col, mid_col, lit.powf(0.85));
        mesh.colored_vertex(inner_p, inner_col);
        mesh.colored_vertex(outer_p, outer_col);
        mesh.colored_vertex(feather_p, Color32::TRANSPARENT);
    }

    for i in 0..n as u32 {
        let base = 1 + i * 3;
        let next = base + 3;
        mesh.add_triangle(0, base, next);
        mesh.add_triangle(base, base + 1, next + 1);
        mesh.add_triangle(base, next + 1, next);
        mesh.add_triangle(base + 1, base + 2, next + 2);
        mesh.add_triangle(base + 1, next + 2, next + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 为任意闭合凸/星形多边形外环补齐 1 物理像素透明 AA 羽化裙边（消除无 MSAA 窗口边缘锯齿）。
fn append_feathered_skirt(mesh: &mut egui::Mesh, center: Pos2, ring_start: u32, ring_len: u32, aa: f32) {
    if ring_len < 3 || aa <= 0.01 {
        return;
    }
    let outer_start = mesh.vertices.len() as u32;
    for i in 0..ring_len {
        let p = mesh.vertices[(ring_start + i) as usize].pos;
        let out = (p - center).normalized();
        mesh.colored_vertex(p + out * aa, Color32::TRANSPARENT);
    }
    for i in 0..ring_len {
        let next = (i + 1) % ring_len;
        let a = ring_start + i;
        let b = ring_start + next;
        let oa = outer_start + i;
        let ob = outer_start + next;
        mesh.add_triangle(a, b, ob);
        mesh.add_triangle(a, ob, oa);
    }
}

/// 柔和的渐变圆头渐细太阳光芒（带物理像素 AA 羽化外裙，零锯齿）。
#[allow(clippy::too_many_arguments)]
fn paint_tapered_ray(
    painter: &egui::Painter,
    center: Pos2,
    angle: f32,
    r0: f32,
    r1: f32,
    half_w0: f32,
    half_w1: f32,
    col0: Color32,
    col1: Color32,
) {
    let dir = Vec2::new(angle.cos(), angle.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let p0 = center + dir * r0;
    let p1 = center + dir * r1;
    let aa = 0.85 / painter.ctx().pixels_per_point().max(0.5);
    let mid = p0.lerp(p1, 0.5);

    let mut mesh = egui::Mesh::default();
    let ring = [
        (p0 - dir * (half_w0 * 0.75), col0),
        (p0 - perp * half_w0, col0),
        (p1 - perp * half_w1, col1),
        (p1 + dir * (half_w1 * 0.95), fade_alpha(col1, 0.85)),
        (p1 + perp * half_w1, col1),
        (p0 + perp * half_w0, col0),
    ];
    mesh.colored_vertex(mid, lerp_rgba(col0, col1, 0.5));
    for (p, c) in ring {
        mesh.colored_vertex(p, c);
    }
    for i in 0..6u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 6);
    }
    append_feathered_skirt(&mut mesh, mid, 1, 6, aa);
    painter.add(egui::Shape::mesh(mesh));
}

pub(super) fn paint_sun_part(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    spin: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
    show_rays: bool,
) {
    let breathe = 1.0 + 0.03 * (spin * 3.5).sin();
    match tier {
        WeatherTier::Hero => {
            paint_radial_glow(
                painter,
                c,
                s * 1.18 * breathe,
                fade_alpha(pal.sun_glow, if pal.is_light { 0.22 } else { 0.28 }),
            );
            paint_radial_glow(
                painter,
                c,
                s * 0.78,
                fade_alpha(pal.sun_core, if pal.is_light { 0.24 } else { 0.30 }),
            );
        }
        WeatherTier::Mid => {
            paint_radial_glow(
                painter,
                c,
                s * 1.15 * breathe,
                fade_alpha(pal.sun_glow, if pal.is_light { 0.18 } else { 0.24 }),
            );
        }
        WeatherTier::Micro => {
            if show_rays {
                paint_radial_glow(
                    painter,
                    c,
                    s * 1.04,
                    fade_alpha(pal.sun_glow, if pal.is_light { 0.14 } else { 0.18 }),
                );
            }
        }
    }

    if show_rays {
        let ray_count = 8usize;
        let base_hw = match tier {
            WeatherTier::Hero => (s * 0.072).clamp(1.2, 2.2),
            WeatherTier::Mid => (s * 0.082).clamp(1.0, 1.8),
            WeatherTier::Micro => (s * 0.095).clamp(0.75, 1.3),
        };
        for i in 0..ray_count {
            let a = spin + i as f32 * TAU / ray_count as f32;
            let primary = i % 2 == 0;
            let (r0, r1) = match (tier, primary) {
                (WeatherTier::Micro, true) => (0.64, 0.94),
                (WeatherTier::Micro, false) => (0.64, 0.85),
                (_, true) => (0.63, 0.96),
                (_, false) => (0.65, 0.86),
            };
            let tip_alpha = if tier == WeatherTier::Micro { 0.92 } else { 0.76 };
            paint_tapered_ray(
                painter,
                c,
                a,
                s * r0,
                s * r1,
                base_hw * if primary { 1.0 } else { 0.86 },
                base_hw * 0.44,
                pal.sun_ray,
                fade_alpha(pal.sun_rim, tip_alpha),
            );
        }
    }

    let orb_r = if show_rays { s * 0.50 } else { s * 0.66 };
    let segs = match tier {
        WeatherTier::Hero => 48,
        WeatherTier::Mid => 36,
        WeatherTier::Micro => 24,
    };
    paint_shaded_disc(painter, c, orb_r, pal.sun_core, pal.sun_mid, pal.sun_rim, segs);

    if tier != WeatherTier::Micro {
        paint_radial_glow(
            painter,
            c + Vec2::new(-orb_r * 0.28, -orb_r * 0.28),
            orb_r * 0.56,
            Color32::from_white_alpha(if pal.is_light { 96 } else { 118 }),
        );
    }
}

/// 绘制体积渐变弯月（带自然仰角与珠光/银蓝边缘提亮）。
fn paint_sculpted_crescent(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
) {
    let (outer, inner, offset) = (0.64 * s, 0.56 * s, 0.31 * s);
    let x = (offset * offset + outer * outer - inner * inner) / (2.0 * offset.max(1e-3));
    let y = (outer * outer - x * x).max(0.0).sqrt();
    let (outer_top, inner_top) = (y.atan2(x), y.atan2(x - offset));
    let tilt = -0.34_f32;
    let (cos_t, sin_t) = (tilt.cos(), tilt.sin());
    let rot = |dx: f32, dy: f32| Pos2::new(c.x + dx * cos_t - dy * sin_t, c.y + dx * sin_t + dy * cos_t);

    let steps = match tier {
        WeatherTier::Hero => 48u32,
        WeatherTier::Mid => 36u32,
        WeatherTier::Micro => 26u32,
    };
    let mut mesh = egui::Mesh::default();
    let mut outer_arc = Vec::with_capacity(steps as usize + 1);
    let mut inner_arc = Vec::with_capacity(steps as usize + 1);

    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = outer_top + (TAU - 2.0 * outer_top) * t;
        let b = inner_top + (TAU - 2.0 * inner_top) * t;
        let p_out = rot(a.cos() * outer, a.sin() * outer);
        let p_in = rot(offset + b.cos() * inner, b.sin() * inner);
        outer_arc.push(p_out);
        inner_arc.push(p_in);

        // 沿弯月背脊由上至下做柔和体积过渡，并区分外亮缘与内凹暗缘
        let vert_t = ((p_out.y - (c.y - outer)) / (2.0 * outer).max(1e-3)).clamp(0.0, 1.0);
        let col_out = if vert_t < 0.5 {
            lerp_rgba(pal.moon_top, pal.moon_mid, vert_t * 2.0)
        } else {
            lerp_rgba(pal.moon_mid, pal.moon_bot, (vert_t - 0.5) * 2.0)
        };
        let col_in = lerp_rgba(pal.moon_mid, pal.moon_bot, 0.35 + 0.55 * vert_t);

        mesh.colored_vertex(p_out, col_out);
        mesh.colored_vertex(p_in, col_in);
        if i > 0 {
            let n = i * 2;
            mesh.add_triangle(n - 2, n, n + 1);
            mesh.add_triangle(n - 2, n + 1, n - 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    let aa_w = (1.0 / painter.ctx().pixels_per_point().max(0.5)).max(0.65);
    painter.add(egui::Shape::line(outer_arc.clone(), Stroke::new(aa_w, pal.moon_mid)));
    painter.add(egui::Shape::line(inner_arc, Stroke::new(aa_w, pal.moon_bot)));

    // 外弧上半段银珠/香槟高光勾边，令浅色皮肤的暮蓝弯月同样清透立挺
    let hi_end = ((outer_arc.len() * 5) / 8).max(2).min(outer_arc.len());
    let hi_w = match tier {
        WeatherTier::Hero => (s * 0.045).clamp(0.9, 1.6),
        WeatherTier::Mid => (s * 0.05).clamp(0.8, 1.2),
        WeatherTier::Micro => 0.75,
    };
    painter.add(egui::Shape::line(
        outer_arc[..hi_end].to_vec(),
        Stroke::new(hi_w, fade_alpha(pal.moon_rim, if pal.is_light { 0.85 } else { 0.72 })),
    ));
}

/// 精致四角星芒（用于夜空弯月与夜间多云微星点缀）。
fn paint_sparkle_star(painter: &egui::Painter, c: Pos2, r: f32, color: Color32, with_glow: bool) {
    if r <= 0.4 || color.a() == 0 {
        return;
    }
    if with_glow {
        paint_radial_glow(painter, c, r * 1.45, fade_alpha(color, 0.34));
    }
    let waist = r * 0.24;
    let mut mesh = egui::Mesh::default();
    let core_col = lerp_rgba(color, Color32::WHITE, 0.35);
    mesh.colored_vertex(c, core_col);
    let ring = [
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + waist, c.y - waist),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x + waist, c.y + waist),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - waist, c.y + waist),
        Pos2::new(c.x - r, c.y),
        Pos2::new(c.x - waist, c.y - waist),
    ];
    for (idx, p) in ring.into_iter().enumerate() {
        let vc = if idx % 2 == 0 { fade_alpha(color, 0.92) } else { color };
        mesh.colored_vertex(p, vc);
    }
    for i in 0..8u32 {
        let a = 1 + i;
        let b = 1 + (i + 1) % 8;
        mesh.add_triangle(0, a, b);
    }
    let aa = (0.75 / painter.ctx().pixels_per_point().max(0.5)).min(r * 0.28);
    append_feathered_skirt(&mut mesh, c, 1, 8, aa);
    painter.add(egui::Shape::mesh(mesh));
}

pub(super) fn paint_moon_part(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    time: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
    show_stars: bool,
) {
    let aura_alpha = match tier {
        WeatherTier::Hero => if pal.is_light { 0.20 } else { 0.24 },
        WeatherTier::Mid => if pal.is_light { 0.16 } else { 0.20 },
        WeatherTier::Micro => if pal.is_light { 0.10 } else { 0.14 },
    };
    paint_radial_glow(painter, c, s * 1.12, fade_alpha(pal.moon_glow, aura_alpha));
    paint_sculpted_crescent(painter, Pos2::new(c.x - s * 0.05, c.y + s * 0.02), s, tier, pal);

    if show_stars {
        let twinkle = |k: f32| 0.56 + 0.44 * (time * 2.1 + k).sin();
        match tier {
            WeatherTier::Hero => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.46, c.y - s * 0.44),
                    s * 0.18,
                    fade_alpha(pal.star, twinkle(0.0)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.68, c.y - s * 0.04),
                    s * 0.11,
                    fade_alpha(pal.star, twinkle(2.1)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.22, c.y - s * 0.66),
                    s * 0.085,
                    fade_alpha(pal.star, twinkle(4.2)),
                    false,
                );
            }
            WeatherTier::Mid => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.48, c.y - s * 0.42),
                    s * 0.17,
                    fade_alpha(pal.star, twinkle(0.0)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.68, c.y + s * 0.04),
                    s * 0.10,
                    fade_alpha(pal.star, twinkle(2.3)),
                    false,
                );
            }
            WeatherTier::Micro => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.50, c.y - s * 0.42),
                    s * 0.18,
                    fade_alpha(pal.star, 0.92),
                    false,
                );
            }
        }
    }
}

/// 求两圆（左到右排列）靠上方（较小 y）的交点，用于生成丝滑切合的 4 瓣积云轮廓。
fn circle_upper_intersection(c1: Pos2, r1: f32, c2: Pos2, r2: f32) -> Pos2 {
    let dx = c2.x - c1.x;
    let dy = c2.y - c1.y;
    let d = (dx * dx + dy * dy).sqrt().max(1e-4);
    let a = ((r1 * r1 - r2 * r2 + d * d) / (2.0 * d)).clamp(-r1, r1);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let mx = c1.x + a * (dx / d);
    let my = c1.y + a * (dy / d);
    let pa = Pos2::new(mx + h * (dy / d), my - h * (dx / d));
    let pb = Pos2::new(mx - h * (dy / d), my + h * (dx / d));
    if pa.y <= pb.y { pa } else { pb }
}

fn push_arc_cw(
    pts: &mut Vec<Pos2>,
    center: Pos2,
    radius: f32,
    a_start: f32,
    a_end: f32,
    steps: usize,
) {
    let mut end = a_end;
    while end <= a_start {
        end += TAU;
    }
    let n = steps.max(4);
    for i in 0..n {
        let t = i as f32 / n as f32;
        let a = a_start + (end - a_start) * t;
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
}

/// 生成 4 瓣圆润平底积云的精确闭合顺时针外轮廓点集（围绕内部枢轴严格星形，零自交）。
pub(super) fn build_cumulus_contour(c: Pos2, s: f32, tier: WeatherTier) -> (Vec<Pos2>, usize) {
    let pt = |dx: f32, dy: f32| Pos2::new(c.x + dx * s, c.y + dy * s);
    let c1 = pt(-0.56, 0.13);
    let r1 = 0.29 * s;
    let c2 = pt(-0.12, -0.18);
    let r2 = 0.44 * s;
    let c3 = pt(0.34, -0.04);
    let r3 = 0.33 * s;
    let c4 = pt(0.58, 0.15);
    let r4 = 0.27 * s;

    let q12 = circle_upper_intersection(c1, r1, c2, r2);
    let q23 = circle_upper_intersection(c2, r2, c3, r3);
    let q34 = circle_upper_intersection(c3, r3, c4, r4);

    let (arc_s, bot_s) = match tier {
        WeatherTier::Hero => (16usize, 8usize),
        WeatherTier::Mid => (12usize, 6usize),
        WeatherTier::Micro => (8usize, 4usize),
    };

    let mut pts = Vec::with_capacity(arc_s * 4 + bot_s + 2);
    push_arc_cw(&mut pts, c1, r1, FRAC_PI_2, (q12.y - c1.y).atan2(q12.x - c1.x), arc_s);
    push_arc_cw(
        &mut pts,
        c2,
        r2,
        (q12.y - c2.y).atan2(q12.x - c2.x),
        (q23.y - c2.y).atan2(q23.x - c2.x),
        arc_s + 4,
    );
    push_arc_cw(
        &mut pts,
        c3,
        r3,
        (q23.y - c3.y).atan2(q23.x - c3.x),
        (q34.y - c3.y).atan2(q34.x - c3.x),
        arc_s,
    );
    push_arc_cw(&mut pts, c4, r4, (q34.y - c4.y).atan2(q34.x - c4.x), FRAC_PI_2, arc_s);
    let upper_len = pts.len();

    let b_r = pt(0.58, 0.42);
    let b_l = pt(-0.56, 0.42);
    for i in 0..bot_s {
        let t = i as f32 / bot_s as f32;
        pts.push(b_r.lerp(b_l, t));
    }
    (pts, upper_len)
}

/// 绘制体积感多瓣积云：柔和底投影 + 顶点着色明暗过渡 + 蓬松云顶高光 + 环境反光 + 清晰边缘分离。
pub(super) fn paint_volumetric_cloud(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    tier: WeatherTier,
    style: CloudStyle,
) {
    if s <= 0.8 {
        return;
    }

    // 1. 底部柔和空间投影（Hero / Mid 档）
    if tier != WeatherTier::Micro && style.shadow.a() > 0 {
        let sh_c = Pos2::new(c.x, c.y + s * 0.44);
        let sh_rx = s * 0.78;
        let sh_ry = s * 0.16;
        let mut sh = egui::Mesh::default();
        sh.colored_vertex(sh_c, style.shadow);
        let n = 24usize;
        for i in 0..=n {
            let a = TAU * (i as f32 / n as f32);
            sh.colored_vertex(
                Pos2::new(sh_c.x + a.cos() * sh_rx, sh_c.y + a.sin() * sh_ry),
                Color32::TRANSPARENT,
            );
        }
        for i in 0..n as u32 {
            sh.add_triangle(0, 1 + i, 2 + i);
        }
        painter.add(egui::Shape::mesh(sh));
    }

    // 2. 精确 4 瓣平滑轮廓与三圈顶点渐变网格（枢轴 -> 中环 -> 外轮廓 -> 抗锯齿羽化裙）
    let (pts, upper_len) = build_cumulus_contour(c, s, tier);
    let n = pts.len();
    if n < 3 {
        return;
    }
    let pivot = Pos2::new(c.x, c.y + s * 0.16);
    let y_min = c.y - s * 0.62;
    let y_span = (s * 1.04).max(1e-3);
    let aa = (0.75 / painter.ctx().pixels_per_point().max(0.5)).min(s * 0.055);

    let shade_at = |p: Pos2| -> Color32 {
        let v = ((p.y - y_min) / y_span).clamp(0.0, 1.0);
        // 左上方轻微受光偏移，增加立体雕塑感
        let side_bias = ((p.x - c.x) / (s * 0.85).max(1e-3)).clamp(-1.0, 1.0) * 0.07;
        let u = (v + side_bias).clamp(0.0, 1.0);
        let mut col = if u < 0.54 {
            lerp_rgba(style.top, style.mid, u / 0.54)
        } else {
            lerp_rgba(style.mid, style.bot, (u - 0.54) / 0.46)
        };
        if let Some((b_dir, b_col)) = style.bounce {
            let b_center = c + b_dir * s;
            let dist = (p - b_center).length() / (s * 0.72).max(1e-3);
            let w = (1.0 - dist).clamp(0.0, 1.0).powi(2);
            if w > 0.01 {
                let strength = (b_col.a() as f32 / 255.0) * w;
                let opaque_b = Color32::from_rgb(b_col.r(), b_col.g(), b_col.b());
                col = lerp_rgba(col, opaque_b, strength.clamp(0.0, 0.75));
            }
        }
        col
    };

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(pivot, shade_at(pivot));
    for i in 0..n {
        let p = pts[i];
        let prev = pts[(i + n - 1) % n];
        let next = pts[(i + 1) % n];
        let tang = next - prev;
        let t_len = tang.length().max(1e-4);
        // 屏幕坐标顺时针轮廓的外法线为 (tang.y, -tang.x)
        let out_n = Vec2::new(tang.y / t_len, -tang.x / t_len);
        let mid_p = pivot.lerp(p, 0.56);
        let feather_p = p + out_n * aa;

        mesh.colored_vertex(mid_p, shade_at(mid_p));
        mesh.colored_vertex(p, shade_at(p));
        mesh.colored_vertex(feather_p, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let cur = 1 + i * 3;
        let nxt = 1 + ((i + 1) % n as u32) * 3;
        mesh.add_triangle(0, cur, nxt);
        mesh.add_triangle(cur, cur + 1, nxt + 1);
        mesh.add_triangle(cur, nxt + 1, nxt);
        mesh.add_triangle(cur + 1, cur + 2, nxt + 2);
        mesh.add_triangle(cur + 1, nxt + 2, nxt + 1);
    }
    painter.add(egui::Shape::mesh(mesh));

    // 3. 蓬松云瓣顶部镜面高光（Hero / Mid 档）
    if tier != WeatherTier::Micro && style.upper_highlight > 0.02 {
        let hi_a = style.upper_highlight * if tier == WeatherTier::Hero { 1.0 } else { 0.78 };
        paint_radial_glow(
            painter,
            Pos2::new(c.x - s * 0.18, c.y - s * 0.30),
            s * 0.30,
            fade_alpha(Color32::WHITE, hi_a),
        );
        paint_radial_glow(
            painter,
            Pos2::new(c.x + s * 0.31, c.y - s * 0.14),
            s * 0.21,
            fade_alpha(Color32::WHITE, hi_a * 0.75),
        );
        if tier == WeatherTier::Hero {
            paint_radial_glow(
                painter,
                Pos2::new(c.x - s * 0.54, c.y + s * 0.04),
                s * 0.17,
                fade_alpha(Color32::WHITE, hi_a * 0.55),
            );
        }
    }

    // 4. 清晰轮廓缘线：浅色/玻璃皮肤全周细描防与浅底融合，深色皮肤仅勾勒顶部柔光缘
    if style.rim.a() > 0 {
        let rim_w: f32 = match tier {
            WeatherTier::Hero => if style.full_rim { 1.05 } else { 0.95 },
            WeatherTier::Mid => if style.full_rim { 0.95 } else { 0.85 },
            WeatherTier::Micro => if style.full_rim { 0.85 } else { 0.65 },
        };
        if style.full_rim {
            painter.add(egui::Shape::closed_line(pts, Stroke::new(rim_w, style.rim)));
        } else if upper_len >= 4 {
            let start = (upper_len / 8).min(upper_len - 2);
            let end = ((upper_len * 7) / 8).max(start + 2).min(upper_len);
            painter.add(egui::Shape::line(
                pts[start..end].to_vec(),
                Stroke::new(rim_w, style.rim),
            ));
        }
    }
}

/// 倾斜光滑立体雨滴（带顶点明暗渐变与上部晶亮反光点，微缩尺寸同样清晰成滴）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_glossy_raindrop(
    painter: &egui::Painter,
    center: Pos2,
    len: f32,
    tilt: f32,
    body: Color32,
    deep: Color32,
    spec: Color32,
    alpha: f32,
    tier: WeatherTier,
) {
    if len <= 1.2 || alpha <= 0.02 {
        return;
    }
    let body = fade_alpha(body, alpha);
    let deep = fade_alpha(deep, alpha);
    let spec = fade_alpha(spec, alpha);

    let r = len * if tier == WeatherTier::Micro { 0.30 } else { 0.27 };
    let bulb_y = len * 0.5 - r;
    let tip_y = -len * 0.5;
    let d = (bulb_y - tip_y).max(r + 1e-3);
    let phi = (r / d).clamp(-1.0, 1.0).acos();
    let (cos_t, sin_t) = (tilt.cos(), tilt.sin());
    let xform = |lx: f32, ly: f32| {
        Pos2::new(center.x + lx * cos_t - ly * sin_t, center.y + lx * sin_t + ly * cos_t)
    };

    let arc_steps = match tier {
        WeatherTier::Hero => 20usize,
        WeatherTier::Mid => 16usize,
        WeatherTier::Micro => 12usize,
    };
    let mut local_pts = Vec::with_capacity(arc_steps + 6);
    let tip = Vec2::new(0.0, tip_y);
    local_pts.push(tip);
    let right_tan = Vec2::new(r * phi.sin(), bulb_y - r * phi.cos());
    local_pts.push((tip + right_tan) * 0.5);
    for i in 0..=arc_steps {
        let b = phi + (TAU - 2.0 * phi) * (i as f32 / arc_steps as f32);
        local_pts.push(Vec2::new(r * b.sin(), bulb_y - r * b.cos()));
    }
    let left_tan = Vec2::new(-r * phi.sin(), bulb_y - r * phi.cos());
    local_pts.push((left_tan + tip) * 0.5);

    let pivot = xform(0.0, bulb_y * 0.45);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(pivot, lerp_rgba(body, spec, 0.14));
    let m = local_pts.len();
    for lp in &local_pts {
        let v = ((lp.y - tip_y) / len.max(1e-3)).clamp(0.0, 1.0);
        let side = (lp.x / r.max(1e-3)).clamp(-1.0, 1.0);
        let col = if v < 0.38 {
            lerp_rgba(lerp_rgba(body, spec, 0.24), body, v / 0.38)
        } else {
            let k = ((v - 0.38) / 0.62 * 0.72 + (side * 0.5 + 0.5) * 0.28).clamp(0.0, 1.0);
            lerp_rgba(body, deep, k)
        };
        mesh.colored_vertex(xform(lp.x, lp.y), col);
    }
    for i in 0..m as u32 {
        let cur = 1 + i;
        let nxt = 1 + (i + 1) % m as u32;
        mesh.add_triangle(0, cur, nxt);
    }
    painter.add(egui::Shape::mesh(mesh));

    // 水珠左上高光反光点（Hero / Mid 档）
    if tier != WeatherTier::Micro && len >= 4.2 {
        let hi_c = xform(-r * 0.32, bulb_y - r * 0.18);
        let hi_rx = (r * 0.22).max(0.55);
        let hi_ry = (r * 0.36).max(0.75);
        let mut hi = egui::Mesh::default();
        hi.colored_vertex(hi_c, fade_alpha(spec, 0.84));
        let hn = 12usize;
        for i in 0..=hn {
            let a = TAU * (i as f32 / hn as f32);
            let lx = a.cos() * hi_rx;
            let ly = a.sin() * hi_ry;
            hi.colored_vertex(
                Pos2::new(hi_c.x + lx * cos_t - ly * sin_t, hi_c.y + lx * sin_t + ly * cos_t),
                fade_alpha(spec, 0.12),
            );
        }
        for i in 0..hn as u32 {
            hi.add_triangle(0, 1 + i, 2 + i);
        }
        painter.add(egui::Shape::mesh(hi));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_rain_curtain(
    painter: &egui::Painter,
    cx: f32,
    top_y: f32,
    s: f32,
    count: usize,
    drop_len: f32,
    body: Color32,
    deep: Color32,
    spec: Color32,
    time: Option<f32>,
    speed: f32,
    tier: WeatherTier,
) {
    let gap = match count {
        2 => s * 0.44,
        3 => s * 0.36,
        _ => s * 0.29,
    };
    let tilt = 0.26_f32;
    for i in 0..count {
        let base_x = cx - gap * (count as f32 - 1.0) * 0.5 + i as f32 * gap;
        let (fall, fade) = match time {
            Some(t) => {
                let k = (t * speed + i as f32 * 0.37).fract();
                let fade_in = (k / 0.18).clamp(0.0, 1.0);
                let fade_out = ((1.0 - k) / 0.28).clamp(0.0, 1.0);
                (k * s * 0.26, fade_in * fade_out)
            }
            None => {
                let stagger = if i % 2 == 1 { s * 0.11 } else { 0.0 };
                (stagger, 1.0)
            }
        };
        let x = base_x - fall * tilt.sin() * 0.85;
        let y = top_y + fall + s * drop_len * 0.45;
        paint_glossy_raindrop(
            painter,
            Pos2::new(x, y),
            s * drop_len,
            tilt,
            body,
            deep,
            spec,
            fade,
            tier,
        );
    }
}

/// 绘制两端渐隐的大气雾带（顶点网格水平与垂直双向羽化，轻盈通透，绝非三条硬杠）。
pub(super) fn paint_mist_ribbon(painter: &egui::Painter, center: Pos2, width: f32, height: f32, color: Color32) {
    if width <= 1.0 || height <= 0.4 || color.a() == 0 {
        return;
    }
    const COLS: usize = 10;
    let mut mesh = egui::Mesh::default();
    for i in 0..=COLS {
        let u = i as f32 / COLS as f32;
        let x = center.x + (u - 0.5) * width;
        let env = (PI * u).sin().max(0.0).powf(0.72);
        let hh = height * 0.5 * (0.42 + 0.58 * env);
        let mid_col = fade_alpha(color, env);
        mesh.colored_vertex(Pos2::new(x, center.y - hh), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x, center.y), mid_col);
        mesh.colored_vertex(Pos2::new(x, center.y + hh), Color32::TRANSPARENT);
    }
    for i in 0..COLS as u32 {
        let a = i * 3;
        let b = (i + 1) * 3;
        mesh.add_triangle(a, b, b + 1);
        mesh.add_triangle(a, b + 1, a + 1);
        mesh.add_triangle(a + 1, b + 1, b + 2);
        mesh.add_triangle(a + 1, b + 2, a + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 绘制多棱六角树枝状雪花冰晶（中心六边形晶核 + 棱面主枝 + 清晰分叉 + 柔冰光）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_snowflake_crystal(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    spin: f32,
    tier: WeatherTier,
    color: Color32,
    core_col: Color32,
    glow_col: Color32,
) {
    if r <= 1.0 {
        return;
    }
    if tier != WeatherTier::Micro {
        paint_radial_glow(painter, center, r * 1.40, fade_alpha(glow_col, 0.24));
    }

    let main_w = match tier {
        WeatherTier::Hero => (r * 0.145).clamp(1.1, 2.0),
        WeatherTier::Mid => (r * 0.16).clamp(1.0, 1.7),
        WeatherTier::Micro => (r * 0.24).clamp(0.95, 1.45),
    };
    let branch_w = (main_w * 0.78).max(0.8);
    let main_st = Stroke::new(main_w, color);
    let branch_st = Stroke::new(branch_w, color);

    for k in 0..6 {
        let a = spin + k as f32 * PI / 3.0 - FRAC_PI_2;
        let dir = Vec2::new(a.cos(), a.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let tip = center + dir * r;

        if tier == WeatherTier::Hero {
            // 棱面渐细冰针主轴 + 末端菱形晶尖 + 物理像素 AA 羽化裙边
            let hw_base = main_w * 0.56;
            let hw_mid = main_w * 0.44;
            let p_base = center + dir * (r * 0.18);
            let p_neck = center + dir * (r * 0.84);
            let arm_mid = p_base.lerp(tip, 0.5);
            let aa = 0.75 / painter.ctx().pixels_per_point().max(0.5);
            let mut arm = egui::Mesh::default();
            arm.colored_vertex(arm_mid, lerp_rgba(color, core_col, 0.5));
            arm.colored_vertex(p_base - perp * hw_base, color);
            arm.colored_vertex(p_base + perp * hw_base, core_col);
            arm.colored_vertex(p_neck + perp * hw_mid, core_col);
            arm.colored_vertex(tip, core_col);
            arm.colored_vertex(p_neck - perp * hw_mid, color);
            for idx in 0..5u32 {
                arm.add_triangle(0, 1 + idx, 1 + (idx + 1) % 5);
            }
            append_feathered_skirt(&mut arm, arm_mid, 1, 5, aa);
            painter.add(egui::Shape::mesh(arm));
        } else {
            painter.line_segment([center, tip], main_st);
        }

        // 主分叉 V 形树枝
        let at = if tier == WeatherTier::Micro { 0.54 } else { 0.55 };
        let b_len = if tier == WeatherTier::Micro { 0.38 } else { 0.34 };
        let b_open = 0.78_f32;
        let b_base = center + dir * (r * at);
        for side in [-1.0_f32, 1.0] {
            let ba = a + side * b_open;
            let b_tip = b_base + Vec2::new(ba.cos(), ba.sin()) * (r * b_len);
            painter.line_segment([b_base, b_tip], branch_st);
        }

        // Hero 档追加近端微晶副叉，强化雪花六瓣层次
        if tier == WeatherTier::Hero {
            let sub_base = center + dir * (r * 0.78);
            let sub_st = Stroke::new((branch_w * 0.82).max(0.75), fade_alpha(core_col, 0.92));
            for side in [-1.0_f32, 1.0] {
                let ba = a + side * 0.74;
                let sub_tip = sub_base + Vec2::new(ba.cos(), ba.sin()) * (r * 0.18);
                painter.line_segment([sub_base, sub_tip], sub_st);
            }
        }
    }

    // 六边形晶核
    let hex_r = r * match tier {
        WeatherTier::Hero => 0.28,
        WeatherTier::Mid => 0.26,
        WeatherTier::Micro => 0.27,
    };
    let hex: Vec<Pos2> = (0..6)
        .map(|k| {
            let a = spin + k as f32 * PI / 3.0;
            Pos2::new(center.x + a.cos() * hex_r, center.y + a.sin() * hex_r)
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(hex, color, Stroke::NONE));

    if tier != WeatherTier::Micro {
        let inner_r = hex_r * 0.56;
        let inner_hex: Vec<Pos2> = (0..6)
            .map(|k| {
                let a = spin + k as f32 * PI / 3.0;
                Pos2::new(center.x + a.cos() * inner_r, center.y + a.sin() * inner_r)
            })
            .collect();
        painter.add(egui::Shape::convex_polygon(inner_hex, core_col, Stroke::NONE));
    }
}

/// 绘制多面立体金琥珀闪电（外缘琥珀金 + 明亮象牙白内核 + 顶部涌出闪光）。
pub(super) fn paint_faceted_lightning(
    painter: &egui::Painter,
    origin: Pos2,
    s: f32,
    flash: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
) {
    let pt = |x: f32, y: f32| Pos2::new(origin.x + x * s, origin.y + y * s);
    let intensity = 0.72 + 0.28 * flash;

    // 云底溢出雷电辉光
    if tier != WeatherTier::Micro {
        paint_radial_glow(
            painter,
            pt(0.02, -0.02),
            s * 0.56,
            fade_alpha(pal.bolt_glow, (if pal.is_light { 0.30 } else { 0.42 }) * flash),
        );
    }

    let outer = fade_alpha(pal.bolt_outer, intensity);
    let mid = fade_alpha(pal.bolt_mid, intensity);
    let core = fade_alpha(pal.bolt_core, (0.82 + 0.18 * flash).min(1.0));

    // 外廓上段楔体 + 下段锐锋
    let upper_out = vec![
        pt(-0.08, -0.44),
        pt(0.32, -0.44),
        pt(0.06, 0.04),
        pt(-0.32, 0.08),
    ];
    let lower_out = vec![
        pt(-0.14, -0.06),
        pt(0.34, -0.06),
        pt(-0.18, 0.66),
    ];
    painter.add(egui::Shape::convex_polygon(upper_out, outer, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(lower_out, outer, Stroke::NONE));

    // 中层金光切面
    let upper_mid = vec![
        pt(-0.03, -0.40),
        pt(0.24, -0.40),
        pt(0.02, 0.02),
        pt(-0.23, 0.04),
    ];
    let lower_mid = vec![
        pt(-0.09, -0.03),
        pt(0.24, -0.03),
        pt(-0.15, 0.56),
    ];
    painter.add(egui::Shape::convex_polygon(upper_mid, mid, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(lower_mid, mid, Stroke::NONE));

    // 炽亮象牙白内核光芯
    if tier != WeatherTier::Micro {
        let upper_core = vec![
            pt(0.01, -0.34),
            pt(0.14, -0.34),
            pt(-0.02, 0.00),
            pt(-0.14, 0.00),
        ];
        let lower_core = vec![
            pt(-0.04, -0.01),
            pt(0.13, -0.01),
            pt(-0.11, 0.42),
        ];
        painter.add(egui::Shape::convex_polygon(upper_core, core, Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(lower_core, core, Stroke::NONE));
    } else {
        painter.add(egui::Shape::convex_polygon(
            vec![pt(0.00, -0.28), pt(0.14, -0.28), pt(-0.08, 0.24)],
            core,
            Stroke::NONE,
        ));
    }
}
