//! 百宝袋「AI 额度」页（轻量 20pt 账号条 + 统一 86pt 双栏仪表与本机 Token 明细）。

use super::assistant_tabs::{fit_single_line_galley, mix_tint, paint_dashed_rounded_rect, paint_sparkle_4pt};
use super::*;
use crate::assist::ai_quota::{
    format_compact_tokens, format_money, format_reset_countdown, AiAccount, AiAccountSnapshot,
    AiAccountStatus, AiDisplayMode, AiProvider, AiQuotaWindow,
};
use crate::ui::island_paint;
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use chrono::{Datelike, TimeZone, Weekday};
use eframe::egui::TextureId;
use std::f32::consts::{FRAC_PI_2, TAU};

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

/// 绘制抗锯齿同心双环额度仪表（保留外部签名兼容）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn paint_concentric_quota_rings(
    painter: &egui::Painter,
    center: Pos2,
    outer_radius: f32,
    rings: &[(String, f32)],
    mode: AiDisplayMode,
    brand_rgb: [u8; 3],
    depleted: bool,
    skin: &DesktopSkinPalette,
    s: f32,
    center_primary: &str,
    center_sub: &str,
) {
    let rem_pct = rings.first().map(|(_, p)| *p).unwrap_or(0.0);
    let used = (100.0 - rem_pct).clamp(0.0, 100.0);
    let shown = match mode {
        AiDisplayMode::Remaining => rem_pct.clamp(0.0, 100.0),
        AiDisplayMode::Used => used,
    };
    let alert_red = ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
    let arc_col = if depleted {
        alert_red
    } else {
        quota_semantic_color(used, brand_rgb, skin)
    };
    paint_hero_quota_ring(
        painter,
        center,
        outer_radius,
        5.8 * s,
        if rings.is_empty() { 0.0 } else { shown / 100.0 },
        arc_col,
        depleted,
        skin,
        s,
        center_primary,
        center_sub,
    );
}

/// 绘制主视图大号单环额度仪表：
/// - 柔和同色相浅底轨道（浅色 16% / 深色 22%）+ 12 点顺时针圆端主进度弧；
/// - 环心居中展示大号加粗百分比数字 + 基线对齐 `%` + 副标签（`可用额度` / `已用额度`）。
#[allow(clippy::too_many_arguments)]
fn paint_hero_quota_ring(
    painter: &egui::Painter,
    center: Pos2,
    outer_radius: f32,
    stroke_w: f32,
    fraction: f32,
    arc_col: Color32,
    depleted: bool,
    skin: &DesktopSkinPalette,
    s: f32,
    center_primary: &str,
    center_sub: &str,
) {
    let alert_red = ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
    let draw_arc_col = if depleted { alert_red } else { arc_col };
    let r = (outer_radius - stroke_w * 0.5).max(8.0 * s);
    let track_ratio = if skin.is_dark { 0.22 } else { 0.16 };
    let track_raw = mix_tint(skin.surface, draw_arc_col, track_ratio);
    let track_col = Color32::from_rgb(track_raw.r(), track_raw.g(), track_raw.b());

    painter.circle_stroke(center, r, Stroke::new(stroke_w, track_col));
    paint_ring_arc(painter, center, r, stroke_w, fraction, draw_arc_col);

    let inner_clear_w = ((outer_radius - stroke_w) * 2.0 - 6.0 * s).max(26.0 * s);
    let center_col = if depleted {
        alert_red
    } else {
        skin.text_primary
    };
    let sub_col = if depleted {
        alert_red
    } else {
        skin.text_secondary
    };

    let g_sub = if center_sub.is_empty() {
        None
    } else {
        Some(fit_single_line_galley(
            painter,
            center_sub,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            sub_col,
            inner_clear_w,
        ))
    };

    if let Some(num_str) = center_primary.strip_suffix('%') {
        let num_font = if num_str.len() >= 3 {
            tfont(Surface::Panel, TypeRole::Title2, s)
        } else {
            tfont(Surface::Panel, TypeRole::Numeral, s)
        };
        let g_num = painter.layout_no_wrap(num_str.to_string(), num_font, center_col);
        let g_pct = painter.layout_no_wrap(
            "%".to_string(),
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            center_col,
        );
        let gap_x = 1.0 * s;
        let total_w = g_num.size().x + gap_x + g_pct.size().x;
        if total_w <= inner_clear_w + 4.0 * s {
            let num_ink_h = g_num.mesh_bounds.height().max(g_num.size().y * 0.72);
            let (sub_ink_h, gap_y) = match &g_sub {
                Some(gs) => (gs.mesh_bounds.height().max(gs.size().y * 0.72), 3.0 * s),
                None => (0.0, 0.0),
            };
            let total_h = num_ink_h + gap_y + sub_ink_h;
            let top_ink_y = center.y - total_h * 0.5;
            let num_pos_y = top_ink_y - g_num.mesh_bounds.min.y;
            let baseline_y = num_pos_y + g_num.mesh_bounds.max.y;
            let pct_pos_y = baseline_y - g_pct.mesh_bounds.max.y;
            let left_x = center.x - total_w * 0.5;

            paint_crisp_galley(
                painter,
                Pos2::new(left_x, num_pos_y),
                g_num.clone(),
                center_col,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(left_x + g_num.size().x + gap_x, pct_pos_y),
                g_pct,
                center_col,
            );
            if let Some(gs) = g_sub {
                let sub_pos_y = (top_ink_y + num_ink_h + gap_y) - gs.mesh_bounds.min.y;
                paint_crisp_galley(
                    painter,
                    Pos2::new(center.x - gs.size().x * 0.5, sub_pos_y),
                    gs,
                    sub_col,
                );
            }
            return;
        }
    }

    let mut g_main = painter.layout_no_wrap(
        center_primary.to_string(),
        tfont(Surface::Panel, TypeRole::Title2, s),
        center_col,
    );
    for role in [TypeRole::Headline, TypeRole::Body, TypeRole::Callout, TypeRole::Caption] {
        if g_main.size().x <= inner_clear_w {
            break;
        }
        g_main = painter.layout_no_wrap(
            center_primary.to_string(),
            tfont_w(Surface::Panel, role, Weight::Bold, s),
            center_col,
        );
    }

    let main_ink_h = g_main.mesh_bounds.height().max(g_main.size().y * 0.72);
    let (sub_ink_h, gap_y) = match &g_sub {
        Some(gs) => (gs.mesh_bounds.height().max(gs.size().y * 0.72), 3.0 * s),
        None => (0.0, 0.0),
    };
    let total_h = main_ink_h + gap_y + sub_ink_h;
    let top_ink_y = center.y - total_h * 0.5;
    let main_pos_y = top_ink_y - g_main.mesh_bounds.min.y;
    paint_crisp_galley(
        painter,
        Pos2::new(center.x - g_main.size().x * 0.5, main_pos_y),
        g_main,
        center_col,
    );
    if let Some(gs) = g_sub {
        let sub_pos_y = (top_ink_y + main_ink_h + gap_y) - gs.mesh_bounds.min.y;
        paint_crisp_galley(
            painter,
            Pos2::new(center.x - gs.size().x * 0.5, sub_pos_y),
            gs,
            sub_col,
        );
    }
}

fn paint_ring_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_w: f32,
    fraction: f32,
    color: Color32,
) {
    let f = fraction.clamp(0.0, 1.0);
    if f <= 0.004 {
        return;
    }
    if f >= 0.996 {
        painter.circle_stroke(center, radius, Stroke::new(stroke_w, color));
        return;
    }
    let steps = ((f * 64.0).ceil() as usize).clamp(12, 64);
    let sweep = TAU * f;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = -FRAC_PI_2 + sweep * (i as f32 / steps as f32);
        pts.push(center + Vec2::new(radius * a.cos(), radius * a.sin()));
    }
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        painter.circle_filled(first, stroke_w * 0.5, color);
        painter.circle_filled(last, stroke_w * 0.5, color);
    }
    painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
}

fn paint_ai_empty_gauge_art(painter: &egui::Painter, rect: Rect, skin: &DesktopSkinPalette, s: f32) {
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.42).max(11.0 * s);
    painter.circle_stroke(
        c,
        r,
        Stroke::new((2.2 * s).max(1.2), skin.rail_track),
    );
    paint_ring_arc(painter, c, r, 2.6 * s, 0.72, skin.text_secondary);
    paint_ring_arc(
        painter,
        c,
        (r - 4.8 * s).max(4.5 * s),
        2.0 * s,
        0.48,
        skin.text_muted,
    );
    paint_sparkle_4pt(painter, c, 4.4 * s, skin.text_primary);
    paint_sparkle_4pt(
        painter,
        c + Vec2::new(r * 0.72, -r * 0.68),
        2.5 * s,
        skin.text_muted,
    );
}

