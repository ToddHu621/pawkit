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
    assert_eq!(PawTab::ALL.len(), 15);
    assert_eq!(PawTab::CORE_PRESET.len(), 10);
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

    let mut settings = Settings::default();
    settings.stage_scale = 0.65;
    settings.office_mode = false;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    settings.lyrics_network_enabled = false;
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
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

    let mut app_settings = Settings::default();
    app_settings.auto_schedule = false;
    app_settings.lyrics_network_enabled = false;
    app_settings.wechat_flash_enabled = false;
    app_settings.weather_enabled = false;
    app_settings.bluetooth_battery_remind = false;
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
    let mut top_settings = Settings::default();
    top_settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    top_settings.paw_visibility = PawVisibility::Always;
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

#[test]
fn paw_music_seek_volume_and_treasure_bag_events_work_end_to_end() {
    let mut settings = Settings::default();
    assert!(
        settings.paw_treasure_bag_events,
        "百宝袋事件图标切换应默认开启"
    );
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::TopFixed;
    settings.paw_default_tab = pawkit::config::PawTab::Music;
    settings.desktop_skin = pawkit::config::DesktopSkinPreset::ClassicBlack;
    settings.calendar_enabled = true;
    settings.sedentary_mins = 45;

    let now = Local::now();
    let now_unix = now.timestamp();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let daily = DailyState::default();

    // 1. 验证猫爪百宝袋优先级：日程临近 > 最新到达通讯软件 > 饮水/久坐 > 常态猫爪；多事件仅非数字圆点，不暴露敏感内容
    let unreads = vec![
        UnreadItem::unidentified(MessengerClient::Qq),
        UnreadItem::unidentified(MessengerClient::WeChat),
    ];
    let cal_imminent = pawkit::assist::calendar::CalendarSnapshot {
        status: pawkit::assist::calendar::CalendarConnectionStatus::ConnectedLocal,
        events: vec![pawkit::assist::calendar::CalendarEvent {
            uid: "evt-1".into(),
            title: "机密季度财报会：张三参会".into(),
            start_unix: now_unix + 300,
            end_unix: Some(now_unix + 3600),
            location: "3F-A".into(),
            source: pawkit::assist::calendar::CalendarSource::LocalJson,
            all_day: false,
            reminder_mins: Some(10),
            meeting_provider: Default::default(),
        }],
        ..Default::default()
    };

    let bag_cal = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        0.0,
        &[],
        Some(&cal_imminent),
        &unreads,
        Some(pawkit::ui::stage_view::BubbleKind::Hydration),
        false,
        false,
    );
    assert_eq!(bag_cal.icon, pawkit::ui::theme::PawBagIcon::Calendar);
    assert!(bag_cal.has_more_dot, "日程与微信/饮水并存时应展示非数字圆点");
    assert!(
        !bag_cal.hover_tooltip.contains("财报") && !bag_cal.hover_tooltip.contains("张三"),
        "百宝袋悬停文案绝不能泄漏会议标题: {}",
        bag_cal.hover_tooltip
    );

    let bag_msg = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        0.0,
        &[],
        None,
        &unreads,
        None,
        false,
        false,
    );
    assert_eq!(
        bag_msg.icon,
        pawkit::ui::theme::PawBagIcon::WeChat,
        "多个通讯软件未读时应切至最新到达的微信图标"
    );
    assert!(bag_msg.has_more_dot, "QQ 与微信并存时应亮起小圆点");
    assert!(
        !bag_msg.hover_tooltip.contains('2'),
        "百宝袋提示绝不应把账号数渲染成未读条数数字: {}",
        bag_msg.hover_tooltip
    );

    let bag_sedentary = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        50.0 * 60.0,
        &[],
        None,
        &[],
        None,
        false,
        true,
    );
    assert_eq!(bag_sedentary.icon, pawkit::ui::theme::PawBagIcon::Sedentary);
    assert!(!bag_sedentary.has_more_dot);

    // 关闭开关后一律恢复常态猫爪
    let mut off_settings = settings.clone();
    off_settings.paw_treasure_bag_events = false;
    let bag_disabled = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &off_settings,
        now,
        50.0 * 60.0,
        &[],
        Some(&cal_imminent),
        &unreads,
        Some(pawkit::ui::stage_view::BubbleKind::Hydration),
        false,
        false,
    );
    assert_eq!(bag_disabled.icon, pawkit::ui::theme::PawBagIcon::Paw);
    assert!(bag_disabled.items.is_empty());

    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::PawTab;
    use pawkit::shell::env_sense::MediaTransport;
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::{paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput}, stage_view::StageCommand};

    settings.lyrics_enabled = true;
    settings.paw_reduce_motion = true;
    let placement = resolve_top_paw_canvas(0.5, None, &[MonitorWorkArea {
        index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 100, primary: true,
    }]);
    let mut media = MediaSnapshot {
        title: "窗边电台".into(),
        artist: "虚拟乐团".into(),
        source: "VirtualPlayer.exe".into(),
        playing: true,
        playback_state: pawkit::shell::env_sense::MediaPlaybackState::Playing,
        position_secs: 40.0,
        duration_secs: 200.0,
        has_timeline: true,
        can_seek: true,
        volume: Some((64, false)),
        ..Default::default()
    };
    let lyrics_for = |media: &MediaSnapshot, lines: &[(f32, &str)]| LyricsSnapshot {
        track_key: media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            source_label: "虚拟音轨".into(),
            instrumental: false,
            lines: lines.iter().map(|&(time_secs, line)| LyricLine {
                time_secs, text: line.into(), translation: None,
            }).collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let lyrics = lyrics_for(&media, &[
        (38.0, "从副歌开始唱"),
        (149.9, "拖到这一句"),
        (151.0, "继续唱下一句"),
    ]);
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
    let mut daily_mut = daily;
    let mut render = |panel: &mut PawPanelState, media: &MediaSnapshot, lyrics: &LyricsSnapshot,
                      events: Vec<egui::Event>, cursor, pointer_pressed, pointer_down| {
        let mut output = PawFrameOutput::default();
        let frame = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            events,
            ..Default::default()
        }, |ctx| {
            output = panel.render_top_fixed(ctx, TopFixedPawInput {
                now, settings: &settings, daily: &mut daily_mut, pomo: Pomodoro::Idle,
                sedentary_secs: 0.0, weather: &weather, clip_svc: &clip_svc, recent_otps: &[],
                media: Some(media), lyrics: Some(lyrics), calendar: None, unreads: &unreads,
                active_bubble_kind: None, gesture_owns_click: false, is_top_fixed_mode: true,
                top_presents: true, placement, cursor_in_window: cursor, pointer_pressed,
                pointer_down, dt_anim: 1.0 / 60.0, life_time: 1.0,
            });
        });
        (frame, output)
    };
    let pointer_button = |pos, pressed| vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        },
    ];
    let visible_text = |frame: &egui::FullOutput| {
        let mut visible = Vec::new();
        for shape in &frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, bounds)| {
                shape.clip_rect.expand(0.8).contains_rect(*bounds)
            }));
        }
        visible
    };
    let has_text = |frame: &egui::FullOutput, label: &str| {
        visible_text(frame).iter().any(|(text, _)| text == label)
    };
    let transport = |output: PawFrameOutput| -> Vec<MediaTransport> {
        output.commands.into_iter().filter_map(|command| match command {
            StageCommand::MediaControl(control) => Some(control),
            _ => None,
        }).collect()
    };

    for _ in 0..2 {
        render(&mut panel, &media, &lyrics, vec![], None, false, false);
    }
    let (frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&frame, "从副歌开始唱"));
    assert!(!has_text(&frame, "百宝袋提醒"));
    let visible = visible_text(&frame);
    let elapsed = visible.iter().find(|(text, _)| text == "00:40").unwrap_or_else(|| {
        let raw = frame.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((text.galley.text(), text.visual_bounding_rect(), shape.clip_rect)),
            _ => None,
        }).collect::<Vec<_>>();
        panic!("播放时间应完整显示，文字={raw:?}");
    }).1;
    let rail_color = pawkit::ui::theme::DesktopSkinPalette::classic_black().rail_track;
    let rail = frame.shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Rect(shape)
            if shape.fill == rail_color
                && shape.rect.width() > 150.0
                && shape.rect.center().y < elapsed.center().y => Some(shape.rect),
        _ => None,
    }).expect("玄墨纯黑主题的进度条应显示在时间上方");
    let seek_y = rail.center().y - 9.0;
    let seek_start = egui::pos2(rail.left() + rail.width() * 0.2, seek_y);
    let seek_end = egui::pos2(rail.left() + rail.width() * 0.75, seek_y);
    render(&mut panel, &media, &lyrics, pointer_button(seek_start, true), Some(seek_start), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, vec![egui::Event::PointerMoved(seek_end)], Some(seek_end), false, true,
    );
    assert!(transport(commands).is_empty(), "拖动期间只预览");
    let (preview, _) = render(&mut panel, &media, &lyrics, vec![], Some(seek_end), false, true);
    assert!(has_text(&preview, "拖到这一句"), "拖动时歌词应跟随预览位置");
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(seek_end, false), Some(seek_end), false, false,
    );
    let controls = transport(commands);
    let &[MediaTransport::Seek(seek_secs)] = controls.as_slice() else {
        panic!("松手应只提交一次 Seek: {controls:?}");
    };
    assert!((seek_secs - 150.0).abs() < 0.1);
    media.position_secs = seek_secs;
    let (ack, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&ack, "拖到这一句"));
    media.position_secs = seek_secs + 1.3;
    let (progressed, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&progressed, "继续唱下一句"), "播放器确认跳转后不应继续锁在预览歌词上");

    let volume = visible_text(&progressed).into_iter().find(|(text, _)| text == "64%")
        .expect("音量控件应完整显示").1.center();
    for pressed in [true, false] {
        render(&mut panel, &media, &lyrics, pointer_button(volume, pressed), Some(volume), pressed, pressed);
    }
    assert!(panel.music_volume_open);
    let (volume_frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    let text = visible_text(&volume_frame);
    let mute = text.iter().find(|(text, _)| text == "静音").expect("静音按钮应完整显示").1.center();
    let bottom_pct = text.iter().filter(|(text, _)| text == "64%")
        .map(|(_, bounds)| *bounds)
        .max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    assert!(bottom_pct.center().y > volume.y);
    let slider = egui::pos2(mute.x + (bottom_pct.left() - mute.x) * 0.85, mute.y);
    render(&mut panel, &media, &lyrics, pointer_button(slider, true), Some(slider), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(slider, false), Some(slider), false, false,
    );
    let controls = transport(commands);
    let &[MediaTransport::SetVolume(percent)] = controls.as_slice() else {
        panic!("音量滑条应发送 SetVolume: {controls:?}");
    };
    assert!((70..=100).contains(&percent));
    media.volume = Some((percent, false));
    let (new_volume, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&new_volume, &format!("{percent}%")));
    render(&mut panel, &media, &lyrics, pointer_button(mute, true), Some(mute), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(mute, false), Some(mute), false, false,
    );
    assert_eq!(transport(commands), [MediaTransport::SetMute(true)]);

    let (frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    let vis_texts = visible_text(&frame);
    let lyric_btn_r = vis_texts
        .iter()
        .find(|(t, _)| t == "歌词")
        .expect("歌词按钮应正常显示")
        .1;
    assert!(!has_text(&frame, "岛上歌词"));
    fn collect_transport_paths(
        shape: &egui::Shape,
        min_x: f32,
        max_x: f32,
        row_y: f32,
        out: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Path(path) => {
                let b = path.visual_bounding_rect();
                if (b.center().y - row_y).abs() < 10.0
                    && b.center().x > min_x
                    && b.center().x < max_x
                {
                    out.push(b);
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_transport_paths(s, min_x, max_x, row_y, out);
                }
            }
            _ => {}
        }
    }
    let mut transport_paths = Vec::new();
    for cs in &frame.shapes {
        collect_transport_paths(
            &cs.shape,
            lyric_btn_r.right() + 6.0,
            volume.x - 28.0,
            lyric_btn_r.center().y,
            &mut transport_paths,
        );
    }
    let next = transport_paths
        .iter()
        .max_by(|a, b| a.center().x.total_cmp(&b.center().x))
        .expect("下一首纯矢量播控按钮应正常显示")
        .center();
    render(&mut panel, &media, &lyrics, pointer_button(next, true), Some(next), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(next, false), Some(next), false, false,
    );
    assert_eq!(transport(commands), [MediaTransport::Next]);
    media.title = "下一站下雨".into();
    media.position_secs = 8.0;
    let (switching, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&switching, "下一站下雨"));
    assert!(!has_text(&switching, "继续唱下一句"));
    let new_lyrics = lyrics_for(&media, &[(4.0, "雨滴落在窗上")]);
    let (switched, output) = render(&mut panel, &media, &new_lyrics, vec![], None, false, false);
    assert!(has_text(&switched, "雨滴落在窗上"));

    assert!(panel.open, "音乐面板保持展开");
    let sidebar = output.interactive_rects.into_iter()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .filter(|rect| rect.height() > 100.0)
        .expect("音乐面板应提供可点击区域");
    assert!(!switched.shapes.iter().any(|shape| match &shape.shape {
        egui::Shape::Rect(rect) => rect.rect.width() <= 14.0
            && rect.rect.height() > 26.0
            && (0.0..=16.0).contains(&(sidebar.right() - rect.rect.right()))
            && sidebar.contains_rect(rect.rect),
        _ => false,
    }), "展开音量后右侧不应出现滚动条");
}

