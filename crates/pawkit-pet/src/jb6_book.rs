//! 原生动图清晰逐帧动画库（`assets/keys/*.webp` / `*.png` + 可选 `actions/*.gif` 直读）与场景道具加载器。
//!
//! 彻底移除光流插帧与跨帧混合重影，100% 按原 GIF 离散画格序列与原生毫秒帧间隔清晰播放。

use crate::landmarks::{FrameLandmark, LandmarkBook};
use crate::office::OfficeAssets;
use crate::touch_deform::AlphaMask128;
use pawkit_core::{AssetPaths, EdgeDock, SittingAction};
use std::collections::{HashMap, VecDeque};
use std::ops::Index;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

fn decode_image_file(path: &Path) -> Result<image::DynamicImage, String> {
    image::ImageReader::open(path)
        .map_err(|e| format!("打开图像 {:?} 失败: {e}", path))?
        .with_guessed_format()
        .map_err(|e| format!("识别图像格式 {:?} 失败: {e}", path))?
        .decode()
        .map_err(|e| format!("解码图像 {:?} 失败: {e}", path))
}

fn read_image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    image::ImageReader::open(path)
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))?
        .with_guessed_format()
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))?
        .into_dimensions()
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))
}

fn resolve_key_image_path(keys_dir: &Path, stem: &str) -> PathBuf {
    let webp = keys_dir.join(format!("{stem}.webp"));
    if webp.is_file() {
        webp
    } else {
        keys_dir.join(format!("{stem}.png"))
    }
}

pub const FRAME_SIZE: usize = 256;
pub const FRAME_BYTES: usize = FRAME_SIZE * FRAME_SIZE * 4;
pub const MAX_CUSTOM_GIF_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_CUSTOM_GIF_FRAMES: usize = 120;
pub const MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES: usize = 64 * 1024 * 1024;
const FRAME_CACHE_CAPACITY: usize = 48;
const BREATH_CACHE_CAPACITY: usize = 8;
const BREATH_STEPS: usize = 8;
const EDGE_PEEK_MAX_DIM: u32 = 384;
const PROP_MAX_DIM: u32 = 256;
/// 八帧玩耍动作的启动时刻及每个姿势的停留时间；玩具位移共用此时间线。
pub const PLAY_CYCLE_SECS: f64 = 38.0;
pub const PLAY_ACTION_START_SECS: f64 = 0.45;
pub const PLAY_FRAME_SECS: f64 = 0.35;
pub const PLAY_CONTACT_FRAME: usize = 4;
const PLAY_PUSH_FRAMES: [usize; 9] = [0, 1, 2, 3, PLAY_CONTACT_FRAME, 5, 6, 7, 6];
pub const GROOM_DURATIONS_MS: [u32; 10] = [250, 220, 250, 400, 400, 350, 400, 250, 220, 400];
pub const STRETCH_DURATIONS_MS: [u32; 9] = [350, 240, 240, 300, 750, 300, 240, 240, 600];
pub const ROLL_CYCLE_SECS: f64 = 36.0;
pub const ROLL_START_SECS: f64 = 0.55;
const ROLL_FRAMES: [(usize, u32); 10] = [
    (7, 180), (6, 180), (5, 220), (1, 180), (2, 220), (3, 420),
    (5, 240), (6, 200), (7, 180), (0, 240),
];
pub const ROLL_END_SECS: f64 = {
    let mut sum_ms = 0;
    let mut i = 0;
    while i < ROLL_FRAMES.len() {
        sum_ms += ROLL_FRAMES[i].1;
        i += 1;
    }
    ROLL_START_SECS + sum_ms as f64 / 1_000.0
};

fn play_step(time: f64) -> Option<usize> {
    let elapsed = time.rem_euclid(PLAY_CYCLE_SECS) - PLAY_ACTION_START_SECS;
    if elapsed < 0.0 {
        return None;
    }
    let step = (elapsed / PLAY_FRAME_SECS) as usize;
    (step < PLAY_PUSH_FRAMES.len()).then_some(step)
}

pub fn play_frame(time: f64) -> usize {
    play_step(time).map_or(0, |step| PLAY_PUSH_FRAMES[step])
}

pub fn play_release_frames(time: f64) -> Vec<usize> {
    match play_step(time) {
        None | Some(0) => Vec::new(),
        Some(step) if step < PLAY_CONTACT_FRAME => (0..=step).rev().collect(),
        Some(step) => PLAY_PUSH_FRAMES[step..].iter().copied().chain([0]).collect(),
    }
}

pub fn roll_frame(time: f64) -> usize {
    let mut elapsed_ms = (time.rem_euclid(ROLL_CYCLE_SECS) - ROLL_START_SECS) * 1_000.0;
    if elapsed_ms >= 0.0 {
        for (index, hold_ms) in ROLL_FRAMES {
            if elapsed_ms < hold_ms as f64 {
                return index;
            }
            elapsed_ms -= hold_ms as f64;
        }
    }
    0
}
#[derive(Clone, Debug, PartialEq)]
pub struct PoseRef {
    pub name: String,
    pub position: f64,
}

/// 单帧 `256x256` 预乘 RGBA 图像及其动作姿态锚点与面部特征坐标。
pub struct PoseFrame {
    pub pixels: Box<[u8; FRAME_BYTES]>,
    pub pose: Option<PoseRef>,
    pub landmark: FrameLandmark,
}

impl PoseFrame {
    pub fn with_alias(&self, source: &PoseFrame) -> Arc<PoseFrame> {
        Arc::new(Self {
            pixels: self.pixels.clone(),
            pose: source.pose.clone(),
            landmark: source.landmark.clone(),
        })
    }
}

#[derive(Clone)]
pub struct CroppedProp {
    pub width: usize,
    pub height: usize,
    pub rgba_premul: Vec<u8>,
}

impl CroppedProp {
    pub fn from_rgba(img: image::RgbaImage) -> Self {
        let (width, height) = img.dimensions();
        let mut rgba_premul = img.into_raw();
        for rgba in rgba_premul.chunks_exact_mut(4) {
            let alpha = u16::from(rgba[3]);
            for channel in &mut rgba[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
        Self { width: width as usize, height: height as usize, rgba_premul }
    }

    #[cfg(windows)]
    pub fn region_mask_rows(&self) -> [u128; 128] {
        let source_x: [usize; 128] = std::array::from_fn(|x| {
            (((x as f32 + 0.5) / 128.0 * self.width as f32) as usize).min(self.width.saturating_sub(1)) * 4 + 3
        });
        let mut previous = None;
        let mut bits = 0;
        std::array::from_fn(|y| {
            let source_y = (((y as f32 + 0.5) / 128.0 * self.height as f32) as usize)
                .min(self.height.saturating_sub(1));
            if previous != Some(source_y) {
                let row_offset = source_y * self.width * 4;
                bits = source_x.iter().enumerate().fold(0u128, |row, (x, offset)| {
                    row | (u128::from(self.rgba_premul.get(row_offset + offset).is_some_and(|a| *a > 72)) << x)
                });
                previous = Some(source_y);
            }
            bits
        })
    }

    pub fn hit(&self, u: f32, v: f32) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return false;
        }
        let x = ((u * self.width as f32) as usize).min(self.width.saturating_sub(1));
        let y = ((v * self.height as f32) as usize).min(self.height.saturating_sub(1));
        self.rgba_premul
            .get((y * self.width + x) * 4 + 3)
            .is_some_and(|&a| a > 72)
    }
}

#[derive(Clone)]
pub(crate) enum FrameSource {
    ImageFile {
        path: PathBuf,
        pose_name: String,
        pose_index: usize,
        landmark_clip: String,
        landmark_index: usize,
    },
    Eager(Arc<PoseFrame>),
}

impl FrameSource {
    fn with_pose(&self, pose_name: &str, pose_index: usize) -> Self {
        match self {
            Self::ImageFile {
                path,
                landmark_clip,
                landmark_index,
                ..
            } => Self::ImageFile {
                path: path.clone(),
                pose_name: pose_name.to_owned(),
                pose_index,
                landmark_clip: landmark_clip.clone(),
                landmark_index: *landmark_index,
            },
            Self::Eager(frame) => Self::Eager(Arc::new(PoseFrame {
                pixels: frame.pixels.clone(),
                pose: Some(PoseRef {
                    name: pose_name.to_owned(),
                    position: pose_index as f64,
                }),
                landmark: frame.landmark.clone(),
            })),
        }
    }

    fn decode_right(&self, landmarks: &LandmarkBook) -> Arc<PoseFrame> {
        match self {
            Self::Eager(frame) => frame.clone(),
            Self::ImageFile {
                path,
                pose_name,
                pose_index,
                landmark_clip,
                landmark_index,
            } => {
                let decoded_raw = decode_image_file(path).ok().and_then(|img| {
                    if img.width() != FRAME_SIZE as u32 || img.height() != FRAME_SIZE as u32 {
                        return None;
                    }
                    Some(img.into_rgba8().into_raw())
                });
                if let Some(raw) = decoded_raw {
                    return Jb6Atlas::build_pose_frame_right_owned(
                        pose_name,
                        *pose_index,
                        landmark_clip,
                        *landmark_index,
                        raw,
                        landmarks,
                    );
                }
                {
                    let lm = landmarks
                        .query(landmark_clip, *landmark_index as f64)
                        .unwrap_or_default();
                    Arc::new(PoseFrame {
                        pixels: vec![0u8; FRAME_BYTES]
                            .into_boxed_slice()
                            .try_into()
                            .expect("256x256 RGBA frame buffer"),
                        pose: Some(PoseRef {
                            name: pose_name.clone(),
                            position: *pose_index as f64,
                        }),
                        landmark: lm,
                    })
                }
            }
        }
    }

    fn decode(&self, landmarks: &LandmarkBook, mirrored: bool) -> Arc<PoseFrame> {
        let right = self.decode_right(landmarks);
        if mirrored {
            Jb6Atlas::mirror_pose_frame(&right)
        } else {
            right
        }
    }
}

/// 按需懒解码的画格视图：兼容外部 `clip.frames[i]` / `clip.frames.iter()` 访问，
/// 正常运行经由 `Jb6Atlas::key_frame` 时不持有任何解压缩后的像素内存。
pub struct LazyFrameList {
    sources: Arc<[FrameSource]>,
    landmarks: Arc<LandmarkBook>,
    mirrored: bool,
    slots: OnceLock<Vec<OnceLock<Arc<PoseFrame>>>>,
}

impl LazyFrameList {
    fn new(sources: Arc<[FrameSource]>, landmarks: Arc<LandmarkBook>, mirrored: bool) -> Self {
        Self {
            sources,
            landmarks,
            mirrored,
            slots: OnceLock::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = Arc<PoseFrame>> + '_ {
        self.sources
            .iter()
            .map(|src| src.decode(&self.landmarks, self.mirrored))
    }
}

impl Index<usize> for LazyFrameList {
    type Output = Arc<PoseFrame>;

    fn index(&self, index: usize) -> &Self::Output {
        let slots = self.slots.get_or_init(|| {
            (0..self.sources.len())
                .map(|_| OnceLock::new())
                .collect()
        });
        slots[index].get_or_init(|| self.sources[index].decode(&self.landmarks, self.mirrored))
    }
}

pub struct ClipData {
    pub name: String,
    pub fps: f64,
    pub(crate) sources: Arc<[FrameSource]>,
    pub frames: LazyFrameList,
    pub mirrored: LazyFrameList,
    /// 每一帧在原 GIF 中的停留时长（毫秒）。
    pub durations_ms: Vec<u32>,
}

impl ClipData {
    fn from_sources(
        name: String,
        fps: f64,
        sources: Vec<FrameSource>,
        durations_ms: Vec<u32>,
        landmarks: Arc<LandmarkBook>,
    ) -> Self {
        let sources: Arc<[FrameSource]> = sources.into();
        let frames = LazyFrameList::new(Arc::clone(&sources), Arc::clone(&landmarks), false);
        let mirrored = LazyFrameList::new(Arc::clone(&sources), landmarks, true);
        Self {
            name,
            fps,
            sources,
            frames,
            mirrored,
            durations_ms,
        }
    }

