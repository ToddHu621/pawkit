use super::bow::OfficeBow;
use super::gaze::{paint_portrait, OfficeGaze};
use crate::config::{Activity, PetDisplayMode, Settings};
use crate::pet::behavior::{Phase, StageEvaluator};
use crate::pet::jb6_book::{CroppedProp, FRAME_SIZE, Jb6Atlas};
use crate::pet::touch_deform::AlphaMask128;
use crate::shell::native_stage::WORLD_GROUND_Y;
use crate::shell::office_input::{OfficeFrame, NUM_ENTER};
use eframe::egui::{
    self, Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Vec2,
};
use std::sync::Arc;
use std::time::Instant;

mod appearance;
mod forepaws;
mod kinematics;
#[cfg(test)]
mod tests;

pub(crate) use appearance::DeskColorPreview;
use appearance::{DeskFeedback, DevicePaint};
use forepaws::{
    compress_toes, front_paw_textures, jinbao_paw_bands, paint_front_paw, paw_bands, paw_bounds,
    paws_contain, Forepaw,
};
use kinematics::{turn_device_rect, MousePose, PawMotion, Strike};

const UNIT_X: f32 = 12.8;
const UNIT_Y: f32 = 10.2;
const INSET: f32 = 4.0;
const BOARD_W: f32 = 19.55 * UNIT_X + 2.0 * INSET;
const PET_CENTER_X: f32 = BOARD_W * 0.46;
const DESK_SCALE: f32 = 0.72;
const BOARD_H: f32 = 6.0 * UNIT_Y + 2.0 * INSET;
const BOARD_DEPTH_SCALE: f32 = 0.84;
const MOUSE_W: f32 = 32.0;
const MOUSE_H: f32 = 44.0;
const MOUSE_GAP: f32 = 5.0;
// Paw indices follow the screen. The cat's right forepaw appears on the left.
const MOUSE_PAW: usize = 0;
const MAX_PAW_REACH: f32 = 55.0;
const COMFORTABLE_REACH: f32 = 52.0;
const MOUSE_REACH: f32 = 36.0;
const WRIST_SWAY: f32 = 7.0;
const SHOULDER_FORWARD: f32 = 2.4;
const KEY_SEAT_SECS: f32 = 0.018;
const HEAD_SIDE_CLEARANCE: f32 = 56.0;
const RAISED_CAP_LIFT: f32 = 1.75;
const PRESSED_CAP_LIFT: f32 = 0.35;
// Split the main typing area between Q/W and E/R, A/S and D/F, Z/X and C/V.
// This is a column in the keyboard's own coordinates, before caps turn to face the cat.
const TYPING_SPLIT_COLUMN: f32 = 4.0;

#[derive(Clone, Copy)]
enum KeyColor {
    Ivory,
    Plum,
    Pattern,
}

#[derive(Clone, Copy)]
struct Key {
    code: u8,
    label: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: KeyColor,
}

impl Key {
    fn typing_paw(self) -> usize {
        // Paw indices are in screen order. The turned board puts its leftmost
        // physical keys on the right side of the screen.
        usize::from(self.x + self.w * 0.5 < TYPING_SPLIT_COLUMN)
    }
}

use KeyColor::{Ivory, Pattern, Plum};

const fn key(code: u8, label: &'static str, x: f32, y: f32, w: f32, color: KeyColor) -> Key {
    Key { code, label, x, y, w, h: 1.0, color }
}

