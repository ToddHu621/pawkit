//! 音乐控制、封面与歌词页。

use super::music_theme::{MusicEmptyTheme, MusicPageTheme, music_empty_theme, music_page_theme};
use super::*;
use crate::ui::island_paint::{self, PageDomainColors};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

pub(super) fn media_with_track_title(media: Option<&MediaSnapshot>) -> Option<&MediaSnapshot> {
    media.filter(|media| !media.title.trim().is_empty())
}

struct TimedCaption<'a> {
    index: usize,
    text: &'a str,
    phase: f32,
    position: f64,
    offset_ms: i32,
}

pub(super) fn timed_caption<'a>(lyrics: &'a LyricsSnapshot, media: &MediaSnapshot) -> Option<(&'a str, f32)> {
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

pub(super) fn paint_music_wave(
    painter: &egui::Painter,
    rect: Rect,
    ink: Color32,
    time: f32,
    reduce_motion: bool,
) {
    let bar_step = rect.width() / 5.0;
    for (index, rest) in [0.44_f32, 0.86, 0.61, 0.93, 0.55].into_iter().enumerate() {
        let height = if reduce_motion { rest } else {
            let phase = index as f32 * 1.36;
            0.31 + 0.61 * (0.5 + 0.5 * (time * 5.5 + phase).sin())
        };
        let center = Pos2::new(rect.left() + (index as f32 + 0.5) * bar_step, rect.center().y);
        painter.rect_filled(
            Rect::from_center_size(center, Vec2::new(bar_step * 0.55, height * rect.height())),
            bar_step * 0.28, ink,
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

fn karaoke_panel_colors(theme: MusicPageTheme, skin: &DesktopSkinPalette) -> (Color32, Color32) {
    let unsung = theme.text_secondary;
    let sung = ensure_contrast_over(theme.accent, skin.surface, 4.5);
    (unsung, sung)
}

/// 双层水平裁剪扫色绘制卡拉 OK 歌词（同时支持单行与多行换行排版）。
#[allow(clippy::too_many_arguments)]
fn paint_karaoke_galley(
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
pub(super) fn paint_music_caption(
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
struct CapsuleLyricLine {
    index: usize,
    text: String,
    phase: f32,
}

impl From<&TimedCaption<'_>> for CapsuleLyricLine {
    fn from(line: &TimedCaption<'_>) -> Self {
        Self { index: line.index, text: line.text.to_owned(), phase: line.phase }
    }
}

#[derive(Clone)]
struct CapsuleLyricRoll {
    track: String,
    current: CapsuleLyricLine,
    outgoing: Option<CapsuleLyricLine>,
    started: f64,
    last_frame: f64,
    last_position: f64,
    offset_ms: i32,
}

impl CapsuleLyricRoll {
    fn new(track: &str, line: &TimedCaption<'_>, now: f64) -> Self {
        Self {
            track: track.to_owned(), current: line.into(), outgoing: None,
            started: now, last_frame: now, last_position: line.position,
            offset_ms: line.offset_ms,
        }
    }

    fn observe(&mut self, track: &str, line: &TimedCaption<'_>, now: f64) {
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
pub(super) fn paint_capsule_caption(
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

impl PawPanelState {
    pub(super) fn render_tab_music(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        body: &PawPanelBodyData<'_>,
        _style: &PawCushionStyle,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ctx);
        let preset = body.settings.desktop_skin;
        let Some(media) = media_with_track_title(body.media) else {
            self.render_music_idle(ui, body, s, music_empty_theme(preset, skin));
            return;
        };
        let theme = music_page_theme(preset, skin);
        let dom = island_paint::page_domain_colors(PawTab::Music, &skin);

        let cover_tex = self.ensure_cover_texture(ctx, Some(media));
        let now_inst = Instant::now();
        let track_key = media.track_key();
        let position = media.current_position_secs();
        let pointer_down = ctx.input(|input| input.pointer.primary_down());
        if self.music_seek_preview.as_ref().is_some_and(|(key, target, until)| {
            !media.can_seek
                || key != &track_key
                || now_inst >= *until
                || (!pointer_down && position.is_some_and(|pos| (pos - target).abs() <= 0.75))
        }) {
            self.music_seek_preview = None;
        }
        if self
            .music_volume_quiet_until
            .is_some_and(|until| now_inst < until)
        {
            if self.music_volume_ui.is_none() {
                self.music_volume_ui = media.volume;
            }
        } else {
            self.music_volume_quiet_until = None;
            self.music_volume_ui = media.volume;
        }
        let eff_vol = self.music_volume_ui.or(media.volume);
        let mut pending_media_cmd: Option<MediaTransport> = None;
        let reduce_motion = body.settings.paw_reduce_motion;
        let lyrics_open = body.settings.lyrics_enabled && self.is_music_lyrics_expanded();

        let mut cov_dragging = false;
        let mut lyrics_drawer_rect: Option<Rect> = None;
        let mut timeline_row_rect: Option<Rect> = None;
        let card_scope = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = if lyrics_open { 3.0 * s } else { 3.5 * s };

            // 封面与曲目详情共享同一行。
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 15.0 * s;
                let cov_sz = 66.0 * s;
                let (cov_r, cov_resp) =
                    ui.allocate_exact_size(Vec2::splat(cov_sz), Sense::click_and_drag());
                cov_dragging = cov_resp.dragged();
                if cov_resp.dragged() {
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if cov_resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::Grab);
                }
                let cov_rad = CornerRadius::same((10.0 * s).round() as u8);
                if let Some(tex) = &cover_tex {
                    paint_music_cover_frame(ui.painter(), cov_r, cov_rad, theme, s);
                    let art_rect = cov_r.shrink(2.0 * s);
                    let art_radius = CornerRadius::same((8.0 * s).round() as u8);
                    let [tw, th] = tex.size();
                    let (uw, vh) = if tw > th && tw > 0 {
                        (th as f32 / tw as f32, 1.0)
                    } else if th > tw && th > 0 {
                        (1.0, tw as f32 / th as f32)
                    } else {
                        (1.0, 1.0)
                    };
                    let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), Vec2::new(uw, vh));
                    ui.painter().add(
                        egui::epaint::RectShape::filled(art_rect, art_radius, Color32::WHITE)
                            .with_texture(tex.id(), uv),
                    );
                } else {
                    ui.painter().rect_filled(cov_r, cov_rad, theme.lyric_bg);
                    island_paint::paint_music_note_icon(
                        ui.painter(),
                        cov_r.center(),
                        cov_sz * 0.40,
                        theme.text_secondary,
                    );
                }

                if cov_resp.drag_started() {
                    self.music_gesture_origin = cov_resp.interact_pointer_pos();
                    self.music_gesture_axis = None;
                    self.music_gesture_vol_start = eff_vol.map(|(v, _)| v).unwrap_or(60);
                    self.music_gesture_hud = None;
                    self.music_gesture_trail.clear();
                    if let Some(p0) = self.music_gesture_origin {
                        self.music_gesture_trail.push(p0);
                    }
                }

                let info_w = ui.available_width().max(1.0);
                let src_label = friendly_media_source(&media.source);
                ui.allocate_ui_with_layout(
                    Vec2::new(info_w, cov_sz),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(info_w);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        let (title_rect, _) =
                            ui.allocate_exact_size(Vec2::new(info_w, 18.0 * s), Sense::hover());
                        out.animating |= paint_music_caption(
                            ui.painter(),
                            Id::new("peeko_music_page_title"),
                            title_rect,
                            media.title.trim(),
                            tfont(Surface::Panel, TypeRole::Title2, s),
                            theme.text_primary,
                            reduce_motion,
                            None,
                            false,
                        );

                        let artist = format_clean_artist_line(&media.artist);
                        let artist_line = match (artist.is_empty(), src_label.is_empty()) {
                            (true, _) => src_label,
                            (false, true) => artist,
                            (false, false) => format!("{artist} · {src_label}"),
                        };
                        if !artist_line.is_empty() {
                            paint_single_line_text(
                                ui,
                                &artist_line,
                                TypeRole::Callout,
                                Weight::Regular,
                                theme.text_secondary,
                                13.0 * s,
                            );
                        }

                        if body.settings.lyrics_enabled && !lyrics_open {
                            self.render_inline_hero_lyric(ui, body, media, &skin, out, theme);
                        }

                        timeline_row_rect = Some(self.render_inline_timeline_row(
                            ui,
                            media,
                            position,
                            &track_key,
                            now_inst,
                            &mut pending_media_cmd,
                            s,
                            theme,
                            &skin,
                        ));
                    },
                );
            });

            // 展开歌词视图：三行上下文及可用的译文。
            if lyrics_open {
                let lyr_scope = ui.scope(|ui| {
                    let spacer = Vec2::new(ui.available_width(), 1.0);
                    ui.allocate_space(spacer);
                    self.render_lyrics_section(ui, body, media, &skin, out, theme);
                    ui.allocate_space(spacer);
                });
                lyrics_drawer_rect = Some(lyr_scope.response.rect);
            }

            // 底部播控行：歌词、播放控制和音量。
            let row_w = ui.available_width();
            let row_h = 32.0 * s;
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());

            let left_used = if body.settings.lyrics_enabled {
                let lyric_r = Rect::from_min_size(row_rect.min, Vec2::new(61.0 * s, row_h));
                let mut lyric_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(lyric_r)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                if music_lyric_toggle_btn(&mut lyric_ui, lyrics_open, s, theme).clicked() {
                    self.set_music_lyrics_expanded(!lyrics_open);
                }
                lyric_r.right()
            } else {
                row_rect.left()
            };

            let mut volume_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            let vol_resp =
                music_volume_button(&mut volume_ui, eff_vol, self.music_volume_open, s, &skin);
            let volume_left = vol_resp.rect.left();
            if vol_resp.clicked() {
                self.music_volume_open = !self.music_volume_open;
                self.current_panel_size_pt = None;
                self.measured_tab_panel_h = None;
            }
            if vol_resp.hovered() {
                super::mark_panel_wheel_owned(ui.ctx());
                let wheel = ui.input(|i| i.raw_scroll_delta.y);
                if wheel.abs() > 0.5 {
                    let cur = eff_vol.map(|(v, _)| v).unwrap_or(50) as i32;
                    let step = if wheel > 0.0 { 4 } else { -4 };
                    let next = (cur + step).clamp(0, 100) as u32;
                    self.music_volume_ui = Some((next, next == 0));
                    self.music_volume_quiet_until =
                        Some(now_inst + Duration::from_millis(900));
                    pending_media_cmd = Some(MediaTransport::SetVolume(next));
                }
            }

            let (center_r, gap_mid) = transport_cluster_layout(row_rect, left_used, volume_left, s);

            let pause_t = ctx.animate_bool_with_time(
                Id::new("peeko_music_play_morph"),
                media.playing,
                if reduce_motion { 0.0 } else { 0.14 },
            );
            if !reduce_motion && (pause_t - f32::from(media.playing)).abs() > 0.005 {
                out.animating = true;
            }

            let mut center_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(center_r)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            center_ui.spacing_mut().item_spacing.x = gap_mid;
            if paint_skip_btn(&mut center_ui, -1.0, s, "上一首", &skin).clicked() {
                pending_media_cmd = Some(MediaTransport::Prev);
            }
            if paint_play_morph_btn(
                &mut center_ui,
                pause_t,
                s,
                if media.playing { "暂停" } else { "播放" },
                theme,
            )
            .clicked()
            {
                pending_media_cmd = Some(MediaTransport::Toggle);
            }
            if paint_skip_btn(&mut center_ui, 1.0, s, "下一首", &skin).clicked() {
                pending_media_cmd = Some(MediaTransport::Next);
            }

            // 可选内联音量控制条（点击音量按钮后平滑展开）
            if self.music_volume_open {
                ui.add_space(1.5 * s);
                let (strip_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0 * s), Sense::hover());
                let mut strip_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(strip_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                strip_ui.spacing_mut().item_spacing.x = 6.5 * s;
                let (cur_pct, cur_muted) = eff_vol.unwrap_or((60, false));
                let mute_lbl = if cur_muted { "取消静音" } else { "静音" };
                if music_flat_pill(&mut strip_ui, mute_lbl, cur_muted, &dom, &skin, s).clicked() {
                    let next_muted = !cur_muted;
                    self.music_volume_ui = Some((cur_pct, next_muted));
                    self.music_volume_quiet_until =
                        Some(now_inst + Duration::from_millis(900));
                    pending_media_cmd = Some(MediaTransport::SetMute(next_muted));
                }

                let pct_font = tfont(Surface::Panel, TypeRole::Caption, s);
                let sample_pct_w = strip_ui
                    .painter()
                    .layout_no_wrap("100%".to_owned(), pct_font.clone(), skin.text_primary)
                    .size()
                    .x
                    + 2.0 * s;
                let slider_w = (strip_ui.available_width() - sample_pct_w - 6.5 * s).max(24.0 * s);
                let (hit_r, slider_resp) = strip_ui.allocate_exact_size(
                    Vec2::new(slider_w, 18.0 * s),
                    Sense::click_and_drag(),
                );
                let track_r =
                    Rect::from_center_size(hit_r.center(), Vec2::new(hit_r.width(), 4.2 * s));
                if slider_resp.dragged() {
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if slider_resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                let mut target_pct = cur_pct;
                if (slider_resp.dragged() || slider_resp.clicked() || slider_resp.drag_stopped())
                    && track_r.width() > 1.0
                {
                    if let Some(px) = slider_resp
                        .interact_pointer_pos()
                        .map(|p| p.x)
                        .or_else(|| strip_ui.input(|i| i.pointer.latest_pos().map(|p| p.x)))
                    {
                        let ratio = ((px - track_r.min.x) / track_r.width()).clamp(0.0, 1.0);
                        target_pct = (ratio * 100.0).round() as u32;
                        let prev_ui = self.music_volume_ui;
                        self.music_volume_ui = Some((target_pct, target_pct == 0));
                        self.music_volume_quiet_until =
                            Some(now_inst + Duration::from_millis(900));
                        if prev_ui != Some((target_pct, target_pct == 0))
                            || slider_resp.clicked()
                            || slider_resp.drag_stopped()
                        {
                            pending_media_cmd = Some(MediaTransport::SetVolume(target_pct));
                        }
                    }
                }

                let fill_frac = if cur_muted && target_pct == cur_pct {
                    0.0
                } else {
                    (target_pct as f32 / 100.0).clamp(0.0, 1.0)
                };
                strip_ui
                    .painter()
                    .rect_filled(track_r, 2.1 * s, dom.ring_track);
                let fill_x = track_r.min.x + track_r.width() * fill_frac;
                let vol_fill_r = Rect::from_min_max(track_r.min, Pos2::new(fill_x, track_r.max.y));
                if vol_fill_r.width() > 0.0 {
                    strip_ui
                        .painter()
                        .rect_filled(vol_fill_r, 2.1 * s, skin.text_primary);
                }
                let thumb_r = 4.2 * s;
                let thumb_x = fill_x.clamp(track_r.left() + thumb_r, track_r.right() - thumb_r);
                strip_ui.painter().circle_filled(
                    Pos2::new(thumb_x, track_r.center().y),
                    thumb_r,
                    skin.text_primary,
                );

                let pct_text = if eff_vol.is_some() {
                    format!("{target_pct}%")
                } else {
                    "--%".to_owned()
                };
                let pct_galley =
                    strip_ui
                        .painter()
                        .layout_no_wrap(pct_text, pct_font, skin.text_primary);
                let (pct_rect, _) = strip_ui.allocate_exact_size(
                    Vec2::new(sample_pct_w, 18.0 * s),
                    Sense::hover(),
                );
                paint_crisp_galley(
                    strip_ui.painter(),
                    Pos2::new(
                        pct_rect.right() - pct_galley.size().x,
                        pct_rect.center().y - pct_galley.size().y * 0.5,
                    ),
                    pct_galley,
                    skin.text_primary,
                );
            }

            if let Some(mc) = pending_media_cmd {
                out.commands.push(StageCommand::MediaControl(mc));
            }
        });

        let card_rect = card_scope.response.rect;
        let using_ctrl = ctx.is_using_pointer() || ctx.dragged_id().is_some();
        if self.music_gesture_origin.is_none() && !using_ctrl {
            if let Some(p0) = ctx.input(|i| {
                i.pointer
                    .primary_pressed()
                    .then(|| i.pointer.press_origin())
                    .flatten()
            }) {
                if card_rect.contains(p0)
                    && !lyrics_drawer_rect.is_some_and(|r| r.contains(p0))
                    && !timeline_row_rect.is_some_and(|r| r.contains(p0))
                {
                    self.music_gesture_origin = Some(p0);
                    self.music_gesture_axis = None;
                    self.music_gesture_vol_start = eff_vol.map(|(v, _)| v).unwrap_or(60);
                    self.music_gesture_hud = None;
                    self.music_gesture_trail.clear();
                    self.music_gesture_trail.push(p0);
                }
            }
        } else if using_ctrl && !cov_dragging {
            self.music_gesture_origin = None;
            self.music_gesture_axis = None;
            self.music_gesture_hud = None;
            self.music_gesture_trail.clear();
        }
        if let Some(origin) = self.music_gesture_origin {
            let down = ctx.input(|i| i.pointer.primary_down());
            let cur_opt = ctx.input(|i| i.pointer.latest_pos());
            if down {
                if let Some(cur) = cur_opt {
                    if self
                        .music_gesture_trail
                        .last()
                        .is_none_or(|prev| prev.distance(cur) >= 2.0)
                    {
                        self.music_gesture_trail.push(cur);
                    }
                    let dx = cur.x - origin.x;
                    let dy = cur.y - origin.y;
                    if self.music_gesture_axis.is_none() {
                        if dy.abs() >= 12.0 * s && dy.abs() > dx.abs() * 1.15 {
                            self.music_gesture_axis = Some(MusicDragAxis::Vertical);
                        } else if dx.abs() >= 18.0 * s && dx.abs() >= dy.abs() * 1.15 {
                            self.music_gesture_axis = Some(MusicDragAxis::Horizontal);
                        }
                    }
                    match self.music_gesture_axis {
                        Some(MusicDragAxis::Vertical) => {
                            let delta_pct = (-dy / (1.35 * s)).round() as i32;
                            let next_vol =
                                (self.music_gesture_vol_start as i32 + delta_pct).clamp(0, 100)
                                    as u32;
                            let prev_ui = self.music_volume_ui;
                            self.music_volume_ui = Some((next_vol, next_vol == 0));
                            self.music_volume_quiet_until =
                                Some(now_inst + Duration::from_millis(900));
                            if prev_ui != Some((next_vol, next_vol == 0)) {
                                out.commands
                                    .push(StageCommand::MediaControl(MediaTransport::SetVolume(next_vol)));
                            }
                            self.music_gesture_hud = Some(format!("音量 {next_vol}%"));
                        }
                        Some(MusicDragAxis::Horizontal) => {
                            if dx >= 24.0 * s {
                                self.music_gesture_hud = Some("下一首 ›".to_string());
                            } else if dx <= -24.0 * s {
                                self.music_gesture_hud = Some("‹ 上一首".to_string());
                            } else {
                                self.music_gesture_hud = None;
                            }
                        }
                        None => {}
                    }
                }
            } else {
                if self.music_gesture_axis == Some(MusicDragAxis::Horizontal) {
                    if let Some(cur) = cur_opt {
                        let dx = cur.x - origin.x;
                        if dx >= 24.0 * s {
                            out.commands
                                .push(StageCommand::MediaControl(MediaTransport::Next));
                        } else if dx <= -24.0 * s {
                            out.commands
                                .push(StageCommand::MediaControl(MediaTransport::Prev));
                        }
                    }
                }
                self.music_gesture_origin = None;
                self.music_gesture_axis = None;
                self.music_gesture_hud = None;
                self.music_gesture_trail.clear();
            }
        }
        if self.music_gesture_trail.len() >= 2 {
            ui.painter().add(egui::Shape::line(
                self.music_gesture_trail.clone(),
                Stroke::new(2.2 * s, skin.text_secondary.gamma_multiply(0.76)),
            ));
            ui.painter().circle_filled(
                self.music_gesture_trail[0],
                3.2 * s,
                skin.text_secondary.gamma_multiply(0.82),
            );
        }
        if let Some(hud) = &self.music_gesture_hud {
            let hud_r = Rect::from_center_size(
                card_rect.center(),
                Vec2::new(106.0 * s, 26.0 * s),
            );
            paint_liquid_glass_shell(ui.painter(), hud_r, 13.0 * s, &skin, s, 1.0);
            let hud_fg = skin.text_primary;
            let g = ui.painter().layout_no_wrap(
                hud.clone(),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                hud_fg,
            );
            paint_crisp_galley(ui.painter(), hud_r.center() - g.size() * 0.5, g, hud_fg);
        }
    }

    /// 无曲目时沿用播放态双栏骨架：左侧黑胶封套、右侧信息区留白 + 歌词槽「暂无音乐」+ 淡显进度轨，底部淡显播控行。
    fn render_music_idle(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        s: f32,
        theme: MusicEmptyTheme,
    ) {
        self.music_gesture_origin = None;
        self.music_gesture_axis = None;
        self.music_gesture_hud = None;
        self.music_gesture_trail.clear();

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.5 * s;

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 15.0 * s;
                let cov_sz = 66.0 * s;
                let (cov_r, cov_resp) =
                    ui.allocate_exact_size(Vec2::splat(cov_sz), Sense::hover());
                cov_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Image, ui.is_enabled(), "暂无音乐")
                });
                if ui.is_rect_visible(cov_r) {
                    super::music_empty::paint_cover_in_rect(ui.painter(), cov_r, s, theme);
                }

                let info_w = ui.available_width().max(1.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(info_w, cov_sz),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(info_w);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        // 右侧顶部留白与放大后的「暂无音乐」共享 45*s 区块，垂直对齐左侧黑胶封套视觉中线。
                        let (empty_title_rect, _) =
                            ui.allocate_exact_size(Vec2::new(info_w, 45.0 * s), Sense::hover());
                        let mut job = egui::text::LayoutJob::simple(
                            "暂无音乐".to_owned(),
                            tfont_w(Surface::Panel, TypeRole::Title1, Weight::Medium, s),
                            theme.lyric_text,
                            (info_w - 1.0).max(1.0),
                        );
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        let galley = ui.ctx().fonts(|f| f.layout_job(job));
                        let text_cy = empty_title_rect.top() + 33.5 * s;
                        let clip_rect = Rect::from_min_max(
                            empty_title_rect.min,
                            Pos2::new(
                                empty_title_rect.right(),
                                empty_title_rect.bottom() + 4.0 * s,
                            ),
                        );
                        paint_crisp_galley(
                            &ui.painter().with_clip_rect(clip_rect),
                            Pos2::new(
                                empty_title_rect.left(),
                                text_cy - galley.mesh_bounds.center().y,
                            ),
                            galley,
                            theme.lyric_text,
                        );

                        // 淡显空进度轨，维持与播放态一致的纵向节律。
                        let hit_h = (20.0 * s).max(20.0);
                        let (row_rect, _) = ui
                            .allocate_exact_size(Vec2::new(info_w, hit_h + 6.0 * s), Sense::hover());
                        let track_h = (3.15 * s).max(2.5);
                        let track_r = Rect::from_center_size(
                            Pos2::new(row_rect.center().x, row_rect.top() + hit_h * 0.5),
                            Vec2::new(row_rect.width(), track_h),
                        );
                        ui.painter().rect_filled(track_r, track_h * 0.5, theme.track);
                    },
                );
            });

            // 底部淡显播控行：与播放态同位对齐，无曲目时非交互。
            let row_w = ui.available_width();
            let row_h = 32.0 * s;
            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());

            let left_used = if body.settings.lyrics_enabled {
                let lyric_r = Rect::from_min_size(row_rect.min, Vec2::new(61.0 * s, row_h));
                let mut lyric_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(lyric_r)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                music_lyric_toggle_btn_dimmed(&mut lyric_ui, s, theme);
                lyric_r.right()
            } else {
                row_rect.left()
            };

            let mut volume_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            let vol_rect = music_volume_button_dimmed(&mut volume_ui, s, theme.control_ink);
            let volume_left = vol_rect.left();

            let (center_r, gap_mid) = transport_cluster_layout(row_rect, left_used, volume_left, s);
            let mut center_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(center_r)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            center_ui.spacing_mut().item_spacing.x = gap_mid;
            paint_idle_skip_btn(&mut center_ui, -1.0, s, "上一首", theme.control_ink);
            paint_idle_play_btn(&mut center_ui, s, theme);
            paint_idle_skip_btn(&mut center_ui, 1.0, s, "下一首", theme.control_ink);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inline_timeline_row(
        &mut self,
        ui: &mut egui::Ui,
        media: &MediaSnapshot,
        position: Option<f64>,
        track_key: &str,
        now_inst: Instant,
        pending_media_cmd: &mut Option<MediaTransport>,
        s: f32,
        theme: MusicPageTheme,
        skin: &DesktopSkinPalette,
    ) -> Rect {
        let row_w = ui.available_width();
        let hit_h = (20.0 * s).max(20.0);
        let (row_rect, row_resp) =
            ui.allocate_exact_size(Vec2::new(row_w, hit_h + 8.0 * s), Sense::hover());

        let has_valid_timeline =
            media.has_timeline && media.duration_secs.is_finite() && media.duration_secs > 0.05;
        let can_seek = has_valid_timeline && media.can_seek;
        let dur = media.duration_secs.max(0.01);
        let base_pos = position.unwrap_or(0.0).clamp(0.0, dur);
        let display_pos = if can_seek {
            self.music_seek_preview
                .as_ref()
                .map(|(_, s_pos, _)| *s_pos)
                .unwrap_or(base_pos)
                .clamp(0.0, dur)
        } else {
            base_pos
        };

        let time_font = tfont(Surface::Panel, TypeRole::Footnote, s);
        let hit_r = Rect::from_min_size(row_rect.min, Vec2::new(row_rect.width(), hit_h));
        let time_y = row_rect.bottom() - 5.5 * s;

        let track_h = (3.15 * s).max(2.5);
        let track_r = Rect::from_center_size(hit_r.center(), Vec2::new(hit_r.width(), track_h));

        let mut chosen_secs: Option<f64> = None;
        let mut commit_seek = false;
        if can_seek {
            let bar_resp = ui.interact(
                hit_r,
                ui.make_persistent_id("peeko_music_inline_timeline"),
                Sense::drag(),
            );
            let primary_started = bar_resp.drag_started_by(egui::PointerButton::Primary);
            let primary_dragged = bar_resp.dragged_by(egui::PointerButton::Primary);
            let primary_stopped = bar_resp.drag_stopped_by(egui::PointerButton::Primary);
            let same_frame_tap = !primary_started
                && !primary_dragged
                && !primary_stopped
                && bar_resp.contains_pointer()
                && ui.input(|i| i.pointer.primary_pressed() && i.pointer.primary_released());
            if primary_started || primary_dragged {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if bar_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if (primary_started || primary_dragged || primary_stopped || same_frame_tap)
                && track_r.width() > 1.0
            {
                if let Some(px) = bar_resp
                    .interact_pointer_pos()
                    .map(|p| p.x)
                    .or_else(|| ui.input(|i| i.pointer.latest_pos().map(|p| p.x)))
                {
                    let t = ((px - track_r.min.x) / track_r.width()).clamp(0.0, 1.0);
                    chosen_secs = Some(f64::from(t) * dur);
                    commit_seek = primary_stopped || same_frame_tap;
                }
            }
        }

        let shown_pos = chosen_secs.unwrap_or(display_pos);
        let shown_frac = if has_valid_timeline {
            ((shown_pos / dur).clamp(0.0, 1.0)) as f32
        } else {
            0.0
        };
        if let Some(target_secs) = chosen_secs {
            self.music_seek_preview = Some((
                track_key.to_owned(),
                target_secs,
                now_inst + Duration::from_millis(1800),
            ));
            if commit_seek {
                *pending_media_cmd = Some(MediaTransport::Seek(target_secs));
            }
        }

        let left_str = if has_valid_timeline {
            format_mmss(shown_pos)
        } else if let Some(live_pos) = position.filter(|p| p.is_finite() && *p >= 0.5) {
            format_mmss(live_pos)
        } else {
            "--:--".to_string()
        };
        let right_str = if has_valid_timeline {
            format!("-{}", format_mmss((dur - shown_pos).max(0.0)))
        } else {
            "--:--".to_string()
        };

        let time_ink = theme.text_secondary;

        let left_galley = ui
            .painter()
            .layout_no_wrap(left_str, time_font.clone(), time_ink);
        let left_size = left_galley.size();
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(row_rect.left(), time_y - left_size.y * 0.5),
            left_galley,
            time_ink,
        );

        let right_galley = ui
            .painter()
            .layout_no_wrap(right_str, time_font, time_ink);
        let right_size = right_galley.size();
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                row_rect.right() - right_size.x,
                time_y - right_size.y * 0.5,
            ),
            right_galley,
            time_ink,
        );

        let time_h = left_size.y.max(right_size.y);
        let excl_rect = Rect::from_min_max(
            row_rect.min,
            Pos2::new(
                row_rect.right(),
                row_rect.bottom().max(time_y + time_h * 0.5 + 1.0 * s),
            ),
        );

        if has_valid_timeline && !can_seek {
            let hover_readonly = row_resp.hovered()
                || (!ui.ctx().is_using_pointer() && ui.rect_contains_pointer(excl_rect));
            if hover_readonly {
                let pad = 6.0 * s;
                let gap_left = row_rect.left() + left_size.x + pad;
                let gap_right = row_rect.right() - right_size.x - pad;
                let gap_w = gap_right - gap_left;
                if gap_w >= 16.0 * s {
                    let hint_ink = ensure_contrast_over(theme.text_secondary, skin.surface, 4.5);
                    let mut hint_job = egui::text::LayoutJob::simple(
                        "暂不支持外部调进度".to_owned(),
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        hint_ink,
                        gap_w.max(1.0),
                    );
                    hint_job.wrap.max_rows = 1;
                    hint_job.wrap.break_anywhere = true;
                    let hint_galley = ui.ctx().fonts(|f| f.layout_job(hint_job));
                    let hint_size = hint_galley.size();
                    let hint_clip = Rect::from_min_max(
                        Pos2::new(gap_left, time_y - hint_size.y * 0.5 - 2.0 * s),
                        Pos2::new(gap_right, time_y + hint_size.y * 0.5 + 2.0 * s),
                    );
                    let hint_x = (gap_left + (gap_w - hint_size.x).max(0.0) * 0.5).max(gap_left);
                    paint_crisp_galley(
                        &ui.painter().with_clip_rect(hint_clip),
                        Pos2::new(hint_x, time_y - hint_size.y * 0.5),
                        hint_galley,
                        hint_ink,
                    );
                }
            }
        }

        ui.painter().rect_filled(track_r, track_h * 0.5, theme.track);

        if has_valid_timeline {
            let fill_x = track_r.left() + track_r.width() * shown_frac;
            let fill_r = Rect::from_min_max(track_r.min, Pos2::new(fill_x, track_r.max.y));
            if fill_r.width() > 0.0 {
                ui.painter().rect_filled(fill_r, track_h * 0.5, theme.accent);
            }
            if can_seek && track_r.width() > 1.0 {
                let thumb_r = 3.6 * s;
                let margin = thumb_r.min(track_r.width() * 0.5);
                let thumb_center = Pos2::new(
                    fill_x.clamp(track_r.left() + margin, track_r.right() - margin),
                    track_r.center().y,
                );
                ui.painter().circle(
                    thumb_center,
                    thumb_r,
                    theme.thumb,
                    Stroke::new(s.max(1.0), theme.cover_border),
                );
            }
        }

        excl_rect
    }

    fn render_inline_hero_lyric(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        media: &MediaSnapshot,
        skin: &DesktopSkinPalette,
        out: &mut PawFrameOutput,
        theme: MusicPageTheme,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let muted = theme.text_secondary;
        let Some(snapshot) = body.lyrics.filter(|lyrics| lyrics.matches_media(Some(media))) else {
            paint_single_line_text(
                ui,
                "正在查找歌词…",
                TypeRole::Footnote,
                Weight::Regular,
                muted,
                14.5 * s,
            );
            return;
        };
        let state = snapshot.effective_sync_state(Some(media));
        let lines = snapshot
            .doc
            .as_ref()
            .map_or(&[][..], |doc| doc.lines.as_slice());
        if lines.is_empty() {
            let (label, action) = if snapshot.loading {
                ("正在查找歌词…", None)
            } else if state == SyncState::Instrumental {
                ("纯音乐", None)
            } else if state == SyncState::Unavailable && !body.settings.lyrics_network_enabled {
                (
                    "无本地歌词",
                    Some(("开启在线查词", StageCommand::EnableOnlineLyricsAndRetry)),
                )
            } else if state == SyncState::Unavailable {
                ("未找到歌词", Some(("重试", StageCommand::RetryLyricsLookup)))
            } else {
                ("暂无歌词", None)
            };
            split_row(
                ui,
                15.0 * s,
                |ui| {
                    paint_single_line_text(
                        ui,
                        label,
                        TypeRole::Footnote,
                        Weight::Regular,
                        muted,
                        14.5 * s,
                    );
                },
                |ui| {
                    if let Some((btn_lbl, command)) = action {
                        if music_inline_action_btn(ui, btn_lbl, skin, s).clicked() {
                            out.commands.push(command);
                        }
                    }
                },
            );
            return;
        }
        let synced = state == SyncState::Synced;
        let preview_at = self
            .music_seek_preview
            .as_ref()
            .map(|(_, position, _)| *position);
        let active_timing = snapshot.active_line_timing(media, preview_at);
        let active = active_timing.map(|(index, _)| index);
        let current = if synced {
            active.and_then(|index| lines.get(index))
        } else {
            lines.first()
        };
        let label = current
            .map(|line| line.text.trim())
            .filter(|text| !text.is_empty())
            .unwrap_or(if active.is_some() { "间奏" } else { "前奏" });
        let is_active_sung = synced && current.is_some_and(|line| !line.text.trim().is_empty());
        if is_active_sung && !body.settings.paw_reduce_motion {
            if let (Some(doc), Some((index, shifted_pos))) = (snapshot.doc.as_ref(), active_timing) {
                let progress = doc.line_progress_at(index, shifted_pos, media.duration_secs);
                let (unsung, sung) = karaoke_panel_colors(theme, skin);
                paint_single_line_karaoke_text(
                    ui,
                    label,
                    TypeRole::Callout,
                    Weight::Medium,
                    unsung,
                    sung,
                    14.5 * s,
                    progress,
                );
                if media.playing && progress < 0.999 {
                    out.animating = true;
                }
                return;
            }
        }
        let ink = if current.is_some() {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        paint_single_line_text(
            ui,
            label,
            TypeRole::Callout,
            Weight::Medium,
            ink,
            14.5 * s,
        );
    }

    fn render_lyrics_section(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        media: &MediaSnapshot,
        skin: &DesktopSkinPalette,
        out: &mut PawFrameOutput,
        theme: MusicPageTheme,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let primary = theme.text_primary;
        let secondary = theme.text_secondary;
        let well_frame = egui::Frame::NONE
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::symmetric(
                (1.0 * s).round() as i8,
                (2.5 * s).round() as i8,
            ));

        let Some(snapshot) = body.lyrics.filter(|lyrics| lyrics.matches_media(Some(media))) else {
            well_frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                paint_single_line_text(
                    ui,
                    "正在查找歌词…",
                    TypeRole::Footnote,
                    Weight::Regular,
                    secondary,
                    15.5 * s,
                );
            });
            return;
        };
        let state = snapshot.effective_sync_state(Some(media));
        let lines = snapshot
            .doc
            .as_ref()
            .map_or(&[][..], |doc| doc.lines.as_slice());
        if lines.is_empty() {
            let (label, action) = if snapshot.loading {
                ("正在查找歌词…", None)
            } else if state == SyncState::Instrumental {
                ("纯音乐 · 无需歌词", None)
            } else if state == SyncState::Unavailable && !body.settings.lyrics_network_enabled {
                (
                    "无本地歌词",
                    Some(("开启在线查词", StageCommand::EnableOnlineLyricsAndRetry)),
                )
            } else if state == SyncState::Unavailable {
                ("未匹配到同步歌词", Some(("重试", StageCommand::RetryLyricsLookup)))
            } else {
                ("暂无歌词", None)
            };
            well_frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                split_row(
                    ui,
                    18.0 * s,
                    |ui| {
                        paint_single_line_text(
                            ui,
                            label,
                            TypeRole::Footnote,
                            Weight::Regular,
                            secondary,
                            16.0 * s,
                        );
                    },
                    |ui| {
                        if let Some((btn_lbl, command)) = action {
                            if music_inline_action_btn(ui, btn_lbl, skin, s).clicked() {
                                out.commands.push(command);
                            }
                        }
                    },
                );
            });
            return;
        }

        let synced = state == SyncState::Synced;
        let preview_at = self
            .music_seek_preview
            .as_ref()
            .map(|(_, position, _)| *position);
        let active_timing = snapshot.active_line_timing(media, preview_at);
        let active = active_timing.map(|(index, _)| index);
        let current = if synced {
            active.and_then(|index| lines.get(index))
        } else {
            lines.first()
        };
        let label = current
            .map(|line| line.text.trim())
            .filter(|text| !text.is_empty())
            .unwrap_or(if active.is_some() { "间奏" } else { "前奏" });
        let active_progress = if synced
            && current.is_some_and(|line| !line.text.trim().is_empty())
            && !body.settings.paw_reduce_motion
        {
            match (snapshot.doc.as_ref(), active_timing) {
                (Some(doc), Some((index, shifted_pos))) => {
                    Some(doc.line_progress_at(index, shifted_pos, media.duration_secs))
                }
                _ => None,
            }
        } else {
            None
        };

        well_frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.4 * s;

            let prev_text = active
                .and_then(|index| index.checked_sub(1))
                .and_then(|index| lines.get(index))
                .map(|line| line.text.trim())
                .filter(|text| !text.is_empty())
                .unwrap_or("· · ·");
            paint_single_line_text(
                ui,
                prev_text,
                TypeRole::Footnote,
                Weight::Regular,
                secondary,
                14.5 * s,
            );

            if let Some(progress) = active_progress {
                let (unsung, sung) = karaoke_panel_colors(theme, skin);
                music_karaoke_lyric_text(ui, label, 2, unsung, sung, progress, s);
                if media.playing && progress < 0.999 {
                    out.animating = true;
                }
            } else {
                music_lyric_text(
                    ui,
                    label,
                    2,
                    if synced && current.is_some() {
                        primary
                    } else {
                        secondary
                    },
                    s,
                );
            }

            if let Some(translation) = current
                .and_then(|line| line.translation.as_deref())
                .map(str::trim)
                .filter(|text| snapshot.show_translation && !text.is_empty())
            {
                paint_single_line_text(
                    ui,
                    translation,
                    TypeRole::Footnote,
                    Weight::Regular,
                    secondary,
                    14.0 * s,
                );
            }

            let next_index = active.map_or(usize::from(!synced), |index| index + 1);
            let next_text = lines
                .get(next_index)
                .map(|line| line.text.trim())
                .filter(|text| !text.is_empty())
                .unwrap_or("· · ·");
            paint_single_line_text(
                ui,
                next_text,
                TypeRole::Footnote,
                Weight::Regular,
                secondary,
                14.5 * s,
            );
        });
    }
}

