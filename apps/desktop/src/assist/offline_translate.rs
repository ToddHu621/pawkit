//! 本地零打包体积离线英译中引擎（Direct Upstream CDN Bergamot WASM + Firefox Translations En->Zh 模型）：
//!
//! 核心工程保证：
//! - **安装包零膨胀**：`pawkit.exe` 不内嵌任何模型或 WASM 字节，仅内置经过校验的 7 文件上游 CDN 清单；
//! - **原子下载与可断点续传**：每个资源先流式落盘至 `<name>.part`（64 MiB 上限 + 60s 读超时 + 自动跟 5 跳重定向），
//!   对 Windows `file://` 路径兼容补丁就地修补后再原子替换正式文件名，避免残缺文件污染缓存；
//! - **懒启动 + 60 秒空闲自动释放内存**：仅在首次离线翻译请求时静默拉起 `node.exe pawkit-bergamot-bridge.cjs`
//!   （`CREATE_NO_WINDOW`，绝不闪烁黑框），空闲满 60 秒由轻量守护线程自动销毁子进程，彻底归还 100% RAM。

use pawkit_core::fs_util::{atomic_write, config_dir};
use pawkit_core::net::system_proxy_url;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// 模型子目录名（位于 `%LOCALAPPDATA%\Pawkit\models\bergamot-enzh` 或自定义目录下）。
pub const MODEL_SUBDIR: &str = "bergamot-enzh";

/// 本地持久化桥接脚本文件名。
pub const BRIDGE_SCRIPT_NAME: &str = "pawkit-bergamot-bridge.cjs";

/// 离线翻译工作进程空闲自动销毁阈值（60 秒后彻底释放常驻 RAM）。
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

const WATCHDOG_POLL_INTERVAL: Duration = Duration::from_secs(5);
const WORKER_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);
const DOWNLOAD_WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_MAX_REDIRECTS: u32 = 5;
const MAX_MODEL_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 单个上游离线资源文件声明（按 `urls` 顺序主备回退）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelAssetSpec {
    pub name: &'static str,
    pub urls: &'static [&'static str],
}

/// 经过验证的 7 文件上游 CDN 清单（Bergamot WASM 0.4.9 + Mozilla Firefox Translations En->Zh 模型）。
pub const MODEL_MANIFEST: &[ModelAssetSpec] = &[
    // WASM 运行时（jsDelivr 主源 + unpkg 备源）
    ModelAssetSpec {
        name: "translator-worker.js",
        urls: &[
            "https://cdn.jsdelivr.net/npm/@browsermt/bergamot-translator@0.4.9/worker/translator-worker.js",
            "https://unpkg.com/@browsermt/bergamot-translator@0.4.9/worker/translator-worker.js",
        ],
    },
    ModelAssetSpec {
        name: "bergamot-translator-worker.js",
        urls: &[
            "https://cdn.jsdelivr.net/npm/@browsermt/bergamot-translator@0.4.9/worker/bergamot-translator-worker.js",
            "https://unpkg.com/@browsermt/bergamot-translator@0.4.9/worker/bergamot-translator-worker.js",
        ],
    },
    ModelAssetSpec {
        name: "bergamot-translator-worker.wasm",
        urls: &[
            "https://cdn.jsdelivr.net/npm/@browsermt/bergamot-translator@0.4.9/worker/bergamot-translator-worker.wasm",
            "https://unpkg.com/@browsermt/bergamot-translator@0.4.9/worker/bergamot-translator-worker.wasm",
        ],
    },
    // En -> Zh 量化翻译模型与词表（Mozilla Firefox Translations 官方 CDN）
    ModelAssetSpec {
        name: "model.enzh.intgemm.alphas.bin",
        urls: &[
            "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/a7ff7d5e-e67e-406c-a34b-a7edea35b10e.bin",
        ],
    },
    ModelAssetSpec {
        name: "lex.50.50.enzh.s2t.bin",
        urls: &[
            "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/da8fccc0-31df-4665-9703-96d36606e019.bin",
        ],
    },
    ModelAssetSpec {
        name: "srcvocab.enzh.spm",
        urls: &[
            "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/ea98c52c-58dc-45d5-af23-38f2b029d020.spm",
        ],
    },
    ModelAssetSpec {
        name: "trgvocab.enzh.spm",
        urls: &[
            "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/bddbda68-d4d2-4317-a0a1-119caa47525e.spm",
        ],
    },
];

const WINDOWS_FILE_READ_NEEDLE: &str = "const buffer = await readFile(url.pathname);";
const WINDOWS_FILE_READ_PATCH: &str = "const {fileURLToPath} = require(/* webpackIgnore: true */ 'node:url');\n                const buffer = await readFile(fileURLToPath(url));";

const WINDOWS_LOCATION_NEEDLE: &str = "return new URL(`file://${__filename}`);";
const WINDOWS_LOCATION_PATCH: &str = "const {pathToFileURL} = require(/* webpackIgnore: true */ 'node:url');\n            return pathToFileURL(__filename);";

/// 离线翻译模型状态快照（供设置页与卡片 UI 直接渲染）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfflineModelStatus {
    NotInstalled,
    Downloading {
        done_files: usize,
        total_files: usize,
        current_file: String,
        downloaded_bytes: u64,
    },
    Ready {
        total_bytes: u64,
        dir: PathBuf,
        runtime_available: bool,
    },
    Error(String),
}

struct DownloadState {
    done_files: usize,
    total_files: usize,
    current_file: String,
    downloaded_bytes: u64,
    last_error: Option<(PathBuf, String)>,
}

impl Default for DownloadState {
    fn default() -> Self {
        Self {
            done_files: 0,
            total_files: MODEL_MANIFEST.len(),
            current_file: String::new(),
            downloaded_bytes: 0,
            last_error: None,
        }
    }
}

static HAS_NODE_RUNTIME: OnceLock<bool> = OnceLock::new();
static DOWNLOAD_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_CANCELLED: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_STATE: OnceLock<Mutex<DownloadState>> = OnceLock::new();
static WORKER_MANAGER: OnceLock<Mutex<WorkerManager>> = OnceLock::new();

fn download_state() -> &'static Mutex<DownloadState> {
    DOWNLOAD_STATE.get_or_init(|| Mutex::new(DownloadState::default()))
}

fn worker_manager() -> &'static Mutex<WorkerManager> {
    WORKER_MANAGER.get_or_init(|| Mutex::new(WorkerManager::default()))
}