    pub fn frame_count(&self) -> usize {
        self.sources.len()
    }

    pub(crate) fn decode_right(&self, index: usize, landmarks: &LandmarkBook) -> Arc<PoseFrame> {
        let idx = index.min(self.sources.len().saturating_sub(1));
        self.sources[idx].decode_right(landmarks)
    }

    /// 整段动图按原生每帧毫秒累加的总时长（秒）。
    pub fn total_duration_secs(&self) -> f64 {
        let sum_ms: u64 = self.durations_ms.iter().map(|&d| d as u64).sum();
        if sum_ms == 0 {
            (self.sources.len() as f64 / self.fps.max(1.0)).max(0.25)
        } else {
            sum_ms as f64 / 1000.0
        }
    }

    #[inline]
    fn sample_by_durations(&self, time_secs: f64, looping: bool) -> usize {
        let count = self.sources.len();
        if count <= 1 {
            return 0;
        }
        let total_ms: f64 = self
            .durations_ms
            .iter()
            .map(|&d| d.max(20) as f64)
            .sum::<f64>()
            .max(20.0);
        let mut target_ms = (time_secs.max(0.0) * 1000.0).max(0.0);
        if looping {
            target_ms = target_ms.rem_euclid(total_ms);
        } else if target_ms >= total_ms {
            return count - 1;
        }
        let mut acc = 0.0;
        for (idx, &d) in self.durations_ms.iter().enumerate().take(count) {
            let span = d.max(20) as f64;
            if target_ms < acc + span {
                return idx;
            }
            acc += span;
        }
        count - 1
    }

    /// 按原 GIF 的离散帧序列与原生帧间隔采样当前帧索引 `(idx, idx, 0.0)`，彻底杜绝跨帧插值模糊与重影。
    pub fn sample(&self, time: f64, transition: bool, reverse: bool) -> (usize, usize, f64) {
        const PINGPONG_14: [usize; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1];

        let count = self.frame_count();
        if count == 0 {
            return (0, 0, 0.0);
        }
        let last = count - 1;

        let mut idx = if transition {
            let u = (time / 0.95).clamp(0.0, 1.0);
            ((u * last as f64).round() as usize).min(last)
        } else if self.name == "crouch" {
            0
        } else if self.name == "frontsit" && count >= 5 {
            // 安静端坐停顿（frame 0）+ 每 24s 按 16-sit-blink-preview 原生帧间隔 [120, 150, 120]ms 眨一次蓝眼睛
            let m = time.rem_euclid(24.0);
            if count == 5 {
                if (18.00..18.39).contains(&m) {
                    let dt = m - 18.00;
                    if dt < 0.12 {
                        1
                    } else if dt < 0.27 {
                        2
                    } else {
                        3
                    }
                } else {
                    0
                }
            } else if (18.00..18.80).contains(&m) {
                let dt = m - 18.00;
                if dt < 0.16 {
                    1
                } else if dt < 0.30 {
                    2
                } else if dt < 0.50 {
                    3
                } else if dt < 0.64 {
                    4
                } else {
                    5
                }
            } else {
                0
            }
        } else if self.name == "play" && count == 8 {
            play_frame(time)
        } else if self.name == "roll" && count == 8 {
            roll_frame(time)
        } else if matches!(self.name.as_str(), "eat" | "play" | "roll") {
            // 按原 8 帧 350ms 往返序列（4.90s）做完一次动作，随后安静停顿在 frame 0
            let period = if self.name == "play" { PLAY_CYCLE_SECS } else { 36.0 };
            let m = time.rem_euclid(period);
            if count == 8 {
                let start = 2.0;
                if (start..start + PLAY_FRAME_SECS * 14.0).contains(&m) {
                    let step = (((m - start) / PLAY_FRAME_SECS).floor() as usize).min(PINGPONG_14.len() - 1);
                    PINGPONG_14[step].min(last)
                } else {
                    0
                }
            } else {
                // 若通过 actions/*.gif 覆写了完整多帧 GIF，按其原生帧长播放一遍后回到 frame 0
                let dur = self.total_duration_secs();
                if m >= 2.00 && m < 2.00 + dur {
                    self.sample_by_durations(m - 2.00, false)
                } else {
                    0
                }
            }
        } else if self.name == "walk" || self.name == "sleep" {
            self.sample_by_durations(time, true)
        } else {
            // 按各片段自身时长播放一次，最后停在末帧。
            self.sample_by_durations(time, false)
        };

        if reverse {
            idx = last.saturating_sub(idx);
        }
        (idx, idx, 0.0)
    }
}

/// Eye windows registered to the tightly cropped portrait, including the angle of the lids.
pub struct EdgeEye {
    pub x: f32, pub y: f32,
    pub rx: f32, pub ry: f32, pub slant: f32,
}

pub struct EdgePeekSprite {
    pub eyes: Option<[EdgeEye; 2]>,
    pub image: CroppedProp,
    pub mask: AlphaMask128,
}

impl EdgePeekSprite {
    fn load(path: &Path) -> Option<Arc<Self>> {
        let image = decode_image_file(path).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        for (x, y, _) in image.enumerate_pixels().filter(|(_, _, p)| p[3] > 96) {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        if left >= right || top >= bottom || (right - left == width && bottom - top == height
            && image.pixels().all(|p| p[3] > 96))
        {
            return None;
        }
        let cropped = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
        let mask_pixels = image::imageops::resize(
            &cropped, FRAME_SIZE as u32, FRAME_SIZE as u32, image::imageops::FilterType::Triangle,
        );
        let bytes: &[u8; FRAME_BYTES] = mask_pixels.as_raw().as_slice().try_into().ok()?;
        let mask = AlphaMask128::from_rgba_256(bytes, 96);
        // Artwork may be replaced by third-party packs. Read its own normalized landmarks.
        let eyes = (|| {
            let bytes = std::fs::read(path.with_extension("eyes.json")).ok()?;
            let raw: [[f32; 5]; 2] = serde_json::from_slice(&bytes).ok()?;
            let w = (right - left) as f32;
            let h = (bottom - top) as f32;
            let eyes = raw.map(|[x, y, rx, ry, slant]| EdgeEye {
                x: (x * width as f32 - left as f32) / w,
                y: (y * height as f32 - top as f32) / h,
                rx: rx * width as f32 / w,
                ry: ry * height as f32 / h,
                slant: slant * height as f32 / h,
            });
            eyes.iter().all(|e| e.rx > 0.0 && e.ry > 0.0 && e.x - e.rx >= 0.0
                && e.x + e.rx <= 1.0 && e.y - e.slant.abs() - 2.0 * e.ry >= 0.0
                && e.y + e.slant.abs() + 2.0 * e.ry <= 1.0).then_some(eyes)
        })();
        let scaled = Jb6Atlas::downscale_if_oversized(cropped, EDGE_PEEK_MAX_DIM);
        Some(Arc::new(Self { image: CroppedProp::from_rgba(scaled), mask, eyes }))
    }
}

struct FrameLruCache {
    entries: VecDeque<((String, usize, bool), Arc<PoseFrame>)>,
    capacity: usize,
}

impl FrameLruCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn get(&mut self, name: &str, idx: usize, flip: bool) -> Option<Arc<PoseFrame>> {
        let pos = self
            .entries
            .iter()
            .position(|((k_name, k_idx, k_flip), _)| {
                k_name == name && *k_idx == idx && *k_flip == flip
            })?;
        let entry = self.entries.remove(pos)?;
        let frame = entry.1.clone();
        self.entries.push_back(entry);
        Some(frame)
    }

    fn peek(&self, name: &str, idx: usize, flip: bool) -> Option<Arc<PoseFrame>> {
        self.entries
            .iter()
            .find(|((k_name, k_idx, k_flip), _)| {
                k_name == name && *k_idx == idx && *k_flip == flip
            })
            .map(|(_, frame)| frame.clone())
    }

    fn insert(&mut self, key: (String, usize, bool), frame: Arc<PoseFrame>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((key, frame));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

struct BreathCache {
    entries: VecDeque<((bool, usize), Arc<PoseFrame>)>,
    capacity: usize,
}

impl BreathCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
        }
    }

    fn get(&mut self, is_crouch: bool, step: usize) -> Option<Arc<PoseFrame>> {
        let pos = self
            .entries
            .iter()
            .position(|(k, _)| *k == (is_crouch, step))?;
        let entry = self.entries.remove(pos)?;
        let frame = entry.1.clone();
        self.entries.push_back(entry);
        Some(frame)
    }

    fn insert(&mut self, is_crouch: bool, step: usize, frame: Arc<PoseFrame>) {
        self.entries.retain(|((mode, _), _)| *mode == is_crouch);
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == (is_crouch, step)) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(((is_crouch, step), frame));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// 清晰离散原动图画格图集与道具管理引擎（兼容旧名 `Jb6Atlas`）。
pub struct Jb6Atlas {
    pub steps: usize,
    pub total_frames: usize,
    pub clips: HashMap<String, ClipData>,
    pub props: [CroppedProp; 3],
    pub water_bowl: Option<Arc<CroppedProp>>,
    edge_peek_sprites: [Option<Arc<EdgePeekSprite>>; 2],
    pub landmarks: LandmarkBook,
    pub office: Option<OfficeAssets>,
    frame_cache: Mutex<FrameLruCache>,
    walk_right_cache: Mutex<Vec<Option<Arc<PoseFrame>>>>,
    hop_offsets: OnceLock<[[f64; 2]; 2]>,
    breath_cache: BreathCache,
}

/// Unwrap the outside of the window corner into the character's original walking silhouette.
/// On the side the feet point horizontally, on the rail they point down. At the corner
/// the forequarters can already be on top while the hind feet are still on the wall.
struct StrideWarp {
    angle: crate::window_perch::WallAngle,
    sin: f64,
    cos: f64,
    foot: [f64; 2],
    framing: crate::window_perch::CornerFrame,
    along: f64,
    bend: f64,
}

impl StrideWarp {
    fn new(angle: crate::window_perch::WallAngle, corner: Option<i16>) -> Self {
        let (sin, cos) = angle.trig();
        let bend = angle.corner_bend(corner);
        Self {
            angle, sin, cos, foot: angle.project(127.5, 238.0),
            framing: crate::window_perch::CornerFrame::new(bend),
            along: f64::from(corner.unwrap_or(0)), bend,
        }
    }

    fn source(&self, x: f64, y: f64) -> (f64, f64) {
        let dx = self.framing.expand(x) - self.foot[0];
        let dy = self.framing.expand(y) - self.foot[1];
        let sx = 127.5 + self.cos * dx - self.sin * dy;
        let sy = 238.0 + self.sin * dx + self.cos * dy;
        if self.bend == 0.0 { return (sx, sy); }
        let u = dx + self.along.max(0.0);
        let v = dy + (-self.along).max(0.0);
        let spread = |height: f64| 0.69 * height / (1.0 + height / 125.0);
        let (distance, height) = if u < 0.0 && v < 0.0 {
            let h = (u * u + v * v).sqrt();
            let turn = (-v).atan2(-u) * std::f64::consts::FRAC_2_PI;
            (spread(h) * (2.0 * turn - 1.0), h)
        } else if v >= 0.0 && u <= v {
            (-v - spread((-u).max(0.0)) / (1.0 + v / 96.0), -u)
        } else {
            (u + spread((-v).max(0.0)) / (1.0 + u / 96.0), -v)
        };
        (sx + self.bend * (127.5 + distance - self.along - sx),
         sy + self.bend * (238.0 - height - sy))
    }

