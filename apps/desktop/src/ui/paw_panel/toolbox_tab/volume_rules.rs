//! 音量规则设置子页（iOS 内嵌分组卡片 + 分段算法控制器 + 4 类解静音开关 + 音量上限天花板保护）。

use super::super::assistant_tabs::fit_single_line_galley;
use super::super::*;
use super::ios_ui::{
    ios_mini_switch, ios_segmented_control, ios_stepper_pill, ios_well_fill, paint_ios_group_card,
    paint_ios_inset_divider, toolbox_action_chip, toolbox_pill_btn, IOS_BLUE, IOS_ORANGE,
};
use super::ToolboxUiState;
use crate::assist::audio_mixer::{
    AudioMixerCommand, VolumeStepAlgorithm, MAX_CEILING_PERCENT, MAX_STEP_DB, MAX_STEP_PERCENT,
    MIN_CEILING_PERCENT, MIN_STEP_DB, MIN_STEP_PERCENT,
};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbox_volume_settings(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let mut cfg = body.settings.toolbox.clone();
    let mut changed = false;
    let snap = state.audio_snapshot.clone();
    let active_dev = snap.active_device().cloned();

    let total_w = ui.available_width();
    let scroll_h = ui.available_height().max(84.0 * s);
    let footer_h = 19.5 * s;
    let footer_gap = 3.0 * s;
    let card_h = (scroll_h - footer_h - footer_gap).clamp(66.0 * s, 81.5 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(total_w, card_h), Sense::hover());
    paint_ios_group_card(ui.painter(), card_r, 11.0 * s, skin, s);

    let inner = card_r.shrink2(Vec2::new(8.0 * s, 2.0 * s));
    let mut target_name_out = String::from("全部设备");
    let mut cap_pct_out = 80u8;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_toolbox_audio_settings_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(inner.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_h = 25.0 * s;

                // 第 1 行：算法分段选择器 + 一体化步进胶囊
                let cur_algo = cfg.volume.algorithm;
                let val_txt = match cur_algo {
                    VolumeStepAlgorithm::Percentage => format!("{}%", cfg.volume.step_percent),
                    VolumeStepAlgorithm::Logarithmic => {
                        format!("{:.1}dB", cfg.volume.log_step_db)
                    }
                    VolumeStepAlgorithm::FixedDb => format!("{:.1}dB", cfg.volume.fixed_db_step),
                };
                let mut picked_algo: Option<VolumeStepAlgorithm> = None;
                let mut step_delta: i32 = 0;
                split_row(
                    ui,
                    row_h,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let g = ui.painter().layout_no_wrap(
                            "算法".to_string(),
                            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(g.size().x + 2.0 * s, row_h),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_secondary,
                        );
                        let opts: [(VolumeStepAlgorithm, &str); 3] = [
                            (
                                VolumeStepAlgorithm::Percentage,
                                VolumeStepAlgorithm::Percentage.label(),
                            ),
                            (
                                VolumeStepAlgorithm::Logarithmic,
                                VolumeStepAlgorithm::Logarithmic.label(),
                            ),
                            (
                                VolumeStepAlgorithm::FixedDb,
                                VolumeStepAlgorithm::FixedDb.label(),
                            ),
                        ];
                        picked_algo = ios_segmented_control(ui, cur_algo, &opts, skin, s);
                    },
                    |ui| {
                        step_delta = ios_stepper_pill(
                            ui,
                            "vol_step",
                            "−",
                            &val_txt,
                            "+",
                            skin.text_primary,
                            skin,
                            s,
                        );
                    },
                );
                if let Some(algo) = picked_algo {
                    cfg.volume.algorithm = algo;
                    changed = true;
                }
                if step_delta != 0 {
                    match cfg.volume.algorithm {
                        VolumeStepAlgorithm::Percentage => {
                            if step_delta > 0 {
                                cfg.volume.step_percent =
                                    (cfg.volume.step_percent + 1).min(MAX_STEP_PERCENT);
                            } else {
                                cfg.volume.step_percent = cfg
                                    .volume
                                    .step_percent
                                    .saturating_sub(1)
                                    .max(MIN_STEP_PERCENT);
                            }
                        }
                        VolumeStepAlgorithm::Logarithmic => {
                            let delta = if step_delta > 0 { 0.5 } else { -0.5 };
                            cfg.volume.log_step_db =
                                (((cfg.volume.log_step_db + delta) * 10.0).round() / 10.0)
                                    .clamp(MIN_STEP_DB, MAX_STEP_DB);
                        }
                        VolumeStepAlgorithm::FixedDb => {
                            let delta = if step_delta > 0 { 0.5 } else { -0.5 };
                            cfg.volume.fixed_db_step =
                                (((cfg.volume.fixed_db_step + delta) * 10.0).round() / 10.0)
                                    .clamp(MIN_STEP_DB, MAX_STEP_DB);
                        }
                    }
                    changed = true;
                }

                paint_ios_inset_divider(
                    ui.painter(),
                    inner.left(),
                    inner.right(),
                    ui.cursor().top(),
                    skin,
                );

                // 第 2 行：调音量时顺手解除静音（4 种动作胶囊开关）
                split_row(
                    ui,
                    row_h,
                    |ui| {
                        let g = ui.painter().layout_no_wrap(
                            "解静音".to_string(),
                            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(g.size().x, row_h), Sense::hover());
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_secondary,
                        );
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0 * s;
                        let toggles: [(&str, &mut bool); 4] = [
                            ("面板滑条", &mut cfg.volume.unmute.panel_slider),
                            ("滚轮", &mut cfg.volume.unmute.wheel),
                            ("应用音量", &mut cfg.volume.unmute.app_volume),
                            ("音量键", &mut cfg.volume.unmute.volume_keys),
                        ];
                        for (name, flag) in toggles {
                            if toolbox_pill_btn(ui, name, *flag, None, IOS_BLUE, skin, s).clicked()
                            {
                                *flag = !*flag;
                                changed = true;
                            }
                        }
                    },
                );

                paint_ios_inset_divider(
                    ui.painter(),
                    inner.left(),
                    inner.right(),
                    ui.cursor().top(),
                    skin,
                );

                // 第 3 行：音量上限保护（iOS 滑动开关 + 设备范围 + 步进胶囊）
                let (target_id, target_name) = if state.ceiling_target_all {
                    (String::new(), "全部设备".to_string())
                } else if let Some(dev) = &active_dev {
                    (dev.id.clone(), dev.title.clone())
                } else {
                    (String::new(), "全部设备".to_string())
                };
                let existing = cfg
                    .volume
                    .ceilings
                    .iter()
                    .find(|c| c.device_id == target_id)
                    .cloned();
                let cap_enabled = existing.as_ref().is_some_and(|c| c.enabled);
                let cap_pct = existing.as_ref().map_or(80, |c| c.max_percent);
                target_name_out = target_name.clone();
                cap_pct_out = cap_pct;

                let mut toggle_cap = false;
                let mut toggle_scope = false;
                let mut delta_cap: i32 = 0;

                split_row(
                    ui,
                    row_h,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        let g = ui.painter().layout_no_wrap(
                            "上限保护".to_string(),
                            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(g.size().x + 2.0 * s, row_h),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_secondary,
                        );
                        if ios_mini_switch(
                            ui,
                            "vol_cap_switch",
                            cap_enabled,
                            IOS_ORANGE,
                            "上限保护",
                            skin,
                            s,
                        )
                        .clicked()
                        {
                            toggle_cap = true;
                        }
                        if active_dev.is_some() {
                            let scope_lbl = if state.ceiling_target_all {
                                "全部"
                            } else {
                                "当前设备"
                            };
                            if toolbox_action_chip(ui, scope_lbl, false, accent, skin, s).clicked()
                            {
                                toggle_scope = true;
                            }
                        }
                    },
                    |ui| {
                        let val_col = if cap_enabled {
                            ensure_contrast_over(IOS_ORANGE, ios_well_fill(skin), 3.6)
                        } else {
                            skin.text_muted
                        };
                        delta_cap = ios_stepper_pill(
                            ui,
                            "vol_cap_step",
                            "−5",
                            &format!("{cap_pct}%"),
                            "+5",
                            val_col,
                            skin,
                            s,
                        ) * 5;
                    },
                );

                if toggle_scope {
                    state.ceiling_target_all = !state.ceiling_target_all;
                }
                if toggle_cap {
                    cfg.volume.upsert_ceiling(
                        target_id.clone(),
                        target_name.clone(),
                        cap_pct,
                        !cap_enabled,
                    );
                    changed = true;
                } else if delta_cap != 0 {
                    let next_pct = if delta_cap > 0 {
                        cap_pct.saturating_add(5).min(MAX_CEILING_PERCENT)
                    } else {
                        cap_pct.saturating_sub(5).max(MIN_CEILING_PERCENT)
                    };
                    cfg.volume.upsert_ceiling(
                        target_id.clone(),
                        target_name.clone(),
                        next_pct,
                        true,
                    );
                    changed = true;
                }
            });
    });

    // 底部 1 行 iOS 设置页脚摘要 + 右侧「完成」胶囊
    ui.add_space(footer_gap);
    let summary = format!(
        "{} · 上限目标：{}（{}%）",
        cfg.volume.algorithm.desc(),
        target_name_out,
        cap_pct_out
    );
    let mut close_rules = false;
    split_row(
        ui,
        footer_h,
        |ui| {
            let max_w = (ui.available_width() - 6.0 * s).max(40.0 * s);
            let gs = fit_single_line_galley(
                ui.painter(),
                &summary,
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_muted,
                max_w,
            );
            let (sr, _) = ui.allocate_exact_size(
                Vec2::new(gs.size().x + 4.0 * s, footer_h),
                Sense::hover(),
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sr.left() + 4.0 * s, sr.center().y - gs.mesh_bounds.center().y),
                gs,
                skin.text_muted,
            );
        },
        |ui| {
            if toolbox_action_chip(ui, "完成", true, IOS_BLUE, skin, s).clicked() {
                close_rules = true;
            }
        },
    );
    if close_rules {
        state.volume_settings_open = false;
    }

    if changed {
        cfg.volume.sanitize();
        let vol_cmd = AudioMixerCommand::UpdateConfig(cfg.volume.clone());
        out.commands
            .push(StageCommand::UpdateToolboxConfig(Box::new(cfg)));
        out.commands.push(StageCommand::AudioMixer(vol_cmd));
    }
}
