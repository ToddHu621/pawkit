//! 子工具 ⑦：区域截图、桌面贴图与屏幕取色（Soft-iOS 快捷工作台 + 顶栏一键切入快捷键/语言偏好页）。

use super::super::assistant_tabs::fit_single_line_galley;
use super::super::*;
use super::icons::paint_screenshot_app_icon;
use super::ios_ui::{
    ios_mini_switch, own_panel_wheel_in_rect, paint_ios_group_card, paint_ios_inset_divider,
    toolbox_action_chip, toolbox_pill_btn, IOS_EMERALD, IOS_GREEN, IOS_ORANGE,
};
use super::registry::{HeaderRightAction, LauncherBadge, ToolboxToolModule};
use super::ToolboxUiState;
use crate::assist::screenshot::hotkey::{capture_hotkey_from_egui, DEFAULT_SCREENSHOT_HOTKEY};
use crate::assist::screenshot::{
    active_pin_count, ScreenshotTriggerMode, TranslateTargetLang,
};
use crate::assist::toolbox_data::ToolboxTool;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

pub(super) struct ScreenshotTool;

impl ToolboxToolModule for ScreenshotTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Screenshot
    }

    fn header_title(&self, state: &ToolboxUiState) -> &'static str {
        if state.screenshot_settings_open {
            "截图设置"
        } else {
            "区域截图"
        }
    }

    fn header_right_action(&self, state: &ToolboxUiState) -> HeaderRightAction {
        let open = state.screenshot_settings_open;
        HeaderRightAction::Pill {
            id: "hdr_tb_screenshot_cfg",
            label: if open { "完成" } else { "设置" },
            min_label: Some("设置"),
            selected: open,
        }
    }

    fn on_header_right_click(&self, state: &mut ToolboxUiState) {
        state.recording_screenshot_hotkey = false;
        state.screenshot_settings_open = !state.screenshot_settings_open;
    }

    fn has_active_submode(&self, state: &ToolboxUiState) -> bool {
        state.screenshot_settings_open
    }

    fn step_back(&self, state: &mut ToolboxUiState) -> bool {
        if state.recording_screenshot_hotkey {
            state.recording_screenshot_hotkey = false;
            return true;
        }
        if state.screenshot_settings_open {
            state.screenshot_settings_open = false;
            true
        } else {
            false
        }
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.recording_screenshot_hotkey = false;
        state.screenshot_settings_open = false;
    }

    fn on_uninstall(&self, state: &mut ToolboxUiState) {
        state.recording_screenshot_hotkey = false;
        state.screenshot_settings_open = false;
        crate::assist::screenshot::close_all_pins();
    }

    fn launcher_badge(&self, _state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        let pins = active_pin_count();
        if pins > 0 {
            LauncherBadge::Count(pins)
        } else {
            LauncherBadge::None
        }
    }

    fn launcher_caption(&self, _state: &ToolboxUiState) -> Option<String> {
        let pins = active_pin_count();
        (pins > 0).then(|| format!("{pins} 张贴图"))
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_screenshot_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        _accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        if state.screenshot_settings_open {
            render_screenshot_settings(state, ui, body, skin, s, out)
        } else {
            render_screenshot_launchpad(state, ui, body, skin, s, out);
            false
        }
    }
}

