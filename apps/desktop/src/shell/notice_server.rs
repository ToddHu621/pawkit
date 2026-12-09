//! 本地 TCP 通知提供者 v1（`127.0.0.1:<port>`，默认 `47921`）。
//!
//! 仅在用户显式启用 `settings.notice_api_enabled` 时绑定回环地址，关闭或退出时干净释放端口。
//! 协议：换行符分隔 JSON（单帧上限 128 KiB，读超时 500ms，32 字符 hex 令牌常数时间校验，按来源限流）。

use crate::config::{atomic_write, config_dir};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const PROTOCOL_VERSION: u8 = 1;
pub const DEFAULT_NOTICE_PORT: u16 = 47921;
const MAX_FRAME_BYTES: usize = 128 * 1024;
const READ_TIMEOUT: Duration = Duration::from_millis(500);
const FRAME_READ_DEADLINE: Duration = Duration::from_secs(2);
const RATE_WINDOW: Duration = Duration::from_secs(1);
const MAX_REQ_PER_SOURCE_WINDOW: usize = 20;
const WRITE_RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_WRITES_PER_TOKEN_WINDOW: usize = 10;
const MAX_RATE_LOG_SOURCES: usize = 256;
const MAX_QUEUED_EVENTS: usize = 128;
const MAX_PENDING_SYNC_CALLS: usize = 32;
const SYNC_CALL_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_CLIENTS: usize = 8;
const UI_SNAPSHOT_KEY: &str = "peeko_notice_server_snapshot";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeTone {
    Info,
    Accent,
    Warn,
}

impl NoticeTone {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
            "accent" => Self::Accent,
            "warn" | "warning" => Self::Warn,
            _ => Self::Info,
        }
    }

    pub fn to_widget_tone(self) -> pawkit_core::WidgetTone {
        match self {
            Self::Info => pawkit_core::WidgetTone::Sapphire,
            Self::Accent => pawkit_core::WidgetTone::Accent,
            Self::Warn => pawkit_core::WidgetTone::Coral,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticePetSignal {
    Celebrate,
    Alert,
    Focus,
    Rest,
}

impl NoticePetSignal {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "celebrate" => Some(Self::Celebrate),
            "alert" => Some(Self::Alert),
            "focus" => Some(Self::Focus),
            "rest" => Some(Self::Rest),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeApiEvent {
    Notify {
        id: String,
        title: String,
        body: String,
        category: String,
        /// 服务端鉴权绑定的调用方令牌标识（用于跨工具/跨令牌通知去重隔离，防止同名提醒互相覆盖）
        token_id: String,
        /// 服务端按令牌身份赋予的不可伪造来源标签（防提示注入伪造来源）
        source_label: String,
    },
    StatusUpdate {
        id: String,
        text: String,
        tone: NoticeTone,
        ttl_seconds: u64,
    },
    StatusClear {
        id: String,
    },
    PetSignal {
        signal: NoticePetSignal,
    },
    AiSessionEvent {
        provider: String,
        thread_id: String,
        turn_id: Option<String>,
        event: String, // "turn_started" | "approval_required" | "question_pending" | "turn_complete" | "turn_aborted"
        title: Option<String>,
        cwd: Option<String>,
        reason: Option<String>,
        notice: Option<pawkit_plugin_ai_sessions::SessionNotice>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedTokenRecord {
    pub name: String,
    pub token: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub allow_notify: bool,
    #[serde(default)]
    pub allow_calendar_create: bool,
    #[serde(default)]
    pub allow_todo_add: bool,
    #[serde(default)]
    pub allow_todo_manage: bool,
}

impl ScopedTokenRecord {
    pub fn token_id(&self) -> String {
        format!("named:{}", self.name)
    }

    pub fn source_label(&self) -> String {
        format!("令牌 · {}", self.name)
    }

    pub fn scope_names(&self) -> Vec<&'static str> {
        let mut scopes = vec!["status"];
        if self.allow_notify {
            scopes.push("notify");
        }
        if self.allow_calendar_create {
            scopes.push("calendar_create");
        }
        if self.allow_todo_add {
            scopes.push("todo_add");
        }
        if self.allow_todo_manage {
            scopes.push("todo_add_batch");
            scopes.push("todo_list");
            scopes.push("todo_complete");
            scopes.push("todo_undo_batch");
        }
        scopes
    }
}

/// 内置保留的令牌标识（设置端创建自定义令牌与 CLI 按名解析共用同一套保留集，禁止新建同名自定义令牌）。
pub const RESERVED_SCOPED_TOKEN_NAMES: &[&str] = &[
    "api", "local", "default", "script", "notify", "mcp", "hook",
];

pub fn is_reserved_scoped_token_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    RESERVED_SCOPED_TOKEN_NAMES.contains(&lower.as_str())
}

fn normalize_scoped_token_syntax(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect::<String>()
        .to_ascii_lowercase();
    if cleaned.is_empty() || cleaned == "hook" {
        return None;
    }
    Some(cleaned)
}

pub fn sanitize_scoped_token_name(raw: &str) -> Option<String> {
    let cleaned = normalize_scoped_token_syntax(raw)?;
    if is_reserved_scoped_token_name(&cleaned) {
        return None;
    }
    Some(cleaned)
}

pub fn local_date_and_weekday() -> (String, &'static str) {
    use chrono::Datelike;
    let now_local = chrono::Local::now();
    let wd = pawkit_plugin_calendar::zh_weekday(now_local.weekday());
    (now_local.format("%Y-%m-%d").to_string(), wd)
}

const MAX_EXTERNAL_AUDIT_LOG_BYTES: u64 = 256 * 1024;

fn sanitize_audit_token(raw: &str, max_len: usize) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_' | ':' | '.'))
        .take(max_len)
        .collect();
    if cleaned.is_empty() {
        "-".to_owned()
    } else {
        cleaned
    }
}

/// 将外部 API / MCP 脱敏诊断记录追加至 `diagnostics/external-api.log`：
/// 仅记录时间、通道、令牌名、动作名、成功状态、错误码与耗时，严禁记录任何正文、标题或密钥。
pub fn append_external_api_audit_log_at(
    log_path: &Path,
    transport: &str,
    token_id: &str,
    action: &str,
    ok: bool,
    error_code: Option<&str>,
    elapsed_ms: u128,
) {
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(meta) = std::fs::metadata(log_path) {
        if meta.len() >= MAX_EXTERNAL_AUDIT_LOG_BYTES {
            let prev = log_path.with_file_name("external-api.previous.log");
            let _ = std::fs::remove_file(&prev);
            let _ = std::fs::rename(log_path, &prev);
        }
    }
    let ts = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%:z");
    let tr = sanitize_audit_token(transport, 24);
    let tk = sanitize_audit_token(token_id, 48);
    let act = sanitize_audit_token(action, 48);
    let code = error_code
        .map(|c| sanitize_audit_token(c, 48))
        .unwrap_or_else(|| "-".to_owned());
    let line = format!(
        "{ts} transport={tr} token={tk} action={act} ok={ok} code={code} elapsed_ms={elapsed_ms}\n"
    );
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

pub(crate) fn record_external_api_audit(
    transport: &str,
    token_id: &str,
    action: &str,
    ok: bool,
    error_code: Option<&str>,
    elapsed_ms: u128,
) {
    if cfg!(test) {
        return;
    }
    let path = config_dir().join("diagnostics").join("external-api.log");
    append_external_api_audit_log_at(&path, transport, token_id, action, ok, error_code, elapsed_ms);
}

#[derive(Clone, Debug)]
pub enum SyncApiCommand {
    TodoAdd {
        token_id: String,
        source_label: String,
        title: String,
        request_key: Option<String>,
        due_date: Option<String>,
        remind_time: Option<String>,
    },
    TodoAddBatch {
        token_id: String,
        source_label: String,
        items: Vec<crate::config::ExternalTodoInput>,
        request_key: Option<String>,
    },
    TodoList {
        view: String,
        offset: usize,
        limit: usize,
    },
    TodoComplete {
        token_id: String,
        source_label: String,
        id: String,
    },
    TodoUndoBatch {
        token_id: String,
        source_label: String,
        batch_id: String,
    },
    CalendarCreate {
        token_id: String,
        source_label: String,
        title: String,
        date: Option<String>,
        start_time: Option<String>,
        end_time: Option<String>,
        start: Option<String>,
        end: Option<String>,
        timezone: Option<String>,
        all_day: bool,
        location: String,
        remind_before_minutes: Option<i32>,
        request_key: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub struct SyncApiReply {
    pub ok: bool,
    pub action: &'static str,
    pub request_key: Option<String>,
    pub result: Option<Value>,
    pub error_code: Option<&'static str>,
    pub error_message: Option<String>,
}

impl SyncApiReply {
    pub fn success(action: &'static str, request_key: Option<String>, result: Value) -> Self {
        Self {
            ok: true,
            action,
            request_key,
            result: Some(result),
            error_code: None,
            error_message: None,
        }
    }

    pub fn failure(
        action: &'static str,
        request_key: Option<String>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            ok: false,
            action,
            request_key,
            result: None,
            error_code: Some(code),
            error_message: Some(message.into()),
        }
    }

    pub fn to_json(&self) -> Value {
        if self.ok {
            let mut obj = serde_json::Map::new();
            obj.insert("api_version".into(), json!(PROTOCOL_VERSION));
            obj.insert("ok".into(), json!(true));
            obj.insert("action".into(), json!(self.action));
            if let Some(rk) = &self.request_key {
                obj.insert("request_key".into(), json!(rk));
            }
            if let Some(res) = &self.result {
                obj.insert("result".into(), res.clone());
            }
            Value::Object(obj)
        } else {
            let code = self.error_code.unwrap_or("INTERNAL_ERROR");
            let msg = self.error_message.as_deref().unwrap_or("操作失败");
            let (local_date, local_weekday) = local_date_and_weekday();
            let mut obj = serde_json::Map::new();
            obj.insert("api_version".into(), json!(PROTOCOL_VERSION));
            obj.insert("ok".into(), json!(false));
            obj.insert("action".into(), json!(self.action));
            if let Some(rk) = &self.request_key {
                obj.insert("request_key".into(), json!(rk));
            }
            obj.insert("local_date".into(), json!(local_date));
            obj.insert("local_weekday".into(), json!(local_weekday));
            obj.insert(
                "error".into(),
                json!({ "code": code, "message": msg }),
            );
            Value::Object(obj)
        }
    }
}

pub struct PendingSyncCall {
    pub cmd: SyncApiCommand,
    pub reply_tx: std::sync::mpsc::SyncSender<SyncApiReply>,
}

pub(crate) enum DispatchPlan {
    Immediate {
        response: Value,
        should_wake: bool,
        audit_token: String,
        audit_action: &'static str,
    },
    SyncCall {
        cmd: Box<SyncApiCommand>,
        action: &'static str,
        request_key: Option<String>,
        audit_token: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeServerSnapshot {
    pub running: bool,
    pub bind_addr: String,
    pub token: String,
    pub script_notify_token: String,
    pub mcp_token: String,
    pub scoped_tokens: Vec<ScopedTokenRecord>,
    pub external_api_enabled: bool,
    pub mcp_enabled: bool,
    pub error: Option<String>,
}

/// 本地通知服务分权鉴权配置：
/// - `api_token`（`notice-api-token.txt`）：兼容旧版升级沿用的主令牌，仅保留历史已授予的 `status` / `notify` / `status_update` / `status_clear` / `pet_signal` 能力，不自动扩大待办与日程读写权限（AI-03）；
/// - `script_notify_token`（`notice-script-token.txt`）：仅允许 `status`/`notify`，专供构建与自动化脚本；
/// - `mcp_token`（`notice-mcp-token.txt`）：专供 AI 客户端（Codex 等），受 `mcp_enabled` 与分项开关控制；
/// - `scoped_tokens`（`notice-scoped-tokens.json`）：用户显式授权的命名分权令牌（可独立勾选待办/日程读写权限、暂停、轮换、撤销）；
/// - `hook_token`（仅写入 `ai-hook-bridge.json`）：仅允许 `ai_session`，专供 `pawkit.exe --ai-hook`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeServerAuth {
    pub api_token: String,
    pub script_notify_token: String,
    pub mcp_token: String,
    pub hook_token: String,
    pub external_api_enabled: bool,
    pub mcp_enabled: bool,
    pub mcp_allow_notify: bool,
    pub mcp_allow_calendar_create: bool,
    pub mcp_allow_todo_add: bool,
    pub mcp_allow_todo_manage: bool,
    pub hook_enabled: bool,
    pub scoped_tokens: Vec<ScopedTokenRecord>,
}

impl NoticeServerAuth {
    pub fn for_api_token(api_token: String) -> Self {
        Self {
            api_token,
            script_notify_token: generate_hex_token(),
            mcp_token: generate_hex_token(),
            hook_token: generate_hex_token(),
            external_api_enabled: true,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: false,
            scoped_tokens: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpServerPolicy {
    pub enabled: bool,
    pub allow_notify: bool,
    pub allow_calendar_create: bool,
    pub allow_todo_add: bool,
    pub allow_todo_manage: bool,
}

/// 生成使用 `%LOCALAPPDATA%\Pawkit\bin\pawkit-ctl.exe` 的零 Token PowerShell CLI 示例片段。
pub fn build_powershell_ctl_snippet(
    ctl_path: &Path,
    token_name: Option<&str>,
    english: bool,
) -> String {
    let escaped = ctl_path.to_string_lossy().replace('\'', "''");
    let token_flag = match token_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!(" --token-name '{name}'"),
        None => " --profile script".to_owned(),
    };
    let (title, body) = if english {
        ("Build Complete", "Portable archive is ready for QA")
    } else {
        ("发布构建", "便携版打包完成，可验收")
    };
    format!(
        "$ctl = '{escaped}'\n\
         & $ctl status{token_flag} --json | ConvertFrom-Json\n\
         & $ctl notify --title '{title}' --body '{body}'{token_flag} --json | ConvertFrom-Json"
    )
}

/// 生成适用于 Windows PowerShell 5.1 / 7 的零 Token 通知脚本片段（仅使用 `notify` 专用令牌，不读取 `ai-hook-bridge.json`）。
pub fn build_powershell_notify_snippet(bind_addr: &str, script_token: &str, english: bool) -> String {
    let port = bind_addr
        .rsplit(':')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p >= 1024)
        .unwrap_or(DEFAULT_NOTICE_PORT);
    let token_placeholder = if script_token.trim().is_empty() {
        "<script_notify_token>"
    } else {
        script_token.trim()
    };
    let (sample_title, sample_body) = if english {
        ("Build Complete", "All tests passed")
    } else {
        ("构建完成", "全部测试已通过")
    };
    format!(
        "function Send-PawkitNotice {{\n\
         \x20   param([string]$Title, [string]$Body = '')\n\
         \x20   $payload = @{{ version = 1; token = '{token_placeholder}'; method = 'notify'; title = $Title; body = $Body }} | ConvertTo-Json -Compress\n\
         \x20   $bytes = [System.Text.Encoding]::UTF8.GetBytes($payload + \"`n\")\n\
         \x20   $tcp = New-Object System.Net.Sockets.TcpClient('127.0.0.1', {port})\n\
         \x20   try {{\n\
         \x20       $s = $tcp.GetStream(); $s.ReadTimeout = 2000; $s.WriteTimeout = 2000\n\
         \x20       $s.Write($bytes, 0, $bytes.Length); $s.Flush()\n\
         \x20       ([System.IO.StreamReader]::new($s, [System.Text.Encoding]::UTF8)).ReadLine()\n\
         \x20   }} finally {{ $tcp.Close() }}\n\
         }}\n\
         Send-PawkitNotice -Title '{sample_title}' -Body '{sample_body}'"
    )
}

pub fn set_ui_snapshot(ctx: &egui::Context, snap: NoticeServerSnapshot) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(UI_SNAPSHOT_KEY), snap));
}

pub fn ui_snapshot(ctx: &egui::Context) -> NoticeServerSnapshot {
    ctx.data(|d| d.get_temp::<NoticeServerSnapshot>(egui::Id::new(UI_SNAPSHOT_KEY)))
        .unwrap_or_default()
}

/// 常数时间比较令牌，防止时序侧信道。
pub fn constant_time_eq(expected: &str, provided: &str) -> bool {
    let eb = expected.as_bytes();
    let pb = provided.as_bytes();
    if eb.len() != pb.len() || eb.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in eb.iter().zip(pb.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// 生成 32 字符小写十六进制随机令牌（128 位熵）。
pub fn generate_hex_token() -> String {
    let mut bytes = [0u8; 16];
    fill_random_bytes(&mut bytes);
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(windows)]
fn fill_random_bytes(out: &mut [u8]) {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(
            h_algorithm: *mut core::ffi::c_void,
            pb_buffer: *mut u8,
            cb_buffer: u32,
            dw_flags: u32,
        ) -> i32;
    }
    let status = unsafe {
        BCryptGenRandom(
            core::ptr::null_mut(),
            out.as_mut_ptr(),
            out.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        fallback_random_bytes(out);
    }
}

#[cfg(not(windows))]
fn fill_random_bytes(out: &mut [u8]) {
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(out).is_ok() {
            return;
        }
    }
    fallback_random_bytes(out);
}

fn fallback_random_bytes(out: &mut [u8]) {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut idx = 0;
    while idx < out.len() {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        );
        h.write_usize(idx);
        let v = h.finish().to_le_bytes();
        for b in v {
            if idx >= out.len() {
                break;
            }
            out[idx] = b;
            idx += 1;
        }
    }
}

fn valid_hex_token(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 在 Windows 上为敏感令牌文件收紧受保护 NTFS DACL（仅文件所有者与 SYSTEM 具备访问权限，移除继承的其他本地账户读权）。
#[cfg(windows)]
fn restrict_file_to_current_user(path: &Path) {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    const SDDL_REVISION_1: u32 = 1;
    const SE_FILE_OBJECT: u32 = 1;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            string_sd: *const u16,
            sd_revision: u32,
            sd: *mut *mut c_void,
            sd_size: *mut u32,
        ) -> i32;
        fn GetSecurityDescriptorDacl(
            sd: *mut c_void,
            dacl_present: *mut i32,
            dacl: *mut *mut c_void,
            dacl_defaulted: *mut i32,
        ) -> i32;
        fn SetNamedSecurityInfoW(
            object_name: *mut u16,
            object_type: u32,
            security_info: u32,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut c_void,
            sacl: *mut c_void,
        ) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(hmem: *mut c_void) -> *mut c_void;
    }

    let mut path_w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // D:P(A;;FA;;;OW)(A;;FA;;;SY) -> Protected DACL: Owner + SYSTEM Full Access only
    let sddl_w: Vec<u16> = "D:P(A;;FA;;;OW)(A;;FA;;;SY)"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        let mut sd: *mut c_void = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        ) == 0
            || sd.is_null()
        {
            return;
        }
        let mut present: i32 = 0;
        let mut defaulted: i32 = 0;
        let mut dacl: *mut c_void = std::ptr::null_mut();
        if GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) != 0
            && present != 0
            && !dacl.is_null()
        {
            let _ = SetNamedSecurityInfoW(
                path_w.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null_mut(),
            );
        }
        let _ = LocalFree(sd);
    }
}

