//! 上下文感知剪贴板与资源管理器动作分析器 + 顶部灵动岛安全执行器。
//!
//! - 纯函数分析最新剪贴板内容（HEX 色值 / HTTP(S) 网址 / 本地 Windows 路径 / 可翻译英文短句）；
//! - 自动跳过 Pawkit 自身写入及密码管理器来源，杜绝剪贴板自循环与敏感信息泄露；
//! - `ContextSuggestionTracker` 负责启动首帧静默建基、内容指纹去重与冷却防骚扰；
//! - 全部直接动作采用零 shell 拼接的安全系统 API / 环境变量传参执行。

use crate::assist::safe_clipboard::{
    classify_clip_text, clip_line_count, copy_from_history, is_excluded_source_app, ClipKind,
};
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_ANALYZE_CHARS: usize = 2048;
const MIN_ENGLISH_CHARS: usize = 5;
const MAX_ENGLISH_CHARS: usize = 600;
const MAX_ENGLISH_LINES: usize = 6;
const DEFAULT_COOLDOWN: Duration = Duration::from_secs(5);

/// 顶部灵动岛上下文建议胶囊可执行动作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextAction {
    OpenUrl(String),
    OpenInTerminal(String),
    CopyColorRgb { hex: String, rgb_text: String },
    TranslateText(String),
    CopyText(String),
}

/// 分析得出的上下文建议条目（供顶部灵动岛建议胶囊展示与分发）。
#[derive(Clone, Debug, PartialEq)]
pub struct ContextSuggestion {
    pub dedup_key: String,
    pub title: String,
    pub summary: String,
    pub action_label: String,
    pub action: ContextAction,
    pub duration_secs: f64,
}

/// 本地路径探测结果（用于将路径分析逻辑与真实文件系统解耦，便于纯单元测试）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalPathKind {
    Missing,
    File,
    Dir,
}

/// 纯函数分析剪贴板文本，按优先级输出单条上下文建议：
/// 1. HEX 色值 -> 复制 RGB
/// 2. 安全 HTTP/HTTPS 网址 -> 打开网址
/// 3. 存在的本地 Windows 目录/文件路径 -> 终端打开目录
/// 4. 可翻译英文短语/句子 -> 快速翻译
pub fn analyze_clipboard_context(text: &str, source_app: &str) -> Option<ContextSuggestion> {
    analyze_clipboard_context_with_path_probe(text, source_app, probe_local_path_fs)
}

