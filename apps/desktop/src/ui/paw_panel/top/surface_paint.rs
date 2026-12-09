//! 顶部灵动胶囊表面材质（经典/液态玻璃/流体云/刘海）、到达横幅与模块化组件绘制。

use super::ai_widgets::{
    capsule_ai_quota_rings, capsule_ai_quota_rings_width, paint_ai_quota_session_overlay,
    paint_ai_session_capsule_strip, resolve_ai_session_capsule_layout, AiProviderOrbKind,
    AiSessionCapsuleLayout, CapsuleAiQuotaRing, AI_QUOTA_RING_GAP, AI_QUOTA_RING_SLOT_W,
};
use super::layout::{
    compact_notice_radius, is_compact_single_line_live_notice, notice_strip_width,
};
use super::mini_widgets::{
    active_plugin_capsule, format_capsule_clock, measure_capsule_clock_parts, paint_capsule_clock,
    paint_tiny_battery_glyph, paint_tiny_lightning, paint_widget_alert_dot,
    pick_capsule_wireless_devices, plugin_capsule_colors, resolve_capsule_stock,
    system_battery_color, wireless_shows_pct, CapsuleClockLayout, CapsuleStockPill,
};
use super::notices_hud::{
    paint_compact_system_hud, paint_inline_quick_notice, paint_notice_strip,
};
use super::super::bag_events::CompactHudVisual;
use super::super::*;
use super::{CapsuleExtras, TopCapsuleZones, CAPSULE_EDGE_INSET};
use crate::assist::ai_quota::AiProvider;
use crate::assist::bluetooth::BtDevice;
use crate::config::CapsuleWidget;
use crate::ui::island_paint;
use crate::ui::theme::{ensure_contrast_over, linear_premul, linear_scale_alpha, tfont_w};
use std::f32::consts::{FRAC_PI_2, TAU};

/// 拖动顶部/任务栏胶囊靠近屏幕水平中轴时的无文字磁吸反馈动效：
/// - 接近态（|dx| <= 24pt）：柔和淡白轮廓描边 + 胶囊外侧中轴引导线；
/// - 吸附态（|dx| <= 8pt）：平滑转为松绿/青绿描边，沿轮廓双向高光扫掠 + 缓慢呼吸；
/// - 减弱动态效果模式自动退化为静态绿色居中指示。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_center_snap_feedback(
    painter: &egui::Painter,
    rect: Rect,
    snap: crate::shell::paw_physics::CenterSnapFeedback,
    skin: &DesktopSkinPalette,
    alpha: f32,
    reduce_motion: bool,
    opens_upward: bool,
    s: f32,
) -> bool {
    if !snap.active || alpha <= 0.02 {
        return false;
    }
    let rad = rect.height().min(rect.width()) * 0.5;
    let axis_x = rect.center().x + snap.axis_offset_x_pt * s;
    let axis_dir = if opens_upward { -1.0 } else { 1.0 };
    let axis_start_y = if opens_upward {
        rect.top() - 3.0 * s
    } else {
        rect.bottom() + 3.0 * s
    };
    let axis_end_y = axis_start_y + axis_dir * 9.5 * s;

    if !snap.snapped {
        let vis = (0.24 + 0.56 * snap.proximity) * alpha;
        let rim = if skin.is_dark {
            Color32::from_rgb(245, 248, 252)
        } else {
            Color32::from_rgb(255, 255, 255)
        };
        painter.rect_stroke(
            rect,
            rad,
            Stroke::new((1.4 * s).max(1.1), linear_scale_alpha(rim, vis)),
            StrokeKind::Outside,
        );
        painter.line_segment(
            [Pos2::new(axis_x, axis_start_y), Pos2::new(axis_x, axis_end_y)],
            Stroke::new((1.35 * s).max(1.0), linear_scale_alpha(rim, vis * 0.92)),
        );
        painter.circle_filled(
            Pos2::new(axis_x, axis_start_y),
            1.6 * s,
            linear_scale_alpha(rim, vis),
        );
        return false;
    }

    let green = if skin.is_dark {
        Color32::from_rgb(52, 211, 153)
    } else {
        Color32::from_rgb(22, 163, 74)
    };
    let breath = if reduce_motion {
        0.88
    } else {
        0.74 + 0.22 * (0.5 + 0.5 * (snap.snapped_elapsed * 2.6).cos())
    };
    let stroke_alpha = breath * alpha;
    painter.rect_stroke(
        rect,
        rad,
        Stroke::new((1.8 * s).max(1.3), linear_scale_alpha(green, stroke_alpha)),
        StrokeKind::Outside,
    );
    painter.line_segment(
        [Pos2::new(axis_x, axis_start_y), Pos2::new(axis_x, axis_end_y)],
        Stroke::new((1.6 * s).max(1.2), linear_scale_alpha(green, stroke_alpha)),
    );
    painter.circle_filled(
        Pos2::new(axis_x, axis_start_y),
        2.0 * s,
        linear_scale_alpha(green, stroke_alpha),
    );

    // 吸附瞬间双向高光扫掠（从胶囊中心向左右两端滑出，0.42 秒内完成）
    if !reduce_motion && snap.snapped_elapsed < 0.42 {
        let p = (snap.snapped_elapsed / 0.42).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - p).powi(3);
        let fade = (1.0 - p) * alpha;
        let half_w = (rect.width() * 0.5 - rad * 0.45).max(4.0 * s);
        let seg_len = (rect.width() * 0.16).clamp(10.0 * s, 26.0 * s);
        let cx = rect.center().x;
        let sweep_col = linear_scale_alpha(Color32::from_rgb(167, 243, 208), fade * 0.92);
        for sign in [-1.0_f32, 1.0_f32] {
            let head = cx + sign * (half_w * ease);
            let tail = cx + sign * (half_w * ease - seg_len).max(0.0);
            for y in [rect.top(), rect.bottom()] {
                painter.line_segment(
                    [Pos2::new(tail, y), Pos2::new(head, y)],
                    Stroke::new((2.0 * s).max(1.4), sweep_col),
                );
            }
        }
    }

    !reduce_motion
}

/// 顶边停靠收起态的三态分层灵动胶囊：
/// 1. 到达态（0~7s 原地变形横幅）：`[语义图标] [双层标题 + 跑马灯详情] [稍后] [一键主操作胶囊] [×]`
/// 2. 单条快捷提醒展开态（点击图标原地变形）：`[语义图标] [单行标题] [稍后] [一键主操作胶囊]`
/// 3. 待处理态：消息图标直达对应窗口；多条提醒打开待处理列表。
/// 4. 播放时以歌曲封面起头，待处理提醒另外占位，歌词与声波共享右侧。
#[allow(clippy::too_many_arguments, dead_code)]
pub(super) fn paint_top_island_capsule(
    painter: &egui::Painter,
    rect: Rect,
    style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    hover_t: f32,
    alpha: f32,
    draw_surface: bool,
    morph_t: f32,
    slim_t: f32,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    live_notice: Option<&PawBagPendingItem>,
    inline_notice: Option<(&PawBagPendingItem, bool)>,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    life_time: f32,
    pure_capsule_mode: bool,
    s: f32,
) -> TopCapsuleZones {
    paint_top_island_capsule_with_surface(
        painter,
        painter,
        rect,
        style,
        skin,
        hover_t,
        alpha,
        draw_surface,
        morph_t,
        slim_t,
        None,
        now,
        settings,
        pomo,
        media,
        cover_tex,
        lyrics,
        bag,
        extras,
        live_notice,
        inline_notice,
        live_elapsed,
        interact_pos,
        life_time,
        pure_capsule_mode,
        None,
        0,
        s,
    )
}

/// Step 2：前景窗口最大化/顶部遮挡时的自动避让超窄顶线（不挡标签栏/标题栏，有待处理提醒仅在横条内缀单颗红点，悬停瞬间唤回）。
#[allow(clippy::too_many_arguments)]
fn paint_slim_avoid_hairline(
    painter: &egui::Painter,
    surface_painter: &egui::Painter,
    rect: Rect,
    rad: f32,
    notch: Option<(f32, f32)>,
    skin: &DesktopSkinPalette,
    settings: &Settings,
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    bag: &PawBagSummary,
    slim_t: f32,
    alpha: f32,
    life_time: f32,
    s: f32,
) {
    let slim_vis = ((slim_t - 0.45) / 0.55).clamp(0.0, 1.0) * alpha;
    let has_pending = !bag.items.is_empty();
    if settings.paw_avoid_full_hide && slim_t > 0.85 && !has_pending {
        return;
    }
    if notch.is_some() {
        // 刘海避让细条：零外翻凹肩、贴顶齐平、底部圆角
        let ppp = surface_painter.ctx().pixels_per_point().max(0.5);
        let fill = linear_scale_alpha(skin.slim_bar_bg, slim_vis);
        let mesh = crate::ui::notch_shape::notch_fill_mesh(rect, 0.0, 0.5, rad, fill, fill, ppp);
        if !mesh.vertices.is_empty() {
            surface_painter.add(egui::Shape::mesh(mesh));
        }
        if skin.slim_bar_border.a() > 0 {
            let pts = crate::ui::notch_shape::notch_outline(rect, 0.0, 0.5, rad);
            if pts.len() >= 2 {
                surface_painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(
                        (1.0 * s).max(1.0),
                        linear_scale_alpha(skin.slim_bar_border, slim_vis),
                    ),
                ));
            }
        }
    } else {
        painter.rect_filled(rect, rad, linear_scale_alpha(skin.slim_bar_bg, slim_vis));
        painter.rect_stroke(
            rect,
            rad,
            Stroke::new(
                (1.0 * s).max(1.0),
                linear_scale_alpha(skin.slim_bar_border, slim_vis),
            ),
            StrokeKind::Inside,
        );
    }
    let cy = rect.center().y;
    let is_music = media.is_some_and(|m| {
        m.playing && settings.paw_music_bar_mode != PawMusicBarMode::Hidden
    });
    let is_focus = !matches!(pomo, Pomodoro::Idle);
    let bar_col = if is_focus {
        if pomo.is_break() {
            skin.sage
        } else {
            skin.caramel
        }
    } else if is_music {
        skin.caramel
    } else {
        skin.text_muted
    };
    let core_w = (rect.width() * 0.42).clamp(24.0 * s, 54.0 * s);
    let core_center = if has_pending {
        Pos2::new(rect.center().x - 3.0 * s, cy)
    } else {
        rect.center()
    };
    let core_r = Rect::from_center_size(core_center, Vec2::new(core_w, (2.8 * s).max(2.2)));
    let music_prog = is_music
        .then(|| media.and_then(|m| m.progress_fraction()))
        .flatten();
    if let Some(prog) = music_prog {
        // 播放音乐时细指示条化为极简音乐进度线（底轨 + 高亮进度）
        painter.rect_filled(
            core_r,
            core_r.height() * 0.5,
            linear_scale_alpha(bar_col, 0.24 * slim_vis),
        );
        let fill_w = (core_r.width() * prog.clamp(0.04, 1.0)).max(core_r.height());
        let fill_r = Rect::from_min_size(core_r.min, Vec2::new(fill_w, core_r.height()));
        painter.rect_filled(
            fill_r,
            core_r.height() * 0.5,
            linear_scale_alpha(bar_col, 0.88 * slim_vis),
        );
    } else {
        painter.rect_filled(
            core_r,
            core_r.height() * 0.5,
            linear_scale_alpha(bar_col, 0.72 * slim_vis),
        );
    }
    if has_pending {
        let dot_r = (2.6 * s).max(2.2);
        let dot_x = (core_r.right() + 6.0 * s).min(rect.right() - dot_r - 4.0 * s);
        painter.circle_filled(
            Pos2::new(dot_x, cy),
            dot_r,
            linear_scale_alpha(Color32::from_rgb(255, 59, 48), slim_vis),
        );
    } else if is_music || is_focus {
        let pulse = if settings.paw_reduce_motion {
            0.85
        } else {
            0.65 + 0.35 * (life_time * 3.4).sin().abs()
        };
        painter.circle_filled(
            Pos2::new(rect.min.x + 11.0 * s, cy),
            (2.3 * s).max(1.8),
            linear_scale_alpha(bar_col, pulse * slim_vis),
        );
    }
}

