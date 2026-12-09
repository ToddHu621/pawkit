//! 截图全屏遮罩 UI 渲染层：18 项矢量工具栏图标、二级属性条、11×11 像素放大镜准星、
//! OCR 识字卡片、翻译状态栏与长截图实时预览面板绘制（直接渲染至顶层 32-bit BGRA 双缓冲 DIB）。

use super::annotations::{
    MosaicBrushMode, MosaicEffect, ResizeHandle, StickerPreset, StrokeSize, ToolKind,
    PALETTE_COLORS,
};
use super::canvas::{
    draw_text_on_rgba, draw_text_styled_on_rgba, measure_text_px, measure_text_styled_px, TextFace,
};
use super::capture::PixelRect;
use super::long_capture::LongCaptureSession;
use super::toolbar_icons::{
    paint_share_menu_row_icon, paint_sticker_preset_mini_icon, paint_toolbar_vector_icon,
    rounded_rect_path,
};
use super::translate::TranslateTargetLang;
use image::RgbaImage;
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, PixmapMut, Stroke, Transform};

/// 截图全屏遮罩窗口的语境感知光标形态（跨平台纯逻辑枚举，供 Win32 `WM_SETCURSOR` 与单测共用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayCursorKind {
    Arrow,
    Hand,
    Cross,
    IBeam,
    SizeAll,
    SizeNwse,
    SizeNesw,
    SizeNs,
    SizeWe,
}

impl OverlayCursorKind {
    pub const fn for_resize_handle(handle: ResizeHandle) -> Self {
        match handle {
            ResizeHandle::TopLeft | ResizeHandle::BottomRight => Self::SizeNwse,
            ResizeHandle::TopRight | ResizeHandle::BottomLeft => Self::SizeNesw,
            ResizeHandle::Top | ResizeHandle::Bottom => Self::SizeNs,
            ResizeHandle::Left | ResizeHandle::Right => Self::SizeWe,
        }
    }
}

/// 根据「选区已确立且未命中任何悬浮工具栏/弹层」时的上下文计算精确鼠标光标：
/// - 标注工具仅在选区内部呈现十字准星（文字工具为 `I` 型输入光标），移出选区外侧立即恢复普通箭头；
/// - 选区 8 控制点与四边呈现精确方向缩放箭头；
/// - 选择模式下仅在可拖拽选区（无标注）或悬停已画标注时显示四向移动光标。
pub fn resolve_selection_canvas_cursor(
    sel: PixelRect,
    pt: (i32, i32),
    active_tool: ToolKind,
    grab_radius: i32,
    can_move_selection: bool,
    hovering_annotation: bool,
) -> OverlayCursorKind {
    let hit = super::annotations::hit_test_selection(sel, pt, grab_radius);
    if active_tool != ToolKind::Select {
        if sel.contains(pt) {
            return match active_tool {
                ToolKind::Text => OverlayCursorKind::IBeam,
                _ => OverlayCursorKind::Cross,
            };
        }
        return match hit {
            super::annotations::SelectionHit::Handle(h) => {
                OverlayCursorKind::for_resize_handle(h)
            }
            _ => OverlayCursorKind::Arrow,
        };
    }

    match hit {
        super::annotations::SelectionHit::Handle(h) => OverlayCursorKind::for_resize_handle(h),
        super::annotations::SelectionHit::Inside => {
            if hovering_annotation || can_move_selection {
                OverlayCursorKind::SizeAll
            } else {
                OverlayCursorKind::Arrow
            }
        }
        super::annotations::SelectionHit::Outside => OverlayCursorKind::Arrow,
    }
}

/// 主悬浮工具栏动作枚举（共 18 项：指针 + 7 标注 | 翻译 + OCR + 长截图 | 撤销 + 重做 + 保存 + 贴图 + 分享 + 取消 + 完成）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    Tool(ToolKind),
    Translate,
    Ocr,
    LongCapture,
    Undo,
    Redo,
    Save,
    Pin,
    ShareMenu,
    Cancel,
    Confirm,
}

impl ToolbarAction {
    pub const ALL: [Self; 18] = [
        Self::Tool(ToolKind::Select),
        Self::Tool(ToolKind::Rect),
        Self::Tool(ToolKind::Ellipse),
        Self::Tool(ToolKind::Sticker),
        Self::Tool(ToolKind::Arrow),
        Self::Tool(ToolKind::Brush),
        Self::Tool(ToolKind::Mosaic),
        Self::Tool(ToolKind::Text),
        Self::Translate,
        Self::Ocr,
        Self::LongCapture,
        Self::Undo,
        Self::Redo,
        Self::Save,
        Self::Pin,
        Self::ShareMenu,
        Self::Cancel,
        Self::Confirm,
    ];

    pub const fn tooltip(self) -> &'static str {
        match self {
            Self::Tool(ToolKind::Select) => "选择 / 微调标注 (V)",
            Self::Tool(ToolKind::Rect) => "矩形框 (R)",
            Self::Tool(ToolKind::Ellipse) => "椭圆框 (O)",
            Self::Tool(ToolKind::Sticker) => "步骤序号与贴纸 (N)",
            Self::Tool(ToolKind::Arrow) => "箭头 (A)",
            Self::Tool(ToolKind::Brush) => "画笔 / 荧光笔 (B)",
            Self::Tool(ToolKind::Mosaic) => "马赛克 / 模糊 (M)",
            Self::Tool(ToolKind::Text) => "文字批注 (T)",
            Self::Translate => "屏幕原位翻译",
            Self::Ocr => "提取文字 (离线 OCR)",
            Self::LongCapture => "滚动长截图",
            Self::Undo => "撤销 (Ctrl+Z)",
            Self::Redo => "重做 (Ctrl+Y)",
            Self::Save => "保存到本地 (Ctrl+S)",
            Self::Pin => "钉在桌面贴图 (P)",
            Self::ShareMenu => "系统分享 / 放入毛线球",
            Self::Cancel => "取消 (Esc)",
            Self::Confirm => "完成并复制 (Enter)",
        }
    }
}

/// 二级属性条点击命中项。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubbarHit {
    Size(StrokeSize),
    Color(usize),
    ToggleRectFill,
    ToggleHighlighter,
    ToggleMosaicEffect,
    ToggleMosaicMode,
    SelectSticker(StickerPreset),
}

/// 长截图专属控制栏动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LongBarAction {
    ToggleAxis,
    ToggleAutoScroll,
    TrimTop,
    TrimBottom,
    TrimLeft,
    TrimRight,
    ResetCrop,
    Save,
    Pin,
    Cancel,
    Confirm,
}

impl LongBarAction {
    pub const ALL: [Self; 11] = [
        Self::ToggleAxis,
        Self::ToggleAutoScroll,
        Self::TrimTop,
        Self::TrimBottom,
        Self::TrimLeft,
        Self::TrimRight,
        Self::ResetCrop,
        Self::Save,
        Self::Pin,
        Self::Cancel,
        Self::Confirm,
    ];

