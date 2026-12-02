//! 启动阶段记录、图形设备诊断与崩溃自愈日志（独立存放于 `%APPDATA%\Pawkit\diagnostics`）。

use crate::config::{config_dir, Settings};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static STARTED: OnceLock<std::time::Instant> = OnceLock::new();
static COMPAT_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_compat_active(active: bool) {
    COMPAT_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn compat_active() -> bool {
    COMPAT_ACTIVE.load(Ordering::Relaxed)
}

pub fn diagnostics_dir() -> PathBuf {
    config_dir().join("diagnostics")
}

pub fn is_gl_driver(module: &str) -> bool {
    let m = module.to_ascii_lowercase();
    m.contains("nvoglv")
        || m.contains("igxelpicd")
        || m.contains("igxelpgicd64")
        || m.contains("igxe2icd64")
        || m.contains("ig12icd64")
        || m.contains("ig11icd64")
        || m.contains("ig9icd")
        || m.contains("ig8icd")
        || m.contains("ig7icd")
        || m.contains("atio6axx")
        || m.contains("amdio6axx")
        || m.contains("atioglxx")
        || m.contains("atig6pxx")
        || m.contains("amdocl")
        || m == "opengl32.dll"
}

pub fn apply_pending_fallback(settings: &mut Settings) -> bool {
    let marker = diagnostics_dir().join("pending-compat-fallback.txt");
    let Ok(module) = std::fs::read_to_string(&marker) else {
        return false;
    };
    let _ = std::fs::remove_file(&marker);
    let module = module.trim();
    settings.render_compat = true;
    settings.render_compat_reason = format!("上次显卡 OpenGL 驱动（{module}）异常，已自动切换 Direct3D 12 兼容渲染");
    settings.save();
    true
}

pub fn request_fallback_marker(module: &str) {
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("pending-compat-fallback.txt"), module);
    }
}

fn write_report(directory: &Path, title: &str, details: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(directory)?;
    let path = directory.join("last-error.log");
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    std::fs::write(
        &path,
        format!(
            "小兜 · Pawkit {}\n系统：{} / {}\n时间（Unix 秒）：{timestamp}\n{title}\n{details}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        ),
    )?;
    Ok(path)
}

fn summarize_details(details: &str, max_chars: usize) -> String {
    let trimmed = details.trim();
    if trimmed.is_empty() || max_chars == 0 {
        return String::new();
    }
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub fn report(title: &str, details: &str) {
    let dir = diagnostics_dir();
    let summary = summarize_details(details, 320);
    let text = match write_report(&dir, title, details) {
        Ok(path) => {
            if summary.is_empty() {
                format!("{title}\n\n诊断日志已保存至：\n{}", path.display())
            } else {
                format!(
                    "{title}\n\n{summary}\n\n诊断日志已保存至：\n{}",
                    path.display()
                )
            }
        }
        Err(err) => {
            if summary.is_empty() {
                format!("{title}\n\n（日志保存失败：{err}）")
            } else {
                format!("{title}\n\n{summary}\n\n（日志保存失败：{err}）")
            }
        }
    };
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let _ = MessageBoxW(
            None,
            PCWSTR(wide.as_ptr()),
            w!("小兜 · Pawkit"),
            MB_OK | MB_ICONERROR,
        );
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

pub fn startup(stage: &str) {
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(
            dir.join("last-startup.log"),
            format!(
                "小兜 · Pawkit {}\n进程：{}\n启动阶段：{stage}\n",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            ),
        );
    }
}

pub fn graphics(cc: &eframe::CreationContext<'_>) {
    use eframe::glow::HasContext;
    let details = if let Some(gl) = &cc.gl {
        unsafe {
            format!(
                "厂商：{}\n渲染器：{}\nOpenGL：{}\n",
                gl.get_parameter_string(eframe::glow::VENDOR),
                gl.get_parameter_string(eframe::glow::RENDERER),
                gl.get_parameter_string(eframe::glow::VERSION)
            )
        }
    } else if let Some(state) = &cc.wgpu_render_state {
        let info = state.adapter.get_info();
        format!(
            "渲染器：{}\n图形后端：{:?}\n设备类型：{:?}\n",
            info.name, info.backend, info.device_type
        )
    } else {
        return;
    };
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("last-graphics.log"), details);
    }
}

