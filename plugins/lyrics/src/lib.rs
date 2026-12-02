//! 歌词解析、本地/可选联网查找与时间轴同步服务：
//! - 支持标准 LRC 解析（含双语同时间戳合并、`[offset:...]` 标签与纯文本降级）；
//! - 显式区分 `SyncState`（Synced / UnsyncedOnly / Instrumental / NoProgress / Disabled / Unavailable）；
//! - 联网查词与译文严格受 `LyricsConfig::network_enabled` 控制，关闭时 0 网络请求、0 后台空转。

use pawkit_core::media::MediaSnapshot;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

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

const MAX_TEXT: usize = 1024 * 1024;
const MAX_LINES: usize = 5000;
const MAX_LINE_TEXT: usize = 8192;
const NEGATIVE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_CACHE_FILES: usize = 500;
const MAX_CACHE_BYTES: u64 = 16 * 1024 * 1024;

fn read_text_bounded(path: &Path, limit: usize) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > limit as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut raw).ok()?;
    (raw.len() <= limit).then_some(raw)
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

fn parse_time(tag: &str) -> Option<f32> {
    let mut parts = tag.split(':');
    let m: u32 = parts.next()?.trim().parse().ok()?;
    let rest = parts.next()?.trim();
    let seconds = match parts.next() {
        Some(fraction) => format!("{rest}.{fraction}"),
        None => rest.replace(',', "."),
    };
    if parts.next().is_some() {
        return None;
    }
    let s: f32 = seconds.parse().ok()?;
    if !s.is_finite() || !(0.0..60.0).contains(&s) {
        return None;
    }
    Some(m as f32 * 60.0 + s)
}

fn parse_lrc_offset_tag(tag: &str) -> Option<f32> {
    let rest = tag.strip_prefix("offset:").or_else(|| tag.strip_prefix("OFFSET:"))?;
    let ms: i32 = rest.trim().parse().ok()?;
    Some(ms as f32 / 1000.0)
}

fn is_metadata_tag(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    ["ti:", "ar:", "al:", "by:", "offset:", "re:", "ve:"]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn is_instrumental_text(lines: &[LyricLine]) -> bool {
    let non_empty: Vec<&str> = lines
        .iter()
        .map(|l| l.text.trim())
        .filter(|t| !t.is_empty() && !is_credit(t))
        .collect();
    if non_empty.is_empty() || non_empty.len() > 2 {
        return false;
    }
    non_empty.iter().all(|t| {
        let low = t.to_ascii_lowercase();
        t.contains("纯音乐")
            || t.contains("无人声")
            || low.contains("instrumental")
            || low == "music"
    })
}

fn remap_words_to_trimmed(
    untrimmed: &str,
    raw_spans: Vec<(f32, f32, usize, usize)>,
) -> (String, Vec<LyricWord>) {
    let trimmed = untrimmed.trim().to_string();
    let trimmed_chars = trimmed.chars().count();
    if trimmed_chars == 0 || raw_spans.is_empty() {
        return (trimmed, Vec::new());
    }
    let lead_ws = untrimmed.chars().take_while(|c| c.is_whitespace()).count();
    let mut words = Vec::with_capacity(raw_spans.len());
    for (start_secs, duration_secs, cs, ce) in raw_spans {
        let new_cs = cs.saturating_sub(lead_ws).min(trimmed_chars);
        let new_ce = ce.saturating_sub(lead_ws).min(trimmed_chars);
        if new_ce > new_cs && start_secs.is_finite() {
            words.push(LyricWord {
                start_secs: start_secs.max(0.0),
                duration_secs: if duration_secs.is_finite() && duration_secs > 0.0 {
                    duration_secs
                } else {
                    0.0
                },
                char_start: new_cs,
                char_end: new_ce,
            });
        }
    }
    (trimmed, words)
}

fn parse_enhanced_lrc_body(
    body_raw: &str,
    line_start_secs: f32,
) -> (String, Vec<LyricWord>, Option<f32>) {
    static WORD_TIMED_TAG: OnceLock<Regex> = OnceLock::new();
    let word_tag = WORD_TIMED_TAG
        .get_or_init(|| Regex::new(r"<(\d{1,3}:\d{2}(?:[.,:]\d{1,3})?)>").unwrap());
    let tags: Vec<(usize, usize, f32)> = word_tag
        .captures_iter(body_raw)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            let t = parse_time(&cap[1])?;
            Some((full.start(), full.end(), t))
        })
        .collect();
    if tags.is_empty() {
        return (body_raw.trim().to_string(), Vec::new(), None);
    }

    let mut untrimmed = String::with_capacity(body_raw.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(tags.len() + 1);
    let mut char_pos = 0usize;
    let mut explicit_end: Option<f32> = None;

    let prefix = &body_raw[..tags[0].0];
    if !prefix.is_empty() {
        let count = prefix.chars().count();
        let dur = (tags[0].2 - line_start_secs).max(0.0);
        raw_spans.push((line_start_secs, dur, char_pos, char_pos + count));
        untrimmed.push_str(prefix);
        char_pos += count;
    }

    for (i, &(_, be, t_i)) in tags.iter().enumerate() {
        let next_bs = tags.get(i + 1).map_or(body_raw.len(), |m| m.0);
        let piece = &body_raw[be..next_bs];
        if piece.is_empty() {
            if i + 1 == tags.len() {
                explicit_end = Some(t_i);
            }
            continue;
        }
        let count = piece.chars().count();
        let dur = tags
            .get(i + 1)
            .map_or(0.0, |next| (next.2 - t_i).max(0.0));
        raw_spans.push((t_i, dur, char_pos, char_pos + count));
        untrimmed.push_str(piece);
        char_pos += count;
    }

    let (trimmed, words) = remap_words_to_trimmed(&untrimmed, raw_spans);
    (trimmed, words, explicit_end)
}

fn parse_ms_word_tags(rest: &str, line_start_ms: u32, line_dur_ms: u32) -> (String, Vec<LyricWord>) {
    static MS_WORD: OnceLock<Regex> = OnceLock::new();
    let word_re = MS_WORD.get_or_init(|| {
        Regex::new(r"(?:<(\d+),(\d+)(?:,\d+)?>|\((\d+),(\d+)(?:,\d+)?\))").unwrap()
    });
    let matches: Vec<(usize, usize, u32, u32, bool)> = word_re
        .captures_iter(rest)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            if let (Some(a), Some(b)) = (cap.get(1), cap.get(2)) {
                Some((full.start(), full.end(), a.as_str().parse().ok()?, b.as_str().parse().ok()?, true))
            } else {
                Some((
                    full.start(),
                    full.end(),
                    cap.get(3)?.as_str().parse().ok()?,
                    cap.get(4)?.as_str().parse().ok()?,
                    false,
                ))
            }
        })
        .collect();
    if matches.is_empty() {
        return (rest.trim().to_string(), Vec::new());
    }

    let prefix = &rest[..matches[0].0];
    let suffix = &rest[matches.last().unwrap().1..];
    let tag_after_word = !prefix.trim().is_empty() && suffix.trim().is_empty();
    let all_angle = matches.iter().all(|m| m.4);
    let relative_offset = all_angle
        && line_start_ms > 500
        && matches[0].2.saturating_add(500) < line_start_ms
        && matches
            .iter()
            .all(|m| m.2 <= line_dur_ms.saturating_add(1000));

    let to_start_secs = |raw_ms: u32| -> f32 {
        let abs_ms = if relative_offset {
            line_start_ms.saturating_add(raw_ms)
        } else {
            raw_ms
        };
        abs_ms as f32 / 1000.0
    };

    let mut untrimmed = String::with_capacity(rest.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(matches.len());
    let mut char_pos = 0usize;

    if tag_after_word {
        let mut prev_end = 0usize;
        for &(bs, be, ws, wd, _) in &matches {
            let piece = &rest[prev_end..bs];
            prev_end = be;
            let count = piece.chars().count();
            if count > 0 {
                raw_spans.push((
                    to_start_secs(ws),
                    wd as f32 / 1000.0,
                    char_pos,
                    char_pos + count,
                ));
                untrimmed.push_str(piece);
                char_pos += count;
            }
        }
        untrimmed.push_str(&rest[prev_end..]);
    } else {
        if !prefix.is_empty() {
            untrimmed.push_str(prefix);
            char_pos += prefix.chars().count();
        }
        for (i, &(_, be, ws, wd, _)) in matches.iter().enumerate() {
            let next_bs = matches.get(i + 1).map_or(rest.len(), |m| m.0);
            let piece = &rest[be..next_bs];
            let count = piece.chars().count();
            if count > 0 {
                raw_spans.push((
                    to_start_secs(ws),
                    wd as f32 / 1000.0,
                    char_pos,
                    char_pos + count,
                ));
                untrimmed.push_str(piece);
                char_pos += count;
            }
        }
    }

    remap_words_to_trimmed(&untrimmed, raw_spans)
}

