//! 概览「百宝袋主题」全宽实时桌面交互预览（云雾山脉壁纸、可拖动排序胶囊/刘海、实时桌宠与键鼠工位），
//! 直接复用 `paw_panel::top::mini_widgets` 的单一事实来源绘制与格式化基元。

use super::super::SettingsSyncFlags;
use super::theme_swatches::paint_rounded_corner_mask;
use crate::assist::ai_quota::{AiDisplayMode, AiProvider, AiQuotaStateSnapshot};
use crate::assist::bluetooth::BtDeviceKind;
use crate::assist::stock_watch::{
    DataFreshness, QuoteStatus, StockColorScheme, StockStateSnapshot, TradingSession,
    DEFAULT_INDICES,
};
use crate::assist::BtDevice;
use crate::care::WeatherPairSnapshot;
use crate::config::{
    CapsuleWidget, PawAnchorMode, PawMusicBarMode, PawTab, PawTopShape, Settings,
};
use crate::pet::jb6_book::{CroppedProp, FRAME_SIZE};
use crate::ui::island_paint;
use crate::ui::office::desk::DeskColorPreview;
use crate::ui::paw_panel::{
    ai_quota_tab::{paint_pixel_snapped_logo_tinted, quota_semantic_color},
    paint_tab_vector_icon,
    top::mini_widgets::{
        capsule_clock_date_font, capsule_clock_lunar_font, format_capsule_clock,
        paint_tiny_battery_glyph, paint_tiny_lightning, pick_capsule_wireless_devices,
        system_battery_color, truncate_capsule_stock_name, wireless_shows_pct, CapsuleClockLayout,
        CapsuleStockDirection, CapsuleStockPill,
    },
    wireless_tab,
};
use super::paint_preview_notch_shell;
use crate::ui::theme::{
    compact_clock_font, ensure_contrast_over, linear_premul, linear_scale_alpha, mix_rgb,
    paint_crisp_galley, paint_fabric_paw_cushion, paint_paw_icon, paint_top_island_shell,
    resolve_effective_desktop_skin, sfont_w, system_prefers_dark, tfont, tfont_w,
    DesktopSkinPalette, PawCushionStyle, SettingsPalette, Surface, TypeRole, Weight,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use pawkit_core::PawThemePack;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::path::Path;
use std::sync::OnceLock;

pub(in crate::ui::settings_view) struct OverviewPreviewData<'a> {
    pub now: DateTime<Local>,
    pub settings: &'a mut Settings,
    pub flags: &'a mut SettingsSyncFlags,
    pub weather: &'a WeatherPairSnapshot,
    pub devices: &'a [BtDevice],
    pub ai_quota: &'a AiQuotaStateSnapshot,
    pub stock: &'a StockStateSnapshot,
    pub theme_packs: &'a [PawThemePack],
    pub focus_secs: Option<u32>,
    pub media_playing: bool,
    pub live_scale: f32,
    pub pet_mode: usize,
    pub desk_preview: &'a mut DeskColorPreview,
}

struct DecodedCatPreview {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

struct DecodedOfficeCatPreview {
    rgba_premul: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverviewOfficeRole {
    Jinbao,
    Tabby,
    Custom,
}

fn overview_office_role(settings: &Settings) -> OverviewOfficeRole {
    let pack = settings.active_petpack_dir.trim();
    if pack.is_empty() {
        OverviewOfficeRole::Jinbao
    } else if Path::new(pack).file_stem().and_then(|n| n.to_str()) == Some("orange-tabby-real-walk")
        || (settings.profile.name == "橘虎斑" && settings.profile.breed == "实拍步态短毛猫")
    {
        OverviewOfficeRole::Tabby
    } else {
        OverviewOfficeRole::Custom
    }
}

fn embedded_cat_preview() -> Option<&'static DecodedCatPreview> {
    static CAT: OnceLock<Option<DecodedCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../../resources/keys/frontsit-00.webp");
        let img = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (width, height) = img.dimensions();
        Some(DecodedCatPreview {
            rgba: img.into_raw(),
            width,
            height,
        })
    })
    .as_ref()
}

fn embedded_office_jinbao_preview() -> Option<&'static DecodedOfficeCatPreview> {
    static CAT: OnceLock<Option<DecodedOfficeCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../../resources/office-poses/jinbao-office-upright.png");
        let img = image::load_from_memory(bytes).ok()?.into_rgba8();
        let art = CroppedProp::from_rgba(img);
        Some(DecodedOfficeCatPreview {
            rgba_premul: art.rgba_premul,
        })
    })
    .as_ref()
}

fn embedded_office_tabby_preview() -> Option<&'static DecodedOfficeCatPreview> {
    static CAT: OnceLock<Option<DecodedOfficeCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../../resources/office-poses/tabby-office-bow-strip.png");
        let strip = image::load_from_memory(bytes).ok()?.into_rgba8();
        let tile = FRAME_SIZE as u32;
        if strip.width() < tile || strip.height() < tile {
            return None;
        }
        let first = image::imageops::crop_imm(&strip, 0, 0, tile, tile).to_image();
        let art = CroppedProp::from_rgba(first);
        Some(DecodedOfficeCatPreview {
            rgba_premul: art.rgba_premul,
        })
    })
    .as_ref()
}

fn overview_cat_preview_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let published_id = egui::Id::new("pawkit_settings_cat_preview");
    if let Some(handle) = ctx.data(|d| {
        d.get_temp::<egui::TextureHandle>(published_id).or_else(|| {
            d.get_temp::<Option<egui::TextureHandle>>(published_id).flatten()
        })
    }) {
        return Some(handle);
    }

    let cache_id = egui::Id::new("pawkit_overview_cat_embedded_tex");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
        return cached;
    }

    let loaded = embedded_cat_preview().map(|d| {
        let color_img = egui::ColorImage::from_rgba_unmultiplied(
            [d.width as usize, d.height as usize],
            &d.rgba,
        );
        ctx.load_texture(
            "pawkit-overview-cat-embedded",
            color_img,
            egui::TextureOptions::LINEAR,
        )
    });

    ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
    loaded
}

fn overview_office_cat_texture(
    ctx: &egui::Context,
    role: OverviewOfficeRole,
) -> Option<egui::TextureHandle> {
    match role {
        OverviewOfficeRole::Jinbao => {
            let cache_id = egui::Id::new("pawkit_overview_office_jinbao_tex");
            if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
                return cached;
            }
            let loaded = embedded_office_jinbao_preview().map(|d| {
                let color_img = egui::ColorImage::from_rgba_premultiplied(
                    [FRAME_SIZE, FRAME_SIZE],
                    &d.rgba_premul,
                );
                ctx.load_texture(
                    "pawkit-overview-office-jinbao",
                    color_img,
                    egui::TextureOptions::LINEAR,
                )
            });
            ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
            loaded
        }
        OverviewOfficeRole::Tabby => {
            let cache_id = egui::Id::new("pawkit_overview_office_tabby_tex");
            if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
                return cached;
            }
            let loaded = embedded_office_tabby_preview().map(|d| {
                let color_img = egui::ColorImage::from_rgba_premultiplied(
                    [FRAME_SIZE, FRAME_SIZE],
                    &d.rgba_premul,
                );
                ctx.load_texture(
                    "pawkit-overview-office-tabby",
                    color_img,
                    egui::TextureOptions::LINEAR,
                )
            });
            ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
            loaded
        }
        OverviewOfficeRole::Custom => overview_cat_preview_texture(ctx),
    }
}

#[derive(Clone, Copy)]
struct PreviewWeatherModel {
    wmo_code: u32,
    temp_c: f32,
    is_day: bool,
}

#[derive(Clone, Copy)]
struct PreviewAiRingModel {
    frac: f32,
    arc_col: Color32,
    provider: AiProvider,
    critical_low: bool,
}

struct PreviewStockModel {
    short_name: String,
    pct_text: String,
    dir: CapsuleStockDirection,
    color_scheme: StockColorScheme,
    is_stale_or_closed: bool,
}

impl PreviewStockModel {
    fn pct_color(&self, skin: &DesktopSkinPalette) -> Color32 {
        CapsuleStockPill::pct_color_for(self.dir, self.color_scheme, skin)
    }
}

