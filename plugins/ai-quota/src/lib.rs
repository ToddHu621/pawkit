//! 多渠道 AI 额度与本地 Token 监控引擎（同心双环多源架构 + 零干扰探针 + 目标额度归一化）：
//!
//! - **本机零配置免打扰识别**：只读识别 `Codex`、`Claude`（纯本地历史记录 + JSONL Token 统计，零网络请求、不触碰 OAuth 刷新）、
//!   `Kimi Code`、`Kiro`、`OpenCode`，绝不修改或令外部客户端登录态失效；
//! - **官方 API 余额 / 编程套餐 / 聚合中转站**：支持 `DeepSeek`、`智谱 GLM / Z.ai`、`MiniMax`、`月之暗面`、`OpenRouter`、
//!   `OpenCode Go` 以及 `AI 中转站`（智能探测 `New API` / `Sub2API` / `One API`）；
//! - **凭据隔离与传输硬化**：API Key 仅存于 Windows 凭据管理器（`Pawkit.AiQuota`，自动兼容读取旧版 `Peeko.AiQuota`），`settings.json` 与 `ai-quota-cache.json`
//!   零密钥落盘；接入系统 WinINET 代理与直连智能回退，禁用 HTTP 自动重定向（严防 `Authorization` 跨站泄露），遵守 `429 Retry-After`。

mod claude_cache;
mod extra_providers;

use pawkit_core::fs_util::{atomic_write, codex_root_dir, config_dir};
use pawkit_core::jsonl_tail::{tail_jsonl_incremental, TailCursor, TailOptions};
use pawkit_core::net::system_proxy_url;
use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use base64::Engine;
use chrono::{Datelike, Local, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CREDENTIAL_SERVICE: &str = "Pawkit.AiQuota";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "Peeko.AiQuota";
pub const AUTO_POLL_SECS: u64 = 180;
pub const MANUAL_REFRESH_DEBOUNCE_SECS: u64 = 15;
const MAX_HTTP_BODY_BYTES: u64 = 512 * 1024;
const MAX_JSONL_LINE_BYTES: usize = 4 * 1024 * 1024;
const CACHE_FILE_NAME: &str = "ai-quota-cache.json";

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
        }
    }
}

