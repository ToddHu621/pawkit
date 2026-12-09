//! 设置中心第 12 页「插件与扩展」：
//! - 卡片 1：内置技能插件启停与实时状态总览（独立无头测试下自动回退至内置清单）
//! - 卡片 2：外部沙箱插件发现、目录入口、面板跳转、实时声明式组件预览与加载错误提示
//! - 卡片 3：声明式 `.pawtheme.json` 主题包扫描、示例导出、色点预览与一键切换

use super::*;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::active_desktop_skin;
use pawkit_core::{
    parse_hex_rgba, plugins_dir, themes_dir, PawThemePack, PluginCategory, PluginInfoSnapshot,
    PluginMeta, PluginOrigin, PluginRunState, ThemeMode,
};

fn toolbox_tool_display(
    loc: AppLocale,
    tool: crate::assist::toolbox_data::ToolboxTool,
) -> (&'static str, &'static str) {
    use crate::assist::toolbox_data::ToolboxTool;
    if !loc.is_english() {
        return (tool.full_name(), tool.description());
    }
    match tool {
        ToolboxTool::Volume => (
            "App Volume Mixer",
            "Per-app volume & mute, live peak meter, 3 step curves, and max volume limiter",
        ),
        ToolboxTool::Stopwatch => (
            "Precision Stopwatch",
            "Millisecond stopwatch with unlimited laps and best/worst highlights; keeps running in background",
        ),
        ToolboxTool::Notes => (
            "Sticky Notes",
            "Color-coded quick notes with pinning and one-click copy, auto-saved locally",
        ),
        ToolboxTool::Anniversary => (
            "Anniversaries & Countdowns",
            "Track anniversaries, birthdays, and countdowns with elapsed days and yearly counts",
        ),
        ToolboxTool::Salary => (
            "Live Earnings Ticker",
            "Real-time earnings today, hourly rate, and per-second income from your salary & hours",
        ),
        ToolboxTool::Muyu => (
            "Digital Wooden Fish",
            "Click or press Space for merit with floating text, crisp synthesized sound, and auto-tap",
        ),
        ToolboxTool::Screenshot => (
            "Region Screenshot & Pin",
            "Zero-latency multi-monitor snip, desktop pin, color picker, annotations, offline OCR, screen translation, and scrolling capture",
        ),
        ToolboxTool::WindowPin => (
            "Window Pin & Opacity",
            "Pin any external window always-on-top, adjust opacity & click-through in real time, with global hotkey and auto-restore on exit",
        ),
    }
}

fn builtin_plugin_display(loc: AppLocale, meta: &PluginMeta) -> (&str, &str) {
    if !loc.is_english() {
        return (meta.name.as_str(), meta.description.as_str());
    }
    match meta.id.as_str() {
        "music" => ("Music & Lyrics", "Live playback controls and synced desktop lyrics"),
        "todo" => ("To-Do List", "Daily and recurring tasks with quick checkoff across views"),
        "water" => ("Hydration Reminder", "Timed drink reminders and daily hydration goal tracking"),
        "focus" => ("Focus Timer", "Distraction-free focus & break countdown shown live in Paw Capsule"),
        "sedentary" => ("Stretch Reminder", "Desk-time tracking with gentle stand-up and stretch breaks"),
        "weather" => ("Dual-City Weather", "Live weather & forecasts for two cities with severe alerts"),
        "calendar" => ("Calendar & Schedule", "Local schedule and ICS subscription reminders"),
        "shelf" => ("Yarn File Shelf", "Temporary file staging shelf with drag-in and read-only drag-out"),
        "clipboard" => ("Safe Clipboard", "Clipboard history with automatic filtering of sensitive credentials"),
        "mail-otp" => ("Email OTP Capture", "Detects verification codes from IMAP mail for one-click copy"),
        "ai-quota" => ("AI Quota Monitor", "Tracks remaining quotas and balances across AI tools and relays"),
        "pet-care" => ("Pet Care & Food", "Recurring care check-ins and food bag supply tracking"),
        "messenger" => ("Messenger Alerts", "Alerts for incoming messages from WeChat, QQ, Lark, DingTalk, and more"),
        "device-hud" => ("Device & Key Guard", "Bluetooth battery, Caps/Num Lock, IME, network, audio, and USB HUD alerts"),
        "offwork" => ("Clock-Out Watch", "Gentle pre-offwork and clock-out reminders to wrap up on time"),
        "stock-watch" => ("Stock Watch", "Live A-share, HK, and US quotes with price alerts"),
        "ai-sessions" => ("AI Coding Sessions", "Monitors live coding status and completion alerts across AI agents"),
        "perf-monitor" => ("System Performance", "Real-time CPU, memory, GPU, and network telemetry"),
        "toolbox-volume" => ("App Volume Mixer", "Per-app volume & mute, live peak meter, and max volume limiter"),
        "toolbox-stopwatch" => ("Precision Stopwatch", "Millisecond stopwatch with laps; keeps running in background"),
        "toolbox-notes" => ("Sticky Notes", "Color-coded quick notes with pinning and one-click copy"),
        "toolbox-anniversary" => ("Anniversaries & Countdowns", "Track anniversaries, birthdays, and one-time countdowns"),
        "toolbox-salary" => ("Live Earnings Ticker", "Real-time earnings today, hourly rate, and per-second income"),
        "toolbox-muyu" => ("Digital Wooden Fish", "Click or press Space for merit with sound and auto-tap"),
        "toolbox-screenshot" => ("Region Screenshot & Pin", "Multi-monitor snip, desktop pin, annotations, offline OCR, translation, and scrolling capture"),
        "toolbox-window-pin" => ("Window Pin & Opacity", "Pin any window always-on-top, adjust opacity & click-through, with global hotkey and auto-restore on exit"),
        _ => (meta.name.as_str(), meta.description.as_str()),
    }
}

