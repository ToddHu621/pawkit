//! 品牌图标缓存、矢量导航图标、布艺猫爪软垫与语义事件徽章绘制。

use super::palettes::{
    active_desktop_skin, linear_premul, mix_rgb, paw_color_to_color32, set_active_paw_color,
    with_alpha_scaled, SettingsPalette,
};
use super::{
    CARAMEL, CARAMEL_LIGHT, CORAL_LIGHT, CORAL_WARN, SAGE, SAGE_LIGHT, SAPPHIRE, SAPPHIRE_LIGHT,
};
use crate::config::{PawColor, PawPreset};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::sync::{Arc, OnceLock};

/// 在指定中心绘制一枚精致的布偶猫肉垫小图标。
pub fn paint_paw_icon(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    painter.circle_filled(
        center + Vec2::new(0.0, 2.2 * scale),
        3.6 * scale,
        color,
    );
    for (dx, dy, r) in [
        (-4.2f32, -2.4f32, 1.7f32),
        (-1.5, -4.4, 1.8),
        (1.5, -4.4, 1.8),
        (4.2, -2.4, 1.7),
    ] {
        painter.circle_filled(center + Vec2::new(dx * scale, dy * scale), r * scale, color);
    }
}

// ==================== 品牌图标零重复解码缓存 ====================

struct DecodedBrandIcon {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

fn decoded_brand_icon() -> Option<&'static DecodedBrandIcon> {
    static ICON: OnceLock<Option<DecodedBrandIcon>> = OnceLock::new();
    ICON.get_or_init(|| {
        let ico: &[u8] = include_bytes!("../../../../../resources/pawkit.ico");
        if ico.len() < 22 {
            return None;
        }
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        let mut best: Option<DecodedBrandIcon> = None;
        for i in 0..count {
            let at = 6 + i * 16;
            if at + 16 > ico.len() {
                break;
            }
            let len =
                u32::from_le_bytes([ico[at + 8], ico[at + 9], ico[at + 10], ico[at + 11]]) as usize;
            let off = u32::from_le_bytes([ico[at + 12], ico[at + 13], ico[at + 14], ico[at + 15]])
                as usize;
            if off + len <= ico.len() && ico[off..off + len].starts_with(b"\x89PNG") {
                if let Ok(img) = image::load_from_memory(&ico[off..off + len]) {
                    let rgba = img.into_rgba8();
                    let (w, h) = rgba.dimensions();
                    if best.as_ref().is_none_or(|b| w > b.width) {
                        best = Some(DecodedBrandIcon {
                            rgba: rgba.into_raw(),
                            width: w,
                            height: h,
                        });
                    }
                }
            }
        }
        best
    })
    .as_ref()
}

/// 供主视口与独立设置视口共享的品牌窗口图标。
pub fn app_viewport_icon() -> Option<Arc<egui::IconData>> {
    static VIEWPORT_ICON: OnceLock<Option<Arc<egui::IconData>>> = OnceLock::new();
    VIEWPORT_ICON
        .get_or_init(|| {
            let d = decoded_brand_icon()?;
            Some(Arc::new(egui::IconData {
                rgba: d.rgba.clone(),
                width: d.width,
                height: d.height,
            }))
        })
        .clone()
}

/// 在 `egui::Context` 临时缓存中按需注册一张品牌圆角头像纹理。
pub fn brand_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let tex_id = egui::Id::new("peeko-brand-avatar-tex");
    if let Some(handle) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(tex_id)) {
        return Some(handle);
    }
    let d = decoded_brand_icon()?;
    let img = egui::ColorImage::from_rgba_unmultiplied(
        [d.width as usize, d.height as usize],
        &d.rgba,
    );
    let handle = ctx.load_texture("peeko-brand-avatar", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(tex_id, handle.clone()));
    Some(handle)
}

// ==================== 几何矢量导航图标与微缩场景插画 ====================

/// 绘制搜索放大镜图标。
pub fn paint_search_icon(painter: &egui::Painter, center: Pos2, color: Color32) {
    let c = center - Vec2::splat(1.2);
    painter.circle_stroke(c, 4.6, Stroke::new(1.5_f32, color));
    painter.line_segment(
        [c + Vec2::splat(3.3), c + Vec2::splat(6.6)],
        Stroke::new(1.7_f32, color),
    );
}

/// 绘制设置侧边栏五大导航页签的精雕 2px 网格矢量图标（1.45px 圆润线框美学）。
pub fn paint_nav_icon(painter: &egui::Painter, tab_idx: usize, center: Pos2, color: Color32) {
    let sw = 1.45_f32;
    let s = Stroke::new(sw, color);
    let wash = linear_premul(color, 0.14);
    match tab_idx {
        0 => {
            // 0: 桌宠 —— 灵动布偶猫脸剪影（双尖耳连贯圆颊 + 柔调内衬 + 双眸）
            let mut face = Vec::with_capacity(20);
            face.push(center + Vec2::new(-5.8, -1.6));
            face.push(center + Vec2::new(-5.4, -6.4));
            face.push(center + Vec2::new(-2.0, -4.2));
            face.push(center + Vec2::new(2.0, -4.2));
            face.push(center + Vec2::new(5.4, -6.4));
            face.push(center + Vec2::new(5.8, -1.6));
            for i in 0..=10 {
                let a = (i as f32 / 10.0) * std::f32::consts::PI;
                face.push(center + Vec2::new(6.0 * a.cos(), 0.8 + 5.2 * a.sin()));
            }
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-5.2, -1.2),
                    center + Vec2::new(5.2, -1.2),
                    center + Vec2::new(4.8, 3.8),
                    center + Vec2::new(0.0, 5.6),
                    center + Vec2::new(-4.8, 3.8),
                ],
                wash,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(face, s));
            for dx in [-2.2_f32, 2.2] {
                painter.circle_filled(center + Vec2::new(dx, 0.6), 1.05, color);
            }
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-1.0, 2.3),
                    center + Vec2::new(1.0, 2.3),
                    center + Vec2::new(0.0, 3.3),
                ],
                color,
                Stroke::NONE,
            ));
        }
        1 => {
            // 1: 健康与提醒 —— 精雕番茄计时表（顶冠按柄 + 斜侧键 + 双针表盘）
            let dial_c = center + Vec2::new(0.0, 1.0);
            let r = 5.6;
            painter.circle_filled(dial_c, r - 0.5, wash);
            painter.circle_stroke(dial_c, r, s);
            painter.line_segment(
                [Pos2::new(center.x - 2.1, dial_c.y - r - 2.1), Pos2::new(center.x + 2.1, dial_c.y - r - 2.1)],
                Stroke::new(1.5_f32, color),
            );
            painter.line_segment(
                [Pos2::new(center.x, dial_c.y - r - 2.0), Pos2::new(center.x, dial_c.y - r)],
                Stroke::new(1.35_f32, color),
            );
            let side_dir = Vec2::new(0.707, -0.707);
            painter.line_segment(
                [dial_c + side_dir * (r + 0.2), dial_c + side_dir * (r + 2.0)],
                Stroke::new(1.4_f32, color),
            );
            painter.add(egui::Shape::line(
                vec![
                    dial_c + Vec2::new(0.0, -3.2),
                    dial_c,
                    dial_c + Vec2::new(2.5, 1.4),
                ],
                Stroke::new(1.45_f32, color),
            ));
        }
        2 => {
            // 2: 养宠与天气 —— 连贯晴云轮廓 + 暖阳星芒（零碎圆块粘连）
            let sun_c = center + Vec2::new(3.0, -3.0);
            let sun_r = 2.4;
            let sun_arc: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = -2.55 + (i as f32 / 10.0) * 3.35;
                    sun_c + Vec2::new(sun_r * a.cos(), sun_r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(sun_arc, Stroke::new(1.3_f32, color)));
            for deg in [-90.0_f32, -45.0, 0.0] {
                let a = deg.to_radians();
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment(
                    [sun_c + d * 3.4, sun_c + d * 4.7],
                    Stroke::new(1.25_f32, color),
                );
            }
            let mut cloud = Vec::with_capacity(28);
            let push_arc = |pts: &mut Vec<Pos2>, c: Pos2, r: f32, a0: f32, a1: f32, n: usize| {
                for i in 0..=n {
                    let a = a0 + (a1 - a0) * (i as f32 / n as f32);
                    pts.push(c + Vec2::new(r * a.cos(), r * a.sin()));
                }
            };
            push_arc(&mut cloud, center + Vec2::new(-3.4, 2.2), 2.3, std::f32::consts::FRAC_PI_2, -1.15, 7);
            push_arc(&mut cloud, center + Vec2::new(-0.4, 0.6), 3.1, -2.55, -0.35, 9);
            push_arc(&mut cloud, center + Vec2::new(2.9, 2.4), 2.1, -1.25, std::f32::consts::FRAC_PI_2, 7);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-5.0, 4.2),
                    center + Vec2::new(-3.8, 0.2),
                    center + Vec2::new(0.4, -1.6),
                    center + Vec2::new(4.4, 1.0),
                    center + Vec2::new(4.6, 4.2),
                ],
                wash,
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(cloud, s));
        }
        3 => {
            // 3: 办公工具 —— 模块化 2×2 百宝工具矩阵
            let cell = Vec2::splat(5.4);
            let tl = Rect::from_center_size(center + Vec2::new(-3.5, -3.5), cell);
            let tr = Rect::from_center_size(center + Vec2::new(3.5, -3.5), cell);
            let bl = Rect::from_center_size(center + Vec2::new(-3.5, 3.5), cell);
            let br = Rect::from_center_size(center + Vec2::new(3.5, 3.5), cell);
            painter.rect_stroke(tl, 1.5, s, StrokeKind::Inside);
            painter.rect_filled(tr, 1.6, wash);
            painter.rect_stroke(tr, 1.6, s, StrokeKind::Inside);
            painter.rect_stroke(bl, 1.5, s, StrokeKind::Inside);
            painter.rect_stroke(br, 1.5, s, StrokeKind::Inside);
            painter.circle_filled(tr.center(), 1.0, color);
        }
        5 => {
            // 5: 外观与皮肤 —— 精致调色盘轮廓 + 三枚色点（区别于通用设置的双滑杆）
            let r = 6.0;
            let mut contour = Vec::with_capacity(28);
            for i in 0..=24 {
                let a = (i as f32 / 24.0) * std::f32::consts::TAU;
                // 右下角微内收形成画板拇指缺口
                let notch = if (0.35..1.45).contains(&a) {
                    let t = ((a - 0.35) / 1.10 * std::f32::consts::PI).sin();
                    1.0 - 0.28 * t
                } else {
                    1.0
                };
                contour.push(center + Vec2::new(r * notch * a.cos(), r * notch * a.sin()));
            }
            painter.circle_filled(center, r - 0.8, wash);
            painter.add(egui::Shape::closed_line(contour, s));
            for (dx, dy) in [(-2.3_f32, -1.8), (0.7, -2.7), (2.9, -0.8), (-2.1, 1.8)] {
                painter.circle_filled(center + Vec2::new(dx, dy), 1.05, color);
            }
        }
        _ => {
            // 4: 通用与系统 —— 镂空圆环双轨调音滑杆（轨道在旋钮边缘干净断开）
            let left_x = center.x - 6.6;
            let right_x = center.x + 6.6;
            let kr = 2.15;
            for (dy, kx) in [(-3.4_f32, center.x - 2.1), (3.4, center.x + 2.2)] {
                let y = center.y + dy;
                if kx - kr > left_x + 0.4 {
                    painter.line_segment(
                        [Pos2::new(left_x, y), Pos2::new(kx - kr, y)],
                        s,
                    );
                }
                if right_x > kx + kr + 0.4 {
                    painter.line_segment(
                        [Pos2::new(kx + kr, y), Pos2::new(right_x, y)],
                        Stroke::new(1.3_f32, color.gamma_multiply(0.78)),
                    );
                }
                painter.circle_filled(Pos2::new(kx, y), kr - 0.3, wash);
                painter.circle_stroke(Pos2::new(kx, y), kr, s);
            }
        }
    }
}

