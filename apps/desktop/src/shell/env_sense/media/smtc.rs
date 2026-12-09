//! Windows 系统媒体会话的事件订阅、曲目信息与播放指令。

use super::{
    decode_thumbnail_rgba, is_ignored_media_source, is_likely_video_title_or_source, netease_native,
    normalize_apple_music_metadata, smtc_session_rank, AppleWholeSecondTracker, MediaSourceInfo,
    SampledMedia,
};
use pawkit_core::media::{MediaPlaybackState, MediaSnapshot, MediaThumbnail, MediaTransport};
use pawkit_core::runtime::wait_winrt_op_bounded;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[cfg(windows)]
type EventToken = windows::Foundation::EventRegistrationToken;
#[cfg(windows)]
type EventRegistration<'a> = (
    &'a dyn Fn() -> windows::core::Result<EventToken>,
    &'a dyn Fn(EventToken) -> windows::core::Result<()>,
);

/// 同组事件全部成功才保留；中途失败时注销前面已登记的回调令牌。
#[cfg(windows)]
fn register_media_events<const N: usize>(
    events: [EventRegistration<'_>; N],
) -> windows::core::Result<[EventToken; N]> {
    let mut tokens = [EventToken::default(); N];
    for (index, (register, _)) in events.iter().enumerate() {
        match register() {
            Ok(token) => tokens[index] = token,
            Err(error) => {
                for ((_, remove), token) in events.iter().zip(&tokens[..index]) {
                    let _ = remove(*token);
                }
                return Err(error);
            }
        }
    }
    Ok(tokens)
}

/// 系统媒体会话切歌、暂停或进度变更时通过无锁通道立即唤醒轮询线程。
#[cfg(windows)]
pub(super) struct MediaEvents {
    nudge_tx: mpsc::Sender<()>,
    manager: Option<(
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
        [EventToken; 2],
    )>,
    sessions: Vec<(
        windows::Media::Control::GlobalSystemMediaTransportControlsSession,
        [EventToken; 3],
    )>,
    manager_failed: bool,
    sessions_complete: bool,
}

#[cfg(windows)]
impl MediaEvents {
    pub(super) fn new(nudge_tx: mpsc::Sender<()>) -> Self {
        Self {
            nudge_tx,
            manager: None,
            sessions: Vec::new(),
            manager_failed: false,
            sessions_complete: false,
        }
    }

    /// 管理器及全部活跃会话事件均已成功登记，可放慢兜底定时检查间隔。
    pub(super) fn active(&self) -> bool {
        self.manager.is_some() && self.sessions_complete
    }

    fn sync(
        &mut self,
        manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
        sessions: &[windows::Media::Control::GlobalSystemMediaTransportControlsSession],
    ) {
        use windows::Foundation::TypedEventHandler;

        if self.manager_failed {
            return;
        }
        if self.manager.as_ref().is_some_and(|(m, _)| m != manager) {
            self.release();
        }
        if self.manager.is_none() {
            let (tx_a, tx_b) = (self.nudge_tx.clone(), self.nudge_tx.clone());
            let on_sessions = TypedEventHandler::new(move |_, _| {
                let _ = tx_a.send(());
                Ok(())
            });
            let on_current = TypedEventHandler::new(move |_, _| {
                let _ = tx_b.send(());
                Ok(())
            });
            let tokens = register_media_events([
                (&|| manager.SessionsChanged(&on_sessions), &|token| {
                    manager.RemoveSessionsChanged(token)
                }),
                (&|| manager.CurrentSessionChanged(&on_current), &|token| {
                    manager.RemoveCurrentSessionChanged(token)
                }),
            ]);
            match tokens {
                Ok(tokens) => self.manager = Some((manager.clone(), tokens)),
                Err(_) => {
                    self.manager_failed = true;
                    return;
                }
            }
        }

        // 已退出的会话注销事件；新出现的会话登记回调。
        self.sessions.retain(|(session, tokens)| {
            let keep = sessions.contains(session);
            if !keep {
                let _ = session.RemoveMediaPropertiesChanged(tokens[0]);
                let _ = session.RemovePlaybackInfoChanged(tokens[1]);
                let _ = session.RemoveTimelinePropertiesChanged(tokens[2]);
            }
            keep
        });
        for session in sessions {
            if self.sessions.iter().any(|(known, _)| known == session) {
                continue;
            }
            let (tx_a, tx_b, tx_c) = (
                self.nudge_tx.clone(),
                self.nudge_tx.clone(),
                self.nudge_tx.clone(),
            );
            let on_props = TypedEventHandler::new(move |_, _| {
                let _ = tx_a.send(());
                Ok(())
            });
            let on_playback = TypedEventHandler::new(move |_, _| {
                let _ = tx_b.send(());
                Ok(())
            });
            let on_timeline = TypedEventHandler::new(move |_, _| {
                let _ = tx_c.send(());
                Ok(())
            });
            let tokens = register_media_events([
                (&|| session.MediaPropertiesChanged(&on_props), &|token| {
                    session.RemoveMediaPropertiesChanged(token)
                }),
                (&|| session.PlaybackInfoChanged(&on_playback), &|token| {
                    session.RemovePlaybackInfoChanged(token)
                }),
                (
                    &|| session.TimelinePropertiesChanged(&on_timeline),
                    &|token| session.RemoveTimelinePropertiesChanged(token),
                ),
            ]);
            if let Ok(tokens) = tokens {
                self.sessions.push((session.clone(), tokens));
            }
        }
        // 会话登记不完整时沿用原定时间隔，并在下一轮补登。
        self.sessions_complete = self.sessions.len() == sessions.len();
    }

    fn release(&mut self) {
        for (session, tokens) in self.sessions.drain(..) {
            let _ = session.RemoveMediaPropertiesChanged(tokens[0]);
            let _ = session.RemovePlaybackInfoChanged(tokens[1]);
            let _ = session.RemoveTimelinePropertiesChanged(tokens[2]);
        }
        if let Some((manager, tokens)) = self.manager.take() {
            let _ = manager.RemoveSessionsChanged(tokens[0]);
            let _ = manager.RemoveCurrentSessionChanged(tokens[1]);
        }
        self.sessions_complete = false;
    }
}

#[cfg(windows)]
impl Drop for MediaEvents {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(windows)]
#[derive(Default)]
pub(super) struct SmtcThumbCache {
    key: String,
    raw_bytes: Vec<u8>,
    thumb: Option<MediaThumbnail>,
    next_poll: Option<Instant>,
    unchanged_count: u8,
}

#[cfg(windows)]
impl SmtcThumbCache {
    fn get_or_poll(
        &mut self,
        track_key: &str,
        props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    ) -> Option<MediaThumbnail> {
        let now = Instant::now();
        if self.key != track_key {
            self.key = track_key.to_string();
            self.raw_bytes.clear();
            self.thumb = None;
            self.next_poll = None;
            self.unchanged_count = 0;
        }
        if self.next_poll.is_some_and(|at| now < at) {
            return self.thumb.clone();
        }
        if let Some(bytes) = read_smtc_thumbnail_bytes(props) {
            if bytes == self.raw_bytes {
                self.unchanged_count = self.unchanged_count.saturating_add(1);
            } else {
                self.unchanged_count = 0;
                if let Some(decoded) = decode_thumbnail_rgba(&bytes) {
                    self.thumb = Some(decoded);
                }
                self.raw_bytes = bytes;
            }
        }
        let interval_ms = match (&self.thumb, self.unchanged_count) {
            (None, _) => 2500,
            (Some(_), 0..=1) => 4000,
            (Some(_), _) => 30_000,
        };
        self.next_poll = Some(now + Duration::from_millis(interval_ms));
        self.thumb.clone()
    }
}

#[cfg(windows)]
fn read_smtc_thumbnail_bytes(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Vec<u8>> {
    use windows::core::Interface;
    use windows::Storage::Streams::DataReader;

    const MAX_THUMB_BYTES: u64 = 4 * 1024 * 1024;
    let thumb_ref = props.Thumbnail().ok()?;
    let stream_op = thumb_ref.OpenReadAsync().ok()?;
    let stream = wait_winrt_op_bounded(&stream_op, 400)?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_THUMB_BYTES {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let load_op: windows::Foundation::IAsyncOperation<u32> =
        reader.LoadAsync(size as u32).ok()?.cast().ok()?;
    let loaded = wait_winrt_op_bounded(&load_op, 400)?;
    if loaded != size as u32 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub(super) fn poll_smtc_session(
    cached_mgr: &mut Option<
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
    >,
    media_events: &mut MediaEvents,
    thumb_cache: &mut SmtcThumbCache,
    apple_whole: &mut AppleWholeSecondTracker,
    selected_source: &str,
    pinned_source: Option<&str>,
    ignored_sources: &[String],
    sources_out: &mut Vec<MediaSourceInfo>,
) -> Option<SampledMedia> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    if cached_mgr.is_none() {
        let op = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?;
        *cached_mgr = wait_winrt_op_bounded(&op, 450);
    }
    let mgr = cached_mgr.clone()?;
    let current_session = mgr.GetCurrentSession().ok();
    let mut sessions = Vec::new();
    if let Some(ref cur) = current_session {
        sessions.push((cur.clone(), true));
    }
    match mgr.GetSessions() {
        Ok(all) => {
            for s in all {
                if !sessions.iter().any(|(existing, _)| existing == &s) {
                    let is_cur = current_session.as_ref() == Some(&s);
                    sessions.push((s, is_cur));
                }
            }
        }
        Err(_) => {
            *cached_mgr = None;
            media_events.release();
            media_events.manager_failed = false;
            return None;
        }
    }

    let raw_sessions: Vec<_> = sessions.iter().map(|(s, _)| s.clone()).collect();
    media_events.sync(&mgr, &raw_sessions);

    let mut unreadable_selected = false;
    let mut best: Option<(
        (u8, u8, u8),
        SampledMedia,
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    )> = None;

    for (session, is_current_session) in sessions {
        let source = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if is_ignored_media_source(&source, ignored_sources) {
            continue;
        }
        let matches_selected =
            !selected_source.is_empty() && source.eq_ignore_ascii_case(selected_source);

        let Ok(info) = session.GetPlaybackInfo() else {
            if matches_selected {
                unreadable_selected = true;
            }
            continue;
        };
        let status = info.PlaybackStatus().ok();
        let playback_state = match status {
            Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing) => {
                MediaPlaybackState::Playing
            }
            Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused)
            | Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened) => {
                MediaPlaybackState::Paused
            }
            Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped)
            | Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed) => {
                MediaPlaybackState::Stopped
            }
            _ => MediaPlaybackState::Unknown,
        };
        let playing = playback_state == MediaPlaybackState::Playing;
        let pos_enabled = info
            .Controls()
            .ok()
            .and_then(|c| c.IsPlaybackPositionEnabled().ok())
            .unwrap_or(false);
        let info_type = info
            .PlaybackType()
            .ok()
            .and_then(|k| k.Value().ok())
            .map(|k| k.0);

        let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
            if matches_selected {
                unreadable_selected = true;
            }
            continue;
        };
        let Some(props) = wait_winrt_op_bounded(&props_op, 450) else {
            if matches_selected {
                unreadable_selected = true;
            }
            continue;
        };
        let prop_type = props
            .PlaybackType()
            .ok()
            .and_then(|k| k.Value().ok())
            .map(|k| k.0);
        let type_code = if info_type == Some(2) {
            info_type
        } else {
            prop_type.or(info_type)
        };

        let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
        let title = title.trim();
        if title.is_empty() || title.len() > 4096 {
            if matches_selected {
                unreadable_selected = true;
            }
            continue;
        }
        let raw_artist = props
            .Artist()
            .map(|s| s.to_string())
            .unwrap_or_default()
            .trim()
            .to_string();
        let raw_album = props
            .AlbumTitle()
            .map(|s| s.to_string())
            .unwrap_or_default()
            .trim()
            .to_string();
        let (artist, album) = normalize_apple_music_metadata(&source, raw_artist, raw_album);

        if is_likely_video_title_or_source(title, &artist, &album, &source, type_code) {
            continue;
        }

        let mut raw_position_secs = 0.0;
        let mut position_secs = 0.0;
        let mut duration_secs = 0.0;
        let mut has_timeline = false;
        let mut seek_range_usable = false;
        let mut has_event_time = false;
        let mut event_time_ms = None;
        let mut now_utc_ms = None;
        let mut timeline_updated_at = None;
        if let Ok(tl) = session.GetTimelineProperties() {
            let start_secs = tl
                .StartTime()
                .map(|s| (s.Duration as f64 / 10_000_000.0).max(0.0))
                .unwrap_or(0.0);
            if let Ok(p) = tl.Position() {
                raw_position_secs = (p.Duration as f64 / 10_000_000.0 - start_secs).max(0.0);
                position_secs = raw_position_secs;
            }
            if let Ok(e) = tl.EndTime() {
                duration_secs = (e.Duration as f64 / 10_000_000.0 - start_secs).max(0.0);
            }
            let min_seek_secs = tl
                .MinSeekTime()
                .ok()
                .map(|t| t.Duration as f64 / 10_000_000.0);
            let max_seek_secs = tl
                .MaxSeekTime()
                .ok()
                .map(|t| t.Duration as f64 / 10_000_000.0);
            let last_updated_raw = tl
                .LastUpdatedTime()
                .ok()
                .map(|at| at.UniversalTime)
                .unwrap_or(0);
            has_event_time = last_updated_raw > 116_444_736_000_000_000;
            if has_event_time {
                event_time_ms =
                    Some(((last_updated_raw - 116_444_736_000_000_000) / 10_000) as u64);
                let now =
                    unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
                let now_ft = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
                if now_ft > 116_444_736_000_000_000 {
                    now_utc_ms = Some(((now_ft - 116_444_736_000_000_000) / 10_000) as u64);
                }
                if playing {
                    let lag = (now_ft - last_updated_raw) as f64 / 10_000_000.0;
                    if (0.0..86_400.0).contains(&lag) {
                        position_secs += lag;
                    }
                }
            }
            has_timeline = raw_position_secs > 0.0 || duration_secs > 0.0 || has_event_time;
            seek_range_usable = min_seek_secs
                .zip(max_seek_secs)
                .is_some_and(|(min_s, max_s)| max_s > min_s)
                || duration_secs > 0.05;
            if duration_secs > 0.0 {
                position_secs = position_secs.min(duration_secs);
            }
            if has_timeline {
                timeline_updated_at = Some(Instant::now());
            }
        }
        let can_seek = pos_enabled && has_timeline && duration_secs > 0.05 && seek_range_usable;

        let mut snap = MediaSnapshot {
            title: title.to_string(),
            artist,
            album,
            source,
            song_id: None,
            playing,
            playback_state,
            position_secs,
            duration_secs,
            has_timeline,
            can_seek,
            timeline_updated_at,
            thumbnail: None,
            volume: None,
        };
        apple_whole.refine(&mut snap, raw_position_secs, event_time_ms, now_utc_ms);

        if !snap.source.trim().is_empty()
            && !sources_out
                .iter()
                .any(|s| s.source.eq_ignore_ascii_case(&snap.source))
        {
            sources_out.push(MediaSourceInfo {
                source: snap.source.clone(),
                title: snap.title.clone(),
                playing: snap.playing,
            });
        }

        let is_pinned = pinned_source
            .filter(|p| !p.trim().is_empty())
            .is_some_and(|p| snap.source.eq_ignore_ascii_case(p));
        let rank = if is_pinned {
            (0, 0, 0)
        } else {
            let (tier, sel, cur) =
                smtc_session_rank(&snap, type_code, selected_source, is_current_session);
            (tier.saturating_add(1), sel, cur)
        };
        let sampled = SampledMedia {
            snap,
            event_time_ms,
            has_event_time,
            raw_position_secs,
        };
        if best
            .as_ref()
            .is_none_or(|(old_rank, _, _)| rank < *old_rank)
        {
            best = Some((rank, sampled, props));
        }
    }

    // 当前活跃播放器正在重载曲目（短暂返回空标题）且没有其他播放器真正开播时，不误切到后台暂停会话
    if unreadable_selected && best.as_ref().is_some_and(|(rank, _, _)| rank.0 >= 3) {
        return None;
    }

    best.map(|(_, mut sampled, props)| {
        let key = sampled.snap.track_key();
        sampled.snap.thumbnail = thumb_cache.get_or_poll(&key, &props);
        sampled
    })
}

