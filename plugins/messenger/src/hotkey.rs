//! 微信全局快捷键解析/格式化与隐藏态唤起策略规划。

#[cfg(any(windows, test))]
use crate::model::OpenError;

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
