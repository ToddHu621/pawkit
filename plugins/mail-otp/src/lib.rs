//! 邮箱验证码叼信服务（IMAP over TLS 只读监听 + 加权防误判验证码提取 + 自动防窥打码）。
//!
//! - 密码/授权码仅存于 Windows 凭据管理器（`Pawkit.Mail`，自动兼容读取旧版 `Peeko.Mail`），绝不落盘 `settings.json`。
//! - 使用 `EXAMINE INBOX` 只读检查与 `BODYSTRUCTURE` 分段读取，不改邮件未读状态、不下载二进制大附件。
//! - 复制后或超过 60 秒自动打码隐藏（如 `48••••`），且复制时附带敏感剪贴板标记不入历史。

mod config;
mod imap_client;
mod otp;
mod proxy;
mod service;

#[cfg(test)]
mod tests;

pub use config::{
    delete_mail_secret, has_mail_secret, load_mail_secret, mask_otp_code, normalize_mail_email,
    normalize_mail_secret, plugin_meta, save_mail_secret, verify_mail_login, MailOtpConfig,
    MailProvider, OtpDelivery, CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE,
};
pub use imap_client::join_headers_and_body;
pub use otp::{extract_emphasized_html, extract_otp, html_to_plain, OTP_THRESHOLD};
pub use proxy::{
    connect_via_http_proxy, format_http_connect_request, parse_http_connect_response,
    parse_http_proxy_url, should_bypass_proxy, HttpProxyEndpoint,
};
pub use service::{
    diagnose_imap_error, MailConnectionPhase, MailOtpService, MailPreviewItem, MailStatusSnapshot,
};
