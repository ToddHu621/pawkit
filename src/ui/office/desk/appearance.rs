use super::{
    is_tabby, rgb, DeskLayout, Key, KeyColor, MousePose, BOARD_H, BOARD_W, CASE_DEPTH, DESK_W,
    INSET, KEYBOARD_H, KEYS, MOUSE_SIDE_WIDTH, PRESSED_CAP_LIFT, RAISED_CAP_LIFT, UNIT_X,
};
use crate::config::{OfficeColorPart, OfficeDeskColors, Settings};
use crate::shell::office_input::OfficeFrame;
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

mod palette;
use palette::{DeskPalette, MouseColors};

#[cfg(test)]
mod tests;

const KEY_LIFTS: [f32; 2] = [RAISED_CAP_LIFT, PRESSED_CAP_LIFT];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyState {
    Rest,
    Primed,
    Pressed,
}

pub(super) struct DeskFeedback {
    pub contacts: [Option<u8>; 2],
    pub approaching: [Option<u8>; 2],
    pub hovered: bool,
    pub highlight: Option<OfficeColorPart>,
}

impl DeskFeedback {
    fn key_state(&self, input: &OfficeFrame, code: u8) -> KeyState {
        if input.private_input || code == 0 {
            KeyState::Rest
        } else if self.contacts.contains(&Some(code)) {
            KeyState::Pressed
        } else if self.approaching.contains(&Some(code))
            || input.keys.iter().any(|press| press.code == code)
        {
            KeyState::Primed
        } else {
            KeyState::Rest
        }
    }
}

#[derive(Default)]
pub(super) struct DevicePaint {
    palette: Option<(OfficeDeskColors, bool, DeskPalette)>,
    keyboard: Option<KeyboardPaint>,
}

