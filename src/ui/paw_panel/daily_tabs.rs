//! 专注、久坐与养宠日常陪伴页。

use super::*;
use super::focus_theme::focus_page_theme;
use super::sedentary_theme::sedentary_page_theme;
use crate::ui::island_paint::{self, page_domain_colors};
use crate::ui::theme::{display_unit_font, tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::PI;

fn fit_single_line(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        font,
        color,
        max_w.max(1.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.ctx().fonts(|f| f.layout_job(job))
}

fn paint_thin_bar(
    painter: &egui::Painter,
    rect: Rect,
    ratio: f32,
    track: Color32,
    fill: Color32,
    s: f32,
) {
    let h = (3.5 * s).max(2.6);
    let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), h));
    let r = h * 0.5;
    painter.rect_filled(rail, r, track);
    let f = ratio.clamp(0.0, 1.0);
    if f > 0.004 {
        let w = (rail.width() * f).max(h).min(rail.width());
        painter.rect_filled(Rect::from_min_size(rail.min, Vec2::new(w, h)), r, fill);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_capsule_label_btn(
    ui: &mut egui::Ui,
    label: &str,
    size: Vec2,
    bg_rest: Color32,
    bg_hover: Color32,
    fg: Color32,
    role: TypeRole,
    weight: Weight,
    s: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let bg = if resp.hovered() { bg_hover } else { bg_rest };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line(
            ui,
            label,
            tfont_w(Surface::Panel, role, weight, s),
            fg,
            draw.width() - 6.0 * s,
        );
        paint_crisp_galley(
            &ui.painter().with_clip_rect(draw),
            draw.center() - g.size() * 0.5,
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn paint_auto_capsule_btn(
    ui: &mut egui::Ui,
    label: &str,
    h: f32,
    pad_x: f32,
    bg_rest: Color32,
    bg_hover: Color32,
    fg: Color32,
    role: TypeRole,
    weight: Weight,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).min(ui.available_width().max(28.0 * s));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let bg = if resp.hovered() { bg_hover } else { bg_rest };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        paint_crisp_galley(
            &ui.painter().with_clip_rect(draw),
            draw.center() - g.size() * 0.5,
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn paint_focus_pill_button(
    ui: &egui::Ui,
    rect: Rect,
    id: &'static str,
    label: &str,
    bg_rest: Color32,
    bg_hover: Color32,
    border: Option<Color32>,
    ink: Color32,
    weight: Weight,
    pause_t: f32,
    s: f32,
) -> egui::Response {
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });

    if ui.is_rect_visible(rect) {
        let draw = if response.is_pointer_button_down_on() {
            rect.shrink(0.45 * s)
        } else {
            rect
        };
        let fill = if response.hovered() || response.has_focus() {
            bg_hover
        } else {
            bg_rest
        };
        let radius = draw.height() * 0.5;
        let painter = ui.painter().with_clip_rect(draw);
        painter.rect_filled(draw, radius, fill);
        if let Some(stroke_col) = border {
            painter.rect_stroke(
                draw,
                radius,
                Stroke::new((1.0 * s).max(1.0), stroke_col),
                StrokeKind::Inside,
            );
        }

        let icon_size = 10.0 * s;
        let icon_gap = 6.5 * s;
        let text = fit_single_line(
            ui,
            label,
            tfont_w(Surface::Panel, TypeRole::Headline, weight, s),
            ink,
            (draw.width() - icon_size - icon_gap - 16.0 * s).max(24.0 * s),
        );
        let content_w = icon_size + icon_gap + text.size().x;
        let left = draw.center().x - content_w * 0.5;
        let icon_center = Pos2::new(left + icon_size * 0.5, draw.center().y);
        island_paint::paint_play_pause_morph(&painter, icon_center, icon_size, pause_t, ink);
        paint_crisp_galley(
            &painter,
            Pos2::new(
                left + icon_size + icon_gap,
                draw.center().y - text.mesh_bounds.center().y,
            ),
            text,
            ink,
        );
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 极简简笔画侧影座椅（与底部 Dock 久坐图标完全同源：挺直微仰靠背 + 平直坐面 + 双腿与横撑，零厚重色块）。
fn paint_sedentary_line_chair(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.052).clamp(1.6, 3.0);
    let st = Stroke::new(sw, color);
    let soft_st = Stroke::new((sw * 0.86).max(1.3), color);
    let cap_r = sw * 0.48;
    let at = |x: f32, y: f32| center + Vec2::new(x, y) * size;

    let back_top = at(-0.26, -0.36);
    let seat_back = at(-0.19, 0.05);
    let seat_front = at(0.25, 0.05);
    let front_leg_top = at(0.22, 0.05);
    let back_foot = at(-0.24, 0.37);
    let front_foot = at(0.25, 0.37);
    let brace_l = at(-0.21, 0.23);
    let brace_r = at(0.23, 0.23);

    painter.line_segment([back_top, seat_back], st);
    painter.line_segment([seat_back, seat_front], st);
    painter.line_segment([seat_back, back_foot], st);
    painter.line_segment([front_leg_top, front_foot], st);
    painter.line_segment([brace_l, brace_r], soft_st);

    for pt in [back_top, seat_back, seat_front, back_foot, front_foot] {
        painter.circle_filled(pt, cap_r, color);
    }
}

/// 极简线性小铃铛轮廓图元（用于久坐页底栏「每 XX 分钟 ›」左侧提示）。
fn paint_bell_outline_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.105).clamp(1.0, 1.45);
    let st = Stroke::new(sw, color);
    let r = size * 0.27;
    let dome_c = Pos2::new(center.x, center.y - size * 0.05);
    let mut pts = Vec::with_capacity(18);
    pts.push(Pos2::new(center.x - size * 0.37, center.y + size * 0.25));
    pts.push(Pos2::new(dome_c.x - r, dome_c.y + size * 0.14));
    for i in 0..=12 {
        let a = PI + PI * (i as f32 / 12.0);
        pts.push(Pos2::new(dome_c.x + r * a.cos(), dome_c.y + r * a.sin()));
    }
    pts.push(Pos2::new(dome_c.x + r, dome_c.y + size * 0.14));
    pts.push(Pos2::new(center.x + size * 0.37, center.y + size * 0.25));
    painter.add(egui::Shape::closed_line(pts, st));
    painter.line_segment(
        [
            Pos2::new(center.x, dome_c.y - r - size * 0.10),
            Pos2::new(center.x, dome_c.y - r),
        ],
        st,
    );
    painter.circle_filled(
        Pos2::new(center.x, center.y + size * 0.37),
        (sw * 0.65).max(0.85),
        color,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_sedentary_toggle_switch(
    ui: &egui::Ui,
    rect: Rect,
    id: &'static str,
    enabled: bool,
    reduce_motion: bool,
    track_off: Color32,
    track_on: Color32,
    knob_off: Color32,
    knob_on: Color32,
    s: f32,
    animating: &mut bool,
) -> egui::Response {
    let id = ui.id().with(id);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            ui.is_enabled(),
            enabled,
            "久坐提醒开关",
        )
    });

    let target = if enabled { 1.0 } else { 0.0 };
    let on_t = ui.ctx().animate_bool_with_time(
        id.with("on"),
        enabled,
        if reduce_motion { 0.0 } else { 0.16 },
    );
    if (on_t - target).abs() > 0.005 {
        *animating = true;
    }

    if ui.is_rect_visible(rect) {
        let mut fill = mix_rgb(track_off, track_on, on_t);
        if response.hovered() || response.has_focus() {
            fill = mix_rgb(fill, Color32::WHITE, 0.08);
        }
        let painter = ui.painter();
        painter.rect_filled(rect, rect.height() * 0.5, fill);
        let pad = rect.height() * 0.5;
        let knob_r = (rect.height() * 0.36).max(4.5 * s);
        let kx = rect.left() + pad + (rect.width() - pad * 2.0) * on_t;
        let knob_col = mix_rgb(knob_off, knob_on, on_t);
        painter.circle_filled(Pos2::new(kx, rect.center().y), knob_r, knob_col);
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

impl PawPanelState {
    pub(super) fn render_tab_focus(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let idle = matches!(body.pomo, Pomodoro::Idle);
        let idle_mode_id = Id::new("peeko_focus_idle_break_mode");
        let focus_idle_break = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(idle_mode_id))
            .unwrap_or(self.focus_break_selected);

        let (is_break, paused, total_secs, remaining_f) = match body.pomo {
            Pomodoro::Idle => {
                let mins = if focus_idle_break {
                    body.settings.focus_break_mins.max(1)
                } else {
                    body.settings.focus_default_mins.max(1)
                };
                let secs = mins * 60;
                (focus_idle_break, false, secs, f64::from(secs))
            }
            Pomodoro::Focusing {
                total_secs,
                remaining,
            } => (false, false, total_secs.max(1), remaining),
            Pomodoro::Paused {
                total_secs,
                remaining,
            } => (false, true, total_secs.max(1), remaining),
            Pomodoro::Break {
                total_secs,
                remaining,
            } => (true, false, total_secs.max(1), remaining),
            Pomodoro::BreakPaused {
                total_secs,
                remaining,
            } => (true, true, total_secs.max(1), remaining),
        };
        if !idle {
            self.focus_break_selected = is_break;
        }

        let running = body.pomo.is_running();
        let rem_secs = if idle {
            total_secs
        } else {
            body.pomo
                .remaining_seconds()
                .unwrap_or(total_secs)
                .min(total_secs)
        };
        let total_mins = (total_secs / 60).max(1);
        let elapsed_mins = total_secs.saturating_sub(rem_secs) / 60;
        let progress = if idle {
            0.0_f32
        } else {
            (1.0 - (remaining_f.clamp(0.0, f64::from(total_secs)) / f64::from(total_secs))) as f32
        };

        let theme = focus_page_theme(body.settings.desktop_skin, skin, is_break);

        let (layout, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 112.0 * s),
            Sense::hover(),
        );
        let upper = Rect::from_min_max(
            layout.min,
            Pos2::new(layout.right(), layout.top() + 82.0 * s),
        );
        let footer = Rect::from_min_max(
            Pos2::new(layout.left(), upper.bottom()),
            layout.max,
        );
        let painter = ui.painter().clone();

        // ==================== 上半主区：左（状态 + 巨型等宽倒计时） | 右（模式标签/控制胶囊） ====================
        let right_w = (138.0 * s).min((upper.width() * 0.46).max(114.0 * s));
        let left_max_w = (upper.width() - right_w - 12.0 * s).max(96.0 * s);

        let status_cy = upper.top() + 18.0 * s;
        let (status_dot, status_text, status_col) = if idle {
            (None, "待开始", theme.secondary)
        } else if paused {
            (Some(theme.paused_dot), "已暂停", theme.secondary)
        } else if is_break {
            (Some(theme.status_dot), "休息中", theme.secondary)
        } else {
            (Some(theme.status_dot), "专注中", theme.secondary)
        };
        let mut status_x = upper.left();
        if let Some(dot_col) = status_dot {
            let dot_r = 3.5 * s;
            painter.circle_filled(Pos2::new(status_x + dot_r, status_cy), dot_r, dot_col);
            status_x += dot_r * 2.0 + 6.0 * s;
        }
        let status_galley = fit_single_line(
            ui,
            status_text,
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
            status_col,
            (upper.left() + left_max_w - status_x).max(40.0 * s),
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(status_x, status_cy - status_galley.mesh_bounds.center().y),
            status_galley,
            status_col,
        );

        let clock_text = if idle {
            format!("{:02}:00", total_mins)
        } else {
            format!("{:02}:{:02}", rem_secs / 60, rem_secs % 60)
        };
        let big_clock_font = tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, s * 1.15);
        let measured_clock =
            painter.layout_no_wrap(clock_text.clone(), big_clock_font, theme.primary);
        let clock_galley = if measured_clock.size().x <= left_max_w {
            measured_clock
        } else {
            fit_single_line(
                ui,
                &clock_text,
                tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, s),
                theme.primary,
                left_max_w,
            )
        };
        let clock_size = clock_galley.size();
        let clock_cy = upper.top() + 51.0 * s;
        paint_crisp_galley(
            &painter,
            Pos2::new(upper.left(), clock_cy - clock_galley.mesh_bounds.center().y),
            clock_galley,
            theme.primary,
        );

        if idle {
            // 空闲态大时钟悬停步进钮（− / +）与滚轮调时，严格限定在 left_max_w 内不碰右侧 CTA
            let (step_mins, min_mins, max_mins) = if is_break {
                (1_u32, 1_u32, 60_u32)
            } else {
                (5_u32, 5_u32, 120_u32)
            };
            let clock_right = upper.left() + clock_size.x;
            let zone_right_limit = upper.left() + left_max_w;
            let step_btn_sz = 20.0 * s;
            let step_gap = 4.0 * s;
            let step_lead = 8.0 * s;
            let horiz_w = step_btn_sz * 2.0 + step_gap;
            let (minus_rect, plus_rect) = if clock_right + step_lead + horiz_w <= zone_right_limit {
                let gx = clock_right + step_lead;
                (
                    Rect::from_center_size(
                        Pos2::new(gx + step_btn_sz * 0.5, clock_cy),
                        Vec2::splat(step_btn_sz),
                    ),
                    Rect::from_center_size(
                        Pos2::new(gx + step_btn_sz + step_gap + step_btn_sz * 0.5, clock_cy),
                        Vec2::splat(step_btn_sz),
                    ),
                )
            } else if clock_right + 4.0 * s + horiz_w <= zone_right_limit {
                let gx = zone_right_limit - horiz_w;
                (
                    Rect::from_center_size(
                        Pos2::new(gx + step_btn_sz * 0.5, clock_cy),
                        Vec2::splat(step_btn_sz),
                    ),
                    Rect::from_center_size(
                        Pos2::new(gx + step_btn_sz + step_gap + step_btn_sz * 0.5, clock_cy),
                        Vec2::splat(step_btn_sz),
                    ),
                )
            } else {
                let col_w = 20.0 * s;
                let col_h = 16.0 * s;
                let vgap = 3.0 * s;
                let gx = (clock_right + 4.0 * s)
                    .min(zone_right_limit - col_w)
                    .max(upper.left());
                (
                    Rect::from_center_size(
                        Pos2::new(gx + col_w * 0.5, clock_cy + (col_h + vgap) * 0.5),
                        Vec2::new(col_w, col_h),
                    ),
                    Rect::from_center_size(
                        Pos2::new(gx + col_w * 0.5, clock_cy - (col_h + vgap) * 0.5),
                        Vec2::new(col_w, col_h),
                    ),
                )
            };

            let clock_text_rect = Rect::from_min_max(
                Pos2::new(
                    upper.left(),
                    (clock_cy - 17.0 * s).max(upper.top() + 30.0 * s),
                ),
                Pos2::new(
                    clock_right.min(zone_right_limit),
                    (clock_cy + 17.0 * s).min(upper.bottom() - 2.0 * s),
                ),
            );
            let clock_hit = clock_text_rect.union(minus_rect).union(plus_rect);
            let clock_resp = ui.interact(
                clock_hit,
                ui.id().with("peeko_focus_clock_hit"),
                Sense::hover(),
            );
            let clock_hovered = clock_resp.hovered() || ui.rect_contains_pointer(clock_hit);

            if clock_hovered {
                super::mark_panel_wheel_owned(ui.ctx());
                let wheel_y = ui.input(|i| {
                    if i.raw_scroll_delta.y.abs() > 0.5 {
                        i.raw_scroll_delta.y
                    } else {
                        i.smooth_scroll_delta.y
                    }
                });
                if wheel_y.abs() > 0.5 {
                    let next = if wheel_y > 0.0 {
                        total_mins.saturating_add(step_mins).clamp(min_mins, max_mins)
                    } else {
                        total_mins.saturating_sub(step_mins).clamp(min_mins, max_mins)
                    };
                    if next != total_mins {
                        out.commands.push(StageCommand::SetFocusDuration {
                            is_break,
                            mins: next,
                        });
                    }
                }

                let can_dec = total_mins > min_mins;
                let can_inc = total_mins < max_mins;
                for (id_tag, glyph, rect, enabled, a11y_label, delta) in [
                    (
                        "peeko_focus_step_minus",
                        "−",
                        minus_rect,
                        can_dec,
                        if is_break {
                            "减少休息时长"
                        } else {
                            "减少专注时长"
                        },
                        -(step_mins as i32),
                    ),
                    (
                        "peeko_focus_step_plus",
                        "+",
                        plus_rect,
                        can_inc,
                        if is_break {
                            "增加休息时长"
                        } else {
                            "增加专注时长"
                        },
                        step_mins as i32,
                    ),
                ] {
                    let resp = ui.interact(rect, ui.id().with(id_tag), Sense::click());
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled() && enabled,
                            a11y_label,
                        )
                    });
                    let resp = if enabled {
                        resp.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        resp
                    };
                    if ui.is_rect_visible(rect) {
                        let draw = if enabled && resp.is_pointer_button_down_on() {
                            rect.shrink(0.45 * s)
                        } else {
                            rect
                        };
                        let hovered = enabled && (resp.hovered() || resp.has_focus());
                        let bg = if hovered {
                            theme.pause_hover
                        } else {
                            theme.pause_bg
                        };
                        let fg = if enabled {
                            theme.pause_ink
                        } else {
                            theme.muted
                        };
                        let radius = draw.height() * 0.5;
                        let btn_painter = ui.painter().with_clip_rect(draw);
                        btn_painter.rect_filled(draw, radius, bg);
                        let g = btn_painter.layout_no_wrap(
                            glyph.to_owned(),
                            tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                            fg,
                        );
                        paint_crisp_galley(
                            &btn_painter,
                            Pos2::new(
                                draw.center().x - g.mesh_bounds.center().x,
                                draw.center().y - g.mesh_bounds.center().y,
                            ),
                            g,
                            fg,
                        );
                    }
                    if enabled && resp.clicked() {
                        let next = (total_mins as i32 + delta)
                            .clamp(min_mins as i32, max_mins as i32)
                            as u32;
                        if next != total_mins {
                            out.commands.push(StageCommand::SetFocusDuration {
                                is_break,
                                mins: next,
                            });
                        }
                    }
                }
            }
        }

        let cta_h = 33.0 * s;
        if idle {
            // 空闲态：顶部极简「专注 | 休息」文字标签 + 底部暖珊瑚实心大胶囊
            let cta_rect = Rect::from_min_size(
                Pos2::new(upper.right() - right_w, upper.top() + 36.5 * s),
                Vec2::new(right_w, cta_h),
            );
            let tab_cy = status_cy;
            let focus_g = painter.layout_no_wrap(
                "专注".to_owned(),
                tfont_w(
                    Surface::Panel,
                    TypeRole::Headline,
                    if !is_break { Weight::Bold } else { Weight::Medium },
                    s,
                ),
                theme.primary,
            );
            let break_g = painter.layout_no_wrap(
                "休息".to_owned(),
                tfont_w(
                    Surface::Panel,
                    TypeRole::Headline,
                    if is_break { Weight::Bold } else { Weight::Medium },
                    s,
                ),
                theme.primary,
            );
            let tab_gap = 24.0 * s;
            let pair_w = focus_g.size().x + tab_gap + break_g.size().x;
            let pair_left = cta_rect.center().x - pair_w * 0.5;
            let tab_xs = [
                (false, "专注", pair_left, focus_g.size().x),
                (true, "休息", pair_left + focus_g.size().x + tab_gap, break_g.size().x),
            ];
            for (select_break, label, tx, tw) in tab_xs {
                let selected = is_break == select_break;
                let hit = Rect::from_center_size(
                    Pos2::new(tx + tw * 0.5, tab_cy),
                    Vec2::new(tw + 14.0 * s, 22.0 * s),
                );
                let resp = ui
                    .interact(hit, ui.id().with(("peeko_focus_mode", select_break)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        selected,
                        label,
                    )
                });
                let ink = if selected || resp.hovered() || resp.has_focus() {
                    theme.primary
                } else {
                    theme.secondary
                };
                let g = painter.layout_no_wrap(
                    label.to_owned(),
                    tfont_w(
                        Surface::Panel,
                        TypeRole::Headline,
                        if selected { Weight::Bold } else { Weight::Medium },
                        s,
                    ),
                    ink,
                );
                paint_crisp_galley(
                    &painter,
                    Pos2::new(tx, tab_cy - g.mesh_bounds.center().y),
                    g,
                    ink,
                );
                if selected {
                    let bar = Rect::from_min_size(
                        Pos2::new(tx, tab_cy + 10.0 * s),
                        Vec2::new(tw, 2.0 * s),
                    );
                    painter.rect_filled(bar, 1.0 * s, theme.accent);
                }
                if resp.clicked() {
                    self.focus_break_selected = select_break;
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(idle_mode_id, select_break));
                    ui.ctx().request_repaint();
                }
            }

            let cta_label = if is_break { "开始休息" } else { "开始专注" };
            if paint_focus_pill_button(
                ui,
                cta_rect,
                "peeko_focus_primary",
                cta_label,
                theme.main_bg,
                theme.main_hover,
                None,
                theme.main_ink,
                Weight::Bold,
                0.0,
                s,
            )
            .clicked()
            {
                out.commands.push(if is_break {
                    StageCommand::StartBreak(body.settings.focus_break_mins)
                } else {
                    StageCommand::StartFocus(body.settings.focus_default_mins)
                });
            }
        } else {
            // 运行 / 暂停态：柔和描边胶囊「暂停 / 继续」 + 下方紧凑「结束本轮」文字按钮
            let cta_rect = Rect::from_min_size(
                Pos2::new(upper.right() - right_w, upper.top() + 19.0 * s),
                Vec2::new(right_w, cta_h),
            );
            let pause_t = ui.ctx().animate_bool_with_time(
                ui.id().with("peeko_focus_action_pause"),
                running,
                if body.settings.paw_reduce_motion {
                    0.0
                } else {
                    0.14
                },
            );
            if (pause_t - if running { 1.0 } else { 0.0 }).abs() > 0.005 {
                out.animating = true;
            }
            let primary_label = if running { "暂停" } else { "继续" };
            if paint_focus_pill_button(
                ui,
                cta_rect,
                "peeko_focus_primary",
                primary_label,
                theme.pause_bg,
                theme.pause_hover,
                Some(theme.pause_border),
                theme.pause_ink,
                Weight::Medium,
                pause_t,
                s,
            )
            .clicked()
            {
                out.commands.push(StageCommand::ToggleFocusPause);
            }

            let stop_rect = Rect::from_center_size(
                Pos2::new(cta_rect.center().x, cta_rect.bottom() + 14.0 * s),
                Vec2::new(76.0 * s, 20.0 * s),
            );
            let stop_resp = ui
                .interact(stop_rect, ui.id().with("peeko_focus_stop"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            stop_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "结束本轮")
            });
            let stop_ink = if stop_resp.hovered() || stop_resp.has_focus() {
                theme.coral
            } else {
                theme.secondary
            };
            let stop_g = painter.layout_no_wrap(
                "结束本轮".to_owned(),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                stop_ink,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(
                    stop_rect.center().x - stop_g.size().x * 0.5,
                    stop_rect.center().y - stop_g.mesh_bounds.center().y,
                ),
                stop_g,
                stop_ink,
            );
            if stop_resp.clicked() {
                out.commands.push(StageCommand::StopFocus);
            }
        }

        // ==================== 底部全宽分段进度条 + 左右脚标 ====================
        let bar_h = 5.0 * s;
        let bar_rect = Rect::from_min_size(
            Pos2::new(footer.left(), footer.top() + 3.0 * s),
            Vec2::new(footer.width(), bar_h),
        );
        let bar_r = bar_h * 0.5;
        painter.rect_filled(bar_rect, bar_r, theme.track);
        let fill_ratio = progress.clamp(0.0, 1.0);
        if fill_ratio > 0.002 {
            let fill_w = (bar_rect.width() * fill_ratio)
                .max(bar_h)
                .min(bar_rect.width());
            painter.rect_filled(
                Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_h)),
                bar_r,
                theme.accent,
            );
        }
        for tick in [0.25_f32, 0.50, 0.75] {
            let tx = bar_rect.left() + bar_rect.width() * tick;
            let tick_col = if !idle && fill_ratio >= tick {
                mix_rgb(theme.accent, skin.surface, 0.52)
            } else {
                theme.track_tick
            };
            painter.line_segment(
                [
                    Pos2::new(tx, bar_rect.top() + 0.3 * s),
                    Pos2::new(tx, bar_rect.bottom() - 0.3 * s),
                ],
                Stroke::new((1.0 * s).max(1.0), tick_col),
            );
        }

        let cap_cy = bar_rect.bottom() + 12.0 * s;
        let total_text = format!("共 {total_mins} 分钟");
        let right_g = painter.layout_no_wrap(
            total_text,
            tfont(Surface::Panel, TypeRole::Footnote, s),
            theme.muted,
        );
        let right_x = footer.right() - right_g.size().x;
        paint_crisp_galley(
            &painter,
            Pos2::new(right_x, cap_cy - right_g.mesh_bounds.center().y),
            right_g,
            theme.muted,
        );

        if idle {
            // 空闲态左下角快捷时长预设条：专注 25/45/60 分，休息 5/10/15 分
            let presets: [u32; 3] = if is_break { [5, 10, 15] } else { [25, 45, 60] };
            let preset_max_right = right_x - 8.0 * s;
            let chip_h = 17.0 * s;
            let pad_x = 5.5 * s;
            let chip_gap = 4.0 * s;
            let active_bg = mix_rgb(skin.surface, theme.accent, 0.14);
            let active_hover_bg = mix_rgb(skin.surface, theme.accent, 0.20);
            let active_ink = ensure_contrast_over(
                ensure_contrast_over(theme.accent, active_bg, 4.5),
                active_hover_bg,
                4.5,
            );
            let inactive_hover_bg = mix_rgb(
                skin.surface,
                theme.primary,
                if skin.is_dark { 0.08 } else { 0.06 },
            );
            let mut chip_x = footer.left();
            for preset_mins in presets {
                let active = total_mins == preset_mins;
                let label = format!("{preset_mins}分");
                let font = tfont_w(
                    Surface::Panel,
                    TypeRole::Footnote,
                    if active {
                        Weight::Bold
                    } else {
                        Weight::Regular
                    },
                    s,
                );
                let measured = painter.layout_no_wrap(label.clone(), font.clone(), theme.muted);
                let chip_w = measured.size().x + pad_x * 2.0;
                if chip_x + chip_w > preset_max_right {
                    break;
                }
                let chip_rect = Rect::from_min_size(
                    Pos2::new(chip_x, cap_cy - chip_h * 0.5),
                    Vec2::new(chip_w, chip_h),
                );
                let resp = ui
                    .interact(
                        chip_rect,
                        ui.id().with(("peeko_focus_preset", is_break, preset_mins)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        active,
                        label.as_str(),
                    )
                });
                let hovered = resp.hovered() || resp.has_focus();
                if ui.is_rect_visible(chip_rect) {
                    let draw = if resp.is_pointer_button_down_on() {
                        chip_rect.shrink(0.35 * s)
                    } else {
                        chip_rect
                    };
                    if active {
                        painter.rect_filled(
                            draw,
                            draw.height() * 0.5,
                            if hovered { active_hover_bg } else { active_bg },
                        );
                    } else if hovered {
                        painter.rect_filled(draw, draw.height() * 0.5, inactive_hover_bg);
                    }
                    let ink = if active {
                        active_ink
                    } else if hovered {
                        theme.primary
                    } else {
                        theme.muted
                    };
                    let g = painter.layout_no_wrap(label, font, ink);
                    paint_crisp_galley(
                        &painter.with_clip_rect(draw),
                        Pos2::new(
                            draw.center().x - g.size().x * 0.5,
                            cap_cy - g.mesh_bounds.center().y,
                        ),
                        g,
                        ink,
                    );
                }
                if resp.clicked() {
                    out.commands.push(StageCommand::SetFocusDuration {
                        is_break,
                        mins: preset_mins,
                    });
                }
                chip_x += chip_w + chip_gap;
            }
        } else {
            let left_text = if is_break {
                format!("已休息 {elapsed_mins} 分钟")
            } else {
                format!("已专注 {elapsed_mins} 分钟")
            };
            let left_max = (right_x - footer.left() - 8.0 * s).max(40.0 * s);
            let left_g = fit_single_line(
                ui,
                &left_text,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                theme.muted,
                left_max,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(footer.left(), cap_cy - left_g.mesh_bounds.center().y),
                left_g,
                theme.muted,
            );
        }
    }

    pub(super) fn render_tab_sedentary(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let theme = sedentary_page_theme(body.settings.desktop_skin, skin);
        let enabled = body.settings.sedentary_enabled;
        let interval_mins = body.settings.sedentary_mins.max(1);
        let interval_secs = f64::from(interval_mins) * 60.0;
        let elapsed_secs = body.sedentary_secs.max(0.0);
        let has_active_sedentary_reminder =
            active_valid_reminders(body.daily, body.now.timestamp())
                .iter()
                .any(|r| r.kind == PersistedReminderKind::Sedentary);
        let overdue = enabled && (elapsed_secs >= interval_secs || has_active_sedentary_reminder);
        let rem_secs = (interval_secs - elapsed_secs).max(0.0);
        let rem_mins = (rem_secs / 60.0).ceil().max(1.0) as u32;
        let sat_mins = (elapsed_secs / 60.0).floor().max(f64::from(interval_mins)) as u32;
        let eta_hhmm = (body.now + chrono::Duration::seconds(rem_secs.round() as i64))
            .format("%H:%M")
            .to_string();

        let (layout, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 112.0 * s),
            Sense::hover(),
        );
        let upper = Rect::from_min_max(
            layout.min,
            Pos2::new(layout.right(), layout.top() + 84.0 * s),
        );
        let footer = Rect::from_min_max(
            Pos2::new(layout.left(), upper.bottom()),
            layout.max,
        );
        let painter = ui.painter().clone();

        // ==================== 上半主区：左（简笔画座椅） | 中（双行信息层级） | 右（我已起身胶囊） ====================
        let chair_zone_w = 54.0 * s;
        let chair_center = Pos2::new(upper.left() + chair_zone_w * 0.48, upper.center().y - 1.0 * s);
        let chair_ink = if !enabled {
            theme.chair_disabled
        } else if overdue {
            theme.chair_overdue
        } else {
            theme.chair_normal
        };
        paint_sedentary_line_chair(&painter, chair_center, 48.0 * s, chair_ink);

        let btn_w = (108.0 * s).min((upper.width() * 0.36).max(88.0 * s));
        let btn_h = 30.5 * s;
        let btn_rect = Rect::from_min_size(
            Pos2::new(upper.right() - btn_w, upper.center().y - btn_h * 0.5),
            Vec2::new(btn_w, btn_h),
        );

        let mid_left = upper.left() + chair_zone_w + 4.0 * s;
        let mid_right = btn_rect.left() - 10.0 * s;
        let mid_w = (mid_right - mid_left).max(80.0 * s);
        let top_cy = upper.top() + 31.0 * s;
        let sub_cy = upper.top() + 58.0 * s;

        if !enabled {
            let title_g = fit_single_line(
                ui,
                "提醒已暂停",
                tfont_w(Surface::Panel, TypeRole::Title1, Weight::Bold, s),
                theme.primary,
                mid_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_left, top_cy - title_g.mesh_bounds.center().y),
                title_g,
                theme.primary,
            );
            let sub_g = fit_single_line(
                ui,
                "开启下方开关后开始计时",
                tfont(Surface::Panel, TypeRole::Footnote, s),
                theme.muted,
                mid_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_left, sub_cy - sub_g.mesh_bounds.center().y),
                sub_g,
                theme.muted,
            );
        } else if overdue {
            let title_g = fit_single_line(
                ui,
                "该起身了",
                tfont_w(Surface::Panel, TypeRole::Title1, Weight::Bold, s * 1.15),
                theme.primary,
                mid_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_left, top_cy - title_g.mesh_bounds.center().y),
                title_g,
                theme.primary,
            );
            let sub_text = format!("您已久坐 {sat_mins} 分钟");
            let sub_g = fit_single_line(
                ui,
                &sub_text,
                tfont(Surface::Panel, TypeRole::Callout, s),
                theme.muted,
                mid_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_left, sub_cy - sub_g.mesh_bounds.center().y),
                sub_g,
                theme.muted,
            );
        } else {
            let num_text = rem_mins.to_string();
            let num_g = painter.layout_no_wrap(
                num_text,
                tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, s),
                theme.primary,
            );
            let unit_g = painter.layout_no_wrap(
                "分钟后".to_owned(),
                tfont_w(Surface::Panel, TypeRole::Title2, Weight::Medium, s),
                theme.primary,
            );
            let num_y = top_cy - num_g.mesh_bounds.center().y;
            let baseline_y = num_y + num_g.mesh_bounds.max.y;
            let unit_y = baseline_y - unit_g.mesh_bounds.max.y;
            let unit_x = mid_left + num_g.size().x + 4.5 * s;
            let mid_clip = Rect::from_min_max(
                Pos2::new(mid_left, upper.top()),
                Pos2::new(mid_right, upper.bottom()),
            );
            let clipped = painter.with_clip_rect(mid_clip);
            paint_crisp_galley(&clipped, Pos2::new(mid_left, num_y), num_g, theme.primary);
            paint_crisp_galley(&clipped, Pos2::new(unit_x, unit_y), unit_g, theme.primary);

            let eta_text = format!("预计 {eta_hhmm} 提醒");
            let eta_g = fit_single_line(
                ui,
                &eta_text,
                tfont(Surface::Panel, TypeRole::Callout, s),
                theme.muted,
                mid_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_left, sub_cy - eta_g.mesh_bounds.center().y),
                eta_g,
                theme.muted,
            );
        }

        // 右侧「我已起身」胶囊按钮（常态描边胶囊；超时态亮薄荷绿实心胶囊零描边）
        let stand_resp = ui
            .interact(
                btn_rect,
                ui.id().with("peeko_sedentary_record"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        stand_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "我已起身")
        });
        if ui.is_rect_visible(btn_rect) {
            let draw = if stand_resp.is_pointer_button_down_on() {
                btn_rect.shrink(0.45 * s)
            } else {
                btn_rect
            };
            let radius = draw.height() * 0.5;
            let hovered = stand_resp.hovered() || stand_resp.has_focus();
            let btn_painter = ui.painter().with_clip_rect(draw);
            let label_ink = if overdue {
                let fill = if hovered {
                    theme.due_hover
                } else {
                    theme.due_bg
                };
                btn_painter.rect_filled(draw, radius, fill);
                theme.due_ink
            } else {
                if hovered {
                    btn_painter.rect_filled(draw, radius, theme.normal_btn_hover);
                }
                btn_painter.rect_stroke(
                    draw,
                    radius,
                    Stroke::new((1.0 * s).max(1.0), theme.normal_btn_border),
                    StrokeKind::Inside,
                );
                theme.normal_btn_ink
            };
            let label_g = fit_single_line(
                ui,
                "我已起身",
                tfont_w(
                    Surface::Panel,
                    TypeRole::Headline,
                    if overdue { Weight::Bold } else { Weight::Medium },
                    s,
                ),
                label_ink,
                (draw.width() - 14.0 * s).max(24.0 * s),
            );
            paint_crisp_galley(
                &btn_painter,
                Pos2::new(
                    draw.center().x - label_g.size().x * 0.5,
                    draw.center().y - label_g.mesh_bounds.center().y,
                ),
                label_g,
                label_ink,
            );
        }
        if stand_resp.clicked() {
            out.commands.push(StageCommand::RecordSedentaryStand);
        }

        // ==================== 底部分隔细线 + 紧凑页脚栏 ====================
        painter.hline(
            footer.x_range(),
            footer.top() + 1.0 * s,
            Stroke::new(1.0_f32, theme.divider),
        );
        let foot_cy = footer.top() + 16.5 * s;

        // 脚栏右侧（自右向左）：薄荷绿胶囊开关 + 「铃铛 每 XX 分钟 ›」设置入口
        let sw_size = Vec2::new(32.0 * s, 17.0 * s);
        let sw_rect = Rect::from_min_size(
            Pos2::new(footer.right() - sw_size.x, foot_cy - sw_size.y * 0.5),
            sw_size,
        );
        if paint_sedentary_toggle_switch(
            ui,
            sw_rect,
            "peeko_sedentary_toggle_switch",
            enabled,
            body.settings.paw_reduce_motion,
            theme.switch_off,
            theme.switch_on,
            theme.switch_knob_off,
            theme.switch_knob_on,
            s,
            &mut out.animating,
        )
        .clicked()
        {
            out.commands
                .push(StageCommand::SetSedentaryEnabled(!enabled));
        }

        let interval_text = format!("每 {interval_mins} 分钟 ›");
        let interval_measure = painter.layout_no_wrap(
            interval_text.clone(),
            tfont(Surface::Panel, TypeRole::Callout, s),
            theme.secondary,
        );
        let bell_size = 11.5 * s;
        let bell_gap = 4.5 * s;
        let settings_w = bell_size + bell_gap + interval_measure.size().x;
        let settings_right = sw_rect.left() - 10.0 * s;
        let settings_rect = Rect::from_min_size(
            Pos2::new(settings_right - settings_w, foot_cy - 11.0 * s),
            Vec2::new(settings_w, 22.0 * s),
        );
        let settings_resp = ui
            .interact(
                settings_rect,
                ui.id().with("peeko_sedentary_interval_settings"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        settings_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "提醒设置")
        });
        let settings_ink = if settings_resp.hovered() || settings_resp.has_focus() {
            theme.primary
        } else {
            theme.secondary
        };
        paint_bell_outline_glyph(
            &painter,
            Pos2::new(settings_rect.left() + bell_size * 0.5, foot_cy),
            bell_size,
            settings_ink,
        );
        let interval_g = painter.layout_no_wrap(
            interval_text,
            tfont(Surface::Panel, TypeRole::Callout, s),
            settings_ink,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(
                settings_rect.left() + bell_size + bell_gap,
                foot_cy - interval_g.mesh_bounds.center().y,
            ),
            interval_g,
            settings_ink,
        );
        if settings_resp.clicked() {
            out.commands.push(StageCommand::OpenSettingsSection(
                crate::ui::settings_view::SettingsSection::Sedentary,
            ));
        }

        // 脚栏左侧：「今日起身 N 次」（刚记录时附带轻量「撤销」）
        let left_limit = (settings_rect.left() - footer.left() - 8.0 * s).max(60.0 * s);
        let mut count_job = LayoutJob::default();
        count_job.wrap.max_rows = 1;
        count_job.wrap.max_width = left_limit;
        let breaks_str = body.daily.stretch_breaks.to_string();
        for (text, ink, font_id) in [
            (
                "今日起身 ",
                theme.secondary,
                tfont(Surface::Panel, TypeRole::Callout, s),
            ),
            (
                breaks_str.as_str(),
                theme.primary,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            ),
            (
                " 次",
                theme.secondary,
                tfont(Surface::Panel, TypeRole::Callout, s),
            ),
        ] {
            count_job.append(
                text,
                0.0,
                TextFormat {
                    font_id,
                    color: ink,
                    ..Default::default()
                },
            );
        }
        let count_galley = ui.ctx().fonts(|fonts| fonts.layout_job(count_job));
        let count_right = footer.left() + count_galley.size().x;
        paint_crisp_galley(
            &painter,
            Pos2::new(footer.left(), foot_cy - count_galley.mesh_bounds.center().y),
            count_galley,
            theme.secondary,
        );

        if self.sedentary_stand_recorded && count_right + 34.0 * s < settings_rect.left() {
            let undo_rect = Rect::from_min_size(
                Pos2::new(count_right + 8.0 * s, foot_cy - 9.5 * s),
                Vec2::new(28.0 * s, 19.0 * s),
            );
            let undo_resp = ui
                .interact(
                    undo_rect,
                    ui.id().with("peeko_sedentary_undo"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            undo_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "撤销")
            });
            let undo_ink = if undo_resp.hovered() || undo_resp.has_focus() {
                theme.primary
            } else {
                theme.accent
            };
            let undo_g = painter.layout_no_wrap(
                "撤销".to_owned(),
                tfont(Surface::Panel, TypeRole::Footnote, s),
                undo_ink,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(
                    undo_rect.center().x - undo_g.size().x * 0.5,
                    foot_cy - undo_g.mesh_bounds.center().y,
                ),
                undo_g,
                undo_ink,
            );
            if undo_resp.clicked() {
                out.commands.push(StageCommand::UndoSedentaryStand);
            }
        }
    }

    pub(super) fn render_tab_care(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = page_domain_colors(PawTab::Care, &skin);
        let today = body.now.date_naive();
        let food = &body.settings.food;
        let (remaining_g, remaining_days) = food.remaining_grams_and_days(today);
        let low_food = remaining_g == 0 || remaining_days <= food.warn_days_left;
        let num_col = if low_food {
            dom.warn_accent
        } else {
            skin.text_primary
        };
        let meter_col = if low_food {
            dom.warn_accent
        } else {
            dom.accent
        };

        let mut tasks: Vec<_> = body
            .settings
            .care_tasks
            .iter()
            .filter(|task| task.enabled)
            .collect();
        tasks.sort_by_key(|task| task.days_remaining(today));

        let total_w = ui.available_width();
        let gap = 8.0 * s;
        let left_w = (132.0 * s).min((total_w * 0.40).max(110.0 * s));
        let right_w = (total_w - left_w - gap).max(120.0 * s);
        let ideal_h = if tasks.len() <= 3 {
            96.0 * s
        } else {
            104.0 * s
        };
        let avail_h = ui.available_height();
        let col_h = if avail_h.is_finite() && avail_h > 64.0 * s {
            ideal_h.min(avail_h)
        } else {
            ideal_h
        };

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // 左栏：口粮天数大字 + 状态胶囊（0g 强制「已吃完」）+ 细进度条 + 品牌克数 + [拆新粮][去设置]
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, col_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    ui.spacing_mut().item_spacing.y = 3.2 * s;

                    let (tag, tag_fg, tag_bg) = if remaining_g == 0 {
                        (
                            "已吃完",
                            ensure_contrast_over(dom.warn_accent, dom.chip_bg, 4.5),
                            dom.chip_bg,
                        )
                    } else if remaining_days <= food.warn_days_left {
                        (
                            "建议补粮",
                            ensure_contrast_over(dom.warn_accent, dom.chip_bg, 4.5),
                            dom.chip_bg,
                        )
                    } else if !food.enabled {
                        ("免提醒", skin.text_secondary, dom.chip_bg)
                    } else {
                        ("余粮充足", dom.accent_pill_fg, dom.accent_pill_bg)
                    };

                    split_row(
                        ui,
                        30.0 * s,
                        |ui| {
                            let g_num = ui.painter().layout_no_wrap(
                                remaining_days.to_string(),
                                tfont(Surface::Panel, TypeRole::Display, s),
                                num_col,
                            );
                            let g_unit = ui.painter().layout_no_wrap(
                                "天口粮".to_owned(),
                                display_unit_font(Surface::Panel, s),
                                skin.text_secondary,
                            );
                            let avail = ui.available_width().max(24.0 * s);
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(avail, 30.0 * s), Sense::hover());
                            let ny = r.center().y - g_num.mesh_bounds.center().y;
                            let baseline_y = ny + g_num.mesh_bounds.max.y;
                            let uy = (baseline_y - g_unit.mesh_bounds.max.y).max(r.top());
                            let ux = r.left() + g_num.size().x + 2.0 * s;
                            paint_crisp_galley(
                                &ui.painter().with_clip_rect(r),
                                Pos2::new(r.left(), ny),
                                g_num,
                                num_col,
                            );
                            if ux < r.right() - 4.0 * s {
                                paint_crisp_galley(
                                    &ui.painter().with_clip_rect(r),
                                    Pos2::new(ux, uy),
                                    g_unit,
                                    skin.text_secondary,
                                );
                            }
                        },
                        |ui| {
                            let tg = ui.painter().layout_no_wrap(
                                tag.to_owned(),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                tag_fg,
                            );
                            let th = 18.0 * s;
                            let tw = tg.size().x + 9.0 * s;
                            let (tr, _) =
                                ui.allocate_exact_size(Vec2::new(tw, th), Sense::hover());
                            ui.painter().rect_filled(tr, th * 0.5, tag_bg);
                            paint_crisp_galley(
                                &ui.painter().with_clip_rect(tr),
                                tr.center() - tg.size() * 0.5,
                                tg,
                                tag_fg,
                            );
                        },
                    );

                    let food_ratio = remaining_g as f32 / food.bag_grams.max(1) as f32;
                    let (bar_r, _) =
                        ui.allocate_exact_size(Vec2::new(left_w, 5.5 * s), Sense::hover());
                    paint_thin_bar(ui.painter(), bar_r, food_ratio, dom.ring_track, meter_col, s);

                    let brand = if food.brand_note.trim().is_empty() {
                        "进宝口粮"
                    } else {
                        food.brand_note.trim()
                    };
                    let note_g = fit_single_line(
                        ui,
                        &format!("{brand} · 剩 {remaining_g}g"),
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        skin.text_muted,
                        left_w,
                    );
                    let (nr, _) =
                        ui.allocate_exact_size(Vec2::new(left_w, 14.5 * s), Sense::hover());
                    paint_crisp_galley(
                        &ui.painter().with_clip_rect(nr),
                        Pos2::new(nr.left(), nr.center().y - note_g.size().y * 0.5),
                        note_g,
                        skin.text_muted,
                    );

                    let btn_h = 24.0 * s;
                    let used = 30.0 * s + 5.5 * s + 14.5 * s + 3.2 * s * 3.0;
                    ui.add_space((col_h - used - btn_h - 1.5 * s).max(1.5 * s));

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.5 * s;
                        let half_w = ((left_w - 4.5 * s) * 0.5).max(46.0 * s);
                        if paint_capsule_label_btn(
                            ui,
                            "拆新粮",
                            Vec2::new(half_w, btn_h),
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            TypeRole::Callout,
                            Weight::Medium,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::ResetFoodBag);
                        }
                        if paint_capsule_label_btn(
                            ui,
                            "去设置",
                            Vec2::new(half_w, btn_h),
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            TypeRole::Callout,
                            Weight::Regular,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::PetCare));
                        }
                    });
                },
            );

            // 右栏：#161618 圆角内卡 + 可滚动护理列表
            let (right_rect, _) =
                ui.allocate_exact_size(Vec2::new(right_w, col_h), Sense::hover());
            ui.painter().rect_filled(right_rect, 11.0 * s, dom.card_bg);

            if tasks.is_empty() {
                paint_paw_icon(
                    ui.painter(),
                    Pos2::new(right_rect.center().x, right_rect.center().y - 10.0 * s),
                    22.0 * s,
                    dom.accent,
                );
                let eg = fit_single_line(
                    ui,
                    "护理日程一切妥当",
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    skin.text_muted,
                    right_rect.width() - 12.0 * s,
                );
                paint_crisp_galley(
                    &ui.painter().with_clip_rect(right_rect),
                    Pos2::new(
                        right_rect.center().x - eg.size().x * 0.5,
                        right_rect.center().y + 7.5 * s,
                    ),
                    eg,
                    skin.text_muted,
                );
            } else {
                let inner_rect = right_rect.shrink2(Vec2::new(6.5 * s, 5.0 * s));
                let mut card_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let inner_clip = inner_rect.intersect(ui.clip_rect());
                card_ui.set_clip_rect(inner_clip);
                card_ui.spacing_mut().scroll.bar_width = 2.6 * s;

                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt("peeko_care_right_list")
                    .max_height(inner_rect.height())
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(&mut card_ui, |ui| {
                        ui.set_width(inner_rect.width());
                        ui.spacing_mut().item_spacing.y = 2.0 * s;

                        for task in tasks {
                            let remaining = task.days_remaining(today);
                            let (status, status_col) = if remaining <= 0 {
                                ("到期".to_owned(), dom.warn_accent)
                            } else {
                                (format!("{remaining}天后"), skin.text_muted)
                            };
                            ui.push_id(&task.id, |ui| {
                                split_row(
                                    ui,
                                    22.0 * s,
                                    |ui| {
                                        let avail = ui.available_width().max(24.0 * s);
                                        let tg = fit_single_line(
                                            ui,
                                            &task.title,
                                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                                            skin.text_primary,
                                            avail,
                                        );
                                        let (tr, _) = ui.allocate_exact_size(
                                            Vec2::new(avail, 22.0 * s),
                                            Sense::hover(),
                                        );
                                        if ui.is_rect_visible(tr) {
                                            paint_crisp_galley(
                                                &ui.painter().with_clip_rect(tr),
                                                Pos2::new(
                                                    tr.left(),
                                                    tr.center().y - tg.size().y * 0.5,
                                                ),
                                                tg,
                                                skin.text_primary,
                                            );
                                        }
                                    },
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.5 * s;
                                        if paint_auto_capsule_btn(
                                            ui,
                                            "已做",
                                            18.5 * s,
                                            6.8 * s,
                                            dom.chip_bg,
                                            dom.chip_hover,
                                            skin.text_primary,
                                            TypeRole::Caption,
                                            Weight::Medium,
                                            s,
                                        )
                                        .clicked()
                                        {
                                            out.commands
                                                .push(StageCommand::MarkCareDone(task.id.clone()));
                                        }
                                        let sg = ui.painter().layout_no_wrap(
                                            status,
                                            tfont(Surface::Panel, TypeRole::Caption, s),
                                            status_col,
                                        );
                                        let (sr, _) = ui.allocate_exact_size(
                                            Vec2::new(sg.size().x + 2.0 * s, 18.5 * s),
                                            Sense::hover(),
                                        );
                                        if ui.is_rect_visible(sr) {
                                            paint_crisp_galley(
                                                &ui.painter().with_clip_rect(sr),
                                                Pos2::new(
                                                    sr.right() - sg.size().x,
                                                    sr.center().y - sg.size().y * 0.5,
                                                ),
                                                sg,
                                                status_col,
                                            );
                                        }
                                    },
                                );
                            });
                        }
                    });
                if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                    && ui.rect_contains_pointer(scroll_out.inner_rect)
                {
                    super::mark_panel_wheel_owned(ui.ctx());
                }
            }
        });
    }
}

