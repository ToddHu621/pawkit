use super::brand_cutout::paint_brand_icon;
use super::event_badges::{
    event_icon_colors, paint_health_medallion, paint_notice_dot, paint_reminder_glyph, PawBagIcon,
};
use super::super::palettes::{
    mix_rgb, paw_color_to_color32, set_active_paw_color, with_alpha_scaled,
};
use super::super::{CARAMEL, SAGE};
use crate::config::{PawColor, PawPreset};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};

/// 布艺猫爪软垫分层渲染调色板：保留织物高光、阴影、缝线、肉垫与双背景高对比柔边。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PawCushionStyle {
    pub is_light: bool,
    pub base: Color32,
    pub highlight: Color32,
    pub midtone: Color32,
    pub shadow: Color32,
    pub deep_shadow: Color32,
    pub outline_dark: Color32,
    pub outline_light: Color32,
    pub stitch: Color32,
    pub weave_light: Color32,
    pub weave_dark: Color32,
    pub pad_fill: Color32,
    pub pad_highlight: Color32,
    pub pad_seam: Color32,
    pub accent_ring: Color32,
}

impl PawCushionStyle {
    pub(crate) fn floating_size(ui_scale: f32) -> f32 {
        0.8 * (38.0 * ui_scale.min(1.12)).clamp(34.0, 42.0)
    }

    pub(crate) fn body_radius(size: f32) -> f32 {
        17.0 * (size / 40.0).max(0.35)
    }

    pub fn from_paw_color(paw: PawColor) -> Self {
        let base = paw_color_to_color32(paw);
        let luma = paw.luma();
        let is_light = paw.is_light();

        let warm_ivory = Color32::from_rgb(255, 251, 244);
        let warm_cocoa = Color32::from_rgb(66, 48, 36);
        let warm_taupe = Color32::from_rgb(138, 114, 92);

        let highlight = if is_light {
            mix_rgb(base, Color32::WHITE, 0.45)
        } else {
            mix_rgb(base, warm_ivory, 0.34)
        };
        let midtone = base;
        let shadow = mix_rgb(base, warm_cocoa, if is_light { 0.19 } else { 0.28 });
        let deep_shadow = mix_rgb(base, warm_cocoa, if is_light { 0.30 } else { 0.44 });

        // 双色柔边：浅色壁纸靠暖棕外描边保持清晰，深色壁纸靠暖白内/外缘保持辨识
        let outline_dark = if is_light {
            Color32::from_rgba_unmultiplied(116, 92, 72, 195)
        } else {
            Color32::from_rgba_unmultiplied(54, 38, 28, 140)
        };
        let outline_light = if luma < 0.36 {
            Color32::from_rgba_unmultiplied(248, 240, 228, 210)
        } else {
            Color32::from_rgba_unmultiplied(255, 252, 246, 200)
        };

        let stitch = if is_light {
            with_alpha_scaled(mix_rgb(base, warm_taupe, 0.62), 0.72)
        } else {
            with_alpha_scaled(mix_rgb(base, warm_ivory, 0.74), 0.68)
        };

        let weave_light = Color32::from_rgba_unmultiplied(255, 252, 245, if is_light { 36 } else { 26 });
        let weave_dark = Color32::from_rgba_unmultiplied(64, 46, 32, if is_light { 16 } else { 24 });

        // 肉垫在浅奶油底上使用暖杏奶茶粉，在有色布料上使用柔润棉白/米色
        let pad_fill = if is_light {
            Color32::from_rgb(232, 196, 174)
        } else {
            mix_rgb(Color32::from_rgb(252, 247, 238), base, 0.08)
        };
        let pad_highlight = if is_light {
            Color32::from_rgb(244, 218, 200)
        } else {
            Color32::from_rgb(255, 253, 249)
        };
        let pad_seam = if is_light {
            Color32::from_rgba_unmultiplied(150, 114, 92, 125)
        } else {
            with_alpha_scaled(deep_shadow, 0.55)
        };

        let accent_ring = if is_light {
            CARAMEL
        } else {
            mix_rgb(base, CARAMEL, 0.45)
        };

        Self {
            is_light,
            base,
            highlight,
            midtone,
            shadow,
            deep_shadow,
            outline_dark,
            outline_light,
            stitch,
            weave_light,
            weave_dark,
            pad_fill,
            pad_highlight,
            pad_seam,
            accent_ring,
        }
    }

