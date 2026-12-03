//! 日程编辑器弹出式月历日期选择器与滚轮时间选择器。

use super::super::tab_helpers::island_pill_btn_role;
use super::super::*;
use super::{
    calendar_action, calendar_label, parse_hm_clamped, parse_ymd_or_fallback,
    CalendarComposerDraft, CalendarPageTheme, ComposerPickerKind, ComposerPickerState,
};
use crate::assist::calendar::{month_grid, month_start, shift_month};
use crate::ui::island_paint::PageDomainColors;
use crate::ui::theme::{linear_premul, linear_scale_alpha, tfont, tfont_w, Surface, TypeRole};
use chrono::{Datelike, NaiveDate};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_composer_date_picker(
    ui: &mut egui::Ui,
    draft: &mut CalendarComposerDraft,
    picker: &mut ComposerPickerState,
    today: NaiveDate,
    selected_day: NaiveDate,
    skin: &DesktopSkinPalette,
    theme: CalendarPageTheme,
    dom: &PageDomainColors,
    opaque_accent: Color32,
    idle_stroke: Color32,
    s: f32,
) -> bool {
    let is_start = picker.kind == ComposerPickerKind::StartDate;
    let current_date = if is_start {
        parse_ymd_or_fallback(&draft.start_date, selected_day)
    } else {
        let start_fb = parse_ymd_or_fallback(&draft.start_date, selected_day);
        parse_ymd_or_fallback(&draft.end_date, start_fb)
    };
    let apply_picked_day = |draft: &mut CalendarComposerDraft, day: NaiveDate| {
        let ymd = day.format("%Y-%m-%d").to_string();
        if is_start {
            draft.start_date = ymd.clone();
            let cur_end = parse_ymd_or_fallback(&draft.end_date, day);
            if day > cur_end {
                draft.end_date = ymd;
            }
        } else {
            draft.end_date = ymd.clone();
            let cur_start = parse_ymd_or_fallback(&draft.start_date, day);
            if day < cur_start {
                draft.start_date = ymd;
            }
        }
    };

    let w = ui.available_width();

    // Header row (17.0 * s): left title | right month switcher + "今天" chip
    let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(w, 17.0 * s), Sense::hover());
    let title_lbl = if is_start { "开始日期" } else { "结束日期" };

    let today_w = ui
        .painter()
        .layout_no_wrap(
            "今天".to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        )
        .size()
        .x
        + 11.0 * s;
    let today_rect = Rect::from_min_max(
        Pos2::new(hdr_rect.right() - today_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(hdr_rect.right(), hdr_rect.bottom() - 0.5 * s),
    );
    let today_resp = ui
        .interact(
            today_rect,
            ui.make_persistent_id("cal_picker_today_btn"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    today_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "今天")
    });
    let today_bg = if today_resp.hovered() || today_resp.has_focus() {
        dom.chip_hover
    } else {
        dom.chip_bg
    };
    let today_bg_solid = Color32::from_rgb(today_bg.r(), today_bg.g(), today_bg.b());
    ui.painter()
        .rect_filled(today_rect, today_rect.height() * 0.5, today_bg_solid);
    let today_ink = ensure_contrast_over(opaque_accent, today_bg_solid, 4.5);
    calendar_label(
        ui,
        today_rect,
        "今天",
        TypeRole::Caption,
        Weight::Medium,
        today_ink,
        true,
    );
    if today_resp.clicked() {
        picker.view_month = month_start(today);
        apply_picked_day(draft, today);
        return false;
    }

    let nav_w = 16.0 * s;
    let next_rect = Rect::from_min_max(
        Pos2::new(today_rect.left() - 5.0 * s - nav_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(today_rect.left() - 5.0 * s, hdr_rect.bottom() - 0.5 * s),
    );
    let month_text = format!("{}年{}月", picker.view_month.year(), picker.view_month.month());
    let month_w = ui
        .painter()
        .layout_no_wrap(
            month_text.clone(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            theme.primary,
        )
        .size()
        .x
        + 8.0 * s;
    let month_rect = Rect::from_min_max(
        Pos2::new(next_rect.left() - month_w, hdr_rect.top()),
        Pos2::new(next_rect.left(), hdr_rect.bottom()),
    );
    let prev_rect = Rect::from_min_max(
        Pos2::new(month_rect.left() - nav_w, hdr_rect.top() + 0.5 * s),
        Pos2::new(month_rect.left(), hdr_rect.bottom() - 0.5 * s),
    );
    if calendar_action(ui, prev_rect, "‹", TypeRole::Caption, theme, s).clicked() {
        picker.view_month = shift_month(picker.view_month, -1);
    }
    calendar_label(
        ui,
        month_rect,
        &month_text,
        TypeRole::Caption,
        Weight::Medium,
        theme.primary,
        true,
    );
    if calendar_action(ui, next_rect, "›", TypeRole::Caption, theme, s).clicked() {
        picker.view_month = shift_month(picker.view_month, 1);
    }

    let title_rect = Rect::from_min_max(
        hdr_rect.min,
        Pos2::new(
            (prev_rect.left() - 4.0 * s).max(hdr_rect.left() + 44.0 * s),
            hdr_rect.bottom(),
        ),
    );
    calendar_label(
        ui,
        title_rect,
        title_lbl,
        TypeRole::Callout,
        Weight::Medium,
        theme.primary,
        false,
    );

    ui.add_space(2.0 * s);

    // Compact 7x6 month grid card (93.0 * s)
    let (grid_card, _) = ui.allocate_exact_size(Vec2::new(w, 93.0 * s), Sense::hover());
    ui.painter().rect_filled(grid_card, 8.0 * s, dom.card_bg);
    ui.painter().rect_stroke(
        grid_card,
        8.0 * s,
        Stroke::new((1.0_f32 * s).max(1.0_f32), idle_stroke),
        StrokeKind::Inside,
    );

    if ui.rect_contains_pointer(grid_card) {
        super::super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new("peeko_cal_picker_month_wheel");
            let (mut accum, mut last_at, mut last_step_at, mut last_step_pass) = ctx
                .data(|d| d.get_temp::<(f32, f64, f64, u64)>(wheel_id))
                .unwrap_or((0.0, 0.0, -1.0, u64::MAX));
            if (now_t > 0.0 && (now_t - last_at).abs() > 0.18) || accum * scroll < 0.0 {
                accum = 0.0;
            }
            last_at = now_t;
            accum += scroll;
            let step_ready = pass_nr != last_step_pass
                && (now_t <= 0.0
                    || last_step_at < 0.0
                    || (now_t - last_step_at).abs() >= 0.10);
            if accum.abs() >= 8.0 && step_ready {
                let delta_month = if accum < 0.0 { 1 } else { -1 };
                accum = 0.0;
                last_step_at = now_t;
                last_step_pass = pass_nr;
                picker.view_month = shift_month(picker.view_month, delta_month);
                ctx.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
            ctx.data_mut(|d| {
                d.insert_temp(wheel_id, (accum, last_at, last_step_at, last_step_pass));
            });
        }
    }

    let grid_left = grid_card.left() + 4.0 * s;
    let grid_w = (grid_card.width() - 8.0 * s).max(140.0 * s);
    let cell_w = grid_w / 7.0;
    let wd_top = grid_card.top() + 1.5 * s;
    let wd_h = 11.5 * s;
    for (col, label) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        calendar_label(
            ui,
            Rect::from_min_size(
                Pos2::new(grid_left + col as f32 * cell_w, wd_top),
                Vec2::new(cell_w, wd_h),
            ),
            label,
            TypeRole::Axis,
            Weight::Regular,
            theme.secondary,
            true,
        );
    }

    let days_top = wd_top + wd_h;
    let row_h = ((grid_card.bottom() - 2.0 * s) - days_top) / 6.0;
    let pill_w = (cell_w - 6.0 * s).clamp(20.0 * s, 30.0 * s);
    let pill_h = (row_h - 1.0 * s).max(11.5 * s);
    let pill_r = 4.2 * s;
    let card_rgb = Color32::from_rgb(dom.card_bg.r(), dom.card_bg.g(), dom.card_bg.b());
    let active_ink = ensure_contrast_over(theme.on_selection, opaque_accent, 4.5);
    let today_ring_ink = ensure_contrast_over(opaque_accent, card_rgb, 4.5);

    for (index, day) in month_grid(picker.view_month).into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(
                grid_left + (index % 7) as f32 * cell_w,
                days_top + (index / 7) as f32 * row_h,
            ),
            Vec2::new(cell_w, row_h),
        );
        let hit = ui
            .interact(cell, ui.id().with(("cal_picker_day", day)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let active = day == current_date;
        let is_today = day == today;
        hit.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                active,
                day.format("%Y年%m月%d日").to_string(),
            )
        });
        let pill = Rect::from_center_size(cell.center(), Vec2::new(pill_w, pill_h));
        if active {
            ui.painter().rect_filled(pill, pill_r, opaque_accent);
        } else if hit.hovered() {
            ui.painter().rect_filled(pill, pill_r, skin.hover_fill);
        }
        if (is_today && !active) || hit.has_focus() {
            let stroke_col = if active { active_ink } else { opaque_accent };
            ui.painter().rect_stroke(
                pill,
                pill_r,
                Stroke::new((1.0_f32 * s).max(1.0_f32), stroke_col),
                StrokeKind::Inside,
            );
        }
        let ink = if active {
            active_ink
        } else if is_today {
            today_ring_ink
        } else if day.month() != picker.view_month.month() {
            theme.adjacent
        } else {
            theme.primary
        };
        calendar_label(
            ui,
            cell,
            &day.day().to_string(),
            TypeRole::Caption,
            if active || is_today {
                Weight::Medium
            } else {
                Weight::Regular
            },
            ink,
            true,
        );
        if hit.clicked() {
            apply_picked_day(draft, day);
            return false;
        }
    }

    ui.add_space(3.0 * s);

    // Footer row (19.0 * s): left selected preview | right "取消"
    let mut canceled = false;
    split_row(
        ui,
        19.0 * s,
        |ui| {
            let preview = format!("已选 {}", current_date.format("%Y-%m-%d"));
            let g = ui.painter().layout_no_wrap(
                preview,
                tfont(Surface::Panel, TypeRole::Caption, s),
                theme.secondary,
            );
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                theme.secondary,
            );
        },
        |ui| {
            if island_pill_btn_role(
                ui,
                "cal_date_picker_cancel",
                "取消",
                TypeRole::Caption,
                Weight::Regular,
                18.5 * s,
                9.5 * s,
                dom.chip_bg,
                dom.chip_hover,
                theme.secondary,
                s,
            )
            .clicked()
            {
                canceled = true;
            }
        },
    );
    !canceled
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_composer_time_wheel_picker(
    ui: &mut egui::Ui,
    draft: &mut CalendarComposerDraft,
    picker: &mut ComposerPickerState,
    selected_day: NaiveDate,
    enter_pressed: bool,
    skin: &DesktopSkinPalette,
    theme: CalendarPageTheme,
    dom: &PageDomainColors,
    opaque_accent: Color32,
    idle_stroke: Color32,
    s: f32,
) -> bool {
    let is_start = picker.kind == ComposerPickerKind::StartTime;
    let w = ui.available_width();

    // Header row (17.0 * s): top-left "开始时间"/"结束时间" | top-right date & live time preview
    let (hdr_rect, _) = ui.allocate_exact_size(Vec2::new(w, 17.0 * s), Sense::hover());
    let title_lbl = if is_start { "开始时间" } else { "结束时间" };
    let active_ymd = if is_start {
        &draft.start_date
    } else {
        &draft.end_date
    };
    let preview_txt = format!(
        "{}  {:02}:{:02}",
        active_ymd, picker.draft_hour, picker.draft_minute
    );
    let preview_w = ui
        .painter()
        .layout_no_wrap(
            preview_txt.clone(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            theme.secondary,
        )
        .size()
        .x
        + 4.0 * s;
    let preview_rect = Rect::from_min_max(
        Pos2::new((hdr_rect.right() - preview_w).max(hdr_rect.left() + 60.0 * s), hdr_rect.top()),
        hdr_rect.max,
    );
    let title_rect = Rect::from_min_max(
        hdr_rect.min,
        Pos2::new(
            (preview_rect.left() - 6.0 * s).max(hdr_rect.left() + 52.0 * s),
            hdr_rect.bottom(),
        ),
    );
    calendar_label(
        ui,
        title_rect,
        title_lbl,
        TypeRole::Callout,
        Weight::Medium,
        theme.primary,
        false,
    );
    calendar_label(
        ui,
        preview_rect,
        &preview_txt,
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );

    ui.add_space(2.5 * s);

    // Center sleek rounded wheel card (91.0 * s)
    let (wheel_row, _) = ui.allocate_exact_size(Vec2::new(w, 91.0 * s), Sense::hover());
    let card_w = (w * 0.80).clamp(184.0 * s, 268.0 * s).min(w);
    let wheel_card = Rect::from_center_size(wheel_row.center(), Vec2::new(card_w, wheel_row.height()));

    let panel_rgb = Color32::from_rgb(theme.panel.r(), theme.panel.g(), theme.panel.b());
    let well_rgb = Color32::from_rgb(
        skin.segmented_well.r(),
        skin.segmented_well.g(),
        skin.segmented_well.b(),
    );
    let wheel_well_bg = mix_rgb(panel_rgb, well_rgb, 0.45);
    let wheel_well_fill = if theme.panel.a() < 255 {
        linear_premul(wheel_well_bg, 0.58)
    } else {
        wheel_well_bg
    };
    ui.painter().rect_filled(wheel_card, 9.0 * s, wheel_well_fill);
    ui.painter().rect_stroke(
        wheel_card,
        9.0 * s,
        Stroke::new((1.0_f32 * s).max(1.0_f32), idle_stroke),
        StrokeKind::Inside,
    );

    if ui.rect_contains_pointer(wheel_card) {
        super::super::mark_panel_wheel_owned(ui.ctx());
    }

    let sep_w = 16.0 * s;
    let col_pad_x = 8.0 * s;
    let hour_left = wheel_card.left() + col_pad_x;
    let hour_right = wheel_card.center().x - sep_w * 0.5;
    let min_left = wheel_card.center().x + sep_w * 0.5;
    let min_right = wheel_card.right() - col_pad_x;

    // Column headers: "小时" & "分钟"
    let col_hdr_top = wheel_card.top() + 2.5 * s;
    let col_hdr_h = 12.5 * s;
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(hour_left, col_hdr_top),
            Pos2::new(hour_right, col_hdr_top + col_hdr_h),
        ),
        "小时",
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(min_left, col_hdr_top),
            Pos2::new(min_right, col_hdr_top + col_hdr_h),
        ),
        "分钟",
        TypeRole::Caption,
        Weight::Regular,
        theme.secondary,
        true,
    );

    let rows_top = wheel_card.top() + 16.5 * s;
    let rows_bottom = wheel_card.bottom() - 3.5 * s;
    let row_h = (rows_bottom - rows_top) / 5.0;
    let center_y = rows_top + 2.5 * row_h;

    // Unified center highlight band spanning both columns
    let band_rect = Rect::from_center_size(
        Pos2::new(wheel_card.center().x, center_y),
        Vec2::new((wheel_card.width() - 14.0 * s).max(60.0 * s), 17.0 * s),
    );
    ui.painter()
        .rect_filled(band_rect, 5.5 * s, linear_premul(opaque_accent, 0.22));

    let band_eff_bg = mix_rgb(wheel_well_bg, opaque_accent, 0.22);
    let center_ink = ensure_contrast_over(theme.primary, band_eff_bg, 4.5);
    let wheel_secondary = ensure_contrast_over(theme.secondary, wheel_well_bg, 3.5);
    let near_ink = linear_scale_alpha(wheel_secondary, 0.86);
    let far_ink = linear_scale_alpha(wheel_secondary, 0.52);

    // Bold centered ":" separator
    calendar_label(
        ui,
        Rect::from_center_size(
            Pos2::new(wheel_card.center().x, center_y - 0.5 * s),
            Vec2::new(sep_w, 16.0 * s),
        ),
        ":",
        TypeRole::Body,
        Weight::Bold,
        center_ink,
        true,
    );

    let hour_col_rect = Rect::from_min_max(
        Pos2::new(hour_left, rows_top),
        Pos2::new(hour_right, rows_bottom),
    );
    let min_col_rect = Rect::from_min_max(
        Pos2::new(min_left, rows_top),
        Pos2::new(min_right, rows_bottom),
    );

    render_time_wheel_column(
        ui,
        hour_col_rect,
        row_h,
        &mut picker.draft_hour,
        24,
        &mut picker.hour_drag_acc,
        "cal_wheel_hour",
        "小时滚轮",
        center_ink,
        near_ink,
        far_ink,
        skin.hover_fill,
        s,
    );
    render_time_wheel_column(
        ui,
        min_col_rect,
        row_h,
        &mut picker.draft_minute,
        60,
        &mut picker.minute_drag_acc,
        "cal_wheel_minute",
        "分钟滚轮",
        center_ink,
        near_ink,
        far_ink,
        skin.hover_fill,
        s,
    );

    ui.add_space(3.5 * s);

    // Footer row (20.0 * s): left subtle hint | right "取消" & "完成"
    let mut canceled = false;
    let mut confirmed = enter_pressed;
    split_row(
        ui,
        20.0 * s,
        |ui| {
            let g = ui.painter().layout_no_wrap(
                "滚轮或拖动调整".to_owned(),
                tfont(Surface::Panel, TypeRole::Axis, s),
                theme.adjacent,
            );
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                theme.adjacent,
            );
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            if island_pill_btn_role(
                ui,
                "cal_time_picker_done",
                "完成",
                TypeRole::Caption,
                Weight::Medium,
                19.5 * s,
                11.0 * s,
                dom.accent_pill_bg,
                dom.accent_pill_hover,
                dom.accent_pill_fg,
                s,
            )
            .clicked()
            {
                confirmed = true;
            }
            if island_pill_btn_role(
                ui,
                "cal_time_picker_cancel",
                "取消",
                TypeRole::Caption,
                Weight::Regular,
                19.5 * s,
                9.5 * s,
                dom.chip_bg,
                dom.chip_hover,
                theme.secondary,
                s,
            )
            .clicked()
            {
                canceled = true;
            }
        },
    );

    if canceled {
        return false;
    }
    if confirmed {
        let formatted = format!("{:02}:{:02}", picker.draft_hour, picker.draft_minute);
        if is_start {
            draft.start_hm = formatted;
            let start_day = parse_ymd_or_fallback(&draft.start_date, selected_day);
            let end_day = parse_ymd_or_fallback(&draft.end_date, start_day);
            if end_day <= start_day {
                let start_total = picker.draft_hour * 60 + picker.draft_minute;
                let (eh, em) = parse_hm_clamped(
                    &draft.end_hm,
                    (picker.draft_hour + 1).min(23),
                    picker.draft_minute,
                );
                let end_total = eh * 60 + em;
                if end_total <= start_total {
                    let bumped = (start_total + 60).min(23 * 60 + 59);
                    draft.end_hm = format!("{:02}:{:02}", bumped / 60, bumped % 60);
                }
            }
        } else {
            draft.end_hm = formatted;
        }
        return false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn render_time_wheel_column(
    ui: &mut egui::Ui,
    col_rect: Rect,
    row_h: f32,
    value: &mut u32,
    modulus: u32,
    drag_acc: &mut f32,
    salt: &str,
    aria_label: &str,
    center_ink: Color32,
    near_ink: Color32,
    far_ink: Color32,
    hover_fill: Color32,
    s: f32,
) {
    let prev_val = *value;
    let mut col_resp = ui.interact(
        col_rect,
        ui.make_persistent_id(salt),
        Sense::click_and_drag(),
    );
    col_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, aria_label)
    });
    col_resp = if col_resp.dragged() {
        col_resp.on_hover_cursor(CursorIcon::Grabbing)
    } else {
        col_resp.on_hover_cursor(CursorIcon::Grab)
    };

    if ui.rect_contains_pointer(col_rect) {
        super::super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new(("peeko_cal_time_wheel", salt));
            let (mut accum, mut last_at, mut last_step_pass) = ctx
                .data(|d| d.get_temp::<(f32, f64, u64)>(wheel_id))
                .unwrap_or((0.0, 0.0, u64::MAX));
            if (now_t > 0.0 && (now_t - last_at).abs() > 0.25) || accum * scroll < 0.0 {
                accum = 0.0;
            }
            last_at = now_t;
            accum += scroll;
            if accum.abs() >= 12.0 && pass_nr != last_step_pass {
                if accum < 0.0 {
                    *value = (*value + 1) % modulus;
                } else {
                    *value = (*value + modulus - 1) % modulus;
                }
                accum = 0.0;
                last_step_pass = pass_nr;
                ctx.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
            ctx.data_mut(|d| {
                d.insert_temp(wheel_id, (accum, last_at, last_step_pass));
            });
        }
    }

    if col_resp.drag_started() {
        *drag_acc = 0.0;
    }
    if col_resp.dragged() {
        *drag_acc += col_resp.drag_delta().y;
        let step_px = (16.0 * s).max(10.0);
        while drag_acc.abs() >= step_px {
            if *drag_acc < 0.0 {
                *value = (*value + 1) % modulus;
                *drag_acc += step_px;
            } else {
                *value = (*value + modulus - 1) % modulus;
                *drag_acc -= step_px;
            }
        }
    }
    if col_resp.drag_stopped() {
        *drag_acc = 0.0;
    }

    if col_resp.clicked() {
        if let Some(pos) = col_resp
            .interact_pointer_pos()
            .or_else(|| col_resp.hover_pos())
        {
            let row_idx = ((pos.y - col_rect.top()) / row_h).floor() as i32;
            let offset = (row_idx - 2).clamp(-2, 2);
            if offset != 0 {
                *value = ((*value as i32 + offset).rem_euclid(modulus as i32)) as u32;
            }
        }
    }
    if *value != prev_val {
        ui.ctx().request_repaint();
    }

    let hover_pos = if !col_resp.dragged() {
        col_resp.hover_pos()
    } else {
        None
    };
    for offset in -2_i32..=2_i32 {
        let row_idx = (offset + 2) as usize;
        let row_rect = Rect::from_min_size(
            Pos2::new(col_rect.left(), col_rect.top() + row_idx as f32 * row_h),
            Vec2::new(col_rect.width(), row_h),
        );
        let item_val = ((*value as i32 + offset).rem_euclid(modulus as i32)) as u32;
        if offset != 0 && hover_pos.is_some_and(|p| row_rect.contains(p)) {
            let hover_pill = Rect::from_center_size(
                row_rect.center(),
                Vec2::new(
                    (col_rect.width() - 8.0 * s).max(28.0 * s),
                    (row_h - 1.0 * s).max(11.0 * s),
                ),
            );
            ui.painter().rect_filled(hover_pill, 4.0 * s, hover_fill);
        }
        let (role, weight, ink) = match offset.abs() {
            0 => (TypeRole::Body, Weight::Bold, center_ink),
            1 => (TypeRole::Caption, Weight::Regular, near_ink),
            _ => (TypeRole::Axis, Weight::Regular, far_ink),
        };
        calendar_label(
            ui,
            row_rect,
            &format!("{item_val:02}"),
            role,
            weight,
            ink,
            true,
        );
    }
}
