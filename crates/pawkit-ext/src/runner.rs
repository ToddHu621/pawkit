//! 外部隔离插件子进程执行器与零空转后台协调宿主。
//!
//! 隔离边界：
//! - Windows 下以 `CREATE_NO_WINDOW` 启动并绑定至 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` Job Object，
//!   宿主异常崩溃或超时强杀时均由内核自动清理整个子进程树（含孙进程）。
//! - 标准输入单行 JSON 写入后立即关闭；标准输出/标准错误在独立读取线程内强制字节上限，
//!   杜绝管道写满死锁或异常大输出导致的内存膨胀。
//! - 后台宿主在无活跃外部插件时阻塞休眠于 `mpsc::Receiver::recv_timeout(3600s)`，零空转 CPU 占用。

use crate::manifest::{
    discover_plugin_manifests_with_errors, DiscoveredPlugin, ExternalPluginManifest,
};
use pawkit_core::{
    CapsuleSummary, NoticeRequest, PetSignal, PluginInfoSnapshot, PluginPanelSnapshot,
    PluginRunState, PluginTickOutput, WidgetTree,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_STDOUT_BYTES: usize = 256 * 1024;
const MAX_STDERR_BYTES: usize = 16 * 1024;
const MIN_TIMEOUT_MS: u32 = 500;
const MAX_TIMEOUT_MS: u32 = 15_000;
const IDLE_SLEEP_SECS: u64 = 3600;
const MAX_DEDUP_NOTICE_KEYS: usize = 512;
const MAX_PENDING_EVENTS: usize = 128;
const MAX_PANEL_NODES: usize = 64;
const MAX_NOTICES_PER_RESPONSE: usize = 8;
const MAX_PET_SIGNALS_PER_RESPONSE: usize = 4;
const SHUTDOWN_JOIN_WAIT: Duration = Duration::from_millis(800);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExternalPluginRequest {
    pub op: String,
    pub plugin_id: String,
    #[serde(default)]
    pub action_id: Option<String>,
    #[serde(default)]
    pub payload: Option<String>,
    #[serde(default)]
    pub config: serde_json::Value,
    pub now_unix: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExternalPluginResponse {
    #[serde(default)]
    pub status_text: Option<String>,
    #[serde(default)]
    pub capsule: Option<CapsuleSummary>,
    #[serde(default)]
    pub panel: Option<WidgetTree>,
    #[serde(default)]
    pub notices: Vec<NoticeRequest>,
    #[serde(default)]
    pub pet_signals: Vec<PetSignal>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalPluginsSnapshot {
    pub plugins: Vec<PluginInfoSnapshot>,
    pub panels: Vec<PluginPanelSnapshot>,
    pub capsules: Vec<(String, CapsuleSummary)>,
    pub load_errors: Vec<(String, String)>,
}

#[cfg(windows)]
struct WinJobGuard {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl WinJobGuard {
    fn attach(child: &std::process::Child) -> Result<Self, String> {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())
                .map_err(|e| format!("创建插件沙箱 Job 对象失败：{e}"))?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if let Err(e) = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) {
                let _ = CloseHandle(job);
                return Err(format!("配置插件沙箱 Job 策略失败：{e}"));
            }
            let proc_handle = HANDLE(child.as_raw_handle());
            if let Err(e) = AssignProcessToJobObject(job, proc_handle) {
                let _ = CloseHandle(job);
                return Err(format!("绑定插件子进程至沙箱 Job 失败：{e}"));
            }
            Ok(Self { handle: job })
        }
    }

    fn terminate_all(&self) {
        use windows::Win32::System::JobObjects::TerminateJobObject;
        unsafe {
            let _ = TerminateJobObject(self.handle, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for WinJobGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
fn strip_verbatim_drive_prefix(path: PathBuf) -> PathBuf {
    if let Some(s) = path.to_str() {
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            let bytes = rest.as_bytes();
            if bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes[2] == b'\\'
            {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

#[cfg(not(windows))]
fn strip_verbatim_drive_prefix(path: PathBuf) -> PathBuf {
    path
}

fn resolve_entry_program(plugin_dir: &Path, entry: &str) -> Result<(PathBuf, PathBuf), String> {
    let trimmed = entry.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
        || trimmed.split(['/', '\\']).any(|seg| seg == ".." || seg == ".")
    {
        return Err(format!("插件入口路径非法，禁止越出插件目录：{trimmed}"));
    }
    let entry_path = Path::new(trimmed);
    let mut has_normal = false;
    for component in entry_path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            _ => return Err(format!("插件入口路径必须为插件目录内相对路径：{trimmed}")),
        }
    }
    if !has_normal {
        return Err("插件入口程序路径不能为空".into());
    }

    let candidate = plugin_dir.join(entry_path);
    if !candidate.is_file() {
        return Err(format!("插件目录内未找到入口程序：{trimmed}"));
    }
    let canon_plugin_dir = std::fs::canonicalize(plugin_dir)
        .map_err(|e| format!("解析插件目录真实路径失败：{e}"))?;
    let canon_target = std::fs::canonicalize(&candidate)
        .map_err(|e| format!("解析插件入口程序真实路径失败：{e}"))?;
    if !canon_target.starts_with(&canon_plugin_dir) || !canon_target.is_file() {
        return Err(format!("插件入口程序越界逃逸插件目录：{trimmed}"));
    }
    Ok((
        strip_verbatim_drive_prefix(canon_target),
        strip_verbatim_drive_prefix(canon_plugin_dir),
    ))
}

fn apply_sandboxed_env(
    cmd: &mut Command,
    program: &Path,
    work_dir: &Path,
    manifest: &ExternalPluginManifest,
) {
    cmd.env_clear();

    #[cfg(windows)]
    {
        for key in [
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "SystemDrive",
            "PATHEXT",
        ] {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        let sys_root = std::env::var("SystemRoot")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(ref root) = sys_root {
            cmd.env("PATH", format!("{root}\\System32;{root}"));
        }
        let is_batch = program
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        if is_batch {
            if let Some(ref root) = sys_root {
                cmd.env("ComSpec", format!("{root}\\System32\\cmd.exe"));
            } else if let Some(val) = std::env::var_os("ComSpec") {
                cmd.env("ComSpec", val);
            }
        }
        cmd.env("__COMPAT_LAYER", "RunAsInvoker");
    }

    #[cfg(not(windows))]
    {
        let _ = program;
        if let Some(val) = std::env::var_os("TMPDIR") {
            cmd.env("TMPDIR", val);
        }
        cmd.env("PATH", "/usr/bin:/bin");
    }

    for (key, val) in std::env::vars_os() {
        if let Some(key_str) = key.to_str() {
            if key_str.starts_with("PAWKIT_") {
                cmd.env(&key, &val);
            }
        }
    }
    cmd.env("PAWKIT_PLUGIN_ID", &manifest.id)
        .env("PAWKIT_PLUGIN_DIR", work_dir);
}

fn read_stream_capped<R: Read>(mut reader: R, cap: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let mut truncated = false;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let remaining = cap.saturating_sub(out.len());
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                if n > remaining {
                    out.extend_from_slice(&buf[..remaining]);
                    truncated = true;
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    (out, truncated)
}

fn parse_response_candidate(raw: &str, plugin_id: &str) -> Result<ExternalPluginResponse, String> {
    let mut parsed = match serde_json::from_str::<ExternalPluginResponse>(raw) {
        Ok(resp) => resp,
        Err(primary_err) => {
            // 兼容外部脚本在 notices 条目中省略 plugin_id 的写法
            let mut val: serde_json::Value = serde_json::from_str(raw)
                .map_err(|_| format!("插件响应 JSON 解析失败：{primary_err}"))?;
            let mut patched = false;
            if let Some(notices) = val.get_mut("notices").and_then(|v| v.as_array_mut()) {
                for item in notices {
                    if let Some(obj) = item.as_object_mut() {
                        if !obj.contains_key("plugin_id") {
                            obj.insert(
                                "plugin_id".into(),
                                serde_json::Value::String(plugin_id.to_string()),
                            );
                            patched = true;
                        }
                    }
                }
            }
            if patched {
                serde_json::from_value::<ExternalPluginResponse>(val)
                    .map_err(|e| format!("插件响应 JSON 解析失败：{e}"))?
            } else {
                return Err(format!("插件响应 JSON 解析失败：{primary_err}"));
            }
        }
    };

    if let Some(panel) = parsed.panel.as_mut() {
        if panel.nodes.len() > MAX_PANEL_NODES {
            panel.nodes.truncate(MAX_PANEL_NODES);
        }
    }
    if parsed.notices.len() > MAX_NOTICES_PER_RESPONSE {
        parsed.notices.truncate(MAX_NOTICES_PER_RESPONSE);
    }
    if parsed.pet_signals.len() > MAX_PET_SIGNALS_PER_RESPONSE {
        parsed.pet_signals.truncate(MAX_PET_SIGNALS_PER_RESPONSE);
    }
    for notice in &mut parsed.notices {
        notice.plugin_id = plugin_id.to_string();
    }
    Ok(parsed)
}

fn parse_stdout_response(raw: &str, plugin_id: &str) -> Result<ExternalPluginResponse, String> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("插件未返回有效 JSON 输出".into());
    }
    if let Ok(resp) = parse_response_candidate(trimmed, plugin_id) {
        return Ok(resp);
    }
    if let Some(last_line) = trimmed
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
    {
        return parse_response_candidate(last_line, plugin_id);
    }
    Err("插件未返回有效 JSON 输出".into())
}

/// 单次同步沙箱执行外部插件：写入单行请求 JSON，受限读取响应 JSON 并强制超时终止。
pub fn run_plugin_once(
    plugin_dir: &Path,
    manifest: &ExternalPluginManifest,
    req: &ExternalPluginRequest,
) -> Result<ExternalPluginResponse, String> {
    run_plugin_once_with_cancel(plugin_dir, manifest, req, None)
}

fn run_plugin_once_with_cancel(
    plugin_dir: &Path,
    manifest: &ExternalPluginManifest,
    req: &ExternalPluginRequest,
    cancel: Option<&AtomicBool>,
) -> Result<ExternalPluginResponse, String> {
    manifest.validate()?;
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err("宿主正在关闭，已取消插件执行".into());
    }

    let payload_line =
        serde_json::to_string(req).map_err(|e| format!("序列化插件请求失败：{e}"))?;
    let (program, work_dir) = resolve_entry_program(plugin_dir, &manifest.entry)?;

    let mut cmd = Command::new(&program);
    apply_sandboxed_env(&mut cmd, &program, &work_dir, manifest);
    cmd.args(&manifest.args)
        .current_dir(&work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动插件进程失败（{}）：{e}", manifest.entry))?;

    #[cfg(windows)]
    let job_guard = match WinJobGuard::attach(&child) {
        Ok(guard) => Some(guard),
        Err(err) => match child.try_wait() {
            Ok(Some(_)) => None,
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        },
    };

    let stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法接管插件标准输出管道".to_string())?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法接管插件标准错误管道".to_string())?;

    let stdout_handle = std::thread::Builder::new()
        .name("pawkit-ext-stdout".into())
        .spawn(move || read_stream_capped(stdout_pipe, MAX_STDOUT_BYTES))
        .map_err(|e| format!("启动插件输出读取线程失败：{e}"))?;

    let stderr_handle = std::thread::Builder::new()
        .name("pawkit-ext-stderr".into())
        .spawn(move || read_stream_capped(stderr_pipe, MAX_STDERR_BYTES))
        .map_err(|e| format!("启动插件错误读取线程失败：{e}"))?;

    if let Some(mut stdin_pipe) = child.stdin.take() {
        let mut line = payload_line.into_bytes();
        line.push(b'\n');
        if let Err(err) = stdin_pipe.write_all(&line) {
            if err.kind() != std::io::ErrorKind::BrokenPipe {
                #[cfg(windows)]
                if let Some(ref job) = job_guard {
                    job.terminate_all();
                }
                let _ = child.kill();
                let _ = child.wait();
                #[cfg(windows)]
                drop(job_guard);
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(format!("写入插件标准输入失败：{err}"));
            }
        }
        let _ = stdin_pipe.flush();
    }

    let timeout =
        Duration::from_millis(u64::from(manifest.timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)));
    let deadline = Instant::now() + timeout;

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    #[cfg(windows)]
                    if let Some(ref job) = job_guard {
                        job.terminate_all();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    #[cfg(windows)]
                    drop(job_guard);
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err("宿主正在关闭，已取消插件执行".into());
                }
                if Instant::now() >= deadline {
                    #[cfg(windows)]
                    if let Some(ref job) = job_guard {
                        job.terminate_all();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    #[cfg(windows)]
                    drop(job_guard);
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err("插件执行超时".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                #[cfg(windows)]
                if let Some(ref job) = job_guard {
                    job.terminate_all();
                }
                let _ = child.kill();
                let _ = child.wait();
                #[cfg(windows)]
                drop(job_guard);
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(format!("等待插件进程退出失败：{err}"));
            }
        }
    };

    // 主进程已退出后立即释放 Job 句柄，清理可能残留并占住管道句柄的孙进程。
    #[cfg(windows)]
    drop(job_guard);

    let (stdout_bytes, stdout_truncated) = stdout_handle
        .join()
        .unwrap_or_else(|_| (Vec::new(), false));
    let (stderr_bytes, _stderr_truncated) = stderr_handle
        .join()
        .unwrap_or_else(|_| (Vec::new(), false));

    if stdout_truncated {
        return Err("插件输出超过 256 KB 上限".into());
    }

    if !status.success() {
        let code_text = status
            .code()
            .map(|c| format!("退出码 {c}"))
            .unwrap_or_else(|| "被信号终止".into());
        let stderr_preview: String = String::from_utf8_lossy(&stderr_bytes)
            .trim()
            .chars()
            .take(240)
            .collect();
        return if stderr_preview.is_empty() {
            Err(format!("插件异常退出（{code_text}）"))
        } else {
            Err(format!("插件异常退出（{code_text}）：{stderr_preview}"))
        };
    }

    let stdout_text = String::from_utf8_lossy(&stdout_bytes);
    parse_stdout_response(&stdout_text, &manifest.id)
}

enum HostCommand {
    Reload,
    SyncState {
        enabled: BTreeSet<String>,
        configs: BTreeMap<String, serde_json::Value>,
    },
    DispatchAction {
        plugin_id: String,
        action_id: String,
        payload: Option<String>,
    },
    Shutdown,
}

struct SharedHostState {
    snapshot: Mutex<ExternalPluginsSnapshot>,
    pending_events: Mutex<VecDeque<(String, PluginTickOutput)>>,
}

struct ManagedPlugin {
    discovered: DiscoveredPlugin,
    state: PluginRunState,
    status_text: String,
    cached_panel: Option<WidgetTree>,
    cached_capsule: Option<CapsuleSummary>,
    next_poll_at: Option<Instant>,
    consecutive_errors: u32,
}

struct NoticeDedupRing {
    set: HashSet<(String, String)>,
    order: VecDeque<(String, String)>,
}

impl NoticeDedupRing {
    fn new() -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
        }
    }

    fn accept(&mut self, plugin_id: &str, dedup_key: &str) -> bool {
        if dedup_key.is_empty() {
            return true;
        }
        let key = (plugin_id.to_string(), dedup_key.to_string());
        if self.set.contains(&key) {
            return false;
        }
        if self.order.len() >= MAX_DEDUP_NOTICE_KEYS {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.set.insert(key.clone());
        self.order.push_back(key);
        true
    }
}

struct WorkerState {
    search_roots: Vec<PathBuf>,
    plugins: Vec<ManagedPlugin>,
    load_errors: Vec<(String, String)>,
    enabled: BTreeSet<String>,
    configs: BTreeMap<String, serde_json::Value>,
    notice_dedup: NoticeDedupRing,
}

impl WorkerState {
    fn new(search_roots: Vec<PathBuf>, initial_enabled: BTreeSet<String>) -> Self {
        Self {
            search_roots,
            plugins: Vec::new(),
            load_errors: Vec::new(),
            enabled: initial_enabled,
            configs: BTreeMap::new(),
            notice_dedup: NoticeDedupRing::new(),
        }
    }

    fn reload_manifests(&mut self, now: Instant) {
        let _scan_lease = pawkit_core::runtime::PLUGIN_SCAN.acquire();
        let (discovered, errors) = discover_plugin_manifests_with_errors(&self.search_roots);
        self.load_errors = errors;

        let mut next_plugins = Vec::with_capacity(discovered.len());
        for item in discovered {
            let enabled = self.enabled.contains(&item.manifest.id);
            let (state, status_text, next_poll_at) = if enabled {
                (PluginRunState::Active, "运行中".into(), Some(now))
            } else {
                (PluginRunState::Disabled, "未启用".into(), None)
            };
            next_plugins.push(ManagedPlugin {
                discovered: item,
                state,
                status_text,
                cached_panel: None,
                cached_capsule: None,
                next_poll_at,
                consecutive_errors: 0,
            });
        }
        self.plugins = next_plugins;
    }

    fn sync_state(
        &mut self,
        enabled: BTreeSet<String>,
        configs: BTreeMap<String, serde_json::Value>,
        now: Instant,
    ) {
        let prev_configs = std::mem::replace(&mut self.configs, configs);
        self.enabled = enabled;

        for plugin in &mut self.plugins {
            let id = &plugin.discovered.manifest.id;
            let should_enable = self.enabled.contains(id);
            let was_disabled = plugin.state == PluginRunState::Disabled;
            let config_changed = prev_configs.get(id) != self.configs.get(id);

            if !should_enable {
                plugin.state = PluginRunState::Disabled;
                plugin.status_text = "未启用".into();
                plugin.cached_panel = None;
                plugin.cached_capsule = None;
                plugin.next_poll_at = None;
                plugin.consecutive_errors = 0;
            } else if was_disabled {
                plugin.state = PluginRunState::Active;
                plugin.status_text = "运行中".into();
                plugin.consecutive_errors = 0;
                plugin.next_poll_at = Some(now);
            } else if config_changed {
                plugin.next_poll_at = Some(now);
            }
        }
    }

    fn build_snapshot(&self) -> ExternalPluginsSnapshot {
        let mut plugins = Vec::with_capacity(self.plugins.len());
        let mut panels = Vec::new();
        let mut capsules = Vec::new();

        for entry in &self.plugins {
            let meta = entry.discovered.manifest.to_plugin_meta();
            let enabled = self.enabled.contains(&meta.id);
            let (state, status_text) = if enabled {
                (entry.state, entry.status_text.clone())
            } else {
                (PluginRunState::Disabled, "未启用".into())
            };

            if enabled {
                if let Some(tree) = &entry.cached_panel {
                    panels.push(PluginPanelSnapshot {
                        plugin_id: meta.id.clone(),
                        name: meta.name.clone(),
                        tree: tree.clone(),
                        status_text: status_text.clone(),
                    });
                }
                if let Some(capsule) = &entry.cached_capsule {
                    capsules.push((meta.id.clone(), capsule.clone()));
                }
            }

            plugins.push(PluginInfoSnapshot {
                meta,
                enabled,
                state,
                status_text,
            });
        }

        ExternalPluginsSnapshot {
            plugins,
            panels,
            capsules,
            load_errors: self.load_errors.clone(),
        }
    }

    fn next_due_plugin_index(&self, now: Instant) -> Option<usize> {
        let mut best: Option<(usize, Instant)> = None;
        for (idx, plugin) in self.plugins.iter().enumerate() {
            if !self.enabled.contains(&plugin.discovered.manifest.id) {
                continue;
            }
            if let Some(at) = plugin.next_poll_at {
                if at <= now && best.is_none_or(|(_, best_at)| at < best_at) {
                    best = Some((idx, at));
                }
            }
        }
        best.map(|(idx, _)| idx)
    }

    fn next_wait_duration(&self, now: Instant) -> Duration {
        let mut earliest: Option<Instant> = None;
        for plugin in &self.plugins {
            if !self.enabled.contains(&plugin.discovered.manifest.id) {
                continue;
            }
            if let Some(at) = plugin.next_poll_at {
                earliest = Some(match earliest {
                    Some(cur) => cur.min(at),
                    None => at,
                });
            }
        }
        match earliest {
            Some(at) => at.saturating_duration_since(now),
            None => Duration::from_secs(IDLE_SLEEP_SECS),
        }
    }

    fn apply_execution_result(
        &mut self,
        idx: usize,
        result: Result<ExternalPluginResponse, String>,
        finished_at: Instant,
    ) -> Option<(String, PluginTickOutput)> {
        let plugin = &mut self.plugins[idx];
        let plugin_id = plugin.discovered.manifest.id.clone();
        let poll_secs = plugin.discovered.manifest.poll_secs;

        match result {
            Ok(resp) => {
                plugin.consecutive_errors = 0;
                plugin.state = PluginRunState::Active;
                plugin.status_text = resp.status_text.clone().unwrap_or_else(|| "运行中".into());
                if let Some(panel) = resp.panel {
                    plugin.cached_panel = Some(panel);
                }
                if let Some(capsule) = resp.capsule {
                    plugin.cached_capsule = Some(capsule);
                }
                plugin.next_poll_at = if poll_secs == 0 {
                    None
                } else {
                    Some(finished_at + Duration::from_secs(u64::from(poll_secs.clamp(1, 86_400))))
                };

                let mut notices = Vec::new();
                for mut notice in resp.notices {
                    notice.plugin_id = plugin_id.clone();
                    if self.notice_dedup.accept(&plugin_id, &notice.dedup_key) {
                        notices.push(notice);
                    }
                }
                if notices.is_empty() && resp.pet_signals.is_empty() {
                    None
                } else {
                    Some((
                        plugin_id,
                        PluginTickOutput {
                            notices,
                            pet_signals: resp.pet_signals,
                            ..Default::default()
                        },
                    ))
                }
            }
            Err(err) => {
                plugin.consecutive_errors = plugin.consecutive_errors.saturating_add(1);
                plugin.state = PluginRunState::Error;
                plugin.status_text = err;
                plugin.next_poll_at = if poll_secs == 0 {
                    None
                } else {
                    let base = u64::from(poll_secs.max(5));
                    let factor = 1u64 << plugin.consecutive_errors.min(4);
                    let backoff = base.saturating_mul(factor).min(IDLE_SLEEP_SECS);
                    Some(finished_at + Duration::from_secs(backoff))
                };
                None
            }
        }
    }

    fn execute_poll(
        &mut self,
        idx: usize,
        shutdown: &AtomicBool,
    ) -> Option<(String, PluginTickOutput)> {
        if shutdown.load(Ordering::Acquire)
            || !self
                .enabled
                .contains(&self.plugins[idx].discovered.manifest.id)
        {
            return None;
        }
        if pawkit_core::runtime::GUARD.tripped() {
            let plugin = &mut self.plugins[idx];
            plugin.state = PluginRunState::Error;
            plugin.status_text = "系统资源保护已触发，暂停外部插件轮询".into();
            plugin.next_poll_at = Some(Instant::now() + Duration::from_secs(60));
            return None;
        }
        let _ipc_lease = pawkit_core::runtime::PLUGIN_IPC.acquire();
        let plugin_id = self.plugins[idx].discovered.manifest.id.clone();
        let plugin_dir = self.plugins[idx].discovered.plugin_dir.clone();
        let manifest = self.plugins[idx].discovered.manifest.clone();
        let config = self
            .configs
            .get(&plugin_id)
            .cloned()
            .unwrap_or(serde_json::Value::Null);

        let req = ExternalPluginRequest {
            op: "poll".into(),
            plugin_id,
            action_id: None,
            payload: None,
            config,
            now_unix: chrono::Utc::now().timestamp(),
        };
        let res = run_plugin_once_with_cancel(&plugin_dir, &manifest, &req, Some(shutdown));
        if shutdown.load(Ordering::Acquire) {
            return None;
        }
        self.apply_execution_result(idx, res, Instant::now())
    }

    fn execute_action(
        &mut self,
        plugin_id: &str,
        action_id: String,
        payload: Option<String>,
        shutdown: &AtomicBool,
    ) -> Option<(String, PluginTickOutput)> {
        if shutdown.load(Ordering::Acquire) || !self.enabled.contains(plugin_id) {
            return None;
        }
        let idx = self
            .plugins
            .iter()
            .position(|p| p.discovered.manifest.id == plugin_id)?;

        if pawkit_core::runtime::GUARD.tripped() {
            let plugin = &mut self.plugins[idx];
            plugin.state = PluginRunState::Error;
            plugin.status_text = "系统资源保护已触发，暂停外部插件执行".into();
            return None;
        }

        let _ipc_lease = pawkit_core::runtime::PLUGIN_IPC.acquire();
        let plugin_dir = self.plugins[idx].discovered.plugin_dir.clone();
        let manifest = self.plugins[idx].discovered.manifest.clone();
        let config = self
            .configs
            .get(plugin_id)
            .cloned()
            .unwrap_or(serde_json::Value::Null);

        let req = ExternalPluginRequest {
            op: "action".into(),
            plugin_id: plugin_id.to_string(),
            action_id: Some(action_id),
            payload,
            config,
            now_unix: chrono::Utc::now().timestamp(),
        };
        let res = run_plugin_once_with_cancel(&plugin_dir, &manifest, &req, Some(shutdown));
        if shutdown.load(Ordering::Acquire) {
            return None;
        }
        self.apply_execution_result(idx, res, Instant::now())
    }
}

fn publish_changes(
    shared: &SharedHostState,
    state: &WorkerState,
    new_event: Option<(String, PluginTickOutput)>,
    on_event: &(dyn Fn() + Send),
) {
    let next_snapshot = state.build_snapshot();
    let mut changed = false;

    {
        let mut snap = shared.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        if *snap != next_snapshot {
            *snap = next_snapshot;
            changed = true;
        }
    }

    if let Some(ev) = new_event {
        let mut queue = shared
            .pending_events
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while queue.len() >= MAX_PENDING_EVENTS {
            queue.pop_front();
        }
        queue.push_back(ev);
        changed = true;
    }

    if changed {
        on_event();
    }
}

struct WorkerDoneGuard {
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl Drop for WorkerDoneGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.done;
        let mut finished = lock.lock().unwrap_or_else(|e| e.into_inner());
        *finished = true;
        cvar.notify_all();
    }
}

/// 非阻塞后台外部插件协调宿主：按需启动单工作线程，支持热重载、显式白名单状态同步、动作派发与零空转休眠。
pub struct ExternalPluginHost {
    tx: Sender<HostCommand>,
    shared: Arc<SharedHostState>,
    shutdown: Arc<AtomicBool>,
    worker_done: Arc<(Mutex<bool>, Condvar)>,
    worker: Mutex<Option<JoinHandle<()>>>,
    last_synced: Mutex<(BTreeSet<String>, BTreeMap<String, serde_json::Value>)>,
}

impl ExternalPluginHost {
    /// 启动后台外部插件宿主（默认启用白名单为空：新发现的外部插件保持未启用，零子进程执行）。
    /// 仅在调用本方法后才会创建工作线程并扫描 `search_roots`。
    pub fn start(search_roots: Vec<PathBuf>, on_event: impl Fn() + Send + 'static) -> Self {
        Self::start_with_enabled(search_roots, BTreeSet::new(), on_event)
    }

    /// 以持久化显式启用白名单 `initial_enabled` 启动后台外部插件宿主：
    /// - 在工作线程首次 `reload_manifests` 前即固定白名单，避免启动竞态窗口；
    /// - 仅白名单内的外部插件会进入轮询，其余插件保持 `Disabled` 且零子进程执行。
    pub fn start_with_enabled(
        search_roots: Vec<PathBuf>,
        initial_enabled: BTreeSet<String>,
        on_event: impl Fn() + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<HostCommand>();
        let shared = Arc::new(SharedHostState {
            snapshot: Mutex::new(ExternalPluginsSnapshot::default()),
            pending_events: Mutex::new(VecDeque::new()),
        });
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_done = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let worker_shutdown = Arc::clone(&shutdown);
        let worker_done_bg = Arc::clone(&worker_done);
        let last_synced = Mutex::new((initial_enabled.clone(), BTreeMap::new()));

        let handle = std::thread::Builder::new()
            .name("pawkit-ext-host".into())
            .spawn(move || {
                let _done_guard = WorkerDoneGuard {
                    done: worker_done_bg,
                };
                if worker_shutdown.load(Ordering::Acquire) {
                    return;
                }
                let mut state = WorkerState::new(search_roots, initial_enabled);
                state.reload_manifests(Instant::now());

                // 先处理启动瞬间可能已排队的同步/停用/退出指令，避免无效轮询
                let mut should_exit = false;
                while let Ok(cmd) = rx.try_recv() {
                    if handle_command(
                        cmd,
                        &mut state,
                        &worker_shared,
                        &worker_shutdown,
                        &on_event,
                    ) {
                        should_exit = true;
                        break;
                    }
                }
                if should_exit || worker_shutdown.load(Ordering::Acquire) {
                    return;
                }

                publish_changes(&worker_shared, &state, None, &on_event);

                loop {
                    if worker_shutdown.load(Ordering::Acquire) {
                        return;
                    }
                    let now = Instant::now();
                    if let Some(due_idx) = state.next_due_plugin_index(now) {
                        let ev = state.execute_poll(due_idx, &worker_shutdown);
                        if worker_shutdown.load(Ordering::Acquire) {
                            return;
                        }
                        publish_changes(&worker_shared, &state, ev, &on_event);

                        // 每次子进程调用结束后立即优先处理指令队列
                        while let Ok(cmd) = rx.try_recv() {
                            if handle_command(
                                cmd,
                                &mut state,
                                &worker_shared,
                                &worker_shutdown,
                                &on_event,
                            ) {
                                return;
                            }
                        }
                        continue;
                    }

                    let wait = state.next_wait_duration(Instant::now());
                    match rx.recv_timeout(wait) {
                        Ok(cmd) => {
                            if handle_command(
                                cmd,
                                &mut state,
                                &worker_shared,
                                &worker_shutdown,
                                &on_event,
                            ) {
                                return;
                            }
                            while let Ok(next_cmd) = rx.try_recv() {
                                if handle_command(
                                    next_cmd,
                                    &mut state,
                                    &worker_shared,
                                    &worker_shutdown,
                                    &on_event,
                                ) {
                                    return;
                                }
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .ok();

        if handle.is_none() {
            let (lock, cvar) = &*worker_done;
            let mut finished = lock.lock().unwrap_or_else(|e| e.into_inner());
            *finished = true;
            cvar.notify_all();
        }

        Self {
            tx,
            shared,
            shutdown,
            worker_done,
            worker: Mutex::new(handle),
            last_synced,
        }
    }

    pub fn reload(&self) {
        let _ = self.tx.send(HostCommand::Reload);
    }

    /// 同步外部插件显式启用白名单（`enabled`）与配置映射；仅白名单内的插件允许启动子进程执行。
    pub fn sync_state(
        &self,
        enabled: BTreeSet<String>,
        configs: BTreeMap<String, serde_json::Value>,
    ) {
        {
            let mut last = self.last_synced.lock().unwrap_or_else(|e| e.into_inner());
            *last = (enabled.clone(), configs.clone());
        }
        let _ = self
            .tx
            .send(HostCommand::SyncState { enabled, configs });
    }

    /// 仅当显式启用白名单或插件配置发生变化时才向后台线程发送同步指令（无变化时零分配/零通信）。
    pub fn sync_state_if_changed(
        &self,
        enabled: &BTreeSet<String>,
        configs: &BTreeMap<String, serde_json::Value>,
    ) -> bool {
        let payload = {
            let mut last = self.last_synced.lock().unwrap_or_else(|e| e.into_inner());
            if last.0 == *enabled && last.1 == *configs {
                return false;
            }
            let next_enabled = enabled.clone();
            let next_configs = configs.clone();
            *last = (next_enabled.clone(), next_configs.clone());
            (next_enabled, next_configs)
        };
        let _ = self.tx.send(HostCommand::SyncState {
            enabled: payload.0,
            configs: payload.1,
        });
        true
    }

    pub fn dispatch_action(&self, plugin_id: String, action_id: String, payload: Option<String>) {
        let _ = self.tx.send(HostCommand::DispatchAction {
            plugin_id,
            action_id,
            payload,
        });
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.tx.send(HostCommand::Shutdown);
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(handle) = handle else {
            return;
        };
        let (lock, cvar) = &*self.worker_done;
        let finished = {
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let (guard, _) = cvar
                .wait_timeout_while(guard, SHUTDOWN_JOIN_WAIT, |done| !*done)
                .unwrap_or_else(|e| e.into_inner());
            *guard
        };
        if finished {
            let _ = handle.join();
        }
    }

    pub fn snapshot(&self) -> ExternalPluginsSnapshot {
        self.shared
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn drain_events(&self) -> Vec<(String, PluginTickOutput)> {
        let mut guard = self
            .shared
            .pending_events
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    }
}

impl Drop for ExternalPluginHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 返回 `true` 表示收到退出指令，工作线程应立即结束。
fn handle_command(
    cmd: HostCommand,
    state: &mut WorkerState,
    shared: &SharedHostState,
    shutdown: &AtomicBool,
    on_event: &(dyn Fn() + Send),
) -> bool {
    match cmd {
        HostCommand::Reload => {
            state.reload_manifests(Instant::now());
            publish_changes(shared, state, None, on_event);
            false
        }
        HostCommand::SyncState { enabled, configs } => {
            state.sync_state(enabled, configs, Instant::now());
            publish_changes(shared, state, None, on_event);
            false
        }
        HostCommand::DispatchAction {
            plugin_id,
            action_id,
            payload,
        } => {
            let ev = state.execute_action(&plugin_id, action_id, payload, shutdown);
            if shutdown.load(Ordering::Acquire) {
                return true;
            }
            publish_changes(shared, state, ev, on_event);
            false
        }
        HostCommand::Shutdown => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pawkit_core::{WidgetNode, WidgetTone};
    use std::sync::atomic::AtomicUsize;

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-ext-runner-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_test_script(dir: &Path, name_base: &str, windows_cmd: &str, unix_sh: &str) -> String {
        #[cfg(windows)]
        {
            let _ = unix_sh;
            let filename = format!("{name_base}.cmd");
            std::fs::write(dir.join(&filename), windows_cmd).unwrap();
            filename
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = windows_cmd;
            let filename = format!("{name_base}.sh");
            let path = dir.join(&filename);
            std::fs::write(&path, unix_sh).unwrap();
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).unwrap();
            filename
        }
    }

    #[test]
    fn parse_stdout_handles_multiline_noisy_prefix_bom_and_enforces_plugin_id() {
        let noisy = "\u{feff}debug: warming up\n\
            {\"status_text\":\"ok\",\"notices\":[{\"plugin_id\":\"spoofed\",\"dedup_key\":\"k1\",\"title\":\"Hi\",\"body\":\"Body\"}],\"pet_signals\":[\"celebrate\"]}";
        let resp = parse_stdout_response(noisy, "real_plugin").unwrap();
        assert_eq!(resp.status_text.as_deref(), Some("ok"));
        assert_eq!(resp.notices.len(), 1);
        assert_eq!(resp.notices[0].plugin_id, "real_plugin");
        assert_eq!(resp.pet_signals, vec![PetSignal::Celebrate]);

        let pretty = r#"{
            "status_text": "多行 JSON",
            "notices": [
                { "dedup_key": "k2", "title": "提示", "body": "省略 plugin_id 也兼容" }
            ]
        }"#;
        let resp2 = parse_stdout_response(pretty, "pretty_plugin").unwrap();
        assert_eq!(resp2.status_text.as_deref(), Some("多行 JSON"));
        assert_eq!(resp2.notices[0].plugin_id, "pretty_plugin");
    }

    #[test]
    fn run_plugin_once_executes_real_subprocess_and_decodes_full_response() {
        let dir = unique_temp_dir("exec");
        let response_json = serde_json::json!({
            "status_text": "已同步",
            "capsule": { "text": "26C 晴", "tone": "sage" },
            "panel": {
                "title": "天气卡片",
                "subtitle": "实时",
                "nodes": [
                    { "kind": "header", "text": "今日概览" },
                    { "kind": "progress_bar", "label": "湿度", "fraction": 0.6, "detail": "60%", "tone": "sapphire" },
                    { "kind": "button", "label": "刷新", "action_id": "refresh", "payload": "now", "tone": "accent" }
                ]
            },
            "notices": [{
                "plugin_id": "spoofed-other",
                "dedup_key": "rain-1",
                "title": "晴朗",
                "body": "适合出门",
                "urgent": true,
                "duration_secs": 10
            }],
            "pet_signals": ["celebrate", "warm_greet"]
        });
        std::fs::write(
            dir.join("response.json"),
            serde_json::to_string(&response_json).unwrap(),
        )
        .unwrap();

        let win_script = "@echo off\r\nset /p _REQ=\r\ntype response.json\r\n";
        let unix_script = "#!/bin/sh\nread _req || true\ncat response.json\n";
        let entry = write_test_script(&dir, "echo_plugin", win_script, unix_script);

        let manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
            "id": "demo_weather",
            "name": "示例天气",
            "entry": entry,
            "has_panel": true,
            "has_capsule": true,
            "timeout_ms": 4000
        }))
        .unwrap();

        let req = ExternalPluginRequest {
            op: "poll".into(),
            plugin_id: manifest.id.clone(),
            action_id: None,
            payload: None,
            config: serde_json::json!({"city": "Shanghai"}),
            now_unix: 1_700_000_123,
        };

        let resp = run_plugin_once(&dir, &manifest, &req).unwrap();
        assert_eq!(resp.status_text.as_deref(), Some("已同步"));
        assert_eq!(
            resp.capsule,
            Some(CapsuleSummary {
                text: "26C 晴".into(),
                tone: WidgetTone::Sage,
            })
        );

        let panel = resp.panel.expect("应返回 WidgetTree");
        assert_eq!(panel.title, "天气卡片");
        assert_eq!(panel.subtitle.as_deref(), Some("实时"));
        assert_eq!(panel.nodes.len(), 3);
        assert_eq!(
            panel.nodes[2],
            WidgetNode::Button {
                label: "刷新".into(),
                action_id: "refresh".into(),
                payload: Some("now".into()),
                tone: WidgetTone::Accent,
            }
        );

        assert_eq!(resp.notices.len(), 1);
        assert_eq!(
            resp.notices[0].plugin_id, "demo_weather",
            "宿主必须强制覆写 notice.plugin_id 防止跨插件伪造"
        );
        assert_eq!(resp.notices[0].dedup_key, "rain-1");
        assert_eq!(resp.notices[0].title, "晴朗");
        assert!(resp.notices[0].urgent);
        assert_eq!(resp.notices[0].duration_secs, 10);

        assert_eq!(
            resp.pet_signals,
            vec![PetSignal::Celebrate, PetSignal::WarmGreet]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_plugin_once_kills_slow_subprocess_and_returns_timeout_error() {
        let dir = unique_temp_dir("timeout");
        // ping -n 15 会在子进程内产生孙进程睡眠约 14 秒，顺带验证 Win32 Job Object 清理整棵进程树
        let win_script = "@echo off\r\nping -n 15 127.0.0.1 >nul\r\necho {\"status_text\":\"late\"}\r\n";
        let unix_script = "#!/bin/sh\nsleep 15\necho '{\"status_text\":\"late\"}'\n";
        let entry = write_test_script(&dir, "slow_plugin", win_script, unix_script);

        let manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
            "id": "slow_probe",
            "name": "超时探针",
            "entry": entry,
            "timeout_ms": 500
        }))
        .unwrap();

        let req = ExternalPluginRequest {
            op: "poll".into(),
            plugin_id: manifest.id.clone(),
            action_id: None,
            payload: None,
            config: serde_json::Value::Null,
            now_unix: 1_700_000_200,
        };

        let start = Instant::now();
        let err = run_plugin_once(&dir, &manifest, &req).unwrap_err();
        let elapsed = start.elapsed();

        assert_eq!(err, "插件执行超时");
        assert!(
            elapsed < Duration::from_secs(4),
            "超时强杀与管道回收耗时过长：{elapsed:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_plugin_host_polls_dispatches_actions_dedups_and_idles_cleanly() {
        // 1) 空目录零事件、立即退出验证
        let empty_root = unique_temp_dir("host-empty");
        let empty_events = Arc::new(AtomicUsize::new(0));
        let empty_events_clone = Arc::clone(&empty_events);
        let idle_host = ExternalPluginHost::start(vec![empty_root.clone()], move || {
            empty_events_clone.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(empty_events.load(Ordering::SeqCst), 0);
        assert!(idle_host.snapshot().plugins.is_empty());
        let shutdown_start = Instant::now();
        idle_host.shutdown();
        assert!(
            shutdown_start.elapsed() < Duration::from_secs(1),
            "空转休眠宿主应在 shutdown 时立刻唤醒退出"
        );
        let _ = std::fs::remove_dir_all(&empty_root);

        // 2) 真实插件轮询、事件去重、动作派发与停用同步验证
        let root = unique_temp_dir("host-live");
        let plugin_dir = root.join("hello_ext");
        std::fs::create_dir_all(&plugin_dir).unwrap();

        let poll_json = r#"{"status_text":"poll-ok","capsule":{"text":"P1","tone":"accent"},"panel":{"title":"Ext Panel","nodes":[{"kind":"banner","text":"Hello"}]},"notices":[{"plugin_id":"other","dedup_key":"once-1","title":"T","body":"B"}],"pet_signals":["warm_greet"]}"#;
        let action_json = r#"{"status_text":"action-ok","capsule":{"text":"A1","tone":"sage"},"panel":{"title":"Ext Panel","nodes":[{"kind":"banner","text":"Acted"}]},"notices":[{"plugin_id":"other","dedup_key":"once-1","title":"T","body":"B"}],"pet_signals":["celebrate"]}"#;

        let win_script = format!(
            "@echo off\r\nsetlocal enabledelayedexpansion\r\nset /p REQ=\r\necho !REQ! | findstr /C:\"\\\"op\\\":\\\"action\\\"\" >nul\r\nif %errorlevel%==0 (\r\n  echo {action_json}\r\n) else (\r\n  echo {poll_json}\r\n)\r\n"
        );
        let unix_script = format!(
            "#!/bin/sh\nread REQ || true\ncase \"$REQ\" in\n  *'\"op\":\"action\"'*) printf '%s\\n' '{action_json}' ;;\n  *) printf '%s\\n' '{poll_json}' ;;\nesac\n"
        );
        let entry = write_test_script(&plugin_dir, "worker", &win_script, &unix_script);

        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "id": "hello_ext",
                "name": "外部测试插件",
                "entry": entry,
                "poll_secs": 3600,
                "timeout_ms": 4000,
                "has_panel": true,
                "has_capsule": true
            }))
            .unwrap(),
        )
        .unwrap();

        let (ev_tx, ev_rx) = mpsc::channel::<()>();
        let initial_enabled: BTreeSet<String> = ["hello_ext".to_string()].into_iter().collect();
        let host =
            ExternalPluginHost::start_with_enabled(vec![root.clone()], initial_enabled, move || {
                let _ = ev_tx.send(());
            });

        // 等待首次轮询完成并产出面板与胶囊
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| p.status_text == "poll-ok")
            {
                assert_eq!(snap.panels.len(), 1);
                assert_eq!(snap.capsules.len(), 1);
                assert_eq!(snap.capsules[0].1.text, "P1");
                break;
            }
            assert!(Instant::now() < deadline, "等待首次外部插件轮询超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(200));
        }

        // drain_events 返回首轮通知与宠物信号，二次 drain 必须为空
        let drained = host.drain_events();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].0, "hello_ext");
        assert_eq!(drained[0].1.notices.len(), 1);
        assert_eq!(drained[0].1.notices[0].plugin_id, "hello_ext");
        assert_eq!(drained[0].1.pet_signals, vec![PetSignal::WarmGreet]);
        assert!(host.drain_events().is_empty());

        // 派发动作：验证状态更新、重复 dedup_key 通知被去重，新 pet_signal 正常透出
        host.dispatch_action("hello_ext".into(), "boost".into(), Some("x2".into()));
        let act_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| p.status_text == "action-ok")
            {
                assert_eq!(snap.capsules[0].1.text, "A1");
                break;
            }
            assert!(Instant::now() < act_deadline, "等待动作执行结果超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(200));
        }

        let act_events = host.drain_events();
        assert_eq!(act_events.len(), 1);
        assert!(
            act_events[0].1.notices.is_empty(),
            "相同 dedup_key 的重复通知应被去重"
        );
        assert_eq!(act_events[0].1.pet_signals, vec![PetSignal::Celebrate]);

        // 停用同步（传入空启用白名单）：应清除活跃面板与胶囊并切换状态为 Disabled
        host.sync_state(BTreeSet::new(), BTreeMap::new());
        let dis_deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snap = host.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| p.state == PluginRunState::Disabled)
            {
                assert!(!snap.plugins[0].enabled);
                assert!(snap.panels.is_empty());
                assert!(snap.capsules.is_empty());
                break;
            }
            assert!(Instant::now() < dis_deadline, "等待停用同步生效超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(100));
        }

        host.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn run_plugin_once_rejects_oversized_stdout_cleanly() {
        let dir = unique_temp_dir("oversize");
        // 写入超过 256 KB 的响应文件，验证读取上限生效且不会挂死
        let oversized = format!(
            "{{\"status_text\":\"{}\"}}",
            "x".repeat(MAX_STDOUT_BYTES + 8192)
        );
        std::fs::write(dir.join("huge.json"), oversized).unwrap();

        let win_script = "@echo off\r\ntype huge.json\r\n";
        let unix_script = "#!/bin/sh\ncat huge.json\n";
        let entry = write_test_script(&dir, "huge_plugin", win_script, unix_script);

        let manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
            "id": "huge_probe",
            "name": "大输出探针",
            "entry": entry,
            "timeout_ms": 2000
        }))
        .unwrap();

        let req = ExternalPluginRequest {
            op: "poll".into(),
            plugin_id: manifest.id.clone(),
            action_id: None,
            payload: None,
            config: serde_json::Value::Null,
            now_unix: 1_700_000_300,
        };

        let err = run_plugin_once(&dir, &manifest, &req).unwrap_err();
        assert!(
            err.contains("256 KB"),
            "超出 256 KB 应返回明确超限错误，实际：{err}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_plugin_host_reload_discovers_newly_added_plugin() {
        let root = unique_temp_dir("host-reload");
        let (ev_tx, ev_rx) = mpsc::channel::<()>();
        let host = ExternalPluginHost::start(vec![root.clone()], move || {
            let _ = ev_tx.send(());
        });

        std::thread::sleep(Duration::from_millis(60));
        assert!(host.snapshot().plugins.is_empty());

        // 运行中动态放入新插件并触发 reload()
        let plugin_dir = root.join("late_plugin");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        let entry = write_test_script(
            &plugin_dir,
            "run",
            "@echo off\r\necho {\"status_text\":\"reloaded\"}\r\n",
            "#!/bin/sh\necho '{\"status_text\":\"reloaded\"}'\n",
        );
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string(&serde_json::json!({
                "id": "late_plugin",
                "name": "热加载插件",
                "entry": entry,
                "poll_secs": 0
            }))
            .unwrap(),
        )
        .unwrap();

        host.reload();

        // 新发现的外部插件默认必须处于 Disabled 状态，不会自动执行
        let discover_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if snap.plugins.first().is_some_and(|p| {
                p.meta.id == "late_plugin" && !p.enabled && p.state == PluginRunState::Disabled
            }) {
                break;
            }
            assert!(Instant::now() < discover_deadline, "热加载后未在预期时间内发现新插件");
            let _ = ev_rx.recv_timeout(Duration::from_millis(200));
        }

        // 显式加入启用白名单后立即执行轮询
        let enabled: BTreeSet<String> = ["late_plugin".to_string()].into_iter().collect();
        host.sync_state(enabled, BTreeMap::new());

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| p.meta.id == "late_plugin" && p.status_text == "reloaded")
            {
                break;
            }
            assert!(Instant::now() < deadline, "显式启用热加载插件后未在预期时间内完成轮询");
            let _ = ev_rx.recv_timeout(Duration::from_millis(200));
        }

        host.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_entry_program_blocks_path_fallback_and_unsafe_paths() {
        let dir = unique_temp_dir("resolve-guard");
        // 未在插件目录内放置 powershell.exe，绝不允许回退到系统 PATH
        assert!(resolve_entry_program(&dir, "powershell.exe").is_err());
        assert!(resolve_entry_program(&dir, "cmd.exe").is_err());
        assert!(resolve_entry_program(&dir, "../escape.cmd").is_err());
        assert!(resolve_entry_program(&dir, r"C:\Windows\System32\cmd.exe").is_err());
        assert!(resolve_entry_program(&dir, r"\\server\share\x.exe").is_err());

        let sub = dir.join("bin");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("worker.cmd"), "@echo off\r\n").unwrap();
        let (prog, work_dir) = resolve_entry_program(&dir, "bin/worker.cmd").unwrap();
        assert!(prog.is_file());
        assert!(prog.starts_with(&work_dir));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_stdout_caps_panel_nodes_notices_and_pet_signals() {
        let nodes: Vec<_> = (0..100)
            .map(|i| serde_json::json!({ "kind": "header", "text": format!("n{i}") }))
            .collect();
        let notices: Vec<_> = (0..16)
            .map(|i| {
                serde_json::json!({
                    "dedup_key": format!("k{i}"),
                    "title": format!("t{i}"),
                    "body": "b"
                })
            })
            .collect();
        let signals = vec![
            "celebrate",
            "warm_greet",
            "stretch",
            "alert_peek",
            "celebrate",
            "warm_greet",
        ];
        let payload = serde_json::json!({
            "panel": { "title": "Big", "nodes": nodes },
            "notices": notices,
            "pet_signals": signals
        });
        let resp = parse_stdout_response(&payload.to_string(), "cap_plugin").unwrap();
        assert_eq!(resp.panel.unwrap().nodes.len(), MAX_PANEL_NODES);
        assert_eq!(resp.notices.len(), MAX_NOTICES_PER_RESPONSE);
        assert_eq!(resp.pet_signals.len(), MAX_PET_SIGNALS_PER_RESPONSE);
        assert!(resp.notices.iter().all(|n| n.plugin_id == "cap_plugin"));
    }

    #[test]
    fn run_plugin_once_scrubs_parent_secrets_and_keeps_plugin_env() {
        let dir = unique_temp_dir("env-scrub");
        let win_script =
            "@echo off\r\necho {\"status_text\":\"id=%PAWKIT_PLUGIN_ID%|up=%USERPROFILE%|gh=%GITHUB_TOKEN%\"}\r\n";
        let unix_script =
            "#!/bin/sh\nprintf '{\"status_text\":\"id=%s|up=%s|gh=%s\"}\\n' \"$PAWKIT_PLUGIN_ID\" \"$HOME\" \"$GITHUB_TOKEN\"\n";
        let entry = write_test_script(&dir, "env_probe", win_script, unix_script);
        let manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
            "id": "env_probe",
            "name": "环境隔离探针",
            "entry": entry,
            "timeout_ms": 4000
        }))
        .unwrap();
        let req = ExternalPluginRequest {
            op: "poll".into(),
            plugin_id: manifest.id.clone(),
            action_id: None,
            payload: None,
            config: serde_json::Value::Null,
            now_unix: 1_700_000_400,
        };
        let resp = run_plugin_once(&dir, &manifest, &req).unwrap();
        assert_eq!(resp.status_text.as_deref(), Some("id=env_probe|up=|gh="));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn sandboxed_env_sets_run_as_invoker_on_windows() {
        let manifest: ExternalPluginManifest = serde_json::from_value(serde_json::json!({
            "id": "compat_probe",
            "name": "提权隔离探针",
            "entry": "probe.cmd"
        }))
        .unwrap();
        let mut cmd = Command::new("probe.cmd");
        apply_sandboxed_env(&mut cmd, Path::new("probe.cmd"), Path::new("."), &manifest);
        let compat = cmd.get_envs().find_map(|(k, v)| {
            k.to_str()
                .filter(|name| name.eq_ignore_ascii_case("__COMPAT_LAYER"))
                .and_then(|_| v.and_then(|val| val.to_str()))
                .map(str::to_string)
        });
        assert_eq!(compat.as_deref(), Some("RunAsInvoker"));
    }

    #[test]
    fn publish_changes_caps_pending_events_at_128() {
        let shared = SharedHostState {
            snapshot: Mutex::new(ExternalPluginsSnapshot::default()),
            pending_events: Mutex::new(VecDeque::new()),
        };
        let state = WorkerState::new(Vec::new(), BTreeSet::new());
        for i in 0..200 {
            let ev = (
                format!("p{i}"),
                PluginTickOutput {
                    pet_signals: vec![PetSignal::Celebrate],
                    ..Default::default()
                },
            );
            publish_changes(&shared, &state, Some(ev), &|| {});
        }
        let guard = shared.pending_events.lock().unwrap();
        assert_eq!(guard.len(), MAX_PENDING_EVENTS);
        assert_eq!(guard.front().unwrap().0, "p72");
        assert_eq!(guard.back().unwrap().0, "p199");
    }

    #[test]
    fn host_shutdown_interrupts_slow_plugin_without_long_block() {
        let root = unique_temp_dir("host-fast-shutdown");
        let plugin_dir = root.join("slow_shutdown");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        let win_script =
            "@echo off\r\nping -n 15 127.0.0.1 >nul\r\necho {\"status_text\":\"done\"}\r\n";
        let unix_script = "#!/bin/sh\nsleep 15\necho '{\"status_text\":\"done\"}'\n";
        let entry = write_test_script(&plugin_dir, "slow", win_script, unix_script);
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string(&serde_json::json!({
                "id": "slow_shutdown",
                "name": "长耗时退出测试",
                "entry": entry,
                "poll_secs": 3600,
                "timeout_ms": 15000
            }))
            .unwrap(),
        )
        .unwrap();

        let enabled: BTreeSet<String> = ["slow_shutdown".to_string()].into_iter().collect();
        let host = ExternalPluginHost::start_with_enabled(vec![root.clone()], enabled, || {});
        // 留出时间让后台线程启动子进程
        std::thread::sleep(Duration::from_millis(250));
        let start = Instant::now();
        host.shutdown();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(3),
            "shutdown 不应等待 15s 插件超时，实际耗时：{elapsed:?}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn external_plugin_opt_in_allowlist_blocks_execution_until_explicit_enable_and_persists_across_restart()
    {
        let root = unique_temp_dir("host-opt-in");
        let plugin_dir = root.join("optin_probe");
        std::fs::create_dir_all(&plugin_dir).unwrap();

        let win_script = "@echo off\r\necho tick>>runs.log\r\necho {\"status_text\":\"executed\",\"capsule\":{\"text\":\"OK\",\"tone\":\"sage\"}}\r\n";
        let unix_script = "#!/bin/sh\necho tick >> runs.log\necho '{\"status_text\":\"executed\",\"capsule\":{\"text\":\"OK\",\"tone\":\"sage\"}}'\n";
        let entry = write_test_script(&plugin_dir, "probe", win_script, unix_script);
        std::fs::write(
            plugin_dir.join("plugin.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "id": "optin_probe",
                "name": "显式授权探针",
                "entry": entry,
                "poll_secs": 3600,
                "timeout_ms": 4000,
                "has_panel": false,
                "has_capsule": true
            }))
            .unwrap(),
        )
        .unwrap();

        let runs_log = plugin_dir.join("runs.log");
        let run_count = || -> usize {
            std::fs::read_to_string(&runs_log).map_or(0, |s| s.lines().count())
        };

        // 1) 空默认白名单首次发现：插件保持 Disabled 且 0 次子进程执行
        let (ev_tx, ev_rx) = mpsc::channel::<()>();
        let host = ExternalPluginHost::start(vec![root.clone()], move || {
            let _ = ev_tx.send(());
        });
        let discover_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if let Some(p) = snap.plugins.first() {
                assert_eq!(p.meta.id, "optin_probe");
                assert!(!p.meta.default_enabled);
                assert!(!p.enabled);
                assert_eq!(p.state, PluginRunState::Disabled);
                assert_eq!(p.status_text, "未启用");
                assert!(snap.capsules.is_empty());
                break;
            }
            assert!(Instant::now() < discover_deadline, "等待首次发现外部插件超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(run_count(), 0, "首次发现未授权外部插件时严禁执行子进程");

        // 2) 重新扫描与未启用状态下的动作派发仍必须保持 0 次执行
        host.reload();
        host.dispatch_action("optin_probe".into(), "ping".into(), None);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(run_count(), 0, "重新扫描或未授权动作派发均不得触发子进程执行");
        assert_eq!(host.snapshot().plugins[0].state, PluginRunState::Disabled);

        // 3) 显式加入白名单：立即转为 Active 并执行 1 次轮询
        let allowlist: BTreeSet<String> = ["optin_probe".to_string()].into_iter().collect();
        host.sync_state(allowlist.clone(), BTreeMap::new());
        let exec_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host.snapshot();
            if snap.plugins.first().is_some_and(|p| {
                p.enabled && p.state == PluginRunState::Active && p.status_text == "executed"
            }) {
                assert_eq!(snap.capsules.len(), 1);
                break;
            }
            assert!(Instant::now() < exec_deadline, "显式启用后等待外部插件执行超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(100));
        }
        assert_eq!(run_count(), 1, "显式启用后应正好执行 1 次子进程");

        // 4) 移出白名单停用并重启为空白名单宿主：不再产生任何新执行
        host.sync_state(BTreeSet::new(), BTreeMap::new());
        let dis_deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let snap = host.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| !p.enabled && p.state == PluginRunState::Disabled)
            {
                assert!(snap.capsules.is_empty());
                break;
            }
            assert!(Instant::now() < dis_deadline, "等待外部插件停用超时");
            let _ = ev_rx.recv_timeout(Duration::from_millis(100));
        }
        host.shutdown();

        let (ev_tx2, ev_rx2) = mpsc::channel::<()>();
        let host2 = ExternalPluginHost::start(vec![root.clone()], move || {
            let _ = ev_tx2.send(());
        });
        let rediscover_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host2.snapshot();
            if snap
                .plugins
                .first()
                .is_some_and(|p| !p.enabled && p.state == PluginRunState::Disabled)
            {
                break;
            }
            assert!(Instant::now() < rediscover_deadline, "重启空白名单宿主等待发现超时");
            let _ = ev_rx2.recv_timeout(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(run_count(), 1, "停用后以空白名单重启宿主严禁再次执行子进程");
        host2.shutdown();

        // 5) 携带持久化白名单重启宿主：已授权插件自动恢复运行
        let (ev_tx3, ev_rx3) = mpsc::channel::<()>();
        let host3 =
            ExternalPluginHost::start_with_enabled(vec![root.clone()], allowlist, move || {
                let _ = ev_tx3.send(());
            });
        let resume_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = host3.snapshot();
            if snap.plugins.first().is_some_and(|p| {
                p.enabled && p.state == PluginRunState::Active && p.status_text == "executed"
            }) {
                assert_eq!(snap.capsules.len(), 1);
                break;
            }
            assert!(Instant::now() < resume_deadline, "携带持久化白名单重启应自动恢复插件运行");
            let _ = ev_rx3.recv_timeout(Duration::from_millis(100));
        }
        assert_eq!(run_count(), 2, "携带持久化白名单重启应自动执行 1 次轮询（累计 2 次）");
        host3.shutdown();

        let _ = std::fs::remove_dir_all(&root);
    }
}
