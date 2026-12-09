//! The user's free-landing throw is the invitation. The cat's return shot is never another invitation.
use super::{Activity, CompanionApp, PawAnchorMode, Phase, StageCommand};
use crate::config::PawVisibility;
use crate::shell::native_stage::MonitorWorkArea;
use crate::shell::paw_physics::{MonitorBoundsPt, FLOATING_PAW_RADIUS_PT};
use pawkit_pet::bag_chase::BagChase;

#[derive(Clone, Copy)]
pub(super) struct Landing {
    monitor: MonitorWorkArea,
    relative: [f32; 2],
}

impl Landing {
    fn center(self) -> (i32, i32) {
        let bounds = MonitorBoundsPt::from_monitor(self.monitor, FLOATING_PAW_RADIUS_PT);
        bounds.local_pt_to_px(crate::shell::native_stage::free_paw_center(
            self.relative,
            bounds.w_pt,
            bounds.h_pt,
        ))
    }
}

#[derive(Default)]
pub(super) struct BagPlay {
    pub(super) player_shot: bool,
    waiting: Option<Landing>,
    active: Option<Landing>,
}

impl BagPlay {
    pub(super) fn busy(&self) -> bool {
        self.waiting.is_some() || self.active.is_some()
    }
    pub(super) fn monitor_area(&self) -> Option<[i32; 4]> {
        let (l, t, r, b) = self.active?.monitor.work_area;
        Some([l, t, r, b])
    }
}

impl CompanionApp {
    fn cat_can_play_bag(&self) -> bool {
        self.daily_pet_actions()
            && !self.main_fullscreen_hidden
            && self.settings.paw_visibility != PawVisibility::Hidden
            && !self.health.pomo.focus_session_active()
            && self
                .stage
                .atlas
                .has_clip(pawkit_pet::window_perch::CLIMB_CLIP)
            && self
                .stage
                .atlas
                .clips
                .get("play")
                .is_some_and(|clip| clip.frame_count() >= 8)
    }

    pub(super) fn finish_bag_gesture(
        &mut self,
        was_flying: bool,
        locked: bool,
        mode: PawAnchorMode,
        monitor: Option<MonitorWorkArea>,
        relative: [f32; 2],
    ) {
        let player_shot = std::mem::take(&mut self.bag_play.player_shot);
        if !was_flying
            || !player_shot
            || locked
            || mode != PawAnchorMode::FreeStay
            || !self.cat_can_play_bag()
        {
            return;
        }
        let Some(monitor) = monitor else {
            return;
        };
        self.bag_play.waiting = Some(Landing { monitor, relative });
        self.leave_perch_for_bag();
        self.stage.behavior.request_for_secs(Activity::FrontSit, 5);
        self.egui_ctx.request_repaint();
    }

    pub(super) fn release_bag_target(&mut self) {
        self.bag_play.waiting = None;
        if let Some(chase) = &mut self.stage.bag_chase {
            chase.return_home();
        }
    }

    pub(super) fn interrupt_bag_command(&mut self, cmd: &StageCommand) {
        use StageCommand::*;
        if !self.bag_play.busy() && !self.bag_play.player_shot {
            return;
        }
        match cmd {
            SetPetDisplayMode(_)
            | SwitchPetPack(_)
            | SetEdgeDock(_)
            | ToggleEdgeDock
            | TogglePureCapsuleMode
            | ToggleCompactMode => {
                self.bag_play = BagPlay::default();
                self.stage.bag_chase = None;
            }
            ReturnPawToCat
            | SnapPawToTop
            | SnapPawToTaskbar
            | TogglePawPanel
            | RequestActivity(_)
            | RequestSittingAction(_)
            | RequestWakeStrollShowcase
            | TriggerCatStretchOnly
            | RequestGroom
            | StartFocus(_)
            | StartBreak(_)
            | SetStageScalePercent(_)
            | ZoomPetAtPointer { .. } => {
                self.bag_play.player_shot = false;
                self.release_bag_target();
            }
            _ => {}
        }
    }

    pub(super) fn sync_bag_chase(&mut self, locked: bool, dragging: bool) {
        if !self.bag_play.busy() {
            return;
        }
        if !self.cat_can_play_bag() || locked {
            self.bag_play = BagPlay::default();
            self.stage.bag_chase = None;
            return;
        }
        if self.stage.bag_chase.is_none() {
            self.bag_play.active = None;
        }
        // A direct pet drag is reanchored at the visible cat on release by the native stage.
        if dragging {
            self.bag_play.waiting = None;
            return;
        }
        if self.active_drawer.is_some()
            || self.settings_ui.open
            || self.renderer.paw_panel.open
            || self.renderer.paw_panel.show_context_menu
            || (!self.paw_gesture.is_idle() && !self.paw_gesture.is_flying())
        {
            self.release_bag_target();
        }
        let Some(target) = self.bag_play.waiting else {
            return;
        };
        if !self.paw_gesture.is_idle()
            || self.settings.paw_anchor_mode != PawAnchorMode::FreeStay
            || self.settings.paw_free_monitor != Some(target.monitor.index)
            || self.settings.paw_free_rel_pos != Some(target.relative)
        {
            self.bag_play.waiting = None;
            return;
        }
        if self.stage.bag_chase.is_some()
            || self.stage.window_perch.is_some()
            || self.stage.behavior.current != Activity::FrontSit
            || self.stage.behavior.phase != Phase::Rest
            || self.stage.behavior.active_sitting_action.is_some()
        {
            return;
        }
        let Some((ground, _, scale)) = self.perch_world() else {
            return;
        };
        let Some(tip) = self.stage.bag_swat_tip() else {
            self.bag_play.waiting = None;
            return;
        };
        let center = target.center();
        let (l, t, r, _) = target.monitor.work_area;
        let bag = [
            f64::from(center.0 - ground[0]) / scale,
            f64::from(center.1 - ground[1]) / scale,
        ];
        let room = [
            f64::from(center.0 - l) / scale,
            f64::from(r - center.0) / scale,
        ];
        let size = crate::ui::theme::PawCushionStyle::floating_size(
            crate::ui::theme::stage_ui_scale(self.settings.stage_scale),
        );
        let radius = f64::from(crate::ui::theme::PawCushionStyle::body_radius(size))
            * f64::from(target.monitor.scale_factor_x100)
            / (100.0 * scale);
        // Do not chase a paw cushion resting so close to the top or narrow corners that
        // the cat's head or body would walk outside the monitor work area.
        let top_room = f64::from(center.1 - t) / scale;
        let min_side_room = tip[0] + 0.82 * radius + 104.0;
        if top_room < 185.0 || room[0].max(room[1]) < min_side_room {
            self.bag_play.waiting = None;
            return;
        }
        self.stage.bag_chase = Some(BagChase::new(bag, radius, tip, room));
        self.bag_play.active = self.bag_play.waiting.take();
        self.egui_ctx.request_repaint();
    }