#[cfg(not(windows))]
fn restrict_file_to_current_user(_path: &Path) {}

pub fn load_or_create_token_at(path: &Path) -> String {
    if let Ok(raw) = std::fs::read_to_string(path) {
        let trimmed = raw.trim();
        if valid_hex_token(trimmed) {
            restrict_file_to_current_user(path);
            return trimmed.to_ascii_lowercase();
        }
    }
    let token = generate_hex_token();
    if atomic_write(path, token.as_bytes()).is_ok() {
        restrict_file_to_current_user(path);
    }
    token
}

pub fn regenerate_token_at(path: &Path) -> Result<String, String> {
    let token = generate_hex_token();
    atomic_write(path, token.as_bytes()).map_err(|e| format!("保存令牌失败：{e}"))?;
    restrict_file_to_current_user(path);
    Ok(token)
}

#[derive(Serialize, Deserialize)]
struct HookBridgeEndpoint {
    port: u16,
    token: String,
}

fn hook_bridge_endpoint_path() -> PathBuf {
    pawkit_core::fs_util::config_dir().join("ai-hook-bridge.json")
}

pub fn write_hook_bridge_endpoint_at(path: &Path, port: u16, token: &str) {
    let tok = token.trim().to_ascii_lowercase();
    if port == 0 || !valid_hex_token(&tok) {
        return;
    }
    let payload = HookBridgeEndpoint { port, token: tok };
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        if pawkit_core::fs_util::atomic_write(path, &bytes).is_ok() {
            restrict_file_to_current_user(path);
        }
    }
}

pub fn write_hook_bridge_endpoint(port: u16, token: &str) {
    write_hook_bridge_endpoint_at(&hook_bridge_endpoint_path(), port, token);
}

pub fn read_hook_bridge_endpoint_at(path: &Path) -> Option<(u16, String)> {
    let raw = std::fs::read_to_string(path).ok()?;
    let ep: HookBridgeEndpoint = serde_json::from_str(raw.trim()).ok()?;
    let tok = ep.token.trim().to_ascii_lowercase();
    if ep.port == 0 || !valid_hex_token(&tok) {
        return None;
    }
    Some((ep.port, tok))
}

pub fn read_hook_bridge_endpoint() -> Option<(u16, String)> {
    read_hook_bridge_endpoint_at(&hook_bridge_endpoint_path())
}

pub fn remove_hook_bridge_endpoint_at(path: &Path) {
    let _ = std::fs::remove_file(path);
}

pub fn remove_hook_bridge_endpoint() {
    remove_hook_bridge_endpoint_at(&hook_bridge_endpoint_path());
}

/// 将归一化后的外部 Hook 载荷编码为本地 `NoticeServer` NDJSON 请求帧。
pub fn format_ai_hook_forward_frame(
    token: &str,
    fwd: &pawkit_plugin_ai_sessions::NormalizedHookForward,
) -> Option<Vec<u8>> {
    let mut frame = serde_json::to_vec(&json!({
        "version": PROTOCOL_VERSION,
        "token": token,
        "source": format!("ai-hook:{}", fwd.provider.id_str()),
        "method": "ai_session",
        "provider": fwd.provider.id_str(),
        "thread_id": fwd.thread_id,
        "turn_id": fwd.turn_id,
        "event": fwd.event,
        "title": fwd.title,
        "cwd": fwd.cwd,
        "reason": fwd.reason,
        "notice": fwd.notice,
    }))
    .ok()?;
    frame.push(b'\n');
    Some(frame)
}

#[derive(Deserialize)]
struct RawRequest {
    version: u8,
    token: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(flatten)]
    action: RawAction,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RawTodoBatchItem {
    pub title: String,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub remind_time: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
pub(crate) enum RawAction {
    Status,
    Notify {
        #[serde(default)]
        id: Option<String>,
        title: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        category: Option<String>,
    },
    TodoAdd {
        title: String,
        #[serde(default)]
        request_key: Option<String>,
        #[serde(default)]
        due_date: Option<String>,
        #[serde(default)]
        remind_time: Option<String>,
    },
    TodoAddBatch {
        items: Vec<RawTodoBatchItem>,
        #[serde(default)]
        request_key: Option<String>,
    },
    TodoList {
        #[serde(default)]
        view: Option<String>,
        #[serde(default)]
        offset: Option<usize>,
        #[serde(default)]
        limit: Option<usize>,
    },
    TodoComplete {
        id: String,
    },
    TodoUndoBatch {
        batch_id: String,
    },
    CalendarCreate {
        title: String,
        #[serde(default)]
        date: Option<String>,
        #[serde(default)]
        start_time: Option<String>,
        #[serde(default)]
        end_time: Option<String>,
        #[serde(default)]
        start: Option<String>,
        #[serde(default)]
        end: Option<String>,
        #[serde(default)]
        timezone: Option<String>,
        #[serde(default)]
        all_day: Option<bool>,
        #[serde(default)]
        location: Option<String>,
        #[serde(default)]
        remind_before_minutes: Option<i32>,
        #[serde(default)]
        request_key: Option<String>,
    },
    StatusUpdate {
        id: String,
        text: String,
        #[serde(default)]
        tone: Option<String>,
        #[serde(default)]
        ttl_seconds: Option<u64>,
    },
    StatusClear {
        id: String,
    },
    PetSignal {
        signal: String,
    },
    AiSession {
        #[serde(default)]
        provider: Option<String>,
        thread_id: String,
        #[serde(default)]
        turn_id: Option<String>,
        event: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        notice: Option<pawkit_plugin_ai_sessions::SessionNotice>,
    },
}

fn sanitize_optional_field(raw: Option<String>, max_chars: usize) -> Option<String> {
    let cleaned: String = raw?.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.chars().take(max_chars).collect())
    }
}

/// 将外部传入的结果卡文本严格归一化为纯文本（剥离控制字符、双向覆盖符与 Markdown 链接目标，防钓鱼渲染）。
fn sanitize_plain_notice_text(raw: &str, max_chars: usize) -> String {
    let mut input = raw.trim();
    let mut out = String::with_capacity(input.len().min(max_chars * 4));
    while !input.is_empty() {
        if input.starts_with('[') {
            if let Some(end_label) = input.find("](") {
                if let Some(end_url) = input[end_label + 2..].find(')') {
                    out.extend(input[1..end_label].chars().filter(|ch| {
                        !ch.is_control()
                            && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    }));
                    input = &input[end_label + 3 + end_url..];
                    continue;
                }
            }
        }
        let Some(ch) = input.chars().next() else {
            break;
        };
        input = &input[ch.len_utf8()..];
        if !ch.is_control() && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push(' ');
        }
    }
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MatchedToken {
    Api,
    ScriptNotify,
    Mcp,
    HookBridge,
    Named(ScopedTokenRecord),
}

impl MatchedToken {
    fn token_id(&self) -> String {
        match self {
            Self::Api => "api".to_owned(),
            Self::ScriptNotify => "script".to_owned(),
            Self::Mcp => "mcp".to_owned(),
            Self::HookBridge => "hook".to_owned(),
            Self::Named(rec) => rec.token_id(),
        }
    }

    fn source_label(&self) -> String {
        match self {
            Self::Api => "本地接口".to_owned(),
            Self::ScriptNotify => "构建脚本".to_owned(),
            Self::Mcp => "Codex / MCP".to_owned(),
            Self::HookBridge => "AI Hook".to_owned(),
            Self::Named(rec) => rec.source_label(),
        }
    }

    fn is_paused(&self) -> bool {
        matches!(self, Self::Named(rec) if rec.paused)
    }

    fn allows_action(&self, auth: &NoticeServerAuth, action: &RawAction) -> bool {
        match self {
            Self::HookBridge => matches!(action, RawAction::AiSession { .. }),
            Self::ScriptNotify => matches!(action, RawAction::Status | RawAction::Notify { .. }),
            Self::Mcp => match action {
                RawAction::Status => true,
                RawAction::Notify { .. } => auth.mcp_allow_notify,
                RawAction::CalendarCreate { .. } => auth.mcp_allow_calendar_create,
                RawAction::TodoAdd { .. } => auth.mcp_allow_todo_add,
                RawAction::TodoAddBatch { .. }
                | RawAction::TodoList { .. }
                | RawAction::TodoComplete { .. }
                | RawAction::TodoUndoBatch { .. } => auth.mcp_allow_todo_manage,
                _ => false,
            },
            Self::Named(rec) => {
                if rec.paused {
                    return false;
                }
                match action {
                    RawAction::Status => true,
                    RawAction::Notify { .. } => rec.allow_notify,
                    RawAction::CalendarCreate { .. } => rec.allow_calendar_create,
                    RawAction::TodoAdd { .. } => rec.allow_todo_add,
                    RawAction::TodoAddBatch { .. }
                    | RawAction::TodoList { .. }
                    | RawAction::TodoComplete { .. }
                    | RawAction::TodoUndoBatch { .. } => rec.allow_todo_manage,
                    _ => false,
                }
            }
            Self::Api => matches!(
                action,
                RawAction::Status
                    | RawAction::Notify { .. }
                    | RawAction::StatusUpdate { .. }
                    | RawAction::StatusClear { .. }
                    | RawAction::PetSignal { .. }
            ),
        }
    }

