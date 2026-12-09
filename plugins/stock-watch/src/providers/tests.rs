use super::http::{
    combine_dual_error, sanitize_user_error, ERR_NETWORK_OFFLINE, ERR_SERVICE_UNAVAILABLE,
    ERR_TIMEOUT, ERR_UNSUPPORTED_INTRADAY,
};
use super::tencent::format_tencent_time;
use super::*;
use crate::model::{
    AdjustMode, DailyBar, DataFreshness, Market, QuoteStatus, SecurityKind, VolumeUnit,
};
use std::sync::{Arc, Mutex};

struct TencentSample<'a> {
    code: &'a str,
    name: &'a str,
    price: &'a str,
    pre_close: &'a str,
    open: &'a str,
    vol: &'a str,
    time: &'a str,
    pct: &'a str,
    high: &'a str,
    low: &'a str,
    amount_wan: &'a str,
}

fn sample_tencent_line(s: TencentSample<'_>) -> String {
    let mut f = vec!["0"; 45];
    f[0] = "1";
    f[1] = s.name;
    f[2] = &s.code[2..];
    f[3] = s.price;
    f[4] = s.pre_close;
    f[5] = s.open;
    f[6] = s.vol;
    f[30] = s.time;
    f[32] = s.pct;
    f[33] = s.high;
    f[34] = s.low;
    f[37] = s.amount_wan;
    format!("v_{}=\"{}\";", s.code, f.join("~"))
}

struct SinaSample<'a> {
    code: &'a str,
    name: &'a str,
    open: &'a str,
    pre_close: &'a str,
    price: &'a str,
    high: &'a str,
    low: &'a str,
    vol: &'a str,
    amount: &'a str,
    date: &'a str,
    time: &'a str,
}

fn sample_sina_line(s: SinaSample<'_>) -> String {
    let mut f = vec!["0"; 33];
    f[0] = s.name;
    f[1] = s.open;
    f[2] = s.pre_close;
    f[3] = s.price;
    f[4] = s.high;
    f[5] = s.low;
    f[8] = s.vol;
    f[9] = s.amount;
    f[30] = s.date;
    f[31] = s.time;
    format!("var hq_str_{}=\"{}\";", s.code, f.join(","))
}

