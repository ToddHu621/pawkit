use super::super::geometry::clamp_sym;
use super::super::monitors::MonitorWorkArea;
use super::super::paw_layout::TopFixedPlacement;
use super::{
    ProbedTaskbarChildren, TaskbarDockSlot, TaskbarEdge, TaskbarGeometry, MIN_TASKBAR_EMBED_H_PT,
    MIN_TASKBAR_EMBED_W_PT,
};

/// 从已探测的多屏任务栏列表中匹配归属于指定显示器工作区的任务栏几何。
pub fn taskbar_for_monitor(
    taskbars: &[TaskbarGeometry],
    work_area: (i32, i32, i32, i32),
) -> Option<TaskbarGeometry> {
    taskbars
        .iter()
        .copied()
        .find(|tb| taskbar_belongs_to_monitor(tb, work_area))
}

#[inline]
fn clamped_taskbar_bands(tb: &TaskbarGeometry, ppp: f32) -> ((i32, i32), Option<(i32, i32)>) {
    let (tb_l, _, tb_r, _) = tb.taskbar_rect;
    let margin = (4.0 * ppp).round().max(4.0) as i32;
    let (lo, hi) = if tb_r - tb_l > margin * 2 {
        (tb_l + margin, tb_r - margin)
    } else {
        (tb_l, tb_r)
    };
    let primary_band = clamp_band(tb.free_band_x, lo, hi);
    let alt_band = tb.alt_free_band_x.map(|b| clamp_band(b, lo, hi));
    (primary_band, alt_band)
}

#[inline]
fn choose_embed_band(
    primary_band: (i32, i32),
    alt_band: Option<(i32, i32)>,
    min_embed_w_px: i32,
    prefer_alt_band: bool,
) -> Option<(i32, i32)> {
    if prefer_alt_band {
        if let Some(alt) = alt_band.filter(|&b| band_width(b) >= min_embed_w_px) {
            return Some(alt);
        }
        (band_width(primary_band) >= min_embed_w_px).then_some(primary_band)
    } else if band_width(primary_band) >= min_embed_w_px {
        Some(primary_band)
    } else {
        alt_band.filter(|&b| band_width(b) >= min_embed_w_px)
    }
}

/// 判断指定显示器上的水平任务栏是否存在至少一处可嵌入胶囊的安全空白区段（`>= 96pt` 且非自动隐藏）。
pub fn taskbar_has_available_space(
    tb: &TaskbarGeometry,
    work_area: (i32, i32, i32, i32),
) -> bool {
    if tb.auto_hide
        || tb.taskbar_rect.2 <= tb.taskbar_rect.0
        || tb.taskbar_rect.3 <= tb.taskbar_rect.1
        || matches!(tb.edge, TaskbarEdge::Left | TaskbarEdge::Right)
        || !taskbar_belongs_to_monitor(tb, work_area)
    {
        return false;
    }
    let ppp = if tb.scale_factor_x100 > 0 {
        (tb.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0)
    } else {
        1.0
    };
    let tb_h_px = (tb.taskbar_rect.3 - tb.taskbar_rect.1).max(0);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    if tb_h_px < min_embed_h_px {
        return false;
    }
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;
    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    band_width(primary_band) >= min_embed_w_px
        || alt_band.is_some_and(|b| band_width(b) >= min_embed_w_px)
}

