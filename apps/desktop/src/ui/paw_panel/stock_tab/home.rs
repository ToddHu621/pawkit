//! 今日行情一级首页：三大指数概览条、三子页签导航栏（我的自选 / 我的持仓 / 当日收益）与各列表视图。

use super::palette_fmt::{
    compute_daily_pnl_summary, format_market_value, format_price, format_price_with_commas,
    format_shares_label, format_signed_money, format_signed_pct, resolve_display_name,
    StockPalette,
};
use super::super::tab_helpers::fit_single_line_galley;
use super::super::*;
use super::widgets::{
    configure_floating_scroll_style, measure_pill_w, paint_edit_pencil_glyph,
    paint_intraday_sparkline, paint_refresh_glyph, paint_trash_icon, stock_primary_pill,
    WatchlistColumns,
};
use super::StockHomeTab;
use crate::assist::stock_watch::{
    default_indices, DataFreshness, IntradaySeries, QuoteSnapshot, QuoteStatus, SecurityId,
    StockHolding, StockStateSnapshot,
};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::{tfont, tfont_w, tjob, Surface, TypeRole, Weight};

fn stock_home_tab_label(tab: StockHomeTab, loc: AppLocale) -> &'static str {
    match tab {
        StockHomeTab::Watchlist => l_loc(loc, "我的自选", "Watchlist"),
        StockHomeTab::Holdings => l_loc(loc, "我的持仓", "Holdings"),
        StockHomeTab::DailyPnl => l_loc(loc, "当日收益", "Daily P&L"),
    }
}

