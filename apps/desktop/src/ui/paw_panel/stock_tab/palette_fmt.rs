//! 今日行情专属色彩令牌（WCAG 对比度校准）、金融数值/涨跌幅/成交量格式化、搜索候选合并、批量代码替换与当日收益核算。

use super::super::*;
use crate::assist::stock_watch::{
    KlinePeriod, QuoteSnapshot, QuoteStatus, SearchCandidate, SecurityId, StockColorScheme,
    StockHolding, StockStateSnapshot, VolumeUnit,
};
use crate::ui::island_paint::page_domain_colors;

#[inline]
pub(super) fn opaque_rgb(c: Color32) -> Color32 {
    Color32::from_rgb(c.r(), c.g(), c.b())
}

#[derive(Clone, Copy)]
pub(super) struct StockPalette {
    pub(super) is_dark: bool,
    pub(super) is_liquid_glass: bool,
    pub(super) surface: Color32,
    pub(super) divider: Color32,
    pub(super) hover_fill: Color32,
    pub(super) card_bg: Color32,
    pub(super) card_hover: Color32,
    pub(super) card_border: Color32,
    pub(super) chart_divider: Color32,
    pub(super) axis_text: Color32,
    pub(super) ma5_line: Color32,
    pub(super) ma10_line: Color32,
    pub(super) input_bg: Color32,
    pub(super) text_primary: Color32,
    pub(super) text_secondary: Color32,
    pub(super) text_muted: Color32,
    pub(super) accent: Color32,
    pub(super) mist_active_bg: Color32,
    pub(super) mist_active_fg: Color32,
    pub(super) primary_btn_bg: Color32,
    pub(super) primary_btn_hover: Color32,
    pub(super) primary_btn_fg: Color32,
    pub(super) chip_bg: Color32,
    pub(super) chip_hover: Color32,
    pub(super) up_text: Color32,
    pub(super) down_text: Color32,
    pub(super) flat_text: Color32,
    pub(super) up_pill_bg: Color32,
    pub(super) up_pill_fg: Color32,
    pub(super) down_pill_bg: Color32,
    pub(super) down_pill_fg: Color32,
    pub(super) flat_pill_bg: Color32,
    pub(super) flat_pill_fg: Color32,
    pub(super) up_candle: Color32,
    pub(super) down_candle: Color32,
    pub(super) flat_candle: Color32,
    pub(super) pin_bg: Color32,
    pub(super) pin_fg: Color32,
    pub(super) warn_fg: Color32,
    pub(super) danger_bg: Color32,
    pub(super) danger_hover: Color32,
    pub(super) danger_fg: Color32,
    pub(super) grid_line: Color32,
    pub(super) hairline: Color32,
    pub(super) vwap_line: Color32,
    pub(super) crosshair: Color32,
    pub(super) hud_bg: Color32,
    pub(super) hud_border: Color32,
    pub(super) hud_text_primary: Color32,
    pub(super) hud_text_secondary: Color32,
    pub(super) hud_up: Color32,
    pub(super) hud_down: Color32,
    pub(super) hud_flat: Color32,
}