    pub fn from_preset(preset: PawPreset, custom: PawColor) -> Self {
        let color = match preset {
            PawPreset::Custom => custom,
            other => other.base_color(),
        };
        Self::from_paw_color(color)
    }
}

/// 在指定中心绘制高质感立体球状百宝球底球（3D 球面同色柔边明暗渐层、左上微光边与立体猫爪浮雕）。
/// `size` 为球体参考直径区（推荐 `36.0..44.0` 逻辑像素，预览徽章可传 `22.0..48.0`）。
pub fn paint_fabric_paw_cushion(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    style: &PawCushionStyle,
    hover_t: f32,
    is_open: bool,
    alpha: f32,
) {
    paint_sphere_body(painter, center, size, style, hover_t, is_open, alpha, true);
}

#[inline]
pub(super) fn rot_v(v: Vec2, cos_a: f32, sin_a: f32) -> Vec2 {
    Vec2::new(v.x * cos_a - v.y * sin_a, v.x * sin_a + v.y * cos_a)
}

#[allow(dead_code)]
pub(crate) fn paint_chair_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    angle: f32,
) {
    let (sin, cos) = angle.sin_cos();
    let point = |x, y| center + rot_v(Vec2::new(x, y) * size, cos, sin);
    let sw = (size * 0.112).clamp(1.12, 1.85);
    let stroke = Stroke::new(sw, color);
    let soft = Stroke::new((sw * 0.92).max(1.0), color);
    // 人体工学微仰弧形靠背 + 瀑布弧前缘坐垫 + 气压中柱 + 三点滑轮底座
    painter.add(egui::Shape::line(
        vec![
            point(-0.26, -0.37),
            point(-0.29, -0.18),
            point(-0.22, 0.04),
        ],
        stroke,
    ));
    painter.add(egui::Shape::line(
        vec![
            point(-0.21, 0.08),
            point(0.22, 0.08),
            point(0.27, 0.13),
        ],
        stroke,
    ));
    painter.line_segment([point(-0.14, -0.08), point(0.08, -0.08)], soft);
    painter.line_segment([point(0.02, 0.09), point(0.02, 0.32)], soft);
    painter.add(egui::Shape::line(
        vec![point(-0.22, 0.37), point(0.02, 0.31), point(0.25, 0.37)],
        soft,
    ));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_rotated_box(
    painter: &egui::Painter,
    pivot: Pos2,
    local_center: Vec2,
    size: Vec2,
    rounding: f32,
    cos_a: f32,
    sin_a: f32,
    color: Color32,
) {
    if sin_a.abs() < 1e-3 && (cos_a - 1.0).abs() < 1e-3 {
        painter.rect_filled(
            Rect::from_center_size(pivot + local_center, size),
            rounding,
            color,
        );
        return;
    }
    let hw = size.x * 0.5;
    let hh = size.y * 0.5;
    let corners = [
        Vec2::new(-hw, -hh),
        Vec2::new(hw, -hh),
        Vec2::new(hw, hh),
        Vec2::new(-hw, hh),
    ]
    .into_iter()
    .map(|corner| pivot + rot_v(local_center + corner, cos_a, sin_a))
    .collect();
    painter.add(egui::Shape::convex_polygon(corners, color, Stroke::NONE));
}

/// Linear premultiplied RGBA matching standard Porter-Duff `src_rgb * a + dst * (1 - a)`.
/// Avoids egui's sRGB-gamma `from_rgba_unmultiplied` producing `rgb > a` (which blows out to pure white on light surfaces).
#[inline]
fn premul_rgba(c: Color32, a: f32) -> Color32 {
    let a_u8 = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    let af = a_u8 as f32 / 255.0;
    Color32::from_rgba_premultiplied(
        (c.r() as f32 * af).round().min(a_u8 as f32) as u8,
        (c.g() as f32 * af).round().min(a_u8 as f32) as u8,
        (c.b() as f32 * af).round().min(a_u8 as f32) as u8,
        a_u8,
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_sphere_body_rotated(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    style: &PawCushionStyle,
    hover_t: f32,
    is_open: bool,
    alpha: f32,
    draw_paw_relief: bool,
    spin_rad: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let base = style.base;
    set_active_paw_color(painter.ctx(), PawColor::new(base.r(), base.g(), base.b()));
    let hover_t = hover_t.clamp(0.0, 1.0);
    let s = (size / 40.0).max(0.35);
    let c = center + Vec2::new(0.0, -0.9 * hover_t * s);
    let r = PawCushionStyle::body_radius(size);

    // 0. 饱满同色 3D 球面调色板：完全由 base 本色派生，中心保留纯正饱和本色，杜绝过曝发白
    let light =
        (0.299 * base.r() as f32 + 0.587 * base.g() as f32 + 0.114 * base.b() as f32) / 255.0
            >= 0.72;
    let cream = base.r() > 240 && base.b() > 210;
    let deep = Color32::from_rgb(
        (base.r() as f32 * 0.76).round() as u8,
        (base.g() as f32 * 0.76).round() as u8,
        (base.b() as f32 * 0.76).round() as u8,
    );
    let warm_white = Color32::from_rgb(255, 251, 244);
    let mut crown_col = mix_rgb(base, warm_white, if cream { 0.13 } else { 0.15 });
    let base_shaded = base;
    if hover_t > 0.01 {
        crown_col = mix_rgb(crown_col, warm_white, hover_t * 0.06);
    }
    let mid_col = if cream {
        mix_rgb(base, Color32::from_rgb(218, 200, 178), 0.22)
    } else {
        mix_rgb(base, deep, 0.28)
    };
    let edge_col = if cream {
        mix_rgb(base, Color32::from_rgb(172, 150, 128), 0.44)
    } else {
        mix_rgb(base, deep, 0.65)
    };

    // 1. 球体底部保持悬浮纯净，不绘制多余接地椭圆阴影（浅底/深底与设置色卡均更利落）

    // 2. 悬停/大型悬浮球展开同色柔光晕（仅 >= 32px 大球启用展开环，29px 设置卡片与顶栏徽章零多余外圈）
    let show_open_halo = is_open && size >= 32.0;
    if hover_t > 0.02 || show_open_halo {
        let glow_alpha = if show_open_halo {
            0.30 * alpha
        } else {
            0.22 * hover_t * alpha
        };
        let halo_col = if light {
            Color32::from_rgb(255, 252, 246)
        } else {
            crown_col
        };
        painter.circle_stroke(
            c,
            r + 1.8 * s,
            Stroke::new((1.5 * s).max(1.0), premul_rgba(halo_col, glow_alpha)),
        );
    }

    // 3. 顶点级平滑 3D 球面网格（64 段半相位圆周 + 1.1px 物理像素级透明羽化裙边，彻底消除 12/6 点尖刺与锯齿）
    let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
    let half_aa = (0.55 * px).min(r * 0.25);
    let r_core = (r - half_aa).max(1.0);
    let r_outer = r + half_aa;
    let light_anchor = c + Vec2::new(-0.26 * r, -0.30 * r);
    let shade_vertex = |pos: Pos2, radial_col: Color32| -> Color32 {
        let t_dir = (((pos.x - c.x) / r + (pos.y - c.y) / r) * 0.5).clamp(-1.0, 1.0);
        let tinted = if t_dir < 0.0 {
            mix_rgb(radial_col, warm_white, (-t_dir) * 0.04)
        } else if t_dir > 0.36 {
            let k = ((t_dir - 0.36) / (1.0 - 0.36)).clamp(0.0, 1.0);
            mix_rgb(radial_col, deep, k * if cream { 0.10 } else { 0.16 })
        } else {
            radial_col
        };
        premul_rgba(tinted, alpha)
    };
    {
        let n_seg = 64usize;
        let rings: [(f32, f32, Color32, bool); 7] = [
            (r_core * 0.20, 0.80, mix_rgb(crown_col, base_shaded, 0.50), true),
            (r_core * 0.40, 0.60, base_shaded, true),
            (
                r_core * 0.60,
                0.40,
                mix_rgb(base_shaded, mid_col, (0.60 - 0.40) / (0.78 - 0.40)),
                true,
            ),
            (r_core * 0.78, 0.22, mid_col, true),
            (r_core * 0.89, 0.11, mix_rgb(mid_col, edge_col, 0.50), true),
            (r_core, 0.00, edge_col, true),
            (r_outer, 0.00, edge_col, false),
        ];
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(light_anchor, shade_vertex(light_anchor, crown_col));
        for &(ring_r, anchor_pull, col, opaque) in &rings {
            let rc = c + (light_anchor - c) * anchor_pull;
            for i in 0..n_seg {
                let ang = ((i as f32 + 0.5) / n_seg as f32) * std::f32::consts::TAU;
                let pos = rc + Vec2::angled(ang) * ring_r;
                let vcol = if opaque {
                    shade_vertex(pos, col)
                } else {
                    Color32::TRANSPARENT
                };
                mesh.colored_vertex(pos, vcol);
            }
        }
        let ns = n_seg as u32;
        for i in 0..ns {
            let next = (i + 1) % ns;
            mesh.add_triangle(0, 1 + i, 1 + next);
        }
        let total_rings = rings.len() as u32;
        for ring_idx in 0..(total_rings - 1) {
            let base0 = 1 + ring_idx * ns;
            let base1 = 1 + (ring_idx + 1) * ns;
            for i in 0..ns {
                let next = (i + 1) % ns;
                let a = base0 + i;
                let b = base0 + next;
                let d = base1 + i;
                let e = base1 + next;
                mesh.add_triangle(a, b, e);
                mesh.add_triangle(a, e, d);
            }
        }
        painter.add(egui::Shape::mesh(mesh));

        let rim_col = if cream {
            Color32::from_rgb(162, 140, 118)
        } else {
            mix_rgb(deep, Color32::from_rgb(36, 32, 28), 0.28)
        };
        // epaint circle_stroke 默认采用 StrokeKind::Outside，向内微收 0.44px 使柔和轮廓贴合球缘不外溢毛边
        let r_rim = (r - (0.44 * px).min(0.45)).max(1.0);
        painter.circle_stroke(
            c,
            r_rim,
            Stroke::new(
                (0.74 * s).clamp(0.65, 0.92),
                premul_rgba(rim_col, if cream { 0.34 } else { 0.30 } * alpha),
            ),
        );
    }

    // 4. 左上克制半透明边缘微光弧（线性预乘纯白，中段峰值 0.20 并向两端平滑淡出）
    {
        let glint_r = (r - (1.15 * s).max(0.85 * px)).max(1.0);
        let glint_w = (0.65 * s).clamp(0.55, 0.85);
        let segs = 16usize;
        let a_start = std::f32::consts::PI * 1.02;
        let a_span = std::f32::consts::PI * (1.56 - 1.02);
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let tm = (t0 + t1) * 0.5;
            let seg_alpha = (std::f32::consts::PI * tm).sin() * 0.20 * alpha;
            let p0 = c + Vec2::angled(a_start + a_span * t0) * glint_r;
            let p1 = c + Vec2::angled(a_start + a_span * t1) * glint_r;
            painter.line_segment(
                [p0, p1],
                Stroke::new(glint_w, premul_rgba(Color32::WHITE, seg_alpha)),
            );
        }
    }

    // 5. 立体浮雕猫爪肉垫（四趾与三叶掌垫间距分明 + 柔和凹槽外廓 + 干净主肉垫，支持弹射旋转）
    let (cos_a, sin_a) = (spin_rad.cos(), spin_rad.sin());
    if draw_paw_relief {
        let pad_main = premul_rgba(
            if light {
                Color32::from_rgb(190, 108, 78)
            } else {
                Color32::from_rgb(255, 252, 246)
            },
            alpha,
        );
        let socket_base = if light {
            Color32::from_rgb(112, 66, 46)
        } else {
            mix_rgb(deep, Color32::from_rgb(46, 40, 34), 0.44)
        };
        let socket_col = premul_rgba(socket_base, 0.74 * alpha);
        let symbol = c + rot_v(Vec2::new(0.0, -0.55 * s), cos_a, sin_a);
        for (dx, dy, radius) in [
            (-7.5, -2.9, 2.40),
            (-2.68, -6.25, 2.56),
            (2.68, -6.25, 2.56),
            (7.5, -2.9, 2.40),
        ] {
            let toe = symbol + rot_v(Vec2::new(dx * s, dy * s), cos_a, sin_a);
            painter.circle_filled(
                toe + Vec2::new(0.0, 0.55 * s),
                (radius + 0.35) * s,
                socket_col,
            );
            painter.circle_filled(toe, radius * s, pad_main);
        }
        let palm = |dx, dy| symbol + rot_v(Vec2::new(dx * s, dy * s), cos_a, sin_a);
        for (dx, dy, radius) in [(0.0, 2.2, 3.75), (-2.65, 4.9, 2.95), (2.65, 4.9, 2.95)] {
            painter.circle_filled(
                palm(dx, dy) + Vec2::new(0.0, 0.6 * s),
                (radius + 0.4) * s,
                socket_col,
            );
        }
        for (dx, dy, radius) in [(0.0, 2.2, 3.75), (-2.65, 4.9, 2.95), (2.65, 4.9, 2.95)] {
            painter.circle_filled(palm(dx, dy), radius * s, pad_main);
        }
    }

    // 6. 飞行旋转纹理点与左上固定镜面高光点（避开左上趾垫且保持克制线性预乘透明度）
    if spin_rad.abs() > 0.01 {
        let orbit_col = premul_rgba(crown_col, 0.42 * alpha);
        for off in [Vec2::new(11.5 * s, 0.0), Vec2::new(-11.5 * s, 0.0)] {
            painter.circle_filled(c + rot_v(off, cos_a, sin_a), (1.3 * s).max(0.8), orbit_col);
        }
    }
    painter.circle_filled(
        c + Vec2::new(-9.6 * s, -9.8 * s),
        (1.10 * s).clamp(0.70, 1.45),
        premul_rgba(Color32::WHITE, 0.36 * alpha),
    );
    painter.circle_filled(
        c + Vec2::new(-6.4 * s, -12.1 * s),
        (0.60 * s).clamp(0.45, 0.85),
        premul_rgba(Color32::WHITE, 0.26 * alpha),
    );
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn paint_sphere_body(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    style: &PawCushionStyle,
    hover_t: f32,
    is_open: bool,
    alpha: f32,
    draw_paw_relief: bool,
) {
    paint_sphere_body_rotated(
        painter,
        center,
        size,
        style,
        hover_t,
        is_open,
        alpha,
        draw_paw_relief,
        0.0,
    );
}

/// 在用户配色的立体球状百宝球外框上按当前优先级事件切换清晰可辨的百宝袋图标（支持飞行旋转角），多事件共存时附加无数字小圆点。
#[allow(clippy::too_many_arguments)]
pub fn paint_treasure_bag_cushion(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    style: &PawCushionStyle,
    hover_t: f32,
    is_open: bool,
    alpha: f32,
    icon: PawBagIcon,
    show_dot: bool,
) {
    paint_treasure_bag_cushion_rotated(
        painter,
        center,
        size,
        style,
        hover_t,
        is_open,
        alpha,
        icon,
        show_dot,
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn paint_treasure_bag_cushion_rotated(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    style: &PawCushionStyle,
    hover_t: f32,
    is_open: bool,
    alpha: f32,
    icon: PawBagIcon,
    show_dot: bool,
    spin_rad: f32,
) {
    let is_idle_paw = icon == PawBagIcon::Paw;
    paint_sphere_body_rotated(
        painter,
        center,
        size,
        style,
        hover_t,
        is_open,
        alpha,
        is_idle_paw,
        spin_rad,
    );
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 || is_idle_paw {
        return;
    }

    let (cos_a, sin_a) = (spin_rad.cos(), spin_rad.sin());
    let rot = |dx: f32, dy: f32| rot_v(Vec2::new(dx, dy), cos_a, sin_a);
    let hover_t = hover_t.clamp(0.0, 1.0);
    let s = (size / 40.0).max(0.35);
    let c = center + Vec2::new(0.0, -1.1 * hover_t * s);
    let badge_r = 9.4 * s;
    let is_health = matches!(icon, PawBagIcon::Water | PawBagIcon::Sedentary);
    if is_health {
        paint_health_medallion(painter, c, badge_r * 1.24, icon, alpha, spin_rad);
    }

    let (badge_bg, badge_ring) = match icon {
        PawBagIcon::Calendar => (
            Color32::from_rgb(229, 115, 88),
            Color32::from_rgb(255, 250, 246),
        ),
        PawBagIcon::Water | PawBagIcon::Sedentary => event_icon_colors(icon),
        PawBagIcon::Mail => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(255, 251, 244),
        ),
        PawBagIcon::Care => (
            Color32::from_rgb(232, 98, 92),
            Color32::from_rgb(255, 246, 245),
        ),
        _ => event_icon_colors(icon),
    };

    if !is_health && icon.brand_image().is_none() {
        painter.circle_filled(c, badge_r, with_alpha_scaled(badge_bg, alpha));
        painter.circle_stroke(
            c,
            badge_r,
            Stroke::new((1.5 * s).max(1.0), with_alpha_scaled(badge_ring, alpha)),
        );
    }

    let white = Color32::from_rgba_unmultiplied(255, 255, 255, (250.0 * alpha) as u8);
    match icon {
        PawBagIcon::WeChat | PawBagIcon::Qq | PawBagIcon::WeCom | PawBagIcon::Feishu
        | PawBagIcon::DingTalk | PawBagIcon::TencentMeeting => {
            paint_brand_icon(painter, c, badge_r, icon, alpha, spin_rad);
        }
        PawBagIcon::Battery
        | PawBagIcon::Bluetooth
        | PawBagIcon::Volume
        | PawBagIcon::CapsLock
        | PawBagIcon::ImeSwitch
        | PawBagIcon::Microphone
        | PawBagIcon::Camera
        | PawBagIcon::Network
        | PawBagIcon::Power
        | PawBagIcon::Usb
        | PawBagIcon::Display
        | PawBagIcon::Focus
        | PawBagIcon::Ai
        | PawBagIcon::Weather
        | PawBagIcon::OffWork
        | PawBagIcon::Todo
        | PawBagIcon::Message => {
            paint_reminder_glyph(painter, c, badge_r, icon, white, spin_rad);
        }
        PawBagIcon::Calendar => {
            paint_rotated_box(
                painter,
                c,
                Vec2::new(0.0, 0.7 * s),
                Vec2::new(9.6 * s, 8.6 * s),
                2.0 * s,
                cos_a,
                sin_a,
                white,
            );
            painter.line_segment(
                [c + rot(-2.4 * s, -4.4 * s), c + rot(-2.4 * s, -2.4 * s)],
                Stroke::new((1.5 * s).max(1.0), white),
            );
            painter.line_segment(
                [c + rot(2.4 * s, -4.4 * s), c + rot(2.4 * s, -2.4 * s)],
                Stroke::new((1.5 * s).max(1.0), white),
            );
            painter.circle_filled(
                c + rot(0.0, 1.8 * s),
                (1.6 * s).max(1.0),
                with_alpha_scaled(badge_bg, alpha),
            );
        }
        PawBagIcon::Water | PawBagIcon::Sedentary => {}
        PawBagIcon::Mail => {
            paint_rotated_box(
                painter,
                c,
                Vec2::ZERO,
                Vec2::new(10.0 * s, 7.0 * s),
                1.5 * s,
                cos_a,
                sin_a,
                white,
            );
            let fold = with_alpha_scaled(badge_bg, alpha);
            painter.line_segment(
                [c + rot(-4.0 * s, -2.5 * s), c + rot(0.0, 0.8 * s)],
                Stroke::new((1.3 * s).max(0.9), fold),
            );
            painter.line_segment(
                [c + rot(4.0 * s, -2.5 * s), c + rot(0.0, 0.8 * s)],
                Stroke::new((1.3 * s).max(0.9), fold),
            );
        }
        PawBagIcon::Care => {
            painter.circle_filled(c + rot(-1.8 * s, -s), (2.2 * s).max(1.2), white);
            painter.circle_filled(c + rot(1.8 * s, -s), (2.2 * s).max(1.2), white);
            let tri = vec![
                c + rot(-3.9 * s, -0.2 * s),
                c + rot(3.9 * s, -0.2 * s),
                c + rot(0.0, 4.2 * s),
            ];
            painter.add(egui::Shape::convex_polygon(tri, white, Stroke::NONE));
        }
        PawBagIcon::Paw => {}
    }

    if show_dot {
        let dot_c = c + rot(11.6 * s, -11.6 * s);
        paint_notice_dot(painter, dot_c, s, alpha);
    }
}

/// 在百宝球外圈绘制长按进入弹弓蓄力的圆弧进度环或瞄准激活环。
pub fn paint_sphere_charge_ring(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    progress: f32,
    aiming: bool,
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.02 {
        return;
    }
    let s = (size / 40.0).max(0.35);
    let ring_r = 18.8 * s;
    let ring_col = with_alpha_scaled(if aiming { SAGE } else { CARAMEL }, 0.92 * alpha);
    if aiming {
        painter.circle_stroke(center, ring_r, Stroke::new((2.4 * s).max(1.4), ring_col));
        return;
    }
    let frac = progress.clamp(0.0, 1.0);
    if frac <= 0.01 {
        return;
    }
    let segs = 28usize;
    let count = ((segs as f32 * frac).round() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let pts: Vec<Pos2> = (0..=count)
        .map(|i| {
            let t = i as f32 / segs as f32;
            let ang = start + t * std::f32::consts::TAU;
            Pos2::new(center.x + ring_r * ang.cos(), center.y + ring_r * ang.sin())
        })
        .collect();
    painter.add(egui::Shape::line(
        pts,
        Stroke::new((2.3 * s).max(1.4), ring_col),
    ));
}
