//! 单列待办清单：顶部常驻内联输入栏、左侧勾选沉底、行末「⋯」内联编辑与移除。

use super::tab_helpers::{fit_single_line_galley, text_edit_wants_focus};
use super::todo_theme::{todo_page_theme, TodoPageTheme};
use super::*;
use crate::config::{TodoItem, TodoPreset};
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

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

#[allow(clippy::too_many_arguments)]
fn render_templates_bar(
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
fn render_inline_add_bar(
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
fn render_inline_scheduler_bar(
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
fn render_editing_row(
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
fn render_task_row(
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

fn paint_clock_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let r = size * 0.44;
    let st = Stroke::new((1.25 * s).max(1.0), color);
    painter.circle_stroke(center, r, st);
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(center.x, center.y - r * 0.56),
            center,
            Pos2::new(center.x + r * 0.46, center.y + r * 0.14),
        ],
        st,
    ));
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

#[allow(clippy::too_many_arguments)]
fn render_empty_state(
    ui: &mut egui::Ui,
    rect: Rect,
    templates_open: bool,
    _work_start: &str,
    _offwork_time: &str,
    theme: TodoPageTheme,
    s: f32,
) -> Option<TodoAction> {
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let label = ui.painter().layout_no_wrap(
        "今天还没有待办".to_owned(),
        tfont(Surface::Panel, TypeRole::Callout, s),
        theme.muted,
    );
    let show_pills = !templates_open && rect.height() >= 38.0 * s;
    let show_icon = if show_pills {
        rect.height() >= 66.0 * s
    } else {
        rect.height() >= 38.0 * s
    };
    let icon_size = if show_pills { 23.0 * s } else { 19.0 * s };
    let icon_gap = 4.0 * s;
    let pill_gap = 6.0 * s;
    let pill_h = 19.0 * s;

    let mut total_h = label.size().y;
    if show_icon {
        total_h += icon_size + icon_gap;
    }
    if show_pills {
        total_h += pill_gap + pill_h;
    }

    let mut cur_y = (rect.center().y - total_h * 0.5).max(rect.top());
    let cx = rect.center().x;

    if show_icon {
        let icon_center = Pos2::new(cx, cur_y + icon_size * 0.5);
        paint_minimal_checklist_icon(ui.painter(), icon_center, icon_size, theme, s);
        cur_y += icon_size + icon_gap;
    }

    let label_h = label.size().y;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(cx - label.size().x * 0.5, cur_y),
        label,
        theme.muted,
    );
    cur_y += label_h;

    if !show_pills {
        return None;
    }

    cur_y += pill_gap;
    let items = [
        (
            "paw_todo_empty_tpl_clock",
            "+ 上下班打卡",
            TodoPreset::WorkClockInOut,
        ),
        (
            "paw_todo_empty_tpl_weekly",
            "+ 周五交周报",
            TodoPreset::FridayWeeklyReport,
        ),
    ];
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, lbl, _)| {
            ui.painter()
                .layout_no_wrap(
                    (*lbl).to_owned(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    theme.secondary,
                )
                .size()
                .x
                + 12.0 * s
        })
        .collect();
    let between = 7.0 * s;
    let row_w = widths.iter().sum::<f32>() + between * (widths.len().saturating_sub(1) as f32);
    let mut px = (cx - row_w * 0.5).max(rect.left() + 4.0 * s);
    let mut action = None;

    for ((id_salt, lbl, preset), w) in items.into_iter().zip(widths) {
        if px + w > rect.right() - 2.0 * s {
            break;
        }
        let pill_rect = Rect::from_min_size(Pos2::new(px, cur_y), Vec2::new(w, pill_h));
        let resp = ui
            .interact(pill_rect, ui.make_persistent_id(id_salt), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), lbl)
        });
        let hov = resp.hovered() || resp.has_focus();
        let fill = if hov {
            theme.pill_hover_bg
        } else {
            theme.pill_bg
        };
        let ink = if hov { theme.primary } else { theme.secondary };
        paint_action_pill(ui.painter(), pill_rect, lbl, fill, ink, s);
        if resp.clicked() {
            action = Some(TodoAction::ApplyPreset(preset));
        }
        px = pill_rect.right() + between;
    }

    action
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
        let check_p = smoothstep((ct - 0.25) / 0.75);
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