/// 主操作胶囊：严格使用 `skin.neutral_chip` 不透明填充、`0` 描边、高度夹在 `22.5..=29.0pt`。
fn quota_primary_pill(ui: &mut egui::Ui, label: &str, s: f32) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let fg = skin.text_primary;
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
        fg,
    );
    let h = (24.5 * s).clamp(22.5, 29.0);
    let sz = Vec2::new(g.size().x + 18.0 * s, h);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            mix_tint(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(
            rect,
            sz.y * 0.5,
            Color32::from_rgb(bg.r(), bg.g(), bg.b()),
        );
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 紧凑辅助胶囊（翻页箭头 / 异常重试 / 检查配置，零描边）。
fn quota_compact_chip(ui: &mut egui::Ui, label: &str, active: bool, s: f32) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let base_fg = if active {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        base_fg,
    );
    let sz = Vec2::new((g.size().x + 12.0 * s).max(22.0 * s), 22.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let r = sz.y * 0.5;
        let fg = if active || resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let bg = if active {
            skin.selected_pill
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter()
            .rect_filled(rect, r, Color32::from_rgb(bg.r(), bg.g(), bg.b()));
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 顶栏右侧圆形矢量刷新按钮（20pt 工具条内紧凑对齐，刷新中连续旋转）。
fn quota_refresh_icon_btn(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    s: f32,
    spin_rad: f32,
    spinning: bool,
) -> egui::Response {
    let sz = Vec2::splat(19.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "刷新额度")
    });
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            let bg = if resp.is_pointer_button_down_on() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            ui.painter().circle_filled(
                rect.center(),
                sz.x * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
        }
        let icon_col = if resp.hovered() || spinning {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        island_paint::paint_reset_spin(
            ui.painter(),
            rect.center(),
            spin_rad,
            icon_col,
            0.82 * s,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 顶栏 20pt 账号分页翻页轻按钮（‹ / ›）。
fn quota_strip_nav_btn(
    ui: &mut egui::Ui,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let sz = Vec2::splat(18.0 * s);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            let bg = if resp.is_pointer_button_down_on() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            ui.painter().circle_filled(
                rect.center(),
                sz.x * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
        }
        let fg = if resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let g = ui.painter().layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
            fg,
        );
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 选取主视图展示的核心配额窗口（保证左环百分比、左标题与重置时间 100% 同源）：
/// 1. 若存在已用尽窗口（`remaining_pct <= 0.05`），优先提示最短周期的耗尽窗口；
/// 2. 否则选取周期最长的核心配额窗口（例如 7 天优先于 5 小时），并列时取首项。
pub(crate) fn select_primary_window(windows: &[AiQuotaWindow]) -> Option<&AiQuotaWindow> {
    if windows.is_empty() {
        return None;
    }
    if let Some(dep) = windows
        .iter()
        .filter(|w| w.remaining_pct <= 0.05)
        .min_by_key(|w| w.window_secs.unwrap_or(i64::MAX))
    {
        return Some(dep);
    }
    windows
        .iter()
        .enumerate()
        .max_by(|(idx_a, a), (idx_b, b)| {
            let sa = a.window_secs.unwrap_or(0);
            let sb = b.window_secs.unwrap_or(0);
            sa.cmp(&sb).then_with(|| idx_b.cmp(idx_a))
        })
        .map(|(_, w)| w)
}

/// 将短窗口标签规范化为清晰可读的主标题（如 `"7天"` -> `"7 天额度"`，`"5小时"` -> `"5 小时额度"`）。
pub(crate) fn format_primary_window_title(win: &AiQuotaWindow) -> String {
    let trimmed = win.label.trim();
    if trimmed.is_empty() {
        return "当前额度".to_string();
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    match compact.as_str() {
        "7天" | "周额度" | "本周" | "7天额度" => "7 天额度".to_string(),
        "5小时" | "5小时额度" => "5 小时额度".to_string(),
        "24小时" | "1天" | "今日" | "24小时额度" => "24 小时额度".to_string(),
        "30天" | "月额度" | "本月" | "30天额度" => "30 天额度".to_string(),
        _ => {
            if trimmed.ends_with("额度")
                || trimmed.ends_with("配额")
                || trimmed.ends_with("用量")
                || trimmed.ends_with("点数")
            {
                trimmed.to_string()
            } else {
                format!("{trimmed}额度")
            }
        }
    }
}

/// 格式化重置时间（如 `周三 03:41 重置`；同一自然日则显示 `今日 HH:MM 重置`；无时间戳时返回空串）。
pub(crate) fn format_reset_schedule(reset_at_ts: Option<i64>, now_ts: i64) -> String {
    let Some(reset_ts) = reset_at_ts else {
        return String::new();
    };
    let Some(reset_dt) = Local.timestamp_opt(reset_ts, 0).single() else {
        return String::new();
    };
    let hm = reset_dt.format("%H:%M");
    if let Some(now_dt) = Local.timestamp_opt(now_ts, 0).single() {
        if reset_dt.date_naive() == now_dt.date_naive() {
            return format!("今日 {hm} 重置");
        }
    }
    let wd = match reset_dt.weekday() {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    };
    format!("{wd} {hm} 重置")
}

/// 生成顶栏右侧更新时间标签与是否缓存态标记。
pub(crate) fn format_strip_status_text(
    status: Option<&AiAccountStatus>,
    refreshing: bool,
    recent_hint: bool,
) -> (String, bool) {
    if refreshing {
        return ("同步中…".to_string(), false);
    }
    match status {
        Some(AiAccountStatus::Stale { snapshot, .. }) => {
            let hm = (snapshot.updated_at_ts > 0)
                .then(|| {
                    Local
                        .timestamp_opt(snapshot.updated_at_ts, 0)
                        .single()
                        .map(|dt| dt.format("%H:%M").to_string())
                })
                .flatten();
            match hm {
                Some(t) => (format!("缓存 {t}"), true),
                None => ("缓存记录".to_string(), true),
            }
        }
        Some(AiAccountStatus::Live(snap)) => {
            let hm = (snap.updated_at_ts > 0)
                .then(|| {
                    Local
                        .timestamp_opt(snap.updated_at_ts, 0)
                        .single()
                        .map(|dt| dt.format("%H:%M").to_string())
                })
                .flatten();
            match hm {
                Some(t) => (format!("{t} 更新"), false),
                None => ("已同步".to_string(), false),
            }
        }
        Some(AiAccountStatus::Error(_)) => ("同步异常".to_string(), false),
        Some(AiAccountStatus::Loading) | None => {
            if recent_hint {
                ("已同步".to_string(), false)
            } else {
                ("同步中…".to_string(), false)
            }
        }
    }
}

struct DetailMetricRow {
    label: String,
    value: String,
    alert_used_pct: Option<f32>,
}

struct RightDetailModel {
    title: &'static str,
    rows: Vec<DetailMetricRow>,
}

fn build_right_detail_model(
    acc: &AiAccount,
    snap: &AiAccountSnapshot,
    mode: AiDisplayMode,
) -> RightDetailModel {
    // Case A: 本机 Token（优先对齐图 1）
    if let Some(tok) = &snap.local_tokens {
        return RightDetailModel {
            title: "本机 Token",
            rows: vec![
                DetailMetricRow {
                    label: "今日".to_string(),
                    value: format_compact_tokens(tok.today_tokens),
                    alert_used_pct: None,
                },
                DetailMetricRow {
                    label: "近 7 天".to_string(),
                    value: format_compact_tokens(tok.week_tokens),
                    alert_used_pct: None,
                },
            ],
        };
    }

    // Case B: 多窗口明细
    if snap.windows.len() >= 2 {
        let mut sorted: Vec<&AiQuotaWindow> = snap.windows.iter().collect();
        sorted.sort_by_key(|w| w.window_secs.unwrap_or(i64::MAX));
        let rows = sorted
            .into_iter()
            .take(2)
            .map(|win| {
                let used = win.used_pct();
                let val = if let Some((rem, lim, unit)) = &win.count_detail {
                    match mode {
                        AiDisplayMode::Remaining => format!("{:.0}/{:.0}{unit}", rem, lim),
                        AiDisplayMode::Used => {
                            format!("{:.0}/{:.0}{unit}", (lim - rem).max(0.0), lim)
                        }
                    }
                } else {
                    format!("{:.0}%", win.display_pct(mode).round())
                };
                DetailMetricRow {
                    label: win.label.clone(),
                    value: val,
                    alert_used_pct: (win.remaining_pct <= 0.05 || used >= 70.0).then_some(used),
                }
            })
            .collect();
        return RightDetailModel {
            title: "窗口明细",
            rows,
        };
    }

    // Case C: 钱包 / API 余额
    if let Some(wallet) = &snap.wallet {
        let depleted = !wallet.unlimited && wallet.remaining <= 0.0;
        let bal_val = if wallet.unlimited {
            "无限".to_string()
        } else {
            format_money(&wallet.currency_symbol, wallet.remaining)
        };
        let mut rows = vec![DetailMetricRow {
            label: "当前余额".to_string(),
            value: bal_val,
            alert_used_pct: depleted.then_some(100.0),
        }];
        if let Some(d) = wallet.today_spend {
            rows.push(DetailMetricRow {
                label: "今日消耗".to_string(),
                value: format_money(&wallet.currency_symbol, d),
                alert_used_pct: None,
            });
        } else if let Some(m) = wallet.month_spend {
            rows.push(DetailMetricRow {
                label: "本月消耗".to_string(),
                value: format_money(&wallet.currency_symbol, m),
                alert_used_pct: None,
            });
        } else if let Some(g) = wallet.granted {
            rows.push(DetailMetricRow {
                label: "赠金".to_string(),
                value: format_money(&wallet.currency_symbol, g),
                alert_used_pct: None,
            });
        } else if let Some(t) = wallet.topped_up {
            rows.push(DetailMetricRow {
                label: if t < 0.0 { "现金" } else { "充值" }.to_string(),
                value: format_money(&wallet.currency_symbol, t),
                alert_used_pct: None,
            });
        } else {
            rows.push(DetailMetricRow {
                label: "满额基准".to_string(),
                value: format_money(&wallet.currency_symbol, acc.target_balance),
                alert_used_pct: None,
            });
        }
        return RightDetailModel {
            title: "账户余额",
            rows,
        };
    }

    // Case D: 单窗口配额详情
    if let Some(win) = snap.windows.first() {
        let row1 = match mode {
            AiDisplayMode::Remaining => DetailMetricRow {
                label: "已用占比".to_string(),
                value: format!("{:.0}%", win.used_pct().round()),
                alert_used_pct: (win.used_pct() >= 70.0).then_some(win.used_pct()),
            },
            AiDisplayMode::Used => DetailMetricRow {
                label: "可用占比".to_string(),
                value: format!("{:.0}%", win.remaining_pct.clamp(0.0, 100.0).round()),
                alert_used_pct: (win.remaining_pct <= 30.0).then_some(win.used_pct()),
            },
        };
        let row2 = if let Some((rem, lim, unit)) = &win.count_detail {
            let (lbl, num) = match mode {
                AiDisplayMode::Remaining => ("剩余次数", *rem),
                AiDisplayMode::Used => ("已用次数", (lim - rem).max(0.0)),
            };
            DetailMetricRow {
                label: lbl.to_string(),
                value: format!("{:.0}/{:.0}{unit}", num, lim),
                alert_used_pct: None,
            }
        } else {
            DetailMetricRow {
                label: "当前方案".to_string(),
                value: if snap.plan.trim().is_empty() {
                    "实时同步".to_string()
                } else {
                    snap.plan.trim().to_string()
                },
                alert_used_pct: None,
            }
        };
        return RightDetailModel {
            title: "配额详情",
            rows: vec![row1, row2],
        };
    }

    RightDetailModel {
        title: "配额详情",
        rows: vec![
            DetailMetricRow {
                label: "状态".to_string(),
                value: "已同步".to_string(),
                alert_used_pct: None,
            },
            DetailMetricRow {
                label: "方案".to_string(),
                value: if snap.plan.trim().is_empty() {
                    "实时同步".to_string()
                } else {
                    snap.plan.trim().to_string()
                },
                alert_used_pct: None,
            },
        ],
    }
}

impl PawPanelState {
    pub(super) fn render_tab_ai_quota(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let cfg = &body.settings.ai_quota;

        if !cfg.enabled {
            self.render_ai_quota_empty_card(
                ui,
                &skin,
                s,
                "AI 额度监控已关闭",
                "开启后实时同步 Codex、Claude、API 与中转站余量",
                None,
                ("开启 AI 额度", true),
                close_now,
                out,
            );
            return;
        }

        let enabled_accounts = cfg.enabled_accounts();
        if enabled_accounts.is_empty() {
            self.render_ai_quota_empty_card(
                ui,
                &skin,
                s,
                "还没有连接 AI 账号",
                "免配置识别 Codex / Claude / Kimi，或接入 API 与中转站",
                Some("识别本机"),
                ("添加账号", false),
                close_now,
                out,
            );
            return;
        }

        let selected_idx = enabled_accounts
            .iter()
            .position(|a| a.id == cfg.selected_account_id)
            .unwrap_or(0);
        let active_acc = enabled_accounts[selected_idx];
        let quota_state = self.ai_quota_snapshot.clone();
        let refreshing = quota_state.as_ref().is_some_and(|q| q.refreshing);
        let status = quota_state
            .as_ref()
            .and_then(|q| q.statuses.get(&active_acc.id));

        let recent_hint = self
            .ai_refresh_feedback_until
            .is_some_and(|until| Instant::now() < until);
        if recent_hint {
            out.animating = true;
        } else {
            self.ai_refresh_feedback_until = None;
        }

        // 严格控制本页垂直总高度：顶栏 20pt + 间距 4pt + 主体 86pt = 110pt (<= 114pt 预算)
        ui.spacing_mut().item_spacing.y = 0.0;

        // 1. 顶部 20pt 精简工具条：左侧账号页签（单账号轻量品牌标 / 多账号下划线页签）+ 右侧时间与刷新钮
        self.render_ai_account_strip(
            ui,
            &skin,
            s,
            &enabled_accounts,
            selected_idx,
            status,
            refreshing,
            recent_hint,
            body.settings.paw_reduce_motion,
            out,
        );
        ui.add_space(4.0 * s);

        // 2. 统一 86pt 仪表主体：左环 + 中央核心窗口元信息 + 可见细竖线 + 右侧明细列
        self.render_ai_account_bento(
            ui,
            &skin,
            s,
            body.now.timestamp(),
            active_acc,
            cfg.display_mode,
            status,
            close_now,
            out,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ai_quota_empty_card(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        title: &str,
        subtitle: &str,
        discover_btn: Option<&str>,
        settings_btn: (&str, bool),
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let avail_w = ui.available_width().max(200.0 * s);
        let card_h = 108.0 * s;
        let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());

        paint_dashed_rounded_rect(
            ui.painter(),
            card_rect.shrink(1.0 * s),
            11.5 * s,
            1.05 * s,
            mix_tint(skin.stage_border, skin.text_muted, 0.36),
            5.5 * s,
            4.0 * s,
            0.0,
        );

        let inner = card_rect.shrink2(Vec2::new(14.0 * s, 10.0 * s));
        let art_rect = Rect::from_center_size(
            Pos2::new(inner.left() + 22.0 * s, inner.center().y),
            Vec2::splat(42.0 * s),
        );
        paint_ai_empty_gauge_art(ui.painter(), art_rect, skin, s);

        let block_h = 68.0 * s;
        let right_left = (art_rect.right() + 12.0 * s).min(inner.right());
        let right_rect = Rect::from_min_size(
            Pos2::new(right_left, inner.center().y - block_h * 0.5),
            Vec2::new((inner.right() - right_left).max(40.0 * s), block_h),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0 * s;
                quota_text_line(
                    ui,
                    title,
                    tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                    skin.text_primary,
                );
                quota_text_line(
                    ui,
                    subtitle,
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    skin.text_secondary,
                );
                ui.add_space(4.5 * s);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.5 * s;
                    if let Some(disc_lbl) = discover_btn {
                        if quota_primary_pill(ui, disc_lbl, s).clicked() {
                            out.commands.push(StageCommand::DiscoverAiQuotaAccounts);
                        }
                    }
                    let open_settings = if settings_btn.1 {
                        quota_primary_pill(ui, settings_btn.0, s).clicked()
                    } else {
                        quota_compact_chip(ui, settings_btn.0, false, s).clicked()
                    };
                    if open_settings {
                        out.commands
                            .push(StageCommand::OpenSettingsSection(SettingsSection::AiQuota));
                        *close_now = true;
                    }
                });
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ai_account_strip(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        accounts: &[&AiAccount],
        selected_idx: usize,
        status: Option<&AiAccountStatus>,
        refreshing: bool,
        recent_hint: bool,
        reduce_motion: bool,
        out: &mut PawFrameOutput,
    ) {
        let total = accounts.len();
        let mut select_id: Option<String> = None;
        let mut do_refresh = false;

        let (status_txt, is_stale) = format_strip_status_text(status, refreshing, recent_hint);
        let spinning = (refreshing || recent_hint) && !reduce_motion;
        let spin_rad = if spinning {
            out.animating = true;
            ((ui.ctx().input(|i| i.time) as f32) * 5.2).rem_euclid(TAU)
        } else {
            0.0
        };

        let strip_scope = ui.scope(|ui| {
            split_row(
                ui,
                20.0 * s,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * s;
                    let avail = ui.available_width();
                    if total == 1 {
                        let acc = accounts[0];
                        let eff_rgb = acc.effective_rgb();
                        let brand_col = ensure_contrast_over(
                            Color32::from_rgb(eff_rgb[0], eff_rgb[1], eff_rgb[2]),
                            skin.surface,
                            3.2,
                        );
                        let (dot_r, _) =
                            ui.allocate_exact_size(Vec2::new(8.0 * s, 20.0 * s), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_r.center(), 3.0 * s, brand_col);
                        let g = fit_label_to_px(
                            ui,
                            acc.display_name(),
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            (avail - 14.0 * s).max(24.0 * s),
                            skin.text_primary,
                        );
                        let (tr, _) = ui.allocate_exact_size(
                            Vec2::new(g.size().x, 20.0 * s),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(tr.left(), tr.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_primary,
                        );
                        return;
                    }

                    let per_page = if total > 4 {
                        if avail < 220.0 * s { 3 } else { 4 }
                    } else if total > 3 && avail < 200.0 * s {
                        3
                    } else {
                        4
                    };
                    let page_start = if total <= per_page {
                        0
                    } else {
                        (selected_idx / per_page) * per_page
                    };
                    let shown_end = (page_start + per_page).min(total);
                    let shown_cnt = (shown_end - page_start).max(1) as f32;
                    let show_nav = total > per_page;
                    let nav_arrows_w = if show_nav { 48.0 * s } else { 0.0 };
                    let gaps_w = (shown_cnt - 1.0).max(0.0) * 6.0 * s;
                    let max_tab_w = ((avail - nav_arrows_w - gaps_w) / shown_cnt).max(36.0 * s);

                    if show_nav && quota_strip_nav_btn(ui, "‹", skin, s).clicked() {
                        let prev = (selected_idx + total - 1) % total;
                        select_id = Some(accounts[prev].id.clone());
                    }
                    for acc in &accounts[page_start..shown_end] {
                        let is_sel = acc.id == accounts[selected_idx].id;
                        let eff_rgb = acc.effective_rgb();
                        if account_tab_btn(
                            ui,
                            acc.display_name(),
                            max_tab_w,
                            eff_rgb,
                            is_sel,
                            skin,
                            s,
                        )
                        .clicked()
                            && !is_sel
                        {
                            select_id = Some(acc.id.clone());
                        }
                    }
                    if show_nav && quota_strip_nav_btn(ui, "›", skin, s).clicked() {
                        let next = (selected_idx + 1) % total;
                        select_id = Some(accounts[next].id.clone());
                    }
                },
                |ui| {
                    // split_row 右侧为 right_to_left：先放最右侧的刷新图标，再放紧邻其左的时间戳
                    ui.spacing_mut().item_spacing.x = 4.0 * s;
                    if quota_refresh_icon_btn(ui, skin, s, spin_rad, refreshing || recent_hint)
                        .clicked()
                        && !refreshing
                    {
                        do_refresh = true;
                    }
                    let ts_col = if is_stale {
                        ensure_contrast_over(
                            Color32::from_rgb(0xF5, 0x9E, 0x0B),
                            skin.surface,
                            3.5,
                        )
                    } else {
                        skin.text_muted
                    };
                    paint_crisp_tag_text(ui, &status_txt, TypeRole::Footnote, s, ts_col);
                },
            );
        });

        if total > 1 && ui.rect_contains_pointer(strip_scope.response.rect) {
            super::mark_panel_wheel_owned(ui.ctx());
            if select_id.is_none() {
                let wheel = ui.input(|i| i.raw_scroll_delta.y + i.raw_scroll_delta.x);
                if wheel.abs() >= 12.0 {
                    let next = if wheel < 0.0 {
                        (selected_idx + 1) % total
                    } else {
                        (selected_idx + total - 1) % total
                    };
                    select_id = Some(accounts[next].id.clone());
                    ui.ctx().input_mut(|i| {
                        i.raw_scroll_delta = Vec2::ZERO;
                        i.smooth_scroll_delta = Vec2::ZERO;
                    });
                }
            }
        }
        if let Some(id) = select_id {
            self.measured_tab_panel_h = None;
            out.commands.push(StageCommand::SelectAiQuotaAccount(id));
        }
        if do_refresh {
            self.ai_refresh_feedback_until = Some(Instant::now() + Duration::from_millis(1200));
            out.commands.push(StageCommand::RefreshAiQuota);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ai_account_bento(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        now_ts: i64,
        acc: &AiAccount,
        mode: AiDisplayMode,
        status: Option<&AiAccountStatus>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(200.0 * s);
        let body_h = 86.0 * s;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let outer_radius = (31.5 * s).min(body_h * 0.40);
        let ring_left = body_rect.left() + 3.0 * s;
        let ring_center = Pos2::new(ring_left + outer_radius, body_rect.center().y);
        let ring_hit_rect = Rect::from_center_size(ring_center, Vec2::splat(outer_radius * 2.0));

        let min_div_x = body_rect.left() + outer_radius * 2.0 + 110.0 * s;
        let max_div_x = body_rect.right() - 114.0 * s;
        let ideal_div_x = body_rect.left() + body_rect.width() * 0.58;
        let div_x = if min_div_x <= max_div_x {
            ideal_div_x.clamp(min_div_x, max_div_x)
        } else {
            ideal_div_x
        };

        // 居中 1px 清晰竖向分隔线（深浅皮肤均有稳定柔对比度，上下各内收 10pt）
        let divider_col = mix_tint(
            skin.surface,
            skin.text_muted,
            if skin.is_dark { 0.24 } else { 0.22 },
        );
        ui.painter().line_segment(
            [
                Pos2::new(div_x, body_rect.top() + 10.0 * s),
                Pos2::new(div_x, body_rect.bottom() - 10.0 * s),
            ],
            Stroke::new(1.0_f32, divider_col),
        );

        let meta_left = (ring_center.x + outer_radius + 12.0 * s).min(div_x - 16.0 * s);
        let meta_right = (div_x - 10.0 * s).max(meta_left + 12.0 * s);
        let right_left = (div_x + 12.0 * s).min(body_rect.right() - 24.0 * s);
        let right_right = (body_rect.right() - 2.0 * s).max(right_left + 12.0 * s);

        let brand_rgb = acc.effective_rgb();

        match status.unwrap_or(&AiAccountStatus::Loading) {
            AiAccountStatus::Loading => {
                let arc_col = quota_semantic_color(0.0, brand_rgb, skin);
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    5.0 * s,
                    0.0,
                    arc_col,
                    false,
                    skin,
                    s,
                    "…",
                    "读取中",
                );
                paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    acc.display_name(),
                    "",
                    "正在安全同步最新额度…",
                    None,
                    brand_rgb,
                    skin,
                    s,
                );
                let loading_model = RightDetailModel {
                    title: "同步状态",
                    rows: vec![
                        DetailMetricRow {
                            label: "渠道".to_string(),
                            value: acc.provider.label().to_string(),
                            alert_used_pct: None,
                        },
                        DetailMetricRow {
                            label: "状态".to_string(),
                            value: "读取中…".to_string(),
                            alert_used_pct: None,
                        },
                    ],
                };
                render_right_detail_column(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(right_left, body_rect.top()),
                        Pos2::new(right_right, body_rect.bottom()),
                    ),
                    &loading_model,
                    brand_rgb,
                    skin,
                    s,
                );
            }
            AiAccountStatus::Error(err_msg) => {
                let alert_red =
                    ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    5.0 * s,
                    0.0,
                    alert_red,
                    true,
                    skin,
                    s,
                    "!",
                    "需关注",
                );
                paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    acc.display_name(),
                    "",
                    err_msg,
                    None,
                    brand_rgb,
                    skin,
                    s,
                );
                let right_rect = Rect::from_min_max(
                    Pos2::new(right_left, body_rect.top()),
                    Pos2::new(right_right, body_rect.bottom()),
                );
                let block_h = 46.0 * s;
                let block_rect = Rect::from_min_size(
                    Pos2::new(right_rect.left(), right_rect.center().y - block_h * 0.5),
                    Vec2::new(right_rect.width(), block_h),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 7.0 * s;
                        quota_text_line(
                            ui,
                            "同步异常",
                            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0 * s;
                            if quota_compact_chip(ui, "重试", false, s).clicked() {
                                self.ai_refresh_feedback_until =
                                    Some(Instant::now() + Duration::from_millis(1200));
                                out.commands.push(StageCommand::RefreshAiQuota);
                            }
                            if quota_compact_chip(ui, "检查配置", false, s).clicked() {
                                out.commands.push(StageCommand::OpenSettingsSection(
                                    SettingsSection::AiQuota,
                                ));
                                *close_now = true;
                            }
                        });
                    });
                });
            }
            AiAccountStatus::Live(snap) | AiAccountStatus::Stale { snapshot: snap, .. } => {
                let stale_reason = match status {
                    Some(AiAccountStatus::Stale { reason, .. }) => Some(reason.as_str()),
                    _ => None,
                };
                let (ring_frac, ring_used_pct, center_main, center_sub, depleted) =
                    hero_ring_metrics(snap, acc, mode);
                let arc_col = quota_semantic_color(ring_used_pct, brand_rgb, skin);

                let ring_resp = ui
                    .interact(
                        ring_hit_rect,
                        ui.id().with(("ai_quota_hero_ring", &acc.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                ring_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        match mode {
                            AiDisplayMode::Remaining => "切换为已用额度",
                            AiDisplayMode::Used => "切换为可用额度",
                        },
                    )
                });
                if ring_resp.clicked() {
                    out.commands.push(StageCommand::ToggleAiQuotaDisplayMode);
                }

                let stroke_w = if ring_resp.hovered() {
                    5.3 * s
                } else {
                    5.0 * s
                };
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    stroke_w,
                    ring_frac,
                    arc_col,
                    depleted,
                    skin,
                    s,
                    &center_main,
                    &center_sub,
                );

                // 中央核心元信息：主窗口标题 + 轻染套餐徽章 + 重置时间 + 可选次窗口细进度条
                let primary_win = select_primary_window(&snap.windows);
                let secondary_win = if snap.local_tokens.is_some() && snap.windows.len() >= 2 {
                    primary_win.and_then(|primary| {
                        snap.windows
                            .iter()
                            .find(|w| !std::ptr::eq(*w, primary))
                            .map(|w| SecondaryWindowBar {
                                label: w.label.as_str(),
                                shown_pct: w.display_pct(mode).clamp(0.0, 100.0),
                                used_pct: w.used_pct(),
                            })
                    })
                } else {
                    None
                };

                let (meta_title, meta_sub) = if let Some(win) = primary_win {
                    let title = format_primary_window_title(win);
                    let sched = format_reset_schedule(win.reset_at_ts, now_ts);
                    let sub = if !sched.is_empty() {
                        sched
                    } else {
                        let cd = format_reset_countdown(win.reset_at_ts, now_ts);
                        if !cd.is_empty() {
                            cd
                        } else if let Some(reason) = stale_reason {
                            format!("缓存：{reason}")
                        } else {
                            "持续滚动周期".to_string()
                        }
                    };
                    (title, sub)
                } else if let Some(wallet) = &snap.wallet {
                    let sub = if wallet.unlimited {
                        "无限额度令牌".to_string()
                    } else if wallet.remaining < 0.0 {
                        "余额欠费 · 请充值".to_string()
                    } else if wallet.remaining <= 0.0 {
                        "余额已耗尽".to_string()
                    } else {
                        format!(
                            "满额基准 {}",
                            format_money(&wallet.currency_symbol, acc.target_balance)
                        )
                    };
                    (acc.display_name().to_string(), sub)
                } else if snap.local_tokens.is_some() {
                    (acc.display_name().to_string(), "纯本地统计".to_string())
                } else {
                    (
                        acc.display_name().to_string(),
                        stale_reason
                            .map(|r| format!("缓存：{r}"))
                            .unwrap_or_else(|| "已同步".to_string()),
                    )
                };

                paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    &meta_title,
                    snap.plan.trim(),
                    &meta_sub,
                    secondary_win,
                    brand_rgb,
                    skin,
                    s,
                );

                // 右栏明细（Case A/B/C/D）
                let detail_model = build_right_detail_model(acc, snap, mode);
                render_right_detail_column(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(right_left, body_rect.top()),
                        Pos2::new(right_right, body_rect.bottom()),
                    ),
                    &detail_model,
                    brand_rgb,
                    skin,
                    s,
                );
            }
        }
    }
}