const COMPAT_RELAUNCH_GUARD_FILE: &str = "compat-relaunch-guard.txt";

fn restart_allowed_inner(
    history: &str,
    now: u64,
    uptime: std::time::Duration,
    allow_short_uptime_compat: bool,
    last_compat_relaunch: Option<u64>,
) -> bool {
    let recent = history
        .lines()
        .filter_map(|line| line.split_whitespace().next()?.parse::<u64>().ok())
        .filter(|at| now.saturating_sub(*at) < 3600)
        .count();
    if recent >= 3 {
        return false;
    }
    if uptime >= std::time::Duration::from_secs(30) {
        return true;
    }
    allow_short_uptime_compat
        && last_compat_relaunch.is_none_or(|ts| now.saturating_sub(ts) >= 3600)
}

#[allow(dead_code)]
fn restart_allowed(history: &str, now: u64, uptime: std::time::Duration) -> bool {
    restart_allowed_inner(history, now, uptime, false, None)
}

pub fn spawn_replacement() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--restart-after")
        .arg(std::process::id().to_string());
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn().is_ok()
}

fn relaunch_after_failure(reason: &str) -> bool {
    relaunch_after_failure_with_opts(reason, false)
}

fn relaunch_after_failure_with_opts(reason: &str, allow_short_uptime_compat: bool) -> bool {
    let uptime = STARTED.get().map(|at| at.elapsed()).unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let dir = diagnostics_dir();
    let path = dir.join("auto-restart.log");
    let history = std::fs::read_to_string(&path).unwrap_or_default();
    let guard_path = dir.join(COMPAT_RELAUNCH_GUARD_FILE);
    let last_compat_relaunch = allow_short_uptime_compat
        .then(|| {
            std::fs::read_to_string(&guard_path)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
        })
        .flatten();
    if !restart_allowed_inner(
        &history,
        now,
        uptime,
        allow_short_uptime_compat,
        last_compat_relaunch,
    ) {
        return false;
    }
    let _ = std::fs::create_dir_all(&dir);
    if allow_short_uptime_compat && uptime < std::time::Duration::from_secs(30) {
        let _ = std::fs::write(&guard_path, now.to_string());
    }
    let mut lines: Vec<&str> = history.lines().collect();
    if lines.len() > 19 {
        lines.drain(..lines.len() - 19);
    }
    let clean: String = reason.chars().filter(|c| !c.is_control()).take(160).collect();
    let entry = format!("{now} 运行 {} 秒后 {clean}，已自动重启", uptime.as_secs());
    lines.push(&entry);
    let _ = std::fs::write(&path, lines.join("\n") + "\n");
    spawn_replacement()
}

pub fn wait_for_previous_instance() {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg != "--restart-after" {
            continue;
        }
        let Some(pid) = args.next().and_then(|v| v.parse::<u32>().ok()) else {
            return;
        };
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::{
                OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
            };
            if let Ok(proc_h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                let _ = WaitForSingleObject(proc_h, 15_000);
                let _ = CloseHandle(proc_h);
            }
        }
        #[cfg(not(windows))]
        let _ = pid;
        return;
    }
}