/// 绘制「桌面陪伴形态」三选一卡片中的微缩屏幕示意图（0=完整小窝，1=精简栖息，2=贴边探头）。
pub fn paint_mode_illustration(
    painter: &egui::Painter,
    rect: Rect,
    mode_idx: usize,
    selected: bool,
    pal: &SettingsPalette,
) {
    let screen = rect.shrink2(Vec2::new(6.0, 4.0));
    painter.rect_filled(screen, 7.0, pal.subtle_bg);
    painter.rect_stroke(
        screen,
        7.0,
        Stroke::new(
            1.0_f32,
            if selected {
                pal.caramel.gamma_multiply(0.7)
            } else {
                pal.border
            },
        ),
        StrokeKind::Inside,
    );
    // 微缩任务栏底线
    let bar = Rect::from_min_max(
        Pos2::new(screen.left() + 4.0, screen.bottom() - 5.0),
        Pos2::new(screen.right() - 4.0, screen.bottom() - 2.5),
    );
    painter.rect_filled(bar, 1.2, pal.border);

    let cat_col = if selected { pal.caramel } else { pal.muted };
    match mode_idx {
        0 => {
            // 完整温馨小窝：猫窝 + 猫咪 + 饭碗 + 水杯 + 绿毛线球
            let y = screen.bottom() - 11.0;
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(screen.center().x - 20.0, y + 2.0), Vec2::new(16.0, 7.0)),
                3.5,
                pal.caramel.gamma_multiply(0.45),
            );
            paint_paw_icon(painter, Pos2::new(screen.center().x - 2.0, y - 2.0), 0.85, cat_col);
            painter.circle_filled(Pos2::new(screen.center().x + 13.0, y + 2.0), 3.4, pal.sapphire);
            painter.circle_filled(Pos2::new(screen.center().x + 23.0, y + 2.0), 3.6, pal.sage);
        }
        1 => {
            // 工位精简栖息：单只猫咪端坐在屏幕右下角
            let p = Pos2::new(screen.right() - 18.0, screen.bottom() - 13.0);
            paint_paw_icon(painter, p, 0.95, cat_col);
        }
        _ => {
            // 贴边探头陪伴：从屏幕右边框侧身探出小脑袋
            let c = Pos2::new(screen.right() - 4.5, screen.center().y + 1.0);
            painter.circle_filled(c, 6.8, cat_col);
            painter.circle_filled(c + Vec2::new(-3.2, -5.8), 2.4, cat_col);
            painter.circle_filled(c + Vec2::new(0.8, -6.2), 2.2, cat_col);
            painter.circle_filled(c + Vec2::new(-2.8, -0.8), 1.3, pal.card_bg);
        }
    }
}