/// 默认模型根目录：Windows 优先落于 `%LOCALAPPDATA%\Pawkit\models`（避免大体积二进制污染漫游 `%APPDATA%` 或只读安装目录），
/// 否则回退至 `pawkit_core::fs_util::config_dir().join("models")`。
pub fn default_models_root() -> PathBuf {
    #[cfg(windows)]
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    #[cfg(not(windows))]
    let local_app_data: Option<PathBuf> = None;

    resolve_default_models_root_from(local_app_data.as_deref(), &config_dir())
}

fn resolve_default_models_root_from(
    local_app_data: Option<&Path>,
    fallback_config_dir: &Path,
) -> PathBuf {
    if let Some(local) = local_app_data.filter(|p| !p.as_os_str().is_empty()) {
        return local.join("Pawkit").join("models");
    }
    fallback_config_dir.join("models")
}

fn normalize_custom_model_dir(custom_dir: &str) -> Option<PathBuf> {
    let trimmed = custom_dir.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = PathBuf::from(trimmed);
    let already_subdir = base
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(MODEL_SUBDIR));
    if already_subdir {
        Some(base.components().collect())
    } else {
        Some(base.join(MODEL_SUBDIR))
    }
}

fn resolve_model_dir_with(
    custom_dir: &str,
    exe_dir: Option<&Path>,
    default_root: &Path,
) -> PathBuf {
    if let Some(custom) = normalize_custom_model_dir(custom_dir) {
        return custom;
    }
    if let Some(dir) = exe_dir {
        let portable = dir.join("models").join(MODEL_SUBDIR);
        if is_model_installed(&portable) {
            return portable;
        }
    }
    default_root.join(MODEL_SUBDIR)
}

fn writable_model_dir_with(custom_dir: &str, default_root: &Path) -> PathBuf {
    if let Some(custom) = normalize_custom_model_dir(custom_dir) {
        return custom;
    }
    default_root.join(MODEL_SUBDIR)
}

/// 解析模型读取目录：
/// 1. 若用户指定了 `custom_dir`，返回 `<custom_dir>/bergamot-enzh`（若末尾已是 `bergamot-enzh` 则不重复拼接）；
/// 2. 否则若便携目录 `<exe_dir>/models/bergamot-enzh` 已存在完整 7 文件，则优先使用便携目录；
/// 3. 否则返回 `default_models_root().join("bergamot-enzh")`。
pub fn resolve_model_dir(custom_dir: &str) -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    resolve_model_dir_with(custom_dir, exe_dir.as_deref(), &default_models_root())
}

/// 返回用户可写的模型下载/清理目标目录（永不写入 `<exe_dir>`）。
pub fn writable_model_dir(custom_dir: &str) -> PathBuf {
    writable_model_dir_with(custom_dir, &default_models_root())
}

/// 校验目录内全部 7 个清单文件均存在且非空（`len > 0`）。
pub fn is_model_installed(dir: &Path) -> bool {
    MODEL_MANIFEST.iter().all(|spec| {
        std::fs::metadata(dir.join(spec.name))
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false)
    })
}

/// 统计已安装模型的 7 文件总字节数；未安装完整时返回 `0`。
pub fn installed_model_bytes(dir: &Path) -> u64 {
    if !is_model_installed(dir) {
        return 0;
    }
    MODEL_MANIFEST.iter().fold(0u64, |acc, spec| {
        let len = std::fs::metadata(dir.join(spec.name))
            .map(|m| m.len())
            .unwrap_or(0);
        acc.saturating_add(len)
    })
}

/// 进程级缓存检测本机是否存在可用的 `node` 运行时（Windows 强制 `CREATE_NO_WINDOW`，绝不闪黑窗）。
pub fn has_node_runtime() -> bool {
    *HAS_NODE_RUNTIME.get_or_init(detect_node_runtime)
}

fn detect_node_runtime() -> bool {
    let mut cmd = Command::new("node");
    cmd.arg("-v")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// 对上游 Bergamot worker 脚本应用 Windows 本地 `file://` URL 兼容补丁（完全幂等）。
///
/// 上游 `@browsermt/bergamot-translator@0.4.9` 在 Windows Node `worker_threads` 下直接读取 `url.pathname`
/// 与手写 `` new URL(`file://${__filename}`) `` 会导致盘符被拼成 `C:\C:\...`，替换为 Node 官方
/// `fileURLToPath` / `pathToFileURL` 即可修复。
pub fn patch_bergamot_windows_compat(filename: &str, content: &str) -> String {
    if !matches!(
        filename,
        "translator-worker.js" | "bergamot-translator-worker.js"
    ) {
        return content.to_string();
    }
    let mut patched = content.to_string();
    if patched.contains(WINDOWS_FILE_READ_NEEDLE) {
        patched = patched.replace(WINDOWS_FILE_READ_NEEDLE, WINDOWS_FILE_READ_PATCH);
    }
    if patched.contains(WINDOWS_LOCATION_NEEDLE) {
        patched = patched.replace(WINDOWS_LOCATION_NEEDLE, WINDOWS_LOCATION_PATCH);
    }
    patched
}

/// 查询当前离线翻译模型状态。
pub fn current_status(custom_dir: &str) -> OfflineModelStatus {
    let writable_dir = writable_model_dir(custom_dir);
    let resolved_dir = resolve_model_dir(custom_dir);

    let last_error = {
        let st = download_state().lock().unwrap_or_else(|e| e.into_inner());
        if DOWNLOAD_IN_PROGRESS.load(Ordering::Acquire) {
            return OfflineModelStatus::Downloading {
                done_files: st.done_files,
                total_files: st.total_files,
                current_file: st.current_file.clone(),
                downloaded_bytes: st.downloaded_bytes,
            };
        }
        st.last_error
            .as_ref()
            .filter(|(dir, _)| dir == &writable_dir || dir == &resolved_dir)
            .map(|(_, msg)| msg.clone())
    };

    if is_model_installed(&resolved_dir) {
        return OfflineModelStatus::Ready {
            total_bytes: installed_model_bytes(&resolved_dir),
            dir: resolved_dir,
            runtime_available: has_node_runtime(),
        };
    }

    if let Some(err) = last_error {
        OfflineModelStatus::Error(err)
    } else {
        OfflineModelStatus::NotInstalled
    }
}

/// 发出取消信号，安全中止进行中的离线模型下载并清理 `.part` 临时文件。
pub fn cancel_download() {
    DOWNLOAD_CANCELLED.store(true, Ordering::Release);
}

/// 在后台线程按清单原子下载缺失的离线模型与 WASM 运行时文件；若已有下载进行中返回 `false`。
pub fn start_download(custom_dir: &str, wake_ui: impl Fn() + Send + Sync + 'static) -> bool {
    if DOWNLOAD_IN_PROGRESS
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }

    DOWNLOAD_CANCELLED.store(false, Ordering::Release);
    let target_dir = writable_model_dir(custom_dir);

    {
        let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
        st.done_files = 0;
        st.total_files = MODEL_MANIFEST.len();
        st.current_file.clear();
        st.downloaded_bytes = 0;
        st.last_error = None;
    }
    wake_ui();

    let spawn_res = std::thread::Builder::new()
        .name("pawkit-offline-dl".into())
        .spawn(move || {
            struct DownloadGuard;
            impl Drop for DownloadGuard {
                fn drop(&mut self) {
                    DOWNLOAD_IN_PROGRESS.store(false, Ordering::Release);
                }
            }
            let _guard = DownloadGuard;

            let outcome = run_download_all(&target_dir, &wake_ui);
            match outcome {
                DownloadOutcome::Completed => {
                    let _ = ensure_bridge_and_patches(&target_dir);
                    let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
                    st.done_files = MODEL_MANIFEST.len();
                    st.current_file.clear();
                    st.last_error = None;
                }
                DownloadOutcome::Cancelled => {
                    let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
                    st.current_file.clear();
                    st.last_error = None;
                }
                DownloadOutcome::Failed(err) => {
                    let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
                    st.current_file.clear();
                    st.last_error = Some((target_dir.clone(), err));
                }
            }
            DOWNLOAD_IN_PROGRESS.store(false, Ordering::Release);
            wake_ui();
        });

    if spawn_res.is_err() {
        DOWNLOAD_IN_PROGRESS.store(false, Ordering::Release);
        return false;
    }
    true
}

