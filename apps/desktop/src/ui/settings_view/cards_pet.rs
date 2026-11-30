//! Pet companion, profile, petpack, action jukebox, and stage display settings cards.

use super::{
    card_divider, date_field_with_validation, fixed_field_label, reset_stage_to_corner,
    responsive_two_cols, setting_control_row, setting_switch_row, settings_card, SettingsBookUi,
    SettingsSyncFlags,
};
use crate::app::petpacks::InstalledPetPackList;
use crate::assist::open_file_or_reveal;
use crate::config::{Activity, EdgeDock, Personality, PetDisplayMode, Settings, SittingAction};
use crate::pet::petpack::{export_manifest_template, user_petpacks_dir};
use crate::ui::settings_studio::collapsible_drawer_header;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    number_stepper, segmented_control, settings_dropdown, sfont, sfont_w, status_pill,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use chrono::NaiveDate;
use eframe::egui::{self, CornerRadius, Stroke, Vec2};

impl SettingsBookUi {
    pub(super) fn body_pet_identity(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        today: NaiveDate,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let age_part = settings.profile.age_summary(today);
            let days_part = settings
                .profile
                .days_at_home(today)
                .map(|d| format!("已陪伴 {d} 天"));
            let summary_note = match (age_part, days_part) {
                (Some(a), Some(d)) => Some(format!("{a} · {d}")),
                (Some(a), None) => Some(a),
                (None, Some(d)) => Some(d),
                (None, None) => None,
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new("基本资料")
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.muted),
                );
                if let Some(note) = &summary_note {
                    status_pill(ui, note, pal.muted, pal.subtle_bg);
                }
            });
            self.render_pet_identity_fields(ui, pal, settings, flags);
        });
    }

    fn render_pet_identity_fields(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        responsive_two_cols(ui, 480.0, |ui, is_left| {
            if is_left {
                ui.horizontal(|ui| {
                    fixed_field_label(ui, "昵称", 60.0, pal);
                    if ui
                        .add_sized(
                            [ui.available_width().max(0.0), 26.0],
                            egui::TextEdit::singleline(&mut settings.profile.name),
                        )
                        .changed()
                    {
                        flags.settings_changed = true;
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    fixed_field_label(ui, "品种与毛色", 80.0, pal);
                    if ui
                        .add_sized(
                            [ui.available_width().max(0.0), 26.0],
                            egui::TextEdit::singleline(&mut settings.profile.breed),
                        )
                        .changed()
                    {
                        flags.settings_changed = true;
                    }
                });
            }
        });

        ui.add_space(4.0);
        responsive_two_cols(ui, 480.0, |ui, is_left| {
            if is_left {
                flags.settings_changed |= date_field_with_validation(
                    ui,
                    "出生日期",
                    66.0,
                    &mut settings.profile.birthday,
                    None,
                    pal,
                );
            } else {
                flags.settings_changed |= date_field_with_validation(
                    ui,
                    "到家日期",
                    66.0,
                    &mut settings.profile.home_date,
                    None,
                    pal,
                );
            }
        });

        card_divider(ui, pal);
        setting_control_row(ui, "当前体重", "", pal, |ui| {
            if number_stepper(
                ui,
                "pet_weight_step",
                &mut settings.profile.weight_kg,
                0.5..=25.0,
                0.1,
                " kg",
                62.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_pet_identity(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        today: NaiveDate,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let title = "基本资料";
        let age_part = settings.profile.age_summary(today);
        let days_part = settings
            .profile
            .days_at_home(today)
            .map(|d| format!("已陪伴 {d} 天"));
        let summary_note = match (age_part, days_part) {
            (Some(a), Some(d)) => Some(format!("{a} · {d}")),
            (Some(a), None) => Some(a),
            (None, Some(d)) => Some(d),
            (None, None) => None,
        };
        settings_card(
            ui,
            pal,
            title,
            summary_note.as_deref().map(|s| (s, pal.muted, pal.subtle_bg)),
            |ui| {
                self.render_pet_identity_fields(ui, pal, settings, flags);
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_personality(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "陪伴性格", None, |ui| {
            let options = Personality::ALL.map(|personality| (personality, personality.label()));
            setting_control_row(
                ui,
                "陪伴性格",
                settings.profile.personality.trait_summary(),
                pal,
                |ui| {
                    flags.settings_changed |= segmented_control(
                        ui,
                        &mut settings.profile.personality,
                        &options,
                        48.0,
                        pal,
                    );
                },
            );
        });
    }

    pub(super) fn body_action_jukebox(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let sleep_act = if settings.show_bed_when_sleeping {
            Activity::BedSleep
        } else {
            Activity::GroundSleep
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("点击立即触发桌宠动作")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !settings.auto_schedule
                        && themed_chip_button(ui, "让桌宠自己活动", false, pal).clicked()
                    {
                        settings.auto_schedule = true;
                        flags.schedule_changed = true;
                        flags.settings_changed = true;
                    }
                });
            });
            ui.label(
                egui::RichText::new("坐着时的动作")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for sa in SittingAction::ALL {
                    if themed_chip_button(ui, sa.short_label(), false, pal).clicked() {
                        flags
                            .extra_commands
                            .push(StageCommand::RequestSittingAction(sa));
                    }
                }
            });

            card_divider(ui, pal);

            ui.label(
                egui::RichText::new("日常动作")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for act in [
                    Activity::FrontSit,
                    Activity::Crouch,
                    Activity::Stroll,
                    Activity::Drink,
                    Activity::Eat,
                    Activity::Play,
                    Activity::Roll,
                    sleep_act,
                ] {
                    if themed_chip_button(ui, act.short_label(), false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::RequestActivity(act));
                    }
                }
                if themed_chip_button(ui, "伸懒腰", false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::RequestStretch);
                }
                if themed_chip_button(ui, "舔爪洗脸", false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::RequestGroom);
                }
                if themed_chip_button(ui, "睡醒后散步", false, pal).clicked() {
                    flags
                        .extra_commands
                        .push(StageCommand::RequestWakeStrollShowcase);
                }
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_action_jukebox(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        collapsible_drawer_header(
            ui,
            "互动动作",
            "点播 14 种桌宠动作",
            &mut self.actions_drawer_open,
            pal,
        );
        if !self.actions_drawer_open {
            return;
        }
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(pal.card_bg)
            .corner_radius(CornerRadius::same(10))
            .stroke(Stroke::new(0.85_f32, pal.border))
            .inner_margin(egui::Margin::symmetric(16, 11))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.body_action_jukebox(ui, pal, settings, flags);
            });
    }

    pub(super) fn body_petpacks(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        self.render_petpacks_inner(ui, pal, settings, flags, true);
    }

    fn render_petpacks_inner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
        show_installed_badge: bool,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let current_dir = settings.active_petpack_dir.trim().to_string();
            let (pack_count, mut pack_opts): (usize, Vec<(String, String)>) = {
                let packs = self.petpacks.refresh_when_visible(ui.ctx());
                let opts = packs
                    .iter()
                    .map(|p| {
                        let val = p
                            .pack_dir
                            .as_ref()
                            .map(|d| d.to_string_lossy().to_string())
                            .unwrap_or_default();
                        (val, p.display_title())
                    })
                    .collect();
                (packs.len().max(1), opts)
            };
            let mut picked_dir = current_dir.clone();
            if pack_opts.is_empty() {
                pack_opts.push((
                    current_dir.clone(),
                    format!("{} · {}", settings.profile.name, settings.profile.breed),
                ));
            } else if !pack_opts.iter().any(|(v, _)| *v == current_dir) {
                let current_dir_name = std::path::Path::new(&current_dir)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase());
                if let Some((matched_dir, _)) = current_dir_name.as_deref().and_then(|name| {
                    pack_opts.iter().find(|(v, _)| {
                        !v.is_empty()
                            && std::path::Path::new(v)
                                .file_name()
                                .is_some_and(|n| n.to_string_lossy().to_lowercase() == name)
                    })
                }) {
                    picked_dir = matched_dir.clone();
                } else {
                    pack_opts.insert(
                        0,
                        (
                            current_dir.clone(),
                            format!("{} · {}", settings.profile.name, settings.profile.breed),
                        ),
                    );
                }
            }

            setting_control_row(ui, "当前角色", "", pal, |ui| {
                let dropdown_w = ui.available_width().clamp(140.0, 240.0);
                if settings_dropdown(
                    ui,
                    "petpack_selector",
                    &mut picked_dir,
                    &pack_opts,
                    dropdown_w,
                    pal,
                ) && (picked_dir != current_dir || self.petpack_loading)
                {
                    flags
                        .extra_commands
                        .push(StageCommand::SwitchPetPack(picked_dir));
                }
            });

            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if show_installed_badge {
                    let pack_badge = format!("已安装 {pack_count} 款");
                    status_pill(ui, &pack_badge, pal.caramel, pal.caramel_soft);
                }
                if themed_chip_button(ui, "打开角色目录", false, pal).clicked() {
                    let d = user_petpacks_dir();
                    let _ = std::fs::create_dir_all(&d);
                    open_file_or_reveal(&d, false);
                }
                if themed_chip_button(ui, "重新扫描", false, pal).clicked() {
                    self.petpacks = InstalledPetPackList::default();
                    let _ = self.petpacks.refresh_when_visible(ui.ctx());
                    self.petpack_notice = "正在重新扫描角色目录…".into();
                }
                if themed_chip_button(ui, "导出角色制作模板", false, pal).clicked() {
                    match export_manifest_template(settings) {
                        Ok(p) => {
                            self.petpack_notice = format!("已导出角色包模板：{}", p.display());
                        }
                        Err(e) => {
                            self.petpack_notice = e;
                        }
                    }
                }
            });
            if !self.petpack_notice.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&self.petpack_notice)
                            .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                            .color(pal.sage),
                    )
                    .wrap(),
                );
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_petpacks(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let pack_count = self.petpacks.refresh_when_visible(ui.ctx()).len().max(1);
        let pack_badge = format!("已安装 {pack_count} 款");
        settings_card(
            ui,
            pal,
            "桌宠角色",
            Some((&pack_badge, pal.caramel, pal.caramel_soft)),
            |ui| {
                self.render_petpacks_inner(ui, pal, settings, flags, false);
            },
        );
    }

    pub(super) fn body_stage_mode_and_scale(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                egui::RichText::new("大小与位置")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.muted),
            );
            self.render_stage_mode_and_scale_controls(ui, pal, settings, flags);
        });
    }

    fn render_stage_mode_and_scale_controls(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let mode = settings.pet_display_mode();
        let current = match mode {
            PetDisplayMode::Office => 2,
            PetDisplayMode::Docked => 3,
            _ => usize::from(settings.compact_mode),
        };
        let mut selected = current;
        setting_control_row(ui, "陪伴方式", "", pal, |ui| {
            let modes = [
                (0, "自由活动"),
                (1, "原地陪伴"),
                (2, "办公模式"),
                (3, "贴在屏幕边缘"),
            ];
            segmented_control(ui, &mut selected, &modes, 66.0, pal);
        });
        if selected != current {
            let target = match selected {
                0 | 1 => {
                    settings.compact_mode = selected == 1;
                    flags.settings_changed = true;
                    PetDisplayMode::Daily
                }
                2 => PetDisplayMode::Office,
                _ => PetDisplayMode::Docked,
            };
            flags
                .extra_commands
                .push(StageCommand::SetPetDisplayMode(target));
        }

        // 按当前陪伴方式条件展示相关子选项，避免无效开关误导用户
        match current {
            0 => {
                if setting_switch_row(
                    ui,
                    "auto_schedule_sw",
                    "让桌宠自己活动",
                    "日常陪伴时，桌宠会自己选择散步、休息等动作",
                    &mut settings.auto_schedule,
                    pal,
                ) {
                    flags.settings_changed = true;
                    flags.schedule_changed = true;
                }
                flags.settings_changed |= setting_switch_row(
                    ui,
                    "show_bed_sleep_sw",
                    "睡觉时显示猫窝",
                    "",
                    &mut settings.show_bed_when_sleeping,
                    pal,
                );
            }
            1 => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("原地陪伴模式下桌宠会乖乖待在固定位置，不自动四处散步。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
                flags.settings_changed |= setting_switch_row(
                    ui,
                    "show_bed_sleep_sw",
                    "睡觉时显示猫窝",
                    "",
                    &mut settings.show_bed_when_sleeping,
                    pal,
                );
            }
            2 => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("办公模式下桌宠会跟随你的键鼠打字一起工作，不自动散步或贴边。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            }
            _ => {
                setting_control_row(ui, "贴边方向", "向内拖或双击桌宠可唤回", pal, |ui| {
                    if settings.edge_dock.is_some()
                        && themed_chip_button(ui, "离开边缘", false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::SetEdgeDock(None));
                    }
                    for edge in EdgeDock::ALL.into_iter().rev() {
                        if themed_chip_button(
                            ui,
                            edge.label(),
                            settings.edge_dock == Some(edge),
                            pal,
                        )
                        .clicked()
                        {
                            flags
                                .extra_commands
                                .push(StageCommand::SetEdgeDock(Some(edge)));
                        }
                    }
                });
            }
        }

        card_divider(ui, pal);
        flags.settings_changed |= self.office_colors.show(ui, pal, settings);

        if current != 2 {
            flags.settings_changed |= setting_switch_row(
                ui,
                "drag_edge_dock_sw",
                "拖到屏幕边缘时自动贴边",
                "向内拖或双击桌宠可唤回",
                &mut settings.auto_edge_dock_on_drag,
                pal,
            );
        }

        card_divider(ui, pal);
        let committed_pct = settings.stage_scale_percent();
        if self.draft_scale_pct == Some(committed_pct) {
            self.draft_scale_pct = None;
        }
        let mut pct = self.draft_scale_pct.unwrap_or(committed_pct);
        setting_control_row(
            ui,
            "桌宠大小",
            "一起缩放桌宠和道具 · 也可在桌宠上用滚轮缩放",
            pal,
            |ui| {
                let changed = number_stepper(
                    ui,
                    "pet_scale",
                    &mut pct,
                    Settings::STAGE_SCALE_RANGE,
                    f64::from(Settings::STAGE_SCALE_STEP),
                    "%",
                    55.0,
                    pal,
                );
                if changed {
                    self.draft_scale_pct = Some(pct);
                    flags
                        .extra_commands
                        .push(StageCommand::SetStageScalePercent(pct));
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                    ui.ctx().request_repaint();
                } else if !ui.input(|input| input.pointer.primary_down()) {
                    self.draft_scale_pct = None;
                }
                for preset in [115, 100, 80] {
                    if themed_chip_button(ui, &format!("{preset}%"), pct == preset, pal)
                        .clicked()
                    {
                        self.draft_scale_pct = Some(preset);
                        flags
                            .extra_commands
                            .push(StageCommand::SetStageScalePercent(preset));
                        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                        ui.ctx().request_repaint();
                    }
                }
            },
        );

        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "topmost_sw",
            "在其他应用上方显示桌宠",
            "",
            &mut settings.topmost,
            pal,
        ) {
            flags.settings_changed = true;
        }

        setting_control_row(ui, "位置", "", pal, |ui| {
            if themed_chip_button(ui, "回到右下角", false, pal).clicked() {
                reset_stage_to_corner(settings, flags);
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_stage_mode_and_scale(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "形态、大小与位置", None, |ui| {
            self.render_stage_mode_and_scale_controls(ui, pal, settings, flags);
        });
    }
}
