use super::engine::{
    COLD_TAIL_WINDOW_BYTES, MAX_EXTRA_INDEX_ENTRIES, MAX_RETAINED_SESSIONS, ROLLOUT_LOOKBACK_SECS,
};
use super::*;
use crate::model::{
    AgentProvider, AiSessionsConfig, PhaseSource, SessionHookEvent, SessionHookKind, SessionKey,
    SessionOrigin, SessionPhase,
};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-ai-sessions-codex-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sessions").join("2026").join("11").join("28")).unwrap();
        Self(dir)
    }

    fn rollout(&self, name: &str) -> PathBuf {
        self.0
            .join("sessions")
            .join("2026")
            .join("11")
            .join("28")
            .join(name)
    }

    fn index_path(&self) -> PathBuf {
        self.0.join("session_index.jsonl")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn meta_line(
    id: &str,
    cwd: &str,
    originator: &str,
    source_json: &str,
    thread_source: &str,
    ts: i64,
) -> String {
    format!(
        "{{\"timestamp\":{ts},\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"originator\":\"{originator}\",\"source\":{source_json},\"thread_source\":\"{thread_source}\"}}}}\n"
    )
}

fn event_line(kind: &str, turn_id: &str, ts: i64, extra: &str) -> String {
    format!(
        "{{\"timestamp\":{ts},\"type\":\"event_msg\",\"payload\":{{\"type\":\"{kind}\",\"turn_id\":\"{turn_id}\"{extra}}}}}\n"
    )
}

#[test]
fn notice_round_identity_hydrates_late_text_and_does_not_replay_history() {
    use crate::{SessionNotice, SessionNoticeKind as Kind};
    let root = TempRoot::new("notice-identity");
    let now = chrono::Utc::now().timestamp();
    for (thread, originator, source) in [
        ("desktop-a", "codex_work_desktop", "\"vscode\""),
        ("cli-a", "codex_cli_rs", "\"cli\""),
    ] {
        let path = root.rollout(&format!("rollout-2026-11-28-{thread}.jsonl"));
        std::fs::write(&path, [
            meta_line(thread, "D:/example", originator, source, "user", now - 5),
            event_line("task_started", "old-turn", now - 4, ""),
            event_line("task_complete", "old-turn", now - 3, r#","last_agent_message":"历史内容""#),
            event_line("task_started", "turn-a", now - 2, ""),
        ].concat()).unwrap();
    }
    let mut engine = CodexSessionEngine::new();
    assert!(engine.scan_codex_root(&root.0, now, true).transitions.is_empty());
    let session_key = SessionKey::new(AgentProvider::Codex, "desktop-a");
    let hook = engine.apply_hook_event(SessionHookEvent {
        key: session_key.clone(),
        turn_id: Some("turn-a".into()),
        kind: SessionHookKind::TurnComplete,
        title: None,
        cwd: None,
        reason: None,
        notice: Some(SessionNotice::new(Kind::Completed, Some("turn-a"), None)),
        timestamp_ts: now,
    }, false).unwrap();
    let expected = hook.notice.unwrap().exact_key(&session_key);
    for thread in ["desktop-a", "cli-a"] {
        let mut file = OpenOptions::new().append(true).open(root.rollout(&format!("rollout-2026-11-28-{thread}.jsonl"))).unwrap();
        file.write_all([
            event_line("task_complete", "turn-a", now, r#","last_agent_message":"还需要我继续吗？""#),
            event_line("task_started", "turn-b", now + 1, ""),
            event_line("task_complete", "turn-b", now + 2, r#","last_agent_message":"第二轮已完成。""#),
        ].concat().as_bytes()).unwrap();
    }
    let scan = engine.scan_codex_root(&root.0, now + 2, false);
    assert_eq!(scan.transitions.len(), 4);
    let fill = scan.transitions.iter().filter(|tr| tr.key == session_key)
        .find_map(|tr| tr.notice.as_ref().filter(|notice| notice.update_only)).unwrap();
    assert_eq!(fill.exact_key(&session_key), expected);
    assert_eq!(fill.kind, Kind::Completed);
    assert_eq!(fill.text.as_deref(), Some("还需要我继续吗？"));
    assert_eq!(scan.transitions.iter().filter(|tr| tr.notice.as_ref().is_some_and(|n| n.turn_id.as_deref() == Some("turn-b"))).count(), 2);
    let snap = engine.snapshot(&AiSessionsConfig { enabled: true, ..Default::default() }, now + 2, 1);
    assert!(snap.sessions.iter().any(|s| s.key.thread_id == "desktop-a" && s.origin == SessionOrigin::Desktop));
    assert!(snap.sessions.iter().any(|s| s.key.thread_id == "cli-a" && s.origin == SessionOrigin::Cli));
    let cache = serde_json::to_string(&engine.export_cache()).unwrap();
    assert!(!cache.contains("还需要我继续") && !cache.contains("历史内容"));

    // Duplicate turn_aborted for an already-closed turn must not re-emit Failed/Interrupted.
    let mut dup_file = OpenOptions::new()
        .append(true)
        .open(root.rollout("rollout-2026-11-28-desktop-a.jsonl"))
        .unwrap();
    dup_file
        .write_all(event_line("turn_failed", "turn-b", now + 3, "").as_bytes())
        .unwrap();
    let dup_scan = engine.scan_codex_root(&root.0, now + 3, false);
    assert!(
        dup_scan.transitions.is_empty(),
        "turn_failed for an already-closed turn must not emit a duplicate transition"
    );
}

#[test]
fn explicit_codex_questions_and_answers_stay_in_their_own_session_and_request() {
    use crate::SessionNoticeKind as Kind;
    let root = TempRoot::new("request-identity");
    let now = chrono::Utc::now().timestamp();
    let path = root.rollout("rollout-2026-11-28-question.jsonl");
    std::fs::write(&path, [
        meta_line("cli-questions", "D:/example", "codex_cli_rs", "\"cli\"", "user", now - 3),
        event_line("task_started", "active", now - 2, ""),
    ].concat()).unwrap();
    let mut engine = CodexSessionEngine::new();
    engine.scan_codex_root(&root.0, now, true);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    for (id, tool, question) in [
        ("other", "different_tool", "只是一段普通内容？"),
        ("ask-a", "request_user_input", "是否保留配置？"),
        ("ask-b", "request_user_input", "选择哪个版本？"),
    ] {
        let arguments = serde_json::json!({"questions":[{"question":question,"options":[{"label":"保留"}]}]});
        writeln!(file, "{}", serde_json::json!({
            "timestamp":now, "type":"response_item",
            "payload":{"type":"function_call","name":tool,"call_id":id,"arguments":arguments.to_string()}
        })).unwrap();
    }
    let observed = engine.scan_codex_root(&root.0, now, false);
    assert_eq!(observed.transitions.len(), 2);
    for (transition, request) in observed.transitions.iter().zip(["ask-a", "ask-b"]) {
        let notice = transition.notice.as_ref().unwrap();
        assert_eq!(notice.turn_id.as_deref(), Some("active"));
        assert_eq!(notice.request_id.as_deref(), Some(request));
        assert_eq!(notice.kind, Kind::Question);
    }
    writeln!(file, "{}", serde_json::json!({
        "timestamp":now+1, "type":"response_item",
        "payload":{"type":"function_call_output","call_id":"ask-a","output":"私有答案"}
    })).unwrap();
    let after = engine.scan_codex_root(&root.0, now + 1, false);
    assert_eq!(after.transitions.len(), 1);
    let resolved = after.transitions[0].notice.as_ref().unwrap();
    assert_eq!(resolved.kind, Kind::Resolved);
    assert_eq!(resolved.request_id.as_deref(), Some("ask-a"));
    assert!(resolved.text.is_none());
    assert_eq!(after.transitions[0].to, SessionPhase::Blocked);
}

#[test]
fn concurrent_sessions_in_same_cwd_remain_independent_with_distinct_deep_links() {
    let root = TempRoot::new("concurrent");
    let now = chrono::Utc::now().timestamp();
    let file_a = root.rollout("rollout-2026-11-28-a.jsonl");
    let file_b = root.rollout("rollout-2026-11-28-b.jsonl");

    std::fs::write(
        &file_a,
        format!(
            "{}{}",
            meta_line("thread-aaa", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
            event_line("task_started", "turn-a1", now - 20, "")
        ),
    )
    .unwrap();
    std::fs::write(
        &file_b,
        format!(
            "{}{}",
            meta_line("thread-bbb", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 25),
            event_line("task_started", "turn-b1", now - 15, "")
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };

    // 冷启动：两个会话均处于 Running，且零告警
    let cold = engine.scan_codex_root(&root.0, now, true);
    assert!(cold.transitions.is_empty());
    let snap1 = engine.snapshot(&cfg, now, 1);
    assert_eq!(snap1.sessions.len(), 2);
    assert_eq!(snap1.active_count, 2);

    // 会话 A 完成，会话 B 仍保持 Running
    {
        let mut f = OpenOptions::new().append(true).open(&file_a).unwrap();
        f.write_all(event_line("task_complete", "turn-a1", now + 5, "").as_bytes())
            .unwrap();
    }
    let live = engine.scan_codex_root(&root.0, now + 5, false);
    assert_eq!(live.transitions.len(), 1);
    assert_eq!(live.transitions[0].key.thread_id, "thread-aaa");
    assert_eq!(live.transitions[0].from, SessionPhase::Running);
    assert_eq!(live.transitions[0].to, SessionPhase::Completed);

    let snap2 = engine.snapshot(&cfg, now + 5, 2);
    assert_eq!(snap2.active_count, 1);
    assert_eq!(snap2.completed_recent_count, 1);
    let sa = snap2.sessions.iter().find(|s| s.key.thread_id == "thread-aaa").unwrap();
    let sb = snap2.sessions.iter().find(|s| s.key.thread_id == "thread-bbb").unwrap();
    assert_ne!(sa.key, sb.key);
    assert_eq!(sa.phase, SessionPhase::Completed);
    assert_eq!(sb.phase, SessionPhase::Running);
    assert_eq!(sa.deep_link_uri().as_deref(), Some("codex://threads/thread-aaa"));
    assert_eq!(sb.deep_link_uri().as_deref(), Some("codex://threads/thread-bbb"));
}

#[test]
fn session_index_rename_updates_title_without_changing_session_key() {
    let root = TempRoot::new("rename");
    let now = chrono::Utc::now().timestamp();
    let file = root.rollout("rollout-2026-11-28-rename.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}{}",
            meta_line("thread-r1", "D:/work/demo-app", "Codex Desktop", "\"vscode\"", "user", now - 20),
            event_line("task_started", "t1", now - 10, "")
        ),
    )
    .unwrap();
    std::fs::write(
        root.index_path(),
        format!("{{\"id\":\"thread-r1\",\"thread_name\":\"初始标题\",\"updated_at\":{}}}\n", now - 5),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };
    let _ = engine.scan_codex_root(&root.0, now, true);
    let snap1 = engine.snapshot(&cfg, now, 1);
    assert_eq!(snap1.sessions.len(), 1);
    assert_eq!(snap1.sessions[0].title, "初始标题");
    let key1 = snap1.sessions[0].key.clone();

    // 追加重命名记录
    {
        let mut f = OpenOptions::new().append(true).open(root.index_path()).unwrap();
        writeln!(
            f,
            "{{\"id\":\"thread-r1\",\"thread_name\":\"重命名后的会话\",\"updated_at\":{}}}",
            now + 3
        )
        .unwrap();
    }
    let live = engine.scan_codex_root(&root.0, now + 3, false);
    assert!(live.state_changed);
    assert!(live.transitions.is_empty());
    let snap2 = engine.snapshot(&cfg, now + 3, 2);
    assert_eq!(snap2.sessions.len(), 1);
    assert_eq!(snap2.sessions[0].key, key1);
    assert_eq!(snap2.sessions[0].title, "重命名后的会话");
}

#[test]
fn late_task_complete_for_old_turn_never_closes_newer_active_turn() {
    let root = TempRoot::new("turn-guard");
    let now = chrono::Utc::now().timestamp();
    let file = root.rollout("rollout-2026-11-28-turns.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}{}{}",
            meta_line("thread-turn", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
            event_line("task_started", "turn-1", now - 20, ""),
            event_line("task_started", "turn-2", now - 10, "")
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };
    let _ = engine.scan_codex_root(&root.0, now, true);
    assert_eq!(
        engine.snapshot(&cfg, now, 1).sessions[0].active_turn_id.as_deref(),
        Some("turn-2")
    );

    // 迟到的 turn-1 完成事件不能关闭正在进行的 turn-2
    {
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(event_line("task_complete", "turn-1", now + 2, "").as_bytes())
            .unwrap();
    }
    let live1 = engine.scan_codex_root(&root.0, now + 2, false);
    assert!(live1.transitions.is_empty());
    let s1 = &engine.snapshot(&cfg, now + 2, 2).sessions[0];
    assert_eq!(s1.phase, SessionPhase::Running);
    assert_eq!(s1.active_turn_id.as_deref(), Some("turn-2"));

    // 真正匹配 turn-2 的完成事件才会关闭会话并触发通知
    {
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(event_line("task_complete", "turn-2", now + 4, "").as_bytes())
            .unwrap();
    }
    let live2 = engine.scan_codex_root(&root.0, now + 4, false);
    assert_eq!(live2.transitions.len(), 1);
    assert_eq!(live2.transitions[0].to, SessionPhase::Completed);
    assert_eq!(engine.snapshot(&cfg, now + 4, 3).sessions[0].phase, SessionPhase::Completed);
}

#[test]
fn real_desktop_originator_accepted_and_subagents_filtered_and_counted() {
    let root = TempRoot::new("subagent-filter");
    let now = chrono::Utc::now().timestamp();

    let real_desktop = root.rollout("rollout-2026-11-28-desktop.jsonl");
    std::fs::write(
        &real_desktop,
        format!(
            "{}{}",
            meta_line("thread-real", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 20),
            event_line("task_started", "t1", now - 10, "")
        ),
    )
    .unwrap();

    let subagent_obj = root.rollout("rollout-2026-11-28-sub1.jsonl");
    std::fs::write(
        &subagent_obj,
        format!(
            "{}{}",
            meta_line(
                "thread-sub1",
                "D:/work/demo-app",
                "codex_work_desktop",
                "{\"subagent\":{\"parent\":\"thread-real\"}}",
                "user",
                now - 18
            ),
            event_line("task_started", "ts1", now - 12, "")
        ),
    )
    .unwrap();

    let guardian_review = root.rollout("rollout-2026-11-28-sub2.jsonl");
    std::fs::write(
        &guardian_review,
        format!(
            "{}{}",
            meta_line(
                "thread-sub2",
                "D:/work/demo-app",
                "codex_work_desktop",
                "\"vscode\"",
                "guardian_review",
                now - 16
            ),
            event_line("task_started", "ts2", now - 11, "")
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };
    let _ = engine.scan_codex_root(&root.0, now, true);
    let snap = engine.snapshot(&cfg, now, 1);

    assert_eq!(snap.sessions.len(), 1);
    assert_eq!(snap.sessions[0].key.thread_id, "thread-real");
    assert_eq!(snap.sessions[0].origin, SessionOrigin::Desktop);
    assert_eq!(snap.filtered_subagent_count, 2);
}

#[test]
fn cold_start_is_silent_while_live_complete_and_blocked_emit_transitions() {
    let root = TempRoot::new("cold-vs-live");
    let now = chrono::Utc::now().timestamp();

    let hist_done = root.rollout("rollout-2026-11-28-done.jsonl");
    std::fs::write(
        &hist_done,
        format!(
            "{}{}{}",
            meta_line("thread-done", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 100),
            event_line("task_started", "t1", now - 90, ""),
            event_line("task_complete", "t1", now - 80, "")
        ),
    )
    .unwrap();

    let hist_blocked = root.rollout("rollout-2026-11-28-blocked.jsonl");
    std::fs::write(
        &hist_blocked,
        format!(
            "{}{}{}",
            meta_line("thread-blk", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 70),
            event_line("task_started", "t2", now - 60, ""),
            event_line("exec_approval_request", "t2", now - 50, ",\"command\":\"cargo test\"")
        ),
    )
    .unwrap();

    let live_file = root.rollout("rollout-2026-11-28-live.jsonl");
    std::fs::write(
        &live_file,
        format!(
            "{}{}",
            meta_line("thread-live", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 40),
            event_line("task_started", "t3", now - 30, "")
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cold = engine.scan_codex_root(&root.0, now, true);
    assert!(cold.transitions.is_empty(), "冷启动不得产生任何通知");

    // Live: Running -> Blocked
    {
        let mut f = OpenOptions::new().append(true).open(&live_file).unwrap();
        f.write_all(
            event_line("request_user_input", "t3", now + 2, ",\"question\":\"确认继续吗？\"")
                .as_bytes(),
        )
        .unwrap();
    }
    let live1 = engine.scan_codex_root(&root.0, now + 2, false);
    assert_eq!(live1.transitions.len(), 1);
    assert_eq!(live1.transitions[0].from, SessionPhase::Running);
    assert_eq!(live1.transitions[0].to, SessionPhase::Blocked);
    assert_eq!(live1.transitions[0].notice.as_ref().unwrap().text.as_deref(), Some("确认继续吗？"));

    // Live: Blocked -> Completed
    {
        let mut f = OpenOptions::new().append(true).open(&live_file).unwrap();
        f.write_all(event_line("task_complete", "t3", now + 5, "").as_bytes())
            .unwrap();
    }
    let live2 = engine.scan_codex_root(&root.0, now + 5, false);
    assert_eq!(live2.transitions.len(), 1);
    assert_eq!(live2.transitions[0].from, SessionPhase::Blocked);
    assert_eq!(live2.transitions[0].to, SessionPhase::Completed);
}

#[test]
fn hook_overrides_rollout_for_same_turn_and_stale_running_downgrades_to_uncertain() {
    let root = TempRoot::new("hook-and-stale");
    let now = chrono::Utc::now().timestamp();
    let file = root.rollout("rollout-2026-11-28-hook.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}{}",
            meta_line("thread-hk", "D:/work/demo-app", "codex_work_desktop", "\"vscode\"", "user", now - 30),
            event_line("task_started", "turn-9", now - 20, "")
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };
    let _ = engine.scan_codex_root(&root.0, now, true);

    // Hook 报告同轮次等待审批 -> 权威切换为 Hook
    let tr = engine
        .apply_hook_event(
            SessionHookEvent {
                key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
                turn_id: Some("turn-9".into()),
                kind: SessionHookKind::ApprovalRequired,
                title: None,
                cwd: None,
                reason: Some("需要批准网络命令".into()),
                notice: None,
                timestamp_ts: now + 1,
            },
            false,
        )
        .expect("Running -> Blocked via Hook should emit transition");
    assert_eq!(tr.to, SessionPhase::Blocked);

    // 随后 Rollout 写入同一 turn-9 的普通 task_started/complete 不能覆盖 Hook 的权威状态
    {
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(event_line("task_started", "turn-9", now + 2, "").as_bytes())
            .unwrap();
    }
    let _ = engine.scan_codex_root(&root.0, now + 2, false);
    let snap = engine.snapshot(&cfg, now + 2, 1);
    assert_eq!(snap.sessions[0].phase, SessionPhase::Blocked);
    assert_eq!(snap.sessions[0].phase_source, PhaseSource::Hook);
    assert_eq!(
        snap.sessions[0].blocked_reason.as_deref(),
        Some("等待审批")
    );

    // 1. 超过 10 分钟无更新的 Running 会话降级为 Uncertain + is_stale_running = true
    let _ = engine.apply_hook_event(
        SessionHookEvent {
            key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
            turn_id: Some("turn-10".into()),
            kind: SessionHookKind::TurnStarted,
            title: None,
            cwd: None,
            reason: None,
            notice: None,
            timestamp_ts: now + 10,
        },
        false,
    );
    assert_eq!(
        engine.snapshot(&cfg, now + 10, 2).sessions[0].phase,
        SessionPhase::Running
    );
    assert!(engine.tick_stale(now + 10 + STALE_RUNNING_SECS + 1));
    let stale_snap = engine.snapshot(&cfg, now + 10 + STALE_RUNNING_SECS + 1, 3);
    assert_eq!(stale_snap.sessions[0].phase, SessionPhase::Uncertain);
    assert!(stale_snap.sessions[0].is_stale_running);
    assert_eq!(stale_snap.sessions[0].phase_display_label(), "上次运行，待确认");

    // 2. 缓存恢复时，上次保存的 Running 会话同样自动降级为 Uncertain + is_stale_running = true
    let _ = engine.apply_hook_event(
        SessionHookEvent {
            key: SessionKey::new(AgentProvider::Codex, "thread-hk"),
            turn_id: Some("turn-11".into()),
            kind: SessionHookKind::TurnStarted,
            title: None,
            cwd: None,
            reason: None,
            notice: None,
            timestamp_ts: now + 700,
        },
        false,
    );
    let exported = engine.export_cache();
    let mut restored = CodexSessionEngine::new();
    restored.restore_from_cache(exported);
    let restored_snap = restored.snapshot(&cfg, now + 705, 4);
    assert_eq!(restored_snap.sessions[0].phase, SessionPhase::Uncertain);
    assert!(restored_snap.sessions[0].is_stale_running);
    assert_eq!(
        restored_snap.sessions[0].phase_display_label(),
        "上次运行，待确认"
    );
}

#[test]
fn fifty_mib_rollout_cold_start_reads_bounded_bytes_and_live_append_reads_only_delta() {
    let root = TempRoot::new("50mib");
    let now = chrono::Utc::now().timestamp();
    let huge_file = root.rollout("rollout-2026-11-28-huge.jsonl");
    {
        let mut f = File::create(&huge_file).unwrap();
        // 首行模拟含 24 KiB base_instructions 的真实 Windows Codex session_meta
        let big_base = "I".repeat(24 * 1024);
        writeln!(
            f,
            "{{\"timestamp\":{},\"type\":\"session_meta\",\"payload\":{{\"id\":\"thread-huge\",\"cwd\":\"D:/work/demo-app\",\"originator\":\"codex_work_desktop\",\"source\":\"vscode\",\"thread_source\":\"user\",\"base_instructions\":\"{big_base}\"}}}}",
            now - 100
        )
        .unwrap();
        // 填充 > 50 MiB 中间工具输出行
        let pad = format!("{{\"type\":\"response_item\",\"blob\":\"{}\"}}\n", "B".repeat(65_000));
        for _ in 0..820 {
            f.write_all(pad.as_bytes()).unwrap();
        }
        f.write_all(event_line("task_started", "turn-big", now - 5, "").as_bytes())
            .unwrap();
    }
    let total_size = std::fs::metadata(&huge_file).unwrap().len();
    assert!(
        total_size > 50 * 1024 * 1024,
        "file size should exceed 50 MiB, got {total_size}"
    );

    let mut engine = CodexSessionEngine::new();
    let cfg = AiSessionsConfig {
        enabled: true,
        ..Default::default()
    };
    let t0 = std::time::Instant::now();
    let cold = engine.scan_codex_root(&root.0, now, true);
    let elapsed = t0.elapsed();

    assert!(
        cold.bytes_read <= COLD_TAIL_WINDOW_BYTES,
        "cold tail read must be bounded <= 1 MiB, got {}",
        cold.bytes_read
    );
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "50 MiB cold bootstrap should be fast, took {elapsed:?}"
    );
    let snap = engine.snapshot(&cfg, now, 1);
    assert_eq!(snap.sessions.len(), 1);
    assert_eq!(snap.sessions[0].key.thread_id, "thread-huge");
    assert_eq!(snap.sessions[0].phase, SessionPhase::Running);

    // 单行追加仅读取增量字节
    let append_line = event_line("task_complete", "turn-big", now + 2, "");
    {
        let mut f = OpenOptions::new().append(true).open(&huge_file).unwrap();
        f.write_all(append_line.as_bytes()).unwrap();
    }
    let live = engine.scan_codex_root(&root.0, now + 2, false);
    assert_eq!(live.bytes_read, append_line.len() as u64);
    assert_eq!(live.transitions.len(), 1);
    assert_eq!(live.transitions[0].to, SessionPhase::Completed);
}

#[test]
fn bounded_eviction_prunes_old_and_caps_sessions_and_index_entries() {
    let now = 1_800_000_000i64;
    let mut engine = CodexSessionEngine::new();

    // Add an old completed session (> 7 days) and an old Running session (must survive age pruning)
    let old_done_key = SessionKey::new(AgentProvider::Codex, "thread-old-done");
    let old_run_key = SessionKey::new(AgentProvider::Codex, "thread-old-run");
    let old_blk_key = SessionKey::new(AgentProvider::Codex, "thread-old-blk");
    engine.apply_hook_event(
        SessionHookEvent {
            key: old_done_key.clone(),
            turn_id: Some("t1".into()),
            kind: SessionHookKind::TurnComplete,
            title: None,
            cwd: None,
            reason: None,
            notice: None,
            timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
        },
        true,
    );
    engine.apply_hook_event(
        SessionHookEvent {
            key: old_run_key.clone(),
            turn_id: Some("t2".into()),
            kind: SessionHookKind::TurnStarted,
            title: None,
            cwd: None,
            reason: None,
            notice: None,
            timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
        },
        true,
    );
    engine.apply_hook_event(
        SessionHookEvent {
            key: old_blk_key.clone(),
            turn_id: Some("t3".into()),
            kind: SessionHookKind::ApprovalRequired,
            title: None,
            cwd: None,
            reason: Some("等待审批".into()),
            notice: None,
            timestamp_ts: now - ROLLOUT_LOOKBACK_SECS - 100,
        },
        true,
    );

    // Add 150 recent completed sessions
    for i in 0..150i64 {
        let key = SessionKey::new(AgentProvider::Codex, format!("thread-recent-{i:03}"));
        engine.apply_hook_event(
            SessionHookEvent {
                key,
                turn_id: Some("t".into()),
                kind: SessionHookKind::TurnComplete,
                title: None,
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now - 1000 + i,
            },
            true,
        );
    }

    // Seed 700 unrelated index entries
    for i in 0..700i64 {
        engine.index_entries.insert(
            format!("orphan-{i:04}"),
            PersistedIndexEntry {
                thread_name: format!("Orphan {i}"),
                updated_at_ts: now - 10_000 + i,
            },
        );
    }

    assert!(engine.prune_bounded(now));
    assert!(!engine.sessions.contains_key(&old_done_key));
    assert!(engine.sessions.contains_key(&old_run_key));
    assert!(engine.sessions.contains_key(&old_blk_key));
    assert_eq!(engine.sessions.len(), MAX_RETAINED_SESSIONS);
    assert!(engine.index_entries.len() <= MAX_RETAINED_SESSIONS + MAX_EXTRA_INDEX_ENTRIES);
    assert!(engine.index_entries.contains_key("orphan-0699"));
    assert!(!engine.index_entries.contains_key("orphan-0000"));
}

#[test]
fn live_activity_and_fresh_complete_recover_from_uncertain_without_missing_alerts() {
    let root = TempRoot::new("uncertain-complete");
    let now = chrono::Utc::now().timestamp();
    let file = root.rollout("rollout-2026-11-30-huge.jsonl");

    // 模拟超大日志文件冷启动后仅见到首行 session_meta（无 task_started），初始停留在 Uncertain
    std::fs::write(
        &file,
        meta_line(
            "thread-huge-live",
            "D:/work/pawkit",
            "codex_work_desktop",
            "\"vscode\"",
            "user",
            now - 120,
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let cold = engine.scan_codex_root(&root.0, now - 10, true);
    assert!(cold.transitions.is_empty());

    // 1. Live 模式下收到带 turn_id 的 item_completed，应从 Uncertain 提升为 Running
    {
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(event_line("item_completed", "turn-live-1", now - 5, "").as_bytes())
            .unwrap();
    }
    let act = engine.scan_codex_root(&root.0, now - 4, false);
    assert!(act.transitions.is_empty());
    let snap_run = engine.snapshot(&AiSessionsConfig { enabled: true, ..Default::default() }, now - 4, 1);
    assert_eq!(snap_run.sessions[0].phase, SessionPhase::Running);

    // 2. 收到 task_complete，必须正常触发完成提醒
    {
        let mut f = OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(event_line("task_complete", "turn-live-1", now, "").as_bytes())
            .unwrap();
    }
    let done = engine.scan_codex_root(&root.0, now + 1, false);
    assert_eq!(done.transitions.len(), 1);
    assert_eq!(done.transitions[0].to, SessionPhase::Completed);

    // 3. 即便直接从 Uncertain 收到新鲜 task_complete（例如超过 10 分钟静默降级后完成），也不得吞提醒
    let file2 = root.rollout("rollout-2026-11-30-direct.jsonl");
    std::fs::write(
        &file2,
        meta_line(
            "thread-direct-complete",
            "D:/work/pawkit",
            "codex_work_desktop",
            "\"vscode\"",
            "user",
            now - 900,
        ),
    )
    .unwrap();
    let _ = engine.scan_codex_root(&root.0, now + 2, true);
    {
        let mut f = OpenOptions::new().append(true).open(&file2).unwrap();
        f.write_all(event_line("task_complete", "turn-direct-9", now + 5, "").as_bytes())
            .unwrap();
    }
    let done2 = engine.scan_codex_root(&root.0, now + 6, false);
    assert_eq!(done2.transitions.len(), 1);
    assert_eq!(done2.transitions[0].key.thread_id, "thread-direct-complete");
    assert_eq!(done2.transitions[0].to, SessionPhase::Completed);
}

#[test]
fn sanitize_user_prompt_strips_codex_boilerplate_and_guardian_subagent_is_filtered() {
    let noisy = "<environment_context>\nOS: Windows\n</environment_context>\n\
        # AGENTS.md instructions for repo\nrule line 1\nrule line 2\n\n\
        <permissions instructions>allow</permissions instructions>\n\
        <skills_instructions>skills</skills_instructions>\n\
        ## My request for Codex:\n修复托盘焦点与主题切换";
    assert_eq!(sanitize_user_prompt(noisy), "修复托盘焦点与主题切换");

    let without_marker = "<environment_context>ctx</environment_context>\n\
        <permissions instructions>perm</permissions instructions>\n\
        新增多平台会话引擎单测";
    assert_eq!(sanitize_user_prompt(without_marker), "新增多平台会话引擎单测");

    let root = TempRoot::new("guardian-and-prompt");
    let now = chrono::Utc::now().timestamp();
    let guardian = root.rollout("rollout-2026-11-30-guardian.jsonl");
    std::fs::write(
        &guardian,
        format!(
            "{}{}",
            meta_line(
                "thread-guardian",
                "D:/work/pawkit",
                "codex_work_desktop",
                "{\"subagent\":{\"other\":\"guardian\"}}",
                "user",
                now - 20
            ),
            event_line("task_started", "tg1", now - 10, "")
        ),
    )
    .unwrap();

    let main = root.rollout("rollout-2026-11-30-prompt.jsonl");
    std::fs::write(
        &main,
        format!(
            "{}{}{{\"timestamp\":{},\"type\":\"event_msg\",\"payload\":{{\"type\":\"user_message\",\"message\":\"<environment_context>win</environment_context>\\n## My request for Codex:\\n梳理多平台会话监听\"}}}}\n",
            meta_line("thread-prompt", "D:/work/pawkit", "codex_work_desktop", "\"vscode\"", "user", now - 20),
            event_line("task_started", "tp1", now - 15, ""),
            now - 14
        ),
    )
    .unwrap();

    let mut engine = CodexSessionEngine::new();
    let _ = engine.scan_codex_root(&root.0, now, true);
    let snap = engine.snapshot(
        &AiSessionsConfig {
            enabled: true,
            ..Default::default()
        },
        now,
        1,
    );
    assert_eq!(snap.filtered_subagent_count, 1);
    assert_eq!(snap.sessions.len(), 1);
    assert_eq!(snap.sessions[0].title, "梳理多平台会话监听");
}

#[test]
fn turn2_wpn_toasts_windsurf_hooks_and_cursor_mismatched_turn_ids_always_emit_complete() {
    let now = 1_800_500_000i64;
    let mut engine = CodexSessionEngine::new();

    // 1. WPN Toast Turn 1 (Uncertain -> Completed) & Turn 2+ (Completed -> Completed) with distinct wpn turn_ids
    let kiro_wpn = SessionKey::new(AgentProvider::Kiro, "wpn-kiro-112233445566");
    let t1 = engine
        .apply_hook_event(
            SessionHookEvent {
                key: kiro_wpn.clone(),
                turn_id: Some("wpn-10-13400001".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("Agent Execution Complete".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now,
            },
            false,
        )
        .expect("Turn 1 WPN toast must emit Completed");
    assert_eq!(t1.to, SessionPhase::Completed);

    // Duplicate delivery of the exact same WPN toast key must be rejected
    assert!(engine
        .apply_hook_event(
            SessionHookEvent {
                key: kiro_wpn.clone(),
                turn_id: Some("wpn-10-13400001".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("Agent Execution Complete".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now + 1,
            },
            false,
        )
        .is_none());

    // Turn 2 WPN toast on the same synthetic thread_id with a new ToastKey must emit Completed!
    let t2 = engine
        .apply_hook_event(
            SessionHookEvent {
                key: kiro_wpn,
                turn_id: Some("wpn-11-13400099".into()),
                kind: SessionHookKind::TurnComplete,
                title: Some("Agent Execution Complete".into()),
                cwd: None,
                reason: None,
                notice: None,
                timestamp_ts: now + 1,
            },
            false,
        )
        .expect("Turn 2 WPN toast must emit Completed instead of being swallowed");
    assert_eq!(t2.to, SessionPhase::Completed);

    // 2. Windsurf completion-only post_cascade_response without turn_id: Turn 1 & Turn 2 (>2s later) both emit
    let ws_key = SessionKey::new(AgentProvider::Windsurf, "traj-9988");
    assert!(engine
        .apply_hook_event(
            SessionHookEvent {
                key: ws_key.clone(),
                turn_id: None,
                kind: SessionHookKind::TurnComplete,
                title: Some("Cascade Task".into()),
                cwd: Some("D:/work/pawkit".into()),
                reason: None,
                notice: None,
                timestamp_ts: now,
            },
            false,
        )
        .is_some());
    assert!(
        engine
            .apply_hook_event(
                SessionHookEvent {
                    key: ws_key.clone(),
                    turn_id: None,
                    kind: SessionHookKind::TurnComplete,
                    title: Some("Cascade Task".into()),
                    cwd: Some("D:/work/pawkit".into()),
                    reason: None,
                    notice: None,
                    timestamp_ts: now + 1,
                },
                false,
            )
            .is_none(),
        "within 2s without turn_id should suppress accidental duplicate hook"
    );
    assert!(
        engine
            .apply_hook_event(
                SessionHookEvent {
                    key: ws_key,
                    turn_id: None,
                    kind: SessionHookKind::TurnComplete,
                    title: Some("Cascade Task".into()),
                    cwd: Some("D:/work/pawkit".into()),
                    reason: None,
                    notice: None,
                    timestamp_ts: now + 5,
                },
                false,
            )
            .is_some(),
        "Turn 2 completion >2s later must emit fresh Completed transition"
    );

    // 3. Cursor beforeSubmitPrompt (gen-1) followed by stop (gen-2) must close both and emit Completed!
    let cur_key = SessionKey::new(AgentProvider::CursorAgent, "conv-cursor-1");
    let _ = engine.apply_hook_event(
        SessionHookEvent {
            key: cur_key.clone(),
            turn_id: Some("gen-1".into()),
            kind: SessionHookKind::TurnStarted,
            title: Some("修复状态机".into()),
            cwd: Some("D:/work/pawkit".into()),
            reason: None,
            notice: None,
            timestamp_ts: now + 10,
        },
        false,
    );
    let cur_done = engine
        .apply_hook_event(
            SessionHookEvent {
                key: cur_key.clone(),
                turn_id: Some("gen-2".into()),
                kind: SessionHookKind::TurnComplete,
                title: None,
                cwd: Some("D:/work/pawkit".into()),
                reason: None,
                notice: None,
                timestamp_ts: now + 15,
            },
            false,
        )
        .expect("Cursor stop with distinct generation_id must complete the turn");
    assert_eq!(cur_done.to, SessionPhase::Completed);
    let rec = engine.sessions.get(&cur_key).unwrap();
    assert_eq!(rec.session.phase, SessionPhase::Completed);
    assert_eq!(rec.session.active_turn_id, None);
    assert!(rec.closed_turn_set.contains("gen-1"));
    assert!(rec.closed_turn_set.contains("gen-2"));
}
