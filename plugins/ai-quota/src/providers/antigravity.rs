//! Antigravity CLI 只读额度与积分探测（含 Windows Job Object 进程隔离、OAuth 提示嗅探与取消令牌）。

use super::{FIVE_HOURS_SECS, MAX_RESPONSE_BYTES, WEEKLY_SECS};
use crate::http::{parse_rfc3339_or_epoch, FetchError};
use crate::local_jsonl::user_home_dir;
use crate::model::{AiAccountSnapshot, AiQuotaWindow, AiWalletSummary};
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ============================================================================
// 5. Antigravity CLI
// ============================================================================

pub(crate) const ANTIGRAVITY_MISSING_MSG: &str = "未检测到 Antigravity CLI (agy)，请先安装 agy 并登录";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AntigravityUnavailableWindow {
    pub label: String,
    pub reset_at_ts: Option<i64>,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AntigravityUsage {
    pub windows: Vec<AiQuotaWindow>,
    pub unavailable: Vec<AntigravityUnavailableWindow>,
}

/// 区分独立 CLI 与 Electron 桌面客户端：避免 Windows 大小写不敏感路径把
/// `%LOCALAPPDATA%\Programs\antigravity\Antigravity.exe` 误判为命令行工具 `agy`。
pub(super) fn is_electron_gui_bundle(exe: &Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    dir.join("resources.pak").is_file() || dir.join("chrome_100_percent.pak").is_file()
}

pub(crate) fn detect_antigravity_cli() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(windows)]
    let exe_names = ["agy.exe", "antigravity.exe"];
    #[cfg(not(windows))]
    let exe_names = ["agy", "antigravity"];

    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local.join("agy").join("bin").join("agy.exe"));
        candidates.push(local.join("Microsoft").join("WinGet").join("Links").join("agy.exe"));
        candidates.push(local.join("Programs").join("antigravity").join("agy.exe"));
        candidates.push(local.join("Programs").join("agy").join("agy.exe"));
    }
    if let Some(home) = user_home_dir() {
        for name in exe_names {
            candidates.push(home.join(".local").join("bin").join(name));
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in exe_names {
                candidates.push(dir.join(name));
            }
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file() && !is_electron_gui_bundle(p))
}

fn agy_report_data<'a>(report: &'a Value, name: &str) -> Option<&'a Value> {
    let command = report.get("command")?;
    if report["status"].as_str() != Some("SUCCESS")
        || report["num_turns"].as_u64() != Some(0)
        || report
            .pointer("/usage/total_tokens")
            .is_some_and(|v| v.as_u64() != Some(0))
        || command["name"].as_str() != Some(name)
    {
        return None;
    }
    command.get("data").filter(|d| d.is_object())
}

fn agy_display_text(value: &Value) -> Option<&str> {
    let text = value.as_str()?.trim();
    (!text.is_empty()
        && text.chars().count() <= 128
        && !text.chars().any(char::is_control))
    .then_some(text)
}

fn agy_known_bucket(id: &str) -> Option<(&'static str, i64)> {
    match id {
        "gemini-5h" => Some(("Gemini", FIVE_HOURS_SECS)),
        "gemini-weekly" => Some(("Gemini", WEEKLY_SECS)),
        "3p-5h" => Some(("Claude/GPT", FIVE_HOURS_SECS)),
        "3p-weekly" => Some(("Claude/GPT", WEEKLY_SECS)),
        "gemini-argon-5h" => Some(("Argon", FIVE_HOURS_SECS)),
        "gemini-argon-wtu-weekly" | "gemini-argon-weekly" => Some(("Argon", WEEKLY_SECS)),
        _ => None,
    }
}

