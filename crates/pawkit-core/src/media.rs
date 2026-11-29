//! 跨模块共享的媒体播放状态、专辑封面缩略图、进度快照与传输控制 DTO。

use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaPlaybackState {
    #[default]
    Unknown,
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaThumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaSnapshot {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
    pub song_id: Option<u64>,
    pub playing: bool,
    pub playback_state: MediaPlaybackState,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub has_timeline: bool,
    pub can_seek: bool,
    pub timeline_updated_at: Option<Instant>,
    pub thumbnail: Option<MediaThumbnail>,
    /// 当前播放器在 Windows 音频混音器中的独立音量 (0..=100, muted)。
    pub volume: Option<(u32, bool)>,
}

impl MediaSnapshot {
    pub fn display_line(&self) -> String {
        if self.artist.trim().is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.title, self.artist)
        }
    }

    pub fn track_key(&self) -> String {
        format!("{}|{}|{}|{}", self.source, self.title, self.artist, self.album)
    }

    /// 外推当前播放进度（秒）；若播放器未提供时间线则返回 `None`。暂停时冻结在采样位置。
    pub fn current_position_secs(&self) -> Option<f64> {
        if !self.has_timeline {
            return None;
        }
        let mut pos = self.position_secs.max(0.0);
        if self.playing {
            if let Some(at) = self.timeline_updated_at {
                pos += at.elapsed().as_secs_f64();
            }
        }
        if self.duration_secs > 0.0 {
            pos = pos.min(self.duration_secs);
        }
        Some(pos)
    }

    /// 0.0..=1.0 播放进度比例；缺少时长或时间线时返回 `None`。
    pub fn progress_fraction(&self) -> Option<f32> {
        if !self.has_timeline || self.duration_secs <= 0.0 {
            return None;
        }
        let pos = self.current_position_secs()?;
        Some((pos / self.duration_secs).clamp(0.0, 1.0) as f32)
    }
}

/// 判断两份媒体快照在可感知字段（曲目、播放态、时长、时间线误差、音量与封面指针）上是否等价。
pub fn snapshots_meaningfully_equal(a: &Option<MediaSnapshot>, b: &Option<MediaSnapshot>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            let same_thumb = match (&x.thumbnail, &y.thumbnail) {
                (None, None) => true,
                (Some(tx), Some(ty)) => Arc::ptr_eq(&tx.rgba, &ty.rgba),
                _ => false,
            };
            let pos_equal = match (x.current_position_secs(), y.current_position_secs()) {
                (Some(px), Some(py)) => (px - py).abs() < 0.65,
                (None, None) => true,
                _ => false,
            };
            x.title == y.title
                && x.artist == y.artist
                && x.album == y.album
                && x.source == y.source
                && x.song_id == y.song_id
                && x.playing == y.playing
                && x.playback_state == y.playback_state
                && x.has_timeline == y.has_timeline
                && x.can_seek == y.can_seek
                && (x.duration_secs - y.duration_secs).abs() < 0.25
                && pos_equal
                && x.volume == y.volume
                && same_thumb
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaTransport {
    Prev,
    Toggle,
    Next,
    Seek(f64),
    SetVolume(u32),
    SetMute(bool),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_snapshot_display_and_progress_helpers_work() {
        let mut snap = MediaSnapshot {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            source: "cloudmusic.exe".into(),
            song_id: Some(186016),
            playing: false,
            playback_state: MediaPlaybackState::Paused,
            position_secs: 60.0,
            duration_secs: 240.0,
            has_timeline: true,
            can_seek: false,
            timeline_updated_at: None,
            thumbnail: None,
            volume: Some((80, false)),
        };
        assert_eq!(snap.display_line(), "晴天 - 周杰伦");
        assert_eq!(snap.track_key(), "cloudmusic.exe|晴天|周杰伦|叶惠美");
        assert_eq!(snap.current_position_secs(), Some(60.0));
        assert!((snap.progress_fraction().unwrap() - 0.25).abs() < 1e-6);

        let mut seekable = snap.clone();
        seekable.can_seek = true;
        assert!(!snapshots_meaningfully_equal(&Some(snap.clone()), &Some(seekable)));

        snap.artist.clear();
        assert_eq!(snap.display_line(), "晴天");

        snap.has_timeline = false;
        assert_eq!(snap.current_position_secs(), None);
        assert_eq!(snap.progress_fraction(), None);
    }
}
