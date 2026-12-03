use super::*;
use crate::imap_client::parse_header_sender_subject;
#[cfg(windows)]
use crate::imap_client::{
    extract_mime_texts, imap_probe_and_seed, read_new_mails, read_new_otps,
};
#[cfg(windows)]
use crate::service::enqueue_mail_deliveries;
use crate::service::{apply_recent_snapshot, redact_diag_line, FetchedMail, QQ_AUTH_DIAGNOSIS};
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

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
