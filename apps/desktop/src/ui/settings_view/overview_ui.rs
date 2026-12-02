//! 设置 v4（零二级页）：概览状态仪表盘与快调、全分类一页平铺（纯行 + 原地展开行 + 表单弹窗）、分类状态卡与实时摘要。

use super::directory_ui::SettingsContent;
use super::navigation::{entry_for, SettingGroup, CATEGORIES};
use super::widgets::{
    amber_tint, layout_ellipsized_line, overview_kpi_strip_card, overview_pine_slider,
    overview_reminder_row, overview_section_header, overview_toggle_grid_card,
    paint_paw_swatch_tile, purple_tint, render_overview_capsule_chips_grid,
    render_overview_desktop_preview, render_overview_theme_swatches, v2_alert_banner,
    v2_card_frame, v2_row_divider, v2_section_header, v3_apply_locate_effect, v3_expand_body,
    v3_expand_control_row, v3_expand_header_row, v3_expand_switch_row, v3_inline_not_in_bag_banner,
    v3_plain_control_row, v3_plain_switch_row, OverviewKpiItem, OverviewPreviewData, RowBadge,
    RowIcon,
};
use super::{SettingsBookUi, SettingsSyncFlags};
use crate::assist::ai_quota::AiAccountStatus;
use crate::assist::mail_otp::MailConnectionPhase;
use crate::config::{
    CapsuleWidget, PawAnchorMode, PawMusicBarMode, PawPreset, PawTab, PawTopShape, PawVisibility,
    PetDisplayMode, ReminderRoute, Settings, SettingsTheme,
};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, paint_crisp_galley, segmented_control, settings_dropdown, sfont, sfont_w,
    status_pill, themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use chrono::NaiveDate;
use eframe::egui::{self, Pos2, Sense, Vec2};

pub(super) struct SettingsAlert {
    pub title: String,
    pub detail: String,
    pub target: SettingGroup,
    pub is_error: bool,
}

