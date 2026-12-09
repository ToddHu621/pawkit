//! 注册表路径发现、进程映像路径查询、发布者签名白名单与进程家族归属校验。

use super::windows::window_pid;
use crate::model::{normalized_path, publisher_allowed_for, MessengerClient};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::core::{w, Owned, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, HANDLE, HWND};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

pub(super) fn registry_string(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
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

fn company_name(path: &str) -> String {
    const MAX_COMPANY_NAME_CACHE: usize = 64;
    type CompanyNameCache = (HashMap<String, (String, u64)>, u64);
    static CACHE: Mutex<Option<CompanyNameCache>> = Mutex::new(None);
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

pub(super) fn path_allowed_for(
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

pub(super) unsafe fn process_image_path(pid: u32) -> Option<String> {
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

unsafe fn process_image_norm(pid: u32) -> Option<String> {
    process_image_path(pid).map(|p| normalized_path(&p))
}

pub(super) unsafe fn pid_matches_client(
    pid: u32,
    client: MessengerClient,
    paths: &[String],
) -> bool {
    process_image_norm(pid).is_some_and(|img| path_allowed_for(client, &img, paths))
}

pub(super) unsafe fn matches_client(
    hwnd: HWND,
    client: MessengerClient,
    paths: &[String],
) -> bool {
    pid_matches_client(window_pid(hwnd), client, paths)
}

pub(super) fn identify_window_client(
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

pub(super) fn parent_processes() -> HashMap<u32, u32> {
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

pub(super) fn ancestors(pid: u32, parents: &HashMap<u32, u32>) -> Vec<u32> {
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
            .rfind(|a| client_set.contains(a))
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

pub(super) unsafe fn verified_client_pids(client: MessengerClient, paths: &[String]) -> Vec<u32> {
    client_processes(client)
        .unwrap_or_default()
        .into_iter()
        .filter(|&p| process_image_norm(p).is_some_and(|img| path_allowed_for(client, &img, paths)))
        .collect()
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
