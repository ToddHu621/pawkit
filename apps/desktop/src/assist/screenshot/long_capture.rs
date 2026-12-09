//! 双向滚动长截图拼接引擎（`纵向` + `横向`）与四向去顶底栏裁剪器。
//!
//! 吸收自 ZTools 原生拼接器设计：
//! - 支持纵向向下与横向向右两种滚动方向，拼接满 2 帧后自动锁定方向并识别反向滚动冲突（`DirectionConflict`）；
//! - 自动探测固定不动的首尾导航栏/状态栏（Sticky Header / Footer），避免网页吸顶栏干扰重叠位移搜索；
//! - 采用「16 列缩略条带 + 亮度轮廓 + 边缘梯度轮廓」粗筛 + 全分辨率接缝验证，接缝处做 4px 羽化融合消除割裂线；
//! - 内置上下左右四向裁剪器（`丢弃上/下/左/右侧内容` + `重置裁剪`），一键切掉首尾多余固定栏。

use image::{Rgba, RgbaImage};

/// 最大长截图单边像素上限，防止无限滚动页面耗尽内存。
pub const MAX_LONG_CAPTURE_SPAN_PX: u32 = 16_384;

/// 长截图滚动拼接轴向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
}

impl ScrollAxis {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vertical => "纵向",
            Self::Horizontal => "横向",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        }
    }
}

/// 单帧送入长截图拼接器后的检测结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StitchOutcome {
    /// 首帧已就位。
    Initialized,
    /// 成功检测到正向滚动位移 `added_px` 并无缝追加至长图画布。
    Appended { added_px: u32, total_span_px: u32 },
    /// 画面尚未发生有效滚动（或已滚到底部）。
    Unchanged,
    /// 检测到往回逆向滚动（保持当前已拼画布不被破坏）。
    DirectionConflict,
    /// 当前帧滚动跨度过大导致无重叠区，提示放慢滚动速度。
    LostOverlap,
    /// 已达到单张长截图长度上限。
    ReachedMaxLimit,
}

/// 拼接后四向裁剪边距（单位：物理像素）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FourWayCrop {
    pub top: u32,
    pub bottom: u32,
    pub left: u32,
    pub right: u32,
}

