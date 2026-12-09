//! 水平镜像、窗框/拐角步态形变、双线性采样与睡眠/揣手呼吸起伏合成。

use super::cache::BREATH_STEPS;
use super::frame_types::{PoseFrame, PoseRef, FRAME_BYTES, FRAME_SIZE};
use super::Jb6Atlas;
use crate::landmarks::FrameLandmark;
use std::sync::Arc;

/// Unwrap the outside of the window corner into the character's original walking silhouette.
/// On the side the feet point horizontally, on the rail they point down. At the corner
/// the forequarters can already be on top while the hind feet are still on the wall.
pub(super) struct StrideWarp {
    angle: crate::window_perch::WallAngle,
    sin: f64,
    cos: f64,
    pub(super) foot: [f64; 2],
    pub(super) framing: crate::window_perch::CornerFrame,
    along: f64,
    bend: f64,
}

impl StrideWarp {
    pub(super) fn new(angle: crate::window_perch::WallAngle, corner: Option<i16>) -> Self {
        let (sin, cos) = angle.trig();
        let bend = angle.corner_bend(corner);
        Self {
            angle, sin, cos, foot: angle.project(127.5, 238.0),
            framing: crate::window_perch::CornerFrame::new(bend),
            along: f64::from(corner.unwrap_or(0)), bend,
        }
    }

    pub(super) fn source(&self, x: f64, y: f64) -> (f64, f64) {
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

    pub(super) fn project(&self, sx: f64, sy: f64) -> [f64; 2] {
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
    pub(super) fn mirror_pose_frame(right: &PoseFrame) -> Arc<PoseFrame> {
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
        for (i, out) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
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
                for (i, pixel) in frame.pixels.as_chunks::<4>().0.iter().enumerate() {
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
