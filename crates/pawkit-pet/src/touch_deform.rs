//! 局部可逆抚摸形变器（复刻 `TouchRenderer.cs`：脚掌钉地不漂移、摸头顺势歪头眯眼、摸背微起伏）与 128x128 像素穿透位图。

use crate::jb6_book::{PoseFrame, FRAME_BYTES, FRAME_SIZE};
use crate::landmarks::FrameLandmark;
use std::sync::Arc;

/// 紧凑的 `128x128` 轮廓不透明掩码（仅 2 KB），供 Win32 `WM_NCHITTEST` 在纳秒级完成轮廓级鼠标穿透！
#[derive(Clone)]
pub struct AlphaMask128 {
    pub bits: [u64; 256], // 128 行 × 每行 2 个 u64 (128 列)
}

impl Default for AlphaMask128 {
    fn default() -> Self {
        Self { bits: [0u64; 256] }
    }
}

impl AlphaMask128 {
    /// Sample the mask cell that contains the point, without expanding the outline.
    pub fn contains_uv(&self, u: f32, v: f32) -> bool {
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return false;
        }
        let x = (u * 128.0) as usize;
        let y = (v * 128.0) as usize;
        (self.bits[y * 2 + (x >> 6)] & (1u64 << (x & 63))) != 0
    }

    pub fn from_rgba_256(rgba: &[u8; FRAME_BYTES], threshold: u8) -> Self {
        let mut bits = [0u64; 256];
        for my in 0..128usize {
            let y0 = my * 2;
            for mx in 0..128usize {
                let x0 = mx * 2;
                let a = rgba[(y0 * 256 + x0) * 4 + 3]
                    .max(rgba[(y0 * 256 + x0 + 1) * 4 + 3])
                    .max(rgba[((y0 + 1) * 256 + x0) * 4 + 3])
                    .max(rgba[((y0 + 1) * 256 + x0 + 1) * 4 + 3]);
                if a > threshold {
                    bits[my * 2 + (mx >> 6)] |= 1u64 << (mx & 63);
                }
            }
        }
        Self { bits }
    }

    /// 归一化坐标 `u, v in [0, 1]` 命中检测（含 `margin_cells` 柔化边距）。
    #[inline]
    pub fn hit(&self, u: f32, v: f32, margin_cells: i32) -> bool {
        let cx = (u * 128.0).round() as i32;
        let cy = (v * 128.0).round() as i32;
        if cx < -margin_cells
            || cy < -margin_cells
            || cx >= 128 + margin_cells
            || cy >= 128 + margin_cells
        {
            return false;
        }
        let y_lo = (cy - margin_cells).max(0) as usize;
        let y_hi = (cy + margin_cells).min(127) as usize;
        let x_lo = (cx - margin_cells).max(0) as usize;
        let x_hi = (cx + margin_cells).min(127) as usize;
        for y in y_lo..=y_hi {
            for x in x_lo..=x_hi {
                if (self.bits[y * 2 + (x >> 6)] & (1u64 << (x & 63))) != 0 {
                    return true;
                }
            }
        }
        false
    }

    /// 返回最顶部可见轮廓像素的归一化纵向坐标 `v in [0.0, 1.0]`（用于将消息气泡精确锚定在耳朵尖端上方，绝不遮挡面部）。
    #[inline]
    pub fn top_opaque_v(&self) -> Option<f32> {
        for my in 0..128usize {
            if self.bits[my * 2] != 0 || self.bits[my * 2 + 1] != 0 {
                return Some(my as f32 / 128.0);
            }
        }
        None
    }

    /// 返回全部可见轮廓像素在 `[0, 1] x [0, 1]` 内的紧致包围盒 `(min_u, min_v, max_u, max_v)`。
    pub fn opaque_bounds_uv(&self) -> Option<(f32, f32, f32, f32)> {
        let mut min_x = 128usize;
        let mut max_x = 0usize;
        let mut min_y = 128usize;
        let mut max_y = 0usize;
        let mut any = false;
        for my in 0..128usize {
            let w0 = self.bits[my * 2];
            let w1 = self.bits[my * 2 + 1];
            if w0 == 0 && w1 == 0 {
                continue;
            }
            if !any {
                min_y = my;
                any = true;
            }
            max_y = my;
            let row_min_x = if w0 != 0 {
                w0.trailing_zeros() as usize
            } else {
                64 + w1.trailing_zeros() as usize
            };
            let row_max_x = if w1 != 0 {
                127 - w1.leading_zeros() as usize
            } else {
                63 - w0.leading_zeros() as usize
            };
            min_x = min_x.min(row_min_x);
            max_x = max_x.max(row_max_x);
        }
        if !any {
            None
        } else {
            Some((
                min_x as f32 / 128.0,
                min_y as f32 / 128.0,
                (max_x + 1) as f32 / 128.0,
                (max_y + 1) as f32 / 128.0,
            ))
        }
    }

    /// 将源姿态轮廓按逆向窗口映射投影到裁剪后的窗口矩形 `128x128` 掩码中（供贴边探头旋转命中与 DX12 轮廓裁剪）。
    pub fn warp_from_window(
        &self,
        min_xy: [f32; 2],
        size_wh: [f32; 2],
        window_to_uv: impl Fn(f32, f32) -> (f32, f32),
    ) -> Self {
        if size_wh[0] <= 0.5 || size_wh[1] <= 0.5 {
            return Self::default();
        }
        let mut bits = [0u64; 256];
        for my in 0..128usize {
            let wy = min_xy[1] + (my as f32 + 0.5) / 128.0 * size_wh[1];
            for mx in 0..128usize {
                let wx = min_xy[0] + (mx as f32 + 0.5) / 128.0 * size_wh[0];
                let (u, v) = window_to_uv(wx, wy);
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) && self.hit(u, v, 0) {
                    bits[my * 2 + (mx >> 6)] |= 1u64 << (mx & 63);
                }
            }
        }
        Self { bits }
    }
}

