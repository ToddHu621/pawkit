//! 猫旁、顶部与悬停百宝袋的定位策略。

use super::geometry::{clamp_sym, StageViewport, WORLD_GROUND_Y};
use super::monitors::MonitorWorkArea;
use eframe::egui::{Pos2, Rect, Vec2};

/// 猫旁模式下猫爪面板的优先放置方向（右 -> 左 -> 上）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PawPanelPlacement {
    Right,
    Left,
    Above,
}

/// 猫旁模式下猫爪、音乐短栏与展开面板在世界坐标系中的无裁剪布局结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesktopPawLayout {
    pub paw_side: PawPanelPlacement,
    pub panel_placement: PawPanelPlacement,
    pub paw_center_world: Pos2,
    pub music_bar_rect_world: Rect,
    pub panel_rect_world: Rect,
}

impl DesktopPawLayout {
    /// 计算扩展视口所需的额外世界包围盒（仅包含实际可见的猫爪/短栏/展开面板）。
    pub fn extra_world_bounds(
        &self,
        show_paw: bool,
        show_music_bar: bool,
        panel_open: bool,
    ) -> Option<Rect> {
        self.extra_world_bounds_with_bubble(show_paw, show_music_bar, panel_open, 0.0, false, None)
    }

    /// 计算扩展视口所需的额外世界包围盒；当气泡与展开面板同时出现时，为气泡预留独立避让空间，防止被压到面板上。
    pub fn extra_world_bounds_with_bubble(
        &self,
        show_paw: bool,
        show_music_bar: bool,
        panel_open: bool,
        anchor_world_cat_x: f32,
        has_bubble: bool,
        wa_world_rect: Option<Rect>,
    ) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        let mut merge = |item: Rect| {
            r = Some(match r {
                Some(acc) => acc.union(item),
                None => item,
            });
        };
        if show_paw {
            merge(Rect::from_center_size(
                self.paw_center_world,
                Vec2::new(42.0, 40.0),
            ));
        }
        if show_music_bar && self.music_bar_rect_world.width() > 0.0 {
            merge(self.music_bar_rect_world);
        }
        if panel_open && self.panel_rect_world.width() > 0.0 {
            merge(self.panel_rect_world);
            if has_bubble {
                let sky_top = match self.panel_placement {
                    PawPanelPlacement::Above => (self.panel_rect_world.min.y - 104.0).min(0.0),
                    _ => (WORLD_GROUND_Y - 360.0).min(self.panel_rect_world.min.y - 40.0),
                };
                let (bx_min, bx_max) = match self.panel_placement {
                    PawPanelPlacement::Right => (
                        anchor_world_cat_x - 240.0,
                        self.panel_rect_world.min.x - 4.0,
                    ),
                    PawPanelPlacement::Left => (
                        self.panel_rect_world.max.x + 4.0,
                        anchor_world_cat_x + 240.0,
                    ),
                    PawPanelPlacement::Above => {
                        (anchor_world_cat_x - 190.0, anchor_world_cat_x + 190.0)
                    }
                };
                let mut bubble_room = Rect::from_min_max(
                    Pos2::new(bx_min.min(bx_max - 120.0), sky_top),
                    Pos2::new(bx_max.max(bx_min + 120.0), WORLD_GROUND_Y - 190.0),
                );
                if let Some(wa_r) = wa_world_rect {
                    bubble_room = bubble_room.intersect(wa_r.shrink(4.0));
                }
                if bubble_room.is_positive() {
                    merge(bubble_room);
                }
            }
        }
        r
    }
}

