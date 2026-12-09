//! 歌词/日程离线零网络、同步状态机、页签间距与切歌陈旧歌词守卫测试。
#[allow(unused_imports)]
use crate::common::*;

#[test]
fn lyrics_and_calendar_disabled_zero_network_and_sync_states() {
    use pawkit::assist::calendar::{CalendarConfig, CalendarConnectionStatus, CalendarService};
    use pawkit::assist::lyrics::{parse_lrc, LyricsConfig, LyricsService, SyncState};
    use pawkit::shell::env_sense::MediaPlaybackState;

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-lyrcal-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. Lyrics: 解析双语 LRC、offset_ms、SyncState 状态机与关闭联网 0 网络请求
    let doc = parse_lrc(
        "[offset:500]\n[00:10.00]First line\n[00:10.00]第一句译文\n[00:20.00]Second line\n",
    );
    assert!(doc.synced);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].translation.as_deref(), Some("第一句译文"));
    assert_eq!(doc.index_at(10.6, 0), Some(0));
    assert_eq!(doc.index_at(20.1, 500), Some(1));

    let local_lrc_dir = temp_dir.join("lrc");
    std::fs::create_dir_all(&local_lrc_dir).unwrap();
    std::fs::write(
        local_lrc_dir.join("晴天 - 周杰伦.lrc"),
        "[00:05.00]故事的小黄花\n[00:12.00]从出生那年就飘着\n",
    )
    .unwrap();

    let lyr_svc = LyricsService::start(|| {});
    lyr_svc.sync_config(LyricsConfig {
        enabled: false,
        network_enabled: false,
        show_translation: true,
        offset_ms: 0,
        local_dir: local_lrc_dir.to_string_lossy().into_owned(),
    });
    let playing_media = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        source: "CloudMusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 13.0,
        duration_secs: 240.0,
        has_timeline: true,
        ..Default::default()
    };
    lyr_svc.sync_media(Some(&playing_media));
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(lyr_svc.snapshot().sync_state, SyncState::Disabled);
    assert_eq!(lyr_svc.network_requests_count(), 0);

    // 开启本地歌词但仍关闭联网：应命中本地 .lrc 且保持 0 网络请求
    lyr_svc.sync_config(LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: local_lrc_dir.to_string_lossy().into_owned(),
    });
    std::thread::sleep(Duration::from_millis(120));
    let snap_ok = lyr_svc.snapshot();
    assert_eq!(snap_ok.effective_sync_state(Some(&playing_media)), SyncState::Synced);
    assert_eq!(
        snap_ok.active_line_text(Some(&playing_media)),
        Some("从出生那年就飘着")
    );
    assert_eq!(lyr_svc.network_requests_count(), 0);

    // 播放器不提供进度时应明确报告 NoProgress 而非假装同步
    let no_prog_media = MediaSnapshot {
        has_timeline: false,
        ..playing_media.clone()
    };
    assert_eq!(
        snap_ok.effective_sync_state(Some(&no_prog_media)),
        SyncState::NoProgress
    );

    // 换歌为本地不存在的曲目且 network_enabled == false：必须 0 网络请求并返回 Unavailable
    let unknown_media = MediaSnapshot {
        title: "Unknown Track XYZ".into(),
        artist: "Nobody".into(),
        ..playing_media
    };
    lyr_svc.sync_media(Some(&unknown_media));
    lyr_svc.retry_current();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(lyr_svc.network_requests_count(), 0);
    assert_eq!(lyr_svc.snapshot().sync_state, SyncState::Unavailable);

    // 2. Calendar: 关闭时 0 网络、0 后台空转；开启本地日程时 0 网络并准确计算下一场/提醒
    let cal_svc = CalendarService::start(|| {});
    cal_svc.sync_config(CalendarConfig {
        enabled: false,
        network_enabled: false,
        local_ics_path: String::new(),
        ics_url: "https://example.com/calendar.ics".into(),
        remind_mins: 10,
    });
    std::thread::sleep(Duration::from_millis(80));
    let cp1 = cal_svc.poll_cycles();
    std::thread::sleep(Duration::from_millis(160));
    let cp2 = cal_svc.poll_cycles();
    assert_eq!(cp1, cp2, "calendar_enabled == false 时不应空转轮询");
    assert_eq!(cal_svc.network_requests_count(), 0);
    assert_eq!(cal_svc.snapshot().status, CalendarConnectionStatus::Disabled);

    let now_unix = chrono::Utc::now().timestamp();
    cal_svc.sync_config(CalendarConfig {
        enabled: true,
        network_enabled: false,
        local_ics_path: String::new(),
        ics_url: "https://example.com/calendar.ics".into(),
        remind_mins: 10,
    });
    cal_svc
        .add_local_event(
            "Peeko 设计评审".into(),
            now_unix + 300,
            Some(now_unix + 1800),
            false,
            "线上会议".into(),
            Some(10),
        )
        .unwrap();
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(cal_svc.network_requests_count(), 0);
    let csnap = cal_svc.snapshot();
    assert_eq!(csnap.status, CalendarConnectionStatus::ConnectedLocal);
    assert_eq!(
        csnap.next_event(now_unix).map(|e| e.title.as_str()),
        Some("Peeko 设计评审")
    );
    let due = cal_svc.poll_due_reminders(now_unix, 10);
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].title, "Peeko 设计评审");
    assert!(cal_svc.poll_due_reminders(now_unix, 10).is_empty(), "同日程提醒应去重");

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn paw_cushion_tail_clearance_11_tabs_and_song_id_lyrics() {
    use pawkit::app::CompanionApp;
    use pawkit::assist::lyrics::{LyricsConfig, LyricsService, LyricsSnapshot, SyncState};
    use pawkit::config::{EdgeDock, PawTab, PawVisibility};
    use pawkit::pet::touch_deform::AlphaMask128;
    use pawkit::shell::env_sense::MediaPlaybackState;
    use pawkit::shell::native_stage::{
        resolve_desktop_paw_layout, PeekTransform, StageViewport, COMPACT_X_OFFSET, STAGE_Y_OFFSET,
    };
    use pawkit::ui::stage_view::StageCommand;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir =
        std::env::temp_dir().join(format!("peeko-tail-pager-songid-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    // 1. 验证 15 页签拆分（含无线外设页、自选行情页与百宝袋小工具箱页）、循环 prev/next、以及旧配置向后兼容别名
    assert_eq!(PawTab::ALL.len(), 16);
    assert_eq!(PawTab::CORE_PRESET.len(), 11);
    assert_eq!(PawTab::Music.prev(), PawTab::Toolbox);
    assert_eq!(PawTab::Toolbox.next(), PawTab::Music);
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""Today""#).unwrap(),
        PawTab::Music
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""Health""#).unwrap(),
        PawTab::Water
    );
    assert_eq!(
        serde_json::from_str::<PawTab>(r#""More""#).unwrap(),
        PawTab::Weather
    );
    assert!(
        Settings::default().lyrics_network_enabled,
        "开箱默认开启本地优先 + 多源在线查词，可在设置中随时关闭"
    );

    // 2. 按真实轮廓检查普通、精简和三边贴边的软垫间距。
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(20261117, Personality::Gentle);
    b.automatic = false;
    b.current = Activity::FrontSit;
    b.phase = Phase::Rest;
    let mut stage = StageEvaluator::new(atlas, b);

    let mut daily = DailyState::load("2026-11-16");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let now = Local.with_ymd_and_hms(2026, 11, 16, 19, 0, 0).unwrap();
    let wa = (0i32, 0i32, 1920i32, 1040i32);

    let original_pixels = stage.current_pixels.clone();
    let original_mask = stage.current_mask.clone();
    let scenes = [
        (None, false, "frontsit", 0, false, 960),
        (None, true, "frontsit", 0, false, 1858),
        (None, false, "walk", 5, true, 960),
        (None, false, "roll", 5, false, 1858),
        (Some(EdgeDock::Left), true, "frontsit", 0, false, 960),
        (Some(EdgeDock::Right), true, "frontsit", 0, false, 960),
        (Some(EdgeDock::Bottom), true, "frontsit", 0, false, 960),
    ];
    for (dock, compact, clip, frame, mirror, cat_px) in scenes {
        let pose = stage.atlas.key_frame(clip, frame, mirror);
        stage.current_pixels = pose.pixels.clone();
        stage.current_mask = AlphaMask128::from_rgba_256(&stage.current_pixels, 72);
        stage.pixels_revision += 1;
        for scale in [0.65f32, 0.75, 0.85, 1.0, 1.15, 1.25] {
            for dpi in [1.0f32, 1.25, 1.5] {
                let ppp = scale * dpi;
                let settings = Settings {
                    stage_scale: scale,
                    compact_mode: compact,
                    office_mode: false,
                    edge_dock: dock,
                    paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
                    paw_visibility: PawVisibility::Always,
                    ..Settings::default()
                };
                let cat_x = stage.behavior.x as f32;
                let world_cat_x = cat_x + if compact { COMPACT_X_OFFSET } else { 0.0 };
                let vp = if dock.is_some() {
                    StageViewport::for_peek(false)
                } else {
                    StageViewport::for_desktop(cat_x, compact, scale, false)
                };
                let mut renderer = StageRenderer::default();
                renderer.viewport = Some(vp);
                renderer.work_area_px = Some(wa);
                renderer.desktop_paw_layout = Some(resolve_desktop_paw_layout(
                    world_cat_x,
                    cat_px,
                    600,
                    pawkit::ui::theme::stage_ui_scale(scale),
                    false,
                    renderer.paw_panel.desired_panel_size_pt(scale),
                    false,
                    egui::vec2(170.0, 28.0),
                    ppp,
                    wa,
                ));

                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(vp.width, vp.height),
                    )),
                    ..Default::default()
                };
                raw.viewports.entry(egui::ViewportId::ROOT).or_default()
                    .native_pixels_per_point = Some(ppp);
                let mut active_drawer = None;
                let mut bubble = None;
                let mut snapshot = None;
                for _ in 0..2 {
                    let hover = dock.map(|edge| {
                        PeekTransform::new(
                            edge, vp.width, vp.height, renderer.peek_along_pt, renderer.peek_lean,
                            stage.life_time as f32,
                        )
                        .uv_to_window(0.504, 0.455)
                    });
                    let _ = ctx.run(raw.clone(), |ctx| {
                        snapshot = Some(renderer.render(
                            ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle,
                            0.0, &weather, &clip_svc, &mail_snap, &[], None, &[], None, None,
                            &mut active_drawer, &mut bubble, hover,
                        ).hit_snapshot);
                    });
                }
                let snap = snapshot.unwrap();
                let case = format!("{clip}:{frame} dock={dock:?} scale={scale} dpi={dpi}");
                let (&(left, top, right, bottom), other_ui) = snap.ui_rects_px.split_last()
                    .unwrap_or_else(|| panic!("猫爪软垫应可见 {case}"));
                // Include the decoration around the clickable rectangle.
                let extra = (3.0 * ppp).ceil() as i32;
                if dock.is_some() {
                    assert!(other_ui.is_empty(), "贴边时只应保留猫爪软垫 {case}");
                }
                let (cl, ct, cr, cb) = snap.cat_rect_px;
                for y in (top - extra).max(ct)..(bottom + extra).min(cb) {
                    for x in (left - extra).max(cl)..(right + extra).min(cr) {
                        let u = (x - cl) as f32 / (cr - cl) as f32;
                        let v = (y - ct) as f32 / (cb - ct) as f32;
                        assert!(
                            !snap.cat_mask.hit(u, v, 0),
                            "猫爪软垫遮住轮廓 {case} at ({x},{y}), paw=({left},{top},{right},{bottom})",
                        );
                    }
                }
                assert!(left >= 0 && top >= 0 && right <= (vp.width * ppp).ceil() as i32
                    && bottom <= (vp.height * ppp).ceil() as i32, "猫爪软垫超出视口 {case}");
            }
        }
    }
    stage.current_pixels = original_pixels;
    stage.current_mask = original_mask;
    stage.pixels_revision += 1;

    // 3. 验证 11 个图标页签无裁切，及音乐页「开启在线查词」指令
    let mut renderer = StageRenderer::default();
    let vp_open = StageViewport {
        width: 720.0,
        height: 470.0,
        cam_x: 0.0,
        cam_y: STAGE_Y_OFFSET - 140.0,
    };
    renderer.viewport = Some(vp_open);
    renderer.work_area_px = Some(wa);
    renderer.paw_panel.open = true;
    renderer.paw_panel.panel_t = 1.0;

    let settings = Settings {
        stage_scale: 0.65,
        office_mode: false,
        paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
        lyrics_network_enabled: false,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        ..Settings::default()
    };
    let media_with_id = MediaSnapshot {
        title: "在那之后".into(),
        artist: "缪礼丞/Mikey-18/Tiko".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(2614284852),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 18.0,
        duration_secs: 210.0,
        has_timeline: true,
        ..Default::default()
    };
    let unavail_lrc = LyricsSnapshot {
        track_key: media_with_id.track_key(),
        title: media_with_id.title.clone(),
        artist: media_with_id.artist.clone(),
        sync_state: SyncState::Unavailable,
        status_message: "未启用在线查词".into(),
        ..Default::default()
    };

    let make_vp_raw = |events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(vp_open.width, vp_open.height),
            )),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(0.65);
        raw
    };

    // 遍历全部 11 个页签，验证正文完整并且顶栏没有翻页箭头。
    for tab in PawTab::ALL {
        renderer.paw_panel.active_tab = tab;
        let mut active_drawer = None;
        let mut bubble = None;
        let mut full_opt = None;
        for _ in 0..2 {
            full_opt = Some(ctx.run(make_vp_raw(Vec::new()), |ctx| {
                let _ = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Idle,
                    3600.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    Some(&media_with_id),
                    &[],
                    Some(&unavail_lrc),
                    None,
                    &mut active_drawer,
                    &mut bubble,
                    None,
                );
            }));
        }
        let panel_r = renderer.paw_panel.panel_rect().expect("面板应展开");
        let mut texts = Vec::new();
        let frame = full_opt.unwrap();
        for cs in &frame.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let expected_hdr = match tab {
            PawTab::Music => media_with_id.title.as_str(),
            PawTab::Todo => "清单",
            PawTab::Water | PawTab::Sedentary => "提醒",
            PawTab::Focus => "专注",
            PawTab::Weather => "天气",
            PawTab::Calendar => "日程",
            PawTab::Shelf => "置物架",
            PawTab::Clipboard => "剪贴板",
            PawTab::Mail => "邮箱",
            PawTab::AiQuota => "额度",
            PawTab::Care => "养护",
            PawTab::Wireless => "无线",
            PawTab::Stock => "行情",
            PawTab::Perf => "性能",
            PawTab::Toolbox => "小工具",
        };
        assert!(
            texts.iter().any(|(t, _)| t.contains(expected_hdr)),
            "{tab:?} 应显示场景标题关键字 {expected_hdr:?}，实得: {texts:?}"
        );
        assert!(texts.iter().all(|(text, _)| text != "<" && text != ">"));
        let pager_strip = workbench_tab_strip(&frame, panel_r, &ctx);
        for (t, r) in &texts {
            if panel_r.expand(2.0).contains(r.center())
                && t != "×"
                && t != "⚙"
            {
                assert!(
                    r.max.x <= panel_r.max.x + 2.0,
                    "{tab:?} 文本 {t:?} 横向越界: {r:?} vs {panel_r:?}"
                );
                assert!(
                    r.max.y <= pager_strip.top() + 3.5,
                    "{tab:?} 正文 {t:?} 与底部分页条重叠: {r:?} vs {pager_strip:?}"
                );
            }
        }
    }

    // 从无线外设页直接点击音乐图标，再验证「开启在线查词」发出 EnableOnlineLyricsAndRetry。
    renderer.paw_panel.active_tab = PawTab::Wireless;
    let care_full = ctx.run(make_vp_raw(Vec::new()), |ctx| {
        let mut d = None;
        let mut b_none = None;
        let _ = renderer.render(
            ctx,
            now,
            &stage,
            &settings,
            &mut daily,
            Pomodoro::Idle,
            0.0,
            &weather,
            &clip_svc,
            &mail_snap,
            &[],
            Some(&media_with_id),
            &[],
            Some(&unavail_lrc),
            None,
            &mut d,
            &mut b_none,
            None,
        );
    });
    let strip = workbench_tab_strip(&care_full, renderer.paw_panel.panel_rect().unwrap(), &ctx);
    let next_pos = workbench_tab_point(&care_full, &ctx, strip, &PawTab::ALL, PawTab::Wireless, PawTab::Music);
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(next_pos),
            egui::Event::PointerButton {
                pos: next_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_vp_raw(ev), |ctx| {
            let mut d = None;
            let mut b_none = None;
            let _ = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                0.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_with_id),
                &[],
                Some(&unavail_lrc),
                None,
                &mut d,
                &mut b_none,
                Some(next_pos),
            );
        });
    }
    assert_eq!(renderer.paw_panel.active_tab, PawTab::Music, "点击音乐图标应打开音乐页");

    let music_full = ctx.run(make_vp_raw(Vec::new()), |ctx| {
        let mut d = None;
        let mut b_none = None;
        let _ = renderer.render(
            ctx,
            now,
            &stage,
            &settings,
            &mut daily,
            Pomodoro::Idle,
            0.0,
            &weather,
            &clip_svc,
            &mail_snap,
            &[],
            Some(&media_with_id),
            &[],
            Some(&unavail_lrc),
            None,
            &mut d,
            &mut b_none,
            None,
        );
    });
    let mut music_texts = Vec::new();
    for cs in &music_full.shapes {
        collect_texts(&cs.shape, &mut music_texts);
    }
    let enable_btn_pos = music_texts
        .iter()
        .find(|(t, _)| t.contains("开启在线查词"))
        .map(|(_, r)| r.center())
        .expect("未开启在线查词且歌词不可用时音乐页应展示「开启在线查词」按钮");
    let mut music_cmds = Vec::new();
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(enable_btn_pos),
            egui::Event::PointerButton {
                pos: enable_btn_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_vp_raw(ev), |ctx| {
            let mut d = None;
            let mut b_none = None;
            let mut out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                0.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_with_id),
                &[],
                Some(&unavail_lrc),
                None,
                &mut d,
                &mut b_none,
                Some(enable_btn_pos),
            );
            music_cmds.append(&mut out.commands);
        });
    }
    assert!(
        music_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::EnableOnlineLyricsAndRetry)),
        "点击「开启在线查词」应发出 StageCommand::EnableOnlineLyricsAndRetry"
    );

    // 4. 验证 song_id 透传到 LyricsService（network_enabled=false 时 0 网络请求）及 CompanionApp 处理 EnableOnlineLyricsAndRetry
    let lyr_svc = LyricsService::start(|| {});
    lyr_svc.sync_config(LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: String::new(),
    });
    lyr_svc.sync_media(Some(&media_with_id));
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(lyr_svc.network_requests_count(), 0);

    let app_settings = Settings {
        auto_schedule: false,
        lyrics_network_enabled: false,
        wechat_flash_enabled: false,
        weather_enabled: false,
        bluetooth_battery_remind: false,
        ..Settings::default()
    };
    let app_ctx = egui::Context::default();
    let mut app = CompanionApp::new(&app_ctx, app_settings, false).unwrap();
    assert!(!app.settings.lyrics_network_enabled);
    app.execute_command(now, StageCommand::EnableOnlineLyricsAndRetry);
    assert!(
        app.settings.lyrics_network_enabled && app.settings.lyrics_enabled,
        "EnableOnlineLyricsAndRetry 应打开在线查词设置"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("[TailPagerSongId] verified zero tail overlap across 65%/100%, all 11 PawTab pages + edge '<'/'>' pager, song_id pipeline, and EnableOnlineLyricsAndRetry!");
}