const KEYS: &[Key] = &[
    key(0x1b, "Esc", 0.0, 0.0, 1.0, Pattern),
    key(0x70, "F1", 1.05, 0.0, 1.0, Ivory),
    key(0x71, "F2", 2.05, 0.0, 1.0, Ivory),
    key(0x72, "F3", 3.05, 0.0, 1.0, Ivory),
    key(0x73, "F4", 4.05, 0.0, 1.0, Ivory),
    key(0x74, "F5", 5.20, 0.0, 1.0, Plum),
    key(0x75, "F6", 6.20, 0.0, 1.0, Plum),
    key(0x76, "F7", 7.20, 0.0, 1.0, Plum),
    key(0x77, "F8", 8.20, 0.0, 1.0, Plum),
    key(0x78, "F9", 9.35, 0.0, 1.0, Ivory),
    key(0x79, "F10", 10.35, 0.0, 1.0, Ivory),
    key(0x7a, "F11", 11.35, 0.0, 1.0, Ivory),
    key(0x7b, "F12", 12.35, 0.0, 1.0, Ivory),
    key(0x2c, "Prt", 13.45, 0.0, 0.9, Plum),
    key(0x2e, "Del", 14.35, 0.0, 0.9, Plum),
    key(0x24, "Hm", 15.55, 0.0, 1.0, Ivory),
    key(0x23, "End", 16.55, 0.0, 1.0, Ivory),
    key(0x21, "Pg↑", 17.55, 0.0, 1.0, Ivory),
    key(0x22, "Pg↓", 18.55, 0.0, 1.0, Ivory),
    key(0xc0, "`", 0.0, 1.0, 1.0, Ivory),
    key(b'1', "1", 1.0, 1.0, 1.0, Ivory),
    key(b'2', "2", 2.0, 1.0, 1.0, Ivory),
    key(b'3', "3", 3.0, 1.0, 1.0, Ivory),
    key(b'4', "4", 4.0, 1.0, 1.0, Ivory),
    key(b'5', "5", 5.0, 1.0, 1.0, Ivory),
    key(b'6', "6", 6.0, 1.0, 1.0, Ivory),
    key(b'7', "7", 7.0, 1.0, 1.0, Ivory),
    key(b'8', "8", 8.0, 1.0, 1.0, Ivory),
    key(b'9', "9", 9.0, 1.0, 1.0, Ivory),
    key(b'0', "0", 10.0, 1.0, 1.0, Ivory),
    key(0xbd, "−", 11.0, 1.0, 1.0, Ivory),
    key(0xbb, "=", 12.0, 1.0, 1.0, Ivory),
    key(0x08, "Backspace", 13.0, 1.0, 2.25, Plum),
    key(0x90, "Num", 15.55, 1.0, 1.0, Plum),
    key(0x6f, "/", 16.55, 1.0, 1.0, Plum),
    key(0x6a, "×", 17.55, 1.0, 1.0, Plum),
    key(0x6d, "−", 18.55, 1.0, 1.0, Plum),
    key(0x09, "Tab", 0.0, 2.0, 1.5, Plum),
    key(b'Q', "Q", 1.5, 2.0, 1.0, Ivory),
    key(b'W', "W", 2.5, 2.0, 1.0, Ivory),
    key(b'E', "E", 3.5, 2.0, 1.0, Ivory),
    key(b'R', "R", 4.5, 2.0, 1.0, Ivory),
    key(b'T', "T", 5.5, 2.0, 1.0, Ivory),
    key(b'Y', "Y", 6.5, 2.0, 1.0, Ivory),
    key(b'U', "U", 7.5, 2.0, 1.0, Ivory),
    key(b'I', "I", 8.5, 2.0, 1.0, Ivory),
    key(b'O', "O", 9.5, 2.0, 1.0, Ivory),
    key(b'P', "P", 10.5, 2.0, 1.0, Ivory),
    key(0xdb, "[", 11.5, 2.0, 1.0, Ivory),
    key(0xdd, "]", 12.5, 2.0, 1.0, Ivory),
    key(0xdc, "\\", 13.5, 2.0, 1.75, Ivory),
    key(0x67, "7", 15.55, 2.0, 1.0, Ivory),
    key(0x68, "8", 16.55, 2.0, 1.0, Ivory),
    key(0x69, "9", 17.55, 2.0, 1.0, Ivory),
    Key { h: 2.0, ..key(0x6b, "+", 18.55, 2.0, 1.0, Plum) },
    key(0x14, "Caps", 0.0, 3.0, 1.75, Plum),
    key(b'A', "A", 1.75, 3.0, 1.0, Ivory),
    key(b'S', "S", 2.75, 3.0, 1.0, Ivory),
    key(b'D', "D", 3.75, 3.0, 1.0, Ivory),
    key(b'F', "F", 4.75, 3.0, 1.0, Ivory),
    key(b'G', "G", 5.75, 3.0, 1.0, Ivory),
    key(b'H', "H", 6.75, 3.0, 1.0, Ivory),
    key(b'J', "J", 7.75, 3.0, 1.0, Ivory),
    key(b'K', "K", 8.75, 3.0, 1.0, Ivory),
    key(b'L', "L", 9.75, 3.0, 1.0, Ivory),
    key(0xba, ";", 10.75, 3.0, 1.0, Ivory),
    key(0xde, "'", 11.75, 3.0, 1.0, Ivory),
    key(0x0d, "Enter", 12.75, 3.0, 2.5, Pattern),
    key(0x64, "4", 15.55, 3.0, 1.0, Ivory),
    key(0x65, "5", 16.55, 3.0, 1.0, Ivory),
    key(0x66, "6", 17.55, 3.0, 1.0, Ivory),
    key(0xa0, "Shift", 0.0, 4.0, 2.25, Plum),
    key(b'Z', "Z", 2.25, 4.0, 1.0, Ivory),
    key(b'X', "X", 3.25, 4.0, 1.0, Ivory),
    key(b'C', "C", 4.25, 4.0, 1.0, Ivory),
    key(b'V', "V", 5.25, 4.0, 1.0, Ivory),
    key(b'B', "B", 6.25, 4.0, 1.0, Ivory),
    key(b'N', "N", 7.25, 4.0, 1.0, Ivory),
    key(b'M', "M", 8.25, 4.0, 1.0, Ivory),
    key(0xbc, ",", 9.25, 4.0, 1.0, Ivory),
    key(0xbe, ".", 10.25, 4.0, 1.0, Ivory),
    key(0xbf, "/", 11.25, 4.0, 1.0, Ivory),
    key(0xa1, "⇧", 12.25, 4.0, 1.0, Plum),
    key(0x26, "↑", 13.25, 4.0, 1.0, Plum),
    key(0x61, "1", 15.55, 4.0, 1.0, Ivory),
    key(0x62, "2", 16.55, 4.0, 1.0, Ivory),
    key(0x63, "3", 17.55, 4.0, 1.0, Ivory),
    Key { h: 2.0, ..key(NUM_ENTER, "↵", 18.55, 4.0, 1.0, Pattern) },
    key(0xa2, "Ctrl", 0.0, 5.0, 1.25, Plum),
    key(0x5b, "Win", 1.25, 5.0, 1.25, Plum),
    key(0xa4, "Alt", 2.5, 5.0, 1.25, Plum),
    key(0x20, "", 3.75, 5.0, 5.5, Pattern),
    key(0xa5, "Alt", 9.25, 5.0, 1.0, Plum),
    key(0x00, "Fn", 10.25, 5.0, 1.0, Plum),
    key(0xa3, "Ctrl", 11.25, 5.0, 1.0, Plum),
    key(0x25, "←", 12.25, 5.0, 1.0, Plum),
    key(0x28, "↓", 13.25, 5.0, 1.0, Plum),
    key(0x27, "→", 14.25, 5.0, 1.0, Plum),
    key(0x60, "0", 15.55, 5.0, 2.0, Ivory),
    key(0x6e, ".", 17.55, 5.0, 1.0, Ivory),
];

