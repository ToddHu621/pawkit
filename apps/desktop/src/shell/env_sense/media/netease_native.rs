//! 网易云音乐本地播放日志、封面和快捷播放控制。

use super::{
    decode_thumbnail_rgba, MediaPlaybackState, MediaSnapshot, MediaThumbnail, MediaTransport,
};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_READ: u64 = 4 * 1024 * 1024;
const MAX_REPLAY_READ: u64 = 16 * 1024 * 1024;
const MAX_LINE: usize = 256 * 1024;
const QUEUE_FILES: [(&str, &str); 2] = [("playingList", "list"), ("fmPlay", "queue")];

fn monotonic_millis() -> u64 {
    static CLOCK: OnceLock<(Instant, u64)> = OnceLock::new();
    let (start, epoch) = CLOCK.get_or_init(|| {
        (
            Instant::now(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        )
    });
    epoch.saturating_add(start.elapsed().as_millis() as u64)
}

pub(super) fn decode_elog_byte(byte: u8) -> u8 {
    let high = byte >> 4;
    let low = byte & 15;
    ((high ^ ((low + 8) & 15)) << 4) | ((byte >> 6) << 2) | (!high & 3)
}

pub(super) fn validate_cover_url(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return None;
    }
    let rest = if let Some(r) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
    {
        r
    } else if let Some(r) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("HTTP://"))
    {
        r
    } else {
        return None;
    };
    let (authority, path_and_more) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            h
        }
        None => authority,
    }
    .to_ascii_lowercase();
    if host != "music.126.net" && !host.ends_with(".music.126.net") {
        return None;
    }
    let path = path_and_more.split(['?', '#']).next().unwrap_or("");
    if path.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(format!("https://{authority}{path}?param=128y128"))
}

fn song_id(value: &serde_json::Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|id| *id > 0)
}

fn historical_millis(line: &str, now: u64) -> Option<u64> {
    use chrono::{Datelike, TimeZone};
    let date = line.strip_prefix('[')?.split(':').nth(2)?;
    let current = chrono::Local
        .timestamp_millis_opt(i64::try_from(now).ok()?)
        .single()?;
    for year in [current.year(), current.year() - 1] {
        if year < current.year() && !(current.month() == 1 && date.starts_with("12")) {
            break;
        }
        let Some(time) =
            chrono::NaiveDateTime::parse_from_str(&format!("{year}/{date}"), "%Y/%m%d/%H%M%S")
                .ok()
                .and_then(|dt| chrono::Local.from_local_datetime(&dt).single())
        else {
            continue;
        };
        let Ok(millis) = u64::try_from(time.timestamp_millis()) else {
            continue;
        };
        if millis <= now.saturating_add(1000) {
            return Some(millis.min(now));
        }
    }
    None
}

#[derive(Clone, Default)]
struct TrackMeta {
    song_id: u64,
    title: String,
    artist: String,
    album: String,
    duration_secs: f64,
    cover_url: String,
}

fn parse_track(value: &serde_json::Value) -> Option<TrackMeta> {
    let t = value.get("track").unwrap_or(value);
    let id = song_id(t.get("id")?)?;
    let title = t.get("name")?.as_str()?.trim().to_owned();
    if title.is_empty() || title.len() > 4096 {
        return None;
    }
    let artist = t
        .get("artists")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|a| a.get("name")?.as_str())
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    let album = t
        .pointer("/album/name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if artist.len() > 4096 || album.len() > 4096 {
        return None;
    }
    let duration_secs = t
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or_default()
        / 1000.0;
    if !duration_secs.is_finite() || !(0.0..86400.0).contains(&duration_secs) {
        return None;
    }
    let cover_url = t
        .pointer("/album/picUrl")
        .and_then(|v| v.as_str())
        .and_then(validate_cover_url)
        .unwrap_or_default();
    Some(TrackMeta {
        song_id: id,
        title,
        artist,
        album,
        duration_secs,
        cover_url,
    })
}

