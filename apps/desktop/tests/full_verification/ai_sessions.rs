#[allow(unused_imports)]
use crate::common::*;

fn flatten_shapes<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
    match shape {
        egui::Shape::Vec(v) => {
            for item in v {
                flatten_shapes(item, out);
            }
        }
        other => out.push(other),
    }
}

#[test]
fn ai_sessions_v2_subagent_churn_concurrent_ab_and_zero_cold_start_spam() {
    use pawkit::assist::ai_sessions::{
        build_deep_link_uri, AgentProvider, AiSessionsConfig, CodexSessionEngine,
        SessionHookEvent, SessionHookKind, SessionKey, SessionOrigin, SessionPhase,
    };
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);
    let root = std::env::temp_dir().join(format!(
        "pawkit-fv-ai-sessions-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    let sess_dir = root.join("sessions").join("2026").join("11").join("29");
    fs::create_dir_all(&sess_dir).unwrap();

    let id_a = "01a1d5d9-4c21-7563-95d2-10d88c9fbfaa";
    let id_b = "01a1d5d9-4c21-7563-95d2-10d88c9fbfbb";
    let same_cwd = r"D:\work\shared-repo";
    let now_ts = chrono::Utc::now().timestamp();
    let long_instructions = "A".repeat(24 * 1024);

    // 1. 写入 session_index.jsonl（两个同目录并发桌面会话）
    let idx_path = root.join("session_index.jsonl");
    fs::write(
        &idx_path,
        format!(
            "{{\"id\":\"{id_a}\",\"thread_name\":\"会话验收 A\",\"updated_at\":\"2026-11-29T01:00:00Z\"}}\n\
             {{\"id\":\"{id_b}\",\"thread_name\":\"会话验收 B\",\"updated_at\":\"2026-11-29T01:00:05Z\"}}\n"
        ),
    )
    .unwrap();

    let path_a = sess_dir.join(format!("rollout-2026-11-29T00-10-00-{id_a}.jsonl"));
    let path_b = sess_dir.join(format!("rollout-2026-11-29T00-10-01-{id_b}.jsonl"));
    let write_user_rollout = |p: &std::path::Path, id: &str, turn_id: &str| {
        let content = format!(
            "{{\"timestamp\":\"2026-11-29T00:10:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":{cwd},\"originator\":\"codex_work_desktop\",\"source\":\"vscode\",\"thread_source\":\"user\",\"base_instructions\":{{\"text\":\"{long_instructions}\"}}}}}}\n\
             {{\"timestamp\":\"2026-11-29T00:10:02Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\",\"turn_id\":\"{turn_id}\"}}}}\n",
            cwd = serde_json::to_string(same_cwd).unwrap(),
        );
        fs::write(p, content).unwrap();
    };
    write_user_rollout(&path_a, id_a, "turn-a1");
    write_user_rollout(&path_b, id_b, "turn-b1");

    // 2. 模拟真实 Windows Codex 高频子代理噪声（80 个更新于主会话之后的 guardian_review / subagent 文件）
    for i in 0..80u32 {
        let sub_id = format!("01a22300-0000-7000-8000-{i:012x}");
        let sub_path = sess_dir.join(format!("rollout-2026-11-29T01-{:02}-{:02}-{sub_id}.jsonl", i / 60, i % 60));
        let tsrc = if i % 2 == 0 { "guardian_review" } else { "subagent" };
        let line = format!(
            "{{\"timestamp\":\"2026-11-29T01:20:00Z\",\"type\":\"session_meta\",\"payload\":{{\"id\":\"{sub_id}\",\"cwd\":{cwd},\"originator\":\"codex_work_desktop\",\"source\":{{\"subagent\":\"review\"}},\"thread_source\":\"{tsrc}\"}}}}\n\
             {{\"timestamp\":\"2026-11-29T01:20:01Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"turn_id\":\"sub-{i}\"}}}}\n",
            cwd = serde_json::to_string(same_cwd).unwrap(),
        );
        fs::write(&sub_path, line).unwrap();
    }

    let mut cfg = AiSessionsConfig::default();
    cfg.enabled = true;
    let mut engine = CodexSessionEngine::new();

    // 3. 冷启动扫描：两个主会话均不被 80 个子代理挤掉，且冷启动 0 弹窗跃迁
    let cold = engine.scan_codex_root(&root, now_ts, true);
    assert!(
        cold.transitions.is_empty(),
        "冷启动扫描严禁产生主动提醒跃迁"
    );
    let snap = engine.snapshot(&cfg, now_ts, 1);
    assert_eq!(snap.filtered_subagent_count, 80);
    assert_eq!(snap.sessions.len(), 2);
    assert!(snap.sessions.iter().all(|s| s.origin == SessionOrigin::Desktop));
    let sa = snap.sessions.iter().find(|s| s.key.thread_id == id_a).unwrap();
    let sb = snap.sessions.iter().find(|s| s.key.thread_id == id_b).unwrap();
    assert_eq!(sa.title, "会话验收 A");
    assert_eq!(sb.title, "会话验收 B");
    assert_eq!(
        build_deep_link_uri(&sa.key).as_deref(),
        Some("codex://threads/01a1d5d9-4c21-7563-95d2-10d88c9fbfaa")
    );
    assert_eq!(
        build_deep_link_uri(&sb.key).as_deref(),
        Some("codex://threads/01a1d5d9-4c21-7563-95d2-10d88c9fbfbb")
    );

    // 4. 实时跃迁：A 完成，B 保持 Running（先确保 A/B 为活态 Running）
    let mut f_a = OpenOptions::new().append(true).open(&path_a).unwrap();
    writeln!(
        f_a,
        "{{\"timestamp\":{now_ts},\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\",\"turn_id\":\"turn-a2\"}}}}"
    )
    .unwrap();
    f_a.flush().unwrap();
    let _ = engine.scan_codex_root(&root, now_ts + 1, false);

    writeln!(
        f_a,
        "{{\"timestamp\":{},\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_complete\",\"turn_id\":\"turn-a2\"}}}}",
        now_ts + 3
    )
    .unwrap();
    f_a.flush().unwrap();

    let live = engine.scan_codex_root(&root, now_ts + 4, false);
    assert_eq!(live.transitions.len(), 1);
    assert_eq!(live.transitions[0].key.thread_id, id_a);
    assert_eq!(live.transitions[0].to, SessionPhase::Completed);

    // 5. Hook > Rollout 权威合并：B 收到审批阻塞 Hook 立即进入 Blocked 并产出跃迁
    let hook_tr = engine.apply_hook_event(
        SessionHookEvent {
            key: SessionKey::new(AgentProvider::Codex, id_b),
            turn_id: Some("turn-b1".into()),
            kind: SessionHookKind::ApprovalRequired,
            title: None,
            cwd: None,
            reason: Some("等待命令审批".into()),
            timestamp_ts: now_ts + 5,
        },
        false,
    );
    assert!(hook_tr.is_some());
    assert_eq!(hook_tr.unwrap().to, SessionPhase::Blocked);

    let snap2 = engine.snapshot(&cfg, now_ts + 6, 2);
    assert_eq!(snap2.blocked_count, 1);
    assert_eq!(snap2.sessions[0].key.thread_id, id_b, "Blocked 应排在最前");
    assert_eq!(snap2.sessions[0].phase, SessionPhase::Blocked);
    assert_eq!(snap2.sessions[1].key.thread_id, id_a);
    assert_eq!(snap2.sessions[1].phase, SessionPhase::Completed);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn ai_sessions_v2_ui_independent_mode_14_tabs_178pt_height_and_jump_routing() {
    use chrono::TimeZone;
    use pawkit::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey, SessionOrigin,
        SessionPhase,
    };
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::install_fonts_and_theme;
    use std::sync::Arc;

    // 1. 架构零膨胀硬不变量
    assert_eq!(PawTab::ALL.len(), 14, "AI 会话合并入 AI 页签，严禁膨胀 Dock 数量");

    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 29, 10, 15, 0)
        .single()
        .unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let id_a = "01a1d5d9-4c21-7563-95d2-10d88c9f0001";
    let id_b = "01a1d5d9-4c21-7563-95d2-10d88c9f0002";
    let snap = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            AgentSession {
                key: SessionKey::new(AgentProvider::Codex, id_b),
                origin: SessionOrigin::Desktop,
                title: "会话验收 B".into(),
                cwd: Some(r"D:\work\demo".into()),
                project_name: "demo".into(),
                phase: SessionPhase::Running,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: Some("turn-b1".into()),
                started_at_ts: now.timestamp() - 120,
                updated_at_ts: now.timestamp() - 8,
                can_jump: true,
                is_stale_running: false,
            },
            AgentSession {
                key: SessionKey::new(AgentProvider::Codex, id_a),
                origin: SessionOrigin::Desktop,
                title: "会话验收 A".into(),
                cwd: Some(r"D:\work\demo".into()),
                project_name: "demo".into(),
                phase: SessionPhase::Completed,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: None,
                started_at_ts: now.timestamp() - 300,
                updated_at_ts: now.timestamp() - 20,
                can_jump: true,
                is_stale_running: false,
            },
        ],
        active_count: 1,
        blocked_count: 0,
        completed_recent_count: 1,
        filtered_subagent_count: 12,
        unknown_origin_count: 0,
        codex_root_present: true,
        claude_root_present: false,
        last_scan_ts: Some(now.timestamp()),
        last_error: None,
        generation: 1,
    });

    // 2. 独立运行承诺：关闭 ai_quota 与 notice_api_enabled，仅开启 ai_sessions，验证 100% & 150% DPI 均守住 178pt 统一高度
    for dpi in [100u32, 150u32] {
        let ctx = egui::Context::default();
        install_fonts_and_theme(&ctx);
        let mut settings = Settings::default();
        settings.stage_scale = 1.0;
        settings.desktop_skin = DesktopSkinPreset::WarmPorcelain;
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.paw_reduce_motion = true;
        settings.ai_quota.enabled = false;
        settings.notice_api_enabled = false;
        settings.ai_sessions.enabled = true;

        let mut panel = PawPanelState::default();
        panel.set_ai_sessions_snapshot(Some(snap.clone()));
        panel.set_ai_session_jump_feedback(id_b.into(), "协议未就绪".into());
        panel.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);

        let placement = resolve_top_paw_canvas(
            0.5,
            None,
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: dpi,
                primary: true,
            }],
        );
        let bounds = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(placement.win_w_pt, placement.win_h_pt),
        );

        let mut panel_rect = egui::Rect::NOTHING;
        let mut last_out = None;
        for _ in 0..4 {
            let mut input = egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(placement.monitor_ppp);
            last_out = Some(ctx.run(input, |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.016,
                        life_time: 1.0,
                    },
                );
                panel_rect = out.interactive_rects[0];
            }));
        }

        // interactive_rects[0] 在 178pt 面板外缘附加 ±2pt 命中保护区，因此 178pt 统一高度对应 <= 182pt
        assert!(
            (panel_rect.height() - 182.0).abs() <= 0.6,
            "dpi={dpi} AI 会话展开态必须严守 178pt 统一高度（含 ±2pt 命中区 = 182pt），实测 {:.2}pt",
            panel_rect.height()
        );
        let full_out = last_out.unwrap();
        let mut flat = Vec::new();
        for cs in &full_out.shapes {
            flatten_shapes(&cs.shape, &mut flat);
        }
        let texts: Vec<String> = flat
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|t| t == "会话") && texts.iter().any(|t| t == "额度"),
            "dpi={dpi} 顶栏应渲染 会话 | 额度 分段切换，实际文案: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("会话验收 B")),
            "dpi={dpi} 关闭 ai_quota 时应自动落「会话」并展示会话 B"
        );
        assert!(
            texts.iter().any(|t| t == "重试") && texts.iter().any(|t| t == "复制 ID"),
            "dpi={dpi} 回跳失败后行内应提供「重试」与「复制 ID」恢复动作"
        );

        // 3. 验证点按行内「回到会话」能发出对应线程的 OpenAiSession 指令
        let jump_pos = flat.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "回到会话" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        });
        let pt = jump_pos.expect("应绘制至少一枚「回到会话」按钮");
        let mut emitted = Vec::new();
        for pressed in [true, false] {
            let mut input = egui::RawInput {
                screen_rect: Some(bounds),
                events: vec![
                    egui::Event::PointerMoved(pt),
                    egui::Event::PointerButton {
                        pos: pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(placement.monitor_ppp);
            let _ = ctx.run(input, |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement,
                        cursor_in_window: Some(pt),
                        pointer_pressed: pressed,
                        pointer_down: pressed,
                        dt_anim: 0.016,
                        life_time: 1.0,
                    },
                );
                emitted.extend(out.commands);
            });
        }
        assert!(
            emitted.iter().any(|c| matches!(
                c,
                StageCommand::OpenAiSession { provider, thread_id }
                    if provider == "codex" && (thread_id == id_b || thread_id == id_a)
            )),
            "dpi={dpi} 点击「回到会话」应发出 OpenAiSession 指令: {emitted:?}"
        );
    }
}

