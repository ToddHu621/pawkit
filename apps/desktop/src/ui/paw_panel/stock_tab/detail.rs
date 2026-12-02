//! 今日行情「个股详情」二级页：左侧极简箭头返回、主报价与涨跌幅胶囊、雾蓝周期切换栏与同行均线/均价读数，并调度至 K 线与分时图表。

use super::palette_fmt::{
    format_price, format_signed_pct, format_spaced_code, resolve_display_name, StockPalette,
};
use super::super::tab_helpers::fit_single_line_galley;
use super::super::*;
use super::widgets::{compute_sma, measure_pill_w, paint_stock_back_arrow};
use super::StockChartMode;
use crate::assist::stock_watch::{KlinePeriod, QuoteStatus, SecurityId};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

impl PawPanelState {
    pub(super) fn render_stock_detail(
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
            super::super::mark_panel_wheel_owned(ui.ctx());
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
}
