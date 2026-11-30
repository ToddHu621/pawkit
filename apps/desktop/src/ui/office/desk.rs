use super::bow::OfficeBow;
use super::gaze::{paint_portrait, OfficeGaze};
use crate::config::{Activity, PetDisplayMode, Settings};
use crate::pet::behavior::{Phase, StageEvaluator};
use crate::pet::jb6_book::{CroppedProp, FRAME_SIZE, Jb6Atlas};
use crate::pet::office::PawSample;
use crate::pet::touch_deform::AlphaMask128;
use crate::shell::native_stage::WORLD_GROUND_Y;
use crate::shell::office_input::{OfficeFrame, NUM_ENTER};
use eframe::egui::{
    self, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape,
    TextureHandle, TextureId, TextureOptions, Vec2,
};
use std::sync::Arc;
use std::time::Instant;

mod appearance;
pub(crate) use appearance::DeskColorPreview;
use appearance::{DeskFeedback, DevicePaint};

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

    fn paw_wrist(index: usize) -> Pos2 {
        Pos2::new(Self::board_x(Self::paw_column(index), 0.0), -5.5 / DESK_SCALE)
    }

    fn paw_home(index: usize) -> Pos2 {
        Self::board_point(Self::paw_column(index), 12.0)
    }

    fn paw_nap(index: usize) -> Pos2 {
        Self::board_point(Self::paw_column(index), 24.0)
    }

    fn paw_column(index: usize) -> f32 {
        let side = if index == 0 { -1.0 } else { 1.0 };
        PET_CENTER_X + side * 1.9 * UNIT_X
    }

    fn paw_placement(self, index: usize, pose: PawPose, body_x: f32) -> (Pos2, Pos2) {
        let shift = Vec2::new(body_x, 0.0);
        let scale = self.cat_scale();
        let contact = self.to_screen(pose.contact() + shift * (1.0 - pose.extension));
        let root = self.to_screen(Self::paw_wrist(index) + shift);
        let offset = (contact - root) / scale;
        // Let the forearm articulate freely around a planted shoulder within its working area.
        // Only the extending side of the chest rolls slightly forward on a long reach.
        let long_reach = crate::ui::motion::smoothstep(((offset.length() - 36.0) / 17.0).clamp(0.0, 1.0));
        let grip = pose.mouse_grip();
        let mouse_sway = (offset.x.abs() - 18.0).clamp(0.0, WRIST_SWAY);
        let key_sway = WRIST_SWAY * long_reach * (offset.x.abs() / 24.0).min(1.0);
        let sway = egui::lerp(key_sway..=mouse_sway, grip);
        let forward = SHOULDER_FORWARD * long_reach * (1.0 - grip) * pose.extension;
        let wrist = root + Vec2::new(offset.x.signum() * sway, forward) * scale;
        let lift = Vec2::new(0.0, pose.lift * scale);
        let reach = contact - lift - wrist;
        // During a change between distant controls, keep the returning paw attached to the body.
        let limit = MAX_PAW_REACH * scale;
        let toe = wrist + reach * (limit / reach.length().max(limit));
        (wrist, toe + lift)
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
    pub(crate) fn set_input(&mut self, input: OfficeFrame) {
        // A pointer effect can span many frames, even after a newer key took over.
        // Remember the yielded mouse event without keeping any key past its visual lifetime.
        self.mouse_yielded_at = input.mouse_activity_at.filter(|&mouse_at| {
            self.mouse_yielded_at == Some(mouse_at)
                || (!input.private_input && input.keys.iter().any(|key| {
                    key.pressed_at >= mouse_at && office_key(key.code).is_some()
                }))
        });
        self.input = input;
    }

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

    fn paw_pose(&self, index: usize) -> PawPose {
        self.paws[index]
            .pose
            .unwrap_or_else(|| PawPose::rest(DeskLayout::paw_home(index)))
    }

    fn contacted_keys(&self, layout: DeskLayout) -> [Option<u8>; 2] {
        std::array::from_fn(|index| match self.paws[index].strike {
            Some(Strike::Key(_, code)) if self.key_pressure(index, layout) > 0.0 => Some(code),
            _ => None,
        })
    }

    fn key_pressure(&self, index: usize, layout: DeskLayout) -> f32 {
        let paw = &self.paws[index];
        if self.input.private_input || self.nap_progress > 0.0 || !matches!(paw.strike, Some(Strike::Key(..))) {
            return 0.0;
        }
        let Some(pose) = paw.pose.filter(|pose| pose.pressure > 0.0) else { return 0.0; };
        // The reach clamp can leave the fingertips short of a distant key even after the
        // travel animation finishes. Only a paw physically on the cap operates its switch.
        let (_, landing) = layout.paw_placement(index, pose, self.body_x);
        let error = landing.distance(layout.to_screen(pose.contact())) / layout.cat_scale();
        pose.pressure * (1.0 - error / 1.25).clamp(0.0, 1.0)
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

    fn advance_typing_head(&mut self, typing: bool, mouse_parked: bool, dt: f32, reduced_motion: bool) -> bool {
        let typing = typing && !reduced_motion && !mouse_parked;
        // The previous frame may have been idle before the first keystroke woke the renderer.
        let dt = if typing && self.typing_grace_secs == 0.0 {
            dt.min(1.0 / 60.0)
        } else {
            dt
        };
        self.typing_grace_secs = if reduced_motion || self.input.private_input || mouse_parked {
            0.0
        } else if typing {
            TYPING_GRACE_SECS
        } else {
            (self.typing_grace_secs - dt).max(0.0)
        };

        let previous = self.head_dip;
        self.head_dip = if reduced_motion {
            0.0
        } else if self.typing_grace_secs > 0.0 {
            (previous + dt / HEAD_LOWER_SECS).min(1.0)
        } else {
            (previous - dt / HEAD_RAISE_SECS).max(0.0)
        };
        self.head_dip != previous || (!typing && self.typing_grace_secs > 0.0)
    }

    pub(crate) fn advance(&mut self, layout: DeskLayout, dt: f32, reduced_motion: bool) -> bool {
        let napping = self.nap_portraits.is_some() && self.input.idle_long_enough_to_nap
            && self.input.keys.is_empty() && !self.input.pointer_active;
        let previous_nap = self.nap_progress;
        self.nap_progress = if reduced_motion {
            if napping { 1.0 } else { 0.0 }
        } else if napping {
            (previous_nap + dt / NAP_LOWER_SECS).min(1.0)
        } else {
            (previous_nap - dt / NAP_WAKE_SECS).max(0.0)
        };
        if napping {
            // A mouse contact from before falling asleep is no longer active after waking.
            self.mouse_yielded_at = self.input.mouse_activity_at;
        }
        let nap = crate::ui::motion::smoothstep(self.nap_progress);
        let rest_on_mouse = self.jinbao_art() && self.last_typing_press.is_none() && self.input.mouse_activity_at.is_none()
            && self.input.keys.is_empty() && self.typing_grace_secs == 0.0 && !self.input.private_input;
        let finishing_key = self.paws.iter().any(|paw| paw.committed_key.is_some());
        let mouse_parked = !napping && ((rest_on_mouse && !finishing_key) || (self.input.mouse_activity_at.is_some()
            && self.mouse_yielded_at != self.input.mouse_activity_at));
        let requested = reach_targets(layout, &self.input, mouse_parked);
        let mut targets = std::array::from_fn(|index| {
            self.paws[index].choose_target(requested[index], &self.input, napping, reduced_motion)
        });
        let [first, second] = if mouse_parked { [MOUSE_PAW, 1 - MOUSE_PAW] } else { contact_order(targets) };
        if let (Some(lead), Some(other)) = (targets[first], targets[second]) {
            let lead = lean_range(first, lead.pose());
            let other = lean_range(second, other.pose());
            if intersect_ranges(lead, layout.body_limits)
                .and_then(|range| intersect_ranges(range, other)).is_none()
            {
                // Two widely separated controls still light up, but the paws share one posture.
                targets[second] = None;
            }
        }
        let mut moving = self.nap_progress != previous_nap
            || self.input.pointer_active
            || self.input.keys.iter().any(|key| !key.held);
        let poses: [_; 2] = std::array::from_fn(|index| {
            let home = DeskLayout::paw_home(index).lerp(DeskLayout::paw_nap(index), nap);
            let (pose, animating) = self.paws[index].step(
                targets[index], home, dt, reduced_motion,
            );
            moving |= animating;
            pose
        });
        let jinbao = self.jinbao_art();
        // Prepare only as much torso travel as the planted wrists actually require.
        // Adjacent keys inside the current reach leave the chest where it is.
        let reach = |index: usize| {
            let pose = if jinbao { targets[index].map(PawContact::pose).unwrap_or(poses[index]) }
                else { poses[index] };
            lean_range(index, pose)
        };
        let lead_range = reach(first);
        let limits = layout.body_limits;
        let range = intersect_ranges(limits, lead_range).unwrap_or_else(|| {
            let edge = 0.0_f32.clamp(lead_range[0], lead_range[1]).clamp(limits[0], limits[1]);
            [edge, edge]
        });
        let range = intersect_ranges(range, reach(second)).unwrap_or(range);
        let keyboard = targets.iter().flatten().any(|contact| matches!(contact.strike, Strike::Key(..)));
        let using_mouse = targets[MOUSE_PAW].is_some_and(|contact| !matches!(contact.strike, Strike::Key(..)));
        let neutral = if jinbao && (using_mouse || napping) { -54.0 }
            else if keyboard || jinbao { self.body_x } else { 0.0 };
        let goal = neutral.clamp(range[0], range[1]);
        let previous_x = self.body_x;
        self.body_x = if reduced_motion || !jinbao { goal } else {
            let delta = goal - previous_x;
            let travel = if using_mouse { 360.0 } else { 280.0 } * dt;
            previous_x + delta.clamp(-travel, travel)
        };
        let shifting = (self.body_x - goal).abs() > 0.01;
        moving |= jinbao && !reduced_motion && shifting;
        for (index, pose) in poses.iter().enumerate() {
            if self.paws[index].committed_key.is_some() && pose.pressure >= 1.0 {
                // A first reach from the mouse can outlast the wrist arc. Finish the one
                // stroke in flight when it actually lands, or once the edge prevents reaching it.
                if self.key_pressure(index, layout) >= 0.99 || (!shifting && self.nap_progress == 0.0) {
                    self.paws[index].committed_key = None;
                    moving |= !reduced_motion;
                }
            }
        }

        let latest_key = (!self.input.private_input).then(|| {
            self.input.keys.iter().filter_map(|press| office_key(press.code).map(|key| (press.pressed_at, key)))
                .max_by_key(|(pressed_at, _)| *pressed_at)
        }).flatten();
        // Released keys stay in the input frame for their glow. Count a quick tap
        // once, so that afterglow does not add a second delay before looking up.
        let new_press = latest_key.is_some_and(|(at, _)| self.last_typing_press.is_none_or(|seen| at > seen));
        if new_press {
            self.last_typing_press = latest_key.map(|(at, _)| at);
        }
        let typing = self.nap_progress == 0.0 && (new_press || (!self.input.private_input
            && self.input.keys.iter().any(|press| press.held && office_key(press.code).is_some())));
        moving |= self.advance_typing_head(typing, mouse_parked, dt, reduced_motion);
        if reduced_motion {
            self.gaze = OfficeGaze::default();
        } else {
            let direction = latest_key.filter(|_| !mouse_parked).map(|(_, key)| {
                let center = layout.cap(*key).center();
                let cap_x = DeskLayout::board_x(center.x, center.y);
                let face_x = DeskLayout::board_x(PET_CENTER_X, 0.0) + self.body_x;
                OfficeGaze::key_direction(cap_x, face_x)
            });
            moving |= self.gaze.advance(direction, self.typing_grace_secs > 0.0, dt);
        }
        moving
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
    for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
        let u = (i % w) as f32 / w as f32 + 0.5 / w as f32;
        let v = (i / w) as f32 / h as f32 + 0.5 / h as f32;
        if contains(rect.min + Vec2::new(u * rect.width(), v * rect.height())) {
            pixel[3] = 255;
        }
    }
    Arc::new(CroppedProp { width: w, height: h, rgba_premul: pixels })
}

// Later variants take precedence when the two paws cannot reach both controls at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Strike {
    MoveMouse,
    Key(Instant, u8),
    ClickMouse(usize),
    ScrollMouse(i8),
}