#[test]
fn top_capsule_hover_expand_no_tooltips_single_line_lyrics_and_compact_tabs() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::install_fonts_and_theme;

    fn collect_texts_rec(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts_rec(s, out);
                }
            }
            _ => {}
        }
    }

    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 19, 10, 20, 0)
        .single()
        .unwrap();
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let mut settings = Settings::default();
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_enabled_tabs = PawTab::ALL.to_vec();
    settings.paw_default_tab = PawTab::Music;
    settings.food.opened_date = "2026-11-18".into();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);

    let mut panel = PawPanelState::default();
    panel.top_capsule_morph_t = Some(1.0);

    // 1. 悬停顶栏胶囊超过 0.11s 自动展开面板，且全程零字幕提示（无「单击展开面板」「右键菜单」）
    let place = resolve_top_paw_canvas(settings.paw_top_x, settings.paw_top_monitor, &monitors);
    let mut last_texts = Vec::new();
    let mut hit_heights = Vec::new();
    for step in 0..28 {
        let hover_pt = egui::pos2(place.paw_center_x_in_win, place.paw_center_y_in_win);
        let mut hit_height = 0.0_f32;
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                events: vec![egui::Event::PointerMoved(hover_pt)],
                ..Default::default()
            },
            |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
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
                        placement: place,
                        cursor_in_window: Some(hover_pt),
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
                hit_height = out.interactive_rects.iter().map(|r| r.height()).fold(0.0, f32::max);
                let blank = egui::pos2(hover_pt.x, place.win_h_pt - 3.0);
                assert!(out.interactive_rects.iter().all(|rect| !rect.contains(blank)));
            },
        );
        hit_heights.push(hit_height);
        last_texts.clear();
        for cs in &full.shapes {
            collect_texts_rec(&cs.shape, &mut last_texts);
        }
        assert!(
            !last_texts.iter().any(|t| t.contains("单击展开面板") || t.contains("右键菜单")),
            "悬停顶栏胶囊绝不渲染白色浮动字幕提示: {last_texts:?}"
        );
    }
    assert!(
        panel.open && panel.opened_by_hover,
        "鼠标放在顶栏胶囊上超过 110ms 后应自动展开面板"
    );

    // 2. 鼠标移出面板区域超过 0.22s 后自动收起回胶囊
    let compact_height = hit_heights[3];
    let expanded_height = *hit_heights.last().unwrap();
    assert!(compact_height > 25.0 && expanded_height > compact_height + 28.0);
    assert!(hit_heights.iter().any(|&height| {
        height > compact_height + 8.0 && height < expanded_height - 8.0
    }), "the panel becomes clickable as its visible outline grows");
    for step in 28..52 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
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
                        placement: place,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
            },
        );
    }
    assert!(!panel.open, "鼠标离开自动展开的面板后应平滑收起");

    // 3. 音乐页仅展示单行当前高亮歌词（不渲染上一句/下一句/全文歌词按钮），且各分页紧凑不臃肿
    let media = MediaSnapshot {
        title: "冻结".into(),
        artist: "林俊杰".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(108914),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 38.0,
        duration_secs: 288.0,
        has_timeline: true,
        volume: Some((96, false)),
        ..Default::default()
    };
    let synced_lrc = LyricsSnapshot {
        track_key: media.track_key(),
        title: media.title.clone(),
        artist: media.artist.clone(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "网易云".into(),
            lines: vec![
                LyricLine {
                    time_secs: 32.0,
                    text: "你说话不爱说第二遍".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 37.0,
                    text: "但偏在情人节那一夜".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 43.0,
                    text: "给我你心爱的项链".into(),
                    translation: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
    panel.panel_t = 1.0;
    let mut music_texts = Vec::new();
    let mut music_rect = egui::Rect::NOTHING;
    let mut volume_control_visible = false;
    for step in 54..58 {
        let vp = panel.desired_floating_viewport_pt(true, 1.0);
        let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
        let place = resolve_top_fixed_placement(
            settings.paw_top_x,
            settings.paw_top_monitor,
            &monitors,
            vp.x,
            vp.y,
            panel.open,
            p_sz.x,
            p_sz.y,
            Some(1.0),
        );
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                ..Default::default()
            },
            |ctx| {
                let fout = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: Some(&synced_lrc),
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: place,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
                music_rect = fout
                    .interactive_rects
                    .into_iter()
                    .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                    .unwrap_or(egui::Rect::NOTHING);
            },
        );
        music_texts.clear();
        volume_control_visible = full.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text().contains("96%")
                    && shape.clip_rect.expand(0.8).contains_rect(text.visual_bounding_rect()))
        });
        for cs in &full.shapes {
            collect_texts_rec(&cs.shape, &mut music_texts);
        }
    }
    assert!(volume_control_visible, "音乐页底部的音量控件应完整可见，面板 {music_rect:?}，已渲染文字 {music_texts:?}");
    assert!(
        music_texts.iter().any(|t| t.contains("但偏在情人节那一夜")),
        "音乐页应展示当前正在唱的那一行歌词: {music_texts:?}"
    );
    assert!(
        !music_texts.iter().any(|t| t.contains("你说话不爱说第二遍"))
            && !music_texts.iter().any(|t| t.contains("给我你心爱的项链"))
            && !music_texts.iter().any(|t| t.contains("展开歌词") || t.contains("全文歌词"))
            && !music_texts.iter().any(|t| t == "×"),
        "音乐页歌词优化后应仅展示单行，不渲染上下句、展开全文按钮与右上角 × 关闭钮: {music_texts:?}"
    );
    assert!(
        music_rect.is_positive() && music_rect.height() <= 226.0 && music_rect.width() <= 452.0,
        "音乐页整体尺寸应契合 419pt 灵动岛黄金比例: {music_rect:?}"
    );

    // 4. 校验其他核心页面高度均已大幅精简去臃肿
    let mut t_sec = 2.0_f64;
    for tab in [PawTab::Todo, PawTab::Water, PawTab::Focus, PawTab::Sedentary] {
        panel.open_with_tab(Some(tab), PawTab::Music);
        panel.panel_t = 1.0;
        let mut r = egui::Rect::NOTHING;
        for _ in 0..4 {
            t_sec += 0.025;
            let vp = panel.desired_floating_viewport_pt(true, 1.0);
            let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
            let place = resolve_top_fixed_placement(
                settings.paw_top_x,
                settings.paw_top_monitor,
                &monitors,
                vp.x,
                vp.y,
                panel.open,
                p_sz.x,
                p_sz.y,
                Some(1.0),
            );
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(place.win_w_pt, place.win_h_pt),
                    )),
                    time: Some(t_sec),
                    ..Default::default()
                },
                |ctx| {
                    let fout = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 900.0,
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
                            placement: place,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.025,
                            life_time: t_sec as f32,
                        },
                    );
                    r = fout
                        .interactive_rects
                        .into_iter()
                        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                        .unwrap_or(egui::Rect::NOTHING);
                },
            );
        }
        assert!(
            r.is_positive() && r.height() <= 184.0 && r.width() <= 452.0,
            "{tab:?} 页面尺寸应契合 419pt 灵动岛紧凑比例: {r:?}"
        );
    }

    // 5. 校验展开态面板严格仅支持按住左上角百宝袋球拖拽脱离顶栏（顶栏空白区不得误触拖动），且右键可呼出「回到进宝身边」
    use pawkit::shell::paw_physics::{GestureOutcome, PawGestureState, PawPressKind};
    use std::time::Instant;

    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    panel.panel_t = 1.0;
    t_sec += 0.05;
    let vp = panel.desired_floating_viewport_pt(true, 1.0);
    let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
    let place = resolve_top_fixed_placement(
        settings.paw_top_x,
        settings.paw_top_monitor,
        &monitors,
        vp.x,
        vp.y,
        panel.open,
        p_sz.x,
        p_sz.y,
        Some(1.0),
    );
    // 先跑一帧让面板布局稳定获取顶栏位置
    let mut open_rect = egui::Rect::NOTHING;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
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
                    placement: place,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            open_rect = fout
                .interactive_rects
                .into_iter()
                .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                .unwrap_or(egui::Rect::NOTHING);
        },
    );
    assert!(open_rect.is_positive());

    // 按压展开态顶栏空白居中区不得触发拖动锚点
    let blank_hdr_pt = egui::pos2(open_rect.center().x, open_rect.min.y + 3.0);
    t_sec += 0.025;
    let mut blank_pressed_center = None;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(blank_hdr_pt),
                egui::Event::PointerButton {
                    pos: blank_hdr_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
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
                    placement: place,
                    cursor_in_window: Some(blank_hdr_pt),
                    pointer_pressed: true,
                    pointer_down: true,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            blank_pressed_center = fout.paw_pressed_center_win;
        },
    );
    assert!(
        blank_pressed_center.is_none(),
        "展开面板顶栏空白居中区按下左键不得触发百宝袋拖拽锚点"
    );
    t_sec += 0.025;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(blank_hdr_pt),
                egui::Event::PointerButton {
                    pos: blank_hdr_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let _ = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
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
                    placement: place,
                    cursor_in_window: Some(blank_hdr_pt),
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
        },
    );

    // 严格从左上角百宝袋球按压起手拖拽
    let grab_pt = egui::pos2(open_rect.left() + 24.0, open_rect.top() + 19.0);
    t_sec += 0.025;
    let mut pressed_center = None;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(grab_pt),
                egui::Event::PointerButton {
                    pos: grab_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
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
                    placement: place,
                    cursor_in_window: Some(grab_pt),
                    pointer_pressed: true,
                    pointer_down: true,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            pressed_center = fout.paw_pressed_center_win;
            assert_eq!(fout.paw_pressed_kind, Some(PawPressKind::Primary));
        },
    );
    let c_win = pressed_center.expect("展开面板左上角百宝袋球按下左键应触发百宝袋拖拽锚点");
    let mut gesture = PawGestureState::default();
    let t0 = Instant::now();
    let paw_px = (
        place.win_x_px + c_win.x.round() as i32,
        place.win_y_px + c_win.y.round() as i32,
    );
    let press_px = (
        place.win_x_px + grab_pt.x.round() as i32,
        place.win_y_px + grab_pt.y.round() as i32,
    );
    let _ = gesture.begin_press_button(
        press_px,
        paw_px,
        PawAnchorMode::TopFixed,
        monitors[0],
        PawPressKind::Primary,
        t0,
    );
    // 向下拖动 90px 超过脱离顶边阈值：立即进入 EnteredDrag 收起面板并平滑变形为自由百宝球
    let o1 = gesture.tick_buttons(
        t0 + std::time::Duration::from_millis(32),
        0.032,
        Some((press_px.0, press_px.1 + 90)),
        true,
        false,
        false,
        &monitors,
        None,
        false,
    );
    assert_eq!(o1, GestureOutcome::EnteredDrag);
    panel.close();
    let _ = gesture.tick_buttons(
        t0 + std::time::Duration::from_millis(64),
        0.032,
        Some((press_px.0, press_px.1 + 120)),
        true,
        false,
        false,
        &monitors,
        None,
        false,
    );
    assert!(
        gesture.top_capsule_morph_t(true) < 0.25,
        "从展开面板顶栏下拉超过阈值后应顺利脱离顶栏恢复圆球形态"
    );

    // 验证展开态下右键点击面板顶栏可正常弹出「回到进宝身边」菜单
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    panel.panel_t = 1.0;
    panel.show_context_menu = true;
    let mut menu_texts = Vec::new();
    for i in 0..2 {
        t_sec += 0.025;
        let ev = if i == 0 {
            vec![egui::Event::PointerButton {
                pos: grab_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            Vec::new()
        };
        let full_menu = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(t_sec),
                events: ev,
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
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
                        placement: place,
                        cursor_in_window: Some(grab_pt),
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: t_sec as f32,
                    },
                );
            },
        );
        menu_texts.clear();
        for cs in &full_menu.shapes {
            collect_texts_rec(&cs.shape, &mut menu_texts);
        }
    }
    assert!(
        menu_texts.iter().any(|t| t.contains("回到进宝身边")),
        "展开面板状态下右键菜单应完整渲染「回到进宝身边」: {menu_texts:?}"
    );
}

