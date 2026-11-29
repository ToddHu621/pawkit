//! Core domain models, security identifiers, configuration and snapshots for `stock-watch`.

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;

/// Supported stock exchanges for v1 (Shanghai & Shenzhen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Market {
    Sh,
    Sz,
}

impl Market {
    pub const fn prefix(self) -> &'static str {
        match self {
            Market::Sh => "sh",
            Market::Sz => "sz",
        }
    }

    pub const fn exchange_label(self) -> &'static str {
        match self {
            Market::Sh => "沪",
            Market::Sz => "深",
        }
    }

    /// Parses exchange prefix strictly limited to SH/SZ in v1.
    pub fn from_prefix(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sh" | "sse" => Some(Market::Sh),
            "sz" | "szse" => Some(Market::Sz),
            _ => None,
        }
    }
}

/// Security classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityKind {
    Index,
    Stock,
}

impl SecurityKind {
    pub const fn label(self) -> &'static str {
        match self {
            SecurityKind::Index => "指数",
            SecurityKind::Stock => "A股",
        }
    }
}

/// Stable composite security identifier preserving 6-digit leading zeros.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecurityId {
    pub market: Market,
    pub code: String,
}

/// Default three headline indices shown at the top of the stock panel.
pub const DEFAULT_INDICES: [(Market, &str, &str); 3] = [
    (Market::Sh, "000001", "上证指数"),
    (Market::Sz, "399001", "深证成指"),
    (Market::Sz, "399006", "创业板指"),
];

pub fn default_index_ids() -> Vec<SecurityId> {
    DEFAULT_INDICES
        .iter()
        .map(|(market, code, _)| SecurityId::new(*market, *code))
        .collect()
}

pub fn default_indices() -> Vec<(SecurityId, &'static str)> {
    DEFAULT_INDICES
        .iter()
        .map(|(market, code, name)| (SecurityId::new(*market, *code), *name))
        .collect()
}

impl SecurityId {
    pub fn new(market: Market, code: impl Into<String>) -> Self {
        Self {
            market,
            code: code.into(),
        }
    }

    /// Canonical lowercase representation, e.g. `"sh000001"` or `"sz000001"`.
    pub fn canonical(&self) -> String {
        format!("{}{}", self.market.prefix(), self.code)
    }

    /// Dotted display representation, e.g. `"600519.SH"`.
    pub fn dotted_code(&self) -> String {
        format!("{}.{}", self.code, self.market.prefix().to_ascii_uppercase())
    }

    pub fn is_valid_code(code: &str) -> bool {
        code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
    }

