//! 久坐提醒分页与线性座椅/铃铛矢量图标。

use super::super::sedentary_theme::sedentary_page_theme;
use super::super::*;
use super::{fit_single_line, paint_sedentary_toggle_switch};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::PI;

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

impl PawPanelState {
    pub(in crate::ui::paw_panel) fn render_tab_sedentary(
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
}