    fn scope_names(&self, auth: &NoticeServerAuth) -> Vec<&'static str> {
        match self {
            Self::HookBridge => vec!["ai_session"],
            Self::ScriptNotify => vec!["status", "notify"],
            Self::Mcp => {
                let mut scopes = vec!["status"];
                if auth.mcp_allow_notify {
                    scopes.push("notify");
                }
                if auth.mcp_allow_calendar_create {
                    scopes.push("calendar_create");
                }
                if auth.mcp_allow_todo_add {
                    scopes.push("todo_add");
                }
                if auth.mcp_allow_todo_manage {
                    scopes.push("todo_add_batch");
                    scopes.push("todo_list");
                    scopes.push("todo_complete");
                    scopes.push("todo_undo_batch");
                }
                scopes
            }
            Self::Named(rec) => rec.scope_names(),
            Self::Api => vec![
                "status",
                "notify",
                "status_update",
                "status_clear",
                "pet_signal",
            ],
        }
    }
}

impl RawAction {
    fn action_name(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Notify { .. } => "notify",
            Self::TodoAdd { .. } => "todo_add",
            Self::TodoAddBatch { .. } => "todo_add_batch",
            Self::TodoList { .. } => "todo_list",
            Self::TodoComplete { .. } => "todo_complete",
            Self::TodoUndoBatch { .. } => "todo_undo_batch",
            Self::CalendarCreate { .. } => "calendar_create",
            Self::StatusUpdate { .. } => "status_update",
            Self::StatusClear { .. } => "status_clear",
            Self::PetSignal { .. } => "pet_signal",
            Self::AiSession { .. } => "ai_session",
        }
    }
}

pub(crate) struct ServerShared {
    auth: NoticeServerAuth,
    events: VecDeque<NoticeApiEvent>,
    rate_log: HashMap<String, VecDeque<Instant>>,
    write_rate_log: HashMap<String, VecDeque<Instant>>,
}

impl ServerShared {
    fn new(auth: NoticeServerAuth) -> Self {
        Self {
            auth,
            events: VecDeque::new(),
            rate_log: HashMap::new(),
            write_rate_log: HashMap::new(),
        }
    }

    fn match_token(&self, provided: &str) -> Option<MatchedToken> {
        let trimmed = provided.trim();
        let is_api = constant_time_eq(&self.auth.api_token, trimmed);
        let is_script = constant_time_eq(&self.auth.script_notify_token, trimmed);
        let is_mcp = constant_time_eq(&self.auth.mcp_token, trimmed);
        let is_hook = constant_time_eq(&self.auth.hook_token, trimmed);
        let mut matched_named: Option<ScopedTokenRecord> = None;
        for rec in &self.auth.scoped_tokens {
            if constant_time_eq(&rec.token, trimmed) && matched_named.is_none() {
                matched_named = Some(rec.clone());
            }
        }
        if is_hook {
            Some(MatchedToken::HookBridge)
        } else if let Some(rec) = matched_named {
            Some(MatchedToken::Named(rec))
        } else if is_mcp {
            Some(MatchedToken::Mcp)
        } else if is_script {
            Some(MatchedToken::ScriptNotify)
        } else if is_api {
            Some(MatchedToken::Api)
        } else {
            None
        }
    }

    pub(crate) fn verify_mcp_bearer(&self, bearer: &str) -> Result<String, (u16, &'static str)> {
        let role = self.match_token(bearer);
        match role {
            Some(MatchedToken::Mcp) => {
                if !self.auth.mcp_enabled {
                    return Err((403, "feature_disabled"));
                }
                Ok("mcp".to_owned())
            }
            Some(MatchedToken::Named(rec)) => {
                if !self.auth.mcp_enabled {
                    return Err((403, "feature_disabled"));
                }
                if rec.paused {
                    return Err((403, "permission_denied"));
                }
                Ok(rec.token_id())
            }
            _ => Err((401, "unauthorized")),
        }
    }

    fn prune_rate_log(&mut self, now: Instant) {
        self.rate_log.retain(|_, queue| {
            while queue
                .front()
                .is_some_and(|t| now.saturating_duration_since(*t) >= RATE_WINDOW)
            {
                queue.pop_front();
            }
            !queue.is_empty()
        });
    }

    fn check_rate_limit(&mut self, source: &str, now: Instant) -> bool {
        self.prune_rate_log(now);
        if !self.rate_log.contains_key(source) && self.rate_log.len() >= MAX_RATE_LOG_SOURCES {
            if let Some(oldest_key) = self
                .rate_log
                .iter()
                .min_by_key(|(_, q)| q.back().copied())
                .map(|(k, _)| k.clone())
            {
                self.rate_log.remove(&oldest_key);
            }
        }
        let queue = self.rate_log.entry(source.to_string()).or_default();
        if queue.len() >= MAX_REQ_PER_SOURCE_WINDOW {
            return false;
        }
        queue.push_back(now);
        true
    }

    fn check_write_rate_limit(&mut self, token_id: &str, now: Instant) -> bool {
        self.write_rate_log.retain(|_, queue| {
            while queue
                .front()
                .is_some_and(|t| now.saturating_duration_since(*t) >= WRITE_RATE_WINDOW)
            {
                queue.pop_front();
            }
            !queue.is_empty()
        });
        let queue = self.write_rate_log.entry(token_id.to_string()).or_default();
        if queue.len() >= MAX_WRITES_PER_TOKEN_WINDOW {
            return false;
        }
        queue.push_back(now);
        true
    }

    fn push_event(&mut self, ev: NoticeApiEvent) {
        if self.events.len() >= MAX_QUEUED_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(ev);
    }

    pub(crate) fn plan_mcp_action(
        &mut self,
        bearer: &str,
        action: RawAction,
        now: Instant,
    ) -> DispatchPlan {
        self.plan_request(
            RawRequest {
                version: PROTOCOL_VERSION,
                token: bearer.to_string(),
                source: Some("mcp".into()),
                action,
            },
            now,
        )
    }

    fn plan_request(&mut self, req: RawRequest, now: Instant) -> DispatchPlan {
        let act_name = req.action.action_name();
        let (local_date, local_weekday) = local_date_and_weekday();
        if req.version != PROTOCOL_VERSION {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "error": "unsupported_version",
                    "error_code": "UNSUPPORTED_VERSION",
                    "local_date": local_date,
                    "local_weekday": local_weekday
                }),
                should_wake: false,
                audit_token: "unknown".to_owned(),
                audit_action: act_name,
            };
        }
        let Some(role) = self.match_token(&req.token) else {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "error": "unauthorized",
                    "error_code": "UNAUTHORIZED",
                    "local_date": local_date,
                    "local_weekday": local_weekday
                }),
                should_wake: false,
                audit_token: "unauthorized".to_owned(),
                audit_action: act_name,
            };
        };
        let token_id = role.token_id();
        let source_label = role.source_label();
        let feature_enabled = match &role {
            MatchedToken::HookBridge => self.auth.hook_enabled,
            MatchedToken::Mcp => self.auth.mcp_enabled,
            MatchedToken::ScriptNotify | MatchedToken::Api => self.auth.external_api_enabled,
            MatchedToken::Named(_) => self.auth.external_api_enabled || self.auth.mcp_enabled,
        };
        if !feature_enabled {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "error": "feature_disabled",
                    "error_code": "FEATURE_DISABLED",
                    "local_date": local_date,
                    "local_weekday": local_weekday
                }),
                should_wake: false,
                audit_token: token_id,
                audit_action: act_name,
            };
        }
        if role.is_paused() || !role.allows_action(&self.auth, &req.action) {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "error": "permission_denied",
                    "error_code": "PERMISSION_DENIED",
                    "local_date": local_date,
                    "local_weekday": local_weekday
                }),
                should_wake: false,
                audit_token: token_id,
                audit_action: act_name,
            };
        }
        let source = req
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .unwrap_or("default");
        let rate_key = format!("{token_id}:{source}");
        if !self.check_rate_limit(&rate_key, now) {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "error": "rate_limited",
                    "error_code": "RATE_LIMITED",
                    "local_date": local_date,
                    "local_weekday": local_weekday
                }),
                should_wake: false,
                audit_token: token_id,
                audit_action: act_name,
            };
        }
        if matches!(
            req.action,
            RawAction::TodoAdd { .. }
                | RawAction::TodoAddBatch { .. }
                | RawAction::TodoComplete { .. }
                | RawAction::TodoUndoBatch { .. }
                | RawAction::CalendarCreate { .. }
        ) && !self.check_write_rate_limit(&token_id, now)
        {
            return DispatchPlan::Immediate {
                response: json!({
                    "api_version": PROTOCOL_VERSION,
                    "ok": false,
                    "local_date": local_date,
                    "local_weekday": local_weekday,
                    "error": {
                        "code": "RATE_LIMITED",
                        "message": "外部写入过于频繁（每分钟上限 10 次），请稍后再试。"
                    }
                }),
                should_wake: false,
                audit_token: token_id,
                audit_action: act_name,
            };
        }
        match req.action {
            RawAction::Status => {
                use chrono::Datelike;
                let now_local = chrono::Local::now();
                let wd = pawkit_plugin_calendar::zh_weekday(now_local.weekday());
                let scopes = role.scope_names(&self.auth);
                DispatchPlan::Immediate {
                    response: json!({
                        "api_version": PROTOCOL_VERSION,
                        "ok": true,
                        "action": "status",
                        "version": PROTOCOL_VERSION,
                        "app": "pawkit",
                        "app_version": env!("CARGO_PKG_VERSION"),
                        "role": token_id,
                        "scopes": scopes,
                        "local_date": now_local.format("%Y-%m-%d").to_string(),
                        "local_weekday": wd,
                        "local_utc_offset": now_local.format("%:z").to_string(),
                    }),
                    should_wake: false,
                    audit_token: token_id,
                    audit_action: "status",
                }
            }
            RawAction::TodoAdd {
                title,
                request_key,
                due_date,
                remind_time,
            } => {
                let rk = sanitize_optional_field(request_key, 128);
                DispatchPlan::SyncCall {
                    action: "todo_add",
                    request_key: rk.clone(),
                    audit_token: token_id.clone(),
                    cmd: Box::new(SyncApiCommand::TodoAdd {
                        token_id,
                        source_label,
                        title,
                        request_key: rk,
                        due_date,
                        remind_time,
                    }),
                }
            }
            RawAction::TodoAddBatch { items, request_key } => {
                let rk = sanitize_optional_field(request_key, 128);
                let converted: Vec<crate::config::ExternalTodoInput> = items
                    .into_iter()
                    .map(|it| crate::config::ExternalTodoInput {
                        title: it.title,
                        due_date: it.due_date,
                        remind_time: it.remind_time,
                    })
                    .collect();
                DispatchPlan::SyncCall {
                    action: "todo_add_batch",
                    request_key: rk.clone(),
                    audit_token: token_id.clone(),
                    cmd: Box::new(SyncApiCommand::TodoAddBatch {
                        token_id,
                        source_label,
                        items: converted,
                        request_key: rk,
                    }),
                }
            }
            RawAction::TodoList {
                view,
                offset,
                limit,
            } => DispatchPlan::SyncCall {
                action: "todo_list",
                request_key: None,
                audit_token: token_id,
                cmd: Box::new(SyncApiCommand::TodoList {
                    view: view.unwrap_or_else(|| "all".to_owned()),
                    offset: offset.unwrap_or(0),
                    limit: limit.unwrap_or(20),
                }),
            },
            RawAction::TodoComplete { id } => DispatchPlan::SyncCall {
                action: "todo_complete",
                request_key: None,
                audit_token: token_id.clone(),
                cmd: Box::new(SyncApiCommand::TodoComplete {
                    token_id,
                    source_label,
                    id,
                }),
            },
            RawAction::TodoUndoBatch { batch_id } => DispatchPlan::SyncCall {
                action: "todo_undo_batch",
                request_key: None,
                audit_token: token_id.clone(),
                cmd: Box::new(SyncApiCommand::TodoUndoBatch {
                    token_id,
                    source_label,
                    batch_id,
                }),
            },
            RawAction::CalendarCreate {
                title,
                date,
                start_time,
                end_time,
                start,
                end,
                timezone,
                all_day,
                location,
                remind_before_minutes,
                request_key,
            } => {
                let rk = sanitize_optional_field(request_key, 128);
                DispatchPlan::SyncCall {
                    action: "calendar_create",
                    request_key: rk.clone(),
                    audit_token: token_id.clone(),
                    cmd: Box::new(SyncApiCommand::CalendarCreate {
                        token_id,
                        source_label,
                        title,
                        date,
                        start_time,
                        end_time,
                        start,
                        end,
                        timezone,
                        all_day: all_day.unwrap_or(false),
                        location: location.unwrap_or_default(),
                        remind_before_minutes,
                        request_key: rk,
                    }),
                }
            }
            RawAction::Notify {
                id,
                title,
                body,
                category,
            } => {
                let clean_title = sanitize_plain_notice_text(&title, 240);
                if clean_title.is_empty() {
                    return DispatchPlan::Immediate {
                        response: json!({
                            "api_version": PROTOCOL_VERSION,
                            "ok": false,
                            "error": "invalid_title",
                            "error_code": "INVALID_ARGUMENT",
                            "local_date": local_date,
                            "local_weekday": local_weekday
                        }),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "notify",
                    };
                }
                let clean_body = body
                    .as_deref()
                    .map(|b| sanitize_plain_notice_text(b, 1024))
                    .unwrap_or_default();
                let id = id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("notice-{}", now.elapsed().as_nanos()));
                let category = category
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 48)
                    .unwrap_or("agent")
                    .to_string();
                let card_id = id.clone();
                self.push_event(NoticeApiEvent::Notify {
                    id,
                    title: clean_title,
                    body: clean_body,
                    category,
                    token_id: token_id.clone(),
                    source_label: source_label.clone(),
                });
                DispatchPlan::Immediate {
                    response: json!({
                        "api_version": PROTOCOL_VERSION,
                        "ok": true,
                        "action": "notify",
                        "result": {
                            "state": "accepted",
                            "id": card_id,
                            "source": source_label
                        }
                    }),
                    should_wake: true,
                    audit_token: token_id,
                    audit_action: "notify",
                }
            }
            RawAction::StatusUpdate {
                id,
                text,
                tone,
                ttl_seconds,
            } => {
                let id = id.trim();
                let text = text.trim();
                if id.is_empty() || id.len() > 128 || text.is_empty() || text.len() > 120 {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_status", "local_date": local_date, "local_weekday": local_weekday}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "status_update",
                    };
                }
                let ttl = ttl_seconds.unwrap_or(60).clamp(2, 600);
                self.push_event(NoticeApiEvent::StatusUpdate {
                    id: id.to_string(),
                    text: text.to_string(),
                    tone: NoticeTone::parse(tone.as_deref()),
                    ttl_seconds: ttl,
                });
                DispatchPlan::Immediate {
                    response: json!({"ok": true}),
                    should_wake: true,
                    audit_token: token_id,
                    audit_action: "status_update",
                }
            }
            RawAction::StatusClear { id } => {
                let id = id.trim();
                if id.is_empty() || id.len() > 128 {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_id", "local_date": local_date, "local_weekday": local_weekday}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "status_clear",
                    };
                }
                self.push_event(NoticeApiEvent::StatusClear { id: id.to_string() });
                DispatchPlan::Immediate {
                    response: json!({"ok": true}),
                    should_wake: true,
                    audit_token: token_id,
                    audit_action: "status_clear",
                }
            }
            RawAction::PetSignal { signal } => {
                let Some(parsed) = NoticePetSignal::parse(&signal) else {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_signal", "local_date": local_date, "local_weekday": local_weekday}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "pet_signal",
                    };
                };
                self.push_event(NoticeApiEvent::PetSignal { signal: parsed });
                DispatchPlan::Immediate {
                    response: json!({"ok": true}),
                    should_wake: true,
                    audit_token: token_id,
                    audit_action: "pet_signal",
                }
            }
            RawAction::AiSession {
                provider,
                thread_id,
                turn_id,
                event,
                title,
                cwd,
                reason,
                mut notice,
            } => {
                use pawkit_plugin_ai_sessions::SessionNoticeKind as Kind;
                let provider_raw = match provider {
                    None => "codex".to_string(),
                    Some(raw) => raw.trim().to_ascii_lowercase(),
                };
                if !pawkit_plugin_ai_sessions::AgentProvider::is_known_hook_provider(&provider_raw)
                {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_provider"}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "ai_session",
                    };
                }
                let provider = pawkit_plugin_ai_sessions::AgentProvider::from_id_str(&provider_raw)
                    .map(|p| p.id_str().to_string())
                    .unwrap_or(provider_raw);
                if !crate::shell::ai_session_jump::validate_session_thread_id(&thread_id) {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_thread_id"}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "ai_session",
                    };
                }
                let event = event.trim().to_ascii_lowercase();
                if !matches!(
                    event.as_str(),
                    "turn_started"
                        | "approval_required"
                        | "question_pending"
                        | "turn_complete"
                        | "turn_aborted"
                        | "request_resolved"
                ) {
                    return DispatchPlan::Immediate {
                        response: json!({"ok": false, "error": "invalid_event"}),
                        should_wake: false,
                        audit_token: token_id,
                        audit_action: "ai_session",
                    };
                }
                let turn_id = sanitize_optional_field(turn_id, 128);
                if let Some(data) = &mut notice {
                    data.sanitize();
                    let valid = matches!((event.as_str(), data.kind),
                        ("turn_complete", Kind::Completed)
                        | ("question_pending", Kind::Question)
                        | ("approval_required", Kind::Approval)
                        | ("request_resolved", Kind::Resolved)
                        | ("turn_aborted", Kind::Interrupted | Kind::Failed)
                    );
                    if !valid || data.turn_id.as_ref().is_some_and(|id| Some(id) != turn_id.as_ref()) {
                        return DispatchPlan::Immediate {
                            response: json!({"ok": false, "error": "invalid_notice"}),
                            should_wake: false,
                            audit_token: token_id,
                            audit_action: "ai_session",
                        };
                    }
                    if thread_id.starts_with("wpn-") {
                        data.clear_all_content();
                    }
                }
                self.push_event(NoticeApiEvent::AiSessionEvent {
                    provider,
                    thread_id,
                    turn_id,
                    event,
                    title: sanitize_optional_field(title, 120),
                    cwd: sanitize_optional_field(cwd, 260),
                    reason: sanitize_optional_field(reason, 160),
                    notice,
                });
                DispatchPlan::Immediate {
                    response: json!({"ok": true}),
                    should_wake: true,
                    audit_token: token_id,
                    audit_action: "ai_session",
                }
            }
        }
    }
}

