//! 本地 AI 编程会话感知插件（`ai-sessions`）：
//! - 纯只读、零侵入感知本机 Codex 等 AI 编程会话的运行、等待操作与完成状态；
//! - 基于 `pawkit_core::jsonl_tail` 实现超大日志冷启动头尾窗口保护、换行提交偏移与截断重置；
//! - 基于原生 Win32 `ReadDirectoryChangesW` 实现事件驱动监听与零泄漏关停；
//! - 通过严格白名单 `codex://threads/{thread_id}` 安全构造回到原会话的深度链接。

pub mod claude_code;
pub mod codex;
pub mod model;
pub mod service;
pub mod watcher_win;

pub use claude_code::ClaudeCodeSessionEngine;
pub use codex::{
    classify_origin, CodexSessionEngine, PersistedEngineCache, ScanOutcome, COMPLETED_RECENT_SECS,
    STALE_RUNNING_SECS,
};
pub use model::{
    build_deep_link_uri, format_relative_age, plugin_meta, project_name_from_cwd,
    validate_thread_id, AgentProvider, AgentSession, AgentSessionSnapshot, AiSessionsConfig,
    PhaseSource, SessionHookEvent, SessionHookKind, SessionKey, SessionOrigin, SessionPhase,
    SessionTransition,
};
pub use service::AiSessionService;
