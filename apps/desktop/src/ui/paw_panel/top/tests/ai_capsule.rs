use super::*;

#[test]
fn ai_sessions_capsule_badge_is_zero_width_when_disabled_and_opens_sessions_on_click() {
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
        SessionOrigin, SessionPhase,
    };
    use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
    use chrono::TimeZone;
    use std::sync::Arc;

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local
        .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
        .earliest()
        .expect("valid local datetime");
    let ts = now.timestamp();
    let monitors = [MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let blocked_snap = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![AgentSession {
            key: SessionKey::new(AgentProvider::Codex, "thread-cap-1"),
            origin: SessionOrigin::Desktop,
            title: "等待审批任务".to_owned(),
            cwd: Some(r"D:\work\pawkit".to_owned()),
            project_name: "pawkit".to_owned(),
            phase: SessionPhase::Blocked,
            phase_source: PhaseSource::Rollout,
            blocked_reason: Some("等待命令审批".to_owned()),
            active_turn_id: None,
            started_at_ts: ts - 60,
            updated_at_ts: ts - 5,
            can_jump: true,
            is_stale_running: false,
        }],
        active_count: 0,
        blocked_count: 1,
        completed_recent_count: 0,
        filtered_subagent_count: 0,
        unknown_origin_count: 0,
        codex_root_present: true,
        claude_root_present: false,
        any_root_present: true,
        detected_providers: vec![AgentProvider::Codex],
        last_scan_ts: Some(ts),
        last_error: None,
        generation: 1,
        ..Default::default()
    });
    let idle_snap = Arc::new(AgentSessionSnapshot {
        enabled: true,
        codex_root_present: true,
        ..Default::default()
    });

    let run_step = |panel: &mut PawPanelState,
                    settings: &Settings,
                    daily: &mut DailyState,
                    cursor: Option<Pos2>,
                    pressed: Option<bool>,
                    t: f64| {
        let placement = resolve_top_paw_canvas_adaptive(
            0.5,
            Some(0),
            &monitors,
            false,
            panel.desired_top_capsule_width_pt(),
        );
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(placement.win_w_pt, placement.win_h_pt),
        );
        let mut events = Vec::new();
        if let Some(pos) = cursor {
            events.push(egui::Event::PointerMoved(pos));
            if let Some(is_down) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: is_down,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                time: Some(t),
                ..Default::default()
            },
            |ctx| {
                paw_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings,
                        daily,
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
                        cursor_in_window: cursor,
                        pointer_pressed: pressed == Some(true),
                        pointer_down: pressed == Some(true),
                        dt_anim: 1.0 / 60.0,
                        life_time: t as f32,
                    },
                );
            },
        );
        (full, paw_out, panel.top_last_paw_rect.expect("capsule rect"))
    };

    let mut settings = Settings {
        paw_anchor_mode: crate::config::PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };

    // 1. Disabled by default -> 0.0pt width contribution even with active snapshot
    let _ = run_step(&mut panel, &settings, &mut daily, None, None, 0.02);
    let (_, _, base_rect) = run_step(&mut panel, &settings, &mut daily, None, None, 0.05);
    let base_w = panel.desired_top_capsule_width_pt();

    panel.set_ai_sessions_snapshot(Some(Arc::clone(&blocked_snap)));
    let (full_disabled, _, disabled_rect) =
        run_step(&mut panel, &settings, &mut daily, None, None, 0.10);
    assert!(
        (panel.desired_top_capsule_width_pt() - base_w).abs() < 0.01
            && (disabled_rect.width() - base_rect.width()).abs() < 0.01,
        "关闭 ai-sessions 时顶部胶囊宽度贡献必须为 0.0pt: base={base_w:.2}, got={:.2}",
        panel.desired_top_capsule_width_pt()
    );
    let mut disabled_texts = Vec::new();
    for cs in &full_disabled.shapes {
        collect_texts(&cs.shape, &mut disabled_texts);
    }
    assert!(
        !disabled_texts.iter().any(|(t, _)| t.contains("待操作")),
        "关闭 ai-sessions 时不得绘制会话胶囊徽章"
    );

    // 2. Enabled but idle -> 0.0pt width contribution
    settings.ai_sessions.enabled = true;
    panel.set_ai_sessions_snapshot(Some(idle_snap));
    let (_, _, idle_rect) = run_step(&mut panel, &settings, &mut daily, None, None, 0.15);
    assert!(
        (panel.desired_top_capsule_width_pt() - base_w).abs() < 0.01
            && (idle_rect.width() - base_rect.width()).abs() < 0.01,
        "无活跃会话时顶部胶囊宽度贡献必须为 0.0pt"
    );

    // 3. Enabled with blocked session -> renders compact brand orb (no bulky text) and clicking opens AI -> Sessions
    panel.set_ai_sessions_snapshot(Some(Arc::clone(&blocked_snap)));
    let _ = run_step(&mut panel, &settings, &mut daily, None, None, 0.20);
    let (full_blocked, _, blocked_rect) =
        run_step(&mut panel, &settings, &mut daily, None, None, 0.25);
    assert!(
        blocked_rect.width() > base_rect.width() + 24.0
            && blocked_rect.width() < base_rect.width() + 52.0,
        "未开额度环时单品牌药丸微标应紧凑增宽胶囊: base={:.1}, blocked={:.1}",
        base_rect.width(),
        blocked_rect.width()
    );
    let mut blocked_texts = Vec::new();
    for cs in &full_blocked.shapes {
        collect_texts(&cs.shape, &mut blocked_texts);
    }
    assert!(
        !blocked_texts.iter().any(|(t, _)| t == "待操作" || t == "AI 运行"),
        "胶囊应改用极简品牌药丸微标，不再渲染宽文字徽章: {:?}",
        blocked_texts
    );
    let layout = resolve_ai_session_capsule_layout(
        &settings,
        panel.ai_sessions_snapshot.as_deref(),
        Some(&panel.ai_session_completed_acked),
        &[],
        ts,
    );
    assert!(layout.merged_on_quota.is_empty());
    let strip = layout.standalone.expect("blocked standalone strip");
    assert_eq!(strip.orbs.len(), 1);
    assert_eq!(strip.orbs[0].provider, AgentProvider::Codex);
    assert_eq!(strip.orbs[0].kind, AiProviderOrbKind::Blocked);

    // Click right-hand AI activity pill slot inside the capsule
    let click_pos = Pos2::new(blocked_rect.right() - 22.0, blocked_rect.center().y);
    let _ = run_step(&mut panel, &settings, &mut daily, Some(click_pos), Some(true), 0.30);
    let (_, click_out, _) =
        run_step(&mut panel, &settings, &mut daily, Some(click_pos), Some(false), 0.35);
    assert!(panel.open, "点击胶囊 AI 品牌微标应展开百宝袋");
    assert_eq!(panel.active_tab, PawTab::AiQuota);
    assert_eq!(panel.ai_subtab, AiSubTab::Sessions);
    assert!(
        click_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota))),
        "点击胶囊 AI 品牌微标应同步发出 SetPawTab(PawTab::AiQuota)"
    );
}

