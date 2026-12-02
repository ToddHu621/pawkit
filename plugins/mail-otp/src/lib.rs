//! 邮箱验证码叼信服务（IMAP over TLS 只读监听 + 加权防误判验证码提取 + 自动防窥打码）。
//!
//! - 密码/授权码仅存于 Windows 凭据管理器（`Pawkit.Mail`，自动兼容读取旧版 `Peeko.Mail`），绝不落盘 `settings.json`。
//! - 使用 `EXAMINE INBOX` 只读检查与 `BODYSTRUCTURE` 分段读取，不改邮件未读状态、不下载二进制大附件。
//! - 复制后或超过 60 秒自动打码隐藏（如 `48••••`），且复制时附带敏感剪贴板标记不入历史。

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const CREDENTIAL_SERVICE: &str = "Pawkit.Mail";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "Peeko.Mail";
pub const OTP_THRESHOLD: i32 = 65;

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

// ======================= 加权防误判验证码提取器 =======================

fn strong_kw() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)[验驗][证證][码碼]|校[验驗][码碼]|[确確][认認][码碼]|[动動][态態](?:密)?[码碼]|安全[码碼]|登[录錄入][码碼]|激活[码碼]|",
            r"(?:[验驗][证證]|安全|登[录錄入]|一次性)代[码碼]|",
            r"一次性(?:密[码碼]|口令)|otp|one[-\s]?time\s+(?:code|password|passcode)|",
            r"verification\s+code|security\s+code|auth(?:entication)?\s+code|passcode|\bcode\b|認証コード"
        ))
        .expect("strong otp regex")
    })
}

fn weak_kw() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r"(?i)登[录錄入陆陸]|[验驗][证證]|校[验驗]|身份|[确確][认認]|安全|sign[-\s]?in|log[-\s]?in|verify|confirm",
        )
        .expect("weak otp regex")
    })
}

fn candidate_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?:[A-Za-z]{1,3}-)?(?:\d{3,4}[- ]\d{3,4}|\d{4,8}|[A-Za-z0-9]{5,8})")
            .expect("candidate otp regex")
    })
}

fn clock_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\d{1,2}:\d{2}").expect("clock regex"))
}

const ORDER_WORDS: &[&str] = &[
    "订单", "单号", "快递", "运单", "物流", "包裹", "编号", "序号", "发票", "金额", "合计",
    "实付", "应付", "电话", "手机号", "会议号", "尾号", "邮编", "order", "invoice", "amount", "phone",
];
const MONEY_WORDS: &[&str] = &["¥", "￥", "$", "€", "元", "价格", "金额", "合计", "实付", "应付"];
const PROMO_WORDS: &[&str] = &["优惠", "折扣", "促销", "满减", "红包", "coupon", "promo", "discount"];
const EXPIRE_WORDS: &[&str] = &["有效", "过期", "失效", "expire", "valid", "minutes", "分钟", "小时内"];

fn normalize_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{2060}' => continue,
            '\u{3000}' => out.push(' '),
            '\u{ff01}'..='\u{ff5e}' => out.push(char::from_u32(c as u32 - 0xfee0).unwrap_or(c)),
            _ => out.push(c),
        }
    }
    out
}

fn chars_before(s: &str, byte_idx: usize, n: usize) -> String {
    let mut v: Vec<char> = s[..byte_idx].chars().rev().take(n).collect();
    v.reverse();
    v.into_iter().collect()
}

fn chars_after(s: &str, byte_idx: usize, n: usize) -> String {
    s[byte_idx..].chars().take(n).collect()
}

fn contains_any(hay: &str, words: &[&str]) -> bool {
    let low = hay.to_ascii_lowercase();
    words.iter().any(|w| low.contains(w))
}

fn strip_hidden_html_blocks(html: &str) -> std::borrow::Cow<'_, str> {
    static HIDDEN: OnceLock<Regex> = OnceLock::new();
    let re = HIDDEN.get_or_init(|| {
        Regex::new(
            r#"(?is)<(?:span|div|p|td|font)\b[^>]*style\s*=\s*["'][^"']*(?:display\s*:\s*none|visibility\s*:\s*hidden|font-size\s*:\s*0(?:px|pt|em|%|;|\s|["']))[^"']*["'][^>]*>.*?</(?:span|div|p|td|font)>"#,
        )
        .unwrap()
    });
    re.replace_all(html, " ")
}

fn decode_html_entities(text: &str) -> String {
    static NUM_ENT: OnceLock<Regex> = OnceLock::new();
    let base = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'");
    let re = NUM_ENT.get_or_init(|| Regex::new(r"&#(?:([xX][0-9a-fA-F]{1,6})|(\d{1,7}));").unwrap());
    re.replace_all(&base, |caps: &regex::Captures<'_>| {
        let code = if let Some(hex) = caps.get(1) {
            u32::from_str_radix(&hex.as_str()[1..], 16).ok()
        } else {
            caps.get(2).and_then(|d| d.as_str().parse::<u32>().ok())
        };
        code.and_then(char::from_u32)
            .map(|c| c.to_string())
            .unwrap_or_default()
    })
    .into_owned()
}