fn plugin_category_label(loc: AppLocale, category: PluginCategory) -> &'static str {
    if !loc.is_english() {
        return category.label();
    }
    match category {
        PluginCategory::Health => "Health",
        PluginCategory::Efficiency => "Productivity",
        PluginCategory::Info => "Info",
        PluginCategory::PetCare => "Pet Care",
        PluginCategory::SystemGuard => "System",
        PluginCategory::External => "External",
    }
}

impl SettingsBookUi {
    pub(super) fn body_plugin_manager(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            self.render_external_plugins_section(ui, pal, settings, flags);
            card_divider(ui, pal);
            self.render_theme_packs_section(ui, pal, settings, flags);
            card_divider(ui, pal);
            self.render_toolbox_plugins_section(ui, pal, settings, flags);
            card_divider(ui, pal);
            self.render_builtin_plugins_section(ui, pal, settings, flags);
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_plugin_manager(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        self.card_external_plugins(ui, pal, settings, flags);
        ui.add_space(12.0);
        self.card_theme_packs(ui, pal, settings, flags);
        ui.add_space(12.0);
        self.card_builtin_plugins(ui, pal, settings, flags);
    }

    fn render_toolbox_plugins_section(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        use crate::assist::toolbox_data::ToolboxTool;
        let loc = active_locale(ui.ctx());
        let total = ToolboxTool::ALL.len();
        let installed_cnt = ToolboxTool::installed_tools(&settings.disabled_plugins).len();
        let installed_badge = if loc.is_english() {
            format!("{installed_cnt}/{total} installed")
        } else {
            format!("{installed_cnt}/{total} 已安装")
        };
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(loc, "百宝袋小工具插件", "Toolbox Mini-Apps"))
                        .font(sfont_w(TypeRole::Headline, Weight::Bold))
                        .color(pal.text),
                )
                .truncate(),
            );
            status_pill(
                ui,
                &installed_badge,
                if installed_cnt > 0 { pal.sage } else { pal.muted },
                if installed_cnt > 0 { pal.sage_soft } else { pal.control_bg },
            );
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(l_loc(
                    loc,
                    "每款小工具均为独立插件，可按需安装或移除；已安装的小工具会以 App 图标形式展示在顶部胶囊「小工具」分页中。",
                    "Each mini-app is a standalone plugin you can install or remove. Installed tools appear as app icons in the Capsule \"Toolbox\" tab.",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            )
            .wrap(),
        );
        ui.add_space(2.0);
        for (idx, tool) in ToolboxTool::ALL.into_iter().enumerate() {
            if idx > 0 {
                card_divider(ui, pal);
            }
            let pid = tool.plugin_id();
            let mut installed = tool.is_installed(&settings.disabled_plugins);
            let (tool_name, tool_desc) = toolbox_tool_display(loc, tool);
            let row_w = ui.available_width();
            let left_w = (row_w - 64.0).max(100.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tool_name)
                                    .font(sfont(TypeRole::Headline))
                                    .color(pal.text),
                            )
                            .truncate(),
                        );
                        let (st_lbl, st_fg, st_bg) = if installed {
                            (l_loc(loc, "已安装", "Installed"), pal.sage, pal.sage_soft)
                        } else {
                            (l_loc(loc, "未安装", "Available"), pal.muted, pal.control_bg)
                        };
                        status_pill(ui, st_lbl, st_fg, st_bg);
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tool_desc)
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        )
                        .wrap(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if animated_switch(
                        ui,
                        ("plugin_toolbox_sw", pid),
                        &mut installed,
                        pal.sage,
                        pal,
                    ) {
                        apply_plugin_toggle(settings, flags, pid, installed);
                    }
                });
            });
        }
    }

    fn render_builtin_plugins_section(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let builtins: Vec<PluginInfoSnapshot> = self
            .resolved_builtin_plugins(settings)
            .into_iter()
            .filter(|p| !crate::assist::toolbox_data::ToolboxTool::is_toolbox_plugin_id(&p.meta.id))
            .collect();
        let total = builtins.len();
        let enabled_cnt = builtins
            .iter()
            .filter(|p| is_builtin_plugin_enabled(settings, p))
            .count();
        let header_text = if loc.is_english() {
            format!("Built-In Skills ({enabled_cnt}/{total} enabled · collapsed)")
        } else {
            format!("内置能力总开关（{enabled_cnt}/{total} 已启用 · 默认收起）")
        };
        egui::CollapsingHeader::new(
            egui::RichText::new(header_text)
                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                .color(pal.text),
        )
        .id_salt("plugin_manager_builtin_collapse")
        .default_open(false)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "日常可在「常用工具 / 提醒与专注 / 消息与设备」分页直接启停对应功能；此处仅供集中查看或批量停用。",
                        "Toggle individual features directly in Tools, Reminders & Focus, or Alerts & Devices; use this list for bulk control.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            self.render_builtin_plugins_body(ui, pal, settings, &builtins, flags);
        });
    }

    fn resolved_builtin_plugins(&self, settings: &Settings) -> Vec<PluginInfoSnapshot> {
        let snap_builtins: Vec<PluginInfoSnapshot> = self
            .plugins_snap
            .plugins
            .iter()
            .filter(|p| p.meta.origin == PluginOrigin::Builtin)
            .cloned()
            .collect();
        if snap_builtins.is_empty() {
            fallback_builtin_plugins(settings)
        } else {
            snap_builtins
        }
    }

    fn render_builtin_plugins_body(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        builtins: &[PluginInfoSnapshot],
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let has_query = !self.plugin_filter_query.trim().is_empty();
            let clear_reserve = if has_query { 54.0 } else { 0.0 };
            let input_w = (ui.available_width() - clear_reserve).clamp(120.0, 260.0);
            ui.add_sized(
                [input_w, 25.0],
                egui::TextEdit::singleline(&mut self.plugin_filter_query)
                    .font(sfont(TypeRole::Callout))
                    .hint_text(l_loc(
                        loc,
                        "筛选内置技能名称或分类…",
                        "Filter built-in skills by name or category…",
                    )),
            );
            if has_query && themed_chip_button(ui, l_loc(loc, "清空", "Clear"), false, pal).clicked()
            {
                self.plugin_filter_query.clear();
            }
        });

        let filtered: Vec<&PluginInfoSnapshot> = builtins
            .iter()
            .filter(|info| matches_plugin_filter(info, &self.plugin_filter_query))
            .collect();

        if filtered.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "没有匹配的内置技能插件，可尝试清空筛选关键词。",
                        "No matching built-in skills. Try clearing your filter.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
            return;
        }

        for (idx, info) in filtered.into_iter().enumerate() {
            if idx > 0 {
                card_divider(ui, pal);
            }
            let mut is_enabled = is_builtin_plugin_enabled(settings, info);
            let effective_state = if is_enabled {
                info.state
            } else {
                PluginRunState::Disabled
            };
            let (disp_name, disp_desc) = builtin_plugin_display(loc, &info.meta);
            let row_w = ui.available_width();
            let left_w = (row_w - 56.0).max(100.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(disp_name)
                                    .font(sfont(TypeRole::Headline))
                                    .color(pal.text),
                            )
                            .truncate(),
                        );
                        let (cat_fg, cat_bg) = category_badge_colors(info.meta.category, pal);
                        status_pill(
                            ui,
                            plugin_category_label(loc, info.meta.category),
                            cat_fg,
                            cat_bg,
                        );
                        let (st_label, st_fg, st_bg) = run_state_badge(loc, effective_state, pal);
                        status_pill(ui, st_label, st_fg, st_bg);
                    });
                    if !disp_desc.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(disp_desc)
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.muted),
                            )
                            .truncate(),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if animated_switch(
                        ui,
                        ("plugin_builtin_sw", &info.meta.id),
                        &mut is_enabled,
                        pal.caramel,
                        pal,
                    ) {
                        apply_plugin_toggle(settings, flags, &info.meta.id, is_enabled);
                    }
                });
            });
        }
    }

    #[allow(dead_code)]
    fn card_builtin_plugins(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let builtins = self.resolved_builtin_plugins(settings);
        let total = builtins.len();
        let enabled_cnt = builtins
            .iter()
            .filter(|p| is_builtin_plugin_enabled(settings, p))
            .count();
        let badge = if loc.is_english() {
            format!("{enabled_cnt}/{total} enabled")
        } else {
            format!("{enabled_cnt}/{total} 已启用")
        };
        let (badge_fg, badge_bg) = if enabled_cnt > 0 {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.control_bg)
        };

        settings_card(
            ui,
            pal,
            l_loc(loc, "内置技能插件", "Built-In Skill Plugins"),
            Some((badge.as_str(), badge_fg, badge_bg)),
            |ui| {
                self.render_builtin_plugins_body(ui, pal, settings, &builtins, flags);
            },
        );
    }

    fn render_external_plugins_section(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let externals: Vec<PluginInfoSnapshot> = self
            .plugins_snap
            .plugins
            .iter()
            .filter(|p| p.meta.origin == PluginOrigin::External)
            .cloned()
            .collect();
        let ext_badge = if externals.is_empty() {
            l_loc(loc, "0 个已安装", "0 installed").to_owned()
        } else if loc.is_english() {
            format!("{} found", externals.len())
        } else {
            format!("{} 个已发现", externals.len())
        };
        let (badge_fg, badge_bg) = if externals.is_empty() {
            (pal.muted, pal.control_bg)
        } else {
            (pal.sapphire, pal.sapphire_soft)
        };
        let mut reload_clicked = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.label(
                egui::RichText::new(l_loc(loc, "外部沙箱插件", "External Sandboxed Plugins"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            status_pill(ui, ext_badge.as_str(), badge_fg, badge_bg);
            if themed_chip_button(ui, l_loc(loc, "重新扫描", "Rescan"), false, pal).clicked() {
                reload_clicked = true;
            }
        });
        self.render_external_plugins_body(ui, pal, settings, &externals, flags);
        if reload_clicked {
            flags.extra_commands.push(StageCommand::ReloadPlugins);
            flags.plugins_changed = true;
        }
    }

    fn render_external_plugins_body(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        externals: &[PluginInfoSnapshot],
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            if themed_chip_button(ui, l_loc(loc, "打开插件目录", "Open Folder"), false, pal)
                .clicked()
            {
                let dir = plugins_dir();
                let _ = std::fs::create_dir_all(&dir);
                open_file_or_reveal(&dir, false);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "协议：plugin.json 清单 + 沙箱子进程 JSON 输入输出",
                        "Protocol: plugin.json manifest + sandboxed subprocess JSON I/O",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
        });

        ui.add(
            egui::Label::new(
                egui::RichText::new(l_loc(
                    loc,
                    "外部插件在独立子进程中按需运行，支持声明式组件卡片、百宝袋状态徽章与交互动作回传。",
                    "External plugins run on demand in isolated subprocesses with declarative cards, capsule badges, and interactive actions.",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            )
            .wrap(),
        );

        if externals.is_empty() {
            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .corner_radius(9.0)
                .stroke(Stroke::new(0.8_f32, pal.row_divider))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(l_loc(
                                loc,
                                "暂未安装外部插件。把插件目录（含 plugin.json）放入插件目录后点击「重新扫描」即可接入。",
                                "No external plugins installed. Place a plugin folder (with plugin.json) into the plugins directory and click \"Rescan\".",
                            ))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                        )
                        .wrap(),
                    );
                });
        } else {
            for (idx, info) in externals.iter().enumerate() {
                if idx > 0 {
                    card_divider(ui, pal);
                }
                if self.pending_plugin_settings.as_deref() == Some(info.meta.id.as_str()) {
                    self.pending_plugin_settings = None;
                    ui.scroll_to_cursor_animation(
                        Some(egui::Align::TOP),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                let mut is_enabled = settings.enabled_external_plugins.contains(&info.meta.id);
                let effective_state = if is_enabled {
                    info.state
                } else {
                    PluginRunState::Disabled
                };
                let panel_snap = self
                    .plugins_snap
                    .active_panels
                    .iter()
                    .find(|p| p.plugin_id == info.meta.id)
                    .cloned();
                let preview_open =
                    self.plugin_preview_id.as_deref() == Some(info.meta.id.as_str());

                let row_w = ui.available_width();
                let left_w = (row_w - 56.0).max(100.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(left_w);
                        ui.set_max_width(left_w);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&info.meta.name)
                                        .font(sfont(TypeRole::Headline))
                                        .color(pal.text),
                                )
                                .truncate(),
                            );
                            if !info.meta.version.trim().is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("v{}", info.meta.version.trim()))
                                        .font(sfont(TypeRole::Caption))
                                        .color(pal.muted),
                                );
                            }
                            if !info.meta.author.trim().is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "· {}",
                                            info.meta.author.trim()
                                        ))
                                        .font(sfont(TypeRole::Footnote))
                                        .color(pal.muted),
                                    )
                                    .truncate(),
                                );
                            }
                            let (st_label, st_fg, st_bg) =
                                run_state_badge(loc, effective_state, pal);
                            status_pill(ui, st_label, st_fg, st_bg);
                        });
                        if !info.meta.description.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&info.meta.description)
                                        .font(sfont(TypeRole::Footnote))
                                        .color(pal.muted),
                                )
                                .truncate(),
                            );
                        }
                        if effective_state == PluginRunState::Error
                            && !info.status_text.trim().is_empty()
                            && info.status_text.trim() != "异常"
                        {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(info.status_text.trim())
                                        .font(sfont(TypeRole::Footnote))
                                        .color(pal.coral),
                                )
                                .wrap(),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if animated_switch(
                            ui,
                            ("plugin_ext_sw", &info.meta.id),
                            &mut is_enabled,
                            pal.caramel,
                            pal,
                        ) {
                            apply_external_plugin_toggle(settings, flags, &info.meta.id, is_enabled);
                        }
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    let can_open_panel =
                        is_enabled && (info.meta.has_panel || panel_snap.is_some());
                    ui.add_enabled_ui(can_open_panel, |ui| {
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "在面板打开", "Open in Panel"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            flags
                                .extra_commands
                                .push(StageCommand::OpenPluginPanel(info.meta.id.clone()));
                        }
                    });
                    let preview_lbl = if preview_open {
                        l_loc(loc, "收起预览", "Hide Preview")
                    } else {
                        l_loc(loc, "预览组件", "Preview UI")
                    };
                    if themed_chip_button(ui, preview_lbl, preview_open, pal).clicked() {
                        self.plugin_preview_id = if preview_open {
                            None
                        } else {
                            Some(info.meta.id.clone())
                        };
                    }
                });

                if preview_open {
                    let skin = active_desktop_skin(ui.ctx());
                    egui::Frame::NONE
                        .fill(skin.surface)
                        .corner_radius(10.0)
                        .stroke(Stroke::new(0.9_f32, skin.stage_border))
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width().max(80.0));
                            if let Some(panel) = &panel_snap {
                                crate::ui::paw_panel::plugin_tab::render_plugin_widget_tree(
                                    ui,
                                    &skin,
                                    &info.meta.id,
                                    &panel.tree,
                                    &panel.status_text,
                                    1.0,
                                    &mut flags.extra_commands,
                                );
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(l_loc(
                                            loc,
                                            "该插件当前尚未输出组件树，启用或点击「重新扫描」后将在此实时预览。",
                                            "This plugin hasn't emitted a widget tree yet. Enable it or click \"Rescan\" to preview live.",
                                        ))
                                        .font(sfont(TypeRole::Footnote))
                                        .color(skin.text_muted),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                }
            }
        }

        if !self.plugin_load_errors.is_empty() {
            render_load_error_notice(
                ui,
                pal,
                l_loc(loc, "外部插件加载异常", "External Plugin Load Errors"),
                &self.plugin_load_errors,
            );
        }
    }

    #[allow(dead_code)]
    fn card_external_plugins(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let externals: Vec<PluginInfoSnapshot> = self
            .plugins_snap
            .plugins
            .iter()
            .filter(|p| p.meta.origin == PluginOrigin::External)
            .cloned()
            .collect();

        let ext_badge = if externals.is_empty() {
            l_loc(loc, "0 个已安装", "0 installed").to_owned()
        } else if loc.is_english() {
            format!("{} found", externals.len())
        } else {
            format!("{} 个已发现", externals.len())
        };
        let (badge_fg, badge_bg) = if externals.is_empty() {
            (pal.muted, pal.control_bg)
        } else {
            (pal.sapphire, pal.sapphire_soft)
        };
        let mut reload_clicked = false;

        settings_card_with_action(
            ui,
            pal,
            l_loc(loc, "外部沙箱插件", "External Sandboxed Plugins"),
            Some((ext_badge.as_str(), badge_fg, badge_bg)),
            Some((l_loc(loc, "重新扫描", "Rescan"), &mut reload_clicked)),
            |ui| {
                self.render_external_plugins_body(ui, pal, settings, &externals, flags);
            },
        );

        if reload_clicked {
            flags.extra_commands.push(StageCommand::ReloadPlugins);
            flags.plugins_changed = true;
        }
    }

    fn render_theme_packs_section(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let active_pack = settings
            .custom_theme_pack_id
            .as_deref()
            .and_then(|id| self.theme_packs.iter().find(|p| p.id == id));
        let badge = if let Some(pack) = active_pack {
            if loc.is_english() {
                format!("Active: {}", pack.name)
            } else {
                format!("使用中：{}", pack.name)
            }
        } else if !self.theme_packs.is_empty() {
            if loc.is_english() {
                format!("{} available", self.theme_packs.len())
            } else {
                format!("{} 款可用", self.theme_packs.len())
            }
        } else {
            l_loc(loc, "使用内置主题", "Using built-in theme").to_owned()
        };
        let (badge_fg, badge_bg) = if active_pack.is_some() {
            (pal.caramel, pal.caramel_soft)
        } else if !self.theme_packs.is_empty() {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.control_bg)
        };
        let mut reload_clicked = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
            ui.label(
                egui::RichText::new(l_loc(
                    loc,
                    "声明式主题包（.pawtheme.json）",
                    "Theme Packs (.pawtheme.json)",
                ))
                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                .color(pal.text),
            );
            status_pill(ui, badge.as_str(), badge_fg, badge_bg);
            if themed_chip_button(ui, l_loc(loc, "重新扫描", "Rescan"), false, pal).clicked() {
                reload_clicked = true;
            }
        });
        self.render_theme_packs_body(ui, pal, settings, flags);
        if reload_clicked {
            flags.extra_commands.push(StageCommand::ReloadThemePacks);
            flags.theme_pack_changed = true;
        }
    }

    fn render_theme_packs_body(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            if themed_chip_button(ui, l_loc(loc, "打开主题目录", "Open Folder"), false, pal)
                .clicked()
            {
                let dir = themes_dir();
                let _ = std::fs::create_dir_all(&dir);
                open_file_or_reveal(&dir, false);
            }
            if themed_chip_button(
                ui,
                l_loc(loc, "生成示例主题", "Export Sample"),
                false,
                pal,
            )
            .clicked()
            {
                flags.extra_commands.push(StageCommand::ExportSampleThemePack);
            }
            if settings.custom_theme_pack_id.is_some()
                && themed_chip_button(ui, l_loc(loc, "切回内置", "Use Built-In"), false, pal)
                    .clicked()
            {
                settings.custom_theme_pack_id = None;
                flags.extra_commands.push(StageCommand::SelectThemePack(None));
                flags.theme_pack_changed = true;
                flags.settings_changed = true;
            }
        });

        if self.theme_packs.is_empty() {
            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .corner_radius(9.0)
                .stroke(Stroke::new(0.8_f32, pal.row_divider))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(l_loc(
                                loc,
                                "暂未发现外部主题包。点击「生成示例主题」可在主题目录创建 .pawtheme.json 模板，修改色值后点击「重新扫描」即可启用。",
                                "No custom theme packs found. Click \"Export Sample\" to generate a .pawtheme.json template, edit colors, then click \"Rescan\".",
                            ))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                        )
                        .wrap(),
                    );
                });
        } else {
            for (idx, pack) in self.theme_packs.iter().enumerate() {
                if idx > 0 {
                    card_divider(ui, pal);
                }
                let is_active =
                    settings.custom_theme_pack_id.as_deref() == Some(pack.id.as_str());
                let subtitle = theme_pack_subtitle(pack);
                let row_w = ui.available_width();

                let render_info = |ui: &mut egui::Ui| {
                    ui.spacing_mut().item_spacing.y = 2.5;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                        paint_theme_pack_dots(ui, pack, pal);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&pack.name)
                                    .font(sfont(TypeRole::Headline))
                                    .color(if is_active { pal.caramel } else { pal.text }),
                            )
                            .truncate(),
                        );
                        let mode_lbl = match pack.mode {
                            ThemeMode::Dark => l_loc(loc, "深色", "Dark"),
                            ThemeMode::Light => l_loc(loc, "浅色", "Light"),
                        };
                        status_pill(ui, mode_lbl, pal.muted, pal.subtle_bg);
                    });
                    if !subtitle.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&subtitle)
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.muted),
                            )
                            .truncate(),
                        );
                    }
                };

                if row_w < 340.0 {
                    ui.vertical(|ui| {
                        render_info(ui);
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            render_theme_pack_actions(ui, pal, pack, is_active, settings, flags);
                        });
                    });
                } else {
                    let btn_reserve = if is_active { 150.0 } else { 74.0 };
                    let info_w = (row_w - btn_reserve).max(120.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(info_w);
                            ui.set_max_width(info_w);
                            render_info(ui);
                        });
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                render_theme_pack_actions(
                                    ui, pal, pack, is_active, settings, flags,
                                );
                            },
                        );
                    });
                }
            }
        }

        if !self.theme_load_errors.is_empty() {
            render_load_error_notice(
                ui,
                pal,
                l_loc(loc, "主题包加载异常", "Theme Pack Load Errors"),
                &self.theme_load_errors,
            );
        }
    }

    #[allow(dead_code)]
    fn card_theme_packs(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let active_pack = settings
            .custom_theme_pack_id
            .as_deref()
            .and_then(|id| self.theme_packs.iter().find(|p| p.id == id));
        let badge = if let Some(pack) = active_pack {
            if loc.is_english() {
                format!("Active: {}", pack.name)
            } else {
                format!("使用中：{}", pack.name)
            }
        } else if !self.theme_packs.is_empty() {
            if loc.is_english() {
                format!("{} available", self.theme_packs.len())
            } else {
                format!("{} 款可用", self.theme_packs.len())
            }
        } else {
            l_loc(loc, "使用内置主题", "Using built-in theme").to_owned()
        };
        let (badge_fg, badge_bg) = if active_pack.is_some() {
            (pal.caramel, pal.caramel_soft)
        } else if !self.theme_packs.is_empty() {
            (pal.sage, pal.sage_soft)
        } else {
            (pal.muted, pal.control_bg)
        };
        let mut reload_clicked = false;

        settings_card_with_action(
            ui,
            pal,
            l_loc(loc, "声明式主题包（.pawtheme.json）", "Theme Packs (.pawtheme.json)"),
            Some((badge.as_str(), badge_fg, badge_bg)),
            Some((l_loc(loc, "重新扫描", "Rescan"), &mut reload_clicked)),
            |ui| {
                self.render_theme_packs_body(ui, pal, settings, flags);
            },
        );

        if reload_clicked {
            flags.extra_commands.push(StageCommand::ReloadThemePacks);
            flags.theme_pack_changed = true;
        }
    }
}