pub(crate) fn extract_audit_error_code(resp: &Value) -> Option<&str> {
    resp.pointer("/error/code")
        .and_then(Value::as_str)
        .or_else(|| resp.get("error_code").and_then(Value::as_str))
        .or_else(|| resp.get("error").and_then(Value::as_str))
}

/// 在**完全不持有 `ServerShared` 锁**的前提下执行同步命令：
/// 推入独立有界通道 → 立即调用 `wake()` 唤醒可能静默的桌面主线程 → 限时等待写盘回执，并写入脱敏诊断日志。
pub(crate) fn execute_dispatch_plan(
    plan: DispatchPlan,
    transport: &str,
    sync_tx: &std::sync::mpsc::SyncSender<PendingSyncCall>,
    wake: &(impl Fn() + ?Sized),
) -> (Value, bool) {
    let started = Instant::now();
    let (response, should_wake, audit_token, audit_action) = match plan {
        DispatchPlan::Immediate {
            response,
            should_wake,
            audit_token,
            audit_action,
        } => (response, should_wake, audit_token, audit_action),
        DispatchPlan::SyncCall {
            cmd,
            action,
            request_key,
            audit_token,
        } => {
            let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel::<SyncApiReply>(1);
            let resp = match sync_tx.try_send(PendingSyncCall { cmd: *cmd, reply_tx }) {
                Ok(()) => {
                    // 关键：必须在阻塞等待回执前立即唤醒桌面线程，避免静默窗口空等到超时！
                    wake();
                    match reply_rx.recv_timeout(SYNC_CALL_TIMEOUT) {
                        Ok(reply) => reply.to_json(),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            let has_key = request_key.is_some();
                            let msg = if has_key {
                                "等待桌面落盘回执超时；可使用相同的 request_key 安全重试。"
                            } else {
                                "等待桌面落盘回执超时且未传 request_key，写入结果未知，请先核对再决定是否重发。"
                            };
                            let mut val =
                                SyncApiReply::failure(action, request_key, "TIMEOUT", msg).to_json();
                            if !has_key {
                                if let Some(map) = val.as_object_mut() {
                                    map.insert("outcome_unknown".into(), json!(true));
                                }
                            }
                            val
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            SyncApiReply::failure(
                                action,
                                request_key,
                                "DESKTOP_OFFLINE",
                                "小兜桌面服务已退出，请打开小兜后重试。",
                            )
                            .to_json()
                        }
                    }
                }
                Err(std::sync::mpsc::TrySendError::Full(_)) => SyncApiReply::failure(
                    action,
                    request_key,
                    "BUSY",
                    "桌面写入队列已满，请稍后重试。",
                )
                .to_json(),
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => SyncApiReply::failure(
                    action,
                    request_key,
                    "DESKTOP_OFFLINE",
                    "小兜桌面服务已停止，请打开小兜后重试。",
                )
                .to_json(),
            };
            (resp, false, audit_token, action)
        }
    };
    if audit_action != "ai_session" {
        let ok = response.get("ok").and_then(Value::as_bool) == Some(true);
        let code = if ok {
            None
        } else {
            extract_audit_error_code(&response)
        };
        record_external_api_audit(
            transport,
            &audit_token,
            audit_action,
            ok,
            code,
            started.elapsed().as_millis(),
        );
    }
    (response, should_wake)
}

/// 绑定在 `127.0.0.1:<port>` 的本地通知 TCP 服务实例。
struct ActiveClientGuard(Arc<AtomicUsize>);

impl ActiveClientGuard {
    fn try_acquire(counter: &Arc<AtomicUsize>) -> Option<Self> {
        let mut cur = counter.load(Ordering::Acquire);
        loop {
            if cur >= MAX_CONCURRENT_CLIENTS {
                return None;
            }
            match counter.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Self(Arc::clone(counter))),
                Err(actual) => cur = actual,
            }
        }
    }
}

impl Drop for ActiveClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct NoticeServer {
    addr: SocketAddrV4,
    shared: Arc<Mutex<ServerShared>>,
    sync_rx: std::sync::mpsc::Receiver<PendingSyncCall>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl NoticeServer {
    pub fn start(
        port: u16,
        token: String,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::start_scoped(port, NoticeServerAuth::for_api_token(token), wake)
    }

    pub fn start_scoped(
        port: u16,
        auth: NoticeServerAuth,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|e| format!("无法监听 127.0.0.1:{port}：{e}"))?;
        let local = listener
            .local_addr()
            .map_err(|e| format!("读取监听地址失败：{e}"))?;
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, local.port());
        let shared = Arc::new(Mutex::new(ServerShared::new(auth)));
        let (sync_tx, sync_rx) = std::sync::mpsc::sync_channel::<PendingSyncCall>(MAX_PENDING_SYNC_CALLS);
        let stop = Arc::new(AtomicBool::new(false));
        let shared_bg = shared.clone();
        let stop_bg = stop.clone();
        let wake_fn = Arc::new(wake);
        let active_clients = Arc::new(AtomicUsize::new(0));
        let handle = thread::Builder::new()
            .name("pawkit-notice-api".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        if stop_bg.load(Ordering::Relaxed) {
                            break;
                        }
                        continue;
                    };
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(guard) = ActiveClientGuard::try_acquire(&active_clients) else {
                        let mut busy_stream = stream;
                        let _ = busy_stream.set_write_timeout(Some(Duration::from_millis(100)));
                        let _ = busy_stream.write_all(b"{\"ok\":false,\"error\":\"server_busy\"}\n");
                        let _ = busy_stream.flush();
                        continue;
                    };
                    let shared_conn = Arc::clone(&shared_bg);
                    let wake_conn = Arc::clone(&wake_fn);
                    let sync_tx_conn = sync_tx.clone();
                    let _ = thread::Builder::new()
                        .name("pawkit-notice-client".into())
                        .spawn(move || {
                            let _guard = guard;
                            let _ = handle_connection(
                                stream,
                                addr,
                                &shared_conn,
                                &sync_tx_conn,
                                &*wake_conn,
                            );
                        });
                }
            })
            .map_err(|e| format!("无法启动本地通知线程：{e}"))?;
        Ok(Self {
            addr,
            shared,
            sync_rx,
            stop,
            handle: Some(handle),
        })
    }

    pub fn bound_addr(&self) -> SocketAddr {
        SocketAddr::V4(self.addr)
    }

    pub fn update_auth(&self, auth: NoticeServerAuth) {
        if let Ok(mut s) = self.shared.lock() {
            s.auth = auth;
        }
    }

    pub fn drain_events(&self) -> Vec<NoticeApiEvent> {
        self.shared
            .lock()
            .map(|mut s| s.events.drain(..).collect())
            .unwrap_or_default()
    }

    /// 无锁拉取待主线程落盘的同步写入请求（绝不与 `ServerShared` 锁耦合，彻底杜绝死锁）。
    pub fn drain_sync_calls(&self) -> Vec<PendingSyncCall> {
        let mut out = Vec::new();
        while let Ok(call) = self.sync_rx.try_recv() {
            out.push(call);
        }
        out
    }
}

impl Drop for NoticeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&SocketAddr::V4(self.addr), Duration::from_millis(80));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_json_line(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + FRAME_READ_DEADLINE;
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; 2048];
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "frame_read_deadline_exceeded",
            ));
        };
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "frame_read_deadline_exceeded",
            ));
        }
        stream.set_read_timeout(Some(remaining.min(READ_TIMEOUT)))?;
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if n == 0 {
            break;
        }
        if let Some(pos) = chunk[..n].iter().position(|&b| b == b'\n') {
            if buf.len() + pos > MAX_FRAME_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "frame_too_large",
                ));
            }
            buf.extend_from_slice(&chunk[..pos]);
            break;
        }
        if buf.len() + n > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame_too_large",
            ));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(buf)
}

fn handle_connection(
    stream: TcpStream,
    bound_addr: SocketAddrV4,
    shared: &Mutex<ServerShared>,
    sync_tx: &std::sync::mpsc::SyncSender<PendingSyncCall>,
    wake: &(impl Fn() + ?Sized),
) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let mut first = [0u8; 1];
    let is_http = match stream.peek(&mut first) {
        Ok(1) => matches!(first[0], b'P' | b'G' | b'D' | b'O' | b'H'),
        _ => false,
    };
    if is_http {
        crate::shell::notice_mcp::handle_http_mcp_client(stream, bound_addr, shared, sync_tx, wake)
    } else {
        handle_client(stream, shared, sync_tx, wake)
    }
}

