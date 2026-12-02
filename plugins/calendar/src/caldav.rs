//! CalDAV 只读日历同步引擎（飞书 / 钉钉 / iCloud / 自定义 CalDAV）：
//! - `PROPFIND` 自动发现 `current-user-principal` → `calendar-home-set` → 支持 `VEVENT` 的日历集合；
//! - `REPORT calendar-query` 拉取 `[now - 7d, now + 60d]` 窗口日程，必要时自动回退 `calendar-multiget`；
//! - 复用 `parse_ics_events(..., CalendarSource::CalDav)` 解析 VEVENT 并展开重复日程；
//! - 严禁落盘密码：账号配置仅保存至 `%APPDATA%\Pawkit\calendar-caldav.json`，密码仅进 Windows 凭据管理器（`Pawkit.Calendar`，自动兼容读取旧版 `Peeko.Calendar`）。

use crate::{parse_ics_events, CalendarEvent, CalendarSource};
use base64::Engine as _;
use chrono::{Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const CREDENTIAL_SERVICE: &str = "Pawkit.Calendar";
pub const LEGACY_CREDENTIAL_SERVICE: &str = "Peeko.Calendar";

const DAV_NS: &str = "DAV:";
const CALDAV_NS: &str = "urn:ietf:params:xml:ns:caldav";
const MAX_DAV_XML_BYTES: usize = 6 * 1024 * 1024;
const MAX_CALENDARS: usize = 12;
const MAX_DISCOVERY_STEPS: usize = 8;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:resourcetype/>
    <d:displayname/>
    <d:current-user-principal/>
    <c:calendar-home-set/>
    <c:supported-calendar-component-set/>
  </d:prop>
</d:propfind>"#;

// ==================== 平台定义 ====================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalDavProvider {
    #[default]
    Feishu,
    DingTalk,
    ICloud,
    Custom,
}

impl CalDavProvider {
    pub const ALL: [Self; 4] = [Self::Feishu, Self::DingTalk, Self::ICloud, Self::Custom];

    pub fn key(self) -> &'static str {
        match self {
            Self::Feishu => "feishu",
            Self::DingTalk => "dingtalk",
            Self::ICloud => "icloud",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Feishu => "飞书",
            Self::DingTalk => "钉钉",
            Self::ICloud => "iCloud",
            Self::Custom => "自定义 CalDAV",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Feishu => "飞书",
            Self::DingTalk => "钉钉",
            Self::ICloud => "iCloud",
            Self::Custom => "自定义",
        }
    }

    pub fn default_server(self) -> &'static str {
        match self {
            Self::Feishu => "https://caldav.feishu.cn/calendars/",
            Self::DingTalk => "https://calendar.dingtalk.com",
            Self::ICloud => "https://caldav.icloud.com/",
            Self::Custom => "",
        }
    }

    pub fn custom_server(self) -> bool {
        matches!(self, Self::Custom)
    }

    pub fn server_hint(self) -> &'static str {
        "https://example.com/remote.php/dav"
    }

    pub fn guide(self) -> [&'static str; 3] {
        match self {
            Self::Feishu => [
                "打开飞书桌面端，点击右上角头像 → 设置",
                "进入「日历」→「CalDAV 同步配置」→ 选择「其它设备」",
                "点击生成，复制用户名和专用密码填到上方（支持一键识别）",
            ],
            Self::DingTalk => [
                "打开钉钉桌面端 → 进入「日历」",
                "点击「日历设置」→「同步至其他日历 / CalDAV」",
                "生成同步账号，复制用户名和专用密码填到上方",
            ],
            Self::ICloud => [
                "用浏览器打开 account.apple.com 并登录 Apple 账户",
                "进入「登录与安全」→「App 专用密码」→ 生成一个（备注可填「小兜」）",
                "用户名填 Apple ID 邮箱，密码填刚生成的 App 专用密码",
            ],
            Self::Custom => [
                "服务器填写日历服务的 CalDAV 地址，例如 https://example.com/remote.php/dav",
                "用户名和密码填写该服务账号；若支持「应用专用密码」建议单独生成",
                "小兜仅做只读同步，会自动发现该账号下支持日程（VEVENT）的日历",
            ],
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key.trim().to_ascii_lowercase().as_str() {
            "dingtalk" => Self::DingTalk,
            "icloud" => Self::ICloud,
            "custom" => Self::Custom,
            _ => Self::Feishu,
        }
    }
}

// ==================== 账号配置（严禁包含密码） ====================

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalDavAccountConfig {
    pub enabled: bool,
    pub provider: CalDavProvider,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovered_href: Option<String>,
}

impl CalDavAccountConfig {
    /// 返回规范化后的服务器入口地址。
    pub fn effective_server(&self) -> Option<String> {
        if self.provider.custom_server() {
            self.server_url.as_deref().and_then(normalize_server)
        } else if let Some(override_url) = self.server_url.as_deref().filter(|s| !s.trim().is_empty())
        {
            normalize_server(override_url)
        } else {
            normalize_server(self.provider.default_server())
        }
    }

    pub fn is_ready(&self) -> bool {
        self.enabled && !self.username.trim().is_empty() && self.effective_server().is_some()
    }
}

pub fn config_path() -> PathBuf {
    pawkit_core::fs_util::config_dir().join("calendar-caldav.json")
}

pub fn load_config() -> Option<CalDavAccountConfig> {
    let raw = std::fs::read(config_path()).ok()?;
    let cfg: CalDavAccountConfig = serde_json::from_slice(&raw).ok()?;
    Some(cfg)
}

pub fn save_config(cfg: &CalDavAccountConfig) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(cfg).map_err(|e| format!("序列化 CalDAV 配置失败：{e}"))?;
    pawkit_core::fs_util::atomic_write(&config_path(), &data)
        .map_err(|e| format!("保存 CalDAV 配置失败：{e}"))
}

pub fn clear_config() -> Result<(), String> {
    match std::fs::remove_file(config_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("清除 CalDAV 配置失败：{e}")),
    }
}

pub fn is_configured_and_enabled() -> bool {
    load_config().is_some_and(|c| c.is_ready())
}

// ==================== Windows 凭据管理器 ====================

pub mod secrets {
    use super::{CalDavProvider, CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE};