fn parse_krc_word_tags(rest: &str, line_start_ms: u32) -> (String, Vec<LyricWord>) {
    static WORD_TAG: OnceLock<Regex> = OnceLock::new();
    let word_tag = WORD_TAG.get_or_init(|| Regex::new(r"<(\d+),(\d+),\d+>").unwrap());
    let matches: Vec<(usize, usize, u32, u32)> = word_tag
        .captures_iter(rest)
        .filter_map(|cap| {
            let full = cap.get(0)?;
            Some((
                full.start(),
                full.end(),
                cap[1].parse::<u32>().ok()?,
                cap[2].parse::<u32>().ok()?,
            ))
        })
        .collect();
    if matches.is_empty() {
        return (rest.trim().to_string(), Vec::new());
    }

    let mut untrimmed = String::with_capacity(rest.len());
    let mut raw_spans: Vec<(f32, f32, usize, usize)> = Vec::with_capacity(matches.len());
    let mut char_pos = 0usize;

    let prefix = &rest[..matches[0].0];
    if !prefix.is_empty() {
        untrimmed.push_str(prefix);
        char_pos += prefix.chars().count();
    }
    for (i, &(_, be, off_ms, dur_ms)) in matches.iter().enumerate() {
        let next_bs = matches.get(i + 1).map_or(rest.len(), |m| m.0);
        let piece = &rest[be..next_bs];
        let count = piece.chars().count();
        if count > 0 {
            let start_secs = line_start_ms.saturating_add(off_ms) as f32 / 1000.0;
            let duration_secs = dur_ms as f32 / 1000.0;
            raw_spans.push((start_secs, duration_secs, char_pos, char_pos + count));
            untrimmed.push_str(piece);
            char_pos += count;
        }
    }

    remap_words_to_trimmed(&untrimmed, raw_spans)
}

struct ParsedLrcEntry {
    line: LyricLine,
    words: Vec<LyricWord>,
    explicit_end_secs: Option<f32>,
}

/// 解析标准 LRC 文本；支持多时间戳复用、行内方括号保留、`[offset:ms]`、逐字 `<mm:ss.xx>` 标签及同时间戳双语译文合并。
pub fn parse_lrc(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT {
        return LyricsDoc::default();
    }
    let mut raw_lines: Vec<(f32, String, Vec<LyricWord>, Option<f32>)> = Vec::new();
    let mut copied = 0usize;
    let mut tag_offset_secs = 0.0f32;

    for line in raw.lines() {
        let mut times = Vec::new();
        let mut text = line.trim_start_matches('\u{feff}');
        while text.starts_with('[') {
            let Some(end_rel) = text.find(']') else {
                break;
            };
            let tag = &text[1..end_rel];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if let Some(off) = parse_lrc_offset_tag(tag) {
                tag_offset_secs = off;
            } else if times.is_empty() && is_metadata_tag(tag) {
                text = &text[end_rel + 1..];
                continue;
            } else {
                break;
            }
            text = &text[end_rel + 1..];
        }
        let body_raw = text.trim();
        let first_t = times.first().copied().unwrap_or(0.0);
        let (body, base_words, base_explicit_end) = parse_enhanced_lrc_body(body_raw, first_t);
        copied = copied.saturating_add(body.len().saturating_mul(times.len()));
        if body.len() > MAX_LINE_TEXT || copied > 2 * MAX_TEXT || raw_lines.len() + times.len() > MAX_LINES {
            return LyricsDoc::default();
        }
        if body.is_empty() && times.is_empty() {
            continue;
        }
        for t in times {
            let adj = (t + tag_offset_secs).max(0.0);
            let delta = (t - first_t) + tag_offset_secs;
            let shifted_words: Vec<LyricWord> = base_words
                .iter()
                .map(|w| LyricWord {
                    start_secs: (w.start_secs + delta).max(0.0),
                    duration_secs: w.duration_secs,
                    char_start: w.char_start,
                    char_end: w.char_end,
                })
                .collect();
            let shifted_end = base_explicit_end.map(|e| (e + delta).max(0.0));
            raw_lines.push((adj, body.clone(), shifted_words, shifted_end));
        }
    }

    raw_lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // 合并同时间戳的双语译文行（第一条为原文，紧随同时间戳的非空行合并为 translation）
    let mut merged: Vec<ParsedLrcEntry> = Vec::with_capacity(raw_lines.len());
    for (t, text, words, explicit_end_secs) in raw_lines {
        if let Some(last) = merged.last_mut() {
            if (last.line.time_secs - t).abs() < 0.01
                && !last.line.text.is_empty()
                && !text.is_empty()
                && last.line.translation.is_none()
                && last.line.text != text
            {
                last.line.translation = Some(text);
                continue;
            }
        }
        merged.push(ParsedLrcEntry {
            line: LyricLine {
                time_secs: t,
                text,
                translation: None,
            },
            words,
            explicit_end_secs,
        });
    }

    // 若存在正经演唱歌词行，剥离首部空白占位与首尾演职员/乐队署名行，确保前奏期间干净显示「前奏」
    let has_real_sung = merged
        .iter()
        .any(|e| !e.line.text.trim().is_empty() && !is_credit(&e.line.text));
    if has_real_sung {
        while merged
            .first()
            .is_some_and(|e| e.line.text.trim().is_empty() || is_credit(&e.line.text))
        {
            merged.remove(0);
        }
        while merged
            .last()
            .is_some_and(|e| !e.line.text.trim().is_empty() && is_credit(&e.line.text))
        {
            merged.pop();
        }
    }

    // 剔除与下一句间隔不足 4.5s 的空白占位时间戳行，避免换气瞬间闪空
    let mut entries: Vec<ParsedLrcEntry> = Vec::with_capacity(merged.len());
    let mut next_sung_t: Option<f32> = None;
    for entry in merged.into_iter().rev() {
        let blank = entry.line.text.trim().is_empty();
        if blank {
            if let Some(nt) = next_sung_t {
                if nt - entry.line.time_secs < 4.5 {
                    continue;
                }
            }
        } else {
            next_sung_t = Some(entry.line.time_secs);
        }
        entries.push(entry);
    }
    entries.reverse();

    // 补全每句最后一个逐字项的持续时长（优先用显式尾时间戳，其次用下一句起始时间）
    for i in 0..entries.len() {
        let next_line_time = entries
            .get(i + 1..)
            .and_then(|rest| rest.iter().find(|n| n.line.time_secs > entries[i].line.time_secs))
            .map(|n| n.line.time_secs);
        let explicit_end = entries[i].explicit_end_secs;
        if let Some(last_word) = entries[i].words.last_mut() {
            if last_word.duration_secs <= 0.0 {
                let end = explicit_end
                    .filter(|&e| e > last_word.start_secs)
                    .or_else(|| next_line_time.filter(|&nt| nt > last_word.start_secs));
                if let Some(end) = end {
                    last_word.duration_secs = (end - last_word.start_secs).max(0.0);
                }
            }
        }
    }

    let has_any_words = entries.iter().any(|e| !e.words.is_empty());
    let mut lines = Vec::with_capacity(entries.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(entries.len())
    } else {
        Vec::new()
    };
    for entry in entries {
        lines.push(entry.line);
        if has_any_words {
            line_words.push(entry.words);
        }
    }

    let synced = !lines.is_empty() && lines.iter().any(|l| !l.text.is_empty());
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words,
        synced,
        instrumental,
        source_label: "LRC".into(),
    }
}

/// 解析纯文本无时间轴歌词（不伪造时间戳）。
pub fn parse_plain(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES {
        return LyricsDoc::default();
    }
    let mut lines = Vec::new();
    for l in raw.lines() {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        if t.len() > MAX_LINE_TEXT {
            return LyricsDoc::default();
        }
        lines.push(LyricLine {
            time_secs: 0.0,
            text: t.to_string(),
            translation: None,
        });
    }
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words: Vec::new(),
        synced: false,
        instrumental,
        source_label: "纯文本".into(),
    }
}