/// 根据弹射/拖拽命中点的水平物理坐标，解析任务栏上可嵌入胶囊的目标空位与区段内锚点比例。
///
/// 若任务栏启用自动隐藏、位于其他显示器、为左/右竖向任务栏、高度不足、没有 `>= 96pt`
/// 的空白区段，或命中点距离全部可用空白区段超出 `edge_tolerance_pt`，均返回 `None`。
pub fn resolve_taskbar_slot_for_impact(
    tb: &TaskbarGeometry,
    work_area: (i32, i32, i32, i32),
    impact_x_px: i32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    edge_tolerance_pt: f32,
) -> Option<TaskbarDockSlot> {
    if tb.auto_hide
        || tb.taskbar_rect.2 <= tb.taskbar_rect.0
        || tb.taskbar_rect.3 <= tb.taskbar_rect.1
        || matches!(tb.edge, TaskbarEdge::Left | TaskbarEdge::Right)
        || !taskbar_belongs_to_monitor(tb, work_area)
    {
        return None;
    }
    let ppp = if tb.scale_factor_x100 > 0 {
        (tb.scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0)
    } else {
        1.0
    };
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(0);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    if tb_h_px < min_embed_h_px {
        return None;
    }
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;
    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let tol_px = if edge_tolerance_pt.is_finite() {
        (edge_tolerance_pt.max(0.0) * ppp).round() as i32
    } else {
        0
    };

    let mut candidates = [None, None];
    let mut cand_count = 0usize;
    if band_width(primary_band) >= min_embed_w_px {
        candidates[cand_count] = Some((primary_band, false));
        cand_count += 1;
    }
    if let Some(alt) = alt_band.filter(|&b| band_width(b) >= min_embed_w_px) {
        candidates[cand_count] = Some((alt, true));
        cand_count += 1;
    }
    if cand_count == 0 {
        return None;
    }

    let mut best: Option<((i32, i32), bool, i32, i32)> = None;
    for &(band, is_alt) in candidates[..cand_count].iter().flatten() {
        let dist = if impact_x_px < band.0 {
            band.0 - impact_x_px
        } else if impact_x_px > band.1 {
            impact_x_px - band.1
        } else {
            0
        };
        if dist > tol_px {
            continue;
        }
        let center_dist = (impact_x_px - (band.0 + band.1) / 2).abs();
        let better = match best {
            None => true,
            Some((_, best_alt, best_dist, best_center_dist)) => {
                (dist, center_dist, is_alt) < (best_dist, best_center_dist, best_alt)
            }
        };
        if better {
            best = Some((band, is_alt, dist, center_dist));
        }
    }

    let ((b_l, b_r), is_alt_band, _, _) = best?;
    let wa_w_pt = ((work_area.2 - work_area.0).max(1) as f32) / ppp;
    let wa_h_pt = ((work_area.3 - work_area.1).max(1) as f32) / ppp;
    let cap_w_pt = if capsule_w_pt.is_finite() {
        capsule_w_pt.clamp(48.0, (wa_w_pt - 8.0).max(48.0))
    } else {
        220.0_f32.min((wa_w_pt - 8.0).max(48.0))
    };
    let cap_h_pt = if capsule_h_pt.is_finite() {
        capsule_h_pt.clamp(
            MIN_TASKBAR_EMBED_H_PT,
            (wa_h_pt - 8.0).max(MIN_TASKBAR_EMBED_H_PT),
        )
    } else {
        36.0
    };
    let cap_w_px = (cap_w_pt * ppp).round().max(1.0) as i32;
    let cap_h_px = (cap_h_pt * ppp).round().max(1.0) as i32;
    let edge_pad_px = (4.0 * ppp).round().max(4.0) as i32;

    let band_w_px = (b_r - b_l).max(1);
    let eff_w_px = cap_w_px.min(band_w_px).max(1);
    let slack = (band_w_px - eff_w_px).max(0);
    let raw_left = (impact_x_px - eff_w_px / 2).clamp(b_l, b_r - eff_w_px);
    let dock_x_frac = if slack > 0 {
        ((raw_left - b_l) as f32 / slack as f32).clamp(0.03, 0.97)
    } else {
        0.5
    };
    let left = if slack > 0 {
        (b_l + (slack as f32 * dock_x_frac).round() as i32).clamp(b_l, b_r - eff_w_px)
    } else {
        b_l
    };
    let top = match tb.edge {
        TaskbarEdge::Bottom => {
            if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                (tb_b - cap_h_px).max(work_area.1 + edge_pad_px)
            }
        }
        TaskbarEdge::Top => {
            if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                tb_t
            }
        }
        TaskbarEdge::Left | TaskbarEdge::Right => tb_t,
    };

    Some(TaskbarDockSlot {
        edge: tb.edge,
        is_alt_band,
        band_x_px: (b_l, b_r),
        slot_rect_px: (left, top, left + eff_w_px, top + cap_h_px),
        dock_x_frac,
    })
}