    /// 将 CalDAV 服务器地址规范化为 `<scheme>://<host>:<port>` 范围键，用于按服务器严格隔离凭据。
    pub fn normalize_endpoint_scope(provider: CalDavProvider, server_url: &str) -> String {
        let trimmed = server_url.trim();
        let raw = if trimmed.is_empty() && !provider.custom_server() {
            provider.default_server().trim()
        } else {
            trimmed
        };
        if raw.is_empty() {
            return String::new();
        }
        let with_scheme = if let Some(idx) = raw.find("://") {
            let scheme = &raw[..idx];
            let rest = &raw[idx + 3..];
            if scheme.eq_ignore_ascii_case("webcal")
                || scheme.eq_ignore_ascii_case("caldav")
                || scheme.eq_ignore_ascii_case("caldavs")
            {
                format!("https://{rest}")
            } else {
                raw.to_string()
            }
        } else {
            format!("https://{raw}")
        };
        let Ok(url) = url::Url::parse(&with_scheme) else {
            return String::new();
        };
        if !url.username().is_empty() || url.password().is_some() {
            return String::new();
        }
        let scheme = url.scheme().to_ascii_lowercase();
        if scheme != "https" && scheme != "http" {
            return String::new();
        }
        let host = match url.host() {
            Some(url::Host::Domain(domain)) => {
                let normalized = domain.trim_end_matches('.').to_ascii_lowercase();
                if normalized.is_empty() {
                    return String::new();
                }
                normalized
            }
            Some(url::Host::Ipv4(ip)) => ip.to_string(),
            Some(url::Host::Ipv6(ip)) => format!("[{ip}]"),
            None => return String::new(),
        };
        let port = url
            .port_or_known_default()
            .unwrap_or(if scheme == "http" { 80 } else { 443 });
        format!("{scheme}://{host}:{port}")
    }

    pub fn credential_key(provider: CalDavProvider, server_url: &str, username: &str) -> String {
        let scope = normalize_endpoint_scope(provider, server_url);
        format!(
            "{}:{}:{}",
            provider.key(),
            scope,
            username.trim().to_ascii_lowercase()
        )
    }

    /// 兼容历史不带服务器地址的凭据键：仅限内置固定官方主机且目标主机未偏离默认主机时允许回退；
    /// 自定义 CalDAV 严禁回退。
    pub fn legacy_credential_key(
        provider: CalDavProvider,
        server_url: &str,
        username: &str,
    ) -> Option<String> {
        let default_url = provider.default_server();
        if provider.custom_server() || default_url.is_empty() {
            return None;
        }
        let default_scope = normalize_endpoint_scope(provider, default_url);
        let actual_scope = normalize_endpoint_scope(provider, server_url);
        if default_scope.is_empty() || actual_scope != default_scope {
            return None;
        }
        let user = username.trim().to_ascii_lowercase();
        if user.is_empty() {
            return None;
        }
        Some(format!("{}:{user}", provider.key()))
    }

    #[cfg(windows)]
    pub fn save_password(
        provider: CalDavProvider,
        server_url: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        if username.trim().is_empty() {
            return Err("请先填写用户名".into());
        }
        if normalize_endpoint_scope(provider, server_url).is_empty() {
            return Err("请先填写有效的日历服务器地址".into());
        }
        let key = credential_key(provider, server_url, username);
        let entry = keyring::Entry::new(CREDENTIAL_SERVICE, &key)
            .map_err(|e| format!("Windows 凭据管理器不可用：{e}"))?;
        entry
            .set_password(password)
            .map_err(|e| format!("保存日历密码到凭据管理器失败：{e}"))?;
        if let Ok(old) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, &key) {
            let _ = old.delete_credential();
        }
        if let Some(legacy_key) = legacy_credential_key(provider, server_url, username) {
            if let Ok(old) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, &legacy_key) {
                let _ = old.delete_credential();
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    pub fn load_password(
        provider: CalDavProvider,
        server_url: &str,
        username: &str,
    ) -> Result<String, String> {
        if username.trim().is_empty() {
            return Err("未填写用户名".into());
        }
        if normalize_endpoint_scope(provider, server_url).is_empty() {
            return Err("未填写有效的日历服务器地址".into());
        }
        let key = credential_key(provider, server_url, username);
        let entry = keyring::Entry::new(CREDENTIAL_SERVICE, &key)
            .map_err(|e| format!("Windows 凭据管理器不可用：{e}"))?;
        if let Ok(password) = entry.get_password() {
            if !password.is_empty() {
                return Ok(password);
            }
        }
        let legacy_key = legacy_credential_key(provider, server_url, username);
        if let Some(ref lk) = legacy_key {
            if let Ok(legacy_entry) = keyring::Entry::new(CREDENTIAL_SERVICE, lk) {
                if let Ok(password) = legacy_entry.get_password() {
                    if !password.is_empty() {
                        return Ok(password);
                    }
                }
            }
        }
        // 向下兼容旧版 `Peeko.Calendar`，命中后自动回写至 `Pawkit.Calendar`
        for candidate_key in std::iter::once(key.as_str()).chain(legacy_key.as_deref()) {
            if let Ok(old_entry) = keyring::Entry::new(LEGACY_CREDENTIAL_SERVICE, candidate_key) {
                if let Ok(password) = old_entry.get_password() {
                    if !password.is_empty() {
                        let _ = entry.set_password(&password);
                        return Ok(password);
                    }
                }
            }
        }
        Err("未找到已保存的日历密码".to_string())
    }

    #[cfg(windows)]
    pub fn delete_password(provider: CalDavProvider, server_url: &str, username: &str) {
        if username.trim().is_empty() {
            return;
        }
        for service in [CREDENTIAL_SERVICE, LEGACY_CREDENTIAL_SERVICE] {
            if !normalize_endpoint_scope(provider, server_url).is_empty() {
                let key = credential_key(provider, server_url, username);
                if let Ok(entry) = keyring::Entry::new(service, &key) {
                    let _ = entry.delete_credential();
                }
            }
            if let Some(legacy_key) = legacy_credential_key(provider, server_url, username) {
                if let Ok(entry) = keyring::Entry::new(service, &legacy_key) {
                    let _ = entry.delete_credential();
                }
            }
        }
    }

    #[cfg(windows)]
    pub fn has_password(provider: CalDavProvider, server_url: &str, username: &str) -> bool {
        if username.trim().is_empty() {
            return false;
        }
        load_password(provider, server_url, username)
            .map(|p| !p.is_empty())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    pub fn save_password(
        _provider: CalDavProvider,
        _server_url: &str,
        _username: &str,
        _password: &str,
    ) -> Result<(), String> {
        Err("仅 Windows 支持系统凭据管理器".into())
    }

    #[cfg(not(windows))]
    pub fn load_password(
        _provider: CalDavProvider,
        _server_url: &str,
        _username: &str,
    ) -> Result<String, String> {
        Err("仅 Windows 支持系统凭据管理器".into())
    }

    #[cfg(not(windows))]
    pub fn delete_password(_provider: CalDavProvider, _server_url: &str, _username: &str) {}

    #[cfg(not(windows))]
    pub fn has_password(_provider: CalDavProvider, _server_url: &str, _username: &str) -> bool {
        false
    }
}

// ==================== URL 规范化、同源校验与账密粘贴解析 ====================

/// 规范化 CalDAV 服务器地址：
/// - 去除首尾空白；无协议前缀时自动补全 `https://`；
/// - 将 `webcal://` / `caldav://` / `caldavs://` 升级为 `https://`；
/// - 仅允许 `https://`，或本机回环（`localhost` / `127.0.0.1` / `[::1]`）的 `http://`；
/// - 拒绝 URL 内嵌用户名或密码。
pub fn normalize_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if let Some(idx) = trimmed.find("://") {
        let scheme = &trimmed[..idx];
        let rest = &trimmed[idx + 3..];
        if scheme.eq_ignore_ascii_case("webcal")
            || scheme.eq_ignore_ascii_case("caldav")
            || scheme.eq_ignore_ascii_case("caldavs")
        {
            format!("https://{rest}")
        } else {
            trimmed.to_string()
        }
    } else {
        format!("https://{trimmed}")
    };

    let url = url::Url::parse(&with_scheme).ok()?;
    if url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let is_local = is_loopback_url(&url);
    if !(url.scheme() == "https" || (url.scheme() == "http" && is_local)) {
        return None;
    }
    Some(url.to_string())
}

fn is_loopback_url(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// 校验目标 URL 与基础服务器是否属于同一可信服务：
/// - 默认要求严格同源（scheme + host + port）；
/// - iCloud 额外允许通过 HTTPS 跳转至 `*.icloud.com`（例如 `pXX-caldav.icloud.com`）。
pub fn same_service(provider: CalDavProvider, target: &url::Url, base: &url::Url) -> bool {
    if target.origin() == base.origin() {
        return true;
    }
    provider == CalDavProvider::ICloud
        && target.scheme() == "https"
        && target.port().is_none()
        && target
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("icloud.com") || host.to_ascii_lowercase().ends_with(".icloud.com"))
}

/// 从带标签的中英文粘贴文本块中提取 `(username, password)`；不靠位置猜测，识别失败返回 `None`。
pub fn parse_paste(text: &str) -> Option<(String, String)> {
    let flat = text
        .replace(['\r', '\n', '\t'], " ")
        .replace('：', ":")
        .replace('＝', "=");
    let lower = flat.to_ascii_lowercase();

    let user_labels = [
        "用户名",
        "帐号",
        "账号",
        "邮箱",
        "账户",
        "username",
        "user name",
        "account",
        "email",
        "login",
    ];
    let pass_labels = [
        "专用密码",
        "应用密码",
        "密码",
        "口令",
        "app password",
        "password",
        "pass word",
        "pwd",
        "pass",
    ];
    let skip_labels = [
        "服务器地址",
        "日历地址",
        "服务器",
        "地址",
        "server",
        "url",
    ];

    let mut marks: Vec<(usize, usize, u8)> = Vec::new();
    for (kind, labels) in [
        (0u8, &user_labels[..]),
        (1u8, &pass_labels[..]),
        (2u8, &skip_labels[..]),
    ] {
        for label in labels {
            let mut from = 0;
            while let Some(off) = lower[from..].find(label) {
                let start = from + off;
                let end = start + label.len();
                // 避免英文短标签误命中单词内部（例如 "pass" 命中 "compass"）
                if is_ascii_label_boundary(&lower, start, end, label) {
                    marks.push((start, end, kind));
                }
                from = end;
            }
        }
    }
    if marks.is_empty() {
        return None;
    }

    marks.sort_by_key(|m| (m.0, std::cmp::Reverse(m.1 - m.0)));
    let mut picked: Vec<(usize, usize, u8)> = Vec::new();
    for m in marks {
        if let Some(last) = picked.last_mut() {
            if m.0 < last.1 {
                if m.1 - m.0 > last.1 - last.0 {
                    *last = m;
                }
                continue;
            }
        }
        picked.push(m);
    }

    let mut user: Option<String> = None;
    let mut pass: Option<String> = None;
    for (i, (_, end, kind)) in picked.iter().enumerate() {
        if *kind == 2 {
            continue;
        }
        let stop = picked.get(i + 1).map(|n| n.0).unwrap_or(flat.len());
        if !flat.is_char_boundary(*end) || !flat.is_char_boundary(stop) || *end > stop {
            continue;
        }
        let value = clean_paste_value(&flat[*end..stop]);
        if value.is_empty() {
            continue;
        }
        match kind {
            0 if user.is_none() => user = Some(value),
            1 if pass.is_none() => pass = Some(value),
            _ => {}
        }
    }

    match (user, pass) {
        (Some(u), Some(p)) if is_plausible_field(&u) && is_plausible_field(&p) => Some((u, p)),
        _ => None,
    }
}

fn is_ascii_label_boundary(lower: &str, start: usize, end: usize, label: &str) -> bool {
    if !label.is_ascii() {
        return true;
    }
    let prev_ok = lower[..start]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_ascii_alphanumeric());
    let next_ok = lower[end..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_ascii_alphanumeric());
    prev_ok && next_ok
}

