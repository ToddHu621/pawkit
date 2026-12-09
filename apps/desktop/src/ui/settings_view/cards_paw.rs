//! Paw bag configuration cards: position, pages, capsule contents, custom color, button, and motion.

mod capsule;
mod pages;

pub(super) use capsule::render_capsule_perf_metrics_picker;

use super::{
    card_divider, fixed_field_label, paint_paw_swatch_tile, setting_control_row,
    setting_switch_row, settings_card, SettingsBookUi, SettingsSyncFlags,
};
use crate::config::{PawAnchorMode, PawColor, PawPreset, PawTopShape, PawVisibility, Settings};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    segmented_control, sfont, sfont_w, status_pill, themed_chip_button, validate_custom_paw_hex,
    SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Stroke, Vec2};

fn paw_anchor_label(loc: AppLocale, mode: PawAnchorMode) -> &'static str {
    if !loc.is_english() {
        return mode.label();
    }
    match mode {
        PawAnchorMode::BesideCat => "Beside Pet",
        PawAnchorMode::FreeStay => "Floating",
        PawAnchorMode::TopFixed => "Pinned Top",
        PawAnchorMode::Taskbar => "Taskbar",
    }
}

fn paw_top_shape_label(loc: AppLocale, shape: PawTopShape) -> &'static str {
    if !loc.is_english() {
        return shape.label();
    }
    match shape {
        PawTopShape::Capsule => "Capsule",
        PawTopShape::Notch => "Notch",
    }
}

fn paw_top_shape_desc(loc: AppLocale, shape: PawTopShape) -> &'static str {
    if !loc.is_english() {
        return shape.description();
    }
    match shape {
        PawTopShape::Capsule => "Floats below the top edge as a rounded capsule when collapsed.",
        PawTopShape::Notch => "Sits flush against the top edge with flared corners like a notch.",
    }
}

fn paw_preset_label(loc: AppLocale, preset: PawPreset) -> &'static str {
    if !loc.is_english() {
        return preset.label();
    }
    match preset {
        PawPreset::SageGreen => "Sage",
        PawPreset::CreamWhite => "Cream",
        PawPreset::WarmApricot => "Apricot",
        PawPreset::HazeBlue => "Haze Blue",
        PawPreset::BeanPastePink => "Rose",
        PawPreset::Custom => "Custom",
    }
}