#[test]
fn top_capsule_ai_sessions_multi_session_unread_done_and_multi_provider_orbs() {
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
        SessionOrigin, SessionPhase,
    };
    use std::sync::Arc;

    let ts = 1_796_000_000i64;
    let mk = |provider: AgentProvider, id: &str, phase: SessionPhase, updated: i64| AgentSession {
        key: SessionKey::new(provider, id),
        origin: SessionOrigin::Desktop,
        title: format!("{id}-task"),
        cwd: Some(r"D:\work\pawkit".to_owned()),
        project_name: "pawkit".to_owned(),
        phase,
        phase_source: PhaseSource::Rollout,
        blocked_reason: (phase == SessionPhase::Blocked).then(|| "等待确认".to_owned()),
        active_turn_id: None,
        started_at_ts: updated - 60,
        updated_at_ts: updated,
        can_jump: true,
        is_stale_running: false,
    };

    let mut settings = Settings::default();
    settings.ai_sessions.enabled = true;
    settings.ai_sessions.show_capsule_indicator = true;

    // 1. 同一 AI 多会话：Codex A 已完成（未读）+ Codex B 仍在运行 -> 未开额度环时展示单枚 Codex 药丸且保留 unread_completed=1
    let mut panel = PawPanelState::default();
    let mixed_codex = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            mk(AgentProvider::Codex, "codex-a", SessionPhase::Completed, ts - 10),
            mk(AgentProvider::Codex, "codex-b", SessionPhase::Running, ts - 2),
        ],
        active_count: 1,
        blocked_count: 0,
        completed_recent_count: 1,
        codex_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    });
    panel.set_ai_sessions_snapshot(Some(Arc::clone(&mixed_codex)));
    let strip = resolve_ai_session_capsule_layout(
        &settings,
        panel.ai_sessions_snapshot.as_deref(),
        Some(&panel.ai_session_completed_acked),
        &[],
        ts,
    )
    .standalone
    .expect("mixed codex strip");
    assert_eq!(strip.orbs.len(), 1);
    assert_eq!(strip.orbs[0].provider, AgentProvider::Codex);
    assert_eq!(strip.orbs[0].kind, AiProviderOrbKind::Running);
    assert_eq!(strip.orbs[0].active_count, 1);
    assert_eq!(strip.orbs[0].unread_completed_count, 1);

    // 1b. 同品牌智能合一：左侧已显示 Codex 额度环时，Codex 运行+未读完成直接合并到额度环，右侧不重复画第二个 OpenAI 图标！
    let merged = resolve_ai_session_capsule_layout(
        &settings,
        panel.ai_sessions_snapshot.as_deref(),
        Some(&panel.ai_session_completed_acked),
        &[crate::assist::AiProvider::Codex],
        ts,
    );
    let merged_orb = merged
        .merged_for(crate::assist::AiProvider::Codex)
        .expect("Codex 应直接合一到 Codex 额度环");
    assert_eq!(merged_orb.provider, AgentProvider::Codex);
    assert_eq!(merged_orb.kind, AiProviderOrbKind::Running);
    assert_eq!(merged_orb.unread_completed_count, 1);
    assert!(
        merged.standalone.is_none(),
        "同品牌合一后右侧不得再重复生成第二个同品牌图标"
    );

    // 2. 打开会话页验收后：codex-a 未读蓝✓角标立即消除，但 codex-b 的运行态继续保留
    panel.open_ai_sessions_tab();
    assert!(panel.is_ai_session_completed_acked("codex:codex-a", ts - 10));
    let strip_after_ack = resolve_ai_session_capsule_layout(
        &settings,
        panel.ai_sessions_snapshot.as_deref(),
        Some(&panel.ai_session_completed_acked),
        &[],
        ts,
    )
    .standalone
    .expect("still running strip");
    assert_eq!(strip_after_ack.orbs.len(), 1);
    assert_eq!(strip_after_ack.orbs[0].kind, AiProviderOrbKind::Running);
    assert_eq!(strip_after_ack.orbs[0].unread_completed_count, 0);

    // 3. 同一会话 codex-a 后续新开一轮并完成（时间戳更新）-> 自动重新点亮未读蓝✓
    let codex_a_new_turn = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            mk(AgentProvider::Codex, "codex-a", SessionPhase::Completed, ts + 40),
            mk(AgentProvider::Codex, "codex-b", SessionPhase::Running, ts + 35),
        ],
        active_count: 1,
        blocked_count: 0,
        completed_recent_count: 1,
        codex_root_present: true,
        last_scan_ts: Some(ts + 45),
        ..Default::default()
    });
    panel.set_ai_sessions_snapshot(Some(codex_a_new_turn));
    let strip_retriggered = resolve_ai_session_capsule_layout(
        &settings,
        panel.ai_sessions_snapshot.as_deref(),
        Some(&panel.ai_session_completed_acked),
        &[],
        ts + 45,
    )
    .standalone
    .expect("retriggered strip");
    assert_eq!(strip_retriggered.orbs[0].unread_completed_count, 1);

    // 4. 多 AI 并行：Codex 运行 2 个 + Claude Code 待操作 1 个
    let multi_ai = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            mk(AgentProvider::Codex, "cx-1", SessionPhase::Running, ts - 1),
            mk(AgentProvider::Codex, "cx-2", SessionPhase::Running, ts - 3),
            mk(AgentProvider::ClaudeCode, "cl-1", SessionPhase::Blocked, ts - 5),
        ],
        active_count: 2,
        blocked_count: 1,
        completed_recent_count: 0,
        codex_root_present: true,
        claude_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    });
    // 4a. 无额度环时：2 枚药丸并排且高危 Claude 排前
    let multi_strip = resolve_ai_session_capsule_layout(&settings, Some(&multi_ai), None, &[], ts)
        .standalone
        .expect("multi provider strip");
    assert_eq!(multi_strip.orbs.len(), 2);
    assert_eq!(multi_strip.overflow_providers, 0);
    assert_eq!(multi_strip.orbs[0].provider, AgentProvider::ClaudeCode);
    assert_eq!(multi_strip.orbs[0].kind, AiProviderOrbKind::Blocked);
    assert_eq!(multi_strip.orbs[1].provider, AgentProvider::Codex);
    assert_eq!(multi_strip.orbs[1].kind, AiProviderOrbKind::Running);
    assert_eq!(multi_strip.orbs[1].active_count, 2);

    // 4b. 左侧仅展示 Codex + Kiro 额度环时：Codex 合一到 Codex 环，右侧仅展示未配置额度环的 Claude Code 药丸
    let multi_merged_partial = resolve_ai_session_capsule_layout(
        &settings,
        Some(&multi_ai),
        None,
        &[crate::assist::AiProvider::Codex, crate::assist::AiProvider::Kiro],
        ts,
    );
    let m_codex = multi_merged_partial
        .merged_for(crate::assist::AiProvider::Codex)
        .expect("Codex merged");
    assert_eq!(m_codex.provider, AgentProvider::Codex);
    assert_eq!(m_codex.active_count, 2);
    assert!(multi_merged_partial
        .merged_for(crate::assist::AiProvider::Kiro)
        .is_none());
    let m_right = multi_merged_partial.standalone.expect("Claude standalone");
    assert_eq!(m_right.orbs.len(), 1);
    assert_eq!(m_right.orbs[0].provider, AgentProvider::ClaudeCode);
    assert_eq!(m_right.orbs[0].kind, AiProviderOrbKind::Blocked);

    // 4c. 左侧同时展示 Codex + Claude 额度环时：各自直接挂载到自己的品牌圆环上，右侧零重复图标！
    let multi_merged_both = resolve_ai_session_capsule_layout(
        &settings,
        Some(&multi_ai),
        None,
        &[crate::assist::AiProvider::Codex, crate::assist::AiProvider::Claude],
        ts,
    );
    assert_eq!(multi_merged_both.merged_on_quota.len(), 2);
    assert_eq!(
        multi_merged_both
            .merged_for(crate::assist::AiProvider::Codex)
            .expect("Codex merged")
            .active_count,
        2
    );
    assert_eq!(
        multi_merged_both
            .merged_for(crate::assist::AiProvider::Claude)
            .expect("Claude merged")
            .kind,
        AiProviderOrbKind::Blocked
    );
    assert!(
        multi_merged_both.standalone.is_none(),
        "所有活跃 AI 均已在各自额度环上挂载运行态时，右侧不得再重复生成独立药丸"
    );

    // 5. 3 家及以上 AI 并行（无额度环合并）：最多展示 2 枚药丸 + overflow_providers=1 (+1)
    let three_ai = Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            mk(AgentProvider::Codex, "cx-1", SessionPhase::Running, ts - 1),
            mk(AgentProvider::ClaudeCode, "cl-1", SessionPhase::Running, ts - 2),
            mk(AgentProvider::CursorAgent, "cu-1", SessionPhase::Completed, ts - 3),
        ],
        active_count: 2,
        blocked_count: 0,
        completed_recent_count: 1,
        codex_root_present: true,
        claude_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    });
    let three_strip = resolve_ai_session_capsule_layout(&settings, Some(&three_ai), None, &[], ts)
        .standalone
        .expect("three provider strip");
    assert_eq!(three_strip.orbs.len(), 2);
    assert_eq!(three_strip.overflow_providers, 1);
}

