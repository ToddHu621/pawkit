//! Pet companion, profile, petpack, action jukebox, and stage display settings cards.

use super::{
    card_divider, date_field_with_validation, fixed_field_label, reset_stage_to_corner,
    responsive_two_cols, setting_control_row, setting_switch_row, settings_card, SettingsBookUi,
    SettingsSyncFlags,
};
use crate::app::petpacks::{
    is_removable_user_petpack, remove_user_petpack, InstalledPetPackList, PetPackDownloadOutcome,
    PetPackDownloadProgress, RemotePetPackEntry, OFFICIAL_DOWNLOADABLE_PETPACKS,
};
use crate::assist::open_file_or_reveal;
use crate::config::{Activity, EdgeDock, Personality, PetDisplayMode, Settings, SittingAction};
use crate::pet::petpack::{export_manifest_template, user_petpacks_dir};
use super::widgets::collapsible_drawer_header;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    number_stepper, segmented_control, settings_dropdown, sfont, sfont_w, status_pill,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use chrono::NaiveDate;
use eframe::egui::{self, CornerRadius, Stroke, Vec2};

struct InstalledOfficialMatch {
    pack_dir: std::path::PathBuf,
    dir_str: String,
    removable: bool,
}

fn is_active_petpack_dir(current_dir: &str, candidate_dir: &std::path::Path) -> bool {
    if current_dir.is_empty() {
        return false;
    }
    let current_path = std::path::Path::new(current_dir);
    if current_path == candidate_dir
        || current_dir.eq_ignore_ascii_case(&candidate_dir.to_string_lossy())
    {
        return true;
    }
    match (
        current_path.file_name().and_then(|n| n.to_str()),
        candidate_dir.file_name().and_then(|n| n.to_str()),
    ) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

pub(super) fn current_petpack_breed(settings: &Settings) -> &str {
    let dir = settings.active_petpack_dir.trim();
    let id = if dir.is_empty() {
        "jinbao-ragdoll"
    } else {
        std::path::Path::new(dir)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("")
    };
    pawkit_pet::petpack::petpack_breed_label(id, &settings.profile)
}

fn pet_age_summary(
    loc: AppLocale,
    profile: &pawkit_core::pet_types::PetProfile,
    today: NaiveDate,
) -> Option<String> {
    if !loc.is_english() {
        return profile.age_summary(today);
    }
    let b = NaiveDate::parse_from_str(profile.birthday.trim(), "%Y-%m-%d").ok()?;
    if b > today {
        return None;
    }
    let total_days = (today - b).num_days();
    let months = (total_days / 30).max(0);
    let years = months / 12;
    let rem_months = months % 12;
    if years > 0 && rem_months > 0 {
        Some(format!("{years}y {rem_months}m"))
    } else if years > 0 {
        Some(format!("{years} yr"))
    } else if months > 0 {
        Some(format!("{months} mo"))
    } else {
        Some(format!("{} d", total_days.max(1)))
    }
}

fn personality_label(loc: AppLocale, p: Personality) -> &'static str {
    if !loc.is_english() {
        return p.label();
    }
    match p {
        Personality::Gentle => "Gentle",
        Personality::Clingy => "Clingy",
        Personality::Aloof => "Aloof",
        Personality::Playful => "Playful",
    }
}

fn personality_trait_summary(loc: AppLocale, p: Personality) -> &'static str {
    if !loc.is_english() {
        return p.trait_summary();
    }
    match p {
        Personality::Gentle => "Mostly sits calmly and naps softly without distracting",
        Personality::Clingy => "Loves nuzzling and wagging toward you with lively responses",
        Personality::Aloof => "Prefers lounging alone with occasional slow blinks",
        Personality::Playful => "More active strolling, batting yarn, and rolling over",
    }
}

fn sitting_action_label(loc: AppLocale, sa: SittingAction) -> &'static str {
    if !loc.is_english() {
        return sa.short_label();
    }
    match sa {
        SittingAction::PetHead => "Nuzzle",
        SittingAction::Blink => "Slow Blink",
        SittingAction::HeadTilt => "Head Tilt",
        SittingAction::RaisePaw => "Wave Paw",
    }
}

fn activity_label(loc: AppLocale, act: Activity) -> &'static str {
    if !loc.is_english() {
        return act.short_label();
    }
    match act {
        Activity::BedSleep => "Bed Nap",
        Activity::Eat => "Eat",
        Activity::Play => "Play Yarn",
        Activity::Roll => "Roll Over",
        Activity::Crouch => "Loaf",
        Activity::GroundSleep => "Floor Nap",
        Activity::FrontSit => "Sit",
        Activity::Stroll => "Stroll",
        Activity::Drink => "Drink",
    }
}

