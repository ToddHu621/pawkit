//! 小兜 · Pawkit 轻量控制台程序（标准 Windows 控制台子系统，零 GUI 依赖）：
//! - 脚本零 Token CLI：`pawkit-ctl status | notify | todo add | calendar create`
//!   - `--json` 强制输出单行纯 ASCII JSON（非 ASCII 字符按 `\uXXXX` / UTF-16 代理对转义），
//!     彻底解决 Windows PowerShell 5.1（CP936/GBK）管道解码中文与 Emoji 乱码问题；
//!   - `--input-file` 支持 UTF-8 有无 BOM，`--stdin` 读取 UTF-8 至 EOF；
//! - AI 通用兜底 stdio MCP：`pawkit-ctl mcp`
//!   - `initialize` / `server/discover` / `ping` / `tools/list` 毫秒级本地直答（远低于 Codex 10s 超时）；
//!   - `tools/call` 懒连运行中的 `pawkit.exe` 本地回环服务；桌面离线时返回结构化 `DESKTOP_OFFLINE`；
//!   - stdout 严禁输出任何日志，仅用于 JSON-RPC 2.0 协议帧。

use serde_json::{json, Map, Value};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const DEFAULT_PORT: u16 = 47921;
const PROTOCOL_VERSION: u8 = 1;
const MCP_VERSION_LEGACY: &str = "2025-11-25";
const MCP_VERSION_STATELESS: &str = "2026-07-28";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenProfile {
    Api,
    Script,
    Mcp,
}

impl TokenProfile {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "api" | "local" | "default" => Some(Self::Api),
            "script" | "notify" => Some(Self::Script),
            "mcp" => Some(Self::Mcp),
            _ => None,
        }
    }

    fn token_filename(self) -> &'static str {
        match self {
            Self::Api => "notice-api-token.txt",
            Self::Script => "notice-script-token.txt",
            Self::Mcp => "notice-mcp-token.txt",
        }
    }
}

/// 将任意 JSON 序列化为单行纯 ASCII 字符串（所有非 ASCII 字符严格转义为 `\uXXXX` 或 UTF-16 代理对），
/// 保证 Windows PowerShell 5.1（GBK 代码页 936）下 `ConvertFrom-Json` 零乱码。
pub fn to_ascii_json(value: &Value) -> String {
    let raw = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
    escape_non_ascii_json(&raw)
}

fn escape_non_ascii_json(json_str: &str) -> String {
    let mut out = String::with_capacity(json_str.len() + 32);
    for ch in json_str.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "\\u{unit:04x}");
            }
        }
    }
    out
}

/// 稳定退出码映射（与方案 §5.3 完全对齐）。
pub fn exit_code_for_error(code: &str) -> u8 {
    match code.trim().to_ascii_uppercase().as_str() {
        "INVALID_ARGUMENT" | "UNSUPPORTED_VALUE" | "INVALID_TITLE" | "INVALID_REQUEST"
        | "UNSUPPORTED_VERSION" => 2,
        "DESKTOP_OFFLINE" | "BUSY" | "SERVER_BUSY" | "TIMEOUT" | "RATE_LIMITED"
        | "READ_TIMEOUT" => 3,
        "UNAUTHORIZED" | "PERMISSION_DENIED" | "FEATURE_DISABLED" => 4,
        "KEY_CONFLICT" | "NOT_FOUND" => 5,
        "SAVE_FAILED" => 6,
        _ => 1,
    }
}

fn extract_error_code(resp: &Value) -> String {
    if let Some(code) = resp
        .pointer("/error/code")
        .and_then(Value::as_str)
        .or_else(|| resp.get("error_code").and_then(Value::as_str))
        .or_else(|| resp.get("error").and_then(Value::as_str))
    {
        code.trim().to_ascii_uppercase()
    } else {
        "INTERNAL_ERROR".into()
    }
}

fn extract_error_message(resp: &Value) -> String {
    if let Some(msg) = resp.pointer("/error/message").and_then(Value::as_str) {
        return msg.to_owned();
    }
    match extract_error_code(resp).as_str() {
        "DESKTOP_OFFLINE" => "小兜桌面未运行，请先打开小兜后再试。".into(),
        "UNAUTHORIZED" => "令牌无效或已重置，请检查配置。".into(),
        "PERMISSION_DENIED" => "当前令牌缺少该操作权限。".into(),
        "FEATURE_DISABLED" => "对应功能开关未在小兜设置中开启。".into(),
        "RATE_LIMITED" => "调用过于频繁，请稍后再试。".into(),
        other => format!("请求失败（{other}）"),
    }
}

fn resolve_config_dir_with(
    mut get_env: impl FnMut(&str) -> Option<std::ffi::OsString>,
) -> PathBuf {
    for key in [
        "PAWKIT_DATA_DIR",
        "PAWKIT_CONFIG_DIR",
        "PEEKO_DATA_DIR",
        "JINBAO_DATA_DIR",
    ] {
        if let Some(override_dir) = get_env(key) {
            let p = PathBuf::from(override_dir);
            if !p.as_os_str().is_empty() {
                return p;
            }
        }
    }
    if let Some(appdata) = get_env("APPDATA").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(appdata);
        let pawkit_dir = base.join("Pawkit");
        if pawkit_dir.exists() {
            return pawkit_dir;
        }
        let legacy_peeko = base.join("Peeko");
        if legacy_peeko.exists() {
            return legacy_peeko;
        }
        return pawkit_dir;
    }
    PathBuf::from(".")
}

fn pawkit_config_dir() -> PathBuf {
    resolve_config_dir_with(|k| std::env::var_os(k))
}

fn discover_port(explicit: Option<u16>) -> u16 {
    if let Some(p) = explicit.filter(|&p| p >= 1024) {
        return p;
    }
    if let Ok(raw) = std::env::var("PAWKIT_PORT") {
        if let Ok(p) = raw.trim().parse::<u16>() {
            if p >= 1024 {
                return p;
            }
        }
    }
    let settings_path = pawkit_config_dir().join("settings.json");
    if let Ok(raw) = std::fs::read_to_string(settings_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(p) = val
                .get("notice_api_port")
                .and_then(Value::as_u64)
                .and_then(|n| u16::try_from(n).ok())
                .filter(|&p| p >= 1024)
            {
                return p;
            }
        }
    }
    DEFAULT_PORT
}

fn read_token_file(path: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("无法读取令牌文件 {}：{e}", path.display()))?;
    let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err(format!("令牌文件为空：{}", path.display()));
    }
    Ok(trimmed.to_owned())
}