/// 支持自定义路径探测回调的纯分析入口（便于单元测试不依赖宿主机真实路径）。
pub fn analyze_clipboard_context_with_path_probe<F>(
    text: &str,
    source_app: &str,
    mut path_probe: F,
) -> Option<ContextSuggestion>
where
    F: FnMut(&Path) -> LocalPathKind,
{
    if is_self_source_app(source_app) || is_excluded_source_app(source_app) {
        return None;
    }

    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ANALYZE_CHARS * 4
        || trimmed.chars().count() > MAX_ANALYZE_CHARS
    {
        return None;
    }

    let kind = classify_clip_text(trimmed);

    // Priority 1 — HEX Color
    if let ClipKind::Color(r, g, b) = kind {
        let hex = trimmed.to_ascii_uppercase();
        let rgb_text = format!("rgb({r}, {g}, {b})");
        let title = format!("色值 {hex} · {rgb_text}");
        let summary = format!("点击复制 {rgb_text}");
        let dedup_key = format!("ctx:color:{hex}");
        return Some(ContextSuggestion {
            dedup_key,
            title,
            summary,
            action_label: "复制 RGB".into(),
            action: ContextAction::CopyColorRgb { hex, rgb_text },
            duration_secs: 7.0,
        });
    }

    // Priority 2 — HTTP/HTTPS URL
    if let ClipKind::Url { host_end } = kind {
        if !is_safe_http_url(trimmed) {
            return None;
        }
        let scheme_len = if trimmed.starts_with("https://") {
            8
        } else if trimmed.starts_with("http://") {
            7
        } else {
            return None;
        };
        let raw_host = trimmed.get(scheme_len..host_end)?;
        if raw_host.is_empty() {
            return None;
        }
        let host = if raw_host.len() > 4
            && raw_host.is_char_boundary(4)
            && raw_host[..4].eq_ignore_ascii_case("www.")
        {
            &raw_host[4..]
        } else {
            raw_host
        };
        let preview = compact_preview(trimmed, 60);
        return Some(ContextSuggestion {
            dedup_key: format!("ctx:url:{:016x}", stable_hash_str(trimmed)),
            title: format!("网址 · {host}"),
            summary: preview,
            action_label: "打开网址".into(),
            action: ContextAction::OpenUrl(trimmed.to_string()),
            duration_secs: 7.5,
        });
    }

    // Priority 3 — Local Windows Path (`C:\...` or quoted `"C:\..."`)
    if let Some(candidate) = extract_local_path_candidate(trimmed) {
        let target_dir = match path_probe(Path::new(&candidate)) {
            LocalPathKind::Dir => Some(normalize_windows_dir(&candidate)),
            LocalPathKind::File => windows_parent_dir(&candidate),
            LocalPathKind::Missing => None,
        };
        if let Some(dir_str) = target_dir {
            let folder = windows_dir_label(&dir_str);
            return Some(ContextSuggestion {
                dedup_key: format!(
                    "ctx:path:{:016x}",
                    stable_hash_str(&dir_str.to_ascii_lowercase())
                ),
                title: format!("路径 · {folder}"),
                summary: compact_preview(&dir_str, 64),
                action_label: "终端打开".into(),
                action: ContextAction::OpenInTerminal(dir_str),
                duration_secs: 7.5,
            });
        }
        return None;
    }

    // Priority 4 — English Phrase / Sentence -> Quick Translate
    if looks_translatable_english(trimmed) {
        let preview = compact_preview(trimmed, 24);
        let summary = compact_preview(trimmed, 72);
        return Some(ContextSuggestion {
            dedup_key: format!("ctx:translate:{:016x}", stable_hash_str(trimmed)),
            title: format!("英文 · {preview}"),
            summary,
            action_label: "翻译".into(),
            action: ContextAction::TranslateText(trimmed.to_string()),
            duration_secs: 8.0,
        });
    }

    None
}

/// 纯函数提取单行 Windows 本地绝对路径候选（支持外层成对 `"` 或 `'`，要求 `[A-Za-z]:\...` 且不含 `< > | * ?` 等非法字符）。
pub fn extract_local_path_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }

    let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    };

    let bytes = unquoted.as_bytes();
    if bytes.len() < 3 || bytes.len() > 1024 {
        return None;
    }
    if !(bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\') {
        return None;
    }

    let rest = &unquoted[3..];
    if rest
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '|' | '*' | '?' | '"' | ':'))
    {
        return None;
    }

    Some(unquoted.to_string())
}

/// 判断文本是否为适合一键翻译的英文短语或句子（排除代码、网址、路径、哈希/UUID、标识符、CLI 参数与中文文本）。
pub fn looks_translatable_english(text: &str) -> bool {
    let trimmed = text.trim();
    let char_count = trimmed.chars().count();
    if !(MIN_ENGLISH_CHARS..=MAX_ENGLISH_CHARS).contains(&char_count) {
        return false;
    }
    if clip_line_count(trimmed) > MAX_ENGLISH_LINES {
        return false;
    }
    if !matches!(classify_clip_text(trimmed), ClipKind::Text) {
        return false;
    }
    if has_uri_scheme_prefix(trimmed) || extract_local_path_candidate(trimmed).is_some() {
        return false;
    }
    if looks_like_inline_code_or_cli(trimmed) {
        return false;
    }

    let alpha_words = trimmed
        .split_whitespace()
        .filter(|tok| is_english_alphabetic_word(tok))
        .count();
    if alpha_words < 2 {
        return false;
    }

    let mut non_ws_non_punct = 0usize;
    let mut ascii_alpha = 0usize;
    let mut total_letters = 0usize;
    let mut cjk_chars = 0usize;

    for ch in trimmed.chars() {
        if ch.is_whitespace() || is_punctuation_char(ch) {
            continue;
        }
        non_ws_non_punct += 1;
        if ch.is_ascii_alphabetic() {
            ascii_alpha += 1;
            total_letters += 1;
        } else if is_cjk_char(ch) {
            cjk_chars += 1;
            total_letters += 1;
        } else if ch.is_alphabetic() {
            total_letters += 1;
        }
    }

    if non_ws_non_punct == 0 || total_letters == 0 {
        return false;
    }

    // 非空白非标点字符中 ASCII 字母占比 >= 65%，且 CJK 字符在全部字母中占比 < 15%。
    ascii_alpha * 100 >= non_ws_non_punct * 65 && cjk_chars * 100 < total_letters * 15
}

