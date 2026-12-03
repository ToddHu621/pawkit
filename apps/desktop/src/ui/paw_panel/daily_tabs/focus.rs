//! 专注番茄钟分页与焦点药丸按钮。

use super::fit_single_line;
use super::super::focus_theme::focus_page_theme;
use super::super::*;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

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

impl PawPanelState {
    pub(in crate::ui::paw_panel) fn render_tab_focus(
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
                super::super::mark_panel_wheel_owned(ui.ctx());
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
}
