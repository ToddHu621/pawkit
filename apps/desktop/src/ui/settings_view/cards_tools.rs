//! Tools and Paw bag cards: clipboard, todos, shelf, lyrics, calendar, and Paw bag controls.

use super::{
    card_divider, fixed_field_label, paint_paw_swatch_tile, setting_control_row,
    setting_switch_row, settings_card, settings_card_with_action, SettingsBookUi,
    SettingsSyncFlags,
};
use crate::assist::safe_clipboard::SafeClipboardService;
use crate::assist::shelf_metadata::{self, ShelfFileInfo};
use crate::assist::stock_watch::{SecurityId, StockStateSnapshot, DEFAULT_INDICES};
use crate::assist::{open_file_or_reveal, spawn_pick_folder, spawn_pick_single_file};
use crate::config::{
    CapsuleWidget, DailyState, PawAnchorMode, PawColor, PawMusicBarMode, PawPreset, PawTab,
    PawTopShape, PawVisibility, Settings, TodoEdit, TodoItem, TodoPreset,
};
use crate::ui::paw_panel::paint_tab_vector_icon;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, number_stepper, number_stepper_with_decimals, paint_crisp_galley,
    segmented_control, settings_dropdown, settings_primary_button, sfont, sfont_w, status_pill,
    themed_chip_button, validate_custom_paw_hex, SettingsPalette, TypeRole, Weight,
};
use chrono::{DateTime, Datelike, Local};
use eframe::egui::{
    self, Color32, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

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
        let today_str = now.format("%Y-%m-%d").to_string();
        let done_cnt = daily.todos.iter().filter(|t| t.is_done(&today_str)).count();
        let badge = format!("已完成 {done_cnt}/{}", daily.todos.len());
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
            self.render_todos_inner(ui, pal, &today_str, daily);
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
        today_str: &str,
        daily: &mut DailyState,
    ) {
        let sched_id = Id::new("peeko_settings_todo_schedule_state");
        let mut sched = ui
            .ctx()
            .data(|d| d.get_temp::<SettingsTodoScheduleState>(sched_id))
            .unwrap_or_default();
        reconcile_settings_todo_edit(&mut self.todo_editing_idx, &mut sched, &daily.todos);

        let ime_busy = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let mut submit_new_todo = false;
        let mut title_input_id = None;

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

        render_todo_repeat_chips(ui, &mut self.new_todo_mask, 5.0, true, pal);

        let mut new_time_id = None;
        let mut time_enter_on_empty_title = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            ui.label(
                egui::RichText::new("定时提醒")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
            let had_valid = normalize_settings_hhmm(&sched.new_remind_time).is_some();
            let time_resp = ui.add_sized(
                [64.0, 24.0],
                egui::TextEdit::singleline(&mut sched.new_remind_time)
                    .font(sfont(TypeRole::Code))
                    .hint_text("HH:MM"),
            );
            new_time_id = Some(time_resp.id);
            let new_time_invalid = is_invalid_settings_hhmm(&sched.new_remind_time);
            if new_time_invalid {
                ui.painter().rect_stroke(
                    time_resp.rect,
                    5.0,
                    Stroke::new(1.2_f32, pal.coral),
                    StrokeKind::Inside,
                );
            }
            if time_resp.changed()
                && !had_valid
                && normalize_settings_hhmm(&sched.new_remind_time).is_some()
            {
                sched.new_nag = true;
            }
            let time_enter = !ime_busy
                && (time_resp.lost_focus() || time_resp.has_focus())
                && ui.input(|i| i.key_pressed(Key::Enter));
            if time_enter {
                if !self.new_todo_text.trim().is_empty() || new_time_invalid {
                    submit_new_todo = true;
                } else {
                    time_enter_on_empty_title = true;
                }
            }
            if themed_chip_button(ui, "持续催办", sched.new_nag, pal)
                .on_hover_text("到点未完成时持续提醒直到勾选完成")
                .clicked()
            {
                sched.new_nag = !sched.new_nag;
                if sched.new_nag && normalize_settings_hhmm(&sched.new_remind_time).is_none() {
                    sched.new_remind_time = "09:00".to_owned();
                }
            }
            if (!sched.new_remind_time.trim().is_empty() || sched.new_nag)
                && themed_chip_button(ui, "清除", false, pal).clicked()
            {
                sched.new_remind_time.clear();
                sched.new_nag = false;
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("快捷模板")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
            if themed_chip_button(ui, "+ 上下班打卡", false, pal)
                .on_hover_text("工作日按上下班时间持续催办打卡")
                .clicked()
            {
                apply_settings_todo_preset(ui.ctx(), daily, TodoPreset::WorkClockInOut);
            }
            if themed_chip_button(ui, "+ 周五交周报", false, pal)
                .on_hover_text("每周五 16:30 持续催办提交周报")
                .clicked()
            {
                apply_settings_todo_preset(ui.ctx(), daily, TodoPreset::FridayWeeklyReport);
            }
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
                daily.add_todo_item(TodoItem::new_scheduled(
                    trimmed.to_owned(),
                    self.new_todo_mask,
                    rt,
                    nag,
                ));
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
                let done = item.is_done(today_str);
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
                            ui.add_space(4.0);
                            render_todo_repeat_chips(ui, &mut self.todo_edit_mask, 4.0, false, pal);
                            ui.add_space(4.0);
                            let mut edit_time_id = None;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                ui.label(
                                    egui::RichText::new("提醒时刻")
                                        .font(sfont(TypeRole::Footnote))
                                        .color(pal.muted),
                                );
                                let had_valid =
                                    normalize_settings_hhmm(&sched.edit_remind_time).is_some();
                                let tr = ui.add_sized(
                                    [64.0, 23.0],
                                    egui::TextEdit::singleline(&mut sched.edit_remind_time)
                                        .font(sfont(TypeRole::Code))
                                        .hint_text("HH:MM"),
                                );
                                edit_time_id = Some(tr.id);
                                let edit_time_invalid =
                                    is_invalid_settings_hhmm(&sched.edit_remind_time);
                                if edit_time_invalid {
                                    ui.painter().rect_stroke(
                                        tr.rect,
                                        5.0,
                                        Stroke::new(1.2_f32, pal.coral),
                                        StrokeKind::Inside,
                                    );
                                }
                                if tr.changed()
                                    && !had_valid
                                    && normalize_settings_hhmm(&sched.edit_remind_time).is_some()
                                {
                                    sched.edit_nag = true;
                                }
                                let time_enter = !ime_busy
                                    && (tr.lost_focus() || tr.has_focus())
                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                if time_enter {
                                    save_requested = true;
                                }
                                if themed_chip_button(ui, "持续催办", sched.edit_nag, pal)
                                    .on_hover_text("到点未完成持续催办")
                                    .clicked()
                                {
                                    sched.edit_nag = !sched.edit_nag;
                                    if sched.edit_nag
                                        && normalize_settings_hhmm(&sched.edit_remind_time)
                                            .is_none()
                                    {
                                        sched.edit_remind_time = "09:00".to_owned();
                                    }
                                }
                                if (!sched.edit_remind_time.trim().is_empty() || sched.edit_nag)
                                    && themed_chip_button(ui, "清除时间", false, pal).clicked()
                                {
                                    sched.edit_remind_time.clear();
                                    sched.edit_nag = false;
                                }
                            });

                            if cancel_requested {
                                self.todo_editing_idx = None;
                                sched.edit_idx = None;
                                sched.edit_todo_id = None;
                            } else if save_requested {
                                if is_invalid_settings_hhmm(&sched.edit_remind_time) {
                                    if let Some(id) = edit_time_id {
                                        ui.ctx().memory_mut(|m| m.request_focus(id));
                                    }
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
                                if animated_switch(
                                    ui,
                                    ("todo_done_sw", idx, &item.text),
                                    &mut flag,
                                    pal.sage,
                                    pal,
                                ) {
                                    edits.push(TodoEdit::Toggle(idx));
                                }
                                let mut txt = egui::RichText::new(&item.text)
                                    .font(sfont(TypeRole::Body))
                                    .color(if done { pal.muted } else { pal.text });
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
                                        let (text, background) = if item.is_repeating() {
                                            (pal.sage, pal.sage_soft)
                                        } else {
                                            (pal.muted, pal.control_bg)
                                        };
                                        status_pill(ui, &item.schedule_label(), text, background);
                                        if let Some(rt) = item.normalized_remind_time() {
                                            let lbl = if item.nag_until_done {
                                                format!("{rt} · 催办")
                                            } else {
                                                rt
                                            };
                                            let (t_fg, t_bg) = if done {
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
                daily.edit_todos(today_str, edits);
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
        let today_str = now.format("%Y-%m-%d").to_string();
        let done_cnt = daily.todos.iter().filter(|t| t.is_done(&today_str)).count();
        let badge = format!("已完成 {done_cnt}/{}", daily.todos.len());

        let mut open_in_bag = false;
        settings_card_with_action(
            ui,
            pal,
            "待办清单",
            Some((&badge, pal.caramel, pal.caramel_soft)),
            Some(("在百宝袋中打开 ›", &mut open_in_bag)),
            |ui| {
                self.render_todos_inner(ui, pal, &today_str, daily);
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

    pub(super) fn body_paw_position(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if settings.paw_anchor_mode.is_docked() && self.saved_monitor_available == Some(false) {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "原来的显示器暂未连接，百宝袋暂时显示在主屏。重新连接后会尝试恢复。",
                        )
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if settings.paw_anchor_mode != PawAnchorMode::BesideCat
                    && themed_chip_button(ui, "回到桌宠身边", false, pal).clicked()
                {
                    flags.extra_commands.push(StageCommand::ReturnPawToCat);
                }
                if settings.paw_anchor_mode != PawAnchorMode::TopFixed
                    && themed_chip_button(ui, "固定顶部", false, pal).clicked()
                {
                    flags.extra_commands.push(StageCommand::SnapPawToTop);
                }
                if settings.paw_anchor_mode != PawAnchorMode::Taskbar
                    && themed_chip_button(ui, "嵌入任务栏", false, pal).clicked()
                {
                    flags.extra_commands.push(StageCommand::SnapPawToTaskbar);
                }
                if settings.paw_anchor_mode.is_docked()
                    && themed_chip_button(ui, "恢复居中", false, pal).clicked()
                {
                    settings.paw_top_x = 0.5;
                    flags.settings_changed = true;
                }
            });
            card_divider(ui, pal);

            let shape_sub = if settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                settings.paw_top_shape.description().to_owned()
            } else {
                format!("固定顶部时生效 · {}", settings.paw_top_shape.description())
            };
            setting_control_row(ui, "顶部形态", &shape_sub, pal, |ui| {
                let opts = [
                    (PawTopShape::Capsule, PawTopShape::Capsule.label()),
                    (PawTopShape::Notch, PawTopShape::Notch.label()),
                ];
                if segmented_control(ui, &mut settings.paw_top_shape, &opts, 62.0, pal) {
                    flags.settings_changed = true;
                }
            });

            card_divider(ui, pal);

            let mut paw_topmost = settings.paw_is_topmost();
            if setting_switch_row(
                ui,
                "paw_topmost_sw",
                "在其他应用上方显示百宝袋",
                "固定在顶部或自由移动时生效",
                &mut paw_topmost,
                pal,
            ) {
                settings.paw_topmost = Some(paw_topmost);
                flags.settings_changed = true;
            }

            if setting_switch_row(
                ui,
                "paw_hover_expand_sw",
                "悬停百宝袋自动展开",
                "关闭后悬停不再自动展开，单击即可打开面板",
                &mut settings.paw_capsule_hover_expand,
                pal,
            ) {
                flags.settings_changed = true;
            }

            card_divider(ui, pal);
            setting_control_row(
                ui,
                "展开面板宽度",
                "设好一次，切换工具时沿用同一宽度",
                pal,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let slider_w = ui.available_width().clamp(112.0, 156.0);
                    ui.scope(|ui| {
                        ui.spacing_mut().slider_width = slider_w;
                        let resp = ui.add(
                            egui::Slider::new(&mut settings.paw_panel_width_pt, 360.0..=520.0)
                                .step_by(4.0)
                                .suffix(" pt"),
                        );
                        if resp.changed() {
                            settings.paw_panel_width_pt =
                                settings.paw_panel_width_pt.clamp(360.0, 520.0);
                            flags.settings_changed = true;
                        }
                    });
                    for &(label, preset_w) in &[
                        ("宽一些", 468.0_f32),
                        ("标准", 420.0_f32),
                        ("紧凑", 380.0_f32),
                    ] {
                        let selected = (settings.paw_panel_width_pt - preset_w).abs() < 1.0;
                        if themed_chip_button(ui, label, selected, pal).clicked() && !selected {
                            settings.paw_panel_width_pt = preset_w;
                            flags.settings_changed = true;
                        }
                    }
                },
            );

            card_divider(ui, pal);
            setting_control_row(ui, "入口显示时机", "", pal, |ui| {
                let opts = [
                    (PawVisibility::Always, "始终显示"),
                    (PawVisibility::NearHover, "靠近时显示"),
                    (PawVisibility::Hidden, "隐藏入口"),
                ];
                if segmented_control(ui, &mut settings.paw_visibility, &opts, 62.0, pal) {
                    flags.settings_changed = true;
                }
            });

            card_divider(ui, pal);
            ui.label(
                egui::RichText::new("提示与自动回位")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.muted),
            );
            render_paw_animation_rows(ui, pal, settings, flags);
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_paw_position(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "位置与展开", None, |ui| {
            if settings.paw_anchor_mode.is_docked() && self.saved_monitor_available == Some(false) {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "原来的显示器暂未连接，百宝袋暂时显示在主屏。重新连接后会尝试恢复。",
                        )
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            }
            setting_control_row(
                ui,
                "当前位置",
                "可按住百宝袋拖动，也可用下方按钮",
                pal,
                |ui| {
                    if settings.paw_anchor_mode != PawAnchorMode::BesideCat
                        && themed_chip_button(ui, "回到桌宠身边", false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::ReturnPawToCat);
                    }
                    if settings.paw_anchor_mode != PawAnchorMode::TopFixed
                        && themed_chip_button(ui, "固定顶部", false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::SnapPawToTop);
                    }
                    if settings.paw_anchor_mode != PawAnchorMode::Taskbar
                        && themed_chip_button(ui, "嵌入任务栏", false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::SnapPawToTaskbar);
                    }
                    if settings.paw_anchor_mode.is_docked()
                        && themed_chip_button(ui, "恢复居中", false, pal).clicked()
                    {
                        settings.paw_top_x = 0.5;
                        flags.settings_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(format!("当前：{}", settings.paw_anchor_mode.label()))
                            .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                            .color(pal.muted),
                    );
                },
            );

            card_divider(ui, pal);
            let shape_sub = if settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                settings.paw_top_shape.description().to_owned()
            } else {
                format!("固定顶部时生效 · {}", settings.paw_top_shape.description())
            };
            setting_control_row(ui, "顶部形态", &shape_sub, pal, |ui| {
                let opts = [
                    (PawTopShape::Capsule, PawTopShape::Capsule.label()),
                    (PawTopShape::Notch, PawTopShape::Notch.label()),
                ];
                if segmented_control(ui, &mut settings.paw_top_shape, &opts, 62.0, pal) {
                    flags.settings_changed = true;
                }
            });

            card_divider(ui, pal);
            let mut paw_topmost = settings.paw_is_topmost();
            if setting_switch_row(
                ui,
                "paw_topmost_sw",
                "在其他应用上方显示百宝袋",
                "固定在顶部或自由移动时生效",
                &mut paw_topmost,
                pal,
            ) {
                settings.paw_topmost = Some(paw_topmost);
                flags.settings_changed = true;
            }

            if setting_switch_row(
                ui,
                "paw_hover_expand_sw",
                "悬停百宝袋自动展开",
                "关闭后悬停不再自动展开，单击即可打开面板",
                &mut settings.paw_capsule_hover_expand,
                pal,
            ) {
                flags.settings_changed = true;
            }

            card_divider(ui, pal);
            setting_control_row(
                ui,
                "展开面板宽度",
                "设好一次，切换工具时沿用同一宽度",
                pal,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let slider_w = ui.available_width().clamp(112.0, 156.0);
                    ui.scope(|ui| {
                        ui.spacing_mut().slider_width = slider_w;
                        let resp = ui.add(
                            egui::Slider::new(&mut settings.paw_panel_width_pt, 360.0..=520.0)
                                .step_by(4.0)
                                .suffix(" pt"),
                        );
                        if resp.changed() {
                            settings.paw_panel_width_pt =
                                settings.paw_panel_width_pt.clamp(360.0, 520.0);
                            flags.settings_changed = true;
                        }
                    });
                    for &(label, preset_w) in &[
                        ("宽一些", 468.0_f32),
                        ("标准", 420.0_f32),
                        ("紧凑", 380.0_f32),
                    ] {
                        let selected = (settings.paw_panel_width_pt - preset_w).abs() < 1.0;
                        if themed_chip_button(ui, label, selected, pal).clicked() && !selected {
                            settings.paw_panel_width_pt = preset_w;
                            flags.settings_changed = true;
                        }
                    }
                },
            );

            card_divider(ui, pal);
            setting_control_row(ui, "入口显示时机", "", pal, |ui| {
                let opts = [
                    (PawVisibility::Always, "始终显示"),
                    (PawVisibility::NearHover, "靠近时显示"),
                    (PawVisibility::Hidden, "隐藏入口"),
                ];
                if segmented_control(ui, &mut settings.paw_visibility, &opts, 62.0, pal) {
                    flags.settings_changed = true;
                }
            });
        });
    }

    pub(super) fn body_paw_pages(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        use super::navigation::setting_group_for_tab;
        use super::widgets::{amber_tint, layout_ellipsized_line, purple_tint};
        use crate::ui::theme::{mix_rgb, switch_response};

        #[derive(Clone)]
        struct PageDrag(PawTab);

        let tab_icon_tint = |tab: PawTab| -> (Color32, Color32) {
            let (p_fg, p_bg) = purple_tint(pal);
            let (a_fg, a_bg) = amber_tint(pal);
            match tab {
                PawTab::Music => (pal.caramel, pal.caramel_soft),
                PawTab::Todo => (pal.sage, pal.sage_soft),
                PawTab::Water => (pal.sapphire, pal.sapphire_soft),
                PawTab::Focus => (pal.coral, pal.coral_soft),
                PawTab::Sedentary => (pal.sage, pal.sage_soft),
                PawTab::Weather => (pal.sapphire, pal.sapphire_soft),
                PawTab::Calendar => (pal.coral, pal.coral_soft),
                PawTab::Shelf => (pal.sage, pal.sage_soft),
                PawTab::Clipboard => (pal.caramel, pal.caramel_soft),
                PawTab::Mail => (a_fg, a_bg),
                PawTab::AiQuota => (p_fg, p_bg),
                PawTab::Care => (pal.caramel, pal.caramel_soft),
                PawTab::Wireless => (pal.sapphire, pal.sapphire_soft),
                PawTab::Stock => (pal.coral, pal.coral_soft),
                PawTab::Toolbox => (pal.sage, pal.sage_soft),
            }
        };

        let mut visible = settings.effective_paw_enabled_tabs();
        let mut destination = None;
        let mut reordered = None;
        let mut toggle = None;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let avail_w = ui.available_width().max(120.0);

            // 顶部说明 + 快捷预设 + 「打开时先看」紧凑整合栏
            ui.add(
                egui::Label::new(
                    egui::RichText::new("选择要显示的工具（隐藏后提醒与同步仍继续运行）")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );

            let render_presets = |ui: &mut egui::Ui, vis: &mut Vec<PawTab>| {
                if themed_chip_button(ui, "常用工具", vis.as_slice() == PawTab::CORE_PRESET, pal)
                    .clicked()
                {
                    *vis = PawTab::CORE_PRESET.to_vec();
                }
                if themed_chip_button(ui, "全部工具", vis.len() == PawTab::ALL.len(), pal).clicked()
                {
                    *vis = PawTab::ALL.to_vec();
                }
                if themed_chip_button(ui, "恢复默认", false, pal).clicked() {
                    *vis = PawTab::ALL
                        .into_iter()
                        .filter(|tab| vis.contains(tab))
                        .collect();
                }
            };

            let render_default_picker =
                |ui: &mut egui::Ui, settings: &mut Settings, vis: &[PawTab], flags: &mut SettingsSyncFlags| {
                    let defaults: Vec<_> = vis.iter().copied().map(|tab| (tab, tab.label())).collect();
                    let mut current_default = if vis.contains(&settings.paw_default_tab) {
                        settings.paw_default_tab
                    } else {
                        vis.first().copied().unwrap_or(PawTab::Music)
                    };
                    if settings_dropdown(
                        ui,
                        "paw_default_tab_combo",
                        &mut current_default,
                        &defaults,
                        116.0,
                        pal,
                    ) {
                        settings.paw_default_tab = current_default;
                        flags.settings_changed = true;
                    }
                    ui.label(
                        egui::RichText::new("打开时先看")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                };

            if avail_w >= 460.0 {
                ui.allocate_ui_with_layout(
                    Vec2::new(avail_w, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(avail_w);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        render_presets(ui, &mut visible);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            render_default_picker(ui, settings, &visible, flags);
                        });
                    },
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    render_presets(ui, &mut visible);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        egui::RichText::new("打开时先看")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    let defaults: Vec<_> =
                        visible.iter().copied().map(|tab| (tab, tab.label())).collect();
                    let mut current_default = if visible.contains(&settings.paw_default_tab) {
                        settings.paw_default_tab
                    } else {
                        visible.first().copied().unwrap_or(PawTab::Music)
                    };
                    if settings_dropdown(
                        ui,
                        "paw_default_tab_combo",
                        &mut current_default,
                        &defaults,
                        116.0,
                        pal,
                    ) {
                        settings.paw_default_tab = current_default;
                        flags.settings_changed = true;
                    }
                });
            }

            card_divider(ui, pal);

            // 响应式 2 列卡片网格（窄窗自动降为 1 列，960×680 与 820×560 均零溢出）
            let rows: Vec<_> = visible
                .iter()
                .copied()
                .chain(PawTab::ALL.into_iter().filter(|tab| !visible.contains(tab)))
                .collect();
            let grid_w = ui.available_width().max(120.0);
            let cols = if grid_w >= 520.0 { 2usize } else { 1usize };
            let col_gap = 10.0_f32;
            let row_gap = 8.0_f32;
            let card_w = if cols == 2 {
                ((grid_w - col_gap) * 0.5).floor().max(220.0)
            } else {
                grid_w
            };
            let card_h = 46.0_f32;

            for (row_idx, chunk) in rows.chunks(cols).enumerate() {
                if row_idx > 0 {
                    ui.add_space(row_gap);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    for &tab in chunk {
                        let index = visible.iter().position(|item| *item == tab);
                        let shown = index.is_some();
                        let is_default = shown && settings.paw_default_tab == tab;
                        let can_change = !shown || visible.len() > 1;
                        let target_group = setting_group_for_tab(tab);

                        ui.push_id(("bag-page", tab), |ui| {
                            let (card_rect, card_hover_resp) =
                                ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
                            let bg_slot = ui.painter().add(egui::Shape::Noop);
                            let stroke_slot = ui.painter().add(egui::Shape::Noop);

                            let cy = card_rect.center().y;
                            let mut cursor_r = card_rect.right() - 9.0;

                            // 1. 右侧松绿开关
                            let sw_w = 40.0_f32;
                            let sw_rect = Rect::from_min_max(
                                Pos2::new(cursor_r - sw_w, cy - 13.0),
                                Pos2::new(cursor_r, cy + 13.0),
                            );
                            cursor_r = sw_rect.left() - 6.0;

                            // 2. 详情设置微链接（仅关联配置页的工具展示）
                            let gear_rect = target_group.map(|_| {
                                let w = 32.0_f32;
                                let r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = r.left() - 4.0;
                                r
                            });

                            // 3. 排序箭头（仅启用时展示，关闭态不留空白占位）
                            let arrow_rects = index.map(|_| {
                                let w = 18.0_f32;
                                let next_r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = next_r.left() - 2.0;
                                let prev_r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = prev_r.left() - 4.0;
                                (prev_r, next_r)
                            });

                            // 左侧可拖拽区域（启用卡片支持直接拖放重排）
                            let drag_rect = Rect::from_min_max(
                                Pos2::new(card_rect.left() + 2.0, card_rect.top() + 2.0),
                                Pos2::new(cursor_r.max(card_rect.left() + 36.0), card_rect.bottom() - 2.0),
                            );
                            let drag_resp = ui.interact(
                                drag_rect,
                                ui.id().with("drag"),
                                if shown { Sense::drag() } else { Sense::hover() },
                            );
                            let drag_resp = if shown {
                                drag_resp.dnd_set_drag_payload(PageDrag(tab));
                                drag_resp.on_hover_cursor(CursorIcon::Grab)
                            } else {
                                drag_resp
                            };

                            let dnd_target = index.is_some_and(|idx| {
                                card_hover_resp
                                    .dnd_hover_payload::<PageDrag>()
                                    .or_else(|| drag_resp.dnd_hover_payload::<PageDrag>())
                                    .is_some_and(|payload| {
                                        visible
                                            .iter()
                                            .position(|item| *item == payload.0)
                                            .is_some_and(|from| from != idx)
                                    })
                            });
                            if let Some(idx) = index {
                                if let Some(payload) = card_hover_resp
                                    .dnd_release_payload::<PageDrag>()
                                    .or_else(|| drag_resp.dnd_release_payload::<PageDrag>())
                                {
                                    reordered = Some((payload.0, idx));
                                }
                            }

                            // 交互：开关
                            let sw_id = ui.id().with("visible_sw");
                            let mut next_shown = shown;
                            let sw_toggled = ui
                                .add_enabled_ui(can_change, |ui| {
                                    let sw_resp = ui.interact(sw_rect, sw_id, Sense::click());
                                    switch_response(
                                        ui,
                                        sw_resp,
                                        sw_rect.center(),
                                        sw_id,
                                        tab.label(),
                                        &mut next_shown,
                                        pal.caramel,
                                        pal,
                                    )
                                })
                                .inner;
                            if sw_toggled {
                                toggle = Some((tab, next_shown));
                            }

                            // 交互：设置微链接
                            let mut gear_hovered = false;
                            if let (Some(group), Some(gr)) = (target_group, gear_rect) {
                                let gr_resp = ui
                                    .interact(gr, ui.id().with("cfg"), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                gr_resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        format!("{} 设置", tab.label()),
                                    )
                                });
                                gear_hovered = gr_resp.hovered() || gr_resp.has_focus();
                                if gear_hovered {
                                    ui.painter().rect_filled(gr, 5.5, pal.caramel_soft);
                                }
                                let fg = if gear_hovered { pal.caramel } else { pal.muted };
                                let g = ui.painter().layout_no_wrap(
                                    "设置".to_owned(),
                                    sfont_w(TypeRole::Caption, Weight::Medium),
                                    fg,
                                );
                                paint_crisp_galley(
                                    ui.painter(),
                                    gr.center() - g.size() * 0.5,
                                    g,
                                    fg,
                                );
                                if gr_resp.clicked() {
                                    destination = Some(group);
                                }
                            }

                            // 交互：自定义矢量排序箭头 ‹ / ›
                            let mut arrow_hovered = false;
                            if let (Some(idx), Some((prev_r, next_r))) = (index, arrow_rects) {
                                let paint_mini_arrow = |ui: &mut egui::Ui,
                                                        r: Rect,
                                                        id_tag: &str,
                                                        enabled: bool,
                                                        dir_left: bool,
                                                        label: String|
                                 -> (bool, bool) {
                                    let resp = ui.interact(
                                        r,
                                        ui.id().with(id_tag),
                                        if enabled { Sense::click() } else { Sense::hover() },
                                    );
                                    let resp = if enabled {
                                        resp.on_hover_cursor(CursorIcon::PointingHand)
                                    } else {
                                        resp
                                    };
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            enabled,
                                            label.clone(),
                                        )
                                    });
                                    let hov = enabled && (resp.hovered() || resp.has_focus());
                                    if hov {
                                        ui.painter().rect_filled(r, 5.0, pal.control_hover);
                                    }
                                    let stroke_col = if !enabled {
                                        mix_rgb(pal.card_bg, pal.muted, 0.34)
                                    } else if hov {
                                        pal.caramel
                                    } else {
                                        pal.muted
                                    };
                                    let c = r.center();
                                    let dx = if dir_left { -2.2 } else { 2.2 };
                                    let pts = vec![
                                        Pos2::new(c.x - dx, c.y - 3.6),
                                        Pos2::new(c.x + dx, c.y),
                                        Pos2::new(c.x - dx, c.y + 3.6),
                                    ];
                                    ui.painter().add(egui::Shape::line(
                                        pts,
                                        Stroke::new(1.4_f32, stroke_col),
                                    ));
                                    (enabled && resp.clicked(), hov)
                                };

                                let (p_clk, p_hov) = paint_mini_arrow(
                                    ui,
                                    prev_r,
                                    "prev",
                                    idx > 0,
                                    true,
                                    format!("前移 {}", tab.label()),
                                );
                                if p_clk {
                                    reordered = Some((tab, idx - 1));
                                }
                                let (n_clk, n_hov) = paint_mini_arrow(
                                    ui,
                                    next_r,
                                    "next",
                                    idx + 1 < visible.len(),
                                    false,
                                    format!("后移 {}", tab.label()),
                                );
                                if n_clk {
                                    reordered = Some((tab, idx + 1));
                                }
                                arrow_hovered = p_hov || n_hov;
                            }

                            let hovered = card_hover_resp.hovered()
                                || drag_resp.hovered()
                                || gear_hovered
                                || arrow_hovered;
                            let card_bg = if shown {
                                if hovered {
                                    mix_rgb(pal.card_bg, pal.caramel, 0.04)
                                } else {
                                    pal.card_bg
                                }
                            } else if hovered {
                                pal.control_bg
                            } else {
                                pal.subtle_bg
                            };
                            let card_stroke = if dnd_target {
                                Stroke::new(2.0_f32, pal.caramel)
                            } else if shown {
                                Stroke::new(
                                    1.0_f32,
                                    mix_rgb(
                                        pal.border,
                                        pal.caramel,
                                        if pal.dark { 0.34 } else { 0.28 },
                                    ),
                                )
                            } else {
                                Stroke::new(1.0_f32, pal.divider)
                            };
                            ui.painter().set(
                                bg_slot,
                                egui::epaint::RectShape::filled(card_rect, 10.0, card_bg),
                            );
                            ui.painter().set(
                                stroke_slot,
                                egui::epaint::RectShape::stroke(
                                    card_rect,
                                    10.0,
                                    card_stroke,
                                    StrokeKind::Inside,
                                ),
                            );

                            // 左侧：柔和色调图标徽章 + 标题 + 默认/序号标记
                            let icon_r = Rect::from_min_size(
                                Pos2::new(card_rect.left() + 9.0, cy - 13.0),
                                Vec2::splat(26.0),
                            );
                            let (icon_fg, icon_bg) = tab_icon_tint(tab);
                            ui.painter().rect_filled(
                                icon_r,
                                7.0,
                                if shown { icon_bg } else { pal.control_bg },
                            );
                            paint_tab_vector_icon(
                                ui.painter(),
                                tab,
                                icon_r.center(),
                                13.5,
                                if shown { icon_fg } else { pal.muted },
                            );

                            let title_left = icon_r.right() + 8.0;
                            let title_avail = (cursor_r - title_left - 2.0).max(20.0);
                            let title_col = if shown { pal.text } else { pal.muted };
                            let raw_title = ui.painter().layout_no_wrap(
                                tab.label().to_owned(),
                                sfont_w(
                                    TypeRole::Callout,
                                    if shown { Weight::Medium } else { Weight::Regular },
                                ),
                                title_col,
                            );
                            let show_default_badge =
                                is_default && raw_title.size().x + 30.0 <= title_avail;
                            let show_order_tag = !show_default_badge
                                && index.is_some()
                                && raw_title.size().x + 22.0 <= title_avail;
                            let max_title_w = if show_default_badge {
                                (title_avail - 30.0).max(20.0)
                            } else if show_order_tag {
                                (title_avail - 22.0).max(20.0)
                            } else {
                                title_avail
                            };
                            let title_g = if raw_title.size().x <= max_title_w {
                                raw_title
                            } else {
                                layout_ellipsized_line(
                                    ui.painter(),
                                    tab.label(),
                                    sfont_w(
                                        TypeRole::Callout,
                                        if shown { Weight::Medium } else { Weight::Regular },
                                    ),
                                    title_col,
                                    max_title_w,
                                )
                            };
                            let title_w = title_g.size().x;
                            let clip = ui.painter().clip_rect().intersect(card_rect.shrink(1.0));
                            let cp = ui.painter().with_clip_rect(clip);
                            paint_crisp_galley(
                                &cp,
                                Pos2::new(title_left, cy - title_g.size().y * 0.5),
                                title_g,
                                title_col,
                            );

                            if show_default_badge {
                                let pill_r = Rect::from_min_size(
                                    Pos2::new(title_left + title_w + 5.0, cy - 8.5),
                                    Vec2::new(26.0, 17.0),
                                );
                                cp.rect_filled(pill_r, 5.0, pal.caramel_soft);
                                let dg = cp.layout_no_wrap(
                                    "默认".to_owned(),
                                    sfont_w(TypeRole::Axis, Weight::Medium),
                                    pal.caramel,
                                );
                                paint_crisp_galley(
                                    &cp,
                                    pill_r.center() - dg.size() * 0.5,
                                    dg,
                                    pal.caramel,
                                );
                            } else if show_order_tag {
                                if let Some(idx) = index {
                                    let og = cp.layout_no_wrap(
                                        format!("#{}", idx + 1),
                                        sfont(TypeRole::Axis),
                                        pal.muted,
                                    );
                                    paint_crisp_galley(
                                        &cp,
                                        Pos2::new(title_left + title_w + 5.0, cy - og.size().y * 0.5),
                                        og,
                                        pal.muted,
                                    );
                                }
                            }
                        });
                    }
                });
            }

            if visible.len() == 1 {
                ui.label(
                    egui::RichText::new("至少保留一个工具页。")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
            }
            if let Some((tab, to)) = reordered {
                if let Some(from) = visible.iter().position(|item| *item == tab) {
                    visible.remove(from);
                    visible.insert(to.min(visible.len()), tab);
                }
            }
            if let Some((tab, shown)) = toggle {
                if shown && !visible.contains(&tab) {
                    visible.push(tab);
                } else if !shown && visible.len() > 1 {
                    visible.retain(|item| *item != tab);
                }
            }
            if visible != settings.effective_paw_enabled_tabs() {
                settings.paw_enabled_tabs = visible.clone();
                settings.sanitize();
                flags
                    .extra_commands
                    .push(StageCommand::ApplyPawTabPreset(visible));
                flags.settings_changed = true;
            }
        });
        if let Some(group) = destination {
            self.open_setting_detail(group, None);
            ui.ctx().request_repaint();
        }
    }

    #[allow(dead_code)]
    pub(super) fn card_paw_pages(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "在百宝袋显示", None, |ui| {
            self.body_paw_pages(ui, pal, settings, flags);
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn body_capsule_contents(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new("当前收起时显示的信息")
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.muted),
                );
                status_pill(
                    ui,
                    settings.paw_anchor_mode.label(),
                    pal.muted,
                    pal.subtle_bg,
                );
            });
            if !settings.paw_anchor_mode.is_docked() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            } else if live.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for value in &live {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(value)
                                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    }
                });
            }
            card_divider(ui, pal);
            render_capsule_display_body(ui, pal, settings, devices, flags);
        });
    }

    fn collect_live_capsule_summary(
        &self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        settings: &Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
    ) -> Vec<String> {
        let battery = crate::ui::paw_panel::active_system_battery(ctx);
        let wireless = crate::ui::paw_panel::pick_capsule_wireless_devices(
            devices,
            &settings.capsule_wireless_pinned,
            settings.capsule_wireless_only_selected,
        );
        let mut live = Vec::new();
        for widget in settings.effective_capsule_order() {
            let value = match widget {
                CapsuleWidget::Battery if settings.capsule_show_battery => {
                    battery.map(|(percent, charging)| {
                        format!("电脑 {percent}%{}", if charging { " · 充电" } else { "" })
                    })
                }
                CapsuleWidget::Clock if settings.capsule_show_clock => {
                    let mut parts = vec![if settings.capsule_clock_show_seconds {
                        now.format("%H:%M:%S").to_string()
                    } else {
                        now.format("%H:%M").to_string()
                    }];
                    if settings.capsule_clock_show_date {
                        parts.push(if settings.capsule_clock_show_year {
                            format!("{}年{}月{}日", now.year(), now.month(), now.day())
                        } else {
                            format!("{}月{}日", now.month(), now.day())
                        });
                    }
                    if settings.capsule_clock_show_lunar {
                        if let Some(lunar) =
                            crate::care::lunar::format_lunar_month_day(now.date_naive())
                        {
                            parts.push(lunar);
                        }
                    }
                    if settings.capsule_clock_show_tz {
                        parts.push(crate::shell::system_clock::format_utc_offset(*now.offset()));
                    }
                    Some(parts.join(" "))
                }
                CapsuleWidget::Weather
                    if settings.capsule_show_weather && settings.weather_enabled =>
                {
                    weather
                        .office
                        .as_ref()
                        .or(weather.home.as_ref())
                        .map(|city| {
                            let old = if matches!(
                                weather.availability,
                                crate::care::WeatherAvailability::Cached
                            ) {
                                " · 上次"
                            } else {
                                ""
                            };
                            format!("{} {:.0}°{old}", city.city, city.temp_c)
                        })
                }
                CapsuleWidget::AiQuota
                    if settings.capsule_show_ai_quota
                        && settings.ai_quota.enabled
                        && !settings.ai_quota.enabled_accounts().is_empty() =>
                {
                    Some("AI 额度".into())
                }
                CapsuleWidget::Wireless
                    if settings.capsule_show_wireless && !wireless.is_empty() =>
                {
                    Some(
                        wireless
                            .iter()
                            .map(|device| {
                                device.battery.map_or_else(
                                    || format!("{} · 电量未知", device.name),
                                    |pct| format!("{} {pct}%", device.name),
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                }
                CapsuleWidget::Music
                    if self.capsule_media_playing
                        && settings.paw_music_bar_mode != PawMusicBarMode::Hidden =>
                {
                    Some("音乐播放中".into())
                }
                CapsuleWidget::Focus => self
                    .capsule_timer
                    .map(|secs| format!("计时 {:02}:{:02}", secs / 60, secs % 60)),
                CapsuleWidget::Stock
                    if settings.capsule_show_stock
                        && settings.stock_watch.enabled
                        && settings.stock_watch.pinned.is_some() =>
                {
                    Some(preview_pinned_stock_short_name(settings, &self.stock_snap))
                }
                _ => None,
            };
            if let Some(value) = value {
                live.push(value);
            }
        }
        live
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub(super) fn card_capsule_contents(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        settings_card(ui, pal, "当前常驻显示项", None, |ui| {
            ui.label(egui::RichText::new(settings.paw_anchor_mode.label()).color(pal.muted));
            if !settings.paw_anchor_mode.is_docked() {
                ui.label("固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。");
            } else if live.is_empty() {
                ui.label("目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。");
            } else {
                ui.horizontal_wrapped(|ui| {
                    for value in &live {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(value)
                                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    }
                });
            }
        });
        ui.add_space(12.0);
        render_capsule_display_card(ui, pal, settings, devices, flags);
    }

    pub(super) fn body_paw_custom_color(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
                fixed_field_label(ui, "自选颜色", 64.0, pal);
                let mut rgb = [
                    settings.paw_custom_color.r,
                    settings.paw_custom_color.g,
                    settings.paw_custom_color.b,
                ];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    let picked = PawColor::new(rgb[0], rgb[1], rgb[2]);
                    settings.paw_custom_color = picked;
                    settings.paw_preset = PawPreset::Custom;
                    self.paw_hex_draft = picked.to_hex();
                    self.paw_hex_error = None;
                    flags.settings_changed = true;
                }
                let hex_resp = ui.add_sized(
                    [92.0, 26.0],
                    egui::TextEdit::singleline(&mut self.paw_hex_draft)
                        .font(sfont(TypeRole::Code))
                        .hint_text("#8BA888"),
                );
                if hex_resp.changed() {
                    match validate_custom_paw_hex(&self.paw_hex_draft) {
                        Ok(valid) => {
                            settings.paw_custom_color = valid;
                            settings.paw_preset = PawPreset::Custom;
                            self.paw_hex_error = None;
                            flags.settings_changed = true;
                        }
                        Err(msg) => {
                            self.paw_hex_error = Some(msg.to_string());
                        }
                    }
                }
                if settings.paw_preset == PawPreset::Custom && self.paw_hex_error.is_none() {
                    status_pill(ui, "✓ 实时生效", pal.sage, pal.sage_soft);
                }
                if themed_chip_button(ui, "复制色值", false, pal).clicked() {
                    ui.ctx().copy_text(settings.paw_custom_color.to_hex());
                    self.save_feedback = Some((
                        true,
                        format!("已复制色值 {}", settings.paw_custom_color.to_hex()),
                        std::time::Instant::now(),
                    ));
                }
                if settings.paw_preset == PawPreset::Custom
                    && themed_chip_button(ui, "恢复默认色", false, pal).clicked()
                {
                    settings.paw_preset = PawPreset::SageGreen;
                    settings.paw_custom_color = PawColor::default();
                    self.paw_hex_draft = PawColor::default().to_hex();
                    self.paw_hex_error = None;
                    self.paw_custom_color_open = false;
                    flags.settings_changed = true;
                }
            });
            if let Some(err) = &self.paw_hex_error {
                ui.label(
                    egui::RichText::new(err)
                        .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                        .color(pal.coral),
                );
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_paw_button(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "猫爪按钮", None, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("猫爪颜色")
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if settings.paw_preset == PawPreset::Custom
                        && themed_chip_button(ui, "恢复默认色", false, pal).clicked()
                    {
                        settings.paw_preset = PawPreset::SageGreen;
                        settings.paw_custom_color = PawColor::default();
                        self.paw_hex_draft = PawColor::default().to_hex();
                        self.paw_hex_error = None;
                        self.paw_custom_color_open = false;
                        flags.settings_changed = true;
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 7.0);
                for preset in PawPreset::PRESETS {
                    let selected = settings.paw_preset == preset;
                    if paint_paw_swatch_tile(
                        ui, preset.label(), preset.base_color(), selected, selected, pal,
                    ) {
                        settings.paw_preset = preset;
                        self.paw_custom_color_open = false;
                        self.paw_hex_error = None;
                        flags.settings_changed = true;
                    }
                }
                let custom_selected = settings.paw_preset == PawPreset::Custom;
                let custom_active = custom_selected || self.paw_custom_color_open;
                if paint_paw_swatch_tile(
                    ui, "自定义色", settings.paw_custom_color, custom_active, custom_selected, pal,
                ) {
                    self.paw_custom_color_open = !self.paw_custom_color_open;
                }
            });

            if self.paw_custom_color_open {
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(9.5)
                    .stroke(Stroke::new(0.8_f32, pal.row_divider))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                            fixed_field_label(ui, "自选颜色", 72.0, pal);
                            let mut rgb = [
                                settings.paw_custom_color.r,
                                settings.paw_custom_color.g,
                                settings.paw_custom_color.b,
                            ];
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                let picked = PawColor::new(rgb[0], rgb[1], rgb[2]);
                                settings.paw_custom_color = picked;
                                settings.paw_preset = PawPreset::Custom;
                                self.paw_hex_draft = picked.to_hex();
                                self.paw_hex_error = None;
                                flags.settings_changed = true;
                            }
                            let hex_resp = ui.add_sized(
                                [92.0, 26.0],
                                egui::TextEdit::singleline(&mut self.paw_hex_draft)
                                    .font(sfont(TypeRole::Code))
                                    .hint_text("#8BA888"),
                            );
                            if hex_resp.changed() {
                                match validate_custom_paw_hex(&self.paw_hex_draft) {
                                    Ok(valid) => {
                                        settings.paw_custom_color = valid;
                                        settings.paw_preset = PawPreset::Custom;
                                        self.paw_hex_error = None;
                                        flags.settings_changed = true;
                                    }
                                    Err(msg) => {
                                        self.paw_hex_error = Some(msg.to_string());
                                    }
                                }
                            }
                            if settings.paw_preset == PawPreset::Custom && self.paw_hex_error.is_none() {
                                status_pill(ui, "✓ 实时生效", pal.sage, pal.sage_soft);
                            }
                            if themed_chip_button(ui, "复制色值", false, pal).clicked() {
                                ui.ctx().copy_text(settings.paw_custom_color.to_hex());
                                self.save_feedback = Some((
                                    true,
                                    format!("已复制色值 {}", settings.paw_custom_color.to_hex()),
                                    std::time::Instant::now(),
                                ));
                            }
                        });
                        if let Some(err) = &self.paw_hex_error {
                            ui.label(
                                egui::RichText::new(err)
                                    .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                    .color(pal.coral),
                            );
                        }
                    });
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_paw_animation(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "提示与回位", None, |ui| {
            render_paw_animation_rows(ui, pal, settings, flags);
        });
    }
}

