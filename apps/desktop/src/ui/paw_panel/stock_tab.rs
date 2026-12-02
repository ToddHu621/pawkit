//! 百宝袋「今日行情」分页薄路由：
//! - 导航与 UI 运行态（`StockSubview` / `StockHomeTab` / `HoldingEditorState` / `StockChartMode` / `StockTabUiState`）
//! - 未启用引导卡与主路由分发（`render_tab_stock` / `render_stock_disabled`）
//! - 色彩令牌与金融格式化、矢量组件、首页三子页签、持仓表单、添加自选、个股详情、双区图表与测试均按职责拆至 `stock_tab/*` 子模块。

use super::tab_helpers::fit_single_line_galley;
use super::*;
use crate::assist::stock_watch::{KlinePeriod, SecurityId, StockHolding};
use crate::ui::theme::{tfont, tjob, Surface, TypeRole};
use palette_fmt::{format_shares_input, StockPalette};
use widgets::{measure_pill_w, paint_candlestick_icon, stock_primary_pill};

mod add_view;
mod charts;
mod detail;
mod holding_composer;
mod home;
mod palette_fmt;
#[cfg(test)]
mod tests;
mod widgets;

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

impl PawPanelState {
    pub(super) fn render_tab_stock(
        &mut self,
        ui: &mut egui::Ui,
        body: &mut PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) -> bool {
        if let Some(id) = self.stock_state.pending_kline_request.take() {
            out.commands
                .push(StageCommand::RequestStockKline(id.clone()));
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
            Pos2::new(
                card_rect.center().x,
                card_rect.bottom() - btn_h * 0.5 - 2.0 * s,
            ),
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
            out.commands
                .push(StageCommand::SetStockWatchEnabled(true));
        }
    }
}
