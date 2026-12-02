use super::palette_fmt::{
    compute_crosshair_hud_rect, compute_daily_pnl_summary, format_market_value,
    format_price_with_commas, format_shares_label, format_signed_money, format_spaced_code,
    opaque_rgb, StockPalette,
};
use super::widgets::holding_save_button_colors;
use super::*;
use crate::assist::stock_watch::{
    AdjustMode, DailyBar, DataFreshness, IntradayPoint, IntradaySeries, KlinePeriod, KlineSeries,
    Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind, StockColorScheme, StockHolding,
    StockStateSnapshot, TradingSession, VolumeUnit,
};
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