#[test]
fn tencent_gbk_parser_covers_indices_normal_suspended_flat_and_missing() {
    let text = [
        // 3 indices
        sample_tencent_line(TencentSample { code: "sh000001", name: "上证指数", price: "3367.99", pre_close: "3346.01", open: "3351.20", vol: "450000000", time: "20261126150000", pct: "0.66", high: "3372.10", low: "3345.00", amount_wan: "51234000" }),
        sample_tencent_line(TencentSample { code: "sz399001", name: "深证成指", price: "10820.50", pre_close: "10750.00", open: "10780.00", vol: "520000000", time: "20261126150000", pct: "0.66", high: "10850.00", low: "10740.00", amount_wan: "68000000" }),
        sample_tencent_line(TencentSample { code: "sz399006", name: "创业板指", price: "2250.10", pre_close: "2260.00", open: "2255.00", vol: "210000000", time: "20261126150000", pct: "-0.44", high: "2265.00", low: "2240.00", amount_wan: "31000000" }),
        // Normal stock
        sample_tencent_line(TencentSample { code: "sz000001", name: "平安银行", price: "11.55", pre_close: "11.40", open: "11.45", vol: "1234567", time: "20261126145500", pct: "1.32", high: "11.62", low: "11.38", amount_wan: "142000" }),
        // Flat 0.00% stock
        sample_tencent_line(TencentSample { code: "sh600519", name: "贵州茅台", price: "1550.00", pre_close: "1550.00", open: "1552.00", vol: "35000", time: "20261126145500", pct: "0.00", high: "1560.00", low: "1545.00", amount_wan: "542500" }),
        // Suspended stock (price=0, open=0, vol=0, pre_close>0)
        sample_tencent_line(TencentSample { code: "sz002594", name: "停牌测试", price: "0.00", pre_close: "280.50", open: "0.00", vol: "0", time: "20261126150000", pct: "0.00", high: "0.00", low: "0.00", amount_wan: "0" }),
        // Missing/empty quote
        "v_sz300750=\"\";".to_string(),
    ]
    .join("\n");

    let (gbk_bytes, _, _) = encoding_rs::GBK.encode(&text);
    let quotes = TencentProvider::parse_quotes_gbk(&gbk_bytes, 1_795_680_000, TradingSession::Afternoon);

    // 3 indices present with Index kind
    let sh = &quotes[&SecurityId::new(Market::Sh, "000001")];
    assert_eq!(sh.name, "上证指数");
    assert_eq!(sh.kind, SecurityKind::Index);
    assert_eq!(sh.price, Some(3367.99));
    assert_eq!(sh.market_time.as_deref(), Some("2026-11-26 15:00:00"));
    assert_eq!(sh.source, SOURCE_TENCENT);
    assert!(quotes.contains_key(&SecurityId::new(Market::Sz, "399001")));
    assert!(quotes.contains_key(&SecurityId::new(Market::Sz, "399006")));

    // Normal stock
    let pingan = &quotes[&SecurityId::new(Market::Sz, "000001")];
    assert_eq!(pingan.name, "平安银行");
    assert_eq!(pingan.kind, SecurityKind::Stock);
    assert_eq!(pingan.status, QuoteStatus::Normal);
    assert_eq!(pingan.amount_yuan, Some(1_420_000_000.0));

    // Flat 0.00%
    let moutai = &quotes[&SecurityId::new(Market::Sh, "600519")];
    assert_eq!(moutai.pct_change, Some(0.0));
    assert_eq!(moutai.status, QuoteStatus::Normal);

    // Suspended stock -> Suspended status with price = None, pre_close preserved
    let susp = &quotes[&SecurityId::new(Market::Sz, "002594")];
    assert_eq!(susp.status, QuoteStatus::Suspended);
    assert_eq!(susp.price, None);
    assert_eq!(susp.pre_close, Some(280.50));
    assert_eq!(susp.pct_change, None);
    assert!(susp.is_usable());

    // Missing quote omitted so fallback can fill it
    assert!(!quotes.contains_key(&SecurityId::new(Market::Sz, "300750")));
}

#[test]
fn sina_gbk_parser_handles_units_and_suspended_and_flat() {
    let text = [
        sample_sina_line(SinaSample { code: "sh000001", name: "上证指数", open: "3351.20", pre_close: "3346.01", price: "3367.99", high: "3372.10", low: "3345.00", vol: "450000000", amount: "512340000000", date: "2026-11-26", time: "15:00:00" }),
        sample_sina_line(SinaSample { code: "sz300750", name: "宁德时代", open: "240.00", pre_close: "240.00", price: "240.00", high: "245.00", low: "238.00", vol: "1500000", amount: "360000000", date: "2026-11-26", time: "15:00:00" }),
        sample_sina_line(SinaSample { code: "sz002594", name: "停牌测试", open: "0.000", pre_close: "280.500", price: "0.000", high: "0.000", low: "0.000", vol: "0", amount: "0", date: "2026-11-26", time: "15:00:00" }),
    ]
    .join("\n");

    let (gbk_bytes, _, _) = encoding_rs::GBK.encode(&text);
    let quotes = SinaProvider::parse_quotes_gbk(&gbk_bytes, 1_795_680_000, TradingSession::Closed);

    let sh = &quotes[&SecurityId::new(Market::Sh, "000001")];
    assert_eq!(sh.volume_lots, Some(450_000_000.0)); // sh000001 already lots
    assert_eq!(sh.status, QuoteStatus::Closed);
    assert_eq!(sh.source, SOURCE_SINA);
    assert_eq!(sh.market_time.as_deref(), Some("2026-11-26 15:00:00"));

    let catl = &quotes[&SecurityId::new(Market::Sz, "300750")];
    assert_eq!(catl.volume_lots, Some(15_000.0)); // shares / 100
    assert_eq!(catl.pct_change, Some(0.0));

    let susp = &quotes[&SecurityId::new(Market::Sz, "002594")];
    assert_eq!(susp.status, QuoteStatus::Suspended);
    assert_eq!(susp.price, None);
    assert_eq!(susp.pre_close, Some(280.5));
}

