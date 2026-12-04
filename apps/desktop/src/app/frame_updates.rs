//! Frame updates that run before drawing, plus dispatch of commands from the UI.

use super::*;
use crate::assist::BtDevice;
use crate::assist::mail_otp::MailStatusSnapshot;
use crate::care::WeatherPairSnapshot;
use crate::shell::env_sense::MediaSnapshot;
use chrono::DateTime;
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(super) struct FrameTime {
    pub(super) now: DateTime<Local>,
    pub(super) now_inst: Instant,
    pub(super) elapsed_secs: f64,
    pub(super) dt: f64,
}

impl CompanionApp {
    pub(super) fn dismiss_external_popups(&mut self) -> (bool, bool) {
        // 前台切去别的软件，或点在抽屉与猫爪面板之外（含 Esc）时，自动温和收起弹出抽屉与猫爪面板
        let fg_changed = take_foreground_changed();
        let outside_dismiss =
            !self.file_picker.is_busy() && take_outside_drawer_dismiss();
        let escape_dismiss = !self.file_picker.is_busy() && take_drawer_escape();
        let mut closed_before_render = false;
        if fg_changed || outside_dismiss || escape_dismiss {
            let mut closed_any = self.active_drawer.take().is_some();
            if self.renderer.paw_panel.open
                && (escape_dismiss || !self.renderer.paw_panel.stays_open_on_dismiss())
            {
                self.renderer.paw_panel.close();
                closed_any = true;
            }
            if closed_any {
                closed_before_render = true;
                if outside_dismiss || escape_dismiss {
                    self.renderer.note_external_drawer_dismiss();
                } else {
                    self.renderer.clear_hover_grace();
                }
            }
        }

        (fg_changed, closed_before_render)
    }

    pub(super) fn store_shelf_files(&mut self, files: Vec<PathBuf>) -> usize {
        let previous_len = self.daily.shelf_files.len();
        for path in files {
            if !self.daily.shelf_files.contains(&path) {
                self.daily.shelf_files.push(path);
            }
        }
        let added = self.daily.shelf_files.len() - previous_len;
        if added > 0 {
            self.daily.save();
        }
        added
    }

    pub(super) fn accept_desktop_file_drops(&mut self, ctx: &egui::Context, cursor_in_window: Option<Pos2>) {
        // 1. 接收外部直接拖放到进宝/绿毛线球/面板暂存区上的文件，或后台异步文件选择器的返回结果
        let over_paw_ui_for_drop = self.renderer.paw_panel.contains_pointer(cursor_in_window);
        let mut incoming_files: Vec<std::path::PathBuf> = ctx
            .input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if let Some(picked) = self.file_picker.poll_picked() {
            incoming_files.extend(picked);
        }
        if !incoming_files.is_empty() {
            let added = self.store_shelf_files(incoming_files);
            if added > 0 {
                if self.daily_pet_actions()
                    && !self.renderer.paw_panel.open
                    && !over_paw_ui_for_drop
                {
                    self.stage.behavior.request_for_secs(Activity::Play, 75);
                }
                let mut item = NotifyItem::simple(
                    "file-shelf-added",
                    NotifyCategory::FileShelf,
                    NotifyPriority::Low,
                    format!("已暂存 {added} 份文件"),
                    "",
                    5.5,
                );
                item.action_label = Some("查看".to_string());
                item.action = NotifyAction::OpenYarnDrawer;
                item.can_snooze = false;
                self.push_notify_item(item);
            }
        }
    }