/// 胶囊/刘海外壳材质（流体云 / 液态玻璃 / 经典壳体）与到达态扫光边框。
#[allow(clippy::too_many_arguments)]
fn paint_capsule_shell_surface(
    painter: &egui::Painter,
    surface_painter: &egui::Painter,
    rect: Rect,
    rad: f32,
    notch: Option<(f32, f32)>,
    skin: &DesktopSkinPalette,
    settings: &Settings,
    media: Option<&MediaSnapshot>,
    live_notice: Option<&PawBagPendingItem>,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    hover_t: f32,
    alpha: f32,
    draw_surface: bool,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    if draw_surface {
        if let Some((flare, flare_h)) = notch {
            let notch_rad =
                crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS.min(rect.height() * 0.5);
            let ctx = surface_painter.ctx();
            if skin.is_fluid_cloud {
                if skin.uses_backdrop_blur && alpha > 0.15 {
                    crate::ui::theme::record_notch_glass_blur_pieces(
                        ctx, rect, flare, flare_h, notch_rad,
                    );
                }
                let live_blur =
                    skin.uses_backdrop_blur && crate::ui::theme::has_live_glass_blur(ctx);
                let now_time = ctx.input(|i| i.time);
                let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
                let local_cursor = interact_pos
                    .filter(|p| rect.contains(*p))
                    .map(|p| (p.x - rect.min.x, p.y - rect.min.y));
                let tint_rgb = super::super::resolve_fluid_cloud_tint(ctx, media, false);
                if !skin.is_borderless_black && skin.shadow_rgba.a() > 0 {
                    let strength = (skin.shadow_rgba.a() as f32 / 52.0).clamp(0.35, 1.0) * alpha;
                    surface_painter.extend(crate::ui::notch_shape::notch_shadow_shapes(
                        rect,
                        flare,
                        flare_h,
                        notch_rad,
                        strength,
                        ctx.pixels_per_point(),
                    ));
                }
                let (mesh_shape, fc_anim) =
                    crate::ui::island_paint::with_active_fluid_cloud(ctx, |fc| {
                        fc.set_tint(tint_rgb);
                        fc.set_cursor(local_cursor);
                        fc.set_seek(None, 0.0);
                        fc.advance(now_time, dt);
                        let anim = fc.animating();
                        let shape = fc.build_shaded_notch_mesh_ex(
                            rect,
                            flare,
                            flare_h,
                            notch_rad,
                            0.0,
                            alpha,
                            ctx.pixels_per_point(),
                            live_blur,
                        );
                        (shape, anim)
                    });
                surface_painter.add(mesh_shape);
                if !settings.paw_reduce_motion {
                    zones.marquee_animating |= fc_anim;
                }
            } else if skin.is_liquid_glass {
                let pressed_here = interact_pos.is_some_and(|p| rect.contains(p))
                    && ctx.input(|i| i.pointer.primary_down());
                let notice_shine = live_notice.is_some() && live_elapsed < 0.06;
                let (light, lg_anim) = crate::ui::theme::step_liquid_glass_dynamics(
                    ctx,
                    "top_capsule",
                    rect,
                    interact_pos,
                    pressed_here,
                    notice_shine,
                    settings.paw_reduce_motion,
                );
                let jelly_delta = if settings.paw_reduce_motion {
                    0.0
                } else {
                    (0.55 * hover_t - 0.65 * light.press) * s
                };
                // 保持顶边严格贴顶，仅横向与向下轻微弹性微动
                let draw_rect = Rect::from_min_max(
                    Pos2::new(rect.min.x - jelly_delta, rect.min.y),
                    Pos2::new(rect.max.x + jelly_delta, rect.max.y + jelly_delta),
                );
                let draw_rad = (notch_rad + jelly_delta).max(2.0);
                crate::ui::theme::paint_top_notch_shell_with_light(
                    surface_painter,
                    draw_rect,
                    flare,
                    flare_h,
                    draw_rad,
                    skin,
                    alpha,
                    s,
                    light,
                );
                if !settings.paw_reduce_motion {
                    zones.marquee_animating |= lg_anim;
                }
            } else {
                crate::ui::theme::paint_top_notch_shell(
                    surface_painter,
                    rect,
                    flare,
                    flare_h,
                    notch_rad,
                    skin,
                    alpha,
                    s,
                );
            }
        } else if skin.is_fluid_cloud {
            let ctx = painter.ctx();
            if skin.uses_backdrop_blur && alpha > 0.15 {
                crate::ui::theme::record_glass_blur_piece(ctx, rect, rad);
            }
            let live_blur =
                skin.uses_backdrop_blur && crate::ui::theme::has_live_glass_blur(ctx);
            let now_time = ctx.input(|i| i.time);
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let local_cursor = interact_pos
                .filter(|p| rect.contains(*p))
                .map(|p| (p.x - rect.min.x, p.y - rect.min.y));
            let tint_rgb = super::super::resolve_fluid_cloud_tint(ctx, media, false);
            if skin.shadow_rgba.a() > 0 {
                let sh = linear_scale_alpha(skin.shadow_rgba, alpha);
                painter.rect_filled(rect.translate(Vec2::new(0.0, 1.4 * s)), rad, sh);
            }
            let (mesh_shape, fc_anim) =
                crate::ui::island_paint::with_active_fluid_cloud(ctx, |fc| {
                    fc.set_tint(tint_rgb);
                    fc.set_cursor(local_cursor);
                    fc.set_seek(None, 0.0);
                    fc.set_opacity_override(
                        (skin.custom_opacity || !skin.uses_backdrop_blur)
                            .then(|| f32::from(skin.surface_glass.a()) / 255.0),
                    );
                    fc.advance(now_time, dt);
                    let anim = fc.animating();
                    let shape = fc.build_shaded_shell_mesh_ex(
                        rect,
                        rad,
                        0.0,
                        alpha,
                        ctx.pixels_per_point(),
                        live_blur,
                    );
                    (shape, anim)
                });
            painter.add(mesh_shape);
            if !settings.paw_reduce_motion {
                zones.marquee_animating |= fc_anim;
            }
        } else if skin.is_liquid_glass {
            let ctx = painter.ctx();
            let pressed_here = interact_pos.is_some_and(|p| rect.contains(p))
                && ctx.input(|i| i.pointer.primary_down());
            let notice_shine = live_notice.is_some() && live_elapsed < 0.06;
            let (light, lg_anim) = crate::ui::theme::step_liquid_glass_dynamics(
                ctx,
                "top_capsule",
                rect,
                interact_pos,
                pressed_here,
                notice_shine,
                settings.paw_reduce_motion,
            );
            // iOS 26 液态触感微形变：悬停轻微光学膨起 + 按下弹性微收
            let jelly_delta = if settings.paw_reduce_motion {
                0.0
            } else {
                (0.55 * hover_t - 0.65 * light.press) * s
            };
            let draw_rect = rect.expand(jelly_delta);
            let draw_rad = (rad + jelly_delta).max(2.0);
            crate::ui::theme::paint_top_island_shell_with_light(
                painter, draw_rect, draw_rad, skin, s, alpha, light,
            );
            if !settings.paw_reduce_motion {
                zones.marquee_animating |= lg_anim;
            }
        } else {
            crate::ui::theme::paint_top_island_shell(painter, rect, rad, skin, s, alpha);
        }
    }
    if let Some(n) = live_notice {
        if !settings.paw_reduce_motion && live_elapsed < 1.15 {
            let acc = skin.reminder_accent(n.icon);
            if let Some((flare, flare_h)) = notch {
                let notch_rad =
                    crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS.min(rect.height() * 0.5);
                let pts = crate::ui::notch_shape::notch_outline(rect, flare, flare_h, notch_rad);
                if pts.len() >= 2 {
                    let p = (live_elapsed / 1.15).clamp(0.0, 1.0);
                    let env = (1.0 - (p - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                    surface_painter.add(egui::Shape::line(
                        pts,
                        Stroke::new(1.65 * s, linear_scale_alpha(acc, alpha * env)),
                    ));
                }
            } else {
                paint_border_beam(
                    painter,
                    rect,
                    rad,
                    live_elapsed / 1.15,
                    linear_scale_alpha(acc, alpha),
                    1.65 * s,
                );
            }
            zones.marquee_animating = true;
        }
    }
}

/// 分支 A：新消息 / 新提醒到达态 —— 原地变形接管整行（返回 `true` 表示已处理完毕）。
#[allow(clippy::too_many_arguments)]
fn paint_live_arrival_banner(
    painter: &egui::Painter,
    rect: Rect,
    cy: f32,
    skin: &DesktopSkinPalette,
    settings: &Settings,
    notice: &PawBagPendingItem,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    morph_t: f32,
    alpha: f32,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) -> bool {
    if let Some(hud) = CompactHudVisual::from_notice(notice) {
        if morph_t > 0.65 && rect.width() >= 112.0 * s && detail_alpha > 0.05 {
            paint_compact_system_hud(painter, rect, &hud, skin, detail_alpha, s);
        }
        return true;
    }
    if is_compact_single_line_live_notice(notice) {
        let can_snooze = notice.reminder_id.is_some() || notice.can_snooze_bubble;
        paint_inline_quick_notice(
            painter,
            rect,
            skin,
            notice,
            can_snooze,
            true,
            interact_pos,
            morph_t,
            alpha,
            s,
            zones,
        );
        return true;
    }
    if morph_t <= 0.65 || rect.width() < 215.0 * s || detail_alpha <= 0.05 {
        return false;
    }

    let accent = skin.reminder_accent(notice.icon);
    let badge_c = Pos2::new(rect.left() + (CAPSULE_EDGE_INSET + 11.2) * s, cy);
    paint_semantic_event_badge(
        painter,
        badge_c,
        compact_notice_radius(notice.icon, 11.2 * s, s),
        notice.icon,
        detail_alpha,
        true,
    );
    if notice.is_messenger() {
        zones.event_icon = Some(Rect::from_center_size(badge_c, Vec2::splat(24.0 * s)));
    }

    let mut right_edge = rect.max.x - 7.5 * s;
    // 右侧关闭按钮 `×`
    let close_sz = 18.0 * s;
    let close_r = Rect::from_center_size(
        Pos2::new(right_edge - close_sz * 0.5, cy),
        Vec2::splat(close_sz),
    );
    let close_hov = interact_pos.is_some_and(|p| close_r.expand(2.0).contains(p));
    if close_hov {
        let fill = if skin.is_dark {
            skin.hover_fill
        } else {
            skin.coral_soft
        };
        painter.circle_filled(
            close_r.center(),
            8.5 * s,
            linear_scale_alpha(fill, detail_alpha),
        );
    }
    let x_col = linear_scale_alpha(
        if close_hov {
            skin.workbench_accent(skin.coral)
        } else {
            skin.text_secondary
        },
        detail_alpha,
    );
    let d = 2.8 * s;
    let x_st = Stroke::new(1.35 * s, x_col);
    painter.line_segment(
        [
            close_r.center() - Vec2::splat(d),
            close_r.center() + Vec2::splat(d),
        ],
        x_st,
    );
    painter.line_segment(
        [
            Pos2::new(close_r.center().x - d, close_r.center().y + d),
            Pos2::new(close_r.center().x + d, close_r.center().y - d),
        ],
        x_st,
    );
    zones.live_dismiss = Some(close_r);
    right_edge = close_r.min.x - 4.0 * s;

    // 主操作胶囊按钮（如 `查看` / `喝一杯` / `起身了` / `去养宠` / `复制`）
    if !notice.action_label.is_empty() && notice.action != PawBagAction::DismissOnly {
        let (button_fill, on_btn) = skin.primary_action_colors(accent);
        let btn_g = painter.layout_no_wrap(
            notice.action_label.clone(),
            tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
            linear_scale_alpha(on_btn, detail_alpha),
        );
        let btn_w = (btn_g.size().x + 15.0 * s).max(40.0 * s);
        let btn_h = 22.5 * s;
        if right_edge - btn_w >= rect.min.x + 108.0 * s {
            let btn_r = Rect::from_min_size(
                Pos2::new(right_edge - btn_w, cy - btn_h * 0.5),
                Vec2::new(btn_w, btn_h),
            );
            let btn_hov = interact_pos.is_some_and(|p| btn_r.expand(1.5).contains(p));
            let fill = if btn_hov {
                Color32::from_rgb(
                    button_fill.r().saturating_add(14),
                    button_fill.g().saturating_add(14),
                    button_fill.b().saturating_add(14),
                )
            } else {
                button_fill
            };
            painter.rect_filled(btn_r, btn_h * 0.5, linear_scale_alpha(fill, detail_alpha));
            paint_crisp_galley(
                painter,
                btn_r.center() - btn_g.mesh_bounds.center().to_vec2(),
                btn_g,
                linear_scale_alpha(on_btn, detail_alpha),
            );
            zones.live_action = Some((btn_r, notice.clone()));
            right_edge = btn_r.min.x - 4.0 * s;
        }
    }

    // 可选「稍后」轻量次级胶囊
    if notice.reminder_id.is_some() || notice.can_snooze_bubble {
        let snz_g = painter.layout_no_wrap(
            "稍后".to_string(),
            tfont(Surface::Banner, TypeRole::Caption, s),
            linear_scale_alpha(skin.text_secondary, detail_alpha),
        );
        let snz_w = snz_g.size().x + 11.0 * s;
        let snz_h = 21.5 * s;
        if right_edge - snz_w >= rect.min.x + 118.0 * s {
            let snz_r = Rect::from_min_size(
                Pos2::new(right_edge - snz_w, cy - snz_h * 0.5),
                Vec2::new(snz_w, snz_h),
            );
            let snz_hov = interact_pos.is_some_and(|p| snz_r.expand(1.5).contains(p));
            let hov_fill = if skin.is_dark {
                skin.surface_elevated
            } else {
                linear_premul(accent, 0.14)
            };
            painter.rect_filled(
                snz_r,
                snz_h * 0.5,
                linear_scale_alpha(
                    if snz_hov {
                        hov_fill
                    } else {
                        skin.segmented_well
                    },
                    detail_alpha,
                ),
            );
            paint_crisp_galley(
                painter,
                snz_r.center() - snz_g.mesh_bounds.center().to_vec2(),
                snz_g,
                linear_scale_alpha(
                    if snz_hov {
                        ensure_contrast_over(accent, skin.surface, 3.2)
                    } else {
                        skin.text_secondary
                    },
                    detail_alpha,
                ),
            );
            zones.live_snooze = Some((snz_r, notice.clone()));
            right_edge = snz_r.min.x - 5.0 * s;
        }
    }

    // 中部标题 + 副文（长摘要支持首屏停顿后的单向平滑跑马灯动效）
    let text_left = rect.min.x + 36.5 * s;
    let avail_w = (right_edge - text_left).max(24.0);
    let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
    let sub_col = linear_scale_alpha(skin.text_secondary, detail_alpha);
    let (title, detail) = if matches!(notice.action, PawBagAction::CopyOtp(_)) {
        ("收到新登录验证码", Some("点击一键复制 · 自动防窥保护"))
    } else {
        let has_detail = !notice.summary.trim().is_empty() && notice.summary != notice.title;
        (
            notice.title.as_str(),
            has_detail.then_some(notice.summary.as_str()),
        )
    };

    if let Some(detail) = detail {
        let title_clip = Rect::from_min_size(
            Pos2::new(text_left, cy - 15.5 * s),
            Vec2::new(avail_w, 15.5 * s),
        );
        let tg = painter.layout_no_wrap(
            title.to_owned(),
            tfont(Surface::Banner, TypeRole::Headline, s),
            title_col,
        );
        let clipped_p = painter.with_clip_rect(title_clip);
        paint_crisp_galley(
            &clipped_p,
            Pos2::new(text_left, title_clip.center().y - tg.size().y * 0.5),
            tg,
            title_col,
        );

        let sub_clip = Rect::from_min_size(Pos2::new(text_left, cy), Vec2::new(avail_w, 15.5 * s));
        let sg = painter.layout_no_wrap(
            detail.to_owned(),
            tfont(Surface::Banner, TypeRole::Body, s),
            sub_col,
        );
        let overflow = (sg.size().x - avail_w).max(0.0);
        let offset_x = if overflow > 1.5 && !settings.paw_reduce_motion {
            zones.marquee_animating = live_elapsed < 6.2;
            ((live_elapsed - 1.1).max(0.0) * 26.0 * s).min(overflow)
        } else {
            0.0
        };
        let clipped_s = painter.with_clip_rect(sub_clip);
        paint_crisp_galley(
            &clipped_s,
            Pos2::new(
                text_left - offset_x,
                sub_clip.center().y - sg.size().y * 0.5,
            ),
            sg,
            sub_col,
        );
        if overflow > 1.5 {
            paint_horizontal_edge_fade(
                &clipped_s,
                sub_clip,
                8.5 * s,
                linear_scale_alpha(skin.surface_glass, detail_alpha),
                offset_x > 1.0,
                offset_x < overflow - 1.0,
            );
        }
    } else {
        let single_clip = Rect::from_min_size(
            Pos2::new(text_left, cy - 9.0 * s),
            Vec2::new(avail_w, 18.0 * s),
        );
        let tg = painter.layout_no_wrap(
            title.to_owned(),
            tfont(Surface::Banner, TypeRole::Headline, s),
            title_col,
        );
        let clipped_p = painter.with_clip_rect(single_clip);
        paint_crisp_galley(
            &clipped_p,
            Pos2::new(text_left, cy - tg.size().y * 0.5),
            tg,
            title_col,
        );
    }
    true
}

/// 左侧常驻猫爪百宝袋球（或单条事件语义图标）+ 磁吸微动，返回球体右边界 X。
#[allow(clippy::too_many_arguments)]
fn paint_leading_paw_orb(
    painter: &egui::Painter,
    rect: Rect,
    leading_left: f32,
    cy: f32,
    style: &PawCushionStyle,
    bag: &PawBagSummary,
    single_leading_event: bool,
    interact_pos: Option<Pos2>,
    hover_t: f32,
    morph_t: f32,
    alpha: f32,
    reduce_motion: bool,
    s: f32,
    zones: &mut TopCapsuleZones,
) -> f32 {
    let orb_sz = (24.5 * s).min(rect.height() - 5.0 * s).max(20.0 * s);
    let docked_orb_x = leading_left + orb_sz * 0.5;
    let orb_slide = ((morph_t - 0.22) / 0.78).clamp(0.0, 1.0);
    let orb_x = rect.center().x + (docked_orb_x - rect.center().x) * orb_slide;
    let orb_base_c = Pos2::new(orb_x, cy);
    let (orb_mag, orb_mag_anim) = magnetic_pull_offset(
        painter.ctx(),
        Id::new("peeko_mag_capsule_orb"),
        orb_base_c,
        interact_pos,
        orb_sz * 1.15,
        1.8 * s,
        reduce_motion,
    );
    zones.marquee_animating |= orb_mag_anim;
    let orb_c = orb_base_c + orb_mag;

    if single_leading_event {
        paint_semantic_event_badge(
            painter,
            orb_c,
            compact_notice_radius(bag.icon, orb_sz * 0.48, s),
            bag.icon,
            alpha,
            bag.entry_shows_dot(),
        );
        zones.event_icon = Some(Rect::from_center_size(orb_c, Vec2::splat(orb_sz)));
    } else {
        paint_treasure_bag_cushion(
            painter,
            orb_c,
            orb_sz,
            style,
            hover_t,
            false,
            alpha,
            PawBagIcon::Paw,
            false,
        );
        zones.paw_orb = Some(Rect::from_center_size(orb_c, Vec2::splat(orb_sz)));
    }
    docked_orb_x + orb_sz * 0.5
}

/// 右侧常驻区：隐私指示灯（橙=麦克风、绿=摄像头）+ 未读提醒图标条 + 外部插件胶囊微章 + AI 会话药丸 + 工具箱药丸。
#[allow(clippy::too_many_arguments)]
fn paint_right_utility_cluster(
    painter: &egui::Painter,
    rect: Rect,
    content_start: f32,
    mut right_limit: f32,
    cy: f32,
    skin: &DesktopSkinPalette,
    bag: &PawBagSummary,
    show_right_notices: bool,
    has_left_widgets: bool,
    show_input_lamp: bool,
    plugin_cap: Option<(&str, &pawkit_core::CapsuleSummary)>,
    ai_session_strip: Option<&super::ai_widgets::AiSessionCapsuleStrip>,
    toolbox_pills: &[super::super::toolbox_tab::capsule::CapsuleToolboxPill],
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) -> f32 {
    let privacy = super::super::active_privacy_usage(painter.ctx());
    let has_mic = !privacy.mic_apps.is_empty();
    let has_cam = !privacy.cam_apps.is_empty();
    if has_mic || has_cam {
        let dot_r = 3.4 * s;
        let dot_gap = 8.5 * s;
        let dots_w = if has_mic && has_cam {
            18.0 * s
        } else {
            9.0 * s
        };
        if right_limit - dots_w >= content_start + 16.0 * s {
            let dots_rect = Rect::from_min_size(
                Pos2::new(right_limit - dots_w, cy - 8.0 * s),
                Vec2::new(dots_w, 16.0 * s),
            );
            let mut dx = dots_rect.right() - dot_r - 1.0 * s;
            if has_cam {
                let cam_col = Color32::from_rgb(48, 209, 88);
                painter.circle_filled(
                    Pos2::new(dx, cy),
                    dot_r + 1.4 * s,
                    linear_scale_alpha(cam_col, detail_alpha * 0.28),
                );
                painter.circle_filled(
                    Pos2::new(dx, cy),
                    dot_r,
                    linear_scale_alpha(cam_col, detail_alpha),
                );
                dx -= dot_gap;
            }
            if has_mic {
                let mic_col = Color32::from_rgb(255, 149, 0);
                painter.circle_filled(
                    Pos2::new(dx, cy),
                    dot_r + 1.4 * s,
                    linear_scale_alpha(mic_col, detail_alpha * 0.28),
                );
                painter.circle_filled(
                    Pos2::new(dx, cy),
                    dot_r,
                    linear_scale_alpha(mic_col, detail_alpha),
                );
            }
            right_limit = dots_rect.min.x - 5.0 * s;
        }
    }
    if show_input_lamp {
        let lamp = super::super::active_input_lamp(painter.ctx());
        let is_zh = lamp.ime == Some(crate::shell::system_status::ImeMode::Chinese);
        let pill_w = if lamp.caps_lock { 34.0 * s } else { 21.0 * s };
        let pill_h = (rect.height() - 10.5 * s).clamp(18.0 * s, 20.5 * s);
        if right_limit - pill_w >= content_start + 14.0 * s {
            let pill_r = Rect::from_min_size(
                Pos2::new(right_limit - pill_w, cy - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            let (bg_base, fg_base) = if lamp.caps_lock {
                (skin.caramel_soft, skin.caramel)
            } else if is_zh {
                (skin.sapphire_soft, skin.sapphire)
            } else {
                (skin.neutral_chip, skin.text_secondary)
            };
            painter.rect_filled(
                pill_r,
                pill_h * 0.5,
                linear_scale_alpha(bg_base, detail_alpha),
            );
            let label = match (is_zh, lamp.caps_lock) {
                (true, true) => "中 A",
                (false, true) => "英 A",
                (true, false) => "中",
                (false, false) => "英",
            };
            let g = painter.layout_no_wrap(
                label.to_owned(),
                tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Semibold, s),
                linear_scale_alpha(fg_base, detail_alpha),
            );
            paint_crisp_galley(
                painter,
                pill_r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                linear_scale_alpha(fg_base, detail_alpha),
            );
            right_limit = pill_r.min.x - 5.5 * s;
        }
    }
    if show_right_notices {
        let strip_w = notice_strip_width(bag.items.len(), s);
        let has_center_widget = has_left_widgets || !toolbox_pills.is_empty();
        let min_mid = if has_center_widget {
            20.0 * s
        } else {
            -2.0 * s
        };
        if right_limit - strip_w >= content_start + min_mid {
            let strip = Rect::from_min_size(
                Pos2::new(right_limit - strip_w, cy - 11.5 * s),
                Vec2::new(strip_w, 23.0 * s),
            );
            paint_notice_strip(
                painter,
                bag,
                strip,
                interact_pos,
                skin,
                s,
                detail_alpha,
                zones,
            );
            right_limit = strip.min.x - 6.0 * s;
        }
    }
    if let Some((pid, summary)) = plugin_cap {
        let (fg_base, bg_base) = plugin_capsule_colors(skin, summary.tone);
        let galley = super::super::tab_helpers::fit_single_line_galley(
            painter,
            summary.text.trim(),
            tfont(Surface::Capsule, TypeRole::Caption, s),
            linear_scale_alpha(fg_base, detail_alpha),
            72.0 * s,
        );
        let pill_w = (galley.size().x + 12.0 * s).min(86.0 * s);
        let pill_h = (rect.height() - 9.5 * s).clamp(19.0 * s, 21.5 * s);
        if right_limit - pill_w >= content_start + 24.0 * s {
            let pill_r = Rect::from_min_size(
                Pos2::new(right_limit - pill_w, cy - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            let hov = interact_pos.is_some_and(|p| pill_r.expand(1.5).contains(p));
            let fill = if hov {
                mix_rgb(bg_base, fg_base, 0.16)
            } else {
                bg_base
            };
            painter.rect_filled(pill_r, pill_h * 0.5, linear_scale_alpha(fill, detail_alpha));
            paint_crisp_galley(
                painter,
                pill_r.center() - galley.mesh_bounds.center().to_vec2(),
                galley,
                linear_scale_alpha(fg_base, detail_alpha),
            );
            zones.plugin_hit = Some((pill_r, pid.to_owned()));
            right_limit = pill_r.min.x - 6.0 * s;
        }
    }
    if let Some(strip) = ai_session_strip {
        if let Some((strip_r, orb_hits)) = paint_ai_session_capsule_strip(
            painter,
            strip,
            right_limit,
            content_start,
            cy,
            skin,
            interact_pos,
            detail_alpha,
            s,
        ) {
            zones.ai_session_hit = Some(strip_r);
            zones.ai_session_orb_hits = orb_hits;
            right_limit = strip_r.min.x - 6.0 * s;
        }
    }
    if !toolbox_pills.is_empty() {
        let min_mid = if has_left_widgets {
            20.0 * s
        } else {
            -2.0 * s
        };
        if let Some(strip_r) = super::super::toolbox_tab::capsule::paint_toolbox_capsule_strip(
            painter,
            toolbox_pills,
            right_limit,
            content_start + min_mid,
            cy,
            skin,
            interact_pos,
            detail_alpha,
            s,
            &mut zones.widget_hits,
        ) {
            right_limit = strip_r.min.x - 6.0 * s;
        }
    }
    right_limit
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_battery(
    painter: &egui::Painter,
    x: f32,
    cy: f32,
    slot_w: f32,
    ring_r: f32,
    pct: u8,
    charging: bool,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let hit_r = Rect::from_min_size(Pos2::new(x, cy - 11.0 * s), Vec2::new(slot_w, 22.0 * s));
    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
        painter.rect_filled(
            hit_r,
            hit_r.height() * 0.5,
            linear_scale_alpha(skin.hover_fill, detail_alpha),
        );
    }
    let arc_col = system_battery_color(pct, charging, skin);
    let track_col = if skin.is_dark {
        linear_premul(Color32::WHITE, 0.16)
    } else {
        linear_premul(Color32::BLACK, 0.10)
    };
    let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
    island_paint::paint_progress_ring(
        painter,
        ring_c,
        9.4 * s,
        1.85 * s,
        -FRAC_PI_2,
        TAU,
        f32::from(pct) / 100.0,
        linear_scale_alpha(track_col, detail_alpha),
        linear_scale_alpha(arc_col, detail_alpha),
        linear_scale_alpha(arc_col, detail_alpha),
        0.0,
    );
    if charging {
        paint_tiny_lightning(
            painter,
            ring_c,
            5.4 * s,
            linear_scale_alpha(arc_col, detail_alpha),
        );
    } else {
        paint_tiny_battery_glyph(
            painter,
            ring_c,
            5.2 * s,
            pct,
            linear_scale_alpha(arc_col, detail_alpha),
        );
        if pct < 25 {
            let pct_g = painter.layout_no_wrap(
                format!("{pct}%"),
                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                linear_scale_alpha(arc_col, detail_alpha),
            );
            paint_crisp_galley(
                painter,
                Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - pct_g.size().y * 0.5),
                pct_g,
                linear_scale_alpha(arc_col, detail_alpha),
            );
        }
    }
    zones.widget_hits.push((hit_r, PawTab::Wireless, None));
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_weather(
    painter: &egui::Painter,
    x: f32,
    cy: f32,
    slot_w: f32,
    city: &crate::care::CityWeather,
    now: DateTime<Local>,
    skin: &DesktopSkinPalette,
    ink: Color32,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let hit_r = Rect::from_min_size(Pos2::new(x, cy - 12.0 * s), Vec2::new(slot_w, 24.0 * s));
    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
        painter.rect_filled(
            hit_r,
            hit_r.height() * 0.5,
            linear_scale_alpha(skin.hover_fill, detail_alpha),
        );
    }
    let is_day = city.is_day.unwrap_or_else(|| {
        city.effective_sun_times(now)
            .progress(now.timestamp())
            .is_some()
    });
    let glyph_c = Pos2::new(x + 9.8 * s, cy);
    island_paint::paint_weather_illustration(
        painter,
        glyph_c,
        18.5 * s,
        city.wmo_code,
        is_day,
        !skin.is_dark,
    );
    let temp_g = painter.layout_no_wrap(
        format!("{:.0}°", city.temp_c),
        tfont(Surface::Capsule, TypeRole::Headline, s),
        ink,
    );
    paint_crisp_galley(
        painter,
        Pos2::new(x + 21.0 * s, cy - temp_g.size().y * 0.5),
        temp_g,
        ink,
    );
    zones.widget_hits.push((hit_r, PawTab::Weather, None));
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_ai_quota(
    painter: &egui::Painter,
    x: f32,
    cy: f32,
    right_limit: f32,
    ring_r: f32,
    ai_rings: &[CapsuleAiQuotaRing],
    ai_session_layout: &AiSessionCapsuleLayout,
    settings: &Settings,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let mut dx = x;
    let ring_slot_w = AI_QUOTA_RING_SLOT_W * s;
    let ring_gap = AI_QUOTA_RING_GAP * s;
    let mut attached_providers: Vec<AiProvider> = Vec::new();
    for (ri, ring) in ai_rings.iter().enumerate() {
        if ri > 0 {
            dx += ring_gap;
        }
        if dx + ring_slot_w > right_limit + 1.0 {
            break;
        }
        let hit_r = Rect::from_min_size(
            Pos2::new(dx, cy - 12.0 * s),
            Vec2::new(ring_slot_w, 24.0 * s),
        );
        let ring_c = hit_r.center();
        if interact_pos.is_some_and(|p| hit_r.contains(p)) {
            painter.circle_filled(
                ring_c,
                ring_r + 1.5 * s,
                linear_scale_alpha(skin.hover_fill, detail_alpha),
            );
        }
        let track_col = if ring.critical_low {
            linear_premul(ring.arc_col, if skin.is_dark { 0.28 } else { 0.22 })
        } else if skin.is_dark {
            linear_premul(Color32::WHITE, 0.16)
        } else {
            linear_premul(Color32::BLACK, 0.10)
        };
        let draw_frac = if ring.frac > 0.0 && ring.frac < 0.035 {
            0.0
        } else {
            ring.frac
        };
        // 同品牌存在多个账号时，优先把该品牌的实时会话角标挂到选中账号，否则挂到第一枚，绝不重复挂两份。
        let merged_orb = if attached_providers.contains(&ring.provider) {
            None
        } else {
            let prefer_later_selected = ring.account_id != settings.ai_quota.selected_account_id
                && ai_rings.iter().skip(ri + 1).any(|other| {
                    other.provider == ring.provider
                        && other.account_id == settings.ai_quota.selected_account_id
                });
            if prefer_later_selected {
                None
            } else {
                let found = ai_session_layout.merged_for(ring.provider);
                if found.is_some() {
                    attached_providers.push(ring.provider);
                }
                found
            }
        };
        if let Some(merged_orb) = merged_orb {
            let aura_col = match merged_orb.kind {
                AiProviderOrbKind::Blocked => skin.coral,
                AiProviderOrbKind::Running => skin.sage,
                AiProviderOrbKind::Completed => {
                    if skin.is_dark {
                        Color32::from_rgb(0x38, 0x9B, 0xFF)
                    } else {
                        Color32::from_rgb(0x1D, 0x76, 0xE8)
                    }
                }
            };
            painter.circle_filled(
                ring_c,
                10.6 * s,
                linear_scale_alpha(
                    linear_premul(aura_col, if skin.is_dark { 0.14 } else { 0.09 }),
                    detail_alpha,
                ),
            );
        }
        let has_extra = !ring.extra_rings.is_empty();
        island_paint::paint_progress_ring(
            painter,
            ring_c,
            10.2 * s,
            if has_extra { 1.35 * s } else { 1.65 * s },
            -FRAC_PI_2,
            TAU,
            draw_frac,
            linear_scale_alpha(track_col, detail_alpha),
            linear_scale_alpha(ring.arc_col, detail_alpha),
            linear_scale_alpha(ring.arc_col, detail_alpha),
            0.0,
        );
        for (ei, &efrac) in ring.extra_rings.iter().take(2).enumerate() {
            let inner_r = if ei == 0 { 7.8 * s } else { 5.6 * s };
            let inner_col = if ei == 0 {
                linear_scale_alpha(ring.arc_col.gamma_multiply(0.82), detail_alpha)
            } else {
                linear_scale_alpha(skin.sapphire, detail_alpha)
            };
            island_paint::paint_progress_ring(
                painter,
                ring_c,
                inner_r,
                1.15 * s,
                -FRAC_PI_2,
                TAU,
                efrac,
                linear_scale_alpha(track_col, detail_alpha * 0.75),
                inner_col,
                inner_col,
                0.0,
            );
        }
        let logo_sz = if ring.extra_rings.len() >= 2 {
            7.6 * s
        } else if has_extra {
            9.2 * s
        } else {
            12.2 * s
        };
        if !super::super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
            painter,
            painter.ctx(),
            ring_c,
            logo_sz,
            ring.provider,
            skin.text_primary,
            detail_alpha,
        ) {
            super::super::tab_helpers::paint_sparkle_4pt(
                painter,
                ring_c,
                4.4 * s,
                linear_scale_alpha(ring.arc_col, detail_alpha),
            );
        }
        if ring.show_alert_dot {
            paint_widget_alert_dot(
                painter,
                ring_c + Vec2::new(7.4 * s, -7.4 * s),
                skin,
                s,
                detail_alpha,
            );
        }
        if let Some(merged_orb) = merged_orb {
            paint_ai_quota_session_overlay(
                painter,
                ring_c,
                merged_orb,
                ring.show_alert_dot,
                skin,
                detail_alpha,
                s,
            );
        }
        let hit_arg = if merged_orb.is_some() {
            format!("sessions:{}", ring.account_id)
        } else {
            format!("quota:{}", ring.account_id)
        };
        zones
            .widget_hits
            .push((hit_r, PawTab::AiQuota, Some(hit_arg)));
        dx += ring_slot_w;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_wireless(
    painter: &egui::Painter,
    x: f32,
    cy: f32,
    right_limit: f32,
    ring_r: f32,
    ring_d: f32,
    wireless_devs: &[&BtDevice],
    settings: &Settings,
    skin: &DesktopSkinPalette,
    ink: Color32,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let mut dx = x;
    for (di, dev) in wireless_devs.iter().enumerate() {
        if di > 0 {
            dx += 5.5 * s;
        }
        let pct_opt = wireless_shows_pct(dev, settings.capsule_wireless_ring_only);
        let pct_g = pct_opt.map(|pct| {
            painter.layout_no_wrap(
                format!("{pct}%"),
                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                ink,
            )
        });
        let item_w = ring_d + 1.0 * s + pct_g.as_ref().map_or(0.0, |g| 2.5 * s + g.size().x);
        if dx + item_w > right_limit + 1.0 {
            break;
        }
        let dev_r = Rect::from_min_size(Pos2::new(dx, cy - 12.0 * s), Vec2::new(item_w, 24.0 * s));
        if interact_pos.is_some_and(|p| dev_r.contains(p)) {
            painter.rect_filled(
                dev_r,
                dev_r.height() * 0.5,
                linear_scale_alpha(skin.hover_fill, detail_alpha),
            );
        }
        let arc_col = super::super::wireless_tab::wireless_battery_color(
            dev.battery,
            dev.is_receiver_24g,
            skin,
        );
        let track_col = if skin.is_dark {
            linear_premul(Color32::WHITE, 0.16)
        } else {
            linear_premul(Color32::BLACK, 0.10)
        };
        let ring_c = Pos2::new(dx + ring_r + 0.5 * s, cy);
        super::super::wireless_tab::paint_battery_ring(
            painter,
            ring_c,
            ring_r - 0.4 * s,
            1.85 * s,
            dev.battery,
            linear_scale_alpha(track_col, detail_alpha),
            linear_scale_alpha(arc_col, detail_alpha),
        );
        let glyph_col = if dev.battery.is_some_and(|b| b < 20) {
            arc_col
        } else {
            skin.text_primary
        };
        island_paint::paint_wireless_device_glyph(
            painter,
            ring_c,
            6.5 * s,
            dev.kind,
            linear_scale_alpha(glyph_col, detail_alpha),
        );
        if dev.battery.is_some_and(|b| b <= 20) && dev.charging != Some(true) {
            paint_widget_alert_dot(
                painter,
                ring_c + Vec2::new(ring_r * 0.70, -ring_r * 0.70),
                skin,
                s,
                detail_alpha,
            );
        }
        if let Some(g) = pct_g {
            let lbl_col = if dev.battery.is_some_and(|b| b < 20) || dev.charging == Some(true) {
                linear_scale_alpha(arc_col, detail_alpha)
            } else {
                ink
            };
            paint_crisp_galley(
                painter,
                Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                g,
                lbl_col,
            );
        }
        zones
            .widget_hits
            .push((dev_r, PawTab::Wireless, Some(dev.id.clone())));
        dx += item_w;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_music(
    painter: &egui::Painter,
    rect: Rect,
    x: f32,
    cy: f32,
    slot_w: f32,
    media: &MediaSnapshot,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    settings: &Settings,
    skin: &DesktopSkinPalette,
    morph_t: f32,
    detail_alpha: f32,
    life_time: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let cover_size = (21.5 * s).min(rect.height() - 6.0 * s);
    let cover = Rect::from_min_size(
        Pos2::new(x, cy - cover_size * 0.5),
        Vec2::splat(cover_size),
    );
    let radius = (4.5 * s).round() as u8;
    let cover_ink = linear_scale_alpha(skin.caramel, detail_alpha);
    if let Some(texture) = cover_tex {
        let size = texture.size_vec2();
        let uv = Rect::from_center_size(
            Pos2::new(0.5, 0.5),
            Vec2::splat(size.x.min(size.y)) / size,
        );
        painter.add(
            egui::epaint::RectShape::filled(
                cover,
                CornerRadius::same(radius),
                Color32::WHITE.gamma_multiply(detail_alpha),
            )
            .with_texture(texture.id(), uv),
        );
    } else {
        painter.rect_filled(
            cover,
            radius,
            linear_scale_alpha(skin.segmented_well, detail_alpha),
        );
        paint_beamed_note_glyph(painter, cover.center(), 12.5 * s, cover_ink);
    }
    painter.rect_stroke(
        cover,
        radius,
        Stroke::new(
            (1.0_f32 * s).max(1.0_f32),
            linear_scale_alpha(skin.stage_border, detail_alpha),
        ),
        StrokeKind::Inside,
    );
    zones.music_cover = Some(cover);

    let cap_left = cover.right() + 7.0 * s;
    let cap_right = x + slot_w;
    if cap_right - cap_left >= 28.0 * s && morph_t >= 0.68 {
        let chip_h = (rect.height() - 9.0 * s).clamp(20.0 * s, 24.5 * s);
        let chip_r = Rect::from_min_max(
            Pos2::new(cap_left, cy - chip_h * 0.5),
            Pos2::new(cap_right, cy + chip_h * 0.5),
        );
        let wave = Rect::from_center_size(
            Pos2::new(chip_r.right() - 8.5 * s, cy),
            Vec2::new(17.0 * s, 14.0 * s),
        );
        super::super::music_tab::paint_music_wave(
            painter,
            wave,
            linear_scale_alpha(skin.caramel, detail_alpha),
            life_time,
            settings.paw_reduce_motion,
        );
        zones.marquee_animating |= !settings.paw_reduce_motion;
        let text_right = (wave.left() - 8.0 * s).max(chip_r.left());
        let text_rect = Rect::from_min_max(chip_r.left_top(), Pos2::new(text_right, chip_r.bottom()));
        zones.marquee_animating |= super::super::music_tab::paint_capsule_caption(
            painter,
            Id::new("peeko_capsule_music_caption"),
            text_rect,
            media,
            lyrics,
            settings,
            crate::ui::theme::compact_music_font(s),
            linear_scale_alpha(skin.text_primary, detail_alpha),
        );
        zones.music_caption = Some(chip_r);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_focus(
    painter: &egui::Painter,
    rect: Rect,
    x: f32,
    cy: f32,
    slot_w: f32,
    pomo: Pomodoro,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let chip_h = (rect.height() - 9.0 * s).clamp(20.0 * s, 23.5 * s);
    let chip_r = Rect::from_min_size(Pos2::new(x, cy - chip_h * 0.5), Vec2::new(slot_w, chip_h));
    let rem_secs = pomo.remaining_seconds().unwrap_or(0);
    let is_break = pomo.is_break();
    let accent = if is_break { skin.sage } else { skin.caramel };
    let soft = if is_break {
        skin.sage_soft
    } else {
        skin.caramel_soft
    };
    let hov = interact_pos.is_some_and(|p| chip_r.expand(1.5).contains(p));
    let fill = if hov {
        mix_rgb(soft, accent, 0.14)
    } else {
        soft
    };
    painter.rect_filled(chip_r, chip_h * 0.5, linear_scale_alpha(fill, detail_alpha));
    paint_stopwatch_glyph(
        painter,
        Pos2::new(chip_r.min.x + 10.5 * s, cy),
        9.4 * s,
        linear_scale_alpha(accent, detail_alpha),
    );
    let mut mmss = format_mmss(f64::from(rem_secs));
    if pomo.is_paused() {
        mmss.push_str(" 已暂停");
    }
    let fg_g = super::super::tab_helpers::fit_single_line_galley(
        painter,
        &mmss,
        tfont(Surface::Capsule, TypeRole::Headline, s),
        linear_scale_alpha(accent, detail_alpha),
        (chip_r.width() - 22.0 * s).max(16.0 * s),
    );
    paint_crisp_galley(
        painter,
        Pos2::new(chip_r.min.x + 19.0 * s, cy - fg_g.size().y * 0.5),
        fg_g,
        linear_scale_alpha(accent, detail_alpha),
    );
    zones.slot_pill = Some((chip_r, PawTab::Focus));
    zones.widget_hits.push((chip_r, PawTab::Focus, None));
}

#[allow(clippy::too_many_arguments)]
fn paint_modular_widget_stock(
    painter: &egui::Painter,
    rect: Rect,
    x: f32,
    cy: f32,
    slot_w: f32,
    st: &CapsuleStockPill,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let hit_h = (rect.height() - 3.0 * s).clamp(27.0 * s, 31.0 * s);
    let hit_r = Rect::from_min_size(Pos2::new(x, cy - hit_h * 0.5), Vec2::new(slot_w, hit_h));
    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
        painter.rect_filled(hit_r, 6.5 * s, linear_scale_alpha(skin.hover_fill, detail_alpha));
    }
    let clipped = painter.with_clip_rect(hit_r);
    let name_col = linear_scale_alpha(
        if st.is_stale_or_closed {
            skin.text_secondary
        } else {
            skin.text_primary
        },
        detail_alpha,
    );
    let name_g = clipped.layout_no_wrap(
        st.short_name.clone(),
        tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
        name_col,
    );
    let pct_col = linear_scale_alpha(st.pct_color(skin), detail_alpha);
    let pct_g = clipped.layout_no_wrap(
        st.pct_text.clone(),
        tfont(Surface::Capsule, TypeRole::Caption, s),
        pct_col,
    );
    let name_sz = name_g.size();
    let pct_sz = pct_g.size();
    let name_h = if name_g.mesh_bounds.is_positive() {
        name_g.mesh_bounds.height().max(10.0 * s)
    } else {
        name_sz.y
    };
    let pct_h = if pct_g.mesh_bounds.is_positive() {
        pct_g.mesh_bounds.height().max(9.0 * s)
    } else {
        pct_sz.y
    };
    let stack_gap = 2.0 * s;
    let total_h = name_h + stack_gap + pct_h;
    let top_y = cy - total_h * 0.5;
    let name_y = if name_g.mesh_bounds.is_positive() {
        top_y - name_g.mesh_bounds.min.y
    } else {
        top_y
    };
    let pct_y = if pct_g.mesh_bounds.is_positive() {
        top_y + name_h + stack_gap - pct_g.mesh_bounds.min.y
    } else {
        top_y + name_h + stack_gap
    };
    let cx = hit_r.center().x;
    paint_crisp_galley(
        &clipped,
        Pos2::new((cx - name_sz.x * 0.5).max(hit_r.left() + 2.0 * s), name_y),
        name_g,
        name_col,
    );
    paint_crisp_galley(
        &clipped,
        Pos2::new((cx - pct_sz.x * 0.5).max(hit_r.left() + 2.0 * s), pct_y),
        pct_g,
        pct_col,
    );

    zones
        .widget_hits
        .push((hit_r, PawTab::Stock, Some(st.id.canonical())));
}

/// 渲染主模块化组件行（经典单时钟居中快速路径 + 自适应宽度分配与按序绘制）。
#[allow(clippy::too_many_arguments)]
fn paint_modular_widgets_row(
    painter: &egui::Painter,
    rect: Rect,
    content_start: f32,
    right_limit: f32,
    cy: f32,
    active_widgets: &[CapsuleWidget],
    show_leading_orb: bool,
    show_right_notices: bool,
    clock_layout: &CapsuleClockLayout,
    clock_time_visual_w: f32,
    clock_time_slot_w: f32,
    clock_slot: f32,
    sys_bat: Option<(u8, bool)>,
    weather_city: Option<&crate::care::CityWeather>,
    ai_rings: &[CapsuleAiQuotaRing],
    ai_session_layout: &AiSessionCapsuleLayout,
    wireless_devs: &[&BtDevice],
    playing_media: Option<&MediaSnapshot>,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    focusing: bool,
    pomo: Pomodoro,
    stock_pill: Option<&CapsuleStockPill>,
    now: DateTime<Local>,
    settings: &Settings,
    skin: &DesktopSkinPalette,
    ink: Color32,
    interact_pos: Option<Pos2>,
    morph_t: f32,
    detail_alpha: f32,
    life_time: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    // 经典极简态（仅时钟 + 左侧猫爪球，无其他激活项与右侧条）：保持居中对称时钟（兼容秒数/公历/农历扩展块）
    if active_widgets == [CapsuleWidget::Clock]
        && show_leading_orb
        && !show_right_notices
        && zones.plugin_hit.is_none()
        && zones.ai_session_hit.is_none()
        && !zones.widget_hits.iter().any(|(_, t, _)| *t == PawTab::Toolbox)
    {
        let visual_w = if clock_layout.has_side_block {
            clock_slot
        } else {
            clock_time_visual_w
        };
        let clock_x = content_start + ((right_limit - content_start - visual_w) * 0.5).max(0.0);
        let clock_anim = paint_capsule_clock(
            painter,
            clock_x,
            cy,
            clock_layout,
            clock_time_slot_w,
            skin,
            ink,
            detail_alpha,
            settings.paw_reduce_motion,
            s,
        );
        zones.marquee_animating |= clock_anim;
        return;
    }

    // 预计算每个非音乐组件的固定宽度，剩余宽度全部分配给音乐模块（歌词/歌名 + 音波）；空间紧凑时优先收缩间距与音乐弹性宽度，避免丢弃右侧组件
    let base_gap = 7.5 * s;
    let min_gap = 4.0 * s;
    let ring_r = 9.8 * s;
    let ring_d = ring_r * 2.0;
    let stock_stacked_w = stock_pill.map(|st| {
        let name_w = painter
            .layout_no_wrap(
                st.short_name.clone(),
                tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                ink,
            )
            .size()
            .x;
        let pct_w = painter
            .layout_no_wrap(
                st.pct_text.clone(),
                tfont(Surface::Capsule, TypeRole::Caption, s),
                ink,
            )
            .size()
            .x;
        name_w.max(pct_w) + 8.0 * s
    });

    let perf_metrics = super::super::perf_tab::active_capsule_perf_metrics(settings);
    let perf_snap =
        (!perf_metrics.is_empty()).then(|| super::super::active_perf_snapshot(painter.ctx()));
    let perf_slot_w = perf_snap.as_ref().map(|snap| {
        painter.ctx().fonts(|fonts| {
            super::super::perf_tab::measure_capsule_perf_width(fonts, perf_metrics, snap, s)
        })
    });

    let measure_fixed = |w: CapsuleWidget| -> f32 {
        match w {
            CapsuleWidget::Battery => {
                if let Some((pct, charging)) = sys_bat {
                    if !charging && pct < 25 {
                        let g = painter.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        ring_d + 3.0 * s + g.size().x + 2.0 * s
                    } else {
                        ring_d + 1.0 * s
                    }
                } else {
                    0.0
                }
            }
            CapsuleWidget::Clock => clock_slot,
            CapsuleWidget::Weather => {
                if let Some(city) = weather_city {
                    let g = painter.layout_no_wrap(
                        format!("{:.0}°", city.temp_c),
                        tfont(Surface::Capsule, TypeRole::Headline, s),
                        ink,
                    );
                    18.5 * s + 2.5 * s + g.size().x + 4.0 * s
                } else {
                    0.0
                }
            }
            CapsuleWidget::AiQuota => capsule_ai_quota_rings_width(ai_rings.len(), s),
            CapsuleWidget::Wireless => {
                let mut total = 0.0_f32;
                for (i, dev) in wireless_devs.iter().enumerate() {
                    if i > 0 {
                        total += 5.5 * s;
                    }
                    total += ring_d + 0.5 * s;
                    if let Some(pct) = wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                    {
                        let g = painter.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        total += 2.5 * s + g.size().x;
                    }
                }
                total + 2.0 * s
            }
            CapsuleWidget::Focus => {
                let rem_secs = pomo.remaining_seconds().unwrap_or(0);
                let mut mmss = format_mmss(f64::from(rem_secs));
                if pomo.is_paused() {
                    mmss.push_str(" 已暂停");
                }
                let g = painter.layout_no_wrap(
                    mmss,
                    tfont(Surface::Capsule, TypeRole::Headline, s),
                    ink,
                );
                19.0 * s + g.size().x + 9.0 * s
            }
            CapsuleWidget::Stock => stock_stacked_w.unwrap_or(0.0),
            CapsuleWidget::Perf => perf_slot_w.unwrap_or(0.0),
            CapsuleWidget::Music => 0.0,
        }
    };

    let fixed_widths: Vec<f32> = active_widgets.iter().map(|&w| measure_fixed(w)).collect();
    let gap_count = active_widgets.len().saturating_sub(1) as f32;
    let fixed_sum: f32 = fixed_widths.iter().sum();
    let avail_span = (right_limit - content_start).max(0.0_f32);
    let has_music = active_widgets.contains(&CapsuleWidget::Music);
    let lyrics_ready = settings.lyrics_enabled
        && lyrics.zip(playing_media).is_some_and(|(l, m)| {
            l.effective_sync_state(Some(m)) == SyncState::Synced
        });
    let music_desired_w = if has_music {
        let caption_w = if lyrics_ready { 242.0 * s } else { 126.0 * s };
        21.5 * s + 7.0 * s + caption_w + 8.0 * s + 17.0 * s
    } else {
        0.0_f32
    };
    let min_music_w = if has_music { 52.0 * s } else { 0.0_f32 };
    let total_base_gaps = base_gap * gap_count;
    let eff_gap = if gap_count > 0.0_f32 && fixed_sum + min_music_w + total_base_gaps > avail_span {
        ((avail_span - fixed_sum - min_music_w) / gap_count).clamp(min_gap, base_gap)
    } else {
        base_gap
    };
    let total_gaps = eff_gap * gap_count;
    let rem_for_music = avail_span - fixed_sum - total_gaps;
    let music_alloc_w = if has_music {
        if rem_for_music < music_desired_w {
            music_desired_w.min(rem_for_music).max(52.0 * s)
        } else {
            rem_for_music
        }
    } else {
        0.0_f32
    };

    let mut x = content_start;
    for (idx, (&widget, &fixed_w)) in active_widgets.iter().zip(fixed_widths.iter()).enumerate() {
        if idx > 0 {
            x += eff_gap;
        }
        if x >= right_limit - 8.0 * s {
            break;
        }
        let slot_w = if widget == CapsuleWidget::Music {
            music_alloc_w.min((right_limit - x).max(0.0))
        } else {
            fixed_w.min((right_limit - x).max(0.0))
        };
        if slot_w < 12.0 * s {
            continue;
        }

        match widget {
            CapsuleWidget::Battery => {
                if let Some((pct, charging)) = sys_bat {
                    paint_modular_widget_battery(
                        painter,
                        x,
                        cy,
                        slot_w,
                        ring_r,
                        pct,
                        charging,
                        skin,
                        interact_pos,
                        detail_alpha,
                        s,
                        zones,
                    );
                }
            }
            CapsuleWidget::Clock => {
                let clock_anim = if clock_slot > slot_w + 1.0_f32 {
                    let clip_r = Rect::from_min_max(
                        Pos2::new(x, rect.top()),
                        Pos2::new(right_limit, rect.bottom()),
                    );
                    let clipped = painter.with_clip_rect(clip_r);
                    paint_capsule_clock(
                        &clipped,
                        x,
                        cy,
                        clock_layout,
                        clock_time_slot_w,
                        skin,
                        ink,
                        detail_alpha,
                        settings.paw_reduce_motion,
                        s,
                    )
                } else {
                    paint_capsule_clock(
                        painter,
                        x,
                        cy,
                        clock_layout,
                        clock_time_slot_w,
                        skin,
                        ink,
                        detail_alpha,
                        settings.paw_reduce_motion,
                        s,
                    )
                };
                zones.marquee_animating |= clock_anim;
            }
            CapsuleWidget::Weather => {
                if let Some(city) = weather_city {
                    paint_modular_widget_weather(
                        painter,
                        x,
                        cy,
                        slot_w,
                        city,
                        now,
                        skin,
                        ink,
                        interact_pos,
                        detail_alpha,
                        s,
                        zones,
                    );
                }
            }
            CapsuleWidget::AiQuota => {
                paint_modular_widget_ai_quota(
                    painter,
                    x,
                    cy,
                    right_limit,
                    ring_r,
                    ai_rings,
                    ai_session_layout,
                    settings,
                    skin,
                    interact_pos,
                    detail_alpha,
                    s,
                    zones,
                );
            }
            CapsuleWidget::Wireless => {
                paint_modular_widget_wireless(
                    painter,
                    x,
                    cy,
                    right_limit,
                    ring_r,
                    ring_d,
                    wireless_devs,
                    settings,
                    skin,
                    ink,
                    interact_pos,
                    detail_alpha,
                    s,
                    zones,
                );
            }
            CapsuleWidget::Music => {
                if let Some(m) = playing_media {
                    paint_modular_widget_music(
                        painter,
                        rect,
                        x,
                        cy,
                        slot_w,
                        m,
                        cover_tex,
                        lyrics,
                        settings,
                        skin,
                        morph_t,
                        detail_alpha,
                        life_time,
                        s,
                        zones,
                    );
                }
            }
            CapsuleWidget::Focus => {
                if focusing && morph_t >= 0.68 {
                    paint_modular_widget_focus(
                        painter,
                        rect,
                        x,
                        cy,
                        slot_w,
                        pomo,
                        skin,
                        interact_pos,
                        detail_alpha,
                        s,
                        zones,
                    );
                }
            }
            CapsuleWidget::Stock => {
                if let Some(st) = stock_pill {
                    paint_modular_widget_stock(
                        painter,
                        rect,
                        x,
                        cy,
                        slot_w,
                        st,
                        skin,
                        interact_pos,
                        detail_alpha,
                        s,
                        zones,
                    );
                }
            }
            CapsuleWidget::Perf => {
                if let Some(snap) = perf_snap.as_ref() {
                    super::super::perf_tab::paint_capsule_perf_widget(
                        painter,
                        rect,
                        x,
                        cy,
                        slot_w,
                        perf_metrics,
                        snap,
                        skin,
                        interact_pos,
                        detail_alpha,
                        s,
                        zones,
                    );
                }
            }
        }

        x += slot_w;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_top_island_capsule_with_surface(
    painter: &egui::Painter,
    surface_painter: &egui::Painter,
    rect: Rect,
    style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    hover_t: f32,
    alpha: f32,
    draw_surface: bool,
    morph_t: f32,
    slim_t: f32,
    notch: Option<(f32, f32)>,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    live_notice: Option<&PawBagPendingItem>,
    inline_notice: Option<(&PawBagPendingItem, bool)>,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    life_time: f32,
    pure_capsule_mode: bool,
    ai_notice: Option<&super::super::ai_notices::AiNoticeCard>,
    ai_notice_count: usize,
    s: f32,
) -> TopCapsuleZones {
    let live_notice = if pure_capsule_mode { None } else { live_notice };
    let inline_notice = if pure_capsule_mode {
        None
    } else {
        inline_notice
    };
    let mut zones = TopCapsuleZones::default();
    let alpha = alpha.clamp(0.0, 1.0);
    let morph_t = morph_t.clamp(0.0, 1.0);
    let slim_t = slim_t.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return zones;
    }
    let rad = rect.height() * 0.5;

    if slim_t > 0.45 && inline_notice.is_none() && ai_notice.is_none() {
        paint_slim_avoid_hairline(
            painter,
            surface_painter,
            rect,
            rad,
            notch,
            skin,
            settings,
            pomo,
            media,
            bag,
            slim_t,
            alpha,
            life_time,
            s,
        );
        if ai_notice_count > 0 && rect.width() >= 44.0 * s {
            painter.circle_filled(Pos2::new(rect.right() - 19.0 * s, rect.center().y), 2.1 * s, skin.sapphire);
        }
        return zones;
    }

    paint_capsule_shell_surface(
        painter,
        surface_painter,
        rect,
        rad,
        notch,
        skin,
        settings,
        media,
        live_notice,
        live_elapsed,
        interact_pos,
        hover_t,
        alpha,
        draw_surface,
        s,
        &mut zones,
    );

    let cy = rect.center().y;
    let detail_alpha = ((morph_t - 0.50) / 0.50).clamp(0.0, 1.0) * alpha;

    // 分支 A：新消息 / 新提醒到达态 —— 原地变形接管整行
    if let Some(notice) = live_notice {
        if paint_live_arrival_banner(
            painter,
            rect,
            cy,
            skin,
            settings,
            notice,
            live_elapsed,
            interact_pos,
            morph_t,
            alpha,
            detail_alpha,
            s,
            &mut zones,
        ) {
            return zones;
        }
    }

    // 分支 A2：点击单条轻提醒图标后的原地单行变形胶囊（零叠加第二浮卡）
    if let Some((notice, can_snooze)) = inline_notice {
        paint_inline_quick_notice(
            painter,
            rect,
            skin,
            notice,
            can_snooze,
            false,
            interact_pos,
            morph_t,
            alpha,
            s,
            &mut zones,
        );
        return zones;
    }

    if let Some(card) = ai_notice {
        let right_edge = rect.right() - 8.0 * s;
        let right_after_dismiss = paint_ai_notice_dismiss(
            painter,
            rect,
            right_edge,
            skin,
            interact_pos,
            alpha,
            s,
            &mut zones,
        );
        let right = if ai_notice_count > 0 {
            paint_ai_notice_count(
                painter,
                rect,
                right_after_dismiss,
                skin,
                ai_notice_count,
                s,
                &mut zones,
            )
        } else {
            right_after_dismiss
        };
        let text = Rect::from_min_max(
            Pos2::new(rect.left() + 12.0 * s, rect.top()),
            Pos2::new(right, rect.bottom()),
        );
        if text.width() > 12.0 {
            let font = tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s);
            let mut job = egui::text::LayoutJob::simple(
                card.summary(),
                font,
                linear_scale_alpha(skin.text_primary, alpha),
                text.width(),
            );
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let galley = painter.layout_job(job);
            painter.galley(
                Pos2::new(text.left(), text.center().y - galley.size().y / 2.0),
                galley,
                linear_scale_alpha(skin.text_primary, alpha),
            );
            let summary_right = if ai_notice_count > 0 {
                right
            } else {
                zones
                    .ai_notice_dismiss
                    .map_or(right, |dismiss_r| dismiss_r.min.x)
            };
            zones.ai_notice_summary = Some(Rect::from_min_max(
                rect.min,
                Pos2::new(summary_right.max(rect.min.x), rect.bottom()),
            ));
        }
        return zones;
    }

    let playing_media = if pure_capsule_mode {
        None
    } else {
        media.filter(|m| m.playing && settings.paw_music_bar_mode != PawMusicBarMode::Hidden)
    };
    let focusing = !pure_capsule_mode && !matches!(pomo, Pomodoro::Idle);
    let sys_bat = (!pure_capsule_mode && settings.capsule_show_battery)
        .then_some(extras.sys_bat)
        .flatten();
    let weather_city = (!pure_capsule_mode
        && settings.capsule_show_weather
        && settings.weather_enabled)
        .then(|| extras.weather.office.as_ref().or(extras.weather.home.as_ref()))
        .flatten();
    let ai_rings = if pure_capsule_mode {
        Vec::new()
    } else {
        capsule_ai_quota_rings(
            settings,
            extras.ai_quota_snapshot,
            extras.ai_low_quota_acked,
            extras.ai_selected_windows,
            skin,
        )
    };
    let shown_quota_providers: Vec<AiProvider> = ai_rings.iter().map(|r| r.provider).collect();
    let wireless_devs = if !pure_capsule_mode && settings.capsule_show_wireless {
        pick_capsule_wireless_devices(
            extras.bt_devices,
            &settings.capsule_wireless_pinned,
            settings.capsule_wireless_only_selected,
        )
    } else {
        Vec::new()
    };
    let plugin_cap = if pure_capsule_mode {
        None
    } else {
        active_plugin_capsule(extras.plugin_capsules)
    };
    let ai_session_layout = if pure_capsule_mode {
        AiSessionCapsuleLayout {
            merged_on_quota: Vec::new(),
            standalone: None,
        }
    } else {
        resolve_ai_session_capsule_layout(
            settings,
            extras.ai_sessions_snapshot,
            extras.ai_session_completed_acked,
            &shown_quota_providers,
            now.timestamp(),
        )
    };
    let ai_session_strip = ai_session_layout.standalone.as_ref();
    let stock_pill = if pure_capsule_mode {
        None
    } else {
        resolve_capsule_stock(settings, extras.stock_snapshot)
    };
    let toolbox_pills = super::super::toolbox_tab::capsule::resolve_capsule_toolbox_pills(
        settings,
        extras.toolbox_state,
        now,
        pure_capsule_mode,
    );
    let perf_metrics = if pure_capsule_mode {
        &[]
    } else {
        super::super::perf_tab::active_capsule_perf_metrics(settings)
    };
    let has_extra_widgets = sys_bat.is_some()
        || weather_city.is_some()
        || !ai_rings.is_empty()
        || !wireless_devs.is_empty()
        || stock_pill.is_some()
        || !perf_metrics.is_empty()
        || plugin_cap.is_some()
        || ai_session_strip.is_some()
        || !toolbox_pills.is_empty();

    let edge_inset = CAPSULE_EDGE_INSET * s;
    let leading_left = rect.left() + edge_inset;
    let mut right_limit = rect.right() - edge_inset;
    if ai_notice_count > 0 {
        right_limit = paint_ai_notice_count(painter, rect, right_limit, skin, ai_notice_count, s, &mut zones);
    }

    // 百宝袋猫爪球始终常驻胶囊最左侧，即使正在播放音乐并同时展示多个模块化组件也绝不丢失
    let show_leading_orb = true;
    let single_leading_event = !pure_capsule_mode
        && show_leading_orb
        && playing_media.is_none()
        && bag.items.len() == 1
        && !has_extra_widgets
        && bag.icon != PawBagIcon::Paw;
    let show_right_notices = !pure_capsule_mode && !bag.items.is_empty() && !single_leading_event;

    let leading_right = if show_leading_orb {
        paint_leading_paw_orb(
            painter,
            rect,
            leading_left,
            cy,
            style,
            bag,
            single_leading_event,
            interact_pos,
            hover_t,
            morph_t,
            alpha,
            settings.paw_reduce_motion,
            s,
            &mut zones,
        )
    } else {
        leading_left
    };

    if detail_alpha <= 0.03 || rect.width() < 46.0 * s {
        return zones;
    }

    let content_start = if show_leading_orb {
        leading_right + 8.0 * s
    } else {
        leading_left
    };

    if morph_t > 0.72 {
        let has_left_widgets = settings.capsule_show_clock
            || playing_media.is_some()
            || focusing
            || sys_bat.is_some()
            || weather_city.is_some()
            || !ai_rings.is_empty()
            || !wireless_devs.is_empty()
            || stock_pill.is_some()
            || !perf_metrics.is_empty();
        right_limit = paint_right_utility_cluster(
            painter,
            rect,
            content_start,
            right_limit,
            cy,
            skin,
            bag,
            show_right_notices,
            has_left_widgets,
            !pure_capsule_mode && settings.capsule_show_input_lamp,
            plugin_cap,
            ai_session_strip,
            &toolbox_pills,
            interact_pos,
            detail_alpha,
            s,
            &mut zones,
        );
    }

    // 收集当前处于激活态的模块化组件（按用户自定义顺序排列）
    let active_widgets: Vec<CapsuleWidget> = if pure_capsule_mode {
        vec![CapsuleWidget::Clock]
    } else {
        settings
            .effective_capsule_order()
            .into_iter()
            .filter(|w| match w {
                CapsuleWidget::Battery => sys_bat.is_some(),
                CapsuleWidget::Clock => settings.capsule_show_clock,
                CapsuleWidget::Weather => weather_city.is_some(),
                CapsuleWidget::AiQuota => !ai_rings.is_empty(),
                CapsuleWidget::Wireless => !wireless_devs.is_empty(),
                CapsuleWidget::Music => playing_media.is_some(),
                CapsuleWidget::Focus => focusing,
                CapsuleWidget::Stock => stock_pill.is_some(),
                CapsuleWidget::Perf => !perf_metrics.is_empty(),
            })
            .collect()
    };

    if active_widgets.is_empty() {
        return zones;
    }

    let ink = linear_scale_alpha(skin.text_primary, detail_alpha);
    let clock_layout = format_capsule_clock(now, settings);
    let (clock_time_visual_w, clock_time_slot_w, clock_slot) = painter
        .ctx()
        .fonts(|fonts| measure_capsule_clock_parts(fonts, &clock_layout, settings, s));

    paint_modular_widgets_row(
        painter,
        rect,
        content_start,
        right_limit,
        cy,
        &active_widgets,
        show_leading_orb,
        show_right_notices,
        &clock_layout,
        clock_time_visual_w,
        clock_time_slot_w,
        clock_slot,
        sys_bat,
        weather_city,
        &ai_rings,
        &ai_session_layout,
        &wireless_devs,
        playing_media,
        cover_tex,
        lyrics,
        focusing,
        pomo,
        stock_pill.as_ref(),
        now,
        settings,
        skin,
        ink,
        interact_pos,
        morph_t,
        detail_alpha,
        life_time,
        s,
        &mut zones,
    );

    zones
}

pub(super) fn ai_notice_count_width(s: f32) -> f32 {
    35.0 * s
}

#[allow(clippy::too_many_arguments)]
fn paint_ai_notice_dismiss(
    painter: &egui::Painter,
    capsule: Rect,
    right: f32,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) -> f32 {
    if right - capsule.left() < 36.0 * s {
        return right;
    }
    let close_sz = 20.0 * s;
    let close_r = Rect::from_center_size(
        Pos2::new(right - close_sz * 0.5, capsule.center().y),
        Vec2::splat(close_sz),
    );
    let hit_r = close_r.expand(3.0 * s).intersect(capsule);
    let close_hov = interact_pos.is_some_and(|p| hit_r.contains(p));
    let bg = if close_hov {
        if skin.is_dark {
            skin.hover_fill
        } else {
            skin.coral_soft
        }
    } else {
        skin.neutral_chip
    };
    painter.circle_filled(
        close_r.center(),
        close_sz * 0.5,
        linear_scale_alpha(bg, alpha),
    );
    painter.circle_stroke(
        close_r.center(),
        close_sz * 0.5,
        Stroke::new(
            0.85 * s,
            linear_scale_alpha(
                if close_hov {
                    skin.workbench_accent(skin.coral)
                } else {
                    skin.hairline
                },
                alpha,
            ),
        ),
    );
    let x_base = if close_hov {
        skin.workbench_accent(skin.coral)
    } else {
        ensure_contrast_over(skin.text_primary, bg, 4.5)
    };
    let x_col = linear_scale_alpha(x_base, alpha);
    let d = 3.1 * s;
    let x_st = Stroke::new(1.45 * s, x_col);
    painter.line_segment(
        [close_r.center() - Vec2::splat(d), close_r.center() + Vec2::splat(d)],
        x_st,
    );
    painter.line_segment(
        [
            Pos2::new(close_r.center().x - d, close_r.center().y + d),
            Pos2::new(close_r.center().x + d, close_r.center().y - d),
        ],
        x_st,
    );
    zones.ai_notice_dismiss = Some(hit_r);
    close_r.min.x - 6.0 * s
}

fn paint_ai_notice_count(
    painter: &egui::Painter,
    capsule: Rect,
    right: f32,
    skin: &DesktopSkinPalette,
    count: usize,
    s: f32,
    zones: &mut TopCapsuleZones,
) -> f32 {
    if right - capsule.left() < 50.0 * s {
        return right;
    }
    let rect = Rect::from_center_size(
        Pos2::new(right - 14.0 * s, capsule.center().y),
        Vec2::new(28.0 * s, 21.0 * s),
    );
    painter.rect_filled(rect, 9.0 * s, skin.sapphire_soft);
    let label = if count > 99 { "99+".into() } else { count.to_string() };
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Semibold, s),
        skin.text_primary,
    );
    zones.ai_notice_count = Some(rect.expand(2.0 * s).intersect(capsule));
    right - ai_notice_count_width(s)
}
