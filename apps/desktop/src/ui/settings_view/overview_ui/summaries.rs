//! 概览紧凑控制行、模式映射辅助与全部 46 个设置项的实时动态摘要。

use super::super::directory_ui::SettingsContent;
use super::super::navigation::SettingGroup;
use super::super::widgets::{amber_tint, layout_ellipsized_line, purple_tint, RowBadge, RowIcon};
use super::super::SettingsSyncFlags;
use crate::assist::mail_otp::{MailConnectionPhase, MailProvider};
use crate::assist::{MessengerClient, PerfMetricKind};
use crate::config::{
    BuiltinSoundPreset, DesktopSkinPreset, IslandSoundConfig, IslandSoundSource, PawAnchorMode,
    PawMusicBarMode, PawPreset, PawTab, PawTopShape, PawVisibility, Personality, PetDisplayMode,
    ReminderRoute, Settings, SettingsTheme,
};
use crate::ui::i18n::{l_loc, AppLocale};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{paint_crisp_galley, sfont, SettingsPalette, TypeRole};
use eframe::egui::{self, Pos2, Sense, Vec2};

/// 概览卡片内的紧凑水平控制行（窄于 285px 时自动垂直换行；带副标题时按右侧控件真实宽度动态留足文本区，杜绝截断与水平溢出）。
pub(super) fn render_compact_card_row(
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

pub(super) fn any_system_alert_enabled(s: &Settings) -> bool {
    s.system_status_remind
        || s.ime_switch_remind
        || s.privacy_device_remind
        || s.network_status_remind
        || s.power_status_remind
        || s.audio_output_remind
        || s.usb_device_remind
        || s.display_change_remind
}

pub(super) fn set_all_system_alerts(s: &mut Settings, on: bool) {
    s.system_status_remind = on;
    s.ime_switch_remind = on;
    s.privacy_device_remind = on;
    s.network_status_remind = on;
    s.power_status_remind = on;
    s.audio_output_remind = on;
    s.usb_device_remind = on;
    s.display_change_remind = on;
}

pub(in crate::ui::settings_view) fn pet_mode_index(settings: &Settings) -> usize {
    match settings.pet_display_mode() {
        PetDisplayMode::Office => 2,
        PetDisplayMode::Docked => 3,
        _ => usize::from(settings.compact_mode),
    }
}

pub(in crate::ui::settings_view) fn apply_pet_mode_index(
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

pub(in crate::ui::settings_view) fn apply_paw_anchor_mode(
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

pub(super) fn group_row_badge(group: SettingGroup, pal: &SettingsPalette) -> Option<RowBadge> {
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
        AiSessions => RowBadge { icon: RowIcon::Bell, fg: p_fg, bg: p_bg },
        Messages => RowBadge { icon: RowIcon::Message, fg: pal.sage, bg: pal.sage_soft },
        Mail => RowBadge { icon: RowIcon::Tab(PawTab::Mail), fg: a_fg, bg: a_bg },
        Devices => RowBadge { icon: RowIcon::Tab(PawTab::Wireless), fg: pal.sapphire, bg: pal.sapphire_soft },
        SystemAlerts => RowBadge { icon: RowIcon::Bell, fg: pal.muted, bg: pal.control_bg },
        IslandSound => RowBadge { icon: RowIcon::Bell, fg: pal.sapphire, bg: pal.sapphire_soft },
        PerfMonitor => RowBadge { icon: RowIcon::Tab(PawTab::Perf), fg: pal.sapphire, bg: pal.sapphire_soft },
        _ => return None,
    })
}

pub(super) fn paw_preset_label(preset: PawPreset, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return preset.label();
    }
    match preset {
        PawPreset::SageGreen => "Sage",
        PawPreset::CreamWhite => "Cream",
        PawPreset::WarmApricot => "Apricot",
        PawPreset::HazeBlue => "Haze Blue",
        PawPreset::BeanPastePink => "Blush",
        PawPreset::Custom => "Custom",
    }
}

pub(super) fn paw_top_shape_label(shape: PawTopShape, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return shape.label();
    }
    match shape {
        PawTopShape::Capsule => "Capsule",
        PawTopShape::Notch => "Notch",
    }
}

pub(super) fn personality_label(personality: Personality, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return personality.label();
    }
    match personality {
        Personality::Gentle => "Gentle",
        Personality::Clingy => "Clingy",
        Personality::Aloof => "Aloof",
        Personality::Playful => "Playful",
    }
}

fn personality_trait_summary(personality: Personality, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return personality.trait_summary();
    }
    match personality {
        Personality::Gentle => "Calm sitting and soft naps with unhurried motion",
        Personality::Clingy => "Loves nuzzling and responds eagerly to interaction",
        Personality::Aloof => "Prefers lounging and quiet naps with occasional glances",
        Personality::Playful => "Active walks, ball play, and lively desk company",
    }
}

