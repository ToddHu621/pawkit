//! 零隐私、零卡死通讯软件提醒与后台安全唤起引擎：
//! - 严苛校验发布者签名（腾讯 / 飞书字节 / 阿里钉钉）与主窗口类名样式，剔除 `WeChatAppEx.exe` 及阴影辅助窗；
//! - 绝不在 UI 主线程同步调用 `ShowWindow`，绝不对隐藏的微信 Qt/3.x 窗口或 QQ 辅助窗调用 `SW_SHOW`（彻底根治微信白屏卡死）；
//! - 唤起任务统一投递至单槽位有界后台通道 `MESSENGER_OPEN`：可见/最小化主窗走 `ShowWindowAsync(SW_RESTORE)`，
//!   缩入系统托盘的微信通过 `CUIAutomation8` 无障碍接口按压对应账号托盘图标（支持多开账号归属与自动隐藏/折叠区任务栏）；
//! - 按账号维护未读队列，用户手动切去对应聊天窗口（如 Alt+Tab）时自动消退提醒并重置闪烁合并器。

#[cfg(windows)]
use pawkit_core::fs_util::config_dir;
#[cfg(windows)]
use pawkit_core::runtime::{append_log, MESSENGER_OPEN};
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::{Arc, Mutex};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "messenger".into(),
        name: "聊天消息守护".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "微信、企业微信、飞书、钉钉与 QQ 未读消息闪烁感知与快捷唤起".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::SystemGuard,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: false,
        has_capsule: false,
        has_settings: true,
        keywords: vec![
            "messenger".into(),
            "wechat".into(),
            "chat".into(),
            "微信".into(),
            "消息".into(),
            "聊天".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessengerClient {
    WeChat,
    WeCom,
    Feishu,
    DingTalk,
    Qq,
}

impl MessengerClient {
    pub const ALL: [Self; 5] = [
        Self::WeChat,
        Self::WeCom,
        Self::Feishu,
        Self::DingTalk,
        Self::Qq,
    ];

    pub const OFFICE: [Self; 3] = [Self::WeCom, Self::Feishu, Self::DingTalk];

    pub fn id(self) -> &'static str {
        match self {
            Self::WeChat => "wechat",
            Self::WeCom => "wecom",
            Self::Feishu => "feishu",
            Self::DingTalk => "dingtalk",
            Self::Qq => "qq",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WeChat => "微信",
            Self::WeCom => "企业微信",
            Self::Feishu => "飞书",
            Self::DingTalk => "钉钉",
            Self::Qq => "QQ",
        }
    }

    pub fn process_names(self) -> &'static [&'static str] {
        match self {
            // 严禁包含 WeChatAppEx.exe（小程序/内置浏览器渲染子进程），否则唤起会命中内部无边框容器导致卡死
            Self::WeChat => &["Weixin.exe", "WeChat.exe"],
            Self::WeCom => &["WXWork.exe"],
            Self::Feishu => &["Feishu.exe", "Lark.exe"],
            Self::DingTalk => &["DingTalk.exe"],
            Self::Qq => &["QQ.exe"],
        }
    }

    pub fn publishers(self) -> &'static [&'static str] {
        match self {
            Self::WeChat | Self::WeCom | Self::Qq => &["tencent"],
            Self::Feishu => &["beijing feishu technology", "bytedance", "lark"],
            Self::DingTalk => &["alibaba", "dingtalk"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UnreadItem {
    pub client: MessengerClient,
    pub pid: u32,
    pub window: isize,
}

impl UnreadItem {
    pub const fn unidentified(client: MessengerClient) -> Self {
        Self {
            client,
            pid: 0,
            window: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackedTarget {
    pub unread: UnreadItem,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    Busy,
    Exited,
    Unidentified,
    Unavailable,
    Failed(String),
}

impl OpenError {
    pub fn user_message(&self, client: MessengerClient) -> String {
        match self {
            Self::Busy => "正在打开消息窗口，请稍候~".into(),
            Self::Exited => format!("{}账号已退出", client.name()),
            Self::Unidentified => format!("多窗口并存，请从任务栏打开{}", client.name()),
            Self::Unavailable => format!("请从任务栏或托盘打开{}", client.name()),
            Self::Failed(msg) => msg.clone(),
        }
    }
}

/// 微信全局「打开/隐藏微信」快捷键组合（默认 `Ctrl+Alt+W`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WeChatHotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub vk: u16,
}

impl WeChatHotkey {
    pub const fn default_ctrl_alt_w() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            vk: b'W' as u16,
        }
    }

    pub fn format(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if self.win {
            parts.push("Win".into());
        }
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.alt {
            parts.push("Alt".into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        if let Some(key) = Self::format_vk(self.vk) {
            parts.push(key);
        }
        parts.join("+")
    }

    fn format_vk(vk: u16) -> Option<String> {
        match vk {
            0x41..=0x5A | 0x30..=0x39 => Some(((vk as u8) as char).to_string()),
            0x70..=0x7B => Some(format!("F{}", vk - 0x70 + 1)),
            _ => None,
        }
    }
}

/// 解析微信全局快捷键字符串（不区分大小写，如 `"Ctrl+Alt+W"`、`"Alt+Shift+Q"`、`"Ctrl+Shift+F1"`、`"Win+Alt+W"`）。
/// 要求至少包含一个修饰键（`Ctrl`/`Alt`/`Shift`/`Win`）和一个有效主键（`A-Z`、`0-9` 或 `F1-F12`）；空串或非法格式返回 `None`。
pub fn parse_wechat_hotkey(raw: &str) -> Option<WeChatHotkey> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut vk: Option<u16> = None;

    for token in trimmed.split('+') {
        let part = token.trim();
        if part.is_empty() {
            return None;
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => {
                if ctrl {
                    return None;
                }
                ctrl = true;
            }
            "alt" | "menu" => {
                if alt {
                    return None;
                }
                alt = true;
            }
            "shift" => {
                if shift {
                    return None;
                }
                shift = true;
            }
            "win" | "windows" | "super" | "meta" => {
                if win {
                    return None;
                }
                win = true;
            }
            _ => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(parse_hotkey_vk(part)?);
            }
        }
    }

    if !(ctrl || alt || shift || win) {
        return None;
    }
    Some(WeChatHotkey {
        ctrl,
        alt,
        shift,
        win,
        vk: vk?,
    })
}

fn parse_hotkey_vk(token: &str) -> Option<u16> {
    let bytes = token.as_bytes();
    if bytes.len() == 1 {
        let b = bytes[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
        return None;
    }
    if (bytes.len() == 2 || bytes.len() == 3) && (bytes[0] == b'F' || bytes[0] == b'f') {
        let num_str = &token[1..];
        if !num_str.starts_with('0') && num_str.bytes().all(|b| b.is_ascii_digit()) {
            let n: u16 = num_str.parse().ok()?;
            if (1..=12).contains(&n) {
                return Some(0x70 + (n - 1));
            }
        }
    }
    None
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WeChatWakePlan {
    /// 已有可见或最小化主窗口：直接安全恢复/置前，严禁发送切换热键（否则会把微信隐藏）。
    RestoreExisting,
    /// 微信缩入托盘 + 配置了有效全局热键：先通过热键唤醒并校验 280ms，未现身时按需静默回退托盘。
    HotkeyThenFallback {
        hotkey: WeChatHotkey,
        tray_fallback: bool,
    },
    /// 微信缩入托盘 + 无热键 + 允许托盘：直接走托盘无障碍点击路径。
    TrayOnly,
    /// 微信缩入托盘 + 无热键 + 禁止托盘：返回提示让用户手动打开。
    Unavailable,
}

#[cfg(any(windows, test))]
pub(crate) fn plan_wechat_wake(
    has_existing_main_window: bool,
    hotkey: Option<WeChatHotkey>,
    allow_tray: bool,
) -> WeChatWakePlan {
    if has_existing_main_window {
        WeChatWakePlan::RestoreExisting
    } else if let Some(hotkey) = hotkey {
        WeChatWakePlan::HotkeyThenFallback {
            hotkey,
            tray_fallback: allow_tray,
        }
    } else if allow_tray {
        WeChatWakePlan::TrayOnly
    } else {
        WeChatWakePlan::Unavailable
    }
}

#[cfg(any(windows, test))]
pub(crate) fn execute_hidden_wechat_wake<FHotkey, FTray>(
    hotkey: Option<WeChatHotkey>,
    allow_tray: bool,
    try_hotkey: FHotkey,
    try_tray: FTray,
) -> Result<(), OpenError>
where
    FHotkey: FnOnce(WeChatHotkey) -> bool,
    FTray: FnOnce() -> Result<(), OpenError>,
{
    match plan_wechat_wake(false, hotkey, allow_tray) {
        WeChatWakePlan::HotkeyThenFallback {
            hotkey,
            tray_fallback,
        } => {
            if try_hotkey(hotkey) {
                return Ok(());
            }
            if tray_fallback {
                try_tray()
            } else {
                Err(OpenError::Failed("请从任务栏或托盘打开微信".into()))
            }
        }
        WeChatWakePlan::TrayOnly => try_tray(),
        WeChatWakePlan::Unavailable => Err(OpenError::Failed("请从任务栏或托盘打开微信".into())),
        WeChatWakePlan::RestoreExisting => unreachable!(),
    }
}

/// 合并同一窗口 5 秒内的重复任务栏闪烁脉冲；确认查看后立即清除以便收起后新消息立刻响应。
#[derive(Default)]
struct Burst {
    last: Option<Instant>,
    window: isize,
}

impl Burst {
    fn attention(&mut self, now: Instant, window: isize) -> bool {
        let changed = self.window != window;
        self.window = window;
        self.last
            .replace(now)
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(5))
            || changed
    }
}

pub fn normalized_path(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_lowercase()
}

pub fn publisher_allowed_for(
    client: MessengerClient,
    file_name: &str,
    company: &str,
) -> bool {
    let company_lower = company.to_lowercase();
    client
        .process_names()
        .iter()
        .any(|n| n.eq_ignore_ascii_case(file_name))
        && client
            .publishers()
            .iter()
            .any(|pub_kw| company_lower.contains(pub_kw))
}

#[cfg(windows)]
fn trace_event(line: impl AsRef<str>) {
    append_log(
        &config_dir().join("diagnostics"),
        "messenger-events",
        line.as_ref(),
    );
}

#[cfg(not(windows))]
fn trace_event(_line: impl AsRef<str>) {}

#[cfg(windows)]
mod qq_toasts;

#[cfg(windows)]
mod win_impl {
    use super::*;
    use windows::core::{w, Interface, Owned, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, BOOL, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME, HANDLE, HWND,
        LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        MONITOR_DEFAULTTONULL,
    };
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
    };
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, GetProcessTimes, OpenProcess,
        OpenProcessToken, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    use windows::Win32::UI::Accessibility::*;
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::Shell::{
        SHAppBarMessage, Shell_NotifyIconGetRect, ABM_GETSTATE, APPBARDATA, NOTIFYICONIDENTIFIER,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    const HSHELL_FLASH_CODE: usize = 0x8006;
    const HSHELL_WINDOWACTIVATED_CODE: usize = 4;
    const HSHELL_RUDEAPPACTIVATED_CODE: usize = 0x8004;

    pub(crate) fn frame_style(class: &str, style: u32, extended: u32) -> bool {
        let frame = (WS_SYSMENU | WS_MINIMIZEBOX).0;
        let resizable = (WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX).0;
        (style & frame == frame
            || (class.starts_with("Qt") || class == "Chrome_WidgetWin_1")
                && style & resizable == resizable)
            && extended & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 == 0
    }

    pub(crate) fn client_main_frame(
        client: MessengerClient,
        class: &str,
        style: u32,
        extended: u32,
    ) -> bool {
        if style & WS_CHILD.0 != 0 || extended & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
            return false;
        }
        match client {
            MessengerClient::WeChat => {
                (class == "WeChatMainWndForPC"
                    || (class.starts_with("Qt") && class.ends_with("QWindowIcon")))
                    && frame_style(class, style, extended)
            }
            MessengerClient::WeCom => class == "WeWorkWindow",
            MessengerClient::Feishu => {
                class == "Chrome_WidgetWin_1" && frame_style(class, style, extended)
            }
            MessengerClient::DingTalk => {
                (class == "StandardFrame_DingTalk"
                    || (class.starts_with("Qt") && class.ends_with("QWindowIcon")))
                    && frame_style(class, style, extended)
            }
            MessengerClient::Qq => {
                matches!(class, "Chrome_WidgetWin_1" | "TXGuiFoundation")
                    && frame_style(class, style, extended)
            }
        }
    }

    pub(crate) fn registry_string(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut data = [0u16; 2048];
        let mut size = (data.len() * 2) as u32;
        unsafe {
            RegGetValueW(
                root,
                key,
                name,
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        let length = data.iter().position(|c| *c == 0).unwrap_or(data.len());
        Some(String::from_utf16_lossy(&data[..length]))
    }

    fn protocol_wechat_exe(command: &str) -> Option<PathBuf> {
        let command = command.trim();
        let exe = if let Some(quoted) = command.strip_prefix('"') {
            quoted.split_once('"')?.0
        } else {
            command
                .strip_suffix(" \"%1\"")
                .or_else(|| command.strip_suffix(" %1"))
                .unwrap_or(command)
        };
        let path = PathBuf::from(exe);
        let name = path.file_name()?.to_str()?;
        (path.is_absolute()
            && (name.eq_ignore_ascii_case("Weixin.exe")
                || name.eq_ignore_ascii_case("WeChat.exe")))
        .then_some(path)
    }

    pub(crate) fn client_paths(client: MessengerClient) -> Vec<String> {
        match client {
            MessengerClient::WeChat => {
                let mut raw = Vec::new();
                for (key, exe) in [
                    (w!("Software\\Tencent\\Weixin"), "Weixin.exe"),
                    (w!("Software\\Tencent\\WeChat"), "WeChat.exe"),
                ] {
                    if let Some(folder) = registry_string(HKEY_CURRENT_USER, key, w!("InstallPath"))
                    {
                        raw.push(PathBuf::from(folder).join(exe));
                    }
                }
                if let Some(p) = registry_string(
                    HKEY_CLASSES_ROOT,
                    w!("weixin\\shell\\open\\command"),
                    PCWSTR::null(),
                )
                .and_then(|c| protocol_wechat_exe(&c))
                {
                    raw.push(p);
                }
                let mut out: Vec<String> = raw
                    .into_iter()
                    .filter(|p| p.is_absolute() && p.is_file())
                    .filter_map(|p| p.canonicalize().ok())
                    .map(|p| normalized_path(&p.to_string_lossy()))
                    .collect();
                out.extend(["*weixin.exe".to_string(), "*wechat.exe".to_string()]);
                out
            }
            MessengerClient::Qq => {
                let mut raw = Vec::new();
                for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
                    for key in [
                        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\QQ"),
                        w!("Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\QQ"),
                    ] {
                        if let Some(icon) = registry_string(root, key, w!("DisplayIcon")) {
                            let exe = icon
                                .rsplit_once(',')
                                .filter(|(_, idx)| idx.trim().parse::<i32>().is_ok())
                                .map_or(icon.as_str(), |(p, _)| p);
                            raw.push(PathBuf::from(exe.trim().trim_matches('"')));
                        }
                    }
                }
                if let Some(cmd) = registry_string(
                    HKEY_CLASSES_ROOT,
                    w!("tencent\\shell\\open\\command"),
                    PCWSTR::null(),
                ) {
                    let helper = cmd.trim().trim_start_matches('"').split('"').next().unwrap_or("");
                    let hp = std::path::Path::new(helper);
                    if hp.is_absolute()
                        && hp
                            .file_name()
                            .is_some_and(|n| n.eq_ignore_ascii_case("timwp.exe"))
                    {
                        if let Some(vers) = hp.ancestors().find(|p| {
                            p.file_name()
                                .is_some_and(|n| n.eq_ignore_ascii_case("versions"))
                        }) {
                            if let Some(root_dir) = vers.parent() {
                                raw.push(root_dir.join("QQ.exe"));
                            }
                        }
                    }
                }
                let mut out: Vec<String> = raw
                    .into_iter()
                    .filter(|p| {
                        p.is_absolute()
                            && p.file_name()
                                .is_some_and(|n| n.eq_ignore_ascii_case("QQ.exe"))
                            && p.is_file()
                    })
                    .filter_map(|p| p.canonicalize().ok())
                    .map(|p| normalized_path(&p.to_string_lossy()))
                    .collect();
                out.push("*qq.exe".into());
                out
            }
            MessengerClient::WeCom | MessengerClient::Feishu | MessengerClient::DingTalk => client
                .process_names()
                .iter()
                .map(|n| format!("*{}", n.to_ascii_lowercase()))
                .collect(),
        }
    }

    pub(crate) fn company_name(path: &str) -> String {
        const MAX_COMPANY_NAME_CACHE: usize = 64;
        static CACHE: Mutex<Option<(HashMap<String, (String, u64)>, u64)>> = Mutex::new(None);
        if let Ok(mut guard) = CACHE.lock() {
            if let Some((map, seq)) = guard.as_mut() {
                if let Some((cached, last_used)) = map.get_mut(path) {
                    *seq = seq.saturating_add(1);
                    *last_used = *seq;
                    return cached.clone();
                }
            }
        }
        let fetched = unsafe {
            (|| -> Option<String> {
                let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
                let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
                if size == 0 {
                    return None;
                }
                let mut data = vec![0u8; size as usize];
                GetFileVersionInfoW(PCWSTR(wide.as_ptr()), 0, size, data.as_mut_ptr().cast())
                    .ok()?;
                let mut ptr = std::ptr::null_mut();
                let mut len = 0u32;
                if !VerQueryValueW(
                    data.as_ptr().cast(),
                    w!("\\VarFileInfo\\Translation"),
                    &mut ptr,
                    &mut len,
                )
                .as_bool()
                    || len < 4
                {
                    return None;
                }
                let trans = *(ptr as *const [u16; 2]);
                let key: Vec<u16> = format!(
                    "\\StringFileInfo\\{:04x}{:04x}\\CompanyName",
                    trans[0], trans[1]
                )
                .encode_utf16()
                .chain(Some(0))
                .collect();
                if !VerQueryValueW(
                    data.as_ptr().cast(),
                    PCWSTR(key.as_ptr()),
                    &mut ptr,
                    &mut len,
                )
                .as_bool()
                    || len == 0
                {
                    return None;
                }
                let slice = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                Some(
                    String::from_utf16_lossy(slice)
                        .trim_end_matches('\0')
                        .to_string(),
                )
            })()
        }
        .unwrap_or_default();

        if let Ok(mut guard) = CACHE.lock() {
            let (map, seq) = guard.get_or_insert_with(|| (HashMap::new(), 0));
            *seq = seq.saturating_add(1);
            let tick = *seq;
            if map.len() >= MAX_COMPANY_NAME_CACHE && !map.contains_key(path) {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, (_, ts))| *ts)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
                }
            }
            map.insert(path.to_string(), (fetched.clone(), tick));
        }
        fetched
    }

    pub(crate) fn path_allowed_for(
        client: MessengerClient,
        image_norm: &str,
        paths: &[String],
    ) -> bool {
        if paths.iter().any(|p| p == image_norm) {
            return true;
        }
        let file = image_norm.rsplit('\\').next().unwrap_or(image_norm);
        paths
            .iter()
            .any(|p| p.strip_prefix('*').is_some_and(|name| name == file))
            && publisher_allowed_for(client, file, &company_name(image_norm))
    }

    pub(crate) fn window_pid(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        if !hwnd.0.is_null() {
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
        }
        pid
    }

    pub(crate) fn class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    pub(crate) unsafe fn process_image_path(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 2048];
        let mut len = buf.len() as u32;
        let res = QueryFullProcessImageNameW(
            proc,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(proc);
        res.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }

    pub(crate) unsafe fn process_image_norm(pid: u32) -> Option<String> {
        process_image_path(pid).map(|p| normalized_path(&p))
    }

    pub(crate) unsafe fn pid_matches_client(
        pid: u32,
        client: MessengerClient,
        paths: &[String],
    ) -> bool {
        process_image_norm(pid).is_some_and(|img| path_allowed_for(client, &img, paths))
    }

    pub(crate) unsafe fn matches_client(
        hwnd: HWND,
        client: MessengerClient,
        paths: &[String],
    ) -> bool {
        pid_matches_client(window_pid(hwnd), client, paths)
    }

    pub(crate) fn identify_window_client(
        hwnd: HWND,
        all_paths: &[(MessengerClient, Vec<String>)],
    ) -> Option<MessengerClient> {
        let pid = window_pid(hwnd);
        let img = unsafe { process_image_norm(pid) }?;
        for (client, paths) in all_paths {
            if path_allowed_for(*client, &img, paths) {
                return Some(*client);
            }
        }
        None
    }

    pub(crate) unsafe fn visible_main_frame(hwnd: HWND, client: MessengerClient) -> bool {
        if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
            return false;
        }
        client_main_frame(
            client,
            &class_name(hwnd),
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        )
    }

    pub(crate) unsafe fn usable_main_frame(hwnd: HWND, client: MessengerClient) -> bool {
        if !visible_main_frame(hwnd, client) {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            4,
        )
        .is_ok()
            && cloaked != 0
        {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            return true;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).is_ok()
            && r.right - r.left >= 300
            && r.bottom - r.top >= 300
            && !MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).0.is_null()
    }

    const DINGTALK_FRAME: &str = "StandardFrame_DingTalk";
    const FEISHU_TITLES: [&str; 3] = ["飞书", "Feishu", "Lark"];
    const FEISHU_FRAME: &str = "Chrome_WidgetWin_1";

    /// 最小化时按恢复尺寸（`GetWindowPlacement`）检查，排除任何状态下不足 300×300 的小弹窗。
    pub(crate) unsafe fn window_sized(hwnd: HWND) -> bool {
        let mut rect = RECT::default();
        if IsIconic(hwnd).as_bool() {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut placement).is_err() {
                return false;
            }
            rect = placement.rcNormalPosition;
        } else if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        rect.right - rect.left >= 300 && rect.bottom - rect.top >= 300
    }

    /// 钉钉 9.x 的 Qt 主窗口无系统标题栏，但具备完整窗口控制样式；同进程的隐藏 Qt 对话框带 `WS_CAPTION`。
    pub(crate) fn dingtalk_frameless_main_style(style: u32) -> bool {
        let frame = (WS_POPUP | WS_SYSMENU | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
        style & (frame | WS_CAPTION.0) == frame
    }

    /// 优先选择可见 Qt 主窗口；全部隐藏（收进托盘）时仅优先无标题栏的主窗口样式，避免被隐藏对话框干扰。
    unsafe fn has_preferred_dingtalk_qt(pid: u32, visible_only: bool) -> bool {
        struct Search {
            pid: u32,
            visible_only: bool,
            found: bool,
        }
        unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if window_pid(window) == search.pid && GetWindow(window, GW_OWNER).is_err() {
                let cls = class_name(window);
                let style = GetWindowLongW(window, GWL_STYLE) as u32;
                let ex = GetWindowLongW(window, GWL_EXSTYLE) as u32;
                if cls.starts_with("Qt")
                    && cls.ends_with("QWindowIcon")
                    && (IsWindowVisible(window).as_bool()
                        || (!search.visible_only && dingtalk_frameless_main_style(style)))
                    && client_main_frame(MessengerClient::DingTalk, &cls, style, ex)
                    && window_sized(window)
                {
                    search.found = true;
                    return false.into();
                }
            }
            true.into()
        }
        let mut search = Search {
            pid,
            visible_only,
            found: false,
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        search.found
    }

    /// 新版钉钉主窗口为 `StandardFrame_DingTalk` 且满足主窗口尺寸；同进程中的 Qt 窗口仅为对话框，不计作第二个主窗口。
    unsafe fn has_dingtalk_frame(pid: u32) -> bool {
        struct Search {
            pid: u32,
            found: bool,
        }
        unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if window_pid(window) == search.pid
                && class_name(window) == DINGTALK_FRAME
                && GetWindow(window, GW_OWNER).is_err()
                && client_main_frame(
                    MessengerClient::DingTalk,
                    DINGTALK_FRAME,
                    GetWindowLongW(window, GWL_STYLE) as u32,
                    GetWindowLongW(window, GWL_EXSTYLE) as u32,
                )
                && window_sized(window)
            {
                search.found = true;
                return false.into();
            }
            true.into()
        }
        let mut search = Search { pid, found: false };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        search.found
    }

    /// 钉钉 9.x 扫码前的竖版登录窗（固定尺寸无边框弹窗，实测宽高比约 600:798），登录成功后另建主窗口。
    unsafe fn dingtalk_login_window(window: HWND) -> bool {
        let cls = class_name(window);
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let fixed_popup = (WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN | WS_MINIMIZEBOX).0;
        if !cls.starts_with("Qt")
            || !cls.ends_with("QWindowIcon")
            || GetWindowLongW(window, GWL_EXSTYLE) != 0
            || style & !(WS_VISIBLE | WS_MINIMIZE).0 != fixed_popup
        {
            return false;
        }
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(window, &mut placement).is_err() {
            return false;
        }
        let rect = placement.rcNormalPosition;
        let (width, height) = (
            i64::from(rect.right - rect.left),
            i64::from(rect.bottom - rect.top),
        );
        width > 0 && (height * 600 - width * 798).abs() <= 1200
    }

    pub(crate) fn feishu_title(title: &str) -> bool {
        FEISHU_TITLES
            .iter()
            .any(|name| name.eq_ignore_ascii_case(title.trim()))
    }

    pub(crate) fn window_title(hwnd: HWND) -> String {
        let mut text = [0u16; 256];
        let n = unsafe { GetWindowTextW(hwnd, &mut text) }.max(0) as usize;
        String::from_utf16_lossy(&text[..n])
    }

    unsafe fn feishu_frame(hwnd: HWND) -> bool {
        class_name(hwnd) == FEISHU_FRAME
            && GetWindow(hwnd, GW_OWNER).is_err()
            && client_main_frame(
                MessengerClient::Feishu,
                FEISHU_FRAME,
                GetWindowLongW(hwnd, GWL_STYLE) as u32,
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            )
    }

    /// 同进程内唯一一个以应用名为标题且满足主窗口尺寸的飞书主窗口；不存在或存在多个时不猜。
    pub(crate) unsafe fn feishu_main_frame(pid: u32) -> Option<HWND> {
        struct Search {
            pid: u32,
            found: Vec<HWND>,
        }
        unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if window_pid(window) == search.pid
                && feishu_frame(window)
                && feishu_title(&window_title(window))
                && window_sized(window)
            {
                search.found.push(window);
            }
            true.into()
        }
        let mut search = Search {
            pid,
            found: Vec::new(),
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        match search.found.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// 飞书「在独立窗口打开」的会话/文档窗闪动时，归属到同进程的唯一主窗口，不跨账号。
    pub(crate) unsafe fn feishu_owner(hwnd: HWND) -> Option<HWND> {
        if !feishu_frame(hwnd) || feishu_title(&window_title(hwnd)) {
            return None;
        }
        feishu_main_frame(window_pid(hwnd))
    }

    /// 办公客户端闪动无法对应到唯一主窗口时写入诊断日志：仅记录类名、样式、尺寸、可见/最小化状态，绝不记录标题。
    pub(crate) fn describe_process_windows(client: MessengerClient, pid: u32) -> String {
        unsafe {
            struct Search {
                pid: u32,
                windows: Vec<HWND>,
            }
            unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
                let search = &mut *(data.0 as *mut Search);
                if window_pid(window) == search.pid && GetWindow(window, GW_OWNER).is_err() {
                    search.windows.push(window);
                }
                true.into()
            }
            let mut search = Search {
                pid,
                windows: Vec::new(),
            };
            let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
            let total = search.windows.len();
            let mut lines = search
                .windows
                .iter()
                .take(12)
                .map(|&window| {
                    let mut rect = RECT::default();
                    let _ = GetWindowRect(window, &mut rect);
                    format!(
                        "{:#x} {} 样式 {:#010x}/{:#x} {}×{}{}{}{}",
                        window.0 as usize,
                        class_name(window),
                        GetWindowLongW(window, GWL_STYLE) as u32,
                        GetWindowLongW(window, GWL_EXSTYLE) as u32,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        if IsWindowVisible(window).as_bool() {
                            ""
                        } else {
                            " 隐藏"
                        },
                        if IsIconic(window).as_bool() {
                            " 最小化"
                        } else {
                            ""
                        },
                        if office_main_window(window, client) {
                            " 主窗口"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>();
            if total > 12 {
                lines.push(format!("另有 {} 个", total - 12));
            }
            format!("进程 {pid} 顶层窗口 {total} 个：{}", lines.join("；"))
        }
    }

    pub(crate) unsafe fn office_main_window(hwnd: HWND, client: MessengerClient) -> bool {
        if !IsWindow(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
            return false;
        }
        let cls = class_name(hwnd);
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if !client_main_frame(client, &cls, style, ex) {
            return false;
        }
        if client == MessengerClient::DingTalk && cls != DINGTALK_FRAME {
            let pid = window_pid(hwnd);
            if has_dingtalk_frame(pid)
                || (!IsWindowVisible(hwnd).as_bool()
                    && has_preferred_dingtalk_qt(pid, dingtalk_frameless_main_style(style)))
            {
                return false;
            }
        }
        if client == MessengerClient::Feishu
            && !feishu_title(&window_title(hwnd))
            && feishu_main_frame(window_pid(hwnd)).is_some()
        {
            return false;
        }
        window_sized(hwnd)
    }

    pub(crate) fn process_started(process: HANDLE) -> Option<u64> {
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()?;
        Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    pub(crate) fn parent_processes() -> HashMap<u32, u32> {
        let mut parents = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return parents;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snap, &mut entry).is_ok();
            while ok {
                parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
                ok = Process32NextW(snap, &mut entry).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        parents
    }

    pub(crate) fn ancestors(pid: u32, parents: &HashMap<u32, u32>) -> Vec<u32> {
        let mut chain = Vec::new();
        let mut cur = pid;
        for _ in 0..8 {
            match parents.get(&cur) {
                Some(&p) if p != 0 && p != cur && p != pid && !chain.contains(&p) => {
                    chain.push(p);
                    cur = p;
                }
                _ => break,
            }
        }
        chain
    }

    pub(crate) fn account_tray_pid(
        pid: u32,
        hosts: &[u32],
        parents: &HashMap<u32, u32>,
    ) -> Option<u32> {
        if pid == 0 || hosts.is_empty() {
            return None;
        }
        if hosts.contains(&pid) {
            return Some(pid);
        }
        if let Some(anc) = ancestors(pid, parents)
            .into_iter()
            .find(|a| hosts.contains(a))
        {
            return Some(anc);
        }
        let below: Vec<u32> = hosts
            .iter()
            .copied()
            .filter(|h| ancestors(*h, parents).contains(&pid))
            .collect();
        if !below.is_empty() {
            return match below.as_slice() {
                [one] => Some(*one),
                _ => None,
            };
        }
        // 微信 4.x 多进程模型中，闪动窗口可能是托盘宿主进程的同级兄弟进程（共享父进程或根进程）
        for anc in ancestors(pid, parents) {
            let siblings: Vec<u32> = hosts
                .iter()
                .copied()
                .filter(|&h| h == anc || ancestors(h, parents).contains(&anc))
                .collect();
            if !siblings.is_empty() {
                return match siblings.as_slice() {
                    [one] => Some(*one),
                    _ => None,
                };
            }
        }
        // 仅当系统内唯一存在单个微信托盘宿主时才回退到该宿主，多开场景绝不猜测
        match hosts {
            [only] => Some(*only),
            _ => None,
        }
    }

    pub(crate) fn is_wechat_tray_class(class: &str) -> bool {
        if class.is_empty() {
            return false;
        }
        let lower = class.to_ascii_lowercase();
        class.contains("TrayIcon")
            || class.contains("WeixinTray")
            || class.contains("WeChatTray")
            || lower.contains("trayicon")
            || (lower.contains("tray")
                && (lower.contains("weixin") || lower.contains("wechat") || lower.starts_with("qt")))
    }

    /// 获取与 `pid` 属于同一客户端账号进程家族的已签名进程（仅沿本客户端祖先关联，绝不跨越 `explorer.exe` 混用多开账号）。
    pub(crate) fn same_client_family_pids(
        pid: u32,
        all_client_pids: &[u32],
        parents: &HashMap<u32, u32>,
    ) -> Vec<u32> {
        if pid == 0 {
            return Vec::new();
        }
        let client_set: std::collections::HashSet<u32> = all_client_pids.iter().copied().collect();
        let root_of = |p: u32| -> u32 {
            ancestors(p, parents)
                .into_iter()
                .filter(|a| client_set.contains(a))
                .last()
                .unwrap_or(p)
        };
        let target_root = root_of(pid);
        let mut out = vec![pid];
        for &p in all_client_pids {
            if p != pid && root_of(p) == target_root {
                out.push(p);
            }
        }
        out
    }

    unsafe fn verified_client_pids(client: MessengerClient, paths: &[String]) -> Vec<u32> {
        client_processes(client)
            .unwrap_or_default()
            .into_iter()
            .filter(|&p| process_image_norm(p).is_some_and(|img| path_allowed_for(client, &img, paths)))
            .collect()
    }

    unsafe fn try_foreground_with_assist(target: HWND, restored_from_iconic: bool) -> bool {
        if SetForegroundWindow(target).as_bool() {
            return true;
        }
        if restored_from_iconic {
            // 刚从最小化异步恢复时给客户端线程极短的布局时间再尝试一次置前，绝不调用阻塞式 ShowWindow
            std::thread::sleep(Duration::from_millis(45));
            if SetForegroundWindow(target).as_bool() {
                return true;
            }
        }
        if IsHungAppWindow(target).as_bool() {
            return false;
        }
        let target_pid = window_pid(target);
        if target_pid != 0 {
            let _ = AllowSetForegroundWindow(target_pid);
        }
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && !IsHungAppWindow(fg).as_bool() {
            let fg_tid = GetWindowThreadProcessId(fg, None);
            let cur_tid = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != cur_tid {
                let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
                let ok = SetForegroundWindow(target).as_bool();
                let _ = BringWindowToTop(target);
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
                if ok || GetForegroundWindow() == target {
                    return true;
                }
            }
        }
        let _ = SetWindowPos(
            target,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS,
        );
        SetForegroundWindow(target).as_bool() || GetForegroundWindow() == target
    }

    pub(crate) unsafe fn tray_rect(host: HWND, id: u32) -> Option<RECT> {
        let ident = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: host,
            uID: id,
            ..Default::default()
        };
        Shell_NotifyIconGetRect(&ident).ok()
    }

    pub(crate) unsafe fn host_icons(hosts: &[(u32, HWND)], pid: u32) -> Vec<(HWND, u32)> {
        hosts
            .iter()
            .filter(|(p, _)| *p == pid)
            .flat_map(|&(_, h)| {
                (0..=256)
                    .filter(move |id| tray_rect(h, *id).is_some())
                    .map(move |id| (h, id))
            })
            .collect()
    }

    pub(crate) unsafe fn wechat_tray_hosts(paths: &[String]) -> Vec<(u32, HWND)> {
        let wechat_pids: std::collections::HashSet<u32> =
            verified_client_pids(MessengerClient::WeChat, paths)
                .into_iter()
                .collect();
        if wechat_pids.is_empty() {
            return Vec::new();
        }
        struct Find<'a> {
            pids: &'a std::collections::HashSet<u32>,
            hosts: Vec<(u32, HWND)>,
            fallback: Vec<(u32, HWND)>,
        }
        unsafe fn record_candidate(hwnd: HWND, find: &mut Find<'_>) {
            let pid = window_pid(hwnd);
            if !find.pids.contains(&pid) {
                return;
            }
            let cls = class_name(hwnd);
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if client_main_frame(MessengerClient::WeChat, &cls, style, ex) {
                return;
            }
            if is_wechat_tray_class(&cls) {
                find.hosts.push((pid, hwnd));
            } else if !IsWindowVisible(hwnd).as_bool()
                && (cls.starts_with("Qt")
                    || cls.starts_with("Weixin")
                    || cls.starts_with("WeChat"))
            {
                find.fallback.push((pid, hwnd));
            }
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let find = &mut *(data.0 as *mut Find);
            record_candidate(hwnd, find);
            true.into()
        }
        let mut find = Find {
            pids: &wechat_pids,
            hosts: Vec::new(),
            fallback: Vec::new(),
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut find as *mut Find) as isize));
        let hwnd_message = HWND(-3isize as *mut _);
        let mut msg_win = HWND::default();
        while let Ok(next) = FindWindowExW(hwnd_message, msg_win, PCWSTR::null(), PCWSTR::null()) {
            if next.0.is_null() {
                break;
            }
            record_candidate(next, &mut find);
            msg_win = next;
        }
        let host_pids: std::collections::HashSet<u32> =
            find.hosts.iter().map(|&(p, _)| p).collect();
        for (pid, hwnd) in find.fallback {
            if !host_pids.contains(&pid) && (0..=256).any(|id| tray_rect(hwnd, id).is_some()) {
                find.hosts.push((pid, hwnd));
            }
        }
        find.hosts
    }

    pub(crate) fn wechat_account_pid(pid: u32, paths: &[String]) -> u32 {
        let owners: std::collections::HashSet<u32> = unsafe { wechat_tray_hosts(paths) }
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        if owners.is_empty() || owners.contains(&pid) {
            return pid;
        }
        let list: Vec<u32> = owners.into_iter().collect();
        account_tray_pid(pid, &list, &parent_processes()).unwrap_or(pid)
    }

    pub(crate) unsafe fn visible_main_window_of(
        pid: u32,
        client: MessengerClient,
        paths: &[String],
    ) -> Option<HWND> {
        struct Find<'a> {
            pid: u32,
            client: MessengerClient,
            paths: &'a [String],
            best: Option<(i64, HWND)>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let find = &mut *(data.0 as *mut Find);
            if window_pid(hwnd) == find.pid
                && usable_main_frame(hwnd, find.client)
                && matches_client(hwnd, find.client, find.paths)
            {
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let area = if IsIconic(hwnd).as_bool() {
                    0
                } else {
                    i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
                };
                if find.best.is_none_or(|(old, _)| area > old) {
                    find.best = Some((area, hwnd));
                }
            }
            true.into()
        }
        let mut find = Find {
            pid,
            client,
            paths,
            best: None,
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut find as *mut Find) as isize));
        find.best.map(|(_, h)| h)
    }

    pub(crate) unsafe fn wechat_account_main_window(pid: u32, paths: &[String]) -> Option<HWND> {
        if pid == 0 {
            return None;
        }
        if let Some(w) = visible_main_window_of(pid, MessengerClient::WeChat, paths) {
            return Some(w);
        }
        let parents = parent_processes();
        let all_wechat = verified_client_pids(MessengerClient::WeChat, paths);
        for p in same_client_family_pids(pid, &all_wechat, &parents) {
            if p != pid {
                if let Some(w) = visible_main_window_of(p, MessengerClient::WeChat, paths) {
                    return Some(w);
                }
            }
        }
        let owners: Vec<u32> = wechat_tray_hosts(paths)
            .into_iter()
            .map(|(p, _)| p)
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let owner = account_tray_pid(pid, &owners, &parents)?;
        if let Some(w) = visible_main_window_of(owner, MessengerClient::WeChat, paths) {
            return Some(w);
        }
        for p in all_wechat {
            if p != pid
                && p != owner
                && account_tray_pid(p, &owners, &parents) == Some(owner)
            {
                if let Some(w) = visible_main_window_of(p, MessengerClient::WeChat, paths) {
                    return Some(w);
                }
            }
        }
        None
    }

    pub(crate) unsafe fn foreground_main_pid(
        client: MessengerClient,
        paths: &[String],
    ) -> Option<u32> {
        let hwnd = GetForegroundWindow();
        if IsIconic(hwnd).as_bool()
            || !visible_main_frame(hwnd, client)
            || !matches_client(hwnd, client, paths)
        {
            return None;
        }
        if MessengerClient::OFFICE.contains(&client)
            && !office_main_window(hwnd, client)
            && !(client == MessengerClient::Feishu && feishu_owner(hwnd).is_some())
        {
            return None;
        }
        let pid = window_pid(hwnd);
        Some(if client == MessengerClient::WeChat {
            wechat_account_pid(pid, paths)
        } else {
            pid
        })
    }

    pub(crate) fn foreground_check_clients(
        unreads: &[UnreadItem],
        changed: bool,
        poll_due: bool,
    ) -> Vec<MessengerClient> {
        let mut clients = Vec::new();
        if changed || poll_due {
            for unread in unreads {
                // 办公客户端的前台激活事件可能早于最小化/托盘恢复完成，
                // 在 1 秒轮询中复查前台主窗口，避免窗口恢复后提醒残留。
                if !changed
                    && (unread.pid == 0 || !MessengerClient::OFFICE.contains(&unread.client))
                {
                    continue;
                }
                if !clients.contains(&unread.client) {
                    clients.push(unread.client);
                }
            }
        }
        clients
    }

    // ---------- 办公客户端（企业微信 / 飞书 / 钉钉）原窗口唯一归属判定 ----------

    pub(crate) fn select_office_target(
        client: MessengerClient,
        window: isize,
        accounts: &[TrackedTarget],
    ) -> UnreadItem {
        let Some(target) = accounts
            .iter()
            .find(|t| t.unread.client == client && t.unread.window == window)
        else {
            return UnreadItem::unidentified(client);
        };
        if accounts
            .iter()
            .filter(|other| other.unread.client == client && other.unread.pid == target.unread.pid)
            .count()
            != 1
        {
            return UnreadItem::unidentified(client);
        }
        target.unread
    }

    pub(crate) fn office_candidates_for_pid(
        client: MessengerClient,
        pid: u32,
    ) -> Option<Vec<TrackedTarget>> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let proc = Owned::new(
                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?,
            );
            let started = process_started(*proc)?;
            struct Search {
                client: MessengerClient,
                pid: u32,
                windows: Vec<UnreadItem>,
            }
            unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
                let search = &mut *(data.0 as *mut Search);
                if window_pid(window) == search.pid && office_main_window(window, search.client) {
                    search.windows.push(UnreadItem {
                        client: search.client,
                        pid: search.pid,
                        window: window.0 as isize,
                    });
                }
                true.into()
            }
            let mut search = Search {
                client,
                pid,
                windows: Vec::new(),
            };
            EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize)).ok()?;
            Some(
                search
                    .windows
                    .into_iter()
                    .map(|unread| TrackedTarget { unread, started })
                    .collect(),
            )
        }
    }

    pub(crate) fn office_flash_target(
        client: MessengerClient,
        window: HWND,
        paths: &[String],
    ) -> Option<UnreadItem> {
        unsafe {
            let source_pid = window_pid(window);
            if !pid_matches_client(source_pid, client, paths) {
                return None;
            }
            let mut root = GetAncestor(window, GA_ROOTOWNER);
            if client == MessengerClient::Feishu {
                if let Some(main) = feishu_owner(root) {
                    root = main;
                }
            }
            let root_pid = window_pid(root);
            if root_pid != source_pid && !pid_matches_client(root_pid, client, paths) {
                return Some(UnreadItem::unidentified(client));
            }
            let Some(accounts) = office_candidates_for_pid(client, root_pid) else {
                return Some(UnreadItem::unidentified(client));
            };
            if client == MessengerClient::DingTalk
                && root == window
                && accounts.is_empty()
                && dingtalk_login_window(window)
            {
                return None;
            }
            let direct = select_office_target(client, root.0 as isize, &accounts);
            if direct.pid != 0 {
                return Some(direct);
            }
            // 同进程里无归属关系的对话框或同名小窗绝不借用主窗口；
            // 仅当由同账号的其它子进程/同级进程（不同 PID）发出闪烁且家族下唯一存在 1 个主窗口时才归属。
            if accounts.is_empty() {
                let all_pids = verified_client_pids(client, paths);
                let family = same_client_family_pids(source_pid, &all_pids, &parent_processes());
                let mut family_accounts = Vec::new();
                for pid in family {
                    if pid != root_pid {
                        if let Some(cands) = office_candidates_for_pid(client, pid) {
                            family_accounts.extend(cands);
                        }
                    }
                }
                if let [only] = family_accounts.as_slice() {
                    return Some(only.unread);
                }
            }
            Some(UnreadItem::unidentified(client))
        }
    }

    pub(crate) fn office_ready_with_paths(target: TrackedTarget, paths: &[String]) -> bool {
        let pid = target.unread.pid;
        (unsafe { pid_matches_client(pid, target.unread.client, paths) })
            && matches!(
                office_candidates_for_pid(target.unread.client, pid).as_deref(),
                Some([one]) if *one == target
            )
    }

    /// 原主窗口被客户端销毁重建时，仅在同一进程（PID + 启动时间一致）下存在唯一可信主窗口时允许重绑。
    pub(crate) fn rebuild_office_target(
        target: TrackedTarget,
        paths: &[String],
    ) -> Option<TrackedTarget> {
        unsafe {
            let pid = target.unread.pid;
            let window = HWND(target.unread.window as *mut _);
            if pid == 0
                || window_pid(window) == pid
                || !pid_matches_client(pid, target.unread.client, paths)
            {
                return None;
            }
            let accounts = office_candidates_for_pid(target.unread.client, pid)?;
            let [one] = accounts.as_slice() else {
                return None;
            };
            if one.started != target.started {
                return None;
            }
            let replacement = HWND(one.unread.window as *mut _);
            let trusted = match target.unread.client {
                MessengerClient::Feishu => feishu_title(&window_title(replacement)),
                MessengerClient::DingTalk => {
                    class_name(replacement) == DINGTALK_FRAME
                        || dingtalk_frameless_main_style(
                            GetWindowLongW(replacement, GWL_STYLE) as u32,
                        )
                }
                MessengerClient::WeCom => true,
                _ => false,
            };
            trusted.then_some(*one)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum OfficeWakeRoute {
        Focus,
        Restore,
        Show,
        Relaunch,
    }

    /// 决定办公客户端的唤起路径：
    /// 飞书关闭到托盘后主窗口处于隐藏状态，直接调用 `ShowWindow(SW_SHOW)` 会导致页面加载骨架冻结/点击无响应（#181）；
    /// 改为启动同进程已校验的可执行文件，由飞书单实例机制自己显示原主窗口；最小化在任务栏时照常 `SW_RESTORE`。
    pub(crate) fn office_wake_route(
        client: MessengerClient,
        visible: bool,
        iconic: bool,
    ) -> OfficeWakeRoute {
        if !visible && client == MessengerClient::Feishu {
            OfficeWakeRoute::Relaunch
        } else if iconic {
            OfficeWakeRoute::Restore
        } else if visible {
            OfficeWakeRoute::Focus
        } else {
            OfficeWakeRoute::Show
        }
    }

    fn finish_office_open(
        show_queued: Option<bool>,
        focus: impl FnOnce() -> bool,
    ) -> Result<(), OpenError> {
        if show_queued == Some(false) {
            trace_event("办公客户端窗口恢复请求未被系统接受");
            return Err(OpenError::Unavailable);
        }
        if focus() {
            return Ok(());
        }
        if show_queued == Some(true) {
            trace_event("办公客户端恢复请求已提交，等待主窗口切到前台");
            Ok(())
        } else {
            trace_event("办公客户端主窗口切前台被系统拒绝");
            Err(OpenError::Unavailable)
        }
    }

    unsafe fn visible_relaunched_target(
        original: TrackedTarget,
        paths: &[String],
    ) -> Option<TrackedTarget> {
        let window = HWND(original.unread.window as *mut _);
        let target = if window_pid(window) == original.unread.pid {
            original
        } else {
            rebuild_office_target(original, paths)?
        };
        let window = HWND(target.unread.window as *mut _);
        (window_pid(window) == target.unread.pid
            && IsWindowVisible(window).as_bool()
            && !IsIconic(window).as_bool()
            && office_main_window(window, target.unread.client))
        .then_some(target)
    }

    /// 启动同一已校验的飞书主程序（单实例不会多开，由飞书自行恢复渲染并显示主窗口），最多等待 3 秒。
    unsafe fn relaunch_feishu(
        target: TrackedTarget,
        paths: &[String],
    ) -> Result<TrackedTarget, OpenError> {
        let pid = target.unread.pid;
        let Some(raw_path) = process_image_path(pid) else {
            trace_event("飞书在托盘中，但无法读取客户端程序路径");
            return Err(OpenError::Unavailable);
        };
        let Ok(canon) = std::fs::canonicalize(&raw_path) else {
            trace_event("飞书在托盘中，但无法解析客户端真实路径");
            return Err(OpenError::Unavailable);
        };
        let norm = normalized_path(&canon.to_string_lossy());
        if !path_allowed_for(MessengerClient::Feishu, &norm, paths) {
            trace_event("飞书程序路径未通过安装路径与发布者校验，拒绝启动");
            return Err(OpenError::Unavailable);
        }
        if process_elevated() {
            trace_event("当前进程以管理员权限运行，不直接拉起飞书，请从托盘打开");
            return Err(OpenError::Failed("请从托盘打开飞书".into()));
        }
        let mut cmd = std::process::Command::new(&canon);
        if let Some(dir) = canon.parent() {
            cmd.current_dir(dir);
        }
        trace_event("飞书主窗口隐藏在托盘中，交由飞书单实例自行显示主窗口");
        if cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_err()
        {
            trace_event("启动飞书主程序失败");
            return Err(OpenError::Unavailable);
        }
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if let Some(shown) = visible_relaunched_target(target, paths) {
                if shown == target {
                    trace_event("飞书已自行显示原主窗口");
                } else {
                    trace_event(format!(
                        "飞书已显示同账号新主窗口 {:#x} -> {:#x}",
                        target.unread.window as usize, shown.unread.window as usize
                    ));
                }
                let window = HWND(shown.unread.window as *mut _);
                return finish_office_open(Some(true), || {
                    try_foreground_with_assist(window, false)
                })
                .map(|()| shown);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        trace_event("飞书 3 秒内未显示主窗口");
        Err(OpenError::Unavailable)
    }

    pub(crate) fn open_office(
        target: TrackedTarget,
        paths: &[String],
    ) -> Result<TrackedTarget, OpenError> {
        let unread = target.unread;
        unsafe {
            let window = HWND(unread.window as *mut _);
            if unread.pid == 0
                || window_pid(window) != unread.pid
                || !office_main_window(window, unread.client)
                || !matches_client(window, unread.client, paths)
            {
                return Err(OpenError::Unavailable);
            }
            let visible = IsWindowVisible(window).as_bool();
            let iconic = IsIconic(window).as_bool();
            let route = office_wake_route(unread.client, visible, iconic);
            let show_queued = match route {
                OfficeWakeRoute::Restore => Some(ShowWindowAsync(window, SW_RESTORE).as_bool()),
                OfficeWakeRoute::Show => Some(ShowWindowAsync(window, SW_SHOW).as_bool()),
                OfficeWakeRoute::Relaunch => return relaunch_feishu(target, paths),
                OfficeWakeRoute::Focus => None,
            };
            finish_office_open(show_queued, || {
                try_foreground_with_assist(window, route == OfficeWakeRoute::Restore)
            })
            .map(|()| target)
        }
    }

    // ---------- QQ 安全主窗口与单图标托盘唤起 ----------

    unsafe fn qq_tray_hosts_for(pids: &[u32], paths: &[String]) -> Vec<(u32, HWND)> {
        struct Find<'a> {
            pids: &'a [u32],
            paths: &'a [String],
            hosts: Vec<(u32, HWND)>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let find = &mut *(data.0 as *mut Find);
            let pid = window_pid(hwnd);
            if find.pids.contains(&pid)
                && class_name(hwnd) == "Electron_NotifyIconHostWindow"
                && matches_client(hwnd, MessengerClient::Qq, find.paths)
            {
                find.hosts.push((pid, hwnd));
            }
            true.into()
        }
        let mut find = Find {
            pids,
            paths,
            hosts: Vec::new(),
        };
        let _ = EnumWindows(Some(visit), LPARAM((&mut find as *mut Find) as isize));
        find.hosts
    }

    pub(crate) unsafe fn qq_account_pid(pid: u32, paths: &[String]) -> u32 {
        if pid == 0 {
            return 0;
        }
        let all_qq = verified_client_pids(MessengerClient::Qq, paths);
        let family = same_client_family_pids(pid, &all_qq, &parent_processes());
        for &p in &family {
            if visible_main_window_of(p, MessengerClient::Qq, paths).is_some() {
                return p;
            }
        }
        if let Some((host_pid, _)) = qq_tray_hosts_for(&family, paths).first() {
            return *host_pid;
        }
        pid
    }

    pub(super) fn qq_tray_pid_for_main(pid: u32, paths: &[String]) -> Option<u32> {
        unsafe {
            let pids = verified_client_pids(MessengerClient::Qq, paths);
            let family = same_client_family_pids(pid, &pids, &parent_processes());
            let hosts = qq_tray_hosts_for(&family, paths);
            let [(host_pid, _)] = hosts.as_slice() else { return None };
            (host_icons(&hosts, *host_pid).len() == 1).then_some(*host_pid)
        }
    }

    /// 判断两个 QQ PID 是否属于同一 QQ 实例（含 `pid == 0` 未识别通知、托盘宿主进程、同进程族或单实例 QQ）。
    pub(crate) fn qq_same_instance(pid_a: u32, pid_b: u32, paths: &[String]) -> bool {
        if pid_a == pid_b || pid_a == 0 || pid_b == 0 {
            return true;
        }
        if qq_tray_pid_for_main(pid_a, paths) == Some(pid_b)
            || qq_tray_pid_for_main(pid_b, paths) == Some(pid_a)
        {
            return true;
        }
        unsafe {
            let all_qq = verified_client_pids(MessengerClient::Qq, paths);
            if all_qq.is_empty() {
                return false;
            }
            let parents = parent_processes();
            let fam_a = same_client_family_pids(pid_a, &all_qq, &parents);
            if fam_a.contains(&pid_b) {
                return true;
            }
            let hosts = qq_tray_hosts_for(&all_qq, paths);
            let mut host_pids: Vec<u32> = hosts.iter().map(|&(p, _)| p).collect();
            host_pids.sort_unstable();
            host_pids.dedup();
            host_pids.len() <= 1 && all_qq.contains(&pid_a) && all_qq.contains(&pid_b)
        }
    }

    /// 合并同一 QQ 实例的新旧未读项：优先保留非零 `pid`/`window` 的可识别目标，绝不用 `pid == 0` 降级覆盖。
    pub(crate) fn merge_qq_unread(existing: UnreadItem, incoming: UnreadItem) -> UnreadItem {
        if incoming.pid == 0 {
            if existing.pid != 0 {
                return existing;
            }
            return incoming;
        }
        if incoming.window == 0 && existing.pid == incoming.pid && existing.window != 0 {
            return existing;
        }
        incoming
    }

    pub(super) fn qq_notification_target(paths: &[String]) -> UnreadItem {
        let client = MessengerClient::Qq;
        let unknown = UnreadItem::unidentified(client);
        unsafe {
            let pids = verified_client_pids(client, paths);
            let Some(&pid) = pids.first() else { return unknown };
            let family = same_client_family_pids(pid, &pids, &parent_processes());
            if family.len() != pids.len() {
                return unknown;
            }
            let hosts = qq_tray_hosts_for(&family, paths);
            if hosts.len() > 1 {
                return unknown;
            }
            if let [(host_pid, host)] = hosts.as_slice() {
                if host_icons(&hosts, *host_pid).len() != 1 {
                    return unknown;
                }
                if let Some(hwnd) = family.iter().find_map(|&p| visible_main_window_of(p, client, paths)) {
                    return UnreadItem { client, pid: window_pid(hwnd), window: hwnd.0 as isize };
                }
                return UnreadItem { client, pid: *host_pid, window: host.0 as isize };
            }
            let mut windows = family.iter().filter_map(|&p| visible_main_window_of(p, client, paths));
            if let (Some(hwnd), None) = (windows.next(), windows.next()) {
                return UnreadItem { client, pid: window_pid(hwnd), window: hwnd.0 as isize };
            }
            unknown
        }
    }

    pub(crate) fn open_qq(unread: UnreadItem, paths: &[String]) -> Result<(), OpenError> {
        unsafe {
            let window = HWND(unread.window as *mut _);
            if unread.pid == 0 || unread.window == 0 {
                return Err(OpenError::Unavailable);
            }
            let valid_src = IsWindow(window).as_bool() && window_pid(window) == unread.pid;
            let all_qq = verified_client_pids(MessengerClient::Qq, paths);
            let family = same_client_family_pids(unread.pid, &all_qq, &parent_processes());
            let target = if valid_src
                && usable_main_frame(window, MessengerClient::Qq)
                && matches_client(window, MessengerClient::Qq, paths)
            {
                Some(window)
            } else {
                family
                    .iter()
                    .find_map(|&p| visible_main_window_of(p, MessengerClient::Qq, paths))
            };
            if let Some(target) = target {
                let restored = IsIconic(target).as_bool();
                if restored {
                    let _ = ShowWindowAsync(target, SW_RESTORE);
                }
                if try_foreground_with_assist(target, restored) {
                    return Ok(());
                }
            }
            let tray_win = if valid_src
                && class_name(window) == "Electron_NotifyIconHostWindow"
                && matches_client(window, MessengerClient::Qq, paths)
            {
                Some((unread.pid, window))
            } else {
                let hosts = qq_tray_hosts_for(&family, paths);
                match hosts.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                }
            };
            if let Some((host_pid, host_hwnd)) = tray_win {
                let icons = host_icons(&[(host_pid, host_hwnd)], host_pid);
                if let [(_, id)] = icons.as_slice() {
                    for event in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
                        PostMessageW(
                            host_hwnd,
                            WM_APP + 1,
                            WPARAM(*id as usize),
                            LPARAM(event as isize),
                        )
                        .map_err(|_| OpenError::Failed("QQ 托盘暂时无法响应".into()))?;
                    }
                    return Ok(());
                }
            }
            Err(OpenError::Unavailable)
        }
    }

    // ---------- 微信安全唤起：可见主窗异步恢复 + 缩入托盘时无障碍按压托盘图标 ----------

    struct TrayLog(Vec<String>);

    impl TrayLog {
        fn new(unread: UnreadItem) -> Self {
            let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
            let build = registry_string(HKEY_LOCAL_MACHINE, key, w!("CurrentBuild")).unwrap_or_default();
            let display = registry_string(HKEY_LOCAL_MACHINE, key, w!("DisplayVersion")).unwrap_or_default();
            Self(vec![format!(
                "小兜 · Pawkit {} · Windows {build} ({display}) · 账号进程 {} · 闪动窗口 {:#x}",
                env!("CARGO_PKG_VERSION"),
                unread.pid,
                unread.window
            )])
        }

        fn step(&mut self, line: impl Into<String>) {
            self.0.push(line.into());
        }

        fn fail(&mut self, code: &str, reason: &str) -> String {
            self.step(format!("失败 {code}：{reason}"));
            let dir = config_dir().join("diagnostics");
            let saved = std::fs::create_dir_all(&dir)
                .and_then(|_| std::fs::write(dir.join("wechat-tray.log"), self.0.join("\n") + "\n"))
                .is_ok();
            if saved {
                format!("未能唤起微信（{code}），请从托盘打开")
            } else {
                "未能唤起微信，请从托盘打开".into()
            }
        }
    }

    struct TrayAccount {
        pid: u32,
        hosts: Vec<(u32, HWND)>,
        icon: Option<(HWND, u32)>,
    }

    unsafe fn resolve_wechat_tray_account(
        pid: u32,
        paths: &[String],
        log: &mut TrayLog,
    ) -> Option<TrayAccount> {
        let hosts = wechat_tray_hosts(paths);
        let mut owners: Vec<u32> = hosts.iter().map(|&(p, _)| p).collect();
        owners.sort_unstable();
        owners.dedup();
        if owners.is_empty() {
            log.step("未扫描到微信托盘宿主窗口");
            return None;
        }
        let Some(mine) = account_tray_pid(pid, &owners, &parent_processes()) else {
            log.step(format!(
                "闪动进程 {pid} 无法唯一归属到托盘宿主列表 {owners:?}"
            ));
            return None;
        };
        let icons = host_icons(&hosts, mine);
        log.step(format!(
            "闪动进程 {pid} -> 托盘进程 {mine}，共 {} 个托盘进程，目标图标 {} 个",
            owners.len(),
            icons.len()
        ));
        let icon = match icons.as_slice() {
            [] => None,
            [one] => Some(*one),
            _ => return None,
        };
        Some(TrayAccount {
            pid: mine,
            hosts,
            icon,
        })
    }

    pub(crate) fn wechat_tray_name(name: &str) -> bool {
        let first = name.lines().next().unwrap_or("").trim();
        let lower = first.to_ascii_lowercase();
        ["微信", "wechat", "weixin"].iter().any(|brand| {
            lower.strip_prefix(brand).is_some_and(|suffix| {
                let suffix = suffix.trim_start();
                suffix.is_empty() || suffix.starts_with(['：', ':', '（', '('])
            })
        })
    }

    pub(crate) fn rect_center_inside(inner: RECT, outer: RECT) -> bool {
        let (x, y) = ((inner.left + inner.right) / 2, (inner.top + inner.bottom) / 2);
        outer.right > outer.left
            && outer.bottom > outer.top
            && x >= outer.left
            && x < outer.right
            && y >= outer.top
            && y < outer.bottom
    }

    fn button_sized(icon: RECT, button: RECT) -> bool {
        let (iw, ih) = ((icon.right - icon.left).max(16), (icon.bottom - icon.top).max(16));
        rect_center_inside(icon, button)
            && button.right - button.left <= iw * 3
            && button.bottom - button.top <= ih * 3
    }

    pub(crate) fn remaining_tray_button(
        buttons: &[RECT],
        others: &[Option<RECT>],
    ) -> Option<usize> {
        if buttons.len() != others.len() + 1 {
            return None;
        }
        let mut assigned = vec![false; buttons.len()];
        for icon in others {
            let icon = (*icon)?;
            let mut hits = buttons
                .iter()
                .enumerate()
                .filter(|(_, r)| rect_center_inside(icon, **r));
            let (idx, _) = hits.next()?;
            if hits.next().is_some() || assigned[idx] {
                return None;
            }
            assigned[idx] = true;
        }
        assigned.iter().position(|used| !*used)
    }

    fn show_rect(r: RECT) -> String {
        format!("({},{})-({},{})", r.left, r.top, r.right, r.bottom)
    }

    fn window_rect(hwnd: HWND) -> RECT {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        r
    }

    fn taskbar_autohide() -> bool {
        const ABS_AUTOHIDE: usize = 1;
        let mut data = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
        state & ABS_AUTOHIDE != 0
    }

    fn taskbar_fully_shown(taskbar: HWND) -> bool {
        let r = window_rect(taskbar);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !unsafe { GetMonitorInfoW(MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        r.right > r.left
            && r.bottom > r.top
            && r.left >= m.left
            && r.top >= m.top
            && r.right <= m.right
            && r.bottom <= m.bottom
    }

    unsafe fn reveal_taskbar(ui: &IUIAutomation, taskbar: HWND) -> bool {
        if taskbar_fully_shown(taskbar) {
            return true;
        }
        let wait = || {
            for _ in 0..20 {
                if taskbar_fully_shown(taskbar) {
                    std::thread::sleep(Duration::from_millis(120));
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        if SetForegroundWindow(taskbar).as_bool() && wait() {
            return true;
        }
        if let Ok(elem) = ui.ElementFromHandle(taskbar) {
            let _ = elem.SetFocus();
        }
        wait()
    }

    unsafe fn tray_overflow_button(
        ui: &IUIAutomation,
        taskbar: HWND,
    ) -> Option<IUIAutomationElement> {
        let usable = |item: &IUIAutomationElement| {
            item.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                && item.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
                && item
                    .CurrentNativeWindowHandle()
                    .map_or(true, |h| h.0.is_null() || IsWindowVisible(h).as_bool())
                && item.CurrentBoundingRectangle().is_ok_and(|r| {
                    r.right > r.left
                        && r.bottom > r.top
                        && r.right - r.left <= 200
                        && r.bottom - r.top <= 200
                })
                && item
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .is_ok()
        };
        let legacy = FindWindowExW(taskbar, None, w!("TrayNotifyWnd"), PCWSTR::null())
            .ok()
            .and_then(|tray| FindWindowExW(tray, None, w!("Button"), PCWSTR::null()).ok())
            .and_then(|btn| ui.ElementFromHandle(btn).ok());
        if let Some(btn) = legacy.filter(usable) {
            return Some(btn);
        }
        let items = ui
            .ElementFromHandle(taskbar)
            .ok()?
            .FindAll(TreeScope_Descendants, &ui.CreateTrueCondition().ok()?)
            .ok()?;
        let mut found = None;
        for i in 0..items.Length().ok()? {
            let Ok(item) = items.GetElement(i) else {
                continue;
            };
            if item.CurrentControlType().ok() != Some(UIA_ButtonControlTypeId)
                || !item.CurrentName().is_ok_and(|name| {
                    matches!(
                        name.to_string().trim().to_ascii_lowercase().as_str(),
                        "显示隐藏的图标" | "顯示隱藏的圖示" | "show hidden icons"
                    )
                })
                || !usable(&item)
            {
                continue;
            }
            if let Some(prev) = &found {
                if !ui.CompareElements(prev, &item).ok()?.as_bool() {
                    return None;
                }
            }
            found = Some(item);
        }
        found
    }

    const INPUT_KEYBOARD: u32 = 1;
    const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const MAPVK_VK_TO_VSC: u32 = 0;

    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    const VK_MBUTTON: i32 = 0x04;
    pub(crate) const VK_SHIFT: u16 = 0x10;
    pub(crate) const VK_CONTROL: u16 = 0x11;
    pub(crate) const VK_MENU: u16 = 0x12;
    pub(crate) const VK_LWIN: u16 = 0x5B;
    const VK_RWIN: u16 = 0x5C;
    const VK_LSHIFT: i32 = 0xA0;
    const VK_RSHIFT: i32 = 0xA1;
    const VK_LCONTROL: i32 = 0xA2;
    const VK_RCONTROL: i32 = 0xA3;
    const VK_LMENU: i32 = 0xA4;
    const VK_RMENU: i32 = 0xA5;

    const PHYSICAL_MODIFIER_KEYS: [i32; 11] = [
        VK_CONTROL as i32,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_MENU as i32,
        VK_LMENU,
        VK_RMENU,
        VK_SHIFT as i32,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LWIN as i32,
        VK_RWIN as i32,
    ];
    const PHYSICAL_MOUSE_KEYS: [i32; 3] = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON];

    #[allow(dead_code)]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RawMouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RawKeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[allow(dead_code)]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RawHardwareInput {
        u_msg: u32,
        w_param_l: u16,
        w_param_h: u16,
    }

    #[allow(dead_code)]
    #[repr(C)]
    #[derive(Clone, Copy)]
    union RawInputUnion {
        mi: RawMouseInput,
        ki: RawKeybdInput,
        hi: RawHardwareInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(crate) struct RawInput {
        r#type: u32,
        u: RawInputUnion,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(cinputs: u32, pinputs: *const RawInput, cbsize: i32) -> u32;
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn MapVirtualKeyW(ucode: u32, umaptype: u32) -> u32;
    }

    /// 按「修饰键依次按下 -> 主键按下 -> 主键抬起 -> 修饰键逆序抬起」生成合成按键序列。
    pub(crate) fn hotkey_sequence(hk: WeChatHotkey) -> Vec<(u16, bool)> {
        let mut downs: Vec<u16> = Vec::with_capacity(5);
        if hk.ctrl {
            downs.push(VK_CONTROL);
        }
        if hk.alt {
            downs.push(VK_MENU);
        }
        if hk.shift {
            downs.push(VK_SHIFT);
        }
        if hk.win {
            downs.push(VK_LWIN);
        }
        downs.push(hk.vk);

        let mut seq = Vec::with_capacity(downs.len() * 2);
        for &vk in &downs {
            seq.push((vk, false));
        }
        for &vk in downs.iter().rev() {
            seq.push((vk, true));
        }
        seq
    }

    unsafe fn any_vkey_down(keys: &[i32]) -> bool {
        keys.iter()
            .any(|&vk| (GetAsyncKeyState(vk) as u16 & 0x8000) != 0)
    }

    /// 注入快捷键前短暂等待用户松开物理修饰键与鼠标键（最多 ~120ms，每 15ms 轮询一次），避免按键状态冲突。
    unsafe fn wait_for_physical_keys_clear() -> bool {
        const MAX_WAIT_STEPS: usize = 8;
        const WAIT_STEP: Duration = Duration::from_millis(15);
        for _ in 0..MAX_WAIT_STEPS {
            if !any_vkey_down(&PHYSICAL_MODIFIER_KEYS) && !any_vkey_down(&PHYSICAL_MOUSE_KEYS) {
                return true;
            }
            std::thread::sleep(WAIT_STEP);
        }
        !any_vkey_down(&PHYSICAL_MODIFIER_KEYS)
    }

    unsafe fn send_wechat_hotkey(hk: WeChatHotkey) -> bool {
        let inputs: Vec<RawInput> = hotkey_sequence(hk)
            .into_iter()
            .map(|(vk, key_up)| {
                let mut flags = 0u32;
                if vk == VK_LWIN {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if key_up {
                    flags |= KEYEVENTF_KEYUP;
                }
                let scan = MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) as u16;
                RawInput {
                    r#type: INPUT_KEYBOARD,
                    u: RawInputUnion {
                        ki: RawKeybdInput {
                            w_vk: vk,
                            w_scan: scan,
                            dw_flags: flags,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                }
            })
            .collect();
        let sent = SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<RawInput>() as i32,
        );
        sent == inputs.len() as u32
    }

    pub(crate) unsafe fn any_visible_wechat_main_window(paths: &[String]) -> Option<HWND> {
        struct Search<'a> {
            paths: &'a [String],
            found: Option<HWND>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if visible_main_frame(hwnd, MessengerClient::WeChat)
                && matches_client(hwnd, MessengerClient::WeChat, search.paths)
            {
                search.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
        let mut search = Search { paths, found: None };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        search.found
    }

    unsafe fn any_usable_wechat_main_window(paths: &[String]) -> Option<HWND> {
        struct Search<'a> {
            paths: &'a [String],
            found: Option<HWND>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            let search = &mut *(data.0 as *mut Search);
            if usable_main_frame(hwnd, MessengerClient::WeChat)
                && matches_client(hwnd, MessengerClient::WeChat, search.paths)
            {
                search.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
        let mut search = Search { paths, found: None };
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
        search.found
    }

    unsafe fn distinct_wechat_tray_owners(paths: &[String]) -> Vec<u32> {
        let mut owners: Vec<u32> = wechat_tray_hosts(paths).into_iter().map(|(p, _)| p).collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    }

    unsafe fn try_wake_wechat_via_hotkey(
        unread: UnreadItem,
        paths: &[String],
        hotkey: WeChatHotkey,
    ) -> bool {
        const VERIFY_STEPS: usize = 7;
        const VERIFY_INTERVAL: Duration = Duration::from_millis(40);

        if any_visible_wechat_main_window(paths).is_some() {
            trace_event("热键前复检发现已有可见微信主窗口，跳过切换热键避免误隐藏");
            return false;
        }
        if distinct_wechat_tray_owners(paths).len() > 1 {
            trace_event("检测到多开微信账号，跳过全局热键改走按账号托盘唤起");
            return false;
        }
        if !wait_for_physical_keys_clear() {
            trace_event("用户仍按住物理修饰键，跳过全局热键并回退托盘唤起");
            return false;
        }
        if let Some(hwnd) = wechat_account_main_window(unread.pid, paths) {
            let was_iconic = IsIconic(hwnd).as_bool();
            if was_iconic {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            if try_foreground_with_assist(hwnd, was_iconic) {
                trace_event("等待按键释放后目标微信主窗口已现身并置前，跳过热键与托盘");
                return true;
            }
            return false;
        }
        if any_visible_wechat_main_window(paths).is_some() {
            trace_event("等待按键释放后检测到可见微信主窗口，跳过切换热键避免误隐藏");
            return false;
        }

        let label = hotkey.format();
        if !send_wechat_hotkey(hotkey) {
            trace_event(format!(
                "发送微信全局热键 {label} 被系统拦截，准备静默回退托盘唤起"
            ));
            return false;
        }
        trace_event(format!(
            "已发送微信全局热键 {label}，开始 280ms 窗口现身校验"
        ));

        for step in 1..=VERIFY_STEPS {
            std::thread::sleep(VERIFY_INTERVAL);
            if let Some(hwnd) = wechat_account_main_window(unread.pid, paths)
                .or_else(|| any_usable_wechat_main_window(paths))
            {
                let was_iconic = IsIconic(hwnd).as_bool();
                if was_iconic {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
                let _ = try_foreground_with_assist(hwnd, was_iconic);
                trace_event(format!(
                    "微信全局热键 {label} 在 {}ms 内成功唤起主窗口（{:#x}），已跳过系统托盘点击",
                    step * 40,
                    hwnd.0 as usize
                ));
                return true;
            }
        }

        trace_event(format!(
            "微信全局热键 {label} 280ms 内未检出主窗口现身，自动静默回退托盘路径"
        ));
        false
    }

    pub(crate) fn open_wechat(
        unread: UnreadItem,
        paths: &[String],
        allow_tray: bool,
        wechat_hotkey: Option<WeChatHotkey>,
    ) -> Result<(), OpenError> {
        let window = HWND(unread.window as *mut _);
        let existing_target = unsafe {
            if unread.pid == 0 {
                None
            } else if window_pid(window) == unread.pid
                && usable_main_frame(window, MessengerClient::WeChat)
                && matches_client(window, MessengerClient::WeChat, paths)
            {
                Some(window)
            } else {
                wechat_account_main_window(unread.pid, paths)
            }
        };

        if plan_wechat_wake(existing_target.is_some(), wechat_hotkey, allow_tray)
            == WeChatWakePlan::RestoreExisting
        {
            // Tier 1: 微信已有可见或最小化主窗口，直接安全恢复/置前，严禁发送切换热键！
            let target = existing_target.unwrap();
            unsafe {
                let was_iconic = IsIconic(target).as_bool();
                if was_iconic {
                    ShowWindowAsync(target, SW_RESTORE)
                        .ok()
                        .map_err(|_| OpenError::Failed("请从任务栏打开微信".into()))?;
                }
                if try_foreground_with_assist(target, was_iconic) {
                    return Ok(());
                }
                if usable_main_frame(target, MessengerClient::WeChat) {
                    let mut log = TrayLog::new(unread);
                    return Err(OpenError::Failed(log.fail(
                        "T0",
                        &format!(
                            "微信主窗口仍可见（{} {:#x}），但系统拒绝切换前台",
                            class_name(target),
                            target.0 as usize
                        ),
                    )));
                }
            }
        }

        // Tier 2（热键唤醒 + 280ms 校验）-> Tier 3（自动静默回退托盘）
        execute_hidden_wechat_wake(
            wechat_hotkey,
            allow_tray,
            |hk| unsafe { try_wake_wechat_via_hotkey(unread, paths, hk) },
            || {
                wechat_in_tray(unread, paths).map_err(OpenError::Failed)?;
                open_wechat_from_tray(unread, paths).map_err(OpenError::Failed)
            },
        )
    }

    fn wechat_in_tray(unread: UnreadItem, paths: &[String]) -> Result<(), String> {
        if unread.client != MessengerClient::WeChat {
            return Err("请从任务栏或托盘打开微信".into());
        }
        let mut log = TrayLog::new(unread);
        unsafe {
            if let Some(main) = wechat_account_main_window(unread.pid, paths) {
                return Err(log.fail(
                    "T0",
                    &format!(
                        "微信主窗口仍可见（{} {:#x}），但系统拒绝切换前台",
                        class_name(main),
                        main.0 as usize
                    ),
                ));
            }
            let Some(account) = resolve_wechat_tray_account(unread.pid, paths, &mut log) else {
                return Err(log.fail("T1", "未找到该账号的微信托盘窗口"));
            };
            if let Some(main) = visible_main_window_of(account.pid, MessengerClient::WeChat, paths) {
                return Err(log.fail(
                    "T0",
                    &format!(
                        "微信主窗口仍可见（{} {:#x}），但系统拒绝切换前台",
                        class_name(main),
                        main.0 as usize
                    ),
                ));
            }
        }
        Ok(())
    }

    fn open_wechat_from_tray(unread: UnreadItem, paths: &[String]) -> Result<(), String> {
        let mut log = TrayLog::new(unread);
        if unread.client != MessengerClient::WeChat {
            return Err(log.fail("T1", "不是微信提醒"));
        }
        let _mta = pawkit_core::runtime::Mta::enter();
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let Some(account) = resolve_wechat_tray_account(unread.pid, paths, &mut log) else {
                return Err(log.fail("T1", "未找到该账号的微信托盘窗口"));
            };
            let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            else {
                return Err(log.fail("T2", "无法创建系统无障碍接口"));
            };
            if let Ok(timed) = ui.cast::<IUIAutomation2>() {
                let _ = timed.SetConnectionTimeout(2500);
                let _ = timed.SetTransactionTimeout(2500);
            }
            let Ok(all) = ui.CreateTrueCondition() else {
                return Err(log.fail("T2", "无障碍查询条件创建失败"));
            };

            let describe_element = |item: &IUIAutomationElement| {
                format!(
                    "{} · {} · {}{}",
                    item.CurrentAutomationId().map(|s| s.to_string()).unwrap_or_default(),
                    item.CurrentClassName().map(|s| s.to_string()).unwrap_or_default(),
                    item.CurrentBoundingRectangle().map(show_rect).unwrap_or_default(),
                    if item
                        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                        .is_ok()
                    {
                        " · 可按下"
                    } else {
                        ""
                    }
                )
            };

            let button_at = |window: HWND, icon: RECT, log: &mut TrayLog| -> Option<IUIAutomationElement> {
                let started = Instant::now();
                let items = match ui
                    .ElementFromHandle(window)
                    .and_then(|root| root.FindAll(TreeScope_Descendants, &all))
                {
                    Ok(items) => items,
                    Err(e) => {
                        log.step(format!(
                            "  {} {:#x}：无障碍查询失败 {:#x}",
                            class_name(window),
                            window.0 as usize,
                            e.code().0
                        ));
                        return None;
                    }
                };
                let count = items.Length().unwrap_or(0);
                let mut best: Option<(i64, IUIAutomationElement)> = None;
                for i in 0..count {
                    let Ok(item) = items.GetElement(i) else {
                        continue;
                    };
                    if !item.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                        || !item.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
                    {
                        continue;
                    }
                    let Ok(r) = item.CurrentBoundingRectangle() else {
                        continue;
                    };
                    if !rect_center_inside(icon, r) {
                        continue;
                    }
                    if item
                        .CurrentClassName()
                        .is_ok_and(|c| c.to_string().starts_with("Taskbar.TaskList"))
                    {
                        continue;
                    }
                    if !button_sized(icon, r)
                        || item
                            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                            .is_err()
                    {
                        continue;
                    }
                    let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
                    if best.as_ref().is_none_or(|(old, _)| area < *old) {
                        best = Some((area, item));
                    }
                }
                match &best {
                    Some((_, item)) => log.step(format!("命中按钮：{}", describe_element(item))),
                    None => log.step(format!(
                        "  {} {:#x}：扫描 {count} 个控件耗时 {}ms 未命中",
                        class_name(window),
                        window.0 as usize,
                        started.elapsed().as_millis()
                    )),
                }
                best.map(|(_, item)| item)
            };

            let button_on_shell = |taskbar: HWND, icon: RECT, log: &mut TrayLog| -> Option<IUIAutomationElement> {
                if let Some(btn) = button_at(taskbar, icon, log) {
                    return Some(btn);
                }
                struct Find {
                    pid: u32,
                    taskbar: HWND,
                    center: POINT,
                    found: Vec<HWND>,
                }
                unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
                    let find = &mut *(data.0 as *mut Find);
                    let mut r = RECT::default();
                    if hwnd != find.taskbar
                        && window_pid(hwnd) == find.pid
                        && IsWindowVisible(hwnd).as_bool()
                        && GetWindowRect(hwnd, &mut r).is_ok()
                        && find.center.x >= r.left
                        && find.center.x < r.right
                        && find.center.y >= r.top
                        && find.center.y < r.bottom
                    {
                        find.found.push(hwnd);
                    }
                    true.into()
                }
                let center = POINT {
                    x: (icon.left + icon.right) / 2,
                    y: (icon.top + icon.bottom) / 2,
                };
                let mut find = Find {
                    pid: window_pid(taskbar),
                    taskbar,
                    center,
                    found: Vec::new(),
                };
                let _ = EnumWindows(Some(visit), LPARAM((&mut find as *mut Find) as isize));
                find.found
                    .into_iter()
                    .take(4)
                    .find_map(|w| button_at(w, icon, log))
            };

            let invoke = |elem: &IUIAutomationElement| -> bool {
                elem.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .and_then(|p| p.Invoke())
                    .is_ok()
            };
            let still_over_icon = |btn: &IUIAutomationElement, host: HWND, id: u32| {
                tray_rect(host, id)
                    .zip(btn.CurrentBoundingRectangle().ok())
                    .is_some_and(|(r, b)| button_sized(r, b))
            };
            let confirmed = |pid: u32, log: &mut TrayLog| {
                for _ in 0..25 {
                    if foreground_main_pid(MessengerClient::WeChat, paths) == Some(pid) {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(80));
                }
                Err(log.fail("T5", "未确认目标账号微信主窗口已切到前台"))
            };
            let overflow_open = || {
                [
                    w!("TopLevelWindowForOverflowXamlIsland"),
                    w!("NotifyIconOverflowWindow"),
                ]
                .into_iter()
                .find_map(|cls| FindWindowW(cls, PCWSTR::null()).ok().filter(|h| IsWindowVisible(*h).as_bool()))
            };

            let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) else {
                return Err(log.fail("T3", "找不到系统任务栏"));
            };
            if taskbar_autohide() {
                let shown = reveal_taskbar(&ui, taskbar);
                log.step(format!(
                    "任务栏自动隐藏弹出结果：{}",
                    if shown { "已完整显示" } else { "未能完整显示" }
                ));
            }

            let is_wechat_icon = |item: &IUIAutomationElement| {
                item.CurrentName().is_ok_and(|name| wechat_tray_name(&name.to_string()))
            };
            let tray_button_rect = |button: &IUIAutomationElement| -> Option<RECT> {
                let fits = |rect: RECT, max_size: i32| {
                    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                    (1..=max_size).contains(&width) && (1..=max_size).contains(&height)
                };
                let rect = button.CurrentBoundingRectangle().ok()?;
                if fits(rect, 200) {
                    return Some(rect);
                }
                // A Windows 11 tray button's bounds can include its flyout or tooltip.
                // Use the visible image for geometry and invoke the named button itself.
                if button.CurrentControlType().ok() != Some(UIA_ButtonControlTypeId)
                    || !button.CurrentClassName().is_ok_and(|name| name.to_string() == "SystemTray.NormalButton")
                {
                    return None;
                }
                let children = button.FindAll(TreeScope_Descendants, &all).ok()?;
                let mut visible_icon = None;
                for i in 0..children.Length().ok()? {
                    let Ok(child) = children.GetElement(i) else { continue };
                    if child.CurrentControlType().ok() != Some(UIA_ImageControlTypeId)
                        || !child.CurrentIsOffscreen().is_ok_and(|offscreen| !offscreen.as_bool())
                    {
                        continue;
                    }
                    let Ok(image) = child.CurrentBoundingRectangle() else { continue };
                    if fits(image, 128)
                        && rect_center_inside(image, rect)
                        && visible_icon.replace(image).is_some()
                    {
                        return None;
                    }
                }
                visible_icon
            };

            let find_named_account_button =
                |sources: &[(Option<HWND>, bool)]| -> Option<IUIAutomationElement> {
                    let owners: std::collections::HashSet<u32> = account
                        .hosts
                        .iter()
                        .map(|(p, _)| *p)
                        .filter(|p| *p != account.pid)
                        .collect();
                    let other_positions = || {
                        owners
                            .iter()
                            .map(|pid| {
                                let icons = host_icons(&account.hosts, *pid);
                                match icons.as_slice() {
                                    [(h, id)] => tray_rect(*h, *id),
                                    _ => None,
                                }
                            })
                            .collect::<Vec<_>>()
                    };
                    let mut buttons: Vec<(RECT, IUIAutomationElement)> = Vec::new();
                    for &(win, legacy) in sources {
                        let Some(win) = win else { continue };
                        let Ok(items) = ui
                            .ElementFromHandle(win)
                            .and_then(|root| root.FindAll(TreeScope_Descendants, &all))
                        else {
                            continue;
                        };
                        for i in 0..items.Length().unwrap_or(0) {
                            let Ok(item) = items.GetElement(i) else {
                                continue;
                            };
                            if !legacy
                                && !item
                                    .CurrentClassName()
                                    .is_ok_and(|s| s.to_string() == "SystemTray.NormalButton")
                            {
                                continue;
                            }
                            if !is_wechat_icon(&item) {
                                continue;
                            }
                            let Some(r) = tray_button_rect(&item) else {
                                continue;
                            };
                            if item.CurrentIsOffscreen().map_or(true, |b| b.as_bool())
                                || !item.CurrentIsEnabled().is_ok_and(|b| b.as_bool())
                                || item
                                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                                    .is_err()
                            {
                                continue;
                            }
                            if !buttons.iter().any(|(_, old)| {
                                ui.CompareElements(old, &item)
                                    .is_ok_and(|same| same.as_bool())
                            }) {
                                buttons.push((r, item));
                            }
                        }
                    }
                    let rects: Vec<RECT> = buttons.iter().map(|(r, _)| *r).collect();
                    let idx = remaining_tray_button(&rects, &other_positions())?;
                    if wechat_tray_hosts(paths) != account.hosts
                        || buttons
                            .iter()
                            .any(|(rect, button)| tray_button_rect(button) != Some(*rect))
                        || remaining_tray_button(&rects, &other_positions()) != Some(idx)
                        || !is_wechat_icon(&buttons[idx].1)
                    {
                        return None;
                    }
                    Some(buttons.swap_remove(idx).1)
                };

            let shell_sources = || {
                let tray = FindWindowExW(taskbar, None, w!("TrayNotifyWnd"), PCWSTR::null()).ok();
                [(Some(taskbar), false), (tray, true), (overflow_open(), true)]
            };
            let find_overflow_icon =
                |overflow: HWND, located_icon: Option<(HWND, u32, RECT)>, log: &mut TrayLog| {
                    if let Some((host, id, rect)) = located_icon {
                        let positioned = button_at(overflow, rect, log).filter(|button| {
                            is_wechat_icon(button) && still_over_icon(button, host, id)
                        });
                        if positioned.is_some() {
                            return positioned;
                        }
                    }

                    // Windows may report the collapsed tray location even after the flyout opens.
                    // Fall back to the named button only when the verified accounts still match uniquely.
                    let named = find_named_account_button(&[(Some(overflow), true)]);
                    if let Some(button) = &named {
                        log.step(format!("按微信标识匹配折叠区按钮：{}", describe_element(button)));
                    }
                    named
                };

            let Some((host, id)) = account.icon else {
                let mut target = find_named_account_button(&shell_sources());
                let mut opened = None;
                if target.is_none() && overflow_open().is_none() {
                    let chevron = tray_overflow_button(&ui, taskbar);
                    if let Some(btn) = chevron.filter(|b| invoke(b)) {
                        opened = Some(btn);
                        for _ in 0..12 {
                            std::thread::sleep(Duration::from_millis(80));
                            let Some(overflow) = overflow_open() else {
                                continue;
                            };
                            match host_icons(&account.hosts, account.pid).as_slice() {
                                [(h, id)] => {
                                    if let Some(r) = tray_rect(*h, *id) {
                                        target = find_overflow_icon(overflow, Some((*h, *id, r)), &mut log);
                                    }
                                }
                                [] => target = find_overflow_icon(overflow, None, &mut log),
                                _ => break,
                            }
                            if target.is_some() {
                                break;
                            }
                        }
                    }
                }
                let pressed = target.as_ref().is_some_and(invoke);
                if !pressed {
                    if overflow_open().is_some() {
                        if let Some(btn) = opened {
                            let _ = invoke(&btn);
                        }
                    }
                    return Err(log.fail("T1", "无法唯一确认该账号的托盘按钮，请手动从托盘打开微信"));
                }
                return confirmed(account.pid, &mut log);
            };

            let Some(icon) = tray_rect(host, id) else {
                return Err(log.fail("T1", "系统未报告托盘图标位置"));
            };
            log.step(format!("图标位置：{}", show_rect(icon)));
            let was_open = overflow_open().is_some();
            if let Some(overflow) = overflow_open() {
                if let Some(btn) = find_overflow_icon(overflow, Some((host, id, icon)), &mut log) {
                    if !invoke(&btn) {
                        return Err(log.fail("T5", "折叠区图标已变化，请重试"));
                    }
                    return confirmed(account.pid, &mut log);
                }
            }

            let chevron: IUIAutomationElement;
            let from_chevron: bool;
            if let Some(btn) = button_on_shell(taskbar, icon, &mut log) {
                if !still_over_icon(&btn, host, id) || !invoke(&btn) {
                    return Err(log.fail("T5", "任务栏托盘按钮已变化或无法按下"));
                }
                std::thread::sleep(Duration::from_millis(250));
                if overflow_open().is_none() {
                    return confirmed(account.pid, &mut log);
                }
                log.step("命中的是折叠按钮，继续在展开的折叠区查找微信图标");
                chevron = btn;
                from_chevron = true;
            } else {
                let Some(elem) = tray_overflow_button(&ui, taskbar) else {
                    return Err(log.fail("T3", "任务栏找不到微信托盘按钮或隐藏图标折叠按钮"));
                };
                if !was_open && !invoke(&elem) {
                    return Err(log.fail("T5", "折叠按钮无法按下"));
                }
                chevron = elem;
                from_chevron = false;
            }

            let started = Instant::now();
            let mut pressed = false;
            while started.elapsed() < Duration::from_millis(1500) {
                std::thread::sleep(Duration::from_millis(80));
                let Some(overflow) = overflow_open() else {
                    continue;
                };
                let located_icon = tray_rect(host, id)
                    .filter(|rect| !from_chevron || !rect_center_inside(*rect, icon))
                    .map(|rect| (host, id, rect));
                if find_overflow_icon(overflow, located_icon, &mut log).as_ref().is_some_and(invoke) {
                    pressed = true;
                    break;
                }
            }
            if pressed {
                return confirmed(account.pid, &mut log);
            }
            if !was_open && overflow_open().is_some() {
                let _ = invoke(&chevron);
            }
            Err(log.fail(
                if started.elapsed() >= Duration::from_millis(1500) {
                    "T4"
                } else {
                    "T5"
                },
                "折叠区里找不到或无法按下微信托盘按钮",
            ))
        }
    }

    // ---------- 进程存活追踪与后台单槽位 `OpenRequest` ----------

    fn process_error(err: windows::core::Error) -> OpenError {
        if err.code() == windows::core::HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) {
            OpenError::Exited
        } else {
            OpenError::Unavailable
        }
    }

    pub(crate) fn check_target(target: TrackedTarget) -> Result<Owned<HANDLE>, OpenError> {
        unsafe {
            let proc = Owned::new(
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    target.unread.pid,
                )
                .map_err(process_error)?,
            );
            let started = process_started(*proc).ok_or(OpenError::Unavailable)?;
            if started != target.started || WaitForSingleObject(*proc, 0) == WAIT_OBJECT_0 {
                return Err(OpenError::Exited);
            }
            if WaitForSingleObject(*proc, 0) != WAIT_TIMEOUT {
                return Err(OpenError::Unavailable);
            }
            if !matches!(
                target.unread.client,
                MessengerClient::WeChat | MessengerClient::Qq
            ) {
                let win = HWND(target.unread.window as *mut _);
                if target.unread.window == 0
                    || !IsWindow(win).as_bool()
                    || window_pid(win) != target.unread.pid
                {
                    return Err(OpenError::Unavailable);
                }
            }
            Ok(proc)
        }
    }

    pub(crate) fn client_processes(client: MessengerClient) -> Option<Vec<u32>> {
        unsafe {
            let mut session = 0u32;
            ProcessIdToSessionId(std::process::id(), &mut session).ok()?;
            let snap = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(*snap, &mut entry).ok()?;
            let mut pids = Vec::new();
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if client
                    .process_names()
                    .iter()
                    .any(|cand| name.eq_ignore_ascii_case(cand))
                {
                    let mut client_sess = 0u32;
                    ProcessIdToSessionId(entry.th32ProcessID, &mut client_sess).ok()?;
                    if client_sess == session {
                        pids.push(entry.th32ProcessID);
                    }
                }
                match Process32NextW(*snap, &mut entry) {
                    Ok(()) => {}
                    Err(e)
                        if e.code()
                            == windows::core::HRESULT::from_win32(ERROR_NO_MORE_FILES.0) =>
                    {
                        return Some(pids);
                    }
                    Err(_) => return None,
                }
            }
        }
    }

    #[derive(Clone, Copy)]
    pub struct OpenRequest {
        pub unread: UnreadItem,
        pub target: Option<TrackedTarget>,
        pub allow_tray: bool,
        pub wechat_hotkey: Option<WeChatHotkey>,
    }

    impl OpenRequest {
        pub fn start(
            self,
            on_done: impl FnOnce() + Send + 'static,
        ) -> Result<mpsc::Receiver<Result<TrackedTarget, OpenError>>, OpenError> {
            let lease = MESSENGER_OPEN.acquire().ok_or(OpenError::Busy)?;
            let (tx, rx) = mpsc::channel();
            lease
                .spawn(move || {
                    let _ = tx.send(self.run());
                    on_done();
                })
                .ok_or(OpenError::Unavailable)?;
            Ok(rx)
        }

        pub fn run(self) -> Result<TrackedTarget, OpenError> {
            self.run_with_paths(&client_paths(self.unread.client))
        }

        pub(crate) fn run_with_paths(self, paths: &[String]) -> Result<TrackedTarget, OpenError> {
            let Some(target) = self.target else {
                if self.unread.pid == 0 {
                    if client_processes(self.unread.client).is_some_and(|p| p.is_empty()) {
                        return Err(OpenError::Exited);
                    }
                    return Err(OpenError::Unidentified);
                }
                return Err(OpenError::Unavailable);
            };
            if target.unread != self.unread {
                return Err(OpenError::Unavailable);
            }
            let proc = check_target(target)?;
            if MessengerClient::OFFICE.contains(&self.unread.client)
                && !office_ready_with_paths(target, paths)
            {
                return Err(OpenError::Unavailable);
            }
            let res = match self.unread.client {
                MessengerClient::WeChat => open_wechat(
                    self.unread,
                    paths,
                    self.allow_tray,
                    self.wechat_hotkey,
                )
                .map(|()| target),
                MessengerClient::WeCom
                | MessengerClient::Feishu
                | MessengerClient::DingTalk => open_office(target, paths),
                MessengerClient::Qq => open_qq(self.unread, paths).map(|()| target),
            };
            if unsafe { WaitForSingleObject(*proc, 0) == WAIT_OBJECT_0 } {
                Err(OpenError::Exited)
            } else {
                res
            }
        }
    }

    fn process_elevated() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elev = TOKEN_ELEVATION::default();
            let mut size = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some((&mut elev as *mut TOKEN_ELEVATION).cast()),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && elev.TokenIsElevated != 0
        }
    }

    // ---------- 共享状态与独立消息泵 ShellHook 监听线程 ----------

    #[derive(Default)]
    pub(crate) struct SharedHookState {
        pub bursts: HashMap<(MessengerClient, u32), Burst>,
        pub incoming: Vec<UnreadItem>,
        pub viewed: Vec<(MessengerClient, u32)>,
    }

    impl SharedHookState {
        const BURST_STALE_TTL: Duration = Duration::from_secs(60);
        const MAX_BURST_ENTRIES: usize = 64;

        pub fn prune_stale_bursts(&mut self, now: Instant) {
            self.bursts.retain(|_, b| {
                b.last
                    .is_some_and(|t| now.saturating_duration_since(t) < Self::BURST_STALE_TTL)
            });
            if self.bursts.len() > Self::MAX_BURST_ENTRIES {
                let mut by_age: Vec<(Option<Instant>, (MessengerClient, u32))> = self
                    .bursts
                    .iter()
                    .map(|(k, b)| (b.last, *k))
                    .collect();
                by_age.sort_by_key(|(t, _)| *t);
                let excess = by_age.len() - Self::MAX_BURST_ENTRIES;
                for (_, key) in by_age.into_iter().take(excess) {
                    self.bursts.remove(&key);
                }
            }
        }

        pub fn record_flash(&mut self, item: UnreadItem, now: Instant) -> bool {
            self.record_flash_with(item, now, |a, b| {
                let paths = client_paths(MessengerClient::Qq);
                qq_same_instance(a, b, &paths)
            })
        }

        pub(crate) fn record_flash_with(
            &mut self,
            item: UnreadItem,
            now: Instant,
            qq_same: impl Fn(u32, u32) -> bool,
        ) -> bool {
            self.prune_stale_bursts(now);
            let existing_idx = self.incoming.iter().position(|u| {
                u.client == item.client
                    && (u.pid == item.pid
                        || (item.client == MessengerClient::Qq && qq_same(u.pid, item.pid)))
            });
            let merged = existing_idx.map_or(item, |idx| {
                if item.client == MessengerClient::Qq {
                    merge_qq_unread(self.incoming[idx], item)
                } else {
                    item
                }
            });
            let burst_key = if item.client == MessengerClient::Qq {
                existing_idx.map_or((item.client, merged.pid), |idx| {
                    (item.client, self.incoming[idx].pid)
                })
            } else {
                (item.client, item.pid)
            };
            let triggered = self
                .bursts
                .entry(burst_key)
                .or_default()
                .attention(now, merged.window);
            if self.bursts.len() > Self::MAX_BURST_ENTRIES {
                self.prune_stale_bursts(now);
            }
            if !triggered {
                if let Some(idx) = existing_idx {
                    if item.client == MessengerClient::Qq {
                        self.incoming[idx] = merged;
                    }
                }
                return false;
            }
            if let Some(idx) = existing_idx {
                let old_pid = self.incoming[idx].pid;
                self.incoming[idx] = merged;
                if item.client == MessengerClient::Qq && old_pid != merged.pid {
                    if let Some(b) = self.bursts.remove(&(item.client, old_pid)) {
                        self.bursts.insert((item.client, merged.pid), b);
                    }
                }
            } else {
                self.incoming.push(merged);
            }
            true
        }

        pub fn clear_account(&mut self, client: MessengerClient, pid: u32) {
            self.bursts.remove(&(client, pid));
            self.incoming
                .retain(|u| !(u.client == client && u.pid == pid));
        }
    }

    pub(crate) unsafe fn run_shell_listener(
        shared: Arc<Mutex<SharedHookState>>,
        stop_rx: mpsc::Receiver<()>,
        on_wake: impl Fn() + Send + 'static,
    ) {
        struct ListenerCtx {
            shellhook_msg: u32,
            taskbar_created_msg: u32,
            all_paths: Vec<(MessengerClient, Vec<String>)>,
            shared: Arc<Mutex<SharedHookState>>,
            on_wake: Box<dyn Fn() + Send>,
        }

        unsafe extern "system" fn wndproc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ListenerCtx;
            if !ptr.is_null() {
                let ctx = &*ptr;
                if msg == ctx.taskbar_created_msg && msg != 0 {
                    let ok = RegisterShellHookWindow(hwnd).as_bool();
                    trace_event(format!("Explorer 重建任务栏，重新注册 ShellHook={ok}"));
                    (ctx.on_wake)();
                } else if msg == ctx.shellhook_msg
                    && matches!(
                        wp.0,
                        HSHELL_FLASH_CODE
                            | HSHELL_WINDOWACTIVATED_CODE
                            | HSHELL_RUDEAPPACTIVATED_CODE
                    )
                    && lp.0 != 0
                {
                    let target = HWND(lp.0 as *mut _);
                    if let Some(client) = identify_window_client(target, &ctx.all_paths) {
                        let paths = &ctx
                            .all_paths
                            .iter()
                            .find(|(c, _)| *c == client)
                            .unwrap()
                            .1;
                        let fg_pid = foreground_main_pid(client, paths);
                        let src_pid = window_pid(target);
                        let office_item = if MessengerClient::OFFICE.contains(&client)
                            && wp.0 == HSHELL_FLASH_CODE
                        {
                            office_flash_target(client, target, paths)
                        } else {
                            None
                        };
                        let account_pid = match client {
                            MessengerClient::WeChat => wechat_account_pid(src_pid, paths),
                            MessengerClient::WeCom
                            | MessengerClient::Feishu
                            | MessengerClient::DingTalk => {
                                office_item.map_or(src_pid, |u| u.pid)
                            }
                            MessengerClient::Qq => qq_account_pid(src_pid, paths),
                        };

                        if fg_pid == Some(account_pid) && account_pid != 0 {
                            if let Ok(mut st) = ctx.shared.lock() {
                                st.clear_account(client, account_pid);
                                if !st
                                    .viewed
                                    .iter()
                                    .any(|&(c, p)| c == client && p == account_pid)
                                {
                                    st.viewed.push((client, account_pid));
                                }
                            }
                            (ctx.on_wake)();
                        } else if wp.0 == HSHELL_FLASH_CODE {
                            let resolved = if MessengerClient::OFFICE.contains(&client) {
                                let Some(item) = office_item else {
                                    return LRESULT(0);
                                };
                                item
                            } else {
                                UnreadItem {
                                    client,
                                    pid: account_pid,
                                    window: target.0 as isize,
                                }
                            };
                            let queued = ctx
                                .shared
                                .lock()
                                .map(|mut st| st.record_flash(resolved, Instant::now()))
                                .unwrap_or(false);
                            trace_event(format!(
                                "{} 闪动 进程={} 窗口={:#x} 类名={} 入队={queued}",
                                client.name(),
                                resolved.pid,
                                resolved.window as usize,
                                class_name(target)
                            ));
                            if MessengerClient::OFFICE.contains(&client) && resolved.pid == 0 {
                                trace_event(describe_process_windows(client, src_pid));
                            }
                            if queued {
                                (ctx.on_wake)();
                            }
                        }
                    }
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls = w!("PawkitMessengerShellHookV2");
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: cls,
            ..Default::default()
        });
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls,
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        ) else {
            trace_event("创建 ShellHook 隐藏监听窗口失败");
            return;
        };

        let shellhook_msg = RegisterWindowMessageW(w!("SHELLHOOK"));
        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        for allowed in [shellhook_msg, taskbar_created_msg] {
            if allowed != 0 {
                let _ = ChangeWindowMessageFilterEx(hwnd, allowed, MSGFLT_ALLOW, None);
            }
        }
        let ok = shellhook_msg != 0 && RegisterShellHookWindow(hwnd).as_bool();
        trace_event(format!(
            "消息闪烁监听启动={ok} · 管理员权限={}",
            if process_elevated() { "是" } else { "否" }
        ));
        if !ok {
            let _ = DestroyWindow(hwnd);
            return;
        }

        let all_paths: Vec<(MessengerClient, Vec<String>)> = MessengerClient::ALL
            .into_iter()
            .map(|c| (c, client_paths(c)))
            .collect();

        let boxed_ctx = Box::new(ListenerCtx {
            shellhook_msg,
            taskbar_created_msg,
            all_paths,
            shared,
            on_wake: Box::new(on_wake),
        });
        let raw_ctx = Box::into_raw(boxed_ctx);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ctx as isize);

        let _ = SetTimer(hwnd, 1, 1000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if stop_rx.try_recv() != Err(mpsc::TryRecvError::Empty) {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = KillTimer(hwnd, 1);
        let _ = DeregisterShellHookWindow(hwnd);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
        drop(Box::from_raw(raw_ctx));
    }
}