#[derive(Clone, Copy)]
pub(crate) struct DeskLayout {
    pub keyboard: Rect,
    pub mouse: Rect,
    scale: f32,
    body_limits: [f32; 2],
}

const CASE_DEPTH: f32 = 5.5;
const BACK_INSET: f32 = 0.083;
const KEYBOARD_H: f32 = BOARD_H * BOARD_DEPTH_SCALE + CASE_DEPTH;
const MOUSE_SIDE_WIDTH: f32 = MOUSE_W + MOUSE_GAP;
const DESK_W: f32 = BOARD_W + MOUSE_SIDE_WIDTH;
const HEAD_CLEARANCE: f32 = 74.0;
const HEAD_LOWER_SECS: f32 = 0.20;
const HEAD_RAISE_SECS: f32 = 0.24;
const TYPING_GRACE_SECS: f32 = 0.40;
const NAP_LOWER_SECS: f32 = 0.58;
const NAP_WAKE_SECS: f32 = 0.25;

impl DeskLayout {
    fn fit(bounds: Rect, x: f32, ground: f32, scene_scale: f32) -> Option<Self> {
        let margin = 4.0;
        let scale = ((bounds.width() - 2.0 * margin) / DESK_W)
            .min((bounds.height() - 2.0 * margin) / (KEYBOARD_H + HEAD_CLEARANCE / DESK_SCALE))
            .min(DESK_SCALE * scene_scale);
        if scale < 0.55 * scene_scale {
            return None;
        }
        let min_left = bounds.left() + margin + MOUSE_SIDE_WIDTH * scale;
        let max_left = bounds.right() - margin - BOARD_W * scale;
        let left = (x - Self::board_x(PET_CENTER_X, 0.0) * scale)
            .clamp(min_left, max_left.max(min_left));
        let min_top = bounds.top() + margin + HEAD_CLEARANCE * scale / DESK_SCALE;
        let max_top = bounds.bottom() - margin - KEYBOARD_H * scale;
        let top = (ground - 8.0 * scale).clamp(min_top, max_top.max(min_top));
        let face_x = left + Self::board_x(PET_CENTER_X, 0.0) * scale;
        let padding = HEAD_SIDE_CLEARANCE * scale / DESK_SCALE;
        let body_limits = [
            ((bounds.left() + padding - face_x) / scale).min(0.0),
            ((bounds.right() - padding - face_x) / scale).max(0.0),
        ];
        Some(Self::from_origin(Pos2::new(left, top), scale, body_limits))
    }