    pub fn known_index_name(&self) -> Option<&'static str> {
        DEFAULT_INDICES
            .iter()
            .find(|(m, c, _)| *m == self.market && *c == self.code)
            .map(|(_, _, name)| *name)
    }

    pub fn known_name_hint(&self) -> Option<&'static str> {
        if let Some(idx) = self.known_index_name() {
            return Some(idx);
        }
        if self.market == Market::Sz && self.code == "000001" {
            return Some("平安银行");
        }
        None
    }

    pub fn inferred_kind(&self) -> SecurityKind {
        if self.known_index_name().is_some() {
            return SecurityKind::Index;
        }
        match self.market {
            Market::Sh if self.code.starts_with("000") => SecurityKind::Index,
            Market::Sz if self.code.starts_with("399") => SecurityKind::Index,
            _ => SecurityKind::Stock,
        }
    }

    /// Parses explicitly prefixed/suffixed SH/SZ security codes such as:
    /// `sh600519`, `SH600519`, `600519.SH`, `sz000001`, `000001.SZ`, `sh.000001`.
    /// Strictly rejects non-SH/SZ markets (e.g. `bj`, `hk`, `us`) in v1.
    pub fn parse_prefixed(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        // Suffix forms: 600519.SH, 000001.sz, 600519.SSE, 000001.SZSE
        if let Some((left, right)) = trimmed.split_once('.') {
            if Self::is_valid_code(left) {
                let market = Market::from_prefix(right)?;
                return Some(Self::new(market, left));
            }
            if Self::is_valid_code(right) {
                let market = Market::from_prefix(left)?;
                return Some(Self::new(market, right));
            }
            return None;
        }

        // Separator forms: sh_600519, sh:600519, sh-600519
        for sep in ['_', ':', '-'] {
            if let Some((left, right)) = trimmed.split_once(sep) {
                if Self::is_valid_code(right) {
                    let market = Market::from_prefix(left)?;
                    return Some(Self::new(market, right));
                }
                if Self::is_valid_code(left) {
                    let market = Market::from_prefix(right)?;
                    return Some(Self::new(market, left));
                }
                return None;
            }
        }

        // Compact prefix forms: sh600519, SH000001, sse600519, szse000001
        let lower = trimmed.to_ascii_lowercase();
        for (pfx, market) in [
            ("szse", Market::Sz),
            ("sse", Market::Sh),
            ("sh", Market::Sh),
            ("sz", Market::Sz),
        ] {
            if let Some(rest) = lower.strip_prefix(pfx) {
                if Self::is_valid_code(rest) {
                    return Some(Self::new(market, rest));
                }
                return None;
            }
        }

        None
    }

    /// Resolves either a prefixed code or a bare 6-digit code into candidate securities.
    /// Ambiguous bare `"000001"` returns both `sz000001` (平安银行) and `sh000001` (上证指数).
    pub fn resolve_bare_or_prefixed(raw: &str) -> Vec<(SecurityId, Option<&'static str>, SecurityKind)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

        if let Some(id) = Self::parse_prefixed(trimmed) {
            let hint = id.known_name_hint();
            let kind = id.inferred_kind();
            return vec![(id, hint, kind)];
        }

        if !Self::is_valid_code(trimmed) {
            return Vec::new();
        }

        match trimmed {
            "000001" => vec![
                (
                    SecurityId::new(Market::Sz, "000001"),
                    Some("平安银行"),
                    SecurityKind::Stock,
                ),
                (
                    SecurityId::new(Market::Sh, "000001"),
                    Some("上证指数"),
                    SecurityKind::Index,
                ),
            ],
            "399001" => vec![(
                SecurityId::new(Market::Sz, "399001"),
                Some("深证成指"),
                SecurityKind::Index,
            )],
            "399006" => vec![(
                SecurityId::new(Market::Sz, "399006"),
                Some("创业板指"),
                SecurityKind::Index,
            )],
            code if code.starts_with('6') => {
                vec![(SecurityId::new(Market::Sh, code), None, SecurityKind::Stock)]
            }
            code if code.starts_with('0') || code.starts_with('3') => {
                vec![(SecurityId::new(Market::Sz, code), None, SecurityKind::Stock)]
            }
            _ => Vec::new(),
        }
    }

    /// Parses a multi-line or delimiter-separated batch paste of codes.
    pub fn parse_batch_paste(text: &str, existing: &[SecurityId]) -> Vec<BatchPasteEntry> {
        let mut entries = Vec::new();
        let mut seen: HashSet<SecurityId> = HashSet::new();

        for raw in text.split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；' | '、')
        }) {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }

            let candidates = Self::resolve_bare_or_prefixed(token);
            match candidates.len() {
                0 => {
                    let lower = token.to_ascii_lowercase();
                    let reason = if lower.starts_with("bj")
                        || lower.ends_with(".bj")
                        || lower.starts_with("hk")
                        || lower.ends_with(".hk")
                        || lower.starts_with("us")
                        || lower.ends_with(".us")
                        || (Self::is_valid_code(token)
                            && (token.starts_with('4')
                                || token.starts_with('8')
                                || token.starts_with('9')))
                    {
                        "首版仅支持沪深 A 股与三大指数".to_string()
                    } else {
                        "无法识别的证券代码".to_string()
                    };
                    entries.push(BatchPasteEntry::Invalid {
                        raw: token.to_string(),
                        reason,
                    });
                }
                1 => {
                    let (id, name_hint, kind) = candidates.into_iter().next().unwrap();
                    if !seen.insert(id.clone()) {
                        entries.push(BatchPasteEntry::Duplicate { id });
                    } else {
                        let already_added = existing.contains(&id);
                        entries.push(BatchPasteEntry::Valid {
                            id,
                            name_hint: name_hint.map(str::to_string),
                            kind,
                            already_added,
                        });
                    }
                }
                _ => {
                    entries.push(BatchPasteEntry::Ambiguous {
                        raw: token.to_string(),
                        candidates: candidates
                            .into_iter()
                            .map(|(id, hint, kind)| (id, hint.map(str::to_string), kind))
                            .collect(),
                    });
                }
            }
        }

        entries
    }
}

impl fmt::Display for SecurityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.market.prefix(), self.code)
    }
}

impl FromStr for SecurityId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_prefixed(s).ok_or_else(|| format!("invalid security id: {s}"))
    }
}

impl Serialize for SecurityId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical())
    }
}

