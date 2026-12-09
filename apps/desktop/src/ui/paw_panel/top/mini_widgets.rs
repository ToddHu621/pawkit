//! 顶部灵动胶囊迷你组件（时钟、行情药丸、无线电量筛选、系统电池、外部插件微章）；
//! 同步向设置页桌面实时预览暴露单一事实来源的纯数据与绘制基元。

use super::super::*;
use crate::assist::bluetooth::BtDevice;
use crate::assist::stock_watch::{
    DataFreshness, QuoteStatus, SecurityId, StockColorScheme, StockStateSnapshot, TradingSession,
    DEFAULT_INDICES,
};
use crate::ui::theme::{linear_scale_alpha, tfont_w};
use chrono::Datelike;
use pawkit_core::WidgetTone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CapsuleStockDirection {
    Up,
    Down,
    Flat,
}

pub(crate) struct CapsuleStockPill {
    pub(crate) id: SecurityId,
    pub(crate) short_name: String,
    pub(crate) pct_text: String,
    pub(crate) direction: CapsuleStockDirection,
    pub(crate) color_scheme: StockColorScheme,
    pub(crate) is_stale_or_closed: bool,
}

impl CapsuleStockPill {
    pub(crate) fn pct_color_for(
        direction: CapsuleStockDirection,
        color_scheme: StockColorScheme,
        skin: &DesktopSkinPalette,
    ) -> Color32 {
        let up_raw = if skin.is_dark {
            Color32::from_rgb(0xF8, 0x71, 0x71)
        } else {
            Color32::from_rgb(0xEF, 0x44, 0x44)
        };
        let down_raw = if skin.is_dark {
            Color32::from_rgb(0x34, 0xD3, 0x99)
        } else {
            Color32::from_rgb(0x16, 0xA3, 0x4A)
        };
        let raw = match (direction, color_scheme) {
            (CapsuleStockDirection::Up, StockColorScheme::RedUpGreenDown)
            | (CapsuleStockDirection::Down, StockColorScheme::GreenUpRedDown) => up_raw,
            (CapsuleStockDirection::Down, StockColorScheme::RedUpGreenDown)
            | (CapsuleStockDirection::Up, StockColorScheme::GreenUpRedDown) => down_raw,
            (CapsuleStockDirection::Flat, _) => skin.text_secondary,
        };
        ensure_contrast_over(raw, skin.surface, 4.5)
    }

    pub(crate) fn pct_color(&self, skin: &DesktopSkinPalette) -> Color32 {
        Self::pct_color_for(self.direction, self.color_scheme, skin)
    }
}

pub(crate) fn truncate_capsule_stock_name(raw: &str, max_units: usize) -> String {
    let trimmed = raw.trim();
    let mut out = String::new();
    let mut used = 0usize;
    for ch in trimmed.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > max_units {
            break;
        }
        out.push(ch);
        used += w;
    }
    if out.is_empty() {
        trimmed.chars().take(1).collect()
    } else {
        out
    }
}

pub(super) fn resolve_capsule_stock(
    settings: &Settings,
    snap: Option<&StockStateSnapshot>,
) -> Option<CapsuleStockPill> {
    if !settings.stock_watch.enabled || !settings.capsule_show_stock {
        return None;
    }
    let id = settings.stock_watch.pinned.as_ref()?;
    let quote = snap.and_then(|s| s.quotes.get(id));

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

    let (pct_text, direction) = if quote.is_some_and(|q| q.status == QuoteStatus::Suspended) {
        ("停牌".to_string(), CapsuleStockDirection::Flat)
    } else {
        let pct_val = quote.and_then(|q| q.pct_change).filter(|p| p.is_finite());
        match pct_val {
            Some(p) if p > 0.0005 => (format!("+{p:.2}%"), CapsuleStockDirection::Up),
            Some(p) if p < -0.0005 => (format!("{p:.2}%"), CapsuleStockDirection::Down),
            Some(_) => ("0.00%".to_string(), CapsuleStockDirection::Flat),
            None => ("—".to_string(), CapsuleStockDirection::Flat),
        }
    };

    let is_stale_or_closed = quote.is_none_or(|q| {
        q.freshness != DataFreshness::Live
            || matches!(
                q.session,
                TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
            )
    });

    Some(CapsuleStockPill {
        id: id.clone(),
        short_name,
        pct_text,
        direction,
        color_scheme: settings.stock_watch.color_scheme,
        is_stale_or_closed,
    })
}

