//! 密码安全剪贴板历史：记录普通文字和图片，自动跳过密码管理器与远程桌面标记的敏感剪贴板项。
//!
//! - 通过 `AddClipboardFormatListener` 事件唤醒，零轮询开销。
//! - 自动过滤 `ExcludeClipboardContentFromMonitorProcessing`、`Clipboard Viewer Ignore`
//!   及 `CanIncludeInClipboardHistory == 0`（如 1Password、Bitwarden、KeePass 等）。
//! - 支持置顶固定与一键复制回填，持久化于 `%APPDATA%\JinbaoCompanion\clipboard.json`。

use pawkit_core::fs_util::{atomic_write, config_dir};
use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

mod picture;
pub use picture::ClipImage;

pub const MAX_RECENT: usize = 30;
pub const MAX_PINNED: usize = 20;
pub const MAX_CHARS: usize = 20_000;

pub fn plugin_meta() -> PluginMeta {
    PluginMeta {
        id: "clipboard".into(),
        name: "安全剪贴板".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "密码安全剪贴板历史，记录文本与图片并支持置顶和一键回填，自动跳过密码管理器敏感项。".into(),
        author: "Pawkit".into(),
        category: PluginCategory::Efficiency,
        origin: PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: false,
        has_settings: true,
        keywords: vec![
            "clipboard".into(),
            "剪贴板".into(),
            "复制".into(),
            "粘贴".into(),
            "历史".into(),
            "安全".into(),
        ],
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSnippet {
    pub id: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    Pasted,
    CopiedOnly,
    ElevatedTargetBlocked,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipEntry {
    pub text: String,
    pub at: String,
    pub pinned: bool,
    #[serde(default)]
    pub source_app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ClipImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_at: Option<i64>,
}

impl ClipEntry {
    pub fn time_label(&self, now: i64) -> String {
        let Some(copied) = self.copied_at else { return self.at.clone() };
        let minutes = now.saturating_sub(copied).max(0) / 60;
        match minutes {
            0 => "刚刚".into(),
            1..=59 => format!("{minutes} 分钟前"),
            60..=1439 => format!("{} 小时前", minutes / 60),
            _ => format!("{} 天前", minutes / 1440),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Color(u8, u8, u8),
    Url { host_end: usize },
    Code,
    Text,
}

pub fn clip_line_count(text: &str) -> usize {
    let trimmed = text.trim_end_matches(&['\r', '\n'][..]);
    if trimmed.is_empty() {
        0
    } else {
        trimmed.lines().count().max(1)
    }
}

pub fn classify_clip_text(text: &str) -> ClipKind {
    let trimmed = text.trim();
    if let Some((r, g, b)) = parse_hex_color(trimmed) {
        return ClipKind::Color(r, g, b);
    }
    if !trimmed.contains(char::is_whitespace) {
        if let Some(scheme_len) = trimmed
            .starts_with("https://")
            .then_some(8)
            .or_else(|| trimmed.starts_with("http://").then_some(7))
        {
            let rest = &trimmed[scheme_len..];
            let host_len = rest
                .find(&['/', '?', '#'][..])
                .unwrap_or(rest.len());
            if host_len > 0 && rest[..host_len].contains('.') {
                return ClipKind::Url {
                    host_end: scheme_len + host_len,
                };
            }
        }
    }
    if looks_like_code(trimmed) {
        return ClipKind::Code;
    }
    ClipKind::Text
}

fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some((r, g, b))
        }
        6 | 8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

fn looks_like_code(s: &str) -> bool {
    let lines = clip_line_count(s);
    if lines >= 2 {
        let code_cues = ["{", "}", ";", "=>", "->", "::", "fn ", "def ", "const ", "let ", "import ", "return "];
        let hits = code_cues.iter().filter(|cue| s.contains(**cue)).count();
        let indented = s
            .lines()
            .skip(1)
            .any(|l| l.starts_with("    ") || l.starts_with('\t'));
        return hits >= 2 || (hits >= 1 && indented);
    }
    ["fn ", "pub fn ", "const ", "SELECT ", "import "]
        .iter()
        .any(|prefix| s.starts_with(prefix))
        || (s.contains("=>") && s.contains('('))
        || (s.starts_with('<') && s.ends_with('>') && s.contains("</"))
}

pub fn is_excluded_source_app(exe_name: &str) -> bool {
    let lower = exe_name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "1password.exe"
            | "bitwarden.exe"
            | "keepass.exe"
            | "keepassxc.exe"
            | "enpass.exe"
            | "lastpass.exe"
            | "dashlane.exe"
            | "roboform.exe"
            | "nordpass.exe"
            | "protonpass.exe"
    )
}

/// 检查来源进程是否命中内置密码管理器或用户自定义忽略名单（大小写不敏感，可省略 `.exe`）。
pub fn is_excluded_source_app_with_custom(exe_name: &str, custom: &[String]) -> bool {
    let norm = exe_name.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return false;
    }
    if is_excluded_source_app(&norm) {
        return true;
    }
    let stem = norm.strip_suffix(".exe").unwrap_or(&norm);
    custom.iter().any(|item| {
        let c = item.trim().to_ascii_lowercase();
        if c.is_empty() {
            return false;
        }
        let c_stem = c.strip_suffix(".exe").unwrap_or(&c);
        c == norm || c_stem == stem
    })
}

#[derive(Debug, Default)]
pub struct ClipboardHistory {
    pub items: Vec<ClipEntry>,
    pub version: u64,
    path: Option<PathBuf>,
}

impl ClipboardHistory {
    pub fn default_path() -> PathBuf {
        config_dir().join("clipboard.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let folder = path.with_file_name("clipboard-images");
        let mut h = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<ClipEntry>>(&b).ok())
            .map(|items| Self {
                items: items
                    .into_iter()
                    .filter(|entry| entry.image.map_or_else(
                        || !entry.text.trim().is_empty(),
                        |img| img.valid() && img.file(&folder, false).is_file(),
                    ))
                    .take(MAX_PINNED + MAX_RECENT)
                    .collect(),
                version: 0,
                path: None,
            })
            .unwrap_or_default();
        h.path = Some(path);
        h
    }

    pub fn push(&mut self, text: &str, at: &str) -> bool {
        self.push_with_source(text, at, "")
    }

    pub fn push_with_source(&mut self, text: &str, at: &str, source_app: &str) -> bool {
        self.push_text(text, at, source_app, None)
    }

    fn push_text(&mut self, text: &str, at: &str, source_app: &str, copied_at: Option<i64>) -> bool {
        if text.trim().is_empty() || text.chars().count() > MAX_CHARS {
            return false;
        }
        self.insert(ClipEntry {
            text: text.into(), at: at.into(), source_app: source_app.into(),
            pinned: false, image: None, copied_at,
        })
    }

    #[cfg(any(windows, test))]
    pub fn push_image(&mut self, rgba: &image::RgbaImage, at: chrono::DateTime<chrono::Local>, source: &str) -> bool {
        picture::encode_picture(rgba).is_some_and(|picture| self.push_picture(picture, at, source))
    }

    #[cfg(any(windows, test))]
    fn push_picture(&mut self, picture: picture::EncodedPicture, at: chrono::DateTime<chrono::Local>, source: &str) -> bool {
        let img = picture.meta;
        let Some(folder) = self.image_folder() else { return false };
        let newly_stored = !self.items.iter().any(|entry| entry.image.is_some_and(|old| old.id == img.id));
        if newly_stored
            && (std::fs::create_dir_all(&folder).is_err()
                || atomic_write(&img.file(&folder, false), &picture.png).is_err()
                || atomic_write(&img.file(&folder, true), &picture.thumbnail).is_err())
        {
            remove_image_files(&folder, img);
            return false;
        }
        let added = self.insert(ClipEntry {
            text: String::new(), at: at.format("%H:%M").to_string(), source_app: source.into(),
            pinned: false, image: Some(img), copied_at: Some(at.timestamp()),
        });
        if !added && newly_stored {
            remove_image_files(&folder, img);
        }
        added
    }

    fn insert(&mut self, mut entry: ClipEntry) -> bool {
        let duplicate = self.items.iter().position(|old| match (old.image, entry.image) {
            (Some(a), Some(b)) => a.id == b.id,
            (None, None) => old.text == entry.text,
            _ => false,
        });
        if duplicate == Some(0) { return false; }
        let previous = self.items.clone();
        if let Some(i) = duplicate { entry.pinned = self.items.remove(i).pinned; }
        self.items.insert(0, entry);
        let mut recent = 0usize;
        self.items.retain(|entry| entry.pinned || {
            recent += 1;
            recent <= MAX_RECENT
        });
        let mut bytes: u64 = self.items.iter().filter_map(|entry| entry.image).map(|img| img.bytes).sum();
        while bytes > picture::IMAGE_BUDGET {
            let Some(index) = self.items.iter().rposition(|entry| !entry.pinned && entry.image.is_some()) else { break };
            if index == 0 {
                self.items = previous;
                return false;
            }
            bytes -= self.items.remove(index).image.unwrap().bytes;
        }
        self.commit(previous)
    }

    pub fn toggle_pin(&mut self, index: usize) -> bool {
        let Some(item) = self.items.get(index) else { return false };
        if !item.pinned && self.items.iter().filter(|c| c.pinned).count() >= MAX_PINNED {
            return false;
        }
        let previous = self.items.clone();
        self.items[index].pinned = !item.pinned;
        self.commit(previous)
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            let previous = self.items.clone();
            self.items.remove(index);
            self.commit(previous);
        }
    }

    pub fn clear_recent(&mut self) {
        if self.items.iter().any(|entry| !entry.pinned) {
            let previous = self.items.clone();
            self.items.retain(|c| c.pinned);
            self.commit(previous);
        }
    }

    /// 按保留天数清理过期的非置顶历史（`retention_days == 0` 表示仅退出时清空，运行期不自动删除）。
    pub fn prune_expired(&mut self, retention_days: u16, now_unix: i64) -> bool {
        if retention_days == 0 {
            return false;
        }
        let cutoff = now_unix.saturating_sub(i64::from(retention_days) * 86_400);
        let has_expired = self
            .items
            .iter()
            .any(|entry| !entry.pinned && entry.copied_at.is_some_and(|ts| ts < cutoff));
        if !has_expired {
            return false;
        }
        let previous = self.items.clone();
        self.items
            .retain(|entry| entry.pinned || entry.copied_at.is_none_or(|ts| ts >= cutoff));
        self.commit(previous)
    }

    fn image_folder(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.with_file_name("clipboard-images"))
    }

    fn commit(&mut self, previous: Vec<ClipEntry>) -> bool {
        if let Some(path) = &self.path {
            let saved = serde_json::to_vec(&self.items).ok().is_some_and(|bytes| atomic_write(path, &bytes).is_ok());
            if !saved {
                self.items = previous;
                return false;
            }
            if let Some(folder) = self.image_folder() {
                for img in previous.into_iter().filter_map(|entry| entry.image) {
                    if !self.items.iter().any(|entry| entry.image.is_some_and(|kept| kept.id == img.id)) {
                        remove_image_files(&folder, img);
                    }
                }
            }
        }
        self.version = self.version.wrapping_add(1);
        true
    }
}

