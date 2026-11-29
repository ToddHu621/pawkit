//! 毛玻璃背景亮度实时采样与 WCAG 对比度自适应着色求解。
//!
//! 在岛体窗口外部四周采样 7 个物理像素点，综合均值与最亮样本估计背景明暗，
//! 按 WCAG `4.8:1` 目标对比度通过二分搜索求出最小所需着墨量：
//! 同色系壁纸下尽量保持通透水晶感，反差壁纸下自动加浓保证文字锐利可读。

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 目标文字对比度（WCAG AA+）。
pub const TEXT_CONTRAST: f32 = 4.8;
/// 深色玻璃底色（sRGB 0..1）。
pub const DARK_GROUND: [f32; 3] = [0x1C as f32 / 255.0, 0x1C as f32 / 255.0, 0x1E as f32 / 255.0];
/// 浅色玻璃底色（sRGB 0..1）。
pub const LIGHT_GROUND: [f32; 3] = [248.0 / 255.0, 248.0 / 255.0, 250.0 / 255.0];
/// 深色玻璃上的白色主文字。
pub const WHITE_INK: [f32; 3] = [1.0, 1.0, 1.0];
/// 浅色玻璃上的深墨主文字。
pub const DARK_INK: [f32; 3] = [22.0 / 255.0, 22.0 / 255.0, 26.0 / 255.0];

pub(crate) const BACKDROP_LUMA_COLOR_KEY: &str = "peeko_backdrop_luma_color";

/// 将最新采样的背景 RGB（0..1）存入 egui 帧上下文供液态玻璃外壳读取。
#[inline]
pub fn set_backdrop_luma_color(ctx: &egui::Context, color: Option<[f32; 3]>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(BACKDROP_LUMA_COLOR_KEY), color));
}

/// 读取当前 egui 上下文缓存的背景采样 RGB（0..1）。
#[inline]
pub fn active_backdrop_luma_color(ctx: &egui::Context) -> Option<[f32; 3]> {
    ctx.data(|d| d.get_temp::<Option<[f32; 3]>>(egui::Id::new(BACKDROP_LUMA_COLOR_KEY)))
        .flatten()
}

