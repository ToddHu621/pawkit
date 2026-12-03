//! System, theme, startup, quiet overview, diagnostics, and reset settings cards.

use super::navigation::SettingGroup;
use super::{
    card_divider, setting_control_row, setting_switch_row, settings_card, SettingsBookUi,
    SettingsSyncFlags,
};
use crate::app::updater::{InstallKind, UpdateUiPhase, REPO_RELEASES_URL};
use crate::assist::open_file_or_reveal;
use crate::config::{config_dir, Settings, SettingsTheme};
use crate::shell::notice_server;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    segmented_control, settings_primary_button, sfont, sfont_w, status_pill, themed_chip_button,
    SettingsPalette, TypeRole, Weight,
};
use eframe::egui;

const REPO_HOME_URL: &str = "https://github.com/ToddHu621/pawkit";
const REPO_ISSUES_URL: &str = "https://github.com/ToddHu621/pawkit/issues";
const REPO_LICENSE_URL: &str = "https://github.com/ToddHu621/pawkit/blob/main/LICENSE";
const REPO_NOTICES_URL: &str =
    "https://github.com/ToddHu621/pawkit/blob/main/THIRD_PARTY_NOTICES.md";

fn mask_token(token: &str) -> String {
    let chars: Vec<char> = token.trim().chars().collect();
    if chars.len() <= 8 {
        return "••••••••".into();
    }
    let prefix: String = chars[..4].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}••••{suffix}")
}

fn format_update_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

impl SettingsBookUi {
    #[allow(dead_code)]
    pub(super) fn card_quiet_overview(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &Settings,
    ) {
        let mut jump: Option<SettingGroup> = None;
        settings_card(ui, pal, "免打扰总览", None, |ui| {
            let rows = [
                (
                    "全屏应用自动隐藏",
                    settings.hide_in_fullscreen,
                    if settings.hide_in_fullscreen {
                        "全屏游戏/演示时自动隐藏"
                    } else {
                        "未开启"
                    }
                    .to_owned(),
                    SettingGroup::Fullscreen,
                ),
                (
                    "午休时段静音",
                    settings.quiet_lunch_enabled,
                    if settings.quiet_lunch_enabled {
                        format!(
                            "{} 至 {} 暂停饮水与久坐提醒",
                            settings.quiet_lunch_start, settings.quiet_lunch_end
                        )
                    } else {
                        "未开启".to_owned()
                    },
                    SettingGroup::Lunch,
                ),
                (
                    "顶部遮挡自动收起",
                    settings.paw_top_auto_avoid,
                    if settings.paw_top_auto_avoid {
                        format!(
                            "{} · 已指定 {} 个应用",
                            if settings.paw_top_avoid_browsers {
                                "含常用浏览器"
                            } else {
                                "不含浏览器"
                            },
                            settings.paw_top_avoid_apps.len()
                        )
                    } else {
                        "未开启".to_owned()
                    },
                    SettingGroup::BagAvoidance,
                ),
                (
                    "默认提醒显示位置",
                    true,
                    settings.reminder_routing.default.label().to_owned(),
                    SettingGroup::ReminderRouting,
                ),
            ];
            for (idx, (title, active, detail, target)) in rows.into_iter().enumerate() {
                if idx > 0 {
                    card_divider(ui, pal);
                }
                setting_control_row(ui, title, &detail, pal, |ui| {
                    if themed_chip_button(ui, "调整", false, pal).clicked() {
                        jump = Some(target);
                    }
                    if active {
                        status_pill(ui, "已启用", pal.sage, pal.sage_soft);
                    } else {
                        status_pill(ui, "已关闭", pal.muted, pal.control_bg);
                    }
                });
            }
        });
        if let Some(group) = jump {
            self.open_setting_detail(group, None);
        }
    }