#[test]
fn top_capsule_ai_session_completed_orb_auto_expires_when_last_scan_ts_is_frozen() {
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
        SessionOrigin, SessionPhase,
    };

    let ts = 1_796_000_000i64;
    let mut settings = Settings::default();
    settings.ai_sessions.enabled = true;
    settings.ai_sessions.show_capsule_indicator = true;

    let completed_session = AgentSession {
        key: SessionKey::new(AgentProvider::Codex, "codex-done-freeze"),
        origin: SessionOrigin::Desktop,
        title: "done-task".to_owned(),
        cwd: Some(r"D:\work\pawkit".to_owned()),
        project_name: "pawkit".to_owned(),
        phase: SessionPhase::Completed,
        phase_source: PhaseSource::Rollout,
        blocked_reason: None,
        active_turn_id: None,
        started_at_ts: ts - 120,
        updated_at_ts: ts - 10,
        can_jump: true,
        is_stale_running: false,
    };

    let snap = AgentSessionSnapshot {
        enabled: true,
        sessions: vec![completed_session.clone()],
        active_count: 0,
        blocked_count: 0,
        completed_recent_count: 1,
        codex_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    };

    // 1. 刚完成时（now_ts == ts）：独立药丸与额度环合一态均点亮蓝 ✓
    let fresh_standalone =
        resolve_ai_session_capsule_layout(&settings, Some(&snap), None, &[], ts);
    let orb = fresh_standalone
        .standalone
        .expect("fresh completed orb should appear")
        .orbs[0];
    assert_eq!(orb.kind, AiProviderOrbKind::Completed);
    assert_eq!(orb.unread_completed_count, 1);

    let fresh_merged = resolve_ai_session_capsule_layout(
        &settings,
        Some(&snap),
        None,
        &[crate::assist::AiProvider::Codex],
        ts,
    );
    assert_eq!(
        fresh_merged
            .merged_for(crate::assist::AiProvider::Codex)
            .expect("fresh completed orb merged on Codex ring")
            .kind,
        AiProviderOrbKind::Completed
    );

    // 2. last_scan_ts 冻结在 ts，现实时间 now_ts 越过 AI_SESSION_COMPLETED_RECENT_SECS -> 蓝 ✓ 自动消退
    let expired_now = ts + AI_SESSION_COMPLETED_RECENT_SECS + 1;
    let expired_standalone =
        resolve_ai_session_capsule_layout(&settings, Some(&snap), None, &[], expired_now);
    assert!(
        expired_standalone.standalone.is_none() && expired_standalone.merged_on_quota.is_empty(),
        "completed ✓ orb must auto-expire once real clock exceeds window even with frozen last_scan_ts"
    );

    let expired_merged = resolve_ai_session_capsule_layout(
        &settings,
        Some(&snap),
        None,
        &[crate::assist::AiProvider::Codex],
        expired_now,
    );
    assert!(
        expired_merged.merged_on_quota.is_empty() && expired_merged.standalone.is_none(),
        "merged completed ✓ overlay must also auto-expire with frozen last_scan_ts"
    );

    // 3. 混合态（A 已完成 + B 运行中）：过期后仅消除未读蓝 ✓，B 的运行态保留
    let running_session = AgentSession {
        key: SessionKey::new(AgentProvider::Codex, "codex-still-running"),
        phase: SessionPhase::Running,
        updated_at_ts: ts - 2,
        ..completed_session
    };
    let mixed_snap = AgentSessionSnapshot {
        enabled: true,
        sessions: vec![running_session, snap.sessions[0].clone()],
        active_count: 1,
        blocked_count: 0,
        completed_recent_count: 1,
        codex_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    };
    let mixed_expired = resolve_ai_session_capsule_layout(
        &settings,
        Some(&mixed_snap),
        None,
        &[],
        expired_now,
    )
    .standalone
    .expect("running session should remain visible");
    assert_eq!(mixed_expired.orbs.len(), 1);
    assert_eq!(mixed_expired.orbs[0].kind, AiProviderOrbKind::Running);
    assert_eq!(mixed_expired.orbs[0].active_count, 1);
    assert_eq!(mixed_expired.orbs[0].unread_completed_count, 0);
}