fn paw_anchor_label(anchor: PawAnchorMode, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return anchor.label();
    }
    match anchor {
        PawAnchorMode::BesideCat => "Beside Pet",
        PawAnchorMode::FreeStay => "Floating",
        PawAnchorMode::TopFixed => "Top Fixed",
        PawAnchorMode::Taskbar => "Taskbar",
    }
}

fn desktop_skin_label(skin: DesktopSkinPreset, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return skin.label();
    }
    match skin {
        DesktopSkinPreset::ClassicBlack => "Classic Black",
        DesktopSkinPreset::WarmPorcelain => "Warm Porcelain",
        DesktopSkinPreset::MistMica => "Mist Mica",
        DesktopSkinPreset::MochaNight => "Mocha Night",
        DesktopSkinPreset::FluidCloud => "Fluid Cloud",
        DesktopSkinPreset::SakuraMist => "Sakura Mist",
        DesktopSkinPreset::LiquidGlass => "Liquid Glass",
        DesktopSkinPreset::FollowDaylight => "Follow Daylight",
    }
}

fn settings_theme_label(theme: SettingsTheme, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return theme.label();
    }
    match theme {
        SettingsTheme::CreamLight => "Warm Light",
        SettingsTheme::MochaDark => "Mocha Dark",
        SettingsTheme::System => "Follow System",
    }
}

fn reminder_route_label(route: ReminderRoute, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return route.label();
    }
    match route {
        ReminderRoute::Recommended => "Smart Default",
        ReminderRoute::Bag => "Paw Bag Only",
        ReminderRoute::Pet => "Pet Only",
        ReminderRoute::Both => "Both",
    }
}

fn builtin_sound_label(preset: BuiltinSoundPreset, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return preset.label();
    }
    match preset {
        BuiltinSoundPreset::GentleChime => "Gentle Chime",
        BuiltinSoundPreset::TriTone => "Tri-Tone",
        BuiltinSoundPreset::WaterDrop => "Water Drop",
        BuiltinSoundPreset::GlassPing => "Glass Ping",
        BuiltinSoundPreset::WarmMarimba => "Warm Marimba",
        BuiltinSoundPreset::DingDong => "Ding-Dong",
        BuiltinSoundPreset::SoftBell => "Soft Bell",
        BuiltinSoundPreset::MusicBox => "Music Box",
    }
}

fn active_sound_label_localized(cfg: &IslandSoundConfig, locale: AppLocale) -> String {
    if !locale.is_english() {
        return cfg.active_sound_label();
    }
    match cfg.source {
        IslandSoundSource::Builtin => builtin_sound_label(cfg.builtin_preset, locale).to_owned(),
        IslandSoundSource::LocalDir => {
            if cfg.local_file.is_empty() {
                format!(
                    "{} (no local file)",
                    builtin_sound_label(cfg.builtin_preset, locale)
                )
            } else {
                cfg.local_file
                    .strip_suffix(".wav")
                    .or_else(|| cfg.local_file.strip_suffix(".WAV"))
                    .unwrap_or(&cfg.local_file)
                    .to_owned()
            }
        }
        IslandSoundSource::CustomPath => {
            if cfg.custom_wav_path.is_empty() {
                format!(
                    "{} (no path)",
                    builtin_sound_label(cfg.builtin_preset, locale)
                )
            } else {
                std::path::Path::new(&cfg.custom_wav_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Custom WAV")
                    .to_owned()
            }
        }
    }
}

fn messenger_client_label(client: MessengerClient, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return match client {
            MessengerClient::WeCom => "企微",
            other => other.name(),
        };
    }
    match client {
        MessengerClient::WeChat => "WeChat",
        MessengerClient::WeCom => "WeCom",
        MessengerClient::Feishu => "Feishu",
        MessengerClient::DingTalk => "DingTalk",
        MessengerClient::Qq => "QQ",
    }
}

fn mail_provider_label(provider: MailProvider, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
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
        MailProvider::Exmail => "Tencent Exmail",
        MailProvider::ICloud => "iCloud Mail",
        MailProvider::Gmail => "Gmail",
        MailProvider::Custom => "Custom IMAP (TLS)",
    }
}

fn mail_badge_localized(badge: &str, phase: MailConnectionPhase, locale: AppLocale) -> String {
    if !locale.is_english() {
        return badge.to_owned();
    }
    match badge.trim() {
        "已关闭" => "Off".to_owned(),
        "测试中…" => "Testing…".to_owned(),
        "待配置" => "Needs Setup".to_owned(),
        "已连接" => "Connected".to_owned(),
        "连接未通过" => "Test Failed".to_owned(),
        "认证失败" => "Auth Failed".to_owned(),
        "连接异常" => "Error".to_owned(),
        "" => match phase {
            MailConnectionPhase::Disabled => "Off",
            MailConnectionPhase::NeedsConfig => "Needs Setup",
            MailConnectionPhase::Testing => "Testing…",
            MailConnectionPhase::Connected => "Connected",
            MailConnectionPhase::Error => "Error",
        }
        .to_owned(),
        other => other.to_owned(),
    }
}

