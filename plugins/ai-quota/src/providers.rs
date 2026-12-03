//! 各 AI 渠道本机自动发现、通用解析辅助与统一调度分发。

mod antigravity;
mod codex_claude;
mod domestic_api;
mod relay;
mod web_cookie;

#[cfg(test)]
mod extra_tests;

pub use relay::normalize_relay_site_url;
pub(crate) use web_cookie::{validate_doubao_cookie, validate_gemini_cookie};

#[cfg(test)]
pub(crate) use codex_claude::{merge_claude_local_sources, parse_claude_history_value};
#[cfg(test)]
pub(crate) use domestic_api::{
    parse_kimi_usages_body, parse_minimax_body, parse_opencode_go_body,
};
#[cfg(test)]
pub(crate) use relay::{parse_new_api_payload, parse_sub2api_payload, validate_relay_base};

use crate::claude_cache;
use crate::http::{parse_num_flexible, parse_rfc3339_or_epoch, FetchError};
use crate::local_jsonl::{claude_code_dir, user_home_dir};
use crate::model::{AiAccount, AiAccountSnapshot, AiProvider, AiQuotaWindow};
use crate::secrets::{load_ai_secret, validate_provider_secret};
use pawkit_core::fs_util::codex_root_dir;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

pub(super) const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;
pub(super) const FIVE_HOURS_SECS: i64 = 5 * 3600;
pub(super) const WEEKLY_SECS: i64 = 7 * 86_400;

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
    if !has_provider(AiProvider::WorkBuddy) && web_cookie::detect_workbuddy_local_path().is_some()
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
    if !has_provider(AiProvider::Antigravity) && antigravity::detect_antigravity_cli().is_some()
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

pub(super) fn detect_codex_local() -> Option<PathBuf> {
    let root = codex_root_dir()?;
    let auth = root.join("auth.json");
    if auth.is_file() || root.join("sessions").is_dir() {
        return Some(auth);
    }
    None
}

pub(super) fn claude_history_candidates() -> Vec<PathBuf> {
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

pub(super) fn detect_kimi_code_path() -> Option<PathBuf> {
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

pub(super) fn detect_kiro_path() -> Option<PathBuf> {
    let home = user_home_dir()?;
    let p = home
        .join(".aws")
        .join("sso")
        .join("cache")
        .join("kiro-auth-token.json");
    p.is_file().then_some(p)
}

pub(super) fn detect_opencode_path() -> Option<PathBuf> {
    let home = user_home_dir()?;
    let p = home
        .join(".local")
        .join("share")
        .join("opencode")
        .join("auth.json");
    p.is_file().then_some(p)
}

pub(super) fn parse_ratio_window(node: &serde_json::Value, label: &str, secs: i64) -> Option<AiQuotaWindow> {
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

pub(super) fn prettify_plan_name(raw: &str) -> String {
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

pub(crate) fn execute_account_fetch(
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
        AiProvider::Codex => codex_claude::fetch_codex(now_ts),
        AiProvider::Claude => codex_claude::fetch_claude_local(now_ts),
        AiProvider::KimiCode => domestic_api::fetch_kimi_code(now_ts),
        AiProvider::Kiro => domestic_api::fetch_kiro(now_ts),
        AiProvider::OpenCodeLocal => domestic_api::fetch_opencode_go(None, now_ts),
        AiProvider::WorkBuddy => {
            let secret = resolve_optional_secret()?;
            web_cookie::fetch_workbuddy(secret.as_deref(), now_ts)
        }
        AiProvider::Antigravity => antigravity::fetch_antigravity(now_ts, cancel),
        AiProvider::CursorGrok => {
            let secret = resolve_optional_secret()?;
            web_cookie::fetch_cursor_grok(secret.as_deref(), now_ts)
        }
        AiProvider::GeminiWeb => {
            let cookie = resolve_required_secret()?;
            web_cookie::fetch_gemini_web(&cookie, &acc.site_url, now_ts)
        }
        AiProvider::Doubao => {
            let cookie = resolve_required_secret()?;
            web_cookie::fetch_doubao(&cookie, now_ts)
        }
        AiProvider::DeepSeek => domestic_api::fetch_deepseek(&resolve_required_secret()?, now_ts),
        AiProvider::Glm => domestic_api::fetch_glm(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::MiniMax => domestic_api::fetch_minimax(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::Moonshot => domestic_api::fetch_moonshot(&resolve_required_secret()?, acc.region, now_ts),
        AiProvider::OpenRouter => domestic_api::fetch_openrouter(&resolve_required_secret()?, now_ts),
        AiProvider::OpenCodeGo => domestic_api::fetch_opencode_go(Some(&resolve_required_secret()?), now_ts),
        AiProvider::Relay => relay::fetch_relay(
            &acc.site_url,
            acc.allow_http,
            acc.relay_flavor,
            &resolve_required_secret()?,
            now_ts,
        ),
    }
}
