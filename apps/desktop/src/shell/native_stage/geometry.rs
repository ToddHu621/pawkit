//! 日常舞台视口、屏幕坐标换算、拖动和贴边几何。

use crate::config::EdgeDock;
use crate::pet::touch_deform::AlphaMask128;
use eframe::egui::{Pos2, Rect, Vec2};

/// 完整舞台逻辑宽高（预留上方 140pt 透明天空区用于弹出温馨气泡与抽屉，不截断任何卡片）。
pub const FULL_STAGE_W: f32 = 900.0;
pub const FULL_STAGE_H: f32 = 470.0;
/// 工位精简栖息模式与贴边探头模式逻辑宽高（单猫轻巧陪伴，保留充足内侧透明区容纳气泡与弹出抽屉）。
pub const COMPACT_STAGE_W: f32 = 360.0;
pub const COMPACT_STAGE_H: f32 = 470.0;
/// Windows display points, independent of the size of the pet sprite.
pub const INTERACTION_PANEL_SIZE: Vec2 = Vec2::new(226.0, 180.0);
const PANEL_GUTTER: f32 = 4.0;
/// 原始 `900x330` 场景向下平移至 `y = 140..470`，上方 `0..140` 完全鼠标穿透供气泡与抽屉展开。
pub const STAGE_Y_OFFSET: f32 = 140.0;
/// 精简模式下将进宝从 `x = 140` 平移 `+40` 到 `x = 180`（正好位于 `360pt` 画布正中央）。
pub const COMPACT_X_OFFSET: f32 = 40.0;
/// 贴边探头默认沿边锚点（左右边缘纵向 `268pt`、底边横向 `180pt`）。
pub const PEEK_DEFAULT_ALONG_SIDE: f32 = 268.0;
pub const PEEK_DEFAULT_ALONG_BOTTOM: f32 = 180.0;
/// 原始虚拟舞台地面线（`STAGE_Y_OFFSET + 286.0 = 426.0`），进宝端坐双爪落脚基准。
pub const WORLD_GROUND_Y: f32 = STAGE_Y_OFFSET + 286.0;
/// Reserve the character's full 320pt canvas plus a small edge margin during a stroll.
pub const DESKTOP_WALK_HALF_SPAN: f32 = 162.0;

/// Convert the current monitor's safe horizontal strip to scene coordinates.
pub fn desktop_stroll_limits(
    origin_x_px: f32,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> (f64, f64) {
    let ppp = ppp.clamp(0.25, 4.0);
    let left = work_area.0 as f32;
    let right = work_area.2 as f32;
    let margin = (DESKTOP_WALK_HALF_SPAN * ppp).min((right - left).max(0.0) * 0.5);
    (
        f64::from((left + margin - origin_x_px) / ppp),
        f64::from((right - margin - origin_x_px) / ppp),
    )
}
/// 贴边探头常态紧致窗口宽高（抽屉未展开时收窄至仅包住探头小脸、微胶囊与内侧气泡）。
pub const PEEK_TIGHT_W: f32 = 336.0;
pub const PEEK_TIGHT_H: f32 = 264.0;

#[inline]
pub(super) fn clamp_sym(val: i32, lo: i32, hi: i32) -> i32 {
    if lo <= hi {
        val.clamp(lo, hi)
    } else {
        (lo + hi) / 2
    }
}

/// 紧致贴身视口几何：日常仅截取贴身包住进宝、头顶气泡与脚下胶囊栏的小巧透明窗口，
/// 散步时平滑平移物理窗口；展开弹出抽屉时按需扩至 `360x470` 且保持进宝屏幕物理坐标 `0.000px` 零跳变。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageViewport {
    pub cam_x: f32,
    pub cam_y: f32,
    pub width: f32,
    pub height: f32,
}

impl StageViewport {
    pub const BESIDE_PAW_HALF_SPAN: f32 = 180.0;