fn edge_dock_label(loc: AppLocale, edge: EdgeDock) -> &'static str {
    if !loc.is_english() {
        return edge.label();
    }
    match edge {
        EdgeDock::Left => "Left Edge",
        EdgeDock::Right => "Right Edge",
        EdgeDock::Bottom => "Taskbar",
    }
}

fn official_petpack_display(
    loc: AppLocale,
    entry: &RemotePetPackEntry,
) -> (&'static str, &'static str, &'static str) {
    if !loc.is_english() {
        return (entry.name, entry.breed, entry.description);
    }
    match entry.id {
        "siamese-seal-point" => (
            "Siamese",
            "Cream Seal-Point Shorthair",
            "Cream coat, seal points, blue-gray eyes; includes daily, office & edge assets",
        ),
        "shiba-light-tan" => (
            "Shiba Inu",
            "Light Tan Shiba",
            "Light tan Shiba with daily moves, custom office desk & edge peek",
        ),
        _ => (entry.name, entry.breed, entry.description),
    }
}

fn render_official_petpack_info(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    entry: &RemotePetPackEntry,
    show_size_tag: bool,
    size_tag: &str,
) {
    let loc = active_locale(ui.ctx());
    let (name, breed, description) = official_petpack_display(loc, entry);
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
        ui.label(
            egui::RichText::new(name)
                .font(sfont_w(TypeRole::Body, Weight::Medium))
                .color(pal.text),
        );
        ui.label(
            egui::RichText::new(format!("· {breed}"))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        if show_size_tag {
            status_pill(ui, size_tag, pal.muted, pal.subtle_bg);
        }
    });
    ui.add(
        egui::Label::new(
            egui::RichText::new(description)
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        )
        .wrap(),
    );
}