fn render_paw_animation_rows(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) {
    if setting_switch_row(
        ui,
        "paw_treasure_bag_events_sw",
        "提醒图标角标",
        "在百宝袋上显示未读消息与提醒图标",
        &mut settings.paw_treasure_bag_events,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "paw_emphasis_enabled_sw",
        "重要日程醒目提示",
        "",
        &mut settings.paw_emphasis_enabled,
        pal,
    ) {
        flags.settings_changed = true;
    }
    setting_control_row(ui, "自由停留自动回位", "", pal, |ui| {
        let opts = [
            (1u32, "1 分钟"),
            (3u32, "3 分钟"),
            (5u32, "5 分钟"),
            (0u32, "不自动回"),
        ];
        if segmented_control(ui, &mut settings.paw_free_return_mins, &opts, 60.0, pal) {
            flags.settings_changed = true;
        }
    });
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

fn read_persisted_offwork_time_readonly() -> Option<String> {
    let bytes = std::fs::read(Settings::path()).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    val.get("offwork_time")
        .and_then(|v| v.as_str())
        .and_then(normalize_settings_hhmm)
}

fn apply_settings_todo_preset(ctx: &egui::Context, daily: &mut DailyState, preset: TodoPreset) {
    if preset == TodoPreset::FridayWeeklyReport {
        let _ = daily.apply_workplace_todo_preset(preset, "09:00", "18:00");
        return;
    }
    let store = crate::assist::toolbox_data::ToolboxStore::load();
    let work_start = normalize_settings_hhmm(&store.salary.start_time)
        .unwrap_or_else(|| "09:00".to_owned());
    let offwork_time = ctx
        .data(|d| d.get_temp::<String>(Id::new("peeko_live_offwork_time")))
        .and_then(|s| normalize_settings_hhmm(&s))
        .or_else(read_persisted_offwork_time_readonly)
        .or_else(|| normalize_settings_hhmm(&store.salary.end_time))
        .unwrap_or_else(|| "18:00".to_owned());
    let _ = daily.apply_workplace_todo_preset(preset, &work_start, &offwork_time);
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
                egui::RichText::new("重复时间")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
        }
        for (lbl, preset) in [("单次", 0u8), ("工作日", 0b0001_1111u8), ("每天", 0b0111_1111)] {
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

fn preview_pinned_stock_short_name(settings: &Settings, stock_snap: &StockStateSnapshot) -> String {
    let raw = settings
        .stock_watch
        .pinned
        .as_ref()
        .map(|id| {
            stock_snap
                .quotes
                .get(id)
                .map(|q| q.name.trim())
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    DEFAULT_INDICES
                        .iter()
                        .find(|(m, c, _)| *m == id.market && *c == id.code)
                        .map(|(_, _, n)| *n)
                })
                .or_else(|| id.known_name_hint())
                .unwrap_or(id.code.as_str())
        })
        .unwrap_or("上证");
    let mut out = String::new();
    let mut units = 0usize;
    for ch in raw.trim().chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if units + w > 4 {
            break;
        }
        out.push(ch);
        units += w;
    }
    if out.is_empty() {
        "上证".to_string()
    } else {
        out
    }
}