fn apply_plugin_toggle(
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
    plugin_id: &str,
    enabled: bool,
) {
    if enabled {
        settings.disabled_plugins.remove(plugin_id);
    } else {
        settings.disabled_plugins.insert(plugin_id.to_owned());
    }
    if plugin_id == "ai-sessions" {
        settings.ai_sessions.enabled = enabled;
        flags.ai_sessions_changed = true;
    } else if plugin_id == "perf-monitor" {
        settings.perf_monitor_enabled = enabled;
    }
    flags.extra_commands.push(StageCommand::SetPluginEnabled {
        plugin_id: plugin_id.to_owned(),
        enabled,
    });
    flags.settings_changed = true;
    flags.plugins_changed = true;
}

fn apply_external_plugin_toggle(
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
    plugin_id: &str,
    enabled: bool,
) {
    if enabled {
        settings.enabled_external_plugins.insert(plugin_id.to_owned());
    } else {
        settings.enabled_external_plugins.remove(plugin_id);
    }
    settings.disabled_plugins.remove(plugin_id);
    flags.extra_commands.push(StageCommand::SetPluginEnabled {
        plugin_id: plugin_id.to_owned(),
        enabled,
    });
    flags.settings_changed = true;
    flags.plugins_changed = true;
}

fn render_theme_pack_actions(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    pack: &PawThemePack,
    is_active: bool,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) {
    let loc = active_locale(ui.ctx());
    if is_active {
        if themed_chip_button(ui, l_loc(loc, "切回内置", "Use Built-In"), false, pal).clicked() {
            settings.custom_theme_pack_id = None;
            flags.extra_commands.push(StageCommand::SelectThemePack(None));
            flags.theme_pack_changed = true;
            flags.settings_changed = true;
        }
        status_pill(ui, l_loc(loc, "使用中", "Active"), pal.caramel, pal.caramel_soft);
    } else if themed_chip_button(ui, l_loc(loc, "启用", "Apply"), false, pal).clicked() {
        settings.custom_theme_pack_id = Some(pack.id.clone());
        flags
            .extra_commands
            .push(StageCommand::SelectThemePack(Some(pack.id.clone())));
        flags.theme_pack_changed = true;
        flags.settings_changed = true;
    }
}

