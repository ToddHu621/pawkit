//! 邮箱插件元数据、服务商配置、系统凭据库（Pawkit.Mail / Peeko.Mail 迁移）与防窥打码辅助。

#[cfg(windows)]
use crate::imap_client::imap_connect;
#[cfg(windows)]
use crate::service::MailOpError;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const CREDENTIAL_SERVICE: &str = "Pawkit.Mail";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "Peeko.Mail";

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "mail-otp".into(),
        name: "邮箱验证码".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "IMAP over TLS 只读监听收件箱，加权提取验证码并自动防窥打码".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::Efficiency,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: false,
        has_panel: true,
        has_capsule: false,
        has_settings: true,
        keywords: vec![
            "mail".into(),
            "otp".into(),
            "imap".into(),
            "邮箱".into(),
            "验证码".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MailProvider {
    Qq,
    Mail163,
    Mail126,
    Yeah,
    Aliyun,
    Sina,
    Mail139,
    Exmail,
    ICloud,
    Gmail,
    Custom,
}

impl Default for MailProvider {
    fn default() -> Self {
        Self::Qq
    }
}

impl MailProvider {
    pub const ALL: [MailProvider; 11] = [
        Self::Qq,
        Self::Mail163,
        Self::Mail126,
        Self::Yeah,
        Self::Aliyun,
        Self::Sina,
        Self::Mail139,
        Self::Exmail,
        Self::ICloud,
        Self::Gmail,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Qq => "QQ 邮箱",
            Self::Mail163 => "163 邮箱",
            Self::Mail126 => "126 邮箱",
            Self::Yeah => "Yeah 邮箱",
            Self::Aliyun => "阿里云邮箱",
            Self::Sina => "新浪邮箱",
            Self::Mail139 => "139 邮箱",
            Self::Exmail => "腾讯企业邮",
            Self::ICloud => "iCloud 邮箱",
            Self::Gmail => "Gmail",
            Self::Custom => "自定义 IMAP (TLS)",
        }
    }

    pub fn default_host(self) -> &'static str {
        match self {
            Self::Qq => "imap.qq.com",
            Self::Mail163 => "imap.163.com",
            Self::Mail126 => "imap.126.com",
            Self::Yeah => "imap.yeah.net",
            Self::Aliyun => "imap.aliyun.com",
            Self::Sina => "imap.sina.com",
            Self::Mail139 => "imap.139.com",
            Self::Exmail => "imap.exmail.qq.com",
            Self::ICloud => "imap.mail.me.com",
            Self::Gmail => "imap.gmail.com",
            Self::Custom => "",
        }
    }

    pub fn needs_rfc2971_id(self) -> bool {
        matches!(self, Self::Mail163 | Self::Mail126 | Self::Yeah)
    }

    /// 国内主流邮箱优先直连，避免被本机海外代理/VPN 节点转发后触发风控（如 QQ 邮箱 `Account is abnormal`）。
    pub fn is_domestic(self) -> bool {
        matches!(
            self,
            Self::Qq
                | Self::Mail163
                | Self::Mail126
                | Self::Yeah
                | Self::Aliyun
                | Self::Sina
                | Self::Mail139
                | Self::Exmail
        )
    }

    /// 根据邮箱域名识别对应的内置服务商，用于自动匹配与错选校验。
    pub fn infer_from_email(email: &str) -> Option<Self> {
        let norm = normalize_mail_email(email);
        let (_, domain) = norm.split_once('@')?;
        match domain.to_ascii_lowercase().as_str() {
            "qq.com" | "foxmail.com" | "vip.qq.com" => Some(Self::Qq),
            "163.com" | "vip.163.com" => Some(Self::Mail163),
            "126.com" | "vip.126.com" => Some(Self::Mail126),
            "yeah.net" => Some(Self::Yeah),
            "aliyun.com" => Some(Self::Aliyun),
            "sina.com" | "sina.cn" => Some(Self::Sina),
            "139.com" => Some(Self::Mail139),
            "gmail.com" | "googlemail.com" => Some(Self::Gmail),
            "icloud.com" | "me.com" | "mac.com" => Some(Self::ICloud),
            _ => None,
        }
    }

    pub fn setup_guide(self) -> &'static str {
        match self {
            Self::Qq => "请在 QQ 邮箱网页版「设置 → 账号与安全 → 安全设置」开启 IMAP 服务并填写「16位客户端授权码」（非 QQ 密码）。",
            Self::Mail163 | Self::Mail126 | Self::Yeah => "请在网易邮箱网页版「设置 → POP3/SMTP/IMAP」开启 IMAP 服务并填写「客户端授权密码」。",
            Self::Aliyun => "请在阿里云邮箱网页版「设置 → 账户与安全 → 第三方客户端安全密码」开启 IMAP 并生成专用密码填写。",
            Self::Sina => "请在新浪邮箱网页版「设置 → 客户端 POP/IMAP/SMTP」开启 IMAP 服务并填写客户端授权码。",
            Self::Mail139 => "请在 139 邮箱网页版「设置 → 常规设置 → 客户端设置」开启 IMAP 服务并填写授权码。",
            Self::Exmail => "请在腾讯企业邮「设置 → 邮箱绑定 → 客户端专用密码」生成专用密码填写。",
            Self::ICloud => "请在 Apple 账户「登录和安全 → App 专用密码」生成专用密码填写。",
            Self::Gmail => "请在 Google 账号开启两步验证后，创建 16 位「应用专用密码」填写（带空格会自动清理）。",
            Self::Custom => "仅支持加密的 IMAP over TLS（默认端口 993），不支持 143 明文连接。",
        }
    }
}