fn clean_paste_value(v: &str) -> String {
    v.trim()
        .trim_matches(|c: char| matches!(c, ':' | '=' | '，' | ',' | ';' | '；'))
        .trim()
        .to_string()
}

fn is_plausible_field(v: &str) -> bool {
    !v.is_empty() && v.chars().count() <= 200
}

pub fn basic_auth_header(username: &str, password: &str) -> String {
    let encoded =
        base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
    format!("Basic {encoded}")
}

// ==================== XML 解析（roxmltree） ====================

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PropfindDiscovery {
    pub principals: Vec<String>,
    pub calendar_homes: Vec<String>,
    pub calendars: Vec<String>,
}

fn tag_is(node: roxmltree::Node<'_, '_>, ns: &str, name: &str) -> bool {
    if !node.is_element() || !node.tag_name().name().eq_ignore_ascii_case(name) {
        return false;
    }
    match node.tag_name().namespace() {
        Some(actual) => actual.eq_ignore_ascii_case(ns),
        None => true,
    }
}

fn parse_http_status_code(status_text: &str) -> Option<u16> {
    let mut parts = status_text.split_whitespace();
    let proto = parts.next()?;
    if !proto.to_ascii_uppercase().starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse::<u16>().ok()
}

fn collect_element_text(node: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    for child in node.children() {
        if child.is_text() {
            if let Some(t) = child.text() {
                out.push_str(t);
            }
        }
    }
    out
}

