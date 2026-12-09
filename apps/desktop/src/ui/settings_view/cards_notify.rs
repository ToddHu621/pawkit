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
use super::widgets::collapsible_drawer_header;
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    hhmm_stepper, number_stepper, segmented_control, settings_dropdown, settings_primary_button,
    sfont, sfont_w, status_pill, themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Stroke, Vec2};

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

fn sound_category_label(loc: AppLocale, cat: crate::config::IslandSoundCategory) -> &'static str {
    if !loc.is_english() {
        return cat.label();
    }
    match cat {
        crate::config::IslandSoundCategory::Health => "Health",
        crate::config::IslandSoundCategory::Todo => "Todos",
        crate::config::IslandSoundCategory::MailOtp => "Mail OTP",
        crate::config::IslandSoundCategory::Calendar => "Calendar",
        crate::config::IslandSoundCategory::SystemStatus => "System",
        crate::config::IslandSoundCategory::Messenger => "Chat",
        crate::config::IslandSoundCategory::Other => "Other",
    }
}

fn builtin_sound_label(loc: AppLocale, preset: crate::config::BuiltinSoundPreset) -> &'static str {
    if !loc.is_english() {
        return preset.label();
    }
    match preset {
        crate::config::BuiltinSoundPreset::GentleChime => "Gentle Chime",
        crate::config::BuiltinSoundPreset::TriTone => "Tri-Tone",
        crate::config::BuiltinSoundPreset::WaterDrop => "Water Drop",
        crate::config::BuiltinSoundPreset::GlassPing => "Glass Ping",
        crate::config::BuiltinSoundPreset::WarmMarimba => "Marimba",
        crate::config::BuiltinSoundPreset::DingDong => "Ding-Dong",
        crate::config::BuiltinSoundPreset::SoftBell => "Soft Bell",
        crate::config::BuiltinSoundPreset::MusicBox => "Music Box",
    }
}

fn sound_path_check_summary(
    loc: AppLocale,
    check: &crate::assist::island_sound::SoundPathCheck,
) -> Option<String> {
    if !loc.is_english() {
        return check.summary();
    }
    match check {
        crate::assist::island_sound::SoundPathCheck::Ok => None,
        crate::assist::island_sound::SoundPathCheck::Empty => {
            Some("No audio file selected; using built-in sound".into())
        }
        crate::assist::island_sound::SoundPathCheck::NotFound => {
            Some("File not found or moved; falling back to built-in sound".into())
        }
        crate::assist::island_sound::SoundPathCheck::InvalidPath(msg) => {
            Some(format!("{msg}; falling back to built-in sound"))
        }
        crate::assist::island_sound::SoundPathCheck::TooLarge => {
            Some("File exceeds 4 MB limit; falling back to built-in sound".into())
        }
        crate::assist::island_sound::SoundPathCheck::UnsupportedFormat(err) => {
            Some(format!("{err}; falling back to built-in sound"))
        }
    }
}

fn weather_status_display(loc: AppLocale, weather: &WeatherPairSnapshot) -> String {
    if !loc.is_english() {
        return weather.status_display();
    }
    match weather.availability {
        crate::care::WeatherAvailability::Disabled => "Weather off".into(),
        crate::care::WeatherAvailability::Fetching => "Fetching weather…".into(),
        crate::care::WeatherAvailability::Connected => match &weather.updated_at {
            Some(ts) => format!("Updated · {ts}"),
            None => "Updated".into(),
        },
        crate::care::WeatherAvailability::Cached => match &weather.updated_at {
            Some(ts) => format!("Cached · {ts}"),
            None => "Cached".into(),
        },
        crate::care::WeatherAvailability::Unavailable => "Unavailable".into(),
    }
}

fn messenger_client_name(loc: AppLocale, client: MessengerClient) -> &'static str {
    if !loc.is_english() {
        return client.name();
    }
    match client {
        MessengerClient::WeChat => "WeChat",
        MessengerClient::WeCom => "WeCom",
        MessengerClient::Feishu => "Feishu",
        MessengerClient::DingTalk => "DingTalk",
        MessengerClient::Qq => "QQ",
    }
}

fn bt_device_kind_label(loc: AppLocale, kind: crate::assist::BtDeviceKind) -> &'static str {
    if !loc.is_english() {
        return kind.label();
    }
    match kind {
        crate::assist::BtDeviceKind::Bone => "Bone Conduction",
        crate::assist::BtDeviceKind::Earbuds
        | crate::assist::BtDeviceKind::EarbudsStem
        | crate::assist::BtDeviceKind::EarbudsStemTips => "Earbuds",
        crate::assist::BtDeviceKind::OpenEar => "Open-Ear",
        crate::assist::BtDeviceKind::Headphones => "Headphones",
        crate::assist::BtDeviceKind::HearingAid => "Hearing Aid",
        crate::assist::BtDeviceKind::Speaker => "Speaker",
        crate::assist::BtDeviceKind::Mic => "Microphone",
        crate::assist::BtDeviceKind::Keyboard => "Keyboard",
        crate::assist::BtDeviceKind::Mouse => "Mouse",
        crate::assist::BtDeviceKind::Trackpad => "Trackpad",
        crate::assist::BtDeviceKind::Pen => "Stylus",
        crate::assist::BtDeviceKind::Presenter => "Presenter",
        crate::assist::BtDeviceKind::Remote => "Remote",
        crate::assist::BtDeviceKind::Gamepad => "Gamepad",
        crate::assist::BtDeviceKind::JoyCon => "Joy-Con",
        crate::assist::BtDeviceKind::Phone => "Phone",
        crate::assist::BtDeviceKind::Tablet => "Tablet",
        crate::assist::BtDeviceKind::Watch => "Watch",
        crate::assist::BtDeviceKind::Band => "Fitness Band",
        crate::assist::BtDeviceKind::Health => "Health Device",
        crate::assist::BtDeviceKind::Receiver24G => "2.4G Receiver",
        crate::assist::BtDeviceKind::Other => "Bluetooth",
    }
}

fn perf_core_display_label(
    loc: AppLocale,
    mode: crate::config::PerfCoreDisplayMode,
) -> &'static str {
    if !loc.is_english() {
        return mode.label();
    }
    match mode {
        crate::config::PerfCoreDisplayMode::Auto => "Auto (>36 Matrix)",
        crate::config::PerfCoreDisplayMode::Bars => "Bars",
        crate::config::PerfCoreDisplayMode::Matrix => "Heatmap",
    }
}

fn mail_provider_label(loc: AppLocale, provider: MailProvider) -> &'static str {
    if !loc.is_english() {
        return provider.label();
    }
    match provider {
        MailProvider::Qq => "QQ Mail",
        MailProvider::Mail163 => "163 Mail",
        MailProvider::Mail126 => "126 Mail",
        MailProvider::Yeah => "Yeah Mail",
        MailProvider::Aliyun => "Aliyun Mail",
        MailProvider::Sina => "Sina Mail",
        MailProvider::Mail139 => "139 Mail",
        MailProvider::Exmail => "WeCom Mail",
        MailProvider::ICloud => "iCloud Mail",
        MailProvider::Gmail => "Gmail",
        MailProvider::Custom => "Custom IMAP (TLS)",
    }
}

