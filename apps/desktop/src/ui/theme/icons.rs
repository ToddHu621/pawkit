//! 品牌图标缓存、矢量导航图标、布艺猫爪软垫与语义事件徽章绘制。

mod brand_cutout;
mod cushion_sphere;
mod event_badges;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use cushion_sphere::paint_chair_glyph;
pub use cushion_sphere::{
    paint_fabric_paw_cushion, paint_sphere_charge_ring, paint_treasure_bag_cushion,
    paint_treasure_bag_cushion_rotated, PawCushionStyle,
};
pub use event_badges::{
    damped_bell_swing, event_icon_colors, paint_semantic_event_badge, paint_swinging_bell,
    PawBagIcon,
};

use super::palettes::{linear_premul, SettingsPalette};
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