impl<'de> Deserialize<'de> for SecurityId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SecurityIdVisitor;

        impl<'de> Visitor<'de> for SecurityIdVisitor {
            type Value = SecurityId;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a canonical security id string like \"sh000001\" or an object {market, code}")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                SecurityId::parse_prefixed(v)
                    .ok_or_else(|| E::custom(format!("invalid security id: {v}")))
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut market: Option<Market> = None;
                let mut code: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "market" => market = Some(map.next_value()?),
                        "code" => code = Some(map.next_value()?),
                        _ => {
                            let _: de::IgnoredAny = map.next_value()?;
                        }
                    }
                }
                let market = market.ok_or_else(|| de::Error::missing_field("market"))?;
                let code = code.ok_or_else(|| de::Error::missing_field("code"))?;
                if !SecurityId::is_valid_code(&code) {
                    return Err(de::Error::custom(format!("invalid 6-digit code: {code}")));
                }
                Ok(SecurityId::new(market, code))
            }
        }

        deserializer.deserialize_any(SecurityIdVisitor)
    }
}

/// Parsed preview row for batch code paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchPasteEntry {
    Valid {
        id: SecurityId,
        name_hint: Option<String>,
        kind: SecurityKind,
        already_added: bool,
    },
    Ambiguous {
        raw: String,
        candidates: Vec<(SecurityId, Option<String>, SecurityKind)>,
    },
    Duplicate {
        id: SecurityId,
    },
    Invalid {
        raw: String,
        reason: String,
    },
}

/// Up/down color convention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StockColorScheme {
    #[default]
    RedUpGreenDown,
    GreenUpRedDown,
}

/// User-recorded A-share holding position for「我的持仓」and「当日收益」.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockHolding {
    pub id: SecurityId,
    /// Number of held shares (股数, e.g. 100.0, 500.0).
    pub shares: f64,
    /// Average cost basis per share (成本价, 元).
    pub cost_price: f64,
}

impl Default for StockHolding {
    fn default() -> Self {
        Self {
            id: SecurityId::new(Market::Sh, "000001"),
            shares: 0.0,
            cost_price: 0.0,
        }
    }
}

impl StockHolding {
    /// Returns whether this holding has finite positive shares and finite non-negative cost price.
    pub fn is_valid(&self) -> bool {
        self.shares.is_finite()
            && self.shares > 0.0
            && self.cost_price.is_finite()
            && self.cost_price >= 0.0
    }

    /// Clamps non-finite or negative numeric fields into safe values.
    pub fn sanitize(&mut self) {
        if !self.shares.is_finite() || self.shares < 0.0 {
            self.shares = 0.0;
        }
        if !self.cost_price.is_finite() || self.cost_price < 0.0 {
            self.cost_price = 0.0;
        }
    }
}

/// Persisted user configuration for the stock-watch plugin.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StockWatchConfig {
    pub enabled: bool,
    pub watchlist: Vec<SecurityId>,
    #[serde(default)]
    pub holdings: Vec<StockHolding>,
    pub pinned: Option<SecurityId>,
    pub color_scheme: StockColorScheme,
}

impl StockWatchConfig {
    /// Adds a security to the end of `watchlist` if not already present.
    pub fn add_security(&mut self, id: SecurityId) -> bool {
        if self.watchlist.contains(&id) {
            return false;
        }
        self.watchlist.push(id);
        true
    }

    /// Removes a security from `watchlist`. Clears `pinned` if it matched the removed security.
    pub fn remove_security(&mut self, id: &SecurityId) -> bool {
        let before = self.watchlist.len();
        self.watchlist.retain(|item| item != id);
        let removed = self.watchlist.len() != before;
        if self.pinned.as_ref() == Some(id) {
            self.pinned = None;
        }
        removed
    }

    /// Moves a security up by one slot in `watchlist`.
    pub fn move_up(&mut self, id: &SecurityId) -> bool {
        let Some(idx) = self.watchlist.iter().position(|item| item == id) else {
            return false;
        };
        if idx == 0 {
            return false;
        }
        self.watchlist.swap(idx - 1, idx);
        true
    }

    /// Moves a security down by one slot in `watchlist`.
    pub fn move_down(&mut self, id: &SecurityId) -> bool {
        let Some(idx) = self.watchlist.iter().position(|item| item == id) else {
            return false;
        };
        if idx + 1 >= self.watchlist.len() {
            return false;
        }
        self.watchlist.swap(idx, idx + 1);
        true
    }

    /// Sets or clears the security pinned to the collapsed capsule.
    pub fn set_pinned(&mut self, id: Option<SecurityId>) {
        self.pinned = id;
    }

    /// Inserts or updates a user holding position for `holding.id`.
    /// Rejects non-finite values, `shares <= 0.0`, or `cost_price < 0.0`.
    pub fn upsert_holding(&mut self, holding: StockHolding) -> bool {
        if !holding.is_valid() {
            return false;
        }
        if let Some(existing) = self.holdings.iter_mut().find(|h| h.id == holding.id) {
            existing.shares = holding.shares;
            existing.cost_price = holding.cost_price;
            return true;
        }
        self.holdings.push(holding);
        true
    }

