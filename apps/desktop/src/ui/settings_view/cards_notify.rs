//! Notifications, reminders, weather, messenger alerts, Bluetooth, and mail OTP settings cards.

use super::{
    card_divider, responsive_two_cols, setting_control_row, setting_switch_row,
    settings_card, SettingsBookUi, SettingsSyncFlags,
};
use crate::assist::mail_otp::{
    delete_mail_secret, has_mail_secret, load_mail_secret, normalize_mail_email,
    normalize_mail_secret, save_mail_secret, verify_mail_login, MailConnectionPhase,
    MailOtpConfig, MailProvider, MailStatusSnapshot,
};
use crate::assist::{BtDevice, MessengerClient};
use crate::care::WeatherPairSnapshot;
use crate::config::{ReminderRoute, Settings};
use crate::ui::settings_studio::collapsible_drawer_header;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    hhmm_stepper, number_stepper, settings_dropdown, settings_primary_button, sfont, sfont_w,
    status_pill, themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Stroke, Vec2};

pub(super) struct MailConnectionDraft {
    config: MailOtpConfig,
    response: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    error: Option<String>,
    just_opened: bool,
    saved_cred_cache: Option<(String, bool)>,
}

impl MailConnectionDraft {
    fn has_saved_secret(&mut self) -> bool {
        let key = self.config.credential_key();
        if let Some((cached_key, cached_val)) = &self.saved_cred_cache {
            if cached_key == &key {
                return *cached_val;
            }
        }
        let val = has_mail_secret(&self.config);
        self.saved_cred_cache = Some((key, val));
        val
    }
}

impl SettingsBookUi {
    pub(super) fn body_reminder_routing(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let override_opts: Vec<(Option<ReminderRoute>, &str)> = std::iter::once((None, "跟随默认"))
            .chain(ReminderRoute::ALL.iter().map(|&c| (Some(c), c.label())))
            .collect();

        ui.add(
            egui::Label::new(
                egui::RichText::new("为不同提醒单独选择显示位置（未读提醒也能在百宝袋里查看）")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            )
            .wrap(),
        );
        ui.add_space(2.0);
        let routing = &mut settings.reminder_routing;
        for (id, label, route) in [
            ("messages", "聊天消息", &mut routing.messages),
            ("health", "喝水与久坐", &mut routing.health),
            ("calendar", "会议与日程", &mut routing.calendar),
        ] {
            setting_control_row(ui, label, "", pal, |ui| {
                flags.settings_changed |= settings_dropdown(
                    ui,
                    ("reminder_route", id),
                    route,
                    &override_opts,
                    168.0,
                    pal,
                );
            });
        }
    }

    pub(super) fn body_offwork_reminders(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.add_enabled_ui(settings.offwork_remind_enabled, |ui| {
            setting_control_row(
                ui,
                "下班时间",
                "提前 10 分钟和下班时各提醒一次",
                pal,
                |ui| {
                    if hhmm_stepper(ui, "offwork_hhmm", &mut settings.offwork_time, 10, pal) {
                        flags.settings_changed = true;
                    }
                },
            );
        });
    }