impl SettingsBookUi {
    /// 聚合真实运行态异常（无异常时返回空，概览页不占空间）。
    pub(super) fn collect_actionable_alerts(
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
                title: "百宝袋原显示器未连接".into(),
                detail: "当前暂时显示在主屏，重新连接显示器后会尝试自动恢复。".into(),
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
    pub(super) fn render_overview(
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
                if v2_alert_banner(
                    ui,
                    pal,
                    &alert.title,
                    &alert.detail,
                    "去修复",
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

    /// 渲染每个分类的一级页：v3 一类一页，严格区分纯行（无箭头）、展开行（⌄）与进入行（›）。
    pub(super) fn render_category_level1(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        category_index: usize,
        data: &mut SettingsContent<'_>,
    ) {
        let mut selected: Option<(SettingGroup, Option<egui::Id>)> = None;

        // 分类顶部状态卡 / 可视化直出区
        match category_index {
            2 => {
                // 提醒与专注：顶部「今日」状态卡（取代冗余的「今天的记录」二级页）
                self.render_today_status_card(ui, pal, data);
                ui.add_space(14.0);
            }
            3 => {
                // 常用工具：顶部一行紧凑的胶囊内容摘要提示
                self.render_tools_capsule_strip(ui, pal, data, &mut selected);
                ui.add_space(12.0);
            }
            4 => {
                // 消息与设备：顶部「连接状态」状态卡
                self.render_comms_status_card(ui, pal, data, &mut selected);
                ui.add_space(14.0);
            }
            _ => {}
        }

        let category = &CATEGORIES[category_index];
        for (sec_idx, (section, groups)) in category.sections.iter().enumerate() {
            if !section.is_empty() {
                v2_section_header(ui, section, None, pal);
            }

            if category_index == 0 && *section == "养宠记录" {
                self.render_pet_care_hero_card(ui, pal, data);
                ui.add_space(10.0);
            }

            v2_card_frame(ui, pal, |ui| {
                for (row_idx, &group) in groups.iter().enumerate() {
                    if row_idx > 0 {
                        v2_row_divider(ui, pal);
                    }
                    ui.push_id(("l1_row_scope", group), |ui| {
                        self.render_level1_group_row(ui, pal, group, data, &mut selected);
                    });
                }
            });
            ui.add_space(16.0);

            // 提醒与专注：「免打扰与提醒位置」卡片下方附一条轻链接指向「窗口避让」
            if category_index == 2 && sec_idx == 1 {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                    ui.label(
                        egui::RichText::new("浏览器或指定应用遮挡时自动收起")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    if themed_chip_button(ui, "窗口避让 ›", false, pal).clicked() {
                        selected = Some((SettingGroup::BagAvoidance, None));
                    }
                });
                ui.add_space(10.0);
            }
        }

        if let Some((group, focus)) = selected {
            self.open_setting_detail(group, focus);
            ui.ctx().request_repaint();
        }
    }

    /// 提醒与专注顶部「今日」状态卡：替代原有的「今天的记录」二级页。
    fn render_today_status_card(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        v2_section_header(ui, "今日", None, pal);
        let card_rect = ui
            .scope(|ui| {
                v2_card_frame(ui, pal, |ui| {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);
                        status_pill(
                            ui,
                            &format!(
                                "喝水 {} / {} 杯",
                                data.daily.water_cups, data.settings.water_goal_cups
                            ),
                            pal.sapphire,
                            pal.sapphire_soft,
                        );
                        status_pill(
                            ui,
                            &format!("起身 {} 次", data.daily.stretch_breaks),
                            pal.sage,
                            pal.sage_soft,
                        );
                        status_pill(
                            ui,
                            &format!("专注 {} 分钟", data.daily.focus_minutes),
                            pal.coral,
                            pal.coral_soft,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if themed_chip_button(ui, "生成分享图", false, pal).clicked() {
                                data.flags.extra_commands.push(StageCommand::GenerateShareCard);
                            }
                        });
                    });
                    ui.add_space(8.0);
                });
            })
            .response
            .rect;
        let (hl, scroll) = self.locate_effect_for(SettingGroup::Today);
        v3_apply_locate_effect(
            ui,
            card_rect,
            hl,
            scroll,
            data.settings.paw_reduce_motion,
            pal,
        );
    }

    /// 常用工具顶部紧凑胶囊状态条。
    fn render_tools_capsule_strip(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &SettingsContent<'_>,
        selected: &mut Option<(SettingGroup, Option<egui::Id>)>,
    ) {
        let s = &*data.settings;
        let mut active = Vec::new();
        if s.capsule_show_clock {
            active.push("时钟");
        }
        if s.capsule_show_battery {
            active.push("电量");
        }
        if s.capsule_show_weather && s.weather_enabled {
            active.push("天气");
        }
        if s.capsule_show_ai_quota && s.ai_quota.enabled {
            active.push("AI 额度");
        }
        if s.capsule_show_wireless {
            active.push("外设");
        }
        if s.paw_music_bar_mode != PawMusicBarMode::Hidden {
            active.push("音乐");
        }
        if s.capsule_show_stock && s.stock_watch.enabled {
            active.push("行情");
        }
        let summary = if active.is_empty() {
            "百宝袋暂未开启常驻信息".to_owned()
        } else {
            format!("百宝袋常驻显示：{}", active.join(" · "))
        };
        v2_card_frame(ui, pal, |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new(summary)
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if themed_chip_button(ui, "百宝袋显示 ›", false, pal).clicked() {
                        *selected = Some((SettingGroup::Capsule, None));
                    }
                });
            });
            ui.add_space(6.0);
        });
    }

    /// 消息与设备顶部「连接状态」状态卡。
    fn render_comms_status_card(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &SettingsContent<'_>,
        selected: &mut Option<(SettingGroup, Option<egui::Id>)>,
    ) {
        let s = &*data.settings;
        let connected_bt = data.devices.iter().filter(|d| d.connected).count();
        let (mail_lbl, mail_fg, mail_bg) = if !s.mail_otp.enabled {
            ("邮箱：未开启", pal.muted, pal.control_bg)
        } else if matches!(data.mail.phase, MailConnectionPhase::Error) {
            ("邮箱：连接异常", pal.coral, pal.coral_soft)
        } else if matches!(data.mail.phase, MailConnectionPhase::Connected) {
            ("邮箱：已连接", pal.sage, pal.sage_soft)
        } else {
            ("邮箱：等待检查", pal.caramel, pal.caramel_soft)
        };
        v2_card_frame(ui, pal, |ui| {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if s.wechat_flash_enabled {
                    status_pill(ui, "聊天提醒：监听中", pal.sage, pal.sage_soft);
                } else {
                    status_pill(ui, "聊天提醒：已关闭", pal.muted, pal.control_bg);
                }
                status_pill(ui, mail_lbl, mail_fg, mail_bg);
                let bt_lbl = if connected_bt > 0 {
                    format!("无线外设：已连 {connected_bt} 台")
                } else {
                    "无线外设：暂无连接".to_owned()
                };
                status_pill(
                    ui,
                    &bt_lbl,
                    if connected_bt > 0 { pal.sapphire } else { pal.muted },
                    if connected_bt > 0 { pal.sapphire_soft } else { pal.control_bg },
                );
                if s.mail_otp.enabled && matches!(data.mail.phase, MailConnectionPhase::Error) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if themed_chip_button(ui, "检查邮箱 ›", false, pal).clicked() {
                            *selected = Some((SettingGroup::Mail, None));
                        }
                    });
                }
            });
            ui.add_space(8.0);
        });
    }

    /// 桌宠页「养宠记录」区块顶部的「爱宠资料」可展开名片卡（唯一入口，点击原地展开编辑）。
    fn render_pet_care_hero_card(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        let name = if data.settings.profile.name.trim().is_empty() {
            "未命名爱宠".to_owned()
        } else {
            data.settings.profile.name.trim().to_owned()
        };
        let days_text = NaiveDate::parse_from_str(data.settings.profile.home_date.trim(), "%Y-%m-%d")
            .ok()
            .map(|d| (data.now.date_naive() - d).num_days().max(0))
            .map(|d| format!("已陪伴 {d} 天"));
        let next_care = data
            .settings
            .care_tasks
            .iter()
            .map(|t| t.title.as_str())
            .next()
            .map(|t| format!("护理项：{t}"))
            .unwrap_or_else(|| "尚未添加周期护理提醒".into());
        let sub = match days_text {
            Some(d) => format!("{d} · {next_care}"),
            None => next_care,
        };
        let pill = if data.settings.profile.weight_kg > 0.0 {
            Some(("已建档", pal.sage, pal.sage_soft))
        } else {
            None
        };
        let expanded = self.is_group_expanded(SettingGroup::Profile);
        v2_card_frame(ui, pal, |ui| {
            let (clicked, row_rect) = v3_expand_header_row(
                ui,
                pal,
                "care_hero_profile",
                Some(RowBadge {
                    icon: RowIcon::Tab(PawTab::Care),
                    fg: pal.caramel,
                    bg: pal.caramel_soft,
                }),
                &name,
                &sub,
                pill,
                expanded,
            );
            if clicked {
                self.toggle_group_expanded(SettingGroup::Profile);
            }
            let (hl, scroll) = self.locate_effect_for(SettingGroup::Profile);
            v3_apply_locate_effect(
                ui,
                row_rect,
                hl,
                scroll,
                data.settings.paw_reduce_motion,
                pal,
            );
            let now_expanded = self.is_group_expanded(SettingGroup::Profile);
            v3_expand_body(ui, pal, "care_hero_profile_body", now_expanded, true, None, |ui| {
                self.body_pet_identity(
                    ui,
                    pal,
                    data.now.date_naive(),
                    data.settings,
                    data.flags,
                );
            });
        });
    }

    /// 展开行顶部按需渲染 1 行「尚未加入百宝袋」提醒条（仅当该功能尚未加入百宝袋时出现，绝不占常驻空间）。
    fn maybe_render_inline_bag_banner(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        data: &mut SettingsContent<'_>,
    ) {
        let Some(tab) = group.bag_tab() else {
            return;
        };
        if data.settings.effective_paw_enabled_tabs().contains(&tab) {
            return;
        }
        if v3_inline_not_in_bag_banner(ui, pal, "加入后可在百宝袋快速打开") {
            let mut tabs = data.settings.effective_paw_enabled_tabs();
            if !tabs.contains(&tab) {
                tabs.push(tab);
            }
            data.settings.paw_enabled_tabs = tabs.clone();
            data.settings.sanitize();
            data.flags.settings_changed = true;
            data.flags
                .extra_commands
                .push(StageCommand::ApplyPawTabPreset(tabs));
            self.save_feedback = Some((
                true,
                format!("已将「{}」加入百宝袋", tab.label()),
                std::time::Instant::now(),
            ));
        }
        ui.add_space(6.0);
    }

    /// 单个 `SettingGroup` 在分类一级页的渲染：
    /// - `Plain`：纯行，无箭头
    /// - `InlineExpand`：原地展开行（`⌄`/`⌃`，默认收起，首次开启开关自动展开一次）
    /// - `DetailPage`：保留兼容（全量收平后当前为 0 个二级详情页）
    fn render_level1_group_row(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        data: &mut SettingsContent<'_>,
        selected: &mut Option<(SettingGroup, Option<egui::Id>)>,
    ) {
        use SettingGroup::*;
        let title = entry_for(group).1;
        let summary = live_topic_summary(group, data);
        let badge = group_row_badge(group, pal);
        let reduce_motion = data.settings.paw_reduce_motion;

        let row_rect = match group {
            // ==================== Cat 0: 桌宠 ====================
            Character => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_petpacks(ui, pal, data.settings, data.flags);
                });
                rect
            }
            PetDisplay => {
                let current = pet_mode_index(data.settings);
                let mut next = current;
                let expanded = self.is_group_expanded(group);
                let (toggle_exp, rect) = v3_expand_control_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    expanded,
                    |ui| {
                        let modes = [(0, "自由"), (1, "原地"), (2, "办公"), (3, "贴边")];
                        segmented_control(ui, &mut next, &modes, 44.0, pal);
                    },
                );
                if next != current {
                    apply_pet_mode_index(next, data.settings, data.flags);
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_stage_mode_and_scale(ui, pal, data.settings, data.flags);
                });
                rect
            }
            Personality => {
                let opts = crate::config::Personality::ALL.map(|p| (p, p.label()));
                v3_plain_control_row(ui, pal, ("l1", group), badge, title, &summary, |ui| {
                    if segmented_control(
                        ui,
                        &mut data.settings.profile.personality,
                        &opts,
                        46.0,
                        pal,
                    ) {
                        data.flags.settings_changed = true;
                    }
                })
            }
            Actions => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    Some(("点播 14 种动作", pal.muted, pal.control_bg)),
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_action_jukebox(ui, pal, data.settings, data.flags);
                });
                rect
            }

            // ==================== Cat 1: 百宝袋与胶囊 ====================
            BagPosition => {
                let opts = [
                    (PawAnchorMode::BesideCat, "跟随桌宠"),
                    (PawAnchorMode::FreeStay, "自由停留"),
                    (PawAnchorMode::TopFixed, "固定顶部"),
                    (PawAnchorMode::Taskbar, "嵌入任务栏"),
                ];
                let mut anchor = data.settings.paw_anchor_mode;
                let expanded = self.is_group_expanded(group);
                let (toggle_exp, rect) = v3_expand_control_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    expanded,
                    |ui| {
                        if settings_dropdown(ui, "l1_paw_anchor", &mut anchor, &opts, 126.0, pal) {
                            apply_paw_anchor_mode(anchor, data.settings, data.flags);
                        }
                    },
                );
                if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_paw_position(ui, pal, data.settings, data.flags);
                });
                rect
            }
            BagPages => ui
                .scope(|ui| {
                    ui.add_space(6.0);
                    self.body_paw_pages(ui, pal, data.settings, data.flags);
                    ui.add_space(6.0);
                })
                .response
                .rect,
            Capsule => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_capsule_contents(
                        ui,
                        pal,
                        data.now,
                        data.settings,
                        data.weather,
                        data.devices,
                        data.flags,
                    );
                });
                rect
            }
            BagAvoidance => {
                let was_on = data.settings.paw_top_auto_avoid;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.paw_top_auto_avoid,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.paw_top_auto_avoid {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.paw_top_auto_avoid;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启上方开关后，浏览器和指定应用覆盖顶部时会自动缩成细条"),
                    |ui| {
                        data.flags.settings_changed |=
                            self.avoidance_picker.render_inline_body(ui, pal, data.settings);
                    },
                );
                rect
            }

            // ==================== Cat 2: 提醒与专注 ====================
            Water => {
                let was_on = data.settings.water_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.water_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    data.flags.schedule_changed = true;
                    if !was_on && data.settings.water_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.water_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启喝水提醒后，将按以下间隔定时提醒"),
                    |ui| {
                        self.body_hydration(ui, pal, data.settings, data.daily, data.flags);
                    },
                );
                rect
            }
            Sedentary => {
                let was_on = data.settings.sedentary_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.sedentary_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    data.flags.schedule_changed = true;
                    if !was_on && data.settings.sedentary_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.sedentary_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启久坐提醒后，将按以下时长提醒起身活动"),
                    |ui| {
                        self.body_sedentary(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            Focus => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    Some(("在百宝袋开始", pal.muted, pal.control_bg)),
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_focus(ui, pal, data.settings, data.flags);
                });
                rect
            }
            OffWork => {
                let was_on = data.settings.offwork_remind_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.offwork_remind_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.offwork_remind_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.offwork_remind_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启后每天到点提醒准时下班"),
                    |ui| {
                        self.body_offwork_reminders(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            Fullscreen => {
                let (t, rect) = v3_plain_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.hide_in_fullscreen,
                );
                if t {
                    data.flags.settings_changed = true;
                }
                rect
            }
            Lunch => {
                let was_on = data.settings.quiet_lunch_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.quiet_lunch_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.quiet_lunch_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.quiet_lunch_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启后在以下午休时段暂停喝水和久坐提醒"),
                    |ui| {
                        self.body_lunch(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            ReminderRouting => {
                let opts = [
                    (ReminderRoute::Recommended, "推荐"),
                    (ReminderRoute::Bag, "百宝袋"),
                    (ReminderRoute::Pet, "桌宠"),
                    (ReminderRoute::Both, "都要"),
                ];
                let expanded = self.is_group_expanded(group);
                let (toggle_exp, rect) = v3_expand_control_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    expanded,
                    |ui| {
                        if segmented_control(
                            ui,
                            &mut data.settings.reminder_routing.default,
                            &opts,
                            44.0,
                            pal,
                        ) {
                            data.flags.settings_changed = true;
                        }
                    },
                );
                if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_reminder_routing(ui, pal, data.settings, data.flags);
                });
                rect
            }

            // ==================== Cat 3: 常用工具 ====================
            Lyrics => {
                let was_on = data.settings.lyrics_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.lyrics_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    data.flags.lyrics_changed = true;
                    if !was_on && data.settings.lyrics_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.lyrics_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启歌词后，联网匹配、翻译与时间偏移会同步生效"),
                    |ui| {
                        self.body_lyrics(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            Weather => {
                let was_on = data.settings.weather_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.weather_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    data.flags.weather_changed = true;
                    if !was_on && data.settings.weather_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.weather_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启天气后，将按以下城市更新实况与预警"),
                    |ui| {
                        self.body_dual_weather(
                            ui,
                            pal,
                            data.settings,
                            data.weather,
                            data.flags,
                        );
                    },
                );
                rect
            }
            Calendar => {
                let was_on = data.settings.calendar_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.calendar_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    data.flags.calendar_changed = true;
                    if !was_on && data.settings.calendar_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.calendar_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启日历后，本地日程、订阅与会前提醒将自动同步"),
                    |ui| {
                        self.body_calendar(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            Todos => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_todos(ui, pal, data.now, data.daily, data.flags);
                });
                rect
            }
            Shelf => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_yarn_shelf(ui, pal, data.daily, data.flags);
                });
                rect
            }
            Ai => {
                let ai_quota_active =
                    crate::app::plugins::plugin_enabled_in_settings(data.settings, "ai-quota");
                let ai_sessions_active =
                    crate::app::plugins::plugin_enabled_in_settings(data.settings, "ai-sessions");
                let was_on = ai_quota_active || ai_sessions_active;
                let mut any_ai_on = was_on;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut any_ai_on,
                    expanded,
                );
                if t {
                    if any_ai_on {
                        crate::app::plugins::set_plugin_enabled_in_settings(
                            data.settings,
                            "ai-quota",
                            true,
                        );
                        data.flags.ai_quota_changed = true;
                        if !was_on {
                            self.expand_group(group);
                        }
                    } else {
                        if ai_quota_active {
                            crate::app::plugins::set_plugin_enabled_in_settings(
                                data.settings,
                                "ai-quota",
                                false,
                            );
                            data.flags.ai_quota_changed = true;
                        }
                        if ai_sessions_active {
                            crate::app::plugins::set_plugin_enabled_in_settings(
                                data.settings,
                                "ai-sessions",
                                false,
                            );
                            data.flags.ai_sessions_changed = true;
                        }
                    }
                    data.flags.plugins_changed = true;
                    data.flags.settings_changed = true;
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_ai_quota(ui, pal, data.settings, data.flags);
                });
                rect
            }
            Clipboard => {
                let count = data.clip_svc.lock().items.len();
                let mut clear_now = false;
                let rect =
                    v3_plain_control_row(ui, pal, ("l1", group), badge, title, &summary, |ui| {
                        if animated_switch(
                            ui,
                            "l1_safe_clipboard_sw",
                            &mut data.settings.safe_clipboard_enabled,
                            pal.caramel,
                            pal,
                        ) {
                            data.flags.settings_changed = true;
                            data.flags.clipboard_changed = true;
                        }
                        if count > 0
                            && self.confirm_danger_chip(
                                ui,
                                "l1-clip-clear-recent",
                                "清空非常用记录",
                                "确认清空？",
                                pal,
                            )
                        {
                            clear_now = true;
                        }
                    });
                if clear_now {
                    data.clip_svc.lock().clear_recent();
                }
                rect
            }
            StockWatch => {
                let was_on = data.settings.stock_watch.enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.stock_watch.enabled,
                    expanded,
                );
                if t {
                    let now_on = data.settings.stock_watch.enabled;
                    data.flags
                        .extra_commands
                        .push(StageCommand::SetStockWatchEnabled(now_on));
                    data.flags.settings_changed = true;
                    data.flags.stock_watch_changed = true;
                    if !was_on && now_on {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                let enabled = data.settings.stock_watch.enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启今日行情后，以下常驻行情标的配置会自动生效"),
                    |ui| {
                        self.body_stock_watch(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }

            // ==================== Cat 4: 消息与设备 ====================
            Messages => {
                let was_on = data.settings.wechat_flash_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.wechat_flash_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.wechat_flash_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.wechat_flash_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启聊天消息提醒后，可选择监听应用、提醒位置与微信唤起方式"),
                    |ui| {
                        self.body_messenger_alerts(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }
            Mail => {
                let has_email = !data.settings.mail_otp.email.trim().is_empty();
                let expanded = self.is_group_expanded(group);
                let rect = if has_email {
                    let was_on = data.settings.mail_otp.enabled;
                    let (t, toggle_exp, r) = v3_expand_switch_row(
                        ui,
                        pal,
                        ("l1", group),
                        badge,
                        title,
                        &summary,
                        &mut data.settings.mail_otp.enabled,
                        expanded,
                    );
                    if t {
                        data.flags.settings_changed = true;
                        data.flags.mail_changed = true;
                        if !was_on && data.settings.mail_otp.enabled {
                            self.expand_group(group);
                        }
                    } else if toggle_exp {
                        self.toggle_group_expanded(group);
                    }
                    r
                } else {
                    let (clicked, r) = v3_expand_header_row(
                        ui,
                        pal,
                        ("l1", group),
                        badge,
                        title,
                        &summary,
                        Some(("去连接", pal.caramel, pal.caramel_soft)),
                        expanded,
                    );
                    if clicked {
                        self.toggle_group_expanded(group);
                    }
                    r
                };
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_mail_otp(ui, pal, data.settings, data.mail, data.flags);
                });
                rect
            }
            Devices => {
                let conn = data.devices.iter().filter(|d| d.connected).count();
                let pill = if conn > 0 {
                    Some(("已连接", pal.sage, pal.sage_soft))
                } else {
                    None
                };
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    pill,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_bluetooth_battery(
                        ui,
                        pal,
                        data.settings,
                        data.devices,
                        data.flags,
                    );
                });
                rect
            }
            SystemAlerts => {
                let was_any = any_system_alert_enabled(data.settings);
                let mut any_on = was_any;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut any_on,
                    expanded,
                );
                if t {
                    set_all_system_alerts(data.settings, any_on);
                    data.flags.settings_changed = true;
                    if !was_any && any_on {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_system_alerts(ui, pal, data.settings, data.flags);
                });
                rect
            }

            // ==================== Cat 0（养宠记录区块） ====================
            Care => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                if now_exp {
                    self.maybe_render_inline_bag_banner(ui, pal, group, data);
                }
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_care_tasks(ui, pal, data.now, data.settings, data.flags);
                });
                rect
            }
            Food => {
                let was_on = data.settings.food.enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.food.enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.food.enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.food.enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启口粮余量估算后，可提前提醒补货"),
                    |ui| {
                        self.body_food_tracker(
                            ui,
                            pal,
                            data.now.date_naive(),
                            data.settings,
                            data.flags,
                        );
                    },
                );
                rect
            }

            // ==================== Cat 5: 外观 ====================
            WindowTheme => {
                let opts = [
                    (SettingsTheme::CreamLight, "浅色"),
                    (SettingsTheme::MochaDark, "深色"),
                    (SettingsTheme::System, "跟随系统"),
                ];
                v3_plain_control_row(ui, pal, ("l1", group), badge, title, &summary, |ui| {
                    if segmented_control(
                        ui,
                        &mut data.settings.settings_theme,
                        &opts,
                        54.0,
                        pal,
                    ) {
                        data.flags.settings_changed = true;
                    }
                })
            }
            Motion => {
                let (t, rect) = v3_plain_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.paw_reduce_motion,
                );
                if t {
                    data.flags.settings_changed = true;
                }
                rect
            }

            // ==================== Cat 6: 通用与扩展 ====================
            Startup => {
                let mut auto = data.autostart;
                let (t, rect) = v3_plain_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut auto,
                );
                if t {
                    data.flags.toggle_autostart = Some(auto);
                }
                rect
            }
            About => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_about_and_reset(ui, pal, data.settings, data.flags);
                });
                rect
            }
            NoticeApi => {
                let was_on = data.settings.notice_api_enabled;
                let expanded = self.is_group_expanded(group);
                let (t, toggle_exp, rect) = v3_expand_switch_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    &mut data.settings.notice_api_enabled,
                    expanded,
                );
                if t {
                    data.flags.settings_changed = true;
                    if !was_on && data.settings.notice_api_enabled {
                        self.expand_group(group);
                    }
                } else if toggle_exp {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                let enabled = data.settings.notice_api_enabled;
                v3_expand_body(
                    ui,
                    pal,
                    ("body", group),
                    now_exp,
                    enabled,
                    Some("开启本机通知接口后，外部脚本即可通过以下令牌推送轻提醒"),
                    |ui| {
                        self.body_notice_api(ui, pal, data.settings, data.flags);
                    },
                );
                rect
            }

            PluginManager => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_plugin_manager(ui, pal, data.settings, data.flags);
                });
                rect
            }
            Troubleshooting => {
                let expanded = self.is_group_expanded(group);
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &summary,
                    None,
                    expanded,
                );
                if clicked {
                    self.toggle_group_expanded(group);
                }
                let now_exp = self.is_group_expanded(group);
                v3_expand_body(ui, pal, ("body", group), now_exp, true, None, |ui| {
                    self.body_graphics_and_storage(
                        ui,
                        pal,
                        data.settings,
                        data.compat_running,
                        data.flags,
                    );
                });
                rect
            }
            _ => {
                let _ = selected;
                egui::Rect::NOTHING
            }
        };

        let (hl, scroll) = self.locate_effect_for(group);
        v3_apply_locate_effect(ui, row_rect, hl, scroll, reduce_motion, pal);
    }
}