/// 按与 `resolve_desktop_placement_with_extra` 完全一致的夹紧规则计算进宝在当前工作区的屏幕物理坐标 `(cat_px_x, ground_px_y)`，
/// 支持负坐标副屏及任意 `0.40..=1.25` 缩放倍率。
pub fn resolved_cat_screen_anchor(
    saved_origin: Option<[f32; 2]>,
    world_cat_x: f32,
    compact: bool,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> (i32, i32) {
    let ppp = ppp.clamp(0.25, 4.0);
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;
    let fur_half_w = (90.0 * ppp).round() as i32;
    let fur_top = (204.0 * ppp).round() as i32;
    let fur_bot = (6.0 * ppp).round() as i32;

    let (origin_x, origin_y) = if let Some([sx, sy]) = saved_origin {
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

    let cat_px_x = clamp_sym(
        origin_x + (world_cat_x * ppp).round() as i32,
        wa_left + fur_half_w,
        wa_right - fur_half_w,
    );
    let ground_px_y = clamp_sym(
        origin_y + (WORLD_GROUND_Y * ppp).round() as i32,
        wa_top + fur_top,
        wa_bottom - fur_bot,
    );
    (cat_px_x, ground_px_y)
}

/// 解析猫旁模式下猫爪、精简音乐栏与展开面板在显示器工作区内的安全布局（右侧 -> 左侧 -> 上方回退）。
/// 严格保证展开面板在任意屏幕边角/负坐标副屏/高或低缩放下均不重叠进宝躯干且不出界。
#[allow(clippy::too_many_arguments)]
pub fn resolve_desktop_paw_layout(
    anchor_world_cat_x: f32,
    cat_screen_x_px: i32,
    cat_screen_ground_y_px: i32,
    ui_scale: f32,
    panel_open: bool,
    panel_size_pt: Vec2,
    music_bar_visible: bool,
    music_bar_size_pt: Vec2,
    ppp: f32,
    work_area: (i32, i32, i32, i32),
) -> DesktopPawLayout {
    let ppp = ppp.clamp(0.25, 4.0);
    let _ = ui_scale;
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;

    let wa_left_w = anchor_world_cat_x - (cat_screen_x_px - wa_left) as f32 / ppp;
    let wa_right_w = anchor_world_cat_x + (wa_right - cat_screen_x_px) as f32 / ppp;
    let wa_top_w = WORLD_GROUND_Y - (cat_screen_ground_y_px - wa_top) as f32 / ppp;
    let wa_bottom_w = WORLD_GROUND_Y + (wa_bottom - cat_screen_ground_y_px) as f32 / ppp;

    let _ = ui_scale;
    // 进宝 FrontSit 右侧蜷尾延伸至 ~+90pt，猫爪软垫中心外移至 +108pt（右）/ -92pt（左），彻底避开尾巴与爪垫
    let paw_right_offset = 108.0;
    let paw_left_offset = 92.0;
    // Reserve the side room for moving poses before the tail or hind legs extend into it.
    let beside_room = StageViewport::BESIDE_PAW_HALF_SPAN;
    let paw_side = if wa_right_w - anchor_world_cat_x < beside_room
        && anchor_world_cat_x - wa_left_w >= beside_room
    {
        PawPanelPlacement::Left
    } else {
        PawPanelPlacement::Right
    };
    let paw_x = match paw_side {
        PawPanelPlacement::Right => (anchor_world_cat_x + paw_right_offset).min(wa_right_w - 24.0),
        _ => (anchor_world_cat_x - paw_left_offset).max(wa_left_w + 24.0),
    };
    let paw_y_lo = wa_top_w + 22.0;
    let paw_y_hi = (wa_bottom_w - 22.0).max(paw_y_lo);
    let paw_y = (WORLD_GROUND_Y - 18.0).clamp(paw_y_lo, paw_y_hi);
    let paw_center_world = Pos2::new(paw_x, paw_y);

    let min_right_x = if paw_side == PawPanelPlacement::Right {
        anchor_world_cat_x + 132.0
    } else {
        anchor_world_cat_x + 98.0
    };
    let max_left_x = if paw_side == PawPanelPlacement::Left {
        anchor_world_cat_x - 116.0
    } else {
        anchor_world_cat_x - 94.0
    };
    let max_above_y = WORLD_GROUND_Y - 200.0;

    let avail_right = (wa_right_w - 6.0 - min_right_x).max(0.0);
    let avail_left = (max_left_x - (wa_left_w + 6.0)).max(0.0);
    let avail_above = (max_above_y - (wa_top_w + 6.0)).max(0.0);

    let clamp_world_rect = |mut min_x: f32, mut min_y: f32, w: f32, h: f32| -> Rect {
        let max_w = (wa_right_w - wa_left_w - 12.0).max(160.0);
        let max_h = (wa_bottom_w - wa_top_w - 12.0).max(120.0);
        let cw = w.min(max_w);
        let ch = h.min(max_h);
        min_x = min_x.clamp(
            wa_left_w + 6.0,
            (wa_right_w - cw - 6.0).max(wa_left_w + 6.0),
        );
        min_y = min_y.clamp(wa_top_w + 6.0, (wa_bottom_w - ch - 6.0).max(wa_top_w + 6.0));
        Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(cw, ch))
    };

    let music_bar_rect_world = if music_bar_visible && !panel_open {
        let mw = music_bar_size_pt.x.max(120.0);
        let mh = music_bar_size_pt.y.max(26.0);
        if avail_right >= mw + 14.0 {
            clamp_world_rect((paw_x + 24.0).max(min_right_x), paw_y - mh * 0.5, mw, mh)
        } else if avail_left >= mw + 14.0 {
            clamp_world_rect(
                (paw_x - 24.0 - mw).min(max_left_x - mw),
                paw_y - mh * 0.5,
                mw,
                mh,
            )
        } else {
            clamp_world_rect(
                paw_x - mw * 0.5,
                (paw_y - 24.0 - mh).min(max_above_y - mh),
                mw,
                mh,
            )
        }
    } else {
        Rect::NOTHING
    };

    let pw = panel_size_pt.x.max(220.0);
    let ph = panel_size_pt.y.max(130.0);
    let wa_w_usable = (wa_right_w - wa_left_w - 12.0).max(160.0);
    let wa_h_usable = (wa_bottom_w - wa_top_w - 12.0).max(120.0);

    let panel_placement = if avail_right >= pw + 6.0 {
        PawPanelPlacement::Right
    } else if avail_left >= pw + 6.0 {
        PawPanelPlacement::Left
    } else if avail_above >= ph + 6.0 {
        PawPanelPlacement::Above
    } else {
        let r_area = avail_right.min(pw) * wa_h_usable.min(ph);
        let l_area = avail_left.min(pw) * wa_h_usable.min(ph);
        let a_area = wa_w_usable.min(pw) * avail_above.min(ph);
        if avail_above >= 130.0 && a_area >= r_area && a_area >= l_area {
            PawPanelPlacement::Above
        } else if avail_left >= avail_right && avail_left >= 220.0 {
            PawPanelPlacement::Left
        } else if avail_right >= 220.0 {
            PawPanelPlacement::Right
        } else {
            PawPanelPlacement::Above
        }
    };

    let panel_rect_world = if panel_open {
        match panel_placement {
            PawPanelPlacement::Right => {
                let start_x = (paw_x + 26.0).max(min_right_x);
                let max_cw = (wa_right_w - 6.0 - start_x).max(180.0);
                let cw = pw.min(max_cw);
                let ch = ph.min(wa_h_usable);
                let min_y = (WORLD_GROUND_Y - ch + 8.0)
                    .clamp(wa_top_w + 6.0, (wa_bottom_w - ch - 6.0).max(wa_top_w + 6.0));
                Rect::from_min_size(Pos2::new(start_x, min_y), Vec2::new(cw, ch))
            }
            PawPanelPlacement::Left => {
                let end_x = (paw_x - 26.0).min(max_left_x);
                let max_cw = (end_x - (wa_left_w + 6.0)).max(180.0);
                let cw = pw.min(max_cw);
                let min_x = (end_x - cw).max(wa_left_w + 6.0);
                let ch = ph.min(wa_h_usable);
                let min_y = (WORLD_GROUND_Y - ch + 8.0)
                    .clamp(wa_top_w + 6.0, (wa_bottom_w - ch - 6.0).max(wa_top_w + 6.0));
                Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(cw, ch))
            }
            PawPanelPlacement::Above => {
                let cw = pw.min(wa_w_usable);
                let max_ch = avail_above.max(110.0);
                let ch = ph.min(max_ch);
                let min_x = (anchor_world_cat_x - cw * 0.5).clamp(
                    wa_left_w + 6.0,
                    (wa_right_w - cw - 6.0).max(wa_left_w + 6.0),
                );
                let min_y = (max_above_y - ch).max(wa_top_w + 6.0);
                Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(cw, ch))
            }
        }
    } else {
        Rect::NOTHING
    };

    DesktopPawLayout {
        paw_side,
        panel_placement,
        paw_center_world,
        music_bar_rect_world,
        panel_rect_world,
    }
}

