//! Codex 提示词清洗、来源分类、Rollout / `session_index.jsonl` 行解析与目录收集。

use crate::model::{validate_thread_id, SessionOrigin};
use crate::notice::{SessionNotice, SessionNoticeKind};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_DIR_SCAN_FILES: usize = 4096;
const MAX_ROLLOUT_WALK_DEPTH: usize = 8;

pub(super) const ROLLOUT_EVENT_NEEDLES: [&[u8]; 16] = [
    b"event_msg",
    b"task_started",
    b"turn_started",
    b"task_complete",
    b"turn_complete",
    b"turn_aborted",
    b"approval",
    b"permission",
    b"request_user_input",
    b"question",
    b"elicitation",
    b"waiting_for_input",
    b"item_completed",
    b"user_message",
    b"token_count",
    b"function_call_output",
];

#[derive(Debug)]
pub(super) enum ParsedRolloutEvent {
    TurnStarted {
        turn_id: Option<String>,
        ts: i64,
    },
    Blocked {
        turn_id: Option<String>,
        reason: String,
        notice: SessionNotice,
        ts: i64,
    },
    TurnComplete {
        turn_id: Option<String>,
        notice: SessionNotice,
        ts: i64,
    },
    TurnAborted {
        turn_id: Option<String>,
        failed: bool,
        ts: i64,
    },
    RequestResolved {
        turn_id: Option<String>,
        notice: SessionNotice,
        explicit: bool,
        ts: i64,
    },
    Activity {
        turn_id: Option<String>,
        title_hint: Option<String>,
        ts: i64,
    },
}

pub(super) struct ParsedSessionMeta {
    pub(super) is_subagent: bool,
    pub(super) thread_id: Option<String>,
    pub(super) origin: SessionOrigin,
    pub(super) cwd: Option<String>,
    pub(super) started_at_ts: i64,
}

/// 清理 Codex 用户提示词中的系统注入模板（`<environment_context>`、`# AGENTS.md instructions`、
/// `<permissions instructions>`、`<skills_instructions>` 等），并优先提取 `## My request for Codex:` 之后的真实用户需求。
pub fn sanitize_user_prompt(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return String::new();
    }

    // 1. 若存在 `## My request for Codex:` 标记，直接截取其后的真实用户请求
    let marker = "## my request for codex:";
    if let Some(idx) = text.to_ascii_lowercase().find(marker) {
        let after = text[idx + marker.len()..].trim();
        if !after.is_empty() {
            text = after.to_string();
        }
    }

    // 2. 剥离已知 XML/尖括号注入块
    for (open_tag, close_tag) in [
        ("<environment_context>", "</environment_context>"),
        ("<permissions instructions>", "</permissions instructions>"),
        ("<skills_instructions>", "</skills_instructions>"),
        ("<instructions>", "</instructions>"),
        ("<user_instructions>", "</user_instructions>"),
        ("<collaboration_mode>", "</collaboration_mode>"),
        ("<turn_aborted>", "</turn_aborted>"),
    ] {
        text = strip_tagged_block_ci(&text, open_tag, close_tag);
    }

    // 3. 剥离 `# AGENTS.md instructions` 注入段落
    let mut kept_lines = Vec::new();
    let mut skipping_agents = false;
    for line in text.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("# agents.md instructions") {
            skipping_agents = true;
            continue;
        }
        if skipping_agents {
            if trimmed.is_empty() {
                skipping_agents = false;
            }
            continue;
        }
        if !trimmed.is_empty() {
            kept_lines.push(trimmed);
        }
    }

    kept_lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_tagged_block_ci(input: &str, open_tag: &str, close_tag: &str) -> String {
    let mut current = input.to_string();
    loop {
        let lower = current.to_ascii_lowercase();
        let Some(start) = lower.find(open_tag) else {
            break;
        };
        let search_from = start + open_tag.len();
        if let Some(rel_end) = lower[search_from..].find(close_tag) {
            let end = search_from + rel_end + close_tag.len();
            let mut next = String::with_capacity(current.len());
            next.push_str(&current[..start]);
            next.push(' ');
            next.push_str(&current[end..]);
            current = next;
        } else {
            current.truncate(start);
            break;
        }
    }
    current
}

/// 按 `session_meta.payload.originator` 识别会话来源客户端。
pub fn classify_origin(originator: &str) -> SessionOrigin {
    let lower = originator.trim().to_ascii_lowercase();
    if lower.contains("desktop") || lower.contains("codex_app") {
        SessionOrigin::Desktop
    } else if lower.contains("cli") {
        SessionOrigin::Cli
    } else if lower.contains("vscode") || lower.contains("cursor") || lower.contains("ide") {
        SessionOrigin::Ide
    } else {
        SessionOrigin::Unknown
    }
}