#[derive(Clone, Copy)]
struct PawContact {
    strike: Strike,
    point: Pos2,
    pressure: f32,
}

impl PawContact {
    fn pose(self) -> PawPose {
        PawPose { point: self.point, lift: 0.0, pressure: self.pressure, extension: 1.0 }
    }
}

#[derive(Clone, Copy)]
struct PawPose {
    point: Pos2,
    lift: f32,
    pressure: f32,
    extension: f32,
}

impl PawPose {
    fn rest(point: Pos2) -> Self {
        Self { point, lift: 0.0, pressure: 0.0, extension: 0.0 }
    }

    fn contact(self) -> Pos2 {
        self.point - Vec2::new(0.0, PRESSED_CAP_LIFT * self.pressure)
    }

    fn mouse_grip(self) -> f32 {
        crate::ui::motion::smoothstep((-self.point.x / 12.0).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Default)]
struct PawMotion {
    strike: Option<Strike>,
    pose: Option<PawPose>,
    from: Option<PawPose>,
    elapsed: f32,
    committed_key: Option<PawContact>,
    newest_key_at: Option<Instant>,
}

impl PawMotion {
    fn choose_target(
        &mut self, requested: Option<PawContact>, input: &OfficeFrame, napping: bool, reduced_motion: bool,
    ) -> Option<PawContact> {
        if napping || input.private_input {
            self.committed_key = None;
            self.newest_key_at = None;
            return requested.filter(|contact| !matches!(contact.strike, Strike::Key(..)));
        }
        if reduced_motion { self.committed_key = None; }
        let Some(contact) = requested else {
            self.newest_key_at = None;
            return self.committed_key;
        };
        let Strike::Key(at, code) = contact.strike else {
            self.committed_key = None;
            self.newest_key_at = None;
            return Some(contact);
        };
        let fresh = self.newest_key_at.is_none_or(|latest| at > latest);
        if fresh { self.newest_key_at = Some(at); }
        // An input frame also carries short taps after key-up to keep their light visible.
        // Start a fresh tap once; while a stroke lands, only the latest still-held key can follow.
        let down = self.newest_key_at == Some(at) && input.keys.iter().any(|key| key.code == code && key.held);
        self.committed_key.or_else(|| (fresh || down).then_some(contact))
    }

    fn step(
        &mut self,
        target: Option<PawContact>,
        home: Pos2,
        dt: f32,
        reduced_motion: bool,
    ) -> (PawPose, bool) {
        let resting = PawPose::rest(home);
        let strike = target.map(|contact| contact.strike);
        let new_strike = self.strike != strike;
        let key = matches!(strike, Some(Strike::Key(..)));
        if new_strike {
            self.from = self.pose;
            self.strike = strike;
            self.elapsed = 0.0;
            self.committed_key = target.filter(|_| key);
        }

        let from = self.from.unwrap_or(resting);
        let goal = target.map_or(resting, PawContact::pose);
        let travel = from.point.distance(goal.point);
        let from_mouse = from.point.x < 0.0;
        let to_mouse = goal.point.x < 0.0;
        let leaving_mouse = from_mouse && !to_mouse;
        let (duration, arc_height) = match strike {
            Some(Strike::Key(..)) => {
                let cap = if leaving_mouse { 0.146 } else { 0.122 };
                ((0.092 + travel * 0.00024).min(cap), 5.8)
            }
            Some(Strike::MoveMouse) => ((0.108 + travel * 0.00052).min(0.202), 4.2),
            Some(Strike::ClickMouse(_) | Strike::ScrollMouse(_)) => (
                // An initial reach takes longer than the short slide between buttons.
                (0.086 + travel * 0.00028).min(0.142),
                2.4 + 2.4 * (1.0 - from.extension),
            ),
            None => {
                let duration = if leaving_mouse { (0.14 + travel * 0.0004).min(0.21) } else { 0.14 };
                (duration, 3.8)
            }
        };
        let total = if key { duration + KEY_SEAT_SECS } else { duration };
        self.elapsed = if reduced_motion || (self.pose.is_none() && !new_strike) {
            total
        } else {
            // The first frame after an idle repaint can contain the whole idle interval.
            let elapsed = if key && new_strike { dt.min(1.0 / 60.0) } else { dt };
            (self.elapsed + elapsed).min(total)
        };
        let t = (self.elapsed / duration).min(1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        // A paw already on the mouse slides between its buttons, wheel and resting contact.
        let arc_fraction = if from_mouse && to_mouse {
            0.0
        } else {
            (std::f32::consts::PI * t).sin().max(0.0)
        };
        let pressure = if !key {
            egui::lerp(from.pressure..=goal.pressure, eased) * (1.0 - 0.64 * arc_fraction)
        } else if self.elapsed >= total {
            1.0
        } else {
            crate::ui::motion::smoothstep(((self.elapsed - duration) / KEY_SEAT_SECS).clamp(0.0, 1.0))
        };
        // Arrive at the raised top first, then follow the cap down into its seat.
        let cap_lift = if key { RAISED_CAP_LIFT * DESK_SCALE * eased * (1.0 - pressure) } else { 0.0 };
        let pose = PawPose {
            point: from.point.lerp(goal.point, eased),
            lift: from.lift * (1.0 - eased) + arc_fraction * arc_height + cap_lift,
            pressure,
            extension: egui::lerp(from.extension..=goal.extension, eased),
        };
        self.pose = Some(pose);
        (pose, self.elapsed < total)
    }
}

fn office_key(code: u8) -> Option<&'static Key> {
    KEYS.iter().find(|key| code != 0 && key.code == code)
}

fn reach_targets(layout: DeskLayout, input: &OfficeFrame, mouse_parked: bool) -> [Option<PawContact>; 2] {
    let mut targets: [Option<PawContact>; 2] = [None, None];
    if !input.private_input {
        for press in &input.keys {
            let Some(key) = office_key(press.code) else { continue; };
            let center = layout.cap(*key).center();
            let side = key.typing_paw();
            let strike = Strike::Key(press.pressed_at, press.code);
            if targets[side].is_none_or(|old| strike >= old.strike) {
                targets[side] = Some(PawContact {
                    strike, point: DeskLayout::board_point(center.x, center.y), pressure: 1.0,
                });
            }
        }
    }
    let transient_pointer = input.mouse_activity_at.is_none() && input.pointer_active;
    if mouse_parked || transient_pointer {
        let mouse = MousePose::new(layout, input).contact(layout, input);
        if mouse_parked || targets[MOUSE_PAW].is_none_or(|old| mouse.strike > old.strike) {
            targets[MOUSE_PAW] = Some(mouse);
        }
    }
    targets
}

fn contact_order(targets: [Option<PawContact>; 2]) -> [usize; 2] {
    if targets[1].map(|target| target.strike) > targets[0].map(|target| target.strike) {
        [1, 0]
    } else {
        [0, 1]
    }
}

fn lean_range(index: usize, pose: PawPose) -> [f32; 2] {
    if pose.extension < 0.001 {
        return [f32::NEG_INFINITY, f32::INFINITY];
    }
    let wrist = DeskLayout::paw_wrist(index);
    let toe = pose.contact() - Vec2::new(0.0, pose.lift / DESK_SCALE);
    // A paw resting outside the keyboard on the mouse needs a shorter, bent foreleg.
    let reach = egui::lerp(COMFORTABLE_REACH..=MOUSE_REACH, pose.mouse_grip()) / DESK_SCALE;
    let dy = toe.y - wrist.y;
    let available_x = (reach * reach - dy * dy).max(0.0).sqrt() + WRIST_SWAY / DESK_SCALE;
    let dx = toe.x - wrist.x;
    // The part of the pose still at rest follows the body as it shifts along the keyboard.
    [(dx - available_x) / pose.extension, (dx + available_x) / pose.extension]
}

fn intersect_ranges(a: [f32; 2], b: [f32; 2]) -> Option<[f32; 2]> {
    let lo = a[0].max(b[0]);
    let hi = a[1].min(b[1]);
    (lo <= hi).then_some([lo, hi])
}

fn turn_device_rect(rect: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        Pos2::new(size.x - rect.right(), size.y - rect.bottom()),
        Pos2::new(size.x - rect.left(), size.y - rect.top()),
    )
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 { Color32::from_rgb(r, g, b) }

#[derive(Clone, Copy)]
struct MousePose {
    body: Rect,
    scale: f32,
}

impl MousePose {
    const SIZE: Vec2 = Vec2::new(22.0, 30.0);

    fn new(layout: DeskLayout, input: &OfficeFrame) -> Self {
        let motion = Vec2::new(input.mouse_motion[0], input.mouse_motion[1]);
        let center = layout.mouse.center() + motion.clamp(Vec2::splat(-1.0), Vec2::splat(1.0)) * 2.8 * layout.scale;
        Self { body: Rect::from_center_size(center, Self::SIZE * layout.scale), scale: layout.scale }
    }