/// 任务栏模式固定透明画布定位：收起、展开、切页全程共享同一固定尺寸 HWND，
/// 彻底避免展开/切页/收起时的 `SetWindowPos` 抖动，同时返回严格夹紧在 `free_band_x` 内的胶囊有效上限宽度。
pub fn resolve_taskbar_paw_canvas(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    preferred_monitor: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    prefer_alt_band: bool,
) -> (TopFixedPlacement, f32) {
    let placement = resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        preferred_monitor,
        dock_x_frac,
        capsule_w_pt,
        36.0,
        true,
        564.0,
        354.0,
        None,
        prefer_alt_band,
    );
    let eff_cap_w_pt = resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        preferred_monitor,
        dock_x_frac,
        capsule_w_pt,
        36.0,
        false,
        564.0,
        354.0,
        None,
        prefer_alt_band,
    )
    .win_w_pt;
    (placement, eff_cap_w_pt)
}

/// 纯几何任务栏停靠定位解算器（返回与 [`TopFixedPlacement`] 完全一致的结构）。
///
/// - 底部非自动隐藏任务栏：
///   - 收起时：胶囊垂直居中嵌入任务栏，水平位于 `free_band_x` 内（紧贴系统托盘左侧或按
///     `dock_x_frac` 滑动），严禁与 `TrayNotifyWnd` 重叠；若 `free_band_x` 过窄则尝试
///     `alt_free_band_x`；若两侧均拥挤则自动上浮至任务栏顶边上方 `4pt`，避免遮挡任务栏图标。
///   - 展开时：以胶囊为底锚点 **向上** 展开面板至任务栏上方，自动夹紧到显示器左/右/顶边
///     （`wa_top + 4px`），并保持胶囊屏幕中心坐标连续无跳变。
/// - 顶部任务栏：嵌入顶栏并向下展开。
/// - 自动隐藏 / 缺失任务栏 / 左或右侧竖向任务栏：平滑回退至目标显示器工作区底边
///   （`wa_bottom - win_h_px - 4px`）并向上展开。
#[allow(clippy::too_many_arguments)]
pub fn resolve_taskbar_docked_placement(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    monitor_idx: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
) -> TopFixedPlacement {
    resolve_taskbar_docked_placement_in_band(
        taskbar,
        monitors,
        monitor_idx,
        dock_x_frac,
        capsule_w_pt,
        capsule_h_pt,
        expanded,
        panel_w_pt,
        panel_h_pt,
        ppp_override,
        false,
    )
}