fn mail_provider_setup_guide(loc: AppLocale, provider: MailProvider) -> &'static str {
    if !loc.is_english() {
        return provider.setup_guide();
    }
    match provider {
        MailProvider::Qq => "Enable IMAP in QQ Mail web Settings → Account Security and paste your 16-char auth code (not your QQ password).",
        MailProvider::Mail163 | MailProvider::Mail126 | MailProvider::Yeah => "Enable IMAP in NetEase Mail web Settings → POP3/SMTP/IMAP and paste your client auth code.",
        MailProvider::Aliyun => "Enable IMAP in Aliyun Mail web Settings → Account Security and generate a third-party client password.",
        MailProvider::Sina => "Enable IMAP in Sina Mail web Settings → POP/IMAP/SMTP and paste your client auth code.",
        MailProvider::Mail139 => "Enable IMAP in 139 Mail web Settings → General → Client Settings and paste your auth code.",
        MailProvider::Exmail => "Generate a client password in WeCom Mail → Settings → Mail Binding → Client Passwords.",
        MailProvider::ICloud => "Generate an App-Specific Password in Apple Account → Sign-In & Security.",
        MailProvider::Gmail => "Enable 2-Step Verification on your Google Account and create a 16-char App Password (spaces are stripped).",
        MailProvider::Custom => "Only encrypted IMAP over TLS (default port 993) is supported; plaintext port 143 is disabled.",
    }
}