    pub fn label(self, session: &LongCaptureSession) -> String {
        match self {
            Self::ToggleAxis => {
                if session.is_axis_locked() {
                    format!("{}·已锁", session.axis().label())
                } else {
                    format!("方向:{}", session.axis().label())
                }
            }
            Self::ToggleAutoScroll => {
                if session.auto_scrolling {
                    "暂停滚动".into()
                } else {
                    "自动滚动".into()
                }
            }
            Self::TrimTop => "裁上".into(),
            Self::TrimBottom => "裁下".into(),
            Self::TrimLeft => "裁左".into(),
            Self::TrimRight => "裁右".into(),
            Self::ResetCrop => "重置".into(),
            Self::Save => "保存".into(),
            Self::Pin => "贴图".into(),
            Self::Cancel => "取消".into(),
            Self::Confirm => "完成复制".into(),
        }
    }
}

/// 主工具栏尺寸与按钮点击几何计算。
pub struct ToolbarMetrics {
    pub grip_w: i32,
    pub btn_w: i32,
    pub btn_h: i32,
    pub pad_x: i32,
    pub pad_y: i32,
    pub sep_w: i32,
}

impl ToolbarMetrics {
    pub fn for_dpi(dpi_scale: f32) -> Self {
        let s = dpi_scale.clamp(1.0, 3.0);
        Self {
            grip_w: (17.0 * s).round() as i32,
            btn_w: (34.0 * s).round() as i32,
            btn_h: (30.0 * s).round() as i32,
            pad_x: (8.0 * s).round() as i32,
            pad_y: (5.0 * s).round() as i32,
            sep_w: (13.0 * s).round() as i32,
        }
    }

    pub fn total_size(&self) -> (i32, i32) {
        let w = self.pad_x * 2 + self.grip_w + self.btn_w * 18 + self.sep_w * 2;
        let h = self.pad_y * 2 + self.btn_h;
        (w, h)
    }

    pub fn grip_rect(&self, bar: PixelRect) -> PixelRect {
        PixelRect::new(
            bar.left + self.pad_x / 2,
            bar.top,
            bar.left + self.pad_x + self.grip_w,
            bar.bottom,
        )
    }

    pub fn button_rect(&self, bar: PixelRect, idx: usize) -> PixelRect {
        let mut x = bar.left + self.pad_x + self.grip_w + (idx as i32) * self.btn_w;
        if idx >= 8 {
            x += self.sep_w;
        }
        if idx >= 11 {
            x += self.sep_w;
        }
        let y = bar.top + self.pad_y;
        PixelRect::new(x, y, x + self.btn_w, y + self.btn_h)
    }

    pub fn hit_test(&self, bar: PixelRect, pt: (i32, i32)) -> Option<Result<ToolbarAction, ()>> {
        if !bar.contains(pt) {
            return None;
        }
        if self.grip_rect(bar).contains(pt) {
            return Some(Err(())); // 命中左侧拖拽手柄
        }
        for (idx, act) in ToolbarAction::ALL.into_iter().enumerate() {
            if self.button_rect(bar, idx).contains(pt) {
                return Some(Ok(act));
            }
        }
        None
    }
}

/// 在 BGRA 双缓冲底片上绘制局部小矩形卡片（自动转 RGBA 渲染完矢量与文字后写回 BGRA，极低内存开销）。
pub fn paint_rgba_patch_into_bgra(
    bgra_buf: &mut [u8],
    buf_w: i32,
    buf_h: i32,
    virtual_origin: (i32, i32),
    target_rect: PixelRect,
    paint_fn: impl FnOnce(&mut RgbaImage),
) {
    let bounds = PixelRect::new(
        virtual_origin.0,
        virtual_origin.1,
        virtual_origin.0 + buf_w,
        virtual_origin.1 + buf_h,
    );
    let Some(clipped) = target_rect.intersect(bounds) else {
        return;
    };
    let pw = clipped.width() as u32;
    let ph = clipped.height() as u32;
    if pw == 0 || ph == 0 {
        return;
    }
    let x0 = (clipped.left - virtual_origin.0) as usize;
    let y0 = (clipped.top - virtual_origin.1) as usize;

    let mut patch = RgbaImage::new(pw, ph);
    for r in 0..(ph as usize) {
        let src_row = (y0 + r) * (buf_w as usize) * 4;
        for c in 0..(pw as usize) {
            let idx = src_row + (x0 + c) * 4;
            patch.put_pixel(
                c as u32,
                r as u32,
                image::Rgba([bgra_buf[idx + 2], bgra_buf[idx + 1], bgra_buf[idx], 255]),
            );
        }
    }

    paint_fn(&mut patch);

    for r in 0..(ph as usize) {
        let dst_row = (y0 + r) * (buf_w as usize) * 4;
        for c in 0..(pw as usize) {
            let p = patch.get_pixel(c as u32, r as u32).0;
            let idx = dst_row + (x0 + c) * 4;
            bgra_buf[idx] = p[2];
            bgra_buf[idx + 1] = p[1];
            bgra_buf[idx + 2] = p[0];
            bgra_buf[idx + 3] = 255;
        }
    }
}

/// 绘制翠绿选区边框、8 个控制点及左上角 `W × H` 物理像素尺寸胶囊。
pub fn draw_selection_frame_bgra(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    sel: PixelRect,
    is_auto_snap: bool,
    dpi_scale: f32,
) {
    if sel.is_empty() {
        return;
    }
    let color_bgr = [0x5Eu8, 0xC5, 0x22]; // #22C55E 翠绿
    let thickness = ((2.0 * dpi_scale).round() as i32).max(2);
    draw_hollow_rect_bgra(bgra, vw, vh, v_origin, sel, thickness, color_bgr);

    if !is_auto_snap {
        let half = ((3.5 * dpi_scale).round() as i32).max(3);
        for handle in ResizeHandle::ALL {
            let (hx, hy) = handle.anchor_point(sel);
            let h_rect = PixelRect::new(hx - half, hy - half, hx + half + 1, hy + half + 1);
            fill_rect_bgra(bgra, vw, vh, v_origin, h_rect, [0xFF, 0xFF, 0xFF, 255]);
            draw_hollow_rect_bgra(bgra, vw, vh, v_origin, h_rect.expand_px(1), 1, color_bgr);
        }
    }

    // 左上角尺寸胶囊（Segoe UI SemiBold 光学居中）
    let label = format!("{} × {}", sel.width(), sel.height());
    let font_px = (12.5 * dpi_scale).max(12.0);
    let (tw, th) = measure_text_styled_px(&label, font_px, true, TextFace::UiNum);
    let pw = tw as i32 + (16.0 * dpi_scale).round() as i32;
    let ph = th as i32 + (7.0 * dpi_scale).round() as i32;
    let bx = sel.left;
    let by = if sel.top - ph - 6 >= v_origin.1 {
        sel.top - ph - 4
    } else {
        sel.top + 4
    };
    let badge_rc = PixelRect::new(bx, by, bx + pw, by + ph);
    paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, badge_rc, |patch| {
        fill_rounded_card(patch, 6.0 * dpi_scale, [19, 25, 34, 232], [34, 197, 94, 178]);
        let tx = ((pw - tw as i32) as f32 * 0.5).round() as i32;
        let ty = ((ph - th as i32) as f32 * 0.5).round() as i32;
        draw_text_styled_on_rgba(
            patch,
            &label,
            tx,
            ty,
            font_px,
            [248, 250, 252, 255],
            true,
            TextFace::UiNum,
            None,
            false,
        );
    });
}

