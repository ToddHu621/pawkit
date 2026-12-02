use super::cline::CLINE_UI_TAIL_BYTES;
use super::*;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

struct TempExtra(PathBuf);
impl TempExtra {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-extra-agents-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempExtra {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parse_last_json_array_object_handles_truncated_prefix_nested_braces_and_escapes() {
    let truncated = br#"broken prefix "text":"ignored"}, {"ts":100,"type":"ask","ask":"command","text":"run \"echo {hi}\""}]"#;
    let obj = parse_last_json_array_object(truncated).expect("must parse last object");
    assert_eq!(obj["type"], "ask");
    assert_eq!(obj["ask"], "command");
    assert_eq!(obj["text"], "run \"echo {hi}\"");
}

#[cfg(windows)]
#[test]
fn opencode_and_cline_sqlite_engines_track_transitions() {
    use crate::sqlite_ro::{create_test_db, exec_test_sql};

    let dir = TempExtra::new("sqlite");
    let now = chrono::Utc::now().timestamp();

    // OpenCode (`opencode-.db` 命名验证)
    let oc_dir = dir.0.join("opencode");
    let oc_db = oc_dir.join("opencode-.db");
    create_test_db(
        &oc_db,
        &format!(
            "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
             INSERT INTO session VALUES ('oc-root-1', NULL, '实现 OpenCode 监控', 'D:/work/pawkit', {}, {}, NULL);
             INSERT INTO session VALUES ('oc-sub-1', 'oc-root-1', '子任务', 'D:/work/pawkit', {}, {}, NULL);
             INSERT INTO message VALUES ('m1', 'oc-root-1', {}, '{{\"role\":\"user\"}}');",
            now - 20,
            now - 10,
            now - 15,
            now - 9,
            now - 10
        ),
    )
    .unwrap();

    // Cline CLI SQLite
    let cline_db = dir.0.join("cline").join("sessions.db");
    create_test_db(
        &cline_db,
        &format!(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, cwd TEXT, status TEXT, is_subagent INTEGER, created_at INTEGER, updated_at INTEGER);
             INSERT INTO sessions VALUES ('cl-1', 'Cline 任务', 'D:/work/pawkit', 'running', 0, {}, {});
             INSERT INTO sessions VALUES ('cl-sub', 'Cline 子代理', 'D:/work/pawkit', 'running', 1, {}, {});",
            now - 10,
            now - 8,
            now - 9,
            now - 7
        ),
    )
    .unwrap();

    let roots = ExtraAgentsRoots {
        opencode_dir: Some(oc_dir),
        cline_cli_db: Some(cline_db.clone()),
        ..Default::default()
    };

    let mut engine = ExtraAgentsEngine::new();
    let cold = engine.scan(&roots, now, true);
    assert!(cold.transitions.is_empty());
    assert_eq!(engine.sessions_vec().len(), 2);
    assert!(engine.detected_providers().contains(&AgentProvider::OpenCode));
    assert!(engine.detected_providers().contains(&AgentProvider::Cline));

    // OpenCode 完成 + Cline 等待输入
    exec_test_sql(
        &oc_db,
        &format!(
            "INSERT INTO message VALUES ('m2', 'oc-root-1', {}, '{{\"role\":\"assistant\",\"finish\":\"stop\",\"time\":{{\"completed\":{}}}}}');
             UPDATE session SET time_updated = {} WHERE id = 'oc-root-1';",
            now + 5,
            now + 5,
            now + 5
        ),
    )
    .unwrap();
    exec_test_sql(
        &cline_db,
        &format!(
            "UPDATE sessions SET status = 'waiting_for_input', updated_at = {} WHERE id = 'cl-1';",
            now + 5
        ),
    )
    .unwrap();

    let live = engine.scan(&roots, now + 5, false);
    assert_eq!(live.transitions.len(), 2);
    assert!(live
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::OpenCode && t.to == SessionPhase::Completed));
    assert!(live
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::Cline && t.to == SessionPhase::Blocked));
}