enum DownloadOutcome {
    Completed,
    Cancelled,
    Failed(String),
}

fn run_download_all(target_dir: &Path, wake_ui: &dyn Fn()) -> DownloadOutcome {
    if let Err(err) = std::fs::create_dir_all(target_dir) {
        return DownloadOutcome::Failed(format!("创建模型目录失败: {err}"));
    }

    let agents = build_cdn_http_agents();
    let mut done_files = 0usize;
    let mut completed_bytes = 0u64;

    for spec in MODEL_MANIFEST {
        if DOWNLOAD_CANCELLED.load(Ordering::Acquire) {
            return DownloadOutcome::Cancelled;
        }

        let final_path = target_dir.join(spec.name);
        if let Ok(meta) = std::fs::metadata(&final_path) {
            if meta.is_file() && meta.len() > 0 {
                if let Err(err) = patch_js_file_in_place_if_needed(spec.name, &final_path) {
                    return DownloadOutcome::Failed(err);
                }
                done_files += 1;
                completed_bytes = completed_bytes.saturating_add(meta.len());
                update_download_progress(done_files, spec.name, completed_bytes);
                wake_ui();
                continue;
            }
        }

        update_download_progress(done_files, spec.name, completed_bytes);
        wake_ui();

        let part_path = target_dir.join(format!("{}.part", spec.name));
        let _ = std::fs::remove_file(&part_path);

        match download_single_asset(spec, &part_path, &agents, completed_bytes, done_files, wake_ui)
        {
            AssetDownloadResult::Ok(file_bytes) => {
                if let Err(err) = patch_js_file_in_place_if_needed(spec.name, &part_path) {
                    let _ = std::fs::remove_file(&part_path);
                    return DownloadOutcome::Failed(err);
                }
                if let Err(err) = rename_replace(&part_path, &final_path) {
                    let _ = std::fs::remove_file(&part_path);
                    return DownloadOutcome::Failed(format!("写入 {} 失败: {err}", spec.name));
                }
                let actual_len = std::fs::metadata(&final_path)
                    .map(|m| m.len())
                    .unwrap_or(file_bytes);
                done_files += 1;
                completed_bytes = completed_bytes.saturating_add(actual_len);
                update_download_progress(done_files, spec.name, completed_bytes);
                wake_ui();
            }
            AssetDownloadResult::Cancelled => {
                let _ = std::fs::remove_file(&part_path);
                return DownloadOutcome::Cancelled;
            }
            AssetDownloadResult::Failed(err) => {
                let _ = std::fs::remove_file(&part_path);
                return DownloadOutcome::Failed(format!("下载 {} 失败: {err}", spec.name));
            }
        }
    }

    DownloadOutcome::Completed
}

fn update_download_progress(done_files: usize, current_file: &str, downloaded_bytes: u64) {
    let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
    st.done_files = done_files;
    st.total_files = MODEL_MANIFEST.len();
    st.current_file.clear();
    st.current_file.push_str(current_file);
    st.downloaded_bytes = downloaded_bytes;
}

enum AssetDownloadResult {
    Ok(u64),
    Cancelled,
    Failed(String),
}

fn download_single_asset(
    spec: &ModelAssetSpec,
    part_path: &Path,
    agents: &[ureq::Agent],
    base_bytes: u64,
    done_files: usize,
    wake_ui: &dyn Fn(),
) -> AssetDownloadResult {
    let mut last_err = String::from("无可用下载地址");

    for &url in spec.urls {
        for agent in agents {
            if DOWNLOAD_CANCELLED.load(Ordering::Acquire) {
                return AssetDownloadResult::Cancelled;
            }
            let _ = std::fs::remove_file(part_path);

            let resp = match agent
                .get(url)
                .set("Accept", "*/*")
                .set("User-Agent", "Pawkit/0.2")
                .call()
            {
                Ok(r) => r,
                Err(err) => {
                    last_err = format!("{err}");
                    continue;
                }
            };

            if let Some(cl) = resp
                .header("Content-Length")
                .and_then(|v| v.trim().parse::<u64>().ok())
            {
                if cl > MAX_MODEL_FILE_BYTES {
                    last_err = format!(
                        "远端文件体积超出安全上限 ({cl} > {MAX_MODEL_FILE_BYTES} 字节)"
                    );
                    continue;
                }
            }

            let mut out = match std::fs::File::create(part_path) {
                Ok(f) => f,
                Err(err) => return AssetDownloadResult::Failed(format!("创建临时文件失败: {err}")),
            };

            let mut reader = resp.into_reader();
            let mut buf = [0u8; 32 * 1024];
            let mut written = 0u64;
            let mut last_notify_bytes = 0u64;
            let mut last_notify_at = Instant::now();
            let mut stream_err: Option<String> = None;

            loop {
                if DOWNLOAD_CANCELLED.load(Ordering::Acquire) {
                    drop(out);
                    return AssetDownloadResult::Cancelled;
                }
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        written = written.saturating_add(n as u64);
                        if written > MAX_MODEL_FILE_BYTES {
                            stream_err = Some(format!(
                                "文件流超出 64 MiB 安全上限 ({written} 字节)"
                            ));
                            break;
                        }
                        if let Err(err) = out.write_all(&buf[..n]) {
                            drop(out);
                            return AssetDownloadResult::Failed(format!("写入磁盘失败: {err}"));
                        }
                        if written.saturating_sub(last_notify_bytes) >= 256 * 1024
                            || last_notify_at.elapsed() >= Duration::from_millis(150)
                        {
                            last_notify_bytes = written;
                            last_notify_at = Instant::now();
                            update_download_progress(
                                done_files,
                                spec.name,
                                base_bytes.saturating_add(written),
                            );
                            wake_ui();
                        }
                    }
                    Err(err) => {
                        stream_err = Some(format!("读取网络流中断: {err}"));
                        break;
                    }
                }
            }

            if let Some(err) = stream_err {
                drop(out);
                last_err = err;
                continue;
            }
            if written == 0 {
                drop(out);
                last_err = "远端返回空文件".into();
                continue;
            }
            if let Err(err) = out.sync_all() {
                drop(out);
                return AssetDownloadResult::Failed(format!("刷盘失败: {err}"));
            }
            return AssetDownloadResult::Ok(written);
        }
    }

    AssetDownloadResult::Failed(last_err)
}