/// 顶部固定 / 自由停留模式下悬浮百宝袋/音乐短栏/展开面板的跨显示器定位结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopFixedPlacement {
    pub resolved_monitor: usize,
    pub monitor_ppp: f32,
    pub work_area: (i32, i32, i32, i32),
    pub win_x_px: i32,
    pub win_y_px: i32,
    pub win_w_pt: f32,
    pub win_h_pt: f32,
    pub paw_center_x_in_win: f32,
    pub paw_center_y_in_win: f32,
    pub panel_opens_upward: bool,
    pub clamped_top_x: f32,
}

/// 顶部胶囊和面板共享同一块透明画布，悬停时无需调整 HWND。
/// 宽度预留 `564pt`（可完整容纳最宽 `520pt` 展开面板 + 两侧柔和阴影余量，并自动夹紧至屏幕工作区宽度）。
pub fn resolve_top_paw_canvas(
    paw_top_x: f32,
    monitor_idx: Option<usize>,
    monitors: &[MonitorWorkArea],
) -> TopFixedPlacement {
    resolve_top_paw_canvas_with_shape(paw_top_x, monitor_idx, monitors, false)
}

/// 按顶部形态（胶囊态 / 贴顶刘海态）解析透明共享画布布局：
/// - 胶囊态 (`is_notch == false`)：`win_w_pt = 564.0`，顶部留 `2pt` 悬浮间隙；
/// - 刘海态 (`is_notch == true`)：`win_w_pt = 604.0`（容纳最宽 `540pt` 展开面板 + 两侧外翻凹肩与柔和投影），
///   `win_y_px = wa_top`（0px 贴顶）。
pub fn resolve_top_paw_canvas_with_shape(
    paw_top_x: f32,
    monitor_idx: Option<usize>,
    monitors: &[MonitorWorkArea],
    is_notch: bool,
) -> TopFixedPlacement {
    resolve_top_paw_canvas_adaptive(paw_top_x, monitor_idx, monitors, is_notch, 0.0)
}

