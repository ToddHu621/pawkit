//! 顶部灵动胶囊宽度测算（模块化组件组合、紧凑系统 HUD、单行/到达提醒横幅）。

use super::ai_widgets::{
    ai_session_capsule_strip_width, capsule_ai_quota_rings_width, pick_capsule_ai_quota_accounts,
    resolve_ai_session_capsule_layout,
};
use super::mini_widgets::{
    active_plugin_capsule, clock_has_extended_display, measure_capsule_clock_width,
    pick_capsule_wireless_devices, resolve_capsule_stock, wireless_shows_pct,
};
use super::super::bag_events::{CompactHudTone, CompactHudVisual};
use super::super::*;
use super::{
    CapsuleExtras, CAPSULE_EDGE_INSET, COMPACT_HUD_MAX_WIDTH, COMPACT_HUD_MIN_WIDTH,
    COMPACT_VOLUME_HUD_WIDTH, NOTICE_GAP, NOTICE_ICON_WIDTH,
};
use crate::assist::ai_quota::AiProvider;
use crate::config::CapsuleWidget;
use crate::ui::theme::tfont_w;

#[allow(clippy::too_many_arguments)]
pub(super) fn compute_modular_capsule_width(
    ctx: &egui::Context,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media_playing: bool,
    lyrics_ready: bool,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    pure_capsule_mode: bool,
    s: f32,
) -> f32 {
    if pure_capsule_mode {
        if clock_has_extended_display(settings) {
            let clock_w = ctx.fonts(|fonts| measure_capsule_clock_width(fonts, now, settings, s));
            let total_w = CAPSULE_EDGE_INSET * 2.0 * s + 24.5 * s + 8.0 * s + clock_w + 4.0 * s;
            return total_w.clamp(96.0 * s, 1400.0 * s);
        }
        return (103.0 * s).clamp(96.0, 112.0);
    }
    let pomo_active = !matches!(pomo, Pomodoro::Idle);
    let weather_city = (settings.capsule_show_weather && settings.weather_enabled)
        .then(|| extras.weather.office.as_ref().or(extras.weather.home.as_ref()))
        .flatten();
    let sys_bat = settings.capsule_show_battery.then_some(extras.sys_bat).flatten();
    let ai_accounts = pick_capsule_ai_quota_accounts(settings);
    let shown_quota_providers: Vec<AiProvider> = ai_accounts.iter().map(|a| a.provider).collect();
    let ai_ring_count = ai_accounts.len();
    let ai_active = ai_ring_count > 0;
    let wireless_devs = if settings.capsule_show_wireless {
        pick_capsule_wireless_devices(extras.bt_devices, &settings.capsule_wireless_pinned, settings.capsule_wireless_only_selected)
    } else {
        Vec::new()
    };
    let plugin_cap = active_plugin_capsule(extras.plugin_capsules);
    let ai_session_layout = resolve_ai_session_capsule_layout(
        settings,
        extras.ai_sessions_snapshot,
        extras.ai_session_completed_acked,
        &shown_quota_providers,
        now.timestamp(),
    );
    let ai_session_strip = ai_session_layout.standalone.as_ref();
    let stock_pill = resolve_capsule_stock(settings, extras.stock_snapshot);
    let perf_metrics = if pure_capsule_mode {
        &[]
    } else {
        super::super::perf_tab::active_capsule_perf_metrics(settings)
    };
    let perf_snap = (!perf_metrics.is_empty()).then(|| super::super::active_perf_snapshot(ctx));
    let toolbox_pills = super::super::toolbox_tab::capsule::resolve_capsule_toolbox_pills(
        settings,
        extras.toolbox_state,
        now,
        pure_capsule_mode,
    );
    let input_lamp = super::super::active_input_lamp(ctx);
    let input_lamp_w = if settings.capsule_show_input_lamp && !pure_capsule_mode {
        if input_lamp.caps_lock {
            34.0 * s
        } else {
            21.0 * s
        }
    } else {
        0.0
    };
    let has_extra_widgets = sys_bat.is_some()
        || weather_city.is_some()
        || ai_active
        || !wireless_devs.is_empty()
        || stock_pill.is_some()
        || !perf_metrics.is_empty()
        || plugin_cap.is_some()
        || ai_session_strip.is_some()
        || !toolbox_pills.is_empty()
        || input_lamp_w > 0.0;

    let privacy = super::super::active_privacy_usage(ctx);
    let has_mic = !privacy.mic_apps.is_empty();
    let has_cam = !privacy.cam_apps.is_empty();
    let privacy_dots_w = if has_mic && has_cam {
        18.0 * s
    } else if has_mic || has_cam {
        9.0 * s
    } else {
        0.0
    };
    let privacy_extra_w = if privacy_dots_w > 0.0 {
        5.0 * s + privacy_dots_w
    } else {
        0.0
    };

    // Classic fast-path dimensions when no extra modular widgets are active
    // and Clock is enabled without extended display (preserves exact compact dimensions for existing layouts).
    if settings.capsule_show_clock && !has_extra_widgets && !clock_has_extended_display(settings) {
        if media_playing && !pomo_active {
            // 始终保留最左侧猫爪百宝袋入口（25pt + 7.5pt 间距），防止播放音乐时百宝袋丢失
            let orb_reserve = 32.5 * s;
            let music_width = if lyrics_ready {
                (365.0 * s).clamp(324.0, 410.0)
            } else {
                (250.0 * s).clamp(216.0, 296.0)
            } + orb_reserve;
            let reminder_space = if bag.items.is_empty() {
                0.0
            } else {
                notice_strip_width(bag.items.len(), s) + 6.0 * s
            };
            return music_width + reminder_space + privacy_extra_w;
        }
        if !media_playing {
            if bag.items.len() > 1 {
                let context_width = if pomo_active { 186.5 } else { 120.5 };
                return notice_strip_width(bag.items.len(), s) + context_width * s + privacy_extra_w;
            }
            if pomo_active {
                return (196.0 * s).clamp(174.0, 218.0) + privacy_extra_w;
            }
            return (103.0 * s).clamp(96.0, 112.0) + privacy_extra_w;
        }
    }

    // 百宝袋猫爪球始终常驻胶囊最左侧，任何场景（包括播放音乐与多组件并存）都不隐藏
    let show_leading_orb = true;
    let show_right_notices =
        !bag.items.is_empty() && (bag.items.len() > 1 || media_playing || has_extra_widgets);

    let mut total_w = CAPSULE_EDGE_INSET * 2.0 * s;
    let mut item_count = 0usize;
    let gap = 7.5 * s;

    if show_leading_orb {
        total_w += 25.0 * s;
        item_count += 1;
    }

    ctx.fonts(|fonts| {
        for widget in settings.effective_capsule_order() {
            let w = match widget {
                CapsuleWidget::Battery => sys_bat.map(|(pct, charging)| {
                    let ring_w = 20.6 * s;
                    if !charging && pct < 25 {
                        let tw = fonts
                            .layout_no_wrap(
                                format!("{pct}%"),
                                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                Color32::WHITE,
                            )
                            .size()
                            .x;
                        ring_w + 4.0 * s + tw
                    } else {
                        ring_w
                    }
                }),
                CapsuleWidget::Clock => settings.capsule_show_clock.then(|| {
                    let cw = measure_capsule_clock_width(fonts, now, settings, s);
                    if clock_has_extended_display(settings) {
                        cw + 2.0 * s
                    } else {
                        cw.max(42.0 * s)
                    }
                }),
                CapsuleWidget::Weather => weather_city.map(|city| {
                    let tw = fonts
                        .layout_no_wrap(
                            format!("{:.0}°", city.temp_c),
                            tfont(Surface::Capsule, TypeRole::Headline, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    18.5 * s + 2.5 * s + tw + 4.0 * s
                }),
                CapsuleWidget::AiQuota => {
                    ai_active.then_some(capsule_ai_quota_rings_width(ai_ring_count, s))
                }
                CapsuleWidget::Wireless => (!wireless_devs.is_empty()).then(|| {
                    let mut ww = 0.0_f32;
                    for (i, dev) in wireless_devs.iter().enumerate() {
                        if i > 0 {
                            ww += 5.5 * s;
                        }
                        ww += 20.5 * s;
                        if let Some(pct) =
                            wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                        {
                            let tw = fonts
                                .layout_no_wrap(
                                    format!("{pct}%"),
                                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                    Color32::WHITE,
                                )
                                .size()
                                .x;
                            ww += 2.5 * s + tw;
                        }
                    }
                    ww + 2.0 * s
                }),
                CapsuleWidget::Music => media_playing.then(|| {
                    let caption_w = if lyrics_ready { 242.0 * s } else { 126.0 * s };
                    21.5 * s + 7.0 * s + caption_w + 8.0 * s + 17.0 * s
                }),
                CapsuleWidget::Focus => pomo_active.then(|| {
                    let rem_secs = pomo.remaining_seconds().unwrap_or(0);
                    let mut mmss = format_mmss(f64::from(rem_secs));
                    if pomo.is_paused() {
                        mmss.push_str(" 已暂停");
                    }
                    let tw = fonts
                        .layout_no_wrap(
                            mmss,
                            tfont(Surface::Capsule, TypeRole::Headline, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    19.0 * s + tw + 9.0 * s
                }),
                CapsuleWidget::Stock => stock_pill.as_ref().map(|st| {
                    let name_w = fonts
                        .layout_no_wrap(
                            st.short_name.clone(),
                            tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    let pct_w = fonts
                        .layout_no_wrap(
                            st.pct_text.clone(),
                            tfont(Surface::Capsule, TypeRole::Caption, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    name_w.max(pct_w) + 8.0 * s
                }),
                CapsuleWidget::Perf => perf_snap.as_ref().map(|snap| {
                    super::super::perf_tab::measure_capsule_perf_width(fonts, perf_metrics, snap, s)
                }),
            };
            if let Some(w) = w {
                if item_count > 0 {
                    total_w += gap;
                }
                total_w += w;
                item_count += 1;
            }
        }

        if let Some((_, summary)) = plugin_cap {
            let tw = fonts
                .layout_no_wrap(
                    summary.text.trim().to_owned(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                .min(72.0 * s);
            if item_count > 0 {
                total_w += 6.0 * s;
            }
            total_w += tw + 12.0 * s;
            item_count += 1;
        }

        if let Some(strip) = ai_session_strip {
            if item_count > 0 {
                total_w += 6.0 * s;
            }
            total_w += ai_session_capsule_strip_width(strip, s);
            item_count += 1;
        }

        if !toolbox_pills.is_empty() {
            if item_count > 0 {
                total_w += if item_count == 1 && show_leading_orb {
                    8.0 * s
                } else {
                    6.0 * s
                };
            }
            total_w +=
                super::super::toolbox_tab::capsule::measure_toolbox_capsule_strip(fonts, &toolbox_pills, s);
            item_count += 1;
        }
    });

    if show_right_notices {
        if item_count > 0 {
            total_w += if item_count == 1 && show_leading_orb {
                8.0 * s
            } else {
                6.0 * s
            };
        }
        total_w += notice_strip_width(bag.items.len(), s);
    }

    if input_lamp_w > 0.0 {
        if item_count > 0 || show_right_notices {
            total_w += 5.5 * s;
        }
        total_w += input_lamp_w;
    }

    if privacy_dots_w > 0.0 {
        if item_count > 0 || show_right_notices || input_lamp_w > 0.0 {
            total_w += 5.0 * s;
        }
        total_w += privacy_dots_w;
    }

    total_w.clamp(46.0 * s, 1400.0 * s)
}

pub(super) fn compact_hud_tone_colors(
    tone: CompactHudTone,
    skin: &DesktopSkinPalette,
) -> (Color32, Color32, Option<Color32>) {
    match tone {
        CompactHudTone::Positive => {
            let accent = if skin.is_dark {
                Color32::from_rgb(0x34, 0xD3, 0x99)
            } else {
                Color32::from_rgb(0x16, 0xA3, 0x4A)
            };
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Accent => {
            let accent = skin.sapphire;
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Warning => {
            let accent = if skin.is_dark {
                Color32::from_rgb(0xFB, 0xBF, 0x24)
            } else {
                Color32::from_rgb(0xD9, 0x77, 0x06)
            };
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.15 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.34 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Alert => {
            let accent = skin.coral;
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Muted => {
            let fill = skin.segmented_well;
            let fg = ensure_contrast_over(skin.text_secondary, fill, 4.5);
            (fill, fg, None)
        }
    }
}

pub(super) fn compute_compact_hud_width(ctx: &egui::Context, hud: &CompactHudVisual, s: f32) -> f32 {
    match hud {
        CompactHudVisual::Volume { .. } => COMPACT_VOLUME_HUD_WIDTH * s,
        CompactHudVisual::Bluetooth {
            connected,
            device_name,
            battery,
        } => {
            let (name_w, right_w) = ctx.fonts(|fonts| {
                let nw = fonts
                    .layout_no_wrap(
                        device_name.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let rw = if let Some(pct) = *battery {
                    let pw = fonts
                        .layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    20.0 * s + 4.0 * s + pw
                } else {
                    let pill_txt = if *connected { "已连接" } else { "已断开" };
                    let pw = fonts
                        .layout_no_wrap(
                            pill_txt.to_owned(),
                            tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    (pw + 12.0 * s).max(40.0 * s)
                };
                (nw, rw)
            });
            (11.0 * s + 20.0 * s + 8.0 * s + name_w + 10.0 * s + right_w + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
        CompactHudVisual::Power { label, percent, .. } => {
            let (label_w, pct_w) = ctx.fonts(|fonts| {
                let lw = fonts
                    .layout_no_wrap(
                        label.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let pw = (*percent).map_or(0.0, |pct| {
                    fonts
                        .layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x
                        .max(28.0 * s)
                });
                (lw, pw)
            });
            let bar_extra = if percent.is_some() {
                8.0 * s + 42.0 * s + 7.0 * s + pct_w
            } else {
                4.0 * s
            };
            (11.0 * s + 18.0 * s + 7.0 * s + label_w + bar_extra + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
        CompactHudVisual::StatusPill { title, pill, .. } => {
            let (title_w, pill_w) = ctx.fonts(|fonts| {
                let tw = fonts
                    .layout_no_wrap(
                        title.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let pw = (fonts
                    .layout_no_wrap(
                        pill.clone(),
                        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x
                    + 12.0 * s)
                    .max(36.0 * s);
                (tw, pw)
            });
            (11.0 * s + 18.0 * s + 7.0 * s + title_w + 10.0 * s + pill_w + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
    }
}

pub(super) fn compact_notice_radius(_icon: PawBagIcon, slot_radius: f32, scale: f32) -> f32 {
    slot_radius.min(9.4 * scale)
}

pub(super) fn notice_strip_width(item_count: usize, scale: f32) -> f32 {
    if item_count == 0 {
        return 0.0;
    }
    (item_count as f32 * NOTICE_ICON_WIDTH + item_count.saturating_sub(1) as f32 * NOTICE_GAP)
        * scale
}

pub(super) fn is_compact_single_line_live_notice(notice: &PawBagPendingItem) -> bool {
    if CompactHudVisual::from_notice(notice).is_some()
        || matches!(notice.action, PawBagAction::CopyOtp(_))
    {
        return false;
    }
    if notice.is_messenger()
        || matches!(notice.action, PawBagAction::ContextAction(_))
        || notice.key.starts_with("ctx:")
    {
        return true;
    }
    let summary = notice.summary.trim();
    summary.is_empty() || summary == notice.title.as_str()
}

pub(super) fn inline_primary_action_label(
    notice: &PawBagPendingItem,
    is_live_banner: bool,
) -> Option<&str> {
    if !notice.action_label.is_empty()
        && (!is_live_banner || notice.action != PawBagAction::DismissOnly)
    {
        Some(notice.action_label.as_str())
    } else if !is_live_banner && notice.action == PawBagAction::DismissOnly {
        Some("知道了")
    } else {
        None
    }
}

pub(super) fn compute_inline_quick_notice_width_ex(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    is_live_banner: bool,
    max_w: f32,
    s: f32,
) -> f32 {
    let title = notices::inline_notice_title(notice);
    let primary_label = inline_primary_action_label(notice, is_live_banner);
    let has_primary = primary_label.is_some();
    let can_ignore = (notice.is_messenger()
        && matches!(notice.action, PawBagAction::OpenMessenger(_)))
        || (matches!(notice.action, PawBagAction::CompleteTodo(_))
            && notice.reminder_id.is_some());
    let (title_w, primary_w, snooze_w, ignore_w) = ctx.fonts(|fonts| {
        let tw = fonts
            .layout_no_wrap(
                title.into_owned(),
                tfont(Surface::Banner, TypeRole::Headline, s),
                Color32::WHITE,
            )
            .size()
            .x;
        let pw = if let Some(label) = primary_label {
            (fonts
                .layout_no_wrap(
                    label.to_string(),
                    tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 16.0 * s)
                .max(42.0 * s)
        } else {
            0.0
        };
        let sw = if can_snooze {
            (fonts
                .layout_no_wrap(
                    "稍后".to_string(),
                    tfont(Surface::Banner, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 14.0 * s)
                .max(34.0 * s)
        } else {
            0.0
        };
        let iw = if can_ignore {
            (fonts
                .layout_no_wrap(
                    "忽略".to_string(),
                    tfont(Surface::Banner, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 14.0 * s)
                .max(34.0 * s)
        } else {
            0.0
        };
        (tw, pw, sw, iw)
    });

    let left_pad = (CAPSULE_EDGE_INSET + 20.0 + 7.0) * s;
    let mid_gap = 14.0 * s;
    let right_pad = 8.0 * s;
    let mut buttons_w = 0.0_f32;
    if has_primary {
        buttons_w += primary_w;
    }
    if can_snooze {
        if buttons_w > 0.0 {
            buttons_w += 5.0 * s;
        }
        buttons_w += snooze_w;
    }
    if can_ignore {
        if buttons_w > 0.0 {
            buttons_w += 5.0 * s;
        }
        buttons_w += ignore_w;
    }
    if !has_primary && !can_snooze && !can_ignore {
        buttons_w += 18.0 * s;
    }
    (left_pad + title_w + mid_gap + buttons_w + right_pad).clamp(196.0 * s, max_w * s)
}

pub(super) fn compute_inline_quick_notice_width(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    s: f32,
) -> f32 {
    compute_inline_quick_notice_width_ex(ctx, notice, can_snooze, false, 392.0, s)
}

pub(super) fn compute_compact_live_notice_width(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    s: f32,
) -> f32 {
    let max_w = if matches!(notice.action, PawBagAction::ContextAction(_))
        || notice.key.starts_with("ctx:")
    {
        364.0
    } else {
        290.0
    };
    compute_inline_quick_notice_width_ex(ctx, notice, can_snooze, true, max_w, s)
}
