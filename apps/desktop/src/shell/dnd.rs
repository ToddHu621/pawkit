//! 勿扰 / 游戏模式、全屏热键避让与进程唤醒黑名单策略。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

/// 勿扰与热键/弹窗抑制策略快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DndPolicy {
    pub game_mode: bool,
    pub ignore_hotkeys_on_fullscreen: bool,
    pub wakeup_blacklist_apps: Vec<String>,
}

/// 触发热键或弹窗抑制的具体原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DndReason {
    GameMode,
    Fullscreen,
    BlacklistedApp(String),
}

static GAME_MODE: AtomicBool = AtomicBool::new(false);
static IGNORE_ON_FULLSCREEN: AtomicBool = AtomicBool::new(true);
static BLACKLIST: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// 规范化进程名：去除首尾空白、提取 `\` 或 `/` 后的文件名并转为 ASCII 小写。
pub fn normalize_exe_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    base.to_ascii_lowercase()
}

fn strip_exe_suffix(normalized: &str) -> &str {
    normalized.strip_suffix(".exe").unwrap_or(normalized)
}

/// 判断前台进程名是否命中唤醒黑名单（忽略路径前缀与大小写，并兼容省略 `.exe` 后缀的写法，如 `"cs2"` 与 `"cs2.exe"`）。
pub fn matches_wakeup_blacklist(exe_name: &str, blacklist: &[String]) -> bool {
    let target = normalize_exe_name(exe_name);
    if target.is_empty() {
        return false;
    }
    let target_stem = strip_exe_suffix(&target);
    if target_stem.is_empty() {
        return false;
    }
    blacklist.iter().any(|entry| {
        let candidate = normalize_exe_name(entry);
        if candidate.is_empty() {
            return false;
        }
        if candidate == target {
            return true;
        }
        let candidate_stem = strip_exe_suffix(&candidate);
        !candidate_stem.is_empty()
            && candidate_stem == target_stem
            && (target.ends_with(".exe") || candidate.ends_with(".exe"))
    })
}

/// 纯函数策略评估：按优先级依次检查游戏模式 -> 进程唤醒黑名单 -> 全屏抑制。
pub fn evaluate_policy(
    policy: &DndPolicy,
    fg_is_fullscreen: bool,
    fg_exe: Option<&str>,
) -> Option<DndReason> {
    if policy.game_mode {
        return Some(DndReason::GameMode);
    }
    if let Some(exe) = fg_exe {
        if matches_wakeup_blacklist(exe, &policy.wakeup_blacklist_apps) {
            return Some(DndReason::BlacklistedApp(normalize_exe_name(exe)));
        }
    }
    if policy.ignore_hotkeys_on_fullscreen && fg_is_fullscreen {
        return Some(DndReason::Fullscreen);
    }
    None
}

/// 将用户设置中的勿扰策略同步到全局线程安全运行时镜像，供热键线程与桌面主循环共享。
pub fn sync_runtime_policy(
    game_mode: bool,
    ignore_hotkeys_on_fullscreen: bool,
    blacklist: &[String],
) {
    GAME_MODE.store(game_mode, Ordering::Relaxed);
    IGNORE_ON_FULLSCREEN.store(ignore_hotkeys_on_fullscreen, Ordering::Relaxed);
    let normalized: Vec<String> = blacklist
        .iter()
        .map(|entry| normalize_exe_name(entry))
        .filter(|entry| !entry.is_empty())
        .collect();
    *BLACKLIST.write().unwrap_or_else(|e| e.into_inner()) = normalized;
}

/// 当前是否已开启全局游戏 / 勿扰模式。
pub fn game_mode_enabled() -> bool {
    GAME_MODE.load(Ordering::Relaxed)
}

/// 查询当前热键应被抑制的原因；单元测试环境下绝不探测真实宿主窗口。
pub fn active_hotkey_suppress_reason() -> Option<DndReason> {
    if game_mode_enabled() {
        return Some(DndReason::GameMode);
    }
    if cfg!(test) {
        None
    } else {
        let has_blacklist = !BLACKLIST
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty();
        if has_blacklist {
            if let Some(info) = crate::shell::env_sense::foreground_app_info() {
                let list = BLACKLIST.read().unwrap_or_else(|e| e.into_inner());
                if matches_wakeup_blacklist(&info.exe_name, &list) {
                    return Some(DndReason::BlacklistedApp(normalize_exe_name(&info.exe_name)));
                }
            }
        }
        if IGNORE_ON_FULLSCREEN.load(Ordering::Relaxed)
            && crate::shell::env_sense::foreground_is_fullscreen()
        {
            return Some(DndReason::Fullscreen);
        }
        None
    }
}

/// 当前是否应静默忽略全局热键（如截图或面板唤醒）。
pub fn should_suppress_hotkeys() -> bool {
    active_hotkey_suppress_reason().is_some()
}