/// 按顶部形态与收起态胶囊期望宽度自适应解析透明共享画布布局：
/// - 当 `desired_capsule_w_pt` 不超过默认基线余量时，严格保持 `564.0pt`（胶囊态）/ `604.0pt`（刘海态）；
/// - 当开启多项胶囊组件或扩展时钟使收起态宽度超出基线时，自动加宽画布并安全夹紧至显示器工作区宽度。
pub fn resolve_top_paw_canvas_adaptive(
    paw_top_x: f32,
    monitor_idx: Option<usize>,
    monitors: &[MonitorWorkArea],
    is_notch: bool,
    desired_capsule_w_pt: f32,
) -> TopFixedPlacement {
    let base_w = if is_notch { 604.0_f32 } else { 564.0_f32 };
    let margin_w = if is_notch { 48.0_f32 } else { 16.0_f32 };
    let desired = if desired_capsule_w_pt.is_finite() {
        desired_capsule_w_pt.max(0.0_f32)
    } else {
        0.0_f32
    };
    let canvas_w = base_w.max(desired + margin_w);
    let mut placement = resolve_top_fixed_placement(
        paw_top_x,
        monitor_idx,
        monitors,
        canvas_w,
        44.0,
        true,
        canvas_w,
        340.0,
        None,
    );
    if is_notch {
        placement.win_y_px = placement.work_area.1;
    }
    placement
}

/// 解析顶部固定模式在多显示器上的安全位置（目标显示器断开时自动回退至主屏）。
#[allow(clippy::too_many_arguments)]
pub fn resolve_top_fixed_placement(
    paw_top_x: f32,
    monitor_idx: Option<usize>,
    monitors: &[MonitorWorkArea],
    strip_w_pt: f32,
    strip_h_pt: f32,
    panel_open: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
) -> TopFixedPlacement {
    let fallback_mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    };
    let primary_idx = monitors.iter().position(|m| m.primary).unwrap_or(0);
    let resolved_idx = match monitor_idx {
        Some(idx) if idx < monitors.len() => idx,
        _ => primary_idx.min(monitors.len().saturating_sub(1)),
    };
    let mon = monitors.get(resolved_idx).copied().unwrap_or(fallback_mon);
    let (wa_left, wa_top, wa_right, wa_bottom) = mon.work_area;
    let ppp = ppp_override
        .unwrap_or_else(|| (mon.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0))
        .clamp(0.25, 4.0);
    let wa_w_pt = ((wa_right - wa_left).max(1) as f32) / ppp;
    let wa_h_pt = ((wa_bottom - wa_top).max(1) as f32) / ppp;

    let clamped_top_x = if paw_top_x.is_finite() {
        paw_top_x.clamp(0.03, 0.97)
    } else {
        0.5
    };
    let win_w_pt = if panel_open {
        strip_w_pt.max(panel_w_pt).max(372.0)
    } else {
        strip_w_pt.max(252.0)
    }
    .min((wa_w_pt - 8.0).max(252.0));
    let win_h_pt = if panel_open {
        (strip_h_pt.max(42.0) + panel_h_pt + 10.0).min((wa_h_pt - 8.0).max(44.0))
    } else {
        strip_h_pt.max(42.0)
    };

    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let paw_screen_x = wa_left + ((wa_right - wa_left) as f32 * clamped_top_x).round() as i32;
    let raw_x = paw_screen_x - win_w_px / 2;
    let win_x_px = clamp_sym(raw_x, wa_left, (wa_right - win_w_px).max(wa_left));
    let win_y_px = wa_top + (2.0 * ppp).round() as i32;
    let paw_center_x_in_win =
        ((paw_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area: mon.work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win: 21.0,
        panel_opens_upward: false,
        clamped_top_x,
    }
}

