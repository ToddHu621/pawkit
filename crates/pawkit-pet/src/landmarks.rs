//! 全物种通用的宠物面部与双眼特征点标定表（解除原版蓝眼睛颜色硬编码）。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameLandmark {
    pub face: [f32; 2],
    pub eyes: Vec<[f32; 2]>,
}

impl Default for FrameLandmark {
    fn default() -> Self {
        Self {
            face: [128.0, 170.0],
            eyes: Vec::new(),
        }
    }
}

impl FrameLandmark {
    pub fn mirrored(&self) -> Self {
        let mut eyes: Vec<[f32; 2]> = self
            .eyes
            .iter()
            .map(|e| [255.0 - e[0], e[1]])
            .collect();
        eyes.reverse();
        Self {
            face: [255.0 - self.face[0], self.face[1]],
            eyes,
        }
    }

    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let face = [
            self.face[0] + (other.face[0] - self.face[0]) * t,
            self.face[1] + (other.face[1] - self.face[1]) * t,
        ];
        let eyes = if self.eyes.len() == 2 && other.eyes.len() == 2 {
            vec![
                [
                    self.eyes[0][0] + (other.eyes[0][0] - self.eyes[0][0]) * t,
                    self.eyes[0][1] + (other.eyes[0][1] - self.eyes[0][1]) * t,
                ],
                [
                    self.eyes[1][0] + (other.eyes[1][0] - self.eyes[1][0]) * t,
                    self.eyes[1][1] + (other.eyes[1][1] - self.eyes[1][1]) * t,
                ],
            ]
        } else if t < 0.5 {
            self.eyes.clone()
        } else {
            other.eyes.clone()
        };
        Self { face, eyes }
    }
}

/// Mouth position on the 256×256 action canvas and the frames in contact with the bowl.
#[derive(Clone, Deserialize)]
pub struct BowlContact {
    pub mouth: [f32; 2],
    pub frames: Vec<usize>,
}

impl BowlContact {
    fn is_valid(&self) -> bool {
        self.mouth.iter().all(|value| (0.0..256.0).contains(value))
            && !self.frames.is_empty()
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct BowlContacts {
    eat: Option<BowlContact>,
    drink: Option<BowlContact>,
}

#[derive(Deserialize)]
struct LandmarkFile {
    #[serde(default)]
    clips: HashMap<String, Vec<FrameLandmark>>,
    #[serde(default)]
    bowl_contacts: BowlContacts,
    walk_stride_stage_px: Option<f64>,
}

#[derive(Clone, Default)]
pub struct LandmarkBook {
    clips: HashMap<String, Vec<FrameLandmark>>,
    bowl_contacts: BowlContacts,
    walk_stride_stage_px: Option<f64>,
}

impl LandmarkBook {
    pub fn load(path: Option<&Path>) -> Self {
        let Some(p) = path else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(p) else {
            return Self::default();
        };
        let Ok(parsed) = serde_json::from_slice::<LandmarkFile>(&bytes) else {
            return Self::default();
        };
        Self {
            clips: parsed.clips,
            bowl_contacts: parsed.bowl_contacts,
            walk_stride_stage_px: parsed.walk_stride_stage_px,
        }
    }

    pub(crate) fn read_perch_marks<const COUNT: usize>(&mut self, keys: &Path, clip: &str) -> bool {
        let Ok(bytes) = std::fs::read(keys.join(format!("{clip}.face.json"))) else { return false };
        if bytes.len() > 16 * 1024 { return false; }
        let Ok(frames) = serde_json::from_slice::<Vec<FrameLandmark>>(&bytes) else { return false };
        if frames.len() != COUNT || !frames.iter().all(|f| f.face.iter().all(|p| (0.0..256.0).contains(p))) { return false; }
        self.clips.insert(clip.into(), frames);
        true
    }

    pub fn walk_stride_stage_px(&self) -> Option<f64> {
        self.walk_stride_stage_px.filter(|stride| (12.0..=400.0).contains(stride))
    }

    pub fn bowl_contact(&self, clip: &str) -> Option<&BowlContact> {
        match clip {
            "eat" => self.bowl_contacts.eat.as_ref(),
            "drink" => self.bowl_contacts.drink.as_ref(),
            _ => None,
        }
        .filter(|contact| contact.is_valid())
    }

    /// 按动作序列名与逻辑关键帧位置（动态匹配序列实际帧数，`walk` 自动循环取模）插值获取特征点。
    pub fn query(&self, clip_name: &str, key_pos: f64) -> Option<FrameLandmark> {
        let (base, flip) = match clip_name.strip_suffix("-left") {
            Some(b) => (b, true),
            None => (clip_name, false),
        };
        let list = self.clips.get(base)?;
        if list.is_empty() {
            return None;
        }
        let n = list.len();
        if n == 1 {
            let lm = list[0].clone();
            return Some(if flip { lm.mirrored() } else { lm });
        }
        let wrap = base == "walk";
        let pos = if wrap {
            key_pos.rem_euclid(n as f64)
        } else {
            key_pos.clamp(0.0, (n - 1) as f64)
        };
        let i0 = (pos.floor() as usize).min(n - 1);
        let i1 = if wrap { (i0 + 1) % n } else { (i0 + 1).min(n - 1) };
        let frac = (pos - i0 as f64) as f32;
        let lm = list[i0].lerp(&list[i1], frac);
        Some(if flip { lm.mirrored() } else { lm })
    }

    /// 当自定义宠物包未附带 `landmarks.json` 时，对 `256x256` 预乘 RGBA 像素做通用面部特征兜底检测。
    pub fn analyze_rgba_fallback(rgba: &[u8; 256 * 256 * 4]) -> FrameLandmark {
        // 先尝试高饱和虹膜或深色眼鼻区域
        let mut sum = 0.0f64;
        let mut sx = 0.0f64;
        let mut sy = 0.0f64;
        for y in (40..235usize).step_by(2) {
            for x in (18..238usize).step_by(2) {
                let i = (y * 256 + x) * 4;
                let a = rgba[i + 3];
                if a < 220 {
                    continue;
                }
                let (r, g, b) = (rgba[i] as f64, rgba[i + 1] as f64, rgba[i + 2] as f64);
                if b >= 55.0 && b >= r * 1.25 && b >= g * 1.10 {
                    let w = (b - r) * (b - g);
                    sum += w;
                    sx += w * x as f64;
                    sy += w * y as f64;
                }
            }
        }
        let blue_eyes = sum > 38.0;
        if !blue_eyes {
            sum = 0.0;
            sx = 0.0;
            sy = 0.0;
            for y in (55..225usize).step_by(2) {
                for x in (18..238usize).step_by(2) {
                    let i = (y * 256 + x) * 4;
                    if rgba[i + 3] < 220 {
                        continue;
                    }
                    let mx = rgba[i].max(rgba[i + 1]).max(rgba[i + 2]) as f64;
                    let w = (60.0 - mx).max(0.0);
                    let w2 = w * w;
                    sum += w2;
                    sx += w2 * x as f64;
                    sy += w2 * y as f64;
                }
            }
        }
        let face = if sum > 25.0 {
            [
                (sx / sum) as f32,
                (sy / sum + if blue_eyes { 8.0 } else { -5.0 }) as f32,
            ]
        } else {
            [128.0, 170.0]
        };
        FrameLandmark {
            face,
            eyes: Vec::new(),
        }
    }
}