    pub(crate) fn keep_pet_visible(mut self, bounds: Rect) -> Self {
        let bounds = bounds.expand(2.0);
        let fit = |camera: f32, span: f32, min: f32, max: f32| {
            let lo = max - span;
            if lo <= min {
                camera.clamp(lo, min)
            } else {
                (min + lo) * 0.5
            }
        };
        self.cam_x = fit(self.cam_x, self.width, bounds.min.x, bounds.max.x);
        self.cam_y = fit(self.cam_y, self.height, bounds.min.y, bounds.max.y);
        self
    }

    /// Keep room for the cushion on either side while wide poses and the walk corridor change.
    pub fn beside_paw_room(world_cat_x: f32) -> Rect {
        Rect::from_center_size(
            Pos2::new(world_cat_x, WORLD_GROUND_Y - 22.0),
            Vec2::new(Self::BESIDE_PAW_HALF_SPAN * 2.0, 52.0),
        )
    }

    pub fn for_desktop(
        cat_stage_x: f32,
        compact: bool,
        stage_scale: f32,
        has_drawer: bool,
    ) -> Self {
        let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
        let world_cat_x = cat_stage_x + base_ox;
        if has_drawer {
            let mut viewport = Self::for_peek_at_scale(true, stage_scale);
            viewport.cam_x = world_cat_x - viewport.width * 0.5;
            viewport
        } else {
            let ui_s = crate::ui::theme::stage_ui_scale(stage_scale);
            let bottom_pad = 14.0;
            let top_above_ground = (268.0 * ui_s.powf(0.24)).round().clamp(268.0, 298.0);
            let width = (284.0 * ui_s.powf(0.24)).round().clamp(284.0, 312.0);
            let height = top_above_ground + bottom_pad;
            Self {
                cam_x: world_cat_x - width * 0.5,
                cam_y: WORLD_GROUND_Y - top_above_ground,
                width,
                height,
            }
        }
    }

    pub fn for_peek(has_drawer: bool) -> Self {
        Self::for_peek_at_scale(has_drawer, 1.0)
    }

    pub fn for_peek_at_scale(has_drawer: bool, pet_scale: f32) -> Self {
        let zoom = if cfg!(windows) { pet_scale.clamp(0.4, 1.25) } else { 1.0 };
        let needed = (INTERACTION_PANEL_SIZE + Vec2::splat(2.0 * PANEL_GUTTER)) / zoom;
        if has_drawer {
            Self {
                cam_x: 0.0,
                cam_y: 0.0,
                width: COMPACT_STAGE_W.max(needed.x.ceil()),
                height: COMPACT_STAGE_H.max(needed.y.ceil()),
            }
        } else {
            Self {
                cam_x: 0.0,
                cam_y: 0.0,
                width: PEEK_TIGHT_W,
                height: PEEK_TIGHT_H,
            }
        }
    }

    /// 在紧致视口基础上按需并入猫爪软垫/精简音乐栏/展开面板的世界矩形，确保零裁剪且不改变闲置时的紧致尺寸。
    pub fn for_desktop_with_extra(
        cat_stage_x: f32,
        compact: bool,
        stage_scale: f32,
        has_drawer_or_bubble: bool,
        extra_world_rect: Option<Rect>,
    ) -> Self {
        let base = Self::for_desktop(cat_stage_x, compact, stage_scale, has_drawer_or_bubble);
        let Some(extra) = extra_world_rect else {
            return base;
        };
        if extra.width() <= 0.0 || extra.height() <= 0.0 {
            return base;
        }
        let base_rect = Rect::from_min_size(
            Pos2::new(base.cam_x, base.cam_y),
            Vec2::new(base.width, base.height),
        );
        let union = base_rect.union(extra.expand(6.0));
        Self {
            cam_x: union.min.x,
            cam_y: union.min.y,
            width: union.width().ceil(),
            height: union.height().ceil(),
        }
    }
}