#[test]
fn cline_ide_workbuddy_cursor_gemini_and_windsurf_pb_quiescence_work() {
    let dir = TempExtra::new("files");
    let now = chrono::Utc::now().timestamp();

    // 1. Cline IDE ui_messages.json
    let cline_tasks = dir.0.join("cline-ide").join("tasks");
    let task_dir = cline_tasks.join("1732900001");
    std::fs::create_dir_all(&task_dir).unwrap();
    let ui_file = task_dir.join("ui_messages.json");
    std::fs::write(
        &ui_file,
        format!(
            r#"[{{"ts":{},"type":"say","say":"text","text":"优化构建脚本"}},{{"ts":{},"type":"say","say":"api_req_started","partial":true}}]"#,
            now - 10,
            now - 5
        ),
    )
    .unwrap();

    // 2. WorkBuddy JSONL
    let wb_root = dir.0.join(".workbuddy");
    let wb_file = wb_root.join("projects").join("demo").join("wb-001.jsonl");
    std::fs::create_dir_all(wb_file.parent().unwrap()).unwrap();
    std::fs::write(
        &wb_file,
        format!(
            "{{\"type\":\"user\",\"cwd\":\"D:/work/pawkit\",\"timestamp\":{},\"content\":\"修复托盘闪烁\"}}\n",
            now - 10
        ),
    )
    .unwrap();

    // 3. Cursor Agent Transcript
    let cursor_home = dir.0.join(".cursor");
    let cur_file = cursor_home
        .join("projects")
        .join("pawkit")
        .join("agent-transcripts")
        .join("cur-001.jsonl");
    std::fs::create_dir_all(cur_file.parent().unwrap()).unwrap();
    std::fs::write(
        &cur_file,
        format!(
            "{{\"role\":\"user\",\"timestamp\":{},\"content\":\"prefix <user_query>梳理主题配色方案</user_query> suffix\"}}\n",
            now - 10
        ),
    )
    .unwrap();

    // 4. Gemini CLI (含重复后缀文件，仅保留最新一份)
    let gemini_tmp = dir.0.join(".gemini").join("tmp");
    let chats = gemini_tmp.join("projhash").join("chats");
    std::fs::create_dir_all(&chats).unwrap();
    let gem_old = chats.join("session-2026-11-30T09-00-abcd1234.json");
    let gem_new = chats.join("session-2026-11-30T10-00-abcd1234.json");
    std::fs::write(
        &gem_old,
        r#"{"sessionId":"gem-dup-1","messages":[{"type":"user","content":"旧对话"}]}"#,
    )
    .unwrap();
    std::fs::write(
        &gem_new,
        format!(
            r#"{{"sessionId":"gem-dup-1","lastUpdated":{},"messages":[{{"type":"user","content":"总结提交历史"}}]}}"#,
            now - 5
        ),
    )
    .unwrap();

    // 5. Windsurf `.pb` 静默基线 + 活跃生长 -> 12s 静默完成
    let ws_cascade = dir.0.join("windsurf").join("cascade");
    std::fs::create_dir_all(&ws_cascade).unwrap();
    let pb_file = ws_cascade.join("cascade-hist.pb");
    std::fs::write(&pb_file, b"initial-history-bytes").unwrap();

    let roots = ExtraAgentsRoots {
        cline_ide_task_roots: vec![cline_tasks],
        workbuddy_roots: vec![wb_root],
        cursor_home_dir: Some(cursor_home),
        gemini_tmp_dir: Some(gemini_tmp),
        windsurf_cascade_dir: Some(ws_cascade),
        ..Default::default()
    };

    let mut engine = ExtraAgentsEngine::new();
    let cold = engine.scan(&roots, now, true);
    assert!(cold.transitions.is_empty(), "cold start must stay silent");
    // 历史 .pb 在冷启动时绝不能触发 Running
    assert!(engine
        .sessions_vec()
        .iter()
        .all(|s| s.key.provider != AgentProvider::Windsurf));
    // Cursor 标题从 <user_query> 准确提取
    let cur = engine
        .sessions_vec()
        .into_iter()
        .find(|s| s.key.provider == AgentProvider::CursorAgent)
        .unwrap();
    assert_eq!(cur.title, "梳理主题配色方案");
    assert_eq!(cur.phase, SessionPhase::Running);
    // Gemini 去重后仅 1 条会话
    assert_eq!(
        engine
            .sessions_vec()
            .iter()
            .filter(|s| s.key.provider == AgentProvider::GeminiCli)
            .count(),
        1
    );

    // Live 更新：Cline IDE -> ask followup (Blocked)，WorkBuddy -> assistant 完成，Cursor -> assistant 完成，Windsurf .pb 生长
    std::fs::write(
        &ui_file,
        format!(
            r#"[{{"ts":{},"type":"say","say":"text","text":"优化构建脚本"}},{{"ts":{},"type":"ask","ask":"followup","text":"需要保留旧配置吗？"}}]"#,
            now - 10,
            now + 2
        ),
    )
    .unwrap();
    {
        let mut f = OpenOptions::new().append(true).open(&wb_file).unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"timestamp\":{},\"stop_reason\":\"end_turn\",\"content\":\"已完成修复\"}}",
            now + 2
        )
        .unwrap();
    }
    {
        let mut f = OpenOptions::new().append(true).open(&cur_file).unwrap();
        writeln!(
            f,
            "{{\"role\":\"assistant\",\"timestamp\":{},\"content\":\"配色方案已输出\"}}",
            now + 2
        )
        .unwrap();
    }
    {
        let mut f = OpenOptions::new().append(true).open(&pb_file).unwrap();
        f.write_all(b"-more-streaming-protobuf-bytes").unwrap();
    }

    let live1 = engine.scan(&roots, now + 2, false);
    assert!(live1
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::Cline && t.to == SessionPhase::Blocked));
    assert!(live1
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::WorkBuddy && t.to == SessionPhase::Completed));
    assert!(live1
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::CursorAgent && t.to == SessionPhase::Completed));
    assert!(engine.has_pending_quiescence());
    assert!(engine
        .sessions_vec()
        .iter()
        .any(|s| s.key.provider == AgentProvider::Windsurf && s.phase == SessionPhase::Running));

    // 12 秒静默后 Windsurf `.pb` 跃迁为 Completed
    let live2 = engine.scan(&roots, now + 15, false);
    assert_eq!(live2.transitions.len(), 1);
    assert_eq!(live2.transitions[0].key.provider, AgentProvider::Windsurf);
    assert_eq!(live2.transitions[0].to, SessionPhase::Completed);
    assert!(!engine.has_pending_quiescence());
}