fn push_unique_url(out: &mut Vec<String>, base: &url::Url, href: &str, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(resolved) = base.join(trimmed) {
        let s = resolved.to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
}

/// 使用 `roxmltree` 解析 `PROPFIND` 多状态响应：
/// 提取 `current-user-principal`、`calendar-home-set` 及支持 `VEVENT` 的日历集合 href。
pub fn parse_propfind_discovery(xml: &str, base_url: &str) -> PropfindDiscovery {
    let mut out = PropfindDiscovery::default();
    let Ok(base) = url::Url::parse(base_url) else {
        return out;
    };
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return out;
    };
    let root = doc.root_element();
    if !tag_is(root, DAV_NS, "multistatus") {
        return out;
    }

    let mut saw_calendar_resourcetype = false;
    let mut fallback_uuid_candidates: Vec<String> = Vec::new();
    let base_path = base.path().trim_end_matches('/');

    for resp in root.children().filter(|n| tag_is(*n, DAV_NS, "response")) {
        let resp_href = resp
            .children()
            .find(|n| tag_is(*n, DAV_NS, "href"))
            .map(|n| collect_element_text(n).trim().to_string())
            .unwrap_or_default();

        let mut is_calendar = false;
        let mut has_comp_set = false;
        let mut supports_vevent = false;

        for propstat in resp.children().filter(|n| tag_is(*n, DAV_NS, "propstat")) {
            let status_err = propstat
                .children()
                .find(|n| tag_is(*n, DAV_NS, "status"))
                .and_then(|n| parse_http_status_code(&collect_element_text(n)))
                .is_some_and(|code| code >= 400);
            if status_err {
                continue;
            }
            for prop in propstat.children().filter(|n| tag_is(*n, DAV_NS, "prop")) {
                for child in prop.children().filter(|n| n.is_element()) {
                    if tag_is(child, DAV_NS, "current-user-principal") {
                        for href_node in child.descendants().filter(|n| tag_is(*n, DAV_NS, "href")) {
                            push_unique_url(
                                &mut out.principals,
                                &base,
                                &collect_element_text(href_node),
                                8,
                            );
                        }
                    } else if tag_is(child, CALDAV_NS, "calendar-home-set") {
                        for href_node in child.descendants().filter(|n| tag_is(*n, DAV_NS, "href")) {
                            push_unique_url(
                                &mut out.calendar_homes,
                                &base,
                                &collect_element_text(href_node),
                                8,
                            );
                        }
                    } else if tag_is(child, DAV_NS, "resourcetype") {
                        if child.children().any(|n| tag_is(n, CALDAV_NS, "calendar")) {
                            is_calendar = true;
                            saw_calendar_resourcetype = true;
                        }
                    } else if tag_is(child, CALDAV_NS, "supported-calendar-component-set") {
                        has_comp_set = true;
                        if child.children().any(|n| {
                            tag_is(n, CALDAV_NS, "comp")
                                && n.attribute("name")
                                    .is_some_and(|v| v.eq_ignore_ascii_case("VEVENT"))
                        }) {
                            supports_vevent = true;
                        }
                    }
                }
            }
        }

        if is_calendar && (!has_comp_set || supports_vevent) && !resp_href.is_empty() {
            push_unique_url(&mut out.calendars, &base, &resp_href, MAX_CALENDARS);
        } else if !is_calendar && !resp_href.is_empty() {
            if let Ok(resolved) = base.join(&resp_href) {
                let path = resolved.path().trim_end_matches('/');
                let last_seg = path.rsplit('/').next().unwrap_or("");
                if !path.is_empty()
                    && path != base_path
                    && !path.contains("principals")
                    && !path.contains("calendar-home")
                    && looks_like_uuid(last_seg)
                {
                    let s = resolved.to_string();
                    if !fallback_uuid_candidates.contains(&s) {
                        fallback_uuid_candidates.push(s);
                    }
                }
            }
        }
    }

    if out.calendars.is_empty() && !saw_calendar_resourcetype {
        if let Some(first) = fallback_uuid_candidates.into_iter().next() {
            out.calendars.push(first);
        }
    }
    out
}

fn looks_like_uuid(seg: &str) -> bool {
    let bytes = seg.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

/// 从 `REPORT` 多状态响应 XML 中提取所有 `<calendar-data>` 文本内容。
pub fn extract_calendar_data(xml: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut payloads = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| tag_is(*n, CALDAV_NS, "calendar-data"))
    {
        let text = collect_element_text(node);
        let trimmed = text.trim_matches('\u{feff}').trim();
        if !trimmed.is_empty() {
            payloads.push(trimmed.to_string());
        }
    }
    payloads
}

/// 检查多状态响应中是否存在 >= 400 的 `<d:status>`。
pub fn extract_report_error_status(xml: &str) -> Option<u16> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    for node in doc.descendants().filter(|n| tag_is(*n, DAV_NS, "status")) {
        if let Some(code) = parse_http_status_code(&collect_element_text(node)) {
            if code >= 400 {
                return Some(code);
            }
        }
    }
    None
}

fn extract_multiget_hrefs(xml: &str, collection_url: &str) -> Result<Vec<String>, CalDavError> {
    let base = url::Url::parse(collection_url)
        .map_err(|_| CalDavError::other("日历集合地址无效"))?;
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Ok(Vec::new());
    };
    let base_path = base.path().trim_end_matches('/');
    let mut refs = Vec::new();
    for resp in doc
        .root_element()
        .children()
        .filter(|n| tag_is(*n, DAV_NS, "response"))
    {
        let Some(href_node) = resp.children().find(|n| tag_is(*n, DAV_NS, "href")) else {
            continue;
        };
        let raw_href = collect_element_text(href_node);
        let raw_href = raw_href.trim();
        if raw_href.is_empty() {
            continue;
        }
        let is_calendar = resp
            .descendants()
            .filter(|n| tag_is(*n, DAV_NS, "resourcetype"))
            .any(|rt| rt.children().any(|c| tag_is(c, CALDAV_NS, "calendar")));
        let target = base
            .join(raw_href)
            .map_err(|_| CalDavError::other("日程资源地址无效"))?;
        if target.origin() != base.origin()
            || !target.username().is_empty()
            || target.password().is_some()
        {
            return Err(CalDavError::other("日历返回了不可信地址，请重新连接"));
        }
        if is_calendar || target.path().trim_end_matches('/') == base_path {
            continue;
        }
        let rel = target[url::Position::BeforePath..url::Position::AfterQuery].to_string();
        if !refs.contains(&rel) {
            refs.push(rel);
        }
    }
    Ok(refs)
}

/// 将 `REPORT` XML 中的 `<calendar-data>` 全部解析为 `CalendarEvent`（来源标记为 `CalendarSource::CalDav`）。
pub fn parse_report_events(
    xml: &str,
    window_lo_unix: i64,
    window_hi_unix: i64,
) -> Vec<CalendarEvent> {
    let mut events = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for ics in extract_calendar_data(xml) {
        if let Ok(parsed) = parse_ics_events(&ics, CalendarSource::CalDav, window_lo_unix, window_hi_unix) {
            for ev in parsed {
                let key = format!("{}|{}", ev.uid, ev.start_unix);
                if seen.insert(key) {
                    events.push(ev);
                }
            }
        }
    }
    events.sort_by_key(|e| e.start_unix);
    events
}

// ==================== HTTP 传输与 CalDAV 发现/拉取 ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalDavError {
    pub status: Option<u16>,
    pub is_auth: bool,
    pub message: String,
    request_url: Option<String>,
}