#[test]
fn capsule_shows_all_enabled_ai_quota_rings_and_routes_clicks_per_ring() {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
        SessionOrigin, SessionPhase,
    };
    use std::sync::Arc;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let ts = now.timestamp();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut settings = make_ai_quota_test_settings("acc-codex", 20, true);
    settings.ai_sessions.enabled = true;
    settings.ai_sessions.show_capsule_indicator = true;
    settings.ai_quota.accounts.push(AiAccount {
        id: "acc-kiro".into(),
        provider: AiProvider::Kiro,
        alias: "Kiro".into(),
        ..AiAccount::default()
    });

    let skin = active_desktop_skin(&ctx);
    let rings = capsule_ai_quota_rings(&settings, None, None, None, &skin);
    assert_eq!(rings.len(), 2, "启用 2 个 AI 额度账号时，胶囊应并排展示 2 枚额度环");
    assert_eq!(rings[0].account_id, "acc-codex");
    assert_eq!(rings[0].provider, AiProvider::Codex);
    assert_eq!(rings[1].account_id, "acc-kiro");
    assert_eq!(rings[1].provider, AiProvider::Kiro);
    assert!(
        (capsule_ai_quota_rings_width(2, 1.0) - (23.0 * 2.0 + 5.0)).abs() < 0.01,
        "2 枚 AI 额度环总宽应精确等于 2*23 + 5 = 51pt"
    );

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_sessions_snapshot(Some(Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![AgentSession {
            key: SessionKey::new(AgentProvider::Codex, "cx-live"),
            origin: SessionOrigin::Desktop,
            title: "Refactor capsule".into(),
            cwd: Some(r"D:\work\pawkit".to_owned()),
            project_name: "pawkit".to_owned(),
            phase: SessionPhase::Running,
            phase_source: PhaseSource::Rollout,
            blocked_reason: None,
            active_turn_id: None,
            started_at_ts: ts - 30,
            updated_at_ts: ts - 2,
            can_jump: true,
            is_stale_running: false,
        }],
        active_count: 1,
        blocked_count: 0,
        completed_recent_count: 0,
        codex_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    })));

    // 渲染折叠态胶囊并探测所有 AI 额度环命中区
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let cap_s = stage_ui_scale(settings.stage_scale).min(1.06);
    let empty_bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &[],
        sys_bat: None,
        ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
        ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
        ai_selected_windows: Some(&panel.ai_selected_window_by_account),
        ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
        ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
        stock_snapshot: panel.stock_snapshot.as_deref(),
        plugin_capsules: &[],
        toolbox_state: None,
    };
    let probe_ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&probe_ctx);
    let mut zones = TopCapsuleZones::default();
    let _ = probe_ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 400.0))),
            time: Some(0.12),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            zones = paint_top_island_capsule(
                &painter,
                cap_rect,
                &style,
                &skin,
                0.0,
                1.0,
                false,
                1.0,
                0.0,
                now,
                &settings,
                Pomodoro::Idle,
                None,
                None,
                None,
                &empty_bag,
                &extras,
                None,
                None,
                0.0,
                None,
                0.0,
                false,
                cap_s,
            );
        },
    );
    assert!(
        zones.ai_session_hit.is_none(),
        "Codex 运行态已挂载到 Codex 额度环上，右侧不得出现重复的独立 AI 胶囊药丸"
    );
    let ai_hits: Vec<(Rect, Option<String>)> = zones
        .widget_hits
        .iter()
        .filter(|(_, tab, _)| *tab == PawTab::AiQuota)
        .map(|(r, _, arg)| (*r, arg.clone()))
        .collect();
    assert_eq!(ai_hits.len(), 2, "胶囊命中表应包含 2 枚独立的 AI 额度环");
    assert_eq!(ai_hits[0].1.as_deref(), Some("sessions:acc-codex"));
    assert_eq!(ai_hits[1].1.as_deref(), Some("quota:acc-kiro"));
    assert!(
        ai_hits[0].0.right() < ai_hits[1].0.left(),
        "2 枚 AI 额度环命中区应左右无重叠排布"
    );

    // 1. 点击空闲的 Kiro 环 -> 打开 Quota 子页并精准切到 acc-kiro
    let kiro_pt = ai_hits[1].0.center();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(kiro_pt),
        Some(true), 0.15,
    );
    let (_, kiro_out) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(kiro_pt),
        Some(false), 0.20,
    );
    assert!(panel.open);
    assert_eq!(panel.ai_subtab, AiSubTab::Quota);
    assert!(
        kiro_out.commands.iter().any(|c| matches!(
            c,
            StageCommand::SelectAiQuotaAccount(id) if id == "acc-kiro"
        )),
        "点击 Kiro 额度环应发出 SelectAiQuotaAccount(acc-kiro): {:?}",
        kiro_out.commands
    );

    // 2. 收起后点击正在运行的 Codex 环 -> 直达 Sessions 子页
    panel.close();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
    );
    let codex_pt = ai_hits[0].0.center();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(codex_pt),
        Some(true), 0.30,
    );
    let (_, codex_out) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(codex_pt),
        Some(false), 0.35,
    );
    assert!(panel.open);
    assert_eq!(
        panel.ai_subtab,
        AiSubTab::Sessions,
        "点击挂有实时运行角标的 Codex 环应直达 AI 会话子页"
    );
    assert_eq!(
        panel.ai_session_provider_filter,
        Some(AgentProvider::Codex),
        "点击挂有实时会话角标的 Codex 额度环应直接筛选 Codex 会话"
    );
    assert!(codex_out
        .commands
        .iter()
        .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota))));
}