fn read_named_token_from_dir(dir: &Path, name: &str) -> Result<String, String> {
    let target = name.trim().to_ascii_lowercase();
    if target.is_empty() {
        return Err("令牌名称不能为空".into());
    }
    if target == "hook" {
        return Err("内部保留名称 'hook' 不可用于外部调用".into());
    }
    // 优先匹配 notice-scoped-tokens.json 中的自定义限权令牌：
    // 若升级前用户已创建名为 local / default / notify 的自定义限权令牌，确保选中或暂停它时绝不越权回退到内置主令牌（AI-04）。
    let path = dir.join("notice-scoped-tokens.json");
    if let Ok(raw) = std::fs::read_to_string(&path) {
        let list: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("解析命名令牌文件失败：{e}"))?;
        let arr = list
            .as_array()
            .ok_or_else(|| "命名令牌文件格式无效".to_string())?;
        for item in arr {
            if item
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.eq_ignore_ascii_case(&target))
            {
                if let Some(tok) = item
                    .get("token")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Ok(tok.to_owned());
                }
                return Err(format!("命名令牌 '{target}' 记录缺少有效密钥"));
            }
        }
    }
    match target.as_str() {
        "api" | "local" | "default" => read_token_file(&dir.join("notice-api-token.txt")),
        "script" | "notify" => read_token_file(&dir.join("notice-script-token.txt")),
        "mcp" => read_token_file(&dir.join("notice-mcp-token.txt")),
        _ => Err(format!(
            "未找到名为 '{target}' 的命名令牌（请先在小兜设置中创建）"
        )),
    }
}

fn resolve_token(
    explicit: Option<&str>,
    token_file: Option<&Path>,
    token_name: Option<&str>,
    profile: TokenProfile,
) -> Result<String, String> {
    if let Some(t) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(t.to_owned());
    }
    if let Some(path) = token_file {
        return read_token_file(path);
    }
    if let Some(name) = token_name.map(str::trim).filter(|s| !s.is_empty()) {
        return read_named_token_from_dir(&pawkit_config_dir(), name);
    }
    if profile == TokenProfile::Mcp {
        if let Ok(t) = std::env::var("PAWKIT_MCP_TOKEN") {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_owned());
            }
        }
    }
    if let Ok(t) = std::env::var("PAWKIT_TOKEN") {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }
    let default_path = pawkit_config_dir().join(profile.token_filename());
    read_token_file(&default_path)
}

fn send_ndjson_request(port: u16, payload: &Value) -> Value {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(_) => {
            return json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": {
                    "code": "DESKTOP_OFFLINE",
                    "message": "请先打开小兜，再重试此操作。"
                }
            });
        }
    };
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut line = match serde_json::to_vec(payload) {
        Ok(b) => b,
        Err(e) => {
            return json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": { "code": "INVALID_ARGUMENT", "message": format!("请求序列化失败：{e}") }
            });
        }
    };
    line.push(b'\n');
    if let Err(e) = stream.write_all(&line).and_then(|_| stream.flush()) {
        return json!({
            "api_version": PROTOCOL_VERSION,
            "ok": false,
            "error": { "code": "DESKTOP_OFFLINE", "message": format!("发送到小兜失败：{e}") }
        });
    }
    let mut reader = BufReader::new(stream);
    let mut resp_line = String::new();
    match reader.read_line(&mut resp_line) {
        Ok(0) => json!({
            "api_version": PROTOCOL_VERSION,
            "ok": false,
            "error": { "code": "TIMEOUT", "message": "小兜连接意外断开，未收到回执。" },
            "outcome_unknown": true
        }),
        Ok(_) => serde_json::from_str::<Value>(resp_line.trim()).unwrap_or_else(|_| {
            json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": { "code": "INTERNAL_ERROR", "message": "小兜返回了无法解析的回执。" }
            })
        }),
        Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => {
            json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": { "code": "TIMEOUT", "message": "等待小兜回执超时。" },
                "outcome_unknown": true
            })
        }
        Err(e) => json!({
            "api_version": PROTOCOL_VERSION,
            "ok": false,
            "error": { "code": "DESKTOP_OFFLINE", "message": format!("读取小兜回执失败：{e}") }
        }),
    }
}

fn read_json_object_from_file(path: &Path) -> Result<Map<String, Value>, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("无法读取输入文件 {}：{e}", path.display()))?;
    parse_json_object_bytes(&bytes)
}

fn read_json_object_from_stdin() -> Result<Map<String, Value>, String> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(256 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取标准输入失败：{e}"))?;
    parse_json_object_bytes(&bytes)
}

fn parse_json_object_bytes(bytes: &[u8]) -> Result<Map<String, Value>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "输入内容必须是 UTF-8 编码".to_string())?;
    let cleaned = text.trim_start_matches('\u{feff}').trim();
    let val: Value =
        serde_json::from_str(cleaned).map_err(|e| format!("JSON 解析失败：{e}"))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| "输入 JSON 必须是顶层对象 {...}".into())
}