fn build_cdn_http_agents() -> Vec<ureq::Agent> {
    let direct = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .https_only(true)
        .redirects(DOWNLOAD_MAX_REDIRECTS)
        .timeout_connect(DOWNLOAD_CONNECT_TIMEOUT)
        .timeout_read(DOWNLOAD_READ_TIMEOUT)
        .timeout_write(DOWNLOAD_WRITE_TIMEOUT)
        .build();

    let proxy = system_proxy_url()
        .and_then(|u| ureq::Proxy::new(&u).ok())
        .map(|p| {
            ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .https_only(true)
                .redirects(DOWNLOAD_MAX_REDIRECTS)
                .timeout_connect(DOWNLOAD_CONNECT_TIMEOUT)
                .timeout_read(DOWNLOAD_READ_TIMEOUT)
                .timeout_write(DOWNLOAD_WRITE_TIMEOUT)
                .proxy(p)
                .build()
        });

    match proxy {
        Some(p) => vec![p, direct],
        None => vec![direct],
    }
}

fn patch_js_file_in_place_if_needed(filename: &str, path: &Path) -> Result<(), String> {
    if !matches!(
        filename,
        "translator-worker.js" | "bergamot-translator-worker.js"
    ) {
        return Ok(());
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 {filename} 失败: {e}"))?;
    let patched = patch_bergamot_windows_compat(filename, &raw);
    if patched != raw {
        atomic_write(path, patched.as_bytes())
            .map_err(|e| format!("修补 {filename} Windows 路径兼容失败: {e}"))?;
    }
    Ok(())
}

fn rename_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                use windows::core::PCWSTR;
                use windows::Win32::Storage::FileSystem::{
                    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
                };
                let wide_src: Vec<u16> = src.as_os_str().encode_wide().chain(Some(0)).collect();
                let wide_dst: Vec<u16> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
                let ok = unsafe {
                    MoveFileExW(
                        PCWSTR(wide_src.as_ptr()),
                        PCWSTR(wide_dst.as_ptr()),
                        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                    )
                };
                if ok.is_ok() {
                    return Ok(());
                }
            }
            Err(err)
        }
    }
}

/// 清理本地离线模型缓存：先销毁常驻工作进程释放文件句柄，再仅删除清单内的模型文件与桥接脚本，并重置状态。
pub fn clear_model_cache(custom_dir: &str) -> Result<(), String> {
    if DOWNLOAD_IN_PROGRESS.load(Ordering::Acquire) {
        cancel_download();
        let wait_until = Instant::now() + Duration::from_millis(800);
        while DOWNLOAD_IN_PROGRESS.load(Ordering::Acquire) && Instant::now() < wait_until {
            std::thread::sleep(Duration::from_millis(25));
        }
        if DOWNLOAD_IN_PROGRESS.load(Ordering::Acquire) {
            return Err("模型正在下载中，已发出取消信号，请稍后再清理缓存".into());
        }
    }

    unload_worker();

    let dir = writable_model_dir(custom_dir);
    let mut first_err: Option<String> = None;
    let mut remove_known = |path: PathBuf| {
        if let Err(err) = std::fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound && first_err.is_none() {
                first_err = Some(format!("删除 {} 失败: {err}", path.display()));
            }
        }
    };

    for spec in MODEL_MANIFEST {
        remove_known(dir.join(spec.name));
        remove_known(dir.join(format!("{}.part", spec.name)));
    }
    remove_known(dir.join(BRIDGE_SCRIPT_NAME));
    remove_known(dir.join(format!("{BRIDGE_SCRIPT_NAME}.part")));

    // 仅当目录为空时移除空文件夹，绝不误删用户目录内其他文件。
    let _ = std::fs::remove_dir(&dir);

    {
        let mut st = download_state().lock().unwrap_or_else(|e| e.into_inner());
        if st.last_error.as_ref().is_some_and(|(p, _)| p == &dir) {
            st.last_error = None;
        }
    }

    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// 懒启动持久化 Bergamot Node.js Bridge + 60 秒空闲自动释放
// ---------------------------------------------------------------------------

const BRIDGE_SCRIPT_SOURCE: &str = r#"'use strict';

const fs = require('node:fs');
const path = require('node:path');
const readline = require('node:readline');
const workerThreads = require('node:worker_threads');

const { Worker, isMarkedAsUntransferable } = workerThreads;

// Keep stdout strictly reserved for NDJSON protocol frames.
const writeStdout = process.stdout.write.bind(process.stdout);
console.log = (...args) => {
  try {
    process.stderr.write(args.map(String).join(' ') + '\n');
  } catch (_) {}
};

const modelDir = process.argv[2] ? path.resolve(process.argv[2]) : __dirname;

let worker = null;
let readyPromise = null;
let nextWorkerMsgId = 0;
const pending = new Map();

function sendFrame(obj) {
  writeStdout(JSON.stringify(obj) + '\n');
}

function readModelBuffer(fileName) {
  const bytes = fs.readFileSync(path.join(modelDir, fileName));
  const backing = bytes.buffer;
  if (
    backing instanceof ArrayBuffer &&
    bytes.byteOffset === 0 &&
    bytes.byteLength === backing.byteLength &&
    typeof isMarkedAsUntransferable === 'function' &&
    !isMarkedAsUntransferable(backing)
  ) {
    return backing;
  }
  return Uint8Array.from(bytes).buffer;
}