pub(crate) fn parse_antigravity_usage(report: &Value) -> Result<AntigravityUsage, String> {
    let invalid = "Antigravity CLI 未返回有效的额度报告";
    let data = agy_report_data(report, "usage").ok_or(invalid)?;
    let groups = match data.get("groups") {
        None | Some(Value::Null) => &[][..],
        Some(g) => g.as_array().ok_or(invalid)?.as_slice(),
    };
    let mut windows = Vec::new();
    let mut unavailable = Vec::new();
    for group in groups {
        let Some(buckets) = group["buckets"].as_array() else {
            continue;
        };
        let group_name = agy_display_text(&group["name"]);
        for bucket in buckets {
            let Some(id) = agy_display_text(&bucket["id"]) else {
                continue;
            };
            let known = agy_known_bucket(id);
            let cadence = agy_display_text(&bucket["window"]);
            let window_secs = match cadence {
                Some("5h") => Some(FIVE_HOURS_SECS),
                Some("weekly") => Some(WEEKLY_SECS),
                Some(_) => None,
                None => known.map(|(_, s)| s),
            };
            let period_label = match window_secs {
                Some(FIVE_HOURS_SECS) => Some("5 小时"),
                Some(WEEKLY_SECS) => Some("本周"),
                _ => cadence,
            };
            let bucket_name = agy_display_text(&bucket["name"]);
            let label = if let Some((pool, _)) = known {
                format!("{pool} {}", period_label.or(bucket_name).unwrap_or("额度"))
            } else if let Some(g_name) = group_name {
                let detail = bucket_name.or(period_label).unwrap_or(id);
                if g_name == detail {
                    g_name.to_string()
                } else {
                    format!("{g_name} · {detail}")
                }
            } else {
                bucket_name.unwrap_or(id).to_string()
            };

            let reset_at_ts = parse_rfc3339_or_epoch(&bucket["reset_time"]).filter(|&ts| ts > 0);
            let disabled = bucket["disabled"].as_bool() == Some(true);
            let fraction = bucket["remaining_fraction"]
                .as_f64()
                .filter(|f| !disabled && f.is_finite() && (0.0..=1.0).contains(f));
            if let Some(frac) = fraction {
                let remaining_pct = if frac > 0.0 {
                    ((frac * 100.0) as f32).max(f32::MIN_POSITIVE)
                } else {
                    0.0
                };
                windows.push(AiQuotaWindow {
                    label,
                    window_secs,
                    remaining_pct,
                    reset_at_ts,
                    count_detail: None,
                });
            } else {
                unavailable.push(AntigravityUnavailableWindow {
                    label,
                    reset_at_ts,
                    disabled,
                });
            }
        }
    }
    windows.sort_by(|l, r| {
        l.remaining_pct.total_cmp(&r.remaining_pct).then_with(|| {
            l.window_secs
                .unwrap_or(i64::MAX)
                .cmp(&r.window_secs.unwrap_or(i64::MAX))
        })
    });
    Ok(AntigravityUsage {
        windows,
        unavailable,
    })
}

pub(crate) fn parse_antigravity_credits(report: &Value) -> Option<f64> {
    agy_report_data(report, "credits")?["remaining_credits"]
        .as_f64()
        .filter(|b| b.is_finite() && *b >= 0.0)
}

pub(crate) fn parse_antigravity_snapshot(
    usage_report: &Value,
    credits_report: Option<&Value>,
    now_ts: i64,
) -> Result<AiAccountSnapshot, String> {
    let usage = parse_antigravity_usage(usage_report)?;
    let credits = credits_report.and_then(parse_antigravity_credits);
    if usage.windows.is_empty() && credits.is_none() {
        return Err("Antigravity CLI 当前账号暂无可显示的额度窗口".into());
    }
    Ok(AiAccountSnapshot {
        plan: "CLI".into(),
        updated_at_ts: now_ts,
        windows: usage.windows,
        wallet: credits.map(|rem| AiWalletSummary {
            currency_symbol: "✦".into(),
            remaining: rem,
            granted: None,
            topped_up: None,
            today_spend: None,
            month_spend: None,
            unlimited: false,
        }),
        local_tokens: None,
    })
}

#[cfg(windows)]
pub(super) mod win_job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0008;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: i32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub(in crate::providers) struct KillOnCloseJob(*mut c_void);

    impl KillOnCloseJob {
        pub(in crate::providers) fn create_and_assign(child: &Child) -> Option<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return None;
            }
            let job = Self(handle);
            let mut info = JobObjectExtendedLimitInformation::default();
            // 内核级硬限制：
            // 1. JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE：超时或中途取消时立即终止进程；
            // 2. JOB_OBJECT_LIMIT_ACTIVE_PROCESS (ActiveProcessLimit = 1)：
            //    严禁 agy.exe 派生任何子进程（包括 rundll32.exe 弹浏览器 OAuth 登录页、
            //    cmd.exe / npx.cmd / node.exe / python MCP 进程等），彻底消除后台弹网页与提权窗。
            info.basic_limit_information.limit_flags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.basic_limit_information.active_process_limit = 1;
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if ok == 0 {
                return None;
            }
            let proc_handle = child.as_raw_handle();
            let assigned = unsafe { AssignProcessToJobObject(job.0, proc_handle) };
            if assigned == 0 {
                return None;
            }
            Some(job)
        }
    }

    impl Drop for KillOnCloseJob {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }
}

