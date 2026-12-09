//! 截图选区 8 控制点几何缩放、7 类矢量/打码标注图元、点选二次编辑与撤销/重做双栈。
//!
//! 所有标注坐标均以虚拟桌面有符号物理像素 `(f32, f32)` 存储，因此在绘制标注后继续微调选区四边时，
//! 已画好的箭头、框线与打码区域始终精准锚定在屏幕原画面位置，绝不漂移错位。

use super::capture::PixelRect;

/// 7 色高对比标注调色盘（RGBA8）：醒目红、翠绿、琥珀黄、晴空蓝、紫罗兰、纯白、深炭黑。
pub const PALETTE_COLORS: [[u8; 4]; 7] = [
    [0xEF, 0x44, 0x44, 0xFF], // 默认醒目红
    [0x22, 0xC5, 0x5E, 0xFF], // 小兜翠绿
    [0xF5, 0x9E, 0x0B, 0xFF], // 琥珀金黄
    [0x3B, 0x82, 0xF6, 0xFF], // 晴空亮蓝
    [0xA8, 0x55, 0xF7, 0xFF], // 紫罗兰
    [0xFF, 0xFF, 0xFF, 0xFF], // 纯白
    [0x1E, 0x29, 0x3B, 0xFF], // 深炭黑
];

/// 三档画笔粗细 / 字号规格。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrokeSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl StrokeSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub const fn stroke_px(self, dpi_scale: f32) -> f32 {
        let base = match self {
            Self::Small => 2.2,
            Self::Medium => 3.8,
            Self::Large => 6.4,
        };
        base * dpi_scale
    }

    pub const fn highlighter_px(self, dpi_scale: f32) -> f32 {
        let base = match self {
            Self::Small => 12.0,
            Self::Medium => 18.0,
            Self::Large => 26.0,
        };
        base * dpi_scale
    }

    pub const fn mosaic_brush_px(self, dpi_scale: f32) -> f32 {
        let base = match self {
            Self::Small => 14.0,
            Self::Medium => 24.0,
            Self::Large => 38.0,
        };
        base * dpi_scale
    }

    pub const fn mosaic_block_px(self, dpi_scale: f32) -> u32 {
        let base = match self {
            Self::Small => 7.0,
            Self::Medium => 12.0,
            Self::Large => 18.0,
        };
        let px = (base * dpi_scale) as u32;
        if px < 4 { 4 } else { px }
    }

    pub const fn font_px(self, dpi_scale: f32) -> f32 {
        let base = match self {
            Self::Small => 15.0,
            Self::Medium => 21.0,
            Self::Large => 30.0,
        };
        base * dpi_scale
    }

    pub const fn sticker_radius_px(self, dpi_scale: f32) -> f32 {
        let base = match self {
            Self::Small => 12.0,
            Self::Medium => 16.0,
            Self::Large => 22.0,
        };
        base * dpi_scale
    }
}

/// 悬浮工具栏当前激活的交互工具模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolKind {
    /// `↖` 指针模式：自由微调 8 控制点选区，或点击已有标注进行二次拖拽/改色/删除。
    #[default]
    Select,
    /// `□` 矩形框（支持空心描边与半透明高亮填充）。
    Rect,
    /// `○` 椭圆框。
    Ellipse,
    /// `① / ☺` 递增步骤序号圆标与快捷印章贴纸。
    Sticker,
    /// `↗` 流线型渐变矢量箭头。
    Arrow,
    /// `✎` 平滑自由画笔 / 半透明荧光笔。
    Brush,
    /// `▦` 马赛克 / 高斯模糊打码（支持涂抹与拉框）。
    Mosaic,
    /// `T` 内联文字批注。
    Text,
}

impl ToolKind {
    pub const fn uses_subbar(self) -> bool {
        !matches!(self, Self::Select)
    }
}

/// 步骤序号与轻量小兜状态印章类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerPreset {
    /// 自动递增圆标 `① ② ③...`
    StepNumber,
    /// `✓` 通过印章
    Check,
    /// `✕` 错误印章
    Cross,
    /// `!` 重点感叹号
    Warn,
    /// `🐾` 小兜猫爪印
    Paw,
    /// `☺` 笑脸贴纸
    Smile,
}