function resetWorker(reason) {
  const old = worker;
  worker = null;
  readyPromise = null;
  if (old) {
    try {
      void old.terminate();
    } catch (_) {}
  }
  const err = reason instanceof Error ? reason : new Error(String(reason || 'Worker terminated'));
  for (const [, entry] of pending) {
    clearTimeout(entry.timer);
    entry.reject(err);
  }
  pending.clear();
}

function sendWorkerMessage(name, args, transferList, timeoutMs) {
  return new Promise((resolve, reject) => {
    if (!worker) {
      reject(new Error('Bergamot worker not initialized'));
      return;
    }
    const id = ++nextWorkerMsgId;
    const timer = setTimeout(() => {
      if (pending.has(id)) {
        pending.delete(id);
        reject(new Error(`Bergamot worker timeout: ${name}`));
      }
    }, timeoutMs);

    pending.set(id, {
      timer,
      resolve: (val) => {
        clearTimeout(timer);
        resolve(val);
      },
      reject: (err) => {
        clearTimeout(timer);
        reject(err);
      },
    });

    try {
      worker.postMessage({ id, name, args }, transferList || []);
    } catch (err) {
      clearTimeout(timer);
      pending.delete(id);
      reject(err);
    }
  });
}

async function initWorker() {
  const workerScript = path.join(modelDir, 'translator-worker.js');
  const w = new Worker(workerScript, { stdout: true, stderr: true });
  worker = w;

  if (w.stdout) {
    w.stdout.on('data', () => {});
  }
  if (w.stderr) {
    w.stderr.on('data', () => {});
  }

  w.on('message', (msg) => {
    if (worker !== w || !msg || typeof msg.id !== 'number') return;
    const entry = pending.get(msg.id);
    if (!entry) return;
    pending.delete(msg.id);
    if (msg.error) {
      const emsg =
        (msg.error && typeof msg.error === 'object' && msg.error.message) ||
        String(msg.error);
      entry.reject(new Error(emsg || 'Bergamot worker error'));
    } else {
      entry.resolve(msg.result);
    }
  });

  w.on('error', (err) => {
    if (worker === w) resetWorker(err);
  });

  w.on('exit', (code) => {
    if (worker === w) resetWorker(new Error(`Bergamot worker exited (${code})`));
  });

  await sendWorkerMessage('initialize', [{ cacheSize: 0 }], [], 20000);

  const model = readModelBuffer('model.enzh.intgemm.alphas.bin');
  const shortlist = readModelBuffer('lex.50.50.enzh.s2t.bin');
  const vocabs = ['srcvocab.enzh.spm', 'trgvocab.enzh.spm'].map(readModelBuffer);

  await sendWorkerMessage(
    'loadTranslationModel',
    [
      { from: 'en', to: 'zh' },
      { model, shortlist, vocabs },
    ],
    [model, shortlist, ...vocabs],
    20000
  );
}

function ensureReady() {
  if (!readyPromise) {
    readyPromise = initWorker().catch((err) => {
      resetWorker(err);
      throw err;
    });
  }
  return readyPromise;
}

async function translateTexts(texts) {
  if (!Array.isArray(texts) || texts.length === 0) {
    return [];
  }
  await ensureReady();

  const output = new Array(texts.length).fill('');
  const nonEmptyIndices = [];
  const batchPayload = [];

  for (let i = 0; i < texts.length; i++) {
    const raw = typeof texts[i] === 'string' ? texts[i] : '';
    if (raw.trim().length === 0) {
      output[i] = raw;
    } else {
      nonEmptyIndices.push(i);
      batchPayload.push({ text: raw, html: false });
    }
  }

  if (batchPayload.length === 0) {
    return output;
  }

  const res = await sendWorkerMessage(
    'translate',
    [{ models: [{ from: 'en', to: 'zh' }], texts: batchPayload }],
    [],
    18000
  );

  if (Array.isArray(res) && res.length === nonEmptyIndices.length) {
    for (let j = 0; j < nonEmptyIndices.length; j++) {
      const idx = nonEmptyIndices[j];
      const translated =
        res[j] && res[j].target && typeof res[j].target.text === 'string'
          ? res[j].target.text
          : '';
      output[idx] = translated || texts[idx];
    }
    return output;
  }

  for (let j = 0; j < nonEmptyIndices.length; j++) {
    const idx = nonEmptyIndices[j];
    const single = await sendWorkerMessage(
      'translate',
      [{ models: [{ from: 'en', to: 'zh' }], texts: [{ text: texts[idx], html: false }] }],
      [],
      15000
    );
    const translated =
      single && single[0] && single[0].target && typeof single[0].target.text === 'string'
        ? single[0].target.text
        : '';
    output[idx] = translated || texts[idx];
  }
  return output;
}

let queue = Promise.resolve();

