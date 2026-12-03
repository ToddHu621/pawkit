//! Windows 系统代理解析、绕过规则匹配与 HTTP CONNECT 隧道握手。

use std::time::Duration;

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
pub(crate) fn resolve_http_proxy(target_host: &str) -> Option<HttpProxyEndpoint> {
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

pub(crate) fn connect_tcp_with_timeout(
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
