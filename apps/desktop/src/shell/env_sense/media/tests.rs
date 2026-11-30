use super::super::is_desktop_wallpaper_process;
use super::*;
use pawkit_core::net::parse_proxy_server_str;

#[test]
fn video_sessions_and_wallpaper_processes_are_filtered_accurately() {
    assert!(is_desktop_wallpaper_process("wallpaper64.exe"));
    assert!(is_desktop_wallpaper_process("Lively.exe"));
    assert!(!is_desktop_wallpaper_process("Cyberpunk2077.exe"));

    assert!(is_likely_video_title_or_source(
        "猫咪合集_哔哩哔哩_bilibili",
        "UP主",
        "",
        "msedge.exe",
        Some(1)
    ));
    assert!(is_likely_video_title_or_source(
        "教程视频",
        "",
        "",
        "chrome.exe",
        Some(2)
    ));
    assert!(!is_likely_video_title_or_source(
        "晴天",
        "周杰伦",
        "叶惠美",
        "QQMusic.exe",
        Some(1)
    ));
}

#[test]
fn media_timeline_extrapolates_when_playing_and_freezes_when_paused() {
    let missing = MediaSnapshot {
        title: "Track".into(),
        has_timeline: false,
        ..Default::default()
    };
    assert_eq!(missing.current_position_secs(), None);
    assert_eq!(missing.progress_fraction(), None);

    let paused = MediaSnapshot {
        title: "Track".into(),
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        position_secs: 42.0,
        duration_secs: 100.0,
        has_timeline: true,
        timeline_updated_at: Some(Instant::now() - Duration::from_secs(10)),
        ..Default::default()
    };
    assert!((paused.current_position_secs().unwrap() - 42.0).abs() < 0.01);
    assert!((paused.progress_fraction().unwrap() - 0.42).abs() < 0.005);

    let playing = MediaSnapshot {
        title: "Track".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 95.0,
        duration_secs: 100.0,
        has_timeline: true,
        timeline_updated_at: Some(Instant::now() - Duration::from_secs(10)),
        ..Default::default()
    };
    assert!((playing.current_position_secs().unwrap() - 100.0).abs() < 0.01);
}

#[test]
fn thumbnail_decoder_rejects_invalid_and_oversized_bytes() {
    assert!(decode_thumbnail_rgba(&[]).is_none());
    assert!(decode_thumbnail_rgba(b"not an image").is_none());
    let oversized = vec![0u8; 4 * 1024 * 1024 + 1];
    assert!(decode_thumbnail_rgba(&oversized).is_none());
}

#[test]
fn parses_windows_proxy_server_formats() {
    assert_eq!(
        parse_proxy_server_str("127.0.0.1:7897").as_deref(),
        Some("http://127.0.0.1:7897")
    );
    assert_eq!(
        parse_proxy_server_str("http=127.0.0.1:7897;https=127.0.0.1:7898").as_deref(),
        Some("http://127.0.0.1:7898")
    );
    assert_eq!(
        parse_proxy_server_str("http=127.0.0.1:8888;ftp=127.0.0.1:21").as_deref(),
        Some("http://127.0.0.1:8888")
    );
    assert_eq!(parse_proxy_server_str("   "), None);
}

