//! 顶部灵动胶囊提醒图标条、原地单行轻提醒与瞬态系统状态 HUD 绘制。

use super::layout::{compact_hud_tone_colors, compact_notice_radius, inline_primary_action_label};
use super::mini_widgets::{paint_tiny_battery_glyph, paint_tiny_lightning};
use super::super::bag_events::{CompactHudTone, CompactHudVisual};
use super::super::*;
use super::{TopCapsuleZones, CAPSULE_EDGE_INSET, NOTICE_GAP, NOTICE_ICON_WIDTH};
use crate::ui::theme::{linear_premul, linear_scale_alpha, tfont_w};

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_notice_strip(
    painter: &egui::Painter,
    bag: &PawBagSummary,
    bounds: Rect,
    pointer: Option<Pos2>,
    skin: &DesktopSkinPalette,
    scale: f32,
    alpha: f32,
    zones: &mut TopCapsuleZones,
) {
    let count = bag.items.len();
    if count == 0 {
        return;
    }
    let gap = NOTICE_GAP * scale;
    let icon_budget = bounds.width() - gap * count.saturating_sub(1) as f32;
    let icon_width = (icon_budget / count as f32).clamp(1.0, NOTICE_ICON_WIDTH * scale);
    let mut x = bounds.left();
    zones.notice_slots.clear();
    zones.more_notices = None;
    for item in &bag.items {
        let cell = Rect::from_min_size(Pos2::new(x, bounds.top()), Vec2::new(icon_width, bounds.height()));
        if pointer.is_some_and(|p| cell.contains(p)) {
            painter.rect_filled(cell, bounds.height() * 0.5, skin.hover_fill.gamma_multiply(alpha));
        }
        let radius = (9.4 * scale).min(bounds.height() * 0.44).min(icon_width * 0.43);
        paint_semantic_event_badge(
            painter,
            cell.center(),
            compact_notice_radius(item.icon, radius, scale),
            item.icon,
            alpha,
            true,
        );
        zones.notice_slots.push(cell);
        x += icon_width + gap;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_inline_quick_notice(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    is_live_banner: bool,
    interact_pos: Option<Pos2>,
    morph_t: f32,
    alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let cy = rect.center().y;
    let detail_alpha = ((morph_t - 0.50) / 0.50).clamp(0.0, 1.0) * alpha;
    let badge_c = Pos2::new(rect.left() + (CAPSULE_EDGE_INSET + 10.0) * s, cy);
    let badge_r = Rect::from_center_size(badge_c, Vec2::splat(22.0 * s));
    if interact_pos.is_some_and(|p| badge_r.contains(p)) {
        painter.circle_filled(badge_c, 10.5 * s, linear_scale_alpha(skin.hover_fill, alpha));
    }
    paint_semantic_event_badge(
        painter,
        badge_c,
        compact_notice_radius(notice.icon, 9.6 * s, s),
        notice.icon,
        alpha,
        true,
    );
    if is_live_banner && notice.is_messenger() {
        zones.event_icon = Some(Rect::from_center_size(badge_c, Vec2::splat(24.0 * s)));
    } else {
        zones.inline_close_icon = Some(badge_r);
    }

    if morph_t <= 0.65 || detail_alpha <= 0.05 {
        return;
    }

    let content_alpha = ((rect.width() - 120.0 * s) / (48.0 * s)).clamp(0.0, 1.0) * detail_alpha;
    if content_alpha <= 0.04 {
        return;
    }

    let inner_clip = rect.shrink2(Vec2::new(4.0 * s, 1.0 * s));
    let clipped_root = painter.with_clip_rect(inner_clip);
    let accent = skin.reminder_accent(notice.icon);
    let mut right_edge = rect.max.x - 8.0 * s;
    let primary_label = inline_primary_action_label(notice, is_live_banner);
    let has_primary = primary_label.is_some();

    // 右侧主操作胶囊按钮（如 `喝一杯` / `起身了` / `复制` / `去养宠` / `知道了`）
    if let Some(label) = primary_label {
        let (button_fill, on_btn) = skin.primary_action_colors(accent);
        let btn_g = clipped_root.layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
            linear_scale_alpha(on_btn, content_alpha),
        );
        let btn_w = (btn_g.size().x + 16.0 * s).max(42.0 * s);
        let btn_h = (rect.height() - 12.0 * s).clamp(21.5 * s, 23.5 * s);
        if right_edge - btn_w >= rect.min.x + 64.0 * s {
            let btn_r = Rect::from_min_size(
                Pos2::new(right_edge - btn_w, cy - btn_h * 0.5),
                Vec2::new(btn_w, btn_h),
            );
            let btn_hov = interact_pos.is_some_and(|p| btn_r.expand(1.5).contains(p));
            let fill = if btn_hov {
                mix_rgb(button_fill, on_btn, 0.12)
            } else {
                button_fill
            };
            clipped_root.rect_filled(btn_r, btn_h * 0.5, linear_scale_alpha(fill, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                btn_r.center() - btn_g.mesh_bounds.center().to_vec2(),
                btn_g,
                linear_scale_alpha(on_btn, content_alpha),
            );
            zones.live_action = Some((btn_r, notice.clone()));
            right_edge = btn_r.min.x - 5.0 * s;
        }
    }

    // 可选次级「稍后」胶囊按钮
    if can_snooze {
        let snz_g = clipped_root.layout_no_wrap(
            "稍后".to_string(),
            tfont(Surface::Banner, TypeRole::Caption, s),
            linear_scale_alpha(skin.text_secondary, content_alpha),
        );
        let snz_w = (snz_g.size().x + 14.0 * s).max(34.0 * s);
        let snz_h = (rect.height() - 13.0 * s).clamp(20.5 * s, 22.5 * s);
        if right_edge - snz_w >= rect.min.x + 68.0 * s {
            let snz_r = Rect::from_min_size(
                Pos2::new(right_edge - snz_w, cy - snz_h * 0.5),
                Vec2::new(snz_w, snz_h),
            );
            let snz_hov = interact_pos.is_some_and(|p| snz_r.expand(1.5).contains(p));
            let bg = if snz_hov {
                if skin.is_dark {
                    skin.surface_elevated
                } else {
                    skin.hover_fill
                }
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(
                if snz_hov {
                    skin.text_primary
                } else {
                    skin.text_secondary
                },
                bg,
                4.5,
            );
            clipped_root.rect_filled(snz_r, snz_h * 0.5, linear_scale_alpha(bg, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                snz_r.center() - snz_g.mesh_bounds.center().to_vec2(),
                snz_g,
                linear_scale_alpha(fg, content_alpha),
            );
            zones.live_snooze = Some((snz_r, notice.clone()));
            right_edge = snz_r.min.x - 6.0 * s;
        }
    }

    // 聊天消息次级「忽略」胶囊按钮（位于「查看」左侧，直接消退未读且不唤起客户端）
    let can_ignore = (notice.is_messenger()
        && matches!(notice.action, PawBagAction::OpenMessenger(_)))
        || (matches!(notice.action, PawBagAction::CompleteTodo(_))
            && notice.reminder_id.is_some());
    if can_ignore {
        let ign_g = clipped_root.layout_no_wrap(
            "忽略".to_string(),
            tfont(Surface::Banner, TypeRole::Caption, s),
            linear_scale_alpha(skin.text_secondary, content_alpha),
        );
        let ign_w = (ign_g.size().x + 14.0 * s).max(34.0 * s);
        let ign_h = (rect.height() - 13.0 * s).clamp(20.5 * s, 22.5 * s);
        if right_edge - ign_w >= rect.min.x + 68.0 * s {
            let ign_r = Rect::from_min_size(
                Pos2::new(right_edge - ign_w, cy - ign_h * 0.5),
                Vec2::new(ign_w, ign_h),
            );
            let ign_hov = interact_pos.is_some_and(|p| ign_r.expand(1.5).contains(p));
            let bg = if ign_hov {
                if skin.is_dark {
                    skin.surface_elevated
                } else {
                    skin.hover_fill
                }
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(
                if ign_hov {
                    skin.text_primary
                } else {
                    skin.text_secondary
                },
                bg,
                4.5,
            );
            clipped_root.rect_filled(ign_r, ign_h * 0.5, linear_scale_alpha(bg, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                ign_r.center() - ign_g.mesh_bounds.center().to_vec2(),
                ign_g,
                linear_scale_alpha(fg, content_alpha),
            );
            zones.live_ignore = Some((ign_r, notice.clone()));
            right_edge = ign_r.min.x - 6.0 * s;
        }
    }

    // 无操作按钮时保底展示紧凑关闭钮 `×`
    if !has_primary && !can_snooze && !can_ignore {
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
            clipped_root.circle_filled(close_r.center(), 8.5 * s, linear_scale_alpha(fill, content_alpha));
        }
        let x_col = linear_scale_alpha(
            if close_hov {
                skin.workbench_accent(skin.coral)
            } else {
                skin.text_secondary
            },
            content_alpha,
        );
        let d = 2.8 * s;
        let x_st = Stroke::new(1.35 * s, x_col);
        clipped_root.line_segment(
            [close_r.center() - Vec2::splat(d), close_r.center() + Vec2::splat(d)],
            x_st,
        );
        clipped_root.line_segment(
            [
                Pos2::new(close_r.center().x - d, close_r.center().y + d),
                Pos2::new(close_r.center().x + d, close_r.center().y - d),
            ],
            x_st,
        );
        zones.live_dismiss = Some(close_r);
        right_edge = close_r.min.x - 6.0 * s;
    }

    // 中部单行粗体标题（垂直居中，自动省略防越界）
    let text_left = rect.left() + (CAPSULE_EDGE_INSET + 20.0 + 7.0) * s;
    let avail_w = (right_edge - text_left - 4.0 * s).max(16.0 * s);
    let title = notices::inline_notice_title(notice);
    let title_col = linear_scale_alpha(skin.text_primary, content_alpha);
    let tg = super::super::tab_helpers::fit_single_line_galley(
        &clipped_root,
        title.as_ref(),
        tfont(Surface::Banner, TypeRole::Headline, s),
        title_col,
        avail_w,
    );
    let text_clip = Rect::from_min_size(
        Pos2::new(text_left, rect.top() + 2.0 * s),
        Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
    )
    .intersect(inner_clip);
    let clipped_text = clipped_root.with_clip_rect(text_clip);
    paint_crisp_galley(
        &clipped_text,
        Pos2::new(text_left, cy - tg.size().y * 0.5),
        tg,
        title_col,
    );
}

fn paint_hud_speaker_glyph(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    muted: bool,
    percent: u8,
    color: Color32,
) {
    let sw = (r * 0.19).max(1.2);
    let st = Stroke::new(sw, color);
    let body = Rect::from_min_max(
        center + Vec2::new(-0.68 * r, -0.26 * r),
        center + Vec2::new(-0.30 * r, 0.26 * r),
    );
    painter.rect_filled(body, (r * 0.10).max(0.8), color);
    painter.add(egui::Shape::convex_polygon(
        vec![
            center + Vec2::new(-0.34 * r, -0.26 * r),
            center + Vec2::new(0.10 * r, -0.60 * r),
            center + Vec2::new(0.10 * r, 0.60 * r),
            center + Vec2::new(-0.34 * r, 0.26 * r),
        ],
        color,
        Stroke::NONE,
    ));
    if muted || percent == 0 {
        painter.line_segment(
            [
                center + Vec2::new(0.30 * r, -0.26 * r),
                center + Vec2::new(0.76 * r, 0.26 * r),
            ],
            st,
        );
        painter.line_segment(
            [
                center + Vec2::new(0.30 * r, 0.26 * r),
                center + Vec2::new(0.76 * r, -0.26 * r),
            ],
            st,
        );
    } else {
        let origin = center + Vec2::new(0.06 * r, 0.0);
        let draw_arc = |arc_r: f32| {
            let mut pts = Vec::with_capacity(7);
            let span = 0.76_f32;
            for i in 0..=6 {
                let a = -span + (2.0 * span) * (i as f32 / 6.0);
                pts.push(origin + Vec2::new(a.cos() * arc_r, a.sin() * arc_r));
            }
            painter.add(egui::Shape::line(pts, st));
        };
        draw_arc(0.40 * r);
        if percent > 45 {
            draw_arc(0.68 * r);
        }
    }
}

fn paint_hud_bluetooth_badge(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    connected: bool,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
) {
    let bg = if connected {
        Color32::from_rgb(0x25, 0x7A, 0xFF)
    } else if skin.is_dark {
        Color32::from_rgb(76, 82, 94)
    } else {
        Color32::from_rgb(148, 156, 168)
    };
    painter.circle_filled(center, r, linear_scale_alpha(bg, detail_alpha));
    let at = |x: f32, y: f32| center + Vec2::new(x, y) * (r * 0.64);
    painter.add(egui::Shape::line(
        vec![
            at(-0.38, -0.36),
            at(0.38, 0.34),
            at(0.0, 0.72),
            at(0.0, -0.72),
            at(0.38, -0.34),
            at(-0.38, 0.36),
        ],
        Stroke::new(
            (r * 0.145).max(1.15),
            linear_scale_alpha(Color32::WHITE, detail_alpha),
        ),
    ));
}

fn paint_hud_battery_meter(
    painter: &egui::Painter,
    right_x: f32,
    cy: f32,
    pct: u8,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) -> f32 {
    let raw_col = if pct <= 20 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if pct <= 40 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    };
    let fill_col = ensure_contrast_over(raw_col, skin.surface, 3.0);
    let txt_col = ensure_contrast_over(raw_col, skin.surface, 4.5);
    let outline_col = mix_rgb(skin.surface, skin.text_secondary, 0.78);

    let pct_g = painter.layout_no_wrap(
        format!("{pct}%"),
        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
        linear_scale_alpha(txt_col, detail_alpha),
    );
    let pct_x = right_x - pct_g.size().x;
    paint_crisp_galley(
        painter,
        Pos2::new(pct_x, cy - pct_g.size().y * 0.5),
        pct_g,
        linear_scale_alpha(txt_col, detail_alpha),
    );

    let nub_w = (1.8 * s).max(1.5);
    let nub_h = 4.2 * s;
    let body_w = 17.5 * s;
    let body_h = 9.6 * s;
    let nub_r = Rect::from_min_size(
        Pos2::new(pct_x - 4.0 * s - nub_w, cy - nub_h * 0.5),
        Vec2::new(nub_w, nub_h),
    );
    let body_r = Rect::from_min_size(
        Pos2::new(nub_r.left() - 0.8 * s - body_w, cy - body_h * 0.5),
        Vec2::new(body_w, body_h),
    );
    painter.rect_stroke(
        body_r,
        2.2 * s,
        Stroke::new(
            (1.0 * s).max(1.0),
            linear_scale_alpha(outline_col, detail_alpha),
        ),
        StrokeKind::Inside,
    );
    painter.rect_filled(nub_r, 0.8 * s, linear_scale_alpha(outline_col, detail_alpha));
    let inner = body_r.shrink(1.8 * s);
    if inner.width() > 1.0 && inner.height() > 1.0 && pct > 0 {
        let fw = (inner.width() * (pct as f32 / 100.0)).clamp(2.0 * s, inner.width());
        painter.rect_filled(
            Rect::from_min_size(inner.min, Vec2::new(fw, inner.height())),
            1.0 * s,
            linear_scale_alpha(fill_col, detail_alpha),
        );
    }
    body_r.left()
}

#[allow(clippy::too_many_arguments)]
fn paint_hud_status_pill(
    painter: &egui::Painter,
    right_x: f32,
    cy: f32,
    rect_h: f32,
    text: &str,
    tone: CompactHudTone,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) -> f32 {
    let (pill_bg, pill_fg, pill_border) = compact_hud_tone_colors(tone, skin);
    let pg = painter.layout_no_wrap(
        text.to_owned(),
        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
        linear_scale_alpha(pill_fg, detail_alpha),
    );
    let pill_w = (pg.size().x + 12.0 * s).max(36.0 * s);
    let pill_h = (rect_h - 12.0 * s).clamp(19.0 * s, 21.5 * s);
    let pill_r = Rect::from_min_size(
        Pos2::new(right_x - pill_w, cy - pill_h * 0.5),
        Vec2::new(pill_w, pill_h),
    );
    painter.rect_filled(pill_r, pill_h * 0.5, linear_scale_alpha(pill_bg, detail_alpha));
    if let Some(border) = pill_border {
        painter.rect_stroke(
            pill_r,
            pill_h * 0.5,
            Stroke::new(
                (1.0 * s).max(1.0),
                linear_scale_alpha(border, detail_alpha),
            ),
            StrokeKind::Inside,
        );
    }
    paint_crisp_galley(
        painter,
        pill_r.center() - pg.mesh_bounds.center().to_vec2(),
        pg,
        linear_scale_alpha(pill_fg, detail_alpha),
    );
    pill_r.left()
}

/// 瞬态系统状态整胶囊视觉 HUD（音量进度条、蓝牙电量仪、电源充电条、状态分栏药丸）：
/// 独享整个胶囊本体，无冗余图标与 `×` 关闭钮，到期自动优雅消退。
pub(super) fn paint_compact_system_hud(
    painter: &egui::Painter,
    rect: Rect,
    hud: &CompactHudVisual,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) {
    let inner_clip = rect.shrink2(Vec2::new(4.0 * s, 1.0 * s));
    let p = painter.with_clip_rect(inner_clip);
    let cy = rect.center().y;

    let layout_single_elided = |text: &str, font: FontId, col: Color32, max_w: f32| {
        let mut job = LayoutJob::simple(text.to_owned(), font, col, max_w.max(12.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };

    match hud {
        CompactHudVisual::Volume {
            muted,
            percent,
            low_warning,
        } => {
            let pct = (*percent).unwrap_or(0).min(100);
            let alert = *muted || *low_warning;
            let glyph_col = if alert {
                ensure_contrast_over(skin.coral, skin.surface, 3.2)
            } else {
                ensure_contrast_over(skin.text_primary, skin.surface, 4.5)
            };
            let speaker_c = Pos2::new(rect.left() + 12.0 * s + 8.0 * s, cy);
            paint_hud_speaker_glyph(
                &p,
                speaker_c,
                7.8 * s,
                *muted,
                pct,
                linear_scale_alpha(glyph_col, detail_alpha),
            );

            let readout_text = if *muted {
                "静音".to_owned()
            } else {
                format!("{pct}%")
            };
            let readout_col = if alert {
                ensure_contrast_over(skin.coral, skin.surface, 4.5)
            } else {
                skin.text_primary
            };
            let rg = p.layout_no_wrap(
                readout_text,
                tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                linear_scale_alpha(readout_col, detail_alpha),
            );
            let readout_slot = rg.size().x.max(30.0 * s);
            let readout_x = rect.right() - 12.0 * s - rg.size().x;
            paint_crisp_galley(
                &p,
                Pos2::new(readout_x, cy - rg.size().y * 0.5),
                rg,
                linear_scale_alpha(readout_col, detail_alpha),
            );

            let track_left = speaker_c.x + 8.5 * s + 8.0 * s;
            let track_right =
                (rect.right() - 12.0 * s - readout_slot - 9.0 * s).max(track_left + 16.0 * s);
            let track_h = 5.0 * s;
            let track_r = Rect::from_min_max(
                Pos2::new(track_left, cy - track_h * 0.5),
                Pos2::new(track_right, cy + track_h * 0.5),
            );
            let track_bg = if skin.is_dark {
                linear_premul(Color32::WHITE, 0.18)
            } else {
                linear_premul(Color32::BLACK, 0.12)
            };
            p.rect_filled(track_r, track_h * 0.5, linear_scale_alpha(track_bg, detail_alpha));
            if !*muted && pct > 0 {
                let fill_w = (track_r.width() * (pct as f32 / 100.0)).clamp(track_h, track_r.width());
                let fill_col = if *low_warning {
                    ensure_contrast_over(skin.coral, skin.surface, 3.2)
                } else if skin.is_dark {
                    Color32::from_rgb(245, 247, 250)
                } else {
                    skin.text_primary
                };
                p.rect_filled(
                    Rect::from_min_size(track_r.min, Vec2::new(fill_w, track_h)),
                    track_h * 0.5,
                    linear_scale_alpha(fill_col, detail_alpha),
                );
            }
        }
        CompactHudVisual::Bluetooth {
            connected,
            device_name,
            battery,
        } => {
            let badge_c = Pos2::new(rect.left() + 11.0 * s + 10.0 * s, cy);
            paint_hud_bluetooth_badge(&p, badge_c, 9.8 * s, *connected, skin, detail_alpha);

            let right_x = rect.right() - 11.0 * s;
            let right_left = if let Some(pct) = (*battery).filter(|_| *connected) {
                paint_hud_battery_meter(&p, right_x, cy, pct, skin, detail_alpha, s)
            } else {
                paint_hud_status_pill(
                    &p,
                    right_x,
                    cy,
                    rect.height(),
                    if *connected { "已连接" } else { "已断开" },
                    if *connected {
                        CompactHudTone::Accent
                    } else {
                        CompactHudTone::Muted
                    },
                    skin,
                    detail_alpha,
                    s,
                )
            };

            let text_left = badge_c.x + 10.0 * s + 8.0 * s;
            let avail_w = (right_left - text_left - 8.0 * s).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            if battery.is_some() && *connected {
                let top_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy - 14.5 * s),
                    Vec2::new(avail_w, 15.5 * s),
                )
                .intersect(inner_clip);
                let ng = layout_single_elided(
                    device_name,
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                    avail_w,
                );
                let tp = p.with_clip_rect(top_clip);
                paint_crisp_galley(
                    &tp,
                    Pos2::new(text_left, top_clip.center().y - ng.size().y * 0.5),
                    ng,
                    title_col,
                );

                let sub_col = linear_scale_alpha(skin.text_secondary, detail_alpha);
                let sg = p.layout_no_wrap(
                    "已连接".to_owned(),
                    tfont(Surface::Banner, TypeRole::Axis, s),
                    sub_col,
                );
                let bot_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy + 0.5 * s),
                    Vec2::new(avail_w, 13.0 * s),
                )
                .intersect(inner_clip);
                let sp = p.with_clip_rect(bot_clip);
                paint_crisp_galley(
                    &sp,
                    Pos2::new(text_left, bot_clip.center().y - sg.size().y * 0.5),
                    sg,
                    sub_col,
                );
            } else {
                let text_clip = Rect::from_min_size(
                    Pos2::new(text_left, rect.top() + 2.0 * s),
                    Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
                )
                .intersect(inner_clip);
                let ng = layout_single_elided(
                    device_name,
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                    avail_w,
                );
                let tp = p.with_clip_rect(text_clip);
                paint_crisp_galley(
                    &tp,
                    Pos2::new(text_left, cy - ng.size().y * 0.5),
                    ng,
                    title_col,
                );
            }
        }
        CompactHudVisual::Power {
            label,
            percent,
            charging,
            low,
        } => {
            let raw_accent = if *charging {
                Color32::from_rgb(0x34, 0xC7, 0x59)
            } else if *low {
                Color32::from_rgb(0xEF, 0x44, 0x44)
            } else {
                skin.text_primary
            };
            let glyph_col = ensure_contrast_over(raw_accent, skin.surface, 3.0);
            let glyph_c = Pos2::new(rect.left() + 11.0 * s + 9.0 * s, cy);
            if *charging {
                paint_tiny_lightning(
                    &p,
                    glyph_c,
                    6.8 * s,
                    linear_scale_alpha(glyph_col, detail_alpha),
                );
            } else {
                paint_tiny_battery_glyph(
                    &p,
                    glyph_c,
                    7.6 * s,
                    (*percent).unwrap_or(50),
                    linear_scale_alpha(glyph_col, detail_alpha),
                );
            }

            let mut right_edge = rect.right() - 11.0 * s;
            if let Some(pct) = *percent {
                let pct_col = ensure_contrast_over(raw_accent, skin.surface, 4.5);
                let pg = p.layout_no_wrap(
                    format!("{pct}%"),
                    tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                    linear_scale_alpha(pct_col, detail_alpha),
                );
                let px = right_edge - pg.size().x;
                paint_crisp_galley(
                    &p,
                    Pos2::new(px, cy - pg.size().y * 0.5),
                    pg,
                    linear_scale_alpha(pct_col, detail_alpha),
                );
                right_edge = px - 7.0 * s;

                let bar_w = 42.0 * s;
                let bar_h = 4.5 * s;
                if right_edge - bar_w >= glyph_c.x + 48.0 * s {
                    let bar_r = Rect::from_min_size(
                        Pos2::new(right_edge - bar_w, cy - bar_h * 0.5),
                        Vec2::new(bar_w, bar_h),
                    );
                    let track_bg = if skin.is_dark {
                        linear_premul(Color32::WHITE, 0.18)
                    } else {
                        linear_premul(Color32::BLACK, 0.12)
                    };
                    p.rect_filled(bar_r, bar_h * 0.5, linear_scale_alpha(track_bg, detail_alpha));
                    if pct > 0 {
                        let fw = (bar_w * (pct as f32 / 100.0)).clamp(bar_h, bar_w);
                        p.rect_filled(
                            Rect::from_min_size(bar_r.min, Vec2::new(fw, bar_h)),
                            bar_h * 0.5,
                            linear_scale_alpha(glyph_col, detail_alpha),
                        );
                    }
                    right_edge = bar_r.left() - 8.0 * s;
                }
            }

            let text_left = glyph_c.x + 9.0 * s + 7.0 * s;
            let avail_w = (right_edge - text_left).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            let tg = layout_single_elided(
                label,
                tfont(Surface::Banner, TypeRole::Headline, s),
                title_col,
                avail_w,
            );
            let text_clip = Rect::from_min_size(
                Pos2::new(text_left, rect.top() + 2.0 * s),
                Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
            )
            .intersect(inner_clip);
            let tp = p.with_clip_rect(text_clip);
            paint_crisp_galley(
                &tp,
                Pos2::new(text_left, cy - tg.size().y * 0.5),
                tg,
                title_col,
            );
        }
        CompactHudVisual::StatusPill {
            icon,
            title,
            pill,
            tone,
        } => {
            let badge_c = Pos2::new(rect.left() + 11.0 * s + 9.0 * s, cy);
            paint_semantic_event_badge(&p, badge_c, 8.6 * s, *icon, detail_alpha, false);

            let pill_left = paint_hud_status_pill(
                &p,
                rect.right() - 10.0 * s,
                cy,
                rect.height(),
                pill,
                *tone,
                skin,
                detail_alpha,
                s,
            );
            let text_left = badge_c.x + 9.0 * s + 7.0 * s;
            let avail_w = (pill_left - text_left - 8.0 * s).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            let tg = layout_single_elided(
                title,
                tfont(Surface::Banner, TypeRole::Headline, s),
                title_col,
                avail_w,
            );
            let text_clip = Rect::from_min_size(
                Pos2::new(text_left, rect.top() + 2.0 * s),
                Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
            )
            .intersect(inner_clip);
            let tp = p.with_clip_rect(text_clip);
            paint_crisp_galley(
                &tp,
                Pos2::new(text_left, cy - tg.size().y * 0.5),
                tg,
                title_col,
            );
        }
    }
}