    fn from_origin(origin: Pos2, scale: f32, body_limits: [f32; 2]) -> Self {
        let keyboard = Rect::from_min_size(origin, Vec2::new(BOARD_W, KEYBOARD_H) * scale);
        let mouse = Rect::from_min_size(
            origin + Vec2::new(-MOUSE_SIDE_WIDTH, 3.0) * scale,
            Vec2::new(MOUSE_W, MOUSE_H) * scale,
        );
        Self { keyboard, mouse, scale, body_limits }
    }

    fn cat_scale(self) -> f32 {
        self.scale / DESK_SCALE
    }

    fn board_x(x: f32, y: f32) -> f32 {
        let inset = BOARD_W * BACK_INSET * (1.0 - y / BOARD_H).clamp(0.0, 1.0);
        inset + x * (1.0 - 2.0 * inset / BOARD_W)
    }

    // The case stays on the desk plane. The keys turn within that plane.
    fn project(self, x: f32, y: f32) -> Pos2 {
        self.to_screen(Self::board_point(x, y))
    }

    fn board_point(x: f32, y: f32) -> Pos2 {
        Pos2::new(Self::board_x(x, y), y * BOARD_DEPTH_SCALE)
    }

    fn to_screen(self, point: Pos2) -> Pos2 {
        self.keyboard.min + point.to_vec2() * self.scale
    }

    fn to_desk(self, point: Pos2) -> Pos2 {
        ((point - self.keyboard.min) / self.scale).to_pos2()
    }

    fn quad(self, local: Rect, lift: f32) -> [Pos2; 4] {
        [local.left_top(), local.right_top(), local.right_bottom(), local.left_bottom()]
            .map(|p| self.project(p.x, p.y) - Vec2::new(0.0, lift * self.scale))
    }

    fn cap(self, key: Key) -> Rect {
        let cap = Rect::from_min_size(
            Pos2::new(INSET + key.x * UNIT_X, INSET + key.y * UNIT_Y),
            Vec2::new(key.w * UNIT_X - 1.35, key.h * UNIT_Y - 1.3),
        );
        turn_device_rect(cap, Vec2::new(BOARD_W, BOARD_H))
    }

    pub(crate) fn keyboard_contains(self, point: Pos2) -> bool {
        if !self.keyboard.contains(point) {
            return false;
        }
        let y = (point.y - self.keyboard.top()) / (self.scale * BOARD_DEPTH_SCALE);
        let left = self.project(0.0, y).x;
        let right = self.project(BOARD_W, y).x;
        (left..=right).contains(&point.x)
    }

    pub(crate) fn mouse_contains(self, point: Pos2) -> bool {
        if !self.mouse.contains(point) {
            return false;
        }
        let inset = 3.8 * self.scale;
        self.mouse.shrink(inset).distance_to_pos(point) <= inset
    }

    pub(crate) fn contains(self, point: Pos2) -> bool {
        self.keyboard_contains(point) || self.mouse_contains(point)
    }
}

pub(crate) struct OfficeHead {
    pub rect: Rect,
    pub mask: AlphaMask128,
    bottom: f32,
    over_desk: bool,
    texture: Option<TextureId>,
    eyes: Option<[[f32; 2]; 2]>,
    glance: f32,
    blink: f32,
}

impl OfficeHead {
    pub(crate) fn clip(&self) -> Rect {
        Rect::from_min_max(self.rect.min, Pos2::new(self.rect.right(), self.bottom))
    }

    pub(crate) fn over_desk(&self) -> bool {
        self.over_desk
    }

    pub(crate) fn paint(&self, painter: &Painter, seated_texture: TextureId) {
        if !self.over_desk {
            self.paint_image(painter, self.texture.unwrap_or(seated_texture));
        }
    }

    fn paint_image(&self, painter: &Painter, texture: TextureId) {
        let clipped = painter.with_clip_rect(painter.clip_rect().intersect(self.clip()));
        paint_portrait(
            &clipped, texture, self.rect, Vec2::splat(FRAME_SIZE as f32),
            self.eyes.as_ref().map_or(&[], |eyes| &eyes[..]), Vec2::new(self.glance, 0.0), Color32::WHITE,
        );
        if let Some(eyes) = self.eyes.filter(|_| self.blink > 0.0) {
            let windows = eyes.map(|[x, y]| crate::pet::jb6_book::EdgeEye {
                x: x / 256.0, y: y / 256.0, rx: 4.7 / 256.0, ry: 3.3 / 256.0, slant: 0.0,
            });
            crate::ui::stage_view::edge_blink::paint_lids(&clipped, texture, self.rect, &windows, false, self.blink);
        }
    }