impl StickerPreset {
    pub const ALL: [Self; 6] = [
        Self::StepNumber,
        Self::Check,
        Self::Cross,
        Self::Warn,
        Self::Paw,
        Self::Smile,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::StepNumber => "①",
            Self::Check => "✓",
            Self::Cross => "✕",
            Self::Warn => "!",
            Self::Paw => "爪",
            Self::Smile => "☺",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerStamp {
    Step(u32),
    Check,
    Cross,
    Warn,
    Paw,
    Smile,
}

/// 马赛克打码风格（块状像素化 vs 柔化模糊）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MosaicEffect {
    #[default]
    Pixelate,
    Blur,
}

/// 马赛克打码操作方式（画笔涂抹 vs 拉框打码）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MosaicBrushMode {
    #[default]
    Stroke,
    RectBox,
}

/// 单个具体标注几何形状（虚拟桌面物理像素坐标）。
#[derive(Clone, Debug, PartialEq)]
pub enum AnnotationShape {
    Rect {
        start: (f32, f32),
        end: (f32, f32),
        filled_highlight: bool,
    },
    Ellipse {
        start: (f32, f32),
        end: (f32, f32),
    },
    Sticker {
        center: (f32, f32),
        stamp: StickerStamp,
    },
    Arrow {
        start: (f32, f32),
        end: (f32, f32),
    },
    Brush {
        points: Vec<(f32, f32)>,
        highlighter: bool,
    },
    MosaicStroke {
        points: Vec<(f32, f32)>,
        effect: MosaicEffect,
    },
    MosaicBox {
        start: (f32, f32),
        end: (f32, f32),
        effect: MosaicEffect,
    },
    Text {
        pos: (f32, f32),
        text: String,
    },
}

/// 带独立 ID、颜色与粗细规格的单条标注记录。
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationItem {
    pub id: u64,
    pub color: [u8; 4],
    pub size: StrokeSize,
    pub shape: AnnotationShape,
}

impl AnnotationItem {
    /// 计算图元在虚拟桌面物理像素坐标系下的外接包围盒 `(min_x, min_y, max_x, max_y)`。
    pub fn bounding_box(&self, dpi_scale: f32) -> (f32, f32, f32, f32) {
        let pad = self.size.stroke_px(dpi_scale).max(6.0);
        match &self.shape {
            AnnotationShape::Rect { start, end, .. }
            | AnnotationShape::Ellipse { start, end }
            | AnnotationShape::Arrow { start, end }
            | AnnotationShape::MosaicBox { start, end, .. } => (
                start.0.min(end.0) - pad,
                start.1.min(end.1) - pad,
                start.0.max(end.0) + pad,
                start.1.max(end.1) + pad,
            ),
            AnnotationShape::Sticker { center, .. } => {
                let r = self.size.sticker_radius_px(dpi_scale) + 3.0;
                (center.0 - r, center.1 - r, center.0 + r, center.1 + r)
            }
            AnnotationShape::Brush {
                points,
                highlighter,
            } => {
                let r = if *highlighter {
                    self.size.highlighter_px(dpi_scale) * 0.55
                } else {
                    pad
                };
                polyline_bounds(points, r)
            }
            AnnotationShape::MosaicStroke { points, .. } => {
                let r = self.size.mosaic_brush_px(dpi_scale) * 0.55;
                polyline_bounds(points, r)
            }
            AnnotationShape::Text { pos, text } => {
                let font_px = self.size.font_px(dpi_scale);
                let (tw, th) = estimate_text_box(text, font_px);
                (pos.0 - 4.0, pos.1 - 4.0, pos.0 + tw + 8.0, pos.1 + th + 6.0)
            }
        }
    }