#[test]
fn tencent_kline_parser_respects_ochl_order_dedups_sorts_and_ipo_under_60() {
    // Notice Tencent order: [date, open, close, high, low, volume]
    let json = r#"{
        "code": 0,
        "data": {
            "sz000001": {
                "qfqday": [
                    ["2026-11-25", "11.20", "11.40", "11.50", "11.10", "980000"],
                    ["2026-11-24", "11.00", "11.20", "11.30", "10.90", "850000"],
                    ["2026-11-25", "11.21", "11.41", "11.52", "11.12", "990000"],
                    ["2026-11-26", "11.45", "11.55", "10.00", "11.38", "100000"]
                ]
            }
        }
    }"#;
    let id = SecurityId::new(Market::Sz, "000001");
    let series = TencentProvider::parse_daily_kline_json(json, &id, 1_795_680_000).unwrap();

    assert_eq!(series.adjust, AdjustMode::Forward);
    assert_eq!(series.source, SOURCE_TENCENT);
    // Invalid bar (2026-11-26 has high=10.00 < close=11.55) rejected; 2026-11-25 deduped; sorted ascending (<60 bars IPO ok)
    assert_eq!(series.bars.len(), 2);
    assert_eq!(series.bars[0].date, "2026-11-24");
    assert_eq!(series.bars[0].open, 11.00);
    assert_eq!(series.bars[0].close, 11.20);
    assert_eq!(series.bars[0].high, 11.30);
    assert_eq!(series.bars[0].low, 10.90);
    assert_eq!(series.bars[0].volume, Some(850_000.0));
    assert_eq!(series.bars[0].volume_unit, VolumeUnit::Lots);

    assert_eq!(series.bars[1].date, "2026-11-25");
    assert_eq!(series.bars[1].close, 11.41);
}

#[test]
fn sina_kline_parser_handles_stock_lots_and_index_mode() {
    let json = r#"[
        {"day":"2026-11-25","open":"10.00","high":"10.60","low":"9.80","close":"10.40","volume":"1234500"},
        {"day":"2026-11-26","open":"10.40","high":"10.80","low":"10.30","close":"10.75","volume":"2000000"}
    ]"#;
    let stock_id = SecurityId::new(Market::Sh, "600519");
    let stock = SinaProvider::parse_daily_kline_json(json, &stock_id, 100).unwrap();
    assert_eq!(stock.adjust, AdjustMode::Unadjusted);
    assert_eq!(stock.bars[0].volume, Some(12_345.0));
    assert_eq!(stock.bars[0].volume_unit, VolumeUnit::Lots);

    let idx_id = SecurityId::new(Market::Sh, "000001");
    let idx = SinaProvider::parse_daily_kline_json(json, &idx_id, 100).unwrap();
    assert_eq!(idx.adjust, AdjustMode::IndexDaily);
    assert_eq!(idx.bars[0].volume_unit, VolumeUnit::Unknown);
}

#[test]
fn smartbox_parser_unescapes_unicode_and_filters_sh_sz_a_shares_and_indices() {
    let body = r#"v_hint="sz~000001~\u5e73\u5b89\u94f6\u884c~payh~GP-A^sh~000001~\u4e0a\u8bc1\u6307\u6570~szzs~ZS^bj~430047~\u8bfa\u601d\u5170\u5fb7~nsld~GP-A^hk~00700~\u817e\u8baf\u63a7\u80a1~txkg~GP^sh~600519~\u8d35\u5dde\u8305\u53f0~gzmt~GP-A^sh~510300~300ETF~etf~ETF""#;
    let results = TencentProvider::parse_smartbox(body);
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].id, SecurityId::new(Market::Sz, "000001"));
    assert_eq!(results[0].name, "平安银行");
    assert_eq!(results[0].kind, SecurityKind::Stock);
    assert_eq!(results[1].id, SecurityId::new(Market::Sh, "000001"));
    assert_eq!(results[1].name, "上证指数");
    assert_eq!(results[1].kind, SecurityKind::Index);
    assert_eq!(results[2].id, SecurityId::new(Market::Sh, "600519"));
    assert_eq!(results[2].name, "贵州茅台");
}

struct MockProvider {
    source: &'static str,
    quotes: HashMap<SecurityId, QuoteSnapshot>,
    requested_ids: Mutex<Vec<Vec<SecurityId>>>,
}