/// 统一管理多客户端任务栏提醒、未读队列、前台消退、进程退出回收与后台非阻塞唤起。
pub struct MessengerFlashService {
    #[cfg(windows)]
    qq_toasts: qq_toasts::Watcher,
    #[cfg(windows)]
    shared: Arc<Mutex<win_impl::SharedHookState>>,
    #[cfg(windows)]
    stop_tx: Option<mpsc::Sender<()>>,
    #[cfg(windows)]
    thread_id: Option<u32>,
    #[cfg(windows)]
    targets: HashMap<UnreadItem, TrackedTarget>,
    #[cfg(windows)]
    processes: HashMap<u32, windows::core::Owned<windows::Win32::Foundation::HANDLE>>,
    unreads: Vec<UnreadItem>,
    preview_until: Option<Instant>,
    opening: Option<(UnreadItem, mpsc::Receiver<Result<TrackedTarget, OpenError>>)>,
    opening_confirm: Option<(UnreadItem, Instant)>,
    last_prune: Instant,
}

impl MessengerFlashService {
    pub fn start(on_wake: impl Fn() + Send + Sync + 'static) -> Self {
        #[cfg(windows)]
        {
            let shared = Arc::new(Mutex::new(win_impl::SharedHookState::default()));
            let shared_bg = shared.clone();
            let on_wake = Arc::new(on_wake);
            let shell_wake = on_wake.clone();
            let qq_toasts = qq_toasts::Watcher::start(false, shared.clone(), move || on_wake());
            let (stop_tx, stop_rx) = mpsc::channel();
            let (tid_tx, tid_rx) = mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("pawkit-shell-flash".into())
                .spawn(move || unsafe {
                    let tid = windows::Win32::System::Threading::GetCurrentThreadId();
                    let _ = tid_tx.send(tid);
                    win_impl::run_shell_listener(shared_bg, stop_rx, move || shell_wake());
                })
                .ok();
            let thread_id = tid_rx.recv_timeout(Duration::from_millis(500)).ok();
            Self {
                qq_toasts,
                shared,
                stop_tx: Some(stop_tx),
                thread_id,
                targets: HashMap::new(),
                processes: HashMap::new(),
                unreads: Vec::new(),
                preview_until: None,
                opening: None,
                opening_confirm: None,
                last_prune: Instant::now(),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = on_wake;
            Self {
                unreads: Vec::new(),
                preview_until: None,
                opening: None,
                opening_confirm: None,
                last_prune: Instant::now(),
            }
        }
    }

    /// 当前待读消息队列（按收到先后排序，最新在末尾）。
    pub fn unreads(&self) -> &[UnreadItem] {
        &self.unreads
    }

    pub fn preview(&mut self) {
        if self.unreads.is_empty() {
            self.preview_until = Some(Instant::now() + Duration::from_secs(18));
        }
    }

    pub fn presented_unreads(&self) -> &[UnreadItem] {
        const PREVIEW: [UnreadItem; 1] = [UnreadItem::unidentified(MessengerClient::WeChat)];
        if self.unreads.is_empty() && self.preview_until.is_some_and(|until| Instant::now() < until) {
            &PREVIEW
        } else {
            &self.unreads
        }
    }

    pub fn dismiss_preview(&mut self, target: Option<UnreadItem>) -> bool {
        if self.unreads.is_empty() && self.presented_unreads().first().copied() == target && target.is_some() {
            self.preview_until = None;
            true
        } else {
            false
        }
    }

    /// 忽略并清除指定未读提醒（不唤起客户端窗口），同时保留并刷新 5 秒闪烁合并窗口，
    /// 防止同一条消息残余的 `HSHELL_FLASH` 脉冲立刻重新弹出，而不影响后续真正的新消息。
    pub fn ignore_unread(&mut self, target: Option<UnreadItem>) -> bool {
        if self.dismiss_preview(target) {
            return true;
        }
        let Some(unread) = target.or_else(|| self.unreads.last().copied()) else {
            return false;
        };
        #[cfg(windows)]
        {
            let client = unread.client;
            let pid = unread.pid;
            let before = self.unreads.len();
            let qq_paths = (client == MessengerClient::Qq && pid != 0)
                .then(|| win_impl::client_paths(client));
            let tray_pid = qq_paths.as_deref().and_then(|paths| {
                self.unreads
                    .iter()
                    .any(|u| u.client == client && u.pid != pid && u.pid != 0)
                    .then(|| win_impl::qq_tray_pid_for_main(pid, paths))
                    .flatten()
            });
            let removed_items: Vec<UnreadItem> = self
                .unreads
                .iter()
                .copied()
                .filter(|u| {
                    u.client == client
                        && (u.pid == pid
                            || (pid != 0 && u.pid == 0)
                            || Some(u.pid) == tray_pid
                            || qq_paths
                                .as_deref()
                                .is_some_and(|paths| win_impl::qq_same_instance(u.pid, pid, paths)))
                })
                .collect();
            let removed_pids: Vec<u32> = removed_items.iter().map(|u| u.pid).collect();
            self.unreads
                .retain(|u| !(u.client == client && removed_pids.contains(&u.pid)));
            self.targets.retain(|u, _| self.unreads.contains(u));
            self.processes
                .retain(|p, _| self.unreads.iter().any(|u| u.pid == *p));
            if self
                .opening_confirm
                .is_some_and(|(u, _)| !self.unreads.contains(&u))
            {
                self.opening_confirm = None;
            }
            let now = Instant::now();
            let mut cleared_incoming = false;
            if let Ok(mut st) = self.shared.lock() {
                let incoming_before = st.incoming.len();
                st.incoming.retain(|u| {
                    !(u.client == client
                        && (u.pid == pid
                            || (pid != 0 && u.pid == 0)
                            || Some(u.pid) == tray_pid
                            || removed_pids.contains(&u.pid)
                            || qq_paths.as_deref().is_some_and(|paths| {
                                win_impl::qq_same_instance(u.pid, pid, paths)
                            })))
                });
                cleared_incoming = st.incoming.len() != incoming_before;

                let mut guard_burst = |p: u32, window: isize| {
                    let entry = st.bursts.entry((client, p)).or_default();
                    entry.last = Some(now);
                    if window != 0 {
                        entry.window = window;
                    }
                };
                guard_burst(pid, unread.window);
                for item in &removed_items {
                    guard_burst(item.pid, item.window);
                }
                if client == MessengerClient::Qq && pid != 0 {
                    guard_burst(0, unread.window);
                    if let Some(tp) = tray_pid {
                        guard_burst(tp, unread.window);
                    }
                }
            }
            self.unreads.len() != before || cleared_incoming
        }
        #[cfg(not(windows))]
        {
            let before = self.unreads.len();
            self.unreads.retain(|u| {
                !(u.client == unread.client
                    && (u.pid == unread.pid || (unread.pid != 0 && u.pid == 0)))
            });
            if self
                .opening_confirm
                .is_some_and(|(u, _)| !self.unreads.contains(&u))
            {
                self.opening_confirm = None;
            }
            self.unreads.len() != before
        }
    }

    /// 是否正在后台执行窗口/托盘唤起。
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// 每帧轻量轮询：提取新闪烁、处理用户主动切去客户端窗口的自动消退、回收已退出客户端、轮询后台唤起结果。
    pub fn poll_tick(&mut self, foreground_changed: bool, enabled: bool) -> MessengerTickOutcome {
        self.poll_tick_filtered(foreground_changed, enabled, &MessengerClient::ALL)
    }

    /// 按用户勾选的聊天软件子集执行轮询；未勾选的应用不触发提醒并即时清除历史未读。
    pub fn poll_tick_filtered(
        &mut self,
        foreground_changed: bool,
        enabled: bool,
        allowed: &[MessengerClient],
    ) -> MessengerTickOutcome {
        let mut out = MessengerTickOutcome::default();
        let allow_qq = enabled && allowed.contains(&MessengerClient::Qq);
        #[cfg(windows)]
        self.qq_toasts.set_enabled(allow_qq);
        if !enabled || allowed.is_empty() {
            if !self.unreads.is_empty() {
                self.clear_all();
                out.cleared_any = true;
            }
            return out;
        }
        let before_len = self.unreads.len();
        self.unreads.retain(|u| allowed.contains(&u.client));
        if self.unreads.len() != before_len {
            out.cleared_any = true;
        }

        #[cfg(windows)]
        {
            let (incoming, viewed_from_hook) = if let Ok(mut st) = self.shared.lock() {
                if !st.bursts.is_empty() {
                    st.prune_stale_bursts(Instant::now());
                }
                (
                    std::mem::take(&mut st.incoming),
                    std::mem::take(&mut st.viewed),
                )
            } else {
                (Vec::new(), Vec::new())
            };

            for (client, pid) in viewed_from_hook {
                if self.remove_account(client, pid) {
                    out.cleared_any = true;
                }
            }

            for item in incoming {
                if !allowed.contains(&item.client) {
                    continue;
                }
                let qq_paths = (item.client == MessengerClient::Qq)
                    .then(|| win_impl::client_paths(MessengerClient::Qq));
                let existing_pos = self.unreads.iter().position(|u| {
                    u.client == item.client
                        && (u.pid == item.pid
                            || qq_paths.as_deref().is_some_and(|paths| {
                                win_impl::qq_same_instance(u.pid, item.pid, paths)
                            }))
                });
                let merged = existing_pos.map_or(item, |pos| {
                    if item.client == MessengerClient::Qq {
                        win_impl::merge_qq_unread(self.unreads[pos], item)
                    } else {
                        item
                    }
                });
                if self.track_unread(merged) == Err(OpenError::Exited) {
                    continue;
                }
                if let Some(pos) = existing_pos {
                    let old = self.unreads.remove(pos);
                    if old != merged {
                        self.targets.remove(&old);
                    }
                }
                self.preview_until = None;
                self.unreads.push(merged);
                out.newest_alert = Some(merged);
            }

            // 每秒一次清理已退出的客户端进程，释放进程句柄；同时触发办公客户端前台复查（解决飞书恢复晚于前台事件导致提醒残留）
            let poll_due = !self.unreads.is_empty()
                && self.last_prune.elapsed() >= Duration::from_secs(1);
            if poll_due {
                self.last_prune = Instant::now();
                if self.prune_exited() {
                    out.cleared_any = true;
                }
            }

            // 前台窗口切换、新增未读或定时轮询时，检查用户是否已经切到了对应聊天软件主窗口
            let fg_clients = win_impl::foreground_check_clients(
                &self.unreads,
                foreground_changed || out.newest_alert.is_some(),
                poll_due,
            );
            for c in fg_clients {
                let paths = win_impl::client_paths(c);
                if let Some(fg_pid) = unsafe { win_impl::foreground_main_pid(c, &paths) } {
                    if self.remove_account(c, fg_pid) {
                        trace_event(format!("用户已查看 {} 进程 {fg_pid}，自动清除未读", c.name()));
                        out.cleared_any = true;
                    }
                }
            }

            // 检查后台单槽位唤起任务结果（绝不在 UI 线程阻塞等待）
            if let Some((unread, rx)) = &self.opening {
                let unread = *unread;
                match rx.try_recv() {
                    Ok(Ok(opened)) => {
                        self.opening = None;
                        let active_unread = if opened.unread != unread {
                            self.targets.remove(&unread);
                            self.targets.insert(opened.unread, opened);
                            if let Some(slot) = self.unreads.iter_mut().find(|u| **u == unread) {
                                *slot = opened.unread;
                            }
                            opened.unread
                        } else {
                            unread
                        };
                        let paths = win_impl::client_paths(active_unread.client);
                        let already_fg = match unsafe {
                            win_impl::foreground_main_pid(active_unread.client, &paths)
                        } {
                            Some(pid)
                                if active_unread.pid == 0
                                    || active_unread.pid == pid
                                    || (active_unread.client == MessengerClient::Qq
                                        && win_impl::qq_tray_pid_for_main(pid, &paths)
                                            == Some(active_unread.pid)) =>
                            {
                                self.remove_account(active_unread.client, pid);
                                out.cleared_any = true;
                                true
                            }
                            _ => false,
                        };
                        if !already_fg {
                            self.opening_confirm = Some((active_unread, Instant::now()));
                        }
                    }
                    Ok(Err(err)) => {
                        self.opening = None;
                        if err == OpenError::Exited {
                            self.remove_exact(unread);
                            out.cleared_any = true;
                        }
                        out.open_error = Some(err.user_message(unread.client));
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.opening = None;
                        out.open_error =
                            Some(format!("{}暂时无法响应，请从托盘打开", unread.client.name()));
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }

            if let Some((unread, started)) = self.opening_confirm {
                if !self.unreads.contains(&unread) {
                    self.opening_confirm = None;
                } else if started.elapsed() >= Duration::from_secs(4) {
                    self.opening_confirm = None;
                    let paths = win_impl::client_paths(unread.client);
                    match unsafe { win_impl::foreground_main_pid(unread.client, &paths) } {
                        Some(pid) if unread.pid == 0 || unread.pid == pid
                            || (unread.client == MessengerClient::Qq
                                && win_impl::qq_tray_pid_for_main(pid, &paths) == Some(unread.pid)) => {
                            self.remove_account(unread.client, pid);
                            out.cleared_any = true;
                        }
                        _ => {
                            out.open_error = Some(format!(
                                "{}尚未切到前台，可从任务栏或托盘打开",
                                unread.client.name()
                            ));
                        }
                    }
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = foreground_changed;
        }

        out
    }

    /// 异步唤起指定未读项（或在 `target_opt` 为 `None` 时唤起最新一条未读）。
    pub fn request_open(
        &mut self,
        target_opt: Option<UnreadItem>,
        allow_wechat_tray: bool,
        on_done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.request_open_with_hotkey(target_opt, allow_wechat_tray, None, on_done)
    }

    /// 异步唤起指定未读项；当微信隐藏在托盘且提供了有效 `wechat_hotkey`（如 `"Ctrl+Alt+W"`）时，
    /// 优先尝试全局快捷键唤起并校验 280ms，未现身且允许托盘时自动静默回退到托盘唤起。
    pub fn request_open_with_hotkey(
        &mut self,
        target_opt: Option<UnreadItem>,
        allow_wechat_tray: bool,
        wechat_hotkey: Option<&str>,
        on_done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        let Some(unread) = target_opt.or_else(|| self.unreads.last().copied()) else {
            return Ok(());
        };
        #[cfg(windows)]
        {
            self.prune_exited();
            if !self.unreads.contains(&unread) && self.targets.get(&unread).is_none() {
                return Err(OpenError::Exited.user_message(unread.client));
            }
            if self.opening.is_some() {
                return Err(OpenError::Busy.user_message(unread.client));
            }
            let allow_tray = unread.client == MessengerClient::WeChat && allow_wechat_tray;
            let parsed_hotkey = if unread.client == MessengerClient::WeChat {
                wechat_hotkey.and_then(parse_wechat_hotkey)
            } else {
                None
            };
            let req = win_impl::OpenRequest {
                unread,
                target: self.targets.get(&unread).copied(),
                allow_tray,
                wechat_hotkey: parsed_hotkey,
            };
            match req.start(on_done) {
                Ok(rx) => {
                    self.opening = Some((unread, rx));
                    Ok(())
                }
                Err(err) => Err(err.user_message(unread.client)),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (allow_wechat_tray, wechat_hotkey, on_done, unread);
            Ok(())
        }
    }

    pub fn clear_all(&mut self) {
        self.unreads.clear();
        self.opening = None;
        self.opening_confirm = None;
        #[cfg(windows)]
        {
            self.targets.clear();
            self.processes.clear();
            if let Ok(mut st) = self.shared.lock() {
                st.bursts.clear();
                st.incoming.clear();
            }
        }
    }

    #[cfg(windows)]
    fn track_unread(&mut self, unread: UnreadItem) -> Result<(), OpenError> {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        };
        if unread.pid == 0 {
            return Ok(());
        }
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                unread.pid,
            )
        }
        .map_err(|_| OpenError::Exited)?;
        let owned = unsafe { windows::core::Owned::new(raw) };
        let started = win_impl::process_started(*owned).ok_or(OpenError::Unavailable)?;
        let target = TrackedTarget { unread, started };
        let verified = win_impl::check_target(target)?;
        self.processes.insert(unread.pid, verified);
        self.targets.insert(unread, target);
        Ok(())
    }

    #[cfg(windows)]
    fn remove_account(&mut self, client: MessengerClient, pid: u32) -> bool {
        let before = self.unreads.len();
        let qq_paths = (client == MessengerClient::Qq && pid != 0)
            .then(|| win_impl::client_paths(client));
        let tray_pid = qq_paths.as_deref().and_then(|paths| {
            self.unreads
                .iter()
                .any(|u| u.client == client && u.pid != pid && u.pid != 0)
                .then(|| win_impl::qq_tray_pid_for_main(pid, paths))
                .flatten()
        });
        let removed_pids: Vec<u32> = self
            .unreads
            .iter()
            .filter(|u| {
                u.client == client
                    && (u.pid == pid
                        || (pid != 0 && u.pid == 0)
                        || Some(u.pid) == tray_pid
                        || qq_paths
                            .as_deref()
                            .is_some_and(|paths| win_impl::qq_same_instance(u.pid, pid, paths)))
            })
            .map(|u| u.pid)
            .collect();
        self.unreads.retain(|u| {
            !(u.client == client && removed_pids.contains(&u.pid))
        });
        self.targets
            .retain(|u, _| self.unreads.contains(u));
        self.processes
            .retain(|p, _| self.unreads.iter().any(|u| u.pid == *p));
        if let Ok(mut st) = self.shared.lock() {
            st.clear_account(client, pid);
            for rp in removed_pids {
                st.clear_account(client, rp);
            }
            if client == MessengerClient::Qq && pid != 0 {
                st.clear_account(client, 0);
                if let Some(tray_pid) = tray_pid {
                    st.clear_account(client, tray_pid);
                }
            }
        }
        self.unreads.len() != before
    }

    #[cfg(windows)]
    fn remove_exact(&mut self, unread: UnreadItem) {
        self.unreads.retain(|u| *u != unread);
        self.targets.remove(&unread);
        self.processes
            .retain(|p, _| self.unreads.iter().any(|u| u.pid == *p));
        if let Ok(mut st) = self.shared.lock() {
            st.clear_account(unread.client, unread.pid);
        }
    }

    #[cfg(windows)]
    fn prune_exited(&mut self) -> bool {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::System::Threading::WaitForSingleObject;

        let mut exited_items = Vec::new();
        for &u in &self.unreads {
            if u.pid == 0 {
                if win_impl::client_processes(u.client).is_some_and(|pids| pids.is_empty()) {
                    exited_items.push(u);
                }
                continue;
            }
            let dead = match self.processes.get(&u.pid) {
                Some(h) => unsafe { WaitForSingleObject(**h, 0) == WAIT_OBJECT_0 },
                None => true,
            };
            if dead {
                exited_items.push(u);
            }
        }
        let changed = !exited_items.is_empty();
        for u in exited_items {
            self.remove_exact(u);
        }
        changed
    }
}

impl Drop for MessengerFlashService {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if let Some(tx) = self.stop_tx.take() {
                let _ = tx.send(());
            }
            if let Some(tid) = self.thread_id.take() {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                        tid,
                        windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        }
    }
}

#[derive(Default, Debug)]
pub struct MessengerTickOutcome {
    pub newest_alert: Option<UnreadItem>,
    pub cleared_any: bool,
    pub open_error: Option<String>,
}

#[cfg(all(test, windows))]
mod tests {
    use super::win_impl::*;
    use super::*;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcess;
    use windows::Win32::UI::WindowsAndMessaging::*;

    // 并行单元测试共享同一个测试宿主进程 PID，串行化顶层合成 HWND 测试避免跨线程 EnumWindows 互相干扰
    static WIN_TEST_LOCK: Mutex<()> = Mutex::new(());

    unsafe extern "system" fn dummy_wndproc(
        h: HWND,
        m: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }

    fn run_open_for_test(unread: UnreadItem, paths: &[String]) -> Result<(), OpenError> {
        let started = process_started(unsafe { GetCurrentProcess() }).unwrap();
        let target = (unread.pid != 0).then_some(TrackedTarget { unread, started });
        OpenRequest {
            unread,
            target,
            allow_tray: true,
            wechat_hotkey: None,
        }
        .run_with_paths(paths)
        .map(|_| ())
    }

    #[test]
    fn wechatappex_and_spoofed_publishers_are_strictly_rejected() {
        assert!(publisher_allowed_for(
            MessengerClient::WeChat,
            "Weixin.exe",
            "Tencent Technology (Shenzhen) Company Limited"
        ));
        assert!(publisher_allowed_for(
            MessengerClient::WeChat,
            "WeChat.exe",
            "Tencent"
        ));
        assert!(
            !publisher_allowed_for(MessengerClient::WeChat, "WeChatAppEx.exe", "Tencent"),
            "绝不能把小程序/渲染辅助进程 WeChatAppEx.exe 识别为微信主窗口"
        );
        assert!(publisher_allowed_for(
            MessengerClient::Feishu,
            "Feishu.exe",
            "Beijing Feishu Technology Co., Ltd."
        ));
        assert!(publisher_allowed_for(
            MessengerClient::DingTalk,
            "DingTalk.exe",
            "Alibaba Group."
        ));
        assert!(!publisher_allowed_for(
            MessengerClient::Feishu,
            "Feishu.exe",
            "Tencent"
        ));
        assert!(!publisher_allowed_for(
            MessengerClient::DingTalk,
            "DingTalk.exe",
            "Unknown"
        ));
    }

    #[test]
    fn clicking_wechat_alert_never_shows_hidden_qt_frame_or_helper_window() {
        let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let inst = GetModuleHandleW(None).unwrap().into();
            let qt_cls = w!("Qt51514QWindowIcon");
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: inst,
                lpszClassName: qt_cls,
                ..Default::default()
            });
            // 复现微信 4.x 缩入系统托盘时的隐藏 Qt 主窗口（带 WS_OVERLAPPEDWINDOW，但未显示）：
            // 旧实现直接对其调用 ShowWindow(SW_SHOW) 会导致微信白屏死锁！
            let hidden_qt = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                qt_cls,
                w!("Peeko synthetic WeChat4"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                820,
                620,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let hidden_helper = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                inst,
                None,
            )
            .unwrap();

            let paths = [normalized_path(
                &std::env::current_exe().unwrap().to_string_lossy(),
            )];
            let pid = std::process::id();

            let res_qt = run_open_for_test(
                UnreadItem {
                    client: MessengerClient::WeChat,
                    pid,
                    window: hidden_qt.0 as isize,
                },
                &paths,
            );
            let qt_visible = IsWindowVisible(hidden_qt).as_bool();

            let res_helper = run_open_for_test(
                UnreadItem {
                    client: MessengerClient::WeChat,
                    pid,
                    window: hidden_helper.0 as isize,
                },
                &paths,
            );
            let helper_visible = IsWindowVisible(hidden_helper).as_bool();

            let _ = DestroyWindow(hidden_qt);
            let _ = DestroyWindow(hidden_helper);

            assert!(
                !qt_visible && res_qt.is_err(),
                "点击查看绝不能把缩在托盘的隐藏微信 Qt 主框架强行 SW_SHOW 出来导致白屏卡死"
            );
            assert!(
                !helper_visible && res_helper.is_err(),
                "点击查看绝不能把隐藏辅助窗口显示出来"
            );
        }
    }

    #[test]
    fn qq_and_office_clients_never_show_hidden_helpers_or_ambiguous_frames() {
        let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let inst = GetModuleHandleW(None).unwrap().into();
            let paths = [normalized_path(
                &std::env::current_exe().unwrap().to_string_lossy(),
            )];
            let pid = std::process::id();
            let helper = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -10000,
                -10000,
                400,
                500,
                None,
                None,
                inst,
                None,
            )
            .unwrap();

            for client in [
                MessengerClient::WeCom,
                MessengerClient::Feishu,
                MessengerClient::DingTalk,
                MessengerClient::Qq,
            ] {
                let res = run_open_for_test(
                    UnreadItem {
                        client,
                        pid,
                        window: helper.0 as isize,
                    },
                    &paths,
                );
                assert!(res.is_err(), "{} 辅助窗必须被拒绝唤起", client.name());
                assert!(!IsWindowVisible(helper).as_bool());
            }
            let _ = DestroyWindow(helper);

            // 验证办公软件同进程多窗口歧义拒绝与归属弹窗解析
            let started = process_started(GetCurrentProcess()).unwrap();
            for (client, cls) in [
                (MessengerClient::WeCom, w!("WeWorkWindow")),
                (MessengerClient::Feishu, w!("Chrome_WidgetWin_1")),
                (MessengerClient::DingTalk, w!("StandardFrame_DingTalk")),
            ] {
                let _ = RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(dummy_wndproc),
                    hInstance: inst,
                    lpszClassName: cls,
                    ..Default::default()
                });
                let first = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    cls,
                    w!("Peeko office test"),
                    WS_OVERLAPPEDWINDOW,
                    -10000,
                    -10000,
                    420,
                    520,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap();
                let target = TrackedTarget {
                    unread: UnreadItem {
                        client,
                        pid,
                        window: first.0 as isize,
                    },
                    started,
                };
                assert!(office_ready_with_paths(target, &paths));

                let owned_popup = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    -10000,
                    -10000,
                    200,
                    120,
                    first,
                    None,
                    inst,
                    None,
                )
                .unwrap();
                assert_eq!(
                    office_flash_target(client, owned_popup, &paths),
                    Some(target.unread),
                    "属于唯一主窗口的子弹窗应自动归属到主窗口"
                );
                let _ = DestroyWindow(owned_popup);

                let second = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    cls,
                    w!("Peeko office test 2"),
                    WS_OVERLAPPEDWINDOW,
                    -10000,
                    -10000,
                    420,
                    520,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap();
                assert!(
                    !office_ready_with_paths(target, &paths),
                    "同进程出现多个主窗口后不得盲猜唤起"
                );
                let _ = DestroyWindow(first);
                let _ = DestroyWindow(second);
            }
        }
    }

    #[test]
    fn messenger_open_lane_caps_to_single_concurrent_worker() {
        let (rel_tx, rel_rx) = mpsc::channel();
        let (rdy_tx, rdy_rx) = mpsc::channel();
        let lease = MESSENGER_OPEN.acquire().unwrap();
        let worker = lease
            .spawn(move || {
                rdy_tx.send(()).unwrap();
                let _ = rel_rx.recv();
            })
            .unwrap();
        rdy_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        for client in MessengerClient::ALL {
            let res = OpenRequest {
                unread: UnreadItem::unidentified(client),
                target: None,
                allow_tray: true,
                wechat_hotkey: None,
            }
            .start(|| {});
            assert_eq!(res.unwrap_err(), OpenError::Busy);
        }

        rel_tx.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(MESSENGER_OPEN.active(), 0);
    }

    #[test]
    fn multi_account_tray_exclusion_and_burst_rearm_behave_accurately() {
        let r1 = RECT {
            left: 100,
            top: 1000,
            right: 124,
            bottom: 1024,
        };
        let r2 = RECT {
            left: 130,
            top: 1000,
            right: 154,
            bottom: 1024,
        };
        assert_eq!(remaining_tray_button(&[r1, r2], &[Some(r1)]), Some(1));
        assert_eq!(remaining_tray_button(&[r1, r2], &[None]), None);
        // A single verified account may use its unique named button without icon coordinates.
        assert_eq!(remaining_tray_button(&[r1], &[]), Some(0));
        assert_eq!(remaining_tray_button(&[r1, r2], &[]), None);
        assert!(wechat_tray_name("微信\n新消息"));
        assert!(wechat_tray_name("Weixin（新消息）"));
        assert!(wechat_tray_name("WeChat: new messages"));
        assert!(!wechat_tray_name("微信输入法"));
        assert!(!wechat_tray_name("微信开发者工具"));
        assert!(!wechat_tray_name("WeChat DevTools"));

        let mut st = SharedHookState::default();
        let t0 = Instant::now();
        let item = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 4242,
            window: 0x1001,
        };
        assert!(st.record_flash(item, t0));
        assert!(!st.record_flash(item, t0 + Duration::from_secs(1)));
        st.clear_account(MessengerClient::WeChat, 4242);
        assert!(
            st.record_flash(item, t0 + Duration::from_secs(2)),
            "用户查看账号并清除后，再次收起的新消息不得被 5 秒合并窗口吞掉"
        );
    }

    #[test]
    fn wechat4_sibling_pids_tray_classes_and_single_owner_fallback_work_safely() {
        // 1. 微信 4.x 同账号兄弟进程：8024(主/托盘) 与 45540(闪动窗) 同在 explorer(18572) 下
        let mut single_parents = HashMap::new();
        single_parents.insert(8024, 18572);
        single_parents.insert(45540, 18572);
        assert_eq!(account_tray_pid(45540, &[8024], &single_parents), Some(8024));

        // 即使父进程已退出导致进程树断链，唯一托盘宿主也可安全匹配
        let mut orphan_parents = HashMap::new();
        orphan_parents.insert(8024, 18572);
        orphan_parents.insert(45540, 99999);
        assert_eq!(account_tray_pid(45540, &[8024], &orphan_parents), Some(8024));

        // 2. 多开场景：同在 explorer(18572) 下有两个独立微信账号时，同级进程绝不跨账号乱猜
        let mut dual_parents = HashMap::new();
        dual_parents.insert(100, 18572);
        dual_parents.insert(101, 100);
        dual_parents.insert(102, 100);
        dual_parents.insert(200, 18572);
        dual_parents.insert(201, 200);
        dual_parents.insert(300, 18572);
        assert_eq!(
            account_tray_pid(102, &[101, 201], &dual_parents),
            Some(101),
            "同一微信根进程 100 下的兄弟进程 102 应精确归属到同树托盘宿主 101"
        );
        assert_eq!(
            account_tray_pid(300, &[101, 201], &dual_parents),
            None,
            "explorer 下存在两个独立微信账号时，不得猜测归属"
        );
        assert_eq!(
            account_tray_pid(18572, &[101, 201], &dual_parents),
            None
        );

        // 3. 托盘窗口类名识别：覆盖微信 4.x / Qt 托盘类，排除普通主窗口与辅助窗
        assert!(is_wechat_tray_class("WxTrayIconMessageWindowClass"));
        assert!(is_wechat_tray_class("WeixinTrayIconWindow"));
        assert!(is_wechat_tray_class("WeChatTrayWnd"));
        assert!(is_wechat_tray_class("Qt51514TrayWindow"));
        assert!(!is_wechat_tray_class("WeChatMainWndForPC"));
        assert!(!is_wechat_tray_class("Qt51514QWindowIcon"));
        assert!(!is_wechat_tray_class("STATIC"));
        assert!(!is_wechat_tray_class("Chrome_WidgetWin_0"));

        // 4. QQ / 办公客户端同账号进程家族识别不跨越 explorer
        assert_eq!(
            same_client_family_pids(102, &[100, 101, 102, 200, 201], &dual_parents),
            vec![102, 100, 101]
        );
        assert_eq!(
            same_client_family_pids(201, &[100, 101, 102, 200, 201], &dual_parents),
            vec![201, 200]
        );
    }

    #[test]
    fn dingtalk_9x_distinguishes_qt_main_window_from_hidden_dialogs_and_small_frames() {
        let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let inst = GetModuleHandleW(None).unwrap().into();
            for cls in [w!("StandardFrame_DingTalk"), w!("Qt51511QWindowIcon")] {
                let _ = RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(dummy_wndproc),
                    hInstance: inst,
                    lpszClassName: cls,
                    ..Default::default()
                });
            }
            let paths = [normalized_path(
                &std::env::current_exe().unwrap().to_string_lossy(),
            )];
            let pid = std::process::id();
            let started = process_started(GetCurrentProcess()).unwrap();

            // 1. 钉钉 9.x（StandardFrame_DingTalk 主窗 + 3 个隐藏 Qt 对话框）：最小化或隐藏到托盘都能精准归属
            for (state, frame_style) in [("最小化", 0x260f_0000u32), ("隐藏到托盘", 0x060f_0000)] {
                let main = CreateWindowExW(
                    WINDOW_EX_STYLE(0x100),
                    w!("StandardFrame_DingTalk"),
                    w!("Pawkit synthetic DingTalk"),
                    WINDOW_STYLE(frame_style),
                    -10000,
                    -10000,
                    1200,
                    800,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap();
                let dialogs = [0; 3].map(|_| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0x100),
                        w!("Qt51511QWindowIcon"),
                        w!(""),
                        WINDOW_STYLE(0x86cf_0000),
                        -10000,
                        -10000,
                        655,
                        517,
                        None,
                        None,
                        inst,
                        None,
                    )
                    .unwrap()
                });
                let original = TrackedTarget {
                    unread: UnreadItem {
                        client: MessengerClient::DingTalk,
                        pid,
                        window: main.0 as isize,
                    },
                    started,
                };
                assert!(
                    dialogs
                        .iter()
                        .all(|d| !office_main_window(*d, MessengerClient::DingTalk)),
                    "{state}：存在 StandardFrame 主窗口时隐藏 Qt 对话框不得算作主窗口"
                );
                assert!(office_ready_with_paths(original, &paths));
                assert_eq!(
                    office_flash_target(MessengerClient::DingTalk, main, &paths),
                    Some(original.unread)
                );
                assert_eq!(
                    office_flash_target(MessengerClient::DingTalk, dialogs[0], &paths),
                    Some(UnreadItem::unidentified(MessengerClient::DingTalk))
                );
                let _ = DestroyWindow(main);
                for dialog in dialogs {
                    let _ = DestroyWindow(dialog);
                }
            }

            // 2. 钉钉 9.x 无 StandardFrame：无标题栏 Qt 主窗口 + 3 个带标题栏的隐藏 Qt 对话框
            for (state, main_style) in [
                ("显示", 0x960f_0000u32),
                ("最小化", 0xb60f_0000),
                ("隐藏到托盘", 0x860f_0000),
            ] {
                assert!(dingtalk_frameless_main_style(main_style));
                assert!(!dingtalk_frameless_main_style(0x86cf_0000));
                let main = CreateWindowExW(
                    WINDOW_EX_STYLE(0x100),
                    w!("Qt51511QWindowIcon"),
                    w!("Pawkit synthetic DingTalk Qt"),
                    WINDOW_STYLE(main_style),
                    -10000,
                    -10000,
                    1200,
                    800,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap();
                let dialogs = [0; 3].map(|_| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0x100),
                        w!("Qt51511QWindowIcon"),
                        w!(""),
                        WINDOW_STYLE(0x86cf_0000),
                        -10000,
                        -10000,
                        655,
                        517,
                        None,
                        None,
                        inst,
                        None,
                    )
                    .unwrap()
                });
                let original = TrackedTarget {
                    unread: UnreadItem {
                        client: MessengerClient::DingTalk,
                        pid,
                        window: main.0 as isize,
                    },
                    started,
                };
                assert_eq!(
                    office_flash_target(MessengerClient::DingTalk, main, &paths),
                    Some(original.unread),
                    "{state}：无标题栏 Qt 主窗口闪动必须唯一对应自身"
                );
                assert!(office_ready_with_paths(original, &paths));
                assert_eq!(
                    office_flash_target(MessengerClient::DingTalk, dialogs[0], &paths),
                    Some(UnreadItem::unidentified(MessengerClient::DingTalk)),
                    "{state}：无归属关系的隐藏 Qt 对话框不得借用主窗口"
                );
                let diag = describe_process_windows(MessengerClient::DingTalk, pid);
                assert!(
                    diag.contains("Qt51511QWindowIcon")
                        && diag.contains("655×517")
                        && !diag.contains("Pawkit synthetic"),
                    "{state}：诊断日志应仅记类名和尺寸，绝不记录标题：{diag}"
                );
                let _ = DestroyWindow(main);
                for dialog in dialogs {
                    let _ = DestroyWindow(dialog);
                }
            }

            // 3. 两个同样式 Qt 主窗口并存时绝不猜测归属
            for style in [0x16cf_0000u32, 0x860f_0000] {
                let pair = [0; 2].map(|_| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0x100),
                        w!("Qt51511QWindowIcon"),
                        w!(""),
                        WINDOW_STYLE(style),
                        -10000,
                        -10000,
                        1200,
                        800,
                        None,
                        None,
                        inst,
                        None,
                    )
                    .unwrap()
                });
                assert_eq!(
                    office_flash_target(MessengerClient::DingTalk, pair[0], &paths),
                    Some(UnreadItem::unidentified(MessengerClient::DingTalk))
                );
                for window in pair {
                    let _ = DestroyWindow(window);
                }
            }

            // 4. 最小化的 220×220 小 StandardFrame 凭恢复尺寸排除，不遮挡真实 Qt 主窗口；原主窗口重建需同进程且可信
            let small = CreateWindowExW(
                WINDOW_EX_STYLE(0x100),
                w!("StandardFrame_DingTalk"),
                w!(""),
                WINDOW_STYLE(0x060f_0000),
                -10000,
                -10000,
                220,
                220,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let qt = CreateWindowExW(
                WINDOW_EX_STYLE(0x100),
                w!("Qt51511QWindowIcon"),
                w!(""),
                WINDOW_STYLE(0x860f_0000),
                -10000,
                -10000,
                1200,
                800,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            let _ = ShowWindow(small, SW_SHOWMINNOACTIVE);
            assert!(IsIconic(small).as_bool());
            assert!(!office_main_window(small, MessengerClient::DingTalk));
            let original = TrackedTarget {
                unread: UnreadItem {
                    client: MessengerClient::DingTalk,
                    pid,
                    window: qt.0 as isize,
                },
                started,
            };
            assert_eq!(
                office_flash_target(MessengerClient::DingTalk, qt, &paths),
                Some(original.unread)
            );
            assert!(office_ready_with_paths(original, &paths));

            let new_main = CreateWindowExW(
                WINDOW_EX_STYLE(0x100),
                w!("Qt51511QWindowIcon"),
                w!(""),
                WINDOW_STYLE(0x860f_0000),
                -10000,
                -10000,
                1200,
                800,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            assert_eq!(
                rebuild_office_target(original, &paths),
                None,
                "原窗口存活时禁止重绑"
            );
            let _ = DestroyWindow(qt);
            let rebuilt = TrackedTarget {
                unread: UnreadItem {
                    window: new_main.0 as isize,
                    ..original.unread
                },
                ..original
            };
            assert_eq!(rebuild_office_target(original, &paths), Some(rebuilt));
            assert_eq!(
                rebuild_office_target(
                    TrackedTarget {
                        started: started.wrapping_add(1),
                        ..original
                    },
                    &paths
                ),
                None,
                "禁止重绑到复用 PID 的新进程"
            );
            let _ = DestroyWindow(small);
            let _ = DestroyWindow(new_main);
        }
    }

    #[test]
    fn feishu_standalone_windows_attribute_to_main_and_tray_uses_relaunch() {
        // 1. 唤起路径：飞书隐藏在托盘时绝不强行 SW_SHOW，改为单实例 Relaunch；最小化在任务栏照常 Restore
        assert_eq!(
            office_wake_route(MessengerClient::Feishu, false, false),
            OfficeWakeRoute::Relaunch
        );
        assert_eq!(
            office_wake_route(MessengerClient::Feishu, false, true),
            OfficeWakeRoute::Relaunch
        );
        assert_eq!(
            office_wake_route(MessengerClient::Feishu, true, true),
            OfficeWakeRoute::Restore
        );
        assert_eq!(
            office_wake_route(MessengerClient::Feishu, true, false),
            OfficeWakeRoute::Focus
        );
        assert_eq!(
            office_wake_route(MessengerClient::DingTalk, false, false),
            OfficeWakeRoute::Show
        );
        assert_eq!(
            office_wake_route(MessengerClient::WeCom, true, true),
            OfficeWakeRoute::Restore
        );

        // 2. 办公客户端恢复晚于前台事件时，定时轮询必须复查前台以清除飞书提醒
        let pending = [
            UnreadItem {
                client: MessengerClient::Feishu,
                pid: 21,
                window: 42,
            },
            UnreadItem::unidentified(MessengerClient::DingTalk),
            UnreadItem {
                client: MessengerClient::WeChat,
                pid: 22,
                window: 43,
            },
        ];
        assert_eq!(
            foreground_check_clients(&pending, true, false),
            vec![
                MessengerClient::Feishu,
                MessengerClient::DingTalk,
                MessengerClient::WeChat
            ]
        );
        assert!(foreground_check_clients(&pending, false, false).is_empty());
        assert_eq!(
            foreground_check_clients(&pending, false, true),
            vec![MessengerClient::Feishu]
        );

        // 3. 飞书独立会话/文档窗口归属与最小化恢复尺寸判定
        let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let inst = GetModuleHandleW(None).unwrap().into();
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: inst,
                lpszClassName: w!("Chrome_WidgetWin_1"),
                ..Default::default()
            });
            let paths = [normalized_path(
                &std::env::current_exe().unwrap().to_string_lossy(),
            )];
            let pid = std::process::id();
            let started = process_started(GetCurrentProcess()).unwrap();

            for (state, main_style) in [("显示", 0x16cf_0000u32), ("隐藏到托盘", 0x06cf_0000)] {
                let make = |title, style| {
                    CreateWindowExW(
                        WINDOW_EX_STYLE(0x0020_0100),
                        w!("Chrome_WidgetWin_1"),
                        title,
                        WINDOW_STYLE(style),
                        -10000,
                        -10000,
                        1200,
                        800,
                        None,
                        None,
                        inst,
                        None,
                    )
                    .unwrap()
                };
                let main = make(w!("飞书"), main_style);
                let chat = make(w!("项目讨论独立窗口"), 0x16cf_0000);
                let original = TrackedTarget {
                    unread: UnreadItem {
                        client: MessengerClient::Feishu,
                        pid,
                        window: main.0 as isize,
                    },
                    started,
                };
                assert!(
                    !office_main_window(chat, MessengerClient::Feishu),
                    "{state}：飞书独立会话窗口不得被当成第二个冲突主窗口"
                );
                assert!(office_ready_with_paths(original, &paths));
                assert_eq!(
                    office_flash_target(MessengerClient::Feishu, main, &paths),
                    Some(original.unread)
                );
                assert_eq!(
                    office_flash_target(MessengerClient::Feishu, chat, &paths),
                    Some(original.unread),
                    "{state}：独立会话窗口闪动应归属到同进程飞书主窗口"
                );

                // 同进程再出现第二个应用名主窗口时不得盲猜
                let lookalike = make(w!("Feishu"), 0x16cf_0000);
                assert_eq!(
                    office_flash_target(MessengerClient::Feishu, chat, &paths),
                    Some(UnreadItem::unidentified(MessengerClient::Feishu))
                );
                let _ = DestroyWindow(lookalike);
                let _ = DestroyWindow(main);
                assert!(
                    office_main_window(chat, MessengerClient::Feishu),
                    "{state}：找不到主窗口时沿用通用规则"
                );
                let _ = DestroyWindow(chat);
            }

            // 最小化后的同名小窗（220×220）凭 GetWindowPlacement 恢复尺寸排除，不影响主窗口与独立会话归属
            let make_sized = |title, w_px, h_px| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Chrome_WidgetWin_1"),
                    title,
                    WS_OVERLAPPEDWINDOW,
                    -10000,
                    -10000,
                    w_px,
                    h_px,
                    None,
                    None,
                    inst,
                    None,
                )
                .unwrap()
            };
            let main = make_sized(w!("飞书"), 998, 726);
            let small = make_sized(w!("Feishu"), 220, 220);
            let chat = make_sized(w!("独立会话"), 400, 500);
            for window in [main, small] {
                let _ = ShowWindow(window, SW_SHOWMINNOACTIVE);
                assert!(IsIconic(window).as_bool());
            }
            let original = TrackedTarget {
                unread: UnreadItem {
                    client: MessengerClient::Feishu,
                    pid,
                    window: main.0 as isize,
                },
                started,
            };
            assert!(
                !office_main_window(small, MessengerClient::Feishu),
                "220×220 小窗最小化后必须凭恢复尺寸排除"
            );
            assert!(office_ready_with_paths(original, &paths));
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, main, &paths),
                Some(original.unread)
            );
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, chat, &paths),
                Some(original.unread),
                "同名小窗不得干扰独立会话归属"
            );
            assert_eq!(
                office_flash_target(MessengerClient::Feishu, small, &paths),
                Some(UnreadItem::unidentified(MessengerClient::Feishu)),
                "同名小窗自身闪动不得借用主窗口"
            );
            for window in [chat, small, main] {
                let _ = DestroyWindow(window);
            }
        }
    }

    #[test]
    fn wechat_hotkey_sendinput_abi_sequence_and_visibility_guard_are_safe() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(std::mem::size_of::<RawInput>(), 40);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(std::mem::size_of::<RawInput>(), 28);

        // 校验组合键按下与逆序抬起顺序
        assert_eq!(
            hotkey_sequence(WeChatHotkey::default_ctrl_alt_w()),
            vec![
                (VK_CONTROL, false),
                (VK_MENU, false),
                (b'W' as u16, false),
                (b'W' as u16, true),
                (VK_MENU, true),
                (VK_CONTROL, true),
            ]
        );
        let win_alt_f1 = parse_wechat_hotkey("Win+Alt+F1").unwrap();
        assert_eq!(
            hotkey_sequence(win_alt_f1),
            vec![
                (VK_MENU, false),
                (VK_LWIN, false),
                (0x70, false),
                (0x70, true),
                (VK_LWIN, true),
                (VK_MENU, true),
            ]
        );

        // 校验可见性守卫：隐藏 Qt 窗返回 None（可走热键），可见 Qt 窗返回 Some（严禁发送切换热键防误隐藏）
        let _lock = WIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let inst = GetModuleHandleW(None).unwrap().into();
            let qt_cls = w!("Qt51514QWindowIcon");
            let _ = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: inst,
                lpszClassName: qt_cls,
                ..Default::default()
            });
            let paths = [normalized_path(
                &std::env::current_exe().unwrap().to_string_lossy(),
            )];

            let hidden_qt = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                qt_cls,
                w!("Pawkit hidden WeChat"),
                WS_OVERLAPPEDWINDOW,
                -10000,
                -10000,
                820,
                620,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            assert_eq!(
                any_visible_wechat_main_window(&paths),
                None,
                "隐藏的微信主窗不应触发可见性拦截"
            );

            let visible_qt = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                qt_cls,
                w!("Pawkit visible WeChat"),
                WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0),
                -10000,
                -10000,
                820,
                620,
                None,
                None,
                inst,
                None,
            )
            .unwrap();
            assert_eq!(
                any_visible_wechat_main_window(&paths),
                Some(visible_qt),
                "已有可见微信主窗时必须检出并拦截切换热键，防止误隐藏"
            );

            let _ = DestroyWindow(visible_qt);
            let _ = DestroyWindow(hidden_qt);
        }
    }

    #[test]
    fn qq_flash_deduplicates_unidentified_tray_and_main_pids_with_upgrade() {
        let mut st = SharedHookState::default();
        let t0 = Instant::now();
        let same_family = |a: u32, b: u32| a == b || a == 0 || b == 0 || (a == 100 && b == 200) || (a == 200 && b == 100);

        // 1. 未识别 QQ toast (pid=0) 入队
        let toast_unknown = UnreadItem::unidentified(MessengerClient::Qq);
        assert!(st.record_flash_with(toast_unknown, t0, same_family));
        assert_eq!(st.incoming, vec![toast_unknown]);

        // 2. 托盘宿主 (pid=100, window=111) 紧随到达 -> 原地升级，不重复压入第二条 QQ
        let tray_qq = UnreadItem { client: MessengerClient::Qq, pid: 100, window: 111 };
        let _ = st.record_flash_with(tray_qq, t0 + Duration::from_millis(200), same_family);
        assert_eq!(st.incoming.len(), 1);
        assert_eq!(st.incoming[0], tray_qq);

        // 3. 主窗口闪烁 (pid=200, window=222) 到达 -> 同一 QQ 实例原地更新为最新目标，始终只有 1 条
        let main_qq = UnreadItem { client: MessengerClient::Qq, pid: 200, window: 222 };
        let _ = st.record_flash_with(main_qq, t0 + Duration::from_millis(400), same_family);
        assert_eq!(st.incoming.len(), 1);
        assert_eq!(st.incoming[0], main_qq);

        // 4. 之后再收到未识别 toast (pid=0) -> 绝不用 pid=0 降级覆盖已识别目标，且不增加条目
        let _ = st.record_flash_with(toast_unknown, t0 + Duration::from_secs(6), same_family);
        assert_eq!(st.incoming.len(), 1);
        assert_eq!(st.incoming[0], main_qq);

        // 5. 不同微信/QQ 客户端互不干扰
        let wechat = UnreadItem { client: MessengerClient::WeChat, pid: 300, window: 333 };
        assert!(st.record_flash_with(wechat, t0 + Duration::from_secs(6), same_family));
        assert_eq!(st.incoming.len(), 2);
    }

    #[test]
    fn shared_hook_state_prunes_stale_bursts_and_caps_count() {
        let mut st = SharedHookState::default();
        let t0 = Instant::now();
        for pid in 1..=80u32 {
            let item = UnreadItem {
                client: MessengerClient::WeChat,
                pid,
                window: pid as isize,
            };
            assert!(st.record_flash_with(item, t0 + Duration::from_millis(pid as u64), |a, b| a == b));
        }
        assert!(st.bursts.len() <= 64);
        st.prune_stale_bursts(t0 + Duration::from_secs(120));
        assert!(st.bursts.is_empty());
    }

    #[test]
    fn ignore_unread_clears_unread_and_keeps_burst_guard() {
        let shared = Arc::new(Mutex::new(SharedHookState::default()));
        let mut svc = MessengerFlashService {
            qq_toasts: qq_toasts::Watcher::start(false, shared.clone(), || {}),
            shared: shared.clone(),
            stop_tx: None,
            thread_id: None,
            targets: HashMap::new(),
            processes: HashMap::new(),
            unreads: Vec::new(),
            preview_until: None,
            opening: None,
            opening_confirm: None,
            last_prune: Instant::now(),
        };

        // 1. 预览态未读可被 ignore_unread 干净清除
        svc.preview();
        let preview_item = UnreadItem::unidentified(MessengerClient::WeChat);
        assert_eq!(svc.presented_unreads(), &[preview_item]);
        assert!(svc.ignore_unread(Some(preview_item)));
        assert!(svc.presented_unreads().is_empty());

        // 2. 真实未读忽略后从 unreads/incoming 清除，但保留 burst 守卫拦截 5 秒内残余闪烁
        let wechat = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 5150,
            window: 0x2048,
        };
        let qq = UnreadItem {
            client: MessengerClient::Qq,
            pid: 6160,
            window: 0x3096,
        };
        svc.unreads.push(wechat);
        svc.unreads.push(qq);
        {
            let mut st = shared.lock().unwrap();
            let t0 = Instant::now();
            assert!(st.record_flash(wechat, t0));
        }

        assert!(svc.ignore_unread(Some(wechat)));
        assert_eq!(svc.unreads(), &[qq], "忽略微信不应影响其他客户端未读");

        let mut st = shared.lock().unwrap();
        assert!(
            st.incoming.iter().all(|u| u.client != MessengerClient::WeChat),
            "被忽略账号的待消费 incoming 闪烁应一并清空"
        );
        let guard = st
            .bursts
            .get(&(MessengerClient::WeChat, 5150))
            .expect("忽略未读后必须保留 burst 守卫");
        let guarded_at = guard.last.expect("burst 守卫时间戳应已刷新");
        assert_eq!(guard.window, 0x2048);

        assert!(
            !st.record_flash(wechat, guarded_at + Duration::from_secs(1)),
            "5 秒合并窗口内的残余 HSHELL_FLASH 脉冲不得立即复弹已忽略提醒"
        );
        assert!(
            st.record_flash(wechat, guarded_at + Duration::from_secs(6)),
            "超过 5 秒合并窗口后的真正新消息必须正常触发提醒"
        );
    }
}