/// 判断前台窗口是否为 Windows 资源管理器文件浏览窗口（排除桌面 `Progman`/`WorkerW` 与任务栏 `Shell_TrayWnd`）。
pub fn is_explorer_file_window(class_name: &str, exe_name: &str) -> bool {
    let exe_trimmed = exe_name.trim();
    let base_name = exe_trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(exe_trimmed);
    base_name.eq_ignore_ascii_case("explorer.exe")
        && matches!(class_name.trim(), "CabinetWClass" | "ExploreWClass")
}

/// 防打扰上下文建议追踪器：启动首帧静默建基 + 内容指纹去重 + 发射冷却节流。
pub struct ContextSuggestionTracker {
    seeded: bool,
    last_seen_fingerprint: Option<u64>,
    last_emitted_at: Option<Instant>,
    cooldown: Duration,
}

impl Default for ContextSuggestionTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextSuggestionTracker {
    pub fn new() -> Self {
        Self::with_cooldown(DEFAULT_COOLDOWN)
    }

    pub fn with_cooldown(cooldown: Duration) -> Self {
        Self {
            seeded: false,
            last_seen_fingerprint: None,
            last_emitted_at: None,
            cooldown,
        }
    }

    /// 观察最新一条剪贴板记录：
    /// - 首次调用仅记录基线指纹并返回 `None`（绝不在启动时对历史旧内容弹出建议）；
    /// - 指纹未变化时返回 `None`；
    /// - 处于冷却窗口内时更新已见指纹并返回 `None`；
    /// - 仅当产生有效建议时刷新 `last_emitted_at`。
    pub fn observe_latest(
        &mut self,
        text: Option<&str>,
        copied_at: Option<i64>,
        source_app: &str,
        now: Instant,
    ) -> Option<ContextSuggestion> {
        self.observe_latest_with_path_probe(text, copied_at, source_app, now, probe_local_path_fs)
    }

    pub fn observe_latest_with_path_probe<F>(
        &mut self,
        text: Option<&str>,
        copied_at: Option<i64>,
        source_app: &str,
        now: Instant,
        path_probe: F,
    ) -> Option<ContextSuggestion>
    where
        F: FnMut(&Path) -> LocalPathKind,
    {
        let fingerprint = clipboard_fingerprint(copied_at, text);
        if !self.seeded {
            self.seeded = true;
            self.last_seen_fingerprint = Some(fingerprint);
            return None;
        }
        if self.last_seen_fingerprint == Some(fingerprint) {
            return None;
        }
        self.last_seen_fingerprint = Some(fingerprint);

        if let Some(last_at) = self.last_emitted_at {
            if now.saturating_duration_since(last_at) < self.cooldown {
                return None;
            }
        }

        let text = text?;
        let suggestion = analyze_clipboard_context_with_path_probe(text, source_app, path_probe)?;
        self.last_emitted_at = Some(now);
        Some(suggestion)
    }
}