fn format_clean_artist_line(artist: &str) -> String {
    let artist = artist.trim();
    let parts: Vec<&str> = artist
        .split(['/', '、', ';', '；'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > 1 {
        parts.join(" / ")
    } else {
        artist.to_owned()
    }
}

fn paint_single_line_text(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    ink: Color32,
    row_h: f32,
) {
    let s = active_drawer_scale(ui.ctx());
    let width = ui.available_width().max(1.0);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        ink,
        (width - 1.0).max(1.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.ctx().fonts(|f| f.layout_job(job));
    let h = galley.size().y.max(row_h);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    paint_crisp_galley(
        &ui.painter().with_clip_rect(rect),
        Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_single_line_karaoke_text(
    ui: &mut egui::Ui,
    text: &str,
    role: TypeRole,
    weight: Weight,
    unsung: Color32,
    sung: Color32,
    row_h: f32,
    progress: f32,
) {
    let s = active_drawer_scale(ui.ctx());
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, role, weight, s);
    let wrap_w = (width - 1.0).max(1.0);
    let mut base_job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), unsung, wrap_w);
    base_job.wrap.max_rows = 1;
    base_job.wrap.break_anywhere = true;
    let base_galley = ui.ctx().fonts(|f| f.layout_job(base_job));
    let h = base_galley.size().y.max(row_h);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    let origin = Pos2::new(rect.left(), rect.center().y - base_galley.size().y * 0.5);
    if progress <= 0.001 {
        paint_crisp_galley(&ui.painter().with_clip_rect(rect), origin, base_galley, unsung);
        return;
    }
    let mut sung_job = egui::text::LayoutJob::simple(text.to_owned(), font, sung, wrap_w);
    sung_job.wrap.max_rows = 1;
    sung_job.wrap.break_anywhere = true;
    let sung_galley = ui.ctx().fonts(|f| f.layout_job(sung_job));
    paint_karaoke_galley(
        ui.painter(),
        origin,
        base_galley,
        unsung,
        sung_galley,
        sung,
        rect,
        progress,
        false,
    );
}

fn music_lyric_text(ui: &mut egui::Ui, text: &str, row_limit: usize, ink: Color32, s: f32) {
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s);
    let mut job =
        egui::text::LayoutJob::simple(text.to_owned(), font, ink, (width - 1.0).max(1.0));
    job.wrap.max_rows = row_limit;
    job.wrap.break_anywhere = true;
    let galley = ui.ctx().fonts(|fonts| fonts.layout_job(job));
    let height = galley.size().y.max(16.5 * s);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    paint_crisp_galley(
        &ui.painter().with_clip_rect(rect),
        Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        ink,
    );
}

fn music_karaoke_lyric_text(
    ui: &mut egui::Ui,
    text: &str,
    row_limit: usize,
    unsung: Color32,
    sung: Color32,
    progress: f32,
    s: f32,
) {
    let width = ui.available_width().max(1.0);
    let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s);
    let wrap_w = (width - 1.0).max(1.0);
    let mut base_job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), unsung, wrap_w);
    base_job.wrap.max_rows = row_limit;
    base_job.wrap.break_anywhere = true;
    let base_galley = ui.ctx().fonts(|fonts| fonts.layout_job(base_job));
    let height = base_galley.size().y.max(16.5 * s);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let origin = Pos2::new(rect.left(), rect.center().y - base_galley.size().y * 0.5);
    if progress <= 0.001 {
        paint_crisp_galley(&ui.painter().with_clip_rect(rect), origin, base_galley, unsung);
        return;
    }
    let mut sung_job = egui::text::LayoutJob::simple(text.to_owned(), font, sung, wrap_w);
    sung_job.wrap.max_rows = row_limit;
    sung_job.wrap.break_anywhere = true;
    let sung_galley = ui.ctx().fonts(|fonts| fonts.layout_job(sung_job));
    paint_karaoke_galley(
        ui.painter(),
        origin,
        base_galley,
        unsung,
        sung_galley,
        sung,
        rect,
        progress,
        false,
    );
}

