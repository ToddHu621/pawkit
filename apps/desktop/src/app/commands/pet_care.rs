//! 桌宠姿态/缩放/贴边/演示与健康饮水/专注/护理/待办命令。

use crate::app::{plugins, CompanionApp};
use crate::assist::UnreadItem;
use crate::care::notify_queue::NotifyCategory;
use crate::care::reminders::{
    acknowledge_reminder_id, acknowledge_reminder_kind, todo_reminder_id,
};
use crate::config::{Activity, PersistedReminderKind};
#[cfg(windows)]
use crate::shell::native_stage::{resolved_cat_screen_anchor, COMPACT_X_OFFSET, WORLD_GROUND_Y};
use crate::ui::share_card::spawn_share_card_job;
use crate::ui::stage_view::{ActiveDrawer, BubbleAction, PreviewShowcase, StageCommand};
use chrono::Local;
use eframe::egui;
use std::time::{Duration, Instant};

impl CompanionApp {
    fn zoom_pet(&mut self, percent: i32, offset_from_anchor: egui::Vec2) {
        let previous_scale = self.settings.stage_scale;
        if !self.settings.set_stage_scale_percent(percent) {
            return;
        }
        #[cfg(windows)]
        {
            let old_ppp = self.egui_ctx.pixels_per_point();
            let new_ppp = old_ppp * self.settings.stage_scale / previous_scale;
            let pivot_shift = offset_from_anchor * (old_ppp - new_ppp);
            if let Some(edge) = self.settings.edge_dock {
                if let Some([x, y]) = self.settings.edge_dock_anchor_px.as_mut() {
                    // Keep the perpendicular axis pinned to the screen edge.
                    match edge {
                        crate::config::EdgeDock::Left | crate::config::EdgeDock::Right => {
                            *y += pivot_shift.y;
                        }
                        crate::config::EdgeDock::Bottom => *x += pivot_shift.x,
                    }
                }
            } else if let Some(work_area) = self.last_work_area_px {
                let compact = self.settings.compact_mode;
                let world_x = self.stage.behavior.x as f32
                    + if compact { COMPACT_X_OFFSET } else { 0.0 };
                let origin = if compact {
                    &mut self.settings.compact_pos
                } else {
                    &mut self.settings.full_pos
                };
                let (screen_x, screen_y) =
                    resolved_cat_screen_anchor(*origin, world_x, compact, old_ppp, work_area);
                // Preserve the fractional origin between detents to prevent cumulative
                // rounding drift. Reset an axis to the visible position when clamped.
                let residual = |saved: f32, world: f32, visible: i32| {
                    if saved.round() + (world * old_ppp).round() == visible as f32 {
                        saved - saved.round()
                    } else {
                        0.0
                    }
                };
                let (fraction_x, fraction_y) = origin.map_or((0.0, 0.0), |[x, y]| {
                    (residual(x, world_x, screen_x), residual(y, WORLD_GROUND_Y, screen_y))
                });
                *origin = Some([
                    screen_x as f32 + fraction_x + pivot_shift.x - (world_x * new_ppp).round(),
                    screen_y as f32 + fraction_y + pivot_shift.y - (WORLD_GROUND_Y * new_ppp).round(),
                ]);
            }
        }
        #[cfg(not(windows))]
        let _ = (previous_scale, offset_from_anchor);
        self.queue_settings_save();
        self.egui_ctx.request_repaint();
    }

