//! 本机日程内联新建/编辑全页编辑器（保留焦点探测与弹窗日期/时间选择器联动）。

use super::super::tab_helpers::{island_pill_btn_role, text_edit_wants_focus};
use super::super::*;
use super::pickers::{render_composer_date_picker, render_composer_time_wheel_picker};
use super::{
    calendar_label, local_day_hms_ts, parse_hm_clamped, parse_ymd_or_fallback,
    CalendarComposerDraft, CalendarPageTheme, ComposerPickerKind, ComposerPickerState,
    REMIND_CHIPS,
};
use crate::assist::calendar::month_start;
use crate::ui::island_paint::PageDomainColors;
use crate::ui::theme::{linear_premul, tfont, tfont_w, Surface, TypeRole};
use chrono::NaiveDate;

fn paint_mini_calendar_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let sw = (size * 0.10).clamp(0.9, 1.25);
    let body = Rect::from_center_size(
        center + Vec2::new(0.0, size * 0.06),
        Vec2::new(size * 0.84, size * 0.74),
    );
    painter.rect_stroke(body, size * 0.16, Stroke::new(sw, color), StrokeKind::Middle);
    let bar_y = body.top() + body.height() * 0.34;
    painter.line_segment(
        [Pos2::new(body.left(), bar_y), Pos2::new(body.right(), bar_y)],
        Stroke::new(sw, color),
    );
    let pin_top = body.top() - size * 0.15;
    let pin_bot = body.top() + size * 0.08;
    for frac in [0.28_f32, 0.72_f32] {
        let px = body.left() + body.width() * frac;
        painter.line_segment(
            [Pos2::new(px, pin_top), Pos2::new(px, pin_bot)],
            Stroke::new(sw, color),
        );
    }
}

