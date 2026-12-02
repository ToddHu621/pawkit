//! 今日行情去框化双区图表引擎：60 根多周期 K 线（像素对齐影线、MA5/MA10、高低点斜引线与同轴量能）与分时走势（均价线、顶底渐层面积），共享十字准星与防裁切浮窗 HUD。

use super::palette_fmt::{
    compute_crosshair_hud_rect, format_price, format_short_date_for_period, format_signed_pct,
    format_volume_compact, with_alpha, StockPalette,
};
use super::super::tab_helpers::fit_single_line_galley;
use super::super::*;
use super::widgets::{
    compute_sma, measure_pill_w, paint_area_fill, paint_dashed_hline, paint_dashed_vline,
    paint_ma_curve, stock_primary_pill,
};
use crate::assist::stock_watch::{
    DailyBar, IntradayPoint, IntradaySeries, KlinePeriod, KlineSeries, QuoteSnapshot, SecurityId,
    VolumeUnit,
};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

#[allow(clippy::too_many_arguments)]
fn render_chart_empty_or_retry(
    ui: &mut egui::Ui,
    plot_rect: Rect,
    show_loading: bool,
    loading_msg: &str,
    error_msg: &str,
    retry_id: Id,
    pal: StockPalette,
    s: f32,
) -> bool {
    if show_loading {
        if ui.is_rect_visible(plot_rect) {
            let g = ui.painter().layout_no_wrap(
                loading_msg.to_owned(),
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
        return false;
    }

    if ui.is_rect_visible(plot_rect) {
        let g = fit_single_line_galley(
            ui.painter(),
            error_msg,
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
    stock_primary_pill(
        ui,
        retry_rect,
        retry_id,
        "重试",
        TypeRole::Caption,
        pal,
        true,
        s,
    )
    .clicked()
}

fn compute_axis_gutter_w(
    ui: &egui::Ui,
    ticks: [f64; 3],
    axis_font: &FontId,
    pal: StockPalette,
    s: f32,
) -> f32 {
    let max_tick_w = ticks
        .into_iter()
        .map(|v| {
            ui.painter()
                .layout_no_wrap(format!("{v:.2}"), axis_font.clone(), pal.axis_text)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    (max_tick_w + 8.0 * s).clamp(36.0 * s, 58.0 * s)
}

fn paint_chart_frame_dividers(
    painter: &egui::Painter,
    plot_rect: Rect,
    upper_rect: Rect,
    vol_rect: Rect,
    pal: StockPalette,
    s: f32,
) {
    let divider_y = (upper_rect.bottom() + vol_rect.top()) * 0.5;
    painter.hline(
        plot_rect.left()..=plot_rect.right(),
        divider_y,
        Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
    );
    painter.hline(
        upper_rect.left()..=upper_rect.right(),
        vol_rect.bottom(),
        Stroke::new((0.8 * s).clamp(0.75, 1.0), pal.chart_divider),
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_crosshair_and_focus_dot(
    painter: &egui::Painter,
    upper_rect: Rect,
    vol_rect: Rect,
    cx: f32,
    cy: f32,
    dot_col: Color32,
    pal: StockPalette,
    s: f32,
) {
    let ch_stroke = Stroke::new((0.9 * s).clamp(0.85, 1.15), with_alpha(pal.crosshair, 195));
    paint_dashed_vline(
        painter,
        cx,
        egui::Rangef::new(upper_rect.top(), vol_rect.bottom()),
        2.5 * s,
        2.0 * s,
        ch_stroke,
    );
    paint_dashed_hline(painter, upper_rect.x_range(), cy, 2.5 * s, 2.0 * s, ch_stroke);

    painter.circle_filled(Pos2::new(cx, cy), 5.2 * s, with_alpha(dot_col, 48));
    painter.circle_filled(Pos2::new(cx, cy), 2.8 * s, dot_col);
    painter.circle_stroke(
        Pos2::new(cx, cy),
        2.8 * s,
        Stroke::new((1.1 * s).max(1.0), pal.hud_bg),
    );
}

fn paint_crosshair_hud_shell(
    painter: &egui::Painter,
    hud_rect: Rect,
    pal: StockPalette,
    s: f32,
) -> egui::Painter {
    soft_card_shadow(painter, hud_rect, 6.5 * s);
    painter.rect_filled(hud_rect, 6.5 * s, pal.hud_bg);
    painter.rect_stroke(
        hud_rect,
        6.5 * s,
        Stroke::new((1.0_f32 * s).max(1.0_f32), pal.hud_border),
        StrokeKind::Inside,
    );
    painter.with_clip_rect(hud_rect.shrink(1.0 * s))
}

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_stock_kline_chart(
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
            let show_loading = is_loading || (kline.is_none() && err_text.is_none());
            let loading_msg = format!("正在加载最近 60 根{}…", period.label());
            let fallback = format!("暂无{}数据", period.label());
            let msg = err_text.unwrap_or(&fallback);
            if render_chart_empty_or_retry(
                ui,
                plot_rect,
                show_loading,
                &loading_msg,
                msg,
                ui.make_persistent_id(("stock_kline_retry", id.canonical(), period.label())),
                pal,
                s,
            ) {
                out.commands
                    .push(StageCommand::RequestStockKlinePeriod(id.clone(), period));
            }
            return;
        }

        let n = bars.len();
        let owned_ma5;
        let owned_ma10;
        let (ma5, ma10): (&[Option<f64>], &[Option<f64>]) =
            match (precomputed_ma5, precomputed_ma10) {
                (Some(m5), Some(m10))
                    if precomputed_start == visible_start && m5.len() == n && m10.len() == n =>
                {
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
        let axis_gutter_w = compute_axis_gutter_w(ui, [y_max, y_mid, y_min], &axis_font, pal, s);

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
        paint_chart_frame_dividers(&painter, plot_rect, kline_rect, vol_rect, pal, s);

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
                let g =
                    painter.layout_no_wrap(format!("{price_val:.2}"), peak_font.clone(), peak_ink);
                let gw = g.size().x;
                let gh = g.size().y;

                // High peak prefers up-right (╱— 973.80); low trough prefers down-left (377.96 —╱)
                let prefer_right = is_high;
                let fits_right =
                    px + diag_x + horiz_x + gap_txt + gw + 1.5 * s <= kline_rect.right();
                let fits_left =
                    px - diag_x - horiz_x - gap_txt - gw - 1.5 * s >= kline_rect.left();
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
                    let knee_x = (px + dir * diag_x)
                        .clamp(kline_rect.left() + 1.0 * s, kline_rect.right() - 1.0 * s);
                    let end_x = (knee_x + dir * horiz_x)
                        .clamp(kline_rect.left() + 1.0 * s, kline_rect.right() - 1.0 * s);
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
            Pos2::new(
                date_rect.left(),
                date_rect.center().y - first_g.size().y * 0.5,
            ),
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
            let mid_x = (bar_x(mid_idx) - mid_g.size().x * 0.5).clamp(
                date_rect.left(),
                (date_rect.right() - mid_g.size().x).max(date_rect.left()),
            );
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
            let dot_col = pal.candle_color(bar.open, bar.close);
            paint_crosshair_and_focus_dot(&painter, kline_rect, vol_rect, cx, cy, dot_col, pal, s);

            let prev_close = if h_idx > 0 {
                Some(bars[h_idx - 1].close).filter(|p| p.is_finite() && *p > 0.0)
            } else if visible_start > 0 {
                Some(all_bars[visible_start - 1].close).filter(|p| p.is_finite() && *p > 0.0)
            } else {
                Some(bar.open).filter(|p| p.is_finite() && *p > 0.0)
            };
            let bar_pct = prev_close.map(|pc| (bar.close - pc) / pc * 100.0);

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

            let hp = paint_crosshair_hud_shell(&painter, hud_rect, pal, s);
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
    pub(super) fn render_stock_intraday_chart(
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
            let show_loading = is_loading || (intraday.is_none() && err_text.is_none());
            let msg = err_text.unwrap_or("暂无分时数据");
            if render_chart_empty_or_retry(
                ui,
                plot_rect,
                show_loading,
                "正在加载分时走势…",
                msg,
                ui.make_persistent_id(("stock_intraday_retry", id.canonical())),
                pal,
                s,
            ) {
                out.commands
                    .push(StageCommand::RequestStockIntraday(id.clone()));
            }
            return;
        }

        let n = points.len();
        // Symmetric Y range around pre_close with minimum 0.5% floor
        let pre_close = intraday
            .map(|series| series.pre_close)
            .filter(|p| p.is_finite() && *p > 0.0)
            .or_else(|| {
                quote
                    .and_then(|q| q.pre_close)
                    .filter(|p| p.is_finite() && *p > 0.0)
            })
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
        let axis_gutter_w =
            compute_axis_gutter_w(ui, [y_max, pre_close, y_min], &axis_font, pal, s);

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
        paint_chart_frame_dividers(&painter, plot_rect, price_rect, vol_rect, pal, s);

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
        paint_dashed_hline(
            &painter,
            price_rect.x_range(),
            y_mid,
            3.0 * s,
            2.4 * s,
            pre_stroke,
        );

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
                    let prev_price = if i == 0 {
                        pre_close
                    } else {
                        points[i - 1].price
                    };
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
            Pos2::new(
                time_rect.left(),
                time_rect.center().y - t_left.size().y * 0.5,
            ),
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
                Pos2::new(
                    price_rect.right() - tag_g.size().x - 2.0 * s,
                    price_rect.top() + 0.5 * s,
                ),
                tag_g,
                pal.axis_text,
            );
        }

        // 5. Interactive Dashed Crosshair & High-Contrast Floating Intraday Readout Pill
        if let Some(h_idx) = self.stock_state.hover_bar_index.filter(|&i| i < n) {
            let pt = &points[h_idx];
            let cx = point_x(h_idx);
            let cy = price_to_y(pt.price);

            let pt_pct = if pre_close > 0.0 && pt.price.is_finite() {
                Some((pt.price - pre_close) / pre_close * 100.0)
            } else {
                None
            };
            let dot_col = pal.trend_text(pt_pct);
            let hud_pct_col = pal.hud_trend_text(pt_pct);
            paint_crosshair_and_focus_dot(&painter, price_rect, vol_rect, cx, cy, dot_col, pal, s);

            let time_title = match intraday
                .map(|sr| sr.date.as_str())
                .filter(|d| !d.is_empty())
            {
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

            let hp = paint_crosshair_hud_shell(&painter, hud_rect, pal, s);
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