// ==================== 猫爪软垫布艺样式与百宝袋语义事件图标 ====================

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
        (38.0 * ui_scale.min(1.12)).clamp(34.0, 42.0)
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
fn rot_v(v: Vec2, cos_a: f32, sin_a: f32) -> Vec2 {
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

fn paint_rotated_box(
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

    // 3. 顶点级平滑 3D 球面网格（48 段圆周直达 r + 克制方向明暗 + 单圈精致同色轮廓，小尺寸清晰利落零白边）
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
        let n_seg = 48usize;
        let rings: [(f32, f32, Color32); 6] = [
            (r * 0.20, 0.80, mix_rgb(crown_col, base_shaded, 0.50)),
            (r * 0.40, 0.60, base_shaded),
            (
                r * 0.60,
                0.40,
                mix_rgb(base_shaded, mid_col, (0.60 - 0.40) / (0.78 - 0.40)),
            ),
            (r * 0.78, 0.22, mid_col),
            (r * 0.89, 0.11, mix_rgb(mid_col, edge_col, 0.50)),
            (r, 0.00, edge_col),
        ];
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(light_anchor, shade_vertex(light_anchor, crown_col));
        for &(ring_r, anchor_pull, col) in &rings {
            let rc = c + (light_anchor - c) * anchor_pull;
            for i in 0..n_seg {
                let ang = (i as f32 / n_seg as f32) * std::f32::consts::TAU;
                let pos = rc + Vec2::angled(ang) * ring_r;
                mesh.colored_vertex(pos, shade_vertex(pos, col));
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
        painter.circle_stroke(
            c,
            r,
            Stroke::new(
                (0.85 * s).clamp(0.70, 1.05),
                premul_rgba(rim_col, if cream { 0.72 } else { 0.62 } * alpha),
            ),
        );
    }

    // 4. 左上克制半透明边缘微光弧（线性预乘纯白，中段峰值 0.20 并向两端平滑淡出）
    {
        let glint_r = (r - 0.95 * s).max(1.0);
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

/// 百宝袋入口当前呈现的事件图标类型（空闲时为 `Paw`，有可靠事件时切为高辨识度对应图标）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PawBagIcon {
    #[default]
    Paw,
    WeChat,
    Qq,
    WeCom,
    Feishu,
    DingTalk,
    Message,
    Calendar,
    TencentMeeting,
    Todo,
    Battery,
    Bluetooth,
    Volume,
    CapsLock,
    ImeSwitch,
    Microphone,
    Camera,
    Network,
    Power,
    Usb,
    Display,
    Focus,
    Ai,
    Weather,
    OffWork,
    Water,
    Sedentary,
    Mail,
    Care,
}

impl PawBagIcon {
    pub fn safe_label(self) -> &'static str {
        match self {
            Self::Paw => "猫爪百宝袋",
            Self::WeChat => "微信有新提醒",
            Self::Qq => "QQ有新提醒",
            Self::WeCom => "企业微信有新提醒",
            Self::Feishu => "飞书有新提醒",
            Self::DingTalk => "钉钉有新提醒",
            Self::Calendar => "日程即将开始",
            Self::TencentMeeting => "腾讯会议提醒",
            Self::Todo => "待办提醒",
            Self::Message => "新消息",
            Self::Battery => "外设低电量",
            Self::Bluetooth => "蓝牙连接状态",
            Self::Volume => "系统音量",
            Self::CapsLock => "大写锁定",
            Self::ImeSwitch => "输入法切换",
            Self::Microphone => "麦克风使用中",
            Self::Camera => "摄像头使用中",
            Self::Network => "网络连接状态",
            Self::Power => "电源与电量状态",
            Self::Usb => "外部存储设备",
            Self::Display => "外接显示器状态",
            Self::Focus => "专注计时提醒",
            Self::Ai => "AI 任务与额度提醒",
            Self::Weather => "天气关怀",
            Self::OffWork => "下班提醒",
            Self::Water => "饮水提醒",
            Self::Sedentary => "久坐伸展提醒",
            Self::Mail => "邮箱新验证码",
            Self::Care => "养宠护理提醒",
        }
    }
}

impl From<crate::assist::MessengerClient> for PawBagIcon {
    fn from(client: crate::assist::MessengerClient) -> Self {
        use crate::assist::MessengerClient::*;
        match client {
            WeChat => Self::WeChat,
            Qq => Self::Qq,
            WeCom => Self::WeCom,
            Feishu => Self::Feishu,
            DingTalk => Self::DingTalk,
        }
    }
}

impl From<crate::assist::calendar::MeetingProvider> for PawBagIcon {
    fn from(provider: crate::assist::calendar::MeetingProvider) -> Self {
        match provider {
            crate::assist::calendar::MeetingProvider::General => Self::Calendar,
            crate::assist::calendar::MeetingProvider::TencentMeeting => Self::TencentMeeting,
        }
    }
}

enum BrandImage {
    Raster(&'static [u8]),
    Svg(&'static [u8]),
}

impl PawBagIcon {
    fn brand_image(self) -> Option<(&'static str, BrandImage)> {
        Some(match self {
            Self::Qq => ("peeko-qq-client-icon", BrandImage::Raster(include_bytes!("../../../../../resources/reminder-icons/qq.png"))),
            Self::WeChat => ("peeko-wechat-client-icon", BrandImage::Raster(include_bytes!("../../../../../resources/reminder-icons/wechat.png"))),
            Self::WeCom => ("peeko-wecom-client-icon", BrandImage::Raster(include_bytes!("../../../../../resources/reminder-icons/wecom.png"))),
            Self::DingTalk => ("peeko-dingtalk-client-icon", BrandImage::Raster(include_bytes!("../../../../../resources/reminder-icons/dingtalk.png"))),
            Self::Feishu => ("peeko-feishu-client-icon", BrandImage::Svg(include_bytes!("../../../../../resources/reminder-icons/feishu.svg"))),
            Self::TencentMeeting => ("peeko-tencent-meeting-client-icon", BrandImage::Raster(include_bytes!("../../../../../resources/reminder-icons/tencent-meeting.png"))),
            _ => return None,
        })
    }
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
            painter.circle_filled(c + rot(-1.8 * s, -1.0 * s), (2.2 * s).max(1.2), white);
            painter.circle_filled(c + rot(1.8 * s, -1.0 * s), (2.2 * s).max(1.2), white);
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

/// 返回各类消息/提醒事件的 `(主强调色, 浅底衬色)`，供百宝袋图标、灵动横幅与提醒卡片统一着色。
pub fn event_icon_colors(icon: PawBagIcon) -> (Color32, Color32) {
    match icon {
        PawBagIcon::WeChat => (
            Color32::from_rgb(7, 193, 96),
            Color32::from_rgb(234, 250, 241),
        ),
        PawBagIcon::Qq => (
            Color32::from_rgb(30, 136, 229),
            Color32::from_rgb(236, 245, 255),
        ),
        PawBagIcon::WeCom => (
            Color32::from_rgb(46, 124, 246),
            Color32::from_rgb(236, 243, 255),
        ),
        PawBagIcon::Feishu => (
            Color32::from_rgb(0, 184, 169),
            Color32::from_rgb(232, 250, 248),
        ),
        PawBagIcon::DingTalk => (
            Color32::from_rgb(0, 137, 255),
            Color32::from_rgb(234, 245, 255),
        ),
        PawBagIcon::Calendar => (
            Color32::from_rgb(224, 98, 76),
            Color32::from_rgb(254, 239, 236),
        ),
        PawBagIcon::Water => (
            Color32::from_rgb(45, 106, 145),
            Color32::from_rgb(226, 241, 247),
        ),
        PawBagIcon::Sedentary => (
            Color32::from_rgb(62, 111, 81),
            Color32::from_rgb(231, 241, 226),
        ),
        PawBagIcon::Mail => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(254, 244, 230),
        ),
        PawBagIcon::Care => (
            Color32::from_rgb(232, 98, 92),
            Color32::from_rgb(255, 239, 238),
        ),
        PawBagIcon::TencentMeeting => (Color32::from_rgb(0, 108, 255), SAPPHIRE_LIGHT),
        PawBagIcon::Todo => (SAGE, SAGE_LIGHT),
        PawBagIcon::Message => (SAGE, SAGE_LIGHT),
        PawBagIcon::Battery => (CORAL_WARN, CORAL_LIGHT),
        PawBagIcon::Bluetooth | PawBagIcon::Volume => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::CapsLock => (CARAMEL, CARAMEL_LIGHT),
        PawBagIcon::ImeSwitch => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Microphone => (Color32::from_rgb(245, 132, 16), CARAMEL_LIGHT),
        PawBagIcon::Camera => (SAGE, SAGE_LIGHT),
        PawBagIcon::Network => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Power => (SAGE, SAGE_LIGHT),
        PawBagIcon::Usb => (CARAMEL, CARAMEL_LIGHT),
        PawBagIcon::Display => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::Focus => (Color32::from_rgb(138, 91, 181), Color32::from_rgb(246, 237, 255)),
        PawBagIcon::Ai => (Color32::from_rgb(112, 92, 240), Color32::from_rgb(240, 237, 255)),
        PawBagIcon::Weather => (SAPPHIRE, SAPPHIRE_LIGHT),
        PawBagIcon::OffWork => (SAGE, SAGE_LIGHT),
        PawBagIcon::Paw => (CARAMEL, CARAMEL_LIGHT),
    }
}

/// 方向 1（灵动岛极简风）语义图标配色：返回 `(主色, 辅色/高光)`，随深浅皮肤自动适配明暗对比度。
fn semantic_glyph_palette(icon: PawBagIcon, is_dark: bool) -> (Color32, Color32) {
    match (icon, is_dark) {
        (PawBagIcon::Sedentary, true) => (
            Color32::from_rgb(0xF0, 0xC4, 0x6C),
            Color32::from_rgb(0xFB, 0xE2, 0xA8),
        ),
        (PawBagIcon::Sedentary, false) => (
            Color32::from_rgb(0xB8, 0x76, 0x14),
            Color32::from_rgb(0xD9, 0x98, 0x2E),
        ),
        (PawBagIcon::Water, true) => (
            Color32::from_rgb(56, 189, 248),
            Color32::from_rgb(224, 242, 254),
        ),
        (PawBagIcon::Water, false) => (
            Color32::from_rgb(2, 132, 199),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Focus, true) | (PawBagIcon::Ai, true) => (
            Color32::from_rgb(192, 132, 252),
            Color32::from_rgb(233, 213, 255),
        ),
        (PawBagIcon::Focus, false) | (PawBagIcon::Ai, false) => (
            Color32::from_rgb(126, 34, 206),
            Color32::from_rgb(192, 132, 252),
        ),
        (PawBagIcon::Calendar, true) => (
            Color32::from_rgb(251, 113, 133),
            Color32::from_rgb(255, 241, 242),
        ),
        (PawBagIcon::Calendar, false) => (
            Color32::from_rgb(225, 29, 72),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Mail, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(24, 26, 32),
        ),
        (PawBagIcon::Mail, false) => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(255, 251, 235),
        ),
        (PawBagIcon::Care, true) => (
            Color32::from_rgb(251, 146, 138),
            Color32::from_rgb(255, 228, 230),
        ),
        (PawBagIcon::Care, false) => (
            Color32::from_rgb(225, 72, 72),
            Color32::from_rgb(255, 228, 230),
        ),
        (PawBagIcon::Weather, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::Weather, false) => (
            Color32::from_rgb(234, 150, 12),
            Color32::from_rgb(37, 99, 235),
        ),
        (PawBagIcon::OffWork, true) => (
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(20, 24, 30),
        ),
        (PawBagIcon::OffWork, false) => (
            Color32::from_rgb(5, 150, 105),
            Color32::from_rgb(255, 255, 255),
        ),
        (PawBagIcon::Todo, true) => (
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(16, 46, 36),
        ),
        (PawBagIcon::Todo, false) => (
            Color32::from_rgb(16, 138, 92),
            Color32::from_rgb(236, 253, 245),
        ),
        (PawBagIcon::Battery, true) => (
            Color32::from_rgb(248, 113, 113),
            Color32::from_rgb(254, 202, 202),
        ),
        (PawBagIcon::Battery, false) => (
            Color32::from_rgb(220, 38, 38),
            Color32::from_rgb(252, 165, 165),
        ),
        (PawBagIcon::Bluetooth | PawBagIcon::Volume, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::Bluetooth | PawBagIcon::Volume, false) => (
            Color32::from_rgb(37, 99, 235),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::CapsLock, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(253, 230, 138),
        ),
        (PawBagIcon::CapsLock, false) => (
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(245, 158, 11),
        ),
        (PawBagIcon::ImeSwitch, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::ImeSwitch, false) => (
            Color32::from_rgb(29, 101, 193),
            Color32::from_rgb(147, 197, 253),
        ),
        (PawBagIcon::Microphone, true) => (
            Color32::from_rgb(255, 159, 28),
            Color32::from_rgb(255, 214, 153),
        ),
        (PawBagIcon::Microphone, false) => (
            Color32::from_rgb(220, 104, 12),
            Color32::from_rgb(251, 146, 60),
        ),
        (PawBagIcon::Camera, true) => (
            Color32::from_rgb(74, 222, 128),
            Color32::from_rgb(187, 247, 208),
        ),
        (PawBagIcon::Camera, false) => (
            Color32::from_rgb(22, 163, 74),
            Color32::from_rgb(74, 222, 128),
        ),
        (PawBagIcon::Network, true) => (
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(191, 219, 254),
        ),
        (PawBagIcon::Network, false) => (
            Color32::from_rgb(29, 101, 193),
            Color32::from_rgb(96, 165, 250),
        ),
        (PawBagIcon::Power, true) => (
            Color32::from_rgb(74, 222, 128),
            Color32::from_rgb(187, 247, 208),
        ),
        (PawBagIcon::Power, false) => (
            Color32::from_rgb(22, 148, 86),
            Color32::from_rgb(74, 222, 128),
        ),
        (PawBagIcon::Usb, true) => (
            Color32::from_rgb(245, 180, 96),
            Color32::from_rgb(253, 224, 171),
        ),
        (PawBagIcon::Usb, false) => (
            Color32::from_rgb(184, 106, 28),
            Color32::from_rgb(245, 180, 96),
        ),
        (PawBagIcon::Display, true) => (
            Color32::from_rgb(125, 211, 252),
            Color32::from_rgb(186, 230, 253),
        ),
        (PawBagIcon::Display, false) => (
            Color32::from_rgb(24, 114, 184),
            Color32::from_rgb(96, 165, 250),
        ),
        (PawBagIcon::Message, true) => (
            Color32::from_rgb(110, 231, 183),
            Color32::from_rgb(167, 243, 208),
        ),
        (PawBagIcon::Message, false) => (
            Color32::from_rgb(22, 134, 86),
            Color32::from_rgb(48, 168, 114),
        ),
        (_, true) => (
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(253, 230, 138),
        ),
        (_, false) => (
            Color32::from_rgb(194, 120, 52),
            Color32::from_rgb(245, 158, 11),
        ),
    }
}

/// 绘制与久坐页一致的侧面人体工学办公转椅（靠背、坐垫、扶手、气压杆、底座与双滚轮），支持任意旋转与深浅配色。
fn paint_ergonomic_chair_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    ink: Color32,
    _highlight: Color32,
    angle: f32,
) {
    let k = (radius / 15.2).max(0.15);
    let (sin, cos) = angle.sin_cos();
    let pt = |dx: f32, dy: f32| center + rot_v(Vec2::new(dx * k, dy * k), cos, sin);
    let bar = |a: (f32, f32), b: (f32, f32), w: f32| {
        let pa = pt(a.0, a.1);
        let pb = pt(b.0, b.1);
        let sw = (w * k).max(1.0);
        painter.line_segment([pa, pb], Stroke::new(sw, ink));
        painter.circle_filled(pa, sw * 0.5, ink);
        painter.circle_filled(pb, sw * 0.5, ink);
    };
    bar((-9.0, -13.0), (-7.0, 0.5), 5.0);
    bar((-7.0, 2.0), (8.5, 2.0), 4.6);
    bar((-4.0, -4.5), (5.0, -4.5), 2.2);
    bar((3.5, -4.5), (3.5, 0.0), 2.2);
    bar((0.5, 4.0), (0.5, 10.0), 2.6);
    bar((-9.0, 11.0), (10.0, 11.0), 2.4);
    for dx in [-9.0_f32, 10.0] {
        painter.circle_filled(pt(dx, 14.0), (2.0 * k).max(1.0), ink);
    }
}

/// 绘制通透流线水滴与弧形镜面高光。
fn paint_water_droplet_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    ink: Color32,
    highlight: Color32,
    angle: f32,
) {
    let (sin, cos) = angle.sin_cos();
    let point = |x: f32, y: f32| center + rot_v(Vec2::new(x, y) * radius, cos, sin);
    let tip = point(0.0, -0.80);
    let base = point(0.0, 0.78);
    let bezier = |a: Pos2, b: Pos2, c: Pos2, d: Pos2, t: f32| {
        let u = 1.0 - t;
        (a.to_vec2() * u.powi(3)
            + b.to_vec2() * (3.0 * u * u * t)
            + c.to_vec2() * (3.0 * u * t * t)
            + d.to_vec2() * t.powi(3))
        .to_pos2()
    };
    let mut outline = Vec::with_capacity(24);
    for n in 0..12 {
        outline.push(bezier(
            tip,
            point(0.18, -0.52),
            point(0.92, 0.56),
            base,
            n as f32 / 12.0,
        ));
    }
    for n in 0..12 {
        outline.push(bezier(
            base,
            point(-0.92, 0.56),
            point(-0.18, -0.52),
            tip,
            n as f32 / 12.0,
        ));
    }
    painter.add(egui::Shape::convex_polygon(outline, ink, Stroke::NONE));
    let glint = Stroke::new((radius * 0.12).max(0.85), highlight);
    painter.add(egui::Shape::line(
        vec![
            point(-0.26, 0.02),
            point(-0.34, 0.24),
            point(-0.22, 0.42),
        ],
        glint,
    ));
}

fn paint_health_medallion(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    angle: f32,
) {
    let (ink, surface) = event_icon_colors(icon);
    let outline = ink;
    let ink = with_alpha_scaled(ink, alpha);
    let light = with_alpha_scaled(Color32::WHITE, 0.86 * alpha);

    painter.circle_filled(center, radius, with_alpha_scaled(surface, alpha));
    painter.circle_stroke(
        center,
        radius,
        Stroke::new((radius * 0.065).max(0.55), with_alpha_scaled(outline, alpha)),
    );
    if icon == PawBagIcon::Water {
        paint_water_droplet_glyph(painter, center, radius * 0.78, ink, light, angle);
    } else {
        paint_ergonomic_chair_glyph(painter, center, radius * 0.72, ink, light, angle);
    }
}

/// 清除与外缘或透明边缘连通的浅白卡片背景（保留内部被轮廓包围的白色主体，例如企鹅肚皮与双眼），
/// 并对 1px 抗锯齿交界像素执行无白边透明羽化。
fn strip_edge_connected_light_bg(rgba: &mut [u8], w: usize, h: usize) {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let is_light_bg = |px: &[u8]| -> bool {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        if a <= 24 {
            return true;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        max_c - min_c <= 22 && min_c >= 225
    };

    let orig = rgba.to_vec();
    let total = w * h;
    let mut visited = vec![false; total];
    let mut queue = std::collections::VecDeque::with_capacity(w * 2 + h * 2);

    let try_seed = |x: usize, y: usize, visited: &mut [bool], queue: &mut std::collections::VecDeque<(usize, usize)>| {
        let idx = y * w + x;
        if !visited[idx] && is_light_bg(&orig[idx * 4..idx * 4 + 4]) {
            visited[idx] = true;
            queue.push_back((x, y));
        }
    };
    for x in 0..w {
        try_seed(x, 0, &mut visited, &mut queue);
        if h > 1 {
            try_seed(x, h - 1, &mut visited, &mut queue);
        }
    }
    for y in 1..h.saturating_sub(1) {
        try_seed(0, y, &mut visited, &mut queue);
        if w > 1 {
            try_seed(w - 1, y, &mut visited, &mut queue);
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if !visited[nidx] && is_light_bg(&orig[nidx * 4..nidx * 4 + 4]) {
                visited[nidx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    for (idx, &is_bg) in visited.iter().enumerate() {
        if is_bg {
            let off = idx * 4;
            rgba[off] = 0;
            rgba[off + 1] = 0;
            rgba[off + 2] = 0;
            rgba[off + 3] = 0;
        }
    }

    // 标记与外部背景直接四邻接的 1px 轮廓交界像素
    let mut is_boundary = vec![false; total];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if visited[idx] {
                continue;
            }
            let touches_bg = (x > 0 && visited[idx - 1])
                || (x + 1 < w && visited[idx + 1])
                || (y > 0 && visited[idx - w])
                || (y + 1 < h && visited[idx + w]);
            if touches_bg {
                is_boundary[idx] = true;
            }
        }
    }

    // 对 1px 抗锯齿交界像素基于局部前景色与背景色执行去白边反混合
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !is_boundary[idx] {
                continue;
            }
            let off = idx * 4;
            let orig_a = orig[off + 3];
            if orig_a == 0 {
                continue;
            }
            let (mut br, mut bg, mut bb, mut bc) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            let (mut fr, mut fg, mut fb, mut fc) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for dy in -1_isize..=1 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= h as isize {
                    continue;
                }
                for dx in -1_isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= w as isize {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    let noff = nidx * 4;
                    let na = orig[noff + 3];
                    if na < 200 {
                        continue;
                    }
                    if visited[nidx] {
                        br += orig[noff] as f32;
                        bg += orig[noff + 1] as f32;
                        bb += orig[noff + 2] as f32;
                        bc += 1.0;
                    } else if !is_boundary[nidx] {
                        fr += orig[noff] as f32;
                        fg += orig[noff + 1] as f32;
                        fb += orig[noff + 2] as f32;
                        fc += 1.0;
                    }
                }
            }
            let (bg_r, bg_g, bg_b) = if bc > 0.0 {
                (br / bc, bg / bc, bb / bc)
            } else {
                (250.0, 250.0, 250.0)
            };
            let (r, g, b) = (orig[off] as f32, orig[off + 1] as f32, orig[off + 2] as f32);
            let mut handled = false;
            if fc > 0.0 {
                let (fg_r, fg_g, fg_b) = (fr / fc, fg / fc, fb / fc);
                let (dr, dg, db) = (fg_r - bg_r, fg_g - bg_g, fg_b - bg_b);
                let norm_sq = dr * dr + dg * dg + db * db;
                if norm_sq >= 400.0 {
                    let t = (((r - bg_r) * dr + (g - bg_g) * dg + (b - bg_b) * db) / norm_sq)
                        .clamp(0.0, 1.0);
                    let (pr, pg, pb) = (bg_r + dr * t, bg_g + dg * t, bg_b + db * t);
                    let err_sq = (r - pr) * (r - pr) + (g - pg) * (g - pg) + (b - pb) * (b - pb);
                    if err_sq <= 36.0 * 36.0 {
                        handled = true;
                        if t < 0.03 {
                            rgba[off] = 0;
                            rgba[off + 1] = 0;
                            rgba[off + 2] = 0;
                            rgba[off + 3] = 0;
                        } else if t < 0.96 {
                            rgba[off] = fg_r.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 1] = fg_g.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 2] = fg_b.round().clamp(0.0, 255.0) as u8;
                            rgba[off + 3] = (orig_a as f32 * t).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
            if !handled {
                let min_c = orig[off].min(orig[off + 1]).min(orig[off + 2]);
                let max_c = orig[off].max(orig[off + 1]).max(orig[off + 2]);
                if fc == 0.0 || (min_c >= 180 && max_c - min_c <= 42) {
                    let a_min = ((bg_r - r) / bg_r.max(1.0))
                        .max((bg_g - g) / bg_g.max(1.0))
                        .max((bg_b - b) / bg_b.max(1.0))
                        .clamp(0.0, 1.0);
                    if a_min < 0.03 {
                        rgba[off] = 0;
                        rgba[off + 1] = 0;
                        rgba[off + 2] = 0;
                        rgba[off + 3] = 0;
                    } else if a_min < 0.96 {
                        rgba[off] = ((r - (1.0 - a_min) * bg_r) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 1] = ((g - (1.0 - a_min) * bg_g) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 2] = ((b - (1.0 - a_min) * bg_b) / a_min).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 3] = (orig_a as f32 * a_min).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// 将透明底品牌图标紧致裁切到非透明主体包围盒，保持原纵横比居中缩放至 128×128（四周预留 ~4% 留白），不叠加任何白底圆角框。
fn tight_crop_transparent_brand_image(src: &egui::ColorImage) -> egui::ColorImage {
    const OUT: usize = 128;
    const PAD_FRAC: f32 = 0.04;
    let [sw, sh] = src.size;
    if sw == 0 || sh == 0 {
        return src.clone();
    }

    let mut min_x = sw;
    let mut min_y = sh;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut found = false;
    for y in 0..sh {
        for x in 0..sw {
            if src.pixels[y * sw + x].a() > 8 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return src.clone();
    }

    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    let side = bw.max(bh) / (1.0 - 2.0 * PAD_FRAC);
    let cx = (min_x + max_x + 1) as f32 * 0.5;
    let cy = (min_y + max_y + 1) as f32 * 0.5;
    let crop_x0 = cx - side * 0.5;
    let crop_y0 = cy - side * 0.5;

    let sample = |x: isize, y: isize| -> [f32; 4] {
        if x < 0 || x >= sw as isize || y < 0 || y >= sh as isize {
            return [0.0; 4];
        }
        let p = src.pixels[y as usize * sw + x as usize];
        // egui Color32 内部为预乘 sRGBA，直接双线性插值零黑边
        [p.r() as f32, p.g() as f32, p.b() as f32, p.a() as f32]
    };

    let mut pixels = Vec::with_capacity(OUT * OUT);
    for oy in 0..OUT {
        let sy = crop_y0 + ((oy as f32 + 0.5) / OUT as f32) * side - 0.5;
        let y0 = sy.floor() as isize;
        let fy = sy - y0 as f32;
        for ox in 0..OUT {
            let sx = crop_x0 + ((ox as f32 + 0.5) / OUT as f32) * side - 0.5;
            let x0 = sx.floor() as isize;
            let fx = sx - x0 as f32;

            let p00 = sample(x0, y0);
            let p10 = sample(x0 + 1, y0);
            let p01 = sample(x0, y0 + 1);
            let p11 = sample(x0 + 1, y0 + 1);
            let c = std::array::from_fn::<f32, 4, _>(|i| {
                let top = p00[i] + (p10[i] - p00[i]) * fx;
                let bot = p01[i] + (p11[i] - p01[i]) * fx;
                top + (bot - top) * fy
            });
            let a = c[3].round().clamp(0.0, 255.0) as u8;
            let r = (c[0].round().clamp(0.0, 255.0) as u8).min(a);
            let g = (c[1].round().clamp(0.0, 255.0) as u8).min(a);
            let b = (c[2].round().clamp(0.0, 255.0) as u8).min(a);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    egui::ColorImage {
        size: [OUT, OUT],
        pixels,
    }
}

fn brand_uses_transparent_tight_crop(icon: PawBagIcon) -> bool {
    matches!(icon, PawBagIcon::Qq | PawBagIcon::WeCom | PawBagIcon::Feishu)
}

fn paint_brand_icon(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    angle: f32,
) {
    let Some((name, asset)) = icon.brand_image() else {
        return;
    };
    let ctx = painter.ctx();
    let cache_id = egui::Id::new(name);
    let texture = ctx
        .data(|data| data.get_temp::<egui::TextureHandle>(cache_id))
        .unwrap_or_else(|| {
            let mut image = match asset {
                BrandImage::Raster(bytes) => {
                    let mut rgba = image::load_from_memory(bytes)
                        .expect("embedded app icon should be a valid image")
                        .into_rgba8();
                    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                    if matches!(icon, PawBagIcon::Qq | PawBagIcon::WeCom) {
                        strip_edge_connected_light_bg(rgba.as_mut(), w, h);
                    }
                    egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw())
                }
                BrandImage::Svg(bytes) => egui_extras::image::load_svg_bytes_with_size(
                    bytes,
                    Some(egui::load::SizeHint::Size(128, 128)),
                )
                .expect("embedded app icon should be a valid SVG"),
            };
            if brand_uses_transparent_tight_crop(icon) {
                image = tight_crop_transparent_brand_image(&image);
            }
            let handle = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(cache_id, handle.clone()));
            handle
        });

    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.add_rect_with_uv(
        Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        with_alpha_scaled(Color32::WHITE, alpha),
    );
    mesh.rotate(egui::emath::Rot2::from_angle(angle), center);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_reminder_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    ink: Color32,
    angle: f32,
) {
    let (sin, cos) = angle.sin_cos();
    let at = |x, y| center + rot_v(Vec2::new(x, y) * radius, cos, sin);
    let stroke = Stroke::new((radius * 0.14).max(0.8), ink);
    let line = |a, b| painter.line_segment([a, b], stroke);
    let box_shape = |x, y, w, h| {
        paint_rotated_box(painter, center, Vec2::new(x, y) * radius,
            Vec2::new(w, h) * radius, 0.08 * radius, cos, sin, ink);
    };
    match icon {
        PawBagIcon::Battery => {
            painter.add(egui::Shape::closed_line(
                vec![at(-0.58, -0.30), at(0.39, -0.30), at(0.39, 0.30), at(-0.58, 0.30)],
                stroke,
            ));
            box_shape(0.55, 0.0, 0.18, 0.25);
            box_shape(-0.34, 0.0, 0.20, 0.30);
        }
        PawBagIcon::Bluetooth => {
            painter.add(egui::Shape::line(vec![
                at(-0.35, -0.34), at(0.36, 0.31), at(0.02, 0.66), at(0.02, -0.66),
                at(0.36, -0.31), at(-0.35, 0.34),
            ], stroke));
        }
        PawBagIcon::Volume => {
            box_shape(-0.48, 0.0, 0.33, 0.42);
            painter.add(egui::Shape::convex_polygon(vec![
                at(-0.35, -0.21), at(0.02, -0.5), at(0.02, 0.5), at(-0.35, 0.21),
            ], ink, Stroke::NONE));
            painter.add(egui::Shape::line(vec![at(0.2, -0.26), at(0.30, 0.0), at(0.2, 0.26)], stroke));
            painter.add(egui::Shape::line(vec![at(0.36, -0.44), at(0.54, 0.0), at(0.36, 0.44)], stroke));
        }
        PawBagIcon::CapsLock => {
            painter.add(egui::Shape::line(vec![at(-0.49, -0.02), at(0.0, -0.52), at(0.49, -0.02)], stroke));
            line(at(0.0, -0.42), at(0.0, 0.25));
            line(at(-0.38, 0.46), at(0.38, 0.46));
        }
        PawBagIcon::ImeSwitch => {
            // 极简中/英输入法方框徽标（圆角方框 + 中轴与横梁）
            let frame = Rect::from_center_size(center, Vec2::splat(radius * 1.16));
            painter.rect_stroke(frame, radius * 0.24, stroke, StrokeKind::Inside);
            line(at(-0.32, -0.14), at(0.32, -0.14));
            line(at(-0.32, 0.14), at(0.32, 0.14));
            line(at(-0.32, -0.14), at(-0.32, 0.14));
            line(at(0.32, -0.14), at(0.32, 0.14));
            line(at(0.0, -0.38), at(0.0, 0.38));
        }
        PawBagIcon::Microphone => {
            // 胶囊麦头 + U 形托架 + 底座
            let head = Rect::from_center_size(at(0.0, -0.22), Vec2::new(radius * 0.48, radius * 0.72));
            painter.rect_filled(head, radius * 0.24, ink);
            let mut arc = Vec::with_capacity(9);
            for i in 0..=8 {
                let a = std::f32::consts::PI * (i as f32 / 8.0);
                arc.push(at(0.44 * a.cos(), -0.06 + 0.40 * a.sin()));
            }
            painter.add(egui::Shape::line(arc, stroke));
            line(at(0.0, 0.34), at(0.0, 0.56));
            line(at(-0.28, 0.56), at(0.28, 0.56));
        }
        PawBagIcon::Camera => {
            // 圆润机身 + 右侧取景楔形镜头
            let body = Rect::from_center_size(at(-0.16, 0.0), Vec2::new(radius * 0.86, radius * 0.68));
            painter.rect_filled(body, radius * 0.18, ink);
            painter.add(egui::Shape::convex_polygon(
                vec![at(0.26, -0.10), at(0.62, -0.30), at(0.62, 0.30), at(0.26, 0.10)],
                ink,
                Stroke::NONE,
            ));
        }
        PawBagIcon::Network => {
            // 极简三阶 Wi-Fi 信号弧 + 底部圆点
            for r_frac in [0.58_f32, 0.36] {
                let mut arc = Vec::with_capacity(9);
                for i in 0..=8 {
                    let a = -std::f32::consts::FRAC_PI_4 * 3.0
                        + (std::f32::consts::FRAC_PI_2) * (i as f32 / 8.0);
                    arc.push(at(r_frac * a.cos(), 0.28 + r_frac * a.sin()));
                }
                painter.add(egui::Shape::line(arc, stroke));
            }
            painter.circle_filled(at(0.0, 0.34), (radius * 0.13).max(1.2), ink);
        }
        PawBagIcon::Power => {
            // 极简实心闪电符号
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at(0.10, -0.58),
                    at(-0.36, 0.06),
                    at(0.02, 0.06),
                    at(-0.10, 0.58),
                    at(0.36, -0.06),
                    at(-0.02, -0.06),
                ],
                ink,
                Stroke::NONE,
            ));
        }
        PawBagIcon::Usb => {
            // 极简 U 盘/移动存储图标
            let body = Rect::from_center_size(at(0.0, 0.14), Vec2::new(radius * 0.72, radius * 0.78));
            painter.rect_stroke(body, radius * 0.16, stroke, StrokeKind::Inside);
            let plug = Rect::from_center_size(at(0.0, -0.38), Vec2::new(radius * 0.42, radius * 0.28));
            painter.rect_stroke(plug, radius * 0.06, stroke, StrokeKind::Inside);
            line(at(-0.09, -0.38), at(-0.09, -0.34));
            line(at(0.09, -0.38), at(0.09, -0.34));
        }
        PawBagIcon::Display => {
            // 极简显示器框 + 底座
            let screen = Rect::from_center_size(at(0.0, -0.10), Vec2::new(radius * 1.06, radius * 0.72));
            painter.rect_stroke(screen, radius * 0.14, stroke, StrokeKind::Inside);
            line(at(0.0, 0.26), at(0.0, 0.46));
            line(at(-0.28, 0.46), at(0.28, 0.46));
        }
        PawBagIcon::Focus => {
            painter.circle_stroke(at(0.0, 0.06), radius * 0.46, stroke);
            line(at(0.0, 0.05), at(0.0, -0.24));
            line(at(0.0, 0.05), at(0.24, 0.16));
            line(at(-0.14, -0.57), at(0.14, -0.57));
        }
        PawBagIcon::Ai => {
            // 精致四芒星 AI 符号 + 右上星点
            let pts = vec![
                at(0.0, -0.56),
                at(0.15, -0.15),
                at(0.56, 0.0),
                at(0.15, 0.15),
                at(0.0, 0.56),
                at(-0.15, 0.15),
                at(-0.56, 0.0),
                at(-0.15, -0.15),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.circle_filled(at(0.0, 0.0), (radius * 0.14).max(1.0), ink);
            painter.circle_filled(at(0.42, -0.42), (radius * 0.11).max(0.9), ink);
        }
        PawBagIcon::Weather => {
            painter.circle_stroke(at(0.25, -0.27), radius * 0.29, stroke);
            painter.circle_filled(at(-0.32, 0.08), radius * 0.24, ink);
            painter.circle_filled(at(-0.05, -0.06), radius * 0.32, ink);
            painter.circle_filled(at(0.30, 0.10), radius * 0.23, ink);
            box_shape(0.0, 0.23, 0.98, 0.23);
        }
        PawBagIcon::OffWork => {
            line(at(-0.59, -0.05), at(0.0, -0.55));
            line(at(0.0, -0.55), at(0.59, -0.05));
            box_shape(0.0, 0.21, 0.77, 0.47);
        }
        PawBagIcon::Todo => {
            painter.add(egui::Shape::closed_line(
                vec![
                    at(-0.46, -0.46),
                    at(0.46, -0.46),
                    at(0.46, 0.46),
                    at(-0.46, 0.46),
                ],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![at(-0.26, 0.02), at(-0.05, 0.24), at(0.28, -0.20)],
                Stroke::new((radius * 0.16).max(0.95), ink),
            ));
        }
        PawBagIcon::Message => {
            box_shape(0.0, -0.07, 1.07, 0.68);
            painter.add(egui::Shape::convex_polygon(
                vec![at(-0.29, 0.20), at(-0.29, 0.49), at(0.03, 0.20)],
                ink, Stroke::NONE,
            ));
        }
        _ => {}
    }
}

/// 独立绘制高辨识度语义事件/IM 图标（方向 1：灵动岛极简无圆底彩色矢量 + 高清圆角 App 图标）：
/// 支持右上角 `2.6px` 纯净红点（带背景裁切感，绝不堆砌未读数字）。
pub fn paint_semantic_event_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: PawBagIcon,
    alpha: f32,
    show_unread_dot: bool,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 || radius <= 1.0 {
        return;
    }
    let s = (radius / 9.4).max(0.35);
    let skin = active_desktop_skin(painter.ctx());
    let (raw_primary, raw_secondary) = semantic_glyph_palette(icon, skin.is_dark);
    let primary = with_alpha_scaled(raw_primary, alpha);
    let secondary = with_alpha_scaled(raw_secondary, alpha);

    match icon {
        PawBagIcon::WeChat
        | PawBagIcon::Qq
        | PawBagIcon::WeCom
        | PawBagIcon::Feishu
        | PawBagIcon::DingTalk
        | PawBagIcon::TencentMeeting => {
            // 补偿顶栏 compact_notice_radius 对 QQ/微信的收紧以及白底卡片的视觉收缩，使全系图标观感与喝水图标齐平
            let brand_scale = match icon {
                PawBagIcon::Qq => 1.08,
                PawBagIcon::WeChat => 1.04,
                PawBagIcon::WeCom | PawBagIcon::Feishu => 1.02,
                _ => 1.0,
            };
            paint_brand_icon(painter, center, radius * brand_scale, icon, alpha, 0.0);
        }
        PawBagIcon::Water => {
            paint_water_droplet_glyph(painter, center, radius * 0.98, primary, secondary, 0.0);
        }
        PawBagIcon::Sedentary => {
            paint_ergonomic_chair_glyph(painter, center, radius * 0.90, primary, secondary, 0.0);
        }
        PawBagIcon::Calendar => {
            let body_r = Rect::from_center_size(
                center + Vec2::new(0.0, 1.1 * s),
                Vec2::new(15.0 * s, 13.4 * s),
            );
            painter.rect_filled(body_r, 2.7 * s, secondary);
            painter.rect_stroke(
                body_r,
                2.7 * s,
                Stroke::new((1.25 * s).max(0.9), primary),
                StrokeKind::Inside,
            );
            let head_r = Rect::from_min_max(
                body_r.min,
                Pos2::new(body_r.right(), body_r.top() + 4.5 * s),
            );
            painter.rect_filled(head_r, 2.4 * s, primary);
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(head_r.left(), head_r.top() + 2.2 * s),
                    head_r.max,
                ),
                0.0,
                primary,
            );
            for dx in [-3.5_f32, 3.5_f32] {
                painter.line_segment(
                    [
                        center + Vec2::new(dx * s, -7.5 * s),
                        center + Vec2::new(dx * s, -4.2 * s),
                    ],
                    Stroke::new((1.75 * s).max(1.15), primary),
                );
            }
            painter.circle_filled(
                center + Vec2::new(0.0, 3.1 * s),
                (2.05 * s).max(1.2),
                primary,
            );
        }
        PawBagIcon::Todo => {
            let box_r = Rect::from_center_size(center, Vec2::splat(13.6 * s));
            let sw = (1.65 * s).max(1.1_f32);
            painter.rect_filled(
                box_r,
                3.1 * s,
                with_alpha_scaled(raw_primary, if skin.is_dark { 0.20 } else { 0.14 } * alpha),
            );
            painter.rect_stroke(box_r, 3.1 * s, Stroke::new(sw, primary), StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-3.4 * s, 0.3 * s),
                    center + Vec2::new(-0.7 * s, 3.0 * s),
                    center + Vec2::new(3.8 * s, -2.5 * s),
                ],
                Stroke::new((1.85 * s).max(1.2_f32), primary),
            ));
        }
        PawBagIcon::Mail => {
            let env = Rect::from_center_size(center, Vec2::new(16.2 * s, 11.8 * s));
            painter.rect_filled(env, 2.4 * s, primary);
            let fold_ink = if skin.is_dark {
                with_alpha_scaled(skin.surface, alpha)
            } else {
                secondary
            };
            painter.add(egui::Shape::line(
                vec![
                    center + Vec2::new(-6.4 * s, -3.9 * s),
                    center + Vec2::new(0.0, 1.4 * s),
                    center + Vec2::new(6.4 * s, -3.9 * s),
                ],
                Stroke::new((1.55 * s).max(1.05), fold_ink),
            ));
        }
        PawBagIcon::Care => {
            paint_paw_icon(painter, center + Vec2::new(0.0, 0.5 * s), 1.32 * s, primary);
        }
        PawBagIcon::Weather => {
            // 暖阳 + 天蓝云朵双色图标（放大至与饮水图标等重）
            painter.circle_filled(
                center + Vec2::new(3.5 * s, -3.4 * s),
                (3.8 * s).max(2.0),
                primary,
            );
            painter.circle_filled(
                center + Vec2::new(-3.7 * s, 2.5 * s),
                (3.7 * s).max(1.9),
                secondary,
            );
            painter.circle_filled(
                center + Vec2::new(0.3 * s, 0.2 * s),
                (4.5 * s).max(2.2),
                secondary,
            );
            painter.circle_filled(
                center + Vec2::new(4.4 * s, 2.6 * s),
                (3.4 * s).max(1.8),
                secondary,
            );
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-3.8 * s, 1.8 * s),
                    center + Vec2::new(4.4 * s, 6.2 * s),
                ),
                0.0,
                secondary,
            );
        }
        PawBagIcon::OffWork => {
            let roof = vec![
                center + Vec2::new(-8.0 * s, 0.1 * s),
                center + Vec2::new(0.0, -7.2 * s),
                center + Vec2::new(8.0 * s, 0.1 * s),
            ];
            painter.add(egui::Shape::convex_polygon(roof, primary, Stroke::NONE));
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-5.6 * s, -0.7 * s),
                    center + Vec2::new(5.6 * s, 7.0 * s),
                ),
                1.6 * s,
                primary,
            );
            let door_ink = if skin.is_dark {
                with_alpha_scaled(skin.surface, alpha)
            } else {
                secondary
            };
            painter.rect_filled(
                Rect::from_min_max(
                    center + Vec2::new(-1.8 * s, 1.8 * s),
                    center + Vec2::new(1.8 * s, 7.2 * s),
                ),
                1.1 * s,
                door_ink,
            );
        }
        PawBagIcon::Focus => {
            let sw = Stroke::new((1.7 * s).max(1.15), primary);
            let dial_c = center + Vec2::new(0.0, 1.2 * s);
            let dial_r = (6.6 * s).max(3.4);
            painter.circle_filled(dial_c, dial_r - 0.8 * s, with_alpha_scaled(raw_primary, 0.18 * alpha));
            painter.circle_stroke(dial_c, dial_r, sw);
            painter.line_segment(
                [center + Vec2::new(-2.6 * s, -7.4 * s), center + Vec2::new(2.6 * s, -7.4 * s)],
                sw,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -7.2 * s), center + Vec2::new(0.0, -5.3 * s)],
                sw,
            );
            painter.line_segment([dial_c, dial_c + Vec2::new(0.0, -3.8 * s)], sw);
            painter.line_segment([dial_c, dial_c + Vec2::new(3.1 * s, 1.7 * s)], sw);
            painter.circle_filled(dial_c, (1.05 * s).max(0.8), primary);
        }
        PawBagIcon::Ai => {
            let sw = Stroke::new((1.65 * s).max(1.1), primary);
            let r = (7.2 * s).max(3.8);
            let inner = r * 0.30;
            let star = vec![
                center + Vec2::new(0.0, -r),
                center + Vec2::new(inner, -inner),
                center + Vec2::new(r, 0.0),
                center + Vec2::new(inner, inner),
                center + Vec2::new(0.0, r),
                center + Vec2::new(-inner, inner),
                center + Vec2::new(-r, 0.0),
                center + Vec2::new(-inner, -inner),
            ];
            painter.add(egui::Shape::closed_line(star, sw));
            painter.circle_filled(center, (1.8 * s).max(1.1), with_alpha_scaled(raw_primary, 0.32 * alpha));
            painter.circle_filled(center + Vec2::new(5.2 * s, -5.2 * s), (1.35 * s).max(0.9), primary);
        }
        PawBagIcon::Bluetooth => {
            paint_reminder_glyph(painter, center, radius * 1.24, icon, primary, 0.0);
        }
        PawBagIcon::Microphone => {
            paint_reminder_glyph(painter, center, radius * 1.32, icon, primary, 0.0);
        }
        PawBagIcon::Battery
        | PawBagIcon::Volume
        | PawBagIcon::CapsLock
        | PawBagIcon::ImeSwitch
        | PawBagIcon::Camera
        | PawBagIcon::Network
        | PawBagIcon::Power
        | PawBagIcon::Usb
        | PawBagIcon::Display
        | PawBagIcon::Message => {
            paint_reminder_glyph(painter, center, radius * 1.36, icon, primary, 0.0);
        }
        PawBagIcon::Paw => {
            paint_paw_icon(painter, center + Vec2::new(0.0, 0.3 * s), 1.28 * s, primary);
        }
    }

    if show_unread_dot {
        let dot_off = match icon {
            PawBagIcon::Qq => 0.78,
            PawBagIcon::WeChat | PawBagIcon::WeCom | PawBagIcon::Feishu => 0.76,
            _ => 0.74,
        };
        let dot_c = center + Vec2::new(radius * dot_off, -radius * dot_off);
        paint_notice_dot(painter, dot_c, s, alpha);
    }
}