#[test]
fn merges_smtc_and_netease_native_without_losing_timeline_or_metadata() {
    let smtc = MediaSnapshot {
        title: "晴天".into(),
        artist: "".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        has_timeline: false,
        ..Default::default()
    };
    let native = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: "叶惠美".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 30.0,
        duration_secs: 269.0,
        has_timeline: true,
        timeline_updated_at: Some(Instant::now()),
        ..Default::default()
    };
    let merged = choose_media_snapshot(Some(smtc), Some(native)).unwrap();
    assert_eq!(merged.artist, "周杰伦");
    assert!(merged.has_timeline);
    assert!((merged.duration_secs - 269.0).abs() < 0.01);

    // SMTC 无会话时直接使用网易云原生回读
    let native_only = choose_media_snapshot(None, Some(merged.clone())).unwrap();
    assert_eq!(native_only.title, "晴天");

    // 网易云 3.1.41 `playFm`（私人漫游）场景：队列文件尚未落盘歌名，但 elog 已给出 song_id 与毫秒进度
    let mut pb = netease_native::Playback::default();
    pb.line(
        r#"[4321:1:1118/140100.100:1000] 【playing】,"setPlaying","enter nativePlay""#,
        4321,
        1_000,
    );
    pb.line(
        r#"[4321:1:1118/140100.250:2000] 【playing】,"native播放state",1,"1872676325_fm""#,
        4321,
        2_000,
    );
    pb.line(
        r#"[4321:1:1118/140215.420:76000] 【playing】,"setPlayingPosition",75.42"#,
        4321,
        76_000,
    );
    let id_only_native = pb
        .snapshot(76_000)
        .expect("playFm 应保留 song_id 与进度快照");
    assert!(id_only_native.title.is_empty());
    assert_eq!(id_only_native.song_id, Some(1872676325));

    let smtc_fm = MediaSnapshot {
        title: "青衣".into(),
        artist: "PO8".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 75.0,
        duration_secs: 216.0,
        has_timeline: true,
        timeline_updated_at: Some(Instant::now()),
        ..Default::default()
    };
    let fm_merged = choose_media_snapshot(Some(smtc_fm), Some(id_only_native)).unwrap();
    assert_eq!(fm_merged.title, "青衣");
    assert_eq!(fm_merged.artist, "PO8");
    assert_eq!(fm_merged.song_id, Some(1872676325));
    assert!((fm_merged.position_secs - 75.42).abs() < 0.05);
}

#[test]
fn media_seek_and_volume_controls_coalesce_and_sync_snapshot_optimistically() {
    assert!(should_supersede_media_control(
        MediaTransport::Seek(12.0),
        "cloudmusic.exe",
        MediaTransport::Seek(48.5),
        "cloudmusic.exe",
    ));
    assert!(should_supersede_media_control(
        MediaTransport::SetVolume(25),
        "cloudmusic.exe",
        MediaTransport::SetVolume(72),
        "cloudmusic.exe",
    ));
    assert!(!should_supersede_media_control(
        MediaTransport::Seek(12.0),
        "cloudmusic.exe",
        MediaTransport::Toggle,
        "cloudmusic.exe",
    ));

    let snap = MediaSnapshot {
        title: "晴天".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 15.0,
        duration_secs: 200.0,
        has_timeline: true,
        can_seek: true,
        timeline_updated_at: Some(Instant::now()),
        volume: Some((45, false)),
        ..Default::default()
    };
    let state = Mutex::new(Some(snap));
    let hold = Mutex::new(SeekHold::default());
    apply_optimistic_media_control(&state, Some(&hold), MediaTransport::Seek(88.0));
    assert!(hold.lock().unwrap().is_active());
    apply_optimistic_media_control(&state, Some(&hold), MediaTransport::SetVolume(78));
    let cur = state.lock().unwrap().clone().unwrap();
    assert!((cur.position_secs - 88.0).abs() < 0.01);
    assert_eq!(cur.volume, Some((78, false)));

    apply_optimistic_media_control(&state, Some(&hold), MediaTransport::SetMute(true));
    let cur_muted = state.lock().unwrap().clone().unwrap();
    assert_eq!(cur_muted.volume, Some((78, true)));

    apply_optimistic_media_control(&state, Some(&hold), MediaTransport::Next);
    assert!(!hold.lock().unwrap().is_active());
    let after_next = state.lock().unwrap().clone().unwrap();
    assert!((after_next.position_secs - 0.0).abs() < 1e-6);
}

#[test]
fn netease_paused_log_line_recovers_song_id_and_paused_state() {
    let mut pb = netease_native::Playback::default();
    pb.line(
        "[10064:100:1121:1763700010000:INFO] 【playing】,\"pause\",\"3333109624_49EG7D\",\"3333109624\"",
        10064,
        10_000,
    );
    let snap = pb
        .snapshot(12_000)
        .expect("paused NetEase line should keep track snapshot");
    assert_eq!(snap.song_id, Some(3333109624));
    assert!(!snap.playing);
    assert_eq!(snap.playback_state, MediaPlaybackState::Paused);

    let mut pb2 = netease_native::Playback::default();
    pb2.line(
        "[10064:100:1121:1763700015000:INFO] 【playing】,\"native播放state\",2,\"3333109624_49EG7D\"",
        10064,
        15_000,
    );
    let snap2 = pb2
        .snapshot(16_000)
        .expect("native paused state should keep track snapshot");
    assert_eq!(snap2.song_id, Some(3333109624));
    assert!(!snap2.playing);
    assert_eq!(snap2.playback_state, MediaPlaybackState::Paused);
}