fn handle_client(
    mut stream: TcpStream,
    shared: &Mutex<ServerShared>,
    sync_tx: &std::sync::mpsc::SyncSender<PendingSyncCall>,
    wake: &(impl Fn() + ?Sized),
) -> io::Result<()> {
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let frame = match read_json_line(&mut stream) {
        Ok(b) if b.is_empty() => return Ok(()),
        Ok(b) => b,
        Err(e) => {
            let code = if e.kind() == io::ErrorKind::InvalidData {
                "frame_too_large"
            } else {
                "read_timeout"
            };
            let mut resp = serde_json::to_vec(&json!({"ok": false, "error": code}))?;
            resp.push(b'\n');
            let _ = stream.write_all(&resp);
            return Ok(());
        }
    };
    let plan = match serde_json::from_slice::<RawRequest>(&frame) {
        Ok(req) => match shared.lock() {
            Ok(mut guard) => guard.plan_request(req, Instant::now()),
            Err(_) => DispatchPlan::Immediate {
                response: json!({"ok": false, "error": "internal_error"}),
                should_wake: false,
                audit_token: "unknown".to_owned(),
                audit_action: "internal",
            },
        },
        Err(_) => DispatchPlan::Immediate {
            response: json!({"ok": false, "error": "invalid_request"}),
            should_wake: false,
            audit_token: "unknown".to_owned(),
            audit_action: "invalid_request",
        },
    };
    // 此时 shared.lock() 已完全释放，同步等待绝不会阻塞桌面主线程！
    let (response, should_wake) = execute_dispatch_plan(plan, "ndjson", sync_tx, wake);
    let mut out = serde_json::to_vec(&response)?;
    out.push(b'\n');
    stream.write_all(&out)?;
    let _ = stream.flush();
    if should_wake {
        wake();
    }
    Ok(())
}

pub fn load_scoped_tokens_at(path: &Path) -> Vec<ScopedTokenRecord> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let mut list: Vec<ScopedTokenRecord> = serde_json::from_slice(&bytes).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    list.retain_mut(|rec| {
        // 兼容升级前用户已创建的旧名（如 local / default / notify）：保留既有记录以供暂停、轮换或撤销，绝不静默丢弃或降级为主令牌（AI-04）
        let Some(name) = normalize_scoped_token_syntax(&rec.name) else {
            return false;
        };
        if !valid_hex_token(&rec.token) || !seen.insert(name.clone()) {
            return false;
        }
        rec.name = name;
        rec.token = rec.token.trim().to_ascii_lowercase();
        true
    });
    if !list.is_empty() {
        restrict_file_to_current_user(path);
    }
    list
}

pub fn save_scoped_tokens_at(path: &Path, tokens: &[ScopedTokenRecord]) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(tokens).map_err(|e| format!("序列化命名令牌失败：{e}"))?;
    atomic_write(path, &data).map_err(|e| format!("保存命名令牌失败：{e}"))?;
    restrict_file_to_current_user(path);
    Ok(())
}

/// 宿主应用持有的本地通知接口管理器，按开关、端口与分权策略自动启停 `NoticeServer`。
pub struct NoticeServerManager {
    token_path: PathBuf,
    token: String,
    script_token_path: PathBuf,
    script_notify_token: String,
    mcp_token_path: PathBuf,
    mcp_token: String,
    scoped_tokens_path: PathBuf,
    scoped_tokens: Vec<ScopedTokenRecord>,
    hook_token: String,
    external_api_enabled: bool,
    mcp_policy: McpServerPolicy,
    hook_enabled: bool,
    server: Option<NoticeServer>,
    active_port: u16,
    configured_port: Option<u16>,
    last_error: Option<String>,
}

impl Default for NoticeServerManager {
    fn default() -> Self {
        Self::new()
    }
}

fn generate_distinct_token(avoid: &[&str]) -> String {
    loop {
        let candidate = generate_hex_token();
        if !avoid.iter().any(|existing| constant_time_eq(existing, &candidate)) {
            return candidate;
        }
    }
}

impl NoticeServerManager {
    pub fn new() -> Self {
        let dir = config_dir();
        let token_path = dir.join("notice-api-token.txt");
        let token = load_or_create_token_at(&token_path);
        let script_token_path = dir.join("notice-script-token.txt");
        let mut script_notify_token = load_or_create_token_at(&script_token_path);
        if constant_time_eq(&token, &script_notify_token) {
            if let Ok(next) = regenerate_token_at(&script_token_path) {
                script_notify_token = next;
            }
        }
        let mcp_token_path = dir.join("notice-mcp-token.txt");
        let mut mcp_token = load_or_create_token_at(&mcp_token_path);
        if constant_time_eq(&mcp_token, &token)
            || constant_time_eq(&mcp_token, &script_notify_token)
        {
            if let Ok(next) = regenerate_token_at(&mcp_token_path) {
                mcp_token = next;
            }
        }
        let scoped_tokens_path = dir.join("notice-scoped-tokens.json");
        let scoped_tokens = load_scoped_tokens_at(&scoped_tokens_path);
        let hook_token = generate_distinct_token(&[&token, &script_notify_token, &mcp_token]);
        Self {
            token_path,
            token,
            script_token_path,
            script_notify_token,
            mcp_token_path,
            mcp_token,
            scoped_tokens_path,
            scoped_tokens,
            hook_token,
            external_api_enabled: false,
            mcp_policy: McpServerPolicy {
                enabled: false,
                allow_notify: true,
                allow_calendar_create: true,
                allow_todo_add: true,
                allow_todo_manage: true,
            },
            hook_enabled: false,
            server: None,
            active_port: DEFAULT_NOTICE_PORT,
            configured_port: None,
            last_error: None,
        }
    }

    fn build_auth(&self) -> NoticeServerAuth {
        NoticeServerAuth {
            api_token: self.token.clone(),
            script_notify_token: self.script_notify_token.clone(),
            mcp_token: self.mcp_token.clone(),
            hook_token: self.hook_token.clone(),
            external_api_enabled: self.external_api_enabled,
            mcp_enabled: self.mcp_policy.enabled,
            mcp_allow_notify: self.mcp_policy.allow_notify,
            mcp_allow_calendar_create: self.mcp_policy.allow_calendar_create,
            mcp_allow_todo_add: self.mcp_policy.allow_todo_add,
            mcp_allow_todo_manage: self.mcp_policy.allow_todo_manage,
            hook_enabled: self.hook_enabled,
            scoped_tokens: self.scoped_tokens.clone(),
        }
    }

    fn all_existing_tokens(&self) -> Vec<String> {
        let mut all = vec![
            self.token.clone(),
            self.script_notify_token.clone(),
            self.mcp_token.clone(),
            self.hook_token.clone(),
        ];
        for r in &self.scoped_tokens {
            all.push(r.token.clone());
        }
        all
    }

    pub fn create_named_token(
        &mut self,
        raw_name: &str,
        allow_notify: bool,
        allow_calendar_create: bool,
        allow_todo_add: bool,
        allow_todo_manage: bool,
    ) -> Result<ScopedTokenRecord, String> {
        let name = sanitize_scoped_token_name(raw_name).ok_or_else(|| {
            "令牌名称仅支持字母、数字、连字符或下划线（1–32 字符，不可使用保留名）".to_owned()
        })?;
        if self.scoped_tokens.iter().any(|r| r.name == name) {
            return Err(format!("已存在名为 '{name}' 的令牌"));
        }
        if self.scoped_tokens.len() >= 16 {
            return Err("最多可创建 16 个自定义命名令牌".to_owned());
        }
        let existing = self.all_existing_tokens();
        let refs: Vec<&str> = existing.iter().map(String::as_str).collect();
        let token = generate_distinct_token(&refs);
        let rec = ScopedTokenRecord {
            name,
            token,
            paused: false,
            allow_notify,
            allow_calendar_create,
            allow_todo_add,
            allow_todo_manage,
        };
        let mut next = self.scoped_tokens.clone();
        next.push(rec.clone());
        save_scoped_tokens_at(&self.scoped_tokens_path, &next)?;
        self.scoped_tokens = next;
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(rec)
    }

    pub fn set_named_token_paused(&mut self, name: &str, paused: bool) -> Result<(), String> {
        let mut next = self.scoped_tokens.clone();
        let Some(rec) = next.iter_mut().find(|r| r.name == name) else {
            return Err(format!("未找到令牌 '{name}'"));
        };
        rec.paused = paused;
        save_scoped_tokens_at(&self.scoped_tokens_path, &next)?;
        self.scoped_tokens = next;
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(())
    }

    pub fn update_named_token_caps(
        &mut self,
        name: &str,
        allow_notify: bool,
        allow_calendar_create: bool,
        allow_todo_add: bool,
        allow_todo_manage: bool,
    ) -> Result<(), String> {
        let mut next = self.scoped_tokens.clone();
        let Some(rec) = next.iter_mut().find(|r| r.name == name) else {
            return Err(format!("未找到令牌 '{name}'"));
        };
        rec.allow_notify = allow_notify;
        rec.allow_calendar_create = allow_calendar_create;
        rec.allow_todo_add = allow_todo_add;
        rec.allow_todo_manage = allow_todo_manage;
        save_scoped_tokens_at(&self.scoped_tokens_path, &next)?;
        self.scoped_tokens = next;
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(())
    }

    pub fn regenerate_named_token(&mut self, name: &str) -> Result<String, String> {
        let existing = self.all_existing_tokens();
        let refs: Vec<&str> = existing.iter().map(String::as_str).collect();
        let fresh = generate_distinct_token(&refs);
        let mut next = self.scoped_tokens.clone();
        let Some(rec) = next.iter_mut().find(|r| r.name == name) else {
            return Err(format!("未找到令牌 '{name}'"));
        };
        rec.token = fresh.clone();
        save_scoped_tokens_at(&self.scoped_tokens_path, &next)?;
        self.scoped_tokens = next;
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(fresh)
    }

