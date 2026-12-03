//! Windows 平台通讯客户端签名校验、主窗口规则、安全唤起与 ShellHook 监听实现。

mod office;
mod qq;
mod shell_hook;
mod verify;
mod wechat_tray;
mod windows;

pub(crate) use self::qq::{
    merge_qq_unread, qq_notification_target, qq_same_instance, qq_tray_pid_for_main,
};
pub(crate) use self::shell_hook::{check_target, run_shell_listener, OpenRequest, SharedHookState};
pub(crate) use self::verify::{client_paths, client_processes, process_started};
pub(crate) use self::windows::{foreground_check_clients, foreground_main_pid};

#[cfg(test)]
pub(crate) use self::office::{
    office_flash_target, office_ready_with_paths, office_wake_route, rebuild_office_target,
    OfficeWakeRoute,
};
#[cfg(test)]
pub(crate) use self::verify::same_client_family_pids;
#[cfg(test)]
pub(crate) use self::wechat_tray::{
    account_tray_pid, any_visible_wechat_main_window, hotkey_sequence, is_wechat_tray_class,
    remaining_tray_button, wechat_tray_name, RawInput, VK_CONTROL, VK_LWIN, VK_MENU,
};
#[cfg(test)]
pub(crate) use self::windows::{
    describe_process_windows, dingtalk_frameless_main_style, office_main_window,
};