#[test]
fn smtc_ranking_prioritizes_playing_music_and_keeps_paused_music_over_browsers() {
    let playing_qq = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: "叶惠美".into(),
        source: "QQMusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        ..Default::default()
    };
    let playing_edge_tab = MediaSnapshot {
        title: "背景白噪音".into(),
        artist: "Author".into(),
        album: String::new(),
        source: "msedge.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        ..Default::default()
    };
    let paused_qq = MediaSnapshot {
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        ..playing_qq.clone()
    };
    let paused_edge_tab = MediaSnapshot {
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        ..playing_edge_tab.clone()
    };
    let paused_spotify = MediaSnapshot {
        title: "Daylight".into(),
        artist: "Taylor Swift".into(),
        album: "Lover".into(),
        source: "Spotify.exe".into(),
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        ..Default::default()
    };

    // 独立音乐播放器播放中优先于浏览器标签页（哪怕浏览器是系统 CurrentSession）
    assert!(
        smtc_session_rank(&playing_qq, Some(1), "", false)
            < smtc_session_rank(&playing_edge_tab, Some(1), "", true)
    );
    // 用户刚暂停 QQ 音乐时，保持展示 QQ 音乐，绝不跳到浏览器标签页或另一个更早暂停的播放器
    assert!(
        smtc_session_rank(&paused_qq, Some(1), "QQMusic.exe", false)
            < smtc_session_rank(&paused_edge_tab, Some(1), "QQMusic.exe", true)
    );
    assert!(
        smtc_session_rank(&paused_qq, Some(1), "QQMusic.exe", false)
            < smtc_session_rank(&paused_spotify, Some(1), "QQMusic.exe", true)
    );
    // 一旦另一个播放器（如 Spotify 或网页音乐）真正开始播放，立即切换过去
    let mut playing_spotify = paused_spotify;
    playing_spotify.playing = true;
    assert!(
        smtc_session_rank(&playing_spotify, Some(1), "QQMusic.exe", false)
            < smtc_session_rank(&paused_qq, Some(1), "QQMusic.exe", true)
    );
}

#[test]
fn apple_music_metadata_and_playback_clock_stay_accurate() {
    assert_eq!(
        normalize_apple_music_metadata(
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
            "伍佰 & China Blue — 泪桥 - Single".into(),
            "".into()
        ),
        ("伍佰 & China Blue".into(), "泪桥 - Single".into())
    );

    // 未提供 LastUpdatedTime 的播放器重复上报同一 Position 时，本地外推时钟持续前进不回跳
    let mut clock = PlaybackClock::default();
    let t0 = Instant::now() - Duration::from_secs(4);
    let mut first = SampledMedia {
        snap: MediaSnapshot {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            source: "KuGou.exe".into(),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 20.0,
            duration_secs: 269.0,
            has_timeline: true,
            timeline_updated_at: Some(t0),
            ..Default::default()
        },
        event_time_ms: None,
        has_event_time: false,
        raw_position_secs: 20.0,
    };
    clock.update(&mut first);

    let mut repeated = SampledMedia {
        snap: MediaSnapshot {
            timeline_updated_at: Some(Instant::now()),
            ..first.snap.clone()
        },
        ..first.clone()
    };
    clock.update(&mut repeated);
    assert_eq!(repeated.snap.timeline_updated_at, Some(t0));
    assert!(repeated.snap.current_position_secs().unwrap() >= 23.9);

    // 网易云 SMTC Position 停留在 0s 而原生日志已在 92.4s 时，仍能准确合入 song_id 与真实毫秒进度
    let lagging_smtc = SampledMedia {
        snap: MediaSnapshot {
            title: "青衣".into(),
            artist: "PO8".into(),
            source: "cloudmusic.exe".into(),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 0.0,
            duration_secs: 216.0,
            has_timeline: true,
            timeline_updated_at: Some(Instant::now()),
            ..Default::default()
        },
        event_time_ms: Some(100_000),
        has_event_time: true,
        raw_position_secs: 0.0,
    };
    let exact_native = SampledMedia {
        snap: MediaSnapshot {
            title: String::new(),
            source: "cloudmusic.exe".into(),
            song_id: Some(1872676325),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 92.4,
            has_timeline: true,
            timeline_updated_at: Some(Instant::now()),
            ..Default::default()
        },
        event_time_ms: Some(192_400),
        has_event_time: true,
        raw_position_secs: 92.4,
    };
    let merged = choose_sampled_media(Some(lagging_smtc), Some(exact_native), "cloudmusic.exe")
        .expect("should merge NetEase SMTC and native log");
    assert_eq!(merged.snap.song_id, Some(1872676325));
    assert!((merged.snap.position_secs - 92.4).abs() < 0.05);
}