fn music_inline_action_btn(
    ui: &mut egui::Ui,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        skin.text_secondary,
    );
    let h = 16.5 * s;
    let w = g.size().x + 9.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if resp.hovered() {
        ui.painter().rect_filled(rect, h * 0.5, skin.neutral_chip_hover);
    }
    let fg = if resp.hovered() {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_music_cover_frame(
    painter: &egui::Painter,
    cover: Rect,
    corner: CornerRadius,
    theme: MusicPageTheme,
    s: f32,
) {
    painter.rect_filled(
        cover.translate(Vec2::new(0.0, 1.8 * s)).expand(0.6 * s),
        corner,
        Color32::from_black_alpha(28),
    );
    painter.rect(
        cover,
        corner,
        theme.text_primary.gamma_multiply(0.12),
        Stroke::new(s, theme.cover_border),
        egui::StrokeKind::Inside,
    );
}

fn music_lyric_toggle_btn(
    ui: &mut egui::Ui,
    active: bool,
    s: f32,
    theme: MusicPageTheme,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(58.0 * s, 23.0 * s), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, "歌词")
    });
    let hovered = response.hovered() || response.has_focus();
    let fg = if active { theme.accent } else { theme.text_secondary };
    let fill = if active { theme.lyric_bg } else { fg.gamma_multiply(if hovered { 0.15 } else { 0.075 }) };
    let border = if active { theme.lyric_button_border } else { Color32::TRANSPARENT };
    ui.painter().rect(
        rect,
        8.0 * s,
        fill,
        Stroke::new(s, border),
        egui::StrokeKind::Inside,
    );
    let icon = rect.left_center() + Vec2::new(14.0 * s, 0.0);
    island_paint::paint_music_note_icon(ui.painter(), icon, 11.0 * s, fg);
    let galley = ui.painter().layout_no_wrap(
        "歌词".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        fg,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 24.0 * s, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_skip_btn(
    ui: &mut egui::Ui,
    dir: f32,
    s: f32,
    label: &str,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0 * s, 24.0 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let hovered = resp.hovered() || resp.has_focus();
    let pressed = resp.is_pointer_button_down_on();
    if hovered {
        ui.painter()
            .circle_filled(rect.center(), 11.5 * s, skin.hover_fill);
    }
    let sk = s * if pressed { 0.91 } else { 1.0 };
    let center = rect.center();
    let ink = skin.text_primary;
    let triangle = vec![
        center + Vec2::new(-5.0 * sk * dir, -5.7 * sk),
        center + Vec2::new(4.0 * sk * dir, 0.0),
        center + Vec2::new(-5.0 * sk * dir, 5.7 * sk),
    ];
    ui.painter().add(egui::Shape::convex_polygon(triangle, ink, Stroke::NONE));
    ui.painter().rect_filled(
        Rect::from_center_size(center + Vec2::new(7.2 * sk * dir, 0.0), Vec2::new(1.7 * sk, 11.6 * sk)),
        0.7 * sk,
        ink,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_play_morph_btn(
    ui: &mut egui::Ui,
    pause_t: f32,
    s: f32,
    label: &str,
    theme: MusicPageTheme,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0 * s, 32.0 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let pressed = resp.is_pointer_button_down_on();
    let sk = s * if pressed { 0.91 } else { 1.0 };
    ui.painter().circle_filled(rect.center(), 15.5 * sk, theme.accent);
    if resp.hovered() || resp.has_focus() {
        ui.painter().circle_stroke(
            rect.center(),
            15.5 * sk,
            Stroke::new(s, theme.play_icon.gamma_multiply(0.32)),
        );
    }
    island_paint::paint_play_pause_morph(
        ui.painter(),
        rect.center(),
        14.2 * sk,
        pause_t,
        theme.play_icon,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn music_flat_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    dom: &PageDomainColors,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        skin.text_primary,
    );
    let h = 20.0 * s;
    let w = galley.size().x + 12.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    let bg = if active {
        if resp.hovered() {
            dom.accent_pill_hover
        } else {
            dom.accent_pill_bg
        }
    } else if resp.hovered() {
        dom.chip_hover
    } else {
        dom.chip_bg
    };
    let fg = if active {
        dom.accent_pill_fg
    } else if resp.hovered() {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    ui.painter().rect_filled(rect, h * 0.5, bg);
    paint_crisp_galley(ui.painter(), rect.center() - galley.size() * 0.5, galley, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn music_volume_button(
    ui: &mut egui::Ui,
    volume: Option<(u32, bool)>,
    selected: bool,
    s: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let (label, muted) = match volume {
        Some((_, true)) => ("静音".into(), true),
        Some((pct, false)) => (format!("{pct}%"), pct == 0),
        None => ("音量".into(), false),
    };
    let ink = if selected { skin.text_primary } else { skin.text_secondary };
    let galley = ui.painter().layout_no_wrap(
        label,
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        ink,
    );
    let width = (galley.size().x + 22.5 * s).min(ui.available_width().max(38.0 * s));
    let h = 22.0 * s;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "播放器音量")
    });
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(rect, h * 0.5, skin.hover_fill);
    }
    let draw_ink = if selected || response.hovered() {
        skin.text_primary
    } else {
        ink
    };
    let spk_center = Pos2::new(rect.left() + 8.5 * s, rect.center().y);
    island_paint::paint_speaker_icon(painter, spk_center, muted, draw_ink, 0.76 * s);
    paint_crisp_galley(
        &painter.with_clip_rect(rect),
        Pos2::new(
            rect.left() + 17.5 * s,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        draw_ink,
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn transport_cluster_layout(row_rect: Rect, left_used: f32, volume_left: f32, s: f32) -> (Rect, f32) {
    let control_w = 88.0 * s;
    let avail_mid = (volume_left - left_used - 8.0 * s).max(control_w);
    let gap_mid = ((avail_mid - control_w) * 0.5).min(20.0 * s);
    let cluster_w = control_w + gap_mid * 2.0;
    let min_cx = left_used + 4.0 * s + cluster_w * 0.5;
    let max_cx = (volume_left - 4.0 * s - cluster_w * 0.5).max(min_cx);
    let center_x = row_rect.center().x.clamp(min_cx, max_cx);
    let center_r = Rect::from_center_size(
        Pos2::new(center_x, row_rect.center().y),
        Vec2::new(cluster_w, row_rect.height()),
    );
    (center_r, gap_mid)
}

fn music_lyric_toggle_btn_dimmed(ui: &mut egui::Ui, s: f32, theme: MusicEmptyTheme) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(58.0 * s, 23.0 * s), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "歌词"));
    ui.painter().rect_filled(rect, 8.0 * s, theme.pill_fill);
    let icon = rect.left_center() + Vec2::new(14.0 * s, 0.0);
    island_paint::paint_music_note_icon(ui.painter(), icon, 11.0 * s, theme.control_ink);
    let galley = ui.painter().layout_no_wrap(
        "歌词".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        theme.control_ink,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left() + 24.0 * s, rect.center().y - galley.size().y * 0.5),
        galley,
        theme.control_ink,
    );
}

fn paint_idle_skip_btn(ui: &mut egui::Ui, dir: f32, s: f32, label: &str, ink: Color32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0 * s, 24.0 * s), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, label));
    let center = rect.center();
    let triangle = vec![
        center + Vec2::new(-5.0 * s * dir, -5.7 * s),
        center + Vec2::new(4.0 * s * dir, 0.0),
        center + Vec2::new(-5.0 * s * dir, 5.7 * s),
    ];
    ui.painter().add(egui::Shape::convex_polygon(triangle, ink, Stroke::NONE));
    ui.painter().rect_filled(
        Rect::from_center_size(center + Vec2::new(7.2 * s * dir, 0.0), Vec2::new(1.7 * s, 11.6 * s)),
        0.7 * s,
        ink,
    );
}

