//! 待办常驻内联输入栏、统一定时与重复配置卡、顶部内联编辑栏与任务展示行。

use super::paint::{
    centered_input_rect, checkbox_rect, paint_action_pill, paint_checkbox, paint_clock_icon,
    paint_more_dots_icon, paint_plus_icon, paint_return_arrow_icon, paint_schedule_dot,
    paint_task_name, right_control,
};
use super::super::tab_helpers::text_edit_wants_focus;
use super::super::todo_theme::TodoPageTheme;
use super::super::*;
use super::{format_plus_minutes, normalize_hhmm_input, repeat_short_label, TodoAction};
use crate::config::TodoItem;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

fn repeat_short_label_loc(mask: u8, loc: AppLocale) -> String {
    if !loc.is_english() {
        return repeat_short_label(mask);
    }
    let m = mask & 0b0111_1111;
    match m {
        0 => "Once".into(),
        0b0111_1111 => "Daily".into(),
        0b0001_1111 => "Wkdays".into(),
        0b0110_0000 => "Wkends".into(),
        _ => {
            let count = m.count_ones();
            const SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            const TINY: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
            let names = if count <= 2 { &SHORT } else { &TINY };
            let parts: Vec<&str> = (0..7)
                .filter(|b| (m & (1 << b)) != 0)
                .map(|b| names[b])
                .collect();
            parts.join("·")
        }
    }
}

