//! Tools cards: stock watch, safe clipboard, todos, shelf, lyrics, and calendar.

pub(super) use super::cards_calendar_account::CalendarConnectionUi;
use super::{
    card_divider, setting_control_row, setting_switch_row, settings_card,
    settings_card_with_action, SettingsBookUi, SettingsSyncFlags,
};
use crate::assist::safe_clipboard::SafeClipboardService;
use crate::assist::shelf_metadata::{self, ShelfFileInfo};
use crate::assist::stock_watch::{SecurityId, DEFAULT_INDICES};
use crate::assist::{open_file_or_reveal, spawn_pick_folder, spawn_pick_single_file};
use crate::config::{DailyState, PawTab, Settings, TodoEdit, TodoItem};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, number_stepper, number_stepper_with_decimals, settings_primary_button, sfont,
    sfont_w, status_pill, themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{self, Id, Key, Stroke, StrokeKind, Vec2};

impl SettingsBookUi {
    pub(super) fn body_stock_watch(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let count = settings.stock_watch.watchlist.len();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            // Section 1: 胶囊常驻固定标的
            ui.add_enabled_ui(settings.stock_watch.enabled, |ui| {
                ui.label(
                    egui::RichText::new("常驻行情标的")
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("选择一只常驻展示的指数或自选股，可在「百宝袋显示」中控制开关。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );

                let mut pin_candidates: Vec<(SecurityId, String)> = Vec::new();
                for &(market, code, idx_name) in &DEFAULT_INDICES {
                    let id = SecurityId::new(market, code);
                    let label = self
                        .stock_snap
                        .quotes
                        .get(&id)
                        .map(|q| q.name.trim())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(idx_name)
                        .to_string();
                    pin_candidates.push((id, label));
                }
                for id in &settings.stock_watch.watchlist {
                    if pin_candidates.iter().any(|(existing, _)| existing == id) {
                        continue;
                    }
                    let label = self
                        .stock_snap
                        .quotes
                        .get(id)
                        .map(|q| q.name.trim())
                        .filter(|n| !n.is_empty())
                        .map(str::to_string)
                        .or_else(|| id.known_name_hint().map(str::to_string))
                        .unwrap_or_else(|| id.canonical());
                    pin_candidates.push((id.clone(), label));
                }

                let mut pin_action: Option<Option<SecurityId>> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    let none_selected = settings.stock_watch.pinned.is_none();
                    if themed_chip_button(ui, "不固定", none_selected, pal).clicked()
                        && (!none_selected || settings.capsule_show_stock)
                    {
                        pin_action = Some(None);
                    }
                    for (id, label) in &pin_candidates {
                        let selected = settings.stock_watch.pinned.as_ref() == Some(id);
                        if themed_chip_button(ui, label, selected, pal).clicked()
                            && (!selected || !settings.capsule_show_stock)
                        {
                            pin_action = Some(Some(id.clone()));
                        }
                    }
                });
                if let Some(target) = pin_action {
                    match target {
                        Some(id) => {
                            settings.stock_watch.set_pinned(Some(id));
                            settings.capsule_show_stock = true;
                        }
                        None => {
                            settings.stock_watch.set_pinned(None);
                            settings.capsule_show_stock = false;
                        }
                    }
                    flags.stock_watch_changed = true;
                    flags.settings_changed = true;
                }
            });

            // Section 2: 数据源与实时状态
            card_divider(ui, pal);
            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .corner_radius(9.0)
                .stroke(Stroke::new(0.8_f32, pal.row_divider))
                .inner_margin(egui::Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            egui::RichText::new("数据源与实时状态")
                                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                .color(pal.text),
                        );
                        let (sess_fg, sess_bg) = if self.stock_snap.session.is_trading() {
                            (pal.sage, pal.sage_soft)
                        } else {
                            (pal.muted, pal.control_bg)
                        };
                        status_pill(ui, self.stock_snap.session.label(), sess_fg, sess_bg);
                        status_pill(
                            ui,
                            &format!("{count} 只自选"),
                            pal.caramel,
                            pal.caramel_soft,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let can_refresh =
                                settings.stock_watch.enabled && !self.stock_snap.refreshing;
                            let btn_lbl = if self.stock_snap.refreshing {
                                "刷新中…"
                            } else {
                                "立即刷新"
                            };
                            if ui
                                .add_enabled_ui(can_refresh, |ui| {
                                    themed_chip_button(ui, btn_lbl, false, pal)
                                })
                                .inner
                                .clicked()
                            {
                                flags.extra_commands.push(StageCommand::RefreshStockWatch);
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new("腾讯行情（主） · 新浪行情（备） · 仅 HTTPS 直连")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    if let Some(err) = self
                        .stock_snap
                        .last_error
                        .as_deref()
                        .filter(|e| !e.trim().is_empty())
                    {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("最近异常：{err}"))
                                    .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                    .color(pal.coral),
                            )
                            .wrap(),
                        );
                    }
                });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_stock_watch(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let count = settings.stock_watch.watchlist.len();
        let badge = if settings.stock_watch.enabled {
            format!("{} · {count} 只自选", self.stock_snap.session.label())
        } else {
            "未开启".to_string()
        };
        let (badge_fg, badge_bg) = if settings.stock_watch.enabled {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.control_bg)
        };
        settings_card(ui, pal, "今日行情", Some((&badge, badge_fg, badge_bg)), |ui| {
            // Section 1: 总开关
            let mut enabled = settings.stock_watch.enabled;
            if setting_switch_row(
                ui,
                "stock_watch_enabled_sw",
                "启用今日行情",
                "开启后在百宝袋中展示沪深三大指数、自选列表与 60 日 K 线；关闭后停止后台行情请求，保留已有自选名单",
                &mut enabled,
                pal,
            ) {
                settings.stock_watch.enabled = enabled;
                flags
                    .extra_commands
                    .push(StageCommand::SetStockWatchEnabled(enabled));
                flags.stock_watch_changed = true;
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            self.body_stock_watch(ui, pal, settings, flags);
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_safe_clipboard(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        clip_svc: &SafeClipboardService,
        flags: &mut SettingsSyncFlags,
    ) {
        let count = clip_svc.lock().items.len();
        let badge = format!("{count} 条记录");
        settings_card(ui, pal, "复制记录", Some((&badge, pal.sage, pal.sage_soft)), |ui| {
            if setting_switch_row(
                ui, "safe_clip_sw", "记录复制的文字与图片", "跳过密码管理器复制的敏感内容",
                &mut settings.safe_clipboard_enabled, pal,
            ) {
                flags.settings_changed = true;
                flags.clipboard_changed = true;
            }
            if count > 0 {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.confirm_danger_chip(
                            ui, "clip-clear-recent", "清空非常用记录", "确认清空？", pal,
                        ) {
                            clip_svc.lock().clear_recent();
                        }
                    });
                });
            }
        });
    }

    pub(super) fn body_todos(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let today_date = now.date_naive();
        let today_str = now.format("%Y-%m-%d").to_string();
        let today_total = daily
            .todos
            .iter()
            .filter(|t| t.scheduled_on(today_date))
            .count();
        let today_done = daily
            .todos
            .iter()
            .filter(|t| t.scheduled_on(today_date) && t.is_done(&today_str))
            .count();
        let other_cnt = daily.todos.len().saturating_sub(today_total);
        let badge = if other_cnt > 0 {
            format!("今日 {today_done}/{today_total} · 其他日期 {other_cnt}")
        } else {
            format!("已完成 {today_done}/{today_total}")
        };
        let mut open_in_bag = false;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                status_pill(ui, &badge, pal.caramel, pal.caramel_soft);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if themed_chip_button(ui, "在百宝袋中打开 ›", false, pal).clicked() {
                        open_in_bag = true;
                    }
                });
            });
            self.render_todos_inner(ui, pal, now, &today_str, daily);
        });
        if open_in_bag {
            flags
                .extra_commands
                .push(StageCommand::OpenPawPanel(Some(PawTab::Todo)));
        }
    }

    fn render_todos_inner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        today_str: &str,
        daily: &mut DailyState,
    ) {
        let today_date = now.date_naive();
        let now_minutes = (now.hour() * 60 + now.minute()) as u16;
        let sched_id = Id::new("peeko_settings_todo_schedule_state");
        let mut sched = ui
            .ctx()
            .data(|d| d.get_temp::<SettingsTodoScheduleState>(sched_id))
            .unwrap_or_default();
        reconcile_settings_todo_edit(&mut self.todo_editing_idx, &mut sched, &daily.todos);

        let ime_busy = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let mut submit_new_todo = false;
        let mut title_input_id = None;
        let mut new_time_id = None;
        let mut time_enter_on_empty_title = false;

        egui::Frame::NONE
            .fill(pal.subtle_bg)
            .corner_radius(10.0)
            .stroke(Stroke::new(0.8_f32, pal.row_divider))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 82.0).max(140.0);
                    let resp = ui.add_sized(
                        [input_w, 27.0],
                        egui::TextEdit::singleline(&mut self.new_todo_text)
                            .hint_text("输入待办，按回车添加"),
                    );
                    title_input_id = Some(resp.id);
                    let enter_pressed = !ime_busy
                        && (resp.lost_focus() || resp.has_focus())
                        && ui.input(|i| i.key_pressed(Key::Enter));
                    if settings_primary_button(ui, "+ 添加", None, pal).clicked() || enter_pressed {
                        submit_new_todo = true;
                    }
                });

                let (tid, time_enter) = render_todo_time_controls(
                    ui,
                    &mut sched.new_remind_time,
                    &mut sched.new_nag,
                    now_minutes,
                    ime_busy,
                    pal,
                );
                new_time_id = Some(tid);
                if time_enter {
                    let invalid = is_invalid_settings_hhmm(&sched.new_remind_time);
                    if !self.new_todo_text.trim().is_empty() || invalid {
                        submit_new_todo = true;
                    } else {
                        time_enter_on_empty_title = true;
                    }
                }

                render_todo_repeat_chips(ui, &mut self.new_todo_mask, 5.0, true, pal);
            });

        if time_enter_on_empty_title {
            if let Some(id) = title_input_id {
                ui.ctx().memory_mut(|m| m.request_focus(id));
            }
        } else if submit_new_todo {
            let trimmed = self.new_todo_text.trim();
            if is_invalid_settings_hhmm(&sched.new_remind_time) {
                if let Some(id) = new_time_id {
                    ui.ctx().memory_mut(|m| m.request_focus(id));
                }
            } else if !trimmed.is_empty() {
                let rt = normalize_settings_hhmm(&sched.new_remind_time);
                let nag = rt.is_some() && sched.new_nag;
                daily.add_todo_item(
                    TodoItem::new_scheduled(trimmed.to_owned(), self.new_todo_mask, rt, nag)
                        .with_today_past_guard(today_str, now_minutes),
                );
                self.new_todo_text.clear();
                sched.new_remind_time.clear();
                sched.new_nag = false;
            }
        }

        if !daily.todos.is_empty() {
            card_divider(ui, pal);
            let mut remove_idx = None;
            let mut pending_update: Option<TodoEdit> = None;
            let mut edits = Vec::new();
            let mut clear_done = false;
            for (idx, item) in daily.todos.iter().enumerate() {
                let scheduled_today = item.scheduled_on(today_date);
                let done = scheduled_today && item.is_done(today_str);
                let is_editing = self.todo_editing_idx == Some(idx);
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(9.0)
                    .stroke(Stroke::new(
                        if is_editing { 1.15 } else { 0.8_f32 },
                        if is_editing {
                            pal.caramel
                        } else {
                            pal.row_divider
                        },
                    ))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        if is_editing {
                            let mut save_requested = false;
                            let mut cancel_requested = false;
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 122.0).max(110.0);
                                let resp = ui.add_sized(
                                    [w, 25.0],
                                    egui::TextEdit::singleline(&mut self.todo_edit_text),
                                );
                                let enter = !ime_busy
                                    && (resp.lost_focus() || resp.has_focus())
                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                if settings_primary_button(ui, "保存", None, pal).clicked() || enter
                                {
                                    save_requested = true;
                                }
                                if themed_chip_button(ui, "取消", false, pal).clicked() {
                                    cancel_requested = true;
                                }
                            });
                            ui.add_space(5.0);
                            let (edit_time_id, time_enter) = render_todo_time_controls(
                                ui,
                                &mut sched.edit_remind_time,
                                &mut sched.edit_nag,
                                now_minutes,
                                ime_busy,
                                pal,
                            );
                            if time_enter {
                                save_requested = true;
                            }
                            ui.add_space(4.0);
                            render_todo_repeat_chips(ui, &mut self.todo_edit_mask, 4.0, true, pal);

                            if cancel_requested {
                                self.todo_editing_idx = None;
                                sched.edit_idx = None;
                                sched.edit_todo_id = None;
                            } else if save_requested {
                                if is_invalid_settings_hhmm(&sched.edit_remind_time) {
                                    ui.ctx().memory_mut(|m| m.request_focus(edit_time_id));
                                } else if !self.todo_edit_text.trim().is_empty()
                                    && daily
                                        .todos
                                        .get(idx)
                                        .is_some_and(|t| Some(&t.id) == sched.edit_todo_id.as_ref())
                                {
                                    let rt = normalize_settings_hhmm(&sched.edit_remind_time);
                                    let nag = rt.is_some() && sched.edit_nag;
                                    pending_update = Some(TodoEdit::Update {
                                        index: idx,
                                        text: self.todo_edit_text.trim().to_owned(),
                                        repeat_mask: self.todo_edit_mask,
                                        remind_time: rt,
                                        nag_until_done: nag,
                                    });
                                    self.todo_editing_idx = None;
                                    sched.edit_idx = None;
                                    sched.edit_todo_id = None;
                                }
                            }
                        } else {
                            ui.horizontal(|ui| {
                                let mut flag = done;
                                ui.add_enabled_ui(scheduled_today, |ui| {
                                    if animated_switch(
                                        ui,
                                        ("todo_done_sw", idx, &item.text),
                                        &mut flag,
                                        pal.sage,
                                        pal,
                                    ) {
                                        edits.push(TodoEdit::Toggle(idx));
                                    }
                                });
                                let mut txt = egui::RichText::new(&item.text)
                                    .font(sfont(TypeRole::Body))
                                    .color(if done || !scheduled_today {
                                        pal.muted
                                    } else {
                                        pal.text
                                    });
                                if done {
                                    txt = txt.strikethrough();
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if themed_chip_button(ui, "删除", false, pal).clicked() {
                                            remove_idx = Some(idx);
                                        }
                                        if themed_chip_button(ui, "编辑", false, pal).clicked() {
                                            self.todo_editing_idx = Some(idx);
                                            self.todo_edit_text = item.text.clone();
                                            self.todo_edit_mask = item.repeat_mask;
                                            sched.edit_idx = Some(idx);
                                            sched.edit_todo_id = Some(item.id.clone());
                                            sched.edit_remind_time =
                                                item.normalized_remind_time().unwrap_or_default();
                                            sched.edit_nag = item.nag_until_done;
                                        }
                                        let (text, background) = if !scheduled_today {
                                            (pal.muted, pal.control_bg)
                                        } else if item.is_repeating() {
                                            (pal.sage, pal.sage_soft)
                                        } else {
                                            (pal.muted, pal.control_bg)
                                        };
                                        let sched_pill = if scheduled_today {
                                            item.schedule_label()
                                        } else {
                                            format!("{} · 非今日", item.schedule_label())
                                        };
                                        status_pill(ui, &sched_pill, text, background);
                                        if let Some(rt) = item.normalized_remind_time() {
                                            let lbl = if item.nag_until_done {
                                                format!("{rt} · 每15分催")
                                            } else {
                                                rt
                                            };
                                            let (t_fg, t_bg) = if done || !scheduled_today {
                                                (pal.muted, pal.control_bg)
                                            } else if item.nag_until_done {
                                                (pal.coral, pal.coral_soft)
                                            } else {
                                                (pal.caramel, pal.caramel_soft)
                                            };
                                            status_pill(ui, &lbl, t_fg, t_bg);
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(egui::Label::new(txt).truncate());
                                            },
                                        );
                                    },
                                );
                            });
                        }
                    });
                ui.add_space(3.0);
            }
            let has_done_single = daily.todos.iter().any(|t| !t.is_repeating() && t.done_once);
            if has_done_single {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if themed_chip_button(ui, "清除已完成单次项", false, pal).clicked() {
                            clear_done = true;
                        }
                    });
                });
            }
            if let Some(upd) = pending_update {
                let skip_for_same_row_delete =
                    matches!((&upd, remove_idx), (TodoEdit::Update { index, .. }, Some(rm)) if *index == rm);
                if !skip_for_same_row_delete {
                    edits.push(upd);
                }
            }
            if let Some(i) = remove_idx {
                edits.push(TodoEdit::Remove(i));
            }
            if !edits.is_empty() {
                daily.edit_todos_at(today_str, Some(now_minutes), edits);
            }
            if clear_done {
                daily
                    .todos
                    .retain(|t| t.is_repeating() || !t.is_done(today_str));
                daily.save();
            }
            reconcile_settings_todo_edit(&mut self.todo_editing_idx, &mut sched, &daily.todos);
        } else {
            reconcile_settings_todo_edit(&mut self.todo_editing_idx, &mut sched, &daily.todos);
        }

        ui.ctx().data_mut(|d| d.insert_temp(sched_id, sched));
    }

    #[allow(dead_code)]
    pub(super) fn card_todos(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let today_date = now.date_naive();
        let today_str = now.format("%Y-%m-%d").to_string();
        let today_total = daily
            .todos
            .iter()
            .filter(|t| t.scheduled_on(today_date))
            .count();
        let today_done = daily
            .todos
            .iter()
            .filter(|t| t.scheduled_on(today_date) && t.is_done(&today_str))
            .count();
        let badge = format!("已完成 {today_done}/{today_total}");

        let mut open_in_bag = false;
        settings_card_with_action(
            ui,
            pal,
            "待办清单",
            Some((&badge, pal.caramel, pal.caramel_soft)),
            Some(("在百宝袋中打开 ›", &mut open_in_bag)),
            |ui| {
                self.render_todos_inner(ui, pal, now, &today_str, daily);
            },
        );
        if open_in_bag {
            flags
                .extra_commands
                .push(StageCommand::OpenPawPanel(Some(PawTab::Todo)));
        }
    }

    pub(super) fn body_yarn_shelf(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let cnt = daily.shelf_files.len();
        let badge = format!("{cnt} 个文件");
        let mut open_in_bag = false;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                status_pill(ui, &badge, pal.sage, pal.sage_soft);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if themed_chip_button(ui, "在百宝袋中打开 ›", false, pal).clicked() {
                        open_in_bag = true;
                    }
                });
            });
            self.render_yarn_shelf_inner(ui, pal, daily, flags);
        });
        if open_in_bag {
            flags
                .extra_commands
                .push(StageCommand::OpenPawPanel(Some(PawTab::Shelf)));
        }
    }

    fn render_yarn_shelf_inner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.horizontal_wrapped(|ui| {
            if settings_primary_button(ui, "添加文件", Some(pal.sage), pal).clicked() {
                flags.extra_commands.push(StageCommand::PickShelfFiles);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new("也可以把文件拖到桌宠或置物架上")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );
            if !daily.shelf_files.is_empty()
                && self.confirm_danger_chip(ui, "shelf-clear-all", "清空置物架", "确认清空？", pal)
            {
                daily.shelf_files.clear();
                daily.save();
            }
        });

        let file_info = shelf_metadata::snapshot(ui.ctx(), &daily.shelf_files);
        if !daily.shelf_files.is_empty() {
            card_divider(ui, pal);
            let mut rm = None;
            for (i, p) in daily.shelf_files.iter().enumerate() {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.display().to_string());
                let parent = p
                    .parent()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                let info = file_info.get(p);
                let unavailable = info == Some(&ShelfFileInfo::Unavailable);

                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(9.0)
                    .stroke(Stroke::new(0.8_f32, pal.row_divider))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if themed_chip_button(ui, "移出", false, pal).clicked() {
                                rm = Some(i);
                            }
                            if themed_chip_button(ui, "查看位置", false, pal).clicked() {
                                open_file_or_reveal(p, true);
                            }
                            if themed_chip_button(ui, "打开", false, pal).clicked() {
                                open_file_or_reveal(p, false);
                            }
                            ui.vertical(|ui| {
                                ui.set_max_width(ui.available_width().max(0.0));
                                ui.spacing_mut().item_spacing.y = 1.5;
                                let fg = if unavailable { pal.coral } else { pal.text };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&name)
                                            .font(sfont(TypeRole::Headline))
                                            .color(fg),
                                    )
                                    .truncate(),
                                );
                                if unavailable {
                                    ui.label(egui::RichText::new("原文件已移动").color(pal.coral));
                                } else if info.is_none() {
                                    ui.label(egui::RichText::new("读取中").color(pal.muted));
                                }
                                if !parent.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&parent)
                                                .font(sfont(TypeRole::Code))
                                                .color(pal.muted),
                                        )
                                        .truncate(),
                                    );
                                }
                            });
                        });
                    });
                ui.add_space(3.0);
            }
            if let Some(i) = rm {
                daily.shelf_files.remove(i);
                daily.save();
            }
        }
    }

    #[allow(dead_code)]
    pub(super) fn card_yarn_shelf(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let cnt = daily.shelf_files.len();
        let badge = format!("{cnt} 个文件");
        let mut open_in_bag = false;
        settings_card_with_action(
            ui,
            pal,
            "置物架",
            Some((&badge, pal.sage, pal.sage_soft)),
            Some(("在百宝袋中打开 ›", &mut open_in_bag)),
            |ui| {
                self.render_yarn_shelf_inner(ui, pal, daily, flags);
            },
        );
        if open_in_bag {
            flags
                .extra_commands
                .push(StageCommand::OpenPawPanel(Some(PawTab::Shelf)));
        }
    }

    pub(super) fn body_lyrics(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add_enabled_ui(settings.lyrics_enabled, |ui| {
                if setting_switch_row(
                    ui, "lyrics_net_sw", "自动在网上找歌词", "这台电脑上找不到歌词时，再上网查找",
                    &mut settings.lyrics_network_enabled, pal,
                ) {
                    flags.lyrics_changed = true;
                    flags.settings_changed = true;
                }

                if setting_switch_row(
                    ui, "lyrics_trans_sw", "显示歌词翻译", "",
                    &mut settings.lyrics_show_translation, pal,
                ) {
                    flags.lyrics_changed = true;
                    flags.settings_changed = true;
                }

                setting_control_row(ui, "歌词快慢", "歌词慢了就调大，歌词快了就调小", pal, |ui| {
                    let offset_range = Settings::LYRICS_OFFSET_MS_RANGE;
                    let mut seconds = f64::from(settings.lyrics_offset_ms) / 1000.0;
                    if number_stepper_with_decimals(
                        ui,
                        "lyrics_offset_stepper",
                        &mut seconds,
                        f64::from(*offset_range.start()) / 1000.0
                            ..=f64::from(*offset_range.end()) / 1000.0,
                        f64::from(Settings::LYRICS_OFFSET_STEP_MS) / 1000.0,
                        " 秒",
                        78.0,
                        2,
                        pal,
                    ) {
                        settings.lyrics_offset_ms = (seconds * 1000.0).round() as i32;
                        flags.lyrics_changed = true;
                        flags.settings_changed = true;
                    }
                });

                setting_control_row(
                    ui, "我的歌词文件夹", "可选，选择或粘贴存放 .lrc 歌词的文件夹", pal,
                    |ui| {
                        if render_path_picker_controls(
                            ui,
                            &mut settings.lyrics_local_dir,
                            &mut self.folder_picker_rx,
                            "选择文件夹",
                            "歌词文件夹的位置",
                            pal,
                            |ctx, vp| {
                                spawn_pick_folder("选择存放本地歌词的文件夹", move || {
                                    ctx.request_repaint_of(vp);
                                })
                            },
                        ) {
                            flags.lyrics_changed = true;
                            flags.settings_changed = true;
                        }
                    },
                );
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_lyrics(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "歌词显示", None, |ui| {
            if setting_switch_row(
                ui, "lyrics_enabled_sw", "显示歌词", "", &mut settings.lyrics_enabled, pal,
            ) {
                flags.lyrics_changed = true;
                flags.settings_changed = true;
            }
            self.body_lyrics(ui, pal, settings, flags);
        });
    }

    pub(super) fn body_calendar(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if settings.calendar_enabled {
                if let Some(summary) = &self.calendar_sync_summary {
                    ui.add(egui::Label::new(egui::RichText::new(summary).color(pal.muted)).wrap());
                }
            }

            ui.add_enabled_ui(settings.calendar_enabled, |ui| {
                if setting_switch_row(
                    ui,
                    "calendar_net_sw",
                    "使用网上的日历",
                    "打开后可同步日历订阅链接或飞书 / 钉钉 / iCloud 日历",
                    &mut settings.calendar_network_enabled,
                    pal,
                ) {
                    flags.calendar_changed = true;
                    flags.settings_changed = true;
                }

                setting_control_row(
                    ui,
                    "导入日历文件",
                    "可选，选择从日历导出的 .ics 文件",
                    pal,
                    |ui| {
                        if render_path_picker_controls(
                            ui,
                            &mut settings.calendar_local_ics_path,
                            &mut self.ics_picker_rx,
                            "选择 .ics",
                            "日历文件的位置",
                            pal,
                            |ctx, vp| {
                                spawn_pick_single_file(
                                    "选择日历文件 (.ics)",
                                    "iCalendar 日历文件",
                                    "*.ics",
                                    move || ctx.request_repaint_of(vp),
                                )
                            },
                        ) {
                            flags.calendar_changed = true;
                            flags.settings_changed = true;
                        }
                    },
                );

                if settings.calendar_network_enabled {
                    setting_control_row(
                        ui,
                        "日历订阅链接",
                        "支持只读 HTTPS / webcal 订阅",
                        pal,
                        |ui| {
                            let w = ui.available_width().clamp(110.0, 320.0);
                            let resp = ui.add_sized(
                                [w, 28.0],
                                egui::TextEdit::singleline(&mut settings.calendar_ics_url)
                                    .hint_text("粘贴只读日历链接"),
                            );
                            if resp.changed() {
                                flags.settings_changed = true;
                                self.calendar_url_dirty_since = Some(std::time::Instant::now());
                            }
                            if !ui.ctx().viewport(|v| v.ime_composing || v.ime_owns_keys)
                                && resp.lost_focus()
                                && self.calendar_url_dirty_since.take().is_some()
                            {
                                flags.calendar_changed = true;
                            }
                        },
                    );
                }

                if settings.calendar_enabled && settings.calendar_network_enabled {
                    self.render_calendar_account(ui, pal, flags);
                } else {
                    self.calendar_connection = None;
                }

                card_divider(ui, pal);
                setting_control_row(ui, "会前提前提醒", "设为 0 分钟，到点再提醒", pal, |ui| {
                    if number_stepper(
                        ui,
                        "cal_remind_stepper",
                        &mut settings.calendar_remind_mins,
                        0..=60,
                        5.0,
                        " 分钟",
                        68.0,
                        pal,
                    ) {
                        flags.calendar_changed = true;
                        flags.settings_changed = true;
                    }
                });
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_calendar(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "日历和会前提醒", None, |ui| {
            if setting_switch_row(
                ui,
                "calendar_enabled_sw",
                "提醒日历里的会议和日程",
                "使用电脑上的日历和你添加的日历",
                &mut settings.calendar_enabled,
                pal,
            ) {
                flags.calendar_changed = true;
                flags.settings_changed = true;
            }
            self.body_calendar(ui, pal, settings, flags);
        });
    }
}

#[derive(Clone, Default)]
struct SettingsTodoScheduleState {
    new_remind_time: String,
    new_nag: bool,
    edit_idx: Option<usize>,
    edit_todo_id: Option<String>,
    edit_remind_time: String,
    edit_nag: bool,
}

fn reconcile_settings_todo_edit(
    editing_idx: &mut Option<usize>,
    sched: &mut SettingsTodoScheduleState,
    todos: &[TodoItem],
) {
    let Some(idx) = *editing_idx else {
        sched.edit_idx = None;
        sched.edit_todo_id = None;
        return;
    };

    if sched.edit_idx == Some(idx) {
        if let Some(ref target_id) = sched.edit_todo_id {
            if todos.get(idx).is_some_and(|t| &t.id == target_id) {
                return;
            }
            if let Some(relocated) = todos.iter().position(|t| &t.id == target_id) {
                *editing_idx = Some(relocated);
                sched.edit_idx = Some(relocated);
                return;
            }
            *editing_idx = None;
            sched.edit_idx = None;
            sched.edit_todo_id = None;
            return;
        }
    }

    if let Some(item) = todos.get(idx) {
        sched.edit_idx = Some(idx);
        sched.edit_todo_id = Some(item.id.clone());
        sched.edit_remind_time = item.normalized_remind_time().unwrap_or_default();
        sched.edit_nag = item.nag_until_done;
    } else {
        *editing_idx = None;
        sched.edit_idx = None;
        sched.edit_todo_id = None;
    }
}

fn normalize_settings_hhmm(raw: &str) -> Option<String> {
    Settings::parse_hhmm(raw).map(|m| format!("{:02}:{:02}", m / 60, m % 60))
}

fn is_invalid_settings_hhmm(raw: &str) -> bool {
    !raw.trim().is_empty() && normalize_settings_hhmm(raw).is_none()
}

fn format_settings_plus_minutes(now_minutes: u16, add: u16) -> String {
    let total = (now_minutes as u32 + add as u32) % (24 * 60);
    format!("{:02}:{:02}", total / 60, total % 60)
}

fn render_todo_time_controls(
    ui: &mut egui::Ui,
    remind_time: &mut String,
    nag: &mut bool,
    now_minutes: u16,
    ime_busy: bool,
    pal: &SettingsPalette,
) -> (Id, bool) {
    let mut time_id = Id::NULL;
    let mut time_enter = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        ui.label(
            egui::RichText::new("定时提醒")
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        let time_resp = ui.add_sized(
            [62.0, 23.0],
            egui::TextEdit::singleline(remind_time)
                .font(sfont(TypeRole::Code))
                .hint_text("HH:MM"),
        );
        time_id = time_resp.id;
        if is_invalid_settings_hhmm(remind_time) {
            ui.painter().rect_stroke(
                time_resp.rect,
                5.0,
                Stroke::new(1.2_f32, pal.coral),
                StrokeKind::Inside,
            );
        }
        time_enter = !ime_busy
            && (time_resp.lost_focus() || time_resp.has_focus())
            && ui.input(|i| i.key_pressed(Key::Enter));

        let normalized = normalize_settings_hhmm(remind_time);
        for preset in ["09:00", "12:00", "16:30", "18:00"] {
            if themed_chip_button(ui, preset, normalized.as_deref() == Some(preset), pal).clicked()
            {
                *remind_time = preset.to_owned();
            }
        }
        if themed_chip_button(ui, "每15分催办", *nag, pal)
            .on_hover_text("未完成时每 15 分钟再提醒一次；关闭则到点仅提醒一次")
            .clicked()
        {
            *nag = !*nag;
            if *nag && normalize_settings_hhmm(remind_time).is_none() {
                *remind_time = format_settings_plus_minutes(now_minutes, 30);
            }
        }
        if (!remind_time.trim().is_empty() || *nag)
            && themed_chip_button(ui, "清除", false, pal).clicked()
        {
            remind_time.clear();
            *nag = false;
        }
    });
    (time_id, time_enter)
}

fn render_todo_repeat_chips(
    ui: &mut egui::Ui,
    mask: &mut u8,
    spacing_x: f32,
    show_label: bool,
    pal: &SettingsPalette,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = spacing_x;
        if show_label {
            ui.label(
                egui::RichText::new("重复周期")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
        }
        for (lbl, preset) in [("单次", 0u8), ("每天", 0b0111_1111u8), ("工作日", 0b0001_1111u8)] {
            if themed_chip_button(ui, lbl, *mask == preset, pal).clicked() {
                *mask = preset;
            }
        }
        if show_label {
            ui.add_space(4.0);
        }
        for (bit, d) in ["一", "二", "三", "四", "五", "六", "日"].iter().enumerate() {
            let on = (*mask & (1 << bit)) != 0;
            if themed_chip_button(ui, d, on, pal).clicked() {
                *mask ^= 1 << bit;
            }
        }
    });
}

fn render_path_picker_controls(
    ui: &mut egui::Ui,
    path: &mut String,
    picker_rx: &mut Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    pick_label: &str,
    hint: &str,
    pal: &SettingsPalette,
    spawn_picker: impl FnOnce(
        egui::Context,
        egui::ViewportId,
    ) -> Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
) -> bool {
    let mut changed = false;
    if !path.trim().is_empty() && themed_chip_button(ui, "清空", false, pal).clicked() {
        path.clear();
        changed = true;
    }
    let picking = picker_rx.is_some();
    let label = if picking { "选择中…" } else { pick_label };
    if ui
        .add_enabled_ui(!picking, |ui| themed_chip_button(ui, label, false, pal))
        .inner
        .clicked()
    {
        let ctx = ui.ctx().clone();
        let vp = ctx.viewport_id();
        *picker_rx = spawn_picker(ctx, vp);
    }
    let w = ui.available_width().clamp(110.0, 220.0);
    if ui
        .add_sized([w, 28.0], egui::TextEdit::singleline(path).hint_text(hint))
        .changed()
    {
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use eframe::egui::{Pos2, Rect};

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
            }
            egui::Shape::Vec(v) => {
                for item in v {
                    collect_texts(item, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn settings_todo_edit_relocates_by_id_on_preceding_delete_and_guards_invalid_hhmm() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let pal = SettingsPalette::resolve(crate::config::SettingsTheme::CreamLight, &ctx);
        let now = Local.with_ymd_and_hms(2026, 11, 27, 10, 0, 0).unwrap();
        let today = "2026-11-27";

        let mut book = SettingsBookUi::default();
        let mut daily = DailyState {
            today: today.into(),
            ..Default::default()
        };

        let mut repeating_done = TodoItem::new_scheduled("上班打卡".into(), 0b0001_1111, Some("09:00".into()), true);
        repeating_done.done_on = Some(today.into());
        let item_mid = TodoItem::new_scheduled("下午评审".into(), 0, Some("15:00".into()), true);
        let mid_id = item_mid.id.clone();
        // 周一重复项在周五（2026-11-27）应标为「非今日」
        let monday_only = TodoItem::new_scheduled("周一例会".into(), 0b0000_0001, Some("10:00".into()), false);
        daily.todos.push(repeating_done);
        daily.todos.push(item_mid);
        daily.todos.push(monday_only);

        let run_todos = |book: &mut SettingsBookUi,
                         daily: &mut DailyState,
                         events: Vec<egui::Event>| {
            let mut flags = SettingsSyncFlags::default();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(620.0, 480.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        book.body_todos(ui, &pal, now, daily, &mut flags);
                    });
                },
            );
            let mut texts = Vec::new();
            for cs in &out.shapes {
                collect_texts(&cs.shape, &mut texts);
            }
            texts
        };

        // 1. 仅有已完成重复项时，不应展示「清除已完成单次项」，不应再展示硬编码「快捷模板」，且应明确标识非今日项
        let initial_texts = run_todos(&mut book, &mut daily, vec![]);
        assert!(
            !initial_texts.iter().any(|(t, _)| t == "清除已完成单次项"),
            "仅重复待办完成时不应出现『清除已完成单次项』"
        );
        assert!(
            !initial_texts.iter().any(|(t, _)| t.contains("快捷模板")),
            "设置页待办不应再展示硬编码快捷模板"
        );
        assert!(
            initial_texts.iter().any(|(t, _)| t.contains("非今日")),
            "非今日重复待办应明确标注『非今日』: {initial_texts:?}"
        );

        // 2. 进入第 1 行（下午评审）编辑态，此时删除第 0 行（上班打卡），编辑态必须按 ID 自动重定位到索引 0
        book.todo_editing_idx = Some(1);
        book.todo_edit_text = "下午评审（更新）".into();
        book.todo_edit_mask = 0;
        let _ = run_todos(&mut book, &mut daily, vec![]);
        assert_eq!(book.todo_editing_idx, Some(1));

        // 模拟前序条目被删除
        daily.todos.remove(0);
        let after_del_texts = run_todos(&mut book, &mut daily, vec![]);
        assert_eq!(book.todo_editing_idx, Some(0), "前序行删除后应通过 edit_todo_id 重定位到索引 0");

        // 3. 输入非法时刻 "99:99" 点击保存：应拦截保存且保留原 15:00 定时
        let sched_id = Id::new("peeko_settings_todo_schedule_state");
        ctx.data_mut(|d| {
            let mut s = d.get_temp::<SettingsTodoScheduleState>(sched_id).unwrap_or_default();
            s.edit_remind_time = "99:99".into();
            d.insert_temp(sched_id, s);
        });
        let save_rect = after_del_texts
            .iter()
            .find(|(t, _)| t == "保存")
            .map(|(_, r)| *r)
            .expect("save button");
        for pressed in [true, false] {
            let _ = run_todos(
                &mut book,
                &mut daily,
                vec![
                    egui::Event::PointerMoved(save_rect.center()),
                    egui::Event::PointerButton {
                        pos: save_rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(book.todo_editing_idx, Some(0), "非法 HH:MM 时不得保存退出编辑");
        assert_eq!(daily.todos[0].id, mid_id);
        assert_eq!(daily.todos[0].remind_time.as_deref(), Some("15:00"));

        // 4. 修正为合法时刻 "16：15"（全角冒号）后点击保存 -> 成功更新到正确的目标条目
        ctx.data_mut(|d| {
            let mut s = d.get_temp::<SettingsTodoScheduleState>(sched_id).unwrap_or_default();
            s.edit_remind_time = "16：15".into();
            d.insert_temp(sched_id, s);
        });
        let texts2 = run_todos(&mut book, &mut daily, vec![]);
        let save_rect2 = texts2
            .iter()
            .find(|(t, _)| t == "保存")
            .map(|(_, r)| *r)
            .expect("save button");
        for pressed in [true, false] {
            let _ = run_todos(
                &mut book,
                &mut daily,
                vec![
                    egui::Event::PointerMoved(save_rect2.center()),
                    egui::Event::PointerButton {
                        pos: save_rect2.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(book.todo_editing_idx, None);
        assert_eq!(daily.todos[0].text, "下午评审（更新）");
        assert_eq!(daily.todos[0].remind_time.as_deref(), Some("16:15"));
        assert!(daily.todos[0].nag_until_done);

        // 5. 将单次项标记完成后，才显示「清除已完成单次项」
        daily.todos[0].done_once = true;
        let done_texts = run_todos(&mut book, &mut daily, vec![]);
        assert!(done_texts.iter().any(|(t, _)| t == "清除已完成单次项"));
    }
}