fn attach_translation(base: &mut LyricsDoc, trans_raw: &str) {
    let mut trans = parse_lrc(trans_raw);
    if !trans.synced {
        if let Some(ms_trans) = parse_ms_timed_lines(trans_raw) {
            trans = ms_trans;
        }
    }
    if !trans.synced || trans.lines.is_empty() {
        return;
    }
    for line in &mut base.lines {
        if line.text.trim().is_empty() || line.translation.is_some() {
            continue;
        }
        if let Some(matched) = trans
            .lines
            .iter()
            .find(|tl| (tl.time_secs - line.time_secs).abs() <= 0.35 && !tl.text.trim().is_empty())
        {
            if matched.text.trim() != line.text.trim() {
                line.translation = Some(matched.text.clone());
            }
        }
    }
}

fn is_credit(text: &str) -> bool {
    static CREDIT: OnceLock<Regex> = OnceLock::new();
    CREDIT
        .get_or_init(|| {
            const ROLE: &str = r"(?:作词|作曲|词曲|编曲|改编编曲|原曲编曲|现场编曲|联合编曲|编曲设计|词曲改编|改编词|改编曲|中文词|译词|谱曲|词|曲|演唱(?:者)?|原唱(?:者)?|主唱|伴唱|配唱(?:制作人)?|和声(?:编写|设计)?|和音(?:编写|设计)?|合音|合唱(?:团)?|总?监制|执行监制|出品(?:人|方)?|发行(?:方|公司)?|(?:音乐|联合|人声|现场)?制作(?:人|总监|统筹)?|(?:音乐|音响|舞台|视觉|艺术|乐队)总监|(?:音乐|声音|音响|舞台|视觉|封面)设计|(?:音乐|乐队|制作|项目|宣传|舞台|艺人|企划)?统筹|企划|乐队(?:队长)?|现场乐队|键盘(?:\s*[1-9一二三])?|钢琴|合成器|(?:木|电|古典|主音|节奏)?吉他(?:\s*[1-9一二三])?|吉他编写|贝斯|低音提琴|架子鼓|鼓手?|打击乐|弦乐(?:编写|监制|团)?|(?:第一|第二)?小提琴|中提琴|大提琴|铜管|管乐|萨克斯|小号|长号|长笛|单簧管|双簧管|圆号|竖琴|口琴|手风琴|古筝|琵琶|二胡|竹?笛|笛子|箫|唢呐|电脑编程|编程|(?:现场|音乐|后期)?混音(?:师|工程师)?|母带(?:工程师|后期处理|后期|处理)?|(?:人声|音频)?编辑|录音(?:师|工程师|棚|室)?|(?:现场)?调音(?:师)?|音响工程(?:师)?|监听(?:调音)?(?:师)?|修音|版权(?:方|提供)?|(?:特别)?鸣谢|文案|推广|营销|(?i:OP|SP|PGM|Program(?:ming)?|A&R|FOH|Lyrics?|Lyricist|Composer|Arranger|Producer|Mix(?:ing)?(?:\s*Engineer)?|Master(?:ing)?(?:\s*Engineer)?|Record(?:ing)?(?:\s*Engineer)?|Music\s*Director))";
            Regex::new(&format!(r"^\s*{ROLE}(?:\s*[/／&、]\s*{ROLE})*\s*[:：]")).unwrap()
        })
        .is_match(text)
}

fn parse_ms_timed_lines(raw: &str) -> Option<LyricsDoc> {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES {
        return None;
    }
    static MS_LINE: OnceLock<Regex> = OnceLock::new();
    let line_re = MS_LINE.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let mut parsed: Vec<(u32, u32, String, Vec<LyricWord>)> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        let Some(c) = line_re.captures(trimmed) else {
            continue;
        };
        let (Ok(start_ms), Ok(dur_ms)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        if start_ms > 86_400_000 {
            continue;
        }
        let rest = &trimmed[c.get(0).unwrap().end()..];
        let (body, words) = parse_ms_word_tags(rest, start_ms, dur_ms);
        if body.len() > MAX_LINE_TEXT {
            return None;
        }
        parsed.push((start_ms, start_ms.saturating_add(dur_ms), body, words));
    }
    if parsed.is_empty() {
        return None;
    }
    parsed.sort_by_key(|(s, _, _, _)| *s);
    let has_sung = parsed
        .iter()
        .any(|(_, _, t, _)| !t.trim().is_empty() && !is_credit(t));
    if !has_sung {
        return None;
    }
    while parsed
        .first()
        .is_some_and(|(_, _, t, _)| t.trim().is_empty() || is_credit(t))
    {
        parsed.remove(0);
    }
    while parsed
        .last()
        .is_some_and(|(_, _, t, _)| !t.trim().is_empty() && is_credit(t))
    {
        parsed.pop();
    }
    let has_any_words = parsed.iter().any(|(_, _, _, w)| !w.is_empty());
    let mut lines = Vec::with_capacity(parsed.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(parsed.len())
    } else {
        Vec::new()
    };
    for (i, (start_ms, end_ms, text, words)) in parsed.iter().enumerate() {
        lines.push(LyricLine {
            time_secs: *start_ms as f32 / 1000.0,
            text: text.clone(),
            translation: None,
        });
        if has_any_words {
            line_words.push(words.clone());
        }
        if end_ms > start_ms
            && parsed
                .get(i + 1)
                .is_none_or(|next| next.0.saturating_sub(*end_ms) >= 4500)
        {
            lines.push(LyricLine {
                time_secs: *end_ms as f32 / 1000.0,
                text: String::new(),
                translation: None,
            });
            if has_any_words {
                line_words.push(Vec::new());
            }
        }
    }
    let instrumental = is_instrumental_text(&lines);
    Some(LyricsDoc {
        lines,
        line_words,
        synced: true,
        instrumental,
        source_label: "LRC".into(),
    })
}

fn lyrics_from_text(raw: &str) -> LyricsDoc {
    let lyrics = parse_lrc(raw);
    let body_timed = lyrics
        .lines
        .iter()
        .any(|line| !line.text.trim().is_empty() && !is_credit(&line.text));
    if lyrics.synced && body_timed {
        return lyrics;
    }
    if let Some(ms_doc) = parse_ms_timed_lines(raw) {
        return ms_doc;
    }
    let text = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("{\"t\""))
        .map(|line| {
            let mut rest = line.trim_start();
            while rest.starts_with('[') {
                match rest.find(']') {
                    Some(end) if parse_time(&rest[1..end]).is_some() => rest = &rest[end + 1..],
                    _ => break,
                }
            }
            rest
        })
        .collect::<Vec<_>>()
        .join("\n");
    parse_plain(&text)
}

fn is_native_script(c: char) -> bool {
    matches!(
        c,
        '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{3040}'..='\u{30FF}'
    )
}