fn schedule_summary_label(
    repeat_mask: u8,
    remind_time: &str,
    nag: bool,
    loc: AppLocale,
) -> Option<String> {
    let time_part = normalize_hhmm_input(remind_time).map(|rt| {
        if nag {
            if loc.is_english() {
                format!("{rt}·Nag")
            } else {
                format!("{rt}·催")
            }
        } else {
            rt
        }
    });
    let repeat_part =
        (repeat_mask & 0b0111_1111 != 0).then(|| repeat_short_label_loc(repeat_mask, loc));
    match (repeat_part, time_part) {
        (Some(rep), Some(tm)) => Some(format!("{rep} {tm}")),
        (None, Some(tm)) => Some(tm),
        (Some(rep), None) => Some(rep),
        (None, None) => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_add_bar(
    ui: &mut egui::Ui,
    row: Rect,
    input_id: Id,
    draft: &mut String,
    focus_once: &mut bool,
    repeat_mask: u8,
    remind_time: &str,
    nag: bool,
    time_open: bool,
    is_empty: bool,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let loc = active_locale(ui.ctx());
    let focused_before = ui.ctx().memory(|m| m.focused() == Some(input_id));
    let can_submit = !draft.trim().is_empty();

    let submit_w = 26.0 * s;
    let submit_h = 24.0 * s;
    let submit_rect = right_control(row, submit_w, submit_h, 4.0 * s);

    let sched_label = schedule_summary_label(repeat_mask, remind_time, nag, loc);
    let has_schedule = sched_label.is_some();
    let sched_h = 21.0 * s;
    let sched_w = match &sched_label {
        Some(lbl) => {
            let g = ui.painter().layout_no_wrap(
                lbl.clone(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                theme.accent,
            );
            (g.size().x + 10.0 * s).clamp(36.0 * s, 114.0 * s)
        }
        None => 22.0 * s,
    };
    let sched_rect = Rect::from_min_size(
        Pos2::new(
            submit_rect.left() - 3.0 * s - sched_w,
            row.center().y - sched_h * 0.5,
        ),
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
        .interact(
            plus_zone,
            ui.make_persistent_id("paw_todo_add_plus"),
            Sense::click(),
        )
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
            time_open || has_schedule,
            l_loc(loc, "定时与重复", "Schedule & repeat"),
        )
    });
    if ui.is_rect_visible(sched_rect) {
        let hov = sched_resp.hovered() || sched_resp.has_focus();
        if let Some(lbl) = &sched_label {
            let has_nag = normalize_hhmm_input(remind_time).is_some() && nag;
            let fill = if has_nag {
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
            let ink = if has_nag {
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
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            can_submit,
            l_loc(loc, "添加待办", "Add task"),
        )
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
        l_loc(loc, "写下第一件事...", "Add your first task...")
    } else {
        l_loc(loc, "添加一条待办...", "Add a task...")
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

pub(super) struct ScheduleCardOut {
    pub(super) enter_pressed: bool,
    pub(super) escape_pressed: bool,
    pub(super) time_focused: bool,
}

/// 统一两行定时与重复配置卡（新增与编辑共用）：
/// - 第 1 行：HH:MM 输入框 + 快捷时刻（+30分 / 09:00 / 12:00 / 18:00）+ 每15分催 + 清除
/// - 第 2 行：重复周期（单次 / 每天 / 工作日 + 一~日）
#[allow(clippy::too_many_arguments)]
pub(super) fn render_schedule_card(
    ui: &mut egui::Ui,
    card: Rect,
    id_prefix: &'static str,
    time_input_id: Id,
    remind_time: &mut String,
    nag: &mut bool,
    repeat_mask: &mut u8,
    now_minutes: u16,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> ScheduleCardOut {
    let loc = active_locale(ui.ctx());
    let focused_before = ui.ctx().memory(|m| m.focused() == Some(time_input_id));
    let normalized_now = normalize_hhmm_input(remind_time);
    let invalid_nonempty = !remind_time.trim().is_empty() && normalized_now.is_none();

    if ui.is_rect_visible(card) {
        let corner = 7.0 * s;
        ui.painter().rect_filled(card, corner, theme.row_hover_bg);
        ui.painter().rect_stroke(
            card,
            corner,
            Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
            StrokeKind::Inside,
        );
    }

    let pill_h = 18.5 * s;
    let row1 = Rect::from_min_size(
        Pos2::new(card.left(), card.top() + 3.5 * s),
        Vec2::new(card.width(), pill_h),
    );
    let row2 = Rect::from_min_size(
        Pos2::new(card.left(), card.top() + 24.0 * s),
        Vec2::new(card.width(), pill_h),
    );

    // ---------------- 第 1 行：定时时刻 + 快捷时刻 + 每15分催 + 清除 ----------------
    let time_box_w = 44.0 * s;
    let time_box = Rect::from_min_size(
        Pos2::new(row1.left() + 5.0 * s, row1.top()),
        Vec2::new(time_box_w, pill_h),
    );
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
            .hint_text(egui::RichText::new("HH:MM").color(theme.muted)),
    );

    let has_any = !remind_time.trim().is_empty() || *nag || (*repeat_mask & 0b0111_1111) != 0;
    let clear_lbl = l_loc(loc, "清除", "Clear");
    let clear_w = if loc.is_english() {
        (ui.painter()
            .layout_no_wrap(
                clear_lbl.to_owned(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                theme.primary,
            )
            .size()
            .x
            + 9.0 * s)
            .max(28.0 * s)
    } else {
        28.0 * s
    };
    let clear_rect = right_control(row1, clear_w, pill_h, 4.0 * s);
    let right_limit = if has_any {
        clear_rect.left() - 4.0 * s
    } else {
        row1.right() - 4.0 * s
    };

    let nag_label = l_loc(loc, "每15分催", "15m nag");
    let nag_w = ui
        .painter()
        .layout_no_wrap(
            nag_label.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        )
        .size()
        .x
        + 10.0 * s;
    let nag_rect = Rect::from_min_size(
        Pos2::new((right_limit - nag_w).max(time_box.right() + 4.0 * s), row1.top()),
        Vec2::new(nag_w, pill_h),
    );
    let preset_limit = nag_rect.left() - 4.0 * s;

    let plus_30_val = format_plus_minutes(now_minutes, 30);
    let quick_presets: [(&str, &str, &str); 4] = [
        ("+30分", l_loc(loc, "+30分", "+30m"), plus_30_val.as_str()),
        ("09:00", "09:00", "09:00"),
        ("12:00", "12:00", "12:00"),
        ("18:00", "18:00", "18:00"),
    ];
    let mut cur_x = time_box.right() + 4.0 * s;
    for (id_key, label, target_hhmm) in quick_presets {
        let w = ui
            .painter()
            .layout_no_wrap(
                label.to_owned(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                theme.primary,
            )
            .size()
            .x
            + 8.0 * s;
        if cur_x + w > preset_limit + 0.5 {
            break;
        }
        let rect = Rect::from_min_size(Pos2::new(cur_x, row1.top()), Vec2::new(w, pill_h));
        let active = normalized_now.as_deref() == Some(target_hhmm);
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id((id_prefix, "time_preset", id_key)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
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
            paint_action_pill(ui.painter(), rect, label, fill, ink, s);
        }
        if resp.clicked() {
            *remind_time = target_hhmm.to_owned();
            ui.ctx().request_repaint();
        }
        cur_x = rect.right() + 3.0 * s;
    }

    if nag_rect.right() <= right_limit + 0.5 && nag_rect.left() >= time_box.right() + 2.0 * s {
        let nag_resp = ui
            .interact(
                nag_rect,
                ui.make_persistent_id((id_prefix, "sched_nag")),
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
                *remind_time = format_plus_minutes(now_minutes, 30);
            }
            ui.ctx().request_repaint();
        }
    }

    if has_any {
        let clear_resp = ui
            .interact(
                clear_rect,
                ui.make_persistent_id((id_prefix, "sched_clear")),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        clear_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), clear_lbl)
        });
        if ui.is_rect_visible(clear_rect) {
            let hov = clear_resp.hovered() || clear_resp.has_focus();
            let fill = if hov {
                theme.pill_hover_bg
            } else {
                theme.pill_bg
            };
            let ink = if hov { theme.primary } else { theme.muted };
            paint_action_pill(ui.painter(), clear_rect, clear_lbl, fill, ink, s);
        }
        if clear_resp.clicked() {
            remind_time.clear();
            *nag = false;
            *repeat_mask = 0;
            ui.ctx().request_repaint();
        }
    }

    // ---------------- 第 2 行：重复周期（单次 / 每天 / 工作日 + 一~日） ----------------
    let mut rx = row2.left() + 5.0 * s;
    let r_limit = row2.right() - 4.0 * s;
    let cur_mask = *repeat_mask & 0b0111_1111;
    for (id_key, en_lbl, preset_mask) in [
        ("单次", "Once", 0u8),
        ("每天", "Daily", 0b0111_1111u8),
        ("工作日", "Wkdays", 0b0001_1111u8),
    ] {
        let lbl = l_loc(loc, id_key, en_lbl);
        let w = ui
            .painter()
            .layout_no_wrap(
                lbl.to_owned(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                theme.primary,
            )
            .size()
            .x
            + 9.0 * s;
        if rx + w > r_limit + 0.5 {
            break;
        }
        let rect = Rect::from_min_size(Pos2::new(rx, row2.top()), Vec2::new(w, pill_h));
        let active = cur_mask == preset_mask;
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id((id_prefix, "rep_preset", id_key)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, lbl)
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
            paint_action_pill(ui.painter(), rect, lbl, fill, ink, s);
        }
        if resp.clicked() {
            *repeat_mask = preset_mask;
            ui.ctx().request_repaint();
        }
        rx = rect.right() + 3.0 * s;
    }

    rx += 3.0 * s;
    let day_w = 19.0 * s;
    let day_labels: [&str; 7] = if loc.is_english() {
        ["M", "T", "W", "T", "F", "S", "S"]
    } else {
        ["一", "二", "三", "四", "五", "六", "日"]
    };
    for (bit, day_lbl) in day_labels.iter().enumerate() {
        if rx + day_w > r_limit + 0.5 {
            break;
        }
        let rect = Rect::from_min_size(Pos2::new(rx, row2.top()), Vec2::new(day_w, pill_h));
        let active = (*repeat_mask & (1 << bit)) != 0;
        let resp = ui
            .interact(
                rect,
                ui.make_persistent_id((id_prefix, "rep_day", bit)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, *day_lbl)
        });
        if ui.is_rect_visible(rect) {
            let hov = resp.hovered() || resp.has_focus();
            let (fill, ink) = if active {
                let bg = mix_rgb(theme.row_hover_bg, theme.accent, 0.22);
                (bg, ensure_contrast_over(theme.accent, bg, 4.5))
            } else {
                (
                    if hov { theme.pill_hover_bg } else { theme.pill_bg },
                    if hov { theme.primary } else { theme.muted },
                )
            };
            paint_action_pill(ui.painter(), rect, day_lbl, fill, ink, s);
        }
        if resp.clicked() {
            *repeat_mask ^= 1 << bit;
            ui.ctx().request_repaint();
        }
        rx = rect.right() + 2.5 * s;
    }

    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
    let time_enter = pressed_enter && (time_resp.has_focus() || time_resp.lost_focus());
    let time_escape = pressed_escape && (time_resp.has_focus() || focused_before);
    let time_focused = !pressed_escape && text_edit_wants_focus(&time_resp);

    ScheduleCardOut {
        enter_pressed: time_enter,
        escape_pressed: time_escape,
        time_focused,
    }
}

/// 顶部统一编辑条：标题输入框 + 保存/取消按钮，紧接下方复用 `render_schedule_card` 编辑定时与重复。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_edit_composer(
    ui: &mut egui::Ui,
    header_rect: Rect,
    sched_rect: Rect,
    edit_id: Id,
    time_edit_id: Id,
    draft: &mut String,
    repeat_mask: &mut u8,
    remind_time: &mut String,
    nag_until_done: &mut bool,
    focus_once: &mut bool,
    now_minutes: u16,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let loc = active_locale(ui.ctx());
    let save_lbl = l_loc(loc, "保存", "Save");
    let cancel_lbl = l_loc(loc, "取消", "Cancel");
    let pill_h = 21.0 * s;
    let cancel_w = if loc.is_english() { 42.0 * s } else { 34.0 * s };
    let save_w = if loc.is_english() { 36.0 * s } else { 34.0 * s };
    let right_inset = 4.0 * s;
    let gap = 4.0 * s;
    let cancel_rect = right_control(header_rect, cancel_w, pill_h, right_inset);
    let save_rect = right_control(header_rect, save_w, pill_h, right_inset + cancel_w + gap);

    if ui.is_rect_visible(header_rect) {
        let corner = 9.0 * s;
        ui.painter().rect_filled(header_rect, corner, theme.input_bg);
        ui.painter().rect_stroke(
            header_rect,
            corner,
            Stroke::new((1.0 * s).max(1.0), theme.input_focus_border),
            StrokeKind::Inside,
        );
    }

    let text_left = header_rect.left() + 9.0 * s;
    let text_right = (save_rect.left() - 6.0 * s).max(text_left + 32.0 * s);
    let input_rect = centered_input_rect(ui, header_rect, text_left, text_right, TypeRole::Body, s);
    let mut input_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(input_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let text_clip = Rect::from_min_max(
        Pos2::new(input_rect.left(), header_rect.top()),
        Pos2::new(input_rect.right(), header_rect.bottom()),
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
            .hint_text(egui::RichText::new(l_loc(loc, "待办名称", "Task title")).color(theme.muted)),
    );

    let save_resp = ui
        .interact(
            save_rect,
            ui.make_persistent_id("paw_todo_edit_save"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    save_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            !draft.trim().is_empty(),
            save_lbl,
        )
    });
    let cancel_resp = ui
        .interact(
            cancel_rect,
            ui.make_persistent_id("paw_todo_edit_cancel"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    cancel_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), cancel_lbl)
    });

    if ui.is_rect_visible(header_rect) {
        let can_save = !draft.trim().is_empty();
        let save_bg = if can_save {
            mix_rgb(
                theme.input_bg,
                theme.accent,
                if save_resp.hovered() || save_resp.has_focus() {
                    0.28_f32
                } else {
                    0.18_f32
                },
            )
        } else {
            theme.pill_bg
        };
        let save_ink = if can_save {
            ensure_contrast_over(theme.accent, save_bg, 4.5)
        } else {
            theme.muted
        };
        paint_action_pill(ui.painter(), save_rect, save_lbl, save_bg, save_ink, s);

        let cancel_bg = if cancel_resp.hovered() || cancel_resp.has_focus() {
            theme.pill_hover_bg
        } else {
            theme.pill_bg
        };
        let cancel_ink = if cancel_resp.hovered() || cancel_resp.has_focus() {
            theme.primary
        } else {
            theme.secondary
        };
        paint_action_pill(ui.painter(), cancel_rect, cancel_lbl, cancel_bg, cancel_ink, s);
    }

    let sched_out = render_schedule_card(
        ui,
        sched_rect,
        "paw_todo_edit_sched",
        time_edit_id,
        remind_time,
        nag_until_done,
        repeat_mask,
        now_minutes,
        ime_active,
        theme,
        s,
    );

    let just_focused = std::mem::take(focus_once);
    if just_focused {
        edit_resp.request_focus();
    }

    let time_invalid = !remind_time.trim().is_empty() && normalize_hhmm_input(remind_time).is_none();
    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
    let enter_commit = pressed_enter;
    let combined_rect = header_rect.union(sched_rect);
    let clicked_outside = !just_focused
        && !ime_active
        && ui.input(|i| i.pointer.primary_clicked())
        && !ui.rect_contains_pointer(combined_rect);

    let action = if cancel_resp.clicked() || pressed_escape || sched_out.escape_pressed {
        ui.ctx().memory_mut(|m| {
            m.surrender_focus(edit_id);
            m.surrender_focus(time_edit_id);
        });
        Some(TodoAction::CancelEdit)
    } else if save_resp.clicked() || (!just_focused && enter_commit) {
        if time_invalid {
            ui.ctx().memory_mut(|m| m.request_focus(time_edit_id));
        } else {
            ui.ctx().memory_mut(|m| {
                m.surrender_focus(edit_id);
                m.surrender_focus(time_edit_id);
            });
        }
        Some(TodoAction::CommitEdit { from_enter: true })
    } else if clicked_outside {
        ui.ctx().memory_mut(|m| {
            m.surrender_focus(edit_id);
            m.surrender_focus(time_edit_id);
        });
        Some(TodoAction::CommitEdit { from_enter: false })
    } else {
        None
    };

    let focused = (action.is_none() || (enter_commit && time_invalid) || (save_resp.clicked() && time_invalid))
        && (text_edit_wants_focus(&edit_resp)
            || sched_out.time_focused
            || ((enter_commit || save_resp.clicked()) && time_invalid));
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
    scheduled_today: bool,
    menu_open: bool,
    is_editing_target: bool,
    reduce_motion: bool,
    theme: TodoPageTheme,
    s: f32,
) -> Option<TodoAction> {
    let loc = active_locale(ui.ctx());
    let done = scheduled_today && item.is_done(today);
    let due_undone = scheduled_today && !done && item.is_due_undone(date, today, now_minutes);
    let check_rect = checkbox_rect(row, s);
    let text_left = check_rect.right() + 9.0 * s;

    let ct = if !scheduled_today {
        0.0
    } else if reduce_motion {
        if done { 1.0 } else { 0.0 }
    } else {
        ui.ctx().animate_bool_with_time(
            Id::new(("todo_check_anim", index, item.text.as_str())),
            done,
            0.20,
        )
    };
    let text_ct = if scheduled_today { ct } else { 0.52 };

    if menu_open {
        let edit_lbl = l_loc(loc, "编辑", "Edit");
        let remove_lbl = l_loc(loc, "移除", "Delete");
        let pill_h = 19.0 * s;
        let remove_w = if loc.is_english() { 42.0 * s } else { 34.0 * s };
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

        let check_resp = scheduled_today.then(|| {
            let r = ui
                .interact(
                    check_hit,
                    ui.make_persistent_id(("todo_toggle", index)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            r.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), done, &item.text)
            });
            r
        });
        let title_resp = ui
            .interact(
                title_hit,
                ui.make_persistent_id(("todo_menu_close", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let edit_resp = ui
            .interact(
                edit_rect,
                ui.make_persistent_id(("todo_row_edit", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        edit_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), edit_lbl)
        });
        let remove_resp = ui
            .interact(
                remove_rect,
                ui.make_persistent_id(("todo_row_remove", index)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        remove_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), remove_lbl)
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
            if scheduled_today {
                let check_hov = check_resp
                    .as_ref()
                    .is_some_and(|r| r.hovered() || r.has_focus());
                paint_checkbox(ui.painter(), check_rect, ct, check_hov, theme, s);
            } else {
                paint_schedule_dot(ui.painter(), check_rect, false, theme, s);
            }
            let label_rect = Rect::from_min_max(
                Pos2::new(text_left, row.top()),
                Pos2::new((edit_rect.left() - 6.0 * s).max(text_left + 12.0 * s), row.bottom()),
            );
            paint_task_name(ui, label_rect, item, text_ct, due_undone, theme, s);

            paint_action_pill(
                ui.painter(),
                edit_rect,
                edit_lbl,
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
                remove_lbl,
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
        if check_resp.is_some_and(|r| r.clicked()) {
            return Some(TodoAction::Toggle(index));
        }
        if title_resp.clicked() {
            return Some(TodoAction::CloseMenu);
        }
        return None;
    }

    // 常规态：左侧勾选（或非今日计划点） + 任务标题与定时/重复徽章 + 悬停行末「⋯」
    let more_w = 24.0 * s;
    let more_h = 20.0 * s;
    let more_rect = right_control(row, more_w, more_h, 4.0 * s);
    let main_rect = Rect::from_min_max(
        row.min,
        Pos2::new((more_rect.left() - 2.0 * s).max(text_left), row.bottom()),
    );

    let main_resp = ui
        .interact(
            main_rect,
            ui.make_persistent_id(("todo_toggle", index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    main_resp.widget_info(|| {
        if scheduled_today {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), done, &item.text)
        } else {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &item.text)
        }
    });

    let more_resp = ui
        .interact(
            more_rect,
            ui.make_persistent_id(("todo_more", index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    more_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            l_loc(loc, "更多操作", "More actions"),
        )
    });

    let row_hovered =
        main_resp.hovered() || more_resp.hovered() || more_resp.has_focus() || ui.rect_contains_pointer(row);

    if ui.is_rect_visible(row) {
        if row_hovered || is_editing_target {
            let corner = 7.0 * s;
            ui.painter().rect_filled(row, corner, theme.row_hover_bg);
            ui.painter().rect_stroke(
                row,
                corner,
                Stroke::new(
                    (1.0 * s).max(1.0),
                    if is_editing_target {
                        theme.input_focus_border
                    } else {
                        theme.row_hover_border
                    },
                ),
                StrokeKind::Inside,
            );
        }
        if scheduled_today {
            paint_checkbox(
                ui.painter(),
                check_rect,
                ct,
                main_resp.hovered() || main_resp.has_focus(),
                theme,
                s,
            );
        } else {
            paint_schedule_dot(
                ui.painter(),
                check_rect,
                main_resp.hovered() || is_editing_target,
                theme,
                s,
            );
        }
        let text_right = if row_hovered {
            (more_rect.left() - 4.0 * s).max(text_left + 12.0 * s)
        } else {
            (row.right() - 8.0 * s).max(text_left + 12.0 * s)
        };
        let label_rect = Rect::from_min_max(
            Pos2::new(text_left, row.top()),
            Pos2::new(text_right, row.bottom()),
        );
        paint_task_name(ui, label_rect, item, text_ct, due_undone, theme, s);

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
    } else if main_resp.clicked() {
        if scheduled_today {
            Some(TodoAction::Toggle(index))
        } else {
            Some(TodoAction::OpenMenu(index))
        }
    } else {
        None
    }
}
