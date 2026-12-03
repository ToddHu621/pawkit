//! 进程存活校验、单槽位后台唤起请求 `OpenRequest`、提权检测与 ShellHook 监听线程。

use super::office::{office_flash_target, office_ready_with_paths, open_office};
use super::qq::{merge_qq_unread, open_qq, qq_account_pid, qq_same_instance};
use super::verify::{client_paths, client_processes, identify_window_client, process_started};
use super::wechat_tray::{open_wechat, wechat_account_pid};
use super::windows::{class_name, describe_process_windows, foreground_main_pid, window_pid};
use crate::hotkey::WeChatHotkey;
use crate::model::{trace_event, Burst, MessengerClient, OpenError, TrackedTarget, UnreadItem};
use pawkit_core::runtime::MESSENGER_OPEN;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Owned};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const HSHELL_FLASH_CODE: usize = 0x8006;
const HSHELL_WINDOWACTIVATED_CODE: usize = 4;
const HSHELL_RUDEAPPACTIVATED_CODE: usize = 0x8004;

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

#[derive(Clone, Copy)]
pub(crate) struct OpenRequest {
    pub(crate) unread: UnreadItem,
    pub(crate) target: Option<TrackedTarget>,
    pub(crate) allow_tray: bool,
    pub(crate) wechat_hotkey: Option<WeChatHotkey>,
}

impl OpenRequest {
    pub(crate) fn start(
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

    pub(crate) fn run(self) -> Result<TrackedTarget, OpenError> {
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

pub(super) fn process_elevated() -> bool {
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
    pub(crate) bursts: HashMap<(MessengerClient, u32), Burst>,
    pub(crate) incoming: Vec<UnreadItem>,
    pub(crate) viewed: Vec<(MessengerClient, u32)>,
}

impl SharedHookState {
    const BURST_STALE_TTL: Duration = Duration::from_secs(60);
    const MAX_BURST_ENTRIES: usize = 64;

    pub(crate) fn prune_stale_bursts(&mut self, now: Instant) {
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

    pub(crate) fn record_flash(&mut self, item: UnreadItem, now: Instant) -> bool {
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

    pub(crate) fn clear_account(&mut self, client: MessengerClient, pid: u32) {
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