fn remove_image_files(folder: &std::path::Path, img: ClipImage) {
    let _ = std::fs::remove_file(img.file(folder, false));
    let _ = std::fs::remove_file(img.file(folder, true));
}

pub fn preview_single_line(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in flat.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[derive(Clone)]
pub struct SafeClipboardService {
    pub history: Arc<Mutex<ClipboardHistory>>,
    pub enabled: Arc<AtomicBool>,
    pub ignored_apps: Arc<Mutex<Vec<String>>>,
    pub retention_days: Arc<AtomicU16>,
    #[cfg(windows)]
    _stop: Arc<win::StopHandle>,
}

impl SafeClipboardService {
    pub fn start(enabled: bool, on_change: impl Fn() + Send + 'static) -> Self {
        let history = Arc::new(Mutex::new(ClipboardHistory::load()));
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let ignored_apps = Arc::new(Mutex::new(Vec::<String>::new()));
        let retention_days = Arc::new(AtomicU16::new(30));
        #[cfg(windows)]
        let stop = {
            let stop = Arc::new(win::StopHandle::default());
            let stop_bg = stop.signal.clone();
            let hist_bg = history.clone();
            let en_bg = enabled_flag.clone();
            let ign_bg = ignored_apps.clone();
            let _ = std::thread::Builder::new()
                .name("pawkit-safe-clipboard".into())
                .spawn(move || {
                    let _ = win::run_listener(hist_bg, en_bg, ign_bg, Box::new(on_change), &stop_bg);
                });
            stop
        };
        Self {
            history,
            enabled: enabled_flag,
            ignored_apps,
            retention_days,
            #[cfg(windows)]
            _stop: stop,
        }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn set_policy(&self, ignored: &[String], retention_days: u16) {
        *self.ignored_apps.lock().unwrap_or_else(|e| e.into_inner()) = ignored.to_vec();
        self.retention_days.store(retention_days, Ordering::Relaxed);
        if retention_days > 0 {
            let now = chrono::Local::now().timestamp();
            let _ = self.lock().prune_expired(retention_days, now);
        }
    }

    pub fn flush_on_exit(&self) {
        if self.retention_days.load(Ordering::Relaxed) == 0 {
            self.lock().clear_recent();
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, ClipboardHistory> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn thumbnail(&self, image: ClipImage) -> Option<image::RgbaImage> {
        let folder = self.lock().image_folder()?;
        let path = image.file(&folder, true);
        if std::fs::metadata(&path).ok()?.len() > 64 * 1024 { return None; }
        picture::decode_png(&std::fs::read(path).ok()?)
    }

    pub fn restore_image(
        &self, image: ClipImage, paste_target: Option<isize>, on_finish: impl FnOnce() + Send + 'static,
    ) -> Option<std::sync::mpsc::Receiver<ImageRestoreResult>> {
        let folder = self.lock().image_folder()?;
        #[cfg(windows)]
        let sequence = clipboard_win::raw::seq_num();
        #[cfg(not(windows))]
        let sequence = None;
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("pawkit-clipboard-image".into()).spawn(move || {
            let restored = if write_history_image(&image.file(&folder, false), image, sequence) {
                if paste_target.is_some_and(paste_current_clipboard_to_window) {
                    ImageRestoreResult::Pasted
                } else {
                    ImageRestoreResult::Copied
                }
            } else {
                ImageRestoreResult::Failed
            };
            let _ = send.send(restored);
            on_finish();
        }).ok()?;
        Some(receive)
    }
}

pub enum ImageRestoreResult { Copied, Pasted, Failed }

fn write_history_image(
    path: &std::path::Path,
    image: ClipImage,
    sequence: Option<std::num::NonZeroU32>,
) -> bool {
    #[cfg(windows)]
    {
        use clipboard_win::{formats, raw, register_format, Clipboard};
        if !image.valid() || std::fs::metadata(path).map(|m| m.len()).ok() != Some(image.bytes) {
            return false;
        }
        let Ok(png) = std::fs::read(path) else { return false };
        let Some(rgba) = picture::decode_png(&png) else { return false };
        let dib = picture::encode_dib(&rgba);
        let Some(marker) = register_format(HISTORY_MARKER_FORMAT) else { return false };
        let Ok(_clipboard) = Clipboard::new_attempts(10) else { return false };
        // The user may have copied something else while the image was loading.
        if sequence.is_some() && raw::seq_num() != sequence {
            return false;
        }
        if raw::empty().is_err() || raw::set_without_clear(marker.get(), &[1]).is_err() {
            return false;
        }
        let dib_ok = raw::set_without_clear(formats::CF_DIBV5, &dib).is_ok();
        let png_ok = register_format("PNG").is_some_and(|id| raw::set_without_clear(id.get(), &png).is_ok());
        dib_ok || png_ok
    }
    #[cfg(not(windows))]
    {
        let _ = (path, image, sequence);
        false
    }
}

#[cfg(windows)]
const HISTORY_MARKER_FORMAT: &str = "Peeko.ClipboardHistoryCopy";

#[cfg(windows)]
const SENSITIVE_SELF_FORMAT: &str = "ExcludeClipboardContentFromMonitorProcessing";

#[cfg(windows)]
const CAN_INCLUDE_HISTORY_FORMAT: &str = "CanIncludeInClipboardHistory";

#[cfg(windows)]
const CAN_UPLOAD_CLOUD_FORMAT: &str = "CanUploadToCloudClipboard";

/// 从剪贴板历史回填复制（不会打乱列表顺序）。
pub fn copy_from_history(text: &str) -> bool {
    #[cfg(windows)]
    {
        use clipboard_win::{raw, register_format, Clipboard};
        let Some(fmt) = register_format(HISTORY_MARKER_FORMAT) else {
            return false;
        };
        let Ok(_clip) = Clipboard::new_attempts(10) else {
            return false;
        };
        raw::set_string(text).is_ok() && raw::set_without_clear(fmt.get(), &[1]).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        false
    }
}

/// 检查目标窗口所属进程是否以高于当前进程的完整性级别运行（例如管理员权限窗口），
/// Windows UIPI 会静默拦截发往提权窗口的 `SendInput`，提前识别即可给出明确提示。
pub fn target_has_higher_integrity(target_hwnd_raw: isize) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, HANDLE, HWND};
        use windows::Win32::Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
            TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};

        unsafe fn integrity_level(proc_h: HANDLE) -> (Option<u32>, bool) {
            let mut token = HANDLE::default();
            if OpenProcessToken(proc_h, TOKEN_QUERY, &mut token).is_err() {
                return (None, GetLastError() == ERROR_ACCESS_DENIED);
            }
            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut needed);
            if needed == 0 || needed > 4096 {
                let _ = CloseHandle(token);
                return (None, false);
            }
            let mut buf = vec![0u8; needed as usize];
            let ok = GetTokenInformation(
                token,
                TokenIntegrityLevel,
                Some(buf.as_mut_ptr() as *mut _),
                needed,
                &mut needed,
            )
            .is_ok();
            let _ = CloseHandle(token);
            if !ok {
                return (None, false);
            }
            let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
            let sid = label.Label.Sid;
            if sid.0.is_null() {
                return (None, false);
            }
            let count_ptr = GetSidSubAuthorityCount(sid);
            if count_ptr.is_null() || *count_ptr == 0 {
                return (None, false);
            }
            let rid_ptr = GetSidSubAuthority(sid, (*count_ptr as u32) - 1);
            if rid_ptr.is_null() {
                return (None, false);
            }
            (Some(*rid_ptr), false)
        }

        if target_hwnd_raw == 0 {
            return false;
        }
        let target = HWND(target_hwnd_raw as *mut _);
        if !IsWindow(target).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(target, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let (own_lvl, _) = integrity_level(GetCurrentProcess());
        let proc_h = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) => h,
            Err(_) => return GetLastError() == ERROR_ACCESS_DENIED,
        };
        let (tgt_lvl, denied) = integrity_level(proc_h);
        let _ = CloseHandle(proc_h);
        match (own_lvl, tgt_lvl) {
            (Some(own), Some(tgt)) => tgt > own,
            (_, None) => denied,
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = target_hwnd_raw;
        false
    }
}