    fn reset_settings_to_defaults(
        &mut self,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let mut fresh = Settings::default();
        fresh.profile = settings.profile.clone();
        fresh.care_tasks = settings.care_tasks.clone();
        fresh.food = settings.food.clone();
        fresh.office_city = settings.office_city.clone();
        fresh.office_position = settings.office_position.clone();
        fresh.home_city = settings.home_city.clone();
        fresh.home_position = settings.home_position.clone();
        fresh.stock_watch = settings.stock_watch.clone();
        fresh.calendar_local_ics_path = settings.calendar_local_ics_path.clone();
        fresh.calendar_ics_url = settings.calendar_ics_url.clone();
        fresh.mail_otp = settings.mail_otp.clone();
        fresh.ai_quota = settings.ai_quota.clone();
        fresh.active_petpack_dir = settings.active_petpack_dir.clone();
        fresh.plugin_configs = settings.plugin_configs.clone();
        fresh.disabled_plugins = settings.disabled_plugins.clone();
        let device_hud_on = fresh.bluetooth_battery_remind
            || fresh.bluetooth_connection_remind
            || fresh.system_status_remind
            || fresh.ime_switch_remind
            || fresh.privacy_device_remind
            || fresh.network_status_remind
            || fresh.power_status_remind
            || fresh.audio_output_remind
            || fresh.usb_device_remind
            || fresh.display_change_remind;
        for (plugin_id, enabled) in [
            ("music", fresh.lyrics_enabled),
            ("water", fresh.water_enabled),
            ("sedentary", fresh.sedentary_enabled),
            ("weather", fresh.weather_enabled),
            ("calendar", fresh.calendar_enabled),
            ("clipboard", fresh.safe_clipboard_enabled),
            ("mail-otp", fresh.mail_otp.enabled),
            ("ai-quota", fresh.ai_quota.enabled),
            ("ai-sessions", fresh.ai_sessions.enabled),
            ("stock-watch", fresh.stock_watch.enabled),
            ("messenger", fresh.wechat_flash_enabled),
            ("device-hud", device_hud_on),
            ("offwork", fresh.offwork_remind_enabled),
        ] {
            if enabled {
                fresh.disabled_plugins.remove(plugin_id);
            } else {
                fresh.disabled_plugins.insert(plugin_id.to_owned());
            }
        }
        fresh.sanitize();
        let tabs = fresh.effective_paw_enabled_tabs();
        *settings = fresh;
        self.paw_hex_draft = settings.paw_custom_color.to_hex();
        self.paw_hex_error = None;
        self.paw_custom_color_open = false;
        flags.extra_commands.push(StageCommand::SetEdgeDock(None));
        flags
            .extra_commands
            .push(StageCommand::ApplyPawTabPreset(tabs));
        flags
            .extra_commands
            .push(StageCommand::SelectThemePack(None));
        flags.schedule_changed = true;
        flags.weather_changed = true;
        flags.clipboard_changed = true;
        flags.lyrics_changed = true;
        flags.calendar_changed = true;
        flags.ai_sessions_changed = true;
        flags.stock_watch_changed = true;
        flags.plugins_changed = true;
        flags.theme_pack_changed = true;
        flags.settings_changed = true;
        flags.save_now = true;
        self.save_feedback = Some((
            true,
            "已恢复默认设置（个人数据已保留）".into(),
            std::time::Instant::now(),
        ));
    }