#[cfg(windows)]
pub(super) const WIN_ERROR_ELEVATION_REQUIRED: i32 = 740;

pub(super) fn configure_isolated_cli_command(cmd: &mut Command) {
    cmd.current_dir(std::env::temp_dir())
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        // 清空 PATH 并移除 ComSpec / PATHEXT：阻止 agy 内嵌语言服务在后台探测额度时
        // 拉起用户配置的 npx / cmd / python MCP 子进程（既消除额外开销，也避免命中
        // AppCompatFlags RUNASADMIN 弹出 Windows 740 权限提升对话框）。
        .env("PATH", "")
        .env_remove("ComSpec")
        .env_remove("PATHEXT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // 覆盖 AppCompatFlags\Layers 中的 RUNASADMIN 标记，禁止后台子进程触发 UAC 提权弹窗。
        cmd.env("__COMPAT_LAYER", "RunAsInvoker")
            .creation_flags(CREATE_NO_WINDOW);
    }
}

pub(super) fn map_cli_spawn_error(err: &std::io::Error) -> FetchError {
    #[cfg(windows)]
    if err.raw_os_error() == Some(WIN_ERROR_ELEVATION_REQUIRED) {
        return FetchError::msg("Antigravity CLI 需要管理员权限，已跳过后台探测", 300);
    }
    #[cfg(not(windows))]
    let _ = err;
    FetchError::msg("无法启动 Antigravity CLI，请检查安装状态", 30)
}

pub(super) const AGY_USAGE_TIMEOUT: Duration = Duration::from_secs(18);
pub(super) const AGY_CREDITS_TIMEOUT: Duration = Duration::from_secs(10);
const OAUTH_SNIFF_TAIL_BYTES: usize = 2048;

pub(super) fn is_interactive_oauth_prompt(bytes: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    [
        "accounts.google.com/o/oauth2",
        "please visit the url to log in",
        "open this url in your local browser",
        "authentication required",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) type CliOutput = (Option<i32>, Vec<u8>, Vec<u8>);

pub(crate) fn run_cli_with_timeout(
    exe: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<CliOutput, FetchError> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }

    let mut cmd = Command::new(exe);
    cmd.args(args);
    configure_isolated_cli_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|err| map_cli_spawn_error(&err))?;
    #[cfg(windows)]
    let mut job = win_job::KillOnCloseJob::create_and_assign(&child);

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let oauth_prompt_seen = Arc::new(AtomicBool::new(false));
    let oauth_out_flag = Arc::clone(&oauth_prompt_seen);
    let oauth_err_flag = Arc::clone(&oauth_prompt_seen);

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let max_len = (MAX_RESPONSE_BYTES + 1) as usize;
        if let Some(mut pipe) = stdout_pipe {
            let mut chunk = [0u8; 4096];
            while buf.len() < max_len {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let room = max_len.saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                        let tail = &buf[buf.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
                        if is_interactive_oauth_prompt(tail) {
                            oauth_out_flag.store(true, Ordering::Release);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let mut chunk = [0u8; 4096];
            while buf.len() < 64 * 1024 {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let room = (64usize * 1024).saturating_sub(buf.len());
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                        let tail = &buf[buf.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
                        if is_interactive_oauth_prompt(tail) {
                            oauth_err_flag.store(true, Ordering::Release);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            #[cfg(windows)]
            drop(job.take());
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(FetchError::msg("操作已取消", 0));
        }
        if oauth_prompt_seen.load(Ordering::Acquire) {
            #[cfg(windows)]
            drop(job.take());
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(FetchError::msg(
                "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
                300,
            ));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    #[cfg(windows)]
                    drop(job.take());
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(FetchError::msg("Antigravity 额度查询超时", 60));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => {
                #[cfg(windows)]
                drop(job.take());
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(FetchError::msg("读取 Antigravity CLI 状态失败", 30));
            }
        }
    };

    #[cfg(windows)]
    drop(job.take());
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }
    if oauth_prompt_seen.load(Ordering::Acquire) {
        return Err(FetchError::msg(
            "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
            300,
        ));
    }
    if stdout.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(FetchError::msg("Antigravity CLI 输出超限", 60));
    }
    Ok((status.code(), stdout, stderr))
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)
}

fn classify_antigravity_cli_failure(stderr: &[u8], stdout: &[u8], json: &Value) -> FetchError {
    let diag = format!(
        "{}\n{}\n{}\n{}",
        String::from_utf8_lossy(stderr),
        json["error"].as_str().unwrap_or_default(),
        json["response"].as_str().unwrap_or_default(),
        if json.is_null() {
            String::from_utf8_lossy(stdout)
        } else {
            "".into()
        }
    )
    .to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| diag.contains(w));
    if has(&[
        "authentication required",
        "not logged in",
        "not signed in",
        "login required",
        "unauthenticated",
        "please sign in",
    ]) {
        FetchError::msg("请在 Antigravity CLI 中登录账号", 120)
    } else if has(&["too many requests", "resource_exhausted", "429"]) {
        FetchError::with_status(429, "Antigravity 额度查询暂时受限", 180)
    } else if has(&["ai studio"]) && has(&["api key", "gemini_api_key"]) {
        FetchError::msg("当前 Antigravity CLI 为 API Key 模式，无订阅额度", 60)
    } else {
        FetchError::msg("暂未读到 Antigravity 额度，请确认 CLI 已登录", 60)
    }
}

