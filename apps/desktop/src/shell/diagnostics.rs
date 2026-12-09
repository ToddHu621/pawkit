//! 启动阶段记录、图形设备诊断与崩溃自愈日志（独立存放于 `%APPDATA%\Pawkit\diagnostics`）。

use crate::config::{config_dir, Settings};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static STARTED: OnceLock<std::time::Instant> = OnceLock::new();
static COMPAT_ACTIVE: AtomicBool = AtomicBool::new(false);
static VULKAN_ACTIVE: AtomicBool = AtomicBool::new(false);
static VERBOSE_LOGGING: AtomicBool = AtomicBool::new(false);
static ENV_VERBOSE_OVERRIDE: OnceLock<bool> = OnceLock::new();
static LAST_STARTUP_SUMMARY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static LAST_GRAPHICS_SUMMARY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static ACTIVE_BACKEND_LABEL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static LAST_SLOW_FRAME_LOG: std::sync::Mutex<Option<std::time::Instant>> =
    std::sync::Mutex::new(None);

fn parse_env_verbose_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "debug" | "verbose"
    )
}

fn env_verbose_override() -> bool {
    *ENV_VERBOSE_OVERRIDE.get_or_init(|| {
        std::env::var("PAWKIT_DEBUG_LOG")
            .ok()
            .is_some_and(|v| parse_env_verbose_flag(&v))
    })
}

pub fn set_verbose_logging(enabled: bool) {
    VERBOSE_LOGGING.store(enabled, Ordering::Relaxed);
}

pub fn verbose_logging_enabled() -> bool {
    VERBOSE_LOGGING.load(Ordering::Relaxed) || env_verbose_override()
}