#[test]
fn ai_quota_low_red_dot_clears_after_viewing_quota_while_ring_keeps_critical_track() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let reset_ts = now.timestamp() + 3_600;
    let settings = make_ai_quota_test_settings("acc-low", 20, true);
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        2.0,
        Some(reset_ts),
        now.timestamp(),
    ));

    // 1. Initially low (2% remaining) -> shows red dot and suppresses 12 o'clock micro-sliver caps.
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let (full_low, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    assert_eq!(
        count_capsule_red_dots(&full_low.shapes),
        1,
        "低额度初始折叠态应显示 1 枚告警红点"
    );
    let skin = active_desktop_skin(&ctx);
    let ring_before = primary_ai_quota_ring(
        &settings,
        panel.ai_quota_snapshot.as_ref(),
        Some(&panel.ai_low_quota_acked),
        &skin,
    )
    .expect("primary AI quota ring");
    assert!(ring_before.show_alert_dot);
    assert!(ring_before.critical_low);
    assert!(
        !has_small_filled_circle_with_color(&full_low.shapes, ring_before.arc_col, 2.0),
        "剩余 2% 微弧不得在 12 点位置绘制残留圆点"
    );

    // 2. Settings preview (is_preview = true) must NOT acknowledge low quota.
    let preview_ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&preview_ctx);
    set_desktop_skin(&preview_ctx, skin);
    let mut preview_panel = PawPanelState {
        open: true,
        active_tab: PawTab::AiQuota,
        ai_subtab: AiSubTab::Quota,
        ai_quota_snapshot: panel.ai_quota_snapshot.clone(),
        ..Default::default()
    };
    let _ = preview_ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 200.0))),
            time: Some(0.12),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                preview_panel.render_settings_preview(
                    ui,
                    now,
                    &settings,
                    &mut daily,
                    &weather,
                    &clip_svc,
                );
            });
        },
    );
    assert!(
        !preview_panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)),
        "设置页预览渲染不得误消低额度红点"
    );

    // 3. Opening Quota tab acknowledges low quota; subsequent collapsed frames clear the red dot
    //    while keeping `critical_low = true` for the red-tinted ring track.
    panel.open_ai_quota_tab();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
    );
    assert!(panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

    panel.close();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
    );
    let (full_acked, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
    );
    assert_eq!(
        count_capsule_red_dots(&full_acked.shapes),
        0,
        "查看额度页后即使额度仍低，红点也应已清除"
    );
    let ring_after = primary_ai_quota_ring(
        &settings,
        panel.ai_quota_snapshot.as_ref(),
        Some(&panel.ai_low_quota_acked),
        &skin,
    )
    .expect("primary AI quota ring after ack");
    assert!(!ring_after.show_alert_dot);
    assert!(
        ring_after.critical_low,
        "红点清除后圆环本身仍应保持 critical_low 低额度红轨道视觉提示"
    );
}