fn paint_theme_pack_dots(ui: &mut egui::Ui, pack: &PawThemePack, pal: &SettingsPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let paper = parse_pack_color(&pack.paper, pal.subtle_bg);
    let accent = parse_pack_color(&pack.accent, pal.caramel);
    let ink = parse_pack_color(&pack.ink, pal.text);
    let centers = [
        Pos2::new(rect.left() + 6.0, rect.center().y),
        Pos2::new(rect.left() + 17.0, rect.center().y),
        Pos2::new(rect.left() + 28.0, rect.center().y),
    ];
    for (center, col) in centers.into_iter().zip([paper, accent, ink]) {
        ui.painter().circle_filled(center, 4.5, col);
        ui.painter()
            .circle_stroke(center, 4.5, Stroke::new(0.8_f32, pal.divider));
    }
}

fn parse_pack_color(hex: &str, fallback: Color32) -> Color32 {
    parse_hex_rgba(hex)
        .map(|[r, g, b, _]| Color32::from_rgb(r, g, b))
        .unwrap_or(fallback)
}

fn theme_pack_subtitle(pack: &PawThemePack) -> String {
    let mut parts = Vec::new();
    if !pack.author.trim().is_empty() {
        parts.push(pack.author.trim().to_owned());
    }
    if !pack.version.trim().is_empty() {
        parts.push(format!("v{}", pack.version.trim()));
    }
    if !pack.description.trim().is_empty() {
        parts.push(pack.description.trim().to_owned());
    }
    if parts.is_empty() {
        pack.id.clone()
    } else {
        parts.join(" · ")
    }
}

