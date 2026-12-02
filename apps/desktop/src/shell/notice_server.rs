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
const MAX_RATE_LOG_SOURCES: usize = 256;
const MAX_QUEUED_EVENTS: usize = 128;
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
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeServerSnapshot {
    pub running: bool,
    pub bind_addr: String,
    pub token: String,
    pub error: Option<String>,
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

pub fn load_or_create_token_at(path: &Path) -> String {
    if let Ok(raw) = std::fs::read_to_string(path) {
        let trimmed = raw.trim();
        if valid_hex_token(trimmed) {
            return trimmed.to_ascii_lowercase();
        }
    }
    let token = generate_hex_token();
    let _ = atomic_write(path, token.as_bytes());
    token
}

pub fn regenerate_token_at(path: &Path) -> Result<String, String> {
    let token = generate_hex_token();
    atomic_write(path, token.as_bytes()).map_err(|e| format!("保存令牌失败：{e}"))?;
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
        let _ = pawkit_core::fs_util::atomic_write(path, &bytes);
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

#[derive(Deserialize)]
#[serde(tag = "method", rename_all = "snake_case")]
enum RawAction {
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

struct ServerShared {
    token: String,
    events: VecDeque<NoticeApiEvent>,
    rate_log: HashMap<String, VecDeque<Instant>>,
}

impl ServerShared {
    fn new(token: String) -> Self {
        Self {
            token,
            events: VecDeque::new(),
            rate_log: HashMap::new(),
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

    fn push_event(&mut self, ev: NoticeApiEvent) {
        if self.events.len() >= MAX_QUEUED_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(ev);
    }

    fn handle_request(&mut self, req: RawRequest, now: Instant) -> (Value, bool) {
        if req.version != PROTOCOL_VERSION {
            return (json!({"ok": false, "error": "unsupported_version"}), false);
        }
        if !constant_time_eq(&self.token, req.token.trim()) {
            return (json!({"ok": false, "error": "unauthorized"}), false);
        }
        let source = req
            .source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .unwrap_or("default")
            .to_string();
        if !self.check_rate_limit(&source, now) {
            return (json!({"ok": false, "error": "rate_limited"}), false);
        }
        match req.action {
            RawAction::Status => (
                json!({"ok": true, "version": PROTOCOL_VERSION, "app": "pawkit"}),
                false,
            ),
            RawAction::Notify {
                id,
                title,
                body,
                category,
            } => {
                let title = title.trim();
                if title.is_empty() || title.len() > 240 {
                    return (json!({"ok": false, "error": "invalid_title"}), false);
                }
                let body = body.unwrap_or_default().trim().chars().take(1024).collect();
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
                self.push_event(NoticeApiEvent::Notify {
                    id,
                    title: title.to_string(),
                    body,
                    category,
                });
                (json!({"ok": true}), true)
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
                    return (json!({"ok": false, "error": "invalid_status"}), false);
                }
                let ttl = ttl_seconds.unwrap_or(60).clamp(2, 600);
                self.push_event(NoticeApiEvent::StatusUpdate {
                    id: id.to_string(),
                    text: text.to_string(),
                    tone: NoticeTone::parse(tone.as_deref()),
                    ttl_seconds: ttl,
                });
                (json!({"ok": true}), true)
            }
            RawAction::StatusClear { id } => {
                let id = id.trim();
                if id.is_empty() || id.len() > 128 {
                    return (json!({"ok": false, "error": "invalid_id"}), false);
                }
                self.push_event(NoticeApiEvent::StatusClear { id: id.to_string() });
                (json!({"ok": true}), true)
            }
            RawAction::PetSignal { signal } => {
                let Some(parsed) = NoticePetSignal::parse(&signal) else {
                    return (json!({"ok": false, "error": "invalid_signal"}), false);
                };
                self.push_event(NoticeApiEvent::PetSignal { signal: parsed });
                (json!({"ok": true}), true)
            }
            RawAction::AiSession {
                provider,
                thread_id,
                turn_id,
                event,
                title,
                cwd,
                reason,
            } => {
                let provider_raw = match provider {
                    None => "codex".to_string(),
                    Some(raw) => raw.trim().to_ascii_lowercase(),
                };
                if !pawkit_plugin_ai_sessions::AgentProvider::is_known_hook_provider(&provider_raw)
                {
                    return (json!({"ok": false, "error": "invalid_provider"}), false);
                }
                let provider = pawkit_plugin_ai_sessions::AgentProvider::from_id_str(&provider_raw)
                    .map(|p| p.id_str().to_string())
                    .unwrap_or(provider_raw);
                if !crate::shell::ai_session_jump::validate_session_thread_id(&thread_id) {
                    return (json!({"ok": false, "error": "invalid_thread_id"}), false);
                }
                let event = event.trim().to_ascii_lowercase();
                if !matches!(
                    event.as_str(),
                    "turn_started"
                        | "approval_required"
                        | "question_pending"
                        | "turn_complete"
                        | "turn_aborted"
                ) {
                    return (json!({"ok": false, "error": "invalid_event"}), false);
                }
                self.push_event(NoticeApiEvent::AiSessionEvent {
                    provider,
                    thread_id,
                    turn_id: sanitize_optional_field(turn_id, 128),
                    event,
                    title: sanitize_optional_field(title, 120),
                    cwd: sanitize_optional_field(cwd, 260),
                    reason: sanitize_optional_field(reason, 160),
                });
                (json!({"ok": true}), true)
            }
        }
    }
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
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl NoticeServer {
    pub fn start(
        port: u16,
        token: String,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|e| format!("无法监听 127.0.0.1:{port}：{e}"))?;
        let local = listener
            .local_addr()
            .map_err(|e| format!("读取监听地址失败：{e}"))?;
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, local.port());
        let shared = Arc::new(Mutex::new(ServerShared::new(token)));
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
                    let _ = thread::Builder::new()
                        .name("pawkit-notice-client".into())
                        .spawn(move || {
                            let _guard = guard;
                            let _ = handle_client(stream, &shared_conn, &*wake_conn);
                        });
                }
            })
            .map_err(|e| format!("无法启动本地通知线程：{e}"))?;
        Ok(Self {
            addr,
            shared,
            stop,
            handle: Some(handle),
        })
    }

    pub fn bound_addr(&self) -> SocketAddr {
        SocketAddr::V4(self.addr)
    }

    pub fn set_token(&self, token: String) {
        if let Ok(mut s) = self.shared.lock() {
            s.token = token;
        }
    }

    pub fn drain_events(&self) -> Vec<NoticeApiEvent> {
        self.shared
            .lock()
            .map(|mut s| s.events.drain(..).collect())
            .unwrap_or_default()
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

fn handle_client(
    mut stream: TcpStream,
    shared: &Mutex<ServerShared>,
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
    let (response, should_wake) = match serde_json::from_slice::<RawRequest>(&frame) {
        Ok(req) => match shared.lock() {
            Ok(mut guard) => guard.handle_request(req, Instant::now()),
            Err(_) => (json!({"ok": false, "error": "internal_error"}), false),
        },
        Err(_) => (json!({"ok": false, "error": "invalid_request"}), false),
    };
    let mut out = serde_json::to_vec(&response)?;
    out.push(b'\n');
    stream.write_all(&out)?;
    let _ = stream.flush();
    if should_wake {
        wake();
    }
    Ok(())
}

/// 宿主应用持有的本地通知接口管理器，按开关与端口自动启停 `NoticeServer`。
pub struct NoticeServerManager {
    token_path: PathBuf,
    token: String,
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

impl NoticeServerManager {
    pub fn new() -> Self {
        let token_path = config_dir().join("notice-api-token.txt");
        let token = load_or_create_token_at(&token_path);
        Self {
            token_path,
            token,
            server: None,
            active_port: DEFAULT_NOTICE_PORT,
            configured_port: None,
            last_error: None,
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn regenerate_token(&mut self) -> Result<String, String> {
        let next = regenerate_token_at(&self.token_path)?;
        self.token = next.clone();
        if let Some(srv) = &self.server {
            srv.set_token(next.clone());
            if !cfg!(test) {
                write_hook_bridge_endpoint(self.active_port, &self.token);
            }
        }
        Ok(next)
    }

    pub fn sync(&mut self, enabled: bool, port: u16, ctx: &egui::Context) {
        self.sync_with_fallback(enabled, port, false, ctx);
    }

    pub fn sync_with_fallback(
        &mut self,
        enabled: bool,
        port: u16,
        allow_ephemeral_fallback: bool,
        ctx: &egui::Context,
    ) {
        if !enabled {
            self.stop();
            self.last_error = None;
            return;
        }
        let target_port = if port < 1024 { DEFAULT_NOTICE_PORT } else { port };
        if self.server.is_some()
            && (self.active_port == target_port || self.configured_port == Some(target_port))
        {
            return;
        }
        self.stop();
        if cfg!(test) {
            return;
        }
        let wake_ctx = ctx.clone();
        let started = NoticeServer::start(target_port, self.token.clone(), move || {
            wake_ctx.request_repaint();
        })
        .or_else(|err| {
            if allow_ephemeral_fallback {
                let wake_ctx2 = ctx.clone();
                NoticeServer::start(0, self.token.clone(), move || {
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
                write_hook_bridge_endpoint(self.active_port, &self.token);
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
        let token = generate_hex_token();
        let woken = Arc::new(AtomicBool::new(false));
        let woken_clone = woken.clone();
        let server = NoticeServer::start(0, token.clone(), move || {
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
                "token": token,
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
                "token": token,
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
            }]
        );

        // 3. Invalid thread_ids (raw URIs, traversal, "new", control chars) are rejected and queue nothing.
        for bad_id in ["codex://threads/abc", "../evil", "new", "NEW", "bad\nid"] {
            let resp = send_json(
                addr,
                &json!({
                    "version": 1,
                    "token": token,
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
                "token": token,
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
                "token": token,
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
        let mut shared = ServerShared::new(generate_hex_token());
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
        let token = generate_hex_token();
        let server = NoticeServer::start(0, token.clone(), || {})
            .expect("start ephemeral notice server");
        let addr = server.bound_addr();

        let bridge_path = std::env::temp_dir().join(format!(
            "pawkit-hook-bridge-test-{}.json",
            std::process::id()
        ));
        remove_hook_bridge_endpoint_at(&bridge_path);
        assert!(read_hook_bridge_endpoint_at(&bridge_path).is_none());

        write_hook_bridge_endpoint_at(&bridge_path, addr.port(), &token);
        let (port, read_tok) = read_hook_bridge_endpoint_at(&bridge_path).expect("read endpoint");
        assert_eq!(port, addr.port());
        assert_eq!(read_tok, token);

        // Canonicalizes mainstream aliases (e.g. "agy" -> "antigravity", "workbuddy" -> "work_buddy")
        let r_agy = send_json(
            addr,
            &json!({
                "version": 1,
                "token": token,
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
        let token = "11223344556677889900aabbccddeeff".to_string();
        let server = NoticeServer::start(0, token.clone(), || {}).unwrap();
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
                "token": token,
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
}