/// The stored free position is clamped identically for drawing the orb and for paw contact.
pub(crate) fn free_paw_center(rel: [f32; 2], width: f32, height: f32) -> Pos2 {
    Pos2::new(
        (rel[0].clamp(0.02, 0.98) * width).clamp(24.0, (width - 24.0).max(24.0)),
        (rel[1].clamp(0.04, 0.96) * height).clamp(24.0, (height - 24.0).max(24.0)),
    )
}

/// 解析桌面自由停留、拖动或飞行过程中的悬浮百宝袋视口位置（支持跨屏回退与上下自动翻面展开面板）。
#[allow(clippy::too_many_arguments)]
pub fn resolve_free_stay_placement(
    rel_pos: [f32; 2],
    monitor_idx: Option<usize>,
    override_screen_center_px: Option<(i32, i32)>,
    monitors: &[MonitorWorkArea],
    paw_strip_w_pt: f32,
    strip_h_pt: f32,
    panel_open: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
) -> TopFixedPlacement {
    let fallback_mon = MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    };
    let resolved_mon = if let Some((px, py)) = override_screen_center_px {
        crate::shell::paw_physics::monitor_for_screen_px(monitors, px, py)
    } else {
        let primary_idx = monitors.iter().position(|m| m.primary).unwrap_or(0);
        let idx = match monitor_idx {
            Some(i) if i < monitors.len() => i,
            _ => primary_idx.min(monitors.len().saturating_sub(1)),
        };
        monitors.get(idx).copied().unwrap_or(fallback_mon)
    };

    let (wa_left, wa_top, wa_right, wa_bottom) = resolved_mon.work_area;
    let ppp = ppp_override
        .unwrap_or_else(|| (resolved_mon.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0))
        .clamp(0.25, 4.0);
    let wa_w_pt = ((wa_right - wa_left).max(1) as f32) / ppp;
    let wa_h_pt = ((wa_bottom - wa_top).max(1) as f32) / ppp;

    let (paw_x_pt, paw_y_pt) = if let Some((px, py)) = override_screen_center_px {
        (
            ((px - wa_left) as f32 / ppp).clamp(24.0, (wa_w_pt - 24.0).max(24.0)),
            ((py - wa_top) as f32 / ppp).clamp(24.0, (wa_h_pt - 24.0).max(24.0)),
        )
    } else {
        let center = free_paw_center(rel_pos, wa_w_pt, wa_h_pt);
        (center.x, center.y)
    };

    let win_w_pt = if panel_open {
        paw_strip_w_pt.max(panel_w_pt).max(320.0)
    } else {
        paw_strip_w_pt.max(48.0)
    }
    .min((wa_w_pt - 8.0).max(48.0));

    let space_below = wa_h_pt - paw_y_pt - 24.0;
    let space_above = paw_y_pt - 24.0;
    let opens_upward = panel_open && space_below < panel_h_pt + 8.0 && space_above > space_below;
    let win_h_pt = if panel_open {
        (strip_h_pt.max(48.0) + panel_h_pt + 12.0).min((wa_h_pt - 8.0).max(48.0))
    } else {
        strip_h_pt.max(48.0)
    };

    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_h_px = (win_h_pt * ppp).round().max(1.0) as i32;
    let paw_screen_x = wa_left + (paw_x_pt * ppp).round() as i32;
    let paw_screen_y = wa_top + (paw_y_pt * ppp).round() as i32;

    let raw_win_x = paw_screen_x - win_w_px / 2;
    let win_x_px = clamp_sym(raw_win_x, wa_left, (wa_right - win_w_px).max(wa_left));

    let paw_target_in_win_y = if opens_upward {
        (win_h_pt - 24.0).max(24.0)
    } else {
        24.0
    };
    let raw_win_y = paw_screen_y - (paw_target_in_win_y * ppp).round() as i32;
    let win_y_px = clamp_sym(raw_win_y, wa_top, (wa_bottom - win_h_px).max(wa_top));

    let paw_center_x_in_win =
        ((paw_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));
    let paw_center_y_in_win =
        ((paw_screen_y - win_y_px) as f32 / ppp).clamp(22.0, (win_h_pt - 22.0).max(22.0));

    TopFixedPlacement {
        resolved_monitor: resolved_mon.index,
        monitor_ppp: ppp,
        work_area: resolved_mon.work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win,
        panel_opens_upward: opens_upward,
        clamped_top_x: (paw_x_pt / wa_w_pt.max(1.0)).clamp(0.03, 0.97),
    }
}