pub fn format_human_cli_ok(resp: &Value) -> String {
    let action = resp.get("action").and_then(Value::as_str).unwrap_or("");
    if action == "todo_list"
        || resp
            .pointer("/result/items")
            .and_then(Value::as_array)
            .is_some()
            && resp.pointer("/result/view").is_some()
    {
        let view = resp
            .pointer("/result/view")
            .and_then(Value::as_str)
            .unwrap_or("all");
        let empty_vec = Vec::new();
        let items = resp
            .pointer("/result/items")
            .and_then(Value::as_array)
            .unwrap_or(&empty_vec);
        let total = resp
            .pointer("/result/total")
            .and_then(Value::as_u64)
            .unwrap_or(items.len() as u64);
        if items.is_empty() {
            return format!("OK: 暂无待办事项（视图: {view}，共 0 条）");
        }
        let mut lines = Vec::with_capacity(items.len() + 1);
        lines.push(format!(
            "OK: 待办清单（视图: {view}，显示 {} / 共 {total} 条）",
            items.len()
        ));
        for item in items {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("(无标题)");
            let id = item.get("id").and_then(Value::as_str).unwrap_or("-");
            let done = item.get("done").and_then(Value::as_bool) == Some(true);
            let status_raw = item.get("status").and_then(Value::as_str).unwrap_or("today");
            let badge = if done || status_raw == "done" {
                "[已完成]"
            } else {
                match status_raw {
                    "missed" => "[已错过]",
                    "upcoming" => "[即将]",
                    _ => "[待办]",
                }
            };
            let mut meta = Vec::new();
            if let Some(d) = item
                .get("due_date")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                meta.push(d.to_owned());
            }
            if let Some(t) = item
                .get("remind_time")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                meta.push(t.to_owned());
            }
            if let Some(rep) = item
                .get("repeat")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "单次")
            {
                meta.push(rep.to_owned());
            }
            if meta.is_empty() {
                lines.push(format!("- {badge} {title} (id: {id})"));
            } else {
                lines.push(format!("- {badge} {title} · {} (id: {id})", meta.join(" ")));
            }
        }
        return lines.join("\n");
    }
    if action == "todo_add_batch" {
        let count = resp
            .pointer("/result/count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let batch_id = resp
            .pointer("/result/batch_id")
            .and_then(Value::as_str)
            .unwrap_or("-");
        return format!("OK: 已批量添加 {count} 条待办（batch_id: {batch_id}）");
    }
    if action == "todo_undo_batch" {
        let count = resp
            .pointer("/result/removed_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let batch_id = resp
            .pointer("/result/batch_id")
            .and_then(Value::as_str)
            .unwrap_or("-");
        return format!("OK: 已撤销 {count} 条待办（batch_id: {batch_id}）");
    }
    if let Some(summary) = resp
        .pointer("/result/summary")
        .and_then(Value::as_str)
        .or_else(|| resp.pointer("/result/title").and_then(Value::as_str))
    {
        if action == "todo_complete" {
            let already = resp.pointer("/result/state").and_then(Value::as_str) == Some("already_done");
            if already {
                return format!("OK: 「{summary}」此前已完成");
            }
            return format!("OK: 已完成「{summary}」");
        }
        return format!("OK: {summary}");
    }
    if action == "notify" {
        if let Some(id) = resp.pointer("/result/id").and_then(Value::as_str) {
            return format!("OK: 已发送提醒（id: {id}）");
        }
    }
    if action == "status" {
        let ver = resp.get("app_version").and_then(Value::as_str).unwrap_or("?");
        let date = resp.get("local_date").and_then(Value::as_str).unwrap_or("?");
        let wd = resp.get("local_weekday").and_then(Value::as_str).unwrap_or("");
        return format!("OK: Pawkit {ver} ({date} {wd})");
    }
    "OK".to_owned()
}

fn emit_cli_result(resp: &Value, json_mode: bool) -> ExitCode {
    let ok = resp.get("ok").and_then(Value::as_bool) == Some(true);
    if json_mode {
        println!("{}", to_ascii_json(resp));
    } else if ok {
        println!("{}", format_human_cli_ok(resp));
    } else {
        let code = extract_error_code(resp);
        let msg = extract_error_message(resp);
        eprintln!("ERROR [{code}]: {msg}");
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(exit_code_for_error(&extract_error_code(resp)))
    }
}

fn emit_cli_error(code: &str, message: &str, json_mode: bool) -> ExitCode {
    let resp = json!({
        "api_version": PROTOCOL_VERSION,
        "ok": false,
        "error": { "code": code, "message": message }
    });
    emit_cli_result(&resp, json_mode)
}

#[derive(Default)]
struct CommonFlags {
    port: Option<u16>,
    token: Option<String>,
    token_file: Option<PathBuf>,
    token_name: Option<String>,
    profile: Option<TokenProfile>,
    input_file: Option<PathBuf>,
    use_stdin: bool,
    json_mode: bool,
    help: bool,
}

fn parse_common_flag(
    arg: &str,
    iter: &mut std::iter::Peekable<std::vec::IntoIter<String>>,
    flags: &mut CommonFlags,
) -> Result<bool, String> {
    match arg {
        "-h" | "--help" => {
            flags.help = true;
            Ok(true)
        }
        "--json" => {
            flags.json_mode = true;
            Ok(true)
        }
        "--stdin" => {
            flags.use_stdin = true;
            Ok(true)
        }
        "--port" => {
            let v = iter.next().ok_or("--port 缺少端口号")?;
            let p = v.parse::<u16>().map_err(|_| format!("无效端口号：{v}"))?;
            flags.port = Some(p);
            Ok(true)
        }
        "--token" => {
            flags.token = Some(iter.next().ok_or("--token 缺少令牌值")?);
            Ok(true)
        }
        "--token-file" => {
            flags.token_file = Some(PathBuf::from(iter.next().ok_or("--token-file 缺少路径")?));
            Ok(true)
        }
        "--token-name" => {
            flags.token_name = Some(iter.next().ok_or("--token-name 缺少令牌名称")?);
            Ok(true)
        }
        "--profile" => {
            let v = iter.next().ok_or("--profile 缺少配置名（api|script|mcp）")?;
            flags.profile = Some(
                TokenProfile::parse(&v)
                    .ok_or_else(|| format!("未知 profile：{v}（可选 api / script / mcp）"))?,
            );
            Ok(true)
        }
        "--input-file" => {
            flags.input_file = Some(PathBuf::from(iter.next().ok_or("--input-file 缺少文件路径")?));
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn print_root_help() {
    println!(
        "pawkit-ctl {} - 小兜 · Pawkit 轻量控制台入口\n\
         \n\
         用法:\n\
         \x20 pawkit-ctl status [--token-name <名> | --profile api|script|mcp] [--port <p>] [--json]\n\
         \x20 pawkit-ctl notify --title <标题> [--body <正文>] [--token-name <名>] [--input-file <f> | --stdin] [--json]\n\
         \x20 pawkit-ctl todo add [<标题>] [--due-date YYYY-MM-DD] [--remind-time HH:MM] [--request-key <键>] [--json]\n\
         \x20 pawkit-ctl todo add-batch [--request-key <键>] (--input-file <f> | --stdin) [--json]\n\
         \x20 pawkit-ctl todo list [--view all|today|upcoming|missed|done] [--offset N] [--limit N] [--json]\n\
         \x20 pawkit-ctl todo complete <id> [--json]\n\
         \x20 pawkit-ctl todo undo-batch <batch_id> [--json]\n\
         \x20 pawkit-ctl calendar create [--title <标题>] [--date YYYY-MM-DD] [--start-time HH:MM] [--end-time HH:MM]\n\
         \x20                            [--remind <0|1-120>] [--location <地点>] [--request-key <键>] [--input-file <f>] [--json]\n\
         \x20 pawkit-ctl mcp [--port <p>] [--token-name <名> | --token <t> | --token-file <f>]\n\
         \n\
         说明:\n\
         \x20 --json 输出单行纯 ASCII JSON（非 ASCII 转义为 \\uXXXX），兼容 PowerShell 5.1/7。\n\
         \x20 退出码: 0 成功 | 2 参数错误 | 3 离线/繁忙/超时 | 4 未授权/未开启 | 5 键冲突/不存在 | 6 写盘失败 | 1 内部错误",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_status_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        match parse_common_flag(&arg, &mut iter, &mut flags) {
            Ok(true) => {}
            Ok(false) => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("status 不支持的参数：{arg}"),
                    flags.json_mode,
                );
            }
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    }
    if flags.help {
        println!("用法: pawkit-ctl status [--token-name <名> | --profile api|script|mcp] [--port <p>] [--token <t>] [--json]");
        return ExitCode::SUCCESS;
    }
    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    let port = discover_port(flags.port);
    let resp = send_ndjson_request(
        port,
        &json!({
            "version": PROTOCOL_VERSION,
            "token": token,
            "source": "pawkit-ctl",
            "method": "status"
        }),
    );
    emit_cli_result(&resp, flags.json_mode)
}

fn run_notify_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut title: Option<String> = None;
    let mut body: Option<String> = None;
    let mut category: Option<String> = None;
    let mut id: Option<String> = None;

    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        match parse_common_flag(&arg, &mut iter, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--title" | "--summary" => {
                let Ok(v) = iter.next().ok_or("--title 缺少标题") else {
                    return emit_cli_error("INVALID_ARGUMENT", "--title 缺少标题", flags.json_mode);
                };
                title = Some(v);
            }
            "--body" => {
                let Ok(v) = iter.next().ok_or("--body 缺少正文") else {
                    return emit_cli_error("INVALID_ARGUMENT", "--body 缺少正文", flags.json_mode);
                };
                body = Some(v);
            }
            "--category" => {
                let Ok(v) = iter.next().ok_or("--category 缺少分类") else {
                    return emit_cli_error("INVALID_ARGUMENT", "--category 缺少分类", flags.json_mode);
                };
                category = Some(v);
            }
            "--id" => {
                let Ok(v) = iter.next().ok_or("--id 缺少标识") else {
                    return emit_cli_error("INVALID_ARGUMENT", "--id 缺少标识", flags.json_mode);
                };
                id = Some(v);
            }
            other if !other.starts_with('-') && title.is_none() => {
                title = Some(other.to_owned());
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("notify 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        println!("用法: pawkit-ctl notify --title <标题> [--body <正文>] [--profile script|api] [--input-file <f> | --stdin] [--json]");
        return ExitCode::SUCCESS;
    }
    if flags.input_file.is_some() && flags.use_stdin {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            "不能同时指定 --input-file 与 --stdin",
            flags.json_mode,
        );
    }
    let mut obj = if let Some(path) = &flags.input_file {
        match read_json_object_from_file(path) {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else if flags.use_stdin {
        match read_json_object_from_stdin() {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else {
        Map::new()
    };

    if let Some(t) = title {
        obj.insert("title".into(), Value::String(t));
    } else if let Some(s) = obj.get("summary").and_then(Value::as_str).map(str::to_owned) {
        obj.entry("title".to_string()).or_insert(Value::String(s));
    }
    if let Some(b) = body {
        obj.insert("body".into(), Value::String(b));
    }
    if let Some(c) = category {
        obj.insert("category".into(), Value::String(c));
    }
    if let Some(i) = id {
        obj.insert("id".into(), Value::String(i));
    }

    if obj
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        return emit_cli_error("INVALID_ARGUMENT", "缺少通知标题 --title", flags.json_mode);
    }

    // 最小权限默认使用 script 专用 notify 令牌
    let profile = flags.profile.unwrap_or(TokenProfile::Script);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    obj.insert("version".into(), json!(PROTOCOL_VERSION));
    obj.insert("token".into(), Value::String(token));
    obj.insert("source".into(), json!("pawkit-ctl"));
    obj.insert("method".into(), json!("notify"));

    let port = discover_port(flags.port);
    let resp = send_ndjson_request(port, &Value::Object(obj));
    emit_cli_result(&resp, flags.json_mode)
}

fn read_json_value_from_file(path: &Path) -> Result<Value, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("无法读取输入文件 {}：{e}", path.display()))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "输入内容必须是 UTF-8 编码".to_string())?;
    let cleaned = text.trim_start_matches('\u{feff}').trim();
    serde_json::from_str(cleaned).map_err(|e| format!("JSON 解析失败：{e}"))
}

fn read_json_value_from_stdin() -> Result<Value, String> {
    let mut bytes = Vec::new();
    io::stdin()
        .take(256 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取标准输入失败：{e}"))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "输入内容必须是 UTF-8 编码".to_string())?;
    let cleaned = text.trim_start_matches('\u{feff}').trim();
    serde_json::from_str(cleaned).map_err(|e| format!("JSON 解析失败：{e}"))
}

fn print_todo_help() {
    println!(
        "用法:\n\
         \x20 pawkit-ctl todo add [<标题>] [--due-date YYYY-MM-DD] [--remind-time HH:MM] [--request-key <键>] [--input-file <f> | --stdin] [--json]\n\
         \x20 pawkit-ctl todo add-batch [--request-key <键>] (--input-file <f> | --stdin) [--json]\n\
         \x20 pawkit-ctl todo list [--view all|today|upcoming|missed|done] [--offset N] [--limit N] [--json]\n\
         \x20 pawkit-ctl todo complete <id> [--json]\n\
         \x20 pawkit-ctl todo undo-batch <batch_id> [--json]"
    );
}

fn run_todo_cmd(args: Vec<String>) -> ExitCode {
    let mut iter = args.into_iter();
    let Some(sub) = iter.next() else {
        print_todo_help();
        return ExitCode::from(2);
    };
    if sub == "-h" || sub == "--help" {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    let rest: Vec<String> = iter.collect();
    match sub.as_str() {
        "add" => run_todo_add_cmd(rest),
        "add-batch" => run_todo_add_batch_cmd(rest),
        "list" => run_todo_list_cmd(rest),
        "complete" => run_todo_complete_cmd(rest),
        "undo-batch" => run_todo_undo_batch_cmd(rest),
        _ => emit_cli_error(
            "INVALID_ARGUMENT",
            &format!("未知 todo 子命令：{sub}（支持 add / add-batch / list / complete / undo-batch）"),
            rest.iter().any(|a| a == "--json"),
        ),
    }
}

fn run_todo_add_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut title: Option<String> = None;
    let mut due_date: Option<String> = None;
    let mut remind_time: Option<String> = None;
    let mut request_key: Option<String> = None;
    let mut rest = args.into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--title" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--title 缺少标题", flags.json_mode);
                };
                title = Some(v);
            }
            "--due-date" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--due-date 缺少日期", flags.json_mode);
                };
                due_date = Some(v);
            }
            "--remind-time" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--remind-time 缺少时刻", flags.json_mode);
                };
                remind_time = Some(v);
            }
            "--request-key" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error(
                        "INVALID_ARGUMENT",
                        "--request-key 缺少键值",
                        flags.json_mode,
                    );
                };
                request_key = Some(v);
            }
            other if !other.starts_with('-') && title.is_none() => {
                title = Some(other.to_owned());
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("todo add 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    if flags.input_file.is_some() && flags.use_stdin {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            "不能同时指定 --input-file 与 --stdin",
            flags.json_mode,
        );
    }
    let mut obj = if let Some(path) = &flags.input_file {
        match read_json_object_from_file(path) {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else if flags.use_stdin {
        match read_json_object_from_stdin() {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else {
        Map::new()
    };

    if let Some(t) = title {
        obj.insert("title".into(), Value::String(t));
    }
    if let Some(d) = due_date {
        obj.insert("due_date".into(), Value::String(d));
    }
    if let Some(rt) = remind_time {
        obj.insert("remind_time".into(), Value::String(rt));
    }
    if let Some(rk) = request_key {
        if let Some(existing) = obj.get("request_key").and_then(Value::as_str) {
            if existing != rk {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    "命令行 --request-key 与 JSON 内 request_key 冲突",
                    flags.json_mode,
                );
            }
        }
        obj.insert("request_key".into(), Value::String(rk));
    }

    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    obj.insert("version".into(), json!(PROTOCOL_VERSION));
    obj.insert("token".into(), Value::String(token));
    obj.insert("source".into(), json!("pawkit-ctl"));
    obj.insert("method".into(), json!("todo_add"));

    let port = discover_port(flags.port);
    let resp = send_ndjson_request(port, &Value::Object(obj));
    emit_cli_result(&resp, flags.json_mode)
}

fn run_todo_add_batch_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut request_key: Option<String> = None;
    let mut rest = args.into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--request-key" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error(
                        "INVALID_ARGUMENT",
                        "--request-key 缺少键值",
                        flags.json_mode,
                    );
                };
                request_key = Some(v);
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("todo add-batch 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    if flags.input_file.is_some() && flags.use_stdin {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            "不能同时指定 --input-file 与 --stdin",
            flags.json_mode,
        );
    }
    let raw_val = if let Some(path) = &flags.input_file {
        match read_json_value_from_file(path) {
            Ok(v) => v,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else if flags.use_stdin {
        match read_json_value_from_stdin() {
            Ok(v) => v,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            "todo add-batch 需要通过 --input-file 或 --stdin 提供 JSON",
            flags.json_mode,
        );
    };

    let mut obj = match raw_val {
        Value::Object(m) => m,
        Value::Array(arr) => {
            let mut m = Map::new();
            m.insert("items".into(), Value::Array(arr));
            m
        }
        _ => {
            return emit_cli_error(
                "INVALID_ARGUMENT",
                "批量输入 JSON 必须是 {\"items\":[...]} 对象或数组",
                flags.json_mode,
            );
        }
    };
    if let Some(rk) = request_key {
        if let Some(existing) = obj.get("request_key").and_then(Value::as_str) {
            if existing != rk {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    "命令行 --request-key 与 JSON 内 request_key 冲突",
                    flags.json_mode,
                );
            }
        }
        obj.insert("request_key".into(), Value::String(rk));
    }

    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    obj.insert("version".into(), json!(PROTOCOL_VERSION));
    obj.insert("token".into(), Value::String(token));
    obj.insert("source".into(), json!("pawkit-ctl"));
    obj.insert("method".into(), json!("todo_add_batch"));

    let port = discover_port(flags.port);
    let resp = send_ndjson_request(port, &Value::Object(obj));
    emit_cli_result(&resp, flags.json_mode)
}