fn render_load_error_notice(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    heading: &str,
    errors: &[(String, String)],
) {
    let loc = active_locale(ui.ctx());
    egui::Frame::NONE
        .fill(pal.coral_soft)
        .corner_radius(9.0)
        .stroke(Stroke::new(0.9_f32, pal.coral.gamma_multiply(0.45)))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            let count_hdr = if loc.is_english() {
                format!("{heading} ({})", errors.len())
            } else {
                format!("{heading}（{} 条）", errors.len())
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(count_hdr)
                        .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                        .color(pal.coral),
                )
                .wrap(),
            );
            for (source, reason) in errors {
                let item_txt = if loc.is_english() {
                    format!("• {source}: {reason}")
                } else {
                    format!("• {source}：{reason}")
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(item_txt)
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.coral),
                    )
                    .wrap(),
                );
            }
        });
}

fn category_badge_colors(category: PluginCategory, pal: &SettingsPalette) -> (Color32, Color32) {
    match category {
        PluginCategory::Health => (pal.sage, pal.sage_soft),
        PluginCategory::Efficiency => (pal.sapphire, pal.sapphire_soft),
        PluginCategory::Info => (pal.caramel, pal.caramel_soft),
        PluginCategory::PetCare => (pal.coral, pal.coral_soft),
        PluginCategory::SystemGuard => (pal.muted, pal.subtle_bg),
        PluginCategory::External => (pal.sapphire, pal.sapphire_soft),
    }
}