fn index_display_name(default_name: &'static str, loc: AppLocale) -> &'static str {
    if !loc.is_english() {
        return default_name;
    }
    match default_name {
        "上证指数" => "SSE",
        "深证成指" => "SZSE",
        "创业板指" => "ChiNext",
        _ => default_name,
    }
}

fn format_shares_label_loc(shares: f64, loc: AppLocale) -> String {
    if !loc.is_english() {
        return format_shares_label(shares);
    }
    if !shares.is_finite() || shares <= 0.0 {
        return "0 sh".to_owned();
    }
    if (shares - shares.round()).abs() < 1e-4 {
        format!("{} sh", shares.round() as i64)
    } else {
        format!("{shares:.2} sh")
    }
}

fn format_market_value_loc(val: Option<f64>, loc: AppLocale) -> String {
    if !loc.is_english() {
        return format_market_value(val);
    }
    if let Some(v) = val.filter(|v| v.is_finite() && *v >= 1e8) {
        if v >= 1e9 {
            return format!("¥{:.2}B", v / 1e9);
        }
        return format!("¥{:.1}M", v / 1e6);
    }
    format_market_value(val)
}

impl PawPanelState {
    pub(super) fn render_stock_home(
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

        let loc = active_locale(ui.ctx());
        let btn_h = 20.0 * s;
        let add_label = l_loc(loc, "+ 添加", "+ Add");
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
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                !refreshing,
                l_loc(loc, "刷新行情", "Refresh quotes"),
            )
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
            let tab_lbl = stock_home_tab_label(tab, loc);
            let measure_g = ui.painter().layout_no_wrap(
                tab_lbl.to_owned(),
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
                egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, tab_lbl)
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
                    tab_lbl,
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
        let loc = active_locale(ui.ctx());
        if cfg.watchlist.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let hint_g = fit_single_line_galley(
                    ui.painter(),
                    l_loc(
                        loc,
                        "添加关注的沪深个股，点击任意标的查看分时与 K 线",
                        "Add stocks to view intraday & candlestick charts",
                    ),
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
            let cta_label = l_loc(loc, "添加自选", "Add Stock");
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

            let name_h = ui.painter().layout_no_wrap(
                l_loc(loc, "名称 / 代码", "Symbol").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + cols.left_x, cy - name_h.size().y * 0.5),
                name_h,
                pal.text_muted,
            );
            if let Some((sl, sr)) = cols.spark_x {
                let sp_h = ui.painter().layout_no_wrap(
                    l_loc(loc, "分时", "Trend").to_owned(),
                    hdr_font.clone(),
                    pal.text_muted,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(x0 + (sl + sr) * 0.5 - sp_h.size().x * 0.5, cy - sp_h.size().y * 0.5),
                    sp_h,
                    pal.text_muted,
                );
            }
            let pr_h = ui.painter().layout_no_wrap(
                l_loc(loc, "现价", "Price").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + cols.price_right_x - pr_h.size().x, cy - pr_h.size().y * 0.5),
                pr_h,
                pal.text_muted,
            );
            let pct_h = ui.painter().layout_no_wrap(
                l_loc(loc, "涨跌幅", "Chg%").to_owned(),
                hdr_font,
                pal.text_muted,
            );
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
            super::super::mark_panel_wheel_owned(ui.ctx());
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
            super::super::mark_panel_wheel_owned(ui.ctx());
        }

        let loc = active_locale(ui.ctx());
        // 1. Empty Holdings State
        if cfg.holdings.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let job = tjob(
                    l_loc(
                        loc,
                        "记录持仓股数与成本价，自动跟踪持仓与当日收益",
                        "Log shares & cost to track total & daily P&L",
                    ),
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
            let cta_label = l_loc(loc, "添加持仓", "Add Holding");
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
            let h1 = ui.painter().layout_no_wrap(
                l_loc(loc, "名称 / 持仓", "Holding").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + left_x, cy - h1.size().y * 0.5),
                h1,
                pal.text_muted,
            );
            let h2 = ui.painter().layout_no_wrap(
                l_loc(loc, "现价 / 市值", "Price / Val").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + mid_right_x - h2.size().x, cy - h2.size().y * 0.5),
                h2,
                pal.text_muted,
            );
            let h3 = ui.painter().layout_no_wrap(
                l_loc(loc, "持仓盈亏", "Total P&L").to_owned(),
                hdr_font,
                pal.text_muted,
            );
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
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            l_loc(loc, "编辑持仓", "Edit holding"),
                        )
                    });
                    let del_resp = ui
                        .interact(
                            del_rect,
                            ui.make_persistent_id(("stock_holding_delete", h.id.canonical())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    del_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            l_loc(loc, "删除持仓", "Delete holding"),
                        )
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
                        let sub_str = if loc.is_english() {
                            format!(
                                "{} · Cost {:.2}",
                                format_shares_label_loc(h.shares, loc),
                                h.cost_price
                            )
                        } else {
                            format!("{} · 成本{:.2}", format_shares_label(h.shares), h.cost_price)
                        };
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
                            l_loc(loc, "停牌", "Halted").to_owned()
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
                            format_market_value_loc(mv_opt, loc),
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
        let loc = active_locale(ui.ctx());
        if cfg.holdings.is_empty() {
            if ui.is_rect_visible(list_rect) {
                let job = tjob(
                    l_loc(
                        loc,
                        "添加持仓后自动核算当日预估收益与个股贡献",
                        "Add holdings to estimate daily P&L & breakdown",
                    ),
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
            let cta_label = l_loc(loc, "去添加持仓", "Add Holding");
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
                l_loc(loc, "当日预估收益", "Est. Daily P&L").to_owned(),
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
                format_market_value_loc(summary.total_market_val, loc),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Bold, s),
                pal.text_primary,
            );
            let mv_lbl_g = ui.painter().layout_no_wrap(
                l_loc(loc, "总市值", "Value").to_owned(),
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
                l_loc(loc, "累计盈亏", "Total P&L").to_owned(),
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
            let h1 = ui.painter().layout_no_wrap(
                l_loc(loc, "名称 / 持仓", "Holding").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + left_x, cy - h1.size().y * 0.5),
                h1,
                pal.text_muted,
            );
            let h2 = ui.painter().layout_no_wrap(
                l_loc(loc, "当日盈亏", "Daily P&L").to_owned(),
                hdr_font.clone(),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(x0 + pnl_right_x - h2.size().x, cy - h2.size().y * 0.5),
                h2,
                pal.text_muted,
            );
            let h3 = ui.painter().layout_no_wrap(
                l_loc(loc, "当日涨跌", "Day%").to_owned(),
                hdr_font,
                pal.text_muted,
            );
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
                            &format_shares_label_loc(item.shares, loc),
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
            super::super::mark_panel_wheel_owned(ui.ctx());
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
        let loc = active_locale(ui.ctx());
        let radius = 9.0 * s;
        let r_u8 = radius.round().clamp(0.0, 255.0) as u8;
        let col_w = rect.width() / 3.0;

        if ui.is_rect_visible(rect) {
            ui.painter().rect_filled(rect, radius, pal.card_bg);
        }

        for (i, (id, default_name)) in default_indices().into_iter().enumerate() {
            let idx_name = index_display_name(default_name, loc);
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
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), idx_name)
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
                            Some(l_loc(loc, "旧价", "Stale"))
                        } else {
                            Some(l_loc(loc, "失败", "Err"))
                        }
                    } else if matches!(q.freshness, DataFreshness::Stale | DataFreshness::Error) {
                        Some(l_loc(loc, "旧价", "Stale"))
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
                    idx_name,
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
        _is_pinned: bool,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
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
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                l_loc(loc, "移除自选", "Remove stock"),
            )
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
                l_loc(loc, "停牌", "Halted").to_owned()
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

            // Column 1: Bold stock name on top line, canonical code below
            let left_x = x0 + cols.left_x;
            let left_max_x = x0 + cols.left_max_x;
            let left_w = (left_max_x - left_x).max(24.0 * s);
            let left_clip = Rect::from_min_max(Pos2::new(left_x, row.top()), Pos2::new(left_max_x, row.bottom()));
            let lp = ui.painter().with_clip_rect(left_clip);

            let name_g = fit_single_line_galley(
                &lp,
                &display_name,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                pal.text_primary,
                left_w.max(20.0 * s),
            );
            let name_y = row.top() + 2.0 * s;
            paint_crisp_galley(&lp, Pos2::new(left_x, name_y), name_g, pal.text_primary);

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
}