fn render_capsule_display_body(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    let mut order = settings.effective_capsule_order();
    let is_default_order = order.as_slice() == CapsuleWidget::DEFAULT_ORDER;

    setting_control_row(ui, "调整顺序", "也可用键盘选择项目后前移或后移", pal, |ui| {
        let id = ui.id().with("capsule_order_keyboard_target");
        let mut selected = ui
            .ctx()
            .data(|data| data.get_temp::<CapsuleWidget>(id))
            .unwrap_or(order[0]);
        let options: Vec<_> = order.iter().map(|&widget| (widget, widget.label())).collect();
        if settings_dropdown(ui, "capsule_order_target", &mut selected, &options, 112.0, pal) {
            ui.ctx().data_mut(|data| data.insert_temp(id, selected));
        }
        if let Some(index) = order.iter().position(|&widget| widget == selected) {
            let earlier = ui.add_enabled(index > 0, egui::Button::new("前移")).clicked();
            let later = ui
                .add_enabled(index + 1 < order.len(), egui::Button::new("后移"))
                .clicked();
            let other = if earlier {
                Some(index - 1)
            } else if later {
                Some(index + 1)
            } else {
                None
            };
            if let Some(other) = other {
                order.swap(index, other);
                settings.capsule_order = order.clone();
                flags.settings_changed = true;
            }
        }
        if !is_default_order && themed_chip_button(ui, "恢复默认", false, pal).clicked() {
            settings.capsule_order = CapsuleWidget::DEFAULT_ORDER.to_vec();
            flags.settings_changed = true;
        }
    });

    card_divider(ui, pal);

    if setting_switch_row(
        ui,
        "cap_show_clock_sw",
        "时间",
        "",
        &mut settings.capsule_show_clock,
        pal,
    ) {
        flags.settings_changed = true;
    }
    ui.add_enabled_ui(settings.capsule_show_clock, |ui| {
        let tz_now = crate::shell::system_clock::format_utc_offset(
            *crate::shell::system_clock::local_now().offset(),
        );
        let clock_desc = format!("与电脑时钟实时同步（{tz_now}），可选秒钟、日期、农历与时区偏移");
        setting_control_row(
            ui,
            "时间格式",
            &clock_desc,
            pal,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    if themed_chip_button(
                        ui,
                        "显示秒钟",
                        settings.capsule_clock_show_seconds,
                        pal,
                    )
                    .clicked()
                    {
                        settings.capsule_clock_show_seconds =
                            !settings.capsule_clock_show_seconds;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "公历日期", settings.capsule_clock_show_date, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_date = !settings.capsule_clock_show_date;
                        flags.settings_changed = true;
                    }
                    let year_selected =
                        settings.capsule_clock_show_date && settings.capsule_clock_show_year;
                    if themed_chip_button(ui, "含年份", year_selected, pal).clicked() {
                        if !settings.capsule_clock_show_date {
                            settings.capsule_clock_show_date = true;
                            settings.capsule_clock_show_year = true;
                        } else {
                            settings.capsule_clock_show_year = !settings.capsule_clock_show_year;
                        }
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "农历月日", settings.capsule_clock_show_lunar, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_lunar = !settings.capsule_clock_show_lunar;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "时区偏移", settings.capsule_clock_show_tz, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_tz = !settings.capsule_clock_show_tz;
                        flags.settings_changed = true;
                    }
                });
            },
        );
    });
    if setting_switch_row(
        ui,
        "cap_show_battery_sw",
        "本机电量",
        "无电池台式机自动隐藏",
        &mut settings.capsule_show_battery,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_weather_sw",
        "天气",
        "天气图标与温度，点击直达天气页",
        &mut settings.capsule_show_weather,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_wireless_sw",
        "无线设备电量",
        "收起时最多显示两台蓝牙外设",
        &mut settings.capsule_show_wireless,
        pal,
    ) {
        flags.settings_changed = true;
    }
    ui.add_enabled_ui(settings.capsule_show_wireless, |ui| {
        setting_control_row(ui, "常驻显示设备", "", pal, |ui| {
            if segmented_control(
                ui,
                &mut settings.capsule_wireless_only_selected,
                &[(false, "自动"), (true, "我选的设备")],
                78.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        render_capsule_device_choices(ui, pal, settings, devices, flags);
        setting_control_row(ui, "无线设备样式", "", pal, |ui| {
            if themed_chip_button(ui, "环 + 百分比", !settings.capsule_wireless_ring_only, pal)
                .clicked()
                && settings.capsule_wireless_ring_only
            {
                settings.capsule_wireless_ring_only = false;
                flags.settings_changed = true;
            }
            if themed_chip_button(ui, "仅显示环", settings.capsule_wireless_ring_only, pal)
                .clicked()
                && !settings.capsule_wireless_ring_only
            {
                settings.capsule_wireless_ring_only = true;
                flags.settings_changed = true;
            }
        });
    });
    if setting_switch_row(
        ui,
        "cap_show_ai_quota_sw",
        "AI 额度",
        "收起时显示主力账号额度环",
        &mut settings.capsule_show_ai_quota,
        pal,
    ) {
        flags.settings_changed = true;
    }
    setting_control_row(ui, "音乐", "有音乐播放时可显示歌词或歌名", pal, |ui| {
        let options: Vec<_> = crate::config::PawMusicBarMode::ALL
            .iter()
            .map(|&mode| (mode, mode.label()))
            .collect();
        if settings_dropdown(
            ui,
            "capsule_music_mode",
            &mut settings.paw_music_bar_mode,
            &options,
            128.0,
            pal,
        ) {
            flags.settings_changed = true;
        }
    });
    setting_control_row(ui, "专注", "开始计时后自动显示剩余时间", pal, |_| {});
    if setting_switch_row(
        ui,
        "cap_show_stock_sw",
        "今日行情",
        "收起时展示已固定的指数或自选股",
        &mut settings.capsule_show_stock,
        pal,
    ) {
        flags.stock_watch_changed = true;
        flags.settings_changed = true;
    }
}

#[allow(dead_code)]
fn render_capsule_display_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    settings_card(ui, pal, "排列与显示偏好", None, |ui| {
        render_capsule_display_body(ui, pal, settings, devices, flags);
    });
}

fn render_capsule_device_choices(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    if !settings.capsule_wireless_only_selected {
        ui.label(egui::RichText::new("优先显示已选设备，剩余位置自动显示当前电量较低的设备。").color(pal.muted));
        return;
    }

    ui.label(egui::RichText::new("最多选择两台。断开后保留选择，重新连接时恢复显示。").color(pal.muted));
    let choices: Vec<_> = devices.iter().filter(|d| d.connected && !d.is_receiver_24g).collect();
    if choices.is_empty() {
        ui.label("连接耳机、鼠标等设备后可在这里选择。");
    }
    for device in &choices {
        let mut selected = settings.capsule_wireless_pinned.contains(&device.id);
        let can_choose = selected || settings.capsule_wireless_pinned.len() < 2;
        let battery = device.battery.map_or_else(|| "电量未知".into(), |p| format!("{p}%"));
        if ui.add_enabled(can_choose, egui::Checkbox::new(&mut selected, format!("{} · {battery}", device.name))).changed() {
            if selected {
                settings.capsule_wireless_pinned.push(device.id.clone());
            } else {
                settings.capsule_wireless_pinned.retain(|id| id != &device.id);
            }
            flags.settings_changed = true;
        }
    }
    let disconnected: Vec<_> = settings.capsule_wireless_pinned.iter()
        .filter(|pin| !choices.iter().any(|device| &device.id == *pin)).cloned().collect();
    for (index, id) in disconnected.into_iter().enumerate() {
        ui.push_id(("offline_capsule_device", &id), |ui| {
            let mut keep = true;
            if ui.checkbox(&mut keep, format!("已选设备 {} · 未连接", index + 1)).changed() && !keep {
                settings.capsule_wireless_pinned.retain(|pin| pin != &id);
                flags.settings_changed = true;
            }
        });
    }
}

use pawkit_plugin_calendar::caldav::{self, CalDavAccountConfig, CalDavProvider};
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct CheckedCalendar {
    config: CalDavAccountConfig,
    password: String,
    event_count: usize,
}

struct CalendarAccountDraft {
    config: CalDavAccountConfig,
    password: String,
    response: Option<Receiver<Result<CheckedCalendar, String>>>,
    error: Option<String>,
    saved_password_cache: Option<(String, bool)>,
}

fn draft_server_url(config: &CalDavAccountConfig) -> &str {
    if config.provider.custom_server() {
        config.server_url.as_deref().unwrap_or("")
    } else {
        ""
    }
}

impl CalendarAccountDraft {
    fn has_saved_password(&mut self) -> bool {
        let server_url = draft_server_url(&self.config);
        let username = self.config.username.trim();
        if username.is_empty()
            || caldav::secrets::normalize_endpoint_scope(self.config.provider, server_url)
                .is_empty()
        {
            self.saved_password_cache = None;
            return false;
        }
        let key = caldav::secrets::credential_key(self.config.provider, server_url, username);
        if let Some((cached_key, cached_val)) = &self.saved_password_cache {
            if cached_key == &key {
                return *cached_val;
            }
        }
        let val = caldav::secrets::has_password(self.config.provider, server_url, username);
        self.saved_password_cache = Some((key, val));
        val
    }
}

pub(super) struct CalendarConnectionUi {
    saved: Option<CalDavAccountConfig>,
    draft: Option<CalendarAccountDraft>,
    status: Option<(bool, String)>,
}

impl SettingsBookUi {
    fn render_calendar_account(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        flags: &mut SettingsSyncFlags,
    ) {
        if ui.input(|input| input.viewport().close_requested()) {
            self.calendar_connection = None;
            return;
        }
        let mut state = self.calendar_connection.take().unwrap_or_else(|| CalendarConnectionUi {
            saved: caldav::load_config().filter(CalDavAccountConfig::is_ready),
            draft: None,
            status: None,
        });
        card_divider(ui, pal);
        let summary = state.saved.as_ref().map_or_else(
            || "还未连接账号，只读取你授权的日程。".to_owned(),
            |config| format!("已连接 {} · 只读同步", config.provider.label()),
        );
        setting_control_row(ui, "日历账号", &summary, pal, |ui| {
            let label = if state.saved.is_some() { "修改连接" } else { "连接日历账号" };
            if themed_chip_button(ui, label, false, pal).clicked() {
                state.draft = Some(CalendarAccountDraft {
                    config: state.saved.clone().unwrap_or(CalDavAccountConfig {
                        enabled: true, provider: CalDavProvider::Feishu, username: String::new(),
                        server_url: None, discovered_href: None,
                    }),
                    password: String::new(), response: None, error: None,
                    saved_password_cache: None,
                });
            }
            if state.saved.is_some() && self.confirm_danger_chip(ui, "calendar-disconnect", "断开", "确认断开？", pal) {
                match caldav::clear_config() {
                    Ok(()) => {
                        if let Some(previous) = state.saved.take() {
                            caldav::secrets::delete_password(
                                previous.provider,
                                previous.server_url.as_deref().unwrap_or(""),
                                &previous.username,
                            );
                        }
                        state.status = Some((true, "已断开账号同步，本机日程保留。".into()));
                        pawkit_plugin_calendar::notify_caldav_config_changed();
                        flags.calendar_changed = true;
                    }
                    Err(err) => state.status = Some((false, err)),
                }
            }
        });
        if let Some((ok, message)) = &state.status {
            ui.add(egui::Label::new(egui::RichText::new(message).color(if *ok { pal.sage } else { pal.coral })).wrap());
        }
        if let Some(mut draft) = state.draft.take() {
            let ctx = ui.ctx().clone();
            let dialog = egui::Modal::new(Id::new("calendar_connection_modal")).show(&ctx, |ui| {
                ui.set_style(super::settings_scoped_style(&ui.style(), pal));
                ui.set_width((ctx.screen_rect().width() - 48.0).clamp(220.0, 476.0));
                ui.heading("连接日历账号");
                ui.label("从所选平台读取日程，专用密码保存在此电脑上。");
                let busy = draft.response.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    let providers: Vec<_> = CalDavProvider::ALL.into_iter().map(|provider| (provider, provider.short_label())).collect();
                    if settings_dropdown(ui, "calendar_provider", &mut draft.config.provider, &providers, 168.0, pal) {
                        draft.error = None;
                        draft.password.clear();
                        draft.saved_password_cache = None;
                    }
                    if draft.config.provider.custom_server() {
                        ui.label("日历服务器地址");
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    draft.config.server_url.get_or_insert_with(String::new),
                                )
                                .desired_width(ui.available_width())
                                .hint_text("https://calendar.example.com"),
                            )
                            .changed()
                        {
                            draft.error = None;
                            draft.saved_password_cache = None;
                        }
                    }
                    ui.label("用户名或邮箱");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut draft.config.username)
                                .desired_width(ui.available_width()),
                        )
                        .changed()
                    {
                        draft.error = None;
                        draft.saved_password_cache = None;
                    }
                    let has_saved_password = draft.has_saved_password();
                    ui.horizontal(|ui| {
                        ui.label("日历专用密码");
                        if has_saved_password {
                            status_pill(ui, "已保存", pal.sage, pal.sage_soft);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.password)
                            .password(true)
                            .desired_width(ui.available_width())
                            .hint_text(if has_saved_password {
                                "留空使用已保存的密码"
                            } else {
                                "输入日历专用密码"
                            }),
                    );
                    if themed_chip_button(ui, "从剪贴板填入", false, pal).clicked() {
                        match read_system_clipboard_text().and_then(|value| caldav::parse_paste(&value)) {
                            Some((username, password)) => {
                                draft.config.username = username;
                                draft.password = password;
                                draft.error = None;
                                draft.saved_password_cache = None;
                            }
                            None => draft.error = Some("没找到带「用户名」和「密码」的内容，可以手动输入。".into()),
                        }
                    }
                    egui::CollapsingHeader::new("专用密码获取说明").show(ui, |ui| {
                        for step in draft.config.provider.guide() {
                            ui.add(egui::Label::new(step).wrap());
                        }
                    });
                });
                if let Some(error) = &draft.error {
                    ui.add(egui::Label::new(egui::RichText::new(error).color(pal.coral)).wrap());
                }
                ui.horizontal_wrapped(|ui| {
                    if busy {
                        ui.spinner();
                        ui.label("正在检查日历连接…");
                    }
                    let submit = ui.add_enabled_ui(!busy, |ui| {
                        settings_primary_button(ui, "测试并保存", None, pal).clicked()
                    }).inner;
                    let cancel = themed_chip_button(ui, "取消", false, pal).clicked();
                    (submit, cancel)
                }).inner
            });
            if !dialog.should_close() && !dialog.inner.1 {
                if dialog.inner.0 {
                    start_calendar_check(&mut draft, &ctx);
                }
                let outcome = draft.response.as_ref().and_then(|rx| match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(TryRecvError::Disconnected) => Some(Err("连接检查提前结束，请重试。".into())),
                    Err(TryRecvError::Empty) => None,
                });
                if let Some(result) = outcome {
                    draft.response = None;
                    match result.and_then(|checked| save_checked_calendar(checked, state.saved.as_ref())) {
                        Ok((config, count)) => {
                            state.saved = Some(config);
                            let note = if count == 0 {
                                "连接成功，近期暂无日程。".into()
                            } else {
                                format!("连接成功，已读取 {count} 条近期日程。")
                            };
                            state.status = Some((true, note));
                            pawkit_plugin_calendar::notify_caldav_config_changed();
                            flags.calendar_changed = true;
                            ui.ctx().request_repaint();
                        }
                        Err(error) => {
                            draft.error = Some(error);
                            state.draft = Some(draft);
                        }
                    }
                } else {
                    state.draft = Some(draft);
                }
            }
        }
        self.calendar_connection = Some(state);
    }
}