impl SettingsBookUi {
    pub(super) fn body_paw_position(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if settings.paw_anchor_mode != PawAnchorMode::BesideCat
                    && themed_chip_button(ui, l_loc(loc, "回到桌宠身边", "Beside Pet"), false, pal)
                        .clicked()
                {
                    flags.extra_commands.push(StageCommand::ReturnPawToCat);
                }
                if settings.paw_anchor_mode != PawAnchorMode::TopFixed
                    && themed_chip_button(ui, l_loc(loc, "固定顶部", "Pin to Top"), false, pal)
                        .clicked()
                {
                    flags.extra_commands.push(StageCommand::SnapPawToTop);
                }
                if settings.paw_anchor_mode != PawAnchorMode::Taskbar
                    && themed_chip_button(ui, l_loc(loc, "嵌入任务栏", "Dock Taskbar"), false, pal)
                        .clicked()
                {
                    flags.extra_commands.push(StageCommand::SnapPawToTaskbar);
                }
                if settings.paw_anchor_mode.is_docked()
                    && themed_chip_button(ui, l_loc(loc, "恢复居中", "Center"), false, pal).clicked()
                {
                    settings.paw_top_x = 0.5;
                    flags.settings_changed = true;
                }
            });
            card_divider(ui, pal);

            let shape_desc = paw_top_shape_desc(loc, settings.paw_top_shape);
            let shape_sub = if settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                shape_desc.to_owned()
            } else if loc.is_english() {
                format!("Applies when pinned to top · {shape_desc}")
            } else {
                format!("固定顶部时生效 · {shape_desc}")
            };
            setting_control_row(ui, l_loc(loc, "顶部形态", "Top Style"), &shape_sub, pal, |ui| {
                let opts = [
                    (PawTopShape::Capsule, paw_top_shape_label(loc, PawTopShape::Capsule)),
                    (PawTopShape::Notch, paw_top_shape_label(loc, PawTopShape::Notch)),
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
                l_loc(loc, "在其他应用上方显示百宝袋", "Always on top"),
                l_loc(loc, "固定在顶部或自由移动时生效", "Applies when pinned to top or floating"),
                &mut paw_topmost,
                pal,
            ) {
                settings.paw_topmost = Some(paw_topmost);
                flags.settings_changed = true;
            }

            if setting_switch_row(
                ui,
                "paw_hover_expand_sw",
                l_loc(loc, "悬停百宝袋自动展开", "Expand on hover"),
                l_loc(
                    loc,
                    "关闭后悬停不再自动展开，单击即可打开面板",
                    "When off, click to open instead of expanding on hover",
                ),
                &mut settings.paw_capsule_hover_expand,
                pal,
            ) {
                flags.settings_changed = true;
            }

            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "展开面板宽度", "Panel Width"),
                l_loc(loc, "设好一次，切换工具时沿用同一宽度", "Saved once and reused across all tools"),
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
                        (l_loc(loc, "宽一些", "Wide"), 468.0_f32),
                        (l_loc(loc, "标准", "Standard"), 420.0_f32),
                        (l_loc(loc, "紧凑", "Compact"), 380.0_f32),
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
            setting_control_row(ui, l_loc(loc, "入口显示时机", "Show Trigger"), "", pal, |ui| {
                let opts = [
                    (PawVisibility::Always, l_loc(loc, "始终显示", "Always")),
                    (PawVisibility::NearHover, l_loc(loc, "靠近时显示", "On Hover")),
                    (PawVisibility::Hidden, l_loc(loc, "隐藏入口", "Hidden")),
                ];
                if segmented_control(ui, &mut settings.paw_visibility, &opts, 62.0, pal) {
                    flags.settings_changed = true;
                }
            });

            card_divider(ui, pal);
            ui.label(
                egui::RichText::new(l_loc(loc, "提示与自动回位", "Badges & Auto-Return"))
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "位置与展开", "Position & Expansion"), None, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "当前位置", "Position"),
                l_loc(loc, "可按住百宝袋拖动，也可用下方按钮", "Drag the Paw Bag or use the buttons below"),
                pal,
                |ui| {
                    if settings.paw_anchor_mode != PawAnchorMode::BesideCat
                        && themed_chip_button(ui, l_loc(loc, "回到桌宠身边", "Beside Pet"), false, pal)
                            .clicked()
                    {
                        flags.extra_commands.push(StageCommand::ReturnPawToCat);
                    }
                    if settings.paw_anchor_mode != PawAnchorMode::TopFixed
                        && themed_chip_button(ui, l_loc(loc, "固定顶部", "Pin to Top"), false, pal)
                            .clicked()
                    {
                        flags.extra_commands.push(StageCommand::SnapPawToTop);
                    }
                    if settings.paw_anchor_mode != PawAnchorMode::Taskbar
                        && themed_chip_button(ui, l_loc(loc, "嵌入任务栏", "Dock Taskbar"), false, pal)
                            .clicked()
                    {
                        flags.extra_commands.push(StageCommand::SnapPawToTaskbar);
                    }
                    if settings.paw_anchor_mode.is_docked()
                        && themed_chip_button(ui, l_loc(loc, "恢复居中", "Center"), false, pal).clicked()
                    {
                        settings.paw_top_x = 0.5;
                        flags.settings_changed = true;
                    }
                    let cur_anchor = if loc.is_english() {
                        format!("Current: {}", paw_anchor_label(loc, settings.paw_anchor_mode))
                    } else {
                        format!("当前：{}", settings.paw_anchor_mode.label())
                    };
                    ui.label(
                        egui::RichText::new(cur_anchor)
                            .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                            .color(pal.muted),
                    );
                },
            );

            card_divider(ui, pal);
            let shape_desc = paw_top_shape_desc(loc, settings.paw_top_shape);
            let shape_sub = if settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                shape_desc.to_owned()
            } else if loc.is_english() {
                format!("Applies when pinned to top · {shape_desc}")
            } else {
                format!("固定顶部时生效 · {shape_desc}")
            };
            setting_control_row(ui, l_loc(loc, "顶部形态", "Top Style"), &shape_sub, pal, |ui| {
                let opts = [
                    (PawTopShape::Capsule, paw_top_shape_label(loc, PawTopShape::Capsule)),
                    (PawTopShape::Notch, paw_top_shape_label(loc, PawTopShape::Notch)),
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
                l_loc(loc, "在其他应用上方显示百宝袋", "Always on top"),
                l_loc(loc, "固定在顶部或自由移动时生效", "Applies when pinned to top or floating"),
                &mut paw_topmost,
                pal,
            ) {
                settings.paw_topmost = Some(paw_topmost);
                flags.settings_changed = true;
            }

            if setting_switch_row(
                ui,
                "paw_hover_expand_sw",
                l_loc(loc, "悬停百宝袋自动展开", "Expand on hover"),
                l_loc(
                    loc,
                    "关闭后悬停不再自动展开，单击即可打开面板",
                    "When off, click to open instead of expanding on hover",
                ),
                &mut settings.paw_capsule_hover_expand,
                pal,
            ) {
                flags.settings_changed = true;
            }

            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "展开面板宽度", "Panel Width"),
                l_loc(loc, "设好一次，切换工具时沿用同一宽度", "Saved once and reused across all tools"),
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
                        (l_loc(loc, "宽一些", "Wide"), 468.0_f32),
                        (l_loc(loc, "标准", "Standard"), 420.0_f32),
                        (l_loc(loc, "紧凑", "Compact"), 380.0_f32),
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
            setting_control_row(ui, l_loc(loc, "入口显示时机", "Show Trigger"), "", pal, |ui| {
                let opts = [
                    (PawVisibility::Always, l_loc(loc, "始终显示", "Always")),
                    (PawVisibility::NearHover, l_loc(loc, "靠近时显示", "On Hover")),
                    (PawVisibility::Hidden, l_loc(loc, "隐藏入口", "Hidden")),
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
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
                fixed_field_label(ui, l_loc(loc, "自选颜色", "Custom"), 64.0, pal);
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
                            self.paw_hex_error = Some(if loc.is_english() {
                                "Enter a valid 6-digit hex like #8BA888".to_string()
                            } else {
                                msg.to_string()
                            });
                        }
                    }
                }
                if settings.paw_preset == PawPreset::Custom && self.paw_hex_error.is_none() {
                    let col32 = egui::Color32::from_rgb(
                        settings.paw_custom_color.r,
                        settings.paw_custom_color.g,
                        settings.paw_custom_color.b,
                    );
                    let skin = crate::ui::theme::active_desktop_skin(ui.ctx());
                    let (fixed, ratio, needs_fix) =
                        crate::ui::theme::audit_color_contrast(col32, skin.surface, 3.5);
                    if needs_fix {
                        let contrast_lbl = if loc.is_english() {
                            format!("Low contrast {ratio:.1}:1")
                        } else {
                            format!("对比度偏低 {ratio:.1}:1")
                        };
                        status_pill(ui, &contrast_lbl, pal.caramel, pal.caramel_soft);
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "自动校正对比度", "Fix Contrast"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            let next = PawColor::new(fixed.r(), fixed.g(), fixed.b());
                            settings.paw_custom_color = next;
                            self.paw_hex_draft = next.to_hex();
                            flags.settings_changed = true;
                        }
                    } else {
                        status_pill(
                            ui,
                            &format!("✓ WCAG {ratio:.1}:1"),
                            pal.sage,
                            pal.sage_soft,
                        );
                    }
                }
                if themed_chip_button(ui, l_loc(loc, "复制色值", "Copy Hex"), false, pal).clicked()
                {
                    let hex = settings.paw_custom_color.to_hex();
                    ui.ctx().copy_text(hex.clone());
                    self.save_feedback = Some((
                        true,
                        if loc.is_english() {
                            format!("Copied {hex}")
                        } else {
                            format!("已复制色值 {hex}")
                        },
                        std::time::Instant::now(),
                    ));
                }
                if settings.paw_preset == PawPreset::Custom
                    && themed_chip_button(ui, l_loc(loc, "恢复默认色", "Reset Color"), false, pal)
                        .clicked()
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "猫爪按钮", "Paw Button"), None, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(l_loc(loc, "猫爪颜色", "Paw Color"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if settings.paw_preset == PawPreset::Custom
                        && themed_chip_button(
                            ui,
                            l_loc(loc, "恢复默认色", "Reset Color"),
                            false,
                            pal,
                        )
                        .clicked()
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
                        ui,
                        paw_preset_label(loc, preset),
                        preset.base_color(),
                        selected,
                        selected,
                        pal,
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
                    ui,
                    l_loc(loc, "自定义色", "Custom"),
                    settings.paw_custom_color,
                    custom_active,
                    custom_selected,
                    pal,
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
                            fixed_field_label(ui, l_loc(loc, "自选颜色", "Custom"), 72.0, pal);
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
                                        self.paw_hex_error = Some(if loc.is_english() {
                                            "Enter a valid 6-digit hex like #8BA888".to_string()
                                        } else {
                                            msg.to_string()
                                        });
                                    }
                                }
                            }
                            if settings.paw_preset == PawPreset::Custom && self.paw_hex_error.is_none() {
                                status_pill(
                                    ui,
                                    l_loc(loc, "✓ 实时生效", "✓ Live"),
                                    pal.sage,
                                    pal.sage_soft,
                                );
                            }
                            if themed_chip_button(ui, l_loc(loc, "复制色值", "Copy Hex"), false, pal)
                                .clicked()
                            {
                                let hex = settings.paw_custom_color.to_hex();
                                ui.ctx().copy_text(hex.clone());
                                self.save_feedback = Some((
                                    true,
                                    if loc.is_english() {
                                        format!("Copied {hex}")
                                    } else {
                                        format!("已复制色值 {hex}")
                                    },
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "提示与回位", "Badges & Auto-Return"), None, |ui| {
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
    let loc = active_locale(ui.ctx());
    if setting_switch_row(
        ui,
        "paw_treasure_bag_events_sw",
        l_loc(loc, "提醒图标角标", "Notification badges"),
        l_loc(
            loc,
            "在百宝袋上显示未读消息与提醒图标",
            "Show unread message and reminder badges on the Paw Bag",
        ),
        &mut settings.paw_treasure_bag_events,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "paw_emphasis_enabled_sw",
        l_loc(loc, "重要日程醒目提示", "Highlight key events"),
        "",
        &mut settings.paw_emphasis_enabled,
        pal,
    ) {
        flags.settings_changed = true;
    }
    setting_control_row(ui, l_loc(loc, "自由停留自动回位", "Auto-return after"), "", pal, |ui| {
        let opts = [
            (1u32, l_loc(loc, "1 分钟", "1 min")),
            (3u32, l_loc(loc, "3 分钟", "3 min")),
            (5u32, l_loc(loc, "5 分钟", "5 min")),
            (0u32, l_loc(loc, "不自动回", "Never")),
        ];
        if segmented_control(ui, &mut settings.paw_free_return_mins, &opts, 60.0, pal) {
            flags.settings_changed = true;
        }
    });
}
