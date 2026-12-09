//! 液态玻璃外壳、iOS 26 光学菲涅尔折光与光标追光引擎、Windows 11 实时模糊片区登记与猫爪徽章绘制。

use super::palettes::{
    active_desktop_skin, linear_scale_alpha, mix_rgb, with_alpha_scaled, DesktopSkinPalette,
};
use crate::ui::motion::{ease_out_cubic, step_spring_1d, step_spring_2d, SpringPreset};
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::f32::consts::FRAC_PI_2;

const LIVE_GLASS_BLUR_KEY: &str = "peeko_live_glass_blur_active";
const GLASS_BLUR_PIECES_KEY: &str = "peeko_glass_blur_pieces_frame";

// ==================== iOS 26 液态玻璃动态光学状态（静止 0% CPU） ====================

/// iOS 26 液态玻璃单帧光学采样参数：包含弹簧平滑后的光标折光点、交互权重、按压折射增益与单次对角流光进度。
#[derive(Clone, Copy, Debug)]
pub struct LiquidGlassLightState {
    pub cursor_world: Pos2,
    pub presence: f32,
    pub press: f32,
    pub shine_t: f32,
}

impl Default for LiquidGlassLightState {
    fn default() -> Self {
        Self {
            cursor_world: Pos2::ZERO,
            presence: 0.0,
            press: 0.0,
            shine_t: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LiquidGlassDynamicEntry {
    initialized: bool,
    cursor_local: Vec2,
    cursor_vel: Vec2,
    presence: f32,
    presence_vel: f32,
    press: f32,
    press_vel: f32,
    shine_t: f32,
}

impl Default for LiquidGlassDynamicEntry {
    fn default() -> Self {
        Self {
            initialized: false,
            cursor_local: Vec2::ZERO,
            cursor_vel: Vec2::ZERO,
            presence: 0.0,
            presence_vel: 0.0,
            press: 0.0,
            press_vel: 0.0,
            shine_t: 1.0,
        }
    }
}

/// 步进指定液态玻璃壳体的 iOS 26 动态光学状态：
/// - 指针进入/移动时以物理阻尼弹簧追随光标产生边缘菲涅尔高光与柔和表面焦散；
/// - 展开或切页时触发一次 480ms 对角线流光扫过，播完自动收敛至静止 `animating = false`（0% CPU）；
/// - 开启 `reduce_motion` 时即时归位且不产生额外重绘。
pub fn step_liquid_glass_dynamics(
    ctx: &egui::Context,
    surface_key: &'static str,
    rect: Rect,
    cursor_pos: Option<Pos2>,
    pressed: bool,
    trigger_shine: bool,
    reduce_motion: bool,
) -> (LiquidGlassLightState, bool) {
    let id = egui::Id::new(("peeko_ios26_liquid_glass_dyn", surface_key));
    let mut entry = ctx
        .data(|d| d.get_temp::<LiquidGlassDynamicEntry>(id))
        .unwrap_or_default();

    if reduce_motion {
        let inside = cursor_pos.is_some_and(|p| rect.expand(12.0).contains(p));
        let world = cursor_pos.unwrap_or_else(|| rect.center());
        entry.initialized = true;
        entry.cursor_local = world - rect.min;
        entry.cursor_vel = Vec2::ZERO;
        entry.presence = if inside { 0.85 } else { 0.0 };
        entry.presence_vel = 0.0;
        entry.press = if pressed && inside { 1.0 } else { 0.0 };
        entry.press_vel = 0.0;
        entry.shine_t = 1.0;
        ctx.data_mut(|d| d.insert_temp(id, entry));
        return (
            LiquidGlassLightState {
                cursor_world: rect.min + entry.cursor_local,
                presence: entry.presence,
                press: entry.press,
                shine_t: 1.0,
            },
            false,
        );
    }

    let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
    let inside_cursor = cursor_pos.filter(|p| rect.expand(14.0).contains(*p));
    let target_presence = if inside_cursor.is_some() { 1.0 } else { 0.0 };
    let target_press = if pressed && inside_cursor.is_some() {
        1.0
    } else {
        0.0
    };

    let mut animating = false;
    if let Some(pt) = inside_cursor {
        let local = Vec2::new(
            (pt.x - rect.min.x).clamp(0.0, rect.width().max(1.0)),
            (pt.y - rect.min.y).clamp(0.0, rect.height().max(1.0)),
        );
        if !entry.initialized || entry.presence < 0.02 {
            entry.cursor_local = local;
            entry.cursor_vel = Vec2::ZERO;
            entry.initialized = true;
        } else {
            animating |= step_spring_2d(
                &mut entry.cursor_local,
                &mut entry.cursor_vel,
                local,
                dt,
                SpringPreset::LIQUID_SPECULAR,
                0.25,
                false,
            );
        }
    } else if !entry.initialized {
        entry.cursor_local = rect.size() * 0.5;
        entry.initialized = true;
    }

    animating |= step_spring_1d(
        &mut entry.presence,
        &mut entry.presence_vel,
        target_presence,
        dt,
        SpringPreset::LIQUID_SPECULAR,
        0.008,
        false,
    );
    animating |= step_spring_1d(
        &mut entry.press,
        &mut entry.press_vel,
        target_press,
        dt,
        SpringPreset::SNAPPY_EXIT,
        0.01,
        false,
    );

    if trigger_shine {
        entry.shine_t = 0.001;
    }
    if entry.shine_t < 1.0 {
        entry.shine_t = (entry.shine_t + dt / 0.48).min(1.0);
        if entry.shine_t < 1.0 {
            animating = true;
        }
    }

    ctx.data_mut(|d| d.insert_temp(id, entry));
    let state = LiquidGlassLightState {
        cursor_world: rect.min + entry.cursor_local,
        presence: entry.presence.clamp(0.0, 1.0),
        press: entry.press.clamp(0.0, 1.0),
        shine_t: entry.shine_t.clamp(0.0, 1.0),
    };
    (state, animating)
}

/// 采样圆角矩形顺时针外沿点 `(点坐标, 单位外法线)`，用于绘制平滑非对称菲涅尔折光边。
fn sample_rounded_rect_perimeter(rect: Rect, radius: f32) -> Vec<(Pos2, Vec2)> {
    let w = rect.width();
    let h = rect.height();
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pts: Vec<(Pos2, Vec2)> = Vec::with_capacity(96);

    let mut push = |p: Pos2, n: Vec2| {
        if pts.last().is_none_or(|&(prev, _)| (prev - p).length() >= 0.15) {
            pts.push((p, n));
        }
    };

    let push_edge = |a: Pos2, b: Pos2, n: Vec2, push: &mut dyn FnMut(Pos2, Vec2)| {
        let len = (b - a).length();
        if len < 0.2 {
            return;
        }
        let segs = (len / 16.0).ceil().clamp(1.0, 28.0) as usize;
        for i in 0..segs {
            let t = i as f32 / segs as f32;
            push(Pos2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), n);
        }
    };

    const CORNER_SEGS: usize = 12;
    let push_arc = |center: Pos2, a0: f32, a1: f32, push: &mut dyn FnMut(Pos2, Vec2)| {
        if r < 0.2 {
            return;
        }
        for i in 0..=CORNER_SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / CORNER_SEGS as f32);
            let n = Vec2::new(a.cos(), a.sin());
            push(center + n * r, n);
        }
    };

