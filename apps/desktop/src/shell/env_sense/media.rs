//! 系统媒体感知服务、时间线和播放控制状态。

mod netease_native;
#[cfg(windows)]
mod smtc;
pub mod spectrum;

pub use spectrum::{live_spectrum_bands, sync_spectrum_demand};

/// 活跃 SMTC 媒体会话摘要，供百宝袋音乐页多播放器切换与固定控制源使用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaSourceInfo {
    pub source: String,
    pub title: String,
    pub playing: bool,
}

/// 检查来源进程 / AppId 是否命中用户音乐忽略名单（大小写不敏感，可省略 `.exe`）。
pub fn is_ignored_media_source(source: &str, ignored: &[String]) -> bool {
    let low = source.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    let stem = low.strip_suffix(".exe").unwrap_or(&low);
    ignored.iter().any(|item| {
        let c = item.trim().to_ascii_lowercase();
        if c.is_empty() {
            return false;
        }
        let c_stem = c.strip_suffix(".exe").unwrap_or(&c);
        low == c || stem == c_stem || low.contains(c_stem)
    })
}

#[cfg(windows)]
use self::smtc::{
    execute_smtc_transport, is_media_source_process_alive, poll_smtc_session, MediaEvents,
    SmtcThumbCache,
};
use crate::shell::resources::CONTROL_DROPPED;
#[cfg(windows)]
use crate::shell::resources::{GUARD, MEDIA_CONTROL, MEDIA_POLLER};
#[cfg(windows)]
use pawkit_core::media::snapshots_meaningfully_equal;
use pawkit_core::media::{MediaPlaybackState, MediaSnapshot, MediaThumbnail, MediaTransport};
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) fn is_apple_music_source(source: &str) -> bool {
    let low = source.trim().to_ascii_lowercase();
    low.contains("applemusic") || low == "itunes.exe"
}

pub(crate) fn is_dedicated_music_source(source: &str) -> bool {
    let low = source.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    is_apple_music_source(&low)
        || [
            "cloudmusic",
            "netease",
            "qqmusic",
            "kugou",
            "kwmusic",
            "kuwo",
            "spotify",
            "sodamusic",
            "汽水",
            "bodian",
            "foobar2000",
            "musicbee",
            "aimp",
            "yesplaymusic",
            "lx-music",
            "lxmusic",
            "cider",
            "listen1",
            "dopamine",
        ]
        .iter()
        .any(|k| low.contains(k))
}

pub(crate) fn is_browser_source(source: &str) -> bool {
    let low = source.trim().to_ascii_lowercase();
    [
        "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc",
    ]
    .iter()
    .any(|b| low.contains(b))
}

/// Apple Music Windows 会话常将 `<歌手> — <专辑>` 塞进 `Artist` 字段并留空 `Album`，
/// 剥离后既保证界面第 2 行只显示干净歌手名，又避免污染在线查词歌手匹配。
pub(crate) fn normalize_apple_music_metadata(
    source: &str,
    artist: String,
    album: String,
) -> (String, String) {
    if !is_apple_music_source(source) {
        return (artist, album);
    }
    if let Some((singer, record)) = artist.split_once(" — ") {
        let singer = singer.trim();
        let record = record.trim();
        if !singer.is_empty() && !record.is_empty() {
            if album.trim().is_empty() {
                return (singer.to_string(), record.to_string());
            }
            if record == album.trim() {
                return (singer.to_string(), album);
            }
        }
    }
    (artist, album)
}

/// 判断 SMTC 会话是否为网页短视频/视频页，避免看 B 站/抖音视频时误把视频标题当作正在听的歌曲。
pub fn is_likely_video_title_or_source(
    title: &str,
    artist: &str,
    album: &str,
    source: &str,
    playback_type_code: Option<i32>,
) -> bool {
    if playback_type_code == Some(2) {
        return true;
    }
    let t_low = title.trim().to_lowercase();
    if [
        " - 抖音",
        " - youtube",
        "_哔哩哔哩_bilibili",
        " - 哔哩哔哩",
        " - acfun",
        " - twitch",
    ]
    .iter()
    .any(|suf| t_low.ends_with(suf))
    {
        return true;
    }
    if is_browser_source(source) {
        let alb_low = album.trim().to_lowercase();
        if ["youtube", "bilibili", "抖音", "哔哩哔哩", "twitch", "acfun"]
            .contains(&alb_low.as_str())
        {
            return true;
        }
        if alb_low.is_empty() && artist.trim().is_empty() {
            return true;
        }
    }
    false
}