trait ExpandRect {
    fn expand_px(self, d: i32) -> Self;
}
impl ExpandRect for PixelRect {
    fn expand_px(self, d: i32) -> Self {
        PixelRect::new(self.left - d, self.top - d, self.right + d, self.bottom + d)
    }
}

/// 绘制光标旁跟随的 `11×11` 像素网格放大镜准星与实时坐标/色值卡。
#[allow(clippy::too_many_arguments)]
pub fn draw_magnifier_hud_bgra(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    frame_rgba: &RgbaImage,
    cursor: (i32, i32),
    show_rgb_decimal: bool,
    color_picker_only: bool,
    dpi_scale: f32,
) {
    let s = dpi_scale.clamp(1.0, 2.5);
    let cell = (10.0 * s).round() as i32;
    let grid_n = 11i32;
    let grid_px = cell * grid_n;
    let info_h = (52.0 * s).round() as i32;
    let pad_l = (10.0 * s).round() as i32;
    let sw_sz = (13.0 * s).round() as i32;

    let fx = cursor.0 - v_origin.0;
    let fy = cursor.1 - v_origin.1;
    let center_rgba = if fx >= 0
        && fy >= 0
        && (fx as u32) < frame_rgba.width()
        && (fy as u32) < frame_rgba.height()
    {
        frame_rgba.get_pixel(fx as u32, fy as u32).0
    } else {
        [0, 0, 0, 255]
    };

    let color_str = if show_rgb_decimal {
        format!("rgb({}, {}, {})", center_rgba[0], center_rgba[1], center_rgba[2])
    } else {
        format!(
            "#{:02X}{:02X}{:02X}",
            center_rgba[0], center_rgba[1], center_rgba[2]
        )
    };
    let hint = if color_picker_only {
        format!("({}, {})  左键/C 复制", cursor.0, cursor.1)
    } else {
        format!("({}, {})  C 取色 · Shift 切换", cursor.0, cursor.1)
    };
    let color_font_px = 12.0 * s;
    let hint_font_px = 10.5 * s;
    let (cw_txt, ch_txt) = measure_text_styled_px(&color_str, color_font_px, true, TextFace::UiMono);
    let (hw_txt, _) = measure_text_px(&hint, hint_font_px, false);
    let text_need_w = (sw_sz + (7.0 * s) as i32 + cw_txt as i32)
        .max(hw_txt as i32)
        + pad_l * 2;
    let card_w = (grid_px + (16.0 * s) as i32)
        .max((166.0 * s) as i32)
        .max(text_need_w);
    let card_h = grid_px + info_h + (16.0 * s) as i32;

    let offset = (20.0 * s) as i32;
    let mut cx = cursor.0 + offset;
    let mut cy = cursor.1 + offset;
    if cx + card_w > v_origin.0 + vw - 6 {
        cx = cursor.0 - offset - card_w;
    }
    if cy + card_h > v_origin.1 + vh - 6 {
        cy = cursor.1 - offset - card_h;
    }
    let card_rc = PixelRect::new(cx, cy, cx + card_w, cy + card_h);

    paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, card_rc, |patch| {
        fill_rounded_card(patch, 10.0 * s, [19, 25, 34, 242], [255, 255, 255, 52]);
        let gx0 = ((card_w - grid_px) / 2) as u32;
        let gy0 = (8.0 * s) as u32;

        // 11×11 物理像素采样网格
        for gy in 0..grid_n {
            for gx in 0..grid_n {
                let sx = fx + (gx - grid_n / 2);
                let sy = fy + (gy - grid_n / 2);
                let col = if sx >= 0
                    && sy >= 0
                    && (sx as u32) < frame_rgba.width()
                    && (sy as u32) < frame_rgba.height()
                {
                    frame_rgba.get_pixel(sx as u32, sy as u32).0
                } else {
                    [18, 22, 28, 255]
                };
                for py in 0..(cell as u32) {
                    for px in 0..(cell as u32) {
                        let is_grid_line = px == 0 || py == 0;
                        let draw_c = if is_grid_line {
                            [
                                (u16::from(col[0]) * 3 / 4) as u8,
                                (u16::from(col[1]) * 3 / 4) as u8,
                                (u16::from(col[2]) * 3 / 4) as u8,
                                255,
                            ]
                        } else {
                            [col[0], col[1], col[2], 255]
                        };
                        let dx = gx0 + (gx as u32) * (cell as u32) + px;
                        let dy = gy0 + (gy as u32) * (cell as u32) + py;
                        if dx < patch.width() && dy < patch.height() {
                            patch.put_pixel(dx, dy, image::Rgba(draw_c));
                        }
                    }
                }
            }
        }

        // 中心准星高亮格
        let mid_x = gx0 + (grid_n as u32 / 2) * (cell as u32);
        let mid_y = gy0 + (grid_n as u32 / 2) * (cell as u32);
        for i in 0..=(cell as u32) {
            for (px, py) in [
                (mid_x + i, mid_y),
                (mid_x + i, mid_y + cell as u32),
                (mid_x, mid_y + i),
                (mid_x + cell as u32, mid_y + i),
            ] {
                if px < patch.width() && py < patch.height() {
                    patch.put_pixel(px, py, image::Rgba([0x22, 0xC5, 0x5E, 255]));
                }
            }
        }

        let info_y = (gy0 as i32) + grid_px + (8.0 * s) as i32;
        let row1_h = (sw_sz).max(ch_txt as i32);
        let sw_top = info_y + (row1_h - sw_sz) / 2;
        draw_card_rect_in_patch(
            patch,
            (
                pad_l as f32,
                sw_top as f32,
                (pad_l + sw_sz) as f32,
                (sw_top + sw_sz) as f32,
            ),
            3.0 * s,
            [center_rgba[0], center_rgba[1], center_rgba[2], 255],
            Some([255, 255, 255, 130]),
        );

        let color_ty = info_y + (row1_h - ch_txt as i32) / 2;
        draw_text_styled_on_rgba(
            patch,
            &color_str,
            pad_l + sw_sz + (7.0 * s) as i32,
            color_ty,
            color_font_px,
            [248, 250, 252, 255],
            true,
            TextFace::UiMono,
            None,
            false,
        );
        draw_text_on_rgba(
            patch,
            &hint,
            pad_l,
            info_y + row1_h + (5.0 * s) as i32,
            hint_font_px,
            [184, 195, 212, 255],
            false,
            None,
            false,
        );
    });
}