/// 清理邮箱地址中的零宽字符、全角 `＠` 和首尾空白。
pub fn normalize_mail_email(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{2060}' | '\r' | '\n'))
        .map(|c| if c == '＠' { '@' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// 清理客户端授权码/应用专用密码中的不可见字符；内置服务商自动去除空格（如 Gmail `xxxx xxxx xxxx xxxx`）。
pub fn normalize_mail_secret(provider: MailProvider, raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{2060}' | '\r' | '\n'))
        .collect();
    if provider == MailProvider::Custom {
        cleaned.trim().to_string()
    } else {
        cleaned.chars().filter(|c| !c.is_whitespace()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailOtpConfig {
    pub enabled: bool,
    pub email: String,
    pub provider: MailProvider,
    pub custom_host: String,
    pub custom_port: u16,
    pub poll_secs: u32,
    #[serde(default)]
    pub use_windows_proxy: bool,
}

impl Default for MailOtpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            email: String::new(),
            provider: MailProvider::Qq,
            custom_host: String::new(),
            custom_port: 993,
            poll_secs: 30,
            use_windows_proxy: false,
        }
    }
}

const MICROSOFT_OAUTH_NOTICE: &str =
    "Outlook / Hotmail / Live / Microsoft 365 要求 OAuth 网页登录，暂不支持授权码直连";

impl MailOtpConfig {
    pub fn endpoint(&self) -> Result<(String, u16, String), String> {
        let email = normalize_mail_email(&self.email);
        let Some((local, domain)) = email.split_once('@') else {
            return Err("请填写完整的邮箱地址".into());
        };
        if local.is_empty() || domain.is_empty() || !domain.contains('.') {
            return Err("邮箱地址格式不完整，请核对后再试".into());
        }
        let lower = email.to_ascii_lowercase();
        if lower.ends_with("@outlook.com")
            || lower.ends_with("@hotmail.com")
            || lower.ends_with("@live.com")
            || lower.ends_with("@msn.com")
        {
            return Err(MICROSOFT_OAUTH_NOTICE.into());
        }
        if self.provider == MailProvider::Custom {
            let (host, _) = self.normalized_server_scope();
            if matches!(
                host.as_str(),
                "outlook.office365.com"
                    | "imap-mail.outlook.com"
                    | "outlook.live.com"
                    | "imap.outlook.com"
            ) {
                return Err(MICROSOFT_OAUTH_NOTICE.into());
            }
            if self.custom_host.bytes().any(|b| b.is_ascii_control())
                || host.is_empty()
                || !host.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']')
                })
            {
                return Err("请填写正确的自定义 IMAP 服务器域名".into());
            }
            if self.custom_port == 0 || self.custom_port == 143 {
                return Err("为保护凭据安全，仅支持 TLS 加密端口（通常为 993）".into());
            }
            Ok((host, self.custom_port, email))
        } else {
            if let Some(inferred) = MailProvider::infer_from_email(&email) {
                if inferred != self.provider {
                    return Err(format!(
                        "邮箱地址属于 {}，但当前选择了 {}，请先切换对应的邮箱类型",
                        inferred.label(),
                        self.provider.label()
                    ));
                }
            }
            Ok((self.provider.default_host().to_string(), 993, email))
        }
    }

    /// 返回规范化后的 `(host, port)` 服务器范围，用于凭据按服务器严格隔离。
    pub fn normalized_server_scope(&self) -> (String, u16) {
        if self.provider == MailProvider::Custom {
            let trimmed = self.custom_host.trim();
            let without_scheme = if trimmed
                .as_bytes()
                .get(..8)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"imaps://"))
            {
                &trimmed[8..]
            } else if trimmed
                .as_bytes()
                .get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"imap://"))
            {
                &trimmed[7..]
            } else {
                trimmed
            };
            let host = without_scheme
                .trim()
                .trim_end_matches('/')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let port = if self.custom_port == 0 {
                993
            } else {
                self.custom_port
            };
            (host, port)
        } else {
            (self.provider.default_host().to_ascii_lowercase(), 993)
        }
    }

    pub fn credential_key(&self) -> String {
        let (host, port) = self.normalized_server_scope();
        format!(
            "{}:{}:{}:{}",
            self.provider.label(),
            host,
            port,
            normalize_mail_email(&self.email).to_ascii_lowercase()
        )
    }

    /// 兼容历史未绑定主机名的凭据键：仅允许固定官方域名的内置服务商回退，自定义 IMAP 严禁回退。
    pub fn legacy_credential_key(&self) -> Option<String> {
        if self.provider == MailProvider::Custom {
            return None;
        }
        let email = normalize_mail_email(&self.email).to_ascii_lowercase();
        if email.is_empty() {
            return None;
        }
        Some(format!("{}:{email}", self.provider.label()))
    }
}