pub(crate) fn pick_capsule_wireless_devices<'a>(
    bt_devices: &'a [BtDevice],
    pinned: &[String],
    only_selected: bool,
) -> Vec<&'a BtDevice> {
    let eligible: Vec<&BtDevice> = bt_devices
        .iter()
        .filter(|d| d.connected && (!d.is_receiver_24g || d.battery.is_some()))
        .collect();
    if eligible.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<&BtDevice> = Vec::with_capacity(2);
    for pin_id in pinned {
        if picked.len() >= 2 {
            break;
        }
        if let Some(&dev) = eligible.iter().find(|d| &d.id == pin_id) {
            if !picked.iter().any(|p| p.id == dev.id) {
                picked.push(dev);
            }
        }
    }
    if !only_selected && picked.len() < 2 {
        let mut rest: Vec<&BtDevice> = eligible
            .into_iter()
            .filter(|d| !picked.iter().any(|p| p.id == d.id))
            .collect();
        rest.sort_by(|a, b| {
            a.battery
                .unwrap_or(255)
                .cmp(&b.battery.unwrap_or(255))
                .then_with(|| a.name.cmp(&b.name))
        });
        for dev in rest {
            if picked.len() >= 2 {
                break;
            }
            picked.push(dev);
        }
    }
    picked
}

pub(crate) fn wireless_shows_pct(dev: &BtDevice, ring_only: bool) -> Option<u8> {
    let pct = dev.battery?;
    if ring_only && pct >= 20 && dev.charging != Some(true) {
        None
    } else {
        Some(pct)
    }
}


pub(super) fn paint_widget_alert_dot(
    painter: &egui::Painter,
    center: Pos2,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let cutout = if skin.is_dark {
        skin.surface
    } else {
        skin.surface_elevated
    };
    painter.circle_filled(center, (3.3 * s).max(2.5), linear_scale_alpha(cutout, alpha));
    painter.circle_filled(
        center,
        (2.4 * s).max(1.8),
        linear_scale_alpha(Color32::from_rgb(255, 59, 48), alpha),
    );
}

pub(crate) fn system_battery_color(pct: u8, charging: bool, skin: &DesktopSkinPalette) -> Color32 {
    let raw = if charging {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    } else if pct < 20 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if pct < 40 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    };
    ensure_contrast_over(raw, skin.surface, 3.0)
}

pub(crate) fn paint_tiny_lightning(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let top_tri = vec![
        Pos2::new(center.x + r * 0.16, center.y - r * 0.94),
        Pos2::new(center.x - r * 0.54, center.y + r * 0.10),
        Pos2::new(center.x + r * 0.12, center.y + r * 0.10),
    ];
    let bot_tri = vec![
        Pos2::new(center.x - r * 0.16, center.y + r * 0.94),
        Pos2::new(center.x + r * 0.54, center.y - r * 0.10),
        Pos2::new(center.x - r * 0.12, center.y - r * 0.10),
    ];
    painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
}

pub(crate) fn paint_tiny_battery_glyph(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    pct: u8,
    color: Color32,
) {
    let body_w = r * 1.35;
    let body_h = r * 0.86;
    let body = Rect::from_center_size(
        Pos2::new(center.x - r * 0.08, center.y),
        Vec2::new(body_w, body_h),
    );
    painter.rect_stroke(
        body,
        (r * 0.22).max(1.0),
        Stroke::new((r * 0.20).max(1.0_f32), color),
        StrokeKind::Inside,
    );
    let nub = Rect::from_min_size(
        Pos2::new(body.right() + (r * 0.06).max(0.4), center.y - body_h * 0.24),
        Vec2::new((r * 0.20).max(0.9), body_h * 0.48),
    );
    painter.rect_filled(nub, 0.6, color);
    let inner = body.shrink((r * 0.24).max(1.1));
    if inner.width() > 0.5 && inner.height() > 0.5 {
        let fill_w = (inner.width() * (pct as f32 / 100.0).clamp(0.12, 1.0)).max(0.8);
        let fill_r = Rect::from_min_size(inner.min, Vec2::new(fill_w, inner.height()));
        painter.rect_filled(fill_r, 0.5, color);
    }
}

pub(super) fn active_plugin_capsule(
    capsules: &[(String, pawkit_core::CapsuleSummary)],
) -> Option<(&str, &pawkit_core::CapsuleSummary)> {
    capsules
        .iter()
        .find(|(_, summary)| !summary.text.trim().is_empty())
        .map(|(id, summary)| (id.as_str(), summary))
}

