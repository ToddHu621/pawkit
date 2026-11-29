//! AI 会话插件数据模型、配置结构、插件元数据与严格白名单深链构造器。

use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};

pub fn plugin_meta() -> PluginMeta {
    PluginMeta {
        id: "ai-sessions".into(),
        name: "AI 会话".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "只读感知本机 Codex / Claude Code 会话的运行、等待操作与完成状态，支持任务完成提醒与安全一键回到原会话。".into(),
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
            "会话".into(),
            "任务".into(),
            "完成提醒".into(),
            "回到会话".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentProvider {
    #[default]
    Codex,
    ClaudeCode,
    CursorAgent,
    Custom,
}

impl AgentProvider {
    pub fn id_str(&self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude_code",
            Self::CursorAgent => "cursor_agent",
            Self::Custom => "custom",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" => Some(Self::Codex),
            "claude_code" | "claude-code" | "claude" => Some(Self::ClaudeCode),
            "cursor_agent" | "cursor-agent" | "cursor" => Some(Self::CursorAgent),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::CursorAgent => "Cursor Agent",
            Self::Custom => "自定义 Agent",
        }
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHookEvent {
    pub key: SessionKey,
    pub turn_id: Option<String>,
    pub kind: SessionHookKind,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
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
    pub timestamp_ts: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    pub last_scan_ts: Option<i64>,
    pub last_error: Option<String>,
    pub generation: u64,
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
        }
    }
}

impl AiSessionsConfig {
    pub fn sanitize(&mut self) {}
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
        assert_eq!(
            build_deep_link_uri(&SessionKey::new(AgentProvider::ClaudeCode, "abc-123")),
            None
        );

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