#[test]
fn collapsed_music_fits_measured_text_and_times_long_lyric_segments() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::{PawAnchorMode, PawMusicBarMode, PawTab};
    use pawkit::shell::env_sense::MediaSnapshot;
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    let now = Local.with_ymd_and_hms(2026, 11, 22, 23, 12, 0).unwrap();
    let mut daily = DailyState::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let placement = resolve_top_paw_canvas(0.96, None, &[MonitorWorkArea {
        index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 150, primary: true,
    }]);
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_music_bar_mode: PawMusicBarMode::SingleLineLyric,
        paw_default_tab: PawTab::Music,
        paw_reduce_motion: true,
        lyrics_enabled: true,
        ..Default::default()
    };
    let mut media = MediaSnapshot {
        title: "今晚有风".into(),
        artist: "窗边乐团".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        has_timeline: true,
        duration_secs: 100.0,
        position_secs: 8.0,
        ..Default::default()
    };
    let normal = "把整句唱给窗边的小猫和晚风";
    let long = "开头的这一段会先出现，然后我们沿着窗前的道路慢慢往前走，穿过安静的小巷和明亮的大街，再把这首歌唱给每一个认真听歌的人，直到能看到完整的末尾";
    let snapshot = LyricsSnapshot {
        track_key: media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "fixture".into(),
            lines: vec![
                LyricLine { time_secs: 0.0, text: normal.into(), translation: None },
                LyricLine { time_secs: 10.0, text: long.into(), translation: None },
                LyricLine { time_secs: 22.0, text: "第三句".into(), translation: None },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut render = |settings: &Settings, media: &MediaSnapshot, lyrics: Option<&LyricsSnapshot>| {
        let mut capsule = egui::Rect::NOTHING;
        let frame = ctx.run(
            egui::RawInput { screen_rect: Some(bounds), ..Default::default() },
            |ctx| {
                let out = panel.render_top_fixed(ctx, TopFixedPawInput {
                    now, settings, daily: &mut daily, pomo: Pomodoro::Idle, sedentary_secs: 0.0,
                    weather: &weather, clip_svc: &clip_svc, recent_otps: &[],
                    media: Some(media), lyrics, calendar: None, unreads: &[],
                    active_bubble_kind: None, gesture_owns_click: false, is_top_fixed_mode: true,
                    top_presents: true, placement, cursor_in_window: None, pointer_pressed: false,
                    pointer_down: false, dt_anim: 0.016, life_time: 1.0,
                });
                capsule = out.interactive_rects.into_iter()
                    .max_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
            },
        );
        let mut visible = Vec::new();
        for shape in frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, rect)| shape.clip_rect.expand(0.8).contains_rect(*rect)));
        }
        (capsule, visible.into_iter().map(|(text, _)| text).collect::<Vec<_>>())
    };
    render(&settings, &media, Some(&snapshot));
    let (original_bounds, first) = render(&settings, &media, Some(&snapshot));
    assert!(first.iter().any(|text| text == normal), "{first:?}");
    assert!(bounds.contains_rect(original_bounds));

    let mut segments = Vec::new();
    for tick in 0..120 {
        media.position_secs = 10.0 + (f64::from(tick) + 0.5) / 10.0;
        let (segment_bounds, visible) = render(&settings, &media, Some(&snapshot));
        assert_eq!(original_bounds, segment_bounds, "分段时胶囊位置和宽度应稳定");
        let segment = visible.into_iter()
            .find(|text| !text.is_empty() && long.contains(text.as_str()))
            .expect("超长歌词分段应完整显示");
        if segments.last() != Some(&segment) {
            segments.push(segment);
        }
    }
    assert!(segments.len() > 1, "超长歌词应分段");
    assert_eq!(segments.concat(), long, "从开头播到结尾应能读完每一段");

    settings.paw_music_bar_mode = PawMusicBarMode::LyricOrTitle;
    media.title = "新歌已切换".into();
    let (_, switched) = render(&settings, &media, Some(&snapshot));
    assert!(switched.iter().any(|text| text == "新歌已切换"), "{switched:?}");
    assert!(switched.iter().all(|text| !text.ends_with("完整的末尾")));
}

