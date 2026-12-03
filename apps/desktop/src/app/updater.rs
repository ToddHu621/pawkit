//! 应用内更新检查与安全下载安装引擎（方案 B：GitHub Releases 检测 + 流式 SHA-256 校验 + 原地覆盖升级）。
//!
//! - 启动延迟 25 秒、之后每 24 小时检查一次（受 `settings.auto_check_updates` 控制，单测进程零联网）；
//! - 优先通过 `releases/latest` 302 跳转解析最新版本号（不消耗 GitHub REST API 限流配额）；
//! - 下载安装包前强制核对对应版本的 `SHA256SUMS.txt`，采用流式落盘 + 流式 FIPS 180-4 SHA-256 校验；
//! - 校验不通过立刻删除临时文件并拒绝执行；安装版校验通过后启动 NSIS 安装程序原地升级，便携版打开已校验压缩包目录。

use chrono::Local;
use eframe::egui;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const REPO_RELEASES_URL: &str = "https://github.com/ToddHu621/pawkit/releases";
const REPO_LATEST_REDIRECT_URL: &str = "https://github.com/ToddHu621/pawkit/releases/latest";
const REPO_API_BASE_URL: &str = "https://api.github.com/repos/ToddHu621/pawkit/releases";
const REPO_DOWNLOAD_BASE_URL: &str = "https://github.com/ToddHu621/pawkit/releases/download";

const STARTUP_AUTO_CHECK_DELAY: Duration = Duration::from_secs(25);
const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);
const DOWNLOAD_CHUNK_BYTES: usize = 32 * 1024;
const MAX_METADATA_BYTES: usize = 512 * 1024;
const MAX_SHA256SUMS_BYTES: usize = 64 * 1024;
const MAX_UPDATE_ASSET_BYTES: u64 = 128 * 1024 * 1024;
const MAX_NOTES_CHARS: usize = 1200;

const PHASE_DOWNLOADING: u8 = 0;
const PHASE_VERIFYING: u8 = 1;

static UPDATE_STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

// ==================== 语义化版本号（SemVer 2.0 稳定版） ====================

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    /// 解析 `v0.2.2` 或 `0.2.2`；拒绝预发布后缀（如 `-alpha` / `-rc.1`）与非法字符。
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().trim_start_matches(['v', 'V']);
        if s.is_empty() || s.contains('-') || s.contains('+') {
            return None;
        }
        let mut parts = s.split('.');
        let major = parse_decimal_part(parts.next()?)?;
        let minor = parse_decimal_part(parts.next()?)?;
        let patch = parse_decimal_part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self {
            major: 0,
            minor: 0,
            patch: 0,
        })
    }

    pub fn version_string(self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    pub fn tag_string(self) -> String {
        format!("v{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn parse_decimal_part(part: &str) -> Option<u32> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    part.parse::<u32>().ok()
}

// ==================== 安装形态检测 ====================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstallKind {
    /// 通过 NSIS 安装向导安装（程序同级存在 `Uninstall.exe`），支持应用内一键启动覆盖升级。
    #[default]
    Installed,
    /// 绿色便携版（解压运行，无 `Uninstall.exe`），支持应用内下载并校验 `.zip` 后打开所在目录。
    Portable,
}

impl InstallKind {
    pub fn detect() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Self::detect_in_dir))
            .unwrap_or(Self::Portable)
    }

    pub fn detect_in_dir(exe_dir: &Path) -> Self {
        if exe_dir.join("Uninstall.exe").is_file() {
            Self::Installed
        } else {
            Self::Portable
        }
    }

    pub fn expected_asset_name(self, version: &str) -> String {
        match self {
            Self::Installed => format!("Pawkit-Setup-v{version}-x64.exe"),
            Self::Portable => format!("Pawkit-v{version}-windows-x64.zip"),
        }
    }
}

