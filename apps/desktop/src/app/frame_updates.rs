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
        let held = self.notify_queue.active().is_some_and(|active| {
            active.item.category == NotifyCategory::AiSession
                && self.renderer.paw_panel.ai_notices.holds_banner(&active.item.dedup_key)
        });
        self.notify_queue.tick_visible_at(if held { 0.0 } else { dt }, Instant::now(), |category| {
            if category == NotifyCategory::ContextSuggestion {
                return pet || bag;
            }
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

        let freeze_motion = currently_dragging
            || (self.main_fullscreen_hidden && self.stage.window_perch.is_some());
        let new_strokes = if office_desk_visible {
            self.stage.step_frame_without_cursor_gaze(dt, cursor_stage, freeze_motion)
        } else {
            self.stage.step_frame(dt, cursor_stage, freeze_motion)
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
            self.clip_svc.set_policy(
                &self.settings.clipboard_ignored_apps,
                self.settings.clipboard_retention_days,
            );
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
            self.renderer.paw_panel.ai_notices.reconcile(
                &effective_cfg,
                &self.ai_sessions_svc.snapshot(),
                chrono::Local::now().timestamp(),
                crate::shell::env_sense::screen_locked(),
            );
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
        crate::ui::i18n::set_active_locale(ctx, self.settings.locale);
        self.sync_stock_watch_visibility(now);
        self.sync_perf_monitor_visibility(ctx);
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
        let pin_installed = crate::assist::toolbox_data::ToolboxTool::WindowPin
            .is_installed(&self.settings.disabled_plugins);
        let window_pin_visible = pin_installed
            && self.renderer.paw_panel.open
            && self.renderer.paw_panel.active_plugin_id.is_none()
            && !self.renderer.paw_panel.reminders_page_open
            && self.renderer.paw_panel.active_tab == crate::config::PawTab::Toolbox
            && self.renderer.paw_panel.toolbox_state.active_tool()
                == Some(crate::assist::toolbox_data::ToolboxTool::WindowPin);
        self.window_pin_svc.set_ui_visible(window_pin_visible);
        if self.managed_by_shell {
            self.window_pin_svc
                .tick_refresh(window_pin_visible, Instant::now());
        }
        self.poll_and_sync_screenshot_service(now);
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

    fn poll_and_sync_screenshot_service(&mut self, now: DateTime<Local>) {
        use crate::assist::screenshot::{ScreenshotEvent, ScreenshotTriggerMode};
        use crate::shell::context_actions::ContextAction;
        use crate::shell::quick_trigger::{DoubleTapAction, QuickTriggerEvent};

        crate::shell::diagnostics::set_verbose_logging(self.settings.debug_logging_enabled);
        crate::shell::dnd::sync_runtime_policy(
            self.settings.game_mode_enabled,
            self.settings.ignore_hotkeys_on_fullscreen,
            &self.settings.wakeup_blacklist_apps,
        );

        let shot_installed = crate::assist::toolbox_data::ToolboxTool::Screenshot
            .is_installed(&self.settings.disabled_plugins);
        let pin_installed = crate::assist::toolbox_data::ToolboxTool::WindowPin
            .is_installed(&self.settings.disabled_plugins);
        if self.managed_by_shell {
            self.screenshot_svc
                .sync_hotkey_config(shot_installed, &self.settings.toolbox.screenshot);
            self.window_pin_svc
                .sync_hotkey_config(pin_installed, &self.settings.toolbox.window_pin);
            self.quick_trigger_svc.sync_config(
                self.settings.double_tap_modifier,
                self.settings.double_tap_action,
            );
        }

        // 消费窗口图钉事件（全局置顶热键触发 + 顶部灵动岛操作回执）
        for pev in self.window_pin_svc.poll_events() {
            match pev {
                crate::assist::window_pin::WindowPinEvent::HotkeyTriggered => {
                    if pin_installed {
                        self.execute_command(
                            now,
                            StageCommand::WindowPinAction(
                                crate::assist::window_pin::WindowPinCommand::ToggleForegroundPin {
                                    fallback_hwnd: crate::shell::native_stage::last_external_foreground_hwnd(),
                                },
                            ),
                        );
                    }
                }
                crate::assist::window_pin::WindowPinEvent::Feedback { title, is_error } => {
                    self.notify_queue
                        .clear_category(NotifyCategory::ContextSuggestion);
                    let mut item = NotifyItem::simple(
                        "ctx:winpin",
                        NotifyCategory::ContextSuggestion,
                        NotifyPriority::Normal,
                        title,
                        String::new(),
                        if is_error { 4.0 } else { 2.8 },
                    );
                    item.can_snooze = false;
                    self.push_notify_item(item);
                    self.egui_ctx.request_repaint_of(
                        eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"),
                    );
                }
                crate::assist::window_pin::WindowPinEvent::HotkeyConflict(_)
                | crate::assist::window_pin::WindowPinEvent::HotkeyRegistered(_) => {}
            }
        }
        self.renderer
            .paw_panel
            .toolbox_state
            .window_pin_hotkey_conflict = self
            .window_pin_svc
            .hotkey_conflict_hint()
            .map(str::to_owned);

        // #4：消费全局双击修饰键触发事件（划词翻译 / 区域截图 / 展开百宝袋）
        for qev in self.quick_trigger_svc.poll_events() {
            let QuickTriggerEvent::Fired { action, .. } = qev;
            match action {
                DoubleTapAction::Screenshot => {
                    if shot_installed {
                        self.execute_command(
                            now,
                            StageCommand::StartScreenshot {
                                mode: ScreenshotTriggerMode::Region,
                                delay_ms: 0,
                            },
                        );
                    }
                }
                DoubleTapAction::TogglePawPanel => {
                    self.execute_command(now, StageCommand::TogglePawPanel);
                }
                DoubleTapAction::SmartSelectionOrPanel => {
                    let tx = self.selection_grab_tx.clone();
                    let ctx_wake = self.egui_ctx.clone();
                    let _ = std::thread::Builder::new()
                        .name("pawkit-selection-grab".into())
                        .spawn(move || {
                            let grabbed = crate::shell::quick_trigger::grab_selected_text_safely();
                            let _ = tx.send(grabbed);
                            ctx_wake.request_repaint();
                        });
                }
            }
        }

        // 消费后台安全划词取词结果：有选中文本则执行翻译，无选中文本则温和展开百宝袋
        while let Ok(grabbed) = self.selection_grab_rx.try_recv() {
            if let Some(text) = grabbed {
                self.spawn_quick_text_translation(text);
            } else {
                self.execute_command(now, StageCommand::TogglePawPanel);
            }
        }

        // 消费异步文本翻译结果（来自 #4 划词或 #5 灵动岛英文翻译建议）
        while let Ok((_src, res)) = self.quick_translate_rx.try_recv() {
            self.notify_queue
                .clear_category(NotifyCategory::ContextSuggestion);
            match res {
                Ok((translated, engine)) => {
                    let preview = crate::assist::safe_clipboard::preview_single_line(&translated, 34);
                    let dedup_key = format!(
                        "ctx:tr-res:{:016x}",
                        crate::shell::context_actions::stable_hash_str(&translated)
                    );
                    let mut item = NotifyItem::simple(
                        dedup_key,
                        NotifyCategory::ContextSuggestion,
                        NotifyPriority::Normal,
                        format!("译文 · {preview}"),
                        format!("{engine} · 点击复制译文"),
                        9.0,
                    );
                    item.action_label = Some("复制译文".to_string());
                    item.action = NotifyAction::ContextAction(ContextAction::CopyText(translated));
                    item.can_snooze = false;
                    self.push_notify_item(item);
                }
                Err(err) => {
                    let mut item = NotifyItem::simple(
                        "ctx:tr-err",
                        NotifyCategory::ContextSuggestion,
                        NotifyPriority::Normal,
                        format!(
                            "翻译暂不可用 · {}",
                            crate::assist::safe_clipboard::preview_single_line(&err, 28)
                        ),
                        String::new(),
                        3.6,
                    );
                    item.can_snooze = false;
                    self.push_notify_item(item);
                }
            }
            self.egui_ctx
                .request_repaint_of(eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"));
        }

        // #5：剪贴板上下文感知建议胶囊（网址 / 本地路径终端打开 / HEX 色卡 / 英文快翻）
        if self.managed_by_shell
            && self.settings.context_capsule_enabled
            && self.settings.safe_clipboard_enabled
            && !crate::shell::dnd::should_suppress_popups()
        {
            let latest = {
                let hist = self.clip_svc.lock();
                hist.items
                    .first()
                    .filter(|entry| entry.image.is_none())
                    .map(|entry| (entry.text.clone(), entry.copied_at, entry.source_app.clone()))
            };
            let suggestion = match latest {
                Some((ref txt, copied_at, ref src_app)) => self.context_tracker.observe_latest(
                    Some(txt.as_str()),
                    copied_at,
                    src_app.as_str(),
                    Instant::now(),
                ),
                None => self
                    .context_tracker
                    .observe_latest(None, None, "", Instant::now()),
            };
            if let Some(sug) = suggestion {
                self.notify_queue
                    .clear_category(NotifyCategory::ContextSuggestion);
                let mut item = NotifyItem::simple(
                    sug.dedup_key,
                    NotifyCategory::ContextSuggestion,
                    NotifyPriority::Normal,
                    sug.title,
                    sug.summary,
                    sug.duration_secs,
                );
                item.action_label = Some(sug.action_label);
                item.action = NotifyAction::ContextAction(sug.action);
                item.can_snooze = false;
                self.push_notify_item(item);
                self.egui_ctx
                    .request_repaint_of(eframe::egui::ViewportId::from_hash_of("peeko_top_paw_v1"));
            }
        }

        let events = self.screenshot_svc.poll_events();
        self.renderer
            .paw_panel
            .toolbox_state
            .screenshot_hotkey_conflict = self.screenshot_svc.hotkey_conflict_hint.clone();

        for ev in events {
            match ev {
                ScreenshotEvent::HotkeyTriggered => {
                    if shot_installed {
                        self.execute_command(
                            now,
                            StageCommand::StartScreenshot {
                                mode: ScreenshotTriggerMode::Region,
                                delay_ms: 0,
                            },
                        );
                    }
                }
                ScreenshotEvent::HotkeyConflict(_) | ScreenshotEvent::HotkeyRegistered(_) => {}
                ScreenshotEvent::CopiedToClipboard {
                    width,
                    height,
                    auto_saved,
                } => {
                    let sub = if auto_saved.is_some() {
                        "已同时存档本地副本"
                    } else {
                        ""
                    };
                    self.say_bubble(
                        format!("截图已复制 ({width}×{height})"),
                        sub,
                        None,
                        None,
                        2.8,
                    );
                }
                ScreenshotEvent::ColorPicked { hex, .. } => {
                    self.say_bubble(format!("已复制色值 {hex}"), "", None, None, 2.6);
                }
                ScreenshotEvent::SavedToFile(path) => {
                    let fname = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    self.say_bubble("截图已保存", fname, None, None, 3.0);
                }
                ScreenshotEvent::ShareFile(path) => {
                    let _ = crate::shell::native_stage::share_sheet::show_windows_share_sheet(
                        vec![path],
                        "小兜截图".into(),
                    );
                }
                ScreenshotEvent::AddToShelf(path) => {
                    let added = self.store_shelf_files(vec![path]);
                    if added > 0 {
                        let mut item = NotifyItem::simple(
                            "screenshot-shelf-added",
                            NotifyCategory::FileShelf,
                            NotifyPriority::Low,
                            "截图已放入毛线球文件架",
                            "",
                            4.5,
                        );
                        item.action_label = Some("查看".to_string());
                        item.action = NotifyAction::OpenYarnDrawer;
                        item.can_snooze = false;
                        self.push_notify_item(item);
                    }
                }
                ScreenshotEvent::OcrCopied { char_count } => {
                    self.say_bubble(
                        format!("已复制识别文字 ({char_count} 字)"),
                        "",
                        None,
                        None,
                        2.8,
                    );
                }
                ScreenshotEvent::Notice { title, body } => {
                    self.say_bubble(title, body, None, None, 3.2);
                }
            }
        }
    }

    pub(super) fn spawn_quick_text_translation(&mut self, text: String) {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let target_lang = self.settings.toolbox.screenshot.translate_target_lang;
        let ai_cfg = self.settings.ai_quota.clone();
        let prefer_offline = self.settings.toolbox.screenshot.offline_translate_enabled;
        let model_dir = self.settings.toolbox.screenshot.offline_model_dir.clone();
        let tx = self.quick_translate_tx.clone();
        let ctx_wake = self.egui_ctx.clone();
        let _ = std::thread::Builder::new()
            .name("pawkit-quick-translate".into())
            .spawn(move || {
                let res = crate::assist::screenshot::translate::translate_plain_text(
                    &trimmed,
                    target_lang,
                    &ai_cfg,
                    prefer_offline,
                    &model_dir,
                );
                let _ = tx.send((trimmed, res));
                ctx_wake.request_repaint();
            });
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
                let keep = if let Some(tid) = dedup_key
                    .strip_prefix("todo-due-")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    is_todo_still_due(tid)
                } else if let Some(tid) = dedup_key
                    .strip_prefix("ext-todo-add:")
                    .or_else(|| dedup_key.strip_prefix("ext-todo-force-undo:"))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    todos.iter().any(|t| t.id == tid)
                } else if let Some(bid) = dedup_key
                    .strip_prefix("ext-todo-batch:")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    todos.iter().any(|t| t.batch_id.as_deref() == Some(bid))
                } else {
                    true
                };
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

    pub(super) fn sync_perf_monitor_visibility(&mut self, ctx: &egui::Context) {
        let display_sleeping = crate::shell::env_sense::screen_locked()
            || crate::shell::env_sense::display_powered_off();
        let enabled = !display_sleeping
            && self.settings.perf_monitor_enabled
            && !self.settings.disabled_plugins.contains("perf-monitor");
        let panel_open = enabled
            && self.renderer.paw_panel.open
            && self.renderer.paw_panel.active_plugin_id.is_none()
            && !self.renderer.paw_panel.reminders_page_open
            && self.renderer.paw_panel.active_tab == crate::config::PawTab::Perf;
        let capsule_metrics = if enabled && self.settings.paw_anchor_mode.is_docked() {
            self.settings.capsule_perf_metrics.clone()
        } else {
            Vec::new()
        };
        let demand = crate::assist::PerfSampleDemand {
            enabled,
            panel_open,
            capsule_metrics,
            traffic_period_days: self.settings.perf_traffic_period_days,
        };
        self.perf_svc.sync_demand(demand);
        let snap = self.perf_svc.snapshot_arc();
        crate::ui::paw_panel::set_active_perf_snapshot(ctx, snap);
    }

    pub(super) fn poll_ai_sessions_and_push_ui(&mut self, now: i64, locked: bool) {
        use crate::assist::ai_sessions::SessionNoticeKind as Kind;

        let effective_cfg = self.effective_ai_sessions_config();
        if effective_cfg.enabled != self.ai_sessions_svc.is_running() {
            self.ai_sessions_svc.sync(&effective_cfg);
        }
        while let Ok((tid, res)) = self.ai_session_jump_rx.try_recv() {
            if let Err(msg) = res {
                self.renderer.paw_panel.set_ai_session_jump_feedback(tid, msg);
            }
        }

        let snap = self.ai_sessions_svc.snapshot();
        self.settings_ui.ai_sessions_snap = std::sync::Arc::clone(&snap);
        self.renderer.paw_panel.set_ai_sessions_snapshot(
            (effective_cfg.enabled && !locked).then(|| std::sync::Arc::clone(&snap)),
        );
        self.renderer.paw_panel.ai_notices.reconcile(&effective_cfg, &snap, now, locked);
        let mut queue_changed = false;
        for transition in self.ai_sessions_svc.drain_transitions() {
            let provider = transition.key.provider;
            let Some(notice) = notice_for_ai_transition(&transition) else { continue; };
            let session = snap.sessions.iter().find(|s| s.key == transition.key);
            if !effective_cfg.show_non_desktop_sessions && session.is_some_and(|s| {
                matches!(s.origin, crate::assist::ai_sessions::SessionOrigin::Cli | crate::assist::ai_sessions::SessionOrigin::Ide)
            }) && notice.kind != Kind::Resolved {
                continue;
            }
            let quiet = (locked && !notice.kind.is_pending()) || (!locked && effective_cfg.suppress_when_foreground
                && crate::shell::ai_session_jump::is_ai_session_foreground(
                    provider.id_str(),
                    Some(transition.project_name.as_str()).filter(|p| !p.is_empty()),
                    session.and_then(|s| s.cwd.as_deref()),
                ));
            if quiet && notice.kind != Kind::Resolved {
                continue;
            }
            let key = notice.exact_key(&transition.key).unwrap_or_else(|| {
                format!("ai-notice:{}:{}:{}", transition.key.canonical_id(), notice.kind as u8, transition.timestamp_ts)
            });
            if !effective_cfg.permits_notice(provider, notice.kind) {
                continue;
            }
            let hide_sensitive = locked
                || self.main_fullscreen_hidden
                || self.top_paw_stage.is_fullscreen_hidden();
            let item = make_ai_session_notify_item(key.clone(), &transition, notice.kind, session);
            let inserted = self.renderer.paw_panel.ai_notices.receive(
                key,
                &transition,
                notice,
                session,
                crate::ui::paw_panel::AiNoticeVisibility {
                    preview: !hide_sensitive && effective_cfg.permits_preview(provider),
                    explicit_summary: !hide_sensitive && effective_cfg.permits_explicit_summary(),
                },
                now,
            );
            if !inserted || locked {
                continue;
            }

            let meta_key = (provider.id_str().to_string(), transition.key.thread_id.clone());
            if self.ai_session_transition_meta.len() >= 64
                && !self.ai_session_transition_meta.contains_key(&meta_key)
            {
                if let Some(evict_key) = self.ai_session_transition_meta.keys().next().cloned() {
                    self.ai_session_transition_meta.remove(&evict_key);
                }
            }
            if !transition.key.thread_id.starts_with("wpn-") {
                let cwd = session.and_then(|s| s.cwd.clone());
                let title = (!transition.title.trim().is_empty()).then_some(transition.title);
                self.ai_session_transition_meta.insert(meta_key, (cwd, title));
            }
            let keep_current = self.notify_queue.active().is_some_and(|active| {
                active.item.category == NotifyCategory::AiSession
                    && self.renderer.paw_panel.ai_notices.holds_banner(&active.item.dedup_key)
            });
            queue_changed |= self.notify_queue.push_with_active_held(item, keep_current);
        }

        let cards = &self.renderer.paw_panel.ai_notices;
        queue_changed |= self.notify_queue.retain_category(NotifyCategory::AiSession, |key| {
            !locked && (!key.starts_with("ai-notice:") || cards.can_present(key))
        });
        if queue_changed {
            self.sync_bubble_from_queue();
        }
    }
}

fn notice_for_ai_transition(
    tr: &crate::assist::ai_sessions::SessionTransition,
) -> Option<crate::assist::ai_sessions::SessionNotice> {
    use crate::assist::ai_sessions::{SessionNotice, SessionNoticeKind as Kind, SessionPhase};
    tr.notice.clone().or_else(|| {
        let kind = match tr.to {
            SessionPhase::Blocked => Kind::Waiting,
            SessionPhase::Completed => Kind::Completed,
            _ => return None,
        };
        Some(SessionNotice::new(kind, None, None))
    })
}

fn make_ai_session_notify_item(
    key: String,
    tr: &crate::assist::ai_sessions::SessionTransition,
    kind: crate::assist::ai_sessions::SessionNoticeKind,
    session: Option<&crate::assist::ai_sessions::AgentSession>,
) -> NotifyItem {
    use crate::assist::ai_sessions::{build_deep_link_uri, SessionNoticeKind as Kind, SessionOrigin};
    let provider = tr.key.provider;
    let label = tr.key.label();
    let pending = kind.is_pending();
    let body = if kind == Kind::Completed && !tr.key.thread_id.starts_with("wpn-") {
        tr.title.trim().chars().take(100).collect()
    } else {
        String::new()
    };
    let mut item = NotifyItem::simple(
        key,
        NotifyCategory::AiSession,
        if pending { NotifyPriority::High } else { NotifyPriority::Normal },
        format!("{label} {}", kind.label()),
        body,
        if pending { 14.0 } else { 12.0 },
    );
    item.cooldown_secs = 3.0;
    item.can_snooze = false;
    let exact = session.is_some_and(|s| s.origin == SessionOrigin::Desktop && s.can_jump)
        && build_deep_link_uri(&tr.key).is_some();
    if exact || provider.supports_window_focus() {
        item.action_label = Some(if exact {
            "回到原对话".into()
        } else if provider == crate::assist::ai_sessions::AgentProvider::Cline {
            "打开编辑器".into()
        } else {
            format!("打开 {label}")
        });
        item.action = NotifyAction::OpenAiSession {
            provider: provider.id_str().to_owned(),
            thread_id: tr.key.thread_id.clone(),
        };
    } else {
        item.action_label = Some("查看会话列表".into());
        item.action = NotifyAction::OpenAiQuota;
    }
    item
}

#[cfg(test)]
mod ai_session_notify_tests {
    use super::*;
    use crate::assist::ai_sessions::{
        AgentProvider, AiSessionsConfig, SessionKey, SessionNoticeKind as Kind, SessionPhase,
        SessionTransition,
    };

    #[test]
    fn a_question_uses_the_attention_policy_and_keeps_details_out_of_the_shared_queue() {
        let transition = SessionTransition {
            key: SessionKey::new(AgentProvider::ClaudeCode, "session-1"),
            title: "私有会话".into(),
            project_name: "pawkit".into(),
            from: SessionPhase::Running,
            to: SessionPhase::Blocked,
            reason: Some("原端问题正文".into()),
            notice: None,
            timestamp_ts: 100,
        };
        let mut cfg = AiSessionsConfig { enabled: true, ..Default::default() };
        assert_eq!(notice_for_ai_transition(&transition).unwrap().kind, Kind::Waiting);
        let item = make_ai_session_notify_item("test".into(), &transition, Kind::Question, None);
        assert_eq!(item.category, NotifyCategory::AiSession);
        assert_eq!(item.priority, NotifyPriority::High);
        assert_eq!(item.duration_secs, 14.0);
        assert_eq!(item.action_label.as_deref(), Some("打开 Claude Code"));
        assert!(item.body.is_empty());
        cfg.notice_preferences.insert("claude_code".into(), crate::assist::ai_sessions::ProviderNoticePreference {
            complete: false, ..Default::default()
        });
        assert!(cfg.permits_notice(transition.key.provider, Kind::Question));
        assert!(!cfg.permits_notice(transition.key.provider, Kind::Completed));
        assert!(!cfg.permits_preview(transition.key.provider));
    }

    #[test]
    fn external_todo_undo_cards_survive_pruning_calendar_undo_confirms_edits_and_notify_isolates_tokens() {
        use crate::app::CompanionApp;
        use crate::assist::calendar::{CalendarReminderChoice, CreateLocalEventRequest};
        use crate::config::{ExternalTodoInput, Settings, TodoItem};
        use crate::ui::stage_view::StageCommand;
        use chrono::TimeZone;

        let _data_dir_guard = crate::config::TestDataDirGuard::new("ai-01-05-09");
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            weather_enabled: false,
            calendar_enabled: true,
            auto_schedule: false,
            ..Settings::default()
        };
        let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 8, 14, 0, 0)
            .single()
            .unwrap();
        let today_str = now.format("%Y-%m-%d").to_string();

        // ── AI-01: 已完成到期待办卡正常清除，但外部单条/批量新增撤销卡与强制撤销确认卡绝不被误清 ──
        let mut due_todo = TodoItem::new("写周报".into(), 0);
        due_todo.id = "todo-due-demo".into();
        due_todo.remind_time = Some("13:30".into());
        due_todo.done_once = true;
        app.daily.todos.push(due_todo);

        let ext_one = app
            .daily
            .add_external_todo_with_schedule(
                ExternalTodoInput {
                    title: "核对报价单".into(),
                    due_date: Some(today_str.clone()),
                    remind_time: None,
                },
                Some("Codex / MCP".into()),
                Some("mcp"),
                Some("rk-ai01-single"),
                now.timestamp(),
            )
            .unwrap();
        let ext_batch = app
            .daily
            .add_external_todo_batch_checked(
                &[
                    ExternalTodoInput {
                        title: "整理会议纪要".into(),
                        due_date: None,
                        remind_time: None,
                    },
                    ExternalTodoInput {
                        title: "同步排期表".into(),
                        due_date: None,
                        remind_time: None,
                    },
                ],
                Some("Codex / MCP".into()),
                Some("mcp"),
                Some("rk-ai01-batch"),
                now.timestamp(),
            )
            .unwrap();

        app.push_notify_item(NotifyItem::simple(
            "todo-due-todo-due-demo",
            NotifyCategory::Todo,
            NotifyPriority::Normal,
            "待办提醒",
            "写周报",
            12.0,
        ));
        app.push_notify_item(NotifyItem::simple(
            format!("ext-todo-add:{}", ext_one.id),
            NotifyCategory::Todo,
            NotifyPriority::Normal,
            "来自 Codex / MCP · 已添加待办",
            "核对报价单",
            12.0,
        ));
        app.push_notify_item(NotifyItem::simple(
            format!("ext-todo-batch:{}", ext_batch.batch_id),
            NotifyCategory::Todo,
            NotifyPriority::Normal,
            "来自 Codex / MCP · 已批量添加 2 条待办",
            "整理会议纪要、同步排期表",
            12.0,
        ));

        app.prune_completed_todo_notifications(now);
        let keys_after_prune: Vec<String> = app
            .notify_queue
            .debug_items()
            .into_iter()
            .map(|it| it.dedup_key.clone())
            .collect();
        assert!(
            !keys_after_prune.contains(&"todo-due-todo-due-demo".to_string()),
            "已完成的到期待办提醒仍应自动清除"
        );
        assert!(
            keys_after_prune.contains(&format!("ext-todo-add:{}", ext_one.id)),
            "单条外部待办撤销卡不得被周期清理误删: {keys_after_prune:?}"
        );
        assert!(
            keys_after_prune.contains(&format!("ext-todo-batch:{}", ext_batch.batch_id)),
            "批量外部待办撤销卡不得被周期清理误删: {keys_after_prune:?}"
        );

        // 点击单条与整批撤销动作均可正常移除对应待办并收起通知卡
        app.execute_command(
            now,
            StageCommand::InvokePluginAction {
                plugin_id: "pawkit-external".into(),
                action_id: "undo_todo".into(),
                payload: Some(ext_one.id.clone()),
            },
        );
        assert!(!app.daily.todos.iter().any(|t| t.id == ext_one.id));
        app.execute_command(
            now,
            StageCommand::InvokePluginAction {
                plugin_id: "pawkit-external".into(),
                action_id: "undo_todo_batch".into(),
                payload: Some(format!("mcp|{}", ext_batch.batch_id)),
            },
        );
        assert!(
            !app.daily
                .todos
                .iter()
                .any(|t| t.batch_id.as_deref() == Some(&ext_batch.batch_id))
        );

        // ── AI-05: 手动改期/改名外部日程后点旧卡撤销，先弹确认卡展示当前记录，确认后再移除 ──
        let cal_created = app
            .calendar_svc
            .create_local_event(
                CreateLocalEventRequest {
                    title: "发版评审".into(),
                    date: Some("2026-12-08".into()),
                    start_time: Some("15:00".into()),
                    end_time: Some("15:30".into()),
                    start_rfc3339: None,
                    end_rfc3339: None,
                    timezone: None,
                    all_day: false,
                    location: String::new(),
                    remind_before_minutes: Some(10),
                    origin_key: None,
                    created_by: Some("Codex / MCP".into()),
                },
                10,
            )
            .unwrap();
        app.execute_command(
            now,
            StageCommand::UpsertLocalCalendarEvent {
                uid: Some(cal_created.uid.clone()),
                title: "发版评审（改至16点）".into(),
                start_unix: cal_created.start_unix + 3600,
                end_unix: cal_created.end_unix.map(|e| e + 3600),
                all_day: false,
                location: String::new(),
                reminder_choice: CalendarReminderChoice::BeforeMinutes(10),
            },
        );
        app.execute_command(
            now,
            StageCommand::InvokePluginAction {
                plugin_id: "pawkit-external".into(),
                action_id: "undo_calendar".into(),
                payload: Some(cal_created.uid.clone()),
            },
        );
        assert!(
            app.calendar_svc
                .snapshot()
                .events
                .iter()
                .any(|e| e.uid == cal_created.uid),
            "手动改期后首次点击旧撤销卡不得直接删掉用户修改后的日程"
        );
        let confirm_key = format!("ext-cal-force-undo:{}", cal_created.uid);
        let confirm_entry = app
            .notify_queue
            .debug_items()
            .into_iter()
            .find(|it| it.dedup_key == confirm_key)
            .expect("应弹出日程强制撤销二次确认卡");
        assert!(confirm_entry.body.contains("发版评审（改至16点）"));

        app.execute_command(
            now,
            StageCommand::InvokePluginAction {
                plugin_id: "pawkit-external".into(),
                action_id: "force_undo_calendar".into(),
                payload: Some(cal_created.uid.clone()),
            },
        );
        assert!(
            !app.calendar_svc
                .snapshot()
                .events
                .iter()
                .any(|e| e.uid == cal_created.uid),
            "二次确认强制撤销后应成功移除该日程"
        );

        // ── AI-09: 两个不同授权来源发送同分类同 ID 提醒互不覆盖；同一来源发送相同 ID 更新自身 ──
        let push_source_notify = |app: &mut CompanionApp, token_id: &str, src: &str, body: &str| {
            let mut item = NotifyItem::simple(
                format!("notice-api:{token_id}:agent:build-job"),
                NotifyCategory::Plugin,
                NotifyPriority::Normal,
                format!("来自 {src} · 构建提醒"),
                body.to_string(),
                12.0,
            );
            item.can_snooze = false;
            app.push_notify_item(item);
        };
        push_source_notify(&mut app, "named:tool-a", "令牌 · tool-a", "A 初次通知");
        push_source_notify(&mut app, "named:tool-b", "令牌 · tool-b", "B 同名通知");
        push_source_notify(&mut app, "named:tool-a", "令牌 · tool-a", "A 更新通知");

        let plugin_entries: Vec<_> = app
            .notify_queue
            .debug_items()
            .into_iter()
            .filter(|it| it.dedup_key.starts_with("notice-api:"))
            .collect();
        assert_eq!(
            plugin_entries.len(),
            2,
            "不同来源的同分类同 ID 提醒应分别保留，同一来源同 ID 应原地更新"
        );
        assert!(plugin_entries.iter().any(|it| it.body == "A 更新通知"));
        assert!(plugin_entries.iter().any(|it| it.body == "B 同名通知"));
    }
}