    fn part(self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let part = turn_device_rect(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)), Self::SIZE);
        Rect::from_min_max(
            self.body.min + part.min.to_vec2() * self.scale,
            self.body.min + part.max.to_vec2() * self.scale,
        )
    }

    fn button(self, index: usize, down: bool) -> Rect {
        self.part([1.8, 11.4][index], if down { 2.9 } else { 2.0 }, 8.8, 12.0)
    }

    fn wheel(self, direction: i8) -> Rect {
        self.part(9.9, 4.8 - 1.15 * f32::from(direction.signum()), 2.2, 3.4)
    }

    fn contact(self, layout: DeskLayout, input: &OfficeFrame) -> PawContact {
        let (strike, point, pressure) = if input.wheel != 0 {
            (Strike::ScrollMouse(input.wheel.signum()), self.wheel(input.wheel).center(), 0.72)
        } else if let Some(button) = input.mouse_buttons.iter().position(|down| *down) {
            let control = if button == 2 { self.wheel(0) } else { self.button(button, true) };
            (Strike::ClickMouse(button), control.center(), 1.0)
        } else {
            // Leave the buttons visible while the palm holds the back of the mouse.
            (Strike::MoveMouse, self.part(7.9, 13.5, 6.2, 4.0).center(), 0.4)
        };
        PawContact { strike, point: layout.to_desk(point), pressure }
    }
}

const JINBAO_PAWS: [PawSample; 2] = [
    PawSample {
        origin: [91, 200], size: [29, 41],
        edges: [(10.0, 24.0), (8.0, 25.0), (7.0, 25.0), (5.0, 25.0), (3.5, 25.5), (6.0, 24.0)],
    },
    PawSample {
        origin: [114, 200], size: [29, 42],
        edges: [(6.0, 25.0), (5.0, 25.5), (5.0, 25.0), (4.0, 24.0), (3.5, 26.0), (5.0, 25.0)],
    },
];

const TABBY_PAWS: [PawSample; 2] = [
    PawSample {
        origin: [114, 198], size: [27, 44],
        edges: [(9.0, 23.0), (8.0, 23.0), (7.0, 24.0), (7.0, 24.0), (6.0, 23.0), (9.0, 20.0)],
    },
    PawSample {
        origin: [133, 198], size: [26, 44],
        edges: [(7.0, 22.0), (6.0, 22.0), (5.0, 22.0), (5.0, 21.0), (5.0, 22.0), (6.0, 19.0)],
    },
];

fn front_paw_textures(painter: &Painter, stage: &StageEvaluator, tabby: bool) -> [TextureHandle; 2] {
    let frame = stage.atlas.key_frame("frontsit", 0, false);
    let samples = stage.atlas.office.as_ref()
        .map(|office| office.paws)
        .unwrap_or(if tabby { TABBY_PAWS } else { JINBAO_PAWS });
    samples.map(|sample| {
        let [width, height] = sample.size;
        let [x, y] = sample.origin;
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let at = 5.0 * row as f32 / (height - 1) as f32;
            let edge = (at.floor() as usize).min(4);
            let ((l0, r0), (l1, r1)) = (sample.edges[edge], sample.edges[edge + 1]);
            let left = egui::lerp(l0..=l1, at - edge as f32);
            let right = egui::lerp(r0..=r1, at - edge as f32);
            let wrist_fade = (row as f32 / 5.5).clamp(0.0, 1.0);
            for col in 0..width {
                let u = col as f32 + 0.5;
                let edge_fade = ((u - left).min(right - u) / 1.8).clamp(0.0, 1.0);
                let fade = edge_fade * wrist_fade;
                let offset = ((y + row) * FRAME_SIZE + x + col) * 4;
                pixels.extend(frame.pixels[offset..offset + 4].iter().map(|value| {
                    (f32::from(*value) * fade).round() as u8
                }));
            }
        }
        let art = ColorImage::from_rgba_premultiplied(sample.size, &pixels);
        painter.ctx().load_texture("office-front-paw", art, TextureOptions::LINEAR)
    })
}

fn paw_hit_radius(half_width: f32, scale: f32) -> f32 {
    (half_width * 0.78).max(7.0) * scale
}

type PawBands = [(Pos2, f32, f32); 6];

struct Forepaw {
    bands: PawBands,
    pose: PawPose,
    contact: Pos2,
    pressure: f32,
}

fn compress_toes(bands: &mut PawBands, pressure: f32) {
    // The fur spreads at the pad while the planted toe and shoulder stay put.
    let toe = bands[5].0;
    for (idx, (row, spread)) in bands[3..].iter_mut().zip([0.035_f32, 0.10, 0.075]).enumerate() {
        if idx < 2 {
            row.0 = row.0.lerp(toe, 0.16 * pressure);
        }
        row.2 *= 1.0 + spread * pressure;
    }
}

fn paw_bounds(paws: &[Forepaw; 2], scale: f32) -> Rect {
    let mut bounds = Rect::NOTHING;
    for paw in paws {
        for &(center, _, width) in &paw.bands {
            let diameter = 2.0 * paw_hit_radius(width, scale);
            bounds = bounds.union(Rect::from_center_size(center, Vec2::splat(diameter)));
        }
    }
    bounds
}

fn paws_contain(paws: &[Forepaw; 2], scale: f32, point: Pos2) -> bool {
    paws.iter().any(|paw| paw.bands.windows(2).any(|pair| {
        let (a, _, wa) = pair[0];
        let (b, _, wb) = pair[1];
        point_in_capsule(point, a, paw_hit_radius(wa, scale), b, paw_hit_radius(wb, scale))
    }))
}