impl SettingsBookUi {
    pub(super) fn body_pet_identity(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        today: NaiveDate,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let age_part = pet_age_summary(loc, &settings.profile, today);
            let days_part = settings.profile.days_at_home(today).map(|d| {
                if loc.is_english() {
                    format!("{d} days together")
                } else {
                    format!("已陪伴 {d} 天")
                }
            });
            let summary_note = match (age_part, days_part) {
                (Some(a), Some(d)) => Some(format!("{a} · {d}")),
                (Some(a), None) => Some(a),
                (None, Some(d)) => Some(d),
                (None, None) => None,
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new(l_loc(loc, "基本资料", "Basic Info"))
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
        let loc = active_locale(ui.ctx());
        responsive_two_cols(ui, 480.0, |ui, is_left| {
            if is_left {
                ui.horizontal(|ui| {
                    fixed_field_label(ui, l_loc(loc, "昵称", "Name"), 60.0, pal);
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
                    fixed_field_label(ui, l_loc(loc, "品种与毛色", "Breed"), 80.0, pal);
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
                    l_loc(loc, "出生日期", "Birthday"),
                    66.0,
                    &mut settings.profile.birthday,
                    None,
                    pal,
                );
            } else {
                flags.settings_changed |= date_field_with_validation(
                    ui,
                    l_loc(loc, "到家日期", "Adopted"),
                    66.0,
                    &mut settings.profile.home_date,
                    None,
                    pal,
                );
            }
        });

        card_divider(ui, pal);
        setting_control_row(ui, l_loc(loc, "当前体重", "Weight"), "", pal, |ui| {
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
        let loc = active_locale(ui.ctx());
        let title = l_loc(loc, "基本资料", "Basic Info");
        let age_part = pet_age_summary(loc, &settings.profile, today);
        let days_part = settings.profile.days_at_home(today).map(|d| {
            if loc.is_english() {
                format!("{d} days together")
            } else {
                format!("已陪伴 {d} 天")
            }
        });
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "陪伴性格", "Personality"), None, |ui| {
            let options =
                Personality::ALL.map(|personality| (personality, personality_label(loc, personality)));
            setting_control_row(
                ui,
                l_loc(loc, "陪伴性格", "Personality"),
                personality_trait_summary(loc, settings.profile.personality),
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
        let loc = active_locale(ui.ctx());
        let sleep_act = if settings.show_bed_when_sleeping {
            Activity::BedSleep
        } else {
            Activity::GroundSleep
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "点击立即触发桌宠动作",
                        "Click to trigger a pet action",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !settings.auto_schedule
                        && themed_chip_button(
                            ui,
                            l_loc(loc, "让桌宠自己活动", "Auto-Roam"),
                            false,
                            pal,
                        )
                        .clicked()
                    {
                        settings.auto_schedule = true;
                        flags.schedule_changed = true;
                        flags.settings_changed = true;
                    }
                });
            });
            ui.label(
                egui::RichText::new(l_loc(loc, "坐着时的动作", "Sitting Actions"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for sa in SittingAction::ALL {
                    if themed_chip_button(ui, sitting_action_label(loc, sa), false, pal).clicked() {
                        flags
                            .extra_commands
                            .push(StageCommand::RequestSittingAction(sa));
                    }
                }
            });

            card_divider(ui, pal);

            ui.label(
                egui::RichText::new(l_loc(loc, "日常动作", "Daily Actions"))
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
                    if themed_chip_button(ui, activity_label(loc, act), false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::RequestActivity(act));
                    }
                }
                if themed_chip_button(ui, l_loc(loc, "伸懒腰", "Stretch"), false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::RequestStretch);
                }
                if themed_chip_button(ui, l_loc(loc, "舔爪洗脸", "Groom"), false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::RequestGroom);
                }
                if themed_chip_button(ui, l_loc(loc, "睡醒后散步", "Wake & Stroll"), false, pal)
                    .clicked()
                {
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
        let loc = active_locale(ui.ctx());
        collapsible_drawer_header(
            ui,
            l_loc(loc, "互动动作", "Actions"),
            l_loc(loc, "点播 14 种桌宠动作", "Trigger 14 pet animations"),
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
        let loc = active_locale(ui.ctx());
        if let Some(outcome) = self.petpack_downloader.poll(ui.ctx()) {
            match outcome {
                PetPackDownloadOutcome::Ok { name, .. } => {
                    self.petpacks = InstalledPetPackList::default();
                    let _ = self.petpacks.refresh_when_visible(ui.ctx());
                    self.petpack_notice = if loc.is_english() {
                        format!("Installed \"{name}\". Switch to it above.")
                    } else {
                        format!("已下载并安装「{name}」，可在上方切换使用~")
                    };
                }
                PetPackDownloadOutcome::Err { name, error, .. } => {
                    self.petpack_notice = if loc.is_english() {
                        format!("Failed to download \"{name}\": {error}")
                    } else {
                        format!("下载「{name}」失败：{error}")
                    };
                }
            }
        }

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let current_dir = settings.active_petpack_dir.trim().to_string();
            let (pack_count, mut pack_opts, official_matches): (
                usize,
                Vec<(String, String)>,
                Vec<Option<InstalledOfficialMatch>>,
            ) = {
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
                let matches = OFFICIAL_DOWNLOADABLE_PETPACKS
                    .iter()
                    .map(|entry| {
                        packs.iter().find_map(|p| {
                            let dir = p.pack_dir.as_ref()?;
                            let id_matches =
                                p.manifest.id.trim().eq_ignore_ascii_case(entry.id);
                            let dir_matches = dir
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case(entry.dir_name));
                            if id_matches || dir_matches {
                                Some(InstalledOfficialMatch {
                                    dir_str: dir.to_string_lossy().to_string(),
                                    removable: is_removable_user_petpack(dir),
                                    pack_dir: dir.clone(),
                                })
                            } else {
                                None
                            }
                        })
                    })
                    .collect();
                (packs.len().max(1), opts, matches)
            };
            let mut picked_dir = current_dir.clone();
            if pack_opts.is_empty() {
                pack_opts.push((
                    current_dir.clone(),
                    current_petpack_breed(settings).to_owned(),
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
                            current_petpack_breed(settings).to_owned(),
                        ),
                    );
                }
            }

            setting_control_row(ui, l_loc(loc, "当前角色", "Active Pet"), "", pal, |ui| {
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
                    let pack_badge = if loc.is_english() {
                        format!("{pack_count} installed")
                    } else {
                        format!("已安装 {pack_count} 款")
                    };
                    status_pill(ui, &pack_badge, pal.caramel, pal.caramel_soft);
                }
                if themed_chip_button(ui, l_loc(loc, "打开角色目录", "Open Folder"), false, pal)
                    .clicked()
                {
                    let d = user_petpacks_dir();
                    let _ = std::fs::create_dir_all(&d);
                    open_file_or_reveal(&d, false);
                }
                if themed_chip_button(ui, l_loc(loc, "重新扫描", "Rescan"), false, pal).clicked() {
                    self.petpacks = InstalledPetPackList::default();
                    let _ = self.petpacks.refresh_when_visible(ui.ctx());
                    self.petpack_notice =
                        l_loc(loc, "正在重新扫描角色目录…", "Rescanning pet packs…").into();
                }
                if themed_chip_button(
                    ui,
                    l_loc(loc, "导出角色制作模板", "Export Template"),
                    false,
                    pal,
                )
                .clicked()
                {
                    match export_manifest_template(settings) {
                        Ok(p) => {
                            self.petpack_notice = if loc.is_english() {
                                format!("Template exported: {}", p.display())
                            } else {
                                format!("已导出角色包模板：{}", p.display())
                            };
                        }
                        Err(e) => {
                            self.petpack_notice = e;
                        }
                    }
                }
            });
            if !self.petpack_notice.is_empty() {
                let notice_color = if self.petpack_notice.contains("失败")
                    || self.petpack_notice.contains("Failed")
                {
                    pal.coral
                } else {
                    pal.sage
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&self.petpack_notice)
                            .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                            .color(notice_color),
                    )
                    .wrap(),
                );
            }

            card_divider(ui, pal);
            ui.label(
                egui::RichText::new(l_loc(
                    loc,
                    "官方扩展角色（按需下载）",
                    "Official Pet Packs (On-Demand)",
                ))
                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                .color(pal.text),
            );
            for (entry, installed) in OFFICIAL_DOWNLOADABLE_PETPACKS
                .iter()
                .zip(official_matches)
            {
                self.render_official_petpack_row(
                    ui,
                    pal,
                    entry,
                    installed.as_ref(),
                    &current_dir,
                    flags,
                );
            }
        });
    }

    fn render_official_petpack_row(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        entry: &'static RemotePetPackEntry,
        installed: Option<&InstalledOfficialMatch>,
        current_dir: &str,
        flags: &mut SettingsSyncFlags,
    ) {
        let size_tag = format!("{:.1} MB", entry.size_bytes as f64 / 1_048_576.0);

        ui.push_id(("official_petpack", entry.id), |ui| {
            egui::Frame::NONE
                .fill(pal.card_bg)
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(0.85_f32, pal.border))
                .inner_margin(egui::Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    let row_w = ui.available_width().max(120.0);
                    ui.set_width(row_w);
                    if row_w < 360.0 {
                        ui.vertical(|ui| {
                            render_official_petpack_info(
                                ui,
                                pal,
                                entry,
                                installed.is_none(),
                                &size_tag,
                            );
                            ui.add_space(4.0);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    self.render_official_petpack_actions(
                                        ui,
                                        pal,
                                        entry,
                                        installed,
                                        current_dir,
                                        flags,
                                    );
                                },
                            );
                        });
                    } else {
                        let right_reserve = 128.0_f32;
                        let left_w = (row_w - right_reserve - 10.0).max(120.0);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(left_w);
                                ui.set_max_width(left_w);
                                render_official_petpack_info(
                                    ui,
                                    pal,
                                    entry,
                                    installed.is_none(),
                                    &size_tag,
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    self.render_official_petpack_actions(
                                        ui,
                                        pal,
                                        entry,
                                        installed,
                                        current_dir,
                                        flags,
                                    );
                                },
                            );
                        });
                    }
                });
        });
    }

    fn render_official_petpack_actions(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        entry: &'static RemotePetPackEntry,
        installed: Option<&InstalledOfficialMatch>,
        current_dir: &str,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let (display_name, _, _) = official_petpack_display(loc, entry);
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(inst) = installed {
            let is_active = is_active_petpack_dir(current_dir, &inst.pack_dir);
            if inst.removable && themed_chip_button(ui, l_loc(loc, "删除", "Remove"), false, pal).clicked() {
                if is_active {
                    flags
                        .extra_commands
                        .push(StageCommand::SwitchPetPack(String::new()));
                }
                match remove_user_petpack(&inst.pack_dir) {
                    Ok(()) => {
                        self.petpacks = InstalledPetPackList::default();
                        let _ = self.petpacks.refresh_when_visible(ui.ctx());
                        self.petpack_notice = if loc.is_english() {
                            format!("Removed \"{display_name}\"")
                        } else {
                            format!("已删除扩展角色「{}」", entry.name)
                        };
                    }
                    Err(err) => {
                        self.petpack_notice = if loc.is_english() {
                            format!("Failed to remove \"{display_name}\": {err}")
                        } else {
                            format!("删除「{}」失败：{err}", entry.name)
                        };
                    }
                }
            }
            if is_active {
                status_pill(ui, l_loc(loc, "使用中", "Active"), pal.sage, pal.sage_soft);
            } else if themed_chip_button(ui, l_loc(loc, "切换", "Use"), false, pal).clicked() {
                flags
                    .extra_commands
                    .push(StageCommand::SwitchPetPack(inst.dir_str.clone()));
            }
        } else if let Some(progress) = self.petpack_downloader.progress_for(entry.id) {
            match progress {
                PetPackDownloadProgress::Downloading { received, total } => {
                    let pct = received
                        .saturating_mul(100)
                        .checked_div(total)
                        .unwrap_or(0)
                        .min(100);
                    let label = if loc.is_english() {
                        format!("Downloading {pct}%")
                    } else {
                        format!("下载中 {pct}%")
                    };
                    status_pill(ui, &label, pal.caramel, pal.caramel_soft);
                }
                PetPackDownloadProgress::VerifyingAndExtracting => {
                    status_pill(
                        ui,
                        l_loc(loc, "校验解压中…", "Verifying…"),
                        pal.sapphire,
                        pal.sapphire_soft,
                    );
                }
            }
        } else {
            let busy = self.petpack_downloader.is_busy();
            let resp = ui
                .add_enabled_ui(!busy, |ui| {
                    themed_chip_button(ui, l_loc(loc, "下载", "Download"), !busy, pal)
                })
                .inner;
            if !busy && resp.clicked() {
                self.petpack_downloader.start_download(entry, ui.ctx());
                self.petpack_notice = if loc.is_english() {
                    format!(
                        "Downloading \"{display_name}\" (~{:.1} MB)…",
                        entry.size_bytes as f64 / 1_048_576.0
                    )
                } else {
                    format!(
                        "正在下载「{}」（约 {:.1} MB）…",
                        entry.name,
                        entry.size_bytes as f64 / 1_048_576.0
                    )
                };
            }
        }
    }

    #[allow(dead_code)]
    pub(super) fn card_petpacks(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let pack_count = self.petpacks.refresh_when_visible(ui.ctx()).len().max(1);
        let pack_badge = if loc.is_english() {
            format!("{pack_count} installed")
        } else {
            format!("已安装 {pack_count} 款")
        };
        settings_card(
            ui,
            pal,
            l_loc(loc, "桌宠角色", "Pet Characters"),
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
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                egui::RichText::new(l_loc(loc, "大小与位置", "Size & Position"))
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
        let loc = active_locale(ui.ctx());
        let mode = settings.pet_display_mode();
        let current = match mode {
            PetDisplayMode::Office => 2,
            PetDisplayMode::Docked => 3,
            _ => usize::from(settings.compact_mode),
        };
        let mut selected = current;
        setting_control_row(ui, l_loc(loc, "陪伴方式", "Mode"), "", pal, |ui| {
            let modes = [
                (0, l_loc(loc, "自由活动", "Free Roam")),
                (1, l_loc(loc, "原地陪伴", "Stay Put")),
                (2, l_loc(loc, "办公模式", "Office")),
                (3, l_loc(loc, "贴在屏幕边缘", "Edge Dock")),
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

        if current <= 1 {
            flags.settings_changed |= setting_switch_row(
                ui,
                "window_perch_enabled",
                l_loc(loc, "允许上窗沿", "Window Perching"),
                l_loc(
                    loc,
                    "日常模式下，小猫可跳上或爬上窗口顶部停留，并随窗口移动。",
                    "In Daily mode, your pet can hop onto window tops and ride along.",
                ),
                &mut settings.window_perch_enabled,
                pal,
            );
            if settings.window_perch_enabled {
                ui.indent("window_perch_options", |ui| {
                    flags.settings_changed |= setting_switch_row(
                        ui,
                        "window_perch_on_open",
                        l_loc(loc, "打开窗口时自动上窗沿", "Perch on new windows"),
                        "",
                        &mut settings.window_perch_on_open,
                        pal,
                    );
                    flags.settings_changed |= setting_switch_row(
                        ui,
                        "window_perch_auto",
                        l_loc(loc, "窗口移近时自动上窗沿", "Perch on nearby windows"),
                        "",
                        &mut settings.window_perch_auto,
                        pal,
                    );
                    flags.settings_changed |= setting_switch_row(
                        ui,
                        "window_ledge_garden",
                        l_loc(loc, "窗沿草地花园", "Window ledge garden"),
                        "",
                        &mut settings.window_ledge_garden,
                        pal,
                    );
                });
            }
            flags.settings_changed |= setting_switch_row(
                ui,
                "cat_pawprints",
                l_loc(loc, "猫爪脚印", "Pawprints"),
                l_loc(
                    loc,
                    "小猫走过时留下脚印，沿原路折返时逐步收起，停步 8 秒后消失。",
                    "Leaves pawprints while walking; fades after stopping for 8s.",
                ),
                &mut settings.cat_pawprints,
                pal,
            );
        }
        // 按当前陪伴方式条件展示相关子选项，避免无效开关误导用户
        match current {
            0 => {
                if setting_switch_row(
                    ui,
                    "auto_schedule_sw",
                    l_loc(loc, "让桌宠自己活动", "Auto-Roam"),
                    l_loc(
                        loc,
                        "日常陪伴时，桌宠会自己选择散步、休息等动作",
                        "Pet autonomously chooses strolling, napping, and other activities",
                    ),
                    &mut settings.auto_schedule,
                    pal,
                ) {
                    flags.settings_changed = true;
                    flags.schedule_changed = true;
                }
                flags.settings_changed |= setting_switch_row(
                    ui,
                    "show_bed_sleep_sw",
                    l_loc(loc, "睡觉时显示猫窝", "Show bed when sleeping"),
                    "",
                    &mut settings.show_bed_when_sleeping,
                    pal,
                );
            }
            1 => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "原地陪伴模式下桌宠会乖乖待在固定位置，不自动四处散步。",
                            "In Stay Put mode, your pet stays in place without roaming.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
                flags.settings_changed |= setting_switch_row(
                    ui,
                    "show_bed_sleep_sw",
                    l_loc(loc, "睡觉时显示猫窝", "Show bed when sleeping"),
                    "",
                    &mut settings.show_bed_when_sleeping,
                    pal,
                );
            }
            2 => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "办公模式下桌宠会跟随你的键鼠打字一起工作，不自动散步或贴边。",
                            "In Office mode, your pet types and clicks along with you.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            }
            _ => {
                setting_control_row(
                    ui,
                    l_loc(loc, "贴边方向", "Dock Edge"),
                    l_loc(
                        loc,
                        "向内拖或双击桌宠可唤回",
                        "Drag inward or double-click pet to recall",
                    ),
                    pal,
                    |ui| {
                        if settings.edge_dock.is_some()
                            && themed_chip_button(ui, l_loc(loc, "离开边缘", "Undock"), false, pal)
                                .clicked()
                        {
                            flags.extra_commands.push(StageCommand::SetEdgeDock(None));
                        }
                        for edge in EdgeDock::ALL.into_iter().rev() {
                            if themed_chip_button(
                                ui,
                                edge_dock_label(loc, edge),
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
                    },
                );
            }
        }

        card_divider(ui, pal);
        flags.settings_changed |= self.office_colors.show(ui, pal, settings);

        if current != 2 {
            flags.settings_changed |= setting_switch_row(
                ui,
                "drag_edge_dock_sw",
                l_loc(loc, "拖到屏幕边缘时自动贴边", "Auto-dock near screen edge"),
                l_loc(
                    loc,
                    "向内拖或双击桌宠可唤回",
                    "Drag inward or double-click pet to recall",
                ),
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
            l_loc(loc, "桌宠大小", "Pet Size"),
            l_loc(
                loc,
                "一起缩放桌宠和道具 · 也可在桌宠上用滚轮缩放",
                "Scales pet & props · scroll wheel on pet also zooms",
            ),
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
            l_loc(loc, "在其他应用上方显示桌宠", "Always on top"),
            "",
            &mut settings.topmost,
            pal,
        ) {
            flags.settings_changed = true;
        }

        setting_control_row(ui, l_loc(loc, "位置", "Position"), "", pal, |ui| {
            if themed_chip_button(ui, l_loc(loc, "回到右下角", "Reset to Corner"), false, pal)
                .clicked()
            {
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
        let loc = active_locale(ui.ctx());
        settings_card(
            ui,
            pal,
            l_loc(loc, "形态、大小与位置", "Mode, Size & Position"),
            None,
            |ui| {
                self.render_stage_mode_and_scale_controls(ui, pal, settings, flags);
            },
        );
    }
}