    fn render_dual_weather_city_inputs(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        weather: &WeatherPairSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        responsive_two_cols(ui, 480.0, |ui, is_left| {
            if is_left {
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(10.0)
                    .stroke(Stroke::new(0.85_f32, pal.divider))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new("工作城市")
                                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                .color(pal.text),
                        );
                        ui.label(
                            egui::RichText::new(
                                weather
                                    .office
                                    .as_ref()
                                    .map(|w| w.summary())
                                    .unwrap_or_else(|| {
                                        if weather.last_error.is_some() {
                                            "工作城市天气不可用"
                                        } else if settings.office_city.trim().is_empty() {
                                            "使用自动定位"
                                        } else {
                                            "正在查找城市天气"
                                        }
                                        .into()
                                    }),
                            )
                            .font(sfont_w(TypeRole::Callout, Weight::Medium))
                            .color(pal.sapphire),
                        );
                        ui.add_space(4.0);
                        let now_t = ui.input(|i| i.time);
                        let edit_id = ui.make_persistent_id("office_city_input");
                        let ime_active =
                            ui.ctx().viewport(|v| v.ime_composing || v.ime_owns_keys);
                        let city_confirmed = settings
                            .office_position
                            .as_ref()
                            .is_some_and(|pos| pos.valid() && pos.label == settings.office_city.trim());
                        let keyboard_pick = if city_confirmed {
                            None
                        } else {
                            city_candidate_key_selection(
                                ui,
                                edit_id,
                                &settings.office_city,
                                self.office_city_search.results_for(&settings.office_city),
                                ime_active,
                            )
                        };
                        let resp = ui.add_sized(
                            [ui.available_width(), 26.0],
                            egui::TextEdit::singleline(&mut settings.office_city)
                                .id(edit_id)
                                .hint_text("填城市名搜索，留空自动定位"),
                        );
                        if resp.changed() {
                            if settings
                                .office_position
                                .as_ref()
                                .is_some_and(|p| p.label != settings.office_city.trim())
                            {
                                settings.office_position = None;
                            }
                            flags.settings_changed = true;
                            self.weather_dirty_since = Some(std::time::Instant::now());
                        }
                        if !ime_active && (!city_confirmed || resp.changed()) {
                            self.office_city_search
                                .update(&settings.office_city, now_t);
                        }
                        if self.office_city_search.pending() {
                            ui.ctx().request_repaint_after(
                                std::time::Duration::from_millis(100),
                            );
                        }
                        let picked = keyboard_pick.or_else(|| {
                            if ime_active {
                                return None;
                            }
                            render_city_search_candidates(
                                ui,
                                edit_id,
                                &settings.office_city,
                                settings.office_position.as_ref(),
                                &mut self.office_city_search,
                                pal,
                            )
                        });
                        if let Some(pos) = picked {
                            settings.office_city = pos.label.clone();
                            settings.office_position = Some(pos);
                            self.office_city_search.clear();
                            self.weather_dirty_since = None;
                            flags.settings_changed = true;
                            flags.weather_changed = true;
                        } else if !ime_active
                            && resp.lost_focus()
                            && self.weather_dirty_since.take().is_some()
                        {
                            flags.weather_changed = true;
                        }
                    });
            } else {
                egui::Frame::NONE
                    .fill(pal.subtle_bg)
                    .corner_radius(10.0)
                    .stroke(Stroke::new(0.85_f32, pal.divider))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new("家所在的城市")
                                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                .color(pal.text),
                        );
                        ui.label(
                            egui::RichText::new(
                                weather
                                    .home
                                    .as_ref()
                                    .map(|w| w.summary())
                                    .unwrap_or_else(|| "留空使用工作城市".into()),
                            )
                            .font(sfont_w(TypeRole::Callout, Weight::Medium))
                            .color(pal.caramel),
                        );
                        ui.add_space(4.0);
                        let now_t = ui.input(|i| i.time);
                        let edit_id = ui.make_persistent_id("home_city_input");
                        let ime_active =
                            ui.ctx().viewport(|v| v.ime_composing || v.ime_owns_keys);
                        let city_confirmed = settings
                            .home_position
                            .as_ref()
                            .is_some_and(|pos| pos.valid() && pos.label == settings.home_city.trim());
                        let keyboard_pick = if city_confirmed {
                            None
                        } else {
                            city_candidate_key_selection(
                                ui,
                                edit_id,
                                &settings.home_city,
                                self.home_city_search.results_for(&settings.home_city),
                                ime_active,
                            )
                        };
                        let resp = ui.add_sized(
                            [ui.available_width(), 26.0],
                            egui::TextEdit::singleline(&mut settings.home_city)
                                .id(edit_id)
                                .hint_text("同城留空即可"),
                        );
                        if resp.changed() {
                            if settings
                                .home_position
                                .as_ref()
                                .is_some_and(|p| p.label != settings.home_city.trim())
                            {
                                settings.home_position = None;
                            }
                            flags.settings_changed = true;
                            self.weather_dirty_since = Some(std::time::Instant::now());
                        }
                        if !ime_active && (!city_confirmed || resp.changed()) {
                            self.home_city_search
                                .update(&settings.home_city, now_t);
                        }
                        if self.home_city_search.pending() {
                            ui.ctx().request_repaint_after(
                                std::time::Duration::from_millis(100),
                            );
                        }
                        let picked = keyboard_pick.or_else(|| {
                            if ime_active {
                                return None;
                            }
                            render_city_search_candidates(
                                ui,
                                edit_id,
                                &settings.home_city,
                                settings.home_position.as_ref(),
                                &mut self.home_city_search,
                                pal,
                            )
                        });
                        if let Some(pos) = picked {
                            settings.home_city = pos.label.clone();
                            settings.home_position = Some(pos);
                            self.home_city_search.clear();
                            self.weather_dirty_since = None;
                            flags.settings_changed = true;
                            flags.weather_changed = true;
                        } else if !ime_active
                            && resp.lost_focus()
                            && self.weather_dirty_since.take().is_some()
                        {
                            flags.weather_changed = true;
                        }
                    });
            }
        });
    }

    pub(super) fn body_dual_weather(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        weather: &WeatherPairSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        let status = weather.status_display();
        if let Some(last_update) = weather.updated_at.as_deref() {
            let label = match weather.availability {
                crate::care::WeatherAvailability::Cached => "网络暂不可用，显示上次天气",
                crate::care::WeatherAvailability::Fetching => "正在刷新，暂时保留上次天气",
                _ => "上次更新时间",
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{status} · {label} · {last_update}"))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );
        } else if settings.weather_enabled && weather.last_error.is_some() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("暂时没有天气数据。请检查网络，或重新选择地区。")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                )
                .wrap(),
            );
        }

        ui.add_enabled_ui(settings.weather_enabled, |ui| {
            if setting_switch_row(
                ui,
                "weather_alerts_sw",
                "恶劣天气提醒",
                "天气太热、太冷或有雷雨大风时提醒",
                &mut settings.weather_alerts_enabled,
                pal,
            ) {
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            self.render_dual_weather_city_inputs(ui, pal, settings, weather, flags);
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(settings.weather_enabled, |ui| {
                let automatic = settings.office_city.trim().is_empty();
                let refresh = if automatic { "重新定位" } else { "刷新天气" };
                if themed_chip_button(ui, refresh, false, pal).clicked() {
                    self.weather_dirty_since = None;
                    flags.extra_commands.push(StageCommand::RefreshWeather);
                }
                if !automatic
                    && themed_chip_button(ui, "使用自动定位", false, pal).clicked()
                {
                    settings.office_city.clear();
                    settings.office_position = None;
                    self.office_city_search.clear();
                    self.weather_dirty_since = None;
                    flags.settings_changed = true;
                    flags.weather_changed = true;
                    flags.extra_commands.push(StageCommand::RefreshWeather);
                }
            });
        });
    }

    pub(super) fn body_messenger_alerts(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        ui.add_enabled_ui(settings.wechat_flash_enabled, |ui| {
            // 1. 监听应用选择（可独立启用/关闭微信、企微、飞书、钉钉、QQ）
            setting_control_row(
                ui,
                "监听应用",
                "勾选需要监测新消息的聊天软件，改动立即生效",
                pal,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        for client in MessengerClient::ALL.into_iter().rev() {
                            let enabled = settings.messenger_client_enabled(client);
                            let lbl = if enabled {
                                format!("✓ {}", client.name())
                            } else {
                                client.name().to_owned()
                            };
                            if themed_chip_button(ui, &lbl, enabled, pal).clicked() {
                                settings.set_messenger_client_enabled(client, !enabled);
                                flags.settings_changed = true;
                            }
                        }
                    });
                },
            );
            if settings.enabled_messenger_clients().is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("当前未勾选任何聊天软件，至少保留一项才会触发消息提醒。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.coral),
                    )
                    .wrap(),
                );
            }

            card_divider(ui, pal);

            // 2. 消息提醒位置（直连 reminder_routing.messages）
            let route_opts: Vec<(Option<ReminderRoute>, &str)> = std::iter::once((None, "跟随默认"))
                .chain(ReminderRoute::ALL.iter().map(|&c| (Some(c), c.label())))
                .collect();
            setting_control_row(
                ui,
                "提醒位置",
                "桌宠收到新消息时弹出单行气泡提醒，未读角标保留在百宝袋",
                pal,
                |ui| {
                    flags.settings_changed |= settings_dropdown(
                        ui,
                        "messenger_route_override",
                        &mut settings.reminder_routing.messages,
                        &route_opts,
                        148.0,
                        pal,
                    );
                },
            );

            card_divider(ui, pal);

            // 3. 微信快捷唤起配置
            let wechat_on = settings.messenger_client_enabled(MessengerClient::WeChat);
            ui.add_enabled_ui(wechat_on, |ui| {
                if setting_switch_row(
                    ui,
                    "wechat_shortcut_sw",
                    "优先使用微信快捷键直接弹出",
                    "微信缩在托盘时先发送「显示/隐藏窗口」快捷键（跳过弹出系统托盘），未现身时自动回退托盘",
                    &mut settings.wechat_shortcut_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
                if settings.wechat_shortcut_enabled {
                    let valid = crate::assist::messenger::parse_wechat_hotkey(
                        &settings.wechat_shortcut,
                    )
                    .is_some();
                    setting_control_row(
                        ui,
                        "微信显示/隐藏快捷键",
                        "需与微信「设置 → 快捷键 → 显示/隐藏窗口」保持一致",
                        pal,
                        |ui| {
                            if valid {
                                status_pill(ui, "✓ 有效", pal.sage, pal.sage_soft);
                            } else {
                                status_pill(ui, "格式无效", pal.coral, pal.coral_soft);
                            }
                            if themed_chip_button(
                                ui,
                                "默认 Ctrl+Alt+W",
                                settings.wechat_shortcut.eq_ignore_ascii_case("Ctrl+Alt+W"),
                                pal,
                            )
                            .clicked()
                            {
                                settings.wechat_shortcut = "Ctrl+Alt+W".into();
                                flags.settings_changed = true;
                            }
                            if ui
                                .add_sized(
                                    [116.0, 25.0],
                                    egui::TextEdit::singleline(&mut settings.wechat_shortcut)
                                        .font(sfont(TypeRole::Code))
                                        .hint_text("Ctrl+Alt+W"),
                                )
                                .changed()
                            {
                                flags.settings_changed = true;
                            }
                        },
                    );
                }

                card_divider(ui, pal);

                if setting_switch_row(
                    ui,
                    "wechat_tray_open_sw",
                    "微信缩到任务栏角落时也能打开",
                    "快捷键未生效时作为兜底，通过系统托盘安全唤起微信",
                    &mut settings.wechat_tray_open,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
            });
        });
    }

    pub(super) fn body_bluetooth_battery(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        devices: &[BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        if !devices.iter().any(|device| device.connected) {
            ui.label(
                egui::RichText::new("当前没有已连接的无线设备")
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
        } else {
            for device in devices.iter().filter(|device| device.connected) {
                let status = device.battery.map_or_else(
                    || "设备未提供电量".to_owned(),
                    |battery| {
                        if device.charging == Some(true) {
                            format!("{battery}% · 充电中")
                        } else {
                            format!("{battery}%")
                        }
                    },
                );
                setting_control_row(ui, &device.name, device.kind.label(), pal, |ui| {
                    let ink = if device.battery.is_some_and(|battery| battery <= 20) {
                        pal.coral
                    } else {
                        pal.muted
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .font(sfont_w(TypeRole::Callout, Weight::Medium))
                            .color(ink),
                    );
                });
            }
        }

        card_divider(ui, pal);

        if setting_switch_row(
            ui,
            "bt_connections_sw",
            "连接或断开时提醒",
            "",
            &mut settings.bluetooth_connection_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        if setting_switch_row(
            ui,
            "bt_low_remind_sw",
            "设备电量不足时提醒",
            "蓝牙外设电量低于 20% 时提醒",
            &mut settings.bluetooth_battery_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
    }

    pub(super) fn body_system_alerts(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        if setting_switch_row(
            ui,
            "system_hud_sw",
            "音量、大小写与数字锁提醒",
            "调整音量、静音、切换大写 / NumLock 数字锁或蓝牙音量过低时提醒",
            &mut settings.system_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "ime_switch_remind_sw",
            "输入法中英切换提醒",
            "按下 Shift / Ctrl+Space / Win+Space 切换输入法时在百宝袋轻闪「中 / 英」",
            &mut settings.ime_switch_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "privacy_device_remind_sw",
            "麦克风与摄像头开启提醒",
            "应用调用麦克风或摄像头时即时提醒，并在百宝袋常驻橙/绿隐私指示灯",
            &mut settings.privacy_device_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "network_status_remind_sw",
            "网络连接与断开提醒",
            "Wi-Fi / 以太网切换、断网或无互联网时提醒",
            &mut settings.network_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "power_status_remind_sw",
            "本机电源与电量提醒",
            "插拔电源、低电量（≤20%）及充满时提醒",
            &mut settings.power_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "audio_output_remind_sw",
            "音频输出切换提醒",
            "切换扬声器、耳机等默认音频输出设备时提醒",
            &mut settings.audio_output_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "usb_device_remind_sw",
            "U 盘与移动存储提醒",
            "插入或安全移除 U 盘/移动硬盘时提醒，支持一键打开",
            &mut settings.usb_device_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "display_change_remind_sw",
            "外接显示器变化提醒",
            "接入或断开外接屏幕时提醒",
            &mut settings.display_change_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
    }

    #[allow(dead_code)]
    pub(super) fn card_reminder_routing(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let default_opts: Vec<(ReminderRoute, &str)> =
            ReminderRoute::ALL.iter().map(|&c| (c, c.label())).collect();
        let override_opts: Vec<(Option<ReminderRoute>, &str)> = std::iter::once((None, "跟随默认"))
            .chain(ReminderRoute::ALL.iter().map(|&c| (Some(c), c.label())))
            .collect();

        settings_card(ui, pal, "提醒显示位置", None, |ui| {
            setting_control_row(ui, "默认提醒位置", "未读提醒也能在百宝袋里查看", pal, |ui| {
                flags.settings_changed |= settings_dropdown(
                    ui,
                    "reminder_default_route",
                    &mut settings.reminder_routing.default,
                    &default_opts,
                    168.0,
                    pal,
                );
            });

            let custom_cnt = [
                settings.reminder_routing.messages,
                settings.reminder_routing.health,
                settings.reminder_routing.calendar,
            ]
            .into_iter()
            .flatten()
            .count();
            let summary = if custom_cnt == 0 {
                "全部跟随默认".to_string()
            } else {
                format!("已单独指定 {custom_cnt} 类")
            };
            collapsible_drawer_header(
                ui,
                "为不同提醒单独选择位置",
                &summary,
                &mut self.reminder_routing_open,
                pal,
            );
            if self.reminder_routing_open {
                ui.add_space(4.0);
                let routing = &mut settings.reminder_routing;
                for (id, label, route) in [
                    ("messages", "聊天消息", &mut routing.messages),
                    ("health", "喝水与久坐", &mut routing.health),
                    ("calendar", "会议与日程", &mut routing.calendar),
                ] {
                    setting_control_row(ui, label, "", pal, |ui| {
                        flags.settings_changed |= settings_dropdown(
                            ui,
                            ("reminder_route", id),
                            route,
                            &override_opts,
                            168.0,
                            pal,
                        );
                    });
                }
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_offwork_reminders(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(
            ui,
            pal,
            "下班提醒",
            None,
            |ui| {
                if setting_switch_row(
                    ui,
                    "offwork_sw",
                    "到下班时间提醒",
                    "提前 10 分钟和下班时各提醒一次",
                    &mut settings.offwork_remind_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
                ui.add_enabled_ui(settings.offwork_remind_enabled, |ui| {
                    setting_control_row(ui, "下班时间", "", pal, |ui| {
                        if hhmm_stepper(ui, "offwork_hhmm", &mut settings.offwork_time, 10, pal) {
                            flags.settings_changed = true;
                        }
                    });
                });
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_dual_weather(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        weather: &WeatherPairSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        let status = weather.status_display();
        let status_txt = status.as_str();
        settings_card(
            ui,
            pal,
            "天气",
            Some((status_txt, pal.sapphire, pal.sapphire_soft)),
            |ui| {
                if let Some(last_update) = weather.updated_at.as_deref() {
                    let label = match weather.availability {
                        crate::care::WeatherAvailability::Cached => "网络暂不可用，显示上次天气",
                        crate::care::WeatherAvailability::Fetching => "正在刷新，暂时保留上次天气",
                        _ => "上次更新时间",
                    };
                    ui.add(egui::Label::new(egui::RichText::new(format!("{label} · {last_update}")).color(pal.muted)).wrap());
                } else if settings.weather_enabled && weather.last_error.is_some() {
                    ui.label("暂时没有天气数据。请检查网络，或重新选择地区。");
                }
                if setting_switch_row(
                    ui,
                    "weather_enable_sw",
                    "获取本地天气",
                    "关闭后暂停天气更新，百宝袋里的其他工具照常使用",
                    &mut settings.weather_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                    flags.weather_changed = true;
                    self.weather_dirty_since = None;
                }

                ui.add_enabled_ui(settings.weather_enabled, |ui| {
                    if setting_switch_row(ui, "weather_alerts_sw", "恶劣天气提醒",
                        "天气太热、太冷或有雷雨大风时提醒", &mut settings.weather_alerts_enabled, pal) {
                        flags.settings_changed = true;
                    }
                    card_divider(ui, pal);
                    self.render_dual_weather_city_inputs(ui, pal, settings, weather, flags);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(settings.weather_enabled, |ui| {
                        let automatic = settings.office_city.trim().is_empty();
                        let refresh = if automatic { "重新定位" } else { "刷新天气" };
                        if themed_chip_button(ui, refresh, false, pal).clicked() {
                            self.weather_dirty_since = None;
                            flags.extra_commands.push(StageCommand::RefreshWeather);
                        }
                        if !automatic
                            && themed_chip_button(ui, "使用自动定位", false, pal).clicked()
                        {
                            settings.office_city.clear();
                            settings.office_position = None;
                            self.office_city_search.clear();
                            self.weather_dirty_since = None;
                            flags.settings_changed = true;
                            flags.weather_changed = true;
                            flags.extra_commands.push(StageCommand::RefreshWeather);
                        }
                    });
                });
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_messenger_alerts(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(
            ui,
            pal,
            "聊天消息",
            None,
            |ui| {
                if setting_switch_row(
                    ui,
                    "messenger_flash_sw",
                    "新消息提醒",
                    "支持微信、企业微信、飞书、钉钉和 QQ。提醒显示应用图标。",
                    &mut settings.wechat_flash_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }

                card_divider(ui, pal);
                self.body_messenger_alerts(ui, pal, settings, flags);
            },
        );
    }

    #[allow(dead_code)]
    pub(super) fn card_bluetooth_battery(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        bt_devices: &[BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "已连接设备", None, |ui| {
            if !bt_devices.iter().any(|device| device.connected) {
                ui.label(egui::RichText::new("当前没有已连接的无线设备").color(pal.muted));
            }
            for device in bt_devices.iter().filter(|device| device.connected) {
                let status = device.battery.map_or_else(
                    || "设备未提供电量".to_owned(),
                    |battery| if device.charging == Some(true) {
                        format!("{battery}% · 充电中")
                    } else {
                        format!("{battery}%")
                    },
                );
                setting_control_row(ui, &device.name, device.kind.label(), pal, |ui| {
                    let ink = if device.battery.is_some_and(|battery| battery <= 20) { pal.coral } else { pal.muted };
                    ui.label(egui::RichText::new(status).font(sfont_w(TypeRole::Callout, Weight::Medium)).color(ink));
                });
            }
        });
        ui.add_space(14.0);
        settings_card(ui, pal, "设备提醒", None, |ui| {
            if setting_switch_row(ui, "bt_connections_sw", "连接或断开时提醒", "",
                &mut settings.bluetooth_connection_remind, pal)
            {
                flags.settings_changed = true;
            }
            if setting_switch_row(ui, "bt_low_remind_sw", "设备电量不足时提醒",
                "蓝牙外设电量低于 20% 时提醒", &mut settings.bluetooth_battery_remind, pal)
            {
                flags.settings_changed = true;
            }
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_system_alerts(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        settings_card(ui, pal, "系统提醒", None, |ui| {
            self.body_system_alerts(ui, pal, settings, flags);
        });
    }

    fn cached_has_mail_secret(&mut self, cfg: &MailOtpConfig) -> bool {
        let key = cfg.credential_key();
        if let Some((cached_key, cached_val)) = &self.mail_saved_cred_cache {
            if cached_key == &key {
                return *cached_val;
            }
        }
        let val = has_mail_secret(cfg);
        self.mail_saved_cred_cache = Some((key, val));
        val
    }

    pub(super) fn cancel_mail_connection(&mut self) {
        self.mail_connection = None;
        self.mail_password_draft.clear();
        self.show_mail_password = false;
    }

    pub(super) fn body_mail_otp(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        mail: &MailStatusSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        let has_email = !normalize_mail_email(&settings.mail_otp.email).is_empty();
        let saved_cred = has_email && self.cached_has_mail_secret(&settings.mail_otp);
        let (mut badge, phase) =
            mail.resolved_header(settings.mail_otp.enabled, has_email, saved_cred);
        if saved_cred && !settings.mail_otp.enabled {
            badge = "已连接 · 提醒已关闭".into();
        }
        let (fg, bg) = match phase {
            MailConnectionPhase::Error => (pal.coral, pal.coral_soft),
            MailConnectionPhase::Connected => (pal.sage, pal.sage_soft),
            _ => (pal.muted, pal.subtle_bg),
        };

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let editing = self.mail_connection.is_some();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                if has_email {
                    let email = settings.mail_otp.email.split_once('@').map_or_else(
                        || "已配置邮箱".to_owned(),
                        |(name, domain)| {
                            format!("{}•••@{domain}", name.chars().next().unwrap_or('•'))
                        },
                    );
                    ui.label(
                        egui::RichText::new(email)
                            .font(sfont(TypeRole::Headline))
                            .color(pal.text),
                    );
                    status_pill(ui, settings.mail_otp.provider.label(), pal.muted, pal.subtle_bg);
                }
                status_pill(ui, &badge, fg, bg);
                if has_email {
                    let host = if settings.mail_otp.provider == MailProvider::Custom {
                        let (h, port) = settings.mail_otp.normalized_server_scope();
                        if h.is_empty() {
                            "未填写服务器".to_owned()
                        } else {
                            format!("{h}:{port}")
                        }
                    } else {
                        format!("{}:993", settings.mail_otp.provider.default_host())
                    };
                    let proxy_note = if !settings.mail_otp.provider.is_domestic() {
                        if settings.mail_otp.use_windows_proxy {
                            " · 系统代理"
                        } else {
                            " · 直连"
                        }
                    } else {
                        ""
                    };
                    ui.label(
                        egui::RichText::new(format!("IMAP (TLS)：{host}{proxy_note}"))
                            .font(sfont(TypeRole::Code))
                            .color(pal.muted),
                    );
                }
            });

            if !has_email {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("连接邮箱后，小兜通过只读 IMAP 监听收件箱并自动提取验证码。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
                // 未配置邮箱时自动展开内联表单，直接填写邮箱和授权码即可新增连接
                if self.mail_connection.is_none() {
                    self.mail_connection = Some(MailConnectionDraft {
                        config: settings.mail_otp.clone(),
                        response: None,
                        error: None,
                        just_opened: false,
                        saved_cred_cache: None,
                    });
                }
            }

            let detail = mail.resolved_detail().trim();
            if !detail.is_empty() && !matches!(phase, MailConnectionPhase::Disabled) {
                ui.add(egui::Label::new(egui::RichText::new(detail).color(fg)).wrap());
            }

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if has_email {
                    if settings_primary_button(
                        ui,
                        if editing { "收起配置" } else { "修改连接" },
                        None,
                        pal,
                    )
                    .clicked()
                    {
                        if editing {
                            self.cancel_mail_connection();
                        } else {
                            self.mail_connection = Some(MailConnectionDraft {
                                config: settings.mail_otp.clone(),
                                response: None,
                                error: None,
                                just_opened: true,
                                saved_cred_cache: None,
                            });
                        }
                    }
                    if themed_chip_button(ui, "更换 / 新增邮箱", false, pal).clicked() {
                        let mut fresh = MailOtpConfig::default();
                        fresh.enabled = settings.mail_otp.enabled;
                        fresh.poll_secs = settings.mail_otp.poll_secs;
                        self.mail_password_draft.clear();
                        self.mail_connection = Some(MailConnectionDraft {
                            config: fresh,
                            response: None,
                            error: None,
                            just_opened: true,
                            saved_cred_cache: None,
                        });
                    }
                }
                if saved_cred
                    && settings.mail_otp.enabled
                    && themed_chip_button(ui, "立即查信", false, pal).clicked()
                {
                    flags.extra_commands.push(StageCommand::PollMailNow);
                }
                if saved_cred
                    && self.confirm_danger_chip(
                        ui,
                        "mail-clear-secret",
                        "清除授权码",
                        "确认清除？",
                        pal,
                    )
                {
                    delete_mail_secret(&settings.mail_otp);
                    self.mail_saved_cred_cache = None;
                    if let Some(draft) = self.mail_connection.as_mut() {
                        draft.saved_cred_cache = None;
                    }
                    flags.mail_changed = true;
                }
            });

            if !editing && settings.mail_otp.enabled && !saved_cred {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("先完成邮箱连接与授权码验证，才能接收验证码提醒。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            }

            // 内联邮箱连接配置表单紧贴操作栏下方展开，无需滚屏即可直接填写与保存
            self.render_mail_connection(ui, pal, settings, flags);

            // 查信间隔配置（MailOtpConfig.poll_secs）
            card_divider(ui, pal);
            setting_control_row(
                ui,
                "查信间隔",
                "定期只读检查收件箱新邮件",
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "mail_poll_secs_step",
                        &mut settings.mail_otp.poll_secs,
                        15..=300,
                        15.0,
                        " 秒",
                        68.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                        flags.mail_changed = true;
                    }
                    for preset in [15u32, 30, 60].into_iter().rev() {
                        if themed_chip_button(
                            ui,
                            &format!("{preset} 秒"),
                            settings.mail_otp.poll_secs == preset,
                            pal,
                        )
                        .clicked()
                        {
                            settings.mail_otp.poll_secs = preset;
                            flags.settings_changed = true;
                            flags.mail_changed = true;
                        }
                    }
                },
            );
        });
    }

    #[allow(dead_code)]
    pub(super) fn card_mail_otp(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        mail_snap: &MailStatusSnapshot,
        flags: &mut SettingsSyncFlags,
    ) {
        let has_email = !normalize_mail_email(&settings.mail_otp.email).is_empty();
        let saved_cred = has_email && self.cached_has_mail_secret(&settings.mail_otp);
        let (mut badge, phase) = mail_snap.resolved_header(settings.mail_otp.enabled, has_email, saved_cred);
        if saved_cred && !settings.mail_otp.enabled {
            badge = "已连接 · 提醒已关闭".into();
        }
        let (fg, bg) = match phase {
            MailConnectionPhase::Error => (pal.coral, pal.coral_soft),
            MailConnectionPhase::Connected => (pal.sage, pal.sage_soft),
            _ => (pal.muted, pal.subtle_bg),
        };
        settings_card(ui, pal, "邮箱验证码", Some((&badge, fg, bg)), |ui| {
            if setting_switch_row(
                ui,
                "mail_otp_sw",
                "提醒新邮件里的验证码",
                "只读邮件，提醒会遮住部分验证码",
                &mut settings.mail_otp.enabled,
                pal,
            ) {
                flags.settings_changed = true;
                flags.mail_changed = true;
            }
            card_divider(ui, pal);
            self.body_mail_otp(ui, pal, settings, mail_snap, flags);
        });
    }

    fn render_mail_connection(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let Some(mut draft) = self.mail_connection.take() else { return; };
        if ui.input(|input| input.viewport().close_requested()) {
            self.cancel_mail_connection();
            return;
        }
        let ctx = ui.ctx().clone();
        let has_existing_email = !normalize_mail_email(&settings.mail_otp.email).is_empty();
        let mut submit_clicked = false;
        let mut cancel_clicked = false;

        ui.add_space(2.0);
        let form_frame = egui::Frame::NONE
            .fill(pal.subtle_bg)
            .corner_radius(10.0)
            .stroke(Stroke::new(0.85_f32, pal.divider))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.5;
                let busy = draft.response.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    let options: Vec<_> = MailProvider::ALL
                        .iter()
                        .map(|&provider| (provider, provider.label()))
                        .collect();
                    setting_control_row(ui, "邮箱类型", "", pal, |ui| {
                        if settings_dropdown(
                            ui,
                            "mail_provider_combo",
                            &mut draft.config.provider,
                            &options,
                            186.0,
                            pal,
                        ) {
                            self.mail_password_draft.clear();
                            draft.error = None;
                            draft.saved_cred_cache = None;
                        }
                    });
                    setting_control_row(ui, "邮箱地址", "", pal, |ui| {
                        let w = ui.available_width().clamp(140.0, 260.0);
                        if ui
                            .add_sized(
                                [w, 26.0],
                                egui::TextEdit::singleline(&mut draft.config.email)
                                    .hint_text("example@qq.com"),
                            )
                            .changed()
                        {
                            self.mail_password_draft.clear();
                            draft.error = None;
                            draft.saved_cred_cache = None;
                            if draft.config.provider != MailProvider::Custom {
                                if let Some(provider) =
                                    MailProvider::infer_from_email(&draft.config.email)
                                {
                                    draft.config.provider = provider;
                                }
                            }
                        }
                    });

                    let saved = draft.has_saved_secret();
                    setting_control_row(
                        ui,
                        "邮箱授权码",
                        if saved { "已保存" } else { "" },
                        pal,
                        |ui| {
                            let label = if self.show_mail_password { "隐藏" } else { "显示" };
                            if themed_chip_button(ui, label, self.show_mail_password, pal).clicked()
                            {
                                self.show_mail_password = !self.show_mail_password;
                            }
                            let w = (ui.available_width() - 4.0).clamp(110.0, 210.0);
                            ui.add_sized(
                                [w, 26.0],
                                egui::TextEdit::singleline(&mut self.mail_password_draft)
                                    .password(!self.show_mail_password)
                                    .hint_text(if saved {
                                        "留空使用已保存的授权码"
                                    } else {
                                        "输入客户端授权码"
                                    }),
                            );
                        },
                    );
                    egui::CollapsingHeader::new("配置帮助")
                        .id_salt("mail_inline_setup_guide")
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(draft.config.provider.setup_guide()).wrap());
                        });
                    if draft.config.provider == MailProvider::Custom
                        || !draft.config.provider.is_domestic()
                    {
                        egui::CollapsingHeader::new("高级选项")
                            .id_salt("mail_inline_advanced")
                            .default_open(draft.config.provider == MailProvider::Custom)
                            .show(ui, |ui| {
                                if draft.config.provider == MailProvider::Custom {
                                    ui.label("收件服务器（使用加密连接）");
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(&mut draft.config.custom_host)
                                                .desired_width(ui.available_width())
                                                .hint_text("imap.company.com"),
                                        )
                                        .changed()
                                    {
                                        draft.error = None;
                                        draft.saved_cred_cache = None;
                                        ui.ctx().request_repaint();
                                    }
                                    setting_control_row(ui, "端口", "", pal, |ui| {
                                        let mut port = i32::from(draft.config.custom_port);
                                        if number_stepper(
                                            ui,
                                            "mail_port_step",
                                            &mut port,
                                            1..=65535,
                                            1.0,
                                            "",
                                            76.0,
                                            pal,
                                        ) {
                                            draft.config.custom_port = port as u16;
                                            draft.error = None;
                                            draft.saved_cred_cache = None;
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                }
                                if !draft.config.provider.is_domestic() {
                                    ui.checkbox(
                                        &mut draft.config.use_windows_proxy,
                                        "使用 Windows 系统代理",
                                    );
                                }
                            });
                    }
                });
                if let Some(error) = &draft.error {
                    ui.add(egui::Label::new(egui::RichText::new(error).color(pal.coral)).wrap());
                }
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if busy {
                        ui.spinner();
                        ui.label("正在测试连接…");
                    }
                    submit_clicked = ui
                        .add_enabled_ui(!busy, |ui| {
                            settings_primary_button(ui, "测试并保存", None, pal).clicked()
                        })
                        .inner;
                    if has_existing_email {
                        cancel_clicked = themed_chip_button(ui, "取消", false, pal).clicked();
                    }
                });
            });
        if draft.just_opened {
            draft.just_opened = false;
            ui.scroll_to_rect(form_frame.response.rect, None);
        }

        if cancel_clicked {
            self.cancel_mail_connection();
            return;
        }
        if submit_clicked {
            draft.config.email = normalize_mail_email(&draft.config.email);
            draft.config.custom_host = draft.config.custom_host.trim().to_owned();
            let entered = normalize_mail_secret(draft.config.provider, &self.mail_password_draft);
            draft.error = None;
            if let Err(error) = draft.config.endpoint() {
                draft.error = Some(error);
                draft.just_opened = true;
            } else {
                let config = draft.config.clone();
                let secret = if entered.is_empty() {
                    load_mail_secret(&config).unwrap_or_default()
                } else {
                    entered
                };
                if secret.is_empty() {
                    draft.error = Some("请填写邮箱提供的客户端授权码或应用专用密码。".into());
                    draft.just_opened = true;
                } else {
                    let (send, receive) = std::sync::mpsc::channel();
                    let redraw = ctx.clone();
                    let viewport = ctx.viewport_id();
                    match std::thread::Builder::new()
                        .name("mail-settings-verify".into())
                        .spawn(move || {
                            let _ = send.send(verify_mail_login(&config, &secret));
                            redraw.request_repaint_of(viewport);
                        }) {
                        Ok(_) => draft.response = Some(receive),
                        Err(_) => {
                            draft.error = Some("暂时无法启动连接测试，请重试。".into());
                            draft.just_opened = true;
                        }
                    }
                }
            }
        }
        if let Some(receiver) = &draft.response {
            use std::sync::mpsc::TryRecvError;
            match receiver.try_recv() {
                Ok(result) => {
                    draft.response = None;
                    let replacement =
                        normalize_mail_secret(draft.config.provider, &self.mail_password_draft);
                    let result = result.and_then(|()| {
                        if replacement.is_empty() {
                            Ok(())
                        } else {
                            save_mail_secret(&draft.config, &replacement)
                        }
                    });
                    match result {
                        Ok(()) => {
                            // 首次连接成功时自动开启验证码提醒；修改已有连接时保留用户原开关
                            draft.config.enabled = if has_existing_email {
                                settings.mail_otp.enabled
                            } else {
                                true
                            };
                            draft.config.poll_secs = settings.mail_otp.poll_secs;
                            settings.mail_otp = draft.config;
                            self.mail_saved_cred_cache = None;
                            self.cancel_mail_connection();
                            let message = if settings.mail_otp.enabled {
                                "邮箱已连接，可以接收验证码提醒"
                            } else {
                                "邮箱已连接。开启验证码提醒后，可接收新邮件里的验证码。"
                            };
                            self.save_feedback =
                                Some((true, message.into(), std::time::Instant::now()));
                            flags.settings_changed = true;
                            flags.mail_changed = true;
                            flags.save_now = true;
                            ctx.request_repaint();
                            return;
                        }
                        Err(error) => draft.error = Some(error),
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    draft.response = None;
                    draft.error = Some("连接测试提前结束，请重试。".into());
                }
            }
        }
        self.mail_connection = Some(draft);
    }

}

const MAX_CITY_CANDIDATES: usize = 5;

#[derive(Clone, Default)]
struct CityCandidateSelection {
    query: String,
    index: Option<usize>,
}

fn city_candidate_key_selection(
    ui: &egui::Ui,
    edit_id: egui::Id,
    query: &str,
    options: &[crate::care::GeoPosition],
    ime_active: bool,
) -> Option<crate::care::GeoPosition> {
    if ime_active || options.is_empty() || !ui.memory(|m| m.has_focus(edit_id)) {
        return None;
    }
    let (up, down, accept) = ui.input_mut(|input| {
        (
            input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
            input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
        )
    });
    if !up && !down && !accept {
        return None;
    }
    let choice_id = edit_id.with("city_choice");
    let len = options.len().min(MAX_CITY_CANDIDATES);
    let index = city_candidate_selection(ui, edit_id, query).filter(|&idx| idx < len);
    let selected = match (up, down) {
        (true, false) => Some(index.map_or(len - 1, |idx| idx.saturating_sub(1))),
        (false, true) => Some(index.map_or(0, |idx| (idx + 1).min(len - 1))),
        _ => index,
    };
    if accept {
        ui.data_mut(|d| d.remove::<CityCandidateSelection>(choice_id));
        return Some(options[selected.unwrap_or(0)].clone());
    }
    ui.data_mut(|d| d.insert_temp(choice_id, CityCandidateSelection {
        query: query.trim().to_owned(),
        index: selected,
    }));
    None
}

fn city_candidate_selection(ui: &egui::Ui, edit_id: egui::Id, query: &str) -> Option<usize> {
    ui.data(|d| d.get_temp::<CityCandidateSelection>(edit_id.with("city_choice")))
        .filter(|choice| choice.query == query.trim())
        .and_then(|choice| choice.index)
}

fn render_city_search_candidates(
    ui: &mut egui::Ui,
    edit_id: egui::Id,
    query: &str,
    current_pos: Option<&crate::care::GeoPosition>,
    search: &mut crate::care::CitySearch,
    pal: &SettingsPalette,
) -> Option<crate::care::GeoPosition> {
    let trimmed = query.trim();
    if let Some(pos) = current_pos.filter(|p| p.valid() && p.label == trimmed) {
        if !pos.region.is_empty() {
            ui.add_space(3.0);
            ui.label(
                egui::RichText::new(format!("已选地区：{}", pos.region))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
        }
        return None;
    }
    if trimmed.chars().count() < 2 {
        return None;
    }
    if search.pending() {
        ui.add_space(3.0);
        ui.label(
            egui::RichText::new("正在搜索匹配地区…")
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
        );
        return None;
    }
    if let Some(err) = search.error.clone() {
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(err)
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            );
            if themed_chip_button(ui, "重试", false, pal).clicked() {
                search.retry();
            }
        });
        return None;
    }
    let options = search.results_for(query);
    if options.is_empty() {
        return None;
    }
    let selected = if ui.memory(|m| m.has_focus(edit_id)) {
        city_candidate_selection(ui, edit_id, query)
    } else {
        None
    };
    ui.add_space(4.0);
    let mut picked = None;
    egui::Frame::NONE
        .fill(pal.card_bg)
        .corner_radius(8.0)
        .stroke(Stroke::new(0.8_f32, pal.divider))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            for (idx, pos) in options.iter().take(MAX_CITY_CANDIDATES).enumerate() {
                ui.push_id((edit_id, idx), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 24.0),
                        egui::Sense::click(),
                    );
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let highlighted = resp.hovered() || selected == Some(idx);
                    if highlighted {
                        ui.painter().rect_filled(rect, 6.0, pal.sapphire_soft);
                    }
                    let text = pos.display_title();
                    let galley = ui.painter().layout_no_wrap(
                        text,
                        sfont_w(TypeRole::Footnote, Weight::Medium),
                        if highlighted { pal.sapphire } else { pal.text },
                    );
                    let clip = rect.shrink2(Vec2::new(6.0, 0.0));
                    ui.painter()
                        .with_clip_rect(clip.intersect(ui.clip_rect()))
                        .galley(
                            egui::Pos2::new(clip.left(), clip.center().y - galley.size().y * 0.5),
                            galley,
                            pal.text,
                        );
                    if resp.clicked() {
                        picked = Some(pos.clone());
                    }
                });
            }
        });
    picked
}

