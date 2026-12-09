//! 跨平台通讯软件未读队列状态机、自动消退与后台非阻塞唤起调度服务。

#[cfg(windows)]
use crate::hotkey::parse_wechat_hotkey;
#[cfg(windows)]
use crate::model::trace_event;
use crate::model::{MessengerClient, MessengerTickOutcome, OpenError, TrackedTarget, UnreadItem};
#[cfg(windows)]
use crate::qq_toasts;
#[cfg(windows)]
use crate::win;
#[cfg(windows)]
use std::collections::HashMap;
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 统一管理多客户端任务栏提醒、未读队列、前台消退、进程退出回收与后台非阻塞唤起。
pub struct MessengerFlashService {
    #[cfg(windows)]
    pub(crate) qq_toasts: qq_toasts::Watcher,
    #[cfg(windows)]
    pub(crate) shared: Arc<Mutex<win::SharedHookState>>,
    #[cfg(windows)]
    pub(crate) stop_tx: Option<mpsc::Sender<()>>,
    #[cfg(windows)]
    pub(crate) thread_id: Option<u32>,
    #[cfg(windows)]
    pub(crate) targets: HashMap<UnreadItem, TrackedTarget>,
    #[cfg(windows)]
    pub(crate) processes: HashMap<u32, windows::core::Owned<windows::Win32::Foundation::HANDLE>>,
    pub(crate) unreads: Vec<UnreadItem>,
    pub(crate) preview_until: Option<Instant>,
    pub(crate) opening: Option<(UnreadItem, mpsc::Receiver<Result<TrackedTarget, OpenError>>)>,
    pub(crate) opening_confirm: Option<(UnreadItem, Instant)>,
    pub(crate) last_prune: Instant,
}

impl MessengerFlashService {
    pub fn start(on_wake: impl Fn() + Send + Sync + 'static) -> Self {
        #[cfg(windows)]
        {
            let shared = Arc::new(Mutex::new(win::SharedHookState::default()));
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
                    win::run_shell_listener(shared_bg, stop_rx, move || shell_wake());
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
                .then(|| win::client_paths(client));
            let tray_pid = qq_paths.as_deref().and_then(|paths| {
                self.unreads
                    .iter()
                    .any(|u| u.client == client && u.pid != pid && u.pid != 0)
                    .then(|| win::qq_tray_pid_for_main(pid, paths))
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
                                .is_some_and(|paths| win::qq_same_instance(u.pid, pid, paths)))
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
                                win::qq_same_instance(u.pid, pid, paths)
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
                    .then(|| win::client_paths(MessengerClient::Qq));
                let existing_pos = self.unreads.iter().position(|u| {
                    u.client == item.client
                        && (u.pid == item.pid
                            || qq_paths.as_deref().is_some_and(|paths| {
                                win::qq_same_instance(u.pid, item.pid, paths)
                            }))
                });
                let merged = existing_pos.map_or(item, |pos| {
                    if item.client == MessengerClient::Qq {
                        win::merge_qq_unread(self.unreads[pos], item)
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
            let fg_clients = win::foreground_check_clients(
                &self.unreads,
                foreground_changed || out.newest_alert.is_some(),
                poll_due,
            );
            for c in fg_clients {
                let paths = win::client_paths(c);
                if let Some(fg_pid) = unsafe { win::foreground_main_pid(c, &paths) } {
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
                        let paths = win::client_paths(active_unread.client);
                        let already_fg = match unsafe {
                            win::foreground_main_pid(active_unread.client, &paths)
                        } {
                            Some(pid)
                                if active_unread.pid == 0
                                    || active_unread.pid == pid
                                    || (active_unread.client == MessengerClient::Qq
                                        && win::qq_tray_pid_for_main(pid, &paths)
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
                    let paths = win::client_paths(unread.client);
                    match unsafe { win::foreground_main_pid(unread.client, &paths) } {
                        Some(pid) if unread.pid == 0 || unread.pid == pid
                            || (unread.client == MessengerClient::Qq
                                && win::qq_tray_pid_for_main(pid, &paths) == Some(unread.pid)) => {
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
            if !self.unreads.contains(&unread) && !self.targets.contains_key(&unread) {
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
            let req = win::OpenRequest {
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
        let started = win::process_started(*owned).ok_or(OpenError::Unavailable)?;
        let target = TrackedTarget { unread, started };
        let verified = win::check_target(target)?;
        self.processes.insert(unread.pid, verified);
        self.targets.insert(unread, target);
        Ok(())
    }

    #[cfg(windows)]
    fn remove_account(&mut self, client: MessengerClient, pid: u32) -> bool {
        let before = self.unreads.len();
        let qq_paths = (client == MessengerClient::Qq && pid != 0)
            .then(|| win::client_paths(client));
        let tray_pid = qq_paths.as_deref().and_then(|paths| {
            self.unreads
                .iter()
                .any(|u| u.client == client && u.pid != pid && u.pid != 0)
                .then(|| win::qq_tray_pid_for_main(pid, paths))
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
                            .is_some_and(|paths| win::qq_same_instance(u.pid, pid, paths)))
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
                if win::client_processes(u.client).is_some_and(|pids| pids.is_empty()) {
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