fn point_in_capsule(point: Pos2, a: Pos2, ra: f32, b: Pos2, rb: f32) -> bool {
    let ab = b - a;
    let len_sq = ab.length_sq();
    let t = if len_sq > 1e-6 {
        ((point - a).dot(ab) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = a + ab * t;
    let radius = egui::lerp(ra..=rb, t);
    point.distance_sq(closest) <= radius * radius
}

fn paw_bands(
    index: usize,
    wrist: Pos2,
    contact: Pos2,
    scale: f32,
    pose: PawPose,
) -> [(Pos2, f32, f32); 6] {
    let toe = contact - Vec2::new(0.0, pose.lift * scale);
    let direction = (toe - wrist).normalized();
    let grip = pose.mouse_grip();
    // The foreleg comes out of the chest. Let the paw turn toward the mouse buttons at the wrist.
    let palm_axis = egui::lerp(direction..=Vec2::new(0.0, 1.0), 0.86 * grip).normalized();
    let end = toe + palm_axis * ((3.5 - 1.1 * grip) * scale);
    let start = wrist - direction * ((1.5 + 4.0 * grip) * scale);
    let pad_length = ((15.8 - 2.2 * pose.pressure - 2.8 * grip) * scale)
        .min(start.distance(end) * 0.65);
    let pad_root = end - palm_axis * pad_length;
    let side = if index == 0 { 1.0 } else { -1.0 };
    let across = Vec2::new(-direction.y, direction.x);
    let elbow = start.lerp(pad_root, 0.50)
        + across * side * (4.3 + 2.7 * grip + pose.lift * 0.38) * scale;
    let foreleg = |t| start.lerp(elbow, t).lerp(elbow.lerp(pad_root, t), t);
    [
        (start, 0.0, 11.5 + 1.3 * grip),
        (foreleg(0.32), 0.20, 11.7 + 0.9 * grip),
        (foreleg(0.67), 0.42, 10.5),
        (pad_root, 0.62, 11.2 - 1.6 * grip),
        (pad_root.lerp(end, 0.58), 0.82, 15.2 + pose.pressure - 2.8 * grip),
        (end, 1.0, 12.4 + pose.pressure - 4.4 * grip),
    ]
}

fn jinbao_paw_bands(
    index: usize,
    wrist: Pos2,
    contact: Pos2,
    scale: f32,
    pose: PawPose,
) -> [(Pos2, f32, f32); 6] {
    // The portrait ends at the back of the keyboard. Bring each leg out of the lower
    // flank here, even when the head dips or the striking paw lifts off a key.
    let side = if index == MOUSE_PAW { -1.0 } else { 1.0 };
    let root = wrist + Vec2::new(side * 8.5, -4.0) * scale;
    let toe = contact + Vec2::new(0.0, (3.6 - pose.lift) * scale);
    let palm_depth = ((11.0 - pose.pressure) * scale).min((toe.y - root.y) * 0.58);
    let palm_lean = ((toe.x - root.x) * 0.24).clamp(-3.8 * scale, 3.8 * scale);
    let pad = toe - Vec2::new(palm_lean, palm_depth);
    // Most of the sideways reach is in the forearm. The paw rolls gently onto the keys.
    let bend = Pos2::new(
        egui::lerp(root.x..=pad.x, 0.72) + side * 1.5 * scale,
        egui::lerp(root.y..=pad.y, 0.31),
    );
    let forearm = |t| root.lerp(bend, t).lerp(bend.lerp(pad, t), t);
    [
        (root, 0.0, 12.4),
        (forearm(0.34), 0.22, 11.2),
        (forearm(0.68), 0.42, 10.0),
        (pad, 0.62, 9.4),
        (pad.lerp(toe, 0.57), 0.83, 10.2 + 0.5 * pose.pressure),
        (toe, 1.0, 9.1),
    ]
}

// The curved foreleg leads into a short paw whose size stays close to its resting size.
fn paint_front_paw(
    painter: &Painter,
    texture: &TextureHandle,
    paw: &Forepaw,
    face_down: bool,
    scale: f32,
) {
    let bands = &paw.bands;
    let grip = paw.pose.mouse_grip();
    let pressure = paw.pressure;
    let shadow = (43.0 - 3.5 * paw.pose.lift).clamp(19.0, 43.0) + 55.0 * pressure;
    painter.add(Shape::ellipse_filled(
        paw.contact + Vec2::new(0.0, (2.1 - 0.6 * grip + 0.9 * pressure) * scale),
        Vec2::new(9.6 - 2.8 * grip - 1.1 * pressure, 3.3 - 0.9 * grip - 1.1 * pressure) * scale,
        Color32::from_black_alpha(shadow as u8),
    ));
    let mut mesh = Mesh::with_texture(texture.id());
    for (index, &(center, v, half_width)) in bands.iter().enumerate() {
        let before = bands[index.saturating_sub(1)].0;
        let after = bands[(index + 1).min(bands.len() - 1)].0;
        let tangent = (after - before).normalized();
        let (across, color) = if face_down {
            // Blend only the short overlap with the chest fur. The toes keep their
            // full texture contrast and still land at the input contact.
            let overlap = ((center.y - bands[0].0.y) / (7.0 * scale)).clamp(0.0, 1.0);
            let tint = Color32::WHITE.gamma_multiply(crate::ui::motion::smoothstep(overlap));
            (Vec2::new(-1.0, tangent.x * 0.26).normalized(), tint)
        } else {
            (Vec2::new(-tangent.y, tangent.x), Color32::WHITE)
        };
        let offset = across * half_width * scale;
        for (pos, u) in [(center + offset, 0.0), (center - offset, 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex { pos, uv: Pos2::new(u, v), color });
        }
        if index > 0 {
            let start = (index as u32 - 1) * 2;
            mesh.add_triangle(start, start + 1, start + 2);
            mesh.add_triangle(start + 1, start + 3, start + 2);
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::office_input::ActiveKey;
    use std::collections::HashSet;

    fn bounds(w: f32, h: f32) -> Rect { Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h)) }

    fn uploaded_color_image(output: &egui::FullOutput, texture: egui::TextureId) -> &ColorImage {
        let (_, delta) = output.textures_delta.set.iter().find(|(id, _)| *id == texture).unwrap();
        let egui::ImageData::Color(image) = &delta.image else {
            panic!("office artwork should upload as a color texture");
        };
        image.as_ref()
    }

    fn bow_progress_for_step(step: usize) -> f32 {
        (1..=100).map(|i| i as f32 / 100.0)
            .find(|&progress| (crate::pet::office::BOW_STEPS as f32 * crate::ui::motion::smoothstep(progress)).round() as usize == step)
            .unwrap()
    }

    #[test]
    fn office_petpack_uses_authored_head_frames_and_paw_pixels_after_switching() {
        use crate::config::AssetPaths;
        use crate::pet::behavior::Behavior;
        use crate::pet::jb6_book::Jb6Atlas;
        use crate::pet::office::BOW_STEPS;
        use crate::app::petpacks::PetPackLoader;
        use crate::pet::petpack::{load_petpack_from_dir, resolve_active_assets, MANIFEST_FILE};
        use image::{Rgba, RgbaImage};
        use serde_json::json;
        use std::fs;
        use std::time::Duration;

        let pack = std::env::temp_dir().join(format!("peeko-office-pack-{}.petpack", std::process::id()));
        let keys = pack.join("keys");
        let office = pack.join("office");
        fs::create_dir_all(&keys).unwrap();
        fs::create_dir_all(&office).unwrap();

        let mut seated = RgbaImage::new(FRAME_SIZE as u32, FRAME_SIZE as u32);
        for (origin, size, color) in [(16, 9, [240, 60, 30, 255]), (32, 11, [60, 240, 30, 255])] {
            for y in 7..19 {
                for x in origin..origin + size {
                    seated.put_pixel(x, y, Rgba(color));
                }
            }
        }
        for name in ["frontsit", "sleep", "walk", "settle", "stretch", "groom", "crouch", "play", "roll", "eat"] {
            seated.save(keys.join(format!("{name}-00.png"))).unwrap();
        }
        RgbaImage::from_pixel(8, 8, Rgba([255; 4])).save(pack.join("props.png")).unwrap();

        let mut strip = RgbaImage::new((FRAME_SIZE * BOW_STEPS) as u32, FRAME_SIZE as u32);
        let bow_eyes = std::array::from_fn::<_, BOW_STEPS, _>(|index| {
            let offset = FRAME_SIZE * index;
            strip.put_pixel((offset + 120) as u32, 60, Rgba([30 + index as u8, 120, 190, 255]));
            [[100.0, 70.0 + index as f32], [150.0, 75.0 + index as f32]]
        });
        strip.save(office.join("bow.png")).unwrap();

        let manifest_path = pack.join(MANIFEST_FILE);
        let mut manifest = json!({ "id": "office-fixture", "office_file": "office/office.json" });
        fs::write(&manifest_path, manifest.to_string()).unwrap();
        let calibration_path = office.join("office.json");
        let calibration = json!({
            "bow_file": "bow.png",
            "face_anchor_x": 125,
            "neck_cutoff_y": 159,
            "scene_scale": 0.85,
            "upright_eyes": [[100, 66], [150, 71]],
            "frames": bow_eyes.map(|eyes| json!({"eyes": eyes})),
            "paws": [
                { "origin": [16, 7], "size": [9, 12], "edges": [[1, 8], [1, 8], [1, 8], [1, 8], [1, 8], [1, 8]] },
                { "origin": [32, 7], "size": [11, 12], "edges": [[1, 10], [1, 10], [1, 10], [1, 10], [1, 10], [1, 10]] }
            ]
        });
        fs::write(&calibration_path, calibration.to_string()).unwrap();

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut loader = PetPackLoader::default();
        let load = |loader: &mut PetPackLoader, dir: String| {
            loader.request(dir, &ctx);
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(result) = loader.poll(&ctx) {
                    return result.unwrap().atlas;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        };

        let settings = Settings { active_petpack_dir: pack.to_string_lossy().into_owned(), ..Default::default() };
        let startup = resolve_active_assets(&settings.active_petpack_dir).unwrap();
        let startup_atlas = Jb6Atlas::load(&startup).unwrap();
        assert!(startup_atlas.office.is_some());
        assert_eq!(startup_atlas.office_scene_scale(), 0.85);

        let builtin = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
        let behavior = Behavior::new(1, settings.profile.personality);
        let mut stage = StageEvaluator::new(builtin, behavior);
        let mut desk = OfficeDesk::default();
        let builtin_settings = Settings::default();
        desk.prepare_bow(&ctx, &stage, &builtin_settings);
        let builtin_texture = desk.bow.as_ref().unwrap().frame(1.0).unwrap().texture.id();

        stage.reload_atlas(load(&mut loader, settings.active_petpack_dir.clone()));
        desk.invalidate_paw_texture();
        assert!(desk.bow.is_none() && desk.paw_textures.is_none());
        let area = bounds(800.0, 600.0);
        let layout = DeskLayout::fit(area, 400.0, 400.0, stage.atlas.office_scene_scale()).unwrap();
        assert!((layout.cat_scale() - 0.85).abs() < 0.001);
        let mut frame_textures = Vec::new();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            desk.prepare_bow(ctx, &stage, &settings);
            let upright = desk.head(layout, &stage, &settings);
            assert_eq!(upright.eyes, Some([[100.0, 66.0], [150.0, 71.0]]));
            assert_eq!(upright.texture, None);
            assert!((upright.rect.width() - 320.0 * 0.85).abs() < 0.001);
            assert!((upright.clip().height() / upright.rect.height() - 80.0 / 128.0).abs() < 0.001);
            let expected_x = layout.project(PET_CENTER_X, 0.0).x - upright.rect.width() * 125.0 / FRAME_SIZE as f32;
            assert!((upright.rect.left() - expected_x).abs() < 0.001);
            for (index, eyes) in bow_eyes.into_iter().enumerate() {
                desk.head_dip = bow_progress_for_step(index + 1);
                let head = desk.head(layout, &stage, &settings);
                let texture = head.texture.unwrap();
                assert_ne!(texture, builtin_texture);
                assert_eq!(head.eyes, Some(eyes));
                assert_eq!(head.rect, upright.rect);
                frame_textures.push(texture);
            }
            assert_eq!(frame_textures.iter().collect::<HashSet<_>>().len(), BOW_STEPS);
            let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area);
            desk.paint(&painter, layout, &stage, &settings, false);
        });
        for (index, texture) in frame_textures.into_iter().enumerate() {
            assert_eq!(
                uploaded_color_image(&output, texture).pixels[60 * FRAME_SIZE + 120],
                rgb(30 + index as u8, 120, 190),
            );
        }
        let paw_ids = desk.paw_textures.as_ref().unwrap().each_ref().map(TextureHandle::id);
        for (index, [r, g, b]) in [[240, 60, 30], [60, 240, 30]].into_iter().enumerate() {
            let paw = uploaded_color_image(&output, paw_ids[index]);
            let width = [9, 11][index];
            assert_eq!(paw.size, [width, 12]);
            assert_eq!(paw.pixels[11 * width], Color32::TRANSPARENT);
            assert_eq!(paw.pixels[11 * width + width / 2], rgb(r, g, b));
        }

        let mut legacy = calibration.clone();
        legacy.as_object_mut().unwrap().remove("scene_scale");
        fs::write(&calibration_path, legacy.to_string()).unwrap();
        let legacy_atlas = load(&mut loader, settings.active_petpack_dir.clone());
        assert!(legacy_atlas.office.is_some());
        assert_eq!(legacy_atlas.office_scene_scale(), 1.0);

        let mut bad = calibration.clone();
        bad["paws"][0]["size"] = json!([9, 0]);
        fs::write(&calibration_path, bad.to_string()).unwrap();
        let malformed = load(&mut loader, settings.active_petpack_dir.clone());
        assert!(malformed.office.is_none());
        assert!(malformed.clips.contains_key("frontsit"));

        let mut bad = calibration.clone();
        bad["bow_file"] = json!("missing.png");
        fs::write(&calibration_path, bad.to_string()).unwrap();
        let (_, assets) = load_petpack_from_dir(&pack).unwrap();
        assert!(Jb6Atlas::load(&assets).unwrap().office.is_none());

        let mut bad = calibration.clone();
        bad["bow_file"] = json!("../office/bow.png");
        fs::write(&calibration_path, bad.to_string()).unwrap();
        assert!(Jb6Atlas::load(&assets).unwrap().office.is_none());

        manifest["office_file"] = json!(calibration_path);
        fs::write(&manifest_path, manifest.to_string()).unwrap();
        assert!(load_petpack_from_dir(&pack).is_err());

        stage.reload_atlas(load(&mut loader, String::new()));
        desk.invalidate_paw_texture();
        desk.prepare_bow(&ctx, &stage, &builtin_settings);
        assert!(desk.paw_textures.is_none());
        let jinbao = desk.bow.as_ref().unwrap();
        assert_eq!(jinbao.last_visible_row, 72);
        assert_eq!(jinbao.upright_eyes[0], [110.03, 100.80]);

        desk.invalidate_paw_texture();
        let tabby = Settings { active_petpack_dir: "orange-tabby-real-walk.petpack".into(), ..builtin_settings };
        desk.prepare_bow(&ctx, &stage, &tabby);
        let tabby = desk.bow.as_ref().unwrap();
        assert_eq!(tabby.last_visible_row, 84);
        assert_eq!(tabby.upright_eyes, [[133.0, 142.0], [151.0, 148.0]]);
        fs::remove_dir_all(&pack).unwrap();
    }

    #[test]
    #[ignore = "set PEEKO_TEST_OFFICE_PACK to the assembled petpack directory"]
    fn office_selected_pack_smoke() {
        use crate::pet::behavior::Behavior;
        use crate::pet::jb6_book::Jb6Atlas;
        use crate::pet::office::BOW_STEPS;
        use crate::app::petpacks::PetPackLoader;
        use crate::pet::petpack::resolve_active_assets;

        let active_petpack_dir = std::env::var("PEEKO_TEST_OFFICE_PACK")
            .expect("provide the installed or assembled .petpack path");
        let settings = Settings { active_petpack_dir, ..Default::default() };
        let paths = resolve_active_assets(&settings.active_petpack_dir).unwrap();
        let atlas = Jb6Atlas::load(&paths).unwrap();
        assert!(atlas.office.is_some(), "selected pack has no usable authored office art");
        let mut stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
        let office = stage.atlas.office.as_ref().unwrap();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut desk = OfficeDesk::default();
        let area = bounds(800.0, 600.0);
        let layout = DeskLayout::fit(area, 400.0, 400.0, office.scene_scale).unwrap();
        let mut textures = Vec::new();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            desk.prepare_bow(ctx, &stage, &settings);
            assert_eq!(desk.head(layout, &stage, &settings).eyes, Some(office.upright_eyes));
            for frame in 1..=BOW_STEPS {
                desk.head_dip = bow_progress_for_step(frame);
                let head = desk.head(layout, &stage, &settings);
                assert_eq!(head.eyes, Some(office.bow_eyes[frame - 1]));
                textures.push(head.texture.unwrap());
            }
            let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area);
            desk.paint(&painter, layout, &stage, &settings, false);
        });
        let mut frame_pixels = HashSet::new();
        let tile = FRAME_SIZE as u32;
        for (index, texture) in textures.iter().enumerate() {
            let rgba = image::imageops::crop_imm(&office.strip, tile * index as u32, 0, tile, tile).to_image();
            let expected = CroppedProp::from_rgba(rgba);
            let expected = ColorImage::from_rgba_premultiplied([FRAME_SIZE, FRAME_SIZE], &expected.rgba_premul);
            let rendered = uploaded_color_image(&output, *texture);
            assert!(rendered == &expected, "uploaded bow texture for frame {} differs from the package", index + 1);
            frame_pixels.insert(rendered.pixels.as_slice());
        }
        assert_eq!(frame_pixels.len(), BOW_STEPS);
        for (paw, sample) in desk.paw_textures.as_ref().unwrap().iter().zip(office.paws) {
            let rendered = uploaded_color_image(&output, paw.id());
            assert_eq!(rendered.size, sample.size);
            assert!(rendered.pixels.iter().any(|pixel| pixel.a() > 180));
        }
        println!(
            "{}: {} distinct bow textures and paw sizes {:?}; neck cutoff row {}.",
            settings.active_petpack_dir,
            textures.len(),
            office.paws.map(|paw| paw.size),
            office.last_visible_row,
        );

        let mut loader = PetPackLoader::default();
        loader.request(String::new(), &ctx);
        let deadline = Instant::now() + std::time::Duration::from_secs(20);
        let builtin = loop {
            if let Some(loaded) = loader.poll(&ctx) {
                break loaded.unwrap().atlas;
            }
            assert!(Instant::now() < deadline, "builtin pack reload timed out");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        stage.reload_atlas(builtin);
        desk.invalidate_paw_texture();
        assert!(stage.atlas.office.is_none() && desk.bow.is_none() && desk.paw_textures.is_none());
        desk.prepare_bow(&ctx, &stage, &Settings::default());
        let head = desk.bow.as_ref().unwrap();
        assert_eq!(head.last_visible_row, 72);
        assert!(!textures.contains(&head.frame(1.0).unwrap().texture.id()));
        println!("Builtin atlas restored and the previous head and paw caches discarded.");
    }

    #[test]
    fn office_desk_fits_edges_and_projects_every_key() {
        for (width, height) in [(314.0, 300.0), (225.0, 252.0)] {
            for x in [50.0, width - 50.0] {
                let scene = bounds(width, height);
                let layout = DeskLayout::fit(scene, x, height - 6.0, 1.0).unwrap();
                assert!(scene.contains_rect(layout.keyboard));
                assert!(scene.contains_rect(layout.mouse));
                assert!(!layout.keyboard.intersects(layout.mouse.expand(2.0)));
                assert!(!layout.keyboard_contains(layout.keyboard.left_top()));
                let rear_width = layout.project(BOARD_W, 0.0).x - layout.project(0.0, 0.0).x;
                assert!(rear_width < layout.keyboard.width() * 0.90);
                assert!(layout.mouse.right() < layout.keyboard.left());
                assert!(layout.mouse.top() > layout.keyboard.top());
                assert!(layout.mouse.bottom() < layout.keyboard.bottom());
                let mut codes = HashSet::new();
                for key in KEYS {
                    assert!(codes.insert(key.code), "duplicate key {}", key.label);
                    let center = layout.cap(*key).center();
                    assert!(layout.keyboard_contains(layout.project(center.x, center.y)));
                    assert!(KEYS.iter().filter(|other| other.code != key.code)
                        .all(|other| !layout.cap(*key).intersects(layout.cap(*other))), "overlap at {}", key.label);
                    if key.code != 0 {
                        let input = OfficeFrame {
                            keys: vec![ActiveKey { code: key.code, pressed_at: Instant::now(), held: true }],
                            ..Default::default()
                        };
                        let index = key.typing_paw();
                        let mut desk = OfficeDesk { input, ..Default::default() };
                        for _ in 0..8 {
                            desk.advance(layout, 1.0 / 60.0, false);
                            let pose = desk.paws[index].pose.unwrap();
                            let (wrist, contact) = layout.paw_placement(index, pose, desk.body_x);
                            let toe = contact - Vec2::new(0.0, pose.lift * layout.cat_scale());
                            assert!(wrist.distance(toe) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                        }
                        let paw = desk.paws[index];
                        assert!(matches!(paw.strike, Some(Strike::Key(_, code)) if code == key.code));
                        let (_, landing) = layout.paw_placement(index, paw.pose.unwrap(), desk.body_x);
                        let cap_center = layout.project(center.x, center.y) - Vec2::new(0.0, PRESSED_CAP_LIFT * layout.scale);
                        assert!(landing.distance(cap_center) < 0.40, "{}: {landing:?} vs {cap_center:?}", key.label);
                        assert!(scene.contains(landing));
                    }
                }
                assert_eq!(codes.len(), 100);
            }
        }
    }

    #[test]
    fn office_private_mode_keeps_keyboard_contacts_quiet() {
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
        let mut input = OfficeFrame {
            keys: vec![ActiveKey { code: NUM_ENTER, pressed_at: Instant::now(), held: true }],
            pointer_active: true, ..Default::default()
        };
        assert!(matches!(reach_targets(layout, &input, false)[0].unwrap().strike, Strike::Key(_, NUM_ENTER)));
        input.private_input = true;
        let targets = reach_targets(layout, &input, false);
        assert!(targets[1 - MOUSE_PAW].is_none());
        assert_eq!(targets[MOUSE_PAW].unwrap().strike, Strike::MoveMouse);
        let mut desk = OfficeDesk::default();
        input.pointer_active = false;
        input.private_input = false;
        desk.set_input(input);
        desk.advance(layout, 0.01, false);
        assert!(desk.paws.iter().any(|paw| paw.committed_key.is_some()));
        desk.input.private_input = true;
        desk.advance(layout, 0.01, false);
        assert!(desk.paws.iter().all(|paw| paw.committed_key.is_none()));
        assert_eq!(desk.contacted_keys(layout), [None; 2]);
    }

    #[test]
    fn office_devices_face_the_cat_and_physical_key_sides_follow_the_turn() {
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 250.0, 270.0, 1.0).unwrap();
        let cap = |code| layout.cap(*KEYS.iter().find(|key| key.code == code).unwrap()).center();
        assert!((layout.keyboard.width() - BOARD_W * DESK_SCALE).abs() < 0.01);
        assert!((layout.cat_scale() - 1.0).abs() < 0.01);
        assert!(layout.mouse.right() < layout.keyboard.left());
        assert!(cap(0x20).y < cap(0x1b).y, "spacebar faces the cat");
        assert!(cap(NUM_ENTER).x < cap(b'J').x, "numpad turned along with the letters");
        assert!(cap(0xba).x < PET_CENTER_X && cap(b'J').x > PET_CENTER_X);
        let button = Rect::from_min_size(Pos2::new(1.8, 2.0), Vec2::new(8.8, 12.0));
        let mouse = Vec2::new(22.0, 30.0);
        let turned = turn_device_rect(button, mouse);
        assert!(turned.center().x > mouse.x * 0.5 && turned.center().y > mouse.y * 0.5);
    }

    #[test]
    fn office_left_letter_rows_share_keystrokes_between_both_paws() {
        let now = Instant::now();
        for scene_scale in [1.0, 0.85] {
            for x in [50.0, 157.0, 264.0] {
                let layout = DeskLayout::fit(bounds(314.0, 300.0), x, 260.0, scene_scale).unwrap();
                for [screen_left, screen_right] in [[b'E', b'W'], [b'D', b'S'], [b'C', b'X']] {
                    let mut desk = OfficeDesk::default();
                    desk.set_input(OfficeFrame {
                        keys: [screen_left, screen_right].map(|code| ActiveKey {
                            code, pressed_at: now, held: true,
                        }).into(),
                        ..Default::default()
                    });
                    for _ in 0..10 {
                        desk.advance(layout, 1.0 / 60.0, false);
                    }

                    for (index, code) in [screen_left, screen_right].into_iter().enumerate() {
                        let paw = desk.paws[index];
                        assert_eq!(paw.strike, Some(Strike::Key(now, code)));
                        let (wrist, contact) = layout.paw_placement(index, paw.pose.unwrap(), desk.body_x);
                        let cap = layout.cap(*office_key(code).unwrap()).center();
                        let target = layout.project(cap.x, cap.y) - Vec2::new(0.0, PRESSED_CAP_LIFT * layout.scale);
                        assert!(contact.distance(target) < 0.4, "{code}: {contact:?} vs {target:?}");
                        assert!(wrist.distance(contact) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                    }
                }
            }
        }
    }

    #[test]
    fn office_paw_taps_again_when_switching_keys_without_releasing() {
        let mut motion = PawMotion::default();
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 250.0, 270.0, 1.0).unwrap();
        let home = DeskLayout::paw_home(0);
        let now = Instant::now();
        let key_contact = |code| {
            let input = OfficeFrame {
                keys: vec![ActiveKey { code, pressed_at: now, held: true }],
                ..Default::default()
            };
            reach_targets(layout, &input, false)[0].unwrap()
        };
        let d = key_contact(b'D');
        let e = key_contact(b'E');
        let initial = motion.step(Some(d), home, 1.0 / 60.0, false).0;
        assert!(initial.lift > 1.0 && initial.point != d.point);
        let settled = motion.step(Some(d), home, 0.12, false);
        assert_eq!(settled.0.point, d.point);
        assert_eq!(settled.0.pressure, 1.0);
        assert!(!settled.1);
        let retap = motion.step(Some(e), home, 1.0 / 60.0, false).0;
        assert!(retap.lift > 1.0 && retap.point != e.point);
        assert!(retap.pressure < settled.0.pressure);
        let reduced_motion = motion.step(Some(e), home, 0.001, true);
        assert_eq!(reduced_motion.0.point, e.point);
        assert_eq!(reduced_motion.0.lift, 0.0);
        let release = motion.step(None, home, 0.15, false);
        assert_eq!(release.0.point, home);
        assert_eq!(release.0.pressure, 0.0);
    }

    #[test]
    fn office_mouse_paw_follows_motion_and_lands_on_each_control() {
        for width in [225.0, 314.0] {
            for x in [50.0, width - 50.0] {
                let layout = DeskLayout::fit(bounds(width, 300.0), x, 260.0, 1.0).unwrap();
                let mut desk = OfficeDesk::default();
                let mut last_point = layout.to_screen(DeskLayout::paw_home(MOUSE_PAW));
                for (motion, buttons, wheel, strike) in [
                    ([1.0, -1.0], [false; 3], 0, Strike::MoveMouse),
                    ([-1.0, 1.0], [false; 3], 0, Strike::MoveMouse),
                    ([0.0; 2], [true, false, false], 0, Strike::ClickMouse(0)),
                    ([0.0; 2], [false, true, false], 0, Strike::ClickMouse(1)),
                    ([0.0; 2], [false, false, true], 0, Strike::ClickMouse(2)),
                    ([0.0; 2], [false; 3], 1, Strike::ScrollMouse(1)),
                    ([0.0; 2], [false; 3], -1, Strike::ScrollMouse(-1)),
                ] {
                    desk.input = OfficeFrame { pointer_active: true, mouse_motion: motion,
                        mouse_buttons: buttons, wheel, ..Default::default() };
                    let mouse = MousePose::new(layout, &desk.input);
                    let control = match strike {
                        Strike::ClickMouse(0 | 1) => mouse.button(usize::from(buttons[1]), true),
                        Strike::ClickMouse(2) | Strike::ScrollMouse(_) => mouse.wheel(wheel),
                        _ => mouse.body,
                    };
                    for _ in 0..14 {
                        desk.advance(layout, 1.0 / 60.0, false);
                        let pose = desk.paws[MOUSE_PAW].pose.unwrap();
                        let (wrist, contact) = layout.paw_placement(MOUSE_PAW, pose, desk.body_x);
                        let toe = contact - Vec2::new(0.0, pose.lift * layout.cat_scale());
                        assert!(wrist.distance(toe) <= MAX_PAW_REACH * layout.cat_scale() + 0.01);
                    }
                    let paw = desk.paws[MOUSE_PAW];
                    assert_eq!(paw.strike, Some(strike));
                    let pose = paw.pose.unwrap();
                    let (wrist, landing) = layout.paw_placement(MOUSE_PAW, pose, desk.body_x);
                    assert!(control.contains(landing), "{strike:?} missed {control:?}: {landing:?}");
                    assert!(wrist.distance(landing) < (MOUSE_REACH + 2.0) * layout.cat_scale());
                    assert!(landing.distance(last_point) > 0.5);
                    last_point = landing;
                    assert_eq!(desk.paws[1 - MOUSE_PAW].strike, None);
                }
                desk.input = OfficeFrame::default();
                for _ in 0..14 { desk.advance(layout, 1.0 / 60.0, false); }
                assert_eq!(desk.body_x, 0.0);
                assert_eq!(desk.paws[MOUSE_PAW].pose.unwrap().point, DeskLayout::paw_home(MOUSE_PAW));
            }
        }
    }

    #[test]
    fn office_mouse_paw_waits_for_a_new_mouse_event_after_typing() {
        use std::time::Duration;

        let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
        let mut desk = OfficeDesk::default();
        let first_move = Instant::now();
        let typed_at = first_move + Duration::from_millis(60);
        let next_click = typed_at + Duration::from_millis(30);
        desk.set_input(OfficeFrame {
            mouse_activity_at: Some(first_move), pointer_active: true,
            mouse_motion: [0.7, 0.3], ..Default::default()
        });
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));

        desk.set_input(OfficeFrame { mouse_activity_at: Some(first_move), ..Default::default() });
        for _ in 0..80 {
            assert!(!desk.advance(layout, 0.1, true), "a resting grip must not keep repainting");
            assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));
        }

        // A key on the other side of the board still frees the mouse paw for typing.
        desk.set_input(OfficeFrame {
            keys: vec![ActiveKey { code: b'Q', pressed_at: typed_at, held: true }],
            mouse_activity_at: Some(first_move), pointer_active: true,
            mouse_buttons: [true, false, false], ..Default::default()
        });
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[1 - MOUSE_PAW].strike, Some(Strike::Key(typed_at, b'Q')));
        assert_eq!(desk.paws[MOUSE_PAW].strike, None);

        // Privacy clears live keys but must not bring back a mouse event already yielded.
        desk.reset_motion();
        desk.set_input(OfficeFrame {
            private_input: true, mouse_activity_at: Some(first_move), pointer_active: true,
            ..Default::default()
        });
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[MOUSE_PAW].strike, None);

        desk.set_input(OfficeFrame {
            keys: vec![ActiveKey { code: 0xa2, pressed_at: typed_at, held: true }],
            mouse_activity_at: Some(next_click), pointer_active: true,
            mouse_buttons: [true, false, false], ..Default::default()
        });
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::ClickMouse(0)));
        desk.set_input(OfficeFrame {
            keys: vec![ActiveKey { code: 0xa2, pressed_at: typed_at, held: true }],
            mouse_activity_at: Some(next_click), ..Default::default()
        });
        desk.advance(layout, 0.04, false);
        let grip = desk.paws[MOUSE_PAW].pose.unwrap();
        assert_eq!(grip.lift, 0.0, "the paw slides back to rest on the mouse");
        let (_, contact) = layout.paw_placement(MOUSE_PAW, grip, desk.body_x);
        assert!(MousePose::new(layout, &desk.input).body.contains(contact));
        assert!(!desk.advance(layout, 0.01, true));
        assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::MoveMouse));
    }

    #[test]
    fn office_mouse_and_far_key_do_not_overextend_the_paws() {
        let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
        let now = Instant::now();
        let mut desk = OfficeDesk::default();
        desk.input = OfficeFrame {
            keys: vec![ActiveKey { code: 0x70, pressed_at: now, held: true }], // F1 is at the opposite end.
            mouse_buttons: [true, false, false], pointer_active: true, ..Default::default()
        };
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[MOUSE_PAW].strike, Some(Strike::ClickMouse(0)));
        assert_eq!(desk.paws[1 - MOUSE_PAW].strike, None);
        assert_eq!(desk.contacted_keys(layout), [None; 2], "a key outside both paws' reach only lights");
        assert!(desk.body_x < 0.0);

        desk.input.mouse_buttons = [false; 3];
        desk.input.pointer_active = false;
        desk.advance(layout, 0.01, true);
        assert_eq!(desk.paws[MOUSE_PAW].strike, None);
        assert_eq!(desk.paws[1 - MOUSE_PAW].strike, Some(Strike::Key(now, 0x70)));
        assert!(desk.body_x > 0.0);
        assert_eq!(desk.contacted_keys(layout)[1 - MOUSE_PAW], Some(0x70));
    }

    #[test]
    fn a_short_tap_lights_first_and_lands_once_even_if_already_released() {
        let now = Instant::now();
        for scale in [0.7, 1.0, 1.25] {
            let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, scale).unwrap();
            let mut desk = OfficeDesk::default();
            let side = office_key(b'J').unwrap().typing_paw();
            desk.input.keys.push(ActiveKey { code: b'J', pressed_at: now, held: false });
            desk.advance(layout, 0.25, false);
            assert_eq!(desk.contacted_keys(layout), [None; 2], "the first repaint can follow a long idle");
            let mut pressures = Vec::new();
            for _ in 0..18 {
                desk.advance(layout, 0.01, false);
                if desk.contacted_keys(layout)[side] == Some(b'J') {
                    let pose = desk.paw_pose(side);
                    let key = layout.cap(*office_key(b'J').unwrap()).center();
                    let (_, toe) = layout.paw_placement(side, pose, desk.body_x);
                    assert!(toe.distance(layout.project(key.x, key.y)) < layout.scale * 0.4);
                    pressures.push(desk.key_pressure(side, layout));
                }
            }
            assert!(pressures.len() >= 2 && pressures.last().copied().unwrap() > 0.99);
            assert!(pressures.windows(2).all(|pair| pair[0] <= pair[1]));
            assert_eq!(desk.contacted_keys(layout), [None; 2], "old key light cannot start another tap");
            assert_eq!(desk.paws[side].strike, None);
        }
    }

    #[test]
    fn a_busy_paw_finishes_one_stroke_then_uses_only_the_latest_held_key() {
        let now = Instant::now();
        let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, 1.0).unwrap();
        let mut desk = OfficeDesk::default();
        let side = office_key(b'J').unwrap().typing_paw();
        for (offset, code) in [b'J', b'I', b'K'].into_iter().enumerate() {
            desk.input.keys.push(ActiveKey {
                code, pressed_at: now + std::time::Duration::from_millis(10 * offset as u64), held: true,
            });
            desk.advance(layout, 0.01, false);
            assert_eq!(desk.paws[side].strike, Some(Strike::Key(now, b'J')));
            assert_eq!(desk.contacted_keys(layout)[side], None);
        }
        let mut landings = Vec::new();
        for _ in 0..30 {
            desk.advance(layout, 0.01, false);
            if let Some(code) = desk.contacted_keys(layout)[side] {
                if landings.last() != Some(&code) { landings.push(code); }
            }
        }
        assert_eq!(landings, [b'J', b'K']);
        for key in &mut desk.input.keys { key.held = false; }
        desk.input.keys.pop();
        for _ in 0..18 {
            desk.advance(layout, 0.01, false);
            assert_eq!(desk.contacted_keys(layout)[side], None, "superseded keys must not replay");
        }
    }

    #[test]
    fn office_jinbao_short_first_key_finishes_the_reach_from_the_mouse() {
        let layout = DeskLayout::fit(bounds(470.0, 340.0), 220.0, 290.0, 1.0).unwrap();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut desk = OfficeDesk {
            bow: OfficeBow::load(&ctx, None, &Settings::default()), ..Default::default()
        };
        assert!(desk.jinbao_art());
        let dt = 1.0 / 120.0;
        for code in [b'D', b'A', 0x70] {
            desk.reset_motion();
            desk.set_input(OfficeFrame::default());
            for _ in 0..75 { desk.advance(layout, dt, false); }
            assert!(desk.paw_pose(MOUSE_PAW).point.x < 0.0);
            let side = office_key(code).unwrap().typing_paw();
            desk.input.keys.push(ActiveKey { code, pressed_at: Instant::now(), held: true });
            let mut landed = false;
            for frame in 0..60 {
                if frame == 4 { desk.input.keys[0].held = false; }
                if frame == 18 { desk.input.keys.clear(); }
                desk.advance(layout, dt, false);
                landed |= desk.contacted_keys(layout)[side] == Some(code) && desk.key_pressure(side, layout) > 0.99;
            }
            assert!(landed, "a released first key must finish its one long reach: {code}");
            assert!(desk.paws[side].committed_key.is_none());
        }
    }

    #[test]
    fn nearby_keys_keep_the_chest_planted_and_only_the_reaching_shoulder_advances() {
        let now = Instant::now();
        let layout = DeskLayout::fit(bounds(500.0, 400.0), 250.0, 300.0, 1.0).unwrap();
        let mut desk = OfficeDesk::default();
        desk.input.keys.push(ActiveKey { code: b'D', pressed_at: now, held: true });
        for _ in 0..18 { desk.advance(layout, 0.01, false); }
        let planted = desk.body_x;
        let old_contact = desk.paw_pose(office_key(b'D').unwrap().typing_paw()).point;
        desk.input.keys[0] = ActiveKey {
            code: b'F', pressed_at: now + std::time::Duration::from_millis(180), held: true,
        };
        for _ in 0..18 {
            desk.advance(layout, 0.01, false);
            assert!((desk.body_x - planted).abs() < 0.1);
        }
        let side = office_key(b'F').unwrap().typing_paw();
        assert_ne!(desk.paw_pose(side).point, old_contact);
        let root = DeskLayout::paw_wrist(side);
        let foreleg = |distance: f32| PawPose {
            point: root + Vec2::new(distance, 12.0), extension: 1.0, pressure: 0.0, lift: 0.0,
        };
        let (near, _) = layout.paw_placement(side, foreleg(18.0), 0.0);
        let (far, _) = layout.paw_placement(side, foreleg(85.0), 0.0);
        assert_eq!(near, layout.to_screen(root));
        assert!((far.y - near.y - SHOULDER_FORWARD * layout.cat_scale()).abs() < 0.01);
        let other = 1 - side;
        let (resting, _) = layout.paw_placement(other, PawPose::rest(DeskLayout::paw_home(other)), 0.0);
        assert_eq!(resting, layout.to_screen(DeskLayout::paw_wrist(other)));
    }

    #[test]
    fn office_native_bounds_cover_the_mouse_and_keyboard() {
        let x = 600.0;
        for scene_scale in [1.0, 0.85] {
            let props = world_bounds(x, scene_scale);
            let padded = Rect::from_min_max(
                props.min - Vec2::new(4.0, HEAD_CLEARANCE * scene_scale + 4.0),
                props.max + Vec2::splat(4.0),
            );
            let layout = DeskLayout::fit(padded, x, WORLD_GROUND_Y, scene_scale).unwrap();
            assert!((layout.cat_scale() - scene_scale).abs() < 0.01);
            assert!((props.left() - layout.mouse.left()).abs() < 0.01);
            assert!((props.right() - layout.keyboard.right()).abs() < 0.01);
            assert!((props.bottom() - layout.keyboard.bottom()).abs() < 0.01);
            assert!(layout.keyboard_contains(layout.keyboard.center()));
            assert!(layout.mouse_contains(layout.mouse.center()));
            assert!(!layout.keyboard_contains(layout.keyboard.left_top()));
            assert!(!layout.contains(layout.keyboard.left_center().lerp(layout.mouse.right_center(), 0.5)));
        }
    }

    #[test]
    fn office_typing_head_eases_in_and_bridges_short_pauses() {
        let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
        let mut desk = OfficeDesk::default();
        let now = Instant::now();
        let dt = 1.0 / 60.0;
        desk.input.keys.push(ActiveKey { code: b'D', pressed_at: now, held: true });
        assert!(desk.advance(layout, 0.1, false));
        assert!(desk.head_dip > 0.0 && desk.head_dip <= dt / HEAD_LOWER_SECS,
            "the head must ease in even after a long idle frame");
        for _ in 0..14 { desk.advance(layout, dt, false); }
        assert_eq!(desk.head_dip, 1.0);
        assert!(!desk.advance(layout, dt, false), "a settled held key needs no continuous repaint");

        for (i, code) in [b'J', b'R', b'K'].into_iter().enumerate() {
            desk.input.keys.clear();
            for _ in 0..10 { assert!(desk.advance(layout, dt, false)); }
            assert_eq!(desk.head_dip, 1.0, "brief gaps must not raise the head");
            let pressed_at = now + std::time::Duration::from_millis(180 * (i as u64 + 1));
            desk.input.keys.push(ActiveKey { code, pressed_at, held: false });
            desk.advance(layout, dt, false);
            assert_eq!(desk.head_dip, 1.0);
        }

        // The input monitor still paints this released key for a few frames.
        for _ in 0..8 { desk.advance(layout, dt, false); }
        desk.input.keys.clear();
        for _ in 0..14 { desk.advance(layout, dt, false); }
        assert_eq!(desk.head_dip, 1.0, "at 367 ms the forepaws can settle before the eyes lift");
        for _ in 0..4 { desk.advance(layout, dt, false); }
        assert!(desk.head_dip > 0.0 && desk.head_dip < 1.0, "release eases upward");
        for _ in 0..32 { desk.advance(layout, dt, false); }
        assert_eq!(desk.head_dip, 0.0);
        assert!(!desk.advance(layout, dt, false));
    }

    #[test]
    fn office_pressed_toes_spread_at_the_pad_without_sliding_the_contact() {
        let wrist = Pos2::new(78.0, 65.0);
        let contact = Pos2::new(94.0, 106.0);
        let resting = jinbao_paw_bands(1, wrist, contact, 1.0, PawPose::rest(contact));
        let mut pressed = resting;
        compress_toes(&mut pressed, 0.0);
        assert_eq!(pressed, resting);
        compress_toes(&mut pressed, 1.0);
        assert_eq!(pressed[..3], resting[..3]);
        assert_eq!(pressed[5].0, resting[5].0);
        assert!(pressed[3].0.distance(contact) < resting[3].0.distance(contact));
        assert!(pressed[4].2 > resting[4].2 * 1.05);
    }

    #[test]
    fn office_typing_head_respects_private_input_and_reduced_motion() {
        let layout = DeskLayout::fit(bounds(314.0, 300.0), 180.0, 260.0, 1.0).unwrap();
        let mut desk = OfficeDesk::default();
        desk.input.pointer_active = true;
        desk.input.mouse_buttons[0] = true;
        desk.advance(layout, 0.1, false);
        assert_eq!(desk.head_dip, 0.0);

        desk.input.keys.push(ActiveKey { code: b'D', pressed_at: Instant::now(), held: true });
        desk.input.private_input = true;
        desk.advance(layout, 0.1, false);
        assert_eq!(desk.head_dip, 0.0);
        desk.input.private_input = false;
        desk.advance(layout, 0.1, false);
        let dipped = desk.head_dip;
        assert!(dipped > 0.0, "keyboard feedback still dips while clicking the mouse");
        desk.input.private_input = true;
        desk.advance(layout, 0.02, false);
        assert!(desk.head_dip < dipped);
        assert_eq!(desk.typing_grace_secs, 0.0);

        desk.input.private_input = false;
        desk.advance(layout, 0.1, true);
        assert_eq!(desk.head_dip, 0.0);
        desk.advance(layout, 0.1, false);
        assert!(desk.head_dip > 0.0);
        desk.reset_motion();
        assert_eq!(desk.head_dip, 0.0);
        assert_eq!(desk.typing_grace_secs, 0.0);
    }

    #[test]
    fn office_nap_uses_each_characters_sleep_pose_and_wakes_on_input() {
        use crate::config::AssetPaths;
        use crate::pet::behavior::Behavior;
        use crate::pet::petpack::load_petpack_from_dir;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root");
        let local_packs = [
            "resources/petpacks/橘虎斑角色包/orange-tabby-real-walk.petpack",
            "resources/petpacks/暹罗猫角色包/siamese-seal-point.petpack",
            "resources/petpacks/柴犬角色包/shiba-light-tan.petpack",
        ];
        let roles = std::iter::once(String::new()).chain(local_packs.iter().map(|path| {
            let dir = root.join(path);
            assert!(dir.is_dir(), "测试角色包不存在：{}", dir.display());
            dir.to_string_lossy().into_owned()
        }));
        for active_petpack_dir in roles {
            let paths = if active_petpack_dir.is_empty() {
                AssetPaths::discover().unwrap()
            } else {
                load_petpack_from_dir(Path::new(&active_petpack_dir)).unwrap().1
            };
            let settings = Settings { active_petpack_dir, ..Default::default() };
            let atlas = Jb6Atlas::load(&paths).unwrap();
            let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
            let scene = bounds(314.0, 300.0);
            let layout = DeskLayout::fit(scene, 180.0, 260.0, stage.atlas.office_scene_scale()).unwrap();
            let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
            let mouse = Instant::now();
            let dt = 1.0 / 60.0;
            let mut desk = OfficeDesk::default();
            let mut closed_texture = None;
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                desk.set_input(OfficeFrame { mouse_activity_at: Some(mouse), ..Default::default() });
                desk.prepare_bow(ctx, &stage, &settings);
                let upright = desk.head(layout, &stage, &settings);
                assert!(!upright.over_desk);
                for _ in 0..20 { desk.advance(layout, dt, false); }
                assert!(desk.paws[MOUSE_PAW].pose.unwrap().point.x < 0.0);

                desk.set_input(OfficeFrame {
                    mouse_activity_at: Some(mouse),
                    idle_long_enough_to_nap: true,
                    ..Default::default()
                });
                desk.prepare_bow(ctx, &stage, &settings);
                assert!(desk.advance(layout, dt, false));
                assert!((0.0..1.0).contains(&desk.nap_progress));
                for _ in 0..45 { desk.advance(layout, dt, false); }
                assert_eq!(desk.nap_progress, 1.0);
                assert!(!desk.advance(layout, dt, false));
                let sleeping = desk.head(layout, &stage, &settings);
                assert!(sleeping.over_desk && sleeping.eyes.is_none());
                assert!(layout.keyboard.top() + 7.0 * layout.scale < sleeping.bottom);
                assert!(sleeping.bottom < layout.keyboard.bottom());
                assert!(sleeping.mask.opaque_bounds_uv().is_some());
                for (index, paw) in desk.paws.iter().enumerate() {
                    assert!(paw.pose.unwrap().point.distance(DeskLayout::paw_nap(index)) < 0.001);
                }
                closed_texture = sleeping.texture;

                desk.set_input(OfficeFrame {
                    mouse_activity_at: Some(mouse),
                    keys: vec![ActiveKey { code: b'A', pressed_at: mouse, held: true }],
                    ..Default::default()
                });
                assert!(desk.advance(layout, dt, false));
                assert!(desk.nap_progress < 1.0);
                for _ in 0..30 { desk.advance(layout, dt, false); }
                assert_eq!(desk.nap_progress, 0.0);
                assert!(!desk.head(layout, &stage, &settings).over_desk);

                desk.set_input(OfficeFrame { idle_long_enough_to_nap: true, ..Default::default() });
                desk.advance(layout, dt, true);
                assert_eq!(desk.nap_progress, 1.0);
                let moved = mouse + std::time::Duration::from_secs(61);
                desk.set_input(OfficeFrame {
                    mouse_activity_at: Some(moved),
                    pointer_active: true,
                    ..Default::default()
                });
                desk.advance(layout, dt, true);
                assert_eq!(desk.nap_progress, 0.0);
                assert!(desk.paws[MOUSE_PAW].pose.unwrap().point.x < 0.0);
                desk.invalidate_paw_texture();
                assert!(desk.nap_portraits.is_none());
            });
            let uploaded = uploaded_color_image(&output, closed_texture.unwrap());
            if settings.active_petpack_dir.is_empty() {
                let strip = image::load_from_memory(include_bytes!("../../../../../resources/office-poses/jinbao-office-nap-strip.png")).unwrap().into_rgba8();
                let tile = FRAME_SIZE as u32;
                let pose = CroppedProp::from_rgba(image::imageops::crop_imm(&strip, 11 * tile, 0, tile, tile).to_image());
                assert_eq!(uploaded, &ColorImage::from_rgba_premultiplied([FRAME_SIZE; 2], &pose.rgba_premul));
                continue;
            }
            let actual = stage.atlas.key_frame("blink", 2, false);
            let expected = ColorImage::from_rgba_premultiplied(
                [FRAME_SIZE, FRAME_SIZE],
                actual.pixels.as_slice(),
            );
            assert_eq!(uploaded, &expected, "nap must use the selected character's closed-eye art");
        }
    }

    #[test]
    fn office_head_slice_removes_the_hidden_rows() {
        let source = AlphaMask128 { bits: [u64::MAX; 256] };
        let clipped = clipped_head_mask(&source, 66);
        assert!(clipped.hit(0.5, 0.35, 0));
        assert!(!clipped.hit(0.5, 0.65, 1));
    }

    #[test]
    fn office_jinbao_paws_blend_at_the_keyboard_rim_and_land_on_target() {
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
        let scale = layout.cat_scale();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let fur = ctx.load_texture("test-fur", ColorImage::new([1, 1], Color32::WHITE), TextureOptions::LINEAR);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for index in 0..2 {
                for lift in [0.0, 5.8] {
                    let pose = PawPose { lift, ..PawPose::rest(DeskLayout::paw_home(index)) };
                    let (wrist, contact) = layout.paw_placement(index, pose, 0.0);
                    let bands = jinbao_paw_bands(index, wrist, contact, scale, pose);
                    let root = bands[0].0;
                    let toe = bands.last().unwrap().0;
                    assert!((0.0..=12.0 * scale).contains(&(layout.keyboard.top() - root.y)));
                    let inward = if index == MOUSE_PAW { 1.0 } else { -1.0 };
                    assert!((toe.x - root.x) * inward > 3.0 * scale);
                    assert!(bands.windows(2).all(|pair| pair[0].0.y < pair[1].0.y));
                    assert_eq!(toe, contact + Vec2::new(0.0, (3.6 - lift) * scale));
                    let paw = Forepaw { bands, pose, contact, pressure: 0.0 };
                    paint_front_paw(&painter, &fur, &paw, true, scale);
                }
            }
        });
        let paws: Vec<_> = output.shapes.iter().filter_map(|shape| match &shape.shape {
            Shape::Mesh(mesh) if mesh.texture_id == fur.id() => Some(mesh),
            _ => None,
        }).collect();
        assert_eq!(paws.len(), 4);
        for mesh in paws {
            assert_eq!(mesh.vertices.first().unwrap().color, Color32::TRANSPARENT);
            assert_eq!(mesh.vertices.last().unwrap().color, Color32::WHITE);
            // A partially transparent join must not brighten the underlying fur.
            assert!(mesh.vertices.iter().all(|v| v.color.to_array() == [v.color.a(); 4]));
        }
    }

    #[test]
    fn office_foreleg_seam_and_napping_head_are_always_selectable() {
        use crate::config::AssetPaths;
        use crate::pet::behavior::Behavior;

        let settings = Settings::default();
        let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
        let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut desk = OfficeDesk::default();
        let mouse_at = Instant::now();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            desk.prepare_bow(ctx, &stage, &settings);

            // 1. Neck seam right above keyboard.top() must never be dead.
            let head = desk.head(layout, &stage, &settings);
            let face_x = layout.project(PET_CENTER_X, 0.0).x;
            let seam = Pos2::new(face_x, layout.keyboard.top() - 0.5);
            assert!(!layout.contains(seam));
            assert!(head.stage_point(&stage, seam).is_some(), "neck seam must stay hit-testable");
            assert!(desk.hit_cat_stage_point(layout, &head, &stage, seam).is_some());

            // 2. Foreleg reaching across MOUSE_GAP onto the mouse must be hit-testable and in cat_mask.
            desk.set_input(OfficeFrame {
                mouse_activity_at: Some(mouse_at),
                pointer_active: true,
                ..Default::default()
            });
            desk.advance(layout, 0.01, true);
            let head_mouse = desk.head(layout, &stage, &settings);
            let bands = desk.forepaws(layout)[MOUSE_PAW].bands;
            let arm_mid = bands[1].0;
            assert!(desk.paw_contains(layout, arm_mid), "foreleg midpoint must hit paw capsule");
            let mut stamped = head_mouse.mask.clone();
            desk.stamp_paws_into_mask(layout, head_mouse.rect, &mut stamped);
            let uv = (arm_mid - head_mouse.rect.min) / head_mouse.rect.size();
            assert!(stamped.hit(uv.x, uv.y, 1), "foreleg must be stamped into HitSnapshot cat_mask");
            if !layout.contains(arm_mid) {
                assert!(
                    desk.hit_cat_stage_point(layout, &head_mouse, &stage, arm_mid).is_some(),
                    "foreleg outside keyboard/mouse must select the cat",
                );
            }

            // 3. When napping on the keyboard, the sleeping head takes priority over the desk beneath it.
            desk.set_input(OfficeFrame { idle_long_enough_to_nap: true, ..Default::default() });
            desk.prepare_bow(ctx, &stage, &settings);
            desk.advance(layout, 0.01, true);
            let nap_head = desk.head(layout, &stage, &settings);
            assert!(nap_head.over_desk());
            let nap_muzzle = Pos2::new(face_x, layout.keyboard.top() + 5.0 * layout.scale);
            assert!(layout.keyboard_contains(nap_muzzle));
            assert!(nap_head.stage_point(&stage, nap_muzzle).is_some());
            assert!(
                desk.hit_cat_stage_point(layout, &nap_head, &stage, nap_muzzle).is_some(),
                "napping head over keyboard must hit the cat",
            );
            assert!(
                !desk.desk_blocks_point(layout, &nap_head, &stage, nap_muzzle),
                "keyboard beneath napping head must not steal pointer events",
            );
        });
    }

    #[test]
    fn jinbao_sleep_strip_has_one_solid_outline_and_lands_on_the_keys() {
        let strip = image::load_from_memory(include_bytes!("../../../../../resources/office-poses/jinbao-office-nap-strip.png"))
            .unwrap().into_rgba8();
        let tile = FRAME_SIZE as u32;
        assert_eq!(strip.dimensions(), (tile * 12, tile));
        let mut previous_bottom = 144_i32;
        for index in 0..12 {
            let frame = image::imageops::crop_imm(&strip, index * tile, 0, tile, tile);
            let mut translucent = 0;
            let mut bottom = 0;
            for (x, y, pixel) in image::GenericImageView::pixels(&*frame) {
                translucent += usize::from((1..92).contains(&pixel[3]));
                if (75..166).contains(&x) && pixel[3] >= 160 { bottom = bottom.max(y as i32); }
            }
            assert!(translucent < 260, "sleep frame {index} has a second translucent silhouette");
            assert!((bottom - previous_bottom).abs() <= 4, "sleep frame {index} jumps at the desk");
            previous_bottom = bottom;
        }
        assert!(previous_bottom > 150);
    }

    #[test]
    fn office_bow_anchor_matches_upright_without_jump() {
        use crate::config::AssetPaths;
        use crate::pet::behavior::Behavior;

        let settings = Settings::default();
        let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
        let stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
        let layout = DeskLayout::fit(bounds(400.0, 360.0), 200.0, 270.0, 1.0).unwrap();
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut desk = OfficeDesk::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            desk.prepare_bow(ctx, &stage, &settings);
            let upright = desk.head(layout, &stage, &settings);
            for step in 1..=crate::pet::office::BOW_STEPS {
                desk.head_dip = bow_progress_for_step(step);
                let bowed = desk.head(layout, &stage, &settings);
                assert_eq!(bowed.rect, upright.rect, "step {step} jumped anchor rect");
                assert_eq!(bowed.bottom, upright.bottom, "step {step} jumped bottom clip");
            }
        });
    }

    #[test]
    fn office_bow_strips_have_no_stray_dust_or_ghost_halos() {
        use crate::pet::office::BOW_STEPS;

        let strips: [(&str, &[u8], u32); 2] = [
            ("jinbao", include_bytes!("../../../../../resources/office-poses/jinbao-office-bow-strip.png"), 68),
            ("tabby", include_bytes!("../../../../../resources/office-poses/tabby-office-bow-strip.png"), 105),
        ];
        for (name, bytes, dust_y) in strips {
            let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .unwrap()
                .into_rgba8();
            assert_eq!(img.dimensions(), ((FRAME_SIZE * BOW_STEPS) as u32, FRAME_SIZE as u32));
            for step in 0..BOW_STEPS {
                let x0 = (step * FRAME_SIZE) as u32;
                let mut dust = 0usize;
                let mut faint = 0usize;
                let mut solid = 0usize;
                for y in 0..FRAME_SIZE as u32 {
                    for x in 0..FRAME_SIZE as u32 {
                        let a = img.get_pixel(x0 + x, y).0[3];
                        if y < dust_y && a > 0 {
                            dust += 1;
                        }
                        if (1..92).contains(&a) {
                            faint += 1;
                        }
                        if a >= 240 {
                            solid += 1;
                        }
                    }
                }
                assert_eq!(dust, 0, "{name} frame {} has {dust} stray dust pixels above y={dust_y}", step + 1);
                assert!(faint < 250, "{name} frame {} has {faint} faint ghost pixels", step + 1);
                assert!(solid > 1200, "{name} frame {} lost solid opacity ({solid}px)", step + 1);
            }
        }
    }
}