/// 概览卡片内的紧凑水平控制行（窄于 285px 时自动垂直换行；带副标题时按右侧控件真实宽度动态留足文本区，杜绝截断与水平溢出）。
fn render_compact_card_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    title: &str,
    subtitle: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width().max(100.0);
    if w < 285.0 {
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.add_space(5.0);
            ui.label(
                egui::RichText::new(title)
                    .font(sfont(TypeRole::Body))
                    .color(pal.text),
            );
            if !subtitle.is_empty() {
                ui.label(
                    egui::RichText::new(subtitle)
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
            }
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                add_control(ui);
            });
            ui.add_space(5.0);
        });
        return;
    }

    if !subtitle.is_empty() {
        let row_h = 46.0_f32;
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
        let right_max_w = (w - 108.0).max(72.0);
        let right_rect = egui::Rect::from_min_max(
            Pos2::new(row_rect.right() - right_max_w, row_rect.top()),
            row_rect.max,
        );
        let mut right_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("compact_row_ctl", title))
                .max_rect(right_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ctl_rect = right_ui.scope(add_control).response.rect;

        let left_w = (ctl_rect.left() - row_rect.left() - 12.0).max(96.0);
        let text_left = row_rect.left() + 4.0;
        let text_right = (row_rect.left() + left_w)
            .min(ctl_rect.left() - 6.0)
            .max(text_left + 48.0);
        let max_text_w = (text_right - text_left).max(48.0);
        let clip = ui.painter().clip_rect().intersect(egui::Rect::from_min_max(
            Pos2::new(row_rect.left(), row_rect.top()),
            Pos2::new(text_right + 1.0, row_rect.bottom()),
        ));
        let p = ui.painter().with_clip_rect(clip);
        let gt = layout_ellipsized_line(&p, title, sfont(TypeRole::Body), pal.text, max_text_w);
        let gs =
            layout_ellipsized_line(&p, subtitle, sfont(TypeRole::Footnote), pal.muted, max_text_w);
        let total_h = gt.size().y + 2.0 + gs.size().y;
        let top_y = row_rect.center().y - total_h * 0.5;
        let sub_y = top_y + gt.size().y + 2.0;
        paint_crisp_galley(&p, Pos2::new(text_left, top_y), gt, pal.text);
        paint_crisp_galley(&p, Pos2::new(text_left, sub_y), gs, pal.muted);
        return;
    }

    ui.allocate_ui_with_layout(
        Vec2::new(w, 45.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(w);
            let label_w = (w * 0.34).clamp(76.0, 128.0);
            let (lr, _) = ui.allocate_exact_size(Vec2::new(label_w, 45.0), Sense::hover());
            let clip = ui.painter().clip_rect().intersect(lr);
            let p = ui.painter().with_clip_rect(clip);
            let g = layout_ellipsized_line(
                &p,
                title,
                sfont(TypeRole::Body),
                pal.text,
                (lr.width() - 6.0).max(24.0),
            );
            paint_crisp_galley(
                &p,
                Pos2::new(lr.left() + 4.0, lr.center().y - g.size().y * 0.5),
                g,
                pal.text,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add_control);
        },
    );
}