impl CalDavError {
    fn from_status(provider: CalDavProvider, code: u16) -> Self {
        let is_auth = matches!(code, 401 | 403);
        let message = match code {
            401 if provider.custom_server() => {
                "账号验证失败（401），请核对用户名和密码".to_string()
            }
            401 => format!(
                "账号验证失败（401），请核对用户名与{}生成的 CalDAV 专用密码",
                provider.label()
            ),
            403 => "日历服务器拒绝访问（403），请核对同步地址、专用密码及日历授权".to_string(),
            404 => "服务器地址不存在（404），请核对 CalDAV 地址".to_string(),
            405 => "当前地址不支持 CalDAV 同步（405），请核对日历同步地址".to_string(),
            407 => "网络需要代理认证（407），请检查系统代理配置".to_string(),
            429 => "请求过于频繁（429），请稍后再试".to_string(),
            500..=599 => format!("日历服务器暂时异常（{code}），请稍后再试"),
            _ => format!("日历服务器返回 HTTP {code}"),
        };
        Self {
            status: Some(code),
            is_auth,
            message,
            request_url: None,
        }
    }

    fn other(message: impl Into<String>) -> Self {
        Self {
            status: None,
            is_auth: false,
            message: message.into(),
            request_url: None,
        }
    }

    fn at_url(mut self, url: &url::Url) -> Self {
        self.request_url = Some(url.to_string());
        self
    }

    fn transport(err: &ureq::Transport) -> Self {
        let msg = match err.kind() {
            ureq::ErrorKind::Dns => "无法解析日历服务器域名，请检查网络或地址",
            ureq::ErrorKind::ConnectionFailed => "无法连接到日历服务器，请检查网络或代理设置",
            ureq::ErrorKind::ProxyConnect
            | ureq::ErrorKind::ProxyUnauthorized
            | ureq::ErrorKind::InvalidProxyUrl => "无法通过系统代理连接日历服务器，请检查代理配置",
            ureq::ErrorKind::Io => "日历服务器连接超时或中断，请检查网络后重试",
            _ => "连接日历服务器失败，请检查网络或 TLS 证书配置",
        };
        Self::other(msg)
    }
}

fn build_agents(provider: CalDavProvider, base: &url::Url) -> Vec<ureq::Agent> {
    let make_builder = || {
        ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .timeout_write(Duration::from_secs(20))
            .timeout(Duration::from_secs(30))
            .redirects(0)
            .user_agent(concat!("Pawkit/", env!("CARGO_PKG_VERSION")))
    };
    let direct = make_builder().build();
    if is_loopback_url(base) {
        return vec![direct];
    }
    let proxy_agent = pawkit_core::net::system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| make_builder().proxy(proxy).build());
    match proxy_agent {
        Some(proxy) if matches!(provider, CalDavProvider::Feishu | CalDavProvider::DingTalk) => {
            vec![direct, proxy]
        }
        Some(proxy) => vec![proxy, direct],
        None => vec![direct],
    }
}

fn dav_request_raw(
    agents: &[ureq::Agent],
    method: &str,
    url_str: &str,
    depth: &str,
    body: &str,
    cfg: &CalDavAccountConfig,
    base: &url::Url,
    password: &str,
    net_counter: Option<&AtomicU64>,
) -> Result<(String, String), CalDavError> {
    let mut last_transport_err: Option<CalDavError> = None;
    for agent in agents {
        let mut target =
            url::Url::parse(url_str).map_err(|_| CalDavError::other("日历地址无效"))?;
        let mut transport_failed = false;
        for attempt in 0..4 {
            let local_base = is_loopback_url(base);
            if !same_service(cfg.provider, &target, base)
                || !target.username().is_empty()
                || target.password().is_some()
                || !(target.scheme() == "https" || (target.scheme() == "http" && local_base))
            {
                return Err(CalDavError::other("日历服务器返回了不可信的重定向地址，已中止"));
            }
            if let Some(counter) = net_counter {
                counter.fetch_add(1, Ordering::Relaxed);
            }
            let auth = basic_auth_header(cfg.username.trim(), password);
            let res = agent
                .request(method, target.as_str())
                .set("Authorization", &auth)
                .set("Depth", depth)
                .set("Content-Type", "application/xml; charset=utf-8")
                .send_string(body);
            match res {
                Ok(resp) if matches!(resp.status(), 301 | 302 | 303 | 307 | 308) && attempt < 3 => {
                    let loc = resp
                        .header("Location")
                        .ok_or_else(|| CalDavError::other("日历重定向缺少目标地址"))?;
                    target = target
                        .join(loc)
                        .map_err(|_| CalDavError::other("日历重定向地址无效"))?;
                }
                Ok(resp) if resp.status() >= 300 => {
                    return Err(CalDavError::from_status(cfg.provider, resp.status()).at_url(&target));
                }
                Ok(resp) => {
                    let mut text = String::new();
                    resp.into_reader()
                        .take((MAX_DAV_XML_BYTES + 1) as u64)
                        .read_to_string(&mut text)
                        .map_err(|_| CalDavError::other("读取日历响应内容失败"))?;
                    if text.len() > MAX_DAV_XML_BYTES {
                        return Err(CalDavError::other("日历服务器返回体积超过 6MB 上限"));
                    }
                    return Ok((text, target.to_string()));
                }
                Err(ureq::Error::Status(code, _)) => {
                    return Err(CalDavError::from_status(cfg.provider, code).at_url(&target));
                }
                Err(ureq::Error::Transport(t)) => {
                    last_transport_err = Some(CalDavError::transport(&t));
                    transport_failed = true;
                    break;
                }
            }
        }
        if !transport_failed {
            return Err(CalDavError::other("日历重定向次数过多"));
        }
    }
    Err(last_transport_err.unwrap_or_else(|| CalDavError::other("无法连接日历服务器")))
}

fn dav_multistatus(
    agents: &[ureq::Agent],
    method: &str,
    url_str: &str,
    depth: &str,
    body: &str,
    cfg: &CalDavAccountConfig,
    base: &url::Url,
    password: &str,
    net_counter: Option<&AtomicU64>,
) -> Result<(String, String), CalDavError> {
    let (xml, final_url) =
        dav_request_raw(agents, method, url_str, depth, body, cfg, base, password, net_counter)?;
    let valid_root = roxmltree::Document::parse(&xml)
        .is_ok_and(|doc| tag_is(doc.root_element(), DAV_NS, "multistatus"));
    if !valid_root {
        return Err(CalDavError::other(
            "服务器未返回有效的 CalDAV 响应，请核对同步地址与账号方式",
        ));
    }
    Ok((xml, final_url))
}

fn ensure_trailing_slash(url: &str) -> String {
    if url.ends_with('/') {
        url.to_string()
    } else {
        format!("{url}/")
    }
}

fn discover_calendars(
    agents: &[ureq::Agent],
    cfg: &CalDavAccountConfig,
    base: &url::Url,
    password: &str,
    net_counter: Option<&AtomicU64>,
) -> Result<Vec<String>, CalDavError> {
    let entry = ensure_trailing_slash(base.as_str());
    let is_root = base.path() == "/" || base.path().is_empty();

    if let Some(found) = discover_from(agents, cfg, base, &entry, "1", password, net_counter)? {
        return Ok(found);
    }
    if is_root {
        if let Ok(well_known) = base.join(".well-known/caldav") {
            if let Some(found) = discover_from(
                agents,
                cfg,
                base,
                well_known.as_str(),
                "0",
                password,
                net_counter,
            )? {
                return Ok(found);
            }
        }
        if let Ok(cals) = base.join("calendars/") {
            if let Some(found) = discover_from(
                agents,
                cfg,
                base,
                cals.as_str(),
                "1",
                password,
                net_counter,
            )? {
                return Ok(found);
            }
        }
    }
    Err(CalDavError::other(
        "未发现可同步的日历，请确认该账号已在对应平台开启 CalDAV 同步",
    ))
}

