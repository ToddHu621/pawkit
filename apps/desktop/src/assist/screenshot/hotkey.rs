//! 全局截图快捷键解析、规范化与 egui 面板录制辅助。
//!
//! 支持 `Alt+S`（默认）、`Alt+A`、`Ctrl+Shift+A`、`F1..F12`、`PrintScreen` 等组合键，
//! 并直接映射为 Win32 `RegisterHotKey` 的 `(MOD_*, VK_*)` 参数。

use eframe::egui;

/// Win32 `RegisterHotKey` 修饰键位掩码（与 `Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS` 对齐）。
pub const HK_MOD_ALT: u32 = 0x0001;
pub const HK_MOD_CONTROL: u32 = 0x0002;
pub const HK_MOD_SHIFT: u32 = 0x0004;
pub const HK_MOD_WIN: u32 = 0x0008;
pub const HK_MOD_NOREPEAT: u32 = 0x4000;

pub const DEFAULT_SCREENSHOT_HOTKEY: &str = "Alt+S";

/// 解析后的全局快捷键规格。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub modifiers: u32,
    pub vk: u32,
    pub canonical: String,
}

/// 解析用户配置或录制的快捷键字符串（大小写不敏感，如 `"alt+s"` -> `"Alt+S"`）。
///
/// 规则：
/// - 普通字母/数字键必须搭配至少一个修饰键（`Ctrl` / `Alt` / `Shift` / `Win`），避免吞掉日常打字；
/// - `F1..F12` 与 `PrintScreen` 允许单独作为全局快捷键，也允许搭配修饰键。
pub fn parse_hotkey_spec(raw: &str) -> Option<ParsedHotkey> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut modifiers = 0u32;
    let mut main_key: Option<(u32, &'static str)> = None;

    for token in trimmed.split('+').map(str::trim).filter(|t| !t.is_empty()) {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => modifiers |= HK_MOD_CONTROL,
            "alt" | "option" => modifiers |= HK_MOD_ALT,
            "shift" => modifiers |= HK_MOD_SHIFT,
            "win" | "super" | "meta" | "cmd" | "command" => modifiers |= HK_MOD_WIN,
            _ => {
                if main_key.is_some() {
                    return None;
                }
                main_key = parse_main_vk(&lower);
                main_key?;
            }
        }
    }

    let (vk, key_label) = main_key?;
    let is_standalone_allowed = (0x70..=0x7B).contains(&vk) || vk == 0x2C;
    if modifiers == 0 && !is_standalone_allowed {
        return None;
    }

    let mut parts = Vec::with_capacity(5);
    if (modifiers & HK_MOD_CONTROL) != 0 {
        parts.push("Ctrl");
    }
    if (modifiers & HK_MOD_ALT) != 0 {
        parts.push("Alt");
    }
    if (modifiers & HK_MOD_SHIFT) != 0 {
        parts.push("Shift");
    }
    if (modifiers & HK_MOD_WIN) != 0 {
        parts.push("Win");
    }
    parts.push(key_label);

    Some(ParsedHotkey {
        modifiers,
        vk,
        canonical: parts.join("+"),
    })
}

/// 规范化快捷键字符串；若输入非法则回退至默认 `"Alt+S"`。
pub fn normalize_hotkey_or_default(raw: &str) -> String {
    parse_hotkey_spec(raw)
        .map(|p| p.canonical)
        .unwrap_or_else(|| DEFAULT_SCREENSHOT_HOTKEY.to_string())
}