/// 根据世界原点 `saved_origin`、进宝当前横坐标与显示器工作区，解析紧致窗口的物理位置 `(hwnd_x, hwnd_y, w_px, h_px)`
/// 并反推精确亚像素视口偏移 `StageViewport`，确保无论紧贴屏幕角落还是展开抽屉，进宝屏幕坐标恒定零跳变。
pub fn resolve_desktop_placement(
    saved_origin: Option<[f32; 2]>,
    cat_stage_x: f32,
    compact: bool,
    stage_scale: f32,
    has_drawer: bool,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> ([f32; 2], StageViewport, (i32, i32, i32, i32)) {
    resolve_desktop_placement_with_extra(
        saved_origin,
        cat_stage_x,
        compact,
        stage_scale,
        has_drawer,
        None,
        ppp,
        work_area,
    )
}

/// 在 `resolve_desktop_placement` 基础上按需并入猫爪/音乐短栏/展开面板世界包围盒，保持进宝屏幕物理坐标零跳变并严格限制在工作区内。
#[allow(clippy::too_many_arguments)]
pub fn resolve_desktop_placement_with_extra(
    saved_origin: Option<[f32; 2]>,
    cat_stage_x: f32,
    compact: bool,
    stage_scale: f32,
    has_drawer: bool,
    extra_world_rect: Option<Rect>,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> ([f32; 2], StageViewport, (i32, i32, i32, i32)) {
    resolve_desktop_placement_with_surface(
        saved_origin, cat_stage_x, compact, stage_scale, has_drawer, extra_world_rect,
        ppp, work_area, None,
    )
}

/// While a host moves, reuse the previous physical surface. Only grow an axis when the
/// visible content really needs more space; reserve less than one 128-pixel strip per growth.
fn surface_extent(required: i32, previous: Option<i32>, limit: i32) -> i32 {
    const STRIP: i32 = 128;
    match previous {
        Some(old) if old >= required => old.min(limit),
        Some(_) => (required.saturating_add(STRIP - 1) / STRIP * STRIP).min(limit),
        None => required.min(limit),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_desktop_placement_with_surface(
    saved_origin: Option<[f32; 2]>,
    cat_stage_x: f32,
    compact: bool,
    stage_scale: f32,
    has_drawer: bool,
    extra_world_rect: Option<Rect>,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
    previous_size_px: Option<[i32; 2]>,
) -> ([f32; 2], StageViewport, (i32, i32, i32, i32)) {
    let ppp = ppp.clamp(0.25, 4.0);
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;
    let mut vp = StageViewport::for_desktop_with_extra(
        cat_stage_x,
        compact,
        stage_scale,
        has_drawer,
        extra_world_rect,
    );
    let wa_w_px = (wa_right - wa_left).max(1);
    let wa_h_px = (wa_bottom - wa_top).max(1);
    let w_px = surface_extent(
        (vp.width * ppp).round().max(1.0) as i32, previous_size_px.map(|s| s[0]), wa_w_px,
    );
    let h_px = surface_extent(
        (vp.height * ppp).round().max(1.0) as i32, previous_size_px.map(|s| s[1]), wa_h_px,
    );
    vp.width = w_px as f32 / ppp;
    vp.height = h_px as f32 / ppp;

    let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
    let world_cat_x = cat_stage_x + base_ox;
    let fur_half_w = (90.0 * ppp).round() as i32;
    let fur_top = (204.0 * ppp).round() as i32;
    let fur_bot = (6.0 * ppp).round() as i32;

    let (mut origin_x, mut origin_y) = if let Some([sx, sy]) = saved_origin {
        (sx.round() as i32, sy.round() as i32)
    } else {
        let ox = if compact {
            let cat_px = wa_right - ((90.0 + 28.0) * ppp).round() as i32;
            cat_px - (180.0 * ppp).round() as i32
        } else {
            wa_right - (778.0 * ppp).round() as i32
        };
        let ground_py = wa_bottom - ((6.0 + 24.0) * ppp).round() as i32;
        let oy = ground_py - (WORLD_GROUND_Y * ppp).round() as i32;
        (ox, oy)
    };

    let cat_px_x = origin_x + (world_cat_x * ppp).round() as i32;
    let clamped_cat_x = clamp_sym(cat_px_x, wa_left + fur_half_w, wa_right - fur_half_w);
    origin_x += clamped_cat_x - cat_px_x;

    let ground_px_y = origin_y + (WORLD_GROUND_Y * ppp).round() as i32;
    let clamped_ground_y = clamp_sym(ground_px_y, wa_top + fur_top, wa_bottom - fur_bot);
    origin_y += clamped_ground_y - ground_px_y;

    let raw_hwnd_x = origin_x + (vp.cam_x * ppp).round() as i32;
    let raw_hwnd_y = origin_y + (vp.cam_y * ppp).round() as i32;
    let hwnd_x = clamp_sym(raw_hwnd_x, wa_left, wa_right - w_px);
    let hwnd_y = clamp_sym(raw_hwnd_y, wa_top, wa_bottom - h_px);

    vp.cam_x = (hwnd_x - origin_x) as f32 / ppp;
    vp.cam_y = (hwnd_y - origin_y) as f32 / ppp;

    (
        [origin_x as f32, origin_y as f32],
        vp,
        (hwnd_x, hwnd_y, w_px, h_px),
    )
}

/// 拖拽松手落回桌面时：允许进宝毛发紧贴屏幕四边/四角（`±90pt` 半宽、`204pt` 耳尖、`6pt` 脚垫）端坐，
/// 并在自由模式下自动把散步走廊 `[140..660]` 向屏幕内侧对齐，使后续散步自然朝屏幕内侧溜达而不撞边框。
#[allow(clippy::too_many_arguments)]
pub fn reanchor_after_desktop_drag(
    dragged_hwnd_pos: (i32, i32),
    drag_vp: StageViewport,
    cat_stage_x: f32,
    compact: bool,
    can_relocate_x: bool,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> ([f32; 2], Option<f64>) {
    let ppp = ppp.clamp(0.25, 4.0);
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;
    let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
    let world_cat_x = cat_stage_x + base_ox;

    let fur_half_w = (90.0 * ppp).round() as i32;
    let fur_top = (204.0 * ppp).round() as i32;
    let fur_bot = (6.0 * ppp).round() as i32;

    let raw_cat_x = dragged_hwnd_pos.0 + ((world_cat_x - drag_vp.cam_x) * ppp).round() as i32;
    let raw_ground_y = dragged_hwnd_pos.1 + ((WORLD_GROUND_Y - drag_vp.cam_y) * ppp).round() as i32;

    let cat_px_x = clamp_sym(raw_cat_x, wa_left + fur_half_w, wa_right - fur_half_w);
    let ground_px_y = clamp_sym(raw_ground_y, wa_top + fur_top, wa_bottom - fur_bot);
    let origin_y = ground_px_y - (WORLD_GROUND_Y * ppp).round() as i32;

    if compact || !can_relocate_x {
        let origin_x = cat_px_x - (world_cat_x * ppp).round() as i32;
        return ([origin_x as f32, origin_y as f32], None);
    }

    let cur_origin_x = cat_px_x - (cat_stage_x * ppp).round() as i32;
    let min_origin_x = (wa_left + fur_half_w) - (140.0 * ppp).round() as i32;
    let max_origin_x = (wa_right - fur_half_w) - (660.0 * ppp).round() as i32;
    let corridor_origin_x = clamp_sym(cur_origin_x, min_origin_x, max_origin_x);
    let desired_bx = ((cat_px_x - corridor_origin_x) as f32 / ppp).clamp(140.0, 660.0);
    let final_origin_x = cat_px_x - (desired_bx * ppp).round() as i32;
    let relocated = if (desired_bx - cat_stage_x).abs() > 0.5 {
        Some(desired_bx as f64)
    } else {
        None
    };
    ([final_origin_x as f32, origin_y as f32], relocated)
}

/// The full pet and its grab point share the existing transparent peek window while held.
#[derive(Clone, Copy, Debug)]
pub struct EdgeCarryPose {
    pub sprite: Rect,
    pub visible: Rect,
    grip: Pos2,
}

impl EdgeCarryPose {
    pub fn new(canvas: Rect, mask: &AlphaMask128, face_u: f32) -> Self {
        let (u0, v0, u1, v1) = mask.opaque_bounds_uv().unwrap_or((0.15, 0.17, 0.85, 0.95));
        let uv = Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1));
        let side = 320.0_f32
            .min((canvas.width() - 16.0) / uv.width())
            .min((canvas.height() - 32.0) / uv.height());
        let sprite = Rect::from_min_size(
            canvas.center() - uv.center().to_vec2() * side,
            Vec2::splat(side),
        );
        let visible = Rect::from_min_max(
            sprite.min + uv.min.to_vec2() * side,
            sprite.min + uv.max.to_vec2() * side,
        );
        let grip = Pos2::new(
            (sprite.left() + face_u * side).clamp(visible.left(), visible.right()),
            visible.top() + visible.height() * 0.30,
        );
        Self {
            sprite,
            visible,
            grip,
        }
    }

    pub fn window_origin(self, cursor: (i32, i32), ppp: f32) -> (i32, i32) {
        (
            cursor.0 - (self.grip.x * ppp).round() as i32,
            cursor.1 - (self.grip.y * ppp).round() as i32,
        )
    }

    pub fn drop_viewport(
        self,
        cat_stage_x: f32,
        compact: bool,
        width: f32,
        height: f32,
    ) -> StageViewport {
        let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
        StageViewport {
            cam_x: cat_stage_x + base_ox - self.sprite.center().x,
            cam_y: WORLD_GROUND_Y - (self.sprite.top() + self.sprite.height() * 300.0 / 320.0),
            width,
            height,
        }
    }
}

/// Use the target display's DPI so the release zone is independent of the pet's zoom.
pub fn classify_drag_edge_preview(
    cursor_px: (i32, i32),
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    current_dock: Option<EdgeDock>,
    auto_dock: bool,
) -> Option<DragEdgePreview> {
    let ppp = ppp.clamp(0.25, 4.0);
    let (wa_left, _wa_top, wa_right, wa_bottom) = work_area;
    let side_snap = (14.0 * ppp).round() as i32;
    let bottom_snap = (8.0 * ppp).round() as i32;

    let d_left = (cursor_px.0 - wa_left).max(0);
    let d_right = (wa_right - cursor_px.0).max(0);
    let d_bottom = (wa_bottom - cursor_px.1).max(0);

    let mut best: Option<(i32, EdgeDock)> = None;
    if d_left <= side_snap {
        best = Some((d_left, EdgeDock::Left));
    }
    if d_right <= side_snap && best.is_none_or(|(d, _)| d_right < d) {
        best = Some((d_right, EdgeDock::Right));
    }
    if d_bottom <= bottom_snap && best.is_none_or(|(d, _)| d_bottom < d) {
        best = Some((d_bottom, EdgeDock::Bottom));
    }
    let snapped = best.map(|(_, e)| e);

    match current_dock {
        None => {
            if auto_dock {
                snapped.map(DragEdgePreview::Dock)
            } else {
                None
            }
        }
        Some(cur) => {
            if let Some(other) = snapped {
                if other != cur {
                    return Some(DragEdgePreview::Dock(other));
                }
            }
            let dist_from_cur = match cur {
                EdgeDock::Left => cursor_px.0 - wa_left,
                EdgeDock::Right => wa_right - cursor_px.0,
                EdgeDock::Bottom => wa_bottom - cursor_px.1,
            };
            if dist_from_cur > (76.0 * ppp).round() as i32 {
                Some(DragEdgePreview::UndockToDesktop)
            } else {
                None
            }
        }
    }
}

/// 按当前显示器工作区与缩放倍率（`stage_scale × OS DPI`）安全钳制舞台窗口左上角物理像素坐标，
/// 允许透明留白边缘适度贴边，但保证进宝可见躯干在任意多屏幕（含负坐标副屏）与 `40%..125%` 缩放下绝不跑出工作区。
#[allow(clippy::too_many_arguments)]
pub fn clamp_stage_rect_to_work_area(
    x: i32,
    y: i32,
    _w: i32,
    _h: i32,
    compact: bool,
    ppp: f32,
    wa_left: i32,
    wa_top: i32,
    wa_right: i32,
    wa_bottom: i32,
) -> (i32, i32) {
    let ppp = ppp.clamp(0.25, 4.0);
    let wa_w = (wa_right - wa_left).max(1);
    let (mut keep_l, mut keep_r) = if compact {
        ((90.0 * ppp).round() as i32, (270.0 * ppp).round() as i32)
    } else {
        ((310.0 * ppp).round() as i32, (490.0 * ppp).round() as i32)
    };
    if keep_r - keep_l > wa_w {
        let center_pt = if compact { 180.0 } else { 400.0 };
        let half = (wa_w / 2).max(1);
        let c_px = (center_pt * ppp).round() as i32;
        keep_l = c_px - half;
        keep_r = c_px + half;
    }
    let keep_t = (222.0 * ppp).round() as i32;
    let keep_b = (432.0 * ppp).round() as i32;

    let min_x = wa_left - keep_l;
    let max_x = wa_right - keep_r;
    let clamped_x = if min_x <= max_x {
        x.clamp(min_x, max_x)
    } else {
        (min_x + max_x) / 2
    };

    let min_y = wa_top - keep_t;
    let max_y = wa_bottom - keep_b;
    let clamped_y = if min_y <= max_y {
        y.clamp(min_y, max_y)
    } else {
        (min_y + max_y) / 2
    };

    (clamped_x, clamped_y)
}

/// 松手时的贴边或回到桌面判定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragEdgePreview {
    Dock(EdgeDock),
    UndockToDesktop,
}

/// 贴边形态共用的正逆变换，用于绘制、轮廓命中与抚摸。
#[derive(Clone, Copy, Debug)]
pub struct PeekTransform {
    pub dock: EdgeDock,
    pub quad_size: f32,
    pub pivot_uv: (f32, f32),
    pub anchor_win: Pos2,
    pub angle_rad: f32,
    pub mirror_u: bool,
}

impl PeekTransform {
    pub fn new(
        dock: EdgeDock,
        stage_w: f32,
        stage_h: f32,
        along_pt: Option<f32>,
        lean: f32,
        life_time: f32,
    ) -> Self {
        let lean_pos = lean.clamp(0.0, 1.0);
        let bob = (life_time * 1.35).sin() * 0.65;
        let inset = 44.0 + lean_pos * 5.0;
        let default_side = if stage_h >= 400.0 {
            PEEK_DEFAULT_ALONG_SIDE
        } else {
            (stage_h * 0.54).round()
        };
        let default_bot = (stage_w * 0.5).round();
        let (anchor_win, angle_deg, mirror_u) = match dock {
            EdgeDock::Right => {
                let along = along_pt
                    .unwrap_or(default_side)
                    .clamp(96.0, (stage_h - 88.0).max(96.0));
                (
                    Pos2::new(stage_w - inset, along + bob),
                    -2.5 - lean_pos * 3.5,
                    false,
                )
            }
            EdgeDock::Left => {
                let along = along_pt
                    .unwrap_or(default_side)
                    .clamp(96.0, (stage_h - 88.0).max(96.0));
                (Pos2::new(inset, along + bob), 2.5 + lean_pos * 3.5, true)
            }
            EdgeDock::Bottom => {
                let along = along_pt
                    .unwrap_or(default_bot)
                    .clamp(96.0, (stage_w - 96.0).max(96.0));
                (Pos2::new(along, stage_h - inset + bob), 0.0, false)
            }
        };
        Self {
            dock,
            quad_size: 126.0 + lean_pos * 6.0,
            pivot_uv: (0.50, 0.63),
            anchor_win,
            angle_rad: angle_deg.to_radians(),
            mirror_u,
        }
    }

    #[inline]
    pub fn uv_to_window(&self, u: f32, v: f32) -> Pos2 {
        let mu = if self.mirror_u { 1.0 - u } else { u };
        let pu = if self.mirror_u {
            1.0 - self.pivot_uv.0
        } else {
            self.pivot_uv.0
        };
        let dx = (mu - pu) * self.quad_size;
        let dy = (v - self.pivot_uv.1) * self.quad_size;
        let (s, c) = self.angle_rad.sin_cos();
        Pos2::new(
            self.anchor_win.x + dx * c - dy * s,
            self.anchor_win.y + dx * s + dy * c,
        )
    }

    #[inline]
    pub fn window_to_uv(&self, wx: f32, wy: f32) -> (f32, f32) {
        let rx = wx - self.anchor_win.x;
        let ry = wy - self.anchor_win.y;
        let (s, c) = self.angle_rad.sin_cos();
        let dx = rx * c + ry * s;
        let dy = -rx * s + ry * c;
        let pu = if self.mirror_u {
            1.0 - self.pivot_uv.0
        } else {
            self.pivot_uv.0
        };
        let mu = pu + dx / self.quad_size;
        let v = self.pivot_uv.1 + dy / self.quad_size;
        let u = if self.mirror_u { 1.0 - mu } else { mu };
        (u, v)
    }

    #[inline]
    pub fn window_to_stage(&self, wx: f32, wy: f32, bx: f64, by: f64) -> [f64; 2] {
        let (u, v) = self.window_to_uv(wx, wy);
        [
            (bx - 160.0) + (u as f64) * 320.0,
            (by - 300.0) + (v as f64) * 320.0,
        ]
    }

    #[inline]
    pub fn stage_to_window(&self, sx: f64, sy: f64, bx: f64, by: f64) -> Pos2 {
        let u = ((sx - (bx - 160.0)) / 320.0) as f32;
        let v = ((sy - (by - 300.0)) / 320.0) as f32;
        self.uv_to_window(u, v)
    }

    /// 返回保持正向绕序的四个几何顶点及其对应纹理 UV `[(pos, uv); 4]`。
    pub fn quad_vertices(&self) -> [(Pos2, Pos2); 4] {
        let corners_g = [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        corners_g.map(|(gx, gy)| {
            let tex_u = if self.mirror_u { 1.0 - gx } else { gx };
            (self.uv_to_window(tex_u, gy), Pos2::new(tex_u, gy))
        })
    }

    /// 计算旋转四边形裁剪到窗口 `[0..stage_w] x [0..stage_h]` 后的包围盒。
    pub fn clamped_window_bounds(&self, stage_w: f32, stage_h: f32) -> Rect {
        let verts = self.quad_vertices();
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (p, _) in verts {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let stage_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h));
        Rect::from_min_max(Pos2::new(min_x, min_y), Pos2::new(max_x, max_y)).intersect(stage_rect)
    }
}

#[cfg(test)]
mod carried_surface_tests {
    use super::*;

    #[test]
    fn sustained_drag_reuses_the_surface_and_release_shrinks_it() {
        let area = (-3840, -540, 1920, 1080);
        for ppp in [0.6, 1.0, 1.25, 1.5] {
            let place = |distance: f32, size| resolve_desktop_placement_with_surface(
                Some([-1420.0, -365.0]), 180.0, true, 1.0, false,
                Some(Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(distance, 445.0))),
                ppp, area, size,
            );
            let (_, _, (_, _, width, height)) = place(500.0, None);
            let mut actual = [width, height];
            let mut changes = 0;
            for offset in 1..=300 {
                let (origin, vp, (x, y, w, h)) = place(500.0 + offset as f32 / ppp, Some(actual));
                changes += usize::from(actual != [w, h]);
                let event_x = origin[0] + (500.0 * ppp) + offset as f32;
                assert!(x as f32 <= event_x && event_x <= (x + w) as f32);
                assert!((x as f32 - origin[0] - vp.cam_x * ppp).abs() < 0.01);
                assert!((y as f32 - origin[1] - vp.cam_y * ppp).abs() < 0.01);
                assert!(w < 1800 && h < 900);
                actual = [w, h];
            }
            assert!(changes <= 4, "surface resized {changes} times");
            let (_, _, (_, _, held, _)) = place(500.0, Some(actual));
            assert_eq!(held, actual[0]);
            assert_eq!(place(500.0, None).2.2, width);
        }
    }
}
