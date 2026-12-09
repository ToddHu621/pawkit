use crate::cache::{
    cache_path, find_local_lrc, netease_id_cache_path, read_cache, read_negative,
    read_player_native_cache, write_cache, write_negative,
};
use crate::matching::{romanized, song_relation};
use crate::model::{FetchError, LyricsConfig, LyricsDoc, LyricsSnapshot, SyncState};
use crate::providers::{
    fetch_kugou_online, fetch_netease_song, fetch_online_detail_with, fetch_qqmusic,
};
use pawkit_core::media::MediaSnapshot;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrackProbe {
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) source: String,
    pub(crate) song_id: Option<u64>,
    pub(crate) duration_secs: f64,
    pub(crate) has_timeline: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SongChange {
    /// 换了一首歌：立即清空旧歌词并拒绝上一首的迟到结果。
    Different,
    /// 同一首歌，仅时长、写法、专辑、song_id 或空歌手补全：已有同步歌词时保留不闪烁。
    Same,
    /// 同一首歌，歌手署名发生补全（如单人主艺人补全为合唱）：保留已有歌词并在后台静默复核。
    Refined,
}

fn classify_track_change(previous: &TrackProbe, next: &TrackProbe) -> SongChange {
    if !previous.source.eq_ignore_ascii_case(&next.source) {
        return SongChange::Different;
    }
    if let (Some(old_id), Some(new_id)) = (previous.song_id, next.song_id) {
        return if old_id == new_id {
            SongChange::Same
        } else {
            SongChange::Different
        };
    }
    if previous.duration_secs > 0.0
        && next.duration_secs > 0.0
        && (previous.duration_secs - next.duration_secs).abs() > 3.0
    {
        return SongChange::Different;
    }
    match song_relation(&previous.title, &previous.artist, &next.title, &next.artist) {
        Some(true) => SongChange::Same,
        Some(false) => SongChange::Refined,
        None => SongChange::Different,
    }
}

enum LyricsCmd {
    Config(LyricsConfig),
    Track(Option<TrackProbe>),
    RetryCurrent,
}

pub(crate) struct LyricsPublication {
    pub(crate) snapshot: Arc<LyricsSnapshot>,
    pub(crate) probe: Option<TrackProbe>,
    pub(crate) worker_config: Option<LyricsConfig>,
    pub(crate) generation: u64,
}

impl LyricsPublication {
    pub(crate) fn publish(&mut self, generation: u64, mut snapshot: LyricsSnapshot) -> bool {
        if self.generation != generation {
            return false;
        }
        let expected_key = self.probe.as_ref().map(|p| p.key.as_str()).unwrap_or("");
        if snapshot.track_key != expected_key {
            return false;
        }
        snapshot.offset_ms = self.snapshot.offset_ms;
        self.snapshot = Arc::new(snapshot);
        true
    }
}

pub struct LyricsService {
    pub(crate) shared: Arc<Mutex<LyricsPublication>>,
    cmd_tx: Sender<(u64, LyricsCmd)>,
    network_requests: Arc<AtomicU64>,
}

impl LyricsService {
    pub fn start(on_update: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Mutex::new(LyricsPublication {
            snapshot: Arc::new(LyricsSnapshot {
                sync_state: SyncState::Disabled,
                status_message: "歌词已关闭".into(),
                ..Default::default()
            }),
            probe: None,
            worker_config: None,
            generation: 0,
        }));
        let shared_bg = shared.clone();
        let (tx, rx) = mpsc::channel::<(u64, LyricsCmd)>();
        let network_requests = Arc::new(AtomicU64::new(0));
        let net_counter = network_requests.clone();

        std::thread::Builder::new()
            .name("pawkit-lyrics".into())
            .spawn(move || {
                worker_loop(shared_bg, rx, net_counter, on_update);
            })
            .ok();