fn paint_mini_clock_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let sw = (size * 0.10).clamp(0.9, 1.25);
    let r = size * 0.42;
    painter.circle_stroke(center, r, Stroke::new(sw, color));
    painter.line_segment(
        [center, Pos2::new(center.x, center.y - r * 0.56)],
        Stroke::new(sw, color),
    );
    painter.line_segment(
        [center, Pos2::new(center.x + r * 0.46, center.y + r * 0.16)],
        Stroke::new(sw, color),
    );
}

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_calendar_full_composer(
        &mut self,
        ui: &mut egui::Ui,
        today: NaiveDate,
        selected_day: NaiveDate,
        skin: &DesktopSkinPalette,
        theme: CalendarPageTheme,
        dom: &PageDomainColors,
        s: f32,
        draft_id: Id,
        out: &mut PawFrameOutput,
    ) {
        let mut draft = ui
            .ctx()
            .data(|d| d.get_temp::<CalendarComposerDraft>(draft_id))
            .unwrap_or_else(|| {
                let ymd = selected_day.format("%Y-%m-%d").to_string();
                CalendarComposerDraft {
                    start_date: ymd.clone(),
                    end_date: ymd,
                    start_hm: "09:30".into(),
                    end_hm: "10:30".into(),
                    focus_title_once: true,
                    ..Default::default()
                }
            });

        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let label_w = 32.0 * s;
        let label_gap = 4.0 * s;
        let opaque_accent = Color32::from_rgb(dom.accent.r(), dom.accent.g(), dom.accent.b());
        let idle_stroke = mix_rgb(dom.card_bg, theme.line, 0.75);
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let enter_pressed = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));
        let can_save_title = !draft.title.trim().is_empty();

        let mut do_save = false;
        let mut do_cancel = false;
        let mut do_delete = false;

        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            if draft.picker.is_some() {
                draft.picker = None;
            } else {
                do_cancel = true;
            }
        }

        if let Some(mut picker) = draft.picker {
            let keep_open = match picker.kind {
                ComposerPickerKind::StartDate | ComposerPickerKind::EndDate => {
                    render_composer_date_picker(
                        ui,
                        &mut draft,
                        &mut picker,
                        today,
                        selected_day,
                        skin,
                        theme,
                        dom,
                        opaque_accent,
                        idle_stroke,
                        s,
                    )
                }
                ComposerPickerKind::StartTime | ComposerPickerKind::EndTime => {
                    render_composer_time_wheel_picker(
                        ui,
                        &mut draft,
                        &mut picker,
                        selected_day,
                        enter_pressed,
                        skin,
                        theme,
                        dom,
                        opaque_accent,
                        idle_stroke,
                        s,
                    )
                }
            };
            draft.picker = if keep_open { Some(picker) } else { None };
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
            return;
        }

        let paint_row_label = |ui: &egui::Ui, row_rect: Rect, text: &str| {
            let lbl_rect = Rect::from_min_size(row_rect.min, Vec2::new(label_w, row_rect.height()));
            calendar_label(
                ui,
                lbl_rect,
                text,
                TypeRole::Footnote,
                Weight::Regular,
                theme.secondary,
                false,
            );
        };

        let open_picker =
            |ui: &egui::Ui, draft: &mut CalendarComposerDraft, kind: ComposerPickerKind| {
                if draft.picker.is_some_and(|p| p.kind == kind) {
                    draft.picker = None;
                    return;
                }
                if let Some(fid) = ui.ctx().memory(|m| m.focused()) {
                    ui.ctx().memory_mut(|m| m.surrender_focus(fid));
                }
                let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
                let end_day = parse_ymd_or_fallback(&draft.end_date, start_day);
                let (sh, sm) = parse_hm_clamped(&draft.start_hm, 9, 30);
                let (eh, em) = parse_hm_clamped(&draft.end_hm, (sh + 1).min(23), sm);
                let state = match kind {
                    ComposerPickerKind::StartDate => ComposerPickerState {
                        kind,
                        view_month: month_start(start_day),
                        draft_hour: sh,
                        draft_minute: sm,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::EndDate => ComposerPickerState {
                        kind,
                        view_month: month_start(end_day),
                        draft_hour: eh,
                        draft_minute: em,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::StartTime => ComposerPickerState {
                        kind,
                        view_month: month_start(start_day),
                        draft_hour: sh,
                        draft_minute: sm,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                    ComposerPickerKind::EndTime => ComposerPickerState {
                        kind,
                        view_month: month_start(end_day),
                        draft_hour: eh,
                        draft_minute: em,
                        hour_drag_acc: 0.0,
                        minute_drag_acc: 0.0,
                    },
                };
                draft.picker = Some(state);
                ui.ctx().request_repaint();
            };

        // Helper closure for Date/Time pill with clickable right-side vector icon button.
        // Returns (enter_submitted, picker_btn_clicked).
        let render_icon_input_pill =
            |ui: &mut egui::Ui,
             rect: Rect,
             id_salt: &str,
             buf: &mut String,
             hint: &str,
             is_clock: bool,
             picker_active: bool,
             aria_label: &str|
             -> (bool, bool) {
                let radius = 6.5 * s;
                ui.painter().rect_filled(rect, radius, dom.card_bg);
                let icon_w = 22.0 * s;
                let icon_rect = Rect::from_min_max(
                    Pos2::new((rect.right() - icon_w).max(rect.left()), rect.top() + 1.0 * s),
                    Pos2::new(rect.right() - 1.0 * s, rect.bottom() - 1.0 * s),
                );
                let icon_center = icon_rect.center();
                let edit_h = 15.0 * s;
                let inner = Rect::from_min_max(
                    Pos2::new(rect.left() + 8.0 * s, rect.center().y - edit_h * 0.5),
                    Pos2::new(
                        (icon_rect.left() - 1.0 * s).max(rect.left() + 24.0 * s),
                        rect.center().y + edit_h * 0.5,
                    ),
                );
                let resp = ui
                    .allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.push_id(id_salt, |ui| {
                            ui.add_sized(
                                inner.size(),
                                egui::TextEdit::singleline(buf)
                                    .frame(false)
                                    .margin(egui::Margin::ZERO)
                                    .hint_text(hint)
                                    .font(tfont(Surface::Panel, TypeRole::Caption, s))
                                    .text_color(theme.primary),
                            )
                        })
                        .inner
                    })
                    .inner;
                let icon_resp = ui
                    .interact(
                        icon_rect,
                        ui.make_persistent_id((id_salt, "picker_btn")),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                icon_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, aria_label)
                });
                if picker_active {
                    ui.painter().rect_filled(
                        icon_rect.shrink(1.0 * s),
                        4.5 * s,
                        linear_premul(opaque_accent, 0.16),
                    );
                } else if icon_resp.hovered() || icon_resp.has_focus() {
                    ui.painter()
                        .rect_filled(icon_rect.shrink(1.0 * s), 4.5 * s, skin.hover_fill);
                }
                let stroke_col = if text_edit_wants_focus(&resp) || picker_active {
                    opaque_accent
                } else {
                    idle_stroke
                };
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new((1.0_f32 * s).max(1.0_f32), stroke_col),
                    StrokeKind::Inside,
                );
                let submitted =
                    (resp.has_focus() || resp.lost_focus()) && enter_pressed && can_save_title;

                let icon_col = if picker_active || icon_resp.hovered() {
                    opaque_accent
                } else {
                    theme.secondary
                };
                if is_clock {
                    paint_mini_clock_icon(ui.painter(), icon_center, 10.0 * s, icon_col);
                } else {
                    paint_mini_calendar_icon(ui.painter(), icon_center, 10.0 * s, icon_col);
                }
                (submitted, icon_resp.clicked())
            };

        // ==================== Row 1: 名称 ====================
        let (row1, _) = ui.allocate_exact_size(Vec2::new(w, 22.0 * s), Sense::hover());
        paint_row_label(ui, row1, "名称");
        let title_box = Rect::from_min_max(
            Pos2::new(row1.left() + label_w + label_gap, row1.top()),
            row1.max,
        );
        ui.painter().rect_filled(title_box, 7.0 * s, dom.card_bg);
        let title_edit_h = 15.5 * s;
        let title_inner = Rect::from_min_max(
            Pos2::new(
                title_box.left() + 8.5 * s,
                title_box.center().y - title_edit_h * 0.5,
            ),
            Pos2::new(
                title_box.right() - 8.5 * s,
                title_box.center().y + title_edit_h * 0.5,
            ),
        );
        let title_resp = ui
            .allocate_new_ui(egui::UiBuilder::new().max_rect(title_inner), |ui| {
                ui.push_id("cal_comp_title", |ui| {
                    ui.add_sized(
                        title_inner.size(),
                        egui::TextEdit::singleline(&mut draft.title)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .hint_text("输入日程名称…")
                            .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                            .text_color(theme.primary),
                    )
                })
                .inner
            })
            .inner;
        if draft.focus_title_once {
            title_resp.request_focus();
            draft.focus_title_once = false;
        }
        let title_stroke = if text_edit_wants_focus(&title_resp) {
            opaque_accent
        } else {
            idle_stroke
        };
        ui.painter().rect_stroke(
            title_box,
            7.0 * s,
            Stroke::new((1.0_f32 * s).max(1.0_f32), title_stroke),
            StrokeKind::Inside,
        );
        if (title_resp.has_focus() || title_resp.lost_focus()) && enter_pressed && can_save_title {
            do_save = true;
        }

        ui.add_space(4.5 * s);

        // Shared horizontal geometry for Row 2 & Row 3 Date/Time columns
        let fields_left = row1.left() + label_w + label_gap;
        let fields_w = (w - label_w - label_gap).max(160.0 * s);
        let col_gap = 6.0 * s;
        let date_w = (fields_w - col_gap) * 0.56;
        let time_w = (fields_w - col_gap - date_w).max(60.0 * s);

        // ==================== Row 2: 开始 ====================
        let (row2, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row2, "开始");
        let start_date_rect = Rect::from_min_size(
            Pos2::new(fields_left, row2.top()),
            Vec2::new(date_w, row2.height()),
        );
        let (sub_sd, clk_sd) = render_icon_input_pill(
            ui,
            start_date_rect,
            "cal_start_date",
            &mut draft.start_date,
            "YYYY-MM-DD",
            false,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::StartDate),
            "选择开始日期",
        );
        do_save |= sub_sd;
        if clk_sd {
            open_picker(ui, &mut draft, ComposerPickerKind::StartDate);
        }
        let start_time_rect = Rect::from_min_size(
            Pos2::new(start_date_rect.right() + col_gap, row2.top()),
            Vec2::new(time_w, row2.height()),
        );
        let (sub_st, clk_st) = render_icon_input_pill(
            ui,
            start_time_rect,
            "cal_start_hm",
            &mut draft.start_hm,
            "20:00",
            true,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::StartTime),
            "选择开始时间",
        );
        do_save |= sub_st;
        if clk_st {
            open_picker(ui, &mut draft, ComposerPickerKind::StartTime);
        }

        ui.add_space(4.5 * s);

        // ==================== Row 3: 结束 ====================
        let (row3, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row3, "结束");
        let end_date_rect = Rect::from_min_size(
            Pos2::new(fields_left, row3.top()),
            Vec2::new(date_w, row3.height()),
        );
        let (sub_ed, clk_ed) = render_icon_input_pill(
            ui,
            end_date_rect,
            "cal_end_date",
            &mut draft.end_date,
            "YYYY-MM-DD",
            false,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::EndDate),
            "选择结束日期",
        );
        do_save |= sub_ed;
        if clk_ed {
            open_picker(ui, &mut draft, ComposerPickerKind::EndDate);
        }
        let end_time_rect = Rect::from_min_size(
            Pos2::new(end_date_rect.right() + col_gap, row3.top()),
            Vec2::new(time_w, row3.height()),
        );
        let (sub_et, clk_et) = render_icon_input_pill(
            ui,
            end_time_rect,
            "cal_end_hm",
            &mut draft.end_hm,
            "21:00",
            true,
            draft
                .picker
                .is_some_and(|p| p.kind == ComposerPickerKind::EndTime),
            "选择结束时间",
        );
        do_save |= sub_et;
        if clk_et {
            open_picker(ui, &mut draft, ComposerPickerKind::EndTime);
        }

        ui.add_space(4.5 * s);

        // ==================== Row 4: 提醒 (5 枚预设胶囊同行) ====================
        let (row4, _) = ui.allocate_exact_size(Vec2::new(w, 21.0 * s), Sense::hover());
        paint_row_label(ui, row4, "提醒");
        let chip_gap = 4.0 * s;
        let chip_h = 19.5 * s;
        let chip_top = row4.center().y - chip_h * 0.5;
        let chip_galleys: Vec<_> = REMIND_CHIPS
            .iter()
            .map(|&(lbl, val)| {
                let selected = draft.remind_choice == val;
                let weight = if selected {
                    Weight::Medium
                } else {
                    Weight::Regular
                };
                let fg = if selected {
                    dom.accent_pill_fg
                } else {
                    theme.secondary
                };
                ui.painter().layout_no_wrap(
                    lbl.to_owned(),
                    tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
                    fg,
                )
            })
            .collect();
        let total_chip_text_w: f32 = chip_galleys.iter().map(|g| g.size().x).sum();
        let chips_avail_w = (row4.right() - fields_left).max(120.0 * s);
        let chip_pad_x = ((chips_avail_w - total_chip_text_w - chip_gap * 4.0) / 10.0)
            .clamp(3.0 * s, 8.0 * s);
        let mut chip_x = fields_left;
        for (idx, (&(lbl, val), galley)) in REMIND_CHIPS.iter().zip(chip_galleys).enumerate() {
            let selected = draft.remind_choice == val;
            let chip_w = galley.size().x + chip_pad_x * 2.0;
            let chip_rect = Rect::from_min_size(Pos2::new(chip_x, chip_top), Vec2::new(chip_w, chip_h));
            let resp = ui
                .interact(chip_rect, ui.id().with(("cal_comp_rem_chip", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, lbl)
            });
            let bg = if selected {
                if resp.hovered() {
                    dom.accent_pill_hover
                } else {
                    dom.accent_pill_bg
                }
            } else if resp.hovered() {
                dom.chip_hover
            } else {
                dom.chip_bg
            };
            let fg = if selected {
                dom.accent_pill_fg
            } else {
                theme.secondary
            };
            ui.painter().rect_filled(
                chip_rect,
                chip_h * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
            paint_crisp_galley(
                ui.painter(),
                chip_rect.center() - galley.mesh_bounds.center().to_vec2(),
                galley,
                fg,
            );
            if resp.clicked() {
                draft.remind_choice = val;
            }
            chip_x = chip_rect.right() + chip_gap;
        }

        // Subtle divider before action footer
        ui.add_space(3.5 * s);
        let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0 * s), Sense::hover());
        ui.painter().hline(
            sep_rect.x_range(),
            sep_rect.center().y,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(theme.line.r(), theme.line.g(), theme.line.b(), 95),
            ),
        );
        ui.add_space(4.0 * s);

        // ==================== Row 5: Hint & Action Footer ====================
        split_row(
            ui,
            22.0 * s,
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                if draft.uid.is_some() {
                    let del_lbl = if draft.confirm_delete {
                        "确认删除"
                    } else {
                        "删除"
                    };
                    let del_bg = if draft.confirm_delete {
                        Color32::from_rgb(120, 28, 36)
                    } else {
                        dom.chip_bg
                    };
                    let del_hover = if draft.confirm_delete {
                        Color32::from_rgb(148, 36, 46)
                    } else {
                        dom.chip_hover
                    };
                    let del_fg = if draft.confirm_delete {
                        Color32::WHITE
                    } else {
                        skin.coral
                    };
                    if island_pill_btn_role(
                        ui,
                        "cal_comp_del",
                        del_lbl,
                        TypeRole::Caption,
                        Weight::Medium,
                        20.5 * s,
                        8.0 * s,
                        del_bg,
                        del_hover,
                        del_fg,
                        s,
                    )
                    .clicked()
                    {
                        if draft.confirm_delete {
                            do_delete = true;
                        } else {
                            draft.confirm_delete = true;
                        }
                    }
                }
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                let can_save = !draft.title.trim().is_empty();
                let save_bg = if can_save {
                    dom.accent_pill_bg
                } else {
                    dom.chip_bg
                };
                let save_hov = if can_save {
                    dom.accent_pill_hover
                } else {
                    dom.chip_bg
                };
                let save_fg = if can_save {
                    dom.accent_pill_fg
                } else {
                    skin.text_muted
                };
                if island_pill_btn_role(
                    ui,
                    "cal_comp_save",
                    "保存到本机",
                    TypeRole::Caption,
                    Weight::Medium,
                    21.0 * s,
                    10.5 * s,
                    save_bg,
                    save_hov,
                    save_fg,
                    s,
                )
                .clicked()
                    && can_save
                {
                    do_save = true;
                }
                if island_pill_btn_role(
                    ui,
                    "cal_comp_cancel",
                    "取消",
                    TypeRole::Caption,
                    Weight::Regular,
                    21.0 * s,
                    9.5 * s,
                    dom.chip_bg,
                    dom.chip_hover,
                    theme.secondary,
                    s,
                )
                .clicked()
                {
                    do_cancel = true;
                }
            },
        );

        if do_delete {
            if let Some(uid) = draft.uid.take() {
                out.commands
                    .push(StageCommand::RemoveLocalCalendarEvent(uid));
            }
            self.calendar_composer_open = false;
            ui.ctx()
                .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
            return;
        }
        if do_cancel {
            self.calendar_composer_open = false;
            ui.ctx()
                .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
            return;
        }
        if do_save {
            let clean_title = draft.title.trim().to_string();
            if !clean_title.is_empty() {
                let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
                let end_day = parse_ymd_or_fallback(&draft.end_date, start_day).max(start_day);
                let (sh, sm) = parse_hm_clamped(&draft.start_hm, 9, 30);
                let (eh, em) = parse_hm_clamped(&draft.end_hm, (sh + 1).min(23), sm);
                let start_unix = local_day_hms_ts(start_day, sh, sm);
                let raw_en = local_day_hms_ts(end_day, eh, em);
                let end_unix = Some(if raw_en > start_unix {
                    raw_en
                } else {
                    start_unix + 3600
                });
                out.commands.push(StageCommand::UpsertLocalCalendarEvent {
                    uid: draft.uid.take(),
                    title: clean_title,
                    start_unix,
                    end_unix,
                    all_day: false,
                    location: draft.location.trim().to_string(),
                    reminder_choice: draft.remind_choice,
                });
                self.calendar_selected_day = Some(start_day);
                self.calendar_view_month = Some(month_start(start_day));
                self.calendar_composer_open = false;
                ui.ctx()
                    .data_mut(|d| d.remove::<CalendarComposerDraft>(draft_id));
                return;
            }
        }

        ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
    }
}
