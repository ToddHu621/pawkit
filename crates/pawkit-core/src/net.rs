//! Windows 系统代理读取与直连/代理智能回退 HTTP 客户端构造。

use std::time::Duration;

const DEFAULT_MAX_REDIRECTS: u32 = 3;
const MAX_TOTAL_TIMEOUT: Duration = Duration::from_secs(25);

/// 解析 Windows `ProxyServer` 字符串（支持单地址 `127.0.0.1:7897` 与多协议 `http=...;https=...`）。
pub fn parse_proxy_server_str(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let server = if trimmed.contains('=') {
        trimmed
            .split(';')
            .find_map(|s| s.trim().strip_prefix("https="))
            .or_else(|| trimmed.split(';').find_map(|s| s.trim().strip_prefix("http=")))
            .map(str::trim)?
    } else {
        trimmed
    };
    if server.is_empty() {
        None
    } else if server.contains("://") {
        Some(server.to_string())
    } else {
        Some(format!("http://{server}"))
    }
}

/// 读取环境变量代理或 Windows 系统代理（`HKCU\...\Internet Settings`）。
pub fn system_proxy_url() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        if let Ok(val) = std::env::var(key) {
            let t = val.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
        };
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
        let mut enabled = 0u32;
        let mut size = 4u32;
        unsafe {
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyEnable"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut enabled as *mut u32).cast()),
                Some(&mut size),
            )
            .is_err()
                || enabled == 0
            {
                return None;
            }
        }
        let mut buf = [0u16; 1024];
        size = (buf.len() * 2) as u32;
        unsafe {
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyServer"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .is_err()
            {
                return None;
            }
        }
        let len = buf.iter().position(|v| *v == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..len]);
        parse_proxy_server_str(&raw)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 读取 Windows Internet Settings 的 `ProxyServer` 与可选 `ProxyOverride`（仅在 `ProxyEnable != 0` 时返回）。
pub fn read_wininet_proxy_settings() -> Option<(String, Option<String>)> {
    #[cfg(windows)]
    {
        use windows::core::w;
        use windows::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
        };
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
        let mut enabled = 0u32;
        let mut size = 4u32;
        unsafe {
            if RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("ProxyEnable"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut enabled as *mut u32).cast()),
                Some(&mut size),
            )
            .is_err()
                || enabled == 0
            {
                return None;
            }
        }
        let read_sz = |name| -> Option<String> {
            let mut buf = [0u16; 1024];
            let mut sz = (buf.len() * 2) as u32;
            unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key,
                    name,
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut sz),
                )
                .ok()
                .ok()?;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..len]))
        };
        let server = read_sz(w!("ProxyServer"))?;
        let override_list = read_sz(w!("ProxyOverride"));
        Some((server, override_list))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 优先返回 IPv4 地址的 DNS 解析器（双栈网络优先走 IPv4，纯 IPv6 网络无缝回退 IPv6）。
/// 避免海外 IP 地理库对国内运营商动态 IPv6 段定位严重漂移。
fn ipv4_first_resolve(netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    let mut addrs: Vec<std::net::SocketAddr> = netloc.to_socket_addrs()?.collect();
    addrs.sort_by_key(|addr| !addr.is_ipv4());
    Ok(addrs)
}

/// 构建严格直连的 HTTP 客户端（显式忽略 `HTTP_PROXY`/`HTTPS_PROXY` 等环境变量）。
pub fn build_direct_http_agent(connect_timeout: Duration, timeout: Duration) -> ureq::Agent {
    let total = timeout.min(MAX_TOTAL_TIMEOUT);
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(connect_timeout.min(total))
        .timeout(total)
        .redirects(DEFAULT_MAX_REDIRECTS)
        .build()
}

/// 构建严格直连且优先 IPv4 的 HTTPS 客户端（专用于本机网络出口自动定位）。
pub fn build_direct_ipv4_https_agent(connect_timeout: Duration, timeout: Duration) -> ureq::Agent {
    let total = timeout.min(MAX_TOTAL_TIMEOUT);
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .resolver(ipv4_first_resolve)
        .https_only(true)
        .timeout_connect(connect_timeout.min(total))
        .timeout(total)
        .redirects(DEFAULT_MAX_REDIRECTS)
        .build()
}

/// 构建显式走系统/环境变量代理的 HTTP 客户端（若未配置代理返回 `None`）。
pub fn build_proxy_http_agent(connect_timeout: Duration, timeout: Duration) -> Option<ureq::Agent> {
    proxy_http_agent(connect_timeout, timeout, false, DEFAULT_MAX_REDIRECTS)
}

pub fn build_proxy_https_agent(connect_timeout: Duration, timeout: Duration) -> Option<ureq::Agent> {
    proxy_http_agent(connect_timeout, timeout, true, DEFAULT_MAX_REDIRECTS)
}

fn proxy_http_agent(
    connect_timeout: Duration,
    timeout: Duration,
    https_only: bool,
    max_redirects: u32,
) -> Option<ureq::Agent> {
    let proxy = system_proxy_url().and_then(|u| ureq::Proxy::new(&u).ok())?;
    let total = timeout.min(MAX_TOTAL_TIMEOUT);
    Some(
        ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .timeout_connect(connect_timeout.min(total))
            .timeout(total)
            .https_only(https_only)
            .redirects(max_redirects)
            .proxy(proxy)
            .build(),
    )
}