#[derive(Default)]
pub(super) struct Playback {
    song_id: Option<u64>,
    title: String,
    artist: String,
    album: String,
    duration_secs: f64,
    position_secs: f64,
    playing: bool,
    pub(super) artwork_url: String,
    at: u64,
    observed_at: u64,
    ready: bool,
    anchored: bool,
}

impl Playback {
    fn position(&self, now: u64) -> f64 {
        let p = self.position_secs
            + if self.playing {
                now.saturating_sub(self.observed_at) as f64 / 1000.0
            } else {
                0.0
            };
        if self.duration_secs > 0.0 {
            p.min(self.duration_secs)
        } else {
            p
        }
    }

    fn position_at_event(&self, at: u64, now: u64) -> f64 {
        let elapsed_secs = if self.playing {
            let wall_ms = now.saturating_sub(self.observed_at);
            let delta_ms =
                if self.at > 0 && at >= self.at && (at - self.at).abs_diff(wall_ms) <= 2_000 {
                    at - self.at
                } else {
                    wall_ms
                };
            delta_ms as f64 / 1000.0
        } else {
            0.0
        };
        let p = self.position_secs + elapsed_secs;
        if self.duration_secs > 0.0 {
            p.min(self.duration_secs)
        } else {
            p
        }
    }

    fn apply_meta(&mut self, meta: TrackMeta) {
        self.title = meta.title;
        if !meta.artist.is_empty() {
            self.artist = meta.artist;
        }
        if !meta.album.is_empty() {
            self.album = meta.album;
        }
        if meta.duration_secs > 0.0 {
            self.duration_secs = meta.duration_secs;
        }
        if !meta.cover_url.is_empty() {
            self.artwork_url = meta.cover_url;
        }
    }