fn paint_notice_dot(painter: &egui::Painter, center: Pos2, scale: f32, alpha: f32) {
    let skin = active_desktop_skin(painter.ctx());
    let base = skin.surface;
    let cutout = Color32::from_rgb(base.r(), base.g(), base.b());
    let dot_r = (2.45 * scale).clamp(1.85, 3.2);
    let halo_r = dot_r + (1.05 * scale).clamp(0.85, 1.35);
    painter.circle_filled(center, halo_r, with_alpha_scaled(cutout, alpha));
    painter.circle_filled(
        center,
        dot_r,
        with_alpha_scaled(Color32::from_rgb(255, 59, 48), alpha),
    );
}

/// 新提醒到达前 2.2 秒产生阻尼钟摆摇晃，随后完全静止零重绘。
#[inline]
pub fn damped_bell_swing(elapsed_secs: f32) -> f32 {
    if !(0.0..2.2).contains(&elapsed_secs) {
        0.0
    } else {
        (-elapsed_secs * 2.5).exp() * (elapsed_secs * 15.0).sin() * 0.42
    }
}

/// 绘制支持阻尼钟摆摇晃的精致矢量小铃铛 + 可选右上角红点（零文字节点）。
pub fn paint_swinging_bell(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    swing_rad: f32,
    show_dot: bool,
) {
    let pivot = Pos2::new(center.x, center.y - size * 0.42);
    let (ca, sa) = (swing_rad.cos(), swing_rad.sin());
    let rot = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(pivot.x + dx * ca - dy * sa, pivot.y + dx * sa + dy * ca)
    };
    let sw = (size * 0.125).max(1.15);
    let st = Stroke::new(sw, color);
    // 顶部挂环
    painter.circle_filled(pivot, (size * 0.08).max(0.8), color);
    // 铃身弧顶与侧壁
    let dome_pts = vec![
        rot(-size * 0.30, size * 0.68),
        rot(-size * 0.24, size * 0.26),
        rot(-size * 0.14, size * 0.10),
        rot(0.0, size * 0.05),
        rot(size * 0.14, size * 0.10),
        rot(size * 0.24, size * 0.26),
        rot(size * 0.30, size * 0.68),
    ];
    painter.add(egui::Shape::line(dome_pts, st));
    painter.line_segment(
        [rot(-size * 0.36, size * 0.68), rot(size * 0.36, size * 0.68)],
        st,
    );
    // 铃舌
    painter.circle_filled(
        rot(swing_rad * size * 0.12, size * 0.83),
        (size * 0.10).max(1.0),
        color,
    );
    if show_dot {
        let skin = active_desktop_skin(painter.ctx());
        let cutout = if skin.is_dark {
            skin.surface
        } else {
            skin.surface_elevated
        };
        let dot_c = center + Vec2::new(size * 0.34, -size * 0.32);
        painter.circle_filled(dot_c, (size * 0.22).max(2.2), cutout);
        painter.circle_filled(
            dot_c,
            (size * 0.15).max(1.6),
            Color32::from_rgb(255, 59, 48),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit_shapes(shape: &egui::Shape, f: &mut impl FnMut(&egui::Shape)) {
        match shape {
            egui::Shape::Noop => {}
            egui::Shape::Vec(list) => {
                for item in list {
                    visit_shapes(item, f);
                }
            }
            other => f(other),
        }
    }

    #[test]
    fn paw_cushion_presets_paint_same_hue_soft_edge_without_dark_outer_stroke() {
        let ctx = egui::Context::default();
        let center = Pos2::new(64.0, 64.0);
        let size = 40.0_f32;
        let sphere_r = 17.0_f32 * (size / 40.0);
        let swatch_size = 29.0_f32;
        let swatch_r = 17.0_f32 * (swatch_size / 40.0);

        for preset in [
            PawPreset::SageGreen,
            PawPreset::CreamWhite,
            PawPreset::WarmApricot,
            PawPreset::HazeBlue,
            PawPreset::BeanPastePink,
        ] {
            let style = PawCushionStyle::from_preset(preset, preset.base_color());
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_treasure_bag_cushion(
                    &painter,
                    center,
                    size,
                    &style,
                    0.0,
                    false,
                    1.0,
                    PawBagIcon::Paw,
                    false,
                );
            });

            let base_dom = [style.base.r(), style.base.g(), style.base.b()]
                .iter()
                .enumerate()
                .max_by_key(|(_, &v)| v)
                .map(|(i, _)| i);

            let mut mesh_count = 0usize;
            let mut ellipse_count = 0usize;
            let mut rim_count = 0usize;
            let mut glint_segments = 0usize;
            for cs in &out.shapes {
                visit_shapes(&cs.shape, &mut |shape| match shape {
                    egui::Shape::Circle(c) => {
                        if c.fill.a() > 0 {
                            assert!(
                                c.fill.r() <= c.fill.a()
                                    && c.fill.g() <= c.fill.a()
                                    && c.fill.b() <= c.fill.a(),
                                "{preset:?} 球面圆形填充应使用线性预乘色: {:?}",
                                c.fill
                            );
                        }
                        if c.stroke.width > 0.0 && c.stroke.color.a() > 0 {
                            let col = c.stroke.color;
                            assert!(
                                col.r() <= col.a() && col.g() <= col.a() && col.b() <= col.a(),
                                "{preset:?} 外圈描边应使用线性预乘色: {col:?}"
                            );
                            if (c.radius - sphere_r).abs() < 0.5 {
                                rim_count += 1;
                                assert!(
                                    col.a() < 210,
                                    "{preset:?} 外缘轮廓不得使用生硬不透明深黑描边: {col:?}"
                                );
                                let af = col.a() as f32 / 255.0;
                                let max_unpremul =
                                    (col.r().max(col.g()).max(col.b()) as f32 / af).round();
                                assert!(
                                    max_unpremul >= 85.0,
                                    "{preset:?} 外缘轮廓不得退化为重黑描边: {col:?}"
                                );
                                let rim_dom = [col.r(), col.g(), col.b()]
                                    .iter()
                                    .enumerate()
                                    .max_by_key(|(_, &v)| v)
                                    .map(|(i, _)| i);
                                assert_eq!(
                                    rim_dom, base_dom,
                                    "{preset:?} 外缘细轮廓应与本色保持同色相: {col:?}"
                                );
                            }
                        }
                    }
                    egui::Shape::Mesh(m) => {
                        mesh_count += 1;
                        assert!(
                            m.vertices.len() >= 1 + 48 * 6,
                            "{preset:?} 球面网格细分度不足: {}",
                            m.vertices.len()
                        );
                        assert!(
                            m.vertices
                                .iter()
                                .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()),
                            "{preset:?} 球面网格包含非有限坐标"
                        );
                        assert!(
                            m.vertices.iter().all(|v| {
                                v.color.r() <= v.color.a()
                                    && v.color.g() <= v.color.a()
                                    && v.color.b() <= v.color.a()
                            }),
                            "{preset:?} 球面网格顶点色应全部满足线性预乘约束"
                        );
                    }
                    egui::Shape::Ellipse(_) => {
                        ellipse_count += 1;
                    }
                    egui::Shape::LineSegment { stroke, .. } if stroke.color.a() > 0 => {
                        glint_segments += 1;
                        let col = stroke.color;
                        assert!(
                            col.r() <= col.a() && col.g() <= col.a() && col.b() <= col.a(),
                            "{preset:?} 左上微光弧应满足线性预乘约束: {col:?}"
                        );
                    }
                    _ => {}
                });
            }

            assert_eq!(mesh_count, 1, "{preset:?} 应输出 1 枚同色球面 Mesh");
            assert_eq!(rim_count, 1, "{preset:?} 应输出 1 圈克制同色细轮廓");
            assert_eq!(ellipse_count, 0, "{preset:?} 球体下方不应绘制多余接地椭圆阴影");
            assert_eq!(glint_segments, 16, "{preset:?} 应输出 16 段左上微光弧线");

            // 设置页 29px 选中色卡（is_open = true）绝不得在 r + 0.5 之外画出多余外圈光环
            let swatch_raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0))),
                ..Default::default()
            };
            let swatch_out = ctx.run(swatch_raw, |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_treasure_bag_cushion(
                    &painter,
                    center,
                    swatch_size,
                    &style,
                    0.0,
                    true,
                    1.0,
                    PawBagIcon::Paw,
                    false,
                );
            });
            for cs in &swatch_out.shapes {
                visit_shapes(&cs.shape, &mut |shape| {
                    if let egui::Shape::Circle(c) = shape {
                        let stray_outer_halo = c.stroke.width > 0.0
                            && c.stroke.color.a() > 0
                            && c.radius > swatch_r + 0.5;
                        assert!(
                            !stray_outer_halo,
                            "{preset:?} 29px 设置色卡选中态不得在球体外侧绘制多余光环: {c:?}"
                        );
                    }
                });
            }
        }
    }

    #[test]
    fn qq_wecom_feishu_icons_strip_white_card_and_preserve_enclosed_white() {
        let ctx = egui::Context::default();
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 48.0));
        let targets = [PawBagIcon::Qq, PawBagIcon::WeCom, PawBagIcon::Feishu];
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for (i, icon) in targets.into_iter().enumerate() {
                    paint_semantic_event_badge(
                        &painter,
                        Pos2::new(24.0 + i as f32 * 44.0, 24.0),
                        11.0,
                        icon,
                        1.0,
                        false,
                    );
                }
            },
        );
        for (icon, key) in [
            (PawBagIcon::Qq, "peeko-qq-client-icon"),
            (PawBagIcon::WeCom, "peeko-wecom-client-icon"),
            (PawBagIcon::Feishu, "peeko-feishu-client-icon"),
        ] {
            let tex = ctx
                .data(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new(key)))
                .expect("brand texture must be cached");
            let (_, delta) = out
                .textures_delta
                .set
                .iter()
                .find(|(id, _)| *id == tex.id())
                .expect("brand texture upload delta must exist");
            let egui::ImageData::Color(img) = &delta.image else {
                panic!("expected color texture for {icon:?}");
            };
            assert_eq!(img.size, [128, 128]);
            // 四角必须完全透明（零白底圆角框）
            for (cx, cy) in [(0, 0), (127, 0), (0, 127), (127, 127), (6, 6), (121, 6)] {
                assert_eq!(
                    img.pixels[cy * 128 + cx].a(),
                    0,
                    "{icon:?} corner ({cx},{cy}) must be transparent without white background card"
                );
            }
            // 必须保留高饱和不透明品牌色像素
            assert!(
                img.pixels
                    .iter()
                    .any(|c| c.a() == 255 && (c.r() != c.g() || c.g() != c.b())),
                "{icon:?} must retain opaque chromatic pixels"
            );
            // QQ 企鹅内部白色肚皮与双眸必须保持 100% 不透明纯白
            if icon == PawBagIcon::Qq {
                let opaque_white = img
                    .pixels
                    .iter()
                    .filter(|c| c.a() == 255 && c.r() >= 245 && c.g() >= 245 && c.b() >= 245)
                    .count();
                assert!(
                    opaque_white >= 800,
                    "QQ penguin enclosed white belly & eyes must stay opaque white, got {opaque_white}"
                );
            }
        }
    }
}