    // 顶边 -> 右上角 -> 右边 -> 右下角 -> 底边 -> 左下角 -> 左边 -> 左上角
    push_edge(
        Pos2::new(rect.min.x + r, rect.min.y),
        Pos2::new(rect.max.x - r, rect.min.y),
        Vec2::new(0.0, -1.0),
        &mut push,
    );
    push_arc(
        Pos2::new(rect.max.x - r, rect.min.y + r),
        -FRAC_PI_2,
        0.0,
        &mut push,
    );
    push_edge(
        Pos2::new(rect.max.x, rect.min.y + r),
        Pos2::new(rect.max.x, rect.max.y - r),
        Vec2::new(1.0, 0.0),
        &mut push,
    );
    push_arc(
        Pos2::new(rect.max.x - r, rect.max.y - r),
        0.0,
        FRAC_PI_2,
        &mut push,
    );
    push_edge(
        Pos2::new(rect.max.x - r, rect.max.y),
        Pos2::new(rect.min.x + r, rect.max.y),
        Vec2::new(0.0, 1.0),
        &mut push,
    );
    push_arc(
        Pos2::new(rect.min.x + r, rect.max.y - r),
        FRAC_PI_2,
        std::f32::consts::PI,
        &mut push,
    );
    push_edge(
        Pos2::new(rect.min.x, rect.max.y - r),
        Pos2::new(rect.min.x, rect.min.y + r),
        Vec2::new(-1.0, 0.0),
        &mut push,
    );
    push_arc(
        Pos2::new(rect.min.x + r, rect.min.y + r),
        std::f32::consts::PI,
        std::f32::consts::PI + FRAC_PI_2,
        &mut push,
    );

    if pts.len() >= 3 && (pts[0].0 - pts.last().unwrap().0).length() < 0.15 {
        pts.pop();
    }
    pts
}

/// 构造 iOS 26 标志性非对称菲涅尔折光边 + 极细腻冰青/珠紫棱镜色散 + 光标追光弧（单网格，零粗白圈、零锯齿）。
pub fn build_ios26_fresnel_rim_mesh(
    rect: Rect,
    radius: f32,
    thickness: f32,
    alpha: f32,
    s: f32,
    light: LiquidGlassLightState,
    is_mini: bool,
) -> Option<egui::Shape> {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 4.0 || rect.height() < 4.0 {
        return None;
    }
    let perim = sample_rounded_rect_perimeter(rect, radius);
    let m = perim.len();
    if m < 4 {
        return None;
    }

    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let band = thickness.max(1.0).min(rect.width() * 0.25).min(rect.height() * 0.25);
    let l1 = Vec2::new(-0.66, -0.75).normalized();
    let l2 = Vec2::new(0.66, 0.75).normalized();
    let spot_r = (if is_mini { 30.0 } else { 58.0 }) * s.max(0.6);
    let shine_active = light.shine_t > 0.002 && light.shine_t < 0.998;
    let wave_pos = if shine_active {
        -0.22 + 1.44 * ease_out_cubic(light.shine_t)
    } else {
        0.0
    };
    let wave_env = if shine_active {
        (1.0 - (light.shine_t - 0.5).abs() * 1.45).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(m * 2);
    mesh.indices.reserve(m * 6);

    for &(p, n) in &perim {
        let k1 = n.dot(l1).max(0.0).powf(1.65);
        let k2 = n.dot(l2).max(0.0).powf(2.15);
        let base = if is_mini { 0.14 } else { 0.11 };
        let spot = if light.presence > 0.005 {
            let d = (p - light.cursor_world).length();
            (-(d / spot_r).powi(2)).exp() * light.presence * (0.14 + 0.14 * light.press)
        } else {
            0.0
        };
        let beam = if shine_active {
            let u = ((p.x - rect.min.x) / w).clamp(0.0, 1.0);
            let v = ((p.y - rect.min.y) / h).clamp(0.0, 1.0);
            let diag = 0.56 * u + 0.44 * v;
            (-((diag - wave_pos) / 0.13).powi(2)).exp() * wave_env * 0.56
        } else {
            0.0
        };

        // 微妙的 iOS 26 棱镜微色散：左上弧微冷冰蓝、右下反射弧微暖珠紫，光标与流光回归纯净亮白
        let pure_k = (spot + beam).clamp(0.0, 1.0);
        let cool_k = k1 * (1.0 - pure_k * 0.75) * 0.42;
        let warm_k = k2 * (1.0 - pure_k * 0.75) * 0.44;
        let r_ch = (255.0 - 26.0 * cool_k - 8.0 * warm_k).round().clamp(0.0, 255.0) as u8;
        let g_ch = (255.0 - 8.0 * cool_k - 20.0 * warm_k).round().clamp(0.0, 255.0) as u8;
        let b_ch = 255u8;

        let strength = if is_mini {
            (base + 0.56 * k1 + 0.30 * k2 + spot + beam).clamp(0.0, 0.90)
        } else {
            (base + 0.62 * k1 + 0.34 * k2 + spot + beam).clamp(0.0, 0.94)
        };
        let outer_a = (strength * a * 255.0).round().clamp(0.0, 255.0) as u8;
        let outer_col = Color32::from_rgba_unmultiplied(r_ch, g_ch, b_ch, outer_a);
        let inner_col = Color32::from_rgba_unmultiplied(r_ch, g_ch, b_ch, 0);

        let p_in = p - n * band;
        mesh.colored_vertex(p, outer_col);
        mesh.colored_vertex(p_in, inner_col);
    }

    for i in 0..m {
        let j = (i + 1) % m;
        let a0 = (i * 2) as u32;
        let a1 = a0 + 1;
        let b0 = (j * 2) as u32;
        let b1 = b0 + 1;
        mesh.add_triangle(a0, b0, b1);
        mesh.add_triangle(a0, b1, a1);
    }
    Some(egui::Shape::mesh(mesh))
}

/// 在任意圆角控件（圆形翻页钮、顶栏药丸、底部悬浮透镜）上绘制微型 iOS 26 液态玻璃水滴壳体。
#[allow(clippy::too_many_arguments)]
pub fn paint_ios26_glass_droplet(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    hover_t: f32,
    press_t: f32,
    active: bool,
    alpha: f32,
    s: f32,
) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let ht = hover_t.clamp(0.0, 1.0);
    let pt = press_t.clamp(0.0, 1.0);
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);

    // 1. 极淡环境悬浮投影
    let sh_a = ((if active { 26.0 } else { 14.0 + 10.0 * ht }) * (1.0 - 0.35 * pt) * a).round() as u8;
    if sh_a > 0 {
        painter.rect_filled(
            rect.translate(Vec2::new(0.0, (1.1 + 0.4 * ht - 0.5 * pt).max(0.4) * s)),
            r,
            Color32::from_rgba_unmultiplied(12, 24, 48, sh_a),
        );
    }

    // 2. 通透水晶主体底色
    let fill_a = if active {
        (212.0 + 22.0 * ht + 14.0 * pt).min(244.0)
    } else {
        (134.0 + 58.0 * ht + 28.0 * pt).min(226.0)
    };
    painter.rect_filled(
        rect,
        r,
        Color32::from_rgba_unmultiplied(252, 254, 255, (fill_a * a).round() as u8),
    );

    // 3. 非对称对角菲涅尔折光边（左上主光 + 右下反光 + 极轻冷外缘分界）
    let mut light = LiquidGlassLightState::default();
    if ht > 0.01 || pt > 0.01 {
        light.presence = (0.45 * ht + 0.55 * pt).clamp(0.0, 1.0);
        light.press = pt;
        light.cursor_world = Pos2::new(rect.left() + rect.width() * 0.32, rect.top() + rect.height() * 0.25);
    }
    if let Some(rim) = build_ios26_fresnel_rim_mesh(
        rect,
        r,
        (1.25 * s).clamp(1.0, 2.0),
        (0.76 + 0.20 * ht + 0.08 * pt).min(1.0) * a,
        s,
        light,
        true,
    ) {
        painter.add(rim);
    }
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(
            (0.75 * s).max(0.7),
            Color32::from_rgba_unmultiplied(16, 30, 56, ((if active { 26.0 } else { 18.0 }) * a).round() as u8),
        ),
        StrokeKind::Outside,
    );
}

