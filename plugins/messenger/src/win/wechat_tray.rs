//! 微信多账号托盘宿主归属、任务栏/折叠区 UIA 无障碍扫描、`SendInput` 热键注入与安全唤起。

use super::verify::{
    ancestors, matches_client, parent_processes, registry_string, same_client_family_pids,
    verified_client_pids,
};
use super::windows::{
    class_name, client_main_frame, foreground_main_pid, try_foreground_with_assist,
    usable_main_frame, visible_main_frame, visible_main_window_of, window_pid,
};
use crate::hotkey::{
    execute_hidden_wechat_wake, plan_wechat_wake, WeChatHotkey, WeChatWakePlan,
};
use crate::model::{trace_event, MessengerClient, OpenError, UnreadItem};
use pawkit_core::fs_util::config_dir;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, Shell_NotifyIconGetRect, ABM_GETSTATE, APPBARDATA, NOTIFYICONIDENTIFIER,
};
use windows::Win32::UI::WindowsAndMessaging::*;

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

unsafe fn tray_rect(host: HWND, id: u32) -> Option<RECT> {
    let ident = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: host,
        uID: id,
        ..Default::default()
    };
    Shell_NotifyIconGetRect(&ident).ok()
}

pub(super) unsafe fn host_icons(hosts: &[(u32, HWND)], pid: u32) -> Vec<(HWND, u32)> {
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

unsafe fn wechat_tray_hosts(paths: &[String]) -> Vec<(u32, HWND)> {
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

pub(super) fn wechat_account_pid(pid: u32, paths: &[String]) -> u32 {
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

unsafe fn wechat_account_main_window(pid: u32, paths: &[String]) -> Option<HWND> {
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

fn rect_center_inside(inner: RECT, outer: RECT) -> bool {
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
const VK_SHIFT: u16 = 0x10;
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

pub(super) fn open_wechat(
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
