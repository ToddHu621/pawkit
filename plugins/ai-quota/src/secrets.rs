//! AI 渠道凭据格式校验与 Windows 凭据管理器隔离存储（含旧版 `Peeko.AiQuota` 自动迁移）。

use crate::model::AiProvider;
use crate::providers::{validate_doubao_cookie, validate_gemini_cookie};

pub const CREDENTIAL_SERVICE: &str = "Pawkit.AiQuota";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "Peeko.AiQuota";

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
        AiProvider::GeminiWeb => validate_gemini_cookie(secret),
        AiProvider::Doubao => validate_doubao_cookie(secret),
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