#[cfg(test)]
mod tests {
    use super::super::geometry::{resolve_desktop_placement, resolve_desktop_placement_with_extra};
    use super::*;

    #[test]
    fn desktop_paw_layout_avoids_edges_and_keeps_cat_unmoved() {
        let wa = (0, 0, 1920, 1040);
        // 1. Default bottom-right placement: right side has ~28pt, left has >1700pt => chooses Left
        let cat_x_right = 1920 - 118;
        let ground_y = 1040 - 30;
        let layout = resolve_desktop_paw_layout(
            180.0,
            cat_x_right,
            ground_y,
            1.0,
            true,
            Vec2::new(320.0, 210.0),
            false,
            Vec2::ZERO,
            1.0,
            wa,
        );
        assert_eq!(layout.panel_placement, PawPanelPlacement::Left);
        assert!(layout.panel_rect_world.width() >= 300.0);

        // 2. Left corner placement: left has ~28pt, right has >1700pt => chooses Right
        let layout_l = resolve_desktop_paw_layout(
            180.0,
            118,
            ground_y,
            1.0,
            true,
            Vec2::new(320.0, 210.0),
            false,
            Vec2::ZERO,
            1.0,
            wa,
        );
        assert_eq!(layout_l.panel_placement, PawPanelPlacement::Right);

        // 3. Narrow monitor where neither left nor right fits 320pt => falls back Above
        let narrow_wa = (0, 0, 520, 900);
        let layout_n = resolve_desktop_paw_layout(
            180.0,
            260,
            870,
            1.0,
            true,
            Vec2::new(320.0, 210.0),
            false,
            Vec2::ZERO,
            1.0,
            narrow_wa,
        );
        assert_eq!(layout_n.panel_placement, PawPanelPlacement::Above);

        // 4. Expanded viewport keeps cat's screen pixel position identical to collapsed tight viewport
        let (orig_c, vp_c, rect_c) =
            resolve_desktop_placement(None, 140.0, true, 1.0, false, 1.25, wa);
        let extra = layout.extra_world_bounds(true, false, true);
        let (orig_e, vp_e, rect_e) = resolve_desktop_placement_with_extra(
            Some(orig_c),
            140.0,
            true,
            1.0,
            false,
            extra,
            1.25,
            wa,
        );
        assert_eq!(orig_c, orig_e);
        assert!(rect_e.0 >= wa.0 && rect_e.0 + rect_e.2 <= wa.2);
        assert!(rect_e.1 >= wa.1 && rect_e.1 + rect_e.3 <= wa.3);
        let cat_win_c = 180.0 - vp_c.cam_x;
        let cat_win_e = 180.0 - vp_e.cam_x;
        let cat_scr_c = rect_c.0 as f32 + cat_win_c * 1.25;
        let cat_scr_e = rect_e.0 as f32 + cat_win_e * 1.25;
        assert!((cat_scr_c - cat_scr_e).abs() < 1.5);
    }

    #[test]
    fn top_fixed_placement_clamps_and_falls_back_on_disconnected_monitor() {
        let monitors = vec![
            MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 125,
                primary: true,
            },
            MonitorWorkArea {
                index: 1,
                work_area: (1920, 0, 3840, 1080),
                scale_factor_x100: 150,
                primary: false,
            },
        ];
        let p_sec = resolve_top_fixed_placement(
            0.5,
            Some(1),
            &monitors,
            240.0,
            40.0,
            true,
            328.0,
            210.0,
            None,
        );
        assert_eq!(p_sec.resolved_monitor, 1);
        assert!(p_sec.win_x_px >= 1920);
        assert!((p_sec.monitor_ppp - 1.5).abs() < 1e-4);