impl StockPalette {
    pub(super) fn resolve(skin: &DesktopSkinPalette, scheme: StockColorScheme) -> Self {
        let dom = page_domain_colors(PawTab::Stock, skin);
        let surface = opaque_rgb(skin.surface);
        let card_bg = opaque_rgb(dom.card_bg);
        let stage_opaque = opaque_rgb(skin.stage_card);
        let chart_surface_opaque = opaque_rgb(mix_rgb(surface, stage_opaque, 0.45));
        let chart_divider = Color32::from_rgba_unmultiplied(
            skin.text_primary.r(),
            skin.text_primary.g(),
            skin.text_primary.b(),
            if skin.is_dark { 34 } else { 24 },
        );
        let card_hover = opaque_rgb(if skin.is_dark {
            skin.surface_elevated
        } else {
            skin.hover_fill
        });
        let card_border = opaque_rgb(mix_rgb(
            card_bg,
            skin.text_primary,
            if skin.is_dark { 0.14 } else { 0.10 },
        ));
        let input_bg = opaque_rgb(if skin.is_dark {
            mix_rgb(card_bg, skin.text_primary, 0.06)
        } else {
            surface
        });
        let chip_bg = opaque_rgb(dom.chip_bg);
        let chip_hover = opaque_rgb(dom.chip_hover);

        // Mist-blue control tokens: keep UI controls calm mist-blue and reserve red/green strictly for price movement.
        let mist_active_bg = if skin.is_dark {
            Color32::from_rgb(0x4B, 0x75, 0x98)
        } else {
            Color32::from_rgb(0x52, 0x76, 0x93)
        };
        let mist_active_hover = opaque_rgb(mix_rgb(
            mist_active_bg,
            if skin.is_dark {
                Color32::WHITE
            } else {
                Color32::BLACK
            },
            0.10,
        ));
        let mist_active_fg = ensure_contrast_over(Color32::WHITE, mist_active_bg, 4.5);
        let mist_ink_raw = if skin.is_dark {
            Color32::from_rgb(0x7E, 0xB0, 0xD6)
        } else {
            Color32::from_rgb(0x4E, 0x72, 0x90)
        };
        let accent = ensure_contrast_over(
            ensure_contrast_over(mist_ink_raw, surface, 4.5),
            card_bg,
            4.5,
        );
        let primary_btn_bg = mist_active_bg;
        let primary_btn_hover = mist_active_hover;
        let primary_btn_fg = mist_active_fg;

        // Red-up / Green-down vivid base hues adapted for light & dark skins.
        let red_raw = if skin.is_dark {
            Color32::from_rgb(0xF8, 0x71, 0x71)
        } else {
            Color32::from_rgb(0xD9, 0x3B, 0x3B)
        };
        let green_raw = if skin.is_dark {
            Color32::from_rgb(0x34, 0xD3, 0x99)
        } else {
            Color32::from_rgb(0x16, 0x9A, 0x48)
        };
        let (up_raw, down_raw) = match scheme {
            StockColorScheme::RedUpGreenDown => (red_raw, green_raw),
            StockColorScheme::GreenUpRedDown => (green_raw, red_raw),
        };

        let up_text = ensure_contrast_over(
            ensure_contrast_over(up_raw, surface, 4.5),
            card_bg,
            4.5,
        );
        let down_text = ensure_contrast_over(
            ensure_contrast_over(down_raw, surface, 4.5),
            card_bg,
            4.5,
        );
        let flat_text = ensure_contrast_over(
            ensure_contrast_over(skin.text_secondary, surface, 4.5),
            card_bg,
            4.5,
        );

        let pill_mix = if skin.is_dark { 0.22 } else { 0.12 };
        let up_pill_bg = opaque_rgb(mix_rgb(card_bg, up_raw, pill_mix));
        let up_pill_fg = ensure_contrast_over(up_raw, up_pill_bg, 4.5);
        let down_pill_bg = opaque_rgb(mix_rgb(card_bg, down_raw, pill_mix));
        let down_pill_fg = ensure_contrast_over(down_raw, down_pill_bg, 4.5);
        let flat_pill_bg = chip_bg;
        let flat_pill_fg = ensure_contrast_over(skin.text_secondary, flat_pill_bg, 4.5);

        let up_candle = ensure_contrast_over(
            ensure_contrast_over(up_raw, surface, 3.0),
            chart_surface_opaque,
            3.0,
        );
        let down_candle = ensure_contrast_over(
            ensure_contrast_over(down_raw, surface, 3.0),
            chart_surface_opaque,
            3.0,
        );
        let flat_candle = ensure_contrast_over(
            ensure_contrast_over(skin.text_muted, surface, 3.0),
            chart_surface_opaque,
            3.0,
        );

        let pin_bg = opaque_rgb(mix_rgb(card_bg, mist_active_bg, if skin.is_dark { 0.26 } else { 0.14 }));
        let pin_fg = ensure_contrast_over(accent, pin_bg, 4.5);

        let warn_bg = opaque_rgb(mix_rgb(
            card_bg,
            skin.caramel,
            if skin.is_dark { 0.24 } else { 0.14 },
        ));
        let warn_fg = ensure_contrast_over(skin.caramel, warn_bg, 4.5);

        let danger_bg = opaque_rgb(mix_rgb(
            card_bg,
            skin.coral,
            if skin.is_dark { 0.24 } else { 0.14 },
        ));
        let danger_hover = opaque_rgb(mix_rgb(
            card_bg,
            skin.coral,
            if skin.is_dark { 0.34 } else { 0.22 },
        ));
        let danger_fg = ensure_contrast_over(skin.coral, danger_bg, 4.5);

        let grid_line = Color32::from_rgba_unmultiplied(
            skin.text_primary.r(),
            skin.text_primary.g(),
            skin.text_primary.b(),
            if skin.is_dark { 28 } else { 20 },
        );
        let hairline = Color32::from_rgba_unmultiplied(
            skin.text_primary.r(),
            skin.text_primary.g(),
            skin.text_primary.b(),
            if skin.is_dark { 30 } else { 22 },
        );
        let divider = opaque_rgb(mix_rgb(
            surface,
            skin.text_primary,
            if skin.is_dark { 0.14 } else { 0.10 },
        ));
        let axis_text = ensure_contrast_over(
            ensure_contrast_over(skin.text_muted, chart_surface_opaque, 3.6),
            surface,
            3.6,
        );
        let ma5_raw = if skin.is_dark {
            Color32::from_rgb(0xFB, 0xBF, 0x24)
        } else {
            Color32::from_rgb(0xD9, 0x77, 0x06)
        };
        let ma5_line = ensure_contrast_over(
            ensure_contrast_over(ma5_raw, chart_surface_opaque, 3.2),
            surface,
            3.4,
        );
        let ma10_raw = if skin.is_dark {
            Color32::from_rgb(0x60, 0xA5, 0xFA)
        } else {
            Color32::from_rgb(0x3B, 0x82, 0xF6)
        };
        let ma10_line = ensure_contrast_over(
            ensure_contrast_over(ma10_raw, chart_surface_opaque, 3.2),
            surface,
            3.4,
        );
        let vwap_raw = if skin.is_dark {
            Color32::from_rgb(0xFB, 0xBF, 0x24)
        } else {
            Color32::from_rgb(0xD9, 0x77, 0x06)
        };
        let vwap_line = ensure_contrast_over(
            ensure_contrast_over(vwap_raw, chart_surface_opaque, 3.2),
            surface,
            3.4,
        );
        let crosshair = ensure_contrast_over(skin.text_secondary, chart_surface_opaque, 3.2);
        let hud_bg = opaque_rgb(if skin.is_dark {
            mix_rgb(skin.surface_elevated, Color32::BLACK, 0.15)
        } else {
            skin.surface_elevated
        });
        let hud_border = opaque_rgb(mix_rgb(
            hud_bg,
            skin.text_primary,
            if skin.is_dark { 0.24 } else { 0.18 },
        ));
        let hud_text_primary = ensure_contrast_over(skin.text_primary, hud_bg, 5.5);
        let hud_text_secondary = ensure_contrast_over(skin.text_secondary, hud_bg, 4.5);
        let hud_up = ensure_contrast_over(up_raw, hud_bg, 4.5);
        let hud_down = ensure_contrast_over(down_raw, hud_bg, 4.5);
        let hud_flat = ensure_contrast_over(skin.text_secondary, hud_bg, 4.5);

        Self {
            is_dark: skin.is_dark,
            is_liquid_glass: skin.is_liquid_glass,
            surface,
            divider,
            hover_fill: skin.hover_fill,
            card_bg,
            card_hover,
            card_border,
            chart_divider,
            axis_text,
            ma5_line,
            ma10_line,
            input_bg,
            text_primary: skin.text_primary,
            text_secondary: skin.text_secondary,
            text_muted: skin.text_muted,
            accent,
            mist_active_bg,
            mist_active_fg,
            primary_btn_bg,
            primary_btn_hover,
            primary_btn_fg,
            chip_bg,
            chip_hover,
            up_text,
            down_text,
            flat_text,
            up_pill_bg,
            up_pill_fg,
            down_pill_bg,
            down_pill_fg,
            flat_pill_bg,
            flat_pill_fg,
            up_candle,
            down_candle,
            flat_candle,
            pin_bg,
            pin_fg,
            warn_fg,
            danger_bg,
            danger_hover,
            danger_fg,
            grid_line,
            hairline,
            vwap_line,
            crosshair,
            hud_bg,
            hud_border,
            hud_text_primary,
            hud_text_secondary,
            hud_up,
            hud_down,
            hud_flat,
        }
    }