    pub(crate) fn stage_point(&self, stage: &StageEvaluator, point: Pos2) -> Option<[f64; 2]> {
        if point.x < self.rect.left()
            || point.x > self.rect.right()
            || point.y < self.rect.top()
            || point.y > self.bottom + 1.5
        {
            return None;
        }
        let uv = (point - self.rect.min) / self.rect.size();
        if !self.mask.hit(uv.x, uv.y, 1) {
            return None;
        }
        let u = uv.x.clamp(0.0, 1.0);
        let v = uv.y.clamp(0.0, 1.0);
        Some([
            stage.behavior.x - 160.0 + f64::from(u) * 320.0,
            stage.behavior.y - 300.0 + f64::from(v) * 320.0,
        ])
    }
}

fn clipped_head_mask(source: &AlphaMask128, last_row: usize) -> AlphaMask128 {
    let mut mask = source.clone();
    mask.bits[last_row * 2..].fill(0);
    mask
}

pub(crate) fn world_bounds(x: f32, scene_scale: f32) -> Rect {
    let scale = DESK_SCALE * scene_scale;
    let left = x - (DeskLayout::board_x(PET_CENTER_X, 0.0) + MOUSE_SIDE_WIDTH) * scale;
    Rect::from_min_size(
        Pos2::new(left, WORLD_GROUND_Y - 8.0 * scale),
        Vec2::new(DESK_W, KEYBOARD_H) * scale,
    )
}

pub(crate) fn visible_layout(
    settings: &Settings,
    stage: &StageEvaluator,
    bounds: Rect,
    x: f32,
    ground: f32,
    showing_file_drop: bool,
) -> Option<DeskLayout> {
    if settings.pet_display_mode() != PetDisplayMode::Office
        || showing_file_drop
        || stage.behavior.current != Activity::FrontSit
        || stage.behavior.desired != Activity::FrontSit
        || !matches!(stage.behavior.phase, Phase::Rest | Phase::Performing)
        || stage.displayed_clip().is_some_and(|(name, _)| {
            name != "frontsit" && crate::config::SittingAction::from_clip_name(name).is_none()
        })
    {
        return None;
    }
    DeskLayout::fit(bounds, x, ground, stage.atlas.office_scene_scale())
}

struct NapPortrait {
    texture: TextureHandle,
    mask: AlphaMask128,
}

impl NapPortrait {
    fn load(ctx: &egui::Context, atlas: &Jb6Atlas, jinbao: bool) -> Option<Vec<Self>> {
        if jinbao {
            let strip = image::load_from_memory(include_bytes!("../../../../../resources/office-poses/jinbao-office-nap-strip.png")).ok()?.into_rgba8();
            return (0..12).map(|step| {
                let tile = FRAME_SIZE as u32;
                let image = image::imageops::crop_imm(&strip, step * tile, 0, tile, tile).to_image();
                let art = CroppedProp::from_rgba(image);
                let pixels = art.rgba_premul.as_slice().try_into().ok()?;
                Some(Self::from_pixels(ctx, step as usize, pixels))
            }).collect();
        }
        let blink = atlas.clips.get("blink")?;
        if blink.frames.len() < 3 {
            return None;
        }
        // Use the character's own open, half-closed, and closed eyelids.
        Some((0..3).map(|index| Self::from_pixels(ctx, index, &blink.frames[index].pixels)).collect())
    }

    fn from_pixels(ctx: &egui::Context, index: usize, pixels: &[u8; crate::pet::jb6_book::FRAME_BYTES]) -> Self {
        Self {
            texture: ctx.load_texture(format!("office-nap-{index}"),
                ColorImage::from_rgba_premultiplied([FRAME_SIZE; 2], pixels), TextureOptions::LINEAR),
            mask: AlphaMask128::from_rgba_256(pixels, 92),
        }
    }
}

#[derive(Default)]
pub(crate) struct OfficeDesk {
    input: OfficeFrame,
    mouse_yielded_at: Option<Instant>,
    paws: [PawMotion; 2],
    body_x: f32,
    head_dip: f32,
    typing_grace_secs: f32,
    last_typing_press: Option<Instant>,
    nap_progress: f32,
    nap_portraits: Option<Vec<NapPortrait>>,
    gaze: OfficeGaze,
    bow: Option<OfficeBow>,
    paw_textures: Option<[TextureHandle; 2]>,
    hit_masks: Option<[Arc<CroppedProp>; 2]>,
    device_paint: DevicePaint,
}

impl OfficeDesk {
    pub(crate) fn reset_motion(&mut self) {
        self.paws = [PawMotion::default(); 2];
        self.body_x = 0.0;
        self.head_dip = 0.0;
        self.typing_grace_secs = 0.0;
        self.last_typing_press = None;
        self.nap_progress = 0.0;
        self.gaze = OfficeGaze::default();
    }

    pub(crate) fn invalidate_paw_texture(&mut self) {
        self.paw_textures = None;
        self.bow = None;
        self.nap_portraits = None;
        self.reset_motion();
    }

