//! 单列待办清单：顶部常驻内联输入栏、左侧勾选沉底、行末「⋯」内联编辑与移除。

use super::tab_helpers::fit_single_line_galley;
use super::todo_theme::{todo_page_theme, TodoPageTheme};
use super::*;
use crate::config::TodoItem;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

pub(super) const TODO_PANEL_HEIGHT: f32 = 168.0;
const BODY_HEIGHT: f32 = 111.0;
const INPUT_HEIGHT: f32 = 29.0;
const INPUT_GAP: f32 = 4.0;
const ROW_HEIGHT: f32 = 25.0;
const ROW_GAP: f32 = 1.5;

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
        focus_once: bool,
    },
}

enum TodoAction {
    SubmitAdd,
    Toggle(usize),
    OpenMenu(usize),
    CloseMenu,
    StartEdit(usize),
    CommitEdit,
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

        let width = ui.available_width();
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(width, BODY_HEIGHT * s), Sense::hover());

        let mut action: Option<TodoAction> = None;
        let mut editing_text = false;

        // ================= 第 1 行：常驻全宽内联输入栏 =================
        let input_bar_rect = Rect::from_min_size(body_rect.min, Vec2::new(width, INPUT_HEIGHT * s));
        let add_input_id = ui.make_persistent_id("paw_todo_inline_add_input");
        let (add_action, add_focused) = render_inline_add_bar(
            ui,
            input_bar_rect,
            add_input_id,
            &mut self.todo_draft,
            &mut self.todo_focus_input,
            is_empty,
            ime_active,
            theme,
            s,
        );
        if add_action.is_some() {
            action = add_action;
        }
        editing_text |= add_focused;

        // ================= 下方正文：空态 / 单列可滚动任务列表 =================
        let content_top = input_bar_rect.bottom() + INPUT_GAP * s;
        let content_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), content_top),
            body_rect.max,
        );

        let mut menu_row_rect: Option<Rect> = None;

        if is_empty {
            paint_empty_state(ui, content_rect, theme, s);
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
                            menu_row_rect = Some(row);
                        }

                        if is_editing {
                            if let TodoComposer::Edit {
                                ref mut draft,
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
                            &today,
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
            self.apply_todo_action(act, body.daily, &today, ui.ctx(), add_input_id);
            ui.ctx().request_repaint();
        }

        let add_now_focused =
            ui.ctx().memory(|m| m.focused() == Some(add_input_id)) || self.todo_focus_input;
        let edit_now_active = matches!(self.todo_composer, TodoComposer::Edit { .. });
        editing_text || add_now_focused || edit_now_active
    }

    fn apply_todo_action(
        &mut self,
        action: TodoAction,
        daily: &mut DailyState,
        today: &str,
        ctx: &egui::Context,
        add_input_id: Id,
    ) {
        match action {
            TodoAction::SubmitAdd => {
                if daily.add_todo(&mut self.todo_draft, 0) {
                    if matches!(self.todo_composer, TodoComposer::Menu { .. }) {
                        self.todo_composer = TodoComposer::Closed;
                    }
                    ctx.memory_mut(|m| m.request_focus(add_input_id));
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
                    self.todo_composer = TodoComposer::Edit {
                        index,
                        original_text: item.text.clone(),
                        draft: item.text.clone(),
                        repeat_mask: item.repeat_mask,
                        focus_once: true,
                    };
                }
            }
            TodoAction::CommitEdit => {
                let prev = std::mem::replace(&mut self.todo_composer, TodoComposer::Closed);
                if let TodoComposer::Edit {
                    index,
                    draft,
                    repeat_mask,
                    ..
                } = prev
                {
                    let trimmed = draft.trim();
                    if !trimmed.is_empty() {
                        daily.edit_todos(
                            today,
                            [TodoEdit::Update {
                                index,
                                text: trimmed.to_owned(),
                                repeat_mask,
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

#[allow(clippy::too_many_arguments)]
fn render_inline_add_bar(
    ui: &mut egui::Ui,
    row: Rect,
    input_id: Id,
    draft: &mut String,
    focus_once: &mut bool,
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
        submit_rect.left() - 4.0 * s,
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
            && ui.input(|i| i.pointer.primary_clicked())
            && ui.rect_contains_pointer(row)
            && !ui.rect_contains_pointer(submit_rect))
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
    if (enter_submit || submit_resp.clicked()) && !draft.trim().is_empty() {
        action = Some(TodoAction::SubmitAdd);
    }

    let still_focused =
        !pressed_escape && (input.has_focus() || ui.ctx().memory(|m| m.focused() == Some(input_id)));
    (action, still_focused)
}

#[allow(clippy::too_many_arguments)]
fn render_editing_row(
    ui: &mut egui::Ui,
    row: Rect,
    index: usize,
    item: &TodoItem,
    today: &str,
    draft: &mut String,
    focus_once: &mut bool,
    ime_active: bool,
    theme: TodoPageTheme,
    s: f32,
) -> (Option<TodoAction>, bool) {
    let done = item.is_done(today);
    let check_rect = checkbox_rect(row, s);
    let edit_id = ui.make_persistent_id(("paw_todo_inline_edit", index));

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
    }

    let text_left = check_rect.right() + 9.0 * s;
    let input_rect = centered_input_rect(ui, row, text_left, row.right() - 8.0 * s, TypeRole::Body, s);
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

    let just_focused = std::mem::take(focus_once);
    if just_focused {
        edit_resp.request_focus();
    }

    let pressed_escape = !ime_active && ui.input(|i| i.key_pressed(Key::Escape));
    let pressed_enter = !ime_active && ui.input(|i| i.key_pressed(Key::Enter));

    let action = if pressed_escape {
        ui.ctx().memory_mut(|m| m.surrender_focus(edit_id));
        Some(TodoAction::CancelEdit)
    } else if !ime_active && !just_focused && (edit_resp.lost_focus() || (edit_resp.has_focus() && pressed_enter)) {
        ui.ctx().memory_mut(|m| m.surrender_focus(edit_id));
        Some(TodoAction::CommitEdit)
    } else {
        None
    };

    let focused = action.is_none()
        && (edit_resp.has_focus() || ui.ctx().memory(|m| m.focused() == Some(edit_id)));
    (action, focused)
}

#[allow(clippy::too_many_arguments)]
fn render_task_row(
    ui: &mut egui::Ui,
    row: Rect,
    index: usize,
    item: &TodoItem,
    today: &str,
    menu_open: bool,
    reduce_motion: bool,
    theme: TodoPageTheme,
    s: f32,
) -> Option<TodoAction> {
    let done = item.is_done(today);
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
            paint_task_name(ui, label_rect, item, ct, theme, s);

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
        paint_task_name(ui, label_rect, item, ct, theme, s);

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

fn checkbox_rect(row: Rect, s: f32) -> Rect {
    let size = 15.0 * s;
    Rect::from_center_size(
        Pos2::new(row.left() + 8.0 * s + size * 0.5, row.center().y),
        Vec2::splat(size),
    )
}

fn right_control(row: Rect, width: f32, height: f32, inset: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(row.right() - inset - width, row.center().y - height * 0.5),
        Vec2::new(width, height),
    )
}

fn centered_input_rect(
    ui: &egui::Ui,
    row: Rect,
    left: f32,
    right: f32,
    role: TypeRole,
    s: f32,
) -> Rect {
    let line_h = ui.fonts(|f| f.row_height(&tfont(Surface::Panel, role, s)));
    let half_h = (line_h * 0.5).clamp(7.0 * s, row.height() * 0.45);
    Rect::from_min_max(
        Pos2::new(left, row.center().y - half_h),
        Pos2::new(right.max(left + 20.0 * s), row.center().y + half_h),
    )
}

fn paint_plus_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let half = size * 0.5;
    let st = Stroke::new((1.6 * s).max(1.2), color);
    painter.line_segment(
        [
            Pos2::new(center.x - half, center.y),
            Pos2::new(center.x + half, center.y),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - half),
            Pos2::new(center.x, center.y + half),
        ],
        st,
    );
}

fn paint_return_arrow_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size * 0.5;
    let p0 = Pos2::new(center.x + 0.72 * u, center.y - 0.52 * u);
    let p1 = Pos2::new(center.x + 0.72 * u, center.y + 0.26 * u);
    let p2 = Pos2::new(center.x - 0.72 * u, center.y + 0.26 * u);
    let head_up = Pos2::new(p2.x + 0.42 * u, p2.y - 0.40 * u);
    let head_dn = Pos2::new(p2.x + 0.42 * u, p2.y + 0.40 * u);
    let st = Stroke::new((1.45 * s).max(1.1), color);
    painter.add(egui::Shape::line(vec![p0, p1, p2], st));
    painter.add(egui::Shape::line(vec![head_up, p2, head_dn], st));
}

fn paint_more_dots_icon(painter: &egui::Painter, center: Pos2, color: Color32, s: f32) {
    let r = (1.3 * s).max(1.0);
    let step = 4.2 * s;
    for dx in [-step, 0.0, step] {
        painter.circle_filled(Pos2::new(center.x + dx, center.y), r, color);
    }
}

fn paint_action_pill(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    fill: Color32,
    ink: Color32,
    s: f32,
) {
    painter.rect_filled(rect, 5.5 * s, fill);
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
        ink,
    );
    paint_crisp_galley(
        painter,
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink,
    );
}

fn paint_empty_state(ui: &egui::Ui, rect: Rect, theme: TodoPageTheme, s: f32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let label = ui.painter().layout_no_wrap(
        "今天还没有待办".to_owned(),
        tfont(Surface::Panel, TypeRole::Callout, s),
        theme.muted,
    );
    let icon_size = 29.0 * s;
    let gap = 6.5 * s;
    let total_h = icon_size + gap + label.size().y;
    let top_y = rect.center().y - total_h * 0.5;
    let cx = rect.center().x;

    let icon_center = Pos2::new(cx, top_y + icon_size * 0.5);
    paint_minimal_checklist_icon(ui.painter(), icon_center, icon_size, theme, s);

    paint_crisp_galley(
        ui.painter(),
        Pos2::new(cx - label.size().x * 0.5, top_y + icon_size + gap),
        label,
        theme.muted,
    );
}

fn paint_minimal_checklist_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    theme: TodoPageTheme,
    s: f32,
) {
    let box_rect = Rect::from_center_size(center, Vec2::splat(size));
    let corner = 7.0 * s;
    painter.rect_stroke(
        box_rect,
        corner,
        Stroke::new((1.4 * s).max(1.0), theme.empty_icon),
        StrokeKind::Inside,
    );

    let line_st = Stroke::new((1.35 * s).max(1.0), theme.empty_icon);
    let soft_st = Stroke::new((1.25 * s).max(1.0), theme.empty_icon_soft);
    let check_x = center.x - size * 0.23;
    let line_left = center.x - size * 0.06;

    // 第 1 行：已勾选 + 长横线
    let y0 = center.y - size * 0.22;
    island_paint::paint_check_icon(
        painter,
        Pos2::new(check_x, y0),
        size * 0.17,
        1.0,
        (1.25 * s).max(1.0),
        theme.empty_icon,
    );
    painter.line_segment(
        [Pos2::new(line_left, y0), Pos2::new(center.x + size * 0.28, y0)],
        line_st,
    );

    // 第 2 行：已勾选 + 中横线
    let y1 = center.y;
    island_paint::paint_check_icon(
        painter,
        Pos2::new(check_x, y1),
        size * 0.17,
        1.0,
        (1.25 * s).max(1.0),
        theme.empty_icon,
    );
    painter.line_segment(
        [Pos2::new(line_left, y1), Pos2::new(center.x + size * 0.24, y1)],
        line_st,
    );

    // 第 3 行：未勾选圆圈 + 短横线
    let y2 = center.y + size * 0.22;
    painter.circle_stroke(Pos2::new(check_x, y2), size * 0.072, soft_st);
    painter.line_segment(
        [Pos2::new(line_left, y2), Pos2::new(center.x + size * 0.19, y2)],
        soft_st,
    );
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint_checkbox(
    painter: &egui::Painter,
    rect: Rect,
    ct: f32,
    highlighted: bool,
    theme: TodoPageTheme,
    s: f32,
) {
    let corner = 4.0 * s;
    if ct < 0.45 {
        let stroke_col = if highlighted {
            theme.accent
        } else {
            theme.check_border
        };
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new((1.3 * s).max(1.0), stroke_col),
            StrokeKind::Inside,
        );
    }
    if ct > 0.01 {
        let scale = ease_out_cubic((ct / 0.55).min(1.0));
        let fill_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        painter.rect_filled(fill_rect, corner * scale, theme.check_fill);
        let check_p = smoothstep(0.25, 1.0, ct);
        if check_p > 0.01 {
            island_paint::paint_check_icon(
                painter,
                rect.center(),
                8.2 * s,
                check_p,
                (1.6 * s).max(1.25),
                theme.check_ink,
            );
        }
    }
}

fn paint_task_name(
    ui: &egui::Ui,
    rect: Rect,
    item: &TodoItem,
    ct: f32,
    theme: TodoPageTheme,
    s: f32,
) {
    let painter = ui.painter().with_clip_rect(rect);
    let tag_galley = item.is_repeating().then(|| {
        let tag_ink = mix_rgb(theme.accent, theme.muted, ct * 0.75);
        let g = ui.painter().layout_no_wrap(
            item.schedule_label(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            tag_ink,
        );
        (g, tag_ink)
    });
    let tag_reserved = tag_galley
        .as_ref()
        .map_or(0.0, |(g, _)| g.size().x + 6.0 * s);
    let max_title_w = (rect.width() - tag_reserved).max(24.0 * s);

    let title_ink = mix_rgb(theme.primary, theme.muted, ct);
    let name = fit_single_line_galley(
        ui.painter(),
        &item.text,
        tfont(Surface::Panel, TypeRole::Body, s),
        title_ink,
        max_title_w,
    );
    let title_w = name.size().x.min(max_title_w);
    let title_pos = Pos2::new(rect.left(), rect.center().y - name.size().y * 0.5);
    paint_crisp_galley(&painter, title_pos, name, title_ink);

    if let Some((tag, tag_ink)) = tag_galley {
        let tag_x = rect.left() + title_w + 6.0 * s;
        if tag_x < rect.right() {
            paint_crisp_galley(
                &painter,
                Pos2::new(tag_x, rect.center().y - tag.size().y * 0.5 + 0.3 * s),
                tag,
                tag_ink,
            );
        }
    }

    if ct > 0.01 && title_w > 0.0 {
        let strike_w = title_w * smoothstep(0.15, 1.0, ct);
        if strike_w > 0.5 {
            painter.hline(
                rect.left()..=rect.left() + strike_w,
                rect.center().y + 0.5 * s,
                Stroke::new((1.05 * s).max(1.0), theme.strike_ink),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DesktopSkinPreset;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct TempDataDirGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        prev: Option<std::ffi::OsString>,
        dir: std::path::PathBuf,
    }

    impl TempDataDirGuard {
        fn new(tag: &str) -> Self {
            let lock = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
            let prev = std::env::var_os("PEEKO_DATA_DIR");
            let dir = std::env::temp_dir().join(format!(
                "pawkit-todo-redesign-test-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::create_dir_all(&dir);
            std::env::set_var("PEEKO_DATA_DIR", &dir);
            Self { _lock: lock, prev, dir }
        }
    }

    impl Drop for TempDataDirGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(value) => std::env::set_var("PEEKO_DATA_DIR", value),
                None => std::env::remove_var("PEEKO_DATA_DIR"),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn key_press(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.visual_bounding_rect())),
            egui::Shape::Vec(list) => {
                for item in list {
                    collect_texts(item, out);
                }
            }
            _ => {}
        }
    }

    fn flatten_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(list) => {
                for item in list {
                    flatten_shapes(item, out);
                }
            }
            other => out.push(other),
        }
    }

    struct TodoHarness {
        _env: TempDataDirGuard,
        ctx: egui::Context,
        state: PawPanelState,
        settings: Settings,
        daily: DailyState,
        weather: WeatherPairSnapshot,
        clip_svc: SafeClipboardService,
        bag: PawBagSummary,
        now: DateTime<Local>,
    }

    impl TodoHarness {
        fn new(tag: &str) -> Self {
            let env = TempDataDirGuard::new(tag);
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let mut settings = Settings::default();
            settings.paw_reduce_motion = true;
            Self {
                _env: env,
                ctx,
                state: PawPanelState::default(),
                settings,
                daily: DailyState::default(),
                weather: WeatherPairSnapshot::default(),
                clip_svc: SafeClipboardService::start(false, || {}),
                bag: PawBagSummary {
                    icon: PawBagIcon::Paw,
                    has_more_dot: false,
                    hover_tooltip: String::new(),
                    items: Vec::new(),
                },
                now: Local::now(),
            }
        }

        fn frame_out(&mut self, events: Vec<egui::Event>) -> (bool, egui::FullOutput) {
            let mut writing = false;
            let skin = crate::ui::theme::DesktopSkinPalette::resolve(
                self.settings.desktop_skin,
                10 * 60,
                self.settings.desktop_skin == DesktopSkinPreset::ClassicBlack,
            );
            set_desktop_skin(&self.ctx, skin);
            set_active_drawer_scale(&self.ctx, 1.0);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0))),
                focused: true,
                events,
                ..Default::default()
            };
            let output = self.ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut body = PawPanelBodyData {
                        now: self.now,
                        settings: &self.settings,
                        daily: &mut self.daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &self.weather,
                        clip_svc: &self.clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        bag: &self.bag,
                        unreads_count: 0,
                    };
                    writing = self.state.render_tab_todo(ui, &mut body);
                });
            });
            (writing, output)
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> bool {
            self.frame_out(events).0
        }

        fn click(&mut self, pos: Pos2) -> (bool, egui::FullOutput) {
            self.frame_out(vec![egui::Event::PointerMoved(pos)]);
            self.frame_out(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            self.frame_out(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ])
        }

        fn texts(&self, output: &egui::FullOutput) -> Vec<(String, Rect)> {
            let mut texts = Vec::new();
            for cs in &output.shapes {
                collect_texts(&cs.shape, &mut texts);
            }
            texts
        }

        fn find_text(&self, output: &egui::FullOutput, label: &str) -> Rect {
            self.texts(output)
                .into_iter()
                .find(|(t, _)| t == label)
                .map(|(_, r)| r)
                .unwrap_or_else(|| {
                    panic!(
                        "missing text {label:?}; visible={:?}",
                        self.texts(output)
                    )
                })
        }

        fn focused(&self) -> Option<Id> {
            self.ctx.memory(|m| m.focused())
        }
    }

    #[test]
    fn todo_add_inline_input_submits_on_enter_with_single_day_mask_and_respects_ime() {
        let mut h = TodoHarness::new("add");
        let (writing, out) = h.frame_out(vec![]);
        assert!(!writing);
        let hint_rect = h.find_text(&out, "写下第一件事...");
        let _ = h.find_text(&out, "今天还没有待办");

        // 点击首行输入栏聚焦
        let (writing, _) = h.click(hint_rect.center());
        assert!(writing);
        let focused = h.focused().expect("row 1 input should be focused");

        // Frame N: preedit + Enter 不得提交
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("kaihui".into())),
            key_press(Key::Enter),
        ]));
        assert!(h.daily.todos.is_empty());
        assert_eq!(h.focused(), Some(focused));

        // Frame N+1: 候选词确认提交文本，保持焦点且不入库
        assert!(h.frame(vec![
            key_press(Key::Enter),
            egui::Event::Ime(egui::ImeEvent::Commit("开会".into())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "开会");
        assert!(h.daily.todos.is_empty());
        assert_eq!(h.focused(), Some(focused));

        // Frame N+2: 普通回车立刻添加单次任务（repeat_mask == 0）并保持输入焦点便于连续录入
        let (writing, _out) = h.frame_out(vec![key_press(Key::Enter)]);
        assert!(writing);
        assert_eq!(h.daily.todos.len(), 1);
        assert_eq!(h.daily.todos[0].text, "开会");
        assert_eq!(h.daily.todos[0].repeat_mask, 0);
        assert!(h.state.todo_draft.is_empty());
        assert_eq!(h.focused(), Some(focused));
        let (_, out) = h.frame_out(vec![]);
        let _ = h.find_text(&out, "添加一条待办...");
        let _ = h.find_text(&out, "开会");
        assert!(out
            .shapes
            .iter()
            .all(|s| !matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "今天还没有待办")));

        // 按 Esc 失焦退出文本编辑
        assert!(!h.frame(vec![key_press(Key::Escape)]));
    }

    #[test]
    fn todo_checkbox_toggles_and_sinks_completed_items_to_bottom() {
        let mut h = TodoHarness::new("sink");
        h.daily.todos.push(TodoItem::new("核对项目进度".into(), 0));
        h.daily.todos.push(TodoItem::new("柴犬角色创作".into(), 0));
        h.daily.todos.push(TodoItem::new("部署代码".into(), 0));

        let (_, out) = h.frame_out(vec![]);
        let r0 = h.find_text(&out, "核对项目进度");
        let r1 = h.find_text(&out, "柴犬角色创作");
        let r2 = h.find_text(&out, "部署代码");
        assert!(r0.center().y < r1.center().y && r1.center().y < r2.center().y);

        // 点击第 1 项左侧复选框位置 -> 标记完成并沉至列表底部
        let check_pos = Pos2::new(r0.left() - 16.0, r0.center().y);
        h.click(check_pos);
        assert!(h.daily.todos[0].done_once);

        let (_, out) = h.frame_out(vec![]);
        let done_r = h.find_text(&out, "核对项目进度");
        let active1_r = h.find_text(&out, "柴犬角色创作");
        let active2_r = h.find_text(&out, "部署代码");
        assert!(
            active1_r.center().y < active2_r.center().y
                && active2_r.center().y < done_r.center().y,
            "已完成项应沉到列表底部: active1={active1_r:?}, active2={active2_r:?}, done={done_r:?}"
        );

        // 再次点击复选框取消完成 -> 恢复原始相对位置
        h.click(Pos2::new(done_r.left() - 16.0, done_r.center().y));
        assert!(!h.daily.todos[0].done_once);
        let (_, out) = h.frame_out(vec![]);
        let restored_r = h.find_text(&out, "核对项目进度");
        let next_r = h.find_text(&out, "柴犬角色创作");
        assert!(restored_r.center().y < next_r.center().y);
    }

    #[test]
    fn todo_row_more_menu_edits_inline_with_ime_and_removes_task() {
        let mut h = TodoHarness::new("menu");
        // 使用每日掩码（含周末），避免测试在周六/周日运行时被工作日过滤
        h.daily.todos.push(TodoItem::new("买菜".into(), 0b0111_1111));
        h.daily.todos.push(TodoItem::new("取快递".into(), 0));

        let (_, out) = h.frame_out(vec![]);
        let row0_text = h.find_text(&out, "买菜");
        // 行末「⋯」位于容器右侧约 360 - 8 (panel margin) - 16 附近
        let more_pos = Pos2::new(336.0, row0_text.center().y);
        h.click(more_pos);
        let (_, out) = h.frame_out(vec![]);
        let edit_btn = h.find_text(&out, "编辑");
        let _remove_btn = h.find_text(&out, "移除");

        // 点击「编辑」进入行内编辑态
        let (writing, _) = h.click(edit_btn.center());
        assert!(writing);
        assert!(h.frame(vec![]));
        let focused = h.focused().expect("inline edit input should be focused");

        // Frame N: preedit + Enter 不得保存
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("zuofan".into())),
            key_press(Key::Enter),
        ]));
        assert_eq!(h.daily.todos[0].text, "买菜");
        assert_eq!(h.focused(), Some(focused));

        // Frame N+1: 候选词确认后保持焦点且不立即保存
        assert!(h.frame(vec![
            key_press(Key::Enter),
            egui::Event::Ime(egui::ImeEvent::Commit("做饭".into())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.daily.todos[0].text, "买菜");
        assert_eq!(h.focused(), Some(focused));

        // Frame N+2: 普通回车保存重命名并保留原重复掩码
        assert!(!h.frame(vec![key_press(Key::Enter)]));
        assert_eq!(h.daily.todos[0].text, "买菜做饭");
        assert_eq!(h.daily.todos[0].repeat_mask, 0b0111_1111);

        // 打开第 2 项的「⋯」菜单并点击「移除」
        let (_, out) = h.frame_out(vec![]);
        let row1_text = h.find_text(&out, "取快递");
        h.click(Pos2::new(336.0, row1_text.center().y));
        let (_, out) = h.frame_out(vec![]);
        let remove_btn = h.find_text(&out, "移除");
        h.click(remove_btn.center());
        assert_eq!(h.daily.todos.len(), 1);
        assert_eq!(h.daily.todos[0].text, "买菜做饭");
    }

    #[test]
    fn todo_ime_backspace_and_escape_preserve_prefix_and_editing() {
        let mut h = TodoHarness::new("keys");
        let (_, out) = h.frame_out(vec![]);
        let hint_rect = h.find_text(&out, "写下第一件事...");
        assert!(h.click(hint_rect.center()).0);

        assert!(h.frame(vec![egui::Event::Text("今天".into())]));
        assert_eq!(h.state.todo_draft, "今天");

        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("kai".into())),
        ]));
        assert_eq!(h.state.todo_draft, "今天kai");

        // 组合态 Backspace 不得误删已提交前缀
        assert!(h.frame(vec![
            key_press(Key::Backspace),
            egui::Event::Ime(egui::ImeEvent::Preedit("ka".into())),
        ]));
        assert_eq!(h.state.todo_draft, "今天ka");

        // 组合态 Escape 不得退出编辑
        assert!(h.frame(vec![
            key_press(Key::Escape),
            egui::Event::Ime(egui::ImeEvent::Preedit(String::new())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "今天");

        // 结束组合后普通 Backspace 与 Escape 恢复正常
        assert!(h.frame(vec![key_press(Key::Backspace)]));
        assert_eq!(h.state.todo_draft, "今");
        assert!(!h.frame(vec![key_press(Key::Escape)]));
    }

    #[test]
    fn todo_ime_backspace_same_frame_disabled_and_no_empty_preedit_preserves_committed_text() {
        let mut h = TodoHarness::new("ime-backspace-sogou");
        let (_, out) = h.frame_out(vec![]);
        let hint_rect = h.find_text(&out, "写下第一件事...");
        assert!(h.click(hint_rect.center()).0);

        // 先提交完整中文前缀
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("xichuangdanhebeitao".into())),
        ]));
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Commit("洗床单和被套".into())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套");

        // 1. 组合态输入拼音 "bin"，随后同帧收到 Backspace + Disabled（无 Preedit("")）：
        // 必须仅清除未提交拼音 "bin"，完整保留已提交前缀 "洗床单和被套"
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("bin".into())),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套bin");
        assert!(h.frame(vec![
            key_press(Key::Backspace),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套");

        // 2. 组合态逐字退格至最后一个拼音并伴随 Preedit("") + Backspace + Disabled：
        // 不得误删已提交中文末字「套」
        assert!(h.frame(vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("bi".into())),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套bi");
        assert!(h.frame(vec![
            key_press(Key::Backspace),
            egui::Event::Ime(egui::ImeEvent::Preedit("b".into())),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套b");
        assert!(h.frame(vec![
            key_press(Key::Backspace),
            egui::Event::Ime(egui::ImeEvent::Preedit(String::new())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套");

        // 3. 无前置 Enabled 时直接 Preedit("bin") -> Disabled（无 Preedit("")），仍应只删预编辑
        assert!(h.frame(vec![egui::Event::Ime(egui::ImeEvent::Preedit(
            "bin".into(),
        ))]));
        assert_eq!(h.state.todo_draft, "洗床单和被套bin");
        assert!(h.frame(vec![egui::Event::Ime(egui::ImeEvent::Disabled)]));
        assert_eq!(h.state.todo_draft, "洗床单和被套");

        // 4. 即使处于非组合态，同帧 Disabled + Backspace 也不得泄漏 Backspace
        assert!(h.frame(vec![
            key_press(Key::Backspace),
            egui::Event::Ime(egui::ImeEvent::Disabled),
        ]));
        assert_eq!(h.state.todo_draft, "洗床单和被套");

        // 5. IME 彻底结束后的普通 Backspace 应正常删除「套」
        assert!(h.frame(vec![key_press(Key::Backspace)]));
        assert_eq!(h.state.todo_draft, "洗床单和被");
    }

    #[test]
    fn todo_single_column_zero_overflow_and_opaque_strokes_across_skins() {
        for preset in [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::MistMica,
        ] {
            let mut h = TodoHarness::new("skins");
            h.settings.desktop_skin = preset;
            let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0));

            // 1. 空态检查：零越界 + 所有 22..360 矩形描边不透明且 >= 1px
            let (_, empty_out) = h.frame_out(vec![]);
            let mut flat = Vec::new();
            for cs in &empty_out.shapes {
                flatten_shapes(&cs.shape, &mut flat);
            }
            for shape in &flat {
                if let egui::Shape::Rect(r) = shape {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "{preset:?} 空态矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }
            for (txt, rect) in h.texts(&empty_out) {
                if txt.is_empty() {
                    continue;
                }
                assert!(
                    bounds.expand(1.0).contains_rect(rect),
                    "{preset:?} 空态文本 {txt:?} 越界: {rect:?}"
                );
            }

            // 2. 单列列表态（含长标题、悬停态、菜单展开态、已完成项）
            h.daily.todos.push(TodoItem::new("核对项目进度与极长单行待办标题溢出回归验证任务".into(), 0));
            h.daily.todos.push(TodoItem::new("柴犬角色创作".into(), 0));
            let mut done_item = TodoItem::new("部署代码".into(), 0);
            done_item.done_once = true;
            h.daily.todos.push(done_item);

            let (_, list_out) = h.frame_out(vec![]);
            let r1 = h.find_text(&list_out, "柴犬角色创作");
            let r2 = h.find_text(&list_out, "部署代码");
            assert!(
                (r1.left() - r2.left()).abs() <= 1.5,
                "{preset:?} 单列任务标题应左对齐: r1={r1:?}, r2={r2:?}"
            );

            // 悬停第 2 行并检查不透明描边与零越界
            let (_, hover_out) = h.frame_out(vec![egui::Event::PointerMoved(r1.center())]);
            let mut flat = Vec::new();
            for cs in &hover_out.shapes {
                flatten_shapes(&cs.shape, &mut flat);
            }
            for shape in &flat {
                if let egui::Shape::Rect(r) = shape {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "{preset:?} 列表态矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }
            for (txt, rect) in h.texts(&hover_out) {
                if txt.is_empty() {
                    continue;
                }
                assert!(
                    bounds.expand(1.0).contains_rect(rect),
                    "{preset:?} 列表文本 {txt:?} 越界: {rect:?}"
                );
            }
        }
    }
}