    pub(super) fn trend_text(&self, pct: Option<f64>) -> Color32 {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => self.up_text,
            Some(p) if p.is_finite() && p <= -0.005 => self.down_text,
            _ => self.flat_text,
        }
    }

    pub(super) fn hud_trend_text(&self, pct: Option<f64>) -> Color32 {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => self.hud_up,
            Some(p) if p.is_finite() && p <= -0.005 => self.hud_down,
            _ => self.hud_flat,
        }
    }

    pub(super) fn trend_pill(&self, pct: Option<f64>) -> (Color32, Color32) {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => (self.up_pill_bg, self.up_pill_fg),
            Some(p) if p.is_finite() && p <= -0.005 => (self.down_pill_bg, self.down_pill_fg),
            _ => (self.flat_pill_bg, self.flat_pill_fg),
        }
    }

    pub(super) fn candle_color(&self, open: f64, close: f64) -> Color32 {
        let diff = close - open;
        if diff > 1e-6 {
            self.up_candle
        } else if diff < -1e-6 {
            self.down_candle
        } else {
            self.flat_candle
        }
    }
}

pub(super) fn format_price(price: Option<f64>) -> String {
    match price {
        Some(p) if p.is_finite() && p > 0.0 => format!("{p:.2}"),
        _ => "—".to_owned(),
    }
}