#[test]
fn cline_large_ui_messages_tail_and_workbuddy_unmatched_calls_and_auth_check() {
    let dir = TempExtra::new("edge-cases");
    let now = chrono::Utc::now().timestamp();

    // 1. > 40 KiB 的 Cline ui_messages.json，验证仅读取末尾 32 KiB 仍可准确识别 completion_result 与 resume_task
    let tasks_dir = dir.0.join("roo-cline").join("tasks");
    let task_done = tasks_dir.join("1732900100");
    std::fs::create_dir_all(&task_done).unwrap();
    let big_ui = task_done.join("ui_messages.json");
    {
        let mut body = String::from("[");
        let pad = "X".repeat(2000);
        for i in 0..22 {
            body.push_str(&format!(
                r#"{{"ts":{},"type":"say","say":"text","text":"step-{i}-{pad}"}},"#,
                now - 100 + i
            ));
        }
        body.push_str(&format!(
            r#"{{"ts":{},"type":"ask","ask":"completion_result","text":"all done"}}]"#,
            now - 1
        ));
        std::fs::write(&big_ui, &body).unwrap();
    }
    assert!(std::fs::metadata(&big_ui).unwrap().len() > CLINE_UI_TAIL_BYTES);

    // 2. WorkBuddy auth 文件检测（登出态不误判，登录态正常识别）+ 未配对 function_call 保持 Running
    let auth_file = dir.0.join("workbuddy-desktop-ai.info");
    std::fs::write(&auth_file, r#"{"isLoggedIn":false,"loggedOut":true}"#).unwrap();
    assert!(!workbuddy_auth_is_active(&auth_file));
    std::fs::write(&auth_file, r#"{"isLoggedIn":true,"account":"dev"}"#).unwrap();
    assert!(workbuddy_auth_is_active(&auth_file));

    let wb_root = dir.0.join(".codebuddy");
    let wb_file = wb_root.join("projects").join("p1").join("wb-call.jsonl");
    std::fs::create_dir_all(wb_file.parent().unwrap()).unwrap();
    std::fs::write(
        &wb_file,
        format!(
            "{{\"type\":\"user\",\"timestamp\":{},\"content\":\"运行单测\"}}\n\
             {{\"type\":\"function_call\",\"call_id\":\"c1\",\"timestamp\":{}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{},\"content\":\"正在执行\"}}\n",
            now - 10,
            now - 9,
            now - 8
        ),
    )
    .unwrap();

    let roots = ExtraAgentsRoots {
        cline_ide_task_roots: vec![tasks_dir],
        workbuddy_auth_file: Some(auth_file),
        workbuddy_roots: vec![wb_root],
        ..Default::default()
    };

    let mut engine = ExtraAgentsEngine::new();
    let cold = engine.scan(&roots, now, true);
    assert!(cold.bytes_read <= CLINE_UI_TAIL_BYTES + 1024);
    assert!(cold.transitions.is_empty());

    let cline_sess = engine
        .sessions_vec()
        .into_iter()
        .find(|s| s.key.provider == AgentProvider::Cline)
        .unwrap();
    assert_eq!(cline_sess.phase, SessionPhase::Completed);

    // WorkBuddy 因 call_id=c1 尚未收到 function_call_output，必须保持 Running
    let wb_sess = engine
        .sessions_vec()
        .into_iter()
        .find(|s| s.key.provider == AgentProvider::WorkBuddy)
        .unwrap();
    assert_eq!(wb_sess.phase, SessionPhase::Running);

    // 补齐 function_call_output 与最终 assistant 后才转为 Completed
    {
        let mut f = OpenOptions::new().append(true).open(&wb_file).unwrap();
        writeln!(
            f,
            "{{\"type\":\"function_call_output\",\"call_id\":\"c1\",\"timestamp\":{}}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{},\"stop_reason\":\"end_turn\",\"content\":\"全部通过\"}}",
            now + 2,
            now + 3
        )
        .unwrap();
    }
    let live = engine.scan(&roots, now + 3, false);
    assert_eq!(live.transitions.len(), 1);
    assert_eq!(live.transitions[0].key.provider, AgentProvider::WorkBuddy);
    assert_eq!(live.transitions[0].to, SessionPhase::Completed);
}

#[cfg(windows)]
#[test]
fn opencode_frozen_session_time_and_cline_missing_timestamp_col_and_dynamic_tasks_work() {
    use crate::sqlite_ro::{create_test_db, exec_test_sql};

    let dir = TempExtra::new("opencode-cline-realhost");
    let now_real = chrono::Utc::now().timestamp();
    let t0 = now_real - (STALE_RUNNING_SECS + 180);

    // 1. OpenCode: session.time_updated stays frozen at t0 while message.time_updated & $.time.completed advance after >10m tick_stale!
    let oc_dir = dir.0.join("opencode");
    let oc_db = oc_dir.join("opencode.db");
    create_test_db(
        &oc_db,
        &format!(
            "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, title TEXT, directory TEXT, time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
             INSERT INTO session VALUES ('oc-frozen-1', NULL, '长耗时构建任务', 'D:/work/pawkit', {}, {}, NULL);
             INSERT INTO message VALUES ('m1', 'oc-frozen-1', {}, {}, '{{\"role\":\"user\"}}');",
            t0 - 30,
            t0 - 20,
            t0 - 20,
            t0 - 20
        ),
    )
    .unwrap();

    // 2. Cline CLI SQLite WITHOUT any updated_at / created_at columns (must NOT fail with `ORDER BY 0 DESC`!)
    let cline_db = dir.0.join("cline").join("sessions.db");
    create_test_db(
        &cline_db,
        "CREATE TABLE sessions (task_id TEXT PRIMARY KEY, prompt TEXT, workspace_path TEXT, state TEXT);
         INSERT INTO sessions VALUES ('cl-no-ts-1', '修复 SQL ORDER BY', 'D:/work/pawkit', 'running');",
    )
    .unwrap();

    // 3. Cline IDE `<globalStorage>/<ext_id>` exists at start, while `tasks\` is created AFTER Pawkit starts!
    let appdata_mock = dir.0.join("appdata");
    let ext_dir = appdata_mock
        .join("Code")
        .join("User")
        .join("globalStorage")
        .join("saoudrizwan.claude-dev");
    std::fs::create_dir_all(&ext_dir).unwrap();

    let roots = ExtraAgentsRoots {
        opencode_dir: Some(oc_dir),
        cline_cli_db: Some(cline_db),
        cline_appdata_dir: Some(appdata_mock),
        ..Default::default()
    };
    // Parent `<globalStorage>/<ext_id>` must be included in watch_dirs() before `tasks\` exists
    assert!(roots.watch_dirs().contains(&ext_dir));

    let mut engine = ExtraAgentsEngine::new();
    let cold = engine.scan(&roots, t0, true);
    assert!(cold.transitions.is_empty());

    let cline_cli_sess = engine
        .sessions_vec()
        .into_iter()
        .find(|s| s.key.provider == AgentProvider::Cline && s.key.thread_id == "cl-no-ts-1")
        .expect("Cline CLI table without timestamp columns must parse via ORDER BY rowid DESC");
    assert_eq!(cline_cli_sess.phase, SessionPhase::Running);

    // Advance >10m so OpenCode Running session downgrades to Uncertain via tick_stale
    let t_stale = t0 + STALE_RUNNING_SECS + 120;
    assert!(engine.tick_stale(t_stale));
    assert_eq!(
        engine
            .sessions_vec()
            .into_iter()
            .find(|s| s.key.provider == AgentProvider::OpenCode)
            .unwrap()
            .phase,
        SessionPhase::Uncertain
    );

    // Assistant finishes WITHOUT updating session.time_updated (only message.time_updated & $.time.completed advance),
    // AND Cline IDE creates `tasks/179999/ui_messages.json` dynamically!
    let t_done = now_real;
    exec_test_sql(
        &oc_db,
        &format!(
            "INSERT INTO message VALUES ('m2', 'oc-frozen-1', {}, {}, '{{\"role\":\"assistant\",\"finish\":\"stop\",\"time\":{{\"completed\":{}}}}}');",
            t0 - 10,
            t_done - 2,
            t_done - 1
        ),
    )
    .unwrap();

    let dyn_task_dir = ext_dir.join("tasks").join("179999");
    std::fs::create_dir_all(&dyn_task_dir).unwrap();
    std::fs::write(
        dyn_task_dir.join("ui_messages.json"),
        format!(
            r#"[{{"ts":{},"type":"ask","ask":"command","text":"cargo test"}}]"#,
            t_done
        ),
    )
    .unwrap();
    assert!(roots.watch_dirs().contains(&ext_dir.join("tasks")));

    let live = engine.scan(&roots, t_done, false);
    assert!(live
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::OpenCode
            && t.to == SessionPhase::Completed
            && t.timestamp_ts >= t_done));
    assert!(live
        .transitions
        .iter()
        .any(|t| t.key.provider == AgentProvider::Cline && t.to == SessionPhase::Blocked));
}

#[test]
fn workbuddy_ask_user_continues_processing_subsequent_lines_and_respects_logged_out_sibling() {
    let dir = TempExtra::new("wb-ask-and-logout");
    let now = chrono::Utc::now().timestamp();

    // 1. Sibling `.info.logged-out` must mark auth inactive even if `.info` says isLoggedIn=true
    let wb_ext_auth = dir
        .0
        .join("WorkBuddyExtension")
        .join("Data")
        .join("Public")
        .join("auth")
        .join("workbuddy-desktop-ai.info");
    std::fs::create_dir_all(wb_ext_auth.parent().unwrap()).unwrap();
    std::fs::write(&wb_ext_auth, r#"{"isLoggedIn":true,"account":"dev"}"#).unwrap();
    assert!(workbuddy_auth_is_active(&wb_ext_auth));

    let logged_out_sibling = wb_ext_auth.with_extension("info.logged-out");
    std::fs::write(&logged_out_sibling, b"1").unwrap();
    assert!(
        !workbuddy_auth_is_active(&wb_ext_auth),
        "sibling .info.logged-out must invalidate WorkBuddy auth"
    );
    std::fs::remove_file(&logged_out_sibling).unwrap();
    assert!(workbuddy_auth_is_active(&wb_ext_auth));

    // 2. `.workbuddy-ai` JSONL with AskUserQuestion followed by tool_result + assistant completion must NOT freeze in Blocked!
    let wbai_root = dir.0.join(".workbuddy-ai");
    let wb_file = wbai_root.join("projects").join("demo").join("wb-ask.jsonl");
    std::fs::create_dir_all(wb_file.parent().unwrap()).unwrap();
    std::fs::write(
        &wb_file,
        format!(
            "{{\"type\":\"user\",\"timestamp\":{},\"content\":\"部署前检查\"}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{},\"content\":[{{\"type\":\"tool_use\",\"id\":\"ask-1\",\"name\":\"AskUserQuestion\",\"input\":{{\"question\":\"确认发布到测试环境？\"}}}}]}}\n\
             {{\"type\":\"tool_result\",\"tool_use_id\":\"ask-1\",\"timestamp\":{},\"content\":\"确认\"}}\n\
             {{\"type\":\"assistant\",\"timestamp\":{},\"stop_reason\":\"end_turn\",\"content\":[{{\"type\":\"text\",\"text\":\"已完成部署检查\"}}]}}\n",
            now - 20,
            now - 15,
            now - 10,
            now - 5
        ),
    )
    .unwrap();

    let roots = ExtraAgentsRoots {
        workbuddy_auth_files: vec![wb_ext_auth],
        workbuddy_roots: vec![wbai_root],
        ..Default::default()
    };
    let mut engine = ExtraAgentsEngine::new();
    let cold = engine.scan(&roots, now, true);
    assert!(cold.transitions.is_empty());
    let sess = engine
        .sessions_vec()
        .into_iter()
        .find(|s| s.key.provider == AgentProvider::WorkBuddy)
        .expect("must detect .workbuddy-ai session");
    assert_eq!(
        sess.phase,
        SessionPhase::Completed,
        "must process lines after AskUserQuestion and reach Completed instead of freezing in Blocked"
    );
}
