//! AI 供应商 SVG Logo 纹理缓存、像素对齐着色绘制与语义色彩映射。

use super::super::*;
use crate::assist::ai_quota::AiProvider;
use eframe::egui::TextureId;

/// 根据真实已用比例计算语义色彩（`<70%` 采用账号生效品牌色，`>=70%` 琥珀预警，`>=90%` 珊瑚红告警）。
pub(crate) fn quota_semantic_color(
    used_pct: f32,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
) -> Color32 {
    let raw = if used_pct >= 90.0 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if used_pct >= 70.0 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2])
    };
    ensure_contrast_over(raw, skin.surface, 3.2)
}

/// 判断前景色是否偏亮（深色/磨砂底面采用温和对比度曲线，浅色底面适度增强细线墨重）。
#[inline]
fn is_light_foreground(fg: Color32) -> bool {
    let [r, g, b] = if fg.a() == 255 || fg.a() == 0 {
        [fg.r(), fg.g(), fg.b()]
    } else {
        let [ur, ug, ub, _] = fg.to_srgba_unmultiplied();
        [ur, ug, ub]
    };
    (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0 >= 0.55
}

#[inline]
fn svg_alpha_boost_params(provider: AiProvider, pixels: u32, is_light_fg: bool) -> (f32, f32) {
    // 深色/磨砂主题使用浅色前景色时避免强增 alpha 导致图标过曝发白；
    // 浅色主题的深色墨线保留适度对比度补偿以对齐相邻矢量图标字重。
    if is_light_fg {
        match provider {
            AiProvider::Codex if pixels <= 32 => (1.12_f32, 0.94_f32),
            _ => (1.0_f32, 1.0_f32),
        }
    } else {
        match provider {
            AiProvider::Codex if pixels <= 32 => (1.55_f32, 0.72_f32),
            AiProvider::Codex => (1.28_f32, 0.82_f32),
            _ if pixels <= 24 => (1.22_f32, 0.86_f32),
            _ => (1.0_f32, 1.0_f32),
        }
    }
}

#[inline]
fn boost_svg_alpha(a: u8, gain: f32, gamma: f32) -> u8 {
    if (gain - 1.0).abs() > 1e-3 || (gamma - 1.0).abs() > 1e-3 {
        let t = (a as f32 / 255.0 * gain).clamp(0.0, 1.0).powf(gamma);
        (t * 255.0).round().clamp(0.0, 255.0) as u8
    } else {
        a
    }
}

/// 按需光栅化并缓存内置厂商 SVG 图标有界蒙版纹理：
/// - 严格仅按 `(provider, pixels, is_light_fg)` 分桶缓存（多色官方标固定 `is_light_fg = false` 并保留原品牌像素）；
/// - 单色标光栅化为纯白预乘 RGBA `(boosted, boosted, boosted, boosted)`，绘制阶段由顶点色实时着色，
///   彻底杜绝切页动画、流光配色漂移与切肤导致的无界 GPU 纹理与 CPU 光栅化泄漏。
pub(crate) fn provider_logo_mask_texture(
    ctx: &egui::Context,
    provider: AiProvider,
    size_pt: f32,
    is_light_fg: bool,
) -> Option<TextureHandle> {
    let ppp = ctx.pixels_per_point().max(1.0);
    let pixels = (size_pt * ppp).round().clamp(12.0, 96.0) as u32;
    let light_key = if provider.icon_keeps_brand_palette() {
        false
    } else {
        is_light_fg
    };
    let key = Id::new(("peeko_ai_svg_mask_v4", provider, pixels, light_key));
    if let Some(tex) = ctx.data_mut(|d| d.get_temp::<TextureHandle>(key)) {
        return Some(tex);
    }
    let bytes = provider.embedded_svg_icon();
    let mut image = egui_extras::image::load_svg_bytes_with_size(
        bytes,
        Some(egui::load::SizeHint::Size(pixels, pixels)),
    )
    .ok()?;
    if !provider.icon_keeps_brand_palette() {
        let (gain, gamma) = svg_alpha_boost_params(provider, pixels, light_key);
        for px in &mut image.pixels {
            let a = px.a();
            if a > 0 {
                let boosted = boost_svg_alpha(a, gain, gamma);
                *px = Color32::from_rgba_premultiplied(boosted, boosted, boosted, boosted);
            }
        }
    }
    let tex = ctx.load_texture(
        format!(
            "peeko-ai-mask-{provider:?}-{pixels}-{}",
            if light_key { "l" } else { "d" }
        ),
        image,
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    Some(tex)
}

/// 像素对齐绘制内置厂商 SVG 图标：复用有界纯白预乘蒙版纹理并按线性预乘实时着色。
/// 返回 `true` 表示图标纹理有效（已完成绘制或因 `alpha == 0` 跳过），返回 `false` 供调用方回退矢量图标。
pub(crate) fn paint_pixel_snapped_logo_tinted(
    painter: &egui::Painter,
    ctx: &egui::Context,
    center: Pos2,
    size_pt: f32,
    provider: AiProvider,
    tint_fg: Color32,
    alpha: f32,
) -> bool {
    let is_light_fg = !provider.icon_keeps_brand_palette() && is_light_foreground(tint_fg);
    let Some(tex) = provider_logo_mask_texture(ctx, provider, size_pt, is_light_fg) else {
        return false;
    };
    let a = alpha.clamp(0.0, 1.0);
    if (a * 255.0).round() as u8 == 0 {
        return true;
    }
    let ppp = ctx.pixels_per_point().max(1.0);
    let px = (size_pt * ppp).round().max(1.0);
    let half = px * 0.5;
    let min = Pos2::new(
        (center.x * ppp - half).round() / ppp,
        (center.y * ppp - half).round() / ppp,
    );
    let rect = Rect::from_min_size(min, Vec2::splat(px / ppp));
    let tint = if provider.icon_keeps_brand_palette() {
        crate::ui::theme::linear_premul(Color32::WHITE, a)
    } else {
        crate::ui::theme::linear_premul(tint_fg, a)
    };
    painter.image(
        tex.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        tint,
    );
    true
}

/// 按需光栅化并缓存内置厂商 SVG 图标（非多色官方标自动按当前皮肤前景墨色着色；动态着色的调用方应改用 `paint_pixel_snapped_logo_tinted`）。
#[allow(dead_code)]
pub(crate) fn provider_logo_texture(
    ctx: &egui::Context,
    provider: AiProvider,
    size_pt: f32,
    skin: &DesktopSkinPalette,
) -> Option<TextureHandle> {
    provider_logo_texture_tinted(ctx, provider, size_pt, skin.text_primary)
}

/// 按需光栅化并缓存内置厂商 SVG 图标（仅限静态常量色场景如设置预览卡；动画与动态主题调用方应使用 `paint_pixel_snapped_logo_tinted`）。
pub(crate) fn provider_logo_texture_tinted(
    ctx: &egui::Context,
    provider: AiProvider,
    size_pt: f32,
    tint_fg: Color32,
) -> Option<TextureHandle> {
    let ppp = ctx.pixels_per_point().max(1.0);
    let pixels = (size_pt * ppp).round().clamp(12.0, 96.0) as u32;
    let fg = tint_fg;
    let tint_key = if provider.icon_keeps_brand_palette() {
        [0u8; 3]
    } else {
        [fg.r(), fg.g(), fg.b()]
    };
    let key = Id::new(("peeko_ai_svg_logo_v3", provider, pixels, tint_key));
    if let Some(tex) = ctx.data_mut(|d| d.get_temp::<TextureHandle>(key)) {
        return Some(tex);
    }
    let bytes = provider.embedded_svg_icon();
    let mut image = egui_extras::image::load_svg_bytes_with_size(
        bytes,
        Some(egui::load::SizeHint::Size(pixels, pixels)),
    )
    .ok()?;
    if !provider.icon_keeps_brand_palette() {
        let is_light_fg = is_light_foreground(fg);
        let (gain, gamma) = svg_alpha_boost_params(provider, pixels, is_light_fg);
        for px in &mut image.pixels {
            let a = px.a();
            if a > 0 {
                let boosted = boost_svg_alpha(a, gain, gamma);
                let af = boosted as f32 / 255.0;
                let ch = |v: u8| (v as f32 * af).round().clamp(0.0, boosted as f32) as u8;
                *px = Color32::from_rgba_premultiplied(
                    ch(fg.r()),
                    ch(fg.g()),
                    ch(fg.b()),
                    boosted,
                );
            }
        }
    }
    let tex = ctx.load_texture(
        format!(
            "peeko-ai-logo-{provider:?}-{pixels}-{:02x}{:02x}{:02x}",
            tint_key[0], tint_key[1], tint_key[2]
        ),
        image,
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    Some(tex)
}

#[allow(dead_code)]
pub(crate) fn paint_pixel_snapped_logo(
    painter: &egui::Painter,
    ctx: &egui::Context,
    center: Pos2,
    size_pt: f32,
    tex_id: TextureId,
) {
    paint_pixel_snapped_logo_alpha(painter, ctx, center, size_pt, tex_id, 1.0);
}

#[allow(dead_code)]
pub(crate) fn paint_pixel_snapped_logo_alpha(
    painter: &egui::Painter,
    ctx: &egui::Context,
    center: Pos2,
    size_pt: f32,
    tex_id: TextureId,
    alpha: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    if (a * 255.0).round() as u8 == 0 {
        return;
    }
    let ppp = ctx.pixels_per_point().max(1.0);
    let px = (size_pt * ppp).round().max(1.0);
    let half = px * 0.5;
    let min = Pos2::new(
        (center.x * ppp - half).round() / ppp,
        (center.y * ppp - half).round() / ppp,
    );
    let rect = Rect::from_min_size(min, Vec2::splat(px / ppp));
    painter.image(
        tex_id,
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        crate::ui::theme::linear_premul(Color32::WHITE, a),
    );
}