#[allow(clippy::too_many_arguments)]
fn paint_task_name(
    ui: &egui::Ui,
    rect: Rect,
    item: &TodoItem,
    ct: f32,
    due_undone: bool,
    theme: TodoPageTheme,
    s: f32,
) {
    let painter = ui.painter().with_clip_rect(rect);

    let time_badge = item.normalized_remind_time().map(|rt| {
        let text = if item.nag_until_done {
            format!("{rt}·催")
        } else {
            rt
        };
        let (ink, bg, weight) = if due_undone {
            (theme.danger, Some(theme.danger_soft), Weight::Medium)
        } else {
            let base = if item.nag_until_done {
                theme.accent
            } else {
                theme.secondary
            };
            (mix_rgb(base, theme.muted, ct * 0.75), None, Weight::Regular)
        };
        let g = ui.painter().layout_no_wrap(
            text,
            tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
            ink,
        );
        (g, ink, bg)
    });

    let tag_galley = item.is_repeating().then(|| {
        let tag_ink = mix_rgb(theme.accent, theme.muted, ct * 0.75);
        let g = ui.painter().layout_no_wrap(
            item.schedule_label(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            tag_ink,
        );
        (g, tag_ink)
    });

    let time_reserved = time_badge.as_ref().map_or(0.0, |(g, _, bg)| {
        let pad = if bg.is_some() { 8.0 * s } else { 0.0 };
        g.size().x + pad + 5.5 * s
    });
    let tag_reserved = tag_galley
        .as_ref()
        .map_or(0.0, |(g, _)| g.size().x + 5.0 * s);
    let max_title_w = (rect.width() - time_reserved - tag_reserved).max(24.0 * s);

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

    let mut cur_x = rect.left() + title_w;
    if let Some((badge, badge_ink, badge_bg)) = time_badge {
        let pad_x = if badge_bg.is_some() { 4.0 * s } else { 0.0 };
        let bw = badge.size().x + pad_x * 2.0;
        let bx = cur_x + 5.5 * s;
        if bx + bw <= rect.right() + 0.5 {
            if let Some(fill) = badge_bg {
                let bh = (badge.size().y + 2.5 * s).min(rect.height() - 4.0 * s);
                let br = Rect::from_min_size(
                    Pos2::new(bx, rect.center().y - bh * 0.5),
                    Vec2::new(bw, bh),
                );
                painter.rect_filled(br, 4.0 * s, fill);
            }
            paint_crisp_galley(
                &painter,
                Pos2::new(bx + pad_x, rect.center().y - badge.size().y * 0.5 + 0.2 * s),
                badge,
                badge_ink,
            );
            cur_x = bx + bw;
        }
    }

    if let Some((tag, tag_ink)) = tag_galley {
        let tag_x = cur_x + 5.0 * s;
        if tag_x + tag.size().x <= rect.right() + 0.5 {
            paint_crisp_galley(
                &painter,
                Pos2::new(tag_x, rect.center().y - tag.size().y * 0.5 + 0.3 * s),
                tag,
                tag_ink,
            );
        }
    }

    if ct > 0.01 && title_w > 0.0 {
        let strike_w = title_w * smoothstep((ct - 0.15) / 0.85);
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

    #[test]
    fn todo_workplace_templates_create_scheduled_nag_items_and_deduplicate() {
        use chrono::TimeZone;

        let mut h = TodoHarness::new("workplace-templates");
        h.now = chrono::Local
            .with_ymd_and_hms(2026, 11, 30, 10, 0, 0)
            .unwrap(); // 周一
        h.state.toolbox_state.store_loaded = true;
        h.state.toolbox_state.store.salary.start_time = "08:30".into();
        h.settings.offwork_time = "19:15".into();

        // 1. 空态快捷添加「+ 上下班打卡」
        let (_, empty_out) = h.frame_out(vec![]);
        let _ = h.find_text(&empty_out, "今天还没有待办");
        let clock_pill = h.find_text(&empty_out, "+ 上下班打卡");
        let _weekly_pill = h.find_text(&empty_out, "+ 周五交周报");
        h.click(clock_pill.center());

        assert_eq!(h.daily.todos.len(), 2);
        assert_eq!(h.daily.todos[0].text, "上班打卡");
        assert_eq!(h.daily.todos[0].repeat_mask, 0b0001_1111);
        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("08:30"));
        assert!(h.daily.todos[0].nag_until_done);
        assert_eq!(h.daily.todos[1].text, "下班打卡");
        assert_eq!(h.daily.todos[1].repeat_mask, 0b0001_1111);
        assert_eq!(h.daily.todos[1].remind_time.as_deref(), Some("19:15"));
        assert!(h.daily.todos[1].nag_until_done);

        // 2. 打开模板条重复点击「上下班打卡」应去重并自动收起模板条
        h.state.todo_templates_open = true;
        let (_, tpl_out) = h.frame_out(vec![]);
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0));
        for (txt, rect) in h.texts(&tpl_out) {
            if !txt.is_empty() {
                assert!(
                    bounds.expand(1.0).contains_rect(rect),
                    "模板条文本 {txt:?} 越界: {rect:?}"
                );
            }
        }
        let tpl_clock = h.find_text(&tpl_out, "上下班打卡");
        let _tpl_close = h.find_text(&tpl_out, "收起");
        h.click(tpl_clock.center());
        assert_eq!(h.daily.todos.len(), 2, "重复应用上下班打卡模板应去重");
        assert!(!h.state.todo_templates_open);

        // 3. 模板条添加「周五交周报」并验证去重
        h.state.todo_templates_open = true;
        let (_, tpl_out) = h.frame_out(vec![]);
        let tpl_weekly = h.find_text(&tpl_out, "周五交周报");
        h.click(tpl_weekly.center());
        assert_eq!(h.daily.todos.len(), 3);
        assert_eq!(h.daily.todos[2].text, "周五交周报");
        assert_eq!(h.daily.todos[2].repeat_mask, 0b0001_0000);
        assert_eq!(h.daily.todos[2].remind_time.as_deref(), Some("16:30"));
        assert!(h.daily.todos[2].nag_until_done);
        assert!(!h.state.todo_templates_open);

        h.state.todo_templates_open = true;
        let (_, tpl_out) = h.frame_out(vec![]);
        let tpl_weekly = h.find_text(&tpl_out, "周五交周报");
        h.click(tpl_weekly.center());
        assert_eq!(h.daily.todos.len(), 3, "重复应用周五交周报模板应去重");
    }

    #[test]
    fn todo_inline_scheduler_creates_and_edits_timed_nag_item_within_168pt_height() {
        use chrono::TimeZone;

        let mut h = TodoHarness::new("inline-scheduler");
        h.now = chrono::Local
            .with_ymd_and_hms(2026, 11, 30, 17, 0, 0)
            .unwrap();
        assert_eq!(h.state.todo_panel_height(0), 168.0);
        assert_eq!(h.state.todo_panel_height(12), 168.0);

        // 1. 打开内联定时条并检查全部皮肤零越界与不透明描边
        h.state.todo_time_open = true;
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 220.0));
        for preset in [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::MistMica,
        ] {
            h.settings.desktop_skin = preset;
            let (_, sched_out) = h.frame_out(vec![]);
            let mut flat = Vec::new();
            for cs in &sched_out.shapes {
                flatten_shapes(&cs.shape, &mut flat);
            }
            for shape in &flat {
                if let egui::Shape::Rect(r) = shape {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "{preset:?} 定时条矩形描边须 >= 1px 且不透明: rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }
            for (txt, rect) in h.texts(&sched_out) {
                if !txt.is_empty() {
                    assert!(
                        bounds.expand(1.0).contains_rect(rect),
                        "{preset:?} 定时条文本 {txt:?} 越界: {rect:?}"
                    );
                }
            }
        }

        // 2. 选择 16:30 快捷时刻并输入待办提交
        let (_, sched_out) = h.frame_out(vec![]);
        let p_1630 = h.find_text(&sched_out, "16:30");
        let _nag_btn = h.find_text(&sched_out, "持续催办");
        h.click(p_1630.center());
        assert_eq!(h.state.todo_remind_time, "16:30");
        assert!(h.state.todo_nag);

        let (_, out) = h.frame_out(vec![]);
        let hint_rect = h.find_text(&out, "写下第一件事...");
        h.click(hint_rect.center());
        let _ = h.frame(vec![egui::Event::Text("提交周报".into())]);
        let _ = h.frame(vec![key_press(Key::Enter)]);

        assert_eq!(h.daily.todos.len(), 1);
        assert_eq!(h.daily.todos[0].text, "提交周报");
        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("16:30"));
        assert!(h.daily.todos[0].nag_until_done);
        assert!(h.state.todo_remind_time.is_empty());
        assert!(!h.state.todo_nag);
        assert!(!h.state.todo_time_open);

        // 3. 17:00 时 16:30 任务应渲染「16:30·催」且零越界
        let (_, list_out) = h.frame_out(vec![]);
        let badge_r = h.find_text(&list_out, "16:30·催");
        assert!(bounds.expand(1.0).contains_rect(badge_r));

        // 4. 行内编辑修改定时时刻与关闭催办
        let row_r = h.find_text(&list_out, "提交周报");
        h.click(Pos2::new(336.0, row_r.center().y));
        let (_, menu_out) = h.frame_out(vec![]);
        let edit_btn = h.find_text(&menu_out, "编辑");
        h.click(edit_btn.center());
        assert!(h.frame(vec![]));
        if let TodoComposer::Edit {
            ref mut remind_time,
            ..
        } = h.state.todo_composer
        {
            *remind_time = "18:30".into();
        }
        let (_, edit_out) = h.frame_out(vec![]);
        let nag_chip = h.find_text(&edit_out, "催");
        h.click(nag_chip.center());
        assert!(!h.frame(vec![key_press(Key::Enter)]));

        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("18:30"));
        assert!(!h.daily.todos[0].nag_until_done);
    }

    #[test]
    fn todo_header_templates_pill_preserves_centered_date_time_baseline() {
        use chrono::TimeZone;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let media = MediaSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let now = chrono::Local
            .with_ymd_and_hms(2026, 11, 25, 22, 3, 0)
            .unwrap();
        let mut panel = PawPanelState::default();

        let run_hdr = |panel: &mut PawPanelState,
                       tab: PawTab,
                       daily: &mut DailyState,
                       events: Vec<egui::Event>| {
            panel.active_tab = tab;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(403.0, 80.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let mut body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &service,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            panel.render_workbench_header(
                                ui,
                                &PawTab::ALL,
                                &mut body,
                                &style,
                                true,
                                false,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };

        let find_text_shape = |out: &egui::FullOutput, value: &str| {
            let mut flat = Vec::new();
            for cs in &out.shapes {
                flatten_shapes(&cs.shape, &mut flat);
            }
            flat.into_iter()
                .find_map(|shape| match shape {
                    egui::Shape::Text(t) if t.galley.text() == value => {
                        Some((t.pos, t.visual_bounding_rect()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing header text {value:?}"))
        };

        let music_out = run_hdr(&mut panel, PawTab::Music, &mut daily, vec![]);
        let (ref_date_pos, _) = find_text_shape(&music_out, "11月25日 周三");
        let (ref_time_pos, _) = find_text_shape(&music_out, "22:03");

        let todo_out = run_hdr(&mut panel, PawTab::Todo, &mut daily, vec![]);
        let (todo_date_pos, _) = find_text_shape(&todo_out, "11月25日 周三");
        let (todo_time_pos, todo_time_rect) = find_text_shape(&todo_out, "22:03");
        let (_, tpl_rect) = find_text_shape(&todo_out, "模板");

        assert_eq!(todo_date_pos, ref_date_pos);
        assert_eq!(todo_time_pos, ref_time_pos);
        assert!(
            tpl_rect.left() > todo_time_rect.right() && tpl_rect.right() < 360.0,
            "「模板」胶囊应位于时间右侧与图钉左侧之间: time={todo_time_rect:?}, tpl={tpl_rect:?}"
        );

        // 点击「模板」应切换展开并关闭时间配置条与行内菜单
        panel.todo_time_open = true;
        panel.todo_composer = TodoComposer::Menu { index: 0 };
        let click_pos = tpl_rect.center();
        for pressed in [true, false] {
            let _ = run_hdr(
                &mut panel,
                PawTab::Todo,
                &mut daily,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(panel.todo_templates_open);
        assert!(!panel.todo_time_open);
        assert_eq!(panel.todo_composer, TodoComposer::Closed);
    }

    #[test]
    fn todo_invalid_hhmm_blocks_silent_schedule_wipe_on_add_and_edit() {
        let mut h = TodoHarness::new("invalid-hhmm-guard");

        // 1. 新增态：输入非法时刻 "25:99" 时回车，绝不静默丢弃时刻，而是展开定时栏并保持草稿
        h.state.todo_draft = "重要汇报".into();
        h.state.todo_remind_time = "25:99".into();
        h.state.todo_nag = true;
        h.state.todo_time_open = false;
        let (_, out) = h.frame_out(vec![]);
        let input_r = h.find_text(&out, "重要汇报");
        h.click(input_r.center());
        assert!(h.frame(vec![key_press(Key::Enter)]));
        assert!(h.daily.todos.is_empty(), "非法 HH:MM 不得直接提交并丢失定时设置");
        assert!(h.state.todo_time_open, "非法 HH:MM 应自动展开定时栏提示红框");
        assert_eq!(h.state.todo_draft, "重要汇报");

        // 修正为全角冒号 "09：30" 后在时间框按回车即可正常提交
        h.state.todo_remind_time = "09：30".into();
        let _ = h.frame(vec![key_press(Key::Enter)]);
        assert_eq!(h.daily.todos.len(), 1);
        assert_eq!(h.daily.todos[0].text, "重要汇报");
        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));
        assert!(h.daily.todos[0].nag_until_done);

        // 2. 行内编辑态：改成非法时刻 "09:30:extra"
        let (_, list_out) = h.frame_out(vec![]);
        let row_r = h.find_text(&list_out, "重要汇报");
        h.click(Pos2::new(336.0, row_r.center().y));
        let (_, menu_out) = h.frame_out(vec![]);
        let edit_btn = h.find_text(&menu_out, "编辑");
        h.click(edit_btn.center());
        assert!(h.frame(vec![]));

        if let TodoComposer::Edit {
            ref mut draft,
            ref mut remind_time,
            ..
        } = h.state.todo_composer
        {
            *draft = "重要汇报（已改名）".into();
            *remind_time = "09:30:extra".into();
        }
        // 按 Enter：保持编辑态不关闭，不覆盖原 09:30
        assert!(h.frame(vec![key_press(Key::Enter)]));
        assert!(matches!(h.state.todo_composer, TodoComposer::Edit { .. }));
        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));

        // 点击行外区域：提交合法标题修改，同时保留原定时 "09:30" 与持续催办，绝不静默清空
        h.click(Pos2::new(40.0, 14.0));
        assert_eq!(h.state.todo_composer, TodoComposer::Closed);
        assert_eq!(h.daily.todos[0].text, "重要汇报（已改名）");
        assert_eq!(h.daily.todos[0].remind_time.as_deref(), Some("09:30"));
        assert!(h.daily.todos[0].nag_until_done);
    }

    #[test]
    fn todo_two_rows_with_scheduler_bar_fit_cleanly_and_scrolled_menu_never_blocks_top_input() {
        let mut h = TodoHarness::new("two-row-fit-and-scroll-menu");
        h.daily.todos.push(TodoItem::new("第一项任务".into(), 0));
        h.daily.todos.push(TodoItem::new("第二项任务".into(), 0));
        h.state.todo_time_open = true;

        let (_, out) = h.frame_out(vec![egui::Event::PointerMoved(Pos2::new(180.0, 90.0))]);
        let r1 = h.find_text(&out, "第一项任务");
        let r2 = h.find_text(&out, "第二项任务");
        assert!(
            r2.bottom() <= 8.0 + BODY_HEIGHT + 0.5,
            "定时条展开时前两行必须完整容纳无裁剪: r1={r1:?}, r2={r2:?}"
        );
        assert!(
            !super::is_panel_wheel_owned(&h.ctx),
            "仅 2 条待办且定时条展开时不应产生微滚动抢占滚轮"
        );

        // 追加更多待办使列表可滚动，展开第 0 行菜单后向下滚动使第 0 行滚出顶部，点击顶部输入栏应正常关闭菜单并聚焦输入栏
        h.state.todo_time_open = false;
        for idx in 3..=7 {
            h.daily.todos.push(TodoItem::new(format!("第{idx}项任务"), 0));
        }
        let (_, list_out) = h.frame_out(vec![]);
        let first_r = h.find_text(&list_out, "第一项任务");
        h.click(Pos2::new(336.0, first_r.center().y));
        assert_eq!(h.state.todo_composer, TodoComposer::Menu { index: 0 });

        // 在列表区大幅向下滚动，使第 0 行滚到顶部输入栏所在 Y 区间
        let _ = h.frame(vec![
            egui::Event::PointerMoved(Pos2::new(180.0, 90.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -120.0),
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let _ = h.frame(vec![]);

        // 点击顶部常驻输入栏 -> 必须关闭滚出视口的行菜单并聚焦输入栏
        let (writing, _) = h.click(Pos2::new(120.0, 14.0));
        assert_eq!(h.state.todo_composer, TodoComposer::Closed);
        assert!(writing);
    }
}
