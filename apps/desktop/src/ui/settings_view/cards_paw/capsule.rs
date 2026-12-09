//! Capsule live preview summary, widget ordering, and per-widget display controls.

use super::super::widgets::{
    card_divider, setting_control_row, setting_switch_row, settings_card,
};
use super::super::{SettingsBookUi, SettingsSyncFlags};
use crate::assist::stock_watch::{StockStateSnapshot, DEFAULT_INDICES};
use crate::config::{CapsuleWidget, PawMusicBarMode, Settings};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::{
    segmented_control, settings_dropdown, sfont, sfont_w, status_pill, themed_chip_button,
    SettingsPalette, TypeRole, Weight,
};
use chrono::{DateTime, Datelike, Local};
use eframe::egui::{self, Vec2};

fn capsule_widget_label(loc: AppLocale, widget: CapsuleWidget) -> &'static str {
    if !loc.is_english() {
        return widget.label();
    }
    match widget {
        CapsuleWidget::Battery => "Battery",
        CapsuleWidget::Clock => "Clock",
        CapsuleWidget::Weather => "Weather",
        CapsuleWidget::AiQuota => "AI Quota",
        CapsuleWidget::Wireless => "Wireless",
        CapsuleWidget::Music => "Music",
        CapsuleWidget::Focus => "Focus",
        CapsuleWidget::Stock => "Markets",
        CapsuleWidget::Perf => "System Perf",
    }
}

fn music_bar_mode_label(loc: AppLocale, mode: PawMusicBarMode) -> &'static str {
    if !loc.is_english() {
        return mode.label();
    }
    match mode {
        PawMusicBarMode::LyricOrTitle => "Lyrics / Title",
        PawMusicBarMode::SingleLineLyric => "Lyrics Only",
        PawMusicBarMode::Hidden => "Hidden",
    }
}

fn perf_metric_label(loc: AppLocale, metric: crate::assist::PerfMetricKind) -> &'static str {
    if !loc.is_english() {
        return metric.label();
    }
    match metric {
        crate::assist::PerfMetricKind::Cpu => "CPU",
        crate::assist::PerfMetricKind::Ram => "RAM",
        crate::assist::PerfMetricKind::Gpu => "GPU",
        crate::assist::PerfMetricKind::Temp => "Temp",
        crate::assist::PerfMetricKind::Power => "Power",
        crate::assist::PerfMetricKind::Net => "Net Speed",
    }
}