        // Monitor 1 disconnected -> fallback to primary monitor 0
        let p_fb = resolve_top_fixed_placement(
            0.96,
            Some(1),
            &monitors[..1],
            240.0,
            40.0,
            true,
            328.0,
            210.0,
            None,
        );
        assert_eq!(p_fb.resolved_monitor, 0);
        let w_px = (p_fb.win_w_pt * p_fb.monitor_ppp).round() as i32;
        assert!(p_fb.win_x_px >= 0 && p_fb.win_x_px + w_px <= 1920);

        let canvas = resolve_top_paw_canvas(0.5, Some(0), &monitors);
        assert_eq!(canvas.win_w_pt, 564.0);
        assert_eq!(canvas.win_h_pt, 394.0);
        assert_eq!(
            canvas,
            resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, false)
        );
        assert_eq!(canvas.win_y_px, (2.0 * canvas.monitor_ppp).round() as i32);

        let notch_canvas = resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, true);
        assert_eq!(notch_canvas.win_w_pt, 604.0);
        assert_eq!(notch_canvas.win_h_pt, 394.0);
        assert_eq!(notch_canvas.win_y_px, notch_canvas.work_area.1);
    }

    #[test]
    fn negative_monitor_65pct_and_cramped_body_non_overlap() {
        let neg_wa = (-2560, 0, 0, 1400);
        let full_pos = Some([-2539.0, 143.0]);
        let ppp = 0.65;
        let world_cat_x = 500.0;
        let (cat_sx, cat_sy) =
            resolved_cat_screen_anchor(full_pos, world_cat_x, false, ppp, neg_wa);
        let ui_s = crate::ui::theme::stage_ui_scale(0.65);
        let d_s = ui_s.min(1.18);
        let panel_sz = Vec2::new((322.0 * d_s).clamp(300.0, 340.0 * d_s), 218.0 * d_s);
        let layout = resolve_desktop_paw_layout(
            world_cat_x,
            cat_sx,
            cat_sy,
            ui_s,
            true,
            panel_sz,
            false,
            Vec2::ZERO,
            ppp,
            neg_wa,
        );
        let cat_body = Rect::from_min_max(
            Pos2::new(world_cat_x - 86.0, WORLD_GROUND_Y - 196.0),
            Pos2::new(world_cat_x + 86.0, WORLD_GROUND_Y + 6.0),
        );
        assert!(
            !layout.panel_rect_world.intersects(cat_body),
            "负坐标副屏 65% 下面板不应压住进宝: panel={:?}, body={:?}",
            layout.panel_rect_world,
            cat_body
        );

        let wa_left_w = world_cat_x - (cat_sx - neg_wa.0) as f32 / ppp;
        let wa_right_w = world_cat_x + (neg_wa.2 - cat_sx) as f32 / ppp;
        let wa_top_w = WORLD_GROUND_Y - (cat_sy - neg_wa.1) as f32 / ppp;
        let wa_bottom_w = WORLD_GROUND_Y + (neg_wa.3 - cat_sy) as f32 / ppp;
        let wa_r = Rect::from_min_max(
            Pos2::new(wa_left_w, wa_top_w),
            Pos2::new(wa_right_w, wa_bottom_w),
        );
        let extra_b =
            layout.extra_world_bounds_with_bubble(true, false, true, world_cat_x, true, Some(wa_r));
        let (_, vp, hwnd_rect) = resolve_desktop_placement_with_extra(
            full_pos,
            world_cat_x,
            false,
            0.65,
            true,
            extra_b,
            ppp,
            neg_wa,
        );
        assert!(hwnd_rect.0 >= neg_wa.0 && hwnd_rect.0 + hwnd_rect.2 <= neg_wa.2);
        assert!(hwnd_rect.1 >= neg_wa.1 && hwnd_rect.1 + hwnd_rect.3 <= neg_wa.3);
        assert!(vp.width >= 480.0);

        // Cramped work area where neither Right/Left/Above fits full 320x260: panel still never overlaps cat_body
        let cramped_wa = (0, 0, 560, 480);
        let layout_c = resolve_desktop_paw_layout(
            180.0,
            280,
            450,
            ui_s,
            true,
            panel_sz,
            false,
            Vec2::ZERO,
            1.0,
            cramped_wa,
        );
        let cat_body_c = Rect::from_min_max(
            Pos2::new(180.0 - 86.0, WORLD_GROUND_Y - 196.0),
            Pos2::new(180.0 + 86.0, WORLD_GROUND_Y + 6.0),
        );
        assert!(!layout_c.panel_rect_world.intersects(cat_body_c));

        // Verify FrontSit right tail (~+90pt) and paw cushion separation when cat has space on right
        let layout_tail = resolve_desktop_paw_layout(
            180.0,
            500,
            900,
            1.0,
            true,
            Vec2::new(322.0, 200.0),
            false,
            Vec2::ZERO,
            1.0,
            (0, 0, 1920, 1040),
        );
        assert_eq!(layout_tail.paw_side, PawPanelPlacement::Right);
        assert!(layout_tail.paw_center_world.x >= 180.0 + 108.0 - 0.1);
        assert!(layout_tail.panel_rect_world.min.x >= 180.0 + 132.0 - 0.1);
    }

    #[test]
    fn adaptive_top_paw_canvas_preserves_defaults_widens_and_clamps_to_work_area() {
        let monitors_1920 = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];

        // Normal/default widths keep exact 564pt / 604pt baseline
        for w in [0.0_f32, 110.0, 520.0, -32.0, f32::NAN] {
            let cap = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1920, false, w);
            assert_eq!(cap.win_w_pt, 564.0);
            assert_eq!(cap.win_y_px, 2);

            let notch = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1920, true, w);
            assert_eq!(notch.win_w_pt, 604.0);
            assert_eq!(notch.win_y_px, 0);
        }

        // Wide capsule (760pt) widens cleanly on a 1920px monitor with shape-appropriate margins
        let wide_cap = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1920, false, 760.0);
        assert_eq!(wide_cap.win_w_pt, 776.0);
        assert!(wide_cap.win_x_px >= 0 && wide_cap.win_x_px + 776 <= 1920);
        assert_eq!(wide_cap.win_y_px, 2);

        let wide_notch = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1920, true, 760.0);
        assert_eq!(wide_notch.win_w_pt, 808.0);
        assert!(wide_notch.win_x_px >= 0 && wide_notch.win_x_px + 808 <= 1920);
        assert_eq!(wide_notch.win_y_px, 0);

        // Narrow 1280px monitor clamps ultra-wide request cleanly inside work area
        let monitors_1280 = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1280, 760),
            scale_factor_x100: 100,
            primary: true,
        }];
        let clamped_cap =
            resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1280, false, 1400.0);
        assert_eq!(clamped_cap.win_w_pt, 1272.0);
        let cap_px = (clamped_cap.win_w_pt * clamped_cap.monitor_ppp).round() as i32;
        assert!(clamped_cap.win_x_px >= 0 && clamped_cap.win_x_px + cap_px <= 1280);

        let clamped_notch =
            resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1280, true, 1400.0);
        assert_eq!(clamped_notch.win_w_pt, 1272.0);
        assert_eq!(clamped_notch.win_y_px, 0);
        let notch_px = (clamped_notch.win_w_pt * clamped_notch.monitor_ppp).round() as i32;
        assert!(clamped_notch.win_x_px >= 0 && clamped_notch.win_x_px + notch_px <= 1280);

        // High-DPI 1280px monitor (125% -> 1024pt logical work area) clamps in logical pt
        let monitors_1280_hidpi = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1280, 760),
            scale_factor_x100: 125,
            primary: true,
        }];
        let clamped_hidpi =
            resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors_1280_hidpi, false, 1200.0);
        assert!((clamped_hidpi.win_w_pt - 1016.0).abs() < 0.01);
        let hidpi_px = (clamped_hidpi.win_w_pt * clamped_hidpi.monitor_ppp).round() as i32;
        assert!(clamped_hidpi.win_x_px >= 0 && clamped_hidpi.win_x_px + hidpi_px <= 1280);
    }

    #[test]
    fn desktop_paw_layout_survives_transient_tiny_work_area() {
        let tiny_wa = (0, 0, 16, 16);
        let layout = resolve_desktop_paw_layout(
            180.0,
            8,
            8,
            1.0,
            true,
            Vec2::new(320.0, 210.0),
            true,
            Vec2::new(160.0, 30.0),
            2.0,
            tiny_wa,
        );
        assert!(layout.paw_center_world.x.is_finite());
        assert!(layout.paw_center_world.y.is_finite());
    }
}
