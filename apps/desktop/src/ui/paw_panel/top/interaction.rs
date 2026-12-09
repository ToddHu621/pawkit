//! 顶部停靠 / 任务栏 / 自由悬浮视口的交互状态机、自动避让、展开变形与面板调度。

use super::ai_widgets::ai_provider_to_agent_provider;
use super::layout::{
    compute_compact_hud_width, compute_compact_live_notice_width,
    compute_inline_quick_notice_width, compute_modular_capsule_width,
    is_compact_single_line_live_notice,
};
use super::surface_paint::{
    ai_notice_count_width, paint_center_snap_feedback, paint_top_island_capsule_with_surface,
};
use super::super::ai_notices::{AiNoticeCard, AiNoticeHit, AiNoticePopover};
use super::super::bag_events::CompactHudVisual;
use super::super::*;
use super::{CapsuleExtras, TopCapsuleZones};
use crate::assist::stock_watch::SecurityId;
use crate::shell::paw_physics::FLOATING_PAW_RADIUS_PT;

struct TopCapsuleGeometry {
    collapsed_notch_flare: f32,
    collapsed_notch_flare_h: f32,
    paw_size: f32,
    paw_center: Pos2,
    paw_rect: Rect,
    bridge_rect: Option<Rect>,
}

impl PawPanelState {
    fn open_ai_quota_from_capsule_hit(
        &mut self,
        settings: &Settings,
        arg: Option<&str>,
        commands: &mut Vec<StageCommand>,
    ) {
        if let Some(arg) = arg {
            if let Some(acc_id) = arg.strip_prefix("sessions:") {
                if !acc_id.is_empty() && settings.ai_quota.selected_account_id != acc_id {
                    commands.push(StageCommand::SelectAiQuotaAccount(acc_id.to_owned()));
                }
                let provider_hint = settings
                    .ai_quota
                    .accounts
                    .iter()
                    .find(|a| a.id == acc_id)
                    .and_then(|a| ai_provider_to_agent_provider(a.provider))
                    .or_else(|| crate::assist::ai_sessions::AgentProvider::from_id_str(acc_id));
                self.open_ai_sessions_tab_for(provider_hint);
            } else if arg == "sessions" {
                self.open_ai_sessions_tab_for(None);
            } else {
                if let Some(acc_id) = arg.strip_prefix("quota:") {
                    if !acc_id.is_empty() && settings.ai_quota.selected_account_id != acc_id {
                        commands.push(StageCommand::SelectAiQuotaAccount(acc_id.to_owned()));
                    }
                }
                self.open_ai_quota_tab();
            }
        } else {
            self.open_ai_quota_tab();
        }
        commands.push(StageCommand::SetPawTab(PawTab::AiQuota));
    }

    fn open_toolbox_from_capsule_hit(
        &mut self,
        default_tab: PawTab,
        arg: Option<&str>,
        commands: &mut Vec<StageCommand>,
    ) {
        self.toolbox_state.ensure_loaded();
        if let Some(tool) = arg.and_then(crate::assist::toolbox_data::ToolboxTool::from_plugin_id) {
            self.toolbox_state.open_tool(tool);
        }
        self.open_with_tab(Some(PawTab::Toolbox), default_tab);
        commands.push(StageCommand::SetPawTab(PawTab::Toolbox));
    }

    fn open_capsule_widget_hit(
        &mut self,
        target_tab: PawTab,
        arg: Option<String>,
        settings: &Settings,
        commands: &mut Vec<StageCommand>,
    ) {
        if target_tab == PawTab::Stock {
            if let Some(sec_id) = arg.as_deref().and_then(SecurityId::parse_prefixed) {
                self.open_stock_detail(sec_id.clone());
                self.stock_state.pending_kline_request = None;
                commands.push(StageCommand::RequestStockKline(sec_id));
                commands.push(StageCommand::SetPawTab(PawTab::Stock));
            } else {
                self.open_with_tab(Some(PawTab::Stock), settings.paw_default_tab);
                commands.push(StageCommand::SetPawTab(PawTab::Stock));
            }
        } else if target_tab == PawTab::AiQuota {
            self.open_ai_quota_from_capsule_hit(settings, arg.as_deref(), commands);
        } else if target_tab == PawTab::Toolbox {
            self.open_toolbox_from_capsule_hit(
                settings.paw_default_tab,
                arg.as_deref(),
                commands,
            );
        } else {
            self.open_with_tab(Some(target_tab), settings.paw_default_tab);
            if target_tab == PawTab::Wireless {
                if let Some(dev_id) = arg {
                    self.wireless_focus_id = Some(dev_id);
                }
            }
            commands.push(StageCommand::SetPawTab(target_tab));
        }
    }

    pub(crate) fn collapsed_capsule_toolbox_tick_wait(
        &self,
        now: DateTime<Local>,
        settings: &Settings,
    ) -> Option<Duration> {
        if self.open || self.pure_capsule_mode || self.is_top_avoid_slim() {
            return None;
        }
        super::super::toolbox_tab::capsule::collapsed_capsule_toolbox_tick_wait(
            &self.toolbox_state,
            now,
            settings,
        )
    }