fn romanized(track: &str, lyrics: &LyricsDoc) -> bool {
    if !track.chars().any(is_native_script) {
        return false;
    }
    let (mut native, mut latin) = (0usize, 0usize);
    for line in lyrics.lines.iter().filter(|l| !is_credit(&l.text)) {
        for c in line.text.chars() {
            if is_native_script(c) {
                native += 1;
            } else if c.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    latin >= 40 && native * 20 < native + latin
}

fn sanitize_filename_component(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// 在用户指定的本地歌词目录中查找 `.lrc` 文件（纯本地操作，0 网络请求）。
pub fn find_local_lrc(local_dir: &str, title: &str, artist: &str) -> Option<LyricsDoc> {
    let dir = Path::new(local_dir.trim());
    if local_dir.trim().is_empty() || !dir.is_dir() {
        return None;
    }
    let t = sanitize_filename_component(title);
    let a = sanitize_filename_component(artist);
    if t.is_empty() {
        return None;
    }
    let mut candidates = Vec::new();
    if !a.is_empty() {
        candidates.push(dir.join(format!("{t} - {a}.lrc")));
        candidates.push(dir.join(format!("{a} - {t}.lrc")));
    }
    candidates.push(dir.join(format!("{t}.lrc")));

    for path in candidates {
        if let Some(raw) = read_text_bounded(&path, MAX_TEXT) {
            let mut doc = parse_lrc(&raw);
            if doc.synced || !doc.lines.is_empty() {
                doc.source_label = "本地 LRC".into();
                return Some(doc);
            }
            let mut plain = parse_plain(&raw);
            if !plain.lines.is_empty() {
                plain.source_label = "本地文本".into();
                return Some(plain);
            }
        }
    }
    None
}

// ==================== 后台歌词服务（严格隔离网络开关） ====================

#[derive(Clone, Debug, PartialEq)]
struct TrackProbe {
    key: String,
    title: String,
    artist: String,
    source: String,
    song_id: Option<u64>,
    duration_secs: f64,
    has_timeline: bool,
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

struct LyricsPublication {
    snapshot: Arc<LyricsSnapshot>,
    probe: Option<TrackProbe>,
    worker_config: Option<LyricsConfig>,
    generation: u64,
}

impl LyricsPublication {
    fn publish(&mut self, generation: u64, mut snapshot: LyricsSnapshot) -> bool {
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
    shared: Arc<Mutex<LyricsPublication>>,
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
                        if show_loading {
                            if !publish(generation, LyricsSnapshot {
                                track_key: track.key.clone(),
                                title: track.title.clone(),
                                artist: track.artist.clone(),
                                sync_state: SyncState::Unavailable,
                                status_message: "正在查找歌词…".into(),
                                loading: true,
                                show_translation: cfg.show_translation,
                                ..Default::default()
                            }) {
                                continue;
                            }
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

// ==================== 本地缓存与在线多源匹配 ====================

fn netease_id_cache_path(id: u64) -> PathBuf {
    pawkit_core::fs_util::config_dir()
        .join("lyrics")
        .join(format!("netease-{id}.lrc"))
}

fn read_player_native_cache(track: &TrackProbe, with_trans: bool) -> Option<LyricsDoc> {
    if track.source.eq_ignore_ascii_case("cloudmusic.exe") {
        if let Some(id) = track.song_id.filter(|id| *id > 0) {
            if let Some(doc) = read_netease_local_cache(id, with_trans) {
                return Some(doc);
            }
        }
    }
    if track.source.to_ascii_lowercase().contains("kugou") {
        if let Some(doc) = read_kugou_local_krc(&track.title, &track.artist, track.duration_secs) {
            return Some(doc);
        }
    }
    if track.source.eq_ignore_ascii_case("kwmusic.exe") {
        if let Some(doc) = read_kuwo_local_lrc(&track.title, &track.artist) {
            return Some(doc);
        }
    }
    None
}

fn read_netease_local_cache(id: u64, with_trans: bool) -> Option<LyricsDoc> {
    let local_app = std::env::var_os("LOCALAPPDATA")?;
    let path = PathBuf::from(local_app)
        .join("NetEase/CloudMusic/Cache/Lyric")
        .join(id.to_string());
    read_netease_local_cache_file(&path, with_trans)
}

fn read_netease_local_cache_file(path: &Path, with_trans: bool) -> Option<LyricsDoc> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_TEXT as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64 + 1).read_to_string(&mut raw).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
        let mut doc = parse_netease_lyric_json(&val, with_trans).ok()?;
        doc.source_label = "网易云本地缓存".into();
        return doc.synced.then_some(doc);
    }
    let mut doc = parse_lrc(trimmed);
    doc.source_label = "网易云本地缓存".into();
    (doc.synced && doc.lines.iter().any(|l| !l.text.is_empty())).then_some(doc)
}

fn parse_krc(raw: &str) -> LyricsDoc {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES / 2 {
        return LyricsDoc::default();
    }
    static LINE_TAG: OnceLock<Regex> = OnceLock::new();
    let line_tag = LINE_TAG.get_or_init(|| Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let mut timed: Vec<(u32, u32, String, Vec<LyricWord>)> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start_matches('\u{feff}');
        let Some(c) = line_tag.captures(trimmed) else {
            continue;
        };
        let (Ok(start), Ok(length)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        let Some(end) = start.checked_add(length).filter(|end| *end <= 86_400_000) else {
            continue;
        };
        let (text, words) = parse_krc_word_tags(&trimmed[c.get(0).unwrap().end()..], start);
        if text.len() > MAX_LINE_TEXT {
            return LyricsDoc::default();
        }
        timed.push((start, end, text, words));
    }
    if timed.is_empty() {
        return parse_lrc(raw);
    }
    timed.sort_by_key(|line| line.0);
    let has_any_words = timed.iter().any(|(_, _, _, w)| !w.is_empty());
    let mut lines = Vec::with_capacity(timed.len());
    let mut line_words = if has_any_words {
        Vec::with_capacity(timed.len())
    } else {
        Vec::new()
    };
    for (i, (start, end, text, words)) in timed.iter().enumerate() {
        lines.push(LyricLine {
            time_secs: *start as f32 / 1000.0,
            text: text.clone(),
            translation: None,
        });
        if has_any_words {
            line_words.push(words.clone());
        }
        if end > start && timed.get(i + 1).is_none_or(|next| next.0.saturating_sub(*end) >= 3000) {
            lines.push(LyricLine {
                time_secs: *end as f32 / 1000.0,
                text: String::new(),
                translation: None,
            });
            if has_any_words {
                line_words.push(Vec::new());
            }
        }
    }
    let synced = lines.iter().any(|l| !l.text.is_empty());
    let instrumental = is_instrumental_text(&lines);
    LyricsDoc {
        lines,
        line_words,
        synced,
        instrumental,
        source_label: "酷狗本地".into(),
    }
}

fn decode_krc_bytes(bytes: &[u8]) -> Option<String> {
    const LIMIT: usize = 2 * 1024 * 1024;
    const KEY: [u8; 16] = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e,
        0x69,
    ];
    if bytes.len() > LIMIT {
        return None;
    }
    let xor: Vec<u8> = bytes
        .strip_prefix(b"krc1")?
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    let mut raw = String::new();
    flate2::read::ZlibDecoder::new(xor.as_slice())
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut raw)
        .ok()?;
    (raw.len() <= LIMIT).then_some(raw)
}

fn read_kugou_local_krc(title: &str, artist: &str, duration: f64) -> Option<LyricsDoc> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return None;
    }
    let ini = PathBuf::from(std::env::var_os("APPDATA")?).join("KuGou8/KuGou.ini");
    let root = std::fs::File::open(ini)
        .ok()
        .and_then(|file| {
            let mut bytes = Vec::new();
            file.take(65537).read_to_end(&mut bytes).ok()?;
            if bytes.len() > 65536 {
                return None;
            }
            let text = if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
                String::from_utf16(
                    &rest
                        .chunks_exact(2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .collect::<Vec<_>>(),
                )
                .ok()?
            } else {
                String::from_utf8(bytes).ok()?
            };
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim().eq_ignore_ascii_case("LyricPath") && !v.trim().is_empty())
                    .then(|| PathBuf::from(v.trim()))
            })
        })
        .unwrap_or_else(|| {
            PathBuf::from(format!(
                "{}\\KuGou\\Lyric",
                std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
            ))
        });

    read_kugou_directory(&root, title, artist, duration)
}

fn read_kugou_directory(root: &Path, title: &str, artist: &str, duration: f64) -> Option<LyricsDoc> {
    let identity = song_identity(title, artist);
    if identity.1.is_empty() {
        return None;
    }
    static SUFFIX: OnceLock<Regex> = OnceLock::new();
    let suffix =
        SUFFIX.get_or_init(|| Regex::new(r"(?i)-[0-9a-f]{32}(?:-[0-9a-f]+){0,2}$").unwrap());
    let mut files = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.eq_ignore_ascii_case("krc") {
                return None;
            }
            let stem = suffix.replace(path.file_stem()?.to_str()?, "");
            let (singer, name) = stem.split_once(" - ")?;
            if song_identity(name, singer) != identity {
                return None;
            }
            let meta = entry.metadata().ok()?;
            (meta.is_file() && meta.len() <= 2 * 1024 * 1024)
                .then_some((meta.modified().ok(), path))
        })
        .collect::<Vec<_>>();
    files.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, path) in files {
        let mut bytes = Vec::new();
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        if file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes).is_err() {
            continue;
        }
        let Some(raw) = decode_krc_bytes(&bytes) else {
            continue;
        };
        if duration > 0.0 {
            if let Some(total) = raw
                .lines()
                .find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("[total:")?.strip_suffix(']'))
                .and_then(|s| s.trim().parse::<u32>().ok())
            {
                if total > 0 && (total as f64 / 1000.0 - duration).abs() > 2.5 {
                    continue;
                }
            }
        }
        let mut doc = parse_krc(&raw);
        if doc.synced && !romanized(title, &doc) {
            let offset_ms = raw
                .lines()
                .find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("[offset:")?.strip_suffix(']'))
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or_default();
            if offset_ms != 0 {
                let off = offset_ms as f32 / 1000.0;
                for line in &mut doc.lines {
                    line.time_secs = (line.time_secs + off).max(0.0);
                }
                for words in &mut doc.line_words {
                    for word in words {
                        word.start_secs = (word.start_secs + off).max(0.0);
                    }
                }
            }
            return Some(doc);
        }
    }
    None
}