    pub(super) fn line(&mut self, line: &str, pid: u32, now: u64) {
        let Some((header, body)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) else {
            return;
        };
        let mut parts = header.split(':');
        if parts.next().and_then(|s| s.parse::<u32>().ok()) != Some(pid) {
            return;
        }
        let Some(at) = parts
            .nth(2)
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|at| *at >= self.at)
        else {
            return;
        };
        if let Some((_, app_body)) = body.split_once("【app】,") {
            if app_body.contains("\"actionId\":\"exitApp\"") {
                *self = Self::default();
                return;
            }
        }
        let Some((_, body)) = body.split_once("【playing】,") else {
            return;
        };
        if body.trim_start().starts_with("\"exitApp\"") {
            *self = Self::default();
            return;
        }
        let Some((event, args)) = body
            .trim()
            .strip_prefix('"')
            .and_then(|s| s.split_once("\","))
        else {
            return;
        };
        if matches!(
            event,
            "playOneTrackInPlayingList" | "nativePlay" | "setPlaying" | "checkPlayPrivilege"
        ) {
            if !args.trim_start().starts_with('{') {
                return;
            }
            let Some(meta) = serde_json::from_str(args)
                .ok()
                .as_ref()
                .and_then(parse_track)
            else {
                return;
            };
            if self.song_id != Some(meta.song_id) {
                if event == "checkPlayPrivilege" && self.song_id.is_some() {
                    return;
                }
                *self = Self {
                    song_id: Some(meta.song_id),
                    title: meta.title,
                    artist: meta.artist,
                    album: meta.album,
                    duration_secs: meta.duration_secs,
                    position_secs: 0.0,
                    playing: false,
                    artwork_url: meta.cover_url,
                    at,
                    observed_at: now,
                    ready: false,
                    anchored: false,
                };
            } else {
                self.apply_meta(meta);
            }
        } else if event == "appRestore，播放信息恢复" {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(args) else {
                return;
            };
            let Some(id) = v.get("id").and_then(song_id) else {
                return;
            };
            let pos = v
                .get("current")
                .and_then(|c| c.as_f64())
                .filter(|p| p.is_finite() && (0.0..86400.0).contains(p))
                .unwrap_or(0.0);
            let paused = v.get("pause").and_then(|p| p.as_bool()).unwrap_or(true);
            if self.song_id != Some(id) {
                *self = Self::default();
                self.song_id = Some(id);
            }
            self.position_secs = pos;
            self.playing = !paused;
            self.at = at;
            self.observed_at = now;
            self.ready = true;
            self.anchored = true;
        } else if event.starts_with("native") && event.contains("load完成") {
            let Some(id) = serde_json::from_str::<serde_json::Value>(args)
                .ok()
                .and_then(|v| song_id(v.get("songId")?))
            else {
                return;
            };
            if self.song_id != Some(id) {
                *self = Self::default();
                self.song_id = Some(id);
            }
            self.position_secs = 0.0;
            self.playing = true;
            self.at = at;
            self.observed_at = now;
            self.ready = true;
            self.anchored = true;
        } else if matches!(
            event,
            "setPlayingPosition" | "loadingSeek" | "native播放进度"
        ) && self.song_id.is_some()
        {
            let Some(pos) = args
                .split(',')
                .next()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|p| p.is_finite() && (0.0..86400.0).contains(p))
            else {
                return;
            };
            self.position_secs = pos;
            self.at = at;
            self.observed_at = now;
            self.ready = true;
            self.anchored = true;
        } else if matches!(event, "resume" | "pause") {
            if let Some(sid) = args
                .split(',')
                .filter_map(|part| {
                    let clean = part.trim().trim_matches('"');
                    clean
                        .split('_')
                        .next()
                        .and_then(|s| s.parse::<u64>().ok())
                        .filter(|&id| id > 0)
                })
                .next()
            {
                if self.song_id != Some(sid) {
                    *self = Self::default();
                    self.song_id = Some(sid);
                }
            }
            if self.song_id.is_some() {
                self.position_secs = self.position_at_event(at, now);
                self.playing = event == "resume";
                self.at = at;
                self.observed_at = now;
                self.ready = true;
            }
        } else if event.starts_with("native") && event.ends_with("state") {
            let mut arg_parts = args.split(',');
            let Some(status) = arg_parts
                .next()
                .and_then(|s| s.trim().parse::<u8>().ok())
                .filter(|s| matches!(s, 1 | 2))
            else {
                return;
            };
            if let Some(play_id_raw) = arg_parts.next() {
                let pid_s = play_id_raw.trim().trim_matches('"');
                if let Some(sid) = pid_s
                    .split('_')
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|&id| id > 0)
                {
                    if self.song_id != Some(sid) {
                        *self = Self::default();
                        self.song_id = Some(sid);
                    }
                }
            }
            if self.song_id.is_some() {
                self.position_secs = self.position_at_event(at, now);
                self.playing = status == 1;
                self.at = at;
                self.observed_at = now;
                self.ready = true;
            }
        }
    }

    pub(super) fn snapshot(&self, now: u64) -> Option<MediaSnapshot> {
        if !self.ready || (self.title.trim().is_empty() && self.song_id.is_none()) {
            return None;
        }
        Some(MediaSnapshot {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            source: "cloudmusic.exe".into(),
            song_id: self.song_id,
            playing: self.playing,
            playback_state: if self.playing {
                MediaPlaybackState::Playing
            } else {
                MediaPlaybackState::Paused
            },
            position_secs: self.position(now),
            duration_secs: self.duration_secs,
            has_timeline: true,
            can_seek: false,
            timeline_updated_at: Some(Instant::now()),
            thumbnail: None,
            volume: None,
        })
    }
}