/// 统一计算大进度环的弧度占比、语义已用比、中心主数值、副标签与耗尽态。
fn hero_ring_metrics(
    snap: &AiAccountSnapshot,
    acc: &AiAccount,
    mode: AiDisplayMode,
) -> (f32, f32, String, String, bool) {
    let mode_sub = match mode {
        AiDisplayMode::Remaining => "可用额度",
        AiDisplayMode::Used => "已用额度",
    };

    if let Some(win) = select_primary_window(&snap.windows) {
        let depleted = win.remaining_pct <= 0.05;
        let used = win.used_pct();
        let shown = win.display_pct(mode).clamp(0.0, 100.0);
        let pct_int = shown.round() as i32;
        let sub = if depleted && mode == AiDisplayMode::Remaining {
            "已用尽".to_string()
        } else {
            mode_sub.to_string()
        };
        return (shown / 100.0, used, format!("{pct_int}%"), sub, depleted);
    }

    if let Some(w) = &snap.wallet {
        if w.unlimited {
            return (1.0, 0.0, "∞".to_string(), "无限额度".to_string(), false);
        }
        if w.remaining < 0.0 {
            return (0.0, 100.0, "欠费".to_string(), "需充值".to_string(), true);
        }
        if w.remaining <= 0.0 {
            return (0.0, 100.0, "0%".to_string(), "已耗尽".to_string(), true);
        }
        let rem_pct =
            ((w.remaining / acc.target_balance.max(1.0)) * 100.0).clamp(0.0, 100.0) as f32;
        let used = (100.0 - rem_pct).clamp(0.0, 100.0);
        let shown = match mode {
            AiDisplayMode::Remaining => rem_pct,
            AiDisplayMode::Used => used,
        };
        return (
            shown / 100.0,
            used,
            format!("{:.0}%", shown.round()),
            mode_sub.to_string(),
            false,
        );
    }

    if let Some(tok) = &snap.local_tokens {
        let frac = if tok.today_tokens > 0 {
            let denom = tok.week_tokens.max(tok.today_tokens).max(1) as f32;
            (tok.today_tokens as f32 / denom).clamp(0.12, 1.0)
        } else {
            0.0
        };
        return (
            frac,
            0.0,
            format_compact_tokens(tok.today_tokens),
            "今日用量".to_string(),
            false,
        );
    }

    (0.0, 0.0, "--".to_string(), mode_sub.to_string(), false)
}