fn start_calendar_check(draft: &mut CalendarAccountDraft, ctx: &egui::Context) {
    let mut config = draft.config.clone();
    config.username = config.username.trim().to_owned();
    if config.username.is_empty() {
        draft.error = Some("请先填写日历账号的用户名或邮箱。".into());
        return;
    }
    config.enabled = true;
    config.discovered_href = None;
    if config.provider.custom_server() {
        config.server_url = config.server_url.as_deref().and_then(caldav::normalize_server);
        if config.server_url.is_none() {
            draft.error = Some("请输入有效的 HTTPS 日历服务器地址。".into());
            return;
        }
    } else {
        config.server_url = None;
    }

    draft.error = None;
    let password_draft = draft.password.clone();
    let (send, receive) = mpsc::channel();
    let redraw = ctx.clone();
    let viewport = ctx.viewport_id();
    match std::thread::Builder::new().name("calendar-settings-verify".into()).spawn(move || {
        let result = (|| {
            let server_url = config.server_url.as_deref().unwrap_or("");
            let password = if password_draft.is_empty() {
                caldav::secrets::load_password(config.provider, server_url, &config.username)
                    .map_err(|_| "请填写此账号的日历专用密码。".to_owned())?
            } else { password_draft };
            let (href, events) = caldav::test_and_fetch(&config, &password)?;
            config.discovered_href = href;
            Ok(CheckedCalendar { config, password, event_count: events.len() })
        })();
        let _ = send.send(result);
        redraw.request_repaint_of(viewport);
    }) {
        Ok(_) => draft.response = Some(receive),
        Err(_) => draft.error = Some("暂时无法启动连接检查，请重试。".into()),
    }
}