#[cfg(windows)]
pub(super) fn is_media_source_process_alive(source: &str) -> bool {
    let low = source.trim().to_ascii_lowercase();
    let exe = if low.contains("cloudmusic") || low.contains("netease") {
        "cloudmusic.exe"
    } else if low.contains("qqmusic") {
        "qqmusic.exe"
    } else if low.contains("kugou") {
        "kugou.exe"
    } else if low.contains("kwmusic") {
        "kwmusic.exe"
    } else if low.contains("spotify") {
        "spotify.exe"
    } else if low.contains("sodamusic") || low.contains("汽水") {
        "sodamusic.exe"
    } else if low.contains("bodian") {
        "bodian_pc.exe"
    } else if low.contains("applemusic") {
        "applemusic.exe"
    } else if low.ends_with(".exe") {
        low.rsplit(['\\', '/']).next().unwrap_or(&low)
    } else {
        return false;
    };
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut alive = false;
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(exe) {
                alive = true;
                break;
            }
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        alive
    }
}

#[cfg(windows)]
fn send_media_virtual_key(cmd: MediaTransport) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
    };
    let vk: VIRTUAL_KEY = match cmd {
        MediaTransport::Toggle => VK_MEDIA_PLAY_PAUSE,
        MediaTransport::Next => VK_MEDIA_NEXT_TRACK,
        MediaTransport::Prev => VK_MEDIA_PREV_TRACK,
        _ => return false,
    };
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) == inputs.len() as u32 }
}