pub(in crate::ui::settings_view) fn capsule_widget_preview_active(widget: CapsuleWidget, settings: &Settings) -> bool {
    match widget {
        CapsuleWidget::Battery => settings.capsule_show_battery,
        CapsuleWidget::Clock => settings.capsule_show_clock,
        CapsuleWidget::Weather => settings.capsule_show_weather && settings.weather_enabled,
        CapsuleWidget::AiQuota => settings.capsule_show_ai_quota && settings.ai_quota.enabled,
        CapsuleWidget::Wireless => settings.capsule_show_wireless,
        CapsuleWidget::Music => settings.paw_music_bar_mode != PawMusicBarMode::Hidden,
        CapsuleWidget::Focus => true,
        CapsuleWidget::Stock => {
            settings.capsule_show_stock
                && settings.stock_watch.enabled
                && settings.stock_watch.pinned.is_some()
        }
        CapsuleWidget::Perf => {
            settings.perf_monitor_enabled
                && !settings.disabled_plugins.contains("perf-monitor")
                && !settings.capsule_perf_metrics.is_empty()
        }
    }
}

fn preview_widget_caption(widget: CapsuleWidget) -> &'static str {
    match widget {
        CapsuleWidget::Battery => "本机电量",
        CapsuleWidget::Clock => "时间",
        CapsuleWidget::Weather => "天气",
        CapsuleWidget::AiQuota => "AI 额度",
        CapsuleWidget::Wireless => "无线电量",
        CapsuleWidget::Music => "音乐",
        CapsuleWidget::Focus => "专注",
        CapsuleWidget::Stock => "今日行情",
        CapsuleWidget::Perf => "系统性能",
    }
}

struct PreviewCapsuleModel<'a> {
    widgets: Vec<CapsuleWidget>,
    sys_bat: (u8, bool),
    clock: CapsuleClockLayout,
    weather: PreviewWeatherModel,
    ai_rings: Vec<PreviewAiRingModel>,
    wireless: Vec<&'a BtDevice>,
    stock: PreviewStockModel,
    focus_secs: u32,
    media_playing: bool,
}

#[derive(Clone, Copy)]
struct PreviewSlotLayout {
    widget: CapsuleWidget,
    slot_rect: Rect,
    visual_w: f32,
}

fn build_preview_capsule_model<'a>(
    ctx: &egui::Context,
    data: &'a OverviewPreviewData<'a>,
    skin: &DesktopSkinPalette,
) -> PreviewCapsuleModel<'a> {
    let s = &*data.settings;
    let sys_bat = crate::ui::paw_panel::active_system_battery(ctx).unwrap_or((82, true));
    let clock = format_capsule_clock(data.now, s);
    let weather = data
        .weather
        .office
        .as_ref()
        .or(data.weather.home.as_ref())
        .map(|city| {
            let is_day = city.is_day.unwrap_or_else(|| {
                city.effective_sun_times(data.now)
                    .progress(data.now.timestamp())
                    .is_some()
            });
            PreviewWeatherModel {
                wmo_code: city.wmo_code,
                temp_c: city.temp_c,
                is_day,
            }
        })
        .unwrap_or(PreviewWeatherModel {
            wmo_code: 1,
            temp_c: 24.0,
            is_day: true,
        });
    let ai_rings = {
        const MAX_PREVIEW_AI_RINGS: usize = 4;
        let enabled = s.ai_quota.enabled_accounts();
        let mut picked: Vec<&crate::assist::ai_quota::AiAccount> = enabled
            .iter()
            .copied()
            .take(MAX_PREVIEW_AI_RINGS)
            .collect();
        if enabled.len() > MAX_PREVIEW_AI_RINGS
            && !s.ai_quota.selected_account_id.is_empty()
            && !picked.iter().any(|a| a.id == s.ai_quota.selected_account_id)
        {
            if let Some(selected) = enabled
                .iter()
                .copied()
                .find(|a| a.id == s.ai_quota.selected_account_id)
            {
                if let Some(last) = picked.last_mut() {
                    *last = selected;
                }
            }
        }
        let mut rings: Vec<PreviewAiRingModel> = picked
            .into_iter()
            .map(|acc| {
                let live_rem = data
                    .ai_quota
                    .statuses
                    .get(&acc.id)
                    .and_then(|st| st.snapshot())
                    .and_then(|snap| {
                        snap.selected_remaining_pct(
                            acc.target_balance,
                            Some(acc.selected_window_label.as_str()),
                        )
                    })
                    .map(|p| p.clamp(0.0, 100.0));
                if let Some(rem_pct) = live_rem {
                    let used_pct = (100.0 - rem_pct).clamp(0.0, 100.0);
                    let frac = match s.ai_quota.display_mode {
                        AiDisplayMode::Remaining => rem_pct / 100.0,
                        AiDisplayMode::Used => used_pct / 100.0,
                    }
                    .clamp(0.0, 1.0);
                    PreviewAiRingModel {
                        frac,
                        arc_col: quota_semantic_color(used_pct, acc.effective_rgb(), skin),
                        provider: acc.provider,
                        critical_low: rem_pct <= 10.0 || used_pct >= 90.0,
                    }
                } else {
                    let rgb = acc.effective_rgb();
                    PreviewAiRingModel {
                        frac: 0.76,
                        arc_col: ensure_contrast_over(
                            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                            skin.surface,
                            3.0,
                        ),
                        provider: acc.provider,
                        critical_low: false,
                    }
                }
            })
            .collect();
        if rings.is_empty() {
            let provider = AiProvider::Codex;
            let rgb = provider.brand_rgb();
            rings.push(PreviewAiRingModel {
                frac: 0.76,
                arc_col: ensure_contrast_over(
                    Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    skin.surface,
                    3.0,
                ),
                provider,
                critical_low: false,
            });
        }
        rings
    };
    let wireless = pick_capsule_wireless_devices(
        data.devices,
        &s.capsule_wireless_pinned,
        s.capsule_wireless_only_selected,
    );
    let stock = if let Some(id) = s.stock_watch.pinned.as_ref() {
        let quote = data.stock.quotes.get(id);
        let raw_name = quote
            .map(|q| q.name.trim())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                DEFAULT_INDICES
                    .iter()
                    .find(|(m, c, _)| *m == id.market && *c == id.code)
                    .map(|(_, _, name)| *name)
            })
            .or_else(|| id.known_name_hint())
            .unwrap_or(id.code.as_str());
        let short_name = truncate_capsule_stock_name(raw_name, 8);
        if quote.is_some_and(|q| q.status == QuoteStatus::Suspended) {
            PreviewStockModel {
                short_name,
                pct_text: "停牌".to_string(),
                dir: CapsuleStockDirection::Flat,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed: true,
            }
        } else if let Some(p) = quote.and_then(|q| q.pct_change).filter(|p| p.is_finite()) {
            let (pct_text, dir) = if p > 0.0005 {
                (format!("+{p:.2}%"), CapsuleStockDirection::Up)
            } else if p < -0.0005 {
                (format!("{p:.2}%"), CapsuleStockDirection::Down)
            } else {
                ("0.00%".to_string(), CapsuleStockDirection::Flat)
            };
            let is_stale_or_closed = quote.is_none_or(|q| {
                q.freshness != DataFreshness::Live
                    || matches!(
                        q.session,
                        TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
                    )
            });
            PreviewStockModel {
                short_name,
                pct_text,
                dir,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed,
            }
        } else {
            PreviewStockModel {
                short_name,
                pct_text: "+1.25%".to_string(),
                dir: CapsuleStockDirection::Up,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed: false,
            }
        }
    } else {
        PreviewStockModel {
            short_name: "上证".to_string(),
            pct_text: "+1.25%".to_string(),
            dir: CapsuleStockDirection::Up,
            color_scheme: s.stock_watch.color_scheme,
            is_stale_or_closed: false,
        }
    };
    let media_playing = data.media_playing && s.paw_music_bar_mode != PawMusicBarMode::Hidden;
    let widgets = s.effective_capsule_order();
    PreviewCapsuleModel {
        widgets,
        sys_bat,
        clock,
        weather,
        ai_rings,
        wireless,
        stock,
        focus_secs: data.focus_secs.unwrap_or(25 * 60),
        media_playing,
    }
}