    fn project(&self, sx: f64, sy: f64) -> [f64; 2] {
        let mut at = self.angle.project(sx, sy).map(|p| self.framing.fit(p));
        if self.bend == 0.0 { return at; }
        // Invert the same sampling map for the handful of face/eye landmarks.
        for _ in 0..12 {
            let (x, y) = (at[0], at[1]);
            let (a, b) = self.source(x, y);
            let (ex, ey) = (sx - a, sy - b);
            if ex.abs() + ey.abs() < 0.05 { break; }
            let (ax, bx) = self.source(x + 0.5, y);
            let (ay, by) = self.source(x, y + 0.5);
            let (a1, b1, a2, b2) = (2.0*(ax-a), 2.0*(bx-b), 2.0*(ay-a), 2.0*(by-b));
            let det = a1*b2 - b1*a2;
            if det.abs() < 0.001 { break; }
            at[0] += ((ex*b2-ey*a2)/det).clamp(-18.0, 18.0);
            at[1] += ((ey*a1-ex*b1)/det).clamp(-18.0, 18.0);
        }
        at
    }
}

impl Jb6Atlas {
    pub fn office_scene_scale(&self) -> f32 {
        self.office.as_ref().map_or(1.0, |office| office.scene_scale)
    }

    pub fn load(paths: &AssetPaths) -> Result<Self, String> {
        let mut landmarks = LandmarkBook::load(paths.landmarks_json.as_deref());
        use crate::window_perch::{CLIMB_CLIP, CLIMB_FRAMES, CLIP, FRAME_COUNT};
        // Installed copies of our earlier packs may lack the new art. Only match these
        // known manifest IDs; never substitute another animal's coat in a custom pack.
        let supplement = paths.keys_dir.parent()
            .and_then(|p| std::fs::read(p.join("pet-manifest.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|m| match m.get("id")?.as_str()? {
                "peek-gray-cat" => Some("peek-gray-cat"),
                "siamese-seal-point" => Some("siamese-seal-point"),
                "orange-tabby-real-walk" => Some("orange-tabby-real-walk"),
                _ => None,
            })
            .and_then(|id| AssetPaths::discover().ok().map(|base| base.keys_dir.join("perch-roles").join(id)));
        let candidates = || std::iter::once(paths.keys_dir.as_path()).chain(supplement.as_deref());
        let perch_keys = candidates().find(|p| (0..FRAME_COUNT).all(|i| resolve_key_image_path(p,&format!("{CLIP}-{i:02}")).is_file())
            && landmarks.read_perch_marks::<FRAME_COUNT>(p, CLIP));
        let climb_keys = candidates().find(|p| (0..CLIMB_FRAMES).all(|i| resolve_key_image_path(p,&format!("{CLIMB_CLIP}-{i:02}")).is_file())
            && landmarks.read_perch_marks::<CLIMB_FRAMES>(p, CLIMB_CLIP));
        let shared_landmarks = Arc::new(landmarks.clone());
        let mut clips = HashMap::new();

        for name in [
            "frontsit",
            "blink",
            "sleep",
            "walk",
            "wake-to-stand",
            "settle",
            "stretch",
            "groom",
            "crouch",
            "play",
            "roll",
            "pet-head",
            "head-tilt",
            "raise-paw",
            "eat",
            "eat-to-sit",
            "drink",
            "wake-to-sit",
            "sit-to-sleep",
            "sit-to-stand",
            "sit-to-stand-leftward",
            "stand-to-walk",
            "stop-to-sit",
            "stop-left-to-sit",
            "sit-to-play",
            "sit-to-play-tail",
            "sit-to-roll",
            "turn-right-to-left",
            "turn-left-to-right",
        ] {
            let mut count = 0usize;
            while count < 64
                && resolve_key_image_path(&paths.keys_dir, &format!("{name}-{count:02}")).is_file()
            {
                count += 1;
            }
            if count == 0
                && matches!(
                    name,
                    "wake-to-stand"
                        | "pet-head"
                        | "blink"
                        | "head-tilt"
                        | "raise-paw"
                        | "drink"
                        | "eat-to-sit"
                        | "wake-to-sit"
                        | "sit-to-sleep"
                        | "sit-to-stand"
                        | "sit-to-stand-leftward"
                        | "stand-to-walk"
                        | "stop-to-sit"
                        | "stop-left-to-sit"
                        | "sit-to-play"
                        | "sit-to-play-tail"
                        | "sit-to-roll"
                        | "turn-right-to-left"
                        | "turn-left-to-right"
                )
            {
                continue;
            }
            let mut durs = Self::default_base_durations_ms(name, count.max(1));
            if name == "walk" {
                if let Some(actions_dir) = &paths.actions_dir {
                    let walk_gif = actions_dir.join("03-walk-right.gif");
                    if let Ok(gif_durs) = Self::read_gif_durations_ms(&walk_gif) {
                        if gif_durs.len() == count {
                            durs = gif_durs;
                        }
                    }
                }
            }
            let clip = Self::load_key_clip(
                &paths.keys_dir,
                name,
                count.max(1),
                durs,
                &shared_landmarks,
            )?;
            clips.insert(name.to_string(), clip);
        }

        // 若存在可选 `actions/*.gif` 目录，支持直接解码原 `.gif` 动图覆盖或扩展动作
        if let Some(actions_dir) = &paths.actions_dir {
            Self::load_custom_gifs_from_dir(actions_dir, &shared_landmarks, &mut clips);
        }
        // This optional action has its own contact poses. An incomplete add-on must
        // not prevent an older character from playing its normal daily actions.
        for (name, count, dir) in [(CLIP, FRAME_COUNT, perch_keys), (CLIMB_CLIP, CLIMB_FRAMES, climb_keys)] {
            clips.remove(name);
            if let Some(dir) = dir {
                if let Ok(clip) = Self::load_key_clip(dir, name, count, vec![100;count], &shared_landmarks) {
                    clips.insert(name.to_owned(), clip);
                }
            }
        }
        Self::attach_nuzzle_endpoints(&mut clips, &shared_landmarks);

        let total_frames: usize = clips.values().map(|c| c.frame_count()).sum();
        let props = Self::load_props(&paths.props_png)?;
        let water_bowl = paths
            .water_bowl_png
            .as_deref()
            .and_then(|p| Self::load_single_prop(p).ok())
            .map(Arc::new);

        Ok(Self {
            steps: 1,
            total_frames,
            clips,
            props,
            water_bowl,
            edge_peek_sprites: ["edge-peek-left", "edge-peek-bottom"]
                .map(|stem| EdgePeekSprite::load(&resolve_key_image_path(&paths.keys_dir, stem))),
            landmarks,
            office: paths.office_json.as_deref().and_then(OfficeAssets::load),
            frame_cache: Mutex::new(FrameLruCache::new(FRAME_CACHE_CAPACITY)),
            walk_right_cache: Mutex::new(Vec::new()),
            hop_offsets: OnceLock::new(),
            breath_cache: BreathCache::new(BREATH_CACHE_CAPACITY),
        })
    }

    pub fn edge_peek_sprite(&self, dock: EdgeDock) -> Option<&Arc<EdgePeekSprite>> {
        self.edge_peek_sprites[usize::from(dock == EdgeDock::Bottom)].as_ref()
    }

    fn attach_nuzzle_endpoints(
        clips: &mut HashMap<String, ClipData>,
        landmarks: &Arc<LandmarkBook>,
    ) {
        let Some(original) = clips.get("pet-head").filter(|clip| clip.frame_count() == 8) else {
            return;
        };
        let seated = &clips["frontsit"];
        let lean = clips
            .get("drink")
            .filter(|clip| clip.frame_count() == 13)
            .unwrap_or(&clips["stretch"]);
        let bow = &lean.sources[1.min(lean.sources.len() - 1)];
        let sources: Vec<FrameSource> = [&seated.sources[0], bow]
            .into_iter()
            .chain(original.sources.iter())
            .chain([bow, &seated.sources[0]])
            .enumerate()
            .map(|(index, source)| source.with_pose("pet-head", index))
            .collect();
        let timing = SittingAction::PetHead;
        let durations_ms = timing.frame_durations_ms().to_vec();
        let fps = durations_ms.len() as f64 / timing.natural_clip_secs();
        clips.insert(
            "pet-head".into(),
            ClipData::from_sources(
                "pet-head".into(),
                fps,
                sources,
                durations_ms,
                Arc::clone(landmarks),
            ),
        );
    }

    fn default_base_durations_ms(name: &str, count: usize) -> Vec<u32> {
        let base: &[u32] = match name {
            "frontsit" => &[2500, 120, 150, 120, 700],
            "blink" => &[350, 120, 150, 120, 700],
            "sleep" => &[500, 500, 500, 500],
            "walk" => {
                let per_frame = (1760 / count.max(1) as u32).max(20);
                return vec![per_frame; count];
            }
            "wake-to-stand" => &[800, 450, 450, 450, 450, 450, 450, 900],
            "settle" => &[900, 450, 450, 450, 450, 450, 450, 800],
            "stretch" => &STRETCH_DURATIONS_MS,
            "drink" => &[200, 250, 250, 180, 180, 180, 180, 180, 180, 180, 250, 250, 450],
            "wake-to-sit" => &[900, 300, 280, 300, 320, 250, 240, 850],
            "sit-to-sleep" => &[850, 240, 250, 320, 300, 280, 300, 900],
            "sit-to-stand" => &[650, 180, 200, 220, 220, 200, 180, 900],
            "stand-to-walk" => &[180, 120, 120, 120, 120, 120, 120, 140],
            "stop-to-sit" => &[160, 140, 140, 160, 180, 180, 200, 900],
            "turn-right-to-left" | "turn-left-to-right" => {
                &[350, 180, 180, 180, 180, 180, 180, 500]
            }
            "head-tilt" | "raise-paw" => &[250, 190, 190, 240, 550, 240, 190, 350],
            "groom" => {
                if count == 10 {
                    &GROOM_DURATIONS_MS
                } else {
                    return vec![320; count];
                }
            }
            "crouch" => return vec![1050; count],
            _ => return vec![350; count],
        };
        let fallback = *base.last().unwrap_or(&350);
        (0..count)
            .map(|i| base.get(i).copied().unwrap_or(fallback))
            .collect()
    }

    fn build_pose_frame_right_owned(
        pose_name: &str,
        pose_index: usize,
        landmark_clip: &str,
        landmark_index: usize,
        mut raw: Vec<u8>,
        landmarks: &LandmarkBook,
    ) -> Arc<PoseFrame> {
        for px in raw.chunks_exact_mut(4) {
            let a = px[3];
            if a == 0 {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[0] = 0;
                    px[1] = 0;
                    px[2] = 0;
                }
            } else if a != 255 {
                let a16 = a as u16;
                px[0] = ((px[0] as u16 * a16 + 127) / 255) as u8;
                px[1] = ((px[1] as u16 * a16 + 127) / 255) as u8;
                px[2] = ((px[2] as u16 * a16 + 127) / 255) as u8;
            }
        }
        let premul: Box<[u8; FRAME_BYTES]> = raw
            .into_boxed_slice()
            .try_into()
            .expect("256x256 RGBA frame buffer");
        let lm = landmarks
            .query(landmark_clip, landmark_index as f64)
            .unwrap_or_else(|| LandmarkBook::analyze_rgba_fallback(&premul));

        Arc::new(PoseFrame {
            pixels: premul,
            pose: Some(PoseRef {
                name: pose_name.to_string(),
                position: pose_index as f64,
            }),
            landmark: lm,
        })
    }

