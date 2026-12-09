//! 多平台 AI Agent Hook 安全安装器与 Stdin 负载归一化器（灵感来自 `open-vibe-island`）：
//! - 支持一键安全安装/卸载 Claude Code / WorkBuddy / Cursor / Codex / Gemini CLI / Windsurf / Qwen Code 的生命周期 Hook；
//! - Windows 可执行路径严格使用双引号包裹（`"<exe>" --ai-hook <source>`），绝不使用 POSIX 单引号；
//! - 修改前自动创建带时间戳的备份文件 `<config>.pawkit-backup.<unix>`，保留全部用户自定义 Hook 与其他工具条目，并通过 `atomic_write` 原子落盘；
//! - 将各主流 AI 平台的原生 Hook stdin JSON 统一归一化为 Pawkit `ai_session` 协议字段，并保证 `thread_id` 必过白名单校验。

use crate::codex::sanitize_user_prompt;
use crate::extra_agents::{extract_cursor_user_query, workbuddy_auth_is_active};
use crate::model::{
    appdata_dir, local_appdata_dir, sanitize_thread_id, truncate_chars, user_home_dir,
    AgentProvider,
};
use chrono::Utc;
use pawkit_core::fs_util::atomic_write;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const PAWKIT_HOOK_MARKER: &str = "--ai-hook";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookTarget {
    ClaudeCode,
    WorkBuddy,
    Cursor,
    Codex,
    GeminiCli,
    Windsurf,
    QwenCode,
}