#[cfg(windows)]
fn read_keyring_mail_secret_in(service: &str, provider: MailProvider, key: &str) -> Option<String> {
    let entry = keyring::Entry::new(service, key).ok()?;
    entry
        .get_password()
        .ok()
        .map(|s| normalize_mail_secret(provider, &s))
        .filter(|s| !s.is_empty())
}

pub fn save_mail_secret(cfg: &MailOtpConfig, secret: &str) -> Result<(), String> {
    if normalize_mail_email(&cfg.email).is_empty() {
        return Err("请先填写完整的邮箱地址".into());
    }
    if cfg.provider == MailProvider::Custom && cfg.normalized_server_scope().0.is_empty() {
        return Err("请先填写正确的自定义 IMAP 服务器域名".into());
    }
    let cleaned = normalize_mail_secret(cfg.provider, secret);
    if cleaned.is_empty() {
        return Err("请先填写有效的客户端授权码".into());
    }
    #[cfg(windows)]
    {
        let key = cfg.credential_key();
        let entry = keyring::Entry::new(CREDENTIAL_SERVICE, &key)
            .map_err(|e| format!("打开系统凭据库失败：{e}"))?;
        entry
            .set_password(&cleaned)
            .map_err(|e| format!("保存授权码失败：{e}"))?;
        if let Ok(old) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, &key) {
            let _ = old.delete_credential();
        }
        if let Some(legacy_key) = cfg.legacy_credential_key() {
            if let Ok(old) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, &legacy_key) {
                let _ = old.delete_credential();
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (cfg, cleaned);
        Err("当前平台未启用系统凭据库".into())
    }
}