/// 与 [`resolve_taskbar_docked_placement`] 相同，额外允许在 `prefer_alt_band == true` 且备用空白区段可嵌入时优先使用 `alt_free_band_x`。
#[allow(clippy::too_many_arguments)]
pub fn resolve_taskbar_docked_placement_in_band(
    taskbar: Option<&TaskbarGeometry>,
    monitors: &[MonitorWorkArea],
    monitor_idx: Option<usize>,
    dock_x_frac: f32,
    capsule_w_pt: f32,
    capsule_h_pt: f32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    ppp_override: Option<f32>,
    prefer_alt_band: bool,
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

    // 仅当任务栏位于当前目标显示器且未启用自动隐藏时才直接嵌入任务栏
    let active_tb = taskbar.filter(|tb| {
        !tb.auto_hide
            && tb.taskbar_rect.2 > tb.taskbar_rect.0
            && tb.taskbar_rect.3 > tb.taskbar_rect.1
            && taskbar_belongs_to_monitor(tb, mon.work_area)
    });

    let base_scale_x100 = active_tb
        .filter(|tb| tb.scale_factor_x100 > 0)
        .map(|tb| tb.scale_factor_x100 as f32)
        .unwrap_or(mon.scale_factor_x100 as f32);
    let ppp = ppp_override
        .unwrap_or_else(|| (base_scale_x100 / 100.0).clamp(0.75, 4.0))
        .clamp(0.25, 4.0);

    let wa_w_pt = ((wa_right - wa_left).max(1) as f32) / ppp;
    let wa_h_pt = ((wa_bottom - wa_top).max(1) as f32) / ppp;

    let cap_w_pt = if capsule_w_pt.is_finite() {
        capsule_w_pt.clamp(48.0, (wa_w_pt - 8.0).max(48.0))
    } else {
        220.0_f32.min((wa_w_pt - 8.0).max(48.0))
    };
    let cap_h_pt = if capsule_h_pt.is_finite() {
        capsule_h_pt.clamp(
            MIN_TASKBAR_EMBED_H_PT,
            (wa_h_pt - 8.0).max(MIN_TASKBAR_EMBED_H_PT),
        )
    } else {
        33.0
    };
    let eff_panel_w_pt = if panel_w_pt.is_finite() {
        panel_w_pt.max(220.0)
    } else {
        340.0
    };
    let eff_panel_h_pt = if panel_h_pt.is_finite() {
        panel_h_pt.max(120.0)
    } else {
        240.0
    };
    let frac = if dock_x_frac.is_finite() {
        dock_x_frac.clamp(0.0, 1.0)
    } else {
        1.0
    };

    let edge_pad_px = (4.0 * ppp).round().max(4.0) as i32;
    let cap_w_px = (cap_w_pt * ppp).round().max(1.0) as i32;
    let cap_h_px = (cap_h_pt * ppp).round().max(1.0) as i32;

    match active_tb.map(|tb| (tb, tb.edge)) {
        Some((tb, TaskbarEdge::Bottom)) => resolve_bottom_taskbar_placement(
            tb,
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
            prefer_alt_band,
        ),
        Some((tb, TaskbarEdge::Top)) => resolve_top_taskbar_placement(
            tb,
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
            prefer_alt_band,
        ),
        _ => resolve_work_area_bottom_fallback(
            resolved_idx,
            mon.work_area,
            ppp,
            wa_w_pt,
            frac,
            cap_w_pt,
            cap_h_pt,
            cap_w_px,
            cap_h_px,
            expanded,
            eff_panel_w_pt,
            eff_panel_h_pt,
            edge_pad_px,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_bottom_taskbar_placement(
    tb: &TaskbarGeometry,
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
    prefer_alt_band: bool,
) -> TopFixedPlacement {
    let (wa_left, wa_top, wa_right, _wa_bottom) = work_area;
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(1);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;

    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let chosen_band = if tb_h_px >= min_embed_h_px {
        choose_embed_band(primary_band, alt_band, min_embed_w_px, prefer_alt_band)
    } else {
        None
    };

    let (eff_cap_w_pt, eff_cap_w_px, cap_left_px, cap_top_px, lifted) =
        if let Some((b_l, b_r)) = chosen_band {
            let band_w_px = (b_r - b_l).max(1);
            let eff_w_px = cap_w_px.min(band_w_px).max(1);
            let eff_w_pt = if eff_w_px < cap_w_px {
                (eff_w_px as f32 / ppp).max(48.0)
            } else {
                cap_w_pt
            };
            let slack = (band_w_px - eff_w_px).max(0);
            let left = (b_l + (slack as f32 * frac).round() as i32).clamp(b_l, b_r - eff_w_px);
            let top = if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                (tb_b - cap_h_px).max(wa_top + edge_pad_px)
            };
            (eff_w_pt, eff_w_px, left, top, false)
        } else {
            // 两侧空白区均不足 96pt 或任务栏过矮：自动上浮 4pt 到任务栏上方，避免压住图标
            let anchor_x = if band_width(primary_band) > 0 {
                (primary_band.0 + primary_band.1) / 2 - cap_w_px / 2
            } else {
                let span = (wa_right - wa_left - edge_pad_px * 2 - cap_w_px).max(0);
                wa_left + edge_pad_px + (span as f32 * frac).round() as i32
            };
            let left = clamp_sym(
                anchor_x,
                wa_left + edge_pad_px,
                (wa_right - edge_pad_px - cap_w_px).max(wa_left + edge_pad_px),
            );
            let top = (tb_t - cap_h_px - edge_pad_px).max(wa_top + edge_pad_px);
            (cap_w_pt, cap_w_px, left, top, true)
        };

    let cap_center_screen_x = cap_left_px + eff_cap_w_px / 2;
    let cap_center_screen_y_f = cap_top_px as f32 + cap_h_px as f32 * 0.5;
    let cap_bottom_px = cap_top_px + cap_h_px;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px: cap_top_px,
            win_w_pt: eff_cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (eff_cap_w_pt * 0.5)
                .clamp(22.0, (eff_cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: true,
            clamped_top_x,
        };
    }

    // 向上展开：保证整个 PawPanel 位于任务栏顶边之上，并夹紧到显示器左/右/顶边界
    let win_w_pt = eff_cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(eff_cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );

    let gap_pt = if lifted {
        10.0_f32
    } else {
        let inset_below_tb_top_pt = (cap_top_px - tb_t).max(0) as f32 / ppp;
        (inset_below_tb_top_pt + 6.0).max(10.0)
    };
    let min_top_px = wa_top + edge_pad_px;
    let max_win_h_px = (cap_bottom_px - min_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let win_h_px = (win_h_pt * ppp).round().max(1.0) as i32;
    let win_y_px = (cap_bottom_px - win_h_px).max(min_top_px);

    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));
    let paw_center_y_in_win = ((cap_center_screen_y_f - win_y_px as f32) / ppp)
        .clamp(cap_h_pt * 0.5, (win_h_pt - cap_h_pt * 0.5).max(cap_h_pt * 0.5));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win,
        panel_opens_upward: true,
        clamped_top_x,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_top_taskbar_placement(
    tb: &TaskbarGeometry,
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
    prefer_alt_band: bool,
) -> TopFixedPlacement {
    let (wa_left, _wa_top, wa_right, wa_bottom) = work_area;
    let (_tb_l, tb_t, _tb_r, tb_b) = tb.taskbar_rect;
    let tb_h_px = (tb_b - tb_t).max(1);
    let min_embed_h_px = (MIN_TASKBAR_EMBED_H_PT * ppp)
        .round()
        .max(MIN_TASKBAR_EMBED_H_PT) as i32;
    let min_embed_w_px = (MIN_TASKBAR_EMBED_W_PT * ppp).round().max(1.0) as i32;

    let (primary_band, alt_band) = clamped_taskbar_bands(tb, ppp);
    let chosen_band = if tb_h_px >= min_embed_h_px {
        choose_embed_band(primary_band, alt_band, min_embed_w_px, prefer_alt_band)
    } else {
        None
    };

    let (eff_cap_w_pt, eff_cap_w_px, cap_left_px, cap_top_px, dropped) =
        if let Some((b_l, b_r)) = chosen_band {
            let band_w_px = (b_r - b_l).max(1);
            let eff_w_px = cap_w_px.min(band_w_px).max(1);
            let eff_w_pt = if eff_w_px < cap_w_px {
                (eff_w_px as f32 / ppp).max(48.0)
            } else {
                cap_w_pt
            };
            let slack = (band_w_px - eff_w_px).max(0);
            let left = (b_l + (slack as f32 * frac).round() as i32).clamp(b_l, b_r - eff_w_px);
            let top = if cap_h_px <= tb_h_px {
                tb_t + (tb_h_px - cap_h_px) / 2
            } else {
                tb_t
            };
            (eff_w_pt, eff_w_px, left, top, false)
        } else {
            let anchor_x = if band_width(primary_band) > 0 {
                (primary_band.0 + primary_band.1) / 2 - cap_w_px / 2
            } else {
                let span = (wa_right - wa_left - edge_pad_px * 2 - cap_w_px).max(0);
                wa_left + edge_pad_px + (span as f32 * frac).round() as i32
            };
            let left = clamp_sym(
                anchor_x,
                wa_left + edge_pad_px,
                (wa_right - edge_pad_px - cap_w_px).max(wa_left + edge_pad_px),
            );
            let top = (tb_b + edge_pad_px).min((wa_bottom - cap_h_px - edge_pad_px).max(tb_b));
            (cap_w_pt, cap_w_px, left, top, true)
        };

    let cap_center_screen_x = cap_left_px + eff_cap_w_px / 2;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px: cap_top_px,
            win_w_pt: eff_cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (eff_cap_w_pt * 0.5)
                .clamp(22.0, (eff_cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: false,
            clamped_top_x,
        };
    }

    let win_w_pt = eff_cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(eff_cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );

    let gap_pt = if dropped {
        10.0_f32
    } else {
        let inset_above_tb_bottom_pt = (tb_b - (cap_top_px + cap_h_px)).max(0) as f32 / ppp;
        (inset_above_tb_bottom_pt + 6.0).max(10.0)
    };
    let max_bottom_px = wa_bottom - edge_pad_px;
    let max_win_h_px = (max_bottom_px - cap_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px: cap_top_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win: cap_h_pt * 0.5,
        panel_opens_upward: false,
        clamped_top_x,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_work_area_bottom_fallback(
    resolved_idx: usize,
    work_area: (i32, i32, i32, i32),
    ppp: f32,
    wa_w_pt: f32,
    frac: f32,
    cap_w_pt: f32,
    cap_h_pt: f32,
    cap_w_px: i32,
    cap_h_px: i32,
    expanded: bool,
    panel_w_pt: f32,
    panel_h_pt: f32,
    edge_pad_px: i32,
) -> TopFixedPlacement {
    let (wa_left, wa_top, wa_right, wa_bottom) = work_area;
    let min_cap_x = wa_left + edge_pad_px;
    let max_cap_x = (wa_right - edge_pad_px - cap_w_px).max(min_cap_x);
    let cap_left_px = min_cap_x + (((max_cap_x - min_cap_x) as f32) * frac).round() as i32;
    let cap_center_screen_x = cap_left_px + cap_w_px / 2;
    let win_bottom_px = wa_bottom - edge_pad_px;
    let min_top_px = wa_top + edge_pad_px;
    let clamped_top_x =
        ((cap_center_screen_x - wa_left) as f32 / (wa_right - wa_left).max(1) as f32)
            .clamp(0.03, 0.97);

    if !expanded {
        let win_y_px = (win_bottom_px - cap_h_px).max(min_top_px);
        return TopFixedPlacement {
            resolved_monitor: resolved_idx,
            monitor_ppp: ppp,
            work_area,
            win_x_px: cap_left_px,
            win_y_px,
            win_w_pt: cap_w_pt,
            win_h_pt: cap_h_pt,
            paw_center_x_in_win: (cap_w_pt * 0.5).clamp(22.0, (cap_w_pt - 22.0).max(22.0)),
            paw_center_y_in_win: cap_h_pt * 0.5,
            panel_opens_upward: true,
            clamped_top_x,
        };
    }

    let win_w_pt = cap_w_pt
        .max(panel_w_pt)
        .min((wa_w_pt - 8.0).max(cap_w_pt));
    let win_w_px = (win_w_pt * ppp).round().max(1.0) as i32;
    let win_x_px = clamp_sym(
        cap_center_screen_x - win_w_px / 2,
        wa_left,
        (wa_right - win_w_px).max(wa_left),
    );
    let gap_pt = 10.0_f32;
    let max_win_h_px = (win_bottom_px - min_top_px).max(cap_h_px);
    let max_win_h_pt = max_win_h_px as f32 / ppp;
    let win_h_pt = (cap_h_pt + gap_pt + panel_h_pt)
        .min(max_win_h_pt)
        .max(cap_h_pt.min(max_win_h_pt));
    let win_h_px = (win_h_pt * ppp).round().max(1.0) as i32;
    let win_y_px = (win_bottom_px - win_h_px).max(min_top_px);

    let paw_center_x_in_win =
        ((cap_center_screen_x - win_x_px) as f32 / ppp).clamp(22.0, (win_w_pt - 22.0).max(22.0));
    let paw_center_y_in_win = (win_h_pt - cap_h_pt * 0.5)
        .clamp(cap_h_pt * 0.5, (win_h_pt - cap_h_pt * 0.5).max(cap_h_pt * 0.5));

    TopFixedPlacement {
        resolved_monitor: resolved_idx,
        monitor_ppp: ppp,
        work_area,
        win_x_px,
        win_y_px,
        win_w_pt,
        win_h_pt,
        paw_center_x_in_win,
        paw_center_y_in_win,
        panel_opens_upward: true,
        clamped_top_x,
    }
}

/// 根据任务栏尺寸、Win10/Win11 子窗口与居中设置计算主/备可用空白水平区段（主屏兼容入口）。
#[cfg(test)]
pub(super) fn compute_taskbar_free_bands(
    taskbar_rect: (i32, i32, i32, i32),
    edge: TaskbarEdge,
    scale_factor_x100: i32,
    children: ProbedTaskbarChildren,
    win11_centered: bool,
    win11_widgets_enabled: bool,
) -> ((i32, i32), Option<(i32, i32)>) {
    compute_taskbar_free_bands_for(
        taskbar_rect,
        edge,
        scale_factor_x100,
        children,
        win11_centered,
        win11_widgets_enabled,
        false,
    )
}

/// 根据任务栏尺寸、Win10/Win11 子窗口与居中设置计算主/备可用空白水平区段。
///
/// 当 `is_secondary == true`（`Shell_SecondaryTrayWnd`）时：
/// - 右侧无主系统托盘，仅避让检测到的 `ClockButton`/`TrayClockWClass` 或 Win11 副屏紧凑时钟（约 `84pt`）；
/// - 左侧无小组件面板，居中布局下可完整释放左侧 `alt_free_band_x`。
pub(super) fn compute_taskbar_free_bands_for(
    taskbar_rect: (i32, i32, i32, i32),
    edge: TaskbarEdge,
    scale_factor_x100: i32,
    children: ProbedTaskbarChildren,
    win11_centered: bool,
    win11_widgets_enabled: bool,
    is_secondary: bool,
) -> ((i32, i32), Option<(i32, i32)>) {
    let (tb_l, _tb_t, tb_r, _tb_b) = taskbar_rect;
    let tb_w = (tb_r - tb_l).max(0);
    if matches!(edge, TaskbarEdge::Left | TaskbarEdge::Right) || tb_w <= 16 {
        return ((tb_l, tb_r), None);
    }

    let ppp = (scale_factor_x100 as f32 / 100.0).clamp(0.75, 4.0);
    let pad_px = (8.0 * ppp).round().max(4.0) as i32;
    if tb_w <= pad_px * 2 {
        return ((tb_l, tb_r), None);
    }
    let tb_w_pt = tb_w as f32 / ppp;

    let tray_left = children
        .tray_notify
        .filter(|&(tl, _, tr, _)| tl > tb_l + tb_w / 3 && tl < tb_r && tr > tl)
        .map(|(tl, _, _, _)| tl)
        .or_else(|| {
            is_secondary
                .then_some(children.clock_btn)
                .flatten()
                .filter(|&(cl, _, cr, _)| cl > tb_l + tb_w / 2 && cl < tb_r && cr > cl)
                .map(|(cl, _, _, _)| cl)
        })
        .unwrap_or_else(|| {
            let reserve_pt = if is_secondary {
                if children.has_xaml_bridge {
                    84.0
                } else {
                    16.0
                }
            } else {
                220.0
            };
            (tb_r - (reserve_pt * ppp).round() as i32).max(tb_l + tb_w / 2)
        });
    let inner_l = tb_l + pad_px;
    let inner_r = (tb_r - pad_px).max(inner_l);
    let right_limit = (tray_left - pad_px).clamp(inner_l, inner_r);

    let is_win11_centered = children.has_xaml_bridge && win11_centered;
    if is_win11_centered {
        let center_x = tb_l + tb_w / 2;
        let half_center_pt = (tb_w_pt * 0.19).clamp(150.0, 300.0);
        let half_center_px = (half_center_pt * ppp).round() as i32;

        let r_start = (center_x + half_center_px + pad_px).clamp(inner_l, right_limit);
        let right_band = (r_start, right_limit);

        let widgets_reserve_pt = if !is_secondary && win11_widgets_enabled {
            160.0
        } else {
            16.0
        };
        let l_start = (tb_l + (widgets_reserve_pt * ppp).round() as i32).min(inner_r);
        let l_end = (center_x - half_center_px - pad_px).clamp(l_start, inner_r);
        let left_band = (l_start, l_end);

        if right_band.1 > right_band.0 {
            let alt = (left_band.1 > left_band.0).then_some(left_band);
            (right_band, alt)
        } else if left_band.1 > left_band.0 {
            (left_band, None)
        } else {
            ((right_limit, right_limit), None)
        }
    } else {
        // Win10 经典左对齐任务栏 或 Win11 左对齐任务栏
        let tight_threshold = right_limit - (40.0 * ppp).round() as i32;
        let tight_icons_right = children
            .ms_task_list
            .or(children.ms_task_sw)
            .filter(|&(l, _, r, _)| l >= tb_l && r > l && r <= tight_threshold)
            .map(|(_, _, r, _)| r + pad_px);

        let left_end = if let Some(r) = tight_icons_right {
            r.clamp(inner_l, right_limit)
        } else {
            let base_left = children
                .ms_task_list
                .or(children.ms_task_sw)
                .or(children.rebar)
                .or(children.worker_w)
                .map(|r| r.0)
                .or_else(|| children.start_btn.map(|r| r.2))
                .unwrap_or(tb_l)
                .clamp(tb_l, right_limit);
            let min_left_zone_px = ((tb_w_pt * 0.36).clamp(240.0, 620.0) * ppp).round() as i32;
            let rebar_plus_icons_px = (base_left - tb_l)
                + ((tb_w_pt * 0.22).clamp(160.0, 380.0) * ppp).round() as i32;
            (tb_l + min_left_zone_px.max(rebar_plus_icons_px)).clamp(inner_l, right_limit)
        };

        ((left_end, right_limit), None)
    }
}

/// 判断指定任务栏几何是否归属于目标显示器的工作区（兼顾横排/竖排多屏，避免上屏底栏误匹配下屏顶边）。
pub fn taskbar_belongs_to_monitor(tb: &TaskbarGeometry, work_area: (i32, i32, i32, i32)) -> bool {
    let (tb_l, tb_t, tb_r, tb_b) = tb.taskbar_rect;
    let (wa_l, wa_t, wa_r, wa_b) = work_area;
    match tb.edge {
        TaskbarEdge::Bottom | TaskbarEdge::Top => {
            let tb_w = (tb_r - tb_l).max(1);
            let wa_w = (wa_r - wa_l).max(1);
            let ov_x = (tb_r.min(wa_r) - tb_l.max(wa_l)).max(0);
            if ov_x * 2 < tb_w.min(wa_w) {
                return false;
            }
            let dist_y = (wa_t - tb_b).max(tb_t - wa_b).max(0);
            if dist_y > 32 {
                return false;
            }
            let tb_cy = tb_t + (tb_b - tb_t) / 2;
            let wa_cy = wa_t + (wa_b - wa_t) / 2;
            match tb.edge {
                TaskbarEdge::Bottom => tb_cy >= wa_cy,
                TaskbarEdge::Top => tb_cy <= wa_cy,
                _ => true,
            }
        }
        TaskbarEdge::Left | TaskbarEdge::Right => {
            let tb_h = (tb_b - tb_t).max(1);
            let wa_h = (wa_b - wa_t).max(1);
            let ov_y = (tb_b.min(wa_b) - tb_t.max(wa_t)).max(0);
            if ov_y * 2 < tb_h.min(wa_h) {
                return false;
            }
            let dist_x = (wa_l - tb_r).max(tb_l - wa_r).max(0);
            if dist_x > 32 {
                return false;
            }
            let tb_cx = tb_l + (tb_r - tb_l) / 2;
            let wa_cx = wa_l + (wa_r - wa_l) / 2;
            match tb.edge {
                TaskbarEdge::Left => tb_cx <= wa_cx,
                TaskbarEdge::Right => tb_cx >= wa_cx,
                _ => true,
            }
        }
    }
}

#[inline]
fn clamp_band(band: (i32, i32), lo: i32, hi: i32) -> (i32, i32) {
    let hi = hi.max(lo);
    let l = band.0.clamp(lo, hi);
    let r = band.1.clamp(l, hi);
    (l, r)
}

#[inline]
fn band_width(band: (i32, i32)) -> i32 {
    (band.1 - band.0).max(0)
}