fn parse_timestamp_ts(val: &Value) -> Option<i64> {
    if let Some(n) = val.as_i64() {
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(f) = val.as_f64().filter(|f| f.is_finite()) {
        let n = f as i64;
        return if n > 10_000_000_000 {
            Some(n / 1000)
        } else if n > 0 {
            Some(n)
        } else {
            None
        };
    }
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<i64>() {
            return if n > 10_000_000_000 {
                Some(n / 1000)
            } else if n > 0 {
                Some(n)
            } else {
                None
            };
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp());
        }
    }
    None
}

pub(super) fn parse_session_index_line(line: &str) -> Option<(String, String, i64)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let id = v
        .get("id")
        .or_else(|| v.get("thread_id"))
        .or_else(|| v.get("session_id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| validate_thread_id(s))?
        .to_string();
    let name = v
        .get("thread_name")
        .or_else(|| v.get("title"))
        .or_else(|| v.get("name"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let updated_ts = v
        .get("updated_at")
        .or_else(|| v.get("updated_at_ts"))
        .or_else(|| v.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(0);
    Some((id, name, updated_ts))
}

fn is_subagent_source(v: &Value, payload: &Value) -> bool {
    for src in [payload.get("source"), v.get("source")].into_iter().flatten() {
        match src {
            Value::Object(map) => {
                if map.contains_key("subagent")
                    || map.contains_key("guardian")
                    || map.contains_key("guardian_review")
                {
                    return true;
                }
            }
            Value::String(s) => {
                let lower = s.trim().to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "subagent" | "guardian" | "guardian_review" | "review"
                ) {
                    return true;
                }
            }
            _ => {}
        }
    }
    for ts in [payload.get("thread_source"), v.get("thread_source")]
        .into_iter()
        .flatten()
    {
        if let Some(s) = ts.as_str() {
            let lower = s.trim().to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "guardian" | "guardian_review" | "subagent" | "review"
            ) {
                return true;
            }
        }
    }
    false
}

pub(super) fn parse_session_meta_line(line: &str, fallback_ts: i64) -> Option<ParsedSessionMeta> {
    let v: Value = serde_json::from_str(line).ok()?;
    let line_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let payload = v.get("payload").unwrap_or(&v);
    if line_type != "session_meta"
        && payload.get("originator").is_none()
        && payload.get("id").is_none()
    {
        return None;
    }

    let is_subagent = is_subagent_source(&v, payload);
    let thread_id = payload
        .get("id")
        .or_else(|| payload.get("session_id"))
        .or_else(|| v.get("id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let cwd = payload
        .get("cwd")
        .or_else(|| v.get("cwd"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let originator = payload
        .get("originator")
        .or_else(|| v.get("originator"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let origin = classify_origin(originator);
    let started_at_ts = v
        .get("timestamp")
        .or_else(|| payload.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(fallback_ts);

    Some(ParsedSessionMeta {
        is_subagent,
        thread_id,
        origin,
        cwd,
        started_at_ts,
    })
}

pub(super) fn truncate_reason(raw: &str, max_chars: usize) -> String {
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

pub(super) fn parse_rollout_event_line(line: &str, fallback_ts: i64) -> Option<ParsedRolloutEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    let outer_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
    if outer_type == "response_item" {
        let item = v.get("payload")?;
        let ts = v.get("timestamp").and_then(parse_timestamp_ts).unwrap_or(fallback_ts);
        let turn_id = item.get("turn_id").or_else(|| v.get("turn_id"))
            .and_then(Value::as_str).filter(|id| validate_thread_id(id)).map(str::to_owned);
        let request = item.get("call_id").and_then(Value::as_str).filter(|id| validate_thread_id(id))?;
        return match item.get("type").and_then(Value::as_str) {
            Some("function_call") if matches!(
                item.get("name").and_then(Value::as_str),
                Some("request_user_input" | "functions.request_user_input" | "functions.request_user_input_async")
            ) => {
                let arguments = item.get("arguments").and_then(Value::as_str)
                    .filter(|s| s.len() <= 32 * 1024)
                    .and_then(|s| serde_json::from_str::<Value>(s).ok());
                let notice = SessionNotice::question(turn_id.as_deref(), Some(request), arguments.as_ref().unwrap_or(&Value::Null));
                Some(ParsedRolloutEvent::Blocked {
                    turn_id,
                    reason: "等待你回复".into(),
                    notice,
                    ts,
                })
            }
            Some("function_call_output") => {
                let notice = SessionNotice::new(SessionNoticeKind::Resolved, turn_id.as_deref(), Some(request));
                Some(ParsedRolloutEvent::RequestResolved { turn_id, notice, explicit: false, ts })
            }
            _ => None,
        };
    }
    let (ev_type, payload) = if outer_type == "event_msg" {
        let p = v.get("payload")?;
        let t = p.get("type").and_then(|x| x.as_str())?;
        (t, p)
    } else if matches!(
        outer_type,
        "task_started"
            | "turn_started"
            | "task_complete"
            | "turn_complete"
            | "turn_aborted"
            | "turn_failed"
            | "exec_approval_request"
            | "apply_patch_approval_request"
            | "approval_required"
            | "request_permissions"
            | "permission_request"
            | "request_user_input"
            | "question_pending"
            | "waiting_for_input"
            | "elicitation_request"
            | "request_user_input_resolved"
            | "approval_resolved"
    ) {
        (outer_type, v.get("payload").unwrap_or(&v))
    } else {
        return None;
    };

    let ts = v
        .get("timestamp")
        .or_else(|| payload.get("timestamp"))
        .and_then(parse_timestamp_ts)
        .unwrap_or(fallback_ts);
    let turn_id = payload
        .get("turn_id")
        .or_else(|| payload.get("task_id"))
        .or_else(|| v.get("turn_id"))
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| validate_thread_id(s))
        .map(str::to_string);

    let request_id = ["request_id", "call_id", "item_id"].into_iter()
        .find_map(|key| payload.get(key).and_then(Value::as_str));
    let waiting = |kind, reason: &str| {
        let notice = if kind == SessionNoticeKind::Question {
            SessionNotice::question(turn_id.as_deref(), request_id, payload)
        } else {
            SessionNotice::new(kind, turn_id.as_deref(), request_id)
        };
        ParsedRolloutEvent::Blocked { turn_id: turn_id.clone(), reason: reason.into(), notice, ts }
    };
    match ev_type {
        "task_started" | "turn_started" => Some(ParsedRolloutEvent::TurnStarted { turn_id, ts }),
        "exec_approval_request" | "apply_patch_approval_request"
        | "approval_required" | "request_permissions" | "permission_request" => {
            Some(waiting(SessionNoticeKind::Approval, "等待审批"))
        }
        "request_user_input" | "question_pending" | "elicitation_request" => {
            Some(waiting(SessionNoticeKind::Question, "等待你回复"))
        }
        "waiting_for_input" => Some(waiting(SessionNoticeKind::Waiting, "等待操作")),
        "request_user_input_resolved" | "approval_resolved" => {
            let notice = SessionNotice::new(SessionNoticeKind::Resolved, turn_id.as_deref(), request_id);
            notice.request_id.as_ref()?;
            Some(ParsedRolloutEvent::RequestResolved { turn_id, notice, explicit: true, ts })
        }
        "task_complete" | "turn_complete" => {
            let notice = SessionNotice::new(SessionNoticeKind::Completed, turn_id.as_deref(), None)
                .with_text(payload.get("last_agent_message").and_then(Value::as_str));
            Some(ParsedRolloutEvent::TurnComplete { turn_id, notice, ts })
        }
        "turn_aborted" | "turn_failed" => Some(ParsedRolloutEvent::TurnAborted {
            turn_id,
            failed: ev_type == "turn_failed" || matches!(
                payload.get("reason").and_then(Value::as_str), Some("error" | "failed")
            ),
            ts,
        }),
        "user_message" => {
            let title_hint = payload
                .get("message")
                .or_else(|| payload.get("text"))
                .or_else(|| payload.get("content"))
                .and_then(|x| x.as_str())
                .map(str::to_string);
            Some(ParsedRolloutEvent::Activity {
                turn_id,
                title_hint,
                ts,
            })
        }
        _ if outer_type == "event_msg" => Some(ParsedRolloutEvent::Activity {
            turn_id,
            title_hint: None,
            ts,
        }),
        _ => None,
    }
}

pub(super) fn collect_recent_rollout_files(
    root: &Path,
    cutoff_ts: i64,
    limit: usize,
) -> Vec<(PathBuf, i64)> {
    let mut all: Vec<(PathBuf, i64, u32)> = Vec::new();
    walk_rollout_dir(root, cutoff_ts, MAX_DIR_SCAN_FILES, 0, &mut all);
    all.sort_by_key(|a| std::cmp::Reverse((a.1, a.2)));
    all.truncate(limit);
    all.into_iter().map(|(p, ts, _)| (p, ts)).collect()
}

fn walk_rollout_dir(
    dir: &Path,
    cutoff_ts: i64,
    cap: usize,
    depth: usize,
    out: &mut Vec<(PathBuf, i64, u32)>,
) {
    if depth >= MAX_ROLLOUT_WALK_DEPTH || out.len() >= cap {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.flatten().collect();
    // 逆序遍历 YYYY/MM/DD 子目录，优先命中最新日期目录下的 rollout 文件
    entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));

    for entry in entries {
        if out.len() >= cap {
            break;
        }
        if entry.file_type().ok().is_some_and(|ft| ft.is_symlink()) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_rollout_dir(&path, cutoff_ts, cap, depth + 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("rollout-") && name.ends_with(".jsonl") {
                let (mtime_ts, mtime_nanos) = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
                    .unwrap_or((0, 0));
                if mtime_ts >= cutoff_ts {
                    out.push((path, mtime_ts, mtime_nanos));
                }
            }
        }
    }
}