/// WCAG 2.1 相对亮度（输入为 sRGB 0..1）。
pub fn rel_luminance(c: [f32; 3]) -> f32 {
    #[inline]
    fn linearize(v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linearize(c[0]) + 0.7152 * linearize(c[1]) + 0.0722 * linearize(c[2])
}

/// WCAG 2.1 对比度（1.0 ..= 21.0）。
pub fn contrast_ratio(a: [f32; 3], b: [f32; 3]) -> f32 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[inline]
pub fn mix_rgb_f32(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// 二分求解使 `ink` 在 `mix(material, toward, t)` 上至少达到 `target` 对比度的最小混合比例。
pub fn tint_for_contrast(
    material: [f32; 3],
    ink: [f32; 3],
    toward: [f32; 3],
    min: f32,
    max: f32,
    target: f32,
) -> f32 {
    let meets = |t: f32| contrast_ratio(mix_rgb_f32(material, toward, t), ink) >= target;
    if meets(min) {
        return min;
    }
    if !meets(max) {
        return max;
    }
    let (mut lo, mut hi) = (min, max);
    for _ in 0..20 {
        let mid = 0.5 * (lo + hi);
        if meets(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// 将四周采样点合成为单一背景估计色：均值与最亮样本 50/50 混合，兼顾亮斑与整体明暗。
pub fn backdrop_estimate(samples: &[[f32; 3]]) -> Option<[f32; 3]> {
    if samples.is_empty() {
        return None;
    }
    let n = samples.len() as f32;
    let mean = samples.iter().fold([0.0f32; 3], |acc, c| {
        [acc[0] + c[0] / n, acc[1] + c[1] / n, acc[2] + c[2] / n]
    });
    let brightest = samples
        .iter()
        .copied()
        .max_by(|a, b| rel_luminance(*a).total_cmp(&rel_luminance(*b)))?;
    Some(mix_rgb_f32(mean, brightest, 0.5))
}

/// 求解深色毛玻璃所需不透明度（0..1），确保白色文字对比度 >= 4.8:1。
pub fn solve_dark_glass_tint(backdrop: Option<[f32; 3]>, blurred: bool) -> f32 {
    let bg = backdrop.unwrap_or([0.6; 3]);
    let need = tint_for_contrast(bg, WHITE_INK, DARK_GROUND, 0.0, 0.95, TEXT_CONTRAST);
    if blurred {
        (need + 0.03).clamp(0.20, 0.95)
    } else {
        (need + 0.20).clamp(0.62, 0.92)
    }
}

/// 求解浅色毛玻璃所需不透明度（0..1），确保深墨文字对比度 >= 4.8:1。
pub fn solve_light_glass_tint(backdrop: Option<[f32; 3]>, blurred: bool) -> f32 {
    let bg = backdrop.unwrap_or([0.35; 3]);
    let need = tint_for_contrast(bg, DARK_INK, LIGHT_GROUND, 0.0, 0.95, TEXT_CONTRAST);
    if blurred {
        (need + 0.03).clamp(0.12, 0.95)
    } else {
        (need + 0.20).clamp(0.72, 0.96)
    }
}

/// 计算环绕岛体窗口外侧的 7 个屏幕物理像素采样坐标（严格落在窗口矩形之外）。
pub fn sample_points_around_rect(
    win_x_px: i32,
    win_y_px: i32,
    w_px: i32,
    h_px: i32,
    is_side: bool,
    side_left: bool,
) -> Vec<(i32, i32)> {
    let w = w_px.max(16);
    let h = h_px.max(16);
    if is_side {
        let near_x = if side_left {
            win_x_px + 6
        } else {
            win_x_px + w - 6
        };
        let mid_x = if side_left {
            win_x_px + (w / 4).clamp(16, 36)
        } else {
            win_x_px + w - (w / 4).clamp(16, 36)
        };
        let far_x = if side_left {
            win_x_px + w + 8
        } else {
            win_x_px - 8
        };
        let top_out = win_y_px - 8;
        let bot_out = win_y_px + h + 8;
        let cy = win_y_px + h / 2;
        let dy = (h / 4).max(16);
        vec![
            (near_x, top_out),
            (mid_x, top_out),
            (near_x, bot_out),
            (mid_x, bot_out),
            (far_x, cy - dy),
            (far_x, cy),
            (far_x, cy + dy),
        ]
    } else {
        let left_out = win_x_px - 10;
        let right_out = win_x_px + w + 10;
        let y1 = win_y_px + 6;
        let y2 = win_y_px + (h / 4).clamp(16, 32);
        let bot_out = win_y_px + h + 8;
        let cx = win_x_px + w / 2;
        let dx = (w / 4).max(24);
        vec![
            (left_out, y1),
            (left_out, y2),
            (right_out, y1),
            (right_out, y2),
            (cx - dx, bot_out),
            (cx, bot_out),
            (cx + dx, bot_out),
        ]
    }
}

#[derive(Default)]
struct SharedLuma {
    points: Vec<(i32, i32)>,
    color: Option<[f32; 3]>,
}

/// 后台 1.5s 周期屏幕像素亮度采样器，随 `Drop` 干净停止线程。
pub struct BackdropLumaSampler {
    shared: Arc<Mutex<SharedLuma>>,
    stop: Arc<AtomicBool>,
}

impl BackdropLumaSampler {
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(SharedLuma::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let state = shared.clone();
        let flag = stop.clone();
        let _ = std::thread::Builder::new()
            .name("pawkit-backdrop-luma".into())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    let points = state.lock().map(|s| s.points.clone()).unwrap_or_default();
                    if !points.is_empty() {
                        let samples = sample_screen_pixels(&points);
                        if let Some(est) = backdrop_estimate(&samples) {
                            if let Ok(mut s) = state.lock() {
                                s.color = Some(est);
                            }
                        }
                    }
                    for _ in 0..15 {
                        if flag.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        Self { shared, stop }
    }

    pub fn set_points(&self, points: Vec<(i32, i32)>) {
        if let Ok(mut s) = self.shared.lock() {
            if s.points != points {
                s.points = points;
            }
        }
    }

    pub fn color(&self) -> Option<[f32; 3]> {
        self.shared.lock().ok().and_then(|s| s.color)
    }
}

impl Drop for BackdropLumaSampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
fn sample_screen_pixels(points: &[(i32, i32)]) -> Vec<[f32; 3]> {
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    unsafe {
        let dc = GetDC(None);
        if dc.0.is_null() {
            return Vec::new();
        }
        let out = points
            .iter()
            .filter_map(|&(x, y)| {
                let c = GetPixel(dc, x, y).0;
                (c != 0xFFFF_FFFF).then(|| {
                    [
                        (c & 0xFF) as f32 / 255.0,
                        ((c >> 8) & 0xFF) as f32 / 255.0,
                        ((c >> 16) & 0xFF) as f32 / 255.0,
                    ]
                })
            })
            .collect();
        let _ = ReleaseDC(None, dc);
        out
    }
}

#[cfg(not(windows))]
fn sample_screen_pixels(_points: &[(i32, i32)]) -> Vec<[f32; 3]> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_contrast_matches_spec() {
        assert!((contrast_ratio([1.0; 3], [0.0; 3]) - 21.0).abs() < 0.01);
        assert!((contrast_ratio([0.5; 3], [0.5; 3]) - 1.0).abs() < 1e-5);
        let g = 0x76 as f32 / 255.0;
        assert!((contrast_ratio([g; 3], [1.0; 3]) - 4.54).abs() < 0.02);
    }

    #[test]
    fn dark_and_light_glass_tints_achieve_wcag_48_across_backdrops() {
        for bg in [[1.0; 3], [0.95, 0.9, 0.7], [0.5; 3], [0.08; 3], [0.0; 3]] {
            for blurred in [true, false] {
                let td = solve_dark_glass_tint(Some(bg), blurred);
                let cr_d = contrast_ratio(mix_rgb_f32(bg, DARK_GROUND, td), WHITE_INK);
                assert!(
                    cr_d >= TEXT_CONTRAST - 0.02,
                    "dark glass contrast {cr_d:.2} < 4.8 on bg={bg:?} blurred={blurred} tint={td}"
                );

                let tl = solve_light_glass_tint(Some(bg), blurred);
                let cr_l = contrast_ratio(mix_rgb_f32(bg, LIGHT_GROUND, tl), DARK_INK);
                assert!(
                    cr_l >= TEXT_CONTRAST - 0.02,
                    "light glass contrast {cr_l:.2} < 4.8 on bg={bg:?} blurred={blurred} tint={tl}"
                );
            }
        }
        assert!(solve_dark_glass_tint(Some([0.05; 3]), true) < solve_dark_glass_tint(Some([1.0; 3]), true));
        assert!(solve_light_glass_tint(Some([1.0; 3]), true) < solve_light_glass_tint(Some([0.0; 3]), true));
    }

    #[test]
    fn backdrop_estimate_blends_mean_and_brightest_50_50() {
        assert_eq!(backdrop_estimate(&[]), None);
        let est = backdrop_estimate(&[[0.0; 3], [0.0; 3], [0.0; 3], [1.0; 3]]).unwrap();
        assert!((est[0] - 0.625).abs() < 1e-5, "{est:?}");
        assert_eq!(backdrop_estimate(&[[0.2, 0.4, 0.6]]), Some([0.2, 0.4, 0.6]));
    }

    #[test]
    fn sample_points_returns_seven_coords_outside_window() {
        let (x, y, w, h) = (500, 100, 400, 200);
        for (is_side, side_left) in [(false, false), (true, true), (true, false)] {
            let pts = sample_points_around_rect(x, y, w, h, is_side, side_left);
            assert_eq!(pts.len(), 7);
            for (px, py) in pts {
                let inside = px >= x && px < x + w && py >= y && py < y + h;
                assert!(
                    !inside,
                    "point ({px},{py}) must stay outside rect ({x},{y},{w},{h}) for is_side={is_side} left={side_left}"
                );
            }
        }
    }
}
