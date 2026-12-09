//! 原生动图关键画格、道具裁切图、懒解码画格视图、片段采样与贴边探头精灵类型。

use super::Jb6Atlas;
use crate::landmarks::{FrameLandmark, LandmarkBook};
use crate::touch_deform::AlphaMask128;
use std::ops::Index;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub(super) fn decode_image_file(path: &Path) -> Result<image::DynamicImage, String> {
    image::ImageReader::open(path)
        .map_err(|e| format!("打开图像 {:?} 失败: {e}", path))?
        .with_guessed_format()
        .map_err(|e| format!("识别图像格式 {:?} 失败: {e}", path))?
        .decode()
        .map_err(|e| format!("解码图像 {:?} 失败: {e}", path))
}

pub(super) fn read_image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    image::ImageReader::open(path)
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))?
        .with_guessed_format()
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))?
        .into_dimensions()
        .map_err(|e| format!("读取关键画格 {:?} 失败: {e}", path))
}

pub(super) fn resolve_key_image_path(keys_dir: &Path, stem: &str) -> PathBuf {
    let webp = keys_dir.join(format!("{stem}.webp"));
    if webp.is_file() {
        webp
    } else {
        keys_dir.join(format!("{stem}.png"))
    }
}

pub const FRAME_SIZE: usize = 256;
pub const FRAME_BYTES: usize = FRAME_SIZE * FRAME_SIZE * 4;
pub(super) const EDGE_PEEK_MAX_DIM: u32 = 384;
pub(super) const PROP_MAX_DIM: u32 = 256;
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
        for rgba in rgba_premul.as_chunks_mut::<4>().0 {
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
    pub(super) fn with_pose(&self, pose_name: &str, pose_index: usize) -> Self {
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

    pub(super) fn decode_right(&self, landmarks: &LandmarkBook) -> Arc<PoseFrame> {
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
    pub(super) fn new(sources: Arc<[FrameSource]>, landmarks: Arc<LandmarkBook>, mirrored: bool) -> Self {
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
    pub(super) fn from_sources(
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
    pub(super) fn load(path: &Path) -> Option<Arc<Self>> {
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