    pub(super) fn poll_share_card(&mut self) {
        // 1b. 轮询后台手账卡绘制任务结果
        let card_outcome = self.share_card_rx.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(res) => Some(Some(res)),
            Err(TryRecvError::Disconnected) => Some(None),
            Err(TryRecvError::Empty) => None,
        });
        if let Some(done_opt) = card_outcome {
            self.share_card_rx = None;
            match done_opt {
                Some(Ok(card)) => {
                    open_file_or_reveal(&card.path, false);
                    self.say_bubble(
                        if card.copied_to_clipboard {
                            "手账卡已生成并复制"
                        } else {
                            "手账卡已生成"
                        },
                        "",
                        None,
                        None,
                        5.0,
                    );
                }
                Some(Err(e)) => {
                    self.say_bubble("手账卡生成失败", e, None, None, 5.0);
                }
                None => {}
            }
        }
    }

    pub(super) fn poll_petpack_load(&mut self, ctx: &egui::Context) {
        let Some(result) = self.petpack_loader.poll(ctx) else {
            return;
        };
        self.settings_ui.petpack_loading = false;
        match result {
            Ok(loaded) => {
                if let Some(manifest) = loaded.manifest {
                    self.settings.profile = manifest.profile;
                } else if !self.settings.active_petpack_dir.trim().is_empty() {
                    self.settings.profile = crate::config::PetProfile::default();
                }
                self.settings.active_petpack_dir = loaded.dir;
                self.save_settings_with_feedback();
                self.active_assets = loaded.paths;
                self.stage.reload_atlas(loaded.atlas);
                self.renderer.invalidate_props();
                self.publish_settings_cat_preview(ctx);
                let title = format!("已切换为{}", self.settings.profile.name);
                self.settings_ui.petpack_notice = title.clone();
                self.say_bubble(title, "", None, None, 4.5);
            }
            Err(err) => {
                self.settings_ui.petpack_notice = format!("角色包加载失败：{err}");
                self.say_bubble("角色包加载失败", err, None, None, 6.0);
            }
        }
    }

    pub(super) fn advance_notifications(&mut self, dt: f64, locked: bool) {
        if let Some((_, bubble)) = &mut self.reviewed_reminder {
            bubble.remaining_secs -= dt;
            if bubble.remaining_secs <= 0.0 {
                self.reviewed_reminder = None;
            }
        }
        let prev_projected_key = self.projected_queue_key.clone();
        let (pet, bag) = self.reminder_surfaces(locked);
        let settings = &self.settings;
        self.notify_queue.tick_visible_at(dt, Instant::now(), |category| {
            category.reminder_group().is_none_or(|group| {
                let (pet_target, bag_target) = settings.reminder_targets(group, pet, bag);
                pet_target || bag_target
            })
        });
        if let Some(prev_key) = prev_projected_key.as_deref() {
            let still_active = self
                .notify_queue
                .active()
                .is_some_and(|active| active.item.dedup_key == prev_key);
            if !still_active {
                let _ = revert_presented_to_pending(&mut self.daily, prev_key);
            }
        }
        if self.projected_queue_key.is_some() || self.bubble.is_none() {
            self.sync_bubble_from_queue();
        } else if let Some(b) = &mut self.bubble {
            b.remaining_secs -= dt;
            if b.remaining_secs <= 0.0 {
                self.bubble = None;
            }
        }
    }

    pub(super) fn advance_health_and_calendar(&mut self, time: FrameTime, locked: bool, weather: &WeatherPairSnapshot) {
        let FrameTime { now, now_inst, elapsed_secs, .. } = time;
        let triggers = self.health.tick(
            elapsed_secs,
            now,
            locked,
            &self.settings,
            &mut self.daily,
            weather,
        );
        for trig in triggers {
            self.handle_companion_trigger(now, trig);
        }

        // 3b. 稍后提醒唤醒 + 日程会议前提醒轮询（普通专注不吞掉日程提醒；锁屏时暂停，午休时待办稍后提醒顺延）
        if !locked {
            let quiet_health = self.health.pomo.focus_session_active();
            let in_lunch = self.settings.in_quiet_lunch(now.hour(), now.minute());
            let due_snoozed =
                poll_due_snoozed_reminders_when(&mut self.daily, now.timestamp(), |kind| match kind
                {
                    PersistedReminderKind::Water | PersistedReminderKind::Sedentary => {
                        !quiet_health
                    }
                    PersistedReminderKind::Todo => !in_lunch && !quiet_health,
                    PersistedReminderKind::Care => true,
                });
            for rem in due_snoozed {
                match rem.kind {
                    PersistedReminderKind::Water => {
                        self.handle_companion_trigger(now, CompanionTrigger::WaterDue);
                    }
                    PersistedReminderKind::Sedentary => {
                        self.handle_companion_trigger(
                            now,
                            CompanionTrigger::SedentaryDue {
                                minutes: self.settings.sedentary_mins,
                            },
                        );
                    }
                    PersistedReminderKind::Care => {
                        self.handle_companion_trigger(
                            now,
                            CompanionTrigger::CareDueSummary {
                                text: rem.summary,
                                task_id: rem.care_task_id,
                            },
                        );
                    }
                    PersistedReminderKind::Todo => {
                        let todo_id = rem
                            .todo_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                rem.id
                                    .strip_prefix("todo-due-")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            });
                        let today_str = now.format("%Y-%m-%d").to_string();
                        let today_date = now.date_naive();
                        let matched = todo_id.and_then(|tid| {
                            self.daily.todos.iter().find(|t| {
                                t.id == tid
                                    && t.scheduled_on(today_date)
                                    && !t.is_done(&today_str)
                                    && !t.is_muted_today(&today_str)
                            })
                        });
                        if let Some(todo) = matched {
                            let remind_time = todo
                                .normalized_remind_time()
                                .unwrap_or_else(|| now.format("%H:%M").to_string());
                            let tid = todo.id.clone();
                            let title = todo.text.clone();
                            let nag = todo.nag_until_done;
                            self.health.note_todo_nudged(&tid, now.timestamp());
                            self.handle_companion_trigger(
                                now,
                                CompanionTrigger::TodoDue {
                                    todo_id: tid,
                                    title,
                                    remind_time,
                                    nag_until_done: nag,
                                    is_renudge: true,
                                },
                            );
                        } else {
                            let _ = acknowledge_reminder_id(&mut self.daily, &rem.id);
                        }
                    }
                }
            }
        }
        self.prune_completed_todo_notifications(now);

        if self.settings.calendar_enabled
            && !locked
            && self.last_calendar_poll.elapsed() >= Duration::from_secs(10)
        {
            self.last_calendar_poll = now_inst;
            let now_unix = now.timestamp();
            let due_meetings = self
                .calendar_svc
                .poll_due_reminders(now_unix, self.settings.calendar_remind_mins);
            for m in due_meetings {
                if self.renderer.paw_panel.calendar_was_handled(&m.dedup_key) {
                    continue;
                }
                let phase = CalendarEventPhase::classify(now_unix, m.start_unix, None, false);
                let title = match phase {
                    CalendarEventPhase::Expired => format!("已过时间：{}", m.title),
                    CalendarEventPhase::Ongoing { elapsed_mins } => {
                        format!("已开始 {elapsed_mins} 分：{}", m.title)
                    }
                    CalendarEventPhase::Upcoming { mins_left } if m.mins_left <= 0 || mins_left <= 1 => {
                        format!("即将开始：{}", m.title)
                    }
                    CalendarEventPhase::Upcoming { .. } => {
                        format!("{} 分钟后：{}", m.mins_left, m.title)
                    }
                };
                let body = if m.location.trim().is_empty() {
                    m.time_label
                } else {
                    format!("{} · {}", m.time_label, m.location)
                };
                let mut item = NotifyItem::simple(
                    m.dedup_key,
                    NotifyCategory::CalendarMeeting,
                    NotifyPriority::High,
                    title,
                    body,
                    25.0,
                );
                item.cooldown_secs = 900.0;
                item.action_label = Some("查看日程".to_string());
                item.action = NotifyAction::OpenCalendar(m.meeting_provider);
                self.push_notify_item(item);
                if self.pet_reminder_enabled(crate::config::ReminderGroup::Calendar)
                    && self.settings.paw_emphasis_enabled
                    && !self.settings.paw_reduce_motion
                    && !self.main_fullscreen_hidden
                {
                    self.renderer.trigger_gentle_emphasis();
                }
            }
        }
    }

    pub(super) fn poll_service_alerts(&mut self, fg_changed: bool) {
        // 通讯软件的未读队列驱动百宝袋，有新消息时桌宠弹出紧凑一句话气泡提醒（不再头顶常驻图标）。
        let enabled_clients = self.settings.enabled_messenger_clients();
        let msg_out = self.flash_svc.poll_tick_filtered(
            fg_changed,
            self.settings.wechat_flash_enabled,
            &enabled_clients,
        );
        if let Some(unread) = msg_out.newest_alert {
            let (pet_avail, bag_avail) = self.reminder_surfaces(false);
            let (pet_target, bag_target) = self.settings.reminder_targets(
                crate::config::ReminderGroup::Messages,
                pet_avail,
                bag_avail,
            );
            if pet_target || bag_target {
                if pet_target {
                    self.nudge_sit_up_alert(12);
                }
                let mut item = NotifyItem::simple(
                    format!("messenger-alert-{:?}-{}", unread.client, unread.pid),
                    NotifyCategory::Messenger,
                    NotifyPriority::Urgent,
                    format!("{}有新消息", unread.client.name()),
                    "",
                    5.5,
                );
                item.cooldown_secs = 5.5;
                item.action_label = Some("查看".to_string());
                item.action = NotifyAction::OpenMessenger {
                    client_tag: format!("{:?}", unread.client),
                    pid: unread.pid,
                    window: unread.window,
                };
                item.can_snooze = false;
                item.is_messenger_alert = true;
                self.push_notify_item(item);
            }
        }
        if let Some(err_msg) = msg_out.open_error {
            let body = if self.flash_svc.unreads().is_empty() {
                ""
            } else {
                "未读提醒已保留"
            };
            let mut item = NotifyItem::simple(
                "messenger-open-error",
                NotifyCategory::System,
                NotifyPriority::Urgent,
                err_msg,
                body,
                5.5,
            );
            item.can_snooze = false;
            self.push_notify_item(item);
        }

        // 4b. 邮箱验证码叼信提醒
        while let Some(otp) = self.mail_svc.take_new_otp() {
            if self.settings.mail_otp.enabled {
                if self.pet_reminder_enabled(crate::config::ReminderGroup::Other) {
                    self.nudge_sit_up_alert(75);
                }
                let code_clone = otp.code.clone();
                let mut item = NotifyItem::simple(
                    format!("mail-otp-{}", otp.code),
                    NotifyCategory::MailOtp,
                    NotifyPriority::Urgent,
                    format!("叼来验证码 {}", otp.code),
                    "60 秒后自动打码",
                    30.0,
                );
                item.cooldown_secs = 120.0;
                item.action_label = Some("复制验证码".to_string());
                item.action = NotifyAction::CopyOtp(code_clone);
                item.can_snooze = false;
                self.push_notify_item(item);
            }
        }
    }

    pub(super) fn sync_music(&mut self, media: Option<&MediaSnapshot>) {
        self.lyrics_svc.sync_media(media);
        let cur_music_sig = media.map(|m| (m.track_key(), m.playing));
        if cur_music_sig != self.last_music_sig {
            if self.music_primed
                && !self.settings.office_mode
                && media.is_some_and(|m| m.playing)
                && self.settings.edge_dock.is_none()
                && !self.health.pomo.focus_session_active()
                && self.stage.behavior.current == Activity::FrontSit
                && self.stage.behavior.active_sitting_action.is_none()
            {
                self.stage
                    .behavior
                    .request_sitting_action_for_secs(SittingAction::Blink, 45);
            }
            self.last_music_sig = cur_music_sig;
            self.music_primed = true;
        }
    }

    pub(super) fn advance_pet(
        &mut self,
        time: FrameTime,
        cursor_in_window: Option<Pos2>,
        currently_dragging: bool,
        locked: bool,
        closed_before_render: bool,
        media_playing: bool,
    ) -> Option<Pos2> {
        let FrameTime { now, now_inst, dt, .. } = time;
        // 5. 同步宠物日常随机活动状态并推进动画与无点击抚摸形变
        self.stage.behavior.personality = self.settings.profile.personality;
        // 展开百宝袋面板不暂停、不打断进宝自主活动（尤其顶部固定模式与桌面猫咪完全独立）
        self.stage.behavior.automatic =
            self.settings.auto_schedule && self.daily_pet_actions() && self.active_drawer.is_none()
                && self.stage.window_perch.is_none() && !self.preparing_window_perch() && !self.bag_play.busy();
        if self.settings.pet_display_mode() == crate::config::PetDisplayMode::Office && self.active_drawer.is_none() && !locked
            && !self.user_hidden && !self.main_fullscreen_hidden && !currently_dragging
            && self.stage.behavior.ready_to_resume_office()
        {
            self.stage.behavior.request_sitting_action_for_secs(SittingAction::Blink, 5);
        }
        self.stage.behavior.focus_locked = self.health.pomo.focus_session_active();
        let day_key_now = now.format("%Y-%m-%d").to_string();
        self.stage
            .behavior
            .sync_real_clock((now.hour() * 60 + now.minute()) as u16, &day_key_now);
        let quiet_lunch = self.settings.in_quiet_lunch(now.hour(), now.minute());
        self.stage.behavior.set_owner_context(
            self.health.pomo.focus_session_active(),
            quiet_lunch,
            media_playing,
        );
        self.stage
            .behavior
            .set_use_bed_prop(self.settings.show_bed_when_sleeping);
        self.stage.behavior.set_compact_mode(self.settings.compact_mode);
        self.stage
            .behavior
            .set_edge_peek(self.settings.edge_dock.is_some());

        let mut office_desk_visible = false;
        let raw_cursor_stage = if self.user_hidden || locked {
            None
        } else if let Some(dock) = self.settings.edge_dock
            .filter(|dock| self.stage.atlas.edge_peek_sprite(*dock).is_some())
        {
            cursor_in_window.and_then(|point| {
                self.renderer.edge_peek_petting_point(&self.stage, dock, point)
            })
        } else if let Some(dock) = self.settings.edge_dock {
            let (pw, ph) = self
                .renderer
                .viewport
                .map(|v| (v.width, v.height))
                .unwrap_or((COMPACT_STAGE_W, COMPACT_STAGE_H));
            let tf = PeekTransform::new(
                dock,
                pw,
                ph,
                self.renderer.peek_along_pt,
                self.renderer.peek_lean,
                if self.settings.paw_reduce_motion {
                    0.0
                } else {
                    self.stage.life_time as f32
                },
            );
            cursor_in_window
                .filter(|p| p.x >= -2.0 && p.x <= pw + 2.0 && p.y >= -2.0 && p.y <= ph + 2.0)
                .map(|p| {
                    tf.window_to_stage(
                        p.x,
                        p.y,
                        self.stage.behavior.x,
                        self.stage.behavior.y,
                    )
                })
        } else {
            let base_ox = if self.settings.compact_mode {
                crate::shell::native_stage::COMPACT_X_OFFSET
            } else {
                0.0
            };
            let viewport = self.renderer.visible_desktop_viewport(&self.stage, self.settings.compact_mode);
            let (ox, oy) = match viewport {
                Some(vp) => (
                    base_ox - vp.cam_x,
                    crate::shell::native_stage::STAGE_Y_OFFSET - vp.cam_y,
                ),
                None => (base_ox, crate::shell::native_stage::STAGE_Y_OFFSET),
            };
            let bounds = Rect::from_min_size(Pos2::ZERO, viewport.map_or_else(
                || egui::vec2(if self.settings.compact_mode { COMPACT_STAGE_W }
                    else { crate::shell::native_stage::FULL_STAGE_W }, COMPACT_STAGE_H),
                |vp| egui::vec2(vp.width, vp.height),
            ));
            let desk = crate::ui::office::desk::visible_layout(
                &self.settings, &self.stage, bounds, self.stage.behavior.x as f32 + ox, 286.0 + oy,
                self.egui_ctx.input(|i| !i.raw.hovered_files.is_empty()),
            );
            office_desk_visible = desk.is_some();
            cursor_in_window.and_then(|p| match desk {
                Some(desk) => self
                    .renderer
                    .office_cat_stage_point(desk, &self.stage, &self.settings, p),
                None => Some([(p.x - ox) as f64, (p.y - oy) as f64]),
            })
        };

        let raw_stage_pos = raw_cursor_stage.map(|p| Pos2::new(p[0] as f32, p[1] as f32));
        if closed_before_render {
            self.post_drawer_shield = Some((
                raw_stage_pos,
                now_inst + Duration::from_millis(120),
                now_inst + Duration::from_millis(1250),
            ));
        }
        if let Some((anchor, min_until, max_until)) = self.post_drawer_shield {
            if now_inst >= max_until {
                self.post_drawer_shield = None;
            } else if now_inst >= min_until {
                match (anchor, raw_stage_pos) {
                    (Some(a), Some(cur)) if a.distance(cur) >= 12.0 => {
                        self.post_drawer_shield = None;
                    }
                    (None, Some(cur)) => {
                        self.post_drawer_shield = Some((Some(cur), min_until, max_until));
                    }
                    _ => {}
                }
            }
        }

        let pointer_on_paw_ui = self.renderer.paw_panel.contains_pointer(cursor_in_window);
        let drawer_blocks_touch =
            self.active_drawer.is_some() || self.post_drawer_shield.is_some() || pointer_on_paw_ui;
        let wheel_over_cat = !drawer_blocks_touch
            && raw_cursor_stage.is_some_and(|cursor| self.stage.near_cat(cursor).0)
            && StageRenderer::wheel_delta(&self.egui_ctx, self.settings.stage_scale).abs() > f32::EPSILON;
        let suppress_hover = wheel_over_cat || self.renderer.wheel_zoom_blocks_hover(&self.egui_ctx);
        let cursor_stage = if drawer_blocks_touch || suppress_hover {
            self.stage.gaze_cursor = None;
            None
        } else if let Some(dock) = self.settings.edge_dock {
            let (pw, ph) = self
                .renderer
                .viewport
                .map(|v| (v.width, v.height))
                .unwrap_or((COMPACT_STAGE_W, COMPACT_STAGE_H));
            self.stage.gaze_cursor = cursor_in_window.map(|p| {
                let tf_gaze = PeekTransform::new(
                    dock,
                    pw,
                    ph,
                    self.renderer.peek_along_pt,
                    self.renderer.peek_lean,
                    0.0,
                );
                tf_gaze.window_to_stage(p.x, p.y, self.stage.behavior.x, self.stage.behavior.y)
            });
            raw_cursor_stage
        } else {
            self.stage.gaze_cursor = raw_cursor_stage;
            raw_cursor_stage
        };

        let new_strokes = if office_desk_visible {
            self.stage.step_frame_without_cursor_gaze(dt, cursor_stage, currently_dragging)
        } else {
            self.stage.step_frame(dt, cursor_stage, currently_dragging)
        };
        set_desktop_gaze_watch(
            !locked && !self.user_hidden && !self.main_fullscreen_hidden
                && !self.settings.office_mode
                && self.stage.behavior.phase == Phase::Rest
                && !matches!(self.stage.behavior.current, Activity::BedSleep | Activity::GroundSleep),
        );
        self.update_walk_corridor_latch();
        let mut pet_bio_changed = false;
        if self.stage.behavior.take_just_ate() {
            self.daily.pet_meals_today = self.daily.pet_meals_today.saturating_add(1);
            pet_bio_changed = true;
        }
        if self.stage.behavior.take_just_drank() {
            self.daily.pet_drinks_today = self.daily.pet_drinks_today.saturating_add(1);
            pet_bio_changed = true;
        }
        if pet_bio_changed {
            self.daily.save();
        }
        if new_strokes > 0 {
            self.daily.pet_strokes = self.daily.pet_strokes.saturating_add(new_strokes);
            self.stroke_save_accum = self.stroke_save_accum.saturating_add(new_strokes);
            if self.stroke_save_accum >= 8 {
                let _ = self.save_pending_strokes();
            }
        }

        raw_stage_pos
    }

    pub(super) fn update_desktop_layout(
        &mut self,
        ctx: &egui::Context,
        cursor_in_window: Option<Pos2>,
        currently_dragging: bool,
        media_playing: bool,
    ) -> Option<Pos2> {
        // 5b. 步进后同帧刷新紧致视口与猫爪面板布局，保持进宝与已展开面板零跳变
        let ppp = ctx.pixels_per_point();
        let base_ox = if self.settings.compact_mode {
            COMPACT_X_OFFSET
        } else {
            0.0
        };
        let cur_world_cat_x = self.stage.behavior.x as f32 + base_ox;
        if self.renderer.paw_panel.open && self.desktop_paw_attached() {
            self.paw_panel_anchor_world_x.get_or_insert(cur_world_cat_x);
        } else {
            self.paw_panel_anchor_world_x = None;
        }
        self.renderer.work_area_px = self.last_work_area_px;
        if self.settings.edge_dock.is_none() && self.desktop_paw_attached() {
            if let Some(wa) = self.last_work_area_px {
                let anchor_world_cat_x = if self.renderer.paw_panel.open {
                    self.paw_panel_anchor_world_x.unwrap_or(cur_world_cat_x)
                } else {
                    cur_world_cat_x
                };
                let saved = if self.settings.compact_mode {
                    self.settings.compact_pos
                } else {
                    self.settings.full_pos
                };
                let (cat_sx, cat_sy) = resolved_cat_screen_anchor(
                    saved,
                    anchor_world_cat_x,
                    self.settings.compact_mode,
                    ppp,
                    wa,
                );
                let show_music = false;
                let layout = resolve_desktop_paw_layout(
                    anchor_world_cat_x,
                    cat_sx,
                    cat_sy,
                    stage_ui_scale(self.settings.stage_scale),
                    self.renderer.paw_panel.open,
                    self.renderer
                        .paw_panel
                        .current_panel_size_pt(self.settings.stage_scale),
                    show_music,
                    self.renderer.paw_panel.desired_music_bar_size_pt(
                        self.settings.stage_scale,
                        self.settings.paw_music_bar_mode,
                    ),
                    ppp,
                    wa,
                );
                self.renderer.desktop_paw_layout = Some(layout);
            }
        } else {
            self.renderer.desktop_paw_layout = None;
        }

        let prev_vp = self.renderer.viewport;
        if !self.managed_by_shell {
            self.viewport_expanded = self.wants_expanded_viewport();
        }
        if !currently_dragging && (!self.managed_by_shell || self.renderer.viewport.is_none()) {
            if self.settings.edge_dock.is_some() {
                self.renderer.viewport = Some(StageViewport::for_peek_at_scale(
                    self.peek_drawer_expanded(), self.settings.stage_scale,
                ));
            } else if let Some(wa) = self.last_work_area_px {
                let saved = if self.settings.compact_mode {
                    self.settings.compact_pos
                } else {
                    self.settings.full_pos
                };
                let extra = self.desktop_paw_extra_bounds(media_playing, ppp);
                let span = self.pet_excursion_screen_span();
                let (_, vp, _) = resolve_desktop_placement_with_extra(
                    span.map(|(origin, _)| origin).or(saved),
                    self.stage.behavior.x as f32,
                    self.settings.compact_mode,
                    self.settings.stage_scale,
                    self.viewport_expanded,
                    extra,
                    ppp,
                    span.map_or(wa, |(_, area)| area),
                );
                self.renderer.viewport = Some(vp);
            }
        }
        match (cursor_in_window, prev_vp, self.renderer.viewport) {
            (Some(p), Some(old_vp), Some(new_vp)) if self.settings.edge_dock.is_none() => {
                Some(Pos2::new(
                    p.x + (old_vp.cam_x - new_vp.cam_x),
                    p.y + (old_vp.cam_y - new_vp.cam_y),
                ))
            }
            (c, _, _) => c,
        }
    }

    pub(super) fn apply_settings_and_commands(
        &mut self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        weather: &WeatherPairSnapshot,
        mail_snap: &MailStatusSnapshot,
        bt_devices: &[BtDevice],
        stage_out: &mut StageFrameOutput,
    ) {
        // 7. 渲染独立「进宝的小本本」设置窗口
        let mut sync_flags = self.settings_ui.show_if_open(
            ctx,
            now,
            &mut self.settings,
            &mut self.daily,
            weather,
            &self.clip_svc,
            mail_snap,
            bt_devices,
            self.autostart,
            self.compat_running,
        );
        stage_out.commands.append(&mut sync_flags.extra_commands);
        if sync_flags.settings_changed
            || sync_flags.lyrics_changed
            || sync_flags.calendar_changed
            || sync_flags.ai_sessions_changed
            || sync_flags.stock_watch_changed
            || sync_flags.plugins_changed
            || sync_flags.theme_pack_changed
        {
            self.queue_settings_save();
        }

        if sync_flags.schedule_changed && self.settings.auto_schedule && self.daily_pet_actions() {
            self.stage.behavior.resume_auto();
        }
        if sync_flags.weather_changed {
            let on = self.settings.weather_enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "weather", on);
            self.weather_svc.sync_config_with_positions(
                self.settings.weather_enabled,
                &self.settings.office_city,
                self.settings.office_position.clone(),
                &self.settings.home_city,
                self.settings.home_position.clone(),
            );
        }
        if sync_flags.mail_changed {
            let on = self.settings.mail_otp.enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "mail-otp", on);
            self.mail_svc.sync_config(self.settings.mail_otp.clone());
        }
        if sync_flags.clipboard_changed {
            let on = self.settings.safe_clipboard_enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "clipboard", on);
            self.clip_svc.set_enabled(self.settings.safe_clipboard_enabled);
        }
        if sync_flags.ai_quota_changed || sync_flags.plugins_changed {
            let mut ai_q_cfg = self.settings.ai_quota.clone();
            if !plugins::plugin_enabled_in_settings(&self.settings, "ai-quota") {
                ai_q_cfg.enabled = false;
            }
            if sync_flags.ai_quota_changed {
                plugins::sync_builtin_disabled_entry(&mut self.settings, "ai-quota", ai_q_cfg.enabled);
            }
            self.ai_quota_svc.sync_config(ai_q_cfg);
        }
        if sync_flags.ai_sessions_changed {
            let on = plugins::plugin_enabled_in_settings(&self.settings, "ai-sessions");
            plugins::sync_builtin_disabled_entry(&mut self.settings, "ai-sessions", on);
        }
        if sync_flags.ai_sessions_changed || sync_flags.plugins_changed {
            let effective_cfg = self.effective_ai_sessions_config();
            self.ai_sessions_svc.sync(&effective_cfg);
            if !effective_cfg.enabled {
                self.notify_queue.clear_category(NotifyCategory::AiSession);
                self.sync_bubble_from_queue();
                self.renderer.paw_panel.set_ai_sessions_snapshot(None);
                self.settings_ui.ai_sessions_snap = Default::default();
            }
        }
        if sync_flags.stock_watch_changed {
            let on = self.settings.stock_watch.enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "stock-watch", on);
        }
        if sync_flags.stock_watch_changed || sync_flags.plugins_changed {
            let mut stock_cfg = self.settings.stock_watch.clone();
            if self.settings.disabled_plugins.contains("stock-watch") {
                stock_cfg.enabled = false;
            }
            self.stock_svc.update_config(stock_cfg);
        }
        if sync_flags.lyrics_changed {
            let on = self.settings.lyrics_enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "music", on);
        }
        if sync_flags.calendar_changed {
            let on = self.settings.calendar_enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "calendar", on);
        }
        if sync_flags.settings_changed && !sync_flags.plugins_changed {
            let water_on = self.settings.water_enabled;
            let sedentary_on = self.settings.sedentary_enabled;
            let messenger_on = self.settings.wechat_flash_enabled;
            let device_hud_on = plugins::device_hud_enabled(&self.settings);
            let offwork_on = self.settings.offwork_remind_enabled;
            plugins::sync_builtin_disabled_entry(&mut self.settings, "water", water_on);
            plugins::sync_builtin_disabled_entry(&mut self.settings, "sedentary", sedentary_on);
            plugins::sync_builtin_disabled_entry(&mut self.settings, "messenger", messenger_on);
            plugins::sync_builtin_disabled_entry(&mut self.settings, "device-hud", device_hud_on);
            plugins::sync_builtin_disabled_entry(&mut self.settings, "offwork", offwork_on);
        }
        self.sync_lyrics_and_calendar_configs_if_changed();
        if sync_flags.plugins_changed
            || sync_flags.settings_changed
            || sync_flags.weather_changed
            || sync_flags.mail_changed
            || sync_flags.clipboard_changed
            || sync_flags.ai_quota_changed
            || sync_flags.ai_sessions_changed
            || sync_flags.stock_watch_changed
            || sync_flags.lyrics_changed
            || sync_flags.calendar_changed
        {
            self.sync_plugins_and_themes_if_changed(ctx);
            if sync_flags.plugins_changed {
                self.push_plugin_and_theme_snapshots();
            }
        }
        if sync_flags.theme_pack_changed {
            self.apply_active_theme_pack(ctx);
        }
        if sync_flags.reset_position {
            self.settings.full_pos = None;
            self.settings.compact_pos = None;
            self.settings.edge_dock = None;
            self.settings.edge_dock_anchor_px = None;
            self.stage.behavior.set_edge_peek(false);
            self.stage.behavior.relocate_stationary_x(620.0);
            self.save_settings_with_feedback();
            self.want_reset_pos = true;
        }
        if let Some(want_auto) = sync_flags.toggle_autostart {
            if tray::set_autostart(want_auto).is_ok() {
                self.autostart = want_auto;
            }
        }

        // 8. 执行所有舞台与设置发出的指令
        let cmds = std::mem::take(&mut stage_out.commands);
        for cmd in cmds {
            self.execute_command(now, cmd);
        }
        self.prune_completed_todo_notifications(now);
        self.sync_stock_watch_visibility(now);
        let vol_installed = crate::assist::toolbox_data::ToolboxTool::Volume
            .is_installed(&self.settings.disabled_plugins);
        let audio_mixer_visible = vol_installed
            && self.renderer.paw_panel.open
            && self.renderer.paw_panel.active_plugin_id.is_none()
            && !self.renderer.paw_panel.reminders_page_open
            && self.renderer.paw_panel.active_tab == crate::config::PawTab::Toolbox
            && self.renderer.paw_panel.toolbox_state.active_tool()
                == Some(crate::assist::toolbox_data::ToolboxTool::Volume);
        self.audio_mixer_svc.set_ui_visible(audio_mixer_visible);
        self.renderer
            .paw_panel
            .toolbox_state
            .flush_if_dirty(!self.renderer.paw_panel.open || sync_flags.window_closed);
        if self.daily.sync_health_timers(
            self.health.sedentary_secs,
            self.health.water_elapsed_secs,
            now.timestamp(),
            30.0,
            sync_flags.window_closed,
        ) {
            self.daily.save();
        }
        let pending = self.settings_save_at;
        if sync_flags.save_now
            || pending.is_some_and(|at| sync_flags.window_closed || Instant::now() >= at)
        {
            self.save_settings_with_feedback();
        }
        if let Some(at) = self.settings_save_at {
            ctx.request_repaint_after_for(
                at.saturating_duration_since(Instant::now()),
                ViewportId::ROOT,
            );
        }
        set_drawer_open_watch(self.active_drawer.is_some() || self.renderer.paw_panel.open);
    }

    pub(super) fn prune_completed_todo_notifications(&mut self, now: DateTime<Local>) {
        let today_str = now.format("%Y-%m-%d").to_string();
        let today_date = now.date_naive();
        let todos = &self.daily.todos;
        let is_todo_still_due = |tid: &str| {
            todos.iter().any(|t| {
                t.id == tid
                    && t.scheduled_on(today_date)
                    && !t.is_done(&today_str)
                    && !t.is_muted_today(&today_str)
                    && t.normalized_remind_time().is_some()
            })
        };

        let mut pruned_keys: Vec<String> = Vec::new();
        let removed = self
            .notify_queue
            .retain_category(NotifyCategory::Todo, |dedup_key| {
                let keep = dedup_key
                    .strip_prefix("todo-due-")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_some_and(&is_todo_still_due);
                if !keep {
                    pruned_keys.push(dedup_key.to_string());
                }
                keep
            });

        let reviewed_stale = self.reviewed_reminder.as_ref().and_then(|(rk, _)| {
            let tid = rk.strip_prefix("todo-due-")?;
            (!is_todo_still_due(tid)).then(|| rk.clone())
        });
        if let Some(rk) = reviewed_stale {
            self.reviewed_reminder = None;
            if !pruned_keys.contains(&rk) {
                pruned_keys.push(rk);
            }
        }

        for key in pruned_keys {
            self.renderer.paw_panel.forget_retained_notice(&key);
            self.reviewed_reminder.take_if(|(rk, _)| rk == &key);
            let _ = acknowledge_reminder_id(&mut self.daily, &key);
        }

        if removed {
            self.sync_bubble_from_queue();
        }
    }

    pub(super) fn sync_stock_watch_visibility(&mut self, now: DateTime<Local>) {
        let stock_panel_visible = self.renderer.paw_panel.open
            && self.renderer.paw_panel.active_plugin_id.is_none()
            && !self.renderer.paw_panel.reminders_page_open
            && self.renderer.paw_panel.active_tab == crate::config::PawTab::Stock;
        let stock_capsule_visible = self.settings.stock_watch.enabled
            && !self.settings.disabled_plugins.contains("stock-watch")
            && self.settings.capsule_show_stock
            && self.settings.stock_watch.pinned.is_some()
            && !self.renderer.paw_panel.open;
        let sig = (stock_panel_visible, stock_capsule_visible);
        if self.last_stock_visibility != Some(sig) {
            self.last_stock_visibility = Some(sig);
            self.stock_svc.set_visibility(
                stock_panel_visible,
                stock_capsule_visible,
                now.timestamp(),
            );
        }
    }

    pub(super) fn poll_ai_sessions_and_push_ui(&mut self) {
        let effective_cfg = self.effective_ai_sessions_config();

        // Retry starting on next frame if lane was busy during rapid OFF -> ON toggle,
        // or stop cleanly if disabled via any path.
        if effective_cfg.enabled != self.ai_sessions_svc.is_running() {
            self.ai_sessions_svc.sync(&effective_cfg);
        }

        // Drain async session jump outcomes from the background SHELL_OPEN worker.
        while let Ok((tid, res)) = self.ai_session_jump_rx.try_recv() {
            match res {
                Ok(()) => {}
                Err(msg) => {
                    self.renderer
                        .paw_panel
                        .set_ai_session_jump_feedback(tid, msg);
                }
            }
        }

        if !effective_cfg.enabled {
            self.renderer.paw_panel.set_ai_sessions_snapshot(None);
            self.settings_ui.ai_sessions_snap = Default::default();
            return;
        }

        let snap = self.ai_sessions_svc.snapshot();
        self.renderer
            .paw_panel
            .set_ai_sessions_snapshot(Some(std::sync::Arc::clone(&snap)));
        self.settings_ui.ai_sessions_snap = std::sync::Arc::clone(&snap);

        let transitions = self.ai_sessions_svc.drain_transitions();
        if !transitions.is_empty() {
            for tr in &transitions {
                let session_cwd = snap
                    .sessions
                    .iter()
                    .find(|s| s.key == tr.key)
                    .and_then(|s| s.cwd.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let project_opt = {
                    let p = tr.project_name.trim();
                    (!p.is_empty()).then_some(p)
                };
                let provider_in_foreground = if effective_cfg.suppress_when_foreground {
                    crate::shell::ai_session_jump::is_ai_session_foreground(
                        tr.key.provider.id_str(),
                        project_opt,
                        session_cwd,
                    )
                } else {
                    false
                };
                if let Some(item) =
                    build_ai_session_notify_item(tr, &effective_cfg, provider_in_foreground)
                {
                    let meta_key = (
                        tr.key.provider.id_str().to_string(),
                        tr.key.thread_id.clone(),
                    );
                    let cached_cwd = session_cwd
                        .map(str::to_string)
                        .or_else(|| project_opt.map(str::to_string));
                    let cached_title = {
                        let t = tr.title.trim();
                        (!t.is_empty()).then(|| t.to_string())
                    };
                    if self.ai_session_transition_meta.len() >= 64
                        && !self.ai_session_transition_meta.contains_key(&meta_key)
                    {
                        if let Some(evict_key) =
                            self.ai_session_transition_meta.keys().next().cloned()
                        {
                            self.ai_session_transition_meta.remove(&evict_key);
                        }
                    }
                    self.ai_session_transition_meta
                        .insert(meta_key, (cached_cwd, cached_title));
                    self.push_notify_item(item);
                }
            }
        }
    }
}