#[cfg(windows)]
mod native_crash {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::{
        SetUnhandledExceptionFilter, EXCEPTION_POINTERS,
    };
    use windows::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };

    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    static HANDLING: AtomicBool = AtomicBool::new(false);

    unsafe fn module_at(address: usize) -> (String, usize) {
        let mut module = HMODULE::default();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, windows::core::PCWSTR(address as *const u16), &mut module)
            .is_err()
        {
            return ("未知模块".into(), address);
        }
        let mut name = [0u16; 520];
        let len = GetModuleFileNameW(module, &mut name) as usize;
        let path = String::from_utf16_lossy(&name[..len.min(name.len())]);
        let file = path.rsplit('\\').next().unwrap_or(&path).to_string();
        (file, address.wrapping_sub(module.0 as usize))
    }

    unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
        if HANDLING.swap(true, Ordering::SeqCst)
            || info.is_null()
            || (*info).ExceptionRecord.is_null()
        {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let record = &*(*info).ExceptionRecord;
        let code = record.ExceptionCode.0 as u32;
        let (module, offset) = module_at(record.ExceptionAddress as usize);
        let uptime = super::STARTED
            .get()
            .map(|at| at.elapsed().as_secs())
            .unwrap_or(0);
        let gl_drv = super::is_gl_driver(&module);
        let renderer = if super::compat_active() {
            "兼容渲染（Direct3D 12）"
        } else {
            "OpenGL"
        };
        let mut details = format!(
            "异常代码：{code:#010x}\n崩溃模块：{module}\n模块内偏移：{offset:#x}\n已运行：{uptime} 秒\n渲染方式：{renderer}\n"
        );
        let already_pending = super::diagnostics_dir()
            .join("pending-compat-fallback.txt")
            .exists();
        let trigger_compat_fallback = gl_drv && !super::compat_active();
        if trigger_compat_fallback {
            super::request_fallback_marker(&module);
            details.push_str("判断：显卡 OpenGL 驱动异常，下次启动自动切换 Direct3D 12 兼容渲染。\n");
        }
        let allow_short_uptime_compat = trigger_compat_fallback && !already_pending;
        let restarted = super::relaunch_after_failure_with_opts(
            &format!("进程崩溃（{module}）"),
            allow_short_uptime_compat,
        );
        details.push_str(if restarted {
            if trigger_compat_fallback {
                "已自动重新拉起小兜 · Pawkit 并切换 Direct3D 12 兼容渲染。\n"
            } else {
                "已自动重新拉起小兜 · Pawkit。\n"
            }
        } else {
            "未自动重启（运行不足 30 秒或一小时内已达上限）。\n"
        });
        let _ = super::write_report(&super::diagnostics_dir(), "小兜意外退出（原生异常）", &details);
        EXCEPTION_CONTINUE_SEARCH
    }

    pub fn install() {
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }
}

pub fn install() {
    let _ = STARTED.set(std::time::Instant::now());
    #[cfg(windows)]
    native_crash::install();
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|p| format!("{}:{}:{}", p.file(), p.line(), p.column()))
            .unwrap_or_else(|| "未知位置".into());
        let details = format!(
            "代码位置：{location}\n调用栈：\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        if std::thread::current().name() == Some("main") && relaunch_after_failure("主线程 panic") {
            let _ = write_report(&diagnostics_dir(), "小兜发生异常，已自动重启", &details);
            return;
        }
        report("小兜遇到一点小问题，请重新启动", &details);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn summarize_details_truncates_utf8_safely_at_char_boundary() {
        let short = "未找到默认宠物关键画格目录 assets/keys，请确认小兜安装目录完整";
        assert_eq!(summarize_details(short, 320), short);

        let long_cjk = "小兜诊断详情：".repeat(80);
        let summarized = summarize_details(&long_cjk, 320);
        assert!(summarized.ends_with('…'));
        assert_eq!(summarized.chars().count(), 321);
    }

    #[test]
    fn is_gl_driver_recognizes_modern_intel_and_amd_icds() {
        for dll in [
            "nvoglv64.dll",
            "ig11icd64.dll",
            "ig12icd64.dll",
            "igxelpgicd64.dll",
            "igxe2icd64.dll",
            "amdio6axx.dll",
            "atioglxx.dll",
            "opengl32.dll",
        ] {
            assert!(is_gl_driver(dll), "expected GL driver match for {dll}");
        }
        assert!(!is_gl_driver("d3d12.dll"));
        assert!(!is_gl_driver("pawkit.exe"));
    }

    #[test]
    fn short_uptime_compat_relaunch_runs_once_without_looping() {
        let now = 10_000;
        let short = Duration::from_secs(3);
        assert!(!restart_allowed("", now, short));
        assert!(restart_allowed_inner("", now, short, true, None));
        assert!(!restart_allowed_inner("", now + 60, short, true, Some(now)));
        assert!(restart_allowed_inner("", now + 3600, short, true, Some(now)));
        let capped = format!("{}\n{}\n{}\n", now - 10, now - 20, now - 30);
        assert!(!restart_allowed_inner(&capped, now, short, true, None));
    }
}