/// 判断会话是否具备明确的音乐特征（独立音乐播放器优先；浏览器要求同时具备歌手与非空专辑信息，防止视频 UP 主名误判为歌曲）。
pub(crate) fn is_confirmed_music_session(
    title: &str,
    artist: &str,
    album: &str,
    source: &str,
    playback_type_code: Option<i32>,
) -> bool {
    if title.trim().is_empty()
        || is_likely_video_title_or_source(title, artist, album, source, playback_type_code)
    {
        return false;
    }
    if is_dedicated_music_source(source) {
        return true;
    }
    if is_browser_source(source) {
        return !album.trim().is_empty() && !artist.trim().is_empty();
    }
    !artist.trim().is_empty() || playback_type_code == Some(1)
}

/// 多会话排序键（越小越优先）：
/// 0: 正在播放的独立音乐播放器
/// 1: 正在播放的明确音乐会话（如网页版网易云/QQ音乐带完整专辑）
/// 2: 其他非视频正在播放会话
/// 3: 刚被用户暂停的当前聚焦音乐播放器（防止暂停音乐时跳到后台浏览器标签页，而其他会话开播时立即让位）
/// 4: 暂停中的独立音乐播放器
/// 5: 暂停中的明确音乐会话
/// 6: 暂停中的其他非视频会话
fn smtc_session_rank(
    snap: &MediaSnapshot,
    playback_type_code: Option<i32>,
    selected_source: &str,
    is_current_session: bool,
) -> (u8, u8, u8) {
    let dedicated = is_dedicated_music_source(&snap.source);
    let confirmed_music = is_confirmed_music_session(
        &snap.title,
        &snap.artist,
        &snap.album,
        &snap.source,
        playback_type_code,
    );
    let matches_selected =
        !selected_source.is_empty() && snap.source.eq_ignore_ascii_case(selected_source);
    let tier = if snap.playing {
        if dedicated {
            0
        } else if confirmed_music {
            1
        } else {
            2
        }
    } else if matches_selected && (dedicated || confirmed_music) {
        3
    } else if dedicated {
        4
    } else if confirmed_music {
        5
    } else {
        6
    };
    let sel_tie = if matches_selected { 0 } else { 1 };
    let cur_tie = if is_current_session { 0 } else { 1 };
    (tier, sel_tie, cur_tie)
}

#[derive(Clone, Debug)]
struct SampledMedia {
    snap: MediaSnapshot,
    event_time_ms: Option<u64>,
    has_event_time: bool,
    raw_position_secs: f64,
}

/// 本地外推播放时钟：部分播放器（如酷狗或未填充 `LastUpdatedTime` 的会话）在播放期间
/// 连续多次上报相同的 `Position`；保留首次采样基准时刻，使本地外推时钟持续平滑前进而不被每轮轮询拉回原地。
#[derive(Default)]
struct PlaybackClock {
    prev_key: String,
    prev_song_id: Option<u64>,
    prev_playing: bool,
    prev_raw_pos: f64,
    prev_sampled_at: Option<Instant>,
}