impl HookTarget {
    pub const ALL: &'static [HookTarget] = &[
        Self::ClaudeCode,
        Self::WorkBuddy,
        Self::Cursor,
        Self::Codex,
        Self::GeminiCli,
        Self::Windsurf,
        Self::QwenCode,
    ];

    pub fn id_str(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::WorkBuddy => "work_buddy",
            Self::Cursor => "cursor_agent",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
            Self::Windsurf => "windsurf",
            Self::QwenCode => "qwen_code",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" => Some(Self::ClaudeCode),
            "workbuddy" | "work_buddy" | "work-buddy" | "codebuddy" | "code_buddy" => {
                Some(Self::WorkBuddy)
            }
            "cursor" | "cursor_agent" | "cursor-agent" => Some(Self::Cursor),
            "codex" | "codex_cli" | "codex-cli" => Some(Self::Codex),
            "gemini" | "gemini_cli" | "gemini-cli" => Some(Self::GeminiCli),
            "windsurf" | "cascade" => Some(Self::Windsurf),
            "qwen" | "qwen_code" | "qwen-code" => Some(Self::QwenCode),
            _ => None,
        }
    }

    pub fn hook_source_arg(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude_code",
            Self::WorkBuddy => "work_buddy",
            Self::Cursor => "cursor",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
            Self::Windsurf => "windsurf",
            Self::QwenCode => "qwen_code",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::WorkBuddy => "WorkBuddy / CodeBuddy",
            Self::Cursor => "Cursor",
            Self::Codex => "Codex CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::Windsurf => "Windsurf",
            Self::QwenCode => "Qwen Code",
        }
    }

    pub fn provider(&self) -> AgentProvider {
        match self {
            Self::ClaudeCode => AgentProvider::ClaudeCode,
            Self::WorkBuddy => AgentProvider::WorkBuddy,
            Self::Cursor => AgentProvider::CursorAgent,
            Self::Codex => AgentProvider::Codex,
            Self::GeminiCli => AgentProvider::GeminiCli,
            Self::Windsurf => AgentProvider::Windsurf,
            Self::QwenCode => AgentProvider::QwenCode,
        }
    }

    pub fn config_path(&self) -> Option<PathBuf> {
        let home = user_home_dir()?;
        Some(self.config_path_in_home(&home))
    }

    pub fn config_path_in_home(&self, home: &Path) -> PathBuf {
        match self {
            Self::ClaudeCode => {
                if let Ok(custom) = std::env::var("CLAUDE_CONFIG_DIR") {
                    let t = custom.trim();
                    if !t.is_empty() {
                        return PathBuf::from(t).join("settings.json");
                    }
                }
                home.join(".claude").join("settings.json")
            }
            Self::WorkBuddy => {
                let wb = home.join(".workbuddy");
                let wbai = home.join(".workbuddy-ai");
                if wb.is_dir() {
                    wb.join("settings.json")
                } else if wbai.is_dir() {
                    wbai.join("settings.json")
                } else {
                    home.join(".codebuddy").join("settings.json")
                }
            }
            Self::Cursor => home.join(".cursor").join("hooks.json"),
            Self::Codex => {
                if let Ok(custom) = std::env::var("CODEX_HOME") {
                    let t = custom.trim();
                    if !t.is_empty() {
                        return PathBuf::from(t).join("hooks.json");
                    }
                }
                home.join(".codex").join("hooks.json")
            }
            Self::GeminiCli => home.join(".gemini").join("settings.json"),
            Self::Windsurf => home.join(".codeium").join("windsurf").join("hooks.json"),
            Self::QwenCode => home.join(".qwen").join("settings.json"),
        }
    }

    pub fn is_tool_detected(&self) -> bool {
        let Some(home) = user_home_dir() else {
            return false;
        };
        match self {
            Self::ClaudeCode => {
                self.config_path_in_home(&home)
                    .parent()
                    .is_some_and(|p| p.is_dir())
            }
            Self::WorkBuddy => {
                home.join(".workbuddy").is_dir()
                    || home.join(".workbuddy-ai").is_dir()
                    || home.join(".codebuddy").is_dir()
                    || local_appdata_dir().is_some_and(|l| {
                        [
                            l.join("WorkBuddyExtension")
                                .join("Data")
                                .join("Public")
                                .join("auth")
                                .join("workbuddy-desktop-ai.info"),
                            l.join("CodeBuddyExtension")
                                .join("Data")
                                .join("Public")
                                .join("auth")
                                .join("workbuddy-desktop-ai.info"),
                        ]
                        .iter()
                        .any(|p| workbuddy_auth_is_active(p))
                    })
            }
            Self::Cursor => {
                home.join(".cursor").is_dir()
                    || appdata_dir().is_some_and(|a| a.join("Cursor").is_dir())
            }
            Self::Codex => {
                self.config_path_in_home(&home)
                    .parent()
                    .is_some_and(|p| p.is_dir())
            }
            Self::GeminiCli => {
                home.join(".gemini").join("tmp").is_dir()
                    || home.join(".gemini").join("settings.json").is_file()
            }
            Self::Windsurf => {
                home.join(".codeium").join("windsurf").is_dir() || home.join(".windsurf").is_dir()
            }
            Self::QwenCode => home.join(".qwen").is_dir(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookTargetStatus {
    pub target: HookTarget,
    pub tool_detected: bool,
    pub installed: bool,
    pub config_path: Option<PathBuf>,
    pub health_note: Option<String>,
}

/// 构造 Windows 安全的 Hook 命令（双引号包裹 exe 路径，绝不使用 POSIX 单引号）。
pub fn build_hook_command(target: HookTarget, pawkit_exe: &Path) -> String {
    format!(
        "\"{}\" {} {}",
        pawkit_exe.to_string_lossy(),
        PAWKIT_HOOK_MARKER,
        target.hook_source_arg()
    )
}

pub fn inspect_all_hook_targets(pawkit_exe: &Path) -> Vec<HookTargetStatus> {
    HookTarget::ALL
        .iter()
        .copied()
        .map(|target| {
            let tool_detected = target.is_tool_detected();
            let config_path = target.config_path();
            match config_path {
                Some(path) => inspect_hook_target_at(target, &path, tool_detected, pawkit_exe),
                None => HookTargetStatus {
                    target,
                    tool_detected,
                    installed: false,
                    config_path: None,
                    health_note: Some("未找到用户主目录".into()),
                },
            }
        })
        .collect()
}

pub fn inspect_hook_target_at(
    target: HookTarget,
    config_path: &Path,
    tool_detected: bool,
    pawkit_exe: &Path,
) -> HookTargetStatus {
    let expected_cmd = build_hook_command(target, pawkit_exe);
    if !config_path.is_file() {
        return HookTargetStatus {
            target,
            tool_detected,
            installed: false,
            config_path: Some(config_path.to_path_buf()),
            health_note: None,
        };
    }
    let Ok(raw) = std::fs::read_to_string(config_path) else {
        return HookTargetStatus {
            target,
            tool_detected,
            installed: false,
            config_path: Some(config_path.to_path_buf()),
            health_note: Some("无法读取配置文件".into()),
        };
    };
    if raw.trim().is_empty() {
        return HookTargetStatus {
            target,
            tool_detected,
            installed: false,
            config_path: Some(config_path.to_path_buf()),
            health_note: None,
        };
    }
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return HookTargetStatus {
            target,
            tool_detected,
            installed: false,
            config_path: Some(config_path.to_path_buf()),
            health_note: Some("配置文件 JSON 格式异常".into()),
        };
    };

    let managed_cmds = collect_pawkit_commands(&v);
    let installed = !managed_cmds.is_empty();
    let health_note = if installed && !managed_cmds.iter().any(|c| c == &expected_cmd) {
        Some("程序路径已变更，建议重新安装".into())
    } else if installed && matches!(target, HookTarget::ClaudeCode | HookTarget::WorkBuddy | HookTarget::Codex)
        && v.pointer("/hooks/PostToolUse").is_none_or(|hooks| !hooks.to_string().contains(PAWKIT_HOOK_MARKER))
    {
        Some("重新接入后可同步问题处理状态".into())
    } else {
        None
    };

    HookTargetStatus {
        target,
        tool_detected,
        installed,
        config_path: Some(config_path.to_path_buf()),
        health_note,
    }
}

pub fn install_hook_target(target: HookTarget, pawkit_exe: &Path) -> Result<PathBuf, String> {
    let config_path = target
        .config_path()
        .ok_or_else(|| "无法定位用户主目录".to_string())?;
    install_hook_target_at(target, &config_path, pawkit_exe)
}

pub fn install_hook_target_at(
    target: HookTarget,
    config_path: &Path,
    pawkit_exe: &Path,
) -> Result<PathBuf, String> {
    let mut root = load_json_object_or_empty(config_path)?;
    if config_path.is_file() {
        create_timestamped_backup(config_path)?;
    }

    // 先清理旧的 Pawkit 托管条目，完整保留用户与其他工具（如 open-island）的 Hook
    strip_pawkit_hooks(&mut root);

    let cmd = build_hook_command(target, pawkit_exe);
    match target {
        HookTarget::ClaudeCode | HookTarget::WorkBuddy | HookTarget::QwenCode => {
            let hooks = ensure_hooks_map(&mut root);
            for event in [
                "UserPromptSubmit",
                "PermissionRequest",
                "Notification",
                "Stop",
            ] {
                push_matcher_hook(hooks, event, &cmd);
            }
            if matches!(target, HookTarget::ClaudeCode | HookTarget::WorkBuddy) {
                for event in ["PreToolUse", "PostToolUse", "PostToolUseFailure"] {
                    push_filtered_hook(hooks, event, "AskUserQuestion", &cmd);
                }
            }
            if target == HookTarget::ClaudeCode {
                push_matcher_hook(hooks, "StopFailure", &cmd);
            }
        }
        HookTarget::Cursor => {
            if !root.contains_key("version") {
                root.insert("version".into(), json!(1));
            }
            let hooks = ensure_hooks_map(&mut root);
            for event in ["beforeSubmitPrompt", "stop"] {
                push_flat_command_hook(hooks, event, &cmd);
            }
        }
        HookTarget::Codex => {
            let hooks = ensure_hooks_map(&mut root);
            for event in [
                "UserPromptSubmit",
                "PermissionRequest",
                "Interrupt",
                "Stop",
            ] {
                push_matcher_hook(hooks, event, &cmd);
            }
            for event in ["PreToolUse", "PostToolUse"] {
                push_filtered_hook(hooks, event, "request_user_input|functions.request_user_input|functions.request_user_input_async", &cmd);
            }
        }
        HookTarget::GeminiCli => {
            let hooks = ensure_hooks_map(&mut root);
            for event in ["BeforeAgent", "AfterAgent", "Notification"] {
                push_matcher_hook(hooks, event, &cmd);
            }
        }
        HookTarget::Windsurf => {
            let hooks = ensure_hooks_map(&mut root);
            for event in ["pre_user_prompt", "post_cascade_response"] {
                push_flat_command_hook(hooks, event, &cmd);
            }
        }
    }

    write_pretty_json_atomic(config_path, &Value::Object(root))?;
    Ok(config_path.to_path_buf())
}

pub fn uninstall_hook_target(target: HookTarget) -> Result<bool, String> {
    let config_path = target
        .config_path()
        .ok_or_else(|| "无法定位用户主目录".to_string())?;
    uninstall_hook_target_at(target, &config_path)
}

pub fn uninstall_hook_target_at(
    _target: HookTarget,
    config_path: &Path,
) -> Result<bool, String> {
    if !config_path.is_file() {
        return Ok(false);
    }
    let mut root = load_json_object_or_empty(config_path)?;
    let removed = strip_pawkit_hooks(&mut root);
    if !removed {
        return Ok(false);
    }
    create_timestamped_backup(config_path)?;
    write_pretty_json_atomic(config_path, &Value::Object(root))?;
    Ok(true)
}

fn load_json_object_or_empty(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.is_file() {
        return Ok(Map::new());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取配置失败: {e}"))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("现有配置文件 JSON 无效，已中止修改: {e}"))?;
    match val {
        Value::Object(map) => Ok(map),
        _ => Err("现有配置文件根节点不是 JSON 对象，已中止修改".into()),
    }
}

fn create_timestamped_backup(config_path: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(config_path).map_err(|e| format!("读取原配置备份失败: {e}"))?;
    let ts = Utc::now().timestamp();
    let mut name = config_path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("hooks.json"));
    name.push(format!(".pawkit-backup.{ts}"));
    let mut backup_path = config_path.with_file_name(&name);
    if backup_path.exists() {
        let mut seq = 1u32;
        while backup_path.exists() && seq < 100 {
            let mut alt = name.clone();
            alt.push(format!(".{seq}"));
            backup_path = config_path.with_file_name(alt);
            seq += 1;
        }
    }
    atomic_write(&backup_path, &bytes).map_err(|e| format!("写入配置备份失败: {e}"))?;
    Ok(backup_path)
}

fn write_pretty_json_atomic(path: &Path, val: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(val).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    bytes.push(b'\n');
    atomic_write(path, &bytes).map_err(|e| format!("原子写入配置文件失败: {e}"))
}

fn ensure_hooks_map(root: &mut Map<String, Value>) -> &mut Map<String, Value> {
    if !root.get("hooks").is_some_and(|v| v.is_object()) {
        root.insert("hooks".into(), Value::Object(Map::new()));
    }
    root.get_mut("hooks")
        .and_then(|v| v.as_object_mut())
        .expect("hooks map just ensured")
}

fn push_matcher_hook(hooks: &mut Map<String, Value>, event: &str, cmd: &str) {
    push_filtered_hook(hooks, event, "*", cmd);
}

fn push_filtered_hook(hooks: &mut Map<String, Value>, event: &str, matcher: &str, cmd: &str) {
    let entry = json!({
        "matcher": matcher,
        "hooks": [
            {
                "type": "command",
                "command": cmd,
                "timeout": 5
            }
        ]
    });
    match hooks.get_mut(event) {
        Some(Value::Array(arr)) => arr.push(entry),
        _ => {
            hooks.insert(event.into(), Value::Array(vec![entry]));
        }
    }
}

fn push_flat_command_hook(hooks: &mut Map<String, Value>, event: &str, cmd: &str) {
    let entry = json!({ "command": cmd });
    match hooks.get_mut(event) {
        Some(Value::Array(arr)) => arr.push(entry),
        _ => {
            hooks.insert(event.into(), Value::Array(vec![entry]));
        }
    }
}

fn is_pawkit_managed_command(cmd: &str) -> bool {
    cmd.contains(PAWKIT_HOOK_MARKER)
}

fn collect_pawkit_commands(root: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(hooks) = root.get("hooks").and_then(|v| v.as_object()) else {
        return out;
    };
    for arr in hooks.values().filter_map(|v| v.as_array()) {
        for item in arr {
            if let Some(cmd) = item.get("command").and_then(|c| c.as_str()) {
                if is_pawkit_managed_command(cmd) {
                    out.push(cmd.to_string());
                }
            }
            if let Some(inner) = item.get("hooks").and_then(|h| h.as_array()) {
                for h in inner {
                    if let Some(cmd) = h.get("command").and_then(|c| c.as_str()) {
                        if is_pawkit_managed_command(cmd) {
                            out.push(cmd.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn strip_pawkit_hooks(root: &mut Map<String, Value>) -> bool {
    let mut removed = false;
    let mut hooks_empty = false;
    if let Some(Value::Object(hooks)) = root.get_mut("hooks") {
        let mut empty_events = Vec::new();
        for (ev_name, val) in hooks.iter_mut() {
            let Some(arr) = val.as_array_mut() else {
                continue;
            };
            let before_len = arr.len();
            arr.retain_mut(|item| {
                // 扁平格式：`{"command": "..."}`
                if let Some(cmd) = item.get("command").and_then(|c| c.as_str()) {
                    if is_pawkit_managed_command(cmd) {
                        removed = true;
                        return false;
                    }
                }
                // 嵌套 matcher 组格式：`{"matcher": "*", "hooks": [{"type":"command","command":"..."}]}`
                if let Some(inner) = item.get_mut("hooks").and_then(|h| h.as_array_mut()) {
                    let inner_before = inner.len();
                    inner.retain(|h| {
                        !h.get("command")
                            .and_then(|c| c.as_str())
                            .is_some_and(is_pawkit_managed_command)
                    });
                    if inner.len() != inner_before {
                        removed = true;
                    }
                    if inner.is_empty() && inner_before > 0 {
                        return false;
                    }
                }
                true
            });
            if arr.len() != before_len {
                removed = true;
            }
            if arr.is_empty() && before_len > 0 {
                empty_events.push(ev_name.clone());
            }
        }
        for ev in empty_events {
            hooks.remove(&ev);
        }
        hooks_empty = hooks.is_empty();
    }
    if removed && hooks_empty {
        root.remove("hooks");
    }
    removed
}

// =============================================================================
// External Hook Stdin Payload Normalizer (`pawkit.exe --ai-hook <source>`)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedHookForward {
    pub provider: AgentProvider,
    pub thread_id: String,
    pub turn_id: Option<String>,
    pub event: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub notice: Option<crate::notice::SessionNotice>,
}

/// 将外部 AI 平台 Hook 传入的原生 JSON 负载归一化为 Pawkit `ai_session` 协议事件。
/// - 正确处理 `is_interrupt == true`（映射为 `turn_aborted`，绝不误报完成）；
/// - 忽略 `SubagentStop` 防止子代理误关父轮次；
/// - 保证输出的 `thread_id` 100% 通过 `validate_thread_id` 校验。
pub fn normalize_external_hook_payload(
    source: &str,
    raw_json: &str,
) -> Option<NormalizedHookForward> {
    use crate::notice::{SessionNotice, SessionNoticeKind as Kind};
    let v: Value = serde_json::from_str(raw_json.trim()).ok()?;
    let obj = v.as_object()?;

    let provider = resolve_hook_provider(source, obj);

    let cwd = first_non_empty_str(
        obj,
        &[
            "cwd",
            "workspace_root",
            "working_directory",
            "directory",
            "project_dir",
            "projectDir",
            "workspace",
            "workspace_path",
            "workspacePath",
        ],
    )
    .or_else(|| {
        v.pointer("/workspace_roots/0")
            .or_else(|| v.pointer("/workspacePaths/0"))
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });

    let raw_event = first_non_empty_str(
        obj,
        &[
            "hook_event_name",
            "hookEventName",
            "event",
            "hook_type",
            "agent_action_name",
            "type",
        ],
    )
    .unwrap_or_default();
    let event_lower = raw_event.trim().to_ascii_lowercase();

    // 子代理停止事件绝不误关主会话
    if matches!(event_lower.as_str(), "subagentstop" | "subagent_stop")
        || obj.get("agent_id").and_then(Value::as_str).is_some_and(|id| !id.is_empty())
        || obj.get("isSidechain").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }

    let is_interrupt = obj
        .get("is_interrupt")
        .or_else(|| obj.get("isInterrupt"))
        .or_else(|| obj.get("interrupted"))
        .or_else(|| obj.get("aborted"))
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let stop_reason_lower = first_non_empty_str(obj, &["stop_reason", "stopReason", "status"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let tool_name = first_non_empty_str(obj, &["tool_name", "toolName", "tool"])
        .unwrap_or_default();
    let notification_type = first_non_empty_str(
        obj,
        &[
            "notification_type",
            "notificationType",
            "subtype",
            "subType",
            "notification_subtype",
        ],
    )
    .unwrap_or_default();
    let notification_type_lower = notification_type.trim().to_ascii_lowercase();

    // 忽略 Claude Code / Qwen / WorkBuddy 闲置提示、登录成功与已完成信息类通知（避免 60s 后误弹 Blocked 告警）
    if matches!(
        notification_type_lower.as_str(),
        "idle_prompt" | "away_summary" | "auth_success" | "elicitation_complete"
    ) {
        return None;
    }

    let asks_user = matches!(tool_name.to_ascii_lowercase().as_str(),
        "askuserquestion" | "ask_user" | "request_user_input" | "functions.request_user_input"
        | "functions.request_user_input_async");
    let request_id = first_non_empty_str(obj, &["tool_use_id", "request_id", "call_id", "item_id"]);
    let event = if matches!(
        event_lower.as_str(),
        "posttooluse" | "post_tool_use" | "posttoolusefailure" | "post_tool_use_failure"
    ) && asks_user
        && request_id
            .as_deref()
            .is_some_and(crate::model::validate_thread_id)
    {
        "request_resolved"
    } else if is_interrupt
        || matches!(
            stop_reason_lower.as_str(),
            "aborted" | "cancelled" | "canceled" | "interrupted" | "error" | "failed"
        )
    {
        "turn_aborted"
    } else if asks_user && matches!(event_lower.as_str(), "pretooluse" | "pre_tool_use" | "permissionrequest" | "permission_request" | "beforetoolapproval") {
        "question_pending"
    } else if matches!(event_lower.as_str(), "pretooluse" | "pre_tool_use" | "sessionstart" | "session_start") {
        // Neither a generic tool invocation nor starting a client is the start of a turn.
        return None;
    } else {
        classify_hook_event_name(&event_lower, &notification_type, obj)?
    };

    let raw_thread_id = first_non_empty_str(
        obj,
        &[
            "session_id",
            "sessionId",
            "conversation_id",
            "conversationId",
            "thread_id",
            "threadId",
            "thread-id",
            "trajectory_id",
            "trajectoryId",
            "generation_id",
            "chat_id",
            "id",
        ],
    )
    .unwrap_or_default();
    let fallback_seed = format!(
        "hook:{}:{}",
        provider.id_str(),
        cwd.as_deref().unwrap_or(source)
    );
    let thread_id = sanitize_thread_id(&raw_thread_id, &fallback_seed);

    let turn_id = first_non_empty_str(
        obj,
        &[
            "turn_id",
            "turnId",
            "turn-id",
            "prompt_id",
            "generation_id",
        ],
    )
    .filter(|s| crate::model::validate_thread_id(s));

    let raw_title = first_non_empty_str(
        obj,
        &["title", "thread_name", "prompt", "user_prompt", "query"],
    )
    .or_else(|| {
        v.pointer("/input-messages/0")
            .and_then(|x| x.as_str())
            .map(str::to_string)
    });
    let title = raw_title
        .map(|raw| {
            extract_cursor_user_query(&raw).unwrap_or_else(|| {
                let sanitized = sanitize_user_prompt(&raw);
                truncate_chars(&sanitized, 64)
            })
        })
        .filter(|s| !s.is_empty());

    let tid = turn_id.as_deref();
    let rid = request_id.as_deref();
    let mut notice = match event {
        "turn_complete" => {
            let final_field = match (provider, event_lower.as_str()) {
                (AgentProvider::Codex, "stop" | "agent-turn-complete" | "agent_turn_complete" | "turn_complete") => {
                    v.get("last_assistant_message").or_else(|| v.get("last-assistant-message"))
                }
                (AgentProvider::ClaudeCode, "stop") => v.get("last_assistant_message"),
                (AgentProvider::GeminiCli, "afteragent" | "after_agent")
                    if obj.get("stop_hook_active").and_then(Value::as_bool) != Some(true) => v.get("prompt_response"),
                _ => None,
            };
            Some(
                SessionNotice::new(Kind::Completed, tid, None)
                    .with_completed_reply(final_field.and_then(Value::as_str)),
            )
        }
        "question_pending" => {
            let question = if asks_user { v.get("tool_input").unwrap_or(&v) } else { &v };
            Some(SessionNotice::question(tid, rid, question))
        }
        "approval_required" => Some(SessionNotice::new(Kind::Approval, tid, rid)),
        "request_resolved" => Some(SessionNotice::new(Kind::Resolved, tid, rid)),
        "turn_aborted" => {
            let failed = matches!(stop_reason_lower.as_str(), "error" | "failed")
                || matches!(event_lower.as_str(), "stopfailure" | "stop_failure" | "turn_failed");
            Some(SessionNotice::new(if failed { Kind::Failed } else { Kind::Interrupted }, tid, None))
        }
        _ => None,
    };
    if let Some(notice) = &mut notice {
        if !crate::model::validate_thread_id(&raw_thread_id) || raw_thread_id.starts_with("wpn-") {
            notice.turn_id = None;
            notice.request_id = None;
            notice.clear_all_content();
        }
    }
    let reason = notice.as_ref().filter(|notice| notice.kind.is_pending()).map(|n| n.kind.label().into());

    Some(NormalizedHookForward {
        provider,
        thread_id,
        turn_id,
        event: event.to_string(),
        title,
        cwd,
        reason,
        notice,
    })
}

fn resolve_hook_provider(source: &str, obj: &Map<String, Value>) -> AgentProvider {
    if let Some(p) = AgentProvider::from_id_str(source) {
        return p;
    }
    for key in ["provider", "agent", "source", "client"] {
        if let Some(raw) = obj.get(key).and_then(|v| v.as_str()) {
            if let Some(p) = AgentProvider::from_id_str(raw) {
                return p;
            }
        }
    }
    AgentProvider::Custom
}

fn classify_hook_event_name(
    event_lower: &str,
    notification_type: &str,
    obj: &Map<String, Value>,
) -> Option<&'static str> {
    match event_lower {
        "sessionstart" | "session_start" | "userpromptsubmit" | "user_prompt_submit"
        | "beforeagent" | "before_agent" | "beforesubmitprompt" | "before_submit_prompt"
        | "pre_user_prompt" | "preuserprompt" | "turn_started" | "turnstarted"
        | "task_started" | "pretooluse" | "pre_tool_use" => Some("turn_started"),
        "permissionrequest" | "permission_request" | "approval_required" | "approvalrequired"
        | "beforetoolapproval" | "permission" => Some("approval_required"),
        "question_pending" | "questionpending" | "ask_user" | "askuserquestion"
        | "elicitation" | "waiting_for_input" => Some("question_pending"),
        "notification" => classify_notification_event(notification_type, obj),
        "stop" | "afteragent" | "after_agent" | "post_cascade_response"
        | "postcascaderesponse" | "turn_complete" | "turncomplete" | "task_complete"
        | "agent-turn-complete" | "agent_turn_complete" | "completed" => Some("turn_complete"),
        "turn_aborted" | "turnaborted" | "cancel" | "cancelled" | "canceled" | "abort"
        | "interrupt" | "stopfailure" | "stop_failure" | "turn_failed"
        | "sessionend" | "session_end" => Some("turn_aborted"),
        "" if !notification_type.is_empty() => classify_notification_event(notification_type, obj),
        _ => None,
    }
}

fn classify_notification_event(
    notification_type: &str,
    obj: &Map<String, Value>,
) -> Option<&'static str> {
    let nt = notification_type.trim().to_ascii_lowercase();
    if matches!(
        nt.as_str(),
        "idle_prompt" | "away_summary" | "auth_success" | "elicitation_complete"
    ) {
        return None;
    }

    let msg = first_non_empty_str(obj, &["message", "title", "reason", "question"])
        .unwrap_or_default()
        .to_ascii_lowercase();

    if nt == "permission_prompt" || nt.contains("permission") || nt.contains("approval") {
        return Some("approval_required");
    }
    if nt == "elicitation_dialog" || nt == "elicitation" || nt.contains("question") {
        return Some("question_pending");
    }

    if msg.contains("permission")
        || msg.contains("approval")
        || msg.contains("approve")
        || msg.contains("审批")
        || msg.contains("权限")
        || msg.contains("批准")
    {
        return Some("approval_required");
    }

    // 旧版 Claude Code 闲置 60s 通知（无 notification_type，文本为 "Claude is waiting for your input"）绝不能误报为 Blocked
    if msg.contains("waiting for your input")
        && !msg.contains("question")
        && !msg.contains('?')
        && !msg.contains('？')
    {
        return None;
    }

    None
}

fn first_non_empty_str(obj: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Some(s) = obj
            .get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::validate_thread_id;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempHookDir(PathBuf);
    impl TempHookDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(1);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "pawkit-hooks-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempHookDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn install_idempotent_preserve_user_hooks_and_uninstall_for_every_target() {
        let dir = TempHookDir::new("roundtrip");
        let exe = PathBuf::from(r"C:\Program Files\Pawkit\pawkit.exe");

        for &target in HookTarget::ALL {
            let cfg_path = dir.0.join(format!("{}.json", target.id_str()));

            // 预置已有用户配置与第三方工具（如 open-island）Hook
            let seed = match target {
                HookTarget::Cursor => json!({
                    "version": 1,
                    "hooks": {
                        "stop": [{"command": "\"C:\\Tools\\open-island.exe\" --hook cursor"}]
                    }
                }),
                HookTarget::Windsurf => json!({
                    "hooks": {
                        "post_cascade_response": [{"command": "my-custom-script.cmd"}]
                    }
                }),
                _ => json!({
                    "theme": "dark",
                    "hooks": {
                        "Stop": [
                            {
                                "matcher": "*",
                                "hooks": [{"type": "command", "command": "\"C:\\Tools\\open-island.exe\" --hook stop"}]
                            }
                        ]
                    }
                }),
            };
            std::fs::write(&cfg_path, serde_json::to_string_pretty(&seed).unwrap()).unwrap();

            // 1. 安装
            let written = install_hook_target_at(target, &cfg_path, &exe).unwrap();
            assert_eq!(written, cfg_path);
            let content1 = std::fs::read_to_string(&cfg_path).unwrap();
            assert!(
                !content1.contains('\''),
                "Windows hook command must never use POSIX single quotes: {content1}"
            );
            assert!(content1.contains("--ai-hook"));

            // 验证备份文件已创建
            let backups: Vec<_> = std::fs::read_dir(&dir.0)
                .unwrap()
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("{}.json.pawkit-backup.", target.id_str()))
                })
                .collect();
            assert!(!backups.is_empty(), "backup file must exist for {target:?}");

            // 验证状态检测
            let status = inspect_hook_target_at(target, &cfg_path, true, &exe);
            assert!(status.installed);
            assert_eq!(status.health_note, None);

            // 换 exe 路径应提示健康告警
            let moved_exe = PathBuf::from(r"D:\Other\pawkit.exe");
            let moved_status = inspect_hook_target_at(target, &cfg_path, true, &moved_exe);
            assert!(moved_status.installed);
            assert!(moved_status.health_note.is_some());

            // 2. 幂等重装（不产生重复 Pawkit 条目）
            install_hook_target_at(target, &cfg_path, &exe).unwrap();
            let v2: Value =
                serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            let count_before = collect_pawkit_commands(&v2).len();
            install_hook_target_at(target, &cfg_path, &exe).unwrap();
            let v3: Value =
                serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(collect_pawkit_commands(&v3).len(), count_before);

            // 原有用户 Hook 与配置字段完好无损
            let raw_v3 = serde_json::to_string(&v3).unwrap();
            match target {
                HookTarget::Windsurf => assert!(raw_v3.contains("my-custom-script.cmd")),
                HookTarget::Cursor => assert!(raw_v3.contains("open-island.exe")),
                _ => {
                    assert!(raw_v3.contains("open-island.exe"));
                    assert_eq!(v3["theme"], "dark");
                }
            }

            // 3. 卸载仅清理 Pawkit 条目，保留全部用户 Hook
            assert!(uninstall_hook_target_at(target, &cfg_path).unwrap());
            let after_val: Value =
                serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert!(collect_pawkit_commands(&after_val).is_empty());
            let after_str = serde_json::to_string(&after_val).unwrap();
            match target {
                HookTarget::Windsurf => assert!(after_str.contains("my-custom-script.cmd")),
                _ => assert!(after_str.contains("open-island.exe")),
            }

            // 再次卸载应安全返回 false
            assert!(!uninstall_hook_target_at(target, &cfg_path).unwrap());
        }
    }

    #[test]
    fn normalize_external_hook_payload_covers_all_platforms_and_safety_guards() {
        // 1. Claude Code Stop + is_interrupt=true -> turn_aborted (绝不误报完成!)
        let interrupted = normalize_external_hook_payload(
            "claude_code",
            r#"{"hook_event_name":"Stop","session_id":"sess-1","cwd":"D:/work/pawkit","is_interrupt":true}"#,
        )
        .unwrap();
        assert_eq!(interrupted.provider, AgentProvider::ClaudeCode);
        assert_eq!(interrupted.event, "turn_aborted");
        assert!(validate_thread_id(&interrupted.thread_id));

        // 2. Claude Code AskUserQuestion -> question_pending
        let ask = normalize_external_hook_payload(
            "claude_code",
            r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","session_id":"sess-2","tool_use_id":"tool-2","tool_input":{"questions":[{"question":"选择方案 A 还是 B？"}]}}"#,
        )
        .unwrap();
        assert_eq!(ask.event, "question_pending");
        assert_eq!(ask.reason.as_deref(), Some("等你回复"));
        assert_eq!(ask.notice.unwrap().text.as_deref(), Some("选择方案 A 还是 B？"));

        // 3. SubagentStop 被忽略
        assert_eq!(
            normalize_external_hook_payload(
                "claude_code",
                r#"{"hook_event_name":"SubagentStop","session_id":"sub-1"}"#
            ),
            None
        );

        // 4. Cursor beforeSubmitPrompt & stop
        let cur_start = normalize_external_hook_payload(
            "cursor",
            r#"{"hook_event_name":"beforeSubmitPrompt","conversation_id":"bad/id:with?chars","workspace_roots":["D:/work/app"],"prompt":"<user_query>重构路由</user_query>"}"#,
        )
        .unwrap();
        assert_eq!(cur_start.provider, AgentProvider::CursorAgent);
        assert_eq!(cur_start.event, "turn_started");
        assert!(validate_thread_id(&cur_start.thread_id));
        assert_eq!(cur_start.title.as_deref(), Some("重构路由"));
        assert_eq!(cur_start.cwd.as_deref(), Some("D:/work/app"));

        // 5. Gemini CLI AfterAgent & missing session_id deterministic fallback
        let gem = normalize_external_hook_payload(
            "gemini_cli",
            r#"{"hook_event_name":"AfterAgent","cwd":"D:/work/pawkit"}"#,
        )
        .unwrap();
        assert_eq!(gem.provider, AgentProvider::GeminiCli);
        assert_eq!(gem.event, "turn_complete");
        assert!(validate_thread_id(&gem.thread_id));

        // 6. Windsurf post_cascade_response
        let ws = normalize_external_hook_payload(
            "windsurf",
            r#"{"agent_action_name":"post_cascade_response","trajectory_id":"traj-8899","cwd":"D:/work/ws"}"#,
        )
        .unwrap();
        assert_eq!(ws.provider, AgentProvider::Windsurf);
        assert_eq!(ws.event, "turn_complete");
        assert_eq!(ws.thread_id, "traj-8899");

        // 7. Codex CLI notify payload (kebab-case)
        let codex = normalize_external_hook_payload(
            "codex",
            r#"{"type":"agent-turn-complete","thread-id":"thr-codex-1","turn-id":"turn-9","cwd":"D:/work/pawkit","input-messages":["<environment_context>env</environment_context>\n## My request for Codex:\n修复构建警告"]}"#,
        )
        .unwrap();
        assert_eq!(codex.provider, AgentProvider::Codex);
        assert_eq!(codex.event, "turn_complete");
        assert_eq!(codex.thread_id, "thr-codex-1");
        assert_eq!(codex.turn_id.as_deref(), Some("turn-9"));
        assert_eq!(codex.title.as_deref(), Some("修复构建警告"));

        // 8. WorkBuddy / Qwen / Qoder / Factory / Kimi / Grok
        let wb = normalize_external_hook_payload(
            "workbuddy",
            r#"{"hook_event_name":"PermissionRequest","session_id":"wb-1","tool_name":"Bash"}"#,
        )
        .unwrap();
        assert_eq!(wb.provider, AgentProvider::WorkBuddy);
        assert_eq!(wb.event, "approval_required");

        let qoder = normalize_external_hook_payload(
            "qoder",
            r#"{"hook_event_name":"Stop","session_id":"qd-1"}"#,
        )
        .unwrap();
        assert_eq!(qoder.provider, AgentProvider::QwenCode);
        assert_eq!(qoder.event, "turn_complete");

        let kimi = normalize_external_hook_payload(
            "kimi",
            r#"{"hook_event_name":"Stop","session_id":"km-1"}"#,
        )
        .unwrap();
        assert_eq!(kimi.provider, AgentProvider::KimiCli);

        let grok = normalize_external_hook_payload(
            "grok",
            r#"{"hook_event_name":"Stop","session_id":"gr-1"}"#,
        )
        .unwrap();
        assert_eq!(grok.provider, AgentProvider::Custom);
    }

    #[test]
    fn workbuddy_config_path_prefers_dot_workbuddy_when_present_else_codebuddy() {
        let dir = TempHookDir::new("wb-path");
        assert_eq!(
            HookTarget::WorkBuddy.config_path_in_home(&dir.0),
            dir.0.join(".codebuddy").join("settings.json")
        );
        std::fs::create_dir_all(dir.0.join(".workbuddy")).unwrap();
        assert_eq!(
            HookTarget::WorkBuddy.config_path_in_home(&dir.0),
            dir.0.join(".workbuddy").join("settings.json")
        );

        let dir2 = TempHookDir::new("wb-ai-path");
        std::fs::create_dir_all(dir2.0.join(".workbuddy-ai")).unwrap();
        assert_eq!(
            HookTarget::WorkBuddy.config_path_in_home(&dir2.0),
            dir2.0.join(".workbuddy-ai").join("settings.json")
        );
    }

    #[test]
    fn previews_take_only_final_and_explicit_wait_fields() {
        use crate::notice::SessionNoticeKind as Kind;
        let gemini = normalize_external_hook_payload("gemini_cli", r#"{
            "hook_event_name":"AfterAgent","session_id":"gem-stable","turn_id":"gem-turn",
            "prompt":"私有用户提示","prompt_response":"**报告完成**。还要继续吗？"
        }"#).unwrap().notice.unwrap();
        assert_eq!(gemini.kind, Kind::Completed);
        assert_eq!(gemini.text.as_deref(), Some("报告完成。还要继续吗？"));
        let claude = normalize_external_hook_payload("claude_code", r#"{
            "hook_event_name":"Stop","session_id":"cl-1","prompt_id":"prompt-1",
            "last_assistant_message":"正文。"
        }"#).unwrap().notice.unwrap();
        assert_eq!(claude.turn_id.as_deref(), Some("prompt-1"));
        assert_eq!(claude.text.as_deref(), Some("正文。"));
        let resolved = normalize_external_hook_payload("claude_code", r#"{
            "hook_event_name":"PostToolUse","session_id":"cl-1","prompt_id":"prompt-1",
            "tool_name":"AskUserQuestion","tool_use_id":"req-1","tool_response":{"answer":"私有答案"}
        }"#).unwrap().notice.unwrap();
        assert_eq!(resolved.kind, Kind::Resolved);
        assert_eq!(resolved.request_id.as_deref(), Some("req-1"));
        assert!(resolved.text.is_none());
        let resolved_fail = normalize_external_hook_payload("claude_code", r#"{
            "hook_event_name":"PostToolUseFailure","session_id":"cl-1","prompt_id":"prompt-1",
            "tool_name":"AskUserQuestion","tool_use_id":"req-2","is_interrupt":true,"status":"failed"
        }"#).unwrap();
        assert_eq!(resolved_fail.event, "request_resolved");
        let resolved_fail_notice = resolved_fail.notice.unwrap();
        assert_eq!(resolved_fail_notice.kind, Kind::Resolved);
        assert_eq!(resolved_fail_notice.request_id.as_deref(), Some("req-2"));

        let dir = TempHookDir::new("no-session-start");
        for target in [HookTarget::ClaudeCode, HookTarget::Codex, HookTarget::GeminiCli] {
            let cfg = dir.0.join(format!("{}.json", target.provider().id_str()));
            install_hook_target_at(target, &cfg, Path::new(r"C:\Pawkit\pawkit.exe")).unwrap();
            let raw = std::fs::read_to_string(&cfg).unwrap();
            assert!(!raw.contains("SessionStart"), "{target:?} should not register dead SessionStart hook");
        }

        assert!(normalize_external_hook_payload("gemini_cli", r#"{
            "hook_event_name":"Notification","type":"info","message":"需要我继续吗？"
        }"#).is_none());
    }

    #[test]
    fn claude_notification_ignores_idle_prompt_auth_success_and_maps_permission_elicitation_and_windsurf_pre_prompt() {
        // 1. Claude Code idle_prompt / away_summary / auth_success / elicitation_complete -> None
        for ignored_payload in [
            r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","session_id":"s1","message":"Claude is waiting for your input"}"#,
            r#"{"hook_event_name":"Notification","subtype":"IDLE_PROMPT","session_id":"s1","message":"Claude is waiting for your input"}"#,
            r#"{"hook_event_name":"Notification","notification_type":"auth_success","session_id":"s1","message":"Logged in successfully"}"#,
            r#"{"hook_event_name":"Notification","notification_type":"away_summary","session_id":"s1","message":"Summary ready"}"#,
            r#"{"hook_event_name":"Notification","notification_type":"elicitation_complete","session_id":"s1","message":"Done"}"#,
            r#"{"hook_event_name":"Notification","session_id":"s1","message":"Claude is waiting for your input"}"#,
            r#"{"hook_event_name":"Notification","session_id":"s1","message":"Background indexing in progress"}"#,
        ] {
            assert_eq!(
                normalize_external_hook_payload("claude_code", ignored_payload),
                None,
                "must ignore non-blocking notification: {ignored_payload}"
            );
        }

        // 2. Real permission_prompt & elicitation_dialog still map to approval_required / question_pending
        let perm = normalize_external_hook_payload(
            "claude_code",
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt","session_id":"s1","message":"Claude needs your permission to use Bash"}"#,
        )
        .expect("permission_prompt must normalize");
        assert_eq!(perm.event, "approval_required");

        let elicit = normalize_external_hook_payload(
            "claude_code",
            r#"{"hook_event_name":"Notification","notification_type":"elicitation_dialog","session_id":"s1","message":"Enter deployment environment"}"#,
        )
        .expect("elicitation_dialog must normalize");
        assert_eq!(elicit.event, "question_pending");

        // 3. Windsurf installs BOTH pre_user_prompt and post_cascade_response, and pre_user_prompt maps to turn_started
        let dir = TempHookDir::new("ws-both-hooks");
        let cfg_path = dir.0.join("hooks.json");
        let exe = PathBuf::from(r"C:\Pawkit\pawkit.exe");
        install_hook_target_at(HookTarget::Windsurf, &cfg_path, &exe).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert!(written["hooks"]["pre_user_prompt"].is_array());
        assert!(written["hooks"]["post_cascade_response"].is_array());

        let ws_pre = normalize_external_hook_payload(
            "windsurf",
            r#"{"agent_action_name":"pre_user_prompt","trajectory_id":"traj-42","cwd":"D:/work/pawkit","prompt":"重构通知中心"}"#,
        )
        .expect("pre_user_prompt must normalize");
        assert_eq!(ws_pre.provider, AgentProvider::Windsurf);
        assert_eq!(ws_pre.event, "turn_started");
        assert_eq!(ws_pre.thread_id, "traj-42");
        assert_eq!(ws_pre.title.as_deref(), Some("重构通知中心"));
    }

    #[test]
    fn codex_and_claude_stop_hooks_extract_trailing_explicit_summary_past_1000_chars() {
        let long_body = "详细分析步骤与代码定位记录。".repeat(120);
        let msg = format!("{long_body}\n小兜：重构完成，全部测试通过");
        let payload = serde_json::json!({
            "hook_event_name": "Stop",
            "session_id": "codex-long-1",
            "turn_id": "turn-88",
            "cwd": "D:/work/pawkit",
            "last_assistant_message": msg,
        })
        .to_string();
        let fwd = normalize_external_hook_payload("codex", &payload)
            .expect("codex stop payload must normalize");
        let notice = fwd.notice.expect("stop hook must carry SessionNotice");
        assert_eq!(
            notice.explicit_summary.as_deref(),
            Some("重构完成，全部测试通过")
        );
        assert!(notice.text.is_some());
    }
}