    fn build_pose_frame_right(
        pose_name: &str,
        pose_index: usize,
        landmark_clip: &str,
        landmark_index: usize,
        straight_rgba: &[u8; FRAME_BYTES],
        landmarks: &LandmarkBook,
    ) -> Arc<PoseFrame> {
        let mut premul = Box::new([0u8; FRAME_BYTES]);
        for (dst, src) in premul.chunks_exact_mut(4).zip(straight_rgba.chunks_exact(4)) {
            match src[3] {
                0 => {}
                255 => dst.copy_from_slice(src),
                a => {
                    let a16 = a as u16;
                    dst[0] = ((src[0] as u16 * a16 + 127) / 255) as u8;
                    dst[1] = ((src[1] as u16 * a16 + 127) / 255) as u8;
                    dst[2] = ((src[2] as u16 * a16 + 127) / 255) as u8;
                    dst[3] = a;
                }
            }
        }
        let lm = landmarks
            .query(landmark_clip, landmark_index as f64)
            .unwrap_or_else(|| LandmarkBook::analyze_rgba_fallback(&premul));

        Arc::new(PoseFrame {
            pixels: premul,
            pose: Some(PoseRef {
                name: pose_name.to_string(),
                position: pose_index as f64,
            }),
            landmark: lm,
        })
    }

    fn mirror_pose_frame(right: &PoseFrame) -> Arc<PoseFrame> {
        let mut flip_buf: Box<[u8; FRAME_BYTES]> = vec![0u8; FRAME_BYTES]
            .into_boxed_slice()
            .try_into()
            .expect("256x256 RGBA frame buffer");
        Self::mirror_pixels(&right.pixels, &mut flip_buf);
        let pose = right.pose.as_ref().map(|p| PoseRef {
            name: format!("{}-left", p.name),
            position: p.position,
        });
        Arc::new(PoseFrame {
            pixels: flip_buf,
            pose,
            landmark: right.landmark.mirrored(),
        })
    }

    fn load_key_clip(
        keys_dir: &Path,
        name: &str,
        count: usize,
        durations_ms: Vec<u32>,
        landmarks: &Arc<LandmarkBook>,
    ) -> Result<ClipData, String> {
        let mut sources = Vec::with_capacity(count);
        for f in 0..count {
            let path = resolve_key_image_path(keys_dir, &format!("{name}-{f:02}"));
            let (width, height) = read_image_dimensions(&path)?;
            if width != FRAME_SIZE as u32 || height != FRAME_SIZE as u32 {
                return Err(format!("关键画格尺寸非 256x256: {:?}", path));
            }
            sources.push(FrameSource::ImageFile {
                path,
                pose_name: name.to_string(),
                pose_index: f,
                landmark_clip: name.to_string(),
                landmark_index: f,
            });
        }
        let avg_ms = durations_ms.iter().copied().sum::<u32>().max(1) as f64
            / durations_ms.len().max(1) as f64;
        let fps = 1000.0 / avg_ms;
        Ok(ClipData::from_sources(
            name.to_string(),
            fps,
            sources,
            durations_ms,
            Arc::clone(landmarks),
        ))
    }

    fn load_custom_gifs_from_dir(
        actions_dir: &Path,
        landmarks: &Arc<LandmarkBook>,
        clips: &mut HashMap<String, ClipData>,
    ) {
        let Ok(entries) = std::fs::read_dir(actions_dir) else {
            return;
        };
        let mut gif_paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
            })
            .collect();
        gif_paths.sort_by(|a, b| {
            let a_key = a
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let b_key = b
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            a_key.cmp(&b_key).then_with(|| a.file_name().cmp(&b.file_name()))
        });