/// 当前是否应抑制非紧急弹窗与打扰提示。
pub fn should_suppress_popups() -> bool {
    should_suppress_hotkeys()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RuntimePolicyResetGuard;

    impl Drop for RuntimePolicyResetGuard {
        fn drop(&mut self) {
            sync_runtime_policy(false, true, &[]);
        }
    }

    #[test]
    fn normalize_exe_name_handles_paths_whitespace_and_case() {
        assert_eq!(
            normalize_exe_name(r"  C:\Program Files\Steam\cs2.EXE  "),
            "cs2.exe"
        );
        assert_eq!(
            normalize_exe_name("/opt/games/Valorant/VALORANT-Win64-Shipping.exe "),
            "valorant-win64-shipping.exe"
        );
        assert_eq!(normalize_exe_name("  Chrome.Exe "), "chrome.exe");
        assert_eq!(normalize_exe_name("  cs2  "), "cs2");
        assert_eq!(normalize_exe_name("   "), "");
        assert_eq!(normalize_exe_name(""), "");
    }

    #[test]
    fn matches_wakeup_blacklist_supports_stem_paths_and_case() {
        let list = vec![
            "cs2".to_owned(),
            r"D:\Games\Dota2\DOTA2.EXE".to_owned(),
            "  Valorant-Win64-Shipping.exe ".to_owned(),
            "".to_owned(),
            "   ".to_owned(),
            ".exe".to_owned(),
        ];

        assert!(matches_wakeup_blacklist("cs2.exe", &list));
        assert!(matches_wakeup_blacklist("CS2.EXE", &list));
        assert!(matches_wakeup_blacklist(r"C:\Steam\cs2.exe", &list));
        assert!(matches_wakeup_blacklist("cs2", &list));
        assert!(matches_wakeup_blacklist("dota2", &list));
        assert!(matches_wakeup_blacklist("dota2.exe", &list));
        assert!(matches_wakeup_blacklist("valorant-win64-shipping", &list));
        assert!(matches_wakeup_blacklist(
            "/games/VALORANT-Win64-Shipping.exe",
            &list
        ));

        assert!(!matches_wakeup_blacklist("cs20.exe", &list));
        assert!(!matches_wakeup_blacklist("cs2.dll", &list));
        assert!(!matches_wakeup_blacklist("chrome.exe", &list));
        assert!(!matches_wakeup_blacklist(".exe", &list));
        assert!(!matches_wakeup_blacklist("", &list));
        assert!(!matches_wakeup_blacklist("   ", &list));
    }

    #[test]
    fn evaluate_policy_enforces_priority_order() {
        let mut policy = DndPolicy {
            game_mode: true,
            ignore_hotkeys_on_fullscreen: true,
            wakeup_blacklist_apps: vec!["cs2".to_owned()],
        };

        // 1. GameMode takes highest priority over blacklist and fullscreen
        assert_eq!(
            evaluate_policy(&policy, true, Some(r"C:\Games\CS2.EXE")),
            Some(DndReason::GameMode)
        );

        // 2. BlacklistedApp beats Fullscreen when game_mode is off
        policy.game_mode = false;
        assert_eq!(
            evaluate_policy(&policy, true, Some(r"C:\Games\CS2.EXE")),
            Some(DndReason::BlacklistedApp("cs2.exe".to_owned()))
        );
        assert_eq!(
            evaluate_policy(&policy, false, Some("cs2.exe")),
            Some(DndReason::BlacklistedApp("cs2.exe".to_owned()))
        );

        // 3. Fullscreen applies when app is not blacklisted and ignore_hotkeys_on_fullscreen is true
        assert_eq!(
            evaluate_policy(&policy, true, Some("chrome.exe")),
            Some(DndReason::Fullscreen)
        );
        assert_eq!(
            evaluate_policy(&policy, true, None),
            Some(DndReason::Fullscreen)
        );

        // 4. Fullscreen ignored when flag is false, or when foreground is not fullscreen
        assert_eq!(evaluate_policy(&policy, false, Some("chrome.exe")), None);
        policy.ignore_hotkeys_on_fullscreen = false;
        assert_eq!(evaluate_policy(&policy, true, Some("chrome.exe")), None);
        assert_eq!(evaluate_policy(&policy, false, None), None);
    }

    #[test]
    fn sync_runtime_policy_updates_global_mirror_and_restores_cleanly() {
        let _guard = RuntimePolicyResetGuard;

        assert!(!game_mode_enabled());
        assert!(IGNORE_ON_FULLSCREEN.load(Ordering::Relaxed));
        assert_eq!(active_hotkey_suppress_reason(), None);
        assert!(!should_suppress_hotkeys());
        assert!(!should_suppress_popups());

        sync_runtime_policy(
            true,
            false,
            &[
                r" C:\Games\CS2.EXE ".to_owned(),
                "   ".to_owned(),
                "Dota2".to_owned(),
            ],
        );
        assert!(game_mode_enabled());
        assert!(!IGNORE_ON_FULLSCREEN.load(Ordering::Relaxed));
        assert_eq!(
            *BLACKLIST.read().unwrap(),
            vec!["cs2.exe".to_owned(), "dota2".to_owned()]
        );
        assert_eq!(active_hotkey_suppress_reason(), Some(DndReason::GameMode));
        assert!(should_suppress_hotkeys());
        assert!(should_suppress_popups());

        sync_runtime_policy(false, true, &["valorant.exe".to_owned()]);
        assert!(!game_mode_enabled());
        assert!(IGNORE_ON_FULLSCREEN.load(Ordering::Relaxed));
        assert_eq!(
            *BLACKLIST.read().unwrap(),
            vec!["valorant.exe".to_owned()]
        );
        // cfg!(test) guarantees no live window probing
        assert_eq!(active_hotkey_suppress_reason(), None);
        assert!(!should_suppress_hotkeys());
        assert!(!should_suppress_popups());
    }
}
