//! 猫旁模式（`BesideCat`）软垫渲染、展开面板壳体布局与右键菜单。

use super::*;
use crate::ui::theme::tfont_w;

pub(super) fn sphere_ambient_params(
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    settings: &Settings,
    bag: &PawBagSummary,
) -> (Option<(f32, bool)>, bool, Option<Color32>, PawBagIcon, bool) {
    let focus_frac = match pomo {
        Pomodoro::Focusing {
            total_secs,
            remaining,
        }
        | Pomodoro::Paused {
            total_secs,
            remaining,
        } => {
            let total = (total_secs as f32).max(1.0);
            Some((1.0 - (remaining as f32 / total).clamp(0.0, 1.0), false))
        }
        Pomodoro::Break { total_secs, remaining } | Pomodoro::BreakPaused { total_secs, remaining } => {
            let total = (total_secs as f32).max(1.0);
            Some((1.0 - (remaining as f32 / total).clamp(0.0, 1.0), true))
        }
        Pomodoro::Idle => None,
    };
    let music_playing = media.is_some_and(|m| m.playing)
        && settings.paw_music_bar_mode != PawMusicBarMode::Hidden;
    let bag_events = settings.paw_treasure_bag_events;
    let pending_accent = if bag_events {
        bag.items.first().map(|it| event_icon_colors(it.icon).0)
    } else {
        None
    };
    let bag_icon = if bag_events { bag.icon } else { PawBagIcon::Paw };
    let bag_dot = bag_events && bag.entry_shows_dot();
    (focus_frac, music_playing, pending_accent, bag_icon, bag_dot)
}