/// 主悬浮工具栏与二级属性条渲染参数。
pub struct ToolbarDrawState {
    pub active_tool: ToolKind,
    pub hovered_action: Option<ToolbarAction>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub translate_active: bool,
    pub ocr_active: bool,
    pub stroke_size: StrokeSize,
    pub color_idx: usize,
    pub rect_filled: bool,
    pub brush_highlighter: bool,
    pub mosaic_effect: MosaicEffect,
    pub mosaic_mode: MosaicBrushMode,
    pub sticker_preset: StickerPreset,
}

/// 绘制主悬浮工具栏（含左侧拖拽握把、三段分割线、18 枚精细矢量图标及悬停提示气泡）。
#[allow(clippy::too_many_arguments)]
pub fn draw_main_toolbar_bgra(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    bar: PixelRect,
    metrics: &ToolbarMetrics,
    st: &ToolbarDrawState,
    dpi_scale: f32,
) {
    let s = dpi_scale.clamp(1.0, 3.0);
    let shadow_rc = bar.expand_px((5.0 * s).ceil() as i32);
    paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, shadow_rc, |patch| {
        let ox = (bar.left - shadow_rc.left) as f32;
        let oy = (bar.top - shadow_rc.top) as f32;
        let bw = bar.width() as f32;
        let bh = bar.height() as f32;
        let card_r = 9.0 * s;

        // 三层柔化悬浮弥散投影（消除原本单层硬边黑块感）
        for (spread, dy, alpha) in [
            (2.8 * s, 2.2 * s, 10u8),
            (1.5 * s, 1.4 * s, 17u8),
            (0.5 * s, 0.8 * s, 24u8),
        ] {
            draw_card_rect_in_patch(
                patch,
                (ox - spread, oy - spread * 0.4 + dy, ox + bw + spread, oy + bh + spread + dy),
                card_r + spread * 0.6,
                [15, 23, 42, alpha],
                None,
            );
        }
        draw_card_rect_in_patch(
            patch,
            (ox, oy, ox + bw, oy + bh),
            card_r,
            [255, 255, 255, 253],
            Some([224, 230, 239, 255]),
        );

        // 左侧 2×3 精制圆点拖动握把
        let gx = ox + metrics.pad_x as f32 * 0.65 + (metrics.grip_w as f32) * 0.42;
        let gy_mid = oy + bh * 0.5;
        let (pw, ph) = patch.dimensions();
        if let Some(mut pm) = PixmapMut::from_bytes(patch.as_mut(), pw, ph) {
            let dp = rgba_paint(168, 178, 193, 255);
            for dx in [-2.15 * s, 2.15 * s] {
                for dy in [-4.8 * s, 0.0, 4.8 * s] {
                    let r = (1.12 * s).max(1.0);
                    if let Some(oval) = tiny_skia::Rect::from_ltrb(
                        gx + dx - r,
                        gy_mid + dy - r,
                        gx + dx + r,
                        gy_mid + dy + r,
                    ) {
                        let mut pb = PathBuilder::new();
                        pb.push_oval(oval);
                        if let Some(p) = pb.finish() {
                            pm.fill_path(&p, &dp, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
            }

            // 两道分组竖向细分割线（第 8 项后、第 11 项后）
            let sp = rgba_paint(226, 232, 240, 255);
            let sst = Stroke {
                width: (1.0 * s).max(1.0),
                line_cap: LineCap::Round,
                ..Default::default()
            };
            for after_idx in [8usize, 11usize] {
                let prev_btn = metrics.button_rect(bar, after_idx - 1);
                let sx = ((prev_btn.right - shadow_rc.left) as f32 + (metrics.sep_w as f32) * 0.5)
                    .floor()
                    + 0.5;
                let mut pb = PathBuilder::new();
                pb.move_to(sx, oy + 8.0 * s);
                pb.line_to(sx, oy + bh - 8.0 * s);
                if let Some(p) = pb.finish() {
                    pm.stroke_path(&p, &sp, &sst, Transform::identity(), None);
                }
            }
        }

        // 绘制 18 枚按钮底色与精雕矢量图标
        for (idx, act) in ToolbarAction::ALL.into_iter().enumerate() {
            let brc = metrics.button_rect(bar, idx);
            let lx = (brc.left - shadow_rc.left) as f32;
            let ly = (brc.top - shadow_rc.top) as f32;
            let lw = brc.width() as f32;
            let lh = brc.height() as f32;

            let is_selected = match act {
                ToolbarAction::Tool(tk) => tk == st.active_tool && tk != ToolKind::Select,
                ToolbarAction::Translate => st.translate_active,
                ToolbarAction::Ocr => st.ocr_active,
                _ => false,
            };
            let is_disabled = (act == ToolbarAction::Undo && !st.can_undo)
                || (act == ToolbarAction::Redo && !st.can_redo);
            let is_hovered = !is_disabled && st.hovered_action == Some(act);

            let pill_box = (lx + 2.0 * s, ly + 1.0 * s, lx + lw - 2.0 * s, ly + lh - 1.0 * s);
            if is_selected {
                draw_card_rect_in_patch(
                    patch,
                    pill_box,
                    6.5 * s,
                    [232, 250, 239, 255],
                    Some([34, 197, 94, 156]),
                );
            } else if is_hovered {
                let hover_bg = match act {
                    ToolbarAction::Cancel => [254, 242, 242, 255],
                    ToolbarAction::Confirm => [236, 253, 245, 255],
                    _ => [241, 245, 249, 255],
                };
                draw_card_rect_in_patch(patch, pill_box, 6.5 * s, hover_bg, None);
            }

            let icon_col = if is_disabled {
                [194, 202, 214, 255]
            } else if is_selected || act == ToolbarAction::Confirm {
                [22, 163, 74, 255]
            } else if act == ToolbarAction::Cancel {
                [239, 68, 68, 255]
            } else if is_hovered {
                [15, 23, 42, 255]
            } else {
                [42, 52, 68, 255]
            };

            paint_toolbar_vector_icon(
                patch,
                act,
                (lx + lw * 0.5, ly + lh * 0.5),
                (18.5 * s).min(lh * 0.72),
                icon_col,
                s,
                is_selected,
            );
        }
    });

    // 悬停文字提示胶囊（真字重抗锯齿 + 精确水平垂直居中）
    if let Some(hov) = st.hovered_action {
        if let Some(idx) = ToolbarAction::ALL.iter().position(|&a| a == hov) {
            let brc = metrics.button_rect(bar, idx);
            let tip = hov.tooltip();
            let font_px = 12.0 * s;
            let (tw, th) = measure_text_px(tip, font_px, false);
            let pw = tw as i32 + (18.0 * s).round() as i32;
            let ph = th as i32 + (9.0 * s).round() as i32;
            let tx = (brc.left + brc.width() / 2 - pw / 2)
                .clamp(v_origin.0 + 4, v_origin.0 + vw - pw - 4);
            let ty = if bar.top - ph - 6 >= v_origin.1 {
                bar.top - ph - 6
            } else {
                bar.bottom + 6
            };
            let tip_rc = PixelRect::new(tx, ty, tx + pw, ty + ph);
            paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, tip_rc, |patch| {
                fill_rounded_card(patch, 6.0 * s, [20, 26, 36, 238], [255, 255, 255, 42]);
                let text_x = ((pw - tw as i32) as f32 * 0.5).round() as i32;
                let text_y = ((ph - th as i32) as f32 * 0.5).round() as i32;
                draw_text_on_rgba(
                    patch,
                    tip,
                    text_x,
                    text_y,
                    font_px,
                    [248, 250, 252, 255],
                    false,
                    None,
                    false,
                );
            });
        }
    }
}

/// 计算并绘制二级属性条（粗细三点 + 7 色圆盘 + 当前工具扩展开关），同时支持精确鼠标命中。
pub fn compute_subbar_size(tool: ToolKind, dpi_scale: f32) -> Option<(i32, i32)> {
    if !tool.uses_subbar() {
        return None;
    }
    let s = dpi_scale.clamp(1.0, 3.0);
    let extra_w = match tool {
        ToolKind::Rect | ToolKind::Brush => 76.0 * s,
        ToolKind::Mosaic => 124.0 * s,
        ToolKind::Sticker => 168.0 * s,
        _ => 0.0,
    };
    let w = ((246.0 * s) + extra_w).round() as i32;
    let h = (32.0 * s).round() as i32;
    Some((w, h))
}

pub fn draw_and_hit_subbar(
    mut patch: Option<&mut RgbaImage>,
    sub_rect: PixelRect,
    st: &ToolbarDrawState,
    hit_pt: Option<(i32, i32)>,
    dpi_scale: f32,
) -> Option<SubbarHit> {
    let s = dpi_scale.clamp(1.0, 3.0);
    if let Some(p) = patch.as_deref_mut() {
        fill_rounded_card(p, 7.0 * s, [255, 255, 255, 250], [224, 229, 238, 255]);
    }

    let cy = sub_rect.height() as f32 * 0.5;
    let mut cursor_x = 12.0 * s;
    let mut matched = None;

    // 1. 三档粗细圆点
    for (sz, dot_r) in [
        (StrokeSize::Small, 2.6 * s),
        (StrokeSize::Medium, 4.2 * s),
        (StrokeSize::Large, 6.0 * s),
    ] {
        let cell_w = 22.0 * s;
        let hit_rc = PixelRect::new(
            sub_rect.left + cursor_x as i32,
            sub_rect.top + 3,
            sub_rect.left + (cursor_x + cell_w) as i32,
            sub_rect.bottom - 3,
        );
        let hovered = hit_pt.is_some_and(|pt| hit_rc.contains(pt));
        if hovered {
            matched = Some(SubbarHit::Size(sz));
        }
        if let Some(p) = patch.as_deref_mut() {
            let cx = cursor_x + cell_w * 0.5;
            let active = st.stroke_size == sz;
            if active {
                draw_circle_in_patch(p, (cx, cy), dot_r + 3.2 * s, [231, 248, 238, 255], None);
            } else if hovered {
                draw_circle_in_patch(p, (cx, cy), dot_r + 3.0 * s, [241, 245, 249, 255], None);
            }
            let col = if active {
                [22, 163, 74, 255]
            } else if hovered {
                [51, 65, 85, 255]
            } else {
                [120, 130, 146, 255]
            };
            draw_circle_in_patch(p, (cx, cy), dot_r, col, None);
        }
        cursor_x += cell_w;
    }

    cursor_x += 8.0 * s;

    // 2. 7 色调色盘（马赛克工具无需选色时自动淡化但保留布局稳定）
    if st.active_tool != ToolKind::Mosaic {
        for (idx, col) in PALETTE_COLORS.iter().enumerate() {
            let cell_w = 21.0 * s;
            let hit_rc = PixelRect::new(
                sub_rect.left + cursor_x as i32,
                sub_rect.top + 3,
                sub_rect.left + (cursor_x + cell_w) as i32,
                sub_rect.bottom - 3,
            );
            let hovered = hit_pt.is_some_and(|pt| hit_rc.contains(pt));
            if hovered {
                matched = Some(SubbarHit::Color(idx));
            }
            if let Some(p) = patch.as_deref_mut() {
                let cx = cursor_x + cell_w * 0.5;
                let r = if hovered && st.color_idx != idx {
                    7.4 * s
                } else {
                    6.8 * s
                };
                let selected = st.color_idx == idx;
                if selected {
                    draw_circle_in_patch(p, (cx, cy), r + 2.4 * s, [34, 197, 94, 255], None);
                    draw_circle_in_patch(p, (cx, cy), r + 1.0 * s, [255, 255, 255, 255], None);
                }
                let rim = (*col == [0xFF, 0xFF, 0xFF, 0xFF]).then_some([203, 213, 225, 255]);
                draw_circle_in_patch(p, (cx, cy), r, *col, rim);
            }
            cursor_x += cell_w;
        }
        cursor_x += 6.0 * s;
    }

    // 3. 工具专属紧凑胶囊切换项（统一真 Regular 字重 + 光学居中 + 悬停态反馈）
    let mut add_chip = |label: &str, active: bool, hit_val: SubbarHit| {
        let font_px = 11.5 * s;
        let (tw, th) = measure_text_px(label, font_px, false);
        let cw = tw as f32 + 14.0 * s;
        let ch = 22.0 * s;
        let top_y = cy - ch * 0.5;
        let rc = PixelRect::new(
            sub_rect.left + cursor_x as i32,
            sub_rect.top + top_y as i32,
            sub_rect.left + (cursor_x + cw) as i32,
            sub_rect.top + (top_y + ch) as i32,
        );
        let hovered = hit_pt.is_some_and(|pt| rc.contains(pt));
        if hovered {
            matched = Some(hit_val);
        }
        if let Some(p) = patch.as_deref_mut() {
            let (bg, fg, rim) = if active {
                (
                    [232, 250, 239, 255],
                    [21, 128, 61, 255],
                    Some([34, 197, 94, 170]),
                )
            } else if hovered {
                ([226, 232, 240, 255], [30, 41, 59, 255], None)
            } else {
                ([241, 245, 249, 255], [71, 85, 105, 255], None)
            };
            draw_card_rect_in_patch(p, (cursor_x, top_y, cursor_x + cw, top_y + ch), 5.5 * s, bg, rim);
            draw_text_on_rgba(
                p,
                label,
                (cursor_x + (cw - tw as f32) * 0.5).round() as i32,
                (top_y + (ch - th as f32) * 0.5).round() as i32,
                font_px,
                fg,
                false,
                None,
                false,
            );
        }
        cursor_x += cw + 4.0 * s;
    };

    match st.active_tool {
        ToolKind::Rect => {
            add_chip("高亮填充", st.rect_filled, SubbarHit::ToggleRectFill);
        }
        ToolKind::Brush => {
            add_chip("荧光笔", st.brush_highlighter, SubbarHit::ToggleHighlighter);
        }
        ToolKind::Mosaic => {
            add_chip(
                if st.mosaic_effect == MosaicEffect::Blur {
                    "模糊:开"
                } else {
                    "马赛克"
                },
                st.mosaic_effect == MosaicEffect::Blur,
                SubbarHit::ToggleMosaicEffect,
            );
            add_chip(
                if st.mosaic_mode == MosaicBrushMode::RectBox {
                    "拉框"
                } else {
                    "涂抹"
                },
                st.mosaic_mode == MosaicBrushMode::RectBox,
                SubbarHit::ToggleMosaicMode,
            );
        }
        ToolKind::Sticker => {
            for preset in StickerPreset::ALL {
                let active = st.sticker_preset == preset;
                let cw = 23.0 * s;
                let ch = 22.0 * s;
                let top_y = cy - ch * 0.5;
                let rc = PixelRect::new(
                    sub_rect.left + cursor_x as i32,
                    sub_rect.top + top_y as i32,
                    sub_rect.left + (cursor_x + cw) as i32,
                    sub_rect.top + (top_y + ch) as i32,
                );
                let hovered = hit_pt.is_some_and(|pt| rc.contains(pt));
                if hovered {
                    matched = Some(SubbarHit::SelectSticker(preset));
                }
                if let Some(p) = patch.as_deref_mut() {
                    let (bg, fg, rim) = if active {
                        (
                            [232, 250, 239, 255],
                            [21, 128, 61, 255],
                            Some([34, 197, 94, 170]),
                        )
                    } else if hovered {
                        ([226, 232, 240, 255], [30, 41, 59, 255], None)
                    } else {
                        ([241, 245, 249, 255], [64, 78, 98, 255], None)
                    };
                    draw_card_rect_in_patch(
                        p,
                        (cursor_x, top_y, cursor_x + cw, top_y + ch),
                        5.5 * s,
                        bg,
                        rim,
                    );
                    paint_sticker_preset_mini_icon(
                        p,
                        preset,
                        (cursor_x + cw * 0.5, top_y + ch * 0.5),
                        14.5 * s,
                        fg,
                        s,
                    );
                }
                cursor_x += cw + 3.5 * s;
            }
        }
        _ => {}
    }

    matched
}

/// OCR 浮层卡片与原位翻译顶部状态胶囊命中枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmartPopupHit {
    CopyOcrText,
    TranslateFromOcr,
    CloseOcrModal,
    ToggleTranslatedView,
    CopyTranslatedText,
    CycleTranslateLang,
    ShareNative,
    ShareToYarnShelf,
}

/// 绘制 OCR 提取结果浮层卡片并返回按钮命中检测。
pub fn draw_or_hit_ocr_modal(
    mut patch: Option<&mut RgbaImage>,
    card_rect: PixelRect,
    text: &str,
    loading: bool,
    hit_pt: Option<(i32, i32)>,
    dpi_scale: f32,
) -> Option<SmartPopupHit> {
    let s = dpi_scale.clamp(1.0, 2.5);
    let cw = card_rect.width() as f32;
    let ch = card_rect.height() as f32;
    if let Some(p) = patch.as_deref_mut() {
        fill_rounded_card(p, 10.0 * s, [252, 253, 255, 248], [203, 213, 225, 255]);
        let title = if loading {
            "正在离线识别文字…"
        } else {
            "文字提取结果（Windows 原生离线 OCR）"
        };
        draw_text_on_rgba(
            p,
            title,
            (12.0 * s) as i32,
            (10.0 * s) as i32,
            12.5 * s,
            [15, 23, 42, 255],
            true,
            None,
            false,
        );
        if !loading {
            let body_preview: String = text.chars().take(650).collect();
            draw_text_on_rgba(
                p,
                if body_preview.is_empty() {
                    "未识别到文字"
                } else {
                    &body_preview
                },
                (12.0 * s) as i32,
                (34.0 * s) as i32,
                12.0 * s,
                [51, 65, 85, 255],
                false,
                Some((cw - 24.0 * s).max(80.0) as u32),
                false,
            );
        }
    }

    let btn_y = ch - 34.0 * s;
    let btn_h = 24.0 * s;
    let mut matched = None;
    let buttons = [
        ("复制全文", 12.0 * s, 72.0 * s, true, SmartPopupHit::CopyOcrText),
        ("原位翻译", 90.0 * s, 72.0 * s, false, SmartPopupHit::TranslateFromOcr),
        ("关闭", cw - 58.0 * s, 46.0 * s, false, SmartPopupHit::CloseOcrModal),
    ];
    for (label, bx, bw, primary, action) in buttons {
        if loading && action != SmartPopupHit::CloseOcrModal {
            continue;
        }
        let abs = PixelRect::new(
            card_rect.left + bx as i32,
            card_rect.top + btn_y as i32,
            card_rect.left + (bx + bw) as i32,
            card_rect.top + (btn_y + btn_h) as i32,
        );
        let hovered = hit_pt.is_some_and(|pt| abs.contains(pt));
        if hovered {
            matched = Some(action);
        }
        if let Some(p) = patch.as_deref_mut() {
            let (bg, fg) = if primary {
                if hovered {
                    ([22, 163, 74, 255], [255, 255, 255, 255])
                } else {
                    ([34, 197, 94, 255], [255, 255, 255, 255])
                }
            } else if hovered {
                ([226, 232, 240, 255], [15, 23, 42, 255])
            } else {
                ([241, 245, 249, 255], [51, 65, 85, 255])
            };
            draw_card_rect_in_patch(p, (bx, btn_y, bx + bw, btn_y + btn_h), 6.0 * s, bg, None);
            let font_px = 11.5 * s;
            let (tw, th) = measure_text_px(label, font_px, false);
            draw_text_on_rgba(
                p,
                label,
                (bx + (bw - tw as f32) * 0.5).round() as i32,
                (btn_y + (btn_h - th as f32) * 0.5).round() as i32,
                font_px,
                fg,
                false,
                None,
                false,
            );
        }
    }
    matched
}

/// 绘制或命中原位翻译状态胶囊栏（切换原文/译文、复制译文、切换目标语种）。
#[allow(clippy::too_many_arguments)]
pub fn draw_or_hit_translate_bar(
    mut patch: Option<&mut RgbaImage>,
    bar_rect: PixelRect,
    loading: bool,
    showing_translated: bool,
    engine_label: &str,
    target_lang: TranslateTargetLang,
    hit_pt: Option<(i32, i32)>,
    dpi_scale: f32,
) -> Option<SmartPopupHit> {
    let s = dpi_scale.clamp(1.0, 2.5);
    let bh = bar_rect.height() as f32;
    if let Some(p) = patch.as_deref_mut() {
        fill_rounded_card(p, 7.0 * s, [20, 26, 36, 240], [34, 197, 94, 165]);
        let status = if loading {
            format!("正在识别并译为{}…", target_lang.label())
        } else {
            format!("{} · 译为{}", engine_label, target_lang.label())
        };
        let status_font = 11.5 * s;
        let (_, sth) = measure_text_px(&status, status_font, false);
        draw_text_on_rgba(
            p,
            &status,
            (10.0 * s) as i32,
            ((bh - sth as f32) * 0.5).round() as i32,
            status_font,
            [241, 245, 249, 255],
            false,
            None,
            false,
        );
    }
    if loading {
        return None;
    }

    let bw = bar_rect.width() as f32;
    let chip_h = bh - 8.0 * s;
    let chips = [
        (
            if showing_translated { "看原文" } else { "看译文" },
            bw - 178.0 * s,
            56.0 * s,
            SmartPopupHit::ToggleTranslatedView,
        ),
        ("复制译文", bw - 118.0 * s, 64.0 * s, SmartPopupHit::CopyTranslatedText),
        (
            target_lang.short_label(),
            bw - 50.0 * s,
            40.0 * s,
            SmartPopupHit::CycleTranslateLang,
        ),
    ];
    let mut matched = None;
    for (label, cx, cw, act) in chips {
        let abs = PixelRect::new(
            bar_rect.left + cx as i32,
            bar_rect.top + (4.0 * s) as i32,
            bar_rect.left + (cx + cw) as i32,
            bar_rect.top + (4.0 * s + chip_h) as i32,
        );
        let hovered = hit_pt.is_some_and(|pt| abs.contains(pt));
        if hovered {
            matched = Some(act);
        }
        if let Some(p) = patch.as_deref_mut() {
            let chip_bg = if hovered {
                [58, 72, 94, 255]
            } else {
                [42, 52, 68, 255]
            };
            draw_card_rect_in_patch(
                p,
                (cx, 4.0 * s, cx + cw, 4.0 * s + chip_h),
                5.0 * s,
                chip_bg,
                None,
            );
            let font_px = 11.0 * s;
            let (tw, th) = measure_text_px(label, font_px, false);
            draw_text_on_rgba(
                p,
                label,
                (cx + (cw - tw as f32) * 0.5).round() as i32,
                (4.0 * s + (chip_h - th as f32) * 0.5).round() as i32,
                font_px,
                if hovered {
                    [187, 247, 208, 255]
                } else {
                    [134, 239, 172, 255]
                },
                false,
                None,
                false,
            );
        }
    }
    matched
}

/// 绘制或命中「系统原生分享 / 放入毛线球文件架」快捷双选菜单。
pub fn draw_or_hit_share_popover(
    mut patch: Option<&mut RgbaImage>,
    pop_rect: PixelRect,
    hit_pt: Option<(i32, i32)>,
    dpi_scale: f32,
) -> Option<SmartPopupHit> {
    let s = dpi_scale.clamp(1.0, 2.5);
    let pw = pop_rect.width() as f32;
    let row_h = (pop_rect.height() as f32 - 8.0 * s) * 0.5;
    if let Some(p) = patch.as_deref_mut() {
        fill_rounded_card(p, 8.0 * s, [255, 255, 255, 252], [224, 229, 238, 255]);
    }
    let mut matched = None;
    for (idx, (label, act)) in [
        ("系统原生分享面板", SmartPopupHit::ShareNative),
        ("放入毛线球文件架", SmartPopupHit::ShareToYarnShelf),
    ]
    .into_iter()
    .enumerate()
    {
        let ry = 4.0 * s + (idx as f32) * row_h;
        let abs = PixelRect::new(
            pop_rect.left + 4,
            pop_rect.top + ry as i32,
            pop_rect.right - 4,
            pop_rect.top + (ry + row_h) as i32,
        );
        let hovered = hit_pt.is_some_and(|pt| abs.contains(pt));
        if hovered {
            matched = Some(act);
        }
        if let Some(p) = patch.as_deref_mut() {
            if hovered {
                draw_card_rect_in_patch(
                    p,
                    (4.0 * s, ry, pw - 4.0 * s, ry + row_h),
                    5.5 * s,
                    [232, 250, 239, 255],
                    None,
                );
            }
            let icon_col = if hovered {
                [21, 128, 61, 255]
            } else {
                [71, 85, 105, 255]
            };
            paint_share_menu_row_icon(
                p,
                act,
                (17.5 * s, ry + row_h * 0.5),
                14.5 * s,
                icon_col,
                s,
            );
            let font_px = 12.0 * s;
            let (_, th) = measure_text_px(label, font_px, false);
            draw_text_on_rgba(
                p,
                label,
                (29.0 * s).round() as i32,
                (ry + (row_h - th as f32) * 0.5).round() as i32,
                font_px,
                if hovered {
                    [21, 128, 61, 255]
                } else {
                    [30, 41, 59, 255]
                },
                false,
                None,
                false,
            );
        }
    }
    matched
}

/// 绘制或命中滚动长截图侧边实时缩略预览卡与底部四向裁剪控制栏。
#[allow(clippy::too_many_arguments)]
pub fn draw_long_capture_preview_and_bar(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    preview_rc: PixelRect,
    bar_rc: PixelRect,
    session: &LongCaptureSession,
    hover_pt: Option<(i32, i32)>,
    dpi_scale: f32,
) {
    let s = dpi_scale.clamp(1.0, 2.5);

    // 1. 实时长图缩略预览面板
    paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, preview_rc, |patch| {
        fill_rounded_card(patch, 10.0 * s, [19, 25, 34, 242], [34, 197, 94, 180]);
        draw_text_on_rgba(
            patch,
            &session.status_hint,
            (10.0 * s) as i32,
            (9.0 * s) as i32,
            11.5 * s,
            [236, 242, 248, 255],
            false,
            Some((preview_rc.width() as u32).saturating_sub((20.0 * s) as u32)),
            false,
        );

        if let Some(cropped) = session.export_cropped_rgba() {
            let pad = (10.0 * s) as u32;
            let top_off = (34.0 * s) as u32;
            let avail_w = patch.width().saturating_sub(pad * 2).max(16);
            let avail_h = patch.height().saturating_sub(top_off + pad).max(16);
            let scale = (avail_w as f32 / cropped.width().max(1) as f32)
                .min(avail_h as f32 / cropped.height().max(1) as f32);
            let tw = ((cropped.width() as f32 * scale).round() as u32).clamp(2, avail_w);
            let th = ((cropped.height() as f32 * scale).round() as u32).clamp(2, avail_h);
            let thumb = image::imageops::thumbnail(&cropped, tw, th);
            let dx0 = pad + (avail_w - thumb.width()) / 2;
            let dy0 = top_off + (avail_h - thumb.height()) / 2;
            for ty in 0..thumb.height() {
                for tx in 0..thumb.width() {
                    if dx0 + tx < patch.width() && dy0 + ty < patch.height() {
                        patch.put_pixel(dx0 + tx, dy0 + ty, *thumb.get_pixel(tx, ty));
                    }
                }
            }
        }
    });

    // 2. 长截图底部专属控制栏
    paint_rgba_patch_into_bgra(bgra, vw, vh, v_origin, bar_rc, |patch| {
        let _ = hit_or_paint_long_bar(Some(patch), bar_rc, session, hover_pt, s);
    });
}