#[test]
fn music_timeline_seek_fast_drag_timestamp_guard_and_readonly_hover_hint() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaTransport};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::{
        paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput},
        stage_view::StageCommand,
    };

    fn collect_circles_rec(shape: &egui::Shape, out: &mut Vec<(egui::Pos2, f32)>) {
        match shape {
            egui::Shape::Circle(c) => out.push((c.center, c.radius)),
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_circles_rec(s, out);
                }
            }
            _ => {}
        }
    }

    let mut settings = Settings::default();
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = PawAnchorMode::TopFixed;
    settings.paw_default_tab = PawTab::Music;
    settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
    settings.lyrics_enabled = true;
    settings.paw_reduce_motion = true;

    let now = Local::now();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let mut daily = DailyState::default();
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);

    let mut render = |panel: &mut PawPanelState,
                      media: &MediaSnapshot,
                      events: Vec<egui::Event>,
                      cursor: Option<egui::Pos2>,
                      pointer_pressed: bool,
                      pointer_down: bool| {
        let mut output = PawFrameOutput::default();
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                output = panel.render_top_fixed(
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
                        media: Some(media),
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
            },
        );
        (frame, output)
    };
    let pointer_button = |pos: egui::Pos2, pressed: bool| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let visible_text = |frame: &egui::FullOutput| {
        let mut visible = Vec::new();
        for shape in &frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, bounds)| {
                shape.clip_rect.expand(0.8).contains_rect(*bounds)
            }));
        }
        visible
    };
    let transport = |output: PawFrameOutput| -> Vec<MediaTransport> {
        output
            .commands
            .into_iter()
            .filter_map(|command| match command {
                StageCommand::MediaControl(control) => Some(control),
                _ => None,
            })
            .collect()
    };

    // 1. can_seek == true：首帧按下立即吸附预览、两帧快拖（press -> move+release）不丢 Seek、单击正常 Seek、拖时间戳区不触发切歌/音量手势
    let seekable = MediaSnapshot {
        title: "窗边电台".into(),
        artist: "虚拟乐团".into(),
        source: "Spotify.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 40.0,
        duration_secs: 200.0,
        has_timeline: true,
        can_seek: true,
        volume: Some((64, false)),
        ..Default::default()
    };
    for _ in 0..2 {
        render(&mut panel, &seekable, vec![], None, false, false);
    }
    let (base_frame, _) = render(&mut panel, &seekable, vec![], None, false, false);
    let base_texts = visible_text(&base_frame);
    let elapsed_rect = base_texts
        .iter()
        .find(|(t, _)| t == "00:40")
        .expect("应显示当前播放时间 00:40")
        .1;
    assert!(
        base_texts.iter().any(|(t, _)| t == "-02:40"),
        "应显示剩余时间 -02:40"
    );
    let rail_color = pawkit::ui::theme::DesktopSkinPalette::classic_black().rail_track;
    let rail = base_frame
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape)
                if shape.fill == rail_color
                    && shape.rect.width() > 150.0
                    && shape.rect.center().y < elapsed_rect.center().y =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("应绘制进度轨");
    let mut seekable_circles = Vec::new();
    for clipped in &base_frame.shapes {
        collect_circles_rec(&clipped.shape, &mut seekable_circles);
    }
    assert!(
        seekable_circles.iter().any(|&(c, r)| {
            (c.y - rail.center().y).abs() < 4.0
                && c.x >= rail.left() - 6.0
                && c.x <= rail.right() + 6.0
                && r <= 6.0
        }),
        "可调进度会话应在进度条上绘制交互圆点手柄"
    );

    // 1a) 快速 2 帧拖拽：第 1 帧在 30% (01:00) 按下立即预览，第 2 帧移动到 80% (02:40) 并松手，绝不丢 Seek
    let fast_start = egui::pos2(rail.left() + rail.width() * 0.30, rail.center().y);
    let fast_end = egui::pos2(rail.left() + rail.width() * 0.80, rail.center().y);
    let (press_frame, press_out) = render(
        &mut panel,
        &seekable,
        pointer_button(fast_start, true),
        Some(fast_start),
        true,
        true,
    );
    assert!(
        transport(press_out).is_empty(),
        "按下当帧仅预览，松手时再提交 Seek"
    );
    assert!(
        visible_text(&press_frame).iter().any(|(t, _)| t == "01:00"),
        "按下当帧应立即吸附并预览 01:00"
    );
    let (_, fast_release_out) = render(
        &mut panel,
        &seekable,
        pointer_button(fast_end, false),
        Some(fast_end),
        false,
        false,
    );
    let fast_controls = transport(fast_release_out);
    let &[MediaTransport::Seek(fast_secs)] = fast_controls.as_slice() else {
        panic!("两帧快拖松手必须提交一次 Seek，实得: {fast_controls:?}");
    };
    assert!(
        (fast_secs - 160.0).abs() < 1.0,
        "快拖目标应落在 160s 附近，实得: {fast_secs}"
    );

    // 1b) 单击进度条 50% (01:40)
    let click_pt = egui::pos2(rail.left() + rail.width() * 0.50, rail.center().y);
    let (_, click_down_out) = render(
        &mut panel,
        &seekable,
        pointer_button(click_pt, true),
        Some(click_pt),
        true,
        true,
    );
    assert!(transport(click_down_out).is_empty());
    let (_, click_up_out) = render(
        &mut panel,
        &seekable,
        pointer_button(click_pt, false),
        Some(click_pt),
        false,
        false,
    );
    let click_controls = transport(click_up_out);
    let &[MediaTransport::Seek(click_secs)] = click_controls.as_slice() else {
        panic!("单击进度条应提交一次 Seek，实得: {click_controls:?}");
    };
    assert!(
        (click_secs - 100.0).abs() < 1.0,
        "单击 50% 应跳到 100s 附近，实得: {click_secs}"
    );

    // 1c) 在时间码区域横向拖曳不得触发卡片滑动切歌（Next/Prev）或音量调整
    let ts_start = egui::pos2(elapsed_rect.center().x, elapsed_rect.center().y);
    let ts_mid = egui::pos2(ts_start.x + 48.0, ts_start.y);
    let ts_end = egui::pos2(ts_start.x + 84.0, ts_start.y);
    let mut ts_cmds = Vec::new();
    let (_, o1) = render(
        &mut panel,
        &seekable,
        pointer_button(ts_start, true),
        Some(ts_start),
        true,
        true,
    );
    ts_cmds.extend(transport(o1));
    let (_, o2) = render(
        &mut panel,
        &seekable,
        vec![egui::Event::PointerMoved(ts_mid)],
        Some(ts_mid),
        false,
        true,
    );
    ts_cmds.extend(transport(o2));
    let (_, o3) = render(
        &mut panel,
        &seekable,
        pointer_button(ts_end, false),
        Some(ts_end),
        false,
        false,
    );
    ts_cmds.extend(transport(o3));
    assert!(
        ts_cmds.is_empty(),
        "点击或拖动时间码条绝不应触发切歌或调音量手势，实得: {ts_cmds:?}"
    );

    // 2. can_seek == false（例如原版网易云）：只读进度条无圆点、点击/拖动零指令、悬停时在时间码中缝展示「暂不支持外部调进度」且零重叠零越界
    let readonly = MediaSnapshot {
        title: "山海有归期".into(),
        artist: "网易歌手".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 126.0,
        duration_secs: 174.0,
        has_timeline: true,
        can_seek: false,
        volume: Some((64, false)),
        ..Default::default()
    };
    render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerGone],
        None,
        false,
        false,
    );
    for _ in 0..2 {
        render(&mut panel, &readonly, vec![], None, false, false);
    }
    let (ro_idle_frame, _) = render(&mut panel, &readonly, vec![], None, false, false);
    let ro_idle_texts = visible_text(&ro_idle_frame);
    let ro_elapsed = ro_idle_texts
        .iter()
        .find(|(t, _)| t == "02:06")
        .expect("只读模式应显示 02:06")
        .1;
    let ro_remain = ro_idle_texts
        .iter()
        .find(|(t, _)| t == "-00:48")
        .expect("只读模式应显示 -00:48")
        .1;
    assert!(
        !ro_idle_texts
            .iter()
            .any(|(t, _)| t.contains("暂不支持外部调进度")),
        "未悬停时不应显示只读提示文案"
    );
    let ro_rail = ro_idle_frame
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape)
                if shape.fill == rail_color
                    && shape.rect.width() > 150.0
                    && shape.rect.center().y < ro_elapsed.center().y =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("只读模式应绘制进度底轨");
    let mut ro_circles = Vec::new();
    for clipped in &ro_idle_frame.shapes {
        collect_circles_rec(&clipped.shape, &mut ro_circles);
    }
    assert!(
        !ro_circles.iter().any(|&(c, r)| {
            (c.y - ro_rail.center().y).abs() < 4.0
                && c.x >= ro_rail.left() - 6.0
                && c.x <= ro_rail.right() + 6.0
                && r <= 6.0
        }),
        "不可调进度的只读进度条不应绘制圆点拖动手柄"
    );

    // 悬停只读进度条：不切手型/抓取光标，并在左右时间码之间居中渲染「暂不支持外部调进度」
    let hover_pt = ro_rail.center();
    let (ro_hover_frame, ro_hover_out) = render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerMoved(hover_pt)],
        Some(hover_pt),
        false,
        false,
    );
    assert_ne!(
        ro_hover_frame.platform_output.cursor_icon,
        egui::CursorIcon::PointingHand,
        "只读进度条悬停不得显示手型光标"
    );
    assert_ne!(
        ro_hover_frame.platform_output.cursor_icon,
        egui::CursorIcon::Grabbing,
        "只读进度条悬停不得显示抓取光标"
    );
    let ro_hover_texts = visible_text(&ro_hover_frame);
    let hint_rect = ro_hover_texts
        .iter()
        .find(|(t, _)| t == "暂不支持外部调进度")
        .unwrap_or_else(|| {
            panic!(
                "只读进度条悬停应在画布中展示「暂不支持外部调进度」，实得: {ro_hover_texts:?}"
            )
        })
        .1;
    let card_panel = ro_hover_out
        .interactive_rects
        .iter()
        .copied()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("音乐面板交互区");
    assert!(
        card_panel.contains_rect(hint_rect),
        "提示文案不得越出面板: {hint_rect:?} vs {card_panel:?}"
    );
    assert!(
        hint_rect.left() > ro_elapsed.right() + 1.0 && hint_rect.right() < ro_remain.left() - 1.0,
        "提示文案应严格位于左右时间码之间零重叠: elapsed={ro_elapsed:?}, hint={hint_rect:?}, remain={ro_remain:?}"
    );

    // 在只读进度条上点击并横向拖曳：零 Seek、零切歌、零调音量
    let ro_drag_start = egui::pos2(ro_rail.left() + ro_rail.width() * 0.25, ro_rail.center().y);
    let ro_drag_mid = egui::pos2(ro_rail.left() + ro_rail.width() * 0.55, ro_rail.center().y);
    let ro_drag_end = egui::pos2(ro_rail.left() + ro_rail.width() * 0.85, ro_rail.center().y);
    let mut ro_cmds = Vec::new();
    let (_, ro1) = render(
        &mut panel,
        &readonly,
        pointer_button(ro_drag_start, true),
        Some(ro_drag_start),
        true,
        true,
    );
    ro_cmds.extend(transport(ro1));
    let (_, ro2) = render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerMoved(ro_drag_mid)],
        Some(ro_drag_mid),
        false,
        true,
    );
    ro_cmds.extend(transport(ro2));
    let (_, ro3) = render(
        &mut panel,
        &readonly,
        pointer_button(ro_drag_end, false),
        Some(ro_drag_end),
        false,
        false,
    );
    ro_cmds.extend(transport(ro3));
    assert!(
        ro_cmds.is_empty(),
        "只读进度条点击/拖动绝不应发出 Seek 或切歌指令，实得: {ro_cmds:?}"
    );
}