#[test]
fn media_poll_wait_adjusts_interval_by_events_and_source() {
    // SMTC 事件已就绪：普通 SMTC 播放器与空闲态放慢至 1000ms / 3000ms
    assert_eq!(
        media_poll_wait(true, true, "QQMusic.exe"),
        Duration::from_millis(1000)
    );
    assert_eq!(
        media_poll_wait(true, true, "Tencent.QQMusic"),
        Duration::from_millis(1000)
    );
    assert_eq!(
        media_poll_wait(true, true, "Spotify.exe"),
        Duration::from_millis(1000)
    );
    assert_eq!(
        media_poll_wait(false, true, "QQMusic.exe"),
        Duration::from_millis(3000)
    );
    assert_eq!(
        media_poll_wait(false, true, ""),
        Duration::from_millis(5000)
    );

    // 依赖原生日志/内存轮询的播放器：即使事件就绪仍保持 400ms / 1200ms
    for native_source in [
        "cloudmusic.exe",
        "CloudMusic.exe",
        "kugou",
        "KuGou.exe",
        "kwmusic.exe",
        "bodian_pc.exe",
    ] {
        assert_eq!(
            media_poll_wait(true, true, native_source),
            Duration::from_millis(400),
            "{native_source} 播放中应保持 400ms"
        );
        assert_eq!(
            media_poll_wait(false, true, native_source),
            Duration::from_millis(1200),
            "{native_source} 空闲态应保持 1200ms"
        );
    }

    // 事件不可用时统一回退到 400ms / 1200ms
    assert_eq!(
        media_poll_wait(true, false, "QQMusic.exe"),
        Duration::from_millis(400)
    );
    assert_eq!(
        media_poll_wait(false, false, "QQMusic.exe"),
        Duration::from_millis(1200)
    );
    assert_eq!(
        media_poll_wait(false, false, ""),
        Duration::from_millis(3000)
    );
}