fn parse_main_vk(lower: &str) -> Option<(u32, &'static str)> {
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if b.is_ascii_lowercase() {
            let idx = (b - b'a') as usize;
            const LETTERS: [&str; 26] = [
                "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
                "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
            ];
            return Some((0x41 + idx as u32, LETTERS[idx]));
        }
        if b.is_ascii_digit() {
            let idx = (b - b'0') as usize;
            const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
            return Some((0x30 + idx as u32, DIGITS[idx]));
        }
    }

    match lower {
        "f1" => Some((0x70, "F1")),
        "f2" => Some((0x71, "F2")),
        "f3" => Some((0x72, "F3")),
        "f4" => Some((0x73, "F4")),
        "f5" => Some((0x74, "F5")),
        "f6" => Some((0x75, "F6")),
        "f7" => Some((0x76, "F7")),
        "f8" => Some((0x77, "F8")),
        "f9" => Some((0x78, "F9")),
        "f10" => Some((0x79, "F10")),
        "f11" => Some((0x7A, "F11")),
        "f12" => Some((0x7B, "F12")),
        "printscreen" | "prtsc" | "prtscr" | "snapshot" => Some((0x2C, "PrintScreen")),
        "space" => Some((0x20, "Space")),
        "`" | "backquote" | "grave" => Some((0xC0, "`")),
        "-" | "minus" => Some((0xBD, "-")),
        "=" | "equals" | "plus" => Some((0xBB, "=")),
        "[" | "openbracket" => Some((0xDB, "[")),
        "]" | "closebracket" => Some((0xDD, "]")),
        ";" | "semicolon" => Some((0xBA, ";")),
        "'" | "quote" => Some((0xDE, "'")),
        "," | "comma" => Some((0xBC, ",")),
        "." | "period" => Some((0xBE, ".")),
        "/" | "slash" => Some((0xBF, "/")),
        _ => None,
    }
}

/// 从当前帧 egui 键盘输入中捕获一次快捷键录制（返回 `Some(Ok(canonical))` 或 `Some(Err(()))` 表示按了 Esc 取消录制）。
pub fn capture_hotkey_from_egui(input: &egui::InputState) -> Option<Result<String, ()>> {
    if input.key_pressed(egui::Key::Escape) {
        return Some(Err(()));
    }

    let mut mods = Vec::new();
    if input.modifiers.ctrl {
        mods.push("Ctrl");
    }
    if input.modifiers.alt {
        mods.push("Alt");
    }
    if input.modifiers.shift {
        mods.push("Shift");
    }

    for ev in &input.events {
        if let egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            ..
        } = ev
        {
            if let Some(label) = egui_key_to_token(*key) {
                let mut candidate = mods.clone();
                candidate.push(label);
                let joined = candidate.join("+");
                if let Some(parsed) = parse_hotkey_spec(&joined) {
                    return Some(Ok(parsed.canonical));
                }
            }
        }
    }
    None
}

fn egui_key_to_token(key: egui::Key) -> Option<&'static str> {
    use egui::Key;
    match key {
        Key::A => Some("A"),
        Key::B => Some("B"),
        Key::C => Some("C"),
        Key::D => Some("D"),
        Key::E => Some("E"),
        Key::F => Some("F"),
        Key::G => Some("G"),
        Key::H => Some("H"),
        Key::I => Some("I"),
        Key::J => Some("J"),
        Key::K => Some("K"),
        Key::L => Some("L"),
        Key::M => Some("M"),
        Key::N => Some("N"),
        Key::O => Some("O"),
        Key::P => Some("P"),
        Key::Q => Some("Q"),
        Key::R => Some("R"),
        Key::S => Some("S"),
        Key::T => Some("T"),
        Key::U => Some("U"),
        Key::V => Some("V"),
        Key::W => Some("W"),
        Key::X => Some("X"),
        Key::Y => Some("Y"),
        Key::Z => Some("Z"),
        Key::Num0 => Some("0"),
        Key::Num1 => Some("1"),
        Key::Num2 => Some("2"),
        Key::Num3 => Some("3"),
        Key::Num4 => Some("4"),
        Key::Num5 => Some("5"),
        Key::Num6 => Some("6"),
        Key::Num7 => Some("7"),
        Key::Num8 => Some("8"),
        Key::Num9 => Some("9"),
        Key::F1 => Some("F1"),
        Key::F2 => Some("F2"),
        Key::F3 => Some("F3"),
        Key::F4 => Some("F4"),
        Key::F5 => Some("F5"),
        Key::F6 => Some("F6"),
        Key::F7 => Some("F7"),
        Key::F8 => Some("F8"),
        Key::F9 => Some("F9"),
        Key::F10 => Some("F10"),
        Key::F11 => Some("F11"),
        Key::F12 => Some("F12"),
        Key::Space => Some("Space"),
        Key::Backtick => Some("`"),
        Key::Minus => Some("-"),
        Key::Equals => Some("="),
        Key::OpenBracket => Some("["),
        Key::CloseBracket => Some("]"),
        Key::Semicolon => Some(";"),
        Key::Quote => Some("'"),
        Key::Comma => Some(","),
        Key::Period => Some("."),
        Key::Slash => Some("/"),
        _ => None,
    }
}
