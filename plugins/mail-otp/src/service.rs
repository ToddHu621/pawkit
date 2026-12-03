//! 邮箱验证码后台监听服务、状态快照与 IMAP 错误中文诊断。

use crate::config::{
    load_mail_secret, normalize_mail_secret, save_mail_secret, MailOtpConfig, MailProvider,
    OtpDelivery,
};
use crate::imap_client::{imap_poll_once, imap_probe_and_seed};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ======================= 后台只读 IMAP 监听服务 =======================

pub(crate) const RECENT_MAIL_LIMIT: usize = 6;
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

pub(crate) const QQ_AUTH_DIAGNOSIS: &str = "QQ 邮箱登录失败，请依次核对：① 邮箱地址是否拼写完整（如 QQ 号位数）；② 16 位客户端授权码是否正确（非 QQ 密码）；③ QQ 邮箱网页版是否已开启 IMAP 服务；若开着代理/VPN 也可暂关后重试。";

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

pub(crate) fn redact_diag_line(raw: &str) -> String {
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

pub(crate) fn log_mail_diag(msg: &str) {
    let dir = pawkit_core::fs_util::config_dir().join("diagnostics");
    pawkit_core::runtime::append_log(&dir, "mail-otp", msg);
}

#[derive(Clone, Debug)]
pub(crate) struct MailOpError {
    pub(crate) message: String,
    pub(crate) is_auth: bool,
}

impl MailOpError {
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn from_raw(provider: MailProvider, raw: impl AsRef<str>) -> Self {
        let raw_ref = raw.as_ref();
        log_mail_diag(&format!(
            "provider={} err={}",
            provider.label(),
            redact_diag_line(raw_ref)
        ));
        let (message, is_auth) = diagnose_imap_error(provider, raw_ref);
        Self { message, is_auth }
    }

    pub(crate) fn validation(msg: String) -> Self {
        Self {
            message: msg,
            is_auth: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FetchedMail {
    pub(crate) uid: u32,
    pub(crate) sender: String,
    pub(crate) subject: String,
    pub(crate) received_unix: i64,
    pub(crate) received_hhmm: String,
    pub(crate) otp_code: Option<String>,
}

impl FetchedMail {
    pub(crate) fn to_preview(&self) -> MailPreviewItem {
        MailPreviewItem {
            uid: self.uid,
            sender: self.sender.clone(),
            subject: self.subject.clone(),
            received_unix: self.received_unix,
            otp_code: self.otp_code.clone(),
        }
    }

    pub(crate) fn to_otp_delivery(&self) -> Option<OtpDelivery> {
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

pub(crate) struct ProbeResult {
    pub(crate) total: u32,
    pub(crate) latest_uid: u32,
    pub(crate) uid_validity: Option<u32>,
    pub(crate) recent_mails: Vec<FetchedMail>,
}

pub(crate) enum PollOutcome {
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

pub(crate) fn enqueue_mail_deliveries(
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

pub(crate) fn apply_recent_snapshot(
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