        Self {
            shared,
            cmd_tx: tx,
            network_requests,
        }
    }

    pub fn sync_config(&self, mut cfg: LyricsConfig) {
        let mut shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        let offset_ms = std::mem::take(&mut cfg.offset_ms);
        if shared.snapshot.offset_ms != offset_ms {
            Arc::make_mut(&mut shared.snapshot).offset_ms = offset_ms;
        }

        // 手动校准立即生效，也不打断正在进行的歌曲查询。
        if shared.worker_config.as_ref() != Some(&cfg) {
            shared.worker_config = Some(cfg.clone());
            self.send(&mut shared, LyricsCmd::Config(cfg));
        }
    }

    pub fn sync_media(&self, media: Option<&MediaSnapshot>) {
        let probe = media.map(|m| TrackProbe {
            key: m.track_key(),
            title: m.title.clone(),
            artist: m.artist.clone(),
            source: m.source.clone(),
            song_id: m.song_id,
            duration_secs: m.duration_secs,
            has_timeline: m.has_timeline,
        });
        let mut shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        if shared.probe != probe {
            let change = match (&shared.probe, &probe) {
                (Some(prev), Some(next)) => classify_track_change(prev, next),
                (None, None) => SongChange::Same,
                _ => SongChange::Different,
            };
            let keep_disabled = shared.snapshot.sync_state == SyncState::Disabled;
            if change == SongChange::Different {
                // 切歌瞬间同步清空上一首的歌词文档，杜绝跨歌串词
                shared.snapshot = Arc::new(LyricsSnapshot {
                    track_key: probe.as_ref().map(|p| p.key.clone()).unwrap_or_default(),
                    title: probe.as_ref().map(|p| p.title.clone()).unwrap_or_default(),
                    artist: probe.as_ref().map(|p| p.artist.clone()).unwrap_or_default(),
                    sync_state: if keep_disabled {
                        SyncState::Disabled
                    } else {
                        SyncState::Unavailable
                    },
                    loading: probe.is_some() && !keep_disabled,
                    status_message: if keep_disabled {
                        "歌词已关闭".into()
                    } else if probe.is_some() {
                        "正在查找歌词…".into()
                    } else {
                        "当前无播放曲目".into()
                    },
                    offset_ms: shared.snapshot.offset_ms,
                    show_translation: shared.snapshot.show_translation,
                    ..Default::default()
                });
            } else if let Some(next) = &probe {
                // 同一首歌补全时长、song_id、专辑或歌手署名：保留已有歌词，不闪「正在查找歌词…」
                let snap = Arc::make_mut(&mut shared.snapshot);
                snap.track_key = next.key.clone();
                snap.title = next.title.clone();
                snap.artist = next.artist.clone();
                if !keep_disabled {
                    if let Some(doc) = &snap.doc {
                        if doc.synced && !doc.instrumental {
                            snap.sync_state = if next.has_timeline {
                                SyncState::Synced
                            } else {
                                SyncState::NoProgress
                            };
                        }
                    }
                }
            }
            shared.probe = probe.clone();
            self.send(&mut shared, LyricsCmd::Track(probe));
        }
    }

    pub fn retry_current(&self) {
        self.enqueue(LyricsCmd::RetryCurrent);
    }

    /// 主动切歌（上一首 / 下一首）瞬间立即作废上一首在途查询并清空旧歌词，避免 SMTC 延迟期间残留上一首歌词。
    pub fn clear_for_track_skip(&self) {
        let mut shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        shared.generation = shared.generation.wrapping_add(1);
        let keep_disabled = shared.snapshot.sync_state == SyncState::Disabled;
        if keep_disabled {
            return;
        }
        shared.snapshot = Arc::new(LyricsSnapshot {
            track_key: String::new(),
            title: String::new(),
            artist: String::new(),
            sync_state: SyncState::Unavailable,
            loading: true,
            status_message: "正在查找歌词…".into(),
            offset_ms: shared.snapshot.offset_ms,
            show_translation: shared.snapshot.show_translation,
            ..Default::default()
        });
    }

    fn enqueue(&self, command: LyricsCmd) {
        let mut shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        self.send(&mut shared, command);
    }

    fn send(&self, shared: &mut LyricsPublication, command: LyricsCmd) {
        shared.generation = shared.generation.wrapping_add(1);
        let _ = self.cmd_tx.send((shared.generation, command));
    }

    pub fn snapshot(&self) -> Arc<LyricsSnapshot> {
        let shared = self.shared.lock().unwrap_or_else(|err| err.into_inner());
        Arc::clone(&shared.snapshot)
    }

    /// 诊断与测试辅助：累计发出的歌词联网请求数（关闭联网时严格为 0）。
    pub fn network_requests_count(&self) -> u64 {
        self.network_requests.load(Ordering::Relaxed)
    }
}