fn run_state_badge(
    loc: AppLocale,
    state: PluginRunState,
    pal: &SettingsPalette,
) -> (&'static str, Color32, Color32) {
    match state {
        PluginRunState::Active => (l_loc(loc, "运行中", "Active"), pal.sage, pal.sage_soft),
        PluginRunState::Disabled => (l_loc(loc, "已停用", "Off"), pal.muted, pal.control_bg),
        PluginRunState::NeedsConfig => {
            (l_loc(loc, "待配置", "Setup"), pal.caramel, pal.caramel_soft)
        }
        PluginRunState::Error => (l_loc(loc, "异常", "Error"), pal.coral, pal.coral_soft),
    }
}

fn matches_plugin_filter(info: &PluginInfoSnapshot, raw_query: &str) -> bool {
    let terms: Vec<String> = raw_query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|t| !t.is_empty())
        .collect();
    if terms.is_empty() {
        return true;
    }
    let id = info.meta.id.to_lowercase();
    let name = info.meta.name.to_lowercase();
    let desc = info.meta.description.to_lowercase();
    let (en_name, en_desc) = builtin_plugin_display(AppLocale::EnUs, &info.meta);
    let en_name = en_name.to_lowercase();
    let en_desc = en_desc.to_lowercase();
    let cat = info.meta.category.label().to_lowercase();
    let en_cat = plugin_category_label(AppLocale::EnUs, info.meta.category).to_lowercase();
    let keywords: Vec<String> = info
        .meta
        .keywords
        .iter()
        .map(|k| k.to_lowercase())
        .collect();

    terms.iter().all(|term| {
        id.contains(term)
            || name.contains(term)
            || desc.contains(term)
            || en_name.contains(term)
            || en_desc.contains(term)
            || cat.contains(term)
            || en_cat.contains(term)
            || keywords.iter().any(|k| k.contains(term))
    })
}