/// 在 `256x256` 源图像像素上做紧贴毛边的轮廓检测（过滤外围浅半透明羽化边缘，仅真正触碰猫身才唤醒交互）。
pub fn surface_hit_256(rgba: &[u8; FRAME_BYTES], x: f64, y: f64, margin: i32) -> bool {
    let px = x.round() as i32;
    let py = y.round() as i32;
    if px < -margin
        || py < -margin
        || px >= FRAME_SIZE as i32 + margin
        || py >= FRAME_SIZE as i32 + margin
    {
        return false;
    }
    let y_lo = (py - margin).max(0) as usize;
    let y_hi = (py + margin).min(FRAME_SIZE as i32 - 1) as usize;
    let x_lo = (px - margin).max(0) as usize;
    let x_hi = (px + margin).min(FRAME_SIZE as i32 - 1) as usize;
    for yy in y_lo..=y_hi {
        for xx in x_lo..=x_hi {
            if rgba[(yy * FRAME_SIZE + xx) * 4 + 3] > 96 {
                return true;
            }
        }
    }
    false
}

pub struct TouchRenderer {
    prepared_ptr: usize,
    face: [f32; 2],
    frontal_landmark: Option<FrameLandmark>,
    gaze_face: [f32; 2],
    gaze_eyes: Vec<[f32; 2]>,
    eye_open: f64,
    frontal_gain: f64,
    head_weight: Box<[f32; FRAME_SIZE * FRAME_SIZE]>,
    back_weight: Box<[f32; FRAME_SIZE * FRAME_SIZE]>,
    eye_warp: Box<[f32; FRAME_SIZE * FRAME_SIZE]>,
    gaze_head_weight: Box<[f32; FRAME_SIZE * FRAME_SIZE]>,
    pub output: Box<[u8; FRAME_BYTES]>,
    pub strength: f64,
    pub head_mix: f64,
    smooth_dx: f64,
    smooth_energy: f64,
    anim_time: f64,
    pub eye_gaze: [f64; 2],
    pub head_gaze: [f64; 2],
    eye_vel: [f64; 2],
    head_vel: [f64; 2],
    last_gaze_input: [f64; 2],
    had_gaze_input: bool,
    gaze_idle_secs: f64,
    gaze_moving: bool,
    pub max_displacement: f64,
}