fn render_screenshot_launchpad(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let avail_w = ui.available_width().max(220.0 * s);
    let avail_h = ui.available_height().clamp(88.0 * s, 124.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(avail_w, avail_h), Sense::hover());
    paint_ios_group_card(ui.painter(), card_r, 14.0 * s, skin, s);

    let cfg = &body.settings.toolbox.screenshot;
    let hk_badge = if cfg.hotkey_enabled {
        format!("立即截图 ({})", cfg.hotkey)
    } else {
        "立即截图".to_string()
    };
    let pins = active_pin_count();

    let inner = card_r.shrink2(Vec2::new(12.0 * s, 8.0 * s));
    let top_h = (inner.height() * 0.56).max(42.0 * s);
    let top_r = Rect::from_min_size(inner.min, Vec2::new(inner.width(), top_h));
    let div_y = top_r.bottom() + 2.0 * s;
    paint_ios_inset_divider(ui.painter(), inner.left(), inner.right(), div_y, skin);
    let bot_r = Rect::from_min_max(Pos2::new(inner.left(), div_y + 3.0 * s), inner.max);

    // ── 上半区：主行动按钮 + 延时 3s / 屏幕取色 / 全屏快截 ──
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(top_r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            if toolbox_action_chip(ui, &hk_badge, true, IOS_EMERALD, skin, s).clicked() {
                out.commands.push(StageCommand::StartScreenshot {
                    mode: ScreenshotTriggerMode::Region,
                    delay_ms: 0,
                });
            }
            if toolbox_action_chip(ui, "延时 3 秒", false, IOS_EMERALD, skin, s).clicked() {
                out.commands.push(StageCommand::StartScreenshot {
                    mode: ScreenshotTriggerMode::Region,
                    delay_ms: 3000,
                });
            }
            if toolbox_action_chip(ui, "取色", false, IOS_EMERALD, skin, s).clicked() {
                out.commands.push(StageCommand::StartScreenshot {
                    mode: ScreenshotTriggerMode::ColorPicker,
                    delay_ms: 0,
                });
            }
            if toolbox_action_chip(ui, "全屏", false, IOS_EMERALD, skin, s).clicked() {
                out.commands.push(StageCommand::StartScreenshot {
                    mode: ScreenshotTriggerMode::FullScreen,
                    delay_ms: 0,
                });
            }
        },
    );

    // ── 下半区：活跃贴图管理条 或 热键占用提醒 / 功能速览 ──
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bot_r), |ui| {
        if pins > 0 {
            split_row(
                ui,
                bot_r.height(),
                |ui| {
                    let txt = format!("桌面贴图 {pins} 张 · 滚轮可缩放");
                    let g = fit_single_line_galley(
                        ui.painter(),
                        &txt,
                        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                        IOS_EMERALD,
                        (ui.available_width() - 6.0 * s).max(60.0 * s),
                    );
                    let (r, _) =
                        ui.allocate_exact_size(Vec2::new(g.size().x, bot_r.height()), Sense::hover());
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                        g,
                        IOS_EMERALD,
                    );
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0 * s;
                    if toolbox_action_chip(ui, "解锁定位", false, IOS_EMERALD, skin, s).clicked() {
                        out.commands.push(StageCommand::ManagePinWindows {
                            unlock_and_flash: true,
                            close_all: false,
                        });
                    }
                    if toolbox_action_chip(ui, "全部关闭", false, IOS_ORANGE, skin, s).clicked() {
                        out.commands.push(StageCommand::ManagePinWindows {
                            unlock_and_flash: false,
                            close_all: true,
                        });
                    }
                },
            );
        } else if let Some(conflict) = state.screenshot_hotkey_conflict.as_deref() {
            split_row(
                ui,
                bot_r.height(),
                |ui| {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        conflict,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        IOS_ORANGE,
                        (ui.available_width() - 6.0 * s).max(80.0 * s),
                    );
                    let (r, _) =
                        ui.allocate_exact_size(Vec2::new(g.size().x, bot_r.height()), Sense::hover());
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                        g,
                        IOS_ORANGE,
                    );
                },
                |ui| {
                    if toolbox_action_chip(ui, "改键", false, IOS_ORANGE, skin, s).clicked() {
                        state.screenshot_settings_open = true;
                        state.recording_screenshot_hotkey = true;
                    }
                },
            );
        } else {
            let hint = "含窗口吸附 · 7 类标注 · 贴图 · 离线识字 · 原位翻译 · 长截图";
            let g = fit_single_line_galley(
                ui.painter(),
                hint,
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_secondary,
                bot_r.width(),
            );
            let (r, _) = ui.allocate_exact_size(bot_r.size(), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                g,
                skin.text_secondary,
            );
        }
    });
}