fn builtin_plugin_effectively_enabled(settings: &Settings, plugin_id: &str) -> bool {
    if settings.disabled_plugins.contains(plugin_id) {
        return false;
    }
    match plugin_id {
        "music" => settings.lyrics_enabled,
        "water" => settings.water_enabled,
        "sedentary" => settings.sedentary_enabled,
        "weather" => settings.weather_enabled,
        "calendar" => settings.calendar_enabled,
        "clipboard" => settings.safe_clipboard_enabled,
        "mail-otp" => settings.mail_otp.enabled,
        "ai-quota" => settings.ai_quota.enabled,
        "ai-sessions" => settings.ai_sessions.enabled,
        "stock-watch" => settings.stock_watch.enabled,
        "perf-monitor" => settings.perf_monitor_enabled,
        "messenger" => settings.wechat_flash_enabled,
        "device-hud" => {
            settings.bluetooth_battery_remind
                || settings.bluetooth_connection_remind
                || settings.system_status_remind
                || settings.ime_switch_remind
                || settings.privacy_device_remind
                || settings.network_status_remind
                || settings.power_status_remind
                || settings.audio_output_remind
                || settings.usb_device_remind
                || settings.display_change_remind
        }
        "offwork" => settings.offwork_remind_enabled,
        _ => true,
    }
}

fn is_builtin_plugin_enabled(settings: &Settings, info: &PluginInfoSnapshot) -> bool {
    info.state != PluginRunState::Disabled
        && builtin_plugin_effectively_enabled(settings, &info.meta.id)
}