struct SecondaryWindowBar<'a> {
    label: &'a str,
    shown_pct: f32,
    used_pct: f32,
}

/// 在大圆环右侧垂直居中绘制核心窗口元信息：
/// - 第 1 行：13.5pt Semibold 主窗口标题 + 5.5pt 间距 + 17pt 轻染套餐徽章
/// - 第 2 行：柔和重置日程（10.8pt，向下间距 5pt）
/// - 第 3 行（可选，多窗口且右侧展示本机 Token 时）：次级窗口迷你进度条
#[allow(clippy::too_many_arguments)]
fn paint_left_meta_block(
    ui: &mut egui::Ui,
    bounds: Rect,
    title: &str,
    plan: &str,
    subtitle: &str,
    secondary_win: Option<SecondaryWindowBar<'_>>,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let row1_h = 18.5 * s;
    let gap_y = 5.0 * s;
    let row2_h = 14.5 * s;
    let show_sec = secondary_win.is_some() && bounds.width() >= 90.0 * s;
    let sec_gap = if show_sec { 6.0 * s } else { 0.0 };
    let sec_h = if show_sec { 13.0 * s } else { 0.0 };
    let total_h = row1_h + gap_y + row2_h + sec_gap + sec_h;
    let block_rect = Rect::from_min_size(
        Pos2::new(bounds.left(), bounds.center().y - total_h * 0.5),
        Vec2::new(bounds.width().max(24.0 * s), total_h),
    );

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // Row 1: 主标题 + 轻染套餐徽章
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row1_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.5 * s;
                    let has_plan = !plan.trim().is_empty();
                    let avail = ui.available_width();
                    let reserved_for_plan = if has_plan {
                        let probe = ui.painter().layout_no_wrap(
                            plan.trim().to_string(),
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            skin.text_primary,
                        );
                        (probe.size().x + 12.0 * s).min(60.0 * s) + 5.5 * s
                    } else {
                        0.0
                    };
                    let max_title_w = (avail - reserved_for_plan).max(42.0 * s);
                    let title_font = {
                        let base = tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s);
                        let probe = ui.painter().layout_no_wrap(
                            title.to_string(),
                            base.clone(),
                            skin.text_primary,
                        );
                        if probe.size().x <= max_title_w {
                            base
                        } else {
                            let mid = tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s);
                            let p2 = ui.painter().layout_no_wrap(
                                title.to_string(),
                                mid.clone(),
                                skin.text_primary,
                            );
                            if p2.size().x <= max_title_w {
                                mid
                            } else {
                                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s)
                            }
                        }
                    };
                    let title_g = fit_label_to_px(
                        ui,
                        title,
                        title_font,
                        max_title_w,
                        skin.text_primary,
                    );
                    let (tr, _) = ui.allocate_exact_size(
                        Vec2::new(title_g.size().x, row1_h),
                        Sense::hover(),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(tr.left(), tr.center().y - title_g.mesh_bounds.center().y),
                        title_g,
                        skin.text_primary,
                    );

                    if has_plan && ui.available_width() >= 24.0 * s {
                        paint_plan_badge(ui, plan.trim(), brand_rgb, skin, s);
                    }
                },
            );

            ui.add_space(gap_y);

            // Row 2: 重置时间 / 副标题
            let g_sub = fit_single_line_galley(
                ui.painter(),
                subtitle,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_secondary,
                ui.available_width().max(24.0 * s),
            );
            let (sr, _) = ui.allocate_exact_size(Vec2::new(g_sub.size().x, row2_h), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sr.left(), sr.center().y - g_sub.mesh_bounds.center().y),
                g_sub,
                skin.text_secondary,
            );

            // Row 3 (可选): 次级窗口细进度条
            if let Some(sec) = secondary_win.filter(|_| show_sec) {
                ui.add_space(sec_gap);
                let (bar_row, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), sec_h),
                    Sense::hover(),
                );
                let painter = ui.painter();
                let lbl_g = fit_label_to_px(
                    ui,
                    sec.label,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                    (bar_row.width() * 0.34).max(20.0 * s),
                    skin.text_muted,
                );
                let pct_txt = format!("{:.0}%", sec.shown_pct.round());
                let pct_g = painter.layout_no_wrap(
                    pct_txt,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_secondary,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(
                        bar_row.left(),
                        bar_row.center().y - lbl_g.mesh_bounds.center().y,
                    ),
                    lbl_g.clone(),
                    skin.text_muted,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(
                        bar_row.right() - pct_g.size().x,
                        bar_row.center().y - pct_g.mesh_bounds.center().y,
                    ),
                    pct_g.clone(),
                    skin.text_secondary,
                );
                let track_left = bar_row.left() + lbl_g.size().x + 5.5 * s;
                let track_right = bar_row.right() - pct_g.size().x - 5.5 * s;
                if track_right > track_left + 12.0 * s {
                    let bar_col = quota_semantic_color(sec.used_pct, brand_rgb, skin);
                    let track_col = mix_tint(
                        skin.surface,
                        bar_col,
                        if skin.is_dark { 0.22 } else { 0.16 },
                    );
                    let rail = Rect::from_min_max(
                        Pos2::new(track_left, bar_row.center().y - 1.75 * s),
                        Pos2::new(track_right, bar_row.center().y + 1.75 * s),
                    );
                    let r = rail.height() * 0.5;
                    painter.rect_filled(
                        rail,
                        r,
                        Color32::from_rgb(track_col.r(), track_col.g(), track_col.b()),
                    );
                    let frac = (sec.shown_pct / 100.0).clamp(0.0, 1.0);
                    if frac > 0.005 {
                        let fill_w = (rail.width() * frac).max(rail.height()).min(rail.width());
                        painter.rect_filled(
                            Rect::from_min_size(rail.min, Vec2::new(fill_w, rail.height())),
                            r,
                            bar_col,
                        );
                    }
                }
            }
        });
    });
}