impl PawPanelState {
    /// 在主舞台（`BesideCat` 模式）渲染猫爪软垫、状态微环与展开面板。
    pub fn render_desktop_paw(
        &mut self,
        ctx: &egui::Context,
        input: PawDesktopInput<'_>,
    ) -> PawFrameOutput {
        let mut out = PawFrameOutput::default();
        let now_min = (input.now.hour() * 60 + input.now.minute()) as u16;
        let skin = resolve_effective_desktop_skin(
            ctx,
            input.settings,
            now_min,
            system_prefers_dark(ctx),
        );
        set_desktop_skin(ctx, skin);
        crate::ui::theme::set_active_paw_color(ctx, input.settings.effective_paw_color());

        if input.settings.paw_anchor_mode != PawAnchorMode::BesideCat || input.floating_owns_paw {
            self.last_paw_rect = None;
            self.last_bar_rect = None;
            return out;
        }

        let reduce_motion = input.settings.paw_reduce_motion;
        let stage_bounds = input.stage_bounds;
        let style = PawCushionStyle::from_preset(
            input.settings.paw_preset,
            input.settings.paw_custom_color,
        );

        let cur_track_key = input
            .media
            .map(|m| m.track_key())
            .unwrap_or_default();
        if cur_track_key != self.last_track_key {
            self.last_track_key = cur_track_key;
            self.lyrics_manual_scroll = false;
            self.music_seek_preview = None;
        }
        let mut bag = resolve_paw_bag_summary_with_reminders(
            input.settings,
            &input.daily.reminders,
            input.now,
            input.sedentary_secs,
            input.recent_otps,
            input.calendar,
            input.unreads,
            input.active_bubble_kind,
            self.open,
            false,
        );
        self.add_pending_notices(&mut bag, input.settings, input.now.timestamp());

        let paw_size = (38.0 * input.ui_s.min(1.15)).clamp(34.0, 44.0);
        let media_playing = input.media.is_some_and(|m| m.playing);
        let show_strip = should_show_music_strip(input.settings, media_playing, self.open);

        let layout_opt: Option<DesktopPawLayout> = if input.docked.is_none() {
            input.desktop_paw_layout
        } else {
            None
        };
        let _ = (input.cat_world_x, input.work_area_px);

        let anchor = input
            .dock_paw_anchor
            .unwrap_or_else(|| Pos2::new(input.cat_win_x, input.ground_in_win));
        let previous = self.beside_paw.filter(|p| p.dock == input.docked);
        let previous_center = previous.map(|p| anchor + p.offset_px / input.ppp);
        let scale_changed = previous.is_some_and(|p| (p.ppp - input.ppp).abs() > 0.001);
        let paw_center = compute_beside_paw_center(
            &input,
            layout_opt.as_ref(),
            paw_size,
            anchor,
            previous_center,
        );
        let mut placement_alpha = 0.0;
        if let Some(center) = paw_center {
            out.animating |= previous_center.is_some_and(|old| old.distance(center) > 0.04);
            let moved_far = previous_center.is_some_and(|old| old.distance(center) > 6.0);
            if moved_far && !reduce_motion && !scale_changed {
                // A forced relocation fades in at its safe position instead of crossing the cat.
                out.animating = true;
            } else {
                placement_alpha = previous.map_or(1.0, |p| p.alpha);
                out.animating |= step_anim(
                    &mut placement_alpha, 1.0, input.dt_anim, 18.0, reduce_motion,
                );
            }
            self.beside_paw = Some(BesidePawMotion {
                dock: input.docked,
                offset_px: (center - anchor) * input.ppp,
                ppp: input.ppp,
                alpha: placement_alpha,
            });
        } else {
            self.beside_paw = previous.map(|p| BesidePawMotion { alpha: 0.0, ..p });
        }
        let paw_rect = Rect::from_center_size(
            paw_center.unwrap_or(input.visible_cat_rect.center()),
            Vec2::splat(paw_size + 4.0),
        );

        let cursor_near_paw = paw_center.is_some() && input
            .cursor_in_window
            .is_some_and(|p| paw_rect.expand(16.0).contains(p));
        let cursor_in_last_panel = self.open
            && input
                .cursor_in_window
                .zip(self.last_panel_rect)
                .is_some_and(|(p, r)| r.expand(8.0).contains(p));
        let cursor_in_last_bar = input
            .cursor_in_window
            .zip(self.last_bar_rect)
            .is_some_and(|(p, r)| r.expand(6.0).contains(p));

        if input.hover_suppressed && !self.open {
            self.hover_grace = 0.0;
        } else if input.near_cat || cursor_near_paw || cursor_in_last_panel || cursor_in_last_bar {
            self.hover_grace = 0.40;
        } else {
            self.hover_grace = (self.hover_grace - input.dt_anim).max(0.0);
        }

        let paw_visible = match input.settings.paw_visibility {
            PawVisibility::Always => true,
            PawVisibility::NearHover => {
                self.open || self.bag_is_presenting || !bag.items.is_empty()
                    || input.near_cat
                    || cursor_near_paw
                    || self.hover_grace > 0.0
                    || bag.items.iter().any(PawBagPendingItem::is_messenger)
            }
            PawVisibility::Hidden => false,
        };
        if input.settings.paw_visibility == PawVisibility::Hidden {
            self.paw_alpha = 0.0;
            self.last_visibility = Some(PawVisibility::Hidden);
        } else if self.last_visibility != Some(input.settings.paw_visibility) {
            self.paw_alpha = if paw_visible { 1.0 } else { 0.0 };
            self.last_visibility = Some(input.settings.paw_visibility);
        } else {
            out.animating |= step_anim(
                &mut self.paw_alpha,
                if paw_visible { 1.0 } else { 0.0 },
                input.dt_anim,
                12.0,
                reduce_motion,
            );
        }

        let draw_alpha = self.paw_alpha * placement_alpha;
        if draw_alpha > 0.02 {
            self.last_paw_rect = Some(paw_rect);
            let paw_area = egui::Area::new(Id::new("peeko_paw_cushion_btn"))
                .order(Order::Middle)
                .fixed_pos(paw_rect.min)
                .default_size(paw_rect.size())
                .constrain_to(stage_bounds)
                .fade_in(false)
                .show(ctx, |ui| {
                    let (alloc_r, resp) =
                        ui.allocate_exact_size(paw_rect.size(), Sense::click_and_drag());
                    let hovered = resp.hovered()
                        || input
                            .cursor_in_window
                            .is_some_and(|p| alloc_r.expand(2.0).contains(p));
                    out.animating |= step_anim(
                        &mut self.hover_t,
                        if hovered { 1.0 } else { 0.0 },
                        input.dt_anim,
                        14.0,
                        reduce_motion,
                    );
                    if hovered {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let (mag_off, mag_anim) = magnetic_pull_offset(
                        ctx,
                        Id::new("peeko_mag_beside_paw"),
                        alloc_r.center(),
                        input
                            .cursor_in_window
                            .or_else(|| ctx.input(|i| i.pointer.hover_pos())),
                        paw_size * 0.92,
                        2.6,
                        reduce_motion,
                    );
                    out.animating |= mag_anim;
                    let draw_center = alloc_r.center() + mag_off;
                    let (focus_frac, music_playing, pending_accent, bag_icon, bag_dot) =
                        sphere_ambient_params(input.pomo, input.media, input.settings, &bag);
                    paint_sphere_ambient_status(
                        ui.painter(),
                        draw_center,
                        paw_size,
                        focus_frac,
                        music_playing,
                        input.life_time,
                        pending_accent.map(|color| skin.workbench_accent(color)),
                        draw_alpha,
                    );
                    if music_playing && !reduce_motion {
                        out.animating = true;
                    }
                    paint_treasure_bag_cushion(
                        ui.painter(),
                        draw_center,
                        paw_size,
                        &style,
                        self.hover_t,
                        self.open,
                        draw_alpha,
                        bag_icon,
                        bag_dot,
                    );
                    if self.pending_charge_ratio.is_some() || self.aiming_ring_active {
                        paint_sphere_charge_ring(
                            ui.painter(),
                            draw_center,
                            paw_size,
                            self.pending_charge_ratio.unwrap_or(1.0),
                            self.aiming_ring_active,
                            draw_alpha,
                        );
                    }
                    let (pri_pressed, sec_pressed) = ctx.input(|i| {
                        (
                            i.pointer.button_pressed(egui::PointerButton::Primary),
                            i.pointer.button_pressed(egui::PointerButton::Secondary),
                        )
                    });
                    if hovered || resp.is_pointer_button_down_on() {
                        if pri_pressed {
                            self.show_context_menu = false;
                            self.note_paw_orb_press(true);
                            out.paw_pressed_center_win = Some(alloc_r.center());
                            out.paw_pressed_kind = Some(PawPressKind::Primary);
                        } else if sec_pressed {
                            out.paw_pressed_center_win = Some(alloc_r.center());
                            out.paw_pressed_kind = Some(PawPressKind::Secondary);
                        }
                    }
                    if !input.gesture_owns_click && resp.secondary_clicked() {
                        self.show_context_menu = !self.show_context_menu;
                    }
                    if !input.gesture_owns_click && resp.clicked() {
                        self.show_context_menu = false;
                        self.toggle(input.settings.paw_default_tab);
                    }
                });
            let drawn = paw_area.response.rect.intersect(stage_bounds);
            if drawn.is_positive() {
                out.interactive_rects.push(drawn);
                self.last_paw_rect = Some(drawn);
            }
            if self.show_context_menu {
                if let Some(menu_r) = self.render_paw_context_menu(
                    ctx,
                    stage_bounds,
                    paw_rect,
                    false,
                    false,
                    bag.items.len(),
                    input.settings.paw_default_tab,
                    &mut out,
                ) {
                    out.interactive_rects.push(menu_r);
                }
            }
        } else {
            self.last_paw_rect = None;
            self.hover_t = 0.0;
        }

        let (_, bell_swing_rad, bell_anim) = self.step_notice_lifecycle(
            ctx,
            &bag,
            input.settings.paw_treasure_bag_events,
            input.dt_anim,
            self.hover_t > 0.1,
            false,
        );
        out.animating |= bell_anim;
        let _ = bell_swing_rad;

        // 非屏幕顶端模式（猫旁跟随）不挂载外围音乐简栏，保持纯净软垫球
        let _ = show_strip;
        self.last_bar_rect = None;

        // 展开态面板（二阶物理弹性展开 / 临界阻尼利落收起）
        out.animating |= step_spring_1d(
            &mut self.panel_t,
            &mut self.panel_vel,
            if self.open { 1.0 } else { 0.0 },
            input.dt_anim,
            if self.open {
                SpringPreset::PANEL_OPEN
            } else {
                SpringPreset::SNAPPY_EXIT
            },
            0.004,
            reduce_motion,
        );

        let mut close_now = false;
        let was_open = self.open;
        let enabled_tabs = input.settings.effective_paw_enabled_tabs();
        if self.open {
            if !enabled_tabs.contains(&self.active_tab)
                && !(self.opened_from_strip && self.active_tab == PawTab::Music)
                && self.temp_unlisted_tab != Some(self.active_tab)
            {
                self.active_tab = enabled_tabs[0];
            }
            let panel_sz = self.compute_adaptive_panel_size_for_bag_pt(
                input.settings,
                input.daily,
                input.now,
                input.pomo,
                input.weather,
                input.clip_svc,
                input.recent_otps,
                input.media,
                input.lyrics,
                input.calendar,
                bag.items.len(),
            );
            self.current_panel_size_pt = Some(panel_sz);
            let panel_w = panel_sz.x.min((stage_bounds.width() - 12.0).max(240.0));
            let panel_h = panel_sz.y.min((stage_bounds.height() - 14.0).max(128.0));
            let (anchor_pos, pivot) = choose_beside_panel_placement(
                stage_bounds,
                input.cat_rect,
                input.visible_cat_rect,
                paw_rect,
                layout_opt.as_ref(),
                input.cam_shift,
                panel_w,
                panel_h,
            );

            let body = PawPanelBodyData {
                now: input.now,
                settings: input.settings,
                daily: input.daily,
                pomo: input.pomo,
                sedentary_secs: input.sedentary_secs,
                weather: input.weather,
                clip_svc: input.clip_svc,
                recent_otps: input.recent_otps,
                media: input.media,
                lyrics: input.lyrics,
                calendar: input.calendar,
                bag: &bag,
                unreads_count: input.unreads.len(),
            };
            let panel_rect = self.render_panel_area(
                ctx,
                stage_bounds,
                anchor_pos,
                pivot,
                panel_w,
                panel_h,
                input.settings.stage_scale,
                &style,
                None,
                None,
                input.gesture_owns_click,
                body,
                &mut close_now,
                &mut out,
                None,
            );
            self.last_panel_rect = Some(panel_rect);
            out.interactive_rects
                .push(panel_rect.expand(2.0).intersect(stage_bounds));

            let temp_for_vp = self
                .temp_unlisted_tab
                .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
            let visual_pages = build_visual_pages(&enabled_tabs, temp_for_vp, self.active_tab);
            let total_pages = visual_pages.len() + self.plugin_panels.len();
            let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
            if !self.reminders_page_open && !out.editing_text && !ime_active && total_pages > 1 {
                if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                    self.step_workbench_page(&enabled_tabs, false, &mut out);
                } else if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                    self.step_workbench_page(&enabled_tabs, true, &mut out);
                }
            }
        } else {
            self.last_panel_rect = None;
        }

        let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
        if !self.open && self.notice_popover_open && !bag.items.is_empty() && self.last_paw_rect.is_some() {
            let stage_zoom = if cfg!(windows) && input.settings.stage_scale.is_finite() {
                input.settings.stage_scale.max(0.25)
            } else {
                1.0
            };
            // 锁定为 50% 缩放参考物理尺寸（1.18 * 0.50 = 0.59），随桌宠缩放不变化
            let popover_s = 0.59 / stage_zoom;
            self.last_popover_rect = self.render_collapsed_notice_popover(
                ctx, stage_bounds, paw_rect, &bag, input.settings.paw_default_tab,
                popover_s, &mut close_now, &mut out,
            );
            if let Some(rect) = self.last_popover_rect {
                out.interactive_rects.push(rect);
            }
            if !was_open
                && ((!ime_active && ctx.input(|i| i.key_pressed(Key::Escape)))
                    || (input.pointer_pressed && input.cursor_in_window.is_some_and(|pos| {
                        !paw_rect.contains(pos) && !self.last_popover_rect.is_some_and(|rect| rect.contains(pos))
                    })))
            {
                self.notice_popover_open = false;
            }
        } else {
            self.last_popover_rect = None;
        }

        // 点击面板、猫爪或音乐条外部空白或按 Esc 关闭
        if self.open {
            if close_now || (!ime_active && ctx.input(|i| i.key_pressed(Key::Escape))) {
                self.close();
                out.dismiss_press_latch = false;
            } else if !self.pinned_open && !ime_active && input.pointer_pressed {
                if let Some(cpos) = input.cursor_in_window {
                    let in_panel = self
                        .last_panel_rect
                        .is_some_and(|r| r.expand(8.0).contains(cpos));
                    let in_paw = self
                        .last_paw_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_bar = self
                        .last_bar_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    if !in_panel && !in_paw && !in_bar {
                        self.close();
                        out.dismiss_press_latch = true;
                    }
                }
            }
        }

        out.pointer_over_paw_ui = input.cursor_in_window.is_some_and(|cpos| {
            out.interactive_rects
                .iter()
                .any(|r| r.expand(3.0).contains(cpos))
        });

        out
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    fn render_music_strip_common(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        media: &MediaSnapshot,
        lyrics: Option<&LyricsSnapshot>,
        stage_bounds: Rect,
        paw_rect: Rect,
        cat_win_x: f32,
        suggested_rect: Option<Rect>,
        style: &PawCushionStyle,
        life_time: f32,
        ui_s: f32,
        top_fixed: bool,
    ) -> Option<Rect> {
        let s = ui_s.min(1.12);
        let single_line = settings.paw_music_bar_mode == PawMusicBarMode::SingleLineLyric;
        let timed = lyrics.filter(|_| settings.lyrics_enabled)
            .and_then(|lyrics| music_tab::timed_caption(lyrics, media));
        let (caption, phase) = timed.map_or((media.title.as_str(), None), |(text, phase)| (text, Some(phase)));
        let caption_font = tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s);

        let cover_tex = if single_line {
            None
        } else {
            self.ensure_cover_texture(ctx, Some(media))
        };

        let bar_h = if single_line { 24.0 * s } else { 28.0 * s };
        let max_w = (stage_bounds.width() - 12.0).clamp(110.0, (210.0 * s).max(110.0));
        let est_w = if let Some(sr) = suggested_rect {
            sr.width().clamp(100.0, max_w.max(100.0))
        } else {
            let text_width = ctx.fonts(|fonts| {
                fonts.layout_no_wrap(caption.to_owned(), caption_font.clone(), Color32::WHITE).size().x
            });
            let extra = if single_line { 34.0 } else { 59.0 };
            let minimum = if single_line { 96.0 } else { 124.0 };
            (text_width + extra * s).clamp((minimum * s).min(max_w), max_w)
        };

        let bar_pos = if let Some(sr) = suggested_rect {
            Pos2::new(
                sr.min.x.clamp(
                    stage_bounds.min.x + 4.0,
                    (stage_bounds.max.x - est_w - 4.0).max(stage_bounds.min.x + 4.0),
                ),
                sr.min.y.clamp(
                    stage_bounds.min.y + 4.0,
                    (stage_bounds.max.y - bar_h - 4.0).max(stage_bounds.min.y + 4.0),
                ),
            )
        } else if top_fixed {
            let right_x = paw_rect.right() + 6.0;
            let x = if right_x + est_w <= stage_bounds.max.x - 4.0 {
                right_x
            } else {
                (paw_rect.left() - 6.0 - est_w).max(stage_bounds.min.x + 4.0)
            };
            Pos2::new(x, (paw_rect.center().y - bar_h * 0.5).max(stage_bounds.min.y + 4.0))
        } else {
            // 优先放在猫爪外侧或右下角空白，绝不横跨进宝胸口/脸部交互区
            let right_room = stage_bounds.max.x - (paw_rect.right() + 6.0) - 4.0;
            let left_room = (paw_rect.left() - 6.0) - stage_bounds.min.x - 4.0;
            let (x, y) = if paw_rect.center().x >= cat_win_x && right_room >= 110.0 {
                (paw_rect.right() + 6.0, paw_rect.center().y - bar_h * 0.5)
            } else if paw_rect.center().x < cat_win_x && left_room >= 110.0 {
                (
                    paw_rect.left() - 6.0 - est_w.min(left_room),
                    paw_rect.center().y - bar_h * 0.5,
                )
            } else {
                let outer_x = if paw_rect.center().x >= cat_win_x {
                    (cat_win_x + 48.0).min(stage_bounds.max.x - est_w.min(140.0) - 6.0)
                } else {
                    (cat_win_x - 48.0 - est_w.min(140.0)).max(stage_bounds.min.x + 6.0)
                };
                let bar_y = (paw_rect.top() - bar_h - 4.0).max(stage_bounds.min.y + 6.0);
                (outer_x, bar_y)
            };
            Pos2::new(
                x.clamp(
                    stage_bounds.min.x + 6.0,
                    (stage_bounds.max.x - est_w - 6.0).max(stage_bounds.min.x + 6.0),
                ),
                y.clamp(
                    stage_bounds.min.y + 4.0,
                    (stage_bounds.max.y - bar_h - 4.0).max(stage_bounds.min.y + 4.0),
                ),
            )
        };

        let area_resp = egui::Area::new(Id::new(if top_fixed {
            "peeko_top_paw_music_strip"
        } else {
            "peeko_paw_music_strip"
        }))
        .order(Order::Middle)
        .fixed_pos(bar_pos)
        .default_size(Vec2::new(est_w, bar_h))
        .constrain_to(stage_bounds)
        .fade_in(false)
        .show(ctx, |ui| {
            let skin = active_desktop_skin(ctx);
            let rad = bar_h * 0.5;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(est_w, bar_h), Sense::click());
            let painter = ui.painter();
            soft_card_shadow(painter, rect, rad);
            let bg = if resp.hovered() {
                skin.surface_elevated
            } else {
                skin.surface_glass
            };
            painter.rect_filled(rect, rad, bg);
            painter.rect_stroke(
                rect,
                rad,
                Stroke::new(
                    1.1 * s,
                    if resp.hovered() {
                        style.accent_ring
                    } else {
                        skin.outer_border
                    },
                ),
                StrokeKind::Inside,
            );

            let mut text_left = rect.min.x + 10.0 * s;
            let text_right_pad = if single_line { 10.0 * s } else { 22.0 * s };

            if !single_line {
                let thumb_size = 19.0 * s;
                let thumb_r = Rect::from_center_size(
                    Pos2::new(rect.min.x + 5.0 * s + thumb_size * 0.5, rect.center().y),
                    Vec2::splat(thumb_size),
                );
                if let Some(tex) = &cover_tex {
                    painter.image(
                        tex.id(),
                        thumb_r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    painter.rect_stroke(
                        thumb_r,
                        5.0 * s,
                        Stroke::new((1.0_f32 * s).max(1.0_f32), skin.stage_border),
                        StrokeKind::Inside,
                    );
                } else {
                    painter.rect_filled(thumb_r, 5.0 * s, skin.sage_soft);
                    let g_note = painter.layout_no_wrap(
                        "♪".into(),
                        tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                        skin.sage,
                    );
                    paint_crisp_galley(
                        painter,
                        thumb_r.center() - g_note.size() * 0.5,
                        g_note,
                        skin.sage,
                    );
                }
                text_left = thumb_r.max.x + 6.0 * s;

                let eq_x = rect.max.x - 13.0 * s;
                for (i, phase) in [0.0f32, 1.6, 3.1].iter().enumerate() {
                    let h_frac = if settings.paw_reduce_motion {
                        0.65
                    } else {
                        0.35 + 0.55 * ((life_time * 5.2 + phase).sin() * 0.5 + 0.5)
                    };
                    let bh = (10.0 * s * h_frac).max(3.0 * s);
                    let bx = eq_x + (i as f32 - 1.0) * 3.5 * s;
                    painter.line_segment(
                        [
                            Pos2::new(bx, rect.center().y - bh * 0.5),
                            Pos2::new(bx, rect.center().y + bh * 0.5),
                        ],
                        Stroke::new(1.8 * s, style.accent_ring),
                    );
                }
            }

            if single_line {
                paint_beamed_note_glyph(painter, Pos2::new(text_left + 5.0 * s, rect.center().y), 10.0 * s, skin.caramel);
                text_left += 15.0 * s;
            }
            let text_box = Rect::from_min_size(
                Pos2::new(text_left, rect.min.y),
                Vec2::new((rect.right() - text_right_pad - text_left).max(0.0), rect.height()),
            );
            if music_tab::paint_music_caption(
                painter,
                Id::new("peeko_beside_music_caption"),
                text_box,
                caption,
                caption_font.clone(),
                skin.text_primary,
                settings.paw_reduce_motion,
                phase,
                false,
            ) {
                ctx.request_repaint();
            }

            if resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.open_with_tab(Some(PawTab::Music), settings.paw_default_tab);
            }
        });

        Some(area_resp.response.rect.intersect(stage_bounds))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_panel_area(
        &mut self,
        ctx: &egui::Context,
        stage_bounds: Rect,
        anchor_pos: Pos2,
        pivot: egui::Align2,
        panel_w: f32,
        panel_h: f32,
        stage_scale: f32,
        style: &PawCushionStyle,
        top_reveal: Option<TopPanelReveal>,
        top_drag_anchor: Option<Pos2>,
        gesture_owns_click: bool,
        mut body: PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
        preview_ui: Option<&mut egui::Ui>,
    ) -> Rect {
        let d_s = stage_ui_scale(stage_scale).min(1.08);
        let enabled_tabs = body.settings.effective_paw_enabled_tabs();
        if !body.settings.paw_treasure_bag_events && self.reminders_page_open {
            self.set_reminders_page(false);
        }
        if let Some(ref active_id) = self.active_plugin_id {
            if !self.plugin_panels.iter().any(|p| p.plugin_id == *active_id) {
                self.active_plugin_id = None;
            }
        }
        let temp_for_vp = self
            .temp_unlisted_tab
            .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
        let visual_pages = build_visual_pages(&enabled_tabs, temp_for_vp, self.active_tab);
        let total_pages = visual_pages.len() + self.plugin_panels.len();
        let has_multi_pages = !self.reminders_page_open && total_pages > 1;
        let music_page = !self.reminders_page_open
            && self.active_plugin_id.is_none()
            && self.active_tab == PawTab::Music;
        if music_page {
            body.media = music_tab::media_with_track_title(body.media);
        }

        let hdr_pad_x = (14.0 * d_s).round() as i8;
        let pad_top = (7.0 * d_s).round() as i8;
        let pad_bot = (if has_multi_pages {
            25.0 * d_s
        } else {
            7.5 * d_s
        })
        .round() as i8;
        let padding = egui::Margin {
            left: hdr_pad_x,
            right: hdr_pad_x,
            top: pad_top,
            bottom: pad_bot,
        };

        let enter_t = if body.settings.paw_reduce_motion {
            1.0
        } else {
            self.panel_t
        };
        let settle_dir = if pivot == egui::Align2::CENTER_BOTTOM {
            5.0 * d_s
        } else {
            -5.0 * d_s
        };
        let frosted_island = top_reveal.is_some();
        let notch_reveal = top_reveal.filter(|r| r.is_notch);
        let settled_anchor = if frosted_island {
            anchor_pos
        } else {
            anchor_pos + Vec2::new(0.0, settle_dir * (1.0 - enter_t))
        };
        let panel_interactive = preview_ui.is_none() && (!frosted_island || self.open);
        let mut visible_bounds = None;
        let mut overlay_panel_rect = Rect::NOTHING;
        let mut overlay_hdr_sep_y = 0.0_f32;
        let mut overlay_hovered_notice: Option<(PawBagPendingItem, Rect)> = None;

        // 专注完成进入休息瞬间：单次暖金边缘流光礼赞
        let is_focusing_now = matches!(body.pomo, Pomodoro::Focusing { .. });
        if self.last_pomo_focusing && matches!(body.pomo, Pomodoro::Break { .. }) {
            trigger_one_shot(ctx, Id::new("peeko_panel_border_beam"), 1.15);
        }
        self.last_pomo_focusing = is_focusing_now;

        set_active_drawer_scale(ctx, d_s);
        let skin = active_desktop_skin(ctx);
        let todo_theme = (!self.reminders_page_open
            && self.active_plugin_id.is_none()
            && self.active_tab == PawTab::Todo)
            .then(|| todo_theme::todo_page_theme(body.settings.desktop_skin, skin));
        crate::ui::theme::set_active_paw_color(ctx, body.settings.effective_paw_color());
        let is_preview = preview_ui.is_some();
        let mut draw_panel = |ui: &mut egui::Ui| {
            apply_base_text_styles(ui.style_mut(), d_s);
            let visuals = ui.visuals_mut();
            visuals.dark_mode = skin.is_dark;
            visuals.override_text_color = Some(skin.text_primary);
            visuals.extreme_bg_color = skin.stage_card;
            visuals.selection.bg_fill =
                mix_rgb(skin.stage_card, skin.text_primary, if skin.is_dark { 0.19 } else { 0.12 });
            visuals.selection.stroke.color =
                ensure_contrast_over(skin.text_primary, visuals.selection.bg_fill, 4.5);
            ui.spacing_mut().item_spacing = Vec2::new(4.5 * d_s, 3.0 * d_s);
            ui.spacing_mut().button_padding = Vec2::new(7.0 * d_s, 3.0 * d_s);
            ui.set_width(panel_w);
            ui.set_max_width(panel_w);
            ui.set_max_height(panel_h);

            let bg_painter = if is_preview {
                ctx.layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect())
            } else if frosted_island {
                ctx.layer_painter(ui.layer_id()).with_clip_rect(stage_bounds)
            } else {
                ui.painter().clone()
            };
            let shadow_slot = reserve_card_shadow(&bg_painter);
            let surface_slot = bg_painter.add(egui::Shape::Noop);
            if let Some(reveal) = top_reveal {
                if reveal.progress < 1.0 {
                    let target = Rect::from_min_size(
                        ui.min_rect().min,
                        Vec2::new(panel_w, panel_h),
                    );
                    ui.set_clip_rect(ui.clip_rect().intersect(reveal.bounds(target)));
                    let content_alpha = ((reveal.progress - 0.22) / 0.60).clamp(0.0, 1.0);
                    ui.multiply_opacity(content_alpha);
                }
            }
            let rad = if notch_reveal.is_some() {
                (crate::ui::notch_shape::NOTCH_EXPANDED_RADIUS * d_s).min(panel_h * 0.45)
            } else {
                20.0 * d_s
            };
            let frame = egui::Frame::NONE
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .corner_radius(rad)
                .inner_margin(padding);
            let frame_margin = frame.total_margin();

            let mut hdr_sep_y = 0.0_f32;
            let mut hdr_zones = workbench::WorkbenchHeaderZones {
                controls: Vec::new(),
                paw_orb: Rect::NOTHING,
                hovered_notice: None,
            };
            let inner = frame.show(ui, |ui| {
                let header_w = (panel_w - (hdr_pad_x as f32) * 2.0).max(160.0);
                ui.set_width(header_w);
                ui.set_max_width(header_w);

                let top_before_hdr = ui.cursor().top();
                let reminders_page = self.reminders_page_open;
                hdr_zones = self.render_workbench_header(
                    ui,
                    &enabled_tabs,
                    &mut body,
                    style,
                    top_drag_anchor.is_some(),
                    gesture_owns_click,
                    close_now,
                    out,
                );
                hdr_sep_y = ui.cursor().top() + 2.5 * d_s;
                if let Some(theme) = todo_theme {
                    let date = body.now.date_naive();
                    if self.todo_composer != TodoComposer::Closed
                        || !body.daily.todos.iter().any(|task| task.scheduled_on(date))
                    {
                        ui.painter().hline(ui.max_rect().x_range(), hdr_sep_y, Stroke::new(0.65 * d_s, theme.divider));
                    }
                }
                ui.add_space(3.5 * d_s);

                let measured_tab = self.active_tab;
                let plugin_page = !reminders_page && self.active_plugin_id.is_some();
                let clipboard_page =
                    !reminders_page && !plugin_page && measured_tab == PawTab::Clipboard;
                let stock_page =
                    !reminders_page && !plugin_page && measured_tab == PawTab::Stock;
                let toolbox_page =
                    !reminders_page && !plugin_page && measured_tab == PawTab::Toolbox;
                let fixed_height = ui.cursor().top() - top_before_hdr
                    + frame_margin.top
                    + frame_margin.bottom;
                let max_scroll_h = (panel_h - fixed_height).max(1.0);

                let chevron_pad = if !reminders_page && total_pages > 1 {
                    if panel_w >= 380.0 {
                        36.0 * d_s
                    } else {
                        25.0 * d_s
                    }
                } else {
                    14.0 * d_s
                };
                let extra_body_x = (chevron_pad - hdr_pad_x as f32).max(0.0);
                let body_w = (header_w - extra_body_x * 2.0).max(140.0);

                ui.spacing_mut().item_spacing.y = 0.0;
                let (body_band_rect, _) = ui.allocate_exact_size(
                    Vec2::new(header_w, max_scroll_h),
                    Sense::hover(),
                );
                let body_slot_rect = Rect::from_min_size(
                    Pos2::new(body_band_rect.min.x + extra_body_x, body_band_rect.min.y),
                    Vec2::new(body_w, max_scroll_h),
                );
                let mut body_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_slot_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                body_ui.spacing_mut().item_spacing = Vec2::new(4.5 * d_s, 3.0 * d_s);
                body_ui.spacing_mut().button_padding = Vec2::new(7.0 * d_s, 3.0 * d_s);
                if clipboard_page || plugin_page || stock_page || toolbox_page {
                    body_ui.spacing_mut().scroll.bar_width = 3.0 * d_s;
                }

                super::clear_panel_wheel_owned(ctx);
                let measure_eligible = !is_preview
                    && !reminders_page
                    && !self.reminders_page_open
                    && self.active_plugin_id.is_none();
                let pre_substate = if measure_eligible {
                    let pre_layout_key =
                        Self::panel_measure_layout_key(body.settings, has_multi_pages);
                    if self.measured_panel_layout_key != Some(pre_layout_key) {
                        self.measured_panel_layout_key = Some(pre_layout_key);
                        self.measured_tab_panel_h_cache.clear();
                        self.measured_tab_panel_h = None;
                    }
                    let pre_bucket = self.item_count_bucket_for_tab(
                        body.settings,
                        body.daily,
                        body.now.date_naive(),
                        body.clip_svc,
                        body.recent_otps,
                    );
                    let sub = self.tab_size_substate(
                        body.settings,
                        body.media.is_some(),
                        pre_bucket,
                    );
                    let seeded = self
                        .measured_tab_panel_h_cache
                        .get(&(measured_tab, sub))
                        .copied()
                        .unwrap_or(0.0);
                    self.measured_tab_panel_h = Some((measured_tab, sub, seeded));
                    Some(sub)
                } else {
                    None
                };
                if !is_preview
                    && self.open
                    && !reminders_page
                    && !self.reminders_page_open
                    && self.active_plugin_id.is_none()
                    && self.active_tab == PawTab::AiQuota
                {
                    match self.effective_ai_subtab(body.settings) {
                        AiSubTab::Quota => self.acknowledge_active_ai_low_quota(body.settings),
                        AiSubTab::Sessions => self.acknowledge_completed_ai_sessions(),
                    }
                }
                let natural_body_h = if plugin_page || stock_page || toolbox_page {
                    if stock_page || toolbox_page {
                        body_ui.set_clip_rect(
                            body_ui
                                .clip_rect()
                                .intersect(body_slot_rect.expand2(Vec2::new(2.0 * d_s, 1.0 * d_s))),
                        );
                    }
                    let offset = self.render_active_tab_body(
                        &mut body_ui,
                        ctx,
                        &mut body,
                        style,
                        reminders_page,
                        close_now,
                        out,
                        body_w,
                        d_s,
                    );
                    (stock_page || toolbox_page)
                        .then(|| (body_ui.min_rect().height() - offset).max(0.0))
                } else {
                    let scroll_out = egui::ScrollArea::vertical()
                        .id_salt((
                            "peeko_paw_body_scroll",
                            measured_tab as u8,
                            reminders_page,
                            clipboard_page.then_some(self.clipboard_tab.filter),
                        ))
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .max_width(body_w)
                        .max_height(max_scroll_h)
                        .min_scrolled_height(0.0)
                        .auto_shrink([false, true])
                        .show(&mut body_ui, |ui| {
                            let offset = self.render_active_tab_body(
                                ui,
                                ctx,
                                &mut body,
                                style,
                                reminders_page,
                                close_now,
                                out,
                                body_w,
                                d_s,
                            );
                            let bottom_space = if has_multi_pages
                                || (measured_tab == PawTab::Music && !reminders_page)
                            {
                                0.0
                            } else {
                                2.0
                            };
                            ui.add_space(bottom_space * d_s);
                            offset
                        });
                    if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                        && ui.rect_contains_pointer(scroll_out.inner_rect)
                    {
                        super::mark_panel_wheel_owned(ctx);
                    }
                    Some((scroll_out.content_size.y - scroll_out.inner).max(0.0))
                };
                if let Some(natural_body_h) = natural_body_h {
                    if !is_preview
                        && !reminders_page
                        && !self.reminders_page_open
                        && self.active_plugin_id.is_none()
                        && measured_tab == self.active_tab
                    {
                        let invalidated_during_body = self.measured_tab_panel_h.is_none();
                        let item_bucket = self.item_count_bucket_for_tab(
                            body.settings,
                            body.daily,
                            body.now.date_naive(),
                            body.clip_svc,
                            body.recent_otps,
                        );
                        let cur_substate = self.tab_size_substate(
                            body.settings,
                            body.media.is_some(),
                            item_bucket,
                        );
                        if invalidated_during_body {
                            self.invalidate_tab_measured_height(measured_tab);
                            out.animating = true;
                        } else if pre_substate == Some(cur_substate) {
                            let measured_h = (fixed_height + natural_body_h) / d_s;
                            let previous_h = self
                                .measured_tab_panel_h_cache
                                .get(&(measured_tab, cur_substate))
                                .copied();
                            if previous_h.is_none_or(|height| (measured_h - height).abs() > 0.65) {
                                self.measured_tab_panel_h_cache
                                    .insert((measured_tab, cur_substate), measured_h);
                                self.measured_tab_panel_h =
                                    Some((measured_tab, cur_substate, measured_h));
                                if (measured_h * d_s - panel_h) > 1.2 {
                                    out.animating = true;
                                }
                            }
                        } else {
                            self.measured_tab_panel_h = None;
                            out.animating = true;
                        }
                    }
                }
            });
            let panel_rect = inner.response.rect;
            overlay_panel_rect = panel_rect;
            overlay_hdr_sep_y = hdr_sep_y;
            overlay_hovered_notice = hdr_zones.hovered_notice.take();

            let active_ai_provider = if super::ai_quota_is_active(body.settings) {
                let enabled_accs = body.settings.ai_quota.enabled_accounts();
                enabled_accs
                    .iter()
                    .find(|a| a.id == body.settings.ai_quota.selected_account_id)
                    .or_else(|| enabled_accs.first())
                    .map(|a| a.provider)
            } else {
                None
            };
            let _ = self.render_workbench_pager_chrome(
                ui,
                panel_rect,
                hdr_sep_y,
                &enabled_tabs,
                &visual_pages,
                active_ai_provider,
                panel_interactive,
                body.settings.paw_reduce_motion,
                d_s,
                out,
            );

            // 顶栏/任务栏灵动岛展开态：严格仅允许按住左上角百宝袋球拖动 / 弹射 / 双击显隐 / 右键菜单
            let _ = hdr_zones.controls.len();
            if top_drag_anchor.is_some() && panel_interactive {
                let (raw_ptr_pos, pri_pressed, pri_down, pri_released, sec_pressed, sec_released) =
                    ctx.input(|i| {
                        (
                            i.pointer
                                .interact_pos()
                                .or_else(|| i.pointer.hover_pos())
                                .or(self.last_top_cursor_in_window),
                            i.pointer.button_pressed(egui::PointerButton::Primary),
                            i.pointer.primary_down(),
                            i.pointer.button_released(egui::PointerButton::Primary),
                            i.pointer.button_pressed(egui::PointerButton::Secondary),
                            i.pointer.button_released(egui::PointerButton::Secondary),
                        )
                    });
                let ptr_pos = raw_ptr_pos.filter(|pos| stage_bounds.expand(2.0).contains(*pos));
                let over_paw_orb = hdr_zones.paw_orb.is_positive()
                    && ptr_pos.is_some_and(|p| hdr_zones.paw_orb.expand(3.5 * d_s).contains(p));

                if over_paw_orb {
                    ctx.set_cursor_icon(if pri_down {
                        CursorIcon::Grabbing
                    } else {
                        CursorIcon::Grab
                    });
                    if pri_pressed {
                        self.show_context_menu = false;
                        self.note_paw_orb_press(true);
                        out.paw_pressed_center_win = Some(hdr_zones.paw_orb.center());
                        out.paw_pressed_kind = Some(PawPressKind::Primary);
                    } else if sec_pressed {
                        out.paw_pressed_center_win = Some(hdr_zones.paw_orb.center());
                        out.paw_pressed_kind = Some(PawPressKind::Secondary);
                    }
                    if pri_released && !gesture_owns_click && out.paw_pressed_center_win.is_none()
                        && self.consume_paw_orb_double_click() {
                            out.commands.push(StageCommand::TogglePureCapsuleMode);
                        }
                    if sec_released && !gesture_owns_click {
                        self.show_context_menu = !self.show_context_menu;
                    }
                } else if pri_pressed {
                    self.note_paw_orb_press(false);
                }
            }

            if let Some(beam_p) = poll_one_shot(
                ctx,
                Id::new("peeko_panel_border_beam"),
                body.settings.paw_reduce_motion,
            ) {
                let beam_ink = skin.workbench_accent(skin.caramel);
                if let Some(nr) = notch_reveal {
                    let pts = crate::ui::notch_shape::notch_outline(
                        panel_rect,
                        nr.notch_flare,
                        nr.notch_flare_h,
                        rad,
                    );
                    if pts.len() >= 2 {
                        let env = (1.0 - (beam_p - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                        bg_painter.add(egui::Shape::line(
                            pts,
                            Stroke::new(1.75 * d_s, beam_ink.gamma_multiply(env)),
                        ));
                    }
                } else {
                    paint_border_beam(
                        ui.painter(),
                        panel_rect,
                        rad,
                        beam_p,
                        beam_ink,
                        1.75 * d_s,
                    );
                }
                out.animating = true;
            }
            let (outline, outline_radius) = if let Some(reveal) = top_reveal {
                let outline = reveal.bounds(panel_rect);
                let radius = reveal.radius(rad);
                visible_bounds = Some(outline);
                (outline, radius)
            } else {
                visible_bounds = Some(panel_rect);
                (panel_rect, rad)
            };
            let mut render_skin = skin;
            if is_preview {
                render_skin.uses_backdrop_blur = false;
            }
            if render_skin.is_fluid_cloud {
                if !is_preview && render_skin.uses_backdrop_blur {
                    if let Some(nr) = notch_reveal {
                        crate::ui::theme::record_notch_glass_blur_pieces(
                            ctx,
                            outline,
                            nr.notch_flare,
                            nr.notch_flare_h,
                            outline_radius,
                        );
                    } else {
                        crate::ui::theme::record_glass_blur_piece(ctx, outline, outline_radius);
                    }
                }
                let live_blur = !is_preview
                    && render_skin.uses_backdrop_blur
                    && crate::ui::theme::has_live_glass_blur(ctx);
                let now_time = ctx.input(|i| i.time);
                let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
                let cursor_pos =
                    ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));
                let local_cursor = cursor_pos
                    .filter(|p| outline.contains(*p))
                    .map(|p| (p.x - outline.min.x, p.y - outline.min.y));
                let on_music_tab = !self.reminders_page_open
                    && self.active_plugin_id.is_none()
                    && self.active_tab == PawTab::Music;
                let tint_rgb = resolve_fluid_cloud_tint(
                    ctx,
                    music_tab::media_with_track_title(body.media),
                    on_music_tab,
                );
                let clear_seek = !self.open || !on_music_tab || body.media.is_none();
                let shade = |fc: &mut crate::ui::island_paint::FluidCloud| {
                    fc.set_tint(tint_rgb);
                    fc.set_cursor(local_cursor);
                    if clear_seek {
                        fc.set_seek(None, 0.0);
                    }
                    fc.set_opacity_override(
                        (skin.custom_opacity || !skin.uses_backdrop_blur)
                            .then(|| f32::from(skin.surface_glass.a()) / 255.0),
                    );
                    fc.advance(now_time, dt);
                    let anim = fc.animating();
                    let shape = if let Some(nr) = notch_reveal {
                        fc.build_shaded_notch_mesh_ex(
                            outline,
                            nr.notch_flare,
                            nr.notch_flare_h,
                            outline_radius,
                            enter_t,
                            1.0,
                            ctx.pixels_per_point(),
                            live_blur,
                        )
                    } else {
                        fc.build_shaded_shell_mesh_ex(
                            outline,
                            outline_radius,
                            enter_t,
                            1.0,
                            ctx.pixels_per_point(),
                            live_blur,
                        )
                    };
                    (shape, anim)
                };
                let (mesh_shape, fc_anim) = if is_preview {
                    shade(&mut crate::ui::island_paint::FluidCloud::new())
                } else {
                    crate::ui::island_paint::with_active_fluid_cloud(ctx, shade)
                };
                bg_painter.set(surface_slot, mesh_shape);
                if !body.settings.paw_reduce_motion {
                    out.animating |= fc_anim;
                }
            } else if skin.is_liquid_glass {
                let cursor_pos = if is_preview {
                    None
                } else {
                    ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()))
                };
                let pressed_in_panel = !is_preview
                    && cursor_pos.is_some_and(|p| outline.contains(p))
                    && ctx.input(|i| i.pointer.primary_down());
                let shine_key = (self.active_tab as u8, self.reminders_page_open, self.active_plugin_id.clone());
                let prev_shine_id = Id::new("peeko_ios26_panel_shine_key");
                let prev_key = ctx.data(|d| d.get_temp::<(u8, bool, Option<String>)>(prev_shine_id));
                let trigger_shine = !is_preview
                    && !body.settings.paw_reduce_motion
                    && (prev_key.as_ref() != Some(&shine_key) || (enter_t > 0.05 && enter_t < 0.22));
                if !is_preview {
                    ctx.data_mut(|d| d.insert_temp(prev_shine_id, shine_key));
                }
                let (light, lg_anim) = if is_preview {
                    (crate::ui::theme::LiquidGlassLightState::default(), false)
                } else {
                    crate::ui::theme::step_liquid_glass_dynamics(
                        ctx,
                        "main_panel",
                        outline,
                        cursor_pos,
                        pressed_in_panel,
                        trigger_shine,
                        body.settings.paw_reduce_motion,
                    )
                };
                let shell_shapes = if let Some(nr) = notch_reveal {
                    crate::ui::theme::build_live_notch_shell_shapes_with_light(
                        ctx,
                        outline,
                        nr.notch_flare,
                        nr.notch_flare_h,
                        outline_radius,
                        &render_skin,
                        d_s,
                        1.0,
                        light,
                    )
                } else {
                    crate::ui::theme::build_live_liquid_glass_shell_shapes_with_light(
                        ctx,
                        outline,
                        outline_radius,
                        &render_skin,
                        d_s,
                        1.0,
                        light,
                    )
                };
                bg_painter.set(surface_slot, egui::Shape::Vec(shell_shapes));
                if !body.settings.paw_reduce_motion {
                    out.animating |= lg_anim;
                }
            } else {
                let shell_shapes = if let Some(nr) = notch_reveal {
                    crate::ui::theme::build_live_notch_shell_shapes(
                        ctx,
                        outline,
                        nr.notch_flare,
                        nr.notch_flare_h,
                        outline_radius,
                        &render_skin,
                        d_s,
                        1.0,
                    )
                } else {
                    build_live_liquid_glass_shell_shapes(
                        ctx,
                        outline,
                        outline_radius,
                        &render_skin,
                        d_s,
                        1.0,
                    )
                };
                bg_painter.set(surface_slot, egui::Shape::Vec(shell_shapes));
            }
            paint_desktop_panel_decor(&bg_painter, outline, outline_radius, enter_t, &skin, d_s);
            if !(skin.is_borderless_black && enter_t <= 0.1) {
                if let Some(nr) = notch_reveal {
                    let strength = if skin.is_liquid_glass {
                        0.55
                    } else if skin.is_dark {
                        0.85
                    } else {
                        0.72
                    };
                    crate::ui::theme::commit_notch_shadow(
                        &bg_painter,
                        shadow_slot,
                        outline,
                        nr.notch_flare,
                        nr.notch_flare_h,
                        outline_radius,
                        strength,
                    );
                } else {
                    commit_card_shadow(&bg_painter, shadow_slot, outline, outline_radius);
                }
            }
            if let Some(nr) = notch_reveal {
                if !is_preview && nr.notch_flare > 0.05 {
                    let ear_rect = crate::ui::notch_shape::notch_ear_visual_rect(
                        outline,
                        nr.notch_flare,
                        nr.notch_flare_h,
                    )
                    .intersect(stage_bounds);
                    if ear_rect.is_positive() {
                        out.visual_extra_rects.push(ear_rect);
                    }
                }
            }
        };
        let fallback_rect = if let Some(ui) = preview_ui {
            draw_panel(ui);
            ui.min_rect()
        } else {
            let align_factor = |a: egui::Align| match a {
                egui::Align::Min => 0.0,
                egui::Align::Center => 0.5,
                egui::Align::Max => 1.0,
            };
            let constrain = if notch_reveal.is_some() {
                let max_h_pad = ((stage_bounds.width() - panel_w) * 0.5).max(0.0);
                let h_pad = (crate::ui::notch_shape::NOTCH_EXPANDED_FLARE + 6.0).min(max_h_pad);
                Rect::from_min_max(
                    Pos2::new(stage_bounds.min.x + h_pad, stage_bounds.min.y),
                    Pos2::new(stage_bounds.max.x - h_pad, stage_bounds.max.y - 4.0),
                )
            } else {
                stage_bounds.shrink(4.0)
            };
            let panel_top_left = Pos2::new(
                (settled_anchor.x - align_factor(pivot.x()) * panel_w)
                    .clamp(constrain.min.x, (constrain.max.x - panel_w).max(constrain.min.x)),
                (settled_anchor.y - align_factor(pivot.y()) * panel_h)
                    .clamp(constrain.min.y, (constrain.max.y - panel_h).max(constrain.min.y)),
            );
            egui::Area::new(Id::new("peeko_paw_main_panel"))
                .order(Order::Foreground)
                .pivot(egui::Align2::LEFT_TOP)
                .fixed_pos(panel_top_left)
                .default_size(Vec2::new(panel_w, panel_h))
                .constrain_to(constrain)
                .constrain(false)
                .interactable(panel_interactive)
                .fade_in(false)
                .show(ctx, draw_panel)
                .response
                .rect
        };
        if !is_preview && panel_interactive && self.open && overlay_panel_rect.is_positive() {
            self.render_header_notice_hover_pill(
                ctx,
                overlay_panel_rect,
                overlay_hdr_sep_y,
                &body,
                overlay_hovered_notice.as_ref(),
                d_s,
            );
        }
        set_active_drawer_scale(ctx, 1.0);
        visible_bounds.unwrap_or(fallback_rect)
    }

    /// Read-only rendering of the real page body and workbench for preview regression tests.
    #[cfg(test)]
    pub(crate) fn render_settings_preview(
        &mut self,
        ui: &mut egui::Ui,
        now: DateTime<Local>,
        settings: &Settings,
        daily: &mut DailyState,
        weather: &WeatherPairSnapshot,
        clip_svc: &SafeClipboardService,
    ) {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        let style = PawCushionStyle::from_paw_color(settings.effective_paw_color());
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let body = PawPanelBodyData {
            now, settings, daily, pomo: Pomodoro::Idle, sedentary_secs: 0.0,
            weather, clip_svc, recent_otps: &[], media: None, lyrics: None,
            calendar: None, bag: &bag, unreads_count: 0,
        };
        let _ = self.render_panel_area(
            &ctx, rect, rect.min, egui::Align2::LEFT_TOP, rect.width(), rect.height(),
            1.0, &style, None, None, false, body, &mut false, &mut PawFrameOutput::default(),
            Some(ui),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_active_tab_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        body: &mut PawPanelBodyData<'_>,
        style: &PawCushionStyle,
        reminders_page: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
        body_w: f32,
        d_s: f32,
    ) -> f32 {
        ui.set_min_width(body_w);
        ui.set_width(body_w);
        ui.set_max_width(body_w);
        ui.add_space(1.0 * d_s);
        if reminders_page {
            self.render_reminders_page(ui, body.bag, close_now, out, d_s);
            return 0.0;
        }

        if let Some(plugin_id) = self.active_plugin_id.as_deref() {
            if let Some(idx) = self
                .plugin_panels
                .iter()
                .position(|p| p.plugin_id == plugin_id)
            {
                let skin = active_desktop_skin(ctx);
                let snap = &self.plugin_panels[idx];
                let scroll_h = ui.available_height().max(40.0);
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("peeko_plugin_tab_scroll", snap.plugin_id.as_str()))
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .max_width(body_w)
                    .max_height(scroll_h)
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_min_width(body_w);
                        ui.set_width(body_w);
                        ui.set_max_width(body_w);
                        plugin_tab::render_plugin_widget_tree(
                            ui,
                            &skin,
                            &snap.plugin_id,
                            &snap.tree,
                            &snap.status_text,
                            d_s,
                            &mut out.commands,
                        );
                    });
                if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                    && ui.rect_contains_pointer(scroll_out.inner_rect)
                {
                    super::mark_panel_wheel_owned(ctx);
                }
                return 0.0;
            } else {
                self.active_plugin_id = None;
            }
        }

        let reduce_motion = body.settings.paw_reduce_motion;
        let stagger_key = (self.open_generation << 16) ^ self.active_tab as u64;
        let (stagger_elapsed, stagger_anim) = step_stagger_group(
            ctx,
            ui.id().with("peeko_paw_tab_stagger"),
            stagger_key,
            1,
            reduce_motion,
        );
        out.animating |= stagger_anim;

        stagger_item_scope(
            ui,
            stagger_elapsed,
            0,
            3.6 * d_s,
            reduce_motion,
            |ui| match self.active_tab {
                PawTab::Music => self.render_tab_music(ui, ctx, body, style, out),
                PawTab::Todo => out.editing_text |= self.render_tab_todo(ui, body),
                PawTab::Water => self.render_tab_water(ui, body, out),
                PawTab::Focus => self.render_tab_focus(ui, body, out),
                PawTab::Sedentary => self.render_tab_sedentary(ui, body, out),
                PawTab::Weather => self.render_tab_weather(ui, body, close_now, out),
                PawTab::Calendar => self.render_tab_calendar(ui, body, close_now, out),
                PawTab::Shelf => self.render_tab_shelf(ui, body, close_now, out),
                PawTab::Clipboard => {
                    self.render_tab_clipboard(ui, body, close_now, out);
                }
                PawTab::Mail => self.render_tab_mail(ui, body, close_now, out),
                PawTab::AiQuota => match self.effective_ai_subtab(body.settings) {
                    AiSubTab::Quota => self.render_tab_ai_quota(ui, body, close_now, out),
                    AiSubTab::Sessions => self.render_tab_ai_sessions(ui, body, close_now, out),
                },
                PawTab::Care => self.render_tab_care(ui, body, out),
                PawTab::Wireless => self.render_tab_wireless(ui, body, out),
                PawTab::Stock => out.editing_text |= self.render_tab_stock(ui, body, out),
                PawTab::Perf => self.render_tab_perf(ui, body, out),
                PawTab::Toolbox => out.editing_text |= self.render_tab_toolbox(ui, body, out),
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_paw_context_menu(
        &mut self,
        ctx: &egui::Context,
        stage_bounds: Rect,
        paw_rect: Rect,
        is_floating: bool,
        is_top_fixed: bool,
        bag_count: usize,
        default_tab: PawTab,
        out: &mut PawFrameOutput,
    ) -> Option<Rect> {
        let s = active_drawer_scale(ctx);
        let skin = active_desktop_skin(ctx);
        let menu_w = 138.0 * s;
        let prefer_below = paw_rect.bottom() + 86.0 <= stage_bounds.max.y;
        let anchor_y = if prefer_below {
            (paw_rect.bottom() + 4.0)
                .min((stage_bounds.max.y - 88.0).max(stage_bounds.min.y + 4.0))
        } else {
            (paw_rect.top() - 4.0).max(88.0)
        };
        let anchor_x = paw_rect
            .center()
            .x
            .clamp(menu_w * 0.5 + 4.0, (stage_bounds.max.x - menu_w * 0.5 - 4.0).max(menu_w * 0.5 + 4.0));
        let pivot = if prefer_below {
            egui::Align2::CENTER_TOP
        } else {
            egui::Align2::CENTER_BOTTOM
        };
        let area_resp = egui::Area::new(Id::new("peeko_paw_ctx_menu"))
            .order(Order::Tooltip)
            .pivot(pivot)
            .fixed_pos(Pos2::new(anchor_x, anchor_y))
            .constrain_to(stage_bounds.shrink(2.0))
            .fade_in(false)
            .show(ctx, |ui| {
                let bg = ui.painter().clone();
                let shadow_slot = reserve_card_shadow(&bg);
                let surface_slot = bg.add(egui::Shape::Noop);
                let frame = egui::Frame::NONE
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(11.0 * s)
                    .inner_margin(egui::Margin::symmetric(6, 5));
                let inner = frame.show(ui, |ui| {
                    ui.set_width(menu_w - 14.0);
                    ui.spacing_mut().item_spacing.y = 3.0 * s;
                    let _ = bag_count;
                    if is_floating
                        && chip_button(ui, "回到进宝身边", false).clicked() {
                            self.show_context_menu = false;
                            out.commands.push(StageCommand::ReturnPawToCat);
                        }
                    if !is_top_fixed
                        && chip_button(ui, "固定到屏幕顶部", false).clicked() {
                            self.show_context_menu = false;
                            out.commands.push(StageCommand::SnapPawToTop);
                        }
                    let toggle_lbl = if self.open {
                        "收起百宝袋面板"
                    } else {
                        "打开百宝袋面板"
                    };
                    if chip_button(ui, toggle_lbl, false).clicked() {
                        self.show_context_menu = false;
                        self.toggle(default_tab);
                    }
                    if chip_button(ui, "百宝袋与提醒设置", false).clicked() {
                        self.show_context_menu = false;
                        out.commands.push(StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::BagPosition));
                    }
                });
                let menu_r = inner.response.rect;
                bg.set(
                    surface_slot,
                    egui::Shape::Vec(build_live_liquid_glass_shell_shapes(
                        ctx,
                        menu_r,
                        11.0 * s,
                        &skin,
                        s,
                        1.0,
                    )),
                );
                commit_card_shadow(&bg, shadow_slot, menu_r, 11.0 * s);
            });
        let rect = area_resp.response.rect.intersect(stage_bounds);
        rect.is_positive().then_some(rect)
    }
}
