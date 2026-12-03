//! 分类一级页：顶部状态卡、分节平铺行与 7 大分类行渲染分发。

use super::summaries::{
    any_system_alert_enabled, apply_paw_anchor_mode, apply_pet_mode_index, group_row_badge,
    live_topic_summary, pet_mode_index, set_all_system_alerts,
};
use super::super::directory_ui::SettingsContent;
use super::super::navigation::{entry_for, SettingGroup, CATEGORIES};
use super::super::widgets::{
    v2_card_frame, v2_row_divider, v2_section_header, v3_apply_locate_effect, v3_expand_body,
    v3_expand_control_row, v3_expand_header_row, v3_expand_switch_row, v3_inline_not_in_bag_banner,
    v3_plain_control_row, v3_plain_switch_row, RowBadge, RowIcon,
};
use super::super::SettingsBookUi;
use crate::assist::mail_otp::MailConnectionPhase;
use crate::config::{PawAnchorMode, PawMusicBarMode, PawTab, ReminderRoute, SettingsTheme};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, segmented_control, settings_dropdown, sfont, status_pill, themed_chip_button,
    SettingsPalette, TypeRole,
};
use chrono::NaiveDate;
use eframe::egui::{self, Pos2, Vec2};

struct Level1RowMeta {
    title: &'static str,
    summary: String,
    badge: Option<RowBadge>,
}

impl SettingsBookUi {
    /// 渲染每个分类的一级页：v3 一类一页，严格区分纯行（无箭头）、展开行（⌄）与进入行（›）。
    pub(in crate::ui::settings_view) fn render_category_level1(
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
        let meta = Level1RowMeta {
            title: entry_for(group).1,
            summary: live_topic_summary(group, data),
            badge: group_row_badge(group, pal),
        };
        let reduce_motion = data.settings.paw_reduce_motion;

        let row_rect = match group {
            Character | PetDisplay | Personality | Actions | Care | Food => {
                self.render_cat0_rows(ui, pal, group, meta, data)
            }
            BagPosition | BagPages | Capsule | BagAvoidance => {
                self.render_cat1_rows(ui, pal, group, meta, data)
            }
            Water | Sedentary | Focus | OffWork | Fullscreen | Lunch | ReminderRouting => {
                self.render_cat2_rows(ui, pal, group, meta, data)
            }
            Lyrics | Weather | Calendar | Todos | Shelf | Ai | Clipboard | StockWatch => {
                self.render_cat3_rows(ui, pal, group, meta, data)
            }
            Messages | Mail | Devices | SystemAlerts => {
                self.render_cat4_rows(ui, pal, group, meta, data)
            }
            WindowTheme | Motion => self.render_cat5_rows(ui, pal, group, meta, data),
            Startup | About | NoticeApi | PluginManager | Troubleshooting => {
                self.render_cat6_rows(ui, pal, group, meta, data)
            }
            _ => {
                let _ = selected;
                egui::Rect::NOTHING
            }
        };

        let (hl, scroll) = self.locate_effect_for(group);
        v3_apply_locate_effect(ui, row_rect, hl, scroll, reduce_motion, pal);
    }

    /// Cat 0: 桌宠与养宠记录
    fn render_cat0_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 1: 百宝袋与胶囊
    fn render_cat1_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 2: 提醒与专注
    fn render_cat2_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 3: 常用工具
    fn render_cat3_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 4: 消息与设备
    fn render_cat4_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 5: 外观
    fn render_cat5_rows(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
            _ => egui::Rect::NOTHING,
        }
    }

    /// Cat 6: 通用与扩展
    fn render_cat6_rows(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: SettingGroup,
        meta: Level1RowMeta,
        data: &mut SettingsContent<'_>,
    ) -> egui::Rect {
        use SettingGroup::*;
        let Level1RowMeta { title, summary, badge } = meta;
        match group {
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
                let ignored = &data.settings.ignored_update_version;
                let has_dot = self.update_snap.has_unignored_update(ignored);
                let pill_owned: Option<(String, egui::Color32, egui::Color32)> =
                    match &self.update_snap.phase {
                    crate::app::updater::UpdateUiPhase::Available(info) if has_dot => Some((
                        format!("有新版本 v{}", info.version),
                        pal.coral,
                        pal.coral_soft,
                    )),
                    crate::app::updater::UpdateUiPhase::Downloading { verifying, .. } => Some((
                        if *verifying { "校验中" } else { "下载中" }.to_owned(),
                        pal.caramel,
                        pal.caramel_soft,
                    )),
                    crate::app::updater::UpdateUiPhase::ReadyToInstall(_) => {
                        Some(("可安装".to_owned(), pal.sage, pal.sage_soft))
                    }
                    _ => None,
                };
                let pill_ref = pill_owned
                    .as_ref()
                    .map(|(text, fg, bg)| (text.as_str(), *fg, *bg));
                let row_summary =
                    if let Some(ver) = self.update_snap.unignored_available_version(ignored) {
                        format!(
                            "当前 v{} · 发现新版本 v{}，点击展开更新",
                            env!("CARGO_PKG_VERSION"),
                            ver
                        )
                    } else {
                        summary.clone()
                    };
                let (clicked, rect) = v3_expand_header_row(
                    ui,
                    pal,
                    ("l1", group),
                    badge,
                    title,
                    &row_summary,
                    pill_ref,
                    expanded,
                );
                if has_dot {
                    let dot_pos = Pos2::new(rect.left() + 34.0, rect.top() + 14.0);
                    ui.painter().circle_filled(dot_pos, 4.0, pal.coral);
                    ui.painter()
                        .circle_stroke(dot_pos, 4.0, egui::Stroke::new(1.2_f32, pal.card_bg));
                }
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
            _ => egui::Rect::NOTHING,
        }
    }
}
