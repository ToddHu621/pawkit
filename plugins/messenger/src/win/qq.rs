//! QQ 托盘宿主映射、同实例去重归并与主窗口/单图标托盘安全唤起。

use super::verify::{
    matches_client, parent_processes, same_client_family_pids, verified_client_pids,
};
use super::wechat_tray::host_icons;
use super::windows::{
    class_name, try_foreground_with_assist, usable_main_frame, visible_main_window_of, window_pid,
};
use crate::model::{MessengerClient, OpenError, UnreadItem};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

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

pub(super) unsafe fn qq_account_pid(pid: u32, paths: &[String]) -> u32 {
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

pub(crate) fn qq_tray_pid_for_main(pid: u32, paths: &[String]) -> Option<u32> {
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

pub(crate) fn qq_notification_target(paths: &[String]) -> UnreadItem {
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

pub(super) fn open_qq(unread: UnreadItem, paths: &[String]) -> Result<(), OpenError> {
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