impl QuoteProvider for MockProvider {
    fn name(&self) -> &'static str {
        self.source
    }

    fn fetch_quotes(
        &self,
        ids: &[SecurityId],
        _now_unix: i64,
        _session: TradingSession,
    ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
        self.requested_ids.lock().unwrap().push(ids.to_vec());
        let mut out = HashMap::new();
        for id in ids {
            if let Some(q) = self.quotes.get(id) {
                out.insert(id.clone(), q.clone());
            }
        }
        Ok(out)
    }

    fn fetch_daily_kline(
        &self,
        id: &SecurityId,
        _count: usize,
        _now_unix: i64,
    ) -> Result<KlineSeries, String> {
        Err(format!("no kline for {}", id.canonical()))
    }

    fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
        Ok(Vec::new())
    }
}

fn make_quote(id: SecurityId, name: &str, price: f64, source: &str) -> QuoteSnapshot {
    QuoteSnapshot {
        kind: id.inferred_kind(),
        id,
        name: name.to_string(),
        price: Some(price),
        pre_close: Some(price),
        open: Some(price),
        high: Some(price),
        low: Some(price),
        pct_change: Some(0.0),
        volume_lots: Some(1000.0),
        amount_yuan: Some(1_000_000.0),
        market_time: Some("2026-11-26 14:30:00".into()),
        fetched_at_unix: 1000,
        source: source.to_string(),
        delayed: false,
        session: TradingSession::Afternoon,
        freshness: DataFreshness::Live,
        status: QuoteStatus::Normal,
        error: None,
    }
}

#[test]
fn per_security_fallback_only_queries_missing_id_and_preserves_sources() {
    let id1 = SecurityId::new(Market::Sh, "000001");
    let id2 = SecurityId::new(Market::Sz, "399001");
    let id3 = SecurityId::new(Market::Sz, "399006");

    let mut primary_quotes = HashMap::new();
    primary_quotes.insert(id1.clone(), make_quote(id1.clone(), "上证指数", 3367.99, SOURCE_TENCENT));
    primary_quotes.insert(id2.clone(), make_quote(id2.clone(), "深证成指", 10820.5, SOURCE_TENCENT));

    let mut fallback_quotes = HashMap::new();
    fallback_quotes.insert(id3.clone(), make_quote(id3.clone(), "创业板指", 2250.1, SOURCE_SINA));

    let primary = Arc::new(MockProvider {
        source: SOURCE_TENCENT,
        quotes: primary_quotes,
        requested_ids: Mutex::new(Vec::new()),
    });
    let fallback = Arc::new(MockProvider {
        source: SOURCE_SINA,
        quotes: fallback_quotes,
        requested_ids: Mutex::new(Vec::new()),
    });

    let agg = DualSourceAggregator::new(primary.clone(), fallback.clone());
    let (merged, err) = agg.fetch_quotes_merged(
        &[id1.clone(), id2.clone(), id3.clone()],
        1000,
        TradingSession::Afternoon,
    );

    assert!(err.is_none());
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[&id1].source, SOURCE_TENCENT);
    assert_eq!(merged[&id2].source, SOURCE_TENCENT);
    assert_eq!(merged[&id3].source, SOURCE_SINA);

    // Fallback was ONLY queried for the 1 missing security!
    let fb_calls = fallback.requested_ids.lock().unwrap();
    assert_eq!(fb_calls.len(), 1);
    assert_eq!(fb_calls[0], vec![id3]);
}