    /// Removes the holding entry matching `id`, returning whether anything was removed.
    pub fn remove_holding(&mut self, id: &SecurityId) -> bool {
        let before = self.holdings.len();
        self.holdings.retain(|h| &h.id != id);
        self.holdings.len() != before
    }

    /// Returns the recorded holding for `id`, if any.
    pub fn holding_for(&self, id: &SecurityId) -> Option<&StockHolding> {
        self.holdings.iter().find(|h| &h.id == id)
    }

    /// Returns the deduplicated union of `watchlist` and `holdings` security IDs (preserving order).
    pub fn all_user_ids(&self) -> Vec<SecurityId> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for id in &self.watchlist {
            if seen.insert(id.clone()) {
                out.push(id.clone());
            }
        }
        for holding in &self.holdings {
            if seen.insert(holding.id.clone()) {
                out.push(holding.id.clone());
            }
        }
        out
    }

    /// Returns the deduplicated list of security IDs that need quotes given current visibility.
    pub fn tracked_ids(&self, panel_visible: bool, capsule_visible: bool) -> Vec<SecurityId> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut push_unique = |id: SecurityId| {
            if seen.insert(id.clone()) {
                out.push(id);
            }
        };

        if panel_visible {
            for id in default_index_ids() {
                push_unique(id);
            }
            for id in &self.watchlist {
                push_unique(id.clone());
            }
            for holding in &self.holdings {
                push_unique(holding.id.clone());
            }
            if let Some(pinned) = &self.pinned {
                push_unique(pinned.clone());
            }
        } else if capsule_visible {
            if let Some(pinned) = &self.pinned {
                push_unique(pinned.clone());
            }
        }

        out
    }
}

/// China A-share trading session classification (Asia/Shanghai).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradingSession {
    PreMarket,
    Morning,
    MiddayBreak,
    Afternoon,
    Closed,
    Weekend,
    Holiday,
    #[default]
    Unknown,
}

impl TradingSession {
    pub const fn is_trading(self) -> bool {
        matches!(
            self,
            TradingSession::PreMarket | TradingSession::Morning | TradingSession::Afternoon
        )
    }

    pub const fn is_intraday_bar_active(self) -> bool {
        matches!(
            self,
            TradingSession::Morning | TradingSession::MiddayBreak | TradingSession::Afternoon
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            TradingSession::PreMarket => "盘前",
            TradingSession::Morning => "交易中",
            TradingSession::MiddayBreak => "午间休市",
            TradingSession::Afternoon => "交易中",
            TradingSession::Closed => "已收盘",
            TradingSession::Weekend => "周末休市",
            TradingSession::Holiday => "节假日休市",
            TradingSession::Unknown => "时段未知",
        }
    }
}

/// Freshness state of a quote snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataFreshness {
    Live,
    #[default]
    Cached,
    Stale,
    Error,
}

impl DataFreshness {
    pub const fn label(self) -> &'static str {
        match self {
            DataFreshness::Live => "实时",
            DataFreshness::Cached => "缓存",
            DataFreshness::Stale => "待更新",
            DataFreshness::Error => "异常",
        }
    }
}

/// Per-security quote status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuoteStatus {
    Normal,
    Closed,
    Suspended,
    #[default]
    NoData,
    Failed,
    AuthInvalid,
}

impl QuoteStatus {
    pub const fn label(self) -> &'static str {
        match self {
            QuoteStatus::Normal => "正常",
            QuoteStatus::Closed => "休市",
            QuoteStatus::Suspended => "停牌",
            QuoteStatus::NoData => "无数据",
            QuoteStatus::Failed => "获取失败",
            QuoteStatus::AuthInvalid => "授权失效",
        }
    }
}

/// Single security real-time / last-known quote snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuoteSnapshot {
    pub id: SecurityId,
    pub name: String,
    pub kind: SecurityKind,
    pub price: Option<f64>,
    pub pre_close: Option<f64>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// Percentage change, e.g. `1.25` represents `+1.25%`. `0.00` is valid for flat.
    pub pct_change: Option<f64>,
    pub volume_lots: Option<f64>,
    pub amount_yuan: Option<f64>,
    /// Real provider market timestamp, e.g. `"2026-11-26 15:00:00"`.
    pub market_time: Option<String>,
    pub fetched_at_unix: i64,
    pub source: String,
    pub delayed: bool,
    pub session: TradingSession,
    pub freshness: DataFreshness,
    pub status: QuoteStatus,
    pub error: Option<String>,
}