pub(super) fn plugin_capsule_colors(
    skin: &DesktopSkinPalette,
    tone: WidgetTone,
) -> (Color32, Color32) {
    let (accent, soft) = match tone {
        WidgetTone::Accent => (skin.caramel, skin.caramel_soft),
        WidgetTone::Sage => (skin.sage, skin.sage_soft),
        WidgetTone::Sapphire => (skin.sapphire, skin.sapphire_soft),
        WidgetTone::Coral => (skin.coral, skin.coral_soft),
        WidgetTone::Neutral | WidgetTone::Muted => (skin.text_secondary, skin.segmented_well),
    };
    let fg = ensure_contrast_over(accent, soft, 4.5);
    (fg, soft)
}

#[inline]
pub(super) fn clock_has_extended_display(settings: &Settings) -> bool {
    settings.capsule_clock_show_seconds
        || settings.capsule_clock_show_date
        || settings.capsule_clock_show_lunar
        || settings.capsule_clock_show_tz
}

pub(crate) struct CapsuleClockLayout {
    pub(crate) time_str: String,
    pub(crate) date_line: Option<String>,
    pub(crate) lunar_line: Option<String>,
    pub(crate) has_side_block: bool,
}

pub(crate) fn format_capsule_clock(now: DateTime<Local>, settings: &Settings) -> CapsuleClockLayout {
    let time_str = if settings.capsule_clock_show_seconds {
        now.format("%H:%M:%S").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    let raw_date = settings.capsule_clock_show_date.then(|| {
        if settings.capsule_clock_show_year {
            format!("{}年{}月{}日", now.year(), now.month(), now.day())
        } else {
            format!("{}月{}日", now.month(), now.day())
        }
    });
    let raw_lunar = settings
        .capsule_clock_show_lunar
        .then(|| crate::care::lunar::format_lunar_month_day(now.date_naive()))
        .flatten();
    let tz_tag = settings
        .capsule_clock_show_tz
        .then(|| crate::shell::system_clock::format_utc_offset(*now.offset()));
    let (date_line, lunar_line) = match (raw_date, raw_lunar, tz_tag) {
        (Some(d), Some(l), Some(tz)) => (Some(d), Some(format!("{l} · {tz}"))),
        (Some(d), None, Some(tz)) => (Some(d), Some(tz)),
        (None, Some(l), Some(tz)) => (Some(l), Some(tz)),
        (None, None, Some(tz)) => (Some(tz), None),
        (d, l, None) => (d, l),
    };
    let has_side_block = date_line.is_some() || lunar_line.is_some();
    CapsuleClockLayout {
        time_str,
        date_line,
        lunar_line,
        has_side_block,
    }
}

#[inline]
pub(crate) fn capsule_clock_date_font(s: f32) -> FontId {
    tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s * 1.04)
}

#[inline]
pub(crate) fn capsule_clock_lunar_font(s: f32) -> FontId {
    tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Medium, s * 0.96)
}

/// 返回 `(time_visual_w, time_slot_w, total_clock_w)`，用于同时保持经典居中对称与多列扩展无抖动对齐。
pub(crate) fn measure_capsule_clock_parts(
    fonts: &egui::epaint::text::Fonts,
    layout: &CapsuleClockLayout,
    settings: &Settings,
    s: f32,
) -> (f32, f32, f32) {
    let time_visual_w = fonts
        .layout_no_wrap(
            layout.time_str.clone(),
            crate::ui::theme::compact_clock_font(s),
            Color32::WHITE,
        )
        .size()
        .x;
    let time_min_w = if settings.capsule_clock_show_seconds {
        56.0 * s
    } else {
        36.0 * s
    };
    let time_slot_w = time_visual_w.max(time_min_w);
    if !layout.has_side_block {
        return (time_visual_w, time_slot_w, time_slot_w);
    }
    let date_w = layout.date_line.as_ref().map_or(0.0_f32, |line| {
        fonts
            .layout_no_wrap(line.clone(), capsule_clock_date_font(s), Color32::WHITE)
            .size()
            .x
    });
    let lunar_w = layout.lunar_line.as_ref().map_or(0.0_f32, |line| {
        fonts
            .layout_no_wrap(line.clone(), capsule_clock_lunar_font(s), Color32::WHITE)
            .size()
            .x
    });
    let side_w = date_w.max(lunar_w);
    let total_w = time_slot_w + 5.5 * s + 1.0_f32 + 5.5 * s + side_w;
    (time_visual_w, time_slot_w, total_w)
}