    pub(crate) fn hit_masks(&mut self, layout: DeskLayout) -> [Arc<CroppedProp>; 2] {
        self.hit_masks.get_or_insert_with(|| [
            prop_mask(layout.keyboard, |point| layout.keyboard_contains(point)),
            prop_mask(layout.mouse, |point| layout.mouse_contains(point)),
        ]).clone()
    }

    fn forepaws(&self, layout: DeskLayout) -> [Forepaw; 2] {
        let scale = layout.cat_scale();
        std::array::from_fn(|index| {
            let mut pose = self.paw_pose(index);
            let (wrist, contact) = layout.paw_placement(index, pose, self.body_x);
            let pressure = self.key_pressure(index, layout);
            pose.pressure = pressure.max(pose.pressure * pose.mouse_grip());
            let mut bands = if self.jinbao_art() {
                jinbao_paw_bands(index, wrist, contact, scale, pose)
            } else {
                paw_bands(index, wrist, contact, scale, pose)
            };
            compress_toes(&mut bands, pressure);
            Forepaw { bands, pose, contact, pressure }
        })
    }

    pub(crate) fn paw_contains(&self, layout: DeskLayout, point: Pos2) -> bool {
        self.moving_paw_opacity() >= 0.1 && paws_contain(&self.forepaws(layout), layout.cat_scale(), point)
    }

    pub(crate) fn stamp_paws_into_mask(
        &self,
        layout: DeskLayout,
        mask_rect: Rect,
        mask: &mut AlphaMask128,
    ) {
        if !mask_rect.is_positive() || self.moving_paw_opacity() < 0.1 {
            return;
        }
        let paws = self.forepaws(layout);
        let scale = layout.cat_scale();
        let bounds = paw_bounds(&paws, scale).intersect(mask_rect);
        if !bounds.is_positive() {
            return;
        }
        let min_u = ((bounds.left() - mask_rect.left()) / mask_rect.width()).clamp(0.0, 1.0);
        let max_u = ((bounds.right() - mask_rect.left()) / mask_rect.width()).clamp(0.0, 1.0);
        let min_v = ((bounds.top() - mask_rect.top()) / mask_rect.height()).clamp(0.0, 1.0);
        let max_v = ((bounds.bottom() - mask_rect.top()) / mask_rect.height()).clamp(0.0, 1.0);
        let x_lo = (min_u * 128.0).floor().clamp(0.0, 127.0) as usize;
        let x_hi = (max_u * 128.0).ceil().clamp(0.0, 127.0) as usize;
        let y_lo = (min_v * 128.0).floor().clamp(0.0, 127.0) as usize;
        let y_hi = (max_v * 128.0).ceil().clamp(0.0, 127.0) as usize;
        for my in y_lo..=y_hi {
            let py = mask_rect.top() + (my as f32 + 0.5) / 128.0 * mask_rect.height();
            for mx in x_lo..=x_hi {
                let px = mask_rect.left() + (mx as f32 + 0.5) / 128.0 * mask_rect.width();
                if paws_contain(&paws, scale, Pos2::new(px, py)) {
                    mask.bits[my * 2 + (mx >> 6)] |= 1u64 << (mx & 63);
                }
            }
        }
    }

    pub(crate) fn paw_hit_box(&self, layout: DeskLayout) -> Option<(Rect, Arc<CroppedProp>)> {
        if self.moving_paw_opacity() < 0.1 {
            return None;
        }
        let paws = self.forepaws(layout);
        let scale = layout.cat_scale();
        let bounds = paw_bounds(&paws, scale);
        Some((bounds, prop_mask(bounds, |point| paws_contain(&paws, scale, point))))
    }

    pub(crate) fn hit_cat_stage_point(
        &self,
        layout: DeskLayout,
        head: &OfficeHead,
        stage: &StageEvaluator,
        point: Pos2,
    ) -> Option<[f64; 2]> {
        let head_pt = head.stage_point(stage, point);
        if head.over_desk() && head_pt.is_some() {
            return head_pt;
        }
        if layout.contains(point) {
            return None;
        }
        if head_pt.is_some() {
            return head_pt;
        }
        if self.paw_contains(layout, point) {
            let uv = (point - head.rect.min) / head.rect.size();
            return Some([
                stage.behavior.x - 160.0 + f64::from(uv.x.clamp(0.0, 1.0)) * 320.0,
                stage.behavior.y - 300.0 + f64::from(uv.y.clamp(0.0, 1.0)) * 320.0,
            ]);
        }
        None
    }

    pub(crate) fn desk_blocks_point(
        &self,
        layout: DeskLayout,
        head: &OfficeHead,
        stage: &StageEvaluator,
        point: Pos2,
    ) -> bool {
        if !layout.contains(point) {
            return false;
        }
        !(head.over_desk() && head.stage_point(stage, point).is_some())
    }