fn paint_idle_play_btn(ui: &mut egui::Ui, s: f32, theme: MusicEmptyTheme) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0 * s, 32.0 * s), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "播放"));
    ui.painter().circle_filled(rect.center(), 15.5 * s, theme.play_fill);
    island_paint::paint_play_pause_morph(
        ui.painter(),
        rect.center(),
        14.2 * s,
        0.0,
        theme.play_icon,
    );
}

fn music_volume_button_dimmed(ui: &mut egui::Ui, s: f32, ink: Color32) -> Rect {
    let galley = ui.painter().layout_no_wrap(
        "音量".to_owned(),
        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
        ink,
    );
    let width = (galley.size().x + 22.5 * s).min(ui.available_width().max(38.0 * s));
    let h = 22.0 * s;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, "播放器音量"));
    let painter = ui.painter();
    let spk_center = Pos2::new(rect.left() + 8.5 * s, rect.center().y);
    island_paint::paint_speaker_icon(painter, spk_center, false, ink, 0.76 * s);
    paint_crisp_galley(
        &painter.with_clip_rect(rect),
        Pos2::new(
            rect.left() + 17.5 * s,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink,
    );
    rect
}

#[cfg(test)]
mod capsule_lyric_tests {
    use super::{CapsuleLyricRoll, TimedCaption};