#[derive(Default)]
struct CoverCache {
    url: String,
    thumb: Option<MediaThumbnail>,
    pending: Option<mpsc::Receiver<Option<MediaThumbnail>>>,
    retry_at: Option<Instant>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl CoverCache {
    fn get(&mut self, url: &str) -> Option<MediaThumbnail> {
        if self.url != url {
            *self = Self {
                url: url.to_string(),
                worker: self.worker.take(),
                ..Default::default()
            };
        }
        if self.url.is_empty() {
            return None;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(img) => {
                    self.thumb = img;
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.thumb.is_none()
            && self.pending.is_none()
            && self.worker.as_ref().is_none_or(|w| w.is_finished())
            && self.retry_at.is_none_or(|at| Instant::now() >= at)
        {
            let (tx, rx) = mpsc::channel();
            let target_url = self.url.clone();
            self.pending = Some(rx);
            self.retry_at = Some(Instant::now() + Duration::from_secs(4));
            self.worker = std::thread::Builder::new()
                .name("pawkit-netease-cover".into())
                .spawn(move || {
                    let _ = tx.send(fetch_cover(&target_url));
                })
                .ok();
            if self.worker.is_none() {
                self.pending = None;
            }
        }
        self.thumb.clone()
    }
}

fn fetch_cover(url: &str) -> Option<MediaThumbnail> {
    let valid = validate_cover_url(url)?;
    let agents = pawkit_core::net::build_http_agents_for_url(
        &valid,
        Duration::from_secs(4),
        Duration::from_secs(6),
    );
    for agent in &agents {
        if let Ok(resp) = agent.get(&valid).call() {
            let limit = 2 * 1024 * 1024u64;
            let mut bytes = Vec::new();
            if resp
                .into_reader()
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .is_ok()
                && (bytes.len() as u64) <= limit
            {
                if let Some(thumb) = decode_thumbnail_rgba(&bytes) {
                    return Some(thumb);
                }
            }
        }
    }
    None
}

#[derive(Default)]
pub(super) struct Reader {
    pid: u32,
    offset: u64,
    prefix: Vec<u8>,
    carry: Vec<u8>,
    skip_line: bool,
    pub(super) playback: Playback,
    recent_tracks: Vec<TrackMeta>,
    lookup: (Option<u64>, u64),
    cover: CoverCache,
    queue_print: Vec<Option<(SystemTime, u64)>>,
}

impl Reader {
    fn push_recent_track(recent_tracks: &mut Vec<TrackMeta>, line: &str) {
        let Some((_, body)) = line.split_once("【playing】,") else {
            return;
        };
        let Some((event, args)) = body
            .trim()
            .strip_prefix('"')
            .and_then(|s| s.split_once("\","))
        else {
            return;
        };
        if !matches!(
            event,
            "playOneTrackInPlayingList" | "nativePlay" | "setPlaying"
        ) || !args.trim_start().starts_with('{')
        {
            return;
        }
        let Some(meta) = serde_json::from_str(args)
            .ok()
            .as_ref()
            .and_then(parse_track)
        else {
            return;
        };
        if let Some(ex) = recent_tracks.iter_mut().find(|t| t.song_id == meta.song_id) {
            *ex = meta;
        } else {
            if recent_tracks.len() >= 128 {
                recent_tracks.remove(0);
            }
            recent_tracks.push(meta);
        }
    }

    fn ingest(&mut self, bytes: &[u8], now: u64, replay: bool) {
        for byte in bytes.iter().copied().map(decode_elog_byte) {
            if byte == b'\n' {
                if !self.skip_line {
                    if let Ok(line) = std::str::from_utf8(&self.carry) {
                        let observed = if replay {
                            historical_millis(line, now).unwrap_or(now)
                        } else {
                            now
                        };
                        Self::push_recent_track(&mut self.recent_tracks, line);
                        self.playback.line(line, self.pid, observed);
                    }
                }
                self.carry.clear();
                self.skip_line = false;
            } else if !self.skip_line {
                if self.carry.len() < MAX_LINE {
                    self.carry.push(byte);
                } else {
                    self.carry.clear();
                    self.skip_line = true;
                }
            }
        }
    }

    pub(super) fn read_path(
        &mut self,
        path: &Path,
        pid: Option<u32>,
        now: u64,
    ) -> Option<MediaSnapshot> {
        let Some(pid) = pid else {
            *self = Self::default();
            return None;
        };
        if self.pid != pid {
            *self = Self {
                pid,
                ..Self::default()
            };
        }
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(_) => {
                *self = Self {
                    pid,
                    ..Self::default()
                };
                return None;
            }
        };
        let size = file.metadata().ok()?.len();
        let mut prefix = vec![0; 64.min(size as usize)];
        file.read_exact(&mut prefix).ok()?;
        if size < self.offset || !prefix.starts_with(&self.prefix) {
            *self = Self {
                pid,
                ..Self::default()
            };
        }
        self.prefix = prefix;
        if size > self.offset {
            let initial_replay = self.offset == 0;
            let window = if initial_replay { MAX_READ } else { MAX_READ };
            let start = self.offset.max(size.saturating_sub(window));
            if start > self.offset {
                self.carry.clear();
                self.skip_line = true;
            }
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut bytes = vec![0; (size - start) as usize];
            file.read_exact(&mut bytes).ok()?;
            self.offset = size;
            self.ingest(&bytes, now, initial_replay);
            // 首次回放时若起播位置锚点或曲目元数据落在 4MB 之前（如长暂停后恢复播放），扩大至 16MB 补查一次
            if initial_replay
                && (!self.playback.anchored || self.playback.title.is_empty())
                && start > 0
            {
                let wider_start = size.saturating_sub(MAX_REPLAY_READ);
                if wider_start < start && file.seek(SeekFrom::Start(wider_start)).is_ok() {
                    let mut wide = vec![0; (size - wider_start) as usize];
                    if file.read_exact(&mut wide).is_ok() {
                        self.carry.clear();
                        self.skip_line = wider_start > 0;
                        self.recent_tracks.clear();
                        self.playback = Playback::default();
                        self.ingest(&wide, now, true);
                    }
                }
            }
            #[cfg(windows)]
            if initial_replay && self.playback.ready && self.playback.at > 0 {
                let cur_tick =
                    unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
                let tick_age_ms = cur_tick.wrapping_sub(self.playback.at as u32) as u64;
                let wall_age_ms = now.saturating_sub(self.playback.observed_at);
                if tick_age_ms.abs_diff(wall_age_ms) <= 2_000 {
                    self.playback.observed_at = now.saturating_sub(tick_age_ms);
                }
            }
        }
        let id = self.playback.song_id;
        if let Some(sid) = id {
            if self.playback.title.is_empty() {
                if let Some(cached) = self.recent_tracks.iter().find(|t| t.song_id == sid) {
                    self.playback.apply_meta(cached.clone());
                }
            }
        }
        if id.is_some()
            && (self.playback.title.is_empty()
                || self.playback.artist.is_empty()
                || self.playback.duration_secs <= 0.0
                || self.playback.artwork_url.is_empty())
            && (self.lookup.0 != id || now.saturating_sub(self.lookup.1) >= 5000)
        {
            let root = path.parent()?;
            let print = queue_fingerprint(root);
            if self.lookup.0 != id || self.queue_print != print {
                if let Some(meta) = queue_track(root, id?) {
                    self.playback.apply_meta(meta);
                    self.queue_print = print;
                } else {
                    self.queue_print.clear();
                }
            }
            self.lookup = (id, now);
        }
        self.playback.snapshot(now)
    }

    pub(super) fn poll_sampled(&mut self) -> Option<super::SampledMedia> {
        let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("NetEase/CloudMusic/cloudmusic.elog");
        let now = monotonic_millis();
        let snap = self.read_path(&path, process_id(), now)?;
        let event_time_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|utc| {
                (utc.as_millis() as u64)
                    .saturating_sub(now.saturating_sub(self.playback.observed_at))
            });
        Some(super::SampledMedia {
            raw_position_secs: snap.position_secs,
            has_event_time: true,
            event_time_ms,
            snap,
        })
    }

    pub(super) fn fill_artwork(&mut self, media: &mut MediaSnapshot) {
        let same_song = (media.song_id.is_some() && media.song_id == self.playback.song_id)
            || super::same_netease_track_titles(&media.title, &self.playback.title);
        if media.source.eq_ignore_ascii_case("cloudmusic.exe")
            && same_song
            && media.thumbnail.is_none()
            && !self.playback.artwork_url.is_empty()
        {
            media.thumbnail = self.cover.get(&self.playback.artwork_url);
        }
    }
}

fn queue_fingerprint(root: &Path) -> Vec<Option<(SystemTime, u64)>> {
    QUEUE_FILES
        .iter()
        .map(|(file, _)| {
            std::fs::metadata(root.join("webdata/file").join(file))
                .ok()
                .and_then(|meta| Some((meta.modified().ok()?, meta.len())))
        })
        .collect()
}

fn queue_track(root: &Path, id: u64) -> Option<TrackMeta> {
    let mut partial = None;
    for (file, key) in QUEUE_FILES {
        let Some(value) = (|| {
            let file = File::open(root.join("webdata/file").join(file)).ok()?;
            if file.metadata().ok()?.len() > 8 * 1024 * 1024 {
                return None;
            }
            serde_json::from_reader::<_, serde_json::Value>(file).ok()
        })() else {
            continue;
        };
        if let Some(found) = value.get(key).and_then(|v| v.as_array()).and_then(|list| {
            list.iter()
                .filter_map(parse_track)
                .find(|t| t.song_id == id)
        }) {
            if found.duration_secs > 0.0 {
                return Some(found);
            }
            if partial.is_none() {
                partial = Some(found);
            }
        }
    }
    partial
}

#[cfg(windows)]
fn process_id() -> Option<u32> {
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::CloseHandle,
            System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
        },
    };
    unsafe {
        if let Ok(window) = FindWindowW(w!("OrpheusBrowserHost"), PCWSTR::null()) {
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid != 0 {
                return Some(pid);
            }
        }
        // 网易云最小化/关闭到托盘后 OrpheusBrowserHost 句柄会销毁，此时从进程快照识别根主进程 PID。
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return None;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut procs: Vec<(u32, u32)> = Vec::new();
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len])
                .eq_ignore_ascii_case("cloudmusic.exe")
            {
                procs.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        if procs.is_empty() {
            return None;
        }
        let pids: Vec<u32> = procs.iter().map(|(pid, _)| *pid).collect();
        procs
            .iter()
            .find(|(_, ppid)| !pids.contains(ppid))
            .map(|(pid, _)| *pid)
            .or_else(|| pids.into_iter().min())
    }
}