    /// 办公模式下整宠可视互动区（猫头/躯干、双前肢、键盘与鼠标）均支持拖拽移动与滚轮缩放。
    pub(crate) fn contains_pet_or_desk(
        &self,
        layout: DeskLayout,
        head: &OfficeHead,
        stage: &StageEvaluator,
        point: Pos2,
    ) -> bool {
        layout.contains(point)
            || head.stage_point(stage, point).is_some()
            || self.paw_contains(layout, point)
    }

    fn jinbao_art(&self) -> bool {
        self.bow.as_ref().is_some_and(|bow| bow.upright.is_some())
    }

    // Sleep art already includes both tucked forepaws. Retire the articulated pair as it settles.
    fn moving_paw_opacity(&self) -> f32 {
        if self.jinbao_art() {
            1.0 - crate::ui::motion::smoothstep(((self.nap_progress - 0.42) / 0.40).clamp(0.0, 1.0))
        } else { 1.0 }
    }

    pub(crate) fn prepare_bow(&mut self, ctx: &egui::Context, stage: &StageEvaluator, settings: &Settings) {
        if self.bow.is_none() {
            self.bow = OfficeBow::load(ctx, stage.atlas.office.as_ref(), settings);
        }
        if self.input.idle_long_enough_to_nap && self.nap_portraits.is_none() {
            self.nap_portraits = NapPortrait::load(ctx, &stage.atlas, self.jinbao_art());
        }
    }

    pub(crate) fn head(&self, layout: DeskLayout, stage: &StageEvaluator, settings: &Settings) -> OfficeHead {
        let clip = stage.displayed_clip();
        let touching = stage.touch_busy() || clip.is_some_and(|(name, _)| name == "pet-head");
        let jinbao = self.jinbao_art();
        // The first part of lowering to sleep travels through the ordinary typing pose, in both directions.
        let dip = if jinbao { self.head_dip.max((self.nap_progress / 0.30).min(1.0)) } else { self.head_dip };
        let bow_frame = self.bow.as_ref().filter(|_| !touching)
            .and_then(|bow| bow.frame(dip).or_else(|| {
                bow.upright.as_ref().filter(|_| clip.is_none_or(|(name, _)| matches!(name, "frontsit" | "blink")) || self.nap_progress > 0.0)
            }).map(|frame| (bow, frame)));
        let (mut source, last_row, face_u, mut texture, mut eyes) = if let Some((bow, frame)) = bow_frame {
            (&frame.mask, bow.last_visible_row, bow.face_u, Some(frame.texture.id()), Some(frame.eyes))
        } else {
            let upright = clip == Some(("frontsit", 0));
            let (last_row, face_u) = if let Some(office) = stage.atlas.office.as_ref() {
                // Preserve the keyboard-relative portrait anchor during seated gestures.
                (office.last_visible_row, office.face_u)
            } else if let Some(bow) = self.bow.as_ref() {
                // Match the authored bow strip anchor so raising the head never snaps.
                (bow.last_visible_row, bow.face_u)
            } else {
                let top_row = (stage.current_mask.top_opaque_v().unwrap_or(0.32) * 128.0).round() as usize;
                let head_rows = if is_tabby(settings) { 28 } else { 29 };
                ((top_row + head_rows).clamp(24, 125), stage.current_pose_face_u())
            };
            let eyes = self.bow.as_ref()
                .filter(|_| !touching && upright)
                .map(|bow| bow.upright_eyes);
            (&stage.current_mask, last_row, face_u, None, eyes)
        };

        let size = Vec2::splat(320.0 * layout.cat_scale());
        let mut bottom = layout.keyboard.top() + layout.scale * 2.7;
        let mut cutoff = last_row as f32;
        let mut over_desk = false;
        if let Some(portraits) = self.nap_portraits.as_ref().filter(|_| jinbao && self.nap_progress > 0.30) {
            let t = crate::ui::motion::smoothstep((self.nap_progress - 0.30) / 0.70);
            let step = (t * portraits.len() as f32).round() as usize;
            if let Some(frame) = step.checked_sub(1).and_then(|i| portraits.get(i)) {
                source = &frame.mask;
                texture = Some(frame.texture.id());
                eyes = None;
                over_desk = true;
                let extra_rows = 5.0 * t;
                cutoff += extra_rows;
                bottom += size.y * extra_rows / 128.0;
            }
        } else if let Some(portraits) = self.nap_portraits.as_ref().filter(|_| !jinbao && self.nap_progress > 0.0) {
            let nap = crate::ui::motion::smoothstep(self.nap_progress);
            let frame = &portraits[usize::from(nap >= 0.33) + usize::from(nap >= 0.65)];
            let seated = stage.atlas.key_frame("frontsit", 0, false);
            let eye_pair = self.bow.as_ref().map(|bow| bow.upright_eyes)
                .or_else(|| seated.landmark.eyes.as_slice().try_into().ok());
            // Rest the muzzle on the keycaps and hide the long neck below it.
            let chin = eye_pair.map_or(cutoff - 3.0, |[left, right]| {
                ((left[1] + right[1]) * 0.5 + (right[0] - left[0]).abs()) * 0.5
            });
            let eye_row = eye_pair.map_or(0.0, |[left, right]| left[1].max(right[1]) * 0.5 + 4.0);
            let nap_cutoff = chin.max(eye_row).clamp(1.0, cutoff);
            cutoff = egui::lerp(cutoff..=nap_cutoff, nap);
            bottom = egui::lerp(bottom..=layout.keyboard.top() + 13.0 * layout.scale, nap);
            source = &frame.mask;
            texture = Some(frame.texture.id());
            eyes = None;
            over_desk = true;
        }
        let body_x = self.body_x.clamp(layout.body_limits[0], layout.body_limits[1]);
        let x = layout.project(PET_CENTER_X, 0.0).x + body_x * layout.scale - face_u * size.x;
        let y = bottom - size.y * cutoff / 128.0;
        OfficeHead {
            rect: Rect::from_min_size(Pos2::new(x, y), size),
            mask: clipped_head_mask(source, cutoff.floor() as usize),
            bottom,
            over_desk,
            texture,
            eyes,
            glance: self.gaze.horizontal(),
            blink: if jinbao && !touching && dip < 0.01 {
                match clip { Some(("blink", 1 | 3)) => 0.55, Some(("blink", 2)) => 1.0, _ => 0.0 }
            } else { 0.0 },
        }
    }

