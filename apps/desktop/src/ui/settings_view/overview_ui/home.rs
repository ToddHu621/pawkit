//! 概览首页：运行态异常提示、4 列状态条、百宝袋主题桌面预览与高频快调区块。

use super::summaries::{
    any_system_alert_enabled, apply_paw_anchor_mode, apply_pet_mode_index, paw_preset_label,
    paw_top_shape_label, pet_mode_index, render_compact_card_row, set_all_system_alerts,
};
use super::super::directory_ui::SettingsContent;
use super::super::navigation::SettingGroup;
use super::super::widgets::{
    overview_kpi_strip_card, overview_pine_slider, overview_reminder_row, overview_section_header,
    overview_toggle_grid_card, paint_paw_swatch_tile, render_overview_capsule_chips_grid,
    render_overview_desktop_preview, render_overview_theme_swatches, v2_alert_strip_row,
    v2_card_frame, v2_row_divider, v3_apply_locate_effect, v3_expand_body, AlertRowAction,
    OverviewKpiItem, OverviewPreviewData, RowIcon,
};
use super::super::SettingsBookUi;
use crate::assist::ai_quota::AiAccountStatus;
use crate::assist::mail_otp::MailConnectionPhase;
use crate::config::{CapsuleWidget, PawAnchorMode, PawPreset, PawTab, PawTopShape, Settings};
use crate::ui::i18n::{active_locale, l_loc};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, paint_crisp_galley, segmented_control, settings_dropdown, sfont, sfont_w,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Pos2, Sense, Vec2};

pub(in crate::ui::settings_view) struct SettingsAlert {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub target: SettingGroup,
    pub is_error: bool,
}

impl SettingsBookUi {
    /// 聚合真实运行态提示（无待处理项或均已暂隐时返回空，概览页完全不占空间）。
    pub(in crate::ui::settings_view) fn collect_actionable_alerts(
        &self,
        data: &SettingsContent<'_>,
    ) -> Vec<SettingsAlert> {
        let mut alerts = Vec::new();
        let settings = &*data.settings;
        let loc = settings.locale;
        let en = loc.is_english();

        if settings.mail_otp.enabled && matches!(data.mail.phase, MailConnectionPhase::Error) {
            let detail = data.mail.resolved_detail().trim();
            let detail_text: String = if detail.is_empty() {
                l_loc(
                    loc,
                    "请检查邮箱地址与授权码后重新测试",
                    "Check your email address and app password, then test again",
                )
                .into()
            } else {
                detail.chars().take(68).collect()
            };
            alerts.push(SettingsAlert {
                key: format!("mail|{detail_text}"),
                title: l_loc(loc, "邮箱验证码暂未连通", "Email OTP disconnected").into(),
                detail: detail_text,
                target: SettingGroup::Mail,
                is_error: true,
            });
        }

        if crate::app::plugins::plugin_enabled_in_settings(settings, "ai-quota") {
            let err_acc = settings.ai_quota.enabled_accounts().into_iter().find_map(|acc| {
                match self.ai_quota_snap.statuses.get(&acc.id) {
                    Some(AiAccountStatus::Error(msg)) => {
                        Some((acc.id.clone(), acc.display_name(), msg.clone()))
                    }
                    _ => None,
                }
            });
            if let Some((acc_id, name, msg)) = err_acc {
                let trimmed = msg.trim();
                let is_local_unlogged = trimmed.contains("未检测到")
                    || trimmed.contains("未找到")
                    || trimmed.contains("未登录")
                    || trimmed.contains("登录缓存");
                let detail_text: String = if trimmed.is_empty() {
                    l_loc(
                        loc,
                        "检查账号凭据或网络后重试",
                        "Check account credentials or network and retry",
                    )
                    .into()
                } else {
                    trimmed.chars().take(68).collect()
                };
                alerts.push(SettingsAlert {
                    key: format!("ai|{acc_id}|{detail_text}"),
                    title: if is_local_unlogged {
                        if en {
                            format!("AI Quota \"{name}\" needs sign-in")
                        } else {
                            format!("AI 额度「{name}」待登录")
                        }
                    } else if en {
                        format!("AI Quota \"{name}\" unavailable")
                    } else {
                        format!("AI 额度「{name}」暂不可用")
                    },
                    detail: detail_text,
                    target: SettingGroup::Ai,
                    is_error: !is_local_unlogged,
                });
            }
        }

        if !self.plugin_load_errors.is_empty() {
            let n = self.plugin_load_errors.len();
            alerts.push(SettingsAlert {
                key: format!("plugin_err|{n}"),
                title: if en {
                    if n == 1 {
                        "1 external plugin failed to load".into()
                    } else {
                        format!("{n} external plugins failed to load")
                    }
                } else {
                    format!("{n} 个外部插件未能加载")
                },
                detail: l_loc(
                    loc,
                    "查看报错详情并检查插件清单或依赖",
                    "Inspect errors and check plugin manifest or dependencies",
                )
                .into(),
                target: SettingGroup::PluginManager,
                is_error: false,
            });
        }

        if !self.theme_load_errors.is_empty() {
            let n = self.theme_load_errors.len();
            alerts.push(SettingsAlert {
                key: format!("theme_err|{n}"),
                title: if en {
                    if n == 1 {
                        "1 theme pack failed to load".into()
                    } else {
                        format!("{n} theme packs failed to load")
                    }
                } else {
                    format!("{n} 个主题包未能加载")
                },
                detail: l_loc(
                    loc,
                    "查看主题包格式提示或重新导入",
                    "Check theme pack format hints or re-import",
                )
                .into(),
                target: SettingGroup::PluginManager,
                is_error: false,
            });
        }

        if data.compat_running && !settings.render_compat_reason.is_empty() {
            alerts.push(SettingsAlert {
                key: format!("compat|{}", settings.render_compat_reason),
                title: l_loc(
                    loc,
                    "当前正以兼容显示模式运行",
                    "Running in compatibility display mode",
                )
                .into(),
                detail: l_loc(
                    loc,
                    "如已解决画面异常，可在显示设置中恢复默认模式",
                    "If display issues are resolved, restore default mode in Display settings",
                )
                .into(),
                target: SettingGroup::Troubleshooting,
                is_error: false,
            });
        }

        alerts.retain(|a| !self.dismissed_alert_keys.contains(&a.key));
        alerts
    }