impl DevicePaint {
    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        layout: DeskLayout,
        colors: &OfficeDeskColors,
        tabby: bool,
        input: &OfficeFrame,
        feedback: DeskFeedback,
    ) {
        self.paint_ex(painter, layout, colors, tabby, input, feedback, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_ex(
        &mut self,
        painter: &Painter,
        layout: DeskLayout,
        colors: &OfficeDeskColors,
        tabby: bool,
        input: &OfficeFrame,
        feedback: DeskFeedback,
        with_legends: bool,
    ) {
        if self
            .palette
            .as_ref()
            .is_some_and(|(old, role, _)| old != colors || *role != tabby)
        {
            self.palette = None;
        }
        let (_, _, palette) = self
            .palette
            .get_or_insert_with(|| (*colors, tabby, DeskPalette::new(colors, tabby)));
        if self
            .keyboard
            .as_ref()
            .is_some_and(|cache| !cache.matches(painter, layout, with_legends))
        {
            self.keyboard = None;
        }
        let keyboard = self
            .keyboard
            .get_or_insert_with(|| KeyboardPaint::new(painter, layout, with_legends));
        paint_keyboard(painter, layout, keyboard, palette, input, &feedback);
        paint_mouse(painter, layout, input, &palette.mouse, feedback.highlight);
    }
}

#[derive(Default)]
pub(crate) struct DeskColorPreview {
    devices: DevicePaint,
}

impl DeskColorPreview {
    /// 返回办公桌整体尺寸 `(desk_w, keyboard_h, desk_scale)`，用于设置概览按真实比例排版。
    pub(crate) fn overview_metrics() -> (f32, f32, f32) {
        (DESK_W, KEYBOARD_H, super::DESK_SCALE)
    }

    /// 构造贴齐右下角 `(desk_right, desk_bottom)` 的微缩办公桌布局，返回 `(layout, pet_center_x, cat_scale)`。
    pub(crate) fn overview_layout(
        desk_right: f32,
        desk_bottom: f32,
        scale: f32,
    ) -> (DeskLayout, f32, f32) {
        let kb_left = desk_right - BOARD_W * scale;
        let kb_top = desk_bottom - KEYBOARD_H * scale;
        let layout = DeskLayout::from_origin(Pos2::new(kb_left, kb_top), scale, [0.0; 2]);
        let pet_center_x = layout.project(super::PET_CENTER_X, 0.0).x;
        let cat_scale = layout.cat_scale();
        (layout, pet_center_x, cat_scale)
    }

    /// 在设置概览预览中绘制与桌面实机完全一致的透视机械键盘 + 左侧鼠标与鼠标垫（跳过微型键帽字标，防止滑条缩放时膨胀字体图集）。
    pub(crate) fn paint_overview_devices(
        &mut self,
        painter: &Painter,
        layout: DeskLayout,
        settings: &Settings,
    ) {
        let input = OfficeFrame::default();
        let feedback = DeskFeedback {
            contacts: [None; 2],
            approaching: [None; 2],
            hovered: false,
            highlight: None,
        };
        self.devices.paint_ex(
            painter,
            layout,
            &settings.office_desk_colors,
            is_tabby(settings),
            &input,
            feedback,
            false,
        );
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        settings: &Settings,
        colors: &OfficeDeskColors,
        highlight: Option<OfficeColorPart>,
        space_down: bool,
        mouse_down: bool,
    ) {
        let width = ui.available_width();
        let scale = ((width - 12.0) / DESK_W).clamp(0.01, 1.45);
        let height = (scale * KEYBOARD_H + 14.0).ceil();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        // This preview contains only the two devices, so fit their combined bounds without
        // reserving the extra headroom needed when the pet is sitting behind the board.
        let origin =
            rect.center() + Vec2::new(MOUSE_SIDE_WIDTH - DESK_W * 0.5, -KEYBOARD_H * 0.5) * scale;
        let layout = DeskLayout::from_origin(origin, scale, [0.0; 2]);
        let input = OfficeFrame {
            mouse_buttons: [mouse_down, false, false],
            ..Default::default()
        };
        let feedback = DeskFeedback {
            contacts: [space_down.then_some(0x20), None],
            approaching: [None; 2],
            hovered: false,
            highlight,
        };
        self.devices.paint(
            &ui.painter_at(rect),
            layout,
            colors,
            is_tabby(settings),
            &input,
            feedback,
        );
    }
}

struct KeyPaint {
    cap: Rect,
    footprint: [Pos2; 4],
    top: [[Pos2; 4]; 2],
    legend: [Option<egui::epaint::TextShape>; 2],
}

struct KeyboardPaint {
    origin: Pos2,
    scale: f32,
    pixels_per_point: f32,
    with_legends: bool,
    keys: Vec<KeyPaint>,
}

impl KeyboardPaint {
    fn matches(&self, painter: &Painter, layout: DeskLayout, with_legends: bool) -> bool {
        self.origin == layout.keyboard.min
            && self.scale == layout.scale
            && self.pixels_per_point == painter.ctx().pixels_per_point()
            && self.with_legends == with_legends
    }

    fn new(painter: &Painter, layout: DeskLayout, with_legends: bool) -> Self {
        Self {
            origin: layout.keyboard.min,
            scale: layout.scale,
            pixels_per_point: painter.ctx().pixels_per_point(),
            with_legends,
            keys: KEYS
                .iter()
                .map(|&key| KeyPaint::new(painter, layout, key, with_legends))
                .collect(),
        }
    }
}

impl KeyPaint {
    fn new(painter: &Painter, layout: DeskLayout, key: Key, with_legends: bool) -> Self {
        let cap = layout.cap(key);
        let shrunk = cap.shrink2(Vec2::new(0.34, 0.14));
        let projected_center = layout.project(cap.center().x, cap.center().y);
        let legend = if !with_legends || key.label.is_empty() {
            [None, None]
        } else {
            let small = if key.w < 1.0 || key.label.len() >= 5 {
                4.6
            } else {
                5.9
            };
            let font = egui::FontId::new(
                small * layout.scale,
                crate::ui::theme::family_for_weight(crate::ui::theme::Weight::Medium),
            );
            // Glyph runs are geometry; the resolved ink is supplied every time the key is drawn.
            let glyphs = painter.layout_no_wrap(key.label.into(), font, Color32::WHITE);
            KEY_LIFTS.map(|lift| {
                let origin = projected_center - Vec2::new(0.0, lift * layout.scale)
                    + glyphs.mesh_bounds.center().to_vec2();
                Some(
                    egui::epaint::TextShape::new(origin, glyphs.clone(), Color32::WHITE)
                        .with_angle(std::f32::consts::PI),
                )
            })
        };
        Self {
            cap,
            footprint: layout.quad(cap, 0.0),
            top: KEY_LIFTS.map(|lift| layout.quad(shrunk, lift)),
            legend,
        }
    }
}

fn projected(painter: &Painter, quad: [Pos2; 4], fill: Color32, stroke: Stroke) {
    painter.add(Shape::convex_polygon(quad.to_vec(), fill, stroke));
}

fn paint_keyboard(
    painter: &Painter,
    layout: DeskLayout,
    keyboard: &KeyboardPaint,
    palette: &DeskPalette,
    input: &OfficeFrame,
    feedback: &DeskFeedback,
) {
    let scale = layout.scale;
    let case = &palette.case;
    let rim = if feedback.highlight == Some(OfficeColorPart::KeyboardCase) {
        case.focus
    } else if feedback.hovered {
        case.hover
    } else {
        case.rim
    };
    let shell = Rect::from_min_size(Pos2::ZERO, Vec2::new(BOARD_W, BOARD_H));
    let [tl, tr, br, bl] = layout.quad(shell, 0.0);
    let depth = Vec2::new(0.0, CASE_DEPTH * scale);
    projected(
        painter,
        [tl, bl, bl + depth, tl + depth],
        case.left,
        Stroke::NONE,
    );
    projected(
        painter,
        [tr, tr + depth, br + depth, br],
        case.right,
        Stroke::NONE,
    );
    projected(
        painter,
        [bl, br, br + depth, bl + depth],
        case.front,
        Stroke::NONE,
    );
    painter.line_segment(
        [bl + depth * 0.30, br + depth * 0.30],
        Stroke::new(0.75 * scale, case.front_line),
    );
    projected(
        painter,
        [tl, tr, br, bl],
        case.face,
        Stroke::new(0.95 * scale, rim),
    );
    let tray = layout.quad(shell.shrink2(Vec2::new(2.4, 2.7)), 0.0);
    projected(painter, tray, case.tray, Stroke::NONE);
    painter.line_segment(
        [
            layout.project(5.0, 0.69),
            layout.project(BOARD_W - 5.0, 0.69),
        ],
        Stroke::new(0.8 * scale, case.highlight),
    );
    for ((from, to), color) in [(0.26, 0.52), (0.64, 0.83)].into_iter().zip(case.strips) {
        painter.line_segment(
            [
                layout.project(BOARD_W * (1.0 - to), BOARD_H - 2.77),
                layout.project(BOARD_W * (1.0 - from), BOARD_H - 2.77),
            ],
            Stroke::new(1.1 * scale, color),
        );
    }
    for (&key, cached) in KEYS.iter().zip(&keyboard.keys) {
        let part = match key.color {
            KeyColor::Ivory => OfficeColorPart::MainKeys,
            KeyColor::Plum => OfficeColorPart::FunctionKeys,
            KeyColor::Pattern => OfficeColorPart::PatternKeys,
        };
        paint_key(
            painter,
            layout,
            key,
            cached,
            palette,
            feedback.key_state(input, key.code),
            feedback.highlight == Some(part),
        );
    }
    let led_x = BOARD_W - (15.37 * UNIT_X + INSET);
    painter.circle_filled(
        layout.project(led_x, BOARD_H - 20.0),
        0.83 * scale,
        case.lamp,
    );
    if input.private_input {
        painter.circle_filled(
            layout.project(led_x, BOARD_H - 23.7),
            0.9 * scale,
            rgb(236, 171, 102),
        );
    }
}

fn paint_key(
    painter: &Painter,
    layout: DeskLayout,
    key: Key,
    cached: &KeyPaint,
    palette: &DeskPalette,
    state: KeyState,
    highlighted: bool,
) {
    let colors = palette.cap(key.color);
    let depth = usize::from(state == KeyState::Pressed);
    let footprint = cached.footprint;
    let top = cached.top[depth];
    projected(painter, footprint, colors.edge, Stroke::NONE);
    projected(
        painter,
        [top[3], top[2], footprint[2], footprint[3]],
        colors.edge,
        Stroke::NONE,
    );
    let rim = if state == KeyState::Pressed {
        Stroke::new(0.65 * layout.scale, colors.pressed_rim)
    } else if highlighted {
        Stroke::new(0.95 * layout.scale, colors.focus)
    } else {
        Stroke::NONE
    };
    projected(painter, top, colors.faces[state as usize], rim);
    if matches!(key.color, KeyColor::Pattern) {
        let line = palette.pattern_lines[state as usize][usize::from(key.code == 0x1b)];
        paint_pattern(
            painter,
            layout,
            cached.cap,
            key.code,
            KEY_LIFTS[depth],
            line,
        );
    }
    if let Some(legend) = &cached.legend[depth] {
        painter.add(
            legend
                .clone()
                .with_override_text_color(colors.inks[state as usize]),
        );
    }
}

fn paint_pattern(
    painter: &Painter,
    layout: DeskLayout,
    cap: Rect,
    code: u8,
    lift: f32,
    ink: Color32,
) {
    let local = |u, v| {
        layout.project(
            cap.right() - u * cap.width(),
            cap.bottom() - v * cap.height(),
        ) - Vec2::new(0.0, lift * layout.scale)
    };
    for offset in [0.0, 0.21] {
        let points = (0..=18)
            .map(|i| {
                let u = 0.07 + 0.86 * i as f32 / 18.0;
                local(u, 0.59 + offset + (u * 8.2 + offset * 4.0).sin() * 0.12)
            })
            .collect::<Vec<_>>();
        painter.add(Shape::line(points, Stroke::new(0.55 * layout.scale, ink)));
    }
    if code == 0x20 {
        for (u, v) in [
            (0.12, 0.34),
            (0.18, 0.48),
            (0.75, 0.37),
            (0.82, 0.53),
            (0.88, 0.40),
        ] {
            painter.circle_filled(local(u, v), 0.75 * layout.scale, ink);
        }
    }
}

fn paint_mouse(
    painter: &Painter,
    layout: DeskLayout,
    input: &OfficeFrame,
    colors: &MouseColors,
    highlight: Option<OfficeColorPart>,
) {
    let scale = layout.scale;
    let pad = layout.mouse;
    painter.rect_filled(pad, 3.8 * scale, colors.pad_edge);
    let pad_face = pad
        .shrink2(Vec2::new(0.85, 0.85) * scale)
        .translate(Vec2::new(0.0, -0.65 * scale));
    painter.rect_filled(pad_face, 3.3 * scale, colors.pad);
    let mouse = MousePose::new(layout, input);
    painter.rect_filled(
        mouse.body.translate(Vec2::new(0.0, 1.8 * scale)),
        9.0 * scale,
        colors.underside,
    );
    painter.rect_filled(mouse.body, 9.0 * scale, colors.body);
    let outline = |rect, radius: f32, color| {
        painter.rect_stroke(
            rect,
            radius * scale,
            Stroke::new(1.15 * scale, color),
            egui::StrokeKind::Inside,
        );
    };
    if highlight == Some(OfficeColorPart::MouseCase) {
        outline(mouse.body, 9.0, colors.focus[0]);
    }
    for (index, down) in input.mouse_buttons[..2].iter().copied().enumerate() {
        let button = mouse.button(index, down);
        painter.rect_filled(button, 4.0 * scale, colors.buttons[usize::from(down)]);
        if highlight == Some(OfficeColorPart::MouseButtons) {
            outline(button, 4.0, colors.focus[1]);
        } else if let Some(ink) = colors.button_outline {
            painter.rect_stroke(
                button,
                4.0 * scale,
                Stroke::new(0.65 * scale, ink),
                egui::StrokeKind::Inside,
            );
        }
    }
    let wheel_slot = mouse.part(9.4, 3.1, 3.2, 7.0);
    painter.rect_filled(wheel_slot, 1.5 * scale, colors.wheel_slot);
    let turning = input.mouse_buttons[2] || input.wheel != 0;
    painter.rect_filled(
        mouse.wheel(input.wheel),
        1.05 * scale,
        colors.wheel[usize::from(turning)],
    );
    if highlight == Some(OfficeColorPart::MouseWheel) {
        outline(wheel_slot.expand(0.8 * scale), 1.6, colors.focus[2]);
    }
    painter.circle_filled(
        mouse.part(9.5, 22.2, 3.0, 3.0).center(),
        1.2 * scale,
        colors.spot,
    );
}