#[inline]
pub fn set_live_glass_blur(ctx: &egui::Context, active: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(LIVE_GLASS_BLUR_KEY), active));
}

#[inline]
pub fn has_live_glass_blur(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(LIVE_GLASS_BLUR_KEY)))
        .unwrap_or(false)
}

#[allow(dead_code)]
#[inline]
pub fn set_backdrop_luma_color(ctx: &egui::Context, color: Option<[f32; 3]>) {
    crate::shell::backdrop_luma::set_backdrop_luma_color(ctx, color);
}

#[inline]
pub fn active_backdrop_luma_color(ctx: &egui::Context) -> Option<[f32; 3]> {
    crate::shell::backdrop_luma::active_backdrop_luma_color(ctx)
}

pub fn begin_glass_blur_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new(GLASS_BLUR_PIECES_KEY),
            Vec::<crate::shell::backdrop::GlassBlurPiece>::new(),
        );
    });
}

pub fn record_glass_blur_piece(ctx: &egui::Context, rect: Rect, radius: f32) {
    if !rect.is_positive() || rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let ppp = ctx.pixels_per_point().max(0.5);
    let piece = crate::shell::backdrop::GlassBlurPiece {
        x: rect.min.x * ppp,
        y: rect.min.y * ppp,
        w: rect.width() * ppp,
        h: rect.height() * ppp,
        radius: radius * ppp,
    };
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<crate::shell::backdrop::GlassBlurPiece>>(
            egui::Id::new(GLASS_BLUR_PIECES_KEY),
        );
        list.push(piece);
    });
}

/// 登记贴顶凹肩刘海态的 Windows 11 实时合成模糊块（上移圆角主体 + 合并 1px 凹肩横条）。
pub fn record_notch_glass_blur_pieces(
    ctx: &egui::Context,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
) {
    if !rect.is_positive() || rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let ppp = ctx.pixels_per_point().max(0.5);
    let pieces = crate::ui::notch_shape::notch_blur_pieces(rect, flare, flare_h, radius, ppp);
    if pieces.is_empty() {
        return;
    }
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<crate::shell::backdrop::GlassBlurPiece>>(
            egui::Id::new(GLASS_BLUR_PIECES_KEY),
        );
        list.extend(pieces);
    });
}

pub fn take_glass_blur_pieces(ctx: &egui::Context) -> Vec<crate::shell::backdrop::GlassBlurPiece> {
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<crate::shell::backdrop::GlassBlurPiece>>(
            egui::Id::new(GLASS_BLUR_PIECES_KEY),
        );
        std::mem::take(list)
    })
}

/// 生成圆角矩形内严格无缝平滑的纵向顶点渐变 Mesh（彻底取代生硬的半高白色色块）。
/// `from_bottom == false` 时从顶部 `top_col` 平滑消融至 `span_h` 处的 `bot_col`；
/// `from_bottom == true` 时从底部 `bot_col` 向上平滑消融至 `span_h` 处的 `top_col`。
pub fn build_rounded_vgrad_mesh(
    rect: Rect,
    radius: f32,
    top_col: Color32,
    bot_col: Color32,
    span_h: f32,
    from_bottom: bool,
) -> Option<egui::Shape> {
    if rect.width() < 2.0 || rect.height() < 2.0 || span_h <= 0.5 {
        return None;
    }
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let h = rect.height();
    let span = span_h.min(h);
    let y_start = if from_bottom { rect.max.y - span } else { rect.min.y };
    let y_end = if from_bottom { rect.max.y } else { rect.min.y + span };

    // 采集覆盖 [y_start, y_end] 的圆角水平剖面点
    let mut ys: Vec<f32> = Vec::with_capacity(24);
    ys.push(y_start);
    ys.push(y_end);
    const ARC_STEPS: usize = 8;
    for i in 1..ARC_STEPS {
        let a = (i as f32 / ARC_STEPS as f32) * std::f32::consts::FRAC_PI_2;
        let yt = rect.min.y + r - r * a.cos();
        if yt > y_start + 0.25 && yt < y_end - 0.25 {
            ys.push(yt);
        }
        let yb = rect.max.y - r + r * a.sin();
        if yb > y_start + 0.25 && yb < y_end - 0.25 {
            ys.push(yb);
        }
    }
    // 中间再插 3 条采样线，使二次缓动透明度过渡如丝般顺滑
    for frac in [0.22_f32, 0.50, 0.78] {
        let ym = y_start + span * frac;
        if ym > y_start + 0.25 && ym < y_end - 0.25 {
            ys.push(ym);
        }
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.2);
    if ys.len() < 2 {
        return None;
    }

    let x_bounds = |y: f32| -> (f32, f32) {
        let inset = if y < rect.min.y + r {
            let dy = (rect.min.y + r - y).clamp(0.0, r);
            r - (r * r - dy * dy).max(0.0).sqrt()
        } else if y > rect.max.y - r {
            let dy = (y - (rect.max.y - r)).clamp(0.0, r);
            r - (r * r - dy * dy).max(0.0).sqrt()
        } else {
            0.0
        };
        (rect.min.x + inset, rect.max.x - inset)
    };

    let lerp_col = |t_lin: f32| -> Color32 {
        // 使用二次柔和缓出，高光自然衰减到完全透明
        let u = if from_bottom {
            t_lin * t_lin
        } else {
            1.0 - (1.0 - t_lin) * (1.0 - t_lin)
        };
        let a0 = top_col.a() as f32;
        let a1 = bot_col.a() as f32;
        let mix_u8 = |c0: u8, c1: u8| ((c0 as f32) + ((c1 as f32) - (c0 as f32)) * u).round().clamp(0.0, 255.0) as u8;
        let [r0, g0, b0, _] = top_col.to_srgba_unmultiplied();
        let [r1, g1, b1, _] = bot_col.to_srgba_unmultiplied();
        let af = (a0 + (a1 - a0) * u).round().clamp(0.0, 255.0) as u8;
        if af == 0 {
            Color32::TRANSPARENT
        } else {
            Color32::from_rgba_unmultiplied(mix_u8(r0, r1), mix_u8(g0, g1), mix_u8(b0, b1), af)
        }
    };

    let mut mesh = egui::Mesh::default();
    for (idx, &y) in ys.iter().enumerate() {
        let (xl, xr) = x_bounds(y);
        let t = ((y - y_start) / span).clamp(0.0, 1.0);
        let col = lerp_col(t);
        mesh.colored_vertex(Pos2::new(xl, y), col);
        mesh.colored_vertex(Pos2::new(xr, y), col);
        if idx > 0 {
            let base = (idx as u32 - 1) * 2;
            mesh.add_triangle(base, base + 1, base + 3);
            mesh.add_triangle(base, base + 3, base + 2);
        }
    }
    Some(egui::Shape::mesh(mesh))
}

