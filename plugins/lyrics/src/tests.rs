use crate::cache::{
    enforce_cache_budget, read_cache, read_kugou_directory, read_netease_local_cache_file,
    read_text_bounded, write_cache,
};
use crate::matching::{search_terms, song_relation};
use crate::parser::parse_ms_timed_lines;
use crate::providers::{
    decode_base64_utf8, decode_html_entities_basic, netease_candidates, parse_netease_lyric_json,
    select_lrclib_candidates,
};
use crate::service::{LyricsPublication, TrackProbe};
use crate::{
    parse_lrc, parse_plain, plugin_meta, FetchError, LyricsConfig, LyricsService, LyricsSnapshot,
    SyncState,
};
use pawkit_core::media::{MediaPlaybackState, MediaSnapshot};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[test]
fn parses_lrc_with_brackets_sorting_offset_and_bilingual_translation() {
    let raw = "[ti:晴天]\n[offset:500]\n[00:10.00]第二句\n[00:02.00]第一句[副歌]\n[00:02.00]First line";
    let doc = parse_lrc(raw);
    assert!(doc.synced);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].text, "第一句[副歌]");
    assert_eq!(doc.lines[0].translation.as_deref(), Some("First line"));
    assert!((doc.lines[0].time_secs - 2.5).abs() < 0.01);
    assert_eq!(doc.lines[1].text, "第二句");
    assert_eq!(doc.index_at(2.6, 0), Some(0));
    // 手动提前 +8000ms 使 2.6s 命中 10.5s 句
    assert_eq!(doc.index_at(2.6, 8000), Some(1));
}

#[test]
fn lyric_offset_applies_once_to_playback_and_seek_preview() {
    let media = MediaSnapshot {
        title: "Track".into(),
        position_secs: 9.75,
        has_timeline: true,
        ..Default::default()
    };
    let mut snapshot = LyricsSnapshot {
        track_key: media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(parse_lrc("[00:00.00]第一句
[00:10.00]第二句")),
        offset_ms: 350,
        ..Default::default()
    };
    assert_eq!(snapshot.active_line_text(Some(&media)), Some("第二句"));
    let (index, position) = snapshot.active_line_timing(&media, None).unwrap();
    assert_eq!(index, 1);
    assert!((position - 10.10).abs() < 1e-6);
    assert_eq!(snapshot.active_line_timing(&media, Some(9.25)).unwrap().0, 0);

    snapshot.offset_ms = -350;
    assert_eq!(snapshot.active_line_text(Some(&media)), Some("第一句"));
    assert_eq!(snapshot.active_line_timing(&media, Some(0.25)), None);
    assert_eq!(snapshot.active_line_timing(&media, Some(0.35)), Some((0, 0.0)));
    assert_eq!(media.position_secs, 9.75);
}

#[test]
fn sync_state_transitions_cover_no_progress_instrumental_unsynced_and_disabled() {
    let no_prog_media = MediaSnapshot {
        title: "Song".into(),
        has_timeline: false,
        ..Default::default()
    };
    let mut snap = LyricsSnapshot {
        track_key: no_prog_media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(parse_lrc("[00:01.00]Hello\n[00:05.00]World")),
        ..Default::default()
    };
    assert_eq!(
        snap.effective_sync_state(Some(&no_prog_media)),
        SyncState::NoProgress
    );
    assert_eq!(snap.active_line_index(Some(&no_prog_media)), None);

    let prog_media = MediaSnapshot {
        title: "Song".into(),
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        position_secs: 2.0,
        duration_secs: 60.0,
        has_timeline: true,
        timeline_updated_at: Some(Instant::now()),
        ..Default::default()
    };
    assert_eq!(
        snap.effective_sync_state(Some(&prog_media)),
        SyncState::Synced
    );
    assert_eq!(snap.active_line_text(Some(&prog_media)), Some("Hello"));

    snap.doc = Some(parse_lrc("[00:00.00]纯音乐，请欣赏"));
    assert_eq!(
        snap.effective_sync_state(Some(&prog_media)),
        SyncState::Instrumental
    );

    snap.doc = Some(parse_plain("Line 1\nLine 2"));
    assert_eq!(
        snap.effective_sync_state(Some(&prog_media)),
        SyncState::UnsyncedOnly
    );

    snap.sync_state = SyncState::Disabled;
    assert_eq!(
        snap.effective_sync_state(Some(&prog_media)),
        SyncState::Disabled
    );
}

#[test]
fn lyrics_service_makes_zero_network_requests_when_network_disabled() {
    let svc = LyricsService::start(|| {});
    svc.sync_config(LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: String::new(),
    });
    let media = MediaSnapshot {
        title: "Nonexistent Track XYZ".into(),
        artist: "Nonexistent Artist".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(999_999_999),
        playing: true,
        has_timeline: true,
        position_secs: 10.0,
        duration_secs: 200.0,
        timeline_updated_at: Some(Instant::now()),
        ..Default::default()
    };
    svc.sync_media(Some(&media));
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(svc.network_requests_count(), 0);
    let snap = svc.snapshot();
    assert_eq!(snap.sync_state, SyncState::Unavailable);
}

#[test]
fn parses_netease_song_json_with_translation_and_handles_nolyric() {
    let json = serde_json::json!({
        "code": 200,
        "lrc": { "lyric": "[00:01.00]Hello world\n[00:05.00]Second line" },
        "tlyric": { "lyric": "[00:01.00]你好世界\n[00:05.00]第二行" }
    });
    let doc = parse_netease_lyric_json(&json, true).unwrap();
    assert!(doc.synced);
    assert_eq!(doc.source_label, "网易云");
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].text, "Hello world");
    assert_eq!(doc.lines[0].translation.as_deref(), Some("你好世界"));

    let no_trans = parse_netease_lyric_json(&json, false).unwrap();
    assert_eq!(no_trans.lines[0].translation, None);

    let nolyric = serde_json::json!({ "code": 200, "nolyric": true });
    assert_eq!(
        parse_netease_lyric_json(&nolyric, true).unwrap_err(),
        FetchError::NotFound
    );

    let credit_only = serde_json::json!({
        "code": 200,
        "lrc": { "lyric": "[00:00.00]作词 : 甲\n[00:01.00]作曲 : 乙\n第一句正文" }
    });
    let plain = parse_netease_lyric_json(&credit_only, false).unwrap();
    assert!(!plain.synced);
    assert_eq!(plain.lines.last().unwrap().text, "第一句正文");
}