#[cfg(test)]
mod meta_tests {
    use super::*;

    #[test]
    fn plugin_meta_matches_messenger_descriptor() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "messenger");
        assert_eq!(meta.name, "聊天消息守护");
        assert_eq!(meta.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(meta.author, "Pawkit");
        assert_eq!(meta.category, pawkit_core::PluginCategory::SystemGuard);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
        assert!(meta.default_enabled);
        assert!(!meta.has_panel && !meta.has_capsule && meta.has_settings);
        assert!(meta.keywords.iter().any(|k| k == "messenger"));
        assert!(meta.keywords.iter().any(|k| k == "微信"));
    }

    #[test]
    fn wechat_hotkey_parser_and_formatter_handle_valid_and_invalid_chords() {
        // 默认 Ctrl+Alt+W
        let def = WeChatHotkey::default_ctrl_alt_w();
        assert_eq!(
            def,
            WeChatHotkey {
                ctrl: true,
                alt: true,
                shift: false,
                win: false,
                vk: b'W' as u16,
            }
        );
        assert_eq!(def.format(), "Ctrl+Alt+W");
        assert_eq!(parse_wechat_hotkey("Ctrl+Alt+W"), Some(def));
        assert_eq!(parse_wechat_hotkey("ctrl+alt+w"), Some(def));
        assert_eq!(parse_wechat_hotkey("  Control + Menu + w  "), Some(def));

        // 常见合法组合与 roundtrip
        for (input, canonical) in [
            ("Ctrl+Alt+W", "Ctrl+Alt+W"),
            ("Alt+Shift+Q", "Alt+Shift+Q"),
            ("alt+shift+q", "Alt+Shift+Q"),
            ("Ctrl+Shift+F1", "Ctrl+Shift+F1"),
            ("ctrl+shift+f12", "Ctrl+Shift+F12"),
            ("Win+Alt+W", "Win+Alt+W"),
            ("super+alt+0", "Win+Alt+0"),
            ("Ctrl+9", "Ctrl+9"),
            ("Shift+A", "Shift+A"),
            ("Win+Ctrl+Alt+Shift+F6", "Win+Ctrl+Alt+Shift+F6"),
        ] {
            let parsed = parse_wechat_hotkey(input)
                .unwrap_or_else(|| panic!("应成功解析合法快捷键 {input}"));
            let formatted = parsed.format();
            assert_eq!(formatted, canonical);
            assert_eq!(
                parse_wechat_hotkey(&formatted),
                Some(parsed),
                "格式化后应可无损回解析：{formatted}"
            );
        }

        // 检查 F1 / F12 的虚拟键码
        assert_eq!(parse_wechat_hotkey("Ctrl+F1").unwrap().vk, 0x70);
        assert_eq!(parse_wechat_hotkey("Ctrl+F12").unwrap().vk, 0x7B);

        // 非法或空串必须拒绝
        for invalid in [
            "",
            "   ",
            "W",
            "0",
            "F1",
            "Ctrl",
            "Ctrl+Alt",
            "Ctrl+Alt+",
            "+Ctrl+W",
            "Ctrl++W",
            "Ctrl+Ctrl+W",
            "Ctrl+W+Q",
            "Ctrl+F0",
            "Ctrl+F13",
            "Ctrl+F01",
            "Ctrl+Space",
            "Ctrl+Escape",
            "Ctrl+微信",
        ] {
            assert_eq!(
                parse_wechat_hotkey(invalid),
                None,
                "非法快捷键字符串必须返回 None：{invalid:?}"
            );
        }
    }

    #[test]
    fn wechat_wake_plan_guards_visible_window_and_falls_back_cleanly() {
        let hk = WeChatHotkey::default_ctrl_alt_w();

        // Tier 1: 可见/最小化微信主窗存在时，无论是否配置热键或允许托盘，都只走恢复路径，绝不发切换热键
        for (hotkey, allow_tray) in [
            (Some(hk), true),
            (Some(hk), false),
            (None, true),
            (None, false),
        ] {
            assert_eq!(
                plan_wechat_wake(true, hotkey, allow_tray),
                WeChatWakePlan::RestoreExisting
            );
        }

        // Tier 2 / Tier 3 决策：微信隐藏在托盘时优先热键 + 自动回退
        assert_eq!(
            plan_wechat_wake(false, Some(hk), true),
            WeChatWakePlan::HotkeyThenFallback {
                hotkey: hk,
                tray_fallback: true,
            }
        );
        assert_eq!(
            plan_wechat_wake(false, Some(hk), false),
            WeChatWakePlan::HotkeyThenFallback {
                hotkey: hk,
                tray_fallback: false,
            }
        );
        assert_eq!(plan_wechat_wake(false, None, true), WeChatWakePlan::TrayOnly);
        assert_eq!(
            plan_wechat_wake(false, None, false),
            WeChatWakePlan::Unavailable
        );

        // 1. 热键成功唤起：直接返回 Ok(()) 且完全不触发托盘回退
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            true,
            |used| {
                assert_eq!(used, hk);
                true
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(!tray_called, "热键成功唤起微信后绝不能再去点击托盘");

        // 2. 热键 280ms 未唤起且允许托盘：无缝自动静默回退到托盘路径
        let mut hotkey_called = false;
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            true,
            |_| {
                hotkey_called = true;
                false
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(hotkey_called && tray_called);

        // 3. 热键未唤起且禁止托盘：不点击托盘并返回原提示错误
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            Some(hk),
            false,
            |_| false,
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(
            res,
            Err(OpenError::Failed("请从任务栏或托盘打开微信".into()))
        );
        assert!(!tray_called);

        // 4. 未配置热键 + 允许托盘：跳过热键直达托盘
        let mut hotkey_called = false;
        let mut tray_called = false;
        let res = execute_hidden_wechat_wake(
            None,
            true,
            |_| {
                hotkey_called = true;
                true
            },
            || {
                tray_called = true;
                Ok(())
            },
        );
        assert_eq!(res, Ok(()));
        assert!(!hotkey_called && tray_called);
    }
}
