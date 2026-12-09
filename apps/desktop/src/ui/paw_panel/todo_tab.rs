//! 单列待办清单：顶部常驻内联输入栏、统一定时与重复配置卡、行末「⋯」编辑与移除。

mod paint;
mod rows_bars;
#[cfg(test)]
mod tests;

use super::todo_theme::todo_page_theme;
use super::*;
use crate::config::TodoItem;
use paint::render_empty_state;
use rows_bars::{
    render_edit_composer, render_inline_add_bar, render_schedule_card, render_task_row,
};

pub(super) const TODO_PANEL_HEIGHT: f32 = 168.0;
const BODY_HEIGHT: f32 = 111.0;
const INPUT_HEIGHT: f32 = 29.0;
const INPUT_GAP: f32 = 4.0;
const SCHED_CARD_HEIGHT: f32 = 46.0;
const SCHED_GAP: f32 = 3.0;
const ROW_HEIGHT: f32 = 25.0;
const ROW_GAP: f32 = 1.5;
const SECTION_HEADER_HEIGHT: f32 = 16.0;

pub(super) fn normalize_hhmm_input(raw: &str) -> Option<String> {
    Settings::parse_hhmm(raw).map(|m| format!("{:02}:{:02}", m / 60, m % 60))
}

fn is_invalid_nonempty_hhmm(raw: &str) -> bool {
    !raw.trim().is_empty() && normalize_hhmm_input(raw).is_none()
}