#[test]
fn intraday_merge_and_ex_dividend_detection_work_safely() {
    let id = SecurityId::new(Market::Sh, "600519");
    let mut series = KlineSeries {
        id: id.clone(),
        adjust: AdjustMode::Forward,
        source: SOURCE_TENCENT.to_string(),
        fetched_at_unix: 100,
        bars: vec![DailyBar {
            date: "2026-11-25".into(),
            open: 1540.0,
            high: 1560.0,
            low: 1535.0,
            close: 1550.0,
            volume: Some(30_000.0),
            volume_unit: VolumeUnit::Lots,
            is_intraday_partial: false,
        }],
        request_gen: 1,
        error: None,
    };

    // Matching intraday normal quote -> appended as partial bar
    let mut q = make_quote(id.clone(), "贵州茅台", 1565.0, SOURCE_TENCENT);
    q.pre_close = Some(1550.0);
    q.open = Some(1552.0);
    q.high = Some(1570.0);
    q.low = Some(1548.0);
    assert!(merge_intraday_bar(&mut series, &q));
    assert_eq!(series.bars.len(), 2);
    assert!(series.bars[1].is_intraday_partial);
    assert_eq!(series.bars[1].date, "2026-11-26");

    // Different source -> refused
    let mut other_src = q.clone();
    other_src.source = SOURCE_SINA.to_string();
    assert!(!merge_intraday_bar(&mut series, &other_src));

    // Ex-dividend discontinuity (e.g. 10-for-10 split halves pre_close to 775) -> refused!
    let mut ex_div = q.clone();
    ex_div.pre_close = Some(775.0);
    ex_div.open = Some(780.0);
    ex_div.high = Some(790.0);
    ex_div.low = Some(770.0);
    ex_div.price = Some(785.0);
    assert!(!merge_intraday_bar(&mut series, &ex_div));

    // Full-window ex-dividend revision detection
    let fresh_ex_div = KlineSeries {
        id,
        adjust: AdjustMode::Forward,
        source: SOURCE_TENCENT.to_string(),
        fetched_at_unix: 200,
        bars: vec![DailyBar {
            date: "2026-11-25".into(),
            open: 770.0,
            high: 780.0,
            low: 767.5,
            close: 775.0,
            volume: Some(60_000.0),
            volume_unit: VolumeUnit::Lots,
            is_intraday_partial: false,
        }],
        request_gen: 2,
        error: None,
    };
    assert!(detect_ex_dividend_revision(&series, &fresh_ex_div));
}

#[test]
fn kline_fallback_uses_secondary_when_primary_fails() {
    struct KlineFallbackMock;
    impl QuoteProvider for KlineFallbackMock {
        fn name(&self) -> &'static str {
            SOURCE_SINA
        }
        fn fetch_quotes(
            &self,
            _ids: &[SecurityId],
            _now_unix: i64,
            _session: TradingSession,
        ) -> Result<HashMap<SecurityId, QuoteSnapshot>, String> {
            Ok(HashMap::new())
        }
        fn fetch_daily_kline(
            &self,
            id: &SecurityId,
            _count: usize,
            now_unix: i64,
        ) -> Result<KlineSeries, String> {
            Ok(KlineSeries {
                id: id.clone(),
                adjust: AdjustMode::Unadjusted,
                source: SOURCE_SINA.to_string(),
                fetched_at_unix: now_unix,
                bars: vec![DailyBar {
                    date: "2026-11-26".into(),
                    open: 10.0,
                    high: 10.5,
                    low: 9.8,
                    close: 10.2,
                    volume: Some(12_000.0),
                    volume_unit: VolumeUnit::Lots,
                    is_intraday_partial: false,
                }],
                request_gen: 0,
                error: None,
            })
        }
        fn search_securities(&self, _query: &str) -> Result<Vec<SearchCandidate>, String> {
            Ok(Vec::new())
        }
    }

    let primary = Arc::new(MockProvider {
        source: SOURCE_TENCENT,
        quotes: HashMap::new(),
        requested_ids: Mutex::new(Vec::new()),
    });
    let agg = DualSourceAggregator::new(primary, Arc::new(KlineFallbackMock));
    let id = SecurityId::new(Market::Sz, "000001");
    let series = agg.fetch_kline_with_fallback(&id, 60, 1234).unwrap();
    assert_eq!(series.source, SOURCE_SINA);
    assert_eq!(series.adjust, AdjustMode::Unadjusted);
    assert_eq!(series.bars.len(), 1);
}