fn read_kuwo_local_lrc(title: &str, artist: &str) -> Option<LyricsDoc> {
    let t = sanitize_filename_component(title);
    let a = sanitize_filename_component(artist);
    if t.is_empty() || a.is_empty() {
        return None;
    }
    let prog = std::env::var_os("PROGRAMDATA")?;
    let ini = PathBuf::from(prog).join("kuwodata/kwmusic2013/Conf/user/config.ini");
    let raw_ini = read_text_bounded(&ini, MAX_TEXT)?;
    let lrc_dir = raw_ini.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        (k.trim().eq_ignore_ascii_case("LrcSavePath") && !v.trim().is_empty())
            .then(|| PathBuf::from(v.trim()))
    })?;
    let path = lrc_dir.join(format!("{a}-{t}.lrc"));
    let text = read_text_bounded(&path, MAX_TEXT)?;
    let mut doc = parse_lrc(&text);
    doc.source_label = "酷我本地".into();
    doc.synced.then_some(doc)
}

fn cache_path(track: &str, artist: &str, duration: f64) -> PathBuf {
    let key = format!("{}|{}|{duration:.0}", normalized(track), normalized(artist));
    let hash = key
        .bytes()
        .fold(14695981039346656037u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211));
    pawkit_core::fs_util::config_dir()
        .join("lyrics")
        .join(format!("{hash:016x}.lrc"))
}

fn negative_path(path: &Path) -> PathBuf {
    path.with_extension("none")
}

fn read_cache(path: &Path) -> Option<LyricsDoc> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_TEXT as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64 + 1).read_to_string(&mut raw).ok()?;
    let mut doc = parse_lrc(&raw);
    doc.source_label = "本地缓存".into();
    (doc.synced && doc.lines.iter().any(|l| !l.text.is_empty())).then_some(doc)
}

fn format_lrc_timestamp(secs: f32) -> String {
    let clamped = if secs.is_finite() && secs > 0.0 {
        secs
    } else {
        0.0
    };
    let total_ms = (f64::from(clamped) * 1000.0).round() as u64;
    let mins = total_ms / 60_000;
    let rem_ms = total_ms % 60_000;
    let whole_secs = rem_ms / 1000;
    let ms = rem_ms % 1000;
    format!("{mins:02}:{whole_secs:02}.{ms:03}")
}

fn format_cached_line_body(text: &str, words: &[LyricWord]) -> String {
    if words.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let total = chars.len();
    let mut out = String::with_capacity(text.len() + words.len() * 12);
    let mut cursor = 0usize;
    let mut last_end: Option<f32> = None;
    for word in words {
        if word.char_start < cursor || word.char_end <= word.char_start || word.char_end > total {
            return text.to_string();
        }
        if word.char_start > cursor {
            for &ch in &chars[cursor..word.char_start] {
                out.push(ch);
            }
        }
        out.push('<');
        out.push_str(&format_lrc_timestamp(word.start_secs));
        out.push('>');
        for &ch in &chars[word.char_start..word.char_end] {
            out.push(ch);
        }
        cursor = word.char_end;
        last_end = (word.duration_secs.is_finite() && word.duration_secs > 0.0)
            .then_some(word.start_secs + word.duration_secs);
    }
    if cursor < total {
        for &ch in &chars[cursor..total] {
            out.push(ch);
        }
    }
    if let Some(end_secs) = last_end {
        out.push('<');
        out.push_str(&format_lrc_timestamp(end_secs));
        out.push('>');
    }
    out
}

fn enforce_cache_budget(dir: &Path, keep: &Path, max_files: usize, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;
    for entry in rd.flatten() {
        let path = entry.path();
        let is_cache_ext = matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("lrc" | "none")
        );
        if !is_cache_ext {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        total_bytes = total_bytes.saturating_add(len);
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        entries.push((mtime, len, path));
    }
    if entries.len() <= max_files && total_bytes <= max_bytes {
        return;
    }
    entries.sort_by_key(|(mtime, _, _)| *mtime);
    let mut remaining_files = entries.len();
    for (_, len, path) in entries {
        if remaining_files <= max_files && total_bytes <= max_bytes {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            remaining_files = remaining_files.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

fn write_cache(path: &Path, doc: &LyricsDoc) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let mut raw = String::new();
    for (idx, line) in doc.lines.iter().enumerate() {
        let ts = format_lrc_timestamp(line.time_secs);
        let body = format_cached_line_body(&line.text, doc.line_words_at(idx));
        raw.push_str(&format!("[{ts}]{body}\n"));
        if let Some(tr) = &line.translation {
            raw.push_str(&format!("[{ts}]{tr}\n"));
        }
    }
    let _ = pawkit_core::fs_util::atomic_write(path, raw.as_bytes());
    if let Some(parent) = path.parent() {
        enforce_cache_budget(parent, path, MAX_CACHE_FILES, MAX_CACHE_BYTES);
    }
}

fn read_negative(path: &Path) -> Option<Result<LyricsDoc, FetchError>> {
    let path = negative_path(path);
    let file = std::fs::File::open(&path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.len() > MAX_TEXT as u64
        || meta
            .modified()
            .ok()?
            .elapsed()
            .map_or(true, |age| age > NEGATIVE_TTL)
    {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64).read_to_string(&mut raw).ok()?;
    let doc = parse_plain(&raw);
    Some(if doc.lines.is_empty() {
        Err(FetchError::NotFound)
    } else {
        Ok(doc)
    })
}

fn write_negative(path: &Path, plain: Option<&LyricsDoc>) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let raw = plain
        .map(|d| {
            d.lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let neg = negative_path(path);
    let _ = pawkit_core::fs_util::atomic_write(&neg, raw.as_bytes());
    if let Some(parent) = neg.parent() {
        enforce_cache_budget(parent, &neg, MAX_CACHE_FILES, MAX_CACHE_BYTES);
    }
}

fn normalized(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn artist_set(artist: &str) -> Vec<String> {
    let mut parts: Vec<String> = artist
        .split(['/', '、', ',', '，', '&', ';', '；'])
        .map(normalized)
        .filter(|s| !s.is_empty())
        .collect();
    parts.sort();
    parts.dedup();
    parts
}

fn clean_title(track: &str) -> String {
    static NOISE_TAGS: OnceLock<Regex> = OnceLock::new();
    static TRAILING_PACKAGING: OnceLock<Regex> = OnceLock::new();
    let noise = NOISE_TAGS.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[（【]\s*(?:official(?:\s+music|\s+lyric)?\s*(?:video|audio|mv)|lyrics?|lyric\s+video|visualizer|audio|mv|explicit|clean|hi-?res|sq|hq|(?:(?:\d{4}\s+)?remaster(?:ed)?(?:\s+\d{4})?)|album\s+version|single\s+version)\s*[\)\]）】]",
        )
        .unwrap()
    });
    let packaging = TRAILING_PACKAGING
        .get_or_init(|| Regex::new(r"(?i)\s+[-–—]\s*(?:single|ep|remaster(?:ed)?(?:\s+\d{4})?)\s*$").unwrap());
    let s1 = noise.replace_all(track, "");
    let s2 = packaging.replace_all(&s1, "");
    s2.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_edition_and_live_tags(track: &str) -> String {
    static EDITION: OnceLock<Regex> = OnceLock::new();
    static TAIL_LIVE: OnceLock<Regex> = OnceLock::new();
    let edition = EDITION.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[（【]\s*(?:live[^()（）\[\]【】]*|现场[^()（）\[\]【】]*|演唱会[^()（）\[\]【】]*|影视[^()（）\[\]【】]*|电影[^()（）\[\]【】]*|电视剧[^()（）\[\]【】]*|ost|原声[^()（）\[\]【】]*|\d{4}版|新版|正式版)\s*[\)\]）】]",
        )
        .unwrap()
    });
    let tail_live = TAIL_LIVE
        .get_or_init(|| Regex::new(r"(?i)\s+[-–—]\s*(?:live(?:\s+version)?|现场版)\s*$").unwrap());
    let cleaned = clean_title(track);
    let (without_feat, _) = split_feature(&cleaned);
    let s1 = edition.replace_all(&without_feat, "");
    let s2 = tail_live.replace_all(&s1, "");
    s2.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn special_version_flags(title: &str) -> (bool, bool) {
    let low = title.to_lowercase();
    let is_inst = low.contains("伴奏")
        || low.contains("instrumental")
        || low.contains("off vocal")
        || low.contains("karaoke")
        || low.contains("无人声");
    let is_remix = low.contains("remix")
        || low.contains("dj版")
        || low.contains("(dj")
        || low.contains("（dj")
        || low.contains("bootleg")
        || low.contains("mashup")
        || low.contains("慢摇")
        || low.contains("串烧");
    (is_inst, is_remix)
}