fn run_todo_list_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut view = "all".to_owned();
    let mut offset: usize = 0;
    let mut limit: usize = 20;
    let mut rest = args.into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--view" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--view 缺少视图名", flags.json_mode);
                };
                view = v;
            }
            "--offset" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--offset 缺少数字", flags.json_mode);
                };
                match v.parse::<usize>() {
                    Ok(n) => offset = n,
                    Err(_) => {
                        return emit_cli_error(
                            "INVALID_ARGUMENT",
                            &format!("--offset 必须是非负整数：{v}"),
                            flags.json_mode,
                        );
                    }
                }
            }
            "--limit" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--limit 缺少数字", flags.json_mode);
                };
                match v.parse::<usize>() {
                    Ok(n) => limit = n,
                    Err(_) => {
                        return emit_cli_error(
                            "INVALID_ARGUMENT",
                            &format!("--limit 必须是正整数：{v}"),
                            flags.json_mode,
                        );
                    }
                }
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("todo list 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    let port = discover_port(flags.port);
    let resp = send_ndjson_request(
        port,
        &json!({
            "version": PROTOCOL_VERSION,
            "token": token,
            "source": "pawkit-ctl",
            "method": "todo_list",
            "view": view,
            "offset": offset,
            "limit": limit
        }),
    );
    emit_cli_result(&resp, flags.json_mode)
}

