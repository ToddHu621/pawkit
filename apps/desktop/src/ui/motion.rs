//! 小兜 · Pawkit 灵动微动效引擎（静止 0% CPU · 交互与事件按需唤醒 · 全局无障碍 `reduce_motion` 兼容）。
//!
//! 统一承载 12 项高契合桌面陪伴微动效原语：
//! - **16 Easing**：统一缓动令牌（`ease_out_cubic` / `ease_out_quint` / `ease_in_cubic` / `ease_in_out_cubic`）
//! - **15 Spring Animation**：二阶物理阻尼弹簧（`SpringPreset`、`step_spring_1d`、`step_spring_2d`）
//! - **04 Magnetic Button**：核心圆形控件（猫爪软垫球 / 播放圆钮）指针靠近微磁吸偏移
//! - **11 Hover Lift**：卡片与胶囊按钮悬停微上浮 + 按下微沉落影
//! - **10 Count Up**：打卡数值缓出递增与顶栏时钟跨分钟翻页滚字（`paint_odometer_clock`）
//! - **13 Stagger Animation**：多卡片切页/展开错峰浮现（`stagger_progress` / `stagger_card_scope`）
//! - **14 Marquee Edge Fade**：超长滚动文本左右边缘羽化渐隐遮罩（`paint_horizontal_edge_fade`）
//! - **03 Border Beam**：单圈圆角矩形周长参数化流光扫边（`paint_border_beam`，播完即停）
//! - **08 Shimmer**：异步加载等待态与饮水打卡进度条柔和斜向流光（`paint_shimmer_sweep`）
//! - **12 Typewriter**：进宝日常陪伴气泡无跳动双段式逐字吐字（`typewriter_companion_job`）
//! - **06 3D Tilt**：进宝纪念名片与手账卡轻 2.5D 拍立得倾斜（`compute_card_25d_tilt` / `paint_25d_tilted_card_bg`）

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use eframe::egui::{
    self, Color32, FontId, Id, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
    text::{LayoutJob, TextFormat},
};

use super::theme::paint_crisp_galley;

// ============================================================================
// 16. Easing 统一缓动曲线规范
// ============================================================================

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[inline]
pub fn ease_out_quint(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    let u2 = u * u;
    1.0 - u2 * u2 * u
}

#[inline]
pub fn ease_in_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x
}

#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        let u = -2.0 * x + 2.0;
        1.0 - (u * u * u) * 0.5
    }
}

#[inline]
pub fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn stable_frame_dt(ctx: &egui::Context) -> f32 {
    ctx.input(|i| i.stable_dt.clamp(0.002, 0.05))
}

#[inline]
fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

// ============================================================================
// 15. Spring Animation 二阶物理阻尼弹簧
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct SpringPreset {
    /// 自然角频率 (rad/s)
    pub omega: f32,
    /// 阻尼比（< 1.0 微欠阻尼 Q 弹，= 1.0 临界阻尼无回弹）
    pub zeta: f32,
}

impl SpringPreset {
    /// 顶栏灵动胶囊伸缩形变（紧凑丝滑、极轻微 Q 弹感，高刷屏下瞬时响应落定）
    pub const ISLAND_MORPH: Self = Self {
        omega: 31.0,
        zeta: 0.84,
    };
    /// 面板 / 抽屉 / 陪伴气泡展开（紧致微弹）
    pub const PANEL_OPEN: Self = Self {
        omega: 29.0,
        zeta: 0.84,
    };
    /// 面板 / 抽屉收起（临界阻尼干脆利落，零回弹拖尾）
    pub const SNAPPY_EXIT: Self = Self {
        omega: 38.0,
        zeta: 1.0,
    };
    /// 猫爪软垫按压与磁吸回位（Q 弹软糯）
    pub const CUSHION_BOUNCE: Self = Self {
        omega: 30.0,
        zeta: 0.72,
    };
    /// iOS 26 液态玻璃浮动透镜滑块（速度驱动弹性形变 + 清脆微弹落位）
    pub const LIQUID_LENS: Self = Self {
        omega: 27.0,
        zeta: 0.72,
    };
    /// iOS 26 液态玻璃光标折光追随（柔顺光学惯性，静止立即收零）
    pub const LIQUID_SPECULAR: Self = Self {
        omega: 22.0,
        zeta: 0.86,
    };
}

/// 单维二阶阻尼弹簧步进。落定后自动清零速度并对齐 `target`，返回 `false`（0% 静默开销）。
pub fn step_spring_1d(
    value: &mut f32,
    vel: &mut f32,
    target: f32,
    dt: f32,
    preset: SpringPreset,
    epsilon: f32,
    reduce_motion: bool,
) -> bool {
    let eps = epsilon.max(1e-4);
    if reduce_motion {
        let changed = (*value - target).abs() > eps || vel.abs() > eps;
        *value = target;
        *vel = 0.0;
        return changed;
    }
    if (*value - target).abs() <= eps && vel.abs() <= eps * 6.0 {
        let changed = (*value - target).abs() > 1e-5 || vel.abs() > 1e-5;
        *value = target;
        *vel = 0.0;
        return changed;
    }
    let dt_clamped = dt.clamp(0.0, 0.08);
    if dt_clamped <= 1e-5 {
        return true;
    }
    let substeps = ((dt_clamped / 0.004).ceil() as usize).clamp(1, 20);
    let h = dt_clamped / (substeps as f32);
    let w2 = preset.omega * preset.omega;
    let damp = 2.0 * preset.zeta * preset.omega;
    let mut x = *value;
    let mut v = *vel;
    for _ in 0..substeps {
        let acc = -w2 * (x - target) - damp * v;
        v += acc * h;
        x += v * h;
    }
    if (x - target).abs() <= eps && v.abs() <= eps * 6.0 {
        *value = target;
        *vel = 0.0;
        false
    } else {
        *value = x;
        *vel = v;
        true
    }
}