/// 安全执行可直接完成的上下文动作（禁止 shell 拼接与命令注入）。
pub fn execute_direct_action(action: &ContextAction) -> Result<String, String> {
    match action {
        ContextAction::OpenUrl(url) => {
            if !is_safe_http_url(url) {
                return Err("仅支持打开安全的 http/https 网址".into());
            }
            #[cfg(windows)]
            {
                open_url_windows(url)
            }
            #[cfg(not(windows))]
            {
                Err("当前平台暂不支持自动打开网址".into())
            }
        }
        ContextAction::OpenInTerminal(dir) => {
            if dir.trim().is_empty()
                || dir.chars().any(char::is_control)
                || !Path::new(dir).is_dir()
            {
                return Err("目标目录不存在或不可访问".into());
            }
            #[cfg(windows)]
            {
                open_dir_in_terminal_windows(dir)
            }
            #[cfg(not(windows))]
            {
                Err("当前平台暂不支持自动打开终端".into())
            }
        }
        ContextAction::CopyColorRgb { rgb_text, .. } => {
            if copy_from_history(rgb_text) {
                Ok(format!("已复制 {rgb_text}"))
            } else {
                Err("写入剪贴板失败，请稍后重试".into())
            }
        }
        ContextAction::CopyText(text) => {
            if copy_from_history(text) {
                Ok("已复制到剪贴板".into())
            } else {
                Err("写入剪贴板失败，请稍后重试".into())
            }
        }
        ContextAction::TranslateText(_) => Err("TranslateText 需由宿主异步执行".into()),
    }
}

fn probe_local_path_fs(path: &Path) -> LocalPathKind {
    if path.is_dir() {
        LocalPathKind::Dir
    } else if path.is_file() {
        LocalPathKind::File
    } else {
        LocalPathKind::Missing
    }
}

fn is_self_source_app(source_app: &str) -> bool {
    let trimmed = source_app.trim();
    if trimmed.eq_ignore_ascii_case("pawkit.exe") {
        return true;
    }
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("pawkit.exe"))
}

fn is_safe_http_url(url: &str) -> bool {
    let Some(scheme_len) = url
        .starts_with("https://")
        .then_some(8)
        .or_else(|| url.starts_with("http://").then_some(7))
    else {
        return false;
    };
    if url.len() <= scheme_len || url.len() > MAX_ANALYZE_CHARS * 4 {
        return false;
    }
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\''))
    {
        return false;
    }
    let rest = &url[scheme_len..];
    let host_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..host_len];
    !host.is_empty() && !host.starts_with('.') && !host.ends_with('.')
}

fn has_uri_scheme_prefix(s: &str) -> bool {
    [
        "http://",
        "https://",
        "file://",
        "javascript:",
        "ftp://",
        "mailto:",
    ]
    .iter()
    .any(|scheme| {
        s.len() >= scheme.len()
            && s.is_char_boundary(scheme.len())
            && s[..scheme.len()].eq_ignore_ascii_case(scheme)
    })
}

fn normalize_windows_dir(path: &str) -> String {
    let trimmed = path.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    }
}

fn windows_parent_dir(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('\\');
    if trimmed.len() <= 2 {
        return None;
    }
    let sep_idx = trimmed.rfind('\\')?;
    if sep_idx == 2 {
        Some(format!("{}\\", &trimmed[..2]))
    } else if sep_idx > 2 {
        Some(normalize_windows_dir(&trimmed[..sep_idx]))
    } else {
        None
    }
}

fn windows_dir_label(dir: &str) -> String {
    let trimmed = dir.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        return format!("{trimmed}\\");
    }
    trimmed
        .rsplit('\\')
        .next()
        .filter(|seg| !seg.is_empty())
        .unwrap_or(dir)
        .to_string()
}

fn normalize_single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(128));
    let mut prev_ws = false;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn compact_preview(text: &str, max_chars: usize) -> String {
    let normalized = normalize_single_line(text);
    let mut chars = normalized.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", taken.trim_end())
    } else {
        taken
    }
}

fn looks_like_inline_code_or_cli(s: &str) -> bool {
    if ["::", "->", "=>", "!=", "==", "&&", "||", "```"]
        .iter()
        .any(|op| s.contains(op))
    {
        return true;
    }
    if s.contains('{') && s.contains('}') {
        return true;
    }
    if s.contains(';') && (s.contains('=') || s.contains('(')) {
        return true;
    }
    if (s.starts_with("let ") && s.contains('='))
        || (s.starts_with("var ") && s.contains('='))
        || (s.starts_with("def ") && s.contains('(') && s.contains(':'))
        || (s.starts_with("function ") && s.contains('('))
        || s.starts_with("async fn ")
        || s.starts_with("pub struct ")
        || s.starts_with("pub enum ")
        || s.starts_with("pub mod ")
        || s.starts_with("#include ")
    {
        return true;
    }

    let mut short_flags = 0usize;
    for tok in s.split_whitespace() {
        if tok.len() > 2 && tok.starts_with("--") && tok.as_bytes()[2].is_ascii_alphabetic() {
            return true;
        }
        if (2..=5).contains(&tok.len())
            && tok.starts_with('-')
            && tok[1..].bytes().all(|b| b.is_ascii_alphabetic())
        {
            short_flags += 1;
            if short_flags >= 2 {
                return true;
            }
        }
    }
    false
}