fn collapse_plain_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(8192));
    let mut prev_blank = true;
    for raw_line in text.split('\n') {
        let mut line = String::new();
        let mut in_space = false;
        for c in raw_line.trim_end_matches('\r').chars() {
            if c == ' ' || c == '\t' || c == '\u{00a0}' || c == '\u{3000}' {
                if !line.is_empty() && !in_space {
                    line.push(' ');
                    in_space = true;
                }
            } else {
                line.push(c);
                in_space = false;
            }
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            if !prev_blank {
                out.push('\n');
                prev_blank = true;
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
            prev_blank = false;
        }
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

pub fn html_to_plain(html: &str) -> String {
    static SCRIPT: OnceLock<Regex> = OnceLock::new();
    static BREAK: OnceLock<Regex> = OnceLock::new();
    static TAGS: OnceLock<Regex> = OnceLock::new();
    let script = SCRIPT.get_or_init(|| {
        Regex::new(r"(?is)<(?:script|style)[^>]*>.*?</(?:script|style)>").unwrap()
    });
    let br = BREAK
        .get_or_init(|| Regex::new(r"(?i)<br\s*/?>|</p>|</div>|</tr>|</li>|</h[1-6]>").unwrap());
    let tags = TAGS.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());

    let visible = strip_hidden_html_blocks(html);
    let step1 = script.replace_all(&visible, " ");
    let step2 = br.replace_all(&step1, "\n");
    let step3 = tags.replace_all(&step2, " ");
    let decoded = decode_html_entities(&step3);
    collapse_plain_whitespace(&decoded)
}

pub fn extract_emphasized_html(html: &str) -> Vec<String> {
    static EMPH: OnceLock<Regex> = OnceLock::new();
    let re = EMPH.get_or_init(|| {
        Regex::new(r"(?is)<(?:strong|b|em|code|h[1-4])[^>]*>(.*?)</(?:strong|b|em|code|h[1-4])>")
            .unwrap()
    });
    let visible = strip_hidden_html_blocks(html);
    re.captures_iter(&visible)
        .filter_map(|c| c.get(1).map(|m| html_to_plain(m.as_str()).trim().to_string()))
        .filter(|s| !s.is_empty() && s.len() <= 24)
        .take(16)
        .collect()
}

pub fn extract_otp(subject: &str, body: &str, emphasized: &[String]) -> Option<String> {
    let subj = normalize_text(subject);
    let body_norm: String = normalize_text(body).chars().take(6000).collect();
    let hay = format!("{subj}\n{body_norm}");
    let subj_chars = subj.chars().count() + 1;
    let emph: Vec<String> = emphasized.iter().map(|e| normalize_text(e)).collect();

    let mut best: Option<(i32, usize, String)> = None;
    for m in candidate_re().find_iter(&hay) {
        let prev = hay[..m.start()].chars().next_back();
        let next = hay[m.end()..].chars().next();
        if prev.is_some_and(|c| c.is_ascii_alphanumeric())
            || next.is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let cand = m.as_str().to_string();
        let core: String = cand.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let digits = core.chars().filter(|c| c.is_ascii_digit()).count();
        let letters = core.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if digits == 0 {
            continue;
        }
        let len = core.len();
        let separated = cand.contains('-') || cand.contains(' ');
        let mut score = if letters > 0 {
            if len < 5 {
                continue;
            }
            if len == 6 {
                20
            } else {
                15
            }
        } else {
            match len {
                6 => {
                    if separated {
                        28
                    } else {
                        30
                    }
                }
                7 | 8 => 19,
                5 => 20,
                4 => 25,
                _ => continue,
            }
        };

        let token = {
            let l = hay[..m.start()]
                .char_indices()
                .rev()
                .find(|(_, c)| c.is_whitespace())
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let r = hay[m.end()..]
                .find(char::is_whitespace)
                .map(|i| m.end() + i)
                .unwrap_or(hay.len());
            &hay[l..r]
        };
        let tl = token.to_ascii_lowercase();
        if tl.contains("http") || tl.contains("www.") || token.contains('/') || token.contains('@')
        {
            continue;
        }

        let b40 = chars_before(&hay, m.start(), 40);
        let b200 = chars_before(&hay, m.start(), 200);
        let a40 = chars_after(&hay, m.end(), 40);
        let near6 = format!(
            "{}{}",
            chars_before(&hay, m.start(), 6),
            chars_after(&hay, m.end(), 6)
        );
        if contains_any(&near6, &["年", "月", "日", "有效期至"])
            || clock_re().is_match(&near6)
            || contains_any(&near6, MONEY_WORDS)
        {
            continue;
        }
        if contains_any(&chars_before(&hay, m.start(), 20), ORDER_WORDS)
            || contains_any(&chars_after(&hay, m.end(), 8), ORDER_WORDS)
        {
            continue;
        }
        if len == 4 && letters == 0 {
            if let Ok(yr) = core.parse::<u32>() {
                if (1900..=2100).contains(&yr) {
                    score -= 45;
                }
            }
        }

        let strong_before = strong_kw().is_match(&b40);
        if strong_before {
            score += 40;
        } else if strong_kw().is_match(&b200) {
            score += 22;
        } else if weak_kw().is_match(&chars_before(&hay, m.start(), 60)) {
            score += 15;
        }
        if strong_kw().is_match(&a40) {
            score += 28;
        }

        let line_s = hay[..m.start()].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_e = hay[m.start()..]
            .find('\n')
            .map(|i| m.start() + i)
            .unwrap_or(hay.len());
        let own_line = hay[line_s..line_e]
            .trim()
            .trim_end_matches(['。', '，', '.', ',', '！', '!'])
            .trim()
            == cand;
        let colon = hay[..m.start()].trim_end().ends_with([':', '：']);
        let char_pos = hay[..m.start()].chars().count();
        let in_subj = char_pos < subj_chars;
        let is_emph = emph.iter().any(|e| e.contains(&cand));

        if letters > 0 && !(own_line || colon || in_subj || is_emph) {
            continue;
        }
        if own_line {
            score += 15;
        }
        if colon {
            score += 10;
        }
        if in_subj {
            score += 15;
        }
        if is_emph {
            score += 25;
        }
        if contains_any(&a40, EXPIRE_WORDS) || contains_any(&b40, EXPIRE_WORDS) {
            score += 5;
        }
        if contains_any(
            &format!(
                "{}{}",
                chars_before(&hay, m.start(), 40),
                chars_after(&hay, m.end(), 40)
            ),
            PROMO_WORDS,
        ) {
            score -= 30;
        }

        let has_strong_signal =
            strong_before || strong_kw().is_match(&a40) || in_subj || is_emph || own_line || colon;
        if !has_strong_signal || score < OTP_THRESHOLD {
            continue;
        }

        let replace = match &best {
            None => true,
            Some((best_s, best_p, _)) => score > *best_s || (score == *best_s && char_pos < *best_p),
        };
        if replace {
            best = Some((score, char_pos, cand));
        }
    }

    best.map(|(_, _, c)| c)
}

// ======================= 后台只读 IMAP 监听服务 =======================

const RECENT_MAIL_LIMIT: usize = 6;
const RECENT_OTP_LOOKBACK_SECS: i64 = 15 * 60;
const RECENT_OTP_POPUP_SECS: i64 = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailPreviewItem {
    pub uid: u32,
    pub sender: String,
    pub subject: String,
    pub received_unix: i64,
    pub otp_code: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MailConnectionPhase {
    #[default]
    Disabled,
    NeedsConfig,
    Testing,
    Connected,
    Error,
}

enum MailCmd {
    Sync(MailOtpConfig),
    Test(MailOtpConfig, String),
    PollNow,
}

#[derive(Clone, Debug, Default)]
pub struct MailStatusSnapshot {
    pub phase: MailConnectionPhase,
    pub badge_text: String,
    pub detail_text: String,
    pub status_text: String,
    pub test_result: Option<Result<String, String>>,
    pub saved_credential_key: Option<String>,
    pub recent_otps: Vec<OtpDelivery>,
    pub recent_mails: Vec<MailPreviewItem>,
    pub inbox_total: Option<u32>,
}

impl MailStatusSnapshot {
    /// 返回卡片标题栏使用的短胶囊文案（始终 <= 6 字）及对应语义阶段。
    pub fn resolved_header(
        &self,
        enabled: bool,
        has_email: bool,
        has_secret: bool,
    ) -> (String, MailConnectionPhase) {
        if !enabled {
            return ("已关闭".into(), MailConnectionPhase::Disabled);
        }
        if !self.badge_text.trim().is_empty() {
            return (self.badge_text.clone(), self.phase);
        }
        let s = self.status_text.as_str();
        if s.contains("正在验证") || s.contains("测试中") {
            return ("测试中…".into(), MailConnectionPhase::Testing);
        }
        if s.contains("未通过")
            || s.contains("失败")
            || s.contains("暂未连上")
            || s.contains("拒绝")
            || s.contains("异常")
        {
            return ("连接未通过".into(), MailConnectionPhase::Error);
        }
        if s.contains("连接成功") || s.contains("守望中") {
            return ("已连接".into(), MailConnectionPhase::Connected);
        }
        if !has_email || !has_secret {
            return ("待配置".into(), MailConnectionPhase::NeedsConfig);
        }
        ("待测试".into(), MailConnectionPhase::NeedsConfig)
    }

    /// 返回卡片正文折行反馈区的完整中文说明。
    pub fn resolved_detail(&self) -> &str {
        if !self.detail_text.trim().is_empty() {
            self.detail_text.as_str()
        } else {
            self.status_text.as_str()
        }
    }
}

const QQ_AUTH_DIAGNOSIS: &str = "QQ 邮箱登录失败，请依次核对：① 邮箱地址是否拼写完整（如 QQ 号位数）；② 16 位客户端授权码是否正确（非 QQ 密码）；③ QQ 邮箱网页版是否已开启 IMAP 服务；若开着代理/VPN 也可暂关后重试。";

/// 将原始 IMAP/网络/TLS 报错转换为用户可读的中文排障建议，并标识是否属于认证拒绝错误。
pub fn diagnose_imap_error(provider: MailProvider, raw_err: &str) -> (String, bool) {
    let trimmed = raw_err.trim();
    let low = trimmed.to_ascii_lowercase();

    let is_qq_combined_auth = provider == MailProvider::Qq
        && (low.contains("account is abnormal")
            || low.contains("service is not available")
            || low.contains("service is not open")
            || low.contains("password is incorrect")
            || low.contains("please using authorized code")
            || low.contains("open pop3")
            || low.contains("open imap")
            || low.contains("authenticationfailed")
            || low.contains("invalid credentials")
            || low.contains("login fail")
            || low.contains("auth fail")
            || low.contains("bad username")
            || low.contains("err.login")
            || low.contains("no response:"));
    if is_qq_combined_auth {
        return (QQ_AUTH_DIAGNOSIS.into(), true);
    }

    if low.contains("account is abnormal")
        || low.contains("service is not available")
        || low.contains("service is not open")
    {
        return (
            format!(
                "{}提示账号状态异常或 IMAP 未启用。请在邮箱网页版「设置 → 账号与安全」确认已开启 IMAP 并重新生成授权码；如开启了代理或 VPN，可暂时关闭后重试。",
                provider.label()
            ),
            true,
        );
    }
    if low.contains("unsafe login") || low.contains("kefu@188.com") {
        return (
            "网易邮箱拒绝了本次访问（Unsafe Login）。请确认已在网页版开启 IMAP 服务并填写客户端授权密码。".into(),
            true,
        );
    }
    if low.contains("please using authorized code")
        || low.contains("imap is disabled")
        || low.contains("not enabled")
        || low.contains("service is closed")
        || low.contains("open pop3")
        || low.contains("open imap")
    {
        return (
            format!(
                "{}尚未开启 IMAP 服务，请先在网页版设置中开启 IMAP 并生成客户端授权码。",
                provider.label()
            ),
            true,
        );
    }
    if low.contains("authenticationfailed")
        || low.contains("invalid credentials")
        || low.contains("application-specific")
        || low.contains("web login required")
        || low.contains("login fail")
        || low.contains("auth fail")
        || low.contains("bad username")
        || low.contains("err.login")
        || low.contains("no response:")
    {
        let msg = match provider {
            MailProvider::Qq => QQ_AUTH_DIAGNOSIS,
            MailProvider::Mail163 | MailProvider::Mail126 | MailProvider::Yeah => {
                "邮箱地址或客户端授权密码有误（请勿填写网页登录密码），请核对后再试。"
            }
            MailProvider::Aliyun => "阿里云邮箱地址或第三方客户端安全密码有误，请核对后再试。",
            MailProvider::Sina => "新浪邮箱地址或客户端授权码有误，请核对后再试。",
            MailProvider::Mail139 => "139 邮箱地址或客户端授权码有误，请核对后再试。",
            MailProvider::Exmail => "腾讯企业邮地址或客户端专用密码有误，请核对后再试。",
            MailProvider::ICloud => {
                "iCloud 邮箱地址或 App 专用密码有误，请确认已在 Apple 账户生成专用密码。"
            }
            MailProvider::Gmail => {
                "Gmail 地址或 16 位应用专用密码有误，请确认已开启两步验证并填写应用专用密码。"
            }
            MailProvider::Custom => "IMAP 登录被服务器拒绝，请核对邮箱地址、授权码及服务器设置。",
        };
        return (msg.into(), true);
    }
    if low.contains("407") {
        return ("代理服务器要求身份验证（HTTP 407），请检查本机代理设置。".into(), false);
    }
    if low.contains("timed out")
        || low.contains("timeout")
        || low.contains("10060")
        || low.contains("超时")
    {
        return (
            format!(
                "连接 {} 服务器超时，请检查网络连接或代理设置后重试。",
                provider.label()
            ),
            false,
        );
    }
    if low.contains("certificate")
        || low.contains("handshake")
        || low.contains("tls")
        || low.contains("ssl")
        || low.contains("证书")
    {
        return ("安全加密（TLS）握手失败，请检查系统时间或网络代理设置。".into(), false);
    }
    if low.contains("resolve")
        || low.contains("dns")
        || low.contains("11001")
        || low.contains("解析地址")
    {
        return ("无法解析邮箱服务器域名，请检查网络连接或核对服务器地址。".into(), false);
    }
    if low.contains("refused")
        || low.contains("10061")
        || low.contains("reset")
        || low.contains("10054")
        || low.contains("断开")
    {
        return ("邮箱服务器连接被拒绝或中断，请确认 TLS 端口（通常为 993）及防火墙设置。".into(), false);
    }

    // 已经是我们自己的中文校验错误（如 endpoint 提示），直接展示；否则给出简洁中文兜底
    let looks_like_protocol_dump = low.contains("response:")
        || low.contains("io error")
        || low.contains("os error")
        || low.contains("parse(")
        || trimmed.chars().count() > 140;
    if !trimmed.is_empty() && !looks_like_protocol_dump {
        (trimmed.to_string(), false)
    } else {
        ("邮箱连接暂时失败，请检查网络、邮箱地址与客户端授权码后重试。".into(), false)
    }
}

fn redact_diag_line(raw: &str) -> String {
    let sanitized: String = raw
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .take(240)
        .collect();
    let upper = sanitized.to_ascii_uppercase();
    const MARKERS: [(&str, &str); 4] = [
        ("LOGIN ", "LOGIN <redacted>"),
        ("AUTHENTICATE", "AUTHENTICATE <redacted>"),
        ("AUTHORIZATION", "Authorization <redacted>"),
        ("BEARER ", "Bearer <redacted>"),
    ];
    if let Some((idx, replacement)) = MARKERS
        .iter()
        .filter_map(|&(needle, repl)| upper.find(needle).map(|i| (i, repl)))
        .min_by_key(|&(i, _)| i)
    {
        if let Some(prefix) = sanitized.get(..idx) {
            return format!("{prefix}{replacement}");
        }
    }
    sanitized
}

fn log_mail_diag(msg: &str) {
    let dir = pawkit_core::fs_util::config_dir().join("diagnostics");
    pawkit_core::runtime::append_log(&dir, "mail-otp", msg);
}

#[derive(Clone, Debug)]
struct MailOpError {
    message: String,
    is_auth: bool,
}

impl MailOpError {
    fn from_raw(provider: MailProvider, raw: impl AsRef<str>) -> Self {
        let raw_ref = raw.as_ref();
        log_mail_diag(&format!(
            "provider={} err={}",
            provider.label(),
            redact_diag_line(raw_ref)
        ));
        let (message, is_auth) = diagnose_imap_error(provider, raw_ref);
        Self { message, is_auth }
    }

    fn validation(msg: String) -> Self {
        Self {
            message: msg,
            is_auth: false,
        }
    }
}

#[derive(Clone, Debug)]
struct FetchedMail {
    uid: u32,
    sender: String,
    subject: String,
    received_unix: i64,
    received_hhmm: String,
    otp_code: Option<String>,
}

impl FetchedMail {
    fn to_preview(&self) -> MailPreviewItem {
        MailPreviewItem {
            uid: self.uid,
            sender: self.sender.clone(),
            subject: self.subject.clone(),
            received_unix: self.received_unix,
            otp_code: self.otp_code.clone(),
        }
    }

    fn to_otp_delivery(&self) -> Option<OtpDelivery> {
        self.otp_code.as_ref().map(|code| OtpDelivery {
            code: code.clone(),
            sender: self.sender.clone(),
            subject: self.subject.clone(),
            received_hhmm: self.received_hhmm.clone(),
            arrived_at: Instant::now(),
            copied: false,
        })
    }
}

struct ProbeResult {
    total: u32,
    latest_uid: u32,
    uid_validity: Option<u32>,
    recent_mails: Vec<FetchedMail>,
}

enum PollOutcome {
    FullRefresh {
        total: u32,
        prev_baseline_uid: Option<u32>,
        recent_mails: Vec<FetchedMail>,
        has_more: bool,
    },
    Incremental {
        total: Option<u32>,
        has_more: bool,
    },
}

pub struct MailOtpService {
    tx: Sender<MailCmd>,
    incoming: Arc<Mutex<std::collections::VecDeque<OtpDelivery>>>,
    state: Arc<Mutex<MailStatusSnapshot>>,
}

impl MailOtpService {
    pub fn start(on_event: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let incoming = Arc::new(Mutex::new(std::collections::VecDeque::new()));
        let state = Arc::new(Mutex::new(MailStatusSnapshot {
            phase: MailConnectionPhase::Disabled,
            badge_text: "已关闭".into(),
            detail_text: String::new(),
            status_text: "未启用邮箱验证码监听".into(),
            test_result: None,
            saved_credential_key: None,
            recent_otps: Vec::new(),
            recent_mails: Vec::new(),
            inbox_total: None,
        }));
        let inc_bg = incoming.clone();
        let st_bg = state.clone();
        let _ = std::thread::Builder::new()
            .name("pawkit-mail-otp".into())
            .spawn(move || mail_worker_loop(rx, inc_bg, st_bg, Box::new(on_event)));
        Self {
            tx,
            incoming,
            state,
        }
    }

    pub fn sync_config(&self, cfg: MailOtpConfig) {
        let _ = self.tx.send(MailCmd::Sync(cfg));
    }

    pub fn test_connection(&self, cfg: MailOtpConfig, password_override: String) {
        if let Ok(mut g) = self.state.lock() {
            g.phase = MailConnectionPhase::Testing;
            g.badge_text = "测试中…".into();
            g.detail_text = "正在验证邮箱 IMAP TLS 连接…".into();
            g.test_result = None;
            g.saved_credential_key = None;
            g.status_text = "正在验证 IMAP TLS 连接…".into();
        }
        let _ = self.tx.send(MailCmd::Test(cfg, password_override));
    }

    pub fn poll_now(&self) {
        let _ = self.tx.send(MailCmd::PollNow);
    }

    pub fn take_new_otp(&self) -> Option<OtpDelivery> {
        self.incoming.lock().ok()?.pop_front()
    }

    pub fn mark_copied(&self, code: &str) {
        if let Ok(mut g) = self.state.lock() {
            for item in &mut g.recent_otps {
                if item.code == code {
                    item.copied = true;
                }
            }
        }
    }

    pub fn snapshot(&self) -> MailStatusSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn mail_worker_loop(
    rx: Receiver<MailCmd>,
    incoming: Arc<Mutex<std::collections::VecDeque<OtpDelivery>>>,
    state: Arc<Mutex<MailStatusSnapshot>>,
    on_event: Box<dyn Fn() + Send>,
) {
    let mut cfg = MailOtpConfig::default();
    let mut baseline_uid: Option<u32> = None;
    let mut baseline_uid_validity: Option<u32> = None;
    let mut last_account_key = String::new();
    // 认证被拒后等用户重新测试、立即查信或更换账号，再尝试登录。
    let mut auth_blocked_key: Option<String> = None;
    let mut backlog = false;

    loop {
        let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> bool {
            let wait_secs = if cfg.enabled && auth_blocked_key.is_none() {
                if backlog {
                    1
                } else {
                    cfg.poll_secs.clamp(15, 300) as u64
                }
            } else {
                3600
            };
            let mut received = match rx.recv_timeout(Duration::from_secs(wait_secs)) {
                Ok(cmd) => Some(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
            };

            // 合并队列中连续的 Sync / PollNow 指令；若紧接着有 Test 指令，优先执行 Test，避免“先轮询再测试”双次登录
            let mut force_refresh = matches!(received, Some(MailCmd::PollNow));
            if matches!(received, Some(MailCmd::Sync(_) | MailCmd::PollNow)) {
                while let Ok(next_cmd) = rx.try_recv() {
                    match next_cmd {
                        MailCmd::Sync(newer) => received = Some(MailCmd::Sync(newer)),
                        MailCmd::PollNow => {
                            force_refresh = true;
                        }
                        MailCmd::Test(test_cfg, pwd) => {
                            received = Some(MailCmd::Test(test_cfg, pwd));
                            force_refresh = false;
                            break;
                        }
                    }
                }
            }

            if force_refresh {
                auth_blocked_key = None;
            }

            backlog = false;
            match received {
                Some(MailCmd::Sync(new_cfg)) => {
                    let new_key = new_cfg.credential_key();
                    if new_key != last_account_key {
                        baseline_uid = None;
                        baseline_uid_validity = None;
                        last_account_key = new_key;
                        auth_blocked_key = None;
                        clear_mail_deliveries(&incoming, &state);
                    }
                    cfg = new_cfg;
                    if !cfg.enabled {
                        auth_blocked_key = None;
                        clear_mail_deliveries(&incoming, &state);
                        if let Ok(mut g) = state.lock() {
                            g.phase = MailConnectionPhase::Disabled;
                            g.badge_text = "已关闭".into();
                            g.detail_text.clear();
                            g.status_text = "未启用邮箱验证码监听".into();
                            g.test_result = None;
                        }
                        on_event();
                        return true;
                    }
                    if let Err(err) = cfg.endpoint() {
                        if let Ok(mut g) = state.lock() {
                            g.phase = MailConnectionPhase::NeedsConfig;
                            g.badge_text = "待配置".into();
                            g.detail_text = err.clone();
                            g.status_text = err;
                        }
                        on_event();
                        return true;
                    }
                }
                Some(MailCmd::PollNow) => {
                    auth_blocked_key = None;
                    force_refresh = true;
                }
                Some(MailCmd::Test(test_cfg, pwd)) => {
                    let new_key = test_cfg.credential_key();
                    if new_key != last_account_key {
                        baseline_uid = None;
                        baseline_uid_validity = None;
                        last_account_key = new_key.clone();
                        clear_mail_deliveries(&incoming, &state);
                    }
                    cfg = test_cfg.clone();
                    auth_blocked_key = None;

                    let draft = normalize_mail_secret(test_cfg.provider, &pwd);
                    let stored = load_mail_secret(&test_cfg);
                    let replacement = !draft.is_empty() && stored.as_deref() != Some(draft.as_str());
                    let secret = if draft.is_empty() {
                        stored.as_deref().unwrap_or_default()
                    } else {
                        &draft
                    };
                    let prev_baseline = baseline_uid;
                    let res = if secret.is_empty() {
                        Err(MailOpError::validation(
                            "请先填写邮箱客户端授权码或应用专用密码".into(),
                        ))
                    } else {
                        imap_probe_and_seed(&test_cfg, secret).and_then(|probe| {
                            if replacement {
                                save_mail_secret(&test_cfg, secret)
                                    .map_err(MailOpError::validation)?;
                            }
                            Ok(probe)
                        })
                    };
                    match res {
                        Ok(probe) => {
                            if baseline_uid.is_none() || baseline_uid_validity != probe.uid_validity
                            {
                                baseline_uid = Some(probe.latest_uid);
                                baseline_uid_validity = probe.uid_validity;
                            } else if let Some(b) = baseline_uid.as_mut() {
                                *b = (*b).max(probe.latest_uid);
                            }
                            apply_recent_snapshot(
                                probe.recent_mails,
                                prev_baseline,
                                probe.total,
                                &incoming,
                                &state,
                            );
                            let msg = format!(
                                "连接成功！收件箱共 {} 封邮件，后续新验证码邮件将自动提取。",
                                probe.total
                            );
                            if let Ok(mut g) = state.lock() {
                                g.phase = MailConnectionPhase::Connected;
                                g.badge_text = "已连接".into();
                                g.detail_text = msg.clone();
                                g.status_text = msg.clone();
                                g.test_result = Some(Ok(msg));
                                g.saved_credential_key = Some(new_key);
                            }
                        }
                        Err(err) => {
                            if err.is_auth && (!replacement || stored.is_none()) {
                                auth_blocked_key = Some(new_key);
                            }
                            if let Ok(mut g) = state.lock() {
                                g.phase = MailConnectionPhase::Error;
                                g.badge_text = "连接未通过".into();
                                g.detail_text = err.message.clone();
                                g.status_text = format!("连接测试未通过：{}", err.message);
                                g.test_result = Some(Err(err.message));
                            }
                        }
                    }
                    on_event();
                    return true;
                }
                None => {}
            }

            if !cfg.enabled {
                return true;
            }
            let cur_key = cfg.credential_key();
            if auth_blocked_key.as_deref() == Some(cur_key.as_str()) {
                return true;
            }
            if let Err(err) = cfg.endpoint() {
                if let Ok(mut g) = state.lock() {
                    g.phase = MailConnectionPhase::NeedsConfig;
                    g.badge_text = "待配置".into();
                    g.detail_text = err.clone();
                    g.status_text = err;
                }
                on_event();
                return true;
            }
            let Some(secret) = load_mail_secret(&cfg) else {
                if let Ok(mut g) = state.lock() {
                    g.phase = MailConnectionPhase::NeedsConfig;
                    g.badge_text = "待配置".into();
                    g.detail_text = "请填写客户端授权码并点击「保存并测试」".into();
                    g.status_text = "等待配置邮箱授权码".into();
                }
                on_event();
                return true;
            };

            let mut incremental_mails = Vec::new();
            let result = imap_poll_once(
                &cfg,
                &secret,
                &mut baseline_uid,
                &mut baseline_uid_validity,
                force_refresh,
                &mut incremental_mails,
            );
            match result {
                Ok(PollOutcome::FullRefresh {
                    total,
                    prev_baseline_uid,
                    recent_mails,
                    has_more,
                }) => {
                    apply_recent_snapshot(
                        recent_mails,
                        prev_baseline_uid,
                        total,
                        &incoming,
                        &state,
                    );
                    backlog = has_more;
                    let checked = chrono::Local::now().format("%H:%M:%S").to_string();
                    if let Ok(mut g) = state.lock() {
                        g.phase = MailConnectionPhase::Connected;
                        g.badge_text = "已连接".into();
                        g.detail_text = format!("只读守望中（上次检查 {checked}）");
                        g.status_text = format!("守望中（上次检查 {checked}）");
                    }
                    on_event();
                }
                Ok(PollOutcome::Incremental { total, has_more }) => {
                    apply_incremental_mails(incremental_mails, total, &incoming, &state);
                    backlog = has_more;
                    let checked = chrono::Local::now().format("%H:%M:%S").to_string();
                    if let Ok(mut g) = state.lock() {
                        g.phase = MailConnectionPhase::Connected;
                        g.badge_text = "已连接".into();
                        g.detail_text = format!("只读守望中（上次检查 {checked}）");
                        g.status_text = format!("守望中（上次检查 {checked}）");
                    }
                    on_event();
                }
                Err(err) => {
                    if !incremental_mails.is_empty() {
                        apply_incremental_mails(incremental_mails, None, &incoming, &state);
                    }
                    if err.is_auth {
                        auth_blocked_key = Some(cur_key);
                    }
                    if let Ok(mut g) = state.lock() {
                        g.phase = MailConnectionPhase::Error;
                        g.badge_text = if err.is_auth {
                            "认证失败".into()
                        } else {
                            "连接异常".into()
                        };
                        g.detail_text = err.message.clone();
                        g.status_text = format!("暂未连上邮箱：{}", err.message);
                        g.test_result = None;
                    }
                    on_event();
                }
            }
            true
        }));

        match step {
            Ok(true) => {}
            Ok(false) => break,
            Err(payload) => {
                let panic_msg = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "unknown panic".to_string()
                };
                log_mail_diag(&format!(
                    "worker panic recovered: {}",
                    redact_diag_line(&panic_msg)
                ));
                if let Ok(mut g) = state.lock() {
                    g.phase = MailConnectionPhase::Error;
                    g.badge_text = "连接异常".into();
                    g.detail_text =
                        "邮箱同步遇到异常并已自动恢复，请稍后重试或点击「立即查信」。".into();
                    g.status_text = "邮箱同步遇到异常，已自动恢复".into();
                    g.test_result = None;
                }
                on_event();
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

fn clear_mail_deliveries(
    incoming: &Mutex<std::collections::VecDeque<OtpDelivery>>,
    state: &Mutex<MailStatusSnapshot>,
) {
    if let Ok(mut snapshot) = state.lock() {
        snapshot.recent_otps.clear();
        snapshot.recent_mails.clear();
        snapshot.inbox_total = None;
        snapshot.test_result = None;
        snapshot.saved_credential_key = None;
    }
    if let Ok(mut queue) = incoming.lock() {
        queue.clear();
    }
}

fn enqueue_mail_deliveries(
    deliveries: Vec<OtpDelivery>,
    incoming: &Mutex<std::collections::VecDeque<OtpDelivery>>,
    state: &Mutex<MailStatusSnapshot>,
) {
    let (Ok(mut snapshot), Ok(mut queue)) = (state.lock(), incoming.lock()) else {
        return;
    };
    for delivery in deliveries {
        if snapshot.recent_otps.iter().any(|item| item.code == delivery.code) {
            continue;
        }
        snapshot.recent_otps.insert(0, delivery.clone());
        snapshot.recent_otps.truncate(8);
        if queue.len() >= 32 {
            queue.pop_front();
        }
        queue.push_back(delivery);
    }
}

fn apply_recent_snapshot(
    mails_desc: Vec<FetchedMail>,
    prev_baseline_uid: Option<u32>,
    inbox_total: u32,
    incoming: &Mutex<std::collections::VecDeque<OtpDelivery>>,
    state: &Mutex<MailStatusSnapshot>,
) {
    let now_unix = chrono::Local::now().timestamp();
    let (Ok(mut snapshot), Ok(mut queue)) = (state.lock(), incoming.lock()) else {
        return;
    };
    snapshot.inbox_total = Some(inbox_total);
    snapshot.recent_mails = mails_desc
        .iter()
        .take(RECENT_MAIL_LIMIT)
        .map(FetchedMail::to_preview)
        .collect();

    // 从旧到新遍历这批最新邮件，使最新验证码落在 recent_otps[0] 且弹窗按到达顺序投递
    for mail in mails_desc.iter().rev() {
        let Some(delivery) = mail.to_otp_delivery() else {
            continue;
        };
        let is_brand_new = prev_baseline_uid.is_some_and(|prev| mail.uid > prev);
        let age_secs = now_unix.saturating_sub(mail.received_unix);
        if !is_brand_new && age_secs > RECENT_OTP_LOOKBACK_SECS {
            continue;
        }
        if snapshot.recent_otps.iter().any(|item| item.code == delivery.code) {
            continue;
        }
        snapshot.recent_otps.insert(0, delivery.clone());
        snapshot.recent_otps.truncate(8);
        if is_brand_new || age_secs <= RECENT_OTP_POPUP_SECS {
            if queue.len() >= 32 {
                queue.pop_front();
            }
            queue.push_back(delivery);
        }
    }
}

fn apply_incremental_mails(
    mails_asc: Vec<FetchedMail>,
    inbox_total: Option<u32>,
    incoming: &Mutex<std::collections::VecDeque<OtpDelivery>>,
    state: &Mutex<MailStatusSnapshot>,
) {
    let mut deliveries = Vec::new();
    if let Ok(mut snapshot) = state.lock() {
        if let Some(total) = inbox_total {
            snapshot.inbox_total = Some(total);
        }
        for mail in mails_asc {
            let preview = mail.to_preview();
            snapshot.recent_mails.retain(|item| item.uid != preview.uid);
            snapshot.recent_mails.insert(0, preview);
            snapshot.recent_mails.truncate(RECENT_MAIL_LIMIT);
            if let Some(delivery) = mail.to_otp_delivery() {
                deliveries.push(delivery);
            }
        }
    }
    if !deliveries.is_empty() {
        enqueue_mail_deliveries(deliveries, incoming, state);
    }
}

#[cfg(windows)]
fn fetch_latest_uid<S: std::io::Read + std::io::Write>(
    session: &mut imap::Session<S>,
    mbox: &imap::types::Mailbox,
) -> imap::error::Result<u32> {
    if mbox.exists == 0 {
        return Ok(0);
    }
    if let Some(next) = mbox.uid_next.filter(|&next| next > 1) {
        return Ok(next - 1);
    }
    let fetches = session.fetch(mbox.exists.to_string(), "UID")?;
    let latest = fetches.iter().filter_map(|item| item.uid).max();
    match latest {
        Some(uid) => Ok(uid),
        None => session
            .uid_search("ALL")
            .map(|uids| uids.into_iter().max().unwrap_or(0)),
    }
}

#[cfg(windows)]
fn collect_recent_uids_desc<S: std::io::Read + std::io::Write>(
    session: &mut imap::Session<S>,
    mbox: &imap::types::Mailbox,
    limit: usize,
) -> imap::error::Result<(Vec<u32>, u32)> {
    if mbox.exists == 0 {
        return Ok((Vec::new(), 0));
    }
    match session.uid_search("ALL") {
        Ok(uid_set) => {
            let mut uids: Vec<u32> = uid_set.into_iter().collect();
            uids.sort_unstable();
            let latest = uids.last().copied().unwrap_or(0);
            let recent_desc: Vec<u32> = uids.into_iter().rev().take(limit).collect();
            Ok((recent_desc, latest))
        }
        Err(imap::Error::No(_) | imap::Error::Bad(_)) => {
            let latest = fetch_latest_uid(session, mbox)?;
            let recent_desc = if latest > 0 { vec![latest] } else { Vec::new() };
            Ok((recent_desc, latest))
        }
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
fn fetch_recent_mails_with_reconnect(
    cfg: &MailOtpConfig,
    secret: &str,
    session_opt: &mut Option<imap::Session<PrefixedTls>>,
    uids_desc: &[u32],
) -> Vec<FetchedMail> {
    let mut out = Vec::with_capacity(uids_desc.len());
    let mut reconnects_left: u8 = 2;

    for &uid in uids_desc {
        if session_opt.is_none() {
            if reconnects_left == 0 {
                break;
            }
            reconnects_left -= 1;
            match imap_connect(cfg, secret).and_then(|mut s| {
                s.examine("INBOX")
                    .map_err(|e| MailOpError::from_raw(cfg.provider, e.to_string()))?;
                Ok(s)
            }) {
                Ok(s) => *session_opt = Some(s),
                Err(_) => break,
            }
        }
        let Some(session) = session_opt.as_mut() else {
            break;
        };
        match fetch_mail_from_uid(session, uid) {
            Ok(Some(mail)) => out.push(mail),
            Ok(None) => {}
            Err(imap::Error::Parse(err)) => {
                log_mail_diag(&format!(
                    "provider={} op=recent_fetch uid={uid} parse_err={} action=skip_poison_uid_reconnect",
                    cfg.provider.label(),
                    redact_diag_line(&err.to_string())
                ));
                // 会话已失步，立即丢弃连接，绝不调用 logout 或复用会话
                *session_opt = None;
            }
            Err(err) => {
                log_mail_diag(&format!(
                    "provider={} op=recent_fetch uid={uid} err={}",
                    cfg.provider.label(),
                    redact_diag_line(&err.to_string())
                ));
                *session_opt = None;
                break;
            }
        }
    }
    out
}

#[cfg(windows)]
fn imap_probe_and_seed(cfg: &MailOtpConfig, secret: &str) -> Result<ProbeResult, MailOpError> {
    let mut session = imap_connect(cfg, secret)?;
    let mbox = session
        .examine("INBOX")
        .map_err(|e| MailOpError::from_raw(cfg.provider, e.to_string()))?;
    let (uids_desc, latest_uid) = collect_recent_uids_desc(&mut session, &mbox, RECENT_MAIL_LIMIT)
        .map_err(|e| MailOpError::from_raw(cfg.provider, e.to_string()))?;
    let mut session_opt = Some(session);
    let recent_mails = fetch_recent_mails_with_reconnect(cfg, secret, &mut session_opt, &uids_desc);
    if let Some(mut s) = session_opt {
        let _ = s.logout();
    }
    Ok(ProbeResult {
        total: mbox.exists,
        latest_uid,
        uid_validity: mbox.uid_validity,
        recent_mails,
    })
}

#[cfg(not(windows))]
fn imap_probe_and_seed(_cfg: &MailOtpConfig, _secret: &str) -> Result<ProbeResult, MailOpError> {
    Err(MailOpError::validation(
        "仅在 Windows 启用原生 TLS 收信".into(),
    ))
}

#[cfg(windows)]
struct ReadBatchStatus {
    has_more: bool,
    desynced: bool,
}

#[cfg(windows)]
fn imap_poll_once(
    cfg: &MailOtpConfig,
    secret: &str,
    baseline_uid: &mut Option<u32>,
    baseline_uid_validity: &mut Option<u32>,
    force_refresh: bool,
    out_mails: &mut Vec<FetchedMail>,
) -> Result<PollOutcome, MailOpError> {
    let mut session = imap_connect(cfg, secret)?;
    let imap_error = |e: imap::Error| MailOpError::from_raw(cfg.provider, e.to_string());
    let mbox = session.examine("INBOX").map_err(imap_error)?;

    if *baseline_uid_validity != mbox.uid_validity {
        *baseline_uid = None;
    }
    *baseline_uid_validity = mbox.uid_validity;

    if baseline_uid.is_none() || force_refresh {
        let prev_baseline_uid = *baseline_uid;
        let (uids_desc, latest) =
            collect_recent_uids_desc(&mut session, &mbox, RECENT_MAIL_LIMIT)
                .map_err(imap_error)?;
        let mut session_opt = Some(session);
        let recent_mails =
            fetch_recent_mails_with_reconnect(cfg, secret, &mut session_opt, &uids_desc);
        *baseline_uid = Some(prev_baseline_uid.unwrap_or(0).max(latest));
        if let Some(mut s) = session_opt {
            let _ = s.logout();
        }
        return Ok(PollOutcome::FullRefresh {
            total: mbox.exists,
            prev_baseline_uid,
            recent_mails,
            has_more: false,
        });
    }

    let Some(last_uid) = baseline_uid.as_mut() else {
        let _ = session.logout();
        return Ok(PollOutcome::Incremental {
            total: Some(mbox.exists),
            has_more: false,
        });
    };

    if mbox.exists == 0 {
        let _ = session.logout();
        return Ok(PollOutcome::Incremental {
            total: Some(0),
            has_more: false,
        });
    }

    let status = read_new_mails(&mut session, last_uid, out_mails).map_err(imap_error)?;
    if !status.desynced {
        let _ = session.logout();
    }
    Ok(PollOutcome::Incremental {
        total: Some(mbox.exists),
        has_more: status.has_more,
    })
}

#[cfg(windows)]
fn read_new_mails<S: std::io::Read + std::io::Write>(
    session: &mut imap::Session<S>,
    last_uid: &mut u32,
    mails: &mut Vec<FetchedMail>,
) -> imap::error::Result<ReadBatchStatus> {
    const MAIL_BATCH_SIZE: usize = 5;
    let Some(start) = last_uid.checked_add(1) else {
        return Ok(ReadBatchStatus {
            has_more: false,
            desynced: false,
        });
    };
    let mut uids: Vec<u32> = session
        .uid_search(format!("UID {start}:*"))?
        .into_iter()
        .filter(|uid| *uid > *last_uid)
        .collect();
    uids.sort_unstable();
    let more = uids.len() > MAIL_BATCH_SIZE;
    let batch: Vec<u32> = uids.into_iter().take(MAIL_BATCH_SIZE).collect();
    let batch_len = batch.len();
    for (idx, uid) in batch.into_iter().enumerate() {
        match fetch_mail_from_uid(session, uid) {
            Ok(Some(mail)) => {
                mails.push(mail);
                // Preserve the last fully read UID if the server cuts this batch short.
                *last_uid = uid;
            }
            Ok(None) => {
                *last_uid = uid;
            }
            Err(imap::Error::Parse(err)) => {
                log_mail_diag(&format!(
                    "op=read_new_mails uid={uid} parse_err={} action=skip_poison_uid_drop_session",
                    redact_diag_line(&err.to_string())
                ));
                // 毒丸 UID 解析失败会令 imap 2.4 会话失步：跳过该 UID 防止永久卡死，并立即停止复用此会话
                *last_uid = uid;
                return Ok(ReadBatchStatus {
                    has_more: more || (idx + 1 < batch_len),
                    desynced: true,
                });
            }
            Err(err) => return Err(err),
        }
    }
    Ok(ReadBatchStatus {
        has_more: more,
        desynced: false,
    })
}

#[cfg(all(windows, test))]
fn read_new_otps<S: std::io::Read + std::io::Write>(
    session: &mut imap::Session<S>,
    last_uid: &mut u32,
    deliveries: &mut Vec<OtpDelivery>,
) -> imap::error::Result<bool> {
    let mut mails = Vec::new();
    let res = read_new_mails(session, last_uid, &mut mails);
    for mail in mails {
        if let Some(d) = mail.to_otp_delivery() {
            deliveries.push(d);
        }
    }
    res.map(|s| s.has_more)
}

#[cfg(not(windows))]
fn imap_poll_once(
    _cfg: &MailOtpConfig,
    _secret: &str,
    _baseline_uid: &mut Option<u32>,
    _baseline_uid_validity: &mut Option<u32>,
    _force_refresh: bool,
    _out_mails: &mut Vec<FetchedMail>,
) -> Result<PollOutcome, MailOpError> {
    Ok(PollOutcome::Incremental {
        total: None,
        has_more: false,
    })
}

#[cfg(windows)]
struct PrefixedTls {
    prefix: std::io::Cursor<Vec<u8>>,
    inner: native_tls::TlsStream<std::net::TcpStream>,
}

#[cfg(windows)]
impl std::io::Read for PrefixedTls {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.prefix.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        self.inner.read(buf)
    }
}

#[cfg(windows)]
impl std::io::Write for PrefixedTls {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(windows)]
fn read_crlf_line(
    stream: &mut native_tls::TlsStream<std::net::TcpStream>,
    buf: &mut Vec<u8>,
) -> Result<(), String> {
    use std::io::Read;
    let mut b = [0u8; 1];
    loop {
        match stream.read(&mut b) {
            Ok(0) => return Err("服务器断开连接".into()),
            Ok(_) => {
                buf.push(b[0]);
                if buf.ends_with(b"\r\n") {
                    return Ok(());
                }
                if buf.len() > 8192 {
                    return Err("服务器问候行过长".into());
                }
            }
            Err(e) => return Err(format!("网络读取超时或中断：{e}")),
        }
    }
}

// ======================= Windows 系统代理与 HTTP CONNECT 隧道 =======================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpProxyEndpoint {
    pub host: String,
    pub port: u16,
    pub auth_header: Option<String>,
}

fn split_host_port(authority: &str) -> Option<(String, u16)> {
    let trimmed = authority.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (host, port_str) = if let Some(rest) = trimmed.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        let p = after.strip_prefix(':')?;
        (h.trim(), p.trim())
    } else {
        trimmed.rsplit_once(':')?
    };
    if host.is_empty() {
        return None;
    }
    let port = port_str.parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

pub fn parse_http_proxy_url(raw: &str) -> Option<HttpProxyEndpoint> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains('=') && !trimmed.contains("://") {
        trimmed
            .split(';')
            .find_map(|s| s.trim().strip_prefix("https="))
            .or_else(|| trimmed.split(';').find_map(|s| s.trim().strip_prefix("http=")))
            .map(str::trim)?
    } else {
        trimmed
    };
    let rest = if let Some((scheme, after)) = candidate.split_once("://") {
        let scheme_low = scheme.trim().to_ascii_lowercase();
        if scheme_low != "http" && scheme_low != "https" {
            return None;
        }
        after
    } else {
        candidate
    };
    let authority = rest.split('/').next().unwrap_or(rest).trim();
    let (creds, host_port) = match authority.rsplit_once('@') {
        Some((user_pass, hp)) => (Some(user_pass), hp),
        None => (None, authority),
    };
    let (host, port) = split_host_port(host_port)?;
    let auth_header = creds.filter(|c| !c.is_empty()).map(|c| {
        use base64::Engine as _;
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(c.as_bytes())
        )
    });
    Some(HttpProxyEndpoint {
        host,
        port,
        auth_header,
    })
}

pub fn should_bypass_proxy(target_host: &str, proxy_override: Option<&str>) -> bool {
    let host = target_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host == "::1"
        || host == "127.0.0.1"
        || host.starts_with("127.")
    {
        return true;
    }
    let Some(list) = proxy_override else {
        return false;
    };
    for raw_rule in list.split([';', ',']) {
        let rule = raw_rule.trim().to_ascii_lowercase();
        if rule.is_empty() {
            continue;
        }
        if rule == "*" {
            return true;
        }
        if rule == "<local>" {
            if !host.contains('.') {
                return true;
            }
            continue;
        }
        let rule_host = rule.split(':').next().unwrap_or(&rule);
        if let Some(suffix) = rule_host.strip_prefix("*.") {
            if host == suffix || host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if let Some(suffix) = rule_host.strip_prefix('.') {
            if host == suffix || host.ends_with(&format!(".{suffix}")) {
                return true;
            }
        } else if host == rule_host {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn resolve_http_proxy(target_host: &str) -> Option<HttpProxyEndpoint> {
    let no_proxy = std::env::var("NO_PROXY")
        .ok()
        .or_else(|| std::env::var("no_proxy").ok());
    if should_bypass_proxy(target_host, no_proxy.as_deref()) {
        return None;
    }
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            if let Some(ep) = parse_http_proxy_url(&val) {
                return Some(ep);
            }
        }
    }
    let (server, override_list) = pawkit_core::net::read_wininet_proxy_settings()?;
    if should_bypass_proxy(target_host, override_list.as_deref()) {
        return None;
    }
    parse_http_proxy_url(&server)
}

pub fn format_http_connect_request(
    target_host: &str,
    target_port: u16,
    auth_header: Option<&str>,
) -> String {
    let host_part = if target_host.contains(':') && !target_host.starts_with('[') {
        format!("[{target_host}]")
    } else {
        target_host.to_string()
    };
    let authority = format!("{host_part}:{target_port}");
    let mut req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
    );
    if let Some(auth) = auth_header {
        req.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
    }
    req.push_str("\r\n");
    req
}

pub fn parse_http_connect_response(raw: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(raw);
    let status_line = text.lines().next().unwrap_or("").trim();
    let mut parts = status_line.split_whitespace();
    let proto = parts.next().unwrap_or("");
    let code_str = parts.next().unwrap_or("");
    if !proto.to_ascii_uppercase().starts_with("HTTP/") {
        return Err("代理服务器返回了无效的 CONNECT 响应".into());
    }
    let Ok(status) = code_str.parse::<u16>() else {
        return Err("代理服务器返回了无效的状态码".into());
    };
    if (200..300).contains(&status) {
        return Ok(());
    }
    if status == 407 {
        return Err("代理服务器要求身份验证（HTTP 407）".into());
    }
    Err(format!("代理隧道建立失败（HTTP {status}）"))
}

fn connect_tcp_with_timeout(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<std::net::TcpStream, String> {
    use std::net::ToSocketAddrs;
    let mut addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("解析地址 {host}:{port} 失败：{e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("无法解析地址 {host}:{port}"));
    }
    // IPv4 优先：避免本机 IPv6 黑洞导致 4×超时长时间卡顿
    addrs.sort_by_key(|a| !a.is_ipv4());
    let mut last_err = None;
    for addr in addrs {
        match std::net::TcpStream::connect_timeout(&addr, timeout) {
            Ok(sock) => return Ok(sock),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err
        .map(|e| e.to_string())
        .unwrap_or_else(|| "网络不可达".into()))
}

pub fn connect_via_http_proxy(
    proxy: &HttpProxyEndpoint,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> Result<std::net::TcpStream, String> {
    use std::io::{Read, Write};
    let mut tcp = connect_tcp_with_timeout(&proxy.host, proxy.port, timeout)
        .map_err(|e| format!("代理 {}:{} 不可达：{e}", proxy.host, proxy.port))?;
    let _ = tcp.set_read_timeout(Some(timeout));
    let _ = tcp.set_write_timeout(Some(timeout));

    let req = format_http_connect_request(
        target_host,
        target_port,
        proxy.auth_header.as_deref(),
    );
    tcp.write_all(req.as_bytes())
        .map_err(|e| format!("向代理发送 CONNECT 失败：{e}"))?;
    let _ = tcp.flush();

    let mut head = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        match tcp.read(&mut byte) {
            Ok(0) => return Err("代理服务器在握手完成前断开连接".into()),
            Ok(_) => {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") || head.ends_with(b"\n\n") {
                    break;
                }
                if head.len() > 16 * 1024 {
                    return Err("代理服务器响应头过长".into());
                }
            }
            Err(e) => return Err(format!("读取代理响应超时或失败：{e}")),
        }
    }
    parse_http_connect_response(&head)?;
    Ok(tcp)
}

#[cfg(windows)]
fn imap_connect(
    cfg: &MailOtpConfig,
    secret: &str,
) -> Result<imap::Session<PrefixedTls>, MailOpError> {
    use std::io::Write;
    let (host, port, username) = cfg.endpoint().map_err(MailOpError::validation)?;
    let tls = native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .build()
        .map_err(|e| MailOpError::from_raw(cfg.provider, format!("TLS 初始化失败：{e}")))?;

    let direct_timeout = Duration::from_secs(4);
    let proxy_timeout = Duration::from_secs(6);

    // 国内主流邮箱始终优先直连（避免海外代理触发风控），直连失败再自动回退系统代理；
    // 海外及自定义 IMAP 在开启 use_windows_proxy 时优先走系统代理，否则优先直连并在失败时自动回退系统代理。
    let prefer_proxy = !cfg.provider.is_domestic() && cfg.use_windows_proxy;
    let tcp = if prefer_proxy {
        if let Some(proxy) = resolve_http_proxy(&host) {
            match connect_via_http_proxy(&proxy, &host, port, proxy_timeout) {
                Ok(sock) => sock,
                Err(proxy_err) => connect_tcp_with_timeout(&host, port, direct_timeout)
                    .map_err(|direct_err| {
                        MailOpError::from_raw(
                            cfg.provider,
                            format!("无法连接 {host}:{port}（{proxy_err}；直连失败：{direct_err}）"),
                        )
                    })?,
            }
        } else {
            connect_tcp_with_timeout(&host, port, direct_timeout).map_err(|e| {
                MailOpError::from_raw(cfg.provider, format!("连接 {host}:{port} 超时或被拦截：{e}"))
            })?
        }
    } else {
        match connect_tcp_with_timeout(&host, port, direct_timeout) {
            Ok(sock) => sock,
            Err(direct_err) => {
                if let Some(proxy) = resolve_http_proxy(&host) {
                    connect_via_http_proxy(&proxy, &host, port, proxy_timeout).map_err(
                        |proxy_err| {
                            MailOpError::from_raw(
                                cfg.provider,
                                format!("无法连接 {host}:{port}（直连失败：{direct_err}；{proxy_err}）"),
                            )
                        },
                    )?
                } else {
                    return Err(MailOpError::from_raw(
                        cfg.provider,
                        format!("连接 {host}:{port} 超时或被拦截：{direct_err}"),
                    ));
                }
            }
        }
    };

    let timeout = Some(Duration::from_secs(15));
    let _ = tcp.set_read_timeout(timeout);
    let _ = tcp.set_write_timeout(timeout);
    let mut stream = tls
        .connect(&host, tcp)
        .map_err(|e| MailOpError::from_raw(cfg.provider, format!("TLS 证书握手失败：{e}")))?;

    let mut greeting = Vec::new();
    loop {
        let mut line = Vec::new();
        read_crlf_line(&mut stream, &mut line)
            .map_err(|e| MailOpError::from_raw(cfg.provider, e))?;
        let upper = String::from_utf8_lossy(&line).to_ascii_uppercase();
        greeting.extend_from_slice(&line);
        if upper.starts_with("* BYE") {
            return Err(MailOpError::from_raw(cfg.provider, "邮箱服务器拒绝连接"));
        }
        if upper.starts_with("* OK") || upper.starts_with("* PREAUTH") {
            break;
        }
        if greeting.len() > 8192 {
            return Err(MailOpError::from_raw(cfg.provider, "服务器问候响应异常"));
        }
    }

    // 网易 163 / 126 / Yeah 在 LOGIN 前发送一次 RFC 2971 ID，并在登录后再次补发以确保 EXAMINE 不被 Unsafe Login 拦截
    if cfg.provider.needs_rfc2971_id() {
        stream
            .write_all(
                concat!(
                    "J0001 ID (\"name\" \"Pawkit\" \"version\" \"",
                    env!("CARGO_PKG_VERSION"),
                    "\" \"vendor\" \"Pawkit\")\r\n"
                )
                .as_bytes(),
            )
            .map_err(|e| MailOpError::from_raw(cfg.provider, format!("发送 IMAP ID 失败：{e}")))?;
        let _ = stream.flush();
        for _ in 0..16 {
            let mut line = Vec::new();
            read_crlf_line(&mut stream, &mut line)
                .map_err(|e| MailOpError::from_raw(cfg.provider, e))?;
            if line.starts_with(b"J0001 ") {
                break;
            }
        }
    }

    let mut client = imap::Client::new(PrefixedTls {
        prefix: std::io::Cursor::new(greeting),
        inner: stream,
    });
    client
        .read_greeting()
        .map_err(|e| MailOpError::from_raw(cfg.provider, format!("解析服务器问候失败：{e}")))?;
    let mut session = client
        .login(&username, secret)
        .map_err(|(e, _)| MailOpError::from_raw(cfg.provider, e.to_string()))?;

    if cfg.provider.needs_rfc2971_id() {
        let _ = session.run_command_and_check_ok(concat!(
            r#"ID ("name" "Pawkit" "version" ""#,
            env!("CARGO_PKG_VERSION"),
            r#"" "vendor" "Pawkit")"#
        ));
    }

    Ok(session)
}

pub fn join_headers_and_body(headers: &[u8], body: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(headers.len() + body.len() + 4);
    raw.extend_from_slice(headers);
    if headers.ends_with(b"\r\n\r\n") || headers.ends_with(b"\n\n") {
        // 已含空行分隔
    } else if headers.ends_with(b"\r\n") || headers.ends_with(b"\n") {
        raw.extend_from_slice(b"\r\n");
    } else if !headers.is_empty() {
        raw.extend_from_slice(b"\r\n\r\n");
    }
    raw.extend_from_slice(body);
    raw
}

#[cfg(windows)]
const SMALL_MAIL_SIZE_LIMIT: u32 = 262_144;
#[cfg(windows)]
const MAX_MIME_DEPTH: usize = 16;

#[cfg(windows)]
struct TextPartSpec {
    path: Vec<u32>,
    subtype: String,
    charset: String,
    transfer_encoding: String,
}

#[cfg(windows)]
fn collect_text_section_paths(
    body: &imap_proto::BodyStructure<'_>,
    path: &mut Vec<u32>,
    out: &mut Vec<TextPartSpec>,
    is_single_part_text: &mut bool,
    depth: usize,
) {
    if depth >= MAX_MIME_DEPTH {
        return;
    }
    match body {
        imap_proto::BodyStructure::Multipart { bodies, .. } => {
            for (i, sub) in bodies.iter().enumerate() {
                path.push(i as u32 + 1);
                collect_text_section_paths(sub, path, out, is_single_part_text, depth + 1);
                path.pop();
            }
        }
        imap_proto::BodyStructure::Text { common, other, .. }
        | imap_proto::BodyStructure::Basic { common, other, .. } => {
            if common.ty.ty.eq_ignore_ascii_case("text")
                && (common.ty.subtype.eq_ignore_ascii_case("plain")
                    || common.ty.subtype.eq_ignore_ascii_case("html"))
            {
                if path.is_empty() {
                    // 非 multipart 的单段正文没有合法的 1.MIME 段，应直接读取 BODY.PEEK[TEXT] 并与顶层 HEADER 合并
                    *is_single_part_text = true;
                } else {
                    let charset = common
                        .ty
                        .params
                        .as_deref()
                        .and_then(|params| {
                            params.iter().find_map(|(k, v)| {
                                k.eq_ignore_ascii_case("charset")
                                    .then(|| v.trim().to_string())
                                    .filter(|s| !s.is_empty())
                            })
                        })
                        .unwrap_or_else(|| "utf-8".to_string());
                    let transfer_encoding = match &other.transfer_encoding {
                        imap_proto::ContentEncoding::SevenBit => "7bit",
                        imap_proto::ContentEncoding::EightBit => "8bit",
                        imap_proto::ContentEncoding::Binary => "binary",
                        imap_proto::ContentEncoding::Base64 => "base64",
                        imap_proto::ContentEncoding::QuotedPrintable => "quoted-printable",
                        imap_proto::ContentEncoding::Other(s) if !s.trim().is_empty() => s.trim(),
                        imap_proto::ContentEncoding::Other(_) => "8bit",
                    }
                    .to_string();
                    out.push(TextPartSpec {
                        path: path.clone(),
                        subtype: common.ty.subtype.to_ascii_lowercase(),
                        charset,
                        transfer_encoding,
                    });
                }
            }
        }
        imap_proto::BodyStructure::Message { .. } => {}
    }
}

#[cfg(windows)]
fn fetch_mail_from_uid<S: std::io::Read + std::io::Write>(
    session: &mut imap::Session<S>,
    uid: u32,
) -> imap::error::Result<Option<FetchedMail>> {
    use imap_proto::{MessageSection, SectionPath};

    // 第一步：仅请求元数据与邮件头（绝不在初始阶段拉取 BODYSTRUCTURE，规避非标结构触发解析失步）
    let fetched = match session.uid_fetch(
        uid.to_string(),
        "(UID INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER])",
    ) {
        Ok(fetched) => fetched,
        Err(imap::Error::No(_) | imap::Error::Bad(_)) => {
            session.uid_fetch(uid.to_string(), "(UID INTERNALDATE BODY.PEEK[HEADER])")?
        }
        Err(error) => return Err(error),
    };
    let Some(meta) = fetched.iter().find(|item| item.uid == Some(uid)) else {
        return Ok(None);
    };
    let Some(header_bytes) = meta.header() else {
        return Ok(None);
    };
    let (sender, subject) = parse_header_sender_subject(header_bytes);
    let received_unix = meta
        .internal_date()
        .map(|d| d.timestamp())
        .unwrap_or_else(|| chrono::Local::now().timestamp());
    let received_hhmm = meta
        .internal_date()
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|| chrono::Local::now().format("%H:%M").to_string());
    let mut plain_acc = String::new();
    let mut html_acc = String::new();

    match meta.size {
        None => {
            // 服务端未返回 RFC822.SIZE：绝不走无界 BODY.PEEK[TEXT]，始终按 256 KiB 上限分段拉取
            match session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[TEXT]<0.262144>)") {
                Ok(fetched_body) => {
                    if let Some(text) = fetched_body
                        .iter()
                        .find(|item| item.uid == Some(uid))
                        .and_then(|item| item.text())
                    {
                        let raw = join_headers_and_body(header_bytes, text);
                        extract_mime_texts(&raw, &mut plain_acc, &mut html_acc);
                    }
                }
                Err(imap::Error::No(_) | imap::Error::Bad(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Some(mail_size) if mail_size <= SMALL_MAIL_SIZE_LIMIT => {
            // 99% 验证码邮件 <= 256 KiB：直接只读拉取前 128 KiB 正文并用 mailparse 合并头与体解析
            let fetched_body =
                match session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[TEXT]<0.131072>)") {
                    Ok(fetched) => fetched,
                    Err(imap::Error::No(_) | imap::Error::Bad(_)) => {
                        session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[TEXT])")?
                    }
                    Err(error) => return Err(error),
                };
            if let Some(text) = fetched_body
                .iter()
                .find(|item| item.uid == Some(uid))
                .and_then(|item| item.text())
            {
                let raw = join_headers_and_body(header_bytes, text);
                extract_mime_texts(&raw, &mut plain_acc, &mut html_acc);
            }
        }
        Some(_) => {
            // 超大邮件（> 256 KiB）：仅通过 BODYSTRUCTURE 选择性拉取 text/plain / text/html（各上限 64 KiB）
            let mut is_single_part_text = false;
            let bs_fetch = match session.uid_fetch(uid.to_string(), "(UID BODYSTRUCTURE)") {
                Ok(f) => Some(f),
                Err(imap::Error::No(_) | imap::Error::Bad(_)) => None,
                Err(error) => return Err(error),
            };
            if let Some(bs) = bs_fetch
                .as_ref()
                .and_then(|f| f.iter().find(|item| item.uid == Some(uid)))
                .and_then(|item| item.bodystructure())
            {
                let mut parts = Vec::new();
                collect_text_section_paths(
                    bs,
                    &mut Vec::new(),
                    &mut parts,
                    &mut is_single_part_text,
                    0,
                );
            // 优先读取 text/plain；若纯文本已命中验证码则跳过 text/html
            parts.sort_by_key(|p| if p.subtype == "plain" { 0u8 } else { 1u8 });
            if !is_single_part_text {
                for part in parts.into_iter().take(4) {
                    if part.subtype == "html"
                        && !plain_acc.trim().is_empty()
                        && extract_otp(&subject, &plain_acc, &[]).is_some()
                    {
                        continue;
                    }
                    let sec_str = part
                        .path
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(".");
                    let part_fetch = match session.uid_fetch(
                        uid.to_string(),
                        format!("(UID BODY.PEEK[{sec_str}.MIME] BODY.PEEK[{sec_str}]<0.65536>)"),
                    ) {
                        Ok(part_data) => part_data,
                        Err(imap::Error::No(_) | imap::Error::Bad(_)) => continue,
                        Err(error) => return Err(error),
                    };
                    if let Some(pf) = part_fetch.iter().find(|f| f.uid == Some(uid)) {
                        let mime = pf.section(&SectionPath::Part(
                            part.path.clone(),
                            Some(MessageSection::Mime),
                        ));
                        let body = pf.section(&SectionPath::Part(part.path, None));
                        if let Some(b) = body {
                            let fallback_hdr;
                            let hdr = match mime {
                                Some(m) if !m.is_empty() => m,
                                _ => {
                                    fallback_hdr = format!(
                                        "Content-Type: text/{}; charset={}\r\nContent-Transfer-Encoding: {}\r\n\r\n",
                                        part.subtype, part.charset, part.transfer_encoding
                                    )
                                    .into_bytes();
                                    &fallback_hdr
                                }
                            };
                            let raw = join_headers_and_body(hdr, b);
                            extract_mime_texts(&raw, &mut plain_acc, &mut html_acc);
                        }
                    }
                }
            }
        }

        // 单段超大邮件或 BODYSTRUCTURE 未提取到有效文本时，仅回落拉取前 64 KiB 正文（绝不下载完整大附件）
        if is_single_part_text || (plain_acc.trim().is_empty() && html_acc.trim().is_empty()) {
            match session.uid_fetch(uid.to_string(), "(UID BODY.PEEK[TEXT]<0.65536>)") {
                Ok(fetched_body) => {
                    if let Some(text) = fetched_body
                        .iter()
                        .find(|item| item.uid == Some(uid))
                        .and_then(|item| item.text())
                    {
                        let raw = join_headers_and_body(header_bytes, text);
                        extract_mime_texts(&raw, &mut plain_acc, &mut html_acc);
                    }
                }
                Err(imap::Error::No(_) | imap::Error::Bad(_)) => {}
                Err(error) => return Err(error),
            }
        }
        }
    }

    let emph = extract_emphasized_html(&html_acc);
    let otp_code = extract_otp(&subject, &plain_acc, &emph).or_else(|| {
        if !html_acc.trim().is_empty() {
            extract_otp(&subject, &html_to_plain(&html_acc), &emph)
        } else {
            None
        }
    });

    Ok(Some(FetchedMail {
        uid,
        sender,
        subject,
        received_unix,
        received_hhmm,
        otp_code,
    }))
}

fn parse_header_sender_subject(raw_header: &[u8]) -> (String, String) {
    let mut raw = raw_header.to_vec();
    raw.extend_from_slice(b"\r\n\r\n");
    let Ok(parsed) = mailparse::parse_mail(&raw) else {
        return ("邮件通知".into(), String::new());
    };
    let subj = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref().eq_ignore_ascii_case("Subject"))
        .map(|h| h.get_value().trim().to_string())
        .unwrap_or_default();
    let from_hdr = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref().eq_ignore_ascii_case("From"));
    let extract_addr = |list: mailparse::MailAddrList| -> Option<String> {
        list.iter().find_map(|a| match a {
            mailparse::MailAddr::Single(s) => Some(
                s.display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| s.addr.trim().to_string()),
            ),
            mailparse::MailAddr::Group(g) => g.addrs.first().map(|s| {
                s.display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| s.addr.trim().to_string())
            }),
        })
    };
    let sender = from_hdr
        .and_then(|h| {
            mailparse::addrparse_header(h)
                .ok()
                .and_then(extract_addr)
                .or_else(|| {
                    let raw_val = h.get_value();
                    mailparse::addrparse(raw_val.trim())
                        .ok()
                        .and_then(extract_addr)
                        .or_else(|| {
                            let fallback = raw_val
                                .split('<')
                                .next()
                                .unwrap_or(raw_val.as_str())
                                .trim()
                                .trim_matches('"')
                                .trim();
                            (!fallback.is_empty()).then(|| fallback.to_string())
                        })
                })
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "新邮件".into());
    (sender, subj)
}