fn format_comma_abs(val: f64, decimals: usize) -> String {
    let abs_v = val.abs();
    let formatted = format!("{abs_v:.decimals$}");
    let (int_part, frac_opt) = match formatted.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (formatted.as_str(), None),
    };
    let bytes = int_part.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + len / 3 + decimals + 2);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    if let Some(frac) = frac_opt {
        out.push('.');
        out.push_str(frac);
    }
    out
}

pub(super) fn format_price_with_commas(price: Option<f64>) -> String {
    let Some(p) = price.filter(|p| p.is_finite() && *p > 0.0) else {
        return "—".to_owned();
    };
    format_comma_abs(p, 2)
}

pub(super) fn format_signed_money(val: Option<f64>) -> String {
    match val {
        Some(v) if v.is_finite() => {
            if v.abs() < 0.005 {
                "0.00".to_owned()
            } else if v > 0.0 {
                format!("+{}", format_comma_abs(v, 2))
            } else {
                format!("-{}", format_comma_abs(v, 2))
            }
        }
        _ => "—".to_owned(),
    }
}

pub(super) fn format_market_value(val: Option<f64>) -> String {
    let Some(v) = val.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "—".to_owned();
    };
    if v >= 1e8 {
        format!("¥{:.2}亿", v / 1e8)
    } else if v >= 1000.0 {
        format!("¥{}", format_comma_abs(v.round(), 0))
    } else {
        format!("¥{v:.2}")
    }
}

pub(super) fn format_shares_label(shares: f64) -> String {
    if !shares.is_finite() || shares <= 0.0 {
        return "0股".to_owned();
    }
    if (shares - shares.round()).abs() < 1e-4 {
        format!("{}股", shares.round() as i64)
    } else {
        format!("{shares:.2}股")
    }
}

pub(super) fn format_shares_input(shares: f64) -> String {
    if (shares - shares.round()).abs() < 1e-4 {
        format!("{}", shares.round() as i64)
    } else {
        format!("{shares:.2}")
    }
}

pub(super) fn format_spaced_code(id: &SecurityId) -> String {
    format!("{} {}", id.market.prefix().to_ascii_uppercase(), id.code)
}

fn quote_daily_change(q: &QuoteSnapshot) -> Option<f64> {
    if q.status == QuoteStatus::Suspended {
        return Some(0.0);
    }
    match (
        q.price.filter(|p| p.is_finite() && *p > 0.0),
        q.pre_close.filter(|pc| pc.is_finite() && *pc > 0.0),
    ) {
        (Some(p), Some(pc)) => Some(p - pc),
        (Some(p), None) => q
            .pct_change
            .filter(|pct| pct.is_finite() && *pct > -99.9)
            .map(|pct| {
                let pc = p / (1.0 + pct / 100.0);
                p - pc
            }),
        _ => None,
    }
}