impl QuoteSnapshot {
    /// Returns whether this quote contains usable market data (valid price or valid suspended pre_close).
    pub fn is_usable(&self) -> bool {
        match self.status {
            QuoteStatus::Normal | QuoteStatus::Closed => {
                self.price.is_some_and(|p| p.is_finite() && p > 0.0)
            }
            QuoteStatus::Suspended => {
                self.pre_close.is_some_and(|pc| pc.is_finite() && pc > 0.0)
            }
            QuoteStatus::NoData | QuoteStatus::Failed | QuoteStatus::AuthInvalid => false,
        }
    }
}

/// Price adjustment mode for daily K-line bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdjustMode {
    Forward,
    Unadjusted,
    IndexDaily,
    #[default]
    Unknown,
}

impl AdjustMode {
    pub const fn label(self) -> &'static str {
        match self {
            AdjustMode::Forward => "前复权",
            AdjustMode::Unadjusted => "不复权",
            AdjustMode::IndexDaily => "指数日线",
            AdjustMode::Unknown => "复权未知",
        }
    }

    pub const fn cache_slug(self) -> &'static str {
        match self {
            AdjustMode::Forward => "qfq",
            AdjustMode::Unadjusted => "raw",
            AdjustMode::IndexDaily => "idx",
            AdjustMode::Unknown => "unk",
        }
    }
}

/// Volume unit reported by the K-line source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeUnit {
    Lots,
    Shares,
    #[default]
    Unknown,
}

impl VolumeUnit {
    pub const fn label(self) -> &'static str {
        match self {
            VolumeUnit::Lots => "手",
            VolumeUnit::Shares => "股",
            VolumeUnit::Unknown => "未知",
        }
    }
}

/// Single trading day OHLCV bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DailyBar {
    /// Trading day in `"YYYY-MM-DD"` format.
    pub date: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: Option<f64>,
    pub volume_unit: VolumeUnit,
    pub is_intraday_partial: bool,
}

impl DailyBar {
    /// Validates OHLC invariants: finite positive prices, high covers max(O,C), low covers min(O,C).
    pub fn is_valid(&self) -> bool {
        if !is_valid_iso_date(&self.date) {
            return false;
        }
        let prices = [self.open, self.high, self.low, self.close];
        if !prices.iter().all(|v| v.is_finite() && *v > 0.0) {
            return false;
        }
        let body_max = self.open.max(self.close);
        let body_min = self.open.min(self.close);
        if self.high + 1e-6 < body_max || self.low - 1e-6 > body_min || self.high + 1e-6 < self.low {
            return false;
        }
        if let Some(vol) = self.volume {
            if !vol.is_finite() || vol < 0.0 {
                return false;
            }
        }
        true
    }
}

pub(crate) fn is_valid_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[8..10].iter().all(|c| c.is_ascii_digit())
}

/// Supported K-line candle periods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KlinePeriod {
    #[default]
    Day,
    Week,
    Month,
}

impl KlinePeriod {
    pub const ALL: [KlinePeriod; 3] = [KlinePeriod::Day, KlinePeriod::Week, KlinePeriod::Month];

    pub const fn label(self) -> &'static str {
        match self {
            KlinePeriod::Day => "日K",
            KlinePeriod::Week => "周K",
            KlinePeriod::Month => "月K",
        }
    }

    pub const fn tencent_param(self) -> &'static str {
        match self {
            KlinePeriod::Day => "day",
            KlinePeriod::Week => "week",
            KlinePeriod::Month => "month",
        }
    }

    pub const fn tencent_json_keys(self) -> &'static [&'static str] {
        match self {
            KlinePeriod::Day => &["qfqday", "day"],
            KlinePeriod::Week => &["qfqweek", "week"],
            KlinePeriod::Month => &["qfqmonth", "month"],
        }
    }
}

/// Daily K-line series for a single security.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KlineSeries {
    pub id: SecurityId,
    pub adjust: AdjustMode,
    pub source: String,
    pub fetched_at_unix: i64,
    pub bars: Vec<DailyBar>,
    pub request_gen: u64,
    pub error: Option<String>,
}

/// Single 1-minute intraday point for sparklines and minute charts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntradayPoint {
    pub time_hm: String, // e.g. "09:30"
    pub price: f64,
    pub avg_price: Option<f64>,
    pub vol_delta_lots: f64,
}

/// Intraday 1-minute price and volume series for a single security.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntradaySeries {
    pub id: SecurityId,
    pub date: String, // YYYY-MM-DD
    pub pre_close: f64,
    pub points: Vec<IntradayPoint>,
    pub source: String,
    pub fetched_at_unix: i64,
    pub request_gen: u64,
    pub error: Option<String>,
}