/// 二维弹簧步进（供微磁吸与 2.5D 倾斜使用）。
pub fn step_spring_2d(
    pos: &mut Vec2,
    vel: &mut Vec2,
    target: Vec2,
    dt: f32,
    preset: SpringPreset,
    epsilon: f32,
    reduce_motion: bool,
) -> bool {
    let ax = step_spring_1d(
        &mut pos.x,
        &mut vel.x,
        target.x,
        dt,
        preset,
        epsilon,
        reduce_motion,
    );
    let ay = step_spring_1d(
        &mut pos.y,
        &mut vel.y,
        target.y,
        dt,
        preset,
        epsilon,
        reduce_motion,
    );
    ax || ay
}

// ============================================================================
// 04. Magnetic Button 核心圆钮微磁吸
// ============================================================================

#[derive(Clone, Copy, Default)]
struct MagneticEntry {
    offset: Vec2,
    vel: Vec2,
}

/// 当指针靠近圆心 `pull_radius` 范围内时，产生最多 `max_offset` 的柔和磁吸偏移；离开后弹簧平滑归零。
pub fn magnetic_pull_offset(
    ctx: &egui::Context,
    id: Id,
    center: Pos2,
    pointer: Option<Pos2>,
    pull_radius: f32,
    max_offset: f32,
    reduce_motion: bool,
) -> (Vec2, bool) {
    if reduce_motion || pull_radius <= 1.0 || max_offset <= 0.05 {
        return (Vec2::ZERO, false);
    }
    let target = if let Some(pt) = pointer {
        let delta = pt - center;
        let dist = delta.length();
        if dist < pull_radius && dist > 0.01 {
            let ratio = dist / pull_radius;
            let falloff = (1.0 - ratio * ratio).max(0.0);
            let raw = delta * (0.28 * falloff);
            let len = raw.length();
            if len > max_offset {
                raw * (max_offset / len)
            } else {
                raw
            }
        } else {
            Vec2::ZERO
        }
    } else {
        Vec2::ZERO
    };

    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<MagneticEntry>(id))
        .unwrap_or_default();
    let animating = step_spring_2d(
        &mut entry.offset,
        &mut entry.vel,
        target,
        dt,
        SpringPreset::CUSHION_BOUNCE,
        0.03,
        reduce_motion,
    );
    ctx.data_mut(|d| d.insert_temp(id, entry));
    if animating {
        ctx.request_repaint();
    }
    (entry.offset, animating)
}

// ============================================================================
// 11. Hover Lift 悬停上浮与按压微沉
// ============================================================================

#[derive(Clone, Copy, Default)]
struct HoverLiftEntry {
    val: f32,
    vel: f32,
}

/// 返回平滑悬停抬升系数：常态 `0.0`，悬停渐进 `1.0`，按压微沉 `-0.45`。
pub fn hover_lift_factor(
    ctx: &egui::Context,
    id: Id,
    hovered: bool,
    pressed: bool,
    reduce_motion: bool,
) -> (f32, bool) {
    let target = if pressed {
        -0.45
    } else if hovered {
        1.0
    } else {
        0.0
    };
    if reduce_motion {
        return (if pressed { -0.3 } else { 0.0 }, false);
    }
    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<HoverLiftEntry>(id))
        .unwrap_or_default();
    let preset = if hovered && !pressed {
        SpringPreset::CUSHION_BOUNCE
    } else {
        SpringPreset::SNAPPY_EXIT
    };
    let animating = step_spring_1d(
        &mut entry.val,
        &mut entry.vel,
        target,
        dt,
        preset,
        0.015,
        reduce_motion,
    );
    ctx.data_mut(|d| d.insert_temp(id, entry));
    if animating {
        ctx.request_repaint();
    }
    (entry.val, animating)
}

#[inline]
pub fn apply_hover_lift_rect(rect: Rect, lift_factor: f32, max_lift_pt: f32) -> Rect {
    rect.translate(Vec2::new(0.0, -lift_factor * max_lift_pt))
}

// ============================================================================
// 10. Count Up 数字缓出递增 & 顶栏时钟跨分钟翻页滚字
// ============================================================================

#[derive(Clone, Copy)]
struct CountUpEntry {
    from_val: f32,
    target_val: f32,
    elapsed: f32,
    duration: f32,
}

/// 手动触发某个 `CountUp` 槽位从指定起点重新滚字（例如首次打开小本本纪念名片）。
pub fn trigger_count_up_from(ctx: &egui::Context, id: Id, from_val: f32, target_val: f32, duration: f32) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            CountUpEntry {
                from_val,
                target_val,
                elapsed: 0.0,
                duration: duration.max(0.08),
            },
        );
    });
}

