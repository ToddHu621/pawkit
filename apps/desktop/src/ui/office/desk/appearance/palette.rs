use super::super::{rgb, KeyColor};
use crate::config::{OfficeDeskColors, PawColor};
use eframe::egui::{Color32, Rgba};

#[derive(Clone, Copy)]
struct Tint {
    base: PawColor,
    value: PawColor,
}

impl Tint {
    fn new(value: PawColor, base: PawColor) -> Self {
        Self { base, value }
    }

    fn face(self) -> Color32 {
        rgb(self.value.r, self.value.g, self.value.b)
    }

    fn detail(self, r: u8, g: u8, b: u8) -> Color32 {
        let color = self.value.shifted_from(self.base, PawColor::new(r, g, b));
        rgb(color.r, color.g, color.b)
    }

    // Near black or white an offset can clip all the way back to the face.
    fn relief(self, r: u8, g: u8, b: u8) -> Color32 {
        self.visible(self.detail(r, g, b), self.face(), 1.26)
    }

    fn visible(self, candidate: Color32, surface: Color32, minimum: f32) -> Color32 {
        if self.value == self.base {
            candidate
        } else {
            legible(candidate, surface, minimum)
        }
    }
}

fn luminance(color: Color32) -> f32 {
    let rgb = Rgba::from(color);
    0.2126 * rgb.r() + 0.7152 * rgb.g() + 0.0722 * rgb.b()
}

pub(super) fn contrast(a: Color32, b: Color32) -> f32 {
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn legible(candidate: Color32, surface: Color32, minimum: f32) -> Color32 {
    if contrast(candidate, surface) >= minimum {
        return candidate;
    }
    let end = if contrast(Color32::WHITE, surface) > contrast(Color32::BLACK, surface) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    for weight in [0.04, 0.08, 0.14, 0.24, 0.40, 0.60, 0.80] {
        let tuned = candidate.lerp_to_gamma(end, weight);
        if contrast(tuned, surface) >= minimum {
            return tuned;
        }
    }
    end
}

pub(super) struct CapColors {
    pub faces: [Color32; 3],
    pub inks: [Color32; 3],
    pub edge: Color32,
    pub pressed_rim: Color32,
    pub focus: Color32,
}

impl CapColors {
    fn new(tint: Tint, edge: (u8, u8, u8), ink: (u8, u8, u8), accent: Color32) -> Self {
        let face = tint.face();
        let primed = face.lerp_to_gamma(accent.lerp_to_gamma(Color32::WHITE, 0.42), 0.24);
        let primed = tint.visible(primed, face, 1.10);
        let pressed = tint.visible(face.lerp_to_gamma(accent, 0.78), face, 1.35);
        let ink = rgb(ink.0, ink.1, ink.2);
        Self {
            faces: [face, primed, pressed],
            inks: [
                tint.visible(ink, face, 4.5),
                legible(ink, primed, 4.5),
                tint.visible(rgb(25, 30, 42), pressed, 4.5),
            ],
            edge: tint.relief(edge.0, edge.1, edge.2),
            pressed_rim: tint.visible(accent, pressed, 1.6),
            focus: legible(accent, face, 2.7),
        }
    }
}

pub(super) struct CaseColors {
    pub face: Color32,
    pub rim: Color32,
    pub hover: Color32,
    pub left: Color32,
    pub right: Color32,
    pub front: Color32,
    pub front_line: Color32,
    pub tray: Color32,
    pub highlight: Color32,
    pub strips: [Color32; 2],
    pub lamp: Color32,
    pub focus: Color32,
}

pub(super) struct MouseColors {
    pub pad_edge: Color32,
    pub pad: Color32,
    pub underside: Color32,
    pub body: Color32,
    pub buttons: [Color32; 2],
    pub button_outline: Option<Color32>,
    pub wheel_slot: Color32,
    pub wheel: [Color32; 2],
    pub spot: Color32,
    pub focus: [Color32; 3],
}

pub(super) struct DeskPalette {
    pub case: CaseColors,
    caps: [CapColors; 3],
    pub pattern_lines: [[Color32; 2]; 3],
    pub mouse: MouseColors,
}

impl DeskPalette {
    pub fn new(colors: &OfficeDeskColors, tabby: bool) -> Self {
        let defaults = OfficeDeskColors::default();
        let base = defaults.keyboard;
        let keys = colors.keyboard;
        let original_mouse = defaults.effective_mouse();
        let mouse = colors.effective_mouse();
        let case = Tint::new(keys.case, base.case);
        let regular = Tint::new(keys.main_keys, base.main_keys);
        let function = Tint::new(keys.function_keys, base.function_keys);
        let pattern = Tint::new(keys.pattern_keys, base.pattern_keys);
        let body = Tint::new(mouse.case, original_mouse.case);
        let buttons = Tint::new(mouse.buttons, original_mouse.buttons);
        let wheel = Tint::new(mouse.wheel, original_mouse.wheel);
        let accent = if tabby {
            rgb(231, 167, 108)
        } else {
            rgb(144, 184, 229)
        };
        let caps = [
            CapColors::new(regular, (187, 178, 174), (65, 57, 77), accent),
            CapColors::new(function, (48, 36, 64), (245, 230, 251), accent),
            CapColors::new(pattern, (164, 145, 185), (69, 46, 93), accent),
        ];
        let pattern_lines = caps[KeyColor::Pattern as usize].faces.map(|face| {
            [pattern.detail(167, 135, 193), pattern.detail(133, 102, 175)]
                .map(|ink| pattern.visible(ink, face, 1.8))
        });
        Self {
            case: CaseColors {
                face: case.face(),
                rim: case.relief(180, 169, 174),
                hover: case.relief(163, 141, 191),
                left: case.relief(135, 120, 131),
                right: case.relief(143, 127, 139),
                front: case.relief(133, 118, 137),
                front_line: case.detail(188, 174, 189),
                tray: case.relief(123, 109, 148),
                highlight: case.detail(255, 248, 235),
                strips: [pattern.detail(164, 169, 223), pattern.detail(195, 159, 218)],
                lamp: case.detail(244, 237, 223),
                focus: legible(accent, case.face(), 2.7),
            },
            caps,
            pattern_lines,
            mouse: MouseColors {
                pad_edge: body.relief(174, 163, 172),
                pad: body.relief(204, 193, 201),
                underside: body.relief(132, 114, 135),
                body: body.face(),
                buttons: [
                    buttons.face(),
                    buttons.visible(buttons.face().lerp_to_gamma(accent, 0.8), buttons.face(), 1.5),
                ],
                button_outline: (contrast(buttons.face(), body.face()) < 1.4)
                    .then(|| legible(buttons.face(), body.face(), 1.6)),
                wheel_slot: wheel.relief(58, 51, 68),
                wheel: [wheel.face(), wheel.visible(accent, wheel.face(), 1.5)],
                spot: body.relief(150, 121, 175),
                focus: [body, buttons, wheel].map(|tint| legible(accent, tint.face(), 2.7)),
            },
        }
    }

    pub fn cap(&self, color: KeyColor) -> &CapColors {
        &self.caps[color as usize]
    }
}