pub(super) fn measure_capsule_clock_width(
    fonts: &egui::epaint::text::Fonts,
    now: DateTime<Local>,
    settings: &Settings,
    s: f32,
) -> f32 {
    let layout = format_capsule_clock(now, settings);
    measure_capsule_clock_parts(fonts, &layout, settings, s).2
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_capsule_clock(
    painter: &egui::Painter,
    clock_x: f32,
    cy: f32,
    clock_layout: &CapsuleClockLayout,
    time_w: f32,
    skin: &DesktopSkinPalette,
    ink: Color32,
    detail_alpha: f32,
    reduce_motion: bool,
    s: f32,
) -> bool {
    let clock_font = crate::ui::theme::compact_clock_font(s);
    let (_, clock_anim) = paint_odometer_clock(
        painter.ctx(),
        painter,
        Id::new("peeko_top_capsule_clock"),
        Pos2::new(clock_x, cy),
        &clock_layout.time_str,
        clock_font,
        ink,
        reduce_motion,
    );

    if clock_layout.has_side_block {
        let sep_x = clock_x + time_w + 5.5 * s + 0.5_f32;
        let sep_col = Color32::from_rgba_unmultiplied(
            ink.r(),
            ink.g(),
            ink.b(),
            (76.0_f32 * detail_alpha.clamp(0.0, 1.0)).round() as u8,
        );
        painter.line_segment(
            [Pos2::new(sep_x, cy - 9.0 * s), Pos2::new(sep_x, cy + 9.0 * s)],
            Stroke::new(1.0_f32, sep_col),
        );

        let side_x = clock_x + time_w + 5.5 * s + 1.0_f32 + 5.5 * s;
        let date_col = ink;
        let lunar_col = {
            let c = skin.text_secondary;
            let a = ((c.a() as f32) * (detail_alpha * 0.92_f32).clamp(0.0, 1.0)).round() as u8;
            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
        };

        match (&clock_layout.date_line, &clock_layout.lunar_line) {
            (Some(date_text), Some(lunar_text)) => {
                let date_g = painter.layout_no_wrap(
                    date_text.clone(),
                    capsule_clock_date_font(s),
                    date_col,
                );
                let lunar_g = painter.layout_no_wrap(
                    lunar_text.clone(),
                    capsule_clock_lunar_font(s),
                    lunar_col,
                );
                let date_h = if date_g.mesh_bounds.is_positive() {
                    date_g.mesh_bounds.height().max(8.5 * s)
                } else {
                    date_g.size().y
                };
                let lunar_h = if lunar_g.mesh_bounds.is_positive() {
                    lunar_g.mesh_bounds.height().max(8.0 * s)
                } else {
                    lunar_g.size().y
                };
                let stack_gap = 2.2 * s;
                let total_h = date_h + stack_gap + lunar_h;
                let top_y = cy - total_h * 0.5;
                let date_y = if date_g.mesh_bounds.is_positive() {
                    top_y - date_g.mesh_bounds.min.y
                } else {
                    top_y
                };
                let lunar_y = if lunar_g.mesh_bounds.is_positive() {
                    top_y + date_h + stack_gap - lunar_g.mesh_bounds.min.y
                } else {
                    top_y + date_h + stack_gap
                };
                paint_crisp_galley(painter, Pos2::new(side_x, date_y), date_g, date_col);
                paint_crisp_galley(painter, Pos2::new(side_x, lunar_y), lunar_g, lunar_col);
            }
            (Some(date_text), None) => {
                let date_g = painter.layout_no_wrap(
                    date_text.clone(),
                    capsule_clock_date_font(s),
                    date_col,
                );
                let date_y = if date_g.mesh_bounds.is_positive() {
                    cy - date_g.mesh_bounds.center().y
                } else {
                    cy - date_g.size().y * 0.5
                };
                paint_crisp_galley(painter, Pos2::new(side_x, date_y), date_g, date_col);
            }
            (None, Some(lunar_text)) => {
                let lunar_g = painter.layout_no_wrap(
                    lunar_text.clone(),
                    capsule_clock_lunar_font(s),
                    lunar_col,
                );
                let lunar_y = if lunar_g.mesh_bounds.is_positive() {
                    cy - lunar_g.mesh_bounds.center().y
                } else {
                    cy - lunar_g.size().y * 0.5
                };
                paint_crisp_galley(painter, Pos2::new(side_x, lunar_y), lunar_g, lunar_col);
            }
            (None, None) => {}
        }
    }

    clock_anim
}