pub fn hit_or_paint_long_bar(
    mut patch: Option<&mut RgbaImage>,
    bar_rc: PixelRect,
    session: &LongCaptureSession,
    hit_pt: Option<(i32, i32)>,
    s: f32,
) -> Option<LongBarAction> {
    if let Some(p) = patch.as_deref_mut() {
        fill_rounded_card(p, 8.0 * s, [255, 255, 255, 252], [224, 229, 238, 255]);
    }
    let bh = bar_rc.height() as f32;
    let btn_h = bh - 10.0 * s;
    let btn_top = 5.0 * s;
    let font_px = 11.5 * s;
    let mut cx = 8.0 * s;
    let mut matched = None;

    for act in LongBarAction::ALL {
        let label = act.label(session);
        let (tw, th) = measure_text_px(&label, font_px, false);
        let bw = tw as f32 + 14.0 * s;
        let abs = PixelRect::new(
            bar_rc.left + cx as i32,
            bar_rc.top + btn_top as i32,
            bar_rc.left + (cx + bw) as i32,
            bar_rc.top + (btn_top + btn_h) as i32,
        );
        let hovered = hit_pt.is_some_and(|pt| abs.contains(pt));
        if hovered {
            matched = Some(act);
        }
        if let Some(p) = patch.as_deref_mut() {
            let (bg, fg) = match act {
                LongBarAction::Confirm => (
                    if hovered { [22, 163, 74, 255] } else { [34, 197, 94, 255] },
                    [255, 255, 255, 255],
                ),
                LongBarAction::Cancel => (
                    if hovered { [254, 202, 202, 255] } else { [254, 226, 226, 255] },
                    [220, 38, 38, 255],
                ),
                LongBarAction::ToggleAutoScroll if session.auto_scrolling => (
                    if hovered { [253, 230, 138, 255] } else { [254, 243, 199, 255] },
                    [180, 83, 9, 255],
                ),
                _ => (
                    if hovered { [226, 232, 240, 255] } else { [241, 245, 249, 255] },
                    [30, 41, 59, 255],
                ),
            };
            draw_card_rect_in_patch(p, (cx, btn_top, cx + bw, btn_top + btn_h), 5.5 * s, bg, None);
            draw_text_on_rgba(
                p,
                &label,
                (cx + (bw - tw as f32) * 0.5).round() as i32,
                (btn_top + (btn_h - th as f32) * 0.5).round() as i32,
                font_px,
                fg,
                false,
                None,
                false,
            );
        }
        cx += bw + 5.0 * s;
    }
    matched
}