// ==================== 对外状态快照 ====================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateReleaseInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub sums_url: String,
    pub asset_size_bytes: Option<u64>,
    pub expected_sha256: Option<String>,
    pub install_kind: InstallKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadedUpdate {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub asset_name: String,
    pub path: PathBuf,
    pub sha256: String,
    pub install_kind: InstallKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateUiPhase {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_at_hhmm: String,
    },
    Available(UpdateReleaseInfo),
    Downloading {
        info: UpdateReleaseInfo,
        received: u64,
        total: u64,
        verifying: bool,
    },
    ReadyToInstall(DownloadedUpdate),
    Failed {
        message: String,
        release_url: String,
        retry_info: Option<UpdateReleaseInfo>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateUiSnapshot {
    pub phase: UpdateUiPhase,
    pub install_kind: InstallKind,
}

impl UpdateUiSnapshot {
    /// 若存在已发现（或已下载就绪）的新版本，且未被用户在设置中显式忽略，则返回对应版本号。
    pub fn unignored_available_version(&self, ignored_version: &str) -> Option<&str> {
        let ignored = ignored_version.trim().trim_start_matches(['v', 'V']);
        let ver = match &self.phase {
            UpdateUiPhase::Available(info) => info.version.as_str(),
            UpdateUiPhase::ReadyToInstall(ready) => ready.version.as_str(),
            _ => return None,
        };
        if !ignored.is_empty() && ignored == ver {
            return None;
        }
        Some(ver)
    }

    pub fn has_unignored_update(&self, ignored_version: &str) -> bool {
        self.unignored_available_version(ignored_version).is_some()
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.phase,
            UpdateUiPhase::Checking | UpdateUiPhase::Downloading { .. }
        )
    }
}

// ==================== 流式 FIPS 180-4 SHA-256 ====================

const SHA256_H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (slot, chunk) in w[..16].iter_mut().zip(block.chunks_exact(4)) {
        *slot = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (&k, &wi) in SHA256_K.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k)
            .wrapping_add(wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// 零外部依赖的流式 SHA-256 哈希器，避免下载大安装包时整包驻留内存。
pub(crate) struct StreamingSha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl StreamingSha256 {
    pub(crate) fn new() -> Self {
        Self {
            state: SHA256_H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    pub(crate) fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            if data.len() < need {
                self.buf[self.buf_len..self.buf_len + data.len()].copy_from_slice(data);
                self.buf_len += data.len();
                return;
            }
            self.buf[self.buf_len..64].copy_from_slice(&data[..need]);
            let block = self.buf;
            sha256_compress(&mut self.state, &block);
            self.buf_len = 0;
            data = &data[need..];
        }
        let mut chunks = data.chunks_exact(64);
        for chunk in chunks.by_ref() {
            let block: &[u8; 64] = chunk.try_into().expect("chunks_exact(64)");
            sha256_compress(&mut self.state, block);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    pub(crate) fn finalize_hex(mut self) -> String {
        let mut final_block = [0u8; 64];
        final_block[..self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
        final_block[self.buf_len] = 0x80;
        if self.buf_len >= 56 {
            sha256_compress(&mut self.state, &final_block);
            final_block = [0u8; 64];
        }
        let bit_len = self.total_bytes.wrapping_mul(8);
        final_block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        sha256_compress(&mut self.state, &final_block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

// ==================== 解析与安全校验纯函数 ====================

pub(crate) fn parse_tag_from_redirect_location(location: &str) -> Option<SemVer> {
    let trimmed = location.trim();
    let idx = trimmed.find("/releases/tag/")?;
    let after = &trimmed[idx + "/releases/tag/".len()..];
    let raw_tag = after.split(['?', '#', '/']).next()?.trim();
    SemVer::parse(raw_tag)
}

pub(crate) fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 解析 `SHA256SUMS.txt`（支持 `<hash>  <filename>` 或 `<hash> *<filename>`，忽略目录前缀仅匹配精确文件名）。
pub(crate) fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, |c: char| c.is_ascii_whitespace());
        let hash_raw = parts.next()?.trim().to_ascii_lowercase();
        if !is_valid_sha256_hex(&hash_raw) {
            continue;
        }
        let file_part = parts
            .next()?
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
        if file_part == asset_name {
            return Some(hash_raw);
        }
    }
    None
}

pub(crate) fn sanitize_release_notes(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !lines.is_empty() && lines.last().is_some_and(|l: &String| !l.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        if trimmed == "---" {
            continue;
        }
        lines.push(trimmed.to_owned());
    }
    let joined = lines.join("\n").trim().to_owned();
    let mut out = String::new();
    for (idx, ch) in joined.chars().enumerate() {
        if idx >= MAX_NOTES_CHARS {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn url_host(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split('/').next()?;
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then_some(host)
}

fn is_loopback_url(url: &str) -> bool {
    url_host(url).is_some_and(|h| {
        h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "::1"
    })
}

pub(crate) fn is_allowed_update_url(url: &str, allow_loopback_http: bool) -> bool {
    if allow_loopback_http && is_loopback_url(url) {
        return url.starts_with("http://") || url.starts_with("https://");
    }
    if !url.starts_with("https://") {
        return false;
    }
    let Some(host) = url_host(url) else {
        return false;
    };
    host.eq_ignore_ascii_case("github.com")
        || host.eq_ignore_ascii_case("api.github.com")
        || host.eq_ignore_ascii_case("objects.githubusercontent.com")
        || host.eq_ignore_ascii_case("release-assets.githubusercontent.com")
}

// ==================== 网络请求与下载校验实现 ====================

fn build_http_agents(url: &str, allow_http: bool, redirects: u32) -> Vec<ureq::Agent> {
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(!allow_http)
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(45))
        .redirects(redirects)
        .build();
    if is_loopback_url(url) {
        return vec![direct];
    }
    let proxy_agent = pawkit_core::net::system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|proxy| {
            ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .https_only(!allow_http)
                .timeout_connect(Duration::from_secs(12))
                .timeout_read(Duration::from_secs(45))
                .redirects(redirects)
                .proxy(proxy)
                .build()
        });
    match proxy_agent {
        Some(p) => vec![p, direct],
        None => vec![direct],
    }
}

fn read_bounded_utf8(resp: ureq::Response, max_bytes: usize) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut limited = resp.into_reader().take((max_bytes + 1) as u64);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应失败：{e}"))?;
    if buf.len() > max_bytes {
        return Err("服务器响应体积超出限制".into());
    }
    String::from_utf8(buf).map_err(|_| "服务器返回了非 UTF-8 响应".into())
}

fn fetch_text_with_fallback(
    url: &str,
    allow_loopback_http: bool,
    max_bytes: usize,
) -> Result<String, String> {
    if !is_allowed_update_url(url, allow_loopback_http) {
        return Err("拒绝访问非白名单更新地址".into());
    }
    let agents = build_http_agents(url, allow_loopback_http && is_loopback_url(url), 5);
    let mut last_err = String::from("未能连接到 GitHub 更新服务器");
    for agent in agents {
        match agent
            .get(url)
            .set("User-Agent", "Pawkit-Desktop")
            .set("Accept", "application/vnd.github+json, text/plain;q=0.9")
            .call()
        {
            Ok(resp) => return read_bounded_utf8(resp, max_bytes),
            Err(ureq::Error::Status(code, _)) => {
                last_err = format!("更新服务器返回 HTTP {code}");
            }
            Err(ureq::Error::Transport(e)) => {
                last_err = format!("网络连接失败：{e}");
            }
        }
    }
    Err(last_err)
}

fn probe_latest_tag_via_redirect(
    latest_url: &str,
    allow_loopback_http: bool,
) -> Result<Option<SemVer>, String> {
    if !is_allowed_update_url(latest_url, allow_loopback_http) {
        return Err("拒绝访问非白名单更新地址".into());
    }
    let agents = build_http_agents(latest_url, allow_loopback_http && is_loopback_url(latest_url), 0);
    let mut last_err = String::from("未能连接到 GitHub");
    for agent in agents {
        match agent
            .get(latest_url)
            .set("User-Agent", "Pawkit-Desktop")
            .call()
        {
            Ok(resp) => {
                if let Some(loc) = resp.header("Location") {
                    if let Some(ver) = parse_tag_from_redirect_location(loc) {
                        return Ok(Some(ver));
                    }
                }
                return Ok(None);
            }
            Err(ureq::Error::Status(code, resp)) if matches!(code, 301 | 302 | 303 | 307 | 308) => {
                if let Some(loc) = resp.header("Location") {
                    if let Some(ver) = parse_tag_from_redirect_location(loc) {
                        return Ok(Some(ver));
                    }
                }
                return Ok(None);
            }
            Err(ureq::Error::Status(code, _)) => {
                last_err = format!("服务器返回 HTTP {code}");
            }
            Err(ureq::Error::Transport(e)) => {
                last_err = format!("网络连接失败：{e}");
            }
        }
    }
    Err(last_err)
}

#[derive(Clone, Debug)]
struct UpdateEndpoints {
    latest_redirect_url: String,
    api_base_url: String,
    download_base_url: String,
    releases_base_url: String,
    allow_loopback_http: bool,
}

impl UpdateEndpoints {
    fn production() -> Self {
        Self {
            latest_redirect_url: REPO_LATEST_REDIRECT_URL.to_owned(),
            api_base_url: REPO_API_BASE_URL.to_owned(),
            download_base_url: REPO_DOWNLOAD_BASE_URL.to_owned(),
            releases_base_url: REPO_RELEASES_URL.to_owned(),
            allow_loopback_http: false,
        }
    }

    #[cfg(test)]
    fn for_local_test(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            latest_redirect_url: format!("{base}/releases/latest"),
            api_base_url: format!("{base}/api/releases"),
            download_base_url: format!("{base}/releases/download"),
            releases_base_url: format!("{base}/releases"),
            allow_loopback_http: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckOutcome {
    UpToDate,
    Available(UpdateReleaseInfo),
}

fn check_for_update_with(
    current: SemVer,
    install_kind: InstallKind,
    endpoints: &UpdateEndpoints,
) -> Result<CheckOutcome, String> {
    // 1. 优先走 302 Location 跳转（零 GitHub API 限流消耗），必要时回退 REST API
    let mut api_json_cache: Option<serde_json::Value> = None;
    let latest_ver = match probe_latest_tag_via_redirect(
        &endpoints.latest_redirect_url,
        endpoints.allow_loopback_http,
    ) {
        Ok(Some(v)) => v,
        Ok(None) | Err(_) => {
            let api_url = format!("{}/latest", endpoints.api_base_url.trim_end_matches('/'));
            let text = fetch_text_with_fallback(
                &api_url,
                endpoints.allow_loopback_http,
                MAX_METADATA_BYTES,
            )?;
            let json: serde_json::Value = serde_json::from_str(&text)
                .map_err(|_| "解析 GitHub 最新版本信息失败".to_owned())?;
            let tag_str = json
                .get("tag_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "GitHub Release 缺少版本号标签".to_owned())?;
            let parsed = SemVer::parse(tag_str)
                .ok_or_else(|| format!("远端版本标签格式不受支持：{tag_str}"))?;
            api_json_cache = Some(json);
            parsed
        }
    };

    if latest_ver <= current {
        return Ok(CheckOutcome::UpToDate);
    }

    let version = latest_ver.version_string();
    let tag = latest_ver.tag_string();
    let asset_name = install_kind.expected_asset_name(&version);
    let release_url = format!("{}/tag/{tag}", endpoints.releases_base_url.trim_end_matches('/'));
    let asset_url = format!(
        "{}/{tag}/{asset_name}",
        endpoints.download_base_url.trim_end_matches('/')
    );
    let sums_url = format!(
        "{}/{tag}/SHA256SUMS.txt",
        endpoints.download_base_url.trim_end_matches('/')
    );

    // 2. 尽力补全更新说明与附件体积（即使 API 限流，核心更新与校验链仍完全可用）
    if api_json_cache.is_none() {
        let tag_api_url = format!("{}/tags/{tag}", endpoints.api_base_url.trim_end_matches('/'));
        if let Ok(text) = fetch_text_with_fallback(
            &tag_api_url,
            endpoints.allow_loopback_http,
            MAX_METADATA_BYTES,
        ) {
            api_json_cache = serde_json::from_str(&text).ok();
        }
    }

    let notes = api_json_cache
        .as_ref()
        .and_then(|j| j.get("body"))
        .and_then(|v| v.as_str())
        .map(sanitize_release_notes)
        .unwrap_or_default();

    let asset_size_bytes = api_json_cache
        .as_ref()
        .and_then(|j| j.get("assets"))
        .and_then(|v| v.as_array())
        .and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a.get("name")?.as_str()?;
                (name == asset_name)
                    .then(|| a.get("size").and_then(|s| s.as_u64()))
                    .flatten()
            })
        });

    // 3. 预拉取 SHA256SUMS.txt（若此时网络波动失败，在用户点击下载时仍会再次拉取并强校验）
    let expected_sha256 = fetch_text_with_fallback(
        &sums_url,
        endpoints.allow_loopback_http,
        MAX_SHA256SUMS_BYTES,
    )
    .ok()
    .and_then(|sums| parse_sha256_for_asset(&sums, &asset_name));

    Ok(CheckOutcome::Available(UpdateReleaseInfo {
        version,
        tag,
        release_url,
        notes,
        asset_name,
        asset_url,
        sums_url,
        asset_size_bytes,
        expected_sha256,
        install_kind,
    }))
}

pub fn update_cache_dir() -> PathBuf {
    std::env::temp_dir().join("Pawkit-Update")
}

struct DownloadProgress {
    received: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
    cancel: Arc<AtomicBool>,
    wake_ctx: Option<egui::Context>,
}

impl DownloadProgress {
    fn notify(&self) {
        if let Some(ctx) = &self.wake_ctx {
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}

fn download_and_verify_update_to(
    info: &UpdateReleaseInfo,
    dest_dir: &Path,
    allow_loopback_http: bool,
    progress: Option<&DownloadProgress>,
) -> Result<DownloadedUpdate, String> {
    if !is_allowed_update_url(&info.asset_url, allow_loopback_http)
        || !is_allowed_update_url(&info.sums_url, allow_loopback_http)
    {
        return Err("更新下载地址不在官方白名单内，已拦截".into());
    }
    if info.asset_name.contains(['/', '\\']) || info.asset_name.contains("..") {
        return Err("更新包文件名异常，已拦截".into());
    }

    // 强校验前置：必须拿到 64 位合法 SHA-256 指纹，绝不执行未经校验的二进制
    let expected_sha256 = match info.expected_sha256.as_deref().filter(|s| is_valid_sha256_hex(s)) {
        Some(h) => h.to_owned(),
        None => {
            let sums_txt = fetch_text_with_fallback(
                &info.sums_url,
                allow_loopback_http,
                MAX_SHA256SUMS_BYTES,
            )
            .map_err(|e| format!("获取 SHA256SUMS.txt 失败（拒绝未校验下载）：{e}"))?;
            parse_sha256_for_asset(&sums_txt, &info.asset_name)
                .ok_or_else(|| format!("SHA256SUMS.txt 中未找到 {} 的校验指纹", info.asset_name))?
        }
    };

    std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建更新暂存目录失败：{e}"))?;
    let seq = UPDATE_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let part_path = dest_dir.join(format!(
        "{}.part-{}-{seq}",
        info.asset_name,
        std::process::id()
    ));
    let final_path = dest_dir.join(&info.asset_name);

    let agents = build_http_agents(
        &info.asset_url,
        allow_loopback_http && is_loopback_url(&info.asset_url),
        5,
    );
    let mut last_err = String::from("未能连接到安装包下载服务器");
    let mut computed_hash: Option<String> = None;

    for agent in agents {
        if progress.is_some_and(|p| p.cancel.load(Ordering::Acquire)) {
            let _ = std::fs::remove_file(&part_path);
            return Err("已取消下载".into());
        }
        if let Some(p) = progress {
            p.received.store(0, Ordering::Release);
            p.phase.store(PHASE_DOWNLOADING, Ordering::Release);
            p.notify();
        }
        let resp = match agent
            .get(&info.asset_url)
            .set("User-Agent", "Pawkit-Desktop")
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => {
                last_err = format!("下载服务器返回 HTTP {code}");
                continue;
            }
            Err(ureq::Error::Transport(e)) => {
                last_err = format!("网络连接中断：{e}");
                continue;
            }
        };

        if let Some(cl) = resp
            .header("Content-Length")
            .and_then(|v| v.trim().parse::<u64>().ok())
        {
            if cl > MAX_UPDATE_ASSET_BYTES {
                return Err(format!(
                    "更新包体积超过安全上限（{} MiB）",
                    MAX_UPDATE_ASSET_BYTES / (1024 * 1024)
                ));
            }
            if let Some(p) = progress.filter(|_| cl > 0) {
                p.total.store(cl, Ordering::Release);
                p.notify();
            }
        }

        let mut file =
            File::create(&part_path).map_err(|e| format!("创建更新临时文件失败：{e}"))?;
        let mut reader = resp.into_reader();
        let mut buf = [0u8; DOWNLOAD_CHUNK_BYTES];
        let mut hasher = StreamingSha256::new();
        let mut received: u64 = 0;
        let mut stream_err: Option<String> = None;

        loop {
            if progress.is_some_and(|p| p.cancel.load(Ordering::Acquire)) {
                stream_err = Some("已取消下载".into());
                break;
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    received = received.saturating_add(n as u64);
                    if received > MAX_UPDATE_ASSET_BYTES {
                        stream_err = Some("更新包数据超出安全上限".into());
                        break;
                    }
                    if let Err(e) = file.write_all(&buf[..n]) {
                        stream_err = Some(format!("写入更新文件失败：{e}"));
                        break;
                    }
                    hasher.update(&buf[..n]);
                    if let Some(p) = progress {
                        p.received.store(received, Ordering::Release);
                        p.notify();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    stream_err = Some(format!("下载流中断：{e}"));
                    break;
                }
            }
        }

        let _ = file.sync_all();
        drop(file);

        if let Some(err) = stream_err {
            let _ = std::fs::remove_file(&part_path);
            if err == "已取消下载" {
                return Err(err);
            }
            last_err = err;
            continue;
        }
        if received == 0 {
            let _ = std::fs::remove_file(&part_path);
            last_err = "服务器返回空安装包".into();
            continue;
        }
        computed_hash = Some(hasher.finalize_hex());
        break;
    }

    let Some(actual_sha256) = computed_hash else {
        let _ = std::fs::remove_file(&part_path);
        return Err(last_err);
    };

    if let Some(p) = progress {
        p.phase.store(PHASE_VERIFYING, Ordering::Release);
        p.notify();
    }

    if actual_sha256 != expected_sha256 {
        let _ = std::fs::remove_file(&part_path);
        return Err("安装包 SHA-256 校验未通过，已自动删除临时文件，请重试或前往发布页下载".into());
    }

    let _ = std::fs::remove_file(&final_path);
    std::fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = std::fs::remove_file(&part_path);
        format!("保存已校验更新包失败：{e}")
    })?;

    Ok(DownloadedUpdate {
        version: info.version.clone(),
        tag: info.tag.clone(),
        release_url: info.release_url.clone(),
        asset_name: info.asset_name.clone(),
        path: final_path,
        sha256: actual_sha256,
        install_kind: info.install_kind,
    })
}

/// 启动已通过 SHA-256 校验的安装程序（安装版）或定位到已校验压缩包（便携版）。
pub fn launch_verified_update(ready: &DownloadedUpdate) -> Result<String, String> {
    if !ready.path.is_file() {
        return Err("已下载的更新文件不存在，请重新下载".into());
    }
    let expected_name = ready.install_kind.expected_asset_name(&ready.version);
    let actual_name = ready
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if actual_name != expected_name {
        return Err("更新文件名校验失败，已取消启动".into());
    }
    match ready.install_kind {
        InstallKind::Installed => {
            std::process::Command::new(&ready.path)
                .spawn()
                .map_err(|e| format!("启动安装程序失败：{e}"))?;
            Ok("已启动新版安装向导，覆盖升级将自动保留你的所有个人数据".into())
        }
        InstallKind::Portable => {
            crate::assist::open_file_or_reveal(&ready.path, true);
            Ok("已定位到已校验的便携版更新压缩包，解压覆盖旧目录即可（数据保存在 %APPDATA%\\Pawkit 不会丢失）".into())
        }
    }
}

// ==================== 宿主生命周期管理器 ====================

fn is_test_binary() -> bool {
    if cfg!(test) {
        return true;
    }
    std::env::current_exe().ok().is_some_and(|exe| {
        let in_deps = exe
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("deps"));
        let in_target = exe.ancestors().any(|a| {
            a.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("target"))
        });
        in_deps && in_target
    })
}

struct ActiveDownloadJob {
    info: UpdateReleaseInfo,
    received: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<DownloadedUpdate, String>>,
}

pub struct AppUpdateManager {
    install_kind: InstallKind,
    started_at: Instant,
    last_auto_check_at: Option<Instant>,
    check_rx: Option<(bool, Receiver<Result<CheckOutcome, String>>)>,
    download_job: Option<ActiveDownloadJob>,
    snapshot: UpdateUiSnapshot,
}

impl Default for AppUpdateManager {
    fn default() -> Self {
        let install_kind = InstallKind::detect();
        Self {
            install_kind,
            started_at: Instant::now(),
            last_auto_check_at: None,
            check_rx: None,
            download_job: None,
            snapshot: UpdateUiSnapshot {
                phase: UpdateUiPhase::Idle,
                install_kind,
            },
        }
    }
}

impl AppUpdateManager {
    pub fn snapshot(&self) -> UpdateUiSnapshot {
        self.snapshot.clone()
    }

    pub fn trigger_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.check_rx.is_some() || self.download_job.is_some() {
            return;
        }
        if !manual {
            self.last_auto_check_at = Some(Instant::now());
        } else {
            self.snapshot.phase = UpdateUiPhase::Checking;
        }
        let current = SemVer::current();
        let install_kind = self.install_kind;
        let wake_ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("pawkit-update-check".into())
            .spawn(move || {
                let res =
                    check_for_update_with(current, install_kind, &UpdateEndpoints::production());
                let _ = tx.send(res);
                wake_ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.check_rx = Some((manual, rx));
            }
            Err(e) => {
                if manual {
                    self.snapshot.phase = UpdateUiPhase::Failed {
                        message: format!("无法启动更新检查线程：{e}"),
                        release_url: REPO_RELEASES_URL.to_owned(),
                        retry_info: None,
                    };
                }
            }
        }
    }

    pub fn start_download(&mut self, ctx: &egui::Context) {
        if self.download_job.is_some() {
            return;
        }
        let info = match &self.snapshot.phase {
            UpdateUiPhase::Available(info) => info.clone(),
            UpdateUiPhase::Failed {
                retry_info: Some(info),
                ..
            } => info.clone(),
            _ => return,
        };
        let received = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(info.asset_size_bytes.unwrap_or(0)));
        let phase = Arc::new(AtomicU8::new(PHASE_DOWNLOADING));
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = DownloadProgress {
            received: Arc::clone(&received),
            total: Arc::clone(&total),
            phase: Arc::clone(&phase),
            cancel: Arc::clone(&cancel),
            wake_ctx: Some(ctx.clone()),
        };
        let (tx, rx) = mpsc::channel();
        let worker_info = info.clone();
        let dest_dir = update_cache_dir();

        let spawned = std::thread::Builder::new()
            .name("pawkit-update-download".into())
            .spawn(move || {
                let res =
                    download_and_verify_update_to(&worker_info, &dest_dir, false, Some(&progress));
                let _ = tx.send(res);
                progress.notify();
            });

        match spawned {
            Ok(_) => {
                self.snapshot.phase = UpdateUiPhase::Downloading {
                    info: info.clone(),
                    received: 0,
                    total: info.asset_size_bytes.unwrap_or(0),
                    verifying: false,
                };
                self.download_job = Some(ActiveDownloadJob {
                    info,
                    received,
                    total,
                    phase,
                    cancel,
                    rx,
                });
                ctx.request_repaint();
            }
            Err(e) => {
                self.snapshot.phase = UpdateUiPhase::Failed {
                    message: format!("无法启动下载线程：{e}"),
                    release_url: info.release_url.clone(),
                    retry_info: Some(info),
                };
            }
        }
    }

    pub fn cancel_download(&mut self) {
        if let Some(job) = &self.download_job {
            job.cancel.store(true, Ordering::Release);
        }
    }

    pub fn launch_ready_update(&mut self) -> Result<String, String> {
        let UpdateUiPhase::ReadyToInstall(ready) = &self.snapshot.phase else {
            return Err("当前没有已就绪的更新安装包".into());
        };
        launch_verified_update(ready)
    }

    /// 每帧非阻塞推进状态机：处理延迟自动检查、轮询后台检查/下载结果与实时进度。
    pub fn tick(&mut self, ctx: &egui::Context, auto_check_enabled: bool) {
        // 1. 后台自动检查（测试进程严格禁用，避免触网）
        if auto_check_enabled
            && !is_test_binary()
            && self.check_rx.is_none()
            && self.download_job.is_none()
            && !matches!(
                self.snapshot.phase,
                UpdateUiPhase::Available(_) | UpdateUiPhase::ReadyToInstall(_)
            )
        {
            let due = match self.last_auto_check_at {
                None => self.started_at.elapsed() >= STARTUP_AUTO_CHECK_DELAY,
                Some(last) => last.elapsed() >= AUTO_CHECK_INTERVAL,
            };
            if due {
                self.trigger_check(ctx, false);
            }
        }

        // 2. 轮询版本检查任务
        if let Some((manual, rx)) = &self.check_rx {
            match rx.try_recv() {
                Ok(result) => {
                    let manual = *manual;
                    self.check_rx = None;
                    match result {
                        Ok(CheckOutcome::UpToDate) => {
                            let hhmm = Local::now().format("%H:%M").to_string();
                            self.snapshot.phase = UpdateUiPhase::UpToDate {
                                checked_at_hhmm: hhmm,
                            };
                        }
                        Ok(CheckOutcome::Available(info)) => {
                            self.snapshot.phase = UpdateUiPhase::Available(info);
                        }
                        Err(err) => {
                            if manual {
                                self.snapshot.phase = UpdateUiPhase::Failed {
                                    message: format!("检查更新失败：{err}"),
                                    release_url: REPO_RELEASES_URL.to_owned(),
                                    retry_info: None,
                                };
                            }
                        }
                    }
                    ctx.request_repaint();
                }
                Err(TryRecvError::Disconnected) => {
                    let manual = *manual;
                    self.check_rx = None;
                    if manual {
                        self.snapshot.phase = UpdateUiPhase::Failed {
                            message: "更新检查线程异常中断".into(),
                            release_url: REPO_RELEASES_URL.to_owned(),
                            retry_info: None,
                        };
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        // 3. 轮询下载与 SHA-256 校验任务
        if let Some(job) = &self.download_job {
            match job.rx.try_recv() {
                Ok(result) => {
                    let finished = self.download_job.take().expect("download job active");
                    match result {
                        Ok(ready) => {
                            self.snapshot.phase = UpdateUiPhase::ReadyToInstall(ready);
                        }
                        Err(err) if err == "已取消下载" => {
                            self.snapshot.phase = UpdateUiPhase::Available(finished.info);
                        }
                        Err(err) => {
                            self.snapshot.phase = UpdateUiPhase::Failed {
                                message: err,
                                release_url: finished.info.release_url.clone(),
                                retry_info: Some(finished.info),
                            };
                        }
                    }
                    ctx.request_repaint();
                }
                Err(TryRecvError::Disconnected) => {
                    let finished = self.download_job.take().expect("download job active");
                    self.snapshot.phase = UpdateUiPhase::Failed {
                        message: "下载线程异常中断".into(),
                        release_url: finished.info.release_url.clone(),
                        retry_info: Some(finished.info),
                    };
                }
                Err(TryRecvError::Empty) => {
                    let received = job.received.load(Ordering::Acquire);
                    let total = job.total.load(Ordering::Acquire);
                    let verifying = job.phase.load(Ordering::Acquire) == PHASE_VERIFYING;
                    self.snapshot.phase = UpdateUiPhase::Downloading {
                        info: job.info.clone(),
                        received,
                        total,
                        verifying,
                    };
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::net::TcpListener;

    #[test]
    fn semver_parsing_and_ordering_rejects_prereleases_and_garbage() {
        assert_eq!(
            SemVer::parse("v0.2.1"),
            Some(SemVer {
                major: 0,
                minor: 2,
                patch: 1
            })
        );
        assert_eq!(
            SemVer::parse("1.10.3"),
            Some(SemVer {
                major: 1,
                minor: 10,
                patch: 3
            })
        );
        assert!(SemVer::parse("v0.2.2").unwrap() > SemVer::parse("v0.2.1").unwrap());
        assert!(SemVer::parse("v0.10.0").unwrap() > SemVer::parse("v0.2.9").unwrap());
        assert_eq!(SemVer::parse("v0.2.2-beta.1"), None);
        assert_eq!(SemVer::parse("v0.02.1"), None);
        assert_eq!(SemVer::parse("petpacks-v1"), None);
        assert_eq!(SemVer::parse(""), None);
    }

    #[test]
    fn redirect_location_and_sha256sums_parsers_handle_standard_formats() {
        assert_eq!(
            parse_tag_from_redirect_location(
                "https://github.com/ToddHu621/pawkit/releases/tag/v0.2.5?foo=1"
            ),
            Some(SemVer {
                major: 0,
                minor: 2,
                patch: 5
            })
        );
        assert_eq!(
            parse_tag_from_redirect_location("https://github.com/ToddHu621/pawkit/releases"),
            None
        );

        let sha_setup = "8acbbabf17b05a45ecc067580a6789213c729414e821d316628c4bb50c799d94";
        let sha_zip = "8b17d69b4e4649e3cc5f4d74c286acc25627123ada8fd2ddd5c5ac0b896503be";
        let sums = format!(
            "1b719b40229a9e533387075d32f217be91f1cb4801d316628c4bb50c799d94ed  Pawkit-v0.2.1-windows-x64/pawkit.exe\n\
             {sha_zip} *Pawkit-v0.2.1-windows-x64.zip\n\
             {sha_setup}  Pawkit-Setup-v0.2.1-x64.exe\n"
        );
        assert_eq!(
            parse_sha256_for_asset(&sums, "Pawkit-Setup-v0.2.1-x64.exe").as_deref(),
            Some(sha_setup)
        );
        assert_eq!(
            parse_sha256_for_asset(&sums, "Pawkit-v0.2.1-windows-x64.zip").as_deref(),
            Some(sha_zip)
        );
        assert_eq!(parse_sha256_for_asset(&sums, "missing.exe"), None);
    }

    #[test]
    fn streaming_sha256_matches_fips_vectors_and_petpack_sha256() {
        let mut empty = StreamingSha256::new();
        empty.update(b"");
        assert_eq!(
            empty.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let payload: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let mut h = StreamingSha256::new();
        for chunk in payload.chunks(137) {
            h.update(chunk);
        }
        assert_eq!(
            h.finalize_hex(),
            crate::app::petpacks::sha256_hex(&payload)
        );
    }

    #[test]
    fn url_allowlist_blocks_untrusted_hosts_and_plain_http() {
        assert!(is_allowed_update_url(
            "https://github.com/ToddHu621/pawkit/releases/latest",
            false
        ));
        assert!(is_allowed_update_url(
            "https://release-assets.githubusercontent.com/abc/setup.exe",
            false
        ));
        assert!(!is_allowed_update_url(
            "http://github.com/ToddHu621/pawkit/releases/latest",
            false
        ));
        assert!(!is_allowed_update_url(
            "https://evil.example.com/setup.exe",
            false
        ));
        assert!(is_allowed_update_url("http://127.0.0.1:8080/a", true));
    }

    #[test]
    fn snapshot_respects_ignored_version_for_red_dot_indicator() {
        let info = UpdateReleaseInfo {
            version: "0.2.2".into(),
            tag: "v0.2.2".into(),
            release_url: REPO_RELEASES_URL.into(),
            notes: String::new(),
            asset_name: "Pawkit-Setup-v0.2.2-x64.exe".into(),
            asset_url: format!("{REPO_DOWNLOAD_BASE_URL}/v0.2.2/Pawkit-Setup-v0.2.2-x64.exe"),
            sums_url: format!("{REPO_DOWNLOAD_BASE_URL}/v0.2.2/SHA256SUMS.txt"),
            asset_size_bytes: Some(1234),
            expected_sha256: None,
            install_kind: InstallKind::Installed,
        };
        let snap = UpdateUiSnapshot {
            phase: UpdateUiPhase::Available(info),
            install_kind: InstallKind::Installed,
        };
        assert!(snap.has_unignored_update(""));
        assert!(snap.has_unignored_update("0.2.1"));
        assert!(!snap.has_unignored_update("0.2.2"));
        assert!(!snap.has_unignored_update("v0.2.2"));
    }

    #[test]
    fn end_to_end_local_check_download_sha256_verify_and_tamper_rejection() {
        let payload = b"fake-pawkit-setup-binary-payload-v9.9.9".to_vec();
        let good_sha = crate::app::petpacks::sha256_hex(&payload);
        let sums_good = format!("{good_sha}  Pawkit-Setup-v9.9.9-x64.exe\n");
        let sums_bad =
            "0000000000000000000000000000000000000000000000000000000000000000  Pawkit-Setup-v9.9.9-x64.exe\n"
                .to_owned();
        let api_body = r####"{"tag_name":"v9.9.9","body":"### 新增\n- 自动更新测试","assets":[{"name":"Pawkit-Setup-v9.9.9-x64.exe","size":39}]}"####;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let base = format!("http://127.0.0.1:{}", addr.port());
        let base_srv = base.clone();
        let payload_srv = payload.clone();
        let sums_good_srv = sums_good.clone();
        let sums_bad_srv = sums_bad.clone();

        let server = std::thread::spawn(move || {
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_line = String::new();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut req_line);
                let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                match path {
                    "/releases/latest" => {
                        let resp = format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base_srv}/releases/tag/v9.9.9\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "/api/releases/tags/v9.9.9" => {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            api_body.len(),
                            api_body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "/releases/download/v9.9.9/SHA256SUMS.txt" => {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            sums_good_srv.len(),
                            sums_good_srv
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "/releases/download/v9.9.9/BAD_SHA256SUMS.txt" => {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            sums_bad_srv.len(),
                            sums_bad_srv
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    }
                    "/releases/download/v9.9.9/Pawkit-Setup-v9.9.9-x64.exe" => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload_srv.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&payload_srv);
                    }
                    _ => {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                }
            }
        });

        let endpoints = UpdateEndpoints::for_local_test(&base);
        let outcome = check_for_update_with(
            SemVer {
                major: 0,
                minor: 2,
                patch: 1,
            },
            InstallKind::Installed,
            &endpoints,
        )
        .expect("check succeeds");
        let CheckOutcome::Available(info) = outcome else {
            panic!("expected Available");
        };
        assert_eq!(info.version, "9.9.9");
        assert_eq!(info.expected_sha256.as_deref(), Some(good_sha.as_str()));
        assert!(info.notes.contains("自动更新测试"));

        // 1. 合法 SHA-256 下载并落盘校验通过
        let temp_dir =
            std::env::temp_dir().join(format!("pawkit-updater-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let ready = download_and_verify_update_to(&info, &temp_dir, true, None)
            .expect("verified download succeeds");
        assert_eq!(ready.sha256, good_sha);
        assert_eq!(std::fs::read(&ready.path).unwrap(), payload);

        // 2. 篡改 SHA-256 必须被拦截并删除临时文件
        let mut tampered = info.clone();
        tampered.expected_sha256 = None;
        tampered.sums_url = format!("{base}/releases/download/v9.9.9/BAD_SHA256SUMS.txt");
        let bad_dir = temp_dir.join("tamper");
        let err = download_and_verify_update_to(&tampered, &bad_dir, true, None)
            .expect_err("tampered download must fail");
        assert!(err.contains("SHA-256"));
        let remaining: Vec<_> = std::fs::read_dir(&bad_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert!(remaining.is_empty(), "校验失败不得残留安装包文件: {remaining:?}");

        let _ = std::fs::remove_dir_all(&temp_dir);
        drop(server);
    }
}