/// 在右栏垂直居中绘制柔和 11pt 节标题 + 最多 2 行 `19pt` 行距键值明细（右对齐等宽数字）。
fn render_right_detail_column(
    ui: &mut egui::Ui,
    bounds: Rect,
    model: &RightDetailModel,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let header_h = 15.0 * s;
    let header_gap = 6.5 * s;
    let row_h = 19.0 * s;
    let row_cnt = model.rows.len().min(2);
    let total_h = header_h
        + if row_cnt > 0 {
            header_gap + row_cnt as f32 * row_h
        } else {
            0.0
        };
    let block_rect = Rect::from_min_size(
        Pos2::new(bounds.left(), bounds.center().y - total_h * 0.5),
        Vec2::new(bounds.width().max(32.0 * s), total_h),
    );

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let hdr_g = fit_single_line_galley(
                ui.painter(),
                model.title,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                skin.text_secondary,
                ui.available_width(),
            );
            let (hr, _) = ui.allocate_exact_size(
                Vec2::new(hdr_g.size().x, header_h),
                Sense::hover(),
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(hr.left(), hr.center().y - hdr_g.mesh_bounds.center().y),
                hdr_g,
                skin.text_secondary,
            );

            if row_cnt > 0 {
                ui.add_space(header_gap);
            }

            for row in model.rows.iter().take(2) {
                let val_col = match row.alert_used_pct {
                    Some(used) => quota_semantic_color(used, brand_rgb, skin),
                    None => skin.text_primary,
                };
                split_row(
                    ui,
                    row_h,
                    |ui| {
                        let g_key = fit_single_line_galley(
                            ui.painter(),
                            &row.label,
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            skin.text_secondary,
                            ui.available_width(),
                        );
                        let (kr, _) = ui.allocate_exact_size(
                            Vec2::new(g_key.size().x, row_h),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(kr.left(), kr.center().y - g_key.mesh_bounds.center().y),
                            g_key,
                            skin.text_secondary,
                        );
                    },
                    |ui| {
                        paint_metric_value(ui, &row.value, row_h, s, val_col);
                    },
                );
            }
        });
    });
}