fn run_todo_complete_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut id: Option<String> = None;
    let mut rest = args.into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--id" => id = rest.next(),
            other if !other.starts_with('-') && id.is_none() => id = Some(other.to_owned()),
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("todo complete 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    let Some(id) = id.filter(|s| !s.trim().is_empty()) else {
        return emit_cli_error("INVALID_ARGUMENT", "缺少待办 id", flags.json_mode);
    };
    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    let port = discover_port(flags.port);
    let resp = send_ndjson_request(
        port,
        &json!({
            "version": PROTOCOL_VERSION,
            "token": token,
            "source": "pawkit-ctl",
            "method": "todo_complete",
            "id": id
        }),
    );
    emit_cli_result(&resp, flags.json_mode)
}

fn run_todo_undo_batch_cmd(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut batch_id: Option<String> = None;
    let mut rest = args.into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--batch-id" => batch_id = rest.next(),
            other if !other.starts_with('-') && batch_id.is_none() => {
                batch_id = Some(other.to_owned())
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("todo undo-batch 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        print_todo_help();
        return ExitCode::SUCCESS;
    }
    let Some(batch_id) = batch_id.filter(|s| !s.trim().is_empty()) else {
        return emit_cli_error("INVALID_ARGUMENT", "缺少 batch_id", flags.json_mode);
    };
    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    let port = discover_port(flags.port);
    let resp = send_ndjson_request(
        port,
        &json!({
            "version": PROTOCOL_VERSION,
            "token": token,
            "source": "pawkit-ctl",
            "method": "todo_undo_batch",
            "batch_id": batch_id
        }),
    );
    emit_cli_result(&resp, flags.json_mode)
}

fn run_calendar_cmd(args: Vec<String>) -> ExitCode {
    let mut iter = args.into_iter();
    let Some(sub) = iter.next() else {
        println!("用法: pawkit-ctl calendar create [--title <标题>] [--date YYYY-MM-DD] [--start-time HH:MM] [--end-time HH:MM] [--remind <0|1-120>] [--request-key <键>] [--input-file <f>] [--json]");
        return ExitCode::from(2);
    };
    if sub == "-h" || sub == "--help" {
        println!("用法: pawkit-ctl calendar create [--title <标题>] [--date YYYY-MM-DD] [--start-time HH:MM] [--end-time HH:MM] [--remind <0|1-120>] [--request-key <键>] [--input-file <f>] [--json]");
        return ExitCode::SUCCESS;
    }
    if sub != "create" {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            &format!("未知 calendar 子命令：{sub}（阶段 1 支持 calendar create）"),
            false,
        );
    }

    let mut flags = CommonFlags::default();
    let mut title: Option<String> = None;
    let mut date: Option<String> = None;
    let mut start_time: Option<String> = None;
    let mut end_time: Option<String> = None;
    let mut start: Option<String> = None;
    let mut end: Option<String> = None;
    let mut timezone: Option<String> = None;
    let mut location: Option<String> = None;
    let mut remind: Option<i32> = None;
    let mut request_key: Option<String> = None;
    let mut all_day = false;

    let mut rest = iter.collect::<Vec<_>>().into_iter().peekable();
    while let Some(arg) = rest.next() {
        match parse_common_flag(&arg, &mut rest, &mut flags) {
            Ok(true) => continue,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
            Ok(false) => {}
        }
        match arg.as_str() {
            "--title" => title = rest.next(),
            "--date" => date = rest.next(),
            "--start-time" => start_time = rest.next(),
            "--end-time" => end_time = rest.next(),
            "--start" => start = rest.next(),
            "--end" => end = rest.next(),
            "--timezone" => timezone = rest.next(),
            "--location" => location = rest.next(),
            "--all-day" => all_day = true,
            "--request-key" => request_key = rest.next(),
            "--remind" | "--remind-before-minutes" => {
                let Some(v) = rest.next() else {
                    return emit_cli_error("INVALID_ARGUMENT", "--remind 缺少分钟数", flags.json_mode);
                };
                match v.parse::<i32>() {
                    Ok(n) => remind = Some(n),
                    Err(_) => {
                        return emit_cli_error(
                            "INVALID_ARGUMENT",
                            &format!("--remind 必须是整数：{v}"),
                            flags.json_mode,
                        );
                    }
                }
            }
            other => {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    &format!("calendar create 不支持的参数：{other}"),
                    flags.json_mode,
                );
            }
        }
    }
    if flags.help {
        println!("用法: pawkit-ctl calendar create [--title <标题>] [--date YYYY-MM-DD] [--start-time HH:MM] [--end-time HH:MM] [--remind <0|1-120>] [--request-key <键>] [--input-file <f>] [--json]");
        return ExitCode::SUCCESS;
    }
    if flags.input_file.is_some() && flags.use_stdin {
        return emit_cli_error(
            "INVALID_ARGUMENT",
            "不能同时指定 --input-file 与 --stdin",
            flags.json_mode,
        );
    }

    let mut obj = if let Some(path) = &flags.input_file {
        match read_json_object_from_file(path) {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else if flags.use_stdin {
        match read_json_object_from_stdin() {
            Ok(m) => m,
            Err(e) => return emit_cli_error("INVALID_ARGUMENT", &e, flags.json_mode),
        }
    } else {
        Map::new()
    };

    if let Some(v) = title {
        obj.insert("title".into(), Value::String(v));
    }
    if let Some(v) = date {
        obj.insert("date".into(), Value::String(v));
    }
    if let Some(v) = start_time {
        obj.insert("start_time".into(), Value::String(v));
    }
    if let Some(v) = end_time {
        obj.insert("end_time".into(), Value::String(v));
    }
    if let Some(v) = start {
        obj.insert("start".into(), Value::String(v));
    }
    if let Some(v) = end {
        obj.insert("end".into(), Value::String(v));
    }
    if let Some(v) = timezone {
        obj.insert("timezone".into(), Value::String(v));
    }
    if let Some(v) = location {
        obj.insert("location".into(), Value::String(v));
    }
    if all_day {
        obj.insert("all_day".into(), Value::Bool(true));
    }
    if let Some(m) = remind {
        obj.insert("remind_before_minutes".into(), json!(m));
    }
    if let Some(rk) = request_key {
        if let Some(existing) = obj.get("request_key").and_then(Value::as_str) {
            if existing != rk {
                return emit_cli_error(
                    "INVALID_ARGUMENT",
                    "命令行 --request-key 与 JSON 内 request_key 冲突",
                    flags.json_mode,
                );
            }
        }
        obj.insert("request_key".into(), Value::String(rk));
    }

    let profile = flags.profile.unwrap_or(TokenProfile::Api);
    let token = match resolve_token(
        flags.token.as_deref(),
        flags.token_file.as_deref(),
        flags.token_name.as_deref(),
        profile,
    ) {
        Ok(t) => t,
        Err(e) => return emit_cli_error("UNAUTHORIZED", &e, flags.json_mode),
    };
    obj.insert("version".into(), json!(PROTOCOL_VERSION));
    obj.insert("token".into(), Value::String(token));
    obj.insert("source".into(), json!("pawkit-ctl"));
    obj.insert("method".into(), json!("calendar_create"));

    let port = discover_port(flags.port);
    let resp = send_ndjson_request(port, &Value::Object(obj));
    emit_cli_result(&resp, flags.json_mode)
}

fn mcp_tools_list() -> Value {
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

fn handle_mcp_stdio_message(
    rpc: &Value,
    port_override: Option<u16>,
    token_override: Option<&str>,
    token_file: Option<&Path>,
    token_name: Option<&str>,
) -> Option<Value> {
    let method = rpc.get("method").and_then(Value::as_str).unwrap_or("");
    let id = rpc.get("id").cloned();
    if method.starts_with("notifications/") || id.is_none() {
        return None;
    }
    let req_id = id.unwrap_or(Value::Null);
    let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            let negotiated = match requested.map(str::trim) {
                Some(v)
                    if matches!(
                        v,
                        "2026-07-28" | "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"
                    ) =>
                {
                    v
                }
                _ => MCP_VERSION_LEGACY,
            };
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": negotiated,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "pawkit", "version": env!("CARGO_PKG_VERSION") }
                }
            })
        }
        "server/discover" => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "resultType": "complete",
                "supportedVersions": [
                    MCP_VERSION_STATELESS,
                    MCP_VERSION_LEGACY
                ],
                "capabilities": { "tools": {} },
                "_meta": {
                    "io.modelcontextprotocol/serverInfo": {
                        "name": "pawkit",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                },
                "ttlMs": 0,
                "cacheScope": "private"
            }
        }),
        "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
        "tools/list" => json!({ "jsonrpc": "2.0", "id": req_id, "result": mcp_tools_list() }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let biz_resp = forward_mcp_tool_call(
                name,
                &args,
                port_override,
                token_override,
                token_file,
                token_name,
            );
            let is_err = biz_resp.get("ok").and_then(Value::as_bool) != Some(true);
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "resultType": "complete",
                    "content": [{ "type": "text", "text": biz_resp.to_string() }],
                    "isError": is_err
                }
            })
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": -32601, "message": format!("Method not found: {other}") }
        }),
    };
    Some(resp)
}