pub(crate) fn fetch_antigravity(
    now_ts: i64,
    cancel: Option<&AtomicBool>,
) -> Result<AiAccountSnapshot, FetchError> {
    let Some(exe) = detect_antigravity_cli() else {
        return Err(FetchError::msg(ANTIGRAVITY_MISSING_MSG, 0));
    };
    fetch_antigravity_with_runner(now_ts, cancel, |args, timeout, cancel_tok| {
        run_cli_with_timeout(&exe, args, timeout, cancel_tok)
    })
}

pub(super) fn fetch_antigravity_with_runner(
    now_ts: i64,
    cancel: Option<&AtomicBool>,
    mut runner: impl FnMut(
        &[&str],
        Duration,
        Option<&AtomicBool>,
    ) -> Result<(Option<i32>, Vec<u8>, Vec<u8>), FetchError>,
) -> Result<AiAccountSnapshot, FetchError> {
    // `/usage` 若触发交互式 OAuth 提示、超时或被用户取消，`?` 立即返回，绝不再串联执行 `/credits`！
    let (code, stdout, stderr) = runner(
        &[
            "--disable-slash-commands=false",
            "-p",
            "/usage",
            "--output-format",
            "json",
        ],
        AGY_USAGE_TIMEOUT,
        cancel,
    )?;
    let out_tail = &stdout[stdout.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
    let err_tail = &stderr[stderr.len().saturating_sub(OAUTH_SNIFF_TAIL_BYTES)..];
    if is_interactive_oauth_prompt(out_tail) || is_interactive_oauth_prompt(err_tail) {
        return Err(FetchError::msg(
            "Antigravity CLI 登录状态暂不可用，请确认已登录或网络通畅",
            300,
        ));
    }
    let usage_json = serde_json::from_slice::<Value>(strip_utf8_bom(&stdout)).unwrap_or(Value::Null);
    if code != Some(0) || agy_report_data(&usage_json, "usage").is_none() {
        return Err(classify_antigravity_cli_failure(&stderr, &stdout, &usage_json));
    }

    let credits_res = runner(
        &[
            "--disable-slash-commands=false",
            "-p",
            "/credits",
            "--output-format",
            "json",
        ],
        AGY_CREDITS_TIMEOUT,
        cancel,
    );
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
        return Err(FetchError::msg("操作已取消", 0));
    }
    let credits_json = credits_res.ok().and_then(|(c_code, c_out, _)| {
        (c_code == Some(0))
            .then(|| serde_json::from_slice::<Value>(strip_utf8_bom(&c_out)).ok())
            .flatten()
    });

    parse_antigravity_snapshot(&usage_json, credits_json.as_ref(), now_ts)
        .map_err(|m| FetchError::msg(m, 60))
}