/// 复制历史条目并尝试贴回上个外部前景窗口，区分「已贴回 / 仅复制 / 目标窗口提权受 UIPI 阻断 / 失败」。
pub fn paste_back_to_window_checked(target_hwnd_raw: isize, text: &str) -> PasteOutcome {
    if !copy_from_history(text) {
        return PasteOutcome::Failed;
    }
    if target_hwnd_raw == 0 {
        return PasteOutcome::CopiedOnly;
    }
    if target_has_higher_integrity(target_hwnd_raw) {
        return PasteOutcome::ElevatedTargetBlocked;
    }
    if paste_current_clipboard_to_window(target_hwnd_raw) {
        PasteOutcome::Pasted
    } else {
        PasteOutcome::CopiedOnly
    }
}

/// 复制历史条目并把焦点交还给上个外部前景窗口后触发 `Ctrl+V` 贴回。
pub fn paste_back_to_window(target_hwnd_raw: isize, text: &str) -> bool {
    paste_back_to_window_checked(target_hwnd_raw, text) == PasteOutcome::Pasted
}

fn paste_current_clipboard_to_window(target_hwnd_raw: isize) -> bool {
    #[cfg(windows)]
    {
        if target_hwnd_raw == 0 || target_has_higher_integrity(target_hwnd_raw) {
            return false;
        }
        std::thread::Builder::new()
            .name("pawkit-paste-back".into())
            .spawn(move || {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::System::Threading::GetCurrentProcessId;
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
                        KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
                        VK_SHIFT, VK_V,
                    };
                    use windows::Win32::UI::WindowsAndMessaging::{
                        GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow,
                        SetForegroundWindow, ShowWindow, SW_RESTORE,
                    };

                    let target = HWND(target_hwnd_raw as *mut _);
                    if !IsWindow(target).as_bool() {
                        return;
                    }
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(target, Some(&mut pid));
                    if pid == 0 || pid == GetCurrentProcessId() {
                        return;
                    }
                    // 等待用户松开 Shift/Ctrl/Alt/Win 修饰键（最多 240ms），避免 Ctrl+V 变成其它组合快捷键
                    let mod_keys = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
                    for _ in 0..16 {
                        let any_mod = mod_keys
                            .iter()
                            .any(|vk| (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0);
                        if !any_mod {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                    if IsIconic(target).as_bool() {
                        let _ = ShowWindow(target, SW_RESTORE);
                    }
                    if GetForegroundWindow() != target {
                        let _ = SetForegroundWindow(target);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(55));
                    if GetForegroundWindow() != target {
                        return;
                    }
                    let key_ev = |vk: VIRTUAL_KEY, up: bool| INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: vk,
                                dwFlags: if up {
                                    KEYEVENTF_KEYUP
                                } else {
                                    Default::default()
                                },
                                ..Default::default()
                            },
                        },
                    };
                    let inputs = [
                        key_ev(VK_CONTROL, false),
                        key_ev(VK_V, false),
                        key_ev(VK_V, true),
                        key_ev(VK_CONTROL, true),
                    ];
                    let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
                    // 若中途仅发送了部分按键事件，兜底发送抬起事件，绝不让目标窗口卡住 Ctrl 键
                    if sent > 0 && sent < inputs.len() as u32 {
                        let release = [key_ev(VK_V, true), key_ev(VK_CONTROL, true)];
                        let _ = SendInput(&release, std::mem::size_of::<INPUT>() as i32);
                    }
                }
            })
            .is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = target_hwnd_raw;
        false
    }
}