fn split_feature(text: &str) -> (String, String) {
    static BRACKET_FEAT: OnceLock<Regex> = OnceLock::new();
    static TAIL_FEAT: OnceLock<Regex> = OnceLock::new();
    let bracket_pat = BRACKET_FEAT.get_or_init(|| {
        Regex::new(r"(?i)[\(\[（【]\s*(?:feat(?:uring)?|ft)\.?\s+([^()（）\[\]【】]+)\s*[\)\]）】]")
            .unwrap()
    });
    let tail_pat = TAIL_FEAT.get_or_init(|| {
        Regex::new(r"(?i)\b(?:feat(?:uring)?|ft)(?:\.\s*|\s+)([^()（）\[\]【】]+)[)）\]】]?\s*$")
            .unwrap()
    });

    let mut guests = Vec::new();
    let mut working = bracket_pat
        .replace_all(text, |caps: &regex::Captures<'_>| {
            guests.push(caps[1].trim().to_string());
            ""
        })
        .into_owned();
    if let Some(c) = tail_pat.captures(&working) {
        guests.push(c[1].trim().to_string());
        let start = c.get(0).unwrap().start();
        working = working[..start]
            .trim_end_matches([' ', '(', '（', '[', '【'])
            .to_string();
    }
    let clean_main = working.split_whitespace().collect::<Vec<_>>().join(" ");
    (clean_main, guests.join("/"))
}

fn song_identity(title: &str, artist: &str) -> (String, Vec<String>) {
    let cleaned = clean_title(title);
    let (title_main, guests) = split_feature(&cleaned);
    let (lead, featured) = split_feature(artist);
    let artists = if artist.trim().is_empty() {
        Vec::new()
    } else {
        artist_set(&format!("{lead}/{featured}/{guests}"))
    };
    (normalized(&title_main), artists)
}

fn same_song(title: &str, artist: &str, other_title: &str, other_artist: &str) -> bool {
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    !a.0.is_empty() && a.0 == b.0 && (a.1.is_empty() || b.1.is_empty() || a.1 == b.1)
}

/// 同一会话里前后两次歌曲信息的关系：
/// - `Some(true)`：同一首歌（规范化歌名相同，且歌手集合相同或一方为空）；
/// - `Some(false)`：同一首歌但署名有补全/收缩（如 `"雄之助"` -> `"雄之助、WaMi"`）；
/// - `None`：不同歌曲或不同版本（如 `(Live)`）。
fn song_relation(title: &str, artist: &str, other_title: &str, other_artist: &str) -> Option<bool> {
    if same_song(title, artist, other_title, other_artist) {
        return Some(true);
    }
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    if a.0.is_empty() || a.0 != b.0 {
        return None;
    }
    let within = |x: &[String], y: &[String]| x.iter().all(|s| y.contains(s));
    (within(&a.1, &b.1) || within(&b.1, &a.1)).then_some(false)
}

/// 播放器（如网易云 SMTC）有时仅上报单名主艺人，而曲库为合唱署名（如 `"雄之助"` vs `"雄之助、WaMi"`）。
/// 仅当播放侧只有一位歌手且歌名不含 `feat` 时，允许严格匹配落空后回退匹配包含该主艺人的合唱候选。
fn allow_lead_artist_duet(target_title: &str, target_artists: &[String]) -> bool {
    target_artists.len() == 1 && split_feature(&clean_title(target_title)).1.is_empty()
}

/// 匹配在线候选曲目并打分 `(匹配层级 tier, 是否非完全同名, 时长差秒数)`：
/// - 严格时长门控 `(duration * 0.025).clamp(3.5, 8.0)`，彻底拦截 30 秒试听片段与前奏相差十余秒的错版；
/// - 严格隔离伴奏版与 DJ/Remix 版；
/// - `tier 0`：歌名（保留 Live 等版本标记）与全部歌手完全一致（最高优先）；
/// - `tier 1`：歌名严格一致，播放侧仅上报单个主艺人且歌名不含 `feat` 时，回退匹配包含该主艺人的合唱候选；
/// - `tier 2..=3`：剥离 `(Live)` / `(影视原声)` 后主歌名一致，仅在已知时长且时长误差 `<= 3.5s` 时兜底启用。
fn score_lyric_candidate(
    target_title: &str,
    target_artist: &str,
    cand_title: &str,
    cand_artist: &str,
    target_duration: f64,
    cand_duration: f64,
) -> Option<(u8, bool, f64)> {
    if special_version_flags(target_title) != special_version_flags(cand_title) {
        return None;
    }
    let diff = if target_duration > 0.0 {
        if cand_duration <= 0.0 {
            return None;
        }
        let d = (cand_duration - target_duration).abs();
        let max_tol = (target_duration * 0.025).clamp(3.5, 8.0);
        if d > max_tol {
            return None;
        }
        d
    } else {
        0.0
    };

    let (target_key, target_artists) = song_identity(target_title, target_artist);
    let (cand_key, cand_artists) = song_identity(cand_title, cand_artist);
    if target_key.is_empty()
        || cand_key.is_empty()
        || target_artists.is_empty()
        || cand_artists.is_empty()
    {
        return None;
    }

    let exact_artists = cand_artists == target_artists;
    let subset_artists = !exact_artists
        && allow_lead_artist_duet(target_title, &target_artists)
        && (target_duration <= 0.0 || diff <= 4.5)
        && cand_artists.contains(&target_artists[0]);
    if !exact_artists && !subset_artists {
        return None;
    }

    let exact_raw_title = normalized(cand_title) == normalized(target_title);
    if cand_key == target_key {
        let tier = if exact_artists { 0 } else { 1 };
        return Some((tier, !exact_raw_title, diff));
    }

    if target_duration > 0.0 && diff <= 3.5 {
        let target_base = normalized(&strip_edition_and_live_tags(target_title));
        let cand_base = normalized(&strip_edition_and_live_tags(cand_title));
        if !target_base.is_empty() && target_base == cand_base {
            let tier = if exact_artists { 2 } else { 3 };
            return Some((tier, true, diff));
        }
    }
    None
}

fn search_terms(track: &str, artist: &str) -> (String, String) {
    let qt = split_feature(&clean_title(track)).0;
    let qa = split_feature(artist)
        .0
        .replace(['/', '、', ',', '，', '&', ';', '；'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (qt, qa)
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn request_json(
    url: &str,
    referer: &str,
    retry: bool,
    net_counter: &AtomicU64,
) -> Result<serde_json::Value, FetchError> {
    let agents = pawkit_core::net::build_http_agents_for_url(
        url,
        Duration::from_secs(4),
        Duration::from_secs(6),
    );
    let mut last_err = FetchError::Unavailable("网络连接失败".into());
    for agent in &agents {
        net_counter.fetch_add(1, Ordering::Relaxed);
        let mut req = agent.get(url).set(
            "User-Agent",
            concat!("Pawkit/", env!("CARGO_PKG_VERSION"), " (Windows)"),
        );
        if !referer.is_empty() {
            req = req.set("Referer", referer);
        }
        req = req.set("Accept", "application/json");
        let mut res = req.clone().call();
        if retry
            && res.as_ref().is_err_and(|e| {
                matches!(
                    e,
                    ureq::Error::Transport(_)
                        | ureq::Error::Status(408 | 500 | 502 | 503 | 504, _)
                )
            })
        {
            std::thread::sleep(Duration::from_millis(180));
            net_counter.fetch_add(1, Ordering::Relaxed);
            res = req.call();
        }
        match res {
            Ok(response) => {
                let mut text = String::new();
                response
                    .into_reader()
                    .take((2 * MAX_TEXT + 1) as u64)
                    .read_to_string(&mut text)
                    .map_err(|e| FetchError::InvalidResponse(e.to_string()))?;
                if text.len() > 2 * MAX_TEXT {
                    return Err(FetchError::InvalidResponse("歌词响应超过大小上限".into()));
                }
                match serde_json::from_str(&text) {
                    Ok(v) => return Ok(v),
                    Err(e) => {
                        last_err = FetchError::InvalidResponse(e.to_string());
                    }
                }
            }
            Err(ureq::Error::Status(404, _)) => {
                return Err(FetchError::NotFound);
            }
            Err(ureq::Error::Status(code, _)) => {
                last_err = FetchError::Unavailable(format!("服务返回 HTTP {code}"));
            }
            Err(ureq::Error::Transport(_)) => {
                last_err = FetchError::Unavailable("网络连接失败".into());
            }
        }
    }
    Err(last_err)
}

fn netease_candidates(items: &[serde_json::Value], track: &str, artist: &str, duration: f64) -> Vec<u64> {
    let mut matches: Vec<(u64, u8, bool, f64)> = Vec::new();
    for item in items {
        let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or_default();
        let Some(artists) = item
            .get("artists")
            .or_else(|| item.get("ar"))
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        let names = artists
            .iter()
            .filter_map(|a| a.get("name")?.as_str())
            .collect::<Vec<_>>()
            .join("、");
        let cand_dur = item
            .get("duration")
            .or_else(|| item.get("dt"))
            .and_then(|v| v.as_f64())
            .unwrap_or_default()
            / 1000.0;
        let Some((tier, not_exact, diff)) =
            score_lyric_candidate(track, artist, name, &names, duration, cand_dur)
        else {
            continue;
        };
        matches.push((id, tier, not_exact, diff));
    }
    if let Some(best_tier) = matches.iter().map(|m| m.1).min() {
        if best_tier == 0 {
            matches.retain(|m| m.1 == 0);
        } else {
            matches.retain(|m| m.1 <= best_tier.saturating_add(1));
        }
    }
    matches.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)));
    matches.into_iter().map(|(id, _, _, _)| id).take(3).collect()
}