fn mail_header_badge(
    loc: AppLocale,
    mail: &MailStatusSnapshot,
    enabled: bool,
    has_email: bool,
    saved_cred: bool,
) -> (String, MailConnectionPhase) {
    let (mut badge, phase) = mail.resolved_header(enabled, has_email, saved_cred);
    if saved_cred && !enabled {
        badge = l_loc(loc, "已连接 · 提醒已关闭", "Connected · Paused").into();
    } else if loc.is_english() {
        badge = match phase {
            MailConnectionPhase::Disabled => "Off".into(),
            MailConnectionPhase::NeedsConfig => "Not configured".into(),
            MailConnectionPhase::Testing => "Testing…".into(),
            MailConnectionPhase::Connected => "Connected".into(),
            MailConnectionPhase::Error => "Connection failed".into(),
        };
    }
    (badge, phase)
}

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
        let loc = active_locale(ui.ctx());
        let override_opts: Vec<(Option<ReminderRoute>, &str)> =
            std::iter::once((None, l_loc(loc, "跟随默认", "Use Default")))
                .chain(
                    ReminderRoute::ALL
                        .iter()
                        .map(|&c| (Some(c), reminder_route_label(loc, c))),
                )
                .collect();

        ui.add(
            egui::Label::new(
                egui::RichText::new(l_loc(
                    loc,
                    "为不同提醒单独选择显示位置（未读提醒也能在百宝袋里查看）",
                    "Choose where each reminder appears (unread alerts stay in the Paw Bag)",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            )
            .wrap(),
        );
        ui.add_space(2.0);
        let routing = &mut settings.reminder_routing;
        for (id, label, route) in [
            ("messages", l_loc(loc, "聊天消息", "Chat Messages"), &mut routing.messages),
            ("health", l_loc(loc, "喝水与久坐", "Water & Stretch"), &mut routing.health),
            ("calendar", l_loc(loc, "会议与日程", "Meetings & Events"), &mut routing.calendar),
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

    pub(super) fn body_island_sound(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        use crate::assist::island_sound::{
            inspect_sound_config, list_local_sound_files, SoundPathCheck,
        };
        use crate::config::{BuiltinSoundPreset, IslandSoundCategory, IslandSoundSource};

        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;

            if !settings.island_sound.enabled {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "当前总开关已关闭（默认静音）；你可以先挑选音效并点击「试听」，打开右侧开关后即生效。",
                            "Sound is currently muted. Pick a chime and click Test, then enable the toggle to activate.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            }

            // 1. 按类别勾选
            ui.label(
                egui::RichText::new(l_loc(loc, "触发提示音的提醒类别", "Play Sound For"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for cat in IslandSoundCategory::ALL {
                    let selected = settings.island_sound.categories.is_enabled(cat);
                    let resp = themed_chip_button(ui, sound_category_label(loc, cat), selected, pal);
                    if resp.clicked() {
                        *settings.island_sound.categories.get_mut(cat) = !selected;
                        flags.settings_changed = true;
                    }
                }
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "健康含喝水/久坐/专注；系统状态含电量、网络、蓝牙连接（自动屏蔽大小写/输入法/音量等按键噪声）。",
                        "Health covers water/stretch/focus; System covers battery, network & Bluetooth (ignores key/volume clicks).",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );

            // 2. 音效来源切换（内置 / 本地目录 / 自定义 WAV）
            card_divider(ui, pal);
            let source_opts = [
                (IslandSoundSource::Builtin, l_loc(loc, "内置音效", "Built-in")),
                (IslandSoundSource::LocalDir, l_loc(loc, "本地目录", "Local Dir")),
                (IslandSoundSource::CustomPath, l_loc(loc, "自定义 WAV", "Custom WAV")),
            ];
            setting_control_row(ui, l_loc(loc, "音效来源", "Sound Source"), "", pal, |ui| {
                if segmented_control(
                    ui,
                    &mut settings.island_sound.source,
                    &source_opts,
                    72.0,
                    pal,
                ) {
                    self.sound_check_cache = None;
                    flags.settings_changed = true;
                }
            });

            match settings.island_sound.source {
                IslandSoundSource::Builtin => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for preset in BuiltinSoundPreset::ALL {
                            let selected = settings.island_sound.builtin_preset == preset;
                            if themed_chip_button(
                                ui,
                                builtin_sound_label(loc, preset),
                                selected,
                                pal,
                            )
                            .clicked()
                                && !selected
                            {
                                settings.island_sound.builtin_preset = preset;
                                flags.settings_changed = true;
                            }
                        }
                    });
                }
                IslandSoundSource::LocalDir => {
                    let now = std::time::Instant::now();
                    let need_scan = self
                        .local_sound_files_cache
                        .as_ref()
                        .is_none_or(|(at, _)| now.saturating_duration_since(*at) >= std::time::Duration::from_secs(5));
                    if need_scan {
                        let files = list_local_sound_files();
                        self.local_sound_files_cache = Some((now, files));
                    }
                    let files = self
                        .local_sound_files_cache
                        .as_ref()
                        .map(|(_, f)| f.clone())
                        .unwrap_or_default();

                    if !files.is_empty()
                        && (settings.island_sound.local_file.is_empty()
                            || !files.iter().any(|f| f == &settings.island_sound.local_file))
                    {
                        settings.island_sound.local_file = files[0].clone();
                        self.sound_check_cache = None;
                        flags.settings_changed = true;
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        if !files.is_empty() {
                            let opts: Vec<(String, &str)> = files
                                .iter()
                                .map(|f| (f.clone(), f.as_str()))
                                .collect();
                            if settings_dropdown(
                                ui,
                                "island_sound_local_file_dd",
                                &mut settings.island_sound.local_file,
                                &opts,
                                186.0,
                                pal,
                            ) {
                                self.sound_check_cache = None;
                                flags.settings_changed = true;
                            }
                        }
                        if themed_chip_button(ui, l_loc(loc, "刷新列表", "Refresh"), false, pal)
                            .clicked()
                        {
                            self.local_sound_files_cache = Some((now, list_local_sound_files()));
                            self.sound_check_cache = None;
                        }
                        if themed_chip_button(
                            ui,
                            l_loc(loc, "打开音效目录", "Open Folder"),
                            false,
                            pal,
                        )
                        .clicked()
                        {
                            flags.extra_commands.push(StageCommand::OpenSoundsFolder);
                        }
                    });
                    if files.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(l_loc(
                                    loc,
                                    "本地 sounds 目录里暂无 .wav 文件：把喜欢的 .wav 放进去再点「刷新列表」即可选用（当前将自动使用内置音效）。",
                                    "No .wav files in the sounds folder yet. Add .wav files and click Refresh (using built-in sound meantime).",
                                ))
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                            )
                            .wrap(),
                        );
                    }
                }
                IslandSoundSource::CustomPath => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let picking = self.sound_wav_picker_rx.is_some();
                        let pick_lbl = if picking {
                            l_loc(loc, "选择中…", "Picking…")
                        } else {
                            l_loc(loc, "选择 WAV", "Browse WAV")
                        };
                        let clear_w = if settings.island_sound.custom_wav_path.is_empty() {
                            0.0
                        } else {
                            52.0
                        };
                        let input_w = (ui.available_width() - 88.0 - clear_w).max(110.0);
                        if ui
                            .add_sized(
                                [input_w, 26.0],
                                egui::TextEdit::singleline(
                                    &mut settings.island_sound.custom_wav_path,
                                )
                                .hint_text(l_loc(
                                    loc,
                                    "输入或选择本地 .wav 文件路径（≤ 4 MB）",
                                    "Enter or select a local .wav file (≤ 4 MB)",
                                )),
                            )
                            .changed()
                        {
                            self.sound_check_cache = None;
                            flags.settings_changed = true;
                        }
                        if ui
                            .add_enabled_ui(!picking, |ui| {
                                themed_chip_button(ui, pick_lbl, false, pal)
                            })
                            .inner
                            .clicked()
                        {
                            let ctx = ui.ctx().clone();
                            let vp = ui.ctx().viewport_id();
                            self.sound_wav_picker_rx = crate::assist::spawn_pick_single_file(
                                l_loc(loc, "选择提示音文件", "Select Sound File"),
                                l_loc(loc, "WAV 音频 (*.wav)", "WAV Audio (*.wav)"),
                                "*.wav",
                                move || ctx.request_repaint_of(vp),
                            );
                        }
                        if !settings.island_sound.custom_wav_path.is_empty()
                            && themed_chip_button(ui, l_loc(loc, "清除", "Clear"), false, pal)
                                .clicked()
                        {
                            settings.island_sound.custom_wav_path.clear();
                            self.sound_check_cache = None;
                            flags.settings_changed = true;
                        }
                    });
                }
            }

            // 本地目录 / 自定义路径静态体检反馈（2s 缓存，避免每帧读盘）
            if settings.island_sound.source != IslandSoundSource::Builtin {
                let now = std::time::Instant::now();
                let need_check = match &self.sound_check_cache {
                    Some((src, local_f, cus, at, _)) => {
                        *src != settings.island_sound.source
                            || local_f != &settings.island_sound.local_file
                            || cus != &settings.island_sound.custom_wav_path
                            || now.saturating_duration_since(*at) >= std::time::Duration::from_secs(2)
                    }
                    None => true,
                };
                if need_check {
                    let check = inspect_sound_config(&settings.island_sound);
                    self.sound_check_cache = Some((
                        settings.island_sound.source,
                        settings.island_sound.local_file.clone(),
                        settings.island_sound.custom_wav_path.clone(),
                        now,
                        check,
                    ));
                }
                if let Some((_, _, _, _, check)) = &self.sound_check_cache {
                    if *check == SoundPathCheck::Ok {
                        status_pill(
                            ui,
                            l_loc(loc, "✓ WAV 音频可用", "✓ WAV ready"),
                            pal.sage,
                            pal.sage_soft,
                        );
                    } else if let Some(msg) = sound_path_check_summary(loc, check) {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(msg)
                                    .font(sfont(TypeRole::Footnote))
                                    .color(pal.caramel),
                            )
                            .wrap(),
                        );
                    }
                }
            }

            // 3. 软件音量 + 随时试听
            card_divider(ui, pal);
            setting_control_row(
                ui,
                l_loc(loc, "提示音量与试听", "Volume & Preview"),
                l_loc(
                    loc,
                    "独立软件音量，不修改系统或应用混音器音量",
                    "Software volume only; does not change system mixer volume",
                ),
                pal,
                |ui| {
                    if settings_primary_button(
                        ui,
                        l_loc(loc, "试听", "Test"),
                        Some(pal.sapphire),
                        pal,
                    )
                    .clicked()
                    {
                        flags.extra_commands.push(StageCommand::PreviewIslandSound);
                    }
                    let mut vol = i32::from(settings.island_sound.volume_pct);
                    if number_stepper(
                        ui,
                        "island_sound_volume_step",
                        &mut vol,
                        10..=100,
                        10.0,
                        "%",
                        64.0,
                        pal,
                    ) {
                        settings.island_sound.volume_pct = vol.clamp(10, 100) as u8;
                        flags.settings_changed = true;
                    }
                },
            );

            // 4. 与 Windows 通知解耦 & 免打扰说明
            card_divider(ui, pal);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "与 Windows 系统通知完全独立：关闭 Windows 系统通知或开启专注助手时照常发声，且不产生任何 Windows 通知；沿用现有免打扰规则——对应提醒关闭、锁屏/息屏、全屏隐藏、午休与专注期自动保持静音。",
                        "Independent of Windows notifications: plays even in Do Not Disturb without creating Windows toasts. Respects Pawkit quiet rules (disabled alerts, locked screen, fullscreen, lunch & Focus).",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
        });
    }

    pub(super) fn body_offwork_reminders(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.add_enabled_ui(settings.offwork_remind_enabled, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "下班时间", "Clock-Out Time"),
                l_loc(loc, "提前 10 分钟和下班时各提醒一次", "Reminds 10 min before and at clock-out"),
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
        let loc = active_locale(ui.ctx());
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
                            egui::RichText::new(l_loc(loc, "工作城市", "Work City"))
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
                                            l_loc(loc, "工作城市天气不可用", "Work city weather unavailable")
                                        } else if settings.office_city.trim().is_empty() {
                                            l_loc(loc, "使用自动定位", "Using auto-location")
                                        } else {
                                            l_loc(loc, "正在查找城市天气", "Looking up city weather")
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
                                .hint_text(l_loc(
                                    loc,
                                    "填城市名搜索，留空自动定位",
                                    "Search city, or leave blank for auto",
                                )),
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
                            egui::RichText::new(l_loc(loc, "家所在的城市", "Home City"))
                                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                .color(pal.text),
                        );
                        ui.label(
                            egui::RichText::new(
                                weather
                                    .home
                                    .as_ref()
                                    .map(|w| w.summary())
                                    .unwrap_or_else(|| {
                                        l_loc(loc, "留空使用工作城市", "Same as Work City if blank").into()
                                    }),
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
                                .hint_text(l_loc(loc, "同城留空即可", "Leave blank if same city")),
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
        let loc = active_locale(ui.ctx());
        let status = weather_status_display(loc, weather);
        if let Some(last_update) = weather.updated_at.as_deref() {
            let label = match weather.availability {
                crate::care::WeatherAvailability::Cached => {
                    l_loc(loc, "网络暂不可用，显示上次天气", "Offline — showing cached weather")
                }
                crate::care::WeatherAvailability::Fetching => {
                    l_loc(loc, "正在刷新，暂时保留上次天气", "Refreshing — showing last update")
                }
                _ => l_loc(loc, "上次更新时间", "Last updated"),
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
                    egui::RichText::new(l_loc(
                        loc,
                        "暂时没有天气数据。请检查网络，或重新选择地区。",
                        "No weather data yet. Check your connection or pick a location.",
                    ))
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
                l_loc(loc, "恶劣天气提醒", "Severe weather alerts"),
                l_loc(
                    loc,
                    "天气太热、太冷或有雷雨大风时提醒",
                    "Alerts on extreme heat, cold, storms, or strong wind",
                ),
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
                let refresh = if automatic {
                    l_loc(loc, "重新定位", "Relocate")
                } else {
                    l_loc(loc, "刷新天气", "Refresh Weather")
                };
                if themed_chip_button(ui, refresh, false, pal).clicked() {
                    self.weather_dirty_since = None;
                    flags.extra_commands.push(StageCommand::RefreshWeather);
                }
                if !automatic
                    && themed_chip_button(
                        ui,
                        l_loc(loc, "使用自动定位", "Use Auto-Location"),
                        false,
                        pal,
                    )
                    .clicked()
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
        let loc = active_locale(ui.ctx());
        ui.add_enabled_ui(settings.wechat_flash_enabled, |ui| {
            // 1. 监听应用选择（可独立启用/关闭微信、企微、飞书、钉钉、QQ）
            setting_control_row(
                ui,
                l_loc(loc, "监听应用", "Monitored Apps"),
                l_loc(
                    loc,
                    "勾选需要监测新消息的聊天软件，改动立即生效",
                    "Pick chat apps to watch for unread messages (takes effect immediately)",
                ),
                pal,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                        for client in MessengerClient::ALL.into_iter().rev() {
                            let enabled = settings.messenger_client_enabled(client);
                            let name = messenger_client_name(loc, client);
                            let lbl = if enabled {
                                format!("✓ {name}")
                            } else {
                                name.to_owned()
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
                        egui::RichText::new(l_loc(
                            loc,
                            "当前未勾选任何聊天软件，至少保留一项才会触发消息提醒。",
                            "No chat apps selected. Enable at least one to receive message alerts.",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.coral),
                    )
                    .wrap(),
                );
            }

            card_divider(ui, pal);

            // 2. 消息提醒位置（直连 reminder_routing.messages）
            let route_opts: Vec<(Option<ReminderRoute>, &str)> =
                std::iter::once((None, l_loc(loc, "跟随默认", "Use Default")))
                    .chain(
                        ReminderRoute::ALL
                            .iter()
                            .map(|&c| (Some(c), reminder_route_label(loc, c))),
                    )
                    .collect();
            setting_control_row(
                ui,
                l_loc(loc, "提醒位置", "Alert Placement"),
                l_loc(
                    loc,
                    "桌宠收到新消息时弹出单行气泡提醒，未读角标保留在百宝袋",
                    "Shows a compact bubble on new messages; unread badges stay in the Paw Bag",
                ),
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
                    l_loc(loc, "优先使用微信快捷键直接弹出", "Prefer WeChat hotkey to open"),
                    l_loc(
                        loc,
                        "微信缩在托盘时先发送「显示/隐藏窗口」快捷键（跳过弹出系统托盘），未现身时自动回退托盘",
                        "Sends the Show/Hide hotkey first when minimized to tray; falls back to tray click",
                    ),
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
                        l_loc(loc, "微信显示/隐藏快捷键", "WeChat Show/Hide Hotkey"),
                        l_loc(
                            loc,
                            "需与微信「设置 → 快捷键 → 显示/隐藏窗口」保持一致",
                            "Must match WeChat Settings → Shortcuts → Show/Hide Window",
                        ),
                        pal,
                        |ui| {
                            if valid {
                                status_pill(
                                    ui,
                                    l_loc(loc, "✓ 有效", "✓ Valid"),
                                    pal.sage,
                                    pal.sage_soft,
                                );
                            } else {
                                status_pill(
                                    ui,
                                    l_loc(loc, "格式无效", "Invalid"),
                                    pal.coral,
                                    pal.coral_soft,
                                );
                            }
                            if themed_chip_button(
                                ui,
                                l_loc(loc, "默认 Ctrl+Alt+W", "Default Ctrl+Alt+W"),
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
                    l_loc(loc, "微信缩到任务栏角落时也能打开", "Open WeChat from system tray"),
                    l_loc(
                        loc,
                        "快捷键未生效时作为兜底，通过系统托盘安全唤起微信",
                        "Fallback to safely open WeChat via system tray if hotkey fails",
                    ),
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
        let loc = active_locale(ui.ctx());
        let connected: Vec<&BtDevice> = devices.iter().filter(|d| d.connected).collect();
        if connected.is_empty() {
            ui.label(
                egui::RichText::new(l_loc(
                    loc,
                    "当前没有已连接的无线设备（连接蓝牙外设、2.4G 接收器或开启 Windows 手机连接后自动显示）",
                    "No wireless devices connected (Bluetooth peripherals, 2.4G receivers, and Phone Link appear automatically)",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            );
        } else {
            let mut order_swap: Option<(String, bool)> = None;
            for device in &connected {
                let is_hidden = settings.wireless_hidden_devices.iter().any(|id| id == &device.id);
                let status = device.battery.map_or_else(
                    || l_loc(loc, "设备未提供电量", "No battery info").to_owned(),
                    |battery| {
                        if device.charging == Some(true) {
                            if loc.is_english() {
                                format!("{battery}% · Charging")
                            } else {
                                format!("{battery}% · 充电中")
                            }
                        } else {
                            format!("{battery}%")
                        }
                    },
                );
                let display_name = settings
                    .wireless_device_aliases
                    .get(&device.id)
                    .filter(|a| !a.trim().is_empty())
                    .map(|a| {
                        if loc.is_english() {
                            format!("{} ({})", a.trim(), device.name)
                        } else {
                            format!("{}（原名 {}）", a.trim(), device.name)
                        }
                    })
                    .unwrap_or_else(|| device.name.clone());
                setting_control_row(
                    ui,
                    &display_name,
                    bt_device_kind_label(loc, device.kind),
                    pal,
                    |ui| {
                        let ink = if device
                            .battery
                            .is_some_and(|battery| battery <= settings.wireless_warn_pct)
                        {
                            pal.coral
                        } else {
                            pal.muted
                        };
                        ui.label(
                            egui::RichText::new(status)
                                .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                .color(ink),
                        );
                        if ui.small_button("↑").clicked() {
                            order_swap = Some((device.id.clone(), true));
                        }
                        if ui.small_button("↓").clicked() {
                            order_swap = Some((device.id.clone(), false));
                        }
                        let hide_lbl = if is_hidden {
                            l_loc(loc, "取消隐藏", "Unhide")
                        } else {
                            l_loc(loc, "隐藏", "Hide")
                        };
                        if ui.small_button(hide_lbl).clicked() {
                            if is_hidden {
                                settings.wireless_hidden_devices.retain(|id| id != &device.id);
                            } else {
                                settings.wireless_hidden_devices.push(device.id.clone());
                            }
                            flags.settings_changed = true;
                        }
                    },
                );
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(l_loc(loc, "备注名", "Alias"))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    let mut alias = settings
                        .wireless_device_aliases
                        .get(&device.id)
                        .cloned()
                        .unwrap_or_default();
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut alias)
                            .id_salt(("wireless_alias", &device.id))
                            .hint_text(l_loc(
                                loc,
                                "自定义显示名称，留空恢复默认",
                                "Custom name (leave blank for default)",
                            ))
                            .desired_width(180.0),
                    );
                    if resp.changed() {
                        if alias.trim().is_empty() {
                            settings.wireless_device_aliases.remove(&device.id);
                        } else {
                            settings
                                .wireless_device_aliases
                                .insert(device.id.clone(), alias);
                        }
                        flags.settings_changed = true;
                    }
                });
            }
            if let Some((target_id, move_up)) = order_swap {
                for d in &connected {
                    if !settings.wireless_device_order.iter().any(|id| id == &d.id) {
                        settings.wireless_device_order.push(d.id.clone());
                    }
                }
                if let Some(pos) = settings
                    .wireless_device_order
                    .iter()
                    .position(|id| id == &target_id)
                {
                    if move_up && pos > 0 {
                        settings.wireless_device_order.swap(pos, pos - 1);
                        flags.settings_changed = true;
                    } else if !move_up && pos + 1 < settings.wireless_device_order.len() {
                        settings.wireless_device_order.swap(pos, pos + 1);
                        flags.settings_changed = true;
                    }
                }
            }
        }

        card_divider(ui, pal);

        if setting_switch_row(
            ui,
            "bt_connections_sw",
            l_loc(loc, "连接或断开时提醒", "Connect / disconnect alerts"),
            "",
            &mut settings.bluetooth_connection_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        if setting_switch_row(
            ui,
            "bt_low_remind_sw",
            l_loc(loc, "设备电量不足时提醒", "Low-battery alerts"),
            l_loc(
                loc,
                "无线外设电量低于设定低电阈值且未充电时提醒",
                "Alerts when a wireless device drops below the low threshold while not charging",
            ),
            &mut settings.bluetooth_battery_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                egui::RichText::new(l_loc(loc, "低电橙标阈值", "Low Warning"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            for pct in [15u8, 20, 25, 30] {
                let selected = settings.wireless_warn_pct == pct;
                if themed_chip_button(ui, &format!("{pct}%"), selected, pal).clicked() && !selected {
                    settings.wireless_warn_pct = pct;
                    if settings.wireless_critical_pct > pct {
                        settings.wireless_critical_pct = pct;
                    }
                    flags.settings_changed = true;
                }
            }
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(l_loc(loc, "严重低电红标", "Critical"))
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            for pct in [10u8, 15, 20] {
                let selected = settings.wireless_critical_pct == pct;
                if themed_chip_button(ui, &format!("{pct}%"), selected, pal).clicked() && !selected {
                    settings.wireless_critical_pct = pct.min(settings.wireless_warn_pct);
                    flags.settings_changed = true;
                }
            }
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(l_loc(
                    loc,
                    "支持蓝牙 BLE GATT、AirPods 被动分耳电量、2.4G 接收器 HID 以及 Windows「手机连接（Phone Link）」只读手机电量同步。",
                    "Supports BLE GATT, passive AirPods L/R battery, 2.4G HID receivers, and read-only Windows Phone Link battery.",
                ))
                .font(sfont(TypeRole::Footnote))
                .color(pal.muted),
            )
            .wrap(),
        );
    }

    pub(super) fn body_system_alerts(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        if setting_switch_row(
            ui,
            "system_hud_sw",
            l_loc(loc, "音量、大小写与数字锁提醒", "Volume, Caps & Num Lock alerts"),
            l_loc(
                loc,
                "调整音量、静音、切换大写 / NumLock 数字锁或蓝牙音量过低时提醒",
                "Alerts on volume/mute changes, Caps/Num Lock toggles, or low Bluetooth volume",
            ),
            &mut settings.system_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "ime_switch_remind_sw",
            l_loc(loc, "输入法中英切换提醒", "IME language switch alerts"),
            l_loc(
                loc,
                "按下 Shift / Ctrl+Space / Win+Space 切换输入法时在百宝袋轻闪「中 / 英」",
                "Flashes IME mode on the Paw Bag when switching via Shift / Ctrl+Space / Win+Space",
            ),
            &mut settings.ime_switch_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "privacy_device_remind_sw",
            l_loc(loc, "麦克风与摄像头开启提醒", "Mic & camera privacy alerts"),
            l_loc(
                loc,
                "应用调用麦克风或摄像头时即时提醒，并在百宝袋常驻橙/绿隐私指示灯",
                "Alerts when apps access your mic or camera, showing an orange/green indicator",
            ),
            &mut settings.privacy_device_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "network_status_remind_sw",
            l_loc(loc, "网络连接与断开提醒", "Network status alerts"),
            l_loc(
                loc,
                "Wi-Fi / 以太网切换、断网或无互联网时提醒",
                "Alerts on Wi-Fi/Ethernet switch, disconnect, or lost internet",
            ),
            &mut settings.network_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "power_status_remind_sw",
            l_loc(loc, "本机电源与电量提醒", "Power & battery alerts"),
            l_loc(
                loc,
                "插拔电源、低电量（≤20%）及充满时提醒",
                "Alerts on charger plug/unplug, low battery (≤20%), and full charge",
            ),
            &mut settings.power_status_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "audio_output_remind_sw",
            l_loc(loc, "音频输出切换提醒", "Audio output switch alerts"),
            l_loc(
                loc,
                "切换扬声器、耳机等默认音频输出设备时提醒",
                "Alerts when the default audio output switches (speakers, headphones, etc.)",
            ),
            &mut settings.audio_output_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "usb_device_remind_sw",
            l_loc(loc, "U 盘与移动存储提醒", "USB & removable drive alerts"),
            l_loc(
                loc,
                "插入或安全移除 U 盘/移动硬盘时提醒，支持一键打开",
                "Alerts when USB drives connect or eject, with one-click open",
            ),
            &mut settings.usb_device_remind,
            pal,
        ) {
            flags.settings_changed = true;
        }
        card_divider(ui, pal);
        if setting_switch_row(
            ui,
            "display_change_remind_sw",
            l_loc(loc, "外接显示器变化提醒", "External display alerts"),
            l_loc(
                loc,
                "接入或断开外接屏幕时提醒",
                "Alerts when external monitors connect or disconnect",
            ),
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
        let loc = active_locale(ui.ctx());
        let default_opts: Vec<(ReminderRoute, &str)> = ReminderRoute::ALL
            .iter()
            .map(|&c| (c, reminder_route_label(loc, c)))
            .collect();
        let override_opts: Vec<(Option<ReminderRoute>, &str)> =
            std::iter::once((None, l_loc(loc, "跟随默认", "Use Default")))
                .chain(
                    ReminderRoute::ALL
                        .iter()
                        .map(|&c| (Some(c), reminder_route_label(loc, c))),
                )
                .collect();

        settings_card(ui, pal, l_loc(loc, "提醒显示位置", "Reminder Placement"), None, |ui| {
            setting_control_row(
                ui,
                l_loc(loc, "默认提醒位置", "Default Placement"),
                l_loc(loc, "未读提醒也能在百宝袋里查看", "Unread alerts also stay in the Paw Bag"),
                pal,
                |ui| {
                    flags.settings_changed |= settings_dropdown(
                        ui,
                        "reminder_default_route",
                        &mut settings.reminder_routing.default,
                        &default_opts,
                        168.0,
                        pal,
                    );
                },
            );

            let custom_cnt = [
                settings.reminder_routing.messages,
                settings.reminder_routing.health,
                settings.reminder_routing.calendar,
            ]
            .into_iter()
            .flatten()
            .count();
            let summary = if custom_cnt == 0 {
                l_loc(loc, "全部跟随默认", "All using default").to_string()
            } else if loc.is_english() {
                format!("{custom_cnt} customized")
            } else {
                format!("已单独指定 {custom_cnt} 类")
            };
            collapsible_drawer_header(
                ui,
                l_loc(loc, "为不同提醒单独选择位置", "Customize per category"),
                &summary,
                &mut self.reminder_routing_open,
                pal,
            );
            if self.reminder_routing_open {
                ui.add_space(4.0);
                let routing = &mut settings.reminder_routing;
                for (id, label, route) in [
                    ("messages", l_loc(loc, "聊天消息", "Chat Messages"), &mut routing.messages),
                    ("health", l_loc(loc, "喝水与久坐", "Water & Stretch"), &mut routing.health),
                    ("calendar", l_loc(loc, "会议与日程", "Meetings & Events"), &mut routing.calendar),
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
        let loc = active_locale(ui.ctx());
        settings_card(
            ui,
            pal,
            l_loc(loc, "下班提醒", "Clock-Out Reminder"),
            None,
            |ui| {
                if setting_switch_row(
                    ui,
                    "offwork_sw",
                    l_loc(loc, "到下班时间提醒", "Remind at clock-out"),
                    l_loc(loc, "提前 10 分钟和下班时各提醒一次", "Reminds 10 min before and at clock-out"),
                    &mut settings.offwork_remind_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                }
                ui.add_enabled_ui(settings.offwork_remind_enabled, |ui| {
                    setting_control_row(ui, l_loc(loc, "下班时间", "Clock-Out Time"), "", pal, |ui| {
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
        let loc = active_locale(ui.ctx());
        let status = weather_status_display(loc, weather);
        let status_txt = status.as_str();
        settings_card(
            ui,
            pal,
            l_loc(loc, "天气", "Weather"),
            Some((status_txt, pal.sapphire, pal.sapphire_soft)),
            |ui| {
                if let Some(last_update) = weather.updated_at.as_deref() {
                    let label = match weather.availability {
                        crate::care::WeatherAvailability::Cached => {
                            l_loc(loc, "网络暂不可用，显示上次天气", "Offline — showing cached weather")
                        }
                        crate::care::WeatherAvailability::Fetching => {
                            l_loc(loc, "正在刷新，暂时保留上次天气", "Refreshing — showing last update")
                        }
                        _ => l_loc(loc, "上次更新时间", "Last updated"),
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{label} · {last_update}")).color(pal.muted),
                        )
                        .wrap(),
                    );
                } else if settings.weather_enabled && weather.last_error.is_some() {
                    ui.label(l_loc(
                        loc,
                        "暂时没有天气数据。请检查网络，或重新选择地区。",
                        "No weather data yet. Check your connection or pick a location.",
                    ));
                }
                if setting_switch_row(
                    ui,
                    "weather_enable_sw",
                    l_loc(loc, "获取本地天气", "Fetch local weather"),
                    l_loc(
                        loc,
                        "关闭后暂停天气更新，百宝袋里的其他工具照常使用",
                        "Pauses weather updates when off; other Paw Bag tools still work",
                    ),
                    &mut settings.weather_enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                    flags.weather_changed = true;
                    self.weather_dirty_since = None;
                }

                ui.add_enabled_ui(settings.weather_enabled, |ui| {
                    if setting_switch_row(
                        ui,
                        "weather_alerts_sw",
                        l_loc(loc, "恶劣天气提醒", "Severe weather alerts"),
                        l_loc(
                            loc,
                            "天气太热、太冷或有雷雨大风时提醒",
                            "Alerts on extreme heat, cold, storms, or strong wind",
                        ),
                        &mut settings.weather_alerts_enabled,
                        pal,
                    ) {
                        flags.settings_changed = true;
                    }
                    card_divider(ui, pal);
                    self.render_dual_weather_city_inputs(ui, pal, settings, weather, flags);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(settings.weather_enabled, |ui| {
                        let automatic = settings.office_city.trim().is_empty();
                        let refresh = if automatic {
                            l_loc(loc, "重新定位", "Relocate")
                        } else {
                            l_loc(loc, "刷新天气", "Refresh Weather")
                        };
                        if themed_chip_button(ui, refresh, false, pal).clicked() {
                            self.weather_dirty_since = None;
                            flags.extra_commands.push(StageCommand::RefreshWeather);
                        }
                        if !automatic
                            && themed_chip_button(
                                ui,
                                l_loc(loc, "使用自动定位", "Use Auto-Location"),
                                false,
                                pal,
                            )
                            .clicked()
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
        let loc = active_locale(ui.ctx());
        settings_card(
            ui,
            pal,
            l_loc(loc, "聊天消息", "Chat Messages"),
            None,
            |ui| {
                if setting_switch_row(
                    ui,
                    "messenger_flash_sw",
                    l_loc(loc, "新消息提醒", "New message alerts"),
                    l_loc(
                        loc,
                        "支持微信、企业微信、飞书、钉钉和 QQ。提醒显示应用图标。",
                        "Supports WeChat, WeCom, Feishu, DingTalk & QQ with app icons.",
                    ),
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "已连接设备", "Connected Devices"), None, |ui| {
            if !bt_devices.iter().any(|device| device.connected) {
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "当前没有已连接的无线设备",
                        "No wireless devices connected",
                    ))
                    .color(pal.muted),
                );
            }
            for device in bt_devices.iter().filter(|device| device.connected) {
                let status = device.battery.map_or_else(
                    || l_loc(loc, "设备未提供电量", "No battery info").to_owned(),
                    |battery| {
                        if device.charging == Some(true) {
                            if loc.is_english() {
                                format!("{battery}% · Charging")
                            } else {
                                format!("{battery}% · 充电中")
                            }
                        } else {
                            format!("{battery}%")
                        }
                    },
                );
                setting_control_row(
                    ui,
                    &device.name,
                    bt_device_kind_label(loc, device.kind),
                    pal,
                    |ui| {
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
                    },
                );
            }
        });
        ui.add_space(14.0);
        settings_card(ui, pal, l_loc(loc, "设备提醒", "Device Alerts"), None, |ui| {
            if setting_switch_row(
                ui,
                "bt_connections_sw",
                l_loc(loc, "连接或断开时提醒", "Connect / disconnect alerts"),
                "",
                &mut settings.bluetooth_connection_remind,
                pal,
            ) {
                flags.settings_changed = true;
            }
            if setting_switch_row(
                ui,
                "bt_low_remind_sw",
                l_loc(loc, "设备电量不足时提醒", "Low-battery alerts"),
                l_loc(loc, "蓝牙外设电量低于 20% 时提醒", "Alerts when Bluetooth battery drops below 20%"),
                &mut settings.bluetooth_battery_remind,
                pal,
            ) {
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
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "系统提醒", "System Alerts"), None, |ui| {
            self.body_system_alerts(ui, pal, settings, flags);
        });
    }

    pub(super) fn body_perf_monitor(
        &self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let mut show_in_bag = settings.paw_enabled_tabs.contains(&crate::config::PawTab::Perf);
            if setting_switch_row(
                ui,
                "perf_show_tab_sw",
                l_loc(loc, "在百宝袋中显示「性能」页", "Show System Perf tab in Paw Bag"),
                l_loc(
                    loc,
                    "展开后按需查看 CPU / 内存 / GPU / 温度功耗 / 网速与活跃 Top 进程",
                    "View CPU, RAM, GPU, temp/power, network speed & top processes on demand",
                ),
                &mut show_in_bag,
                pal,
            ) {
                if show_in_bag {
                    if !settings.paw_enabled_tabs.contains(&crate::config::PawTab::Perf) {
                        if let Some(tb_idx) = settings
                            .paw_enabled_tabs
                            .iter()
                            .position(|t| *t == crate::config::PawTab::Toolbox)
                        {
                            settings
                                .paw_enabled_tabs
                                .insert(tb_idx, crate::config::PawTab::Perf);
                        } else {
                            settings.paw_enabled_tabs.push(crate::config::PawTab::Perf);
                        }
                    }
                } else if settings.paw_enabled_tabs.len() > 1 {
                    settings
                        .paw_enabled_tabs
                        .retain(|t| *t != crate::config::PawTab::Perf);
                }
                settings.sanitize();
                flags.settings_changed = true;
            }
            card_divider(ui, pal);
            super::cards_paw::render_capsule_perf_metrics_picker(ui, pal, settings, flags);
            card_divider(ui, pal);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new(l_loc(loc, "CPU 多核图", "CPU Cores View"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                for mode in crate::config::PerfCoreDisplayMode::ALL {
                    let selected = settings.perf_core_display == mode;
                    if themed_chip_button(ui, perf_core_display_label(loc, mode), selected, pal)
                        .clicked()
                        && !selected
                    {
                        settings.perf_core_display = mode;
                        flags.settings_changed = true;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new(l_loc(loc, "内存/磁盘口径", "RAM/Disk Display"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                for (is_rem, label) in [
                    (false, l_loc(loc, "已用比例", "Used %")),
                    (true, l_loc(loc, "剩余空间", "Free Space")),
                ] {
                    let selected = settings.perf_show_remaining == is_rem;
                    if themed_chip_button(ui, label, selected, pal).clicked() && !selected {
                        settings.perf_show_remaining = is_rem;
                        flags.settings_changed = true;
                    }
                }
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(l_loc(loc, "累计流量", "Traffic Window"))
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                for (days, label) in [
                    (0u8, l_loc(loc, "今日", "Today")),
                    (7, l_loc(loc, "近7天", "7 Days")),
                    (30, l_loc(loc, "近30天", "30 Days")),
                ] {
                    let selected = settings.perf_traffic_period_days == days;
                    if themed_chip_button(ui, label, selected, pal).clicked() && !selected {
                        settings.perf_traffic_period_days = days;
                        flags.settings_changed = true;
                    }
                }
            });
            let stopped_probes = pawkit_core::probe_guard::ProbeGuard::global().stopped_entries();
            if !stopped_probes.is_empty() {
                card_divider(ui, pal);
                ui.horizontal(|ui| {
                    let guard_txt = if loc.is_english() {
                        format!(
                            "Probe guard paused {} faulty sensor(s)",
                            stopped_probes.len()
                        )
                    } else {
                        format!(
                            "探针自保护已暂停 {} 项异常硬件读取",
                            stopped_probes.len()
                        )
                    };
                    ui.label(
                        egui::RichText::new(guard_txt)
                            .font(sfont_w(TypeRole::Callout, Weight::Medium))
                            .color(pal.coral),
                    );
                    if ui.small_button(l_loc(loc, "全部恢复", "Resume All")).clicked() {
                        pawkit_core::probe_guard::ProbeGuard::global().reset_all_stopped();
                    }
                });
                for entry in stopped_probes.iter().take(6) {
                    ui.horizontal(|ui| {
                        let entry_txt = if loc.is_english() {
                            format!("• [{}] {} ({})", entry.domain, entry.target, entry.reason)
                        } else {
                            format!("• [{}] {}（{}）", entry.domain, entry.target, entry.reason)
                        };
                        ui.label(
                            egui::RichText::new(entry_txt)
                                .font(sfont(TypeRole::Footnote))
                                .color(pal.muted),
                        );
                        if ui.small_button(l_loc(loc, "恢复", "Resume")).clicked() {
                            pawkit_core::probe_guard::ProbeGuard::global().resume(
                                &entry.domain,
                                &entry.target,
                                &entry.method,
                            );
                        }
                    });
                }
            }
            card_divider(ui, pal);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "严格按需采样：面板收起且未选常驻指标时 0 后台轮询；温度与功耗支持零驱动读取 HWiNFO 共享内存 / LibreHardwareMonitor / NVML（双显卡笔记本休眠独显自动跳过）/ ACPI，异常探针自动熔断保护，读不到时诚实显示 --。",
                        "Strict on-demand sampling: zero background polling when collapsed without pinned metrics. Driverless temp/power via HWiNFO, LibreHardwareMonitor, NVML (skips sleeping dGPUs), and ACPI; faulty probes auto-trip and show --.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );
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
        let loc = active_locale(ui.ctx());
        let has_email = !normalize_mail_email(&settings.mail_otp.email).is_empty();
        let saved_cred = has_email && self.cached_has_mail_secret(&settings.mail_otp);
        let (badge, phase) = mail_header_badge(loc, mail, settings.mail_otp.enabled, has_email, saved_cred);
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
                        || l_loc(loc, "已配置邮箱", "Configured Mail").to_owned(),
                        |(name, domain)| {
                            format!("{}•••@{domain}", name.chars().next().unwrap_or('•'))
                        },
                    );
                    ui.label(
                        egui::RichText::new(email)
                            .font(sfont(TypeRole::Headline))
                            .color(pal.text),
                    );
                    status_pill(
                        ui,
                        mail_provider_label(loc, settings.mail_otp.provider),
                        pal.muted,
                        pal.subtle_bg,
                    );
                }
                status_pill(ui, &badge, fg, bg);
                if has_email {
                    let host = if settings.mail_otp.provider == MailProvider::Custom {
                        let (h, port) = settings.mail_otp.normalized_server_scope();
                        if h.is_empty() {
                            l_loc(loc, "未填写服务器", "No server set").to_owned()
                        } else {
                            format!("{h}:{port}")
                        }
                    } else {
                        format!("{}:993", settings.mail_otp.provider.default_host())
                    };
                    let proxy_note = if !settings.mail_otp.provider.is_domestic() {
                        if settings.mail_otp.use_windows_proxy {
                            l_loc(loc, " · 系统代理", " · System Proxy")
                        } else {
                            l_loc(loc, " · 直连", " · Direct")
                        }
                    } else {
                        ""
                    };
                    let imap_txt = if loc.is_english() {
                        format!("IMAP (TLS): {host}{proxy_note}")
                    } else {
                        format!("IMAP (TLS)：{host}{proxy_note}")
                    };
                    ui.label(
                        egui::RichText::new(imap_txt)
                            .font(sfont(TypeRole::Code))
                            .color(pal.muted),
                    );
                }
            });

            if !has_email {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(l_loc(
                            loc,
                            "连接邮箱后，小兜通过只读 IMAP 监听收件箱并自动提取验证码。",
                            "Connect your mailbox for read-only IMAP monitoring and automatic OTP extraction.",
                        ))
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
                        if editing {
                            l_loc(loc, "收起配置", "Hide Form")
                        } else {
                            l_loc(loc, "修改连接", "Edit Connection")
                        },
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
                    if themed_chip_button(
                        ui,
                        l_loc(loc, "更换 / 新增邮箱", "Change Mailbox"),
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        let fresh = MailOtpConfig {
                            enabled: settings.mail_otp.enabled,
                            poll_secs: settings.mail_otp.poll_secs,
                            ..MailOtpConfig::default()
                        };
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
                    && themed_chip_button(ui, l_loc(loc, "立即查信", "Check Now"), false, pal)
                        .clicked()
                {
                    flags.extra_commands.push(StageCommand::PollMailNow);
                }
                if saved_cred
                    && self.confirm_danger_chip(
                        ui,
                        "mail-clear-secret",
                        l_loc(loc, "清除授权码", "Clear Password"),
                        l_loc(loc, "确认清除？", "Clear?"),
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
                        egui::RichText::new(l_loc(
                            loc,
                            "先完成邮箱连接与授权码验证，才能接收验证码提醒。",
                            "Verify your mailbox and app password first to receive OTP alerts.",
                        ))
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
            let sec_unit = l_loc(loc, " 秒", " s");
            setting_control_row(
                ui,
                l_loc(loc, "查信间隔", "Check Interval"),
                l_loc(loc, "定期只读检查收件箱新邮件", "Periodically checks inbox in read-only mode"),
                pal,
                |ui| {
                    if number_stepper(
                        ui,
                        "mail_poll_secs_step",
                        &mut settings.mail_otp.poll_secs,
                        15..=300,
                        15.0,
                        sec_unit,
                        68.0,
                        pal,
                    ) {
                        flags.settings_changed = true;
                        flags.mail_changed = true;
                    }
                    for preset in [15u32, 30, 60].into_iter().rev() {
                        if themed_chip_button(
                            ui,
                            &format!("{preset}{sec_unit}"),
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
        let loc = active_locale(ui.ctx());
        let has_email = !normalize_mail_email(&settings.mail_otp.email).is_empty();
        let saved_cred = has_email && self.cached_has_mail_secret(&settings.mail_otp);
        let (badge, phase) =
            mail_header_badge(loc, mail_snap, settings.mail_otp.enabled, has_email, saved_cred);
        let (fg, bg) = match phase {
            MailConnectionPhase::Error => (pal.coral, pal.coral_soft),
            MailConnectionPhase::Connected => (pal.sage, pal.sage_soft),
            _ => (pal.muted, pal.subtle_bg),
        };
        settings_card(
            ui,
            pal,
            l_loc(loc, "邮箱验证码", "Mail OTP"),
            Some((&badge, fg, bg)),
            |ui| {
                if setting_switch_row(
                    ui,
                    "mail_otp_sw",
                    l_loc(loc, "提醒新邮件里的验证码", "Alert on verification codes"),
                    l_loc(loc, "只读邮件，提醒会遮住部分验证码", "Read-only IMAP; masks part of the code in alerts"),
                    &mut settings.mail_otp.enabled,
                    pal,
                ) {
                    flags.settings_changed = true;
                    flags.mail_changed = true;
                }
                card_divider(ui, pal);
                self.body_mail_otp(ui, pal, settings, mail_snap, flags);
            },
        );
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
        let loc = active_locale(ui.ctx());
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
                        .map(|&provider| (provider, mail_provider_label(loc, provider)))
                        .collect();
                    setting_control_row(ui, l_loc(loc, "邮箱类型", "Provider"), "", pal, |ui| {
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
                    setting_control_row(ui, l_loc(loc, "邮箱地址", "Email"), "", pal, |ui| {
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
                        l_loc(loc, "邮箱授权码", "App Password"),
                        if saved { l_loc(loc, "已保存", "Saved") } else { "" },
                        pal,
                        |ui| {
                            let label = if self.show_mail_password {
                                l_loc(loc, "隐藏", "Hide")
                            } else {
                                l_loc(loc, "显示", "Show")
                            };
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
                                        l_loc(loc, "留空使用已保存的授权码", "Leave blank to keep saved")
                                    } else {
                                        l_loc(loc, "输入客户端授权码", "Enter client app password")
                                    }),
                            );
                        },
                    );
                    egui::CollapsingHeader::new(l_loc(loc, "配置帮助", "Setup Guide"))
                        .id_salt("mail_inline_setup_guide")
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(mail_provider_setup_guide(
                                    loc,
                                    draft.config.provider,
                                ))
                                .wrap(),
                            );
                        });
                    if draft.config.provider == MailProvider::Custom
                        || !draft.config.provider.is_domestic()
                    {
                        egui::CollapsingHeader::new(l_loc(loc, "高级选项", "Advanced"))
                            .id_salt("mail_inline_advanced")
                            .default_open(draft.config.provider == MailProvider::Custom)
                            .show(ui, |ui| {
                                if draft.config.provider == MailProvider::Custom {
                                    ui.label(l_loc(
                                        loc,
                                        "收件服务器（使用加密连接）",
                                        "IMAP Server (TLS required)",
                                    ));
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
                                    setting_control_row(
                                        ui,
                                        l_loc(loc, "端口", "Port"),
                                        "",
                                        pal,
                                        |ui| {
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
                                        },
                                    );
                                }
                                if !draft.config.provider.is_domestic() {
                                    ui.checkbox(
                                        &mut draft.config.use_windows_proxy,
                                        l_loc(loc, "使用 Windows 系统代理", "Use Windows system proxy"),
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
                        ui.label(l_loc(loc, "正在测试连接…", "Testing connection…"));
                    }
                    submit_clicked = ui
                        .add_enabled_ui(!busy, |ui| {
                            settings_primary_button(
                                ui,
                                l_loc(loc, "测试并保存", "Test & Save"),
                                None,
                                pal,
                            )
                            .clicked()
                        })
                        .inner;
                    if has_existing_email {
                        cancel_clicked =
                            themed_chip_button(ui, l_loc(loc, "取消", "Cancel"), false, pal)
                                .clicked();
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
                    draft.error = Some(
                        l_loc(
                            loc,
                            "请填写邮箱提供的客户端授权码或应用专用密码。",
                            "Enter your mailbox's client authorization code or app password.",
                        )
                        .into(),
                    );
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
                            draft.error = Some(
                                l_loc(
                                    loc,
                                    "暂时无法启动连接测试，请重试。",
                                    "Could not start connection test. Please retry.",
                                )
                                .into(),
                            );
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
                                l_loc(
                                    loc,
                                    "邮箱已连接，可以接收验证码提醒",
                                    "Mailbox connected and ready for OTP alerts",
                                )
                            } else {
                                l_loc(
                                    loc,
                                    "邮箱已连接。开启验证码提醒后，可接收新邮件里的验证码。",
                                    "Mailbox connected. Enable OTP alerts to detect codes in new mail.",
                                )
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
                    draft.error = Some(
                        l_loc(
                            loc,
                            "连接测试提前结束，请重试。",
                            "Connection test ended unexpectedly. Please retry.",
                        )
                        .into(),
                    );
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
    let loc = active_locale(ui.ctx());
    let trimmed = query.trim();
    if let Some(pos) = current_pos.filter(|p| p.valid() && p.label == trimmed) {
        if !pos.region.is_empty() {
            ui.add_space(3.0);
            let region_txt = if loc.is_english() {
                format!("Region: {}", pos.region)
            } else {
                format!("已选地区：{}", pos.region)
            };
            ui.label(
                egui::RichText::new(region_txt)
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
            egui::RichText::new(l_loc(loc, "正在搜索匹配地区…", "Searching locations…"))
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
            if themed_chip_button(ui, l_loc(loc, "重试", "Retry"), false, pal).clicked() {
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