/// 复制敏感验证码（附带 `ExcludeClipboardContentFromMonitorProcessing`、
/// `CanIncludeInClipboardHistory = 0` 与 `CanUploadToCloudClipboard = 0`，不留进本机剪贴板历史或云剪贴板）。
pub fn copy_sensitive_otp(code: &str) -> bool {
    #[cfg(windows)]
    {
        use clipboard_win::{raw, register_format, Clipboard};
        let Ok(_clip) = Clipboard::new_attempts(10) else {
            return false;
        };
        let ok = raw::set_string(code).is_ok();
        if ok {
            if let Some(fmt) = register_format(SENSITIVE_SELF_FORMAT) {
                let _ = raw::set_without_clear(fmt.get(), &1u32.to_ne_bytes());
            }
            let disallow = 0u32.to_ne_bytes();
            if let Some(fmt) = register_format(CAN_INCLUDE_HISTORY_FORMAT) {
                let _ = raw::set_without_clear(fmt.get(), &disallow);
            }
            if let Some(fmt) = register_format(CAN_UPLOAD_CLOUD_FORMAT) {
                let _ = raw::set_without_clear(fmt.get(), &disallow);
            }
        }
        ok
    }
    #[cfg(not(windows))]
    {
        let _ = code;
        false
    }
}