#[test]
fn multi_artist_identity_matches_netease_artists_and_ar_dt_fields() {
    let items = serde_json::json!([
        {
            "id": 261001,
            "name": "在那之后",
            "ar": [
                {"name": "Tiko"},
                {"name": "缪礼丞"},
                {"name": "Mikey-18"}
            ],
            "dt": 198000
        },
        {
            "id": 261002,
            "name": "在那之后 (Live)",
            "artists": [
                {"name": "缪礼丞"},
                {"name": "Mikey-18"},
                {"name": "Tiko"}
            ],
            "duration": 198000
        }
    ]);
    let matched = netease_candidates(
        items.as_array().unwrap(),
        "在那之后",
        "缪礼丞/Mikey-18/Tiko",
        198.0,
    );
    assert_eq!(matched, vec![261001]);

    let (qt, qa) = search_terms("在那之后", "缪礼丞/Mikey-18/Tiko");
    assert_eq!(qt, "在那之后");
    assert_eq!(qa, "缪礼丞 Mikey-18 Tiko");
}

#[test]
fn offline_kugou_krc_and_netease_local_cache_parse_cleanly() {
    use std::io::Write;
    const KEY: [u8; 16] = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2,
        0x6e, 0x69,
    ];
    let dir = std::env::temp_dir().join(format!(
        "peeko-lyrics-offline-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let raw_krc = "[ti:晴天]\n[ar:周杰伦]\n[total:269000]\n[1000,2000]<0,500,0>故事的小黄花";
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(raw_krc.as_bytes()).unwrap();
    let mut krc_bytes = b"krc1".to_vec();
    krc_bytes.extend(
        enc.finish()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ KEY[i % 16]),
    );
    std::fs::write(dir.join("周杰伦 - 晴天-0123456789abcdef0123456789abcdef.krc"), krc_bytes)
        .unwrap();
    let doc = read_kugou_directory(&dir, "晴天", "周杰伦", 269.0).unwrap();
    assert!(doc.synced);
    assert_eq!(doc.lines[0].text, "故事的小黄花");

    let netease_cache = dir.join("12345");
    std::fs::write(
        &netease_cache,
        serde_json::json!({
            "code": 200,
            "lrc": { "lyric": "[00:02.00]本地网易云缓存" },
            "tlyric": { "lyric": "[00:02.00]Local cache trans" }
        })
        .to_string(),
    )
    .unwrap();
    let cached_doc = read_netease_local_cache_file(&netease_cache, true).unwrap();
    assert_eq!(cached_doc.source_label, "网易云本地缓存");
    assert_eq!(cached_doc.lines[0].text, "本地网易云缓存");
    assert_eq!(
        cached_doc.lines[0].translation.as_deref(),
        Some("Local cache trans")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn track_change_immediately_clears_stale_lyrics_and_rejects_mismatch() {
    let dir = std::env::temp_dir().join(format!(
        "peeko-lyrics-switch-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SongA.lrc"), "[00:01.00]旧歌第一句歌词\n[00:20.00]旧歌第二句\n")
        .unwrap();
    std::fs::write(dir.join("SongC.lrc"), "[00:01.00]新歌第一句歌词\n[00:20.00]新歌第二句\n")
        .unwrap();

    let mut cfg = LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: dir.to_string_lossy().to_string(),
    };
    let pause_next_update = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pause_worker = pause_next_update.clone();
    let (started_tx, started_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let svc = LyricsService::start(move || {
        if pause_worker.swap(false, Ordering::Relaxed) {
            started_tx.send(()).unwrap();
            let _ = resume_rx.recv_timeout(std::time::Duration::from_secs(3));
        }
    });
    svc.sync_config(cfg.clone());
    let song_a = MediaSnapshot {
        title: "SongA".into(),
        artist: "ArtistA".into(),
        album: String::new(),
        source: "local".into(),
        song_id: None,
        playing: true,
        playback_state: pawkit_core::media::MediaPlaybackState::Playing,
        position_secs: 2.0,
        duration_secs: 180.0,
        has_timeline: true,
        can_seek: false,
        timeline_updated_at: None,
        thumbnail: None,
        volume: None,
    };
    svc.sync_media(Some(&song_a));
    let mut loaded_a = false;
    for _ in 0..40 {
        let snap = svc.snapshot();
        if snap.doc.as_ref().is_some_and(|d| !d.lines.is_empty()) {
            loaded_a = true;
            assert_eq!(snap.active_line_text(Some(&song_a)), Some("旧歌第一句歌词"));
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(loaded_a, "SongA 本地 LRC 应加载成功");

    let song_b = MediaSnapshot {
        title: "SongBWithoutLyrics".into(),
        artist: "ArtistB".into(),
        ..song_a.clone()
    };
    // 切歌瞬间未等后台线程完成，同步快照必须已清空旧文档且拒绝将 SongA 歌词套给 SongB
    let snap_before_sync = svc.snapshot();
    assert!(Arc::ptr_eq(&snap_before_sync, &svc.snapshot()));
    let later_a = MediaSnapshot { position_secs: 22.0, ..song_a.clone() };
    svc.sync_media(Some(&later_a));
    assert!(Arc::ptr_eq(&snap_before_sync, &svc.snapshot()));
    assert_eq!(snap_before_sync.active_line_text(Some(&later_a)), Some("旧歌第二句"));
    assert!(!snap_before_sync.matches_media(Some(&song_b)));
    assert_eq!(
        snap_before_sync.effective_sync_state(Some(&song_b)),
        SyncState::Unavailable
    );
    assert_eq!(snap_before_sync.active_line_text(Some(&song_b)), None);

    pause_next_update.store(true, Ordering::Relaxed);
    svc.sync_media(Some(&song_b));
    let immediate = svc.snapshot();
    assert!(immediate.doc.is_none(), "切歌同步时刻旧歌 doc 必须立即清空");
    assert_eq!(immediate.track_key, song_b.track_key());
    started_rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();

    // Changing timing updates the published snapshot even while a lookup is blocked.
    let generation = svc.shared.lock().unwrap().generation;
    cfg.offset_ms = 350;
    svc.sync_config(cfg);
    assert_eq!(svc.snapshot().offset_ms, 350);
    assert_eq!(immediate.offset_ms, 0);
    assert_eq!(svc.shared.lock().unwrap().generation, generation);

    // Switch again while the worker still holds the previous lookup.
    let song_c = MediaSnapshot { title: "SongC".into(), ..song_a.clone() };
    svc.sync_media(Some(&song_c));
    let loading_c = svc.snapshot();
    assert_eq!(loading_c.track_key, song_c.track_key());
    assert!(loading_c.doc.is_none());
    resume_tx.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let snapshot = svc.snapshot();
        assert_eq!(snapshot.track_key, song_c.track_key());
        if snapshot.doc.is_some() {
            assert_eq!(snapshot.active_line_text(Some(&song_c)), Some("新歌第一句歌词"));
            assert_eq!(snapshot.offset_ms, 350);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "快速切歌后应继续查找新歌词");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(snap_before_sync.active_line_text(Some(&song_a)), Some("旧歌第一句歌词"));
    assert!(loading_c.doc.is_none(), "已发布快照应保持只读");
    assert_eq!(svc.network_requests_count(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn inline_word_tags_short_gaps_and_pure_music_work() {
    let raw = concat!(
        "[00:00.00] 作词 : 林秋离\n",
        "[00:00.50] 制作人：张其华\n",
        "[00:01.00]<00:01.00>青<00:01.35>衣 <00:01.80>水袖\n",
        "[00:03.20]   \n",
        "[00:05.00]戏腔入梦\n",
        "[00:10.00]\n",
        "[00:18.50]再唱一段\n",
        "[00:25.00]混音：某某某\n",
    );
    let doc = parse_lrc(raw);
    assert!(doc.synced);
    // [00:03.20] 距下一句仅 1.8s (< 4.5s) 应被剔除，避免短气口闪出空白；
    // [00:10.00] 距下一句达 8.5s (>= 4.5s) 应保留供三行视窗渲染 "♪" 间奏占位。
    assert_eq!(doc.lines.len(), 4);
    assert_eq!(doc.lines[0].text, "青衣 水袖");
    assert_eq!(doc.lines[1].text, "戏腔入梦");
    assert_eq!(doc.lines[2].text, "");
    assert_eq!(doc.lines[3].text, "再唱一段");

    let pure_json: serde_json::Value =
        serde_json::from_str(r#"{"code": 200, "pureMusic": true}"#).unwrap();
    let pure_doc = parse_netease_lyric_json(&pure_json, true).unwrap();
    assert!(pure_doc.instrumental);
    assert!(pure_doc.synced);

    let b64_lrc = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        "[00:02.00]Don&apos;t cry &amp; smile\n".as_bytes(),
    );
    let decoded = decode_base64_utf8(&b64_lrc).unwrap();
    let qq_doc = parse_lrc(&decode_html_entities_basic(&decoded));
    assert_eq!(qq_doc.lines.len(), 1);
    assert_eq!(qq_doc.lines[0].text, "Don't cry & smile");
}

#[test]
fn candidate_scoring_strips_packaging_suffixes_matches_duet_subsets_and_rejects_wrong_durations() {
    let items = serde_json::json!([
        {
            "id": 1001,
            "name": "泪桥",
            "artists": [{"name": "伍佰"}, {"name": "China Blue"}],
            "duration": 30000
        },
        {
            "id": 1002,
            "name": "泪桥 (Live)",
            "artists": [{"name": "伍佰"}, {"name": "China Blue"}],
            "duration": 238000
        },
        {
            "id": 1003,
            "name": "泪桥",
            "artists": [{"name": "伍佰"}, {"name": "China Blue"}],
            "duration": 223000
        }
    ]);
    // 剥离 `- Single` 与 `(Remastered)` 包装后缀，拒绝 30s 试听与相差 15s 的 Live 版，精准命中 223s 原版
    let matched = netease_candidates(
        items.as_array().unwrap(),
        "泪桥 (Remastered 2023) - Single",
        "伍佰 & China Blue",
        223.0,
    );
    assert_eq!(matched, vec![1003]);

    // 当 SMTC 仅上报主歌手而曲库为合唱多歌手时，若时长精确吻合仍能匹配，且绝不误配翻唱或伴奏版
    let duet_items = serde_json::json!([
        {
            "id": 2001,
            "name": "千里之外 (伴奏)",
            "artists": [{"name": "周杰伦"}, {"name": "费玉清"}],
            "duration": 256000
        },
        {
            "id": 2002,
            "name": "千里之外",
            "artists": [{"name": "某翻唱歌手"}],
            "duration": 256000
        },
        {
            "id": 2003,
            "name": "千里之外",
            "artists": [{"name": "周杰伦"}, {"name": "费玉清"}],
            "duration": 256000
        }
    ]);
    assert_eq!(
        netease_candidates(duet_items.as_array().unwrap(), "千里之外", "周杰伦", 256.0),
        vec![2003]
    );

    // 支持解析毫秒行级时间戳（YRC / QRC）
    let yrc_json = serde_json::json!({
        "code": 200,
        "yrc": { "lyric": "[1200,1800](1200,400,0)星(1600,500,0)光\n[4500,2000](4500,600,0)落(5100,600,0)下" }
    });
    let yrc_doc = parse_netease_lyric_json(&yrc_json, false).unwrap();
    assert!(yrc_doc.synced);
    assert_eq!(yrc_doc.lines[0].text, "星光");
    assert!((yrc_doc.lines[0].time_secs - 1.2).abs() < 0.01);
}

#[test]
fn stale_async_fetch_for_previous_track_is_discarded_after_switch() {
    let track_a = TrackProbe {
        key: "cloudmusic.exe|TrackA|ArtistA|".into(),
        title: "TrackA".into(),
        artist: "ArtistA".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(100),
        duration_secs: 200.0,
        has_timeline: true,
    };
    let track_b = TrackProbe {
        key: "cloudmusic.exe|TrackB|ArtistB|".into(),
        title: "TrackB".into(),
        artist: "ArtistB".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(200),
        duration_secs: 180.0,
        has_timeline: true,
    };
    let mut publication = LyricsPublication {
        snapshot: Arc::new(LyricsSnapshot {
            track_key: track_b.key.clone(),
            title: track_b.title.clone(),
            artist: track_b.artist.clone(),
            sync_state: SyncState::Unavailable,
            status_message: "正在查找歌词…".into(),
            loading: true,
            ..Default::default()
        }),
        probe: Some(track_b.clone()),
        worker_config: None,
        generation: 2,
    };
    let stale_a_snapshot = LyricsSnapshot {
        track_key: track_a.key.clone(),
        title: track_a.title.clone(),
        artist: track_a.artist.clone(),
        sync_state: SyncState::Synced,
        status_message: "已同步 · LRC".into(),
        doc: Some(parse_lrc("[00:01.00]上一首迟到的歌词")),
        loading: false,
        ..Default::default()
    };

    // 旧 generation 的异步结果必须被静默丢弃，绝不覆盖新曲目
    assert!(!publication.publish(1, stale_a_snapshot.clone()));
    assert!(publication.snapshot.doc.is_none());
    assert_eq!(publication.snapshot.track_key, track_b.key);

    // 即使 generation 意外相等，只要 track_key 与当前活跃曲目不符也必须被拒绝
    assert!(!publication.publish(2, stale_a_snapshot));
    assert!(publication.snapshot.doc.is_none());
    assert_eq!(publication.snapshot.track_key, track_b.key);

    // 匹配当前 generation 与 track_key 的新曲目结果正常发布
    let fresh_b_snapshot = LyricsSnapshot {
        track_key: track_b.key.clone(),
        title: track_b.title.clone(),
        artist: track_b.artist.clone(),
        sync_state: SyncState::Synced,
        status_message: "已同步 · LRC".into(),
        doc: Some(parse_lrc("[00:01.00]新歌真实歌词")),
        loading: false,
        ..Default::default()
    };
    assert!(publication.publish(2, fresh_b_snapshot));
    assert_eq!(
        publication.snapshot.doc.as_ref().unwrap().lines[0].text,
        "新歌真实歌词"
    );
}

#[test]
fn track_switch_immediately_clears_previous_lyrics_and_distinct_versions_do_not_reuse() {
    let dir = std::env::temp_dir().join(format!(
        "pawkit-lyrics-instant-clear-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("晴天.lrc"),
        "[00:01.00]故事的小黄花\n[00:10.00]从出生那年就飘着\n",
    )
    .unwrap();

    let svc = LyricsService::start(|| {});
    svc.sync_config(LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: dir.to_string_lossy().to_string(),
    });

    let base = MediaSnapshot {
        title: "晴天".into(),
        artist: "周杰伦".into(),
        source: "QQMusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 2.0,
        duration_secs: 269.0,
        has_timeline: true,
        ..Default::default()
    };

    let load_base = |svc: &LyricsService| {
        svc.sync_media(Some(&base));
        for _ in 0..50 {
            let snap = svc.snapshot();
            if snap.track_key == base.track_key() && snap.doc.is_some() {
                return snap;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("基础曲目本地同步歌词应加载成功");
    };

    let distinct_nexts = [
        MediaSnapshot {
            title: "夜曲".into(),
            ..base.clone()
        },
        MediaSnapshot {
            artist: "另一位歌手".into(),
            ..base.clone()
        },
        MediaSnapshot {
            title: "晴天 (Live)".into(),
            ..base.clone()
        },
        MediaSnapshot {
            duration_secs: 310.0,
            ..base.clone()
        },
    ];

    for next in distinct_nexts {
        let loaded = load_base(&svc);
        assert_eq!(loaded.active_line_text(Some(&base)), Some("故事的小黄花"));

        // 切到不同曲目/版本时，sync_media 返回瞬间即必须清空上一首的 LyricsDoc，不得残留在新标题下
        svc.sync_media(Some(&next));
        let immediate = svc.snapshot();
        assert!(
            immediate.doc.is_none(),
            "切换到 {} - {} ({}s) 时旧歌歌词必须立即清空",
            next.title,
            next.artist,
            next.duration_secs
        );
        assert!(immediate.loading);
        assert_eq!(immediate.track_key, next.track_key());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_track_metadata_enrichment_preserves_synced_lyrics_without_flicker() {
    assert_eq!(song_relation("Track", "甲", "Track", "甲"), Some(true));
    assert_eq!(song_relation("Track", "", "Track", "甲"), Some(true));
    assert_eq!(song_relation("Track", "甲 / 乙", "Track", "乙、甲"), Some(true));
    assert_eq!(song_relation("Loop", "雄之助", "Loop", "雄之助、WaMi"), Some(false));
    assert_eq!(song_relation("Loop", "雄之助、WaMi", "Loop", "雄之助"), Some(false));
    assert_eq!(song_relation("Track", "甲", "Track", "丙"), None);
    assert_eq!(song_relation("Track", "甲、乙", "Track", "甲、丙"), None);
    assert_eq!(song_relation("Track (Live)", "甲", "Track", "甲"), None);

    let dir = std::env::temp_dir().join(format!(
        "pawkit-lyrics-enrich-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("Loop - 雄之助.lrc"),
        "[00:01.00]循环开始\n[00:12.00]第二句同步歌词\n",
    )
    .unwrap();

    let svc = LyricsService::start(|| {});
    svc.sync_config(LyricsConfig {
        enabled: true,
        network_enabled: false,
        show_translation: false,
        offset_ms: 0,
        local_dir: dir.to_string_lossy().to_string(),
    });

    // 1. 首帧仅上报主艺人且无时长/无 song_id
    let mut media = MediaSnapshot {
        title: "Loop".into(),
        artist: "雄之助".into(),
        source: "cloudmusic.exe".into(),
        song_id: None,
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 13.0,
        duration_secs: 0.0,
        has_timeline: true,
        ..Default::default()
    };
    svc.sync_media(Some(&media));
    let mut loaded = false;
    for _ in 0..50 {
        let snap = svc.snapshot();
        if snap.doc.as_ref().is_some_and(|d| d.synced) {
            loaded = true;
            assert_eq!(snap.active_line_text(Some(&media)), Some("第二句同步歌词"));
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(loaded, "初始同步歌词应加载成功");

    // 2. 补全 duration_secs：绝不清空歌词，绝不闪出「正在查找歌词…」
    media.duration_secs = 185.0;
    svc.sync_media(Some(&media));
    let after_dur = svc.snapshot();
    assert!(!after_dur.loading);
    assert_ne!(after_dur.status_message, "正在查找歌词…");
    assert_eq!(after_dur.active_line_text(Some(&media)), Some("第二句同步歌词"));

    // 3. 艺人署名由单人主艺人补全为合唱（"雄之助" -> "雄之助、WaMi"，尚无 song_id，走 SongChange::Refined）：
    // 同步瞬间与后台静默复核结束后均必须保留已有同步歌词，且不闪「正在查找歌词…」
    media.artist = "雄之助、WaMi".into();
    svc.sync_media(Some(&media));
    let after_collab_immediate = svc.snapshot();
    assert!(!after_collab_immediate.loading);
    assert_ne!(after_collab_immediate.status_message, "正在查找歌词…");
    assert_eq!(
        after_collab_immediate.active_line_text(Some(&media)),
        Some("第二句同步歌词")
    );

    std::thread::sleep(Duration::from_millis(80));
    let after_collab_settled = svc.snapshot();
    assert!(!after_collab_settled.loading);
    assert_eq!(
        after_collab_settled.active_line_text(Some(&media)),
        Some("第二句同步歌词")
    );

    // 4. 补全 song_id：沿用已有同步歌词，零闪烁、零联网
    media.song_id = Some(424_242);
    svc.sync_media(Some(&media));
    let after_id = svc.snapshot();
    assert!(!after_id.loading);
    assert_ne!(after_id.status_message, "正在查找歌词…");
    assert_eq!(after_id.active_line_text(Some(&media)), Some("第二句同步歌词"));
    assert_eq!(svc.network_requests_count(), 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn primary_artist_duet_fallback_matches_solo_lead_and_rejects_feat_or_exact_competition() {
    // 1. 播放器仅上报主艺人「雄之助」且歌名不含 feat 时，严格匹配落空后可命中合唱「雄之助、WaMi」
    let duet_only = serde_json::json!([
        {
            "id": 1,
            "name": "Loop",
            "artists": [{"name": "雄之助"}, {"name": "WaMi"}],
            "duration": 185000
        },
        {
            "id": 2,
            "name": "Loop",
            "artists": [{"name": "其他歌手"}],
            "duration": 185000
        }
    ]);
    assert_eq!(
        netease_candidates(duet_only.as_array().unwrap(), "Loop", "雄之助", 185.0),
        vec![1]
    );

    // 2. 当存在完全同署名的严格候选时，绝不混入合唱回退候选
    let both = serde_json::json!([
        {
            "id": 3,
            "name": "Loop",
            "artists": [{"name": "雄之助"}, {"name": "WaMi"}],
            "duration": 185000
        },
        {
            "id": 4,
            "name": "Loop",
            "artists": [{"name": "雄之助"}],
            "duration": 185000
        }
    ]);
    assert_eq!(
        netease_candidates(both.as_array().unwrap(), "Loop", "雄之助", 185.0),
        vec![4]
    );

    // 3. 歌名含 feat 或播放侧已报多名歌手时，保持严格歌手集合匹配，拒绝多余合唱者
    let strict_feat = serde_json::json!([
        {
            "id": 5,
            "name": "Track",
            "artists": [{"name": "Artist"}, {"name": "Guest"}, {"name": "Other"}],
            "duration": 120000
        }
    ]);
    assert!(
        netease_candidates(
            strict_feat.as_array().unwrap(),
            "Track (feat. Guest)",
            "Artist",
            120.0
        )
        .is_empty()
    );
    assert!(
        netease_candidates(
            strict_feat.as_array().unwrap(),
            "Track",
            "Artist / Guest",
            120.0
        )
        .is_empty()
    );

    // 4. LRCLIB 候选筛选遵循相同规则：无精确匹配时命中主艺人合唱，有精确匹配时不混入合唱
    let lrclib_duet = vec![
        serde_json::json!({"trackName": "Loop", "artistName": "雄之助, WaMi", "duration": 185.0}),
        serde_json::json!({"trackName": "Loop", "artistName": "RHYM", "duration": 185.0}),
    ];
    let matched = select_lrclib_candidates(&lrclib_duet, "Loop", "雄之助", 185.0);
    assert_eq!(matched.len(), 1);
    assert_eq!(matched[0].0["artistName"], "雄之助, WaMi");

    let lrclib_both = vec![
        serde_json::json!({"trackName": "Loop", "artistName": "雄之助, WaMi", "duration": 185.0}),
        serde_json::json!({"trackName": "Loop", "artistName": "雄之助", "duration": 185.0}),
    ];
    let exact = select_lrclib_candidates(&lrclib_both, "Loop", "雄之助", 185.0);
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].0["artistName"], "雄之助");
}

#[test]
fn plugin_meta_matches_music_descriptor() {
    let meta = plugin_meta();
    assert_eq!(meta.id, "music");
    assert_eq!(meta.name, "音乐与歌词");
    assert_eq!(meta.category, pawkit_core::PluginCategory::Info);
    assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
    assert!(meta.has_panel && meta.has_capsule && meta.has_settings);
}

#[test]
fn yrc_word_timings_parse_prefer_yrc_attach_translation_and_interpolate() {
    let json = serde_json::json!({
        "code": 200,
        "lrc": { "lyric": "[00:01.20]星光\n[00:04.50]落下" },
        "yrc": { "lyric": "[1200,1800](1200,400,0)星(1800,600,0)光\n[4500,1400](4500,700,0)落(5200,700,0)下" },
        "tlyric": { "lyric": "[00:01.20]Starlight\n[00:04.50]Falling" }
    });
    let doc = parse_netease_lyric_json(&json, true).unwrap();
    assert!(doc.synced);
    assert!(doc.has_word_timings());
    assert_eq!(doc.lines[0].text, "星光");
    assert_eq!(doc.lines[0].translation.as_deref(), Some("Starlight"));
    let w0 = doc.line_words_at(0);
    assert_eq!(w0.len(), 2);
    assert_eq!(w0[0].char_start, 0);
    assert_eq!(w0[0].char_end, 1);
    assert!((w0[0].start_secs - 1.2).abs() < 1e-4);
    assert!((w0[0].duration_secs - 0.4).abs() < 1e-4);
    assert_eq!(w0[1].char_start, 1);
    assert_eq!(w0[1].char_end, 2);
    assert!((w0[1].start_secs - 1.8).abs() < 1e-4);
    assert!((w0[1].duration_secs - 0.6).abs() < 1e-4);

    // Before first word -> 0.0
    assert!((doc.line_progress_at(0, 1.1, 10.0) - 0.0).abs() < 1e-4);
    // Halfway through "星" (1.2..1.6) -> 0.25 of 2 chars
    assert!((doc.line_progress_at(0, 1.4, 10.0) - 0.25).abs() < 1e-4);
    // Gap between "星" (ends 1.6) and "光" (starts 1.8) -> holds cleanly at 0.5
    assert!((doc.line_progress_at(0, 1.7, 10.0) - 0.50).abs() < 1e-4);
    // Halfway through "光" (1.8..2.4) -> 0.75 of 2 chars
    assert!((doc.line_progress_at(0, 2.1, 10.0) - 0.75).abs() < 1e-4);
    // After last word -> 1.0
    assert!((doc.line_progress_at(0, 2.6, 10.0) - 1.0).abs() < 1e-4);

    // Tag-after-word format (QRC style)
    let qrc = parse_ms_timed_lines("[1200,1200]星(1200,400)光(1600,800)").unwrap();
    assert!(qrc.has_word_timings());
    assert_eq!(qrc.lines[0].text, "星光");
    assert!((qrc.line_progress_at(0, 1.4, 10.0) - 0.25).abs() < 1e-4);
    assert!((qrc.line_progress_at(0, 2.0, 10.0) - 0.75).abs() < 1e-4);

    // Fallback to LRC when YRC absent
    let lrc_only = serde_json::json!({
        "code": 200,
        "lrc": { "lyric": "[00:02.00]第一句\n[00:06.00]第二句" }
    });
    let lrc_doc = parse_netease_lyric_json(&lrc_only, false).unwrap();
    assert!(!lrc_doc.has_word_timings());
    assert!((lrc_doc.line_progress_at(0, 4.0, 20.0) - 0.5).abs() < 1e-4);
    assert!((lrc_doc.line_progress_at(1, 13.0, 20.0) - 0.5).abs() < 1e-4);
}

#[test]
fn krc_word_timings_and_offset_shift_accurately() {
    use std::io::Write;
    const KEY: [u8; 16] = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2,
        0x6e, 0x69,
    ];
    let dir = std::env::temp_dir().join(format!(
        "pawkit-krc-words-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let raw_krc = "[ti:夜曲]\n[ar:周杰伦]\n[total:220000]\n[offset:500]\n[1000,2000]<0,500,0>为你<500,1000,0>弹奏";
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(raw_krc.as_bytes()).unwrap();
    let mut krc_bytes = b"krc1".to_vec();
    krc_bytes.extend(
        enc.finish()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ KEY[i % 16]),
    );
    std::fs::write(
        dir.join("周杰伦 - 夜曲-0123456789abcdef0123456789abcdef.krc"),
        krc_bytes,
    )
    .unwrap();

    let doc = read_kugou_directory(&dir, "夜曲", "周杰伦", 220.0).unwrap();
    assert!(doc.has_word_timings());
    assert_eq!(doc.lines[0].text, "为你弹奏");
    // Line start 1.0s + 0.5s offset = 1.5s; words start at 1.5s (dur 0.5s) and 2.0s (dur 1.0s)
    assert!((doc.lines[0].time_secs - 1.5).abs() < 1e-4);
    let words = doc.line_words_at(0);
    assert_eq!(words.len(), 2);
    assert!((words[0].start_secs - 1.5).abs() < 1e-4);
    assert!((words[0].duration_secs - 0.5).abs() < 1e-4);
    assert!((words[1].start_secs - 2.0).abs() < 1e-4);
    assert!((words[1].duration_secs - 1.0).abs() < 1e-4);
    // At 1.75s: halfway through "为你" (2 of 4 chars) -> 0.25
    assert!((doc.line_progress_at(0, 1.75, 220.0) - 0.25).abs() < 1e-4);
    // At 2.50s: halfway through "弹奏" (2..4 of 4 chars) -> 0.75
    assert!((doc.line_progress_at(0, 2.50, 220.0) - 0.75).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enhanced_lrc_word_timings_and_cache_roundtrip_preserve_karaoke_progress() {
    let raw = concat!(
        "[offset:200]\n",
        "[00:01.00]<00:01.00>青<00:01.40>衣<00:02.00>水袖<00:02.80>\n",
        "[00:05.00]普通<00:05.50>词句\n",
        "[00:07.00]无逐字尾句\n",
    );
    let doc = parse_lrc(raw);
    assert!(doc.has_word_timings());
    assert_eq!(doc.lines.len(), 3);
    assert_eq!(doc.lines[0].text, "青衣水袖");
    assert_eq!(doc.lines[1].text, "普通词句");
    assert_eq!(doc.lines[2].text, "无逐字尾句");

    // Line 0 (+0.2s offset): "青" 1.2..1.6, "衣" 1.6..2.2, "水袖" 2.2..3.0
    let w0 = doc.line_words_at(0);
    assert_eq!(w0.len(), 3);
    assert!((w0[0].start_secs - 1.2).abs() < 1e-4);
    assert!((w0[0].duration_secs - 0.4).abs() < 1e-4);
    assert!((w0[2].start_secs - 2.2).abs() < 1e-4);
    assert!((w0[2].duration_secs - 0.8).abs() < 1e-4);
    assert!((doc.line_progress_at(0, 1.4, 20.0) - 0.125).abs() < 1e-4);
    assert!((doc.line_progress_at(0, 2.6, 20.0) - 0.75).abs() < 1e-4);

    // Line 1 (prefix before first tag): "普通" 5.2..5.7, "词句" 5.7..7.2
    let w1 = doc.line_words_at(1);
    assert_eq!(w1.len(), 2);
    assert_eq!((w1[0].char_start, w1[0].char_end), (0, 2));
    assert_eq!((w1[1].char_start, w1[1].char_end), (2, 4));
    assert!((doc.line_progress_at(1, 5.45, 20.0) - 0.25).abs() < 1e-4);

    // Line 2 (standard LRC linear fallback using fallback_end_secs=11.2 -> duration 4.0s)
    assert!(doc.line_words_at(2).is_empty());
    assert!((doc.line_progress_at(2, 9.2, 11.2) - 0.5).abs() < 1e-4);

    // Disk cache round-trip keeps word timings intact
    let cache_file = std::env::temp_dir().join(format!(
        "pawkit-elrc-cache-{}-{:?}.lrc",
        std::process::id(),
        std::thread::current().id()
    ));
    write_cache(&cache_file, &doc);
    let reloaded = read_cache(&cache_file).unwrap();
    assert!(reloaded.has_word_timings());
    assert_eq!(reloaded.lines[0].text, "青衣水袖");
    assert!((reloaded.line_progress_at(0, 2.6, 20.0) - 0.75).abs() < 1e-3);
    let _ = std::fs::remove_file(&cache_file);
}

#[test]
fn cache_budget_evicts_oldest_entries_and_bounded_reader_rejects_oversize() {
    let dir = std::env::temp_dir().join(format!("pawkit-lyrics-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let keep = dir.join("keep.lrc");
    for i in 0..5usize {
        let p = dir.join(format!("item-{i}.lrc"));
        std::fs::write(&p, "[00:01.00]line\n").unwrap();
        std::thread::sleep(Duration::from_millis(15));
    }
    std::fs::write(&keep, "[00:01.00]newest\n").unwrap();
    enforce_cache_budget(&dir, &keep, 3, 1024 * 1024);

    let remaining: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert!(remaining.len() <= 3);
    assert!(keep.exists());

    let big = dir.join("big.lrc");
    std::fs::write(&big, "a".repeat(256)).unwrap();
    assert!(read_text_bounded(&big, 128).is_none());
    assert_eq!(read_text_bounded(&big, 256).map(|s| s.len()), Some(256));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_concert_band_credits_strip_cleanly_so_intro_precedes_first_vocal_line() {
    let raw_lrc = concat!(
        "[00:00.000] 作词 : 姚若龙\n",
        "[00:01.000] 作曲 : 陈小霞\n",
        "[00:02.000] 原唱 : 王艳薇\n",
        "[00:03.000] 音乐总监 : 谷粟\n",
        "[00:04.000] 音响总监 : 金少刚\n",
        "[00:05.000] 舞台总监 : 某某\n",
        "[00:06.000] 音乐设计 : 王凯\n",
        "[00:07.000] 改编编曲 : 谷粟\n",
        "[00:08.000] 音乐统筹 : 铭铭\n",
        "[00:09.000] 乐队统筹 : 笑笑\n",
        "[00:10.000] 键盘 : 达日丹\n",
        "[00:11.000] 吉他 : 劳国贤\n",
        "[00:12.000] 贝斯 : 韩阳\n",
        "[00:13.000] 鼓 : 郝稷伦\n",
        "[00:14.000] 打击乐 : 刘恒\n",
        "[00:15.000] 和音 : 爱之音合音组\n",
        "[00:16.000] 弦乐 : 国际首席爱乐乐团\n",
        "[00:17.000] PGM : 杨阳\n",
        "[00:18.000]\n",
        "[00:24.800]说不出你哪里变了\n",
        "[00:29.500]吉他轻轻弹着回忆\n",
        "[00:34.200]鼓起勇气离开我的依赖\n",
        "[00:38.600]男：再见旧时光\n",
        "[04:45.000]现场混音/母带 : 林梦洋\n",
    );
    let doc = parse_lrc(raw_lrc);
    assert!(doc.synced);
    assert_eq!(doc.lines.len(), 4);
    assert!((doc.lines[0].time_secs - 24.8).abs() < 0.01);
    assert_eq!(doc.lines[0].text, "说不出你哪里变了");
    assert_eq!(doc.lines[1].text, "吉他轻轻弹着回忆");
    assert_eq!(doc.lines[2].text, "鼓起勇气离开我的依赖");
    assert_eq!(doc.lines[3].text, "男：再见旧时光");

    let intro_media = MediaSnapshot {
        title: "离开我的依赖 (live)".into(),
        artist: "王艳薇".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(3344662442),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 12.0,
        duration_secs: 293.813,
        has_timeline: true,
        ..Default::default()
    };
    let snap = LyricsSnapshot {
        track_key: intro_media.track_key(),
        title: intro_media.title.clone(),
        artist: intro_media.artist.clone(),
        sync_state: SyncState::Synced,
        doc: Some(doc),
        ..Default::default()
    };
    // 首句人声（24.8s）前 active_line_timing 为 None，上层音乐面板据此渲染「前奏」而非演职员或「间奏」
    assert_eq!(snap.active_line_timing(&intro_media, None), None);
    assert_eq!(snap.active_line_text(Some(&intro_media)), None);

    let vocal_media = MediaSnapshot {
        position_secs: 25.0,
        ..intro_media
    };
    assert_eq!(
        snap.active_line_text(Some(&vocal_media)),
        Some("说不出你哪里变了")
    );

    let raw_yrc = concat!(
        "[1000,1000](1000,600,0)音乐总监(1600,100,0) : (1700,300,0)谷粟\n",
        "[2000,1000](2000,600,0)PGM(2600,100,0) : (2700,300,0)杨阳\n",
        "[24800,3200](24800,800,0)说不出(25600,2400,0)你哪里变了\n",
    );
    let yrc_doc = parse_ms_timed_lines(raw_yrc).unwrap();
    assert_eq!(yrc_doc.lines[0].text, "说不出你哪里变了");
    assert!((yrc_doc.lines[0].time_secs - 24.8).abs() < 0.01);
    assert_eq!(yrc_doc.index_at(12.0, 0), None);
}