fn forward_mcp_tool_call(
    tool_name: &str,
    arguments: &Value,
    port_override: Option<u16>,
    token_override: Option<&str>,
    token_file: Option<&Path>,
    token_name: Option<&str>,
) -> Value {
    let ndjson_method = match tool_name {
        "pawkit_calendar_create" => "calendar_create",
        "pawkit_todo_add" => "todo_add",
        "pawkit_todo_add_batch" => "todo_add_batch",
        "pawkit_todo_list" => "todo_list",
        "pawkit_todo_complete" => "todo_complete",
        "pawkit_todo_undo_batch" => "todo_undo_batch",
        "pawkit_notify" => "notify",
        other => {
            return json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": { "code": "NOT_FOUND", "message": format!("未知工具：{other}") }
            });
        }
    };
    let Some(mut obj) = arguments.as_object().cloned() else {
        return json!({
            "api_version": PROTOCOL_VERSION,
            "ok": false,
            "error": { "code": "INVALID_ARGUMENT", "message": "工具参数必须是 JSON 对象" }
        });
    };
    let token = match resolve_token(token_override, token_file, token_name, TokenProfile::Mcp) {
        Ok(t) => t,
        Err(e) => {
            return json!({
                "api_version": PROTOCOL_VERSION,
                "ok": false,
                "error": { "code": "UNAUTHORIZED", "message": e }
            });
        }
    };
    obj.insert("version".into(), json!(PROTOCOL_VERSION));
    obj.insert("token".into(), Value::String(token));
    obj.insert("source".into(), json!("mcp-stdio"));
    obj.insert("method".into(), Value::String(ndjson_method.to_owned()));
    let port = discover_port(port_override);
    send_ndjson_request(port, &Value::Object(obj))
}