    /// 精确点选命中测试（用于指针模式下点选任意已画标注进行挪位、改色或删除）。
    pub fn hit_test(&self, pt: (f32, f32), dpi_scale: f32) -> bool {
        let tol = (self.size.stroke_px(dpi_scale) * 0.5 + 7.0 * dpi_scale).max(8.0);
        match &self.shape {
            AnnotationShape::Rect {
                start,
                end,
                filled_highlight,
            } => {
                let (l, t, r, b) = norm_box(*start, *end);
                if *filled_highlight {
                    return pt.0 >= l - tol && pt.0 <= r + tol && pt.1 >= t - tol && pt.1 <= b + tol;
                }
                let in_outer =
                    pt.0 >= l - tol && pt.0 <= r + tol && pt.1 >= t - tol && pt.1 <= b + tol;
                let in_inner =
                    pt.0 > l + tol && pt.0 < r - tol && pt.1 > t + tol && pt.1 < b - tol;
                in_outer && !in_inner
            }
            AnnotationShape::Ellipse { start, end } => {
                let (l, t, r, b) = norm_box(*start, *end);
                let rx = ((r - l) * 0.5).max(1.0);
                let ry = ((b - t) * 0.5).max(1.0);
                let cx = (l + r) * 0.5;
                let cy = (t + b) * 0.5;
                let nx = (pt.0 - cx) / rx;
                let ny = (pt.1 - cy) / ry;
                let dist = (nx * nx + ny * ny).sqrt();
                let ring_tol = (tol / rx.min(ry)).clamp(0.12, 0.85);
                (dist - 1.0).abs() <= ring_tol
            }
            AnnotationShape::Sticker { center, .. } => {
                let r = self.size.sticker_radius_px(dpi_scale) + 5.0 * dpi_scale;
                let dx = pt.0 - center.0;
                let dy = pt.1 - center.1;
                dx * dx + dy * dy <= r * r
            }
            AnnotationShape::Arrow { start, end } => {
                point_to_segment_dist(pt, *start, *end) <= tol + 4.0 * dpi_scale
            }
            AnnotationShape::Brush {
                points,
                highlighter,
            } => {
                let r = if *highlighter {
                    self.size.highlighter_px(dpi_scale) * 0.5 + 4.0
                } else {
                    tol
                };
                hit_polyline(points, pt, r)
            }
            AnnotationShape::MosaicStroke { points, .. } => {
                let r = self.size.mosaic_brush_px(dpi_scale) * 0.5 + 3.0;
                hit_polyline(points, pt, r)
            }
            AnnotationShape::MosaicBox { start, end, .. } => {
                let (l, t, r, b) = norm_box(*start, *end);
                pt.0 >= l && pt.0 <= r && pt.1 >= t && pt.1 <= b
            }
            AnnotationShape::Text { .. } => {
                let (l, t, r, b) = self.bounding_box(dpi_scale);
                pt.0 >= l && pt.0 <= r && pt.1 >= t && pt.1 <= b
            }
        }
    }

