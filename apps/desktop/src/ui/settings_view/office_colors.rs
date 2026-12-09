use super::{
    collapsible_drawer_header, setting_switch_row, settings_primary_button, sfont, sfont_w,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use crate::config::{OfficeColorPart, OfficeDeskColors, PawColor, Settings};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::office::desk::DeskColorPreview;
use crate::ui::theme::{paw_color_to_color32, wcag_contrast};
use eframe::egui::{self, Color32, Pos2, Sense, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant};

const KEYBOARD_PARTS: [OfficeColorPart; 4] = [
    OfficeColorPart::KeyboardCase,
    OfficeColorPart::MainKeys,
    OfficeColorPart::FunctionKeys,
    OfficeColorPart::PatternKeys,
];
const MOUSE_PARTS: [OfficeColorPart; 3] = [
    OfficeColorPart::MouseCase,
    OfficeColorPart::MouseButtons,
    OfficeColorPart::MouseWheel,
];

impl OfficeColorPart {
    fn labels(self, loc: AppLocale) -> (&'static str, &'static str) {
        if loc.is_english() {
            match self {
                Self::KeyboardCase => ("Case", "Keyboard Case"),
                Self::MainKeys => ("Keys", "Main Keys"),
                Self::FunctionKeys => ("Fn Keys", "Function Keys"),
                Self::PatternKeys => ("Accent", "Accent Keys"),
                Self::MouseCase => ("Body", "Mouse Body"),
                Self::MouseButtons => ("Buttons", "Mouse Buttons"),
                Self::MouseWheel => ("Wheel", "Scroll Wheel"),
            }
        } else {
            match self {
                Self::KeyboardCase => ("外壳", "键盘外壳"),
                Self::MainKeys => ("普通键", "普通键"),
                Self::FunctionKeys => ("功能键", "功能键"),
                Self::PatternKeys => ("花纹键", "花纹键"),
                Self::MouseCase => ("外壳", "鼠标外壳"),
                Self::MouseButtons => ("左右键", "鼠标左右键"),
                Self::MouseWheel => ("滚轮", "鼠标滚轮"),
            }
        }
    }
}

struct ColorDraft {
    part: OfficeColorPart,
    color: PawColor,
    text: String,
}

impl ColorDraft {
    fn new(part: OfficeColorPart, color: PawColor) -> Self {
        Self {
            part,
            color,
            text: color.to_hex(),
        }
    }

    fn update_from_text(&mut self) {
        if let Some(value) = PawColor::from_hex(&self.text) {
            self.color = value;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Example {
    Space,
    Mouse,
}

pub(super) fn is_color_query(query: &str) -> bool {
    let lower = query.to_lowercase();
    ["键盘", "鼠标", "键帽", "键鼠", "keyboard", "mouse", "keycap"]
        .iter()
        .any(|word| lower.contains(*word))
}

#[derive(Default)]
pub(super) struct OfficeColorsUi {
    pub(super) open: bool,
    draft: Option<ColorDraft>,
    undo: Option<OfficeDeskColors>,
    preview: DeskColorPreview,
    example: Option<(Example, Instant)>,
}

impl OfficeColorsUi {
    pub(super) fn close(&mut self) {
        self.open = false;
        self.draft = None;
        self.undo = None;
        self.example = None;
    }

    pub(super) fn close_unused_popup(&self, ctx: &egui::Context) {
        if self.draft.is_none() && ctx.memory(|memory| memory.is_popup_open(Self::popup_id())) {
            ctx.memory_mut(|memory| memory.close_popup());
        }
    }

    pub(super) fn cancel_picker(&mut self) {
        self.draft = None;
    }

    fn popup_id() -> egui::Id {
        egui::Id::new("pawkit_office_color_picker")
    }

    fn sample(&self, mut colors: OfficeDeskColors) -> OfficeDeskColors {
        if let Some(draft) = &self.draft {
            colors.set_color(draft.part, draft.color);
        }
        colors
    }

    fn commit(&mut self, colors: &mut OfficeDeskColors) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        let Some(color) = PawColor::from_hex(&draft.text) else {
            return false;
        };
        let changed = colors.set_color(draft.part, color);
        self.draft = None;
        if changed {
            self.undo = None;
        }
        changed
    }

    fn reset_or_undo(&mut self, colors: &mut OfficeDeskColors) -> bool {
        self.draft = None;
        if let Some(previous) = self.undo.take() {
            if *colors == OfficeDeskColors::default() {
                *colors = previous;
                return true;
            }
        }
        if *colors != OfficeDeskColors::default() {
            self.undo = Some(std::mem::take(colors));
            return true;
        }
        false
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
    ) -> bool {
        let loc = active_locale(ui.ctx());
        let mut changed = false;
        let original = OfficeDeskColors::default();
        let is_original = settings.office_desk_colors == original;
        collapsible_drawer_header(
            ui,
            l_loc(loc, "键盘和鼠标配色", "Keyboard & Mouse Colors"),
            if is_original {
                l_loc(loc, "原版", "Default")
            } else {
                l_loc(loc, "自定义", "Custom")
            },
            &mut self.open,
            pal,
        );
        if !self.open {
            self.close();
            return false;
        }
        if !is_original {
            self.undo = None;
        }

        let sample = self.sample(settings.office_desk_colors);
        let part = self.draft.as_ref().map(|draft| draft.part);
        let mut active_example = None;
        if let Some((example, start)) = self.example {
            let remaining = Duration::from_millis(220).saturating_sub(start.elapsed());
            if remaining.is_zero() {
                self.example = None;
            } else {
                active_example = Some(example);
                ui.ctx().request_repaint_after(remaining);
            }
        }
        self.preview.show(
            ui,
            settings,
            &sample,
            part,
            active_example == Some(Example::Space),
            active_example == Some(Example::Mouse),
        );
        ui.horizontal_wrapped(|ui| {
            for (label, example) in [
                (l_loc(loc, "试按空格", "Test Space"), Example::Space),
                (l_loc(loc, "试点鼠标", "Test Click"), Example::Mouse),
            ] {
                if themed_chip_button(ui, label, active_example == Some(example), pal).clicked() {
                    self.example = Some((example, Instant::now()));
                    ui.ctx().request_repaint();
                }
            }
            let reset_label = if self.undo.is_some() {
                l_loc(loc, "撤销恢复", "Undo Reset")
            } else {
                l_loc(loc, "恢复原版配色", "Reset Colors")
            };
            let response = ui
                .add_enabled_ui(!is_original || self.undo.is_some(), |ui| {
                    themed_chip_button(ui, reset_label, false, pal)
                })
                .inner;
            if response.clicked() {
                changed |= self.reset_or_undo(&mut settings.office_desk_colors);
            }
        });

        let mut anchor = None;
        self.swatches(
            ui,
            pal,
            l_loc(loc, "键盘", "Keyboard"),
            &KEYBOARD_PARTS,
            &settings.office_desk_colors,
            &mut anchor,
        );
        let mut linked = settings.office_desk_colors.mouse_linked;
        if setting_switch_row(
            ui,
            "office_mouse_linked",
            l_loc(loc, "鼠标跟随键盘配色", "Sync mouse with keyboard"),
            "",
            &mut linked,
            pal,
        ) {
            settings.office_desk_colors.set_linked(linked);
            self.draft = None;
            self.undo = None;
            changed = true;
        }
        if !linked {
            self.swatches(
                ui,
                pal,
                l_loc(loc, "鼠标", "Mouse"),
                &MOUSE_PARTS,
                &settings.office_desk_colors,
                &mut anchor,
            );
        }
        if let Some(anchor) = anchor {
            changed |= self.edit_popup(ui, pal, &anchor, &mut settings.office_desk_colors);
        } else {
            self.cancel_picker();
        }
        if changed {
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        changed
    }

    fn swatches(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        group: &str,
        parts: &[OfficeColorPart],
        colors: &OfficeDeskColors,
        anchor: &mut Option<egui::Response>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            ui.label(
                egui::RichText::new(group)
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.text),
            );
            for &part in parts {
                let selected = self.draft.as_ref().is_some_and(|draft| draft.part == part);
                let color = self
                    .draft
                    .as_ref()
                    .filter(|d| d.part == part)
                    .map_or_else(|| colors.color(part), |d| d.color);
                let response = ui
                    .push_id(part, |ui| swatch(ui, pal, part, color, selected))
                    .inner;
                if response.clicked() {
                    if selected {
                        self.draft = None;
                    } else {
                        self.draft = Some(ColorDraft::new(part, colors.color(part)));
                        ui.memory_mut(|m| m.open_popup(Self::popup_id()));
                    }
                    ui.ctx().request_repaint();
                }
                if self.draft.as_ref().is_some_and(|draft| draft.part == part) {
                    *anchor = Some(response);
                }
            }
        });
    }

    fn edit_popup(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        anchor: &egui::Response,
        colors: &mut OfficeDeskColors,
    ) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        let loc = active_locale(ui.ctx());
        let id = Self::popup_id();
        let screen = ui.ctx().screen_rect();
        let below = screen.bottom() - anchor.rect.bottom();
        let above = anchor.rect.top() - screen.top();
        let side = if below < 310.0 && above > below {
            egui::AboveOrBelow::Above
        } else {
            egui::AboveOrBelow::Below
        };
        let opened = anchor.clicked();
        let settings_style = ui.style().clone();
        let mut finish = false;
        let mut cancel = false;
        egui::popup_above_or_below_widget(
            ui,
            id,
            anchor,
            side,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_style(settings_style);
                ui.set_width((screen.width() - 32.0).clamp(160.0, 224.0));
                ui.spacing_mut().slider_width = ui.available_width();
                ui.label(
                    egui::RichText::new(draft.part.labels(loc).1)
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .color(pal.text),
                );
                let mut color = Color32::from_rgb(draft.color.r, draft.color.g, draft.color.b);
                let previous = color;
                if egui::color_picker::color_picker_color32(
                    ui,
                    &mut color,
                    egui::color_picker::Alpha::Opaque,
                ) && color != previous
                {
                    draft.color = PawColor::new(color.r(), color.g(), color.b());
                    draft.text = draft.color.to_hex();
                    ui.ctx().request_repaint();
                }
                let hex = ui
                    .horizontal(|ui| {
                        let label = ui.label(l_loc(loc, "色号", "Hex"));
                        let mut hex = egui::TextEdit::singleline(&mut draft.text)
                            .id_salt(("office_color_hex", draft.part))
                            .return_key(None)
                            .desired_width(98.0)
                            .show(ui);
                        if opened {
                            use egui::text::{CCursor, CCursorRange};
                            hex.response.request_focus();
                            hex.state.clear_undoer();
                            hex.state.cursor.set_char_range(Some(CCursorRange::two(
                                CCursor::new(0),
                                CCursor::new(draft.text.chars().count()),
                            )));
                            hex.state.store(ui.ctx(), hex.response.id);
                        }
                        hex.response.labelled_by(label.id)
                    })
                    .inner;
                if hex.changed() {
                    draft.update_from_text();
                    ui.ctx().request_repaint();
                }
                let valid = PawColor::from_hex(&draft.text).is_some();
                if !valid {
                    ui.label(
                        egui::RichText::new(l_loc(
                            loc,
                            "请输入 6 位色号，例如 #88A68B",
                            "Enter a 6-digit hex, e.g. #88A68B",
                        ))
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.coral),
                    );
                }
                if !opened
                    && hex.has_focus()
                    && !ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing)
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                {
                    finish = valid;
                }
                ui.horizontal(|ui| {
                    finish |= ui
                        .add_enabled_ui(valid, |ui| {
                            settings_primary_button(ui, l_loc(loc, "完成", "Done"), None, pal)
                        })
                        .inner
                        .clicked();
                    cancel = themed_chip_button(ui, l_loc(loc, "取消", "Cancel"), false, pal).clicked();
                });
            },
        );
        if finish {
            let changed = self.commit(colors);
            ui.memory_mut(|m| m.close_popup());
            anchor.request_focus();
            ui.ctx().request_repaint();
            changed
        } else {
            if cancel || !ui.memory(|m| m.is_popup_open(id)) {
                self.draft = None;
                if cancel || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    anchor.request_focus();
                }
                ui.ctx().request_repaint();
            }
            false
        }
    }
}