fn run_mcp_stdio(args: Vec<String>) -> ExitCode {
    let mut flags = CommonFlags::default();
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        match parse_common_flag(&arg, &mut iter, &mut flags) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("mcp 不支持的参数：{arg}");
                return ExitCode::from(2);
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        }
    }
    if flags.help {
        eprintln!(
            "用法: pawkit-ctl mcp [--port <p>] [--token-name <名> | --token <t> | --token-file <f>]"
        );
        return ExitCode::SUCCESS;
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let reader = BufReader::new(stdin.lock());

    for line in reader.lines() {
        let Ok(raw) = line else {
            break;
        };
        let trimmed = raw.trim().trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(trimmed) {
            Ok(rpc) => handle_mcp_stdio_message(
                &rpc,
                flags.port,
                flags.token.as_deref(),
                flags.token_file.as_deref(),
                flags.token_name.as_deref(),
            ),
            Err(_) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error" }
            })),
        };
        if let Some(msg) = reply {
            if let Ok(line_out) = serde_json::to_string(&msg) {
                if writeln!(out, "{line_out}").is_err() || out.flush().is_err() {
                    break;
                }
            }
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        print_root_help();
        return ExitCode::from(2);
    };
    let rest: Vec<String> = args.collect();
    match cmd.as_str() {
        "-h" | "--help" => {
            print_root_help();
            ExitCode::SUCCESS
        }
        "-V" | "--version" => {
            println!("pawkit-ctl {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "status" => run_status_cmd(rest),
        "notify" => run_notify_cmd(rest),
        "todo" => run_todo_cmd(rest),
        "calendar" => run_calendar_cmd(rest),
        "mcp" => run_mcp_stdio(rest),
        other => {
            eprintln!("未知子命令：{other}（运行 `pawkit-ctl --help` 查看用法）");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_json_escapes_chinese_and_surrogate_emoji_losslessly_for_ps51() {
        let val = json!({
            "api_version": 1,
            "ok": true,
            "action": "calendar_create",
            "result": {
                "id": "peeko-local-1",
                "summary": "2026-12-08（周二）15:00-15:30，14:50 提醒 🐾"
            }
        });
        let encoded = to_ascii_json(&val);
        assert!(encoded.is_ascii(), "machine JSON must be pure ASCII for PS 5.1 CP936");
        assert!(!encoded.contains('\n'));
        let decoded: Value = serde_json::from_str(&encoded).expect("valid JSON");
        assert_eq!(decoded, val);
    }

    #[test]
    fn exit_code_table_matches_specification() {
        assert_eq!(exit_code_for_error("INVALID_ARGUMENT"), 2);
        assert_eq!(exit_code_for_error("UNSUPPORTED_VALUE"), 2);
        assert_eq!(exit_code_for_error("DESKTOP_OFFLINE"), 3);
        assert_eq!(exit_code_for_error("BUSY"), 3);
        assert_eq!(exit_code_for_error("TIMEOUT"), 3);
        assert_eq!(exit_code_for_error("UNAUTHORIZED"), 4);
        assert_eq!(exit_code_for_error("PERMISSION_DENIED"), 4);
        assert_eq!(exit_code_for_error("FEATURE_DISABLED"), 4);
        assert_eq!(exit_code_for_error("KEY_CONFLICT"), 5);
        assert_eq!(exit_code_for_error("NOT_FOUND"), 5);
        assert_eq!(exit_code_for_error("SAVE_FAILED"), 6);
        assert_eq!(exit_code_for_error("INTERNAL_ERROR"), 1);
    }

    #[test]
    fn parse_json_object_handles_utf8_bom_and_rejects_non_objects() {
        let with_bom = b"\xEF\xBB\xBF{\"title\":\"\xE5\x8F\x91\xE5\xB8\x83\xE8\xAF\x84\xE5\xAE\xA1\"}";
        let map = parse_json_object_bytes(with_bom).expect("BOM UTF-8 must parse");
        assert_eq!(map.get("title").and_then(Value::as_str), Some("发布评审"));
        assert!(parse_json_object_bytes(b"[1,2,3]").is_err());
    }

    #[test]
    fn mcp_stdio_initialize_and_tools_list_respond_locally_without_desktop_and_offline_returns_code() {
        // 1. initialize responds immediately without needing pawkit.exe running
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-11-25" }
        });
        let init_resp = handle_mcp_stdio_message(
            &init_req,
            Some(1),
            Some("00112233445566778899aabbccddeeff"),
            None,
            None,
        )
        .expect("initialize reply");
        assert_eq!(init_resp["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "pawkit");

        // 2. notifications/initialized produces no response
        let notif = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle_mcp_stdio_message(&notif, Some(1), None, None, None).is_none());

        // 3. 2026-07-28 server/discover returns compliant DiscoverResult (resultType + supportedVersions)
        let disc = json!({ "jsonrpc": "2.0", "id": 2, "method": "server/discover" });
        let disc_resp = handle_mcp_stdio_message(&disc, Some(1), None, None, None)
            .expect("discover reply");
        assert_eq!(disc_resp["result"]["resultType"], "complete");
        assert_eq!(
            disc_resp["result"]["supportedVersions"],
            json!(["2026-07-28", "2025-11-25"])
        );
        assert_eq!(
            disc_resp["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
            "pawkit"
        );

        // 4. tools/list returns all 7 compact tools with 2026-07-28 resultType + cache hints
        let list_req = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" });
        let list_resp = handle_mcp_stdio_message(&list_req, Some(1), None, None, None)
            .expect("tools/list reply");
        assert_eq!(list_resp["result"]["resultType"], "complete");
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 7);

        // 5. tools/call when desktop port is closed returns structured DESKTOP_OFFLINE
        // Bind ephemeral listener and drop it immediately to obtain an unused closed port
        let closed_port = {
            let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "pawkit_todo_add",
                "arguments": { "title": "离线测试" }
            }
        });
        let call_resp = handle_mcp_stdio_message(
            &call_req,
            Some(closed_port),
            Some("00112233445566778899aabbccddeeff"),
            None,
            None,
        )
        .expect("tools/call reply");
        assert_eq!(call_resp["result"]["isError"], true);
        let text = call_resp["result"]["content"][0]["text"].as_str().unwrap();
        let inner: Value = serde_json::from_str(text).unwrap();
        assert_eq!(inner["error"]["code"], "DESKTOP_OFFLINE");
    }

    #[test]
    fn named_token_lookup_reads_scoped_tokens_json_with_or_without_bom() {
        let dir = std::env::temp_dir().join(format!("pawkit-ctl-named-tok-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("notice-scoped-tokens.json");
        let payload = "\u{feff}[{\"name\":\"build-script\",\"token\":\"aabbccddeeff00112233445566778899\"}]";
        std::fs::write(&path, payload).unwrap();
        let found = read_named_token_from_dir(&dir, "BUILD-SCRIPT").expect("find named token");
        assert_eq!(found, "aabbccddeeff00112233445566778899");
        assert!(read_named_token_from_dir(&dir, "nonexistent").is_err());
        assert!(read_named_token_from_dir(&dir, "hook").is_err());

        // AI-04 回归验证：若升级前已存在名为 local / default 的自定义限权令牌，必须优先解析该自定义令牌而非主令牌
        std::fs::write(
            dir.join("notice-api-token.txt"),
            "11111111111111111111111111111111",
        )
        .unwrap();
        assert_eq!(
            read_named_token_from_dir(&dir, "local").unwrap(),
            "11111111111111111111111111111111"
        );
        std::fs::write(
            &path,
            "[{\"name\":\"local\",\"token\":\"22222222222222222222222222222222\",\"paused\":true}]",
        )
        .unwrap();
        assert_eq!(
            read_named_token_from_dir(&dir, "local").unwrap(),
            "22222222222222222222222222222222"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_dir_aligns_pawkit_data_dir_and_human_todo_list_prints_items_and_empty_state() {
        // AI-10 回归验证：PAWKIT_DATA_DIR 与 PAWKIT_CONFIG_DIR 优先级一致
        let resolved_data = resolve_config_dir_with(|k| match k {
            "PAWKIT_DATA_DIR" => Some(r"D:\tmp\pawkit-isolated".into()),
            "APPDATA" => Some(r"C:\Users\demo\AppData\Roaming".into()),
            _ => None,
        });
        assert_eq!(resolved_data, PathBuf::from(r"D:\tmp\pawkit-isolated"));

        let resolved_cfg = resolve_config_dir_with(|k| match k {
            "PAWKIT_CONFIG_DIR" => Some(r"D:\tmp\pawkit-compat".into()),
            "APPDATA" => Some(r"C:\Users\demo\AppData\Roaming".into()),
            _ => None,
        });
        assert_eq!(resolved_cfg, PathBuf::from(r"D:\tmp\pawkit-compat"));

        // AI-11 回归验证：默认人类可读模式打印待办清单内容与空清单明确提示
        let empty_resp = json!({
            "api_version": 1,
            "ok": true,
            "action": "todo_list",
            "result": { "view": "today", "total": 0, "items": [] }
        });
        let empty_txt = format_human_cli_ok(&empty_resp);
        assert!(empty_txt.contains("暂无待办事项") && empty_txt.contains("today"));

        let list_resp = json!({
            "api_version": 1,
            "ok": true,
            "action": "todo_list",
            "result": {
                "view": "all",
                "total": 2,
                "items": [
                    {
                        "id": "todo-1",
                        "title": "核对报价单",
                        "done": false,
                        "status": "today",
                        "due_date": "2026-12-08",
                        "remind_time": "15:00",
                        "repeat": "单次"
                    },
                    {
                        "id": "todo-2",
                        "title": "归档周报",
                        "done": true,
                        "status": "done"
                    }
                ]
            }
        });
        let list_txt = format_human_cli_ok(&list_resp);
        assert!(list_txt.contains("核对报价单"));
        assert!(list_txt.contains("[待办]"));
        assert!(list_txt.contains("2026-12-08 15:00"));
        assert!(list_txt.contains("[已完成] 归档周报"));
        assert!(list_txt.contains("todo-1"));
    }
}