function handleLine(line) {
  const trimmed = line.trim();
  if (!trimmed) return;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch (err) {
    sendFrame({ id: 0, ok: false, error: `Invalid JSON request: ${err.message}` });
    return;
  }
  const id = typeof req.id === 'number' ? req.id : 0;
  queue = queue.then(async () => {
    try {
      const translations = await translateTexts(Array.isArray(req.texts) ? req.texts : []);
      sendFrame({ id, ok: true, translations });
    } catch (err) {
      sendFrame({
        id,
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  });
}

const rl = readline.createInterface({
  input: process.stdin,
  crlfDelay: Infinity,
});

rl.on('line', handleLine);
rl.on('close', () => {
  resetWorker('stdin closed');
  process.exit(0);
});
"#;

#[derive(Serialize)]
struct BridgeRequest<'a> {
    id: u64,
    texts: &'a [String],
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct BridgeResponse {
    id: u64,
    ok: bool,
    #[serde(default)]
    translations: Vec<String>,
    #[serde(default)]
    error: Option<String>,
}

/// 解析桥接进程输出的单行 NDJSON 响应：
/// - 空白行、非协议噪声行或旧请求 id 返回 `Ok(None)`；
/// - `ok == true` 且译文数量匹配返回 `Ok(Some(translations))`；
/// - `ok == false` 或段落数不匹配返回 `Err(...)`。
pub fn parse_bridge_response_line(
    line: &str,
    expected_id: u64,
    expected_len: usize,
) -> Result<Option<Vec<String>>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let Ok(resp) = serde_json::from_str::<BridgeResponse>(trimmed) else {
        return Ok(None);
    };
    if resp.id != expected_id {
        return Ok(None);
    }
    if !resp.ok {
        let msg = resp
            .error
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "离线翻译引擎返回未知错误".to_string());
        return Err(msg);
    }
    if resp.translations.len() != expected_len {
        return Err(format!(
            "离线翻译返回段落数量不匹配: 期望 {expected_len}, 实际 {}",
            resp.translations.len()
        ));
    }
    Ok(Some(resp.translations))
}

fn ensure_bridge_and_patches(model_dir: &Path) -> Result<PathBuf, String> {
    for name in ["translator-worker.js", "bergamot-translator-worker.js"] {
        let p = model_dir.join(name);
        if p.is_file() {
            patch_js_file_in_place_if_needed(name, &p)?;
        }
    }

    let preferred = model_dir.join(BRIDGE_SCRIPT_NAME);
    if std::fs::read_to_string(&preferred)
        .ok()
        .is_some_and(|existing| existing == BRIDGE_SCRIPT_SOURCE)
    {
        return Ok(preferred);
    }
    if atomic_write(&preferred, BRIDGE_SCRIPT_SOURCE.as_bytes()).is_ok() {
        return Ok(preferred);
    }

    // 便携只读目录回退：桥接脚本落于可写模型根目录或临时目录，运行时通过 argv[2] 指向只读模型目录。
    let fallback_models = default_models_root().join(BRIDGE_SCRIPT_NAME);
    if std::fs::read_to_string(&fallback_models)
        .ok()
        .is_some_and(|existing| existing == BRIDGE_SCRIPT_SOURCE)
        || atomic_write(&fallback_models, BRIDGE_SCRIPT_SOURCE.as_bytes()).is_ok()
    {
        return Ok(fallback_models);
    }

    let fallback_tmp = std::env::temp_dir().join(BRIDGE_SCRIPT_NAME);
    atomic_write(&fallback_tmp, BRIDGE_SCRIPT_SOURCE.as_bytes())
        .map_err(|e| format!("写出离线翻译桥接脚本失败: {e}"))?;
    Ok(fallback_tmp)
}

#[derive(Default)]
struct WorkerManager {
    worker: Option<ActiveWorker>,
    watchdog_running: bool,
}

struct ActiveWorker {
    model_dir: PathBuf,
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout_rx: mpsc::Receiver<String>,
    next_id: u64,
    last_used: Instant,
}

impl Drop for ActiveWorker {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl ActiveWorker {
    fn spawn(model_dir: &Path, bridge_path: &Path) -> Result<Self, String> {
        let mut cmd = Command::new("node");
        cmd.arg(bridge_path)
            .arg(model_dir)
            .current_dir(model_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动本地离线翻译进程失败: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "离线翻译进程 stdin 管道不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "离线翻译进程 stdout 管道不可用".to_string())?;

        let (tx, rx) = mpsc::channel::<String>();
        let reader_spawn = std::thread::Builder::new()
            .name("pawkit-bergamot-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if tx.send(line.clone()).is_err() {
                                break;
                            }
                        }
                    }
                }
            });

        if let Err(err) = reader_spawn {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("启动离线翻译读取线程失败: {err}"));
        }

        Ok(Self {
            model_dir: model_dir.to_path_buf(),
            child,
            stdin: Some(BufWriter::new(stdin)),
            stdout_rx: rx,
            next_id: 1,
            last_used: Instant::now(),
        })
    }

    fn has_exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)) | Err(_))
    }

    fn request_translate(
        &mut self,
        sources: &[String],
        timeout: Duration,
    ) -> Result<Vec<String>, String> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);

        let req = BridgeRequest { id, texts: sources };
        let mut payload =
            serde_json::to_string(&req).map_err(|e| format!("序列化离线翻译请求失败: {e}"))?;
        payload.push('\n');

        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| "离线翻译进程 stdin 已关闭".to_string())?;
        stdin
            .write_all(payload.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("发送离线翻译请求失败: {e}"))?;

        let deadline = Instant::now() + timeout;
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err("离线翻译引擎响应超时（>20s）".into());
            };
            match self.stdout_rx.recv_timeout(remaining) {
                Ok(line) => {
                    if let Some(translations) =
                        parse_bridge_response_line(&line, id, sources.len())?
                    {
                        return Ok(translations);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err("离线翻译引擎响应超时（>20s）".into());
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("离线翻译工作进程意外退出".into());
                }
            }
        }
    }
}

fn ensure_watchdog_locked(mgr: &mut WorkerManager) {
    if mgr.watchdog_running {
        return;
    }
    if std::thread::Builder::new()
        .name("pawkit-bergamot-idle".into())
        .spawn(idle_watchdog_loop)
        .is_ok()
    {
        mgr.watchdog_running = true;
    }
}

fn idle_watchdog_loop() {
    loop {
        std::thread::sleep(WATCHDOG_POLL_INTERVAL);
        let mut mgr = match worker_manager().try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => {
                // 翻译请求执行中，跳过本轮空闲检查。
                continue;
            }
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        };

        let should_release = match mgr.worker.as_ref() {
            None => {
                mgr.watchdog_running = false;
                return;
            }
            Some(w) => w.last_used.elapsed() >= IDLE_TIMEOUT,
        };

        if should_release {
            let _ = mgr.worker.take();
            mgr.watchdog_running = false;
            return;
        }
    }
}

/// 立即销毁并回收当前常驻的离线翻译工作进程（释放 100% 进程 RAM）。
pub fn unload_worker() {
    let mut mgr = worker_manager().lock().unwrap_or_else(|e| e.into_inner());
    let _ = mgr.worker.take();
}

/// 使用本地 Bergamot En->Zh 离线模型批量翻译英文段落，输出与 `sources` 等长。
pub fn translate_en_to_zh(sources: &[String], custom_dir: &str) -> Result<Vec<String>, String> {
    if sources.is_empty() {
        return Ok(Vec::new());
    }

    let model_dir = resolve_model_dir(custom_dir);
    if !is_model_installed(&model_dir) {
        return Err("本地离线翻译模型尚未安装完成".into());
    }
    if !has_node_runtime() {
        return Err("未检测到本机 Node.js 运行时，无法启动 Bergamot 离线翻译引擎".into());
    }
    let bridge_path = ensure_bridge_and_patches(&model_dir)?;

    let mut mgr = worker_manager().lock().unwrap_or_else(|e| e.into_inner());
    let need_spawn = match mgr.worker.as_mut() {
        None => true,
        Some(w) => w.model_dir != model_dir || w.has_exited(),
    };
    if need_spawn {
        let _ = mgr.worker.take();
        let spawned = ActiveWorker::spawn(&model_dir, &bridge_path)?;
        mgr.worker = Some(spawned);
        ensure_watchdog_locked(&mut mgr);
    }

    let result = {
        let worker = mgr
            .worker
            .as_mut()
            .ok_or_else(|| "离线翻译工作进程初始化失败".to_string())?;
        worker.last_used = Instant::now();
        let res = worker.request_translate(sources, WORKER_REQUEST_TIMEOUT);
        if res.is_ok() {
            worker.last_used = Instant::now();
        }
        res
    };

    if result.is_err() {
        let _ = mgr.worker.take();
    }
    result
}