impl Default for TouchRenderer {
    fn default() -> Self {
        Self {
            prepared_ptr: 0,
            face: [128.0, 170.0],
            frontal_landmark: None,
            gaze_face: [128.0, 170.0],
            gaze_eyes: Vec::with_capacity(2),
            eye_open: 1.0,
            frontal_gain: 1.0,
            head_weight: Box::new([0.0; FRAME_SIZE * FRAME_SIZE]),
            back_weight: Box::new([0.0; FRAME_SIZE * FRAME_SIZE]),
            eye_warp: Box::new([0.0; FRAME_SIZE * FRAME_SIZE]),
            gaze_head_weight: Box::new([0.0; FRAME_SIZE * FRAME_SIZE]),
            output: Box::new([0u8; FRAME_BYTES]),
            strength: 0.0,
            head_mix: 0.0,
            smooth_dx: 0.0,
            smooth_energy: 0.0,
            anim_time: 0.0,
            eye_gaze: [0.0, 0.0],
            head_gaze: [0.0, 0.0],
            eye_vel: [0.0, 0.0],
            head_vel: [0.0, 0.0],
            last_gaze_input: [0.0, 0.0],
            had_gaze_input: false,
            gaze_idle_secs: f64::default(),
            gaze_moving: false,
            max_displacement: 0.0,
        }
    }
}

impl TouchRenderer {
    pub fn set_frontal_landmark(&mut self, landmark: FrameLandmark) {
        self.frontal_landmark = Some(landmark);
        self.prepared_ptr = 0;
    }

    #[inline]
    fn step_critically_damped(pos: &mut f64, vel: &mut f64, target: f64, omega: f64, dt: f64) {
        let exp = (-omega * dt).exp();
        let d = *pos - target;
        let temp = (*vel + omega * d) * dt;
        *pos = target + (d + temp) * exp;
        *vel = (*vel - omega * temp) * exp;
    }

    pub fn reset(&mut self) {
        self.strength = 0.0;
        self.smooth_dx = 0.0;
        self.smooth_energy = 0.0;
        self.eye_gaze = [0.0, 0.0];
        self.head_gaze = [0.0, 0.0];
        self.eye_vel = [0.0, 0.0];
        self.head_vel = [0.0, 0.0];
        self.had_gaze_input = false;
        self.gaze_idle_secs = 0.0;
        self.gaze_moving = false;
    }

    #[inline]
    pub fn gaze_animating(&self) -> bool {
        self.gaze_moving
    }

    #[inline]
    pub fn has_visual_offset(&self) -> bool {
        self.strength > 0.0
            || self.head_gaze[0].abs()
                + self.head_gaze[1].abs()
                + self.eye_gaze[0].abs()
                + self.eye_gaze[1].abs()
                > 0.002
    }

    #[inline]
    pub fn state_signature(&self) -> (i32, i32, i32, i32, i32) {
        (
            (self.strength * 2000.0).round() as i32,
            (self.head_gaze[0] * 2000.0).round() as i32,
            (self.head_gaze[1] * 2000.0).round() as i32,
            (self.eye_gaze[0] * 2000.0).round() as i32,
            (self.eye_gaze[1] * 2000.0).round() as i32,
        )
    }

    fn prepare(&mut self, frame: &Arc<PoseFrame>) {
        let ptr = Arc::as_ptr(frame) as usize;
        if self.prepared_ptr == ptr {
            return;
        }
        self.prepared_ptr = ptr;
        let h = frame.landmark.face;
        self.face = h;

        // 正面端坐眨眼序列 (frontsit / blink 0..=6) 锁定统一解剖鼻尖与眼眶中心，确保边歪头边慢眨眼时头部枢轴零抖动
        let is_frontsit_blink = frame
            .pose
            .as_ref()
            .is_some_and(|p| p.name == "frontsit" || p.name == "blink");
        if is_frontsit_blink {
            let pos_idx = frame
                .pose
                .as_ref()
                .map(|p| p.position.round().max(0.0) as usize)
                .unwrap_or(0);
            let landmark = self.frontal_landmark.as_ref().unwrap_or(&frame.landmark);
            self.gaze_face = landmark.face;
            self.gaze_eyes.clear();
            self.gaze_eyes.extend_from_slice(&landmark.eyes);
            self.eye_open = match pos_idx {
                0 | 6 => 1.0,
                1 | 5 => 0.65,
                2 | 4 => 0.15,
                _ => 0.0,
            };
            self.frontal_gain = 1.0;
        } else {
            self.gaze_face = h;
            self.gaze_eyes.clear();
            self.gaze_eyes.extend_from_slice(&frame.landmark.eyes);
            let eye_span = if self.gaze_eyes.len() >= 2 {
                (self.gaze_eyes[1][0] - self.gaze_eyes[0][0]).abs() as f64
            } else {
                0.0
            };
            self.eye_open = if self.gaze_eyes.len() >= 2 { 1.0 } else { 0.0 };
            self.frontal_gain = if eye_span >= 15.0 {
                1.0
            } else if eye_span >= 1.2 {
                0.42
            } else {
                0.0
            };
        }

        let gfx = self.gaze_face[0] as f64;
        let gfy = self.gaze_face[1] as f64;
        let back_cx = if h[0] > 155.0 { 100.0f64 } else { 140.0f64 };
        for y in 0..FRAME_SIZE {
            let yf = y as f64;
            let ground = ((239.0 - yf) / 20.0).clamp(0.0, 1.0);
            let ty = ((yf - (gfy + 6.0)) / 36.0).clamp(0.0, 1.0);
            let wy = 1.0 - ty * ty * (3.0 - 2.0 * ty);
            for x in 0..FRAME_SIZE {
                let xf = x as f64;
                let n = y * FRAME_SIZE + x;
                let hw = (-((xf - h[0] as f64) / 40.0).powi(2)
                    - ((yf - h[1] as f64 + 10.0) / 40.0).powi(2))
                .exp()
                    * ground;
                let bw =
                    (-((xf - back_cx) / 63.0).powi(2) - ((yf - 190.0) / 36.0).powi(2)).exp()
                        * ground;
                let mut ew = 0.0f64;
                for eye in &frame.landmark.eyes {
                    ew += (yf - eye[1] as f64)
                        * (-((xf - eye[0] as f64) / 11.0).powi(4)
                            - ((yf - eye[1] as f64) / 8.0).powi(4))
                        .exp();
                }
                let tx = (((xf - gfx).abs() - 34.0) / 22.0).clamp(0.0, 1.0);
                let wx = 1.0 - tx * tx * (3.0 - 2.0 * tx);
                self.head_weight[n] = hw as f32;
                self.back_weight[n] = bw as f32;
                self.eye_warp[n] = ew as f32;
                self.gaze_head_weight[n] = (wx * wy * ground) as f32;
            }
        }
    }

