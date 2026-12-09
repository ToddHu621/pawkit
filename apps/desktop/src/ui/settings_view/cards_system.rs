//! System, theme, startup, quiet overview, diagnostics, and reset settings cards.

use super::navigation::SettingGroup;
use super::{
    card_divider, setting_control_row, setting_switch_row, settings_card, SettingsBookUi,
    SettingsSyncFlags,
};
use crate::app::updater::{InstallKind, UpdateUiPhase, REPO_RELEASES_URL};
use crate::assist::open_file_or_reveal;
use crate::config::{config_dir, ReminderRoute, Settings, SettingsTheme};
use crate::shell::notice_server;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    segmented_control, settings_primary_button, sfont, sfont_w, status_pill, themed_chip_button,
    SettingsPalette, TypeRole, Weight,
};
use eframe::egui;

fn reminder_route_label(loc: AppLocale, route: ReminderRoute) -> &'static str {
    if !loc.is_english() {
        return route.label();
    }
    match route {
        ReminderRoute::Recommended => "Smart Default",
        ReminderRoute::Bag => "Paw Bag Only",
        ReminderRoute::Pet => "Pet Only",
        ReminderRoute::Both => "Both",
    }
}

const REPO_HOME_URL: &str = "https://github.com/ToddHu621/pawkit";
const REPO_ISSUES_URL: &str = "https://github.com/ToddHu621/pawkit/issues";
const REPO_LICENSE_URL: &str = "https://github.com/ToddHu621/pawkit/blob/main/LICENSE";
const REPO_NOTICES_URL: &str =
    "https://github.com/ToddHu621/pawkit/blob/main/THIRD_PARTY_NOTICES.md";