impl PlaybackClock {
    fn update(&mut self, sampled: &mut SampledMedia) {
        let media = &mut sampled.snap;
        if !media.has_timeline || media.timeline_updated_at.is_none() {
            *self = Self::default();
            return;
        }
        let key = media.track_key();
        if !sampled.has_event_time
            && media.playing
            && self.prev_playing
            && self.prev_key == key
            && self.prev_song_id == media.song_id
            && (sampled.raw_position_secs - self.prev_raw_pos).abs() < 1e-3
            && self.prev_sampled_at.is_some()
        {
            media.position_secs = self.prev_raw_pos;
            media.timeline_updated_at = self.prev_sampled_at;
            return;
        }
        self.prev_key = key;
        self.prev_song_id = media.song_id;
        self.prev_playing = media.playing;
        self.prev_raw_pos = sampled.raw_position_secs;
        self.prev_sampled_at = media.timeline_updated_at;
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// 整秒上报进度去抖动跟踪器：Apple Music 以整秒粒度上报进度，
/// 连续采样收敛歌曲真实起播区间 `[earliest_ms, latest_ms]` 取中点，消除 0.5~1.0s 整秒滞后与进度条回跳。
#[derive(Default)]
struct AppleWholeSecondTracker {
    track_key: String,
    duration_secs: f64,
    earliest_start_ms: f64,
    latest_start_ms: f64,
    active: bool,
}

impl AppleWholeSecondTracker {
    fn refine(
        &mut self,
        snap: &mut MediaSnapshot,
        raw_pos_secs: f64,
        event_time_ms: Option<u64>,
        now_utc_ms: Option<u64>,
    ) {
        if !is_apple_music_source(&snap.source)
            || !snap.playing
            || !snap.has_timeline
            || (raw_pos_secs - raw_pos_secs.round()).abs() > 1e-4
        {
            self.active = false;
            return;
        }
        let (Some(ev_ms), Some(now_ms)) = (event_time_ms, now_utc_ms) else {
            self.active = false;
            return;
        };
        let reported_ms = raw_pos_secs * 1000.0;
        let mut latest = ev_ms as f64 - reported_ms;
        let mut earliest = latest - 1000.0;
        let key = snap.track_key();
        if self.active
            && self.track_key == key
            && (self.duration_secs - snap.duration_secs).abs() < 0.5
            && self.earliest_start_ms < latest
            && earliest < self.latest_start_ms
        {
            earliest = earliest.max(self.earliest_start_ms);
            latest = latest.min(self.latest_start_ms);
        }
        self.track_key = key;
        self.duration_secs = snap.duration_secs;
        self.earliest_start_ms = earliest;
        self.latest_start_ms = latest;
        self.active = true;

        let mid_start_ms = 0.5 * (earliest + latest);
        let refined = ((now_ms as f64 - mid_start_ms) / 1000.0).max(0.0);
        snap.position_secs = if snap.duration_secs > 0.0 {
            refined.min(snap.duration_secs)
        } else {
            refined
        };
    }
}

/// 媒体元数据短时记忆：切歌或播放器缓冲瞬间若短暂漏报歌手、时长、`song_id` 或出现秒级舍入抖动，
/// 在 2 秒窗口内平稳补齐同一曲目的已知元数据，杜绝歌词闪烁重置或误切其他客户端。
#[derive(Default)]
struct MediaMetadataMemory {
    last: Option<(MediaSnapshot, Instant)>,
}

impl MediaMetadataMemory {
    fn stabilize(&mut self, snap: &mut Option<MediaSnapshot>, now: Instant) {
        let Some(media) = snap.as_mut() else {
            if let Some((old, at)) = &self.last {
                if now.saturating_duration_since(*at) <= Duration::from_millis(1800) {
                    *snap = Some(old.clone());
                    return;
                }
            }
            self.last = None;
            return;
        };

        if let Some((old, at)) = &self.last {
            let same_track = media.source.eq_ignore_ascii_case(&old.source)
                && same_netease_track_titles(&media.title, &old.title)
                && (media.song_id.is_none()
                    || old.song_id.is_none()
                    || media.song_id == old.song_id)
                && (media.artist.trim().is_empty()
                    || old.artist.trim().is_empty()
                    || same_artist_group(&media.artist, &old.artist));
            if same_track && now.saturating_duration_since(*at) <= Duration::from_secs(3) {
                if media.artist.trim().is_empty() && !old.artist.trim().is_empty() {
                    media.artist = old.artist.clone();
                }
                if media.album.trim().is_empty() && !old.album.trim().is_empty() {
                    media.album = old.album.clone();
                }
                if media.song_id.is_none() {
                    media.song_id = old.song_id;
                }
                if old.duration_secs > 0.0
                    && (media.duration_secs <= 0.0
                        || (media.duration_secs - old.duration_secs).abs() <= 1.0)
                {
                    media.duration_secs = old.duration_secs;
                }
                if media.thumbnail.is_none() {
                    media.thumbnail = old.thumbnail.clone();
                }
                // 不继承旧快照的 can_seek：以本轮实时轮询结果为准，避免已失效的 seek 能力残留。
            } else if !same_track {
                self.last = None;
            }
        }

        if !media.title.trim().is_empty() {
            self.last = Some((media.clone(), now));
        }
    }
}

const SEEK_HOLD_WINDOW: Duration = Duration::from_millis(2200);
const SEEK_CATCHUP_TOLERANCE_SECS: f64 = 1.8;

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
#[derive(Clone, Debug)]
struct PendingSeek {
    track_key: String,
    target_secs: f64,
    set_at: Instant,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn snapshot_position_at(media: &MediaSnapshot, now: Instant) -> Option<f64> {
    if !media.has_timeline {
        return None;
    }
    let mut pos = media.position_secs.max(0.0);
    if media.playing {
        if let Some(at) = media.timeline_updated_at {
            pos += now.saturating_duration_since(at).as_secs_f64();
        }
    }
    if media.duration_secs > 0.0 {
        pos = pos.min(media.duration_secs);
    }
    Some(pos)
}

/// 进度跳转防回弹保持器：跳转后短时锁定目标进度，直到播放器回报进度追上（±1.8s）、
/// 发生切歌或 2.2s 窗口到期，避免播放器尚未落稳时把进度条拉回旧位置。
#[derive(Default)]
struct SeekHold {
    pending: Option<PendingSeek>,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl SeekHold {
    fn record_seek(&mut self, snap: &MediaSnapshot, target_secs: f64, now: Instant) {
        if !target_secs.is_finite() || target_secs < 0.0 {
            return;
        }
        let clamped = if snap.duration_secs > 0.0 {
            target_secs.clamp(0.0, snap.duration_secs)
        } else {
            target_secs.max(0.0)
        };
        self.pending = Some(PendingSeek {
            track_key: snap.track_key(),
            target_secs: clamped,
            set_at: now,
        });
    }

    fn clear(&mut self) {
        self.pending = None;
    }

    fn clear_if_target(&mut self, target_secs: f64) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| (p.target_secs - target_secs).abs() < 0.5)
        {
            self.pending = None;
        }
    }

    #[cfg(test)]
    fn is_active(&self) -> bool {
        self.pending.is_some()
    }

    fn apply(&mut self, snap: &mut Option<MediaSnapshot>, now: Instant) {
        let Some(pending) = self.pending.clone() else {
            return;
        };
        let Some(media) = snap.as_mut() else {
            self.pending = None;
            return;
        };
        if media.track_key() != pending.track_key
            || now.saturating_duration_since(pending.set_at) >= SEEK_HOLD_WINDOW
        {
            self.pending = None;
            return;
        }

        let elapsed = now.saturating_duration_since(pending.set_at).as_secs_f64();
        let mut expected = if media.playing {
            pending.target_secs + elapsed
        } else {
            pending.target_secs
        };
        if media.duration_secs > 0.0 {
            expected = expected.min(media.duration_secs);
        }

        let caught_up = snapshot_position_at(media, now).is_some_and(|polled| {
            (polled - expected).abs() <= SEEK_CATCHUP_TOLERANCE_SECS
                || (polled - pending.target_secs).abs() <= SEEK_CATCHUP_TOLERANCE_SECS
        });
        if caught_up {
            self.pending = None;
            return;
        }

        media.position_secs = if media.duration_secs > 0.0 {
            pending.target_secs.min(media.duration_secs)
        } else {
            pending.target_secs
        };
        media.has_timeline = true;
        media.timeline_updated_at = Some(pending.set_at);
    }
}

#[cfg(any(windows, test))]
fn is_native_polled_media_source(source: &str) -> bool {
    matches!(
        source.trim().to_ascii_lowercase().as_str(),
        "cloudmusic.exe" | "kugou" | "kugou.exe" | "kwmusic.exe" | "bodian_pc.exe"
    )
}

/// 根据 SMTC 事件订阅是否就绪及播放器来源决定兜底轮询等待时长：
/// - 无活跃媒体会话（`!playing && source.trim().is_empty()`）时放慢至 5000ms（事件就绪）/ 3000ms（事件不可用），
///   新会话启动或状态变化时仍由 `MediaEvents` 毫秒级即时唤醒；
/// - 存在媒体会话且事件就绪（非原生日志/内存轮询播放器）时放慢至 1000ms（播放中）/ 3000ms（暂停态）；
/// - 事件不可用或播放器依赖原生日志/内存轮询时保持 400ms（播放中）/ 1200ms（暂停态）。
#[cfg(any(windows, test))]
fn media_poll_wait(playing: bool, events_active: bool, source: &str) -> Duration {
    if !playing && source.trim().is_empty() {
        if events_active {
            Duration::from_millis(5000)
        } else {
            Duration::from_millis(3000)
        }
    } else if events_active && !is_native_polled_media_source(source) {
        if playing {
            Duration::from_millis(1000)
        } else {
            Duration::from_millis(3000)
        }
    } else if playing {
        Duration::from_millis(400)
    } else {
        Duration::from_millis(1200)
    }
}

/// 系统媒体同频感知与免抢焦点播放控制服务（复用缓存 `SessionManager`，零封面拷贝，受 `WINRT_ASYNC` 并发保护）。
pub struct MediaSenseService {
    current: Arc<Mutex<Option<MediaSnapshot>>>,
    available_sources: Arc<Mutex<Vec<MediaSourceInfo>>>,
    pinned_source: Arc<Mutex<Option<String>>>,
    ignored_sources: Arc<Mutex<Vec<String>>>,
    seek_hold: Arc<Mutex<SeekHold>>,
    ctrl_tx: Option<mpsc::SyncSender<(MediaTransport, String, Instant)>>,
    stop_tx: Option<mpsc::Sender<()>>,
}

impl MediaSenseService {
    pub fn start(on_change: impl Fn() + Send + 'static) -> Self {
        let current: Arc<Mutex<Option<MediaSnapshot>>> = Arc::new(Mutex::new(None));
        let available_sources: Arc<Mutex<Vec<MediaSourceInfo>>> = Arc::new(Mutex::new(Vec::new()));
        let pinned_source: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let ignored_sources: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seek_hold: Arc<Mutex<SeekHold>> = Arc::new(Mutex::new(SeekHold::default()));
        let (stop_tx, stop_rx) = mpsc::channel();

        #[cfg(windows)]
        let ctrl_tx = {
            let (tx, rx) = mpsc::sync_channel::<(MediaTransport, String, Instant)>(8);
            let wake_after_ctrl = Arc::new(Mutex::new(None::<mpsc::Sender<()>>));
            let (nudge_tx, nudge_rx) = mpsc::channel::<()>();
            let events_nudge_tx = nudge_tx.clone();
            if let Ok(mut w) = wake_after_ctrl.lock() {
                *w = Some(nudge_tx);
            }

            let shared = current.clone();
            let sources_shared = available_sources.clone();
            let pinned_shared = pinned_source.clone();
            let ignored_shared = ignored_sources.clone();
            let seek_hold_poll = seek_hold.clone();
            MEDIA_POLLER.spawn(move || {
                let Ok(_apartment) = crate::shell::winrt::Mta::enter() else {
                    return;
                };
                let mut cached_mgr: Option<
                    windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
                > = None;
                let mut media_events = MediaEvents::new(events_nudge_tx);
                let mut thumb_cache = SmtcThumbCache::default();
                let mut netease = netease_native::Reader::default();
                let mut volume_reader = crate::shell::music_volume::MusicVolumeReader::default();
                let mut playback_clock = PlaybackClock::default();
                let mut apple_whole = AppleWholeSecondTracker::default();
                let mut memory = MediaMetadataMemory::default();
                let mut selected_source = String::new();
                let mut last_known: Option<MediaSnapshot> = None;

                loop {
                    if stop_rx.try_recv() != Err(mpsc::TryRecvError::Empty) {
                        break;
                    }
                    if !GUARD.tripped() {
                        let pinned_opt = pinned_shared
                            .lock()
                            .ok()
                            .and_then(|g| g.clone());
                        let ignored_vec = ignored_shared
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let mut live_sources = Vec::new();
                        let smtc_snap = poll_smtc_session(
                            &mut cached_mgr,
                            &mut media_events,
                            &mut thumb_cache,
                            &mut apple_whole,
                            &selected_source,
                            pinned_opt.as_deref(),
                            &ignored_vec,
                            &mut live_sources,
                        );
                        if let Ok(mut sg) = sources_shared.lock() {
                            *sg = live_sources;
                        }
                        let native_snap = if is_ignored_media_source("cloudmusic.exe", &ignored_vec)
                        {
                            None
                        } else {
                            netease.poll_sampled()
                        };
                        let mut chosen =
                            choose_sampled_media(smtc_snap, native_snap, &selected_source);
                        if let Some(ref mut sampled) = chosen {
                            playback_clock.update(sampled);
                        } else {
                            playback_clock.reset();
                        }
                        let mut snap = chosen.map(|s| s.snap);
                        let now = Instant::now();
                        memory.stabilize(&mut snap, now);
                        if let Ok(mut hold) = seek_hold_poll.lock() {
                            hold.apply(&mut snap, now);
                        }
                        if let Some(ref mut media) = snap {
                            netease.fill_artwork(media);
                            media.volume = volume_reader.poll(&media.source);
                            if !media.source.is_empty() {
                                selected_source = media.source.clone();
                            }
                            last_known = Some(media.clone());
                        } else if let Some(prev) = last_known.as_mut() {
                            // 播放器暂停或收进托盘导致 SMTC 临时释放会话时，只要播放器进程仍在运行就保留暂停态曲目，
                            // 不误闪为「暂无播放」，方便在百宝袋一键继续播放。
                            if is_media_source_process_alive(&prev.source) {
                                if let Some(pos) = prev.current_position_secs() {
                                    prev.position_secs = pos;
                                }
                                prev.playing = false;
                                prev.playback_state = MediaPlaybackState::Paused;
                                prev.can_seek = false;
                                prev.timeline_updated_at = Some(Instant::now());
                                prev.volume = volume_reader.poll(&prev.source);
                                snap = Some(prev.clone());
                            } else {
                                last_known = None;
                                selected_source.clear();
                            }
                        }
                        let mut changed = false;
                        if let Ok(mut g) = shared.lock() {
                            if !snapshots_meaningfully_equal(&g, &snap) {
                                *g = snap;
                                changed = true;
                            } else if snap.as_ref().is_some_and(|s| s.playing) {
                                // 保持时间线采样新鲜但不强刷无关状态
                                *g = snap;
                            }
                        }
                        if changed {
                            on_change();
                        }
                    }
                    let (playing, active_source) = shared
                        .lock()
                        .ok()
                        .and_then(|g| g.as_ref().map(|s| (s.playing, s.source.clone())))
                        .unwrap_or_else(|| (false, selected_source.clone()));
                    let wait = media_poll_wait(playing, media_events.active(), &active_source);
                    if nudge_rx.recv_timeout(wait).is_ok() {
                        while nudge_rx.try_recv().is_ok() {}
                    }
                }
            });

            let wake_ctrl = wake_after_ctrl;
            let shared_ctrl = current.clone();
            let seek_hold_ctrl = seek_hold.clone();
            MEDIA_CONTROL.spawn(move || {
                let Ok(_apartment) = crate::shell::winrt::Mta::enter() else {
                    return;
                };
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    while let Ok(next) = rx.try_recv() {
                        batch.push(next);
                    }
                    let mut iter = batch.into_iter().peekable();
                    while let Some((cmd, source, created)) = iter.next() {
                        let superseded = iter.peek().is_some_and(|next| {
                            should_supersede_media_control(cmd, &source, next.0, &next.1)
                        });
                        if superseded {
                            continue;
                        }
                        if created.elapsed() > Duration::from_secs(4) {
                            CONTROL_DROPPED.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let ok = execute_smtc_transport(cmd, &source);
                        if ok {
                            let _ = apply_optimistic_media_control(
                                &shared_ctrl,
                                Some(&seek_hold_ctrl),
                                cmd,
                            );
                        } else if let MediaTransport::Seek(target) = cmd {
                            if let Ok(mut hold) = seek_hold_ctrl.lock() {
                                hold.clear_if_target(target);
                            }
                        }
                    }
                    if let Ok(g) = wake_ctrl.lock() {
                        if let Some(nudge) = g.as_ref() {
                            let _ = nudge.send(());
                        }
                    }
                }
            });

            Some(tx)
        };

        #[cfg(not(windows))]
        let ctrl_tx = {
            let _ = (on_change, stop_rx);
            None
        };

        Self {
            current,
            available_sources,
            pinned_source,
            ignored_sources,
            seek_hold,
            ctrl_tx,
            stop_tx: Some(stop_tx),
        }
    }

    pub fn set_source_policy(&self, pinned: Option<String>, ignored: Vec<String>) {
        if let Ok(mut p) = self.pinned_source.lock() {
            *p = pinned.filter(|s| !s.trim().is_empty());
        }
        if let Ok(mut i) = self.ignored_sources.lock() {
            *i = ignored;
        }
    }

    pub fn available_sources(&self) -> Vec<MediaSourceInfo> {
        self.available_sources
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// 供进宝悬停状态胶囊读取正在播放的歌名（暂停时不提示正在听歌）。
    pub fn playing_title(&self) -> Option<String> {
        self.current
            .lock()
            .ok()?
            .as_ref()
            .filter(|m| m.playing)
            .map(|m| m.title.clone())
    }

    /// 供小窝抽屉迷你音乐条展示完整曲目与暂停/播放状态。
    pub fn snapshot(&self) -> Option<MediaSnapshot> {
        self.current.lock().ok()?.clone()
    }

    pub fn is_playing(&self) -> bool {
        self.current
            .lock()
            .is_ok_and(|current| current.as_ref().is_some_and(|media| media.playing))
    }

    /// 非阻塞提交切歌 / 播放暂停 / 进度跳转 / 独立音量指令（不抢焦点、不阻塞 UI）。
    pub fn control(&self, cmd: MediaTransport) {
        if matches!(cmd, MediaTransport::Seek(_)) {
            let can_seek = self
                .current
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|s| s.can_seek))
                .unwrap_or(false);
            if !can_seek {
                return;
            }
        }
        let source = apply_optimistic_media_control(&self.current, Some(&self.seek_hold), cmd);
        if let Some(tx) = &self.ctrl_tx {
            if tx.try_send((cmd, source, Instant::now())).is_err() {
                CONTROL_DROPPED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for MediaSenseService {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

fn decode_thumbnail_rgba(bytes: &[u8]) -> Option<MediaThumbnail> {
    if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let thumb = decoded.thumbnail(128, 128).to_rgba8();
    let (width, height) = (thumb.width(), thumb.height());
    if width == 0 || height == 0 {
        return None;
    }
    Some(MediaThumbnail {
        width,
        height,
        rgba: Arc::new(thumb.into_raw()),
    })
}

fn normalize_media_key(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn artist_tokens(artist: &str) -> Vec<String> {
    let mut parts: Vec<String> = artist
        .split(['/', '、', ',', '，', '&', ';', '；'])
        .map(normalize_media_key)
        .filter(|s| !s.is_empty())
        .collect();
    parts.sort();
    parts.dedup();
    parts
}

fn same_artist_group(a: &str, b: &str) -> bool {
    if a.trim().is_empty() || b.trim().is_empty() {
        return true;
    }
    if normalize_media_key(a) == normalize_media_key(b) {
        return true;
    }
    let set_a = artist_tokens(a);
    let set_b = artist_tokens(b);
    !set_a.is_empty()
        && !set_b.is_empty()
        && (set_a.iter().all(|x| set_b.contains(x)) || set_b.iter().all(|x| set_a.contains(x)))
}

fn same_netease_track_titles(a: &str, b: &str) -> bool {
    let ka = normalize_media_key(a);
    let kb = normalize_media_key(b);
    if ka.is_empty() || kb.is_empty() {
        return false;
    }
    if ka == kb {
        return true;
    }
    let ta = a.trim().to_lowercase();
    let tb = b.trim().to_lowercase();
    let (shorter, longer) = if ta.len() < tb.len() {
        (ta, tb)
    } else {
        (tb, ta)
    };
    if let Some(rest) = longer.strip_prefix(&shorter) {
        let rest = rest.trim_start();
        return rest.starts_with(['(', '（', '[', '【', '-', '—']);
    }
    false
}

fn same_netease_track(a: &MediaSnapshot, b: &MediaSnapshot) -> bool {
    same_netease_track_titles(&a.title, &b.title) && same_artist_group(&a.artist, &b.artist)
}

fn choose_sampled_media(
    smtc: Option<SampledMedia>,
    native: Option<SampledMedia>,
    selected_source: &str,
) -> Option<SampledMedia> {
    // 暂停网易云时保留网易云作为当前控制源，不被其他暂停态客户端抢走；一旦其他客户端真正 Playing 则立即让位
    if selected_source.eq_ignore_ascii_case("cloudmusic.exe")
        && native.is_some()
        && smtc.as_ref().is_some_and(|s| {
            !s.snap.playing && !s.snap.source.eq_ignore_ascii_case("cloudmusic.exe")
        })
    {
        return native.filter(|n| !n.snap.title.trim().is_empty());
    }

    match (smtc, native) {
        (Some(mut s), Some(mut n)) => {
            if s.snap.source.eq_ignore_ascii_case("cloudmusic.exe")
                && n.snap.source.eq_ignore_ascii_case("cloudmusic.exe")
            {
                if same_netease_track(&s.snap, &n.snap) {
                    let smtc_can_seek = s.snap.can_seek;
                    let smtc_state_newer = match (s.event_time_ms, n.event_time_ms) {
                        (Some(se), Some(ne)) => {
                            se > ne.saturating_add(1200) && s.snap.playing != n.snap.playing
                        }
                        _ => false,
                    };
                    let use_native = !smtc_state_newer
                        && (!s.snap.has_timeline
                            || s.snap.duration_secs <= 0.0
                            || n.snap.playing == s.snap.playing
                            || n.event_time_ms
                                .zip(s.event_time_ms)
                                .is_some_and(|(ne, se)| ne >= se)
                            || (n.snap.playing && !s.snap.playing && s.event_time_ms.is_none()));
                    let (mut primary, secondary) = if use_native { (n, s) } else { (s, n) };
                    primary.snap.can_seek = smtc_can_seek;
                    // 原生日志拥有完整多歌手列表、精准 song_id 与毫秒级时间轴
                    if (primary.snap.artist.is_empty()
                        || secondary.snap.artist.chars().count()
                            > primary.snap.artist.chars().count())
                        && !secondary.snap.artist.is_empty() {
                            primary.snap.artist = secondary.snap.artist;
                        }
                    if primary.snap.album.is_empty() {
                        primary.snap.album = secondary.snap.album;
                    }
                    if primary.snap.duration_secs <= 0.0 {
                        primary.snap.duration_secs = secondary.snap.duration_secs;
                    }
                    if primary.snap.song_id.is_none() {
                        primary.snap.song_id = secondary.snap.song_id;
                    }
                    if (!primary.snap.has_timeline || !use_native)
                        && secondary.snap.has_timeline
                        && primary.snap.playing == secondary.snap.playing
                    {
                        primary.snap.has_timeline = true;
                        primary.snap.position_secs = secondary.snap.position_secs;
                        primary.snap.timeline_updated_at = secondary.snap.timeline_updated_at;
                        primary.has_event_time = true;
                        primary.raw_position_secs = secondary.raw_position_secs;
                    }
                    if primary.snap.thumbnail.is_none() {
                        primary.snap.thumbnail = secondary.snap.thumbnail;
                    }
                    return Some(primary);
                }

                // 私人漫游（playFm）、每日推荐或队列尚未落盘时，原生日志已拿到精准 song_id 与毫秒级时间轴：
                // 取消原先苛刻的 `<= 6.0s` 限制（网易云 SMTC 常滞后数秒甚至停在 0s），按事件新鲜度安全合入！
                if n.snap.title.trim().is_empty() && !s.snap.title.trim().is_empty() {
                    let native_fresh = match (n.event_time_ms, s.event_time_ms) {
                        (Some(ne), Some(se)) => ne.saturating_add(5_000) >= se,
                        _ => {
                            !s.snap.has_timeline
                                || s.snap.position_secs <= 1.5
                                || (s.snap.position_secs - n.snap.position_secs).abs() <= 20.0
                        }
                    };
                    if native_fresh {
                        if s.snap.song_id.is_none() && n.snap.song_id.is_some() {
                            s.snap.song_id = n.snap.song_id;
                        }
                        if n.snap.has_timeline
                            && (!s.snap.has_timeline || s.snap.playing == n.snap.playing)
                        {
                            s.snap.has_timeline = true;
                            s.snap.position_secs = n.snap.position_secs;
                            s.snap.timeline_updated_at = n.snap.timeline_updated_at;
                            s.has_event_time = true;
                            s.raw_position_secs = n.raw_position_secs;
                        }
                    }
                    return Some(s);
                }

                // 两路分别处于不同曲目（切歌瞬间）：优先比较事件 UTC 毫秒时间戳，其次信任正在播放的一方
                if !n.snap.title.trim().is_empty() && !s.snap.title.trim().is_empty() {
                    if let (Some(ne), Some(se)) = (n.event_time_ms, s.event_time_ms) {
                        if ne > se.saturating_add(300) {
                            return Some(n);
                        }
                        if se > ne.saturating_add(300) {
                            return Some(s);
                        }
                    }
                }
                if s.snap.playing && !n.snap.playing {
                    return Some(s);
                }
                if n.snap.playing && !s.snap.playing && !n.snap.title.trim().is_empty() {
                    return Some(n);
                }
                return Some(s);
            }

            if s.snap.playing {
                Some(s)
            } else if n.snap.playing && !n.snap.title.trim().is_empty() {
                Some(n)
            } else {
                if s.snap.title.is_empty() {
                    s.snap.title = std::mem::take(&mut n.snap.title);
                }
                Some(s)
            }
        }
        (Some(s), None) => Some(s),
        (None, Some(n)) => (!n.snap.title.trim().is_empty()).then_some(n),
        (None, None) => None,
    }
}

#[cfg(test)]
fn choose_media_snapshot(
    smtc: Option<MediaSnapshot>,
    native: Option<MediaSnapshot>,
) -> Option<MediaSnapshot> {
    let smtc = smtc.map(|snap| SampledMedia {
        has_event_time: snap.has_timeline,
        raw_position_secs: snap.position_secs,
        event_time_ms: None,
        snap,
    });
    let native = native.map(|snap| SampledMedia {
        has_event_time: snap.has_timeline,
        raw_position_secs: snap.position_secs,
        event_time_ms: None,
        snap,
    });
    choose_sampled_media(smtc, native, "").map(|s| s.snap)
}

fn should_supersede_media_control(
    cur: MediaTransport,
    cur_source: &str,
    next: MediaTransport,
    next_source: &str,
) -> bool {
    cur_source == next_source
        && matches!(
            (cur, next),
            (MediaTransport::Seek(_), MediaTransport::Seek(_))
                | (MediaTransport::SetVolume(_), MediaTransport::SetVolume(_))
        )
}

fn apply_optimistic_media_control(
    shared: &Mutex<Option<MediaSnapshot>>,
    seek_hold: Option<&Mutex<SeekHold>>,
    cmd: MediaTransport,
) -> String {
    let now = Instant::now();
    if matches!(cmd, MediaTransport::Next | MediaTransport::Prev) {
        if let Some(hold) = seek_hold {
            if let Ok(mut h) = hold.lock() {
                h.clear();
            }
        }
    }
    let mut source = String::new();
    if let Ok(mut guard) = shared.lock() {
        if let Some(ref mut snap) = *guard {
            source = snap.source.clone();
            match cmd {
                MediaTransport::SetVolume(pct) => {
                    if snap.volume.is_some() {
                        snap.volume = Some((pct.min(100), false));
                    }
                }
                MediaTransport::SetMute(muted) => {
                    if let Some((vol, _)) = snap.volume {
                        snap.volume = Some((vol, muted));
                    }
                }
                MediaTransport::Seek(secs) if snap.can_seek && secs.is_finite() && secs >= 0.0 => {
                    let target = if snap.duration_secs > 0.0 {
                        secs.clamp(0.0, snap.duration_secs)
                    } else {
                        secs.max(0.0)
                    };
                    snap.position_secs = target;
                    snap.has_timeline = true;
                    snap.timeline_updated_at = Some(now);
                    if let Some(hold) = seek_hold {
                        if let Ok(mut h) = hold.lock() {
                            h.record_seek(snap, target, now);
                        }
                    }
                }
                MediaTransport::Next | MediaTransport::Prev => {
                    snap.position_secs = 0.0;
                    if snap.has_timeline {
                        snap.timeline_updated_at = Some(now);
                    }
                }
                _ => {}
            }
        }
    }
    source
}

#[cfg(test)]
mod tests;