pub fn set_compat_active(active: bool) {
    COMPAT_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn compat_active() -> bool {
    COMPAT_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_vulkan_active(active: bool) {
    VULKAN_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn vulkan_active() -> bool {
    VULKAN_ACTIVE.load(Ordering::Relaxed)
}

pub fn active_backend_label() -> String {
    ACTIVE_BACKEND_LABEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| {
            if compat_active() {
                if vulkan_active() {
                    "Vulkan（兼容渲染）".into()
                } else {
                    "Direct3D 12（兼容渲染）".into()
                }
            } else {
                "OpenGL".into()
            }
        })
}

/// 记录超过阈值的慢帧耗时分段（最少间隔 2 秒写入，滚动上限 64 KB，供诊断 ZIP 排查高刷/核显掉帧）。
pub fn record_slow_frame(frame_ms: f32, stage_summary: &str) {
    if !verbose_logging_enabled() {
        return;
    }
    if !frame_ms.is_finite() || frame_ms < 40.0 {
        return;
    }
    let now_inst = std::time::Instant::now();
    {
        let mut last = LAST_SLOW_FRAME_LOG.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| now_inst.duration_since(t) < std::time::Duration::from_secs(2)) {
            return;
        }
        *last = Some(now_inst);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let backend = active_backend_label();
    append_bounded_log(
        "slow-frames.log",
        &format!("[{ts}] frame={frame_ms:.1}ms backend={backend} {stage_summary}"),
        64 * 1024,
    );
}

pub fn diagnostics_dir() -> PathBuf {
    config_dir().join("diagnostics")
}

/// 将单行诊断信息追加到 `%APPDATA%\Pawkit\diagnostics\<filename>`，超过 `max_bytes` 时自动裁剪保留最新尾部。
pub fn append_bounded_log(filename: &str, line: &str, max_bytes: usize) {
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(filename);
    let _ = append_bounded_log_to(&path, line, max_bytes);
}

fn append_bounded_log_to(path: &Path, line: &str, max_bytes: usize) -> std::io::Result<()> {
    let mut existing = std::fs::read_to_string(path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    existing.push_str(line.trim_end_matches(['\r', '\n']));
    existing.push('\n');
    if max_bytes > 0 && existing.len() > max_bytes {
        let mut cut = existing.len() - max_bytes;
        while cut < existing.len() && !existing.is_char_boundary(cut) {
            cut += 1;
        }
        if let Some(nl) = existing[cut..].find('\n') {
            cut += nl + 1;
        }
        existing.drain(..cut.min(existing.len()));
    }
    std::fs::write(path, existing)
}

/// 零外部新依赖的标准 ZIP（Deflate / UTF-8 文件名 / CRC-32）归档生成器。
pub fn build_zip_bytes(entries: &[(&str, &[u8])]) -> std::io::Result<Vec<u8>> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut out = Vec::new();
    let mut central = Vec::new();

    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(data);
        let crc = hasher.finalize();

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)?;
        let compressed = enc.finish()?;

        let (method, payload): (u16, &[u8]) = if compressed.len() < data.len() {
            (8, &compressed)
        } else {
            (0, data)
        };

        let local_offset = out.len() as u32;
        let comp_len = payload.len() as u32;
        let uncomp_len = data.len() as u32;
        let name_len = name_bytes.len() as u16;
        let flags: u16 = 0x0800; // UTF-8 filename

        // Local file header (30 bytes + filename + payload)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x0021u16.to_le_bytes()); // mod date (1980-01-01)
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central directory header (46 bytes + filename)
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x0021u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&uncomp_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory record (22 bytes)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    Ok(out)
}

/// 生成严格脱敏的设置 JSON（剔除邮箱、日历订阅 URL、本地自定义路径、城市坐标、持仓与插件自定义配置，绝不外泄个人隐私）。
pub fn sanitize_settings_for_diagnostics(settings: &Settings) -> serde_json::Value {
    let val = serde_json::to_value(settings).unwrap_or_else(|_| serde_json::json!({}));
    sanitize_settings_value_for_diagnostics(val)
}

fn sanitize_settings_value_for_diagnostics(mut val: serde_json::Value) -> serde_json::Value {
    if let Some(obj) = val.as_object_mut() {
        for key in [
            "office_city",
            "home_city",
            "office_position",
            "home_position",
            "active_petpack_dir",
            "custom_theme_pack_id",
            "custom_wallpaper_path",
            "qweather_api_host",
            "calendar_ics_url",
        ] {
            if let Some(slot) = obj.get_mut(key) {
                *slot = serde_json::Value::String("[redacted]".into());
            }
        }
        if let Some(arr) = obj.get_mut("paw_top_avoid_apps").and_then(|v| v.as_array_mut()) {
            let count = arr.len();
            *obj.get_mut("paw_top_avoid_apps").unwrap() =
                serde_json::json!(format!("[redacted: {count} entries]"));
        }
        if let Some(slot) = obj.get_mut("wakeup_blacklist_apps") {
            if let Some(count) = slot.as_array().map(Vec::len) {
                *slot = serde_json::json!(format!("[redacted: {count} entries]"));
            }
        }
        if let Some(arr) = obj.get_mut("calendar_ics_urls").and_then(|v| v.as_array_mut()) {
            let count = arr.len();
            *obj.get_mut("calendar_ics_urls").unwrap() =
                serde_json::json!(format!("[redacted: {count} urls]"));
        }
        if let Some(mail) = obj.get_mut("mail_otp").and_then(|v| v.as_object_mut()) {
            let acc_count = mail
                .get("accounts")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            mail.insert(
                "accounts".into(),
                serde_json::json!(format!("[redacted: {acc_count} accounts]")),
            );
            for key in ["imap_host", "username", "email", "address"] {
                if mail.contains_key(key) {
                    mail.insert(key.into(), serde_json::Value::String("[redacted]".into()));
                }
            }
        }
        if let Some(stock) = obj.get_mut("stock_watch").and_then(|v| v.as_object_mut()) {
            let wl = stock
                .get("watchlist")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            let hl = stock
                .get("holdings")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            stock.insert("watchlist".into(), serde_json::json!(format!("[redacted: {wl}]")));
            stock.insert("holdings".into(), serde_json::json!(format!("[redacted: {hl}]")));
            stock.remove("pinned_symbol");
        }
        if let Some(pcfg) = obj.get_mut("plugin_configs").and_then(|v| v.as_object_mut()) {
            let keys: Vec<String> = pcfg.keys().cloned().collect();
            *obj.get_mut("plugin_configs").unwrap() =
                serde_json::json!(format!("[redacted: {} plugin configs]", keys.len()));
        }
        if let Some(profile) = obj.get_mut("profile").and_then(|v| v.as_object_mut()) {
            if profile.contains_key("name") {
                profile.insert("name".into(), serde_json::Value::String("[redacted]".into()));
            }
        }
        if let Some(screenshot) = obj
            .get_mut("toolbox")
            .and_then(|v| v.as_object_mut())
            .and_then(|tb| tb.get_mut("screenshot"))
            .and_then(|v| v.as_object_mut())
        {
            for key in ["offline_model_dir", "auto_save_dir"] {
                if let Some(slot) = screenshot.get_mut(key) {
                    if slot.as_str().is_some_and(|s| !s.trim().is_empty()) {
                        *slot = serde_json::Value::String("[redacted]".into());
                    }
                }
            }
        }
    }
    val
}

/// 打包结构化脱敏诊断 ZIP（含系统/图形摘要、脱敏设置与本地诊断日志）。
pub fn export_diagnostics_zip(
    dest: &Path,
    settings: &Settings,
    extra_summary: &str,
) -> Result<usize, String> {
    export_diagnostics_zip_from(dest, settings, extra_summary, &diagnostics_dir())
}

pub fn export_diagnostics_zip_from(
    dest: &Path,
    settings: &Settings,
    extra_summary: &str,
    diag_dir: &Path,
) -> Result<usize, String> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let summary = format!(
        "小兜 · Pawkit {}\n系统：{} / {}\n导出时间（Unix 秒）：{timestamp}\n兼容渲染运行中：{}\n{}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        compat_active(),
        extra_summary.trim(),
    );
    let sanitized_json = serde_json::to_string_pretty(&sanitize_settings_for_diagnostics(settings))
        .map_err(|e| format!("序列化脱敏配置失败：{e}"))?;

    let mut owned_files: Vec<(String, Vec<u8>)> = vec![
        ("summary.txt".to_owned(), summary.into_bytes()),
        (
            "settings-sanitized.json".to_owned(),
            sanitized_json.into_bytes(),
        ),
    ];

    const LOG_FILES: &[&str] = &[
        "last-startup.log",
        "last-graphics.log",
        "last-error.log",
        "auto-restart.log",
        "fullscreen.log",
        "slow-frames.log",
        "music-gaps.log",
    ];
    const MAX_SINGLE_LOG_BYTES: usize = 256 * 1024;
    for log_name in LOG_FILES {
        let p = diag_dir.join(log_name);
        if let Ok(mut bytes) = std::fs::read(&p) {
            if bytes.len() > MAX_SINGLE_LOG_BYTES {
                let start = bytes.len() - MAX_SINGLE_LOG_BYTES;
                bytes = bytes[start..].to_vec();
            }
            owned_files.push((format!("logs/{log_name}"), bytes));
            continue;
        }
        let in_memory = match *log_name {
            "last-startup.log" => LAST_STARTUP_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            "last-graphics.log" => LAST_GRAPHICS_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            _ => None,
        };
        if let Some(summary) = in_memory {
            owned_files.push((format!("logs/{log_name}"), summary.into_bytes()));
        }
    }

    let entries: Vec<(&str, &[u8])> = owned_files
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let zip_bytes = build_zip_bytes(&entries).map_err(|e| format!("生成诊断 ZIP 失败：{e}"))?;
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(dest, zip_bytes).map_err(|e| format!("写入诊断包失败：{e}"))?;
    Ok(owned_files.len())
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

pub fn is_dx12_or_graphics_oom(module: &str, code: u32) -> bool {
    let m = module.to_ascii_lowercase();
    let dx12_mod = m.contains("d3d12")
        || m.contains("dxgi")
        || m.contains("nvwgf2um")
        || m.contains("igd12umd")
        || m.contains("igc64")
        || m.contains("amdxc")
        || m.contains("aticfx");
    let oom_or_gpu_code = matches!(
        code,
        0xC000_0017 // STATUS_NO_MEMORY
            | 0xE000_0008 // Out-of-memory / Rust alloc abort
            | 0x887A_0005 // DXGI_ERROR_DEVICE_REMOVED
            | 0x887A_0006 // DXGI_ERROR_DEVICE_HUNG
            | 0x887A_0007 // DXGI_ERROR_DEVICE_RESET
    );
    dx12_mod || oom_or_gpu_code
}

pub fn apply_pending_fallback(settings: &mut Settings) -> bool {
    apply_pending_fallback_in(&diagnostics_dir(), settings, true)
}

fn apply_pending_fallback_in(dir: &Path, settings: &mut Settings, save: bool) -> bool {
    let mut changed = false;
    let vulkan_marker = dir.join("pending-vulkan-fallback.txt");
    if let Ok(reason) = std::fs::read_to_string(&vulkan_marker) {
        let _ = std::fs::remove_file(&vulkan_marker);
        let reason = reason.trim();
        settings.render_compat = true;
        settings.render_prefer_vulkan = true;
        settings.render_compat_reason = format!(
            "上次 Direct3D 12 图形异常或显存不足（{}），已自动优先使用 Vulkan 兼容渲染",
            if reason.is_empty() { "DX12" } else { reason }
        );
        changed = true;
    }
    let marker = dir.join("pending-compat-fallback.txt");
    if let Ok(module) = std::fs::read_to_string(&marker) {
        let _ = std::fs::remove_file(&marker);
        let module = module.trim();
        settings.render_compat = true;
        if !changed {
            settings.render_compat_reason =
                format!("上次显卡 OpenGL 驱动（{module}）异常，已自动切换 Direct3D 12 兼容渲染");
        }
        changed = true;
    }
    if changed && save {
        settings.save();
    }
    changed
}

pub fn request_fallback_marker(module: &str) {
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("pending-compat-fallback.txt"), module);
    }
}