#[test]
fn ai_quota_sessions_subtab_does_not_clear_dot_and_clicking_capsule_ring_opens_quota_and_clears_it() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let reset_ts = now.timestamp() + 3_600;
    let mut settings = make_ai_quota_test_settings("acc-low", 20, true);
    settings.ai_sessions.enabled = true;
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_ts),
        now.timestamp(),
    ));

    // 1. Initial collapsed state shows red dot.
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let (full_init, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    assert_eq!(count_capsule_red_dots(&full_init.shapes), 1);

    // 2. Viewing Sessions subtab must NOT clear the low-quota red dot.
    panel.open_ai_sessions_tab();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
    );
    assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);
    assert!(!panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

    panel.close();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
    );
    let (full_after_sessions, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
    );
    assert_eq!(
        count_capsule_red_dots(&full_after_sessions.shapes),
        1,
        "仅查看 AI 会话子页不得清除低额度红点"
    );

    // 3. Locate CapsuleWidget::AiQuota hit rect and click it: must switch back to Quota subtab and clear dot.
    let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
    let skin = active_desktop_skin(&ctx);
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let cap_s = stage_ui_scale(settings.stage_scale).min(1.06);
    let empty_bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &[],
        sys_bat: None,
        ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
        ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
        ai_selected_windows: Some(&panel.ai_selected_window_by_account),
        ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
        ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
        stock_snapshot: panel.stock_snapshot.as_deref(),
        plugin_capsules: &[],
        toolbox_state: None,
    };
    let probe_ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&probe_ctx);
    let mut zones = TopCapsuleZones::default();
    let _ = probe_ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 400.0))),
            time: Some(0.28),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            zones = paint_top_island_capsule(
                &painter,
                cap_rect,
                &style,
                &skin,
                0.0,
                1.0,
                false,
                1.0,
                0.0,
                now,
                &settings,
                Pomodoro::Idle,
                None,
                None,
                None,
                &empty_bag,
                &extras,
                None,
                None,
                0.0,
                None,
                0.0,
                false,
                cap_s,
            );
        },
    );
    let ai_pt = zones
        .widget_hits
        .iter()
        .find(|(_, tab, _)| *tab == PawTab::AiQuota)
        .map(|(r, _, _)| r.center())
        .expect("missing CapsuleWidget::AiQuota hit rect");

    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(ai_pt),
        Some(true), 0.30,
    );
    let (_, click_out) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(ai_pt),
        Some(false), 0.35,
    );
    assert!(panel.open, "点击胶囊 AI 额度环应展开百宝袋");
    assert_eq!(panel.active_tab, PawTab::AiQuota);
    assert_eq!(
        panel.ai_subtab,
        AiSubTab::Quota,
        "即使上次停留在 Sessions，点击胶囊 AI 额度环也必须切回 Quota 子页"
    );
    assert!(
        click_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota)))
    );

    // Render open Quota frame so render_panel_area acknowledges low quota, then collapse.
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.40,
    );
    assert!(panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

    panel.close();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.45,
    );
    let (full_cleared, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.50,
    );
    assert_eq!(
        count_capsule_red_dots(&full_cleared.shapes),
        0,
        "点击胶囊 AI 额度环查看额度后收起，红点应消失"
    );
}

#[test]
fn ai_quota_red_dot_rearms_after_recovery_or_new_reset_window() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let reset_t1 = now.timestamp() + 3_600;
    let settings = make_ai_quota_test_settings("acc-low", 20, true);
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_t1),
        now.timestamp(),
    ));

    // 1. Initial low -> ack by viewing Quota -> collapsed has 0 red dots.
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let (full_init, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    assert_eq!(count_capsule_red_dots(&full_init.shapes), 1);

    panel.open_ai_quota_tab();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
    );
    panel.close();
    let (full_acked, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
    );
    assert_eq!(count_capsule_red_dots(&full_acked.shapes), 0);

    // 2. Small reset_at_ts jitter (<= 600s) keeps ack intact.
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_t1 + 300),
        now.timestamp(),
    ));
    let (full_jitter, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
    );
    assert_eq!(
        count_capsule_red_dots(&full_jitter.shapes),
        0,
        "10 分钟内的 reset_at_ts 抖动不应重新弹出红点"
    );

    // 3. Hysteresis zone (< thresh + 5.0 = 25.0) does NOT re-arm; recovering >= 25.0 DOES re-arm.
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        24.0,
        Some(reset_t1),
        now.timestamp(),
    ));
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.30,
    );
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_t1),
        now.timestamp(),
    ));
    let (full_hyst, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.35,
    );
    assert_eq!(
        count_capsule_red_dots(&full_hyst.shapes),
        0,
        "未恢复至 thresh + 5% 的滞回区间内波动不应重新弹出红点"
    );

    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        25.0,
        Some(reset_t1),
        now.timestamp(),
    ));
    let (full_recovered, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.40,
    );
    assert_eq!(count_capsule_red_dots(&full_recovered.shapes), 0);

    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_t1),
        now.timestamp(),
    ));
    let (full_rearmed_recovery, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.45,
    );
    assert_eq!(
        count_capsule_red_dots(&full_rearmed_recovery.shapes),
        1,
        "恢复至 >= thresh + 5% 后再次跌破阈值应重新亮起红点"
    );

    // 4. Ack again, then shift reset_at_ts by > 600s (new reset window) -> must re-arm red dot.
    panel.open_ai_quota_tab();
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.50,
    );
    panel.close();
    let (full_acked2, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.55,
    );
    assert_eq!(count_capsule_red_dots(&full_acked2.shapes), 0);

    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        12.0,
        Some(reset_t1 + 18_000),
        now.timestamp(),
    ));
    let (full_new_window, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.60,
    );
    assert_eq!(
        count_capsule_red_dots(&full_new_window.shapes),
        1,
        "跨入新重置周期（reset_at_ts 偏移 > 600s）后应重新亮起红点"
    );
}