    pub(super) fn strike_bag_on_contact(&mut self, monitors: &[MonitorWorkArea]) {
        if !self
            .stage
            .bag_chase
            .as_mut()
            .is_some_and(|c| c.take_impact())
        {
            return;
        }
        let Some(target) = self.bag_play.active else {
            return;
        };
        if self.settings.paw_anchor_mode != PawAnchorMode::FreeStay
            || self.renderer.paw_panel.open
            || self.settings.paw_free_rel_pos != Some(target.relative)
            || self.settings.paw_free_monitor != Some(target.monitor.index)
            || !monitors.iter().any(|m| {
                m.index == target.monitor.index
                    && m.work_area == target.monitor.work_area
                    && m.scale_factor_x100 == target.monitor.scale_factor_x100
            })
        {
            return;
        }
        let angle = self.stage.behavior.next_swat_angle();
        if self
            .paw_gesture
            .swat(target.monitor, target.center(), angle)
        {
            self.bag_play.player_shot = false;
            self.egui_ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::shell::paw_physics::PawGestureState;
    use eframe::egui;

    #[test]
    fn player_landing_moves_the_real_cat_and_contact_relaunches_the_same_bag_once() {
        let ctx = egui::Context::default();
        let monitor = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        };
        let rel = [0.36, 0.39];
        let settings = Settings {
            compact_mode: false,
            office_mode: false,
            edge_dock: None,
            auto_schedule: false,
            stage_scale: 0.4,
            full_pos: Some([750.0, 620.0]),
            paw_anchor_mode: PawAnchorMode::FreeStay,
            paw_free_monitor: Some(0),
            paw_free_rel_pos: Some(rel),
            ..Settings::default()
        };
        let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
        app.last_work_area_px = Some(monitor.work_area);
        let mut raw = egui::RawInput::default();
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(0.4);
        let _ = ctx.run(raw, |_| {});
        for (mode, flying) in [
            (PawAnchorMode::Taskbar, true),
            (PawAnchorMode::TopFixed, true),
            (PawAnchorMode::FreeStay, false),
        ] {
            app.bag_play.player_shot = true;
            app.finish_bag_gesture(flying, false, mode, Some(monitor), rel);
            assert!(!app.bag_play.busy());
        }
        app.settings.office_mode = true;
        app.bag_play.player_shot = true;
        app.finish_bag_gesture(true, false, PawAnchorMode::FreeStay, Some(monitor), rel);
        assert!(!app.bag_play.busy());
        app.settings.office_mode = false;
        app.stage.behavior.enter_rest(Activity::FrontSit);
        app.stage.behavior.active_sitting_action = None;
        app.bag_play.player_shot = true;
        app.finish_bag_gesture(true, false, PawAnchorMode::FreeStay, Some(monitor), rel);
        let mut saw_walk = false;
        let mut hit = false;
        for _ in 0..4200 {
            app.sync_bag_chase(false, false);
            app.stage.step_frame(1.0 / 60.0, None, false);
            let before = app.paw_gesture.is_flying();
            app.strike_bag_on_contact(&[monitor]);
            if let Some((clip, index)) = app.stage.displayed_clip() {
                saw_walk |= matches!(clip, "walk" | "walk-left") && app.stage.bag_chase.is_some();
                if !before && app.paw_gesture.is_flying() {
                    assert!(!hit);
                    assert_eq!(
                        (clip, index),
                        ("play-left", pawkit_pet::jb6_book::PLAY_CONTACT_FRAME)
                    );
                    let (x, y, _) = app.paw_gesture.active_screen_center_px().unwrap();
                    assert_eq!(
                        (x, y),
                        Landing {
                            monitor,
                            relative: rel
                        }
                        .center()
                    );
                    // Let the cat's shot settle: its flight cannot arm another round.
                    app.paw_gesture = PawGestureState::Idle;
                    app.finish_bag_gesture(
                        true,
                        false,
                        PawAnchorMode::FreeStay,
                        Some(monitor),
                        rel,
                    );
                    assert!(app.bag_play.waiting.is_none());
                    hit = true;
                }
            }
            if hit && !app.bag_play.busy() {
                break;
            }
        }
        assert!(saw_walk && hit);
        assert!(app.stage.bag_chase.is_none() && !app.bag_play.busy());
    }
}