fn discover_from(
    agents: &[ureq::Agent],
    cfg: &CalDavAccountConfig,
    base: &url::Url,
    start: &str,
    initial_depth: &str,
    password: &str,
    net_counter: Option<&AtomicU64>,
) -> Result<Option<Vec<String>>, CalDavError> {
    let mut queue: VecDeque<(String, &'static str)> =
        VecDeque::from([(start.to_string(), if initial_depth == "0" { "0" } else { "1" })]);
    let mut visited: HashSet<String> = HashSet::new();
    let mut calendars: Vec<String> = Vec::new();
    let mut first_error: Option<CalDavError> = None;

    for _ in 0..MAX_DISCOVERY_STEPS {
        let Some((next, depth)) = queue.pop_front() else {
            break;
        };
        if !visited.insert(next.clone()) {
            continue;
        }
        let (xml, final_url) = match dav_multistatus(
            agents,
            "PROPFIND",
            &next,
            depth,
            PROPFIND_BODY,
            cfg,
            base,
            password,
            net_counter,
        ) {
            Ok(resp) => resp,
            Err(err) => {
                let is_initial =
                    visited.len() == 1 && err.request_url.as_deref() == Some(start);
                let start_path = url::Url::parse(start)
                    .map(|u| u.path().to_string())
                    .unwrap_or_default();
                let skippable = match start_path.as_str() {
                    "/" => matches!(err.status, Some(400 | 403 | 404 | 405)),
                    "/.well-known/caldav" => matches!(err.status, Some(404 | 405)),
                    _ => false,
                };
                if is_initial && skippable {
                    return Ok(None);
                }
                if calendars.is_empty() && queue.is_empty() {
                    return Err(err);
                }
                first_error.get_or_insert(err);
                continue;
            }
        };
        visited.insert(final_url.clone());

        let discovered = parse_propfind_discovery(&xml, &final_url);
        for cal in discovered.calendars {
            if !calendars.contains(&cal) && calendars.len() < MAX_CALENDARS {
                calendars.push(cal);
            }
        }
        let (next_targets, next_depth) = if !discovered.calendar_homes.is_empty() {
            (discovered.calendar_homes, "1")
        } else {
            (discovered.principals, "0")
        };
        for target in next_targets {
            if !visited.contains(&target)
                && !queue.iter().any(|(u, _)| u == &target)
                && queue.len() < MAX_DISCOVERY_STEPS
            {
                queue.push_back((target, next_depth));
            }
        }
        if calendars.len() >= MAX_CALENDARS {
            break;
        }
    }

    if calendars.is_empty() {
        if let Some(err) = first_error {
            Err(err)
        } else {
            Ok(None)
        }
    } else {
        Ok(Some(calendars))
    }
}

fn build_report_query_body(start_utc: &str, end_utc: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  <c:filter>
    <c:comp-filter name="VCALENDAR">
      <c:comp-filter name="VEVENT">
        <c:time-range start="{start_utc}" end="{end_utc}"/>
      </c:comp-filter>
    </c:comp-filter>
  </c:filter>
</c:calendar-query>"#
    )
}

fn build_multiget_body(hrefs: &[String]) -> String {
    let mut refs = String::new();
    for href in hrefs {
        let escaped = href
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        refs.push_str("<d:href>");
        refs.push_str(&escaped);
        refs.push_str("</d:href>");
    }
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  {refs}
</c:calendar-multiget>"#
    )
}

fn fetch_collection_events(
    agents: &[ureq::Agent],
    cfg: &CalDavAccountConfig,
    base: &url::Url,
    collection_href: &str,
    password: &str,
    lo: chrono::DateTime<Utc>,
    hi: chrono::DateTime<Utc>,
    net_counter: Option<&AtomicU64>,
) -> Result<Vec<CalendarEvent>, CalDavError> {
    let start_str = lo.format("%Y%m%dT%H%M%SZ").to_string();
    let end_str = hi.format("%Y%m%dT%H%M%SZ").to_string();
    let query_body = build_report_query_body(&start_str, &end_str);

    let (mut xml, final_href) = dav_multistatus(
        agents,
        "REPORT",
        collection_href,
        "1",
        &query_body,
        cfg,
        base,
        password,
        net_counter,
    )?;

    let mut has_data = !extract_calendar_data(&xml).is_empty();
    if !has_data {
        if let Some(code @ (401 | 403)) = extract_report_error_status(&xml) {
            return Err(CalDavError::from_status(cfg.provider, code));
        }
        let refs = extract_multiget_hrefs(&xml, &final_href)?;
        if !refs.is_empty() {
            let multiget_body = build_multiget_body(&refs);
            let (mg_xml, _) = dav_multistatus(
                agents,
                "REPORT",
                &final_href,
                "1",
                &multiget_body,
                cfg,
                base,
                password,
                net_counter,
            )?;
            xml = mg_xml;
            has_data = !extract_calendar_data(&xml).is_empty();
        }
    }

    if !has_data {
        if let Some(code) = extract_report_error_status(&xml) {
            return Err(CalDavError::from_status(cfg.provider, code));
        }
        return Ok(Vec::new());
    }

    Ok(parse_report_events(&xml, lo.timestamp(), hi.timestamp()))
}