fn is_english_alphabetic_word(token: &str) -> bool {
    let trimmed = token.trim_matches(|c: char| {
        matches!(
            c,
            '.' | ','
                | '!'
                | '?'
                | ';'
                | ':'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '"'
                | '\''
                | '“'
                | '”'
                | '‘'
                | '’'
                | '…'
        )
    });
    if trimmed.len() < 2 {
        return false;
    }

    let mut letters = 0usize;
    let mut prev: Option<char> = None;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphabetic() {
            if let Some(p) = prev {
                // 过滤 camelCase 标识符（如 `camelCase` / `getElementById`）
                if p.is_ascii_lowercase() && ch.is_ascii_uppercase() {
                    return false;
                }
            }
            letters += 1;
        } else if matches!(ch, '\'' | '’' | '-') {
            let Some(p) = prev else {
                return false;
            };
            if !p.is_ascii_alphabetic() {
                return false;
            }
        } else {
            return false;
        }
        prev = Some(ch);
    }

    prev.is_some_and(|last| last.is_ascii_alphabetic()) && letters >= 2
}

fn is_punctuation_char(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '“' | '”'
                | '‘'
                | '’'
                | '—'
                | '–'
                | '…'
                | '·'
                | '•'
                | '，'
                | '。'
                | '！'
                | '？'
                | '；'
                | '：'
                | '、'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '「'
                | '」'
                | '『'
                | '』'
        )
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
            | 0x20000..=0x2EBEF
    )
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

pub(crate) fn stable_hash_str(s: &str) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    fnv1a_update(FNV_OFFSET, s.as_bytes())
}

fn clipboard_fingerprint(copied_at: Option<i64>, text: Option<&str>) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h = FNV_OFFSET;
    match copied_at {
        Some(ts) => {
            h = fnv1a_update(h, &[1]);
            h = fnv1a_update(h, &ts.to_le_bytes());
        }
        None => {
            h = fnv1a_update(h, &[0]);
        }
    }
    match text {
        Some(t) => {
            h = fnv1a_update(h, &[1]);
            h = fnv1a_update(h, &(t.len() as u64).to_le_bytes());
            h = fnv1a_update(h, t.as_bytes());
        }
        None => {
            h = fnv1a_update(h, &[0]);
        }
    }
    h
}

#[cfg(windows)]
struct ComStaGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl ComStaGuard {
    fn enter() -> Self {
        use windows::Win32::Foundation::{S_FALSE, S_OK};
        use windows::Win32::System::Com::{
            CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };

        let hr = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
        };
        Self {
            should_uninit: hr == S_OK || hr == S_FALSE,
        }
    }
}

#[cfg(windows)]
impl Drop for ComStaGuard {
    fn drop(&mut self) {
        use windows::Win32::System::Com::CoUninitialize;
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(windows)]
fn open_url_windows(url: &str) -> Result<String, String> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let _com = ComStaGuard::enter();
    let url_w: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let code = res.0 as isize;
    if code > 32 {
        Ok("已在浏览器打开网址".into())
    } else {
        Err(format!("打开网址失败（错误码 {code}）"))
    }
}

