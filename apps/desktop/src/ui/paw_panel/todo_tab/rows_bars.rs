//! 待办顶栏快捷模板、常驻内联输入栏、定时提醒配置条与行内编辑/展示行。

use super::paint::{
    centered_input_rect, checkbox_rect, paint_action_pill, paint_checkbox, paint_clock_icon,
    paint_more_dots_icon, paint_plus_icon, paint_return_arrow_icon, paint_task_name, right_control,
};
use super::super::tab_helpers::text_edit_wants_focus;
use super::super::todo_theme::TodoPageTheme;
use super::super::*;
use super::{normalize_hhmm_input, TodoAction};
use crate::config::{TodoItem, TodoPreset};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_templates_bar(
    ui: &mut egui::Ui,
    row: Rect,
    _work_start: &str,
    _offwork_time: &str,
    theme: TodoPageTheme,
    s: f32,
) -> Option<TodoAction> {
    if ui.is_rect_visible(row) {
        let corner = 7.0 * s;
        ui.painter().rect_filled(row, corner, theme.row_hover_bg);
        ui.painter().rect_stroke(
            row,
            corner,
            Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
            StrokeKind::Inside,
        );
    }

    let pill_h = 18.0 * s;
    let close_w = 32.0 * s;
    let close_rect = right_control(row, close_w, pill_h, 4.0 * s);
    let close_resp = ui
        .interact(
            close_rect,
            ui.make_persistent_id("paw_todo_tpl_close"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    close_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "收起")
    });
    if ui.is_rect_visible(close_rect) {
        let fill = if close_resp.hovered() || close_resp.has_focus() {
            theme.pill_hover_bg
        } else {
            theme.pill_bg
        };
        let ink = if close_resp.hovered() || close_resp.has_focus() {
            theme.primary
        } else {
            theme.muted
        };
        paint_action_pill(ui.painter(), close_rect, "收起", fill, ink, s);
    }

    let mut cur_x = row.left() + 7.0 * s;
    let max_right = close_rect.left() - 5.0 * s;
    let title_g = ui.painter().layout_no_wrap(
        "快捷模板".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
        theme.muted,
    );
    if cur_x + title_g.size().x <= max_right && ui.is_rect_visible(row) {
        let tw = title_g.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(cur_x, row.center().y - title_g.size().y * 0.5),
            title_g,
            theme.muted,
        );
        cur_x += tw + 6.0 * s;
    }

    let presets = [
        ("paw_todo_tpl_clock", "上下班打卡", TodoPreset::WorkClockInOut),
        (
            "paw_todo_tpl_weekly",
            "周五交周报",
            TodoPreset::FridayWeeklyReport,
        ),
    ];

    let mut clicked = None;
    for (id_salt, label, preset) in presets {
        let g = ui.painter().layout_no_wrap(
            label.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        );
        let w = g.size().x + 12.0 * s;
        if cur_x + w > max_right {
            break;
        }
        let rect = Rect::from_min_size(
            Pos2::new(cur_x, row.center().y - pill_h * 0.5),
            Vec2::new(w, pill_h),
        );
        let resp = ui
            .interact(rect, ui.make_persistent_id(id_salt), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        if ui.is_rect_visible(rect) {
            let hov = resp.hovered() || resp.has_focus();
            let fill = if hov {
                theme.pill_hover_bg
            } else {
                theme.pill_bg
            };
            paint_action_pill(ui.painter(), rect, label, fill, theme.primary, s);
        }
        if resp.clicked() {
            clicked = Some(TodoAction::ApplyPreset(preset));
        }
        cur_x = rect.right() + 5.0 * s;
    }

    if clicked.is_some() {
        clicked
    } else if close_resp.clicked() {
        Some(TodoAction::CloseTemplates)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_add_bar(
    ui: &mut egui::Ui,
    row: Rect,
    input_id: Id,
    draft: &mut String,
    focus_once: &mut bool,
    remind_time: &str,
    nag: bool,
    time_open: bool,
    is_empty: bool,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let focused_before = ui.ctx().memory(|m| m.focused() == Some(input_id));
    let can_submit = !draft.trim().is_empty();

    let submit_w = 26.0 * s;
    let submit_h = 24.0 * s;
    let submit_rect = right_control(row, submit_w, submit_h, 4.0 * s);

    let normalized_time = normalize_hhmm_input(remind_time);
    let sched_label = normalized_time.as_deref().map(|rt| {
        if nag {
            format!("{rt}·催")
        } else {
            rt.to_owned()
        }
    });
    let sched_h = 21.0 * s;
    let sched_w = match &sched_label {
        Some(lbl) => {
            let g = ui.painter().layout_no_wrap(
                lbl.clone(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                theme.accent,
            );
            (g.size().x + 10.0 * s).clamp(36.0 * s, 78.0 * s)
        }
        None => 22.0 * s,
    };
    let sched_rect = Rect::from_min_size(
        Pos2::new(submit_rect.left() - 3.0 * s - sched_w, row.center().y - sched_h * 0.5),
        Vec2::new(sched_w, sched_h),
    );
    let plus_zone = Rect::from_min_max(row.min, Pos2::new(row.left() + 26.0 * s, row.bottom()));

    if ui.is_rect_visible(row) {
        let corner = 9.0 * s;
        ui.painter().rect_filled(row, corner, theme.input_bg);
        let border = if focused_before {
            theme.input_focus_border
        } else {
            theme.input_border
        };
        ui.painter().rect_stroke(
            row,
            corner,
            Stroke::new((1.0 * s).max(1.0), border),
            StrokeKind::Inside,
        );
        paint_plus_icon(
            ui.painter(),
            Pos2::new(row.left() + 14.0 * s, row.center().y),
            11.0 * s,
            theme.accent,
            s,
        );
    }

    let plus_resp = ui
        .interact(plus_zone, ui.make_persistent_id("paw_todo_add_plus"), Sense::click())
        .on_hover_cursor(CursorIcon::Text);

    let sched_resp = ui
        .interact(
            sched_rect,
            ui.make_persistent_id("paw_todo_add_sched"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    sched_resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            time_open || normalized_time.is_some(),
            "定时提醒",
        )
    });
    if ui.is_rect_visible(sched_rect) {
        let hov = sched_resp.hovered() || sched_resp.has_focus();
        if let Some(lbl) = &sched_label {
            let fill = if nag {
                if hov || time_open {
                    theme.danger_hover
                } else {
                    theme.danger_soft
                }
            } else {
                mix_rgb(
                    theme.input_bg,
                    theme.accent,
                    if hov || time_open { 0.24_f32 } else { 0.14_f32 },
                )
            };
            let ink = if nag {
                theme.danger
            } else {
                ensure_contrast_over(theme.accent, fill, 4.5)
            };
            paint_action_pill(ui.painter(), sched_rect, lbl, fill, ink, s);
        } else {
            if time_open || hov {
                ui.painter().rect_filled(sched_rect, 5.5 * s, theme.pill_bg);
            }
            let icon_ink = if time_open || hov {
                theme.accent
            } else {
                theme.muted
            };
            paint_clock_icon(ui.painter(), sched_rect.center(), 11.0 * s, icon_ink, s);
        }
    }

    let submit_resp = ui
        .interact(
            submit_rect,
            ui.make_persistent_id("paw_todo_add_submit"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    submit_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, can_submit, "添加待办")
    });
    if ui.is_rect_visible(submit_rect) {
        if can_submit && (submit_resp.hovered() || submit_resp.has_focus()) {
            ui.painter().rect_filled(submit_rect, 6.0 * s, theme.pill_bg);
        }
        let arrow_ink = if can_submit { theme.accent } else { theme.muted };
        paint_return_arrow_icon(ui.painter(), submit_rect.center(), 11.0 * s, arrow_ink, s);
    }

    let input_rect = centered_input_rect(
        ui,
        row,
        row.left() + 26.0 * s,
        sched_rect.left() - 4.0 * s,
        TypeRole::Body,
        s,
    );
    let hint = if is_empty {
        "写下第一件事..."
    } else {
        "添加一条待办..."
    };
    let mut input_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(input_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let text_clip = Rect::from_min_max(
        Pos2::new(input_rect.left(), row.top()),
        Pos2::new(input_rect.right(), row.bottom()),
    );
    input_ui.set_clip_rect(ui.clip_rect().intersect(text_clip));
    let input = input_ui.add_sized(
        input_rect.size(),
        egui::TextEdit::singleline(draft)
            .id(input_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(tfont(Surface::Panel, TypeRole::Body, s))
            .text_color(theme.primary)
            .hint_text(egui::RichText::new(hint).color(theme.muted)),
    );

    if std::mem::take(focus_once)
        || plus_resp.clicked()
        || (!submit_resp.clicked()
            && !sched_resp.clicked()
            && ui.input(|i| i.pointer.primary_clicked())
            && ui.rect_contains_pointer(row)
            && !ui.rect_contains_pointer(submit_rect)
            && !ui.rect_contains_pointer(sched_rect))
    {
        input.request_focus();
    }

    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));

    if pressed_escape && (input.has_focus() || focused_before) {
        ui.ctx().memory_mut(|m| m.surrender_focus(input_id));
    }

    let enter_submit =
        !pressed_escape && pressed_enter && (input.lost_focus() || input.has_focus());
    let mut action = None;
    if sched_resp.clicked() {
        action = Some(TodoAction::ToggleTimeBar);
    } else if (enter_submit || submit_resp.clicked()) && !draft.trim().is_empty() {
        action = Some(TodoAction::SubmitAdd);
    }

    let still_focused = !pressed_escape && text_edit_wants_focus(&input);
    (action, still_focused)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_scheduler_bar(
    ui: &mut egui::Ui,
    row: Rect,
    time_input_id: Id,
    add_input_id: Id,
    remind_time: &mut String,
    nag: &mut bool,
    time_open: &mut bool,
    can_submit: bool,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let focused_before = ui.ctx().memory(|m| m.focused() == Some(time_input_id));
    let had_valid_before = normalize_hhmm_input(remind_time).is_some();

    if ui.is_rect_visible(row) {
        let corner = 7.0 * s;
        ui.painter().rect_filled(row, corner, theme.row_hover_bg);
        ui.painter().rect_stroke(
            row,
            corner,
            Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
            StrokeKind::Inside,
        );
    }

    let pill_h = 18.0 * s;
    let time_box_w = 45.0 * s;
    let time_box = Rect::from_min_size(
        Pos2::new(row.left() + 5.0 * s, row.center().y - pill_h * 0.5),
        Vec2::new(time_box_w, pill_h),
    );
    let invalid_nonempty = !remind_time.trim().is_empty() && !had_valid_before;
    if ui.is_rect_visible(time_box) {
        ui.painter().rect_filled(time_box, 5.0 * s, theme.input_bg);
        let border = if invalid_nonempty {
            theme.danger
        } else if focused_before {
            theme.input_focus_border
        } else {
            theme.input_border
        };
        ui.painter().rect_stroke(
            time_box,
            5.0 * s,
            Stroke::new((1.0 * s).max(1.0), border),
            StrokeKind::Inside,
        );
    }

    let time_inner = centered_input_rect(
        ui,
        time_box,
        time_box.left() + 4.0 * s,
        time_box.right() - 4.0 * s,
        TypeRole::Caption,
        s,
    );
    let mut time_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(time_inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    time_ui.set_clip_rect(ui.clip_rect().intersect(time_box));
    let time_resp = time_ui.add_sized(
        time_inner.size(),
        egui::TextEdit::singleline(remind_time)
            .id(time_input_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(tfont(Surface::Panel, TypeRole::Caption, s))
            .text_color(theme.primary)
            .hint_text(egui::RichText::new("09:00").color(theme.muted)),
    );
    if time_resp.changed() && !had_valid_before && normalize_hhmm_input(remind_time).is_some() {
        *nag = true;
    }

    let has_value = !remind_time.trim().is_empty() || *nag;
    let clear_w = 28.0 * s;
    let clear_rect = right_control(row, clear_w, pill_h, 4.0 * s);
    let right_limit = if has_value {
        clear_rect.left() - 4.0 * s
    } else {
        row.right() - 4.0 * s
    };

    let nag_label = "持续催办";
    let nag_g = ui.painter().layout_no_wrap(
        nag_label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
        theme.primary,
    );
    let nag_w = nag_g.size().x + 10.0 * s;

    let mut cur_x = time_box.right() + 5.0 * s;
    let normalized_now = normalize_hhmm_input(remind_time);
    for preset in ["09:00", "12:00", "16:30", "18:00"] {
        let g = ui.painter().layout_no_wrap(
            preset.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        );
        let w = g.size().x + 8.0 * s;
        if cur_x + w + 5.0 * s + nag_w > right_limit {
            break;
        }
        let rect = Rect::from_min_size(
            Pos2::new(cur_x, row.center().y - pill_h * 0.5),
            Vec2::new(w, pill_h),
        );
        let active = normalized_now.as_deref() == Some(preset);
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id(("paw_todo_sched_preset", preset)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, preset)
        });
        if ui.is_rect_visible(rect) {
            let hov = resp.hovered() || resp.has_focus();
            let (fill, ink) = if active {
                let bg = mix_rgb(theme.row_hover_bg, theme.accent, 0.22);
                (bg, ensure_contrast_over(theme.accent, bg, 4.5))
            } else {
                (
                    if hov { theme.pill_hover_bg } else { theme.pill_bg },
                    if hov { theme.primary } else { theme.secondary },
                )
            };
            paint_action_pill(ui.painter(), rect, preset, fill, ink, s);
        }
        if resp.clicked() {
            *remind_time = preset.to_owned();
            *nag = true;
            ui.ctx().request_repaint();
        }
        cur_x = rect.right() + 3.0 * s;
    }

    if cur_x + 2.0 * s + nag_w <= right_limit + 0.5 {
        let nag_rect = Rect::from_min_size(
            Pos2::new(cur_x + 2.0 * s, row.center().y - pill_h * 0.5),
            Vec2::new(nag_w, pill_h),
        );
        let nag_resp = ui
            .interact(
                nag_rect,
                ui.make_persistent_id("paw_todo_sched_nag"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        nag_resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), *nag, nag_label)
        });
        if ui.is_rect_visible(nag_rect) {
            let hov = nag_resp.hovered() || nag_resp.has_focus();
            let (fill, ink) = if *nag {
                (
                    if hov {
                        theme.danger_hover
                    } else {
                        theme.danger_soft
                    },
                    theme.danger,
                )
            } else {
                (
                    if hov { theme.pill_hover_bg } else { theme.pill_bg },
                    if hov { theme.primary } else { theme.secondary },
                )
            };
            paint_action_pill(ui.painter(), nag_rect, nag_label, fill, ink, s);
        }
        if nag_resp.clicked() {
            *nag = !*nag;
            if *nag && normalize_hhmm_input(remind_time).is_none() {
                *remind_time = "09:00".to_owned();
            }
            ui.ctx().request_repaint();
        }
    }

    if has_value {
        let clear_resp = ui
            .interact(
                clear_rect,
                ui.make_persistent_id("paw_todo_sched_clear"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        clear_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "清除")
        });
        if ui.is_rect_visible(clear_rect) {
            let hov = clear_resp.hovered() || clear_resp.has_focus();
            let fill = if hov {
                theme.pill_hover_bg
            } else {
                theme.pill_bg
            };
            let ink = if hov { theme.primary } else { theme.muted };
            paint_action_pill(ui.painter(), clear_rect, "清除", fill, ink, s);
        }
        if clear_resp.clicked() {
            remind_time.clear();
            *nag = false;
        }
    }

    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
    let mut action = None;
    if pressed_escape && (time_resp.has_focus() || focused_before) {
        ui.ctx().memory_mut(|m| m.surrender_focus(time_input_id));
        *time_open = false;
    } else if pressed_enter && (time_resp.has_focus() || time_resp.lost_focus()) {
        if can_submit {
            action = Some(TodoAction::SubmitAdd);
        } else {
            ui.ctx().memory_mut(|m| m.request_focus(add_input_id));
        }
    }

    let still_focused = !pressed_escape && text_edit_wants_focus(&time_resp);
    (action, still_focused)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_editing_row(
    ui: &mut egui::Ui,
    row: Rect,
    index: usize,
    item: &TodoItem,
    today: &str,
    draft: &mut String,
    remind_time: &mut String,
    nag_until_done: &mut bool,
    focus_once: &mut bool,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let done = item.is_done(today);
    let check_rect = checkbox_rect(row, s);
    let edit_id = ui.make_persistent_id(("paw_todo_inline_edit", index));
    let time_edit_id = ui.make_persistent_id(("paw_todo_inline_edit_time", index));

    let ctrl_h = 18.5 * s;
    let nag_w = 22.0 * s;
    let time_w = 43.0 * s;
    let right_inset = 4.0 * s;
    let ctrl_gap = 4.0 * s;
    let nag_rect = right_control(row, nag_w, ctrl_h, right_inset);
    let time_box_rect = right_control(row, time_w, ctrl_h, right_inset + nag_w + ctrl_gap);

    let time_focused_before = ui.ctx().memory(|m| m.focused() == Some(time_edit_id));
    let time_valid_before = normalize_hhmm_input(remind_time).is_some();
    let time_invalid = !remind_time.trim().is_empty() && !time_valid_before;

    if ui.is_rect_visible(row) {
        let corner = 7.0 * s;
        ui.painter().rect_filled(row, corner, theme.input_bg);
        ui.painter().rect_stroke(
            row,
            corner,
            Stroke::new((1.0 * s).max(1.0), theme.input_focus_border),
            StrokeKind::Inside,
        );
        paint_checkbox(
            ui.painter(),
            check_rect,
            if done { 1.0 } else { 0.0 },
            false,
            theme,
            s,
        );
        ui.painter().rect_filled(time_box_rect, 5.0 * s, theme.pill_bg);
        if time_invalid {
            ui.painter().rect_stroke(
                time_box_rect,
                5.0 * s,
                Stroke::new((1.0 * s).max(1.0), theme.danger),
                StrokeKind::Inside,
            );
        } else if time_focused_before {
            ui.painter().rect_stroke(
                time_box_rect,
                5.0 * s,
                Stroke::new((1.0 * s).max(1.0), theme.input_focus_border),
                StrokeKind::Inside,
            );
        }
    }

    let text_left = check_rect.right() + 9.0 * s;
    let text_right = (time_box_rect.left() - 5.0 * s).max(text_left + 24.0 * s);
    let input_rect = centered_input_rect(ui, row, text_left, text_right, TypeRole::Body, s);
    let mut input_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(input_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let text_clip = Rect::from_min_max(
        Pos2::new(input_rect.left(), row.top()),
        Pos2::new(input_rect.right(), row.bottom()),
    );
    input_ui.set_clip_rect(ui.clip_rect().intersect(text_clip));
    let edit_resp = input_ui.add_sized(
        input_rect.size(),
        egui::TextEdit::singleline(draft)
            .id(edit_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(tfont(Surface::Panel, TypeRole::Body, s))
            .text_color(theme.primary)
            .hint_text(egui::RichText::new("待办名称").color(theme.muted)),
    );

    let time_inner = centered_input_rect(
        ui,
        time_box_rect,
        time_box_rect.left() + 4.0 * s,
        time_box_rect.right() - 4.0 * s,
        TypeRole::Caption,
        s,
    );
    let mut time_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(time_inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    time_ui.set_clip_rect(ui.clip_rect().intersect(time_box_rect));
    let time_resp = time_ui.add_sized(
        time_inner.size(),
        egui::TextEdit::singleline(remind_time)
            .id(time_edit_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(tfont(Surface::Panel, TypeRole::Caption, s))
            .text_color(theme.primary)
            .hint_text(egui::RichText::new("HH:MM").color(theme.muted)),
    );
    if time_resp.changed() && !time_valid_before && normalize_hhmm_input(remind_time).is_some() {
        *nag_until_done = true;
    }

    let nag_resp = ui
        .interact(
            nag_rect,
            ui.make_persistent_id(("paw_todo_inline_edit_nag", index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    nag_resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            *nag_until_done,
            "到点未完成持续催办",
        )
    });
    if nag_resp.clicked() {
        *nag_until_done = !*nag_until_done;
        if *nag_until_done && normalize_hhmm_input(remind_time).is_none() {
            *remind_time = "09:00".to_owned();
        }
        edit_resp.request_focus();
    }
    if ui.is_rect_visible(nag_rect) {
        let hov = nag_resp.hovered() || nag_resp.has_focus();
        let (fill, ink) = if *nag_until_done {
            (
                if hov {
                    theme.danger_hover
                } else {
                    theme.danger_soft
                },
                theme.danger,
            )
        } else {
            (
                if hov { theme.pill_hover_bg } else { theme.pill_bg },
                if hov { theme.primary } else { theme.muted },
            )
        };
        paint_action_pill(ui.painter(), nag_rect, "催", fill, ink, s);
    }

    let just_focused = std::mem::take(focus_once);
    if just_focused {
        edit_resp.request_focus();
    }

    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
    let enter_commit = pressed_enter;
    let clicked_outside = !just_focused
        && !ime_active
        && ui.input(|i| i.pointer.primary_clicked())
        && !ui.rect_contains_pointer(row);
    let now_focused = ui.ctx().memory(|m| m.focused());
    let lost_both_focus = !just_focused
        && !ime_active
        && !nag_resp.clicked()
        && !ui.rect_contains_pointer(row)
        && (edit_resp.lost_focus() || time_resp.lost_focus())
        && now_focused != Some(edit_id)
        && now_focused != Some(time_edit_id);

    let action = if pressed_escape {
        ui.ctx().memory_mut(|m| {
            m.surrender_focus(edit_id);
            m.surrender_focus(time_edit_id);
        });
        Some(TodoAction::CancelEdit)
    } else if !ime_active && !just_focused && enter_commit {
        if time_invalid {
            ui.ctx().memory_mut(|m| m.request_focus(time_edit_id));
        } else {
            ui.ctx().memory_mut(|m| {
                m.surrender_focus(edit_id);
                m.surrender_focus(time_edit_id);
            });
        }
        Some(TodoAction::CommitEdit { from_enter: true })
    } else if !ime_active && !just_focused && (clicked_outside || lost_both_focus) {
        ui.ctx().memory_mut(|m| {
            m.surrender_focus(edit_id);
            m.surrender_focus(time_edit_id);
        });
        Some(TodoAction::CommitEdit { from_enter: false })
    } else {
        None
    };

    let focused = (action.is_none() || (enter_commit && time_invalid))
        && (text_edit_wants_focus(&edit_resp)
            || text_edit_wants_focus(&time_resp)
            || (enter_commit && time_invalid));
    (action, focused)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_task_row(
    ui: &mut egui::Ui,
    row: Rect,
    index: usize,
    item: &TodoItem,
    date: chrono::NaiveDate,
    today: &str,
    now_minutes: u16,
    menu_open: bool,
    reduce_motion: bool,
    theme: TodoPageTheme,
    s: f32,
) -> Option<TodoAction> {
    let done = item.is_done(today);
    let due_undone = !done && item.is_due_undone(date, today, now_minutes);
    let check_rect = checkbox_rect(row, s);
    let text_left = check_rect.right() + 9.0 * s;

    let ct = if reduce_motion {
        if done { 1.0 } else { 0.0 }
    } else {
        ui.ctx().animate_bool_with_time(
            Id::new(("todo_check_anim", index, item.text.as_str())),
            done,
            0.20,
        )
    };

    if menu_open {
        let pill_h = 19.0 * s;
        let remove_w = 34.0 * s;
        let edit_w = 34.0 * s;
        let pill_gap = 4.0 * s;
        let right_inset = 5.0 * s;
        let remove_rect = right_control(row, remove_w, pill_h, right_inset);
        let edit_rect = right_control(row, edit_w, pill_h, right_inset + remove_w + pill_gap);

        let check_hit = Rect::from_min_max(
            row.min,
            Pos2::new(check_rect.right() + 5.0 * s, row.bottom()),
        );
        let title_hit = Rect::from_min_max(
            Pos2::new(check_hit.right(), row.top()),
            Pos2::new((edit_rect.left() - 4.0 * s).max(check_hit.right()), row.bottom()),
        );

        let check_resp = ui
            .interact(check_hit, ui.make_persistent_id(("todo_toggle", index)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        check_resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), done, &item.text)
        });
        let title_resp = ui
            .interact(title_hit, ui.make_persistent_id(("todo_menu_close", index)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let edit_resp = ui
            .interact(edit_rect, ui.make_persistent_id(("todo_row_edit", index)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        edit_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "编辑")
        });
        let remove_resp = ui
            .interact(
                remove_rect,
                ui.make_persistent_id(("todo_row_remove", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        remove_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "移除")
        });

        if ui.is_rect_visible(row) {
            let corner = 7.0 * s;
            ui.painter().rect_filled(row, corner, theme.row_hover_bg);
            ui.painter().rect_stroke(
                row,
                corner,
                Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
                StrokeKind::Inside,
            );
            paint_checkbox(
                ui.painter(),
                check_rect,
                ct,
                check_resp.hovered() || check_resp.has_focus(),
                theme,
                s,
            );
            let label_rect = Rect::from_min_max(
                Pos2::new(text_left, row.top()),
                Pos2::new((edit_rect.left() - 6.0 * s).max(text_left + 12.0 * s), row.bottom()),
            );
            paint_task_name(ui, label_rect, item, ct, due_undone, theme, s);

            paint_action_pill(
                ui.painter(),
                edit_rect,
                "编辑",
                if edit_resp.hovered() || edit_resp.has_focus() {
                    theme.pill_hover_bg
                } else {
                    theme.pill_bg
                },
                theme.primary,
                s,
            );
            paint_action_pill(
                ui.painter(),
                remove_rect,
                "移除",
                if remove_resp.hovered() || remove_resp.has_focus() {
                    theme.danger_hover
                } else {
                    theme.danger_soft
                },
                theme.danger,
                s,
            );
        }

        if remove_resp.clicked() {
            return Some(TodoAction::Delete(index));
        }
        if edit_resp.clicked() {
            return Some(TodoAction::StartEdit(index));
        }
        if check_resp.clicked() {
            return Some(TodoAction::Toggle(index));
        }
        if title_resp.clicked() {
            return Some(TodoAction::CloseMenu);
        }
        return None;
    }

    // 常规态：左侧勾选 + 全宽任务标题 + 悬停行末「⋯」
    let more_w = 24.0 * s;
    let more_h = 20.0 * s;
    let more_rect = right_control(row, more_w, more_h, 4.0 * s);
    let toggle_rect = Rect::from_min_max(
        row.min,
        Pos2::new((more_rect.left() - 2.0 * s).max(text_left), row.bottom()),
    );

    let toggle_resp = ui
        .interact(toggle_rect, ui.make_persistent_id(("todo_toggle", index)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    toggle_resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), done, &item.text)
    });

    let more_resp = ui
        .interact(more_rect, ui.make_persistent_id(("todo_more", index)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    more_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "更多操作")
    });

    let row_hovered =
        toggle_resp.hovered() || more_resp.hovered() || more_resp.has_focus() || ui.rect_contains_pointer(row);

    if ui.is_rect_visible(row) {
        if row_hovered {
            let corner = 7.0 * s;
            ui.painter().rect_filled(row, corner, theme.row_hover_bg);
            ui.painter().rect_stroke(
                row,
                corner,
                Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
                StrokeKind::Inside,
            );
        }
        paint_checkbox(
            ui.painter(),
            check_rect,
            ct,
            toggle_resp.hovered() || toggle_resp.has_focus(),
            theme,
            s,
        );
        let text_right = if row_hovered {
            (more_rect.left() - 4.0 * s).max(text_left + 12.0 * s)
        } else {
            (row.right() - 8.0 * s).max(text_left + 12.0 * s)
        };
        let label_rect = Rect::from_min_max(
            Pos2::new(text_left, row.top()),
            Pos2::new(text_right, row.bottom()),
        );
        paint_task_name(ui, label_rect, item, ct, due_undone, theme, s);

        if row_hovered {
            if more_resp.hovered() || more_resp.has_focus() {
                ui.painter().rect_filled(more_rect, 5.0 * s, theme.pill_bg);
            }
            let dots_ink = if more_resp.hovered() || more_resp.has_focus() {
                theme.primary
            } else {
                theme.secondary
            };
            paint_more_dots_icon(ui.painter(), more_rect.center(), dots_ink, s);
        }
    }

    if more_resp.clicked() {
        Some(TodoAction::OpenMenu(index))
    } else if toggle_resp.clicked() {
        Some(TodoAction::Toggle(index))
    } else {
        None
    }
}
