//! Capsule live preview summary, widget ordering, and per-widget display controls.

use super::super::widgets::{
    card_divider, setting_control_row, setting_switch_row, settings_card,
};
use super::super::{SettingsBookUi, SettingsSyncFlags};
use crate::assist::stock_watch::{StockStateSnapshot, DEFAULT_INDICES};
use crate::config::{CapsuleWidget, PawMusicBarMode, Settings};
use crate::ui::theme::{
    segmented_control, settings_dropdown, sfont, sfont_w, status_pill, themed_chip_button,
    SettingsPalette, TypeRole, Weight,
};
use chrono::{DateTime, Datelike, Local};
use eframe::egui::{self, Vec2};

impl SettingsBookUi {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::settings_view) fn body_capsule_contents(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new("当前收起时显示的信息")
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.muted),
                );
                status_pill(
                    ui,
                    settings.paw_anchor_mode.label(),
                    pal.muted,
                    pal.subtle_bg,
                );
            });
            if !settings.paw_anchor_mode.is_docked() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            } else if live.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new("目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。")
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    for value in &live {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(value)
                                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    }
                });
            }
            card_divider(ui, pal);
            render_capsule_display_body(ui, pal, settings, devices, flags);
        });
    }

    fn collect_live_capsule_summary(
        &self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        settings: &Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
    ) -> Vec<String> {
        let battery = crate::ui::paw_panel::active_system_battery(ctx);
        let wireless = crate::ui::paw_panel::pick_capsule_wireless_devices(
            devices,
            &settings.capsule_wireless_pinned,
            settings.capsule_wireless_only_selected,
        );
        let mut live = Vec::new();
        for widget in settings.effective_capsule_order() {
            let value = match widget {
                CapsuleWidget::Battery if settings.capsule_show_battery => {
                    battery.map(|(percent, charging)| {
                        format!("电脑 {percent}%{}", if charging { " · 充电" } else { "" })
                    })
                }
                CapsuleWidget::Clock if settings.capsule_show_clock => {
                    let mut parts = vec![if settings.capsule_clock_show_seconds {
                        now.format("%H:%M:%S").to_string()
                    } else {
                        now.format("%H:%M").to_string()
                    }];
                    if settings.capsule_clock_show_date {
                        parts.push(if settings.capsule_clock_show_year {
                            format!("{}年{}月{}日", now.year(), now.month(), now.day())
                        } else {
                            format!("{}月{}日", now.month(), now.day())
                        });
                    }
                    if settings.capsule_clock_show_lunar {
                        if let Some(lunar) =
                            crate::care::lunar::format_lunar_month_day(now.date_naive())
                        {
                            parts.push(lunar);
                        }
                    }
                    if settings.capsule_clock_show_tz {
                        parts.push(crate::shell::system_clock::format_utc_offset(*now.offset()));
                    }
                    Some(parts.join(" "))
                }
                CapsuleWidget::Weather
                    if settings.capsule_show_weather && settings.weather_enabled =>
                {
                    weather
                        .office
                        .as_ref()
                        .or(weather.home.as_ref())
                        .map(|city| {
                            let old = if matches!(
                                weather.availability,
                                crate::care::WeatherAvailability::Cached
                            ) {
                                " · 上次"
                            } else {
                                ""
                            };
                            format!("{} {:.0}°{old}", city.city, city.temp_c)
                        })
                }
                CapsuleWidget::AiQuota
                    if settings.capsule_show_ai_quota
                        && settings.ai_quota.enabled
                        && !settings.ai_quota.enabled_accounts().is_empty() =>
                {
                    Some("AI 额度".into())
                }
                CapsuleWidget::Wireless
                    if settings.capsule_show_wireless && !wireless.is_empty() =>
                {
                    Some(
                        wireless
                            .iter()
                            .map(|device| {
                                device.battery.map_or_else(
                                    || format!("{} · 电量未知", device.name),
                                    |pct| format!("{} {pct}%", device.name),
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                }
                CapsuleWidget::Music
                    if self.capsule_media_playing
                        && settings.paw_music_bar_mode != PawMusicBarMode::Hidden =>
                {
                    Some("音乐播放中".into())
                }
                CapsuleWidget::Focus => self
                    .capsule_timer
                    .map(|secs| format!("计时 {:02}:{:02}", secs / 60, secs % 60)),
                CapsuleWidget::Stock
                    if settings.capsule_show_stock
                        && settings.stock_watch.enabled
                        && settings.stock_watch.pinned.is_some() =>
                {
                    Some(preview_pinned_stock_short_name(settings, &self.stock_snap))
                }
                _ => None,
            };
            if let Some(value) = value {
                live.push(value);
            }
        }
        live
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub(in crate::ui::settings_view) fn card_capsule_contents(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        now: DateTime<Local>,
        settings: &mut Settings,
        weather: &crate::care::WeatherPairSnapshot,
        devices: &[crate::assist::BtDevice],
        flags: &mut SettingsSyncFlags,
    ) {
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        settings_card(ui, pal, "当前常驻显示项", None, |ui| {
            ui.label(egui::RichText::new(settings.paw_anchor_mode.label()).color(pal.muted));
            if !settings.paw_anchor_mode.is_docked() {
                ui.label("固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。");
            } else if live.is_empty() {
                ui.label("目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。");
            } else {
                ui.horizontal_wrapped(|ui| {
                    for value in &live {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(value)
                                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                    }
                });
            }
        });
        ui.add_space(12.0);
        render_capsule_display_card(ui, pal, settings, devices, flags);
    }
}

fn preview_pinned_stock_short_name(settings: &Settings, stock_snap: &StockStateSnapshot) -> String {
    let raw = settings
        .stock_watch
        .pinned
        .as_ref()
        .map(|id| {
            stock_snap
                .quotes
                .get(id)
                .map(|q| q.name.trim())
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    DEFAULT_INDICES
                        .iter()
                        .find(|(m, c, _)| *m == id.market && *c == id.code)
                        .map(|(_, _, n)| *n)
                })
                .or_else(|| id.known_name_hint())
                .unwrap_or(id.code.as_str())
        })
        .unwrap_or("上证");
    let mut out = String::new();
    let mut units = 0usize;
    for ch in raw.trim().chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if units + w > 4 {
            break;
        }
        out.push(ch);
        units += w;
    }
    if out.is_empty() {
        "上证".to_string()
    } else {
        out
    }
}

fn render_capsule_display_body(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    let mut order = settings.effective_capsule_order();
    let is_default_order = order.as_slice() == CapsuleWidget::DEFAULT_ORDER;

    setting_control_row(ui, "调整顺序", "也可用键盘选择项目后前移或后移", pal, |ui| {
        let id = ui.id().with("capsule_order_keyboard_target");
        let mut selected = ui
            .ctx()
            .data(|data| data.get_temp::<CapsuleWidget>(id))
            .unwrap_or(order[0]);
        let options: Vec<_> = order.iter().map(|&widget| (widget, widget.label())).collect();
        if settings_dropdown(ui, "capsule_order_target", &mut selected, &options, 112.0, pal) {
            ui.ctx().data_mut(|data| data.insert_temp(id, selected));
        }
        if let Some(index) = order.iter().position(|&widget| widget == selected) {
            let earlier = ui.add_enabled(index > 0, egui::Button::new("前移")).clicked();
            let later = ui
                .add_enabled(index + 1 < order.len(), egui::Button::new("后移"))
                .clicked();
            let other = if earlier {
                Some(index - 1)
            } else if later {
                Some(index + 1)
            } else {
                None
            };
            if let Some(other) = other {
                order.swap(index, other);
                settings.capsule_order = order.clone();
                flags.settings_changed = true;
            }
        }
        if !is_default_order && themed_chip_button(ui, "恢复默认", false, pal).clicked() {
            settings.capsule_order = CapsuleWidget::DEFAULT_ORDER.to_vec();
            flags.settings_changed = true;
        }
    });

    card_divider(ui, pal);

    if setting_switch_row(
        ui,
        "cap_show_clock_sw",
        "时间",
        "",
        &mut settings.capsule_show_clock,
        pal,
    ) {
        flags.settings_changed = true;
    }
    ui.add_enabled_ui(settings.capsule_show_clock, |ui| {
        let tz_now = crate::shell::system_clock::format_utc_offset(
            *crate::shell::system_clock::local_now().offset(),
        );
        let clock_desc = format!("与电脑时钟实时同步（{tz_now}），可选秒钟、日期、农历与时区偏移");
        setting_control_row(
            ui,
            "时间格式",
            &clock_desc,
            pal,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    if themed_chip_button(
                        ui,
                        "显示秒钟",
                        settings.capsule_clock_show_seconds,
                        pal,
                    )
                    .clicked()
                    {
                        settings.capsule_clock_show_seconds =
                            !settings.capsule_clock_show_seconds;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "公历日期", settings.capsule_clock_show_date, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_date = !settings.capsule_clock_show_date;
                        flags.settings_changed = true;
                    }
                    let year_selected =
                        settings.capsule_clock_show_date && settings.capsule_clock_show_year;
                    if themed_chip_button(ui, "含年份", year_selected, pal).clicked() {
                        if !settings.capsule_clock_show_date {
                            settings.capsule_clock_show_date = true;
                            settings.capsule_clock_show_year = true;
                        } else {
                            settings.capsule_clock_show_year = !settings.capsule_clock_show_year;
                        }
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "农历月日", settings.capsule_clock_show_lunar, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_lunar = !settings.capsule_clock_show_lunar;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(ui, "时区偏移", settings.capsule_clock_show_tz, pal)
                        .clicked()
                    {
                        settings.capsule_clock_show_tz = !settings.capsule_clock_show_tz;
                        flags.settings_changed = true;
                    }
                });
            },
        );
    });
    if setting_switch_row(
        ui,
        "cap_show_battery_sw",
        "本机电量",
        "无电池台式机自动隐藏",
        &mut settings.capsule_show_battery,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_weather_sw",
        "天气",
        "天气图标与温度，点击直达天气页",
        &mut settings.capsule_show_weather,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_wireless_sw",
        "无线设备电量",
        "收起时最多显示两台蓝牙外设",
        &mut settings.capsule_show_wireless,
        pal,
    ) {
        flags.settings_changed = true;
    }
    ui.add_enabled_ui(settings.capsule_show_wireless, |ui| {
        setting_control_row(ui, "常驻显示设备", "", pal, |ui| {
            if segmented_control(
                ui,
                &mut settings.capsule_wireless_only_selected,
                &[(false, "自动"), (true, "我选的设备")],
                78.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        render_capsule_device_choices(ui, pal, settings, devices, flags);
        setting_control_row(ui, "无线设备样式", "", pal, |ui| {
            if themed_chip_button(ui, "环 + 百分比", !settings.capsule_wireless_ring_only, pal)
                .clicked()
                && settings.capsule_wireless_ring_only
            {
                settings.capsule_wireless_ring_only = false;
                flags.settings_changed = true;
            }
            if themed_chip_button(ui, "仅显示环", settings.capsule_wireless_ring_only, pal)
                .clicked()
                && !settings.capsule_wireless_ring_only
            {
                settings.capsule_wireless_ring_only = true;
                flags.settings_changed = true;
            }
        });
    });
    if setting_switch_row(
        ui,
        "cap_show_ai_quota_sw",
        "AI 额度",
        "收起时显示主力账号额度环",
        &mut settings.capsule_show_ai_quota,
        pal,
    ) {
        flags.settings_changed = true;
    }
    setting_control_row(ui, "音乐", "有音乐播放时可显示歌词或歌名", pal, |ui| {
        let options: Vec<_> = crate::config::PawMusicBarMode::ALL
            .iter()
            .map(|&mode| (mode, mode.label()))
            .collect();
        if settings_dropdown(
            ui,
            "capsule_music_mode",
            &mut settings.paw_music_bar_mode,
            &options,
            128.0,
            pal,
        ) {
            flags.settings_changed = true;
        }
    });
    setting_control_row(ui, "专注", "开始计时后自动显示剩余时间", pal, |_| {});
    if setting_switch_row(
        ui,
        "cap_show_stock_sw",
        "今日行情",
        "收起时展示已固定的指数或自选股",
        &mut settings.capsule_show_stock,
        pal,
    ) {
        flags.stock_watch_changed = true;
        flags.settings_changed = true;
    }
}

#[allow(dead_code)]
fn render_capsule_display_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    settings_card(ui, pal, "排列与显示偏好", None, |ui| {
        render_capsule_display_body(ui, pal, settings, devices, flags);
    });
}

fn render_capsule_device_choices(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    if !settings.capsule_wireless_only_selected {
        ui.label(egui::RichText::new("优先显示已选设备，剩余位置自动显示当前电量较低的设备。").color(pal.muted));
        return;
    }

    ui.label(egui::RichText::new("最多选择两台。断开后保留选择，重新连接时恢复显示。").color(pal.muted));
    let choices: Vec<_> = devices.iter().filter(|d| d.connected && !d.is_receiver_24g).collect();
    if choices.is_empty() {
        ui.label("连接耳机、鼠标等设备后可在这里选择。");
    }
    for device in &choices {
        let mut selected = settings.capsule_wireless_pinned.contains(&device.id);
        let can_choose = selected || settings.capsule_wireless_pinned.len() < 2;
        let battery = device.battery.map_or_else(|| "电量未知".into(), |p| format!("{p}%"));
        if ui.add_enabled(can_choose, egui::Checkbox::new(&mut selected, format!("{} · {battery}", device.name))).changed() {
            if selected {
                settings.capsule_wireless_pinned.push(device.id.clone());
            } else {
                settings.capsule_wireless_pinned.retain(|id| id != &device.id);
            }
            flags.settings_changed = true;
        }
    }
    let disconnected: Vec<_> = settings.capsule_wireless_pinned.iter()
        .filter(|pin| !choices.iter().any(|device| &device.id == *pin)).cloned().collect();
    for (index, id) in disconnected.into_iter().enumerate() {
        ui.push_id(("offline_capsule_device", &id), |ui| {
            let mut keep = true;
            if ui.checkbox(&mut keep, format!("已选设备 {} · 未连接", index + 1)).changed() && !keep {
                settings.capsule_wireless_pinned.retain(|pin| pin != &id);
                flags.settings_changed = true;
            }
        });
    }
}
