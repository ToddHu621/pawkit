//! 音乐控制、封面与歌词页。

mod controls;
mod karaoke;
#[cfg(test)]
mod tests;

use super::music_theme::{MusicEmptyTheme, MusicPageTheme, music_empty_theme, music_page_theme};
use super::*;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

use controls::{
    format_clean_artist_line, music_flat_pill, music_inline_action_btn, music_karaoke_lyric_text,
    music_lyric_text, music_lyric_toggle_btn, music_lyric_toggle_btn_dimmed, music_volume_button,
    music_volume_button_dimmed, paint_idle_play_btn, paint_idle_skip_btn, paint_music_cover_frame,
    paint_play_morph_btn, paint_single_line_karaoke_text, paint_single_line_text, paint_skip_btn,
    transport_cluster_layout,
};
use karaoke::karaoke_panel_colors;
#[cfg(test)]
use karaoke::TimedCaption;
#[allow(unused_imports)]
pub(super) use karaoke::{
    media_with_track_title, paint_capsule_caption, paint_music_caption, paint_music_wave,
    timed_caption, CapsuleLyricRoll,
};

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
                if cov_resp.hovered() {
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
                            (true, _) => src_label.clone(),
                            (false, true) => artist,
                            (false, false) => format!("{artist} · {src_label}"),
                        };
                        let avail_sources = super::active_media_sources(ctx);
                        let has_multi_sources = avail_sources.len() > 1
                            || body.settings.music_pinned_app.is_some();
                        let live_fft = if media.playing && !reduce_motion {
                            crate::shell::env_sense::live_spectrum_bands()
                        } else {
                            None
                        };
                        if !artist_line.is_empty() || has_multi_sources || live_fft.is_some() {
                            let (art_row, _) = ui.allocate_exact_size(
                                Vec2::new(info_w, 13.5 * s),
                                Sense::hover(),
                            );
                            let mut right_cursor = art_row.right();
                            if let Some(bands) = live_fft {
                                let bar_cnt = 12usize;
                                let eq_w = 34.0 * s;
                                let eq_h = 9.5 * s;
                                let eq_r = Rect::from_min_size(
                                    Pos2::new(
                                        right_cursor - eq_w,
                                        art_row.center().y - eq_h * 0.5,
                                    ),
                                    Vec2::new(eq_w, eq_h),
                                );
                                let step = eq_w / bar_cnt as f32;
                                for i in 0..bar_cnt {
                                    let band_idx = (i * 16) / bar_cnt;
                                    let lvl = bands[band_idx].clamp(0.08, 1.0);
                                    let bh = (eq_h * lvl).max(1.5 * s);
                                    let bx = eq_r.left() + i as f32 * step;
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(
                                            Pos2::new(bx, eq_r.bottom() - bh),
                                            Vec2::new((step * 0.62).max(1.2), bh),
                                        ),
                                        0.7 * s,
                                        theme.accent.gamma_multiply(0.85),
                                    );
                                }
                                right_cursor = eq_r.left() - 4.0 * s;
                                out.animating = true;
                            }
                            if has_multi_sources {
                                let pinned_now = body.settings.music_pinned_app.is_some();
                                let pill_txt = if pinned_now {
                                    "已锁定"
                                } else {
                                    "切源"
                                };
                                let pill_g = ui.painter().layout_no_wrap(
                                    pill_txt.to_owned(),
                                    tfont(Surface::Panel, TypeRole::Caption, s),
                                    if pinned_now { theme.accent } else { theme.text_secondary },
                                );
                                let pw = pill_g.size().x + 8.0 * s;
                                let pr = Rect::from_min_size(
                                    Pos2::new(right_cursor - pw, art_row.top()),
                                    Vec2::new(pw, art_row.height()),
                                );
                                let p_resp = ui
                                    .interact(pr, ui.id().with("music_source_switch"), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                if p_resp.hovered() || pinned_now {
                                    ui.painter().rect_filled(
                                        pr,
                                        4.0 * s,
                                        theme.accent.gamma_multiply(if pinned_now { 0.20 } else { 0.12 }),
                                    );
                                }
                                paint_crisp_galley(
                                    ui.painter(),
                                    pr.center() - pill_g.mesh_bounds.center().to_vec2(),
                                    pill_g,
                                    if pinned_now { theme.accent } else { theme.text_secondary },
                                );
                                if p_resp.clicked() {
                                    if pinned_now && avail_sources.len() <= 1 {
                                        out.commands
                                            .push(StageCommand::SetMusicPinnedSource(None));
                                    } else if !avail_sources.is_empty() {
                                        let cur_idx = avail_sources
                                            .iter()
                                            .position(|src| src.source.eq_ignore_ascii_case(&media.source))
                                            .unwrap_or(0);
                                        let next_idx = (cur_idx + 1) % avail_sources.len();
                                        let next_src = avail_sources[next_idx].source.clone();
                                        if pinned_now
                                            && body
                                                .settings
                                                .music_pinned_app
                                                .as_deref()
                                                .is_some_and(|p| p.eq_ignore_ascii_case(&next_src))
                                        {
                                            out.commands
                                                .push(StageCommand::SetMusicPinnedSource(None));
                                        } else {
                                            out.commands.push(StageCommand::SetMusicPinnedSource(
                                                Some(next_src),
                                            ));
                                        }
                                    }
                                } else if p_resp.secondary_clicked() && !media.source.trim().is_empty() {
                                    out.commands.push(StageCommand::ToggleMusicIgnoredSource(
                                        media.source.clone(),
                                    ));
                                }
                                right_cursor = pr.left() - 4.0 * s;
                            }
                            if !artist_line.is_empty() {
                                let text_w = (right_cursor - art_row.left()).max(24.0 * s);
                                let text_rect = Rect::from_min_size(
                                    art_row.min,
                                    Vec2::new(text_w, art_row.height()),
                                );
                                let g = super::tab_helpers::fit_single_line_galley(
                                    ui.painter(),
                                    &artist_line,
                                    tfont(Surface::Panel, TypeRole::Callout, s),
                                    theme.text_secondary,
                                    text_w,
                                );
                                paint_crisp_galley(
                                    &ui.painter().with_clip_rect(text_rect),
                                    Pos2::new(
                                        text_rect.left(),
                                        text_rect.center().y - g.mesh_bounds.center().y,
                                    ),
                                    g,
                                    theme.text_secondary,
                                );
                            }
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
                self.music_seek_preview = None;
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
                self.music_seek_preview = None;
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
                            self.music_seek_preview = None;
                            out.commands
                                .push(StageCommand::MediaControl(MediaTransport::Next));
                        } else if dx <= -24.0 * s {
                            self.music_seek_preview = None;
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
                now_inst + Duration::from_millis(2500),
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