/// 当 `target` 发生变化时自动从当前显示值缓出递增/递减至新目标；静止时 0 开销。
pub fn animate_count_up(
    ctx: &egui::Context,
    id: Id,
    target: f32,
    duration: f32,
    reduce_motion: bool,
) -> (f32, bool) {
    let dur = duration.max(0.08);
    if reduce_motion {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                CountUpEntry {
                    from_val: target,
                    target_val: target,
                    elapsed: dur,
                    duration: dur,
                },
            );
        });
        return (target, false);
    }

    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<CountUpEntry>(id))
        .unwrap_or(CountUpEntry {
            from_val: target,
            target_val: target,
            elapsed: dur,
            duration: dur,
        });

    if (entry.target_val - target).abs() > 1e-4 {
        let p_prev = ease_out_quint((entry.elapsed / entry.duration.max(0.08)).clamp(0.0, 1.0));
        let cur_displayed = entry.from_val + (entry.target_val - entry.from_val) * p_prev;
        entry.from_val = cur_displayed;
        entry.target_val = target;
        entry.elapsed = 0.0;
        entry.duration = dur;
    }

    if entry.elapsed < entry.duration {
        entry.elapsed = (entry.elapsed + dt).min(entry.duration);
        let p = ease_out_quint((entry.elapsed / entry.duration).clamp(0.0, 1.0));
        let val = entry.from_val + (entry.target_val - entry.from_val) * p;
        let still_anim = entry.elapsed < entry.duration - 1e-4;
        ctx.data_mut(|d| d.insert_temp(id, entry));
        if still_anim {
            ctx.request_repaint();
        }
        (if still_anim { val } else { target }, still_anim)
    } else {
        ctx.data_mut(|d| d.insert_temp(id, entry));
        (target, false)
    }
}

#[derive(Clone)]
struct OdometerClockEntry {
    prev_text: String,
    cur_text: String,
    elapsed: f32,
}

/// 顶栏胶囊时钟翻页绘制：常态单次绘制 0 开销；跨分钟瞬间仅变化尾数向上轻翻滚入（0.28s）。
/// 返回 `(总尺寸, 是否动画中)`。
#[allow(clippy::too_many_arguments)]
pub fn paint_odometer_clock(
    ctx: &egui::Context,
    painter: &Painter,
    id: Id,
    pos_center_y_left_x: Pos2,
    time_str: &str,
    font_id: FontId,
    color: Color32,
    reduce_motion: bool,
) -> (Vec2, bool) {
    let full_g = painter.layout_no_wrap(time_str.to_string(), font_id.clone(), color);
    let size = full_g.size();
    let base_pos = Pos2::new(pos_center_y_left_x.x, pos_center_y_left_x.y - size.y * 0.5);

    if reduce_motion {
        paint_crisp_galley(painter, base_pos, full_g, color);
        return (size, false);
    }

    let dur = 0.28_f32;
    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<OdometerClockEntry>(id))
        .unwrap_or_else(|| OdometerClockEntry {
            prev_text: time_str.to_string(),
            cur_text: time_str.to_string(),
            elapsed: dur,
        });

    if entry.cur_text != time_str {
        entry.prev_text = entry.cur_text.clone();
        entry.cur_text = time_str.to_string();
        entry.elapsed = 0.0;
    }

    if entry.elapsed >= dur || entry.prev_text == entry.cur_text || entry.prev_text.len() != time_str.len() {
        entry.elapsed = dur;
        ctx.data_mut(|d| d.insert_temp(id, entry));
        paint_crisp_galley(painter, base_pos, full_g, color);
        return (size, false);
    }

    entry.elapsed = (entry.elapsed + dt).min(dur);
    let p = ease_out_quint((entry.elapsed / dur).clamp(0.0, 1.0));
    let animating = entry.elapsed < dur - 1e-4;
    let prev_copy = entry.prev_text.clone();
    ctx.data_mut(|d| d.insert_temp(id, entry));
    if animating {
        ctx.request_repaint();
    }

    // 拆分公共不变前缀（如 "13:4"）与跳变后缀（如 "1" -> "2"）
    let common_bytes = prev_copy
        .bytes()
        .zip(time_str.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let split = if time_str.is_char_boundary(common_bytes) && prev_copy.is_char_boundary(common_bytes) {
        common_bytes
    } else {
        0
    };

    let prefix = &time_str[..split];
    let old_suf = &prev_copy[split..];
    let new_suf = &time_str[split..];

    let mut suffix_x = base_pos.x;
    if !prefix.is_empty() {
        let pg = painter.layout_no_wrap(prefix.to_string(), font_id.clone(), color);
        suffix_x += pg.size().x;
        paint_crisp_galley(painter, base_pos, pg, color);
    }

    let clip_r = Rect::from_min_size(
        Pos2::new(suffix_x - 1.0, base_pos.y - 1.0),
        Vec2::new((size.x - (suffix_x - base_pos.x) + 4.0).max(8.0), size.y + 2.0),
    );
    let cp = painter.with_clip_rect(clip_r);
    let travel = size.y * 0.72;

    let old_alpha = ((1.0 - p) * (color.a() as f32)).round() as u8;
    if old_alpha > 4 {
        let old_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), old_alpha);
        let og = cp.layout_no_wrap(old_suf.to_string(), font_id.clone(), old_col);
        paint_crisp_galley(
            &cp,
            Pos2::new(suffix_x, base_pos.y - p * travel),
            og,
            old_col,
        );
    }

    let new_alpha = (p * (color.a() as f32)).round() as u8;
    let new_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), new_alpha);
    let ng = cp.layout_no_wrap(new_suf.to_string(), font_id, new_col);
    paint_crisp_galley(
        &cp,
        Pos2::new(suffix_x, base_pos.y + (1.0 - p) * travel),
        ng,
        new_col,
    );

    (size, animating)
}