/// 将相对于 `StartTime` 的目标进度秒数转换为 SMTC 绝对 100ns ticks，优先按 `MinSeekTime`/`MaxSeekTime` 限幅，否则按 `[StartTime, EndTime]` 限幅。
pub(super) fn compute_smtc_seek_ticks(
    secs: f64,
    start_secs: f64,
    end_secs: f64,
    min_seek_secs: Option<f64>,
    max_seek_secs: Option<f64>,
) -> i64 {
    let start = if start_secs.is_finite() {
        start_secs.max(0.0)
    } else {
        0.0
    };
    let rel = if secs.is_finite() { secs.max(0.0) } else { 0.0 };
    let abs_target = start + rel;
    let clamped = match (min_seek_secs, max_seek_secs) {
        (Some(min_s), Some(max_s))
            if min_s.is_finite() && max_s.is_finite() && max_s > min_s =>
        {
            abs_target.clamp(min_s, max_s).max(0.0)
        }
        _ if end_secs.is_finite() && end_secs > start => abs_target.clamp(start, end_secs),
        _ => abs_target.max(0.0),
    };
    (clamped * 10_000_000.0).round() as i64
}

#[cfg(windows)]
pub(super) fn execute_smtc_transport(cmd: MediaTransport, source: &str) -> bool {
    match cmd {
        MediaTransport::SetVolume(percent) => {
            return crate::shell::music_volume::set_volume(source, percent);
        }
        MediaTransport::SetMute(muted) => {
            return crate::shell::music_volume::set_mute(source, muted);
        }
        MediaTransport::Seek(secs) => {
            if !secs.is_finite() || secs < 0.0 {
                return false;
            }
        }
        _ => {
            if source.eq_ignore_ascii_case("cloudmusic.exe") && netease_native::control(cmd) {
                return true;
            }
        }
    }
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return !matches!(cmd, MediaTransport::Seek(_))
            && (netease_native::control(cmd) || send_media_virtual_key(cmd));
    };
    let Some(mgr) = wait_winrt_op_bounded(&op, 450) else {
        return !matches!(cmd, MediaTransport::Seek(_))
            && (netease_native::control(cmd) || send_media_virtual_key(cmd));
    };
    let session = if !source.is_empty() {
        mgr.GetSessions().ok().and_then(|list| {
            list.into_iter().find(|s| {
                s.SourceAppUserModelId()
                    .ok()
                    .is_some_and(|id| id.to_string().eq_ignore_ascii_case(source))
            })
        })
    } else {
        mgr.GetCurrentSession().ok()
    };
    let Some(session) = session else {
        return !matches!(cmd, MediaTransport::Seek(_))
            && (netease_native::control(cmd) || send_media_virtual_key(cmd));
    };
    let res_op = match cmd {
        MediaTransport::Toggle => session.TryTogglePlayPauseAsync(),
        MediaTransport::Next => session.TrySkipNextAsync(),
        MediaTransport::Prev => session.TrySkipPreviousAsync(),
        MediaTransport::Seek(secs) => {
            let pos_enabled = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|i| i.Controls().ok())
                .and_then(|c| c.IsPlaybackPositionEnabled().ok())
                == Some(true);
            if !pos_enabled {
                return false;
            }
            let (start_secs, end_secs, min_seek_secs, max_seek_secs) = session
                .GetTimelineProperties()
                .ok()
                .map(|tl| {
                    let start = tl
                        .StartTime()
                        .ok()
                        .map(|t| (t.Duration as f64 / 10_000_000.0).max(0.0))
                        .unwrap_or(0.0);
                    let end = tl
                        .EndTime()
                        .ok()
                        .map(|t| (t.Duration as f64 / 10_000_000.0).max(0.0))
                        .unwrap_or(0.0);
                    let min_seek = tl
                        .MinSeekTime()
                        .ok()
                        .map(|t| t.Duration as f64 / 10_000_000.0);
                    let max_seek = tl
                        .MaxSeekTime()
                        .ok()
                        .map(|t| t.Duration as f64 / 10_000_000.0);
                    (start, end, min_seek, max_seek)
                })
                .unwrap_or((0.0, 0.0, None, None));
            let ticks = compute_smtc_seek_ticks(
                secs,
                start_secs,
                end_secs,
                min_seek_secs,
                max_seek_secs,
            );
            session.TryChangePlaybackPositionAsync(ticks)
        }
        MediaTransport::SetVolume(_) | MediaTransport::SetMute(_) => unreachable!(),
    };
    if let Ok(op) = res_op {
        wait_winrt_op_bounded(&op, 450).unwrap_or(false)
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_media_event_registration_rolls_back_preceding_tokens() {
        let removed = std::cell::RefCell::new(Vec::new());
        let register = |value| move || Ok(EventToken { Value: value });
        let remove = |token: EventToken| {
            removed.borrow_mut().push(token.Value);
            Ok(())
        };
        let fail = || {
            Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ))
        };

        assert!(register_media_events([
            (&register(1), &remove),
            (&register(2), &remove),
            (&fail, &remove),
        ])
        .is_err());
        assert_eq!(*removed.borrow(), [1, 2]);

        removed.borrow_mut().clear();
        let ok = register_media_events([(&register(10), &remove), (&register(20), &remove)])
            .expect("all-succeeding registrations should return tokens");
        assert_eq!([ok[0].Value, ok[1].Value], [10, 20]);
        assert!(removed.borrow().is_empty());
    }
}