pub(super) fn format_signed_pct(pct: Option<f64>) -> String {
    match pct {
        Some(p) if p.is_finite() => {
            if p.abs() < 0.005 {
                "0.00%".to_owned()
            } else if p > 0.0 {
                format!("+{p:.2}%")
            } else {
                format!("{p:.2}%")
            }
        }
        _ => "—".to_owned(),
    }
}

pub(super) fn format_volume_compact(vol: Option<f64>, unit: VolumeUnit) -> String {
    let Some(v) = vol.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "—".to_owned();
    };
    let suffix = match unit {
        VolumeUnit::Lots => "手",
        VolumeUnit::Shares => "股",
        VolumeUnit::Unknown => "",
    };
    if v >= 1e8 {
        format!("{:.2}亿{suffix}", v / 1e8)
    } else if v >= 1e4 {
        format!("{:.2}万{suffix}", v / 1e4)
    } else {
        format!("{:.0}{suffix}", v)
    }
}

pub(super) fn format_short_date_for_period(iso: &str, period: KlinePeriod) -> &str {
    match period {
        KlinePeriod::Month => iso.get(2..7).unwrap_or(iso),
        KlinePeriod::Day | KlinePeriod::Week => iso.get(5..10).unwrap_or(iso),
    }
}

pub(super) fn resolve_display_name(id: &SecurityId, quote: Option<&QuoteSnapshot>) -> String {
    if let Some(q) = quote {
        let trimmed = q.name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Some(hint) = id.known_name_hint() {
        return hint.to_owned();
    }
    id.code.clone()
}

pub(super) fn merge_search_candidates(query: &str, snap: Option<&StockStateSnapshot>) -> Vec<SearchCandidate> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<SearchCandidate> = Vec::new();
    for (id, hint, kind) in SecurityId::resolve_bare_or_prefixed(trimmed) {
        let quote_name = snap
            .and_then(|s| s.quotes.get(&id))
            .map(|q| q.name.trim())
            .filter(|n| !n.is_empty());
        let name = hint
            .map(str::to_owned)
            .or_else(|| quote_name.map(str::to_owned))
            .unwrap_or_else(|| id.code.clone());
        out.push(SearchCandidate { id, name, kind });
    }

    if let Some(snap) = snap {
        if snap.search_query.trim().eq_ignore_ascii_case(trimmed) {
            for cand in &snap.search_results {
                if let Some(existing) = out.iter_mut().find(|item| item.id == cand.id) {
                    if (existing.name == existing.id.code || existing.name.is_empty())
                        && !cand.name.trim().is_empty()
                    {
                        existing.name = cand.name.clone();
                    }
                    existing.kind = cand.kind;
                } else {
                    out.push(cand.clone());
                }
            }
        }
    }
    out
}