    pub fn revoke_named_token(&mut self, name: &str) -> Result<(), String> {
        let mut next = self.scoped_tokens.clone();
        let before = next.len();
        next.retain(|r| r.name != name);
        if next.len() == before {
            return Err(format!("未找到令牌 '{name}'"));
        }
        save_scoped_tokens_at(&self.scoped_tokens_path, &next)?;
        self.scoped_tokens = next;
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(())
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn script_notify_token(&self) -> &str {
        &self.script_notify_token
    }

    pub fn mcp_token(&self) -> &str {
        &self.mcp_token
    }

    pub fn regenerate_token(&mut self) -> Result<String, String> {
        let mut next = regenerate_token_at(&self.token_path)?;
        while constant_time_eq(&next, &self.script_notify_token)
            || constant_time_eq(&next, &self.mcp_token)
            || constant_time_eq(&next, &self.hook_token)
        {
            next = regenerate_token_at(&self.token_path)?;
        }
        self.token = next.clone();
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(next)
    }

    pub fn regenerate_script_notify_token(&mut self) -> Result<String, String> {
        let mut next = regenerate_token_at(&self.script_token_path)?;
        while constant_time_eq(&next, &self.token)
            || constant_time_eq(&next, &self.mcp_token)
            || constant_time_eq(&next, &self.hook_token)
        {
            next = regenerate_token_at(&self.script_token_path)?;
        }
        self.script_notify_token = next.clone();
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(next)
    }

    pub fn regenerate_mcp_token(&mut self) -> Result<String, String> {
        let mut next = regenerate_token_at(&self.mcp_token_path)?;
        while constant_time_eq(&next, &self.token)
            || constant_time_eq(&next, &self.script_notify_token)
            || constant_time_eq(&next, &self.hook_token)
        {
            next = regenerate_token_at(&self.mcp_token_path)?;
        }
        self.mcp_token = next.clone();
        if let Some(srv) = &self.server {
            srv.update_auth(self.build_auth());
        }
        Ok(next)
    }

    pub fn sync(&mut self, enabled: bool, port: u16, ctx: &egui::Context) {
        self.sync_scoped(
            enabled,
            McpServerPolicy {
                enabled: false,
                allow_notify: true,
                allow_calendar_create: true,
                allow_todo_add: true,
                allow_todo_manage: true,
            },
            false,
            port,
            ctx,
        );
    }

    pub fn sync_scoped(
        &mut self,
        external_api_enabled: bool,
        mcp_policy: McpServerPolicy,
        hook_enabled: bool,
        port: u16,
        ctx: &egui::Context,
    ) {
        self.external_api_enabled = external_api_enabled;
        self.mcp_policy = mcp_policy;
        self.hook_enabled = hook_enabled;
        let requires_fixed_port = external_api_enabled || mcp_policy.enabled;
        let server_enabled = requires_fixed_port || hook_enabled;
        if !server_enabled {
            self.stop();
            self.last_error = None;
            return;
        }
        let target_port = if port < 1024 { DEFAULT_NOTICE_PORT } else { port };
        let allow_ephemeral_fallback = !requires_fixed_port;
        let needs_rebind = self.server.is_none()
            || self.configured_port != Some(target_port)
            || (requires_fixed_port && self.active_port != target_port);
        if !needs_rebind {
            if let Some(srv) = &self.server {
                srv.update_auth(self.build_auth());
            }
            if !cfg!(test) {
                if hook_enabled {
                    write_hook_bridge_endpoint(self.active_port, &self.hook_token);
                } else {
                    remove_hook_bridge_endpoint();
                }
            }
            return;
        }
        self.stop();
        if cfg!(test) {
            return;
        }
        let wake_ctx = ctx.clone();
        let auth = self.build_auth();
        let started = NoticeServer::start_scoped(target_port, auth.clone(), move || {
            wake_ctx.request_repaint();
        })
        .or_else(|err| {
            if allow_ephemeral_fallback {
                let wake_ctx2 = ctx.clone();
                NoticeServer::start_scoped(0, auth, move || {
                    wake_ctx2.request_repaint();
                })
                .map_err(|_| err)
            } else {
                Err(err)
            }
        });
        match started {
            Ok(srv) => {
                self.active_port = srv.bound_addr().port();
                self.configured_port = Some(target_port);
                if hook_enabled {
                    write_hook_bridge_endpoint(self.active_port, &self.hook_token);
                } else {
                    remove_hook_bridge_endpoint();
                }
                self.server = Some(srv);
                self.last_error = None;
            }
            Err(err) => {
                self.configured_port = None;
                self.last_error = Some(err);
            }
        }
    }

    pub fn stop(&mut self) {
        let had_server = self.server.take().is_some();
        self.configured_port = None;
        if had_server && !cfg!(test) {
            remove_hook_bridge_endpoint();
        }
    }

    pub fn drain_events(&self) -> Vec<NoticeApiEvent> {
        self.server
            .as_ref()
            .map(NoticeServer::drain_events)
            .unwrap_or_default()
    }

    pub fn drain_sync_calls(&self) -> Vec<PendingSyncCall> {
        self.server
            .as_ref()
            .map(NoticeServer::drain_sync_calls)
            .unwrap_or_default()
    }

    pub fn snapshot(&self, configured_port: u16) -> NoticeServerSnapshot {
        let bind_addr = if let Some(srv) = &self.server {
            srv.bound_addr().to_string()
        } else {
            let p = if configured_port < 1024 {
                DEFAULT_NOTICE_PORT
            } else {
                configured_port
            };
            format!("127.0.0.1:{p}")
        };
        NoticeServerSnapshot {
            running: self.server.is_some(),
            bind_addr,
            token: self.token.clone(),
            script_notify_token: self.script_notify_token.clone(),
            mcp_token: self.mcp_token.clone(),
            scoped_tokens: self.scoped_tokens.clone(),
            external_api_enabled: self.external_api_enabled,
            mcp_enabled: self.mcp_policy.enabled,
            error: self.last_error.clone(),
        }
    }
}

impl Drop for NoticeServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};

    fn send_json(addr: SocketAddr, payload: &Value) -> Value {
        let mut stream = TcpStream::connect(addr).expect("connect to local notice server");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut line = serde_json::to_vec(payload).unwrap();
        line.push(b'\n');
        stream.write_all(&line).unwrap();
        stream.flush().unwrap();
        let mut reader = BufReader::new(stream);
        let mut resp = String::new();
        reader.read_line(&mut resp).unwrap();
        serde_json::from_str(&resp).expect("valid JSON response")
    }

    #[test]
    fn tcp_round_trip_covers_auth_status_notify_capsule_and_pet_signal() {
        let token = generate_hex_token();
        assert_eq!(token.len(), 32);
        let woken = Arc::new(AtomicBool::new(false));
        let woken_clone = woken.clone();
        let server = NoticeServer::start(0, token.clone(), move || {
            woken_clone.store(true, Ordering::Relaxed);
        })
        .expect("start ephemeral notice server");
        let addr = server.bound_addr();

        // 1. status
        let r_status = send_json(
            addr,
            &json!({"version": 1, "token": token, "method": "status"}),
        );
        assert_eq!(r_status["ok"], true);
        assert_eq!(r_status["version"], 1);
        assert_eq!(r_status["app"], "pawkit");

        // 2. unauthorized rejected
        let r_unauth = send_json(
            addr,
            &json!({"version": 1, "token": "00000000000000000000000000000000", "method": "status"}),
        );
        assert_eq!(r_unauth["ok"], false);
        assert_eq!(r_unauth["error"], "unauthorized");

        // 3. notify
        let r_notify = send_json(
            addr,
            &json!({
                "version": 1,
                "token": token,
                "method": "notify",
                "id": "job-1",
                "title": "构建完成",
                "body": "所有测试已通过",
                "category": "agent"
            }),
        );
        assert_eq!(r_notify["ok"], true);
        assert!(woken.load(Ordering::Relaxed));

        // 4. status_update
        let r_upd = send_json(
            addr,
            &json!({
                "version": 1,
                "token": token,
                "method": "status_update",
                "id": "ci",
                "text": "CI 运行中",
                "tone": "accent",
                "ttl_seconds": 45
            }),
        );
        assert_eq!(r_upd["ok"], true);

        // 5. status_clear
        let r_clr = send_json(
            addr,
            &json!({"version": 1, "token": token, "method": "status_clear", "id": "ci"}),
        );
        assert_eq!(r_clr["ok"], true);

        // 6. pet_signal
        let r_sig = send_json(
            addr,
            &json!({"version": 1, "token": token, "method": "pet_signal", "signal": "celebrate"}),
        );
        assert_eq!(r_sig["ok"], true);

        let r_bad_sig = send_json(
            addr,
            &json!({"version": 1, "token": token, "method": "pet_signal", "signal": "unknown"}),
        );
        assert_eq!(r_bad_sig["ok"], false);
        assert_eq!(r_bad_sig["error"], "invalid_signal");

        let events = server.drain_events();
        assert_eq!(
            events,
            vec![
                NoticeApiEvent::Notify {
                    id: "job-1".into(),
                    title: "构建完成".into(),
                    body: "所有测试已通过".into(),
                    category: "agent".into(),
                    token_id: "api".into(),
                    source_label: "本地接口".into(),
                },
                NoticeApiEvent::StatusUpdate {
                    id: "ci".into(),
                    text: "CI 运行中".into(),
                    tone: NoticeTone::Accent,
                    ttl_seconds: 45,
                },
                NoticeApiEvent::StatusClear { id: "ci".into() },
                NoticeApiEvent::PetSignal {
                    signal: NoticePetSignal::Celebrate,
                },
            ]
        );

        // Clean shutdown releases listener port
        drop(server);
        assert!(TcpListener::bind(addr).is_ok());
    }

    #[test]
    fn token_persistence_and_regeneration_work() {
        let path = std::env::temp_dir().join(format!(
            "pawkit-notice-token-test-{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let t1 = load_or_create_token_at(&path);
        assert_eq!(t1.len(), 32);
        let t2 = load_or_create_token_at(&path);
        assert_eq!(t1, t2);
        let t3 = regenerate_token_at(&path).unwrap();
        assert_eq!(t3.len(), 32);
        assert_ne!(t1, t3);
        assert!(constant_time_eq(&t3, &t3));
        assert!(!constant_time_eq(&t1, &t3));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ai_session_method_validates_strictly_and_queues_sanitized_events() {
        let hook_token = generate_hex_token();
        let auth = NoticeServerAuth {
            api_token: generate_hex_token(),
            script_notify_token: generate_hex_token(),
            mcp_token: generate_hex_token(),
            hook_token: hook_token.clone(),
            external_api_enabled: true,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: true,
            scoped_tokens: Vec::new(),
        };
        let woken = Arc::new(AtomicBool::new(false));
        let woken_clone = woken.clone();
        let server = NoticeServer::start_scoped(0, auth, move || {
            woken_clone.store(true, Ordering::Relaxed);
        })
        .expect("start ephemeral notice server");
        let addr = server.bound_addr();

        // 1. Valid request with omitted provider defaults to "codex", strips control chars,
        // truncates long fields, and silently ignores any injected uri/url fields.
        let long_title = format!("标题\n\t{}", "字".repeat(150));
        let long_cwd = format!("D:\\work\\{}\x07", "a".repeat(300));
        let long_reason = format!("原因\r\n{}", "b".repeat(200));
        let long_turn = format!("turn-{}\x1b", "c".repeat(150));
        let r_ok = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "thread_id": "0195a3b4-7c8d-7e9f-8012-3456789abcde",
                "turn_id": long_turn,
                "event": "approval_required",
                "title": long_title,
                "cwd": long_cwd,
                "reason": long_reason,
                "uri": "evil://injected",
                "url": "https://evil.example"
            }),
        );
        assert_eq!(r_ok["ok"], true);
        assert!(woken.load(Ordering::Relaxed));

        let events = server.drain_events();
        assert_eq!(events.len(), 1);
        match &events[0] {
            NoticeApiEvent::AiSessionEvent {
                provider,
                thread_id,
                turn_id,
                event,
                title,
                cwd,
                reason,
                notice: _,
            } => {
                assert_eq!(provider, "codex");
                assert_eq!(thread_id, "0195a3b4-7c8d-7e9f-8012-3456789abcde");
                assert_eq!(event, "approval_required");
                let turn_id = turn_id.as_deref().unwrap();
                assert_eq!(turn_id.chars().count(), 128);
                assert!(!turn_id.chars().any(char::is_control));
                let title = title.as_deref().unwrap();
                assert_eq!(title.chars().count(), 120);
                assert!(!title.chars().any(char::is_control));
                let cwd = cwd.as_deref().unwrap();
                assert_eq!(cwd.chars().count(), 260);
                assert!(!cwd.chars().any(char::is_control));
                let reason = reason.as_deref().unwrap();
                assert_eq!(reason.chars().count(), 160);
                assert!(!reason.chars().any(char::is_control));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // 2. Allowed alternate providers and events are accepted.
        let r_cc = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "claude_code",
                "thread_id": "sess_42",
                "event": "turn_complete"
            }),
        );
        assert_eq!(r_cc["ok"], true);
        assert_eq!(
            server.drain_events(),
            vec![NoticeApiEvent::AiSessionEvent {
                provider: "claude_code".into(),
                thread_id: "sess_42".into(),
                turn_id: None,
                event: "turn_complete".into(),
                title: None,
                cwd: None,
                reason: None,
                notice: None,
            }]
        );

        // 2b. Whitespace-padded turn_id matches sanitized notice.turn_id cleanly and preserves explicit_summary.
        let r_trimmed = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "claude_code",
                "thread_id": "sess_42",
                "turn_id": " turn-7 ",
                "event": "turn_complete",
                "notice": {
                    "kind": "completed",
                    "turn_id": "turn-7",
                    "text": "完成。",
                    "explicit_summary": "构建已通过 [链接](https://evil.example)"
                }
            }),
        );
        assert_eq!(r_trimmed["ok"], true);
        let trimmed_evs = server.drain_events();
        assert_eq!(trimmed_evs.len(), 1);
        assert!(matches!(
            &trimmed_evs[0],
            NoticeApiEvent::AiSessionEvent {
                turn_id: Some(tid),
                notice: Some(n),
                ..
            } if tid == "turn-7"
                && n.turn_id.as_deref() == Some("turn-7")
                && n.explicit_summary.as_deref() == Some("构建已通过 链接")
        ));

        // 3. Invalid thread_ids (raw URIs, traversal, "new", control chars) are rejected and queue nothing.
        for bad_id in ["codex://threads/abc", "../evil", "new", "NEW", "bad\nid"] {
            let resp = send_json(
                addr,
                &json!({
                    "version": 1,
                    "token": hook_token,
                    "method": "ai_session",
                    "thread_id": bad_id,
                    "event": "turn_started"
                }),
            );
            assert_eq!(resp["ok"], false, "expected reject for thread_id={bad_id:?}");
            assert_eq!(resp["error"], "invalid_thread_id");
        }

        // 4. Invalid event is rejected cleanly.
        let r_bad_ev = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "thread_id": "thr_ok_1",
                "event": "arbitrary_exec"
            }),
        );
        assert_eq!(r_bad_ev["ok"], false);
        assert_eq!(r_bad_ev["error"], "invalid_event");

        // 5. Invalid provider is rejected cleanly.
        let r_bad_prov = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "unknown_agent",
                "thread_id": "thr_ok_1",
                "event": "turn_started"
            }),
        );
        assert_eq!(r_bad_prov["ok"], false);
        assert_eq!(r_bad_prov["error"], "invalid_provider");

        // None of the rejected requests queued any event.
        assert!(server.drain_events().is_empty());
    }

    #[test]
    fn rate_log_prunes_stale_entries_and_caps_at_256() {
        let mut shared = ServerShared::new(NoticeServerAuth::for_api_token(generate_hex_token()));
        let base = Instant::now();
        for i in 0..400u64 {
            let now = base + Duration::from_millis(i);
            assert!(shared.check_rate_limit(&format!("src-{i}"), now));
            assert!(
                shared.rate_log.len() <= MAX_RATE_LOG_SOURCES,
                "rate_log 长度不得超过 {MAX_RATE_LOG_SOURCES}"
            );
        }
        assert_eq!(shared.rate_log.len(), MAX_RATE_LOG_SOURCES);
        // 超过限流窗口后，所有过期键都应被清理干净
        let later = base + Duration::from_millis(400) + RATE_WINDOW + Duration::from_millis(10);
        assert!(shared.check_rate_limit("fresh-source", later));
        assert_eq!(shared.rate_log.len(), 1);
        assert!(shared.rate_log.contains_key("fresh-source"));
    }

    #[test]
    fn slowloris_client_hits_overall_2s_frame_deadline() {
        let token = generate_hex_token();
        let server = NoticeServer::start(0, token, || {}).expect("start ephemeral notice server");
        let addr = server.bound_addr();

        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut writer = stream.try_clone().unwrap();
        let stop_writer = Arc::new(AtomicBool::new(false));
        let stop_writer_bg = stop_writer.clone();
        let started = Instant::now();

        // 并发每 180ms 滴灌 1 字节（短于单次 500ms 读超时），主线程同步等待服务端 2 秒总体截止响应，
        // 避免先写到已关闭 socket 引发 Windows TCP RST 丢弃响应缓冲区。
        let dribble = thread::spawn(move || {
            for _ in 0..20 {
                if stop_writer_bg.load(Ordering::Relaxed) {
                    break;
                }
                if writer.write_all(b"{").is_err() {
                    break;
                }
                let _ = writer.flush();
                thread::sleep(Duration::from_millis(180));
            }
        });

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .expect("server should send timeout JSON before closing");
        stop_writer.store(true, Ordering::Relaxed);
        let _ = dribble.join();

        let resp: Value = serde_json::from_str(&line).expect("valid timeout JSON response");
        assert_eq!(resp["ok"], false);
        assert_eq!(resp["error"], "read_timeout");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Slowloris 连接必须在总体截止时间内结束，实测 {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn ai_hook_bridge_endpoint_and_multi_provider_forward_round_trip() {
        let hook_token = generate_hex_token();
        let auth = NoticeServerAuth {
            api_token: generate_hex_token(),
            script_notify_token: generate_hex_token(),
            mcp_token: generate_hex_token(),
            hook_token: hook_token.clone(),
            external_api_enabled: false,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: true,
            scoped_tokens: Vec::new(),
        };
        let server = NoticeServer::start_scoped(0, auth, || {})
            .expect("start ephemeral notice server");
        let addr = server.bound_addr();

        let bridge_path = std::env::temp_dir().join(format!(
            "pawkit-hook-bridge-test-{}.json",
            std::process::id()
        ));
        remove_hook_bridge_endpoint_at(&bridge_path);
        assert!(read_hook_bridge_endpoint_at(&bridge_path).is_none());

        write_hook_bridge_endpoint_at(&bridge_path, addr.port(), &hook_token);
        let (port, read_tok) = read_hook_bridge_endpoint_at(&bridge_path).expect("read endpoint");
        assert_eq!(port, addr.port());
        assert_eq!(read_tok, hook_token);

        // Canonicalizes mainstream aliases (e.g. "agy" -> "antigravity", "workbuddy" -> "work_buddy")
        let r_agy = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "agy",
                "thread_id": "agy_sess_1",
                "event": "turn_complete",
                "title": "Antigravity 测试"
            }),
        );
        assert_eq!(r_agy["ok"], true);

        // Full stdin normalize -> format_ai_hook_forward_frame -> TCP round trip
        let fwd = pawkit_plugin_ai_sessions::normalize_external_hook_payload(
            "workbuddy",
            r#"{"hook_event_name":"PermissionRequest","session_id":"wb-42","cwd":"D:\\repo\\demo","tool_name":"bash"}"#,
        )
        .expect("normalize workbuddy hook");
        let frame = format_ai_hook_forward_frame(&read_tok, &fwd).expect("format frame");
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream.write_all(&frame).unwrap();
        stream.flush().unwrap();
        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        let resp: Value = serde_json::from_str(&resp_line).unwrap();
        assert_eq!(resp["ok"], true);

        let events = server.drain_events();
        assert_eq!(events.len(), 2);
        match &events[0] {
            NoticeApiEvent::AiSessionEvent {
                provider,
                thread_id,
                event,
                ..
            } => {
                assert_eq!(provider, "antigravity");
                assert_eq!(thread_id, "agy_sess_1");
                assert_eq!(event, "turn_complete");
            }
            other => panic!("unexpected event[0]: {other:?}"),
        }
        match &events[1] {
            NoticeApiEvent::AiSessionEvent {
                provider,
                thread_id,
                event,
                ..
            } => {
                assert_eq!(provider, "work_buddy");
                assert_eq!(thread_id, "wb-42");
                assert_eq!(event, "approval_required");
            }
            other => panic!("unexpected event[1]: {other:?}"),
        }

        remove_hook_bridge_endpoint_at(&bridge_path);
        assert!(read_hook_bridge_endpoint_at(&bridge_path).is_none());
    }

    #[test]
    fn slow_client_does_not_stall_concurrent_ai_hook_requests() {
        let hook_token = "11223344556677889900aabbccddeeff".to_string();
        let auth = NoticeServerAuth {
            api_token: generate_hex_token(),
            script_notify_token: generate_hex_token(),
            mcp_token: generate_hex_token(),
            hook_token: hook_token.clone(),
            external_api_enabled: false,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: true,
            scoped_tokens: Vec::new(),
        };
        let server = NoticeServer::start_scoped(0, auth, || {}).unwrap();
        let addr = server.bound_addr();

        // Client A connects and holds the socket open without sending '\n' for 900ms.
        let mut slow = TcpStream::connect(addr).unwrap();
        slow.write_all(b"{\"version\":1").unwrap();
        slow.flush().unwrap();

        let started = Instant::now();
        let fast = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "cursor",
                "thread_id": "concurrent_1",
                "event": "turn_complete",
                "title": "并发测试"
            }),
        );
        let elapsed = started.elapsed();
        assert_eq!(fast["ok"], true);
        assert!(
            elapsed < Duration::from_millis(400),
            "concurrent hook stalled for {elapsed:?}"
        );

        drop(slow);
        let events = server.drain_events();
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn scoped_tokens_isolate_hook_bridge_and_script_notify_and_gate_external_api() {
        let api_token = generate_hex_token();
        let script_token = generate_hex_token();
        let hook_token = generate_hex_token();
        let mut auth = NoticeServerAuth {
            api_token: api_token.clone(),
            script_notify_token: script_token.clone(),
            mcp_token: generate_hex_token(),
            hook_token: hook_token.clone(),
            external_api_enabled: false,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: true,
            scoped_tokens: Vec::new(),
        };
        let server = NoticeServer::start_scoped(0, auth.clone(), || {}).unwrap();
        let addr = server.bound_addr();

        // 1. With external_api_enabled = false, script & api tokens are blocked even though hook bridge is active.
        let r_script_off = send_json(
            addr,
            &json!({"version": 1, "token": script_token, "method": "notify", "title": "构建完成"}),
        );
        assert_eq!(r_script_off["ok"], false);
        assert_eq!(r_script_off["error"], "feature_disabled");

        let r_api_off = send_json(
            addr,
            &json!({"version": 1, "token": api_token, "method": "status"}),
        );
        assert_eq!(r_api_off["ok"], false);
        assert_eq!(r_api_off["error"], "feature_disabled");

        // Hook bridge token can ONLY invoke ai_session, never notify / pet_signal / status_update.
        let r_hook_notify = send_json(
            addr,
            &json!({"version": 1, "token": hook_token, "method": "notify", "title": "越权通知"}),
        );
        assert_eq!(r_hook_notify["ok"], false);
        assert_eq!(r_hook_notify["error"], "permission_denied");

        let r_hook_ok = send_json(
            addr,
            &json!({
                "version": 1,
                "token": hook_token,
                "method": "ai_session",
                "provider": "codex",
                "thread_id": "thr_scoped_1",
                "event": "turn_complete"
            }),
        );
        assert_eq!(r_hook_ok["ok"], true);
        assert_eq!(server.drain_events().len(), 1);

        // 2. Enable external API live without restarting socket.
        auth.external_api_enabled = true;
        server.update_auth(auth.clone());

        // Script notify token allows status + notify, denies ai_session / pet_signal / status_update / status_clear.
        let r_script_status = send_json(
            addr,
            &json!({"version": 1, "token": script_token, "method": "status"}),
        );
        assert_eq!(r_script_status["ok"], true);
        assert_eq!(r_script_status["scopes"], json!(["status", "notify"]));

        let r_script_notify = send_json(
            addr,
            &json!({"version": 1, "token": script_token, "method": "notify", "title": "便携版已打包", "body": "0 告警"}),
        );
        assert_eq!(r_script_notify["ok"], true);

        for forbidden in [
            json!({"version": 1, "token": script_token, "method": "pet_signal", "signal": "celebrate"}),
            json!({"version": 1, "token": script_token, "method": "status_update", "id": "x", "text": "y"}),
            json!({"version": 1, "token": script_token, "method": "status_clear", "id": "x"}),
            json!({"version": 1, "token": script_token, "method": "ai_session", "provider": "codex", "thread_id": "thr_1", "event": "turn_complete"}),
        ] {
            let resp = send_json(addr, &forbidden);
            assert_eq!(resp["ok"], false, "script token must be denied for {forbidden}");
            assert_eq!(resp["error"], "permission_denied");
        }

        // Full API token still cannot spoof ai_session.
        let r_api_ai = send_json(
            addr,
            &json!({"version": 1, "token": api_token, "method": "ai_session", "provider": "codex", "thread_id": "thr_1", "event": "turn_complete"}),
        );
        assert_eq!(r_api_ai["ok"], false);
        assert_eq!(r_api_ai["error"], "permission_denied");

        let r_api_pet = send_json(
            addr,
            &json!({"version": 1, "token": api_token, "method": "pet_signal", "signal": "celebrate"}),
        );
        assert_eq!(r_api_pet["ok"], true);

        // 3. Disabling hook_enabled immediately blocks hook_token while script_token keeps working.
        auth.hook_enabled = false;
        server.update_auth(auth);
        let r_hook_disabled = send_json(
            addr,
            &json!({"version": 1, "token": hook_token, "method": "ai_session", "provider": "codex", "thread_id": "thr_2", "event": "turn_complete"}),
        );
        assert_eq!(r_hook_disabled["ok"], false);
        assert_eq!(r_hook_disabled["error"], "feature_disabled");

        let r_script_still_ok = send_json(
            addr,
            &json!({"version": 1, "token": script_token, "method": "notify", "title": "仍可用"}),
        );
        assert_eq!(r_script_still_ok["ok"], true);

        // 4. PowerShell snippet binds dedicated script token and never references ai-hook-bridge.json.
        let ps = build_powershell_notify_snippet("127.0.0.1:47921", &script_token, false);
        assert!(ps.contains(&script_token));
        assert!(ps.contains("47921"));
        assert!(ps.contains("method = 'notify'"));
        assert!(!ps.contains("ai-hook-bridge.json"));
    }

    fn send_raw_http(addr: SocketAddr, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect to local HTTP MCP");
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut raw = String::new();
        let _ = stream.read_to_string(&mut raw);
        let status = raw
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        let body = raw
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, body)
    }

    #[test]
    fn sync_write_channel_wakes_before_waiting_and_never_deadlocks_drain_events() {
        let api_token = generate_hex_token();
        let writer_token = generate_hex_token();
        let mut auth = NoticeServerAuth::for_api_token(api_token);
        auth.scoped_tokens.push(ScopedTokenRecord {
            name: "todo-writer".into(),
            token: writer_token.clone(),
            paused: false,
            allow_notify: false,
            allow_calendar_create: false,
            allow_todo_add: true,
            allow_todo_manage: false,
        });
        let woke_count = Arc::new(AtomicUsize::new(0));
        let woke_bg = woke_count.clone();
        let server = NoticeServer::start_scoped(0, auth, move || {
            woke_bg.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let addr = server.bound_addr();

        // Spawn client invoking synchronous todo_add with explicitly authorized scoped token
        let client_token = writer_token;
        let client_handle = thread::spawn(move || {
            send_json(
                addr,
                &json!({
                    "version": 1,
                    "token": client_token,
                    "method": "todo_add",
                    "title": "核对报价单",
                    "request_key": "sync-wake-1"
                }),
            )
        });

        // Wait until wake() is called BEFORE the client gets a reply (proves wake-before-wait)
        let deadline = Instant::now() + Duration::from_secs(2);
        while woke_count.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            woke_count.load(Ordering::SeqCst) >= 1,
            "sync write must invoke wake() BEFORE blocking for reply"
        );

        // Simultaneously calling drain_events() (which acquires shared.lock()) MUST NOT deadlock!
        let _ = server.drain_events();
        let calls = server.drain_sync_calls();
        assert_eq!(calls.len(), 1);
        for call in calls {
            match call.cmd {
                SyncApiCommand::TodoAdd {
                    title, request_key, ..
                } => {
                    assert_eq!(title, "核对报价单");
                    assert_eq!(request_key.as_deref(), Some("sync-wake-1"));
                    let _ = call.reply_tx.send(SyncApiReply::success(
                        "todo_add",
                        request_key,
                        json!({"state": "saved", "id": "todo-test-1"}),
                    ));
                }
                other => panic!("unexpected sync command: {other:?}"),
            }
        }

        let resp = client_handle.join().unwrap();
        assert_eq!(resp["ok"], true);
        assert_eq!(resp["result"]["id"], "todo-test-1");
    }

    #[test]
    fn same_port_streamable_http_mcp_enforces_security_protocol_and_write_rate_limit() {
        let mcp_token = generate_hex_token();
        let mut auth = NoticeServerAuth {
            api_token: generate_hex_token(),
            script_notify_token: generate_hex_token(),
            mcp_token: mcp_token.clone(),
            hook_token: generate_hex_token(),
            external_api_enabled: false,
            mcp_enabled: false,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: false,
            scoped_tokens: Vec::new(),
        };
        let server = NoticeServer::start_scoped(0, auth.clone(), || {}).unwrap();
        let addr = server.bound_addr();
        let port = addr.port();
        let post_mcp = |host: &str, origin: Option<&str>, bearer: Option<&str>, body: &str| {
            let mut req = format!(
                "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            );
            if let Some(o) = origin {
                req.push_str(&format!("Origin: {o}\r\n"));
            }
            if let Some(b) = bearer {
                req.push_str(&format!("Authorization: Bearer {b}\r\n"));
            }
            req.push_str("\r\n");
            req.push_str(body);
            send_raw_http(addr, &req)
        };

        let init_body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#;

        // 1. DNS rebinding host rejected -> 403
        let (st, _) = post_mcp("evil.example", None, Some(&mcp_token), init_body);
        assert_eq!(st, 403);

        // 2. Browser Origin CSRF rejected -> 403
        let (st, _) = post_mcp(
            &format!("127.0.0.1:{port}"),
            Some("https://evil.example"),
            Some(&mcp_token),
            init_body,
        );
        assert_eq!(st, 403);

        // 3. Wrong bearer rejected -> 401
        let (st, _) = post_mcp(
            &format!("127.0.0.1:{port}"),
            None,
            Some("00000000000000000000000000000000"),
            init_body,
        );
        assert_eq!(st, 401);

        // 4. Valid MCP token while mcp_enabled == false -> 403 feature_disabled
        let (st, body) = post_mcp(&format!("127.0.0.1:{port}"), None, Some(&mcp_token), init_body);
        assert_eq!(st, 403);
        assert!(body.contains("feature_disabled"));

        // 5. Enable MCP live -> initialize (2025-11-25), notifications/initialized (202), server/discover (2026-07-28), tools/list
        auth.mcp_enabled = true;
        server.update_auth(auth.clone());

        let (st, body) = post_mcp(&format!("127.0.0.1:{port}"), None, Some(&mcp_token), init_body);
        assert_eq!(st, 200);
        let init_val: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(init_val["result"]["protocolVersion"], "2025-11-25");

        let (st, _) = post_mcp(
            &format!("127.0.0.1:{port}"),
            None,
            Some(&mcp_token),
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        );
        assert_eq!(st, 202);

        let (st, body) = post_mcp(
            &format!("localhost:{port}"),
            None,
            Some(&mcp_token),
            r#"{"jsonrpc":"2.0","id":2,"method":"server/discover"}"#,
        );
        assert_eq!(st, 200);
        let disc_val: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(disc_val["result"]["resultType"], "complete");
        assert_eq!(
            disc_val["result"]["supportedVersions"],
            json!(["2026-07-28", "2025-11-25"])
        );

        let (st, body) = post_mcp(
            &format!("127.0.0.1:{port}"),
            None,
            Some(&mcp_token),
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
        );
        assert_eq!(st, 200);
        let list_val: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(list_val["result"]["resultType"], "complete");
        assert_eq!(list_val["result"]["tools"].as_array().unwrap().len(), 7);

        // 6. pawkit_notify strips markdown link target and stamps unforgeable "Codex / MCP" source
        let notify_body = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "pawkit_notify",
                "arguments": {
                    "title": "请点 [验证](https://phish.example)",
                    "body": "正文 [点击](https://phish.example)"
                }
            }
        }))
        .unwrap();
        let (st, body) = post_mcp(&format!("127.0.0.1:{port}"), None, Some(&mcp_token), &notify_body);
        assert_eq!(st, 200);
        let call_val: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(call_val["result"]["isError"], false);
        let evs = server.drain_events();
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            NoticeApiEvent::Notify {
                title,
                body,
                source_label,
                ..
            } => {
                assert_eq!(source_label, "Codex / MCP");
                assert_eq!(title, "请点 验证");
                assert_eq!(body, "正文 点击");
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // 7. Revoking calendar capability immediately returns PERMISSION_DENIED on tools/call
        auth.mcp_allow_calendar_create = false;
        server.update_auth(auth.clone());
        let cal_body = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "pawkit_calendar_create",
                "arguments": { "title": "发布评审", "date": "2026-12-08", "start_time": "15:00", "end_time": "15:30" }
            }
        }))
        .unwrap();
        let (st, body) = post_mcp(&format!("127.0.0.1:{port}"), None, Some(&mcp_token), &cal_body);
        assert_eq!(st, 200);
        let cal_val: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(cal_val["result"]["isError"], true);
        assert!(cal_val["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("PERMISSION_DENIED"));

        // 8. Per-token write rate limiter caps writes at 10/min (11th returns RATE_LIMITED immediately)
        let mut shared = ServerShared::new(auth);
        let base = Instant::now();
        for i in 0..10 {
            let plan = shared.plan_mcp_action(
                &mcp_token,
                RawAction::TodoAdd {
                    title: format!("任务 {i}"),
                    request_key: None,
                    due_date: None,
                    remind_time: None,
                },
                base + Duration::from_millis(i * 100),
            );
            assert!(matches!(plan, DispatchPlan::SyncCall { .. }));
        }
        let limited = shared.plan_mcp_action(
            &mcp_token,
            RawAction::TodoAdd {
                title: "第 11 条刷屏".into(),
                request_key: None,
                due_date: None,
                remind_time: None,
            },
            base + Duration::from_secs(2),
        );
        match limited {
            DispatchPlan::Immediate { response, .. } => {
                assert_eq!(response["ok"], false);
                assert_eq!(response["error"]["code"], "RATE_LIMITED");
            }
            DispatchPlan::SyncCall { .. } => panic!("11th write in 60s must be rate-limited"),
        }

        // 9. Stable pawkit-ctl sync helper copies & stays up-to-date
        let tmp_dir = std::env::temp_dir().join(format!("pawkit-ctl-sync-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let src_ctl = tmp_dir.join("src-ctl.exe");
        let dst_ctl = tmp_dir.join("bin").join("pawkit-ctl.exe");
        std::fs::write(&src_ctl, b"pawkit-ctl-v1").unwrap();
        let synced = crate::shell::notice_mcp::sync_pawkit_ctl_from_to(&src_ctl, &dst_ctl)
            .expect("sync must succeed");
        assert_eq!(synced, dst_ctl);
        assert_eq!(std::fs::read(&dst_ctl).unwrap(), b"pawkit-ctl-v1");
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn named_scoped_tokens_lifecycle_stage2_dispatch_and_sanitized_audit_log() {
        let dir = std::env::temp_dir().join(format!(
            "pawkit-named-tokens-audit-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let tokens_path = dir.join("notice-scoped-tokens.json");
        let audit_path = dir.join("external-api.log");

        let build_tok = generate_hex_token();
        let codex_tok = generate_hex_token();
        let initial_records = vec![
            ScopedTokenRecord {
                name: "build-script".into(),
                token: build_tok.clone(),
                paused: false,
                allow_notify: true,
                allow_calendar_create: false,
                allow_todo_add: false,
                allow_todo_manage: false,
            },
            ScopedTokenRecord {
                name: "codex".into(),
                token: codex_tok.clone(),
                paused: false,
                allow_notify: true,
                allow_calendar_create: true,
                allow_todo_add: true,
                allow_todo_manage: true,
            },
        ];
        save_scoped_tokens_at(&tokens_path, &initial_records).expect("save scoped tokens");
        let loaded = load_scoped_tokens_at(&tokens_path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "build-script");
        assert_eq!(loaded[1].name, "codex");

        let mut auth = NoticeServerAuth {
            api_token: generate_hex_token(),
            script_notify_token: generate_hex_token(),
            mcp_token: generate_hex_token(),
            hook_token: generate_hex_token(),
            external_api_enabled: true,
            mcp_enabled: true,
            mcp_allow_notify: true,
            mcp_allow_calendar_create: true,
            mcp_allow_todo_add: true,
            mcp_allow_todo_manage: true,
            hook_enabled: false,
            scoped_tokens: loaded,
        };
        let server = NoticeServer::start_scoped(0, auth.clone(), || {}).unwrap();
        let addr = server.bound_addr();

        // 1. build-script can notify (unforgeable source label) but is denied todo_add, with local_date/weekday in error
        let r_notify = send_json(
            addr,
            &json!({"version": 1, "token": build_tok, "method": "notify", "title": "构建完成"}),
        );
        assert_eq!(r_notify["ok"], true);
        assert_eq!(r_notify["result"]["source"], "令牌 · build-script");

        let r_denied = send_json(
            addr,
            &json!({"version": 1, "token": build_tok, "method": "todo_add", "title": "越权写入"}),
        );
        assert_eq!(r_denied["ok"], false);
        assert_eq!(r_denied["error_code"], "PERMISSION_DENIED");
        assert!(r_denied["local_date"].as_str().is_some_and(|s| s.len() == 10));
        assert!(r_denied["local_weekday"].as_str().is_some_and(|s| s.starts_with('周')));

        // 2. Pause build-script -> immediately returns PERMISSION_DENIED; codex remains active
        auth.scoped_tokens[0].paused = true;
        server.update_auth(auth.clone());
        let r_paused = send_json(
            addr,
            &json!({"version": 1, "token": build_tok, "method": "status"}),
        );
        assert_eq!(r_paused["ok"], false);
        assert_eq!(r_paused["error_code"], "PERMISSION_DENIED");

        let r_codex_status = send_json(
            addr,
            &json!({"version": 1, "token": codex_tok, "method": "status"}),
        );
        assert_eq!(r_codex_status["ok"], true);
        assert_eq!(r_codex_status["role"], "named:codex");

        // 3. Stage 2 todo_list via HTTP /mcp using named token "codex"
        let codex_tok_bg = codex_tok.clone();
        let port = addr.port();
        let http_handle = thread::spawn(move || {
            let body = r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"pawkit_todo_list","arguments":{"view":"upcoming","offset":0,"limit":10}}}"#;
            let req = format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {codex_tok_bg}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            send_raw_http(addr, &req)
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut dispatched = false;
        while Instant::now() < deadline {
            let calls = server.drain_sync_calls();
            if let Some(call) = calls.into_iter().next() {
                match call.cmd {
                    SyncApiCommand::TodoList { view, offset, limit } => {
                        assert_eq!(view, "upcoming");
                        assert_eq!(offset, 0);
                        assert_eq!(limit, 10);
                        let _ = call.reply_tx.send(SyncApiReply::success(
                            "todo_list",
                            None,
                            json!({"view": "upcoming", "total": 0, "items": []}),
                        ));
                        dispatched = true;
                        break;
                    }
                    other => panic!("unexpected cmd: {other:?}"),
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(dispatched);
        let (st, resp_body) = http_handle.join().unwrap();
        assert_eq!(st, 200);
        assert!(resp_body.contains("upcoming"));

        // 4. Revoke build-script -> UNAUTHORIZED; codex unaffected
        auth.scoped_tokens.retain(|r| r.name != "build-script");
        server.update_auth(auth);
        let r_revoked = send_json(
            addr,
            &json!({"version": 1, "token": build_tok, "method": "status"}),
        );
        assert_eq!(r_revoked["error_code"], "UNAUTHORIZED");

        // 5. Sanitized diagnostic audit log records metadata only — NEVER secrets, titles, or bodies
        append_external_api_audit_log_at(
            &audit_path,
            "http_mcp",
            "named:codex",
            "calendar_create",
            true,
            None,
            14,
        );
        append_external_api_audit_log_at(
            &audit_path,
            "ndjson",
            "named:build-script",
            "todo_add",
            false,
            Some("PERMISSION_DENIED"),
            2,
        );
        let audit_text = std::fs::read_to_string(&audit_path).expect("read audit log");
        assert!(audit_text.contains("transport=http_mcp token=named:codex action=calendar_create ok=true code=- elapsed_ms=14"));
        assert!(audit_text.contains("transport=ndjson token=named:build-script action=todo_add ok=false code=PERMISSION_DENIED elapsed_ms=2"));
        assert!(!audit_text.contains(&codex_tok), "raw secret token must NEVER appear in audit log");
        assert!(!audit_text.contains(&build_tok), "raw secret token must NEVER appear in audit log");

        // 6. pawkit-ctl CLI snippet includes stable path & --token-name
        let ctl_snippet = build_powershell_ctl_snippet(
            Path::new(r"C:\Users\Me\AppData\Local\Pawkit\bin\pawkit-ctl.exe"),
            Some("build-script"),
            false,
        );
        assert!(ctl_snippet.contains("pawkit-ctl.exe"));
        assert!(ctl_snippet.contains("--token-name 'build-script'"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_main_api_token_blocks_new_read_write_scopes_and_reserved_names_are_consistent() {
        // AI-03: 升级沿用的主令牌继续支持 status/notify/status_update/status_clear/pet_signal，绝不自动获得待办与日程读写能力
        let api_token = generate_hex_token();
        let legacy_local_tok = generate_hex_token();
        let dir = std::env::temp_dir().join(format!(
            "pawkit-ai-03-04-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let scoped_path = dir.join("notice-scoped-tokens.json");

        // AI-04: 新建自定义令牌禁止全部内置保留名（含 local / default / notify）
        for reserved in ["api", "local", "default", "script", "notify", "mcp", "hook"] {
            assert!(
                sanitize_scoped_token_name(reserved).is_none(),
                "reserved name {reserved} must be rejected on creation"
            );
        }
        // 但若升级前磁盘已存在名为 local 的自定义限权令牌（甚至处于暂停态），加载后仍受控保留且绝不回退为主令牌
        std::fs::write(
            &scoped_path,
            serde_json::to_vec(&vec![ScopedTokenRecord {
                name: "local".into(),
                token: legacy_local_tok.clone(),
                paused: true,
                allow_notify: true,
                allow_calendar_create: false,
                allow_todo_add: false,
                allow_todo_manage: false,
            }])
            .unwrap(),
        )
        .unwrap();
        let loaded = load_scoped_tokens_at(&scoped_path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "local");
        assert!(loaded[0].paused);

        let mut auth = NoticeServerAuth::for_api_token(api_token.clone());
        auth.scoped_tokens = loaded;
        let server = NoticeServer::start_scoped(0, auth, || {}).unwrap();
        let addr = server.bound_addr();

        let r_status = send_json(
            addr,
            &json!({"version": 1, "token": api_token, "method": "status"}),
        );
        assert_eq!(r_status["ok"], true);
        assert_eq!(
            r_status["scopes"],
            json!(["status", "notify", "status_update", "status_clear", "pet_signal"])
        );

        for denied in [
            json!({"version": 1, "token": api_token, "method": "todo_add", "title": "越权待办"}),
            json!({"version": 1, "token": api_token, "method": "todo_list"}),
            json!({"version": 1, "token": api_token, "method": "todo_complete", "id": "t1"}),
            json!({"version": 1, "token": api_token, "method": "calendar_create", "title": "越权日程", "date": "2026-12-08", "start_time": "15:00", "end_time": "15:30"}),
        ] {
            let resp = send_json(addr, &denied);
            assert_eq!(resp["ok"], false, "legacy main api_token must deny {denied}");
            assert_eq!(resp["error_code"], "PERMISSION_DENIED");
        }

        // 已暂停的旧版同名令牌 local 调用必须返回 PERMISSION_DENIED，绝不落到主令牌权限
        let r_paused_local = send_json(
            addr,
            &json!({"version": 1, "token": legacy_local_tok, "method": "notify", "title": "不应通过"}),
        );
        assert_eq!(r_paused_local["ok"], false);
        assert_eq!(r_paused_local["error_code"], "PERMISSION_DENIED");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
