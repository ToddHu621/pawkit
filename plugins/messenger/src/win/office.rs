//! 办公客户端（企业微信 / 飞书 / 钉钉）原窗口唯一归属判定、重建追踪与安全唤起。

use super::shell_hook::process_elevated;
use super::verify::{
    matches_client, parent_processes, path_allowed_for, pid_matches_client, process_image_path,
    process_started, same_client_family_pids, verified_client_pids,
};
use super::windows::{
    class_name, dingtalk_frameless_main_style, dingtalk_login_window, feishu_owner, feishu_title,
    office_main_window, try_foreground_with_assist, window_pid, window_title, DINGTALK_FRAME,
};
use crate::model::{
    normalized_path, trace_event, MessengerClient, OpenError, TrackedTarget, UnreadItem,
};
use std::time::{Duration, Instant};
use windows::core::Owned;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------- 办公客户端（企业微信 / 飞书 / 钉钉）原窗口唯一归属判定 ----------

fn select_office_target(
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

fn office_candidates_for_pid(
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

pub(super) fn open_office(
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