#[cfg(test)]
mod city_candidate_tests {
    use super::*;

    #[test]
    fn city_arrows_and_enter_respect_ime_and_the_active_query() {
        let ctx = egui::Context::default();
        let edit_id = egui::Id::new("test_city_input");
        let options = [
            crate::care::GeoPosition {
                lat: 28.8,
                lon: 113.1,
                label: "同名城市".into(),
                region: "甲区".into(),
            },
            crate::care::GeoPosition {
                lat: 29.8,
                lon: 114.1,
                label: "同名城市".into(),
                region: "乙区".into(),
            },
        ];
        let mut text = "同名城市".to_owned();
        let mut key_frame = |key, composing, query: &str| {
            let mut picked = None;
            let input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.memory_mut(|mem| mem.request_focus(edit_id));
                    picked = city_candidate_key_selection(ui, edit_id, query, &options, composing);
                    ui.add(egui::TextEdit::singleline(&mut text).id(edit_id));
                });
            });
            picked
        };

        assert_eq!(key_frame(egui::Key::ArrowUp, false, "同名城市"), None);
        assert_eq!(key_frame(egui::Key::Enter, true, "同名城市"), None);
        assert_eq!(
            key_frame(egui::Key::Enter, false, "同名城市"),
            Some(options[1].clone())
        );
        assert_eq!(key_frame(egui::Key::ArrowDown, false, "同名城市"), None);
        assert_eq!(key_frame(egui::Key::ArrowDown, false, "同名城市"), None);
        assert_eq!(
            key_frame(egui::Key::Enter, false, "另一个城市"),
            Some(options[0].clone())
        );
    }
}
