//! Paw bag configuration cards: position, pages, capsule contents, custom color, button, and motion.

mod capsule;
mod pages;

use super::{
    card_divider, fixed_field_label, paint_paw_swatch_tile, setting_control_row,
    setting_switch_row, settings_card, SettingsBookUi, SettingsSyncFlags,
};
use crate::config::{PawAnchorMode, PawColor, PawPreset, PawTopShape, PawVisibility, Settings};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    segmented_control, sfont, sfont_w, status_pill, themed_chip_button, validate_custom_paw_hex,
    SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Stroke, Vec2};

impl SettingsBookUi {
    fn offer_main_display(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        if settings.paw_anchor_mode.is_docked() && self.saved_monitor_available == Some(false) {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("已暂时移到主屏。常用显示器可用时会自动恢复。")
                        .color(pal.muted),
                );
                if themed_chip_button(ui, "改用主屏", false, pal).clicked() {
                    settings.paw_top_monitor = None;
                    settings.paw_top_display_id = None;
                    flags.settings_changed = true;
                }
            });
        }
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
            self.offer_main_display(ui, pal, settings, flags);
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
            self.offer_main_display(ui, pal, settings, flags);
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