pub(super) fn replace_batch_token(draft: &str, raw_token: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(draft.len() + replacement.len());
    let mut replaced = false;
    let mut tok_start: Option<usize> = None;
    let is_sep = |c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；' | '、');

    for (idx, ch) in draft.char_indices() {
        if is_sep(ch) {
            if let Some(start) = tok_start.take() {
                let tok = &draft[start..idx];
                if !replaced && tok == raw_token {
                    result.push_str(replacement);
                    replaced = true;
                } else {
                    result.push_str(tok);
                }
            }
            result.push(ch);
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(start) = tok_start {
        let tok = &draft[start..];
        if !replaced && tok == raw_token {
            result.push_str(replacement);
        } else {
            result.push_str(tok);
        }
    }
    result
}

pub(super) fn compute_crosshair_hud_rect(
    plot_rect: Rect,
    kline_rect: Rect,
    bar_x: f32,
    hud_size: Vec2,
    s: f32,
) -> Rect {
    let margin = 4.0 * s;
    let clamped_w = hud_size.x.min((plot_rect.width() - margin * 2.0).max(20.0));
    let clamped_h = hud_size.y.min((plot_rect.height() - margin * 2.0).max(20.0));
    let place_left = bar_x > plot_rect.center().x;
    let raw_x = if place_left {
        kline_rect.left() + margin
    } else {
        kline_rect.right() - clamped_w - margin
    };
    let min_x = plot_rect.left() + 2.0 * s;
    let max_x = (plot_rect.right() - clamped_w - 2.0 * s).max(min_x);
    let min_y = plot_rect.top() + 2.0 * s;
    let max_y = (plot_rect.bottom() - clamped_h - 2.0 * s).max(min_y);
    let x = raw_x.clamp(min_x, max_x);
    let y = (kline_rect.top() + 3.0 * s).clamp(min_y, max_y);
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(clamped_w, clamped_h))
}

#[inline]
pub(super) fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub(super) struct HoldingPnlEntry {
    pub(super) id: SecurityId,
    pub(super) name: String,
    pub(super) shares: f64,
    pub(super) pct_change: Option<f64>,
    pub(super) day_pnl: Option<f64>,
}

pub(super) struct DailyPnlSummary {
    pub(super) rows: Vec<HoldingPnlEntry>,
    pub(super) total_day_pnl: Option<f64>,
    pub(super) total_day_pct: Option<f64>,
    pub(super) total_market_val: Option<f64>,
    pub(super) total_cum_pnl: Option<f64>,
    pub(super) total_cum_pct: Option<f64>,
}

pub(super) fn compute_daily_pnl_summary(
    holdings: &[StockHolding],
    snap: Option<&StockStateSnapshot>,
) -> DailyPnlSummary {
    let mut rows = Vec::with_capacity(holdings.len());
    let mut sum_day_pnl = 0.0_f64;
    let mut has_day_pnl = false;
    let mut sum_prev_val = 0.0_f64;
    let mut sum_market_val = 0.0_f64;
    let mut has_market_val = false;
    let mut sum_cum_pnl = 0.0_f64;
    let mut sum_cost_for_cum = 0.0_f64;

    for h in holdings {
        let quote = snap.and_then(|sn| sn.quotes.get(&h.id));
        let name = resolve_display_name(&h.id, quote);
        let is_suspended = quote.is_some_and(|q| q.status == QuoteStatus::Suspended);
        let price = quote
            .and_then(|q| {
                if is_suspended {
                    q.pre_close.or(q.price)
                } else {
                    q.price.or(q.pre_close)
                }
            })
            .filter(|p| p.is_finite() && *p > 0.0);
        let pct_change = quote.and_then(|q| {
            if is_suspended {
                Some(0.0)
            } else {
                q.pct_change.filter(|p| p.is_finite())
            }
        });
        let per_share_change = quote.and_then(quote_daily_change);
        let day_pnl = per_share_change.map(|ch| ch * h.shares);
        let market_val = price.map(|p| p * h.shares);
        let cost_val = (h.cost_price * h.shares).max(0.0);
        let total_pnl = market_val.map(|mv| mv - cost_val);
        let prev_val = match (market_val, day_pnl) {
            (Some(mv), Some(dp)) => Some((mv - dp).max(0.0)),
            _ => None,
        };

        if let Some(dp) = day_pnl {
            sum_day_pnl += dp;
            has_day_pnl = true;
            if let Some(pv) = prev_val {
                sum_prev_val += pv;
            }
        }
        if let Some(mv) = market_val {
            sum_market_val += mv;
            has_market_val = true;
            if let Some(tp) = total_pnl {
                sum_cum_pnl += tp;
                sum_cost_for_cum += cost_val;
            }
        }

        rows.push(HoldingPnlEntry {
            id: h.id.clone(),
            name,
            shares: h.shares,
            pct_change,
            day_pnl,
        });
    }

    rows.sort_by(|a, b| {
        let ka = a.day_pnl.map(f64::abs).unwrap_or(-1.0);
        let kb = b.day_pnl.map(f64::abs).unwrap_or(-1.0);
        kb.total_cmp(&ka)
    });

    let total_day_pnl = has_day_pnl.then_some(sum_day_pnl);
    let total_day_pct = match (total_day_pnl, sum_prev_val) {
        (Some(dp), pv) if pv > 1e-6 => Some(dp / pv * 100.0),
        _ => None,
    };
    let total_market_val = has_market_val.then_some(sum_market_val);
    let total_cum_pnl = has_market_val.then_some(sum_cum_pnl);
    let total_cum_pct = match (total_cum_pnl, sum_cost_for_cum) {
        (Some(tp), cv) if cv > 1e-6 => Some(tp / cv * 100.0),
        _ => None,
    };

    DailyPnlSummary {
        rows,
        total_day_pnl,
        total_day_pct,
        total_market_val,
        total_cum_pnl,
        total_cum_pct,
    }
}