    fn line(index: usize, text: &str, phase: f32, position: f64) -> TimedCaption<'_> {
        TimedCaption { index, text, phase, position, offset_ms: 0 }
    }


    #[test]
    fn compact_short_lyrics_and_timed_segments_share_the_same_center() {
        use super::{
            egui, paint_music_caption, tfont_w, Color32, Id, Pos2, Rect, Surface, TypeRole, Vec2,
            Weight,
        };
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let bounds = Rect::from_min_size(Pos2::new(52.0, 12.0), Vec2::new(140.0, 25.0));
        for (line, phase) in [
            ("如此坚决", Some(0.15)),
            ("一段很长的歌词会在句内依照播放进度切换到后面", Some(0.85)),
            ("试听曲目", None),
        ] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_music_caption(
                    &painter, Id::new("test-centered-caption"), bounds, line,
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, 1.0),
                    Color32::WHITE,
                    true,
                    phase,
                    true,
                );
            });
            let text = output.shapes.iter().find_map(|item| match &item.shape {
                egui::Shape::Text(text) => Some(text.visual_bounding_rect()),
                _ => None,
            }).expect("caption should draw");
            assert!((text.center().x - bounds.center().x).abs() <= 0.75);
            assert!(bounds.expand(1.0).contains_rect(text));
        }
    }

    #[test]
    fn capsule_lyric_roll_freezes_outgoing_segment_until_the_shift_finishes() {
        let first = line(3, "第一句", 0.8, 8.0);
        let mut roll = CapsuleLyricRoll::new("song", &first, 10.0);
        roll.observe("song", &line(4, "第二句", 0.05, 8.04), 10.04);
        let outgoing = roll.outgoing.as_ref().unwrap();
        assert_eq!(outgoing.text, first.text);
        assert_eq!(outgoing.phase, first.phase);
        let started = roll.started;

        roll.observe("song", &line(4, "第二句", 0.5, 8.13), 10.13);
        assert_eq!(roll.started, started);
        assert!(roll.outgoing.is_some());
        roll.observe("song", &line(4, "第二句", 0.6, 8.26), 10.26);
        assert!(roll.outgoing.is_none());
    }

    #[test]
    fn capsule_lyric_roll_keeps_only_the_latest_after_seek_or_track_change() {
        let mut roll = CapsuleLyricRoll::new("first", &line(1, "甲", 0.9, 1.0), 10.0);
        roll.observe("first", &line(2, "乙", 0.1, 1.02), 10.02);
        assert!(roll.outgoing.is_some());
        roll.observe("first", &line(3, "丙", 0.1, 1.05), 10.05);
        assert!(roll.outgoing.is_none());
        assert_eq!(roll.current.text, "丙");

        roll.observe("first", &line(4, "丁", 0.1, 30.0), 10.08);
        assert!(roll.outgoing.is_none());
        roll.observe("second", &line(5, "新歌", 0.0, 30.03), 10.11);
        assert!(roll.outgoing.is_none());
        roll.observe("second", &line(6, "展开期间切句", 0.0, 31.0), 11.08);
        assert!(roll.outgoing.is_none());
        assert_eq!(roll.current.index, 6);
    }

    #[test]
    fn karaoke_caption_sweeps_dual_layer_when_playing_and_respects_pause_and_reduce_motion() {
        use super::{
            egui, paint_capsule_caption, paint_music_caption, tfont_w, Color32, Id, MediaSnapshot,
            Pos2, Rect, Settings, Surface, TypeRole, Vec2, Weight,
        };
        use crate::assist::lyrics::{parse_lrc, LyricsSnapshot, SyncState};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let bounds = Rect::from_min_size(Pos2::new(40.0, 10.0), Vec2::new(160.0, 24.0));
        let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, 1.0);

        // Mid-sweep (!reduce_motion): emits base full-width text + clipped sung highlight layer
        let mut mid_animate = false;
        let mid_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            mid_animate = paint_music_caption(
                &painter,
                Id::new("test-karaoke-mid"),
                bounds,
                "星光落下",
                font.clone(),
                Color32::WHITE,
                false,
                Some(0.5),
                true,
            );
        });
        assert!(mid_animate);
        let text_shapes: Vec<_> = mid_out
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                egui::Shape::Text(text) => Some((item.clip_rect, text.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        assert_eq!(text_shapes.len(), 2, "mid-sweep should emit unsung + clipped sung layer");
        assert!(text_shapes[1].0.width() < text_shapes[0].0.width());
        assert!((text_shapes[0].1.center().x - bounds.center().x).abs() <= 0.75);
        assert!((text_shapes[1].1.center().x - bounds.center().x).abs() <= 0.75);

        // Reduce motion: single layer, no continuous animation
        let mut rm_animate = true;
        let rm_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            rm_animate = paint_music_caption(
                &painter,
                Id::new("test-karaoke-rm"),
                bounds,
                "星光落下",
                font.clone(),
                Color32::WHITE,
                true,
                Some(0.5),
                true,
            );
        });
        assert!(!rm_animate);
        let rm_count = rm_out
            .shapes
            .iter()
            .filter(|item| matches!(&item.shape, egui::Shape::Text(_)))
            .count();
        assert_eq!(rm_count, 1);

        // Paused capsule caption: keeps frozen karaoke sweep without forcing animation
        let paused_media = MediaSnapshot {
            title: "Test".into(),
            playing: false,
            has_timeline: true,
            position_secs: 2.0,
            duration_secs: 20.0,
            ..Default::default()
        };
        let lyrics = LyricsSnapshot {
            track_key: paused_media.track_key(),
            sync_state: SyncState::Synced,
            doc: Some(parse_lrc("[00:01.00]第一句歌词\n[00:03.00]第二句歌词")),
            ..Default::default()
        };
        let settings = Settings {
            lyrics_enabled: true,
            paw_reduce_motion: false,
            ..Default::default()
        };
        let mut paused_animate = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paused_animate = paint_capsule_caption(
                &painter,
                Id::new("test-karaoke-paused"),
                bounds,
                &paused_media,
                Some(&lyrics),
                &settings,
                font.clone(),
                Color32::WHITE,
            );
        });
        assert!(!paused_animate, "paused capsule lyric should not force continuous repaint");
    }
}