#[test]
fn tencent_period_kline_parser_handles_qfqweek_and_qfqmonth() {
    let stock_id = SecurityId::new(Market::Sz, "000001");

    let week_json = r#"{
        "code": 0,
        "data": {
            "sz000001": {
                "qfqweek": [
                    ["2026-11-13", "11.00", "11.30", "11.45", "10.90", "4500000"],
                    ["2026-11-20", "11.30", "11.55", "11.70", "11.20", "5100000"]
                ]
            }
        }
    }"#;
    let week = TencentProvider::parse_period_kline_json(
        &stock_id,
        KlinePeriod::Week,
        week_json,
        1_795_680_000,
    )
    .unwrap();
    assert_eq!(week.adjust, AdjustMode::Forward);
    assert_eq!(week.bars.len(), 2);
    assert_eq!(week.bars[0].date, "2026-11-13");
    assert_eq!(week.bars[0].close, 11.30);
    assert_eq!(week.bars[1].date, "2026-11-20");
    assert_eq!(week.bars[1].high, 11.70);

    let month_json = r#"{
        "code": 0,
        "data": {
            "sz000001": {
                "qfqmonth": [
                    ["2026-10-30", "10.50", "11.10", "11.40", "10.30", "18000000"],
                    ["2026-11-26", "11.10", "11.55", "11.80", "10.95", "16500000"]
                ]
            }
        }
    }"#;
    let month = TencentProvider::parse_period_kline_json(
        &stock_id,
        KlinePeriod::Month,
        month_json,
        1_795_680_000,
    )
    .unwrap();
    assert_eq!(month.adjust, AdjustMode::Forward);
    assert_eq!(month.bars.len(), 2);
    assert_eq!(month.bars[0].date, "2026-10-30");
    assert_eq!(month.bars[1].close, 11.55);

    // Unadjusted fallback key ("month")
    let raw_month_json = r#"{
        "code": 0,
        "data": {
            "sz000001": {
                "month": [
                    ["2026-11-26", "11.10", "11.55", "11.80", "10.95", "16500000"]
                ]
            }
        }
    }"#;
    let raw_month = TencentProvider::parse_period_kline_json(
        &stock_id,
        KlinePeriod::Month,
        raw_month_json,
        1_795_680_000,
    )
    .unwrap();
    assert_eq!(raw_month.adjust, AdjustMode::Unadjusted);
    assert_eq!(raw_month.bars.len(), 1);
}

#[test]
fn tencent_intraday_parser_handles_267_points_vwap_vol_delta_and_pre_close() {
    let id = SecurityId::new(Market::Sz, "000001");
    // Build 267 minute entries simulating a full Tencent minute payload
    let mut lines = Vec::with_capacity(267);
    let mut cum_vol = 0.0_f64;
    let mut cum_amt = 0.0_f64;
    for i in 0..267usize {
        let total_mins = 9 * 60 + 30 + i;
        let hh = total_mins / 60;
        let mm = total_mins % 60;
        let price = 11.40 + (i as f64) * 0.001;
        let delta_lots = 100.0 + (i as f64);
        cum_vol += delta_lots;
        cum_amt += delta_lots * 100.0 * price;
        lines.push(format!(
            "\"{hh:02}{mm:02} {price:.3} {cum_vol:.0} {cum_amt:.2}\""
        ));
    }

    let json = format!(
        r#"{{
            "code": 0,
            "data": {{
                "sz000001": {{
                    "data": {{
                        "data": [{}],
                        "date": "20261126"
                    }},
                    "qt": {{
                        "sz000001": ["1", "平安银行", "000001", "11.666", "11.40", "11.42"]
                    }}
                }}
            }}
        }}"#,
        lines.join(",")
    );

    let series = TencentProvider::parse_intraday_json(&id, &json, 1_795_680_000).unwrap();
    assert_eq!(series.id, id);
    assert_eq!(series.date, "2026-11-26");
    assert_eq!(series.pre_close, 11.40);
    assert_eq!(series.source, SOURCE_TENCENT);
    assert_eq!(series.points.len(), 267);

    // First point: 09:30, vol_delta_lots == 100, VWAP == 11.40
    assert_eq!(series.points[0].time_hm, "09:30");
    assert!((series.points[0].price - 11.40).abs() < 1e-6);
    assert!((series.points[0].vol_delta_lots - 100.0).abs() < 1e-6);
    assert!((series.points[0].avg_price.unwrap() - 11.40).abs() < 1e-4);

    // Second point: 09:31, vol_delta_lots == 101, VWAP between 11.40 and 11.401
    assert_eq!(series.points[1].time_hm, "09:31");
    assert!((series.points[1].vol_delta_lots - 101.0).abs() < 1e-6);
    let expected_vwap_1 = (100.0 * 11.40 + 101.0 * 11.401) / 201.0;
    assert!((series.points[1].avg_price.unwrap() - expected_vwap_1).abs() < 1e-4);

    // Last point: 267th point vol_delta_lots == 366
    assert!((series.points[266].vol_delta_lots - 366.0).abs() < 1e-6);
    assert!(series.points[266].avg_price.unwrap() > 11.40);
    assert!(series.points[266].avg_price.unwrap() < series.points[266].price);

    // Index out-of-bounds VWAP falls back to running price average, and missing qt falls back to first price
    let idx_id = SecurityId::new(Market::Sh, "000001");
    let idx_json = r#"{
        "code": 0,
        "data": {
            "sh000001": {
                "data": {
                    "data": [
                        "0930 3350.00 1000 5000000000.00",
                        "0931 3370.00 2200 11000000000.00"
                    ],
                    "date": "20261126"
                }
            }
        }
    }"#;
    let idx_series =
        TencentProvider::parse_intraday_json(&idx_id, idx_json, 1_795_680_000).unwrap();
    assert_eq!(idx_series.pre_close, 3350.00);
    assert!((idx_series.points[0].avg_price.unwrap() - 3350.00).abs() < 1e-6);
    assert!((idx_series.points[1].avg_price.unwrap() - 3360.00).abs() < 1e-6);
    assert!((idx_series.points[1].vol_delta_lots - 1200.0).abs() < 1e-6);
}

