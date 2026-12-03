//! 单列待办清单：顶部常驻内联输入栏、左侧勾选沉底、行末「⋯」内联编辑与移除。

mod paint;
mod rows_bars;
#[cfg(test)]
mod tests;

use super::todo_theme::todo_page_theme;
use super::*;
use crate::config::{TodoItem, TodoPreset};
use paint::render_empty_state;
use rows_bars::{
    render_editing_row, render_inline_add_bar, render_inline_scheduler_bar, render_task_row,
    render_templates_bar,
};

pub(super) const TODO_PANEL_HEIGHT: f32 = 168.0;
const BODY_HEIGHT: f32 = 111.0;
const INPUT_HEIGHT: f32 = 29.0;
const INPUT_GAP: f32 = 4.0;
const SUBBAR_HEIGHT: f32 = 22.0;
const SUBBAR_GAP: f32 = 3.0;
const ROW_HEIGHT: f32 = 25.0;
const ROW_GAP: f32 = 1.5;

fn normalize_hhmm_input(raw: &str) -> Option<String> {
    Settings::parse_hhmm(raw).map(|m| format!("{:02}:{:02}", m / 60, m % 60))
}

fn is_invalid_nonempty_hhmm(raw: &str) -> bool {
    !raw.trim().is_empty() && normalize_hhmm_input(raw).is_none()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum TodoComposer {
    #[default]
    Closed,
    #[allow(dead_code)]
    Add,
    Menu {
        index: usize,
    },
    Edit {
        index: usize,
        original_text: String,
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
    ApplyPreset(TodoPreset),
    CloseTemplates,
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
        self.todo_repeat_open = false;
        self.todo_focus_input = false;
        self.todo_remind_time.clear();
        self.todo_nag = false;
        self.todo_time_open = false;
        self.todo_templates_open = false;
    }

    fn resolve_workplace_shift_times(&mut self, settings: &Settings) -> (String, String) {
        self.toolbox_state.ensure_loaded();
        let work_start = normalize_hhmm_input(&self.toolbox_state.store.salary.start_time)
            .unwrap_or_else(|| "09:00".to_owned());
        let offwork_time = normalize_hhmm_input(&settings.offwork_time)
            .or_else(|| normalize_hhmm_input(&self.toolbox_state.store.salary.end_time))
            .unwrap_or_else(|| "18:00".to_owned());
        (work_start, offwork_time)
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

        // 校验正在展开菜单或行内编辑的索引仍指向当日有效任务
        let composer_valid = match &self.todo_composer {
            TodoComposer::Closed | TodoComposer::Add => true,
            TodoComposer::Menu { index } => body
                .daily
                .todos
                .get(*index)
                .is_some_and(|item| item.scheduled_on(date)),
            TodoComposer::Edit {
                index,
                original_text,
                repeat_mask,
                ..
            } => body.daily.todos.get(*index).is_some_and(|item| {
                item.text == *original_text
                    && item.repeat_mask == *repeat_mask
                    && item.scheduled_on(date)
            }),
        };
        if !composer_valid {
            self.todo_composer = TodoComposer::Closed;
        }

        // 排序：未完成在前（保持原序），已完成沉底（保持原序）
        let mut ordered = Vec::new();
        for (idx, item) in body.daily.todos.iter().enumerate() {
            if item.scheduled_on(date) && !item.is_done(&today) {
                ordered.push(idx);
            }
        }
        for (idx, item) in body.daily.todos.iter().enumerate() {
            if item.scheduled_on(date) && item.is_done(&today) {
                ordered.push(idx);
            }
        }
        let is_empty = ordered.is_empty();

        let (work_start, offwork_time) = if self.todo_templates_open || is_empty {
            self.resolve_workplace_shift_times(body.settings)
        } else {
            (String::new(), String::new())
        };

        let width = ui.available_width();
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(width, BODY_HEIGHT * s), Sense::hover());

        let mut action: Option<TodoAction> = None;
        let mut editing_text = false;
        let mut cursor_y = body_rect.top();

        // ================= 可选顶栏：职场快捷模板条 =================
        if self.todo_templates_open {
            let tpl_rect = Rect::from_min_size(
                Pos2::new(body_rect.left(), cursor_y),
                Vec2::new(width, SUBBAR_HEIGHT * s),
            );
            if let Some(tpl_act) =
                render_templates_bar(ui, tpl_rect, &work_start, &offwork_time, theme, s)
            {
                action = Some(tpl_act);
            }
            cursor_y = tpl_rect.bottom() + SUBBAR_GAP * s;
        }

        // ================= 常驻全宽内联输入栏（含定时提醒入口） =================
        let input_bar_rect = Rect::from_min_size(
            Pos2::new(body_rect.left(), cursor_y),
            Vec2::new(width, INPUT_HEIGHT * s),
        );
        cursor_y = input_bar_rect.bottom() + INPUT_GAP * s;
        let add_input_id = ui.make_persistent_id("paw_todo_inline_add_input");
        let time_input_id = ui.make_persistent_id("paw_todo_sched_time_input");
        let (add_action, add_focused) = render_inline_add_bar(
            ui,
            input_bar_rect,
            add_input_id,
            &mut self.todo_draft,
            &mut self.todo_focus_input,
            &self.todo_remind_time,
            self.todo_nag,
            self.todo_time_open,
            is_empty,
            ime_active,
            theme,
            s,
        );
        if add_action.is_some() {
            action = add_action;
        }
        editing_text |= add_focused;

        // ================= 可选内联定时提醒配置条 =================
        let show_sched_bar = self.todo_time_open
            && !self.todo_templates_open
            && !matches!(self.todo_composer, TodoComposer::Edit { .. });
        if show_sched_bar {
            let sched_rect = Rect::from_min_size(
                Pos2::new(body_rect.left(), cursor_y),
                Vec2::new(width, SUBBAR_HEIGHT * s),
            );
            cursor_y = sched_rect.bottom() + SUBBAR_GAP * s;
            let (sched_act, sched_focused) = render_inline_scheduler_bar(
                ui,
                sched_rect,
                time_input_id,
                add_input_id,
                &mut self.todo_remind_time,
                &mut self.todo_nag,
                &mut self.todo_time_open,
                !self.todo_draft.trim().is_empty(),
                ime_active,
                theme,
                s,
            );
            if sched_act.is_some() && action.is_none() {
                action = sched_act;
            }
            editing_text |= sched_focused;
        }

        // ================= 下方正文：空态 / 单列可滚动任务列表 =================
        let content_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), cursor_y.min(body_rect.bottom())),
            body_rect.max,
        );

        let mut menu_row_rect: Option<Rect> = None;

        if is_empty {
            if let Some(empty_act) = render_empty_state(
                ui,
                content_rect,
                self.todo_templates_open,
                &work_start,
                &offwork_time,
                theme,
                s,
            ) {
                if action.is_none() {
                    action = Some(empty_act);
                }
            }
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
                    for &index in &ordered {
                        let (row, _) = ui.allocate_exact_size(
                            Vec2::new(list_w, ROW_HEIGHT * s),
                            Sense::hover(),
                        );
                        let item = &body.daily.todos[index];
                        let is_editing = matches!(
                            self.todo_composer,
                            TodoComposer::Edit { index: i, .. } if i == index
                        );
                        let is_menu_open = matches!(
                            self.todo_composer,
                            TodoComposer::Menu { index: i } if i == index
                        );
                        if is_menu_open {
                            let visible_row = row.intersect(content_rect);
                            menu_row_rect = visible_row.is_positive().then_some(visible_row);
                        }

                        if is_editing {
                            if let TodoComposer::Edit {
                                ref mut draft,
                                ref mut remind_time,
                                ref mut nag_until_done,
                                ref mut focus_once,
                                ..
                            } = self.todo_composer
                            {
                                let (edit_act, edit_focused) = render_editing_row(
                                    ui,
                                    row,
                                    index,
                                    item,
                                    &today,
                                    draft,
                                    remind_time,
                                    nag_until_done,
                                    focus_once,
                                    ime_active,
                                    theme,
                                    s,
                                );
                                if edit_act.is_some() {
                                    action = edit_act;
                                }
                                editing_text |= edit_focused;
                            }
                        } else if let Some(row_act) = render_task_row(
                            ui,
                            row,
                            index,
                            item,
                            date,
                            &today,
                            now_minutes,
                            is_menu_open,
                            reduce_motion,
                            theme,
                            s,
                        ) {
                            action = Some(row_act);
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
                && menu_row_rect.map_or(true, |r| !ui.rect_contains_pointer(r));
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
                body.settings,
                &today,
                ui.ctx(),
                add_input_id,
                time_input_id,
            );
            ui.ctx().request_repaint();
        }

        let add_now_focused = ui.ctx().memory(|m| {
            let f = m.focused();
            f == Some(add_input_id) || f == Some(time_input_id)
        }) || self.todo_focus_input;
        let edit_now_active = matches!(self.todo_composer, TodoComposer::Edit { .. });
        editing_text || add_now_focused || edit_now_active
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_todo_action(
        &mut self,
        action: TodoAction,
        daily: &mut DailyState,
        settings: &Settings,
        today: &str,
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
                        self.todo_templates_open = false;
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
                    );
                    daily.add_todo_item(item);
                    self.reset_todo_composer(TodoComposer::Closed);
                    ctx.memory_mut(|m| m.request_focus(add_input_id));
                }
            }
            TodoAction::ToggleTimeBar => {
                let next = !self.todo_time_open;
                self.todo_time_open = next;
                if next {
                    self.todo_templates_open = false;
                    if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                        self.todo_composer = TodoComposer::Closed;
                    }
                }
            }
            TodoAction::ApplyPreset(preset) => {
                let (work_start, offwork_time) = self.resolve_workplace_shift_times(settings);
                let _ = daily.apply_workplace_todo_preset(preset, &work_start, &offwork_time);
                self.todo_templates_open = false;
                if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                    self.todo_composer = TodoComposer::Closed;
                }
            }
            TodoAction::CloseTemplates => {
                self.todo_templates_open = false;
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
                    self.todo_templates_open = false;
                    self.todo_composer = TodoComposer::Edit {
                        index,
                        original_text: item.text.clone(),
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
                    original_text,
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
                                original_text,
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
                                let preserved_nag = preserved_rt.is_some() && existing.nag_until_done;
                                daily.edit_todos(
                                    today,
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
                        daily.edit_todos(
                            today,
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
