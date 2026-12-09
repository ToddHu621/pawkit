//! 本地多平台 AI 编程会话感知插件（`ai-sessions`）：
//! - 纯只读、零侵入感知本机 Codex / Claude Code / Antigravity / Kiro / OpenCode / Cline /
//!   WorkBuddy / Cursor / Gemini CLI / Windsurf / Trae 等多平台 AI 编程会话的运行、等待操作与完成状态；
//! - 基于 `pawkit_core::jsonl_tail` 与 Windows 内置 `winsqlite3.dll` 只读 SQLite 实现低开销增量追踪；
//! - 基于原生 Win32 `ReadDirectoryChangesW` 与 Windows 通知中心（WPN）实现事件驱动监听与零泄漏关停；
//! - 提供安全一键 Hook 安装/卸载与外部 Hook stdin 负载归一化，支持严格白名单 `codex://threads/{thread_id}` 深链。

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod extra_agents;
pub mod hook_installer;
pub mod kiro;
pub mod model;
pub mod notice;
pub mod service;
pub mod sqlite_ro;
pub mod watcher_win;
pub mod wpn_toasts;

pub use antigravity::{
    default_antigravity_roots, parse_workspace_uris, AntigravitySessionEngine,
};
pub use claude_code::ClaudeCodeSessionEngine;
pub use codex::{
    classify_origin, sanitize_user_prompt, CodexSessionEngine, PersistedEngineCache, ScanOutcome,
    COMPLETED_RECENT_SECS, STALE_RUNNING_SECS,
};
pub use extra_agents::{ExtraAgentsEngine, ExtraAgentsRoots};
pub use hook_installer::{
    build_hook_command, inspect_all_hook_targets, inspect_hook_target_at, install_hook_target,
    install_hook_target_at, normalize_external_hook_payload, uninstall_hook_target,
    uninstall_hook_target_at, HookTarget, HookTargetStatus, NormalizedHookForward,
};
pub use kiro::{default_kiro_sessions_dir, KiroSessionEngine};
pub use model::{
    build_deep_link_uri, format_relative_age, plugin_meta, project_name_from_cwd,
    sanitize_thread_id, validate_thread_id, AgentProvider, AgentSession, AgentSessionSnapshot,
    AiSessionsConfig, PhaseSource, SessionHookEvent, SessionHookKind, SessionKey, SessionOrigin,
    SessionPhase, SessionTransition,
};
pub use service::AiSessionService;
pub use notice::{
    extract_explicit_summary, first_notice_sentence, plain_excerpt, ProviderNoticePreference,
    SessionNotice, SessionNoticeKind,
};
pub use sqlite_ro::{db_fingerprint, ReadOnlySqlite, SqlParam, SqliteRow};
pub use wpn_toasts::{
    classify_ai_toast, extract_toast_texts, match_ai_primary_id, unescape_xml_entities,
    ClassifiedAiToast, WpnAiToastWatcher,
};