#[test]
fn ai_quota_low_remind_disabled_and_exact_threshold_control_red_dot() {
    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    // 1. low_quota_remind == false suppresses red dot even when remaining_pct <= threshold.
    let mut settings = make_ai_quota_test_settings("acc-low", 20, false);
    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        5.0,
        Some(now.timestamp() + 3_600),
        now.timestamp(),
    ));
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let (full_disabled, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    assert_eq!(
        count_capsule_red_dots(&full_disabled.shapes),
        0,
        "关闭 low_quota_remind 时不得显示低额度红点"
    );

    // 2. Exact low_quota_threshold_pct (no .max(10) clamp): threshold 5% -> 8% no dot, 5% shows dot.
    settings.ai_quota.low_quota_remind = true;
    settings.ai_quota.low_quota_threshold_pct = 5;
    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        8.0,
        Some(now.timestamp() + 3_600),
        now.timestamp(),
    ));
    let (full_above, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
    );
    assert_eq!(
        count_capsule_red_dots(&full_above.shapes),
        0,
        "阈值设为 5% 时，剩余 8% 不得误报红点"
    );

    panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
        "acc-low",
        5.0,
        Some(now.timestamp() + 3_600),
        now.timestamp(),
    ));
    let (full_at_thresh, _) = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
    );
    assert_eq!(
        count_capsule_red_dots(&full_at_thresh.shapes),
        1,
        "阈值设为 5% 时，剩余 5% 应显示低额度红点"
    );
}

#[test]
fn capsule_ai_quota_ring_follows_selected_window_live_and_persisted() {
    use crate::assist::ai_quota::{
        AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
        AiQuotaWindow,
    };
    use std::collections::HashMap;

    let mut settings = Settings::default();
    settings.ai_quota.enabled = true;
    settings.ai_quota.low_quota_remind = true;
    settings.ai_quota.low_quota_threshold_pct = 15;
    let acc_agy = AiAccount {
        id: "local-antigravity".into(),
        provider: AiProvider::Antigravity,
        alias: "Antigravity CLI".into(),
        enabled: true,
        ..AiAccount::default()
    };
    settings.ai_quota.accounts = vec![acc_agy];

    let mut statuses = HashMap::new();
    statuses.insert(
        "local-antigravity".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "CLI".into(),
            updated_at_ts: 1_796_012_915,
            windows: vec![
                AiQuotaWindow {
                    label: "Claude/GPT 本周".into(),
                    window_secs: Some(604_800),
                    remaining_pct: 5.5,
                    reset_at_ts: Some(1_796_200_370),
                    count_detail: None,
                },
                AiQuotaWindow {
                    label: "Gemini 本周".into(),
                    window_secs: Some(604_800),
                    remaining_pct: 60.4,
                    reset_at_ts: Some(1_796_281_309),
                    count_detail: None,
                },
            ],
            wallet: None,
            local_tokens: None,
        }),
    );
    let snap = AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(1_796_012_915),
    };
    let skin = DesktopSkinPalette::mist_mica();

    // 1. 未选定时默认展示最低剩余窗口（Claude/GPT 本周 5.5%，触发低额度告警）
    let default_rings = capsule_ai_quota_rings(&settings, Some(&snap), None, None, &skin);
    assert_eq!(default_rings.len(), 1);
    assert!((default_rings[0].frac - 0.055).abs() < 0.01);
    assert!(default_rings[0].critical_low);
    assert!(default_rings[0].show_alert_dot);

    // 2. 在面板中即时选中 Gemini 本周（通过内存映射）-> 胶囊立即切换展示 60.4% 且不再红警
    let mut live_sel = HashMap::new();
    live_sel.insert("local-antigravity".to_string(), "Gemini 本周".to_string());
    let live_rings =
        capsule_ai_quota_rings(&settings, Some(&snap), None, Some(&live_sel), &skin);
    assert!((live_rings[0].frac - 0.604).abs() < 0.01);
    assert!(!live_rings[0].critical_low);
    assert!(!live_rings[0].show_alert_dot);

    // 3. 持久化到账号配置（重启后内存映射为空）-> 胶囊依然稳稳展示 Gemini 本周 60.4%
    settings.ai_quota.accounts[0].selected_window_label = "Gemini 本周".into();
    let persisted_rings = capsule_ai_quota_rings(&settings, Some(&snap), None, None, &skin);
    assert!((persisted_rings[0].frac - 0.604).abs() < 0.01);
    assert!(!persisted_rings[0].critical_low);
    assert!(!persisted_rings[0].show_alert_dot);
}