        let mut remaining_budget = MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES;
        for path in gif_paths {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if matches!(
                stem,
                "01-sit-blink"
                    | "02-sleep-breathe"
                    | "03-walk-right"
                    | "04-wake-to-stand"
                    | "05-stretch"
                    | "06-groom"
                    | "07-play"
                    | "08-roll"
                    | "09-petted-head"
                    | "10-eat"
            ) {
                continue;
            }
            if remaining_budget < FRAME_BYTES {
                eprintln!(
                    "[pawkit-pet] 跳过自定义动图 {:?}: 累计解码内存预算已耗尽（上限 {} 字节）",
                    path, MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES
                );
                continue;
            }
            match Self::load_gif_clip_with_budget(
                &path,
                stem,
                landmarks.as_ref(),
                MAX_CUSTOM_GIF_FRAMES,
                remaining_budget,
            ) {
                Ok((clip, consumed_bytes)) => {
                    remaining_budget = remaining_budget.saturating_sub(consumed_bytes);
                    clips.insert(stem.to_string(), clip);
                }
                Err(err) => {
                    eprintln!("[pawkit-pet] 跳过自定义动图 {:?}: {err}", path);
                }
            }
        }
    }

    /// 纯 Rust 原生 `.gif` 动图解码器（基于 `weezl` LZW，支持 GIF87a/GIF89a 帧延迟、透明色与处置方式）。
    pub fn load_gif_clip(
        gif_path: &Path,
        name: &str,
        landmarks: &LandmarkBook,
    ) -> Result<ClipData, String> {
        let (clip, _) = Self::load_gif_clip_with_budget(
            gif_path,
            name,
            landmarks,
            MAX_CUSTOM_GIF_FRAMES,
            MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES,
        )?;
        Ok(clip)
    }

    fn load_gif_clip_with_budget(
        gif_path: &Path,
        name: &str,
        landmarks: &LandmarkBook,
        max_frames: usize,
        remaining_decoded_bytes: usize,
    ) -> Result<(ClipData, usize), String> {
        let file_len = std::fs::metadata(gif_path)
            .map_err(|e| format!("读取动图元数据 {:?} 失败: {e}", gif_path))?
            .len();
        if file_len > MAX_CUSTOM_GIF_FILE_BYTES {
            return Err(format!(
                "动图 {:?} 文件大小 {} 字节超过上限 {} 字节",
                gif_path, file_len, MAX_CUSTOM_GIF_FILE_BYTES
            ));
        }
        let bytes =
            std::fs::read(gif_path).map_err(|e| format!("读取动图 {:?} 失败: {e}", gif_path))?;
        if bytes.len() as u64 > MAX_CUSTOM_GIF_FILE_BYTES {
            return Err(format!(
                "动图 {:?} 文件大小 {} 字节超过上限 {} 字节",
                gif_path,
                bytes.len(),
                MAX_CUSTOM_GIF_FILE_BYTES
            ));
        }
        if bytes.len() < 13 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
            return Err(format!("无效的 GIF 文件头: {:?}", gif_path));
        }
        let screen_w = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        let screen_h = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        if screen_w == 0 || screen_h == 0 || screen_w > 2048 || screen_h > 2048 {
            return Err(format!("不支持的 GIF 尺寸 {screen_w}x{screen_h}: {:?}", gif_path));
        }
        let packed = bytes[10];
        let mut pos = 13usize;
        let global_palette = if (packed & 0x80) != 0 {
            let entries = 1usize << ((packed & 0x07) + 1);
            let byte_len = entries * 3;
            if pos + byte_len > bytes.len() {
                return Err("GIF 全局调色板截断".into());
            }
            let pal = bytes[pos..pos + byte_len].to_vec();
            pos += byte_len;
            Some(pal)
        } else {
            None
        };

        let mut canvas = vec![0u8; screen_w * screen_h * 4];
        let mut sources = Vec::new();
        let mut durations_ms = Vec::new();
        let mut decoded_bytes: usize = 0;

        let mut delay_ms: u32 = 100;
        let mut trans_idx: Option<u8> = None;
        let mut disposal: u8 = 0;

        while pos < bytes.len() {
            let marker = bytes[pos];
            pos += 1;
            match marker {
                0x3B => break,
                0x21 => {
                    if pos >= bytes.len() {
                        break;
                    }
                    let ext_label = bytes[pos];
                    pos += 1;
                    if ext_label == 0xF9 {
                        if pos < bytes.len() {
                            let blk_len = bytes[pos] as usize;
                            pos += 1;
                            if blk_len >= 4 && pos + blk_len <= bytes.len() {
                                let gce = bytes[pos];
                                disposal = (gce >> 2) & 0x07;
                                let delay_cs =
                                    u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as u32;
                                delay_ms = (delay_cs * 10).max(20);
                                trans_idx = if (gce & 0x01) != 0 {
                                    Some(bytes[pos + 3])
                                } else {
                                    None
                                };
                            }
                            pos = (pos + blk_len).min(bytes.len());
                        }
                        while pos < bytes.len() {
                            let n = bytes[pos] as usize;
                            pos += 1;
                            if n == 0 {
                                break;
                            }
                            pos = (pos + n).min(bytes.len());
                        }
                    } else {
                        while pos < bytes.len() {
                            let n = bytes[pos] as usize;
                            pos += 1;
                            if n == 0 {
                                break;
                            }
                            pos = (pos + n).min(bytes.len());
                        }
                    }
                }
                0x2C => {
                    if pos + 9 > bytes.len() {
                        break;
                    }
                    if sources.len() >= max_frames {
                        return Err(format!(
                            "动图 {:?} 帧数超过上限 {} 帧",
                            gif_path, max_frames
                        ));
                    }
                    let next_decoded_bytes = decoded_bytes.saturating_add(FRAME_BYTES);
                    if next_decoded_bytes > remaining_decoded_bytes {
                        return Err(format!(
                            "动图 {:?} 解码后内存 {} 字节超过剩余预算 {} 字节",
                            gif_path, next_decoded_bytes, remaining_decoded_bytes
                        ));
                    }
                    let fx = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                    let fy = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
                    let fw = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
                    let fh = u16::from_le_bytes([bytes[pos + 6], bytes[pos + 7]]) as usize;
                    let ipacked = bytes[pos + 8];
                    pos += 9;

                    let local_palette = if (ipacked & 0x80) != 0 {
                        let entries = 1usize << ((ipacked & 0x07) + 1);
                        let byte_len = entries * 3;
                        if pos + byte_len > bytes.len() {
                            return Err("GIF 局部调色板截断".into());
                        }
                        let pal = bytes[pos..pos + byte_len].to_vec();
                        pos += byte_len;
                        Some(pal)
                    } else {
                        None
                    };
                    if pos >= bytes.len() {
                        break;
                    }
                    let min_code_size = bytes[pos];
                    pos += 1;
                    if !(2..=11).contains(&min_code_size) {
                        return Err(format!(
                            "无效的 GIF LZW 码长 {min_code_size}: {:?}",
                            gif_path
                        ));
                    }
                    let mut compressed = Vec::new();
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        let end = (pos + n).min(bytes.len());
                        compressed.extend_from_slice(&bytes[pos..end]);
                        pos = end;
                    }

                    let palette = local_palette
                        .as_deref()
                        .or(global_palette.as_deref())
                        .ok_or_else(|| "GIF 缺少调色板".to_string())?;
                    let mut decoder =
                        weezl::decode::Decoder::new(weezl::BitOrder::Lsb, min_code_size);
                    let indices = decoder
                        .decode(&compressed)
                        .map_err(|e| format!("GIF LZW 解码失败: {e}"))?;

                    let prev_canvas = if disposal == 3 {
                        Some(canvas.clone())
                    } else {
                        None
                    };

                    let interlaced = (ipacked & 0x40) != 0;
                    let mut row_map = Vec::with_capacity(fh);
                    if interlaced {
                        for (start, step) in [(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
                            let mut r = start;
                            while r < fh {
                                row_map.push(r);
                                r += step;
                            }
                        }
                    } else {
                        row_map.extend(0..fh);
                    }

                    for (src_row, &dst_rel_y) in row_map.iter().enumerate() {
                        let cy = fy + dst_rel_y;
                        if cy >= screen_h {
                            continue;
                        }
                        let row_base = src_row * fw;
                        for dx in 0..fw {
                            let cx = fx + dx;
                            if cx >= screen_w || row_base + dx >= indices.len() {
                                continue;
                            }
                            let cidx = indices[row_base + dx];
                            if Some(cidx) == trans_idx {
                                continue;
                            }
                            let p_off = cidx as usize * 3;
                            if p_off + 2 < palette.len() {
                                let dst_off = (cy * screen_w + cx) * 4;
                                canvas[dst_off] = palette[p_off];
                                canvas[dst_off + 1] = palette[p_off + 1];
                                canvas[dst_off + 2] = palette[p_off + 2];
                                canvas[dst_off + 3] = 255;
                            }
                        }
                    }

                    let mut frame_256 = Self::fit_rgba_to_256(&canvas, screen_w, screen_h);
                    Self::key_light_neutral_bg_if_opaque(&mut frame_256);
                    Self::soften_binary_gif_alpha(&mut frame_256);
                    let frame_idx = sources.len();
                    let right = Self::build_pose_frame_right(
                        name, frame_idx, name, frame_idx, &frame_256, landmarks,
                    );
                    sources.push(FrameSource::Eager(right));
                    durations_ms.push(delay_ms);
                    decoded_bytes = next_decoded_bytes;

                    if disposal == 2 {
                        for ry in 0..fh {
                            let cy = fy + ry;
                            if cy >= screen_h {
                                continue;
                            }
                            for rx in 0..fw {
                                let cx = fx + rx;
                                if cx < screen_w {
                                    let dst_off = (cy * screen_w + cx) * 4;
                                    canvas[dst_off..dst_off + 4].fill(0);
                                }
                            }
                        }
                    } else if let Some(prev) = prev_canvas {
                        canvas = prev;
                    }

                    delay_ms = 100;
                    trans_idx = None;
                    disposal = 0;
                }
                _ => break,
            }
        }

        if sources.is_empty() {
            return Err(format!("GIF 未解码出任何有效画格: {:?}", gif_path));
        }
        let avg_ms =
            durations_ms.iter().copied().sum::<u32>().max(1) as f64 / durations_ms.len() as f64;
        Ok((
            ClipData::from_sources(
                name.to_string(),
                1000.0 / avg_ms,
                sources,
                durations_ms,
                Arc::new(landmarks.clone()),
            ),
            decoded_bytes,
        ))
    }

    fn fit_rgba_to_256(src: &[u8], w: usize, h: usize) -> Box<[u8; FRAME_BYTES]> {
        let mut out = Box::new([0u8; FRAME_BYTES]);
        if w == FRAME_SIZE && h == FRAME_SIZE {
            out.copy_from_slice(src);
            return out;
        }
        let rgba = image::RgbaImage::from_raw(w as u32, h as u32, src.to_vec())
            .expect("valid GIF canvas dimensions");
        let resized = image::imageops::resize(
            &rgba,
            FRAME_SIZE as u32,
            FRAME_SIZE as u32,
            image::imageops::FilterType::Triangle,
        );
        out.copy_from_slice(resized.as_raw());
        out
    }

    /// 快速读取 GIF 每帧原生延迟（毫秒），避免无谓像素解码。
    fn read_gif_durations_ms(gif_path: &Path) -> Result<Vec<u32>, String> {
        let bytes =
            std::fs::read(gif_path).map_err(|e| format!("读取动图 {:?} 失败: {e}", gif_path))?;
        if bytes.len() < 13 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
            return Err(format!("无效的 GIF 文件头: {:?}", gif_path));
        }
        let packed = bytes[10];
        let mut pos = 13usize;
        if (packed & 0x80) != 0 {
            let entries = 1usize << ((packed & 0x07) + 1);
            pos = pos.saturating_add(entries * 3);
        }
        let mut durations = Vec::new();
        let mut delay_ms: u32 = 100;
        while pos < bytes.len() {
            let marker = bytes[pos];
            pos += 1;
            match marker {
                0x3B => break,
                0x21 => {
                    if pos >= bytes.len() {
                        break;
                    }
                    let ext_label = bytes[pos];
                    pos += 1;
                    if ext_label == 0xF9 && pos < bytes.len() {
                        let blk_len = bytes[pos] as usize;
                        pos += 1;
                        if blk_len >= 4 && pos + blk_len <= bytes.len() {
                            let delay_cs =
                                u16::from_le_bytes([bytes[pos + 1], bytes[pos + 2]]) as u32;
                            delay_ms = (delay_cs * 10).max(20);
                        }
                        pos = (pos + blk_len).min(bytes.len());
                    }
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        pos = (pos + n).min(bytes.len());
                    }
                }
                0x2C => {
                    if pos + 9 > bytes.len() {
                        break;
                    }
                    let ipacked = bytes[pos + 8];
                    pos += 9;
                    if (ipacked & 0x80) != 0 {
                        let entries = 1usize << ((ipacked & 0x07) + 1);
                        pos = pos.saturating_add(entries * 3);
                    }
                    if pos >= bytes.len() {
                        break;
                    }
                    pos += 1; // min_code_size
                    while pos < bytes.len() {
                        let n = bytes[pos] as usize;
                        pos += 1;
                        if n == 0 {
                            break;
                        }
                        pos = (pos + n).min(bytes.len());
                    }
                    durations.push(delay_ms);
                    delay_ms = 100;
                }
                _ => break,
            }
        }
        if durations.is_empty() {
            Err(format!("GIF 未包含有效帧延迟: {:?}", gif_path))
        } else {
            Ok(durations)
        }
    }

    /// 若 GIF 帧自带不透明浅灰/米白矩形背景（未设透明索引），从画布四边泛洪抠除背景以防出现白框。
    fn key_light_neutral_bg_if_opaque(rgba: &mut [u8; FRAME_BYTES]) {
        if rgba.chunks_exact(4).any(|px| px[3] < 255) {
            return;
        }
        let mut border_light = 0usize;
        let mut border_total = 0usize;
        for y in 0..FRAME_SIZE {
            for x in 0..FRAME_SIZE {
                if y < 4 || y >= FRAME_SIZE - 4 || x < 4 || x >= FRAME_SIZE - 4 {
                    let i = (y * FRAME_SIZE + x) * 4;
                    let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
                    let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
                    let sat = r.max(g).max(b).saturating_sub(r.min(g).min(b));
                    if lum >= 235.0 && sat <= 18 {
                        border_light += 1;
                    }
                    border_total += 1;
                }
            }
        }
        if border_light * 20 < border_total * 19 {
            return;
        }
        let is_bg_cand = |idx: usize| -> bool {
            let i = idx * 4;
            let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
            let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            let sat = r.max(g).max(b).saturating_sub(r.min(g).min(b));
            lum >= 241.0 && sat <= 13
        };
        let mut visited = vec![false; FRAME_SIZE * FRAME_SIZE];
        let mut queue = std::collections::VecDeque::with_capacity(4096);
        for x in 0..FRAME_SIZE {
            for y in [0usize, FRAME_SIZE - 1] {
                let idx = y * FRAME_SIZE + x;
                if is_bg_cand(idx) && !visited[idx] {
                    visited[idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        for y in 0..FRAME_SIZE {
            for x in [0usize, FRAME_SIZE - 1] {
                let idx = y * FRAME_SIZE + x;
                if is_bg_cand(idx) && !visited[idx] {
                    visited[idx] = true;
                    queue.push_back(idx);
                }
            }
        }
        while let Some(idx) = queue.pop_front() {
            let x = idx % FRAME_SIZE;
            let y = idx / FRAME_SIZE;
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < FRAME_SIZE && ny < FRAME_SIZE {
                    let nidx = ny * FRAME_SIZE + nx;
                    if !visited[nidx] && is_bg_cand(nidx) {
                        visited[nidx] = true;
                        queue.push_back(nidx);
                    }
                }
            }
        }
        for (idx, is_bg) in visited.into_iter().enumerate() {
            if is_bg {
                rgba[idx * 4..idx * 4 + 4].fill(0);
            }
        }
    }

    fn soften_binary_gif_alpha(rgba: &mut [u8; FRAME_BYTES]) {
        if rgba.chunks_exact(4).any(|px| (1..=254).contains(&px[3])) {
            return;
        }
        let mut orig_a = [0u8; FRAME_SIZE * FRAME_SIZE];
        for (dst, src) in orig_a.iter_mut().zip(rgba.chunks_exact(4)) {
            *dst = src[3];
        }
        for y in 0..FRAME_SIZE {
            let oy = y.saturating_sub(1);
            let dy = (y + 1).min(FRAME_SIZE - 1);
            for x in 0..FRAME_SIZE {
                let idx = y * FRAME_SIZE + x;
                let a = orig_a[idx] as u32;
                if a == 0 {
                    continue;
                }
                let ox = x.saturating_sub(1);
                let rx = (x + 1).min(FRAME_SIZE - 1);
                let card = (orig_a[oy * FRAME_SIZE + x] > 0) as u32
                    + (orig_a[dy * FRAME_SIZE + x] > 0) as u32
                    + (orig_a[y * FRAME_SIZE + ox] > 0) as u32
                    + (orig_a[y * FRAME_SIZE + rx] > 0) as u32;
                if card < 4 {
                    let diag = (orig_a[oy * FRAME_SIZE + ox] > 0) as u32
                        + (orig_a[oy * FRAME_SIZE + rx] > 0) as u32
                        + (orig_a[dy * FRAME_SIZE + ox] > 0) as u32
                        + (orig_a[dy * FRAME_SIZE + rx] > 0) as u32;
                    let new_a = ((a * (8 + 2 * card + diag) + 12) / 24).clamp(1, 255) as u8;
                    rgba[idx * 4 + 3] = new_a;
                }
            }
        }
    }

    fn load_props(props_path: &Path) -> Result<[CroppedProp; 3], String> {
        let sheet = decode_image_file(props_path)
            .map_err(|e| format!("读取场景道具 {:?} 失败: {e}", props_path))?
            .into_rgba8();
        let cw = sheet.width() as usize / 2;
        let ch = sheet.height() as usize / 2;
        let raw = sheet.as_raw();
        let stride = sheet.width() as usize * 4;

        let mut out = Vec::with_capacity(3);
        for i in 0..3usize {
            let ox = (i % 2) * cw;
            let oy = (i / 2) * ch;
            let (mut left, mut top, mut right, mut bottom) = (cw, ch, 0usize, 0usize);
            let mut occupied_cols = vec![false; cw];
            let mut found = false;
            for y in 0..ch {
                for x in 0..cw {
                    let a = raw[(oy + y) * stride + (ox + x) * 4 + 3];
                    if a >= 180 {
                        occupied_cols[x] = true;
                        left = left.min(x);
                        top = top.min(y);
                        right = right.max(x);
                        bottom = bottom.max(y);
                        found = true;
                    }
                }
            }
            if !found {
                return Err(format!("道具格 #{i} 为空白图像"));
            }
            // 原道具图中的饭碗左边缘混入了隔着透明空隙的细小残影。
            // 只有细窄残影、宽空隙和完整碗同时存在时才修正，避免裁掉自定义道具。
            if i == 1 {
                let first_end = (left..=right)
                    .find(|&x| !occupied_cols[x])
                    .unwrap_or(right + 1);
                if first_end <= right {
                    let next = (first_end..=right)
                        .find(|&x| occupied_cols[x])
                        .unwrap_or(right + 1);
                    if first_end - left <= cw / 20
                        && next.saturating_sub(first_end) >= cw / 20
                        && right.saturating_sub(next) >= cw / 2
                    {
                        left = next;
                    }
                }
            }
            let left = left.saturating_sub(5);
            let top = top.saturating_sub(5);
            let right = (right + 5).min(cw - 1);
            let bottom = (bottom + 5).min(ch - 1);
            let pw = right - left + 1;
            let ph = bottom - top + 1;
            let cropped = image::imageops::crop_imm(
                &sheet,
                (ox + left) as u32,
                (oy + top) as u32,
                pw as u32,
                ph as u32,
            )
            .to_image();
            let scaled = Self::downscale_if_oversized(cropped, PROP_MAX_DIM);
            out.push(CroppedProp::from_rgba(scaled));
        }
        Ok(out.try_into().ok().unwrap())
    }

    fn load_single_prop(prop_path: &Path) -> Result<CroppedProp, String> {
        let img = decode_image_file(prop_path)
            .map_err(|e| format!("读取独立道具 {:?} 失败: {e}", prop_path))?
            .into_rgba8();
        if img.width() == 0 || img.height() == 0 {
            return Err(format!("独立道具尺寸为空: {:?}", prop_path));
        }
        let scaled = Self::downscale_if_oversized(img, PROP_MAX_DIM);
        Ok(CroppedProp::from_rgba(scaled))
    }

    fn downscale_if_oversized(img: image::RgbaImage, max_dim: u32) -> image::RgbaImage {
        let (w, h) = img.dimensions();
        let longest = w.max(h);
        if longest <= max_dim {
            return img;
        }
        let scale = max_dim as f64 / longest as f64;
        let new_w = ((w as f64 * scale).round() as u32).clamp(1, max_dim);
        let new_h = ((h as f64 * scale).round() as u32).clamp(1, max_dim);
        image::imageops::resize(&img, new_w, new_h, image::imageops::FilterType::Lanczos3)
    }

    #[inline]
    pub fn mirror_pixels(src: &[u8; FRAME_BYTES], dst: &mut [u8; FRAME_BYTES]) {
        for y in 0..FRAME_SIZE {
            let row = y * FRAME_SIZE * 4;
            for x in 0..FRAME_SIZE {
                let s = row + x * 4;
                if src[s + 3] == 0 && src[s] == 0 && src[s + 1] == 0 && src[s + 2] == 0 {
                    continue;
                }
                let d = row + (FRAME_SIZE - 1 - x) * 4;
                dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
    }

    /// Draw the installed cat's walk cycle with its feet on the real window side.
    /// The normal frame LRU bounds these temporary rotations just like mirrored poses.
    pub fn wall_stride(&self, time: f64, angle: crate::window_perch::WallAngle, left: bool) -> Arc<PoseFrame> {
        self.window_stride(time, angle, left, None)
    }

    pub(crate) fn window_stride(
        &self,
        time: f64,
        angle: crate::window_perch::WallAngle,
        left: bool,
        corner: Option<i16>,
    ) -> Arc<PoseFrame> {
        let (index, _, _) = self.clips["walk"].sample(time, false, false);
        if angle.0 == 0 {
            return self.key_frame("walk", index, left);
        }
        let direction_key = index * 46 + usize::from(angle.0);
        let (name, key) = match corner {
            Some(distance) => ("window-corner-stride", direction_key * 256 + usize::from((distance.clamp(-128, 127) + 128) as u8)),
            None => ("window-wall-stride", direction_key),
        };
        if let Some(hit) = self
            .frame_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name, key, left)
        {
            return hit;
        }
        let walk = self.key_frame("walk", index, false);
        let warp = StrideWarp::new(angle, corner);
        let mut pixels: Box<[u8; FRAME_BYTES]> =
            vec![0; FRAME_BYTES].into_boxed_slice().try_into().unwrap();
        for (i, out) in pixels.chunks_exact_mut(4).enumerate() {
            let x = (i % FRAME_SIZE) as f64;
            let y = (i / FRAME_SIZE) as f64;
            let (sx, sy) = warp.source(if left { 255.0 - x } else { x }, y);
            let rgba = Self::sample_rgba_bilinear(&walk.pixels, sx as f32, sy as f32);
            for (out_c, v) in out.iter_mut().zip(rgba) {
                *out_c = v.round() as u8;
            }
        }
        let point = |[x, y]: [f32; 2]| {
            let [rx, ry] = warp.project(f64::from(x), f64::from(y));
            [rx as f32, ry as f32]
        };
        let mut mark = FrameLandmark {
            face: point(walk.landmark.face),
            eyes: walk.landmark.eyes.iter().copied().map(point).collect(),
        };
        if left {
            mark = mark.mirrored();
        }
        let frame = Arc::new(PoseFrame {
            pixels,
            pose: Some(PoseRef {
                name: if left {
                    format!("{name}-left")
                } else {
                    name.to_owned()
                },
                position: key as f64,
            }),
            landmark: mark,
        });
        self.frame_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((name.to_owned(), key, left), frame.clone());
        frame
    }

    /// The launch drawings in older role packs have different canvas origins. Register
    /// their silhouettes to the crouch so switching drawings cannot create another apex.
    pub fn hop_registration(&self, index: usize, left: bool) -> [f64; 2] {
        let corrections = self.hop_offsets.get_or_init(|| {
            let center = |index| {
                let frame = self.key_frame(crate::window_perch::CLIP, index, false);
                let (mut x, mut y, mut mass) = (0_u64, 0_u64, 0_u64);
                for (i, pixel) in frame.pixels.chunks_exact(4).enumerate() {
                    let a = u64::from(pixel[3]);
                    x += (i % FRAME_SIZE) as u64 * a;
                    y += (i / FRAME_SIZE) as u64 * a;
                    mass += a;
                }
                [x as f64 / mass.max(1) as f64, y as f64 / mass.max(1) as f64]
            };
            let coil = center(1);
            [2, 3].map(|idx| {
                let at = center(idx);
                [(coil[0] - at[0]) * 1.25, (coil[1] - at[1]) * 1.25]
            })
        });
        let [x, y] = corrections[index - 2];
        [if left { -x } else { x }, y]
    }

    pub fn key_frame(&self, name: &str, index: usize, flip: bool) -> Arc<PoseFrame> {
        let clip = &self.clips[name];
        let idx = index.min(clip.frame_count().saturating_sub(1));

        if name == "walk" {
            if flip {
                let mut cache = self
                    .frame_cache
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(hit) = cache.get(name, idx, true) {
                    return hit;
                }
            }
            let right = {
                let cached = {
                    let walk = self
                        .walk_right_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    walk.get(idx).and_then(|slot| slot.as_ref().cloned())
                };
                match cached {
                    Some(hit) => hit,
                    None => {
                        let decoded = clip.decode_right(idx, &self.landmarks);
                        let mut walk = self
                            .walk_right_cache
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if walk.len() <= idx {
                            walk.resize(clip.frame_count(), None);
                        }
                        walk[idx] = Some(decoded.clone());
                        decoded
                    }
                }
            };
            if !flip {
                return right;
            }
            let mirrored = Self::mirror_pose_frame(&right);
            let mut cache = self
                .frame_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            cache.insert((name.to_string(), idx, true), mirrored.clone());
            return mirrored;
        }

        let cached_right = {
            let mut cache = self
                .frame_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = cache.get(name, idx, flip) {
                return hit;
            }
            if flip {
                cache.peek(name, idx, false)
            } else {
                None
            }
        };

        let frame = if flip {
            let right = cached_right.unwrap_or_else(|| clip.decode_right(idx, &self.landmarks));
            Self::mirror_pose_frame(&right)
        } else {
            clip.decode_right(idx, &self.landmarks)
        };

        let mut cache = self
            .frame_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.insert((name.to_string(), idx, flip), frame.clone());
        frame
    }

    /// 离散清晰切换：同序列内按整数画格步进，跨序列在中点直接切换到清晰关键帧，彻底消除半透明叠化重影与光流糊脸。
    pub fn between(
        &mut self,
        first: &Arc<PoseFrame>,
        second: &Arc<PoseFrame>,
        amount: f64,
    ) -> Arc<PoseFrame> {
        if Arc::ptr_eq(first, second) || amount <= 0.001 {
            return first.clone();
        }
        if amount >= 0.999 {
            return second.clone();
        }
        if let (Some(pa), Some(pb)) = (&first.pose, &second.pose) {
            if pa.name == pb.name {
                let (base, flip) = match pa.name.strip_suffix("-left") {
                    Some(b) => (b, true),
                    None => (pa.name.as_str(), false),
                };
                if let Some(clip) = self.clips.get(base) {
                    let pos = pa.position + (pb.position - pa.position) * amount.clamp(0.0, 1.0);
                    let idx = (pos.round() as isize).clamp(0, clip.frame_count() as isize - 1)
                        as usize;
                    return self.key_frame(base, idx, flip);
                }
            }
        }
        if amount < 0.5 {
            first.clone()
        } else {
            second.clone()
        }
    }

    pub fn sample_clip(
        &mut self,
        name: &str,
        time: f64,
        transition: bool,
        reverse: bool,
        flip: bool,
    ) -> Arc<PoseFrame> {
        let (ia, ib, mix) = self.clips[name].sample(time, transition, reverse);
        if ia == ib || mix <= 0.001 {
            return self.key_frame(name, ia, flip);
        }
        let fa = self.key_frame(name, ia, flip);
        let fb = self.key_frame(name, ib, flip);
        self.between(&fa, &fb, mix)
    }

    #[inline]
    pub fn has_clip(&self, name: &str) -> bool {
        self.clips.contains_key(name)
    }

    #[inline]
    fn sample_rgba_bilinear(src: &[u8; FRAME_BYTES], sx: f32, sy: f32) -> [f32; 4] {
        if !(0.0..=255.0).contains(&sx) || !(0.0..=255.0).contains(&sy) {
            return [0.0; 4];
        }
        let sx_c = sx.min(254.999);
        let sy_c = sy.min(254.999);
        let x0 = sx_c as usize;
        let y0 = sy_c as usize;
        let tx = sx_c - x0 as f32;
        let ty = sy_c - y0 as f32;
        let i00 = (y0 * FRAME_SIZE + x0) * 4;
        let i10 = i00 + 4;
        let i01 = i00 + FRAME_SIZE * 4;
        let i11 = i01 + 4;
        let mut out = [0.0f32; 4];
        for c in 0..4 {
            let top = src[i00 + c] as f32 * (1.0 - tx) + src[i10 + c] as f32 * tx;
            let bot = src[i01 + c] as f32 * (1.0 - tx) + src[i11 + c] as f32 * tx;
            out[c] = top * (1.0 - ty) + bot * ty;
        }
        out
    }

    /// 睡眠状态下的 `4.8s` 周期、`0.42px` 微幅局部腹部呼吸起伏（有界缓存最多 8 级离散步，切换模式自动清理）。
    pub fn breathe(&mut self, sleep_frame: &Arc<PoseFrame>, life_time: f64) -> Arc<PoseFrame> {
        let lift = 0.21 * (1.0 - (life_time * std::f64::consts::TAU / 4.8).cos());
        let step = ((lift / 0.42) * BREATH_STEPS as f64)
            .round()
            .clamp(0.0, BREATH_STEPS as f64) as usize;
        if step == 0 {
            return sleep_frame.clone();
        }
        if let Some(cached) = self.breath_cache.get(false, step) {
            return cached;
        }
        let mut out = Box::new([0u8; FRAME_BYTES]);
        for y in 0..FRAME_SIZE {
            let local_y = y as f64 * 320.0 / FRAME_SIZE as f64;
            for x in 0..FRAME_SIZE {
                let local_x = x as f64 * 320.0 / FRAME_SIZE as f64;
                let weight = (-((local_x - 120.0) / 47.0).powi(2)
                    - ((local_y - 260.0) / 26.0).powi(2))
                .exp();
                let sy = y as f32
                    + (weight
                        * (step as f64 / BREATH_STEPS as f64)
                        * 0.42
                        * FRAME_SIZE as f64
                        / 320.0) as f32;
                let px = Self::sample_rgba_bilinear(&sleep_frame.pixels, x as f32, sy);
                let i = (y * FRAME_SIZE + x) * 4;
                for c in 0..4 {
                    out[i + c] = (px[c] + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
        let built = Arc::new(PoseFrame {
            pixels: out,
            pose: sleep_frame.pose.clone(),
            landmark: sleep_frame.landmark.clone(),
        });
        self.breath_cache.insert(false, step, built.clone());
        built
    }

    /// 揣手趴卧 (`crouch`) 状态下的 `5.6s` 周期、`0.36px` 微幅胸背呼吸起伏（保留 32-bit 蓝眼睛与地面稳固脚垫）。
    pub fn breathe_crouch(
        &mut self,
        crouch_frame: &Arc<PoseFrame>,
        life_time: f64,
    ) -> Arc<PoseFrame> {
        let lift = 0.18 * (1.0 - (life_time * std::f64::consts::TAU / 5.6).cos());
        let step = ((lift / 0.36) * BREATH_STEPS as f64)
            .round()
            .clamp(0.0, BREATH_STEPS as f64) as usize;
        if step == 0 {
            return crouch_frame.clone();
        }
        if let Some(cached) = self.breath_cache.get(true, step) {
            return cached;
        }
        let mut out = Box::new([0u8; FRAME_BYTES]);
        for y in 0..FRAME_SIZE {
            if y >= 236 {
                let row = y * FRAME_SIZE * 4;
                out[row..row + FRAME_SIZE * 4]
                    .copy_from_slice(&crouch_frame.pixels[row..row + FRAME_SIZE * 4]);
                continue;
            }
            let local_y = y as f64 * 320.0 / FRAME_SIZE as f64;
            for x in 0..FRAME_SIZE {
                let local_x = x as f64 * 320.0 / FRAME_SIZE as f64;
                let weight = (-((local_x - 142.0) / 52.0).powi(2)
                    - ((local_y - 236.0) / 28.0).powi(2))
                .exp();
                let sy = y as f32
                    + (weight
                        * (step as f64 / BREATH_STEPS as f64)
                        * 0.36
                        * FRAME_SIZE as f64
                        / 320.0) as f32;
                let px = Self::sample_rgba_bilinear(&crouch_frame.pixels, x as f32, sy);
                let i = (y * FRAME_SIZE + x) * 4;
                for c in 0..4 {
                    out[i + c] = (px[c] + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
        let built = Arc::new(PoseFrame {
            pixels: out,
            pose: crouch_frame.pose.clone(),
            landmark: crouch_frame.landmark.clone(),
        });
        self.breath_cache.insert(true, step, built.clone());
        built
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-jb6-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn frame_lru_cache_stays_bounded_across_clips_and_orientations() {
        let paths = AssetPaths::discover().expect("discover assets");
        let atlas = Jb6Atlas::load(&paths).expect("load atlas");
        assert_eq!(
            atlas.frame_cache.lock().unwrap().len(),
            0,
            "加载图集时不应预解码任何画格像素"
        );

        let mut sampled = 0usize;
        for clip_name in [
            "frontsit",
            "walk",
            "sleep",
            "stretch",
            "groom",
            "pet-head",
            "play",
            "roll",
        ] {
            let count = atlas.clips[clip_name].frame_count();
            for flip in [false, true] {
                for idx in 0..count {
                    let frame = atlas.key_frame(clip_name, idx, flip);
                    let expected_name = if flip {
                        format!("{clip_name}-left")
                    } else {
                        clip_name.to_string()
                    };
                    assert_eq!(
                        frame.pose.as_ref().map(|p| p.name.as_str()),
                        Some(expected_name.as_str())
                    );
                    assert_eq!(frame.pose.as_ref().map(|p| p.position), Some(idx as f64));
                    sampled += 1;
                    let cache_len = atlas.frame_cache.lock().unwrap().len();
                    assert!(
                        cache_len <= FRAME_CACHE_CAPACITY,
                        "LRU 缓存不应超过 {FRAME_CACHE_CAPACITY}，实际 {cache_len}"
                    );
                }
            }
        }
        assert!(sampled > 40, "应采样超过 40 个画格，实际 {sampled}");
        assert_eq!(atlas.frame_cache.lock().unwrap().len(), FRAME_CACHE_CAPACITY);

        // 验证 pet-head 的懒拼接端点与镜像一致性
        assert_eq!(atlas.clips["pet-head"].frame_count(), 12);
        let front0 = atlas.key_frame("frontsit", 0, false);
        let nuzzle0 = atlas.key_frame("pet-head", 0, false);
        let nuzzle11 = atlas.key_frame("pet-head", 11, false);
        assert_eq!(nuzzle0.pixels, front0.pixels);
        assert_eq!(nuzzle11.pixels, front0.pixels);
        assert_eq!(
            nuzzle0.pose.as_ref(),
            Some(&PoseRef {
                name: "pet-head".into(),
                position: 0.0,
            })
        );
        let nuzzle0_left = atlas.key_frame("pet-head", 0, true);
        let mut expected_flip = Box::new([0u8; FRAME_BYTES]);
        Jb6Atlas::mirror_pixels(&nuzzle0.pixels, &mut expected_flip);
        assert_eq!(nuzzle0_left.pixels, expected_flip);
        assert_eq!(nuzzle0_left.landmark, nuzzle0.landmark.mirrored());
    }

    #[test]
    fn breath_cache_stays_bounded_and_evicts_inactive_mode() {
        let paths = AssetPaths::discover().expect("discover assets");
        let mut atlas = Jb6Atlas::load(&paths).expect("load atlas");
        let sleep_f = atlas.key_frame("sleep", 0, false);
        let crouch_f = atlas.key_frame("crouch", 0, false);

        for i in 0..48 {
            let t = i as f64 * 0.1;
            let _ = atlas.breathe(&sleep_f, t);
            assert!(
                atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY,
                "sleep 呼吸缓存超限: {}",
                atlas.breath_cache.len()
            );
        }
        assert!(atlas.breath_cache.len() > 0);
        assert!(atlas
            .breath_cache
            .entries
            .iter()
            .all(|((is_crouch, _), _)| !*is_crouch));

        for i in 0..48 {
            let t = i as f64 * 0.12;
            let _ = atlas.breathe_crouch(&crouch_f, t);
            assert!(
                atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY,
                "crouch 呼吸缓存超限: {}",
                atlas.breath_cache.len()
            );
        }
        assert!(atlas.breath_cache.len() > 0);
        assert!(atlas
            .breath_cache
            .entries
            .iter()
            .all(|((is_crouch, _), _)| *is_crouch));

        // 切回 sleep 模式时应立刻清理 crouch 缓存项
        let _ = atlas.breathe(&sleep_f, 2.4);
        assert!(atlas.breath_cache.len() <= BREATH_CACHE_CAPACITY);
        assert!(atlas
            .breath_cache
            .entries
            .iter()
            .all(|((is_crouch, _), _)| !*is_crouch));
    }

    #[test]
    fn oversized_edge_peek_and_props_downscale_preserving_aspect_and_hit_testing() {
        let dir = unique_temp_dir("downscale");

        // 1. Oversized EdgePeekSprite: 1000x600 canvas with 800x400 opaque content -> 384x192
        let peek_path = dir.join("edge-peek-test.png");
        let mut peek_img = image::RgbaImage::from_pixel(1000, 600, image::Rgba([0, 0, 0, 0]));
        for y in 100..500 {
            for x in 100..900 {
                peek_img.put_pixel(x, y, image::Rgba([220, 180, 140, 255]));
            }
        }
        peek_img.save(&peek_path).expect("save peek png");
        std::fs::write(
            peek_path.with_extension("eyes.json"),
            r#"[[0.35, 0.45, 0.04, 0.04, 0.0], [0.65, 0.45, 0.04, 0.04, 0.0]]"#,
        )
        .expect("save eyes json");

        let peek = EdgePeekSprite::load(&peek_path).expect("load oversized edge peek");
        assert_eq!(peek.image.width, 384);
        assert_eq!(peek.image.height, 192);
        assert!(peek.image.hit(0.5, 0.5));
        assert!(peek.eyes.is_some());
        assert!(peek.mask.hit(0.5, 0.5, 0));

        // 2. Oversized 2x2 props sheet (1200x1200, each cell 600x600) with 3 distinct aspect ratios
        let props_path = dir.join("props-test.png");
        let mut sheet = image::RgbaImage::from_pixel(1200, 1200, image::Rgba([0, 0, 0, 0]));
        // Cell 0 (top-left): 500x250 opaque rect -> ~256x131 after 5px pad
        for y in 175..425 {
            for x in 50..550 {
                sheet.put_pixel(x, y, image::Rgba([200, 100, 90, 255]));
            }
        }
        // Cell 1 (top-right): 300x500 opaque rect -> ~156x256
        for y in 50..550 {
            for x in 750..1050 {
                sheet.put_pixel(x, y, image::Rgba([90, 200, 120, 255]));
            }
        }
        // Cell 2 (bottom-left): 400x400 opaque rect -> 256x256
        for y in 700..1100 {
            for x in 100..500 {
                sheet.put_pixel(x, y, image::Rgba([80, 140, 220, 255]));
            }
        }
        sheet.save(&props_path).expect("save props sheet");

        let props = Jb6Atlas::load_props(&props_path).expect("load oversized props");
        for prop in &props {
            assert!(prop.width.max(prop.height) <= PROP_MAX_DIM as usize);
            assert!(prop.hit(0.5, 0.5));
        }
        assert_eq!(props[0].width, 256);
        assert!((props[0].height as f32 / props[0].width as f32 - 260.0 / 510.0).abs() < 0.02);
        assert_eq!(props[1].height, 256);
        assert!((props[1].width as f32 / props[1].height as f32 - 310.0 / 510.0).abs() < 0.02);
        assert_eq!((props[2].width, props[2].height), (256, 256));

        // 3. Oversized single prop (600x300) -> 256x128
        let single_path = dir.join("single-prop.png");
        let single_img = image::RgbaImage::from_pixel(600, 300, image::Rgba([120, 180, 240, 255]));
        single_img.save(&single_path).expect("save single prop");
        let single = Jb6Atlas::load_single_prop(&single_path).expect("load oversized single prop");
        assert_eq!((single.width, single.height), (256, 128));
        assert!(single.hit(0.5, 0.5));

        let _ = std::fs::remove_dir_all(&dir);

        // 4. Verify real discovered assets are bounded too
        let paths = AssetPaths::discover().expect("discover assets");
        let atlas = Jb6Atlas::load(&paths).expect("load real atlas");
        for prop in &atlas.props {
            assert!(prop.width.max(prop.height) <= PROP_MAX_DIM as usize);
        }
        for dock in [EdgeDock::Left, EdgeDock::Bottom] {
            if let Some(sprite) = atlas.edge_peek_sprite(dock) {
                assert!(sprite.image.width.max(sprite.image.height) <= EDGE_PEEK_MAX_DIM as usize);
            }
        }
    }

    fn build_minimal_test_gif(frame_count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        // Logical screen: 1x1, Global Color Table flag=1, 4 entries (size field = 1)
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.push(0x81);
        out.push(0x00);
        out.push(0x00);
        // 4-color RGB global palette (non-neutral colors so background keying preserves pixels)
        out.extend_from_slice(&[
            0, 0, 0,
            200, 80, 40,
            40, 120, 220,
            60, 180, 90,
        ]);

        for frame_idx in 0..frame_count {
            // Graphic Control Extension: 100ms delay (10 cs), disposal 0, no transparency
            out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 10, 0, 0, 0]);
            // Image Descriptor: 1x1 at (0, 0), no local palette, non-interlaced
            out.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00]);
            // Image Data: LZW minimum code size = 2
            out.push(2);
            let color_idx = ((frame_idx % 3) + 1) as u8;
            let encoded = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 2)
                .encode(&[color_idx])
                .expect("encode minimal gif frame");
            assert!(encoded.len() < 255);
            out.push(encoded.len() as u8);
            out.extend_from_slice(&encoded);
            out.push(0x00);
        }
        out.push(0x3B);
        out
    }

    #[test]
    fn custom_gif_budget_loads_valid_clip_and_enforces_frame_memory_and_file_limits() {
        let dir = unique_temp_dir("gif-budget");
        let landmarks = Arc::new(LandmarkBook::default());

        let short_path = dir.join("short-wave.gif");
        std::fs::write(&short_path, build_minimal_test_gif(3)).expect("write short gif");

        let (clip, decoded_bytes) = Jb6Atlas::load_gif_clip_with_budget(
            &short_path,
            "short-wave",
            landmarks.as_ref(),
            10,
            4 * FRAME_BYTES,
        )
        .expect("short valid GIF should load cleanly");
        assert_eq!(clip.frame_count(), 3);
        assert_eq!(decoded_bytes, 3 * FRAME_BYTES);

        let pub_clip =
            Jb6Atlas::load_gif_clip(&short_path, "short-wave", landmarks.as_ref())
                .expect("public load_gif_clip should remain compatible");
        assert_eq!(pub_clip.frame_count(), 3);

        // 超过单动图帧数上限时应直接拒绝，避免无界解码
        let many_frames_path = dir.join("five-frames.gif");
        std::fs::write(&many_frames_path, build_minimal_test_gif(5))
            .expect("write five-frame gif");
        let frame_err = Jb6Atlas::load_gif_clip_with_budget(
            &many_frames_path,
            "five-frames",
            landmarks.as_ref(),
            3,
            MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES,
        )
        .err()
        .expect("GIF exceeding max_frames must be rejected");
        assert!(
            frame_err.contains("帧数超过上限"),
            "unexpected frame limit error: {frame_err}"
        );

        // 超过剩余解码内存预算时应直接拒绝
        let mem_err = Jb6Atlas::load_gif_clip_with_budget(
            &short_path,
            "short-wave",
            landmarks.as_ref(),
            10,
            2 * FRAME_BYTES,
        )
        .err()
        .expect("GIF exceeding remaining_decoded_bytes must be rejected");
        assert!(
            mem_err.contains("超过剩余预算"),
            "unexpected memory budget error: {mem_err}"
        );

        // 超过输入文件大小上限（16 MiB）应在 read 前即被拒绝
        let oversized_path = dir.join("a-oversized.gif");
        let oversized_file = std::fs::File::create(&oversized_path).expect("create oversized gif");
        oversized_file
            .set_len(MAX_CUSTOM_GIF_FILE_BYTES + 1)
            .expect("set oversized gif length");
        drop(oversized_file);
        let size_err = Jb6Atlas::load_gif_clip(&oversized_path, "a-oversized", landmarks.as_ref())
            .err()
            .expect("GIF exceeding MAX_CUSTOM_GIF_FILE_BYTES must be rejected");
        assert!(
            size_err.contains("文件大小") && size_err.contains("超过上限"),
            "unexpected file size error: {size_err}"
        );

        // 目录加载时应跳过超限动图并正常加载其余合法自定义动图
        let mut clips = HashMap::new();
        Jb6Atlas::load_custom_gifs_from_dir(&dir, &landmarks, &mut clips);
        assert!(!clips.contains_key("a-oversized"));
        assert!(clips.contains_key("short-wave"));
        assert!(clips.contains_key("five-frames"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn webp_and_png_fallback_and_magic_byte_decoding() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let dir = unique_temp_dir("webp-fallback");
        let _guard = TempDirGuard(dir.clone());
        let keys_dir = dir.join("keys");
        std::fs::create_dir_all(&keys_dir).expect("create keys dir");
        let landmarks = Arc::new(LandmarkBook::default());

        // (a) .webp 关键帧 + (b) 同片段内 .png 回退关键帧
        let webp_frame =
            image::RgbaImage::from_pixel(FRAME_SIZE as u32, FRAME_SIZE as u32, image::Rgba([40, 120, 200, 255]));
        let png_frame =
            image::RgbaImage::from_pixel(FRAME_SIZE as u32, FRAME_SIZE as u32, image::Rgba([210, 90, 50, 255]));
        let frame0_webp = keys_dir.join("walk-00.webp");
        let frame0_png_shadow = keys_dir.join("walk-00.png");
        let frame1_png = keys_dir.join("walk-01.png");
        webp_frame
            .save_with_format(&frame0_webp, image::ImageFormat::WebP)
            .expect("save walk-00.webp");
        // 同 stem 同时存在 .webp 和 .png 时优先选中 .webp
        png_frame
            .save_with_format(&frame0_png_shadow, image::ImageFormat::Png)
            .expect("save shadow walk-00.png");
        png_frame
            .save_with_format(&frame1_png, image::ImageFormat::Png)
            .expect("save walk-01.png");

        assert_eq!(resolve_key_image_path(&keys_dir, "walk-00"), frame0_webp);
        assert_eq!(resolve_key_image_path(&keys_dir, "walk-01"), frame1_png);

        let mixed_clip =
            Jb6Atlas::load_key_clip(&keys_dir, "walk", 2, vec![100, 100], &landmarks)
                .expect("load mixed webp/png clip");
        let decoded0 = mixed_clip.decode_right(0, &landmarks);
        let decoded1 = mixed_clip.decode_right(1, &landmarks);
        assert_eq!(&decoded0.pixels[0..4], [40, 120, 200, 255].as_slice());
        assert_eq!(&decoded1.pixels[0..4], [210, 90, 50, 255].as_slice());

        // (c) 将 .webp 文件复制到 .png 文件名下仍可通过魔数嗅探正常解码
        let disguised_frame_png = keys_dir.join("disguised-00.png");
        std::fs::copy(&frame0_webp, &disguised_frame_png)
            .expect("copy webp keyframe to .png filename");
        let disguised_clip =
            Jb6Atlas::load_key_clip(&keys_dir, "disguised", 1, vec![100], &landmarks)
                .expect("load webp bytes saved with .png extension");
        let decoded_disguised = disguised_clip.decode_right(0, &landmarks);
        assert_eq!(
            &decoded_disguised.pixels[0..4],
            [40, 120, 200, 255].as_slice()
        );

        // props.webp / props.png / 复制为 .png 文件名的 WebP props 图集
        let mut sheet = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        for y in 10..50 {
            for x in 10..50 {
                sheet.put_pixel(x, y, image::Rgba([200, 100, 90, 255]));
                sheet.put_pixel(x + 64, y, image::Rgba([90, 200, 120, 255]));
                sheet.put_pixel(x, y + 64, image::Rgba([80, 140, 220, 255]));
            }
        }
        let props_webp = dir.join("props.webp");
        let props_png = dir.join("props-legacy.png");
        let props_disguised_png = dir.join("props.png");
        sheet
            .save_with_format(&props_webp, image::ImageFormat::WebP)
            .expect("save props.webp");
        sheet
            .save_with_format(&props_png, image::ImageFormat::Png)
            .expect("save props-legacy.png");
        std::fs::copy(&props_webp, &props_disguised_png)
            .expect("copy props.webp to props.png");

        for path in [&props_webp, &props_png, &props_disguised_png] {
            let props = Jb6Atlas::load_props(path).expect("load props sheet");
            for prop in &props {
                assert!(prop.hit(0.5, 0.5));
            }
        }

        // water_bowl 独立道具与 edge-peek 精灵的 .webp / 魔数嗅探 .png 解码
        let bowl_img = image::RgbaImage::from_pixel(64, 64, image::Rgba([120, 180, 240, 255]));
        let bowl_webp = dir.join("water_bowl.webp");
        let bowl_disguised_png = dir.join("water_bowl.png");
        bowl_img
            .save_with_format(&bowl_webp, image::ImageFormat::WebP)
            .expect("save water_bowl.webp");
        std::fs::copy(&bowl_webp, &bowl_disguised_png)
            .expect("copy water_bowl.webp to water_bowl.png");
        assert!(Jb6Atlas::load_single_prop(&bowl_webp).expect("load webp water_bowl").hit(0.5, 0.5));
        assert!(Jb6Atlas::load_single_prop(&bowl_disguised_png)
            .expect("load disguised png water_bowl")
            .hit(0.5, 0.5));

        let mut peek_img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        for y in 16..48 {
            for x in 16..48 {
                peek_img.put_pixel(x, y, image::Rgba([180, 140, 100, 255]));
            }
        }
        let peek_webp = keys_dir.join("edge-peek-left.webp");
        let peek_disguised_png = keys_dir.join("edge-peek-bottom.png");
        peek_img
            .save_with_format(&peek_webp, image::ImageFormat::WebP)
            .expect("save edge-peek-left.webp");
        std::fs::copy(&peek_webp, &peek_disguised_png)
            .expect("copy edge-peek-left.webp to edge-peek-bottom.png");
        assert_eq!(resolve_key_image_path(&keys_dir, "edge-peek-left"), peek_webp);
        assert_eq!(
            resolve_key_image_path(&keys_dir, "edge-peek-bottom"),
            peek_disguised_png
        );
        assert!(EdgePeekSprite::load(&peek_webp)
            .expect("load webp edge-peek")
            .image
            .hit(0.5, 0.5));
        assert!(EdgePeekSprite::load(&peek_disguised_png)
            .expect("load disguised png edge-peek")
            .image
            .hit(0.5, 0.5));
    }
}


#[cfg(test)]
mod rail_corner_contact {
    use super::StrideWarp;
    use crate::window_perch::WallAngle;

    #[test]
    fn forepaws_can_stand_on_top_while_hind_paws_still_touch_the_side() {
        let bend = StrideWarp::new(WallAngle(23), Some(0));
        let [x, y] = bend.foot;
        let (fore, fore_y) = bend.source(bend.framing.fit(x + 36.), bend.framing.fit(y));
        let (rear, rear_y) = bend.source(bend.framing.fit(x), bend.framing.fit(y + 36.));
        assert!((fore - 163.5).abs() < 0.1 && (rear - 91.5).abs() < 0.1);
        assert!((fore_y - 238.).abs() < 0.1 && (rear_y - 238.).abs() < 0.1);
        for landmark in [[153., 156.], [107., 176.], [163.5, 238.], [91.5, 238.]] {
            let [px, py] = bend.project(landmark[0], landmark[1]);
            let (sx, sy) = bend.source(px, py);
            assert!((landmark[0] - sx).hypot(landmark[1] - sy) < 1.0);
        }
    }
}