    pub(super) fn handle_pet_cmd(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        match cmd {
            StageCommand::RequestActivity(act) => {
                let starting_travel = matches!(act, Activity::Stroll | Activity::Eat | Activity::Drink | Activity::Play);
                self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), starting_travel);
                if self.stage.behavior.can_request_prop(act) {
                    self.renderer.acknowledge_prop_action(act);
                    self.stage.behavior.request(act);
                }
            }
            StageCommand::RequestSittingAction(sa) => {
                self.stage.behavior.request_sitting_action(sa);
            }
            StageCommand::RequestWakeStrollShowcase => {
                self.stage.behavior.request_wake_stroll_showcase();
            }
            StageCommand::TriggerCatStretchOnly => {
                self.stage.behavior.request_gesture(true);
            }
            StageCommand::RequestGroom => {
                self.stage.behavior.request_gesture(false);
            }
            StageCommand::ResumeAutoSchedule => {
                self.settings.auto_schedule = true;
                self.save_settings_with_feedback();
                if self.daily_pet_actions() { self.stage.behavior.resume_auto(); }
            }
            StageCommand::ToggleCompactMode => {
                self.settings.edge_dock = None;
                self.stage.behavior.set_edge_peek(false);
                self.settings.compact_mode = !self.settings.compact_mode;
                self.save_settings_with_feedback();
                self.active_drawer = None;
            }
            StageCommand::SetPetDisplayMode(mode) => {
                self.set_pet_display_mode(now, mode);
            }
            StageCommand::SetStageScalePercent(percent) => {
                self.zoom_pet(percent, egui::Vec2::ZERO);
            }
            StageCommand::ZoomPetAtPointer { percent, offset_from_anchor } => {
                self.zoom_pet(percent, offset_from_anchor);
            }
            StageCommand::SetEdgeDock(target) => {
                if let Some(edge) = target {
                    if self.settings.edge_dock != Some(edge) {
                        self.settings.edge_dock_anchor_px = None;
                    }
                    self.settings.last_edge_dock = edge;
                    if self.settings.edge_dock_anchor_px.is_none() {
                        self.want_quick_dock_anchor = true;
                    }
                }
                self.settings.edge_dock = target;
                self.stage.behavior.set_edge_peek(target.is_some());
                self.active_drawer = None;
                self.save_settings_with_feedback();
            }
            StageCommand::ToggleEdgeDock => {
                let next = if self.settings.edge_dock.is_some() {
                    None
                } else {
                    Some(self.settings.last_edge_dock)
                };
                self.execute_command(now, StageCommand::SetEdgeDock(next));
            }
            StageCommand::GenerateShareCard => {
                if self.share_card_rx.is_some() {
                    self.say_bubble("正在绘制陪班手账卡…", "", None, None, 3.0);
                } else {
                    let ctx_wake = self.egui_ctx.clone();
                    match spawn_share_card_job(
                        self.settings.clone(),
                        self.daily.clone(),
                        Some(self.active_assets.clone()),
                        self.stage.current_pixels.to_vec(),
                        move || ctx_wake.request_repaint(),
                    ) {
                        Some(rx) => {
                            self.share_card_rx = Some(rx);
                            self.say_bubble("正在生成陪班手账卡…", "", None, None, 3.5);
                        }
                        None => {
                            self.say_bubble("正在绘制陪班手账卡…", "", None, None, 3.0);
                        }
                    }
                }
            }
            StageCommand::SwitchPetPack(dir) => {
                self.petpack_loader.request(dir, &self.egui_ctx);
                self.settings_ui.petpack_loading = true;
                self.settings_ui.petpack_notice = "正在读取角色包…".into();
            }
            StageCommand::TriggerPreview(showcase) => {
                self.user_hidden = false;
                self.active_drawer = None;
                let animate_pet = self.daily_pet_actions();
                match showcase {
                    PreviewShowcase::Messenger => {
                        self.flash_svc.preview();
                        let preview_unread = self
                            .flash_svc
                            .presented_unreads()
                            .last()
                            .copied()
                            .unwrap_or_else(|| {
                                UnreadItem::unidentified(crate::assist::MessengerClient::WeChat)
                            });
                        let now_inst = Instant::now();
                        self.messenger_preview_banner = Some((
                            now_inst,
                            now_inst + Duration::from_secs_f32(5.5),
                            preview_unread,
                        ));
                    }
                    PreviewShowcase::Hydration => {
                        self.renderer.trigger_water_cup(35.0);
                        self.nudge_sit_up_alert(75);
                        let ml_today = self.daily.water_cups * self.settings.water_cup_ml;
                        self.set_preview_bubble(
                            format!(
                                "该喝水啦 ({}/{})",
                                self.daily.water_cups, self.settings.water_goal_cups
                            ),
                            format!("今日已喝 {ml_today} ml · 喝口温水"),
                            Some("喝了一杯"),
                            Some(BubbleAction::DrinkWater),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::Sedentary => {
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        let mins = self.settings.sedentary_mins;
                        self.set_preview_bubble(
                            format!("连续办公 {mins} 分钟啦"),
                            format!("舒展一下肩颈 · 今日已活动 {} 次", self.daily.stretch_breaks),
                            Some("我已活动"),
                            Some(BubbleAction::DoStretch),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::FocusFinished => {
                        let mins = self.settings.focus_default_mins;
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        self.set_preview_bubble(
                            format!("专注 {mins} 分钟完成"),
                            format!(
                                "今日累计 {} 分钟 · 歇一歇眼睛",
                                self.daily.focus_minutes
                            ),
                            None,
                            None,
                            16.0,
                            false,
                        );
                    }
                    PreviewShowcase::MailOtp => {
                        self.nudge_sit_up_alert(75);
                        self.set_preview_bubble(
                            "叼来验证码 842916",
                            "60 秒后自动打码",
                            Some("复制验证码"),
                            Some(BubbleAction::CopyOtp("842916".to_string())),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::LowBattery => {
                        let bt = self.bt_svc.snapshot();
                        let dev_name = bt
                            .first()
                            .map(|d| d.name.as_str())
                            .unwrap_or("无线降噪耳机");
                        let pct = bt.first().and_then(|d| d.battery).unwrap_or(18).min(20);
                        self.set_preview_bubble(
                            format!("「{dev_name}」电量仅剩 {pct}%"),
                            "外设电量偏低，记得充电",
                            None,
                            None,
                            16.0,
                            false,
                        );
                    }
                    PreviewShowcase::CareDue => {
                        let sample_title = self
                            .settings
                            .care_tasks
                            .iter()
                            .find(|t| t.enabled)
                            .map(|t| t.title.clone())
                            .unwrap_or_else(|| "定期驱虫护理".to_string());
                        self.set_preview_bubble(
                            format!("「{sample_title}」今天到期"),
                            "完成后可一键打卡复位",
                            Some("查看护理"),
                            Some(BubbleAction::OpenDrawer(ActiveDrawer::Bowl)),
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::WeatherAlert => {
                        self.set_preview_bubble(
                            "家里稍后有雷阵雨",
                            "留意关窗与室内温度",
                            None,
                            None,
                            18.0,
                            false,
                        );
                    }
                    PreviewShowcase::OffWork => {
                        if animate_pet {
                            self.stage.behavior.request_gesture(true);
                        }
                        self.set_preview_bubble(
                            "到点下班啦~",
                            "今天辛苦啦，准备收工吧",
                            None,
                            None,
                            18.0,
                            false,
                        );
                    }
                }
            }
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }

    pub(super) fn handle_care_cmd(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        match cmd {
            command @ (StageCommand::RequestStretch
            | StageCommand::ConfirmUserStretched
            | StageCommand::RecordSedentaryStand) => {
                match self.health.record_sedentary_stand(&mut self.daily, Instant::now()) {
                    Ok(true) => {
                        self.notify_queue.clear_category(NotifyCategory::Sedentary);
                        self.sync_bubble_from_queue();
                        if self.daily_pet_actions() {
                            self.execute_command(now, StageCommand::TriggerCatStretchOnly);
                        }
                        if matches!(command, StageCommand::ConfirmUserStretched) {
                            self.say_bubble(
                                format!("已记录活动伸展（今日 {} 次）", self.daily.stretch_breaks),
                                "", None, None, 4.0,
                            );
                        }
                        self.egui_ctx.request_repaint();
                    }
                    Ok(false) => {}
                    Err(error) => self.say_bubble("起身记录保存失败", error, None, None, 4.0),
                }
            }
            StageCommand::UndoSedentaryStand => {
                match self.health.undo_sedentary_stand(
                    &mut self.daily, Instant::now(), now.timestamp(), self.settings.sedentary_enabled,
                ) {
                    Ok(true) => self.egui_ctx.request_repaint(),
                    Ok(false) => {}
                    Err(error) => self.say_bubble("撤销起身记录失败", error, None, None, 4.0),
                }
            }
            StageCommand::StartFocus(mins) => {
                self.health.start_focus(mins);
                self.stage.behavior.focus_locked = true;
                if self.daily_pet_actions() {
                    self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), true);
                    let sleep_act = if self.settings.show_bed_when_sleeping {
                        Activity::BedSleep
                    } else {
                        Activity::GroundSleep
                    };
                    self.stage
                        .behavior
                        .request_for_secs(sleep_act, (mins as i64) * 60);
                }
                self.say_bubble(format!("开始专注 {mins} 分钟"), "", None, None, 4.0);
            }
            StageCommand::StartBreak(mins) => {
                let was_focusing = self.health.pomo.focus_session_active();
                self.health.start_break(mins);
                self.stage.behavior.focus_locked = false;
                if was_focusing {
                    self.stage.behavior.release_manual_hold();
                }
            }
            StageCommand::StopFocus => {
                let was_focusing = self.health.pomo.focus_session_active();
                self.health.stop_focus();
                self.stage.behavior.focus_locked = false;
                if was_focusing {
                    self.stage.behavior.release_manual_hold();
                }
            }
            StageCommand::ToggleFocusPause => {
                self.health.toggle_focus_pause();
                self.stage.behavior.focus_locked = self.health.pomo.focus_session_active();
            }
            StageCommand::SetFocusDuration { is_break, mins } => {
                let changed = if is_break {
                    let clamped = mins.clamp(1, 60);
                    if self.settings.focus_break_mins != clamped {
                        self.settings.focus_break_mins = clamped;
                        true
                    } else {
                        false
                    }
                } else {
                    let clamped = mins.clamp(5, 120);
                    if self.settings.focus_default_mins != clamped {
                        self.settings.focus_default_mins = clamped;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    self.save_settings_with_feedback();
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::DrinkWater => {
                self.health.record_drink(&mut self.daily, now);
                let _ = acknowledge_reminder_kind(&mut self.daily, PersistedReminderKind::Water);
                self.notify_queue.clear_category(NotifyCategory::Hydration);
                if self.daily_pet_actions() {
                    self.update_desktop_travel_limits(self.egui_ctx.pixels_per_point(), true);
                    if self.stage.behavior.can_request_prop(Activity::Drink) {
                        self.renderer.acknowledge_prop_action(Activity::Drink);
                        if !self.intercept_perch_command(&StageCommand::RequestActivity(Activity::Drink)) {
                            self.stage.trigger_drink();
                        }
                    }
                } else {
                    self.renderer.trigger_water_cup(5.0);
                }
                self.say_bubble(
                    format!(
                        "已喝水 {}/{} 杯",
                        self.daily.water_cups, self.settings.water_goal_cups
                    ),
                    "",
                    None,
                    None,
                    4.0,
                );
            }
            StageCommand::UndoDrinkWater => {
                if self.health.undo_drink(&mut self.daily, now) {
                    self.say_bubble("已撤销这次饮水记录", "", None, None, 2.8);
                }
            }
            StageCommand::SetWaterEnabled(enabled) => {
                if self.settings.water_enabled != enabled {
                    self.settings.water_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "water", enabled);
                    if !enabled {
                        self.health.water_elapsed_secs = 0.0;
                        self.notify_queue.clear_category(NotifyCategory::Hydration);
                        self.sync_bubble_from_queue();
                    }
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::SetSedentaryEnabled(enabled) => {
                if self.settings.sedentary_enabled != enabled {
                    self.settings.sedentary_enabled = enabled;
                    plugins::sync_builtin_disabled_entry(&mut self.settings, "sedentary", enabled);
                    if !enabled {
                        self.health.reset_sedentary_timer();
                        self.notify_queue.clear_category(NotifyCategory::Sedentary);
                        self.sync_bubble_from_queue();
                    }
                    self.save_settings_with_feedback();
                }
            }
            StageCommand::MarkCareDone(id) => {
                let today_str = now.format("%Y-%m-%d").to_string();
                let mut done_title = None;
                for t in &mut self.settings.care_tasks {
                    if t.id == id {
                        t.mark_done(&today_str);
                        done_title = Some(t.title.clone());
                    }
                }
                let _ = acknowledge_reminder_id(&mut self.daily, &format!("care-due-{id}"));
                self.save_settings_with_feedback();
                if let Some(title) = done_title {
                    self.say_bubble(format!("已完成「{title}」"), "", None, None, 4.5);
                }
            }
            StageCommand::CompleteTodo(id) => {
                let today_str = now.format("%Y-%m-%d").to_string();
                let done_title = self.daily.complete_todo_by_id(&id, &today_str);
                let rem_id = todo_reminder_id(&id);
                let _ = acknowledge_reminder_id(&mut self.daily, &rem_id);
                self.renderer.paw_panel.forget_retained_notice(&rem_id);
                self.reviewed_reminder.take_if(|(rk, _)| rk == &rem_id);
                self.notify_queue.clear_key(&rem_id);
                self.sync_bubble_from_queue();
                if let Some(t) = done_title {
                    self.say_bubble(format!("已完成「{t}」"), "", None, None, 4.0);
                }
                self.egui_ctx.request_repaint();
            }
            StageCommand::ResetFoodBag => {
                self.settings.food.opened_date = now.format("%Y-%m-%d").to_string();
                let _ = acknowledge_reminder_id(&mut self.daily, "care-due-food");
                self.save_settings_with_feedback();
                self.say_bubble("已记录新粮开袋", "", None, None, 4.5);
            }
            _ => unreachable!("dispatched by commands::execute_command"),
        }
    }
}