#[cfg(windows)]
fn extract_mime_texts(raw: &[u8], plain: &mut String, html: &mut String) {
    let Ok(mail) = mailparse::parse_mail(raw) else {
        return;
    };
    fn walk(m: &mailparse::ParsedMail<'_>, plain: &mut String, html: &mut String, depth: usize) {
        if depth >= MAX_MIME_DEPTH {
            return;
        }
        if m.subparts.is_empty() {
            let ct = m.ctype.mimetype.to_ascii_lowercase();
            let decoded = m.get_body().ok().or_else(|| {
                m.get_body_raw()
                    .ok()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            });
            if ct == "text/plain" {
                if let Some(b) = decoded {
                    plain.push_str(&b);
                    plain.push('\n');
                }
            } else if ct == "text/html" {
                if let Some(b) = decoded {
                    html.push_str(&b);
                    html.push('\n');
                }
            }
        } else {
            for sub in &m.subparts {
                walk(sub, plain, html, depth + 1);
            }
        }
    }
    walk(&mail, plain, html, 0);
}

#[cfg(test)]
mod tests {
    use super::*;


    #[cfg(windows)]
    #[test]
    fn inbox_retries_failed_uid_and_delivers_earliest_batch_in_order() {
        use std::io::{self, Cursor, Read, Write};
        struct Wire(Cursor<Vec<u8>>);
        impl Read for Wire {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl Write for Wire {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        fn session(response: Vec<u8>) -> imap::Session<Wire> {
            imap::Client::new(Wire(Cursor::new(response)))
                .login("test@example.test", "fake-test-password")
                .unwrap_or_else(|(error, _)| panic!("{error}"))
        }
        fn append_otp(wire: &mut Vec<u8>, header_tag: u32, uid: u32, body_available: bool) {
            let header = b"Subject: Login verification code\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n";
            let body = format!("Your login verification code is {}. It expires in 5 minutes.", 271000 + uid);
            // Simulate an old server that rejects BODYSTRUCTURE while accepting a read-only header fetch.
            wire.extend_from_slice(format!("a{header_tag} BAD unsupported attribute\r\n").as_bytes());
            let tag = header_tag + 1;
            wire.extend_from_slice(format!("* 1 FETCH (UID {uid} BODY[HEADER] {{{}}}\r\n", header.len()).as_bytes());
            wire.extend_from_slice(header);
            wire.extend_from_slice(format!(")\r\na{tag} OK FETCH\r\n").as_bytes());
            if body_available {
                wire.extend_from_slice(format!("* 1 FETCH (UID {uid} BODY[TEXT] {{{}}}\r\n", body.len()).as_bytes());
                wire.extend_from_slice(body.as_bytes());
                wire.extend_from_slice(format!(")\r\na{} OK FETCH\r\n", tag + 1).as_bytes());
            }
        }

        let mut interrupted = b"a1 OK login\r\n* SEARCH 42 41\r\na2 OK search\r\n".to_vec();
        append_otp(&mut interrupted, 3, 41, true);
        append_otp(&mut interrupted, 6, 42, false);
        let mut last = 40;
        let mut found = Vec::new();
        assert!(read_new_otps(&mut session(interrupted), &mut last, &mut found).is_err());
        assert_eq!(last, 41);
        assert_eq!(found.iter().map(|item| item.code.as_str()).collect::<Vec<_>>(), ["271041"]);

        let mut retry = b"a1 OK login\r\n* SEARCH 48 44 43 42 47 46 45\r\na2 OK search\r\n".to_vec();
        for uid in 42..=46 {
            append_otp(&mut retry, 3 + (uid - 42) * 3, uid, true);
        }
        assert!(read_new_otps(&mut session(retry), &mut last, &mut found).unwrap());
        assert_eq!(last, 46);
        let queue = Mutex::new(std::collections::VecDeque::new());
        let state = Mutex::new(MailStatusSnapshot::default());
        enqueue_mail_deliveries(found, &queue, &state);
        let delivered: Vec<_> = queue.into_inner().unwrap().into_iter().map(|item| item.code).collect();
        assert_eq!(delivered, ["271041", "271042", "271043", "271044", "271045", "271046"]);
    }

    #[test]
    fn otp_extractor_captures_real_codes_and_rejects_orders_and_years() {
        assert_eq!(
            extract_otp("登录安全验证", "您的登录验证码为：482910，5分钟内有效。", &[]),
            Some("482910".into())
        );
        assert_eq!(
            extract_otp(
                "GitHub launch code",
                "Here is your authentication code:\n839204\nDo not share it.",
                &[]
            ),
            Some("839204".into())
        );
        // 订单号、金额、年份绝不能被误判为验证码
        assert_eq!(
            extract_otp("顺丰同城发货通知", "您的猫粮订单号 982341，实付金额 ¥268 元，2026 年送达。", &[]),
            None
        );
        assert_eq!(mask_otp_code("482910"), "48••••");
    }

    #[test]
    fn html_numeric_entities_and_hidden_decoy_spans_are_handled_cleanly() {
        let html = r#"<div>您的验证码为 <span style="display:none">999999</span><strong>&#52;&#56;&#50;&#x39;&#49;&#48;</strong>，请勿泄露。</div>"#;
        let emph = extract_emphasized_html(html);
        let plain = html_to_plain(html);
        assert_eq!(
            extract_otp("安全验证", &plain, &emph),
            Some("482910".into()),
            "应跳过 display:none 干扰串并解码十进制/十六进制 HTML 字符实体"
        );
    }

    #[test]
    fn http_proxy_url_parsing_handles_wininet_urls_auth_and_rejects_socks() {
        assert_eq!(
            parse_http_proxy_url("127.0.0.1:7897"),
            Some(HttpProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 7897,
                auth_header: None,
            })
        );
        assert_eq!(
            parse_http_proxy_url("http=127.0.0.1:8888;https=127.0.0.1:7897"),
            Some(HttpProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 7897,
                auth_header: None,
            })
        );
        assert_eq!(
            parse_http_proxy_url("http://user:pass@127.0.0.1:7897/"),
            Some(HttpProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 7897,
                auth_header: Some("Basic dXNlcjpwYXNz".into()),
            })
        );
        assert_eq!(
            parse_http_proxy_url("http://[::1]:7897"),
            Some(HttpProxyEndpoint {
                host: "::1".into(),
                port: 7897,
                auth_header: None,
            })
        );
        assert_eq!(parse_http_proxy_url("socks5://127.0.0.1:7891"), None);
        assert_eq!(parse_http_proxy_url(""), None);
        assert_eq!(parse_http_proxy_url("127.0.0.1:0"), None);
    }

    #[test]
    fn proxy_bypass_respects_loopback_and_overrides() {
        assert!(should_bypass_proxy("localhost", None));
        assert!(should_bypass_proxy("127.0.0.1", None));
        assert!(!should_bypass_proxy("imap.gmail.com", Some("<local>;*.qq.com")));
        assert!(should_bypass_proxy("mailhost", Some("<local>")));
        assert!(should_bypass_proxy("imap.qq.com", Some("<local>;*.qq.com")));
    }

    #[test]
    fn http_connect_request_formatting_and_response_parsing_are_accurate() {
        let req = format_http_connect_request("imap.gmail.com", 993, Some("Basic dXNlcjpwYXNz"));
        assert!(req.starts_with("CONNECT imap.gmail.com:993 HTTP/1.1\r\n"));
        assert!(req.contains("Host: imap.gmail.com:993\r\n"));
        assert!(req.contains("Proxy-Authorization: Basic dXNlcjpwYXNz\r\n"));
        assert!(req.ends_with("\r\n\r\n"));

        let v6_req = format_http_connect_request("2001:db8::1", 993, None);
        assert!(v6_req.starts_with("CONNECT [2001:db8::1]:993 HTTP/1.1\r\n"));

        assert!(parse_http_connect_response(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_ok());
        assert!(parse_http_connect_response(b"HTTP/1.0 200 OK\r\n\r\n").is_ok());
        assert_eq!(
            parse_http_connect_response(b"HTTP/1.1 407 Proxy Auth Required\r\n\r\n").unwrap_err(),
            "代理服务器要求身份验证（HTTP 407）"
        );
        assert_eq!(
            parse_http_connect_response(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").unwrap_err(),
            "代理隧道建立失败（HTTP 502）"
        );
        assert!(parse_http_connect_response(b"GARBAGE\r\n\r\n").is_err());
    }

    #[test]
    fn http_connect_tunnel_handshakes_over_mock_proxy_and_reports_407_clearly() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for (i, conn) in listener.incoming().take(2).enumerate() {
                let mut sock = conn.unwrap();
                let mut buf = [0u8; 512];
                let n = sock.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(req.starts_with("CONNECT imap.gmail.com:993 HTTP/1.1\r\n"));
                if i == 0 {
                    sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nPIN").unwrap();
                    let _ = sock.flush();
                } else {
                    sock.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n").unwrap();
                    let _ = sock.flush();
                }
            }
        });

        let ep = HttpProxyEndpoint {
            host: "127.0.0.1".into(),
            port,
            auth_header: None,
        };
        let mut tun = connect_via_http_proxy(&ep, "imap.gmail.com", 993, Duration::from_secs(2))
            .expect("200 CONNECT 应成功建立隧道");
        let mut trailing = [0u8; 3];
        tun.read_exact(&mut trailing).unwrap();
        assert_eq!(&trailing, b"PIN", "CONNECT 响应读取不得多读走隧道后续字节");

        let err = connect_via_http_proxy(&ep, "imap.gmail.com", 993, Duration::from_secs(2))
            .unwrap_err();
        assert!(err.contains("407"), "407 错误应清晰提示代理鉴权失败: {err}");

        server.join().unwrap();
    }

    #[test]
    fn mail_normalization_provider_inference_and_mismatch_validation() {
        assert_eq!(
            normalize_mail_email("  123456＠qq.com\u{200b} "),
            "123456@qq.com"
        );
        assert_eq!(
            normalize_mail_secret(MailProvider::Gmail, " abcd efgh ijkl mnop \r\n"),
            "abcdefghijklmnop"
        );
        assert_eq!(
            normalize_mail_secret(MailProvider::Qq, "  xy12 34ab cd56 ef78 "),
            "xy1234abcd56ef78"
        );
        assert_eq!(
            normalize_mail_secret(MailProvider::Custom, "  my secret pass \n"),
            "my secret pass"
        );

        assert_eq!(MailProvider::infer_from_email("u@foxmail.com"), Some(MailProvider::Qq));
        assert_eq!(MailProvider::infer_from_email("u@163.com"), Some(MailProvider::Mail163));
        assert_eq!(MailProvider::infer_from_email("u@126.com"), Some(MailProvider::Mail126));
        assert_eq!(MailProvider::infer_from_email("u@gmail.com"), Some(MailProvider::Gmail));
        assert_eq!(MailProvider::infer_from_email("u@icloud.com"), Some(MailProvider::ICloud));
        assert!(MailProvider::Qq.is_domestic());
        assert!(MailProvider::Mail163.is_domestic());
        assert!(!MailProvider::Gmail.is_domestic());

        let mismatch = MailOtpConfig {
            enabled: true,
            email: "demo@163.com".into(),
            provider: MailProvider::Qq,
            ..Default::default()
        };
        let err = mismatch.endpoint().unwrap_err();
        assert!(
            err.contains("163 邮箱") && err.contains("QQ 邮箱"),
            "错选服务商应给出明确切换提示: {err}"
        );

        let custom = MailOtpConfig {
            enabled: true,
            email: "ops@corp.example".into(),
            provider: MailProvider::Custom,
            custom_host: "imaps://imap.corp.example/".into(),
            custom_port: 993,
            ..Default::default()
        };
        assert_eq!(
            custom.endpoint().unwrap(),
            ("imap.corp.example".into(), 993, "ops@corp.example".into())
        );
    }

    #[test]
    fn imap_error_diagnosis_produces_friendly_chinese_and_classifies_auth() {
        let (qq_msg, qq_auth) = diagnose_imap_error(
            MailProvider::Qq,
            "No Response: [AUTHENTICATIONFAILED] Login fail. Account is abnormal, service is not available",
        );
        assert!(qq_auth, "QQ Account is abnormal 应判定为认证/账号拦截以暂停自动撞库重试");
        assert!(qq_msg.contains("QQ 邮箱") && qq_msg.contains("授权码"));
        assert!(!qq_msg.contains("No Response:"));
        assert!(!qq_msg.contains("AUTHENTICATIONFAILED"));

        let (netease_msg, netease_auth) = diagnose_imap_error(
            MailProvider::Mail163,
            "NO EXAMINE Unsafe Login. Please contact kefu@188.com for help",
        );
        assert!(netease_auth);
        assert!(netease_msg.contains("Unsafe Login"));

        let (timeout_msg, timeout_auth) =
            diagnose_imap_error(MailProvider::Gmail, "connection timed out (os error 10060)");
        assert!(!timeout_auth, "网络超时不应永久暂停轮询");
        assert!(timeout_msg.contains("超时"));
    }

    #[test]
    fn otp_extractor_handles_4_digit_and_security_code_and_single_part_mime_join() {
        assert_eq!(
            extract_otp("登录验证", "您的验证码是 4829，请尽快完成验证。", &[]),
            Some("4829".into())
        );
        assert_eq!(
            extract_otp("账户安全提醒", "您的 Microsoft 安全代码：739201", &[]),
            Some("739201".into())
        );
        // 年份仍必须被拒
        assert_eq!(
            extract_otp("登录验证", "2026 版权所有，如有疑问请联系客服", &[]),
            None
        );

        let raw_hdr = b"From: Auth <no-reply@example.com>\r\nContent-Type: text/plain; charset=utf-8";
        let raw_body = "您的登录验证码为：619482，5分钟内有效。".as_bytes();
        let combined = join_headers_and_body(raw_hdr, raw_body);
        #[cfg(windows)]
        {
            let mut plain = String::new();
            let mut html = String::new();
            extract_mime_texts(&combined, &mut plain, &mut html);
            assert_eq!(extract_otp("登录验证", &plain, &[]), Some("619482".into()));
        }
    }

    #[test]
    fn mail_snapshot_header_is_always_short_even_with_long_legacy_error() {
        let snap = MailStatusSnapshot {
            status_text: "连接测试未通过：邮箱登录被拒绝（请确认已填客户端授权码）：No Response: [AUTHENTICATIONFAILED] Login fail. Account is abnormal".into(),
            ..Default::default()
        };
        let (badge, phase) = snap.resolved_header(true, true, true);
        assert_eq!(phase, MailConnectionPhase::Error);
        assert_eq!(badge, "连接未通过");
        assert!(snap.resolved_detail().contains("连接测试未通过"));

        let (off_badge, off_phase) = snap.resolved_header(false, true, true);
        assert_eq!(off_phase, MailConnectionPhase::Disabled);
        assert_eq!(off_badge, "已关闭");
    }

    #[test]
    fn plugin_meta_reports_expected_metadata() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "mail-otp");
        assert_eq!(meta.name, "邮箱验证码");
        assert_eq!(meta.category, pawkit_core::PluginCategory::Efficiency);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.has_panel);
        assert!(!meta.has_capsule);
        assert!(meta.has_settings);
    }

    #[test]
    fn expanded_providers_inference_hosts_and_microsoft_rejection() {
        assert_eq!(MailProvider::ALL.len(), 11);
        assert_eq!(MailProvider::infer_from_email("u@vip.qq.com"), Some(MailProvider::Qq));
        assert_eq!(MailProvider::infer_from_email("u@vip.163.com"), Some(MailProvider::Mail163));
        assert_eq!(MailProvider::infer_from_email("u@vip.126.com"), Some(MailProvider::Mail126));
        assert_eq!(MailProvider::infer_from_email("u@yeah.net"), Some(MailProvider::Yeah));
        assert_eq!(MailProvider::infer_from_email("u@aliyun.com"), Some(MailProvider::Aliyun));
        assert_eq!(MailProvider::infer_from_email("u@sina.com"), Some(MailProvider::Sina));
        assert_eq!(MailProvider::infer_from_email("u@sina.cn"), Some(MailProvider::Sina));
        assert_eq!(MailProvider::infer_from_email("u@139.com"), Some(MailProvider::Mail139));
        assert_eq!(MailProvider::infer_from_email("u@googlemail.com"), Some(MailProvider::Gmail));
        assert_eq!(MailProvider::infer_from_email("u@me.com"), Some(MailProvider::ICloud));
        assert_eq!(MailProvider::infer_from_email("u@mac.com"), Some(MailProvider::ICloud));

        assert_eq!(MailProvider::Yeah.default_host(), "imap.yeah.net");
        assert_eq!(MailProvider::Aliyun.default_host(), "imap.aliyun.com");
        assert_eq!(MailProvider::Sina.default_host(), "imap.sina.com");
        assert_eq!(MailProvider::Mail139.default_host(), "imap.139.com");
        assert!(MailProvider::Yeah.needs_rfc2971_id());
        assert!(MailProvider::Yeah.is_domestic());
        assert!(MailProvider::Aliyun.is_domestic());
        assert!(MailProvider::Sina.is_domestic());
        assert!(MailProvider::Mail139.is_domestic());
        assert!(!MailProvider::ICloud.is_domestic());
        assert!(!MailOtpConfig::default().use_windows_proxy);

        let msn = MailOtpConfig {
            enabled: true,
            email: "demo@msn.com".into(),
            provider: MailProvider::Custom,
            custom_host: "imap.example.com".into(),
            custom_port: 993,
            ..Default::default()
        };
        assert!(msn.endpoint().unwrap_err().contains("OAuth"));

        for host in [
            "outlook.office365.com",
            "imap-mail.outlook.com",
            "outlook.live.com",
            "imap.outlook.com",
        ] {
            let cfg = MailOtpConfig {
                enabled: true,
                email: "demo@corp.example".into(),
                provider: MailProvider::Custom,
                custom_host: host.into(),
                custom_port: 993,
                ..Default::default()
            };
            assert!(
                cfg.endpoint().unwrap_err().contains("OAuth"),
                "自定义主机 {host} 应提示 Microsoft OAuth 限制"
            );
        }
    }

    #[test]
    fn qq_combined_auth_error_lists_email_code_imap_and_vpn() {
        let (msg, is_auth) = diagnose_imap_error(
            MailProvider::Qq,
            "No Response: [AUTHENTICATIONFAILED] Login fail. Account is abnormal, service is not open, password is incorrect",
        );
        assert!(is_auth);
        assert_eq!(msg, QQ_AUTH_DIAGNOSIS);
        assert!(msg.contains("邮箱地址"));
        assert!(msg.contains("16 位客户端授权码"));
        assert!(msg.contains("IMAP"));
        assert!(msg.contains("代理/VPN"));
    }

    #[test]
    fn html_to_plain_collapses_indentation_explosion_while_keeping_line_breaks() {
        let padding = "    \t   ".repeat(2000);
        let html = format!(
            "<div>{padding}</div><div>   </div><div>   </div><div>\t\t您的登录验证码为：   </div><p>   </p><p>   </p><div>   <strong>749201</strong>   </div>"
        );
        let plain = html_to_plain(&html);
        assert!(
            plain.len() < 120,
            "空白折叠后纯文本应极其紧凑，实际长度={}",
            plain.len()
        );
        assert!(plain.contains('\n'), "应保留行边界换行符: {plain:?}");
        assert!(!plain.contains("\n\n\n"), "不应保留连续多个空行: {plain:?}");
        assert_eq!(
            extract_otp("登录安全验证", &plain, &extract_emphasized_html(&html)),
            Some("749201".into())
        );
    }

    #[test]
    fn parse_header_sender_subject_decodes_chinese_display_names_with_punctuation() {
        use base64::Engine as _;
        let display = "支付宝（官方通知, 安全中心）";
        let b64 = base64::engine::general_purpose::STANDARD.encode(display.as_bytes());
        let subj_b64 = base64::engine::general_purpose::STANDARD.encode("登录安全验证".as_bytes());
        let raw_hdr = format!(
            "From: =?UTF-8?B?{b64}?= <service@example.test>\r\nSubject: =?UTF-8?B?{subj_b64}?=\r\n"
        );
        let (sender, subject) = parse_header_sender_subject(raw_hdr.as_bytes());
        assert_eq!(sender, display);
        assert_eq!(subject, "登录安全验证");
    }

    #[test]
    fn recent_snapshot_surfaces_15_min_otps_and_limits_historical_popups() {
        let now = chrono::Local::now().timestamp();
        let mails_desc = vec![
            FetchedMail {
                uid: 103,
                sender: "Fresh".into(),
                subject: "登录验证码".into(),
                received_unix: now - 30,
                received_hhmm: "12:00".into(),
                otp_code: Some("112233".into()),
            },
            FetchedMail {
                uid: 102,
                sender: "Recent5m".into(),
                subject: "安全验证".into(),
                received_unix: now - 300,
                received_hhmm: "11:55".into(),
                otp_code: Some("445566".into()),
            },
            FetchedMail {
                uid: 101,
                sender: "Old1h".into(),
                subject: "旧验证码".into(),
                received_unix: now - 3600,
                received_hhmm: "11:00".into(),
                otp_code: Some("778899".into()),
            },
        ];
        let queue = Mutex::new(std::collections::VecDeque::new());
        let state = Mutex::new(MailStatusSnapshot::default());
        apply_recent_snapshot(mails_desc, None, 42, &queue, &state);

        let snap = state.lock().unwrap().clone();
        assert_eq!(snap.inbox_total, Some(42));
        assert_eq!(snap.recent_mails.len(), 3);
        assert_eq!(snap.recent_mails[0].uid, 103);
        let otp_codes: Vec<&str> = snap.recent_otps.iter().map(|o| o.code.as_str()).collect();
        assert_eq!(otp_codes, vec!["112233", "445566"]);
        let popup_codes: Vec<String> = queue
            .into_inner()
            .unwrap()
            .into_iter()
            .map(|o| o.code)
            .collect();
        assert_eq!(popup_codes, vec!["112233"]);
    }

    #[cfg(windows)]
    #[test]
    fn parse_error_skips_poison_uid_and_marks_session_desynced() {
        use std::io::{self, Cursor, Read, Write};
        struct Wire {
            input: Cursor<Vec<u8>>,
            output: Arc<Mutex<Vec<u8>>>,
        }
        impl Read for Wire {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.input.read(buf)
            }
        }
        impl Write for Wire {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.output.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        // UID 51 返回畸形 FETCH 响应触发 imap::Error::Parse，UID 52 不得在失步会话上继续拉取
        let raw = b"a1 OK login\r\n* SEARCH 51 52\r\na2 OK search\r\n* 1 FETCH (UID 51 BODY[HEADER] ((((\r\na3 OK fetch\r\n".to_vec();
        let written = Arc::new(Mutex::new(Vec::new()));
        let mut session = imap::Client::new(Wire {
            input: Cursor::new(raw),
            output: written.clone(),
        })
        .login("test@example.test", "fake-test-password")
        .unwrap_or_else(|(e, _)| panic!("{e}"));

        let mut last_uid = 50;
        let mut mails = Vec::new();
        let status = read_new_mails(&mut session, &mut last_uid, &mut mails)
            .expect("毒丸 UID 解析错误应被安全吞并并标记失步");
        assert!(status.desynced);
        assert!(status.has_more, "后续 UID 52 应通过干净重连继续拉取");
        assert_eq!(last_uid, 51, "应越过毒丸 UID 51 避免永久卡死");
        let sent = String::from_utf8_lossy(&written.lock().unwrap()).into_owned();
        assert!(
            !sent.contains("UID FETCH 52"),
            "失步会话绝不得继续请求后续 UID 52: {sent}"
        );
    }

    #[test]
    fn custom_host_validation_rejects_control_chars_and_invalid_bytes() {
        for bad_host in [
            "imap.example.com\r\nProxy-Authorization: x",
            "imap.example.com\nfoo",
            "imap.example.com/path",
            "imap.example.com?x=1",
            "imap.example.com;cmd",
            "imap.中文.com",
        ] {
            let cfg = MailOtpConfig {
                enabled: true,
                email: "user@corp.example".into(),
                provider: MailProvider::Custom,
                custom_host: bad_host.into(),
                custom_port: 993,
                ..Default::default()
            };
            assert!(
                cfg.endpoint().is_err(),
                "非法自定义主机必须被拒绝: {bad_host:?}"
            );
        }

        for ok_host in ["imap.corp.example", "192.168.1.10", "[2001:db8::1]"] {
            let cfg = MailOtpConfig {
                enabled: true,
                email: "user@corp.example".into(),
                provider: MailProvider::Custom,
                custom_host: ok_host.into(),
                custom_port: 993,
                ..Default::default()
            };
            assert!(cfg.endpoint().is_ok(), "合法自定义主机应放行: {ok_host:?}");
        }
    }

    #[test]
    fn custom_mail_credential_keys_are_isolated_by_normalized_host_and_port() {
        let server_a = MailOtpConfig {
            enabled: true,
            email: "Alice@Corp.Example".into(),
            provider: MailProvider::Custom,
            custom_host: "imap.a.test".into(),
            custom_port: 993,
            ..Default::default()
        };
        let server_a_variant = MailOtpConfig {
            enabled: true,
            email: " alice@corp.example ".into(),
            provider: MailProvider::Custom,
            custom_host: " IMAPS://IMAP.A.TEST./ ".into(),
            custom_port: 0,
            ..Default::default()
        };
        let server_b = MailOtpConfig {
            custom_host: "imap.b.test".into(),
            ..server_a.clone()
        };
        let server_a_alt_port = MailOtpConfig {
            custom_port: 1993,
            ..server_a.clone()
        };

        assert_eq!(
            server_a.normalized_server_scope(),
            ("imap.a.test".to_string(), 993)
        );
        assert_eq!(
            server_a.credential_key(),
            server_a_variant.credential_key(),
            "同一自定义服务器的不同写法应规范化为相同凭据键"
        );
        assert_ne!(
            server_a.credential_key(),
            server_b.credential_key(),
            "不同自定义 IMAP 主机绝不能复用同一凭据键"
        );
        assert_ne!(
            server_a.credential_key(),
            server_a_alt_port.credential_key(),
            "不同自定义 IMAP 端口绝不能复用同一凭据键"
        );
        assert_eq!(
            server_a.legacy_credential_key(),
            None,
            "自定义 IMAP 严禁回退至不带主机名的旧凭据键"
        );

        let qq = MailOtpConfig {
            enabled: true,
            email: "Demo@QQ.com".into(),
            provider: MailProvider::Qq,
            custom_host: "ignored.attacker.test".into(),
            custom_port: 1993,
            ..Default::default()
        };
        assert_eq!(qq.normalized_server_scope(), ("imap.qq.com".to_string(), 993));
        assert_eq!(qq.credential_key(), "QQ 邮箱:imap.qq.com:993:demo@qq.com");
        assert_eq!(
            qq.legacy_credential_key().as_deref(),
            Some("QQ 邮箱:demo@qq.com")
        );
    }

    #[test]
    fn redact_diag_line_scrubs_login_authenticate_bearer_and_authorization() {
        assert_eq!(
            redact_diag_line("a1 LOGIN user@example.com supersecret"),
            "a1 LOGIN <redacted>"
        );
        assert_eq!(
            redact_diag_line("a1 AUTHENTICATE PLAIN dXNlcjpwYXNz"),
            "a1 AUTHENTICATE <redacted>"
        );
        assert_eq!(
            redact_diag_line("Header Authorization: Basic dXNlcjpwYXNz"),
            "Header Authorization <redacted>"
        );
        assert_eq!(
            redact_diag_line("token Bearer eyJhbGciOiJIUzI1NiJ9.secret"),
            "token Bearer <redacted>"
        );
        assert!(
            redact_diag_line("[AUTHENTICATIONFAILED] invalid credentials")
                .contains("AUTHENTICATIONFAILED")
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "需要通过环境变量 PAWKIT_LIVE_MAIL_EMAIL 与 PAWKIT_LIVE_MAIL_CODE 手动触发真实邮箱连测"]
    fn live_imap_env_probe() {
        let email = std::env::var("PAWKIT_LIVE_MAIL_EMAIL")
            .expect("missing PAWKIT_LIVE_MAIL_EMAIL");
        let secret = std::env::var("PAWKIT_LIVE_MAIL_CODE")
            .expect("missing PAWKIT_LIVE_MAIL_CODE");
        let provider = MailProvider::infer_from_email(&email).unwrap_or(MailProvider::Qq);
        let cfg = MailOtpConfig {
            enabled: true,
            email,
            provider,
            ..Default::default()
        };
        let seed = imap_probe_and_seed(&cfg, &secret).expect("真实 IMAP 探测与收件箱拉取应成功");
        println!(
            "LIVE_IMAP_OK provider={:?} inbox_total={} latest_uid={:?} recent_count={}",
            provider,
            seed.total,
            seed.latest_uid,
            seed.recent_mails.len()
        );
        for m in &seed.recent_mails {
            println!(
                "  uid={} sender={} subject={} otp={:?}",
                m.uid, m.sender, m.subject, m.otp_code
            );
        }
        assert!(seed.total > 0);
        assert!(!seed.recent_mails.is_empty());
    }
}