#[cfg(test)]
mod daily_tab_tests {
    use super::*;
    use crate::config::DesktopSkinPreset;
    use chrono::TimeZone;

    fn collect_texts_and_rects(
        shapes: &[egui::epaint::ClippedShape],
    ) -> (Vec<(String, Rect)>, Vec<(Rect, Color32, Stroke)>) {
        fn visit(
            shape: &egui::Shape,
            texts: &mut Vec<(String, Rect)>,
            rects: &mut Vec<(Rect, Color32, Stroke)>,
        ) {
            match shape {
                egui::Shape::Text(t) => {
                    texts.push((
                        t.galley.text().to_owned(),
                        t.galley.mesh_bounds.translate(t.pos.to_vec2()),
                    ));
                }
                egui::Shape::Rect(r) => rects.push((r.rect, r.fill, r.stroke)),
                egui::Shape::Vec(children) => {
                    for child in children {
                        visit(child, texts, rects);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        let mut rects = Vec::new();
        for cs in shapes {
            visit(&cs.shape, &mut texts, &mut rects);
        }
        (texts, rects)
    }

    fn assert_opaque_inner_strokes(rects: &[(Rect, Color32, Stroke)]) {
        for &(rect, _, stroke) in rects {
            if stroke.width > 0.0 && rect.width() >= 22.0 && rect.width() < 360.0 {
                assert!(
                    stroke.width >= 0.99 && stroke.color.a() == 255,
                    "rect_stroke invariant violated: rect={rect:?} stroke={stroke:?}",
                );
            }
        }
    }

    #[test]
    fn focus_tab_idle_and_active_copy_commands_and_invariants() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 28, 0)
            .single()
            .unwrap();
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

        for width in [310.0_f32, 348.0] {
            for preset in [
                DesktopSkinPreset::ClassicBlack,
                DesktopSkinPreset::WarmPorcelain,
                DesktopSkinPreset::MistMica,
                DesktopSkinPreset::FluidCloud,
            ] {
                let ctx = egui::Context::default();
                crate::ui::theme::install_fonts_and_theme(&ctx);
                let settings = Settings {
                    desktop_skin: preset,
                    paw_reduce_motion: true,
                    focus_default_mins: 45,
                    focus_break_mins: 10,
                    ..Settings::default()
                };
                let mut daily = DailyState::default();
                let mut panel = PawPanelState::default();
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));

                let mut render_focus = |pomo: Pomodoro, events: Vec<egui::Event>| {
                    let mut used_h = 0.0_f32;
                    let mut cmds = Vec::new();
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events,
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
                                            pomo,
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
                                        let mut frame_out = PawFrameOutput::default();
                                        panel.render_tab_focus(ui, &body, &mut frame_out);
                                        cmds = frame_out.commands;
                                    });
                                    used_h = resp.response.rect.height();
                                });
                        },
                    );
                    (used_h, out.shapes, cmds)
                };

                // 1. 空闲态：不显示「已用」与「番茄专注」，CTA 实心按钮零描边；左下显示快捷时长预设
                let (used_h, shapes, _) = render_focus(Pomodoro::Idle, vec![]);
                assert!(used_h <= 113.0, "width={width} skin={preset:?} focus height {used_h}");
                let (labels, rects) = collect_texts_and_rects(&shapes);
                assert_opaque_inner_strokes(&rects);
                for forbidden in ["已用", "已专注", "番茄专注", "−", "+"] {
                    assert!(
                        !labels.iter().any(|(t, _)| t.contains(forbidden)),
                        "idle focus must not contain {forbidden:?}: {labels:?}"
                    );
                }
                for expected in [
                    "待开始",
                    "45:00",
                    "专注",
                    "休息",
                    "开始专注",
                    "共 45 分钟",
                    "25分",
                    "45分",
                    "60分",
                ] {
                    let r = labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let preset60_rect = labels.iter().find(|(t, _)| t == "60分").unwrap().1;
                let total_rect = labels.iter().find(|(t, _)| t == "共 45 分钟").unwrap().1;
                assert!(
                    preset60_rect.right() < total_rect.left(),
                    "presets must not overlap total duration at width={width}: {preset60_rect:?} vs {total_rect:?}"
                );
                let start_center = labels
                    .iter()
                    .find(|(t, _)| t == "开始专注")
                    .unwrap()
                    .1
                    .center();
                let start_rect = rects
                    .iter()
                    .find(|(rect, fill, _)| fill.a() == 255 && rect.contains(start_center))
                    .expect("开始专注 should have solid opaque CTA pill");
                assert_eq!(start_rect.2.width, 0.0, "开始专注 must have Stroke::NONE");
                let start_cta_rect = start_rect.0;

                // 点击「60分」预设应发出 SetFocusDuration { is_break: false, mins: 60 }
                let preset60_pos = preset60_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset60_pos),
                        egui::Event::PointerButton {
                            pos: preset60_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, preset60_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset60_pos),
                        egui::Event::PointerButton {
                            pos: preset60_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    preset60_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 60
                        }
                    )),
                    "clicking 60分 should emit SetFocusDuration(false, 60): {preset60_cmds:?}"
                );

                // 悬停大倒计时显现「−」「+」，点击 + (45->50) 与 − (45->40)，滚轮上滚 (45->50)
                let clock_rect = labels.iter().find(|(t, _)| t == "45:00").unwrap().1;
                let clock_center = clock_rect.center();
                let (hover_h, hover_shapes, _) =
                    render_focus(Pomodoro::Idle, vec![egui::Event::PointerMoved(clock_center)]);
                assert!(hover_h <= 113.0, "hovered idle focus height {hover_h}");
                let (hover_labels, hover_rects) = collect_texts_and_rects(&hover_shapes);
                assert_opaque_inner_strokes(&hover_rects);
                let minus_rect = hover_labels
                    .iter()
                    .find(|(t, _)| t == "−")
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("hovering clock should reveal −: {hover_labels:?}"));
                let plus_rect = hover_labels
                    .iter()
                    .find(|(t, _)| t == "+")
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("hovering clock should reveal +: {hover_labels:?}"));
                for (name, r) in [("−", minus_rect), ("+", plus_rect)] {
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "stepper {name:?} clipped at width={width}: {r:?}"
                    );
                    assert!(
                        r.right() < start_cta_rect.left(),
                        "stepper {name:?} must not overlap CTA at width={width}: {r:?} vs {start_cta_rect:?}"
                    );
                }

                let plus_pos = plus_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(plus_pos),
                        egui::Event::PointerButton {
                            pos: plus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, plus_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(plus_pos),
                        egui::Event::PointerButton {
                            pos: plus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    plus_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 50
                        }
                    )),
                    "clicking + should emit SetFocusDuration(false, 50): {plus_cmds:?}"
                );

                let minus_pos = minus_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(minus_pos),
                        egui::Event::PointerButton {
                            pos: minus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, minus_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(minus_pos),
                        egui::Event::PointerButton {
                            pos: minus_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    minus_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 40
                        }
                    )),
                    "clicking − should emit SetFocusDuration(false, 40): {minus_cmds:?}"
                );

                super::super::clear_panel_wheel_owned(&ctx);
                let (_, _, wheel_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(clock_center),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Line,
                            delta: Vec2::new(0.0, 1.0),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    super::super::is_panel_wheel_owned(&ctx),
                    "hovering clock with wheel should mark panel wheel owned"
                );
                assert!(
                    wheel_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: false,
                            mins: 50
                        }
                    )),
                    "scrolling up on clock should emit SetFocusDuration(false, 50): {wheel_cmds:?}"
                );

                // 切换「休息」标签、校验休息预设并点击「15分」与「开始休息」
                let break_tab_pos = labels.iter().find(|(t, _)| t == "休息").unwrap().1.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(break_tab_pos),
                        egui::Event::PointerButton {
                            pos: break_tab_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(break_tab_pos),
                        egui::Event::PointerButton {
                            pos: break_tab_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, break_idle_shapes, _) = render_focus(Pomodoro::Idle, vec![]);
                let (break_labels, break_rects) = collect_texts_and_rects(&break_idle_shapes);
                assert_opaque_inner_strokes(&break_rects);
                for expected in ["10:00", "开始休息", "共 10 分钟", "5分", "10分", "15分"] {
                    let r = break_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {break_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "break idle {expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let preset15_rect = break_labels.iter().find(|(t, _)| t == "15分").unwrap().1;
                let break_total_rect =
                    break_labels.iter().find(|(t, _)| t == "共 10 分钟").unwrap().1;
                assert!(
                    preset15_rect.right() < break_total_rect.left(),
                    "break presets must not overlap total duration at width={width}: {preset15_rect:?} vs {break_total_rect:?}"
                );
                let preset15_pos = preset15_rect.center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset15_pos),
                        egui::Event::PointerButton {
                            pos: preset15_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, preset15_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(preset15_pos),
                        egui::Event::PointerButton {
                            pos: preset15_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    preset15_cmds.iter().any(|c| matches!(
                        c,
                        StageCommand::SetFocusDuration {
                            is_break: true,
                            mins: 15
                        }
                    )),
                    "clicking 15分 should emit SetFocusDuration(true, 15): {preset15_cmds:?}"
                );

                let start_break_pos = break_labels
                    .iter()
                    .find(|(t, _)| t == "开始休息")
                    .unwrap()
                    .1
                    .center();
                let _ = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(start_break_pos),
                        egui::Event::PointerButton {
                            pos: start_break_pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                let (_, _, start_break_cmds) = render_focus(
                    Pomodoro::Idle,
                    vec![
                        egui::Event::PointerMoved(start_break_pos),
                        egui::Event::PointerButton {
                            pos: start_break_pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                assert!(
                    start_break_cmds
                        .iter()
                        .any(|c| matches!(c, StageCommand::StartBreak(10))),
                    "clicking 开始休息 should emit StartBreak(10): {start_break_cmds:?}"
                );

                // 2. 专注运行中（总 45 分钟，剩 30 分钟 -> 已专注 15 分钟），隐藏预设且时钟不可调
                let active = Pomodoro::Focusing {
                    total_secs: 45 * 60,
                    remaining: 30.0 * 60.0,
                };
                let (used_h, active_shapes, _) =
                    render_focus(active, vec![egui::Event::PointerMoved(clock_center)]);
                assert!(used_h <= 113.0, "active focus height {used_h}");
                let (active_labels, active_rects) = collect_texts_and_rects(&active_shapes);
                assert_opaque_inner_strokes(&active_rects);
                for forbidden in [
                    "番茄专注",
                    "已用",
                    "25分",
                    "45分",
                    "60分",
                    "5分",
                    "10分",
                    "15分",
                    "−",
                    "+",
                ] {
                    assert!(
                        !active_labels.iter().any(|(t, _)| t.contains(forbidden)),
                        "active focus must hide {forbidden:?}: {active_labels:?}"
                    );
                }
                for expected in ["专注中", "30:00", "暂停", "结束本轮", "已专注 15 分钟", "共 45 分钟"] {
                    let r = active_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {active_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }

                // 3. 专注已暂停与休息运行中
                let paused = Pomodoro::Paused {
                    total_secs: 45 * 60,
                    remaining: 30.0 * 60.0,
                };
                let (_, paused_shapes, _) = render_focus(paused, vec![]);
                let (paused_labels, _) = collect_texts_and_rects(&paused_shapes);
                for expected in ["已暂停", "30:00", "继续", "结束本轮", "已专注 15 分钟", "共 45 分钟"] {
                    assert!(
                        paused_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {paused_labels:?}"
                    );
                }

                let resting = Pomodoro::Break {
                    total_secs: 10 * 60,
                    remaining: 7.0 * 60.0,
                };
                let (_, rest_shapes, _) = render_focus(resting, vec![]);
                let (rest_labels, _) = collect_texts_and_rects(&rest_shapes);
                for expected in ["休息中", "07:00", "暂停", "已休息 3 分钟", "共 10 分钟"] {
                    assert!(
                        rest_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {rest_labels:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn sedentary_tab_normal_overdue_and_disabled_stay_within_budget() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 28, 0)
            .single()
            .unwrap();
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

        for width in [310.0_f32, 348.0] {
            for preset in [
                DesktopSkinPreset::ClassicBlack,
                DesktopSkinPreset::WarmPorcelain,
                DesktopSkinPreset::MistMica,
                DesktopSkinPreset::FluidCloud,
            ] {
                let ctx = egui::Context::default();
                crate::ui::theme::install_fonts_and_theme(&ctx);
                let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 120.0));
                let mut panel = PawPanelState::default();

                let mut render_sed = |enabled: bool, sedentary_secs: f64| {
                    let settings = Settings {
                        desktop_skin: preset,
                        paw_reduce_motion: true,
                        sedentary_enabled: enabled,
                        sedentary_mins: 60,
                        ..Settings::default()
                    };
                    let mut daily = DailyState {
                        stretch_breaks: 3,
                        ..DailyState::default()
                    };
                    let mut used_h = 0.0_f32;
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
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
                                            sedentary_secs,
                                            weather: &weather,
                                            clip_svc: &clip_svc,
                                            recent_otps: &[],
                                            media: None,
                                            lyrics: None,
                                            calendar: None,
                                            bag: &bag,
                                            unreads_count: 0,
                                        };
                                        let mut frame_out = PawFrameOutput::default();
                                        panel.render_tab_sedentary(ui, &body, &mut frame_out);
                                    });
                                    used_h = resp.response.rect.height();
                                });
                        },
                    );
                    (used_h, out.shapes)
                };

                // 1. 正常倒计时（已坐 12 分钟 -> 剩 48 分钟 -> 预计 22:16 提醒）
                let (used_h, normal_shapes) = render_sed(true, 720.0);
                assert!(
                    used_h <= 113.0,
                    "width={width} skin={preset:?} sedentary body height {used_h} exceeds budget"
                );
                let (labels, rects) = collect_texts_and_rects(&normal_shapes);
                assert_opaque_inner_strokes(&rects);
                let rect_of = |name: &str| {
                    labels
                        .iter()
                        .find(|(t, _)| t == name)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {name:?} in {labels:?}"))
                };
                for expected in [
                    "48",
                    "分钟后",
                    "预计 22:16 提醒",
                    "我已起身",
                    "今日起身 3 次",
                    "每 60 分钟 ›",
                ] {
                    let r = rect_of(expected);
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let mins_r = rect_of("分钟后");
                let stand_r = rect_of("我已起身");
                assert!(mins_r.right() < stand_r.left(), "分钟后与我已起身重叠");

                // 2. 超时态（sedentary_secs = 3900.0 -> 您已久坐 65 分钟，实心按钮零描边）
                let (used_h, due_shapes) = render_sed(true, 3900.0);
                assert!(used_h <= 113.0, "overdue sedentary height {used_h}");
                let (due_labels, due_rects) = collect_texts_and_rects(&due_shapes);
                assert_opaque_inner_strokes(&due_rects);
                assert!(
                    !due_labels
                        .iter()
                        .any(|(t, _)| t.contains("本轮已坐满") || t.contains("本轮已满")),
                    "overdue sedentary must not render old copy: {due_labels:?}"
                );
                for expected in ["该起身了", "您已久坐 65 分钟", "我已起身"] {
                    let r = due_labels
                        .iter()
                        .find(|(t, _)| t == expected)
                        .map(|(_, r)| *r)
                        .unwrap_or_else(|| panic!("missing {expected:?} in {due_labels:?}"));
                    assert!(
                        screen.expand(2.0).contains_rect(r),
                        "{expected:?} clipped at width={width}: {r:?}"
                    );
                }
                let due_btn_center = due_labels
                    .iter()
                    .find(|(t, _)| t == "我已起身")
                    .unwrap()
                    .1
                    .center();
                let due_btn_rect = due_rects
                    .iter()
                    .find(|(rect, fill, _)| fill.a() == 255 && rect.contains(due_btn_center))
                    .expect("overdue 我已起身 should have solid opaque fill");
                assert_eq!(
                    due_btn_rect.2.width, 0.0,
                    "overdue 我已起身 must have Stroke::NONE"
                );

                // 3. 关闭提醒态
                let (used_h, off_shapes) = render_sed(false, 720.0);
                assert!(used_h <= 113.0, "disabled sedentary height {used_h}");
                let (off_labels, _) = collect_texts_and_rects(&off_shapes);
                for expected in ["提醒已暂停", "开启下方开关后开始计时"] {
                    assert!(
                        off_labels.iter().any(|(t, _)| t == expected),
                        "missing {expected:?} in {off_labels:?}"
                    );
                }
            }
        }
    }
}