fn worker_loop(
    shared_bg: Arc<Mutex<LyricsPublication>>,
    rx: Receiver<(u64, LyricsCmd)>,
    net_counter: Arc<AtomicU64>,
    on_update: impl Fn(),
) {
    let mut cfg = LyricsConfig::default();
    let mut current_track: Option<TrackProbe> = None;
    let mut cached_probe: Option<TrackProbe> = None;
    let mut cached_track_key = String::new();
    let mut cached_song_id: Option<u64> = None;
    let mut cached_duration_secs: f64 = 0.0;
    let mut cached_doc: Option<LyricsDoc> = None;
    let mut cached_err: Option<FetchError> = None;

    let publish = |generation, snapshot| {
        let changed = shared_bg.lock().unwrap_or_else(|err| err.into_inner())
            .publish(generation, snapshot);
        if changed {
            on_update();
        }
        changed
    };
    while let Ok((mut generation, first)) = rx.recv() {
        let mut retry = false;
        let mut config_invalidated = false;

        let mut apply = |cmd: LyricsCmd| match cmd {
            LyricsCmd::Config(new_cfg) => {
                if new_cfg != cfg {
                    // 如果开启了歌词、联网或切换了译文/目录，清掉旧缓存以便重查
                    if (!cfg.enabled && new_cfg.enabled)
                        || (!cfg.network_enabled && new_cfg.network_enabled)
                        || (cfg.show_translation != new_cfg.show_translation)
                        || (cfg.local_dir != new_cfg.local_dir)
                    {
                        cached_track_key.clear();
                        config_invalidated = true;
                    }
                    cfg = new_cfg;
                }
            }
            LyricsCmd::Track(probe) => {
                if probe.is_none() {
                    cached_probe = None;
                    cached_track_key.clear();
                    cached_doc = None;
                    cached_err = None;
                    cached_song_id = None;
                    cached_duration_secs = 0.0;
                }
                if probe != current_track {
                    current_track = probe;
                }
            }
            LyricsCmd::RetryCurrent => {
                retry = true;
            }
        };

        apply(first);
        while let Ok((next_generation, more)) = rx.try_recv() {
            generation = next_generation;
            apply(more);
        }

        if !cfg.enabled {
            publish(generation, LyricsSnapshot {
                    track_key: current_track
                        .as_ref()
                        .map(|p| p.key.clone())
                        .unwrap_or_default(),
                    title: current_track
                        .as_ref()
                        .map(|p| p.title.clone())
                        .unwrap_or_default(),
                    artist: current_track
                        .as_ref()
                        .map(|p| p.artist.clone())
                        .unwrap_or_default(),
                    sync_state: SyncState::Disabled,
                    status_message: "歌词已关闭".into(),
                    doc: None,
                    offset_ms: 0,
                    show_translation: cfg.show_translation,
                    loading: false,
                    last_error: None,
            });
            continue;
        }

        let Some(track) = current_track.clone() else {
            cached_probe = None;
            cached_track_key.clear();
            cached_doc = None;
            cached_err = None;
            cached_song_id = None;
            cached_duration_secs = 0.0;
            publish(generation, LyricsSnapshot {
                    sync_state: SyncState::Unavailable,
                    status_message: "当前无播放曲目".into(),
                    show_translation: cfg.show_translation,
                    ..Default::default()
            });
            continue;
        };

        let song_change = cached_probe
            .as_ref()
            .map_or(SongChange::Different, |prev| classify_track_change(prev, &track));
        if song_change == SongChange::Different {
            cached_probe = None;
            cached_track_key.clear();
            cached_doc = None;
            cached_err = None;
            cached_song_id = None;
            cached_duration_secs = 0.0;
        }

        let has_synced = cached_doc.as_ref().is_some_and(|d| d.synced);
        // 若切歌首帧尚未拿到 song_id / 歌手 / duration_secs，待补全后仅在尚未获得可靠同步歌词时自动复核；
        // 已有有效同步歌词时绝不清空或闪出「正在查找歌词…」。
        let song_id_upgraded =
            track.song_id.is_some() && track.song_id != cached_song_id && !has_synced;
        let artist_arrived = !has_synced
            && cached_probe
                .as_ref()
                .is_some_and(|p| p.artist.trim().is_empty())
            && !track.artist.trim().is_empty();
        let duration_arrived_needs_recheck = cached_duration_secs <= 0.0
            && track.duration_secs > 1.0
            && cached_song_id.is_none()
            && cached_doc.as_ref().is_none_or(|doc| {
                !doc.source_label.starts_with("本地")
                    && !doc.source_label.contains("本地缓存")
                    && doc.lines.last().is_some_and(|last| {
                        let max_t = f64::from(last.time_secs);
                        max_t > track.duration_secs + 6.0
                            || (track.duration_secs > 60.0 && max_t < track.duration_secs * 0.35)
                    })
            });

        let needs_lookup = retry
            || config_invalidated
            || song_change == SongChange::Different
            || song_change == SongChange::Refined
            || cached_track_key.is_empty()
            || song_id_upgraded
            || artist_arrived
            || duration_arrived_needs_recheck;

        if needs_lookup {
            let show_loading = cached_doc.is_none() || retry || config_invalidated;
            if show_loading
                && !publish(
                    generation,
                    LyricsSnapshot {
                        track_key: track.key.clone(),
                        title: track.title.clone(),
                        artist: track.artist.clone(),
                        sync_state: SyncState::Unavailable,
                        status_message: "正在查找歌词…".into(),
                        loading: true,
                        show_translation: cfg.show_translation,
                        ..Default::default()
                    },
                )
            {
                continue;
            }

            let res = resolve_lyrics(&track, &cfg, retry, &net_counter);

            let keep_existing_synced = has_synced && !retry && !config_invalidated;
            cached_probe = Some(track.clone());
            cached_track_key = track.key.clone();
            cached_song_id = track.song_id;
            cached_duration_secs = track.duration_secs;
            match res {
                Ok(doc) if !keep_existing_synced || doc.synced => {
                    cached_doc = Some(doc);
                    cached_err = None;
                }
                Ok(_) => {
                    // 已有同步歌词且静默复核仅返回非同步文本时，继续沿用已有同步歌词
                }
                Err(_) if keep_existing_synced => {
                    // 同一首歌补全署名/信息期间复核未命中或离线时，绝不抹掉已有同步歌词
                }
                Err(e) => {
                    cached_doc = None;
                    cached_err = Some(e);
                }
            }
        } else {
            cached_probe = Some(track.clone());
            cached_track_key = track.key.clone();
            if track.song_id.is_some() {
                cached_song_id = track.song_id;
            }
            if track.duration_secs > 0.0 {
                cached_duration_secs = track.duration_secs;
            }
        }

        let (sync_state, status_message, last_error) = match &cached_doc {
            Some(doc) if doc.instrumental => (
                SyncState::Instrumental,
                format!("纯音乐 · {}", doc.source_label),
                None,
            ),
            Some(doc) if !doc.synced => (
                SyncState::UnsyncedOnly,
                format!("仅纯文本歌词 · {}", doc.source_label),
                None,
            ),
            Some(doc) if track.has_timeline => (
                SyncState::Synced,
                format!("已同步 · {}", doc.source_label),
                None,
            ),
            Some(doc) => (
                SyncState::NoProgress,
                format!("播放器未提供进度 · {}", doc.source_label),
                None,
            ),
            None => {
                let msg = if !cfg.network_enabled {
                    "未找到本地歌词（网络查词已关闭）".to_string()
                } else if let Some(err) = &cached_err {
                    err.label().to_string()
                } else {
                    "暂无歌词".to_string()
                };
                (
                    SyncState::Unavailable,
                    msg.clone(),
                    cached_err.as_ref().map(|e| e.label().to_string()),
                )
            }
        };

        publish(generation, LyricsSnapshot {
                track_key: track.key.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                sync_state,
                status_message,
                doc: cached_doc.clone(),
                offset_ms: 0,
                show_translation: cfg.show_translation,
                loading: false,
                last_error,
        });
    }
}

