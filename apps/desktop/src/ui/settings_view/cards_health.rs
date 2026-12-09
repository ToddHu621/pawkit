//! Health, focus, daily journal, pet care tasks, and food tracker settings cards.

use super::{
    card_divider, date_field_with_validation, fixed_field_label, paint_hourly_water_bars,
    responsive_two_cols, setting_control_row, setting_switch_row, settings_card,
    SettingsBookUi, SettingsSyncFlags,
};
use crate::config::{CareTask, DailyState, Settings};
use crate::ui::i18n::{active_locale, l_loc};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, hhmm_stepper, number_stepper, settings_primary_button, sfont, sfont_w,
    status_pill, themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use chrono::{DateTime, Local};
use eframe::egui::{self, Key, Rect, Sense, Stroke, Vec2};

impl SettingsBookUi {
    pub(super) fn body_hydration(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        daily: &mut DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let goal = settings.water_goal_cups.max(1);
        let pct = ((daily.water_cups as f32 / goal as f32) * 100.0)
            .round()
            .min(999.0) as u32;
        let badge_txt = if loc.is_english() {
            format!(
                "Today {}/{} cups · {} ml ({pct}%)",
                daily.water_cups,
                goal,
                daily.water_cups * settings.water_cup_ml
            )
        } else {
            format!(
                "今天 {}/{} 杯 · {} 毫升 ({pct}%)",
                daily.water_cups,
                goal,
                daily.water_cups * settings.water_cup_ml
            )
        };

        ui.horizontal(|ui| {
            status_pill(ui, &badge_txt, pal.sapphire, pal.sapphire_soft);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if settings_primary_button(
                    ui,
                    l_loc(loc, "+ 记一杯", "+1 Cup"),
                    Some(pal.sapphire),
                    pal,
                )
                .clicked()
                {
                    flags.extra_commands.push(StageCommand::DrinkWater);
                }
            });
        });

        let (p_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
        ui.painter().rect_filled(p_rect, 3.5, pal.sapphire_soft);
        let frac = (daily.water_cups as f32 / goal as f32).clamp(0.0, 1.0);
        if frac > 0.0 {
            ui.painter().rect_filled(
                Rect::from_min_size(
                    p_rect.min,
                    Vec2::new((p_rect.width() * frac).max(7.0), p_rect.height()),
                ),
                3.5,
                pal.sapphire,
            );
        }

        card_divider(ui, pal);
        setting_control_row(ui, l_loc(loc, "每日饮水目标", "Daily Goal"), "", pal, |ui| {
            if number_stepper(
                ui,
                "water_goal_step",
                &mut settings.water_goal_cups,
                1..=24,
                1.0,
                l_loc(loc, " 杯", " cups"),
                68.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        setting_control_row(ui, l_loc(loc, "单杯容量", "Cup Size"), "", pal, |ui| {
            if number_stepper(
                ui,
                "water_ml_step",
                &mut settings.water_cup_ml,
                100..=800,
                50.0,
                " ml",
                74.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        ui.add_enabled_ui(settings.water_enabled, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "提醒间隔", "Reminder Interval"),
                l_loc(loc, "专注和午休时暂停提醒", "Paused during Focus and Lunch"),
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "water_interval_step",
                        &mut settings.water_interval_mins,
                        15..=240,
                        15.0,
                        l_loc(loc, " 分钟", " min"),
                        74.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                },
            );
        });
    }

    pub(super) fn body_sedentary(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.add_enabled_ui(settings.sedentary_enabled, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "久坐阈值", "Sit Limit"),
                l_loc(loc, "专注和午休时暂停提醒", "Paused during Focus and Lunch"),
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "sedentary_mins_step",
                        &mut settings.sedentary_mins,
                        20..=240,
                        10.0,
                        l_loc(loc, " 分钟", " min"),
                        74.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                },
            );
        });
    }

    pub(super) fn body_focus(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let min_unit = l_loc(loc, " 分钟", " min");
        setting_control_row(
            ui,
            l_loc(loc, "专注时长", "Focus Length"),
            l_loc(loc, "专注期间暂停其他提醒", "Pauses other reminders during Focus"),
            pal,
            |ui| {
                if number_stepper(
                    ui,
                    "focus_mins_step",
                    &mut settings.focus_default_mins,
                    5..=120,
                    5.0,
                    min_unit,
                    68.0,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
                for preset in [25u32, 45, 60].into_iter().rev() {
                    if themed_chip_button(
                        ui,
                        &format!("{preset}{min_unit}"),
                        settings.focus_default_mins == preset,
                        pal,
                    )
                    .clicked()
                    {
                        settings.focus_default_mins = preset;
                        flags.settings_changed = true;
                    }
                }
            },
        );
        setting_control_row(ui, l_loc(loc, "休息时长", "Break Length"), "", pal, |ui| {
            flags.settings_changed |= number_stepper(
                ui,
                "focus_break_mins_step",
                &mut settings.focus_break_mins,
                1..=60,
                1.0,
                min_unit,
                68.0,
                pal,
            );
            for preset in [5u32, 10, 15].into_iter().rev() {
                if themed_chip_button(
                    ui,
                    &format!("{preset}{min_unit}"),
                    settings.focus_break_mins == preset,
                    pal,
                )
                .clicked()
                {
                    settings.focus_break_mins = preset;
                    flags.settings_changed = true;
                }
            }
        });
    }

    pub(super) fn body_lunch(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.add_enabled_ui(settings.quiet_lunch_enabled, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "午休时间", "Lunch Window"),
                l_loc(
                    loc,
                    "午休期间暂停饮水与久坐提醒",
                    "Pauses water & stretch reminders during lunch",
                ),
                pal,
                |ui| {
                    if hhmm_stepper(
                        ui,
                        "lunch_end_step",
                        &mut settings.quiet_lunch_end,
                        15,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(l_loc(loc, "至", "to"))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    if hhmm_stepper(
                        ui,
                        "lunch_start_step",
                        &mut settings.quiet_lunch_start,
                        15,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                },
            );
        });
    }

    pub(super) fn body_food_tracker(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        today: chrono::NaiveDate,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let today_str = today.format("%Y-%m-%d").to_string();
        let (rem_g, rem_d) = settings.food.remaining_grams_and_days(today);
        let warn = settings.food.needs_restock(today);
        let badge_txt = if loc.is_english() {
            format!("~{rem_g} g left · {rem_d} days")
        } else {
            format!("约剩 {rem_g} g · 够吃 {rem_d} 天")
        };

        status_pill(
            ui,
            &badge_txt,
            if warn { pal.coral } else { pal.sage },
            if warn { pal.coral_soft } else { pal.sage_soft },
        );
        ui.add_space(4.0);

        responsive_two_cols(ui, 480.0, |ui, is_left| {
            if is_left {
                ui.horizontal(|ui| {
                    fixed_field_label(ui, l_loc(loc, "主粮品牌", "Brand"), 64.0, pal);
                    if ui
                        .add_sized(
                            [ui.available_width().max(90.0), 26.0],
                            egui::TextEdit::singleline(&mut settings.food.brand_note),
                        )
                        .changed()
                    {
                        flags.settings_changed = true;
                    }
                });
            } else {
                flags.settings_changed |= date_field_with_validation(
                    ui,
                    l_loc(loc, "开袋日期", "Opened"),
                    64.0,
                    &mut settings.food.opened_date,
                    Some((l_loc(loc, "今天新拆", "Today"), &today_str)),
                    pal,
                );
            }
        });

        ui.add_space(4.0);
        setting_control_row(ui, l_loc(loc, "一袋有多重", "Bag Weight"), "", pal, |ui| {
            if number_stepper(
                ui,
                "food_bag_step",
                &mut settings.food.bag_grams,
                200..=25_000,
                200.0,
                " g",
                82.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        setting_control_row(ui, l_loc(loc, "每天吃多少", "Daily Intake"), "", pal, |ui| {
            if number_stepper(
                ui,
                "food_daily_step",
                &mut settings.food.daily_grams,
                10..=500,
                5.0,
                l_loc(loc, " g/天", " g/day"),
                82.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        ui.add_enabled_ui(settings.food.enabled, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "提前提醒天数", "Low-Stock Alert"),
                l_loc(loc, "剩余不足该天数时提示补货", "Warn when supply drops below this many days"),
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "food_warn_days_step",
                        &mut settings.food.warn_days_left,
                        1..=30,
                        1.0,
                        l_loc(loc, " 天", " days"),
                        82.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                },
            );
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_hydration(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        daily: &DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let goal = settings.water_goal_cups.max(1);
        let pct = ((daily.water_cups as f32 / goal as f32) * 100.0)
            .round()
            .min(999.0) as u32;
        let badge_txt = if loc.is_english() {
            format!(
                "Today {}/{} cups · {} ml ({pct}%)",
                daily.water_cups,
                goal,
                daily.water_cups * settings.water_cup_ml
            )
        } else {
            format!(
                "今天 {}/{} 杯 · {} 毫升 ({pct}%)",
                daily.water_cups,
                goal,
                daily.water_cups * settings.water_cup_ml
            )
        };
        settings_card(
            ui,
            pal,
            l_loc(loc, "饮水", "Hydration"),
            Some((&badge_txt, pal.sapphire, pal.sapphire_soft)),
            |ui| {
                let (p_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
                ui.painter().rect_filled(p_rect, 3.5, pal.sapphire_soft);
                let frac = (daily.water_cups as f32 / goal as f32).clamp(0.0, 1.0);
                if frac > 0.0 {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            p_rect.min,
                            Vec2::new((p_rect.width() * frac).max(7.0), p_rect.height()),
                        ),
                        3.5,
                        pal.sapphire,
                    );
                }

                ui.add_space(3.0);
                if setting_switch_row(
                    ui,
                    "water_enable_sw",
                    l_loc(loc, "定时提醒喝水", "Water reminders"),
                    l_loc(loc, "专注和午休时暂停提醒", "Paused during Focus and Lunch"),
                    &mut settings.water_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }

                card_divider(ui, pal);
                setting_control_row(ui, l_loc(loc, "每日饮水目标", "Daily Goal"), "", pal, |ui| {
                    if number_stepper(
                        ui,
                        "water_goal_step",
                        &mut settings.water_goal_cups,
                        1..=24,
                        1.0,
                        l_loc(loc, " 杯", " cups"),
                        68.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                });
                setting_control_row(ui, l_loc(loc, "单杯容量", "Cup Size"), "", pal, |ui| {
                    if number_stepper(
                        ui,
                        "water_ml_step",
                        &mut settings.water_cup_ml,
                        100..=800,
                        50.0,
                        " ml",
                        74.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                });
                ui.add_enabled_ui(settings.water_enabled, |ui| {
                    setting_control_row(
                        ui,
                        l_loc(loc, "提醒间隔", "Reminder Interval"),
                        "",
                        pal,
                        |ui| {
                            if number_stepper(
                                ui,
                                "water_interval_step",
                                &mut settings.water_interval_mins,
                                15..=240,
                                15.0,
                                l_loc(loc, " 分钟", " min"),
                                74.0,
                                pal,
                            ) {
                                flags.settings_changed = true;
                            }
                        },
                    );
                });

                card_divider(ui, pal);
                ui.horizontal_wrapped(|ui| {
                    if settings_primary_button(
                        ui,
                        l_loc(loc, "+ 记一杯", "+1 Cup"),
                        Some(pal.sapphire),
                        pal,
                    )
                    .clicked()
                    {
                        flags.extra_commands.push(StageCommand::DrinkWater);
                    }
                });
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_sedentary(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        settings_card(
            ui,
            pal,
            l_loc(loc, "久坐提醒", "Stretch Reminder"),
            None,
            |ui| {
                if setting_switch_row(
                    ui,
                    "sedentary_sw",
                    l_loc(loc, "久坐时提醒起身", "Remind to stretch"),
                    l_loc(loc, "专注和午休时暂停提醒", "Paused during Focus and Lunch"),
                    &mut settings.sedentary_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
                ui.add_enabled_ui(settings.sedentary_enabled, |ui| {
                    setting_control_row(ui, l_loc(loc, "久坐阈值", "Sit Limit"), "", pal, |ui| {
                        if number_stepper(
                            ui,
                            "sedentary_mins_step",
                            &mut settings.sedentary_mins,
                            20..=240,
                            10.0,
                            l_loc(loc, " 分钟", " min"),
                            74.0,
                            pal,
                        ) {
                            flags.settings_changed = true;
                        }
                    });
                });
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_focus(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let min_unit = l_loc(loc, " 分钟", " min");
        settings_card(
            ui,
            pal,
            l_loc(loc, "专注计时", "Focus Timer"),
            None,
            |ui| {
                setting_control_row(
                    ui,
                    l_loc(loc, "专注时长", "Focus Length"),
                    l_loc(loc, "专注期间暂停其他提醒", "Pauses other reminders during Focus"),
                    pal,
                    |ui| {
                        if number_stepper(
                            ui,
                            "focus_mins_step",
                            &mut settings.focus_default_mins,
                            5..=120,
                            5.0,
                            min_unit,
                            68.0,
                            pal,
                        ) {
                            flags.settings_changed = true;
                        }
                        for preset in [25u32, 45, 60].into_iter().rev() {
                            if themed_chip_button(
                                ui,
                                &format!("{preset}{min_unit}"),
                                settings.focus_default_mins == preset,
                                pal,
                            )
                            .clicked()
                            {
                                settings.focus_default_mins = preset;
                                flags.settings_changed = true;
                            }
                        }
                    },
                );
                setting_control_row(ui, l_loc(loc, "休息时长", "Break Length"), "", pal, |ui| {
                    flags.settings_changed |= number_stepper(
                        ui,
                        "focus_break_mins_step",
                        &mut settings.focus_break_mins,
                        1..=60,
                        1.0,
                        min_unit,
                        68.0,
                        pal,
                    );
                    for preset in [5u32, 10, 15].into_iter().rev() {
                        if themed_chip_button(
                            ui,
                            &format!("{preset}{min_unit}"),
                            settings.focus_break_mins == preset,
                            pal,
                        )
                        .clicked()
                        {
                            settings.focus_break_mins = preset;
                            flags.settings_changed = true;
                        }
                    }
                });
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_lunch(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "午休时段", "Lunch Quiet Hours"), None, |ui| {
            if setting_switch_row(
                ui,
                "lunch_quiet_sw",
                l_loc(loc, "午休时暂停提醒", "Pause during lunch"),
                l_loc(
                    loc,
                    "午休期间暂停饮水与久坐提醒",
                    "Pauses water & stretch reminders during lunch",
                ),
                &mut settings.quiet_lunch_enabled,
                pal,
            ) {
                flags.settings_changed = true;
            }
            ui.add_enabled_ui(settings.quiet_lunch_enabled, |ui| {
                setting_control_row(ui, l_loc(loc, "午休时间", "Lunch Window"), "", pal, |ui| {
                    if hhmm_stepper(
                        ui,
                        "lunch_end_step",
                        &mut settings.quiet_lunch_end,
                        15,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(l_loc(loc, "至", "to"))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    if hhmm_stepper(
                        ui,
                        "lunch_start_step",
                        &mut settings.quiet_lunch_start,
                        15,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                });
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_share_journal(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &Settings,
        daily: &DailyState,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "今天的记录", "Today's Summary"), None, |ui| {
            let totals = if loc.is_english() {
                [
                    ("Water", format!("{} cups", daily.water_cups)),
                    ("Stretches", format!("{}", daily.stretch_breaks)),
                    ("Focus", format!("{} min", daily.focus_minutes)),
                    ("Pets", format!("{}", daily.pet_strokes)),
                ]
            } else {
                [
                    ("饮水", format!("{} 杯", daily.water_cups)),
                    ("起身活动", format!("{} 次", daily.stretch_breaks)),
                    ("专注", format!("{} 分钟", daily.focus_minutes)),
                    ("摸摸", format!("{} 次", daily.pet_strokes)),
                ]
            };
            ui.columns(4, |columns| {
                for (column, (label, value)) in columns.iter_mut().zip(totals) {
                    column.spacing_mut().item_spacing.y = 4.0;
                    column.label(
                        egui::RichText::new(label)
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    column.label(
                        egui::RichText::new(value)
                            .font(sfont(TypeRole::Numeral))
                            .color(pal.text),
                    );
                }
            });
            card_divider(ui, pal);
            ui.label(
                egui::RichText::new(l_loc(loc, "每小时喝了多少水", "Hourly Water Intake"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            paint_hourly_water_bars(ui, &daily.water_hours, settings.water_cup_ml, pal);
        });

        ui.add_space(16.0);
        settings_card(ui, pal, l_loc(loc, "分享记录", "Share Summary"), None, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "今天的记录图片", "Daily Summary Image"),
                l_loc(loc, "生成后可直接粘贴到聊天里", "Generate an image ready to paste into chat"),
                pal,
                |ui| {
                    if themed_chip_button(ui, l_loc(loc, "生成分享图片", "Create Image"), false, pal)
                        .clicked()
                    {
                        flags.extra_commands.push(StageCommand::GenerateShareCard);
                    }
                },
            );
        });
    }

    pub(super) fn body_care_tasks(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let today_date = now.date_naive();
        let due_cnt = settings
            .care_tasks
            .iter()
            .filter(|t| t.is_due_soon(today_date))
            .count();
        let badge = if due_cnt > 0 {
            let txt = if loc.is_english() {
                format!("{due_cnt} due or overdue")
            } else {
                format!("{due_cnt} 项快到期或已到期")
            };
            (txt, pal.coral, pal.coral_soft)
        } else {
            (
                l_loc(loc, "暂无到期项目", "All caught up").to_string(),
                pal.sage,
                pal.sage_soft,
            )
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            status_pill(ui, &badge.0, badge.1, badge.2);
            self.render_care_tasks_inner(ui, pal, now, settings, flags);
        });
    }

    fn render_care_tasks_inner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let today_date = now.date_naive();
        let today_str = now.format("%Y-%m-%d").to_string();
        let mut del_idx: Option<usize> = None;
        for (idx, task) in settings.care_tasks.iter_mut().enumerate() {
            let rem = task.days_remaining(today_date);
            let warn = task.enabled && rem <= 2;
            let status_txt = if !task.enabled {
                l_loc(loc, "已暂停", "Paused").into()
            } else if rem < 0 {
                if loc.is_english() {
                    format!("{}d overdue", -rem)
                } else {
                    format!("超期 {} 天", -rem)
                }
            } else if rem == 0 {
                l_loc(loc, "今天到期", "Due today").into()
            } else if loc.is_english() {
                format!("In {rem}d")
            } else {
                format!("剩 {} 天", rem)
            };
            let (s_fg, s_bg) = if !task.enabled {
                (pal.muted, pal.control_bg)
            } else if warn {
                (pal.coral, pal.card_bg)
            } else {
                (pal.sage, pal.sage_soft)
            };

            // 双行自适应布局，确保 820px 窄窗也绝不发生水平裁切
            egui::Frame::NONE
                .fill(if warn { pal.coral_soft } else { pal.subtle_bg })
                .corner_radius(10.0)
                .stroke(Stroke::new(
                    0.85_f32,
                    if warn {
                        pal.coral.gamma_multiply(0.5)
                    } else {
                        pal.divider
                    },
                ))
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if animated_switch(
                            ui,
                            ("care_sw", &task.id, idx),
                            &mut task.enabled,
                            pal.sage,
                            pal,
                        ) {
                            flags.settings_changed = true;
                        }
                        if ui
                            .add_sized(
                                [136.0, 24.0],
                                egui::TextEdit::singleline(&mut task.title),
                            )
                            .changed()
                        {
                            flags.settings_changed = true;
                        }
                        status_pill(ui, &status_txt, s_fg, s_bg);
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                let del_key = format!("care-del-{}", task.id);
                                if self.confirm_danger_chip(
                                    ui,
                                    &del_key,
                                    "×",
                                    l_loc(loc, "确认删？", "Delete?"),
                                    pal,
                                ) {
                                    del_idx = Some(idx);
                                }
                                if themed_chip_button(
                                    ui,
                                    l_loc(loc, "今日已做 ✓", "Done Today ✓"),
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    task.mark_done(&today_str);
                                    flags.settings_changed = true;
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            egui::RichText::new(l_loc(loc, "提醒周期", "Repeat Every"))
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        );
                        if number_stepper(
                            ui,
                            ("care_cycle_step", &task.id, idx),
                            &mut task.cycle_days,
                            1..=730,
                            1.0,
                            l_loc(loc, " 天", " d"),
                            66.0,
                            pal,
                        ) {
                            flags.settings_changed = true;
                        }
                        flags.settings_changed |= date_field_with_validation(
                            ui,
                            l_loc(loc, "上次完成", "Done on"),
                            58.0,
                            &mut task.last_done,
                            Some((l_loc(loc, "今天", "Today"), &today_str)),
                            pal,
                        );
                    });
                });
            ui.add_space(5.0);
        }
        if let Some(i) = del_idx {
            settings.care_tasks.remove(i);
            flags.settings_changed = true;
        }

        card_divider(ui, pal);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let add_resp = ui.add_sized(
                [196.0, 27.0],
                egui::TextEdit::singleline(&mut self.new_care_title)
                    .hint_text(l_loc(loc, "例如：洗猫窝", "e.g., Wash pet bed")),
            );
            let enter_add = !ui.ctx().viewport(|v| v.ime_owns_keys)
                && add_resp.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            let _ = number_stepper(
                ui,
                "new_care_days_step",
                &mut self.new_care_days,
                1..=730,
                7.0,
                l_loc(loc, " 天", " d"),
                66.0,
                pal,
            );
            if (settings_primary_button(ui, l_loc(loc, "添加护理", "Add Task"), None, pal).clicked()
                || enter_add)
                && !self.new_care_title.trim().is_empty()
            {
                settings.care_tasks.push(CareTask {
                    id: format!("custom_{}", now.timestamp_millis()),
                    title: self.new_care_title.trim().to_string(),
                    cycle_days: self.new_care_days,
                    last_done: today_str.clone(),
                    enabled: true,
                });
                self.new_care_title.clear();
                flags.settings_changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(l_loc(loc, "常见护理", "Presets"))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
            for (tpl_name, tpl_days) in [
                (l_loc(loc, "洗猫窝晒太阳", "Wash pet bed"), 14u32),
                (l_loc(loc, "喂化毛膏", "Hairball gel"), 3),
                (l_loc(loc, "刷牙洁齿", "Brush teeth"), 7),
                (l_loc(loc, "擦眼周泪痕", "Wipe eye stains"), 2),
            ] {
                if themed_chip_button(ui, &format!("+ {tpl_name}"), false, pal).clicked() {
                    settings.care_tasks.push(CareTask {
                        id: format!("tpl_{}_{}", tpl_days, now.timestamp_millis()),
                        title: tpl_name.to_string(),
                        cycle_days: tpl_days,
                        last_done: today_str.clone(),
                        enabled: true,
                    });
                    flags.settings_changed = true;
                }
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_care_tasks(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let today_date = now.date_naive();
        let due_cnt = settings
            .care_tasks
            .iter()
            .filter(|t| t.is_due_soon(today_date))
            .count();
        let badge = if due_cnt > 0 {
            let txt = if loc.is_english() {
                format!("{due_cnt} due or overdue")
            } else {
                format!("{due_cnt} 项快到期或已到期")
            };
            (txt, pal.coral, pal.coral_soft)
        } else {
            (
                l_loc(loc, "暂无到期项目", "All caught up").to_string(),
                pal.sage,
                pal.sage_soft,
            )
        };

        settings_card(
            ui,
            pal,
            l_loc(loc, "护理提醒", "Pet Care"),
            Some((&badge.0, badge.1, badge.2)),
            |ui| {
                self.render_care_tasks_inner(ui, pal, now, settings, flags);
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_food_tracker(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let today_date = now.date_naive();
        let today_str = now.format("%Y-%m-%d").to_string();
        let (rem_g, rem_d) = settings.food.remaining_grams_and_days(today_date);
        let warn = settings.food.needs_restock(today_date);
        let badge_txt = if loc.is_english() {
            format!("~{rem_g} g left · {rem_d} days")
        } else {
            format!("约剩 {rem_g} g · 够吃 {rem_d} 天")
        };

        settings_card(
            ui,
            pal,
            l_loc(loc, "口粮", "Pet Food"),
            Some((
                &badge_txt,
                if warn { pal.coral } else { pal.sage },
                if warn { pal.coral_soft } else { pal.sage_soft },
            )),
            |ui| {
                if setting_switch_row(
                    ui,
                    "food_warn_sw",
                    l_loc(loc, "口粮不足时提醒", "Low-food reminder"),
                    l_loc(loc, "剩余不足 7 天时提示补货", "Remind to restock when under 7 days left"),
                    &mut settings.food.enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }

                card_divider(ui, pal);
                responsive_two_cols(ui, 480.0, |ui, is_left| {
                    if is_left {
                        ui.horizontal(|ui| {
                            fixed_field_label(ui, l_loc(loc, "主粮品牌", "Brand"), 64.0, pal);
                            if ui
                                .add_sized(
                                    [ui.available_width().max(90.0), 26.0],
                                    egui::TextEdit::singleline(&mut settings.food.brand_note),
                                )
                                .changed()
                            {
                                flags.settings_changed = true;
                            }
                        });
                    } else {
                        flags.settings_changed |= date_field_with_validation(
                            ui,
                            l_loc(loc, "开袋日期", "Opened"),
                            64.0,
                            &mut settings.food.opened_date,
                            Some((l_loc(loc, "今天新拆", "Today"), &today_str)),
                            pal,
                        );
                    }
                });

                ui.add_space(4.0);
                setting_control_row(ui, l_loc(loc, "一袋有多重", "Bag Weight"), "", pal, |ui| {
                    if number_stepper(
                        ui,
                        "food_bag_step",
                        &mut settings.food.bag_grams,
                        200..=25_000,
                        200.0,
                        " g",
                        82.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                });
                setting_control_row(ui, l_loc(loc, "每天吃多少", "Daily Intake"), "", pal, |ui| {
                    if number_stepper(
                        ui,
                        "food_daily_step",
                        &mut settings.food.daily_grams,
                        10..=500,
                        5.0,
                        l_loc(loc, " g/天", " g/day"),
                        82.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                });
            },
        );
    }
}
