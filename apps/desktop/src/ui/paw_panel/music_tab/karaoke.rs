//! 音乐胶囊歌词滚动、双层卡拉 OK 扫色与音频波形绘制原语。

use super::super::music_theme::MusicPageTheme;
use super::super::*;

pub(in crate::ui::paw_panel) fn media_with_track_title(media: Option<&MediaSnapshot>) -> Option<&MediaSnapshot> {
    media.filter(|media| !media.title.trim().is_empty())
}

pub(super) struct TimedCaption<'a> {
    pub(super) index: usize,
    pub(super) text: &'a str,
    pub(super) phase: f32,
    pub(super) position: f64,
    pub(super) offset_ms: i32,
}

pub(in crate::ui::paw_panel) fn timed_caption<'a>(lyrics: &'a LyricsSnapshot, media: &MediaSnapshot) -> Option<(&'a str, f32)> {
    active_timed_caption(lyrics, media).map(|line| (line.text, line.phase))
}

fn active_timed_caption<'a>(lyrics: &'a LyricsSnapshot, media: &MediaSnapshot) -> Option<TimedCaption<'a>> {
    let (index, position) = lyrics.active_line_timing(media, None)?;
    let doc = lyrics.doc.as_ref()?;
    let line = doc.lines.get(index)?;
    let text = line.text.trim();
    if text.is_empty() {
        return None;
    }
    let phase = doc.line_progress_at(index, position, media.duration_secs);
    Some(TimedCaption { index, text, phase, position, offset_ms: lyrics.offset_ms })
}

pub(in crate::ui::paw_panel) fn paint_music_wave(
    painter: &egui::Painter,
    rect: Rect,
    ink: Color32,
    time: f32,
    reduce_motion: bool,
) {
    let live_bands = (!reduce_motion).then(crate::shell::env_sense::live_spectrum_bands).flatten();
    let bar_step = rect.width() / 5.0;
    for (index, rest) in [0.44_f32, 0.86, 0.61, 0.93, 0.55].into_iter().enumerate() {
        let height = if reduce_motion {
            rest
        } else if let Some(bands) = live_bands {
            // 将 16 段 WASAPI FFT 对数频带聚合为 5 根直观律动条
            let slice = match index {
                0 => &bands[0..3],
                1 => &bands[3..6],
                2 => &bands[6..9],
                3 => &bands[9..12],
                _ => &bands[12..16],
            };
            let avg = slice.iter().sum::<f32>() / slice.len() as f32;
            (0.22 + avg * 0.78).clamp(0.22, 1.0)
        } else {
            let phase = index as f32 * 1.36;
            0.31 + 0.61 * (0.5 + 0.5 * (time * 5.5 + phase).sin())
        };
        let center = Pos2::new(rect.left() + (index as f32 + 0.5) * bar_step, rect.center().y);
        painter.rect_filled(
            Rect::from_center_size(center, Vec2::new(bar_step * 0.55, height * rect.height())),
            bar_step * 0.28,
            ink,
        );
    }
}

#[derive(Clone)]
struct CaptionRest {
    text: String,
    started: f64,
}