#[test]
fn malformed_utf8_and_truncated_non_ascii_inputs_never_panic() {
    // Malformed \u escapes with multi-byte CJK chars (would panic on raw byte slicing)
    assert_eq!(unescape_unicode_js(r"\u中文"), r"\u中文");
    assert_eq!(unescape_unicode_js(r"\uD83D\u中文"), r"\uD83D\u中文");
    assert_eq!(unescape_unicode_js(r"测试\u12"), r"测试\u12");
    assert_eq!(unescape_unicode_js(r"\u5e73\u安"), r"平\u安");

    // Truncated / non-ASCII date strings in format_tencent_time
    assert_eq!(format_tencent_time("2026年11月26日 15时00分00秒"), None);
    assert_eq!(format_tencent_time("2026-11-26 中文时间测试"), None);
    assert_eq!(format_tencent_time("中文日期字符串超过十九字节测试"), None);

    // Non-ASCII day in Sina daily kline JSON
    let id = SecurityId::new(Market::Sh, "600519");
    let malformed_sina = r#"[
        {"day":"2026年11月26日","open":"10.00","high":"10.60","low":"9.80","close":"10.40","volume":"1234500"},
        {"day":"2026-11-26","open":"10.40","high":"10.80","low":"10.30","close":"10.75","volume":"2000000"}
    ]"#;
    let parsed = SinaProvider::parse_daily_kline_json(malformed_sina, &id, 100).unwrap();
    assert_eq!(parsed.bars.len(), 1);
    assert_eq!(parsed.bars[0].date, "2026-11-26");

    // Non-ASCII market_time in merge_intraday_bar
    let mut series = parsed;
    series.source = SOURCE_TENCENT.to_string();
    let mut quote = make_quote(id, "贵州茅台", 10.80, SOURCE_TENCENT);
    quote.market_time = Some("2026年11月27日".to_string());
    assert!(!merge_intraday_bar(&mut series, &quote));
}

#[test]
fn offline_and_transport_errors_are_mapped_to_friendly_chinese() {
    let dns_err = sanitize_user_error(
        "transport error: https://web.ifzq.gtimg.cn/appstock/app/fqkline/get: Dns Failed: no such host",
    );
    assert_eq!(dns_err, ERR_NETWORK_OFFLINE);
    assert!(!dns_err.contains("https://"));
    assert!(!dns_err.contains("Dns"));

    let timeout_err = sanitize_user_error("transport error: https://qt.gtimg.cn/q=sh000001: Io Error: timed out");
    assert_eq!(timeout_err, ERR_TIMEOUT);

    let generic_err = sanitize_user_error("HTTP status 502");
    assert_eq!(generic_err, ERR_SERVICE_UNAVAILABLE);

    let combined = combine_dual_error(ERR_NETWORK_OFFLINE, ERR_UNSUPPORTED_INTRADAY);
    assert_eq!(combined, ERR_NETWORK_OFFLINE);
}