impl AiQuotaConfig {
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiLocalTokenSummary {
    pub today_tokens: u64,
    pub week_tokens: u64,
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

#[derive(Serialize, Deserialize, Default)]
struct PersistedCacheEntry {
    fingerprint: String,
    snapshot: AiAccountSnapshot,
}

#[derive(Serialize, Deserialize, Default)]
struct PersistedQuotaCache {
    entries: HashMap<String, PersistedCacheEntry>,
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

/// 标准化中转站地址（多轮剥离末尾常见误填的 `/v1/chat/completions`、`/console/token`、`/dashboard` 等路径）。
pub fn normalize_relay_site_url(raw: &str) -> String {
    let mut s = raw.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        return s;
    }
    if let Some(q_idx) = s.find(['?', '#']) {
        s.truncate(q_idx);
        s = s.trim_end_matches('/').to_string();
    }
    if !s.starts_with("http://") && !s.starts_with("https://") {
        s = format!("https://{s}");
    }
    let suffixes = [
        "/v1/chat/completions",
        "/v1/messages",
        "/v1/responses",
        "/v1/models",
        "/v1",
        "/console/token",
        "/console/topup",
        "/console",
        "/dashboard",
        "/app/tokens",
        "/app/api-keys",
        "/keys",
        "/token",
    ];
    loop {
        let mut stripped = false;
        let lower = s.to_ascii_lowercase();
        for suffix in suffixes {
            if s.len() > suffix.len() + 8 && lower.ends_with(suffix) {
                s.truncate(s.len() - suffix.len());
                s = s.trim_end_matches('/').to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s
}

pub fn validate_api_key_format(secret: &str) -> Result<String, String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err("请填写有效的 API Key 或访问令牌".into());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("API Key 中不能包含空格、换行或控制字符".into());
    }
    Ok(trimmed.to_string())
}

/// 按渠道校验凭据格式（Cookie 渠道允许分号后空格并自动剥离 `Cookie:`/`Bearer ` 前缀；API Key 渠道严禁空白与控制字符）。
pub fn validate_provider_secret(provider: AiProvider, secret: &str) -> Result<String, String> {
    match provider {
        AiProvider::GeminiWeb => extra_providers::validate_gemini_cookie(secret),
        AiProvider::Doubao => extra_providers::validate_doubao_cookie(secret),
        AiProvider::CursorGrok => {
            let trimmed = secret.trim();
            let stripped = trimmed
                .strip_prefix("Bearer ")
                .or_else(|| trimmed.strip_prefix("bearer "))
                .unwrap_or(trimmed)
                .trim();
            validate_api_key_format(stripped)
        }
        AiProvider::WorkBuddy => {
            let trimmed = secret.trim();
            if trimmed.is_empty() {
                return Err("请填写有效的 Bearer Token 或 Cookie 请求头".into());
            }
            if trimmed.len() > 32_768
                || !trimmed.is_ascii()
                || trimmed.bytes().any(|b| b < 32 || b == 127)
            {
                return Err("凭据中包含无效字符或控制字符".into());
            }
            Ok(trimmed.to_string())
        }
        _ => validate_api_key_format(secret),
    }
}

pub fn save_ai_secret(slot: &str, secret: &str) -> Result<(), String> {
    let cleaned = validate_api_key_format(secret)?;
    save_cleaned_ai_secret(slot, &cleaned)
}

pub fn save_ai_secret_for_provider(
    provider: AiProvider,
    slot: &str,
    secret: &str,
) -> Result<(), String> {
    let cleaned = validate_provider_secret(provider, secret)?;
    save_cleaned_ai_secret(slot, &cleaned)
}

fn save_cleaned_ai_secret(slot: &str, cleaned: &str) -> Result<(), String> {
    let slot = slot.trim();
    if slot.is_empty() {
        return Err("凭据槽位标识无效".into());
    }
    #[cfg(windows)]
    {
        let entry = keyring::Entry::new(CREDENTIAL_SERVICE, slot)
            .map_err(|e| format!("打开系统凭据库失败：{e}"))?;
        entry
            .set_password(cleaned)
            .map_err(|e| format!("保存密钥失败：{e}"))?;
        if let Ok(old) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, slot) {
            let _ = old.delete_credential();
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (slot, cleaned);
        Err("当前平台未启用系统凭据库".into())
    }
}

pub fn load_ai_secret(slot: &str) -> Option<String> {
    let slot = slot.trim();
    if slot.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        if let Ok(entry) = keyring::Entry::new(CREDENTIAL_SERVICE, slot) {
            if let Some(secret) = entry.get_password().ok().filter(|s| !s.trim().is_empty()) {
                return Some(secret);
            }
        }
        // 向下兼容旧版 `Peeko.AiQuota`，命中后自动回写至 `Pawkit.AiQuota`
        let old_entry = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, slot).ok()?;
        let secret = old_entry
            .get_password()
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        if let Ok(entry) = keyring::Entry::new(CREDENTIAL_SERVICE, slot) {
            let _ = entry.set_password(&secret);
        }
        Some(secret)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn has_ai_secret(slot: &str) -> bool {
    load_ai_secret(slot).is_some()
}

pub fn delete_ai_secret(slot: &str) {
    let slot = slot.trim();
    if slot.is_empty() {
        return;
    }
    #[cfg(windows)]
    for service in [CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE] {
        if let Ok(entry) = keyring::Entry::new(service, slot) {
            let _ = entry.delete_credential();
        }
    }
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

pub(crate) fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn read_utf8_trimmed_bom(path: &Path) -> Result<String, std::io::Error> {
    let mut raw = std::fs::read_to_string(path)?;
    if raw.starts_with('\u{feff}') {
        raw.remove(0);
    }
    Ok(raw)
}

/// 一键扫描本机已安装的 AI 编程工具（只读安全检查，自动跳过已添加渠道）。
pub fn discover_local_accounts(existing: &[AiAccount]) -> Vec<AiAccount> {
    let mut found = Vec::new();
    let has_provider = |p: AiProvider| existing.iter().any(|a| a.provider == p);

    if !has_provider(AiProvider::Codex) && detect_codex_local().is_some() {
        found.push(AiAccount {
            id: "local-codex".into(),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::Claude) && detect_claude_local() {
        found.push(AiAccount {
            id: "local-claude".into(),
            provider: AiProvider::Claude,
            alias: "Claude".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::KimiCode) && detect_kimi_code_path().is_some() {
        found.push(AiAccount {
            id: "local-kimi".into(),
            provider: AiProvider::KimiCode,
            alias: "Kimi Code".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::Kiro) && detect_kiro_path().is_some() {
        found.push(AiAccount {
            id: "local-kiro".into(),
            provider: AiProvider::Kiro,
            alias: "Kiro".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::OpenCodeLocal) && detect_opencode_path().is_some() {
        found.push(AiAccount {
            id: "local-opencode".into(),
            provider: AiProvider::OpenCodeLocal,
            alias: "OpenCode".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::WorkBuddy) && extra_providers::detect_workbuddy_local_path().is_some()
    {
        found.push(AiAccount {
            id: "local-workbuddy".into(),
            provider: AiProvider::WorkBuddy,
            alias: "WorkBuddy".into(),
            enabled: true,
            target_balance: 1000.0,
            ..AiAccount::default()
        });
    }
    if !has_provider(AiProvider::Antigravity) && extra_providers::detect_antigravity_cli().is_some()
    {
        found.push(AiAccount {
            id: "local-antigravity".into(),
            provider: AiProvider::Antigravity,
            alias: "Antigravity CLI".into(),
            enabled: true,
            ..AiAccount::default()
        });
    }
    found
}

fn detect_codex_local() -> Option<PathBuf> {
    let root = codex_root_dir()?;
    let auth = root.join("auth.json");
    if auth.is_file() || root.join("sessions").is_dir() {
        return Some(auth);
    }
    None
}

fn claude_code_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        return Some(dir);
    }
    Some(user_home_dir()?.join(".claude"))
}

fn claude_history_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
        out.push(appdata.join("Claude").join("plan-usage-history.json"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        out.push(local.join("Claude").join("plan-usage-history.json"));
        if let Ok(entries) = std::fs::read_dir(local.join("Claude-Data")) {
            for entry in entries.flatten() {
                out.push(entry.path().join("plan-usage-history.json"));
            }
        }
        if let Ok(entries) = std::fs::read_dir(local.join("Packages")) {
            for entry in entries.flatten() {
                let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if lower.starts_with("claude_") || lower.starts_with("anthropicpbc.claude_") {
                    out.push(
                        entry
                            .path()
                            .join("LocalCache")
                            .join("Roaming")
                            .join("Claude")
                            .join("plan-usage-history.json"),
                    );
                }
            }
        }
    }
    if let Some(cdir) = claude_code_dir() {
        out.push(cdir.join("peeko-usage.json"));
    }
    out
}

fn detect_claude_local() -> bool {
    if claude_cache::has_claude_cache_dir() {
        return true;
    }
    if claude_history_candidates().iter().any(|p| p.is_file()) {
        return true;
    }
    claude_code_dir()
        .map(|d| d.join("projects").is_dir())
        .unwrap_or(false)
}

fn detect_kimi_code_path() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("KIMI_CODE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
    {
        let p = custom.join("credentials").join("kimi-code.json");
        if p.is_file() {
            return Some(p);
        }
    }
    let home = user_home_dir()?;
    for rel in [
        ".kimi-code/credentials/kimi-code.json",
        ".kimi/credentials/kimi-code.json",
    ] {
        let p = home.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn detect_kiro_path() -> Option<PathBuf> {
    let home = user_home_dir()?;
    let p = home
        .join(".aws")
        .join("sso")
        .join("cache")
        .join("kiro-auth-token.json");
    p.is_file().then_some(p)
}

fn detect_opencode_path() -> Option<PathBuf> {
    let home = user_home_dir()?;
    let p = home
        .join(".local")
        .join("share")
        .join("opencode")
        .join("auth.json");
    p.is_file().then_some(p)
}

/// 解析 URL 中的主机名与是否回环地址，防止 `http://localhost.evil.com` 欺骗。
fn extract_url_host(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        ("http", r)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if authority.starts_with('[') {
        let end = authority.find(']')?;
        &authority[..=end]
    } else {
        authority.split(':').next()?
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme.to_string(), host.to_ascii_lowercase()))
}

fn is_exact_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// 按目标域名智能构造 HTTP 客户端链（禁用重定向，自动支持系统代理与直连回退，回环地址强制直连）。
pub(crate) fn build_quota_http_agents(url: &str) -> Vec<ureq::Agent> {
    let connect_timeout = Duration::from_secs(5);
    let read_timeout = Duration::from_secs(10);
    let total_timeout = Duration::from_secs(20);
    let make_direct = || {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(connect_timeout)
            .timeout_read(read_timeout)
            .timeout_write(Duration::from_secs(5))
            .timeout(total_timeout)
            .build()
    };

    let Some((_, host)) = extract_url_host(url) else {
        return vec![make_direct()];
    };
    if is_exact_loopback_host(&host) {
        return vec![make_direct()];
    }

    let domestic_direct_first = host.ends_with("deepseek.com")
        || host.ends_with("bigmodel.cn")
        || host.ends_with("minimax.cn")
        || host.ends_with("moonshot.cn")
        || host.ends_with("kimi.com")
        || host.ends_with("doubao.com")
        || host.ends_with("codebuddy.cn")
        || host.ends_with("workbuddy.cn")
        || host.ends_with(".cn");

    let proxy_agent = system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(connect_timeout)
                .timeout_read(read_timeout)
                .timeout_write(Duration::from_secs(5))
                .timeout(total_timeout)
                .proxy(proxy)
                .build()
        });

    match (domestic_direct_first, proxy_agent) {
        (true, Some(p)) => vec![make_direct(), p],
        (false, Some(p)) => vec![p, make_direct()],
        (_, None) => vec![make_direct()],
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FetchError {
    pub(crate) message: String,
    pub(crate) cooldown_secs: u64,
    pub(crate) status_code: Option<u16>,
}

impl FetchError {
    pub(crate) fn msg(s: impl Into<String>, cooldown_secs: u64) -> Self {
        Self {
            message: s.into(),
            cooldown_secs,
            status_code: None,
        }
    }

    pub(crate) fn with_status(code: u16, s: impl Into<String>, cooldown_secs: u64) -> Self {
        Self {
            message: s.into(),
            cooldown_secs,
            status_code: Some(code),
        }
    }

    fn is_auth_or_rate_stop(&self) -> bool {
        matches!(self.status_code, Some(401 | 402 | 403 | 429))
    }
}

fn call_get_json(url: &str, headers: &[(&str, &str)]) -> Result<serde_json::Value, FetchError> {
    let agents = build_quota_http_agents(url);
    let mut last_err = FetchError::msg("网络连接失败或超时", 30);
    for agent in agents {
        let mut req = agent
            .get(url)
            .set("Accept", "application/json")
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")));
        for &(k, v) in headers {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(resp) => return read_capped_json(resp),
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::msg("网络连接失败或超时", 30);
                continue;
            }
            Err(other) => return Err(map_ureq_error(other)),
        }
    }
    Err(last_err)
}

pub(crate) fn call_post_json(
    url: &str,
    headers: &[(&str, &str)],
    payload: &str,
) -> Result<serde_json::Value, FetchError> {
    let agents = build_quota_http_agents(url);
    let mut last_err = FetchError::msg("网络连接失败或超时", 30);
    for agent in agents {
        let mut req = agent
            .post(url)
            .set("Accept", "application/json")
            .set("User-Agent", concat!("Pawkit/", env!("CARGO_PKG_VERSION")));
        for &(k, v) in headers {
            req = req.set(k, v);
        }
        match req.send_string(payload) {
            Ok(resp) => return read_capped_json(resp),
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::msg("网络连接失败或超时", 30);
                continue;
            }
            Err(other) => return Err(map_ureq_error(other)),
        }
    }
    Err(last_err)
}

fn read_capped_json(resp: ureq::Response) -> Result<serde_json::Value, FetchError> {
    let status = resp.status();
    if (300..400).contains(&status) {
        return Err(FetchError::with_status(
            status,
            "接口发生重定向，为保护密钥已拦截，请检查站点地址",
            60,
        ));
    }
    if !(200..300).contains(&status) {
        return Err(FetchError::with_status(
            status,
            format!("接口返回异常状态 ({status})"),
            45,
        ));
    }
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_HTTP_BODY_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|_| FetchError::msg("读取响应超时或中断", 30))?;
    if buf.len() as u64 > MAX_HTTP_BODY_BYTES {
        return Err(FetchError::msg("响应数据体积超限，已安全中止", 60));
    }
    serde_json::from_slice(&buf).map_err(|_| FetchError::msg("响应数据非有效 JSON，请核对地址", 45))
}

pub(crate) fn map_ureq_error(err: ureq::Error) -> FetchError {
    match err {
        ureq::Error::Status(401, _) => {
            FetchError::with_status(401, "凭据无效或已过期，请更新密钥", 0)
        }
        ureq::Error::Status(402, _) => {
            FetchError::with_status(402, "账户余额不足或订阅已暂停 (402)", 60)
        }
        ureq::Error::Status(403, _) => {
            FetchError::with_status(403, "访问被拒绝或当前账号无此套餐", 45)
        }
        ureq::Error::Status(404, _) => {
            FetchError::with_status(404, "用量查询接口不存在，请核对地址", 60)
        }
        ureq::Error::Status(429, resp) => {
            let retry = resp
                .header("Retry-After")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(180)
                .clamp(30, 3600);
            // 检查是否为智谱 GLM 1309 套餐到期
            let mut body_buf = Vec::new();
            let _ = resp.into_reader().take(4096).read_to_end(&mut body_buf);
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body_buf) {
                if v.pointer("/error/code").and_then(|c| c.as_str()) == Some("1309") {
                    return FetchError::with_status(429, "当前 Coding 套餐已到期", 300);
                }
            }
            FetchError::with_status(429, "请求过于频繁 (429)，已自动退避", retry)
        }
        ureq::Error::Status(code, _) if code >= 500 => {
            FetchError::with_status(code, format!("服务端暂时繁忙 ({code})"), 60)
        }
        ureq::Error::Status(code, _) => {
            FetchError::with_status(code, format!("接口返回异常状态 ({code})"), 45)
        }
        ureq::Error::Transport(_) => FetchError::msg("网络连接失败或超时", 30),
    }
}

pub(crate) fn parse_num_flexible(val: &serde_json::Value) -> Option<f64> {
    val.as_f64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|v| v.is_finite())
}

pub(crate) fn parse_rfc3339_or_epoch(val: &serde_json::Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(f) = val.as_f64().filter(|f| f.is_finite()) {
        let n = f as i64;
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i64>() {
            return if n > 10_000_000_000 {
                Some(n / 1000)
            } else if n > 0 {
                Some(n)
            } else {
                None
            };
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp());
        }
    }
    None
}

fn window_label_from_secs(secs: i64, fallback: &str) -> String {
    if secs <= 0 {
        return fallback.to_string();
    }
    if secs % 86_400 == 0 {
        let days = secs / 86_400;
        if days == 1 {
            "今日".into()
        } else if days >= 28 && days <= 31 {
            "月度".into()
        } else {
            format!("{days}天")
        }
    } else if secs % 3600 == 0 {
        format!("{}小时", secs / 3600)
    } else {
        fallback.to_string()
    }
}

fn extract_jwt_account_id(token: &str) -> Option<String> {
    let payload_b64 = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(payload_b64))
        .ok()?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    json.pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// 收集最近 7 天内的 `.jsonl` 文件，全量按修改时间降序裁剪前 `96` 个，确保当天最新会话永不被旧文件挤掉。
fn collect_newest_jsonl_files(roots: &[PathBuf], cutoff_ts: i64, limit: usize) -> Vec<(PathBuf, i64)> {
    let mut all = Vec::new();
    for root in roots {
        if root.is_dir() {
            walk_jsonl_dir(root, cutoff_ts, 1024, &mut all);
        }
    }
    all.sort_by(|a, b| b.1.cmp(&a.1));
    all.truncate(limit);
    // 再按时间正序扫描，使最新 `rate_limits` 自然覆盖早期快照
    all.reverse();
    all
}

fn walk_jsonl_dir(dir: &Path, cutoff_ts: i64, scan_cap: usize, out: &mut Vec<(PathBuf, i64)>) {
    if out.len() >= scan_cap {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= scan_cap {
            break;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_jsonl_dir(&path, cutoff_ts, scan_cap, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if mtime >= cutoff_ts {
                out.push((path, mtime));
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct CodexTokenEvent {
    line_ts: Option<i64>,
    sig: (u64, u64, u64),
}

#[derive(Clone, Debug)]
struct CodexRateLimitSnapshot {
    line_ts: Option<i64>,
    windows: Vec<AiQuotaWindow>,
}

#[derive(Default)]
struct CodexSessionFileCache {
    cursor: TailCursor,
    parsed_offset: u64,
    token_events: Vec<CodexTokenEvent>,
    latest_rate_limit: Option<CodexRateLimitSnapshot>,
    #[cfg(test)]
    read_calls: u64,
    #[cfg(test)]
    bytes_read: u64,
}

#[derive(Default)]
struct ClaudeTokenFileCache {
    cursor: TailCursor,
    parsed_offset: u64,
    named: HashMap<String, (Option<i64>, u64)>,
    anon: Vec<(Option<i64>, u64)>,
    #[cfg(test)]
    read_calls: u64,
    #[cfg(test)]
    bytes_read: u64,
}

const MAX_LOCAL_CACHE_FILES: usize = 96;

static CODEX_SESSION_CACHE: LazyLock<Mutex<HashMap<PathBuf, CodexSessionFileCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static CLAUDE_TOKEN_CACHE: LazyLock<Mutex<HashMap<PathBuf, ClaudeTokenFileCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cap_local_cache_by_mtime<V>(
    cache: &mut HashMap<PathBuf, V>,
    mtime_of: impl Fn(&V) -> i64,
) {
    if cache.len() <= MAX_LOCAL_CACHE_FILES {
        return;
    }
    let mut entries: Vec<(i64, PathBuf)> = cache
        .iter()
        .map(|(p, v)| (mtime_of(v), p.clone()))
        .collect();
    entries.sort_by_key(|(ts, _)| *ts);
    let excess = entries.len() - MAX_LOCAL_CACHE_FILES;
    for (_, path) in entries.into_iter().take(excess) {
        cache.remove(&path);
    }
}

fn prune_local_provider_caches(cfg: &AiQuotaConfig) {
    let codex_enabled = cfg.enabled
        && cfg
            .accounts
            .iter()
            .any(|a| a.enabled && a.provider == AiProvider::Codex);
    if let Ok(mut cache) = CODEX_SESSION_CACHE.lock() {
        if !codex_enabled {
            cache.clear();
        } else {
            cap_local_cache_by_mtime(&mut cache, |entry| entry.cursor.mtime_ts);
        }
    }

    let claude_enabled = cfg.enabled
        && cfg
            .accounts
            .iter()
            .any(|a| a.enabled && a.provider == AiProvider::Claude);
    if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
        if !claude_enabled {
            cache.clear();
        } else {
            cap_local_cache_by_mtime(&mut cache, |entry| entry.cursor.mtime_ts);
        }
    }
}

fn parse_codex_jsonl_line(
    line: &str,
    token_events: &mut Vec<CodexTokenEvent>,
    latest_rate_limit: &mut Option<CodexRateLimitSnapshot>,
) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return;
    };
    let raw_ts = v.get("timestamp").and_then(parse_rfc3339_or_epoch);

    if let Some(last_usage) = v.pointer("/payload/info/last_token_usage") {
        let inp = last_usage
            .get("input_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0)
            .saturating_add(
                last_usage
                    .get("cache_write_input_tokens")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0),
            );
        let out_tok = last_usage
            .get("output_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let total = v
            .pointer("/payload/info/total_token_usage/total_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        if inp.saturating_add(out_tok) > 0 {
            token_events.push(CodexTokenEvent {
                line_ts: raw_ts,
                sig: (total, inp, out_tok),
            });
        }
    }

    if let Some(rl) = v.pointer("/payload/rate_limits") {
        let limit_id = rl.get("limit_id").and_then(|x| x.as_str()).unwrap_or("");
        if !limit_id.is_empty() && limit_id != "codex" {
            return;
        }
        let mut wins = Vec::new();
        for (key, def_lbl, def_secs) in [
            ("primary", "5小时", 18_000_i64),
            ("secondary", "7天", 604_800_i64),
        ] {
            if let Some(node) = rl.get(key) {
                let reset = node.get("resets_at").and_then(parse_rfc3339_or_epoch);
                if let Some(used) = node.get("used_percent").and_then(parse_num_flexible) {
                    let secs = node
                        .get("window_minutes")
                        .and_then(|m| m.as_i64())
                        .map(|m| m * 60)
                        .unwrap_or(def_secs);
                    wins.push(AiQuotaWindow {
                        label: window_label_from_secs(secs, def_lbl),
                        window_secs: Some(secs),
                        remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
                        reset_at_ts: reset,
                        count_detail: None,
                    });
                }
            }
        }
        if !wins.is_empty() {
            *latest_rate_limit = Some(CodexRateLimitSnapshot {
                line_ts: raw_ts,
                windows: wins,
            });
        }
    }
}

fn scan_codex_local_sessions_in_roots(
    roots: &[PathBuf],
    now_ts: i64,
    today_start: i64,
    cache: &mut HashMap<PathBuf, CodexSessionFileCache>,
) -> (Option<AiLocalTokenSummary>, Vec<AiQuotaWindow>) {
    let week_cutoff = now_ts - 7 * 86_400;
    let files = collect_newest_jsonl_files(roots, week_cutoff, 96);

    let active_paths: HashSet<&PathBuf> = files.iter().map(|(p, _)| p).collect();
    cache.retain(|path, _| active_paths.contains(path));

    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;
    let mut seen_digests = HashSet::new();
    let mut fallback_windows = Vec::new();
    let codex_needles: [&[u8]; 2] = [b"token_count", b"rate_limits"];
    let tail_opts = TailOptions {
        max_line_bytes: MAX_JSONL_LINE_BYTES,
        cold_tail_window_bytes: None,
        emit_unterminated_eof: true,
    };

    for (path, _) in &files {
        let entry = cache.entry(path.clone()).or_default();
        let mut batch_tokens = Vec::new();
        let mut batch_latest_rate_limit: Option<CodexRateLimitSnapshot> = None;
        match tail_jsonl_incremental(path, &mut entry.cursor, tail_opts, &codex_needles, |line| {
            parse_codex_jsonl_line(line, &mut batch_tokens, &mut batch_latest_rate_limit);
        }) {
            Ok(outcome) => {
                if outcome.reset_occurred {
                    entry.token_events.clear();
                    entry.latest_rate_limit = None;
                }
                entry.token_events.extend(batch_tokens);
                if let Some(snap) = batch_latest_rate_limit {
                    entry.latest_rate_limit = Some(snap);
                }
                #[cfg(test)]
                if outcome.bytes_read > 0 || outcome.reset_occurred {
                    entry.read_calls += 1;
                    entry.bytes_read += outcome.bytes_read;
                }
                entry.parsed_offset = outcome.committed_offset;
            }
            Err(_) => {
                cache.remove(path);
                continue;
            }
        }

        let Some(entry) = cache.get(path) else {
            continue;
        };
        for ev in &entry.token_events {
            let line_ts = ev.line_ts.unwrap_or(entry.cursor.mtime_ts);
            if line_ts < week_cutoff {
                continue;
            }
            if seen_digests.insert(ev.sig) {
                let sum = ev.sig.1.saturating_add(ev.sig.2);
                week_tokens = week_tokens.saturating_add(sum);
                if line_ts >= today_start {
                    today_tokens = today_tokens.saturating_add(sum);
                }
            }
        }
        if let Some(snap) = &entry.latest_rate_limit {
            let line_ts = snap.line_ts.unwrap_or(entry.cursor.mtime_ts);
            if line_ts >= week_cutoff {
                let active: Vec<AiQuotaWindow> = snap
                    .windows
                    .iter()
                    .filter(|w| !w.reset_at_ts.is_some_and(|t| t <= now_ts))
                    .cloned()
                    .collect();
                if !active.is_empty() {
                    fallback_windows = active;
                }
            }
        }
    }

    let summary = (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
    });
    (summary, fallback_windows)
}

fn scan_codex_local_sessions(now_ts: i64) -> (Option<AiLocalTokenSummary>, Vec<AiQuotaWindow>) {
    let Some(root) = codex_root_dir() else {
        if let Ok(mut cache) = CODEX_SESSION_CACHE.lock() {
            cache.clear();
        }
        return (None, Vec::new());
    };
    let roots = vec![root.join("sessions"), root.join("archived_sessions")];
    let today_start = Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| Local.from_local_datetime(&ndt).single())
        .map(|dt| dt.timestamp())
        .unwrap_or(now_ts - 43_200);
    let mut cache = CODEX_SESSION_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    scan_codex_local_sessions_in_roots(&roots, now_ts, today_start, &mut cache)
}

fn parse_claude_jsonl_line(
    line: &str,
    named: &mut HashMap<String, (Option<i64>, u64)>,
    anon: &mut Vec<(Option<i64>, u64)>,
) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return;
    };
    if let Some(kind) = v.get("type").and_then(|x| x.as_str()) {
        if kind != "assistant" {
            return;
        }
    }
    let Some(usage) = v.pointer("/message/usage") else {
        return;
    };
    let total = usage
        .get("input_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0)
        .saturating_add(
            usage
                .get("cache_read_input_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        )
        .saturating_add(
            usage
                .get("cache_creation_input_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        )
        .saturating_add(
            usage
                .get("output_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
        );
    if total == 0 {
        return;
    }
    let raw_ts = v.get("timestamp").and_then(parse_rfc3339_or_epoch);
    if let Some(msg_id) = v
        .pointer("/message/id")
        .or_else(|| v.get("uuid"))
        .and_then(|x| x.as_str())
    {
        match named.get_mut(msg_id) {
            Some(existing) => {
                if total > existing.1 {
                    *existing = (raw_ts, total);
                }
            }
            None => {
                named.insert(msg_id.to_string(), (raw_ts, total));
            }
        }
    } else {
        anon.push((raw_ts, total));
    }
}

fn scan_claude_local_tokens_in_roots(
    roots: &[PathBuf],
    now_ts: i64,
    today_start: i64,
    cache: &mut HashMap<PathBuf, ClaudeTokenFileCache>,
) -> Option<AiLocalTokenSummary> {
    let week_cutoff = now_ts - 7 * 86_400;
    let files = collect_newest_jsonl_files(roots, week_cutoff, 96);

    let active_paths: HashSet<&PathBuf> = files.iter().map(|(p, _)| p).collect();
    cache.retain(|path, _| active_paths.contains(path));

    let claude_needles: [&[u8]; 1] = [b"\"usage\""];
    let tail_opts = TailOptions {
        max_line_bytes: MAX_JSONL_LINE_BYTES,
        cold_tail_window_bytes: None,
        emit_unterminated_eof: true,
    };

    for (path, _) in &files {
        let entry = cache.entry(path.clone()).or_default();
        let mut batch_named: HashMap<String, (Option<i64>, u64)> = HashMap::new();
        let mut batch_anon: Vec<(Option<i64>, u64)> = Vec::new();
        match tail_jsonl_incremental(path, &mut entry.cursor, tail_opts, &claude_needles, |line| {
            parse_claude_jsonl_line(line, &mut batch_named, &mut batch_anon);
        }) {
            Ok(outcome) => {
                if outcome.reset_occurred {
                    entry.named.clear();
                    entry.anon.clear();
                }
                for (msg_id, (raw_ts, total)) in batch_named {
                    match entry.named.get_mut(&msg_id) {
                        Some(existing) => {
                            if total > existing.1 {
                                *existing = (raw_ts, total);
                            }
                        }
                        None => {
                            entry.named.insert(msg_id, (raw_ts, total));
                        }
                    }
                }
                entry.anon.extend(batch_anon);
                #[cfg(test)]
                if outcome.bytes_read > 0 || outcome.reset_occurred {
                    entry.read_calls += 1;
                    entry.bytes_read += outcome.bytes_read;
                }
                entry.parsed_offset = outcome.committed_offset;
            }
            Err(_) => {
                cache.remove(path);
            }
        }
    }

    let mut by_msg: HashMap<&str, (i64, u64)> = HashMap::new();
    let mut today_tokens = 0u64;
    let mut week_tokens = 0u64;

    for (path, _) in &files {
        let Some(entry) = cache.get(path) else {
            continue;
        };
        for (msg_id, &(raw_ts, total)) in &entry.named {
            let ts = raw_ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            let slot = by_msg.entry(msg_id.as_str()).or_insert((ts, total));
            if total > slot.1 {
                *slot = (ts, total);
            }
        }
        for &(raw_ts, total) in &entry.anon {
            let ts = raw_ts.unwrap_or(entry.cursor.mtime_ts);
            if ts < week_cutoff {
                continue;
            }
            week_tokens = week_tokens.saturating_add(total);
            if ts >= today_start {
                today_tokens = today_tokens.saturating_add(total);
            }
        }
    }

    for (ts, tok) in by_msg.values() {
        week_tokens = week_tokens.saturating_add(*tok);
        if *ts >= today_start {
            today_tokens = today_tokens.saturating_add(*tok);
        }
    }
    (week_tokens > 0).then_some(AiLocalTokenSummary {
        today_tokens,
        week_tokens,
    })
}

fn scan_claude_local_tokens(now_ts: i64) -> Option<AiLocalTokenSummary> {
    let Some(base) = claude_code_dir() else {
        if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
            cache.clear();
        }
        return None;
    };
    let projects = base.join("projects");
    if !projects.is_dir() {
        if let Ok(mut cache) = CLAUDE_TOKEN_CACHE.lock() {
            cache.clear();
        }
        return None;
    }
    let today_start = Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|ndt| Local.from_local_datetime(&ndt).single())
        .map(|dt| dt.timestamp())
        .unwrap_or(now_ts - 43_200);
    let mut cache = CLAUDE_TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    scan_claude_local_tokens_in_roots(&[projects], now_ts, today_start, &mut cache)
}

fn fetch_codex(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let (local_tokens, fallback_wins) = scan_codex_local_sessions(now_ts);
    let Some(auth_path) = detect_codex_local() else {
        return Err(FetchError::msg("未检测到 ~/.codex/auth.json 登录文件", 0));
    };
    if !auth_path.is_file() {
        if !fallback_wins.is_empty() {
            return Ok(AiAccountSnapshot {
                plan: "本地会话".into(),
                updated_at_ts: now_ts,
                windows: fallback_wins,
                wallet: None,
                local_tokens,
            });
        }
        return Err(FetchError::msg("未检测到 ~/.codex/auth.json 登录文件", 0));
    }
    let raw =
        read_utf8_trimmed_bom(&auth_path).map_err(|_| FetchError::msg("读取 Codex 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Codex 凭据格式无效", 30))?;
    let token = json
        .pointer("/tokens/access_token")
        .or_else(|| json.pointer("/auth_json/tokens/access_token"))
        .or_else(|| json.get("access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Codex 尚未登录账号", 0))?;
    let account_id = json
        .pointer("/tokens/account_id")
        .or_else(|| json.get("account_id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| extract_jwt_account_id(token));

    let auth_hdr = format!("Bearer {}", token.trim());
    let mut hdrs = vec![
        ("Authorization", auth_hdr.as_str()),
        ("User-Agent", "codex-cli/Pawkit"),
    ];
    let acc_owned = account_id.unwrap_or_default();
    if !acc_owned.is_empty() {
        hdrs.push(("ChatGPT-Account-Id", acc_owned.as_str()));
    }

    match call_get_json("https://chatgpt.com/backend-api/wham/usage", &hdrs) {
        Ok(body) => {
            let plan = body
                .get("plan_type")
                .and_then(|v| v.as_str())
                .map(prettify_plan_name)
                .unwrap_or_else(|| "Plus".into());
            let mut windows = Vec::new();
            if let Some(pw) = body.pointer("/rate_limit/primary_window") {
                if let Some(win) = parse_wham_window(pw, "5小时", 18_000, now_ts) {
                    windows.push(win);
                }
            }
            if let Some(sw) = body.pointer("/rate_limit/secondary_window") {
                if let Some(win) = parse_wham_window(sw, "7天", 604_800, now_ts) {
                    windows.push(win);
                }
            }
            if windows.is_empty() && !fallback_wins.is_empty() {
                windows = fallback_wins;
            }
            Ok(AiAccountSnapshot {
                plan,
                updated_at_ts: now_ts,
                windows,
                wallet: None,
                local_tokens,
            })
        }
        Err(e) => {
            // 仅在网络不可达时使用新鲜本地会话回退；401/403 明确上报登录过期
            if !e.is_auth_or_rate_stop() && !fallback_wins.is_empty() {
                Ok(AiAccountSnapshot {
                    plan: "离线会话".into(),
                    updated_at_ts: now_ts,
                    windows: fallback_wins,
                    wallet: None,
                    local_tokens,
                })
            } else {
                Err(e)
            }
        }
    }
}

fn parse_wham_window(
    w: &serde_json::Value,
    default_label: &str,
    default_secs: i64,
    now_ts: i64,
) -> Option<AiQuotaWindow> {
    let used = parse_num_flexible(w.get("used_percent")?)? as f32;
    let secs = w
        .get("limit_window_seconds")
        .and_then(|v| v.as_i64())
        .unwrap_or(default_secs);
    let reset_at = w
        .get("reset_at")
        .and_then(parse_rfc3339_or_epoch)
        .or_else(|| {
            w.get("reset_after_seconds")
                .and_then(|v| v.as_i64())
                .map(|after| now_ts + after.max(0))
        });
    Some(AiQuotaWindow {
        label: window_label_from_secs(secs, default_label),
        window_secs: Some(secs),
        remaining_pct: (100.0 - used).clamp(0.0, 100.0),
        reset_at_ts: reset_at,
        count_detail: None,
    })
}

/// 解析 Claude 本地 JSON 快照（严格遵守 `u.fh`/`u.sd` `0..=100` 百分比刻度并过滤过期 `resets_at`）。
fn parse_claude_history_value(v: &serde_json::Value, now_ts: i64) -> Option<(i64, Vec<AiQuotaWindow>)> {
    // 1. Claude Desktop `plan-usage-history.json` (`version == 2`, `samples[]`)
    if let Some(samples) = v.get("samples").and_then(|s| s.as_array()) {
        if v.get("version").and_then(|ver| ver.as_i64()).unwrap_or(2) == 2 {
            let best = samples
                .iter()
                .filter_map(|item| {
                    let t = item.get("t").and_then(parse_rfc3339_or_epoch)?;
                    (t > 0 && t <= now_ts + 300).then_some((t, item))
                })
                .max_by_key(|(t, _)| *t);

            if let Some((sample_ts, last)) = best {
                let mut wins = Vec::new();
                for (ptr, label, secs) in [
                    ("/u/fh", "5小时", 18_000_i64),
                    ("/u/sd", "7天", 604_800_i64),
                ] {
                    if let Some(u) = last
                        .pointer(ptr)
                        .and_then(parse_num_flexible)
                        .filter(|&u| (0.0..=100.0).contains(&u))
                    {
                        wins.push(AiQuotaWindow {
                            label: label.into(),
                            window_secs: Some(secs),
                            remaining_pct: (100.0 - u as f32).clamp(0.0, 100.0),
                            reset_at_ts: None,
                            count_detail: None,
                        });
                    }
                }
                if !wins.is_empty() {
                    return Some((sample_ts, wins));
                }
            }
        }
    }

    // 2. Claude Code statusLine 采集 JSON (`rate_limits.{five_hour, seven_day}`)
    if let Some(rl) = v.get("rate_limits") {
        let sample_ts = v
            .get("at")
            .or_else(|| v.get("updated_at"))
            .and_then(parse_rfc3339_or_epoch)
            .filter(|&t| t > 0 && t <= now_ts + 300)?;
        let mut wins = Vec::new();
        for (key, label, secs) in [
            ("five_hour", "5小时", 18_000_i64),
            ("seven_day", "7天", 604_800_i64),
        ] {
            if let Some(node) = rl.get(key) {
                let reset_at = node.get("resets_at").and_then(parse_rfc3339_or_epoch);
                if reset_at.is_some_and(|t| t <= now_ts) {
                    continue;
                }
                if let Some(used) = node
                    .get("used_percentage")
                    .or_else(|| node.get("utilization"))
                    .and_then(parse_num_flexible)
                    .filter(|&u| (0.0..=100.0).contains(&u))
                {
                    wins.push(AiQuotaWindow {
                        label: label.into(),
                        window_secs: Some(secs),
                        remaining_pct: (100.0 - used as f32).clamp(0.0, 100.0),
                        reset_at_ts: reset_at,
                        count_detail: None,
                    });
                }
            }
        }
        if !wins.is_empty() {
            return Some((sample_ts, wins));
        }
    }
    None
}

fn extract_claude_history_org(v: &serde_json::Value, now_ts: i64) -> Option<String> {
    let samples = v.get("samples")?.as_array()?;
    samples
        .iter()
        .filter_map(|item| {
            let t = item.get("t").and_then(parse_rfc3339_or_epoch)?;
            let org = item.get("org").and_then(|o| o.as_str())?.trim();
            (t > 0 && t <= now_ts + 300 && !org.is_empty()).then_some((t, org.to_string()))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, org)| org)
}

fn merge_claude_local_sources(
    cache_snap: Option<claude_cache::ClaudeCacheSnapshot>,
    history_snap: Option<(i64, Vec<AiQuotaWindow>)>,
    local_tokens: Option<AiLocalTokenSummary>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    // 优先采用 Claude Desktop Chromium `Cache_Data` 新鲜窗口（含真实剩余 % 与官方重置时间），
    // 同时始终保留 `~/.claude` 本地 JSONL Token 统计作为补充元数据或降级回退。
    if let Some(cache) = cache_snap {
        let history_has_resets = history_snap
            .as_ref()
            .is_some_and(|(_, ws)| ws.iter().any(|w| w.reset_at_ts.is_some()));
        let prefer_cache = history_snap.as_ref().is_none_or(|(hist_ts, _)| {
            cache.updated_at_ts >= *hist_ts - 60 || !history_has_resets
        });
        if prefer_cache {
            return Ok(AiAccountSnapshot {
                plan: "Desktop 缓存".into(),
                updated_at_ts: cache.updated_at_ts,
                windows: cache.windows,
                wallet: None,
                local_tokens,
            });
        }
    }

    if let Some((sample_ts, windows)) = history_snap {
        return Ok(AiAccountSnapshot {
            plan: "本地记录".into(),
            updated_at_ts: sample_ts,
            windows,
            wallet: None,
            local_tokens,
        });
    }
    if let Some(tokens) = local_tokens {
        // 严禁伪造虚假 100% 窗口：仅诚实上报本机 Token 统计
        return Ok(AiAccountSnapshot {
            plan: "本机会话".into(),
            updated_at_ts: now_ts,
            windows: Vec::new(),
            wallet: None,
            local_tokens: Some(tokens),
        });
    }
    Err(FetchError::msg(
        "未检测到本机 Claude 用量缓存、历史记录或会话目录",
        0,
    ))
}

fn fetch_claude_local(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let local_tokens = scan_claude_local_tokens(now_ts);
    let mut newest_history: Option<(i64, Vec<AiQuotaWindow>)> = None;
    let mut latest_org: Option<(i64, String)> = None;

    for path in claude_history_candidates() {
        let Ok(raw) = read_utf8_trimmed_bom(&path) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let Some((sample_ts, wins)) = parse_claude_history_value(&v, now_ts) {
            if let Some(org) = extract_claude_history_org(&v, now_ts) {
                if latest_org.as_ref().is_none_or(|(t, _)| sample_ts >= *t) {
                    latest_org = Some((sample_ts, org));
                }
            }
            if newest_history.as_ref().is_none_or(|(t, _)| sample_ts >= *t) {
                newest_history = Some((sample_ts, wins));
            }
        }
    }

    let org_hint = latest_org.as_ref().map(|(_, o)| o.as_str());
    let cache_snap = claude_cache::read_latest_claude_cache(org_hint, now_ts)
        .or_else(|| org_hint.and_then(|_| claude_cache::read_latest_claude_cache(None, now_ts)));

    merge_claude_local_sources(cache_snap, newest_history, local_tokens, now_ts)
}

fn parse_kimi_usages_body(body: &serde_json::Value, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let mut windows = Vec::new();
    let root = body.get("usages").unwrap_or(body);
    for (key, label, secs) in [
        ("limit_5h", "5小时", 18_000_i64),
        ("limit_7d", "7天", 604_800_i64),
        ("limit_month_total", "月度", 2_592_000_i64),
    ] {
        if let Some(node) = root.get(key) {
            if let Some(win) = parse_ratio_window(node, label, secs) {
                windows.push(win);
            }
        }
    }
    if windows.is_empty() {
        if let Some(u) = body.get("usage") {
            if let Some(win) = parse_ratio_window(u, "7天", 604_800) {
                windows.push(win);
            }
        }
        if let Some(arr) = body.get("limits").and_then(|x| x.as_array()) {
            for (idx, item) in arr.iter().take(3).enumerate() {
                let detail = item.get("detail").unwrap_or(item);
                let dur = item
                    .pointer("/window/duration")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(if idx == 0 { 5 } else { 168 });
                let unit = item
                    .pointer("/window/timeUnit")
                    .and_then(|v| v.as_str())
                    .unwrap_or("HOUR");
                let secs = if unit.contains("DAY") {
                    dur * 86_400
                } else if unit.contains("MIN") {
                    dur * 60
                } else {
                    dur * 3600
                };
                let label = window_label_from_secs(secs, if idx == 0 { "5小时" } else { "周度" });
                if let Some(win) = parse_ratio_window(detail, &label, secs) {
                    windows.push(win);
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("Kimi Code 未返回有效套餐窗口", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Coding".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

fn fetch_kimi_code(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let path = detect_kimi_code_path()
        .ok_or_else(|| FetchError::msg("未检测到 ~/.kimi-code 登录凭据", 0))?;
    let raw =
        read_utf8_trimmed_bom(&path).map_err(|_| FetchError::msg("读取 Kimi 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Kimi 凭据格式无效", 30))?;
    let token = json
        .get("access_token")
        .or_else(|| json.pointer("/token/access_token"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Kimi Code 尚未登录", 0))?;

    let auth = format!("Bearer {}", token.trim());
    let hdrs = [("Authorization", auth.as_str())];
    let body = call_get_json("https://api.kimi.com/coding/v1/usages", &hdrs)
        .or_else(|e| {
            if e.status_code == Some(401) || e.status_code == Some(403) {
                call_get_json("https://api.kimi.ai/coding/v1/usages", &hdrs)
            } else {
                Err(e)
            }
        })?;
    parse_kimi_usages_body(&body, now_ts)
}

fn parse_ratio_window(node: &serde_json::Value, label: &str, secs: i64) -> Option<AiQuotaWindow> {
    let limit = node
        .get("limit")
        .or_else(|| node.get("total"))
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);
    let remaining = node.get("remaining").and_then(parse_num_flexible);
    let used = node.get("used").and_then(parse_num_flexible);

    let pct = if let (Some(rem), Some(lim)) = (remaining, limit) {
        ((rem / lim) * 100.0).clamp(0.0, 100.0) as f32
    } else if let (Some(u), Some(lim)) = (used, limit) {
        ((1.0 - u / lim) * 100.0).clamp(0.0, 100.0) as f32
    } else if let Some(ratio) = node.get("used_ratio").and_then(parse_num_flexible) {
        ((1.0 - ratio) * 100.0).clamp(0.0, 100.0) as f32
    } else if let Some(rem_ratio) = node.get("remaining_ratio").and_then(parse_num_flexible) {
        (rem_ratio * 100.0).clamp(0.0, 100.0) as f32
    } else {
        let p = node
            .get("remaining_percent")
            .and_then(parse_num_flexible)
            .map(|v| v as f32)
            .or_else(|| {
                node.get("used_percent")
                    .or_else(|| node.get("percentage"))
                    .or_else(|| node.get("percent"))
                    .and_then(parse_num_flexible)
                    .map(|u| 100.0 - u as f32)
            })?;
        p.clamp(0.0, 100.0)
    };
    let reset_at = node
        .get("reset_time")
        .or_else(|| node.get("resetTime"))
        .or_else(|| node.get("resetsAt"))
        .or_else(|| node.get("resets_at"))
        .or_else(|| node.get("reset_at"))
        .and_then(parse_rfc3339_or_epoch);
    Some(AiQuotaWindow {
        label: label.to_string(),
        window_secs: Some(secs),
        remaining_pct: pct,
        reset_at_ts: reset_at,
        count_detail: None,
    })
}

fn fetch_kiro(now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let path =
        detect_kiro_path().ok_or_else(|| FetchError::msg("未检测到 Kiro 登录缓存文件", 0))?;
    let raw =
        read_utf8_trimmed_bom(&path).map_err(|_| FetchError::msg("读取 Kiro 凭据失败", 30))?;
    let json: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| FetchError::msg("Kiro 凭据格式无效", 30))?;
    let token = json
        .get("accessToken")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| FetchError::msg("Kiro 登录令牌为空", 0))?;
    let profile_arn = json
        .get("profileArn")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let region = json
        .get("region")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| profile_arn.and_then(|arn| arn.split(':').nth(3)))
        .unwrap_or("us-east-1");
    let endpoint = if region == "eu-central-1" {
        "https://q.eu-central-1.amazonaws.com/"
    } else {
        "https://codewhisperer.us-east-1.amazonaws.com/"
    };
    let payload = match profile_arn {
        Some(arn) => serde_json::json!({ "profileArn": arn }),
        None => serde_json::json!({}),
    };
    let auth = format!("Bearer {}", token.trim());
    let body = call_post_json(
        endpoint,
        &[
            (
                "X-Amz-Target",
                "AmazonCodeWhispererService.GetUsageLimits",
            ),
            ("Content-Type", "application/x-amz-json-1.0"),
            ("Authorization", auth.as_str()),
        ],
        &payload.to_string(),
    )?;

    let top_reset = body.get("nextDateReset").and_then(parse_rfc3339_or_epoch);
    let plan = body
        .pointer("/subscriptionInfo/subscriptionTitle")
        .and_then(|v| v.as_str())
        .unwrap_or("Kiro")
        .to_string();

    let mut windows = Vec::new();
    if let Some(list) = body.get("usageBreakdownList").and_then(|v| v.as_array()) {
        for item in list {
            let item_reset = item
                .get("nextDateReset")
                .and_then(parse_rfc3339_or_epoch)
                .or(top_reset);
            let limit = item
                .get("usageLimitWithPrecision")
                .or_else(|| item.get("usageLimit"))
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            let used = item
                .get("currentUsageWithPrecision")
                .or_else(|| item.get("currentUsage"))
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            if limit > 0.0 {
                let rem = (limit - used).max(0.0);
                let pct = ((rem / limit) * 100.0).clamp(0.0, 100.0) as f32;
                let lbl = item
                    .get("displayName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("月度点数")
                    .to_string();
                windows.push(AiQuotaWindow {
                    label: lbl,
                    window_secs: Some(2_592_000),
                    remaining_pct: pct,
                    reset_at_ts: item_reset,
                    count_detail: Some((rem, limit, "点".into())),
                });
            }
            if let Some(trial) = item.get("freeTrialInfo") {
                if trial
                    .get("freeTrialStatus")
                    .and_then(|s| s.as_str())
                    .is_none_or(|s| s.eq_ignore_ascii_case("ACTIVE"))
                {
                    let t_lim = trial
                        .get("usageLimitWithPrecision")
                        .or_else(|| trial.get("usageLimit"))
                        .and_then(parse_num_flexible)
                        .unwrap_or(0.0);
                    let t_used = trial
                        .get("currentUsageWithPrecision")
                        .or_else(|| trial.get("currentUsage"))
                        .and_then(parse_num_flexible)
                        .unwrap_or(0.0);
                    if t_lim > 0.0 {
                        let rem = (t_lim - t_used).max(0.0);
                        windows.push(AiQuotaWindow {
                            label: "试用赠额".into(),
                            window_secs: Some(1_209_600),
                            remaining_pct: ((rem / t_lim) * 100.0).clamp(0.0, 100.0) as f32,
                            reset_at_ts: trial
                                .get("freeTrialExpiry")
                                .and_then(parse_rfc3339_or_epoch),
                            count_detail: Some((rem, t_lim, "点".into())),
                        });
                    }
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("Kiro 未返回有效额度池明细", 45));
    }
    Ok(AiAccountSnapshot {
        plan,
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

fn parse_opencode_go_body(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let usage = body.get("usage").unwrap_or(body);
    let mut windows = Vec::new();
    for (keys, label, secs) in [
        (&["rolling", "five_hour", "limit_5h"][..], "5小时", 18_000_i64),
        (&["weekly", "seven_day", "limit_7d"][..], "7天", 604_800_i64),
        (&["monthly", "limit_month"][..], "月度", 2_592_000_i64),
    ] {
        for k in keys {
            if let Some(node) = usage.get(*k) {
                if let Some(win) = parse_ratio_window(node, label, secs) {
                    windows.push(win);
                    break;
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("OpenCode Go 未返回有效窗口", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Go".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

fn fetch_opencode_go(
    key_or_local: Option<&str>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let token = if let Some(k) = key_or_local.filter(|s| !s.trim().is_empty()) {
        k.trim().to_string()
    } else {
        let path = detect_opencode_path()
            .ok_or_else(|| FetchError::msg("未检测到 OpenCode 登录文件", 0))?;
        let raw = read_utf8_trimmed_bom(&path)
            .map_err(|_| FetchError::msg("读取 OpenCode 凭据失败", 30))?;
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| FetchError::msg("OpenCode 凭据格式无效", 30))?;
        json.pointer("/opencode-go/key")
            .or_else(|| json.pointer("/opencode/key"))
            .or_else(|| json.pointer("/opencode/access"))
            .or_else(|| json.get("key"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .ok_or_else(|| FetchError::msg("OpenCode 未配置 Go 套餐凭据", 0))?
    };

    let auth = format!("Bearer {}", token.trim());
    let body = call_get_json(
        "https://opencode.ai/zen/go/v1/usage",
        &[
            ("Authorization", auth.as_str()),
            ("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) OpenCode/Pawkit"),
        ],
    )?;
    parse_opencode_go_body(&body, now_ts)
}

fn fetch_deepseek(api_key: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(
        "https://api.deepseek.com/user/balance",
        &[("Authorization", auth.as_str())],
    )?;
    let is_avail = body
        .get("is_available")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let infos = body
        .get("balance_infos")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("DeepSeek 未返回余额明细", 45))?;

    // 优先选余额 > 0 的币种（CNY 优先），否则回退 CNY 或首项
    let chosen = infos
        .iter()
        .find(|i| {
            i.get("currency").and_then(|c| c.as_str()) == Some("CNY")
                && i.get("total_balance")
                    .and_then(parse_num_flexible)
                    .unwrap_or(0.0)
                    > 0.0
        })
        .or_else(|| {
            infos.iter().find(|i| {
                i.get("total_balance")
                    .and_then(parse_num_flexible)
                    .unwrap_or(0.0)
                    > 0.0
            })
        })
        .or_else(|| {
            infos
                .iter()
                .find(|i| i.get("currency").and_then(|c| c.as_str()) == Some("CNY"))
        })
        .or_else(|| infos.first())
        .ok_or_else(|| FetchError::msg("DeepSeek 账户余额为空", 45))?;

    let currency = chosen
        .get("currency")
        .and_then(|v| v.as_str())
        .unwrap_or("CNY");
    let symbol = if currency.eq_ignore_ascii_case("USD") {
        "$"
    } else {
        "¥"
    };
    let total = chosen
        .get("total_balance")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("DeepSeek 余额数值无效", 45))?;
    let granted = chosen
        .get("granted_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);
    let topped_up = chosen
        .get("topped_up_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v != 0.0);

    Ok(AiAccountSnapshot {
        plan: if is_avail {
            "API 钱包".into()
        } else {
            "余额耗尽".into()
        },
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: symbol.into(),
            remaining: total,
            granted,
            topped_up,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

fn parse_glm_body(body: &serde_json::Value, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("success") == Some(&serde_json::Value::Bool(false)) {
        let msg = body
            .get("msg")
            .or_else(|| body.pointer("/error/message"))
            .and_then(|v| v.as_str())
            .unwrap_or("GLM 接口鉴权或状态异常");
        return Err(FetchError::msg(msg, 45));
    }
    if let Some(code) = body.get("code").and_then(|c| c.as_i64()) {
        if code != 0 && code != 200 {
            return Err(FetchError::msg(format!("GLM 返回业务错误 ({code})"), 45));
        }
    }
    let limits = body
        .pointer("/data/limits")
        .or_else(|| body.get("limits"))
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("GLM 未返回套餐配额列表", 45))?;
    let level = body
        .pointer("/data/level")
        .and_then(|v| v.as_str())
        .map(prettify_plan_name)
        .unwrap_or_else(|| "Coding Plan".into());

    let mut coding_windows = Vec::new();
    let mut tool_windows = Vec::new();
    for item in limits {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let unit = item.get("unit").and_then(|v| v.as_i64()).unwrap_or(3);
        let number = item.get("number").and_then(|v| v.as_i64()).unwrap_or(5).max(1);
        let reset_ts = item.get("nextResetTime").and_then(parse_rfc3339_or_epoch);

        let total = item.get("usage").and_then(parse_num_flexible).unwrap_or(0.0);
        let current = item
            .get("currentValue")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let used_pct_opt = item
            .get("percentage")
            .and_then(parse_num_flexible)
            .map(|p| p as f32)
            .or_else(|| (total > 0.0).then(|| ((current / total) * 100.0) as f32));

        match kind {
            "TOKENS_LIMIT" | "CREDIT_LIMIT" => {
                let Some(used_pct) = used_pct_opt else {
                    continue;
                };
                let secs = match unit {
                    1 => number * 86_400,
                    5 => number * 60,
                    6 => 604_800,
                    _ => number * 3600,
                };
                let label = window_label_from_secs(secs, &format!("{number}小时"));
                coding_windows.push(AiQuotaWindow {
                    label,
                    window_secs: Some(secs),
                    remaining_pct: (100.0 - used_pct).clamp(0.0, 100.0),
                    reset_at_ts: reset_ts,
                    count_detail: None,
                });
            }
            "TIME_LIMIT" if total > 0.0 => {
                let rem = (total - current).max(0.0);
                let used_pct = used_pct_opt.unwrap_or(((current / total) * 100.0) as f32);
                tool_windows.push(AiQuotaWindow {
                    label: "工具调用".into(),
                    window_secs: Some(2_592_000),
                    remaining_pct: (100.0 - used_pct).clamp(0.0, 100.0),
                    reset_at_ts: reset_ts,
                    count_detail: Some((rem, total, "次".into())),
                });
            }
            _ => {}
        }
    }
    if coding_windows.len() < 2 {
        coding_windows.extend(tool_windows.into_iter().take(2 - coding_windows.len()));
    }
    if coding_windows.is_empty() {
        return Err(FetchError::msg("当前账号暂无生效的 GLM Coding 套餐", 45));
    }
    Ok(AiAccountSnapshot {
        plan: level,
        updated_at_ts: now_ts,
        windows: coding_windows,
        wallet: None,
        local_tokens: None,
    })
}

fn fetch_glm(api_key: &str, region: AiRegion, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let url = match region {
        AiRegion::Cn => "https://open.bigmodel.cn/api/monitor/usage/quota/limit",
        AiRegion::Global => "https://api.z.ai/api/monitor/usage/quota/limit",
    };
    let body = call_get_json(url, &[("Authorization", api_key.trim())])?;
    parse_glm_body(&body, now_ts)
}

fn parse_minimax_body(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if let Some(code) = body
        .pointer("/base_resp/status_code")
        .and_then(|c| c.as_i64())
    {
        if code != 0 {
            let msg = if code == 1004 || code == 2049 {
                "MiniMax API Key 无效或选错国内/国际站点"
            } else {
                "MiniMax 接口返回状态异常"
            };
            return Err(FetchError::msg(msg, 30));
        }
    }
    let models = body
        .get("model_remains")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::msg("MiniMax 未返回套餐余量", 45))?;

    // 优先取 `general` 或 `MiniMax-M*` 编程主池，排除视频/图像池干扰
    let preferred: Vec<&serde_json::Value> = models
        .iter()
        .filter(|m| {
            let name = m
                .get("model_name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            name == "general" || name.starts_with("minimax-m") || name.starts_with("abab")
        })
        .collect();
    let candidates: Vec<&serde_json::Value> = if preferred.is_empty() {
        models.iter().collect()
    } else {
        preferred
    };

    let mut windows = Vec::new();
    for item in candidates.into_iter().take(2) {
        let total = item
            .get("current_interval_total_count")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let rem = item
            .get("current_interval_usage_count")
            .and_then(parse_num_flexible)
            .unwrap_or(0.0);
        let rem_pct_direct = item
            .get("current_interval_remaining_percent")
            .and_then(parse_num_flexible)
            .map(|p| p.clamp(0.0, 100.0) as f32);

        let pct_opt = if total > 0.0 {
            Some(((rem / total) * 100.0).clamp(0.0, 100.0) as f32)
        } else {
            rem_pct_direct
        };
        if let Some(pct) = pct_opt {
            let start_ts = item.get("start_time").and_then(parse_rfc3339_or_epoch);
            let end_ts = item
                .get("end_time")
                .and_then(parse_rfc3339_or_epoch)
                .or_else(|| {
                    item.get("remains_time")
                        .and_then(|v| v.as_i64())
                        .map(|ms| now_ts + (ms / 1000).max(0))
                });
            let secs = start_ts
                .zip(end_ts)
                .map(|(s, e)| (e - s).max(3600))
                .unwrap_or(18_000);
            windows.push(AiQuotaWindow {
                label: window_label_from_secs(secs, "当前周期"),
                window_secs: Some(secs),
                remaining_pct: pct,
                reset_at_ts: end_ts,
                count_detail: (total > 0.0).then_some((rem, total, "次".into())),
            });
        }
        if let Some(wk_pct) = item
            .get("current_weekly_remaining_percent")
            .and_then(parse_num_flexible)
        {
            windows.push(AiQuotaWindow {
                label: "7天".into(),
                window_secs: Some(604_800),
                remaining_pct: wk_pct.clamp(0.0, 100.0) as f32,
                reset_at_ts: item.get("weekly_end_time").and_then(parse_rfc3339_or_epoch),
                count_detail: None,
            });
            break;
        }
    }
    if windows.is_empty() {
        return Err(FetchError::msg("MiniMax 当前无可用套餐周期", 45));
    }
    Ok(AiAccountSnapshot {
        plan: "Token Plan".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: None,
        local_tokens: None,
    })
}

fn fetch_minimax(
    api_key: &str,
    region: AiRegion,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let url = match region {
        AiRegion::Cn => "https://api.minimax.cn/v1/token_plan/remains",
        AiRegion::Global => "https://api.minimax.io/v1/token_plan/remains",
    };
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(url, &[("Authorization", auth.as_str())])?;
    parse_minimax_body(&body, now_ts)
}

fn fetch_moonshot(
    api_key: &str,
    region: AiRegion,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let (url, symbol) = match region {
        AiRegion::Cn => ("https://api.moonshot.cn/v1/users/me/balance", "¥"),
        AiRegion::Global => ("https://api.moonshot.ai/v1/users/me/balance", "$"),
    };
    let auth = format!("Bearer {}", api_key.trim());
    let body = call_get_json(url, &[("Authorization", auth.as_str())])?;
    if let Some(code) = body.get("code").and_then(|c| c.as_i64()) {
        if code != 0 {
            return Err(FetchError::msg("月之暗面返回状态异常", 45));
        }
    }
    let data = body.get("data").unwrap_or(&body);
    let avail = data
        .get("available_balance")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("月之暗面未返回可用余额", 45))?;
    // 保留负现金余额（欠费抵扣代金券场景），便于用户核对账面算术
    let cash = data
        .get("cash_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v.abs() > 1e-6);
    let voucher = data
        .get("voucher_balance")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    Ok(AiAccountSnapshot {
        plan: "API 余额".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: symbol.into(),
            remaining: avail,
            granted: voucher,
            topped_up: cash,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

fn fetch_openrouter(api_key: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let auth = format!("Bearer {}", api_key.trim());
    let hdrs = [("Authorization", auth.as_str())];

    let credits_res = call_get_json("https://openrouter.ai/api/v1/credits", &hdrs);
    let key_res = call_get_json("https://openrouter.ai/api/v1/key", &hdrs);

    let mut acc_rem: Option<f64> = None;
    let mut topped_up: Option<f64> = None;
    if let Ok(cjson) = &credits_res {
        let cdata = cjson.get("data").unwrap_or(cjson);
        if let Some(tc) = cdata.get("total_credits").and_then(parse_num_flexible) {
            let tu = cdata
                .get("total_usage")
                .and_then(parse_num_flexible)
                .unwrap_or(0.0);
            acc_rem = Some((tc - tu).max(0.0));
            if tc > 0.0 {
                topped_up = Some(tc);
            }
        }
    }

    let mut key_rem: Option<f64> = None;
    let mut today_spend = None;
    let mut month_spend = None;
    if let Ok(kjson) = &key_res {
        let kdata = kjson.get("data").unwrap_or(kjson);
        key_rem = kdata
            .pointer("/effective_budget/remaining_usd")
            .or_else(|| kdata.get("limit_remaining"))
            .and_then(parse_num_flexible)
            .map(|v| v.max(0.0));
        today_spend = kdata
            .get("usage_daily")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0);
        month_spend = kdata
            .get("usage_monthly")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0);
    }

    let remaining = match (acc_rem, key_rem) {
        (Some(a), Some(k)) => a.min(k),
        (Some(a), None) => a,
        (None, Some(k)) => k,
        (None, None) => {
            return Err(credits_res
                .err()
                .or_else(|| key_res.err())
                .unwrap_or_else(|| FetchError::msg("OpenRouter 未返回有效额度字段", 45)));
        }
    };

    Ok(AiAccountSnapshot {
        plan: "Credits".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: "$".into(),
            remaining,
            granted: None,
            topped_up,
            today_spend,
            month_spend,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

fn validate_relay_base(site_url: &str, allow_http: bool) -> Result<String, FetchError> {
    let base = normalize_relay_site_url(site_url);
    if base.is_empty() {
        return Err(FetchError::msg("请填写中转站地址", 0));
    }
    let Some((scheme, host)) = extract_url_host(&base) else {
        return Err(FetchError::msg("中转站地址格式无效（请勿包含账号密码或空白字符）", 0));
    };
    if scheme == "http" && !allow_http && !is_exact_loopback_host(&host) {
        return Err(FetchError::msg(
            "公网中转站请使用 https:// 加密地址（局域网可在高级项开启 HTTP）",
            0,
        ));
    }
    Ok(base)
}

fn fetch_relay(
    site_url: &str,
    allow_http: bool,
    flavor: RelayFlavor,
    api_key: &str,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    let base = validate_relay_base(site_url, allow_http)?;
    let auth = format!("Bearer {}", api_key.trim());

    match flavor {
        RelayFlavor::NewApi => probe_new_api(&base, &auth, now_ts),
        RelayFlavor::Sub2Api => probe_sub2api(&base, &auth, now_ts),
        RelayFlavor::OneApi => probe_one_api(&base, &auth, now_ts),
        RelayFlavor::Auto => {
            match probe_new_api(&base, &auth, now_ts) {
                Ok(snap) => return Ok(snap),
                Err(e) if e.is_auth_or_rate_stop() => return Err(e),
                Err(_) => {}
            }
            match probe_sub2api(&base, &auth, now_ts) {
                Ok(snap) => return Ok(snap),
                Err(e) if e.is_auth_or_rate_stop() => return Err(e),
                Err(_) => {}
            }
            probe_one_api(&base, &auth, now_ts)
        }
    }
}

fn parse_new_api_payload(
    body: &serde_json::Value,
    status_body: Option<&serde_json::Value>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("code") == Some(&serde_json::Value::Bool(false))
        || body.get("success") == Some(&serde_json::Value::Bool(false))
    {
        return Err(FetchError::msg("New API 返回错误状态", 45));
    }
    let data = body
        .get("data")
        .filter(|d| d.is_object())
        .ok_or_else(|| FetchError::msg("非标准 New API 令牌响应", 45))?;

    let is_token_usage = data.get("object").and_then(|v| v.as_str()) == Some("token_usage")
        || (data.get("total_available").is_some() && data.get("unlimited_quota").is_some());
    if !is_token_usage {
        return Err(FetchError::msg("响应缺少 token_usage 字段", 45));
    }

    let unlimited = data
        .get("unlimited_quota")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // 解析 `/api/status` 的换算单位与币种展示偏好（始终按 `quota_per_unit` 换算，绝不按 `<10000` 阈值跳过）
    let mut quota_per_unit = 500_000.0_f64;
    let mut symbol = "$".to_string();
    let mut rate = 1.0_f64;
    let mut token_mode = false;
    if let Some(st_data) = status_body.and_then(|s| s.get("data").or(Some(s))) {
        if let Some(qpu) = st_data
            .get("quota_per_unit")
            .and_then(parse_num_flexible)
            .filter(|&v| v > 0.0)
        {
            quota_per_unit = qpu;
        }
        let disp = st_data
            .get("quota_display_type")
            .and_then(|v| v.as_str())
            .unwrap_or("USD");
        if disp.eq_ignore_ascii_case("TOKENS") {
            token_mode = true;
            symbol.clear();
        } else if disp.eq_ignore_ascii_case("CNY") {
            symbol = "¥".into();
            if let Some(r) = st_data
                .get("usd_exchange_rate")
                .and_then(parse_num_flexible)
                .filter(|&r| r > 0.0)
            {
                rate = r;
            }
        } else if disp.eq_ignore_ascii_case("CUSTOM") {
            if let Some(sym) = st_data
                .get("custom_currency_symbol")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                symbol = sym.trim().to_string();
            }
            if let Some(r) = st_data
                .get("custom_currency_exchange_rate")
                .and_then(parse_num_flexible)
                .filter(|&r| r > 0.0)
            {
                rate = r;
            }
        }
    }

    let raw_avail = data
        .get("total_available")
        .and_then(parse_num_flexible)
        .unwrap_or(0.0);
    let raw_granted = data
        .get("total_granted")
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    let convert = |q: f64| -> f64 {
        if token_mode {
            q.max(0.0)
        } else {
            (q.max(0.0) / quota_per_unit) * rate
        }
    };

    Ok(AiAccountSnapshot {
        plan: "New API".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: if symbol.is_empty() { "$".into() } else { symbol },
            remaining: convert(raw_avail),
            granted: None,
            topped_up: (!unlimited).then(|| raw_granted.map(convert)).flatten(),
            today_spend: None,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}

fn probe_new_api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let hdrs = [("Authorization", auth)];
    let body = call_get_json(&format!("{base}/api/usage/token/"), &hdrs).or_else(|e| {
        if matches!(e.status_code, Some(301 | 302 | 307 | 308 | 404)) {
            call_get_json(&format!("{base}/api/usage/token"), &hdrs)
        } else {
            Err(e)
        }
    })?;
    let status_body = call_get_json(&format!("{base}/api/status"), &[]).ok();
    parse_new_api_payload(&body, status_body.as_ref(), now_ts)
}

fn parse_sub2api_payload(
    body: &serde_json::Value,
    now_ts: i64,
) -> Result<AiAccountSnapshot, FetchError> {
    if body.get("isValid") == Some(&serde_json::Value::Bool(false)) {
        return Err(FetchError::with_status(401, "Sub2API 令牌已失效或被禁用", 0));
    }
    let mode = body
        .get("mode")
        .and_then(|v| v.as_str())
        .ok_or_else(|| FetchError::msg("非 Sub2API 响应格式", 45))?;

    let mut windows = Vec::new();
    // 1. `rate_limits` 数组 (`5h` / `1d` / `7d`)
    if let Some(rls) = body.get("rate_limits").and_then(|v| v.as_array()) {
        for rl in rls {
            let wname = rl.get("window").and_then(|v| v.as_str()).unwrap_or("");
            let (lbl, secs) = match wname {
                "5h" => ("5小时", 18_000_i64),
                "1d" => ("今日", 86_400_i64),
                "7d" => ("7天", 604_800_i64),
                _ => ("窗口", 18_000_i64),
            };
            if let Some(win) = parse_ratio_window(rl, lbl, secs) {
                windows.push(win);
            }
        }
    }
    // 2. `subscription` 周期限额 (`daily` / `weekly` / `monthly`)
    let mut sub_unlimited = false;
    if let Some(sub) = body.get("subscription") {
        if sub.get("remaining").and_then(parse_num_flexible) == Some(-1.0) {
            sub_unlimited = true;
        }
        for (lim_k, use_k, lbl, secs) in [
            ("daily_limit_usd", "daily_usage_usd", "今日", 86_400_i64),
            ("weekly_limit_usd", "weekly_usage_usd", "7天", 604_800_i64),
            ("monthly_limit_usd", "monthly_usage_usd", "月度", 2_592_000_i64),
        ] {
            if let Some(lim) = sub
                .get(lim_k)
                .and_then(parse_num_flexible)
                .filter(|&v| v > 0.0)
            {
                let used = sub.get(use_k).and_then(parse_num_flexible).unwrap_or(0.0);
                let pct = ((1.0 - used / lim) * 100.0).clamp(0.0, 100.0) as f32;
                windows.push(AiQuotaWindow {
                    label: lbl.into(),
                    window_secs: Some(secs),
                    remaining_pct: pct,
                    reset_at_ts: None,
                    count_detail: None,
                });
            }
        }
    }

    let quota_node = body.get("quota");
    let quota_rem = quota_node
        .and_then(|q| q.get("remaining"))
        .and_then(parse_num_flexible);
    let quota_lim = quota_node
        .and_then(|q| q.get("limit"))
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);
    let bal = body
        .get("balance")
        .or_else(|| body.get("remaining"))
        .and_then(parse_num_flexible)
        .or(quota_rem);
    let today_spend = body
        .pointer("/usage/today/actual_cost")
        .or_else(|| body.pointer("/today/actual_cost"))
        .and_then(parse_num_flexible)
        .filter(|&v| v > 0.0);

    let unlimited = sub_unlimited || quota_rem.is_some_and(|r| r < 0.0 && mode == "quota_limited");
    if windows.is_empty() && bal.is_none() && !unlimited {
        return Err(FetchError::msg("Sub2API 未返回可识别的配额或余额字段", 45));
    }

    Ok(AiAccountSnapshot {
        plan: "Sub2API".into(),
        updated_at_ts: now_ts,
        windows,
        wallet: (bal.is_some() || unlimited).then(|| AiWalletSummary {
            currency_symbol: "$".into(),
            remaining: bal.unwrap_or(0.0).max(0.0),
            granted: None,
            topped_up: quota_lim,
            today_spend,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}

fn probe_sub2api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let body = call_get_json(&format!("{base}/v1/usage"), &[("Authorization", auth)])?;
    parse_sub2api_payload(&body, now_ts)
}

fn probe_one_api(base: &str, auth: &str, now_ts: i64) -> Result<AiAccountSnapshot, FetchError> {
    let hdrs = [("Authorization", auth)];
    let sub_body = call_get_json(&format!("{base}/v1/dashboard/billing/subscription"), &hdrs)
        .or_else(|e| {
            if e.is_auth_or_rate_stop() {
                Err(e)
            } else {
                call_get_json(&format!("{base}/dashboard/billing/subscription"), &hdrs)
            }
        })?;
    if sub_body.get("error").is_some_and(|e| !e.is_null()) {
        return Err(FetchError::msg("中转站账单接口返回错误", 45));
    }
    let hard_limit = sub_body
        .get("hard_limit_usd")
        .and_then(parse_num_flexible)
        .ok_or_else(|| FetchError::msg("中转站未返回标准账单字段", 45))?;

    let unlimited = hard_limit >= 99_999_999.0;
    let remaining = if unlimited {
        0.0
    } else {
        let ubody = call_get_json(&format!("{base}/v1/dashboard/billing/usage"), &hdrs).or_else(
            |e| {
                if e.is_auth_or_rate_stop() {
                    Err(e)
                } else {
                    call_get_json(&format!("{base}/dashboard/billing/usage"), &hdrs)
                }
            },
        )?;
        let used_cents = ubody
            .get("total_usage")
            .and_then(parse_num_flexible)
            .ok_or_else(|| FetchError::msg("中转站未返回已用账单明细", 45))?;
        (hard_limit - used_cents / 100.0).max(0.0)
    };

    Ok(AiAccountSnapshot {
        plan: "One API".into(),
        updated_at_ts: now_ts,
        windows: Vec::new(),
        wallet: Some(AiWalletSummary {
            currency_symbol: "$".into(),
            remaining,
            granted: None,
            topped_up: (!unlimited && hard_limit > 0.0).then_some(hard_limit),
            today_spend: None,
            month_spend: None,
            unlimited,
        }),
        local_tokens: None,
    })
}

fn prettify_plan_name(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plus" => "Plus".into(),
        "pro" => "Pro".into(),
        "max" => "Max".into(),
        "lite" => "Lite".into(),
        "team" => "Team".into(),
        "enterprise" => "Enterprise".into(),
        "free" => "Free".into(),
        other if !other.is_empty() => {
            let mut ch = other.chars();
            match ch.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), ch.as_str()),
                None => "Plan".into(),
            }
        }
        _ => "Plan".into(),
    }
}

fn execute_account_fetch(
    acc: &AiAccount,
    secret_override: Option<&str>,
    now_ts: i64,
    cancel: Option<&AtomicBool>,
) -> Result<AiAccountSnapshot, FetchError> {
    let resolve_optional_secret = || -> Result<Option<String>, FetchError> {
        if let Some(raw) = secret_override.filter(|s| !s.trim().is_empty()) {
            let cleaned = validate_provider_secret(acc.provider, raw)
                .map_err(|m| FetchError::msg(m, 0))?;
            Ok(Some(cleaned))
        } else {
            Ok(load_ai_secret(&acc.secret_slot))
        }
    };
    let resolve_required_secret = || -> Result<String, FetchError> {
        resolve_optional_secret()?
            .ok_or_else(|| FetchError::msg(acc.provider.missing_secret_message(), 0))
    };

    match acc.provider {
        AiProvider::Codex => fetch_codex(now_ts),
        AiProvider::Claude => fetch_claude_local(now_ts),
        AiProvider::KimiCode => fetch_kimi_code(now_ts),
        AiProvider::Kiro => fetch_kiro(now_ts),
        AiProvider::OpenCodeLocal => fetch_opencode_go(None, now_ts),
        AiProvider::WorkBuddy => {
            let secret = resolve_optional_secret()?;
            extra_providers::fetch_workbuddy(secret.as_deref(), now_ts)
        }
        AiProvider::Antigravity => extra_providers::fetch_antigravity(now_ts, cancel),
        AiProvider::CursorGrok => {
            let secret = resolve_optional_secret()?;
            extra_providers::fetch_cursor_grok(secret.as_deref(), now_ts)
        }
        AiProvider::GeminiWeb => {
            let cookie = resolve_required_secret()?;
            extra_providers::fetch_gemini_web(&cookie, &acc.site_url, now_ts)
        }
        AiProvider::Doubao => {
            let cookie = resolve_required_secret()?;
            extra_providers::fetch_doubao(&cookie, now_ts)
        }
        AiProvider::DeepSeek => fetch_deepseek(&resolve_required_secret()?, now_ts),
        AiProvider::Glm => fetch_glm(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::MiniMax => fetch_minimax(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::Moonshot => fetch_moonshot(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::OpenRouter => fetch_openrouter(&resolve_required_secret()?, now_ts),
        AiProvider::OpenCodeGo => fetch_opencode_go(Some(&resolve_required_secret()?), now_ts),
        AiProvider::Relay => fetch_relay(
            &acc.site_url,
            acc.allow_http,
            acc.relay_flavor,
            &resolve_required_secret()?,
            now_ts,
        ),
    }
}

/// 异步验证账号连通性（支持取消令牌 `cancel`，避免关闭窗口或切换渠道后旧请求污染状态）。
pub fn spawn_verify_account(
    account: AiAccount,
    raw_secret: Option<String>,
    cancel: Arc<AtomicBool>,
    on_done: impl Fn() + Send + 'static,
) -> Receiver<Result<(AiAccountSnapshot, u64), String>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("pawkit-ai-verify".into())
        .spawn(move || {
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let t0 = Instant::now();
            let now_ts = Utc::now().timestamp();
            let res = execute_account_fetch(
                &account,
                raw_secret.as_deref(),
                now_ts,
                Some(cancel.as_ref()),
            )
            .map(|snap| (snap, t0.elapsed().as_millis() as u64))
            .map_err(|e| e.message);
            if !cancel.load(Ordering::Acquire) {
                let _ = tx.send(res);
                on_done();
            }
        });
    rx
}

enum WorkerCmd {
    SyncConfig(AiQuotaConfig),
    SeedVerified {
        id: String,
        snapshot: AiAccountSnapshot,
    },
    RefreshNow,
}

pub struct AiQuotaService {
    tx: Sender<WorkerCmd>,
    state: Arc<Mutex<AiQuotaStateSnapshot>>,
    last_manual_refresh: Mutex<Option<Instant>>,
}

impl AiQuotaService {
    pub fn start(on_update: impl Fn() + Send + Sync + 'static) -> Self {
        let state = Arc::new(Mutex::new(AiQuotaStateSnapshot::default()));
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let state_bg = Arc::clone(&state);
        let notify = Arc::new(on_update);

        let _ = std::thread::Builder::new()
            .name("pawkit-ai-quota".into())
            .spawn(move || {
                worker_loop(rx, state_bg, notify);
            });

        Self {
            tx,
            state,
            last_manual_refresh: Mutex::new(None),
        }
    }

    pub fn sync_config(&self, cfg: AiQuotaConfig) {
        let _ = self.tx.send(WorkerCmd::SyncConfig(cfg));
    }

    /// 将设置页已验证通过的实时快照直接注入缓存与状态表，避免添加后毫秒级重复请求触发 429。
    pub fn seed_verified_snapshot(&self, acc: &AiAccount, snapshot: AiAccountSnapshot) {
        let _ = self.tx.send(WorkerCmd::SeedVerified {
            id: acc.id.clone(),
            snapshot,
        });
    }

    pub fn refresh_now(&self) -> bool {
        if let Ok(mut guard) = self.last_manual_refresh.lock() {
            if let Some(prev) = *guard {
                if prev.elapsed() < Duration::from_secs(MANUAL_REFRESH_DEBOUNCE_SECS) {
                    return false;
                }
            }
            *guard = Some(Instant::now());
        }
        let _ = self.tx.send(WorkerCmd::RefreshNow);
        true
    }

    pub fn snapshot(&self) -> AiQuotaStateSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn cache_path() -> PathBuf {
    config_dir().join(CACHE_FILE_NAME)
}

fn load_persisted_cache() -> PersistedQuotaCache {
    if cfg!(test) {
        return PersistedQuotaCache::default();
    }
    let Ok(bytes) = std::fs::read(cache_path()) else {
        return PersistedQuotaCache::default();
    };
    if bytes.len() > 256 * 1024 {
        return PersistedQuotaCache::default();
    }
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_persisted_cache(
    state: &AiQuotaStateSnapshot,
    accounts: &[AiAccount],
) {
    if cfg!(test) {
        return;
    }
    let mut cache = PersistedQuotaCache::default();
    for acc in accounts {
        if let Some(snap) = state.statuses.get(&acc.id).and_then(|st| st.snapshot()) {
            cache.entries.insert(
                acc.id.clone(),
                PersistedCacheEntry {
                    fingerprint: acc.cache_fingerprint(),
                    snapshot: snap.clone(),
                },
            );
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&cache) {
        let _ = atomic_write(&cache_path(), &bytes);
    }
}

#[allow(clippy::type_complexity)]
fn config_poll_signature(
    cfg: &AiQuotaConfig,
) -> Vec<(String, AiProvider, AiRegion, RelayFlavor, String, bool, String, bool)> {
    cfg.accounts
        .iter()
        .map(|a| {
            (
                a.id.clone(),
                a.provider,
                a.region,
                a.relay_flavor,
                a.site_url.clone(),
                a.allow_http,
                a.secret_slot.clone(),
                a.enabled,
            )
        })
        .collect()
}

#[derive(Clone, Copy)]
struct CooldownState {
    until: Instant,
    is_rate_limit: bool,
}

fn worker_loop(
    rx: Receiver<WorkerCmd>,
    state: Arc<Mutex<AiQuotaStateSnapshot>>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    let disk_cache = load_persisted_cache();
    let mut cfg = AiQuotaConfig::default();
    let mut last_sig = Vec::new();
    let mut cache_primed = false;
    let mut next_poll_at: Option<Instant> = None;
    let mut cooldowns: HashMap<(String, String, String), CooldownState> = HashMap::new();
    let mut seeded_ids: HashSet<String> = HashSet::new();

    loop {
        let wait = match next_poll_at {
            Some(deadline) => deadline.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(3600),
        };

        let mut force_refresh = false;
        let mut manual_triggered = false;

        match rx.recv_timeout(wait) {
            Ok(cmd) => {
                let mut cmds = vec![cmd];
                while let Ok(more) = rx.try_recv() {
                    cmds.push(more);
                }
                for c in cmds {
                    match c {
                        WorkerCmd::SeedVerified { id, snapshot } => {
                            if let Ok(mut guard) = state.lock() {
                                guard.last_refresh_ts = Some(snapshot.updated_at_ts);
                                guard.statuses.insert(id.clone(), AiAccountStatus::Live(snapshot));
                                save_persisted_cache(&guard, &cfg.accounts);
                            }
                            seeded_ids.insert(id);
                            notify();
                        }
                        WorkerCmd::SyncConfig(new_cfg) => {
                            if !cache_primed {
                                cache_primed = true;
                                if let Ok(mut guard) = state.lock() {
                                    for acc in &new_cfg.accounts {
                                        if let Some(entry) = disk_cache.entries.get(&acc.id) {
                                            if entry.fingerprint == acc.cache_fingerprint() {
                                                guard.statuses.insert(
                                                    acc.id.clone(),
                                                    AiAccountStatus::Stale {
                                                        snapshot: entry.snapshot.clone(),
                                                        reason: "上次记录 · 同步中".into(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            let valid_ids: HashSet<&str> =
                                new_cfg.accounts.iter().map(|a| a.id.as_str()).collect();
                            if let Ok(mut guard) = state.lock() {
                                guard.statuses.retain(|k, _| valid_ids.contains(k.as_str()));
                            }
                            let new_sig = config_poll_signature(&new_cfg);
                            if new_sig != last_sig || new_cfg.enabled != cfg.enabled {
                                last_sig = new_sig;
                                force_refresh = true;
                            }
                            cfg = new_cfg;
                            prune_local_provider_caches(&cfg);
                        }
                        WorkerCmd::RefreshNow => {
                            force_refresh = true;
                            manual_triggered = true;
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                force_refresh = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // 手动刷新时清理非 429 的临时网络退避（保留上游严格 429 冷却）
        if manual_triggered {
            cooldowns.retain(|_, cd| cd.is_rate_limit && Instant::now() < cd.until);
        }

        let active_accounts: Vec<AiAccount> =
            cfg.accounts.iter().filter(|a| a.enabled).cloned().collect();
        if !cfg.enabled || active_accounts.is_empty() {
            next_poll_at = None;
            if let Ok(mut guard) = state.lock() {
                if guard.refreshing {
                    guard.refreshing = false;
                }
                save_persisted_cache(&guard, &cfg.accounts);
            }
            notify();
            continue;
        }

        if !force_refresh {
            continue;
        }

        if let Ok(mut guard) = state.lock() {
            for acc in &active_accounts {
                guard
                    .statuses
                    .entry(acc.id.clone())
                    .or_insert(AiAccountStatus::Loading);
            }
            guard.refreshing = true;
        }
        notify();

        let now_inst = Instant::now();
        let now_ts = Utc::now().timestamp();

        for acc in &active_accounts {
            if !manual_triggered && seeded_ids.remove(&acc.id) {
                continue;
            }
            let cd_key = (
                acc.id.clone(),
                acc.secret_slot.clone(),
                acc.site_url.clone(),
            );
            if let Some(&cd) = cooldowns.get(&cd_key) {
                if now_inst < cd.until {
                    continue;
                }
                cooldowns.remove(&cd_key);
            }

            let fetch_res = execute_account_fetch(acc, None, now_ts, None);
            if let Ok(mut guard) = state.lock() {
                match fetch_res {
                    Ok(snap) => {
                        guard
                            .statuses
                            .insert(acc.id.clone(), AiAccountStatus::Live(snap));
                        guard.last_refresh_ts = Some(now_ts);
                    }
                    Err(err) => {
                        if err.cooldown_secs > 0 {
                            cooldowns.insert(
                                cd_key,
                                CooldownState {
                                    until: Instant::now() + Duration::from_secs(err.cooldown_secs),
                                    is_rate_limit: err.status_code == Some(429),
                                },
                            );
                        }
                        let prev = guard
                            .statuses
                            .get(&acc.id)
                            .and_then(|st| st.snapshot().cloned());
                        let next_status = match prev {
                            Some(old_snap) => AiAccountStatus::Stale {
                                snapshot: old_snap,
                                reason: err.message,
                            },
                            None => AiAccountStatus::Error(err.message),
                        };
                        guard.statuses.insert(acc.id.clone(), next_status);
                    }
                }
            }
            notify();
        }

        if let Ok(mut guard) = state.lock() {
            guard.refreshing = false;
            save_persisted_cache(&guard, &cfg.accounts);
        }
        notify();
        next_poll_at = Some(Instant::now() + Duration::from_secs(AUTO_POLL_SECS));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_site_url_normalizes_multi_pass_suffixes_and_blocks_spoofed_loopback() {
        assert_eq!(
            normalize_relay_site_url("api.example.com/v1/"),
            "https://api.example.com"
        );
        assert_eq!(
            normalize_relay_site_url("https://hub.example.org/console/token?tab=1"),
            "https://hub.example.org"
        );
        assert_eq!(
            normalize_relay_site_url("https://relay.example.com/subpath/v1/chat/completions"),
            "https://relay.example.com/subpath"
        );

        // 安全校验：精确主机匹配，拦截 `http://localhost.evil.com` 与内嵌凭据
        assert!(validate_relay_base("http://api.example.com", false).is_err());
        assert!(validate_relay_base("http://localhost.evil.com", false).is_err());
        assert!(validate_relay_base("http://127.0.0.1.nip.io", false).is_err());
        assert!(validate_relay_base("https://user:pass@api.example.com", false).is_err());
        assert!(validate_relay_base("http://127.0.0.1:3000", false).is_ok());
        assert!(validate_relay_base("http://localhost:8080", false).is_ok());
        assert!(validate_relay_base("http://[::1]:8080", false).is_ok());
        assert!(validate_api_key_format("sk-abc\ndef").is_err());
        assert!(validate_api_key_format("sk-valid-123").is_ok());
    }

    #[test]
    fn claude_history_respects_0_to_100_scale_and_filters_expired_windows() {
        let now_ts = 1_700_010_000_i64;
        // 1% used (`fh: 1`) 必须解析为剩余 `99%`，绝不可误乘 100 变成剩余 `0%`！
        let desktop_v2 = serde_json::json!({
            "version": 2,
            "samples": [
                { "t": 1_700_009_000_000_i64, "org": "org-1", "u": { "fh": 1.0, "sd": 24.5 } }
            ]
        });
        let (_, wins) = parse_claude_history_value(&desktop_v2, now_ts).expect("valid v2");
        assert_eq!(wins.len(), 2);
        assert!((wins[0].remaining_pct - 99.0).abs() < 0.01);
        assert!((wins[1].remaining_pct - 75.5).abs() < 0.01);

        // 过期的 `five_hour` (`resets_at <= now_ts`) 应被自动剔除，仅保留未过期的 `seven_day`
        let code_json = serde_json::json!({
            "version": 1,
            "at": 1_700_009_500_i64,
            "rate_limits": {
                "five_hour": { "used_percentage": 95.0, "resets_at": 1_700_005_000_i64 },
                "seven_day": { "used_percentage": 40.0, "resets_at": 1_700_200_000_i64 }
            }
        });
        let (_, code_wins) = parse_claude_history_value(&code_json, now_ts).expect("valid code");
        assert_eq!(code_wins.len(), 1);
        assert_eq!(code_wins[0].label, "7天");
        assert!((code_wins[0].remaining_pct - 60.0).abs() < 0.01);
    }

    #[test]
    fn new_api_and_sub2api_and_upstream_parsers_match_real_protocols() {
        // 1. New API 小额余量 `9500` raw units (`$0.019`) 绝不可膨胀为 `$9500`！
        let new_api_json = serde_json::json!({
            "code": true,
            "data": {
                "object": "token_usage",
                "total_available": 9500.0,
                "total_granted": 500_000.0,
                "total_used": 490_500.0,
                "unlimited_quota": false
            }
        });
        let new_snap = parse_new_api_payload(&new_api_json, None, 1_700_000_000).unwrap();
        let wal = new_snap.wallet.unwrap();
        assert!((wal.remaining - 0.019).abs() < 1e-6);
        assert!(!wal.unlimited);

        // 2. Sub2API `mode == "unrestricted"` + `balance: 0` 绝不可误标为 `unlimited`！
        let sub2_zero = serde_json::json!({
            "isValid": true,
            "mode": "unrestricted",
            "balance": 0.0,
            "usage": { "today": { "actual_cost": 1.25 } }
        });
        let sub2_snap = parse_sub2api_payload(&sub2_zero, 1_700_000_000).unwrap();
        let swal = sub2_snap.wallet.unwrap();
        assert!(!swal.unlimited);
        assert!((swal.remaining - 0.0).abs() < 1e-6);
        assert_eq!(swal.today_spend, Some(1.25));

        // 3. Kimi Code `used_ratio` + OpenCode Go `usage.rolling.percent` + MiniMax `general` 百分比池
        let kimi_json = serde_json::json!({
            "usages": {
                "limit_5h": { "used_ratio": 0.25, "reset_time": "2026-11-24T12:00:00Z" }
            }
        });
        let kimi_snap = parse_kimi_usages_body(&kimi_json, 1_700_000_000).unwrap();
        assert!((kimi_snap.windows[0].remaining_pct - 75.0).abs() < 0.01);

        let oc_json = serde_json::json!({
            "usage": {
                "rolling": { "status": "ok", "percent": 30, "resetsAt": "2026-11-24T12:00:00Z" }
            }
        });
        let oc_snap = parse_opencode_go_body(&oc_json, 1_700_000_000).unwrap();
        assert!((oc_snap.windows[0].remaining_pct - 70.0).abs() < 0.01);

        let mm_json = serde_json::json!({
            "base_resp": { "status_code": 0 },
            "model_remains": [
                {
                    "model_name": "general",
                    "current_interval_total_count": 0,
                    "current_interval_usage_count": 0,
                    "current_interval_remaining_percent": 64,
                    "current_weekly_remaining_percent": 82
                }
            ]
        });
        let mm_snap = parse_minimax_body(&mm_json, 1_700_000_000).unwrap();
        assert_eq!(mm_snap.windows.len(), 2);
        assert!((mm_snap.windows[0].remaining_pct - 64.0).abs() < 0.01);
        assert!((mm_snap.windows[1].remaining_pct - 82.0).abs() < 0.01);
    }

    #[test]
    fn concentric_rings_and_formatting_helpers_stay_consistent() {
        let snap = AiAccountSnapshot {
            plan: "Plus".into(),
            updated_at_ts: 1_700_000_000,
            windows: vec![
                AiQuotaWindow {
                    label: "7天".into(),
                    window_secs: Some(604_800),
                    remaining_pct: 84.0,
                    reset_at_ts: Some(1_700_200_000),
                    count_detail: None,
                },
                AiQuotaWindow {
                    label: "5小时".into(),
                    window_secs: Some(18_000),
                    remaining_pct: 42.0,
                    reset_at_ts: Some(1_700_005_400),
                    count_detail: None,
                },
            ],
            wallet: None,
            local_tokens: None,
        };
        let rings = snap.concentric_rings(100.0);
        assert_eq!(rings[0].0, "5小时");
        assert_eq!(rings[1].0, "7天");
        assert_eq!(format_compact_tokens(14_800), "14.8K");
        assert_eq!(format_money("¥", 28.699), "¥28.69");
        assert_eq!(format_money("¥", -4.0), "-¥4.00");
    }

    #[test]
    fn ai_accent_palette_and_embedded_svg_icons_cover_all_providers() {
        assert_eq!(AiAccent::ALL.len(), 8);
        assert_eq!(AiProvider::DeepSeek.brand_rgb(), [77, 107, 254]);
        assert_eq!(AiProvider::Claude.brand_rgb(), [255, 116, 26]);
        assert_eq!(AiProvider::Codex.brand_rgb(), [16, 163, 127]);
        assert_eq!(AiProvider::Kiro.brand_rgb(), [142, 67, 255]);

        let legacy: AiAccount =
            serde_json::from_str(r#"{"id":"ds-1","provider":"DeepSeek","alias":"DS"}"#)
                .expect("legacy AiAccount JSON should default accent to Brand");
        assert_eq!(legacy.accent, AiAccent::Brand);
        assert_eq!(legacy.effective_rgb(), [77, 107, 254]);

        let mut custom = legacy;
        custom.accent = AiAccent::Gold;
        assert_eq!(custom.effective_rgb(), [255, 190, 0]);
        let round_trip: AiAccount =
            serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert_eq!(round_trip.accent, AiAccent::Gold);

        for provider in AiProvider::ALL {
            let svg = provider.embedded_svg_icon();
            assert!(
                svg.starts_with(b"<svg"),
                "{provider:?} embedded SVG should start with <svg"
            );
        }
        assert_eq!(AiProvider::ALL.len(), 17);
    }

    #[test]
    fn expanded_providers_preserve_serde_compat_and_secret_validation() {
        for provider in [
            AiProvider::CursorGrok,
            AiProvider::GeminiWeb,
            AiProvider::Doubao,
            AiProvider::WorkBuddy,
            AiProvider::Antigravity,
        ] {
            let encoded = serde_json::to_string(&provider).unwrap();
            let decoded: AiProvider = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, provider);
            assert!(!provider.label().is_empty());
            assert!(!provider.picker_label().is_empty());
            assert!(!provider.setup_hint().is_empty());
        }
        assert_eq!(AiProvider::CursorGrok.group(), AiProviderGroup::ApiAndPlan);
        assert_eq!(AiProvider::GeminiWeb.group(), AiProviderGroup::ApiAndPlan);
        assert_eq!(AiProvider::Doubao.group(), AiProviderGroup::ApiAndPlan);
        assert_eq!(AiProvider::WorkBuddy.group(), AiProviderGroup::LocalClient);
        assert_eq!(AiProvider::Antigravity.group(), AiProviderGroup::LocalClient);
        assert!(AiProvider::WorkBuddy.accepts_secret());
        assert!(AiProvider::WorkBuddy.secret_optional());
        assert!(AiProvider::CursorGrok.secret_optional());

        // Cookie 凭据允许分号后空格；Bearer 令牌自动剥离前缀
        assert_eq!(
            validate_provider_secret(AiProvider::GeminiWeb, "Cookie: SID=abc; __Secure-1PSID=def")
                .unwrap(),
            "SID=abc; __Secure-1PSID=def"
        );
        let sid_cookie = format!("sessionid={}; uid_tt=99", "b".repeat(32));
        assert!(validate_provider_secret(AiProvider::Doubao, &sid_cookie).is_ok());
        assert_eq!(
            validate_provider_secret(AiProvider::CursorGrok, "Bearer tok-123").unwrap(),
            "tok-123"
        );
        assert!(validate_provider_secret(AiProvider::DeepSeek, "sk-bad token").is_err());
    }

    #[test]
    fn claude_local_merge_prefers_desktop_cache_while_retaining_local_tokens() {
        let now_ts = 1_750_000_000;
        let cache = claude_cache::ClaudeCacheSnapshot {
            updated_at_ts: now_ts - 30,
            windows: vec![AiQuotaWindow {
                label: "5 小时".into(),
                window_secs: Some(18_000),
                remaining_pct: 72.0,
                reset_at_ts: Some(now_ts + 7200),
                count_detail: None,
            }],
        };
        let tokens = AiLocalTokenSummary {
            today_tokens: 12_345,
            week_tokens: 98_765,
        };
        let history = vec![AiQuotaWindow {
            label: "5小时".into(),
            window_secs: Some(18_000),
            remaining_pct: 80.0,
            reset_at_ts: None,
            count_detail: None,
        }];

        let merged = merge_claude_local_sources(
            Some(cache),
            Some((now_ts - 10, history)),
            Some(tokens.clone()),
            now_ts,
        )
        .unwrap();
        assert_eq!(merged.plan, "Desktop 缓存");
        assert_eq!(merged.windows[0].remaining_pct, 72.0);
        assert_eq!(merged.windows[0].reset_at_ts, Some(now_ts + 7200));
        assert_eq!(merged.local_tokens, Some(tokens.clone()));

        // 无缓存无历史时降级到纯本地 JSONL Token 统计，不伪造窗口
        let fallback = merge_claude_local_sources(None, None, Some(tokens.clone()), now_ts).unwrap();
        assert_eq!(fallback.plan, "本机会话");
        assert!(fallback.windows.is_empty());
        assert_eq!(fallback.local_tokens, Some(tokens));
    }

    #[test]
    fn plugin_meta_matches_ai_quota_contract() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "ai-quota");
        assert_eq!(meta.name, "AI 用量");
        assert_eq!(meta.category, PluginCategory::Efficiency);
        assert_eq!(meta.origin, PluginOrigin::Builtin);
        assert!(meta.has_panel);
        assert!(!meta.has_capsule);
        assert!(meta.has_settings);
    }

    #[test]
    fn all_providers_have_valid_embedded_svg_icons() {
        assert_eq!(AiProvider::ALL.len(), 17);
        for provider in AiProvider::ALL {
            let bytes = provider.embedded_svg_icon();
            assert!(!bytes.is_empty(), "{provider:?} SVG icon must not be empty");
            let svg = std::str::from_utf8(bytes)
                .unwrap_or_else(|e| panic!("{provider:?} SVG icon must be UTF-8: {e}"));
            assert!(
                svg.contains("<svg") && svg.contains("</svg>"),
                "{provider:?} icon must contain valid <svg>...</svg> markup"
            );
        }

        // 确认各独立品牌渠道不再回退到共享或通用图标
        assert_ne!(
            AiProvider::Codex.embedded_svg_icon(),
            AiProvider::Antigravity.embedded_svg_icon()
        );
        assert_ne!(
            AiProvider::OpenCodeLocal.embedded_svg_icon(),
            AiProvider::WorkBuddy.embedded_svg_icon()
        );
        let api_distinct = [
            AiProvider::OpenRouter,
            AiProvider::CursorGrok,
            AiProvider::GeminiWeb,
            AiProvider::Doubao,
            AiProvider::Relay,
        ];
        for (i, a) in api_distinct.iter().enumerate() {
            for b in &api_distinct[i + 1..] {
                assert_ne!(
                    a.embedded_svg_icon(),
                    b.embedded_svg_icon(),
                    "{a:?} and {b:?} must have distinct brand SVG icons"
                );
            }
        }

        // 多色品牌图标标记
        assert!(AiProvider::Kiro.icon_keeps_brand_palette());
        assert!(AiProvider::MiniMax.icon_keeps_brand_palette());
        assert!(AiProvider::WorkBuddy.icon_keeps_brand_palette());
        assert!(!AiProvider::Codex.icon_keeps_brand_palette());
        assert!(!AiProvider::GeminiWeb.icon_keeps_brand_palette());
        assert!(!AiProvider::Doubao.icon_keeps_brand_palette());
        assert!(!AiProvider::Relay.icon_keeps_brand_palette());
    }

    struct TempTestDir(PathBuf);

    impl TempTestDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(generate_unique_id(tag));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn streaming_codex_and_claude_jsonl_handles_utf8_bom_and_filtering() {
        let dir = TempTestDir::new("ai-quota-bom");
        let now_ts = Utc::now().timestamp();
        let today_start = now_ts - 3_600;
        let yesterday_ts = now_ts - 86_400;
        let expired_week_ts = now_ts - 8 * 86_400;

        // 校验 read_utf8_trimmed_bom 原地去除 BOM
        let bom_txt = dir.path().join("bom.json");
        std::fs::write(&bom_txt, "\u{feff}{\"ok\":true}").unwrap();
        assert_eq!(read_utf8_trimmed_bom(&bom_txt).unwrap(), "{\"ok\":true}");

        // 1. Codex JSONL（含 UTF-8 BOM、重复摘要、7天外旧记录、rate_limits 过滤与非 codex limit_id）
        let codex_dir = dir.path().join("codex_sessions");
        std::fs::create_dir_all(&codex_dir).unwrap();
        let codex_file = codex_dir.join("session-1.jsonl");
        let codex_content = format!(
            "\u{feff}{{\"type\":\"noise\",\"text\":\"hello\"}}\n\
             {{\"timestamp\":{yesterday_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":100,\"cache_write_input_tokens\":50,\"output_tokens\":25}},\"total_token_usage\":{{\"total_tokens\":175}}}}}}}}\n\
             {{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":475}}}}}}}}\n\
             {{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":475}}}}}}}}\n\
             {{\"timestamp\":{expired_week_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":999,\"output_tokens\":1}},\"total_token_usage\":{{\"total_tokens\":1000}}}}}}}}\n\
             {{\"timestamp\":{now_ts},\"payload\":{{\"rate_limits\":{{\"limit_id\":\"codex\",\"primary\":{{\"used_percent\":30,\"window_minutes\":300,\"resets_at\":{}}},\"secondary\":{{\"used_percent\":10,\"window_minutes\":10080,\"resets_at\":{}}}}}}}}}\n\
             {{\"timestamp\":{now_ts},\"payload\":{{\"rate_limits\":{{\"limit_id\":\"other\",\"primary\":{{\"used_percent\":99,\"window_minutes\":300,\"resets_at\":{}}}}}}}}}\n",
            now_ts + 100,
            now_ts + 10_000,
            now_ts + 10_000,
        );
        std::fs::write(&codex_file, codex_content.as_bytes()).unwrap();

        let mut codex_cache = HashMap::new();
        let (summary, wins) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        let summary = summary.expect("codex summary should be present");
        assert_eq!(summary.today_tokens, 300);
        assert_eq!(summary.week_tokens, 475);
        assert_eq!(wins.len(), 2);
        assert!((wins[0].remaining_pct - 70.0).abs() < 0.01);
        assert!((wins[1].remaining_pct - 90.0).abs() < 0.01);

        // 缓存命中时推进 now_ts：已过期的 primary 窗口应被动态过滤，仅保留 secondary，且零文件重读
        let (_, wins_later) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts + 200,
            today_start,
            &mut codex_cache,
        );
        assert_eq!(wins_later.len(), 1);
        assert!((wins_later[0].remaining_pct - 90.0).abs() < 0.01);
        assert_eq!(codex_cache.get(&codex_file).unwrap().read_calls, 1);

        // 2. Claude JSONL（含 UTF-8 BOM、非 assistant 过滤、同 msg_id 取最大值、匿名消息、7天外忽略）
        let claude_dir = dir.path().join("claude_projects");
        std::fs::create_dir_all(&claude_dir).unwrap();
        let claude_file = claude_dir.join("conv-1.jsonl");
        let claude_content = format!(
            "\u{feff}{{\"type\":\"user\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"u1\",\"usage\":{{\"input_tokens\":5000}}}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_1\",\"usage\":{{\"input_tokens\":100,\"output_tokens\":50}}}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_1\",\"usage\":{{\"input_tokens\":100,\"cache_read_input_tokens\":120,\"output_tokens\":80}}}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{yesterday_ts},\"message\":{{\"id\":\"msg_2\",\"usage\":{{\"input_tokens\":200,\"cache_creation_input_tokens\":50,\"output_tokens\":50}}}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"usage\":{{\"input_tokens\":40,\"output_tokens\":10}}}}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{expired_week_ts},\"message\":{{\"id\":\"msg_old\",\"usage\":{{\"input_tokens\":9000,\"output_tokens\":1000}}}}}}\n"
        );
        std::fs::write(&claude_file, claude_content.as_bytes()).unwrap();

        let mut claude_cache = HashMap::new();
        let claude_summary = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        )
        .expect("claude summary should be present");
        // today: msg_1 (300) + anon (50) = 350; week: + msg_2 (300) = 650
        assert_eq!(claude_summary.today_tokens, 350);
        assert_eq!(claude_summary.week_tokens, 650);
    }

    #[test]
    fn streaming_jsonl_skips_oversized_lines_without_error() {
        use std::io::Write;

        let dir = TempTestDir::new("ai-quota-oversized");
        let now_ts = Utc::now().timestamp();
        let today_start = now_ts - 3_600;

        // 构造一个包含 > 4 MB 非匹配巨型行的 Codex JSONL 文件
        let codex_dir = dir.path().join("codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        let codex_file = codex_dir.join("big.jsonl");
        {
            let mut f = std::fs::File::create(&codex_file).unwrap();
            writeln!(
                f,
                "\u{feff}{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":400,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":500}}}}}}}}"
            )
            .unwrap();
            // 写入 > 4 MB 的巨型非匹配行（如巨型 base64 / 工具转储）
            f.write_all(b"{\"type\":\"tool_output\",\"blob\":\"").unwrap();
            let chunk = vec![b'A'; 64 * 1024];
            for _ in 0..((MAX_JSONL_LINE_BYTES / chunk.len()) + 2) {
                f.write_all(&chunk).unwrap();
            }
            f.write_all(b"\"}\n").unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":600,\"output_tokens\":100}},\"total_token_usage\":{{\"total_tokens\":1200}}}}}}}}"
            )
            .unwrap();
        }
        let codex_len = std::fs::metadata(&codex_file).unwrap().len();
        assert!(codex_len > MAX_JSONL_LINE_BYTES as u64);

        let mut codex_cache = HashMap::new();
        let (summary, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        let summary = summary.expect("codex summary should parse lines around oversized line");
        assert_eq!(summary.today_tokens, 1_200);
        assert_eq!(summary.week_tokens, 1_200);
        assert_eq!(codex_cache.get(&codex_file).unwrap().parsed_offset, codex_len);

        // 构造一个包含 > 4 MB 巨型行的 Claude JSONL 文件
        let claude_dir = dir.path().join("claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        let claude_file = claude_dir.join("big-claude.jsonl");
        {
            let mut f = std::fs::File::create(&claude_file).unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"m1\",\"usage\":{{\"input_tokens\":250,\"output_tokens\":50}}}}}}"
            )
            .unwrap();
            f.write_all(b"{\"type\":\"tool_result\",\"content\":\"").unwrap();
            let chunk = vec![b'B'; 64 * 1024];
            for _ in 0..((MAX_JSONL_LINE_BYTES / chunk.len()) + 2) {
                f.write_all(&chunk).unwrap();
            }
            f.write_all(b"\"}\n").unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"m2\",\"usage\":{{\"input_tokens\":300,\"output_tokens\":100}}}}}}"
            )
            .unwrap();
        }
        let claude_len = std::fs::metadata(&claude_file).unwrap().len();
        assert!(claude_len > MAX_JSONL_LINE_BYTES as u64);

        let mut claude_cache = HashMap::new();
        let claude_summary = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        )
        .expect("claude summary should parse lines around oversized line");
        assert_eq!(claude_summary.today_tokens, 700);
        assert_eq!(claude_summary.week_tokens, 700);
        assert_eq!(
            claude_cache.get(&claude_file).unwrap().parsed_offset,
            claude_len
        );
    }

    #[test]
    fn incremental_cache_hits_unchanged_and_appends_only_new_bytes_without_double_counting() {
        use std::io::Write;

        let dir = TempTestDir::new("ai-quota-incremental");
        let now_ts = Utc::now().timestamp();
        let today_start = now_ts - 3_600;

        // --- Codex 缓存命中、增量追加、截断重置、删除驱逐 ---
        let codex_dir = dir.path().join("codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        let codex_file = codex_dir.join("live.jsonl");
        let line1 = format!(
            "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":100,\"output_tokens\":50}},\"total_token_usage\":{{\"total_tokens\":150}}}}}}}}\n"
        );
        std::fs::write(&codex_file, &line1).unwrap();
        let len1 = std::fs::metadata(&codex_file).unwrap().len();

        let mut codex_cache = HashMap::new();
        let (s1, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        assert_eq!(s1.unwrap().week_tokens, 150);
        let c1 = codex_cache.get(&codex_file).unwrap();
        assert_eq!(c1.read_calls, 1);
        assert_eq!(c1.bytes_read, len1);
        assert_eq!(c1.parsed_offset, len1);

        // 第二次扫描未变更文件：必须 0 文件 I/O 命中缓存
        let (s2, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        assert_eq!(s2.unwrap().week_tokens, 150);
        let c2 = codex_cache.get(&codex_file).unwrap();
        assert_eq!(c2.read_calls, 1);
        assert_eq!(c2.bytes_read, len1);

        // 追加一行新事件 + 一行重复摘要：仅从 parsed_offset 读取新增字节，不重复统计
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&codex_file)
                .unwrap();
            write!(f, "{line1}").unwrap();
            writeln!(
                f,
                "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":200,\"output_tokens\":50}},\"total_token_usage\":{{\"total_tokens\":400}}}}}}}}"
            )
            .unwrap();
        }
        let len2 = std::fs::metadata(&codex_file).unwrap().len();
        assert!(len2 > len1);

        let (s3, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        assert_eq!(s3.unwrap().week_tokens, 400);
        let c3 = codex_cache.get(&codex_file).unwrap();
        assert_eq!(c3.read_calls, 2);
        assert_eq!(c3.bytes_read, len2); // 严格等于 len1 + (len2 - len1)，证明未重读旧字节
        assert_eq!(c3.parsed_offset, len2);

        // 文件被截断重写为更短内容：自动从偏移 0 重置解析
        let rewritten = format!(
            "{{\"timestamp\":{now_ts},\"payload\":{{\"type\":\"token_count\",\"info\":{{\"last_token_usage\":{{\"input_tokens\":70,\"output_tokens\":30}},\"total_token_usage\":{{\"total_tokens\":100}}}}}}}}\n"
        );
        std::fs::write(&codex_file, &rewritten).unwrap();
        let len3 = std::fs::metadata(&codex_file).unwrap().len();
        assert!(len3 < len2);

        let (s4, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        assert_eq!(s4.unwrap().week_tokens, 100);
        assert_eq!(codex_cache.get(&codex_file).unwrap().parsed_offset, len3);

        // 文件移除后，缓存应立即驱逐失效路径
        std::fs::remove_file(&codex_file).unwrap();
        let (s5, _) = scan_codex_local_sessions_in_roots(
            std::slice::from_ref(&codex_dir),
            now_ts,
            today_start,
            &mut codex_cache,
        );
        assert!(s5.is_none());
        assert!(codex_cache.is_empty());

        // --- Claude 缓存命中、增量追加（含同 msg_id 更新最大值）、删除驱逐 ---
        let claude_dir = dir.path().join("claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        let claude_file = claude_dir.join("live-claude.jsonl");
        std::fs::write(
            &claude_file,
            format!(
                "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_a\",\"usage\":{{\"input_tokens\":100,\"output_tokens\":50}}}}}}\n"
            ),
        )
        .unwrap();
        let clen1 = std::fs::metadata(&claude_file).unwrap().len();

        let mut claude_cache = HashMap::new();
        let cs1 = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        )
        .unwrap();
        assert_eq!(cs1.week_tokens, 150);
        assert_eq!(claude_cache.get(&claude_file).unwrap().read_calls, 1);
        assert_eq!(claude_cache.get(&claude_file).unwrap().bytes_read, clen1);

        // 未变更缓存命中
        let cs2 = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        )
        .unwrap();
        assert_eq!(cs2.week_tokens, 150);
        assert_eq!(claude_cache.get(&claude_file).unwrap().read_calls, 1);

        // 增量追加：msg_a 更新为更大 token (350)，新增 msg_b (200)
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&claude_file)
                .unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_a\",\"usage\":{{\"input_tokens\":250,\"output_tokens\":100}}}}}}"
            )
            .unwrap();
            writeln!(
                f,
                "{{\"type\":\"assistant\",\"timestamp\":{now_ts},\"message\":{{\"id\":\"msg_b\",\"usage\":{{\"input_tokens\":150,\"output_tokens\":50}}}}}}"
            )
            .unwrap();
        }
        let clen2 = std::fs::metadata(&claude_file).unwrap().len();
        assert!(clen2 > clen1);

        let cs3 = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        )
        .unwrap();
        assert_eq!(cs3.today_tokens, 550);
        assert_eq!(cs3.week_tokens, 550);
        let cc3 = claude_cache.get(&claude_file).unwrap();
        assert_eq!(cc3.read_calls, 2);
        assert_eq!(cc3.bytes_read, clen2);
        assert_eq!(cc3.parsed_offset, clen2);

        // 删除后驱逐缓存
        std::fs::remove_file(&claude_file).unwrap();
        let cs4 = scan_claude_local_tokens_in_roots(
            std::slice::from_ref(&claude_dir),
            now_ts,
            today_start,
            &mut claude_cache,
        );
        assert!(cs4.is_none());
        assert!(claude_cache.is_empty());
    }

    #[test]
    fn prune_local_provider_caches_clears_disabled_providers() {
        if let Ok(mut c) = CODEX_SESSION_CACHE.lock() {
            c.insert(PathBuf::from("dummy-codex.jsonl"), CodexSessionFileCache::default());
        }
        if let Ok(mut c) = CLAUDE_TOKEN_CACHE.lock() {
            c.insert(PathBuf::from("dummy-claude.jsonl"), ClaudeTokenFileCache::default());
        }
        let disabled_cfg = AiQuotaConfig {
            enabled: false,
            accounts: Vec::new(),
            ..Default::default()
        };
        prune_local_provider_caches(&disabled_cfg);
        assert!(CODEX_SESSION_CACHE.lock().unwrap().is_empty());
        assert!(CLAUDE_TOKEN_CACHE.lock().unwrap().is_empty());
    }

    #[test]
    fn spawn_verify_account_respects_cancel_flag_without_invoking_callback() {
        let cancel = Arc::new(AtomicBool::new(true));
        let called = Arc::new(AtomicBool::new(false));
        let called_bg = Arc::clone(&called);
        let rx = spawn_verify_account(
            AiAccount {
                provider: AiProvider::Antigravity,
                ..Default::default()
            },
            None,
            cancel,
            move || {
                called_bg.store(true, Ordering::Release);
            },
        );
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "pre-cancelled verify must disconnect immediately without sending result"
        );
        assert!(!called.load(Ordering::Acquire));
    }
}