fn fallback_builtin_plugins(settings: &Settings) -> Vec<PluginInfoSnapshot> {
    crate::app::plugins::builtin_plugin_metas()
        .into_iter()
        .map(|meta| {
            let enabled = builtin_plugin_effectively_enabled(settings, &meta.id);
            PluginInfoSnapshot {
                meta,
                enabled,
                state: if enabled {
                    PluginRunState::Active
                } else {
                    PluginRunState::Disabled
                },
                status_text: if enabled {
                    "运行中".into()
                } else {
                    "已停用".into()
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings_view::navigation::{category_for, CATEGORIES, PAGES};

    #[test]
    fn page_12_navigation_index_and_keywords_are_clean() {
        assert_eq!(PAGES.len(), 14);
        assert_eq!(page_for(SettingGroup::PluginManager), 12);
        assert_eq!(PAGES[12].title, "插件与扩展");
        let category = category_for(12, Some(SettingGroup::PluginManager));
        assert_eq!(CATEGORIES[category].title, "通用与扩展");

        let entry = &PAGES[12].groups[0];
        for hit in ["插件", "扩展", "plugin", "pawtheme", "主题包", "插件目录"] {
            assert!(
                entry.matches(&hit.to_lowercase(), PAGES[12].title),
                "Page 12 should match query {hit:?}"
            );
        }
        for miss in ["天气", "歌词", "待办", "昵称"] {
            assert!(
                !entry.matches(miss, PAGES[12].title),
                "Page 12 should not match unrelated query {miss:?}"
            );
        }
    }

    #[test]
    fn fallback_builtins_reflect_disabled_plugins_and_filter() {
        let mut settings = Settings::default();
        settings.disabled_plugins.insert("weather".into());
        let list = fallback_builtin_plugins(&settings);
        assert_eq!(list.len(), 26);
        let screenshot = list
            .iter()
            .find(|p| p.meta.id == "toolbox-screenshot")
            .unwrap();
        assert!(screenshot.enabled);
        assert!(matches_plugin_filter(screenshot, "截图"));
        assert!(matches_plugin_filter(screenshot, "OCR"));
        let window_pin = list
            .iter()
            .find(|p| p.meta.id == "toolbox-window-pin")
            .unwrap();
        assert!(window_pin.enabled);
        assert!(matches_plugin_filter(window_pin, "图钉"));
        assert!(matches_plugin_filter(window_pin, "置顶"));
        let weather = list.iter().find(|p| p.meta.id == "weather").unwrap();
        assert!(!weather.enabled);
        assert_eq!(weather.state, PluginRunState::Disabled);
        assert!(matches_plugin_filter(weather, "天气"));
        assert!(!matches_plugin_filter(weather, "剪贴板"));
        for default_off in ["stock-watch", "calendar", "mail-otp", "ai-sessions"] {
            let plugin = list.iter().find(|p| p.meta.id == default_off).unwrap();
            assert!(!plugin.enabled, "{default_off} should default to disabled");
            assert_eq!(plugin.state, PluginRunState::Disabled);
            assert!(!is_builtin_plugin_enabled(&settings, plugin));
        }
    }

    #[test]
    fn apply_plugin_toggle_updates_settings_and_emits_command() {
        let mut settings = Settings::default();
        let mut flags = SettingsSyncFlags::default();

        apply_plugin_toggle(&mut settings, &mut flags, "weather", false);
        assert!(settings.disabled_plugins.contains("weather"));
        assert!(flags.settings_changed);
        assert!(flags.plugins_changed);
        assert!(matches!(
            flags.extra_commands.last(),
            Some(StageCommand::SetPluginEnabled { plugin_id, enabled: false }) if plugin_id == "weather"
        ));

        apply_plugin_toggle(&mut settings, &mut flags, "weather", true);
        assert!(!settings.disabled_plugins.contains("weather"));
        assert!(matches!(
            flags.extra_commands.last(),
            Some(StageCommand::SetPluginEnabled { plugin_id, enabled: true }) if plugin_id == "weather"
        ));
    }

    #[test]
    fn apply_external_plugin_toggle_uses_opt_in_allowlist_without_polluting_disabled_set() {
        let mut settings = Settings::default();
        let mut flags = SettingsSyncFlags::default();
        assert!(!settings.enabled_external_plugins.contains("hello-status"));

        settings.disabled_plugins.insert("hello-status".into());
        apply_external_plugin_toggle(&mut settings, &mut flags, "hello-status", true);
        assert!(settings.enabled_external_plugins.contains("hello-status"));
        assert!(!settings.disabled_plugins.contains("hello-status"));
        assert!(flags.settings_changed);
        assert!(flags.plugins_changed);
        assert!(matches!(
            flags.extra_commands.last(),
            Some(StageCommand::SetPluginEnabled { plugin_id, enabled: true }) if plugin_id == "hello-status"
        ));

        apply_external_plugin_toggle(&mut settings, &mut flags, "hello-status", false);
        assert!(!settings.enabled_external_plugins.contains("hello-status"));
        assert!(!settings.disabled_plugins.contains("hello-status"));
        assert!(matches!(
            flags.extra_commands.last(),
            Some(StageCommand::SetPluginEnabled { plugin_id, enabled: false }) if plugin_id == "hello-status"
        ));
    }

    #[test]
    fn theme_pack_helpers_parse_colors_and_format_subtitle() {
        let pack = PawThemePack {
            schema_version: 1,
            id: "sakura-cream".into(),
            name: "樱花奶油".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: "柔和浅色主题".into(),
            mode: ThemeMode::Light,
            paper: "#FFF9FA".into(),
            ink: "#231B1E".into(),
            accent: "#E26D8A".into(),
            primary_button_fill: None,
            glass_alpha: 235,
            uses_backdrop_blur: false,
            is_borderless_black: false,
            overrides: Default::default(),
        };
        assert_eq!(
            parse_pack_color(&pack.accent, Color32::BLACK),
            Color32::from_rgb(0xE2, 0x6D, 0x8A)
        );
        assert_eq!(
            parse_pack_color("invalid", Color32::BLACK),
            Color32::BLACK
        );
        assert_eq!(theme_pack_subtitle(&pack), "Pawkit · v1.0.0 · 柔和浅色主题");
    }
}