    /// 推进顺毛与眼神/歪头跟随的连续阻尼动力学（供每帧状态签名比对与零拷贝脏帧跳过）。
    pub fn step_dynamics(&mut self, input: TouchDynamicsInput) {
        let TouchDynamicsInput {
            active,
            head,
            energy,
            local_hand,
            gaze_target,
            face_x_hint,
            dt,
            sleeping,
        } = input;
        let dt = dt.max(0.0);
        let target = if active { 1.0 } else { 0.0 };
        let tau = if active { 0.45 } else { 0.38 };
        self.strength += (target - self.strength) * (1.0 - (-dt / tau).exp());
        if active {
            let head_target = if head { 1.0 } else { 0.0 };
            self.head_mix += (head_target - self.head_mix) * (1.0 - (-dt / 0.35).exp());
        }
        if !active && self.strength < 0.008 {
            self.strength = 0.0;
            self.smooth_dx = 0.0;
            self.smooth_energy = 0.0;
            self.anim_time = 0.0;
        } else {
            let dx_target = if active && local_hand[0] > -500.0 {
                ((local_hand[0] * 0.8 - face_x_hint) / 28.0).clamp(-1.8, 1.8)
            } else {
                0.0
            };
            let dx_tau = if active { 0.16 } else { 0.38 };
            self.smooth_dx += (dx_target - self.smooth_dx) * (1.0 - (-dt / dx_tau).exp());
            let energy_target = if active { energy } else { 0.0 };
            self.smooth_energy +=
                (energy_target - self.smooth_energy) * (1.0 - (-dt / 0.32).exp());
            self.anim_time += dt;
        }

        // 2.5D 眼神先动 + 头部慢半拍跟随动力学（鼠标静止 3.2s 后柔和收回目光继续安静发呆）
        let (gx_want, gy_want, relaxing) = if let (Some([tx, ty]), false, false) =
            (gaze_target, active, sleeping)
        {
            let tx = tx.clamp(-1.0, 1.0);
            let ty = ty.clamp(-1.0, 1.0);
            if !self.had_gaze_input {
                self.last_gaze_input = [tx, ty];
                self.had_gaze_input = true;
                self.gaze_idle_secs = 0.0;
            } else if (tx - self.last_gaze_input[0]).abs() + (ty - self.last_gaze_input[1]).abs()
                > 0.0045
            {
                self.last_gaze_input = [tx, ty];
                self.gaze_idle_secs = 0.0;
            } else {
                self.gaze_idle_secs += dt;
            }
            let idle_fade = if self.gaze_idle_secs <= 3.2 {
                1.0
            } else {
                let u = ((self.gaze_idle_secs - 3.2) / 1.4).clamp(0.0, 1.0);
                1.0 - u * u * (3.0 - 2.0 * u)
            };
            let pet_fade = (1.0 - self.strength).clamp(0.0, 1.0);
            let w = idle_fade * pet_fade;
            (tx * w, ty * w, idle_fade < 0.999)
        } else {
            if gaze_target.is_none() {
                self.had_gaze_input = false;
                self.gaze_idle_secs = 0.0;
            }
            (0.0, 0.0, true)
        };

        // 二阶临界阻尼弹簧驱动（C¹ 速度连续无初帧机械顿挫：眼珠 ω=15.0 灵动先导，猫头 ω=6.4 柔和慢半拍）
        let eye_omega = if relaxing { 6.5 } else { 15.0 };
        let head_omega = if relaxing { 5.2 } else { 6.4 };
        Self::step_critically_damped(&mut self.eye_gaze[0], &mut self.eye_vel[0], gx_want, eye_omega, dt);
        Self::step_critically_damped(&mut self.eye_gaze[1], &mut self.eye_vel[1], gy_want, eye_omega, dt);
        Self::step_critically_damped(&mut self.head_gaze[0], &mut self.head_vel[0], gx_want, head_omega, dt);
        Self::step_critically_damped(&mut self.head_gaze[1], &mut self.head_vel[1], gy_want, head_omega, dt);

        let err = (gx_want - self.head_gaze[0]).abs()
            + (gy_want - self.head_gaze[1]).abs()
            + (gx_want - self.eye_gaze[0]).abs()
            + (gy_want - self.eye_gaze[1]).abs();
        let vel_mag = (self.head_vel[0].abs()
            + self.head_vel[1].abs()
            + self.eye_vel[0].abs()
            + self.eye_vel[1].abs())
            * 0.05;
        self.gaze_moving = (err + vel_mag) > 0.0025;
        if !self.gaze_moving && gx_want.abs() < 1e-4 && gy_want.abs() < 1e-4 {
            self.eye_gaze = [0.0, 0.0];
            self.head_gaze = [0.0, 0.0];
            self.eye_vel = [0.0, 0.0];
            self.head_vel = [0.0, 0.0];
        }
    }

