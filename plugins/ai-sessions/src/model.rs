//! AI 会话插件数据模型、配置结构、插件元数据与严格白名单深链构造器。

use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub fn plugin_meta() -> PluginMeta {
    PluginMeta {
        id: "ai-sessions".into(),
        name: "AI 会话".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "只读感知本机多平台 AI 编程助手（Codex / Claude Code / Antigravity / WorkBuddy / Cursor / Kiro / OpenCode / Gemini CLI / Cline / Windsurf / Trae 等）的运行、等待操作与完成状态，支持完成提醒、一键接入 Hook 与安全回到原会话。".into(),
        author: "Pawkit".into(),
        category: PluginCategory::Efficiency,
        origin: PluginOrigin::Builtin,
        default_enabled: false,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "ai".into(),
            "session".into(),
            "codex".into(),
            "claude".into(),
            "antigravity".into(),
            "workbuddy".into(),
            "cursor".into(),
            "kiro".into(),
            "opencode".into(),
            "gemini".into(),
            "cline".into(),
            "windsurf".into(),
            "trae".into(),
            "kimi".into(),
            "qwen".into(),
            "会话".into(),
            "任务".into(),
            "完成提醒".into(),
            "回到会话".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentProvider {
    #[default]
    #[serde(alias = "Codex")]
    Codex,
    #[serde(alias = "ClaudeCode")]
    ClaudeCode,
    #[serde(alias = "Antigravity")]
    Antigravity,
    #[serde(alias = "WorkBuddy")]
    WorkBuddy,
    #[serde(alias = "CursorAgent")]
    CursorAgent,
    #[serde(alias = "Kiro")]
    Kiro,
    #[serde(alias = "OpenCode")]
    OpenCode,
    #[serde(alias = "GeminiCli")]
    GeminiCli,
    #[serde(alias = "Cline")]
    Cline,
    #[serde(alias = "Windsurf")]
    Windsurf,
    #[serde(alias = "Trae")]
    Trae,
    #[serde(alias = "KimiCli")]
    KimiCli,
    #[serde(alias = "QwenCode")]
    QwenCode,
    #[serde(alias = "Custom")]
    Custom,
}

impl AgentProvider {
    pub const ALL: &'static [AgentProvider] = &[
        Self::Codex,
        Self::ClaudeCode,
        Self::Antigravity,
        Self::WorkBuddy,
        Self::CursorAgent,
        Self::Kiro,
        Self::OpenCode,
        Self::GeminiCli,
        Self::Cline,
        Self::Windsurf,
        Self::Trae,
        Self::KimiCli,
        Self::QwenCode,
        Self::Custom,
    ];

    pub fn id_str(&self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude_code",
            Self::Antigravity => "antigravity",
            Self::WorkBuddy => "work_buddy",
            Self::CursorAgent => "cursor_agent",
            Self::Kiro => "kiro",
            Self::OpenCode => "open_code",
            Self::GeminiCli => "gemini_cli",
            Self::Cline => "cline",
            Self::Windsurf => "windsurf",
            Self::Trae => "trae",
            Self::KimiCli => "kimi_cli",
            Self::QwenCode => "qwen_code",
            Self::Custom => "custom",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" | "codex_cli" | "codex-cli" | "codex_desktop" | "codex-desktop"
            | "openai_codex" | "openai-codex" => Some(Self::Codex),
            "claude_code" | "claude-code" | "claude" | "claudecode" => Some(Self::ClaudeCode),
            "antigravity" | "agy" | "antigravity_cli" | "antigravity-cli" | "antigravity_ide"
            | "antigravity-ide" | "google_antigravity" | "google-antigravity" => {
                Some(Self::Antigravity)
            }
            "workbuddy" | "work_buddy" | "work-buddy" | "codebuddy" | "code_buddy"
            | "code-buddy" => Some(Self::WorkBuddy),
            "cursor" | "cursor_agent" | "cursor-agent" | "cursor_cli" | "cursor-cli" => {
                Some(Self::CursorAgent)
            }
            "kiro" | "kiro_cli" | "kiro-cli" | "kiro_ide" | "kiro-ide" => Some(Self::Kiro),
            "opencode" | "open_code" | "open-code" => Some(Self::OpenCode),
            "gemini" | "gemini_cli" | "gemini-cli" => Some(Self::GeminiCli),
            "cline" | "roo" | "roo_code" | "roo-code" | "roocode" | "roo_cline" | "roo-cline" => {
                Some(Self::Cline)
            }
            "windsurf" | "cascade" | "codeium" => Some(Self::Windsurf),
            "trae" | "trae_cn" | "trae-cn" => Some(Self::Trae),
            "kimi" | "kimi_cli" | "kimi-cli" => Some(Self::KimiCli),
            "qwen" | "qwen_code" | "qwen-code" | "qwencode" | "qoder" | "factory" | "droid" => {
                Some(Self::QwenCode)
            }
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    /// 供 `notice_server.rs` 校验所有受支持的主流 AI 平台别名。
    pub fn is_known_hook_provider(raw: &str) -> bool {
        Self::from_id_str(raw).is_some()
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::Antigravity => "Antigravity",
            Self::WorkBuddy => "WorkBuddy",
            Self::CursorAgent => "Cursor",
            Self::Kiro => "Kiro",
            Self::OpenCode => "OpenCode",
            Self::GeminiCli => "Gemini CLI",
            Self::Cline => "Cline",
            Self::Windsurf => "Windsurf",
            Self::Trae => "Trae",
            Self::KimiCli => "Kimi CLI",
            Self::QwenCode => "Qwen Code",
            Self::Custom => "自定义 Agent",
        }
    }

    /// 是否支持按桌面窗口聚焦切换（用于无专用深链协议的桌面/IDE/终端 Agent）。
    pub fn supports_window_focus(&self) -> bool {
        matches!(
            self,
            Self::Antigravity
                | Self::WorkBuddy
                | Self::CursorAgent
                | Self::Kiro
                | Self::Windsurf
                | Self::Trae
                | Self::ClaudeCode
                | Self::OpenCode
                | Self::Cline
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionKey {
    pub provider: AgentProvider,
    pub thread_id: String,
}

impl SessionKey {
    pub fn new(provider: AgentProvider, thread_id: impl Into<String>) -> Self {
        Self {
            provider,
            thread_id: thread_id.into(),
        }
    }

    pub fn canonical_id(&self) -> String {
        format!("{}:{}", self.provider.id_str(), self.thread_id)
    }

    pub fn label(&self) -> &'static str {
        match self.provider {
            AgentProvider::Cline if self.thread_id.starts_with("roo-") => "Roo Code",
            AgentProvider::WorkBuddy if self.thread_id.starts_with("codebuddy-") => "CodeBuddy",
            provider => provider.label(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionOrigin {
    Desktop,
    Cli,
    Ide,
    #[default]
    Unknown,
}

impl SessionOrigin {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Desktop => "桌面端",
            Self::Cli => "命令行",
            Self::Ide => "IDE",
            Self::Unknown => "未知来源",
        }
    }
}

/// 会话运行阶段（枚举判别值严格决定展示优先级：`Blocked` 最高，其次 `Running`、`Completed`、`Aborted`、`Uncertain`）。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum SessionPhase {
    Blocked = 0,
    Running = 1,
    Completed = 2,
    Aborted = 3,
    #[default]
    Uncertain = 4,
}

impl SessionPhase {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Blocked => "等待操作",
            Self::Running => "进行中",
            Self::Completed => "本轮已完成",
            Self::Aborted => "已中断",
            Self::Uncertain => "状态待确认",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhaseSource {
    #[default]
    Rollout,
    Hook,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    pub key: SessionKey,
    pub origin: SessionOrigin,
    pub title: String,
    pub cwd: Option<String>,
    pub project_name: String,
    pub phase: SessionPhase,
    pub phase_source: PhaseSource,
    pub blocked_reason: Option<String>,
    pub active_turn_id: Option<String>,
    pub started_at_ts: i64,
    pub updated_at_ts: i64,
    pub can_jump: bool,
    pub is_stale_running: bool,
}

impl AgentSession {
    pub fn phase_display_label(&self) -> &'static str {
        if self.phase == SessionPhase::Uncertain && self.is_stale_running {
            "上次运行，待确认"
        } else {
            self.phase.label()
        }
    }

    pub fn deep_link_uri(&self) -> Option<String> {
        if !self.can_jump {
            return None;
        }
        build_deep_link_uri(&self.key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionHookKind {
    TurnStarted,
    ApprovalRequired,
    QuestionPending,
    TurnComplete,
    TurnAborted,
    RequestResolved,
    ApplicationNotice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHookEvent {
    pub key: SessionKey,
    pub turn_id: Option<String>,
    pub kind: SessionHookKind,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub notice: Option<crate::notice::SessionNotice>,
    pub timestamp_ts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTransition {
    pub key: SessionKey,
    pub title: String,
    pub project_name: String,
    pub from: SessionPhase,
    pub to: SessionPhase,
    pub reason: Option<String>,
    pub notice: Option<crate::notice::SessionNotice>,
    pub timestamp_ts: i64,
}

impl SessionTransition {
    pub(crate) fn observe(session: &AgentSession, from: SessionPhase, at: i64, notice: Option<crate::notice::SessionNotice>) -> Self {
        Self {
            key: session.key.clone(),
            title: session.title.clone(),
            project_name: session.project_name.clone(),
            from,
            to: session.phase,
            reason: session.blocked_reason.clone(),
            notice,
            timestamp_ts: at,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionSnapshot {
    pub enabled: bool,
    pub sessions: Vec<AgentSession>,
    pub active_count: usize,
    pub blocked_count: usize,
    pub completed_recent_count: usize,
    pub filtered_subagent_count: usize,
    pub unknown_origin_count: usize,
    pub codex_root_present: bool,
    pub claude_root_present: bool,
    #[serde(default)]
    pub any_root_present: bool,
    #[serde(default)]
    pub detected_providers: Vec<AgentProvider>,
    #[serde(default)]
    pub hook_event_providers: Vec<AgentProvider>,
    #[serde(default)]
    pub system_notice_providers: Vec<AgentProvider>,
    #[serde(default)]
    pub windows_notifications_allowed: Option<bool>,
    pub last_scan_ts: Option<i64>,
    pub last_error: Option<String>,
    pub generation: u64,
}

impl AgentSessionSnapshot {
    pub fn has_any_root(&self) -> bool {
        self.any_root_present
            || self.codex_root_present
            || self.claude_root_present
            || !self.detected_providers.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSessionsConfig {
    pub enabled: bool,
    pub notify_on_complete: bool,
    pub notify_on_blocked: bool,
    pub suppress_when_foreground: bool,
    pub show_capsule_indicator: bool,
    pub show_non_desktop_sessions: bool,
    pub preview_text: bool,
    pub extract_conclusion_line: bool,
    pub notice_preferences: std::collections::BTreeMap<String, crate::notice::ProviderNoticePreference>,
}

impl Default for AiSessionsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            notify_on_complete: true,
            notify_on_blocked: true,
            suppress_when_foreground: false,
            show_capsule_indicator: true,
            show_non_desktop_sessions: true,
            preview_text: false,
            extract_conclusion_line: true,
            notice_preferences: Default::default(),
        }
    }
}

impl AiSessionsConfig {
    pub fn sanitize(&mut self) {
        self.notice_preferences.retain(|id, _| {
            AgentProvider::from_id_str(id).is_some_and(|provider| provider.id_str() == id)
        });
    }
}

/// 严格白名单 `thread_id` 校验：
/// - 非空且长度不超过 128 字节；
/// - 禁止 `"new"`（忽略大小写）；
/// - 仅允许 ASCII 字母、数字、`'-'`、`'_'`、`'.'`，且不得以 `'.'` 开头/结尾或包含 `".."`；
/// - 自动拦截路径分隔符（`'/'`、`'\'`）、查询/锚点（`'?'`、`'#'`）、协议注入（`':'`）、空白与控制字符。
pub fn validate_thread_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    if id.eq_ignore_ascii_case("new") {
        return false;
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// 将任意外部会话 ID 归一化为必然通过 `validate_thread_id` 校验的安全 ID（上限 120 字节）。
pub fn sanitize_thread_id(raw: &str, fallback_seed: &str) -> String {
    let trimmed = raw.trim();
    if validate_thread_id(trimmed) && trimmed.len() <= 120 {
        return trimmed.to_string();
    }
    let mut cleaned = String::with_capacity(trimmed.len().min(120));
    let mut prev_dot = false;
    for b in trimmed.bytes() {
        if cleaned.len() >= 120 {
            break;
        }
        let ch = if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            prev_dot = false;
            b as char
        } else if b == b'.' {
            if prev_dot || cleaned.is_empty() {
                continue;
            }
            prev_dot = true;
            '.'
        } else {
            prev_dot = false;
            '-'
        };
        cleaned.push(ch);
    }
    let cleaned = cleaned.trim_matches('.').trim_matches('-').to_string();
    let candidate = if cleaned.is_empty() {
        format!("sess-{:016x}", fnv1a_64_str(fallback_seed))
    } else if cleaned.eq_ignore_ascii_case("new") {
        format!("sess-{cleaned}")
    } else {
        cleaned
    };
    let mut truncated = candidate;
    if truncated.len() > 120 {
        truncated.truncate(120);
        truncated = truncated.trim_end_matches('.').to_string();
    }
    if validate_thread_id(&truncated) {
        truncated
    } else {
        format!("sess-{:016x}", fnv1a_64_str(fallback_seed))
    }
}

/// 严格白名单深链构造器：仅针对通过 `validate_thread_id` 校验的 Codex 会话生成 `codex://threads/{thread_id}`。
pub fn build_deep_link_uri(key: &SessionKey) -> Option<String> {
    match key.provider {
        AgentProvider::Codex if validate_thread_id(&key.thread_id) => {
            Some(format!("codex://threads/{}", key.thread_id))
        }
        _ => None,
    }
}

/// 从工作目录路径中提取可读项目目录名（兼容 `/` 与 `\` 分隔符）。
pub fn project_name_from_cwd(cwd: Option<&str>) -> String {
    let Some(raw) = cwd.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let trimmed = raw.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit(['/', '\\'])
        .find(|seg| !seg.is_empty())
        .map(str::to_string)
        .unwrap_or_default()
}

/// 格式化相对活跃时间（如 `"刚刚"`、`"3 分钟前"`、`"2 小时前"`、`"昨天"`）。
pub fn format_relative_age(updated_ts: i64, now_ts: i64) -> String {
    let diff = now_ts.saturating_sub(updated_ts);
    if diff < 60 {
        "刚刚".into()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86_400 {
        format!("{} 小时前", diff / 3600)
    } else if diff < 2 * 86_400 {
        "昨天".into()
    } else {
        format!("{} 天前", diff / 86_400)
    }
}

pub(crate) fn fnv1a_64_str(s: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in s.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

pub(crate) fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in cleaned.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

pub(crate) fn normalize_unix_ts_i64(n: i64) -> Option<i64> {
    if n <= 0 {
        return None;
    }
    if n > 10_000_000_000_000_000 {
        Some(n / 1_000_000_000)
    } else if n > 10_000_000_000_000 {
        Some(n / 1_000_000)
    } else if n > 10_000_000_000 {
        Some(n / 1_000)
    } else {
        Some(n)
    }
}

pub(crate) fn parse_flexible_timestamp_str(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(n) = trimmed.parse::<i64>() {
        return normalize_unix_ts_i64(n);
    }
    if let Ok(f) = trimmed.parse::<f64>() {
        if f.is_finite() && f > 0.0 {
            return normalize_unix_ts_i64(f as i64);
        }
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp());
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S") {
        return Some(naive.and_utc().timestamp());
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(naive.and_utc().timestamp());
    }
    None
}

pub(crate) fn parse_flexible_timestamp(val: &Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return normalize_unix_ts_i64(n);
    }
    if let Some(f) = val.as_f64().filter(|f| f.is_finite()) {
        return normalize_unix_ts_i64(f as i64);
    }
    if let Some(s) = val.as_str() {
        return parse_flexible_timestamp_str(s);
    }
    None
}

pub(crate) fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn appdata_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn local_appdata_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_meta_and_config_defaults_match_contract() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "ai-sessions");
        assert_eq!(meta.name, "AI 会话");
        assert_eq!(meta.category, PluginCategory::Efficiency);
        assert_eq!(meta.origin, PluginOrigin::Builtin);
        assert!(!meta.default_enabled);
        assert!(meta.has_panel);
        assert!(meta.has_capsule);
        assert!(meta.has_settings);
        assert!(meta.keywords.iter().any(|k| k == "codex"));
        assert!(meta.keywords.iter().any(|k| k == "antigravity"));
        assert!(meta.keywords.iter().any(|k| k == "回到会话"));

        let cfg = AiSessionsConfig::default();
        assert!(!cfg.enabled);
        assert!(cfg.notify_on_complete);
        assert!(cfg.notify_on_blocked);
        assert!(!cfg.suppress_when_foreground);
        assert!(cfg.show_capsule_indicator);
        assert!(cfg.show_non_desktop_sessions);
    }

    #[test]
    fn uri_allowlist_accepts_valid_ids_and_rejects_injections() {
        for valid in [
            "0195c1e0-7c4d-7000-8000-abcdef123456",
            "thread_alpha.1",
            "abc-123_XYZ",
            "a",
        ] {
            assert!(validate_thread_id(valid), "should accept {valid:?}");
            let key = SessionKey::new(AgentProvider::Codex, valid);
            assert_eq!(
                build_deep_link_uri(&key).as_deref(),
                Some(format!("codex://threads/{valid}").as_str())
            );
        }

        // 非 Codex 渠道绝不误发 codex:// 深链
        for other in AgentProvider::ALL.iter().copied().filter(|p| *p != AgentProvider::Codex) {
            assert_eq!(
                build_deep_link_uri(&SessionKey::new(other, "abc-123")),
                None
            );
        }

        let too_long = "a".repeat(129);
        for invalid in [
            "",
            "new",
            "NEW",
            "New",
            "a/b",
            "a\\b",
            "a?x=1",
            "a#frag",
            "..",
            "a..b",
            ".hidden",
            "trailing.",
            "has space",
            "tab\there",
            "line\nbreak",
            "ctrl\x07bell",
            "codex://threads/abc",
            "http://evil.example",
            "abc:def",
            too_long.as_str(),
        ] {
            assert!(!validate_thread_id(invalid), "must reject {invalid:?}");
            let key = SessionKey::new(AgentProvider::Codex, invalid);
            assert_eq!(build_deep_link_uri(&key), None);
        }
    }

    #[test]
    fn agent_provider_aliases_serde_labels_and_focus_support() {
        assert_eq!(AgentProvider::ALL.len(), 14);
        for &p in AgentProvider::ALL {
            assert_eq!(AgentProvider::from_id_str(p.id_str()), Some(p));
            assert!(AgentProvider::is_known_hook_provider(p.id_str()));
            assert!(!p.label().is_empty());
            let json = serde_json::to_string(&p).unwrap();
            assert_eq!(json, format!("\"{}\"", p.id_str()));
            let back: AgentProvider = serde_json::from_str(&json).unwrap();
            assert_eq!(back, p);
        }

        // 兼容旧缓存中的 PascalCase 枚举名
        assert_eq!(
            serde_json::from_str::<AgentProvider>("\"Codex\"").unwrap(),
            AgentProvider::Codex
        );
        assert_eq!(
            serde_json::from_str::<AgentProvider>("\"ClaudeCode\"").unwrap(),
            AgentProvider::ClaudeCode
        );

        let alias_cases = [
            ("agy", AgentProvider::Antigravity),
            ("antigravity-ide", AgentProvider::Antigravity),
            ("workbuddy", AgentProvider::WorkBuddy),
            ("code_buddy", AgentProvider::WorkBuddy),
            ("cursor", AgentProvider::CursorAgent),
            ("cursor-agent", AgentProvider::CursorAgent),
            ("kiro", AgentProvider::Kiro),
            ("opencode", AgentProvider::OpenCode),
            ("open-code", AgentProvider::OpenCode),
            ("gemini", AgentProvider::GeminiCli),
            ("gemini-cli", AgentProvider::GeminiCli),
            ("roo-code", AgentProvider::Cline),
            ("cascade", AgentProvider::Windsurf),
            ("codeium", AgentProvider::Windsurf),
            ("trae-cn", AgentProvider::Trae),
            ("kimi", AgentProvider::KimiCli),
            ("qwen", AgentProvider::QwenCode),
            ("qoder", AgentProvider::QwenCode),
            ("factory", AgentProvider::QwenCode),
            ("droid", AgentProvider::QwenCode),
        ];
        for (raw, expected) in alias_cases {
            assert_eq!(AgentProvider::from_id_str(raw), Some(expected), "alias {raw}");
            assert!(AgentProvider::is_known_hook_provider(raw), "known {raw}");
        }
        assert!(!AgentProvider::is_known_hook_provider("unknown-agent"));
        assert!(!AgentProvider::is_known_hook_provider(""));

        assert!(AgentProvider::Antigravity.supports_window_focus());
        assert!(AgentProvider::WorkBuddy.supports_window_focus());
        assert!(AgentProvider::CursorAgent.supports_window_focus());
        assert!(AgentProvider::Kiro.supports_window_focus());
        assert!(AgentProvider::Windsurf.supports_window_focus());
        assert!(AgentProvider::Trae.supports_window_focus());
        assert!(AgentProvider::ClaudeCode.supports_window_focus());
        assert!(AgentProvider::OpenCode.supports_window_focus());
        assert!(AgentProvider::Cline.supports_window_focus());
        assert!(!AgentProvider::Codex.supports_window_focus());
        assert!(!AgentProvider::Custom.supports_window_focus());

        let mut snap = AgentSessionSnapshot::default();
        assert!(!snap.has_any_root());
        snap.detected_providers.push(AgentProvider::Antigravity);
        assert!(snap.has_any_root());
    }

    #[test]
    fn sanitize_thread_id_always_produces_allowlisted_id() {
        for raw in [
            "",
            "new",
            "NEW",
            "../../etc/passwd",
            "codex://threads/abc:def?x=1",
            "  .leading..dots.  ",
            &"x".repeat(200),
            "会话 id 空格",
        ] {
            let safe = sanitize_thread_id(raw, "fallback-seed");
            assert!(validate_thread_id(&safe), "raw={raw:?} -> safe={safe:?}");
            assert!(safe.len() <= 120);
        }
    }

    #[test]
    fn phase_priority_and_relative_age_formatting_are_stable() {
        assert!(SessionPhase::Blocked < SessionPhase::Running);
        assert!(SessionPhase::Running < SessionPhase::Completed);
        assert!(SessionPhase::Completed < SessionPhase::Aborted);
        assert!(SessionPhase::Aborted < SessionPhase::Uncertain);

        assert_eq!(SessionPhase::Blocked.label(), "等待操作");
        assert_eq!(SessionPhase::Running.label(), "进行中");
        assert_eq!(SessionPhase::Completed.label(), "本轮已完成");
        assert_eq!(SessionPhase::Aborted.label(), "已中断");
        assert_eq!(SessionPhase::Uncertain.label(), "状态待确认");

        assert_eq!(format_relative_age(1000, 1020), "刚刚");
        assert_eq!(format_relative_age(1000, 1180), "3 分钟前");
        assert_eq!(format_relative_age(1000, 8200), "2 小时前");
        assert_eq!(format_relative_age(1000, 1000 + 90_000), "昨天");
        assert_eq!(format_relative_age(1000, 1000 + 3 * 86_400), "3 天前");

        assert_eq!(
            project_name_from_cwd(Some(r"D:\work\demo-app\")),
            "demo-app"
        );
        assert_eq!(
            project_name_from_cwd(Some("/workspace/my-app/")),
            "my-app"
        );
        assert_eq!(project_name_from_cwd(None), "");

        assert_eq!(AgentProvider::from_id_str("codex"), Some(AgentProvider::Codex));
        assert_eq!(
            AgentProvider::from_id_str("claude_code"),
            Some(AgentProvider::ClaudeCode)
        );
        assert_eq!(AgentProvider::Codex.id_str(), "codex");
    }
}