#[cfg(windows)]
fn open_dir_in_terminal_windows(dir: &str) -> Result<String, String> {
    use std::process::Command;

    let wt_result = if !dir.contains(';') {
        Command::new("wt.exe").args(["-d", dir]).spawn()
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "directory contains semicolon",
        ))
    };

    let spawned = wt_result.or_else(|_| {
        Command::new("powershell.exe")
            .args([
                "-NoExit",
                "-Command",
                "Set-Location -LiteralPath $env:PAWKIT_TERM_DIR",
            ])
            .env("PAWKIT_TERM_DIR", dir)
            .spawn()
    });

    match spawned {
        Ok(_) => Ok("已在终端打开目录".into()),
        Err(err) => Err(format!("打开终端失败：{err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_detected_with_rgb_payload() {
        let s1 = analyze_clipboard_context("#34c759", "chrome.exe").expect("hex6 color");
        assert_eq!(s1.title, "色值 #34C759 · rgb(52, 199, 89)");
        assert_eq!(s1.action_label, "复制 RGB");
        assert_eq!(s1.duration_secs, 7.0);
        assert_eq!(
            s1.action,
            ContextAction::CopyColorRgb {
                hex: "#34C759".into(),
                rgb_text: "rgb(52, 199, 89)".into(),
            }
        );

        let s2 = analyze_clipboard_context("  #fff  ", "figma.exe").expect("hex3 color");
        assert_eq!(s2.title, "色值 #FFF · rgb(255, 255, 255)");
        assert_eq!(
            s2.action,
            ContextAction::CopyColorRgb {
                hex: "#FFF".into(),
                rgb_text: "rgb(255, 255, 255)".into(),
            }
        );
    }

    #[test]
    fn urls_detected_and_unsafe_schemes_rejected() {
        let s = analyze_clipboard_context("https://github.com/ToddHu621/pawkit", "chrome.exe")
            .expect("valid https url");
        assert_eq!(s.title, "网址 · github.com");
        assert_eq!(s.summary, "https://github.com/ToddHu621/pawkit");
        assert_eq!(s.action_label, "打开网址");
        assert_eq!(s.duration_secs, 7.5);
        assert_eq!(
            s.action,
            ContextAction::OpenUrl("https://github.com/ToddHu621/pawkit".into())
        );

        let www = analyze_clipboard_context("https://www.rust-lang.org/learn", "edge.exe")
            .expect("www stripped");
        assert_eq!(www.title, "网址 · rust-lang.org");

        assert!(analyze_clipboard_context("javascript:alert(1)", "chrome.exe").is_none());
        assert!(analyze_clipboard_context("file:///etc/passwd", "chrome.exe").is_none());
        assert!(analyze_clipboard_context("https://example.com/\"bad", "chrome.exe").is_none());

        assert!(execute_direct_action(&ContextAction::OpenUrl("javascript:alert(1)".into())).is_err());
        assert!(execute_direct_action(&ContextAction::OpenUrl("file:///etc/passwd".into())).is_err());
        assert!(
            execute_direct_action(&ContextAction::OpenUrl("https://example.com\ncalc".into()))
                .is_err()
        );
    }

    #[test]
    fn windows_local_paths_extracted_and_resolved() {
        assert_eq!(
            extract_local_path_candidate(r"D:\idea\pawkit").as_deref(),
            Some(r"D:\idea\pawkit")
        );
        assert_eq!(
            extract_local_path_candidate(r#""C:\Users\Alice\My Docs""#).as_deref(),
            Some(r"C:\Users\Alice\My Docs")
        );
        assert_eq!(
            extract_local_path_candidate(r"'C:\Users\Alice\notes.txt'").as_deref(),
            Some(r"C:\Users\Alice\notes.txt")
        );
        assert!(extract_local_path_candidate(r"C:\Users\*\notes.txt").is_none());
        assert!(extract_local_path_candidate(r"C:\Users\foo?bar").is_none());
        assert!(extract_local_path_candidate(r"C:\Users\foo|bar").is_none());
        assert!(extract_local_path_candidate(r"C:\Users\foo<bar>").is_none());
        assert!(extract_local_path_candidate("C:\\Users\\A\nC:\\Users\\B").is_none());
        assert!(extract_local_path_candidate("/usr/local/bin").is_none());

        let dir_s = analyze_clipboard_context_with_path_probe(
            r"D:\idea\pawkit\",
            "explorer.exe",
            |_| LocalPathKind::Dir,
        )
        .expect("existing dir");
        assert_eq!(dir_s.title, "路径 · pawkit");
        assert_eq!(dir_s.action_label, "终端打开");
        assert_eq!(dir_s.duration_secs, 7.5);
        assert_eq!(
            dir_s.action,
            ContextAction::OpenInTerminal(r"D:\idea\pawkit".into())
        );

        let file_s = analyze_clipboard_context_with_path_probe(
            r#""D:\idea\pawkit\Cargo.toml""#,
            "explorer.exe",
            |_| LocalPathKind::File,
        )
        .expect("existing file resolves to parent dir");
        assert_eq!(file_s.title, "路径 · pawkit");
        assert_eq!(
            file_s.action,
            ContextAction::OpenInTerminal(r"D:\idea\pawkit".into())
        );

        let root_file = analyze_clipboard_context_with_path_probe(
            r"D:\readme.md",
            "explorer.exe",
            |_| LocalPathKind::File,
        )
        .expect("root file resolves to drive root");
        assert_eq!(root_file.title, r"路径 · D:\");
        assert_eq!(
            root_file.action,
            ContextAction::OpenInTerminal(r"D:\".into())
        );

        let root_dir = analyze_clipboard_context_with_path_probe(
            r"D:\",
            "explorer.exe",
            |_| LocalPathKind::Dir,
        )
        .expect("drive root dir");
        assert_eq!(root_dir.title, r"路径 · D:\");
        assert_eq!(
            root_dir.action,
            ContextAction::OpenInTerminal(r"D:\".into())
        );

        assert!(analyze_clipboard_context_with_path_probe(
            r"D:\does\not\exist",
            "explorer.exe",
            |_| LocalPathKind::Missing,
        )
        .is_none());

        assert!(execute_direct_action(&ContextAction::OpenInTerminal(
            r"Z:\__pawkit_nonexistent_dir_xyz__".into()
        ))
        .is_err());
        assert!(execute_direct_action(&ContextAction::OpenInTerminal(
            "C:\\bad\ndir".into()
        ))
        .is_err());
    }

    #[test]
    fn translatable_english_distinguishes_prose_from_code_hashes_and_chinese() {
        assert!(looks_translatable_english(
            "Please review the pull request before Friday."
        ));
        assert!(looks_translatable_english("How are you?"));
        assert!(looks_translatable_english(
            "Don't forget to update the documentation, it's important!"
        ));
        assert!(looks_translatable_english(
            "Connection reset by peer while reading response body."
        ));

        assert!(looks_translatable_english("Hello world"));
        // 过短 / 单一词 / 过长 / 过多行
        assert!(!looks_translatable_english("hi a"));
        assert!(!looks_translatable_english("Settings"));
        assert!(!looks_translatable_english(&"hello ".repeat(120)));
        assert!(!looks_translatable_english(
            "line one\nline two\nline three\nline four\nline five\nline six\nline seven"
        ));

        // 代码 / CLI 参数
        assert!(!looks_translatable_english(
            "fn main() {\n    println!(\"hello world\");\n}"
        ));
        assert!(!looks_translatable_english("let count = items.len();"));
        assert!(!looks_translatable_english(
            "cargo test --release --all-targets"
        ));

        // UUID / 哈希 / 标识符 / Base64
        assert!(!looks_translatable_english(
            "550e8400-e29b-41d4-a716-446655440000"
        ));
        assert!(!looks_translatable_english(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        ));
        assert!(!looks_translatable_english(
            "very_long_snake_case_name another_snake_case"
        ));
        assert!(!looks_translatable_english(
            "camelCaseIdentifier anotherCamelCase"
        ));
        assert!(!looks_translatable_english(
            "SGVsbG8gV29ybGQgdGhpcyBpcyBiYXNlNjQ="
        ));

        // 中文及中英混排以中文为主
        assert!(!looks_translatable_english(
            "这是一段中文文本，不需要弹出英文翻译提示。"
        ));
        assert!(!looks_translatable_english(
            "今天用 Rust 和 Cargo 调试桌面客户端"
        ));

        let suggestion = analyze_clipboard_context(
            "Please review the pull request before Friday.",
            "slack.exe",
        )
        .expect("english suggestion");
        assert_eq!(suggestion.action_label, "翻译");
        assert_eq!(suggestion.duration_secs, 8.0);
        assert!(suggestion.title.starts_with("英文 · "));
        assert!(suggestion.title.ends_with('…'));
        assert_eq!(
            suggestion.action,
            ContextAction::TranslateText("Please review the pull request before Friday.".into())
        );

        assert_eq!(
            execute_direct_action(&suggestion.action),
            Err("TranslateText 需由宿主异步执行".into())
        );
    }

    #[test]
    fn self_loop_and_oversized_inputs_suppressed() {
        assert!(analyze_clipboard_context("#34c759", "pawkit.exe").is_none());
        assert!(analyze_clipboard_context("#34c759", "PAWKIT.EXE").is_none());
        assert!(analyze_clipboard_context(
            "https://github.com/ToddHu621/pawkit",
            r"D:\idea\pawkit\target\release\pawkit.exe"
        )
        .is_none());
        assert!(analyze_clipboard_context("", "chrome.exe").is_none());
        assert!(analyze_clipboard_context("   \t\n ", "chrome.exe").is_none());
        assert!(analyze_clipboard_context(&"a".repeat(2049), "chrome.exe").is_none());
    }

    #[test]
    fn explorer_file_window_matcher() {
        assert!(is_explorer_file_window("CabinetWClass", "explorer.exe"));
        assert!(is_explorer_file_window("ExploreWClass", "EXPLORER.EXE"));
        assert!(is_explorer_file_window(
            "CabinetWClass",
            r"C:\Windows\explorer.exe"
        ));
        assert!(!is_explorer_file_window("Progman", "explorer.exe"));
        assert!(!is_explorer_file_window("WorkerW", "explorer.exe"));
        assert!(!is_explorer_file_window("Shell_TrayWnd", "explorer.exe"));
        assert!(!is_explorer_file_window("CabinetWClass", "chrome.exe"));
    }

    #[test]
    fn tracker_seeds_on_startup_dedups_and_enforces_cooldown() {
        let mut tracker = ContextSuggestionTracker::new();
        let t0 = Instant::now();

        // 启动首帧：即使剪贴板已有合法色值也绝不弹出历史旧建议
        assert!(tracker
            .observe_latest(Some("#34c759"), Some(100), "chrome.exe", t0)
            .is_none());

        // 相同内容与时间戳：持续去重
        assert!(tracker
            .observe_latest(
                Some("#34c759"),
                Some(100),
                "chrome.exe",
                t0 + Duration::from_secs(10)
            )
            .is_none());

        // 新复制网址：立即触发建议
        let first = tracker
            .observe_latest(
                Some("https://github.com/ToddHu621/pawkit"),
                Some(101),
                "chrome.exe",
                t0 + Duration::from_secs(11),
            )
            .expect("new url emitted");
        assert_eq!(
            first.action,
            ContextAction::OpenUrl("https://github.com/ToddHu621/pawkit".into())
        );

        // 冷却期内（+2s < 5s）的新复制：抑制且更新指纹
        assert!(tracker
            .observe_latest(
                Some("#ffffff"),
                Some(102),
                "figma.exe",
                t0 + Duration::from_secs(13)
            )
            .is_none());

        // 冷却期结束后若仍是同一条被抑制的记录：不补弹
        assert!(tracker
            .observe_latest(
                Some("#ffffff"),
                Some(102),
                "figma.exe",
                t0 + Duration::from_secs(17)
            )
            .is_none());

        // 冷却期结束后出现来自 Pawkit 自身的复制：静默忽略，且不消耗冷却窗口
        assert!(tracker
            .observe_latest(
                Some("#123456"),
                Some(103),
                "pawkit.exe",
                t0 + Duration::from_secs(18)
            )
            .is_none());

        // 紧接着出现用户新复制：正常触发
        let second = tracker
            .observe_latest(
                Some("Please review the pull request before Friday."),
                Some(104),
                "slack.exe",
                t0 + Duration::from_secs(18),
            )
            .expect("emitted after cooldown");
        assert_eq!(second.action_label, "翻译");
    }
}