/// 将单条 AI 会话阶段跃迁转换为统一桌面提醒队列条目（纯函数，含前台抑制与开关过滤）。
pub(crate) fn build_ai_session_notify_item(
    tr: &crate::assist::ai_sessions::SessionTransition,
    cfg: &crate::assist::ai_sessions::AiSessionsConfig,
    provider_in_foreground: bool,
) -> Option<NotifyItem> {
    use crate::assist::ai_sessions::{build_deep_link_uri, SessionPhase};

    if !cfg.enabled {
        return None;
    }
    if cfg.suppress_when_foreground && provider_in_foreground {
        return None;
    }

    let provider = tr.key.provider.id_str();
    let provider_label = tr.key.provider.label();
    let thread_id = tr.key.thread_id.as_str();
    let bucket = tr.timestamp_ts / 5;
    let title_part = tr.title.trim();
    let project_part = tr.project_name.trim();
    let can_deep_link = build_deep_link_uri(&tr.key).is_some();
    let can_focus_window = tr.key.provider.supports_window_focus()
        && crate::shell::ai_session_jump::validate_session_thread_id(thread_id);

    let (action_label, action) = if can_deep_link || can_focus_window {
        (
            Some("回到会话".into()),
            NotifyAction::OpenAiSession {
                provider: provider.to_string(),
                thread_id: tr.key.thread_id.clone(),
            },
        )
    } else {
        (Some("查看会话".into()), NotifyAction::OpenAiQuota)
    };

    match tr.to {
        SessionPhase::Blocked if cfg.notify_on_blocked => {
            let reason_part = tr
                .reason
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let body = match (title_part.is_empty(), reason_part, project_part.is_empty()) {
                (false, Some(reason), _) => format!("{title_part} · {reason}"),
                (true, Some(reason), _) => reason.to_string(),
                (false, None, false) => format!("{title_part} · {project_part}"),
                (false, None, true) => title_part.to_string(),
                (true, None, false) => project_part.to_string(),
                (true, None, true) => String::new(),
            };
            let mut item = NotifyItem::simple(
                format!("ai-session:blocked:{provider}:{thread_id}:{bucket}"),
                NotifyCategory::AiSession,
                NotifyPriority::High,
                format!("{provider_label} 等待操作"),
                body,
                14.0,
            );
            item.cooldown_secs = 3.0;
            item.can_snooze = false;
            item.action_label = action_label;
            item.action = action;
            Some(item)
        }
        SessionPhase::Completed if cfg.notify_on_complete => {
            let body = if !project_part.is_empty() && !title_part.is_empty() {
                format!("{title_part} · {project_part}")
            } else if !title_part.is_empty() {
                title_part.to_string()
            } else {
                project_part.to_string()
            };
            let mut item = NotifyItem::simple(
                format!("ai-session:done:{provider}:{thread_id}:{bucket}"),
                NotifyCategory::AiSession,
                NotifyPriority::Normal,
                format!("{provider_label} 任务已完成"),
                body,
                12.0,
            );
            item.cooldown_secs = 3.0;
            item.can_snooze = false;
            item.action_label = action_label;
            item.action = action;
            Some(item)
        }
        _ => None,
    }
}

