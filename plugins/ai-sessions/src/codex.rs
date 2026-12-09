//! Codex 本地 `session_index.jsonl` 与 `sessions/**/rollout-*.jsonl` 增量解析引擎：
//! - 全部状态由实例持有（`CodexSessionEngine`），零全局 `static` 缓存；
//! - 超大滚动日志冷启动采用「首行 `session_meta`（上限 512 KiB）+ 末尾 1 MiB 窗口」有界引导；
//! - 严格过滤子代理（`source = {"subagent": ...}`、`thread_source = "guardian_review" | "subagent" | "review"`）；
//! - 轮次感知状态机（`active_turn_id` + 有界 `closed_turns`），防止迟到的旧轮完成事件误关新轮；
//! - 外部 Hook 权威高于同 `(SessionKey, turn_id)` 的本地日志推断，冷启动静默零告警。

mod cache;
mod engine;
mod parser;
#[cfg(test)]
mod tests;

pub const STALE_RUNNING_SECS: i64 = 600;
pub const COMPLETED_RECENT_SECS: i64 = 300;
/// 无状态 Windows WPN Toast 派生的临时 `Blocked` 影子卡最长存活时长（15 分钟）；
/// 原生引擎的真实 `Blocked` 会话不受此上限影响。
pub const WPN_BLOCKED_TTL_SECS: i64 = 15 * 60;

pub use cache::{
    PersistedEngineCache, PersistedFileKind, PersistedFileState, PersistedIndexEntry,
    PersistedSessionRecord,
};
pub use engine::{CodexSessionEngine, ScanOutcome};
pub use parser::{classify_origin, sanitize_user_prompt};