fn perf_metric_short_label(loc: AppLocale, metric: crate::assist::PerfMetricKind) -> &'static str {
    if !loc.is_english() {
        return metric.short_label();
    }
    match metric {
        crate::assist::PerfMetricKind::Cpu => "CPU",
        crate::assist::PerfMetricKind::Ram => "RAM",
        crate::assist::PerfMetricKind::Gpu => "GPU",
        crate::assist::PerfMetricKind::Temp => "Temp",
        crate::assist::PerfMetricKind::Power => "Pwr",
        crate::assist::PerfMetricKind::Net => "Net",
    }
}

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
        let loc = active_locale(ui.ctx());
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                ui.label(
                    egui::RichText::new(l_loc(loc, "当前收起时显示的信息", "Shown While Collapsed"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.muted),
                );
                status_pill(
                    ui,
                    super::paw_anchor_label(loc, settings.paw_anchor_mode),
                    pal.muted,
                    pal.subtle_bg,
                );
            });
            if !settings.paw_anchor_mode.is_docked() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。",
                            "Shows a live status bar when pinned to top or docked; uses the paw button beside pet.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            } else if live.is_empty() {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。",
                            "Nothing to display yet. Enable Clock or wait for connected devices/services.",
                        ))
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
        let loc = active_locale(ctx);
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
                        if loc.is_english() {
                            format!("PC {percent}%{}", if charging { " · Charging" } else { "" })
                        } else {
                            format!("电脑 {percent}%{}", if charging { " · 充电" } else { "" })
                        }
                    })
                }
                CapsuleWidget::Clock if settings.capsule_show_clock => {
                    let mut parts = vec![if settings.capsule_clock_show_seconds {
                        now.format("%H:%M:%S").to_string()
                    } else {
                        now.format("%H:%M").to_string()
                    }];
                    if settings.capsule_clock_show_date {
                        parts.push(if loc.is_english() {
                            if settings.capsule_clock_show_year {
                                now.format("%b %d, %Y").to_string()
                            } else {
                                crate::ui::i18n::format_short_date(loc, now.date_naive())
                            }
                        } else if settings.capsule_clock_show_year {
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
                                l_loc(loc, " · 上次", " · Cached")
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
                    Some(l_loc(loc, "AI 额度", "AI Quota").into())
                }
                CapsuleWidget::Wireless
                    if settings.capsule_show_wireless && !wireless.is_empty() =>
                {
                    Some(
                        wireless
                            .iter()
                            .map(|device| {
                                device.battery.map_or_else(
                                    || {
                                        if loc.is_english() {
                                            format!("{} · N/A", device.name)
                                        } else {
                                            format!("{} · 电量未知", device.name)
                                        }
                                    },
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
                    Some(l_loc(loc, "音乐播放中", "Now Playing").into())
                }
                CapsuleWidget::Focus => self.capsule_timer.map(|secs| {
                    if loc.is_english() {
                        format!("Timer {:02}:{:02}", secs / 60, secs % 60)
                    } else {
                        format!("计时 {:02}:{:02}", secs / 60, secs % 60)
                    }
                }),
                CapsuleWidget::Stock
                    if settings.capsule_show_stock
                        && settings.stock_watch.enabled
                        && settings.stock_watch.pinned.is_some() =>
                {
                    Some(preview_pinned_stock_short_name(loc, settings, &self.stock_snap))
                }
                CapsuleWidget::Perf
                    if settings.perf_monitor_enabled
                        && !settings.disabled_plugins.contains("perf-monitor")
                        && !settings.capsule_perf_metrics.is_empty() =>
                {
                    let names: Vec<&str> = settings
                        .capsule_perf_metrics
                        .iter()
                        .map(|m| perf_metric_short_label(loc, *m))
                        .collect();
                    Some(if loc.is_english() {
                        format!("Perf {}", names.join(" · "))
                    } else {
                        format!("性能 {}", names.join(" · "))
                    })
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
        let loc = active_locale(ui.ctx());
        let live = self.collect_live_capsule_summary(ui.ctx(), now, settings, weather, devices);
        settings_card(ui, pal, l_loc(loc, "当前常驻显示项", "Active Capsule Items"), None, |ui| {
            ui.label(
                egui::RichText::new(super::paw_anchor_label(loc, settings.paw_anchor_mode))
                    .color(pal.muted),
            );
            if !settings.paw_anchor_mode.is_docked() {
                ui.label(l_loc(
                    loc,
                    "固定到屏幕顶部或嵌入任务栏后显示常驻信息条；跟随桌宠时使用猫爪入口。",
                    "Shows a live status bar when pinned to top or docked; uses the paw button beside pet.",
                ));
            } else if live.is_empty() {
                ui.label(l_loc(
                    loc,
                    "目前没有可显示的信息。可以打开时间，或等待设备及服务提供数据。",
                    "Nothing to display yet. Enable Clock or wait for connected devices/services.",
                ));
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

fn preview_pinned_stock_short_name(
    loc: AppLocale,
    settings: &Settings,
    stock_snap: &StockStateSnapshot,
) -> String {
    let fallback = l_loc(loc, "上证", "SSEC");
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
        .unwrap_or(fallback);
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
        fallback.to_string()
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
    let loc = active_locale(ui.ctx());
    let mut order = settings.effective_capsule_order();
    let is_default_order = order.as_slice() == CapsuleWidget::DEFAULT_ORDER;

    setting_control_row(
        ui,
        l_loc(loc, "调整顺序", "Item Order"),
        l_loc(
            loc,
            "也可用键盘选择项目后前移或后移",
            "Select an item and move it earlier or later",
        ),
        pal,
        |ui| {
            let id = ui.id().with("capsule_order_keyboard_target");
            let mut selected = ui
                .ctx()
                .data(|data| data.get_temp::<CapsuleWidget>(id))
                .unwrap_or(order[0]);
            let options: Vec<_> = order
                .iter()
                .map(|&widget| (widget, capsule_widget_label(loc, widget)))
                .collect();
            if settings_dropdown(ui, "capsule_order_target", &mut selected, &options, 112.0, pal) {
                ui.ctx().data_mut(|data| data.insert_temp(id, selected));
            }
            if let Some(index) = order.iter().position(|&widget| widget == selected) {
                let earlier = ui
                    .add_enabled(index > 0, egui::Button::new(l_loc(loc, "前移", "Earlier")))
                    .clicked();
                let later = ui
                    .add_enabled(
                        index + 1 < order.len(),
                        egui::Button::new(l_loc(loc, "后移", "Later")),
                    )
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
            if !is_default_order
                && themed_chip_button(ui, l_loc(loc, "恢复默认", "Reset"), false, pal).clicked()
            {
                settings.capsule_order = CapsuleWidget::DEFAULT_ORDER.to_vec();
                flags.settings_changed = true;
            }
        },
    );

    card_divider(ui, pal);

    if setting_switch_row(
        ui,
        "cap_show_clock_sw",
        l_loc(loc, "时间", "Clock"),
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
        let clock_desc = if loc.is_english() {
            format!("Synced with system clock ({tz_now}); customize seconds, date, lunar, and TZ")
        } else {
            format!("与电脑时钟实时同步（{tz_now}），可选秒钟、日期、农历与时区偏移")
        };
        setting_control_row(
            ui,
            l_loc(loc, "时间格式", "Clock Format"),
            &clock_desc,
            pal,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "显示秒钟", "Seconds"),
                        settings.capsule_clock_show_seconds,
                        pal,
                    )
                    .clicked()
                    {
                        settings.capsule_clock_show_seconds =
                            !settings.capsule_clock_show_seconds;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "公历日期", "Date"),
                        settings.capsule_clock_show_date,
                        pal,
                    )
                    .clicked()
                    {
                        settings.capsule_clock_show_date = !settings.capsule_clock_show_date;
                        flags.settings_changed = true;
                    }
                    let year_selected =
                        settings.capsule_clock_show_date && settings.capsule_clock_show_year;
                    if themed_chip_button(ui, l_loc(loc, "含年份", "Year"), year_selected, pal)
                        .clicked()
                    {
                        if !settings.capsule_clock_show_date {
                            settings.capsule_clock_show_date = true;
                            settings.capsule_clock_show_year = true;
                        } else {
                            settings.capsule_clock_show_year = !settings.capsule_clock_show_year;
                        }
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "农历月日", "Lunar"),
                        settings.capsule_clock_show_lunar,
                        pal,
                    )
                    .clicked()
                    {
                        settings.capsule_clock_show_lunar = !settings.capsule_clock_show_lunar;
                        flags.settings_changed = true;
                    }
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "时区偏移", "Time Zone"),
                        settings.capsule_clock_show_tz,
                        pal,
                    )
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
        l_loc(loc, "本机电量", "PC Battery"),
        l_loc(loc, "无电池台式机自动隐藏", "Auto-hidden on desktops without a battery"),
        &mut settings.capsule_show_battery,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_weather_sw",
        l_loc(loc, "天气", "Weather"),
        l_loc(loc, "天气图标与温度，点击直达天气页", "Icon and temp; click to open Weather"),
        &mut settings.capsule_show_weather,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_wireless_sw",
        l_loc(loc, "无线设备电量", "Wireless Battery"),
        l_loc(loc, "收起时最多显示两台蓝牙外设", "Shows up to two Bluetooth devices while collapsed"),
        &mut settings.capsule_show_wireless,
        pal,
    ) {
        flags.settings_changed = true;
    }
    ui.add_enabled_ui(settings.capsule_show_wireless, |ui| {
        setting_control_row(ui, l_loc(loc, "常驻显示设备", "Devices Shown"), "", pal, |ui| {
            if segmented_control(
                ui,
                &mut settings.capsule_wireless_only_selected,
                &[
                    (false, l_loc(loc, "自动", "Auto")),
                    (true, l_loc(loc, "我选的设备", "Selected")),
                ],
                78.0,
                pal,
            ) {
                flags.settings_changed = true;
            }
        });
        render_capsule_device_choices(ui, pal, settings, devices, flags);
        setting_control_row(ui, l_loc(loc, "无线设备样式", "Device Style"), "", pal, |ui| {
            if themed_chip_button(
                ui,
                l_loc(loc, "环 + 百分比", "Ring + %"),
                !settings.capsule_wireless_ring_only,
                pal,
            )
            .clicked()
                && settings.capsule_wireless_ring_only
            {
                settings.capsule_wireless_ring_only = false;
                flags.settings_changed = true;
            }
            if themed_chip_button(
                ui,
                l_loc(loc, "仅显示环", "Ring Only"),
                settings.capsule_wireless_ring_only,
                pal,
            )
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
        l_loc(loc, "AI 额度", "AI Quota"),
        l_loc(loc, "收起时显示主力账号额度环", "Shows primary account usage ring when collapsed"),
        &mut settings.capsule_show_ai_quota,
        pal,
    ) {
        flags.settings_changed = true;
    }
    if setting_switch_row(
        ui,
        "cap_show_input_lamp_sw",
        l_loc(loc, "输入状态灯", "Input Lamp"),
        l_loc(
            loc,
            "收起态常驻精简「中 / 英」与大写锁定指示灯",
            "Shows compact IME and Caps Lock indicators when collapsed",
        ),
        &mut settings.capsule_show_input_lamp,
        pal,
    ) {
        flags.settings_changed = true;
    }
    setting_control_row(
        ui,
        l_loc(loc, "音乐", "Music"),
        l_loc(loc, "有音乐播放时可显示歌词或歌名", "Shows lyrics or track title while playing"),
        pal,
        |ui| {
            let options: Vec<_> = crate::config::PawMusicBarMode::ALL
                .iter()
                .map(|&mode| (mode, music_bar_mode_label(loc, mode)))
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
        },
    );
    setting_control_row(
        ui,
        l_loc(loc, "专注", "Focus"),
        l_loc(loc, "开始计时后自动显示剩余时间", "Shows remaining time automatically while running"),
        pal,
        |_| {},
    );
    if setting_switch_row(
        ui,
        "cap_show_stock_sw",
        l_loc(loc, "今日行情", "Markets"),
        l_loc(loc, "收起时展示已固定的指数或自选股", "Shows your pinned index or stock while collapsed"),
        &mut settings.capsule_show_stock,
        pal,
    ) {
        flags.stock_watch_changed = true;
        flags.settings_changed = true;
    }
    render_capsule_perf_metrics_picker(ui, pal, settings, flags);
}

pub(in crate::ui::settings_view) fn render_capsule_perf_metrics_picker(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) {
    let loc = active_locale(ui.ctx());
    setting_control_row(
        ui,
        l_loc(loc, "系统性能常驻指标", "Pinned Perf Metrics"),
        l_loc(
            loc,
            "最多自选 2 项常驻收起态胶囊，留空则仅在展开「性能」页时按需采集",
            "Pin up to 2 metrics in the capsule; leave empty to sample only when expanded",
        ),
        pal,
        |ui| {
            if !settings.capsule_perf_metrics.is_empty() {
                if settings.capsule_perf_metrics.len() == 2
                    && themed_chip_button(ui, l_loc(loc, "交换顺序", "Swap"), false, pal).clicked()
                {
                    settings.capsule_perf_metrics.swap(0, 1);
                    flags.settings_changed = true;
                }
                if themed_chip_button(ui, l_loc(loc, "恢复默认", "Reset"), false, pal).clicked() {
                    settings.capsule_perf_metrics.clear();
                    flags.settings_changed = true;
                }
            }
        },
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for metric in crate::assist::PerfMetricKind::ALL {
            let selected = settings.capsule_perf_metrics.contains(&metric);
            let can_pick = selected
                || settings.capsule_perf_metrics.len()
                    < crate::assist::perf_monitor::MAX_CAPSULE_PERF_METRICS;
            let metric_lbl = perf_metric_label(loc, metric);
            let text = if selected {
                format!("✓ {metric_lbl}")
            } else {
                metric_lbl.to_owned()
            };
            ui.add_enabled_ui(can_pick, |ui| {
                if themed_chip_button(ui, &text, selected, pal).clicked() {
                    if selected {
                        settings.capsule_perf_metrics.retain(|&m| m != metric);
                    } else if settings.capsule_perf_metrics.len()
                        < crate::assist::perf_monitor::MAX_CAPSULE_PERF_METRICS
                    {
                        settings.capsule_perf_metrics.push(metric);
                    }
                    flags.settings_changed = true;
                }
            });
        }
    });
}

#[allow(dead_code)]
fn render_capsule_display_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    devices: &[crate::assist::BtDevice],
    flags: &mut SettingsSyncFlags,
) {
    let loc = active_locale(ui.ctx());
    settings_card(ui, pal, l_loc(loc, "排列与显示偏好", "Order & Display"), None, |ui| {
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
    let loc = active_locale(ui.ctx());
    if !settings.capsule_wireless_only_selected {
        ui.label(
            egui::RichText::new(l_loc(
                loc,
                "优先显示已选设备，剩余位置自动显示当前电量较低的设备。",
                "Shows pinned devices first, then lowest-battery devices.",
            ))
            .color(pal.muted),
        );
        return;
    }

    ui.label(
        egui::RichText::new(l_loc(
            loc,
            "最多选择两台。断开后保留选择，重新连接时恢复显示。",
            "Select up to two devices. Selections persist across reconnects.",
        ))
        .color(pal.muted),
    );
    let choices: Vec<_> = devices
        .iter()
        .filter(|d| d.connected && (!d.is_receiver_24g || d.battery.is_some()))
        .collect();
    if choices.is_empty() {
        ui.label(l_loc(
            loc,
            "连接耳机、鼠标等设备后可在这里选择。",
            "Connect headphones, mice, or other devices to select them here.",
        ));
    }
    for device in &choices {
        let mut selected = settings.capsule_wireless_pinned.contains(&device.id);
        let can_choose = selected || settings.capsule_wireless_pinned.len() < 2;
        let battery = device
            .battery
            .map_or_else(|| l_loc(loc, "电量未知", "N/A").into(), |p| format!("{p}%"));
        if ui
            .add_enabled(
                can_choose,
                egui::Checkbox::new(&mut selected, format!("{} · {battery}", device.name)),
            )
            .changed()
        {
            if selected {
                settings.capsule_wireless_pinned.push(device.id.clone());
            } else {
                settings.capsule_wireless_pinned.retain(|id| id != &device.id);
            }
            flags.settings_changed = true;
        }
    }
    let disconnected: Vec<_> = settings
        .capsule_wireless_pinned
        .iter()
        .filter(|pin| !choices.iter().any(|device| &device.id == *pin))
        .cloned()
        .collect();
    for (index, id) in disconnected.into_iter().enumerate() {
        ui.push_id(("offline_capsule_device", &id), |ui| {
            let mut keep = true;
            let offline_lbl = if loc.is_english() {
                format!("Pinned Device {} · Offline", index + 1)
            } else {
                format!("已选设备 {} · 未连接", index + 1)
            };
            if ui.checkbox(&mut keep, offline_lbl).changed() && !keep {
                settings.capsule_wireless_pinned.retain(|pin| pin != &id);
                flags.settings_changed = true;
            }
        });
    }
}