fn rgba_paint(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Default::default()
    };
    p.set_color_rgba8(r, g, b, a);
    p
}

fn fill_rounded_card(patch: &mut RgbaImage, radius: f32, fill: [u8; 4], border: [u8; 4]) {
    let w = patch.width() as f32;
    let h = patch.height() as f32;
    draw_card_rect_in_patch(patch, (0.5, 0.5, w - 0.5, h - 0.5), radius, fill, Some(border));
}

fn draw_card_rect_in_patch(
    patch: &mut RgbaImage,
    ltrb: (f32, f32, f32, f32),
    radius: f32,
    fill: [u8; 4],
    border: Option<[u8; 4]>,
) {
    let (l, t, r, b) = ltrb;
    if r - l < 2.0 || b - t < 2.0 {
        return;
    }
    let pw = patch.width();
    let ph = patch.height();
    let Some(mut pm) = PixmapMut::from_bytes(patch.as_mut(), pw, ph) else {
        return;
    };
    let Some(path) = rounded_rect_path(l, t, r, b, radius) else {
        return;
    };
    let fp = rgba_paint(fill[0], fill[1], fill[2], fill[3]);
    pm.fill_path(&path, &fp, FillRule::Winding, Transform::identity(), None);

    if let Some(bc) = border {
        let bp = rgba_paint(bc[0], bc[1], bc[2], bc[3]);
        let bst = Stroke {
            width: 1.0,
            ..Default::default()
        };
        pm.stroke_path(&path, &bp, &bst, Transform::identity(), None);
    }
}