/// 构建强制 HTTPS 且支持系统代理回退的客户端列表：`[代理Agent(若有), 直连Agent]`。
pub fn build_https_agents(
    connect_timeout: Duration,
    read_timeout: Duration,
    max_redirects: u32,
) -> Vec<ureq::Agent> {
    let total = read_timeout.clamp(Duration::from_secs(1), MAX_TOTAL_TIMEOUT);
    let connect = connect_timeout.min(total);
    let read = read_timeout.min(total);
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(true)
        .redirects(max_redirects)
        .timeout_connect(connect)
        .timeout_read(read)
        .timeout(total)
        .build();
    let proxy = system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .https_only(true)
                .redirects(max_redirects)
                .timeout_connect(connect)
                .timeout_read(read)
                .timeout(total)
                .proxy(proxy)
                .build()
        });
    match proxy {
        Some(p) => vec![p, direct],
        None => vec![direct],
    }
}

/// 构建带系统代理回退的 HTTP 客户端列表：`[代理Agent(若有), 直连Agent]`。
pub fn build_http_agents(connect_timeout: Duration, timeout: Duration) -> Vec<ureq::Agent> {
    build_http_agents_ordered(false, connect_timeout, timeout)
}

/// 按目标域名智能排序直连与系统代理顺序：
/// 国内音乐域名（网易云 / QQ 音乐 / 酷狗）优先直连、失败再回退代理，避免本地代理分流异常拖慢或阻断查词；
/// 境外域名（如 `lrclib.net`）优先代理、失败再直连。
pub fn build_http_agents_for_url(
    url: &str,
    connect_timeout: Duration,
    timeout: Duration,
) -> Vec<ureq::Agent> {
    let low = url.to_ascii_lowercase();
    let domestic_direct_first = low.contains("music.163.com")
        || low.contains("126.net")
        || low.contains("y.qq.com")
        || low.contains("kugou.com");
    build_http_agents_ordered(domestic_direct_first, connect_timeout, timeout)
}

fn build_http_agents_ordered(
    direct_first: bool,
    connect_timeout: Duration,
    timeout: Duration,
) -> Vec<ureq::Agent> {
    let direct = build_direct_http_agent(connect_timeout, timeout);
    let proxy_agent = build_proxy_http_agent(connect_timeout, timeout);
    match (direct_first, proxy_agent) {
        (true, Some(p)) => vec![direct, p],
        (false, Some(p)) => vec![p, direct],
        (_, None) => vec![direct],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_proxy_server_str_handles_single_multi_protocol_and_empty() {
        assert_eq!(parse_proxy_server_str(""), None);
        assert_eq!(parse_proxy_server_str("   "), None);
        assert_eq!(
            parse_proxy_server_str("127.0.0.1:7897"),
            Some("http://127.0.0.1:7897".to_string())
        );
        assert_eq!(
            parse_proxy_server_str("http://127.0.0.1:7890"),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            parse_proxy_server_str("socks5://127.0.0.1:1080"),
            Some("socks5://127.0.0.1:1080".to_string())
        );
        assert_eq!(
            parse_proxy_server_str("http=127.0.0.1:8080;https=127.0.0.1:8443"),
            Some("http://127.0.0.1:8443".to_string())
        );
        assert_eq!(
            parse_proxy_server_str("ftp=127.0.0.1:2121;http=127.0.0.1:8080"),
            Some("http://127.0.0.1:8080".to_string())
        );
        assert_eq!(
            parse_proxy_server_str("ftp=127.0.0.1:2121"),
            None
        );
        assert_eq!(parse_proxy_server_str("https=   "), None);
    }

    #[test]
    fn build_http_agents_always_returns_at_least_direct_agent() {
        let agents = build_http_agents(Duration::from_secs(2), Duration::from_secs(5));
        assert!(!agents.is_empty());
        let domestic = build_http_agents_for_url(
            "https://music.163.com/api/song/lyric",
            Duration::from_secs(2),
            Duration::from_secs(5),
        );
        assert!(!domestic.is_empty());
        let _ = build_direct_ipv4_https_agent(Duration::from_secs(2), Duration::from_secs(5));
    }

    #[test]
    fn build_https_agents_enforces_https_only() {
        let agents = build_https_agents(Duration::from_secs(2), Duration::from_secs(15), 3);
        assert!(!agents.is_empty());
        for agent in &agents {
            let err = agent
                .get("http://example.com/")
                .call()
                .expect_err("https_only agent must reject plain http://");
            assert!(
                matches!(err, ureq::Error::Transport(_)),
                "expected transport error for insecure http://, got: {err:?}"
            );
        }
    }

    #[test]
    fn ipv4_first_resolve_orders_ipv4_before_ipv6() {
        let addrs = ipv4_first_resolve("localhost:80").expect("localhost resolves");
        assert!(!addrs.is_empty());
        let first_v6 = addrs.iter().position(|a| a.is_ipv6());
        let last_v4 = addrs.iter().rposition(|a| a.is_ipv4());
        if let (Some(v4), Some(v6)) = (last_v4, first_v6) {
            assert!(v4 < v6, "IPv4 addresses must precede IPv6: {addrs:?}");
        }
    }
}