    /// 平移整条标注图元 `(dx, dy)`。
    pub fn translate(&mut self, dx: f32, dy: f32) {
        match &mut self.shape {
            AnnotationShape::Rect { start, end, .. }
            | AnnotationShape::Ellipse { start, end }
            | AnnotationShape::Arrow { start, end }
            | AnnotationShape::MosaicBox { start, end, .. } => {
                start.0 += dx;
                start.1 += dy;
                end.0 += dx;
                end.1 += dy;
            }
            AnnotationShape::Sticker { center, .. } => {
                center.0 += dx;
                center.1 += dy;
            }
            AnnotationShape::Brush { points, .. }
            | AnnotationShape::MosaicStroke { points, .. } => {
                for p in points {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
            AnnotationShape::Text { pos, .. } => {
                pos.0 += dx;
                pos.1 += dy;
            }
        }
    }
}

/// 标注历史与二次选中管理器（支持无限步 `Ctrl+Z` 撤销与 `Ctrl+Y` / `Ctrl+Shift+Z` 重做）。
#[derive(Clone, Debug, Default)]
pub struct AnnotationHistory {
    items: Vec<AnnotationItem>,
    undo_stack: Vec<Vec<AnnotationItem>>,
    redo_stack: Vec<Vec<AnnotationItem>>,
    pub selected_id: Option<u64>,
    next_id: u64,
}

impl AnnotationHistory {
    pub fn items(&self) -> &[AnnotationItem] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// 自动推算下一个递增步骤序号（基于当前画布存活的步骤圆标最大值 + 1，撤销后自动回退序号！）。
    pub fn next_step_number(&self) -> u32 {
        let max_existing = self
            .items
            .iter()
            .filter_map(|item| match item.shape {
                AnnotationShape::Sticker {
                    stamp: StickerStamp::Step(n),
                    ..
                } => Some(n),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        max_existing.saturating_add(1)
    }

    pub fn alloc_id(&mut self) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }

    fn snapshot_for_mutation(&mut self) {
        self.undo_stack.push(self.items.clone());
        if self.undo_stack.len() > 128 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn push(&mut self, mut item: AnnotationItem) -> u64 {
        if item.id == 0 {
            item.id = self.alloc_id();
        }
        let id = item.id;
        self.snapshot_for_mutation();
        self.items.push(item);
        self.selected_id = None;
        id
    }

    /// 无副作用检测当前点是否命中任意图元（顶层优先，供鼠标光标形态查询使用）。
    pub fn hit_test_at(&self, pt: (f32, f32), dpi_scale: f32) -> Option<u64> {
        self.items
            .iter()
            .rev()
            .find(|item| item.hit_test(pt, dpi_scale))
            .map(|item| item.id)
    }

    /// 按顶层优先顺序点选命中图元并更新 `selected_id`。
    pub fn select_at(&mut self, pt: (f32, f32), dpi_scale: f32) -> Option<u64> {
        let found = self.hit_test_at(pt, dpi_scale);
        self.selected_id = found;
        found
    }

    pub fn selected_item(&self) -> Option<&AnnotationItem> {
        let id = self.selected_id?;
        self.items.iter().find(|i| i.id == id)
    }

    /// 在开始拖拽已选中图元前拍下一次撤销快照。
    pub fn begin_drag_selected(&mut self) -> bool {
        if self.selected_item().is_some() {
            self.snapshot_for_mutation();
            true
        } else {
            false
        }
    }

    /// 连续拖拽期间直接增量更新选中图元坐标（不重复压栈）。
    pub fn drag_selected_by(&mut self, dx: f32, dy: f32) -> bool {
        let Some(id) = self.selected_id else {
            return false;
        };
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.translate(dx, dy);
            true
        } else {
            false
        }
    }

    pub fn update_selected_style(
        &mut self,
        new_color: Option<[u8; 4]>,
        new_size: Option<StrokeSize>,
    ) -> bool {
        let Some(id) = self.selected_id else {
            return false;
        };
        let Some(idx) = self.items.iter().position(|i| i.id == id) else {
            return false;
        };
        let cur_col = self.items[idx].color;
        let cur_sz = self.items[idx].size;
        let next_col = new_color.unwrap_or(cur_col);
        let next_sz = new_size.unwrap_or(cur_sz);
        if next_col == cur_col && next_sz == cur_sz {
            return false;
        }
        self.snapshot_for_mutation();
        self.items[idx].color = next_col;
        self.items[idx].size = next_sz;
        true
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected_id else {
            return false;
        };
        if !self.items.iter().any(|i| i.id == id) {
            self.selected_id = None;
            return false;
        }
        self.snapshot_for_mutation();
        self.items.retain(|i| i.id != id);
        self.selected_id = None;
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(std::mem::replace(&mut self.items, prev));
        if let Some(sel) = self.selected_id {
            if !self.items.iter().any(|i| i.id == sel) {
                self.selected_id = None;
            }
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(std::mem::replace(&mut self.items, next));
        true
    }

    pub fn clear(&mut self) {
        if !self.items.is_empty() {
            self.snapshot_for_mutation();
            self.items.clear();
        }
        self.selected_id = None;
    }
}

/// 选区四边四角 8 控制点枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl ResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    pub const fn anchor_point(self, r: PixelRect) -> (i32, i32) {
        let mx = (r.left + r.right) / 2;
        let my = (r.top + r.bottom) / 2;
        match self {
            Self::TopLeft => (r.left, r.top),
            Self::Top => (mx, r.top),
            Self::TopRight => (r.right, r.top),
            Self::Right => (r.right, my),
            Self::BottomRight => (r.right, r.bottom),
            Self::Bottom => (mx, r.bottom),
            Self::BottomLeft => (r.left, r.bottom),
            Self::Left => (r.left, my),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionHit {
    Handle(ResizeHandle),
    Inside,
    Outside,
}

/// 对选区 8 个控制点及四条边线做鼠标命中测试。
pub fn hit_test_selection(rect: PixelRect, pt: (i32, i32), grab_radius: i32) -> SelectionHit {
    if rect.is_empty() {
        return SelectionHit::Outside;
    }
    let r = grab_radius.max(5);
    for handle in ResizeHandle::ALL {
        let (hx, hy) = handle.anchor_point(rect);
        if (pt.0 - hx).abs() <= r && (pt.1 - hy).abs() <= r {
            return SelectionHit::Handle(handle);
        }
    }
    // 命中四边线也允许直接拉伸对应边
    let near_x = pt.0 >= rect.left - r && pt.0 <= rect.right + r;
    let near_y = pt.1 >= rect.top - r && pt.1 <= rect.bottom + r;
    if near_y && (pt.0 - rect.left).abs() <= r {
        return SelectionHit::Handle(ResizeHandle::Left);
    }
    if near_y && (pt.0 - rect.right).abs() <= r {
        return SelectionHit::Handle(ResizeHandle::Right);
    }
    if near_x && (pt.1 - rect.top).abs() <= r {
        return SelectionHit::Handle(ResizeHandle::Top);
    }
    if near_x && (pt.1 - rect.bottom).abs() <= r {
        return SelectionHit::Handle(ResizeHandle::Bottom);
    }
    if rect.contains(pt) {
        SelectionHit::Inside
    } else {
        SelectionHit::Outside
    }
}

/// 拖拽任意控制点缩放选区（支持反向翻转与边界钳制，最小保留 `2×2` 物理像素）。
pub fn apply_handle_resize(
    initial: PixelRect,
    handle: ResizeHandle,
    dx: i32,
    dy: i32,
    lock_square: bool,
    bounds: PixelRect,
) -> PixelRect {
    let mut l = initial.left;
    let mut t = initial.top;
    let mut r = initial.right;
    let mut b = initial.bottom;

    match handle {
        ResizeHandle::TopLeft => {
            l += dx;
            t += dy;
        }
        ResizeHandle::Top => {
            t += dy;
        }
        ResizeHandle::TopRight => {
            r += dx;
            t += dy;
        }
        ResizeHandle::Right => {
            r += dx;
        }
        ResizeHandle::BottomRight => {
            r += dx;
            b += dy;
        }
        ResizeHandle::Bottom => {
            b += dy;
        }
        ResizeHandle::BottomLeft => {
            l += dx;
            b += dy;
        }
        ResizeHandle::Left => {
            l += dx;
        }
    }

    let mut nl = l.min(r);
    let mut nr = l.max(r);
    let mut nt = t.min(b);
    let mut nb = t.max(b);

    if lock_square {
        let side = (nr - nl).max(nb - nt).max(2);
        match handle {
            ResizeHandle::TopLeft | ResizeHandle::Left => {
                nl = nr - side;
                nt = nb - side;
            }
            ResizeHandle::TopRight | ResizeHandle::Top => {
                nr = nl + side;
                nt = nb - side;
            }
            ResizeHandle::BottomLeft => {
                nl = nr - side;
                nb = nt + side;
            }
            _ => {
                nr = nl + side;
                nb = nt + side;
            }
        }
    }

    if !bounds.is_empty() {
        nl = nl.clamp(bounds.left, bounds.right - 2);
        nt = nt.clamp(bounds.top, bounds.bottom - 2);
        nr = nr.clamp(nl + 2, bounds.right);
        nb = nb.clamp(nt + 2, bounds.bottom);
    } else {
        nr = nr.max(nl + 2);
        nb = nb.max(nt + 2);
    }

    PixelRect::new(nl, nt, nr, nb)
}

pub(crate) fn norm_box(a: (f32, f32), b: (f32, f32)) -> (f32, f32, f32, f32) {
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

fn polyline_bounds(points: &[(f32, f32)], pad: f32) -> (f32, f32, f32, f32) {
    let Some(&(x0, y0)) = points.first() else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (x0, y0, x0, y0);
    for &(x, y) in &points[1..] {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    (min_x - pad, min_y - pad, max_x + pad, max_y + pad)
}

fn hit_polyline(points: &[(f32, f32)], pt: (f32, f32), tol: f32) -> bool {
    if points.is_empty() {
        return false;
    }
    if points.len() == 1 {
        let dx = pt.0 - points[0].0;
        let dy = pt.1 - points[0].1;
        return dx * dx + dy * dy <= tol * tol;
    }
    points
        .windows(2)
        .any(|seg| point_to_segment_dist(pt, seg[0], seg[1]) <= tol)
}

pub(crate) fn point_to_segment_dist(pt: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let len2 = vx * vx + vy * vy;
    if len2 <= 1e-4 {
        return ((pt.0 - a.0).powi(2) + (pt.1 - a.1).powi(2)).sqrt();
    }
    let t = (((pt.0 - a.0) * vx + (pt.1 - a.1) * vy) / len2).clamp(0.0, 1.0);
    let px = a.0 + t * vx;
    let py = a.1 + t * vy;
    ((pt.0 - px).powi(2) + (pt.1 - py).powi(2)).sqrt()
}

pub(crate) fn estimate_text_box(text: &str, font_px: f32) -> (f32, f32) {
    let line_h = (font_px * 1.32).max(14.0);
    let mut max_w = font_px;
    let mut lines = 0usize;
    for line in text.split('\n') {
        lines += 1;
        let mut w = 0.0f32;
        for ch in line.chars() {
            w += if ch.is_ascii() {
                font_px * 0.56
            } else {
                font_px * 1.02
            };
        }
        max_w = max_w.max(w);
    }
    (max_w, line_h * (lines.max(1) as f32))
}
