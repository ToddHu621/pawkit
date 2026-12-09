//! 日程分页核心视图：当日日程流（含空态与已结束折叠）与 7×6 交互月历网格。

use super::super::*;
use super::{
    calendar_action, calendar_label, empty_calendar_art, CalendarComposerDraft, CalendarPageTheme,
};
use crate::assist::calendar::{
    events_on_day, month_grid, month_start, occurs_on, shift_month, CalendarEvent, CalendarSource,
};
use crate::ui::theme::{tfont, Surface, TypeRole};
use chrono::{Datelike, NaiveDate};

fn calendar_time_span(event: &CalendarEvent) -> String {
    let start = event.short_time();
    if event.all_day {
        return start;
    }
    event
        .end_unix
        .and_then(|end| DateTime::from_timestamp(end, 0))
        .map(|end| format!("{start} – {}", end.with_timezone(&Local).format("%H:%M")))
        .unwrap_or(start)
}

fn event_has_ended(ev: &CalendarEvent, now_unix: i64) -> bool {
    let end = ev.end_unix.unwrap_or(if ev.all_day {
        ev.start_unix + 86_400
    } else {
        ev.start_unix + 1800
    });
    end <= now_unix
}

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_calendar_agenda(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        body: &PawPanelBodyData<'_>,
        all_events: &[CalendarEvent],
        selected: NaiveDate,
        month: NaiveDate,
        theme: CalendarPageTheme,
        s: f32,
        draft_id: Id,
        out: &mut PawFrameOutput,
    ) {
        let today = body.now.date_naive();
        let now = body.now.timestamp();
        let day_events = events_on_day(all_events, selected);
        let ended_today = selected == today && day_events.iter().any(|ev| event_has_ended(ev, now));
        let visible: Vec<_> = day_events
            .into_iter()
            .filter(|ev| selected != today || self.calendar_show_ended || !event_has_ended(ev, now))
            .collect();
        let problem = body.calendar.filter(|c| {
            matches!(
                c.status,
                CalendarConnectionStatus::AuthRequired | CalendarConnectionStatus::Error
            )
        });
        let has_feed = !body.settings.calendar_ics_url.trim().is_empty()
            || !body.settings.calendar_local_ics_path.trim().is_empty();

        // 顶部单行紧凑栏（20.0 * s）：左侧日期标题，右侧按实际测宽自右向左排布操作按钮
        let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 20.0 * s));
        let action_role = TypeRole::Caption;
        let action_font = tfont(Surface::Panel, action_role, s);
        let measure_btn_w = |ui: &egui::Ui, label: &str| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), action_font.clone(), theme.secondary)
                .size()
                .x
                + 7.0 * s
        };
        let mut right_cursor = header.right();
        let btn_top = header.top() + 1.5 * s;
        let btn_bottom = header.bottom() - 1.5 * s;

        if selected != today || month != month_start(today) {
            let label = "↶ 回今天";
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                self.calendar_selected_day = Some(today);
                self.calendar_view_month = Some(month_start(today));
                self.calendar_show_ended = false;
            }
            right_cursor = item.left() - 3.0 * s;
        }
        if ended_today {
            let label = if self.calendar_show_ended {
                "隐藏已结束"
            } else {
                "显示已结束"
            };
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                self.calendar_show_ended = !self.calendar_show_ended;
            }
            right_cursor = item.left() - 3.0 * s;
        }
        if body.settings.calendar_enabled && has_feed {
            let label = "刷新";
            let w = measure_btn_w(ui, label);
            let item = Rect::from_min_max(
                Pos2::new(right_cursor - w, btn_top),
                Pos2::new(right_cursor, btn_bottom),
            );
            if calendar_action(ui, item, label, action_role, theme, s).clicked() {
                out.commands.push(StageCommand::RefreshCalendar);
            }
            right_cursor = item.left() - 3.0 * s;
        }

        let heading = if selected == today {
            format!("今天 · {}月{}日", selected.month(), selected.day())
        } else {
            let weekday = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
                [selected.weekday().num_days_from_monday() as usize];
            format!("{}月{}日 {}", selected.month(), selected.day(), weekday)
        };
        let heading_right = (right_cursor - 2.0 * s).max(header.left() + 40.0 * s);
        let heading_rect =
            Rect::from_min_max(header.min, Pos2::new(heading_right, header.bottom()));
        calendar_label(
            ui,
            heading_rect,
            &heading,
            TypeRole::Callout,
            Weight::Medium,
            theme.primary,
            false,
        );

        let mut content = Rect::from_min_max(
            Pos2::new(rect.left(), header.bottom() + 3.0 * s),
            rect.max,
        );
        if let Some(cal) = problem {
            let msg = if cal.status_message.trim().is_empty() {
                cal.status.label()
            } else {
                &cal.status_message
            };
            let error = Rect::from_min_max(
                content.min,
                Pos2::new(content.right(), content.top() + 14.0 * s),
            );
            calendar_label(
                ui,
                error,
                msg,
                TypeRole::Caption,
                Weight::Regular,
                theme.secondary,
                false,
            );
            let hit = ui.interact(error, ui.id().with("calendar_sync_error"), Sense::hover());
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, msg));
            content.min.y = error.bottom() + 2.0 * s;
        }

        if visible.is_empty() {
            let status = match body.calendar.map(|c| c.status) {
                Some(CalendarConnectionStatus::Syncing) => "正在同步日程…",
                _ if problem.is_some() && !ended_today => "暂时无法获取日程",
                _ if ended_today => "当天日程已全部结束",
                _ => "当天暂无日程",
            };
            let height = (content.height() - 22.0 * s).clamp(18.0 * s, 40.0 * s);
            let center = content.center();
            let art = Rect::from_center_size(
                center - Vec2::new(0.0, 8.0 * s),
                Vec2::new(height * 1.10, height),
            );
            ui.painter().image(
                empty_calendar_art(ui.ctx()).id(),
                art,
                Rect::from_min_max(Pos2::new(0.10, 0.13), Pos2::new(0.89, 0.90)),
                Color32::WHITE,
            );
            let message = Rect::from_min_size(
                Pos2::new(content.left(), art.bottom() + 4.0 * s),
                Vec2::new(content.width(), 18.0 * s),
            );
            calendar_label(
                ui,
                message,
                status,
                TypeRole::Body,
                Weight::Medium,
                theme.primary,
                true,
            );
            return;
        }

        let mut list = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("calendar_timeline", selected))
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list.set_clip_rect(ui.clip_rect().intersect(content));
        {
            let scroll = &mut list.style_mut().spacing.scroll;
            scroll.floating = true;
            scroll.bar_width = 3.5 * s;
            scroll.floating_width = 2.0 * s;
            scroll.floating_allocated_width = 0.0;
            scroll.bar_inner_margin = 1.0 * s;
            scroll.dormant_handle_opacity = 0.35;
            scroll.active_handle_opacity = 0.65;
            scroll.dormant_background_opacity = 0.0;
            scroll.active_background_opacity = 0.0;
        }
        let mut editing = None;
        let scroll_out = egui::ScrollArea::vertical()
            .max_height(content.height())
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (index, ev) in visible.iter().enumerate() {
                    let local = ev.source == CalendarSource::LocalJson;
                    let height = if ev.location.trim().is_empty() {
                        27.0
                    } else {
                        36.0
                    } * s;
                    let (row, hit) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), height),
                        if local {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let hit = if local {
                        hit.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &ev.title)
                        });
                        hit.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        hit
                    };
                    let focused = hit.hovered() || hit.has_focus();
                    if local && focused {
                        ui.painter().rect_filled(row, 5.0 * s, theme.hover);
                    }
                    let dot = row.min + Vec2::new(4.0 * s, 6.5 * s);
                    if index + 1 < visible.len() {
                        ui.painter().vline(
                            dot.x,
                            egui::Rangef::new(dot.y + 3.0 * s, row.bottom() + 3.5 * s),
                            Stroke::new(1.0_f32, theme.line),
                        );
                    }
                    ui.painter()
                        .circle_filled(dot, 1.8 * s, theme.event_dot(ev.source));
                    let ink = if event_has_ended(ev, now) {
                        theme.secondary
                    } else {
                        theme.primary
                    };
                    let left = row.left() + 13.0 * s;
                    let right = row.right() - if local && focused { 26.0 * s } else { 2.0 * s };
                    let line = |offset: f32, h: f32| {
                        Rect::from_min_max(
                            Pos2::new(left, row.top() + offset * s),
                            Pos2::new(right, row.top() + (offset + h) * s),
                        )
                    };
                    let time_meta = match ev.created_by.as_deref().filter(|s| !s.trim().is_empty()) {
                        Some(src) => format!("{} · {src}", calendar_time_span(ev)),
                        None => calendar_time_span(ev),
                    };
                    calendar_label(
                        ui,
                        line(1.0, 11.0),
                        &time_meta,
                        TypeRole::Caption,
                        Weight::Medium,
                        theme.secondary,
                        false,
                    );
                    calendar_label(
                        ui,
                        line(12.5, 13.5),
                        &ev.title,
                        TypeRole::Callout,
                        Weight::Medium,
                        ink,
                        false,
                    );
                    if !ev.location.trim().is_empty() {
                        calendar_label(
                            ui,
                            line(26.0, 10.0),
                            ev.location.trim(),
                            TypeRole::Caption,
                            Weight::Regular,
                            theme.secondary,
                            false,
                        );
                    }
                    if local && focused {
                        let edit = Rect::from_min_max(
                            Pos2::new(right, row.top() + 8.0 * s),
                            Pos2::new(row.right(), row.top() + 23.0 * s),
                        );
                        calendar_label(
                            ui,
                            edit,
                            "编辑",
                            TypeRole::Caption,
                            Weight::Medium,
                            theme.accent,
                            true,
                        );
                    }
                    if hit.clicked() {
                        editing = Some(*ev);
                    }
                }
            });
        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
            && list.rect_contains_pointer(scroll_out.inner_rect)
        {
            super::super::mark_panel_wheel_owned(ui.ctx());
        }
        if let Some(ev) = editing {
            let draft = CalendarComposerDraft::for_event(ev, selected);
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
            self.calendar_composer_open = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_calendar_month(
    ui: &mut egui::Ui,
    rect: Rect,
    month: &mut NaiveDate,
    selected: &mut NaiveDate,
    today: NaiveDate,
    events: &[CalendarEvent],
    theme: CalendarPageTheme,
    s: f32,
) -> bool {
    if ui.rect_contains_pointer(rect) {
        super::super::mark_panel_wheel_owned(ui.ctx());
        let ctx = ui.ctx();
        let pass_nr = ctx.cumulative_pass_nr();
        let (scroll, now_t) = ctx.input(|i| (i.raw_scroll_delta.y, i.time));
        if scroll.abs() > 0.1 {
            let wheel_id = Id::new("peeko_cal_month_wheel");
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
                *month = shift_month(*month, delta_month);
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
    let controls_y = rect.top() + 1.5 * s;
    for (offset, label, delta) in [(31.0_f32, "‹", -1), (15.5, "›", 1)] {
        let nav = Rect::from_min_size(
            Pos2::new(rect.right() - offset * s, controls_y),
            Vec2::new(15.5 * s, 15.5 * s),
        );
        let hit = calendar_action(ui, nav, label, TypeRole::Caption, theme, s);
        if hit.clicked() {
            *month = shift_month(*month, delta);
        }
    }
    let year = format!("{}年", month.year());
    let year_width = ui
        .painter()
        .layout_no_wrap(
            year.clone(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            theme.secondary,
        )
        .size()
        .x;
    let heading_y = rect.top() + 0.5 * s;
    let heading_h = 18.0 * s;
    calendar_label(
        ui,
        Rect::from_min_size(
            Pos2::new(rect.left() + 2.0 * s, heading_y),
            Vec2::new(year_width + 1.0 * s, heading_h),
        ),
        &year,
        TypeRole::Caption,
        Weight::Medium,
        theme.secondary,
        false,
    );
    let x = rect.left() + 2.0 * s + year_width + 3.5 * s;
    calendar_label(
        ui,
        Rect::from_min_max(
            Pos2::new(x, heading_y),
            Pos2::new(rect.right() - 33.0 * s, heading_y + heading_h),
        ),
        &format!("{}月", month.month()),
        TypeRole::Headline,
        Weight::Bold,
        theme.primary,
        false,
    );

    let cell_w = rect.width() / 7.0;
    let grid_top = rect.top() + 35.0 * s;
    for (col, label) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        calendar_label(
            ui,
            Rect::from_min_size(
                Pos2::new(rect.left() + col as f32 * cell_w, rect.top() + 19.5 * s),
                Vec2::new(cell_w, 14.5 * s),
            ),
            label,
            TypeRole::Caption,
            Weight::Regular,
            theme.secondary,
            true,
        );
    }
    let row_h = (rect.bottom() - grid_top) / 6.0;
    let shape_side = (cell_w.min(row_h) - 1.5 * s).max(12.0 * s);
    let radius = (shape_side * 0.27).clamp(3.8 * s, 5.0 * s);
    let mut date_clicked = false;
    for (index, day) in month_grid(*month).into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(
                rect.left() + (index % 7) as f32 * cell_w,
                grid_top + (index / 7) as f32 * row_h,
            ),
            Vec2::new(cell_w, row_h),
        );
        let hit = ui
            .interact(cell, ui.id().with(("calendar_day", day)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                day == *selected,
                day.format("%Y年%m月%d日").to_string(),
            )
        });
        let active = day == *selected;
        let current = day == today;
        let shape = Rect::from_center_size(cell.center(), Vec2::splat(shape_side));
        if active {
            ui.painter().rect_filled(shape, radius, theme.accent);
        } else if hit.hovered() {
            ui.painter().rect_filled(shape, radius, theme.hover);
        }
        if (current && !active) || hit.has_focus() {
            let stroke = if active {
                theme.on_selection
            } else {
                theme.accent
            };
            ui.painter().rect_stroke(
                shape,
                radius,
                Stroke::new(1.0_f32, stroke),
                StrokeKind::Inside,
            );
        }
        let ink = if active {
            theme.on_selection
        } else if current {
            theme.accent
        } else if day.month() != month.month() {
            theme.adjacent
        } else {
            theme.primary
        };
        let occurrence = events.iter().find(|ev| occurs_on(ev, day));
        let text_rect = if occurrence.is_some() {
            cell.translate(Vec2::new(0.0, -1.1 * s))
        } else {
            cell
        };
        calendar_label(
            ui,
            text_rect,
            &day.day().to_string(),
            TypeRole::Caption,
            if active || current {
                Weight::Medium
            } else {
                Weight::Regular
            },
            ink,
            true,
        );
        if let Some(ev) = occurrence {
            let ink = if active {
                theme.on_selection
            } else {
                theme.event_dot(ev.source)
            };
            ui.painter().circle_filled(
                Pos2::new(shape.center().x, shape.bottom() - 1.9 * s),
                1.1 * s,
                ink,
            );
        }
        if hit.clicked() {
            *selected = day;
            *month = month_start(day);
            date_clicked = true;
        }
    }
    date_clicked
}