fn any_system_alert_enabled(s: &Settings) -> bool {
    s.system_status_remind
        || s.ime_switch_remind
        || s.privacy_device_remind
        || s.network_status_remind
        || s.power_status_remind
        || s.audio_output_remind
        || s.usb_device_remind
        || s.display_change_remind
}

fn set_all_system_alerts(s: &mut Settings, on: bool) {
    s.system_status_remind = on;
    s.ime_switch_remind = on;
    s.privacy_device_remind = on;
    s.network_status_remind = on;
    s.power_status_remind = on;
    s.audio_output_remind = on;
    s.usb_device_remind = on;
    s.display_change_remind = on;
}

pub(super) fn pet_mode_index(settings: &Settings) -> usize {
    match settings.pet_display_mode() {
        PetDisplayMode::Office => 2,
        PetDisplayMode::Docked => 3,
        _ => usize::from(settings.compact_mode),
    }
}

pub(super) fn apply_pet_mode_index(
    selected: usize,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) {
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

pub(super) fn apply_paw_anchor_mode(
    anchor: PawAnchorMode,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) {
    match anchor {
        PawAnchorMode::BesideCat => flags.extra_commands.push(StageCommand::ReturnPawToCat),
        PawAnchorMode::TopFixed => flags.extra_commands.push(StageCommand::SnapPawToTop),
        PawAnchorMode::Taskbar => flags.extra_commands.push(StageCommand::SnapPawToTaskbar),
        PawAnchorMode::FreeStay => {
            settings.paw_anchor_mode = PawAnchorMode::FreeStay;
            flags.settings_changed = true;
        }
    }
}

fn group_row_badge(group: SettingGroup, pal: &SettingsPalette) -> Option<RowBadge> {
    use SettingGroup::*;
    let (p_fg, p_bg) = purple_tint(pal);
    let (a_fg, a_bg) = amber_tint(pal);
    Some(match group {
        Water => RowBadge { icon: RowIcon::Tab(PawTab::Water), fg: pal.sapphire, bg: pal.sapphire_soft },
        Sedentary => RowBadge { icon: RowIcon::Tab(PawTab::Sedentary), fg: pal.sage, bg: pal.sage_soft },
        Focus => RowBadge { icon: RowIcon::Tab(PawTab::Focus), fg: pal.coral, bg: pal.coral_soft },
        Lunch => RowBadge { icon: RowIcon::Moon, fg: p_fg, bg: p_bg },
        OffWork => RowBadge { icon: RowIcon::Briefcase, fg: a_fg, bg: a_bg },
        Today => RowBadge { icon: RowIcon::Chart, fg: pal.caramel, bg: pal.caramel_soft },
        Lyrics => RowBadge { icon: RowIcon::Tab(PawTab::Music), fg: pal.caramel, bg: pal.caramel_soft },
        Weather => RowBadge { icon: RowIcon::Tab(PawTab::Weather), fg: pal.sapphire, bg: pal.sapphire_soft },
        Calendar => RowBadge { icon: RowIcon::Tab(PawTab::Calendar), fg: pal.coral, bg: pal.coral_soft },
        Todos => RowBadge { icon: RowIcon::Tab(PawTab::Todo), fg: pal.sage, bg: pal.sage_soft },
        Clipboard => RowBadge { icon: RowIcon::Tab(PawTab::Clipboard), fg: pal.muted, bg: pal.control_bg },
        Shelf => RowBadge { icon: RowIcon::Tab(PawTab::Shelf), fg: pal.sage, bg: pal.sage_soft },
        StockWatch => RowBadge { icon: RowIcon::Tab(PawTab::Stock), fg: pal.coral, bg: pal.coral_soft },
        Ai => RowBadge { icon: RowIcon::Tab(PawTab::AiQuota), fg: p_fg, bg: p_bg },
        Messages => RowBadge { icon: RowIcon::Message, fg: pal.sage, bg: pal.sage_soft },
        Mail => RowBadge { icon: RowIcon::Tab(PawTab::Mail), fg: a_fg, bg: a_bg },
        Devices => RowBadge { icon: RowIcon::Tab(PawTab::Wireless), fg: pal.sapphire, bg: pal.sapphire_soft },
        SystemAlerts => RowBadge { icon: RowIcon::Bell, fg: pal.muted, bg: pal.control_bg },
        _ => return None,
    })
}

/// 全部 42 个主题的实时动态摘要（不再出现「选择/调整××」这类静态废话）。
pub(super) fn live_topic_summary(group: SettingGroup, data: &SettingsContent<'_>) -> String {
    use SettingGroup::*;
    let s = &*data.settings;
    match group {
        Character => {
            let name = if s.profile.name.trim().is_empty() { "进宝" } else { s.profile.name.trim() };
            let breed = s.profile.breed.trim();
            if breed.is_empty() {
                format!("当前角色：{name}")
            } else {
                format!("当前：{name} · {breed}")
            }
        }
        Profile => {
            let mut parts = vec![if s.profile.name.trim().is_empty() {
                "未命名".to_owned()
            } else {
                s.profile.name.trim().to_owned()
            }];
            if !s.profile.breed.trim().is_empty() {
                parts.push(s.profile.breed.trim().to_owned());
            }
            if s.profile.weight_kg > 0.0 {
                parts.push(format!("{:.1} kg", s.profile.weight_kg));
            }
            parts.join(" · ")
        }
        PetDisplay => format!(
            "{} · 缩放 {}%{}",
            match pet_mode_index(s) {
                0 => "自由活动",
                1 => "原地陪伴",
                2 => "办公模式",
                _ => "贴在屏幕边缘",
            },
            s.stage_scale_percent(),
            if s.topmost { " · 置顶" } else { "" }
        ),
        Personality => format!(
            "{} · {}",
            s.profile.personality.label(),
            s.profile.personality.trait_summary()
        ),
        Actions => format!(
            "14 种动作可点播 · {}",
            if s.auto_schedule { "允许自己活动" } else { "仅手动触发" }
        ),
        BagPosition => {
            let anchor_desc = if s.paw_anchor_mode == PawAnchorMode::TopFixed {
                format!("{}（{}）", s.paw_anchor_mode.label(), s.paw_top_shape.label())
            } else {
                s.paw_anchor_mode.label().to_owned()
            };
            format!(
                "{anchor_desc} · {} · {}",
                if s.paw_capsule_hover_expand { "悬停展开" } else { "点击展开" },
                match s.paw_visibility {
                    PawVisibility::Always => "始终显示",
                    PawVisibility::NearHover => "靠近显示",
                    PawVisibility::Hidden => "已隐藏",
                }
            )
        }
        BagPages => format!(
            "已选 {} 个工具 · 默认打开「{}」",
            s.effective_paw_enabled_tabs().len(),
            s.paw_default_tab.label()
        ),
        Capsule => {
            let on_cnt = usize::from(s.capsule_show_clock)
                + usize::from(s.capsule_show_battery)
                + usize::from(s.capsule_show_weather && s.weather_enabled)
                + usize::from(s.capsule_show_wireless)
                + usize::from(s.capsule_show_ai_quota && s.ai_quota.enabled)
                + usize::from(s.paw_music_bar_mode != PawMusicBarMode::Hidden)
                + usize::from(s.capsule_show_stock && s.stock_watch.enabled);
            format!("已开启 {on_cnt} 项常驻显示 · 可调整排序与设备样式")
        }
        BagAvoidance => {
            if s.paw_top_auto_avoid {
                format!(
                    "已开启 · {} · {} 个指定应用",
                    if s.paw_top_avoid_browsers { "含常用浏览器" } else { "不含浏览器" },
                    s.paw_top_avoid_apps.len()
                )
            } else {
                "已关闭 · 窗口覆盖时保持展开".into()
            }
        }
        BagAnimation => format!(
            "图标提醒：{} · 自由停留回位：{}",
            if s.paw_treasure_bag_events { "开" } else { "关" },
            if s.paw_free_return_mins == 0 {
                "不自动回".into()
            } else {
                format!("{} 分钟", s.paw_free_return_mins)
            }
        ),
        PawButton => format!(
            "当前：{} ({})",
            s.paw_preset.label(),
            s.effective_paw_color().to_hex()
        ),
        DesktopTheme => format!(
            "当前：{}{}",
            s.desktop_skin.label(),
            if s.custom_theme_pack_id.is_some() { "（自定义主题包）" } else { "" }
        ),
        WindowTheme => format!("当前：{} · 只改变这个窗口", s.settings_theme.label()),
        Motion => if s.paw_reduce_motion {
            "已开启 · 已减弱百宝袋与设置页过渡动画"
        } else {
            "已关闭 · 正常播放顺滑过渡动画"
        }
        .into(),
        ReminderRouting => {
            let custom = [
                s.reminder_routing.messages,
                s.reminder_routing.health,
                s.reminder_routing.calendar,
            ]
            .into_iter()
            .flatten()
            .count();
            if custom == 0 {
                format!("默认在「{}」显示", s.reminder_routing.default.label())
            } else {
                format!(
                    "默认「{}」· 已单独指定 {custom} 类",
                    s.reminder_routing.default.label()
                )
            }
        }
        Messages => {
            if s.wechat_flash_enabled {
                let enabled_apps = s.enabled_messenger_clients();
                if enabled_apps.is_empty() {
                    "已开启 · 尚未勾选监听应用".into()
                } else {
                    let names = enabled_apps
                        .iter()
                        .map(|c| match c {
                            crate::assist::MessengerClient::WeCom => "企微",
                            other => other.name(),
                        })
                        .collect::<Vec<_>>()
                        .join("/");
                    let wake = if s.wechat_shortcut_enabled {
                        format!(" · 快捷键 {}", s.wechat_shortcut)
                    } else if s.wechat_tray_open {
                        " · 支持托盘唤起".into()
                    } else {
                        String::new()
                    };
                    format!("已开启 · {names}{wake}")
                }
            } else {
                "已关闭 · 不提醒聊天应用新消息".into()
            }
        }
        Mail => {
            if s.mail_otp.email.trim().is_empty() {
                "尚未连接邮箱 · 展开填写邮箱与授权码即可启用".into()
            } else if s.mail_otp.enabled {
                format!(
                    "已开启 · {} · {}",
                    s.mail_otp.provider.label(),
                    data.mail.badge_text
                )
            } else {
                format!("已配置 {} · 提醒已关闭", s.mail_otp.provider.label())
            }
        }
        Devices => {
            let conn = data.devices.iter().filter(|d| d.connected).count();
            let alerts = usize::from(s.bluetooth_connection_remind)
                + usize::from(s.bluetooth_battery_remind);
            format!("{conn} 台已连接 · {alerts} 项提醒已开启")
        }
        SystemAlerts => {
            let mut on = Vec::new();
            if s.system_status_remind {
                on.push("音量与键位");
            }
            if s.ime_switch_remind {
                on.push("输入法");
            }
            if s.privacy_device_remind {
                on.push("麦摄隐私");
            }
            if s.network_status_remind {
                on.push("网络");
            }
            if s.power_status_remind {
                on.push("电源");
            }
            if s.audio_output_remind {
                on.push("音频输出");
            }
            if s.usb_device_remind {
                on.push("U盘");
            }
            if s.display_change_remind {
                on.push("外接屏");
            }
            if on.is_empty() {
                "已全部关闭".into()
            } else if on.len() == 8 {
                "已开启全部 8 项系统感知提醒".into()
            } else if on.len() <= 3 {
                format!("已开启：{}", on.join(" · "))
            } else {
                format!("已开启 {} 项：{} 等", on.len(), on[..3].join(" · "))
            }
        }
        OffWork => {
            if s.offwork_remind_enabled {
                format!("已开启 · 每天 {} 准点提醒", s.offwork_time)
            } else {
                format!("已关闭 · 预设时间 {}", s.offwork_time)
            }
        }
        Water => {
            if s.water_enabled {
                format!(
                    "每 {} 分钟 · 每杯 {} 毫升 · 目标 {} 杯",
                    s.water_interval_mins, s.water_cup_ml, s.water_goal_cups
                )
            } else {
                format!("提醒已关闭 · 今日已喝 {} 杯", data.daily.water_cups)
            }
        }
        Sedentary => {
            if s.sedentary_enabled {
                format!("坐满 {} 分钟提醒起身 · 今日已起身 {} 次", s.sedentary_mins, data.daily.stretch_breaks)
            } else {
                "提醒已关闭".into()
            }
        }
        Focus => format!(
            "专注 {} 分钟 · 休息 {} 分钟 · 今日已专注 {} 分钟",
            s.focus_default_mins, s.focus_break_mins, data.daily.focus_minutes
        ),
        Lunch => {
            if s.quiet_lunch_enabled {
                format!(
                    "{}–{} 暂停喝水和久坐提醒，日程和消息照常",
                    s.quiet_lunch_start, s.quiet_lunch_end
                )
            } else {
                format!("未开启 · 预设时段 {}–{}", s.quiet_lunch_start, s.quiet_lunch_end)
            }
        }
        Today => format!(
            "喝水 {} / {} 杯 · 起身 {} 次 · 专注 {} 分钟",
            data.daily.water_cups, s.water_goal_cups, data.daily.stretch_breaks, data.daily.focus_minutes
        ),
        Care => {
            if s.care_tasks.is_empty() {
                "尚未添加驱虫、疫苗等周期护理提醒".into()
            } else {
                format!("已安排 {} 项周期护理提醒", s.care_tasks.len())
            }
        }
        Food => {
            if s.food.enabled {
                format!(
                    "补货提醒已开启 · 每袋 {}g · 每日 {}g",
                    s.food.bag_grams, s.food.daily_grams
                )
            } else {
                "补货提醒已关闭".into()
            }
        }
        Weather => {
            if s.weather_enabled {
                let city = if s.office_city.trim().is_empty() {
                    "自动定位"
                } else {
                    s.office_city.trim()
                };
                format!(
                    "已开启 · {city}{}",
                    if s.weather_alerts_enabled { " · 恶劣天气提醒" } else { "" }
                )
            } else {
                "已关闭 · 开启后可在百宝袋查看实时天气".into()
            }
        }
        Todos => {
            let today = data.now.format("%Y-%m-%d").to_string();
            let done = data.daily.todos.iter().filter(|t| t.is_done(&today)).count();
            format!("共 {} 条待办 · 今日已完成 {done} 条", data.daily.todos.len())
        }
        Calendar => {
            if s.calendar_enabled {
                let src = if !s.calendar_ics_url.trim().is_empty() {
                    "已配置日历订阅"
                } else if !s.calendar_local_ics_path.trim().is_empty() {
                    "已导入本地 .ics"
                } else {
                    "仅本机日程"
                };
                format!("已开启 · {src} · 会前 {} 分钟提醒", s.calendar_remind_mins)
            } else {
                "已关闭 · 不触发会议与日程提醒".into()
            }
        }
        Lyrics => {
            if s.lyrics_enabled {
                format!(
                    "已开启 · {} · 偏移 {}ms",
                    if s.lyrics_network_enabled { "自动联网找词" } else { "仅本地歌词" },
                    s.lyrics_offset_ms
                )
            } else {
                "已关闭".into()
            }
        }
        Shelf => format!("当前暂存 {} 个文件 · 拖放即可快速收存", data.daily.shelf_files.len()),
        Clipboard => {
            let cnt = data.clip_svc.lock().items.len();
            if s.safe_clipboard_enabled {
                format!("正在记录 · 已保留 {cnt} 条复制历史")
            } else {
                format!("已暂停记录 · 已有 {cnt} 条历史")
            }
        }
        Ai => {
            let ai_quota_active = crate::app::plugins::plugin_enabled_in_settings(s, "ai-quota");
            let ai_sessions_active =
                crate::app::plugins::plugin_enabled_in_settings(s, "ai-sessions");
            let cnt = s.ai_quota.enabled_accounts().len();
            match (ai_quota_active, ai_sessions_active) {
                (true, true) if cnt > 0 => format!("已连接 {cnt} 个账号 · AI 会话监听中"),
                (true, true) => "AI 会话监听中 · 额度待连接账号".into(),
                (false, true) if cnt > 0 => format!("AI 会话监听中 · 已保存 {cnt} 个额度账号"),
                (false, true) => "AI 会话监听中 · 支持完成与审批提醒".into(),
                (true, false) if cnt > 0 => format!("已连接 {cnt} 个账号 · 自动更新用量"),
                (true, false) => "尚未连接 AI 账号 · 支持 Codex / Claude / DeepSeek 等".into(),
                (false, false) if cnt > 0 => format!("已保存 {cnt} 个账号 · 自动更新已暂停"),
                (false, false) => "已关闭".into(),
            }
        }
        StockWatch => {
            if s.stock_watch.enabled {
                format!(
                    "已开启 · {} 只自选{}",
                    s.stock_watch.watchlist.len(),
                    if s.stock_watch.pinned.is_some() { " · 已固定常驻标的" } else { "" }
                )
            } else {
                "已关闭".into()
            }
        }
        QuietOverview => {
            let active = usize::from(s.hide_in_fullscreen)
                + usize::from(s.quiet_lunch_enabled)
                + usize::from(s.paw_top_auto_avoid);
            format!("{active} 条少打扰规则生效中 · 默认提醒位置：{}", s.reminder_routing.default.label())
        }
        Fullscreen => if s.hide_in_fullscreen {
            "已开启 · 全屏游戏、视频或演示时暂时隐藏"
        } else {
            "已关闭 · 全屏时保持显示"
        }
        .into(),
        Startup => if data.autostart {
            "已开启 · 随 Windows 启动"
        } else {
            "已关闭 · 手动启动"
        }
        .into(),
        Troubleshooting => format!(
            "显示模式：{}{} · 诊断与本机数据",
            if data.compat_running { "兼容模式" } else { "标准模式" },
            if s.oled_pixel_shift { " · OLED 防烧屏" } else { "" }
        ),
        NoticeApi => {
            if s.notice_api_enabled {
                format!("已开启 · 本机端口 {}", s.notice_api_port)
            } else {
                "已关闭 · 禁止本机外部脚本推送通知".into()
            }
        }
        About => format!("v{} · 快捷操作与恢复默认", env!("CARGO_PKG_VERSION")),
        PluginManager => {
            let metas = crate::app::plugins::builtin_plugin_metas();
            let total = metas.len();
            let effective_disabled = crate::app::plugins::effective_disabled_plugins(s);
            let enabled_cnt = metas
                .iter()
                .filter(|m| !effective_disabled.contains(&m.id))
                .count();
            format!("内置能力 {enabled_cnt}/{total} 已启用 · 可管理外部插件与主题包")
        }
    }
}
