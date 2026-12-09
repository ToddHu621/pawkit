//! AI 额度数据模型、渠道元数据、内置矢量图标与格式化工具。

use crate::providers::normalize_relay_site_url;
use chrono::{Datelike, Local, TimeZone};
use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn plugin_meta() -> PluginMeta {
    PluginMeta {
        id: "ai-quota".into(),
        name: "AI 用量".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "多渠道 AI 额度与本机 Token 监控引擎，支持本机客户端零配置识别、官方 API 余额与聚合中转站。".into(),
        author: "Pawkit".into(),
        category: PluginCategory::Efficiency,
        origin: PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: false,
        has_settings: true,
        keywords: vec![
            "ai".into(),
            "quota".into(),
            "用量".into(),
            "额度".into(),
            "token".into(),
            "codex".into(),
            "claude".into(),
            "deepseek".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AiProvider {
    #[default]
    Codex,
    Claude,
    KimiCode,
    Kiro,
    OpenCodeLocal,
    WorkBuddy,
    Antigravity,
    DeepSeek,
    Glm,
    MiniMax,
    Moonshot,
    OpenRouter,
    OpenCodeGo,
    CursorGrok,
    GeminiWeb,
    Doubao,
    Relay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiProviderGroup {
    LocalClient,
    ApiAndPlan,
    RelayHub,
}

impl AiProviderGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::LocalClient => "本机客户端免配置",
            Self::ApiAndPlan => "官方套餐与 API 余额",
            Self::RelayHub => "聚合中转站",
        }
    }
}

impl AiProvider {
    pub const ALL: [AiProvider; 17] = [
        Self::Codex,
        Self::Claude,
        Self::KimiCode,
        Self::Kiro,
        Self::OpenCodeLocal,
        Self::WorkBuddy,
        Self::Antigravity,
        Self::DeepSeek,
        Self::Glm,
        Self::MiniMax,
        Self::Moonshot,
        Self::OpenRouter,
        Self::OpenCodeGo,
        Self::CursorGrok,
        Self::GeminiWeb,
        Self::Doubao,
        Self::Relay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::KimiCode => "Kimi Code",
            Self::Kiro => "Kiro",
            Self::OpenCodeLocal => "OpenCode",
            Self::WorkBuddy => "WorkBuddy",
            Self::Antigravity => "Antigravity CLI",
            Self::DeepSeek => "DeepSeek",
            Self::Glm => "智谱 GLM",
            Self::MiniMax => "MiniMax",
            Self::Moonshot => "月之暗面",
            Self::OpenRouter => "OpenRouter",
            Self::OpenCodeGo => "OpenCode Go",
            Self::CursorGrok => "Cursor / Grok Bot",
            Self::GeminiWeb => "Gemini 网页版",
            Self::Doubao => "豆包",
            Self::Relay => "AI 中转站",
        }
    }

    pub fn picker_label(self) -> &'static str {
        match self {
            Self::Codex => "Codex (本机 CLI)",
            Self::Claude => "Claude (本机缓存 + Token)",
            Self::KimiCode => "Kimi Code (本机 CLI)",
            Self::Kiro => "Kiro (本机 IDE)",
            Self::OpenCodeLocal => "OpenCode (本机 CLI)",
            Self::WorkBuddy => "WorkBuddy (本机客户端 / 凭据)",
            Self::Antigravity => "Antigravity CLI (本机 CLI)",
            Self::DeepSeek => "DeepSeek (API 余额)",
            Self::Glm => "智谱 GLM / Z.ai (套餐)",
            Self::MiniMax => "MiniMax (Token 套餐)",
            Self::Moonshot => "月之暗面 Kimi (API 余额)",
            Self::OpenRouter => "OpenRouter (Credits 额度)",
            Self::OpenCodeGo => "OpenCode Go (API Key)",
            Self::CursorGrok => "Cursor / Grok Bot (周额度)",
            Self::GeminiWeb => "Gemini 网页版 (Cookie 订阅)",
            Self::Doubao => "豆包 (网页会员 Cookie)",
            Self::Relay => "AI 中转站 (New API / Sub2API / One API)",
        }
    }

    pub fn group(self) -> AiProviderGroup {
        match self {
            Self::Codex
            | Self::Claude
            | Self::KimiCode
            | Self::Kiro
            | Self::OpenCodeLocal
            | Self::WorkBuddy
            | Self::Antigravity => AiProviderGroup::LocalClient,
            Self::Relay => AiProviderGroup::RelayHub,
            Self::DeepSeek
            | Self::Glm
            | Self::MiniMax
            | Self::Moonshot
            | Self::OpenRouter
            | Self::OpenCodeGo
            | Self::CursorGrok
            | Self::GeminiWeb
            | Self::Doubao => AiProviderGroup::ApiAndPlan,
        }
    }

    pub fn is_local(self) -> bool {
        self.group() == AiProviderGroup::LocalClient
    }

    pub fn needs_api_key(self) -> bool {
        !self.is_local()
    }

    /// 设置页是否显示凭据输入框（含可选填写凭据的 `WorkBuddy`）。
    pub fn accepts_secret(self) -> bool {
        self.needs_api_key() || self == Self::WorkBuddy
    }

    /// 凭据输入框是否允许留空（留空时自动尝试读取本机客户端登录文件）。
    pub fn secret_optional(self) -> bool {
        matches!(self, Self::CursorGrok | Self::WorkBuddy)
    }

    pub fn secret_field_label(self) -> &'static str {
        match self {
            Self::GeminiWeb => "Google Cookie",
            Self::Doubao => "豆包 Cookie",
            Self::CursorGrok => "Bearer Token（留空自动识别）",
            Self::WorkBuddy => "Bearer / Cookie（可选）",
            _ => "API Key / 令牌",
        }
    }

    pub fn secret_field_hint(self) -> &'static str {
        match self {
            Self::GeminiWeb => "SID=...; __Secure-1PSID=...",
            Self::Doubao => "sessionid=...",
            Self::CursorGrok => "留空自动识别本机 Grok Bot，或粘贴 Bearer Token",
            Self::WorkBuddy => "留空自动识别本机客户端，或粘贴 Bearer/Cookie",
            _ => "sk-...",
        }
    }

    pub fn missing_secret_message(self) -> &'static str {
        match self {
            Self::GeminiWeb => "请填写有效的 Google Cookie 请求头",
            Self::Doubao => "请填写包含 sessionid 的豆包 Cookie 请求头",
            Self::CursorGrok => "请填写 Cursor / Grok Bot Bearer Token",
            _ => "未配置 API Key，请在设置中填写",
        }
    }

    pub fn supports_region(self) -> bool {
        matches!(self, Self::Glm | Self::MiniMax | Self::Moonshot)
    }

    pub fn is_relay(self) -> bool {
        self == Self::Relay
    }

    pub fn uses_target_balance(self) -> bool {
        matches!(
            self,
            Self::DeepSeek
                | Self::Moonshot
                | Self::OpenRouter
                | Self::WorkBuddy
                | Self::Relay
        )
    }

    /// 精选品牌识别色（高辨识度品牌色板，由 UI 层按当前皮肤做对比度校准）。
    pub fn brand_rgb(self) -> [u8; 3] {
        match self {
            Self::Codex => [16, 163, 127],                             // #10A37F
            Self::Claude => [255, 116, 26],                            // #FF741A
            Self::KimiCode | Self::Moonshot => [40, 126, 255],         // #287EFF
            Self::Kiro => [142, 67, 255],                              // #8E43FF
            Self::OpenCodeLocal | Self::OpenCodeGo => [99, 102, 241],  // #6366F1
            Self::WorkBuddy => [16, 185, 129],                         // #10B981
            Self::Antigravity => [168, 85, 247],                       // #A855F7
            Self::DeepSeek => [77, 107, 254],                          // #4D6BFE
            Self::Glm => [37, 99, 235],                                // #2563EB
            Self::MiniMax => [255, 43, 132],                           // #FF2B84
            Self::OpenRouter => [147, 51, 234],                        // #9333EA
            Self::CursorGrok => [56, 189, 248],                        // #38BDF8
            Self::GeminiWeb => [66, 133, 244],                         // #4285F4
            Self::Doubao => [46, 125, 255],                            // #2E7DFF
            Self::Relay => [0, 213, 242],                              // #00D5F2
        }
    }

    /// 零磁盘 IO 内置渠道矢量图标字节流（供同心双环中心与胶囊徽章按需光栅化）。
    pub fn embedded_svg_icon(self) -> &'static [u8] {
        match self {
            Self::Codex => include_bytes!("../assets/ai-icons/codex.svg"),
            Self::Claude => include_bytes!("../assets/ai-icons/claude.svg"),
            Self::KimiCode | Self::Moonshot => include_bytes!("../assets/ai-icons/kimi.svg"),
            Self::Kiro => include_bytes!("../assets/ai-icons/kiro.svg"),
            Self::OpenCodeLocal | Self::OpenCodeGo => {
                include_bytes!("../assets/ai-icons/opencode.svg")
            }
            Self::WorkBuddy => include_bytes!("../assets/ai-icons/workbuddy.svg"),
            Self::Antigravity => include_bytes!("../assets/ai-icons/antigravity.svg"),
            Self::DeepSeek => include_bytes!("../assets/ai-icons/deepseek.svg"),
            Self::Glm => include_bytes!("../assets/ai-icons/glm.svg"),
            Self::MiniMax => include_bytes!("../assets/ai-icons/minimax.svg"),
            Self::OpenRouter => include_bytes!("../assets/ai-icons/openrouter.svg"),
            Self::CursorGrok => include_bytes!("../assets/ai-icons/grokbot.svg"),
            Self::GeminiWeb => include_bytes!("../assets/ai-icons/gemini.svg"),
            Self::Doubao => include_bytes!("../assets/ai-icons/doubao.svg"),
            Self::Relay => include_bytes!("../assets/ai-icons/relay.svg"),
        }
    }

    /// 图标本身是否自带完整多色品牌填充（无需单色重染）。
    pub fn icon_keeps_brand_palette(self) -> bool {
        matches!(self, Self::Kiro | Self::MiniMax | Self::WorkBuddy)
    }

    pub fn setup_hint(self) -> &'static str {
        match self {
            Self::Codex => "自动只读读取 ~/.codex/auth.json 与会话 Token 统计，不修改登录状态。",
            Self::Claude => "纯本地只读解析 Claude Desktop 磁盘缓存（Cache_Data）与 ~/.claude 会话 Token，零联网、零封号风险。",
            Self::KimiCode => "自动只读读取 ~/.kimi-code 或 ~/.kimi 登录凭据查询套餐窗口额度。",
            Self::Kiro => "自动只读读取 ~/.aws/sso/cache/kiro-auth-token.json 查询可用点数与赠额。",
            Self::OpenCodeLocal => "自动只读读取 ~/.local/share/opencode/auth.json 查询 Go 套餐窗口。",
            Self::WorkBuddy => "自动只读识别本机 WorkBuddy 客户端登录状态，或可选粘贴官网 Bearer / Cookie 查询剩余积分。",
            Self::Antigravity => "自动识别本机 agy / antigravity CLI，只读查询模型额度窗口与剩余积分。",
            Self::DeepSeek => "填写 DeepSeek 开放平台 API Key，密钥仅加密保存在 Windows 凭据管理器。",
            Self::Glm => "填写智谱开放平台（国内）或 Z.ai（国际）API Key，监控 Coding Plan 窗口与调用次数。",
            Self::MiniMax => "填写 MiniMax Token Plan API Key，实时跟踪套餐周期剩余额度。",
            Self::Moonshot => "填写 Moonshot 开放平台 API Key，查看现金与代金券可用余额。",
            Self::OpenRouter => "填写 OpenRouter API Key，同步总 Credits 余额及今日/本月美元消耗。",
            Self::OpenCodeGo => "填写 OpenCode Go API Key，监控 5 小时与周度滚动额度。",
            Self::CursorGrok => "填写 Cursor / Grok Bot Bearer Token（留空自动尝试读取本机 sand-secrets.json），同步周额度与重置时间。",
            Self::GeminiWeb => "粘贴 gemini.google.com 的 Google Cookie 请求头（可选填账号邮箱指定 authuser），监控 5 小时与本周额度。",
            Self::Doubao => "粘贴 doubao.com 包含 sessionid 的 Cookie 请求头，监控 5 小时、本周与活动会员额度。",
            Self::Relay => "填写中转站根地址（如 https://api.example.com）与令牌，自动识别 New API / Sub2API / One API。",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAccent {
    #[default]
    Brand,
    Violet,
    Orange,
    Blue,
    Cyan,
    Pink,
    Gold,
    Green,
}

impl AiAccent {
    pub const ALL: [AiAccent; 8] = [
        Self::Brand,
        Self::Violet,
        Self::Orange,
        Self::Blue,
        Self::Cyan,
        Self::Pink,
        Self::Gold,
        Self::Green,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Brand => "默认品牌色",
            Self::Violet => "星紫",
            Self::Orange => "暖橙",
            Self::Blue => "晴蓝",
            Self::Cyan => "冰青",
            Self::Pink => "霓粉",
            Self::Gold => "流金",
            Self::Green => "翠绿",
        }
    }

    pub fn rgb(self, provider: AiProvider) -> [u8; 3] {
        match self {
            Self::Brand => provider.brand_rgb(),
            Self::Violet => [142, 67, 255],
            Self::Orange => [255, 116, 26],
            Self::Blue => [40, 126, 255],
            Self::Cyan => [0, 213, 242],
            Self::Pink => [255, 43, 132],
            Self::Gold => [255, 190, 0],
            Self::Green => [52, 221, 145],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiRegion {
    #[default]
    Cn,
    Global,
}

impl AiRegion {
    pub const ALL: [AiRegion; 2] = [Self::Cn, Self::Global];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cn => "国内站",
            Self::Global => "国际站",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelayFlavor {
    #[default]
    Auto,
    NewApi,
    Sub2Api,
    OneApi,
}

impl RelayFlavor {
    pub const ALL: [RelayFlavor; 4] = [Self::Auto, Self::NewApi, Self::Sub2Api, Self::OneApi];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动识别",
            Self::NewApi => "New API",
            Self::Sub2Api => "Sub2API",
            Self::OneApi => "One API",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiDisplayMode {
    #[default]
    Remaining,
    Used,
}

impl AiDisplayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Remaining => "显示剩余",
            Self::Used => "显示已用",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiAccount {
    pub id: String,
    pub provider: AiProvider,
    pub alias: String,
    pub enabled: bool,
    #[serde(default)]
    pub accent: AiAccent,
    pub region: AiRegion,
    pub relay_flavor: RelayFlavor,
    pub site_url: String,
    pub allow_http: bool,
    pub secret_slot: String,
    pub target_balance: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub selected_window_label: String,
}

impl Default for AiAccount {
    fn default() -> Self {
        Self {
            id: generate_unique_id("ai"),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            enabled: true,
            accent: AiAccent::Brand,
            region: AiRegion::Cn,
            relay_flavor: RelayFlavor::Auto,
            site_url: String::new(),
            allow_http: false,
            secret_slot: String::new(),
            target_balance: 100.0,
            selected_window_label: String::new(),
        }
    }
}

impl AiAccount {
    pub fn effective_rgb(&self) -> [u8; 3] {
        self.accent.rgb(self.provider)
    }

    pub fn display_name(&self) -> &str {
        let trimmed = self.alias.trim();
        if trimmed.is_empty() {
            self.provider.label()
        } else {
            trimmed
        }
    }

    pub fn cache_fingerprint(&self) -> String {
        format!(
            "{:?}|{}|{}",
            self.provider,
            self.site_url.trim().to_ascii_lowercase(),
            self.secret_slot.trim()
        )
    }

    pub fn sanitize(&mut self) {
        if self.id.trim().is_empty() {
            self.id = generate_unique_id("ai");
        }
        if self.alias.trim().is_empty() {
            self.alias = self.provider.label().to_string();
        }
        if !self.target_balance.is_finite() || self.target_balance <= 0.0 {
            self.target_balance = 100.0;
        } else {
            self.target_balance = self.target_balance.clamp(1.0, 1_000_000.0);
        }
        if self.provider.is_relay() && !self.site_url.trim().is_empty() {
            self.site_url = normalize_relay_site_url(&self.site_url);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiQuotaConfig {
    pub enabled: bool,
    pub display_mode: AiDisplayMode,
    pub low_quota_remind: bool,
    pub low_quota_threshold_pct: u8,
    pub selected_account_id: String,
    pub accounts: Vec<AiAccount>,
    /// 是否同步只读扫描本机 WSL 发行版中的 Claude / Codex 会话记录（默认关闭）。
    #[serde(default)]
    pub sync_wsl_usage: bool,
    /// 顶部胶囊是否以同心多环（最多 3 环）同时展示 5h / 周 / 月多窗口。
    #[serde(default)]
    pub capsule_multi_ring: bool,
    /// 谷电 / 错峰优惠时段柔绿高亮提醒。
    #[serde(default)]
    pub offpeak_enabled: bool,
    #[serde(default = "default_offpeak_start")]
    pub offpeak_start: String,
    #[serde(default = "default_offpeak_end")]
    pub offpeak_end: String,
}

fn default_offpeak_start() -> String {
    "00:30".to_owned()
}

fn default_offpeak_end() -> String {
    "08:30".to_owned()
}

impl Default for AiQuotaConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            display_mode: AiDisplayMode::Remaining,
            low_quota_remind: true,
            low_quota_threshold_pct: 15,
            selected_account_id: String::new(),
            accounts: Vec::new(),
            sync_wsl_usage: false,
            capsule_multi_ring: false,
            offpeak_enabled: false,
            offpeak_start: default_offpeak_start(),
            offpeak_end: default_offpeak_end(),
        }
    }
}

impl AiQuotaConfig {
    /// 判断指定本地时刻是否处于用户配置的谷电 / 错峰优惠窗口内（支持跨午夜区间如 `23:00–07:00`）。
    pub fn is_in_offpeak_at(&self, now_hour: u32, now_min: u32) -> bool {
        if !self.offpeak_enabled {
            return false;
        }
        let Some(start) = pawkit_core::fs_util::parse_hhmm(&self.offpeak_start) else {
            return false;
        };
        let Some(end) = pawkit_core::fs_util::parse_hhmm(&self.offpeak_end) else {
            return false;
        };
        let cur = (now_hour * 60 + now_min) as u16;
        if start == end {
            return false;
        }
        if start < end {
            cur >= start && cur < end
        } else {
            cur >= start || cur < end
        }
    }
    pub fn sanitize(&mut self) {
        self.low_quota_threshold_pct = self.low_quota_threshold_pct.clamp(5, 50);
        let mut seen = HashSet::new();
        for acc in &mut self.accounts {
            acc.sanitize();
            if !seen.insert(acc.id.clone()) {
                acc.id = generate_unique_id("ai");
                seen.insert(acc.id.clone());
            }
        }
        if !self.selected_account_id.is_empty()
            && !self
                .accounts
                .iter()
                .any(|a| a.enabled && a.id == self.selected_account_id)
        {
            self.selected_account_id = self
                .accounts
                .iter()
                .find(|a| a.enabled)
                .map(|a| a.id.clone())
                .unwrap_or_default();
        }
    }

    pub fn enabled_accounts(&self) -> Vec<&AiAccount> {
        self.accounts.iter().filter(|a| a.enabled).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiQuotaWindow {
    pub label: String,
    pub window_secs: Option<i64>,
    pub remaining_pct: f32,
    pub reset_at_ts: Option<i64>,
    pub count_detail: Option<(f64, f64, String)>,
}

impl AiQuotaWindow {
    pub fn used_pct(&self) -> f32 {
        (100.0 - self.remaining_pct).clamp(0.0, 100.0)
    }

    pub fn display_pct(&self, mode: AiDisplayMode) -> f32 {
        match mode {
            AiDisplayMode::Remaining => self.remaining_pct.clamp(0.0, 100.0),
            AiDisplayMode::Used => self.used_pct(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiWalletSummary {
    pub currency_symbol: String,
    pub remaining: f64,
    pub granted: Option<f64>,
    pub topped_up: Option<f64>,
    pub today_spend: Option<f64>,
    pub month_spend: Option<f64>,
    pub unlimited: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiModelTokenUsage {
    pub model: String,
    pub today_tokens: u64,
    pub week_tokens: u64,
    #[serde(default)]
    pub today_cost_usd: f64,
    #[serde(default)]
    pub week_cost_usd: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiLocalTokenSummary {
    pub today_tokens: u64,
    pub week_tokens: u64,
    #[serde(default)]
    pub today_cost_usd: f64,
    #[serde(default)]
    pub week_cost_usd: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by_model: Vec<AiModelTokenUsage>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiAccountSnapshot {
    pub plan: String,
    pub updated_at_ts: i64,
    pub windows: Vec<AiQuotaWindow>,
    pub wallet: Option<AiWalletSummary>,
    pub local_tokens: Option<AiLocalTokenSummary>,
}

impl AiAccountSnapshot {
    /// 按用户在额度页主动选中的窗口标签（如 `"Gemini 本周"`）优先解析目标窗口；
    /// 未指定或目标窗口已失效时回落为剩余比例最低的关键窗口。
    pub fn selected_or_critical_window(
        &self,
        selected_label: Option<&str>,
    ) -> Option<&AiQuotaWindow> {
        if let Some(sel) = selected_label.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(found) = self.windows.iter().find(|w| w.label == sel) {
                return Some(found);
            }
        }
        self.windows.iter().min_by(|a, b| {
            a.remaining_pct
                .clamp(0.0, 100.0)
                .total_cmp(&b.remaining_pct.clamp(0.0, 100.0))
        })
    }

    /// 按用户在额度页主动选中的窗口优先计算顶部胶囊与预警展示的剩余百分比；
    /// 未指定时回落为 [`Self::primary_remaining_pct`]。
    pub fn selected_remaining_pct(
        &self,
        target_balance: f64,
        selected_label: Option<&str>,
    ) -> Option<f32> {
        if let Some(win) = self.selected_or_critical_window(selected_label) {
            return Some(win.remaining_pct.clamp(0.0, 100.0));
        }
        self.primary_remaining_pct(target_balance)
    }

    /// 计算核心剩余百分比（仅对具备真实额度窗口的账号做低额度自动提醒判断；纯钱包仅用于视觉环折算）。
    pub fn primary_remaining_pct(&self, target_balance: f64) -> Option<f32> {
        if !self.windows.is_empty() {
            return self
                .windows
                .iter()
                .map(|w| w.remaining_pct.clamp(0.0, 100.0))
                .reduce(f32::min);
        }
        if let Some(w) = &self.wallet {
            if w.unlimited {
                return Some(100.0);
            }
            let target = target_balance.max(1.0);
            return Some(((w.remaining / target) * 100.0).clamp(0.0, 100.0) as f32);
        }
        None
    }

    /// 提取最多 2 层同心圆环（短周期在外环、长周期在内环）。
    pub fn concentric_rings(&self, target_balance: f64) -> Vec<(String, f32)> {
        if !self.windows.is_empty() {
            let mut sorted: Vec<&AiQuotaWindow> = self.windows.iter().collect();
            sorted.sort_by_key(|w| w.window_secs.unwrap_or(i64::MAX));
            return sorted
                .into_iter()
                .take(2)
                .map(|w| (w.label.clone(), w.remaining_pct.clamp(0.0, 100.0)))
                .collect();
        }
        if let Some(w) = &self.wallet {
            let pct = if w.unlimited {
                100.0
            } else {
                ((w.remaining / target_balance.max(1.0)) * 100.0).clamp(0.0, 100.0) as f32
            };
            let mut out = vec![("余额".to_string(), pct)];
            if let Some(month) = w.month_spend.filter(|&m| m > 0.0) {
                let month_rem =
                    ((1.0 - (month / target_balance.max(1.0))).clamp(0.0, 1.0) * 100.0) as f32;
                out.push(("月预算".to_string(), month_rem));
            }
            return out;
        }
        Vec::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AiAccountStatus {
    Loading,
    Live(AiAccountSnapshot),
    Stale {
        snapshot: AiAccountSnapshot,
        reason: String,
    },
    Error(String),
}

impl AiAccountStatus {
    pub fn snapshot(&self) -> Option<&AiAccountSnapshot> {
        match self {
            Self::Live(s) | Self::Stale { snapshot: s, .. } => Some(s),
            Self::Loading | Self::Error(_) => None,
        }
    }

    pub fn is_stale(&self) -> bool {
        matches!(self, Self::Stale { .. })
    }
}

#[derive(Clone, Debug, Default)]
pub struct AiQuotaStateSnapshot {
    pub statuses: HashMap<String, AiAccountStatus>,
    pub refreshing: bool,
    pub last_refresh_ts: Option<i64>,
}

pub fn generate_unique_id(prefix: &str) -> String {
    use std::sync::atomic::AtomicU64;
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos
        .wrapping_mul(0x517C_C1B7_2722_0A95)
        .rotate_left(17)
        ^ n.wrapping_mul(0x94D0_49BB_1331_11EB);
    format!("{prefix}-{mixed:016x}")
}

pub fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000_000 {
        format!("{:.1}B", tokens as f64 / 1_000_000_000.0)
    } else if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

pub fn format_money(symbol: &str, amount: f64) -> String {
    if !amount.is_finite() {
        return format!("{symbol}0.00");
    }
    let abs = amount.abs();
    let sign = if amount < 0.0 { "-" } else { "" };
    if abs >= 10_000.0 && symbol == "¥" {
        let wan = (abs / 10_000.0 * 100.0).floor() / 100.0;
        format!("{sign}{symbol}{wan:.2}万")
    } else if abs >= 1_000.0 {
        let k = (abs / 1_000.0 * 100.0).floor() / 100.0;
        format!("{sign}{symbol}{k:.2}k")
    } else {
        let truncated = (abs * 100.0 + 1e-6).floor() / 100.0;
        format!("{sign}{symbol}{truncated:.2}")
    }
}

pub fn format_reset_countdown(reset_ts: Option<i64>, now_ts: i64) -> String {
    let Some(ts) = reset_ts else {
        return "滚动窗口".into();
    };
    let diff = ts - now_ts;
    if diff <= 0 {
        return "待刷新".into();
    }
    if diff < 3600 {
        let mins = (diff / 60).max(1);
        return format!("{mins}分后重置");
    }
    if diff < 86_400 {
        let h = diff / 3600;
        let m = (diff % 3600) / 60;
        if m == 0 {
            return format!("{h}小时后重置");
        }
        return format!("{h}时{m:02}分后");
    }
    if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
        let days = diff / 86_400;
        if days <= 6 {
            let wd = match dt.weekday().num_days_from_monday() {
                0 => "周一",
                1 => "周二",
                2 => "周三",
                3 => "周四",
                4 => "周五",
                5 => "周六",
                _ => "周日",
            };
            return format!("{wd} {}", dt.format("%H:%M"));
        }
        return dt.format("%m/%d %H:%M").to_string();
    }
    format!("{}天后重置", diff / 86_400)
}