#[cfg(not(windows))]
fn process_id() -> Option<u32> {
    None
}

#[cfg(windows)]
pub(super) fn control(cmd: MediaTransport) -> bool {
    use windows::{
        core::{w, HSTRING, PCWSTR},
        Win32::{
            Foundation::{LPARAM, WPARAM},
            System::DataExchange::GlobalFindAtomW,
            UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_HOTKEY},
        },
    };
    let name = match cmd {
        MediaTransport::Toggle => "play_pause_local",
        MediaTransport::Next => "next_local",
        MediaTransport::Prev => "prev_local",
        MediaTransport::Seek(_) | MediaTransport::SetVolume(_) | MediaTransport::SetMute(_) => {
            return false;
        }
    };
    unsafe {
        let Ok(window) = FindWindowW(w!("OrpheusBrowserHost"), PCWSTR::null()) else {
            return false;
        };
        let atom = GlobalFindAtomW(&HSTRING::from(name));
        if atom != 0 {
            PostMessageW(window, WM_HOTKEY, WPARAM(atom as usize), LPARAM(0)).is_ok()
        } else {
            false
        }
    }
}

#[cfg(not(windows))]
pub(super) fn control(_cmd: MediaTransport) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(s: &str) -> Vec<u8> {
        let mut table = [0u8; 256];
        for b in 0..=255u8 {
            table[decode_elog_byte(b) as usize] = b;
        }
        s.bytes().map(|b| table[b as usize]).collect()
    }

    fn event_line(pid: u32, at: u64, body: &str) -> String {
        format!("[{pid}:1:1103/170000:{at}:INFO:app.cpp(1)] 【playing】,{body}\n")
    }

    #[test]
    fn validates_netease_cover_urls_without_url_crate() {
        assert_eq!(
            validate_cover_url("http://p3.music.126.net/abc/cover.jpg?param=50y50").as_deref(),
            Some("https://p3.music.126.net/abc/cover.jpg?param=128y128")
        );
        assert!(validate_cover_url("https://music.126.net/cover.jpg").is_some());
        assert!(validate_cover_url("https://music.126.net.evil.test/cover.jpg").is_none());
        assert!(validate_cover_url("file:///C:/cover.jpg").is_none());
        assert!(validate_cover_url("https://user:pass@music.126.net/cover.jpg").is_none());
    }

    #[test]
    fn elog_decodes_metadata_position_pause_and_queue_duration() {
        let root = std::env::temp_dir().join(format!(
            "peeko-netease-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let queue_dir = root.join("webdata/file");
        std::fs::create_dir_all(&queue_dir).unwrap();
        let queue_json = serde_json::json!({
            "list": [{
                "track": {
                    "id": 456,
                    "name": "晴天",
                    "artists": [{"name": "周杰伦"}],
                    "duration": 269000,
                    "album": {"name": "叶惠美", "picUrl": "http://p1.music.126.net/qingtian.jpg"}
                }
            }]
        });
        std::fs::write(queue_dir.join("playingList"), queue_json.to_string()).unwrap();

        let elog_path = root.join("cloudmusic.elog");
        let raw = event_line(9, 1, r#""native播放资源load完成",{"songId":"456"}"#)
            + &event_line(9, 2, r#""setPlayingPosition",42.5"#)
            + &event_line(9, 3, r#""native播放state",2"#);
        std::fs::write(&elog_path, encode(&raw)).unwrap();

        let mut reader = Reader::default();
        let snap = reader.read_path(&elog_path, Some(9), 5000).unwrap();
        assert_eq!(snap.title, "晴天");
        assert_eq!(snap.artist, "周杰伦");
        assert_eq!(snap.source, "cloudmusic.exe");
        assert_eq!(snap.song_id, Some(456));
        assert!(!snap.playing);
        assert_eq!(snap.playback_state, MediaPlaybackState::Paused);
        assert!((snap.position_secs - 42.5).abs() < 0.01);
        assert!((snap.duration_secs - 269.0).abs() < 0.01);
        assert!(snap.has_timeline);
        assert!(!snap.can_seek);
        assert_eq!(
            reader.playback.artwork_url,
            "https://p1.music.126.net/qingtian.jpg?param=128y128"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn popup_menu_exit_app_and_long_pause_replay_preserve_anchored_position_until_real_exit() {
        use chrono::TimeZone;
        use std::io::Write;

        let root = std::env::temp_dir().join(format!(
            "pawkit-netease-replay-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let elog_path = root.join("cloudmusic.elog");

        let pid = 7788u32;
        let t0_ms = chrono::Local
            .with_ymd_and_hms(2026, 6, 15, 14, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis() as u64;
        #[cfg(windows)]
        let base_tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }
            .wrapping_add(500_000_000) as u64;
        #[cfg(not(windows))]
        let base_tick = 1_000_000u64;

        let track_json = serde_json::json!({
            "track": {
                "id": "3344662442",
                "name": "离开我的依赖 (live)",
                "artists": [{"name": "王艳薇"}],
                "duration": 293813,
                "album": {"name": "Live 现场", "picUrl": "https://p1.music.126.net/live.jpg"}
            }
        });
        let head = format!(
            "[{pid}:1:0615/140000:{t_meta}:INFO:app.cpp(1)] 【playing】,\"playOneTrackInPlayingList\",{track_json}\n\
             [{pid}:1:0615/140000:{t_load}:INFO:app.cpp(1)] 【playing】,\"native播放资源load完成\",{{\"songId\":\"3344662442\"}}\n\
             [{pid}:1:0615/140103:{t_menu1}:INFO:winhelper.cpp(249)] PopUpMenu:[{{\"text\":\"播放\",\"menu_id\":\"play\"}},{{\"text\":\"退出\",\"menu_id\":\"exitApp\"}}]\n\
             [{pid}:1:0615/140104:{t_pause}:INFO:app.cpp(1)] 【playing】,\"pause\",\"3344662442_live\",\"3344662442\"\n",
            t_meta = base_tick + 200,
            t_load = base_tick + 250,
            t_menu1 = base_tick + 63_500,
            t_pause = base_tick + 64_500,
        );

        // 53 分钟暂停期间产生 >4MB 常规与托盘右键菜单日志，使起播锚点落在初始 4MB 窗口之外
        let filler_line = encode(&format!(
            "[{pid}:1:0615/143000:{t_fill}:INFO:winhelper.cpp(249)] PopUpMenu:[{{\"text\":\"打开主界面\",\"menu_id\":\"showMain\"}},{{\"text\":\"退出\",\"menu_id\":\"exitApp\"}}]\n",
            t_fill = base_tick + 1_800_000,
        ));
        let filler_repeats = ((MAX_READ as usize) + 128 * 1024) / filler_line.len() + 1;

        // 53 分钟后恢复播放 15.5s，并再次右键托盘触发 PopUpMenu exitApp
        let resume_ms = t0_ms + (64 + 53 * 60) * 1000;
        let tail = format!(
            "[{pid}:1:0615/145404:{t_resume}:INFO:app.cpp(1)] 【playing】,\"resume\",\"3344662442_live\",\"3344662442\"\n\
             [{pid}:1:0615/145412:{t_menu2}:INFO:winhelper.cpp(249)] PopUpMenu:[{{\"text\":\"退出\",\"menu_id\":\"exitApp\"}}]\n",
            t_resume = base_tick + 3_244_500,
            t_menu2 = base_tick + 3_252_500,
        );

        {
            let mut f = std::fs::File::create(&elog_path).unwrap();
            f.write_all(&encode(&head)).unwrap();
            let block = filler_line.repeat(64);
            for _ in 0..(filler_repeats / 64 + 1) {
                f.write_all(&block).unwrap();
            }
            f.write_all(&encode(&tail)).unwrap();
        }

        let now = resume_ms + 15_500;
        let mut reader = Reader::default();
        let snap = reader
            .read_path(&elog_path, Some(pid), now)
            .expect("托盘右键菜单日志绝不应抹空回放状态");
        assert_eq!(snap.song_id, Some(3344662442));
        assert_eq!(snap.title, "离开我的依赖 (live)");
        assert!((snap.duration_secs - 293.813).abs() < 0.001);
        assert!(snap.playing);
        assert!(
            (79.5..=81.0).contains(&snap.position_secs),
            "expected ~79.75s after 64.25s + 53m pause + 15.5s, got {}s",
            snap.position_secs
        );

        // 增量回读期间再次右键托盘，播放进度依旧连续保持
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&elog_path)
                .unwrap();
            let live_menu = format!(
                "[{pid}:1:0615/145420:{t_menu3}:INFO:winhelper.cpp(249)] PopUpMenu:[{{\"text\":\"退出\",\"menu_id\":\"exitApp\"}}]\n",
                t_menu3 = base_tick + 3_260_500,
            );
            f.write_all(&encode(&live_menu)).unwrap();
        }
        let snap_after_menu = reader
            .read_path(&elog_path, Some(pid), now + 500)
            .expect("实时托盘右键菜单不应清空正在播放的歌曲");
        assert_eq!(snap_after_menu.song_id, Some(3344662442));
        assert!((80.0..=81.5).contains(&snap_after_menu.position_secs));

        // 真正的客户端退出事件【app】,{"actionId":"exitApp"} 必须清空 Playback
        {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&elog_path)
                .unwrap();
            let real_exit = format!(
                "[{pid}:1:0615/145421:{t_exit}:INFO:app.cpp(88)] 【app】,{{\"actionId\":\"exitApp\"}}\n",
                t_exit = base_tick + 3_261_500,
            );
            f.write_all(&encode(&real_exit)).unwrap();
        }
        assert!(reader.read_path(&elog_path, Some(pid), now + 1_500).is_none());
        assert!(reader.playback.song_id.is_none());

        // 【playing】,"exitApp" 同样应清空 Playback
        let mut pb = Playback::default();
        pb.line(
            &format!("[{pid}:1:0615/150000:100:INFO:app.cpp(1)] 【playing】,\"native播放资源load完成\",{{\"songId\":\"3344662442\"}}"),
            pid,
            1_000,
        );
        assert!(pb.snapshot(1_500).is_some());
        pb.line(
            &format!("[{pid}:1:0615/150001:200:INFO:app.cpp(1)] 【playing】,\"exitApp\""),
            pid,
            2_000,
        );
        assert!(pb.snapshot(2_000).is_none());
        assert!(pb.song_id.is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