fn perf_metric_label(metric: PerfMetricKind, locale: AppLocale) -> &'static str {
    if !locale.is_english() {
        return metric.label();
    }
    match metric {
        PerfMetricKind::Cpu => "CPU",
        PerfMetricKind::Ram => "RAM",
        PerfMetricKind::Gpu => "GPU",
        PerfMetricKind::Temp => "Temp",
        PerfMetricKind::Power => "Power",
        PerfMetricKind::Net => "Net",
    }
}

/// 全部 46 个主题的实时动态摘要（不再出现「选择/调整××」这类静态废话）。
#[cfg(test)]
pub(in crate::ui::settings_view) fn live_topic_summary(
    group: SettingGroup,
    data: &SettingsContent<'_>,
) -> String {
    live_topic_summary_localized(group, data, data.settings.locale)
}

pub(in crate::ui::settings_view) fn live_topic_summary_localized(
    group: SettingGroup,
    data: &SettingsContent<'_>,
    locale: AppLocale,
) -> String {
    use SettingGroup::*;
    let s = &*data.settings;
    let en = locale.is_english();
    match group {
        Character => {
            let breed = crate::ui::settings_view::cards_pet::current_petpack_breed(s);
            if en {
                match breed {
                    "布偶猫" => "Ragdoll",
                    "橘虎斑" => "Orange Tabby",
                    "蓝猫" => "British Shorthair",
                    "柴犬" => "Shiba Inu",
                    "暹罗猫" => "Siamese",
                    "自定义角色" => "Custom Character",
                    other => other,
                }
                .to_owned()
            } else {
                breed.to_owned()
            }
        }
        Profile => {
            let mut parts = vec![if s.profile.name.trim().is_empty() {
                l_loc(locale, "未命名", "Unnamed").to_owned()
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
        PetDisplay => {
            if en {
                format!(
                    "{} · Scale {}%{}",
                    match pet_mode_index(s) {
                        0 => "Free Roam",
                        1 => "Stay Put",
                        2 => "Desk Mode",
                        _ => "Screen Edge",
                    },
                    s.stage_scale_percent(),
                    if s.topmost { " · Always on Top" } else { "" }
                )
            } else {
                format!(
                    "{} · 缩放 {}%{}",
                    match pet_mode_index(s) {
                        0 => "自由活动",
                        1 => "原地陪伴",
                        2 => "办公模式",
                        _ => "贴在屏幕边缘",
                    },
                    s.stage_scale_percent(),
                    if s.topmost { " · 置顶" } else { "" }
                )
            }
        }
        Personality => format!(
            "{} · {}",
            personality_label(s.profile.personality, locale),
            personality_trait_summary(s.profile.personality, locale)
        ),
        Actions => {
            if en {
                format!(
                    "14 actions on demand · {}",
                    if s.auto_schedule { "Auto-active" } else { "Manual only" }
                )
            } else {
                format!(
                    "14 种动作可点播 · {}",
                    if s.auto_schedule { "允许自己活动" } else { "仅手动触发" }
                )
            }
        }
        BagPosition => {
            let anchor_lbl = paw_anchor_label(s.paw_anchor_mode, locale);
            let shape_lbl = paw_top_shape_label(s.paw_top_shape, locale);
            if en {
                let anchor_desc = if s.paw_anchor_mode == PawAnchorMode::TopFixed {
                    format!("{anchor_lbl} ({shape_lbl})")
                } else {
                    anchor_lbl.to_owned()
                };
                format!(
                    "{anchor_desc} · {} · {}",
                    if s.paw_capsule_hover_expand { "Hover to expand" } else { "Click to expand" },
                    match s.paw_visibility {
                        PawVisibility::Always => "Always visible",
                        PawVisibility::NearHover => "Show on hover",
                        PawVisibility::Hidden => "Hidden",
                    }
                )
            } else {
                let anchor_desc = if s.paw_anchor_mode == PawAnchorMode::TopFixed {
                    format!("{anchor_lbl}（{shape_lbl}）")
                } else {
                    anchor_lbl.to_owned()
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
        }
        BagPages => {
            if en {
                format!(
                    "{} tools enabled · Default: {}",
                    s.effective_paw_enabled_tabs().len(),
                    s.paw_default_tab.label_for(locale)
                )
            } else {
                format!(
                    "已选 {} 个工具 · 默认打开「{}」",
                    s.effective_paw_enabled_tabs().len(),
                    s.paw_default_tab.label()
                )
            }
        }
        Capsule => {
            let on_cnt = usize::from(s.capsule_show_clock)
                + usize::from(s.capsule_show_battery)
                + usize::from(s.capsule_show_weather && s.weather_enabled)
                + usize::from(s.capsule_show_wireless)
                + usize::from(s.capsule_show_ai_quota && s.ai_quota.enabled)
                + usize::from(s.paw_music_bar_mode != PawMusicBarMode::Hidden)
                + usize::from(s.capsule_show_stock && s.stock_watch.enabled);
            if en {
                format!("{on_cnt} pinned widgets · Customize order & style")
            } else {
                format!("已开启 {on_cnt} 项常驻显示 · 可调整排序与设备样式")
            }
        }
        BagAvoidance => {
            if s.paw_top_auto_avoid {
                if en {
                    format!(
                        "On · {} · {} custom apps",
                        if s.paw_top_avoid_browsers { "Includes browsers" } else { "Excludes browsers" },
                        s.paw_top_avoid_apps.len()
                    )
                } else {
                    format!(
                        "已开启 · {} · {} 个指定应用",
                        if s.paw_top_avoid_browsers { "含常用浏览器" } else { "不含浏览器" },
                        s.paw_top_avoid_apps.len()
                    )
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 窗口覆盖时保持展开",
                    "Off · Stays expanded under overlapping windows",
                )
                .into()
            }
        }
        BagAnimation => {
            if en {
                format!(
                    "Icon hints: {} · Auto-return: {}",
                    if s.paw_treasure_bag_events { "On" } else { "Off" },
                    if s.paw_free_return_mins == 0 {
                        "Off".into()
                    } else {
                        format!("{} min", s.paw_free_return_mins)
                    }
                )
            } else {
                format!(
                    "图标提醒：{} · 自由停留回位：{}",
                    if s.paw_treasure_bag_events { "开" } else { "关" },
                    if s.paw_free_return_mins == 0 {
                        "不自动回".into()
                    } else {
                        format!("{} 分钟", s.paw_free_return_mins)
                    }
                )
            }
        }
        PawButton => {
            if en {
                format!(
                    "Current: {} ({})",
                    paw_preset_label(s.paw_preset, locale),
                    s.effective_paw_color().to_hex()
                )
            } else {
                format!(
                    "当前：{} ({})",
                    s.paw_preset.label(),
                    s.effective_paw_color().to_hex()
                )
            }
        }
        DesktopTheme => {
            if en {
                format!(
                    "Current: {}{}",
                    desktop_skin_label(s.desktop_skin, locale),
                    if s.custom_theme_pack_id.is_some() { " (Custom Pack)" } else { "" }
                )
            } else {
                format!(
                    "当前：{}{}",
                    s.desktop_skin.label(),
                    if s.custom_theme_pack_id.is_some() { "（自定义主题包）" } else { "" }
                )
            }
        }
        WindowTheme => {
            if en {
                format!(
                    "Current: {} · Applies to this window only",
                    settings_theme_label(s.settings_theme, locale)
                )
            } else {
                format!("当前：{} · 只改变这个窗口", s.settings_theme.label())
            }
        }
        Motion => {
            if s.paw_reduce_motion {
                l_loc(
                    locale,
                    "已开启 · 已减弱百宝袋与设置页过渡动画",
                    "On · Softens Paw Bag and settings transitions",
                )
            } else {
                l_loc(
                    locale,
                    "已关闭 · 正常播放顺滑过渡动画",
                    "Off · Smooth transitions enabled",
                )
            }
            .into()
        }
        ReminderRouting => {
            let custom = [
                s.reminder_routing.messages,
                s.reminder_routing.health,
                s.reminder_routing.calendar,
            ]
            .into_iter()
            .flatten()
            .count();
            let route_lbl = reminder_route_label(s.reminder_routing.default, locale);
            if en {
                if custom == 0 {
                    format!("Default: {route_lbl}")
                } else {
                    format!("Default: {route_lbl} · {custom} custom overrides")
                }
            } else if custom == 0 {
                format!("默认在「{route_lbl}」显示")
            } else {
                format!("默认「{route_lbl}」· 已单独指定 {custom} 类")
            }
        }
        IslandSound => {
            if !s.island_sound.enabled {
                l_loc(
                    locale,
                    "已关闭 · 不依赖系统通知，展开可试听与配置",
                    "Off · Independent of system notifications; expand to preview",
                )
                .into()
            } else {
                let cats = s.island_sound.categories.enabled_count();
                let sound = active_sound_label_localized(&s.island_sound, locale);
                if en {
                    format!(
                        "On · {cats} categories · {sound} {}%",
                        s.island_sound.volume_pct
                    )
                } else {
                    format!(
                        "已开启 · 已选 {cats} 类 · {sound} {}%",
                        s.island_sound.volume_pct
                    )
                }
            }
        }
        Messages => {
            if s.wechat_flash_enabled {
                let enabled_apps = s.enabled_messenger_clients();
                if enabled_apps.is_empty() {
                    l_loc(
                        locale,
                        "已开启 · 尚未勾选监听应用",
                        "On · No chat apps selected",
                    )
                    .into()
                } else {
                    let names = enabled_apps
                        .iter()
                        .map(|c| messenger_client_label(*c, locale))
                        .collect::<Vec<_>>()
                        .join("/");
                    if en {
                        let wake = if s.wechat_shortcut_enabled {
                            format!(" · Shortcut {}", s.wechat_shortcut)
                        } else if s.wechat_tray_open {
                            " · Tray wake".into()
                        } else {
                            String::new()
                        };
                        format!("On · {names}{wake}")
                    } else {
                        let wake = if s.wechat_shortcut_enabled {
                            format!(" · 快捷键 {}", s.wechat_shortcut)
                        } else if s.wechat_tray_open {
                            " · 支持托盘唤起".into()
                        } else {
                            String::new()
                        };
                        format!("已开启 · {names}{wake}")
                    }
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 不提醒聊天应用新消息",
                    "Off · Chat message alerts disabled",
                )
                .into()
            }
        }
        Mail => {
            if s.mail_otp.email.trim().is_empty() {
                l_loc(
                    locale,
                    "尚未连接邮箱 · 展开填写邮箱与授权码即可启用",
                    "Not connected · Expand to enter email & app password",
                )
                .into()
            } else if s.mail_otp.enabled {
                let prov = mail_provider_label(s.mail_otp.provider, locale);
                let badge = mail_badge_localized(&data.mail.badge_text, data.mail.phase, locale);
                if en {
                    format!("On · {prov} · {badge}")
                } else {
                    format!("已开启 · {prov} · {badge}")
                }
            } else {
                let prov = mail_provider_label(s.mail_otp.provider, locale);
                if en {
                    format!("Configured {prov} · Alerts off")
                } else {
                    format!("已配置 {prov} · 提醒已关闭")
                }
            }
        }
        Devices => {
            let conn = data.devices.iter().filter(|d| d.connected).count();
            let alerts = usize::from(s.bluetooth_connection_remind)
                + usize::from(s.bluetooth_battery_remind);
            if en {
                format!("{conn} connected · {alerts} alerts on")
            } else {
                format!("{conn} 台已连接 · {alerts} 项提醒已开启")
            }
        }
        SystemAlerts => {
            let mut on = Vec::new();
            if s.system_status_remind {
                on.push(l_loc(locale, "音量与键位", "Volume & Keys"));
            }
            if s.ime_switch_remind {
                on.push(l_loc(locale, "输入法", "IME"));
            }
            if s.privacy_device_remind {
                on.push(l_loc(locale, "麦摄隐私", "Mic/Cam"));
            }
            if s.network_status_remind {
                on.push(l_loc(locale, "网络", "Network"));
            }
            if s.power_status_remind {
                on.push(l_loc(locale, "电源", "Power"));
            }
            if s.audio_output_remind {
                on.push(l_loc(locale, "音频输出", "Audio"));
            }
            if s.usb_device_remind {
                on.push(l_loc(locale, "U盘", "USB"));
            }
            if s.display_change_remind {
                on.push(l_loc(locale, "外接屏", "Display"));
            }
            if on.is_empty() {
                l_loc(locale, "已全部关闭", "All off").into()
            } else if on.len() == 8 {
                l_loc(
                    locale,
                    "已开启全部 8 项系统感知提醒",
                    "All 8 system alerts enabled",
                )
                .into()
            } else if on.len() <= 3 {
                if en {
                    format!("On: {}", on.join(" · "))
                } else {
                    format!("已开启：{}", on.join(" · "))
                }
            } else if en {
                format!("{} enabled: {}, …", on.len(), on[..3].join(" · "))
            } else {
                format!("已开启 {} 项：{} 等", on.len(), on[..3].join(" · "))
            }
        }
        PerfMonitor => {
            if !s.perf_monitor_enabled || s.disabled_plugins.contains("perf-monitor") {
                l_loc(
                    locale,
                    "已关闭 · 零后台采样，开启后可按需查看实时系统性能",
                    "Off · Zero background sampling; enable for live stats",
                )
                .into()
            } else if s.capsule_perf_metrics.is_empty() {
                l_loc(
                    locale,
                    "已开启 · 展开「性能」页时按需采集（未固定胶囊指标）",
                    "On · Samples on demand in Perf tab (no pinned metrics)",
                )
                .into()
            } else {
                let names: Vec<&str> = s
                    .capsule_perf_metrics
                    .iter()
                    .map(|m| perf_metric_label(*m, locale))
                    .collect();
                if en {
                    format!("On · Pinned: {}", names.join(" · "))
                } else {
                    format!("已开启 · 胶囊常驻 {}", names.join(" · "))
                }
            }
        }
        OffWork => {
            if s.offwork_remind_enabled {
                if en {
                    format!("On · Daily at {}", s.offwork_time)
                } else {
                    format!("已开启 · 每天 {} 准点提醒", s.offwork_time)
                }
            } else if en {
                format!("Off · Scheduled for {}", s.offwork_time)
            } else {
                format!("已关闭 · 预设时间 {}", s.offwork_time)
            }
        }
        Water => {
            if s.water_enabled {
                if en {
                    format!(
                        "Every {}m · {} ml/cup · Goal {} cups",
                        s.water_interval_mins, s.water_cup_ml, s.water_goal_cups
                    )
                } else {
                    format!(
                        "每 {} 分钟 · 每杯 {} 毫升 · 目标 {} 杯",
                        s.water_interval_mins, s.water_cup_ml, s.water_goal_cups
                    )
                }
            } else if en {
                format!("Alerts off · {} cups today", data.daily.water_cups)
            } else {
                format!("提醒已关闭 · 今日已喝 {} 杯", data.daily.water_cups)
            }
        }
        Sedentary => {
            if s.sedentary_enabled {
                if en {
                    format!(
                        "Remind every {}m · {} stretches today",
                        s.sedentary_mins, data.daily.stretch_breaks
                    )
                } else {
                    format!(
                        "坐满 {} 分钟提醒起身 · 今日已起身 {} 次",
                        s.sedentary_mins, data.daily.stretch_breaks
                    )
                }
            } else {
                l_loc(locale, "提醒已关闭", "Alerts off").into()
            }
        }
        Focus => {
            if en {
                format!(
                    "Focus {}m · Break {}m · {}m focused today",
                    s.focus_default_mins, s.focus_break_mins, data.daily.focus_minutes
                )
            } else {
                format!(
                    "专注 {} 分钟 · 休息 {} 分钟 · 今日已专注 {} 分钟",
                    s.focus_default_mins, s.focus_break_mins, data.daily.focus_minutes
                )
            }
        }
        Lunch => {
            if s.quiet_lunch_enabled {
                if en {
                    format!(
                        "{}–{} pauses water & stretch; calendar & chat unaffected",
                        s.quiet_lunch_start, s.quiet_lunch_end
                    )
                } else {
                    format!(
                        "{}–{} 暂停喝水和久坐提醒，日程和消息照常",
                        s.quiet_lunch_start, s.quiet_lunch_end
                    )
                }
            } else if en {
                format!(
                    "Off · Window {}–{}",
                    s.quiet_lunch_start, s.quiet_lunch_end
                )
            } else {
                format!("未开启 · 预设时段 {}–{}", s.quiet_lunch_start, s.quiet_lunch_end)
            }
        }
        Today => {
            if en {
                format!(
                    "Water {}/{} · Stretch {}× · Focus {}m",
                    data.daily.water_cups,
                    s.water_goal_cups,
                    data.daily.stretch_breaks,
                    data.daily.focus_minutes
                )
            } else {
                format!(
                    "喝水 {} / {} 杯 · 起身 {} 次 · 专注 {} 分钟",
                    data.daily.water_cups,
                    s.water_goal_cups,
                    data.daily.stretch_breaks,
                    data.daily.focus_minutes
                )
            }
        }
        Care => {
            if s.care_tasks.is_empty() {
                l_loc(
                    locale,
                    "尚未添加驱虫、疫苗等周期护理提醒",
                    "No recurring pet care reminders yet",
                )
                .into()
            } else if en {
                format!("{} recurring care reminders scheduled", s.care_tasks.len())
            } else {
                format!("已安排 {} 项周期护理提醒", s.care_tasks.len())
            }
        }
        Food => {
            if s.food.enabled {
                if en {
                    format!(
                        "Restock alerts on · {}g/bag · {}g/day",
                        s.food.bag_grams, s.food.daily_grams
                    )
                } else {
                    format!(
                        "补货提醒已开启 · 每袋 {}g · 每日 {}g",
                        s.food.bag_grams, s.food.daily_grams
                    )
                }
            } else {
                l_loc(locale, "补货提醒已关闭", "Restock alerts off").into()
            }
        }
        Weather => {
            if s.weather_enabled {
                let city = if s.office_city.trim().is_empty() {
                    l_loc(locale, "自动定位", "Auto-locate")
                } else {
                    s.office_city.trim()
                };
                if en {
                    format!(
                        "On · {city}{}",
                        if s.weather_alerts_enabled { " · Severe weather alerts" } else { "" }
                    )
                } else {
                    format!(
                        "已开启 · {city}{}",
                        if s.weather_alerts_enabled { " · 恶劣天气提醒" } else { "" }
                    )
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 开启后可在百宝袋查看实时天气",
                    "Off · Enable to view live weather in Paw Bag",
                )
                .into()
            }
        }
        Todos => {
            let today_date = data.now.date_naive();
            let today = data.now.format("%Y-%m-%d").to_string();
            let today_total = data
                .daily
                .todos
                .iter()
                .filter(|t| t.scheduled_on(today_date))
                .count();
            let done = data
                .daily
                .todos
                .iter()
                .filter(|t| t.scheduled_on(today_date) && t.is_done(&today))
                .count();
            let other = data.daily.todos.len().saturating_sub(today_total);
            if en {
                if other > 0 {
                    format!("{today_total} today ({done} done) · {other} other days")
                } else {
                    format!("{today_total} todos · {done} completed today")
                }
            } else if other > 0 {
                format!("今日 {today_total} 条（已完成 {done}）· 其他日期 {other} 条")
            } else {
                format!("共 {today_total} 条待办 · 今日已完成 {done} 条")
            }
        }
        Calendar => {
            if s.calendar_enabled {
                let src = if !s.calendar_ics_url.trim().is_empty() {
                    l_loc(locale, "已配置日历订阅", "ICS subscription")
                } else if !s.calendar_local_ics_path.trim().is_empty() {
                    l_loc(locale, "已导入本地 .ics", "Local .ics file")
                } else {
                    l_loc(locale, "仅本机日程", "Local events only")
                };
                if en {
                    format!("On · {src} · Alert {}m before", s.calendar_remind_mins)
                } else {
                    format!("已开启 · {src} · 会前 {} 分钟提醒", s.calendar_remind_mins)
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 不触发会议与日程提醒",
                    "Off · Meeting and event alerts disabled",
                )
                .into()
            }
        }
        Lyrics => {
            if s.lyrics_enabled {
                if en {
                    format!(
                        "On · {} · Offset {}ms",
                        if s.lyrics_network_enabled { "Online lyrics" } else { "Local lyrics only" },
                        s.lyrics_offset_ms
                    )
                } else {
                    format!(
                        "已开启 · {} · 偏移 {}ms",
                        if s.lyrics_network_enabled { "自动联网找词" } else { "仅本地歌词" },
                        s.lyrics_offset_ms
                    )
                }
            } else {
                l_loc(locale, "已关闭", "Off").into()
            }
        }
        Shelf => {
            if en {
                format!(
                    "{} files staged · Drag and drop to stash quickly",
                    data.daily.shelf_files.len()
                )
            } else {
                format!(
                    "当前暂存 {} 个文件 · 拖放即可快速收存",
                    data.daily.shelf_files.len()
                )
            }
        }
        Clipboard => {
            let cnt = data.clip_svc.lock().items.len();
            if s.safe_clipboard_enabled {
                if en {
                    format!("Recording · {cnt} history items kept")
                } else {
                    format!("正在记录 · 已保留 {cnt} 条复制历史")
                }
            } else if en {
                format!("Paused · {cnt} items in history")
            } else {
                format!("已暂停记录 · 已有 {cnt} 条历史")
            }
        }
        Ai => {
            let ai_quota_active = crate::app::plugins::plugin_enabled_in_settings(s, "ai-quota");
            let cnt = s.ai_quota.enabled_accounts().len();
            if en {
                match (ai_quota_active, cnt > 0) {
                    (true, true) => format!("{cnt} accounts connected · Auto-refreshing usage"),
                    (true, false) => {
                        "No AI accounts connected · Supports Codex, Claude, DeepSeek, etc.".into()
                    }
                    (false, true) => format!("{cnt} accounts saved · Auto-refresh paused"),
                    (false, false) => "Off".into(),
                }
            } else {
                match (ai_quota_active, cnt > 0) {
                    (true, true) => format!("已连接 {cnt} 个账号 · 自动更新用量"),
                    (true, false) => "尚未连接 AI 账号 · 支持 Codex / Claude / DeepSeek 等".into(),
                    (false, true) => format!("已保存 {cnt} 个账号 · 自动更新已暂停"),
                    (false, false) => "已关闭".into(),
                }
            }
        }
        AiSessions => {
            let active = crate::app::plugins::plugin_enabled_in_settings(s, "ai-sessions");
            if !active {
                l_loc(
                    locale,
                    "已关闭 · 不监听本机 AI 会话完成与审批状态",
                    "Off · Not monitoring local AI session status",
                )
                .into()
            } else {
                let mut modes = Vec::new();
                if s.ai_sessions.notify_on_complete {
                    modes.push(l_loc(locale, "完成提醒", "Completion"));
                }
                if s.ai_sessions.notify_on_blocked {
                    modes.push(l_loc(locale, "审批提醒", "Approval"));
                }
                if s.ai_sessions.preview_text {
                    modes.push(l_loc(locale, "原文预览", "Preview"));
                } else if s.ai_sessions.extract_conclusion_line {
                    modes.push(l_loc(locale, "结论行", "Summary line"));
                }
                if en {
                    if modes.is_empty() {
                        "On · Monitoring local AI tools".into()
                    } else {
                        format!("On · {}", modes.join(" · "))
                    }
                } else if modes.is_empty() {
                    "监听中 · 自动识别本机 AI 工具会话".into()
                } else {
                    format!("监听中 · {}", modes.join(" · "))
                }
            }
        }
        StockWatch => {
            if s.stock_watch.enabled {
                if en {
                    format!(
                        "On · {} symbols{}",
                        s.stock_watch.watchlist.len(),
                        if s.stock_watch.pinned.is_some() { " · Pinned to capsule" } else { "" }
                    )
                } else {
                    format!(
                        "已开启 · {} 只自选{}",
                        s.stock_watch.watchlist.len(),
                        if s.stock_watch.pinned.is_some() { " · 已固定常驻标的" } else { "" }
                    )
                }
            } else {
                l_loc(locale, "已关闭", "Off").into()
            }
        }
        QuietOverview => {
            let active = usize::from(s.hide_in_fullscreen)
                + usize::from(s.quiet_lunch_enabled)
                + usize::from(s.paw_top_auto_avoid);
            let route_lbl = reminder_route_label(s.reminder_routing.default, locale);
            if en {
                format!("{active} quiet rules active · Default route: {route_lbl}")
            } else {
                format!("{active} 条少打扰规则生效中 · 默认提醒位置：{route_lbl}")
            }
        }
        Fullscreen => {
            if s.hide_in_fullscreen {
                l_loc(
                    locale,
                    "已开启 · 全屏游戏、视频或演示时暂时隐藏",
                    "On · Hides during fullscreen games, videos, or slides",
                )
            } else {
                l_loc(
                    locale,
                    "已关闭 · 全屏时保持显示",
                    "Off · Stays visible in fullscreen",
                )
            }
            .into()
        }
        Startup => {
            if data.autostart {
                l_loc(locale, "已开启 · 随 Windows 启动", "On · Launches with Windows")
            } else {
                l_loc(locale, "已关闭 · 手动启动", "Off · Manual launch")
            }
            .into()
        }
        Troubleshooting => {
            if en {
                format!(
                    "Display: {}{} · Diagnostics & local data",
                    if data.compat_running { "Compatibility" } else { "Standard" },
                    if s.oled_pixel_shift { " · OLED shift" } else { "" }
                )
            } else {
                format!(
                    "显示模式：{}{} · 诊断与本机数据",
                    if data.compat_running { "兼容模式" } else { "标准模式" },
                    if s.oled_pixel_shift { " · OLED 防烧屏" } else { "" }
                )
            }
        }
        McpControl => {
            if s.mcp_enabled {
                let cap_cnt = usize::from(s.mcp_allow_calendar_create)
                    + usize::from(s.mcp_allow_todo_add)
                    + usize::from(s.mcp_allow_todo_manage)
                    + usize::from(s.mcp_allow_notify);
                if en {
                    format!(
                        "On · 127.0.0.1:{}/mcp · {cap_cnt}/4 actions allowed",
                        s.notice_api_port
                    )
                } else {
                    format!(
                        "已开启 · 127.0.0.1:{}/mcp · 已放行 {cap_cnt}/4 项操作",
                        s.notice_api_port
                    )
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 开启后可允许 Codex 等客户端通过 MCP 写入日程/待办",
                    "Off · Enable to let Codex and MCP clients manage calendar & todos",
                )
                .into()
            }
        }
        NoticeApi => {
            if s.notice_api_enabled {
                if en {
                    format!("On · pawkit-ctl CLI & TCP API on 127.0.0.1:{}", s.notice_api_port)
                } else {
                    format!("已开启 · pawkit-ctl CLI 与本机端口 {}", s.notice_api_port)
                }
            } else {
                l_loc(
                    locale,
                    "已关闭 · 暂停 pawkit-ctl 命令行与外部脚本零 Token 推送",
                    "Off · pawkit-ctl CLI and local script notifications paused",
                )
                .into()
            }
        }
        About => {
            if en {
                format!(
                    "v{} · Updates, shortcuts & factory reset",
                    env!("CARGO_PKG_VERSION")
                )
            } else {
                format!("v{} · 检查更新、快捷操作与恢复默认", env!("CARGO_PKG_VERSION"))
            }
        }
        PluginManager => {
            let metas = crate::app::plugins::builtin_plugin_metas();
            let total = metas.len();
            let effective_disabled = crate::app::plugins::effective_disabled_plugins(s);
            let enabled_cnt = metas
                .iter()
                .filter(|m| !effective_disabled.contains(&m.id))
                .count();
            if en {
                format!("{enabled_cnt}/{total} built-ins enabled · Manage plugins & themes")
            } else {
                format!("内置能力 {enabled_cnt}/{total} 已启用 · 可管理外部插件与主题包")
            }
        }
    }
}