/// 执行 CalDAV 日历发现并拉取 `[now - 7d, now + 60d]` 范围内的日程。
pub fn fetch_events(
    cfg: &CalDavAccountConfig,
    password: &str,
    net_counter: Option<&AtomicU64>,
) -> Result<(Option<String>, Vec<CalendarEvent>), CalDavError> {
    if cfg.username.trim().is_empty() {
        return Err(CalDavError::other("请先填写用户名"));
    }
    if password.is_empty() {
        return Err(CalDavError {
            status: Some(401),
            is_auth: true,
            message: "请先填写 CalDAV 专用密码".into(),
            request_url: None,
        });
    }
    let server_str = cfg
        .effective_server()
        .ok_or_else(|| CalDavError::other("请填写有效的 HTTPS CalDAV 服务器地址"))?;
    let base = url::Url::parse(&server_str)
        .map_err(|_| CalDavError::other("CalDAV 服务器地址无效"))?;
    let agents = build_agents(cfg.provider, &base);

    let now = Utc::now();
    let lo = now - ChronoDuration::days(7);
    let hi = now + ChronoDuration::days(60);

    let calendars = discover_calendars(&agents, cfg, &base, password, net_counter)?;
    let primary_href = calendars.first().cloned();

    let mut events = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut any_ok = false;
    let mut first_error: Option<CalDavError> = None;

    for cal_href in &calendars {
        match fetch_collection_events(
            &agents,
            cfg,
            &base,
            cal_href,
            password,
            lo,
            hi,
            net_counter,
        ) {
            Ok(list) => {
                any_ok = true;
                for ev in list {
                    let key = format!("{}|{}", ev.uid, ev.start_unix);
                    if seen.insert(key) {
                        events.push(ev);
                    }
                }
            }
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }

    if !any_ok {
        return Err(first_error.unwrap_or_else(|| CalDavError::other("读取 CalDAV 日历失败")));
    }

    events.sort_by_key(|e| e.start_unix);
    Ok((primary_href, events))
}

/// 供设置界面在后台线程中测试连接并拉取近期日程。
pub fn test_and_fetch(
    cfg: &CalDavAccountConfig,
    password: &str,
) -> Result<(Option<String>, Vec<CalendarEvent>), String> {
    fetch_events(cfg, password, None).map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn normalizes_server_urls_and_rejects_unsafe_schemes_or_credentials() {
        assert_eq!(
            normalize_server("caldav.feishu.cn/calendars/").as_deref(),
            Some("https://caldav.feishu.cn/calendars/")
        );
        assert_eq!(
            normalize_server("  webcal://cal.example.com/dav/  ").as_deref(),
            Some("https://cal.example.com/dav/")
        );
        assert_eq!(
            normalize_server("caldav://cal.example.com/dav/").as_deref(),
            Some("https://cal.example.com/dav/")
        );
        assert_eq!(
            normalize_server("caldavs://cal.example.com/dav/").as_deref(),
            Some("https://cal.example.com/dav/")
        );
        assert_eq!(
            normalize_server("http://127.0.0.1:8080/dav/").as_deref(),
            Some("http://127.0.0.1:8080/dav/")
        );
        assert_eq!(
            normalize_server("http://localhost:5232/user/").as_deref(),
            Some("http://localhost:5232/user/")
        );
        assert_eq!(normalize_server("http://example.com/dav/"), None);
        assert_eq!(normalize_server("https://user:secret@example.com/dav/"), None);
        assert_eq!(normalize_server("ftp://example.com/dav/"), None);
        assert_eq!(normalize_server("   "), None);
    }

    #[test]
    fn same_service_enforces_origin_and_allows_icloud_shards() {
        let icloud_base = url::Url::parse("https://caldav.icloud.com/").unwrap();
        let icloud_shard =
            url::Url::parse("https://p42-caldav.icloud.com/123456/calendars/").unwrap();
        let icloud_http = url::Url::parse("http://p42-caldav.icloud.com/123456/").unwrap();
        let evil = url::Url::parse("https://icloud.com.evil.example/").unwrap();

        assert!(same_service(
            CalDavProvider::ICloud,
            &icloud_shard,
            &icloud_base
        ));
        assert!(!same_service(
            CalDavProvider::ICloud,
            &icloud_http,
            &icloud_base
        ));
        assert!(!same_service(CalDavProvider::ICloud, &evil, &icloud_base));

        let feishu_base = url::Url::parse("https://caldav.feishu.cn/calendars/").unwrap();
        let feishu_sub =
            url::Url::parse("https://caldav.feishu.cn/calendars/abc/primary/").unwrap();
        let other = url::Url::parse("https://other.feishu.cn/calendars/").unwrap();
        assert!(same_service(
            CalDavProvider::Feishu,
            &feishu_sub,
            &feishu_base
        ));
        assert!(!same_service(CalDavProvider::Feishu, &other, &feishu_base));
    }

    #[test]
    fn parses_labeled_paste_blocks_in_chinese_and_english() {
        let feishu_paste = "服务器地址：https://caldav.feishu.cn/calendars/\n用户名：u_abc123\n密码：P@ss-9876";
        assert_eq!(
            parse_paste(feishu_paste),
            Some(("u_abc123".to_string(), "P@ss-9876".to_string()))
        );

        let en_paste = "Username: alice@example.com  App Password = abcd-efgh-ijkl-mnop";
        assert_eq!(
            parse_paste(en_paste),
            Some((
                "alice@example.com".to_string(),
                "abcd-efgh-ijkl-mnop".to_string()
            ))
        );

        // 无标签文本不靠位置猜测
        assert_eq!(parse_paste("alice@example.com\nsecret123"), None);
    }

    #[test]
    fn parses_propfind_discovery_for_principal_home_and_vevent_calendars() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/user/</d:href>
    <d:propstat>
      <d:prop>
        <d:current-user-principal><d:href>/principals/user/</d:href></d:current-user-principal>
        <c:calendar-home-set><d:href>/calendars/user/home/</d:href></c:calendar-home-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/calendars/user/work/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <c:supported-calendar-component-set>
          <c:comp name="VEVENT"/>
        </c:supported-calendar-component-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/calendars/user/reminders/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <c:supported-calendar-component-set>
          <c:comp name="VTODO"/>
        </c:supported-calendar-component-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

        let disc = parse_propfind_discovery(xml, "https://caldav.feishu.cn/calendars/");
        assert_eq!(
            disc.principals,
            vec!["https://caldav.feishu.cn/principals/user/"]
        );
        assert_eq!(
            disc.calendar_homes,
            vec!["https://caldav.feishu.cn/calendars/user/home/"]
        );
        assert_eq!(
            disc.calendars,
            vec!["https://caldav.feishu.cn/calendars/user/work/"]
        );
    }

    #[test]
    fn extracts_report_calendar_data_into_caldav_events() {
        let report_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/user/work/ev1.ics</d:href>
    <d:propstat>
      <d:prop>
        <d:getetag>"etag-1"</d:getetag>
        <c:calendar-data><![CDATA[BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:feishu-sync-101
DTSTART:20261120T020000Z
DTEND:20261120T030000Z
SUMMARY:飞书产品评审会
LOCATION:https://meeting.tencent.com/dm/abc12345
END:VEVENT
END:VCALENDAR]]></c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

        let lo = Utc
            .with_ymd_and_hms(2026, 11, 19, 0, 0, 0)
            .unwrap()
            .timestamp();
        let hi = Utc
            .with_ymd_and_hms(2026, 11, 22, 0, 0, 0)
            .unwrap()
            .timestamp();

        let events = parse_report_events(report_xml, lo, hi);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].uid, "feishu-sync-101");
        assert_eq!(events[0].title, "飞书产品评审会");
        assert_eq!(events[0].source, CalendarSource::CalDav);
        assert_eq!(
            events[0].meeting_provider,
            crate::MeetingProvider::TencentMeeting
        );
    }

    #[test]
    fn account_config_serialization_contains_zero_password_fields() {
        let cfg = CalDavAccountConfig {
            enabled: true,
            provider: CalDavProvider::Feishu,
            username: "alice@company.com".into(),
            server_url: None,
            discovered_href: Some("https://caldav.feishu.cn/calendars/alice/primary/".into()),
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let lower = json.to_ascii_lowercase();
        assert!(!lower.contains("password"), "config must never serialize password");
        assert!(!lower.contains("secret"), "config must never serialize secret");
        assert!(!lower.contains("token"), "config must never serialize token");

        let roundtrip: CalDavAccountConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip, cfg);
    }

    #[test]
    fn provider_metadata_and_guides_have_clean_pawkit_branding() {
        for p in CalDavProvider::ALL {
            assert!(!p.key().is_empty());
            assert!(!p.label().is_empty());
            for step in p.guide() {
                assert!(!step.is_empty());
            }
        }
        assert!(CalDavProvider::ICloud.guide().iter().any(|s| s.contains("小兜")));
        assert!(CalDavProvider::Custom.guide().iter().any(|s| s.contains("小兜")));
        assert_eq!(CREDENTIAL_SERVICE, "Pawkit.Calendar");
        assert_eq!(LEGACY_CREDENTIAL_SERVICE, "Peeko.Calendar");
        assert_eq!(
            CalDavProvider::Feishu.default_server(),
            "https://caldav.feishu.cn/calendars/"
        );
        assert_eq!(
            CalDavProvider::DingTalk.default_server(),
            "https://calendar.dingtalk.com"
        );
        assert_eq!(
            CalDavProvider::ICloud.default_server(),
            "https://caldav.icloud.com/"
        );
        assert_eq!(CalDavProvider::Custom.default_server(), "");
        assert!(CalDavProvider::Custom.custom_server());
        assert!(!CalDavProvider::Feishu.custom_server());
    }

    #[test]
    fn credential_keys_isolate_custom_servers_and_normalize_equivalent_urls() {
        let key_a_1 = secrets::credential_key(
            CalDavProvider::Custom,
            "HTTPS://Cal.Example.COM/",
            "Alice@Corp.Test",
        );
        let key_a_2 = secrets::credential_key(
            CalDavProvider::Custom,
            "https://cal.example.com:443/dav",
            " alice@corp.test ",
        );
        let key_a_dot = secrets::credential_key(
            CalDavProvider::Custom,
            "caldavs://cal.example.com./calendars/",
            "alice@corp.test",
        );
        let key_b = secrets::credential_key(
            CalDavProvider::Custom,
            "https://cal.other.test/dav",
            "alice@corp.test",
        );
        let key_a_port = secrets::credential_key(
            CalDavProvider::Custom,
            "https://cal.example.com:8443/dav",
            "alice@corp.test",
        );

        assert_eq!(
            secrets::normalize_endpoint_scope(CalDavProvider::Custom, "HTTPS://Cal.Example.COM/"),
            "https://cal.example.com:443"
        );
        assert_eq!(key_a_1, key_a_2);
        assert_eq!(key_a_1, key_a_dot);
        assert_ne!(key_a_1, key_b, "不同主机绝不能复用同一 CalDAV 凭据键");
        assert_ne!(key_a_1, key_a_port, "不同端口绝不能复用同一 CalDAV 凭据键");

        assert_eq!(
            secrets::normalize_endpoint_scope(
                CalDavProvider::Custom,
                "https://[2001:0db8::1]/dav"
            ),
            secrets::normalize_endpoint_scope(
                CalDavProvider::Custom,
                "https://[2001:db8::1]:443/other"
            )
        );
        assert_eq!(
            secrets::normalize_endpoint_scope(CalDavProvider::Custom, "http://127.0.0.1/dav"),
            "http://127.0.0.1:80"
        );
        assert_ne!(
            secrets::normalize_endpoint_scope(CalDavProvider::Custom, "http://127.0.0.1:80/dav"),
            secrets::normalize_endpoint_scope(CalDavProvider::Custom, "http://127.0.0.1:5232/dav")
        );

        // 自定义服务器严禁回退到不带主机的旧凭据键
        assert_eq!(
            secrets::legacy_credential_key(
                CalDavProvider::Custom,
                "https://cal.example.com/dav",
                "alice@corp.test"
            ),
            None
        );
        // 固定官方主机服务商仅在命中官方默认主机时允许旧凭据键回退
        assert_eq!(
            secrets::normalize_endpoint_scope(CalDavProvider::ICloud, ""),
            "https://caldav.icloud.com:443"
        );
        assert_eq!(
            secrets::legacy_credential_key(CalDavProvider::ICloud, "", "Alice@iCloud.com")
                .as_deref(),
            Some("icloud:alice@icloud.com")
        );
        assert_eq!(
            secrets::legacy_credential_key(
                CalDavProvider::ICloud,
                "https://evil.example.com/",
                "Alice@iCloud.com"
            ),
            None
        );
    }

    #[test]
    fn loopback_mock_caldav_server_runs_propfind_and_report_end_to_end() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let expected_auth = basic_auth_header("demo@pawkit.test", "app-pass-1234");
        let expected_auth_bg = expected_auth.clone();

        let now = Utc::now();
        let ev_start = (now + ChronoDuration::hours(2)).format("%Y%m%dT%H%M%SZ").to_string();
        let ev_end = (now + ChronoDuration::hours(3)).format("%Y%m%dT%H%M%SZ").to_string();

        let server_thread = std::thread::spawn(move || {
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).is_err() || req_line.is_empty() {
                    break;
                }
                let mut content_len = 0usize;
                let mut auth_header = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        } else if k.eq_ignore_ascii_case("authorization") {
                            auth_header = v.trim().to_string();
                        }
                    }
                }
                if content_len > 0 {
                    let mut body = vec![0u8; content_len];
                    let _ = reader.read_exact(&mut body);
                }

                if auth_header != expected_auth_bg {
                    let resp = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                    continue;
                }

                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("/");
                let xml = if method == "PROPFIND" && path == "/dav/" {
                    r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/dav/</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-home-set><d:href>/dav/home/</d:href></c:calendar-home-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#
                        .to_string()
                } else if method == "PROPFIND" && path == "/dav/home/" {
                    r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/dav/home/work/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#
                        .to_string()
                } else {
                    format!(
                        r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/dav/home/work/e1.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:mock-caldav-1
DTSTART:{ev_start}
DTEND:{ev_end}
SUMMARY:架构评审
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#
                    )
                };

                let resp = format!(
                    "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    xml.len(),
                    xml
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let cfg = CalDavAccountConfig {
            enabled: true,
            provider: CalDavProvider::Custom,
            username: "demo@pawkit.test".into(),
            server_url: Some(format!("http://{addr}/dav/")),
            discovered_href: None,
        };
        let (href, events) = test_and_fetch(&cfg, "app-pass-1234").unwrap();
        assert_eq!(href.as_deref(), Some(format!("http://{addr}/dav/home/work/").as_str()));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].uid, "mock-caldav-1");
        assert_eq!(events[0].title, "架构评审");
        assert_eq!(events[0].source, CalendarSource::CalDav);

        let _ = server_thread.join();
    }
}