pub fn load_mail_secret(cfg: &MailOtpConfig) -> Option<String> {
    if normalize_mail_email(&cfg.email).is_empty() {
        return None;
    }
    if cfg.provider == MailProvider::Custom && cfg.normalized_server_scope().0.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        let key = cfg.credential_key();
        if let Some(secret) = read_keyring_mail_secret_in(CREDENTIAL_SERVICE, cfg.provider, &key) {
            return Some(secret);
        }
        if let Some(legacy_key) = cfg.legacy_credential_key() {
            if let Some(secret) =
                read_keyring_mail_secret_in(CREDENTIAL_SERVICE, cfg.provider, &legacy_key)
            {
                return Some(secret);
            }
        }
        // 向下兼容旧版 `Peeko.Mail`，命中后自动回写至 `Pawkit.Mail`
        let legacy_hit = read_keyring_mail_secret_in(LEGACY_CREDENTIAL_SERVICE, cfg.provider, &key)
            .or_else(|| {
                cfg.legacy_credential_key().and_then(|lk| {
                    read_keyring_mail_secret_in(LEGACY_CREDENTIAL_SERVICE, cfg.provider, &lk)
                })
            });
        if let Some(secret) = legacy_hit {
            if let Ok(entry) = keyring::Entry::new(CREDENTIAL_SERVICE, &key) {
                let _ = entry.set_password(&secret);
            }
            return Some(secret);
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = cfg;
        None
    }
}

/// Validate the account and inbox without persisting credentials or switching the active reader.
pub fn verify_mail_login(cfg: &MailOtpConfig, secret: &str) -> Result<(), String> {
    cfg.endpoint()?;
    #[cfg(windows)]
    {
        let mut session = imap_connect(cfg, secret).map_err(|err| err.message)?;
        let result = session.examine("INBOX").map(|_| ())
            .map_err(|err| MailOpError::from_raw(cfg.provider, err.to_string()).message);
        let _ = session.logout();
        result
    }
    #[cfg(not(windows))]
    {
        let _ = secret;
        Err("仅在 Windows 使用邮箱验证码连接".into())
    }
}

pub fn has_mail_secret(cfg: &MailOtpConfig) -> bool {
    !normalize_mail_email(&cfg.email).is_empty() && load_mail_secret(cfg).is_some()
}

pub fn delete_mail_secret(cfg: &MailOtpConfig) {
    #[cfg(windows)]
    {
        for service in [CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE] {
            if let Ok(entry) = keyring::Entry::new(service, &cfg.credential_key()) {
                let _ = entry.delete_credential();
            }
            if let Some(legacy_key) = cfg.legacy_credential_key() {
                if let Ok(entry) = keyring::Entry::new(service, &legacy_key) {
                    let _ = entry.delete_credential();
                }
            }
        }
    }
    #[cfg(not(windows))]
    let _ = cfg;
}

/// 叼回来的验证码条目（含防窥打码状态）。
#[derive(Clone, Debug)]
pub struct OtpDelivery {
    pub code: String,
    pub sender: String,
    pub subject: String,
    pub received_hhmm: String,
    pub arrived_at: Instant,
    pub copied: bool,
}

impl OtpDelivery {
    pub fn is_masked(&self) -> bool {
        self.copied || self.arrived_at.elapsed() >= Duration::from_secs(60)
    }

    pub fn display_code(&self) -> String {
        if self.is_masked() {
            mask_otp_code(&self.code)
        } else {
            self.code.clone()
        }
    }
}

pub fn mask_otp_code(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() <= 2 {
        return "••••".into();
    }
    let prefix: String = chars[..2].iter().collect();
    let dots = "•".repeat(chars.len().saturating_sub(2).max(3));
    format!("{prefix}{dots}")
}
