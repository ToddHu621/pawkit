//! 多渠道 AI 额度与本地 Token 监控引擎（同心双环多源架构 + 零干扰探针 + 目标额度归一化）：
//!
//! - **本机零配置免打扰识别**：只读识别 `Codex`、`Claude`（纯本地历史记录 + JSONL Token 统计，零网络请求、不触碰 OAuth 刷新）、
//!   `Kimi Code`、`Kiro`、`OpenCode`，绝不修改或令外部客户端登录态失效；
//! - **官方 API 余额 / 编程套餐 / 聚合中转站**：支持 `DeepSeek`、`智谱 GLM / Z.ai`、`MiniMax`、`月之暗面`、`OpenRouter`、
//!   `OpenCode Go` 以及 `AI 中转站`（智能探测 `New API` / `Sub2API` / `One API`）；
//! - **凭据隔离与传输硬化**：API Key 仅存于 Windows 凭据管理器（`Pawkit.AiQuota`，自动兼容读取旧版 `Peeko.AiQuota`），`settings.json` 与 `ai-quota-cache.json`
//!   零密钥落盘；接入系统 WinINET 代理与直连智能回退，禁用 HTTP 自动重定向（严防 `Authorization` 跨站泄露），遵守 `429 Retry-After`。

pub mod alerts;
mod claude_cache;
mod http;
mod local_jsonl;
mod model;
pub mod pricing;
mod providers;
mod secrets;
mod service;
pub mod wsl;

#[cfg(test)]
mod tests;

pub use alerts::{QuotaAlert, QuotaAlertHistory};
pub use model::{
    format_compact_tokens, format_money, format_reset_countdown, generate_unique_id, plugin_meta,
    AiAccent, AiAccount, AiAccountSnapshot, AiAccountStatus, AiDisplayMode, AiLocalTokenSummary,
    AiModelTokenUsage, AiProvider, AiProviderGroup, AiQuotaConfig, AiQuotaStateSnapshot,
    AiQuotaWindow, AiRegion, AiWalletSummary, RelayFlavor,
};
pub use providers::{discover_local_accounts, normalize_relay_site_url};
pub use secrets::{
    delete_ai_secret, has_ai_secret, load_ai_secret, save_ai_secret, save_ai_secret_for_provider,
    validate_api_key_format, validate_provider_secret, CREDENTIAL_SERVICE,
    LEGACY_CREDENTIAL_SERVICE,
};
pub use service::{
    spawn_verify_account, AiQuotaService, AUTO_POLL_SECS, MANUAL_REFRESH_DEBOUNCE_SECS,
};