// ============================================================================
// 13. Stagger Animation 切页 / 展开错峰浮现
// ============================================================================

#[derive(Clone, Copy)]
struct StaggerGroupEntry {
    state_key: u64,
    elapsed: f32,
}

/// 重置某个错峰动画组（例如窗口刚打开时主动播放一次首屏错峰）。
pub fn trigger_stagger_group(ctx: &egui::Context, group_id: Id, state_key: u64) {
    ctx.data_mut(|d| {
        d.insert_temp(
            group_id,
            StaggerGroupEntry {
                state_key,
                elapsed: 0.0,
            },
        );
    });
}

/// 推进错峰组计时（每帧在容器顶部调用一次，同帧内多张子卡片共享同一 `elapsed`）。
pub fn step_stagger_group(
    ctx: &egui::Context,
    group_id: Id,
    state_key: u64,
    max_items: usize,
    reduce_motion: bool,
) -> (f32, bool) {
    let total_dur = 0.18 + (max_items.min(8) as f32) * 0.028;
    if reduce_motion {
        ctx.data_mut(|d| {
            d.insert_temp(
                group_id,
                StaggerGroupEntry {
                    state_key,
                    elapsed: total_dur,
                },
            );
        });
        return (total_dur, false);
    }
    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<StaggerGroupEntry>(group_id))
        .unwrap_or(StaggerGroupEntry {
            state_key,
            // 默认初始已稳态（兼容无时钟无事件静态快照），真实打开或切换 state_key 时触发
            elapsed: total_dur,
        });
    if entry.state_key != state_key {
        entry.state_key = state_key;
        entry.elapsed = 0.0;
    } else if entry.elapsed < total_dur {
        entry.elapsed = (entry.elapsed + dt).min(total_dur);
    }
    let anim = entry.elapsed < total_dur - 1e-4;
    ctx.data_mut(|d| d.insert_temp(group_id, entry));
    if anim {
        ctx.request_repaint();
    }
    (entry.elapsed, anim)
}

#[inline]
pub fn stagger_item_progress(group_elapsed: f32, index: usize, reduce_motion: bool) -> f32 {
    if reduce_motion {
        return 1.0;
    }
    let delay = (index.min(8) as f32) * 0.028;
    let dur = 0.18_f32;
    ease_out_quint(((group_elapsed - delay) / dur).clamp(0.0, 1.0))
}

/// 包裹单张卡片/条目的错峰入场作用域：保持 X 轴宽度 100% 不变，仅施加轻盈透明度渐显与微上浮。
/// 返回本条目在该帧临时附加的顶部垂直位移 `dy`（便于需要精确测量内容净高的容器扣除）。
pub fn stagger_item_scope(
    ui: &mut egui::Ui,
    group_elapsed: f32,
    index: usize,
    rise_pt: f32,
    reduce_motion: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> f32 {
    let p = stagger_item_progress(group_elapsed, index, reduce_motion);
    if p >= 0.999 {
        add_contents(ui);
        0.0
    } else {
        let dy = (1.0 - p) * rise_pt;
        ui.scope(|ui| {
            ui.multiply_opacity(0.36 + 0.64 * p);
            if dy > 0.05 {
                ui.add_space(dy);
            }
            add_contents(ui);
        });
        dy
    }
}

// ============================================================================
// 14. Marquee 跑马灯左右边缘羽化渐隐遮罩
// ============================================================================

/// 在限宽横向滚动条左右侧绘制平滑预乘 Alpha 羽化遮罩（单 Mesh 渐变，消除文字贴边硬截断）。
pub fn paint_horizontal_edge_fade(
    painter: &Painter,
    rect: Rect,
    fade_w: f32,
    bg_color: Color32,
    fade_left: bool,
    fade_right: bool,
) {
    let fw = fade_w.min(rect.width() * 0.35);
    if fw <= 1.0 || bg_color.a() == 0 || (!fade_left && !fade_right) {
        return;
    }
    let mut mesh = Mesh::default();
    if fade_left {
        let x0 = rect.min.x;
        let x1 = rect.min.x + fw;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(x0, rect.min.y), bg_color);
        mesh.colored_vertex(Pos2::new(x1, rect.min.y), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x1, rect.max.y), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x0, rect.max.y), bg_color);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    if fade_right {
        let x0 = rect.max.x - fw;
        let x1 = rect.max.x;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(x0, rect.min.y), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x1, rect.min.y), bg_color);
        mesh.colored_vertex(Pos2::new(x1, rect.max.y), bg_color);
        mesh.colored_vertex(Pos2::new(x0, rect.max.y), Color32::TRANSPARENT);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(Shape::mesh(mesh));
}

// ============================================================================
// 03. Border Beam 单圈圆角边缘流光（仅高优到达/达标瞬间单次扫过）
// ============================================================================