fn draw_circle_in_patch(
    patch: &mut RgbaImage,
    center: (f32, f32),
    r: f32,
    fill: [u8; 4],
    border: Option<[u8; 4]>,
) {
    let pw = patch.width();
    let ph = patch.height();
    let Some(mut pm) = PixmapMut::from_bytes(patch.as_mut(), pw, ph) else {
        return;
    };
    let Some(oval) =
        tiny_skia::Rect::from_ltrb(center.0 - r, center.1 - r, center.0 + r, center.1 + r)
    else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.push_oval(oval);
    let Some(path) = pb.finish() else {
        return;
    };
    let fp = rgba_paint(fill[0], fill[1], fill[2], fill[3]);
    pm.fill_path(&path, &fp, FillRule::Winding, Transform::identity(), None);
    if let Some(bc) = border {
        let bp = rgba_paint(bc[0], bc[1], bc[2], bc[3]);
        let st = Stroke {
            width: 1.0,
            ..Default::default()
        };
        pm.stroke_path(&path, &bp, &st, Transform::identity(), None);
    }
}

pub fn fill_rect_bgra(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    rc: PixelRect,
    bgr_a: [u8; 4],
) {
    let x0 = (rc.left - v_origin.0).clamp(0, vw) as usize;
    let y0 = (rc.top - v_origin.1).clamp(0, vh) as usize;
    let x1 = (rc.right - v_origin.0).clamp(0, vw) as usize;
    let y1 = (rc.bottom - v_origin.1).clamp(0, vh) as usize;
    for y in y0..y1 {
        let row_off = y * (vw as usize) * 4;
        for x in x0..x1 {
            let idx = row_off + x * 4;
            bgra[idx] = bgr_a[0];
            bgra[idx + 1] = bgr_a[1];
            bgra[idx + 2] = bgr_a[2];
            bgra[idx + 3] = bgr_a[3];
        }
    }
}

pub fn draw_hollow_rect_bgra(
    bgra: &mut [u8],
    vw: i32,
    vh: i32,
    v_origin: (i32, i32),
    rc: PixelRect,
    thickness: i32,
    bgr: [u8; 3],
) {
    let t = thickness.max(1);
    let col = [bgr[0], bgr[1], bgr[2], 255];
    fill_rect_bgra(
        bgra,
        vw,
        vh,
        v_origin,
        PixelRect::new(rc.left, rc.top, rc.right, rc.top + t),
        col,
    );
    fill_rect_bgra(
        bgra,
        vw,
        vh,
        v_origin,
        PixelRect::new(rc.left, rc.bottom - t, rc.right, rc.bottom),
        col,
    );
    fill_rect_bgra(
        bgra,
        vw,
        vh,
        v_origin,
        PixelRect::new(rc.left, rc.top + t, rc.left + t, rc.bottom - t),
        col,
    );
    fill_rect_bgra(
        bgra,
        vw,
        vh,
        v_origin,
        PixelRect::new(rc.right - t, rc.top + t, rc.right, rc.bottom - t),
        col,
    );
}