    fn handle_capsule_file_drag(
        &mut self,
        ctx: &egui::Context,
        default_tab: PawTab,
        out: &mut PawFrameOutput,
    ) -> (bool, bool) {
        let (hovering_files, dropped_files) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                !i.raw.dropped_files.is_empty(),
            )
        });
        let drag_restore_id = Id::new("pawkit_capsule_file_drag_restore");
        if dropped_files {
            ctx.data_mut(|d| {
                d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, None);
            });
            if !self.open || self.active_tab != PawTab::Shelf {
                self.open_with_tab(Some(PawTab::Shelf), default_tab);
                out.animating = true;
            }
            self.opened_by_hover = false;
            self.pointer_entered_open_panel = false;
        } else if hovering_files {
            let has_restore = ctx
                .data(|d| {
                    d.get_temp::<Option<(bool, PawTab)>>(drag_restore_id)
                        .flatten()
                })
                .is_some();
            if !has_restore && (!self.open || self.active_tab != PawTab::Shelf) {
                let prev = (self.open, self.active_tab);
                ctx.data_mut(|d| {
                    d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, Some(prev));
                });
                self.open_with_tab(Some(PawTab::Shelf), default_tab);
                self.opened_by_hover = false;
                out.animating = true;
            }
        } else if let Some((prev_open, prev_tab)) = ctx.data_mut(|d| {
            let v = d
                .get_temp::<Option<(bool, PawTab)>>(drag_restore_id)
                .flatten();
            if v.is_some() {
                d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, None);
            }
            v
        }) {
            self.active_tab = prev_tab;
            if self.temp_unlisted_tab == Some(PawTab::Shelf) {
                self.temp_unlisted_tab = None;
            }
            if !prev_open {
                self.open = false;
                self.opened_by_hover = false;
                self.pointer_entered_open_panel = false;
            }
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
        }
        (hovering_files, dropped_files)
    }

    /// Step 2：最大化/前倾窗口遮挡顶栏时的智能自动避让（仅顶部停靠启用，自动缩成极低存在感细线，鼠标贴近即平滑唤回完整胶囊）。
    #[allow(clippy::too_many_arguments)]
    fn step_top_avoid_slim(
        &mut self,
        input: &TopFixedPawInput<'_>,
        bag: &PawBagSummary,
        stage_bounds: Rect,
        show_collapsed_capsule: bool,
        hovering_files: bool,
        ai_wakes_top: bool,
        cap_s: f32,
        reduce_motion: bool,
        out: &mut PawFrameOutput,
    ) -> (f32, bool) {
        let p = input.placement;
        let cursor_wakes_top = input.cursor_in_window.is_some_and(|pt| {
            let wake_half_w = if self.top_avoid_slim_t > 0.45 {
                68.0 * cap_s
            } else {
                (self.capsule_anim_w * 0.5 + 10.0).max(76.0 * cap_s)
            };
            let wake_bottom = if self.top_avoid_slim_t > 0.45 {
                stage_bounds.min.y + 18.0 * cap_s
            } else {
                stage_bounds.min.y + 44.0 * cap_s
            };
            let anchor_x = p
                .paw_center_x_in_win
                .clamp(
                    wake_half_w + 2.0,
                    (p.win_w_pt - wake_half_w - 2.0).max(wake_half_w + 2.0),
                );
            pt.y >= stage_bounds.top() - 4.0
                && pt.y <= wake_bottom
                && (pt.x - anchor_x).abs() <= wake_half_w
        });
        let live_banner_wakes_top = show_collapsed_capsule
            && !self.pure_capsule_mode
            && input.top_presents
            && input.settings.paw_treasure_bag_events
            && !self.notice_popover_open
            && !self.show_context_menu
            && self.bag_is_presenting
            && self.synced_bubble_notice.as_ref().is_some_and(|sb| {
                let key = if !self.reminders_managed {
                    bag.items
                        .iter()
                        .find(|c| {
                            c.icon != PawBagIcon::Paw
                                && c.icon == sb.icon
                                && (c.action == sb.action
                                    || (c.is_messenger() && sb.is_messenger()))
                        })
                        .map_or(sb.key.as_str(), |c| c.key.as_str())
                } else {
                    sb.key.as_str()
                };
                !self.seen_notice_keys.iter().any(|k| k.as_str() == key)
                    || (self.live_notice_key.as_deref() == Some(key)
                        && self.live_notice_remaining > 0.0)
            });
        let want_top_slim = show_collapsed_capsule
            && !input.settings.paw_anchor_mode.is_taskbar()
            && input.settings.paw_top_auto_avoid
            && self.top_avoid_overlap
            && !self.notice_popover_open
            && !self.show_context_menu
            && !self.dragging_top_paw
            && !cursor_wakes_top
            && !hovering_files
            && !ai_wakes_top
            && !live_banner_wakes_top;
        out.animating |= step_spring_1d(
            &mut self.top_avoid_slim_t,
            &mut self.top_avoid_slim_vel,
            if want_top_slim { 1.0 } else { 0.0 },
            input.dt_anim,
            if want_top_slim {
                SpringPreset::SNAPPY_EXIT
            } else {
                SpringPreset::ISLAND_MORPH
            },
            0.004,
            reduce_motion,
        );
        let slim_t = if show_collapsed_capsule {
            self.top_avoid_slim_t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if slim_t > 0.12 {
            self.slim_wake_hover_cooldown = 0.50;
        } else if self.slim_wake_hover_cooldown > 0.0 {
            self.slim_wake_hover_cooldown =
                (self.slim_wake_hover_cooldown - input.dt_anim).max(0.0);
        }
        (slim_t, live_banner_wakes_top)
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_top_capsule_geometry(
        &mut self,
        ctx: &egui::Context,
        input: &TopFixedPawInput<'_>,
        bag: &PawBagSummary,
        bt_devices: &[crate::assist::bluetooth::BtDevice],
        sys_bat: Option<(u8, bool)>,
        live_notice: Option<&PawBagPendingItem>,
        inline_quick_notice: Option<&(PawBagPendingItem, bool)>,
        compact_hud: Option<&CompactHudVisual>,
        compact_single_line_live: Option<&PawBagPendingItem>,
        ai_notice: Option<&AiNoticeCard>,
        ai_notice_count: usize,
        stage_bounds: Rect,
        is_top_capsule: bool,
        is_notch: bool,
        show_collapsed_capsule: bool,
        media_playing: bool,
        morph_t: f32,
        slim_t: f32,
        ui_s: f32,
        cap_s: f32,
        reduce_motion: bool,
        out: &mut PawFrameOutput,
    ) -> TopCapsuleGeometry {
        let p = input.placement;
        let has_compact_single_line_live = compact_single_line_live.is_some();
        let full_capsule_h = if let Some(hud) = compact_hud.filter(|_| show_collapsed_capsule) {
            match hud {
                CompactHudVisual::Bluetooth {
                    connected: true,
                    battery: Some(_),
                    ..
                } => (35.0 * cap_s).clamp(32.0, 38.0),
                _ => (33.0 * cap_s).clamp(30.0, 36.0),
            }
        } else if has_compact_single_line_live && show_collapsed_capsule {
            (35.0 * cap_s).clamp(33.0, 38.0)
        } else if live_notice.is_some() && show_collapsed_capsule {
            (38.0 * cap_s).clamp(34.0, 42.0)
        } else if inline_quick_notice.is_some() && show_collapsed_capsule {
            (35.0 * cap_s).clamp(33.0, 38.0)
        } else {
            (33.0 * cap_s).clamp(30.0, 36.0)
        };
        let slim_capsule_h = (8.5 * cap_s).clamp(7.0, 10.0);
        let capsule_h = full_capsule_h + (slim_capsule_h - full_capsule_h) * slim_t;
        // 只随显示模式或播放状态变宽，换句时保留时钟和提醒的命中位置。
        let lyrics_ready = input.settings.lyrics_enabled
            && input.lyrics.zip(input.media).is_some_and(|(lyrics, media)| {
                lyrics.effective_sync_state(Some(media)) == SyncState::Synced
            });
        let desired_full_w = if let Some(hud) = compact_hud {
            compute_compact_hud_width(ctx, hud, cap_s)
        } else if let Some(notice) = compact_single_line_live {
            let can_snooze = notice.reminder_id.is_some() || notice.can_snooze_bubble;
            compute_compact_live_notice_width(ctx, notice, can_snooze, cap_s)
        } else if live_notice.is_some() {
            (348.0 * cap_s).clamp(260.0, 372.0)
        } else if let Some((notice, can_snooze)) = inline_quick_notice {
            compute_inline_quick_notice_width(ctx, notice, *can_snooze, cap_s)
        } else if ai_notice.is_some() {
            332.0 * cap_s
        } else {
            let extras = CapsuleExtras {
                weather: input.weather,
                bt_devices,
                sys_bat,
                ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                ai_selected_windows: Some(&self.ai_selected_window_by_account),
                ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                stock_snapshot: self.stock_snapshot.as_deref(),
                plugin_capsules: &self.plugin_capsules,
                toolbox_state: Some(&self.toolbox_state),
            };
            let base_width = compute_modular_capsule_width(
                ctx,
                input.now,
                input.settings,
                input.pomo,
                media_playing,
                lyrics_ready,
                bag,
                &extras,
                self.pure_capsule_mode,
                cap_s,
            );
            base_width + if ai_notice_count > 0 { ai_notice_count_width(cap_s) } else { 0.0 }
        };
        self.last_desired_capsule_w_pt = desired_full_w;

        if self.capsule_anim_w <= 1.0 || !is_top_capsule {
            self.capsule_anim_w = desired_full_w;
            self.capsule_anim_w_vel = 0.0;
        } else {
            out.animating |= step_spring_1d(
                &mut self.capsule_anim_w,
                &mut self.capsule_anim_w_vel,
                desired_full_w,
                input.dt_anim,
                SpringPreset::ISLAND_MORPH,
                0.22,
                reduce_motion,
            );
        }

        let notch_slim_fade = (1.0 - (slim_t / 0.45).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let collapsed_notch_flare = if is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE * notch_slim_fade
        } else {
            0.0
        };
        let collapsed_notch_flare_h = if is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE_H * notch_slim_fade
        } else {
            0.0
        };
        let cap_h_margin = if is_notch {
            collapsed_notch_flare + 6.0
        } else {
            3.0
        };
        let max_cap_w = self
            .taskbar_capsule_max_w_pt
            .map_or(p.win_w_pt - cap_h_margin * 2.0, |m| {
                (m - cap_h_margin * 2.0).min(p.win_w_pt - cap_h_margin * 2.0)
            })
            .max(capsule_h);
        let slim_w = (112.0 * cap_s).min(max_cap_w);
        let unslim_w = self.capsule_anim_w.min(max_cap_w).max(full_capsule_h);
        let full_capsule_w = unslim_w + (slim_w - unslim_w) * slim_t;
        let capsule_w = (capsule_h + (full_capsule_w - capsule_h) * morph_t)
            .min(max_cap_w)
            .max(capsule_h);
        let effective_capsule_h = if is_top_capsule && p.panel_opens_upward {
            capsule_h.min((p.win_h_pt - 2.0).max(24.0))
        } else {
            capsule_h
        };
        let cap_top_pad = if is_notch {
            0.0
        } else {
            3.0 * (1.0 - slim_t) + 1.5 * slim_t
        };
        let paw_size = PawCushionStyle::floating_size(ui_s);
        let paw_center = Pos2::new(
            p.paw_center_x_in_win
                .clamp(22.0, (p.win_w_pt - 22.0).max(22.0)),
            if is_top_capsule && !p.panel_opens_upward {
                (stage_bounds.min.y + cap_top_pad + effective_capsule_h * 0.5)
                    .clamp(4.0, (p.win_h_pt - 4.0).max(4.0))
            } else if is_top_capsule && p.panel_opens_upward {
                let half_h = (effective_capsule_h * 0.5).max(12.0);
                p.paw_center_y_in_win
                    .clamp(half_h, (p.win_h_pt - half_h).max(half_h))
            } else {
                p.paw_center_y_in_win
                    .clamp(22.0, (p.win_h_pt - 22.0).max(22.0))
            },
        );
        let paw_rect = if is_top_capsule {
            let min_cx = capsule_w * 0.5 + cap_h_margin;
            let max_cx = (p.win_w_pt - capsule_w * 0.5 - cap_h_margin).max(min_cx);
            let cx = paw_center.x.clamp(min_cx, max_cx);
            let cap_cy = if p.panel_opens_upward {
                let min_cy = effective_capsule_h * 0.5 + 1.0;
                let max_cy = (p.win_h_pt - effective_capsule_h * 0.5 - 1.0).max(min_cy);
                paw_center.y.clamp(min_cy, max_cy)
            } else {
                stage_bounds.min.y + cap_top_pad + effective_capsule_h * 0.5
            };
            Rect::from_center_size(
                Pos2::new(cx, cap_cy),
                Vec2::new(capsule_w, effective_capsule_h),
            )
        } else {
            // Keep the smaller ball easy to catch across flight, dragging, and free placement.
            Rect::from_center_size(paw_center, Vec2::splat(2.0 * FLOATING_PAW_RADIUS_PT))
        };
        let bridge_rect = if p.panel_opens_upward && show_collapsed_capsule && morph_t > 0.80 {
            Some(Rect::from_min_max(
                paw_rect.min,
                Pos2::new(paw_rect.max.x, stage_bounds.max.y),
            ))
        } else {
            top_capsule_hover_bridge_rect(
                stage_bounds.min.y,
                paw_rect,
                show_collapsed_capsule,
                morph_t,
            )
        };

        TopCapsuleGeometry {
            collapsed_notch_flare,
            collapsed_notch_flare_h,
            paw_size,
            paw_center,
            paw_rect,
            bridge_rect,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_collapsed_capsule_hover_expand(
        &mut self,
        ctx: &egui::Context,
        input: &TopFixedPawInput<'_>,
        zones: &TopCapsuleZones,
        hover_probe: Option<Pos2>,
        show_collapsed_capsule: bool,
        slim_t: f32,
        morph_t: f32,
        hovered: bool,
        over_paw_orb: bool,
        over_music: bool,
        over_notice_or_inline: bool,
        live_notice: Option<&PawBagPendingItem>,
        out: &mut PawFrameOutput,
    ) {
        // 顶栏/任务栏灵动胶囊鼠标放上自动展开并直达对应组件页：
        // 组件区保留 180ms 轻快起手；左侧猫爪球放宽至 320ms，既保留悬停展开手感，又留出从容快双击切纯胶囊/拖动的窗口。
        if show_collapsed_capsule
            && !self.pure_capsule_mode
            && input.settings.paw_capsule_hover_expand
            && slim_t <= 0.12
            && self.slim_wake_hover_cooldown <= 0.0
            && morph_t > 0.80
            && hovered
            && !over_notice_or_inline
            && self.ai_notices.popover.is_none()
            && live_notice.is_none()
            && !self.notice_popover_open
            && !self.show_context_menu
            && !self.dragging_top_paw
            && !input.gesture_owns_click
            && !input.pointer_down
            && !self.hover_rearm_needed
            && !self.has_pending_paw_orb_double_click()
        {
            self.top_hover_dwell += input.dt_anim;
            out.animating = true;
            let expand_dwell = if over_paw_orb { 0.32 } else { 0.18 };
            if self.top_hover_dwell >= expand_dwell {
                let mut opened_target = false;
                if let Some(probe) = hover_probe {
                    if let Some((r, pid)) = zones.plugin_hit.as_ref() {
                        if r.expand(2.0).contains(probe) {
                            self.open_plugin_panel(pid.clone());
                            opened_target = true;
                        }
                    }
                    if !opened_target {
                        if let Some(target_prov) = zones.ai_session_orb_at(probe, 2.0) {
                            self.open_ai_sessions_tab_for(target_prov);
                            out.commands
                                .push(StageCommand::SetPawTab(PawTab::AiQuota));
                            opened_target = true;
                        }
                    }
                    if !opened_target {
                        if let Some((_, tab, target_arg)) = zones.widget_at(probe) {
                            self.open_capsule_widget_hit(
                                *tab,
                                target_arg.clone(),
                                input.settings,
                                &mut out.commands,
                            );
                            opened_target = true;
                        }
                    }
                    if !opened_target {
                        if let Some((r, tab)) = zones.slot_pill {
                            if r.expand(2.0).contains(probe) {
                                self.open_with_tab(Some(tab), input.settings.paw_default_tab);
                                out.commands.push(StageCommand::SetPawTab(tab));
                                opened_target = true;
                            }
                        }
                    }
                    if !opened_target && (over_music || zones.is_music_at(probe)) {
                        self.open_with_tab(Some(PawTab::Music), input.settings.paw_default_tab);
                        opened_target = true;
                    }
                } else if over_music {
                    self.open_with_tab(Some(PawTab::Music), input.settings.paw_default_tab);
                    opened_target = true;
                }
                if !opened_target {
                    let slot_tab = self.pending_capsule_slot_tab.take();
                    self.open_with_tab(slot_tab, input.settings.paw_default_tab);
                }
                self.opened_by_hover = true;
                self.hover_leave_grace = 0.24;
                self.top_hover_dwell = 0.0;
                ctx.request_repaint();
            }
        } else {
            self.top_hover_dwell = 0.0;
            if !hovered {
                self.hover_rearm_needed = false;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_collapsed_capsule_clicks(
        &mut self,
        input: &TopFixedPawInput<'_>,
        zones: &TopCapsuleZones,
        interact_pos: Option<Pos2>,
        selected_notice: Option<&PawBagPendingItem>,
        live_notice: Option<&PawBagPendingItem>,
        inline_quick_notice: Option<&(PawBagPendingItem, bool)>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) -> bool {
        let mut handled_sub_click = false;
        if let Some(action) = self.pressed_top_messenger.take() {
            if let Some(item) = selected_notice.filter(|item| item.action == action) {
                self.show_context_menu = false;
                if live_notice.is_some() {
                    self.execute_reminder_item(
                        item.clone(),
                        input.settings.paw_default_tab,
                        false,
                        close_now,
                        out,
                    );
                } else {
                    self.execute_bag_action(
                        action,
                        input.settings.paw_default_tab,
                        false,
                        close_now,
                        out,
                    );
                }
            }
            handled_sub_click = true;
        }
        if let Some(cur) = interact_pos.filter(|_| !handled_sub_click) {
            if let Some((r, ref act)) = zones.live_action {
                if r.expand(2.5).contains(cur) {
                    self.execute_reminder_item(
                        act.clone(),
                        input.settings.paw_default_tab,
                        false,
                        close_now,
                        out,
                    );
                    self.hover_rearm_needed = true;
                    out.animating = true;
                    handled_sub_click = true;
                }
            }
            if !handled_sub_click {
                if let Some((r, ref item)) = zones.live_snooze {
                    if r.expand(2.5).contains(cur) {
                        self.execute_notice_snooze(item, out);
                        self.live_notice_key = None;
                        self.live_notice_remaining = 0.0;
                        self.notice_popover_open = false;
                        self.notice_popover_item = None;
                        self.hover_rearm_needed = true;
                        out.animating = true;
                        handled_sub_click = true;
                    }
                }
            }
            if !handled_sub_click {
                if let Some((r, ref item)) = zones.live_ignore {
                    if r.expand(2.5).contains(cur) {
                        self.execute_notice_dismiss(item, out);
                        self.live_notice_key = None;
                        self.live_notice_remaining = 0.0;
                        self.notice_popover_open = false;
                        self.notice_popover_item = None;
                        self.hover_rearm_needed = true;
                        out.animating = true;
                        handled_sub_click = true;
                    }
                }
            }
            if !handled_sub_click {
                let hit_dismiss = zones
                    .live_dismiss
                    .is_some_and(|r| r.expand(3.5).contains(cur))
                    || zones
                        .inline_close_icon
                        .is_some_and(|r| r.expand(3.0).contains(cur));
                if hit_dismiss {
                    self.live_notice_key = None;
                    self.live_notice_remaining = 0.0;
                    self.notice_popover_open = false;
                    self.notice_popover_item = None;
                    self.hover_rearm_needed = true;
                    out.animating = true;
                    handled_sub_click = true;
                }
            }
            if !handled_sub_click && (inline_quick_notice.is_some() || live_notice.is_some()) {
                handled_sub_click = true;
            }
            if !handled_sub_click {
                if let Some(item) = selected_notice {
                    match &item.action {
                        PawBagAction::OpenMessenger(_) => {}
                        PawBagAction::OpenTab(_)
                        | PawBagAction::OpenAiSession { .. }
                        | PawBagAction::OpenLocalPath(_)
                        | PawBagAction::ContextAction(_)
                        | PawBagAction::PluginAction { .. } => {
                            self.execute_reminder_item(
                                item.clone(),
                                input.settings.paw_default_tab,
                                false,
                                close_now,
                                out,
                            );
                        }
                        PawBagAction::DrinkWater
                        | PawBagAction::DoStretch
                        | PawBagAction::CopyOtp(_)
                        | PawBagAction::MarkCareDone(_)
                        | PawBagAction::CompleteTodo(_)
                        | PawBagAction::DismissOnly => {
                            self.toggle_notice_popover(Some(&item.key));
                        }
                    }
                    handled_sub_click = true;
                }
            }
            if !handled_sub_click && zones.more_notices.is_some_and(|r| r.contains(cur)) {
                self.open_with_tab(None, input.settings.paw_default_tab);
                handled_sub_click = true;
            }
            if !handled_sub_click {
                if let Some((r, pid)) = zones.plugin_hit.as_ref() {
                    if r.expand(2.5).contains(cur) {
                        self.open_plugin_panel(pid.clone());
                        handled_sub_click = true;
                    }
                }
            }
            if !handled_sub_click {
                if let Some(target_prov) = zones.ai_session_orb_at(cur, 2.5) {
                    self.open_ai_sessions_tab_for(target_prov);
                    out.commands.push(StageCommand::SetPawTab(PawTab::AiQuota));
                    handled_sub_click = true;
                }
            }
            if !handled_sub_click {
                if let Some((_, tab, focus_id)) = zones.widget_at(cur) {
                    self.open_capsule_widget_hit(
                        *tab,
                        focus_id.clone(),
                        input.settings,
                        &mut out.commands,
                    );
                    handled_sub_click = true;
                }
            }
            if !handled_sub_click {
                if let Some((r, tab)) = zones.slot_pill {
                    if r.expand(2.5).contains(cur) {
                        self.open_with_tab(Some(tab), input.settings.paw_default_tab);
                        out.commands.push(StageCommand::SetPawTab(tab));
                        handled_sub_click = true;
                    }
                }
            }
            if !handled_sub_click && zones.is_music_at(cur) {
                self.open_with_tab(Some(PawTab::Music), input.settings.paw_default_tab);
                out.commands.push(StageCommand::SetPawTab(PawTab::Music));
                handled_sub_click = true;
            }
        }
        handled_sub_click
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_standalone_capsule_drag_and_dblclick(
        &mut self,
        input: &TopFixedPawInput<'_>,
        resp: &egui::Response,
        paw_center: Pos2,
        show_collapsed_capsule: bool,
        morph_t: f32,
        over_paw_orb: bool,
        over_sub_btn: bool,
        pri_released: bool,
        handled_sub_click: bool,
        out: &mut PawFrameOutput,
    ) {
        let p = input.placement;
        // 独立运行且尚未由外层统一手势引擎接管时：仅允许按住百宝袋球拖动，双击百宝袋球切换纯胶囊隐藏桌宠（单击不开关面板）
        if !input.gesture_owns_click {
            let was_dragging_top_paw = self.dragging_top_paw;
            let allow_standalone_drag = if show_collapsed_capsule && morph_t > 0.14 {
                self.last_press_was_paw_orb
            } else {
                true
            };
            if resp.drag_started()
                && allow_standalone_drag
                && !over_sub_btn
                && !self.dragging_top_paw
            {
                if let Some(cur) = input.cursor_in_window {
                    self.dragging_top_paw = true;
                    self.top_drag_grab_offset_x = cur.x - paw_center.x;
                }
            } else if self.dragging_top_paw && input.pointer_down {
                if let Some(cur) = input.cursor_in_window {
                    let wa_w_px = (p.work_area.2 - p.work_area.0).max(1) as f32;
                    let wa_left_pt = p.work_area.0 as f32 / p.monitor_ppp;
                    let wa_w_pt = wa_w_px / p.monitor_ppp;
                    let win_left_pt = p.win_x_px as f32 / p.monitor_ppp;
                    let target_center_screen_pt =
                        win_left_pt + cur.x - self.top_drag_grab_offset_x;
                    let new_ratio =
                        ((target_center_screen_pt - wa_left_pt) / wa_w_pt).clamp(0.03, 0.97);
                    out.commands.push(StageCommand::SetPawTopPosition {
                        top_x: new_ratio,
                        monitor: Some(p.resolved_monitor),
                    });
                }
            } else if self.dragging_top_paw && !input.pointer_down {
                self.dragging_top_paw = false;
            }

            if (resp.clicked() || (pri_released && self.last_press_was_paw_orb))
                && !was_dragging_top_paw
                && !self.dragging_top_paw
                && !handled_sub_click
            {
                self.show_context_menu = false;
                if over_paw_orb
                    && out.paw_pressed_center_win.is_none()
                    && self.consume_paw_orb_double_click()
                {
                    out.commands.push(StageCommand::TogglePureCapsuleMode);
                }
            }
        } else {
            self.dragging_top_paw = false;
        }
        if !input.gesture_owns_click && resp.secondary_clicked() {
            self.show_context_menu = !self.show_context_menu;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_collapsed_top_capsule_area(
        &mut self,
        ctx: &egui::Context,
        input: &TopFixedPawInput<'_>,
        bag: &PawBagSummary,
        bt_devices: &[crate::assist::bluetooth::BtDevice],
        sys_bat: Option<(u8, bool)>,
        style: &PawCushionStyle,
        skin: &DesktopSkinPalette,
        geom: &TopCapsuleGeometry,
        stage_bounds: Rect,
        show_collapsed_capsule: bool,
        is_notch: bool,
        hovering_files: bool,
        cover_tex: Option<&TextureHandle>,
        live_notice: Option<&PawBagPendingItem>,
        inline_quick_notice: Option<&(PawBagPendingItem, bool)>,
        has_compact_single_line_live: bool,
        ai_notice: Option<&AiNoticeCard>,
        ai_notice_count: usize,
        morph_t: f32,
        slim_t: f32,
        cap_s: f32,
        reduce_motion: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let previous_popover_rect = self.top_last_popover_rect;
        let bridge_hovered = geom
            .bridge_rect
            .zip(input.cursor_in_window)
            .is_some_and(|(r, pt)| r.contains(pt));
        let cursor_inside_stage = input
            .cursor_in_window
            .is_some_and(|pt| stage_bounds.expand(2.0).contains(pt));
        let interact_pos = input
            .cursor_in_window
            .or_else(|| ctx.input(|i| i.pointer.interact_pos()));
        let area = egui::Area::new(Id::new("peeko_top_paw_btn"))
            .order(Order::Middle)
            .fixed_pos(geom.paw_rect.min)
            .default_size(geom.paw_rect.size())
            .constrain_to(stage_bounds)
            .fade_in(false)
            .show(ctx, |ui| {
                let (alloc_r, resp) =
                    ui.allocate_exact_size(geom.paw_rect.size(), Sense::click_and_drag());
                let hovered = cursor_inside_stage && (resp.hovered() || bridge_hovered);
                out.animating |= step_anim(
                    &mut self.top_hover_t,
                    if hovered { 1.0 } else { 0.0 },
                    input.dt_anim,
                    14.0,
                    reduce_motion,
                );
                let mut zones = TopCapsuleZones::default();
                if show_collapsed_capsule && morph_t > 0.14 {
                    if let Some(wait) =
                        self.collapsed_capsule_toolbox_tick_wait(input.now, input.settings)
                    {
                        ctx.request_repaint_after(wait);
                    }
                    let extras = CapsuleExtras {
                        weather: input.weather,
                        bt_devices,
                        sys_bat,
                        ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                        ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                        ai_selected_windows: Some(&self.ai_selected_window_by_account),
                        ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                        ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                        stock_snapshot: self.stock_snapshot.as_deref(),
                        plugin_capsules: &self.plugin_capsules,
                        toolbox_state: Some(&self.toolbox_state),
                    };
                    let surface_painter = if is_notch {
                        ctx.layer_painter(ui.layer_id()).with_clip_rect(stage_bounds)
                    } else {
                        ui.painter().clone()
                    };
                    let notch_cfg = is_notch
                        .then_some((geom.collapsed_notch_flare, geom.collapsed_notch_flare_h));
                    let center_snap = active_center_snap(ctx);
                    let snap_dip_y = center_snap
                        .filter(|fb| fb.active && fb.snapped && !reduce_motion)
                        .map(|fb| {
                            let t = fb.snapped_elapsed;
                            if t < 0.26 {
                                let dir = if input.placement.panel_opens_upward { -1.0 } else { 1.0 };
                                dir * 1.5 * cap_s * (t / 0.26 * std::f32::consts::PI).sin()
                            } else {
                                0.0
                            }
                        })
                        .unwrap_or(0.0);
                    let capsule_draw_r = alloc_r.translate(Vec2::new(0.0, snap_dip_y));
                    zones = paint_top_island_capsule_with_surface(
                        ui.painter(),
                        &surface_painter,
                        capsule_draw_r,
                        style,
                        skin,
                        self.top_hover_t,
                        self.top_paw_alpha,
                        true,
                        morph_t,
                        slim_t,
                        notch_cfg,
                        input.now,
                        input.settings,
                        input.pomo,
                        input.media,
                        cover_tex,
                        input.lyrics,
                        bag,
                        &extras,
                        live_notice,
                        inline_quick_notice.map(|(item, snooze)| (item, *snooze)),
                        self.live_notice_elapsed,
                        interact_pos,
                        input.life_time,
                        self.pure_capsule_mode,
                        ai_notice,
                        ai_notice_count,
                        cap_s,
                    );
                    if let Some(fb) = center_snap.filter(|fb| fb.active) {
                        out.animating |= paint_center_snap_feedback(
                            &surface_painter,
                            capsule_draw_r,
                            fb,
                            skin,
                            self.top_paw_alpha,
                            reduce_motion,
                            input.placement.panel_opens_upward,
                            cap_s,
                        );
                    }
                    out.animating |= zones.marquee_animating;
                } else {
                    let (mag_off, mag_anim) = magnetic_pull_offset(
                        ctx,
                        Id::new("peeko_mag_top_sphere"),
                        alloc_r.center(),
                        interact_pos,
                        geom.paw_size * 0.92,
                        2.8,
                        reduce_motion,
                    );
                    out.animating |= mag_anim;
                    let draw_center = alloc_r.center() + mag_off;
                    let (focus_frac, music_playing, pending_accent, bag_icon, bag_dot) =
                        sphere_ambient_params(input.pomo, input.media, input.settings, bag);
                    paint_sphere_ambient_status(
                        ui.painter(),
                        draw_center,
                        geom.paw_size,
                        focus_frac,
                        music_playing,
                        input.life_time,
                        pending_accent,
                        self.top_paw_alpha,
                    );
                    if music_playing && !reduce_motion {
                        out.animating = true;
                    }
                    paint_treasure_bag_cushion_rotated(
                        ui.painter(),
                        draw_center,
                        geom.paw_size,
                        style,
                        self.top_hover_t,
                        self.open,
                        self.top_paw_alpha,
                        bag_icon,
                        bag_dot,
                        self.sphere_spin_rad,
                    );
                    if self.pending_charge_ratio.is_some()
                        || self.aiming_ring_active
                        || self.near_cat_return_glow
                    {
                        paint_sphere_charge_ring(
                            ui.painter(),
                            draw_center,
                            geom.paw_size,
                            self.pending_charge_ratio.unwrap_or(1.0),
                            self.aiming_ring_active || self.near_cat_return_glow,
                            self.top_paw_alpha,
                        );
                    }
                }

                if hovering_files {
                    let drag_col = skin.caramel.gamma_multiply(self.top_paw_alpha);
                    if is_notch && show_collapsed_capsule && morph_t > 0.14 {
                        let drag_painter =
                            ctx.layer_painter(ui.layer_id()).with_clip_rect(stage_bounds);
                        let notch_rad = crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS
                            .min(alloc_r.height() * 0.5);
                        let pts = crate::ui::notch_shape::notch_outline(
                            alloc_r,
                            geom.collapsed_notch_flare,
                            geom.collapsed_notch_flare_h,
                            notch_rad,
                        );
                        if pts.len() >= 2 {
                            drag_painter
                                .add(egui::Shape::line(pts, Stroke::new(1.8 * cap_s, drag_col)));
                        }
                    } else {
                        let ring_radius = alloc_r.height().min(alloc_r.width()) * 0.5;
                        ui.painter().rect_stroke(
                            alloc_r,
                            ring_radius,
                            Stroke::new(1.8 * cap_s, drag_col),
                            StrokeKind::Outside,
                        );
                    }
                    let drop_hit = alloc_r.expand(4.0).intersect(stage_bounds);
                    if drop_hit.is_positive() {
                        out.interactive_rects.push(drop_hit);
                    }
                }

                let over_music = interact_pos.is_some_and(|cur| zones.is_music_at(cur));
                let over_inline_btn = interact_pos.is_some_and(|cur| {
                    zones
                        .live_action
                        .as_ref()
                        .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                        || zones
                            .live_snooze
                            .as_ref()
                            .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                        || zones
                            .live_ignore
                            .as_ref()
                            .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                        || zones
                            .live_dismiss
                            .is_some_and(|r| r.expand(3.0).contains(cur))
                        || zones
                            .inline_close_icon
                            .is_some_and(|r| r.expand(3.0).contains(cur))
                });
                if hovered || self.dragging_top_paw {
                    let over_caption = interact_pos
                        .is_some_and(|cur| zones.music_caption.is_some_and(|r| r.contains(cur)));
                    let over_orb_cursor = show_collapsed_capsule
                        && morph_t > 0.14
                        && interact_pos.is_some_and(|cur| {
                            zones.paw_orb.is_some_and(|r| r.expand(3.0).contains(cur))
                        });
                    let over_messenger_icon = interact_pos.is_some_and(|cur| {
                        zones
                            .event_icon
                            .is_some_and(|r| r.expand(2.0).contains(cur))
                    });
                    ctx.set_cursor_icon(if self.dragging_top_paw {
                        CursorIcon::Grabbing
                    } else if inline_quick_notice.is_some() || has_compact_single_line_live {
                        if over_inline_btn || over_messenger_icon {
                            CursorIcon::PointingHand
                        } else {
                            CursorIcon::Default
                        }
                    } else if over_orb_cursor {
                        CursorIcon::Grab
                    } else if over_caption {
                        CursorIcon::Default
                    } else {
                        CursorIcon::PointingHand
                    });
                }

                let hover_probe = interact_pos.map(|p| {
                    if alloc_r.contains(p) {
                        p
                    } else {
                        Pos2::new(p.x, alloc_r.center().y)
                    }
                });
                let notice_hit_at = |pos: Pos2| {
                    zones
                        .notice_slots
                        .iter()
                        .any(|r| r.expand(3.0).contains(pos))
                        || zones.notice_at(pos).is_some()
                        || zones
                            .more_notices
                            .is_some_and(|r| r.expand(2.0).contains(pos))
                        || zones
                            .event_icon
                            .is_some_and(|r| r.expand(2.0).contains(pos))
                };
                let over_notice_or_inline = inline_quick_notice.is_some()
                    || over_inline_btn
                    || interact_pos.is_some_and(notice_hit_at)
                    || (hovered && hover_probe.is_some_and(notice_hit_at));
                let ai_target = interact_pos.and_then(|pos| {
                    if zones.ai_notice_dismiss.is_some_and(|r| r.contains(pos)) {
                        ai_notice.map(|card| AiNoticeHit::Dismiss(card.key.clone()))
                    } else if zones.ai_notice_count.is_some_and(|r| r.contains(pos)) {
                        Some(AiNoticeHit::Popover(AiNoticePopover::List))
                    } else if zones.ai_notice_summary.is_some_and(|r| r.contains(pos)) {
                        ai_notice.map(|card| AiNoticeHit::Popover(AiNoticePopover::Detail(card.key.clone())))
                    } else {
                        None
                    }
                });
                let mut ai_focused = false;
                let ai_keyboard_target = [
                    zones.ai_notice_summary.zip(ai_notice).map(|(rect, card)| {
                        (rect, AiNoticeHit::Popover(AiNoticePopover::Detail(card.key.clone())))
                    }),
                    zones
                        .ai_notice_count
                        .map(|rect| (rect, AiNoticeHit::Popover(AiNoticePopover::List))),
                    zones.ai_notice_dismiss.zip(ai_notice).map(|(rect, card)| {
                        (rect, AiNoticeHit::Dismiss(card.key.clone()))
                    }),
                ]
                .into_iter()
                .flatten()
                .find_map(|(rect, target)| {
                    let id = match &target {
                        AiNoticeHit::Popover(AiNoticePopover::List) => {
                            Id::new("pawkit_ai_notice_count")
                        }
                        AiNoticeHit::Popover(AiNoticePopover::Detail(key)) => {
                            Id::new("pawkit_ai_notice_summary").with(key)
                        }
                        AiNoticeHit::Dismiss(key) => {
                            Id::new("pawkit_ai_notice_dismiss").with(key)
                        }
                    };
                    let button = ui.interact(rect, id, Sense::click());
                    if button.has_focus() {
                        ai_focused = true;
                        ui.painter().rect_stroke(rect.shrink(2.0), 8.0, Stroke::new(1.0_f32, skin.sapphire), egui::StrokeKind::Inside);
                    }
                    (button.has_focus() && ctx.input(|i| {
                        i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)
                    })).then_some(target)
                });
                self.ai_notices.hold_key = ai_notice.filter(|_| ai_target.is_some() || ai_focused)
                    .map(|card| card.key.clone());
                if ai_target.is_some() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                let over_notice_or_inline = over_notice_or_inline || ai_target.is_some();
                let over_sub_btn = over_notice_or_inline
                    || interact_pos.is_some_and(|cur| {
                        zones
                            .slot_pill
                            .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                            || zones.widget_at(cur).is_some()
                            || zones
                                .plugin_hit
                                .as_ref()
                                .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                            || zones
                                .ai_session_hit
                                .is_some_and(|r| r.expand(2.0).contains(cur))
                    });

                let over_paw_orb = interact_pos.is_some_and(|cur| {
                    if show_collapsed_capsule && morph_t > 0.14 {
                        zones.paw_orb.is_some_and(|r| r.expand(3.5 * cap_s).contains(cur))
                    } else {
                        alloc_r.expand(2.0).contains(cur)
                    }
                });

                self.handle_collapsed_capsule_hover_expand(
                    ctx,
                    input,
                    &zones,
                    hover_probe,
                    show_collapsed_capsule,
                    slim_t,
                    morph_t,
                    hovered,
                    over_paw_orb,
                    over_music,
                    over_notice_or_inline,
                    live_notice,
                    out,
                );

                let (pri_pressed, sec_pressed) = ctx.input(|i| {
                    (
                        i.pointer.button_pressed(egui::PointerButton::Primary),
                        i.pointer.button_pressed(egui::PointerButton::Secondary),
                    )
                });
                if pri_pressed {
                    self.ai_notices.pressed_target = ai_target.clone();
                    self.note_paw_orb_press(over_paw_orb);
                }
                if hovered || resp.is_pointer_button_down_on() || over_paw_orb {
                    let allow_capsule_drag = if show_collapsed_capsule && morph_t > 0.14 {
                        over_paw_orb
                    } else {
                        true
                    };
                    if pri_pressed && allow_capsule_drag && !over_sub_btn {
                        self.show_context_menu = false;
                        out.paw_pressed_center_win = Some(alloc_r.center());
                        out.paw_pressed_kind = Some(PawPressKind::Primary);
                    } else if sec_pressed && allow_capsule_drag {
                        out.paw_pressed_center_win = Some(alloc_r.center());
                        out.paw_pressed_kind = Some(PawPressKind::Secondary);
                    }
                }

                let selected_notice = interact_pos.and_then(|pos| {
                    if let Some(live) = live_notice {
                        if zones
                            .event_icon
                            .is_some_and(|rect| rect.expand(2.0).contains(pos))
                        {
                            return Some(live);
                        }
                    }
                    let index = zones.notice_at(pos).or_else(|| {
                        zones
                            .event_icon
                            .filter(|rect| rect.expand(2.0).contains(pos))
                            .map(|_| 0)
                    })?;
                    bag.items.get(index)
                });
                let pressed_notice_id = Id::new("peeko_top_pressed_notice_key");
                let pri_released =
                    ctx.input(|i| i.pointer.button_released(egui::PointerButton::Primary));
                let pointer_target = if pri_released {
                    self.ai_notices.pressed_target.take().filter(|pressed| ai_target.as_ref() == Some(pressed))
                } else { None };
                let ai_handled = if let Some(hit) = pointer_target.or(ai_keyboard_target) {
                    match hit {
                        AiNoticeHit::Dismiss(key) => {
                            self.ai_notices.dismiss_banner(&key);
                            if self.reminder_dispatch_key.as_deref() == Some(key.as_str()) {
                                self.reminder_dispatch_key = None;
                            }
                            out.commands.push(StageCommand::DismissReminder { id: key });
                            self.hover_rearm_needed = true;
                            out.animating = true;
                            ctx.request_repaint();
                        }
                        AiNoticeHit::Popover(target) => {
                            let next_popover = if self.ai_notices.popover.as_ref() == Some(&target) {
                                None
                            } else {
                                Some(target)
                            };
                            if next_popover.is_some() {
                                self.notice_popover_open = false;
                                self.notice_popover_item = None;
                            }
                            self.ai_notices.popover = next_popover;
                            self.ai_notices.capture_started = false;
                            self.hover_rearm_needed = true;
                            ctx.request_repaint();
                        }
                    }
                    true
                } else { false };
                if pri_pressed {
                    self.pressed_top_messenger = selected_notice
                        .map(|item| &item.action)
                        .filter(|action| matches!(action, PawBagAction::OpenMessenger(_)))
                        .cloned();
                    let non_msg_key = selected_notice
                        .filter(|item| !matches!(item.action, PawBagAction::OpenMessenger(_)))
                        .map(|item| item.key.clone());
                    ctx.data_mut(|d| d.insert_temp(pressed_notice_id, non_msg_key));
                }
                let fallback_notice_click = if pri_released {
                    let prev: Option<String> = ctx.data_mut(|d| {
                        let v = d.get_temp::<Option<String>>(pressed_notice_id).flatten();
                        d.insert_temp::<Option<String>>(pressed_notice_id, None);
                        v
                    });
                    prev.is_some()
                        && selected_notice
                            .is_some_and(|item| Some(item.key.as_str()) == prev.as_deref())
                } else {
                    false
                };

                // 消息在按下时选中目标，松开时确认仍是同一个入口。
                let handled_sub_click = if ai_handled {
                    true
                } else if ai_target.is_none() && (resp.clicked() || fallback_notice_click)
                    && !resp.dragged()
                    && !self.dragging_top_paw
                {
                    self.handle_collapsed_capsule_clicks(
                        input,
                        &zones,
                        interact_pos,
                        selected_notice,
                        live_notice,
                        inline_quick_notice,
                        close_now,
                        out,
                    )
                } else {
                    false
                };

                self.handle_standalone_capsule_drag_and_dblclick(
                    input,
                    &resp,
                    geom.paw_center,
                    show_collapsed_capsule,
                    morph_t,
                    over_paw_orb,
                    over_sub_btn,
                    pri_released,
                    handled_sub_click,
                    out,
                );
            });
        let mut drawn = area.response.rect.intersect(stage_bounds);
        if drawn.is_positive() {
            self.top_last_paw_rect = Some(drawn);
            if is_notch
                && show_collapsed_capsule
                && morph_t > 0.14
                && geom.collapsed_notch_flare > 0.05
            {
                let ear_rect = crate::ui::notch_shape::notch_ear_visual_rect(
                    drawn,
                    geom.collapsed_notch_flare,
                    geom.collapsed_notch_flare_h,
                )
                .intersect(stage_bounds);
                if ear_rect.is_positive() {
                    out.visual_extra_rects.push(ear_rect);
                }
            }
            if slim_t <= 0.45 {
                if let Some(br) = geom.bridge_rect {
                    let bridge_hit = br.intersect(stage_bounds);
                    if bridge_hit.is_positive() {
                        drawn = drawn.union(bridge_hit);
                    }
                }
            }
            out.interactive_rects.push(drawn);
        }

        // 轻量提醒详情浮卡：支持多条提醒清单与自由悬浮球（FreeStay）；
        // 顶部/任务栏收起态单条轻提醒已原地变形融入胶囊本体，不再在下方叠加第二张独立浮卡。
        let wants_inline_popover_now = show_collapsed_capsule
            && slim_t < 0.35
            && !self.pure_capsule_mode
            && self.notice_popover_open
            && !bag.items.is_empty()
            && live_notice.is_none()
            && notices::select_inline_quick_notice(bag, self.notice_popover_item.as_deref())
                .is_some();
        if wants_inline_popover_now && inline_quick_notice.is_none() {
            out.animating = true;
            ctx.request_repaint();
        }
        if !self.open
            && slim_t < 0.35
            && self.notice_popover_open
            && self.ai_notices.popover.is_none()
            && !bag.items.is_empty()
            && !wants_inline_popover_now
        {
            self.top_last_popover_rect = self.render_collapsed_notice_popover(
                ctx,
                stage_bounds,
                geom.paw_rect,
                bag,
                input.settings.paw_default_tab,
                cap_s,
                close_now,
                out,
            );
            if let Some(pr) = self.top_last_popover_rect {
                out.interactive_rects.push(pr);
            }
        } else {
            self.top_last_popover_rect = None;
        }
        if show_collapsed_capsule && self.ai_notices.popover.is_some() {
            let outside = input.pointer_pressed && interact_pos.is_some_and(|pt| {
                !geom.paw_rect.contains(pt)
                    && !previous_popover_rect.is_some_and(|rect| rect.contains(pt))
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) || outside {
                self.ai_notices.popover = None;
                self.hover_rearm_needed = true;
            } else if let Some(rect) = self.render_ai_notice_popover(
                ctx, stage_bounds, geom.paw_rect, input.placement.panel_opens_upward, skin, out,
            ) {
                self.top_last_popover_rect = Some(rect);
                out.interactive_rects.push(rect);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_expanded_top_panel_area(
        &mut self,
        ctx: &egui::Context,
        input: &mut TopFixedPawInput<'_>,
        bag: &PawBagSummary,
        bt_devices: &[crate::assist::bluetooth::BtDevice],
        sys_bat: Option<(u8, bool)>,
        enabled_tabs: &[PawTab],
        style: &PawCushionStyle,
        skin: &DesktopSkinPalette,
        geom: &TopCapsuleGeometry,
        stage_bounds: Rect,
        is_top_capsule: bool,
        is_notch: bool,
        hovering_files: bool,
        cover_tex: Option<&TextureHandle>,
        live_notice: Option<&PawBagPendingItem>,
        inline_quick_notice: Option<&(PawBagPendingItem, bool)>,
        progress: f32,
        morph_t: f32,
        slim_t: f32,
        cap_s: f32,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let p = input.placement;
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
        let panel_h_margin = if is_notch {
            crate::ui::notch_shape::NOTCH_EXPANDED_FLARE + 6.0
        } else {
            4.0
        };
        let panel_w = if is_top_capsule {
            panel_sz.x.min((p.win_w_pt - panel_h_margin * 2.0).max(256.0))
        } else {
            panel_sz.x.min((p.win_w_pt - 8.0).max(240.0))
        };
        let panel_h = if is_top_capsule && p.panel_opens_upward {
            panel_sz.y.min((geom.paw_rect.top() - 8.0).max(104.0))
        } else if is_top_capsule {
            panel_sz.y.min((p.win_h_pt - 8.0).max(104.0))
        } else if p.panel_opens_upward {
            panel_sz.y.min((geom.paw_rect.top() - 8.0).max(104.0))
        } else {
            panel_sz
                .y
                .min((p.win_h_pt - geom.paw_rect.bottom() - 8.0).max(104.0))
        };
        let cx = geom.paw_center.x.clamp(
            panel_w * 0.5 + panel_h_margin,
            (p.win_w_pt - panel_w * 0.5 - panel_h_margin).max(panel_w * 0.5 + panel_h_margin),
        );
        let (anchor, pivot) = if is_top_capsule && p.panel_opens_upward {
            (
                Pos2::new(cx, (geom.paw_rect.top() - 6.0).max(4.0)),
                egui::Align2::CENTER_BOTTOM,
            )
        } else if is_top_capsule {
            let top_y = if is_notch {
                stage_bounds.min.y
            } else {
                stage_bounds.min.y + 3.0
            };
            (Pos2::new(cx, top_y), egui::Align2::CENTER_TOP)
        } else if p.panel_opens_upward {
            (
                Pos2::new(cx, (geom.paw_rect.top() - 6.0).max(4.0)),
                egui::Align2::CENTER_BOTTOM,
            )
        } else {
            (
                Pos2::new(cx, geom.paw_rect.bottom() + 6.0),
                egui::Align2::CENTER_TOP,
            )
        };
        let notch_flare = if is_notch {
            egui::lerp(
                crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE
                    ..=crate::ui::notch_shape::NOTCH_EXPANDED_FLARE,
                progress,
            )
        } else {
            0.0
        };
        let notch_flare_h = if is_notch {
            egui::lerp(
                crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE_H
                    ..=crate::ui::notch_shape::NOTCH_EXPANDED_FLARE_H,
                progress,
            )
        } else {
            0.0
        };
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
            bag,
            unreads_count: input.unreads.len(),
        };
        let panel_rect = self.render_panel_area(
            ctx,
            stage_bounds,
            anchor,
            pivot,
            panel_w,
            panel_h,
            input.settings.stage_scale,
            style,
            is_top_capsule.then_some(TopPanelReveal {
                capsule: geom.paw_rect,
                progress,
                is_notch,
                notch_flare,
                notch_flare_h,
            }),
            is_top_capsule.then_some(geom.paw_center),
            input.gesture_owns_click,
            body,
            close_now,
            out,
            None,
        );
        self.top_last_panel_rect = Some(panel_rect);
        // Only the visible portion is clickable, not the reserved transparent canvas.
        let hit_rect = if self.open { panel_rect } else { geom.paw_rect };
        let hit_expand = if hovering_files { 4.0 } else { 2.0 };
        out.interactive_rects
            .push(hit_rect.expand(hit_expand).intersect(stage_bounds));
        if hovering_files {
            let drop_hit = geom.paw_rect.expand(4.0).intersect(stage_bounds);
            if drop_hit.is_positive() {
                out.interactive_rects.push(drop_hit);
            }
        }
        let compact_alpha = (1.0 - progress / 0.54).clamp(0.0, 1.0) * self.top_paw_alpha;
        if is_top_capsule && compact_alpha > 0.02 {
            let painter = ctx.layer_painter(egui::LayerId::new(
                Order::Foreground,
                Id::new("peeko_paw_main_panel"),
            ));
            let extras = CapsuleExtras {
                weather: input.weather,
                bt_devices,
                sys_bat,
                ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                ai_selected_windows: Some(&self.ai_selected_window_by_account),
                ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                stock_snapshot: self.stock_snapshot.as_deref(),
                plugin_capsules: &self.plugin_capsules,
                toolbox_state: Some(&self.toolbox_state),
            };
            let surface_painter = painter.with_clip_rect(stage_bounds);
            let notch_cfg =
                is_notch.then_some((geom.collapsed_notch_flare, geom.collapsed_notch_flare_h));
            paint_top_island_capsule_with_surface(
                &painter,
                &surface_painter,
                geom.paw_rect,
                style,
                skin,
                0.0,
                compact_alpha,
                false,
                morph_t,
                slim_t,
                notch_cfg,
                input.now,
                input.settings,
                input.pomo,
                input.media,
                cover_tex,
                input.lyrics,
                bag,
                &extras,
                live_notice,
                inline_quick_notice.map(|(item, snooze)| (item, *snooze)),
                self.live_notice_elapsed,
                None,
                input.life_time,
                self.pure_capsule_mode,
                None,
                0,
                cap_s,
            );
            if hovering_files {
                let drag_col = skin.caramel.gamma_multiply(compact_alpha);
                if is_notch {
                    let drag_painter = painter.with_clip_rect(stage_bounds);
                    let notch_rad = crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS
                        .min(geom.paw_rect.height() * 0.5);
                    let pts = crate::ui::notch_shape::notch_outline(
                        geom.paw_rect,
                        geom.collapsed_notch_flare,
                        geom.collapsed_notch_flare_h,
                        notch_rad,
                    );
                    if pts.len() >= 2 {
                        drag_painter
                            .add(egui::Shape::line(pts, Stroke::new(1.8 * cap_s, drag_col)));
                    }
                } else {
                    let ring_radius = geom.paw_rect.height().min(geom.paw_rect.width()) * 0.5;
                    painter.rect_stroke(
                        geom.paw_rect,
                        ring_radius,
                        Stroke::new(1.8 * cap_s, drag_col),
                        StrokeKind::Outside,
                    );
                }
            }
        }

        let temp_for_vp = self
            .temp_unlisted_tab
            .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
        let visual_pages = build_visual_pages(enabled_tabs, temp_for_vp, self.active_tab);
        let total_pages = visual_pages.len() + self.plugin_panels.len();
        let ime_active_nav = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
        if self.open
            && !self.reminders_page_open
            && !out.editing_text
            && !ime_active_nav
            && total_pages > 1
        {
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                self.step_workbench_page(enabled_tabs, false, out);
            } else if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                self.step_workbench_page(enabled_tabs, true, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_open_panel_dismiss_and_hover_guard(
        &mut self,
        ctx: &egui::Context,
        input: &TopFixedPawInput<'_>,
        paw_rect: Rect,
        is_top_capsule: bool,
        was_open: bool,
        close_now: bool,
        hovering_files: bool,
        dropped_files: bool,
        out: &mut PawFrameOutput,
    ) {
        let p = input.placement;
        let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
        if self.open {
            if close_now || (!ime_active && ctx.input(|i| i.key_pressed(Key::Escape))) {
                self.close();
            } else if input.pointer_pressed {
                if let Some(cpos) = input.cursor_in_window {
                    let in_panel = self
                        .top_last_panel_rect
                        .is_some_and(|r| r.expand(8.0).contains(cpos));
                    let in_paw = self
                        .top_last_paw_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_bar = self
                        .top_last_bar_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_menu = self
                        .top_last_ctx_menu_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    if !self.pinned_open
                        && !ime_active
                        && !in_panel
                        && !in_paw
                        && !in_bar
                        && !in_menu
                    {
                        self.close();
                        out.dismiss_press_latch = true;
                    } else if self.show_context_menu
                        && !in_menu
                        && !ctx.input(|i| i.pointer.secondary_pressed())
                    {
                        self.show_context_menu = false;
                    }
                }
            } else if is_top_capsule {
                let cur_panel_rect = self.top_last_panel_rect;
                if let (Some(cur), Some(prev)) = (cur_panel_rect, self.prev_open_panel_rect) {
                    let shrank = if p.panel_opens_upward {
                        cur.top() > prev.top() + 0.8
                    } else {
                        cur.bottom() < prev.bottom() - 0.8
                    };
                    if shrank {
                        self.hover_shrink_guard_rect = Some(match self.hover_shrink_guard_rect {
                            Some(existing) => existing.union(prev),
                            None => prev,
                        });
                        self.panel_shrink_guard_age = 0.0;
                    }
                }
                let height_shrinking = cur_panel_rect
                    .zip(self.prev_open_panel_rect)
                    .is_some_and(|(cur, prev)| {
                        if p.panel_opens_upward {
                            (cur.top() - prev.top()).abs() > 0.5
                        } else {
                            (cur.bottom() - prev.bottom()).abs() > 0.5
                        }
                    });
                self.prev_open_panel_rect = cur_panel_rect;
                if self.hover_shrink_guard_rect.is_some() {
                    self.panel_shrink_guard_age += input.dt_anim;
                }

                let in_live_panel = input.cursor_in_window.is_some_and(|cpos| {
                    cur_panel_rect.is_some_and(|r| r.expand(14.0).contains(cpos))
                        || paw_rect.expand(10.0).contains(cpos)
                });
                let in_shrink_guard = input.cursor_in_window.is_some_and(|cpos| {
                    self.hover_shrink_guard_rect
                        .is_some_and(|g| g.expand(14.0).contains(cpos))
                });

                if self.hover_shrink_guard_rect.is_some() {
                    if !in_shrink_guard && !in_live_panel {
                        // 用户主动将鼠标移出了原有高水位包络区：立即解除保护并恢复常规收起
                        self.hover_shrink_guard_rect = None;
                    } else if !height_shrinking
                        && self.panel_shrink_guard_age > 0.25
                        && input.cursor_in_window.is_some_and(|cpos| {
                            cur_panel_rect.is_some_and(|r| {
                                if p.panel_opens_upward {
                                    cpos.x >= r.left() - 6.0
                                        && cpos.x <= r.right() + 6.0
                                        && cpos.y >= r.top() + 4.0
                                        && cpos.y <= r.bottom() + 6.0
                                } else {
                                    cpos.x >= r.left() - 6.0
                                        && cpos.x <= r.right() + 6.0
                                        && cpos.y >= r.top() - 6.0
                                        && cpos.y <= r.bottom() - 4.0
                                }
                            })
                        })
                    {
                        // 面板高度收缩稳定且鼠标主动回到了新面板内：平滑释放高水位保护
                        self.hover_shrink_guard_rect = None;
                    }
                }

                let cursor_inside = in_live_panel || in_shrink_guard;
                if cursor_inside {
                    self.pointer_entered_open_panel = true;
                    self.hover_leave_grace = 0.22;
                } else if !self.pinned_open
                    && (self.opened_by_hover || self.pointer_entered_open_panel)
                {
                    if out.editing_text
                        || ime_active
                        || input.pointer_down
                        || self.show_context_menu
                        || hovering_files
                        || dropped_files
                    {
                        self.hover_leave_grace = 0.22;
                    } else {
                        self.hover_leave_grace -= input.dt_anim;
                        out.animating = true;
                        if self.hover_leave_grace <= 0.0 {
                            self.close();
                        }
                    }
                }
            }
        } else if self.notice_popover_open && !was_open {
            if !ime_active && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.notice_popover_open = false;
                self.notice_popover_item = None;
                out.animating = true;
            } else if input.pointer_pressed {
                if let Some(cpos) = input.cursor_in_window {
                    let in_pop = self
                        .top_last_popover_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_paw = self
                        .top_last_paw_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    if !in_pop && !in_paw {
                        self.notice_popover_open = false;
                        self.notice_popover_item = None;
                        out.animating = true;
                    }
                }
            }
        }
    }

    /// 在独立顶部透明视口（`TopFixed` / `FreeStay` 模式 `"PawkitTopPaw"`）中渲染灵动胶囊、避让细线与展开面板。
    pub fn render_top_fixed(
        &mut self,
        ctx: &egui::Context,
        mut input: TopFixedPawInput<'_>,
    ) -> PawFrameOutput {
        self.last_top_cursor_in_window = input.cursor_in_window;
        let mut out = PawFrameOutput::default();
        let now_min = (input.now.hour() * 60 + input.now.minute()) as u16;
        let skin = resolve_effective_desktop_skin(
            ctx,
            input.settings,
            now_min,
            system_prefers_dark(ctx),
        );
        set_desktop_skin(ctx, skin);

        let p = input.placement;
        let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(p.win_w_pt, p.win_h_pt));
        let reduce_motion = input.settings.paw_reduce_motion;
        let ui_s = stage_ui_scale(input.settings.stage_scale);
        let style = PawCushionStyle::from_preset(
            input.settings.paw_preset,
            input.settings.paw_custom_color,
        );

        let cur_track_key = input.media.map(|m| m.track_key()).unwrap_or_default();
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
            input.is_top_fixed_mode,
        );
        self.add_pending_notices(&mut bag, input.settings, input.now.timestamp());
        self.prune_ai_low_quota_acks(input.settings);

        let morph_t = self
            .top_capsule_morph_t
            .unwrap_or(if input.is_top_fixed_mode { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        // 仅在固定于屏幕顶边或任务栏且未被拉离时才呈现灵动胶囊；一经拉离立即恢复纯净圆球
        let is_top_capsule = input.is_top_fixed_mode && morph_t > 0.80;
        let is_notch = is_top_capsule
            && !p.panel_opens_upward
            && input.settings.paw_top_shape == PawTopShape::Notch;
        let (hovering_files, dropped_files) =
            self.handle_capsule_file_drag(ctx, input.settings.paw_default_tab, &mut out);
        let was_open = self.open;
        let show_collapsed_capsule = is_top_capsule && !was_open;
        if is_top_capsule {
            out.animating |= self.step_panel_reveal(input.dt_anim, reduce_motion);
        }
        let progress = self.panel_t.clamp(0.0, 1.0);
        let showing_top_panel = is_top_capsule && (was_open || progress > 0.004);
        let cap_s = ui_s.min(1.06);
        let ai_enabled = show_collapsed_capsule
            && input.settings.paw_treasure_bag_events
            && input.settings.reminder_targets(crate::config::ReminderGroup::Other, true, true).1
            && !self.ai_notices.locked
            && input.settings.paw_visibility != PawVisibility::Hidden
            && !self.show_context_menu && !hovering_files;
        let ai_notice = (ai_enabled && input.top_presents).then(|| {
            let key = self.reminder_dispatch_key.as_deref()?;
            self.ai_notices.get(key).cloned()
        }).flatten();
        let ai_notice_count = if ai_enabled {
            self.ai_notices.badge_count(ai_notice.as_ref().map(|card| card.key.as_str()))
        } else {
            self.ai_notices.popover = None;
            self.ai_notices.hold_key = None;
            0
        };
        let multiple_notices = bag.items.len() > 1;

        let (slim_t, live_banner_wakes_top) = self.step_top_avoid_slim(
            &input,
            &bag,
            stage_bounds,
            show_collapsed_capsule,
            hovering_files,
            ai_notice.is_some() || (ai_enabled && self.ai_notices.popover.is_some()),
            cap_s,
            reduce_motion,
            &mut out,
        );

        let allow_live_banner = input.top_presents
            && is_top_capsule
            && (slim_t < 0.35 || live_banner_wakes_top)
            && !self.notice_popover_open
            && ai_notice.is_none()
            && !self.show_context_menu
            && (self.reminders_managed
                || !multiple_notices
                || self.synced_bubble_notice.as_ref().is_some_and(|n| {
                    matches!(n.icon, PawBagIcon::Calendar | PawBagIcon::TencentMeeting)
                        || n.is_messenger()
                        || matches!(n.action, PawBagAction::ContextAction(_))
                        || n.key.starts_with("ctx:")
                }));
        let (live_notice, _, bell_anim) = self.step_notice_lifecycle(
            ctx,
            &bag,
            input.settings.paw_treasure_bag_events,
            input.dt_anim,
            self.top_hover_t > 0.1 || self.notice_popover_open,
            allow_live_banner,
        );
        out.animating |= bell_anim;
        if live_banner_wakes_top && live_notice.is_none() {
            out.animating = true;
            ctx.request_repaint();
        }

        if self.notice_popover_open {
            if let Some(ref key) = self.notice_popover_item {
                if !bag
                    .items
                    .iter()
                    .any(|item| super::super::bag_events::bag_item_matches_key(item, key))
                {
                    self.notice_popover_open = false;
                    self.notice_popover_item = None;
                }
            }
        }
        let inline_quick_notice: Option<(PawBagPendingItem, bool)> = if show_collapsed_capsule
            && slim_t < 0.35
            && !self.pure_capsule_mode
            && self.notice_popover_open
            && !bag.items.is_empty()
            && live_notice.is_none()
        {
            notices::select_inline_quick_notice(&bag, self.notice_popover_item.as_deref())
                .map(|item| (item.clone(), self.notice_can_snooze(item)))
        } else {
            None
        };

        let bt_devices = super::super::active_bt_devices(ctx);
        let sys_bat = super::super::active_system_battery(ctx);
        let media_playing = input.media.is_some_and(|m| m.playing)
            && input.settings.paw_music_bar_mode != PawMusicBarMode::Hidden;

        let compact_hud = live_notice.as_ref().and_then(CompactHudVisual::from_notice);
        let compact_single_line_live = live_notice
            .as_ref()
            .filter(|_| compact_hud.is_none())
            .filter(|n| is_compact_single_line_live_notice(n));
        let has_compact_single_line_live = compact_single_line_live.is_some();

        let geom = self.compute_top_capsule_geometry(
            ctx,
            &input,
            &bag,
            &bt_devices,
            sys_bat,
            live_notice.as_ref(),
            inline_quick_notice.as_ref(),
            compact_hud.as_ref(),
            compact_single_line_live,
            ai_notice.as_ref(),
            ai_notice_count,
            stage_bounds,
            is_top_capsule,
            is_notch,
            show_collapsed_capsule,
            media_playing,
            morph_t,
            slim_t,
            ui_s,
            cap_s,
            reduce_motion,
            &mut out,
        );

        let paw_visible = match input.settings.paw_visibility {
            PawVisibility::Always => true,
            PawVisibility::NearHover => {
                self.open
                    || self.notice_popover_open
                    || self.bag_is_presenting
                    || !bag.items.is_empty()
                    || live_notice.is_some()
                    || ai_notice.is_some() || ai_notice_count > 0
                    || hovering_files
                    || input
                        .cursor_in_window
                        .is_some_and(|pt| geom.paw_rect.expand(9.0).contains(pt))
            }
            PawVisibility::Hidden => false,
        };
        if input.settings.paw_visibility == PawVisibility::Hidden {
            self.top_paw_alpha = 0.0;
            self.top_last_visibility = Some(PawVisibility::Hidden);
        } else if self.top_last_visibility != Some(input.settings.paw_visibility) {
            self.top_paw_alpha = if paw_visible { 1.0 } else { 0.0 };
            self.top_last_visibility = Some(input.settings.paw_visibility);
        } else {
            out.animating |= step_anim(
                &mut self.top_paw_alpha,
                if paw_visible { 1.0 } else { 0.0 },
                input.dt_anim,
                12.0,
                reduce_motion,
            );
        }

        let cover_tex = if media_playing
            && is_top_capsule
            && slim_t <= 0.45
            && live_notice.is_none()
            && ai_notice.is_none()
            && inline_quick_notice.is_none()
        {
            self.ensure_cover_texture(ctx, input.media)
        } else {
            None
        };

        let mut close_now = false;
        if self.top_paw_alpha > 0.02 && !showing_top_panel {
            self.render_collapsed_top_capsule_area(
                ctx,
                &input,
                &bag,
                &bt_devices,
                sys_bat,
                &style,
                &skin,
                &geom,
                stage_bounds,
                show_collapsed_capsule,
                is_notch,
                hovering_files,
                cover_tex.as_ref(),
                live_notice.as_ref(),
                inline_quick_notice.as_ref(),
                has_compact_single_line_live,
                ai_notice.as_ref(),
                ai_notice_count,
                morph_t,
                slim_t,
                cap_s,
                reduce_motion,
                &mut close_now,
                &mut out,
            );
            if let Some(card) = &ai_notice {
                self.ai_notices.mark_presented(&card.key);
            }
        } else {
            self.top_last_paw_rect = None;
            self.top_last_popover_rect = None;
            self.top_hover_t = 0.0;
        }

        // 非屏幕顶端模式绝不挂载外围音乐/歌词简栏
        self.top_last_bar_rect = None;

        if !is_top_capsule {
            out.animating |= self.step_panel_reveal(input.dt_anim, reduce_motion);
        }
        out.animating |= was_open != self.open;

        let enabled_tabs = input.settings.effective_paw_enabled_tabs();
        if showing_top_panel || (!is_top_capsule && self.open) {
            self.render_expanded_top_panel_area(
                ctx,
                &mut input,
                &bag,
                &bt_devices,
                sys_bat,
                &enabled_tabs,
                &style,
                &skin,
                &geom,
                stage_bounds,
                is_top_capsule,
                is_notch,
                hovering_files,
                cover_tex.as_ref(),
                live_notice.as_ref(),
                inline_quick_notice.as_ref(),
                progress,
                morph_t,
                slim_t,
                cap_s,
                &mut close_now,
                &mut out,
            );
        } else {
            self.top_last_panel_rect = None;
        }

        if self.show_context_menu && self.top_paw_alpha > 0.02 {
            let ctx_anchor = if let (true, Some(pr)) = (self.open, self.top_last_panel_rect) {
                Rect::from_min_size(
                    Pos2::new(pr.min.x + 8.0, pr.min.y + 4.0),
                    Vec2::new(36.0, 22.0),
                )
            } else {
                geom.paw_rect
            };
            self.top_last_ctx_menu_rect = self.render_paw_context_menu(
                ctx,
                stage_bounds,
                ctx_anchor,
                true,
                input.is_top_fixed_mode,
                bag.items.len(),
                input.settings.paw_default_tab,
                &mut out,
            );
            if let Some(menu_r) = self.top_last_ctx_menu_rect {
                out.interactive_rects.push(menu_r);
            }
        } else {
            self.top_last_ctx_menu_rect = None;
        }

        if self.open && !out.editing_text && enabled_tabs.len() > 1 {
            let (nav_left, nav_right) = ctx.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                )
            });
            if nav_left {
                self.active_tab = self.active_tab.prev_in(&enabled_tabs);
                self.measured_tab_panel_h = None;
                ctx.request_repaint();
            } else if nav_right {
                self.active_tab = self.active_tab.next_in(&enabled_tabs);
                self.measured_tab_panel_h = None;
                ctx.request_repaint();
            }
        }

        self.update_open_panel_dismiss_and_hover_guard(
            ctx,
            &input,
            geom.paw_rect,
            is_top_capsule,
            was_open,
            close_now,
            hovering_files,
            dropped_files,
            &mut out,
        );

        if !input.pointer_down || !is_top_capsule {
            self.pressed_top_messenger = None;
        }
        out.pointer_over_paw_ui = input.cursor_in_window.is_some_and(|cpos| {
            out.interactive_rects
                .iter()
                .any(|r| r.expand(3.0).contains(cpos))
        });

        out
    }

    fn step_panel_reveal(&mut self, dt: f32, reduce_motion: bool) -> bool {
        step_spring_1d(
            &mut self.panel_t,
            &mut self.panel_vel,
            if self.open { 1.0 } else { 0.0 },
            dt,
            if self.open {
                SpringPreset::PANEL_OPEN
            } else {
                SpringPreset::SNAPPY_EXIT
            },
            0.004,
            reduce_motion,
        )
    }
}