fn is_cjk_or_east_asian_script(c: char) -> bool {
    let u = c as u32;
    (0x4E00..=0x9FFF).contains(&u)
        || (0x3400..=0x4DBF).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0x3040..=0x30FF).contains(&u)
        || (0xAC00..=0xD7AF).contains(&u)
}

/// 启发式判断文本列表是否适合交由本地 En->Zh 模型翻译：
/// 包含 ASCII 拉丁字母，且不以中日韩文字为主（避免把中文原句或日韩文误喂给英译中模型）。
pub fn looks_english_suitable_for_enzh(sources: &[String]) -> bool {
    let mut non_ws = 0usize;
    let mut ascii_latin = 0usize;
    let mut east_asian = 0usize;

    for s in sources {
        for c in s.chars() {
            if c.is_whitespace() {
                continue;
            }
            non_ws += 1;
            if c.is_ascii_alphabetic() {
                ascii_latin += 1;
            } else if is_cjk_or_east_asian_script(c) {
                east_asian += 1;
            }
        }
    }

    ascii_latin > 0 && non_ws > 0 && east_asian * 2 <= non_ws && ascii_latin >= east_asian
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::atomic::AtomicU64;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn make_temp_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-offline-tr-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn populate_fake_model(dir: &Path) -> u64 {
        std::fs::create_dir_all(dir).expect("create model dir");
        let mut total = 0u64;
        for (idx, spec) in MODEL_MANIFEST.iter().enumerate() {
            let content = format!("fake-asset-{idx}-{}", spec.name);
            let path = dir.join(spec.name);
            std::fs::write(&path, content.as_bytes()).expect("write fake model file");
            total += content.len() as u64;
        }
        total
    }

    #[test]
    fn manifest_has_all_seven_verified_upstream_urls() {
        assert_eq!(MODEL_MANIFEST.len(), 7);
        let mut names = HashSet::new();
        for spec in MODEL_MANIFEST {
            assert!(names.insert(spec.name), "duplicate filename {}", spec.name);
            assert!(!spec.urls.is_empty());
            for &u in spec.urls {
                assert!(u.starts_with("https://"), "non-https url: {u}");
            }
        }

        // 前 3 个 WASM 运行时必须具备 jsDelivr 主源 + unpkg 备源
        for wasm_name in [
            "translator-worker.js",
            "bergamot-translator-worker.js",
            "bergamot-translator-worker.wasm",
        ] {
            let spec = MODEL_MANIFEST
                .iter()
                .find(|s| s.name == wasm_name)
                .expect("wasm spec present");
            assert_eq!(spec.urls.len(), 2);
            assert_eq!(
                spec.urls[0],
                format!("https://cdn.jsdelivr.net/npm/@browsermt/bergamot-translator@0.4.9/worker/{wasm_name}")
            );
            assert_eq!(
                spec.urls[1],
                format!("https://unpkg.com/@browsermt/bergamot-translator@0.4.9/worker/{wasm_name}")
            );
        }

        // 后 4 个 En->Zh 模型文件必须精确对齐 Mozilla Firefox Translations CDN
        let expected_mozilla = [
            (
                "model.enzh.intgemm.alphas.bin",
                "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/a7ff7d5e-e67e-406c-a34b-a7edea35b10e.bin",
            ),
            (
                "lex.50.50.enzh.s2t.bin",
                "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/da8fccc0-31df-4665-9703-96d36606e019.bin",
            ),
            (
                "srcvocab.enzh.spm",
                "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/ea98c52c-58dc-45d5-af23-38f2b029d020.spm",
            ),
            (
                "trgvocab.enzh.spm",
                "https://firefox-settings-attachments.cdn.mozilla.net/main-workspace/translations-models/bddbda68-d4d2-4317-a0a1-119caa47525e.spm",
            ),
        ];
        for (name, url) in expected_mozilla {
            let spec = MODEL_MANIFEST
                .iter()
                .find(|s| s.name == name)
                .expect("model spec present");
            assert_eq!(spec.urls, &[url]);
        }
    }

    #[test]
    fn path_resolution_handles_custom_portable_and_default_roots() {
        let root = make_temp_dir("paths");
        let default_root = root.join("local-models");
        let exe_dir = root.join("app-bin");
        let portable_dir = exe_dir.join("models").join(MODEL_SUBDIR);
        std::fs::create_dir_all(&exe_dir).unwrap();

        // 1. 自定义路径自动追加 MODEL_SUBDIR，已包含时不重复追加
        let custom_base = root.join("my-models");
        assert_eq!(
            resolve_model_dir_with(
                custom_base.to_str().unwrap(),
                Some(&exe_dir),
                &default_root
            ),
            custom_base.join(MODEL_SUBDIR)
        );
        let custom_direct = custom_base.join(MODEL_SUBDIR);
        assert_eq!(
            resolve_model_dir_with(
                &format!("{}/", custom_direct.display()),
                Some(&exe_dir),
                &default_root
            ),
            custom_direct
        );

        // 2. 便携目录不完整（仅部分文件）时，不得误用便携目录，回退默认用户可写目录
        std::fs::create_dir_all(&portable_dir).unwrap();
        std::fs::write(portable_dir.join("translator-worker.js"), b"partial").unwrap();
        assert_eq!(
            resolve_model_dir_with("", Some(&exe_dir), &default_root),
            default_root.join(MODEL_SUBDIR)
        );

        // 3. 便携目录 7 文件齐全时，resolve_model_dir 优先命中便携目录，但 writable_model_dir 仍指向用户可写目录
        populate_fake_model(&portable_dir);
        assert_eq!(
            resolve_model_dir_with("", Some(&exe_dir), &default_root),
            portable_dir
        );
        assert_eq!(
            writable_model_dir_with("", &default_root),
            default_root.join(MODEL_SUBDIR)
        );

        // 4. 默认根目录在提供 LOCALAPPDATA 时优先使用 <LOCALAPPDATA>/Pawkit/models
        let fake_local = root.join("LocalAppData");
        let fake_roaming = root.join("RoamingPawkit");
        assert_eq!(
            resolve_default_models_root_from(Some(&fake_local), &fake_roaming),
            fake_local.join("Pawkit").join("models")
        );
        assert_eq!(
            resolve_default_models_root_from(None, &fake_roaming),
            fake_roaming.join("models")
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_compat_patch_is_exact_and_idempotent() {
        let sample = r#"
        async function loadWasm(url) {
            const buffer = await readFile(url.pathname);
            return buffer;
        }
        function scriptLocation() {
            return new URL(`file://${__filename}`);
        }
        "#;

        let once = patch_bergamot_windows_compat("translator-worker.js", sample);
        assert!(!once.contains(WINDOWS_FILE_READ_NEEDLE));
        assert!(!once.contains(WINDOWS_LOCATION_NEEDLE));
        assert!(once.contains("fileURLToPath(url)"));
        assert!(once.contains("pathToFileURL(__filename)"));
        assert!(once.contains("require(/* webpackIgnore: true */ 'node:url')"));

        // 二次调用完全幂等
        let twice = patch_bergamot_windows_compat("translator-worker.js", &once);
        assert_eq!(once, twice);

        // bergamot-translator-worker.js 同样受支持
        let worker_once = patch_bergamot_windows_compat("bergamot-translator-worker.js", sample);
        assert_eq!(worker_once, once);

        // 非 JS 文件原样透传不改动
        let binary_passthrough =
            patch_bergamot_windows_compat("bergamot-translator-worker.wasm", sample);
        assert_eq!(binary_passthrough, sample);
    }

    #[test]
    fn english_suitability_heuristic_filters_cjk_and_keeps_english() {
        assert!(looks_english_suitable_for_enzh(&[
            "Hello world, welcome to Pawkit!".into()
        ]));
        assert!(looks_english_suitable_for_enzh(&[
            "Configure API endpoint for 小兜".into()
        ]));
        assert!(looks_english_suitable_for_enzh(&["OK".into()]));

        assert!(!looks_english_suitable_for_enzh(&[]));
        assert!(!looks_english_suitable_for_enzh(&["   ".into()]));
        assert!(!looks_english_suitable_for_enzh(&["123456 !@#".into()]));
        assert!(!looks_english_suitable_for_enzh(&["你好世界".into()]));
        assert!(!looks_english_suitable_for_enzh(&[
            "请在设置中配置 API Key 并重试".into()
        ]));
        assert!(!looks_english_suitable_for_enzh(&[
            "你好，世界！(OK)".into()
        ]));
        assert!(!looks_english_suitable_for_enzh(&[
            "React コンポーネントの設定".into()
        ]));
    }

    #[test]
    fn ndjson_bridge_response_parser_handles_ok_error_mismatch_and_noise() {
        // 正常响应
        let ok = parse_bridge_response_line(
            r#"{"id":7,"ok":true,"translations":["你好","世界"]}"#,
            7,
            2,
        )
        .expect("parse ok");
        assert_eq!(ok, Some(vec!["你好".to_string(), "世界".to_string()]));

        // 非匹配 id 与空白/非 JSON 噪声行应静默忽略
        assert_eq!(
            parse_bridge_response_line(
                r#"{"id":6,"ok":true,"translations":["旧响应"]}"#,
                7,
                1
            )
            .unwrap(),
            None
        );
        assert_eq!(parse_bridge_response_line("   \n", 7, 1).unwrap(), None);
        assert_eq!(
            parse_bridge_response_line("[bergamot debug log]", 7, 1).unwrap(),
            None
        );

        // ok=false 透传错误
        let err = parse_bridge_response_line(
            r#"{"id":7,"ok":false,"error":"WASM OOM"}"#,
            7,
            1,
        )
        .expect_err("must surface worker error");
        assert!(err.contains("WASM OOM"));

        // 长度不匹配返回错误
        let len_err = parse_bridge_response_line(
            r#"{"id":7,"ok":true,"translations":["仅一段"]}"#,
            7,
            2,
        )
        .expect_err("must reject mismatched len");
        assert!(len_err.contains("不匹配"));
    }

    #[test]
    fn is_model_installed_bytes_and_clear_cache_work_safely_in_tempdir() {
        let root = make_temp_dir("install-state");
        let custom_str = root.to_str().unwrap();
        let model_dir = writable_model_dir(custom_str);

        assert!(!is_model_installed(&model_dir));
        assert_eq!(installed_model_bytes(&model_dir), 0);
        assert_eq!(current_status(custom_str), OfflineModelStatus::NotInstalled);

        // 写入 6 个非空文件 + 1 个 0 字节文件 -> 仍不得判为已安装
        std::fs::create_dir_all(&model_dir).unwrap();
        for (idx, spec) in MODEL_MANIFEST.iter().enumerate() {
            let data: &[u8] = if idx == 6 { b"" } else { b"non-empty-payload" };
            std::fs::write(model_dir.join(spec.name), data).unwrap();
        }
        assert!(!is_model_installed(&model_dir));
        assert_eq!(installed_model_bytes(&model_dir), 0);

        // 补齐 7 个非空文件后状态转为 Ready
        let expected_bytes = populate_fake_model(&model_dir);
        assert!(is_model_installed(&model_dir));
        assert_eq!(installed_model_bytes(&model_dir), expected_bytes);
        match current_status(custom_str) {
            OfflineModelStatus::Ready {
                total_bytes, dir, ..
            } => {
                assert_eq!(total_bytes, expected_bytes);
                assert_eq!(dir, model_dir);
            }
            other => panic!("expected Ready, got {other:?}"),
        }

        // 额外放置桥接脚本、残余 .part 与用户自建文件，验证清理精准且不误删外部文件
        std::fs::write(model_dir.join(BRIDGE_SCRIPT_NAME), b"bridge").unwrap();
        std::fs::write(model_dir.join("translator-worker.js.part"), b"partial").unwrap();
        let unrelated = model_dir.join("keep-me.txt");
        std::fs::write(&unrelated, b"user-data").unwrap();

        clear_model_cache(custom_str).expect("clear model cache");
        assert!(!is_model_installed(&model_dir));
        assert!(!model_dir.join(BRIDGE_SCRIPT_NAME).exists());
        assert!(!model_dir.join("translator-worker.js.part").exists());
        assert!(unrelated.is_file(), "unrelated user file must never be deleted");
        assert_eq!(current_status(custom_str), OfflineModelStatus::NotInstalled);

        let _ = std::fs::remove_dir_all(&root);
    }
}