#[cfg(test)]
mod music_tab_ui_tests {
    use super::*;
    use crate::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use crate::config::DesktopSkinPreset;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use chrono::{Local, TimeZone};

    fn collect_texts_rec(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_owned(), text.visual_bounding_rect()));
            }
            egui::Shape::Vec(shapes) => {
                for item in shapes {
                    collect_texts_rec(item, out);
                }
            }
            _ => {}
        }
    }

    fn visible_texts(frame: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for clipped in &frame.shapes {
            let mut sub = Vec::new();
            collect_texts_rec(&clipped.shape, &mut sub);
            out.extend(
                sub.into_iter()
                    .filter(|(_, rect)| clipped.clip_rect.expand(0.9).contains_rect(*rect)),
            );
        }
        out
    }

    #[test]
    fn music_tab_shares_timeline_metadata_and_unclipped_lyrics_across_themes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local.with_ymd_and_hms(2026, 11, 24, 2, 30, 0).unwrap();
        let mut daily = DailyState::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
        let placement = resolve_top_paw_canvas(
            0.5,
            None,
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_default_tab: PawTab::Music,
            paw_reduce_motion: true,
            lyrics_enabled: true,
            desktop_skin: DesktopSkinPreset::MochaNight,
            ..Default::default()
        };
        let untitled_media = MediaSnapshot {
            title: " \t".into(),
            source: "cloudmusic.exe".into(),
            playing: true,
            volume: Some((64, false)),
            ..Default::default()
        };
        for media in [None, Some(&untitled_media)] {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.set_music_lyrics_expanded(true);
            let mut empty_frame = egui::FullOutput::default();
            let mut empty_panel = Rect::NOTHING;
            for _ in 0..3 {
                empty_frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        let output = panel.render_top_fixed(
                            ctx,
                            TopFixedPawInput {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media,
                                lyrics: None,
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: true,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 1.0 / 60.0,
                                life_time: 1.0,
                            },
                        );
                        empty_panel = output.interactive_rects[0];
                    },
                );
            }
            let empty_texts = visible_texts(&empty_frame);
            assert!(empty_texts.iter().any(|(text, _)| text == "音乐"));
            let no_music_rect = empty_texts
                .iter()
                .find(|(text, _)| text == "暂无音乐")
                .expect("无曲目歌词位应展示「暂无音乐」")
                .1;
            assert!(empty_panel.contains_rect(no_music_rect));
            assert!(!empty_texts.iter().any(|(text, _)| {
                ["暂无播放", "暂无曲目信息", "64%", "00:00", "--:--"].contains(&text.as_str())
            }));
            let theme = music_empty_theme(settings.desktop_skin, active_desktop_skin(&ctx));
            let sleeve = empty_frame.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape)
                    if shape.fill == theme.sleeve_bottom
                        && (40.0..=56.0).contains(&shape.rect.width()) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            }).expect("空态应绘制左侧唱片封套");
            assert!(empty_panel.contains_rect(sleeve));
            assert!(
                sleeve.right() < empty_panel.center().x,
                "空态唱片封套应落在左侧封面槽内: {sleeve:?} vs {empty_panel:?}"
            );
            assert!(
                no_music_rect.left() > sleeve.right(),
                "「暂无音乐」应位于封面右侧歌词槽: {no_music_rect:?} vs {sleeve:?}"
            );
            assert!(
                no_music_rect.top() > sleeve.top() + 12.0,
                "右侧顶部信息区应保留留白: {no_music_rect:?} vs {sleeve:?}"
            );
        }

        // 2. 检查所有皮肤在两档缩放下的歌词排版。
        let media = MediaSnapshot {
            title: "山海有归期".into(),
            artist: "高骏生/陆怡雯、吕帅".into(),
            source: "cloudmusic.exe".into(),
            playing: false,
            has_timeline: true,
            duration_secs: 177.0,
            position_secs: 129.0,
            volume: Some((64, false)),
            ..Default::default()
        };
        let lyrics = LyricsSnapshot {
            track_key: media.track_key(),
            sync_state: SyncState::Synced,
            show_translation: true,
            doc: Some(LyricsDoc {
                synced: true,
                instrumental: false,
                source_label: "netease".into(),
                line_words: Vec::new(),
                lines: vec![
                    LyricLine {
                        time_secs: 120.0,
                        text: "穿过晚风吹拂的长街".into(),
                        translation: None,
                    },
                    LyricLine {
                        time_secs: 126.0,
                        text: "把漫长旅途里的星光都写成同一首歌唱给你听".into(),
                        translation: Some(
                            "Writing every starlight along the journey into one song".into(),
                        ),
                    },
                    LyricLine {
                        time_secs: 135.0,
                        text: "下一段旋律轻轻响起".into(),
                        translation: None,
                    },
                ],
            }),
            ..Default::default()
        };

        for (skin_preset, scale) in DesktopSkinPreset::ALL
            .into_iter()
            .flat_map(|preset| [0.65_f32, 1.0].map(|scale| (preset, scale)))
        {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.lyrics_expanded = true;
            let scaled_settings = Settings {
                stage_scale: scale,
                desktop_skin: skin_preset,
                lyrics_offset_ms: 100,
                ..settings.clone()
            };
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..3 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        out = panel.render_top_fixed(
                            ctx,
                            TopFixedPawInput {
                                now,
                                settings: &scaled_settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: Some(&lyrics),
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: true,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 1.0 / 60.0,
                                life_time: 1.0,
                            },
                        );
                    },
                );
            }
            let texts = visible_texts(&frame);
            assert!(
                !texts.iter().any(|(t, _)| t.contains("已暂停") || t.contains("播放中")),
                "绝不渲染已暂停/播放中徽标 (scale={scale}, skin={skin_preset:?})"
            );
            assert!(
                !texts.iter().any(|(t, _)| t.contains("时间偏移") || t.ends_with("0.1s") || t == "归零"),
                "展开歌词只显示歌词内容 (scale={scale}, skin={skin_preset:?})"
            );
            let card_panel = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("音乐面板交互区");
            assert!(
                texts.iter().any(|(text, _)| text == "高骏生 / 陆怡雯 / 吕帅 · 网易云音乐"),
                "歌手和来源应同排显示 (scale={scale}, skin={skin_preset:?}): {texts:?}"
            );
            let music_theme = music_page_theme(skin_preset, active_desktop_skin(&ctx));

            if skin_preset == DesktopSkinPreset::FluidCloud {
                let accent_border = music_theme.lyric_button_border;
                assert!(frame.shapes.iter().any(|clipped| matches!(
                    &clipped.shape,
                    egui::Shape::Rect(shape) if shape.stroke.color == accent_border
                )), "描边色仍用于已开启的歌词按钮");
                assert!(!frame.shapes.iter().any(|clipped| matches!(
                    &clipped.shape,
                    egui::Shape::LineSegment { points, stroke }
                        if stroke.color == accent_border
                            && (points[0].y - points[1].y).abs() < 0.1
                            && (points[0].x - points[1].x).abs() > card_panel.width() * 0.5
                )), "展开歌词上下不应绘制香槟色横线 (scale={scale})");
            }

            let elapsed = texts
                .iter()
                .find(|(t, _)| t == "02:09")
                .unwrap_or_else(|| panic!("左侧时间码应完整可见 (scale={scale})"))
                .1;
            let remain = texts
                .iter()
                .find(|(t, _)| t == "-00:48")
                .unwrap_or_else(|| panic!("右侧剩余时间码应完整可见 (scale={scale})"))
                .1;
            assert!(
                (elapsed.center().y - remain.center().y).abs() < 1.0,
                "左右时间码应水平精准对齐 (<1.0px)"
            );
            let rail = frame.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape)
                    if (2.4..6.0).contains(&shape.rect.height())
                        && shape.rect.width() > 125.0
                        && shape.fill == music_theme.track
                        && shape.rect.bottom() < elapsed.top() =>
                {
                    Some(shape.rect)
                }
                _ => None,
            });
            assert!(
                rail.is_some(),
                "应找到对应主题的进度条与时间码排布 (scale={scale}, skin={skin_preset:?})"
            );

            assert!(
                texts.iter().any(|(t, _)| t == "歌词") && texts.iter().any(|(t, _)| t == "64%"),
                "展开歌词后底部歌词与音量按钮均应完整可见 (scale={scale}): {texts:?}"
            );
            assert!(
                !texts.iter().any(|(t, _)| t == "岛上歌词"),
                "音乐页应隐藏顶部音乐栏开关 (scale={scale}): {texts:?}"
            );
            assert!(
                !frame.shapes.iter().any(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect) => {
                        rect.rect.width() <= 14.0
                            && rect.rect.height() >= 28.0
                            && rect.rect.left() > card_panel.right() - 18.0
                            && card_panel.contains_rect(rect.rect)
                    }
                    _ => false,
                }),
                "展开歌词时不应出现纵向滚动条 (scale={scale})"
            );
        }
    }

    fn flatten_shapes_rec<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for item in shapes {
                    flatten_shapes_rec(item, out);
                }
            }
            other => out.push(other),
        }
    }

    #[test]
    fn music_idle_layout_renders_artwork_lyrics_and_dimmed_controls_across_themes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local.with_ymd_and_hms(2026, 11, 24, 10, 30, 0).unwrap();
        let mut daily = DailyState::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
        let placement = resolve_top_paw_canvas(
            0.5,
            None,
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let themes = [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::SakuraMist,
        ];

        for (skin_preset, scale) in themes
            .into_iter()
            .flat_map(|preset| [0.65_f32, 1.0].map(|scale| (preset, scale)))
        {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            let settings = Settings {
                stage_scale: scale,
                desktop_skin: skin_preset,
                paw_anchor_mode: PawAnchorMode::TopFixed,
                paw_default_tab: PawTab::Music,
                paw_reduce_motion: true,
                lyrics_enabled: true,
                ..Default::default()
            };
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..3 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        out = panel.render_top_fixed(
                            ctx,
                            TopFixedPawInput {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: true,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 1.0 / 60.0,
                                life_time: 1.0,
                            },
                        );
                    },
                );
            }

            let card_panel = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("空态音乐面板应有交互区");
            let theme = music_empty_theme(skin_preset, active_desktop_skin(&ctx));
            for color in [
                theme.sleeve_rim,
                theme.lyric_text,
                theme.control_ink,
                theme.play_fill,
                theme.play_icon,
                theme.pill_fill,
                theme.track,
            ] {
                assert_eq!(color.a(), 255, "空态音乐色板必须完全不透明 (skin={skin_preset:?})");
            }

            let mut flat = Vec::new();
            for clipped in &frame.shapes {
                flatten_shapes_rec(&clipped.shape, &mut flat);
            }

            // 1. 左侧黑胶与封套插图完整落于左栏且边线满足不透明 >= 1px 约束
            let sleeve = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == theme.sleeve_bottom
                            && (40.0..=56.0).contains(&rect.rect.width()) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("应绘制左侧黑胶封套 (skin={skin_preset:?}, scale={scale})")
                });
            assert!(
                card_panel.contains_rect(sleeve) && sleeve.right() < card_panel.center().x,
                "唱片封套应完整位于左栏 (skin={skin_preset:?}, scale={scale}): {sleeve:?} vs {card_panel:?}"
            );
            let has_vinyl_label = flat.iter().any(|shape| match shape {
                egui::Shape::Circle(circle) => {
                    circle.fill == Color32::from_rgb(248, 244, 237)
                        && circle.center.x > sleeve.center().x
                        && card_panel.contains(circle.center)
                }
                _ => false,
            });
            assert!(
                has_vinyl_label,
                "应绘制从封套右侧探出的黑胶唱片 (skin={skin_preset:?}, scale={scale})"
            );

            // 2. 右侧顶部留白、歌词位显示放大后的「暂无音乐」且无越界
            let d_s = stage_ui_scale(scale).min(1.08);
            let texts = visible_texts(&frame);
            let no_music = texts
                .iter()
                .find(|(text, _)| text == "暂无音乐")
                .unwrap_or_else(|| {
                    panic!("歌词位应展示「暂无音乐」(skin={skin_preset:?}, scale={scale}): {texts:?}")
                })
                .1;
            assert!(
                card_panel.contains_rect(no_music)
                    && no_music.left() > sleeve.right()
                    && no_music.top() > sleeve.top() + 12.0,
                "「暂无音乐」应位于右侧信息区留白下方 (skin={skin_preset:?}, scale={scale}): {no_music:?} vs {sleeve:?}"
            );
            assert!(
                no_music.height() >= 16.0 * d_s,
                "「暂无音乐」应采用放大后的清晰字号 (>= 16.0*s, s={d_s}) (skin={skin_preset:?}, scale={scale}): {no_music:?}"
            );
            for (text, rect) in &texts {
                if card_panel.expand(2.0).contains(rect.center()) {
                    assert!(
                        rect.right() <= card_panel.right() + 1.0
                            && rect.bottom() <= card_panel.bottom() + 1.0,
                        "文本 {text:?} 越出音乐面板 (skin={skin_preset:?}, scale={scale}): {rect:?} vs {card_panel:?}"
                    );
                }
            }

            // 3. 淡显进度轨与淡显播控按钮（⏮ / ▶ / ⏭）完整落于面板内且与「暂无音乐」无重叠
            let idle_track = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == theme.track
                            && (2.4..=6.0).contains(&rect.rect.height())
                            && rect.rect.width() > 100.0
                            && card_panel.contains_rect(rect.rect) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("右侧应绘制淡显空进度轨 (skin={skin_preset:?}, scale={scale})")
                });
            assert!(
                idle_track.top() > no_music.bottom() + 2.0 * d_s,
                "「暂无音乐」不得与淡显进度轨重叠或紧贴 (skin={skin_preset:?}, scale={scale}): no_music={no_music:?} track={idle_track:?}"
            );

            let play_circle = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Circle(circle)
                        if circle.fill == theme.play_fill
                            && (14.0..=18.5).contains(&circle.radius) =>
                    {
                        Some((circle.center, circle.radius))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("应绘制淡显播放圆钮 (skin={skin_preset:?}, scale={scale})")
                });
            let play_bounds =
                Rect::from_center_size(play_circle.0, Vec2::splat(play_circle.1 * 2.0));
            assert!(
                card_panel.contains_rect(play_bounds),
                "播放按钮不得溢出面板 (skin={skin_preset:?}, scale={scale}): {play_bounds:?} vs {card_panel:?}"
            );
            let has_play_tri = flat.iter().any(|shape| match shape {
                egui::Shape::Path(path) => {
                    path.closed
                        && path.points.len() == 3
                        && path.fill == theme.play_icon
                        && path.visual_bounding_rect().center().distance(play_circle.0) < 5.0
                }
                _ => false,
            });
            assert!(
                has_play_tri,
                "淡显播放钮内应绘制 ▶ 图标 (skin={skin_preset:?}, scale={scale})"
            );

            let skip_centers: Vec<Pos2> = flat
                .iter()
                .filter_map(|shape| match shape {
                    egui::Shape::Path(path)
                        if path.closed
                            && path.points.len() == 3
                            && path.fill == theme.control_ink
                            && (path.visual_bounding_rect().center().y - play_circle.0.y).abs()
                                < 4.0
                            && card_panel.contains_rect(path.visual_bounding_rect()) =>
                    {
                        Some(path.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .collect();
            let prev_center = skip_centers
                .iter()
                .copied()
                .find(|p| p.x < play_circle.0.x - 15.0)
                .unwrap_or_else(|| {
                    panic!("应绘制淡显上一首按钮 ⏮ (skin={skin_preset:?}, scale={scale})")
                });
            let next_center = skip_centers
                .iter()
                .copied()
                .find(|p| p.x > play_circle.0.x + 15.0)
                .unwrap_or_else(|| {
                    panic!("应绘制淡显下一首按钮 ⏭ (skin={skin_preset:?}, scale={scale})")
                });

            // 4. 不应出现纵向滚动条，且所有胶囊/卡片描边保持不透明且 >= 1px
            assert!(
                !flat.iter().any(|shape| match shape {
                    egui::Shape::Rect(rect) => {
                        rect.rect.width() <= 14.0
                            && rect.rect.height() >= 28.0
                            && rect.rect.left() > card_panel.right() - 18.0
                            && card_panel.contains_rect(rect.rect)
                    }
                    _ => false,
                }),
                "空态音乐页不应出现纵向滚动条 (skin={skin_preset:?}, scale={scale})"
            );
            for shape in &flat {
                if let egui::Shape::Rect(r) = shape {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "空态音乐页描边必须 >=1px 且完全不透明 (skin={skin_preset:?}, scale={scale}): rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }

            // 5. 空态点击淡显控件不触发切歌/播放指令；暂停曲目点击播放仍正常恢复
            if skin_preset == DesktopSkinPreset::MochaNight && (scale - 1.0).abs() < 0.01 {
                let pointer_button = |pos: Pos2, pressed: bool| {
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]
                };
                for target in [prev_center, play_circle.0, next_center] {
                    for pressed in [true, false] {
                        let mut click_out = PawFrameOutput::default();
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(bounds),
                                events: pointer_button(target, pressed),
                                ..Default::default()
                            },
                            |ctx| {
                                click_out = panel.render_top_fixed(
                                    ctx,
                                    TopFixedPawInput {
                                        now,
                                        settings: &settings,
                                        daily: &mut daily,
                                        pomo: Pomodoro::Idle,
                                        sedentary_secs: 0.0,
                                        weather: &weather,
                                        clip_svc: &clip_svc,
                                        recent_otps: &[],
                                        media: None,
                                        lyrics: None,
                                        calendar: None,
                                        unreads: &[],
                                        active_bubble_kind: None,
                                        gesture_owns_click: false,
                                        is_top_fixed_mode: true,
                                        top_presents: true,
                                        placement,
                                        cursor_in_window: Some(target),
                                        pointer_pressed: pressed,
                                        pointer_down: pressed,
                                        dt_anim: 1.0 / 60.0,
                                        life_time: 1.1,
                                    },
                                );
                            },
                        );
                        assert!(
                            !click_out
                                .commands
                                .iter()
                                .any(|c| matches!(c, StageCommand::MediaControl(_))),
                            "无曲目时点击淡显控件不应发出播控指令: {:?}",
                            click_out.commands
                        );
                    }
                }

                let paused_media = MediaSnapshot {
                    title: "暂停测试曲".into(),
                    artist: "测试歌手".into(),
                    source: "cloudmusic.exe".into(),
                    playing: false,
                    has_timeline: true,
                    duration_secs: 180.0,
                    position_secs: 42.0,
                    ..Default::default()
                };
                let mut paused_frame = egui::FullOutput::default();
                for _ in 0..3 {
                    paused_frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            ..Default::default()
                        },
                        |ctx| {
                            let _ = panel.render_top_fixed(
                                ctx,
                                TopFixedPawInput {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip_svc,
                                    recent_otps: &[],
                                    media: Some(&paused_media),
                                    lyrics: None,
                                    calendar: None,
                                    unreads: &[],
                                    active_bubble_kind: None,
                                    gesture_owns_click: false,
                                    is_top_fixed_mode: true,
                                    top_presents: true,
                                    placement,
                                    cursor_in_window: None,
                                    pointer_pressed: false,
                                    pointer_down: false,
                                    dt_anim: 1.0 / 60.0,
                                    life_time: 1.2,
                                },
                            );
                        },
                    );
                }
                let active_theme = music_page_theme(skin_preset, active_desktop_skin(&ctx));
                let mut paused_flat = Vec::new();
                for clipped in &paused_frame.shapes {
                    flatten_shapes_rec(&clipped.shape, &mut paused_flat);
                }
                let active_play = paused_flat
                    .iter()
                    .find_map(|shape| match shape {
                        egui::Shape::Circle(circle)
                            if circle.fill == active_theme.accent
                                && (14.0..=18.5).contains(&circle.radius) =>
                        {
                            Some(circle.center)
                        }
                        _ => None,
                    })
                    .expect("暂停曲目应保留可交互播放钮");
                let mut resume_cmds = Vec::new();
                for pressed in [true, false] {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            events: pointer_button(active_play, pressed),
                            ..Default::default()
                        },
                        |ctx| {
                            let click_out = panel.render_top_fixed(
                                ctx,
                                TopFixedPawInput {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip_svc,
                                    recent_otps: &[],
                                    media: Some(&paused_media),
                                    lyrics: None,
                                    calendar: None,
                                    unreads: &[],
                                    active_bubble_kind: None,
                                    gesture_owns_click: false,
                                    is_top_fixed_mode: true,
                                    top_presents: true,
                                    placement,
                                    cursor_in_window: Some(active_play),
                                    pointer_pressed: pressed,
                                    pointer_down: pressed,
                                    dt_anim: 1.0 / 60.0,
                                    life_time: 1.3,
                                },
                            );
                            resume_cmds.extend(click_out.commands);
                        },
                    );
                }
                assert!(
                    resume_cmds
                        .iter()
                        .any(|c| matches!(c, StageCommand::MediaControl(MediaTransport::Toggle))),
                    "暂停曲目点击播放钮应能继续播放: {resume_cmds:?}"
                );
            }
        }
    }
}