fn save_checked_calendar(checked: CheckedCalendar, previous: Option<&CalDavAccountConfig>) -> Result<(CalDavAccountConfig, usize), String> {
    let CheckedCalendar { config, password, event_count } = checked;
    let username = &config.username;
    let server_url = config.server_url.as_deref().unwrap_or("");
    let previous_password =
        caldav::secrets::load_password(config.provider, server_url, username).ok();
    caldav::secrets::save_password(config.provider, server_url, username, &password)?;
    if let Err(error) = caldav::save_config(&config) {
        if let Some(old) = previous_password {
            let _ = caldav::secrets::save_password(config.provider, server_url, username, &old);
        } else {
            caldav::secrets::delete_password(config.provider, server_url, username);
        }
        return Err(error);
    }
    if let Some(old) = previous.filter(|old| {
        let old_server = old.server_url.as_deref().unwrap_or("");
        caldav::secrets::credential_key(old.provider, old_server, &old.username)
            != caldav::secrets::credential_key(config.provider, server_url, username)
    }) {
        caldav::secrets::delete_password(
            old.provider,
            old.server_url.as_deref().unwrap_or(""),
            &old.username,
        );
    }
    Ok((config, event_count))
}

#[cfg(windows)]
fn read_system_clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let format = CF_UNICODETEXT.0 as u32;
    unsafe {
        if IsClipboardFormatAvailable(format).is_err() {
            return None;
        }
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let result = (|| {
            let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
            let byte_len = GlobalSize(handle);
            if byte_len < 2 || byte_len > 256 * 1024 {
                return None;
            }
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let max_u16 = byte_len / 2;
            let raw = std::slice::from_raw_parts(ptr, max_u16);
            let nul_pos = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let text = String::from_utf16_lossy(&raw[..nul_pos]);
            let _ = GlobalUnlock(handle);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
fn read_system_clipboard_text() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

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
        daily.todos.push(repeating_done);
        daily.todos.push(item_mid);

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

        // 1. 仅有已完成重复项时，不应展示「清除已完成单次项」
        let initial_texts = run_todos(&mut book, &mut daily, vec![]);
        assert!(
            !initial_texts.iter().any(|(t, _)| t == "清除已完成单次项"),
            "仅重复待办完成时不应出现『清除已完成单次项』"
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