/// 生成「液态玻璃 Liquid Glass」外壳的多层光学图元（自适应硬件模糊通透底色 + 非对称菲涅尔折光边 + 动态光标焦散）。
/// 当系统实时 Windows.UI.Composition 模糊生效时保持通透水晶感；无模糊回退环境自动收实至清透冰晶磨砂，文字始终锐利无背景杂噪。
pub fn build_liquid_glass_shell_shapes_ex(
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    live_blur: bool,
) -> Vec<egui::Shape> {
    build_liquid_glass_shell_shapes_with_dynamics(
        rect,
        radius,
        skin,
        s,
        alpha,
        live_blur,
        None,
        LiquidGlassLightState::default(),
    )
}

/// 构造贴顶凹肩刘海态的开放 U 形 iOS 26 非对称菲涅尔折光边（跳过顶部水平边，无顶边亮线）。
#[allow(clippy::too_many_arguments)]
fn build_ios26_notch_fresnel_rim_mesh(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    thickness: f32,
    alpha: f32,
    s: f32,
    light: LiquidGlassLightState,
) -> Option<egui::Shape> {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 4.0 || rect.height() < 4.0 {
        return None;
    }
    let pts = crate::ui::notch_shape::notch_outline(rect, flare, flare_h, radius);
    let m = pts.len();
    if m < 3 {
        return None;
    }

    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let band = thickness
        .max(1.0)
        .min(rect.width() * 0.25)
        .min(rect.height() * 0.25);
    let l1 = Vec2::new(-0.66, -0.75).normalized();
    let l2 = Vec2::new(0.66, 0.75).normalized();
    let spot_r = 58.0 * s.max(0.6);
    let shine_active = light.shine_t > 0.002 && light.shine_t < 0.998;
    let wave_pos = if shine_active {
        -0.22 + 1.44 * ease_out_cubic(light.shine_t)
    } else {
        0.0
    };
    let wave_env = if shine_active {
        (1.0 - (light.shine_t - 0.5).abs() * 1.45).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(m * 2);
    mesh.indices.reserve((m - 1) * 6);

    for (i, &p) in pts.iter().enumerate() {
        let raw_n = crate::ui::notch_shape::notch_edge_normal(&pts, i);
        let n_len = raw_n.length();
        let n_unit = if n_len > 1e-5 {
            raw_n / n_len
        } else {
            Vec2::new(0.0, 1.0)
        };
        let n_miter = if n_len > 1.6 {
            n_unit * 1.6
        } else {
            raw_n
        };

        let k1 = n_unit.dot(l1).max(0.0).powf(1.65);
        let k2 = n_unit.dot(l2).max(0.0).powf(2.15);
        let base = 0.11_f32;
        let spot = if light.presence > 0.005 {
            let d = (p - light.cursor_world).length();
            (-(d / spot_r).powi(2)).exp() * light.presence * (0.14 + 0.14 * light.press)
        } else {
            0.0
        };
        let beam = if shine_active {
            let u = ((p.x - rect.min.x) / w).clamp(0.0, 1.0);
            let v = ((p.y - rect.min.y) / h).clamp(0.0, 1.0);
            let diag = 0.56 * u + 0.44 * v;
            (-((diag - wave_pos) / 0.13).powi(2)).exp() * wave_env * 0.56
        } else {
            0.0
        };

        let pure_k = (spot + beam).clamp(0.0, 1.0);
        let cool_k = k1 * (1.0 - pure_k * 0.75) * 0.42;
        let warm_k = k2 * (1.0 - pure_k * 0.75) * 0.44;
        let r_ch = (255.0 - 26.0 * cool_k - 8.0 * warm_k).round().clamp(0.0, 255.0) as u8;
        let g_ch = (255.0 - 8.0 * cool_k - 20.0 * warm_k).round().clamp(0.0, 255.0) as u8;
        let b_ch = 255u8;

        let strength = (base + 0.62 * k1 + 0.34 * k2 + spot + beam).clamp(0.0, 0.94);
        let outer_a = (strength * a * 255.0).round().clamp(0.0, 255.0) as u8;
        let outer_col = Color32::from_rgba_unmultiplied(r_ch, g_ch, b_ch, outer_a);
        let inner_col = Color32::from_rgba_unmultiplied(r_ch, g_ch, b_ch, 0);

        let mut p_in = p - n_miter * band;
        p_in.y = p_in.y.max(rect.top());
        mesh.colored_vertex(p, outer_col);
        mesh.colored_vertex(p_in, inner_col);
    }

    for i in 0..m - 1 {
        let a0 = (i * 2) as u32;
        let a1 = a0 + 1;
        let b0 = ((i + 1) * 2) as u32;
        let b1 = b0 + 1;
        mesh.add_triangle(a0, b0, b1);
        mesh.add_triangle(a0, b1, a1);
    }
    Some(egui::Shape::mesh(mesh))
}

fn resolve_shell_base_color(
    skin: &DesktopSkinPalette,
    alpha: f32,
    live_blur: bool,
    backdrop_luma: Option<[f32; 3]>,
) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    let fallback_a = if skin.is_borderless_black {
        255.0
    } else if skin.is_dark {
        246.0
    } else {
        248.0
    };
    let base_a = if skin.custom_opacity {
        f32::from(skin.surface_glass.a())
    } else if let (true, Some(bg)) = (skin.uses_backdrop_blur, backdrop_luma) {
        let solved = if skin.is_dark {
            crate::shell::backdrop_luma::solve_dark_glass_tint(Some(bg), live_blur)
        } else {
            crate::shell::backdrop_luma::solve_light_glass_tint(Some(bg), live_blur)
        };
        let tint = if skin.is_liquid_glass && live_blur {
            // iOS 26 变色龙自适应通透：浅/彩壁纸清透至 ~44%，深黑壁纸自动增厚至 ~74% 确保深字对比度 >= 4.8:1
            (solved * 0.74).clamp(0.44, 0.74)
        } else {
            solved
        };
        (tint * 255.0).round().clamp(0.0, 255.0)
    } else if skin.uses_backdrop_blur {
        if live_blur {
            f32::from(skin.surface_glass.a())
        } else if skin.is_liquid_glass {
            228.0
        } else {
            fallback_a
        }
    } else {
        // 背景模糊关闭时忠实按主题默认不透明度（100% 实底或 45% 纯净半透）绘制
        f32::from(skin.surface_glass.a())
    };

    let [mut sr, mut sg, mut sb, _] = skin.surface_glass.to_srgba_unmultiplied();
    if skin.is_liquid_glass && skin.uses_backdrop_blur && live_blur {
        // 极克制的环境光吸色（仅吸收 10% 背景色相并维持高明度），贴近 iOS 26 光学折射感且上下 100% 均匀无分层
        if let Some(bg) = backdrop_luma {
            let env = Color32::from_rgb(
                (bg[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (bg[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (bg[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            );
            let tinted = mix_rgb(
                Color32::from_rgb(sr, sg, sb),
                mix_rgb(env, Color32::WHITE, 0.55),
                0.12,
            );
            sr = tinted.r();
            sg = tinted.g();
            sb = tinted.b();
        }
    }
    Color32::from_rgba_unmultiplied(sr, sg, sb, (base_a * a).round() as u8)
}

#[allow(clippy::too_many_arguments)]
fn build_liquid_glass_shell_shapes_with_dynamics(
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    live_blur: bool,
    backdrop_luma: Option<[f32; 3]>,
    light: LiquidGlassLightState,
) -> Vec<egui::Shape> {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 4.0 || rect.height() < 4.0 {
        return Vec::new();
    }

    let mut shapes = Vec::with_capacity(if skin.is_liquid_glass { 7 } else { 2 });
    let base_col = resolve_shell_base_color(skin, a, live_blur, backdrop_luma);
    shapes.push(egui::Shape::rect_filled(rect, radius, base_col));

    if skin.is_liquid_glass {
        // 1. 展开态面板极薄上下光学倒角折射带（仅限高面板边缘 10-14pt，收起态 100% 均匀绝无双色断层）
        if rect.height() >= 64.0 * s {
            if let Some(top_bevel) = build_rounded_vgrad_mesh(
                rect,
                radius,
                Color32::from_rgba_unmultiplied(255, 255, 255, (18.0 * a).round() as u8),
                Color32::TRANSPARENT,
                (12.0 * s).min(rect.height() * 0.12),
                false,
            ) {
                shapes.push(top_bevel);
            }
            if let Some(bot_bounce) = build_rounded_vgrad_mesh(
                rect,
                radius,
                Color32::TRANSPARENT,
                Color32::from_rgba_unmultiplied(244, 240, 255, (10.0 * a).round() as u8),
                (9.0 * s).min(rect.height() * 0.09),
                true,
            ) {
                shapes.push(bot_bounce);
            }
        }

        // 2. 极淡外缘暗度分隔线（保证在纯白浏览器窗口上水晶边界依然清晰立现）
        shapes.push(egui::Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(
                (0.75 * s).max(0.7),
                Color32::from_rgba_unmultiplied(15, 28, 54, (22.0 * a).round() as u8),
            ),
            StrokeKind::Outside,
        ));

        // 3. iOS 26 非对称菲涅尔棱镜折光边（左上主高光 + 右下内反光 + 克制边缘折光，画面始终通透匀净、无刺眼光斑）
        let rim_w = if rect.height() < 56.0 * s {
            (1.45 * s).clamp(1.15, 2.2)
        } else {
            (1.65 * s).clamp(1.25, 2.5)
        };
        if let Some(rim) = build_ios26_fresnel_rim_mesh(rect, radius, rim_w, a, s, light, false) {
            shapes.push(rim);
        }
    } else if skin.outer_border.a() > 0 {
        // 单层清晰 1px 抗锯齿内描边；无界纯黑与流彩云境 `outer_border.a() == 0` 时零外描边。
        let rim_rgb = if skin.is_frosted {
            mix_rgb(skin.outer_border, Color32::WHITE, 0.38)
        } else {
            skin.outer_border
        };
        shapes.push(egui::Shape::rect_stroke(
            rect,
            radius,
            Stroke::new((1.0 * s).max(1.0), with_alpha_scaled(rim_rgb, a)),
            StrokeKind::Inside,
        ));
    }

    shapes
}

/// 兼容默认调用：自动按常规高通透参数生成液态玻璃外壳图元。
pub fn build_liquid_glass_shell_shapes(
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) -> Vec<egui::Shape> {
    build_liquid_glass_shell_shapes_ex(rect, radius, skin, s, alpha, false)
}

/// 绑定 egui::Context：自动登记 Windows 11 实时模糊区域并自适应通透度。
pub fn build_live_liquid_glass_shell_shapes(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) -> Vec<egui::Shape> {
    build_live_liquid_glass_shell_shapes_with_light(
        ctx,
        rect,
        radius,
        skin,
        s,
        alpha,
        LiquidGlassLightState::default(),
    )
}

/// 带 iOS 26 实时光标折光与流光状态的液态玻璃外壳构建器（供展开态面板与动态胶囊直接复用）。
pub fn build_live_liquid_glass_shell_shapes_with_light(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    light: LiquidGlassLightState,
) -> Vec<egui::Shape> {
    if skin.uses_backdrop_blur && alpha > 0.15 {
        record_glass_blur_piece(ctx, rect, radius);
    }
    build_liquid_glass_shell_shapes_with_dynamics(
        rect,
        radius,
        skin,
        s,
        alpha,
        has_live_glass_blur(ctx),
        active_backdrop_luma_color(ctx),
        light,
    )
}

/// 直接绘制液态玻璃外壳（含底层环境浮影、无缝光学渐变与实时模糊登记）。
pub fn paint_liquid_glass_shell(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) {
    paint_liquid_glass_shell_with_light(
        painter,
        rect,
        radius,
        skin,
        s,
        alpha,
        false,
        LiquidGlassLightState::default(),
    );
}

/// 顶部胶囊只用沿曲面的渐变和轮廓；玄墨纯黑收起态跳过落影，使 `#000000` 胶囊与顶边无界融为一体。
pub(crate) fn paint_top_island_shell(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) {
    paint_liquid_glass_shell_with_light(
        painter,
        rect,
        radius,
        skin,
        s,
        alpha,
        skin.is_borderless_black,
        LiquidGlassLightState::default(),
    );
}

/// 带 iOS 26 实时光标折光与流光状态的顶部液态玻璃胶囊绘制器。
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_top_island_shell_with_light(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    light: LiquidGlassLightState,
) {
    paint_liquid_glass_shell_with_light(
        painter,
        rect,
        radius,
        skin,
        s,
        alpha,
        skin.is_borderless_black,
        light,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_liquid_glass_shell_with_light(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    skip_shadow: bool,
    light: LiquidGlassLightState,
) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    if skin.uses_backdrop_blur && a > 0.15 {
        record_glass_blur_piece(painter.ctx(), rect, radius);
    }
    if !skip_shadow && skin.shadow_rgba.a() > 0 {
        let lift = if skin.is_liquid_glass {
            1.4 + 0.55 * light.presence - 0.50 * light.press
        } else {
            1.4
        };
        let sh = linear_scale_alpha(skin.shadow_rgba, a);
        painter.rect_filled(rect.translate(Vec2::new(0.0, lift.max(0.6) * s)), radius, sh);
    }
    if skin.is_liquid_glass {
        let lx = ((light.cursor_world.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let ly = ((light.cursor_world.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let _ = crate::shell::material::pipeline::try_add_liquid_glass_refraction_callback(
            painter,
            rect,
            radius,
            skin,
            a,
            [lx, ly],
            light.presence,
        );
    }
    painter.extend(build_liquid_glass_shell_shapes_with_dynamics(
        rect,
        radius,
        skin,
        s,
        a,
        has_live_glass_blur(painter.ctx()),
        active_backdrop_luma_color(painter.ctx()),
        light,
    ));
}

/// 生成贴顶凹肩刘海态的多层图元（全皮肤支持：纯黑、奶油暖白、晴雪磨砂、深空磨砂、初樱柔粉、晨昏自动、液态玻璃开放 U 形菲涅尔边与自定义主题）。
#[allow(clippy::too_many_arguments)]
fn build_notch_shell_shapes_with_dynamics(
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    ppp: f32,
    live_blur: bool,
    backdrop_luma: Option<[f32; 3]>,
    light: LiquidGlassLightState,
) -> Vec<egui::Shape> {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 || rect.width() < 4.0 || rect.height() < 4.0 {
        return Vec::new();
    }

    let mut shapes = Vec::with_capacity(if skin.is_liquid_glass { 5 } else { 3 });
    let base_col = resolve_shell_base_color(skin, a, live_blur, backdrop_luma);
    let fill_mesh = crate::ui::notch_shape::notch_fill_mesh(
        rect, flare, flare_h, radius, base_col, base_col, ppp,
    );
    if !fill_mesh.vertices.is_empty() {
        shapes.push(egui::Shape::mesh(fill_mesh));
    }

    if skin.is_liquid_glass {
        // 1. 展开态极薄顶部折射柔光（无额外外羽化，避免叠加变宽）
        if rect.height() >= 64.0 * s {
            let sheen = crate::ui::notch_shape::notch_gradient_mesh(
                rect,
                flare,
                flare_h,
                radius,
                Color32::from_rgba_unmultiplied(255, 255, 255, (18.0 * a).round() as u8),
                Color32::TRANSPARENT,
                (12.0 * s).min(rect.height() * 0.12),
                0.0,
            );
            if !sheen.vertices.is_empty() {
                shapes.push(egui::Shape::mesh(sheen));
            }
        }
        // 2. 极淡开放 U 形暗度外缘分隔线（跳过屏幕顶边）
        let outline_pts = crate::ui::notch_shape::notch_outline(rect, flare, flare_h, radius);
        if outline_pts.len() >= 2 {
            shapes.push(egui::Shape::line(
                outline_pts,
                Stroke::new(
                    (0.75 * s).max(0.7),
                    Color32::from_rgba_unmultiplied(15, 28, 54, (22.0 * a).round() as u8),
                ),
            ));
        }
        // 3. 开放 U 形 iOS 26 非对称菲涅尔棱镜折光边（无顶部边框线）
        let rim_w = if rect.height() < 56.0 * s {
            (1.45 * s).clamp(1.15, 2.2)
        } else {
            (1.65 * s).clamp(1.25, 2.5)
        };
        if let Some(rim) = build_ios26_notch_fresnel_rim_mesh(
            rect, flare, flare_h, radius, rim_w, a, s, light,
        ) {
            shapes.push(rim);
        }
    } else {
        // 浅色磨砂皮肤顶部柔光（沿凹肩自然消融）
        if skin.is_frosted && !skin.is_dark {
            let sheen = crate::ui::notch_shape::notch_gradient_mesh(
                rect,
                flare,
                flare_h,
                radius,
                Color32::from_white_alpha((16.0 * a).round() as u8),
                Color32::TRANSPARENT,
                (rect.height() * 0.55).min(64.0 * s),
                0.0,
            );
            if !sheen.vertices.is_empty() {
                shapes.push(egui::Shape::mesh(sheen));
            }
        }
        // 开放 U 形 1px 内缩轮廓描边（纯黑无界 `outer_border.a() == 0` 跳过；严禁绘制顶边横线）
        if skin.outer_border.a() > 0 && rect.height() >= 10.0 && rect.width() >= 20.0 {
            let rim_rgb = if skin.is_frosted {
                mix_rgb(skin.outer_border, Color32::WHITE, 0.38)
            } else {
                skin.outer_border
            };
            let edge = Rect::from_min_max(
                Pos2::new(rect.min.x + 0.5, rect.min.y),
                Pos2::new(rect.max.x - 0.5, rect.max.y - 0.5),
            );
            let pts = crate::ui::notch_shape::notch_outline(
                edge,
                flare,
                flare_h,
                (radius - 0.5).max(0.0),
            );
            if pts.len() >= 2 {
                shapes.push(egui::Shape::line(
                    pts,
                    Stroke::new((1.0 * s).max(1.0), with_alpha_scaled(rim_rgb, a)),
                ));
            }
        }
    }

    shapes
}

/// 绑定 `egui::Context` 构建贴顶凹肩刘海展开态壳体图元并登记实时模糊块。
#[allow(clippy::too_many_arguments)]
pub fn build_live_notch_shell_shapes(
    ctx: &egui::Context,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) -> Vec<egui::Shape> {
    build_live_notch_shell_shapes_with_light(
        ctx,
        rect,
        flare,
        flare_h,
        radius,
        skin,
        s,
        alpha,
        LiquidGlassLightState::default(),
    )
}

/// 带 iOS 26 实时光标折光状态的贴顶凹肩刘海壳体构建器（供展开态面板复用）。
#[allow(clippy::too_many_arguments)]
pub fn build_live_notch_shell_shapes_with_light(
    ctx: &egui::Context,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
    light: LiquidGlassLightState,
) -> Vec<egui::Shape> {
    if skin.uses_backdrop_blur && alpha > 0.15 {
        record_notch_glass_blur_pieces(ctx, rect, flare, flare_h, radius);
    }
    build_notch_shell_shapes_with_dynamics(
        rect,
        flare,
        flare_h,
        radius,
        skin,
        s,
        alpha,
        ctx.pixels_per_point().max(0.5),
        has_live_glass_blur(ctx),
        active_backdrop_luma_color(ctx),
        light,
    )
}

/// 绘制顶部收起态贴顶凹肩刘海壳体（自动登记实时模糊块，纯黑模式跳过落影）。
#[allow(clippy::too_many_arguments)]
pub fn paint_top_notch_shell(
    painter: &egui::Painter,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    skin: &DesktopSkinPalette,
    alpha: f32,
    scale: f32,
) {
    paint_top_notch_shell_with_light(
        painter,
        rect,
        flare,
        flare_h,
        radius,
        skin,
        alpha,
        scale,
        LiquidGlassLightState::default(),
    );
}

/// 带 iOS 26 实时光标折光状态的顶部贴顶凹肩刘海壳体绘制器。
#[allow(clippy::too_many_arguments)]
pub fn paint_top_notch_shell_with_light(
    painter: &egui::Painter,
    rect: Rect,
    flare: f32,
    flare_h: f32,
    radius: f32,
    skin: &DesktopSkinPalette,
    alpha: f32,
    scale: f32,
    light: LiquidGlassLightState,
) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point().max(0.5);
    if skin.uses_backdrop_blur && a > 0.15 {
        record_notch_glass_blur_pieces(ctx, rect, flare, flare_h, radius);
    }
    if !skin.is_borderless_black && skin.shadow_rgba.a() > 0 {
        let strength = (skin.shadow_rgba.a() as f32 / 52.0).clamp(0.35, 1.0) * a;
        painter.extend(crate::ui::notch_shape::notch_shadow_shapes(
            rect, flare, flare_h, radius, strength, ppp,
        ));
    }
    painter.extend(build_notch_shell_shapes_with_dynamics(
        rect,
        flare,
        flare_h,
        radius,
        skin,
        scale,
        a,
        ppp,
        has_live_glass_blur(ctx),
        active_backdrop_luma_color(ctx),
        light,
    ));
}

/// 绘制液态玻璃内嵌子卡片：
/// - 液态玻璃主题采用 iOS 26 叠层半透冰晶薄片 + 微型非对称菲涅尔折光边，营造通透景深；
/// - 其余主题保持纯净实底 + 单层清晰 1px 描边。
pub fn paint_liquid_glass_card(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    border: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    if skin.is_liquid_glass {
        let live_blur = has_live_glass_blur(painter.ctx());
        let [fr, fg, fb, fa] = fill.to_srgba_unmultiplied();
        let glass_a = if fa == 255 {
            if live_blur { 166 } else { 214 }
        } else {
            fa
        };
        painter.rect_filled(
            rect,
            radius,
            Color32::from_rgba_unmultiplied(fr, fg, fb, glass_a),
        );
        if let Some(rim) = build_ios26_fresnel_rim_mesh(
            rect,
            radius,
            (1.15 * s).clamp(0.95, 1.8),
            0.76,
            s,
            LiquidGlassLightState::default(),
            true,
        ) {
            painter.add(rim);
        }
        if border.a() > 0 {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(
                    (0.75 * s).max(0.75),
                    Color32::from_rgba_unmultiplied(18, 32, 58, 22),
                ),
                StrokeKind::Outside,
            );
        }
        return;
    }
    painter.rect_filled(rect, radius, fill);
    if border.a() > 0 {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new((1.0 * s).max(1.0), border),
            StrokeKind::Inside,
        );
    }
}

/// 两侧淡出的液态玻璃横向微细分割线。
pub fn paint_liquid_hairline(
    painter: &egui::Painter,
    x0: f32,
    x1: f32,
    y: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let w = x1 - x0;
    if w < 12.0 {
        return;
    }
    let fade = (w * 0.14).clamp(8.0 * s, 28.0 * s);
    let mid_col = skin.hairline;
    let soft_col = linear_scale_alpha(mid_col, 1.0 / 3.0);
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(x0 + fade, y)],
        Stroke::new(0.75 * s, soft_col),
    );
    painter.line_segment(
        [Pos2::new(x0 + fade, y), Pos2::new(x1 - fade, y)],
        Stroke::new(0.75 * s, mid_col),
    );
    painter.line_segment(
        [Pos2::new(x1 - fade, y), Pos2::new(x1, y)],
        Stroke::new(0.75 * s, soft_col),
    );
}

/// 上下淡出的液态玻璃纵向微细分割线（用于双栏分屏仪表与待办/饮水分栏）。
pub fn paint_vertical_hairline(
    painter: &egui::Painter,
    x: f32,
    y0: f32,
    y1: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let h = y1 - y0;
    if h < 12.0 {
        return;
    }
    let fade = (h * 0.18).clamp(6.0 * s, 16.0 * s);
    let mid_col = skin.hairline;
    let soft_col = linear_scale_alpha(mid_col, 1.0 / 3.0);
    painter.line_segment(
        [Pos2::new(x, y0), Pos2::new(x, y0 + fade)],
        Stroke::new(0.75 * s, soft_col),
    );
    painter.line_segment(
        [Pos2::new(x, y0 + fade), Pos2::new(x, y1 - fade)],
        Stroke::new(0.75 * s, mid_col),
    );
    painter.line_segment(
        [Pos2::new(x, y1 - fade), Pos2::new(x, y1)],
        Stroke::new(0.75 * s, soft_col),
    );
}

/// 小兜 · Pawkit 标志性立体水晶宝石猫爪徽章（用于百宝袋左上角、小窝/猫碗/收纳页眉）：
/// 忠实跟随用户百宝袋软垫颜色（有色软垫呈饱满宝石盘 + 奶油白浮雕肉垫；奶油白浅色软垫呈温润珍珠盘 + 焦糖豆沙肉垫）。
pub fn paint_brand_paw_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    accent: Color32,
    skin: &DesktopSkinPalette,
    hovered: bool,
) {
    let r = radius.max(6.0);
    let s = r / 11.0;

    let max_c = accent.r().max(accent.g()).max(accent.b()) as f32;
    let min_c = accent.r().min(accent.g()).min(accent.b()) as f32;
    let lum = (0.299 * accent.r() as f32 + 0.587 * accent.g() as f32 + 0.114 * accent.b() as f32) / 255.0;
    let sat = if max_c > 1.0 { (max_c - min_c) / max_c } else { 0.0 };
    let is_light_pearl = lum > 0.80 && sat < 0.24;

    // 提纯色度与明度层次，构造清透鲜活的宝石顶部色与饱满底部色
    let boost_rgb = |c: Color32, sat_k: f32, val_k: f32| -> Color32 {
        let rf = c.r() as f32;
        let gf = c.g() as f32;
        let bf = c.b() as f32;
        let avg = (rf + gf + bf) / 3.0;
        let nr = ((avg + (rf - avg) * sat_k) * val_k).clamp(0.0, 255.0) as u8;
        let ng = ((avg + (gf - avg) * sat_k) * val_k).clamp(0.0, 255.0) as u8;
        let nb = ((avg + (bf - avg) * sat_k) * val_k).clamp(0.0, 255.0) as u8;
        Color32::from_rgb(nr, ng, nb)
    };
    let (jewel_top, jewel_bot) = if is_light_pearl {
        (
            mix_rgb(accent, Color32::WHITE, if hovered { 0.52 } else { 0.36 }),
            mix_rgb(accent, Color32::from_rgb(198, 178, 158), if hovered { 0.28 } else { 0.36 }),
        )
    } else {
        (
            boost_rgb(accent, 1.38, if hovered { 1.12 } else { 1.06 }),
            boost_rgb(accent, 1.48, if hovered { 0.86 } else { 0.78 }),
        )
    };

    // 1. 底部柔和弥散投影（悬停时微微浮起增强）
    let shadow_dy = (if hovered { 1.45 } else { 1.0 }) * s;
    let shadow_col = if is_light_pearl {
        Color32::from_rgba_unmultiplied(16, 20, 30, if skin.is_dark { 62 } else { 24 })
    } else {
        Color32::from_rgba_unmultiplied(
            jewel_bot.r().saturating_sub(24),
            jewel_bot.g().saturating_sub(24),
            jewel_bot.b().saturating_sub(24),
            if skin.is_dark { 56 } else { 36 },
        )
    };
    painter.circle_filled(
        center + Vec2::new(0.0, shadow_dy * 1.18),
        r + (if hovered { 0.90 } else { 0.50 }) * s,
        with_alpha_scaled(shadow_col, 0.45),
    );
    painter.circle_filled(
        center + Vec2::new(0.0, shadow_dy),
        r + if hovered { 0.25 * s } else { 0.0 },
        shadow_col,
    );

    // 2. 纯净羽化圆盘 + 温润球顶高光 + 左上瓷釉月牙高光 + 极细半透珍珠白光边（Option A）
    painter.circle_filled(center, r, jewel_bot);
    painter.circle_filled(
        center - Vec2::new(0.0, r * 0.12),
        (r * 0.84).max(2.0),
        mix_rgb(jewel_bot, jewel_top, 0.84),
    );
    let sheen_alpha = if is_light_pearl { 130 } else { 96 };
    painter.circle_filled(
        center + Vec2::new(-r * 0.26, -r * 0.30),
        (r * 0.34).max(1.4),
        Color32::from_rgba_unmultiplied(255, 255, 255, sheen_alpha / 2),
    );
    painter.circle_filled(
        center + Vec2::new(-r * 0.30, -r * 0.34),
        (r * 0.17).max(0.9),
        Color32::from_rgba_unmultiplied(255, 255, 255, sheen_alpha),
    );
    let (rim_outer, rim_r) = if is_light_pearl {
        let col = if skin.is_dark || skin.is_liquid_glass {
            Color32::from_rgba_unmultiplied(255, 252, 248, 145)
        } else {
            Color32::from_rgba_unmultiplied(170, 145, 128, 58)
        };
        (col, (r - 0.45 * s).max(2.0))
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 253, 249, 125),
            (r - 0.55 * s).max(2.0),
        )
    };
    painter.circle_stroke(center, rim_r, Stroke::new((0.9 * s).max(0.85), rim_outer));

    // 3. 浮雕圆润猫爪肉垫（珍珠浅盘配豆沙暖棕爪垫，有色宝石盘配奶油白爪垫）
    let (pad_shadow, pad_fg) = if is_light_pearl {
        (
            Color32::from_rgba_unmultiplied(112, 68, 50, 84),
            Color32::from_rgb(190, 110, 84),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(
                jewel_bot.r().saturating_sub(42),
                jewel_bot.g().saturating_sub(42),
                jewel_bot.b().saturating_sub(42),
                110,
            ),
            Color32::from_rgb(255, 253, 249),
        )
    };
    let u = r * 0.66;

    let draw_pads = |offset: Vec2, col: Color32| {
        let c = center + offset;
        // 紧致心形软垫主掌（在 19.5pt 与 24.5pt 尺寸下均保持利落呼吸感）
        painter.circle_filled(c + Vec2::new(0.0, 0.21 * u), 0.265 * u, col);
        painter.circle_filled(c + Vec2::new(-0.195 * u, 0.34 * u), 0.215 * u, col);
        painter.circle_filled(c + Vec2::new(0.195 * u, 0.34 * u), 0.215 * u, col);
        painter.circle_filled(c + Vec2::new(0.0, 0.37 * u), 0.145 * u, col);
        let toes = [
            (-0.54 * u, -0.01 * u, 0.148 * u, -0.042 * u, 0.052 * u),
            (-0.215 * u, -0.35 * u, 0.158 * u, -0.022 * u, 0.054 * u),
            (0.215 * u, -0.35 * u, 0.158 * u, 0.022 * u, 0.054 * u),
            (0.54 * u, -0.01 * u, 0.148 * u, 0.042 * u, 0.052 * u),
        ];
        for (tx, ty, tr, dx, dy) in toes {
            painter.circle_filled(c + Vec2::new(tx - dx * 0.5, ty - dy * 0.5), tr, col);
            painter.circle_filled(c + Vec2::new(tx + dx * 0.5, ty + dy * 0.5), tr * 0.90, col);
        }
    };

    draw_pads(Vec2::new(0.0, 0.62 * s), pad_shadow);
    draw_pads(Vec2::ZERO, pad_fg);
}

/// 面板/抽屉顶栏同源极简猫爪入口（完全跟随当前主题 `Paper -> Ink` 纸墨色阶，零异色圆盘撞色）。
pub fn paint_theme_header_paw(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    skin: &DesktopSkinPalette,
    hovered: bool,
    pressed: bool,
) {
    let r = radius.max(6.0);
    if hovered || pressed {
        let bg = if pressed {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        painter.circle_filled(center, r * 1.04, bg);
    }
    let fg = if hovered || pressed {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let k = if pressed { 0.92 } else { 1.0 };
    let u = r * 0.68 * k;
    painter.circle_filled(center + Vec2::new(0.0, 0.16 * u), 0.30 * u, fg);
    painter.circle_filled(center + Vec2::new(-0.19 * u, 0.30 * u), 0.23 * u, fg);
    painter.circle_filled(center + Vec2::new(0.19 * u, 0.30 * u), 0.23 * u, fg);
    painter.circle_filled(center + Vec2::new(0.0, 0.34 * u), 0.17 * u, fg);
    let toes = [
        (-0.54 * u, -0.04 * u, 0.165 * u, -0.045 * u, 0.055 * u),
        (-0.20 * u, -0.34 * u, 0.180 * u, -0.025 * u, 0.060 * u),
        (0.20 * u, -0.34 * u, 0.180 * u, 0.025 * u, 0.060 * u),
        (0.54 * u, -0.04 * u, 0.165 * u, 0.045 * u, 0.055 * u),
    ];
    for (tx, ty, tr, dx, dy) in toes {
        painter.circle_filled(center + Vec2::new(tx - dx * 0.5, ty - dy * 0.5), tr, fg);
        painter.circle_filled(center + Vec2::new(tx + dx * 0.5, ty + dy * 0.5), tr * 0.90, fg);
    }
}

/// 面板表面保持极净无瑕（遵循同源纸墨纯净画布原则，不叠加异色色带或猫爪水印）。
pub fn paint_desktop_panel_decor(
    _painter: &egui::Painter,
    _rect: Rect,
    _radius: f32,
    _panel_t: f32,
    _skin: &DesktopSkinPalette,
    _s: f32,
) {
}

/// Step 2：百宝袋处于猫旁/桌面自由态（未在顶栏）时，围绕 3D 球体描绘极简外环状态感知：
/// - 番茄专注 / 休息时展示外圈顺滑进度弧；
/// - 播放音乐时展示主题色微声波弧；
/// - 存在待处理提醒时轻亮提示晕环。
#[allow(clippy::too_many_arguments)]
pub fn paint_sphere_ambient_status(
    painter: &egui::Painter,
    center: Pos2,
    sphere_size: f32,
    focus_frac: Option<(f32, bool)>,
    music_playing: bool,
    music_phase: f32,
    pending_accent: Option<Color32>,
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.02 {
        return;
    }
    let skin = active_desktop_skin(painter.ctx());
    let s = (sphere_size / 40.0).max(0.35);
    let r = 17.0 * s + 2.6 * s;

    if let Some((frac, is_break)) = focus_frac {
        let track = Color32::from_rgba_unmultiplied(120, 118, 128, (55.0 * alpha) as u8);
        let fill = with_alpha_scaled(if is_break { skin.sage } else { skin.caramel }, alpha);
        painter.circle_stroke(center, r, Stroke::new((2.1 * s).max(1.5), track));
        let segs = ((frac.clamp(0.0, 1.0) * 32.0).round() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=segs)
            .map(|i| {
                let a = start + std::f32::consts::TAU * frac.clamp(0.0, 1.0) * (i as f32 / segs as f32);
                Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new((2.2 * s).max(1.6), fill)));
    } else if let Some(acc) = pending_accent {
        painter.circle_stroke(
            center,
            r,
            Stroke::new((1.8 * s).max(1.3), with_alpha_scaled(acc, 0.58 * alpha)),
        );
    }

    if music_playing {
        // 顶部右上方一小段灵动主题色声波弧 + 随节拍呼吸的小音珠，零文字占用
        let pulse = 0.55 + 0.45 * (music_phase * 4.2).sin().abs();
        let col = with_alpha_scaled(skin.caramel, (0.72 + 0.25 * pulse) * alpha);
        let r_m = r + 1.8 * s;
        let start = -0.35f32;
        let end = 0.65f32;
        let pts: Vec<Pos2> = (0..=10)
            .map(|i| {
                let a = start + (end - start) * (i as f32 / 10.0);
                Pos2::new(center.x + r_m * a.cos(), center.y + r_m * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new((1.9 * s).max(1.4), col)));
        let dot_a = end + 0.22;
        painter.circle_filled(
            Pos2::new(center.x + r_m * dot_a.cos(), center.y + r_m * dot_a.sin()),
            (1.9 * s * (0.85 + 0.25 * pulse)).max(1.4),
            col,
        );
    }
}