fn render_screenshot_settings(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) -> bool {
    let avail_w = ui.available_width().max(220.0 * s);
    let avail_h = ui.available_height().clamp(88.0 * s, 124.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(avail_w, avail_h), Sense::hover());
    own_panel_wheel_in_rect(ui, card_r);
    paint_ios_group_card(ui.painter(), card_r, 14.0 * s, skin, s);

    let mut tb_cfg = body.settings.toolbox.clone();
    let mut dirty = false;

    // 处理内联快捷键录制键盘捕获
    if state.recording_screenshot_hotkey {
        let captured = ui.input(capture_hotkey_from_egui);
        match captured {
            Some(Ok(new_hk)) => {
                tb_cfg.screenshot.hotkey = new_hk;
                tb_cfg.screenshot.hotkey_enabled = true;
                state.recording_screenshot_hotkey = false;
                dirty = true;
            }
            Some(Err(())) => {
                state.recording_screenshot_hotkey = false;
            }
            None => {}
        }
    }

    let row_h = 30.0 * s;
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card_r.shrink(4.0 * s)), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("paw_tb_screenshot_settings_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(card_r.height() - 8.0 * s)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let row_w = (card_r.width() - 20.0 * s).max(160.0 * s);

                // Row 1: 全局快捷键开关与点击录制
                let (r1, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r1.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "全局快捷键", row_h, skin, s);
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0 * s;
                            let rec_label = if state.recording_screenshot_hotkey {
                                "请按键…".to_string()
                            } else {
                                tb_cfg.screenshot.hotkey.clone()
                            };
                            if toolbox_pill_btn(
                                ui,
                                &rec_label,
                                state.recording_screenshot_hotkey,
                                None,
                                IOS_EMERALD,
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                state.recording_screenshot_hotkey = !state.recording_screenshot_hotkey;
                            }
                            if tb_cfg.screenshot.hotkey != DEFAULT_SCREENSHOT_HOTKEY
                                && !state.recording_screenshot_hotkey
                                && toolbox_action_chip(ui, "默认", false, IOS_EMERALD, skin, s)
                                    .clicked()
                            {
                                tb_cfg.screenshot.hotkey = DEFAULT_SCREENSHOT_HOTKEY.to_string();
                                dirty = true;
                            }
                            if ios_mini_switch(
                                ui,
                                "paw_shot_hk_sw",
                                tb_cfg.screenshot.hotkey_enabled,
                                IOS_GREEN,
                                "全局截图快捷键",
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                tb_cfg.screenshot.hotkey_enabled = !tb_cfg.screenshot.hotkey_enabled;
                                dirty = true;
                            }
                        },
                    );
                });
                paint_ios_inset_divider(ui.painter(), r1.left() + 6.0 * s, r1.right(), r1.bottom(), skin);

                // Row 2: 屏幕原位翻译目标语言
                let (r2, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r2.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "屏幕翻译目标", row_h, skin, s);
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0 * s;
                            for lang in TranslateTargetLang::ALL {
                                let active = tb_cfg.screenshot.translate_target_lang == lang;
                                if toolbox_pill_btn(
                                    ui,
                                    lang.short_label(),
                                    active,
                                    None,
                                    IOS_EMERALD,
                                    skin,
                                    s,
                                )
                                .clicked()
                                    && !active
                                {
                                    tb_cfg.screenshot.translate_target_lang = lang;
                                    dirty = true;
                                }
                            }
                        },
                    );
                });
                paint_ios_inset_divider(ui.painter(), r2.left() + 6.0 * s, r2.right(), r2.bottom(), skin);

                // Row 3: 截图时隐藏小兜桌宠与胶囊
                let (r3, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r3.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "截图时避让小兜与胶囊", row_h, skin, s);
                        },
                        |ui| {
                            if ios_mini_switch(
                                ui,
                                "paw_shot_hide_self_sw",
                                tb_cfg.screenshot.hide_pawkit_on_capture,
                                IOS_GREEN,
                                "截图时避让小兜与胶囊",
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                tb_cfg.screenshot.hide_pawkit_on_capture =
                                    !tb_cfg.screenshot.hide_pawkit_on_capture;
                                dirty = true;
                            }
                        },
                    );
                });
                paint_ios_inset_divider(ui.painter(), r3.left() + 6.0 * s, r3.right(), r3.bottom(), skin);

                // Row 4: 复制时自动保存本地副本
                let (r4, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r4.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "复制时自动存档副本", row_h, skin, s);
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0 * s;
                            if toolbox_action_chip(ui, "目录", false, IOS_EMERALD, skin, s).clicked()
                            {
                                let dir = if tb_cfg.screenshot.auto_save_dir.trim().is_empty() {
                                    pawkit_core::fs_util::config_dir().join("screenshots")
                                } else {
                                    std::path::PathBuf::from(tb_cfg.screenshot.auto_save_dir.trim())
                                };
                                let _ = std::fs::create_dir_all(&dir);
                                out.commands
                                    .push(StageCommand::OpenLocalPath(dir.to_string_lossy().into_owned()));
                            }
                            if ios_mini_switch(
                                ui,
                                "paw_shot_autosave_sw",
                                tb_cfg.screenshot.auto_save_enabled,
                                IOS_GREEN,
                                "复制时自动存档副本",
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                tb_cfg.screenshot.auto_save_enabled =
                                    !tb_cfg.screenshot.auto_save_enabled;
                                dirty = true;
                            }
                        },
                    );
                });
                paint_ios_inset_divider(ui.painter(), r4.left() + 6.0 * s, r4.right(), r4.bottom(), skin);

                // Row 5: 框选松手即复制（快截，跳过编辑工具栏；平时按住 Shift 也可临时快截）
                let (r5, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r5.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "框选松手即复制 (快截)", row_h, skin, s);
                        },
                        |ui| {
                            if ios_mini_switch(
                                ui,
                                "paw_shot_quickcopy_sw",
                                tb_cfg.screenshot.quick_copy_mode,
                                IOS_GREEN,
                                "框选松手即复制",
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                tb_cfg.screenshot.quick_copy_mode =
                                    !tb_cfg.screenshot.quick_copy_mode;
                                dirty = true;
                            }
                        },
                    );
                });
                paint_ios_inset_divider(ui.painter(), r5.left() + 6.0 * s, r5.right(), r5.bottom(), skin);

                // Row 6: 直拉上游 CDN 离线英译中模型（按需下载至 %LOCALAPPDATA%\Pawkit\models，空闲 60s 自动卸载）
                let model_status = crate::assist::offline_translate::current_status(
                    &tb_cfg.screenshot.offline_model_dir,
                );
                let (r6, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(r6.translate(Vec2::new(6.0 * s, 0.0))), |ui| {
                    split_row(
                        ui,
                        row_h,
                        |ui| {
                            paint_row_title(ui, "离线英译中 (直拉CDN)", row_h, skin, s);
                        },
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 5.0 * s;
                            match &model_status {
                                crate::assist::offline_translate::OfflineModelStatus::NotInstalled => {
                                    if toolbox_action_chip(ui, "下载", true, IOS_EMERALD, skin, s)
                                        .clicked()
                                    {
                                        tb_cfg.screenshot.offline_translate_enabled = true;
                                        dirty = true;
                                        out.commands.push(StageCommand::DownloadOfflineTranslateModel);
                                    }
                                }
                                crate::assist::offline_translate::OfflineModelStatus::Downloading {
                                    done_files,
                                    total_files,
                                    ..
                                } => {
                                    let lbl = format!("下载中 {done_files}/{total_files}");
                                    let _ = toolbox_action_chip(ui, &lbl, false, IOS_EMERALD, skin, s);
                                }
                                crate::assist::offline_translate::OfflineModelStatus::Ready {
                                    total_bytes,
                                    ..
                                } => {
                                    let mb = (*total_bytes as f64) / (1024.0 * 1024.0);
                                    let lbl = format!("清理 ({mb:.0}M)");
                                    if toolbox_action_chip(ui, &lbl, false, IOS_ORANGE, skin, s)
                                        .clicked()
                                    {
                                        out.commands.push(StageCommand::ClearOfflineTranslateModel);
                                    }
                                }
                                crate::assist::offline_translate::OfflineModelStatus::Error(_) => {
                                    if toolbox_action_chip(ui, "重试下载", false, IOS_ORANGE, skin, s)
                                        .clicked()
                                    {
                                        out.commands.push(StageCommand::DownloadOfflineTranslateModel);
                                    }
                                }
                            }
                            if ios_mini_switch(
                                ui,
                                "paw_shot_offline_tr_sw",
                                tb_cfg.screenshot.offline_translate_enabled,
                                IOS_GREEN,
                                "优先离线英译中",
                                skin,
                                s,
                            )
                            .clicked()
                            {
                                tb_cfg.screenshot.offline_translate_enabled =
                                    !tb_cfg.screenshot.offline_translate_enabled;
                                if tb_cfg.screenshot.offline_translate_enabled
                                    && matches!(
                                        model_status,
                                        crate::assist::offline_translate::OfflineModelStatus::NotInstalled
                                            | crate::assist::offline_translate::OfflineModelStatus::Error(_)
                                    )
                                {
                                    out.commands.push(StageCommand::DownloadOfflineTranslateModel);
                                } else if !tb_cfg.screenshot.offline_translate_enabled {
                                    crate::assist::offline_translate::unload_worker();
                                }
                                dirty = true;
                            }
                        },
                    );
                });
            });
    });

    if dirty {
        out.commands
            .push(StageCommand::UpdateToolboxConfig(Box::new(tb_cfg)));
    }
    state.recording_screenshot_hotkey
}

fn paint_row_title(
    ui: &mut egui::Ui,
    title: &str,
    row_h: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let g = fit_single_line_galley(
        ui.painter(),
        title,
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        skin.text_primary,
        (ui.available_width() - 6.0 * s).max(60.0 * s),
    );
    let (r, _) = ui.allocate_exact_size(Vec2::new(g.size().x, row_h), Sense::hover());
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
        g,
        skin.text_primary,
    );
}