#[cfg(windows)]
mod win {
    use super::{picture, ClipboardHistory, HISTORY_MARKER_FORMAT, MAX_CHARS};
    use chrono::Local;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WM_CLIPBOARDUPDATE: u32 = 0x031D;

    // The service clones own the stop handle. The listener owns only the shared signal.
    #[derive(Default)]
    pub struct StopHandle {
        pub signal: Arc<StopSignal>,
    }

    #[derive(Default)]
    pub struct StopSignal(Mutex<ListenerThread>);

    #[derive(Default)]
    struct ListenerThread {
        requested: bool,
        id: Option<u32>,
    }

    impl StopSignal {
        fn register(&self, id: u32) -> bool {
            let mut thread = self.0.lock().unwrap_or_else(|err| err.into_inner());
            if thread.requested {
                return false;
            }
            thread.id = Some(id);
            true
        }

        fn unregister(&self) {
            self.0.lock().unwrap_or_else(|err| err.into_inner()).id = None;
        }
    }

    impl Drop for StopHandle {
        fn drop(&mut self) {
            let mut thread = self.signal.0.lock().unwrap_or_else(|err| err.into_inner());
            thread.requested = true;
            if let Some(id) = thread.id {
                unsafe {
                    let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    struct ListenerState {
        history: Arc<Mutex<ClipboardHistory>>,
        enabled: Arc<AtomicBool>,
        ignored_apps: Arc<Mutex<Vec<String>>>,
        on_change: Box<dyn Fn() + Send>,
    }

    thread_local! {
        static STATE: RefCell<Option<ListenerState>> = const { RefCell::new(None) };
    }

    unsafe fn is_sensitive_clipboard() -> bool {
        let exclude = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
        if (exclude != 0 && IsClipboardFormatAvailable(exclude).is_ok())
            || (ignore != 0 && IsClipboardFormatAvailable(ignore).is_ok())
        {
            return true;
        }
        let can_hist = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if can_hist == 0 || IsClipboardFormatAvailable(can_hist).is_err() {
            return false;
        }
        let Ok(handle) = GetClipboardData(can_hist) else {
            return true;
        };
        let mem = HGLOBAL(handle.0);
        let ptr = GlobalLock(mem) as *const u32;
        if ptr.is_null() {
            return true;
        }
        let allowed = GlobalSize(mem) >= std::mem::size_of::<u32>()
            && std::ptr::read_unaligned(ptr) != 0;
        let _ = GlobalUnlock(mem);
        !allowed
    }

    enum CapturedClipboard {
        Text(String),
        Png(Vec<u8>),
        Dib(Vec<u8>),
    }

    unsafe fn read_bytes(format: u32, limit: usize) -> Option<Vec<u8>> {
        let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
        let len = GlobalSize(handle);
        if len == 0 || len > limit { return None; }
        let pointer = GlobalLock(handle).cast::<u8>();
        if pointer.is_null() { return None; }
        let data = std::slice::from_raw_parts(pointer, len).to_vec();
        let _ = GlobalUnlock(handle);
        Some(data)
    }

    unsafe fn read_safe_clipboard(
        hwnd: HWND,
        custom_ignored: &[String],
    ) -> Option<(CapturedClipboard, String)> {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(18));
        }
        if !opened { return None; }
        let value = (|| {
            if is_sensitive_clipboard() || IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok()
                || clipboard_win::register_format(HISTORY_MARKER_FORMAT)
                    .is_some_and(|id| IsClipboardFormatAvailable(id.get()).is_ok())
            {
                return None;
            }
            let foreground = window_exe_name(GetForegroundWindow());
            let owner = window_exe_name(GetClipboardOwner().unwrap_or_default());
            if super::is_excluded_source_app_with_custom(&foreground, custom_ignored)
                || super::is_excluded_source_app_with_custom(&owner, custom_ignored)
            {
                return None;
            }
            let source = if owner.is_empty() { foreground } else { owner };
            if let Some(bytes) = read_bytes(CF_UNICODETEXT.0 as u32, MAX_CHARS * 4 + 2) {
                let unicode: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_le_bytes(pair))
                    .take_while(|&ch| ch != 0).collect();
                let text = String::from_utf16_lossy(&unicode);
                if !text.trim().is_empty() { return Some((CapturedClipboard::Text(text), source)); }
            }
            for name in ["PNG", "image/png"] {
                if let Some(bytes) = clipboard_win::register_format(name)
                    .and_then(|id| read_bytes(id.get(), picture::MAX_PNG_BYTES))
                    .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
                {
                    return Some((CapturedClipboard::Png(bytes), source));
                }
            }
            for format in [CF_DIBV5, CF_DIB] {
                if let Some(bytes) = read_bytes(format.0 as u32, picture::MAX_DIB_BYTES) {
                    return Some((CapturedClipboard::Dib(bytes), source));
                }
            }
            None
        })();
        let _ = CloseClipboard();
        value
    }