fn quota_text_line(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) {
    let g = fit_single_line_galley(
        ui.painter(),
        text,
        font,
        color,
        ui.available_width().max(24.0),
    );
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    paint_crisp_galley(ui.painter(), rect.min, g, color);
}

fn paint_metric_value(ui: &mut egui::Ui, val: &str, row_h: f32, s: f32, color: Color32) {
    let max_w = ui.available_width().max(28.0);
    let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s);
    let mut g = ui.painter().layout_no_wrap(val.to_string(), font, color);
    if g.size().x > max_w {
        let fallback = tfont(Surface::Panel, TypeRole::Caption, s);
        g = fit_single_line_galley(ui.painter(), val, fallback, color, max_w);
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x, row_h), Sense::hover());
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left(), rect.center().y - g.mesh_bounds.center().y),
        g,
        color,
    );
}

fn paint_crisp_tag_text(ui: &mut egui::Ui, val: &str, role: TypeRole, s: f32, color: Color32) {
    let g = ui
        .painter()
        .layout_no_wrap(val.to_string(), tfont(Surface::Panel, role, s), color);
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    paint_crisp_galley(ui.painter(), rect.min, g, color);
}

fn fit_label_to_px(
    ui: &egui::Ui,
    label: &str,
    font: FontId,
    max_text_w: f32,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    if full.size().x <= max_text_w {
        return full;
    }
    let chars: Vec<char> = label.chars().collect();
    for take_n in (1..chars.len()).rev() {
        let candidate = format!("{}…", chars[..take_n].iter().collect::<String>());
        let g = ui.painter().layout_no_wrap(candidate, font.clone(), color);
        if g.size().x <= max_text_w || take_n == 1 {
            return g;
        }
    }
    full
}