fn swatch(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    part: OfficeColorPart,
    color: PawColor,
    selected: bool,
) -> egui::Response {
    let loc = active_locale(ui.ctx());
    let (label, name) = part.labels(loc);
    let text = ui
        .painter()
        .layout_no_wrap(label.into(), sfont(TypeRole::Callout), pal.text);
    let size = Vec2::new(text.size().x + 34.0, 29.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            format!("{name} {}", color.to_hex()),
        )
    });
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            pal.selected_pill
        } else if response.hovered() {
            pal.control_hover
        } else {
            pal.input_bg
        };
        let edge = if selected || response.has_focus() {
            pal.caramel
        } else {
            pal.input_border
        };
        ui.painter().rect(
            rect,
            8.0,
            fill,
            Stroke::new(
                if selected || response.has_focus() {
                    1.4_f32
                } else {
                    0.8_f32
                },
                edge,
            ),
            StrokeKind::Inside,
        );
        let center = Pos2::new(rect.left() + 13.0, rect.center().y);
        let sample = paw_color_to_color32(color);
        ui.painter()
            .circle(center, 6.8, sample, Stroke::new(0.8_f32, pal.input_border));
        if selected {
            let ink =
                if wcag_contrast(Color32::BLACK, sample) >= wcag_contrast(Color32::WHITE, sample) {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                };
            ui.painter().add(egui::Shape::line(
                vec![
                    center + Vec2::new(-3.2, 0.0),
                    center + Vec2::new(-0.8, 2.2),
                    center + Vec2::new(3.4, -2.4),
                ],
                Stroke::new(1.4_f32, ink),
            ));
        }
        let pos = Pos2::new(rect.left() + 24.0, rect.center().y - text.size().y / 2.0);
        ui.painter().galley(pos, text, pal.text);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_color_picker_paste_escape_and_enter_use_the_settings_theme() {
        use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect, Shape};
        let part = OfficeColorPart::PatternKeys;
        for pal in [
            SettingsPalette::cream_light(),
            SettingsPalette::mocha_dark(),
        ] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            ctx.set_visuals(if pal.dark {
                egui::Visuals::light()
            } else {
                egui::Visuals::dark()
            });
            let mut editor = OfficeColorsUi::default();
            let mut colors = OfficeDeskColors::default();
            let render = |editor: &mut OfficeColorsUi, colors: &mut OfficeDeskColors, events| {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820.0, 560.0))),
                    events,
                    ..Default::default()
                };
                ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.set_style(crate::ui::theme::settings_scoped_style(ui.style(), &pal));
                        let mut anchor = None;
                        editor.swatches(ui, &pal, "键盘", &[part], colors, &mut anchor);
                        if let Some(anchor) = anchor {
                            editor.edit_popup(ui, &pal, &anchor, colors);
                        }
                    });
                    editor.close_unused_popup(ctx);
                })
            };
            let click = |editor: &mut OfficeColorsUi, colors: &mut OfficeDeskColors, pos: Pos2| {
                for pressed in [true, false] {
                    render(
                        editor,
                        colors,
                        vec![
                            Event::PointerMoved(pos),
                            Event::PointerButton {
                                pos,
                                button: PointerButton::Primary,
                                pressed,
                                modifiers: Modifiers::NONE,
                            },
                        ],
                    );
                }
            };
            let first = render(&mut editor, &mut colors, Vec::new());
            let swatch_pos = first
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Text(t) if t.galley.text() == "花纹键" => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            for close_with in [None, Some(Key::Escape), Some(Key::Enter)] {
                click(&mut editor, &mut colors, swatch_pos);
                for _ in 0..8 {
                    render(&mut editor, &mut colors, Vec::new());
                }
                let popup = render(
                    &mut editor,
                    &mut colors,
                    vec![Event::Paste("#88A68B".into())],
                );
                assert_eq!(editor.draft.as_ref().unwrap().text, "#88A68B");
                assert_eq!(colors, OfficeDeskColors::default());
                assert!(
                    popup.shapes.iter().any(|item| matches!(&item.shape, Shape::Text(t)
                        if t.galley.text() == "色号" && t.fallback_color == pal.text)),
                    "pal.dark={} pal.text={:?} text_shapes={:?}",
                    pal.dark,
                    pal.text,
                    popup
                        .shapes
                        .iter()
                        .filter_map(|item| match &item.shape {
                            Shape::Text(t) => Some((t.galley.text().to_owned(), t.fallback_color)),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                );
                if let Some(key) = close_with {
                    for pressed in [true, false] {
                        render(
                            &mut editor,
                            &mut colors,
                            vec![Event::Key {
                                key,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: Modifiers::NONE,
                            }],
                        );
                    }
                } else {
                    click(&mut editor, &mut colors, Pos2::new(740.0, 495.0));
                }
                assert!(editor.draft.is_none());
                assert!(!ctx.memory(|m| m.is_popup_open(OfficeColorsUi::popup_id())));
                if close_with == Some(Key::Enter) {
                    assert_eq!(colors.color(part), PawColor::new(136, 166, 139));
                } else {
                    assert_eq!(colors, OfficeDeskColors::default());
                }
            }
        }
    }

    #[test]
    fn office_color_invalid_draft_keeps_last_preview_and_only_commits_the_edited_part() {
        let mut ui = OfficeColorsUi::default();
        let mut saved = OfficeDeskColors::default();
        let part = OfficeColorPart::PatternKeys;
        ui.draft = Some(ColorDraft::new(part, saved.color(part)));
        let draft = ui.draft.as_mut().unwrap();
        draft.text = "88A68B".into();
        draft.update_from_text();
        let green = PawColor::new(136, 166, 139);
        for invalid in ["#12", "#GG8888", "#+12233"] {
            draft.text = invalid.into();
            draft.update_from_text();
            assert_eq!(draft.color, green);
        }
        assert_eq!(ui.sample(saved).color(part), green);
        assert_ne!(saved.color(part), green);
        assert!(!ui.commit(&mut saved));
        assert!(ui.draft.is_some());
        saved.set_color(OfficeColorPart::MainKeys, PawColor::new(1, 2, 3));
        ui.draft.as_mut().unwrap().text = "#88A68B".into();
        assert!(ui.commit(&mut saved));
        assert_eq!(saved.color(part), green);
        assert_eq!(saved.keyboard.main_keys, PawColor::new(1, 2, 3));
        assert!(ui.draft.is_none());
    }

    #[test]
    fn office_color_cancel_reset_and_undo_include_independent_mouse_memory() {
        let mut saved = OfficeDeskColors::default();
        saved.set_linked(false);
        saved.set_color(OfficeColorPart::MouseCase, PawColor::new(53, 56, 61));
        saved.set_linked(true);
        let original_choice = saved;
        let mut ui = OfficeColorsUi {
            draft: Some(ColorDraft::new(
                OfficeColorPart::MainKeys,
                PawColor::new(1, 1, 1),
            )),
            ..Default::default()
        };
        assert_ne!(ui.sample(saved), saved);
        ui.close();
        assert_eq!(ui.sample(saved), saved);
        assert!(ui.reset_or_undo(&mut saved));
        assert_eq!(saved, OfficeDeskColors::default());
        assert!(ui.reset_or_undo(&mut saved));
        assert_eq!(saved, original_choice);
    }
}