/// 计算圆角矩形边界上归一化弧长 `frac`（`0.0..1.0`，从顶部正中顺时针出发）对应的精确坐标。
pub fn rounded_rect_perimeter_point(rect: Rect, radius: f32, frac: f32) -> Pos2 {
    let r = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let sw = (rect.width() - 2.0 * r).max(0.0);
    let sh = (rect.height() - 2.0 * r).max(0.0);
    let arc = std::f32::consts::FRAC_PI_2 * r;
    let total = 2.0 * (sw + sh) + 4.0 * arc;
    if total <= 1e-3 {
        return rect.center();
    }
    // 从顶部中点顺时针：右上半直边 -> 右上圆角 -> 右直边 -> 右下圆角 -> 底直边 -> 左下圆角 -> 左直边 -> 左上圆角 -> 左上半直边
    let mut d = frac.rem_euclid(1.0) * total;
    let half_sw = sw * 0.5;

    if d <= half_sw {
        return Pos2::new(rect.center().x + d, rect.min.y);
    }
    d -= half_sw;

    if d <= arc && r > 0.0 {
        let ang = -std::f32::consts::FRAC_PI_2 + (d / r);
        let c = Pos2::new(rect.max.x - r, rect.min.y + r);
        return Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin());
    }
    d -= arc;

    if d <= sh {
        return Pos2::new(rect.max.x, rect.min.y + r + d);
    }
    d -= sh;

    if d <= arc && r > 0.0 {
        let ang = d / r;
        let c = Pos2::new(rect.max.x - r, rect.max.y - r);
        return Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin());
    }
    d -= arc;

    if d <= sw {
        return Pos2::new(rect.max.x - r - d, rect.max.y);
    }
    d -= sw;

    if d <= arc && r > 0.0 {
        let ang = std::f32::consts::FRAC_PI_2 + (d / r);
        let c = Pos2::new(rect.min.x + r, rect.max.y - r);
        return Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin());
    }
    d -= arc;

    if d <= sh {
        return Pos2::new(rect.min.x, rect.max.y - r - d);
    }
    d -= sh;

    if d <= arc && r > 0.0 {
        let ang = std::f32::consts::PI + (d / r);
        let c = Pos2::new(rect.min.x + r, rect.min.y + r);
        return Pos2::new(c.x + r * ang.cos(), c.y + r * ang.sin());
    }
    d -= arc;

    Pos2::new((rect.min.x + r + d).min(rect.center().x), rect.min.y)
}

/// 沿圆角矩形外框绘制一道渐变彗星流光（`progress` 为 `0.0..=1.0`；首尾自带淡入淡出包络）。
pub fn paint_border_beam(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    progress: f32,
    color: Color32,
    stroke_w: f32,
) {
    let p = progress.clamp(0.0, 1.0);
    // 首尾 12% 包络柔化，避免起止帧突兀闪现
    let env = if p < 0.12 {
        p / 0.12
    } else if p > 0.86 {
        (1.0 - p) / 0.14
    } else {
        1.0
    }
    .clamp(0.0, 1.0);
    if env <= 0.02 {
        return;
    }

    let inset = rect.shrink(stroke_w * 0.5);
    let r = (radius - stroke_w * 0.5).max(1.0);
    let beam_span = 0.22_f32;
    let segs = 20usize;
    let mut prev_pt = rounded_rect_perimeter_point(inset, r, p - beam_span);

    for i in 1..=segs {
        let t = (i as f32) / (segs as f32);
        let s = p - beam_span * (1.0 - t);
        let cur_pt = rounded_rect_perimeter_point(inset, r, s);
        let tail_gain = t * t * env;
        let glow_a = ((color.a() as f32) * 0.24 * tail_gain).round() as u8;
        if glow_a > 2 {
            let glow_c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), glow_a);
            painter.line_segment([prev_pt, cur_pt], Stroke::new(stroke_w * 2.4, glow_c));
        }
        let core_a = ((color.a() as f32) * 0.92 * tail_gain).round() as u8;
        if core_a > 2 {
            // 头部微融暖白高光
            let head_mix = (t - 0.72).max(0.0) / 0.28;
            let cr = (color.r() as f32 + (255.0 - color.r() as f32) * head_mix * 0.55) as u8;
            let cg = (color.g() as f32 + (252.0 - color.g() as f32) * head_mix * 0.55) as u8;
            let cb = (color.b() as f32 + (245.0 - color.b() as f32) * head_mix * 0.55) as u8;
            let core_c = Color32::from_rgba_unmultiplied(cr, cg, cb, core_a);
            painter.line_segment(
                [prev_pt, cur_pt],
                Stroke::new(stroke_w * (0.65 + 0.55 * t), core_c),
            );
        }
        prev_pt = cur_pt;
    }
}

#[derive(Clone, Copy)]
struct OneShotEntry {
    elapsed: f32,
    duration: f32,
    active: bool,
}

/// 触发一次单圈边缘流光（或单次流光扫过），跑完自动静默。
pub fn trigger_one_shot(ctx: &egui::Context, id: Id, duration: f32) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            OneShotEntry {
                elapsed: 0.0,
                duration: duration.max(0.15),
                active: true,
            },
        );
    });
    ctx.request_repaint();
}