/// 顶部 20pt 精简账号页签（对齐剪贴板筛选页签的轻量底线风格，告别厚重气泡撑高顶栏）：
/// - 选中态：清晰 Semibold 主字色 + 底部 2pt 圆角品牌强调短线；
/// - 未选中态：柔和次字色，悬停时浮现极轻柔底并提亮前景字。
fn account_tab_btn(
    ui: &mut egui::Ui,
    label: &str,
    max_tab_w: f32,
    brand_rgb: [u8; 3],
    selected: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let brand_col = ensure_contrast_over(
        Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2]),
        skin.surface,
        3.2,
    );
    let weight = if selected {
        Weight::Bold
    } else {
        Weight::Regular
    };
    let font = tfont_w(Surface::Panel, TypeRole::Body, weight, s);
    let pad_x = 5.0 * s;
    let max_text_w = (max_tab_w - pad_x * 2.0).max(16.0 * s);
    let text_col = if selected {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let g = fit_label_to_px(ui, label, font.clone(), max_text_w, text_col);
    let w = (g.size().x + pad_x * 2.0).clamp(28.0 * s, max_tab_w);
    let h = 20.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() || resp.has_focus();
        if !selected && hovered {
            let hover_rect = rect.shrink2(Vec2::new(0.0, 1.5 * s));
            ui.painter()
                .rect_filled(hover_rect, hover_rect.height() * 0.5, skin.hover_fill);
        }
        let draw_fg = if selected || hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let draw_g = if draw_fg == text_col {
            g
        } else {
            fit_label_to_px(ui, label, font, max_text_w, draw_fg)
        };
        let text_w = draw_g.size().x;
        let center = rect.center() - Vec2::new(0.0, 1.0 * s);
        paint_crisp_galley(
            ui.painter(),
            center - draw_g.mesh_bounds.center().to_vec2(),
            draw_g,
            draw_fg,
        );
        if selected {
            let line = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.bottom() - 1.2 * s),
                Vec2::new(text_w.min(24.0 * s).max(12.0 * s), 2.0 * s),
            );
            ui.painter().rect_filled(line, s, brand_col);
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_plan_badge(
    ui: &mut egui::Ui,
    plan: &str,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let brand_col = Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2]);
    let bg_raw = mix_tint(
        skin.surface,
        brand_col,
        if skin.is_dark { 0.22 } else { 0.13 },
    );
    let bg = Color32::from_rgb(bg_raw.r(), bg_raw.g(), bg_raw.b());
    let fg = if skin.is_dark {
        ensure_contrast_over(mix_tint(brand_col, Color32::WHITE, 0.26), bg, 4.5)
    } else {
        ensure_contrast_over(brand_col, bg, 4.5)
    };
    let pad_x = 6.0 * s;
    let max_text_w = (ui.available_width() - pad_x * 2.0).clamp(16.0 * s, 60.0 * s);
    let g = fit_label_to_px(
        ui,
        plan,
        tfont(Surface::Panel, TypeRole::Caption, s),
        max_text_w,
        fg,
    );
    let h = 17.0 * s;
    let sz = Vec2::new(g.size().x + pad_x * 2.0, h);
    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect_filled(rect, h * 0.5, bg);
    paint_crisp_galley(
        ui.painter(),
        rect.center() - g.mesh_bounds.center().to_vec2(),
        g,
        fg,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::ai_quota::{AiLocalTokenSummary, AiWalletSummary};

    fn sample_window(label: &str, secs: Option<i64>, rem_pct: f32, reset: Option<i64>) -> AiQuotaWindow {
        AiQuotaWindow {
            label: label.to_string(),
            window_secs: secs,
            remaining_pct: rem_pct,
            reset_at_ts: reset,
            count_detail: None,
        }
    }

    #[test]
    fn format_reset_schedule_formats_same_day_and_future_weekday() {
        let now_dt = Local.with_ymd_and_hms(2026, 11, 26, 20, 2, 0).single().unwrap();
        let same_day = Local.with_ymd_and_hms(2026, 11, 26, 23, 45, 0).single().unwrap();
        let next_wed = Local.with_ymd_and_hms(2026, 12, 2, 3, 41, 0).single().unwrap();

        assert_eq!(
            format_reset_schedule(Some(same_day.timestamp()), now_dt.timestamp()),
            "今日 23:45 重置"
        );
        assert_eq!(
            format_reset_schedule(Some(next_wed.timestamp()), now_dt.timestamp()),
            "周三 03:41 重置"
        );
        assert_eq!(format_reset_schedule(None, now_dt.timestamp()), "");
    }

    #[test]
    fn select_primary_window_prefers_longest_unless_depleted() {
        let w5h = sample_window("5小时", Some(18_000), 82.0, None);
        let w7d = sample_window("7天", Some(604_800), 77.0, None);
        let normal_windows = [w5h.clone(), w7d.clone()];
        let picked = select_primary_window(&normal_windows).unwrap();
        assert_eq!(picked.label, "7天");
        assert_eq!(format_primary_window_title(picked), "7 天额度");

        let w5h_dep = sample_window("5小时", Some(18_000), 0.0, None);
        let depleted_windows = [w5h_dep, w7d];
        let picked_dep = select_primary_window(&depleted_windows).unwrap();
        assert_eq!(picked_dep.label, "5小时");
        assert_eq!(format_primary_window_title(picked_dep), "5 小时额度");
    }

    #[test]
    fn format_strip_status_text_covers_all_states() {
        let dt = Local.with_ymd_and_hms(2026, 11, 26, 20, 1, 0).single().unwrap();
        let live = AiAccountStatus::Live(AiAccountSnapshot {
            updated_at_ts: dt.timestamp(),
            ..Default::default()
        });
        assert_eq!(
            format_strip_status_text(Some(&live), false, false),
            ("20:01 更新".to_string(), false)
        );
        assert_eq!(
            format_strip_status_text(Some(&live), true, false),
            ("同步中…".to_string(), false)
        );

        let stale = AiAccountStatus::Stale {
            snapshot: AiAccountSnapshot {
                updated_at_ts: dt.timestamp(),
                ..Default::default()
            },
            reason: "网络超时".to_string(),
        };
        assert_eq!(
            format_strip_status_text(Some(&stale), false, false),
            ("缓存 20:01".to_string(), true)
        );

        let live_no_ts = AiAccountStatus::Live(AiAccountSnapshot::default());
        assert_eq!(
            format_strip_status_text(Some(&live_no_ts), false, false),
            ("已同步".to_string(), false)
        );
    }

    #[test]
    fn right_detail_model_covers_all_four_cases() {
        let acc = AiAccount::default();

        // Case A: local_tokens present -> 本机 Token
        let snap_a = AiAccountSnapshot {
            plan: "Prolite".into(),
            windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
            local_tokens: Some(AiLocalTokenSummary {
                today_tokens: 355_400_000,
                week_tokens: 2_600_000_000,
            }),
            ..Default::default()
        };
        let m_a = build_right_detail_model(&acc, &snap_a, AiDisplayMode::Remaining);
        assert_eq!(m_a.title, "本机 Token");
        assert_eq!(m_a.rows[0].label, "今日");
        assert_eq!(m_a.rows[0].value, "355.4M");
        assert_eq!(m_a.rows[1].label, "近 7 天");
        assert_eq!(m_a.rows[1].value, "2.6B");

        // Case B: multi-window without local_tokens -> 窗口明细
        let snap_b = AiAccountSnapshot {
            windows: vec![
                sample_window("7天", Some(604_800), 77.0, None),
                sample_window("5小时", Some(18_000), 91.0, None),
            ],
            ..Default::default()
        };
        let m_b = build_right_detail_model(&acc, &snap_b, AiDisplayMode::Remaining);
        assert_eq!(m_b.title, "窗口明细");
        assert_eq!(m_b.rows[0].label, "5小时");
        assert_eq!(m_b.rows[0].value, "91%");
        assert_eq!(m_b.rows[1].label, "7天");
        assert_eq!(m_b.rows[1].value, "77%");

        // Case C: wallet -> 账户余额
        let snap_c = AiAccountSnapshot {
            wallet: Some(AiWalletSummary {
                currency_symbol: "¥".into(),
                remaining: 42.8,
                granted: Some(10.0),
                topped_up: Some(32.8),
                today_spend: None,
                month_spend: None,
                unlimited: false,
            }),
            ..Default::default()
        };
        let m_c = build_right_detail_model(&acc, &snap_c, AiDisplayMode::Remaining);
        assert_eq!(m_c.title, "账户余额");
        assert_eq!(m_c.rows[0].label, "当前余额");
        assert_eq!(m_c.rows[0].value, "¥42.80");
        assert_eq!(m_c.rows[1].label, "赠金");
        assert_eq!(m_c.rows[1].value, "¥10.00");

        // Case D: single window without local_tokens or wallet -> 配额详情
        let snap_d = AiAccountSnapshot {
            plan: "Pro".into(),
            windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
            ..Default::default()
        };
        let m_d = build_right_detail_model(&acc, &snap_d, AiDisplayMode::Remaining);
        assert_eq!(m_d.title, "配额详情");
        assert_eq!(m_d.rows[0].label, "已用占比");
        assert_eq!(m_d.rows[0].value, "23%");
        assert_eq!(m_d.rows[1].label, "当前方案");
        assert_eq!(m_d.rows[1].value, "Pro");
    }

    #[test]
    fn hero_ring_metrics_switches_between_remaining_and_used() {
        let acc = AiAccount::default();
        let snap = AiAccountSnapshot {
            windows: vec![sample_window("7天", Some(604_800), 77.0, None)],
            ..Default::default()
        };
        let (frac_r, _, main_r, sub_r, dep_r) =
            hero_ring_metrics(&snap, &acc, AiDisplayMode::Remaining);
        assert!((frac_r - 0.77).abs() < 0.01);
        assert_eq!(main_r, "77%");
        assert_eq!(sub_r, "可用额度");
        assert!(!dep_r);

        let (frac_u, _, main_u, sub_u, dep_u) =
            hero_ring_metrics(&snap, &acc, AiDisplayMode::Used);
        assert!((frac_u - 0.23).abs() < 0.01);
        assert_eq!(main_u, "23%");
        assert_eq!(sub_u, "已用额度");
        assert!(!dep_u);
    }

    #[test]
    fn fig1_layout_renders_cleanly_across_all_8_skins_and_ring_toggles_mode() {
        use crate::assist::ai_quota::AiQuotaStateSnapshot;
        use crate::config::DesktopSkinPreset;
        use std::collections::HashMap;

        let now = Local.with_ymd_and_hms(2026, 11, 26, 20, 2, 0).single().unwrap();
        let updated = Local.with_ymd_and_hms(2026, 11, 26, 20, 1, 0).single().unwrap();
        let reset = Local.with_ymd_and_hms(2026, 12, 2, 3, 41, 0).single().unwrap();

        let acc_codex = AiAccount {
            id: "acc-codex".into(),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            ..AiAccount::default()
        };
        let acc_claude = AiAccount {
            id: "acc-claude".into(),
            provider: AiProvider::Claude,
            alias: "Claude".into(),
            ..AiAccount::default()
        };
        let acc_kiro = AiAccount {
            id: "acc-kiro".into(),
            provider: AiProvider::Kiro,
            alias: "Kiro".into(),
            ..AiAccount::default()
        };

        let mut statuses = HashMap::new();
        statuses.insert(
            "acc-codex".to_string(),
            AiAccountStatus::Live(AiAccountSnapshot {
                plan: "Prolite".into(),
                updated_at_ts: updated.timestamp(),
                windows: vec![
                    sample_window("5小时", Some(18_000), 92.0, Some(now.timestamp() + 3600)),
                    sample_window("7天", Some(604_800), 77.0, Some(reset.timestamp())),
                ],
                wallet: None,
                local_tokens: Some(AiLocalTokenSummary {
                    today_tokens: 355_400_000,
                    week_tokens: 2_600_000_000,
                }),
            }),
        );
        let quota_snap = AiQuotaStateSnapshot {
            statuses,
            refreshing: false,
            last_refresh_ts: Some(updated.timestamp()),
        };

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let tab_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(368.0, 136.0));
        let screen = tab_rect;
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(
            &Settings::default(),
            now,
            0.0,
            &[],
            None,
            &[],
            None,
            true,
            true,
        );

        for preset in DesktopSkinPreset::ALL {
            let mut settings = Settings {
                desktop_skin: preset,
                paw_reduce_motion: true,
                ..Settings::default()
            };
            settings.ai_quota.enabled = true;
            settings.ai_quota.selected_account_id = "acc-codex".into();
            settings.ai_quota.accounts =
                vec![acc_codex.clone(), acc_claude.clone(), acc_kiro.clone()];

            let mut panel = PawPanelState::default();
            panel.set_ai_quota_snapshot(quota_snap.clone());
            let mut daily = DailyState::default();

            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, &settings, 20 * 60, false),
                    );
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            let mut close_now = false;
                            let mut out = PawFrameOutput::default();
                            panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                        });
                },
            );

            fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::epaint::Shape::Text(t) => {
                        let s = t.galley.text().to_string();
                        let tr = t.galley.mesh_bounds.translate(t.pos.to_vec2());
                        out.push((s, tr));
                    }
                    egui::epaint::Shape::Vec(children) => {
                        for ch in children {
                            collect_texts(ch, out);
                        }
                    }
                    _ => {}
                }
            }

            let mut collected = Vec::new();
            for clipped in &output.shapes {
                collect_texts(&clipped.shape, &mut collected);
            }
            let mut texts = Vec::new();
            let mut num_center = None;
            for (s, tr) in collected {
                assert!(
                    tab_rect.expand(4.0).contains_rect(tr),
                    "skin={preset:?} 下文本 {s:?} 越界: tr={tr:?} tab={tab_rect:?}"
                );
                if s == "77" {
                    num_center = Some(tr.center());
                }
                texts.push(s);
            }

            for expected in [
                "Codex",
                "Claude",
                "Kiro",
                "20:01 更新",
                "77",
                "%",
                "可用额度",
                "7 天额度",
                "Prolite",
                "周三 03:41 重置",
                "本机 Token",
                "今日",
                "355.4M",
                "近 7 天",
                "2.6B",
            ] {
                assert!(
                    texts.iter().any(|t| t == expected),
                    "skin={preset:?} 缺少预期元素 {expected:?}: {texts:?}"
                );
            }

            // 验证点击大圆环中心触发 Remaining / Used 切换
            let ring_pt = num_center.expect("应渲染 77 主数值");
            let mut cmds = Vec::new();
            for events in [
                vec![
                    egui::Event::PointerMoved(ring_pt),
                    egui::Event::PointerButton {
                        pos: ring_pt,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                vec![egui::Event::PointerButton {
                    pos: ring_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        set_active_drawer_scale(ctx, 1.0);
                        set_desktop_skin(
                            ctx,
                            resolve_effective_desktop_skin(ctx, &settings, 20 * 60, false),
                        );
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip_svc,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: None,
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                let mut close_now = false;
                                let mut out = PawFrameOutput::default();
                                panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                                cmds.extend(out.commands);
                            });
                    },
                );
            }
            assert!(
                cmds.iter()
                    .any(|c| matches!(c, StageCommand::ToggleAiQuotaDisplayMode)),
                "skin={preset:?} 点击主圆环应发出 ToggleAiQuotaDisplayMode: {cmds:?}"
            );
        }
    }

    #[test]
    fn ai_quota_multi_account_stays_within_114pt_body_and_178pt_unified_panel_height() {
        use crate::assist::ai_quota::AiQuotaStateSnapshot;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
        use std::collections::HashMap;

        let now = Local
            .with_ymd_and_hms(2026, 11, 26, 14, 25, 0)
            .single()
            .unwrap();
        let reset = Local
            .with_ymd_and_hms(2026, 12, 2, 3, 41, 0)
            .single()
            .unwrap();

        let acc_codex = AiAccount {
            id: "acc-codex".into(),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            enabled: true,
            ..AiAccount::default()
        };
        let acc_kiro = AiAccount {
            id: "acc-kiro".into(),
            provider: AiProvider::Kiro,
            alias: "Kiro".into(),
            enabled: true,
            ..AiAccount::default()
        };
        let acc_claude = AiAccount {
            id: "acc-claude".into(),
            provider: AiProvider::Claude,
            alias: "Claude".into(),
            enabled: true,
            ..AiAccount::default()
        };

        let mut statuses = HashMap::new();
        statuses.insert(
            "acc-codex".to_string(),
            AiAccountStatus::Live(AiAccountSnapshot {
                plan: "Prolite".into(),
                updated_at_ts: now.timestamp(),
                windows: vec![
                    sample_window("5小时", Some(18_000), 92.0, Some(now.timestamp() + 3600)),
                    sample_window("7天", Some(604_800), 50.0, Some(reset.timestamp())),
                ],
                wallet: None,
                local_tokens: Some(AiLocalTokenSummary {
                    today_tokens: 355_400_000,
                    week_tokens: 2_600_000_000,
                }),
            }),
        );
        let quota_snap = AiQuotaStateSnapshot {
            statuses,
            refreshing: false,
            last_refresh_ts: Some(now.timestamp()),
        };

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});

        let mut settings = Settings {
            stage_scale: 1.0,
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_enabled_tabs: PawTab::ALL.to_vec(),
            paw_default_tab: PawTab::AiQuota,
            paw_reduce_motion: true,
            ..Settings::default()
        };
        settings.ai_quota.enabled = true;
        settings.ai_quota.selected_account_id = "acc-codex".into();
        settings.ai_quota.accounts = vec![acc_codex, acc_kiro, acc_claude];

        // 1. 直接实测主体高度 <= 112pt（严格低于 114pt 预算）
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
        let mut body_h = 0.0_f32;
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.set_ai_quota_snapshot(quota_snap.clone());
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(348.0, 140.0))),
                ..Default::default()
            },
            |ctx| {
                set_active_drawer_scale(ctx, 1.0);
                set_desktop_skin(
                    ctx,
                    resolve_effective_desktop_skin(ctx, &settings, 14 * 60, false),
                );
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let resp = ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.5, 3.0);
                            let body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            let mut close_now = false;
                            let mut out = PawFrameOutput::default();
                            panel.render_tab_ai_quota(ui, &body, &mut close_now, &mut out);
                        });
                        body_h = resp.response.rect.height();
                    });
            },
        );
        assert!(
            body_h <= 112.0,
            "多账号 AI 额度主体高度应 <= 112pt，实际 {body_h:.2}pt"
        );

        // 2. 经完整 TopFixed 面板渲染实测，含 3 账号切页条后总面板高度仍稳锁 178pt（168 + 10）
        let placement = resolve_top_paw_canvas(
            0.5,
            Some(0),
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        panel.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);
        panel.panel_t = 1.0;
        for step in 0..4 {
            let t = 0.1 + step as f64 * 0.05;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.05,
                            life_time: t as f32,
                        },
                    );
                },
            );
        }
        let actual = panel.compute_adaptive_panel_size_pt(
            &settings,
            &daily,
            now,
            Pomodoro::Idle,
            &weather,
            &clip_svc,
            &[],
            None,
            None,
            None,
        );
        assert!(
            (actual.y - 178.0).abs() <= 0.6,
            "多账号 AI 额度页总面板高度不得撑破 178pt，实际 {:.2}pt",
            actual.y
        );
    }

    #[test]
    fn provider_logo_mask_cache_bounds_gpu_textures_across_dynamic_tints() {
        use std::collections::HashSet;

        fn collect_mesh_tex_ids(shape: &egui::epaint::Shape, out: &mut HashSet<TextureId>) {
            match shape {
                egui::epaint::Shape::Mesh(mesh) => {
                    out.insert(mesh.texture_id);
                }
                egui::epaint::Shape::Vec(children) => {
                    for ch in children {
                        collect_mesh_tex_ids(ch, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0));
        let mut expected_ids = HashSet::new();

        // Frame 1: warm both monochrome mask buckets (dark ink + light ink) and multi-color brand logo.
        let out1 = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for i in 0..20u8 {
                    let dark_fg = Color32::from_rgb(16 + i * 3, 22 + i * 2, 30 + i * 3);
                    let light_fg = Color32::from_rgb(200 + i * 2, 205 + i, 215 + i);
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(20.0, 20.0),
                        14.0,
                        AiProvider::Codex,
                        dark_fg,
                        1.0,
                    ));
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(50.0, 20.0),
                        14.0,
                        AiProvider::Codex,
                        light_fg,
                        0.85,
                    ));
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(80.0, 20.0),
                        14.0,
                        AiProvider::Kiro,
                        dark_fg,
                        1.0,
                    ));
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(110.0, 20.0),
                        14.0,
                        AiProvider::Kiro,
                        light_fg,
                        0.9,
                    ));
                }
                let codex_dark = provider_logo_mask_texture(ctx, AiProvider::Codex, 14.0, false)
                    .expect("codex dark mask");
                let codex_light = provider_logo_mask_texture(ctx, AiProvider::Codex, 14.0, true)
                    .expect("codex light mask");
                let kiro_dark = provider_logo_mask_texture(ctx, AiProvider::Kiro, 14.0, false)
                    .expect("kiro brand logo");
                let kiro_light = provider_logo_mask_texture(ctx, AiProvider::Kiro, 14.0, true)
                    .expect("kiro brand logo ignores light flag");
                assert_eq!(
                    kiro_dark.id(),
                    kiro_light.id(),
                    "多色品牌标不得按深浅前景色重复创建纹理"
                );
                expected_ids.insert(codex_dark.id());
                expected_ids.insert(codex_light.id());
                expected_ids.insert(kiro_dark.id());
            },
        );
        let mut frame1_ids = HashSet::new();
        for cs in &out1.shapes {
            collect_mesh_tex_ids(&cs.shape, &mut frame1_ids);
        }
        assert_eq!(
            frame1_ids, expected_ids,
            "单色双桶 + 多色单桶最多复用 3 张纹理，实得 {frame1_ids:?}"
        );

        // Frame 2: 30 brand-new animated RGB tints must allocate ZERO additional GPU textures.
        let out2 = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                for i in 0..30u8 {
                    let anim_dark = Color32::from_rgb(5 + i * 2, 40 + i * 2, 80 + i);
                    let anim_light = Color32::from_rgb(170 + i * 2, 185 + i * 2, 200 + i);
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(20.0, 60.0),
                        14.0,
                        AiProvider::Codex,
                        anim_dark,
                        0.75,
                    ));
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(50.0, 60.0),
                        14.0,
                        AiProvider::Codex,
                        anim_light,
                        0.65,
                    ));
                    assert!(paint_pixel_snapped_logo_tinted(
                        &painter,
                        ctx,
                        Pos2::new(80.0, 60.0),
                        14.0,
                        AiProvider::Kiro,
                        anim_light,
                        0.95,
                    ));
                }
            },
        );
        let new_logo_uploads = out2
            .textures_delta
            .set
            .iter()
            .filter(|(id, _)| *id != TextureId::Managed(0))
            .count();
        assert_eq!(
            new_logo_uploads, 0,
            "动态切色/动画帧不得触发任何额外 GPU 纹理上传"
        );
        let mut frame2_ids = HashSet::new();
        for cs in &out2.shapes {
            collect_mesh_tex_ids(&cs.shape, &mut frame2_ids);
        }
        assert_eq!(frame2_ids, expected_ids);
    }
}