fn lyric_piece(rows: &[egui::epaint::text::Row], phase: f32) -> (usize, f32) {
    let total_chars = rows.iter().map(|row| row.glyphs.len()).sum::<usize>();
    if total_chars == 0 || rows.is_empty() {
        return (0, phase.clamp(0.0, 1.0));
    }
    let target = phase.clamp(0.0, 1.0) * total_chars as f32;
    let mut seen = 0usize;
    for (idx, row) in rows.iter().enumerate() {
        let len = row.glyphs.len();
        let next_seen = seen + len;
        if target < next_seen as f32 || idx + 1 == rows.len() {
            let local_phase = if len > 0 {
                ((target - seen as f32) / len as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            return (idx, local_phase);
        }
        seen = next_seen;
    }
    (rows.len().saturating_sub(1), 1.0)
}

fn karaoke_capsule_colors(ctx: &egui::Context, ink: Color32) -> (Color32, Color32) {
    let skin = active_desktop_skin(ctx);
    let alpha_scale = f32::from(ink.a()) / 255.0;
    let unsung = ink.gamma_multiply(0.50);
    let accent = ensure_contrast_over(skin.caramel, skin.surface, 4.5);
    let sung = accent.gamma_multiply(alpha_scale);
    (unsung, sung)
}

pub(super) fn karaoke_panel_colors(theme: MusicPageTheme, skin: &DesktopSkinPalette) -> (Color32, Color32) {
    let unsung = theme.text_secondary;
    let sung = ensure_contrast_over(theme.accent, skin.surface, 4.5);
    (unsung, sung)
}

/// 双层水平裁剪扫色绘制卡拉 OK 歌词（同时支持单行与多行换行排版）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_karaoke_galley(
    painter: &egui::Painter,
    origin: Pos2,
    base_galley: std::sync::Arc<egui::Galley>,
    base_color: Color32,
    sung_galley: std::sync::Arc<egui::Galley>,
    sung_color: Color32,
    clip_bounds: Rect,
    progress: f32,
    reduce_motion: bool,
) {
    let progress = progress.clamp(0.0, 1.0);
    if reduce_motion || progress <= 0.001 {
        paint_crisp_galley(&painter.with_clip_rect(clip_bounds), origin, base_galley, base_color);
        return;
    }
    if progress >= 0.999 {
        paint_crisp_galley(&painter.with_clip_rect(clip_bounds), origin, sung_galley, sung_color);
        return;
    }

    let total_w: f32 = sung_galley.rows.iter().map(|row| row.rect.width().max(0.0)).sum();
    if total_w <= 0.5 {
        paint_crisp_galley(&painter.with_clip_rect(clip_bounds), origin, base_galley, base_color);
        return;
    }

    paint_crisp_galley(&painter.with_clip_rect(clip_bounds), origin, base_galley, base_color);

    let ppp = painter.ctx().pixels_per_point().max(0.5);
    let snapped = Pos2::new((origin.x * ppp).round() / ppp, (origin.y * ppp).round() / ppp);
    let row_count = sung_galley.rows.len();
    let mut remaining_w = total_w * progress;

    for (idx, row) in sung_galley.rows.iter().enumerate() {
        if remaining_w <= 0.0 {
            break;
        }
        let rw = row.rect.width().max(0.0);
        let row_top = if idx == 0 {
            clip_bounds.top()
        } else {
            let prev_bottom = sung_galley.rows[idx - 1].rect.max.y;
            snapped.y + 0.5 * (prev_bottom + row.rect.min.y)
        };
        let row_bottom = if idx + 1 == row_count {
            clip_bounds.bottom()
        } else {
            let next_top = sung_galley.rows[idx + 1].rect.min.y;
            snapped.y + 0.5 * (row.rect.max.y + next_top)
        };
        let row_left = (snapped.x + row.rect.min.x).min(clip_bounds.left());
        let split_x = if remaining_w >= rw - 0.01 {
            clip_bounds.right()
        } else {
            snapped.x + row.rect.min.x + remaining_w
        };
        let swept_rect = Rect::from_min_max(Pos2::new(row_left, row_top), Pos2::new(split_x, row_bottom));
        let row_clip = clip_bounds.intersect(swept_rect);
        if row_clip.is_positive() {
            paint_crisp_galley(
                &painter.with_clip_rect(row_clip),
                origin,
                std::sync::Arc::clone(&sung_galley),
                sung_color,
            );
        }
        remaining_w -= rw;
    }
}

/// 先量真实字宽。歌词超宽按句内时间阅读各段并随进度扫色，歌名超宽从首字缓移一次。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::paw_panel) fn paint_music_caption(
    painter: &egui::Painter,
    id: Id,
    rect: Rect,
    text: &str,
    font: FontId,
    ink: Color32,
    reduce_motion: bool,
    phase: Option<f32>,
    centered: bool,
) -> bool {
    if rect.width() < 12.0 {
        return false;
    }
    let text = if text.contains(['\r', '\n']) {
        std::borrow::Cow::Owned(text.split_whitespace().collect::<Vec<_>>().join(" "))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    let ctx = painter.ctx();
    let id = id.with(ctx.viewport_id());
    let karaoke = phase.filter(|_| !reduce_motion);
    let (base_ink, sung_ink) = if karaoke.is_some() {
        karaoke_capsule_colors(ctx, ink)
    } else {
        (ink, ink)
    };
    let mut display_text = text.to_string();
    let mut sweep_phase = karaoke.map(|p| p.clamp(0.0, 1.0));
    let mut full = painter.layout_no_wrap(display_text.clone(), font.clone(), base_ink);
    let overflow = full.size().x - rect.width();
    let mut offset = 0.0;
    let mut animate = false;
    if overflow > 0.5 {
        if let Some(phase) = phase {
            let mut job = egui::text::LayoutJob::simple(text.to_string(), font.clone(), base_ink, rect.width() - 1.0);
            job.wrap.break_anywhere = true;
            let wrapped = ctx.fonts(|fonts| fonts.layout_job(job));
            let (seg_idx, seg_phase) = lyric_piece(&wrapped.rows, phase);
            if let Some(row) = wrapped.rows.get(seg_idx) {
                let segment: String = row.glyphs.iter().map(|glyph| glyph.chr).collect();
                display_text = segment.trim().to_string();
                full = painter.layout_no_wrap(display_text.clone(), font.clone(), base_ink);
                if sweep_phase.is_some() {
                    sweep_phase = Some(seg_phase);
                }
            }
        } else if reduce_motion {
            let mut job = egui::text::LayoutJob::simple(text.to_string(), font.clone(), base_ink, rect.width() - 1.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            full = ctx.fonts(|fonts| fonts.layout_job(job));
        } else {
            let now = ctx.input(|input| input.time);
            let started = ctx.data_mut(|data| {
                let state = data.get_temp_mut_or_insert_with(id, || CaptionRest {
                    text: text.to_string(), started: now,
                });
                if state.text != text.as_ref() || now < state.started {
                    state.text = text.to_string();
                    state.started = now;
                }
                state.started
            });
            let elapsed = (now - started) as f32;
            let travel = (overflow / 34.0).clamp(0.85, 5.5);
            let glide = ((elapsed - 0.85) / travel).clamp(0.0, 1.0);
            let rest_at = 0.85 + travel + 1.15;
            if elapsed >= rest_at {
                let mut job = egui::text::LayoutJob::simple(text.to_string(), font.clone(), base_ink, rect.width() - 1.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                full = ctx.fonts(|fonts| fonts.layout_job(job));
            } else {
                offset = overflow * glide;
                if elapsed < 0.85 || glide == 1.0 {
                    let remaining = if elapsed < 0.85 { 0.85 - elapsed } else { rest_at - elapsed };
                    ctx.request_repaint_after(Duration::from_secs_f32(remaining));
                } else {
                    animate = true;
                }
            }
        }
    } else {
        ctx.data_mut(|data| { data.remove::<CaptionRest>(id); });
    }
    let x = if centered && full.size().x <= rect.width() {
        rect.center().x - full.mesh_bounds.center().x
    } else {
        rect.left() - offset
    };
    let pos = Pos2::new(x, rect.center().y - full.size().y * 0.5);
    if let Some(progress) = sweep_phase {
        if progress <= 0.001 {
            paint_crisp_galley(&painter.with_clip_rect(rect), pos, full, base_ink);
        } else {
            let sung_galley = painter.layout_no_wrap(display_text, font, sung_ink);
            paint_karaoke_galley(
                painter,
                pos,
                full,
                base_ink,
                sung_galley,
                sung_ink,
                rect,
                progress,
                false,
            );
        }
        animate |= progress < 0.999;
    } else {
        paint_crisp_galley(&painter.with_clip_rect(rect), pos, full, base_ink);
    }
    animate
}

const LYRIC_ROLL_SECS: f64 = 0.20;
const LYRIC_MAX_FRAME_GAP: f64 = 0.65;
const LYRIC_SEEK_MARGIN: f64 = 0.70;

#[derive(Clone)]
pub(super) struct CapsuleLyricLine {
    pub(super) index: usize,
    pub(super) text: String,
    pub(super) phase: f32,
}

impl From<&TimedCaption<'_>> for CapsuleLyricLine {
    fn from(line: &TimedCaption<'_>) -> Self {
        Self { index: line.index, text: line.text.to_owned(), phase: line.phase }
    }
}

#[derive(Clone)]
pub(in crate::ui::paw_panel) struct CapsuleLyricRoll {
    track: String,
    pub(super) current: CapsuleLyricLine,
    pub(super) outgoing: Option<CapsuleLyricLine>,
    pub(super) started: f64,
    last_frame: f64,
    last_position: f64,
    offset_ms: i32,
}

impl CapsuleLyricRoll {
    pub(super) fn new(track: &str, line: &TimedCaption<'_>, now: f64) -> Self {
        Self {
            track: track.to_owned(), current: line.into(), outgoing: None,
            started: now, last_frame: now, last_position: line.position,
            offset_ms: line.offset_ms,
        }
    }

    pub(super) fn observe(&mut self, track: &str, line: &TimedCaption<'_>, now: f64) {
        let elapsed = now - self.last_frame;
        let timeline_delta = line.position - self.last_position;
        if track != self.track
            || line.offset_ms != self.offset_ms
            || !(0.0..=LYRIC_MAX_FRAME_GAP).contains(&elapsed)
            || (timeline_delta - elapsed).abs() > LYRIC_SEEK_MARGIN
        {
            *self = Self::new(track, line, now);
            return;
        }
        self.last_frame = now;
        self.last_position = line.position;
        if now - self.started >= LYRIC_ROLL_SECS {
            self.outgoing = None;
        }

        if line.index != self.current.index {
            // Seeking and rapid updates show the latest line immediately instead of queueing old ones.
            let sequential = self.current.index.checked_add(1) == Some(line.index);
            let previous = std::mem::replace(&mut self.current, line.into());
            self.outgoing = (sequential && self.outgoing.is_none()).then_some(previous);
            self.started = now;
        } else if line.text != self.current.text {
            self.current = line.into();
            self.outgoing = None;
        } else {
            self.current.phase = line.phase;
        }
    }
}

/// Compact lyrics keep the same text window throughout the bottom-to-top handoff.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::paw_panel) fn paint_capsule_caption(
    painter: &egui::Painter,
    id: Id,
    rect: Rect,
    media: &MediaSnapshot,
    lyrics: Option<&LyricsSnapshot>,
    settings: &Settings,
    font: FontId,
    ink: Color32,
) -> bool {
    if rect.width() < 12.0 || !rect.is_positive() {
        return false;
    }
    let ctx = painter.ctx();
    let state_id = id.with(ctx.viewport_id());
    let reduce_motion = settings.paw_reduce_motion;
    let timed = lyrics.filter(|_| settings.lyrics_enabled).and_then(|snapshot| {
        active_timed_caption(snapshot, media).map(|line| (snapshot.track_key.as_str(), line))
    });
    let Some((track, line)) = timed else {
        ctx.data_mut(|data| { data.remove::<CapsuleLyricRoll>(state_id); });
        let fallback = if settings.paw_music_bar_mode == PawMusicBarMode::SingleLineLyric {
            "♪"
        } else {
            media.title.as_str()
        };
        return paint_music_caption(painter, id, rect, fallback, font, ink, reduce_motion, None, true);
    };
    if reduce_motion {
        ctx.data_mut(|data| { data.remove::<CapsuleLyricRoll>(state_id); });
        return paint_music_caption(painter, id, rect, line.text, font, ink, true, Some(line.phase), true);
    }

    let now = ctx.input(|input| input.time);
    let rolling = ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_insert_with(state_id, || CapsuleLyricRoll::new(track, &line, now));
        state.observe(track, &line, now);
        state.outgoing.as_ref().map(|old| (old.clone(), (now - state.started) / LYRIC_ROLL_SECS))
    });
    if let Some((old, progress)) = rolling {
        let progress = crate::ui::motion::ease_in_out_cubic(progress as f32);
        let clipped = painter.with_clip_rect(rect);
        let travel = rect.height();
        paint_music_caption(
            &clipped, id.with("outgoing"), rect.translate(Vec2::new(0.0, -travel * progress)),
            &old.text, font.clone(), ink, false, Some(old.phase), true,
        );
        paint_music_caption(
            &clipped, id, rect.translate(Vec2::new(0.0, travel * (1.0 - progress))),
            line.text, font, ink, false, Some(line.phase), true,
        );
        true
    } else {
        paint_music_caption(painter, id, rect, line.text, font, ink, false, Some(line.phase), true)
            && media.playing
    }
}