    /// 根据当前动力学状态将 `frame` 合成为 `256x256` 预乘 RGBA 像素引用。
    pub fn render_deformed<'a>(
        &'a mut self,
        frame: &'a Arc<PoseFrame>,
        sleeping: bool,
    ) -> &'a [u8; FRAME_BYTES] {
        if !self.has_visual_offset() {
            return &frame.pixels;
        }

        self.prepare(frame);
        let gain = self.strength * (0.45 + 0.55 * self.smooth_energy);
        let sleep_gain = if sleeping { 0.55 } else { 1.0 };
        let drowsy_lift = if sleeping {
            -2.1 * self.strength * (0.65 + 0.35 * self.head_mix)
        } else {
            0.0
        };
        let lean_x = (self.smooth_dx + 1.2 * (self.anim_time * 1.3).sin()) * gain * sleep_gain;
        let lean_y =
            (-1.6 - 0.8 * (self.anim_time * 1.3 + 0.6).sin()) * gain * sleep_gain + drowsy_lift;
        let blink = if !sleeping && self.strength > 0.0 {
            let cycle = self.anim_time.rem_euclid(5.5);
            if cycle > 2.0 && cycle < 3.4 {
                ((cycle - 2.0) / 1.4 * std::f64::consts::PI).sin()
            } else {
                0.0
            }
        } else {
            0.0
        };
        let squint = self.strength * (0.30 + 0.55 * blink) * (0.7 + 0.3 * self.head_mix);
        let back_lift = (0.45 + 0.5 * (self.anim_time * 1.1).sin()) * gain * (1.0 - self.head_mix);

        let fg = self.frontal_gain;
        let gaze_active = fg > 0.0
            && (self.head_gaze[0].abs() + self.head_gaze[1].abs() > 0.0015
                || self.eye_gaze[0].abs() + self.eye_gaze[1].abs() > 0.0015);
        let pivot_x = self.gaze_face[0] as f64;
        let pivot_y = self.gaze_face[1] as f64 + 24.0;
        let tilt_rad = self.head_gaze[0] * 0.068 * fg;
        let g_shift_x = self.head_gaze[0] * 2.35 * fg;
        let g_shift_y = self.head_gaze[1] * 1.45 * fg;
        let eye_gain = fg * self.eye_open * (1.0 - self.strength).clamp(0.0, 1.0);
        let pupil_dx = self.eye_gaze[0] * 1.50 * eye_gain;
        let pupil_dy = self.eye_gaze[1] * 0.95 * eye_gain;
        let pupil_active =
            eye_gain > 0.02 && (pupil_dx.abs() > 0.002 || pupil_dy.abs() > 0.002);

        let src = &frame.pixels;
        self.output.copy_from_slice(&**src);
        let mut maximum = 0.0f64;

        for y in 1..239usize {
            let yf = y as f64;
            for x in 1..255usize {
                let n = y * FRAME_SIZE + x;
                let phw = self.head_weight[n] as f64;
                let pbw = self.back_weight[n] as f64;
                let ghw = self.gaze_head_weight[n] as f64;
                if ghw < 1e-4 && phw < 1e-4 && pbw < 1e-4 {
                    continue;
                }
                let xf = x as f64;
                let ox = lean_x * phw;
                let oy = lean_y * phw - back_lift * pbw;
                let mut sx = xf - ox;
                let mut sy = yf - oy + self.eye_warp[n] as f64 * squint;

                if gaze_active && ghw > 1e-4 {
                    let dxp = sx - pivot_x;
                    let dyp = sy - pivot_y;
                    let (st, ct) = (tilt_rad * ghw).sin_cos();
                    sx = pivot_x + dxp * ct + dyp * st - g_shift_x * ghw;
                    sy = pivot_y - dxp * st + dyp * ct - g_shift_y * ghw;
                }

                if pupil_active {
                    for eye in &self.gaze_eyes {
                        let dex = sx - eye[0] as f64;
                        let dey = sy - eye[1] as f64;
                        if dex.abs() < 5.6 && dey.abs() < 4.2 {
                            let r2 = (dex / 3.9).powi(2) + (dey / 2.9).powi(2);
                            if r2 < 2.1 {
                                let rim = ((2.1 - r2) / 1.1).clamp(0.0, 1.0);
                                let pw = (-r2).exp() * rim * rim * (3.0 - 2.0 * rim);
                                sx -= pupil_dx * pw;
                                sy -= pupil_dy * pw;
                            }
                        }
                    }
                }

                let disp = ((sx - xf).powi(2) + (sy - yf).powi(2)).sqrt();
                if disp > maximum {
                    maximum = disp;
                }
                if (sx - xf).abs() + (sy - yf).abs() < 0.0001 {
                    continue;
                }
                if !(0.0..255.0).contains(&sx) || !(0.0..255.0).contains(&sy) {
                    continue;
                }
                let ix = sx as usize;
                let iy = sy as usize;
                let i = (iy * FRAME_SIZE + ix) * 4;
                let o = n * 4;
                let tx = sx - ix as f64;
                let ty = sy - iy as f64;
                let wa = (1.0 - tx) * (1.0 - ty);
                let wb = tx * (1.0 - ty);
                let wc = (1.0 - tx) * ty;
                let wd = tx * ty;
                for c in 0..4 {
                    let v = src[i + c] as f64 * wa
                        + src[i + 4 + c] as f64 * wb
                        + src[i + 1024 + c] as f64 * wc
                        + src[i + 1028 + c] as f64 * wd;
                    self.output[o + c] = (v + 0.5) as u8;
                }
            }
        }
        self.max_displacement = self.max_displacement.max(maximum * 1.25);
        &self.output
    }

    /// 兼容一步式调用：推进动力学并返回 `256x256` 预乘 RGBA 像素引用。
    #[allow(clippy::too_many_arguments)]
    pub fn apply<'a>(
        &'a mut self,
        frame: &'a Arc<PoseFrame>,
        active: bool,
        head: bool,
        energy: f64,
        local_hand: [f64; 2],
        time: f64,
        dt: f64,
        sleeping: bool,
    ) -> &'a [u8; FRAME_BYTES] {
        let _ = time;
        let face_x = frame.landmark.face[0] as f64;
        self.step_dynamics(TouchDynamicsInput {
            active,
            head,
            energy,
            local_hand,
            gaze_target: None,
            face_x_hint: face_x,
            dt,
            sleeping,
        });
        self.render_deformed(frame, sleeping)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TouchDynamicsInput {
    pub active: bool,
    pub head: bool,
    pub energy: f64,
    pub local_hand: [f64; 2],
    pub gaze_target: Option<[f64; 2]>,
    pub face_x_hint: f64,
    pub dt: f64,
    pub sleeping: bool,
}