pub(super) fn format_plus_minutes(now_minutes: u16, add: u16) -> String {
    let total = (now_minutes as u32 + add as u32) % (24 * 60);
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub(super) fn repeat_short_label(mask: u8) -> String {
    let m = mask & 0b0111_1111;
    match m {
        0 => "单次".into(),
        0b0111_1111 => "每天".into(),
        0b0001_1111 => "工作日".into(),
        0b0110_0000 => "周末".into(),
        _ => {
            const NAMES: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
            let parts: Vec<&str> = (0..7)
                .filter(|b| (m & (1 << b)) != 0)
                .map(|b| NAMES[b])
                .collect();
            format!("周{}", parts.join("·"))
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum TodoComposer {
    #[default]
    Closed,
    Menu {
        index: usize,
    },
    Edit {
        index: usize,
        todo_id: String,
        draft: String,
        repeat_mask: u8,
        remind_time: String,
        nag_until_done: bool,
        focus_once: bool,
    },
}

enum TodoAction {
    SubmitAdd,
    ToggleTimeBar,
    Toggle(usize),
    OpenMenu(usize),
    CloseMenu,
    StartEdit(usize),
    CommitEdit { from_enter: bool },
    CancelEdit,
    Delete(usize),
}

impl PawPanelState {
    pub(super) fn todo_panel_height(&self, _count: usize) -> f32 {
        TODO_PANEL_HEIGHT
    }

    pub(super) fn reset_todo_composer(&mut self, next: TodoComposer) {
        self.todo_composer = next;
        self.todo_draft.clear();
        self.todo_repeat_mask = 0;
        self.todo_focus_input = false;
        self.todo_remind_time.clear();
        self.todo_nag = false;
        self.todo_time_open = false;
    }

    pub(super) fn render_tab_todo(
        &mut self,
        ui: &mut egui::Ui,
        body: &mut PawPanelBodyData<'_>,
    ) -> bool {
        let s = active_drawer_scale(ui.ctx());
        let theme = todo_page_theme(body.settings.desktop_skin, active_desktop_skin(ui.ctx()));
        let reduce_motion = body.settings.paw_reduce_motion;
        let date = body.now.date_naive();
        let today = date.to_string();
        let now_minutes = (body.now.hour() * 60 + body.now.minute()) as u16;
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);

        // 校验正在展开菜单或编辑态的目标条目；编辑态按 ID 自动重定位，避免列表变动串行
        match &mut self.todo_composer {
            TodoComposer::Closed => {}
            TodoComposer::Menu { index } => {
                if *index >= body.daily.todos.len() {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
            TodoComposer::Edit {
                index, todo_id, ..
            } => {
                if body.daily.todos.get(*index).is_some_and(|t| t.id == *todo_id) {
                    // 索引仍指向同一待办
                } else if let Some(relocated) =
                    body.daily.todos.iter().position(|t| t.id == *todo_id)
                {
                    *index = relocated;
                } else {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
        }

        // 分组排序：今日未完成 -> 今日已完成 -> 已错过（跨日/过窗未完成的定日单次）-> 即将（未来日期单次）-> 其他日期（非今日重复计划）
        let mut today_ordered = Vec::new();
        let mut missed_ordered = Vec::new();
        let mut upcoming_dated_ordered = Vec::new();
        let mut other_day_ordered = Vec::new();
        for (idx, item) in body.daily.todos.iter().enumerate() {
            if item.is_missed_on(date, &today, now_minutes) {
                missed_ordered.push(idx);
            } else if item.scheduled_on(date) {
                if !item.is_done(&today) {
                    today_ordered.push(idx);
                }
            } else if !item.is_repeating() && item.is_upcoming_on(date) {
                upcoming_dated_ordered.push(idx);
            } else if item.is_repeating() {
                other_day_ordered.push(idx);
            } else {
                // 已完成的非今日单次待办归入今日末尾或已完成区
                today_ordered.push(idx);
            }
        }
        for (idx, item) in body.daily.todos.iter().enumerate() {
            if !item.is_missed_on(date, &today, now_minutes)
                && item.scheduled_on(date)
                && item.is_done(&today)
            {
                today_ordered.push(idx);
            }
        }
        missed_ordered.sort_by(|&a, &b| {
            let ta = &body.daily.todos[a];
            let tb = &body.daily.todos[b];
            ta.due_date
                .cmp(&tb.due_date)
                .then_with(|| ta.remind_time.cmp(&tb.remind_time))
        });
        upcoming_dated_ordered.sort_by(|&a, &b| {
            let ta = &body.daily.todos[a];
            let tb = &body.daily.todos[b];
            ta.due_date
                .cmp(&tb.due_date)
                .then_with(|| ta.remind_time.cmp(&tb.remind_time))
        });
        let all_empty = today_ordered.is_empty()
            && missed_ordered.is_empty()
            && upcoming_dated_ordered.is_empty()
            && other_day_ordered.is_empty();

        let width = ui.available_width();
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) =
            ui.allocate_exact_size(Vec2::new(width, BODY_HEIGHT * s), Sense::hover());

        let mut action: Option<TodoAction> = None;
        let mut editing_text = false;
        let mut cursor_y = body_rect.top();

        let add_input_id = ui.make_persistent_id("paw_todo_inline_add_input");
        let add_time_input_id = ui.make_persistent_id("paw_todo_sched_time_input");
        let edit_title_id = ui.make_persistent_id("paw_todo_top_edit_input");
        let edit_time_id = ui.make_persistent_id("paw_todo_top_edit_time");

        // ================= 顶部交互区：编辑态使用统一编辑卡，常规态使用输入栏 + 可选定时/重复卡 =================
        let editing_target_idx = match &self.todo_composer {
            TodoComposer::Edit { index, .. } => Some(*index),
            _ => None,
        };

        if let TodoComposer::Edit {
            ref mut draft,
            ref mut repeat_mask,
            ref mut remind_time,
            ref mut nag_until_done,
            ref mut focus_once,
            ..
        } = self.todo_composer
        {
            let header_rect = Rect::from_min_size(
                Pos2::new(body_rect.left(), cursor_y),
                Vec2::new(width, INPUT_HEIGHT * s),
            );
            let sched_rect = Rect::from_min_size(
                Pos2::new(body_rect.left(), header_rect.bottom() + SCHED_GAP * s),
                Vec2::new(width, SCHED_CARD_HEIGHT * s),
            );
            cursor_y = sched_rect.bottom() + INPUT_GAP * s;
            let (edit_act, edit_focused) = render_edit_composer(
                ui,
                header_rect,
                sched_rect,
                edit_title_id,
                edit_time_id,
                draft,
                repeat_mask,
                remind_time,
                nag_until_done,
                focus_once,
                now_minutes,
                ime_active,
                theme,
                s,
            );
            if edit_act.is_some() {
                action = edit_act;
            }
            editing_text |= edit_focused;
        } else {
            let input_bar_rect = Rect::from_min_size(
                Pos2::new(body_rect.left(), cursor_y),
                Vec2::new(width, INPUT_HEIGHT * s),
            );
            cursor_y = input_bar_rect.bottom() + INPUT_GAP * s;
            let (add_action, add_focused) = render_inline_add_bar(
                ui,
                input_bar_rect,
                add_input_id,
                &mut self.todo_draft,
                &mut self.todo_focus_input,
                self.todo_repeat_mask,
                &self.todo_remind_time,
                self.todo_nag,
                self.todo_time_open,
                all_empty,
                ime_active,
                theme,
                s,
            );
            if add_action.is_some() {
                action = add_action;
            }
            editing_text |= add_focused;

            if self.todo_time_open {
                let sched_rect = Rect::from_min_size(
                    Pos2::new(body_rect.left(), cursor_y),
                    Vec2::new(width, SCHED_CARD_HEIGHT * s),
                );
                cursor_y = sched_rect.bottom() + SCHED_GAP * s;
                let sched_out = render_schedule_card(
                    ui,
                    sched_rect,
                    "paw_todo_add_sched",
                    add_time_input_id,
                    &mut self.todo_remind_time,
                    &mut self.todo_nag,
                    &mut self.todo_repeat_mask,
                    now_minutes,
                    ime_active,
                    theme,
                    s,
                );
                if sched_out.escape_pressed {
                    ui.ctx().memory_mut(|m| m.surrender_focus(add_time_input_id));
                    self.todo_time_open = false;
                } else if sched_out.enter_pressed && action.is_none() {
                    if !self.todo_draft.trim().is_empty() {
                        action = Some(TodoAction::SubmitAdd);
                    } else {
                        ui.ctx().memory_mut(|m| m.request_focus(add_input_id));
                    }
                }
                editing_text |= sched_out.time_focused;
            }
        }

        // ================= 下方正文：空态 / 单列可滚动任务列表 =================
        let content_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), cursor_y.min(body_rect.bottom())),
            body_rect.max,
        );

        let mut menu_row_rect: Option<Rect> = None;

        if all_empty {
            render_empty_state(ui, content_rect, theme, s);
        } else {
            let list_w = content_rect.width().max(40.0 * s);
            let mut list_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(content_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            list_ui.set_clip_rect(ui.clip_rect().intersect(content_rect));
            list_ui.spacing_mut().item_spacing.y = 0.0;
            {
                let style = list_ui.style_mut();
                style.spacing.scroll = egui::style::ScrollStyle::floating();
                let bar_w = (3.0 * s).max(2.2);
                style.spacing.scroll.bar_width = bar_w;
                style.spacing.scroll.floating_width = bar_w;
                style.spacing.scroll.floating_allocated_width = 0.0;
                style.spacing.scroll.bar_inner_margin = 1.5 * s;
                style.spacing.scroll.bar_outer_margin = 0.5 * s;
                style.visuals.widgets.inactive.bg_fill = theme.secondary.gamma_multiply(0.30);
                style.visuals.widgets.hovered.bg_fill = theme.secondary.gamma_multiply(0.55);
                style.visuals.widgets.active.bg_fill = theme.accent.gamma_multiply(0.75);
            }

            let scroll_out = egui::ScrollArea::vertical()
                .id_salt("paw_todo_single_col_scroll")
                .max_width(list_w)
                .max_height(content_rect.height())
                .min_scrolled_height(0.0)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .auto_shrink([false, true])
                .show(&mut list_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = ROW_GAP * s;

                    if today_ordered.is_empty()
                        && (!missed_ordered.is_empty()
                            || !upcoming_dated_ordered.is_empty()
                            || !other_day_ordered.is_empty())
                    {
                        let (hint_row, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, SECTION_HEADER_HEIGHT * s),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(hint_row) {
                            let g = ui.painter().layout_no_wrap(
                                "今天没有待办".to_owned(),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                theme.muted,
                            );
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(
                                    hint_row.left() + 8.0 * s,
                                    hint_row.center().y - g.size().y * 0.5,
                                ),
                                g,
                                theme.muted,
                            );
                        }
                    }

                    for &index in &today_ordered {
                        let (row, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, ROW_HEIGHT * s),
                            Sense::hover(),
                        );
                        let item = &body.daily.todos[index];
                        let is_menu_open = matches!(
                            self.todo_composer,
                            TodoComposer::Menu { index: i } if i == index
                        );
                        if is_menu_open {
                            let visible_row = row.intersect(content_rect);
                            menu_row_rect = visible_row.is_positive().then_some(visible_row);
                        }
                        if let Some(row_act) = render_task_row(
                            ui,
                            row,
                            index,
                            item,
                            date,
                            &today,
                            now_minutes,
                            true,
                            is_menu_open,
                            editing_target_idx == Some(index),
                            reduce_motion,
                            theme,
                            s,
                        ) {
                            if action.is_none() {
                                action = Some(row_act);
                            }
                        }
                    }

                    if !missed_ordered.is_empty() {
                        let (hdr, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, SECTION_HEADER_HEIGHT * s),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(hdr) {
                            let g = ui.painter().layout_no_wrap(
                                format!("已错过（{}）", missed_ordered.len()),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                theme.danger,
                            );
                            let gx = hdr.left() + 8.0 * s;
                            let gw = g.size().x;
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(gx, hdr.center().y - g.size().y * 0.5),
                                g,
                                theme.danger,
                            );
                            let line_x0 = gx + gw + 6.0 * s;
                            let line_x1 = hdr.right() - 8.0 * s;
                            if line_x1 > line_x0 + 8.0 * s {
                                ui.painter().hline(
                                    line_x0..=line_x1,
                                    hdr.center().y,
                                    Stroke::new((1.0 * s).max(1.0), theme.danger_soft),
                                );
                            }
                        }
                        for &index in &missed_ordered {
                            let (row, _) = ui.allocate_exact_size(
                                Vec2::new(list_w, ROW_HEIGHT * s),
                                Sense::hover(),
                            );
                            let item = &body.daily.todos[index];
                            let is_menu_open = matches!(
                                self.todo_composer,
                                TodoComposer::Menu { index: i } if i == index
                            );
                            if is_menu_open {
                                let visible_row = row.intersect(content_rect);
                                menu_row_rect = visible_row.is_positive().then_some(visible_row);
                            }
                            if let Some(row_act) = render_task_row(
                                ui,
                                row,
                                index,
                                item,
                                date,
                                &today,
                                now_minutes,
                                true,
                                is_menu_open,
                                editing_target_idx == Some(index),
                                reduce_motion,
                                theme,
                                s,
                            ) {
                                if action.is_none() {
                                    action = Some(row_act);
                                }
                            }
                        }
                    }

                    if !upcoming_dated_ordered.is_empty() {
                        let (hdr, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, SECTION_HEADER_HEIGHT * s),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(hdr) {
                            let g = ui.painter().layout_no_wrap(
                                format!("即将（{}）", upcoming_dated_ordered.len()),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                theme.muted,
                            );
                            let gx = hdr.left() + 8.0 * s;
                            let gw = g.size().x;
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(gx, hdr.center().y - g.size().y * 0.5),
                                g,
                                theme.muted,
                            );
                            let line_x0 = gx + gw + 6.0 * s;
                            let line_x1 = hdr.right() - 8.0 * s;
                            if line_x1 > line_x0 + 8.0 * s {
                                ui.painter().hline(
                                    line_x0..=line_x1,
                                    hdr.center().y,
                                    Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
                                );
                            }
                        }
                        for &index in &upcoming_dated_ordered {
                            let (row, _) = ui.allocate_exact_size(
                                Vec2::new(list_w, ROW_HEIGHT * s),
                                Sense::hover(),
                            );
                            let item = &body.daily.todos[index];
                            let is_menu_open = matches!(
                                self.todo_composer,
                                TodoComposer::Menu { index: i } if i == index
                            );
                            if is_menu_open {
                                let visible_row = row.intersect(content_rect);
                                menu_row_rect = visible_row.is_positive().then_some(visible_row);
                            }
                            if let Some(row_act) = render_task_row(
                                ui,
                                row,
                                index,
                                item,
                                date,
                                &today,
                                now_minutes,
                                false,
                                is_menu_open,
                                editing_target_idx == Some(index),
                                reduce_motion,
                                theme,
                                s,
                            ) {
                                if action.is_none() {
                                    action = Some(row_act);
                                }
                            }
                        }
                    }

                    if !other_day_ordered.is_empty() {
                        let (hdr, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, SECTION_HEADER_HEIGHT * s),
                            Sense::hover(),
                        );
                        if ui.is_rect_visible(hdr) {
                            let g = ui.painter().layout_no_wrap(
                                format!("其他日期（{}）", other_day_ordered.len()),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                theme.muted,
                            );
                            let gx = hdr.left() + 8.0 * s;
                            let gw = g.size().x;
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(gx, hdr.center().y - g.size().y * 0.5),
                                g,
                                theme.muted,
                            );
                            let line_x0 = gx + gw + 6.0 * s;
                            let line_x1 = hdr.right() - 8.0 * s;
                            if line_x1 > line_x0 + 8.0 * s {
                                ui.painter().hline(
                                    line_x0..=line_x1,
                                    hdr.center().y,
                                    Stroke::new((1.0 * s).max(1.0), theme.row_hover_border),
                                );
                            }
                        }

                        for &index in &other_day_ordered {
                            let (row, _) = ui.allocate_exact_size(
                                Vec2::new(list_w, ROW_HEIGHT * s),
                                Sense::hover(),
                            );
                            let item = &body.daily.todos[index];
                            let is_menu_open = matches!(
                                self.todo_composer,
                                TodoComposer::Menu { index: i } if i == index
                            );
                            if is_menu_open {
                                let visible_row = row.intersect(content_rect);
                                menu_row_rect = visible_row.is_positive().then_some(visible_row);
                            }
                            if let Some(row_act) = render_task_row(
                                ui,
                                row,
                                index,
                                item,
                                date,
                                &today,
                                now_minutes,
                                false,
                                is_menu_open,
                                editing_target_idx == Some(index),
                                reduce_motion,
                                theme,
                                s,
                            ) {
                                if action.is_none() {
                                    action = Some(row_act);
                                }
                            }
                        }
                    }
                });

            if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                && ui.rect_contains_pointer(content_rect)
            {
                super::mark_panel_wheel_owned(ui.ctx());
            }
        }

        // 点击行外区域或按 Esc 关闭行内菜单
        if matches!(self.todo_composer, TodoComposer::Menu { .. }) && action.is_none() {
            let clicked_outside = ui.input(|i| i.pointer.primary_clicked())
                && menu_row_rect.is_none_or(|r| !ui.rect_contains_pointer(r));
            let pressed_esc = !ime_active
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            if clicked_outside || pressed_esc {
                action = Some(TodoAction::CloseMenu);
            }
        }

        if let Some(act) = action {
            self.apply_todo_action(
                act,
                body.daily,
                &today,
                now_minutes,
                ui.ctx(),
                add_input_id,
                add_time_input_id,
            );
            ui.ctx().request_repaint();
        }

        let add_now_focused = ui.ctx().memory(|m| {
            let f = m.focused();
            f == Some(add_input_id)
                || f == Some(add_time_input_id)
                || f == Some(edit_title_id)
                || f == Some(edit_time_id)
        }) || self.todo_focus_input;
        let edit_now_active = matches!(self.todo_composer, TodoComposer::Edit { .. });
        editing_text || add_now_focused || edit_now_active
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_todo_action(
        &mut self,
        action: TodoAction,
        daily: &mut DailyState,
        today: &str,
        now_minutes: u16,
        ctx: &egui::Context,
        add_input_id: Id,
        time_input_id: Id,
    ) {
        match action {
            TodoAction::SubmitAdd => {
                let trimmed = self.todo_draft.trim();
                if !trimmed.is_empty() {
                    if is_invalid_nonempty_hhmm(&self.todo_remind_time) {
                        self.todo_time_open = true;
                        if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                            self.todo_composer = TodoComposer::Closed;
                        }
                        ctx.memory_mut(|m| m.request_focus(time_input_id));
                        return;
                    }
                    let remind_time = normalize_hhmm_input(&self.todo_remind_time);
                    let nag = remind_time.is_some() && self.todo_nag;
                    let item = TodoItem::new_scheduled(
                        trimmed.to_owned(),
                        self.todo_repeat_mask,
                        remind_time,
                        nag,
                    )
                    .with_today_past_guard(today, now_minutes);
                    daily.add_todo_item(item);
                    self.reset_todo_composer(TodoComposer::Closed);
                    ctx.memory_mut(|m| m.request_focus(add_input_id));
                }
            }
            TodoAction::ToggleTimeBar => {
                let next = !self.todo_time_open;
                self.todo_time_open = next;
                if next && matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
            TodoAction::Toggle(index) => {
                daily.edit_todos(today, [TodoEdit::Toggle(index)]);
                if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
            TodoAction::OpenMenu(index) => {
                self.todo_composer = TodoComposer::Menu { index };
            }
            TodoAction::CloseMenu => {
                if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
            TodoAction::StartEdit(index) => {
                if let Some(item) = daily.todos.get(index) {
                    self.todo_time_open = false;
                    self.todo_composer = TodoComposer::Edit {
                        index,
                        todo_id: item.id.clone(),
                        draft: item.text.clone(),
                        repeat_mask: item.repeat_mask,
                        remind_time: item.normalized_remind_time().unwrap_or_default(),
                        nag_until_done: item.nag_until_done,
                        focus_once: true,
                    };
                }
            }
            TodoAction::CommitEdit { from_enter } => {
                let prev = std::mem::replace(&mut self.todo_composer, TodoComposer::Closed);
                if let TodoComposer::Edit {
                    index,
                    todo_id,
                    draft,
                    repeat_mask,
                    remind_time,
                    nag_until_done,
                    ..
                } = prev
                {
                    let trimmed = draft.trim();
                    if is_invalid_nonempty_hhmm(&remind_time) {
                        if from_enter {
                            self.todo_composer = TodoComposer::Edit {
                                index,
                                todo_id,
                                draft,
                                repeat_mask,
                                remind_time,
                                nag_until_done,
                                focus_once: false,
                            };
                            return;
                        }
                        if !trimmed.is_empty() {
                            if let Some(existing) = daily.todos.get(index) {
                                let preserved_rt = existing.normalized_remind_time();
                                let preserved_nag =
                                    preserved_rt.is_some() && existing.nag_until_done;
                                daily.edit_todos_at(
                                    today,
                                    Some(now_minutes),
                                    [TodoEdit::Update {
                                        index,
                                        text: trimmed.to_owned(),
                                        repeat_mask,
                                        remind_time: preserved_rt,
                                        nag_until_done: preserved_nag,
                                    }],
                                );
                            }
                        }
                        return;
                    }
                    if !trimmed.is_empty() {
                        let normalized = normalize_hhmm_input(&remind_time);
                        let effective_nag = normalized.is_some() && nag_until_done;
                        daily.edit_todos_at(
                            today,
                            Some(now_minutes),
                            [TodoEdit::Update {
                                index,
                                text: trimmed.to_owned(),
                                repeat_mask,
                                remind_time: normalized,
                                nag_until_done: effective_nag,
                            }],
                        );
                    }
                }
            }
            TodoAction::CancelEdit => {
                self.todo_composer = TodoComposer::Closed;
            }
            TodoAction::Delete(index) => {
                daily.edit_todos(today, [TodoEdit::Remove(index)]);
                self.todo_composer = TodoComposer::Closed;
            }
        }
    }
}
