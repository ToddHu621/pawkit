//! IMAP over TLS 会话连接、只读收件箱轮询、BODYSTRUCTURE 选择性文本提取与 MIME 解码。

use crate::config::MailOtpConfig;
#[cfg(all(windows, test))]
use crate::config::OtpDelivery;
#[cfg(windows)]
use crate::otp::{extract_emphasized_html, extract_otp, html_to_plain};
#[cfg(windows)]
use crate::proxy::{connect_tcp_with_timeout, connect_via_http_proxy, resolve_http_proxy};
use crate::service::{FetchedMail, MailOpError, PollOutcome, ProbeResult};
#[cfg(windows)]
use crate::service::{log_mail_diag, redact_diag_line, RECENT_MAIL_LIMIT};
#[cfg(windows)]
use std::time::Duration;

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
pub(crate) fn imap_probe_and_seed(cfg: &MailOtpConfig, secret: &str) -> Result<ProbeResult, MailOpError> {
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
pub(crate) fn imap_probe_and_seed(_cfg: &MailOtpConfig, _secret: &str) -> Result<ProbeResult, MailOpError> {
    Err(MailOpError::validation(
        "仅在 Windows 启用原生 TLS 收信".into(),
    ))
}

#[cfg(windows)]
pub(crate) struct ReadBatchStatus {
    pub(crate) has_more: bool,
    pub(crate) desynced: bool,
}

#[cfg(windows)]
pub(crate) fn imap_poll_once(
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
pub(crate) fn read_new_mails<S: std::io::Read + std::io::Write>(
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
pub(crate) fn read_new_otps<S: std::io::Read + std::io::Write>(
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
pub(crate) fn imap_poll_once(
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
pub(crate) struct PrefixedTls {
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

#[cfg(windows)]
pub(crate) fn imap_connect(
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

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn parse_header_sender_subject(raw_header: &[u8]) -> (String, String) {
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
pub(crate) fn extract_mime_texts(raw: &[u8], plain: &mut String, html: &mut String) {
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
