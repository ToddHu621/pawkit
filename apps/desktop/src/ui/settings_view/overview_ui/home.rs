//! 概览首页：运行态异常提示、4 列状态条、百宝袋主题桌面预览与高频快调区块。

use super::summaries::{
    any_system_alert_enabled, apply_paw_anchor_mode, apply_pet_mode_index, pet_mode_index,
    render_compact_card_row, set_all_system_alerts,
};
use super::super::directory_ui::SettingsContent;
use super::super::navigation::{entry_for, SettingGroup};
use super::super::widgets::{
    overview_kpi_strip_card, overview_pine_slider, overview_reminder_row, overview_section_header,
    overview_toggle_grid_card, paint_paw_swatch_tile, render_overview_capsule_chips_grid,
    render_overview_desktop_preview, render_overview_theme_swatches, v2_alert_banner,
    v2_card_frame, v2_row_divider, v3_apply_locate_effect, v3_expand_body, OverviewKpiItem,
    OverviewPreviewData, RowIcon,
};
use super::super::SettingsBookUi;
use crate::assist::ai_quota::AiAccountStatus;
use crate::assist::mail_otp::MailConnectionPhase;
use crate::config::{CapsuleWidget, PawAnchorMode, PawPreset, PawTab, PawTopShape, Settings};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, paint_crisp_galley, segmented_control, settings_dropdown, sfont, sfont_w,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Pos2, Sense, Vec2};

pub(in crate::ui::settings_view) struct SettingsAlert {
    pub title: String,
    pub detail: String,
    pub target: SettingGroup,
    pub is_error: bool,
}

impl SettingsBookUi {
    /// 聚合真实运行态异常（无异常时返回空，概览页不占空间）。
    pub(in crate::ui::settings_view) fn collect_actionable_alerts(
        &self,
        data: &SettingsContent<'_>,
    ) -> Vec<SettingsAlert> {
        let mut alerts = Vec::new();
        let settings = &*data.settings;

        if settings.mail_otp.enabled && matches!(data.mail.phase, MailConnectionPhase::Error) {
            let detail = data.mail.resolved_detail().trim();
            alerts.push(SettingsAlert {
                title: "邮箱验证码暂时收不到".into(),
                detail: if detail.is_empty() {
                    "请检查邮箱地址与授权码后重新测试。".into()
                } else {
                    detail.chars().take(68).collect()
                },
                target: SettingGroup::Mail,
                is_error: true,
            });
        }

        if crate::app::plugins::plugin_enabled_in_settings(settings, "ai-quota") {
            let err_acc = settings.ai_quota.enabled_accounts().into_iter().find_map(|acc| {
                match self.ai_quota_snap.statuses.get(&acc.id) {
                    Some(AiAccountStatus::Error(msg)) => Some((acc.display_name(), msg.clone())),
                    _ => None,
                }
            });
            if let Some((name, msg)) = err_acc {
                alerts.push(SettingsAlert {
                    title: format!("AI 额度「{name}」获取失败"),
                    detail: if msg.trim().is_empty() {
                        "请检查账号凭据或网络后重试。".into()
                    } else {
                        msg.chars().take(68).collect()
                    },
                    target: SettingGroup::Ai,
                    is_error: true,
                });
            }
        }

        if settings.paw_anchor_mode.is_docked() && self.saved_monitor_available == Some(false) {
            alerts.push(SettingsAlert {
                title: "百宝袋暂时显示在主屏".into(),
                detail: "保存的显示器当前不可用。可在位置设置里改用主屏。".into(),
                target: SettingGroup::BagPosition,
                is_error: false,
            });
        }

        if !self.plugin_load_errors.is_empty() {
            alerts.push(SettingsAlert {
                title: format!("有 {} 个外部插件未能加载", self.plugin_load_errors.len()),
                detail: "点击查看报错详情并检查插件清单或依赖。".into(),
                target: SettingGroup::PluginManager,
                is_error: false,
            });
        }

        if !self.theme_load_errors.is_empty() {
            alerts.push(SettingsAlert {
                title: format!("有 {} 个主题包未能加载", self.theme_load_errors.len()),
                detail: "点击查看主题包格式提示或重新导入。".into(),
                target: SettingGroup::PluginManager,
                is_error: false,
            });
        }

        if data.compat_running && !settings.render_compat_reason.is_empty() {
            alerts.push(SettingsAlert {
                title: "当前正以兼容显示模式运行".into(),
                detail: "如已解决黑框或画面异常，可在显示设置中恢复默认模式。".into(),
                target: SettingGroup::Troubleshooting,
                is_error: false,
            });
        }

        alerts
    }