/// Candidate item displayed in add-security search dropdown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchCandidate {
    pub id: SecurityId,
    pub name: String,
    pub kind: SecurityKind,
}

/// Versioned immutable-style state snapshot consumed by the UI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StockStateSnapshot {
    pub version: u64,
    pub session: TradingSession,
    pub quotes: HashMap<SecurityId, QuoteSnapshot>,
    pub klines: HashMap<SecurityId, KlineSeries>,
    pub period_klines: HashMap<(SecurityId, KlinePeriod), KlineSeries>,
    pub kline_loading: Option<(SecurityId, u64)>,
    pub kline_period_loading: Option<(SecurityId, KlinePeriod, u64)>,
    pub intraday: HashMap<SecurityId, IntradaySeries>,
    pub intraday_loading: Option<(SecurityId, u64)>,
    pub search_query: String,
    pub search_results: Vec<SearchCandidate>,
    pub search_loading: bool,
    pub refreshing: bool,
    pub last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_prefixed_handles_formats_and_rejects_unsupported_markets() {
        assert_eq!(
            SecurityId::parse_prefixed("sh600519"),
            Some(SecurityId::new(Market::Sh, "600519"))
        );
        assert_eq!(
            SecurityId::parse_prefixed("SH000001"),
            Some(SecurityId::new(Market::Sh, "000001"))
        );
        assert_eq!(
            SecurityId::parse_prefixed("600519.SH"),
            Some(SecurityId::new(Market::Sh, "600519"))
        );
        assert_eq!(
            SecurityId::parse_prefixed("000001.sz"),
            Some(SecurityId::new(Market::Sz, "000001"))
        );
        assert_eq!(
            SecurityId::parse_prefixed("sz_399006"),
            Some(SecurityId::new(Market::Sz, "399006"))
        );
        // Preserves leading zeros
        let id = SecurityId::parse_prefixed("sz000001").unwrap();
        assert_eq!(id.code, "000001");
        assert_eq!(id.canonical(), "sz000001");

        // Rejects non-SH/SZ markets & malformed inputs
        assert_eq!(SecurityId::parse_prefixed("bj430047"), None);
        assert_eq!(SecurityId::parse_prefixed("430047.BJ"), None);
        assert_eq!(SecurityId::parse_prefixed("hk00700"), None);
        assert_eq!(SecurityId::parse_prefixed("000001"), None);
        assert_eq!(SecurityId::parse_prefixed("sh12345"), None);
    }

    #[test]
    fn resolve_bare_or_prefixed_handles_ambiguous_000001_and_indices() {
        let ambig = SecurityId::resolve_bare_or_prefixed("000001");
        assert_eq!(ambig.len(), 2);
        assert_eq!(ambig[0].0, SecurityId::new(Market::Sz, "000001"));
        assert_eq!(ambig[0].1, Some("平安银行"));
        assert_eq!(ambig[0].2, SecurityKind::Stock);
        assert_eq!(ambig[1].0, SecurityId::new(Market::Sh, "000001"));
        assert_eq!(ambig[1].1, Some("上证指数"));
        assert_eq!(ambig[1].2, SecurityKind::Index);

        let sz399001 = SecurityId::resolve_bare_or_prefixed("399001");
        assert_eq!(
            sz399001,
            vec![(
                SecurityId::new(Market::Sz, "399001"),
                Some("深证成指"),
                SecurityKind::Index
            )]
        );

        let sz399006 = SecurityId::resolve_bare_or_prefixed("399006");
        assert_eq!(
            sz399006,
            vec![(
                SecurityId::new(Market::Sz, "399006"),
                Some("创业板指"),
                SecurityKind::Index
            )]
        );

        let sh6 = SecurityId::resolve_bare_or_prefixed("600519");
        assert_eq!(
            sh6,
            vec![(SecurityId::new(Market::Sh, "600519"), None, SecurityKind::Stock)]
        );

        let sz0 = SecurityId::resolve_bare_or_prefixed("002594");
        assert_eq!(
            sz0,
            vec![(SecurityId::new(Market::Sz, "002594"), None, SecurityKind::Stock)]
        );

        let sz3 = SecurityId::resolve_bare_or_prefixed("300750");
        assert_eq!(
            sz3,
            vec![(SecurityId::new(Market::Sz, "300750"), None, SecurityKind::Stock)]
        );

        // Prefixed index resolves unambiguously
        let prefixed_idx = SecurityId::resolve_bare_or_prefixed("sh000001");
        assert_eq!(
            prefixed_idx,
            vec![(
                SecurityId::new(Market::Sh, "000001"),
                Some("上证指数"),
                SecurityKind::Index
            )]
        );
    }

    #[test]
    fn parse_batch_paste_handles_all_categories() {
        let existing = vec![SecurityId::new(Market::Sh, "600519")];
        let text = "sh600519, 300750; 000001\n600519.SH\tbj430047 invalid_tok 002594";
        let entries = SecurityId::parse_batch_paste(text, &existing);

        assert_eq!(entries.len(), 7);
        assert_eq!(
            entries[0],
            BatchPasteEntry::Valid {
                id: SecurityId::new(Market::Sh, "600519"),
                name_hint: None,
                kind: SecurityKind::Stock,
                already_added: true,
            }
        );
        assert_eq!(
            entries[1],
            BatchPasteEntry::Valid {
                id: SecurityId::new(Market::Sz, "300750"),
                name_hint: None,
                kind: SecurityKind::Stock,
                already_added: false,
            }
        );
        assert!(matches!(
            &entries[2],
            BatchPasteEntry::Ambiguous { raw, candidates } if raw == "000001" && candidates.len() == 2
        ));
        assert_eq!(
            entries[3],
            BatchPasteEntry::Duplicate {
                id: SecurityId::new(Market::Sh, "600519")
            }
        );
        assert!(matches!(
            &entries[4],
            BatchPasteEntry::Invalid { raw, reason } if raw == "bj430047" && reason.contains("沪深")
        ));
        assert!(matches!(
            &entries[5],
            BatchPasteEntry::Invalid { raw, .. } if raw == "invalid_tok"
        ));
        assert_eq!(
            entries[6],
            BatchPasteEntry::Valid {
                id: SecurityId::new(Market::Sz, "002594"),
                name_hint: None,
                kind: SecurityKind::Stock,
                already_added: false,
            }
        );
    }

    #[test]
    fn config_helpers_preserve_order_and_clear_pinned_on_remove() {
        let a = SecurityId::new(Market::Sh, "600519");
        let b = SecurityId::new(Market::Sz, "000001");
        let c = SecurityId::new(Market::Sz, "300750");

        let mut cfg = StockWatchConfig::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.color_scheme, StockColorScheme::RedUpGreenDown);

        assert!(cfg.add_security(a.clone()));
        assert!(!cfg.add_security(a.clone()));
        assert!(cfg.add_security(b.clone()));
        assert!(cfg.add_security(c.clone()));
        assert_eq!(cfg.watchlist, vec![a.clone(), b.clone(), c.clone()]);

        assert!(cfg.move_up(&c));
        assert_eq!(cfg.watchlist, vec![a.clone(), c.clone(), b.clone()]);
        assert!(!cfg.move_up(&a));

        assert!(cfg.move_down(&a));
        assert_eq!(cfg.watchlist, vec![c.clone(), a.clone(), b.clone()]);
        assert!(!cfg.move_down(&b));

        cfg.set_pinned(Some(a.clone()));
        assert_eq!(cfg.pinned, Some(a.clone()));

        assert!(cfg.remove_security(&a));
        assert_eq!(cfg.pinned, None);
        assert_eq!(cfg.watchlist, vec![c, b]);
    }

    #[test]
    fn security_id_serde_supports_string_and_object_and_map_keys() {
        let id = SecurityId::new(Market::Sz, "000001");
        let s = serde_json::to_string(&id).unwrap();
        assert_eq!(s, "\"sz000001\"");
        let back: SecurityId = serde_json::from_str(&s).unwrap();
        assert_eq!(back, id);

        let from_obj: SecurityId =
            serde_json::from_str(r#"{"market":"sz","code":"000001"}"#).unwrap();
        assert_eq!(from_obj, id);

        let mut map = HashMap::new();
        map.insert(id.clone(), 42);
        let map_json = serde_json::to_string(&map).unwrap();
        let map_back: HashMap<SecurityId, i32> = serde_json::from_str(&map_json).unwrap();
        assert_eq!(map_back.get(&id), Some(&42));
    }

    #[test]
    fn labels_match_spec() {
        assert_eq!(AdjustMode::Forward.label(), "前复权");
        assert_eq!(AdjustMode::Unadjusted.label(), "不复权");
        assert_eq!(AdjustMode::IndexDaily.label(), "指数日线");
        assert_eq!(AdjustMode::Unknown.label(), "复权未知");
        assert_eq!(VolumeUnit::Lots.label(), "手");
        assert_eq!(VolumeUnit::Shares.label(), "股");
        assert_eq!(VolumeUnit::Unknown.label(), "未知");
        assert_eq!(Market::Sh.exchange_label(), "沪");
        assert_eq!(Market::Sz.exchange_label(), "深");
    }

    #[test]
    fn stock_holding_serde_roundtrip_and_legacy_config_compat() {
        let h = StockHolding {
            id: SecurityId::new(Market::Sh, "600519"),
            shares: 200.0,
            cost_price: 1520.5,
        };
        assert!(h.is_valid());
        let json = serde_json::to_string(&h).unwrap();
        let back: StockHolding = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);

        let mut cfg = StockWatchConfig {
            enabled: true,
            watchlist: vec![SecurityId::new(Market::Sz, "000001")],
            holdings: vec![h.clone()],
            pinned: Some(SecurityId::new(Market::Sh, "600519")),
            color_scheme: StockColorScheme::RedUpGreenDown,
        };
        let cfg_json = serde_json::to_string(&cfg).unwrap();
        let cfg_back: StockWatchConfig = serde_json::from_str(&cfg_json).unwrap();
        assert_eq!(cfg_back, cfg);

        // Legacy settings JSON without `holdings` field deserializes cleanly with empty holdings
        let legacy_json = r#"{"enabled":true,"watchlist":["sh600519"],"pinned":"sh600519","color_scheme":"red_up_green_down"}"#;
        let legacy: StockWatchConfig = serde_json::from_str(legacy_json).unwrap();
        assert!(legacy.enabled);
        assert_eq!(legacy.watchlist, vec![SecurityId::new(Market::Sh, "600519")]);
        assert!(legacy.holdings.is_empty());

        // Sanitize clamps non-finite and negative fields
        let mut dirty = StockHolding {
            id: SecurityId::new(Market::Sz, "300750"),
            shares: f64::NAN,
            cost_price: -12.5,
        };
        assert!(!dirty.is_valid());
        dirty.sanitize();
        assert_eq!(dirty.shares, 0.0);
        assert_eq!(dirty.cost_price, 0.0);
        assert!(!dirty.is_valid());

        cfg.holdings.clear();
        assert!(cfg.holdings.is_empty());
    }

    #[test]
    fn holdings_upsert_remove_and_tracked_ids_union() {
        let a = SecurityId::new(Market::Sh, "600519");
        let b = SecurityId::new(Market::Sz, "000001");
        let c = SecurityId::new(Market::Sz, "300750");

        let mut cfg = StockWatchConfig::default();
        cfg.add_security(a.clone());
        cfg.add_security(b.clone());

        // Reject invalid inputs
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: 0.0,
            cost_price: 10.0,
        }));
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: -100.0,
            cost_price: 10.0,
        }));
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: f64::NAN,
            cost_price: 10.0,
        }));
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: f64::INFINITY,
            cost_price: 10.0,
        }));
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: 100.0,
            cost_price: -0.01,
        }));
        assert!(!cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: 100.0,
            cost_price: f64::NAN,
        }));
        assert!(cfg.holdings.is_empty());

        // Insert & update in place
        assert!(cfg.upsert_holding(StockHolding {
            id: b.clone(),
            shares: 500.0,
            cost_price: 11.2,
        }));
        assert_eq!(cfg.holdings.len(), 1);
        assert_eq!(cfg.holding_for(&b).map(|h| (h.shares, h.cost_price)), Some((500.0, 11.2)));

        assert!(cfg.upsert_holding(StockHolding {
            id: b.clone(),
            shares: 800.0,
            cost_price: 10.8,
        }));
        assert_eq!(cfg.holdings.len(), 1);
        assert_eq!(cfg.holding_for(&b).map(|h| (h.shares, h.cost_price)), Some((800.0, 10.8)));

        // Held-only stock not in watchlist (cost_price == 0.0 is allowed)
        assert!(cfg.upsert_holding(StockHolding {
            id: c.clone(),
            shares: 100.0,
            cost_price: 0.0,
        }));
        assert_eq!(cfg.all_user_ids(), vec![a.clone(), b.clone(), c.clone()]);

        // tracked_ids includes held-only securities when panel is visible
        let panel_ids = cfg.tracked_ids(true, false);
        assert!(panel_ids.contains(&SecurityId::new(Market::Sh, "000001")));
        assert!(panel_ids.contains(&a));
        assert!(panel_ids.contains(&b));
        assert!(panel_ids.contains(&c));
        assert_eq!(
            panel_ids.iter().filter(|id| *id == &b).count(),
            1,
            "shared watchlist+holding id should be deduplicated"
        );

        // Capsule-only visibility tracks only pinned
        cfg.set_pinned(Some(a.clone()));
        assert_eq!(cfg.tracked_ids(false, true), vec![a.clone()]);

        // Remove holding
        assert!(cfg.remove_holding(&c));
        assert!(!cfg.remove_holding(&c));
        assert!(cfg.holding_for(&c).is_none());
        assert_eq!(cfg.all_user_ids(), vec![a, b]);
    }
}