    /// 渲染暖瓷松绿「概览」首页：精简状态提示条 + 统一 4 列状态条 + 百宝袋主题实时桌面预览分栏卡 + 双栏高频快调。
    pub(in crate::ui::settings_view) fn render_overview(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
        alerts: &[SettingsAlert],
    ) {
        let loc = active_locale(ui.ctx());
        let mut open_target: Option<SettingGroup> = None;

        // 1. 条件精简状态提示条（无提示或已暂隐时完全不占空间，多条自动折叠在单张暖瓷卡内）
        if !alerts.is_empty() {
            let mut dismiss_key: Option<String> = None;
            let mut toggle_expand = false;
            let visible_count = if self.overview_alerts_expanded {
                alerts.len()
            } else {
                1
            };
            let hidden_count = alerts.len().saturating_sub(1);

            v2_card_frame(ui, pal, |ui| {
                for (idx, alert) in alerts.iter().take(visible_count).enumerate() {
                    if idx > 0 {
                        v2_row_divider(ui, pal);
                    }
                    let action_label = if alert.target == SettingGroup::BagPosition {
                        l_loc(loc, "调整位置", "Adjust")
                    } else if alert.is_error {
                        l_loc(loc, "去处理", "Fix")
                    } else {
                        l_loc(loc, "去查看", "View")
                    };
                    let extra_lbl = (idx == 0 && hidden_count > 0).then(|| {
                        if self.overview_alerts_expanded {
                            l_loc(loc, "收起 ▴", "Hide ▴").to_owned()
                        } else if loc.is_english() {
                            format!("+{hidden_count} more ▾")
                        } else {
                            format!("还有 {hidden_count} 项 ▾")
                        }
                    });
                    match v2_alert_strip_row(
                        ui,
                        pal,
                        ("overview_alert", idx),
                        &alert.title,
                        &alert.detail,
                        action_label,
                        alert.is_error,
                        extra_lbl.as_deref(),
                    ) {
                        AlertRowAction::Open => open_target = Some(alert.target),
                        AlertRowAction::Dismiss => dismiss_key = Some(alert.key.clone()),
                        AlertRowAction::ToggleExpand => toggle_expand = true,
                        AlertRowAction::None => {}
                    }
                }
            });
            if let Some(key) = dismiss_key {
                self.dismissed_alert_keys.insert(key);
                if alerts.len() <= 2 {
                    self.overview_alerts_expanded = false;
                }
            }
            if toggle_expand {
                self.overview_alerts_expanded = !self.overview_alerts_expanded;
            }
            ui.add_space(10.0);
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
                    egui::RichText::new(l_loc(loc, "百宝袋主题", "Paw Bag Theme"))
                        .font(sfont_w(TypeRole::Title2, Weight::Bold))
                        .color(pal.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if !is_default_order {
                        let lbl = l_loc(loc, "恢复默认顺序", "Reset Order");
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
                            egui::RichText::new(l_loc(
                                loc,
                                "拖动顶部胶囊项可排序",
                                "Drag top capsule items to reorder",
                            ))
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
                    super::super::widgets::render_installed_theme_pack_chips(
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
        overview_section_header(ui, l_loc(loc, "猫爪配色与动效", "Paw Color & Motion"), None, pal);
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
                                paw_preset_label(preset, loc),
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
                            l_loc(loc, "自定义", "Custom"),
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
                        l_loc(loc, "减少动画", "Reduce Motion"),
                        l_loc(
                            loc,
                            "减弱胶囊变形、弹窗与微动效",
                            "Soften capsule morphs, popups, and micro-motion",
                        ),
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
                    egui::RichText::new(l_loc(loc, "最近调整过：", "Recently edited:"))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                );
                for &group in &self.recent_details {
                    if themed_chip_button(ui, group.title_for(loc), false, pal).clicked() {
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
        let loc = active_locale(ui.ctx());
        let en = loc.is_english();
        let has_custom_opacity = data.settings.desktop_skin_opacity_pct.is_some();
        let mut opacity_val = data
            .settings
            .desktop_skin_opacity_pct
            .map_or(base_pct, i32::from);
        let opacity_sub = if let Some(pct) = data.settings.desktop_skin_opacity_pct {
            if en {
                format!("Custom {pct}% · Overrides theme default opacity")
            } else {
                format!("已自定义 {pct}% · 覆盖主题默认底色透明度")
            }
        } else if en {
            format!("Theme default ({base_pct}%) · Drag to adjust")
        } else {
            format!("跟随主题默认（{base_pct}%）· 拖动可自由调节")
        };

        render_compact_card_row(
            ui,
            pal,
            l_loc(loc, "背景不透明度", "Background Opacity"),
            &opacity_sub,
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if has_custom_opacity
                    && themed_chip_button(ui, l_loc(loc, "默认", "Reset"), false, pal).clicked()
                {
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
            },
        );

        v2_row_divider(ui, pal);
        let blur_sub = match data.settings.desktop_skin_blur_override {
            None => {
                if en {
                    format!(
                        "Follow theme ({}) · Win11 live backdrop blur",
                        if base_skin.uses_backdrop_blur { "blur on" } else { "blur off" }
                    )
                } else {
                    format!(
                        "跟随主题（当前{}）· Win11 实时毛玻璃",
                        if base_skin.uses_backdrop_blur {
                            "已开启模糊"
                        } else {
                            "无背景模糊"
                        }
                    )
                }
            }
            Some(true) => l_loc(
                loc,
                "已为当前主题强制开启 Win11 实时背景模糊",
                "Forced Win11 live backdrop blur on for this theme",
            )
            .to_owned(),
            Some(false) => l_loc(
                loc,
                "已关闭 Win11 实时背景模糊，呈现纯净半透或实底",
                "Win11 live backdrop blur disabled for a clean tint or solid fill",
            )
            .to_owned(),
        };
        render_compact_card_row(
            ui,
            pal,
            l_loc(loc, "背景模糊", "Backdrop Blur"),
            &blur_sub,
            |ui| {
                let opts = [
                    (None, l_loc(loc, "跟随", "Auto")),
                    (Some(true), l_loc(loc, "开启", "On")),
                    (Some(false), l_loc(loc, "关闭", "Off")),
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
            },
        );

        v2_row_divider(ui, pal);
        let luma_sub = if has_custom_opacity {
            l_loc(
                loc,
                "已锁定自定义不透明度，点「默认」后自动恢复明暗自适应",
                "Locked by custom opacity — click Reset to re-enable auto-adapt",
            )
        } else {
            l_loc(
                loc,
                "开启模糊时采样周围明暗，动态增减玻璃浓度保文字清晰",
                "Samples nearby brightness while blurred to keep text legible",
            )
        };
        render_compact_card_row(
            ui,
            pal,
            l_loc(loc, "毛玻璃亮度自适应", "Adaptive Glass Luma"),
            luma_sub,
            |ui| {
                if animated_switch(
                    ui,
                    "ov_backdrop_luma_adapt_sw",
                    &mut data.settings.backdrop_luma_adapt,
                    pal.caramel,
                    pal,
                ) {
                    data.flags.settings_changed = true;
                }
            },
        );
    }

    fn render_overview_status_strip(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &SettingsContent<'_>,
        open_target: &mut Option<SettingGroup>,
    ) {
        let loc = active_locale(ui.ctx());
        let en = loc.is_english();
        let s = &*data.settings;
        let water_val = if en {
            format!("{} / {} cups", data.daily.water_cups, s.water_goal_cups)
        } else {
            format!("{} / {} 杯", data.daily.water_cups, s.water_goal_cups)
        };
        let rhythm_val = if en {
            format!("{}× · {}m", data.daily.stretch_breaks, data.daily.focus_minutes)
        } else {
            format!(
                "{} 次 · {} 分钟",
                data.daily.stretch_breaks, data.daily.focus_minutes
            )
        };
        let connected_bt = data.devices.iter().filter(|d| d.connected).count();
        let dev_val = if en {
            if connected_bt == 1 {
                "1 device".to_owned()
            } else {
                format!("{connected_bt} devices")
            }
        } else {
            format!("{connected_bt} 台")
        };
        let dev_accent = pal.caramel;
        let dock_val = match s.paw_anchor_mode {
            PawAnchorMode::TopFixed => {
                if s.paw_top_shape == PawTopShape::Notch {
                    l_loc(loc, "固定顶部 · 刘海", "Top · Notch").to_owned()
                } else {
                    l_loc(loc, "固定顶部", "Top Fixed").to_owned()
                }
            }
            PawAnchorMode::Taskbar => l_loc(loc, "任务栏", "Taskbar").to_owned(),
            PawAnchorMode::BesideCat => l_loc(loc, "跟随桌宠", "Beside Pet").to_owned(),
            PawAnchorMode::FreeStay => l_loc(loc, "自由停留", "Floating").to_owned(),
        };

        let items = [
            OverviewKpiItem {
                id: "ov_kpi_water",
                icon: RowIcon::Tab(PawTab::Water),
                label: l_loc(loc, "今日饮水", "Water Today"),
                value: &water_val,
                accent: pal.caramel,
            },
            OverviewKpiItem {
                id: "ov_kpi_rhythm",
                icon: RowIcon::Tab(PawTab::Sedentary),
                label: l_loc(loc, "起身与专注", "Stretch & Focus"),
                value: &rhythm_val,
                accent: pal.caramel,
            },
            OverviewKpiItem {
                id: "ov_kpi_devices",
                icon: RowIcon::Tab(PawTab::Wireless),
                label: l_loc(loc, "蓝牙设备", "Bluetooth"),
                value: &dev_val,
                accent: dev_accent,
            },
            OverviewKpiItem {
                id: "ov_kpi_dock",
                icon: RowIcon::Layers,
                label: l_loc(loc, "百宝袋停靠", "Bag Dock"),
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
        let loc = active_locale(ui.ctx());
        overview_section_header(ui, l_loc(loc, "桌宠与百宝袋", "Pet & Paw Bag"), None, pal);
        v2_card_frame(ui, pal, |ui| {
            let current = pet_mode_index(data.settings);
            let mut selected = current;
            render_compact_card_row(ui, pal, l_loc(loc, "陪伴方式", "Pet Mode"), "", |ui| {
                let modes = [
                    (0, l_loc(loc, "自由", "Roam")),
                    (1, l_loc(loc, "原地", "Stay")),
                    (2, l_loc(loc, "办公", "Desk")),
                    (3, l_loc(loc, "贴边", "Edge")),
                ];
                segmented_control(ui, &mut selected, &modes, 38.0, pal);
            });
            if selected != current {
                apply_pet_mode_index(selected, data.settings, data.flags);
            }

            v2_row_divider(ui, pal);
            let anchor_opts = [
                (PawAnchorMode::TopFixed, l_loc(loc, "固定顶部", "Top Fixed")),
                (PawAnchorMode::Taskbar, l_loc(loc, "嵌入任务栏", "Taskbar")),
                (PawAnchorMode::BesideCat, l_loc(loc, "跟随桌宠", "Beside Pet")),
                (PawAnchorMode::FreeStay, l_loc(loc, "自由停留", "Floating")),
            ];
            let mut anchor = data.settings.paw_anchor_mode;
            render_compact_card_row(ui, pal, l_loc(loc, "百宝袋位置", "Bag Dock"), "", |ui| {
                if settings_dropdown(ui, "ov_paw_anchor", &mut anchor, &anchor_opts, 116.0, pal) {
                    apply_paw_anchor_mode(anchor, data.settings, data.flags);
                }
            });

            if data.settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                v2_row_divider(ui, pal);
                render_compact_card_row(ui, pal, l_loc(loc, "顶部形态", "Top Shape"), "", |ui| {
                    let shape_opts = [
                        (
                            PawTopShape::Capsule,
                            paw_top_shape_label(PawTopShape::Capsule, loc),
                        ),
                        (
                            PawTopShape::Notch,
                            paw_top_shape_label(PawTopShape::Notch, loc),
                        ),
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
            render_compact_card_row(ui, pal, l_loc(loc, "桌宠大小", "Pet Size"), "", |ui| {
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
        let loc = active_locale(ui.ctx());
        let en = loc.is_english();
        overview_section_header(ui, l_loc(loc, "日常提醒", "Daily Reminders"), None, pal);
        v2_card_frame(ui, pal, |ui| {
            let water_sched = if en {
                format!("Every {}m", data.settings.water_interval_mins)
            } else {
                format!("每 {} 分钟", data.settings.water_interval_mins)
            };
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_water",
                RowIcon::Tab(PawTab::Water),
                l_loc(loc, "喝水提醒", "Water"),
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
            let sed_sched = if en {
                format!("Every {}m", data.settings.sedentary_mins)
            } else {
                format!("每 {} 分钟", data.settings.sedentary_mins)
            };
            let (t, resp) = overview_reminder_row(
                ui,
                pal,
                "ov_sedentary",
                RowIcon::Tab(PawTab::Sedentary),
                l_loc(loc, "久坐提醒", "Stretch"),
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
                l_loc(loc, "午休时暂停", "Lunch"),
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
                l_loc(loc, "下班提醒", "Off-Work"),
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
        let loc = active_locale(ui.ctx());
        overview_section_header(ui, l_loc(loc, "感知与少打扰", "Sensing & Quiet"), None, pal);
        let mut sys_any = any_system_alert_enabled(data.settings);
        let changed = overview_toggle_grid_card(
            ui,
            pal,
            [
                (
                    "ov_fullscreen",
                    RowIcon::Fullscreen,
                    l_loc(loc, "全屏时隐藏", "Hide Fullscreen"),
                    &mut data.settings.hide_in_fullscreen,
                ),
                (
                    "ov_avoid",
                    RowIcon::WindowAvoid,
                    l_loc(loc, "窗口避让", "Window Avoid"),
                    &mut data.settings.paw_top_auto_avoid,
                ),
                (
                    "ov_messages",
                    RowIcon::Message,
                    l_loc(loc, "聊天消息提醒", "Chat Alerts"),
                    &mut data.settings.wechat_flash_enabled,
                ),
                (
                    "ov_sys_alerts",
                    RowIcon::Keyboard,
                    l_loc(loc, "系统状态提醒", "System Alerts"),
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
        let loc = active_locale(ui.ctx());
        let expanded = self.is_group_expanded(SettingGroup::Capsule);
        let action = if expanded {
            l_loc(loc, "收起样式 ⌃", "Collapse ⌃")
        } else {
            l_loc(loc, "时间与样式 ⌄", "Time & Style ⌄")
        };
        if overview_section_header(
            ui,
            l_loc(loc, "百宝袋显示", "Capsule Display"),
            Some(action),
            pal,
        ) {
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