#[test]
fn seek_anti_bounce_holds_target_until_catchup_expiry_or_track_change() {
    let t0 = Instant::now();
    let base = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        album: "叶惠美".into(),
        source: "QQMusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 15.0,
        duration_secs: 269.0,
        has_timeline: true,
        can_seek: true,
        timeline_updated_at: Some(t0),
        ..Default::default()
    };

    let mut hold = SeekHold::default();
    hold.record_seek(&base, 88.0, t0);
    assert!(hold.is_active());

    // 1) 400ms 后播放器仍报旧进度 15.4s -> 防回弹锁定在目标位置 88.0s（外推 88.4s）
    let t_stale = t0 + Duration::from_millis(400);
    let mut stale = Some(MediaSnapshot {
        position_secs: 15.4,
        timeline_updated_at: Some(t_stale),
        ..base.clone()
    });
    hold.apply(&mut stale, t_stale);
    assert!(hold.is_active());
    let held_snap = stale.as_ref().unwrap();
    assert!((held_snap.position_secs - 88.0).abs() < 1e-6);
    assert_eq!(held_snap.timeline_updated_at, Some(t0));
    assert!((snapshot_position_at(held_snap, t_stale).unwrap() - 88.4).abs() < 0.05);

    // 2) 900ms 后播放器追上至 89.1s（误差 <= 1.8s）-> 立即释放保持并采用真实进度
    let t_catchup = t0 + Duration::from_millis(900);
    let mut caught_up = Some(MediaSnapshot {
        position_secs: 89.1,
        timeline_updated_at: Some(t_catchup),
        ..base.clone()
    });
    hold.apply(&mut caught_up, t_catchup);
    assert!(!hold.is_active());
    assert!((caught_up.unwrap().position_secs - 89.1).abs() < 1e-6);

    // 3) 窗口超时（>= 2.2s）-> 自动释放保持，交还真实进度
    let t1 = t0 + Duration::from_secs(5);
    hold.record_seek(&base, 120.0, t1);
    let t_expired = t1 + Duration::from_millis(2300);
    let mut expired = Some(MediaSnapshot {
        position_secs: 40.0,
        timeline_updated_at: Some(t_expired),
        ..base.clone()
    });
    hold.apply(&mut expired, t_expired);
    assert!(!hold.is_active());
    assert!((expired.unwrap().position_secs - 40.0).abs() < 1e-6);

    // 4) 切歌（曲目变化）-> 立即清空保持，不把旧歌跳转位置带给新歌
    let t2 = t1 + Duration::from_secs(5);
    hold.record_seek(&base, 120.0, t2);
    let t_switched = t2 + Duration::from_millis(300);
    let mut next_track = Some(MediaSnapshot {
        title: "七里香".into(),
        position_secs: 1.2,
        timeline_updated_at: Some(t_switched),
        ..base.clone()
    });
    hold.apply(&mut next_track, t_switched);
    assert!(!hold.is_active());
    assert!((next_track.unwrap().position_secs - 1.2).abs() < 1e-6);

    // 5) 主动点击上一首 / 下一首 -> 立即清空保持并把当前快照进度归零
    let shared = Mutex::new(Some(base));
    let shared_hold = Mutex::new(SeekHold::default());
    apply_optimistic_media_control(&shared, Some(&shared_hold), MediaTransport::Seek(135.0));
    assert!(shared_hold.lock().unwrap().is_active());
    apply_optimistic_media_control(&shared, Some(&shared_hold), MediaTransport::Prev);
    assert!(!shared_hold.lock().unwrap().is_active());
    assert!((shared.lock().unwrap().as_ref().unwrap().position_secs - 0.0).abs() < 1e-6);
}

#[test]
fn non_seekable_snapshot_ignores_optimistic_seek_and_does_not_arm_hold() {
    let t0 = Instant::now();
    let snap = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 32.5,
        duration_secs: 269.0,
        has_timeline: true,
        can_seek: false,
        timeline_updated_at: Some(t0),
        volume: Some((60, false)),
        ..Default::default()
    };
    let state = Mutex::new(Some(snap));
    let hold = Mutex::new(SeekHold::default());
    let source = apply_optimistic_media_control(&state, Some(&hold), MediaTransport::Seek(120.0));
    assert_eq!(source, "cloudmusic.exe");
    assert!(
        !hold.lock().unwrap().is_active(),
        "不可调进度的会话绝不应启动 SeekHold"
    );
    let cur = state.lock().unwrap().clone().unwrap();
    assert!(
        (cur.position_secs - 32.5).abs() < 1e-6,
        "不可调进度的会话不应乐观篡改播放位置: {}",
        cur.position_secs
    );
    assert_eq!(cur.timeline_updated_at, Some(t0));
}