fn parse_netease_lyric_json(
    res: &serde_json::Value,
    with_trans: bool,
) -> Result<LyricsDoc, FetchError> {
    if res.get("code").and_then(|v| v.as_i64()) != Some(200) {
        return Err(FetchError::Unavailable("网易云取词未成功".into()));
    }
    if res.get("pureMusic").and_then(|v| v.as_bool()) == Some(true) {
        return Ok(LyricsDoc {
            lines: Vec::new(),
            line_words: Vec::new(),
            synced: true,
            instrumental: true,
            source_label: "网易云".into(),
        });
    }
    if res.get("nolyric").and_then(|v| v.as_bool()) == Some(true)
        || res.get("uncollected").and_then(|v| v.as_bool()) == Some(true)
    {
        return Err(FetchError::NotFound);
    }
    let lrc_raw = res
        .pointer("/lrc/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let yrc_raw = res
        .pointer("/yrc/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let mut doc = if let Some(yrc) = yrc_raw {
        let yrc_doc = parse_ms_timed_lines(yrc).unwrap_or_else(|| lyrics_from_text(yrc));
        if yrc_doc.synced && yrc_doc.has_word_timings() {
            yrc_doc
        } else if let Some(lrc) = lrc_raw {
            let lrc_doc = lyrics_from_text(lrc);
            if lrc_doc.synced {
                lrc_doc
            } else if yrc_doc.synced {
                yrc_doc
            } else {
                lrc_doc
            }
        } else {
            yrc_doc
        }
    } else if let Some(lrc) = lrc_raw {
        lyrics_from_text(lrc)
    } else {
        return Err(FetchError::NotFound);
    };
    doc.source_label = "网易云".into();
    if with_trans {
        let tr = res
            .pointer("/tlyric/lyric")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                res.pointer("/ytlrc/lyric")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
            });
        if let Some(tr) = tr {
            attach_translation(&mut doc, tr);
        }
    }
    Ok(doc)
}

fn fetch_netease_song(
    base: &str,
    id: u64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let url = format!("{base}/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1&yv=-1");
    let res = request_json(&url, base, false, net_counter)?;
    parse_netease_lyric_json(&res, with_trans)
}

fn build_search_queries(track: &str, artist: &str) -> Vec<String> {
    let (qt, qa) = search_terms(track, artist);
    let mut queries = vec![format!("{qt} {qa}")];
    let stripped = strip_edition_and_live_tags(track);
    if !stripped.is_empty() && stripped != qt {
        queries.push(format!("{stripped} {qa}"));
    }
    if !qt.is_empty() && !queries.contains(&qt) {
        queries.push(qt);
    }
    queries
}

fn fetch_netease(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let mut candidates = Vec::new();
    for (i, query) in build_search_queries(track, artist).into_iter().enumerate() {
        let url = format!("{base}/api/search/get/web?s={}&type=1&limit=24", urlencode(&query));
        let res = match request_json(&url, base, false, net_counter) {
            Ok(v) => v,
            Err(e) if i == 0 => return Err(e),
            Err(_) => break,
        };
        if res.get("code").and_then(|v| v.as_i64()) != Some(200) {
            if i == 0 {
                return Err(FetchError::Unavailable("网易云搜索未成功".into()));
            }
            break;
        }
        let items = res
            .pointer("/result/songs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        candidates = netease_candidates(&items, track, artist, duration);
        if !candidates.is_empty() {
            break;
        }
    }
    let mut plain = None;
    let mut failure = FetchError::NotFound;
    for id in candidates {
        match fetch_netease_song(base, id, with_trans, net_counter) {
            Ok(doc) if doc.synced => return Ok(doc),
            Ok(doc) => {
                if plain.is_none() {
                    plain = Some(doc);
                }
            }
            Err(FetchError::NotFound) => {}
            Err(e) => failure = e,
        }
    }
    plain.ok_or(failure)
}

fn decode_html_entities_basic(raw: &str) -> String {
    raw.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#38;apos;", "'")
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn decode_base64_utf8(b64: &str) -> Option<String> {
    use base64::Engine;
    let trimmed: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn fetch_qqmusic(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    with_trans: bool,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let (qt, qa) = search_terms(track, artist);
    let query = urlencode(&format!("{qt} {qa}"));
    let res = request_json(
        &format!("{base}/soso/fcgi-bin/client_search_cp?w={query}&format=json&p=1&n=16"),
        "https://y.qq.com/",
        true,
        net_counter,
    )?;
    if res["code"].as_i64() != Some(0) {
        return Err(FetchError::Unavailable("QQ 音乐搜索未成功".into()));
    }
    let items = res
        .pointer("/data/song/list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::InvalidResponse("QQ 音乐未返回歌曲列表".into()))?;

    let normalized_items: Vec<serde_json::Value> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            serde_json::json!({
                "id": i,
                "name": decode_html_entities_basic(item["songname"].as_str().unwrap_or_default()),
                "artists": item["singer"],
                "duration": item["interval"].as_f64().unwrap_or_default() * 1000.0,
            })
        })
        .collect();
    let mids: Vec<String> = netease_candidates(&normalized_items, track, artist, duration)
        .into_iter()
        .filter_map(|i| {
            items[i as usize]["songmid"]
                .as_str()
                .filter(|mid| !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        })
        .collect();

    let mut plain = None;
    let mut failure = FetchError::NotFound;
    for mid in mids {
        // 1. 优先调用新版 `u.y.qq.com/cgi-bin/musicu.fcg` Base64 接口
        let payload = serde_json::json!({
            "comm": { "ct": 24, "cv": 0 },
            "lyric": {
                "module": "music.musichallSong.PlayLyricInfo",
                "method": "GetPlayLyricInfo",
                "param": { "songMID": mid }
            }
        });
        let musicu_url = format!(
            "https://u.y.qq.com/cgi-bin/musicu.fcg?data={}",
            urlencode(&payload.to_string())
        );
        if let Ok(mres) = request_json(&musicu_url, "https://y.qq.com/", true, net_counter) {
            if mres["code"].as_i64() == Some(0) && mres["lyric"]["code"].as_i64() == Some(0) {
                if let Some(b64_lrc) = mres.pointer("/lyric/data/lyric").and_then(|v| v.as_str()) {
                    if let Some(decoded_lrc) = decode_base64_utf8(b64_lrc) {
                        let clean = decode_html_entities_basic(&decoded_lrc);
                        if !clean.trim().is_empty() {
                            let mut doc = lyrics_from_text(&clean);
                            doc.source_label = "QQ 音乐".into();
                            if with_trans {
                                if let Some(b64_tr) =
                                    mres.pointer("/lyric/data/trans").and_then(|v| v.as_str())
                                {
                                    if let Some(tr_txt) = decode_base64_utf8(b64_tr) {
                                        attach_translation(
                                            &mut doc,
                                            &decode_html_entities_basic(&tr_txt),
                                        );
                                    }
                                }
                            }
                            if doc.synced {
                                return Ok(doc);
                            }
                            if plain.is_none() && !doc.lines.is_empty() {
                                plain = Some(doc);
                            }
                        }
                    }
                }
            }
        }

        // 2. 传统接口兜底
        let res = match request_json(
            &format!("{base}/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={mid}&format=json&nobase64=1"),
            "https://y.qq.com/",
            true,
            net_counter,
        ) {
            Ok(v) => v,
            Err(e) => {
                failure = e;
                continue;
            }
        };
        if res["code"].as_i64() != Some(0) {
            failure = FetchError::Unavailable("QQ 音乐取词未成功".into());
            continue;
        }
        if let Some(raw) = res["lyric"].as_str().filter(|r| !r.trim().is_empty()) {
            let mut doc = lyrics_from_text(&decode_html_entities_basic(raw));
            doc.source_label = "QQ 音乐".into();
            if with_trans {
                if let Some(tr) = res["trans"].as_str() {
                    attach_translation(&mut doc, &decode_html_entities_basic(tr));
                }
            }
            if doc.synced {
                return Ok(doc);
            }
            if plain.is_none() {
                plain = Some(doc);
            }
        }
    }
    plain.ok_or(failure)
}

/// 在线检索酷狗 LRC 同步歌词（严格校验歌名、歌手集合与时长）。
fn fetch_kugou_online(
    track: &str,
    artist: &str,
    duration: f64,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let identity = song_identity(track, artist);
    if identity.0.is_empty() || identity.1.is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }
    let (qt, qa) = search_terms(track, artist);
    let keyword = urlencode(&format!("{qa} - {qt}"));
    let dur_param = if duration > 0.0 {
        format!("{}", (duration * 1000.0).round() as u64)
    } else {
        String::new()
    };
    let search_url = format!(
        "https://krcs.kugou.com/search?ver=1&man=yes&client=mobi&keyword={keyword}&duration={dur_param}&hash="
    );
    let res = request_json(&search_url, "", false, net_counter)?;
    let candidates = res
        .get("candidates")
        .and_then(|v| v.as_array())
        .ok_or(FetchError::NotFound)?;

    let mut scored_cands: Vec<(usize, (u8, bool, f64))> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, cand)| {
            let song = cand.get("song").and_then(|v| v.as_str()).unwrap_or_default();
            let singer = cand.get("singer").and_then(|v| v.as_str()).unwrap_or_default();
            let cand_dur = cand
                .get("duration")
                .and_then(|v| v.as_f64())
                .unwrap_or_default()
                / 1000.0;
            score_lyric_candidate(track, artist, song, singer, duration, cand_dur)
                .map(|rank| (idx, rank))
        })
        .collect();
    if let Some(best_tier) = scored_cands.iter().map(|c| c.1 .0).min() {
        if best_tier == 0 {
            scored_cands.retain(|c| c.1 .0 == 0);
        }
    }
    scored_cands.sort_by(|a, b| a.1 .0.cmp(&b.1 .0).then(a.1 .1.cmp(&b.1 .1)).then(a.1 .2.total_cmp(&b.1 .2)));

    let mut plain = None;
    for (idx, _) in scored_cands.into_iter().take(4) {
        let cand = &candidates[idx];
        let Some(id) = cand
            .get("id")
            .and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string())))
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let Some(accesskey) = cand
            .get("accesskey")
            .and_then(|v| v.as_str())
            .filter(|k| (16..=64).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            continue;
        };
        let dl_url = format!(
            "https://lyrics.kugou.com/download?ver=1&client=pc&id={id}&accesskey={accesskey}&fmt=lrc&charset=utf8"
        );
        let Ok(dl) = request_json(&dl_url, "", false, net_counter) else {
            continue;
        };
        let Some(content_b64) = dl.get("content").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(decoded) = decode_base64_utf8(content_b64) else {
            continue;
        };
        let mut doc = lyrics_from_text(&decoded);
        doc.source_label = "酷狗音乐".into();
        if doc.synced {
            return Ok(doc);
        }
        if plain.is_none() && !doc.lines.is_empty() {
            plain = Some(doc);
        }
    }
    plain.ok_or(FetchError::NotFound)
}

