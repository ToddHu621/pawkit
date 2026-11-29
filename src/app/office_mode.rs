use super::CompanionApp;
use crate::config::{PetDisplayMode, SittingAction};
use crate::shell::office_input::{OfficeFrame, OfficeInput};
use crate::ui::stage_view::StageCommand;
use chrono::{DateTime, Local};
use eframe::egui::{Event, Pos2};
use std::time::Instant;

const OFFICE_NAP_IDLE_SECS: f64 = 60.0;

#[derive(Default)]
pub(super) struct OfficeInputMonitor {
    enabled: bool,
    listener: Option<OfficeInput>,
    pointer: OfficePointerFilter,
}

#[derive(Default)]
struct OfficePointerFilter {
    last_external_at: Option<Instant>,
    ignored_at: Option<Instant>,
}

impl OfficePointerFilter {
    fn apply(&mut self, frame: &mut OfficeFrame, handled_by_pawkit: bool) {
        if handled_by_pawkit {
            self.ignored_at = frame.mouse_activity_at;
        } else if frame.mouse_activity_at != self.ignored_at {
            self.last_external_at = frame.mouse_activity_at;
            return;
        }
        // Keep the previous grip. A finished local click or wheel must not be replayed later.
        frame.mouse_activity_at = self.last_external_at;
        frame.mouse_buttons = [false; 3];
        frame.mouse_motion = [0.0; 2];
        frame.wheel = 0;
        frame.pointer_active = false;
    }
}

impl CompanionApp {
    pub(super) fn set_pet_display_mode(&mut self, now: DateTime<Local>, mode: PetDisplayMode) {
        let keep_bed_drawer = self.active_drawer == Some(crate::ui::stage_view::ActiveDrawer::Bed)
            && matches!(mode, PetDisplayMode::Daily | PetDisplayMode::Office)
            && !self.user_hidden
            && self.settings.edge_dock.is_none();
        if !keep_bed_drawer {
            self.active_drawer = None;
        }
        self.user_hidden = mode == PetDisplayMode::Hidden;
        if !self.user_hidden {
            self.pure_capsule_mode = false;
            self.renderer.paw_panel.pure_capsule_mode = false;
            self.renderer.paw_panel.close();
        }

        if mode != PetDisplayMode::Office {
            self.office_input.listener = None;
            self.office_input.pointer = OfficePointerFilter::default();
            self.renderer.set_office_input_frame(OfficeFrame::default());
        }
        match mode {
            PetDisplayMode::Hidden => {}
            PetDisplayMode::Docked => {
                self.execute_command(now, StageCommand::SetEdgeDock(Some(self.settings.last_edge_dock)));
            }
            PetDisplayMode::Daily | PetDisplayMode::Office => {
                let office = mode == PetDisplayMode::Office;
                let changed = self.settings.office_mode != office;
                self.settings.office_mode = office;
                let was_docked = self.settings.edge_dock.is_some();
                if was_docked {
                    self.execute_command(now, StageCommand::SetEdgeDock(None));
                } else if changed {
                    self.save_settings_with_feedback();
                }
                if office && (changed || was_docked) {
                    self.stage.behavior.automatic = false;
                    self.stage.behavior.request_sitting_action_for_secs(SittingAction::Blink, 5);
                } else if !office && changed && self.settings.auto_schedule {
                    self.stage.behavior.resume_auto();
                }
            }
        }
    }

    /// Only the native desktop entry point enables system input feedback.
    pub fn enable_office_input(&mut self) {
        self.office_input.enabled = true;
    }

    pub(super) fn update_office_input(
        &mut self, now: Instant, locked: bool, cursor_in_window: Option<Pos2>, dragging: bool,
    ) {
        if !self.office_input.enabled {
            return;
        }
        if locked || self.user_hidden || self.main_fullscreen_hidden
            || self.settings.pet_display_mode() != PetDisplayMode::Office
        {
            if self.office_input.listener.take().is_some() {
                self.office_input.pointer = OfficePointerFilter::default();
                self.renderer.set_office_input_frame(OfficeFrame::default());
            }
            return;
        }
        let ctx = &self.egui_ctx;
        if self.office_input.listener.is_none() {
            self.office_input.listener = OfficeInput::start(ctx.clone());
        }
        if let Some(listener) = &self.office_input.listener {
            let mut frame = listener.frame(now);
            let ppp = ctx.pixels_per_point();
            let handled_by_pawkit = dragging
                || cursor_in_window.is_some_and(|p| crate::shell::native_stage::main_stage_contains_pointer_px(
                    (p.x * ppp).floor() as i32, (p.y * ppp).floor() as i32,
                ))
                || ctx.input(|input| {
                    input.pointer.any_down() || input.events.iter().any(|event| {
                        matches!(event, Event::PointerButton { .. } | Event::MouseWheel { .. })
                    })
                });
            self.office_input.pointer.apply(&mut frame, handled_by_pawkit);
            if self.active_drawer.is_some() {
                frame.keys.clear();
            } else if !dragging {
                frame.idle_long_enough_to_nap =
                    crate::shell::env_sense::user_idle_seconds() >= OFFICE_NAP_IDLE_SECS;
            }
            self.renderer.set_office_input_frame(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn office_local_click_and_wheel_do_not_move_or_rearm_the_paw() {
        let mut filter = OfficePointerFilter::default();
        let at = Instant::now();
        for button in [1, 2] {
            let mut click = OfficeFrame {
                mouse_activity_at: Some(at), pointer_active: true, wheel: 1,
                ..Default::default()
            };
            click.mouse_buttons[button] = true;
            filter.apply(&mut click, true);
            assert!(!click.pointer_active && click.mouse_activity_at.is_none());
            assert_eq!(click.wheel, 0);
            assert_eq!(click.mouse_buttons, [false; 3]);
        }

        let external = at + Duration::from_millis(20);
        let mut outside = OfficeFrame { mouse_activity_at: Some(external), pointer_active: true, ..Default::default() };
        filter.apply(&mut outside, false);
        assert!(outside.pointer_active);
        let local = external + Duration::from_millis(20);
        for on_stage in [true, false] {
            let mut wheel = OfficeFrame {
                mouse_activity_at: Some(local), pointer_active: true, wheel: 1,
                ..Default::default()
            };
            filter.apply(&mut wheel, on_stage);
            assert_eq!(wheel.mouse_activity_at, Some(external));
            assert!(!wheel.pointer_active);
        }
    }
}
