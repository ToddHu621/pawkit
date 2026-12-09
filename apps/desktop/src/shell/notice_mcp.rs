//! 同端口本地 Streamable HTTP MCP 适配层（`POST http://127.0.0.1:<port>/mcp`）。
//!
//! 设计原则：
//! - 零业务逻辑重复：所有工具调用直接映射为 `NoticeServer` 同一套分权鉴权、限流与无锁同步写通道；
//! - 严守本地 HTTP 安全边界：强制校验 `Host` 仅限本机回环、拒绝任意非空 `Origin`（防 DNS Rebinding / CSRF）、
//!   强制校验 `Authorization: Bearer <mcp_token>` 且受 `settings.mcp_enabled` 门控；
//! - 兼容 MCP `2025-11-25` 握手与 `2026-07-28` 无状态直接请求（`server/discover`、`tools/list`、`tools/call` 均不强依赖前置 `initialize`）。

use crate::shell::notice_server::{
    execute_dispatch_plan, local_date_and_weekday, record_external_api_audit, DispatchPlan,
    PendingSyncCall, RawAction, RawTodoBatchItem, ServerShared, DEFAULT_NOTICE_PORT,
};
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{SocketAddrV4, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 128 * 1024;
const HTTP_READ_DEADLINE: Duration = Duration::from_secs(2);
const HTTP_READ_SLICE: Duration = Duration::from_millis(400);

pub const MCP_PROTOCOL_VERSION_LEGACY: &str = "2025-11-25";
pub const MCP_PROTOCOL_VERSION_STATELESS: &str = "2026-07-28";

/// 精简工具静态定义（严格控字数以降低上下文 Token 占用；权限变更在 `tools/call` 实时校验）。
pub fn mcp_tools_list_value() -> Value {
    json!({
        "tools": [
            {
                "name": "pawkit_calendar_create",
                "description": "Create a local Pawkit timed calendar event with reminder. Prefer local date + start_time + end_time; desktop resolves system timezone and returns weekday receipt. On timeout without request_key, check before retrying.",
                "inputSchema": {
                    "type": "object",
                    "required": ["title"],
                    "properties": {
                        "title": { "type": "string", "description": "Event title (max 200 chars)." },
                        "date": { "type": "string", "description": "Local date YYYY-MM-DD (preferred with start_time/end_time)." },
                        "start_time": { "type": "string", "description": "Local start time HH:MM (24h)." },
                        "end_time": { "type": "string", "description": "Local end time HH:MM (24h, after start_time)." },
                        "start": { "type": "string", "description": "Optional RFC3339 start timestamp (for cross-midnight events; do not mix with date/start_time)." },
                        "end": { "type": "string", "description": "Optional RFC3339 end timestamp." },
                        "timezone": { "type": "string", "description": "Optional IANA timezone (must not conflict with RFC3339 offset)." },
                        "all_day": { "type": "boolean", "description": "Optional all-day flag (remind_before_minutes must be 0 or omitted)." },
                        "location": { "type": "string", "description": "Optional location or meeting link." },
                        "remind_before_minutes": { "type": "integer", "description": "0 to disable reminder, or 1-120 minutes before start." },
                        "request_key": { "type": "string", "description": "Optional idempotency key for safe retry." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_todo_add",
                "description": "Add a single to-do item to Pawkit (optional due_date YYYY-MM-DD and remind_time HH:MM). On timeout without request_key, confirm before retrying.",
                "inputSchema": {
                    "type": "object",
                    "required": ["title"],
                    "properties": {
                        "title": { "type": "string", "description": "To-do item title (max 200 chars)." },
                        "due_date": { "type": "string", "description": "Optional target date YYYY-MM-DD." },
                        "remind_time": { "type": "string", "description": "Optional reminder time HH:MM (24h)." },
                        "request_key": { "type": "string", "description": "Optional idempotency key for safe retry." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_todo_add_batch",
                "description": "Atomically add up to 20 to-do items in one batch and return batch_id for safe rollback.",
                "inputSchema": {
                    "type": "object",
                    "required": ["items"],
                    "properties": {
                        "items": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": 20,
                            "items": {
                                "type": "object",
                                "required": ["title"],
                                "properties": {
                                    "title": { "type": "string" },
                                    "due_date": { "type": "string" },
                                    "remind_time": { "type": "string" }
                                },
                                "additionalProperties": false
                            }
                        },
                        "request_key": { "type": "string", "description": "Optional idempotency key for safe retry." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_todo_list",
                "description": "List Pawkit to-dos with pagination (view: all, today, upcoming, missed, done).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "view": { "type": "string", "enum": ["all", "today", "upcoming", "missed", "done"] },
                        "offset": { "type": "integer", "minimum": 0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_todo_complete",
                "description": "Mark a Pawkit to-do item complete by its id.",
                "inputSchema": {
                    "type": "object",
                    "required": ["id"],
                    "properties": {
                        "id": { "type": "string", "description": "To-do id." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_todo_undo_batch",
                "description": "Undo a to-do batch created by the same token (skips items manually edited by the user).",
                "inputSchema": {
                    "type": "object",
                    "required": ["batch_id"],
                    "properties": {
                        "batch_id": { "type": "string", "description": "Batch id returned by pawkit_todo_add_batch." }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "pawkit_notify",
                "description": "Show a plain-text result card on Pawkit desktop capsule/bag (links are rendered as plain text).",
                "inputSchema": {
                    "type": "object",
                    "required": ["title"],
                    "properties": {
                        "title": { "type": "string", "description": "Short one-line summary title." },
                        "body": { "type": "string", "description": "Optional plain-text details." }
                    },
                    "additionalProperties": false
                }
            }
        ],
        "resultType": "complete",
        "ttlMs": 0,
        "cacheScope": "private"
    })
}

pub fn build_mcp_initialize_result(requested_version: Option<&str>) -> Value {
    let negotiated = match requested_version.map(str::trim) {
        Some(v)
            if matches!(
                v,
                "2026-07-28" | "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
            ) =>
        {
            v
        }
        _ => MCP_PROTOCOL_VERSION_LEGACY,
    };
    json!({
        "protocolVersion": negotiated,
        "capabilities": {
            "tools": {}
        },
        "serverInfo": {
            "name": "pawkit",
            "version": env!("CARGO_PKG_VERSION")
        }
    })
}

pub fn build_mcp_discover_result() -> Value {
    json!({
        "resultType": "complete",
        "supportedVersions": [
            MCP_PROTOCOL_VERSION_STATELESS,
            MCP_PROTOCOL_VERSION_LEGACY
        ],
        "capabilities": {
            "tools": {}
        },
        "_meta": {
            "io.modelcontextprotocol/serverInfo": {
                "name": "pawkit",
                "version": env!("CARGO_PKG_VERSION")
            }
        },
        "ttlMs": 0,
        "cacheScope": "private"
    })
}

/// 生成 Codex `config.toml` 的 Streamable HTTP `/mcp` 配置片段。
pub fn build_codex_http_mcp_config(bind_addr: &str) -> String {
    let port = bind_addr
        .rsplit(':')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p >= 1024)
        .unwrap_or(DEFAULT_NOTICE_PORT);
    format!(
        "[mcp_servers.pawkit]\nurl = \"http://127.0.0.1:{port}/mcp\"\nbearer_token_env_var = \"PAWKIT_MCP_TOKEN\""
    )
}

/// 生成 Codex `config.toml` 的 stdio 兜底配置片段（固定指向 `%LOCALAPPDATA%\Pawkit\bin\pawkit-ctl.exe`）。
pub fn build_codex_stdio_mcp_config(ctl_path: &Path) -> String {
    let escaped = ctl_path.to_string_lossy().replace('\'', "''");
    format!(
        "[mcp_servers.pawkit]\ncommand = '{escaped}'\nargs = ['mcp']"
    )
}

/// 返回不随便携版目录迁移失效的 `pawkit-ctl.exe` 固定同步路径（`%LOCALAPPDATA%\Pawkit\bin\pawkit-ctl.exe`）。
pub fn stable_pawkit_ctl_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(pawkit_core::fs_util::config_dir);
    base.join("Pawkit").join("bin").join("pawkit-ctl.exe")
}

/// 启动时将当前发行目录旁的 `pawkit-ctl.exe` 同步到固定用户目录，避免便携版移动后外部配置失效。
pub fn sync_pawkit_ctl_to_stable_bin() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let sibling = current.parent()?.join("pawkit-ctl.exe");
    sync_pawkit_ctl_from_to(&sibling, &stable_pawkit_ctl_path())
}

pub fn sync_pawkit_ctl_from_to(src: &Path, dst: &Path) -> Option<PathBuf> {
    if !src.is_file() {
        return dst.is_file().then(|| dst.to_path_buf());
    }
    let src_bytes = std::fs::read(src).ok()?;
    if src_bytes.is_empty() {
        return None;
    }
    let needs_copy = match std::fs::read(dst) {
        Ok(existing) => existing != src_bytes,
        Err(_) => true,
    };
    if needs_copy {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = dst.with_extension("exe.tmp");
        if std::fs::write(&tmp, &src_bytes).is_ok() && std::fs::rename(&tmp, dst).is_err() {
            let _ = std::fs::copy(&tmp, dst);
            let _ = std::fs::remove_file(&tmp);
        }
    }
    dst.is_file().then(|| dst.to_path_buf())
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    host: Option<String>,
    origin: Option<String>,
    authorization: Option<String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<ParsedHttpRequest, (u16, &'static str)> {
    let deadline = Instant::now() + HTTP_READ_DEADLINE;
    let mut raw = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let mut header_end: Option<usize> = None;

    while header_end.is_none() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((408, "request_timeout"));
        };
        if remaining.is_zero() {
            return Err((408, "request_timeout"));
        }
        let _ = stream.set_read_timeout(Some(remaining.min(HTTP_READ_SLICE)));
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err((408, "request_timeout")),
        };
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = Some(pos + 4);
            break;
        }
        if raw.len() > MAX_HTTP_HEADER_BYTES {
            return Err((431, "headers_too_large"));
        }
    }

    let Some(hdr_end) = header_end else {
        return Err((400, "malformed_http_request"));
    };
    let header_str = std::str::from_utf8(&raw[..hdr_end]).map_err(|_| (400, "invalid_utf8"))?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().ok_or((400, "missing_request_line"))?;
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts
        .next()
        .ok_or((400, "missing_method"))?
        .to_ascii_uppercase();
    let target = req_parts.next().ok_or((400, "missing_path"))?;
    let path = target.split('?').next().unwrap_or(target).to_string();

    let mut host = None;
    let mut origin = None;
    let mut authorization = None;
    let mut content_length: usize = 0;
    let mut has_chunked = false;

    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.eq_ignore_ascii_case("host") {
            host = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("origin") {
            origin = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("authorization") {
            authorization = Some(val.to_string());
        } else if key.eq_ignore_ascii_case("content-length") {
            content_length = val.parse::<usize>().map_err(|_| (400, "invalid_content_length"))?;
        } else if key.eq_ignore_ascii_case("transfer-encoding")
            && val.to_ascii_lowercase().contains("chunked")
        {
            has_chunked = true;
        }
    }

    if has_chunked {
        return Err((411, "chunked_not_supported"));
    }
    if content_length > MAX_HTTP_BODY_BYTES {
        return Err((413, "payload_too_large"));
    }

    let mut body = raw[hdr_end..].to_vec();
    while body.len() < content_length {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((408, "request_timeout"));
        };
        if remaining.is_zero() {
            return Err((408, "request_timeout"));
        }
        let _ = stream.set_read_timeout(Some(remaining.min(HTTP_READ_SLICE)));
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err((408, "request_timeout")),
        };
        body.extend_from_slice(&chunk[..n]);
        if body.len() > MAX_HTTP_BODY_BYTES {
            return Err((413, "payload_too_large"));
        }
    }
    body.truncate(content_length);

    Ok(ParsedHttpRequest {
        method,
        path,
        host,
        origin,
        authorization,
        body,
    })
}

fn is_allowed_loopback_host(host: &str, bound_port: u16) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    trimmed == "127.0.0.1"
        || trimmed == "localhost"
        || trimmed == format!("127.0.0.1:{bound_port}")
        || trimmed == format!("localhost:{bound_port}")
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    extra_headers: &str,
    body: Option<&[u8]>,
) -> io::Result<()> {
    let bytes = body.unwrap_or(&[]);
    let content_type = if bytes.is_empty() {
        ""
    } else {
        "Content-Type: application/json; charset=utf-8\r\n"
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n{content_type}Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n{extra_headers}\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes())?;
    if !bytes.is_empty() {
        stream.write_all(bytes)?;
    }
    stream.flush()
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

fn parse_mcp_tool_action(name: &str, args: &Value) -> Result<RawAction, (&'static str, String)> {
    let Some(obj) = args.as_object() else {
        return Err(("INVALID_ARGUMENT", "工具参数必须是 JSON 对象".into()));
    };
    let str_opt = |k: &str| {
        obj.get(k)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    match name {
        "pawkit_notify" => {
            let title = str_opt("title").unwrap_or_default();
            Ok(RawAction::Notify {
                id: str_opt("id"),
                title,
                body: str_opt("body"),
                category: Some("mcp".into()),
            })
        }
        "pawkit_todo_add" => {
            let title = str_opt("title").unwrap_or_default();
            Ok(RawAction::TodoAdd {
                title,
                request_key: str_opt("request_key"),
                due_date: str_opt("due_date"),
                remind_time: str_opt("remind_time"),
            })
        }
        "pawkit_todo_add_batch" => {
            let Some(arr) = obj.get("items").and_then(Value::as_array) else {
                return Err(("INVALID_ARGUMENT", "items 必须是待办对象数组".into()));
            };
            let mut items = Vec::with_capacity(arr.len());
            for raw in arr {
                let Some(map) = raw.as_object() else {
                    return Err(("INVALID_ARGUMENT", "items 中每一项都必须是 JSON 对象".into()));
                };
                items.push(RawTodoBatchItem {
                    title: map
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    due_date: map
                        .get("due_date")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    remind_time: map
                        .get("remind_time")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                });
            }
            Ok(RawAction::TodoAddBatch {
                items,
                request_key: str_opt("request_key"),
            })
        }
        "pawkit_todo_list" => {
            let offset = obj
                .get("offset")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let limit = obj
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            Ok(RawAction::TodoList {
                view: str_opt("view"),
                offset,
                limit,
            })
        }
        "pawkit_todo_complete" => Ok(RawAction::TodoComplete {
            id: str_opt("id").unwrap_or_default(),
        }),
        "pawkit_todo_undo_batch" => Ok(RawAction::TodoUndoBatch {
            batch_id: str_opt("batch_id").unwrap_or_default(),
        }),
        "pawkit_calendar_create" => {
            let title = str_opt("title").unwrap_or_default();
            let remind = match obj.get("remind_before_minutes") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_i64() {
                    Some(n) if (i32::MIN as i64..=i32::MAX as i64).contains(&n) => Some(n as i32),
                    _ => {
                        return Err((
                            "INVALID_ARGUMENT",
                            "remind_before_minutes 必须是整数".into(),
                        ))
                    }
                },
            };
            let all_day = obj.get("all_day").and_then(Value::as_bool);
            Ok(RawAction::CalendarCreate {
                title,
                date: str_opt("date"),
                start_time: str_opt("start_time"),
                end_time: str_opt("end_time"),
                start: str_opt("start"),
                end: str_opt("end"),
                timezone: str_opt("timezone"),
                all_day,
                location: str_opt("location"),
                remind_before_minutes: remind,
                request_key: str_opt("request_key"),
            })
        }
        other => Err(("NOT_FOUND", format!("未知工具：{other}"))),
    }
}

pub(crate) fn handle_http_mcp_client(
    mut stream: TcpStream,
    bound_addr: SocketAddrV4,
    shared: &Mutex<ServerShared>,
    sync_tx: &SyncSender<PendingSyncCall>,
    wake: &(impl Fn() + ?Sized),
) -> io::Result<()> {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err((code, msg)) => {
            let body = serde_json::to_vec(&json!({"ok": false, "error": msg})).unwrap_or_default();
            return write_http_response(&mut stream, code, "Bad Request", "", Some(&body));
        }
    };

    // 1. Strict Host loopback check (anti-DNS-rebinding)
    let host_ok = req
        .host
        .as_deref()
        .is_some_and(|h| is_allowed_loopback_host(h, bound_addr.port()));
    if !host_ok {
        let body = serde_json::to_vec(&json!({"ok": false, "error": "forbidden_host"}))?;
        return write_http_response(&mut stream, 403, "Forbidden", "", Some(&body));
    }

    // 2. Reject any non-empty Origin header (anti-browser CSRF)
    if req.origin.as_deref().is_some_and(|o| !o.trim().is_empty()) {
        let body = serde_json::to_vec(&json!({"ok": false, "error": "forbidden_origin"}))?;
        return write_http_response(&mut stream, 403, "Forbidden", "", Some(&body));
    }

    // 3. Path check
    if req.path != "/mcp" {
        let body = serde_json::to_vec(&json!({"ok": false, "error": "not_found"}))?;
        return write_http_response(&mut stream, 404, "Not Found", "", Some(&body));
    }

    // 4. Method check (stateless Streamable HTTP: POST only)
    if req.method != "POST" {
        return write_http_response(
            &mut stream,
            405,
            "Method Not Allowed",
            "Allow: POST\r\n",
            None,
        );
    }

    // 5. Strict Bearer MCP token check
    let bearer = req
        .authorization
        .as_deref()
        .and_then(|h| {
            let trimmed = h.trim();
            if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
                Some(trimmed[7..].trim())
            } else {
                None
            }
        })
        .unwrap_or("");
    let auth_token_id = match shared.lock() {
        Ok(guard) => guard.verify_mcp_bearer(bearer),
        Err(_) => Err((500, "internal_error")),
    };
    let authed_token_id = match auth_token_id {
        Ok(tid) => tid,
        Err((status, err_code)) => {
            record_external_api_audit("http_mcp", "unauthorized", "mcp_auth", false, Some(err_code), 0);
            let reason = match status {
                401 => "Unauthorized",
                403 => "Forbidden",
                _ => "Internal Server Error",
            };
            let extra = if status == 401 {
                "WWW-Authenticate: Bearer realm=\"pawkit-mcp\"\r\n"
            } else {
                ""
            };
            let body = serde_json::to_vec(&json!({"ok": false, "error": err_code}))?;
            return write_http_response(&mut stream, status, reason, extra, Some(&body));
        }
    };

    // 6. JSON-RPC 2.0 parse & dispatch
    let rpc: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => {
            let body = serde_json::to_vec(&jsonrpc_err(Value::Null, -32700, "Parse error"))?;
            return write_http_response(&mut stream, 400, "Bad Request", "", Some(&body));
        }
    };
    let method = rpc.get("method").and_then(Value::as_str).unwrap_or("");
    let id = rpc.get("id").cloned();
    let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications (no id or notifications/*) return 202 Accepted
    if method.starts_with("notifications/") || id.is_none() {
        return write_http_response(&mut stream, 202, "Accepted", "", None);
    }
    let req_id = id.unwrap_or(Value::Null);

    let reply = match method {
        "initialize" => {
            let req_ver = params.get("protocolVersion").and_then(Value::as_str);
            jsonrpc_ok(req_id, build_mcp_initialize_result(req_ver))
        }
        "server/discover" => jsonrpc_ok(req_id, build_mcp_discover_result()),
        "ping" => jsonrpc_ok(req_id, json!({})),
        "tools/list" => jsonrpc_ok(req_id, mcp_tools_list_value()),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match parse_mcp_tool_action(tool_name, &arguments) {
                Err((code, msg)) => {
                    let (local_date, local_weekday) = local_date_and_weekday();
                    record_external_api_audit(
                        "http_mcp",
                        &authed_token_id,
                        tool_name,
                        false,
                        Some(code),
                        0,
                    );
                    let payload = json!({
                        "api_version": 1,
                        "ok": false,
                        "local_date": local_date,
                        "local_weekday": local_weekday,
                        "error": { "code": code, "message": msg }
                    });
                    jsonrpc_ok(
                        req_id,
                        json!({
                            "resultType": "complete",
                            "content": [{ "type": "text", "text": payload.to_string() }],
                            "isError": true
                        }),
                    )
                }
                Ok(action) => {
                    let plan = match shared.lock() {
                        Ok(mut guard) => guard.plan_mcp_action(bearer, action, Instant::now()),
                        Err(_) => DispatchPlan::Immediate {
                            response: json!({
                                "api_version": 1,
                                "ok": false,
                                "error": { "code": "INTERNAL_ERROR", "message": "服务内部锁异常" }
                            }),
                            should_wake: false,
                            audit_token: authed_token_id.clone(),
                            audit_action: "internal",
                        },
                    };
                    let (biz_resp, should_wake) =
                        execute_dispatch_plan(plan, "http_mcp", sync_tx, wake);
                    if should_wake {
                        wake();
                    }
                    let is_err = biz_resp.get("ok").and_then(Value::as_bool) != Some(true);
                    jsonrpc_ok(
                        req_id,
                        json!({
                            "resultType": "complete",
                            "content": [{ "type": "text", "text": biz_resp.to_string() }],
                            "isError": is_err
                        }),
                    )
                }
            }
        }
        other => jsonrpc_err(req_id, -32601, &format!("Method not found: {other}")),
    };

    let body = serde_json::to_vec(&reply)?;
    write_http_response(&mut stream, 200, "OK", "", Some(&body))
}
