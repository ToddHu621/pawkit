use pawkit_core::media::MediaSnapshot;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_TEXT: usize = 1024 * 1024;

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "music".into(),
        name: "音乐与歌词".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "本地与在线多源同步歌词解析、译文合并与播放进度校准".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::Info,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "music".into(),
            "lyrics".into(),
            "lrc".into(),
            "音乐".into(),
            "歌词".into(),
        ],
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsConfig {
    pub enabled: bool,
    pub network_enabled: bool,
    pub show_translation: bool,
    pub offset_ms: i32,
    pub local_dir: String,
}

impl Default for LyricsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            network_enabled: true,
            show_translation: true,
            offset_ms: 0,
            local_dir: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncState {
    Synced,
    UnsyncedOnly,
    Instrumental,
    NoProgress,
    #[default]
    Disabled,
    Unavailable,
}

impl SyncState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Synced => "逐句同步",
            Self::UnsyncedOnly => "仅纯文本歌词",
            Self::Instrumental => "纯音乐",
            Self::NoProgress => "暂无同步进度",
            Self::Disabled => "歌词已关闭",
            Self::Unavailable => "暂无歌词",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub time_secs: f32,
    pub text: String,
    pub translation: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricWord {
    pub start_secs: f32,
    pub duration_secs: f32,
    pub char_start: usize,
    pub char_end: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LyricsDoc {
    pub lines: Vec<LyricLine>,
    pub line_words: Vec<Vec<LyricWord>>,
    pub synced: bool,
    pub instrumental: bool,
    pub source_label: String,
}

impl LyricsDoc {
    /// 根据播放进度（秒）和手动微调 `offset_ms` 查找当前应当高亮的歌词行号。
    /// 正数 `offset_ms` 表示歌词提前显示。
    pub fn index_at(&self, position_secs: f64, offset_ms: i32) -> Option<usize> {
        self.index_at_shifted(shifted_position(position_secs, offset_ms))
    }

    fn index_at_shifted(&self, position_secs: f64) -> Option<usize> {
        if !self.synced || !position_secs.is_finite() || position_secs < 0.0 {
            return None;
        }
        let position_secs = position_secs as f32;
        self.lines.iter().rposition(|line| line.time_secs <= position_secs)
    }

    pub fn line_at(&self, position_secs: f64, offset_ms: i32) -> Option<&LyricLine> {
        let idx = self.index_at(position_secs, offset_ms)?;
        self.lines.get(idx)
    }

    pub fn has_word_timings(&self) -> bool {
        self.line_words.iter().any(|words| !words.is_empty())
    }

    pub fn line_words_at(&self, index: usize) -> &[LyricWord] {
        self.line_words.get(index).map_or(&[], Vec::as_slice)
    }

    /// 计算第 `index` 句在已应用偏移的播放位置 `shifted_position_secs` 处的演唱进度（`0.0..=1.0`）。
    /// 存在逐字时间轴时按字内精确插值；否则平滑回退到逐句线性扫色进度。
    pub fn line_progress_at(
        &self,
        index: usize,
        shifted_position_secs: f64,
        fallback_end_secs: f64,
    ) -> f32 {
        let Some(line) = self.lines.get(index) else {
            return 0.0;
        };
        if !shifted_position_secs.is_finite() {
            return 0.0;
        }
        let text = line.text.trim();
        let total_chars = text.chars().count();
        if total_chars == 0 {
            return 0.0;
        }

        let line_start = f64::from(line.time_secs);
        let raw_end = self
            .lines
            .get(index + 1..)
            .and_then(|rest| rest.iter().find(|next| next.time_secs > line.time_secs))
            .map_or(fallback_end_secs, |next| f64::from(next.time_secs));
        let line_end = if raw_end.is_finite() && raw_end > line_start {
            raw_end
        } else {
            line_start + (total_chars as f64 / 12.0 + 1.0).max(3.0)
        };

        let words = self.line_words_at(index);
        if !words.is_empty() {
            let pos = shifted_position_secs;
            if pos <= f64::from(words[0].start_secs) {
                return 0.0;
            }
            for (i, word) in words.iter().enumerate() {
                let w_start = f64::from(word.start_secs);
                if pos < w_start {
                    let completed = if i > 0 { words[i - 1].char_end } else { 0 };
                    return (completed as f64 / total_chars as f64).clamp(0.0, 1.0) as f32;
                }
                let w_end = if word.duration_secs.is_finite() && word.duration_secs > 0.0 {
                    w_start + f64::from(word.duration_secs)
                } else if let Some(next) = words.get(i + 1).filter(|n| n.start_secs > word.start_secs) {
                    f64::from(next.start_secs)
                } else {
                    line_end.max(w_start + 0.001)
                };
                if pos < w_end {
                    let span = (w_end - w_start).max(1e-6);
                    let frac = ((pos - w_start) / span).clamp(0.0, 1.0);
                    let chars_done = word.char_start as f64
                        + word.char_end.saturating_sub(word.char_start) as f64 * frac;
                    return (chars_done / total_chars as f64).clamp(0.0, 1.0) as f32;
                }
            }
            return 1.0;
        }

        ((shifted_position_secs - line_start) / (line_end - line_start))
            .clamp(0.0, 1.0) as f32
    }
}

fn shifted_position(position_secs: f64, offset_ms: i32) -> f64 {
    position_secs + f64::from(offset_ms) / 1000.0
}

#[derive(Clone, Debug, Default)]
pub struct LyricsSnapshot {
    pub track_key: String,
    pub title: String,
    pub artist: String,
    pub sync_state: SyncState,
    pub status_message: String,
    pub doc: Option<LyricsDoc>,
    pub offset_ms: i32,
    pub show_translation: bool,
    pub loading: bool,
    pub last_error: Option<String>,
}

impl LyricsSnapshot {
    /// 核对当前歌词快照是否与目标曲目属于同一首歌，杜绝切歌瞬间串显上一首的歌词。
    pub fn matches_media(&self, media: Option<&MediaSnapshot>) -> bool {
        let Some(m) = media else {
            return false;
        };
        let target = m.track_key();
        !target.is_empty() && self.track_key == target
    }

    /// 结合当前实时外推播放进度计算当前句索引。
    pub fn active_line_index(&self, media: Option<&MediaSnapshot>) -> Option<usize> {
        self.active_line_timing(media?, None).map(|(index, _)| index)
    }

    /// 所有歌词表面共用同一时间线。拖动预览沿用当前曲目及偏移。
    pub fn active_line_timing(
        &self,
        media: &MediaSnapshot,
        preview_secs: Option<f64>,
    ) -> Option<(usize, f64)> {
        if self.effective_sync_state(Some(media)) != SyncState::Synced {
            return None;
        }
        let doc = self.doc.as_ref()?;
        let position_secs = preview_secs.or_else(|| media.current_position_secs())?;
        let shifted = shifted_position(position_secs, self.offset_ms);
        Some((doc.index_at_shifted(shifted)?, shifted))
    }

    pub fn active_line<'a>(&'a self, media: Option<&MediaSnapshot>) -> Option<&'a LyricLine> {
        let idx = self.active_line_index(media)?;
        self.doc.as_ref()?.lines.get(idx)
    }

    pub fn active_line_text(&self, media: Option<&MediaSnapshot>) -> Option<&str> {
        self.active_line(media)
            .map(|l| l.text.as_str())
            .filter(|t| !t.trim().is_empty())
    }

    /// 根据当前媒体时间线支持情况，实时得出精确同步状态。
    pub fn effective_sync_state(&self, media: Option<&MediaSnapshot>) -> SyncState {
        if self.sync_state == SyncState::Disabled {
            return SyncState::Disabled;
        }
        if let Some(m) = media {
            if !self.matches_media(Some(m)) {
                return SyncState::Unavailable;
            }
        }
        let Some(doc) = &self.doc else {
            return self.sync_state;
        };
        if doc.instrumental {
            return SyncState::Instrumental;
        }
        if !doc.synced {
            return SyncState::UnsyncedOnly;
        }
        let has_progress = media
            .map(|m| m.has_timeline && m.current_position_secs().is_some())
            .unwrap_or(false);
        if has_progress {
            SyncState::Synced
        } else {
            SyncState::NoProgress
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Unavailable(String),
    NotFound,
    InvalidResponse(String),
    IncompleteMetadata,
}

impl FetchError {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "暂未获取歌词，可重试",
            Self::NotFound => "未找到匹配歌词",
            Self::InvalidResponse(_) => "歌词响应异常",
            Self::IncompleteMetadata => "播放器未提供完整歌曲信息",
        }
    }
}