pub(super) fn mask_token(token: &str) -> String {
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
        let loc = active_locale(ui.ctx());
        let mut jump: Option<SettingGroup> = None;
        settings_card(ui, pal, l_loc(loc, "免打扰总览", "Quiet Mode Overview"), None, |ui| {
            let rows = [
                (
                    l_loc(loc, "全屏应用自动隐藏", "Hide in Fullscreen"),
                    settings.hide_in_fullscreen,
                    if settings.hide_in_fullscreen {
                        l_loc(
                            loc,
                            "全屏游戏/演示时自动隐藏",
                            "Auto-hides in fullscreen games/presentations",
                        )
                    } else {
                        l_loc(loc, "未开启", "Off")
                    }
                    .to_owned(),
                    SettingGroup::Fullscreen,
                ),
                (
                    l_loc(loc, "午休时段静音", "Lunch Quiet Hours"),
                    settings.quiet_lunch_enabled,
                    if settings.quiet_lunch_enabled {
                        if loc.is_english() {
                            format!(
                                "Pauses water & stretch {} to {}",
                                settings.quiet_lunch_start, settings.quiet_lunch_end
                            )
                        } else {
                            format!(
                                "{} 至 {} 暂停饮水与久坐提醒",
                                settings.quiet_lunch_start, settings.quiet_lunch_end
                            )
                        }
                    } else {
                        l_loc(loc, "未开启", "Off").to_owned()
                    },
                    SettingGroup::Lunch,
                ),
                (
                    l_loc(loc, "顶部遮挡自动收起", "Auto-Avoid Top Overlap"),
                    settings.paw_top_auto_avoid,
                    if settings.paw_top_auto_avoid {
                        if loc.is_english() {
                            format!(
                                "{} · {} app(s) listed",
                                if settings.paw_top_avoid_browsers {
                                    "Browsers included"
                                } else {
                                    "Browsers excluded"
                                },
                                settings.paw_top_avoid_apps.len()
                            )
                        } else {
                            format!(
                                "{} · 已指定 {} 个应用",
                                if settings.paw_top_avoid_browsers {
                                    "含常用浏览器"
                                } else {
                                    "不含浏览器"
                                },
                                settings.paw_top_avoid_apps.len()
                            )
                        }
                    } else {
                        l_loc(loc, "未开启", "Off").to_owned()
                    },
                    SettingGroup::BagAvoidance,
                ),
                (
                    l_loc(loc, "默认提醒显示位置", "Default Reminder Placement"),
                    true,
                    reminder_route_label(loc, settings.reminder_routing.default).to_owned(),
                    SettingGroup::ReminderRouting,
                ),
            ];
            for (idx, (title, active, detail, target)) in rows.into_iter().enumerate() {
                if idx > 0 {
                    card_divider(ui, pal);
                }
                setting_control_row(ui, title, &detail, pal, |ui| {
                    if themed_chip_button(ui, l_loc(loc, "调整", "Edit"), false, pal).clicked() {
                        jump = Some(target);
                    }
                    if active {
                        status_pill(ui, l_loc(loc, "已启用", "On"), pal.sage, pal.sage_soft);
                    } else {
                        status_pill(ui, l_loc(loc, "已关闭", "Off"), pal.muted, pal.control_bg);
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
        loc: AppLocale,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let mut fresh = Settings {
            profile: settings.profile.clone(),
            care_tasks: settings.care_tasks.clone(),
            food: settings.food.clone(),
            office_city: settings.office_city.clone(),
            office_position: settings.office_position.clone(),
            home_city: settings.home_city.clone(),
            home_position: settings.home_position.clone(),
            stock_watch: settings.stock_watch.clone(),
            calendar_local_ics_path: settings.calendar_local_ics_path.clone(),
            calendar_ics_url: settings.calendar_ics_url.clone(),
            mail_otp: settings.mail_otp.clone(),
            ai_quota: settings.ai_quota.clone(),
            active_petpack_dir: settings.active_petpack_dir.clone(),
            plugin_configs: settings.plugin_configs.clone(),
            disabled_plugins: settings.disabled_plugins.clone(),
            ..Settings::default()
        };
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
            ("perf-monitor", fresh.perf_monitor_enabled),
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
            l_loc(
                loc,
                "已恢复默认设置（个人数据已保留）",
                "Defaults restored (your personal data was kept)",
            )
            .into(),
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
        let loc = active_locale(ui.ctx());
        let phase = self.update_snap.phase.clone();
        let install_kind = self.update_snap.install_kind;
        let is_busy = self.update_snap.is_busy();

        if setting_switch_row(
            ui,
            "auto_check_updates_sw",
            l_loc(loc, "自动检查更新", "Auto-check for updates"),
            l_loc(
                loc,
                "启动后自动检测 GitHub（及备用镜像）新版本，仅在设置页通过版本红点安静提示",
                "Checks GitHub (and mirrors) on launch; shows a quiet red dot in Settings",
            ),
            &mut settings.auto_check_updates,
            pal,
        ) {
            flags.settings_changed = true;
        }

        let status_summary = match &phase {
            UpdateUiPhase::Idle => match install_kind {
                InstallKind::Installed => l_loc(
                    loc,
                    "当前为安装版，发现新版本后支持应用内校验并一键覆盖升级",
                    "Installed build — supports in-app SHA-256 verification and one-click upgrade",
                )
                .to_owned(),
                InstallKind::Portable => l_loc(
                    loc,
                    "当前为便携版，发现新版本后可应用内下载并校验压缩包",
                    "Portable build — downloads and verifies update archive in-app",
                )
                .to_owned(),
            },
            UpdateUiPhase::Checking => l_loc(
                loc,
                "正在向 GitHub 查询最新版本…",
                "Checking GitHub for updates…",
            )
            .to_owned(),
            UpdateUiPhase::UpToDate { checked_at_hhmm } => {
                if loc.is_english() {
                    format!("Up to date (checked {checked_at_hhmm})")
                } else {
                    format!("当前已是最新版本（{checked_at_hhmm} 检查）")
                }
            }
            UpdateUiPhase::Available(info) => {
                let size_hint = info
                    .asset_size_bytes
                    .map(|b| format!(" · {}", format_update_mb(b)))
                    .unwrap_or_default();
                let mode_hint = match info.install_kind {
                    InstallKind::Installed => l_loc(
                        loc,
                        "下载并通过 SHA-256 校验后自动拉起安装向导",
                        "Downloads, verifies SHA-256, and launches installer",
                    ),
                    InstallKind::Portable => l_loc(
                        loc,
                        "下载并通过 SHA-256 校验后打开更新包目录",
                        "Downloads, verifies SHA-256, and opens folder",
                    ),
                };
                if loc.is_english() {
                    format!("Update v{}{size_hint} available · {mode_hint}", info.version)
                } else {
                    format!("发现新版本 v{}{size_hint} · {mode_hint}", info.version)
                }
            }
            UpdateUiPhase::Downloading {
                info,
                received,
                total,
                verifying,
            } => {
                if *verifying {
                    if loc.is_english() {
                        format!("Verifying SHA-256 for v{}…", info.version)
                    } else {
                        format!("正在校验 v{} 安装包 SHA-256 完整性…", info.version)
                    }
                } else if *total > 0 {
                    let pct = ((*received as f64 / *total as f64) * 100.0).clamp(0.0, 100.0);
                    if loc.is_english() {
                        format!(
                            "Downloading v{} · {} / {} ({pct:.0}%)",
                            info.version,
                            format_update_mb(*received),
                            format_update_mb(*total),
                        )
                    } else {
                        format!(
                            "正在下载 v{} · {} / {} ({pct:.0}%)",
                            info.version,
                            format_update_mb(*received),
                            format_update_mb(*total),
                        )
                    }
                } else if loc.is_english() {
                    format!("Downloading v{} · {}", info.version, format_update_mb(*received))
                } else {
                    format!("正在下载 v{} · {}", info.version, format_update_mb(*received))
                }
            }
            UpdateUiPhase::ReadyToInstall(ready) => match ready.install_kind {
                InstallKind::Installed if settings.auto_install_update_on_exit => {
                    if loc.is_english() {
                        format!(
                            "v{} verified — installs silently on tray exit (or install now)",
                            ready.version
                        )
                    } else {
                        format!(
                            "v{} 已校验就绪，托盘退出时将自动静默升级（也可立即安装）",
                            ready.version
                        )
                    }
                }
                InstallKind::Installed => {
                    if loc.is_english() {
                        format!("v{} downloaded & verified — ready to install", ready.version)
                    } else {
                        format!("v{} 已下载并通过 SHA-256 校验，可立即覆盖升级", ready.version)
                    }
                }
                InstallKind::Portable => {
                    if loc.is_english() {
                        format!("v{} portable archive verified — open folder to extract", ready.version)
                    } else {
                        format!("v{} 便携版已校验就绪，可打开目录解压覆盖", ready.version)
                    }
                }
            },
            UpdateUiPhase::Failed { message, .. } => message.clone(),
        };

        setting_control_row(ui, l_loc(loc, "软件更新", "Software Updates"), &status_summary, pal, |ui| {
            if let UpdateUiPhase::Downloading { .. } = &phase {
                if themed_chip_button(ui, l_loc(loc, "取消下载", "Cancel"), false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::CancelUpdateDownload);
                }
            } else {
                ui.add_enabled_ui(!is_busy, |ui| {
                    let label = if matches!(phase, UpdateUiPhase::Checking) {
                        l_loc(loc, "检查中…", "Checking…")
                    } else {
                        l_loc(loc, "检查更新", "Check Updates")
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
                                status_pill(
                                    ui,
                                    l_loc(loc, "含 SHA-256 校验", "SHA-256 Verified"),
                                    pal.sage,
                                    pal.sage_soft,
                                );
                            }
                            if is_ignored {
                                status_pill(
                                    ui,
                                    l_loc(loc, "已忽略红点", "Ignored"),
                                    pal.muted,
                                    pal.control_bg,
                                );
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
                                InstallKind::Installed => {
                                    l_loc(loc, "立即下载更新", "Download Update")
                                }
                                InstallKind::Portable => {
                                    l_loc(loc, "下载校验便携包", "Download Portable")
                                }
                            };
                            if settings_primary_button(ui, dl_label, None, pal).clicked() {
                                flags.extra_commands.push(StageCommand::StartUpdateDownload);
                            }
                            if themed_chip_button(
                                ui,
                                l_loc(loc, "浏览器打开", "Open in Browser"),
                                false,
                                pal,
                            )
                            .clicked()
                            {
                                open_file_or_reveal(std::path::Path::new(&info.release_url), false);
                            }
                            if is_ignored {
                                if themed_chip_button(
                                    ui,
                                    l_loc(loc, "恢复提醒", "Unignore"),
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    settings.ignored_update_version.clear();
                                    flags.settings_changed = true;
                                }
                            } else if themed_chip_button(
                                ui,
                                l_loc(loc, "忽略此版本", "Ignore Version"),
                                false,
                                pal,
                            )
                            .clicked()
                            {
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
                    status_pill(
                        ui,
                        l_loc(loc, "SHA-256 校验通过", "SHA-256 Verified"),
                        pal.sage,
                        pal.sage_soft,
                    );
                    let launch_label = match ready.install_kind {
                        InstallKind::Installed => l_loc(loc, "立即启动安装程序", "Install Now"),
                        InstallKind::Portable => l_loc(loc, "打开更新包位置", "Open Package"),
                    };
                    if settings_primary_button(ui, launch_label, None, pal).clicked() {
                        flags
                            .extra_commands
                            .push(StageCommand::InstallDownloadedUpdate);
                    }
                    if themed_chip_button(ui, l_loc(loc, "查看发布页", "Release Notes"), false, pal)
                        .clicked()
                    {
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
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "重试下载", "Retry Download"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            flags.extra_commands.push(StageCommand::StartUpdateDownload);
                        }
                    } else if themed_chip_button(
                        ui,
                        l_loc(loc, "重试检查", "Retry Check"),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        flags.extra_commands.push(StageCommand::CheckForUpdates);
                    }
                    let url = if release_url.is_empty() {
                        REPO_RELEASES_URL
                    } else {
                        release_url.as_str()
                    };
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "前往发布页下载", "Download on GitHub"),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        open_file_or_reveal(std::path::Path::new(url), false);
                    }
                });
            }
            UpdateUiPhase::Idle | UpdateUiPhase::Checking | UpdateUiPhase::UpToDate { .. } => {}
        }
        if install_kind == InstallKind::Installed
            && setting_switch_row(
                ui,
                "auto_install_update_on_exit_sw",
                l_loc(
                    loc,
                    "后台下载并在托盘退出时自动安装",
                    "Download & install silently on exit",
                ),
                l_loc(
                    loc,
                    "发现新版本后静默下载并通过 SHA-256 校验，不打断工作；从托盘退出时自动静默升级",
                    "Silently downloads & verifies updates in the background, then upgrades on tray exit",
                ),
                &mut settings.auto_install_update_on_exit,
                pal,
            )
        {
            flags.settings_changed = true;
        }
    }

    pub(super) fn body_about_and_reset(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new(l_loc(loc, "关于小兜 · Pawkit", "About Pawkit"))
                        .font(sfont_w(TypeRole::Headline, Weight::Bold))
                        .color(pal.text),
                );
                status_pill(ui, &ver, pal.caramel, pal.caramel_soft);
            });
            self.render_update_section(ui, pal, settings, flags);
            card_divider(ui, pal);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "快捷操作：在桌宠上滚动滚轮可缩放大小 · 拖动百宝袋到屏幕顶边可吸顶，下拉可脱离 · 在设置里按 Ctrl+F 可快速搜索。",
                        "Tips: Scroll on pet to resize · Drag Paw Bag to screen top to dock, pull down to detach · Press Ctrl+F to search Settings.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                if themed_chip_button(ui, l_loc(loc, "项目主页", "GitHub"), false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_HOME_URL), false);
                }
                if themed_chip_button(ui, l_loc(loc, "问题反馈", "Issues"), false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_ISSUES_URL), false);
                }
                if themed_chip_button(ui, l_loc(loc, "开源协议", "License"), false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_LICENSE_URL), false);
                }
                if themed_chip_button(ui, l_loc(loc, "第三方许可", "Notices"), false, pal).clicked() {
                    open_file_or_reveal(std::path::Path::new(REPO_NOTICES_URL), false);
                }
            });
            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "恢复默认设置", "Reset Settings"),
                l_loc(
                    loc,
                    "仅重置外观、位置与提醒偏好；保留你的爱宠档案、待办、护理、口粮、城市、日程、自选股、邮箱与 AI 账号",
                    "Resets look, layout & reminder preferences; keeps your pet profile, todos, care, food, cities, calendar, stocks, mail & AI accounts",
                ),
                pal,
                |ui| {
                    if self.confirm_danger_chip(
                        ui,
                        "settings-reset-defaults",
                        l_loc(loc, "恢复默认", "Reset"),
                        l_loc(loc, "确认恢复？", "Reset?"),
                        pal,
                    ) {
                        self.reset_settings_to_defaults(loc, settings, flags);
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
        let loc = active_locale(ui.ctx());
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        settings_card(
            ui,
            pal,
            l_loc(loc, "关于小兜 · Pawkit", "About Pawkit"),
            Some((&ver, pal.caramel, pal.caramel_soft)),
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "快捷操作：在桌宠上滚动滚轮可缩放大小 · 拖动百宝袋到屏幕顶边可吸顶，下拉可脱离 · 在设置里按 Ctrl+F 可快速搜索。",
                            "Tips: Scroll on pet to resize · Drag Paw Bag to screen top to dock, pull down to detach · Press Ctrl+F to search Settings.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
                card_divider(ui, pal);
                setting_control_row(
                    ui,
                    l_loc(loc, "恢复默认设置", "Reset Settings"),
                    l_loc(
                        loc,
                        "仅重置外观、位置与提醒偏好；保留你的爱宠档案、待办、护理、口粮、城市、日程、自选股、邮箱与 AI 账号",
                        "Resets look, layout & reminder preferences; keeps your pet profile, todos, care, food, cities, calendar, stocks, mail & AI accounts",
                    ),
                    pal,
                    |ui| {
                        if self.confirm_danger_chip(
                            ui,
                            "settings-reset-defaults",
                            l_loc(loc, "恢复默认", "Reset"),
                            l_loc(loc, "确认恢复？", "Reset?"),
                            pal,
                        ) {
                            self.reset_settings_to_defaults(loc, settings, flags);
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "设置窗口主题", "Settings Theme"), None, |ui| {
            setting_control_row(ui, l_loc(loc, "显示模式", "Appearance"), "", pal, |ui| {
                let opts = [
                    (SettingsTheme::CreamLight, l_loc(loc, "浅色", "Light")),
                    (SettingsTheme::MochaDark, l_loc(loc, "深色", "Dark")),
                    (SettingsTheme::System, l_loc(loc, "跟随系统", "System")),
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "全屏显示", "Fullscreen"), None, |ui| {
            if setting_switch_row(
                ui,
                "fullscreen_hide_sw",
                l_loc(loc, "使用全屏应用时暂时隐藏", "Hide during fullscreen apps"),
                l_loc(loc, "例如全屏游戏、视频或演示文稿", "Such as fullscreen games, videos, or presentations"),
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "随 Windows 启动", "Launch at Startup"), None, |ui| {
            let mut auto_flag = autostart;
            if setting_switch_row(
                ui,
                "autostart_sw",
                l_loc(loc, "开机时启动小兜", "Start Pawkit with Windows"),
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
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let prev_compat = settings.render_compat;
            if setting_switch_row(
                ui,
                "render_compat_sw",
                l_loc(loc, "使用兼容显示模式", "Compatibility rendering mode"),
                l_loc(
                    loc,
                    "看到黑框或画面异常时可尝试，重启小兜后生效",
                    "Try this if you see black borders or glitches (requires restart)",
                ),
                &mut settings.render_compat,
                pal,
            ) {
                if !settings.render_compat {
                    settings.render_prefer_vulkan = false;
                    settings.render_compat_reason.clear();
                }
                flags.settings_changed = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                let backend_txt = if loc.is_english() {
                    format!("Renderer: {}", crate::shell::diagnostics::active_backend_label())
                } else {
                    format!("当前渲染：{}", crate::shell::diagnostics::active_backend_label())
                };
                status_pill(ui, &backend_txt, pal.muted, pal.control_bg);
                if prev_compat != settings.render_compat || settings.render_compat != compat_running {
                    status_pill(
                        ui,
                        l_loc(loc, "重启后生效", "Restart required"),
                        pal.caramel,
                        pal.caramel_soft,
                    );
                }
                if settings.render_prefer_vulkan {
                    status_pill(
                        ui,
                        l_loc(loc, "已启用 Vulkan 优先", "Vulkan preferred"),
                        pal.sage,
                        pal.sage_soft,
                    );
                    if themed_chip_button(ui, l_loc(loc, "恢复默认顺序", "Reset Order"), false, pal)
                        .clicked()
                    {
                        settings.render_prefer_vulkan = false;
                        settings.render_compat_reason.clear();
                        flags.settings_changed = true;
                    }
                }
            });
            if !settings.render_compat_reason.is_empty() {
                egui::CollapsingHeader::new(l_loc(loc, "查看显示诊断详情", "Display Diagnostics"))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&settings.render_compat_reason)
                                    .color(pal.muted),
                            )
                            .wrap(),
                        );
                    });
            }
            card_divider(ui, pal);
            if setting_switch_row(
                ui,
                "oled_pixel_shift_sw",
                l_loc(loc, "OLED 防烧屏像素偏移", "OLED pixel shift"),
                l_loc(
                    loc,
                    "停靠收起静止时沿自由轴缓慢微移 ±3px",
                    "Gently shifts ±3px when docked and idle to prevent OLED burn-in",
                ),
                &mut settings.oled_pixel_shift,
                pal,
            ) {
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "pin_virtual_desktops_sw",
                l_loc(loc, "跨虚拟桌面常驻（桌宠与胶囊）", "Show on all virtual desktops"),
                l_loc(
                    loc,
                    "切换 Windows 虚拟桌面时始终跟随显示；仅固定桌宠与顶部胶囊视图，不影响设置窗口",
                    "Keeps pet and top capsule visible across Windows virtual desktops (excludes Settings)",
                ),
                &mut settings.pin_across_virtual_desktops,
                pal,
            ) {
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "诊断摘要", "Diagnostic Summary"),
                l_loc(
                    loc,
                    "包含版本、显示模式、主题与运行状态，可一键复制用于排查问题。",
                    "Version, renderer, theme & runtime status for quick troubleshooting.",
                ),
                pal,
                |ui| {
                    if themed_chip_button(ui, l_loc(loc, "复制诊断摘要", "Copy Summary"), false, pal)
                        .clicked()
                    {
                        #[cfg(windows)]
                        let caption = "Windows";
                        #[cfg(not(windows))]
                        let caption = std::env::consts::OS;
                        let skin_desc = match settings.custom_theme_pack_id.as_deref() {
                            Some(pack_id) => {
                                if loc.is_english() {
                                    format!("Custom Theme Pack ({pack_id})")
                                } else {
                                    format!("自定义主题包（{pack_id}）")
                                }
                            }
                            None => settings.desktop_skin.label().to_owned(),
                        };
                        let opacity_desc = match settings.desktop_skin_opacity_pct {
                            Some(pct) => {
                                if loc.is_english() {
                                    format!("Custom {pct}%")
                                } else {
                                    format!("自定义 {pct}%")
                                }
                            }
                            None => l_loc(loc, "跟随主题默认", "Theme Default").to_owned(),
                        };
                        let blur_desc = match settings.desktop_skin_blur_override {
                            Some(true) => l_loc(loc, "强制开启", "Force On"),
                            Some(false) => l_loc(loc, "强制关闭", "Force Off"),
                            None => l_loc(loc, "跟随主题默认", "Theme Default"),
                        };
                        let info = if loc.is_english() {
                            format!(
                                "Pawkit v{}\nOS: {}\nDesktop Theme: {}\nBackground Opacity: {} · Blur: {} · Luma Adapt: {}\nSettings Theme: {}\nCompatibility Renderer: {}\nPet Mode: {} ({}%)\nCapsule Position: {} ({} tools enabled)\nAI Sessions: {} · Weather: {}",
                                env!("CARGO_PKG_VERSION"),
                                caption,
                                skin_desc,
                                opacity_desc,
                                blur_desc,
                                if settings.backdrop_luma_adapt { "On" } else { "Off" },
                                settings.settings_theme.label(),
                                if compat_running { "Active" } else { "Inactive" },
                                settings.pet_display_mode().label(),
                                settings.stage_scale_percent(),
                                settings.paw_anchor_mode.label(),
                                settings.effective_paw_enabled_tabs().len(),
                                if settings.ai_sessions.enabled { "On" } else { "Off" },
                                if settings.weather_enabled { "On" } else { "Off" },
                            )
                        } else {
                            format!(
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
                            )
                        };
                        ui.ctx().copy_text(info);
                        self.save_feedback = Some((
                            true,
                            l_loc(loc, "已复制诊断摘要", "Copied diagnostic summary").into(),
                            std::time::Instant::now(),
                        ));
                    }
                    if themed_chip_button(ui, l_loc(loc, "导出诊断包", "Export ZIP"), false, pal)
                        .clicked()
                    {
                        flags
                            .extra_commands
                            .push(StageCommand::ExportDiagnosticsZip);
                    }
                },
            );
            setting_control_row(
                ui,
                l_loc(loc, "配置备份与迁移", "Config Backup & Migration"),
                l_loc(
                    loc,
                    "一键导出或导入本机配置用于换机迁移（含外观、胶囊、桌宠、自选股、日程与插件偏好，不含密码与密钥）",
                    "Export or import settings for migration (appearance, capsule, pet, stocks, calendar & plugins; excludes passwords/keys)",
                ),
                pal,
                |ui| {
                    if themed_chip_button(ui, l_loc(loc, "导出配置", "Export"), false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::ExportConfigBackup);
                    }
                    if themed_chip_button(ui, l_loc(loc, "导入配置", "Import"), false, pal).clicked()
                    {
                        flags.extra_commands.push(StageCommand::ImportConfigBackup);
                    }
                },
            );
            setting_control_row(
                ui,
                l_loc(loc, "本机数据", "Local Data"),
                l_loc(
                    loc,
                    "设置、记录和角色都保存在这台电脑上",
                    "Settings, logs, and pet packs are stored locally on this PC",
                ),
                pal,
                |ui| {
                    let dir = config_dir();
                    let logs = dir.join("diagnostics");
                    if themed_chip_button(ui, l_loc(loc, "打开日志", "Open Logs"), false, pal)
                        .clicked()
                    {
                        let _ = std::fs::create_dir_all(&logs);
                        open_file_or_reveal(&logs, false);
                    }
                    if themed_chip_button(ui, l_loc(loc, "打开文件夹", "Open Folder"), false, pal)
                        .clicked()
                    {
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "显示异常与数据", "Display & Local Data"), None, |ui| {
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "动画效果", "Motion"), None, |ui| {
            if setting_switch_row(
                ui,
                "paw_reduce_motion_sw",
                l_loc(loc, "减少动画", "Reduce motion"),
                l_loc(
                    loc,
                    "减少百宝袋开合与设置页切换的动画",
                    "Minimizes animations for Paw Bag and Settings transitions",
                ),
                &mut settings.paw_reduce_motion,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
    }

    pub(super) fn body_mcp_control(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let snap = notice_server::ui_snapshot(ui.ctx());
        let (pill_txt, pill_fg, pill_bg) = if !settings.mcp_enabled {
            (l_loc(loc, "已关闭", "Off").to_owned(), pal.muted, pal.subtle_bg)
        } else if snap.error.is_some() {
            (l_loc(loc, "监听失败", "Bind Failed").to_owned(), pal.coral, pal.coral_soft)
        } else if snap.running && snap.mcp_enabled {
            (l_loc(loc, "已就绪", "Ready").to_owned(), pal.sage, pal.sage_soft)
        } else {
            (l_loc(loc, "启动中", "Starting").to_owned(), pal.muted, pal.subtle_bg)
        };

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::new(8.0, 4.0);
                status_pill(ui, &pill_txt, pill_fg, pill_bg);
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "允许 Codex 等 AI 客户端通过本机 MCP 按权限操作小兜（与被动提醒独立）",
                        "Lets Codex and MCP clients control Pawkit by permission (independent of passive alerts)",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                );
                if themed_chip_button(ui, l_loc(loc, "测试连接", "Test"), false, pal).clicked() {
                    flags.extra_commands.push(StageCommand::TestMcpConnection);
                }
            });

            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "监听端口", "Listen Port"),
                l_loc(
                    loc,
                    "与下方「CLI 与本机接口」共用 127.0.0.1 本机回环端口；修改后立即生效",
                    "Shared loopback port with CLI & Local API below; port changes apply live",
                ),
                pal,
                |ui| {
                    let mut port = i32::from(settings.notice_api_port);
                    if crate::ui::theme::number_stepper(
                        ui,
                        "mcp_shared_port_step",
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
            if setting_switch_row(
                ui,
                "ai_mcp_allow_calendar_sw",
                l_loc(
                    loc,
                    "允许新增本机定时日程（calendar_create）",
                    "Allow creating local events (calendar_create)",
                ),
                l_loc(
                    loc,
                    "按本机系统时区解析并回显星期几；提醒支持 0 关闭或 1–120 分钟",
                    "Resolves local system timezone with weekday receipt; reminder 0 (off) or 1–120 mins",
                ),
                &mut settings.mcp_allow_calendar_create,
                pal,
            ) {
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_mcp_allow_todo_sw",
                l_loc(loc, "允许新增单条待办（todo_add）", "Allow adding single todos (todo_add)"),
                l_loc(
                    loc,
                    "支持可选目标日期与定时提醒，标注来源并支持按记录 ID 精确撤销",
                    "Supports optional due_date & remind_time with source tag and per-item undo",
                ),
                &mut settings.mcp_allow_todo_add,
                pal,
            ) {
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_mcp_allow_todo_manage_sw",
                l_loc(
                    loc,
                    "允许批量增删、查询与完成待办（todo_list / batch）",
                    "Allow batch, list, complete & undo todos",
                ),
                l_loc(
                    loc,
                    "放行 todo_list / todo_add_batch（上限 20 条）/ todo_complete / todo_undo_batch（保护已手改条目）",
                    "Enables todo_list, atomic todo_add_batch (max 20), todo_complete & safe todo_undo_batch",
                ),
                &mut settings.mcp_allow_todo_manage,
                pal,
            ) {
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "ai_mcp_allow_notify_sw",
                l_loc(loc, "允许发送桌面结果卡（notify）", "Allow desktop result cards (notify)"),
                l_loc(
                    loc,
                    "强制纯文本渲染并标注来源徽标，锁屏与全屏自动隐藏正文",
                    "Plain-text only with unforgeable source badge; hidden on lock/fullscreen",
                ),
                &mut settings.mcp_allow_notify,
                pal,
            ) {
                flags.settings_changed = true;
            }

            let addr = if snap.bind_addr.is_empty() {
                format!("127.0.0.1:{}", settings.notice_api_port)
            } else {
                snap.bind_addr.clone()
            };
            let masked_mcp = mask_token(&snap.mcp_token);
            let ctl_path = crate::shell::notice_mcp::stable_pawkit_ctl_path();
            let mcp_detail = if loc.is_english() {
                format!("Endpoint http://{addr}/mcp · Token {masked_mcp}")
            } else {
                format!("地址 http://{addr}/mcp · 令牌 {masked_mcp}")
            };

            egui::Frame::NONE
                .fill(pal.subtle_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.border))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&mcp_detail)
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.text),
                        )
                        .wrap(),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                        if themed_chip_button(ui, l_loc(loc, "重置令牌", "Reset Token"), false, pal)
                            .clicked()
                        {
                            flags.extra_commands.push(StageCommand::RegenerateMcpToken);
                        }
                        if themed_chip_button(ui, l_loc(loc, "复制令牌", "Copy Token"), false, pal)
                            .clicked()
                            && !snap.mcp_token.is_empty()
                        {
                            ui.ctx().copy_text(snap.mcp_token.clone());
                            flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                loc,
                                "已复制 MCP 专用令牌（可写入 PAWKIT_MCP_TOKEN）",
                                "Copied MCP token (set as PAWKIT_MCP_TOKEN)",
                            )));
                        }
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "复制 Codex HTTP 配置", "Copy Codex HTTP"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            let cfg = crate::shell::notice_mcp::build_codex_http_mcp_config(&addr);
                            ui.ctx().copy_text(cfg);
                            flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                loc,
                                "已复制 Codex Streamable HTTP MCP 配置",
                                "Copied Codex Streamable HTTP MCP config",
                            )));
                        }
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "复制 Codex stdio 配置", "Copy Codex stdio"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            let cfg =
                                crate::shell::notice_mcp::build_codex_stdio_mcp_config(&ctl_path);
                            ui.ctx().copy_text(cfg);
                            flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                loc,
                                "已复制 Codex stdio MCP 配置（固定路径不随便携版迁移失效）",
                                "Copied Codex stdio MCP config (stable path)",
                            )));
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(l_loc(
                                loc,
                                "安全边界说明：同一 Windows 登录账户下的其他本机程序原则上也可访问同账户令牌或本机端口；已对 HTTP 强制校验本机 Host、拒绝网页 Origin，并限制单令牌每分钟最多 10 次写入。",
                                "Security note: other processes running under the same Windows user can in principle access local tokens/ports. HTTP strictly enforces loopback Host, rejects browser Origin, and caps writes to 10/min per token.",
                            ))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                        )
                        .wrap(),
                    );
                });
        });
    }

    pub(super) fn body_notice_api(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let snap = notice_server::ui_snapshot(ui.ctx());
        let addr = if snap.bind_addr.is_empty() {
            format!("127.0.0.1:{}", settings.notice_api_port)
        } else {
            snap.bind_addr.clone()
        };
        let masked = mask_token(&snap.token);
        let masked_script = mask_token(&snap.script_notify_token);
        let detail = match &snap.error {
            Some(err) => format!("{addr} · {err}"),
            None => {
                if loc.is_english() {
                    format!("Listening on {addr} · Token {masked} (notify / status / pet)")
                } else {
                    format!("监听地址 {addr} · 令牌 {masked}（支持通知 / 状态胶囊 / 桌宠信号）")
                }
            }
        };
        let script_detail = if loc.is_english() {
            format!("Token {masked_script} · Scoped strictly to notify & read-only status")
        } else {
            format!("令牌 {masked_script} · 仅限 notify 提醒与只读 status，适合构建/自动化脚本")
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            setting_control_row(
                ui,
                l_loc(loc, "监听端口", "Listen Port"),
                l_loc(
                    loc,
                    "仅监听 127.0.0.1 本机回环（CLI、TCP 接口与上方 MCP 共用）；修改后立即热切换生效",
                    "Bound to 127.0.0.1 loopback only (shared with CLI, TCP API & MCP above); applies live",
                ),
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
            {
                let ctl_path = crate::shell::notice_mcp::stable_pawkit_ctl_path();
                let ctl_detail = if loc.is_english() {
                    format!(
                        "Zero-token local CLI ({}) · notify / calendar / todo / status",
                        ctl_path.display()
                    )
                } else {
                    format!(
                        "零 AI Token 命令行（{}）· 支持发提醒、写日程/待办与查状态",
                        ctl_path.display()
                    )
                };
                setting_control_row(
                    ui,
                    l_loc(loc, "pawkit-ctl 命令行工具", "pawkit-ctl CLI"),
                    &ctl_detail,
                    pal,
                    |ui| {
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "复制路径", "Copy Path"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(ctl_path.display().to_string());
                            flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                loc,
                                "已复制 pawkit-ctl.exe 固定路径",
                                "Copied stable pawkit-ctl.exe path",
                            )));
                        }
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "复制 CLI 示例", "Copy CLI Snippet"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            let ps = notice_server::build_powershell_ctl_snippet(
                                &ctl_path,
                                None,
                                loc.is_english(),
                            );
                            ui.ctx().copy_text(ps);
                            flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                loc,
                                "已复制 pawkit-ctl.exe PowerShell CLI 示例（固定路径，PS 5.1/7 零乱码）",
                                "Copied pawkit-ctl.exe PowerShell CLI snippet",
                            )));
                        }
                    },
                );
            }
            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "脚本通知令牌（仅 notify）", "Script Notify Token (notify-only)"),
                &script_detail,
                pal,
                |ui| {
                    if themed_chip_button(ui, l_loc(loc, "重置", "Reset"), false, pal).clicked() {
                        flags
                            .extra_commands
                            .push(StageCommand::RegenerateScriptNotifyToken);
                    }
                    if themed_chip_button(ui, l_loc(loc, "复制令牌", "Copy Token"), false, pal)
                        .clicked()
                        && !snap.script_notify_token.is_empty()
                    {
                        ui.ctx().copy_text(snap.script_notify_token.clone());
                        flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "已复制脚本通知专用令牌",
                            "Copied notify-only script token",
                        )));
                    }
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "复制 PowerShell 片段", "Copy PowerShell"),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        let ps = notice_server::build_powershell_notify_snippet(
                            &addr,
                            &snap.script_notify_token,
                            loc.is_english(),
                        );
                        ui.ctx().copy_text(ps);
                        flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "已复制 PowerShell 零 Token 通知脚本片段",
                            "Copied PowerShell notify snippet",
                        )));
                    }
                },
            );
            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "主接口凭据", "Full Local API Token"),
                &detail,
                pal,
                |ui| {
                    if themed_chip_button(ui, l_loc(loc, "重置令牌", "Regenerate"), false, pal)
                        .clicked()
                    {
                        flags
                            .extra_commands
                            .push(StageCommand::RegenerateNoticeApiToken);
                    }
                    if themed_chip_button(ui, l_loc(loc, "复制令牌", "Copy Token"), false, pal)
                        .clicked()
                        && !snap.token.is_empty()
                    {
                        ui.ctx().copy_text(snap.token.clone());
                        flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "已复制 Notice API 主令牌",
                            "Copied Notice API token",
                        )));
                    }
                },
            );
            card_divider(ui, pal);
            self.render_named_scoped_tokens_section(ui, pal, &snap, flags);
            ui.add_space(2.0);
            egui::CollapsingHeader::new(
                egui::RichText::new(l_loc(loc, "接口协议与 PowerShell 示例", "Protocol & PowerShell Guide"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            )
            .id_salt("notice_api_protocol_help")
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "开启上方开关后，向本机 TCP 地址发送一行 UTF-8 JSON（末尾换行）即可零 Token 触发提醒。构建脚本请使用「脚本通知令牌」，内部 AI Hook 通道已独立隔离：",
                            "When enabled above, send one newline-terminated UTF-8 JSON line to the local TCP address for zero-token alerts. Use the notify-only script token for build scripts; internal AI hooks are strictly isolated:",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            r#"{"version":1,"token":"<script_token>","method":"notify","title":"构建完成","body":"全部通过"}"#,
                            r#"{"version":1,"token":"<script_token>","method":"notify","title":"Build Done","body":"All passed"}"#,
                        ))
                        .font(sfont(TypeRole::Code))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            });
        });
    }

    fn render_named_scoped_tokens_section(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        snap: &notice_server::NoticeServerSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        #[derive(Clone)]
        struct NamedTokenDraft {
            name: String,
            allow_notify: bool,
            allow_calendar_create: bool,
            allow_todo_add: bool,
            allow_todo_manage: bool,
        }
        impl Default for NamedTokenDraft {
            fn default() -> Self {
                Self {
                    name: String::new(),
                    allow_notify: true,
                    allow_calendar_create: false,
                    allow_todo_add: false,
                    allow_todo_manage: false,
                }
            }
        }

        let loc = active_locale(ui.ctx());
        let draft_id = egui::Id::new("pawkit_named_token_draft_v1");
        let mut draft = ui
            .ctx()
            .data_mut(|d| d.get_temp::<NamedTokenDraft>(draft_id).unwrap_or_default());

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
            ui.label(
                egui::RichText::new(l_loc(loc, "命名分权令牌（按客户端隔离）", "Named Scoped Tokens"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            let cnt = snap.scoped_tokens.len();
            let pill_txt = if loc.is_english() {
                format!("{cnt} active")
            } else {
                format!("{cnt} 个")
            };
            status_pill(
                ui,
                &pill_txt,
                if cnt > 0 { pal.sage } else { pal.muted },
                if cnt > 0 { pal.sage_soft } else { pal.subtle_bg },
            );
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(l_loc(
                    loc,
                    "可为 build-script / codex 等调用方分配独立命名令牌并按能力勾选，支持随时暂停、轮换或撤销，搭配 `pawkit-ctl --token-name <名>` 使用。",
                    "Create per-client named tokens (e.g. build-script, codex) with granular permissions. Pause, rotate, or revoke any token independently with `pawkit-ctl --token-name <name>`.",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            )
            .wrap(),
        );

        egui::Frame::NONE
            .fill(pal.subtle_bg)
            .stroke(egui::Stroke::new(1.0_f32, pal.border))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.name)
                            .desired_width(136.0)
                            .hint_text(l_loc(loc, "如 build-script", "e.g. build-script")),
                    );
                    if themed_chip_button(ui, "notify", draft.allow_notify, pal).clicked() {
                        draft.allow_notify = !draft.allow_notify;
                    }
                    if themed_chip_button(ui, "calendar", draft.allow_calendar_create, pal).clicked()
                    {
                        draft.allow_calendar_create = !draft.allow_calendar_create;
                    }
                    if themed_chip_button(ui, "todo", draft.allow_todo_add, pal).clicked() {
                        draft.allow_todo_add = !draft.allow_todo_add;
                    }
                    if themed_chip_button(ui, "todo_manage", draft.allow_todo_manage, pal).clicked()
                    {
                        draft.allow_todo_manage = !draft.allow_todo_manage;
                    }
                    let valid_name = notice_server::sanitize_scoped_token_name(&draft.name);
                    ui.add_enabled_ui(valid_name.is_some(), |ui| {
                        if settings_primary_button(ui, l_loc(loc, "+ 创建", "+ Create"), None, pal)
                            .clicked()
                        {
                            if let Some(name) = valid_name {
                                flags.extra_commands.push(StageCommand::CreateNamedApiToken {
                                    name,
                                    allow_notify: draft.allow_notify,
                                    allow_calendar_create: draft.allow_calendar_create,
                                    allow_todo_add: draft.allow_todo_add,
                                    allow_todo_manage: draft.allow_todo_manage,
                                });
                                draft.name.clear();
                            }
                        }
                    });
                });

                let ctl_path = crate::shell::notice_mcp::stable_pawkit_ctl_path();
                for rec in &snap.scoped_tokens {
                    ui.add_space(2.0);
                    egui::Frame::NONE
                        .fill(pal.card_bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.border))
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                                ui.label(
                                    egui::RichText::new(&rec.name)
                                        .font(sfont_w(TypeRole::Footnote, Weight::Bold))
                                        .color(pal.text),
                                );
                                ui.label(
                                    egui::RichText::new(mask_token(&rec.token))
                                        .font(sfont(TypeRole::Code))
                                        .color(pal.muted),
                                );
                                if rec.paused {
                                    status_pill(
                                        ui,
                                        l_loc(loc, "已暂停", "Paused"),
                                        pal.caramel,
                                        pal.caramel_soft,
                                    );
                                } else {
                                    status_pill(
                                        ui,
                                        l_loc(loc, "启用中", "Active"),
                                        pal.sage,
                                        pal.sage_soft,
                                    );
                                }
                                if notice_server::is_reserved_scoped_token_name(&rec.name) {
                                    status_pill(
                                        ui,
                                        l_loc(loc, "旧版同名兼容", "Legacy Name"),
                                        pal.caramel,
                                        pal.caramel_soft,
                                    );
                                }
                                if themed_chip_button(
                                    ui,
                                    if rec.paused {
                                        l_loc(loc, "恢复", "Resume")
                                    } else {
                                        l_loc(loc, "暂停", "Pause")
                                    },
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    flags.extra_commands.push(
                                        StageCommand::SetNamedApiTokenPaused {
                                            name: rec.name.clone(),
                                            paused: !rec.paused,
                                        },
                                    );
                                }
                                if themed_chip_button(ui, l_loc(loc, "复制", "Copy"), false, pal)
                                    .clicked()
                                {
                                    ui.ctx().copy_text(rec.token.clone());
                                    flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                        loc,
                                        "已复制命名令牌密钥",
                                        "Copied named token secret",
                                    )));
                                }
                                if themed_chip_button(
                                    ui,
                                    l_loc(loc, "CLI 示例", "CLI"),
                                    false,
                                    pal,
                                )
                                .clicked()
                                {
                                    let ps = notice_server::build_powershell_ctl_snippet(
                                        &ctl_path,
                                        Some(&rec.name),
                                        loc.is_english(),
                                    );
                                    ui.ctx().copy_text(ps);
                                    flags.extra_commands.push(StageCommand::NotifyCopied(l_loc(
                                        loc,
                                        "已复制带 --token-name 的 pawkit-ctl 示例",
                                        "Copied pawkit-ctl --token-name snippet",
                                    )));
                                }
                                if themed_chip_button(ui, l_loc(loc, "重置", "Rotate"), false, pal)
                                    .clicked()
                                {
                                    flags.extra_commands.push(
                                        StageCommand::RegenerateNamedApiToken(rec.name.clone()),
                                    );
                                }
                                if themed_chip_button(ui, l_loc(loc, "撤销", "Revoke"), false, pal)
                                    .clicked()
                                {
                                    flags.extra_commands.push(StageCommand::RevokeNamedApiToken(
                                        rec.name.clone(),
                                    ));
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = egui::Vec2::new(5.0, 3.0);
                                let mut n = rec.allow_notify;
                                let mut c = rec.allow_calendar_create;
                                let mut t = rec.allow_todo_add;
                                let mut m = rec.allow_todo_manage;
                                let mut changed = false;
                                if themed_chip_button(ui, "notify", n, pal).clicked() {
                                    n = !n;
                                    changed = true;
                                }
                                if themed_chip_button(ui, "calendar", c, pal).clicked() {
                                    c = !c;
                                    changed = true;
                                }
                                if themed_chip_button(ui, "todo", t, pal).clicked() {
                                    t = !t;
                                    changed = true;
                                }
                                if themed_chip_button(ui, "todo_manage", m, pal).clicked() {
                                    m = !m;
                                    changed = true;
                                }
                                if changed {
                                    flags.extra_commands.push(
                                        StageCommand::UpdateNamedApiTokenCaps {
                                            name: rec.name.clone(),
                                            allow_notify: n,
                                            allow_calendar_create: c,
                                            allow_todo_add: t,
                                            allow_todo_manage: m,
                                        },
                                    );
                                }
                            });
                        });
                }

                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "安全边界说明：令牌受当前 Windows 用户 NTFS 权限保护，但同一 Windows 登录账户下的其他本机进程原则上仍可访问本机配置与回环端口；审计日志仅记动作与错误码，不记正文与密钥。",
                            "Security boundary: tokens use owner-only NTFS ACLs, but other processes under the same Windows user can still access local files/loopback. Audit logs record only action & error codes, never titles, bodies, or secrets.",
                        ))
                        .font(sfont(TypeRole::Caption))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            });

        ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft));
    }

    #[allow(dead_code)]
    pub(super) fn card_notice_api(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        let snap = notice_server::ui_snapshot(ui.ctx());
        let pill = if snap.error.is_some() {
            Some((l_loc(loc, "监听失败", "Bind Failed"), pal.coral, pal.coral_soft))
        } else if settings.notice_api_enabled && snap.running {
            Some((l_loc(loc, "运行中", "Running"), pal.sage, pal.sage_soft))
        } else {
            Some((l_loc(loc, "已关闭", "Off"), pal.muted, pal.control_bg))
        };
        settings_card(ui, pal, l_loc(loc, "CLI 与本机接口", "CLI & Local API"), pill, |ui| {
            if setting_switch_row(
                ui,
                "notice_api_enabled_sw",
                l_loc(loc, "允许本机程序发送通知", "Allow local apps to send alerts"),
                l_loc(
                    loc,
                    "允许本机其他程序发送提醒或更新百宝袋信息",
                    "Let local scripts or apps trigger alerts and update Paw Bag",
                ),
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
