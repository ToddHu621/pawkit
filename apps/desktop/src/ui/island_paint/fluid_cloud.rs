use super::lerp_rgba;
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::f32::consts::FRAC_PI_2;

// ==================== 5. 流彩云境 FluidCloud 状态机与抗锯齿着色网格 ====================

pub(super) const TINT_FADE_SECS: f64 = 0.45;
const GLOW_RX: f32 = 152.0;
const GLOW_RY: f32 = 100.0;
const SEEK_TAIL: f32 = 96.0;
const SEEK_LEAD: f32 = 16.0;
const SEEK_RY: f32 = 30.0;
const FLUID_ROW_STEP: f32 = 6.0;
const FLUID_COL_STEP: f32 = 9.0;

/// 无封面时的中性雾灰基准色。
pub const FLUID_NEUTRAL_RGB: [f32; 3] = [0.62, 0.66, 0.74];

const CHASE_ROWS: [f32; 23] = [
    -16.0, -11.0, -8.2, -6.2, -4.6, -3.4, -2.4, -1.5, -1.0, -0.65, -0.32, 0.0, 0.32, 0.65, 1.0,
    1.5, 2.4, 3.4, 4.6, 6.2, 8.2, 11.0, 16.0,
];

/// 流彩云境状态机：
/// 中性微灰玻璃雾底 + 封面主色无跳变交叉淡入 + 光标散光 + 播放进度彗尾追光。
#[derive(Clone, Debug)]
pub struct FluidCloud {
    pub(super) t: f64,
    tint_from: [f32; 3],
    tint_to: [f32; 3],
    tint_at: f64,
    cursor: Option<(f32, f32)>,
    glow: (f32, f32),
    glow_a: f32,
    glow_moving: bool,
    seek: Option<(f32, f32)>,
    seek_xy: (f32, f32),
    seek_a: f32,
    seek_hot: f32,
    opacity_override: Option<f32>,
}

impl Default for FluidCloud {
    fn default() -> Self {
        Self {
            t: 0.0,
            tint_from: FLUID_NEUTRAL_RGB,
            tint_to: FLUID_NEUTRAL_RGB,
            tint_at: f64::NEG_INFINITY,
            cursor: None,
            glow: (0.0, 0.0),
            glow_a: 0.0,
            glow_moving: false,
            seek: None,
            seek_xy: (0.0, 0.0),
            seek_a: 0.0,
            seek_hot: 0.0,
            opacity_override: None,
        }
    }
}

impl FluidCloud {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_opacity_override(&mut self, opacity: Option<f32>) {
        self.opacity_override = opacity.map(|v| v.clamp(0.45, 1.0));
    }

    pub fn neutral() -> [f32; 3] {
        FLUID_NEUTRAL_RGB
    }

    /// 推进一帧动画状态。
    pub fn advance(&mut self, time: f64, dt: f32) {
        self.t = time;
        let k = (dt * 15.0).clamp(0.0, 1.0);
        match self.cursor {
            Some((tx, ty)) => {
                let (dx, dy) = (tx - self.glow.0, ty - self.glow.1);
                self.glow.0 += dx * k;
                self.glow.1 += dy * k;
                self.glow_a += (1.0 - self.glow_a) * (dt * 5.5).clamp(0.0, 1.0);
                self.glow_moving = dx.abs() + dy.abs() > 0.35;
            }
            None => {
                self.glow_a += (0.0 - self.glow_a) * (dt * 6.5).clamp(0.0, 1.0);
                self.glow_moving = self.glow_a > 0.004;
            }
        }
        if self.glow_a < 0.003 {
            self.glow_a = 0.0;
        }

        match self.seek {
            Some((sx, sy)) => {
                let sk = (dt * 18.0).clamp(0.0, 1.0);
                self.seek_xy.0 += (sx - self.seek_xy.0) * sk;
                self.seek_xy.1 += (sy - self.seek_xy.1) * sk;
                self.seek_a += (self.seek_hot - self.seek_a) * (dt * 6.0).clamp(0.0, 1.0);
            }
            None => {
                self.seek_a += (0.0 - self.seek_a) * (dt * 6.0).clamp(0.0, 1.0);
            }
        }
        if self.seek_a < 0.003 {
            self.seek_a = 0.0;
        }
    }