/// 轮询单次动效进度 `Some(0.0..1.0)`；未激活或已播完返回 `None`（0% CPU）。
pub fn poll_one_shot(ctx: &egui::Context, id: Id, reduce_motion: bool) -> Option<f32> {
    if reduce_motion {
        return None;
    }
    let dt = stable_frame_dt(ctx);
    let mut entry = ctx.data_mut(|d| d.get_temp::<OneShotEntry>(id))?;
    if !entry.active {
        return None;
    }
    entry.elapsed += dt;
    if entry.elapsed >= entry.duration {
        entry.active = false;
        ctx.data_mut(|d| d.insert_temp(id, entry));
        None
    } else {
        let p = (entry.elapsed / entry.duration).clamp(0.0, 1.0);
        ctx.data_mut(|d| d.insert_temp(id, entry));
        ctx.request_repaint();
        Some(p)
    }
}

// ============================================================================
// 08. Shimmer 柔和斜向流光扫过（异步加载等待态 & 打卡进度条水光）
// ============================================================================

/// 在 `rect` 内绘制一道裁切安全的柔和斜向流光带（`phase` 为 `0.0..=1.0`）。
pub fn paint_shimmer_sweep(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    phase: f32,
    tint: Color32,
    peak_alpha: f32,
) {
    let inner = rect.shrink((radius * 0.18).clamp(0.5, 2.5));
    if inner.width() <= 6.0 || inner.height() <= 2.0 || peak_alpha <= 0.01 {
        return;
    }
    let p = ease_in_out_cubic(phase.clamp(0.0, 1.0));
    let band_w = (inner.width() * 0.38).clamp(24.0, 96.0);
    let slant = (inner.height() * 0.28).min(16.0);
    let start_x = inner.min.x - band_w - slant;
    let end_x = inner.max.x + band_w + slant;
    let cx = start_x + (end_x - start_x) * p;

    let mk = |mul: f32| -> Color32 {
        let a = ((peak_alpha * mul).clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            Color32::TRANSPARENT
        } else {
            Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), a)
        }
    };

    let stops = [
        (-0.50 * band_w, mk(0.0)),
        (-0.18 * band_w, mk(0.55)),
        (0.0, mk(1.0)),
        (0.18 * band_w, mk(0.55)),
        (0.50 * band_w, mk(0.0)),
    ];

    let cp = painter.with_clip_rect(inner);
    let mut mesh = Mesh::default();
    for (dx, col) in stops {
        mesh.colored_vertex(Pos2::new(cx + dx + slant * 0.5, inner.min.y), col);
        mesh.colored_vertex(Pos2::new(cx + dx - slant * 0.5, inner.max.y), col);
    }
    for i in 0..4u32 {
        let b = i * 2;
        mesh.add_triangle(b, b + 2, b + 3);
        mesh.add_triangle(b, b + 3, b + 1);
    }
    cp.add(Shape::mesh(mesh));
}

/// 仅供真实加载中（如 `lyr.loading` / `mail.checking`）使用的循环流光相位；加载结束停止调用即 0 开销。
pub fn active_loading_shimmer_phase(ctx: &egui::Context, id: Id, period_secs: f32, reduce_motion: bool) -> Option<f32> {
    if reduce_motion {
        return None;
    }
    let dt = stable_frame_dt(ctx);
    let period = period_secs.max(0.5);
    let mut acc = ctx.data_mut(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    acc = (acc + dt).rem_euclid(period);
    ctx.data_mut(|d| d.insert_temp(id, acc));
    ctx.request_repaint();
    Some(acc / period)
}

// ============================================================================
// 12. Typewriter 进宝日常陪伴气泡逐字轻吐（零排版抖动 · 保持完整 Galley 文本）
// ============================================================================

#[derive(Clone, Copy)]
struct TypewriterEntry {
    text_hash: u64,
    elapsed: f32,
}

/// 专为 `BubbleKind::Companion` 打造的零跳动打字机 `LayoutJob`：
/// 已揭示前缀着主色，未揭示后缀着全透明色，从而气泡宽高与 `galley.text()` 从第 0 帧起 100% 恒定。
pub fn typewriter_companion_job(
    ctx: &egui::Context,
    id: Id,
    text: &str,
    font_id: FontId,
    color: Color32,
    reduce_motion: bool,
) -> (LayoutJob, bool) {
    let mut job = LayoutJob::default();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;

    let total_chars = text.chars().count();
    if reduce_motion || total_chars <= 1 {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id,
                color,
                ..Default::default()
            },
        );
        return (job, false);
    }

    let h = hash_str(text);
    let chars_per_sec = 32.0_f32;
    let total_dur = (total_chars as f32) / chars_per_sec;
    let dt = stable_frame_dt(ctx);

    let mut entry = ctx
        .data_mut(|d| d.get_temp::<TypewriterEntry>(id))
        .unwrap_or(TypewriterEntry {
            text_hash: h,
            elapsed: 0.0,
        });
    if entry.text_hash != h {
        entry.text_hash = h;
        entry.elapsed = 0.0;
    } else if entry.elapsed < total_dur {
        entry.elapsed = (entry.elapsed + dt).min(total_dur);
    }
    ctx.data_mut(|d| d.insert_temp(id, entry));

    let revealed_chars = ((entry.elapsed * chars_per_sec).floor() as usize + 1).min(total_chars);
    let animating = revealed_chars < total_chars;
    if animating {
        ctx.request_repaint();
    }

    let split_byte = text
        .char_indices()
        .nth(revealed_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(text.len());

    let shown = &text[..split_byte];
    let hidden = &text[split_byte..];

    if !shown.is_empty() {
        job.append(
            shown,
            0.0,
            TextFormat {
                font_id: font_id.clone(),
                color,
                ..Default::default()
            },
        );
    }
    if !hidden.is_empty() {
        job.append(
            hidden,
            0.0,
            TextFormat {
                font_id,
                color: Color32::TRANSPARENT,
                ..Default::default()
            },
        );
    }

    (job, animating)
}