    fn render_update_section(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let phase = self.update_snap.phase.clone();
        let install_kind = self.update_snap.install_kind;
        let is_busy = self.update_snap.is_busy();

        if setting_switch_row(
            ui,
            "auto_check_updates_sw",
            "自动检查更新",
            "启动后自动检测 GitHub 新版本，仅在设置页通过版本红点安静提示",
            &mut settings.auto_check_updates,
            pal,
        ) {
            flags.settings_changed = true;
        }

        let status_summary = match &phase {
            UpdateUiPhase::Idle => match install_kind {
                InstallKind::Installed => "当前为安装版，发现新版本后支持应用内校验并一键覆盖升级".to_owned(),
                InstallKind::Portable => "当前为便携版，发现新版本后可应用内下载并校验压缩包".to_owned(),
            },
            UpdateUiPhase::Checking => "正在向 GitHub 查询最新版本…".to_owned(),
            UpdateUiPhase::UpToDate { checked_at_hhmm } => {
                format!("当前已是最新版本（{checked_at_hhmm} 检查）")
            }
            UpdateUiPhase::Available(info) => {
                let size_hint = info
                    .asset_size_bytes
                    .map(|b| format!(" · {}", format_update_mb(b)))
                    .unwrap_or_default();
                let mode_hint = match info.install_kind {
                    InstallKind::Installed => "下载并通过 SHA-256 校验后自动拉起安装向导",
                    InstallKind::Portable => "下载并通过 SHA-256 校验后打开更新包目录",
                };
                format!("发现新版本 v{}{size_hint} · {mode_hint}", info.version)
            }
            UpdateUiPhase::Downloading {
                info,
                received,
                total,
                verifying,
            } => {
                if *verifying {
                    format!("正在校验 v{} 安装包 SHA-256 完整性…", info.version)
                } else if *total > 0 {
                    let pct = ((*received as f64 / *total as f64) * 100.0).clamp(0.0, 100.0);
                    format!(
                        "正在下载 v{} · {} / {} ({pct:.0}%)",
                        info.version,
                        format_update_mb(*received),
                        format_update_mb(*total),
                    )
                } else {
                    format!("正在下载 v{} · {}", info.version, format_update_mb(*received))
                }
            }
            UpdateUiPhase::ReadyToInstall(ready) => match ready.install_kind {
                InstallKind::Installed => {
                    format!("v{} 已下载并通过 SHA-256 校验，可立即覆盖升级", ready.version)
                }
                InstallKind::Portable => {
                    format!("v{} 便携版已校验就绪，可打开目录解压覆盖", ready.version)
                }
            },
            UpdateUiPhase::Failed { message, .. } => message.clone(),
        };

        setting_control_row(ui, "软件更新", &status_summary, pal, |ui| {
            if let UpdateUiPhase::Downloading { .. } = &phase {
                if themed_chip_button(ui, "取消下载", false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::CancelUpdateDownload);
                }
            } else {
                ui.add_enabled_ui(!is_busy, |ui| {
                    let label = if matches!(phase, UpdateUiPhase::Checking) {
                        "检查中…"
                    } else {
                        "检查更新"
                    };
                    if themed_chip_button(ui, label, false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::CheckForUpdates);
                    }
                });
            }
        });

        match &phase {
            UpdateUiPhase::Available(info) => {
                let is_ignored = settings
                    .ignored_update_version
                    .trim()
                    .trim_start_matches(['v', 'V'])
                    == info.version;
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(9.0)
                    .stroke(egui::Stroke::new(0.85_f32, pal.divider))
                    .inner_margin(egui::Margin::symmetric(11, 9))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                            status_pill(
                                ui,
                                &format!("v{}", info.version),
                                pal.coral,
                                pal.coral_soft,
                            );
                            if info.expected_sha256.is_some() {
                                status_pill(ui, "含 SHA-256 校验", pal.sage, pal.sage_soft);
                            }
                            if is_ignored {
                                status_pill(ui, "已忽略红点", pal.muted, pal.control_bg);
                            }
                        });
                        if !info.notes.is_empty() {
                            egui::ScrollArea::vertical()
                                .id_salt(("update_release_notes", &info.tag))
                                .max_height(108.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&info.notes)
                                                .font(sfont(TypeRole::Footnote))
                                                .color(pal.muted),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                            let dl_label = match info.install_kind {
                                InstallKind::Installed => "立即下载更新",
                                InstallKind::Portable => "下载校验便携包",
                            };
                            if settings_primary_button(ui, dl_label, None, pal).clicked() {
                                flags.extra_commands.push(StageCommand::StartUpdateDownload);
                            }
                            if themed_chip_button(ui, "浏览器打开", false, pal).clicked() {
                                open_file_or_reveal(std::path::Path::new(&info.release_url), false);
                            }
                            if is_ignored {
                                if themed_chip_button(ui, "恢复提醒", false, pal).clicked() {
                                    settings.ignored_update_version.clear();
                                    flags.settings_changed = true;
                                }
                            } else if themed_chip_button(ui, "忽略此版本", false, pal).clicked() {
                                settings.ignored_update_version = info.version.clone();
                                flags.settings_changed = true;
                            }
                        });
                    });
            }
            UpdateUiPhase::Downloading {
                received,
                total,
                verifying,
                ..
            } => {
                let frac = if *verifying {
                    1.0
                } else if *total > 0 {
                    (*received as f32 / *total as f32).clamp(0.02, 1.0)
                } else {
                    0.25
                };
                let bar_w = ui.available_width().max(120.0);
                let (bar_rect, _) =
                    ui.allocate_exact_size(egui::Vec2::new(bar_w, 7.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(bar_rect, 3.5, pal.control_bg);
                let fill_rect = egui::Rect::from_min_size(
                    bar_rect.min,
                    egui::Vec2::new(bar_rect.width() * frac, bar_rect.height()),
                );
                painter.rect_filled(
                    fill_rect,
                    3.5,
                    if *verifying { pal.sage } else { pal.caramel },
                );
            }
            UpdateUiPhase::ReadyToInstall(ready) => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    status_pill(ui, "SHA-256 校验通过", pal.sage, pal.sage_soft);
                    let launch_label = match ready.install_kind {
                        InstallKind::Installed => "立即启动安装程序",
                        InstallKind::Portable => "打开更新包位置",
                    };
                    if settings_primary_button(ui, launch_label, None, pal).clicked() {
                        flags
                            .extra_commands
                            .push(StageCommand::InstallDownloadedUpdate);
                    }
                    if themed_chip_button(ui, "查看发布页", false, pal).clicked() {
                        open_file_or_reveal(std::path::Path::new(&ready.release_url), false);
                    }
                });
            }
            UpdateUiPhase::Failed {
                release_url,
                retry_info,
                ..
            } => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    if retry_info.is_some() {
                        if themed_chip_button(ui, "重试下载", false, pal).clicked() {
                            flags.extra_commands.push(StageCommand::StartUpdateDownload);
                        }
                    } else if themed_chip_button(ui, "重试检查", false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::CheckForUpdates);
                    }
                    let url = if release_url.is_empty() {
                        REPO_RELEASES_URL
                    } else {
                        release_url.as_str()
                    };
                    if themed_chip_button(ui, "前往发布页下载", false, pal).clicked() {
                        open_file_or_reveal(std::path::Path::new(url), false);
                    }
                });
            }
            UpdateUiPhase::Idle | UpdateUiPhase::Checking | UpdateUiPhase::UpToDate { .. } => {}
        }
    }

    pub(super) fn body_about_and_reset(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new("关于小兜 · Pawkit")
                        .font(sfont_w(TypeRole::Headline, Weight::Bold))
                        .color(pal.text),
                );
                status_pill(ui, &ver, pal.caramel, pal.caramel_soft);
            });
            self.render_update_section(ui, pal, settings, flags);
            card_divider(ui, pal);
            ui.add(
                egui::Label::new(
                    egui::RichText::new("快捷操作：在桌宠上滚动滚轮可缩放大小 · 拖动百宝袋到屏幕顶边可吸顶，下拉可脱离 · 在设置里按 Ctrl+F 可快速搜索。")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                if themed_chip_button(ui, "项目主页", false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_HOME_URL), false);
                }
                if themed_chip_button(ui, "问题反馈", false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_ISSUES_URL), false);
                }
                if themed_chip_button(ui, "开源协议", false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_LICENSE_URL), false);
                }
                if themed_chip_button(ui, "第三方许可", false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_NOTICES_URL), false);
                }
            });
            card_divider(ui, pal);
            setting_control_row(
                ui,
                "恢复默认设置",
                "仅重置外观、位置与提醒偏好；保留你的爱宠档案、待办、护理、口粮、城市、日程、自选股、邮箱与 AI 账号",
                pal,
                |ui| {
                    if self.confirm_danger_chip(
                        ui,
                        "settings-reset-defaults",
                        "恢复默认",
                        "确认恢复？",
                        pal,
                    ) {
                        self.reset_settings_to_defaults(settings, flags);
                    }
                },
            );
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_about_and_reset(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        settings_card(
            ui,
            pal,
            "关于小兜 · Pawkit",
            Some((&ver, pal.caramel, pal.caramel_soft)),
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("快捷操作：在桌宠上滚动滚轮可缩放大小 · 拖动百宝袋到屏幕顶边可吸顶，下拉可脱离 · 在设置里按 Ctrl+F 可快速搜索。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
                card_divider(ui, pal);
                setting_control_row(
                    ui,
                    "恢复默认设置",
                    "仅重置外观、位置与提醒偏好；保留你的爱宠档案、待办、护理、口粮、城市、日程、自选股、邮箱与 AI 账号",
                    pal,
                    |ui| {
                        if self.confirm_danger_chip(
                            ui,
                            "settings-reset-defaults",
                            "恢复默认",
                            "确认恢复？",
                            pal,
                        ) {
                            self.reset_settings_to_defaults(settings, flags);
                        }
                    },
                );
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_settings_theme(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "设置窗口主题", None, |ui| {
            setting_control_row(ui, "显示模式", "", pal, |ui| {
                let opts = [
                    (SettingsTheme::CreamLight, "浅色"),
                    (SettingsTheme::MochaDark, "深色"),
                    (SettingsTheme::System, "跟随系统"),
                ];
                if segmented_control(ui, &mut settings.settings_theme, &opts, 66.0, pal) {
                    flags.settings_changed = true;
                }
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_fullscreen(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "全屏显示", None, |ui| {
            if setting_switch_row(
                ui,
                "fullscreen_hide_sw",
                "使用全屏应用时暂时隐藏",
                "例如全屏游戏、视频或演示文稿",
                &mut settings.hide_in_fullscreen,
                pal,
            ) {
                flags.settings_changed = true;
            }

        });
    }

    #[allow(dead_code)]
    pub(super) fn card_startup(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        autostart: bool,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "随 Windows 启动", None, |ui| {
            let mut auto_flag = autostart;
            if setting_switch_row(
                ui,
                "autostart_sw",
                "开机时启动小兜",
                "",
                &mut auto_flag,
                pal,
            ) {
                flags.toggle_autostart = Some(auto_flag);
            }
        });
    }

    pub(super) fn body_graphics_and_storage(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        compat_running: bool,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let prev_compat = settings.render_compat;
            if setting_switch_row(
                ui,
                "render_compat_sw",
                "使用兼容显示模式",
                "看到黑框或画面异常时可尝试，重启小兜后生效",
                &mut settings.render_compat,
                pal,
            ) {
                if !settings.render_compat {
                    settings.render_compat_reason.clear();
                }
                flags.settings_changed = true;
            }
            if prev_compat != settings.render_compat || settings.render_compat != compat_running {
                status_pill(ui, "重启后生效", pal.caramel, pal.caramel_soft);
            }
            if !settings.render_compat_reason.is_empty() {
                egui::CollapsingHeader::new("查看显示诊断详情").show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&settings.render_compat_reason).color(pal.muted),
                        )
                        .wrap(),
                    );
                });
            }
            card_divider(ui, pal);
            if setting_switch_row(
                ui,
                "oled_pixel_shift_sw",
                "OLED 防烧屏像素偏移",
                "停靠收起静止时沿自由轴缓慢微移 ±3px",
                &mut settings.oled_pixel_shift,
                pal,
            ) {
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            setting_control_row(
                ui,
                "诊断摘要",
                "包含版本、显示模式、主题与运行状态，可一键复制用于排查问题。",
                pal,
                |ui| {
                    if themed_chip_button(ui, "复制诊断摘要", false, pal).clicked() {
                        #[cfg(windows)]
                        let caption = "Windows";
                        #[cfg(not(windows))]
                        let caption = std::env::consts::OS;
                        let skin_desc = match settings.custom_theme_pack_id.as_deref() {
                            Some(pack_id) => format!("自定义主题包（{pack_id}）"),
                            None => settings.desktop_skin.label().to_owned(),
                        };
                        let opacity_desc = match settings.desktop_skin_opacity_pct {
                            Some(pct) => format!("自定义 {pct}%"),
                            None => "跟随主题默认".to_owned(),
                        };
                        let blur_desc = match settings.desktop_skin_blur_override {
                            Some(true) => "强制开启",
                            Some(false) => "强制关闭",
                            None => "跟随主题默认",
                        };
                        let info = format!(
                            "小兜 v{}\n系统：{}\n桌面主题：{}\n背景不透明度：{} · 背景模糊：{} · 亮度自适应：{}\n设置外观：{}\n显示兼容模式：{}\n桌宠形态：{}（{}%）\n百宝袋位置：{}（已启用 {} 个工具）\nAI 会话追踪：{} · 天气服务：{}",
                            env!("CARGO_PKG_VERSION"),
                            caption,
                            skin_desc,
                            opacity_desc,
                            blur_desc,
                            if settings.backdrop_luma_adapt { "开" } else { "关" },
                            settings.settings_theme.label(),
                            if compat_running { "正在使用" } else { "未使用" },
                            settings.pet_display_mode().label(),
                            settings.stage_scale_percent(),
                            settings.paw_anchor_mode.label(),
                            settings.effective_paw_enabled_tabs().len(),
                            if settings.ai_sessions.enabled { "开启" } else { "关闭" },
                            if settings.weather_enabled { "开启" } else { "关闭" },
                        );
                        ui.ctx().copy_text(info);
                        self.save_feedback = Some((
                            true,
                            "已复制诊断摘要".into(),
                            std::time::Instant::now(),
                        ));
                    }
                },
            );
            setting_control_row(
                ui,
                "配置备份与迁移",
                "一键导出或导入本机配置用于换机迁移（含外观、胶囊、桌宠、自选股、日程与插件偏好，不含密码与密钥）",
                pal,
                |ui| {
                    if themed_chip_button(ui, "导出配置", false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::ExportConfigBackup);
                    }
                    if themed_chip_button(ui, "导入配置", false, pal).clicked() {
                        flags.extra_commands.push(StageCommand::ImportConfigBackup);
                    }
                },
            );
            setting_control_row(
                ui,
                "本机数据",
                "设置、记录和角色都保存在这台电脑上",
                pal,
                |ui| {
                    let dir = config_dir();
                    let logs = dir.join("diagnostics");
                    if themed_chip_button(ui, "打开日志", false, pal).clicked() {
                        let _ = std::fs::create_dir_all(&logs);
                        open_file_or_reveal(&logs, false);
                    }
                    if themed_chip_button(ui, "打开文件夹", false, pal).clicked() {
                        let _ = std::fs::create_dir_all(&dir);
                        open_file_or_reveal(&dir, false);
                    }
                },
            );
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_graphics_and_storage(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        compat_running: bool,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "显示异常与数据", None, |ui| {
            self.body_graphics_and_storage(ui, pal, settings, compat_running, flags);
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_reduce_motion(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "动画效果", None, |ui| {
            if setting_switch_row(ui, "paw_reduce_motion_sw", "减少动画",
                "减少百宝袋开合与设置页切换的动画", &mut settings.paw_reduce_motion, pal)
            {
                flags.settings_changed = true;
            }
        });
    }

    pub(super) fn body_notice_api(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let snap = notice_server::ui_snapshot(ui.ctx());
        let addr = if snap.bind_addr.is_empty() {
            format!("127.0.0.1:{}", settings.notice_api_port)
        } else {
            snap.bind_addr.clone()
        };
        let masked = mask_token(&snap.token);
        let detail = match &snap.error {
            Some(err) => format!("{addr} · {err}"),
            None => format!("监听地址 {addr} · 令牌 {masked}"),
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            setting_control_row(
                ui,
                "监听端口",
                "仅监听 127.0.0.1 本机回环；修改端口后重启生效",
                pal,
                |ui| {
                    let mut port = i32::from(settings.notice_api_port);
                    if crate::ui::theme::number_stepper(
                        ui,
                        "notice_api_port_step",
                        &mut port,
                        1024..=65535,
                        1.0,
                        "",
                        82.0,
                        pal,
                    ) {
                        settings.notice_api_port = port as u16;
                        flags.settings_changed = true;
                    }
                },
            );
            card_divider(ui, pal);
            setting_control_row(ui, "接口凭据", &detail, pal, |ui| {
                if themed_chip_button(ui, "重置令牌", false, pal).clicked() {
                    flags
                        .extra_commands
                        .push(StageCommand::RegenerateNoticeApiToken);
                }
                if themed_chip_button(ui, "复制令牌", false, pal).clicked() {
                    if !snap.token.is_empty() {
                        ui.ctx().copy_text(snap.token.clone());
                        flags
                            .extra_commands
                            .push(StageCommand::NotifyCopied("已复制 Notice API 令牌"));
                    }
                }
            });
            ui.add_space(2.0);
            egui::CollapsingHeader::new(
                egui::RichText::new("接口协议说明")
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            )
            .id_salt("notice_api_protocol_help")
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            "向本机 TCP 地址发送一行 UTF-8 JSON（末尾换行），携带令牌即可触发提醒或更新百宝袋：",
                        )
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(
                            r#"{"version":1,"token":"<token>","method":"notify","title":"构建完成","body":"全部通过"}"#,
                        )
                        .font(sfont(TypeRole::Code))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            });
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_notice_api(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let snap = notice_server::ui_snapshot(ui.ctx());
        let pill = if snap.error.is_some() {
            Some(("监听失败", pal.coral, pal.coral_soft))
        } else if settings.notice_api_enabled && snap.running {
            Some(("运行中", pal.sage, pal.sage_soft))
        } else {
            Some(("已关闭", pal.muted, pal.control_bg))
        };
        settings_card(ui, pal, "本机通知接口", pill, |ui| {
            if setting_switch_row(
                ui,
                "notice_api_enabled_sw",
                "允许本机程序发送通知",
                "允许本机其他程序发送提醒或更新百宝袋信息",
                &mut settings.notice_api_enabled,
                pal,
            ) {
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            self.body_notice_api(ui, pal, settings, flags);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_token_handles_short_ascii_and_multibyte_utf8_without_panicking() {
        assert_eq!(mask_token(""), "••••••••");
        assert_eq!(mask_token("12345678"), "••••••••");
        assert_eq!(mask_token("abcdefghijkl"), "abcd••••ijkl");
        assert_eq!(mask_token("小兜令牌测试值九十十一"), "小兜令牌••••九十十一");
        assert_eq!(mask_token("🐾🐱token🔥✨测试结束"), "🐾🐱to••••测试结束");
    }
}