impl FourWayCrop {
    pub const fn is_empty(self) -> bool {
        self.top == 0 && self.bottom == 0 && self.left == 0 && self.right == 0
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// 双向滚动长截图状态机。
pub struct LongCaptureSession {
    axis: ScrollAxis,
    axis_locked: bool,
    base_size: (u32, u32),
    last_frame: Option<RgbaImage>,
    /// 内部统一在「纵向向下增长」坐标系中维护拼接主画布（横向模式下入参自动转置，输出时逆转置，零重复算法分支！）。
    canonical_canvas: Option<RgbaImage>,
    frame_count: u32,
    pub auto_scrolling: bool,
    pub crop: FourWayCrop,
    pub status_hint: String,
}

impl LongCaptureSession {
    pub fn new(axis: ScrollAxis, first_frame: RgbaImage) -> Self {
        let base_size = first_frame.dimensions();
        let canonical = to_canonical(&first_frame, axis);
        Self {
            axis,
            axis_locked: false,
            base_size,
            last_frame: Some(first_frame),
            canonical_canvas: Some(canonical),
            frame_count: 1,
            auto_scrolling: false,
            crop: FourWayCrop::default(),
            status_hint: "滚动鼠标滚轮或点击「自动滚动」开始拼接".into(),
        }
    }

    pub fn axis(&self) -> ScrollAxis {
        self.axis
    }

    pub fn is_axis_locked(&self) -> bool {
        self.axis_locked
    }

    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// 尚未拼接第 2 帧前允许自由切换纵向/横向；拼接多帧后自动锁定方向。
    pub fn set_axis(&mut self, next_axis: ScrollAxis) -> bool {
        if self.axis_locked || self.axis == next_axis {
            return false;
        }
        self.axis = next_axis;
        if let Some(first) = &self.last_frame {
            self.canonical_canvas = Some(to_canonical(first, next_axis));
        }
        self.crop.reset();
        true
    }

    /// 当前未裁剪拼接全图的真实宽高 `(width, height)`。
    pub fn raw_dimensions(&self) -> (u32, u32) {
        let Some(c) = &self.canonical_canvas else {
            return self.base_size;
        };
        match self.axis {
            ScrollAxis::Vertical => (c.width(), c.height()),
            ScrollAxis::Horizontal => (c.height(), c.width()),
        }
    }

    /// 送入最新实时采样的选区帧并尝试无缝拼接。
    pub fn feed_frame(&mut self, frame: RgbaImage) -> StitchOutcome {
        if frame.dimensions() != self.base_size {
            return StitchOutcome::Unchanged;
        }
        let Some(prev_raw) = &self.last_frame else {
            self.canonical_canvas = Some(to_canonical(&frame, self.axis));
            self.last_frame = Some(frame);
            self.frame_count = 1;
            return StitchOutcome::Initialized;
        };

        if let Some(c) = &self.canonical_canvas {
            if c.height() >= MAX_LONG_CAPTURE_SPAN_PX {
                self.auto_scrolling = false;
                self.status_hint = "已达到长截图最大长度上限".into();
                return StitchOutcome::ReachedMaxLimit;
            }
        }

        let prev_c = to_canonical(prev_raw, self.axis);
        let curr_c = to_canonical(&frame, self.axis);

        match detect_vertical_shift(&prev_c, &curr_c) {
            ShiftDetection::Unchanged => StitchOutcome::Unchanged,
            ShiftDetection::Reverse => {
                self.status_hint = "检测到反向滚动，请沿原方向继续滚动".into();
                StitchOutcome::DirectionConflict
            }
            ShiftDetection::LostOverlap => {
                self.status_hint = "滚动过快导致画面断层，请稍微放慢滚轮速度".into();
                StitchOutcome::LostOverlap
            }
            ShiftDetection::Forward {
                shift_px,
                static_bottom_px,
            } => {
                let Some(mut canvas) = self.canonical_canvas.take() else {
                    return StitchOutcome::Unchanged;
                };
                let added = append_canonical_strip(&mut canvas, &curr_c, shift_px, static_bottom_px);
                let total_span = canvas.height();
                self.canonical_canvas = Some(canvas);
                self.last_frame = Some(frame);
                if added > 0 {
                    self.frame_count = self.frame_count.saturating_add(1);
                    self.axis_locked = true;
                    let (rw, rh) = self.raw_dimensions();
                    self.status_hint = format!(
                        "已拼接 {} 帧 · {} × {} px",
                        self.frame_count, rw, rh
                    );
                    StitchOutcome::Appended {
                        added_px: added,
                        total_span_px: total_span,
                    }
                } else {
                    StitchOutcome::Unchanged
                }
            }
        }
    }

    /// 按步进比例（单帧尺寸的 25% 或指定像素）丢弃上/下/左/右侧边缘内容（例如切掉固定顶栏/底栏）。
    pub fn trim_side(&mut self, top: u32, bottom: u32, left: u32, right: u32) {
        let (rw, rh) = self.raw_dimensions();
        let min_keep = 32u32;
        let next_top = self.crop.top.saturating_add(top);
        let next_bottom = self.crop.bottom.saturating_add(bottom);
        let next_left = self.crop.left.saturating_add(left);
        let next_right = self.crop.right.saturating_add(right);

        if next_top + next_bottom + min_keep <= rh {
            self.crop.top = next_top;
            self.crop.bottom = next_bottom;
        }
        if next_left + next_right + min_keep <= rw {
            self.crop.left = next_left;
            self.crop.right = next_right;
        }
    }

    /// 导出应用四向裁剪后的最终长截图高清 `RgbaImage`。
    pub fn export_cropped_rgba(&self) -> Option<RgbaImage> {
        let canonical = self.canonical_canvas.as_ref()?;
        let full = from_canonical(canonical, self.axis);
        let (fw, fh) = full.dimensions();
        let x0 = self.crop.left.min(fw.saturating_sub(2));
        let y0 = self.crop.top.min(fh.saturating_sub(2));
        let x1 = fw.saturating_sub(self.crop.right).max(x0 + 2).min(fw);
        let y1 = fh.saturating_sub(self.crop.bottom).max(y0 + 2).min(fh);
        let cw = x1 - x0;
        let ch = y1 - y0;
        if cw == fw && ch == fh {
            return Some(full);
        }
        let mut out = RgbaImage::new(cw, ch);
        for y in 0..ch {
            for x in 0..cw {
                out.put_pixel(x, y, *full.get_pixel(x0 + x, y0 + y));
            }
        }
        Some(out)
    }
}

fn to_canonical(img: &RgbaImage, axis: ScrollAxis) -> RgbaImage {
    match axis {
        ScrollAxis::Vertical => img.clone(),
        ScrollAxis::Horizontal => transpose_rgba(img),
    }
}

fn from_canonical(img: &RgbaImage, axis: ScrollAxis) -> RgbaImage {
    match axis {
        ScrollAxis::Vertical => img.clone(),
        ScrollAxis::Horizontal => transpose_rgba(img),
    }
}

fn transpose_rgba(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(h, w);
    for y in 0..h {
        for x in 0..w {
            out.put_pixel(y, x, *img.get_pixel(x, y));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShiftDetection {
    Unchanged,
    Forward {
        shift_px: u32,
        static_bottom_px: u32,
    },
    Reverse,
    LostOverlap,
}

const THUMB_COLS: usize = 16;

#[derive(Clone, Copy, Default)]
struct RowFeature {
    luma: f32,
    edge: f32,
    thumb: [f32; THUMB_COLS],
}

fn extract_row_features(img: &RgbaImage, x0: u32, x1: u32) -> Vec<RowFeature> {
    let h = img.height() as usize;
    let span_x = (x1 - x0).max(1);
    let mut rows = vec![RowFeature::default(); h];

    for (y, feat) in rows.iter_mut().enumerate() {
        let yu = y as u32;
        let y_next = (yu + 1).min(img.height().saturating_sub(1));
        let mut luma_sum = 0.0f32;
        let mut edge_sum = 0.0f32;
        let mut col_acc = [0.0f32; THUMB_COLS];
        let mut col_cnt = [0u32; THUMB_COLS];
        let mut cnt = 0u32;

        // 水平方向最多按步长 2 采样，大宽屏下速度翻倍且特征无损
        let step_x = if span_x > 480 { 2 } else { 1 };
        let mut x = x0;
        while x < x1 {
            let p = img.get_pixel(x, yu).0;
            let lum = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            let pr = img.get_pixel((x + 1).min(x1 - 1), yu).0;
            let pb = img.get_pixel(x, y_next).0;
            let gx = (p[0] as i32 - pr[0] as i32).abs()
                + (p[1] as i32 - pr[1] as i32).abs()
                + (p[2] as i32 - pr[2] as i32).abs();
            let gy = (p[0] as i32 - pb[0] as i32).abs()
                + (p[1] as i32 - pb[1] as i32).abs()
                + (p[2] as i32 - pb[2] as i32).abs();

            luma_sum += lum;
            edge_sum += (gx + gy) as f32 / 3.0;
            let bucket = (((x - x0) as usize) * THUMB_COLS / (span_x as usize)).min(THUMB_COLS - 1);
            col_acc[bucket] += lum;
            col_cnt[bucket] += 1;
            cnt += 1;
            x += step_x;
        }

        let inv = 1.0 / (cnt.max(1) as f32);
        feat.luma = luma_sum * inv;
        feat.edge = edge_sum * inv;
        for b in 0..THUMB_COLS {
            feat.thumb[b] = if col_cnt[b] > 0 {
                col_acc[b] / col_cnt[b] as f32
            } else {
                feat.luma
            };
        }
    }
    rows
}

fn row_diff(a: &RowFeature, b: &RowFeature) -> f32 {
    let mut thumb_sad = 0.0f32;
    for i in 0..THUMB_COLS {
        thumb_sad += (a.thumb[i] - b.thumb[i]).abs();
    }
    thumb_sad /= THUMB_COLS as f32;
    let luma_sad = (a.luma - b.luma).abs();
    let edge_sad = (a.edge - b.edge).abs();
    // 综合打分：16 列空间缩略分布权重最高，边缘梯度解决纯白底文字行歧义
    thumb_sad * 0.52 + edge_sad * 0.34 + luma_sad * 0.14
}

fn detect_vertical_shift(prev: &RgbaImage, curr: &RgbaImage) -> ShiftDetection {
    let (w, h) = prev.dimensions();
    if w < 16 || h < 48 || curr.dimensions() != (w, h) {
        return ShiftDetection::Unchanged;
    }

    // 排除左右两侧各 8% 边缘（规避滚动条滑块移动及窗口边框阴影）
    let margin_x = (w / 12).min(w / 4);
    let x0 = margin_x;
    let x1 = (w - margin_x).max(x0 + 4);

    let feat_prev = extract_row_features(prev, x0, x1);
    let feat_curr = extract_row_features(curr, x0, x1);

    // 1. 统计完全未变化的行，自动识别吸顶 Header 与吸底 Footer
    let max_sticky = (h as usize / 3).min(240);
    let mut static_top = 0usize;
    while static_top < max_sticky
        && pixel_row_sad(prev, curr, static_top as u32, x0, x1) < 3.2
    {
        static_top += 1;
    }
    let mut static_bottom = 0usize;
    while static_bottom < max_sticky
        && pixel_row_sad(
            prev,
            curr,
            h - 1 - static_bottom as u32,
            x0,
            x1,
        ) < 3.2
    {
        static_bottom += 1;
    }

    let roi_top = static_top;
    let roi_bottom = (h as usize).saturating_sub(static_bottom);
    if roi_bottom <= roi_top + 32 {
        return ShiftDetection::Unchanged;
    }
    let roi_h = roi_bottom - roi_top;

    // 若有效内容区自身零位移误差极小，说明画面未滚动
    let mut zero_shift_diff = 0.0f32;
    let mut changed_rows = 0usize;
    for y in roi_top..roi_bottom {
        let d = pixel_row_sad(prev, curr, y as u32, x0, x1);
        zero_shift_diff += d;
        if d > 4.0 {
            changed_rows += 1;
        }
    }
    zero_shift_diff /= roi_h as f32;
    if zero_shift_diff < 1.8 || changed_rows * 40 < roi_h {
        return ShiftDetection::Unchanged;
    }

    // 2. 在正向位移 d in [4 .. max_d] 中搜索最佳重叠（prev[y + d] == curr[y]）
    let min_overlap = (roi_h / 5).max(24);
    let max_d = roi_h.saturating_sub(min_overlap);
    if max_d < 4 {
        return ShiftDetection::Unchanged;
    }

    let mut candidates: Vec<(usize, f32)> = Vec::with_capacity(max_d);
    for d in 4..=max_d {
        let overlap = roi_h - d;
        let mut acc = 0.0f32;
        for i in 0..overlap {
            acc += row_diff(&feat_prev[roi_top + i + d], &feat_curr[roi_top + i]);
        }
        // 轻微奖励更大重叠率，防止周期性重复网格误跳倍频周期
        let score = (acc / overlap as f32) * (1.0 + 0.08 * (d as f32 / roi_h as f32));
        candidates.push((d, score));
    }
    candidates.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut best_forward: Option<(usize, f32)> = None;
    for &(d, _) in candidates.iter().take(8) {
        let seam = verify_full_pixel_overlap(prev, curr, roi_top, roi_bottom, d, x0, x1);
        if best_forward.is_none_or(|(_, prev_s)| seam < prev_s) {
            best_forward = Some((d, seam));
        }
    }

    if let Some((best_d, best_seam)) = best_forward {
        if best_seam < 20.0 && best_seam < zero_shift_diff * 0.72 {
            return ShiftDetection::Forward {
                shift_px: best_d as u32,
                static_bottom_px: static_bottom as u32,
            };
        }
    }

    // 3. 检查是否属于用户反向往回滚（prev[y] == curr[y + d]）
    let mut best_rev = f32::MAX;
    let rev_max = (roi_h / 2).min(max_d);
    for d in (6..=rev_max).step_by(2) {
        let overlap = roi_h - d;
        let mut acc = 0.0f32;
        for i in 0..overlap {
            acc += row_diff(&feat_prev[roi_top + i], &feat_curr[roi_top + i + d]);
        }
        let score = acc / overlap as f32;
        if score < best_rev {
            best_rev = score;
        }
    }
    if best_rev < 7.5 {
        return ShiftDetection::Reverse;
    }

    ShiftDetection::LostOverlap
}

fn pixel_row_sad(a: &RgbaImage, b: &RgbaImage, y: u32, x0: u32, x1: u32) -> f32 {
    pixel_shifted_row_sad(a, y, b, y, x0, x1)
}

fn pixel_shifted_row_sad(
    a: &RgbaImage,
    ya: u32,
    b: &RgbaImage,
    yb: u32,
    x0: u32,
    x1: u32,
) -> f32 {
    let step = ((x1 - x0) / 96).max(1);
    let mut sum = 0u64;
    let mut cnt = 0u64;
    let mut x = x0;
    while x < x1 {
        let pa = a.get_pixel(x, ya).0;
        let pb = b.get_pixel(x, yb).0;
        sum += (pa[0] as i32 - pb[0] as i32).unsigned_abs() as u64
            + (pa[1] as i32 - pb[1] as i32).unsigned_abs() as u64
            + (pa[2] as i32 - pb[2] as i32).unsigned_abs() as u64;
        cnt += 3;
        x += step;
    }
    if cnt == 0 {
        0.0
    } else {
        sum as f32 / cnt as f32
    }
}

fn verify_full_pixel_overlap(
    prev: &RgbaImage,
    curr: &RgbaImage,
    roi_top: usize,
    roi_bottom: usize,
    d: usize,
    x0: u32,
    x1: u32,
) -> f32 {
    let overlap = (roi_bottom - roi_top).saturating_sub(d);
    if overlap == 0 {
        return f32::MAX;
    }
    let step_y = (overlap / 28).max(1);
    let mut sum = 0.0f32;
    let mut cnt = 0u32;
    let mut i = 0usize;
    while i < overlap {
        let yp = (roi_top + i + d) as u32;
        let yc = (roi_top + i) as u32;
        sum += pixel_shifted_row_sad(prev, yp, curr, yc, x0, x1);
        cnt += 1;
        i += step_y;
    }
    sum / (cnt.max(1) as f32)
}

/// 将 `curr` 中新滚出的 `shift_px` 条带（连同最新底栏）羽化拼接到 `canvas` 底部。
fn append_canonical_strip(
    canvas: &mut RgbaImage,
    curr: &RgbaImage,
    shift_px: u32,
    static_bottom_px: u32,
) -> u32 {
    let w = canvas.width();
    let old_h = canvas.height();
    let curr_h = curr.height();
    if w != curr.width() || shift_px == 0 || old_h < static_bottom_px + 4 {
        return 0;
    }

    let allowed_add = MAX_LONG_CAPTURE_SPAN_PX.saturating_sub(old_h);
    let eff_shift = shift_px.min(allowed_add);
    if eff_shift == 0 {
        return 0;
    }

    let new_h = old_h + eff_shift;
    let mut next = RgbaImage::new(w, new_h);

    // 保留旧画布除吸底固定栏外的全部已拼接正文
    let seam_y_canvas = old_h.saturating_sub(static_bottom_px);
    let seam_y_curr = curr_h.saturating_sub(static_bottom_px + eff_shift);
    let feather = 4u32.min(seam_y_canvas).min(seam_y_curr);

    for y in 0..seam_y_canvas.saturating_sub(feather) {
        for x in 0..w {
            next.put_pixel(x, y, *canvas.get_pixel(x, y));
        }
    }

    // 4px 线性羽化过渡消除字体亚像素/滚动微抖动接缝线
    for f in 0..feather {
        let cy = seam_y_canvas - feather + f;
        let sy = seam_y_curr - feather + f;
        let alpha = ((f + 1) * 255) / (feather + 1);
        let inv = 255 - alpha;
        for x in 0..w {
            let a = canvas.get_pixel(x, cy).0;
            let b = curr.get_pixel(x, sy).0;
            next.put_pixel(
                x,
                cy,
                Rgba([
                    ((u32::from(a[0]) * inv + u32::from(b[0]) * alpha) / 255) as u8,
                    ((u32::from(a[1]) * inv + u32::from(b[1]) * alpha) / 255) as u8,
                    ((u32::from(a[2]) * inv + u32::from(b[2]) * alpha) / 255) as u8,
                    255,
                ]),
            );
        }
    }

    // 写入新增正文与最新一帧底部区
    for y in seam_y_canvas..new_h {
        let sy = (seam_y_curr + (y - seam_y_canvas)).min(curr_h - 1);
        for x in 0..w {
            next.put_pixel(x, y, *curr.get_pixel(x, sy));
        }
    }

    *canvas = next;
    eff_shift
}

/// 向选区中心对应的底层可滚动窗口发送平滑滚轮脉冲（供「自动滚动」定时器调用）。
#[cfg(windows)]
pub fn inject_auto_scroll_wheel(target_screen_pt: (i32, i32), axis: ScrollAxis) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

    unsafe {
        let _ = SetCursorPos(target_screen_pt.0, target_screen_pt.1);
        let (flags, delta) = match axis {
            // 负值代表滚轮向下滚动，每次约 1.5 格，保证帧间具有充足 55%~75% 重叠区
            ScrollAxis::Vertical => (MOUSEEVENTF_WHEEL, (-180i32) as u32),
            ScrollAxis::Horizontal => (MOUSEEVENTF_HWHEEL, 180u32),
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: delta,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(not(windows))]
pub fn inject_auto_scroll_wheel(_target_screen_pt: (i32, i32), _axis: ScrollAxis) {}