// ============================================================================
// 06. 3D Tilt 纪念名片 & 手账卡轻 2.5D 拍立得倾斜
// ============================================================================

#[derive(Clone, Copy, Default)]
pub struct CardTilt25D {
    /// 水平倾斜归一化 `[-1.0, 1.0]`（鼠标在右 -> `> 0`）
    pub tilt_x: f32,
    /// 垂直倾斜归一化 `[-1.0, 1.0]`（鼠标在下 -> `> 0`）
    pub tilt_y: f32,
    pub animating: bool,
}

impl CardTilt25D {
    #[inline]
    pub fn is_tilted(&self) -> bool {
        self.tilt_x.abs() > 0.008 || self.tilt_y.abs() > 0.008
    }

    /// 内部文字/头像的微视差跟随偏移（控制在 `<= 1.6pt` 确保字体绝对清晰锐利）
    #[inline]
    pub fn content_parallax(&self) -> Vec2 {
        Vec2::new(self.tilt_x * 1.4, self.tilt_y * 1.2)
    }
}

#[derive(Clone, Copy, Default)]
struct TiltEntry {
    tilt: Vec2,
    vel: Vec2,
}

/// 计算名片卡片的平滑 2.5D 倾斜状态；鼠标离开后弹簧复位至水平静止。
pub fn compute_card_25d_tilt(
    ctx: &egui::Context,
    id: Id,
    rect: Rect,
    pointer: Option<Pos2>,
    reduce_motion: bool,
) -> CardTilt25D {
    if reduce_motion || rect.width() <= 10.0 || rect.height() <= 10.0 {
        return CardTilt25D::default();
    }
    let target = if let Some(pt) = pointer.filter(|p| rect.contains(*p)) {
        let nx = ((pt.x - rect.center().x) / (rect.width() * 0.5)).clamp(-1.0, 1.0);
        let ny = ((pt.y - rect.center().y) / (rect.height() * 0.5)).clamp(-1.0, 1.0);
        Vec2::new(nx, ny)
    } else {
        Vec2::ZERO
    };

    let dt = stable_frame_dt(ctx);
    let mut entry = ctx
        .data_mut(|d| d.get_temp::<TiltEntry>(id))
        .unwrap_or_default();
    let animating = step_spring_2d(
        &mut entry.tilt,
        &mut entry.vel,
        target,
        dt,
        SpringPreset::CUSHION_BOUNCE,
        0.012,
        reduce_motion,
    );
    ctx.data_mut(|d| d.insert_temp(id, entry));
    if animating {
        ctx.request_repaint();
    }
    CardTilt25D {
        tilt_x: entry.tilt.x,
        tilt_y: entry.tilt.y,
        animating,
    }
}