    pub(crate) fn paint(
        &mut self,
        painter: &Painter,
        layout: DeskLayout,
        stage: &StageEvaluator,
        settings: &Settings,
        hovered: bool,
    ) {
        let tabby = is_tabby(settings);
        let approaching = self.paws.map(|paw| paw.committed_key.and_then(|contact| match contact.strike {
            Strike::Key(_, code) => Some(code),
            _ => None,
        }));
        let feedback = DeskFeedback { contacts: self.contacted_keys(layout), approaching, hovered, highlight: None };
        self.device_paint.paint(painter, layout, &settings.office_desk_colors, tabby, &self.input, feedback);
        if self.nap_progress > 0.0 {
            let head = self.head(layout, stage, settings);
            if let Some(texture) = head.texture.filter(|_| head.over_desk) {
                head.paint_image(painter, texture);
            }
        }
        let opacity = self.moving_paw_opacity();
        if opacity <= 0.0 { return; }
        let jinbao = self.jinbao_art();
        let paws = self.forepaws(layout);
        let textures = self.paw_textures.get_or_insert_with(|| {
            if jinbao {
                let pngs: [&[u8]; 2] = [
                    include_bytes!("../../../../../resources/office-poses/jinbao-office-paw-0.png"),
                    include_bytes!("../../../../../resources/office-poses/jinbao-office-paw-1.png"),
                ];
                return pngs.map(|bytes| {
                    let im = image::load_from_memory(bytes).expect("embedded office paw").into_rgba8();
                    let art = CroppedProp::from_rgba(im);
                    painter.ctx().load_texture("jinbao-forepaw", ColorImage::from_rgba_premultiplied(
                        [art.width, art.height], &art.rgba_premul), TextureOptions::LINEAR)
                });
            }
            front_paw_textures(painter, stage, tabby)
        });
        let mut paw_painter = painter.clone();
        paw_painter.multiply_opacity(opacity);
        for (paw, texture) in paws.iter().zip(textures.iter()) {
            paint_front_paw(&paw_painter, texture, paw, jinbao, layout.cat_scale());
        }
    }
}

fn is_tabby(settings: &Settings) -> bool {
    settings.profile.name == "橘虎斑" || std::path::Path::new(&settings.active_petpack_dir)
        .file_stem().and_then(|name| name.to_str()) == Some("orange-tabby-real-walk")
}

fn prop_mask(rect: Rect, contains: impl Fn(Pos2) -> bool) -> Arc<CroppedProp> {
    let (w, h) = (96, 48);
    let mut pixels = vec![0; w * h * 4];
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let u = (i % w) as f32 / w as f32 + 0.5 / w as f32;
        let v = (i / w) as f32 / h as f32 + 0.5 / h as f32;
        if contains(rect.min + Vec2::new(u * rect.width(), v * rect.height())) {
            pixel[3] = 255;
        }
    }
    Arc::new(CroppedProp { width: w, height: h, rgba_premul: pixels })
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }
