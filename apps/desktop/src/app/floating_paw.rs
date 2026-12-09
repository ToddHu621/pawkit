//! Placement, drawing and gesture handling for an independent floating paw window.

use super::*;
use crate::assist::{CalendarSnapshot, LyricsSnapshot};
use crate::assist::mail_otp::OtpDelivery;
use crate::care::WeatherPairSnapshot;
use crate::config::{PawTab, PawTopShape};
use crate::shell::env_sense::MediaSnapshot;
use crate::shell::native_stage::{
    probe_all_taskbars, resolve_taskbar_docked_placement_in_band, resolve_taskbar_paw_canvas,
    resolve_taskbar_slot_for_impact, resolve_top_paw_canvas_adaptive, taskbar_for_monitor,
    MonitorWorkArea,
};
use crate::shell::paw_physics::{TaskbarFlightTarget, TASKBAR_IMPACT_TOLERANCE_PT};

pub(super) struct FloatingPawFrame<'a> {
    pub(super) time: FrameTime,
    pub(super) locked: bool,
    pub(super) monitors: &'a [MonitorWorkArea],
    pub(super) cat_center: (i32, i32),
    pub(super) cat_visible: bool,
    pub(super) top_presents: bool,
    pub(super) weather: &'a WeatherPairSnapshot,
    pub(super) recent_otps: &'a [OtpDelivery],
    pub(super) media: Option<&'a MediaSnapshot>,
    pub(super) lyrics: &'a LyricsSnapshot,
    pub(super) calendar: &'a CalendarSnapshot,
}

const TASKBAR_PROBE_CACHE_TTL: Duration = Duration::from_secs(5);
const CAPSULE_SHRINK_HYSTERESIS_PT: f32 = 24.0;

fn resolve_latched_capsule_width(
    prev: Option<f32>,
    desired_w: f32,
    quantized_w: f32,
    locked_open: bool,
    shrink_ready: bool,
) -> f32 {
    if locked_open {
        prev.unwrap_or(quantized_w)
    } else {
        match prev {
            Some(p) if quantized_w > p => quantized_w,
            Some(p) if !shrink_ready || p - desired_w < CAPSULE_SHRINK_HYSTERESIS_PT => p,
            _ => quantized_w,
        }
    }
}

impl CompanionApp {
    fn cached_or_probe_taskbars(
        &mut self,
        monitors: &[MonitorWorkArea],
        now_inst: Instant,
    ) -> Vec<TaskbarGeometry> {
        match &self.cached_taskbar_geom {
            Some((ts, mon_len, geoms))
                if *mon_len == monitors.len()
                    && now_inst.saturating_duration_since(*ts) < TASKBAR_PROBE_CACHE_TTL =>
            {
                geoms.clone()
            }
            _ => {
                let probed = probe_all_taskbars(monitors);
                self.cached_taskbar_geom = Some((now_inst, monitors.len(), probed.clone()));
                probed
            }
        }
    }

    fn cached_or_probe_taskbar_for_monitor(
        &mut self,
        monitors: &[MonitorWorkArea],
        monitor_idx: Option<usize>,
        now_inst: Instant,
    ) -> Option<TaskbarGeometry> {
        let taskbars = self.cached_or_probe_taskbars(monitors, now_inst);
        let target_mon = monitor_idx
            .and_then(|idx| {
                monitors
                    .iter()
                    .find(|m| m.index == idx)
                    .or_else(|| monitors.get(idx))
            })
            .or_else(|| monitors.iter().find(|m| m.primary))
            .or_else(|| monitors.first());
        target_mon
            .and_then(|m| taskbar_for_monitor(&taskbars, m.work_area))
            .or_else(|| target_mon.is_none().then(|| taskbars.first().copied()).flatten())
    }

    pub(super) fn update_floating_paw(
        &mut self,
        ctx: &egui::Context,
        frame: FloatingPawFrame<'_>,
        stage_out: &mut StageFrameOutput,
    ) -> bool {
        let FloatingPawFrame {
            time, locked, monitors, cat_center: cat_body_center_px,
            cat_visible: cat_visible_for_paw, top_presents, weather, recent_otps, media, lyrics, calendar,
        } = frame;
        let FrameTime { now, now_inst, dt, .. } = time;
        self.strike_bag_on_contact(monitors);
        let (docked_monitor, saved_ok) = self.saved_paw_display();
        if self.settings.paw_anchor_mode.is_docked()
            && saved_ok == Some(false)
            && !monitors.is_empty()
        {
            // 保存的显示器当前不可用时自动改用主屏，静默落盘，不触发异常提醒横幅
            self.settings.paw_top_monitor = None;
            self.settings.paw_top_display_id = None;
            self.queue_settings_save();
        }
        let media_playing = media.is_some_and(|m| m.playing);
        // 6b. 独立悬浮百宝袋视口（支持 TopFixed / FreeStay / 拖动与弹射飞行，每块屏幕独立全屏避让）
        let mut top_paw_animating = false;
        let show_floating_paw_vp = !locked
            && !self.desktop_paw_attached()
            && (self.settings.paw_visibility != PawVisibility::Hidden
                || self.renderer.paw_panel.open
                || self.paw_gesture.is_active_floating()
                || (self.settings.paw_anchor_mode.is_docked()
                    && should_show_music_strip(
                        &self.settings,
                        media_playing,
                        self.renderer.paw_panel.open,
                    )));
        type FloatPressScreenPx = (
            (i32, i32),
            Option<(i32, i32)>,
            crate::shell::native_stage::MonitorWorkArea,
            PawPressKind,
        );
        let mut float_press_screen_px: Option<FloatPressScreenPx> = None;
        let mut float_egui_down = false;
        let mut float_egui_sec_down = false;
        let mut float_egui_esc = false;
        if show_floating_paw_vp {
            let panel_sz = self
                .renderer
                .paw_panel
                .current_panel_size_pt(self.settings.stage_scale);
            let capsule_morph = self
                .paw_gesture
                .top_capsule_morph_t(self.settings.paw_anchor_mode.is_docked());
            let is_top_capsule = capsule_morph > 0.80
                || (self.settings.paw_anchor_mode.is_docked()
                    && self.renderer.paw_panel.open
                    && !self.paw_gesture.is_active_floating());
            let vp_sz = self.renderer.paw_panel.desired_floating_viewport_pt(is_top_capsule, capsule_morph);
            let strip_w_pt = if self.paw_gesture.is_active_floating() && !is_top_capsule {
                58.0
            } else {
                vp_sz.x
            };
            let strip_h_pt = if self.paw_gesture.is_active_floating() {
                52.0
            } else {
                vp_sz.y
            };
            let effective_panel_w = panel_sz.x + 12.0;
            let is_notch = self.settings.paw_anchor_mode == PawAnchorMode::TopFixed
                && self.settings.paw_top_shape == PawTopShape::Notch;
            let snapping_taskbar = self.paw_gesture.is_dragging()
                && self
                    .paw_gesture
                    .is_snapping_to_taskbar(Some(cat_body_center_px), cat_visible_for_paw);
            let mut placement = if let Some((px, py, mon)) =
                self.paw_gesture.active_screen_center_px()
            {
                self.taskbar_expanded_capsule_w = None;
                self.renderer.paw_panel.top_latched_canvas_w_pt = None;
                if snapping_taskbar {
                    let tb = self.cached_or_probe_taskbar_for_monitor(
                        monitors,
                        Some(mon.index),
                        now_inst,
                    );
                    let capsule_w_pt = self.renderer.paw_panel.current_capsule_width_pt();
                    let (drag_x_frac, drag_prefer_alt) = tb
                        .as_ref()
                        .and_then(|geom| {
                            resolve_taskbar_slot_for_impact(
                                geom,
                                mon.work_area,
                                px,
                                capsule_w_pt,
                                36.0,
                                TASKBAR_IMPACT_TOLERANCE_PT,
                            )
                        })
                        .map(|slot| (slot.dock_x_frac, slot.is_alt_band))
                        .unwrap_or_else(|| {
                            let wa_w = (mon.work_area.2 - mon.work_area.0).max(1) as f32;
                            (((px - mon.work_area.0) as f32 / wa_w).clamp(0.03, 0.97), false)
                        });
                    let tb_p = resolve_taskbar_docked_placement_in_band(
                        tb.as_ref(),
                        monitors,
                        Some(mon.index),
                        drag_x_frac,
                        capsule_w_pt,
                        36.0,
                        false,
                        effective_panel_w,
                        panel_sz.y + 8.0,
                        None,
                        drag_prefer_alt,
                    );
                    self.renderer.paw_panel.taskbar_capsule_max_w_pt = Some(tb_p.win_w_pt);
                    tb_p
                } else {
                    self.renderer.paw_panel.taskbar_capsule_max_w_pt = None;
                    resolve_free_stay_placement(
                        self.settings.paw_free_rel_pos.unwrap_or([0.85, 0.80]),
                        Some(mon.index),
                        Some((px, py)),
                        monitors,
                        strip_w_pt,
                        strip_h_pt,
                        false,
                        effective_panel_w,
                        panel_sz.y + 8.0,
                        None,
                    )
                }
            } else if self.settings.paw_anchor_mode == PawAnchorMode::TopFixed {
                self.taskbar_expanded_capsule_w = None;
                self.renderer.paw_panel.taskbar_capsule_max_w_pt = None;
                let desired_w = self.renderer.paw_panel.desired_top_capsule_width_pt();
                let quantized_w = if desired_w > 1.0_f32 {
                    (desired_w / 16.0_f32).ceil() * 16.0_f32
                } else {
                    0.0_f32
                };
                let locked_open = self.renderer.paw_panel.is_top_panel_expanding_or_open()
                    || self.renderer.paw_panel.ai_notice_keyboard_open();
                let shrink_ready = !self.renderer.paw_panel.is_capsule_width_animating();
                let effective_desired_w = resolve_latched_capsule_width(
                    self.renderer.paw_panel.top_latched_canvas_w_pt,
                    desired_w,
                    quantized_w,
                    locked_open,
                    shrink_ready,
                );
                self.renderer.paw_panel.top_latched_canvas_w_pt = Some(effective_desired_w);
                resolve_top_paw_canvas_adaptive(
                    self.settings.paw_top_x,
                    docked_monitor,
                    monitors,
                    is_notch,
                    effective_desired_w,
                )
            } else if self.settings.paw_anchor_mode == PawAnchorMode::Taskbar {
                self.renderer.paw_panel.top_latched_canvas_w_pt = None;
                let tb = self.cached_or_probe_taskbar_for_monitor(
                    monitors,
                    docked_monitor,
                    now_inst,
                );
                let expanded = self.renderer.paw_panel.open
                    || self.renderer.paw_panel.panel_t > 0.01
                    || self.renderer.paw_panel.notice_popover_open
                    || self.renderer.paw_panel.ai_notice_keyboard_open()
                    || self.renderer.paw_panel.show_context_menu
                    || self.renderer.paw_panel.is_top_panel_expanding_or_open();
                let raw_desired_w = self.renderer.paw_panel.desired_top_capsule_width_pt();
                let target_capsule_w = if raw_desired_w > 1.0_f32 {
                    (raw_desired_w + 10.0_f32).clamp(90.0_f32, 440.0_f32)
                } else {
                    150.0_f32
                };
                let quantized_w = ((target_capsule_w / 16.0_f32).ceil() * 16.0_f32).min(440.0_f32);
                let shrink_ready = !self.renderer.paw_panel.is_capsule_width_animating();
                let latched_capsule_w = resolve_latched_capsule_width(
                    self.taskbar_expanded_capsule_w,
                    target_capsule_w,
                    quantized_w,
                    expanded,
                    shrink_ready,
                );
                self.taskbar_expanded_capsule_w = Some(latched_capsule_w);
                let (tb_placement, taskbar_max_cap_w) = resolve_taskbar_paw_canvas(
                    tb.as_ref(),
                    monitors,
                    docked_monitor,
                    self.settings.paw_top_x,
                    latched_capsule_w,
                    self.settings.paw_taskbar_prefer_alt,
                );
                self.renderer.paw_panel.taskbar_capsule_max_w_pt = Some(taskbar_max_cap_w);
                tb_placement
            } else {
                self.taskbar_expanded_capsule_w = None;
                self.renderer.paw_panel.top_latched_canvas_w_pt = None;
                self.renderer.paw_panel.taskbar_capsule_max_w_pt = None;
                // When the pet is hidden, keep a following paw at its last visible position.
                let beside_center = (self.settings.paw_anchor_mode == PawAnchorMode::BesideCat)
                    .then(|| self.beside_paw_screen_center_px.unwrap_or(cat_body_center_px));
                resolve_free_stay_placement(
                    self.settings.paw_free_rel_pos.unwrap_or([0.85, 0.80]),
                    self.settings.paw_free_monitor,
                    beside_center,
                    monitors,
                    strip_w_pt,
                    strip_h_pt,
                    self.renderer.paw_panel.open,
                    effective_panel_w,
                    panel_sz.y + 8.0,
                    None,
                )
            };

            // 胶囊时钟整秒/整分同步刷新（收起可见时自动与 Windows 任务栏时钟同步跳变，含 00:00 跨日与时区变更）
            if (self.settings.capsule_show_clock || self.renderer.paw_panel.pure_capsule_mode)
                && !self.renderer.paw_panel.open
                && is_top_capsule
                && !self.top_paw_stage.is_fullscreen_hidden()
                && !self.renderer.paw_panel.is_top_avoid_slim()
            {
                let wait = crate::shell::system_clock::next_clock_tick_wait(
                    now,
                    self.settings.capsule_clock_show_seconds,
                );
                ctx.request_repaint_after(wait);
            }
            if is_top_capsule && !self.top_paw_stage.is_fullscreen_hidden() {
                if let Some(wait) = self
                    .renderer
                    .paw_panel
                    .collapsed_capsule_toolbox_tick_wait(now, &self.settings)
                {
                    ctx.request_repaint_after(wait);
                }
            }

            // 停靠收起静止时应用 OLED 防烧屏像素偏移（仅沿不贴边自由轴移动 ±3 物理像素）
            let (oled_dx, oled_dy) = {
                let is_docked = self.settings.paw_anchor_mode.is_docked()
                    && !self.paw_gesture.is_active_floating();
                let expanded =
                    self.renderer.paw_panel.open || self.renderer.paw_panel.notice_popover_open
                        || self.renderer.paw_panel.ai_notice_keyboard_open();
                let dragging = !self.paw_gesture.is_idle();
                let (off, wait) = self.oled_shift.advance(
                    self.settings.oled_pixel_shift,
                    is_docked,
                    false,
                    expanded,
                    dragging,
                    false,
                    now_inst,
                );
                if let Some(d) = wait {
                    ctx.request_repaint_after(d);
                }
                off
            };
            placement.win_x_px += oled_dx;
            placement.win_y_px += oled_dy;

            let luma_color = if let Some(sampler) = &self.backdrop_luma_sampler {
                let w_px = (placement.win_w_pt * placement.monitor_ppp).round() as i32;
                let h_px = (placement.win_h_pt * placement.monitor_ppp).round() as i32;
                let pts = crate::shell::backdrop_luma::sample_points_around_rect(
                    placement.win_x_px,
                    placement.win_y_px,
                    w_px,
                    h_px,
                    false,
                    false,
                );
                sampler.set_points(pts);
                sampler.color()
            } else {
                None
            };
            if let Some(worker) = &self.material_backdrop_worker {
                let w_px = (placement.win_w_pt * placement.monitor_ppp).round() as i32;
                let h_px = (placement.win_h_pt * placement.monitor_ppp).round() as i32;
                worker.set_region(crate::shell::material::backdrop::BackdropRegion::clamped(
                    placement.win_x_px,
                    placement.win_y_px,
                    w_px,
                    h_px,
                ));
                crate::shell::material::set_active_material_backdrop(ctx, worker.latest_frame());
            }

            let keep_above_taskbar =
                self.settings.paw_anchor_mode == PawAnchorMode::Taskbar || snapping_taskbar;
            let paw_topmost = keep_above_taskbar || self.settings.paw_is_topmost();
            let top_vp_id = ViewportId::from_hash_of("peeko_top_paw_v1");
            let mut builder = ViewportBuilder::default()
                .with_title(TOP_PAW_VIEWPORT_TITLE)
                .with_decorations(false)
                .with_transparent(true)
                .with_drag_and_drop(true)
                .with_taskbar(false);
            if !self.top_paw_stage.has_hwnd() {
                builder = builder
                    .with_window_level(if paw_topmost {
                        egui::WindowLevel::AlwaysOnTop
                    } else {
                        egui::WindowLevel::Normal
                    })
                    .with_inner_size([placement.win_w_pt, placement.win_h_pt])
                    .with_position([
                        placement.win_x_px as f32 / placement.monitor_ppp,
                        placement.win_y_px as f32 / placement.monitor_ppp,
                    ]);
            }
            #[cfg(windows)]
            if is_top_capsule
                && !locked
                && self.settings.paw_anchor_mode == PawAnchorMode::TopFixed
                && self.settings.paw_top_auto_avoid
                && (self.settings.paw_top_avoid_browsers || !self.settings.paw_top_avoid_apps.is_empty())
                && !self.renderer.paw_panel.open
                && !self.paw_gesture.is_active_floating()
            {
                let interval = Duration::from_millis(1000);
                if now_inst.duration_since(self.last_top_overlap_check) >= interval
                    && self.top_paw_stage.has_hwnd()
                {
                    self.last_top_overlap_check = now_inst;
                    let rect = self.renderer.paw_panel.top_avoidance_screen_rect_with_shape(
                        placement,
                        self.settings.stage_scale,
                        is_notch,
                    );
                    if let Some(overlap) = foreground_overlaps_top_capsule(rect, &self.settings) {
                        self.cached_top_overlap = overlap;
                    }
                }
                // Recheck stationary windows that moved or resized while the desktop pet is idle.
                ctx.request_repaint_after(interval);
            } else {
                self.cached_top_overlap = false;
            }
            self.renderer
                .paw_panel
                .set_top_avoid_overlap(self.cached_top_overlap);
            ctx.show_viewport_immediate(top_vp_id, builder, |vctx, class| {
                crate::ui::theme::set_live_glass_blur(vctx, self.top_paw_stage.has_live_glass_blur());
                crate::shell::backdrop_luma::set_backdrop_luma_color(vctx, luma_color);
                crate::ui::paw_panel::set_active_center_snap(
                    vctx,
                    self.paw_gesture.center_snap_feedback(now_inst),
                );
                crate::ui::theme::begin_glass_blur_frame(vctx);
                let vppp = vctx.pixels_per_point().max(0.5);
                let cursor_top = self
                    .top_paw_stage
                    .cursor_in_window(vppp)
                    .or_else(|| vctx.input(|i| i.pointer.hover_pos()));
                let (ptr_pressed, ptr_down, sec_down, esc_k) = vctx.input(|i| {
                    (
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        i.pointer.secondary_down(),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                float_egui_down |= ptr_down;
                float_egui_sec_down |= sec_down;
                float_egui_esc |= esc_k;
                let paw_out = self.renderer.paw_panel.render_top_fixed(
                    vctx,
                    TopFixedPawInput {
                        now,
                        settings: &self.settings,
                        daily: &mut self.daily,
                        pomo: self.health.pomo,
                        sedentary_secs: self.health.sedentary_secs,
                        weather,
                        clip_svc: &self.clip_svc,
                        recent_otps,
                        media,
                        lyrics: Some(lyrics),
                        calendar: Some(calendar),
                        unreads: self.flash_svc.presented_unreads(),
                        active_bubble_kind: self.bubble.as_ref().and_then(|b| b.pending_kind()),
                        gesture_owns_click: !self.paw_gesture.is_idle(),
                        is_top_fixed_mode: is_top_capsule,
                        top_presents,
                        placement,
                        cursor_in_window: cursor_top,
                        pointer_pressed: ptr_pressed,
                        pointer_down: ptr_down,
                        dt_anim: dt as f32,
                        life_time: self.stage.life_time as f32,
                    },
                );
                if let Some(c_win) = paw_out.paw_pressed_center_win {
                    let px = placement.win_x_px + (c_win.x * vppp).round() as i32;
                    let py = placement.win_y_px + (c_win.y * vppp).round() as i32;
                    let origin_px = paw_out.paw_press_origin_win.map(|o_win| {
                        (
                            placement.win_x_px + (o_win.x * vppp).round() as i32,
                            placement.win_y_px + (o_win.y * vppp).round() as i32,
                        )
                    });
                    let mon = monitor_for_screen_px(monitors, px, py);
                    let kind = paw_out.paw_pressed_kind.unwrap_or(PawPressKind::Primary);
                    float_press_screen_px = Some(((px, py), origin_px, mon, kind));
                }
                if class == ViewportClass::Embedded {
                    stage_out.editing_text |= paw_out.editing_text;
                }
                top_paw_animating |= paw_out.animating;
                stage_out.commands.extend(paw_out.commands);

                let top_dropped: Vec<std::path::PathBuf> = vctx.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .filter_map(|f| f.path.clone())
                        .collect()
                });
                if !top_dropped.is_empty() {
                    let added = self.store_shelf_files(top_dropped);
                    self.renderer.paw_panel.open_with_tab(
                        Some(PawTab::Shelf),
                        self.settings.paw_default_tab,
                    );
                    self.renderer.paw_panel.opened_by_hover = false;
                    vctx.data_mut(|d| {
                        d.insert_temp::<Option<(bool, PawTab)>>(
                            egui::Id::new("pawkit_capsule_file_drag_restore"),
                            None,
                        );
                    });
                    top_paw_animating = true;
                    if added > 0 {
                        self.say_bubble(
                            format!("百宝袋已收好 {added} 份文件~"),
                            "已打开置物架，随时拖出查看",
                            None,
                            None,
                            3.6,
                        );
                    }
                }
                if class != ViewportClass::Embedded {
                    let ui_rects_px = paw_out
                        .interactive_rects
                        .iter()
                        .filter(|r| r.is_positive())
                        .map(|r| rect_to_px(*r, vppp))
                        .collect();
                    let visual_extra_rects_px = paw_out
                        .visual_extra_rects
                        .iter()
                        .filter(|r| r.is_positive())
                        .map(|r| rect_to_px(*r, vppp))
                        .collect();
                    let snap = HitSnapshot {
                        hidden: false,
                        ui_rects_px,
                        visual_extra_rects_px,
                        glass_blur_pieces: crate::ui::theme::take_glass_blur_pieces(vctx),
                        morphing: self.renderer.paw_panel.is_panel_morphing(),
                        ..Default::default()
                    };
                    let keyboard_editing = paw_out.editing_text
                        || self.renderer.paw_panel.ai_notice_keyboard_open()
                        || self.panel_keyboard.is_holding();
                    let collapsed_passthrough = self.settings.paw_click_through_mode
                        && !self.renderer.paw_panel.open
                        && !self.renderer.paw_panel.notice_popover_open
                        && !self.renderer.paw_panel.show_context_menu
                        && !keyboard_editing;
                    crate::shell::native_stage::set_top_paw_click_through(collapsed_passthrough);
                    let _ = self.top_paw_stage.sync(
                        TOP_PAW_VIEWPORT_TITLE,
                        placement,
                        snap,
                        keyboard_editing,
                        paw_topmost,
                        self.settings.hide_in_fullscreen,
                        keep_above_taskbar,
                    );
                }
            });
        } else {
            self.taskbar_expanded_capsule_w = None;
            self.renderer.paw_panel.top_latched_canvas_w_pt = None;
            self.top_paw_stage.detach();
        }

        if let Some(((paw_px, paw_py), origin_px, mon, kind)) = float_press_screen_px {
            let mut handled_coalesced_dblclick = false;
            let docked_capsule_mode = matches!(
                self.settings.paw_anchor_mode,
                PawAnchorMode::TopFixed | PawAnchorMode::Taskbar
            );
            if docked_capsule_mode
                && kind == PawPressKind::Primary
                && self
                    .paw_gesture
                    .pending_primary_elapsed(now_inst)
                    .is_some_and(|d| d <= Duration::from_millis(550))
            {
                // 第一击抬起与第二击按下落入同一渲染帧时，硬件键态持续为 true 会把两次点击合并成单次 Pending；
                // 此处先结算第一击，使第二击可正常完成双击切换纯胶囊模式。
                if self.renderer.paw_panel.register_paw_orb_click() {
                    self.renderer.paw_panel.note_paw_orb_press(false);
                    stage_out.commands.push(StageCommand::TogglePureCapsuleMode);
                    self.paw_gesture = PawGestureState::Idle;
                    self.paw_gesture_hw_down = false;
                    top_paw_animating = true;
                    handled_coalesced_dblclick = true;
                } else {
                    self.paw_gesture = PawGestureState::Idle;
                    self.paw_gesture_hw_down = false;
                }
            }
            if !handled_coalesced_dblclick
                && (self.paw_gesture.is_idle() || self.paw_gesture.is_flying())
            {
                let cur_px = origin_px
                    .or_else(global_cursor_screen_px)
                    .unwrap_or((paw_px, paw_py));
                let o = self.paw_gesture.begin_press_button(
                    cur_px,
                    (paw_px, paw_py),
                    self.settings.paw_anchor_mode,
                    mon,
                    kind,
                    now_inst,
                );
                self.paw_gesture_hw_down = match kind {
                    PawPressKind::Primary => is_primary_mouse_down(),
                    PawPressKind::Secondary => is_secondary_mouse_down(),
                };
                if o == GestureOutcome::EnteredDrag {
                    self.renderer.paw_panel.close_for_drag();
                }
            }
        }

        // 推进百宝袋拖动 / 瞄准 / 物理弹射与安全中止（锁屏/Esc）
        if !self.paw_gesture.is_idle() {
            let was_flying = self.paw_gesture.is_flying();
            let outcome = if locked {
                self.paw_gesture.cancel_safely(monitors)
            } else {
                let (main_down, main_sec_down, main_esc) = ctx.input(|i| {
                    (
                        i.pointer.primary_down(),
                        i.pointer.secondary_down(),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                let cur_px = global_cursor_screen_px();
                let hw_p = is_primary_mouse_down();
                let hw_s = is_secondary_mouse_down();
                if hw_p || hw_s {
                    self.paw_gesture_hw_down = true;
                }
                // 一旦检测到物理按键按下，后续松手检测仅信 Windows 硬件键态，彻底杜绝跨屏/失焦后残留 egui down 导致卡死；
                // 若全程未见硬件按下（如无头单元测试注入合成点击事件），才退回 egui 指针状态。
                let p_down = if self.paw_gesture_hw_down {
                    hw_p
                } else {
                    hw_p || main_down || float_egui_down
                };
                let s_down = if self.paw_gesture_hw_down {
                    hw_s
                } else {
                    hw_s || main_sec_down || float_egui_sec_down
                };
                let esc = is_escape_pressed() || main_esc || float_egui_esc;
                let active_mon_idx = if self.paw_gesture.is_aiming() || self.paw_gesture.is_flying()
                {
                    self.paw_gesture
                        .active_screen_center_px()
                        .map(|(_, _, m)| m.index)
                } else {
                    cur_px
                        .map(|(x, y)| monitor_for_screen_px(monitors, x, y).index)
                        .or_else(|| {
                            self.paw_gesture
                                .active_screen_center_px()
                                .map(|(_, _, m)| m.index)
                        })
                }
                .or(docked_monitor);
                let taskbar_target = {
                    let capsule_w_pt = self.renderer.paw_panel.current_capsule_width_pt();
                    self.cached_or_probe_taskbar_for_monitor(monitors, active_mon_idx, now_inst)
                        .map(|geom| TaskbarFlightTarget {
                            geom,
                            capsule_w_pt,
                            capsule_h_pt: 36.0,
                        })
                };
                self.paw_gesture.tick_buttons_with_taskbar(
                    now_inst,
                    dt as f32,
                    cur_px,
                    p_down,
                    s_down,
                    esc,
                    monitors,
                    Some(cat_body_center_px),
                    cat_visible_for_paw,
                    taskbar_target,
                )
            };
            if self.paw_gesture.is_idle() {
                self.paw_gesture_hw_down = false;
            }
            match outcome {
                GestureOutcome::None => {}
                GestureOutcome::ClickedTogglePanel => {
                    if matches!(
                        self.settings.paw_anchor_mode,
                        PawAnchorMode::TopFixed | PawAnchorMode::Taskbar
                    ) {
                        if self.renderer.paw_panel.consume_paw_orb_double_click() {
                            stage_out.commands.push(StageCommand::TogglePureCapsuleMode);
                            top_paw_animating = true;
                        }
                    } else {
                        // 桌宠身边 / 自由悬浮球模式下无灵动胶囊，左键点击专注开关面板，不因快点两下误藏桌宠
                        stage_out.commands.push(StageCommand::TogglePawPanel);
                    }
                }
                GestureOutcome::ClickedContextMenu => {
                    self.renderer.paw_panel.show_context_menu =
                        !self.renderer.paw_panel.show_context_menu;
                }
                GestureOutcome::EnteredDrag | GestureOutcome::EnteredAiming => {
                    self.renderer.paw_panel.note_paw_orb_press(false);
                    self.bag_play.player_shot = false;
                    self.release_bag_target();
                    if matches!(outcome, GestureOutcome::EnteredAiming) {
                        self.cached_taskbar_geom = None;
                    }
                    self.renderer.paw_panel.close_for_drag();
                    self.renderer.paw_panel.show_context_menu = false;
                    if !self.settings.paw_slingshot_hint_shown {
                        self.settings.paw_slingshot_hint_shown = true;
                        self.save_settings_with_feedback();
                        self.say_bubble(
                            "百宝袋小玩法",
                            "长按或用右键拉开再松手；弹到桌面停住后，日常模式的小猫会追过去拍它。",
                            None,
                            None,
                            4.5,
                        );
                    }
                }
                GestureOutcome::Launched => {
                    self.bag_play.player_shot = self.daily_pet_actions() && !locked;
                    top_paw_animating = true;
                }
                GestureOutcome::CanceledAim {
                    restore_mode,
                    monitor_index,
                    rel_pos,
                } => {
                    self.bag_play.player_shot = false;
                    self.settings.paw_anchor_mode = restore_mode;
                    if restore_mode == PawAnchorMode::FreeStay {
                        self.settings.paw_free_monitor = Some(monitor_index);
                        self.settings.paw_free_rel_pos = Some(rel_pos);
                    }
                }
                GestureOutcome::Settled {
                    mode,
                    monitor_index,
                    top_x,
                    rel_pos,
                    taskbar_use_alt_band,
                } => {
                    self.finish_bag_gesture(was_flying, locked, mode,
                        monitors.iter().copied().find(|m| m.index == monitor_index), rel_pos);
                    self.settings.paw_anchor_mode = mode;
                    self.settings.paw_top_x = top_x;
                    self.remember_paw_display(monitor_index);
                    self.settings.paw_free_monitor = Some(monitor_index);
                    self.settings.paw_free_rel_pos = Some(rel_pos);
                    self.settings.paw_taskbar_prefer_alt = taskbar_use_alt_band;
                    self.taskbar_expanded_capsule_w = None;
                    self.renderer.paw_panel.top_latched_canvas_w_pt = None;
                    if mode == PawAnchorMode::Taskbar {
                        self.cached_taskbar_geom = None;
                    }
                    self.free_stay_idle_started = (mode == PawAnchorMode::FreeStay).then_some(now_inst);
                    self.save_settings_with_feedback();
                }
            }
            if !self.paw_gesture.is_idle() {
                top_paw_animating = true;
            }
        }

        // 未弹/未固定到顶部且停留在桌面其他区域时，闲置到达设定分钟后自动回到进宝身边
        if !self.user_hidden && self.settings.paw_anchor_mode == PawAnchorMode::FreeStay {
            let interacting = self.bag_play.busy() || !self.paw_gesture.is_idle()
                || self.renderer.paw_panel.open
                || self.renderer.paw_panel.show_context_menu
                || self.renderer.paw_panel.top_hover_t > 0.05;
            if interacting {
                self.free_stay_idle_started = Some(now_inst);
            } else {
                let started = *self.free_stay_idle_started.get_or_insert(now_inst);
                if self.settings.paw_free_return_mins > 0
                    && now_inst.saturating_duration_since(started)
                        >= Duration::from_secs(self.settings.paw_free_return_mins as u64 * 60)
                {
                    self.settings.paw_anchor_mode = PawAnchorMode::BesideCat;
                    self.free_stay_idle_started = None;
                    self.save_settings_with_feedback();
                }
            }
        } else {
            self.free_stay_idle_started = None;
        }

        // 6c. 弹弓瞄准期间的原生 Win32 分层点击穿透叠加层（零 OpenGL 视口开销，只绘皮筋连线与直线预览轨迹）
        if let Some(snap) = self
            .paw_gesture
            .aim_overlay_snapshot()
            .filter(|_| !locked && !self.top_paw_stage.is_fullscreen_hidden())
        {
            self.aim_overlay_stage.render(
                &snap,
                self.settings.paw_reduce_motion,
                snap.taskbar_dock_preview.is_some()
                    || self.settings.paw_anchor_mode == PawAnchorMode::Taskbar
                    || self.settings.paw_is_topmost(),
            );
        } else {
            self.aim_overlay_stage.hide();
        }

        top_paw_animating
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsule_width_hysteresis_blocks_boundary_jitter_and_shrink_while_animating() {
        // Quantized at 256pt (e.g. desired 241pt -> ceil/16*16 = 256pt)
        let mut latched = Some(256.0_f32);

        // Jitter just below 240pt boundary (239pt -> quantized 240pt): diff = 17pt < 24pt -> stays latched at 256pt
        let next = resolve_latched_capsule_width(latched, 239.0, 240.0, false, true);
        assert_eq!(next, 256.0);
        latched = Some(next);

        // Even when desired drops by >= 24pt, do NOT shrink while spring animation is active
        let while_anim = resolve_latched_capsule_width(latched, 220.0, 224.0, false, false);
        assert_eq!(while_anim, 256.0);

        // Once animation settles and prev - desired >= 24pt, shrink cleanly
        let settled = resolve_latched_capsule_width(latched, 220.0, 224.0, false, true);
        assert_eq!(settled, 224.0);

        // Growth across boundary always takes effect immediately when collapsed
        let grown = resolve_latched_capsule_width(Some(224.0), 225.0, 240.0, false, false);
        assert_eq!(grown, 240.0);

        // Panel expanded locks previous width
        let locked = resolve_latched_capsule_width(Some(240.0), 300.0, 304.0, true, true);
        assert_eq!(locked, 240.0);
        assert_eq!(TASKBAR_PROBE_CACHE_TTL, Duration::from_secs(5));
    }
}