/// 绘制带四角透视微畸变、反向悬浮落影与镜面光泽追随的 2.5D 拍立得纪念卡底座。
#[allow(clippy::too_many_arguments)]
pub fn paint_25d_tilted_card_bg(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    border: Stroke,
    accent: Color32,
    is_dark: bool,
    tilt: CardTilt25D,
) {
    if !tilt.is_tilted() {
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(rect, radius, border, StrokeKind::Inside);
        return;
    }

    // 反向动态落影（压下一侧阴影收敛，抬起一侧阴影舒展）
    let sh_offset = Vec2::new(-tilt.tilt_x * 2.8, 2.2 - tilt.tilt_y * 2.2);
    let sh_alpha = ((tilt.tilt_x.hypot(tilt.tilt_y)).min(1.0) * if is_dark { 46.0 } else { 22.0 }) as u8;
    if sh_alpha > 2 {
        painter.rect_filled(
            rect.translate(sh_offset).expand(0.6),
            radius + 0.6,
            Color32::from_black_alpha(sh_alpha),
        );
    }

    // 四角 2.5D 透视微偏（近大远小，控制在 2.2pt 内保持精致不夸张）
    let sx = tilt.tilt_x * 2.1;
    let sy = tilt.tilt_y * 1.8;
    let inner = rect.shrink(radius * 0.35);
    let tl = Pos2::new(inner.min.x + sy * 0.6 - sx * 0.4, inner.min.y + sx * 0.5 - sy * 0.4);
    let tr = Pos2::new(inner.max.x - sy * 0.6 - sx * 0.4, inner.min.y - sx * 0.5 - sy * 0.4);
    let br = Pos2::new(inner.max.x + sy * 0.6 + sx * 0.4, inner.max.y - sx * 0.5 + sy * 0.4);
    let bl = Pos2::new(inner.min.x - sy * 0.6 + sx * 0.4, inner.max.y + sx * 0.5 + sy * 0.4);

    // 基础圆角底板（随倾斜整体轻浮）+ 透视高光层
    let lifted = rect.translate(Vec2::new(tilt.tilt_x * 0.8, tilt.tilt_y * 0.8 - 1.0));
    painter.rect_filled(lifted, radius, fill);

    let sheen_peak = if is_dark { 22u8 } else { 36u8 };
    let glaze = Color32::from_rgba_unmultiplied(
        if is_dark { accent.r() } else { 255 },
        if is_dark { accent.g() } else { 252 },
        if is_dark { accent.b() } else { 246 },
        sheen_peak,
    );
    let c_tl = if tilt.tilt_x + tilt.tilt_y < 0.0 { glaze } else { Color32::TRANSPARENT };
    let c_tr = if tilt.tilt_x - tilt.tilt_y > 0.0 { glaze } else { Color32::TRANSPARENT };
    let c_br = if tilt.tilt_x + tilt.tilt_y > 0.0 { glaze } else { Color32::TRANSPARENT };
    let c_bl = if -tilt.tilt_x + tilt.tilt_y > 0.0 { glaze } else { Color32::TRANSPARENT };

    let cp = painter.with_clip_rect(lifted.shrink(1.0));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(tl, c_tl);
    mesh.colored_vertex(tr, c_tr);
    mesh.colored_vertex(br, c_br);
    mesh.colored_vertex(bl, c_bl);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    cp.add(Shape::mesh(mesh));

    let rim_col = Color32::from_rgba_unmultiplied(
        accent.r(),
        accent.g(),
        accent.b(),
        if is_dark { 120 } else { 96 },
    );
    painter.rect_stroke(
        lifted,
        radius,
        Stroke::new((border.width * 1.15).max(1.0), rim_col),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_boundary_and_monotonicity() {
        for f in [
            ease_out_cubic,
            ease_out_quint,
            ease_in_cubic,
            ease_in_out_cubic,
            smoothstep,
        ] {
            assert!((f(0.0) - 0.0).abs() < 1e-6);
            assert!((f(1.0) - 1.0).abs() < 1e-6);
            let mut prev = 0.0;
            for step in 1..=20 {
                let t = step as f32 / 20.0;
                let v = f(t);
                assert!(v >= prev - 1e-6 && v <= 1.0 + 1e-6);
                prev = v;
            }
        }
        // ease_out_quint rises faster initially than ease_in_cubic
        assert!(ease_out_quint(0.25) > ease_in_cubic(0.25));
    }

    #[test]
    fn spring_1d_overshoots_gently_then_settles_to_zero_cpu() {
        let mut x = 0.0_f32;
        let mut v = 0.0_f32;
        let mut max_x = 0.0_f32;
        let mut settled_step = None;
        for step in 0..120 {
            let anim = step_spring_1d(
                &mut x,
                &mut v,
                100.0,
                1.0 / 60.0,
                SpringPreset::ISLAND_MORPH,
                0.05,
                false,
            );
            max_x = max_x.max(x);
            if !anim {
                settled_step = Some(step);
                break;
            }
        }
        assert!(
            max_x > 100.2 && max_x < 108.0,
            "Island spring should have subtle tactile overshoot: max_x={max_x}"
        );
        assert!(settled_step.is_some(), "Spring must settle cleanly to stop repaints");
        assert_eq!(x, 100.0);
        assert_eq!(v, 0.0);

        // Critical damping (SNAPPY_EXIT) must NOT overshoot target
        let mut cx = 1.0_f32;
        let mut cv = 0.0_f32;
        for _ in 0..90 {
            let _ = step_spring_1d(
                &mut cx,
                &mut cv,
                0.0,
                1.0 / 60.0,
                SpringPreset::SNAPPY_EXIT,
                0.002,
                false,
            );
            assert!(cx >= -1e-4, "Critically damped exit must not overshoot below 0: {cx}");
        }
        assert_eq!(cx, 0.0);
    }

    #[test]
    fn rounded_rect_perimeter_is_continuous_and_closed() {
        let r = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(200.0, 40.0));
        let p0 = rounded_rect_perimeter_point(r, 18.0, 0.0);
        let p1 = rounded_rect_perimeter_point(r, 18.0, 1.0);
        assert!((p0 - p1).length() < 1e-3);
        let mut prev = p0;
        for i in 1..=100 {
            let cur = rounded_rect_perimeter_point(r, 18.0, i as f32 / 100.0);
            assert!(
                r.expand(0.5).contains(cur),
                "Perimeter point must stay on rect boundary: {cur:?}"
            );
            assert!(
                (cur - prev).length() < 12.0,
                "Perimeter parameterization must be continuous: prev={prev:?}, cur={cur:?}"
            );
            prev = cur;
        }
    }

    #[test]
    fn typewriter_preserves_full_galley_text_while_revealing() {
        let ctx = egui::Context::default();
        let id = Id::new("tw_unit");
        let msg = "主人辛苦啦，进宝陪你下班～";
        let mut saw_animating = false;
        let mut settled = false;
        for _ in 0..60 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let (job, anim) = typewriter_companion_job(
                    ctx,
                    id,
                    msg,
                    crate::ui::theme::tfont(
                        crate::ui::theme::Surface::Bubble,
                        crate::ui::theme::TypeRole::Body,
                        1.0,
                    ),
                    Color32::WHITE,
                    false,
                );
                assert_eq!(
                    job.text.as_str(),
                    msg,
                    "Typewriter job text must always equal full message to prevent bubble jitter"
                );
                if anim {
                    saw_animating = true;
                } else if saw_animating {
                    settled = true;
                }
            });
            if settled {
                break;
            }
        }
        assert!(saw_animating && settled);
    }
}
