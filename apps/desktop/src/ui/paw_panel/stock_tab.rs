//! 百宝袋「今日行情」分页：
//! - 未启用引导卡（零描边雾蓝主强调胶囊）
//! - 首页：顶部三大指数概览条 + 三子页签（我的自选 / 我的持仓 / 当日收益）+ 刷新与雾蓝「+ 添加」操作栏
//! - 添加页：单条搜索（含 `000001` 本地歧义消歧与严格中文 IME 保护）与多行批量粘贴实时预览导入
//! - 详情页：左侧极简箭头返回 + 完整股名与大写空格代码 + 右侧突出报价/涨跌幅胶囊 + 雾蓝周期切换栏与同行均线数值 + 去框化双区图表（高低点斜引线标注、成交量与共用日期轴）

use super::*;
use crate::assist::stock_watch::{
    default_indices, BatchPasteEntry, DailyBar, DataFreshness, IntradayPoint, IntradaySeries,
    KlinePeriod, KlineSeries, QuoteSnapshot, QuoteStatus, SearchCandidate, SecurityId,
    StockColorScheme, StockHolding, StockStateSnapshot, VolumeUnit,
};
use crate::ui::island_paint::page_domain_colors;
use crate::ui::theme::{tfont, tfont_w, tjob, Surface, TypeRole};
use super::tab_helpers::fit_single_line_galley;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StockSubview {
    #[default]
    Home,
    Add,
    Detail(SecurityId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StockHomeTab {
    #[default]
    Watchlist,
    Holdings,
    DailyPnl,
}

impl StockHomeTab {
    pub const ALL: [Self; 3] = [Self::Watchlist, Self::Holdings, Self::DailyPnl];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Watchlist => "我的自选",
            Self::Holdings => "我的持仓",
            Self::DailyPnl => "当日收益",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HoldingEditorState {
    pub selected_id: Option<SecurityId>,
    pub query_draft: String,
    pub last_query: String,
    pub shares_draft: String,
    pub cost_draft: String,
    pub error: Option<String>,
    pub editing_existing: bool,
    pub focus_first: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StockChartMode {
    Intraday,
    #[default]
    Day,
    Week,
    Month,
}

impl StockChartMode {
    pub const ALL: [Self; 4] = [Self::Intraday, Self::Day, Self::Week, Self::Month];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Intraday => "分时",
            Self::Day => "日K",
            Self::Week => "周K",
            Self::Month => "月K",
        }
    }

    pub const fn kline_period(self) -> Option<KlinePeriod> {
        match self {
            Self::Intraday => None,
            Self::Day => Some(KlinePeriod::Day),
            Self::Week => Some(KlinePeriod::Week),
            Self::Month => Some(KlinePeriod::Month),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StockTabUiState {
    pub subview: StockSubview,
    pub home_tab: StockHomeTab,
    pub chart_mode: StockChartMode,
    pub home_scroll_offset: f32,
    pub focused_row_index: Option<usize>,
    pub active_kline_gen: u64,
    pub hover_bar_index: Option<usize>,
    hover_from_keyboard: bool,
    pub add_input_draft: String,
    pub last_searched_query: String,
    pub batch_paste_mode: bool,
    pub batch_paste_draft: String,
    pub pending_kline_request: Option<SecurityId>,
    pub holding_editor: Option<HoldingEditorState>,
    restore_home_scroll: bool,
    focus_add_input: bool,
    add_feedback: Option<String>,
}

impl StockTabUiState {
    pub fn reset_ephemeral(&mut self) {
        self.hover_bar_index = None;
        self.hover_from_keyboard = false;
    }

    pub fn return_home(&mut self) {
        self.subview = StockSubview::Home;
        self.restore_home_scroll = true;
        self.reset_ephemeral();
    }

    fn open_add(&mut self) {
        self.subview = StockSubview::Add;
        self.focus_add_input = true;
        self.add_feedback = None;
    }

    fn open_detail(&mut self, id: SecurityId, row_index: Option<usize>) {
        if let Some(idx) = row_index {
            self.focused_row_index = Some(idx);
        }
        self.subview = StockSubview::Detail(id);
        self.reset_ephemeral();
    }

    fn open_new_holding_editor(&mut self) {
        self.home_tab = StockHomeTab::Holdings;
        self.holding_editor = Some(HoldingEditorState {
            shares_draft: "100".to_owned(),
            focus_first: true,
            ..Default::default()
        });
    }

    fn open_edit_holding_editor(&mut self, holding: &StockHolding) {
        self.home_tab = StockHomeTab::Holdings;
        self.holding_editor = Some(HoldingEditorState {
            selected_id: Some(holding.id.clone()),
            shares_draft: format_shares_input(holding.shares),
            cost_draft: format!("{:.2}", holding.cost_price),
            editing_existing: true,
            focus_first: true,
            ..Default::default()
        });
    }
}

#[inline]
fn opaque_rgb(c: Color32) -> Color32 {
    Color32::from_rgb(c.r(), c.g(), c.b())
}

#[derive(Clone, Copy)]
struct StockPalette {
    is_dark: bool,
    is_liquid_glass: bool,
    surface: Color32,
    divider: Color32,
    hover_fill: Color32,
    card_bg: Color32,
    card_hover: Color32,
    card_border: Color32,
    chart_divider: Color32,
    axis_text: Color32,
    ma5_line: Color32,
    ma10_line: Color32,
    input_bg: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
    accent: Color32,
    mist_active_bg: Color32,
    mist_active_fg: Color32,
    primary_btn_bg: Color32,
    primary_btn_hover: Color32,
    primary_btn_fg: Color32,
    chip_bg: Color32,
    chip_hover: Color32,
    up_text: Color32,
    down_text: Color32,
    flat_text: Color32,
    up_pill_bg: Color32,
    up_pill_fg: Color32,
    down_pill_bg: Color32,
    down_pill_fg: Color32,
    flat_pill_bg: Color32,
    flat_pill_fg: Color32,
    up_candle: Color32,
    down_candle: Color32,
    flat_candle: Color32,
    pin_bg: Color32,
    pin_fg: Color32,
    warn_fg: Color32,
    danger_bg: Color32,
    danger_hover: Color32,
    danger_fg: Color32,
    grid_line: Color32,
    hairline: Color32,
    vwap_line: Color32,
    crosshair: Color32,
    hud_bg: Color32,
    hud_border: Color32,
    hud_text_primary: Color32,
    hud_text_secondary: Color32,
    hud_up: Color32,
    hud_down: Color32,
    hud_flat: Color32,
}

impl StockPalette {
    fn resolve(skin: &DesktopSkinPalette, scheme: StockColorScheme) -> Self {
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

    fn trend_text(&self, pct: Option<f64>) -> Color32 {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => self.up_text,
            Some(p) if p.is_finite() && p <= -0.005 => self.down_text,
            _ => self.flat_text,
        }
    }

    fn hud_trend_text(&self, pct: Option<f64>) -> Color32 {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => self.hud_up,
            Some(p) if p.is_finite() && p <= -0.005 => self.hud_down,
            _ => self.hud_flat,
        }
    }

    fn trend_pill(&self, pct: Option<f64>) -> (Color32, Color32) {
        match pct {
            Some(p) if p.is_finite() && p >= 0.005 => (self.up_pill_bg, self.up_pill_fg),
            Some(p) if p.is_finite() && p <= -0.005 => (self.down_pill_bg, self.down_pill_fg),
            _ => (self.flat_pill_bg, self.flat_pill_fg),
        }
    }

    fn candle_color(&self, open: f64, close: f64) -> Color32 {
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

fn format_price(price: Option<f64>) -> String {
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

fn format_price_with_commas(price: Option<f64>) -> String {
    let Some(p) = price.filter(|p| p.is_finite() && *p > 0.0) else {
        return "—".to_owned();
    };
    format_comma_abs(p, 2)
}

fn format_signed_money(val: Option<f64>) -> String {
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

fn format_market_value(val: Option<f64>) -> String {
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

fn format_shares_label(shares: f64) -> String {
    if !shares.is_finite() || shares <= 0.0 {
        return "0股".to_owned();
    }
    if (shares - shares.round()).abs() < 1e-4 {
        format!("{}股", shares.round() as i64)
    } else {
        format!("{shares:.2}股")
    }
}

fn format_shares_input(shares: f64) -> String {
    if (shares - shares.round()).abs() < 1e-4 {
        format!("{}", shares.round() as i64)
    } else {
        format!("{shares:.2}")
    }
}

fn format_spaced_code(id: &SecurityId) -> String {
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

fn format_signed_pct(pct: Option<f64>) -> String {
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

fn format_volume_compact(vol: Option<f64>, unit: VolumeUnit) -> String {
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

fn format_short_date_for_period(iso: &str, period: KlinePeriod) -> &str {
    match period {
        KlinePeriod::Month => iso.get(2..7).unwrap_or(iso),
        KlinePeriod::Day | KlinePeriod::Week => iso.get(5..10).unwrap_or(iso),
    }
}

fn resolve_display_name(id: &SecurityId, quote: Option<&QuoteSnapshot>) -> String {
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

fn merge_search_candidates(query: &str, snap: Option<&StockStateSnapshot>) -> Vec<SearchCandidate> {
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

fn replace_batch_token(draft: &str, raw_token: &str, replacement: &str) -> String {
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

fn compute_crosshair_hud_rect(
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

fn paint_candlestick_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    pal: StockPalette,
    s: f32,
) {
    let u = size / 24.0;
    let wick_w = (1.3 * s).max(1.0);
    let candles = [
        (-6.2 * u, -6.5 * u, 6.5 * u, -2.5 * u, 3.8 * u, pal.down_candle),
        (0.0, -9.0 * u, 5.2 * u, -5.8 * u, 1.8 * u, pal.up_candle),
        (6.2 * u, -4.5 * u, 8.2 * u, -1.6 * u, 5.4 * u, pal.up_candle),
    ];
    for (dx, high, low, top, bot, col) in candles {
        let x = center.x + dx;
        painter.line_segment(
            [Pos2::new(x, center.y + high), Pos2::new(x, center.y + low)],
            Stroke::new(wick_w, col),
        );
        let body = Rect::from_min_max(
            Pos2::new(x - 2.0 * u, center.y + top),
            Pos2::new(x + 2.0 * u, center.y + bot),
        );
        painter.rect_filled(body, 1.0 * u, col);
    }
}

fn paint_search_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let r = size * 0.34;
    let c = center + Vec2::new(-size * 0.10, -size * 0.10);
    let st = Stroke::new((1.25 * s).max(1.0), color);
    painter.circle_stroke(c, r, st);
    let start = c + Vec2::splat(r * 0.72);
    let end = start + Vec2::splat(size * 0.26);
    painter.line_segment([start, end], st);
}

#[inline]
fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

fn paint_refresh_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle_offset: f32,
    color: Color32,
    s: f32,
) {
    let st = Stroke::new((1.25 * s).clamp(1.05, 1.65), color);
    let start_a = -std::f32::consts::FRAC_PI_4 + angle_offset;
    let sweep = std::f32::consts::TAU * 0.78;
    let steps = 18usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start_a + sweep * (i as f32 / steps as f32);
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    let tip = *pts.last().unwrap_or(&center);
    let end_a = start_a + sweep;
    // Tangent along clockwise arc at end_a is (-sin(end_a), cos(end_a))
    let tx = -end_a.sin();
    let ty = end_a.cos();
    let nx = end_a.cos();
    let ny = end_a.sin();
    let head = radius * 0.56;
    let wing_a = Pos2::new(
        tip.x - tx * head + nx * head * 0.45,
        tip.y - ty * head + ny * head * 0.45,
    );
    let wing_b = Pos2::new(
        tip.x - tx * head * 0.85 - nx * head * 0.65,
        tip.y - ty * head * 0.85 - ny * head * 0.65,
    );
    painter.add(egui::Shape::line(pts, st));
    painter.add(egui::Shape::line(vec![wing_a, tip, wing_b], st));
}

fn paint_edit_pencil_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.15 * s).clamp(0.95, 1.5), color);
    // Diagonal body from bottom-left to top-right
    let p_bl = Pos2::new(center.x - 3.6 * u, center.y + 3.6 * u);
    let p_tr = Pos2::new(center.x + 3.4 * u, center.y - 3.4 * u);
    let body = vec![
        Pos2::new(center.x - 1.4 * u, center.y + 3.6 * u),
        p_bl,
        Pos2::new(center.x - 3.6 * u, center.y + 1.4 * u),
        Pos2::new(center.x + 1.6 * u, center.y - 3.8 * u),
        Pos2::new(center.x + 3.8 * u, center.y - 1.6 * u),
        Pos2::new(center.x - 1.4 * u, center.y + 3.6 * u),
    ];
    painter.add(egui::Shape::line(body, st));
    // Subtle collar near tip
    let _ = p_tr;
    painter.line_segment(
        [
            Pos2::new(center.x + 0.5 * u, center.y - 2.6 * u),
            Pos2::new(center.x + 2.6 * u, center.y - 0.5 * u),
        ],
        Stroke::new((0.95 * s).max(0.85), color),
    );
}

fn paint_stock_back_arrow(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.5 * s).clamp(1.2, 2.0), color);
    painter.line_segment(
        [
            Pos2::new(center.x + 4.3 * u, center.y),
            Pos2::new(center.x - 3.4 * u, center.y),
        ],
        st,
    );
    let head = vec![
        Pos2::new(center.x - 0.5 * u, center.y - 3.5 * u),
        Pos2::new(center.x - 4.1 * u, center.y),
        Pos2::new(center.x - 0.5 * u, center.y + 3.5 * u),
    ];
    painter.add(egui::Shape::line(head, st));
}

fn paint_stock_chevron_left(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size / 12.0;
    let st = Stroke::new((1.55 * s).clamp(1.25, 2.1), color);
    let pts = vec![
        Pos2::new(center.x + 1.8 * u, center.y - 3.6 * u),
        Pos2::new(center.x - 2.0 * u, center.y),
        Pos2::new(center.x + 1.8 * u, center.y + 3.6 * u),
    ];
    painter.add(egui::Shape::line(pts, st));
}

fn holding_save_button_colors(pal: StockPalette, ready: bool, hovered: bool) -> (Color32, Color32) {
    if ready {
        let bg = opaque_rgb(if hovered {
            mix_rgb(
                pal.accent,
                if pal.is_dark { Color32::WHITE } else { Color32::BLACK },
                0.08,
            )
        } else {
            pal.accent
        });
        let dark_ink = Color32::from_rgb(0x0E, 0x17, 0x20);
        let light_ink = Color32::WHITE;
        let base_ink = if crate::ui::theme::wcag_contrast(dark_ink, bg)
            >= crate::ui::theme::wcag_contrast(light_ink, bg)
        {
            dark_ink
        } else {
            light_ink
        };
        let fg = ensure_contrast_over(base_ink, bg, 4.6);
        (bg, fg)
    } else {
        let bg = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_muted,
            if hovered { 0.30 } else { 0.24 },
        ));
        let fg = ensure_contrast_over(pal.text_secondary, bg, 4.5);
        (bg, fg)
    }
}

fn compute_sma(all_bars: &[DailyBar], visible_start: usize, period: usize) -> Vec<Option<f64>> {
    let n = all_bars.len();
    if period == 0 || visible_start >= n {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n - visible_start);
    for idx in visible_start..n {
        if idx + 1 < period {
            out.push(None);
            continue;
        }
        let window = &all_bars[(idx + 1 - period)..=idx];
        let mut sum = 0.0;
        let mut valid = true;
        for b in window {
            if b.close.is_finite() {
                sum += b.close;
            } else {
                valid = false;
                break;
            }
        }
        out.push(valid.then_some(sum / period as f64));
    }
    out
}

fn paint_ma_curve(
    painter: &egui::Painter,
    vals: &[Option<f64>],
    bar_x: impl Fn(usize) -> f32,
    price_to_y: impl Fn(f64) -> f32,
    stroke: Stroke,
) {
    let mut seg: Vec<Pos2> = Vec::with_capacity(vals.len());
    for (i, val) in vals.iter().enumerate() {
        if let Some(p) = val.filter(|v| v.is_finite()) {
            let pt = Pos2::new(bar_x(i), price_to_y(p));
            if pt.x.is_finite() && pt.y.is_finite() {
                seg.push(pt);
            }
        } else if seg.len() >= 2 {
            painter.add(egui::Shape::line(std::mem::take(&mut seg), stroke));
        } else {
            seg.clear();
        }
    }
    if seg.len() >= 2 {
        painter.add(egui::Shape::line(seg, stroke));
    }
}

fn paint_dashed_hline(
    painter: &egui::Painter,
    x_range: egui::Rangef,
    y: f32,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    if !y.is_finite() || !x_range.min.is_finite() || !x_range.max.is_finite() {
        return;
    }
    let step = (dash + gap).max(1.0);
    let mut x = x_range.min;
    while x < x_range.max {
        let x2 = (x + dash).min(x_range.max);
        painter.line_segment([Pos2::new(x, y), Pos2::new(x2, y)], stroke);
        x += step;
    }
}

fn paint_dashed_vline(
    painter: &egui::Painter,
    x: f32,
    y_range: egui::Rangef,
    dash: f32,
    gap: f32,
    stroke: Stroke,
) {
    if !x.is_finite() || !y_range.min.is_finite() || !y_range.max.is_finite() {
        return;
    }
    let step = (dash + gap).max(1.0);
    let mut y = y_range.min;
    while y < y_range.max {
        let y2 = (y + dash).min(y_range.max);
        painter.line_segment([Pos2::new(x, y), Pos2::new(x, y2)], stroke);
        y += step;
    }
}

fn paint_area_fill(
    painter: &egui::Painter,
    pts: &[Pos2],
    bottom_y: f32,
    top_color: Color32,
    bottom_color: Color32,
) {
    if pts.len() < 2 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    mesh.vertices.reserve(pts.len() * 2);
    mesh.indices.reserve((pts.len() - 1) * 6);
    for (i, &p) in pts.iter().enumerate() {
        let base_idx = (i * 2) as u32;
        mesh.colored_vertex(p, top_color);
        mesh.colored_vertex(Pos2::new(p.x, bottom_y), bottom_color);
        if i > 0 {
            let prev = base_idx - 2;
            mesh.add_triangle(prev, prev + 1, base_idx);
            mesh.add_triangle(prev + 1, base_idx + 1, base_idx);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_trash_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let u = size / 12.0;
    let st = Stroke::new((1.15 * s).max(0.95), color);
    // Lid bar
    painter.line_segment(
        [
            Pos2::new(center.x - 4.2 * u, center.y - 3.0 * u),
            Pos2::new(center.x + 4.2 * u, center.y - 3.0 * u),
        ],
        st,
    );
    // Lid handle
    painter.line_segment(
        [
            Pos2::new(center.x - 1.6 * u, center.y - 4.6 * u),
            Pos2::new(center.x + 1.6 * u, center.y - 4.6 * u),
        ],
        st,
    );
    // Tapered bin outline
    let bin = vec![
        Pos2::new(center.x - 3.3 * u, center.y - 3.0 * u),
        Pos2::new(center.x - 2.7 * u, center.y + 4.2 * u),
        Pos2::new(center.x + 2.7 * u, center.y + 4.2 * u),
        Pos2::new(center.x + 3.3 * u, center.y - 3.0 * u),
    ];
    painter.add(egui::Shape::line(bin, st));
    // Inner subtle vertical ribs
    let rib_st = Stroke::new((0.95 * s).max(0.85), color);
    for dx in [-1.15 * u, 1.15 * u] {
        painter.line_segment(
            [
                Pos2::new(center.x + dx, center.y - 1.1 * u),
                Pos2::new(center.x + dx * 0.9, center.y + 2.4 * u),
            ],
            rib_st,
        );
    }
}

fn paint_intraday_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    intraday: Option<&IntradaySeries>,
    trend_col: Color32,
    pal: StockPalette,
    s: f32,
) {
    let sp = painter.with_clip_rect(rect);
    let points = intraday.map_or(&[][..], |series| series.points.as_slice());
    if points.len() < 2 {
        let faint = Color32::from_rgba_unmultiplied(
            pal.text_muted.r(),
            pal.text_muted.g(),
            pal.text_muted.b(),
            84,
        );
        paint_dashed_hline(
            &sp,
            rect.x_range(),
            rect.center().y,
            2.8 * s,
            2.4 * s,
            Stroke::new((0.85 * s).max(0.8), faint),
        );
        return;
    }

    let pre_close = intraday
        .map(|series| series.pre_close)
        .filter(|p| p.is_finite() && *p > 0.0)
        .unwrap_or(points[0].price);

    let mut raw_min = pre_close;
    let mut raw_max = pre_close;
    for pt in points {
        if pt.price.is_finite() {
            raw_min = raw_min.min(pt.price);
            raw_max = raw_max.max(pt.price);
        }
    }
    let (y_min, y_max) = if (raw_max - raw_min).abs() < 1e-6 {
        let pad = (pre_close.abs() * 0.005).max(0.02);
        (pre_close - pad, pre_close + pad)
    } else {
        let pad = (raw_max - raw_min) * 0.10;
        (raw_min - pad, raw_max + pad)
    };

    let pad_y = 1.5 * s;
    let usable_h = (rect.height() - pad_y * 2.0).max(4.0);
    let price_to_y = |p: f64| -> f32 {
        let ratio = ((p - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32;
        rect.bottom() - pad_y - ratio * usable_h
    };

    // Dotted/dashed pre_close reference line
    let ref_y = price_to_y(pre_close);
    let ref_col = Color32::from_rgba_unmultiplied(
        pal.text_muted.r(),
        pal.text_muted.g(),
        pal.text_muted.b(),
        108,
    );
    paint_dashed_hline(
        &sp,
        rect.x_range(),
        ref_y,
        2.2 * s,
        2.0 * s,
        Stroke::new((0.8 * s).max(0.75), ref_col),
    );

    let n = points.len();
    let denom = (n - 1).max(1) as f32;
    let mut pts = Vec::with_capacity(n);
    for (i, pt) in points.iter().enumerate() {
        let x = rect.left() + (i as f32 / denom) * rect.width();
        let y = price_to_y(pt.price);
        pts.push(Pos2::new(x, y));
    }

    let ribbon_col = Color32::from_rgba_unmultiplied(trend_col.r(), trend_col.g(), trend_col.b(), 26);
    paint_area_fill(&sp, &pts, rect.bottom(), ribbon_col, ribbon_col);
    sp.add(egui::Shape::line(
        pts,
        Stroke::new((1.25 * s).max(1.0), trend_col),
    ));
}

#[allow(clippy::too_many_arguments)]
fn stock_primary_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    role: TypeRole,
    pal: StockPalette,
    enabled: bool,
    s: f32,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, id, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let pressed = enabled && resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let (bg, fg) = if !enabled {
            (pal.chip_bg, pal.text_muted)
        } else if resp.hovered() || resp.has_focus() {
            (pal.primary_btn_hover, pal.primary_btn_fg)
        } else {
            (pal.primary_btn_bg, pal.primary_btn_fg)
        };
        // Zero rect_stroke on primary accent buttons!
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line_galley(
            ui.painter(),
            label,
            tfont_w(Surface::Panel, role, Weight::Medium, s),
            fg,
            (draw.width() - 6.0 * s).max(12.0),
        );
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn stock_neutral_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    role: TypeRole,
    active: bool,
    danger: bool,
    enabled: bool,
    pal: StockPalette,
    s: f32,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, id, sense);
    if enabled {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let pressed = enabled && resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.4 * s) } else { rect };
        let hovered = enabled && (resp.hovered() || resp.has_focus());
        let (bg, fg) = if !enabled {
            (pal.chip_bg, pal.text_muted)
        } else if danger {
            (
                if hovered { pal.danger_hover } else { pal.danger_bg },
                pal.danger_fg,
            )
        } else if active {
            (pal.pin_bg, pal.pin_fg)
        } else if hovered {
            (pal.chip_hover, pal.text_primary)
        } else {
            (pal.chip_bg, pal.text_secondary)
        };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line_galley(
            ui.painter(),
            label,
            tfont_w(
                Surface::Panel,
                role,
                if active { Weight::Bold } else { Weight::Medium },
                s,
            ),
            fg,
            (draw.width() - 6.0 * s).max(10.0),
        );
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

fn measure_pill_w(
    ui: &egui::Ui,
    label: &str,
    role: TypeRole,
    weight: Weight,
    pad_x: f32,
    s: f32,
) -> f32 {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        Color32::WHITE,
    );
    g.size().x + pad_x * 2.0
}

fn configure_floating_scroll_style(ui: &mut egui::Ui, pal: StockPalette, s: f32) {
    let style = ui.style_mut();
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    let bar_w = (3.0 * s).max(2.2);
    style.spacing.scroll.bar_width = bar_w;
    style.spacing.scroll.floating_width = bar_w;
    style.spacing.scroll.floating_allocated_width = 0.0;
    style.spacing.scroll.bar_inner_margin = 1.5 * s;
    style.spacing.scroll.bar_outer_margin = 0.5 * s;
    style.visuals.widgets.inactive.bg_fill = pal.text_secondary.gamma_multiply(0.30);
    style.visuals.widgets.hovered.bg_fill = pal.text_secondary.gamma_multiply(0.55);
    style.visuals.widgets.active.bg_fill = pal.accent.gamma_multiply(0.75);
}

#[derive(Clone, Copy)]
struct WatchlistColumns {
    left_x: f32,
    left_max_x: f32,
    spark_x: Option<(f32, f32)>,
    price_right_x: f32,
    pct_left_x: f32,
    pct_w: f32,
    del_left_x: f32,
    del_sz: f32,
}

impl WatchlistColumns {
    fn compute(row_w: f32, s: f32) -> Self {
        let del_sz = 17.0 * s;
        let del_left_x = (row_w - del_sz - 1.0 * s).max(40.0 * s);
        let pct_w = if row_w < 305.0 * s { 52.0 * s } else { 58.0 * s };
        let pct_right_x = (del_left_x - 3.0 * s).max(pct_w);
        let pct_left_x = (pct_right_x - pct_w).max(0.0);
        let price_right_x = (pct_left_x - 8.0 * s).max(40.0 * s);
        let price_reserve = if row_w < 305.0 * s { 46.0 * s } else { 54.0 * s };
        let price_min_left = (price_right_x - price_reserve).max(40.0 * s);
        let left_x = 4.0 * s;

        let preferred_left_w = ((price_min_left - left_x) * 0.48).clamp(74.0 * s, 118.0 * s);
        let spark_avail = price_min_left - (left_x + preferred_left_w) - 10.0 * s;
        let (left_max_x, spark_x) = if spark_avail >= 34.0 * s {
            let spark_w = spark_avail.min(90.0 * s);
            let spark_r = price_min_left - 6.0 * s;
            let spark_l = (spark_r - spark_w).max(left_x + 56.0 * s);
            ((spark_l - 6.0 * s).max(left_x + 42.0 * s), Some((spark_l, spark_r)))
        } else {
            ((price_min_left - 6.0 * s).max(left_x + 42.0 * s), None)
        };

        Self {
            left_x,
            left_max_x,
            spark_x,
            price_right_x,
            pct_left_x,
            pct_w,
            del_left_x,
            del_sz,
        }
    }
}

struct HoldingPnlEntry {
    id: SecurityId,
    name: String,
    shares: f64,
    pct_change: Option<f64>,
    day_pnl: Option<f64>,
}

struct DailyPnlSummary {
    rows: Vec<HoldingPnlEntry>,
    total_day_pnl: Option<f64>,
    total_day_pct: Option<f64>,
    total_market_val: Option<f64>,
    total_cum_pnl: Option<f64>,
    total_cum_pct: Option<f64>,
}

fn compute_daily_pnl_summary(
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

impl PawPanelState {
    pub(super) fn render_tab_stock(
        &mut self,
        ui: &mut egui::Ui,
        body: &mut PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) -> bool {
        if let Some(id) = self.stock_state.pending_kline_request.take() {
            out.commands.push(StageCommand::RequestStockKline(id.clone()));
            out.commands.push(StageCommand::RequestStockIntraday(id));
        }

        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let pal = StockPalette::resolve(&skin, body.settings.stock_watch.color_scheme);

        if !body.settings.stock_watch.enabled {
            self.render_stock_disabled(ui, pal, s, out);
            return false;
        }

        let subview = self.stock_state.subview.clone();
        match subview {
            StockSubview::Home => {
                let editing = self.render_stock_home(ui, body, pal, s, out);
                out.editing_text |= editing;
                editing
            }
            StockSubview::Add => {
                self.render_stock_add(ui, body, pal, s, out);
                out.editing_text = true;
                true
            }
            StockSubview::Detail(id) => {
                self.render_stock_detail(ui, body, &id, pal, s, out);
                false
            }
        }
    }

    fn render_stock_disabled(
        &mut self,
        ui: &mut egui::Ui,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(180.0);
        let card_h = (104.0 * s).max(94.0);
        let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());

        if ui.is_rect_visible(card_rect) {
            paint_candlestick_icon(
                ui.painter(),
                Pos2::new(card_rect.center().x, card_rect.top() + 17.0 * s),
                22.0 * s,
                pal,
                s,
            );
            let inner_w = (card_rect.width() - 16.0 * s).max(80.0);
            let title_g = fit_single_line_galley(
                ui.painter(),
                "今日行情未启用",
                tfont(Surface::Panel, TypeRole::Title2, s),
                pal.text_primary,
                inner_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    card_rect.center().x - title_g.size().x * 0.5,
                    card_rect.top() + 31.0 * s,
                ),
                title_g,
                pal.text_primary,
            );

            let sub_job = tjob(
                "开启后查看三大指数、分时走势与多周期 K 线",
                Surface::Panel,
                TypeRole::Callout,
                s,
                pal.text_secondary,
                inner_w,
                2,
            );
            let sub_g = ui.painter().layout_job(sub_job);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    card_rect.center().x - sub_g.size().x * 0.5,
                    card_rect.top() + 52.0 * s,
                ),
                sub_g,
                pal.text_secondary,
            );
        }

        let btn_label = "开启今日行情";
        let btn_h = 24.5 * s;
        let btn_w = measure_pill_w(ui, btn_label, TypeRole::Callout, Weight::Medium, 12.0 * s, s)
            .clamp(84.0 * s, (card_rect.width() - 16.0 * s).max(84.0 * s));
        let btn_rect = Rect::from_center_size(
            Pos2::new(card_rect.center().x, card_rect.bottom() - btn_h * 0.5 - 2.0 * s),
            Vec2::new(btn_w, btn_h),
        );
        if stock_primary_pill(
            ui,
            btn_rect,
            ui.make_persistent_id("stock_enable_cta"),
            btn_label,
            TypeRole::Callout,
            pal,
            true,
            s,
        )
        .clicked()
        {
            out.commands.push(StageCommand::SetStockWatchEnabled(true));
        }
    }

    fn render_stock_home(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        let avail_w = ui.available_width().max(180.0);
        // 1. Unified 3-Index Overview Strip + Sub-Tab Bar + 4-row table body (matching 图1 proportions)
        let narrow_indices = avail_w < 310.0 * s;
        let strip_h = if narrow_indices { 46.0 * s } else { 39.0 * s };
        let sec_gap = 5.0 * s;
        let sec_h = 23.5 * s;
        let list_gap = 3.0 * s;
        let col_hdr_h = 17.0 * s;
        let row_h = 31.0 * s;
        let row_gap = 1.0 * s;
        let visible_rows = 4_usize;
        let list_h = col_hdr_h + 1.5 * s + visible_rows as f32 * row_h + (visible_rows - 1) as f32 * row_gap;
        let body_h = strip_h + sec_gap + sec_h + list_gap + list_h;
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let snap = self.stock_snapshot.clone();
        let snap_ref = snap.as_deref();
        let cfg = &body.settings.stock_watch;

        if self.stock_state.holding_editor.is_some() {
            return self.render_stock_holding_composer(ui, body_rect, cfg, snap_ref, pal, s, out);
        }

        let strip_rect = Rect::from_min_size(body_rect.min, Vec2::new(avail_w, strip_h));
        self.render_stock_index_strip(ui, strip_rect, narrow_indices, snap_ref, pal, s, out);

        // 2. Sub-Tab Navigation Bar: Left [我的自选 | 我的持仓 | 当日收益] | Right [↻] [+ 添加]
        let sec_top = strip_rect.bottom() + sec_gap;
        let sec_rect = Rect::from_min_size(
            Pos2::new(body_rect.left(), sec_top),
            Vec2::new(avail_w, sec_h),
        );

        let btn_h = 20.0 * s;
        let add_label = "+ 添加";
        let add_w = measure_pill_w(ui, add_label, TypeRole::Caption, Weight::Medium, 8.5 * s, s);
        let add_rect = Rect::from_min_size(
            Pos2::new(sec_rect.right() - add_w, sec_rect.center().y - btn_h * 0.5 - 0.5 * s),
            Vec2::new(add_w, btn_h),
        );
        if stock_primary_pill(
            ui,
            add_rect,
            ui.make_persistent_id("stock_home_add_btn"),
            add_label,
            TypeRole::Caption,
            pal,
            true,
            s,
        )
        .clicked()
        {
            match self.stock_state.home_tab {
                StockHomeTab::Watchlist => {
                    self.stock_state.open_add();
                }
                StockHomeTab::Holdings => {
                    if self.stock_state.holding_editor.is_some() {
                        self.stock_state.holding_editor = None;
                    } else {
                        self.stock_state.open_new_holding_editor();
                    }
                }
                StockHomeTab::DailyPnl => {
                    self.stock_state.open_new_holding_editor();
                }
            }
        }

        // Compact rounded icon-only refresh button [↻]
        let refreshing = snap_ref.is_some_and(|sn| sn.refreshing);
        let ref_sz = btn_h;
        let ref_rect = Rect::from_min_size(
            Pos2::new(add_rect.left() - 5.0 * s - ref_sz, add_rect.top()),
            Vec2::splat(ref_sz),
        );
        let ref_sense = if refreshing { Sense::hover() } else { Sense::click() };
        let mut ref_resp = ui.interact(
            ref_rect,
            ui.make_persistent_id("stock_home_refresh_btn"),
            ref_sense,
        );
        if !refreshing {
            ref_resp = ref_resp.on_hover_cursor(CursorIcon::PointingHand);
        }
        ref_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, !refreshing, "刷新行情")
        });
        if ui.is_rect_visible(ref_rect) {
            let hovered = !refreshing && (ref_resp.hovered() || ref_resp.has_focus());
            let pressed = !refreshing && ref_resp.is_pointer_button_down_on();
            let draw_r = if pressed { ref_rect.shrink(0.4 * s) } else { ref_rect };
            let rad = 6.0 * s;
            let fill = if hovered { pal.card_hover } else { pal.card_bg };
            ui.painter().rect_filled(draw_r, rad, fill);
            ui.painter().rect_stroke(
                draw_r,
                rad,
                Stroke::new((1.0_f32 * s).max(1.0_f32), pal.card_border),
                StrokeKind::Inside,
            );
            let angle = if refreshing && !body.settings.paw_reduce_motion {
                ui.ctx().request_repaint();
                (ui.ctx().input(|i| i.time) as f32 * 4.5) % std::f32::consts::TAU
            } else {
                0.0
            };
            let icon_col = if refreshing {
                pal.accent
            } else if hovered {
                pal.text_primary
            } else {
                pal.text_secondary
            };
            paint_refresh_glyph(ui.painter(), draw_r.center(), 4.6 * s, angle, icon_col, s);
        }
        if ref_resp.clicked() && !refreshing {
            out.commands.push(StageCommand::RefreshStockWatch);
        }

        // Bottom hairline across the sub-tab bar
        if ui.is_rect_visible(sec_rect) {
            ui.painter().hline(
                sec_rect.x_range(),
                sec_rect.bottom(),
                Stroke::new((0.85 * s).clamp(0.8, 1.0), pal.hairline),
            );
        }

        // Left side: 3 interactive sub-tabs (我的自选 | 我的持仓 | 当日收益), NO count badge
        let tabs_right_limit = (ref_rect.left() - 6.0 * s).max(sec_rect.left() + 80.0 * s);
        let tab_compact = (tabs_right_limit - sec_rect.left()) < 176.0 * s;
        let tab_role = if tab_compact { TypeRole::Callout } else { TypeRole::Body };
        let tab_gap = if tab_compact { 8.0 * s } else { 12.0 * s };
        let mut tx = sec_rect.left() + 1.0 * s;
        for tab in StockHomeTab::ALL {
            let active = self.stock_state.home_tab == tab;
            let measure_g = ui.painter().layout_no_wrap(
                tab.label().to_owned(),
                tfont_w(
                    Surface::Panel,
                    tab_role,
                    if active { Weight::Bold } else { Weight::Medium },
                    s,
                ),
                pal.text_primary,
            );
            let tw = measure_g.size().x.min((tabs_right_limit - tx).max(0.0));
            if tw < 16.0 * s {
                break;
            }
            let tab_rect = Rect::from_min_size(Pos2::new(tx, sec_rect.top()), Vec2::new(tw, sec_h));
            let resp = ui
                .interact(
                    tab_rect.expand2(Vec2::new(3.0 * s, 0.0)),
                    ui.make_persistent_id(("stock_home_subtab", tab.label())),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, tab.label())
            });
            if ui.is_rect_visible(tab_rect) {
                let hovered = resp.hovered() || resp.has_focus();
                let fg = if active || hovered {
                    pal.text_primary
                } else {
                    pal.text_secondary
                };
                let g = fit_single_line_galley(
                    ui.painter(),
                    tab.label(),
                    tfont_w(
                        Surface::Panel,
                        tab_role,
                        if active { Weight::Bold } else { Weight::Medium },
                        s,
                    ),
                    fg,
                    tw + 1.0,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        tab_rect.left(),
                        tab_rect.center().y - g.size().y * 0.5 - 1.0 * s,
                    ),
                    g,
                    fg,
                );
                if active {
                    let ind_h = (2.1 * s).clamp(1.8, 2.6);
                    let ind_inset = 1.5 * s;
                    let ind_rect = Rect::from_min_max(
                        Pos2::new(tab_rect.left() + ind_inset, sec_rect.bottom() - ind_h),
                        Pos2::new((tab_rect.right() - ind_inset).max(tab_rect.left() + ind_inset + 6.0 * s), sec_rect.bottom()),
                    );
                    ui.painter()
                        .rect_filled(ind_rect, ind_h * 0.5, pal.mist_active_bg);
                }
            }
            if resp.clicked() && !active {
                self.stock_state.home_tab = tab;
                if tab != StockHomeTab::Holdings {
                    self.stock_state.holding_editor = None;
                }
            }
            tx += tw + tab_gap;
        }

        // 3. Lower Content Area for Active Sub-Tab
        let list_top = sec_rect.bottom() + list_gap;
        let list_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), list_top),
            Pos2::new(body_rect.right(), body_rect.bottom()),
        );

        match self.stock_state.home_tab {
            StockHomeTab::Watchlist => {
                self.render_stock_watchlist_tab(ui, list_rect, cfg, snap_ref, pal, s, out);
                false
            }
            StockHomeTab::Holdings => {
                self.render_stock_holdings_tab(ui, list_rect, cfg, snap_ref, pal, s, out)
            }
            StockHomeTab::DailyPnl => {
                self.render_stock_daily_pnl_tab(ui, list_rect, cfg, snap_ref, pal, s, out);
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_watchlist_tab(
        &mut self,
        ui: &mut egui::Ui,
        list_rect: Rect,
        cfg: &crate::assist::stock_watch::StockWatchConfig,
        snap_ref: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        if cfg.watchlist.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let hint_g = fit_single_line_galley(
                    ui.painter(),
                    "添加关注的沪深个股，点击任意标的查看分时与 K 线",
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    pal.text_muted,
                    (list_rect.width() - 12.0 * s).max(80.0),
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        list_rect.center().x - hint_g.size().x * 0.5,
                        list_rect.center().y - 19.0 * s,
                    ),
                    hint_g,
                    pal.text_muted,
                );
            }
            let cta_label = "添加自选";
            let cta_h = 25.0 * s;
            let cta_w = measure_pill_w(ui, cta_label, TypeRole::Callout, Weight::Medium, 14.0 * s, s)
                .clamp(82.0 * s, (list_rect.width() - 16.0 * s).max(82.0 * s));
            let cta_rect = Rect::from_center_size(
                Pos2::new(list_rect.center().x, list_rect.center().y + 11.0 * s),
                Vec2::new(cta_w, cta_h),
            );
            if stock_primary_pill(
                ui,
                cta_rect,
                ui.make_persistent_id("stock_empty_add_cta"),
                cta_label,
                TypeRole::Callout,
                pal,
                true,
                s,
            )
            .clicked()
            {
                self.stock_state.open_add();
            }
            return;
        }

        let list_w = list_rect.width().max(80.0 * s);
        let cols = WatchlistColumns::compute(list_w, s);

        // Crisp column header row aligned directly over the 4 columns (名称 / 代码 | 分时 | 现价 | 涨跌幅)
        let hdr_h = 17.0 * s;
        let hdr_rect = Rect::from_min_size(list_rect.min, Vec2::new(list_w, hdr_h));
        if ui.is_rect_visible(hdr_rect) {
            let hdr_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let cy = hdr_rect.center().y;
            let x0 = hdr_rect.left();

            let name_h = ui.painter().layout_no_wrap("名称 / 代码".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + cols.left_x, cy - name_h.size().y * 0.5),
                name_h,
                pal.text_muted,
            );
            if let Some((sl, sr)) = cols.spark_x {
                let sp_h = ui.painter().layout_no_wrap("分时".to_owned(), hdr_font.clone(), pal.text_muted);
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(x0 + (sl + sr) * 0.5 - sp_h.size().x * 0.5, cy - sp_h.size().y * 0.5),
                    sp_h,
                    pal.text_muted,
                );
            }
            let pr_h = ui.painter().layout_no_wrap("现价".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + cols.price_right_x - pr_h.size().x, cy - pr_h.size().y * 0.5),
                pr_h,
                pal.text_muted,
            );
            let pct_h = ui.painter().layout_no_wrap("涨跌幅".to_owned(), hdr_font, pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    x0 + cols.pct_left_x + cols.pct_w - pct_h.size().x,
                    cy - pct_h.size().y * 0.5,
                ),
                pct_h,
                pal.text_muted,
            );
            ui.painter().hline(
                hdr_rect.x_range(),
                hdr_rect.bottom(),
                Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
            );
        }

        let scroll_rect = Rect::from_min_max(
            Pos2::new(list_rect.left(), hdr_rect.bottom() + 1.5 * s),
            list_rect.max,
        );
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list_ui.set_clip_rect(ui.clip_rect().intersect(scroll_rect));
        list_ui.spacing_mut().item_spacing.y = 0.0;
        configure_floating_scroll_style(&mut list_ui, pal, s);

        let mut scroll_area = egui::ScrollArea::vertical()
            .id_salt("paw_stock_watchlist_scroll")
            .max_width(list_w)
            .max_height(scroll_rect.height().max(32.0 * s))
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.stock_state.restore_home_scroll) {
            scroll_area = scroll_area.vertical_scroll_offset(self.stock_state.home_scroll_offset);
        }

        let watchlist = cfg.watchlist.clone();
        let pinned_id = cfg.pinned.clone();
        let total = watchlist.len();
        let scroll_out = scroll_area.show(&mut list_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0 * s;
            for (idx, id) in watchlist.iter().enumerate() {
                let quote = snap_ref.and_then(|sn| sn.quotes.get(id));
                let intraday = snap_ref.and_then(|sn| sn.intraday.get(id));
                let is_pinned = pinned_id.as_ref() == Some(id);
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(list_w, 31.0 * s), Sense::hover());
                self.render_stock_watchlist_row(
                    ui,
                    row_rect,
                    cols,
                    idx,
                    idx + 1 < total,
                    id,
                    quote,
                    intraday,
                    is_pinned,
                    pal,
                    s,
                    out,
                );
            }
        });

        self.stock_state.home_scroll_offset = scroll_out.state.offset.y;
        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| list_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_holdings_tab(
        &mut self,
        ui: &mut egui::Ui,
        list_rect: Rect,
        cfg: &crate::assist::stock_watch::StockWatchConfig,
        snap_ref: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| list_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }

        // 1. Empty Holdings State
        if cfg.holdings.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let job = tjob(
                    "记录持仓股数与成本价，自动跟踪持仓与当日收益",
                    Surface::Panel,
                    TypeRole::Callout,
                    s,
                    pal.text_muted,
                    (list_rect.width() - 16.0 * s).max(80.0),
                    2,
                );
                let g = ui.painter().layout_job(job);
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        list_rect.center().x - g.size().x * 0.5,
                        list_rect.center().y - 22.0 * s,
                    ),
                    g,
                    pal.text_muted,
                );
            }
            let cta_label = "添加持仓";
            let cta_h = 25.0 * s;
            let cta_w = measure_pill_w(ui, cta_label, TypeRole::Callout, Weight::Medium, 14.0 * s, s)
                .clamp(82.0 * s, (list_rect.width() - 16.0 * s).max(82.0 * s));
            let cta_rect = Rect::from_center_size(
                Pos2::new(list_rect.center().x, list_rect.center().y + 12.0 * s),
                Vec2::new(cta_w, cta_h),
            );
            if stock_primary_pill(
                ui,
                cta_rect,
                ui.make_persistent_id("stock_holdings_empty_cta"),
                cta_label,
                TypeRole::Callout,
                pal,
                true,
                s,
            )
            .clicked()
            {
                self.stock_state.open_new_holding_editor();
            }
            return false;
        }

        // 3. Non-Empty Holdings List (名称 / 持仓 | 现价 / 市值 | 持仓盈亏)
        let list_w = list_rect.width().max(80.0 * s);
        let act_sz = 16.5 * s;
        let del_left_x = (list_w - act_sz - 1.0 * s).max(60.0 * s);
        let edit_left_x = (del_left_x - act_sz - 2.0 * s).max(40.0 * s);
        let pnl_right_x = (edit_left_x - 4.0 * s).max(40.0 * s);
        let mid_right_x = (pnl_right_x - if list_w < 320.0 * s { 68.0 * s } else { 82.0 * s })
            .max(list_w * 0.44);
        let left_x = 4.0 * s;

        let hdr_h = 17.0 * s;
        let hdr_rect = Rect::from_min_size(list_rect.min, Vec2::new(list_w, hdr_h));
        if ui.is_rect_visible(hdr_rect) {
            let hdr_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let cy = hdr_rect.center().y;
            let x0 = hdr_rect.left();
            let h1 = ui.painter().layout_no_wrap("名称 / 持仓".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + left_x, cy - h1.size().y * 0.5),
                h1,
                pal.text_muted,
            );
            let h2 = ui.painter().layout_no_wrap("现价 / 市值".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + mid_right_x - h2.size().x, cy - h2.size().y * 0.5),
                h2,
                pal.text_muted,
            );
            let h3 = ui.painter().layout_no_wrap("持仓盈亏".to_owned(), hdr_font, pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + pnl_right_x - h3.size().x, cy - h3.size().y * 0.5),
                h3,
                pal.text_muted,
            );
            ui.painter().hline(
                hdr_rect.x_range(),
                hdr_rect.bottom(),
                Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
            );
        }

        let scroll_rect = Rect::from_min_max(
            Pos2::new(list_rect.left(), hdr_rect.bottom() + 1.5 * s),
            list_rect.max,
        );
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list_ui.set_clip_rect(ui.clip_rect().intersect(scroll_rect));
        list_ui.spacing_mut().item_spacing.y = 0.0;
        configure_floating_scroll_style(&mut list_ui, pal, s);

        let holdings = cfg.holdings.clone();
        let total = holdings.len();
        let mut edit_target: Option<StockHolding> = None;
        let _ = egui::ScrollArea::vertical()
            .id_salt("paw_stock_holdings_scroll")
            .max_width(list_w)
            .max_height(scroll_rect.height().max(32.0 * s))
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0 * s;
                for (idx, h) in holdings.iter().enumerate() {
                    let (row, _) =
                        ui.allocate_exact_size(Vec2::new(list_w, 32.0 * s), Sense::hover());
                    let x0 = row.left();
                    let del_rect = Rect::from_min_size(
                        Pos2::new(x0 + del_left_x, row.center().y - act_sz * 0.5),
                        Vec2::splat(act_sz),
                    );
                    let edit_rect = Rect::from_min_size(
                        Pos2::new(x0 + edit_left_x, row.center().y - act_sz * 0.5),
                        Vec2::splat(act_sz),
                    );
                    let main_rect = Rect::from_min_max(
                        row.min,
                        Pos2::new((edit_rect.left() - 2.0 * s).max(row.left() + 40.0 * s), row.bottom()),
                    );

                    let quote = snap_ref.and_then(|sn| sn.quotes.get(&h.id));
                    let name = resolve_display_name(&h.id, quote);
                    let main_resp = ui
                        .interact(
                            main_rect,
                            ui.make_persistent_id(("stock_holding_row", h.id.canonical())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    main_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &name)
                    });
                    let edit_resp = ui
                        .interact(
                            edit_rect,
                            ui.make_persistent_id(("stock_holding_edit", h.id.canonical())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    edit_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "编辑持仓")
                    });
                    let del_resp = ui
                        .interact(
                            del_rect,
                            ui.make_persistent_id(("stock_holding_delete", h.id.canonical())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    del_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "删除持仓")
                    });

                    let hovered = main_resp.hovered()
                        || edit_resp.hovered()
                        || del_resp.hovered()
                        || edit_resp.has_focus()
                        || del_resp.has_focus()
                        || ui.rect_contains_pointer(row);

                    if ui.is_rect_visible(row) {
                        if hovered {
                            ui.painter().rect_filled(row, 6.5 * s, pal.card_hover);
                        }

                        let is_suspended = quote.is_some_and(|q| q.status == QuoteStatus::Suspended);
                        let price_opt = quote
                            .and_then(|q| if is_suspended { q.pre_close.or(q.price) } else { q.price })
                            .filter(|p| p.is_finite() && *p > 0.0);
                        let mv_opt = price_opt.map(|p| p * h.shares);
                        let cost_val = (h.cost_price * h.shares).max(0.0);
                        let total_pnl = mv_opt.map(|mv| mv - cost_val);
                        let return_pct = match (total_pnl, cost_val) {
                            (Some(tp), cv) if cv > 1e-6 => Some(tp / cv * 100.0),
                            _ => None,
                        };

                        // Col 1: Bold name + muted "100股 · 成本420.00"
                        let mid_col_reserve = if list_w < 320.0 * s { 54.0 * s } else { 66.0 * s };
                        let left_max_x = (x0 + mid_right_x - mid_col_reserve - 4.0 * s)
                            .max(x0 + left_x + 48.0 * s);
                        let left_w = (left_max_x - (x0 + left_x)).max(24.0 * s);
                        let lp = ui.painter().with_clip_rect(Rect::from_min_max(
                            Pos2::new(x0 + left_x, row.top()),
                            Pos2::new(left_max_x, row.bottom()),
                        ));
                        let name_g = fit_single_line_galley(
                            &lp,
                            &name,
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            pal.text_primary,
                            left_w,
                        );
                        paint_crisp_galley(
                            &lp,
                            Pos2::new(x0 + left_x, row.top() + 2.0 * s),
                            name_g,
                            pal.text_primary,
                        );
                        let sub_str = format!("{} · 成本{:.2}", format_shares_label(h.shares), h.cost_price);
                        let sub_g = fit_single_line_galley(
                            &lp,
                            &sub_str,
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            pal.text_muted,
                            left_w,
                        );
                        paint_crisp_galley(
                            &lp,
                            Pos2::new(x0 + left_x, row.bottom() - sub_g.size().y - 1.5 * s),
                            sub_g,
                            pal.text_muted,
                        );

                        // Col 2: Bold current price + muted market value (¥51,615)
                        let price_str = if is_suspended {
                            "停牌".to_owned()
                        } else {
                            format_price(price_opt)
                        };
                        let pr_g = ui.painter().layout_no_wrap(
                            price_str,
                            tfont_w(
                                Surface::Panel,
                                TypeRole::Body,
                                if is_suspended { Weight::Medium } else { Weight::Bold },
                                s,
                            ),
                            if is_suspended { pal.text_muted } else { pal.text_primary },
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(x0 + mid_right_x - pr_g.size().x, row.top() + 2.0 * s),
                            pr_g,
                            if is_suspended { pal.text_muted } else { pal.text_primary },
                        );
                        let mv_g = ui.painter().layout_no_wrap(
                            format_market_value(mv_opt),
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            pal.text_muted,
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(
                                x0 + mid_right_x - mv_g.size().x,
                                row.bottom() - mv_g.size().y - 1.5 * s,
                            ),
                            mv_g,
                            pal.text_muted,
                        );

                        // Col 3: Signed total holding P&L + soft-tinted return pct pill
                        let pnl_col = pal.trend_text(return_pct.or(total_pnl));
                        let pnl_g = ui.painter().layout_no_wrap(
                            format_signed_money(total_pnl),
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            pnl_col,
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(x0 + pnl_right_x - pnl_g.size().x, row.top() + 1.5 * s),
                            pnl_g,
                            pnl_col,
                        );
                        let pct_str = format_signed_pct(return_pct);
                        let (pill_bg, pill_fg) = pal.trend_pill(return_pct);
                        let pct_g = ui.painter().layout_no_wrap(
                            pct_str,
                            tfont(Surface::Panel, TypeRole::Axis, s),
                            pill_fg,
                        );
                        let pill_w = (pct_g.size().x + 7.0 * s).max(34.0 * s);
                        let pill_h = 13.0 * s;
                        let pill_rect = Rect::from_min_size(
                            Pos2::new(x0 + pnl_right_x - pill_w, row.bottom() - pill_h - 1.5 * s),
                            Vec2::new(pill_w, pill_h),
                        );
                        ui.painter().rect_filled(pill_rect, 4.0 * s, pill_bg);
                        paint_crisp_galley(
                            ui.painter(),
                            pill_rect.center() - pct_g.mesh_bounds.center().to_vec2(),
                            pct_g,
                            pill_fg,
                        );

                        // Hover-only minimal Edit & Delete icons
                        if hovered {
                            let edit_hot = edit_resp.hovered() || edit_resp.has_focus();
                            if edit_hot {
                                ui.painter()
                                    .circle_filled(edit_rect.center(), 7.5 * s, pal.chip_hover);
                            }
                            paint_edit_pencil_glyph(
                                ui.painter(),
                                edit_rect.center(),
                                10.0 * s,
                                if edit_hot { pal.text_primary } else { pal.text_muted },
                                s,
                            );

                            let del_hot = del_resp.hovered() || del_resp.has_focus();
                            if del_hot {
                                ui.painter()
                                    .circle_filled(del_rect.center(), 7.5 * s, pal.danger_bg);
                            }
                            paint_trash_icon(
                                ui.painter(),
                                del_rect.center(),
                                10.0 * s,
                                if del_hot { pal.danger_fg } else { pal.text_muted },
                                s,
                            );
                        }

                        if idx + 1 < total && !hovered {
                            ui.painter().hline(
                                (row.left() + 4.0 * s)..=(row.right() - 4.0 * s),
                                row.bottom() + 0.5 * s,
                                Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
                            );
                        }
                    }

                    if del_resp.clicked() {
                        out.commands
                            .push(StageCommand::RemoveStockHolding(h.id.clone()));
                    } else if edit_resp.clicked() {
                        edit_target = Some(h.clone());
                    } else if main_resp.clicked() {
                        self.stock_state.open_detail(h.id.clone(), None);
                        out.commands.push(StageCommand::RequestStockKline(h.id.clone()));
                        out.commands
                            .push(StageCommand::RequestStockIntraday(h.id.clone()));
                    }
                }
            });

        if let Some(target) = edit_target {
            self.stock_state.open_edit_holding_editor(&target);
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_holding_composer(
        &mut self,
        ui: &mut egui::Ui,
        body_rect: Rect,
        cfg: &crate::assist::stock_watch::StockWatchConfig,
        snap_ref: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| body_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }

        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let pad_x = if body_rect.width() < 320.0 * s { 2.0 * s } else { 4.0 * s };
        let content_l = body_rect.left() + pad_x;
        let content_r = body_rect.right() - pad_x;
        let content_w = (content_r - content_l).max(140.0 * s);

        let input_border = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_primary,
            if pal.is_dark { 0.22 } else { 0.18 },
        ));
        let focus_border = opaque_rgb(pal.accent);
        let back_circle_bg = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_primary,
            if pal.is_dark { 0.08 } else { 0.07 },
        ));

        let mut editing_text = false;
        let mut close_editor = false;
        let mut submit_holding: Option<StockHolding> = None;

        if let Some(ed) = self.stock_state.holding_editor.as_mut() {
            // 1. Top Sub-Header Row: Circular `<` back button + bold "添加持仓" / "编辑持仓"
            let hdr_h = 22.0 * s;
            let hdr_rect = Rect::from_min_size(
                Pos2::new(content_l, body_rect.top() + 2.0 * s),
                Vec2::new(content_w, hdr_h),
            );
            let title_str = if ed.editing_existing { "编辑持仓" } else { "添加持仓" };
            let title_g = ui.painter().layout_no_wrap(
                title_str.to_owned(),
                tfont_w(Surface::Panel, TypeRole::Title2, Weight::Bold, s),
                pal.text_primary,
            );
            let circle_d = 19.0 * s;
            let circle_c = Pos2::new(hdr_rect.left() + circle_d * 0.5, hdr_rect.center().y);
            let title_x = hdr_rect.left() + circle_d + 7.5 * s;
            let back_hit_right = (title_x + title_g.size().x + 6.0 * s).min(hdr_rect.right());
            let back_hit_rect = Rect::from_min_max(
                Pos2::new((hdr_rect.left() - 2.0 * s).max(body_rect.left()), hdr_rect.top()),
                Pos2::new(back_hit_right, hdr_rect.bottom()),
            );
            let back_resp = ui
                .interact(
                    back_hit_rect,
                    ui.make_persistent_id("stock_holding_back_btn"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            back_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "返回")
            });
            if ui.is_rect_visible(hdr_rect) {
                let hovered = back_resp.hovered() || back_resp.has_focus();
                let pressed = back_resp.is_pointer_button_down_on();
                let press_k = if pressed { 0.94 } else { 1.0 };
                let orb_fill = if hovered || pressed {
                    pal.chip_hover
                } else {
                    back_circle_bg
                };
                ui.painter()
                    .circle_filled(circle_c, circle_d * 0.5 * press_k, orb_fill);
                paint_stock_chevron_left(
                    ui.painter(),
                    circle_c,
                    10.5 * s * press_k,
                    pal.text_primary,
                    s,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(title_x, hdr_rect.center().y - title_g.size().y * 0.5),
                    title_g,
                    pal.text_primary,
                );
            }
            if back_resp.clicked() {
                close_editor = true;
            }

            // Anchor bottom Footer + Hairline Divider consistently across State A & State B
            let footer_h = 30.0 * s;
            let footer_bot = body_rect.bottom() - 2.0 * s;
            let footer_top = footer_bot - footer_h;
            let footer_rect = Rect::from_min_max(
                Pos2::new(content_l, footer_top),
                Pos2::new(content_r, footer_bot),
            );
            let divider_y = footer_top - 8.0 * s;

            // 2. Section 1 — "股票"
            let cap_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let sec1_label_y = hdr_rect.bottom() + 7.5 * s;
            let sec1_lbl_g = ui
                .painter()
                .layout_no_wrap("股票".to_owned(), cap_font.clone(), pal.text_muted);
            let sec1_lbl_h = sec1_lbl_g.size().y;
            if ui.is_rect_visible(body_rect) {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(content_l, sec1_label_y),
                    sec1_lbl_g,
                    pal.text_muted,
                );
            }
            let sec1_box_top = sec1_label_y + sec1_lbl_h + 4.0 * s;

            let click_pos = ui.input(|i| {
                i.pointer
                    .primary_clicked()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            });
            let body_font = tfont(Surface::Panel, TypeRole::Body, s);
            let body_line_h = ui.fonts(|f| f.row_height(&body_font));

            let mut query_focused = false;
            let sec1_bottom: f32;

            if let Some(sel_id) = ed.selected_id.clone() {
                // State B — Selected Stock Card (height ~46 * s, radius 8 * s)
                let card_h = 46.0 * s;
                let sel_card = Rect::from_min_size(
                    Pos2::new(content_l, sec1_box_top),
                    Vec2::new(content_w, card_h),
                );
                if ui.is_rect_visible(sel_card) {
                    ui.painter().rect_filled(sel_card, 8.0 * s, pal.input_bg);
                    ui.painter().rect_stroke(
                        sel_card,
                        8.0 * s,
                        Stroke::new((1.0 * s).max(1.0), input_border),
                        StrokeKind::Inside,
                    );
                }

                let mut left_max_x = sel_card.right() - 12.0 * s;
                if !ed.editing_existing {
                    let chg_font = tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s);
                    let chg_g = ui
                        .painter()
                        .layout_no_wrap("更换".to_owned(), chg_font, pal.accent);
                    let chg_btn_w = chg_g.size().x + 14.0 * s;
                    let chg_btn_h = 24.0 * s;
                    let chg_rect = Rect::from_min_size(
                        Pos2::new(
                            sel_card.right() - 6.0 * s - chg_btn_w,
                            sel_card.center().y - chg_btn_h * 0.5,
                        ),
                        Vec2::new(chg_btn_w, chg_btn_h),
                    );
                    let chg_resp = ui
                        .interact(
                            chg_rect,
                            ui.make_persistent_id("stock_holding_change_id"),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    chg_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            "更换",
                        )
                    });
                    if ui.is_rect_visible(chg_rect) {
                        if chg_resp.hovered() || chg_resp.has_focus() {
                            ui.painter().rect_filled(chg_rect, 6.0 * s, pal.pin_bg);
                        }
                        paint_crisp_galley(
                            ui.painter(),
                            chg_rect.center() - chg_g.mesh_bounds.center().to_vec2(),
                            chg_g,
                            pal.accent,
                        );
                    }
                    left_max_x = (chg_rect.left() - 8.0 * s).max(sel_card.left() + 48.0 * s);
                    if chg_resp.clicked() {
                        ed.selected_id = None;
                        ed.error = None;
                        ed.focus_first = true;
                    }
                }

                if ui.is_rect_visible(sel_card) {
                    let q = snap_ref.and_then(|sn| sn.quotes.get(&sel_id));
                    let name_str = resolve_display_name(&sel_id, q);
                    let code_str = format_spaced_code(&sel_id);
                    let text_x = sel_card.left() + 12.0 * s;
                    let text_max_w = (left_max_x - text_x).max(32.0 * s);
                    let lp = ui.painter().with_clip_rect(Rect::from_min_max(
                        Pos2::new(text_x, sel_card.top()),
                        Pos2::new(left_max_x, sel_card.bottom()),
                    ));
                    let name_g = fit_single_line_galley(
                        &lp,
                        &name_str,
                        tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                        pal.text_primary,
                        text_max_w,
                    );
                    paint_crisp_galley(
                        &lp,
                        Pos2::new(text_x, sel_card.top() + 6.5 * s),
                        name_g,
                        pal.text_primary,
                    );
                    let code_g = fit_single_line_galley(
                        &lp,
                        &code_str,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        pal.text_muted,
                        text_max_w,
                    );
                    paint_crisp_galley(
                        &lp,
                        Pos2::new(text_x, sel_card.bottom() - code_g.size().y - 6.5 * s),
                        code_g,
                        pal.text_muted,
                    );
                }

                sec1_bottom = sel_card.bottom();
            } else {
                // State A — Unselected: Search Box + Quick-Pick Row
                let box_h = 30.0 * s;
                let search_box = Rect::from_min_size(
                    Pos2::new(content_l, sec1_box_top),
                    Vec2::new(content_w, box_h),
                );
                let search_id = ui.make_persistent_id("stock_holding_search_input");
                query_focused = ui.ctx().memory(|m| m.focused() == Some(search_id));

                if ui.is_rect_visible(search_box) {
                    ui.painter().rect_filled(search_box, 7.0 * s, pal.input_bg);
                    ui.painter().rect_stroke(
                        search_box,
                        7.0 * s,
                        Stroke::new(
                            if query_focused { (1.2 * s).max(1.0) } else { (1.0 * s).max(1.0) },
                            if query_focused { focus_border } else { input_border },
                        ),
                        StrokeKind::Inside,
                    );
                    paint_search_glyph(
                        ui.painter(),
                        Pos2::new(search_box.left() + 14.0 * s, search_box.center().y),
                        11.5 * s,
                        if query_focused { pal.accent } else { pal.text_muted },
                        s,
                    );
                }

                let half_h = (body_line_h * 0.5).clamp(7.0 * s, search_box.height() * 0.44);
                let edit_r = Rect::from_min_max(
                    Pos2::new(search_box.left() + 26.0 * s, search_box.center().y - half_h),
                    Pos2::new(search_box.right() - 8.0 * s, search_box.center().y + half_h),
                );
                let mut sub = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(edit_r)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                let search_clip = Rect::from_min_max(
                    Pos2::new(edit_r.left(), search_box.top() + 1.5 * s),
                    Pos2::new(edit_r.right(), search_box.bottom() - 1.5 * s),
                );
                sub.set_clip_rect(ui.clip_rect().intersect(search_clip));
                let resp = sub.add_sized(
                    edit_r.size(),
                    egui::TextEdit::singleline(&mut ed.query_draft)
                        .id(search_id)
                        .frame(false)
                        .margin(egui::Margin::ZERO)
                        .font(body_font.clone())
                        .text_color(pal.text_primary)
                        .hint_text(
                            egui::RichText::new("搜索股票名称或代码")
                                .font(body_font.clone())
                                .color(pal.text_muted),
                        ),
                );
                if ed.focus_first {
                    ed.focus_first = false;
                    resp.request_focus();
                    query_focused = true;
                }
                if let Some(pos) = click_pos {
                    if search_box.contains(pos) && !resp.has_focus() {
                        resp.request_focus();
                        query_focused = true;
                    }
                }
                if resp.changed() {
                    ed.error = None;
                }
                query_focused |= resp.has_focus();

                let q_trim = ed.query_draft.trim().to_owned();
                if !ime_active {
                    if q_trim != ed.last_query {
                        ed.last_query = q_trim.clone();
                        if !q_trim.is_empty() {
                            out.commands
                                .push(StageCommand::SearchStockSecurities(q_trim.clone()));
                        }
                    }
                } else if q_trim != ed.last_query && !ui.ctx().viewport(|v| v.ime_composing) {
                    ui.ctx().request_repaint();
                }

                // Quick-Pick Row ("我的自选" / "搜索结果" + compact rounded pill chips)
                let chips_h = 21.0 * s;
                let chips_rect = Rect::from_min_size(
                    Pos2::new(content_l, search_box.bottom() + 6.5 * s),
                    Vec2::new(content_w, chips_h),
                );
                let row_lbl = if q_trim.is_empty() { "我的自选" } else { "搜索结果" };
                let row_lbl_g = ui.painter().layout_no_wrap(
                    row_lbl.to_owned(),
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    pal.text_muted,
                );
                let row_lbl_w = row_lbl_g.size().x;
                if ui.is_rect_visible(chips_rect) {
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(
                            chips_rect.left(),
                            chips_rect.center().y - row_lbl_g.size().y * 0.5,
                        ),
                        row_lbl_g,
                        pal.text_muted,
                    );
                }

                let mut chip_items: Vec<(SecurityId, String)> = Vec::new();
                if !q_trim.is_empty() {
                    for cand in merge_search_candidates(&q_trim, snap_ref).into_iter().take(5) {
                        let lbl = if cand.name == cand.id.code {
                            cand.id.canonical()
                        } else {
                            format!("{} {}", cand.name, cand.id.code)
                        };
                        chip_items.push((cand.id, lbl));
                    }
                } else {
                    let mut unheld: Vec<&SecurityId> = cfg
                        .watchlist
                        .iter()
                        .filter(|id| cfg.holding_for(id).is_none())
                        .collect();
                    if unheld.is_empty() {
                        unheld = cfg.watchlist.iter().collect();
                    }
                    for id in unheld.into_iter().take(5) {
                        let q = snap_ref.and_then(|sn| sn.quotes.get(id));
                        chip_items.push((id.clone(), resolve_display_name(id, q)));
                    }
                }

                let mut cx = chips_rect.left() + row_lbl_w + 8.0 * s;
                if chip_items.is_empty() {
                    if ui.is_rect_visible(chips_rect) {
                        let hint = if q_trim.is_empty() {
                            "输入股票名称或代码检索"
                        } else if snap_ref.is_some_and(|sn| sn.search_loading) {
                            "正在搜索…"
                        } else {
                            "未找到匹配证券"
                        };
                        let avail_hint_w = (chips_rect.right() - cx).max(24.0 * s);
                        let g = fit_single_line_galley(
                            ui.painter(),
                            hint,
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            pal.text_muted,
                            avail_hint_w,
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(cx, chips_rect.center().y - g.size().y * 0.5),
                            g,
                            pal.text_muted,
                        );
                    }
                } else {
                    let chip_h = 20.0 * s;
                    let chip_y = chips_rect.center().y - chip_h * 0.5;
                    for (idx, (cid, label)) in chip_items.into_iter().enumerate() {
                        let full_w = measure_pill_w(
                            ui,
                            &label,
                            TypeRole::Footnote,
                            Weight::Medium,
                            8.5 * s,
                            s,
                        );
                        let rem_w = (chips_rect.right() - cx).max(0.0);
                        if idx > 0 && full_w > rem_w + 0.5 {
                            break;
                        }
                        let cw = full_w.min(rem_w);
                        if cw < 24.0 * s {
                            break;
                        }
                        let cr = Rect::from_min_size(Pos2::new(cx, chip_y), Vec2::new(cw, chip_h));
                        if stock_neutral_pill(
                            ui,
                            cr,
                            ui.make_persistent_id(("stock_holding_pick", cid.canonical())),
                            &label,
                            TypeRole::Footnote,
                            false,
                            false,
                            true,
                            pal,
                            s,
                        )
                        .clicked()
                        {
                            ed.selected_id = Some(cid.clone());
                            ed.query_draft.clear();
                            ed.last_query.clear();
                            ed.error = None;
                            if let Some(existing) = cfg.holding_for(&cid) {
                                ed.shares_draft = format_shares_input(existing.shares);
                                ed.cost_draft = format!("{:.2}", existing.cost_price);
                                ed.editing_existing = true;
                            } else {
                                if ed.shares_draft.trim().is_empty() {
                                    ed.shares_draft = "100".to_owned();
                                }
                                if ed.cost_draft.trim().is_empty() {
                                    if let Some(px) = snap_ref
                                        .and_then(|sn| sn.quotes.get(&cid))
                                        .and_then(|q| q.price)
                                        .filter(|p| p.is_finite() && *p > 0.0)
                                    {
                                        ed.cost_draft = format!("{px:.2}");
                                    }
                                }
                            }
                            ed.focus_first = true;
                        }
                        cx += cw + 6.0 * s;
                    }
                }

                sec1_bottom = chips_rect.bottom();
            }

            // 3. Section 2 — Two-Column Numeric Inputs ("持仓数量" | "成本价")
            let col_gap = 10.0 * s;
            let col_w = ((content_w - col_gap) * 0.5).max(60.0 * s);
            let num_box_h = 30.0 * s;
            let sh_lbl_g = ui
                .painter()
                .layout_no_wrap("持仓数量".to_owned(), cap_font.clone(), pal.text_muted);
            let co_lbl_g = ui
                .painter()
                .layout_no_wrap("成本价".to_owned(), cap_font, pal.text_muted);
            let sec2_lbl_h = sh_lbl_g.size().y.max(co_lbl_g.size().y);
            let sec2_gap_above = if ed.selected_id.is_some() { 13.0 * s } else { 9.5 * s };
            let max_sec2_label_y = divider_y - 7.0 * s - num_box_h - 4.0 * s - sec2_lbl_h;
            let sec2_label_y = (sec1_bottom + sec2_gap_above).min(max_sec2_label_y);
            let sec2_box_top = sec2_label_y + sec2_lbl_h + 4.0 * s;

            let shares_box = Rect::from_min_size(
                Pos2::new(content_l, sec2_box_top),
                Vec2::new(col_w, num_box_h),
            );
            let cost_box = Rect::from_min_size(
                Pos2::new(shares_box.right() + col_gap, sec2_box_top),
                Vec2::new(col_w, num_box_h),
            );
            if ui.is_rect_visible(body_rect) {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(shares_box.left(), sec2_label_y),
                    sh_lbl_g,
                    pal.text_muted,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(cost_box.left(), sec2_label_y),
                    co_lbl_g,
                    pal.text_muted,
                );
            }

            let shares_id = ui.make_persistent_id("stock_holding_shares_input");
            let cost_id = ui.make_persistent_id("stock_holding_cost_input");
            let shares_focused = ui.ctx().memory(|m| m.focused() == Some(shares_id));
            let cost_focused = ui.ctx().memory(|m| m.focused() == Some(cost_id));
            let suffix_font = tfont(Surface::Panel, TypeRole::Callout, s);

            let paint_suffix_num_box =
                |ui: &mut egui::Ui, box_r: Rect, suffix: &str, focused: bool| -> Rect {
                    if ui.is_rect_visible(box_r) {
                        ui.painter().rect_filled(box_r, 7.0 * s, pal.input_bg);
                        ui.painter().rect_stroke(
                            box_r,
                            7.0 * s,
                            Stroke::new(
                                if focused { (1.2 * s).max(1.0) } else { (1.0 * s).max(1.0) },
                                if focused { focus_border } else { input_border },
                            ),
                            StrokeKind::Inside,
                        );
                    }
                    let sg = ui.painter().layout_no_wrap(
                        suffix.to_owned(),
                        suffix_font.clone(),
                        pal.text_muted,
                    );
                    let sx_w = sg.size().x;
                    if ui.is_rect_visible(box_r) {
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(
                                box_r.right() - 10.0 * s - sx_w,
                                box_r.center().y - sg.size().y * 0.5,
                            ),
                            sg,
                            pal.text_muted,
                        );
                    }
                    let half_h = (body_line_h * 0.5).clamp(7.0 * s, box_r.height() * 0.44);
                    Rect::from_min_max(
                        Pos2::new(box_r.left() + 10.0 * s, box_r.center().y - half_h),
                        Pos2::new(
                            (box_r.right() - 10.0 * s - sx_w - 6.0 * s)
                                .max(box_r.left() + 30.0 * s),
                            box_r.center().y + half_h,
                        ),
                    )
                };

            let shares_edit_r = paint_suffix_num_box(ui, shares_box, "股", shares_focused);
            let mut sh_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(shares_edit_r)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let shares_clip = Rect::from_min_max(
                Pos2::new(shares_edit_r.left(), shares_box.top() + 1.5 * s),
                Pos2::new(shares_edit_r.right(), shares_box.bottom() - 1.5 * s),
            );
            sh_ui.set_clip_rect(ui.clip_rect().intersect(shares_clip));
            let sh_resp = sh_ui.add_sized(
                shares_edit_r.size(),
                egui::TextEdit::singleline(&mut ed.shares_draft)
                    .id(shares_id)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(body_font.clone())
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("100")
                            .font(body_font.clone())
                            .color(pal.text_muted),
                    ),
            );

            let cost_edit_r = paint_suffix_num_box(ui, cost_box, "元/股", cost_focused);
            let mut co_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(cost_edit_r)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let cost_clip = Rect::from_min_max(
                Pos2::new(cost_edit_r.left(), cost_box.top() + 1.5 * s),
                Pos2::new(cost_edit_r.right(), cost_box.bottom() - 1.5 * s),
            );
            co_ui.set_clip_rect(ui.clip_rect().intersect(cost_clip));
            let co_resp = co_ui.add_sized(
                cost_edit_r.size(),
                egui::TextEdit::singleline(&mut ed.cost_draft)
                    .id(cost_id)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(body_font.clone())
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("请输入")
                            .font(body_font)
                            .color(pal.text_muted),
                    ),
            );

            let mut requested_input_focus = false;
            if ed.selected_id.is_some() && ed.focus_first {
                ed.focus_first = false;
                if ed.cost_draft.trim().is_empty() {
                    co_resp.request_focus();
                } else {
                    sh_resp.request_focus();
                }
                requested_input_focus = true;
            }
            if let Some(pos) = click_pos {
                if shares_box.contains(pos) && !sh_resp.has_focus() {
                    sh_resp.request_focus();
                    requested_input_focus = true;
                } else if cost_box.contains(pos) && !co_resp.has_focus() {
                    co_resp.request_focus();
                    requested_input_focus = true;
                }
            }
            if sh_resp.changed() || co_resp.changed() {
                ed.error = None;
            }

            editing_text = query_focused
                || requested_input_focus
                || sh_resp.has_focus()
                || co_resp.has_focus()
                || shares_focused
                || cost_focused;

            // 4. Hairline Horizontal Divider (1.0px opaque pal.divider)
            if ui.is_rect_visible(body_rect) {
                ui.painter().hline(
                    content_l..=content_r,
                    divider_y,
                    Stroke::new((1.0 * s).max(1.0), pal.divider),
                );
            }

            // Live form resolution for total cost & Save button state
            let resolved_id = ed.selected_id.clone().or_else(|| {
                let q = ed.query_draft.trim();
                if q.is_empty() {
                    None
                } else {
                    let cands = merge_search_candidates(q, snap_ref);
                    (cands.len() == 1).then(|| cands[0].id.clone())
                }
            });
            let parsed_shares = ed
                .shares_draft
                .trim()
                .replace(',', "")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0);
            let parsed_cost = ed
                .cost_draft
                .trim()
                .replace(',', "")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0);
            let live_total = match (resolved_id.as_ref(), parsed_shares, parsed_cost) {
                (Some(_), Some(sh), Some(co)) => {
                    let prod = sh * co;
                    (prod.is_finite() && prod > 0.0).then_some(prod)
                }
                _ => None,
            };
            let is_ready = live_total.is_some();

            // 5. Footer Row: Left "成本合计" + live value/error | Right "保存持仓" pill
            let save_h = 28.0 * s;
            let max_save_w = (content_w * 0.42).max(88.0 * s);
            let save_w = measure_pill_w(
                ui,
                "保存持仓",
                TypeRole::Body,
                Weight::Medium,
                22.0 * s,
                s,
            )
            .clamp((96.0 * s).min(max_save_w), max_save_w);
            let save_rect = Rect::from_min_size(
                Pos2::new(
                    footer_rect.right() - save_w,
                    footer_rect.center().y - save_h * 0.5,
                ),
                Vec2::new(save_w, save_h),
            );
            let save_resp = ui
                .interact(
                    save_rect,
                    ui.make_persistent_id("stock_holding_save_btn"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            save_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "保存持仓")
            });

            if ui.is_rect_visible(footer_rect) {
                let hovered = save_resp.hovered() || save_resp.has_focus();
                let pressed = save_resp.is_pointer_button_down_on();
                let draw_btn = if pressed { save_rect.shrink(0.45 * s) } else { save_rect };
                let (btn_bg, btn_fg) = holding_save_button_colors(pal, is_ready, hovered);
                // Zero rect_stroke (Stroke::NONE) on solid pill button!
                ui.painter().rect_filled(draw_btn, 7.0 * s, btn_bg);
                let btn_g = fit_single_line_galley(
                    ui.painter(),
                    "保存持仓",
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s),
                    btn_fg,
                    (draw_btn.width() - 8.0 * s).max(20.0),
                );
                paint_crisp_galley(
                    ui.painter(),
                    draw_btn.center() - btn_g.mesh_bounds.center().to_vec2(),
                    btn_g,
                    btn_fg,
                );

                // Left summary readout
                let left_limit = (save_rect.left() - 8.0 * s).max(footer_rect.left() + 48.0 * s);
                let sum_lbl_g = ui.painter().layout_no_wrap(
                    "成本合计".to_owned(),
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    pal.text_muted,
                );
                let sum_lbl_w = sum_lbl_g.size().x;
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        footer_rect.left(),
                        footer_rect.center().y - sum_lbl_g.size().y * 0.5,
                    ),
                    sum_lbl_g,
                    pal.text_muted,
                );
                let val_x = footer_rect.left() + sum_lbl_w + 8.0 * s;
                let val_max_w = (left_limit - val_x).max(16.0 * s);
                if let Some(total) = live_total {
                    let val_str = format!("¥{}", format_price_with_commas(Some(total)));
                    let val_g = fit_single_line_galley(
                        ui.painter(),
                        &val_str,
                        tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                        pal.text_primary,
                        val_max_w,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(val_x, footer_rect.center().y - val_g.size().y * 0.5),
                        val_g,
                        pal.text_primary,
                    );
                } else if let Some(err) = &ed.error {
                    let err_g = fit_single_line_galley(
                        ui.painter(),
                        err,
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        pal.danger_fg,
                        val_max_w,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(val_x, footer_rect.center().y - err_g.size().y * 0.5),
                        err_g,
                        pal.danger_fg,
                    );
                } else {
                    let dash_g = ui.painter().layout_no_wrap(
                        "—".to_owned(),
                        tfont(Surface::Panel, TypeRole::Callout, s),
                        pal.text_muted,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(val_x, footer_rect.center().y - dash_g.size().y * 0.5),
                        dash_g,
                        pal.text_muted,
                    );
                }
            }

            let enter_submit = !ime_active
                && (sh_resp.lost_focus() || co_resp.lost_focus())
                && ui.input(|i| i.key_pressed(Key::Enter));

            if save_resp.clicked() || enter_submit {
                match (resolved_id, parsed_shares, parsed_cost) {
                    (None, _, _) => {
                        ed.error = Some("请先选择一只股票".to_owned());
                    }
                    (_, None, _) => {
                        ed.error = Some("请输入大于 0 的持仓股数".to_owned());
                    }
                    (_, _, None) => {
                        ed.error = Some("请输入大于 0 的成本价".to_owned());
                    }
                    (Some(id), Some(shares), Some(cost_price)) => {
                        ed.error = None;
                        submit_holding = Some(StockHolding {
                            id,
                            shares,
                            cost_price,
                        });
                        close_editor = true;
                    }
                }
            }
        }

        if let Some(holding) = submit_holding {
            out.commands.push(StageCommand::UpsertStockHolding(holding));
        }
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close_editor = true;
        }
        if close_editor {
            self.stock_state.holding_editor = None;
        }
        editing_text
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_daily_pnl_tab(
        &mut self,
        ui: &mut egui::Ui,
        list_rect: Rect,
        cfg: &crate::assist::stock_watch::StockWatchConfig,
        snap_ref: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        if cfg.holdings.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let job = tjob(
                    "添加持仓后自动核算当日预估收益与个股贡献",
                    Surface::Panel,
                    TypeRole::Callout,
                    s,
                    pal.text_muted,
                    (list_rect.width() - 16.0 * s).max(80.0),
                    2,
                );
                let g = ui.painter().layout_job(job);
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        list_rect.center().x - g.size().x * 0.5,
                        list_rect.center().y - 22.0 * s,
                    ),
                    g,
                    pal.text_muted,
                );
            }
            let cta_label = "去添加持仓";
            let cta_h = 25.0 * s;
            let cta_w = measure_pill_w(ui, cta_label, TypeRole::Callout, Weight::Medium, 14.0 * s, s)
                .clamp(86.0 * s, (list_rect.width() - 16.0 * s).max(86.0 * s));
            let cta_rect = Rect::from_center_size(
                Pos2::new(list_rect.center().x, list_rect.center().y + 12.0 * s),
                Vec2::new(cta_w, cta_h),
            );
            if stock_primary_pill(
                ui,
                cta_rect,
                ui.make_persistent_id("stock_daily_pnl_empty_cta"),
                cta_label,
                TypeRole::Callout,
                pal,
                true,
                s,
            )
            .clicked()
            {
                self.stock_state.open_new_holding_editor();
            }
            return;
        }

        let summary = compute_daily_pnl_summary(&cfg.holdings, snap_ref);
        let list_w = list_rect.width().max(80.0 * s);

        // 1. Top Summary Strip (height 43 * s)
        let sum_h = 43.0 * s;
        let sum_rect = Rect::from_min_size(list_rect.min, Vec2::new(list_w, sum_h));
        if ui.is_rect_visible(sum_rect) {
            ui.painter().rect_filled(sum_rect, 8.5 * s, pal.card_bg);
            ui.painter().rect_stroke(
                sum_rect,
                8.5 * s,
                Stroke::new((1.0_f32 * s).max(1.0_f32), pal.card_border),
                StrokeKind::Inside,
            );

            let pad_x = 9.0 * s;
            let pad_y = 4.5 * s;
            let left_x = sum_rect.left() + pad_x;
            let right_x = sum_rect.right() - pad_x;

            // Left: "当日预估收益" caption + big bold signed amount + soft pct pill
            let cap_g = ui.painter().layout_no_wrap(
                "当日预估收益".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(left_x, sum_rect.top() + pad_y),
                cap_g,
                pal.text_muted,
            );

            let day_col = pal.trend_text(summary.total_day_pct.or(summary.total_day_pnl));
            let day_str = format_signed_money(summary.total_day_pnl);
            let day_role = if list_w < 310.0 * s {
                TypeRole::Headline
            } else {
                TypeRole::Title2
            };
            let day_g = ui.painter().layout_no_wrap(
                day_str,
                tfont_w(Surface::Panel, day_role, Weight::Bold, s),
                day_col,
            );
            let day_w = day_g.size().x;
            let day_y = sum_rect.bottom() - pad_y - day_g.size().y + 1.0 * s;
            paint_crisp_galley(ui.painter(), Pos2::new(left_x, day_y), day_g, day_col);

            let pct_str = format_signed_pct(summary.total_day_pct);
            let (p_bg, p_fg) = pal.trend_pill(summary.total_day_pct);
            let pct_g = ui.painter().layout_no_wrap(
                pct_str,
                tfont(Surface::Panel, TypeRole::Axis, s),
                p_fg,
            );
            let pill_w = (pct_g.size().x + 8.0 * s).max(36.0 * s);
            let pill_h = 15.0 * s;
            let pill_x = left_x + day_w + 6.0 * s;
            if pill_x + pill_w <= sum_rect.center().x + 26.0 * s {
                let pill_rect = Rect::from_min_size(
                    Pos2::new(pill_x, sum_rect.bottom() - pad_y - pill_h - 1.0 * s),
                    Vec2::new(pill_w, pill_h),
                );
                ui.painter().rect_filled(pill_rect, 4.5 * s, p_bg);
                paint_crisp_galley(
                    ui.painter(),
                    pill_rect.center() - pct_g.mesh_bounds.center().to_vec2(),
                    pct_g,
                    p_fg,
                );
            }

            // Right: 2 compact aligned rows ("总市值" & "累计盈亏")
            let mv_val_g = ui.painter().layout_no_wrap(
                format_market_value(summary.total_market_val),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Bold, s),
                pal.text_primary,
            );
            let mv_lbl_g = ui.painter().layout_no_wrap(
                "总市值".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.text_muted,
            );
            let r1_y = sum_rect.top() + pad_y + 1.0 * s;
            let mv_val_w = mv_val_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(right_x - mv_val_w, r1_y),
                mv_val_g,
                pal.text_primary,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(right_x - mv_val_w - 5.0 * s - mv_lbl_g.size().x, r1_y + 0.5 * s),
                mv_lbl_g,
                pal.text_muted,
            );

            let cum_col = pal.trend_text(summary.total_cum_pct.or(summary.total_cum_pnl));
            let cum_val_g = ui.painter().layout_no_wrap(
                format_signed_money(summary.total_cum_pnl),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Bold, s),
                cum_col,
            );
            let cum_lbl_g = ui.painter().layout_no_wrap(
                "累计盈亏".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.text_muted,
            );
            let r2_y = sum_rect.bottom() - pad_y - cum_val_g.size().y;
            let cum_val_w = cum_val_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(right_x - cum_val_w, r2_y),
                cum_val_g,
                cum_col,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(right_x - cum_val_w - 5.0 * s - cum_lbl_g.size().x, r2_y + 0.5 * s),
                cum_lbl_g,
                pal.text_muted,
            );
        }

        // 2. Column Header Row: 名称 / 持仓 | 当日盈亏 | 当日涨跌
        let hdr_h = 16.5 * s;
        let hdr_rect = Rect::from_min_size(
            Pos2::new(list_rect.left(), sum_rect.bottom() + 4.0 * s),
            Vec2::new(list_w, hdr_h),
        );
        let pct_pill_w = if list_w < 305.0 * s { 52.0 * s } else { 58.0 * s };
        let pct_right_x = list_w - 4.0 * s;
        let pnl_right_x = (pct_right_x - pct_pill_w - 10.0 * s).max(list_w * 0.52);
        let left_x = 4.0 * s;

        if ui.is_rect_visible(hdr_rect) {
            let hdr_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let cy = hdr_rect.center().y;
            let x0 = hdr_rect.left();
            let h1 = ui.painter().layout_no_wrap("名称 / 持仓".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + left_x, cy - h1.size().y * 0.5),
                h1,
                pal.text_muted,
            );
            let h2 = ui.painter().layout_no_wrap("当日盈亏".to_owned(), hdr_font.clone(), pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + pnl_right_x - h2.size().x, cy - h2.size().y * 0.5),
                h2,
                pal.text_muted,
            );
            let h3 = ui.painter().layout_no_wrap("当日涨跌".to_owned(), hdr_font, pal.text_muted);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + pct_right_x - h3.size().x, cy - h3.size().y * 0.5),
                h3,
                pal.text_muted,
            );
            ui.painter().hline(
                hdr_rect.x_range(),
                hdr_rect.bottom(),
                Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
            );
        }

        // 3. Scrollable per-stock contribution breakdown (sorted by |day_pnl| desc)
        let scroll_rect = Rect::from_min_max(
            Pos2::new(list_rect.left(), hdr_rect.bottom() + 1.5 * s),
            list_rect.max,
        );
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(scroll_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        list_ui.set_clip_rect(ui.clip_rect().intersect(scroll_rect));
        list_ui.spacing_mut().item_spacing.y = 0.0;
        configure_floating_scroll_style(&mut list_ui, pal, s);

        let total = summary.rows.len();
        let _ = egui::ScrollArea::vertical()
            .id_salt("paw_stock_daily_pnl_scroll")
            .max_width(list_w)
            .max_height(scroll_rect.height().max(28.0 * s))
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0 * s;
                for (idx, item) in summary.rows.iter().enumerate() {
                    let (row, _) =
                        ui.allocate_exact_size(Vec2::new(list_w, 29.0 * s), Sense::hover());
                    let resp = ui
                        .interact(
                            row,
                            ui.make_persistent_id(("stock_daily_pnl_row", item.id.canonical())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &item.name)
                    });
                    let hovered = resp.hovered() || resp.has_focus();
                    if ui.is_rect_visible(row) {
                        let x0 = row.left();
                        if hovered {
                            ui.painter().rect_filled(row, 6.5 * s, pal.card_hover);
                        }

                        // Col 3: daily pct pill
                        let pct_h = 18.0 * s;
                        let pct_rect = Rect::from_min_size(
                            Pos2::new(x0 + pct_right_x - pct_pill_w, row.center().y - pct_h * 0.5),
                            Vec2::new(pct_pill_w, pct_h),
                        );
                        let (p_bg, p_fg) = pal.trend_pill(item.pct_change);
                        ui.painter().rect_filled(pct_rect, 5.0 * s, p_bg);
                        let pct_str = format_signed_pct(item.pct_change);
                        let pct_g = fit_single_line_galley(
                            ui.painter(),
                            &pct_str,
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            p_fg,
                            (pct_rect.width() - 4.0 * s).max(20.0 * s),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            pct_rect.center() - pct_g.mesh_bounds.center().to_vec2(),
                            pct_g,
                            p_fg,
                        );

                        // Col 2: signed day_pnl
                        let pnl_col = pal.trend_text(item.pct_change.or(item.day_pnl));
                        let pnl_g = ui.painter().layout_no_wrap(
                            format_signed_money(item.day_pnl),
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            pnl_col,
                        );
                        let pnl_w = pnl_g.size().x;
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(x0 + pnl_right_x - pnl_w, row.center().y - pnl_g.size().y * 0.5),
                            pnl_g,
                            pnl_col,
                        );

                        // Col 1: Bold stock name + shares subtitle
                        let left_max_x = (x0 + pnl_right_x - pnl_w - 8.0 * s).max(x0 + left_x + 48.0 * s);
                        let left_w = (left_max_x - (x0 + left_x)).max(24.0 * s);
                        let lp = ui.painter().with_clip_rect(Rect::from_min_max(
                            Pos2::new(x0 + left_x, row.top()),
                            Pos2::new(left_max_x, row.bottom()),
                        ));
                        let name_g = fit_single_line_galley(
                            &lp,
                            &item.name,
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            pal.text_primary,
                            left_w,
                        );
                        paint_crisp_galley(
                            &lp,
                            Pos2::new(x0 + left_x, row.top() + 1.5 * s),
                            name_g,
                            pal.text_primary,
                        );
                        let sub_g = fit_single_line_galley(
                            &lp,
                            &format_shares_label(item.shares),
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            pal.text_muted,
                            left_w,
                        );
                        paint_crisp_galley(
                            &lp,
                            Pos2::new(x0 + left_x, row.bottom() - sub_g.size().y - 1.0 * s),
                            sub_g,
                            pal.text_muted,
                        );

                        if idx + 1 < total && !hovered {
                            ui.painter().hline(
                                (row.left() + 4.0 * s)..=(row.right() - 4.0 * s),
                                row.bottom() + 0.5 * s,
                                Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
                            );
                        }
                    }
                    if resp.clicked() {
                        self.stock_state.open_detail(item.id.clone(), None);
                        out.commands
                            .push(StageCommand::RequestStockKline(item.id.clone()));
                        out.commands
                            .push(StageCommand::RequestStockIntraday(item.id.clone()));
                    }
                }
            });

        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| list_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_index_strip(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        narrow: bool,
        snap: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let radius = 9.0 * s;
        let r_u8 = radius.round().clamp(0.0, 255.0) as u8;
        let col_w = rect.width() / 3.0;

        if ui.is_rect_visible(rect) {
            ui.painter().rect_filled(rect, radius, pal.card_bg);
        }

        for (i, (id, default_name)) in default_indices().into_iter().enumerate() {
            let x0 = rect.left() + col_w * i as f32;
            let x1 = if i == 2 {
                rect.right()
            } else {
                rect.left() + col_w * (i + 1) as f32
            };
            let col_rect = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom()));
            let resp = ui
                .interact(
                    col_rect,
                    ui.make_persistent_id(("stock_idx_card", id.canonical())),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), default_name)
            });

            if ui.is_rect_visible(col_rect) {
                let hovered = resp.hovered() || resp.has_focus();
                if hovered {
                    let col_cr = match i {
                        0 => CornerRadius {
                            nw: r_u8,
                            sw: r_u8,
                            ne: 0,
                            se: 0,
                        },
                        2 => CornerRadius {
                            nw: 0,
                            sw: 0,
                            ne: r_u8,
                            se: r_u8,
                        },
                        _ => CornerRadius::ZERO,
                    };
                    ui.painter()
                        .rect_filled(col_rect.shrink(0.5 * s), col_cr, pal.card_hover);
                }

                let quote = snap.and_then(|sn| sn.quotes.get(&id));
                let status_tag: Option<&'static str> = quote.and_then(|q| {
                    if matches!(q.status, QuoteStatus::Failed | QuoteStatus::AuthInvalid) {
                        if q.price.is_some() {
                            Some("旧价")
                        } else {
                            Some("失败")
                        }
                    } else if matches!(q.freshness, DataFreshness::Stale | DataFreshness::Error) {
                        Some("旧价")
                    } else {
                        None
                    }
                });

                let inner = col_rect.shrink2(Vec2::new(7.5 * s, 3.0 * s));
                let clip_painter = ui.painter().with_clip_rect(col_rect.shrink(1.0 * s));

                // Line 1: Bold/semibold index name + optional subtle status tag
                let tag_g = status_tag.map(|tag| {
                    clip_painter.layout_no_wrap(
                        tag.to_owned(),
                        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                        pal.text_muted,
                    )
                });
                let tag_reserve = tag_g.as_ref().map_or(0.0, |g| g.size().x + 3.0 * s);
                let name_max_w = (inner.width() - tag_reserve).max(24.0 * s);
                let name_g = fit_single_line_galley(
                    &clip_painter,
                    default_name,
                    tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                    pal.text_primary,
                    name_max_w,
                );
                paint_crisp_galley(
                    &clip_painter,
                    Pos2::new(inner.left(), inner.top()),
                    name_g,
                    pal.text_primary,
                );
                if let Some(tg) = tag_g {
                    if inner.width() >= 76.0 * s {
                        paint_crisp_galley(
                            &clip_painter,
                            Pos2::new(inner.right() - tg.size().x, inner.top() + 0.5 * s),
                            tg,
                            pal.text_muted,
                        );
                    }
                }

                // Line 2: Bold primary comma-formatted point value + bold trend-colored signed pct right beside it
                let price_opt = quote.and_then(|q| q.price);
                let pct_opt = quote.and_then(|q| q.pct_change);
                let price_str = format_price_with_commas(price_opt);
                let pct_str = format_signed_pct(pct_opt);
                let trend_col = pal.trend_text(pct_opt);

                let price_g_wide = clip_painter.layout_no_wrap(
                    price_str.clone(),
                    tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                    pal.text_primary,
                );
                let pct_g_wide = clip_painter.layout_no_wrap(
                    pct_str.clone(),
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                    trend_col,
                );
                let fits_inline =
                    !narrow && (price_g_wide.size().x + pct_g_wide.size().x + 4.0 * s <= inner.width());

                if fits_inline {
                    let row2_y = inner.bottom() - price_g_wide.size().y;
                    let pct_y = inner.bottom() - pct_g_wide.size().y - 0.5 * s;
                    let price_w = price_g_wide.size().x;
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(inner.left(), row2_y),
                        price_g_wide,
                        pal.text_primary,
                    );
                    let pct_x = (inner.left() + price_w + 5.0 * s)
                        .min(inner.right() - pct_g_wide.size().x);
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(pct_x, pct_y),
                        pct_g_wide,
                        trend_col,
                    );
                } else if !narrow {
                    let p_body = clip_painter.layout_no_wrap(
                        price_str.clone(),
                        tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                        pal.text_primary,
                    );
                    let (p_sm, pct_sm) =
                        if p_body.size().x + pct_g_wide.size().x + 2.5 * s <= inner.width() {
                            (p_body, pct_g_wide)
                        } else {
                            let pct_cap = clip_painter.layout_no_wrap(
                                pct_str.clone(),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                trend_col,
                            );
                            let p_max_w = (inner.width() - pct_cap.size().x - 2.0 * s).max(20.0 * s);
                            let p_fit = if p_body.size().x <= p_max_w {
                                p_body
                            } else {
                                fit_single_line_galley(
                                    &clip_painter,
                                    &price_str,
                                    tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                                    pal.text_primary,
                                    p_max_w,
                                )
                            };
                            (p_fit, pct_cap)
                        };
                    let row2_y = inner.bottom() - p_sm.size().y;
                    let pct_y = inner.bottom() - pct_sm.size().y - 0.5 * s;
                    let p_w = p_sm.size().x;
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(inner.left(), row2_y),
                        p_sm,
                        pal.text_primary,
                    );
                    let pct_x = (inner.left() + p_w + 3.5 * s).min(inner.right() - pct_sm.size().x);
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(pct_x, pct_y),
                        pct_sm,
                        trend_col,
                    );
                } else {
                    let p_g = fit_single_line_galley(
                        &clip_painter,
                        &price_str,
                        tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                        pal.text_primary,
                        inner.width(),
                    );
                    let pct_g = fit_single_line_galley(
                        &clip_painter,
                        &pct_str,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        trend_col,
                        inner.width(),
                    );
                    let p_y = inner.top() + 13.0 * s;
                    let pct_y = (p_y + p_g.size().y - 1.0 * s).min(inner.bottom() - pct_g.size().y);
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(inner.left(), p_y),
                        p_g,
                        pal.text_primary,
                    );
                    paint_crisp_galley(
                        &clip_painter,
                        Pos2::new(inner.left(), pct_y),
                        pct_g,
                        trend_col,
                    );
                }
            }

            if resp.clicked() {
                self.stock_state.open_detail(id.clone(), None);
                out.commands.push(StageCommand::RequestStockKline(id.clone()));
                out.commands.push(StageCommand::RequestStockIntraday(id));
            }
        }

        // 2 crisp vertical hairline dividers + soft outer border
        if ui.is_rect_visible(rect) {
            let div_stroke = Stroke::new((0.9 * s).clamp(0.8, 1.0), pal.hairline);
            let y0 = rect.top() + 6.5 * s;
            let y1 = (rect.bottom() - 6.5 * s).max(y0);
            for i in 1..=2 {
                let x = rect.left() + col_w * i as f32;
                ui.painter().vline(x, y0..=y1, div_stroke);
            }
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new((1.0_f32 * s).max(1.0_f32), pal.card_border),
                StrokeKind::Inside,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_watchlist_row(
        &mut self,
        ui: &mut egui::Ui,
        row: Rect,
        cols: WatchlistColumns,
        idx: usize,
        show_divider: bool,
        id: &SecurityId,
        quote: Option<&QuoteSnapshot>,
        intraday: Option<&IntradaySeries>,
        is_pinned: bool,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let x0 = row.left();
        let del_rect = Rect::from_min_size(
            Pos2::new(x0 + cols.del_left_x, row.center().y - cols.del_sz * 0.5),
            Vec2::splat(cols.del_sz),
        );
        let main_rect = Rect::from_min_max(
            row.min,
            Pos2::new((del_rect.left() - 2.0 * s).max(row.left() + 40.0 * s), row.bottom()),
        );

        let main_resp = ui
            .interact(
                main_rect,
                ui.make_persistent_id(("stock_row_body", id.canonical())),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        let display_name = resolve_display_name(id, quote);
        main_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &display_name)
        });

        let del_resp = ui
            .interact(
                del_rect,
                ui.make_persistent_id(("stock_row_delete", id.canonical())),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        del_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "移除自选")
        });

        let is_focused_row = self.stock_state.focused_row_index == Some(idx);
        let hovered = main_resp.hovered()
            || del_resp.hovered()
            || del_resp.has_focus()
            || ui.rect_contains_pointer(row);

        if ui.is_rect_visible(row) {
            let corner = 6.5 * s;
            if hovered {
                ui.painter().rect_filled(row, corner, pal.card_hover);
            } else if is_focused_row {
                ui.painter().rect_filled(row, corner, pal.card_bg);
            }
            if is_focused_row {
                let bar = Rect::from_min_size(
                    Pos2::new(row.left() + 1.0 * s, row.center().y - 6.0 * s),
                    Vec2::new(2.0 * s, 12.0 * s),
                );
                ui.painter().rect_filled(bar, 1.0 * s, pal.accent);
            }

            // Column 4: Soft-tinted rounded pct pill (+19.98%)
            let pct_pill_h = 19.0 * s;
            let pct_rect = Rect::from_min_size(
                Pos2::new(x0 + cols.pct_left_x, row.center().y - pct_pill_h * 0.5),
                Vec2::new(cols.pct_w, pct_pill_h),
            );
            let is_suspended = quote.is_some_and(|q| q.status == QuoteStatus::Suspended);
            let pct_opt = if is_suspended {
                None
            } else {
                quote.and_then(|q| q.pct_change)
            };
            let pct_str = format_signed_pct(pct_opt);
            let (pill_bg, pill_fg) = pal.trend_pill(pct_opt);
            ui.painter().rect_filled(pct_rect, 5.5 * s, pill_bg);
            let pct_max_w = pct_rect.width() - 4.0 * s;
            let pct_bold = ui.painter().layout_no_wrap(
                pct_str.clone(),
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                pill_fg,
            );
            let pct_g = if pct_bold.size().x <= pct_max_w {
                pct_bold
            } else {
                fit_single_line_galley(
                    ui.painter(),
                    &pct_str,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    pill_fg,
                    pct_max_w,
                )
            };
            paint_crisp_galley(
                ui.painter(),
                pct_rect.center() - pct_g.mesh_bounds.center().to_vec2(),
                pct_g,
                pill_fg,
            );

            // Column 3: Bold dark primary price aligned to cols.price_right_x
            let price_str = if is_suspended {
                "停牌".to_owned()
            } else {
                format_price(quote.and_then(|q| q.price))
            };
            let price_ink = if is_suspended {
                pal.text_muted
            } else {
                pal.text_primary
            };
            let price_g = ui.painter().layout_no_wrap(
                price_str,
                tfont_w(
                    Surface::Panel,
                    TypeRole::Headline,
                    if is_suspended { Weight::Medium } else { Weight::Bold },
                    s,
                ),
                price_ink,
            );
            let price_x = x0 + cols.price_right_x - price_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(price_x, row.center().y - price_g.size().y * 0.5),
                price_g,
                price_ink,
            );

            // Column 1: Bold stock name + optional "常驻" badge on top line, canonical code below
            let left_x = x0 + cols.left_x;
            let left_max_x = x0 + cols.left_max_x;
            let left_w = (left_max_x - left_x).max(24.0 * s);
            let left_clip = Rect::from_min_max(Pos2::new(left_x, row.top()), Pos2::new(left_max_x, row.bottom()));
            let lp = ui.painter().with_clip_rect(left_clip);

            let pin_reserve = if is_pinned { 32.0 * s } else { 0.0 };
            let name_g = fit_single_line_galley(
                &lp,
                &display_name,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                pal.text_primary,
                (left_w - pin_reserve).max(20.0 * s),
            );
            let name_w = name_g.size().x;
            let name_y = row.top() + 2.0 * s;
            paint_crisp_galley(&lp, Pos2::new(left_x, name_y), name_g, pal.text_primary);

            if is_pinned {
                let badge_h = 14.0 * s;
                let badge_g = lp.layout_no_wrap(
                    "常驻".to_owned(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    pal.pin_fg,
                );
                let badge_w = badge_g.size().x + 6.0 * s;
                let bx = left_x + name_w + 4.0 * s;
                if bx + badge_w <= left_max_x + 1.0 {
                    let b_rect = Rect::from_min_size(
                        Pos2::new(bx, name_y + 0.5 * s),
                        Vec2::new(badge_w, badge_h),
                    );
                    lp.rect_filled(b_rect, badge_h * 0.5, pal.pin_bg);
                    paint_crisp_galley(
                        &lp,
                        b_rect.center() - badge_g.mesh_bounds.center().to_vec2(),
                        badge_g,
                        pal.pin_fg,
                    );
                }
            }

            let code_g = fit_single_line_galley(
                &lp,
                &id.canonical(),
                tfont(Surface::Panel, TypeRole::Footnote, s),
                pal.text_muted,
                left_w,
            );
            paint_crisp_galley(
                &lp,
                Pos2::new(left_x, row.bottom() - code_g.size().y - 1.5 * s),
                code_g,
                pal.text_muted,
            );

            // Column 2: Middle Intraday Sparkline
            if let Some((sl, sr)) = cols.spark_x {
                let spark_rect = Rect::from_center_size(
                    Pos2::new(x0 + (sl + sr) * 0.5, row.center().y),
                    Vec2::new((sr - sl).max(20.0 * s), 19.0 * s),
                );
                let spark_pct = pct_opt.or_else(|| {
                    intraday.and_then(|series| {
                        let last = series.points.last()?.price;
                        if series.pre_close.is_finite() && series.pre_close > 0.0 {
                            Some((last - series.pre_close) / series.pre_close * 100.0)
                        } else {
                            None
                        }
                    })
                });
                let spark_col = pal.trend_text(spark_pct);
                paint_intraday_sparkline(ui.painter(), spark_rect, intraday, spark_col, pal, s);
            }

            // Far right: Hover-only minimal delete icon button
            if hovered {
                let del_hot = del_resp.hovered() || del_resp.has_focus();
                if del_hot {
                    ui.painter()
                        .circle_filled(del_rect.center(), 7.5 * s, pal.danger_bg);
                }
                let icon_col = if del_hot {
                    pal.danger_fg
                } else {
                    pal.text_muted
                };
                paint_trash_icon(ui.painter(), del_rect.center(), 10.0 * s, icon_col, s);
            }

            // Subtle horizontal hairline divider between rows
            if show_divider && !hovered {
                ui.painter().hline(
                    (row.left() + 4.0 * s)..=(row.right() - 4.0 * s),
                    row.bottom() + 0.5 * s,
                    Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.hairline),
                );
            }
        }

        if del_resp.clicked() {
            out.commands
                .push(StageCommand::RemoveStockWatchlist(id.clone()));
        } else if main_resp.clicked() {
            self.stock_state.open_detail(id.clone(), Some(idx));
            out.commands.push(StageCommand::RequestStockKline(id.clone()));
            out.commands
                .push(StageCommand::RequestStockIntraday(id.clone()));
        }
    }

    fn render_stock_add(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(180.0);
        let body_h = ui.available_height().clamp(164.0 * s, 192.0 * s);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| body_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }

        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);

        // 1. Header strip: Left segmented switcher ("单条搜索" / "批量粘贴") | Right "← 返回"
        let hdr_h = 22.0 * s;
        let hdr_rect = Rect::from_min_size(body_rect.min, Vec2::new(avail_w, hdr_h));
        let gap = 5.0 * s;
        let single_w = measure_pill_w(ui, "单条搜索", TypeRole::Caption, Weight::Medium, 9.0 * s, s);
        let batch_w = measure_pill_w(ui, "批量粘贴", TypeRole::Caption, Weight::Medium, 9.0 * s, s);
        let back_w = measure_pill_w(ui, "← 返回", TypeRole::Caption, Weight::Medium, 8.0 * s, s);

        let single_rect = Rect::from_min_size(hdr_rect.min, Vec2::new(single_w, hdr_h));
        let batch_rect = Rect::from_min_size(
            Pos2::new(single_rect.right() + gap, hdr_rect.top()),
            Vec2::new(batch_w, hdr_h),
        );
        let back_rect = Rect::from_min_size(
            Pos2::new(hdr_rect.right() - back_w, hdr_rect.top()),
            Vec2::new(back_w, hdr_h),
        );

        if stock_neutral_pill(
            ui,
            single_rect,
            ui.make_persistent_id("stock_add_mode_single"),
            "单条搜索",
            TypeRole::Caption,
            !self.stock_state.batch_paste_mode,
            false,
            true,
            pal,
            s,
        )
        .clicked()
            && self.stock_state.batch_paste_mode
        {
            self.stock_state.batch_paste_mode = false;
            self.stock_state.focus_add_input = true;
            self.stock_state.add_feedback = None;
        }

        if stock_neutral_pill(
            ui,
            batch_rect,
            ui.make_persistent_id("stock_add_mode_batch"),
            "批量粘贴",
            TypeRole::Caption,
            self.stock_state.batch_paste_mode,
            false,
            true,
            pal,
            s,
        )
        .clicked()
            && !self.stock_state.batch_paste_mode
        {
            self.stock_state.batch_paste_mode = true;
            self.stock_state.focus_add_input = true;
            self.stock_state.add_feedback = None;
        }

        if stock_neutral_pill(
            ui,
            back_rect,
            ui.make_persistent_id("stock_add_back_btn"),
            "← 返回",
            TypeRole::Caption,
            false,
            false,
            true,
            pal,
            s,
        )
        .clicked()
        {
            self.stock_state.return_home();
            return;
        }

        let content_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), hdr_rect.bottom() + 6.0 * s),
            body_rect.max,
        );
        let watchlist = &body.settings.stock_watch.watchlist;

        if !self.stock_state.batch_paste_mode {
            // Single Search Mode
            let input_box = Rect::from_min_size(content_rect.min, Vec2::new(avail_w, 28.0 * s));
            let input_id = ui.make_persistent_id("stock_add_search_input");
            let focused = ui.ctx().memory(|m| m.focused() == Some(input_id));

            if ui.is_rect_visible(input_box) {
                let corner = 8.0 * s;
                ui.painter().rect_filled(input_box, corner, pal.input_bg);
                let border_col = if focused {
                    opaque_rgb(pal.accent)
                } else {
                    pal.card_border
                };
                ui.painter().rect_stroke(
                    input_box,
                    corner,
                    Stroke::new((1.0 * s).max(1.0), border_col),
                    StrokeKind::Inside,
                );
                paint_search_glyph(
                    ui.painter(),
                    Pos2::new(input_box.left() + 12.0 * s, input_box.center().y),
                    11.0 * s,
                    if focused { pal.accent } else { pal.text_muted },
                    s,
                );
            }

            let has_text = !self.stock_state.add_input_draft.is_empty();
            let clear_w = if has_text { 20.0 * s } else { 0.0 };
            let line_h = ui.fonts(|f| f.row_height(&tfont(Surface::Panel, TypeRole::Body, s)));
            let half_h = (line_h * 0.5).clamp(7.0 * s, input_box.height() * 0.44);
            let edit_rect = Rect::from_min_max(
                Pos2::new(input_box.left() + 23.0 * s, input_box.center().y - half_h),
                Pos2::new(
                    (input_box.right() - 6.0 * s - clear_w).max(input_box.left() + 60.0 * s),
                    input_box.center().y + half_h,
                ),
            );
            let mut input_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            input_ui.set_clip_rect(ui.clip_rect().intersect(edit_rect));
            let input_resp = input_ui.add_sized(
                edit_rect.size(),
                egui::TextEdit::singleline(&mut self.stock_state.add_input_draft)
                    .id(input_id)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(tfont(Surface::Panel, TypeRole::Body, s))
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("输入代码或名称，如 600519 / 平安银行…")
                            .color(pal.text_muted),
                    ),
            );
            if std::mem::take(&mut self.stock_state.focus_add_input) {
                input_resp.request_focus();
            }

            if has_text {
                let clear_rect = Rect::from_min_size(
                    Pos2::new(input_box.right() - 22.0 * s, input_box.center().y - 9.0 * s),
                    Vec2::splat(18.0 * s),
                );
                let clr = ui
                    .interact(
                        clear_rect,
                        ui.make_persistent_id("stock_add_clear_btn"),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if ui.is_rect_visible(clear_rect) {
                    if clr.hovered() {
                        ui.painter()
                            .circle_filled(clear_rect.center(), 7.5 * s, pal.chip_bg);
                    }
                    let c = clear_rect.center();
                    let d = 2.6 * s;
                    let st = Stroke::new((1.2 * s).max(1.0), pal.text_muted);
                    ui.painter()
                        .line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], st);
                    ui.painter().line_segment(
                        [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)],
                        st,
                    );
                }
                if clr.clicked() {
                    self.stock_state.add_input_draft.clear();
                    self.stock_state.last_searched_query.clear();
                    self.stock_state.focus_add_input = true;
                }
            }

            let query = self.stock_state.add_input_draft.trim().to_owned();
            if !ime_active {
                if query != self.stock_state.last_searched_query {
                    self.stock_state.last_searched_query = query.clone();
                    if !query.is_empty() {
                        out.commands
                            .push(StageCommand::SearchStockSecurities(query.clone()));
                    }
                }
            } else if query != self.stock_state.last_searched_query
                && !ui.ctx().viewport(|v| v.ime_composing)
            {
                ui.ctx().request_repaint();
            }

            let snap = self.stock_snapshot.clone();
            let candidates = merge_search_candidates(&query, snap.as_deref());

            // Strict IME protection: NEVER submit on Enter while IME owns keys or is composing!
            let enter_submit = !ime_active
                && input_resp.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            if enter_submit {
                if let Some(first_new) = candidates.iter().find(|c| !watchlist.contains(&c.id)) {
                    out.commands
                        .push(StageCommand::AddStockWatchlist(vec![first_new.id.clone()]));
                    self.stock_state.add_feedback = Some(format!("已添加 {}", first_new.name));
                    self.stock_state.add_input_draft.clear();
                    self.stock_state.last_searched_query.clear();
                    self.stock_state.focus_add_input = true;
                }
            }

            // Candidate list area
            let cand_rect = Rect::from_min_max(
                Pos2::new(content_rect.left(), input_box.bottom() + 6.0 * s),
                content_rect.max,
            );
            if query.is_empty() {
                if ui.is_rect_visible(cand_rect) {
                    let mut y = cand_rect.top() + 8.0 * s;
                    if let Some(msg) = &self.stock_state.add_feedback {
                        let g = ui.painter().layout_no_wrap(
                            msg.clone(),
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            pal.pin_fg,
                        );
                        let p_rect = Rect::from_center_size(
                            Pos2::new(cand_rect.center().x, y + 9.0 * s),
                            Vec2::new(g.size().x + 14.0 * s, 18.0 * s),
                        );
                        ui.painter().rect_filled(p_rect, 9.0 * s, pal.pin_bg);
                        paint_crisp_galley(
                            ui.painter(),
                            p_rect.center() - g.mesh_bounds.center().to_vec2(),
                            g,
                            pal.pin_fg,
                        );
                        y = p_rect.bottom() + 8.0 * s;
                    }
                    let tip = fit_single_line_galley(
                        ui.painter(),
                        "支持 6 位代码（如 600519）、前缀（sh000001）或简称搜索",
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        pal.text_muted,
                        (cand_rect.width() - 8.0 * s).max(80.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(cand_rect.center().x - tip.size().x * 0.5, y),
                        tip,
                        pal.text_muted,
                    );
                }
            } else if candidates.is_empty() {
                let msg = if snap.as_deref().is_some_and(|sn| sn.search_loading) {
                    "正在搜索证券目录…"
                } else {
                    "未找到匹配证券，请检查代码或切换「批量粘贴」"
                };
                let g = fit_single_line_galley(
                    ui.painter(),
                    msg,
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    pal.text_muted,
                    (cand_rect.width() - 8.0 * s).max(80.0),
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(cand_rect.center().x - g.size().x * 0.5, cand_rect.top() + 14.0 * s),
                    g,
                    pal.text_muted,
                );
            } else {
                let mut cand_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(cand_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                cand_ui.set_clip_rect(ui.clip_rect().intersect(cand_rect));
                configure_floating_scroll_style(&mut cand_ui, pal, s);

                let list_w = cand_rect.width().max(80.0 * s);
                let _ = egui::ScrollArea::vertical()
                    .id_salt("paw_stock_search_candidates")
                    .max_width(list_w)
                    .max_height(cand_rect.height().max(28.0 * s))
                    .min_scrolled_height(0.0)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .auto_shrink([false, false])
                    .show(&mut cand_ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        for cand in &candidates {
                            let already_added = watchlist.contains(&cand.id);
                            let (row, _) = ui
                                .allocate_exact_size(Vec2::new(list_w, 28.0 * s), Sense::hover());
                            let btn_label = if already_added { "已添加" } else { "添加" };
                            let btn_w = measure_pill_w(
                                ui,
                                btn_label,
                                TypeRole::Caption,
                                Weight::Medium,
                                8.0 * s,
                                s,
                            );
                            let btn_h = 20.0 * s;
                            let btn_rect = Rect::from_min_size(
                                Pos2::new(row.right() - btn_w - 3.0 * s, row.center().y - btn_h * 0.5),
                                Vec2::new(btn_w, btn_h),
                            );

                            if ui.is_rect_visible(row) {
                                ui.painter().rect_filled(row, 7.0 * s, pal.card_bg);
                                let left_limit = (btn_rect.left() - 6.0 * s).max(row.left() + 40.0 * s);
                                let lp = ui.painter().with_clip_rect(Rect::from_min_max(
                                    row.min,
                                    Pos2::new(left_limit, row.bottom()),
                                ));
                                let mut cx = row.left() + 7.0 * s;

                                // Exchange pill ("沪" / "深")
                                let ex_g = lp.layout_no_wrap(
                                    cand.id.market.exchange_label().to_owned(),
                                    tfont(Surface::Panel, TypeRole::Caption, s),
                                    pal.pin_fg,
                                );
                                let ex_rect = Rect::from_min_size(
                                    Pos2::new(cx, row.center().y - 8.0 * s),
                                    Vec2::new(ex_g.size().x + 6.0 * s, 16.0 * s),
                                );
                                lp.rect_filled(ex_rect, 4.0 * s, pal.pin_bg);
                                paint_crisp_galley(
                                    &lp,
                                    ex_rect.center() - ex_g.mesh_bounds.center().to_vec2(),
                                    ex_g,
                                    pal.pin_fg,
                                );
                                cx = ex_rect.right() + 5.0 * s;

                                // Code (6-digit)
                                let code_g = lp.layout_no_wrap(
                                    cand.id.code.clone(),
                                    tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                                    pal.text_secondary,
                                );
                                paint_crisp_galley(
                                    &lp,
                                    Pos2::new(cx, row.center().y - code_g.size().y * 0.5),
                                    code_g.clone(),
                                    pal.text_secondary,
                                );
                                cx += code_g.size().x + 5.0 * s;

                                // Type label ("A股" / "指数") on right of name
                                let kind_g = lp.layout_no_wrap(
                                    cand.kind.label().to_owned(),
                                    tfont(Surface::Panel, TypeRole::Footnote, s),
                                    pal.text_muted,
                                );
                                let kind_w = kind_g.size().x + 6.0 * s;
                                let name_max_w = (left_limit - cx - kind_w).max(20.0 * s);
                                let name_g = fit_single_line_galley(
                                    &lp,
                                    &cand.name,
                                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                                    pal.text_primary,
                                    name_max_w,
                                );
                                let name_w = name_g.size().x;
                                paint_crisp_galley(
                                    &lp,
                                    Pos2::new(cx, row.center().y - name_g.size().y * 0.5),
                                    name_g,
                                    pal.text_primary,
                                );
                                let kind_x = cx + name_w + 5.0 * s;
                                if kind_x + kind_g.size().x <= left_limit + 1.0 {
                                    paint_crisp_galley(
                                        &lp,
                                        Pos2::new(kind_x, row.center().y - kind_g.size().y * 0.5),
                                        kind_g,
                                        pal.text_muted,
                                    );
                                }
                            }

                            if already_added {
                                stock_neutral_pill(
                                    ui,
                                    btn_rect,
                                    ui.make_persistent_id(("stock_cand_added", cand.id.canonical())),
                                    btn_label,
                                    TypeRole::Caption,
                                    false,
                                    false,
                                    false,
                                    pal,
                                    s,
                                );
                            } else if stock_primary_pill(
                                ui,
                                btn_rect,
                                ui.make_persistent_id(("stock_cand_add", cand.id.canonical())),
                                btn_label,
                                TypeRole::Caption,
                                pal,
                                true,
                                s,
                            )
                            .clicked()
                            {
                                out.commands
                                    .push(StageCommand::AddStockWatchlist(vec![cand.id.clone()]));
                                self.stock_state.add_feedback = Some(format!("已添加 {}", cand.name));
                                self.stock_state.add_input_draft.clear();
                                self.stock_state.last_searched_query.clear();
                                self.stock_state.focus_add_input = true;
                            }
                        }
                    });
                if ptr_pos.is_some_and(|p| cand_rect.contains(p)) {
                    super::mark_panel_wheel_owned(ui.ctx());
                }
            }
        } else {
            // Batch Paste Mode
            let box_h = 52.0 * s;
            let input_box = Rect::from_min_size(content_rect.min, Vec2::new(avail_w, box_h));
            let batch_id = ui.make_persistent_id("stock_batch_paste_input");
            let focused = ui.ctx().memory(|m| m.focused() == Some(batch_id));
            if ui.is_rect_visible(input_box) {
                let corner = 8.0 * s;
                ui.painter().rect_filled(input_box, corner, pal.input_bg);
                let border = if focused {
                    opaque_rgb(pal.accent)
                } else {
                    pal.card_border
                };
                ui.painter().rect_stroke(
                    input_box,
                    corner,
                    Stroke::new((1.0 * s).max(1.0), border),
                    StrokeKind::Inside,
                );
            }
            let edit_rect = input_box.shrink2(Vec2::new(7.0 * s, 4.0 * s));
            let mut edit_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            edit_ui.set_clip_rect(ui.clip_rect().intersect(edit_rect));
            let batch_resp = edit_ui.add_sized(
                edit_rect.size(),
                egui::TextEdit::multiline(&mut self.stock_state.batch_paste_draft)
                    .id(batch_id)
                    .desired_rows(3)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(tfont(Surface::Panel, TypeRole::Callout, s))
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("每行或逗号分隔代码，如 sh600519, sz000001…")
                            .color(pal.text_muted),
                    ),
            );
            if std::mem::take(&mut self.stock_state.focus_add_input) {
                batch_resp.request_focus();
            }

            let entries = SecurityId::parse_batch_paste(&self.stock_state.batch_paste_draft, watchlist);
            let mut valid_new_ids: Vec<SecurityId> = Vec::new();
            let mut amb_count = 0usize;
            let mut inv_count = 0usize;
            for entry in &entries {
                match entry {
                    BatchPasteEntry::Valid {
                        id,
                        already_added: false,
                        ..
                    } => valid_new_ids.push(id.clone()),
                    BatchPasteEntry::Ambiguous { .. } => amb_count += 1,
                    BatchPasteEntry::Invalid { .. } => inv_count += 1,
                    _ => {}
                }
            }

            let bot_h = 24.0 * s;
            let bot_rect = Rect::from_min_size(
                Pos2::new(content_rect.left(), content_rect.bottom() - bot_h),
                Vec2::new(avail_w, bot_h),
            );
            let prev_rect = Rect::from_min_max(
                Pos2::new(content_rect.left(), input_box.bottom() + 4.0 * s),
                Pos2::new(content_rect.right(), (bot_rect.top() - 4.0 * s).max(input_box.bottom() + 24.0 * s)),
            );

            let mut pending_replace: Option<(String, String)> = None;
            if entries.is_empty() {
                if ui.is_rect_visible(prev_rect) {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        "粘贴代码后在此实时预览去重与校验结果",
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        pal.text_muted,
                        (prev_rect.width() - 8.0 * s).max(80.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(prev_rect.center().x - g.size().x * 0.5, prev_rect.center().y - g.size().y * 0.5),
                        g,
                        pal.text_muted,
                    );
                }
            } else {
                let mut prev_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(prev_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                prev_ui.set_clip_rect(ui.clip_rect().intersect(prev_rect));
                configure_floating_scroll_style(&mut prev_ui, pal, s);

                let pw = prev_rect.width().max(80.0 * s);
                let _ = egui::ScrollArea::vertical()
                    .id_salt("paw_stock_batch_preview")
                    .max_width(pw)
                    .max_height(prev_rect.height().max(24.0 * s))
                    .min_scrolled_height(0.0)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                    .auto_shrink([false, false])
                    .show(&mut prev_ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0 * s;
                        for (idx, entry) in entries.iter().enumerate() {
                            let (row, _) =
                                ui.allocate_exact_size(Vec2::new(pw, 21.0 * s), Sense::hover());
                            if ui.is_rect_visible(row) {
                                ui.painter().rect_filled(row, 5.5 * s, pal.card_bg);
                            }
                            match entry {
                                BatchPasteEntry::Valid {
                                    id,
                                    name_hint,
                                    kind,
                                    already_added,
                                } => {
                                    let left_text = match name_hint {
                                        Some(n) => format!("{} {} ({})", id.canonical(), n, kind.label()),
                                        None => format!("{} ({})", id.canonical(), kind.label()),
                                    };
                                    let (badge, ink) = if *already_added {
                                        ("已添加", pal.text_muted)
                                    } else {
                                        ("可添加", pal.accent)
                                    };
                                    paint_batch_preview_row(ui, row, &left_text, badge, ink, pal, s);
                                }
                                BatchPasteEntry::Duplicate { id } => {
                                    paint_batch_preview_row(
                                        ui,
                                        row,
                                        &id.canonical(),
                                        "重复",
                                        pal.text_muted,
                                        pal,
                                        s,
                                    );
                                }
                                BatchPasteEntry::Invalid { raw, reason } => {
                                    let badge = format!("无效: {reason}");
                                    paint_batch_preview_row(
                                        ui,
                                        row,
                                        raw,
                                        &badge,
                                        pal.danger_fg,
                                        pal,
                                        s,
                                    );
                                }
                                BatchPasteEntry::Ambiguous { raw, candidates } => {
                                    let mut right_x = row.right() - 4.0 * s;
                                    for (cid, _, _) in candidates.iter().rev() {
                                        let lbl = format!("选{}", cid.market.exchange_label());
                                        let bw = measure_pill_w(
                                            ui,
                                            &lbl,
                                            TypeRole::Caption,
                                            Weight::Medium,
                                            5.5 * s,
                                            s,
                                        );
                                        let bh = 17.5 * s;
                                        let b_rect = Rect::from_min_size(
                                            Pos2::new(right_x - bw, row.center().y - bh * 0.5),
                                            Vec2::new(bw, bh),
                                        );
                                        if stock_neutral_pill(
                                            ui,
                                            b_rect,
                                            ui.make_persistent_id(("stock_batch_amb", idx, cid.canonical())),
                                            &lbl,
                                            TypeRole::Caption,
                                            true,
                                            false,
                                            true,
                                            pal,
                                            s,
                                        )
                                        .clicked()
                                        {
                                            pending_replace = Some((raw.clone(), cid.canonical()));
                                        }
                                        right_x = b_rect.left() - 3.5 * s;
                                    }
                                    if ui.is_rect_visible(row) {
                                        let left_w = (right_x - row.left() - 8.0 * s).max(20.0 * s);
                                        let g = fit_single_line_galley(
                                            ui.painter(),
                                            &format!("{raw} · 请选择市场"),
                                            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                                            pal.warn_fg,
                                            left_w,
                                        );
                                        paint_crisp_galley(
                                            ui.painter(),
                                            Pos2::new(row.left() + 6.0 * s, row.center().y - g.size().y * 0.5),
                                            g,
                                            pal.warn_fg,
                                        );
                                    }
                                }
                            }
                        }
                    });
                if ptr_pos.is_some_and(|p| prev_rect.contains(p)) {
                    super::mark_panel_wheel_owned(ui.ctx());
                }
            }
            if let Some((raw, replacement)) = pending_replace {
                self.stock_state.batch_paste_draft =
                    replace_batch_token(&self.stock_state.batch_paste_draft, &raw, &replacement);
            }

            // Bottom import bar
            let import_label = format!("批量导入 ({})", valid_new_ids.len());
            let imp_w = measure_pill_w(ui, &import_label, TypeRole::Caption, Weight::Medium, 10.0 * s, s);
            let imp_rect = Rect::from_min_size(
                Pos2::new(bot_rect.right() - imp_w, bot_rect.center().y - 11.0 * s),
                Vec2::new(imp_w, 22.0 * s),
            );
            if ui.is_rect_visible(bot_rect) {
                let mut summary = format!("可导入 {} 只", valid_new_ids.len());
                if amb_count > 0 {
                    summary.push_str(&format!(" · {amb_count} 项待选"));
                }
                if inv_count > 0 {
                    summary.push_str(&format!(" · {inv_count} 项无效"));
                }
                let sum_w = (imp_rect.left() - bot_rect.left() - 6.0 * s).max(24.0 * s);
                let g = fit_single_line_galley(
                    ui.painter(),
                    &summary,
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    pal.text_secondary,
                    sum_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(bot_rect.left() + 2.0 * s, bot_rect.center().y - g.size().y * 0.5),
                    g,
                    pal.text_secondary,
                );
            }
            if stock_primary_pill(
                ui,
                imp_rect,
                ui.make_persistent_id("stock_batch_import_btn"),
                &import_label,
                TypeRole::Caption,
                pal,
                !valid_new_ids.is_empty(),
                s,
            )
            .clicked()
                && !valid_new_ids.is_empty()
            {
                out.commands.push(StageCommand::AddStockWatchlist(valid_new_ids));
                self.stock_state.batch_paste_draft.clear();
                self.stock_state.return_home();
                return;
            }
        }

        // Plain Escape (when !ime_active) returns to Home
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.stock_state.return_home();
        }
    }

    fn render_stock_detail(
        &mut self,
        ui: &mut egui::Ui,
        _body: &PawPanelBodyData<'_>,
        id: &SecurityId,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(180.0);
        let body_h = ui.available_height().clamp(210.0 * s, 224.0 * s);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| body_rect.contains(p)) {
            super::mark_panel_wheel_owned(ui.ctx());
        }

        let snap = self.stock_snapshot.clone();
        let snap_ref = snap.as_deref();
        let quote = snap_ref.and_then(|sn| sn.quotes.get(id));
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);

        // Keyboard Escape -> return Home restoring scroll & focus
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.stock_state.return_home();
            self.invalidate_tab_measured_height(PawTab::Stock);
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
            ui.ctx().request_repaint();
            return;
        }

        // ==================== Row 1: Quote Hero Header (height 36 * s, matching 图2) ====================
        let hero_h = 36.0 * s;
        let hero_rect = Rect::from_min_size(body_rect.min, Vec2::new(avail_w, hero_h));

        let back_w = 22.0 * s;
        let back_h = 28.0 * s;
        let back_rect = Rect::from_min_size(
            Pos2::new(hero_rect.left(), hero_rect.center().y - back_h * 0.5),
            Vec2::new(back_w, back_h),
        );
        let back_resp = ui
            .interact(
                back_rect,
                ui.make_persistent_id("stock_detail_back_btn"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        back_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "返回自选")
        });
        if ui.is_rect_visible(back_rect) {
            let hovered = back_resp.hovered() || back_resp.has_focus();
            let pressed = back_resp.is_pointer_button_down_on();
            let press_k = if pressed { 0.92 } else { 1.0 };
            let c = back_rect.center();
            if hovered || pressed {
                if pal.is_liquid_glass {
                    let orb_r = Rect::from_center_size(c, Vec2::splat((back_w - 1.0 * s) * press_k));
                    crate::ui::theme::paint_ios26_glass_droplet(
                        ui.painter(),
                        orb_r,
                        orb_r.height() * 0.5,
                        if hovered { 1.0 } else { 0.0 },
                        if pressed { 1.0 } else { 0.0 },
                        false,
                        1.0,
                        s,
                    );
                } else {
                    ui.painter()
                        .circle_filled(c, back_w * 0.46 * press_k, pal.hover_fill);
                }
            }
            let fg = if hovered {
                pal.text_primary
            } else {
                pal.text_secondary
            };
            paint_stock_back_arrow(ui.painter(), c, 11.8 * s * press_k, fg, s);
        }
        if back_resp.clicked() {
            self.stock_state.return_home();
            self.invalidate_tab_measured_height(PawTab::Stock);
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
            ui.ctx().request_repaint();
            return;
        }

        if ui.is_rect_visible(hero_rect) {
            let is_suspended = quote.is_some_and(|q| q.status == QuoteStatus::Suspended);
            let pct_opt = if is_suspended {
                None
            } else {
                quote.and_then(|q| q.pct_change)
            };
            let pct_str = format_signed_pct(pct_opt);
            let (pill_bg, pill_fg) = pal.trend_pill(pct_opt);
            let price_str = if is_suspended {
                "停牌".to_owned()
            } else {
                format_price(quote.and_then(|q| q.price))
            };
            let price_col = if is_suspended {
                pal.text_muted
            } else {
                pal.trend_text(pct_opt)
            };

            // Right: Prominent hero price (Numeral 20pt Bold) + soft-tinted rounded pct pill (+19.98%)
            let pct_g = ui.painter().layout_no_wrap(
                pct_str,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                pill_fg,
            );
            let pill_w = (pct_g.size().x + 12.0 * s).max(52.0 * s);
            let pill_h = 21.0 * s;
            let pill_rect = Rect::from_min_size(
                Pos2::new(hero_rect.right() - pill_w, hero_rect.center().y - pill_h * 0.5),
                Vec2::new(pill_w, pill_h),
            );
            ui.painter().rect_filled(pill_rect, 6.0 * s, pill_bg);
            paint_crisp_galley(
                ui.painter(),
                pill_rect.center() - pct_g.mesh_bounds.center().to_vec2(),
                pct_g,
                pill_fg,
            );

            let price_role = if avail_w < 270.0 * s {
                TypeRole::Title2
            } else {
                TypeRole::Numeral
            };
            let price_weight = if is_suspended { Weight::Medium } else { Weight::Bold };
            let price_g = ui.painter().layout_no_wrap(
                price_str,
                tfont_w(Surface::Panel, price_role, price_weight, s),
                price_col,
            );
            let price_gap = 6.5 * s;
            let price_x = pill_rect.left() - price_gap - price_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(price_x, hero_rect.center().y - price_g.size().y * 0.5),
                price_g,
                price_col,
            );

            // Left (beside back arrow): 2-line stack — Full bold stock name ("中际旭创") + spaced code ("SZ 300308")
            let info_left = back_rect.right() + 5.0 * s;
            let info_right = (price_x - 8.0 * s).max(info_left + 44.0 * s);
            let info_w = (info_right - info_left).max(40.0 * s);
            let info_clip = Rect::from_min_max(
                Pos2::new(info_left, hero_rect.top()),
                Pos2::new(info_right, hero_rect.bottom()),
            );
            let lp = ui.painter().with_clip_rect(info_clip);

            let name = resolve_display_name(id, quote);
            let name_g = fit_single_line_galley(
                &lp,
                &name,
                tfont_w(Surface::Panel, TypeRole::Title2, Weight::Bold, s),
                pal.text_primary,
                info_w,
            );
            paint_crisp_galley(
                &lp,
                Pos2::new(info_left, hero_rect.top() + 0.5 * s),
                name_g,
                pal.text_primary,
            );

            let spaced_code = format_spaced_code(id);
            let code_g = fit_single_line_galley(
                &lp,
                &spaced_code,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                pal.text_muted,
                info_w,
            );
            paint_crisp_galley(
                &lp,
                Pos2::new(info_left, hero_rect.bottom() - code_g.size().y - 0.5 * s),
                code_g,
                pal.text_muted,
            );
        }

        // Resolve active dataset and handle keyboard Left/Right stepping BEFORE drawing Row 2 MA readout
        let mode = self.stock_state.chart_mode;
        let kline_ref = mode.kline_period().and_then(|period| {
            snap_ref.and_then(|sn| {
                sn.period_klines
                    .get(&(id.clone(), period))
                    .or_else(|| (period == KlinePeriod::Day).then(|| sn.klines.get(id)).flatten())
            })
        });
        let intraday_ref = if mode == StockChartMode::Intraday {
            snap_ref.and_then(|sn| sn.intraday.get(id))
        } else {
            None
        };
        let visible_count = match mode.kline_period() {
            Some(_) => kline_ref.map_or(0, |k| k.bars.len().min(60)),
            None => intraday_ref.map_or(0, |series| series.points.len()),
        };

        if visible_count > 0 && !ime_active {
            if let Some(cur) = self.stock_state.hover_bar_index {
                if cur >= visible_count {
                    self.stock_state.hover_bar_index = Some(visible_count - 1);
                }
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft)) {
                self.stock_state.hover_from_keyboard = true;
                self.stock_state.hover_bar_index = Some(match self.stock_state.hover_bar_index {
                    None => visible_count - 1,
                    Some(i) => i.saturating_sub(1),
                });
            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowRight)) {
                self.stock_state.hover_from_keyboard = true;
                self.stock_state.hover_bar_index = Some(match self.stock_state.hover_bar_index {
                    None => visible_count - 1,
                    Some(i) => (i + 1).min(visible_count - 1),
                });
            }
        } else {
            self.stock_state.hover_bar_index = None;
            self.stock_state.hover_from_keyboard = false;
        }

        // Precompute MA5 / MA10 once so Row 2 readout and K-line curves share exact values
        let (kline_visible_start, ma5_vec, ma10_vec) = match kline_ref {
            Some(k) if !k.bars.is_empty() => {
                let start = k.bars.len().saturating_sub(60);
                let m5 = compute_sma(&k.bars, start, 5);
                let m10 = compute_sma(&k.bars, start, 10);
                (start, m5, m10)
            }
            _ => (0, Vec::new(), Vec::new()),
        };

        // ==================== Row 2: Mist-Blue Period Switcher + Inline MA Values ====================
        let period_h = 22.0 * s;
        let period_rect = Rect::from_min_size(
            Pos2::new(body_rect.left(), hero_rect.bottom() + 5.0 * s),
            Vec2::new(avail_w, period_h),
        );

        let compact_seg = avail_w < 340.0 * s;
        let seg_h = 21.0 * s;
        let seg_pad = 1.5 * s;
        let seg_h_pad = if compact_seg { 4.0 * s } else { 5.5 * s };
        let seg_min_w = if compact_seg { 24.0 * s } else { 28.0 * s };
        let seg_widths: [f32; 4] = StockChartMode::ALL.map(|m| {
            measure_pill_w(ui, m.label(), TypeRole::Caption, Weight::Medium, seg_h_pad, s).max(seg_min_w)
        });
        let seg_total_w: f32 = seg_widths.iter().sum::<f32>() + seg_pad * 2.0;
        let seg_rect = Rect::from_min_size(
            Pos2::new(period_rect.left(), period_rect.center().y - seg_h * 0.5),
            Vec2::new(seg_total_w, seg_h),
        );

        if ui.is_rect_visible(seg_rect) {
            ui.painter().rect_filled(seg_rect, 6.5 * s, pal.chip_bg);
        }

        let mut sx = seg_rect.left() + seg_pad;
        let seg_inner_h = (seg_h - seg_pad * 2.0).max(12.0 * s);
        let seg_inner_y = seg_rect.center().y - seg_inner_h * 0.5;
        let mut switched_mode: Option<StockChartMode> = None;
        for (i, m) in StockChartMode::ALL.into_iter().enumerate() {
            let sw = seg_widths[i];
            let btn_rect = Rect::from_min_size(Pos2::new(sx, seg_inner_y), Vec2::new(sw, seg_inner_h));
            sx += sw;
            let active = self.stock_state.chart_mode == m;
            let resp = ui
                .interact(
                    btn_rect,
                    ui.make_persistent_id(("stock_chart_mode", m.label())),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, m.label())
            });
            if ui.is_rect_visible(btn_rect) {
                let hovered = resp.hovered() || resp.has_focus();
                let fg = if active {
                    // Mist-blue active segment (zero red/green on controls!)
                    ui.painter()
                        .rect_filled(btn_rect, 5.0 * s, pal.mist_active_bg);
                    pal.mist_active_fg
                } else if hovered {
                    ui.painter().rect_filled(btn_rect, 5.0 * s, pal.chip_hover);
                    pal.text_primary
                } else {
                    pal.text_secondary
                };
                let g = fit_single_line_galley(
                    ui.painter(),
                    m.label(),
                    tfont_w(
                        Surface::Panel,
                        TypeRole::Caption,
                        if active { Weight::Bold } else { Weight::Medium },
                        s,
                    ),
                    fg,
                    (btn_rect.width() - 3.0 * s).max(10.0),
                );
                paint_crisp_galley(
                    ui.painter(),
                    btn_rect.center() - g.mesh_bounds.center().to_vec2(),
                    g,
                    fg,
                );
            }
            if resp.clicked() && !active {
                switched_mode = Some(m);
            }
        }
        if let Some(next_mode) = switched_mode {
            self.stock_state.chart_mode = next_mode;
            self.stock_state.hover_bar_index = None;
            self.stock_state.hover_from_keyboard = false;
            match next_mode.kline_period() {
                Some(period) => {
                    out.commands
                        .push(StageCommand::RequestStockKlinePeriod(id.clone(), period));
                }
                None => {
                    let needs_intraday = snap_ref
                        .and_then(|sn| sn.intraday.get(id))
                        .map_or(true, |sr| sr.points.is_empty() || sr.error.is_some());
                    if needs_intraday {
                        out.commands
                            .push(StageCommand::RequestStockIntraday(id.clone()));
                    }
                }
            }
        }

        // Inline MA5 / MA10 (or 均价 / 昨收 in Intraday) right beside the period bar on the SAME row!
        if ui.is_rect_visible(period_rect) {
            let ma_left = seg_rect.right() + 9.0 * s;
            let ma_right = period_rect.right();
            if ma_right > ma_left + 24.0 * s {
                let ma_clip = Rect::from_min_max(
                    Pos2::new(ma_left, period_rect.top()),
                    Pos2::new(ma_right, period_rect.bottom()),
                );
                let mp = ui.painter().with_clip_rect(ma_clip);
                let cy = period_rect.center().y;
                let ma_font = if ma_clip.width() < 165.0 * s {
                    tfont(Surface::Panel, TypeRole::Axis, s)
                } else {
                    tfont(Surface::Panel, TypeRole::Footnote, s)
                };
                let sw_len = 6.5 * s;
                let mut lx = ma_left;

                match self.stock_state.chart_mode.kline_period() {
                    Some(_) => {
                        let n = ma5_vec.len();
                        if n > 0 {
                            let ref_idx = self
                                .stock_state
                                .hover_bar_index
                                .filter(|&i| i < n)
                                .unwrap_or(n - 1);
                            let ma5_val = ma5_vec.get(ref_idx).copied().flatten();
                            let ma10_val = ma10_vec.get(ref_idx).copied().flatten();
                            for (tag, val_opt, col) in [
                                ("MA5", ma5_val, pal.ma5_line),
                                ("MA10", ma10_val, pal.ma10_line),
                            ] {
                                let Some(v) = val_opt else { continue };
                                let label = format!("{tag} {v:.2}");
                                let g = mp.layout_no_wrap(label, ma_font.clone(), col);
                                let item_w = sw_len + 3.0 * s + g.size().x;
                                if lx + item_w > ma_right + 1.0 {
                                    break;
                                }
                                mp.line_segment(
                                    [Pos2::new(lx, cy), Pos2::new(lx + sw_len, cy)],
                                    Stroke::new((1.55 * s).clamp(1.2, 1.9), col),
                                );
                                paint_crisp_galley(
                                    &mp,
                                    Pos2::new(lx + sw_len + 3.0 * s, cy - g.size().y * 0.5),
                                    g,
                                    col,
                                );
                                lx += item_w + 9.0 * s;
                            }
                        }
                    }
                    None => {
                        let pre_close = intraday_ref
                            .map(|sr| sr.pre_close)
                            .filter(|p| p.is_finite() && *p > 0.0)
                            .or_else(|| {
                                quote
                                    .and_then(|q| q.pre_close)
                                    .filter(|p| p.is_finite() && *p > 0.0)
                            });
                        let avg_val = intraday_ref.and_then(|sr| {
                            let n = sr.points.len();
                            if n == 0 {
                                return None;
                            }
                            let idx = self
                                .stock_state
                                .hover_bar_index
                                .filter(|&i| i < n)
                                .unwrap_or(n - 1);
                            sr.points[idx]
                                .avg_price
                                .filter(|a| a.is_finite() && *a > 0.0)
                        });
                        if let Some(avg) = avg_val {
                            let g = mp.layout_no_wrap(
                                format!("均价 {avg:.2}"),
                                ma_font.clone(),
                                pal.vwap_line,
                            );
                            let item_w = sw_len + 3.0 * s + g.size().x;
                            if lx + item_w <= ma_right + 1.0 {
                                mp.line_segment(
                                    [Pos2::new(lx, cy), Pos2::new(lx + sw_len, cy)],
                                    Stroke::new((1.55 * s).clamp(1.2, 1.9), pal.vwap_line),
                                );
                                paint_crisp_galley(
                                    &mp,
                                    Pos2::new(lx + sw_len + 3.0 * s, cy - g.size().y * 0.5),
                                    g,
                                    pal.vwap_line,
                                );
                                lx += item_w + 9.0 * s;
                            }
                        }
                        if let Some(pc) = pre_close {
                            let g = mp.layout_no_wrap(
                                format!("昨收 {pc:.2}"),
                                ma_font,
                                pal.text_muted,
                            );
                            if lx + g.size().x <= ma_right + 1.0 {
                                paint_crisp_galley(
                                    &mp,
                                    Pos2::new(lx, cy - g.size().y * 0.5),
                                    g,
                                    pal.text_muted,
                                );
                            }
                        }
                    }
                }
            }
        }

        // ==================== De-boxed Chart Area (K-line + Volume + Shared Date Axis) ====================
        let plot_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), period_rect.bottom() + 4.0 * s),
            body_rect.max,
        );
        let prev_hover = self.stock_state.hover_bar_index;

        match self.stock_state.chart_mode.kline_period() {
            Some(period) => {
                let kline = snap_ref.and_then(|sn| {
                    sn.period_klines
                        .get(&(id.clone(), period))
                        .or_else(|| (period == KlinePeriod::Day).then(|| sn.klines.get(id)).flatten())
                });
                let is_loading = snap_ref.is_some_and(|sn| {
                    sn.kline_period_loading
                        .as_ref()
                        .is_some_and(|(lid, lp, _)| lid == id && *lp == period)
                        || (period == KlinePeriod::Day
                            && sn.kline_loading.as_ref().is_some_and(|(lid, _)| lid == id))
                });
                let (m5_slice, m10_slice) = if switched_mode.is_none() {
                    (Some(ma5_vec.as_slice()), Some(ma10_vec.as_slice()))
                } else {
                    (None, None)
                };
                self.render_stock_kline_chart(
                    ui,
                    plot_rect,
                    id,
                    period,
                    kline,
                    kline_visible_start,
                    m5_slice,
                    m10_slice,
                    is_loading,
                    pal,
                    s,
                    out,
                );
            }
            None => {
                let intraday = snap_ref.and_then(|sn| sn.intraday.get(id));
                let is_loading = snap_ref.is_some_and(|sn| {
                    sn.intraday_loading
                        .as_ref()
                        .is_some_and(|(lid, _)| lid == id)
                });
                self.render_stock_intraday_chart(
                    ui, plot_rect, id, quote, intraday, is_loading, pal, s, out,
                );
            }
        }

        if prev_hover != self.stock_state.hover_bar_index {
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_kline_chart(
        &mut self,
        ui: &mut egui::Ui,
        plot_rect: Rect,
        id: &SecurityId,
        period: KlinePeriod,
        kline: Option<&KlineSeries>,
        precomputed_start: usize,
        precomputed_ma5: Option<&[Option<f64>]>,
        precomputed_ma10: Option<&[Option<f64>]>,
        is_loading: bool,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let all_bars: &[DailyBar] = kline.map_or(&[], |k| k.bars.as_slice());
        let visible_start = all_bars.len().saturating_sub(60);
        let bars: &[DailyBar] = &all_bars[visible_start..];

        if bars.is_empty() {
            let err_text = kline.and_then(|k| k.error.as_deref());
            if is_loading || (kline.is_none() && err_text.is_none()) {
                if ui.is_rect_visible(plot_rect) {
                    let g = ui.painter().layout_no_wrap(
                        format!("正在加载最近 60 根{}…", period.label()),
                        tfont(Surface::Panel, TypeRole::Callout, s),
                        pal.text_muted,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        plot_rect.center() - g.mesh_bounds.center().to_vec2(),
                        g,
                        pal.text_muted,
                    );
                }
            } else {
                let fallback = format!("暂无{}数据", period.label());
                let msg = err_text.unwrap_or(&fallback);
                if ui.is_rect_visible(plot_rect) {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        msg,
                        tfont(Surface::Panel, TypeRole::Callout, s),
                        pal.text_secondary,
                        (plot_rect.width() - 16.0 * s).max(60.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(
                            plot_rect.center().x - g.size().x * 0.5,
                            plot_rect.center().y - 16.0 * s,
                        ),
                        g,
                        pal.text_secondary,
                    );
                }
                let retry_w = measure_pill_w(ui, "重试", TypeRole::Caption, Weight::Medium, 10.0 * s, s);
                let retry_rect = Rect::from_center_size(
                    Pos2::new(plot_rect.center().x, plot_rect.center().y + 10.0 * s),
                    Vec2::new(retry_w, 21.0 * s),
                );
                if stock_primary_pill(
                    ui,
                    retry_rect,
                    ui.make_persistent_id(("stock_kline_retry", id.canonical(), period.label())),
                    "重试",
                    TypeRole::Caption,
                    pal,
                    true,
                    s,
                )
                .clicked()
                {
                    out.commands
                        .push(StageCommand::RequestStockKlinePeriod(id.clone(), period));
                }
            }
            return;
        }

        let n = bars.len();
        let owned_ma5;
        let owned_ma10;
        let (ma5, ma10): (&[Option<f64>], &[Option<f64>]) = match (precomputed_ma5, precomputed_ma10) {
            (Some(m5), Some(m10)) if precomputed_start == visible_start && m5.len() == n && m10.len() == n => {
                (m5, m10)
            }
            _ => {
                owned_ma5 = compute_sma(all_bars, visible_start, 5);
                owned_ma10 = compute_sma(all_bars, visible_start, 10);
                (&owned_ma5, &owned_ma10)
            }
        };

        // Compute Y range across candles + finite MA values (handles flat prices cleanly)
        let mut candle_min = f64::INFINITY;
        let mut candle_max = f64::NEG_INFINITY;
        let mut min_lo_idx = 0usize;
        let mut max_hi_idx = 0usize;
        for (i, b) in bars.iter().enumerate() {
            if b.low.is_finite() && b.low < candle_min {
                candle_min = b.low;
                min_lo_idx = i;
            }
            if b.high.is_finite() && b.high > candle_max {
                candle_max = b.high;
                max_hi_idx = i;
            }
        }
        let mut raw_min = candle_min;
        let mut raw_max = candle_max;
        for &v in ma5.iter().chain(ma10.iter()).flatten() {
            if v.is_finite() {
                raw_min = raw_min.min(v);
                raw_max = raw_max.max(v);
            }
        }
        let (y_min, y_max) = if !raw_min.is_finite() || !raw_max.is_finite() {
            (0.0, 1.0)
        } else if (raw_max - raw_min).abs() < 1e-6 {
            let pad = (raw_max.abs() * 0.01).max(0.10);
            (raw_min - pad, raw_max + pad)
        } else {
            let pad = (raw_max - raw_min) * 0.08;
            (raw_min - pad, raw_max + pad)
        };
        let y_mid = (y_min + y_max) * 0.5;

        // Reserve compact right price-axis gutter so labels sit cleanly to the right of candles
        let axis_font = tfont(Surface::Panel, TypeRole::Axis, s);
        let max_tick_w = [y_max, y_mid, y_min]
            .into_iter()
            .map(|v| {
                ui.painter()
                    .layout_no_wrap(format!("{v:.2}"), axis_font.clone(), pal.axis_text)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        let axis_gutter_w = (max_tick_w + 8.0 * s).clamp(36.0 * s, 58.0 * s);

        let pad_l = 1.0 * s;
        let pad_r = (axis_gutter_w + 1.0 * s).min((plot_rect.width() * 0.28).max(36.0 * s));
        let pad_t = 2.0 * s;
        let pad_b = 1.0 * s;

        let inner = Rect::from_min_max(
            Pos2::new(plot_rect.left() + pad_l, plot_rect.top() + pad_t),
            Pos2::new(
                (plot_rect.right() - pad_r).max(plot_rect.left() + 60.0 * s),
                plot_rect.bottom() - pad_b,
            ),
        );
        let date_h = 14.0 * s;
        let gap_v = 6.0 * s;
        let usable_h = (inner.height() - date_h - gap_v - 1.5 * s).max(44.0 * s);
        let kline_h = usable_h * 0.72;
        let vol_h = (usable_h - kline_h).max(16.0 * s);

        let kline_rect = Rect::from_min_size(inner.min, Vec2::new(inner.width(), kline_h));
        let vol_rect = Rect::from_min_size(
            Pos2::new(inner.left(), kline_rect.bottom() + gap_v),
            Vec2::new(inner.width(), vol_h),
        );
        let date_rect = Rect::from_min_size(
            Pos2::new(inner.left(), vol_rect.bottom() + 1.5 * s),
            Vec2::new(inner.width(), date_h),
        );
        let chart_sense_rect = Rect::from_min_max(
            kline_rect.min,
            Pos2::new(kline_rect.right(), vol_rect.bottom()),
        );

        let chart_resp = ui.interact(
            chart_sense_rect,
            ui.make_persistent_id(("stock_kline_canvas", id.canonical(), period.label())),
            Sense::hover(),
        );
        let chart_x0 = kline_rect.left();
        let chart_w = kline_rect.width().max(1.0);
        let slot_w = chart_w / n as f32;
        let bar_x = |i: usize| -> f32 {
            if n == 1 {
                kline_rect.center().x
            } else {
                chart_x0 + (i as f32 + 0.5) * slot_w
            }
        };
        let bar_w = if n == 1 {
            (10.0 * s).min(chart_w * 0.12).max(3.5)
        } else {
            (slot_w * 0.62).clamp(2.0, 9.0 * s)
        };

        if let Some(hover_pos) = chart_resp
            .hover_pos()
            .filter(|pos| chart_sense_rect.contains(*pos))
        {
            let idx = if n == 1 {
                0
            } else {
                (((hover_pos.x - chart_x0) / slot_w).floor() as isize)
                    .clamp(0, (n - 1) as isize) as usize
            };
            self.stock_state.hover_bar_index = Some(idx);
            self.stock_state.hover_from_keyboard = false;
        } else if !self.stock_state.hover_from_keyboard {
            self.stock_state.hover_bar_index = None;
        }

        if !ui.is_rect_visible(plot_rect) {
            return;
        }

        let painter = ui.painter().with_clip_rect(plot_rect);
        let ppp = ui.ctx().pixels_per_point().max(0.5);

        // 0. De-boxed clean canvas: hairline divider between K-line and Volume + subtle bottom baseline
        let divider_y = (kline_rect.bottom() + vol_rect.top()) * 0.5;
        painter.hline(
            plot_rect.left()..=plot_rect.right(),
            divider_y,
            Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
        );
        painter.hline(
            kline_rect.left()..=kline_rect.right(),
            vol_rect.bottom(),
            Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
        );

        let price_top = (kline_rect.top() + 8.0 * s).min(kline_rect.center().y);
        let price_bot = (kline_rect.bottom() - 8.0 * s).max(price_top + 14.0 * s);
        let price_span_h = (price_bot - price_top).max(1.0);
        let price_to_y = |p: f64| -> f32 {
            let ratio = ((p - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32;
            price_bot - ratio * price_span_h
        };

        // 1. 3 Subtle Horizontal Price Gridlines + Clean Right-Aligned Price Labels
        let grid_stroke = Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.grid_line);
        let axis_right = plot_rect.right() - 1.0 * s;
        let axis_left = kline_rect.right() + 4.0 * s;
        let axis_max_w = (axis_right - axis_left).max(18.0 * s);
        for val in [y_max, y_mid, y_min] {
            let gy = price_to_y(val);
            painter.hline(kline_rect.x_range(), gy, grid_stroke);
            let tick_g = fit_single_line_galley(
                &painter,
                &format!("{val:.2}"),
                axis_font.clone(),
                pal.axis_text,
                axis_max_w,
            );
            let tx = axis_right - tick_g.size().x;
            let ty = (gy - tick_g.size().y * 0.5)
                .clamp(kline_rect.top() + 0.5 * s, kline_rect.bottom() - tick_g.size().y);
            paint_crisp_galley(&painter, Pos2::new(tx, ty), tick_g, pal.axis_text);
        }

        // 2. Candlesticks (crisp pixel-snapped wicks + fuller rounded bodies)
        let wick_w = (1.0 * s).clamp(0.95, 1.35);
        let min_body_h = (1.5 * s).max(1.5);
        let body_rad = if bar_w >= 4.0 * s { 0.8 * s } else { 0.35 };
        for (i, bar) in bars.iter().enumerate() {
            let cx = bar_x(i);
            let wick_x = (cx * ppp).round() / ppp;
            let col = pal.candle_color(bar.open, bar.close);
            let y_high = price_to_y(bar.high);
            let y_low = price_to_y(bar.low);
            painter.line_segment(
                [Pos2::new(wick_x, y_high), Pos2::new(wick_x, y_low)],
                Stroke::new(wick_w, col),
            );

            let y_open = price_to_y(bar.open);
            let y_close = price_to_y(bar.close);
            let mut top = y_open.min(y_close);
            let mut bot = y_open.max(y_close);
            if bot - top < min_body_h {
                let mid = (top + bot) * 0.5;
                top = mid - min_body_h * 0.5;
                bot = mid + min_body_h * 0.5;
            }
            let body = Rect::from_min_max(
                Pos2::new(cx - bar_w * 0.5, top),
                Pos2::new(cx + bar_w * 0.5, bot),
            );
            painter.rect_filled(body, body_rad, col);
        }

        // 3. Smooth MA10 (blue) & MA5 (warm amber) Trend Curves (values live beside Period Bar!)
        let ma_stroke_w = (1.15 * s).clamp(1.0, 1.5);
        paint_ma_curve(
            &painter,
            ma10,
            bar_x,
            price_to_y,
            Stroke::new(ma_stroke_w, pal.ma10_line),
        );
        paint_ma_curve(
            &painter,
            ma5,
            bar_x,
            price_to_y,
            Stroke::new(ma_stroke_w, pal.ma5_line),
        );

        // 4. High & Low Angled Leader-Line Callouts right beside peak/trough wicks (╱— 973.80 / 377.96 —╱)
        if n >= 2
            && candle_max.is_finite()
            && candle_min.is_finite()
            && (candle_max - candle_min) > 1e-6
        {
            let peak_font = tfont(Surface::Panel, TypeRole::Axis, s);
            let peak_ink = pal.text_primary;
            let leader_stroke = Stroke::new((0.9 * s).clamp(0.8, 1.15), pal.axis_text);
            let diag_x = 4.0 * s;
            let diag_y = 4.5 * s;
            let horiz_x = 5.0 * s;
            let gap_txt = 2.0 * s;
            let mut placed_hi: Option<Rect> = None;

            for (peak_idx, price_val, is_high) in [
                (max_hi_idx, candle_max, true),
                (min_lo_idx, candle_min, false),
            ] {
                let px = bar_x(peak_idx);
                let py = price_to_y(price_val);
                let g = painter.layout_no_wrap(format!("{price_val:.2}"), peak_font.clone(), peak_ink);
                let gw = g.size().x;
                let gh = g.size().y;

                // High peak prefers up-right (╱— 973.80); low trough prefers down-left (377.96 —╱)
                let prefer_right = is_high;
                let fits_right = px + diag_x + horiz_x + gap_txt + gw + 1.5 * s <= kline_rect.right();
                let fits_left = px - diag_x - horiz_x - gap_txt - gw - 1.5 * s >= kline_rect.left();
                let initial_right = if prefer_right {
                    fits_right || !fits_left
                } else {
                    !fits_left && fits_right
                };

                let build_callout = |go_right: bool| -> (Pos2, Pos2, Pos2, Rect) {
                    let dir = if go_right { 1.0_f32 } else { -1.0_f32 };
                    let knee_y = if is_high {
                        (py - diag_y).max(kline_rect.top() + gh * 0.5 + 0.5 * s)
                    } else {
                        (py + diag_y).min(kline_rect.bottom() - gh * 0.5 - 0.5 * s)
                    };
                    let p0 = Pos2::new(px, py);
                    let knee_x = (px + dir * diag_x).clamp(kline_rect.left() + 1.0 * s, kline_rect.right() - 1.0 * s);
                    let end_x = (knee_x + dir * horiz_x).clamp(kline_rect.left() + 1.0 * s, kline_rect.right() - 1.0 * s);
                    let raw_tx = if go_right {
                        end_x + gap_txt
                    } else {
                        end_x - gap_txt - gw
                    };
                    let min_tx = kline_rect.left() + 1.0 * s;
                    let max_tx = (kline_rect.right() - gw - 1.0 * s).max(min_tx);
                    let tx = raw_tx.clamp(min_tx, max_tx);
                    let min_ty = kline_rect.top() + 0.5 * s;
                    let max_ty = (kline_rect.bottom() - gh - 0.5 * s).max(min_ty);
                    let ty = (knee_y - gh * 0.5).clamp(min_ty, max_ty);
                    let lbl_rect = Rect::from_min_size(Pos2::new(tx, ty), Vec2::new(gw, gh));
                    (p0, Pos2::new(knee_x, knee_y), Pos2::new(end_x, knee_y), lbl_rect)
                };

                let (mut p0, mut knee, mut end, mut lbl_rect) = build_callout(initial_right);
                if let Some(prev_r) = placed_hi {
                    if lbl_rect.expand(1.5 * s).intersects(prev_r) {
                        let alt = build_callout(!initial_right);
                        if !alt.3.expand(1.5 * s).intersects(prev_r) {
                            p0 = alt.0;
                            knee = alt.1;
                            end = alt.2;
                            lbl_rect = alt.3;
                        }
                    }
                }
                if is_high {
                    placed_hi = Some(lbl_rect);
                }
                painter.add(egui::Shape::line(vec![p0, knee, end], leader_stroke));
                paint_crisp_galley(&painter, lbl_rect.min, g, peak_ink);
            }
        }

        // 5. Airy Volume Pane (~58% alpha red/green bars sharing exact bar_x(i) + "成交量" label)
        let max_vol = bars
            .iter()
            .filter_map(|b| b.volume)
            .filter(|v| v.is_finite() && *v > 0.0)
            .fold(0.0_f64, f64::max);
        if max_vol <= 0.0 {
            let no_vol = painter.layout_no_wrap(
                "无量能数据".to_owned(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                vol_rect.center() - no_vol.mesh_bounds.center().to_vec2(),
                no_vol,
                pal.axis_text,
            );
        } else {
            let vol_unit = bars
                .iter()
                .rev()
                .find(|b| b.volume.is_some_and(|v| v.is_finite() && v > 0.0))
                .map_or(VolumeUnit::Lots, |b| b.volume_unit);
            let vol_usable_h = (vol_rect.height() - 9.0 * s).max(6.0 * s);
            for (i, bar) in bars.iter().enumerate() {
                if let Some(v) = bar.volume.filter(|v| v.is_finite() && *v > 0.0) {
                    let cx = bar_x(i);
                    let col = with_alpha(pal.candle_color(bar.open, bar.close), 148);
                    let vh = ((v / max_vol) as f32 * vol_usable_h).max(1.2);
                    let vr = Rect::from_min_max(
                        Pos2::new(cx - bar_w * 0.5, vol_rect.bottom() - vh),
                        Pos2::new(cx + bar_w * 0.5, vol_rect.bottom()),
                    );
                    painter.rect_filled(vr, 0.5, col);
                }
            }
            let vol_lbl = painter.layout_no_wrap(
                "成交量".to_owned(),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(vol_rect.left() + 1.0 * s, vol_rect.top() + 0.5 * s),
                vol_lbl,
                pal.axis_text,
            );
            let max_v_str = format_volume_compact(Some(max_vol), vol_unit);
            let max_v_g = fit_single_line_galley(
                &painter,
                &max_v_str,
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.axis_text,
                axis_max_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(axis_right - max_v_g.size().x, vol_rect.top() + 0.5 * s),
                max_v_g,
                pal.axis_text,
            );
        }

        // 6. Shared Bottom Date Axis aligned directly under candle & volume bar columns
        let date_font = tfont(Surface::Panel, TypeRole::Axis, s);
        let first_g = painter.layout_no_wrap(
            format_short_date_for_period(&bars[0].date, period).to_owned(),
            date_font.clone(),
            pal.axis_text,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(date_rect.left(), date_rect.center().y - first_g.size().y * 0.5),
            first_g,
            pal.axis_text,
        );
        if n >= 3 {
            let mid_idx = n / 2;
            let mid_g = painter.layout_no_wrap(
                format_short_date_for_period(&bars[mid_idx].date, period).to_owned(),
                date_font.clone(),
                pal.axis_text,
            );
            let mid_x = (bar_x(mid_idx) - mid_g.size().x * 0.5)
                .clamp(date_rect.left(), (date_rect.right() - mid_g.size().x).max(date_rect.left()));
            paint_crisp_galley(
                &painter,
                Pos2::new(mid_x, date_rect.center().y - mid_g.size().y * 0.5),
                mid_g,
                pal.axis_text,
            );
        }
        if n >= 2 {
            let last_g = painter.layout_no_wrap(
                format_short_date_for_period(&bars[n - 1].date, period).to_owned(),
                date_font,
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(
                    date_rect.right() - last_g.size().x,
                    date_rect.center().y - last_g.size().y * 0.5,
                ),
                last_g,
                pal.axis_text,
            );
        }

        // Subtle "更新中…" corner tag when refreshing cached bars
        if is_loading {
            let tag_g = painter.layout_no_wrap(
                "更新中…".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.axis_text,
            );
            let tag_pos = Pos2::new(
                kline_rect.right() - tag_g.size().x - 2.0 * s,
                kline_rect.top() + 0.5 * s,
            );
            paint_crisp_galley(&painter, tag_pos, tag_g, pal.axis_text);
        }

        // 7. Interactive Dashed Crosshair & High-Contrast Floating OHLCV Readout Pill
        if let Some(h_idx) = self.stock_state.hover_bar_index.filter(|&i| i < n) {
            let bar = &bars[h_idx];
            let cx = bar_x(h_idx);
            let cy = price_to_y(bar.close);
            let ch_stroke = Stroke::new((0.9 * s).clamp(0.85, 1.15), with_alpha(pal.crosshair, 195));
            paint_dashed_vline(
                &painter,
                cx,
                egui::Rangef::new(kline_rect.top(), vol_rect.bottom()),
                2.5 * s,
                2.0 * s,
                ch_stroke,
            );
            paint_dashed_hline(&painter, kline_rect.x_range(), cy, 2.5 * s, 2.0 * s, ch_stroke);

            let prev_close = if h_idx > 0 {
                Some(bars[h_idx - 1].close).filter(|p| p.is_finite() && *p > 0.0)
            } else if visible_start > 0 {
                Some(all_bars[visible_start - 1].close).filter(|p| p.is_finite() && *p > 0.0)
            } else {
                Some(bar.open).filter(|p| p.is_finite() && *p > 0.0)
            };
            let bar_pct = prev_close.map(|pc| (bar.close - pc) / pc * 100.0);

            let dot_col = pal.candle_color(bar.open, bar.close);
            painter.circle_filled(Pos2::new(cx, cy), 5.2 * s, with_alpha(dot_col, 48));
            painter.circle_filled(Pos2::new(cx, cy), 2.8 * s, dot_col);
            painter.circle_stroke(
                Pos2::new(cx, cy),
                2.8 * s,
                Stroke::new((1.1 * s).max(1.0), pal.hud_bg),
            );

            let pct_col = pal.hud_trend_text(bar_pct);
            let l1_date = painter.layout_no_wrap(
                bar.date.clone(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.hud_text_primary,
            );
            let l1_pct = painter.layout_no_wrap(
                format_signed_pct(bar_pct),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pct_col,
            );
            let l1_w = l1_date.size().x + 6.0 * s + l1_pct.size().x;
            let l1_h = l1_date.size().y.max(l1_pct.size().y);
            let l2 = painter.layout_no_wrap(
                format!("开{:.2} 高{:.2}", bar.open, bar.high),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.hud_text_secondary,
            );
            let l3 = painter.layout_no_wrap(
                format!(
                    "低{:.2} 收{:.2} 量{}",
                    bar.low,
                    bar.close,
                    format_volume_compact(bar.volume, bar.volume_unit)
                ),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.hud_text_secondary,
            );
            let pad_x = 6.0 * s;
            let pad_y = 4.5 * s;
            let line_gap = 1.6 * s;
            let content_w = l1_w.max(l2.size().x).max(l3.size().x);
            let content_h = l1_h + l2.size().y + l3.size().y + line_gap * 2.0;
            let hud_size = Vec2::new(content_w + pad_x * 2.0, content_h + pad_y * 2.0);
            let hud_rect = compute_crosshair_hud_rect(plot_rect, kline_rect, cx, hud_size, s);

            soft_card_shadow(&painter, hud_rect, 6.5 * s);
            painter.rect_filled(hud_rect, 6.5 * s, pal.hud_bg);
            painter.rect_stroke(
                hud_rect,
                6.5 * s,
                Stroke::new((1.0_f32 * s).max(1.0_f32), pal.hud_border),
                StrokeKind::Inside,
            );
            let hp = painter.with_clip_rect(hud_rect.shrink(1.0 * s));
            let mut ty = hud_rect.top() + pad_y;
            let tx = hud_rect.left() + pad_x;
            let l2_h = l2.size().y;
            let date_w = l1_date.size().x;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l1_date, pal.hud_text_primary);
            paint_crisp_galley(
                &hp,
                Pos2::new(
                    (hud_rect.right() - pad_x - l1_pct.size().x).max(tx + date_w + 4.0 * s),
                    ty + (l1_h - l1_pct.size().y) * 0.5,
                ),
                l1_pct,
                pct_col,
            );
            ty += l1_h + line_gap;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l2, pal.hud_text_secondary);
            ty += l2_h + line_gap;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l3, pal.hud_text_secondary);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_stock_intraday_chart(
        &mut self,
        ui: &mut egui::Ui,
        plot_rect: Rect,
        id: &SecurityId,
        quote: Option<&QuoteSnapshot>,
        intraday: Option<&IntradaySeries>,
        is_loading: bool,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let points: &[IntradayPoint] = intraday.map_or(&[], |series| series.points.as_slice());

        if points.is_empty() {
            let err_text = intraday.and_then(|series| series.error.as_deref());
            if is_loading || (intraday.is_none() && err_text.is_none()) {
                if ui.is_rect_visible(plot_rect) {
                    let g = ui.painter().layout_no_wrap(
                        "正在加载分时走势…".to_owned(),
                        tfont(Surface::Panel, TypeRole::Callout, s),
                        pal.text_muted,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        plot_rect.center() - g.mesh_bounds.center().to_vec2(),
                        g,
                        pal.text_muted,
                    );
                }
            } else {
                let msg = err_text.unwrap_or("暂无分时数据");
                if ui.is_rect_visible(plot_rect) {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        msg,
                        tfont(Surface::Panel, TypeRole::Callout, s),
                        pal.text_secondary,
                        (plot_rect.width() - 16.0 * s).max(60.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(
                            plot_rect.center().x - g.size().x * 0.5,
                            plot_rect.center().y - 16.0 * s,
                        ),
                        g,
                        pal.text_secondary,
                    );
                }
                let retry_w = measure_pill_w(ui, "重试", TypeRole::Caption, Weight::Medium, 10.0 * s, s);
                let retry_rect = Rect::from_center_size(
                    Pos2::new(plot_rect.center().x, plot_rect.center().y + 10.0 * s),
                    Vec2::new(retry_w, 21.0 * s),
                );
                if stock_primary_pill(
                    ui,
                    retry_rect,
                    ui.make_persistent_id(("stock_intraday_retry", id.canonical())),
                    "重试",
                    TypeRole::Caption,
                    pal,
                    true,
                    s,
                )
                .clicked()
                {
                    out.commands
                        .push(StageCommand::RequestStockIntraday(id.clone()));
                }
            }
            return;
        }

        let n = points.len();
        // Symmetric Y range around pre_close with minimum 0.5% floor
        let pre_close = intraday
            .map(|series| series.pre_close)
            .filter(|p| p.is_finite() && *p > 0.0)
            .or_else(|| quote.and_then(|q| q.pre_close).filter(|p| p.is_finite() && *p > 0.0))
            .unwrap_or(points[0].price);
        let pre_close = if pre_close.is_finite() && pre_close > 0.0 {
            pre_close
        } else {
            1.0
        };
        let mut max_dev = (pre_close.abs() * 0.005).max(0.01);
        for pt in points {
            if pt.price.is_finite() {
                max_dev = max_dev.max((pt.price - pre_close).abs());
            }
            if let Some(avg) = pt.avg_price.filter(|a| a.is_finite() && *a > 0.0) {
                max_dev = max_dev.max((avg - pre_close).abs());
            }
        }
        max_dev *= 1.08;
        let y_min = pre_close - max_dev;
        let y_max = pre_close + max_dev;

        let axis_font = tfont(Surface::Panel, TypeRole::Axis, s);
        let max_tick_w = [y_max, pre_close, y_min]
            .into_iter()
            .map(|v| {
                ui.painter()
                    .layout_no_wrap(format!("{v:.2}"), axis_font.clone(), pal.axis_text)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max);
        let axis_gutter_w = (max_tick_w + 8.0 * s).clamp(36.0 * s, 58.0 * s);

        let pad_l = 1.0 * s;
        let pad_r = (axis_gutter_w + 1.0 * s).min((plot_rect.width() * 0.28).max(36.0 * s));
        let pad_t = 2.0 * s;
        let pad_b = 1.0 * s;

        let inner = Rect::from_min_max(
            Pos2::new(plot_rect.left() + pad_l, plot_rect.top() + pad_t),
            Pos2::new(
                (plot_rect.right() - pad_r).max(plot_rect.left() + 60.0 * s),
                plot_rect.bottom() - pad_b,
            ),
        );
        let time_h = 14.0 * s;
        let gap_v = 6.0 * s;
        let usable_h = (inner.height() - time_h - gap_v - 1.5 * s).max(44.0 * s);
        let price_h = usable_h * 0.72;
        let vol_h = (usable_h - price_h).max(16.0 * s);

        let price_rect = Rect::from_min_size(inner.min, Vec2::new(inner.width(), price_h));
        let vol_rect = Rect::from_min_size(
            Pos2::new(inner.left(), price_rect.bottom() + gap_v),
            Vec2::new(inner.width(), vol_h),
        );
        let time_rect = Rect::from_min_size(
            Pos2::new(inner.left(), vol_rect.bottom() + 1.5 * s),
            Vec2::new(inner.width(), time_h),
        );
        let chart_sense_rect = Rect::from_min_max(
            price_rect.min,
            Pos2::new(price_rect.right(), vol_rect.bottom()),
        );

        let chart_resp = ui.interact(
            chart_sense_rect,
            ui.make_persistent_id(("stock_intraday_canvas", id.canonical())),
            Sense::hover(),
        );

        // Full A-share session has 241 minute slots (09:30..=11:30, 13:00..=15:00)
        let total_slots = n.max(241);
        let chart_x0 = price_rect.left();
        let chart_w = price_rect.width().max(1.0);
        let denom = (total_slots - 1).max(1) as f32;
        let point_x = |i: usize| -> f32 {
            if n == 1 {
                chart_x0 + 2.0 * s
            } else {
                chart_x0 + (i as f32 / denom) * chart_w
            }
        };

        if let Some(hover_pos) = chart_resp
            .hover_pos()
            .filter(|pos| chart_sense_rect.contains(*pos))
        {
            let ratio = ((hover_pos.x - chart_x0) / chart_w).clamp(0.0, 1.0);
            let idx = ((ratio * denom).round() as isize).clamp(0, (n - 1) as isize) as usize;
            self.stock_state.hover_bar_index = Some(idx);
            self.stock_state.hover_from_keyboard = false;
        } else if !self.stock_state.hover_from_keyboard {
            self.stock_state.hover_bar_index = None;
        }

        if !ui.is_rect_visible(plot_rect) {
            return;
        }

        let painter = ui.painter().with_clip_rect(plot_rect);

        // 0. De-boxed clean canvas: hairline divider between price & volume + bottom baseline
        let divider_y = (price_rect.bottom() + vol_rect.top()) * 0.5;
        painter.hline(
            plot_rect.left()..=plot_rect.right(),
            divider_y,
            Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
        );
        painter.hline(
            price_rect.left()..=price_rect.right(),
            vol_rect.bottom(),
            Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
        );

        let price_top = (price_rect.top() + 5.0 * s).min(price_rect.center().y);
        let price_bot = (price_rect.bottom() - 5.0 * s).max(price_top + 14.0 * s);
        let price_span_h = (price_bot - price_top).max(1.0);
        let price_to_y = |p: f64| -> f32 {
            let ratio = ((p - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32;
            price_bot - ratio * price_span_h
        };

        // 1. 3 Horizontal Gridlines + Dashed Prev-Close Baseline + Crisp Right Mono Ticks
        let grid_stroke = Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.grid_line);
        let y_top = price_to_y(y_max);
        let y_mid = price_to_y(pre_close);
        let y_bot = price_to_y(y_min);
        painter.hline(price_rect.x_range(), y_top, grid_stroke);
        painter.hline(price_rect.x_range(), y_bot, grid_stroke);
        let pre_stroke = Stroke::new(
            (0.95 * s).clamp(0.85, 1.2),
            with_alpha(pal.axis_text, if pal.is_dark { 155 } else { 145 }),
        );
        paint_dashed_hline(&painter, price_rect.x_range(), y_mid, 3.0 * s, 2.4 * s, pre_stroke);

        let axis_right = plot_rect.right() - 1.0 * s;
        let axis_left = price_rect.right() + 4.0 * s;
        let axis_max_w = (axis_right - axis_left).max(18.0 * s);
        let ticks = [
            (y_max, y_top, pal.up_text),
            (pre_close, y_mid, pal.axis_text),
            (y_min, y_bot, pal.down_text),
        ];
        for (val, gy, col) in ticks {
            let tick_g = fit_single_line_galley(
                &painter,
                &format!("{val:.2}"),
                axis_font.clone(),
                col,
                axis_max_w,
            );
            let tx = axis_right - tick_g.size().x;
            let ty = (gy - tick_g.size().y * 0.5)
                .clamp(price_rect.top() + 0.5 * s, price_rect.bottom() - tick_g.size().y);
            paint_crisp_galley(&painter, Pos2::new(tx, ty), tick_g, col);
        }

        // 2. Price Polyline + Smooth Vertical Vertex-Shaded Gradient Area Fill + Warm Amber Intraday Avg Curve
        let last_price = points[n - 1].price;
        let last_pct = if pre_close > 0.0 && last_price.is_finite() {
            Some((last_price - pre_close) / pre_close * 100.0)
        } else {
            None
        };
        let line_col = match last_pct {
            Some(p) if p.abs() >= 0.005 => pal.trend_text(Some(p)),
            _ => pal.accent,
        };

        let mut price_pts = Vec::with_capacity(n);
        let mut avg_pts = Vec::with_capacity(n);
        for (i, pt) in points.iter().enumerate() {
            let x = point_x(i);
            if pt.price.is_finite() {
                price_pts.push(Pos2::new(x, price_to_y(pt.price)));
            }
            if let Some(avg) = pt.avg_price.filter(|a| a.is_finite() && *a > 0.0) {
                avg_pts.push(Pos2::new(x, price_to_y(avg)));
            }
        }

        let fill_top = with_alpha(line_col, if pal.is_dark { 64 } else { 52 });
        let fill_bot = with_alpha(line_col, 0);
        paint_area_fill(&painter, &price_pts, price_bot, fill_top, fill_bot);

        if avg_pts.len() >= 2 {
            painter.add(egui::Shape::line(
                avg_pts,
                Stroke::new((1.1 * s).clamp(0.95, 1.45), pal.vwap_line),
            ));
        }
        if price_pts.len() >= 2 {
            let end_pt = *price_pts.last().unwrap();
            painter.add(egui::Shape::line(
                price_pts,
                Stroke::new((1.55 * s).clamp(1.25, 2.0), line_col),
            ));
            painter.circle_filled(end_pt, 4.2 * s, with_alpha(line_col, 42));
            painter.circle_filled(end_pt, 2.1 * s, line_col);
        } else if let Some(&p0) = price_pts.first() {
            painter.circle_filled(p0, 2.2 * s, line_col);
        }

        // 3. Coaxial Translucent Per-Minute Volume Bars (~58% alpha) + "成交量" Label
        let max_vol = points
            .iter()
            .map(|pt| pt.vol_delta_lots)
            .filter(|v| v.is_finite() && *v > 0.0)
            .fold(0.0_f64, f64::max);
        let vol_bar_w = (chart_w / total_slots as f32 * 0.72).clamp(1.1, 3.2 * s);
        if max_vol <= 0.0 {
            let no_vol = painter.layout_no_wrap(
                "无量能数据".to_owned(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                vol_rect.center() - no_vol.mesh_bounds.center().to_vec2(),
                no_vol,
                pal.axis_text,
            );
        } else {
            let vol_usable_h = (vol_rect.height() - 9.0 * s).max(6.0 * s);
            for (i, pt) in points.iter().enumerate() {
                let v = pt.vol_delta_lots;
                if v.is_finite() && v > 0.0 {
                    let prev_price = if i == 0 { pre_close } else { points[i - 1].price };
                    let col = with_alpha(pal.candle_color(prev_price, pt.price), 148);
                    let cx = point_x(i);
                    let vh = ((v / max_vol) as f32 * vol_usable_h).max(1.2);
                    let vr = Rect::from_min_max(
                        Pos2::new(cx - vol_bar_w * 0.5, vol_rect.bottom() - vh),
                        Pos2::new(cx + vol_bar_w * 0.5, vol_rect.bottom()),
                    );
                    painter.rect_filled(vr, 0.4, col);
                }
            }
            let vol_lbl = painter.layout_no_wrap(
                "成交量".to_owned(),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(vol_rect.left() + 1.0 * s, vol_rect.top() + 0.5 * s),
                vol_lbl,
                pal.axis_text,
            );
            let max_v_g = fit_single_line_galley(
                &painter,
                &format_volume_compact(Some(max_vol), VolumeUnit::Lots),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.axis_text,
                axis_max_w,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(axis_right - max_v_g.size().x, vol_rect.top() + 0.5 * s),
                max_v_g,
                pal.axis_text,
            );
        }

        // 4. Shared Bottom Time Axis Labels: 09:30 | 11:30/13:00 | 15:00
        let time_font = tfont(Surface::Panel, TypeRole::Axis, s);
        let t_left = painter.layout_no_wrap("09:30".to_owned(), time_font.clone(), pal.axis_text);
        let t_mid =
            painter.layout_no_wrap("11:30/13:00".to_owned(), time_font.clone(), pal.axis_text);
        let t_right = painter.layout_no_wrap("15:00".to_owned(), time_font, pal.axis_text);
        paint_crisp_galley(
            &painter,
            Pos2::new(time_rect.left(), time_rect.center().y - t_left.size().y * 0.5),
            t_left,
            pal.axis_text,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(
                time_rect.center().x - t_mid.size().x * 0.5,
                time_rect.center().y - t_mid.size().y * 0.5,
            ),
            t_mid,
            pal.axis_text,
        );
        paint_crisp_galley(
            &painter,
            Pos2::new(
                time_rect.right() - t_right.size().x,
                time_rect.center().y - t_right.size().y * 0.5,
            ),
            t_right,
            pal.axis_text,
        );

        if is_loading {
            let tag_g = painter.layout_no_wrap(
                "更新中…".to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.axis_text,
            );
            paint_crisp_galley(
                &painter,
                Pos2::new(price_rect.right() - tag_g.size().x - 2.0 * s, price_rect.top() + 0.5 * s),
                tag_g,
                pal.axis_text,
            );
        }

        // 5. Interactive Dashed Crosshair & High-Contrast Floating Intraday Readout Pill
        if let Some(h_idx) = self.stock_state.hover_bar_index.filter(|&i| i < n) {
            let pt = &points[h_idx];
            let cx = point_x(h_idx);
            let cy = price_to_y(pt.price);
            let ch_stroke = Stroke::new((0.9 * s).clamp(0.85, 1.15), with_alpha(pal.crosshair, 195));
            paint_dashed_vline(
                &painter,
                cx,
                egui::Rangef::new(price_rect.top(), vol_rect.bottom()),
                2.5 * s,
                2.0 * s,
                ch_stroke,
            );
            paint_dashed_hline(&painter, price_rect.x_range(), cy, 2.5 * s, 2.0 * s, ch_stroke);

            let pt_pct = if pre_close > 0.0 && pt.price.is_finite() {
                Some((pt.price - pre_close) / pre_close * 100.0)
            } else {
                None
            };
            let dot_col = pal.trend_text(pt_pct);
            let hud_pct_col = pal.hud_trend_text(pt_pct);
            painter.circle_filled(Pos2::new(cx, cy), 5.2 * s, with_alpha(dot_col, 48));
            painter.circle_filled(Pos2::new(cx, cy), 2.8 * s, dot_col);
            painter.circle_stroke(
                Pos2::new(cx, cy),
                2.8 * s,
                Stroke::new((1.1 * s).max(1.0), pal.hud_bg),
            );

            let time_title = match intraday.map(|sr| sr.date.as_str()).filter(|d| !d.is_empty()) {
                Some(date) => format!("{date} {}", pt.time_hm),
                None => pt.time_hm.clone(),
            };
            let l1 = painter.layout_no_wrap(
                time_title,
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.hud_text_primary,
            );
            let l2 = painter.layout_no_wrap(
                format!("现价 {:.2}  {}", pt.price, format_signed_pct(pt_pct)),
                tfont(Surface::Panel, TypeRole::Caption, s),
                hud_pct_col,
            );
            let l3 = painter.layout_no_wrap(
                format!(
                    "均价 {}  量{}",
                    format_price(pt.avg_price),
                    format_volume_compact(Some(pt.vol_delta_lots), VolumeUnit::Lots),
                ),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.hud_text_secondary,
            );

            let pad_x = 6.0 * s;
            let pad_y = 4.5 * s;
            let line_gap = 1.6 * s;
            let content_w = l1.size().x.max(l2.size().x).max(l3.size().x);
            let content_h = l1.size().y + l2.size().y + l3.size().y + line_gap * 2.0;
            let hud_size = Vec2::new(content_w + pad_x * 2.0, content_h + pad_y * 2.0);
            let hud_rect = compute_crosshair_hud_rect(plot_rect, price_rect, cx, hud_size, s);

            soft_card_shadow(&painter, hud_rect, 6.5 * s);
            painter.rect_filled(hud_rect, 6.5 * s, pal.hud_bg);
            painter.rect_stroke(
                hud_rect,
                6.5 * s,
                Stroke::new((1.0_f32 * s).max(1.0_f32), pal.hud_border),
                StrokeKind::Inside,
            );
            let hp = painter.with_clip_rect(hud_rect.shrink(1.0 * s));
            let mut ty = hud_rect.top() + pad_y;
            let tx = hud_rect.left() + pad_x;
            let l1_h = l1.size().y;
            let l2_h = l2.size().y;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l1, pal.hud_text_primary);
            ty += l1_h + line_gap;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l2, hud_pct_col);
            ty += l2_h + line_gap;
            paint_crisp_galley(&hp, Pos2::new(tx, ty), l3, pal.hud_text_secondary);
        }
    }
}

fn paint_batch_preview_row(
    ui: &egui::Ui,
    row: Rect,
    left_text: &str,
    right_badge: &str,
    right_ink: Color32,
    pal: StockPalette,
    s: f32,
) {
    if !ui.is_rect_visible(row) {
        return;
    }
    let badge_max = (row.width() * 0.46).max(40.0 * s);
    let rg = fit_single_line_galley(
        ui.painter(),
        right_badge,
        tfont(Surface::Panel, TypeRole::Caption, s),
        right_ink,
        badge_max,
    );
    let rx = row.right() - 6.0 * s - rg.size().x;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rx, row.center().y - rg.size().y * 0.5),
        rg,
        right_ink,
    );
    let left_w = (rx - row.left() - 10.0 * s).max(20.0 * s);
    let lg = fit_single_line_galley(
        ui.painter(),
        left_text,
        tfont(Surface::Panel, TypeRole::Footnote, s),
        pal.text_primary,
        left_w,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(row.left() + 6.0 * s, row.center().y - lg.size().y * 0.5),
        lg,
        pal.text_primary,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::stock_watch::{AdjustMode, Market, SecurityKind, TradingSession};
    use crate::config::DesktopSkinPreset;
    use crate::ui::theme::wcag_contrast;
    use std::sync::Arc;

    fn key_press(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn collect_text_shapes(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                out.push((t.galley.text().to_owned(), rect, clip));
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_text_shapes(s, clip, out);
                }
            }
            _ => {}
        }
    }

    fn all_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect, Rect)> {
        let mut out = Vec::new();
        for cs in shapes {
            collect_text_shapes(&cs.shape, cs.clip_rect, &mut out);
        }
        out
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Pos2> {
        all_texts(shapes)
            .into_iter()
            .find(|(text, _, _)| text == needle)
            .map(|(_, rect, _)| rect.center())
    }

    fn find_text_rect(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<Rect> {
        all_texts(shapes)
            .into_iter()
            .find(|(text, _, _)| text == needle)
            .map(|(_, rect, _)| rect)
    }

    fn find_text_elided(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<bool> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<bool> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => Some(t.galley.elided),
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    fn sample_quote(id: SecurityId, name: &str, kind: SecurityKind, price: f64, pct: f64) -> QuoteSnapshot {
        QuoteSnapshot {
            id,
            name: name.to_owned(),
            kind,
            price: Some(price),
            pre_close: Some(price / (1.0 + pct / 100.0)),
            open: Some(price),
            high: Some(price * 1.01),
            low: Some(price * 0.99),
            pct_change: Some(pct),
            volume_lots: Some(123_456.0),
            amount_yuan: Some(98_765_432.0),
            market_time: Some("2026-11-26 15:00:00".to_owned()),
            fetched_at_unix: 1_795_676_400,
            source: "tencent".to_owned(),
            delayed: false,
            session: TradingSession::Closed,
            freshness: DataFreshness::Live,
            status: QuoteStatus::Normal,
            error: None,
        }
    }

    fn sample_bar(day_idx: usize, open: f64, high: f64, low: f64, close: f64, vol: Option<f64>) -> DailyBar {
        let month = 9 + (day_idx / 28);
        let day = 1 + (day_idx % 28);
        DailyBar {
            date: format!("2026-{month:02}-{day:02}"),
            open,
            high,
            low,
            close,
            volume: vol,
            volume_unit: VolumeUnit::Lots,
            is_intraday_partial: false,
        }
    }

    struct StockHarness {
        ctx: egui::Context,
        state: PawPanelState,
        settings: Settings,
        daily: DailyState,
        weather: WeatherPairSnapshot,
        clip_svc: SafeClipboardService,
        bag: PawBagSummary,
        now: DateTime<Local>,
    }

    impl StockHarness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let mut settings = Settings::default();
            settings.stock_watch.enabled = true;
            Self {
                ctx,
                state: PawPanelState::default(),
                settings,
                daily: DailyState::default(),
                weather: WeatherPairSnapshot::default(),
                clip_svc: SafeClipboardService::start(false, || {}),
                bag: PawBagSummary {
                    icon: PawBagIcon::Paw,
                    has_more_dot: false,
                    hover_tooltip: String::new(),
                    items: Vec::new(),
                },
                now: Local::now(),
            }
        }

        fn frame(
            &mut self,
            size: Vec2,
            ppp: f32,
            preset: DesktopSkinPreset,
            events: Vec<egui::Event>,
        ) -> (Vec<egui::epaint::ClippedShape>, PawFrameOutput, bool) {
            let mut out = PawFrameOutput::default();
            let mut editing = false;
            let skin = DesktopSkinPalette::resolve(preset, 600, false);
            set_desktop_skin(&self.ctx, skin);
            set_active_drawer_scale(&self.ctx, 1.0);

            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                focused: true,
                events,
                viewports: std::iter::once((
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(ppp),
                        ..Default::default()
                    },
                ))
                .collect(),
                ..Default::default()
            };
            let full = self.ctx.run(raw, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(6)))
                    .show(ctx, |ui| {
                        let mut body = PawPanelBodyData {
                            now: self.now,
                            settings: &self.settings,
                            daily: &mut self.daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &self.weather,
                            clip_svc: &self.clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            bag: &self.bag,
                            unreads_count: 0,
                        };
                        editing = self.state.render_tab_stock(ui, &mut body, &mut out);
                    });
            });
            (full.shapes, out, editing)
        }

        fn click(&mut self, size: Vec2, ppp: f32, preset: DesktopSkinPreset, pos: Pos2) -> PawFrameOutput {
            let mut cmds = Vec::new();
            for pressed in [true, false] {
                let (_, out, _) = self.frame(
                    size,
                    ppp,
                    preset,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                cmds.extend(out.commands);
            }
            PawFrameOutput {
                commands: cmds,
                ..Default::default()
            }
        }
    }

    fn sample_intraday(id: SecurityId, pre_close: f64, count: usize) -> IntradaySeries {
        let points = (0..count)
            .map(|i| {
                let mins = 9 * 60 + 30 + i;
                let h = mins / 60;
                let m = mins % 60;
                let delta = ((i as f64) * 0.15).sin() * (pre_close * 0.012);
                let price = pre_close + delta;
                IntradayPoint {
                    time_hm: format!("{h:02}:{m:02}"),
                    price,
                    avg_price: Some(pre_close + delta * 0.5),
                    vol_delta_lots: 1_200.0 + (i as f64) * 25.0,
                }
            })
            .collect();
        IntradaySeries {
            id,
            date: "2026-11-26".to_owned(),
            pre_close,
            points,
            source: "tencent".to_owned(),
            fetched_at_unix: 1_795_676_400,
            request_gen: 1,
            error: None,
        }
    }

    #[test]
    fn stock_home_renders_three_indices_and_empty_cta_across_four_themes_and_dpi() {
        assert_eq!(format_price_with_commas(Some(3476.88)), "3,476.88");
        assert_eq!(format_price_with_commas(Some(10084.04)), "10,084.04");
        assert_eq!(format_price_with_commas(Some(98.5)), "98.50");
        assert_eq!(format_price_with_commas(None), "—");
        assert_eq!(format_spaced_code(&SecurityId::new(Market::Sz, "300308")), "SZ 300308");
        assert_eq!(format_spaced_code(&SecurityId::new(Market::Sh, "601138")), "SH 601138");
        assert_eq!(format_signed_money(Some(9615.0)), "+9,615.00");
        assert_eq!(format_signed_money(Some(-1234.5)), "-1,234.50");
        assert_eq!(format_market_value(Some(51615.0)), "¥51,615");
        assert_eq!(format_shares_label(100.0), "100股");

        let mut h = StockHarness::new();
        // Disabled state uses renamed "今日行情" copy
        h.settings.stock_watch.enabled = false;
        let (dis_shapes, _, _) = h.frame(
            Vec2::new(420.0, 236.0),
            1.0,
            DesktopSkinPreset::SakuraMist,
            vec![],
        );
        let dis_texts = all_texts(&dis_shapes);
        assert!(dis_texts.iter().any(|(t, _, _)| t == "今日行情未启用"));
        assert!(dis_texts.iter().any(|(t, _, _)| t == "开启今日行情"));

        h.settings.stock_watch.enabled = true;
        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Closed,
            ..Default::default()
        };
        let sh = SecurityId::new(Market::Sh, "000001");
        let sz = SecurityId::new(Market::Sz, "399001");
        let cy = SecurityId::new(Market::Sz, "399006");
        snap.quotes.insert(sh.clone(), sample_quote(sh, "上证指数", SecurityKind::Index, 3476.88, 0.42));
        snap.quotes.insert(sz.clone(), sample_quote(sz, "深证成指", SecurityKind::Index, 10988.12, -0.35));
        snap.quotes.insert(cy.clone(), sample_quote(cy, "创业板指", SecurityKind::Index, 2245.60, 0.0));
        h.state.stock_snapshot = Some(Arc::new(snap));

        let themes = [
            DesktopSkinPreset::SakuraMist,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::WarmPorcelain,
        ];
        let configs = [
            (Vec2::new(420.0, 236.0), 1.0_f32),
            (Vec2::new(380.0, 236.0), 1.5_f32),
            (Vec2::new(296.0, 240.0), 1.5_f32),
        ];

        for preset in themes {
            let skin = DesktopSkinPalette::resolve(preset, 600, false);
            for scheme in [StockColorScheme::RedUpGreenDown, StockColorScheme::GreenUpRedDown] {
                let pal = StockPalette::resolve(&skin, scheme);
                assert!(wcag_contrast(pal.up_text, pal.card_bg) >= 4.49, "{preset:?} up_text contrast");
                assert!(wcag_contrast(pal.down_text, pal.card_bg) >= 4.49, "{preset:?} down_text contrast");
                assert!(wcag_contrast(pal.up_pill_fg, pal.up_pill_bg) >= 4.49, "{preset:?} up_pill contrast");
                assert!(wcag_contrast(pal.down_pill_fg, pal.down_pill_bg) >= 4.49, "{preset:?} down_pill contrast");
                assert!(
                    wcag_contrast(pal.primary_btn_fg, pal.primary_btn_bg) >= 4.49,
                    "{preset:?} primary btn contrast"
                );
                assert!(
                    wcag_contrast(pal.mist_active_fg, pal.mist_active_bg) >= 4.49,
                    "{preset:?} mist active contrast"
                );
            }

            for (size, ppp) in configs {
                let (shapes, _, editing) = h.frame(size, ppp, preset, vec![]);
                assert!(!editing);
                let texts = all_texts(&shapes);

                // Verify all 3 indices render inside their clip rects (zero clipping) with comma formatting
                for idx_name in ["上证指数", "深证成指", "创业板指"] {
                    let found = texts
                        .iter()
                        .find(|(t, _, _)| t == idx_name)
                        .unwrap_or_else(|| panic!("missing index {idx_name} on {preset:?} {size:?}"));
                    assert!(
                        found.1.left() >= found.2.left() - 1.0
                            && found.1.right() <= found.2.right() + 1.0,
                        "index {idx_name} clipped horizontally: {:?} vs {:?}",
                        found.1,
                        found.2
                    );
                }
                assert!(texts.iter().any(|(t, _, _)| t == "3,476.88"));
                assert!(texts.iter().any(|(t, _, _)| t == "10,988.12"));
                assert!(texts.iter().any(|(t, _, _)| t == "2,245.60"));

                // Verify 3 sub-tabs render cleanly without duplicate market status pill
                for sub_tab in ["我的自选", "我的持仓", "当日收益"] {
                    assert!(
                        texts.iter().any(|(t, _, _)| t == sub_tab),
                        "missing sub-tab {sub_tab} on {preset:?} {size:?}"
                    );
                }
                assert!(
                    !texts.iter().any(|(t, _, _)| t.starts_with("• ")),
                    "sub-tab bar must not duplicate header market status pill"
                );
                assert!(texts.iter().any(|(t, _, _)| t == "+ 添加"));
                assert_eq!(
                    texts.iter().filter(|(t, _, _)| t == "添加自选").count(),
                    1,
                    "empty state should have one 添加自选 CTA"
                );
            }
        }

        // Clicking an index opens Detail and emits BOTH RequestStockKline and RequestStockIntraday
        let (shapes, _, _) = h.frame(Vec2::new(420.0, 236.0), 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let idx_pos = find_text_center(&shapes, "上证指数").expect("index should exist");
        let idx_out = h.click(Vec2::new(420.0, 236.0), 1.0, DesktopSkinPreset::SakuraMist, idx_pos);
        assert_eq!(
            h.state.stock_state.subview,
            StockSubview::Detail(SecurityId::new(Market::Sh, "000001"))
        );
        assert!(idx_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::RequestStockKline(id) if id == &SecurityId::new(Market::Sh, "000001"))));
        assert!(idx_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::RequestStockIntraday(id) if id == &SecurityId::new(Market::Sh, "000001"))));

        // Return home and verify clicking empty CTA switches to Add subview
        h.state.stock_state.return_home();
        let (shapes, _, _) = h.frame(Vec2::new(420.0, 236.0), 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let cta_pos = find_text_center(&shapes, "添加自选").expect("CTA should exist");
        h.click(Vec2::new(420.0, 236.0), 1.0, DesktopSkinPreset::SakuraMist, cta_pos);
        assert_eq!(h.state.stock_state.subview, StockSubview::Add);
    }

    #[test]
    fn stock_home_four_watchlist_rows_sparklines_and_hover_delete() {
        let mut h = StockHarness::new();
        let stocks = [
            (SecurityId::new(Market::Sh, "600519"), "贵州茅台", 1588.00, 1.42),
            (SecurityId::new(Market::Sz, "000001"), "平安银行", 12.68, -0.86),
            (SecurityId::new(Market::Sz, "300750"), "宁德时代", 248.50, 2.35),
            (SecurityId::new(Market::Sh, "601318"), "中国平安", 54.20, 0.18),
        ];
        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Morning,
            ..Default::default()
        };
        for (id, name, price, pct) in &stocks {
            h.settings.stock_watch.watchlist.push(id.clone());
            snap.quotes.insert(
                id.clone(),
                sample_quote(id.clone(), name, SecurityKind::Stock, *price, *pct),
            );
            snap.intraday.insert(id.clone(), sample_intraday(id.clone(), *price * 0.99, 30));
        }
        h.state.stock_snapshot = Some(Arc::new(snap));

        let size = Vec2::new(420.0, 236.0);
        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let texts = all_texts(&shapes);
        assert!(texts.iter().any(|(t, _, _)| t == "我的自选"));
        assert!(texts.iter().any(|(t, _, _)| t == "我的持仓"));
        assert!(texts.iter().any(|(t, _, _)| t == "当日收益"));
        assert!(texts.iter().any(|(t, _, _)| t == "+ 添加"));
        assert!(!texts.iter().any(|(t, _, _)| t == "• 交易中"));
        for col_hdr in ["名称 / 代码", "分时", "现价", "涨跌幅"] {
            assert!(
                texts.iter().any(|(t, _, _)| t == col_hdr),
                "missing watchlist column header {col_hdr}"
            );
        }

        // Clicking icon-only refresh button [↻] (immediately left of "+ 添加") emits RefreshStockWatch
        let add_text_rect = find_text_rect(&shapes, "+ 添加").expect("+ 添加 text");
        let refresh_click = Pos2::new(add_text_rect.left() - 23.0, add_text_rect.center().y);
        let ref_out = h.click(size, 1.0, DesktopSkinPreset::SakuraMist, refresh_click);
        assert!(
            ref_out
                .commands
                .iter()
                .any(|c| matches!(c, StageCommand::RefreshStockWatch)),
            "clicking [↻] refresh button should emit RefreshStockWatch, got: {:?}",
            ref_out.commands
        );

        // All 4 watchlist rows must be fully visible inside their clip rect without clipping the 4th stock
        for (_, name, _, _) in &stocks {
            let found = texts
                .iter()
                .find(|(t, _, _)| t == name)
                .unwrap_or_else(|| panic!("missing watchlist row {name}"));
            assert!(
                found.1.bottom() <= found.2.bottom() + 1.0,
                "watchlist row {name} clipped vertically: {:?} vs {:?}",
                found.1,
                found.2
            );
        }

        // Hover over first row's far-right delete slot and click -> emits RemoveStockWatchlist
        let row0_y = find_text_center(&shapes, "贵州茅台").expect("first row").y + 4.0;
        let del_pos = Pos2::new(size.x - 16.0, row0_y);
        let del_out = h.click(size, 1.0, DesktopSkinPreset::SakuraMist, del_pos);
        assert!(
            del_out.commands.iter().any(|c| matches!(
                c,
                StageCommand::RemoveStockWatchlist(id) if id == &SecurityId::new(Market::Sh, "600519")
            )),
            "clicking hover delete slot should emit RemoveStockWatchlist, got: {:?}",
            del_out.commands
        );
    }

    #[test]
    fn stock_holdings_tab_add_edit_and_delete_emit_commands() {
        let mut h = StockHarness::new();
        let id = SecurityId::new(Market::Sz, "300308");
        h.settings.stock_watch.watchlist.push(id.clone());

        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Afternoon,
            ..Default::default()
        };
        snap.quotes.insert(
            id.clone(),
            sample_quote(id.clone(), "中际旭创", SecurityKind::Stock, 516.15, 19.98),
        );
        h.state.stock_snapshot = Some(Arc::new(snap));

        let size = Vec2::new(420.0, 236.0);
        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let holdings_tab_pos = find_text_center(&shapes, "我的持仓").expect("我的持仓 sub-tab");
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, holdings_tab_pos);
        assert_eq!(h.state.stock_state.home_tab, StockHomeTab::Holdings);

        // Empty holdings state renders friendly hint and CTA
        let (empty_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let empty_texts = all_texts(&empty_shapes);
        assert!(empty_texts.iter().any(|(t, _, _)| t == "添加持仓"));

        // Click "添加持仓" opens dedicated full-body Add Holding page and sets editing_text = true
        let add_cta = find_text_center(&empty_shapes, "添加持仓").expect("添加持仓 CTA");
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, add_cta);
        assert!(h.state.stock_state.holding_editor.is_some());

        let (comp_shapes, comp_out, editing) =
            h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        assert!(editing && comp_out.editing_text, "holding composer input focus must set editing_text");
        let comp_texts = all_texts(&comp_shapes);
        for expected in [
            "添加持仓",
            "股票",
            "搜索股票名称或代码",
            "我的自选",
            "中际旭创",
            "持仓数量",
            "股",
            "成本价",
            "元/股",
            "成本合计",
            "—",
            "保存持仓",
        ] {
            assert!(
                comp_texts.iter().any(|(t, _, _)| t == expected),
                "unselected Add Holding view missing `{expected}`"
            );
        }

        // Click quick-pick watchlist chip "中际旭创" -> selects sz300308 and prefills cost_draft
        let chip_pos = find_text_center(&comp_shapes, "中际旭创").expect("watchlist quick-pick chip");
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, chip_pos);
        let ed = h.state.stock_state.holding_editor.as_mut().expect("editor open");
        assert_eq!(ed.selected_id, Some(id.clone()));
        assert_eq!(ed.cost_draft, "516.15");

        // Verify selected stock card renders 中际旭创 + SZ 300308 + 更换 and live ¥40,000.00 total
        ed.shares_draft = "100".to_owned();
        ed.cost_draft = "400.00".to_owned();
        let (sel_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::ClassicBlack, vec![]);
        let sel_texts = all_texts(&sel_shapes);
        for expected in ["中际旭创", "SZ 300308", "更换", "¥40,000.00", "保存持仓"] {
            assert!(
                sel_texts.iter().any(|(t, _, _)| t == expected),
                "selected Add Holding view missing `{expected}`"
            );
        }

        // Clicking "更换" returns cleanly to search state
        let chg_pos = find_text_center(&sel_shapes, "更换").expect("更换 button");
        h.click(size, 1.0, DesktopSkinPreset::ClassicBlack, chg_pos);
        assert!(
            h.state
                .stock_state
                .holding_editor
                .as_ref()
                .is_some_and(|e| e.selected_id.is_none()),
            "clicking 更换 must clear selected_id and return to search state"
        );
        let (reopen_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::ClassicBlack, vec![]);
        let reopen_texts = all_texts(&reopen_shapes);
        assert!(reopen_texts.iter().any(|(t, _, _)| t == "搜索股票名称或代码"));
        assert!(reopen_texts.iter().any(|(t, _, _)| t == "我的自选"));

        // Re-select "中际旭创" for validation & submit test
        let chip_pos2 = find_text_center(&reopen_shapes, "中际旭创").expect("re-select chip");
        h.click(size, 1.0, DesktopSkinPreset::ClassicBlack, chip_pos2);
        let ed = h.state.stock_state.holding_editor.as_mut().expect("editor open");
        assert_eq!(ed.selected_id, Some(id.clone()));

        // Invalid shares (0) shows inline error and emits no command
        ed.shares_draft = "0".to_owned();
        let (err_pre_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let save_pos = find_text_center(&err_pre_shapes, "保存持仓").expect("保存持仓 button");
        let bad_out = h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, save_pos);
        assert!(!bad_out.commands.iter().any(|c| matches!(c, StageCommand::UpsertStockHolding(_))));
        assert!(h.state.stock_state.holding_editor.as_ref().and_then(|e| e.error.as_ref()).is_some());

        // Valid shares (100) + cost (420.00) emits UpsertStockHolding and closes editor
        if let Some(ed) = h.state.stock_state.holding_editor.as_mut() {
            ed.shares_draft = "100".to_owned();
            ed.cost_draft = "420.00".to_owned();
        }
        let (ok_pre_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        assert!(
            all_texts(&ok_pre_shapes).iter().any(|(t, _, _)| t == "¥42,000.00"),
            "valid 100 x 420.00 should display live ¥42,000.00"
        );
        let save_pos = find_text_center(&ok_pre_shapes, "保存持仓").expect("保存持仓 button");
        let ok_out = h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, save_pos);
        assert!(
            ok_out.commands.iter().any(|c| matches!(
                c,
                StageCommand::UpsertStockHolding(holding)
                    if holding.id == id
                        && (holding.shares - 100.0).abs() < 1e-6
                        && (holding.cost_price - 420.0).abs() < 1e-6
            )),
            "saving valid holding should emit UpsertStockHolding, got: {:?}",
            ok_out.commands
        );
        assert!(h.state.stock_state.holding_editor.is_none());

        // Persist holding into config and verify rendered holdings list
        h.settings.stock_watch.holdings.push(StockHolding {
            id: id.clone(),
            shares: 100.0,
            cost_price: 420.0,
        });
        let (list_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let list_texts = all_texts(&list_shapes);
        for hdr in ["名称 / 持仓", "现价 / 市值", "持仓盈亏"] {
            assert!(list_texts.iter().any(|(t, _, _)| t == hdr), "missing holdings header {hdr}");
        }
        assert!(list_texts.iter().any(|(t, _, _)| t == "中际旭创"));
        assert!(list_texts.iter().any(|(t, _, _)| t == "100股 · 成本420.00"));
        assert!(list_texts.iter().any(|(t, _, _)| t == "516.15"));
        assert!(list_texts.iter().any(|(t, _, _)| t == "¥51,615"));
        assert!(list_texts.iter().any(|(t, _, _)| t == "+9,615.00"));
        assert!(list_texts.iter().any(|(t, _, _)| t == "+22.89%"));

        // Click Edit slot -> reopens editor in edit mode with prefilled values & "编辑持仓"
        let row_y = find_text_center(&list_shapes, "中际旭创").expect("holding row").y + 4.0;
        let edit_pos = Pos2::new(size.x - 34.0, row_y);
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, edit_pos);
        let edit_ed = h.state.stock_state.holding_editor.as_ref().expect("edit editor open");
        assert!(edit_ed.editing_existing);
        assert_eq!(edit_ed.shares_draft, "100");
        assert_eq!(edit_ed.cost_draft, "420.00");

        let (edit_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let edit_texts = all_texts(&edit_shapes);
        assert!(edit_texts.iter().any(|(t, _, _)| t == "编辑持仓"));
        assert!(!edit_texts.iter().any(|(t, _, _)| t == "更换"));

        // Clicking `<` back area closes editor cleanly
        let back_title_r = find_text_rect(&edit_shapes, "编辑持仓").expect("编辑持仓 title");
        let back_click_pos = Pos2::new((back_title_r.left() - 14.0).max(8.0), back_title_r.center().y);
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, back_click_pos);
        assert!(
            h.state.stock_state.holding_editor.is_none(),
            "clicking `<` back button must close holding editor"
        );

        // Click Delete slot -> emits RemoveStockHolding
        let _ = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let del_pos = Pos2::new(size.x - 15.0, row_y);
        let del_out = h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, del_pos);
        assert!(
            del_out.commands.iter().any(|c| matches!(
                c,
                StageCommand::RemoveStockHolding(cid) if cid == &id
            )),
            "clicking delete slot should emit RemoveStockHolding, got: {:?}",
            del_out.commands
        );
    }

    #[test]
    fn stock_add_holding_view_visual_invariants_across_dark_and_light_skins() {
        let mut h = StockHarness::new();
        let stocks = [
            (SecurityId::new(Market::Sz, "300308"), "中际旭创", 516.15, 19.98),
            (SecurityId::new(Market::Sz, "000636"), "风华高科", 17.85, 2.15),
            (SecurityId::new(Market::Sh, "601138"), "工业富联", 24.60, 1.40),
            (SecurityId::new(Market::Sh, "603986"), "兆易创新", 98.20, -0.80),
        ];
        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Closed,
            ..Default::default()
        };
        for (id, name, price, pct) in &stocks {
            h.settings.stock_watch.watchlist.push(id.clone());
            snap.quotes.insert(
                id.clone(),
                sample_quote(id.clone(), name, SecurityKind::Stock, *price, *pct),
            );
        }
        h.state.stock_snapshot = Some(Arc::new(snap));

        fn collect_rect_shapes(shape: &egui::Shape, out: &mut Vec<(Rect, Color32, Stroke)>) {
            match shape {
                egui::Shape::Rect(r) => out.push((r.rect, r.fill, r.stroke)),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_rect_shapes(s, out);
                    }
                }
                _ => {}
            }
        }

        let skins = [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::SakuraMist,
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::LiquidGlass,
        ];
        let sizes = [Vec2::new(420.0, 236.0), Vec2::new(330.0, 240.0)];

        for preset in skins {
            let skin = DesktopSkinPalette::resolve(preset, 600, false);
            let pal = StockPalette::resolve(&skin, StockColorScheme::RedUpGreenDown);
            for ready in [false, true] {
                for hovered in [false, true] {
                    let (bg, fg) = holding_save_button_colors(pal, ready, hovered);
                    assert_eq!(bg.a(), 255, "save button fill must be opaque on {preset:?}");
                    assert!(
                        wcag_contrast(fg, bg) >= 4.49,
                        "save button WCAG contrast failed on {preset:?} ready={ready} hovered={hovered}: {:.2}",
                        wcag_contrast(fg, bg)
                    );
                }
            }

            for size in sizes {
                // State A: Unselected
                h.state.stock_state.open_new_holding_editor();
                let (shapes_a, _, _) = h.frame(size, 1.0, preset, vec![]);
                for cs in &shapes_a {
                    assert_shape_geometry_finite(&cs.shape);
                }
                let mut rects_a = Vec::new();
                for cs in &shapes_a {
                    collect_rect_shapes(&cs.shape, &mut rects_a);
                }
                for (rect, _, stroke) in &rects_a {
                    if stroke.width > 0.0 && (22.0..=360.0).contains(&rect.width()) {
                        assert_eq!(
                            stroke.color.a(),
                            255,
                            "State A rect_stroke must be opaque on {preset:?} {size:?}: rect={rect:?} stroke={stroke:?}"
                        );
                        assert!(
                            stroke.width >= 1.0,
                            "State A rect_stroke width must be >= 1.0 on {preset:?} {size:?}: rect={rect:?} stroke={stroke:?}"
                        );
                    }
                }
                for (text, rect, clip) in all_texts(&shapes_a) {
                    assert!(
                        rect.left() >= clip.left() - 1.5
                            && rect.right() <= clip.right() + 1.5
                            && rect.top() >= clip.top() - 1.5
                            && rect.bottom() <= clip.bottom() + 1.5,
                        "State A text `{text}` clipped on {preset:?} {size:?}: {rect:?} vs {clip:?}"
                    );
                }

                // State B: Selected with 100 x 400.00 -> ¥40,000.00 + active solid mist-blue 保存持仓 (Stroke::NONE)
                if let Some(ed) = h.state.stock_state.holding_editor.as_mut() {
                    ed.selected_id = Some(stocks[0].0.clone());
                    ed.shares_draft = "100".to_owned();
                    ed.cost_draft = "400.00".to_owned();
                }
                let (shapes_b, _, _) = h.frame(size, 1.0, preset, vec![]);
                for cs in &shapes_b {
                    assert_shape_geometry_finite(&cs.shape);
                }
                let texts_b = all_texts(&shapes_b);
                assert!(texts_b.iter().any(|(t, _, _)| t == "中际旭创"));
                assert!(texts_b.iter().any(|(t, _, _)| t == "SZ 300308"));
                assert!(texts_b.iter().any(|(t, _, _)| t == "更换"));
                assert!(texts_b.iter().any(|(t, _, _)| t == "¥40,000.00"));
                for (text, rect, clip) in &texts_b {
                    assert!(
                        rect.left() >= clip.left() - 1.5
                            && rect.right() <= clip.right() + 1.5
                            && rect.top() >= clip.top() - 1.5
                            && rect.bottom() <= clip.bottom() + 1.5,
                        "State B text `{text}` clipped on {preset:?} {size:?}: {rect:?} vs {clip:?}"
                    );
                }

                let mut rects_b = Vec::new();
                for cs in &shapes_b {
                    collect_rect_shapes(&cs.shape, &mut rects_b);
                }
                for (rect, _, stroke) in &rects_b {
                    if stroke.width > 0.0 && (22.0..=360.0).contains(&rect.width()) {
                        assert_eq!(
                            stroke.color.a(),
                            255,
                            "State B rect_stroke must be opaque on {preset:?} {size:?}: rect={rect:?} stroke={stroke:?}"
                        );
                        assert!(
                            stroke.width >= 1.0,
                            "State B rect_stroke width must be >= 1.0 on {preset:?} {size:?}: rect={rect:?} stroke={stroke:?}"
                        );
                    }
                }
                // Verify active 保存持仓 button uses solid pal.accent with Stroke::NONE
                let save_center = find_text_center(&shapes_b, "保存持仓").expect("保存持仓 text");
                let (_, _, save_stroke) = rects_b
                    .iter()
                    .find(|(rect, fill, _)| {
                        rect.contains(save_center) && *fill == opaque_rgb(pal.accent)
                    })
                    .unwrap_or_else(|| {
                        panic!("active 保存持仓 button must have solid pal.accent fill on {preset:?} {size:?}")
                    });
                assert_eq!(
                    *save_stroke,
                    Stroke::NONE,
                    "solid active 保存持仓 button must have Stroke::NONE on {preset:?}"
                );
            }
        }
    }

    #[test]
    fn stock_daily_pnl_tab_computes_live_pnl_and_sorts_by_contribution() {
        let mut h = StockHarness::new();
        let size = Vec2::new(420.0, 236.0);

        // 1. Empty holdings state on 当日收益 switches to Holdings + composer when clicking "去添加持仓"
        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let pnl_tab = find_text_center(&shapes, "当日收益").expect("当日收益 sub-tab");
        h.click(size, 1.0, DesktopSkinPreset::SakuraMist, pnl_tab);
        assert_eq!(h.state.stock_state.home_tab, StockHomeTab::DailyPnl);

        let (empty_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let go_add = find_text_center(&empty_shapes, "去添加持仓").expect("去添加持仓 CTA");
        h.click(size, 1.0, DesktopSkinPreset::SakuraMist, go_add);
        assert_eq!(h.state.stock_state.home_tab, StockHomeTab::Holdings);
        assert!(h.state.stock_state.holding_editor.is_some());

        // 2. Populate 2 holdings with known exact quotes (verify live P&L math + descending |day_pnl| sort)
        h.state.stock_state.holding_editor = None;
        h.state.stock_state.home_tab = StockHomeTab::DailyPnl;
        let id_big = SecurityId::new(Market::Sz, "300308");
        let id_small = SecurityId::new(Market::Sh, "600519");
        // Push smaller contributor first to prove sorting puts larger |day_pnl| first
        h.settings.stock_watch.holdings.push(StockHolding {
            id: id_small.clone(),
            shares: 10.0,
            cost_price: 1600.0,
        });
        h.settings.stock_watch.holdings.push(StockHolding {
            id: id_big.clone(),
            shares: 100.0,
            cost_price: 420.0,
        });

        let mut q_big = sample_quote(id_big.clone(), "中际旭创", SecurityKind::Stock, 516.15, 19.98);
        q_big.pre_close = Some(430.20); // per-share +85.95 -> +8,595.00
        let mut q_small = sample_quote(id_small.clone(), "贵州茅台", SecurityKind::Stock, 1580.00, -1.25);
        q_small.pre_close = Some(1600.00); // per-share -20.00 -> -200.00

        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Afternoon,
            ..Default::default()
        };
        snap.quotes.insert(id_big.clone(), q_big);
        snap.quotes.insert(id_small.clone(), q_small);

        let summary = compute_daily_pnl_summary(&h.settings.stock_watch.holdings, Some(&snap));
        assert_eq!(summary.rows.len(), 2);
        assert_eq!(summary.rows[0].id, id_big, "larger |day_pnl| contributor must sort first");
        assert_eq!(summary.rows[1].id, id_small);
        assert!((summary.total_day_pnl.unwrap() - 8395.0).abs() < 1e-4);
        assert!((summary.total_market_val.unwrap() - 67415.0).abs() < 1e-4);
        assert!((summary.total_cum_pnl.unwrap() - 9415.0).abs() < 1e-4);
        let expected_day_pct = 8395.0 / (67415.0 - 8395.0) * 100.0;
        assert!((summary.total_day_pct.unwrap() - expected_day_pct).abs() < 1e-4);

        h.state.stock_snapshot = Some(Arc::new(snap));
        let (pnl_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let pnl_texts = all_texts(&pnl_shapes);
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "当日预估收益"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "+8,395.00"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "+14.22%"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "总市值"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "¥67,415"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "累计盈亏"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "+9,415.00"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "+8,595.00"));
        assert!(pnl_texts.iter().any(|(t, _, _)| t == "-200.00"));

        let big_y = find_text_center(&pnl_shapes, "中际旭创").expect("中际旭创 row").y;
        let small_y = find_text_center(&pnl_shapes, "贵州茅台").expect("贵州茅台 row").y;
        assert!(big_y < small_y, "中际旭创 (+8595) must render above 贵州茅台 (-200)");

        // Clicking a breakdown row opens 个股详情
        let row_pos = find_text_center(&pnl_shapes, "中际旭创").expect("row click target");
        let row_out = h.click(size, 1.0, DesktopSkinPreset::SakuraMist, row_pos);
        assert_eq!(h.state.stock_state.subview, StockSubview::Detail(id_big.clone()));
        assert!(row_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::RequestStockKline(cid) if cid == &id_big)));
    }

    #[test]
    fn stock_add_ime_guard_and_ambiguous_000001_disambiguation() {
        let mut h = StockHarness::new();
        let sz000001 = SecurityId::new(Market::Sz, "000001");
        h.settings.stock_watch.watchlist.push(sz000001.clone());
        h.state.stock_state.open_add();

        let size = Vec2::new(420.0, 210.0);
        let (_, _, editing) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        assert!(editing, "Add subview should report editing_text = true for Office Mode");

        // 1. IME preedit + Enter must NOT submit or leave Add view
        let (_, out_preedit, editing_pre) = h.frame(
            size,
            1.0,
            DesktopSkinPreset::WarmPorcelain,
            vec![
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("000001".into())),
                key_press(Key::Enter),
            ],
        );
        assert!(editing_pre);
        assert_eq!(h.state.stock_state.subview, StockSubview::Add);
        assert!(
            !out_preedit
                .commands
                .iter()
                .any(|c| matches!(c, StageCommand::AddStockWatchlist(_))),
            "IME preedit Enter must not submit watchlist addition"
        );

        // 2. IME candidate commit + Enter must NOT submit yet; both 平安银行 and 上证指数 render for 000001
        let (shapes_commit, out_commit, _) = h.frame(
            size,
            1.0,
            DesktopSkinPreset::WarmPorcelain,
            vec![
                key_press(Key::Enter),
                egui::Event::Ime(egui::ImeEvent::Commit("000001".into())),
                egui::Event::Ime(egui::ImeEvent::Disabled),
            ],
        );
        assert_eq!(h.state.stock_state.add_input_draft, "000001");
        assert!(
            !out_commit
                .commands
                .iter()
                .any(|c| matches!(c, StageCommand::AddStockWatchlist(_))),
            "IME commit frame Enter must not submit yet"
        );
        let texts = all_texts(&shapes_commit);
        assert!(texts.iter().any(|(t, _, _)| t == "平安银行"), "000001 must list 平安银行");
        assert!(texts.iter().any(|(t, _, _)| t == "上证指数"), "000001 must list 上证指数");
        assert!(texts.iter().any(|(t, _, _)| t == "已添加"), "already added sz000001 must show 已添加");

        // 3. Plain Enter adds first non-added candidate (sh000001 since sz000001 is already added)
        let (_, out_enter, _) = h.frame(
            size,
            1.0,
            DesktopSkinPreset::WarmPorcelain,
            vec![key_press(Key::Enter)],
        );
        assert!(
            out_enter.commands.iter().any(|c| matches!(
                c,
                StageCommand::AddStockWatchlist(ids) if ids == &[SecurityId::new(Market::Sh, "000001")]
            )),
            "Plain Enter should add first non-added candidate sh000001, got: {:?}",
            out_enter.commands
        );

        // 4. Batch paste mode preview flags valid, duplicate, invalid, already_added, and ambiguous
        h.state.stock_state.batch_paste_mode = true;
        h.state.stock_state.batch_paste_draft = "sh600519\nsh600519\nbj430047".to_owned();
        let (batch_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let batch_texts = all_texts(&batch_shapes);
        assert!(batch_texts.iter().any(|(t, _, _)| t == "可添加"));
        assert!(batch_texts.iter().any(|(t, _, _)| t == "重复"));
        assert!(batch_texts.iter().any(|(t, _, _)| t.starts_with("无效:")));
        assert!(batch_texts.iter().any(|(t, _, _)| t == "批量导入 (1)"));

        // Verify already_added and interactive ambiguous token resolution ("000001" -> 选沪)
        h.state.stock_state.batch_paste_draft = "sz000001\n000001".to_owned();
        let (amb_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let amb_texts = all_texts(&amb_shapes);
        assert!(amb_texts.iter().any(|(t, _, _)| t == "已添加"));
        let pick_sh = find_text_center(&amb_shapes, "选沪").expect("ambiguous 000001 should offer 选沪");
        h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, pick_sh);
        assert!(
            h.state.stock_state.batch_paste_draft.contains("sh000001"),
            "clicking 选沪 should resolve bare 000001 to sh000001: {:?}",
            h.state.stock_state.batch_paste_draft
        );

        // Clicking 批量导入 (1) emits only valid new sh000001 and returns Home
        let (final_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let imp_pos = find_text_center(&final_shapes, "批量导入 (1)").expect("import button");
        let imp_out = h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, imp_pos);
        assert!(imp_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::AddStockWatchlist(ids) if ids == &[SecurityId::new(Market::Sh, "000001")]
        )));
        assert_eq!(h.state.stock_state.subview, StockSubview::Home);
    }

    #[test]
    fn stock_detail_kline_renders_60_bars_1_bar_flat_bars_crosshair_and_keyboard_return() {
        let mut h = StockHarness::new();
        let id = SecurityId::new(Market::Sz, "000001");
        h.settings.stock_watch.watchlist.push(id.clone());
        h.state.stock_state.home_scroll_offset = 42.0;
        h.state.stock_state.open_detail(id.clone(), Some(0));

        let size = Vec2::new(420.0, 232.0);

        // Case A: 60 bars + period tabs + 成交量 + no duplicate back/pin/footer + hover-out clears HUD + ArrowLeft/Right stepping
        let bars_60: Vec<DailyBar> = (0..60)
            .map(|i| {
                let base = 11.0 + (i as f64) * 0.04;
                let close = if i % 2 == 0 { base + 0.12 } else { base - 0.08 };
                sample_bar(i, base, base + 0.25, base - 0.20, close, Some(150_000.0 + i as f64 * 1000.0))
            })
            .collect();
        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Closed,
            ..Default::default()
        };
        snap.quotes
            .insert(id.clone(), sample_quote(id.clone(), "平安银行", SecurityKind::Stock, 13.48, 1.25));
        snap.klines.insert(
            id.clone(),
            KlineSeries {
                id: id.clone(),
                adjust: AdjustMode::Forward,
                source: "tencent".to_owned(),
                fetched_at_unix: 1_795_676_400,
                bars: bars_60,
                request_gen: 1,
                error: None,
            },
        );
        h.state.stock_snapshot = Some(Arc::new(snap));

        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::MochaNight, vec![]);
        let texts = all_texts(&shapes);
        assert!(texts.iter().any(|(t, _, _)| t == "平安银行"));
        assert!(texts.iter().any(|(t, _, _)| t == "SZ 000001"));
        assert!(texts.iter().any(|(t, _, _)| t == "成交量"));
        for tab_lbl in ["分时", "日K", "周K", "月K"] {
            assert!(
                texts.iter().any(|(t, _, _)| t == tab_lbl),
                "missing period tab {tab_lbl}"
            );
        }
        assert!(!texts.iter().any(|(t, _, _)| t == "固定胶囊"), "固定胶囊 button must be removed");
        assert!(!texts.iter().any(|(t, _, _)| t == "← 返回"), "duplicate in-body 返回 must be removed");
        assert!(!texts.iter().any(|(t, _, _)| t.contains("来源：")), "bottom metadata footer must be removed");

        // Mouse hover inside chart activates HUD; leaving chart clears hover_bar_index immediately
        let chart_mid = Pos2::new(180.0, 125.0);
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::MochaNight,
            vec![egui::Event::PointerMoved(chart_mid)],
        );
        assert!(
            h.state.stock_state.hover_bar_index.is_some(),
            "hovering chart canvas should set hover_bar_index"
        );
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::MochaNight,
            vec![egui::Event::PointerGone],
        );
        assert_eq!(
            h.state.stock_state.hover_bar_index, None,
            "leaving chart canvas must clear hover_bar_index so HUD disappears"
        );

        // ArrowLeft from None initializes to last bar (59), second ArrowLeft steps to 58, ArrowRight back to 59
        let _ = h.frame(size, 1.0, DesktopSkinPreset::MochaNight, vec![key_press(Key::ArrowLeft)]);
        assert_eq!(h.state.stock_state.hover_bar_index, Some(59));
        let _ = h.frame(size, 1.0, DesktopSkinPreset::MochaNight, vec![key_press(Key::ArrowLeft)]);
        assert_eq!(h.state.stock_state.hover_bar_index, Some(58));
        let (hud_shapes, _, _) =
            h.frame(size, 1.0, DesktopSkinPreset::MochaNight, vec![key_press(Key::ArrowRight)]);
        assert_eq!(h.state.stock_state.hover_bar_index, Some(59));
        let hud_texts = all_texts(&hud_shapes);
        assert!(
            hud_texts.iter().any(|(t, _, _)| t.starts_with("开") && t.contains("高")),
            "crosshair HUD should render OHLC readout"
        );

        // Verify crosshair HUD auto-flips opposite to hovered bar and stays strictly inside plot_rect
        let plot_r = Rect::from_min_size(Pos2::new(6.0, 70.0), Vec2::new(408.0, 145.0));
        let kline_r = Rect::from_min_size(Pos2::new(8.0, 72.0), Vec2::new(358.0, 90.0));
        let hud_sz = Vec2::new(130.0, 44.0);
        let left_hud = compute_crosshair_hud_rect(plot_r, kline_r, plot_r.right() - 20.0, hud_sz, 1.0);
        let right_hud = compute_crosshair_hud_rect(plot_r, kline_r, plot_r.left() + 20.0, hud_sz, 1.0);
        assert!(plot_r.contains_rect(left_hud), "left HUD must stay inside plot_rect");
        assert!(plot_r.contains_rect(right_hud), "right HUD must stay inside plot_rect");
        assert!(left_hud.center().x < plot_r.center().x, "HUD should flip left when hovering right half");
        assert!(right_hud.center().x > plot_r.center().x, "HUD should flip right when hovering left half");

        // Clicking "周K" switches mode, clears hover, and emits RequestStockKlinePeriod(id, Week)
        let week_pos = find_text_center(&shapes, "周K").expect("周K tab");
        let week_out = h.click(size, 1.0, DesktopSkinPreset::MochaNight, week_pos);
        assert_eq!(h.state.stock_state.chart_mode, StockChartMode::Week);
        assert_eq!(h.state.stock_state.hover_bar_index, None);
        assert!(week_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::RequestStockKlinePeriod(cid, KlinePeriod::Week) if cid == &id
        )));

        // Clicking "分时" switches to Intraday and emits RequestStockIntraday(id)
        let (wk_shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::MochaNight, vec![]);
        let intra_pos = find_text_center(&wk_shapes, "分时").expect("分时 tab");
        let intra_out = h.click(size, 1.0, DesktopSkinPreset::MochaNight, intra_pos);
        assert_eq!(h.state.stock_state.chart_mode, StockChartMode::Intraday);
        assert!(intra_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::RequestStockIntraday(cid) if cid == &id
        )));

        // Populate IntradaySeries and verify time axis labels + Row 2 avg/pre_close + crosshair HUD readout
        let mut snap_intra = (*h.state.stock_snapshot.as_ref().unwrap().as_ref()).clone();
        snap_intra
            .intraday
            .insert(id.clone(), sample_intraday(id.clone(), 13.30, 120));
        h.state.stock_snapshot = Some(Arc::new(snap_intra));
        let (intra_shapes, _, _) = h.frame(
            size,
            1.0,
            DesktopSkinPreset::MochaNight,
            vec![key_press(Key::ArrowLeft)],
        );
        let intra_texts = all_texts(&intra_shapes);
        assert!(intra_texts.iter().any(|(t, _, _)| t == "09:30"));
        assert!(intra_texts.iter().any(|(t, _, _)| t == "11:30/13:00"));
        assert!(intra_texts.iter().any(|(t, _, _)| t == "15:00"));
        assert!(intra_texts.iter().any(|(t, _, _)| t == "成交量"));
        assert!(intra_texts.iter().any(|(t, _, _)| t.starts_with("现价 ")));
        assert!(intra_texts.iter().any(|(t, _, _)| t.starts_with("均价 ")));
        assert!(intra_texts.iter().any(|(t, _, _)| t.starts_with("昨收 ")));

        // Switch back to Day K for Case B & C
        h.state.stock_state.chart_mode = StockChartMode::Day;
        h.state.stock_state.hover_from_keyboard = true;
        h.state.stock_state.hover_bar_index = Some(59);

        // Case B: 1 single bar with missing volume
        let mut snap1 = (*h.state.stock_snapshot.as_ref().unwrap().as_ref()).clone();
        snap1.klines.get_mut(&id).unwrap().bars = vec![sample_bar(0, 12.0, 12.5, 11.8, 12.3, None)];
        h.state.stock_snapshot = Some(Arc::new(snap1));
        let (shapes1, _, _) = h.frame(size, 1.0, DesktopSkinPreset::MistMica, vec![]);
        assert!(all_texts(&shapes1).iter().any(|(t, _, _)| t == "无量能数据"));
        assert_eq!(h.state.stock_state.hover_bar_index, Some(0));

        // Case C: Flat bars (min_low == max_high)
        let mut snap_flat = (*h.state.stock_snapshot.as_ref().unwrap().as_ref()).clone();
        snap_flat.klines.get_mut(&id).unwrap().bars =
            (0..5).map(|i| sample_bar(i, 10.0, 10.0, 10.0, 10.0, Some(50_000.0))).collect();
        h.state.stock_snapshot = Some(Arc::new(snap_flat));
        let (shapes_flat, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        assert!(all_texts(&shapes_flat).iter().any(|(t, _, _)| t == "平安银行"));

        // Escape returns to Home preserving focused_row_index and scheduling scroll restore
        let _ = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![key_press(Key::Escape)]);
        assert_eq!(h.state.stock_state.subview, StockSubview::Home);
        assert_eq!(h.state.stock_state.focused_row_index, Some(0));
        assert_eq!(h.state.stock_state.home_scroll_offset, 42.0);
        assert!(h.state.stock_state.restore_home_scroll);
    }

    #[test]
    fn stock_watchlist_wheel_scrolls_list_and_owns_panel_wheel() {
        let mut h = StockHarness::new();
        let stocks = [
            (SecurityId::new(Market::Sh, "600519"), "贵州茅台", 1588.00, 1.42),
            (SecurityId::new(Market::Sz, "000001"), "平安银行", 12.68, -0.86),
            (SecurityId::new(Market::Sz, "300750"), "宁德时代", 248.50, 2.35),
            (SecurityId::new(Market::Sh, "601318"), "中国平安", 54.20, 0.18),
            (SecurityId::new(Market::Sh, "600036"), "招商银行", 38.40, 0.72),
            (SecurityId::new(Market::Sz, "000858"), "五粮液", 142.30, -0.45),
            (SecurityId::new(Market::Sh, "600900"), "长江电力", 29.15, 0.31),
            (SecurityId::new(Market::Sz, "002594"), "比亚迪", 276.80, 1.95),
        ];
        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Morning,
            ..Default::default()
        };
        for (id, name, price, pct) in &stocks {
            h.settings.stock_watch.watchlist.push(id.clone());
            snap.quotes.insert(
                id.clone(),
                sample_quote(id.clone(), name, SecurityKind::Stock, *price, *pct),
            );
        }
        h.state.stock_snapshot = Some(Arc::new(snap));

        let size = Vec2::new(420.0, 236.0);
        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::SakuraMist, vec![]);
        let list_hover = find_text_center(&shapes, "贵州茅台").expect("first watchlist row");

        // Hover inside watchlist and wheel scroll down: list scrolls AND owns panel wheel
        super::super::clear_panel_wheel_owned(&h.ctx);
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::SakuraMist,
            vec![
                egui::Event::PointerMoved(list_hover),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -3.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            h.state.stock_state.home_scroll_offset > 0.0,
            "vertical wheel inside 8-item watchlist should scroll list, got offset {}",
            h.state.stock_state.home_scroll_offset
        );
        assert!(
            super::super::is_panel_wheel_owned(&h.ctx),
            "hovering watchlist must own panel wheel so workbench does not flip tabs"
        );

        // Even with <=4 items, hovering watchlist still owns panel wheel
        h.settings.stock_watch.watchlist.truncate(2);
        super::super::clear_panel_wheel_owned(&h.ctx);
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::SakuraMist,
            vec![egui::Event::PointerMoved(list_hover)],
        );
        assert!(
            super::super::is_panel_wheel_owned(&h.ctx),
            "hovering short watchlist (<=4 items) must still own panel wheel"
        );

        // Hovering Detail view body owns panel wheel
        let detail_id = stocks[0].0.clone();
        h.state.stock_state.open_detail(detail_id, Some(0));
        super::super::clear_panel_wheel_owned(&h.ctx);
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::SakuraMist,
            vec![egui::Event::PointerMoved(Pos2::new(200.0, 125.0))],
        );
        assert!(
            super::super::is_panel_wheel_owned(&h.ctx),
            "hovering Stock Detail body must own panel wheel"
        );

        // Hovering Add view body owns panel wheel
        h.state.stock_state.open_add();
        super::super::clear_panel_wheel_owned(&h.ctx);
        let _ = h.frame(
            size,
            1.0,
            DesktopSkinPreset::SakuraMist,
            vec![egui::Event::PointerMoved(Pos2::new(200.0, 125.0))],
        );
        assert!(
            super::super::is_panel_wheel_owned(&h.ctx),
            "hovering Stock Add body must own panel wheel"
        );
    }

    fn assert_shape_geometry_finite(shape: &egui::Shape) {
        match shape {
            egui::Shape::Noop => {}
            egui::Shape::Vec(list) => {
                for s in list {
                    assert_shape_geometry_finite(s);
                }
            }
            egui::Shape::Circle(c) => {
                assert!(c.center.x.is_finite() && c.center.y.is_finite() && c.radius.is_finite());
            }
            egui::Shape::Ellipse(e) => {
                assert!(
                    e.center.x.is_finite()
                        && e.center.y.is_finite()
                        && e.radius.x.is_finite()
                        && e.radius.y.is_finite()
                );
            }
            egui::Shape::LineSegment { points, .. } => {
                for p in points {
                    assert!(p.x.is_finite() && p.y.is_finite());
                }
            }
            egui::Shape::Path(p) => {
                for pt in &p.points {
                    assert!(pt.x.is_finite() && pt.y.is_finite());
                }
            }
            egui::Shape::Rect(r) => {
                assert!(
                    r.rect.min.x.is_finite()
                        && r.rect.min.y.is_finite()
                        && r.rect.max.x.is_finite()
                        && r.rect.max.y.is_finite()
                );
            }
            egui::Shape::Text(t) => {
                assert!(t.pos.x.is_finite() && t.pos.y.is_finite());
            }
            egui::Shape::Mesh(m) => {
                for v in &m.vertices {
                    assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
                }
            }
            egui::Shape::QuadraticBezier(b) => {
                for pt in &b.points {
                    assert!(pt.x.is_finite() && pt.y.is_finite());
                }
            }
            egui::Shape::CubicBezier(b) => {
                for pt in &b.points {
                    assert!(pt.x.is_finite() && pt.y.is_finite());
                }
            }
            egui::Shape::Callback(_) => {}
        }
    }

    #[test]
    fn stock_detail_left_back_arrow_returns_home_and_charts_render_cleanly_across_skins() {
        let mut h = StockHarness::new();
        let id = SecurityId::new(Market::Sz, "300308");
        h.settings.stock_watch.watchlist.push(id.clone());
        h.state.active_tab = PawTab::Stock;
        h.state.stock_state.open_detail(id.clone(), Some(0));

        // 30 bars with distinct peak high (542.80) and trough low (318.20) for MA5/MA10 + callouts
        let bars: Vec<DailyBar> = (0..30)
            .map(|i| {
                let mut open = 400.0 + (i as f64) * 3.5;
                let mut close = if i % 2 == 0 { open + 9.0 } else { open - 6.0 };
                let mut high = open.max(close) + 6.0;
                let mut low = open.min(close) - 5.0;
                if i == 7 {
                    low = 318.20;
                    open = 330.0;
                    close = 324.0;
                } else if i == 22 {
                    high = 542.80;
                    open = 510.0;
                    close = 536.0;
                }
                sample_bar(i, open, high, low, close, Some(220_000.0 + i as f64 * 4_500.0))
            })
            .collect();

        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Afternoon,
            ..Default::default()
        };
        snap.quotes.insert(
            id.clone(),
            sample_quote(id.clone(), "中际旭创", SecurityKind::Stock, 516.15, 19.98),
        );
        snap.klines.insert(
            id.clone(),
            KlineSeries {
                id: id.clone(),
                adjust: AdjustMode::Forward,
                source: "tencent".to_owned(),
                fetched_at_unix: 1_795_676_400,
                bars,
                request_gen: 1,
                error: None,
            },
        );
        snap.intraday
            .insert(id.clone(), sample_intraday(id.clone(), 430.20, 140));
        h.state.stock_snapshot = Some(Arc::new(snap));

        let skins = [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::LiquidGlass,
        ];
        let sizes = [Vec2::new(420.0, 232.0), Vec2::new(330.0, 228.0)];

        for preset in skins {
            for size in sizes {
                // 1. K-line mode (Day K): verify MA5/MA10 beside period bar, angled peak callouts, 成交量, zero NaN, zero overflow
                h.state.stock_state.chart_mode = StockChartMode::Day;
                let (k_shapes, _, _) = h.frame(size, 1.0, preset, vec![]);
                for cs in &k_shapes {
                    assert_shape_geometry_finite(&cs.shape);
                }
                let k_texts = all_texts(&k_shapes);
                assert!(k_texts.iter().any(|(t, _, _)| t == "中际旭创"));
                assert_eq!(
                    find_text_elided(&k_shapes, "中际旭创"),
                    Some(false),
                    "4-char stock name 中际旭创 must render completely without elision on {preset:?} {size:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t == "SZ 300308"),
                    "stock detail hero must render uppercase spaced code SZ 300308 on {preset:?} {size:?}"
                );
                assert!(
                    !k_texts.iter().any(|(t, _, _)| t == "sz300308"),
                    "stock detail header must not display raw lowercase sz300308 on {preset:?} {size:?}"
                );
                assert!(
                    !k_texts.iter().any(|(t, _, _)| t.contains("返回")),
                    "stock detail must use icon-only back arrow with no 返回 text on {preset:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t.starts_with("MA5 ")),
                    "K-line detail should render MA5 readout beside period bar on {preset:?} {size:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t.starts_with("MA10 ")),
                    "K-line detail should render MA10 readout beside period bar on {preset:?} {size:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t == "542.80"),
                    "K-line chart should render period-high peak callout 542.80 on {preset:?} {size:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t == "318.20"),
                    "K-line chart should render period-low peak callout 318.20 on {preset:?} {size:?}"
                );
                assert!(
                    k_texts.iter().any(|(t, _, _)| t == "成交量"),
                    "K-line volume pane should display 成交量 on {preset:?} {size:?}"
                );
                for (text, rect, clip) in &k_texts {
                    assert!(
                        rect.left() >= clip.left() - 1.5 && rect.right() <= clip.right() + 1.5,
                        "K-line text `{text}` overflowed horizontally on {preset:?} {size:?}: {rect:?} vs {clip:?}"
                    );
                }

                // 2. Intraday mode: verify gradient mesh, time labels, 成交量, zero NaN, zero overflow
                h.state.stock_state.chart_mode = StockChartMode::Intraday;
                let (i_shapes, _, _) = h.frame(size, 1.0, preset, vec![]);
                for cs in &i_shapes {
                    assert_shape_geometry_finite(&cs.shape);
                }
                let has_mesh = i_shapes
                    .iter()
                    .any(|cs| matches!(&cs.shape, egui::Shape::Mesh(_)));
                assert!(
                    has_mesh,
                    "Intraday chart should paint vertex-shaded gradient area mesh on {preset:?}"
                );
                let i_texts = all_texts(&i_shapes);
                assert!(i_texts.iter().any(|(t, _, _)| t == "09:30"));
                assert!(i_texts.iter().any(|(t, _, _)| t == "15:00"));
                assert!(i_texts.iter().any(|(t, _, _)| t == "成交量"));
                for (text, rect, clip) in &i_texts {
                    assert!(
                        rect.left() >= clip.left() - 1.5 && rect.right() <= clip.right() + 1.5,
                        "Intraday text `{text}` overflowed horizontally on {preset:?} {size:?}: {rect:?} vs {clip:?}"
                    );
                }
            }
        }

        // 3. Verify clicking the left icon-only back arrow (immediately left of stock name) returns to Home
        h.state.stock_state.chart_mode = StockChartMode::Day;
        let size = Vec2::new(420.0, 232.0);
        let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
        let name_rect = all_texts(&shapes)
            .into_iter()
            .find(|(t, _, _)| t == "中际旭创")
            .expect("stock name should render")
            .1;
        let back_click_pos = Pos2::new(name_rect.left() - 14.0, name_rect.center().y);
        assert!(back_click_pos.x >= 6.0, "back button should sit left of stock name");
        let _ = h.click(size, 1.0, DesktopSkinPreset::WarmPorcelain, back_click_pos);
        assert_eq!(
            h.state.stock_state.subview,
            StockSubview::Home,
            "clicking left icon-only back arrow must return to StockSubview::Home"
        );
        assert_eq!(h.state.stock_state.hover_bar_index, None);
    }

    #[test]
    fn stock_detail_hero_quote_period_ma_and_coaxial_volume_match_layout() {
        let mut h = StockHarness::new();
        let id = SecurityId::new(Market::Sz, "300308");
        h.settings.stock_watch.watchlist.push(id.clone());
        h.state.active_tab = PawTab::Stock;

        let bars: Vec<DailyBar> = (0..30)
            .map(|i| {
                let open = 390.0 + (i as f64) * 4.0;
                let close = if i % 2 == 0 { open + 8.0 } else { open - 5.0 };
                sample_bar(i, open, open.max(close) + 6.0, open.min(close) - 5.0, close, Some(180_000.0 + i as f64 * 2000.0))
            })
            .collect();

        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Afternoon,
            ..Default::default()
        };
        snap.quotes.insert(
            id.clone(),
            sample_quote(id.clone(), "中际旭创", SecurityKind::Stock, 516.15, 19.98),
        );
        snap.klines.insert(
            id.clone(),
            KlineSeries {
                id: id.clone(),
                adjust: AdjustMode::Forward,
                source: "tencent".to_owned(),
                fetched_at_unix: 1_795_676_400,
                bars,
                request_gen: 1,
                error: None,
            },
        );
        snap.intraday
            .insert(id.clone(), sample_intraday(id.clone(), 430.20, 60));
        h.state.stock_snapshot = Some(Arc::new(snap));

        // Watchlist home page keeps displaying lowercase canonical code sz300308 under name
        let (home_shapes, _, _) = h.frame(
            Vec2::new(380.0, 236.0),
            1.0,
            DesktopSkinPreset::WarmPorcelain,
            vec![],
        );
        assert!(
            all_texts(&home_shapes).iter().any(|(t, _, _)| t == "sz300308"),
            "watchlist home page must keep displaying ticker code sz300308"
        );

        // Detail page verifies complete 图2 hierarchy across drawer widths
        h.state.stock_state.open_detail(id, Some(0));
        for size in [
            Vec2::new(420.0, 232.0),
            Vec2::new(380.0, 232.0),
            Vec2::new(360.0, 232.0),
            Vec2::new(330.0, 228.0),
        ] {
            let (shapes, _, _) = h.frame(size, 1.0, DesktopSkinPreset::WarmPorcelain, vec![]);
            let texts = all_texts(&shapes);

            assert_eq!(
                find_text_elided(&shapes, "中际旭创"),
                Some(false),
                "stock name 中际旭创 must render without truncation at {size:?}"
            );
            let name_rect = find_text_rect(&shapes, "中际旭创").expect("stock name");
            let code_rect = find_text_rect(&shapes, "SZ 300308").expect("spaced code SZ 300308");
            let price_rect = find_text_rect(&shapes, "516.15").expect("hero price 516.15");
            let pct_rect = find_text_rect(&shapes, "+19.98%").expect("hero pct +19.98%");

            // Left 2-line stack: SZ 300308 directly under 中际旭创
            assert!(
                code_rect.top() > name_rect.top() + 8.0
                    && (code_rect.left() - name_rect.left()).abs() <= 2.5,
                "SZ 300308 must sit directly under 中际旭创 at {size:?}: name={name_rect:?}, code={code_rect:?}"
            );
            // Right quote readout: prominent 516.15 + +19.98% pill on right side of hero row
            assert!(
                price_rect.left() >= name_rect.right() + 4.0,
                "hero price must sit right of stock name at {size:?}: name={name_rect:?}, price={price_rect:?}"
            );
            assert!(
                pct_rect.left() > price_rect.right(),
                "signed pct pill must follow hero price at {size:?}: price={price_rect:?}, pct={pct_rect:?}"
            );

            // Row 2: Period tabs + MA5 / MA10 aligned on the SAME horizontal row above chart
            let day_rect = find_text_rect(&shapes, "日K").expect("日K tab");
            let month_rect = find_text_rect(&shapes, "月K").expect("月K tab");
            let ma5_rect = texts
                .iter()
                .find(|(t, _, _)| t.starts_with("MA5 "))
                .expect("MA5 value beside period bar")
                .1;
            let ma10_rect = texts
                .iter()
                .find(|(t, _, _)| t.starts_with("MA10 "))
                .expect("MA10 value beside period bar")
                .1;
            assert!(
                day_rect.top() >= name_rect.bottom(),
                "period bar must sit below hero row at {size:?}"
            );
            assert!(
                (ma5_rect.center().y - day_rect.center().y).abs() <= 4.5
                    && ma5_rect.left() > month_rect.right(),
                "MA5 must align on the same row beside period bar at {size:?}: ma5={ma5_rect:?}, month={month_rect:?}"
            );
            assert!(
                (ma10_rect.center().y - day_rect.center().y).abs() <= 4.5
                    && ma10_rect.left() > ma5_rect.right(),
                "MA10 must follow MA5 on the same row at {size:?}: ma5={ma5_rect:?}, ma10={ma10_rect:?}"
            );

            // Volume pane "成交量" sits below period row and above shared bottom date axis ("09-01")
            let vol_rect = find_text_rect(&shapes, "成交量").expect("成交量 label");
            let first_date_rect = find_text_rect(&shapes, "09-01").expect("shared bottom date axis");
            assert!(
                vol_rect.top() > day_rect.bottom() + 20.0,
                "成交量 pane must sit beneath K-line candles at {size:?}"
            );
            assert!(
                first_date_rect.top() > vol_rect.bottom(),
                "shared bottom date axis must sit below 成交量 pane at {size:?}"
            );
        }
    }
}