fn select_lrclib_candidates<'a>(
    items: &'a [serde_json::Value],
    track: &str,
    artist: &str,
    duration: f64,
) -> Vec<(&'a serde_json::Value, u8, f64)> {
    let mut scored: Vec<(&'a serde_json::Value, u8, f64)> = items
        .iter()
        .filter_map(|it| {
            let name = it.get("trackName").and_then(|v| v.as_str()).unwrap_or_default();
            let singer = it.get("artistName").and_then(|v| v.as_str()).unwrap_or_default();
            let d = it.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            score_lyric_candidate(track, artist, name, singer, duration, d)
                .map(|(tier, _, score)| (it, tier, score))
        })
        .collect();
    if let Some(best_tier) = scored.iter().map(|c| c.1).min() {
        if best_tier == 0 {
            scored.retain(|c| c.1 == 0);
        }
    }
    scored
}

fn fetch_lrclib(
    base: &str,
    track: &str,
    artist: &str,
    duration: f64,
    net_counter: &AtomicU64,
) -> Result<LyricsDoc, FetchError> {
    let identity = song_identity(track, artist);
    if identity.0.is_empty() || identity.1.is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }
    let (qt, qa) = search_terms(track, artist);
    let url = format!(
        "{base}/api/search?track_name={}&artist_name={}",
        urlencode(&qt),
        urlencode(&qa)
    );
    let arr = request_json(&url, base, false, net_counter)?;
    let items = arr
        .as_array()
        .ok_or_else(|| FetchError::InvalidResponse("预期歌词列表".into()))?;
    let mut synced: Option<(LyricsDoc, (bool, u8, f64))> = None;
    let mut plain: Option<(LyricsDoc, (u8, f64))> = None;
    for (it, tier, score) in select_lrclib_candidates(items, track, artist, duration) {
        if it.get("instrumental").and_then(|v| v.as_bool()) == Some(true) {
            let doc = LyricsDoc {
                lines: Vec::new(),
                line_words: Vec::new(),
                synced: true,
                instrumental: true,
                source_label: "LRCLIB".into(),
            };
            let rank = (false, tier, score);
            if synced.as_ref().is_none_or(|(_, s)| rank < *s) {
                synced = Some((doc, rank));
            }
            continue;
        }
        if let Some(raw) = it.get("syncedLyrics").and_then(|v| v.as_str()) {
            let mut doc = parse_lrc(raw);
            doc.source_label = "LRCLIB".into();
            let rank = (romanized(track, &doc), tier, score);
            if !doc.lines.is_empty() && synced.as_ref().is_none_or(|(_, s)| rank < *s) {
                synced = Some((doc, rank));
            }
        }
        if let Some(raw) = it
            .get("plainLyrics")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let p_rank = (tier, score);
            if plain.as_ref().is_none_or(|(_, s)| p_rank < *s) {
                let mut doc = parse_plain(raw);
                doc.source_label = "LRCLIB".into();
                plain = Some((doc, p_rank));
            }
        }
    }
    synced
        .map(|(d, _)| d)
        .or(plain.map(|(d, _)| d))
        .ok_or(FetchError::NotFound)
}

fn fetch_online_detail_with(
    track: &str,
    artist: &str,
    duration_secs: f64,
    with_trans: bool,
    skip_netease: bool,
    net_counter: &AtomicU64,
) -> (Result<LyricsDoc, FetchError>, bool) {
    let mut plain = None;
    let mut transliterated = None;
    let mut failure = None;

    let netease = if skip_netease {
        Err(FetchError::NotFound)
    } else {
        fetch_netease("https://music.163.com", track, artist, duration_secs, with_trans, net_counter)
    };
    let qq = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d)) {
        Err(FetchError::NotFound)
    } else {
        fetch_qqmusic("https://c.y.qq.com", track, artist, duration_secs, with_trans, net_counter)
    };
    let kugou = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&qq, Ok(d) if d.synced && !romanized(track, d))
    {
        Err(FetchError::NotFound)
    } else {
        fetch_kugou_online(track, artist, duration_secs, net_counter)
    };
    let lrclib = if matches!(&netease, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&qq, Ok(d) if d.synced && !romanized(track, d))
        || matches!(&kugou, Ok(d) if d.synced && !romanized(track, d))
    {
        Err(FetchError::NotFound)
    } else {
        fetch_lrclib("https://lrclib.net", track, artist, duration_secs, net_counter)
    };

    for res in [netease, qq, kugou, lrclib] {
        let roman = res
            .as_ref()
            .is_ok_and(|d| d.synced && romanized(track, d));
        match res {
            Ok(doc) if roman => {
                if transliterated.is_none() {
                    transliterated = Some(doc);
                }
            }
            Ok(doc) if doc.synced => return (Ok(doc), failure.is_some()),
            Ok(doc) => {
                if plain.is_none() {
                    plain = Some(doc);
                }
            }
            Err(FetchError::NotFound) => {}
            Err(err) => {
                if failure.is_none() {
                    failure = Some(err);
                }
            }
        }
    }

    let failed = failure.is_some();
    if let Some(doc) = transliterated {
        return (Ok(doc), failed);
    }
    let out = match (plain, failure) {
        (Some(doc), _) => Ok(doc),
        (None, Some(err)) => Err(err),
        (None, None) => Err(FetchError::NotFound),
    };
    (out, failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pawkit_core::media::MediaPlaybackState;
    use std::time::Instant;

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
}