#[cfg(test)]
mod ai_session_notify_tests {
    use super::*;
    use crate::assist::ai_sessions::{
        AgentProvider, AiSessionsConfig, SessionKey, SessionPhase, SessionTransition,
    };

    fn sample_transition(to: SessionPhase, reason: Option<&str>) -> SessionTransition {
        SessionTransition {
            key: SessionKey::new(AgentProvider::Codex, "thr_test_001"),
            title: "重构提醒路由".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to,
            reason: reason.map(str::to_string),
            timestamp_ts: 1_700_000_012,
        }
    }

    #[test]
    fn build_ai_session_notify_item_handles_completion_blocking_suppression_and_switches() {
        let mut cfg = AiSessionsConfig {
            enabled: true,
            notify_on_complete: true,
            notify_on_blocked: true,
            suppress_when_foreground: true,
            ..Default::default()
        };

        // 1. Completed + not foreground -> Normal priority NotifyItem with "回到会话" action
        let done_tr = sample_transition(SessionPhase::Completed, None);
        let done = build_ai_session_notify_item(&done_tr, &cfg, false)
            .expect("completed transition should emit notification when not in foreground");
        assert_eq!(done.category, NotifyCategory::AiSession);
        assert_eq!(done.priority, NotifyPriority::Normal);
        assert_eq!(done.title, "Codex 任务已完成");
        assert_eq!(done.body, "重构提醒路由 · pawkit");
        assert_eq!(done.action_label.as_deref(), Some("回到会话"));
        assert_eq!(
            done.action,
            NotifyAction::OpenAiSession {
                provider: "codex".into(),
                thread_id: "thr_test_001".into(),
            }
        );
        assert_eq!(done.duration_secs, 12.0);
        assert_eq!(done.cooldown_secs, 3.0);

        // 2. Blocked + not foreground -> High priority NotifyItem including reason
        let blocked_tr = sample_transition(SessionPhase::Blocked, Some("等待审批执行命令"));
        let blocked = build_ai_session_notify_item(&blocked_tr, &cfg, false)
            .expect("blocked transition should emit high-priority notification");
        assert_eq!(blocked.category, NotifyCategory::AiSession);
        assert_eq!(blocked.priority, NotifyPriority::High);
        assert_eq!(blocked.title, "Codex 等待操作");
        assert_eq!(blocked.body, "重构提醒路由 · 等待审批执行命令");
        assert_eq!(blocked.action_label.as_deref(), Some("回到会话"));
        assert_eq!(blocked.duration_secs, 14.0);
        assert_eq!(blocked.cooldown_secs, 3.0);

        // 2b. Window-focus capable providers (Claude Code, Antigravity, WorkBuddy, etc.) emit "回到会话" -> OpenAiSession
        let claude_tr = SessionTransition {
            key: SessionKey::new(AgentProvider::ClaudeCode, "sess-claude-99"),
            title: "实现自定义透明度".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            timestamp_ts: 1_700_000_020,
        };
        let claude_done = build_ai_session_notify_item(&claude_tr, &cfg, false)
            .expect("claude completion should notify");
        assert_eq!(claude_done.title, "Claude Code 任务已完成");
        assert_eq!(claude_done.action_label.as_deref(), Some("回到会话"));
        assert_eq!(
            claude_done.action,
            NotifyAction::OpenAiSession {
                provider: "claude_code".into(),
                thread_id: "sess-claude-99".into(),
            }
        );

        // 2c. Providers without deep link or window focus (e.g. Custom / GeminiCli) fall back to "查看会话" -> OpenAiQuota
        let custom_tr = SessionTransition {
            key: SessionKey::new(AgentProvider::GeminiCli, "sess-gemini-1"),
            title: "代码审查".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Completed,
            reason: None,
            timestamp_ts: 1_700_000_025,
        };
        let custom_done = build_ai_session_notify_item(&custom_tr, &cfg, false)
            .expect("gemini cli completion should notify");
        assert_eq!(custom_done.title, "Gemini CLI 任务已完成");
        assert_eq!(custom_done.action_label.as_deref(), Some("查看会话"));
        assert_eq!(custom_done.action, NotifyAction::OpenAiQuota);

        // 3. suppress_when_foreground = true + codex_in_foreground = true -> suppressed
        assert!(build_ai_session_notify_item(&done_tr, &cfg, true).is_none());
        assert!(build_ai_session_notify_item(&blocked_tr, &cfg, true).is_none());

        // 4. notify_on_complete = false -> suppresses Completed while still emitting Blocked
        cfg.notify_on_complete = false;
        assert!(build_ai_session_notify_item(&done_tr, &cfg, false).is_none());
        assert!(build_ai_session_notify_item(&blocked_tr, &cfg, false).is_some());

        // 5. Disabled master toggle -> suppresses everything
        cfg.enabled = false;
        assert!(build_ai_session_notify_item(&blocked_tr, &cfg, false).is_none());
    }
}