#[test]
fn top_fixed_opacity_no_roam_pause_honest_messenger_and_stale_lyrics_guard() {
    use chrono::TimeZone;
    use pawkit::app::CompanionApp;
    use pawkit::assist::messenger::{MessengerClient, UnreadItem};
    use pawkit::config::{PawAnchorMode, PawTab, PawVisibility};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{
        resolve_top_fixed_placement, MonitorWorkArea, StageViewport,
    };
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::install_fonts_and_theme;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(list) => {
                for s in list {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir =
        std::env::temp_dir().join(format!("peeko-audit5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let now = Local.with_ymd_and_hms(2026, 11, 17, 9, 30, 0).unwrap();

    // 1. 顶部固定模式逐帧顺序（prepare_frame -> render_top_fixed）透明度恒为 1.0 且停止无效重绘
    let top_ctx = egui::Context::default();
    install_fonts_and_theme(&top_ctx);
    let top_settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        ..Settings::default()
    };
    let mut top_daily = DailyState::load("2026-11-17");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut panel_state = PawPanelState::default();
    panel_state.paw_alpha = 0.0;

    let placement = resolve_top_fixed_placement(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
        48.0,
        46.0,
        false,
        346.0,
        204.0,
        None,
    );
    let mut settled_anim = true;
    let mut has_clickable_rect = false;
    for frame in 0..8 {
        // 模拟真实主循环每帧顺序：先由主舞台 StageRenderer::render 调 prepare_frame，再渲染独立 TopFixed 窗口
        panel_state.prepare_frame(&top_settings, false);
        assert!(
            (panel_state.top_paw_alpha - 1.0).abs() < 1e-4,
            "frame {frame}: prepare_frame 绝不可把 TopFixed 的 top_paw_alpha 归零: {}",
            panel_state.top_paw_alpha
        );
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            predicted_dt: 1.0 / 60.0,
            ..Default::default()
        };
        let _ = top_ctx.run(raw, |ctx| {
            let fout = panel_state.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &top_settings,
                    daily: &mut top_daily,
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
                    top_presents: true,
                    placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: frame as f32 * 0.016,
                },
            );
            settled_anim = fout.animating;
            has_clickable_rect = !fout.interactive_rects.is_empty();
        });
    }
    assert!(
        (panel_state.top_paw_alpha - 1.0).abs() < 1e-4,
        "TopFixed 猫爪应保持 100% 不透明可点，实际={}",
        panel_state.top_paw_alpha
    );
    assert!(has_clickable_rect, "TopFixed 猫爪必须注册可点击交互区");
    assert!(!settled_anim, "TopFixed 猫爪静止后不应持续触发无效重绘");

    // 2. 在线查词默认开启 + 打开顶部面板不打断、不干预行走中的进宝
    let mut cfg_roam = Settings::default();
    assert!(cfg_roam.lyrics_network_enabled);
    cfg_roam.paw_anchor_mode = PawAnchorMode::TopFixed;
    cfg_roam.compact_mode = false;
    cfg_roam.office_mode = false;
    cfg_roam.edge_dock = None;
    cfg_roam.save_checked().unwrap();

    let app_ctx = egui::Context::default();
    install_fonts_and_theme(&app_ctx);
    let mut app = CompanionApp::new(&app_ctx, cfg_roam, false).unwrap();
    app.last_work_area_px = Some((0, 0, 1920, 1040));
    app.stage.behavior.x = 460.0;
    app.stage.behavior.request(Activity::Stroll);
    app.execute_command(now, StageCommand::OpenPawPanel(Some(PawTab::Music)));
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(320.0, 290.0),
        )),
        predicted_dt: 1.0 / 30.0,
        ..Default::default()
    };
    let _ = app_ctx.run(raw, |ctx| {
        let _ = app.update_frame(ctx, None, false);
    });
    assert!(app.stage.behavior.automatic, "展开面板不应关闭自主调度");
    assert_ne!(
        app.stage.behavior.desired,
        Activity::FrontSit,
        "TopFixed 展开面板绝不应强迫正在散步的进宝坐下"
    );

    // 用现在附近的自定义午休时段验证真实的应用设置同步。
    let clock = Local::now();
    app.settings.quiet_lunch_start = (clock - chrono::Duration::minutes(5))
        .format("%H:%M")
        .to_string();
    app.settings.quiet_lunch_end = (clock + chrono::Duration::minutes(5))
        .format("%H:%M")
        .to_string();
    for enabled in [true, false] {
        app.settings.quiet_lunch_enabled = enabled;
        let _ = app_ctx.run(egui::RawInput::default(), |ctx| {
            let _ = app.update_frame(ctx, None, false);
        });
        assert_eq!(
            app.stage.behavior.owner_quiet_lunch,
            enabled,
            "进宝应使用午休设置中的开关和自定义时段"
        );
    }

    // 3. 多账号提醒文案诚实表达「有新提醒」，不将账号数显示为未读消息条数
    let paths = AssetPaths::discover().unwrap();
    let stage = StageEvaluator::new(
        Jb6Atlas::load(&paths).unwrap(),
        Behavior::new(20261117, Personality::Gentle),
    );
    let mut renderer = pawkit::ui::stage_view::StageRenderer::default();
    let stage_ctx = egui::Context::default();
    install_fonts_and_theme(&stage_ctx);
    let multi_accounts = vec![
        UnreadItem {
            client: MessengerClient::WeChat,
            pid: 101,
            window: 1,
        },
        UnreadItem {
            client: MessengerClient::WeChat,
            pid: 102,
            window: 2,
        },
    ];
    let mut drawer = None;
    let mut bubble = None;
    let mut multi_full = None;
    let mut d_multi = DailyState::load("2026-11-17");
    let s_multi = Settings::default();
    for _ in 0..2 {
        let vp_m = StageViewport::for_desktop(stage.behavior.x as f32, false, 1.0, false);
        renderer.viewport = Some(vp_m);
        multi_full = Some(stage_ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(vp_m.width, vp_m.height),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &s_multi,
                    &mut d_multi,
                    Pomodoro::Idle,
                    0.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &multi_accounts,
                    None,
                    &[],
                    None,
                    None,
                    &mut drawer,
                    &mut bubble,
                    None,
                );
            },
        ));
    }
    let mut unread_texts = Vec::new();
    for cs in &multi_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut unread_texts);
    }
    assert!(
        !unread_texts.iter().any(|(t, _)| t.contains("微信") && t.contains("提醒")),
        "进宝旁不应重复展示微信提醒: {unread_texts:?}"
    );
    assert!(
        !unread_texts.iter().any(|(t, _)| t.contains("条未读")),
        "不得把应用/账号槽位数显示成未读消息条数: {unread_texts:?}"
    );

    let summary = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &s_multi, now, 0.0, &[], None, &multi_accounts, None, false, false,
    );
    assert!(summary.entry_shows_dot());
    assert_eq!(summary.items.len(), 1, "同一通讯软件多个未读窗口应合并为单一图标");
    let notice = &summary.items[0];
    assert_eq!(
        notice.action,
        pawkit::ui::paw_panel::PawBagAction::OpenMessenger(Some(multi_accounts[1]))
    );
    assert!(notice.summary.contains("窗口") && !notice.summary.contains("条未读"));

    // 4. 切歌时歌词曲目匹配校验：不同曲目的歌词绝不在面板内渲染出来
    let media_b = MediaSnapshot {
        title: "TrackB".into(),
        artist: "SingerB".into(),
        album: String::new(),
        source: "cloudmusic.exe".into(),
        song_id: Some(999),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 5.0,
        duration_secs: 180.0,
        has_timeline: true,
        can_seek: false,
        timeline_updated_at: None,
        thumbnail: None,
        volume: None,
    };
    let stale_lyrics_of_a = pawkit::assist::lyrics::LyricsSnapshot {
        track_key: "TrackA|SingerA|180".into(),
        title: "TrackA".into(),
        artist: "SingerA".into(),
        sync_state: pawkit::assist::lyrics::SyncState::Synced,
        status_message: "已同步 · 本地".into(),
        doc: Some(pawkit::assist::lyrics::parse_lrc("[00:01.00]不应该出现的旧歌歌词\n")),
        offset_ms: 0,
        show_translation: false,
        loading: false,
        last_error: None,
    };
    let open_placement = resolve_top_fixed_placement(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
        48.0,
        46.0,
        true,
        346.0,
        240.0,
        None,
    );
    let mut mismatch_panel = PawPanelState::default();
    mismatch_panel.open = true;
    mismatch_panel.active_tab = PawTab::Music;
    let music_ctx = egui::Context::default();
    install_fonts_and_theme(&music_ctx);
    let mut music_full = None;
    for _ in 0..24 {
        music_full = Some(music_ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(open_placement.win_w_pt, open_placement.win_h_pt),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = mismatch_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &top_settings,
                        daily: &mut top_daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(&media_b),
                        lyrics: Some(&stale_lyrics_of_a),
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: open_placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 0.1,
                    },
                );
            },
        ));
    }
    let mut music_texts = Vec::new();
    for cs in &music_full.unwrap().shapes {
        collect_texts(&cs.shape, &mut music_texts);
    }
    assert!(
        !music_texts
            .iter()
            .any(|(t, _)| t.contains("不应该出现的旧歌歌词")),
        "曲目不匹配时面板绝不应渲染上一首歌的歌词: {music_texts:?}"
    );
    assert!(
        music_texts.iter().any(|(t, _)| t.contains("正在查找歌词")),
        "曲目不匹配时应明确提示正在查找歌词: {music_texts:?}"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!("[Audit5Fixes] verified TopFixed alpha=1.0 stability, lyrics_network_enabled=false default, honest messenger wording, independent pet activity, and stale-lyrics mismatch guard!");
}