pub fn request_vulkan_fallback_marker(reason: &str) {
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("pending-vulkan-fallback.txt"), reason);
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
    let summary = format!(
        "小兜 · Pawkit {}\n进程：{}\n启动阶段：{stage}\n",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    );
    *LAST_STARTUP_SUMMARY
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(summary.clone());
    if !verbose_logging_enabled() {
        return;
    }
    let dir = diagnostics_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("last-startup.log"), summary);
    }
}

pub fn graphics(cc: &eframe::CreationContext<'_>) {
    use eframe::glow::HasContext;
    let (label, details) = if let Some(gl) = &cc.gl {
        set_compat_active(false);
        set_vulkan_active(false);
        unsafe {
            let renderer = gl.get_parameter_string(eframe::glow::RENDERER);
            let details = format!(
                "厂商：{}\n渲染器：{renderer}\nOpenGL：{}\n",
                gl.get_parameter_string(eframe::glow::VENDOR),
                gl.get_parameter_string(eframe::glow::VERSION)
            );
            ("OpenGL".to_owned(), details)
        }
    } else if let Some(state) = &cc.wgpu_render_state {
        let info = state.adapter.get_info();
        let is_vk = format!("{:?}", info.backend).eq_ignore_ascii_case("vulkan");
        set_compat_active(true);
        set_vulkan_active(is_vk);
        let label = format!("{:?}（{}）", info.backend, info.name);
        let details = format!(
            "渲染器：{}\n图形后端：{:?}\n设备类型：{:?}\n",
            info.name, info.backend, info.device_type
        );
        (label, details)
    } else {
        return;
    };
    *ACTIVE_BACKEND_LABEL
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(label);
    *LAST_GRAPHICS_SUMMARY
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(details.clone());
    if !verbose_logging_enabled() {
        return;
    }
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
            if super::vulkan_active() {
                "兼容渲染（Vulkan）"
            } else {
                "兼容渲染（Direct3D 12）"
            }
        } else {
            "OpenGL"
        };
        let mut details = format!(
            "异常代码：{code:#010x}\n崩溃模块：{module}\n模块内偏移：{offset:#x}\n已运行：{uptime} 秒\n渲染方式：{renderer}\n"
        );
        let already_pending = super::diagnostics_dir()
            .join("pending-compat-fallback.txt")
            .exists()
            || super::diagnostics_dir()
                .join("pending-vulkan-fallback.txt")
                .exists();
        let trigger_compat_fallback = gl_drv && !super::compat_active();
        let trigger_vulkan_fallback = super::compat_active()
            && !super::vulkan_active()
            && super::is_dx12_or_graphics_oom(&module, code);
        if trigger_compat_fallback {
            super::request_fallback_marker(&module);
            details.push_str("判断：显卡 OpenGL 驱动异常，下次启动自动切换 Direct3D 12 兼容渲染。\n");
        } else if trigger_vulkan_fallback {
            super::request_vulkan_fallback_marker(&format!("{module} / {code:#010x}"));
            details.push_str("判断：Direct3D 12 图形异常或显存不足，下次启动自动优先使用 Vulkan 兼容渲染。\n");
        }
        let allow_short_uptime_compat =
            (trigger_compat_fallback || trigger_vulkan_fallback) && !already_pending;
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

    #[test]
    fn build_zip_bytes_produces_valid_deflate_archive_with_matching_crc32() {
        use flate2::read::DeflateDecoder;
        use std::io::Read;

        let text_a = "小兜诊断日志重复内容\n".repeat(40);
        let text_b = b"short";
        let zip = build_zip_bytes(&[
            ("summary.txt", text_a.as_bytes()),
            ("logs/tiny.log", text_b),
        ])
        .expect("zip build");

        // Local header 1
        assert_eq!(&zip[0..4], &0x0403_4b50u32.to_le_bytes());
        let method = u16::from_le_bytes([zip[8], zip[9]]);
        let crc = u32::from_le_bytes([zip[14], zip[15], zip[16], zip[17]]);
        let comp_len = u32::from_le_bytes([zip[18], zip[19], zip[20], zip[21]]) as usize;
        let uncomp_len = u32::from_le_bytes([zip[22], zip[23], zip[24], zip[25]]) as usize;
        let name_len = u16::from_le_bytes([zip[26], zip[27]]) as usize;
        assert_eq!(method, 8, "repetitive text should use Deflate");
        assert_eq!(uncomp_len, text_a.len());
        assert_eq!(&zip[30..30 + name_len], b"summary.txt");

        let payload = &zip[30 + name_len..30 + name_len + comp_len];
        let mut dec = DeflateDecoder::new(payload);
        let mut inflated = Vec::new();
        dec.read_to_end(&mut inflated).expect("inflate");
        assert_eq!(inflated, text_a.as_bytes());
        let mut h = crc32fast::Hasher::new();
        h.update(&inflated);
        assert_eq!(h.finalize(), crc);

        // EOCD signature near end
        assert_eq!(
            &zip[zip.len() - 22..zip.len() - 18],
            &0x0605_4b50u32.to_le_bytes()
        );
        let total_entries = u16::from_le_bytes([zip[zip.len() - 12], zip[zip.len() - 11]]);
        assert_eq!(total_entries, 2);
    }

    static DIAG_STATE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct DiagStateGuard {
        _lock: std::sync::MutexGuard<'static, ()>,
        prev_verbose: bool,
        prev_startup: Option<String>,
        prev_graphics: Option<String>,
    }

    impl DiagStateGuard {
        fn new() -> Self {
            let lock = DIAG_STATE_TEST_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prev_verbose = VERBOSE_LOGGING.swap(false, Ordering::Relaxed);
            let prev_startup = LAST_STARTUP_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            let prev_graphics = LAST_GRAPHICS_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            Self {
                _lock: lock,
                prev_verbose,
                prev_startup,
                prev_graphics,
            }
        }
    }

    impl Drop for DiagStateGuard {
        fn drop(&mut self) {
            VERBOSE_LOGGING.store(self.prev_verbose, Ordering::Relaxed);
            *LAST_STARTUP_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = self.prev_startup.take();
            *LAST_GRAPHICS_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = self.prev_graphics.take();
        }
    }

    #[test]
    fn export_diagnostics_zip_redacts_secrets_and_bundles_logs() {
        let _diag_guard = DiagStateGuard::new();
        let dir = std::env::temp_dir().join(format!(
            "pawkit-diag-zip-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let mut settings = Settings {
            office_city: "SecretCity".into(),
            calendar_ics_url: "https://private.example.com/secret.ics".into(),
            ..Settings::default()
        };
        settings.paw_top_avoid_apps.push(r"C:\Secret\App.exe".into());

        let sanitized = serde_json::to_string(&sanitize_settings_for_diagnostics(&settings)).unwrap();
        assert!(!sanitized.contains("SecretCity"));
        assert!(!sanitized.contains("secret.ics"));
        assert!(!sanitized.contains(r"Secret\App.exe"));

        let fs_log = dir.join("fullscreen.log");
        append_bounded_log_to(&fs_log, "[1] maximized-non-fullscreen class=Test", 128).unwrap();
        let dest = dir.join("out.zip");
        let count = export_diagnostics_zip_from(&dest, &settings, "GPU: Test", &dir).unwrap();
        assert_eq!(count, 3);
        let bytes = std::fs::read(&dest).unwrap();
        assert_eq!(&bytes[0..4], &0x0403_4b50u32.to_le_bytes());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vulkan_fallback_marker_updates_settings_and_cleans_up() {
        assert!(is_dx12_or_graphics_oom("d3d12core.dll", 0xC000_0005));
        assert!(is_dx12_or_graphics_oom("pawkit.exe", 0xC000_0017));
        assert!(!is_dx12_or_graphics_oom("pawkit.exe", 0xC000_0005));

        let dir = std::env::temp_dir().join(format!(
            "pawkit-vk-fallback-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join("pending-vulkan-fallback.txt");
        std::fs::write(&marker, "d3d12core.dll / 0xc0000017").unwrap();
        let mut settings = Settings::default();
        assert!(apply_pending_fallback_in(&dir, &mut settings, false));
        assert!(settings.render_compat);
        assert!(settings.render_prefer_vulkan);
        assert!(settings.render_compat_reason.contains("Vulkan"));
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verbose_logging_defaults_off_and_startup_skips_disk_write() {
        let _diag_guard = DiagStateGuard::new();
        let data_guard = crate::config::TestDataDirGuard::new("diag-lazy-verbose");
        let diag_dir = data_guard.dir.join("diagnostics");
        let startup_log = diag_dir.join("last-startup.log");
        let slow_log = diag_dir.join("slow-frames.log");

        assert!(parse_env_verbose_flag("1"));
        assert!(parse_env_verbose_flag("TRUE"));
        assert!(parse_env_verbose_flag("On"));
        assert!(parse_env_verbose_flag("debug"));
        assert!(parse_env_verbose_flag(" VERBOSE "));
        assert!(!parse_env_verbose_flag(""));
        assert!(!parse_env_verbose_flag("0"));
        assert!(!parse_env_verbose_flag("false"));
        assert!(!parse_env_verbose_flag("off"));

        assert!(!VERBOSE_LOGGING.load(Ordering::Relaxed));
        if !env_verbose_override() {
            assert!(!verbose_logging_enabled());
            startup("lazy-boot-check");
            record_slow_frame(88.0, "test-stage");
            assert!(
                !startup_log.exists(),
                "startup() must not write last-startup.log when verbose logging is off"
            );
            assert!(
                !slow_log.exists(),
                "record_slow_frame() must not write slow-frames.log when verbose logging is off"
            );
            let cached = LAST_STARTUP_SUMMARY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            assert!(
                cached
                    .as_deref()
                    .is_some_and(|s| s.contains("lazy-boot-check")),
                "startup() must still retain latest stage in memory"
            );

            // In-memory startup summary should still be bundled when exporting diagnostics ZIP
            let dest = data_guard.dir.join("lazy-out.zip");
            let count =
                export_diagnostics_zip_from(&dest, &Settings::default(), "GPU: Test", &diag_dir)
                    .unwrap();
            assert_eq!(count, 3);
        }

        // Turning verbose logging on writes last-startup.log to disk and avoids duplicate ZIP entries
        set_verbose_logging(true);
        assert!(verbose_logging_enabled());
        startup("verbose-boot-check");
        assert!(startup_log.exists());
        let on_disk = std::fs::read_to_string(&startup_log).unwrap();
        assert!(on_disk.contains("verbose-boot-check"));
        let dest2 = data_guard.dir.join("verbose-out.zip");
        let count2 =
            export_diagnostics_zip_from(&dest2, &Settings::default(), "GPU: Test", &diag_dir)
                .unwrap();
        assert_eq!(count2, 3);
    }

    #[test]
    fn sanitize_settings_redacts_wakeup_blacklist_and_screenshot_dirs() {
        let mut settings = Settings::default();
        settings.toolbox.screenshot.auto_save_dir = r"C:\Users\Alice\PrivateShots".into();
        let sanitized = sanitize_settings_for_diagnostics(&settings);
        assert_eq!(
            sanitized["toolbox"]["screenshot"]["auto_save_dir"],
            serde_json::json!("[redacted]")
        );

        let raw = serde_json::json!({
            "wakeup_blacklist_apps": ["cs2.exe", "valorant.exe"],
            "toolbox": {
                "screenshot": {
                    "offline_model_dir": r"D:\Models\PaddleOCR\secret",
                    "auto_save_dir": ""
                }
            }
        });
        let cleaned = sanitize_settings_value_for_diagnostics(raw);
        assert_eq!(
            cleaned["wakeup_blacklist_apps"],
            serde_json::json!("[redacted: 2 entries]")
        );
        assert_eq!(
            cleaned["toolbox"]["screenshot"]["offline_model_dir"],
            serde_json::json!("[redacted]")
        );
        assert_eq!(
            cleaned["toolbox"]["screenshot"]["auto_save_dir"],
            serde_json::json!("")
        );
        let serialized = serde_json::to_string(&cleaned).unwrap();
        assert!(!serialized.contains("cs2.exe"));
        assert!(!serialized.contains("PaddleOCR"));
    }
}