#[test]
fn capsule_ai_session_pills_and_merged_rings_route_to_exact_provider_filter() {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
        SessionOrigin, SessionPhase,
    };
    use std::sync::Arc;

    let ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local::now();
    let ts = now.timestamp();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();

    let mut settings = make_ai_quota_test_settings("acc-agy", 20, false);
    settings.ai_quota.accounts = vec![
        AiAccount {
            id: "acc-agy".into(),
            provider: AiProvider::Antigravity,
            alias: "Antigravity".into(),
            ..AiAccount::default()
        },
        AiAccount {
            id: "acc-wb".into(),
            provider: AiProvider::WorkBuddy,
            alias: "WorkBuddy".into(),
            ..AiAccount::default()
        },
    ];
    settings.ai_sessions.enabled = true;
    settings.ai_sessions.show_capsule_indicator = true;

    let mk_sess = |prov: AgentProvider, id: &str, age: i64| AgentSession {
        key: SessionKey::new(prov, id),
        origin: SessionOrigin::Desktop,
        title: format!("{id} task"),
        cwd: Some(r"D:\work\pawkit".into()),
        project_name: "pawkit".into(),
        phase: SessionPhase::Running,
        phase_source: PhaseSource::Rollout,
        blocked_reason: None,
        active_turn_id: None,
        started_at_ts: ts - 60,
        updated_at_ts: ts - age,
        can_jump: true,
        is_stale_running: false,
    };

    let mut panel = PawPanelState {
        top_capsule_morph_t: Some(1.0),
        ..Default::default()
    };
    panel.set_ai_sessions_snapshot(Some(Arc::new(AgentSessionSnapshot {
        enabled: true,
        sessions: vec![
            mk_sess(AgentProvider::Antigravity, "agy-1", 1),
            mk_sess(AgentProvider::WorkBuddy, "wb-1", 2),
            mk_sess(AgentProvider::Trae, "trae-1", 3),
            mk_sess(AgentProvider::CursorAgent, "cur-1", 4),
            mk_sess(AgentProvider::Windsurf, "ws-1", 5),
        ],
        active_count: 5,
        any_root_present: true,
        last_scan_ts: Some(ts),
        ..Default::default()
    })));

    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
    );
    let _ = run_ai_quota_top_frame(
        &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
    );
    let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
    let skin = active_desktop_skin(&ctx);
    let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    let cap_s = stage_ui_scale(settings.stage_scale).min(1.06);
    let empty_bag = PawBagSummary {
        icon: PawBagIcon::Paw,
        has_more_dot: false,
        hover_tooltip: String::new(),
        items: Vec::new(),
    };
    let extras = CapsuleExtras {
        weather: &weather,
        bt_devices: &[],
        sys_bat: None,
        ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
        ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
        ai_selected_windows: Some(&panel.ai_selected_window_by_account),
        ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
        ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
        stock_snapshot: panel.stock_snapshot.as_deref(),
        plugin_capsules: &[],
        toolbox_state: None,
    };
    let probe_ctx = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&probe_ctx);
    let mut zones = TopCapsuleZones::default();
    let _ = probe_ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 400.0))),
            time: Some(0.12),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            zones = paint_top_island_capsule(
                &painter,
                cap_rect,
                &style,
                &skin,
                0.0,
                1.0,
                false,
                1.0,
                0.0,
                now,
                &settings,
                Pomodoro::Idle,
                None,
                None,
                None,
                &empty_bag,
                &extras,
                None,
                None,
                0.0,
                None,
                0.0,
                false,
                cap_s,
            );
        },
    );

    assert!(zones.ai_session_hit.is_some());
    assert_eq!(zones.ai_session_orb_hits.len(), 3);
    assert_eq!(zones.ai_session_orb_hits[0].1, Some(AgentProvider::Trae));
    assert_eq!(zones.ai_session_orb_hits[1].1, Some(AgentProvider::CursorAgent));
    assert_eq!(zones.ai_session_orb_hits[2].1, None);

    let agy_ring_pt = zones
        .widget_hits
        .iter()
        .find(|(_, tab, arg)| {
            *tab == PawTab::AiQuota && arg.as_deref() == Some("sessions:acc-agy")
        })
        .expect("merged Antigravity ring hit")
        .0
        .center();
    let wb_ring_pt = zones
        .widget_hits
        .iter()
        .find(|(_, tab, arg)| {
            *tab == PawTab::AiQuota && arg.as_deref() == Some("sessions:acc-wb")
        })
        .expect("merged WorkBuddy ring hit")
        .0
        .center();
    let trae_pill_pt = zones.ai_session_orb_hits[0].0.center();
    let overflow_pt = zones.ai_session_orb_hits[2].0.center();

    let mut click_and_check = |pt: Pos2, expected: Option<AgentProvider>, t0: f64| {
        panel.close();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, t0,
        );
        let _ = run_ai_quota_top_frame(
            &ctx,
            &mut panel,
            &settings,
            &mut daily,
            now,
            &weather,
            &clip_svc,
            Some(pt),
            Some(true),
            t0 + 0.05,
        );
        let _ = run_ai_quota_top_frame(
            &ctx,
            &mut panel,
            &settings,
            &mut daily,
            now,
            &weather,
            &clip_svc,
            Some(pt),
            Some(false),
            t0 + 0.10,
        );
        assert!(panel.open);
        assert_eq!(panel.active_tab, PawTab::AiQuota);
        assert_eq!(panel.ai_subtab, AiSubTab::Sessions);
        assert_eq!(panel.ai_session_provider_filter, expected);
    };

    click_and_check(agy_ring_pt, Some(AgentProvider::Antigravity), 0.20);
    click_and_check(wb_ring_pt, Some(AgentProvider::WorkBuddy), 0.40);
    click_and_check(trae_pill_pt, Some(AgentProvider::Trae), 0.60);
    click_and_check(overflow_pt, None, 0.80);
}