fn measure_preview_clock(
    painter: &egui::Painter,
    clock: &CapsuleClockLayout,
    settings: &Settings,
    s: f32,
) -> (f32, f32) {
    let time_w = painter
        .layout_no_wrap(
            clock.time_str.clone(),
            compact_clock_font(s),
            Color32::WHITE,
        )
        .size()
        .x;
    let time_slot = time_w.max(if settings.capsule_clock_show_seconds {
        56.0 * s
    } else {
        36.0 * s
    });
    if !clock.has_side_block {
        return (time_slot, time_slot);
    }
    let date_w = clock.date_line.as_ref().map_or(0.0_f32, |line| {
        painter
            .layout_no_wrap(
                line.clone(),
                capsule_clock_date_font(s),
                Color32::WHITE,
            )
            .size()
            .x
    });
    let lunar_w = clock.lunar_line.as_ref().map_or(0.0_f32, |line| {
        painter
            .layout_no_wrap(
                line.clone(),
                capsule_clock_lunar_font(s),
                Color32::WHITE,
            )
            .size()
            .x
    });
    let total_w = time_slot + 5.5 * s + 1.0 + 5.5 * s + date_w.max(lunar_w);
    (time_slot, total_w)
}

fn measure_preview_widget_width(
    painter: &egui::Painter,
    model: &PreviewCapsuleModel<'_>,
    settings: &Settings,
    widget: CapsuleWidget,
    s: f32,
) -> f32 {
    let ring_d = 19.6 * s;
    match widget {
        CapsuleWidget::Battery => {
            let (pct, charging) = model.sys_bat;
            if !charging && pct < 25 {
                let g = painter.layout_no_wrap(
                    format!("{pct}%"),
                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                    Color32::WHITE,
                );
                ring_d + 3.0 * s + g.size().x + 2.0 * s
            } else {
                ring_d + 1.0 * s
            }
        }
        CapsuleWidget::Clock => measure_preview_clock(painter, &model.clock, settings, s).1,
        CapsuleWidget::Weather => {
            let g = painter.layout_no_wrap(
                format!("{:.0}°", model.weather.temp_c),
                tfont(Surface::Capsule, TypeRole::Headline, s),
                Color32::WHITE,
            );
            18.5 * s + 2.5 * s + g.size().x + 2.0 * s
        }
        CapsuleWidget::AiQuota => {
            let cnt = model.ai_rings.len().max(1);
            cnt as f32 * 22.0 * s + cnt.saturating_sub(1) as f32 * 4.5 * s
        }
        CapsuleWidget::Wireless => {
            if model.wireless.is_empty() {
                let mut total = ring_d + 0.5 * s;
                if !settings.capsule_wireless_ring_only {
                    let g = painter.layout_no_wrap(
                        "85%".to_owned(),
                        tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                        Color32::WHITE,
                    );
                    total += 2.5 * s + g.size().x;
                }
                return total + 1.0 * s;
            }
            let mut total = 0.0_f32;
            for (i, dev) in model.wireless.iter().enumerate() {
                if i > 0 {
                    total += 5.0 * s;
                }
                total += ring_d + 0.5 * s;
                if let Some(pct) =
                    wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                {
                    let g = painter.layout_no_wrap(
                        format!("{pct}%"),
                        tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                        Color32::WHITE,
                    );
                    total += 2.5 * s + g.size().x;
                }
            }
            total + 1.0 * s
        }
        CapsuleWidget::Stock => {
            let name_w = painter
                .layout_no_wrap(
                    model.stock.short_name.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            let pct_w = painter
                .layout_no_wrap(
                    model.stock.pct_text.clone(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            name_w.max(pct_w) + 6.0 * s
        }
        CapsuleWidget::Perf => {
            let g = painter.layout_no_wrap(
                "CPU 24%".to_owned(),
                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                Color32::WHITE,
            );
            g.size().x + 6.0 * s
        }
        CapsuleWidget::Focus => {
            let rem = model.focus_secs;
            let mmss = format!("{:02}:{:02}", rem / 60, rem % 60);
            let g = painter.layout_no_wrap(
                mmss,
                tfont(Surface::Capsule, TypeRole::Caption, s),
                Color32::WHITE,
            );
            13.0 * s + g.size().x + 8.0 * s
        }
        CapsuleWidget::Music => 32.5 * s,
    }
}

/// 概览「百宝袋主题」全宽实时交互大屏（Hero Stage）：
/// - 柔和无断层云雾群山壁纸 + 全量 8 项带居中标签的可拖动顶部胶囊/刘海（实时数据优先，空闲态自动采用适配主题皮肤的示例态）
/// - 宽裕右下角实时桌宠与办公键鼠桌面，随「桌宠大小」「陪伴方式」「百宝袋位置」「键鼠配色」实时联动。
pub(in crate::ui::settings_view) fn render_overview_desktop_preview(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    data: OverviewPreviewData<'_>,
    desired_size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(desired_size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let now = data.now;
    let minute = (now.hour() * 60 + now.minute()) as u16;
    let sys_dark = system_prefers_dark(ui.ctx());
    let mut skin = data
        .settings
        .custom_theme_pack_id
        .as_deref()
        .and_then(|id| data.theme_packs.iter().find(|p| p.id == id))
        .map(|pack| {
            let mut pal = DesktopSkinPalette::from_theme_pack(pack);
            pal.apply_user_surface_overrides(
                data.settings.desktop_skin_opacity_pct,
                data.settings.desktop_skin_blur_override,
            );
            pal
        })
        .unwrap_or_else(|| resolve_effective_desktop_skin(ui.ctx(), data.settings, minute, sys_dark));
    skin.uses_backdrop_blur = false;

    let clip_rect = rect.intersect(ui.clip_rect());
    let p = ui.painter().with_clip_rect(clip_rect);

    // 1. 轻雾远山天空垂直渐变背景（无硬边光斑，保证液态玻璃/晴雪磨砂/深色皮肤皆层次清晰）
    paint_misty_mountain_wallpaper(&p, rect);

    let ppp = ui.ctx().pixels_per_point();
    let paw_style = PawCushionStyle::from_paw_color(data.settings.effective_paw_color());
    let floor_y = if data.settings.paw_anchor_mode == PawAnchorMode::Taskbar {
        rect.bottom() - 24.0
    } else {
        rect.bottom()
    };

    if data.settings.capsule_show_clock && data.settings.capsule_clock_show_seconds {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    // 2. 顶部百宝袋（固定顶部：悬浮胶囊态 / 贴顶凹肩刘海态，全量 8 项可见、带居中说明标签并支持直接拖动排序）
    let mut top_cap_bottom = rect.top() + 10.0;
    let mut reorder_swap: Option<(CapsuleWidget, CapsuleWidget)> = None;
    if data.settings.paw_anchor_mode == PawAnchorMode::TopFixed {
        let model = build_preview_capsule_model(ui.ctx(), &data, &skin);
        let is_notch = data.settings.paw_top_shape == PawTopShape::Notch;
        let base_s = 0.94_f32;
        let max_cap_w = (rect.width() - if is_notch { 26.0 } else { 18.0 }).max(120.0);
        let caption_font = sfont_w(TypeRole::Axis, Weight::Regular);
        let caption_ws: Vec<f32> = model
            .widgets
            .iter()
            .map(|&w| {
                p.layout_no_wrap(
                    preview_widget_caption(w).to_owned(),
                    caption_font.clone(),
                    Color32::WHITE,
                )
                .size()
                .x
            })
            .collect();

        let raw_edge_inset = 8.0 * base_s;
        let raw_orb_sz = 23.5 * base_s;
        let raw_lead_gap = 7.0 * base_s;
        let raw_gap = 6.5 * base_s;
        let raw_slot_sum: f32 = model
            .widgets
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                let vw = measure_preview_widget_width(&p, &model, data.settings, w, base_s);
                vw.max(caption_ws[i] + 4.0)
            })
            .sum();
        let raw_total = raw_edge_inset * 2.0
            + raw_orb_sz
            + raw_lead_gap
            + raw_slot_sum
            + raw_gap * model.widgets.len().saturating_sub(1) as f32;
        let fit_scale = (max_cap_w / raw_total.max(1.0)).min(1.0);
        let cap_s = (base_s * fit_scale).clamp(0.56, base_s);

        let edge_inset = 8.0 * cap_s;
        let cap_h = (37.5 * cap_s).clamp(28.0, 36.0);
        let orb_draw_sz = (23.5 * cap_s).min(cap_h - 4.0 * cap_s).max(14.0);
        let lead_gap = 7.0 * cap_s;
        let mut gap = 6.5 * cap_s;
        let visual_ws: Vec<f32> = model
            .widgets
            .iter()
            .map(|&w| measure_preview_widget_width(&p, &model, data.settings, w, cap_s))
            .collect();
        let mut slot_ws: Vec<f32> = visual_ws
            .iter()
            .enumerate()
            .map(|(i, &vw)| vw.max(caption_ws[i] + 4.0))
            .collect();
        let slots_plus_gaps =
            slot_ws.iter().sum::<f32>() + gap * model.widgets.len().saturating_sub(1) as f32;
        let avail_slots_w = (max_cap_w - edge_inset * 2.0 - orb_draw_sz - lead_gap).max(60.0);
        if slots_plus_gaps > avail_slots_w && slots_plus_gaps > 1.0 {
            let shrink = (avail_slots_w / slots_plus_gaps).clamp(0.45, 1.0);
            for sw in &mut slot_ws {
                *sw *= shrink;
            }
            gap *= shrink;
        }
        let cap_w = (edge_inset * 2.0
            + orb_draw_sz
            + lead_gap
            + slot_ws.iter().sum::<f32>()
            + gap * model.widgets.len().saturating_sub(1) as f32)
            .clamp(96.0, max_cap_w);
        let cap = if is_notch {
            Rect::from_min_size(
                Pos2::new(rect.center().x - cap_w * 0.5, rect.top()),
                Vec2::new(cap_w, cap_h + 1.0),
            )
        } else {
            Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + 8.5 + cap_h * 0.5),
                Vec2::new(cap_w, cap_h),
            )
        };
        top_cap_bottom = cap.bottom() + 20.0;

        if is_notch {
            let notch_ratio = (cap_s / base_s).clamp(0.70, 1.0);
            paint_preview_notch_shell(
                &p,
                cap,
                8.0 * notch_ratio,
                11.5 * notch_ratio,
                &skin,
                ppp,
            );
        } else if skin.is_fluid_cloud {
            let mut fc = crate::ui::island_paint::FluidCloud::new();
            fc.set_opacity_override(
                (skin.custom_opacity || !skin.uses_backdrop_blur)
                    .then(|| f32::from(skin.surface_glass.a()) / 255.0),
            );
            p.add(fc.build_shaded_shell_mesh(cap, cap_h * 0.5, 0.0, 1.0, ppp));
        } else {
            paint_top_island_shell(
                &p,
                cap,
                cap_h * 0.5,
                &skin,
                (cap_s / base_s).clamp(0.78, 1.0),
                1.0,
            );
        }

        let slot_h = (cap.height() - 4.0).max(16.0);
        let slot_top = cap.center().y - slot_h * 0.5;
        let mut cur_x = cap.left() + edge_inset + orb_draw_sz + lead_gap;
        let mut slots: Vec<PreviewSlotLayout> = Vec::with_capacity(model.widgets.len());
        for (idx, &widget) in model.widgets.iter().enumerate() {
            if idx > 0 {
                cur_x += gap;
            }
            let sw = slot_ws[idx];
            slots.push(PreviewSlotLayout {
                widget,
                slot_rect: Rect::from_min_size(Pos2::new(cur_x, slot_top), Vec2::new(sw, slot_h)),
                visual_w: visual_ws[idx],
            });
            cur_x += sw;
        }

        let drag_id = egui::Id::new("pawkit_overview_preview_cap_drag");
        let mut dragging: Option<CapsuleWidget> = ui
            .ctx()
            .data(|d| d.get_temp::<Option<CapsuleWidget>>(drag_id))
            .flatten();
        if !ui.input(|i| i.pointer.any_down()) {
            dragging = None;
        }

        let mut hovered_widget: Option<CapsuleWidget> = None;
        let pad_hit_x = (gap * 0.4).min(2.0);
        if slots.len() >= 2 {
            for slot in &slots {
                let hit = Rect::from_min_max(
                    Pos2::new(slot.slot_rect.left() - pad_hit_x, cap.top()),
                    Pos2::new(slot.slot_rect.right() + pad_hit_x, cap.bottom() + 18.0),
                )
                .intersect(rect);
                let resp = ui.interact(
                    hit,
                    ui.make_persistent_id(("ov_preview_cap_slot", slot.widget)),
                    Sense::drag(),
                );
                if resp.drag_started() || (resp.dragged() && dragging.is_none()) {
                    dragging = Some(slot.widget);
                }
                if resp.hovered() {
                    hovered_widget = Some(slot.widget);
                }
                let is_dragged = dragging == Some(slot.widget);
                resp.on_hover_cursor(if is_dragged {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
            if let Some(drag_w) = dragging {
                if let Some(ptr) = ui.input(|i| i.pointer.interact_pos()) {
                    let target_idx = if ptr.x <= slots[0].slot_rect.center().x {
                        0
                    } else if ptr.x >= slots[slots.len() - 1].slot_rect.center().x {
                        slots.len() - 1
                    } else {
                        slots
                            .iter()
                            .enumerate()
                            .min_by(|(_, a), (_, b)| {
                                (a.slot_rect.center().x - ptr.x)
                                    .abs()
                                    .total_cmp(&(b.slot_rect.center().x - ptr.x).abs())
                            })
                            .map(|(i, _)| i)
                            .unwrap_or(0)
                    };
                    let target_w = slots[target_idx].widget;
                    if target_w != drag_w {
                        reorder_swap = Some((drag_w, target_w));
                    }
                }
            }
        } else {
            dragging = None;
        }
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));

        // 高亮当前悬停或正在拖动的预览项目槽位（置于图标与文字底层，视觉干净利落）
        for slot in &slots {
            let is_dragged = dragging == Some(slot.widget);
            let is_hov = dragging.is_none() && hovered_widget == Some(slot.widget);
            if is_dragged {
                let hi = slot
                    .slot_rect
                    .expand2(Vec2::new(2.0, 0.5))
                    .intersect(cap.shrink(1.0));
                p.rect_filled(hi, 6.5, linear_premul(pal.caramel, 0.24));
                p.rect_stroke(hi, 6.5, Stroke::new(1.2_f32, pal.caramel), StrokeKind::Inside);
            } else if is_hov {
                let hi = slot
                    .slot_rect
                    .expand2(Vec2::new(1.5, 0.0))
                    .intersect(cap.shrink(1.0));
                p.rect_filled(
                    hi,
                    6.0,
                    linear_premul(skin.text_primary, if skin.is_dark { 0.14 } else { 0.08 }),
                );
            }
        }

        paint_overview_island_contents(
            &p,
            ui.ctx(),
            cap,
            &model,
            &slots,
            dragging,
            data.settings,
            &paw_style,
            &skin,
            cap_s,
        );

        // 顶部胶囊下方逐项居中说明标签（云雾天幕高对比保底 + 悬停/拖动柔光胶囊高亮）
        let sky_ref = Color32::from_rgb(195, 212, 212);
        let active_lbl_col = ensure_contrast_over(Color32::from_rgb(24, 42, 38), sky_ref, 4.5);
        let muted_lbl_col = linear_scale_alpha(
            ensure_contrast_over(Color32::from_rgb(44, 66, 62), sky_ref, 4.5),
            0.58,
        );
        let drag_pill_base = Color32::from_rgb(24, 56, 44);
        let drag_lbl_col =
            ensure_contrast_over(Color32::from_rgb(246, 252, 249), drag_pill_base, 4.5);
        let hov_lbl_col =
            ensure_contrast_over(pal.caramel, Color32::from_rgb(236, 244, 242), 4.5);
        let lbl_y = cap.bottom() + 4.5;

        for slot in &slots {
            let is_dragged = dragging == Some(slot.widget);
            let is_hov = dragging.is_none() && hovered_widget == Some(slot.widget);
            let active = capsule_widget_preview_active(slot.widget, data.settings);
            let lbl_col = if is_dragged {
                drag_lbl_col
            } else if is_hov {
                hov_lbl_col
            } else if active {
                active_lbl_col
            } else {
                muted_lbl_col
            };
            let lbl_font = sfont_w(
                TypeRole::Axis,
                if is_dragged || is_hov {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
            );
            let lbl_g = p.layout_no_wrap(
                preview_widget_caption(slot.widget).to_owned(),
                lbl_font,
                lbl_col,
            );
            let lbl_w = lbl_g.size().x;
            let lbl_h = lbl_g.size().y;
            let min_x = rect.left() + 6.0;
            let max_x = (rect.right() - 6.0 - lbl_w).max(min_x);
            let clamped_x = (slot.slot_rect.center().x - lbl_w * 0.5).clamp(min_x, max_x);

            if is_dragged || is_hov {
                let pill_r = Rect::from_min_size(
                    Pos2::new(clamped_x - 4.5, lbl_y - 1.5),
                    Vec2::new(lbl_w + 9.0, lbl_h + 3.0),
                )
                .intersect(rect.shrink2(Vec2::new(3.0, 0.0)));
                let pill_fill = if is_dragged {
                    linear_premul(drag_pill_base, 0.84)
                } else {
                    linear_premul(Color32::from_rgb(252, 254, 253), 0.72)
                };
                p.rect_filled(pill_r, pill_r.height() * 0.5, pill_fill);
            }
            paint_crisp_galley(&p, Pos2::new(clamped_x, lbl_y), lbl_g, lbl_col);
        }
    } else if matches!(
        data.settings.paw_anchor_mode,
        PawAnchorMode::BesideCat | PawAnchorMode::FreeStay
    ) {
        top_cap_bottom = rect.top() + 34.0;
    }

    if let Some((drag_w, target_w)) = reorder_swap {
        let mut full_order = data.settings.effective_capsule_order();
        if let (Some(from), Some(to)) = (
            full_order.iter().position(|&w| w == drag_w),
            full_order.iter().position(|&w| w == target_w),
        ) {
            if from != to {
                let moved = full_order.remove(from);
                full_order.insert(to, moved);
                data.settings.capsule_order = full_order;
                data.flags.settings_changed = true;
                ui.ctx().request_repaint();
            }
        }
    }

    let settings = &*data.settings;

    // 3. 实时缩放桌宠（办公模式：先绘桌面同款立绘于键盘后方，再绘实机同款鼠标垫+鼠标+机械键盘；其他模式保持完整坐姿/探头）
    let scale_t = ((data.live_scale - 0.65) / 0.60).clamp(0.0, 1.0);
    let pet_anchor_left = if data.pet_mode == 2 {
        let (desk_w, keyboard_h, _) = DeskColorPreview::overview_metrics();
        let avail_h = (floor_y - 4.0 - top_cap_bottom).max(52.0);
        let max_desk_scale = (avail_h / (keyboard_h + 114.0))
            .min((rect.width() * 0.44) / desk_w)
            .clamp(0.28, 0.62);
        let desk_scale = max_desk_scale * (0.64 + 0.36 * scale_t);
        let (layout, pet_center_x, cat_scale) =
            DeskColorPreview::overview_layout(rect.right() - 14.0, floor_y - 4.0, desk_scale);
        let head_bottom = layout.keyboard.top() + desk_scale * 2.7;
        let role = overview_office_role(settings);
        if let Some(tex) = overview_office_cat_texture(ui.ctx(), role) {
            let head_clip = Rect::from_min_max(
                Pos2::new(clip_rect.min.x, top_cap_bottom.max(clip_rect.min.y)),
                Pos2::new(clip_rect.max.x, head_bottom.min(clip_rect.max.y)),
            );
            let head_painter = p.with_clip_rect(head_clip);
            let head_rect = match role {
                OverviewOfficeRole::Jinbao => {
                    let size = Vec2::splat(320.0 * cat_scale);
                    let face_u = 119.0 / FRAME_SIZE as f32;
                    let cutoff = 72.0_f32;
                    Rect::from_min_size(
                        Pos2::new(
                            pet_center_x - face_u * size.x,
                            head_bottom - size.y * (cutoff / 128.0),
                        ),
                        size,
                    )
                }
                OverviewOfficeRole::Tabby => {
                    let size = Vec2::splat(320.0 * cat_scale);
                    let face_u = 142.0 / FRAME_SIZE as f32;
                    let cutoff = 84.0_f32;
                    Rect::from_min_size(
                        Pos2::new(
                            pet_center_x - face_u * size.x,
                            head_bottom - size.y * (cutoff / 128.0),
                        ),
                        size,
                    )
                }
                OverviewOfficeRole::Custom => {
                    let sz = tex.size_vec2();
                    let aspect = if sz.y > 1.0 { sz.x / sz.y } else { 1.0 };
                    let h = (layout.keyboard.width() * 0.72).clamp(36.0, 96.0);
                    let w = h * aspect;
                    Rect::from_min_size(
                        Pos2::new(pet_center_x - w * 0.5, head_bottom - h * 0.64),
                        Vec2::new(w, h),
                    )
                }
            };
            head_painter.image(
                tex.id(),
                head_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        data.desk_preview
            .paint_overview_devices(&p, layout, settings);
        layout.mouse.left()
    } else {
        let avail_h = (floor_y - top_cap_bottom - 2.0).max(54.0);
        let max_cat_h = (avail_h * 1.02).clamp(56.0, 108.0);
        let cat_h = max_cat_h * (0.66 + 0.34 * scale_t);
        let cat_tex = overview_cat_preview_texture(ui.ctx());
        let aspect = cat_tex
            .as_ref()
            .map(|t| {
                let sz = t.size_vec2();
                if sz.y > 1.0 { sz.x / sz.y } else { 1.0 }
            })
            .unwrap_or(1.0);
        let cat_w = cat_h * aspect;
        let cat_rect = if data.pet_mode == 3 {
            Rect::from_min_size(
                Pos2::new(rect.right() - cat_w * 0.68, floor_y - cat_h + 6.0),
                Vec2::new(cat_w, cat_h),
            )
        } else {
            Rect::from_min_size(
                Pos2::new(rect.right() - cat_w - 14.0, floor_y - cat_h + cat_h * 0.05),
                Vec2::new(cat_w, cat_h),
            )
        };
        if data.pet_mode != 3 {
            let shadow_c = Pos2::new(cat_rect.center().x, floor_y - 3.5);
            p.circle_filled(
                shadow_c,
                (cat_w * 0.28).clamp(12.0, 34.0),
                linear_premul(Color32::from_rgb(36, 52, 48), 0.11),
            );
        }
        if let Some(tex) = cat_tex {
            p.image(
                tex.id(),
                cat_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        cat_rect.left()
    };

    // 4. 非顶栏停靠时的百宝袋形态（嵌入任务栏 / 跟随桌宠 / 自由停留）
    match settings.paw_anchor_mode {
        PawAnchorMode::TopFixed => {}
        PawAnchorMode::Taskbar => {
            let bar = Rect::from_min_max(Pos2::new(rect.left(), floor_y), rect.max);
            let bar_bg = if skin.is_dark {
                linear_premul(Color32::from_rgb(24, 28, 32), 0.88)
            } else {
                linear_premul(Color32::from_rgb(246, 248, 247), 0.88)
            };
            p.rect_filled(bar, 0.0, bar_bg);
            p.line_segment(
                [Pos2::new(bar.left(), bar.top()), Pos2::new(bar.right(), bar.top())],
                Stroke::new(1.0_f32, linear_premul(Color32::WHITE, 0.38)),
            );
            let show_sec = settings.capsule_show_clock && settings.capsule_clock_show_seconds;
            let pill_w = (rect.width() * if show_sec { 0.30 } else { 0.25 }).clamp(
                if show_sec { 112.0 } else { 96.0 },
                if show_sec { 164.0 } else { 140.0 },
            );
            let pill = Rect::from_center_size(
                Pos2::new(bar.center().x, bar.center().y),
                Vec2::new(pill_w, 18.0),
            );
            if skin.is_fluid_cloud {
                let mut fc = crate::ui::island_paint::FluidCloud::new();
                fc.set_opacity_override(
                    (skin.custom_opacity || !skin.uses_backdrop_blur)
                        .then(|| f32::from(skin.surface_glass.a()) / 255.0),
                );
                p.add(fc.build_shaded_shell_mesh(pill, 9.0, 0.0, 1.0, ppp));
            } else {
                paint_top_island_shell(&p, pill, 9.0, &skin, 0.90, 1.0);
            }
            paint_paw_icon(&p, Pos2::new(pill.left() + 12.0, pill.center().y), 0.78, skin.text_primary);
            let t_str = if settings.capsule_show_clock {
                if settings.capsule_clock_show_seconds {
                    now.format("%H:%M:%S").to_string()
                } else {
                    now.format("%H:%M").to_string()
                }
            } else {
                "小兜".to_owned()
            };
            let tg = p.layout_no_wrap(
                t_str,
                tfont(Surface::Capsule, TypeRole::Caption, 1.0),
                skin.text_primary,
            );
            paint_crisp_galley(
                &p,
                Pos2::new(
                    pill.center().x - tg.size().x * 0.5 + 6.0,
                    pill.center().y - tg.size().y * 0.5,
                ),
                tg,
                skin.text_primary,
            );
        }
        PawAnchorMode::BesideCat | PawAnchorMode::FreeStay => {
            let mode_label = if settings.paw_anchor_mode == PawAnchorMode::BesideCat {
                "跟随桌宠"
            } else {
                "自由停留"
            };
            let pill_base = if skin.is_dark {
                Color32::from_rgb(24, 30, 32)
            } else {
                Color32::from_rgb(248, 251, 250)
            };
            let pill_fg = ensure_contrast_over(
                if skin.is_dark {
                    Color32::from_rgb(236, 244, 240)
                } else {
                    Color32::from_rgb(28, 44, 38)
                },
                pill_base,
                4.5,
            );
            let mg = p.layout_no_wrap(
                mode_label.to_owned(),
                sfont_w(TypeRole::Caption, Weight::Medium),
                pill_fg,
            );
            let mode_pill = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + 18.0),
                Vec2::new((mg.size().x + 18.0).min(rect.width() - 24.0), 22.0),
            );
            p.rect_filled(mode_pill, 11.0, linear_premul(pill_base, 0.78));
            let mode_border = mix_rgb(
                Color32::from_rgb(184, 205, 206),
                if skin.is_dark {
                    Color32::from_rgb(90, 112, 108)
                } else {
                    Color32::WHITE
                },
                0.62,
            );
            p.rect_stroke(
                mode_pill,
                11.0,
                Stroke::new(1.0_f32, mode_border),
                StrokeKind::Inside,
            );
            paint_crisp_galley(
                &p,
                mode_pill.center() - mg.size() * 0.5,
                mg,
                pill_fg,
            );

            let paw_c = if settings.paw_anchor_mode == PawAnchorMode::BesideCat {
                Pos2::new(
                    (pet_anchor_left - 18.0).max(rect.left() + 26.0),
                    (floor_y - 24.0).max(rect.top() + 36.0),
                )
            } else {
                Pos2::new(rect.left() + 44.0, rect.top() + 48.0)
            };
            paint_fabric_paw_cushion(&p, paw_c, 26.0, &paw_style, 0.0, false, 1.0);
        }
    }

    // 5. 四角外沿圆角遮罩 + 清晰 1px 不透明内框线
    paint_rounded_corner_mask(ui.painter(), rect, 12.0, pal.card_bg);
    ui.painter().rect_stroke(
        rect,
        12.0,
        Stroke::new(
            1.0_f32,
            if pal.dark {
                pal.border
            } else {
                mix_rgb(pal.card_bg, Color32::from_rgb(130, 152, 146), 0.34)
            },
        ),
        StrokeKind::Inside,
    );
}

fn paint_misty_mountain_wallpaper(painter: &egui::Painter, rect: Rect) {
    // 顶部静谧雾青蓝 -> 山腰柔和云雾 -> 山脚松雾浅灰（3×3 平滑网格插值，彻底消除硬边光斑与竖向断层，让液态玻璃/晴雪磨砂/深空磨砂皆清晰通透）
    let mut sky = egui::Mesh::default();
    let mid_x = rect.left() + rect.width() * 0.36;
    let mid_y = rect.top() + rect.height() * 0.44;
    let c_tl = Color32::from_rgb(184, 205, 206);
    let c_tm = Color32::from_rgb(174, 197, 200);
    let c_tr = Color32::from_rgb(166, 190, 195);
    let c_ml = Color32::from_rgb(212, 225, 223);
    let c_mm = Color32::from_rgb(205, 219, 218);
    let c_mr = Color32::from_rgb(196, 212, 212);
    let c_bl = Color32::from_rgb(176, 196, 193);
    let c_bm = Color32::from_rgb(172, 193, 190);
    let c_br = Color32::from_rgb(166, 188, 186);

    let xs = [rect.left(), mid_x, rect.right()];
    let ys = [rect.top(), mid_y, rect.bottom()];
    let cols = [
        [c_tl, c_tm, c_tr],
        [c_ml, c_mm, c_mr],
        [c_bl, c_bm, c_br],
    ];
    for r in 0..3 {
        for c in 0..3 {
            sky.colored_vertex(Pos2::new(xs[c], ys[r]), cols[r][c]);
        }
    }
    for r in 0..2u32 {
        for c in 0..2u32 {
            let i = r * 3 + c;
            sky.add_triangle(i, i + 1, i + 3);
            sky.add_triangle(i + 1, i + 4, i + 3);
        }
    }
    painter.add(egui::Shape::mesh(sky));

    // 4 层水墨远山轮廓带（每层从山脊渐隐入云雾谷底）
    struct RidgeSpec {
        base_y: f32,
        amp1: f32,
        freq1: f32,
        phase1: f32,
        amp2: f32,
        freq2: f32,
        phase2: f32,
        top_col: Color32,
        bot_col: Color32,
    }
    let layers = [
        RidgeSpec {
            base_y: 0.49,
            amp1: 0.082,
            freq1: 4.8,
            phase1: 0.6,
            amp2: 0.032,
            freq2: 11.2,
            phase2: 1.4,
            top_col: linear_premul(Color32::from_rgb(160, 184, 181), 0.66),
            bot_col: linear_premul(Color32::from_rgb(208, 222, 219), 0.18),
        },
        RidgeSpec {
            base_y: 0.61,
            amp1: 0.092,
            freq1: 5.4,
            phase1: 2.3,
            amp2: 0.038,
            freq2: 12.6,
            phase2: 0.5,
            top_col: linear_premul(Color32::from_rgb(134, 162, 159), 0.76),
            bot_col: linear_premul(Color32::from_rgb(190, 208, 204), 0.28),
        },
        RidgeSpec {
            base_y: 0.73,
            amp1: 0.088,
            freq1: 4.5,
            phase1: 4.1,
            amp2: 0.034,
            freq2: 10.4,
            phase2: 2.8,
            top_col: linear_premul(Color32::from_rgb(108, 138, 135), 0.84),
            bot_col: linear_premul(Color32::from_rgb(160, 184, 180), 0.44),
        },
        RidgeSpec {
            base_y: 0.86,
            amp1: 0.068,
            freq1: 3.9,
            phase1: 1.1,
            amp2: 0.026,
            freq2: 9.2,
            phase2: 4.3,
            top_col: linear_premul(Color32::from_rgb(86, 118, 115), 0.91),
            bot_col: linear_premul(Color32::from_rgb(106, 136, 133), 0.88),
        },
    ];

    const STEPS: usize = 36;
    for layer in &layers {
        let mut mesh = egui::Mesh::default();
        for i in 0..=STEPS {
            let u = i as f32 / STEPS as f32;
            let x = rect.left() + rect.width() * u;
            let ridge_frac = layer.base_y
                - layer.amp1 * (u * layer.freq1 + layer.phase1).sin()
                - layer.amp2 * (u * layer.freq2 + layer.phase2).cos();
            let y = rect.top() + rect.height() * ridge_frac.clamp(0.18, 0.96);
            mesh.colored_vertex(Pos2::new(x, y), layer.top_col);
            mesh.colored_vertex(Pos2::new(x, rect.bottom()), layer.bot_col);
        }
        for i in 0..STEPS as u32 {
            let b = i * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 3, b + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_overview_island_contents(
    painter: &egui::Painter,
    ctx: &egui::Context,
    cap: Rect,
    model: &PreviewCapsuleModel<'_>,
    slots: &[PreviewSlotLayout],
    dragging: Option<CapsuleWidget>,
    settings: &Settings,
    paw_style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let cp = painter.with_clip_rect(cap.intersect(painter.clip_rect()));
    let cy = cap.center().y;
    let edge_inset = 8.0 * s;
    let orb_sz = (23.5 * s).min(cap.height() - 4.0 * s).max(14.0);
    let orb_c = Pos2::new(cap.left() + edge_inset + orb_sz * 0.5, cy);
    paint_fabric_paw_cushion(&cp, orb_c, orb_sz, paw_style, 0.0, false, 1.0);

    let ring_r = 9.8 * s;
    let ring_d = ring_r * 2.0;
    let base_track_col = if skin.is_dark {
        linear_premul(Color32::WHITE, 0.16)
    } else {
        linear_premul(Color32::BLACK, 0.10)
    };

    for slot in slots {
        let active = capsule_widget_preview_active(slot.widget, settings);
        let alpha = if dragging == Some(slot.widget) || active {
            1.0_f32
        } else {
            0.36_f32
        };
        let ink = linear_scale_alpha(skin.text_primary, alpha);
        let sub_ink = linear_scale_alpha(skin.text_secondary, alpha);
        let track_col = linear_scale_alpha(base_track_col, alpha);
        let visual_w = slot.visual_w.min(slot.slot_rect.width());
        let x = (slot.slot_rect.center().x - visual_w * 0.5).max(slot.slot_rect.left());
        let slot_right = slot.slot_rect.right();

        match slot.widget {
            CapsuleWidget::Battery => {
                let (pct, charging) = model.sys_bat;
                let arc_col =
                    linear_scale_alpha(system_battery_color(pct, charging, skin), alpha);
                let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
                island_paint::paint_progress_ring(
                    &cp,
                    ring_c,
                    9.4 * s,
                    1.85 * s,
                    -FRAC_PI_2,
                    TAU,
                    f32::from(pct) / 100.0,
                    track_col,
                    arc_col,
                    arc_col,
                    0.0,
                );
                if charging {
                    paint_tiny_lightning(&cp, ring_c, 5.4 * s, arc_col);
                } else {
                    paint_tiny_battery_glyph(&cp, ring_c, 5.2 * s, pct, arc_col);
                    if pct < 25 {
                        let pct_g = cp.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            arc_col,
                        );
                        paint_crisp_galley(
                            &cp,
                            Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - pct_g.size().y * 0.5),
                            pct_g,
                            arc_col,
                        );
                    }
                }
            }
            CapsuleWidget::Clock => {
                let (time_slot, _) = measure_preview_clock(&cp, &model.clock, settings, s);
                let tg = cp.layout_no_wrap(
                    model.clock.time_str.clone(),
                    compact_clock_font(s),
                    ink,
                );
                let time_y = if tg.mesh_bounds.is_positive() {
                    cy - tg.mesh_bounds.center().y
                } else {
                    cy - tg.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(x, time_y), tg, ink);

                if model.clock.has_side_block {
                    let sep_x = x + time_slot + 5.5 * s + 0.5;
                    let sep_col = linear_scale_alpha(linear_premul(skin.text_primary, 0.28), alpha);
                    cp.line_segment(
                        [Pos2::new(sep_x, cy - 8.5 * s), Pos2::new(sep_x, cy + 8.5 * s)],
                        Stroke::new(1.0_f32, sep_col),
                    );
                    let side_x = x + time_slot + 5.5 * s + 1.0 + 5.5 * s;
                    let date_font = capsule_clock_date_font(s);
                    let lunar_font =
                        capsule_clock_lunar_font(s);
                    match (&model.clock.date_line, &model.clock.lunar_line) {
                        (Some(date_text), Some(lunar_text)) => {
                            let dg = cp.layout_no_wrap(date_text.clone(), date_font, ink);
                            let lg = cp.layout_no_wrap(lunar_text.clone(), lunar_font, sub_ink);
                            let dh = if dg.mesh_bounds.is_positive() {
                                dg.mesh_bounds.height().max(8.0 * s)
                            } else {
                                dg.size().y
                            };
                            let lh = if lg.mesh_bounds.is_positive() {
                                lg.mesh_bounds.height().max(7.5 * s)
                            } else {
                                lg.size().y
                            };
                            let stack_gap = 2.0 * s;
                            let top_y = cy - (dh + stack_gap + lh) * 0.5;
                            let dy = if dg.mesh_bounds.is_positive() {
                                top_y - dg.mesh_bounds.min.y
                            } else {
                                top_y
                            };
                            let ly = if lg.mesh_bounds.is_positive() {
                                top_y + dh + stack_gap - lg.mesh_bounds.min.y
                            } else {
                                top_y + dh + stack_gap
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, dy), dg, ink);
                            paint_crisp_galley(&cp, Pos2::new(side_x, ly), lg, sub_ink);
                        }
                        (Some(date_text), None) => {
                            let dg = cp.layout_no_wrap(date_text.clone(), date_font, ink);
                            let dy = if dg.mesh_bounds.is_positive() {
                                cy - dg.mesh_bounds.center().y
                            } else {
                                cy - dg.size().y * 0.5
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, dy), dg, ink);
                        }
                        (None, Some(lunar_text)) => {
                            let lg = cp.layout_no_wrap(lunar_text.clone(), lunar_font, sub_ink);
                            let ly = if lg.mesh_bounds.is_positive() {
                                cy - lg.mesh_bounds.center().y
                            } else {
                                cy - lg.size().y * 0.5
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, ly), lg, sub_ink);
                        }
                        (None, None) => {}
                    }
                }
            }
            CapsuleWidget::Weather => {
                let weather = model.weather;
                let glyph_c = Pos2::new(x + 9.5 * s, cy);
                if alpha < 0.99 {
                    let mut wp = cp.clone();
                    wp.multiply_opacity(alpha);
                    island_paint::paint_weather_illustration(
                        &wp,
                        glyph_c,
                        18.5 * s,
                        weather.wmo_code,
                        weather.is_day,
                        !skin.is_dark,
                    );
                } else {
                    island_paint::paint_weather_illustration(
                        &cp,
                        glyph_c,
                        18.5 * s,
                        weather.wmo_code,
                        weather.is_day,
                        !skin.is_dark,
                    );
                }
                let temp_g = cp.layout_no_wrap(
                    format!("{:.0}°", weather.temp_c),
                    tfont(Surface::Capsule, TypeRole::Headline, s),
                    ink,
                );
                let temp_y = if temp_g.mesh_bounds.is_positive() {
                    cy - temp_g.mesh_bounds.center().y
                } else {
                    cy - temp_g.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(x + 20.5 * s, temp_y), temp_g, ink);
            }
            CapsuleWidget::AiQuota => {
                let mut dx = slot.slot_rect.left();
                for (ri, &ring) in model.ai_rings.iter().enumerate() {
                    if ri > 0 {
                        dx += 4.5 * s;
                    }
                    let ring_c = Pos2::new(dx + 11.0 * s, cy);
                    let ai_track = if ring.critical_low {
                        linear_scale_alpha(
                            linear_premul(ring.arc_col, if skin.is_dark { 0.28 } else { 0.22 }),
                            alpha,
                        )
                    } else {
                        track_col
                    };
                    let draw_frac = if ring.frac > 0.0 && ring.frac < 0.035 {
                        0.0
                    } else {
                        ring.frac
                    };
                    let arc_col = linear_scale_alpha(ring.arc_col, alpha);
                    island_paint::paint_progress_ring(
                        &cp,
                        ring_c,
                        10.0 * s,
                        1.65 * s,
                        -FRAC_PI_2,
                        TAU,
                        draw_frac,
                        ai_track,
                        arc_col,
                        arc_col,
                        0.0,
                    );
                    let _ = paint_pixel_snapped_logo_tinted(
                        &cp,
                        ctx,
                        ring_c,
                        12.0 * s,
                        ring.provider,
                        skin.text_primary,
                        alpha,
                    );
                    dx += 22.0 * s;
                }
            }
            CapsuleWidget::Wireless => {
                if model.wireless.is_empty() {
                    let arc_col = linear_scale_alpha(
                        wireless_tab::wireless_battery_color(Some(85), false, skin),
                        alpha,
                    );
                    let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
                    wireless_tab::paint_battery_ring(
                        &cp,
                        ring_c,
                        ring_r - 0.4 * s,
                        1.85 * s,
                        Some(85),
                        track_col,
                        arc_col,
                    );
                    island_paint::paint_wireless_device_glyph(
                        &cp,
                        ring_c,
                        6.5 * s,
                        BtDeviceKind::Headphones,
                        ink,
                    );
                    if !settings.capsule_wireless_ring_only {
                        let g = cp.layout_no_wrap(
                            "85%".to_owned(),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        paint_crisp_galley(
                            &cp,
                            Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                            g,
                            ink,
                        );
                    }
                } else {
                    let mut dx = x;
                    for (di, dev) in model.wireless.iter().enumerate() {
                        if di > 0 {
                            dx += 5.0 * s;
                        }
                        let pct_opt =
                            wireless_shows_pct(dev, settings.capsule_wireless_ring_only);
                        let pct_g = pct_opt.map(|pct| {
                            cp.layout_no_wrap(
                                format!("{pct}%"),
                                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                ink,
                            )
                        });
                        let item_w = ring_d
                            + 0.5 * s
                            + pct_g.as_ref().map_or(0.0, |g| 2.5 * s + g.size().x);
                        if dx + item_w > slot_right + 1.5 {
                            break;
                        }
                        let raw_arc = wireless_tab::wireless_battery_color(
                            dev.battery,
                            dev.is_receiver_24g,
                            skin,
                        );
                        let arc_col = linear_scale_alpha(raw_arc, alpha);
                        let ring_c = Pos2::new(dx + ring_r + 0.5 * s, cy);
                        wireless_tab::paint_battery_ring(
                            &cp,
                            ring_c,
                            ring_r - 0.4 * s,
                            1.85 * s,
                            dev.battery,
                            track_col,
                            arc_col,
                        );
                        let glyph_col = if dev.battery.is_some_and(|b| b < 20) {
                            arc_col
                        } else {
                            ink
                        };
                        island_paint::paint_wireless_device_glyph(
                            &cp,
                            ring_c,
                            6.5 * s,
                            dev.kind,
                            glyph_col,
                        );
                        if let Some(g) = pct_g {
                            let lbl_col = if dev.battery.is_some_and(|b| b < 20)
                                || dev.charging == Some(true)
                            {
                                arc_col
                            } else {
                                ink
                            };
                            paint_crisp_galley(
                                &cp,
                                Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                                g,
                                lbl_col,
                            );
                        }
                        dx += item_w;
                    }
                }
            }
            CapsuleWidget::Perf => {
                let g = cp.layout_no_wrap(
                    "CPU 24%".to_owned(),
                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                    ink,
                );
                paint_crisp_galley(
                    &cp,
                    Pos2::new(x + 3.0 * s, cy - g.size().y * 0.5),
                    g,
                    ink,
                );
            }
            CapsuleWidget::Stock => {
                let st = &model.stock;
                let name_col = if st.is_stale_or_closed { sub_ink } else { ink };
                let pct_col = linear_scale_alpha(st.pct_color(skin), alpha);
                let name_g = cp.layout_no_wrap(
                    st.short_name.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                    name_col,
                );
                let pct_g = cp.layout_no_wrap(
                    st.pct_text.clone(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    pct_col,
                );
                let name_sz = name_g.size();
                let pct_sz = pct_g.size();
                let name_h = if name_g.mesh_bounds.is_positive() {
                    name_g.mesh_bounds.height().max(9.5 * s)
                } else {
                    name_sz.y
                };
                let pct_h = if pct_g.mesh_bounds.is_positive() {
                    pct_g.mesh_bounds.height().max(8.5 * s)
                } else {
                    pct_sz.y
                };
                let stack_gap = 1.8 * s;
                let top_y = cy - (name_h + stack_gap + pct_h) * 0.5;
                let name_y = if name_g.mesh_bounds.is_positive() {
                    top_y - name_g.mesh_bounds.min.y
                } else {
                    top_y
                };
                let pct_y = if pct_g.mesh_bounds.is_positive() {
                    top_y + name_h + stack_gap - pct_g.mesh_bounds.min.y
                } else {
                    top_y + name_h + stack_gap
                };
                let cx = slot.slot_rect.center().x;
                paint_crisp_galley(
                    &cp,
                    Pos2::new((cx - name_sz.x * 0.5).max(slot.slot_rect.left()), name_y),
                    name_g,
                    name_col,
                );
                paint_crisp_galley(
                    &cp,
                    Pos2::new((cx - pct_sz.x * 0.5).max(slot.slot_rect.left()), pct_y),
                    pct_g,
                    pct_col,
                );
            }
            CapsuleWidget::Focus => {
                let rem = model.focus_secs;
                let accent = ensure_contrast_over(skin.caramel, skin.surface, 4.5);
                let accent_a = linear_scale_alpha(accent, alpha);
                let pill_fill = linear_scale_alpha(
                    linear_premul(skin.caramel, if skin.is_dark { 0.22 } else { 0.14 }),
                    alpha,
                );
                let pill_h = (20.0 * s).min(cap.height() - 6.0).max(14.0);
                let pill = Rect::from_center_size(
                    Pos2::new(slot.slot_rect.center().x, cy),
                    Vec2::new(visual_w, pill_h),
                );
                cp.rect_filled(pill, pill_h * 0.5, pill_fill);
                let dot_c = Pos2::new(pill.left() + 7.0 * s, cy);
                cp.circle_filled(dot_c, 2.6 * s, accent_a);
                let fg = cp.layout_no_wrap(
                    format!("{:02}:{:02}", rem / 60, rem % 60),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    accent_a,
                );
                let fy = if fg.mesh_bounds.is_positive() {
                    cy - fg.mesh_bounds.center().y
                } else {
                    cy - fg.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(pill.left() + 12.5 * s, fy), fg, accent_a);
            }
            CapsuleWidget::Music => {
                let accent = ensure_contrast_over(skin.caramel, skin.surface, 3.0);
                let accent_a = linear_scale_alpha(accent, alpha);
                let sz = (18.0 * s).min(cap.height() - 6.0 * s).max(11.0);
                let box_r = Rect::from_center_size(Pos2::new(x + sz * 0.5, cy), Vec2::splat(sz));
                cp.rect_filled(
                    box_r,
                    4.0 * s,
                    linear_scale_alpha(skin.segmented_well, alpha),
                );
                paint_tab_vector_icon(&cp, PawTab::Music, box_r.center(), sz * 0.62, accent_a);
                let bars = if model.media_playing {
                    [6.5_f32, 11.5, 8.5]
                } else {
                    [5.5_f32, 9.5, 7.0]
                };
                for (i, h) in bars.into_iter().enumerate() {
                    let bx = x + sz + 3.8 * s + i as f32 * 3.6 * s;
                    let bar = Rect::from_center_size(
                        Pos2::new(bx, cy),
                        Vec2::new((2.1 * s).max(1.5), (h * s).min(cap.height() - 8.0)),
                    );
                    cp.rect_filled(bar, 1.0 * s, accent_a);
                }
            }
        }
    }
}