    /// 更新岛体局部光标位置（移出岛体传 `None`）。
    pub fn set_cursor(&mut self, local_pos: Option<(f32, f32)>) {
        if let (Some(p), None) = (local_pos, self.cursor) {
            self.glow = p;
        }
        self.cursor = local_pos;
    }

    /// 更新岛体局部进度条头部位置与追光热度（暂停 `0.45`，播放 `0.62`，按住拖动 `1.0`）。
    pub fn set_seek(&mut self, head: Option<(f32, f32)>, hot: f32) {
        if let (Some(p), None) = (head, self.seek) {
            self.seek_xy = p;
            self.seek_a = 0.0;
        }
        self.seek = head;
        self.seek_hot = hot.clamp(0.0, 1.0);
    }

    /// 设置目标封面主色（0.45s 平滑交叉淡入，全程无亮度闪跳）。
    pub fn set_tint(&mut self, rgb: [f32; 3]) {
        if rgb == self.tint_to {
            return;
        }
        self.tint_from = self.tint_now();
        self.tint_to = rgb;
        self.tint_at = self.t;
    }

    /// 当前插值主色。
    pub fn tint_now(&self) -> [f32; 3] {
        let u = ((self.t - self.tint_at) / TINT_FADE_SECS).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - u).powi(3);
        [
            self.tint_from[0] + (self.tint_to[0] - self.tint_from[0]) * e,
            self.tint_from[1] + (self.tint_to[1] - self.tint_from[1]) * e,
            self.tint_from[2] + (self.tint_to[2] - self.tint_from[2]) * e,
        ]
    }

    /// 当前主色向白色提亮 `to_white` 后的 `Color32`（供进度条彗尾与追光同步变色）。
    pub fn tint_color(&self, to_white: f32) -> Color32 {
        let c = self.tint_now();
        let k = to_white.clamp(0.0, 1.0);
        let q = |v: f32| ((v + (1.0 - v) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgb(q(c[0]), q(c[1]), q(c[2]))
    }

    /// 从原始 RGBA 像素提取饱和度加权封面主色并归一化明度。
    pub fn tint_from_rgba(width: u32, height: u32, rgba: &[u8]) -> [f32; 3] {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() < w.saturating_mul(h).saturating_mul(4) {
            return FLUID_NEUTRAL_RGB;
        }
        let step = (w.min(h) / 16).max(1);
        let (mut r, mut g, mut b, mut n) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let idx = (y * w + x) * 4;
                let (rr, gg, bb) = (
                    rgba[idx] as f32 / 255.0,
                    rgba[idx + 1] as f32 / 255.0,
                    rgba[idx + 2] as f32 / 255.0,
                );
                let mx = rr.max(gg).max(bb);
                let mn = rr.min(gg).min(bb);
                let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
                let wgt = (0.25 + sat) * (0.30 + mx);
                r += rr * wgt;
                g += gg * wgt;
                b += bb * wgt;
                n += wgt;
                x += step;
            }
            y += step;
        }
        if n <= 0.0 {
            return FLUID_NEUTRAL_RGB;
        }
        normalize_tint([r / n, g / n, b / n])
    }

    /// 从 `egui::ColorImage` 提取封面主色。
    pub fn tint_from_image(image: &egui::ColorImage) -> [f32; 3] {
        let [w, h] = image.size;
        if w == 0 || h == 0 {
            return FLUID_NEUTRAL_RGB;
        }
        let step = (w.min(h) / 16).max(1);
        let (mut r, mut g, mut b, mut n) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let p = image.pixels[y * w + x];
                let (rr, gg, bb) = (p.r() as f32 / 255.0, p.g() as f32 / 255.0, p.b() as f32 / 255.0);
                let mx = rr.max(gg).max(bb);
                let mn = rr.min(gg).min(bb);
                let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
                let wgt = (0.25 + sat) * (0.30 + mx);
                r += rr * wgt;
                g += gg * wgt;
                b += bb * wgt;
                n += wgt;
                x += step;
            }
            y += step;
        }
        if n <= 0.0 {
            return FLUID_NEUTRAL_RGB;
        }
        normalize_tint([r / n, g / n, b / n])
    }

    /// 无封面时的柔和标题哈希色。
    pub fn tint_from_title(title: &str) -> [f32; 3] {
        if title.trim().is_empty() {
            return FLUID_NEUTRAL_RGB;
        }
        let mut h: u32 = 2_166_136_261;
        for b in title.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16_777_619);
        }
        normalize_tint(hsv_to_rgb((h % 360) as f32, 0.30, 0.92))
    }

    /// 是否仍处于过渡/追光动效中（用于静止零重绘省电门控）。
    pub fn animating(&self) -> bool {
        (self.t - self.tint_at) < TINT_FADE_SECS
            || self.glow_moving
            || (self.glow_a > 0.0 && self.glow_a < 0.996)
            || (self.seek_a - if self.seek.is_some() { self.seek_hot } else { 0.0 }).abs() > 0.004
    }

    /// 玻璃底色透明度 `(顶部, 底部)`：
    /// - 启用 Win11 实时毛玻璃时采用更通透的 `0.52`（收起）/ `0.72 -> 0.38`（展开），兼顾通透感与白底可读性；
    /// - 无实时模糊时回落经典悬浮云曲线 `0.52`（收起）/ `0.88 -> 0.34`（展开）。
    pub fn glass_alpha_ex(expand: f32, live_blur: bool) -> (f32, f32) {
        let pc = expand.clamp(0.0, 1.0);
        let collapsed = 0.52;
        let (exp_top, exp_bottom) = if live_blur {
            (0.72, 0.38)
        } else {
            (0.88, 0.34)
        };
        (
            collapsed + (exp_top - collapsed) * pc,
            collapsed + (exp_bottom - collapsed) * pc,
        )
    }

    /// 兼容默认调用：返回无实时模糊时的基础透明度曲线 `(顶部, 底部)`。
    pub fn glass_alpha(expand: f32) -> (f32, f32) {
        Self::glass_alpha_ex(expand, false)
    }

    /// 中性微灰明度（0..255）。
    pub fn gray_at(expand: f32, v: f32) -> f32 {
        let expand = expand.clamp(0.0, 1.0);
        let base = 54.0 + (36.0 - 54.0) * expand;
        let drop = (4.0 + 10.0 * expand) * v.clamp(0.0, 1.0);
        (base - drop).clamp(18.0, 80.0)
    }

    /// 合成局部坐标 `(x, y)` 处的未预乘 `Color32`（支持按是否启用实时毛玻璃自适应通透曲线）。
    pub fn compose_ex(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        expand: f32,
        live_blur: bool,
    ) -> Color32 {
        let w = w.max(1.0);
        let h = h.max(1.0);
        let (u, v) = ((x / w).clamp(0.0, 1.0), (y / h).clamp(0.0, 1.0));
        let expand = expand.clamp(0.0, 1.0);

        let a0 = if let Some(ov) = self.opacity_override {
            ov.clamp(0.45, 1.0)
        } else {
            let (at, ab) = Self::glass_alpha_ex(expand, live_blur);
            at + (ab - at) * v.powf(1.3)
        };
        let g = Self::gray_at(expand, v) / 255.0;
        let mut a = a0;
        let mut c = [g * a0; 3];

        let tint = self.tint_now();
        let edge = 0.22 + 0.78 * (-(u / 0.32).powi(2)).exp();
        source_over(&mut c, &mut a, tint, 0.22 * edge * (0.55 + 0.45 * expand));

        if self.glow_a > 0.003 {
            let dx = (x - self.glow.0) / GLOW_RX;
            let dy = (y - self.glow.1) / GLOW_RY;
            let e = (-(dx * dx + dy * dy) * 1.5).exp();
            source_over(&mut c, &mut a, [1.0, 1.0, 1.0], 0.12 * e * self.glow_a);
        }

        if self.seek_a > 0.003 {
            let dx = x - self.seek_xy.0;
            let along = if dx >= 0.0 {
                (-(dx / SEEK_LEAD).powi(2) * 1.6).exp()
            } else {
                (-(-dx / SEEK_TAIL).powf(1.3)).exp()
            };
            let dy = (y - self.seek_xy.1) / SEEK_RY;
            let e = along * (-(dy * dy) * 1.6).exp();
            source_over(&mut c, &mut a, tint, 0.065 * e * self.seek_a);
        }

        unmultiply_rgba(c, a)
    }

    /// 合成局部坐标 `(x, y)` 处的未预乘 `Color32`。
    pub fn compose(&self, x: f32, y: f32, w: f32, h: f32, expand: f32) -> Color32 {
        self.compose_ex(x, y, w, h, expand, false)
    }

    /// 构建圆角岛体二维采样着色网格 + 外沿 `1.0 / ppp` 物理像素抗锯齿羽化环（外环 `alpha = 0`）。
    pub fn build_shaded_shell_mesh(
        &self,
        rect: Rect,
        radius: f32,
        expand: f32,
        alpha: f32,
        ppp: f32,
    ) -> egui::Shape {
        self.build_shaded_shell_mesh_ex(rect, radius, expand, alpha, ppp, false)
    }

    /// 支持按 Win11 实时毛玻璃状态切换通透曲线的圆角岛体着色网格。
    pub fn build_shaded_shell_mesh_ex(
        &self,
        rect: Rect,
        radius: f32,
        expand: f32,
        alpha: f32,
        ppp: f32,
        live_blur: bool,
    ) -> egui::Shape {
        let a_scale = alpha.clamp(0.0, 1.0);
        if a_scale <= 0.005 || rect.width() < 2.0 || rect.height() < 2.0 {
            return egui::Shape::Noop;
        }
        let w = rect.width();
        let h = rect.height();
        let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
        let feather = 1.0 / ppp.max(0.5);

        let mut raw_rows: Vec<(f32, f32, f32)> = Vec::with_capacity(56);
        const N_CORNER: usize = 24;
        if r > 0.25 {
            for i in 0..=N_CORNER {
                let ang = (i as f32 / N_CORNER as f32) * FRAC_PI_2;
                let y = rect.top() + r - r * ang.cos();
                let inset = r - r * ang.sin();
                raw_rows.push((y, rect.left() + inset, rect.right() - inset));
            }
            if rect.bottom() - r > rect.top() + r + 0.25 {
                raw_rows.push((rect.bottom() - r, rect.left(), rect.right()));
            }
            for i in 1..=N_CORNER {
                let ang = (i as f32 / N_CORNER as f32) * FRAC_PI_2;
                let y = rect.bottom() - r + r * ang.sin();
                let inset = r - r * ang.cos();
                raw_rows.push((y, rect.left() + inset, rect.right() - inset));
            }
        } else {
            raw_rows.push((rect.top(), rect.left(), rect.right()));
            raw_rows.push((rect.bottom(), rect.left(), rect.right()));
        }

        let rows = densify_rows(raw_rows);
        let cols = ((w / FLUID_COL_STEP).ceil() as usize).clamp(10, 64);

        let shade = |px: f32, py: f32| -> Color32 {
            let base = self.compose_ex(px - rect.left(), py - rect.top(), w, h, expand, live_blur);
            let [cr, cg, cb, ca] = base.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(cr, cg, cb, ((ca as f32) * a_scale).round() as u8)
        };

        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(rows.len() * cols * 4 + rows.len() * 8);
        mesh.indices.reserve(rows.len() * cols * 6 + rows.len() * 12);

        for pair in rows.windows(2) {
            let (ya, la, ra) = pair[0];
            let (yb, lb, rb) = pair[1];
            for i in 0..cols {
                let t0 = i as f32 / cols as f32;
                let t1 = (i + 1) as f32 / cols as f32;
                let ax0 = la + (ra - la) * t0;
                let ax1 = la + (ra - la) * t1;
                let bx0 = lb + (rb - lb) * t0;
                let bx1 = lb + (rb - lb) * t1;
                let id = mesh.vertices.len() as u32;
                mesh.colored_vertex(Pos2::new(ax0, ya), shade(ax0, ya));
                mesh.colored_vertex(Pos2::new(ax1, ya), shade(ax1, ya));
                mesh.colored_vertex(Pos2::new(bx1, yb), shade(bx1, yb));
                mesh.colored_vertex(Pos2::new(bx0, yb), shade(bx0, yb));
                mesh.add_triangle(id, id + 1, id + 2);
                mesh.add_triangle(id, id + 2, id + 3);
            }
        }

        // 顺时针闭合轮廓：右侧自上而下 + 底边横向分段 + 左侧自下而上 + 顶边横向分段
        let mut perim: Vec<Pos2> = Vec::with_capacity(rows.len() * 2 + cols * 2);
        if let Some(&(yt, lt, rt)) = rows.first() {
            if rt - lt > 0.5 {
                for i in 0..cols {
                    let t = i as f32 / cols as f32;
                    perim.push(Pos2::new(lt + (rt - lt) * t, yt));
                }
            }
        }
        for &(y, _, rx) in &rows {
            push_unique_pt(&mut perim, Pos2::new(rx, y));
        }
        if let Some(&(yb, lb, rb)) = rows.last() {
            if rb - lb > 0.5 {
                for i in 1..cols {
                    let t = i as f32 / cols as f32;
                    push_unique_pt(&mut perim, Pos2::new(rb - (rb - lb) * t, yb));
                }
            }
        }
        for &(y, lx, _) in rows.iter().rev() {
            push_unique_pt(&mut perim, Pos2::new(lx, y));
        }
        if perim.len() >= 3 && (perim[0] - *perim.last().unwrap()).length() < 0.05 {
            perim.pop();
        }

        let m = perim.len();
        if m >= 3 {
            let seg_normal = |a: Pos2, b: Pos2| -> Vec2 {
                let d = (b - a).normalized();
                Vec2::new(d.y, -d.x)
            };
            let vert_normal = |idx: usize| -> Vec2 {
                let prev = seg_normal(perim[(idx + m - 1) % m], perim[idx]);
                let next = seg_normal(perim[idx], perim[(idx + 1) % m]);
                (prev + next) / (1.0 + prev.dot(next)).max(0.25)
            };
            let clear_col = |p: Pos2| -> Color32 {
                let c = shade(p.x, p.y);
                let [cr, cg, cb, _] = c.to_srgba_unmultiplied();
                Color32::from_rgba_unmultiplied(cr, cg, cb, 0)
            };
            for i in 0..m {
                let j = (i + 1) % m;
                let (a, b) = (perim[i], perim[j]);
                let (na, nb) = (vert_normal(i), vert_normal(j));
                let oa = a + na * feather;
                let ob = b + nb * feather;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, shade(a.x, a.y));
                mesh.colored_vertex(b, shade(b.x, b.y));
                mesh.colored_vertex(ob, clear_col(ob));
                mesh.colored_vertex(oa, clear_col(oa));
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }

        egui::Shape::mesh(mesh)
    }

    /// 构建贴顶凹肩刘海态的二维着色网格（`notch_sections` 梯形分格 + 开放 U 形 `1.0 / ppp` 羽化带，顶边齐平不羽化）。
    #[allow(clippy::too_many_arguments)]
    pub fn build_shaded_notch_mesh_ex(
        &self,
        rect: Rect,
        flare: f32,
        flare_h: f32,
        radius: f32,
        phase: f32,
        alpha: f32,
        ppp: f32,
        live_blur: bool,
    ) -> egui::Shape {
        let a_scale = alpha.clamp(0.0, 1.0);
        if a_scale <= 0.005 || rect.width() < 2.0 || rect.height() < 2.0 {
            return egui::Shape::Noop;
        }
        let raw_rows = crate::ui::notch_shape::notch_sections(rect, flare, flare_h, radius);
        if raw_rows.len() < 2 {
            return egui::Shape::Noop;
        }
        let rows = densify_rows(raw_rows);
        let w = rect.width();
        let h = rect.height();
        let feather = 1.0 / ppp.max(0.5);
        let cols = (((w + flare.max(0.0) * 2.0) / FLUID_COL_STEP).ceil() as usize).clamp(10, 64);

        let shade = |px: f32, py: f32| -> Color32 {
            let base = self.compose_ex(px - rect.left(), py - rect.top(), w, h, phase, live_blur);
            let [cr, cg, cb, ca] = base.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(cr, cg, cb, ((ca as f32) * a_scale).round() as u8)
        };

        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(rows.len() * cols * 4 + rows.len() * 8);
        mesh.indices.reserve(rows.len() * cols * 6 + rows.len() * 12);

        for pair in rows.windows(2) {
            let (ya, la, ra) = pair[0];
            let (yb, lb, rb) = pair[1];
            for i in 0..cols {
                let t0 = i as f32 / cols as f32;
                let t1 = (i + 1) as f32 / cols as f32;
                let ax0 = la + (ra - la) * t0;
                let ax1 = la + (ra - la) * t1;
                let bx0 = lb + (rb - lb) * t0;
                let bx1 = lb + (rb - lb) * t1;
                let id = mesh.vertices.len() as u32;
                mesh.colored_vertex(Pos2::new(ax0, ya), shade(ax0, ya));
                mesh.colored_vertex(Pos2::new(ax1, ya), shade(ax1, ya));
                mesh.colored_vertex(Pos2::new(bx1, yb), shade(bx1, yb));
                mesh.colored_vertex(Pos2::new(bx0, yb), shade(bx0, yb));
                mesh.add_triangle(id, id + 1, id + 2);
                mesh.add_triangle(id, id + 2, id + 3);
            }
        }

        // 开放 U 形外轮廓（右上肩顶 -> 右侧 -> 底边分段 -> 左侧 -> 左上肩顶，跳过贴顶水平边）
        let mut perim: Vec<Pos2> = Vec::with_capacity(rows.len() * 2 + cols);
        for &(y, _, rx) in &rows {
            push_unique_pt(&mut perim, Pos2::new(rx, y));
        }
        if let Some(&(yb, lb, rb)) = rows.last() {
            if rb - lb > 0.5 {
                for i in 1..cols {
                    let t = i as f32 / cols as f32;
                    push_unique_pt(&mut perim, Pos2::new(rb - (rb - lb) * t, yb));
                }
            }
        }
        for &(y, lx, _) in rows.iter().rev() {
            push_unique_pt(&mut perim, Pos2::new(lx, y));
        }

        let m = perim.len();
        if m >= 2 {
            let clear_col = |p: Pos2| -> Color32 {
                let c = shade(p.x, p.y);
                let [cr, cg, cb, _] = c.to_srgba_unmultiplied();
                Color32::from_rgba_unmultiplied(cr, cg, cb, 0)
            };
            for i in 0..m - 1 {
                let (a, b) = (perim[i], perim[i + 1]);
                if a.y <= rect.top() + 0.01 && b.y <= rect.top() + 0.01 {
                    continue;
                }
                let na = crate::ui::notch_shape::notch_edge_normal(&perim, i);
                let nb = crate::ui::notch_shape::notch_edge_normal(&perim, i + 1);
                let oa = a + na * feather;
                let ob = b + nb * feather;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, shade(a.x, a.y));
                mesh.colored_vertex(b, shade(b.x, b.y));
                mesh.colored_vertex(ob, clear_col(ob));
                mesh.colored_vertex(oa, clear_col(oa));
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }

        egui::Shape::mesh(mesh)
    }

    /// 绘制解析式进度条追光彗尾（五层连续函数单网格合成：外晕 + 已播底光 + 中轴光带 + 亮核 + 楔形尖光针）。
    pub fn paint_chase_comet(
        &self,
        painter: &egui::Painter,
        bar_rect: Rect,
        frac: f32,
        hot: f32,
        s: f32,
    ) {
        let s = s.max(0.5);
        let frac = frac.clamp(0.0, 1.0);
        let bw_dip = bar_rect.width() / s;
        let span = bw_dip * frac;
        if span < 0.5 || bar_rect.height() < 0.5 {
            return;
        }
        let th = (bar_rect.height() / s).max(1.0);
        let hot = hot.clamp(0.0, 1.0);

        // 已播放段柔和亮底
        painter.rect_filled(
            Rect::from_min_size(
                bar_rect.min,
                Vec2::new((bar_rect.width() * frac).max(bar_rect.height()), bar_rect.height()),
            ),
            bar_rect.height() * 0.5,
            self.tint_color(0.78),
        );

        let tint = self.tint_color(0.30);
        let tail = 30.0 + 26.0 * hot;
        let sy = th * 0.46;
        let by = th * 1.15 + 1.4 * hot;
        let cx = th * 1.1;
        let cy = th * 0.9;
        let nx = th * 0.85;
        let ny = th * 0.32;
        let ramp = 6.0_f32;
        let lead = 6.0_f32;

        let ppp = painter.ctx().pixels_per_point().max(0.5);
        let pixel = 1.0 / (s * ppp).max(0.1);
        let filter_variance = pixel * pixel / 6.0;
        let filtered = |offset: f32, width: f32| -> f32 {
            let variance = width * width + filter_variance;
            width / variance.sqrt() * (-offset * offset / variance).exp()
        };

        let a_halo = 0.045 + 0.045 * hot;
        let a_under = 0.26 + 0.10 * hot;
        let a_band = 0.16 + 0.16 * hot;
        let a_core = 0.24 + 0.22 * hot;
        let a_needle = 0.50 + 0.30 * hot;

        let c_halo = lerp_rgba(tint, Color32::WHITE, 0.34);
        let c_under = lerp_rgba(tint, Color32::WHITE, 0.46);
        let c_band = lerp_rgba(tint, Color32::WHITE, 0.66);
        let c_core = lerp_rgba(tint, Color32::WHITE, 0.90);
        let c_needle = lerp_rgba(tint, Color32::WHITE, 0.97);

        let head = span;
        let n_back = (span / 1.0).ceil().max(2.0) as usize;
        let n_fwd = (lead / 0.6).ceil().max(2.0) as usize;
        let mut xs = Vec::with_capacity(n_back + n_fwd + 1);
        for i in 0..=n_back {
            xs.push(span * (i as f32 / n_back as f32));
        }
        for i in 1..=n_fwd {
            xs.push(head + lead * (i as f32 / n_fwd as f32));
        }
        let cols = xs.len();

        let origin_x = bar_rect.left();
        let center_y = bar_rect.center().y;
        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(cols * CHASE_ROWS.len());

        for off in CHASE_ROWS {
            for &x in &xs {
                let d = head - x;
                let back = (-(d.max(0.0) / tail).powf(1.35)).exp();
                let d_front = d - off.abs();
                let fwd = if d_front >= 0.0 {
                    1.0
                } else {
                    let q = (-d_front / lead).min(1.0);
                    (1.0 - q).powi(2) * (1.0 + 2.0 * q)
                };
                let st = (x / ramp).clamp(0.0, 1.0);
                let start = st * st * (3.0 - 2.0 * st);
                let prof = back * fwd * start;

                let t_along = (d.max(0.0) / tail).min(1.0);
                let taper = 0.48 + 0.52 * t_along;
                let taper_halo = 0.40 + 0.60 * t_along;
                let halo = (-(off / (by * taper_halo)).powi(2)).exp();
                let band = filtered(off, sy * taper / 1.2_f32.sqrt());
                let core = (-((d / (cx * (0.6 + 0.4 * t_along))).powi(2)
                    + (off / (cy * (0.5 + 0.5 * t_along))).powi(2))
                    * 1.4)
                    .exp();
                let needle =
                    (-(d / nx).powi(2) * 1.2).exp() * filtered(off, ny / 1.2_f32.sqrt());

                let mut acc = [0.0_f32; 3];
                let mut inv = 1.0_f32;
                let mut put = |col: Color32, sa: f32| {
                    let sa = sa.clamp(0.0, 1.0);
                    if sa <= 0.002 {
                        return;
                    }
                    let [cr, cg, cb, _] = col.to_srgba_unmultiplied();
                    acc[0] += cr as f32 / 255.0 * sa * inv;
                    acc[1] += cg as f32 / 255.0 * sa * inv;
                    acc[2] += cb as f32 / 255.0 * sa * inv;
                    inv *= 1.0 - sa;
                };
                put(c_halo, a_halo * prof * halo);
                put(c_under, a_under * fwd * start * band);
                put(c_band, a_band * prof * band);
                put(c_core, a_core * core * fwd);
                put(c_needle, a_needle * needle);

                let a = 1.0 - inv;
                let inv_a = if a > 1e-4 { 1.0 / a } else { 0.0 };
                let q = |v: f32| (v * inv_a * 255.0).round().clamp(0.0, 255.0) as u8;
                let col = Color32::from_rgba_unmultiplied(
                    q(acc[0]),
                    q(acc[1]),
                    q(acc[2]),
                    (a * 255.0).round().clamp(0.0, 255.0) as u8,
                );
                mesh.colored_vertex(Pos2::new(origin_x + x * s, center_y + off * s), col);
            }
        }

        let stride = cols as u32;
        for j in 0..CHASE_ROWS.len() as u32 - 1 {
            for i in 0..stride - 1 {
                let a = j * stride + i;
                let b = a + 1;
                let d = a + stride;
                let e = d + 1;
                mesh.add_triangle(a, b, e);
                mesh.add_triangle(a, e, d);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// 在 `egui::Context` 临时状态中共享访问全局 `FluidCloud` 实例。
pub fn with_active_fluid_cloud<R>(
    ctx: &egui::Context,
    f: impl FnOnce(&mut FluidCloud) -> R,
) -> R {
    let id = egui::Id::new("peeko_active_fluid_cloud_state");
    let mut state = ctx.data_mut(|d| d.get_temp::<FluidCloud>(id)).unwrap_or_default();
    let out = f(&mut state);
    ctx.data_mut(|d| d.insert_temp(id, state));
    out
}

fn push_unique_pt(pts: &mut Vec<Pos2>, p: Pos2) {
    if pts.last().is_none_or(|&prev| (prev - p).length() >= 0.05) {
        pts.push(p);
    }
}

fn densify_rows(rows: Vec<(f32, f32, f32)>) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::with_capacity(rows.len() * 3);
    for w in rows.windows(2) {
        let (ya, la, ra) = w[0];
        let (yb, lb, rb) = w[1];
        out.push(w[0]);
        let n = ((yb - ya) / FLUID_ROW_STEP).ceil() as usize;
        for i in 1..n {
            let t = i as f32 / n as f32;
            out.push((ya + (yb - ya) * t, la + (lb - la) * t, ra + (rb - ra) * t));
        }
    }
    if let Some(&last) = rows.last() {
        out.push(last);
    }
    out
}

fn normalize_tint(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
    let k = 0.90 / mx;
    [(c[0] * k).min(1.0), (c[1] * k).min(1.0), (c[2] * k).min(1.0)]
}

fn source_over(c: &mut [f32; 3], a: &mut f32, src: [f32; 3], sa: f32) {
    let sa = sa.clamp(0.0, 1.0);
    if sa <= 0.0005 {
        return;
    }
    for i in 0..3 {
        c[i] = c[i] * (1.0 - sa) + src[i] * sa;
    }
    *a += sa * (1.0 - *a);
}

fn unmultiply_rgba(c: [f32; 3], a: f32) -> Color32 {
    let inv = if a > 1e-4 { 1.0 / a } else { 0.0 };
    let q = |v: f32| (v * inv * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(
        q(c[0]),
        q(c[1]),
        q(c[2]),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}