#[test]
fn ai_sessions_v2_security_allowlist_and_msix_foreground_suppression() {
    use pawkit::shell::ai_session_jump::{
        build_allowed_session_uri, is_codex_desktop_process_path, validate_session_thread_id,
    };

    assert!(validate_session_thread_id("01a1d5d9-4c21-7563-95d2-10d88c9fbf63"));
    assert_eq!(
        build_allowed_session_uri("codex", "01a1d5d9-4c21-7563-95d2-10d88c9fbf63").as_deref(),
        Some("codex://threads/01a1d5d9-4c21-7563-95d2-10d88c9fbf63")
    );
    for bad in [
        "",
        "new",
        "NEW",
        "../escape",
        "a/b",
        r"a\b",
        "a?x=1",
        "a#frag",
        "codex://threads/01a1d5d9",
        "abc\ndef",
        "bad id",
    ] {
        assert!(!validate_session_thread_id(bad), "必须拒绝非法 ID: {bad:?}");
        assert!(
            build_allowed_session_uri("codex", bad).is_none(),
            "必须拒绝构造非法 URI: {bad:?}"
        );
    }
    assert!(build_allowed_session_uri("unknown", "01a1d5d9").is_none());

    // 真实 Windows MSIX OpenAI.Codex 客户端进程识别
    assert!(is_codex_desktop_process_path(
        r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1120.6357.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe"
    ));
    assert!(is_codex_desktop_process_path(r"C:\Users\dev\Codex.exe"));
    assert!(!is_codex_desktop_process_path(r"C:\Program Files\Google\Chrome\chrome.exe"));
    assert!(!is_codex_desktop_process_path(r"C:\Program Files\Pawkit\pawkit.exe"));
}
