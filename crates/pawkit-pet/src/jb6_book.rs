//! 原生动图清晰逐帧动画库（`assets/keys/*.webp` / `*.png` + 可选 `actions/*.gif` 直读）与场景道具加载器。
//!
//! 彻底移除光流插帧与跨帧混合重影，100% 按原 GIF 离散画格序列与原生毫秒帧间隔清晰播放。

use crate::landmarks::LandmarkBook;
use crate::office::OfficeAssets;
use pawkit_core::{AssetPaths, EdgeDock, SittingAction};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

mod cache;
mod deform;
mod frame_types;
mod gif_loader;

#[cfg(test)]
mod tests;

pub(crate) use frame_types::FrameSource;
pub use frame_types::{
    play_frame, play_release_frames, roll_frame, ClipData, CroppedProp, EdgeEye, EdgePeekSprite,
    LazyFrameList, PoseFrame, PoseRef, FRAME_BYTES, FRAME_SIZE, GROOM_DURATIONS_MS,
    PLAY_ACTION_START_SECS, PLAY_CONTACT_FRAME, PLAY_CYCLE_SECS, PLAY_FRAME_SECS, ROLL_CYCLE_SECS,
    ROLL_END_SECS, ROLL_START_SECS, STRETCH_DURATIONS_MS,
};
pub use gif_loader::{
    MAX_CUSTOM_GIFS_TOTAL_DECODED_BYTES, MAX_CUSTOM_GIF_FILE_BYTES, MAX_CUSTOM_GIF_FRAMES,
};

use cache::{BreathCache, FrameLruCache, BREATH_CACHE_CAPACITY, FRAME_CACHE_CAPACITY};
#[cfg(test)]
use deform::StrideWarp;
#[cfg(test)]
use frame_types::EDGE_PEEK_MAX_DIM;
use frame_types::{
    decode_image_file, read_image_dimensions, resolve_key_image_path, PROP_MAX_DIM,
};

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

impl Jb6Atlas {
    pub fn office_scene_scale(&self) -> f32 {
        self.office.as_ref().map_or(1.0, |office| office.scene_scale)
    }

    pub fn load(paths: &AssetPaths) -> Result<Self, String> {
        let mut landmarks = LandmarkBook::load(paths.landmarks_json.as_deref());
        use crate::window_perch::{CLIMB_CLIP, CLIMB_FRAMES, CLIP, FRAME_COUNT};
        let (perch_keys, climb_keys) =
            gif_loader::discover_perch_role_dirs(&paths.keys_dir, &mut landmarks);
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
                if let Ok(clip) = Self::load_key_clip(&dir, name, count, vec![100;count], &shared_landmarks) {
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
        for px in raw.as_chunks_mut::<4>().0 {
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
        for (dst, src) in premul
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(straight_rgba.as_chunks::<4>().0)
        {
            match src[3] {
                0 => {}
                255 => *dst = *src,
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
}