fn resolve_lyrics(
    track: &TrackProbe,
    cfg: &LyricsConfig,
    manual_retry: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    // 1. 始终先查用户本地 LRC 目录（0 网络请求）
    if let Some(doc) = find_local_lrc(&cfg.local_dir, &track.title, &track.artist) {
        return Ok(doc);
    }

    // 2. 查常见播放器本机歌词缓存（网易云 / 酷狗 / 酷我，0 网络请求）
    if let Some(doc) = read_player_native_cache(track, cfg.show_translation) {
        return Ok(doc);
    }

    // 3. 网易云按 song_id 本地缓存优先（0 网络请求）
    let is_netease = track.source.eq_ignore_ascii_case("cloudmusic.exe");
    if is_netease {
        if let Some(id) = track.song_id.filter(|id| *id > 0) {
            let id_cache = netease_id_cache_path(id);
            if let Some(doc) = read_cache(&id_cache).filter(|d| !romanized(&track.title, d)) {
                return Ok(doc);
            }
        }
    }

    // 4. 查通用本地缓存（仅当已知时长时信任磁盘缓存，避免首帧 duration=0 命中不带时长的旧盲搜缓存）
    let can_persist_by_duration = track.duration_secs > 1.0;
    let cache_file = cache_path(&track.title, &track.artist, track.duration_secs);
    if can_persist_by_duration {
        if let Some(doc) = read_cache(&cache_file).filter(|d| !romanized(&track.title, d)) {
            return Ok(doc);
        }
    }

    // 5. 严格门控：未开启网络查词时绝不发送任何 HTTP 请求
    if !cfg.network_enabled {
        return Err(FetchError::NotFound);
    }

    // QQ 音乐与酷狗优先向同源曲库请求，以保证原生时间轴对齐
    let is_qq = track.source.to_ascii_lowercase().contains("qqmusic");
    let is_kugou = track.source.to_ascii_lowercase().contains("kugou");

    if is_qq && !track.title.trim().is_empty() && !track.artist.trim().is_empty() {
        if let Ok(doc) = fetch_qqmusic(
            "https://c.y.qq.com",
            &track.title,
            &track.artist,
            track.duration_secs,
            cfg.show_translation,
            net_counter,
        ) {
            if doc.synced && !romanized(&track.title, &doc) {
                if can_persist_by_duration {
                    write_cache(&cache_file, &doc);
                }
                return Ok(doc);
            }
        }
    } else if is_kugou && !track.title.trim().is_empty() && !track.artist.trim().is_empty() {
        if let Ok(doc) = fetch_kugou_online(
            &track.title,
            &track.artist,
            track.duration_secs,
            net_counter,
        ) {
            if doc.synced && !romanized(&track.title, &doc) {
                if can_persist_by_duration {
                    write_cache(&cache_file, &doc);
                }
                return Ok(doc);
            }
        }
    }

    if is_netease {
        if let Some(id) = track.song_id.filter(|id| *id > 0) {
            let id_cache = netease_id_cache_path(id);
            let skip_by_neg = !manual_retry && read_negative(&id_cache).is_some();
            if skip_by_neg {
                if let Some(remembered) = read_negative(&id_cache) {
                    return remembered;
                }
            } else {
                match fetch_netease_song("https://music.163.com", id, cfg.show_translation, net_counter) {
                    Ok(doc) if doc.synced => {
                        if !romanized(&track.title, &doc) {
                            write_cache(&id_cache, &doc);
                        }
                        return Ok(doc);
                    }
                    Ok(plain) => {
                        let (other, failed) = fetch_online_detail_with(
                            &track.title,
                            &track.artist,
                            track.duration_secs,
                            cfg.show_translation,
                            true,
                            net_counter,
                        );
                        if let Ok(doc) = &other {
                            if doc.synced {
                                if !romanized(&track.title, doc) {
                                    write_cache(&id_cache, doc);
                                }
                                return other;
                            }
                        }
                        if !failed {
                            write_negative(&id_cache, Some(&plain));
                        }
                        return Ok(plain);
                    }
                    // 按 ID 限流或暂不可达时仍继续关键词搜索兜底
                    Err(_) => {}
                }
            }
        }
    }

    if track.title.trim().is_empty() || track.artist.trim().is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }

    if !manual_retry && can_persist_by_duration {
        if let Some(remembered) = read_negative(&cache_file) {
            return remembered;
        }
    }

    let (result, failed) = fetch_online_detail_with(
        &track.title,
        &track.artist,
        track.duration_secs,
        cfg.show_translation,
        false,
        net_counter,
    );
    if can_persist_by_duration {
        match &result {
            Ok(doc) if doc.synced => {
                if !romanized(&track.title, doc) {
                    write_cache(&cache_file, doc);
                }
            }
            Ok(doc) if !failed => write_negative(&cache_file, Some(doc)),
            Err(FetchError::NotFound) if !failed => write_negative(&cache_file, None),
            _ => {}
        }
    }
    result
}