    /// 渲染暖瓷松绿「概览」首页：条件异常 + 统一 4 列状态条 + 百宝袋主题实时桌面预览分栏卡 + 双栏高频快调。
    pub(in crate::ui::settings_view) fn render_overview(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
        alerts: &[SettingsAlert],
    ) {
        let mut open_target: Option<SettingGroup> = None;

        // 1. 条件异常区（无异常时完全不占空间）
        if !alerts.is_empty() {
            for alert in alerts.iter().take(2) {
                let action_label = if alert.target == SettingGroup::BagPosition {
                    "调整位置"
                } else {
                    "去修复"
                };
                if v2_alert_banner(
                    ui,
                    pal,
                    &alert.title,
                    &alert.detail,
                    action_label,
                    alert.is_error,
                ) {
                    open_target = Some(alert.target);
                }
                ui.add_space(8.0);
            }
            ui.add_space(4.0);
        }

        // 2. Row 1 — 统一 4 列 KPI 状态条卡（单张暖瓷卡 + 细竖分割线，点击直达对应设置）
        self.render_overview_status_strip(ui, pal, data, &mut open_target);
        ui.add_space(14.0);

        // 3. Row 2 — 统一「百宝袋主题」全宽交互大屏主卡（大屏拖动排序 + 响应式 1×8/2×4 材质色卡 + 条件自定义主题包）
        let header_w = ui.available_width().max(120.0);
        let is_default_order =
            data.settings.effective_capsule_order().as_slice() == CapsuleWidget::DEFAULT_ORDER;
        ui.allocate_ui_with_layout(
            Vec2::new(header_w, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_max_width(header_w);
                ui.label(
                    egui::RichText::new("百宝袋主题")
                        .font(sfont_w(TypeRole::Title2, Weight::Bold))
                        .color(pal.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if !is_default_order {
                        let lbl = "恢复默认顺序";
                        let g = ui.painter().layout_no_wrap(
                            lbl.to_owned(),
                            sfont_w(TypeRole::Callout, Weight::Medium),
                            pal.caramel,
                        );
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(g.size().x + 10.0, 22.0),
                            Sense::click(),
                        );
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, lbl)
                        });
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 6.0, pal.caramel_soft);
                        }
                        paint_crisp_galley(
                            ui.painter(),
                            r.center() - g.size() * 0.5,
                            g,
                            pal.caramel,
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            data.settings.capsule_order = CapsuleWidget::DEFAULT_ORDER.to_vec();
                            data.flags.settings_changed = true;
                        }
                    }
                    if header_w >= 500.0 {
                        ui.label(
                            egui::RichText::new("拖动顶部胶囊项可排序")
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        );
                    }
                });
            },
        );
        ui.add_space(5.0);

        let live_scale = self
            .draft_scale_pct
            .map_or(data.settings.stage_scale, |p| p as f32 / 100.0);
        let pet_mode = pet_mode_index(data.settings);
        let theme_card_w = ui.available_width().max(120.0);
        let theme_rect = egui::Frame::NONE
            .fill(pal.card_bg)
            .corner_radius(12)
            .stroke(egui::Stroke::new(1.0_f32, pal.border))
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                let inner_w = (theme_card_w - 28.0).max(80.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                let stage_h = if inner_w >= 500.0 { 166.0 } else { 152.0 };
                render_overview_desktop_preview(
                    ui,
                    pal,
                    OverviewPreviewData {
                        now: data.now,
                        settings: data.settings,
                        flags: data.flags,
                        weather: data.weather,
                        devices: data.devices,
                        ai_quota: &self.ai_quota_snap,
                        stock: &self.stock_snap,
                        theme_packs: &self.theme_packs,
                        focus_secs: self.capsule_timer,
                        media_playing: self.capsule_media_playing,
                        live_scale,
                        pet_mode,
                        desk_preview: &mut self.overview_desk_preview,
                    },
                    Vec2::new(inner_w, stage_h),
                );
                ui.add_space(10.0);
                render_overview_theme_swatches(
                    ui,
                    pal,
                    data.settings,
                    data.flags,
                    6.0,
                    8.0,
                    46.0,
                );
                if !self.theme_packs.is_empty() {
                    ui.add_space(10.0);
                    crate::ui::settings_studio::render_installed_theme_pack_chips(
                        ui,
                        pal,
                        data.settings,
                        &self.theme_packs,
                        data.flags,
                    );
                }
                ui.add_space(10.0);
                v2_row_divider(ui, pal);
                self.render_overview_theme_surface_controls(ui, pal, data);
            })
            .response
            .rect;
        let (hl, scroll) = self.locate_effect_for(SettingGroup::DesktopTheme);
        v3_apply_locate_effect(
            ui,
            theme_rect,
            hl,
            scroll,
            data.settings.paw_reduce_motion,
            pal,
        );
        ui.add_space(14.0);

        // 4. Row 3 — 平衡双栏（左「桌宠与百宝袋」| 右「日常提醒」，窄窗自动落单栏）
        let avail_w = ui.available_width().max(120.0);
        if avail_w >= 610.0 {
            let col_gap = 14.0_f32;
            let col_w = ((avail_w - col_gap) * 0.5).floor();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = col_gap;
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.set_max_width(col_w);
                    self.render_overview_pet_block(ui, pal, data);
                });
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.set_max_width(col_w);
                    self.render_overview_health_block(ui, pal, data, &mut open_target);
                });
            });
        } else {
            self.render_overview_pet_block(ui, pal, data);
            ui.add_space(14.0);
            self.render_overview_health_block(ui, pal, data, &mut open_target);
        }
        ui.add_space(14.0);

        // 5. Row 4 — 全宽紧凑「百宝袋显示」芯片条 + 原地展开的「时间与样式」详细区
        let capsule_card_rect = self.render_overview_capsule_block(ui, pal, data, &mut open_target);
        let capsule_expanded = self.is_group_expanded(SettingGroup::Capsule);
        let capsule_locate_rect = if capsule_expanded {
            ui.add_space(10.0);
            ui.scope(|ui| {
                v2_card_frame(ui, pal, |ui| {
                    v3_expand_body(
                        ui,
                        pal,
                        ("body", SettingGroup::Capsule),
                        true,
                        true,
                        None,
                        |ui| {
                            self.body_capsule_contents(
                                ui,
                                pal,
                                data.now,
                                data.settings,
                                data.weather,
                                data.devices,
                                data.flags,
                            );
                        },
                    );
                });
            })
            .response
            .rect
        } else {
            capsule_card_rect
        };
        let (hl, scroll) = self.locate_effect_for(SettingGroup::Capsule);
        v3_apply_locate_effect(
            ui,
            capsule_locate_rect,
            hl,
            scroll,
            data.settings.paw_reduce_motion,
            pal,
        );
        ui.add_space(14.0);

        // 6. Row 5 — 全宽紧凑「感知与少打扰」开关条
        self.render_overview_quiet_block(ui, pal, data);

        // 7. Row 6 — 「猫爪配色与动效」（收拢原「外观」页剩余的猫爪软垫配色与减少动画，彻底消除侧栏重复入口）
        ui.add_space(14.0);
        overview_section_header(ui, "猫爪配色与动效", None, pal);
        let mut paw_rect = egui::Rect::NOTHING;
        let mut motion_rect = egui::Rect::NOTHING;
        v2_card_frame(ui, pal, |ui| {
            paw_rect = ui
                .scope(|ui| {
                    ui.add_space(8.0);
                    let custom_active = data.settings.paw_preset == PawPreset::Custom
                        || self.paw_custom_color_open;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        for preset in PawPreset::PRESETS {
                            let is_sel = data.settings.paw_preset == preset;
                            if paint_paw_swatch_tile(
                                ui,
                                preset.label(),
                                preset.base_color(),
                                is_sel,
                                is_sel,
                                pal,
                            ) {
                                data.settings.paw_preset = preset;
                                self.paw_custom_color_open = false;
                                data.flags.settings_changed = true;
                            }
                        }
                        let custom_col = data.settings.paw_custom_color;
                        if paint_paw_swatch_tile(
                            ui,
                            "自定义",
                            custom_col,
                            data.settings.paw_preset == PawPreset::Custom,
                            custom_active,
                            pal,
                        ) {
                            data.settings.paw_preset = PawPreset::Custom;
                            self.paw_custom_color_open = !self.paw_custom_color_open;
                            data.flags.settings_changed = true;
                        }
                    });
                    ui.add_space(6.0);
                    v3_expand_body(
                        ui,
                        pal,
                        "cat5_paw_custom_color",
                        custom_active,
                        true,
                        None,
                        |ui| {
                            self.body_paw_custom_color(ui, pal, data.settings, data.flags);
                        },
                    );
                })
                .response
                .rect;

            v2_row_divider(ui, pal);
            motion_rect = ui
                .scope(|ui| {
                    render_compact_card_row(
                        ui,
                        pal,
                        "减少动画",
                        "减弱胶囊变形、弹窗与微动效",
                        |ui| {
                            if animated_switch(
                                ui,
                                "ov_reduce_motion_sw",
                                &mut data.settings.paw_reduce_motion,
                                pal.caramel,
                                pal,
                            ) {
                                data.flags.settings_changed = true;
                            }
                        },
                    );
                })
                .response
                .rect;
        });
        let (hl, scroll) = self.locate_effect_for(SettingGroup::PawButton);
        v3_apply_locate_effect(
            ui,
            paw_rect,
            hl,
            scroll,
            data.settings.paw_reduce_motion,
            pal,
        );
        let (hl, scroll) = self.locate_effect_for(SettingGroup::Motion);
        v3_apply_locate_effect(
            ui,
            motion_rect,
            hl,
            scroll,
            data.settings.paw_reduce_motion,
            pal,
        );

        // 6. 最近调整过（会话内访问记录，点击直接定位展开）
        if !self.recent_details.is_empty() {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                ui.label(
                    egui::RichText::new("最近调整过：")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
                for &group in &self.recent_details {
                    if themed_chip_button(ui, entry_for(group).1, false, pal).clicked() {
                        open_target = Some(group);
                    }
                }
            });
        }

        if let Some(group) = open_target {
            self.open_setting_detail(group, None);
            ui.ctx().request_repaint();
        }
    }

    fn render_overview_theme_surface_controls(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        use chrono::Timelike;
        let minute = (data.now.hour() * 60 + data.now.minute()) as u16;
        let sys_dark = crate::ui::theme::system_prefers_dark(ui.ctx());
        let base_skin = data
            .settings
            .custom_theme_pack_id
            .as_deref()
            .and_then(|id| self.theme_packs.iter().find(|p| p.id == id))
            .map(crate::ui::theme::DesktopSkinPalette::from_theme_pack)
            .unwrap_or_else(|| {
                crate::ui::theme::DesktopSkinPalette::resolve(
                    data.settings.desktop_skin,
                    minute,
                    sys_dark,
                )
            });
        let base_pct = ((f32::from(base_skin.surface_glass.a()) / 255.0) * 100.0)
            .round()
            .clamp(45.0, 100.0) as i32;
        let has_custom_opacity = data.settings.desktop_skin_opacity_pct.is_some();
        let mut opacity_val = data
            .settings
            .desktop_skin_opacity_pct
            .map_or(base_pct, i32::from);
        let opacity_sub = if let Some(pct) = data.settings.desktop_skin_opacity_pct {
            format!("已自定义 {pct}% · 覆盖主题默认底色透明度")
        } else {
            format!("跟随主题默认（{base_pct}%）· 拖动可自由调节")
        };

        render_compact_card_row(ui, pal, "背景不透明度", &opacity_sub, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if has_custom_opacity && themed_chip_button(ui, "默认", false, pal).clicked() {
                data.settings.desktop_skin_opacity_pct = None;
                data.flags.settings_changed = true;
            }
            ui.label(
                egui::RichText::new(format!("{opacity_val}%"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(if has_custom_opacity {
                        pal.caramel
                    } else {
                        pal.muted
                    }),
            );
            let slider_w = if has_custom_opacity { 96.0 } else { 116.0 };
            let (changed, committed) = overview_pine_slider(
                ui,
                "ov_desktop_skin_opacity_slider",
                &mut opacity_val,
                45..=100,
                1,
                slider_w,
                pal,
            );
            if changed || committed {
                data.settings.desktop_skin_opacity_pct =
                    Some(opacity_val.clamp(45, 100) as u8);
                data.flags.settings_changed = true;
            }
        });

        v2_row_divider(ui, pal);
        let blur_sub = match data.settings.desktop_skin_blur_override {
            None => format!(
                "跟随主题（当前{}）· Win11 实时毛玻璃",
                if base_skin.uses_backdrop_blur {
                    "已开启模糊"
                } else {
                    "无背景模糊"
                }
            ),
            Some(true) => "已为当前主题强制开启 Win11 实时背景模糊".to_owned(),
            Some(false) => "已关闭 Win11 实时背景模糊，呈现纯净半透或实底".to_owned(),
        };
        render_compact_card_row(ui, pal, "背景模糊", &blur_sub, |ui| {
            let opts = [
                (None, "跟随"),
                (Some(true), "开启"),
                (Some(false), "关闭"),
            ];
            if segmented_control(
                ui,
                &mut data.settings.desktop_skin_blur_override,
                &opts,
                46.0,
                pal,
            ) {
                data.flags.settings_changed = true;
            }
        });

        v2_row_divider(ui, pal);
        let luma_sub = if has_custom_opacity {
            "已锁定自定义不透明度，点「默认」后自动恢复明暗自适应"
        } else {
            "开启模糊时采样周围明暗，动态增减玻璃浓度保文字清晰"
        };
        render_compact_card_row(ui, pal, "毛玻璃亮度自适应", luma_sub, |ui| {
            if animated_switch(
                ui,
                "ov_backdrop_luma_adapt_sw",
                &mut data.settings.backdrop_luma_adapt,
                pal.caramel,
                pal,
            ) {
                data.flags.settings_changed = true;
            }
        });
    }

    fn render_overview_status_strip(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &SettingsContent<'_>,
        open_target: &mut Option<SettingGroup>,
    ) {
        let s = &*data.settings;
        let water_val = format!("{} / {} 杯", data.daily.water_cups, s.water_goal_cups);
        let rhythm_val = format!(
            "{} 次 · {} 分钟",
            data.daily.stretch_breaks, data.daily.focus_minutes
        );
        let connected_bt = data.devices.iter().filter(|d| d.connected).count();
        let dev_val = format!("{connected_bt} 台");
        let dev_accent = pal.caramel;
        let dock_val = match s.paw_anchor_mode {
            PawAnchorMode::TopFixed => {
                if s.paw_top_shape == PawTopShape::Notch {
                    "固定顶部 · 刘海".to_owned()
                } else {
                    "固定顶部".to_owned()
                }
            }
            PawAnchorMode::Taskbar => "任务栏".to_owned(),
            PawAnchorMode::BesideCat => "跟随桌宠".to_owned(),
            PawAnchorMode::FreeStay => "自由停留".to_owned(),
        };

        let items = [
            OverviewKpiItem {
                id: "ov_kpi_water",
                icon: RowIcon::Tab(PawTab::Water),
                label: "今日饮水",
                value: &water_val,
                accent: pal.caramel,
            },
            OverviewKpiItem {
                id: "ov_kpi_rhythm",
                icon: RowIcon::Tab(PawTab::Sedentary),
                label: "起身与专注",
                value: &rhythm_val,
                accent: pal.caramel,
            },
            OverviewKpiItem {
                id: "ov_kpi_devices",
                icon: RowIcon::Tab(PawTab::Wireless),
                label: "蓝牙设备",
                value: &dev_val,
                accent: dev_accent,
            },
            OverviewKpiItem {
                id: "ov_kpi_dock",
                icon: RowIcon::Layers,
                label: "百宝袋停靠",
                value: &dock_val,
                accent: pal.caramel,
            },
        ];

        if let Some(idx) = overview_kpi_strip_card(ui, pal, &items) {
            match idx {
                0 => *open_target = Some(SettingGroup::Water),
                1 => *open_target = Some(SettingGroup::Sedentary),
                2 => *open_target = Some(SettingGroup::Devices),
                _ => *open_target = Some(SettingGroup::BagPosition),
            }
        }
    }

    fn render_overview_pet_block(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        overview_section_header(ui, "桌宠与百宝袋", None, pal);
        v2_card_frame(ui, pal, |ui| {
            let current = pet_mode_index(data.settings);
            let mut selected = current;
            render_compact_card_row(ui, pal, "陪伴方式", "", |ui| {
                let modes = [(0, "自由"), (1, "原地"), (2, "办公"), (3, "贴边")];
                segmented_control(ui, &mut selected, &modes, 38.0, pal);
            });
            if selected != current {
                apply_pet_mode_index(selected, data.settings, data.flags);
            }

            v2_row_divider(ui, pal);
            let anchor_opts = [
                (PawAnchorMode::TopFixed, "固定顶部"),
                (PawAnchorMode::Taskbar, "嵌入任务栏"),
                (PawAnchorMode::BesideCat, "跟随桌宠"),
                (PawAnchorMode::FreeStay, "自由停留"),
            ];
            let mut anchor = data.settings.paw_anchor_mode;
            render_compact_card_row(ui, pal, "百宝袋位置", "", |ui| {
                if settings_dropdown(ui, "ov_paw_anchor", &mut anchor, &anchor_opts, 116.0, pal) {
                    apply_paw_anchor_mode(anchor, data.settings, data.flags);
                }
            });

            if data.settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                v2_row_divider(ui, pal);
                render_compact_card_row(ui, pal, "顶部形态", "", |ui| {
                    let shape_opts = [
                        (PawTopShape::Capsule, PawTopShape::Capsule.label()),
                        (PawTopShape::Notch, PawTopShape::Notch.label()),
                    ];
                    if segmented_control(
                        ui,
                        &mut data.settings.paw_top_shape,
                        &shape_opts,
                        54.0,
                        pal,
                    ) {
                        data.flags.settings_changed = true;
                    }
                });
            }

            v2_row_divider(ui, pal);
            let committed_pct = data.settings.stage_scale_percent();
            if self.draft_scale_pct == Some(committed_pct) {
                self.draft_scale_pct = None;
            }
            let mut pct = self.draft_scale_pct.unwrap_or(committed_pct);
            render_compact_card_row(ui, pal, "桌宠大小", "", |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (pct_rect, _) = ui.allocate_exact_size(Vec2::new(38.0, 24.0), Sense::hover());
                let g = ui.painter().layout_no_wrap(
                    format!("{pct}%"),
                    sfont_w(TypeRole::Callout, Weight::Medium),
                    pal.text,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        (pct_rect.right() - g.size().x).max(pct_rect.left()),
                        pct_rect.center().y - g.size().y * 0.5,
                    ),
                    g,
                    pal.text,
                );
                let slider_w = (ui.available_width() - 8.0).clamp(84.0, 162.0);
                let (changed, dragging) = overview_pine_slider(
                    ui,
                    "ov_pet_scale_slider",
                    &mut pct,
                    Settings::STAGE_SCALE_RANGE,
                    Settings::STAGE_SCALE_STEP,
                    slider_w,
                    pal,
                );
                if changed {
                    data.flags
                        .extra_commands
                        .push(StageCommand::SetStageScalePercent(pct));
                    self.draft_scale_pct = Some(pct);
                    ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                    ui.ctx().request_repaint();
                } else if !dragging {
                    self.draft_scale_pct = None;
                }
            });
        });
    }

    fn render_overview_health_block(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
        open_target: &mut Option<SettingGroup>,
    ) {
        overview_section_header(ui, "日常提醒", None, pal);
        v2_card_frame(ui, pal, |ui| {
            let water_sched = format!("每 {} 分钟", data.settings.water_interval_mins);
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_water",
                RowIcon::Tab(PawTab::Water),
                "喝水提醒",
                &water_sched,
                &mut data.settings.water_enabled,
            );
            if t {
                data.flags.settings_changed = true;
                data.flags.schedule_changed = true;
            } else if resp.clicked() {
                *open_target = Some(SettingGroup::Water);
            }

            v2_row_divider(ui, pal);
            let sed_sched = format!("每 {} 分钟", data.settings.sedentary_mins);
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_sedentary",
                RowIcon::Tab(PawTab::Sedentary),
                "久坐提醒",
                &sed_sched,
                &mut data.settings.sedentary_enabled,
            );
            if t {
                data.flags.settings_changed = true;
                data.flags.schedule_changed = true;
            } else if resp.clicked() {
                *open_target = Some(SettingGroup::Sedentary);
            }

            v2_row_divider(ui, pal);
            let lunch_sched = format!(
                "{}-{}",
                data.settings.quiet_lunch_start, data.settings.quiet_lunch_end
            );
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_lunch",
                RowIcon::Moon,
                "午休时暂停",
                &lunch_sched,
                &mut data.settings.quiet_lunch_enabled,
            );
            if t {
                data.flags.settings_changed = true;
            } else if resp.clicked() {
                *open_target = Some(SettingGroup::Lunch);
            }

            v2_row_divider(ui, pal);
            let off_sched = data.settings.offwork_time.clone();
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_offwork",
                RowIcon::Briefcase,
                "下班提醒",
                &off_sched,
                &mut data.settings.offwork_remind_enabled,
            );
            if t {
                data.flags.settings_changed = true;
            } else if resp.clicked() {
                *open_target = Some(SettingGroup::OffWork);
            }
        });
    }

    fn render_overview_quiet_block(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        overview_section_header(ui, "感知与少打扰", None, pal);
        let mut sys_any = any_system_alert_enabled(data.settings);
        let changed = overview_toggle_grid_card(
            ui,
            pal,
            [
                (
                    "ov_fullscreen",
                    RowIcon::Fullscreen,
                    "全屏时隐藏",
                    &mut data.settings.hide_in_fullscreen,
                ),
                (
                    "ov_avoid",
                    RowIcon::WindowAvoid,
                    "窗口避让",
                    &mut data.settings.paw_top_auto_avoid,
                ),
                (
                    "ov_messages",
                    RowIcon::Message,
                    "聊天消息提醒",
                    &mut data.settings.wechat_flash_enabled,
                ),
                (
                    "ov_sys_alerts",
                    RowIcon::Keyboard,
                    "系统状态提醒",
                    &mut sys_any,
                ),
            ],
        );
        if changed[0] || changed[1] || changed[2] {
            data.flags.settings_changed = true;
        }
        if changed[3] {
            set_all_system_alerts(data.settings, sys_any);
            data.flags.settings_changed = true;
        }
    }

    fn render_overview_capsule_block(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
        open_target: &mut Option<SettingGroup>,
    ) -> egui::Rect {
        let expanded = self.is_group_expanded(SettingGroup::Capsule);
        let action = if expanded {
            "收起样式 ⌃"
        } else {
            "时间与样式 ⌄"
        };
        if overview_section_header(ui, "百宝袋显示", Some(action), pal) {
            self.toggle_group_expanded(SettingGroup::Capsule);
        }
        ui.scope(|ui| {
            if let Some(target) =
                render_overview_capsule_chips_grid(ui, pal, data.settings, data.flags)
            {
                *open_target = Some(target);
            }
        })
        .response
        .rect
    }
}