#[test]
fn choose_sampled_media_and_metadata_memory_preserve_honest_can_seek() {
    let now = Instant::now();
    let native = SampledMedia {
        snap: MediaSnapshot {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            source: "cloudmusic.exe".into(),
            song_id: Some(186016),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 45.0,
            duration_secs: 269.0,
            has_timeline: true,
            can_seek: false,
            timeline_updated_at: Some(now),
            ..Default::default()
        },
        event_time_ms: Some(100_000),
        has_event_time: true,
        raw_position_secs: 45.0,
    };

    // 1) 纯原生日志回读：can_seek 恒为 false
    let native_only = choose_sampled_media(None, Some(native.clone()), "cloudmusic.exe").unwrap();
    assert!(!native_only.snap.can_seek);

    // 2) 原版网易云 SMTC (can_seek=false) + 原生日志合并：保持 can_seek == false
    let stock_smtc = SampledMedia {
        snap: MediaSnapshot {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            source: "cloudmusic.exe".into(),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 0.0,
            duration_secs: 0.0,
            has_timeline: false,
            can_seek: false,
            ..Default::default()
        },
        event_time_ms: Some(99_000),
        has_event_time: false,
        raw_position_secs: 0.0,
    };
    let merged_stock =
        choose_sampled_media(Some(stock_smtc), Some(native.clone()), "cloudmusic.exe").unwrap();
    assert!(!merged_stock.snap.can_seek);
    assert!(merged_stock.snap.has_timeline);

    // 3) 启用了 SMTC seek 插件的网易云 (can_seek=true) + 原生日志合并：即使选用原生时间轴也保留 can_seek == true
    let plugin_smtc = SampledMedia {
        snap: MediaSnapshot {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            source: "cloudmusic.exe".into(),
            playing: true,
            playback_state: MediaPlaybackState::Playing,
            position_secs: 44.0,
            duration_secs: 269.0,
            has_timeline: true,
            can_seek: true,
            timeline_updated_at: Some(now),
            ..Default::default()
        },
        event_time_ms: Some(99_500),
        has_event_time: true,
        raw_position_secs: 44.0,
    };
    let merged_plugin =
        choose_sampled_media(Some(plugin_smtc), Some(native), "cloudmusic.exe").unwrap();
    assert!(merged_plugin.snap.can_seek);
    assert_eq!(merged_plugin.snap.song_id, Some(186016));
    assert!((merged_plugin.snap.position_secs - 45.0).abs() < 0.01);

    // 4) MediaMetadataMemory::stabilize 绝不把旧的 can_seek=true 沿用到实时回报 can_seek=false 的快照
    let mut memory = MediaMetadataMemory::default();
    let mut first = Some(merged_plugin.snap.clone());
    memory.stabilize(&mut first, now);
    assert!(first.as_ref().unwrap().can_seek);

    let mut live_non_seekable = Some(MediaSnapshot {
        can_seek: false,
        album: String::new(),
        ..merged_plugin.snap
    });
    memory.stabilize(&mut live_non_seekable, now + Duration::from_millis(500));
    let stabilized = live_non_seekable.unwrap();
    assert_eq!(stabilized.album, "叶惠美");
    assert!(
        !stabilized.can_seek,
        "实时快照上报 can_seek=false 时不应继承旧记忆中的 can_seek=true"
    );
}

#[cfg(windows)]
#[test]
fn compute_smtc_seek_ticks_handles_start_offset_seek_bounds_and_end_fallback() {
    // 1) 非零 StartTime + 明确 MinSeekTime/MaxSeekTime 限幅
    assert_eq!(
        smtc::compute_smtc_seek_ticks(30.0, 10.0, 250.0, Some(20.0), Some(200.0)),
        400_000_000
    );
    assert_eq!(
        smtc::compute_smtc_seek_ticks(5.0, 10.0, 250.0, Some(20.0), Some(200.0)),
        200_000_000
    );
    assert_eq!(
        smtc::compute_smtc_seek_ticks(300.0, 10.0, 250.0, Some(20.0), Some(200.0)),
        2_000_000_000
    );

    // 2) MinSeekTime/MaxSeekTime 缺省 (0, 0) 或缺失时回退到 [StartTime, EndTime]
    assert_eq!(
        smtc::compute_smtc_seek_ticks(50.0, 12.5, 212.5, Some(0.0), Some(0.0)),
        625_000_000
    );
    assert_eq!(
        smtc::compute_smtc_seek_ticks(999.0, 12.5, 212.5, None, None),
        2_125_000_000
    );
    assert_eq!(
        smtc::compute_smtc_seek_ticks(-5.0, 12.5, 212.5, None, None),
        125_000_000
    );

    // 3) EndTime 未提供时仍按 StartTime + secs.max(0.0) 计算非负 ticks
    assert_eq!(
        smtc::compute_smtc_seek_ticks(42.25, 0.0, 0.0, None, None),
        422_500_000
    );
}