    unsafe fn window_exe_name(fg: HWND) -> String {
        if fg.0.is_null() {
            return String::new();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return String::new();
        }
        let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_h);
        if !ok || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit('\\').next().unwrap_or("").to_string()
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLIPBOARDUPDATE {
            STATE.with(|st| {
                if let Some(s) = st.borrow().as_ref() {
                    if s.enabled.load(Ordering::Relaxed) {
                        let custom = s
                            .ignored_apps
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let Some((value, source)) = read_safe_clipboard(hwnd, &custom) else { return };
                        let now = Local::now();
                        let changed = match value {
                            CapturedClipboard::Text(text) => s.history.lock().map(|mut history| {
                                history.push_text(&text, &now.format("%H:%M").to_string(), &source, Some(now.timestamp()))
                            }).unwrap_or(false),
                            image => {
                                let rgba = match image {
                                    CapturedClipboard::Png(bytes) => picture::decode_png(&bytes),
                                    CapturedClipboard::Dib(bytes) => picture::decode_dib(&bytes),
                                    CapturedClipboard::Text(_) => unreachable!(),
                                };
                                rgba.and_then(|rgba| picture::encode_picture(&rgba)).is_some_and(|encoded| {
                                    s.enabled.load(Ordering::Relaxed)
                                        && s.history.lock().map(|mut history| history.push_picture(encoded, now, &source)).unwrap_or(false)
                                })
                            }
                        };
                        if changed { (s.on_change)(); }
                    }
                }
            });
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    pub fn run_listener(
        history: Arc<Mutex<ClipboardHistory>>,
        enabled: Arc<AtomicBool>,
        ignored_apps: Arc<Mutex<Vec<String>>>,
        on_change: Box<dyn Fn() + Send>,
        stop: &StopSignal,
    ) -> windows::core::Result<()> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class = w!("PawkitClipboardWatcher");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: class,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                hinst,
                None,
            )?;
            if !stop.register(GetCurrentThreadId()) {
                let _ = DestroyWindow(hwnd);
                return Ok(());
            }
            STATE.with(|s| {
                *s.borrow_mut() = Some(ListenerState {
                    history,
                    enabled,
                    ignored_apps,
                    on_change,
                })
            });
            let listening = AddClipboardFormatListener(hwnd);
            if listening.is_ok() {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = RemoveClipboardFormatListener(hwnd);
            }
            stop.unregister();
            let _ = DestroyWindow(hwnd);
            STATE.with(|s| *s.borrow_mut() = None);
            listening
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn last_clipboard_service_clone_stops_its_listener() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct ExitSignal(mpsc::Sender<()>);
        impl Drop for ExitSignal {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }

        let (closed, exited) = mpsc::channel();
        let remaining: Vec<_> = (0..16)
            .map(|_| {
                let signal = ExitSignal(closed.clone());
                let service = SafeClipboardService::start(false, move || {
                    let _ = &signal;
                });
                service.clone()
            })
            .collect();
        assert_eq!(exited.try_recv(), Err(mpsc::TryRecvError::Empty));
        drop(remaining);
        for _ in 0..16 {
            exited.recv_timeout(Duration::from_secs(3)).unwrap();
        }
    }

    #[test]
    fn clipboard_pictures_survive_restart_and_clean_up_with_history() {
        let folder = std::env::temp_dir().join(format!("peeko-clip-picture-{}-{}", std::process::id(), chrono::Local::now().timestamp_millis()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("clipboard.json");
        std::fs::write(&path, r#"[{"text":"旧记录","at":"08:35","pinned":true}]"#).unwrap();
        let mut history = ClipboardHistory::load_from(path.clone());
        let rgba = image::RgbaImage::from_pixel(339, 219, image::Rgba([64, 140, 255, 255]));
        let now = chrono::Local::now();
        assert!(history.push_image(&rgba, now, "SnippingTool.exe"));
        assert!(!history.push_image(&rgba, now, "SnippingTool.exe"));
        let mut history = ClipboardHistory::load_from(path.clone());
        let img = history.items[0].image.unwrap();
        let directory = history.image_folder().unwrap();
        assert_eq!((img.width, img.height), (339, 219));
        assert_eq!(history.items[0].time_label(now.timestamp() + 124), "2 分钟前");
        assert_eq!(history.items[1].time_label(now.timestamp()), "08:35");
        assert!(img.file(&directory, true).is_file());
        assert!(history.toggle_pin(0));
        history.clear_recent();
        assert!(img.file(&directory, false).is_file());
        history.remove(0);
        assert!(!img.file(&directory, false).exists());
        assert!(!img.file(&directory, true).exists());
        assert_eq!(ClipboardHistory::load_from(path.clone()).items[0].text, "旧记录");
        std::fs::remove_dir(directory).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn clipboard_dedupes_pins_and_previews_cleanly() {
        let mut h = ClipboardHistory::default();
        assert!(!h.push("   \n\t ", "10:00"));
        assert!(h.push("进宝猫粮单号", "10:01"));
        assert!(h.push("下午三点周会链接", "10:02"));
        assert!(!h.push("下午三点周会链接", "10:03"));
        assert_eq!(h.items.len(), 2);
        assert!(h.toggle_pin(1));
        h.clear_recent();
        assert_eq!(h.items.len(), 1);
        assert_eq!(h.items[0].text, "进宝猫粮单号");
        assert_eq!(
            preview_single_line("第一行\n  第二行\t第三行", 10),
            "第一行 第二行 第三…"
        );
    }

    #[test]
    fn classifies_clipboard_types_and_exclusions_cleanly() {
        assert_eq!(classify_clip_text(" #9CB9FF "), ClipKind::Color(156, 185, 255));
        assert_eq!(classify_clip_text("#f60"), ClipKind::Color(255, 102, 0));
        assert_eq!(
            classify_clip_text("https://github.com/ToddHu621/pawkit"),
            ClipKind::Url { host_end: 18 }
        );
        assert_eq!(
            classify_clip_text("fn demo() {\n    return 42;\n}"),
            ClipKind::Code
        );
        assert_eq!(classify_clip_text("今天记得给进宝添猫粮"), ClipKind::Text);
        assert_eq!(clip_line_count("第一行\n第二行\n第三行\n"), 3);
        assert!(is_excluded_source_app("1Password.exe"));
        assert!(is_excluded_source_app("bitwarden.exe"));
        assert!(!is_excluded_source_app("WeChat.exe"));

        let mut h = ClipboardHistory::default();
        assert!(h.push_with_source("hello", "12:00", "Code.exe"));
        assert_eq!(h.items[0].source_app, "Code.exe");

        let custom = vec!["mstsc.exe".to_string(), "TeamViewer".to_string()];
        assert!(is_excluded_source_app_with_custom("MSTSC.EXE", &custom));
        assert!(is_excluded_source_app_with_custom("TeamViewer.exe", &custom));
        assert!(!is_excluded_source_app_with_custom("notepad.exe", &custom));

        let now = 1_800_000_000i64;
        h.items = vec![
            ClipEntry {
                text: "recent".into(),
                at: "10:00".into(),
                pinned: false,
                source_app: String::new(),
                image: None,
                copied_at: Some(now - 3600),
            },
            ClipEntry {
                text: "old-unpinned".into(),
                at: "10:00".into(),
                pinned: false,
                source_app: String::new(),
                image: None,
                copied_at: Some(now - 10 * 86_400),
            },
            ClipEntry {
                text: "old-pinned".into(),
                at: "10:00".into(),
                pinned: true,
                source_app: String::new(),
                image: None,
                copied_at: Some(now - 40 * 86_400),
            },
        ];
        assert!(h.prune_expired(7, now));
        assert_eq!(h.items.len(), 2);
        assert!(h.items.iter().any(|e| e.text == "recent"));
        assert!(h.items.iter().any(|e| e.text == "old-pinned"));
    }

    #[test]
    fn plugin_meta_matches_clipboard_contract() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "clipboard");
        assert_eq!(meta.name, "安全剪贴板");
        assert_eq!(meta.category, PluginCategory::Efficiency);
        assert_eq!(meta.origin, PluginOrigin::Builtin);
        assert!(meta.has_panel);
        assert!(!meta.has_capsule);
        assert!(meta.has_settings);
    }
}
