//! 轻量矢量性能仪表原语：
//! - 270° 开口仪表盘环（`C` / `G` / `M`），与收起态小环共享视觉语言；
//! - 底部开口圆角盘符方框（外框弧长映射磁盘活动率）；
//! - Catmull-Rom 平滑趋势折线与半透明渐隐底影（纯非凸 Mesh 三角条带，零锯齿无溢出）；
//! - 竖向圆顶多核/多引擎柱状图（含衰减峰值刻度与高核点阵切换）+ GPU 显存块；
//! - 双层内存条（已用 + 浅色文件缓存 + 下方细提交线）、多分区比例硬盘条、矢量方向箭头/闪电/电池。

use super::palette::PerfPalette;
use crate::assist::DiskDriveItem;
use crate::ui::paw_panel::paint_crisp_galley;
use crate::ui::theme::{linear_premul, tfont_w, Surface, TypeRole, Weight};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use std::f32::consts::{FRAC_PI_2, PI};

/// 270° 开口圆环：左下（225°）顺时针经顶部到右下（135°），中心绘单字母标识。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_open_dial(
    painter: &egui::Painter,
    center: Pos2,
    diameter: f32,
    stroke_w: f32,
    letter: &str,
    letter_font: FontId,
    frac: Option<f32>,
    accent: Color32,
    track_col: Color32,
    letter_col: Color32,
) {
    let radius = ((diameter - stroke_w) * 0.5).max(2.0);
    // 略向下移 1/32 直径，使下开口圆环在视觉上与右侧大数字水平居中
    let c = Pos2::new(center.x, center.y + diameter * 0.03);
    const START_RAD: f32 = PI * 0.75; // 左下 135°（屏幕坐标 y 向下）
    const SWEEP_RAD: f32 = PI * 1.5; // 顺时针 270° 经顶部到右下 45°

    let clamped_opt = frac.map(|f| f.clamp(0.0, 1.0));
    let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
    match clamped_opt {
        Some(clamped) if clamped >= 0.995 => {
            paint_arc_stroke(painter, c, radius, START_RAD, SWEEP_RAD, stroke_w, accent);
        }
        Some(clamped) if clamped > 0.005 => {
            let fill_sweep = SWEEP_RAD * clamped;
            let rem_sweep = (SWEEP_RAD - fill_sweep).max(0.0);
            let inset = ((0.55 * px) / radius).min(rem_sweep * 0.25);
            if rem_sweep > inset + 0.01 {
                paint_arc_stroke(
                    painter,
                    c,
                    radius,
                    START_RAD + fill_sweep + inset,
                    rem_sweep - inset,
                    stroke_w,
                    track_col,
                );
            }
            paint_arc_stroke(painter, c, radius, START_RAD, fill_sweep, stroke_w, accent);
        }
        _ => {
            paint_arc_stroke(painter, c, radius, START_RAD, SWEEP_RAD, stroke_w, track_col);
        }
    }

    let g = painter.layout_no_wrap(letter.to_owned(), letter_font, letter_col);
    paint_crisp_galley(
        painter,
        Pos2::new(c.x - g.size().x * 0.5, c.y - g.size().y * 0.52),
        g,
        letter_col,
    );
}

fn paint_arc_stroke(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_rad: f32,
    sweep_rad: f32,
    stroke_w: f32,
    color: Color32,
) {
    let steps = ((sweep_rad.abs() / (PI * 1.5)) * 28.0).ceil().clamp(4.0, 32.0) as usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start_rad + sweep_rad * (i as f32 / steps as f32);
        pts.push(Pos2::new(
            center.x + radius * a.cos(),
            center.y + radius * a.sin(),
        ));
    }
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
        if stroke_w > 3.0 {
            let cap_r = stroke_w * 0.5;
            painter.circle_filled(first, cap_r, color);
            painter.circle_filled(last, cap_r, color);
        }
    }
}

/// 底部开口圆角方框：底边中段留口，顺时针描边表达磁盘利用率/占用比。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_drive_box(
    painter: &egui::Painter,
    rect: Rect,
    stroke_w: f32,
    label: &str,
    label_font: FontId,
    frac: Option<f32>,
    accent: Color32,
    track_col: Color32,
    label_col: Color32,
) {
    let inset = stroke_w * 0.5;
    let r_box = rect.shrink(inset);
    let w = r_box.width().max(4.0);
    let h = r_box.height().max(4.0);
    let rad = (h * 0.30).min(w * 0.35).max(1.5);
    let gap = (rad * 1.15).min(w * 0.36);

    let full_path = build_open_box_polyline(r_box, rad, gap);
    paint_polyline_fraction(painter, &full_path, 1.0, stroke_w, track_col);
    if let Some(f) = frac {
        let clamped = f.clamp(0.0, 1.0);
        if clamped > 0.005 {
            paint_polyline_fraction(painter, &full_path, clamped, stroke_w, accent);
        }
    }

    let g = painter.layout_no_wrap(label.to_owned(), label_font, label_col);
    paint_crisp_galley(
        painter,
        Pos2::new(
            rect.center().x - g.size().x * 0.5,
            rect.center().y - g.size().y * 0.52,
        ),
        g,
        label_col,
    );
}

fn build_open_box_polyline(r: Rect, rad: f32, gap: f32) -> Vec<Pos2> {
    let cx = r.center().x;
    let mut pts = Vec::with_capacity(28);
    // 起点：底边开口左侧，顺时针依次走左下角 -> 左边 -> 左上角 -> 顶边 -> 右上角 -> 右边 -> 右下角 -> 底边开口右侧
    pts.push(Pos2::new((cx - gap * 0.5).max(r.left() + rad), r.bottom()));
    let push_corner = |out: &mut Vec<Pos2>, center: Pos2, a0: f32, a1: f32| {
        const SEGS: usize = 5;
        for i in 0..=SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / SEGS as f32);
            out.push(Pos2::new(center.x + rad * a.cos(), center.y + rad * a.sin()));
        }
    };
    push_corner(&mut pts, Pos2::new(r.left() + rad, r.bottom() - rad), FRAC_PI_2, PI);
    push_corner(&mut pts, Pos2::new(r.left() + rad, r.top() + rad), PI, PI * 1.5);
    push_corner(&mut pts, Pos2::new(r.right() - rad, r.top() + rad), PI * 1.5, PI * 2.0);
    push_corner(&mut pts, Pos2::new(r.right() - rad, r.bottom() - rad), 0.0, FRAC_PI_2);
    pts.push(Pos2::new((cx + gap * 0.5).min(r.right() - rad), r.bottom()));
    pts
}

fn paint_polyline_fraction(
    painter: &egui::Painter,
    pts: &[Pos2],
    frac: f32,
    stroke_w: f32,
    color: Color32,
) {
    if pts.len() < 2 || frac <= 0.0 {
        return;
    }
    let mut total_len = 0.0_f32;
    for w in pts.windows(2) {
        total_len += w[0].distance(w[1]);
    }
    if total_len <= 0.01 {
        return;
    }
    let target = total_len * frac.clamp(0.0, 1.0);
    let mut sub = Vec::with_capacity(pts.len());
    sub.push(pts[0]);
    let mut acc = 0.0_f32;
    for w in pts.windows(2) {
        let seg = w[0].distance(w[1]);
        if acc + seg >= target {
            let t = if seg > 1e-4 {
                ((target - acc) / seg).clamp(0.0, 1.0)
            } else {
                1.0
            };
            sub.push(Pos2::new(
                w[0].x + (w[1].x - w[0].x) * t,
                w[0].y + (w[1].y - w[0].y) * t,
            ));
            break;
        }
        acc += seg;
        sub.push(w[1]);
    }
    if let (Some(&first), Some(&last)) = (sub.first(), sub.last()) {
        painter.add(egui::Shape::line(sub, Stroke::new(stroke_w, color)));
        if stroke_w > 3.0 {
            let cap_r = stroke_w * 0.5;
            painter.circle_filled(first, cap_r, color);
            painter.circle_filled(last, cap_r, color);
        }
    }
}

/// Catmull-Rom 平滑趋势折线 + 渐隐半透明底影（最新采样固定贴右边缘向左延展）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    samples: &[f32],
    max_val: f32,
    color: Color32,
    fill_alpha: f32,
    stroke_w: f32,
    max_slots: usize,
) {
    if samples.len() < 2 || rect.width() < 10.0 || rect.height() < 4.0 || max_val <= 0.0 {
        return;
    }
    let slots = max_slots.max(samples.len()).max(2);
    let step = rect.width() / (slots - 1) as f32;
    let count = samples.len();
    let pad_y = 1.0_f32;
    let usable_h = (rect.height() - pad_y * 2.0).max(2.0);

    let mut ctrl = Vec::with_capacity(count);
    for (i, &val) in samples.iter().enumerate() {
        let x = rect.right() - (count - 1 - i) as f32 * step;
        let norm = (val / max_val).clamp(0.0, 1.0);
        let y = rect.bottom() - pad_y - norm * usable_h;
        ctrl.push(Pos2::new(x, y));
    }

    // Catmull-Rom 细分采样（每段 3 步），避免折角并严格限幅不超出上下边界
    let mut curve = Vec::with_capacity(ctrl.len() * 3);
    curve.push(ctrl[0]);
    for i in 0..ctrl.len() - 1 {
        let p0 = ctrl[i.saturating_sub(1)];
        let p1 = ctrl[i];
        let p2 = ctrl[i + 1];
        let p3 = ctrl[(i + 2).min(ctrl.len() - 1)];
        let c1 = Pos2::new(
            p1.x + (p2.x - p0.x) / 6.0,
            (p1.y + (p2.y - p0.y) / 6.0).clamp(rect.top() + pad_y, rect.bottom() - pad_y),
        );
        let c2 = Pos2::new(
            p2.x - (p3.x - p1.x) / 6.0,
            (p2.y - (p3.y - p1.y) / 6.0).clamp(rect.top() + pad_y, rect.bottom() - pad_y),
        );
        for sub in 1..=3 {
            let t = sub as f32 / 3.0;
            let u = 1.0 - t;
            let pt = Pos2::new(
                u * u * u * p1.x
                    + 3.0 * u * u * t * c1.x
                    + 3.0 * u * t * t * c2.x
                    + t * t * t * p2.x,
                (u * u * u * p1.y
                    + 3.0 * u * u * t * c1.y
                    + 3.0 * u * t * t * c2.y
                    + t * t * t * p2.y)
                    .clamp(rect.top() + pad_y, rect.bottom() - pad_y),
            );
            curve.push(pt);
        }
    }

    if fill_alpha > 0.01 && curve.len() >= 2 {
        let mut mesh = egui::Mesh::default();
        let top_col = linear_premul(color, fill_alpha);
        let bot_col = linear_premul(color, fill_alpha * 0.14);
        let base_y = rect.bottom();
        for pt in &curve {
            mesh.colored_vertex(*pt, top_col);
            mesh.colored_vertex(Pos2::new(pt.x, base_y), bot_col);
        }
        for i in 0..(curve.len() - 1) {
            let v = (i * 2) as u32;
            mesh.add_triangle(v, v + 1, v + 2);
            mesh.add_triangle(v + 1, v + 3, v + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    painter.add(egui::Shape::line(curve, Stroke::new(stroke_w, color)));
}

pub(super) struct ColumnSpec<'a> {
    pub value_01: f32,
    pub tick_01: Option<f32>,
    pub color: Color32,
    pub group: u8,
    pub label: Option<&'a str>,
}

/// 竖向圆顶柱状图（兼容 CPU 多核、GPU 多引擎及高核自动点阵模式），返回鼠标悬停柱索引。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_column_graph(
    painter: &egui::Painter,
    rect: Rect,
    cols: &[ColumnSpec<'_>],
    use_matrix: bool,
    show_labels: bool,
    pointer_pos: Option<Pos2>,
    pal: &PerfPalette,
    s: f32,
) -> Option<usize> {
    if cols.is_empty() || rect.width() < 8.0 || rect.height() < 6.0 {
        return None;
    }

    let count = cols.len();
    let mut hovered_idx = None;

    if use_matrix {
        let rows = if count > 48 {
            4usize
        } else if count > 24 {
            3usize
        } else {
            2usize
        };
        let n_cols = count.div_ceil(rows).max(1);
        let gap = (1.6 * s).max(1.0);
        let cell_w = ((rect.width() - gap * (n_cols.saturating_sub(1) as f32)) / n_cols as f32)
            .max(2.0);
        let cell_h =
            ((rect.height() - gap * (rows.saturating_sub(1) as f32)) / rows as f32).max(2.0);
        let rad = (cell_w.min(cell_h) * 0.22).clamp(1.0, 3.0 * s);
        for (i, item) in cols.iter().enumerate() {
            let r = i / n_cols;
            let c = i % n_cols;
            let cell = Rect::from_min_size(
                Pos2::new(
                    rect.left() + c as f32 * (cell_w + gap),
                    rect.top() + r as f32 * (cell_h + gap),
                ),
                Vec2::new(cell_w, cell_h),
            );
            if pointer_pos.is_some_and(|p| cell.contains(p)) {
                hovered_idx = Some(i);
            }
            painter.rect_filled(cell, rad, pal.well_bg);
            let t = item.value_01.clamp(0.0, 1.0);
            if t > 0.03 {
                let col = pal.load_color(item.color, Some(t));
                painter.rect_filled(
                    cell,
                    rad,
                    linear_premul(col, (0.28 + t * 0.72).clamp(0.28, 1.0)),
                );
            }
        }
        return hovered_idx;
    }

    let label_h = if show_labels { 11.5 * s } else { 0.0 };
    let bar_area_h = (rect.height() - label_h).max(8.0);
    let base_gap = if count > 20 {
        1.5 * s
    } else if count > 10 {
        2.2 * s
    } else {
        3.5 * s
    };
    let mut total_gap = 0.0_f32;
    for i in 1..count {
        total_gap += if cols[i].group != cols[i - 1].group {
            base_gap * 2.2
        } else {
            base_gap
        };
    }
    let bar_w = ((rect.width() - total_gap) / count as f32).clamp(1.6, 26.0 * s);
    let total_used_w = bar_w * count as f32 + total_gap;
    let start_x = rect.left() + ((rect.width() - total_used_w).max(0.0) * 0.5);
    let rad = (bar_w * 0.48).clamp(0.9 * s, 4.2 * s);
    let rest_h = (2.6 * s).min(bar_area_h * 0.35);

    let mut cur_x = start_x;
    for (i, item) in cols.iter().enumerate() {
        if i > 0 {
            cur_x += if item.group != cols[i - 1].group {
                base_gap * 2.2
            } else {
                base_gap
            };
        }
        let col_r = Rect::from_min_size(Pos2::new(cur_x, rect.top()), Vec2::new(bar_w, bar_area_h));
        let hit_r = Rect::from_min_size(Pos2::new(cur_x, rect.top()), Vec2::new(bar_w, rect.height()));
        let is_hov = pointer_pos.is_some_and(|p| hit_r.expand2(Vec2::new(base_gap * 0.45, 0.0)).contains(p));
        if is_hov {
            hovered_idx = Some(i);
        }

        // 柱状底槽（悬停微提亮）
        painter.rect_filled(col_r, rad, if is_hov { pal.track_bg } else { pal.well_bg });

        let t = item.value_01.clamp(0.0, 1.0);
        let fill_h = (bar_area_h * t).max(rest_h);
        let col = pal.load_color(item.color, Some(t));
        let fg_r = Rect::from_min_size(
            Pos2::new(cur_x, col_r.bottom() - fill_h),
            Vec2::new(bar_w, fill_h),
        );
        painter.rect_filled(fg_r, rad.min(fill_h * 0.5), col);

        // 近期峰值细白刻度线（宽度足够时绘制）
        if let Some(tk) = item.tick_01 {
            if bar_w >= 3.6 * s && tk > 0.04 {
                let ty = (col_r.bottom() - (tk.clamp(0.0, 1.0) * (bar_area_h - 3.0 * s)) - 1.5 * s)
                    .clamp(col_r.top() + 2.0 * s, col_r.bottom() - 2.0 * s);
                let inset = (bar_w * 0.22).max(1.0);
                painter.line_segment(
                    [Pos2::new(cur_x + inset, ty), Pos2::new(cur_x + bar_w - inset, ty)],
                    Stroke::new((1.1 * s).clamp(0.9, 1.5), pal.tick_ink),
                );
            }
        }

        if show_labels {
            if let Some(lbl) = item.label {
                let g = painter.layout_no_wrap(
                    lbl.to_owned(),
                    tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s),
                    if is_hov { pal.value_ink } else { pal.sub_ink },
                );
                if g.size().x <= bar_w + base_gap * 1.4 {
                    paint_crisp_galley(
                        painter,
                        Pos2::new(col_r.center().x - g.size().x * 0.5, col_r.bottom() + 1.5 * s),
                        g,
                        if is_hov { pal.value_ink } else { pal.sub_ink },
                    );
                }
            }
        }

        cur_x += bar_w;
    }

    hovered_idx
}

/// GPU 显存宽块：底部珊瑚粉上升表示 GPU 负载，顶部字样 + 横向刻度线表示显存占用。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_gpu_vram_block(
    painter: &egui::Painter,
    rect: Rect,
    gpu_frac: Option<f32>,
    vram_frac: Option<f32>,
    vram_label: &str,
    hovered: bool,
    pal: &PerfPalette,
    s: f32,
) {
    let rad = (6.5 * s).min(rect.width() * 0.24);
    painter.rect_filled(rect, rad, if hovered { pal.track_bg } else { pal.well_bg });

    let fill_h = match gpu_frac {
        Some(f) => (rect.height() * f.clamp(0.0, 1.0)).max(4.0 * s),
        None => 3.5 * s,
    };
    let gpu_col = pal.load_color(pal.gpu_accent, gpu_frac);
    let fg_r = Rect::from_min_size(
        Pos2::new(rect.left(), rect.bottom() - fill_h),
        Vec2::new(rect.width(), fill_h),
    );
    painter.rect_filled(
        fg_r,
        rad.min(fill_h * 0.5),
        if gpu_frac.is_some() {
            gpu_col
        } else {
            linear_premul(pal.gpu_accent, 0.35)
        },
    );

    // 顶部居中显存标签（优先显示 "显存 43%"，宽度不足时自动退化为紧凑百分比）
    let mut text_rect: Option<Rect> = None;
    if !vram_label.is_empty() && rect.height() >= 24.0 * s {
        let mut g = painter.layout_no_wrap(
            vram_label.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s),
            pal.title_ink,
        );
        if g.size().x > rect.width() - 4.0 * s {
            if let Some(short) = vram_label.split_whitespace().last() {
                g = painter.layout_no_wrap(
                    short.to_owned(),
                    tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s),
                    pal.title_ink,
                );
            }
        }
        if g.size().x <= rect.width() - 4.0 * s {
            let pos = Pos2::new(
                rect.center().x - g.size().x * 0.5,
                rect.top() + 3.5 * s,
            );
            text_rect = Some(Rect::from_min_size(pos, g.size()));
            paint_crisp_galley(painter, pos, g, pal.title_ink);
        }
    }

    // 显存占用横刻度线：若穿过顶部文字则自动让开文字宽度
    if let Some(vf) = vram_frac {
        let ty = (rect.bottom() - vf.clamp(0.0, 1.0) * (rect.height() - 4.0 * s) - 2.0 * s)
            .clamp(rect.top() + 3.0 * s, rect.bottom() - 3.0 * s);
        let lx = rect.left() + rect.width() * 0.18;
        let rx = rect.right() - rect.width() * 0.18;
        let stroke = Stroke::new((1.35 * s).clamp(1.0, 1.8), pal.tick_ink);
        if let Some(tr) = text_rect {
            if ty >= tr.top() - 2.0 && ty <= tr.bottom() + 2.0 && tr.right() > lx && tr.left() < rx
            {
                if tr.left() - 2.0 > lx {
                    painter.line_segment([Pos2::new(lx, ty), Pos2::new(tr.left() - 2.0, ty)], stroke);
                }
                if tr.right() + 2.0 < rx {
                    painter.line_segment([Pos2::new(tr.right() + 2.0, ty), Pos2::new(rx, ty)], stroke);
                }
            } else {
                painter.line_segment([Pos2::new(lx, ty), Pos2::new(rx, ty)], stroke);
            }
        } else {
            painter.line_segment([Pos2::new(lx, ty), Pos2::new(rx, ty)], stroke);
        }
    }
}

/// 双层内存条：上主条（已用 + 浅色文件缓存），下细线（已提交虚拟内存）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_memory_bars(
    painter: &egui::Painter,
    rect: Rect,
    used_frac: Option<f32>,
    cached_frac: Option<f32>,
    commit_frac: Option<f32>,
    show_remaining: bool,
    pal: &PerfPalette,
    s: f32,
) {
    let main_h = 3.6 * s;
    let sub_h = 1.7 * s;
    let gap = 2.4 * s;
    let total_h = main_h + gap + sub_h;
    let top_y = rect.center().y - total_h * 0.5;

    let main_r = Rect::from_min_size(Pos2::new(rect.left(), top_y), Vec2::new(rect.width(), main_h));
    let rad = main_h * 0.5;
    painter.rect_filled(main_r, rad, pal.track_bg);

    let bar_col = pal.load_color(pal.ram_accent, used_frac);
    if let Some(uf) = used_frac {
        let u = uf.clamp(0.0, 1.0);
        let c = cached_frac.unwrap_or(0.0).clamp(0.0, 1.0);
        if show_remaining {
            let avail_w = (1.0 - u).clamp(0.0, 1.0) * main_r.width();
            let cache_w = (c * main_r.width()).min(avail_w);
            let open_w = (avail_w - cache_w).max(0.0);
            if avail_w > 1.0 {
                painter.rect_filled(
                    Rect::from_min_size(main_r.min, Vec2::new(avail_w.max(main_h), main_h)),
                    rad,
                    linear_premul(bar_col, 0.36),
                );
            }
            if open_w > 0.5 {
                painter.rect_filled(
                    Rect::from_min_size(main_r.min, Vec2::new(open_w.max(main_h), main_h)),
                    rad,
                    bar_col,
                );
            }
        } else {
            let used_w = u * main_r.width();
            let cached_end = ((u + c).clamp(0.0, 1.0)) * main_r.width();
            if cached_end > used_w + 1.0 {
                painter.rect_filled(
                    Rect::from_min_size(main_r.min, Vec2::new(cached_end, main_h)),
                    rad,
                    linear_premul(bar_col, 0.36),
                );
            }
            if used_w > 0.5 {
                painter.rect_filled(
                    Rect::from_min_size(main_r.min, Vec2::new(used_w.max(main_h), main_h)),
                    rad,
                    bar_col,
                );
            }
        }
    }

    let sub_r = Rect::from_min_size(
        Pos2::new(rect.left(), top_y + main_h + gap),
        Vec2::new(rect.width(), sub_h),
    );
    painter.rect_filled(sub_r, sub_h * 0.5, pal.well_bg);
    if let Some(cf) = commit_frac {
        let w = (cf.clamp(0.0, 1.0) * sub_r.width()).max(if cf > 0.01 { 2.0 * s } else { 0.0 });
        if w > 0.5 {
            painter.rect_filled(
                Rect::from_min_size(sub_r.min, Vec2::new(w, sub_h)),
                sub_h * 0.5,
                pal.muted_ink,
            );
        }
    }
}

/// 多分区按容量比例分段的硬盘占用条（单盘时绘整条，多盘按 `total_gb` 比例分段）。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_segmented_disk_bar(
    painter: &egui::Painter,
    rect: Rect,
    disks: &[DiskDriveItem],
    fallback_used_pct: Option<f32>,
    show_remaining: bool,
    pal: &PerfPalette,
    s: f32,
) {
    let bar_h = 3.6 * s;
    let rad = bar_h * 0.5;
    let y = rect.center().y - bar_h * 0.5;

    if disks.is_empty() {
        let r = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), bar_h));
        painter.rect_filled(r, rad, pal.track_bg);
        if let Some(pct) = fallback_used_pct {
            let used = (pct / 100.0).clamp(0.0, 1.0);
            let shown = if show_remaining { 1.0 - used } else { used };
            let fill_w = (r.width() * shown).max(if shown > 0.01 { bar_h } else { 0.0 });
            if fill_w > 0.5 {
                let col = pal.load_color(pal.disk_accent, Some(used));
                painter.rect_filled(Rect::from_min_size(r.min, Vec2::new(fill_w, bar_h)), rad, col);
            }
        }
        return;
    }

    let shown_disks: Vec<&DiskDriveItem> = disks.iter().take(4).collect();
    let gap = 2.5 * s;
    let avail = (rect.width() - gap * (shown_disks.len().saturating_sub(1) as f32)).max(8.0);
    let sum_gb: f32 = shown_disks.iter().map(|d| d.total_gb.max(1.0)).sum();
    let mut x = rect.left();
    for (idx, d) in shown_disks.iter().enumerate() {
        let seg_w = if idx + 1 == shown_disks.len() {
            (rect.right() - x).max(4.0)
        } else {
            (avail * (d.total_gb.max(1.0) / sum_gb)).max(8.0 * s).min(rect.right() - x)
        };
        let seg_r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(seg_w, bar_h));
        painter.rect_filled(seg_r, rad, pal.track_bg);
        let used = (d.used_pct / 100.0).clamp(0.0, 1.0);
        let shown = if show_remaining { 1.0 - used } else { used };
        let fill_w = (seg_w * shown).max(if shown > 0.01 { bar_h.min(seg_w) } else { 0.0 });
        if fill_w > 0.5 {
            let col = pal.load_color(pal.disk_accent, Some(used));
            painter.rect_filled(
                Rect::from_min_size(seg_r.min, Vec2::new(fill_w, bar_h)),
                rad,
                col,
            );
        }
        x += seg_w + gap;
    }
}

/// 矢量下载箭头 `↓` / 上传箭头 `↑`。
pub(super) fn paint_rate_arrow(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    down: bool,
    color: Color32,
) {
    let h = size * 0.44;
    let w = size * 0.34;
    let stroke = Stroke::new((size * 0.14).clamp(1.1, 1.7), color);
    let top = Pos2::new(center.x, center.y - h);
    let bot = Pos2::new(center.x, center.y + h);
    painter.line_segment([top, bot], stroke);
    if down {
        painter.line_segment([Pos2::new(center.x - w, center.y + h * 0.2), bot], stroke);
        painter.line_segment([Pos2::new(center.x + w, center.y + h * 0.2), bot], stroke);
    } else {
        painter.line_segment([Pos2::new(center.x - w, center.y - h * 0.2), top], stroke);
        painter.line_segment([Pos2::new(center.x + w, center.y - h * 0.2), top], stroke);
    }
}

/// 矢量硬盘读写箭头（带底线，区别于网络箭头：离线上箭头 = 读，落线下箭头 = 写）。
pub(super) fn paint_disk_io_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    is_read: bool,
    color: Color32,
) {
    let half = size * 0.44;
    let w = size * 0.32;
    let stroke = Stroke::new((size * 0.13).clamp(1.0, 1.5), color);
    let line_y = center.y + half;
    painter.line_segment(
        [
            Pos2::new(center.x - half * 0.85, line_y),
            Pos2::new(center.x + half * 0.85, line_y),
        ],
        stroke,
    );
    let top = Pos2::new(center.x, center.y - half);
    let tip_bot = Pos2::new(center.x, line_y - size * 0.18);
    painter.line_segment([top, tip_bot], stroke);
    if is_read {
        painter.line_segment([Pos2::new(center.x - w, top.y + w * 0.9), top], stroke);
        painter.line_segment([Pos2::new(center.x + w, top.y + w * 0.9), top], stroke);
    } else {
        painter.line_segment([Pos2::new(center.x - w, tip_bot.y - w * 0.9), tip_bot], stroke);
        painter.line_segment([Pos2::new(center.x + w, tip_bot.y - w * 0.9), tip_bot], stroke);
    }
}

/// 矢量闪电符号（功耗行首）。
pub(super) fn paint_bolt_glyph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let r = size * 0.48;
    let pts = [
        Pos2::new(center.x + r * 0.12, center.y - r),
        Pos2::new(center.x - r * 0.62, center.y + r * 0.12),
        Pos2::new(center.x - r * 0.02, center.y + r * 0.12),
        Pos2::new(center.x - r * 0.18, center.y + r),
        Pos2::new(center.x + r * 0.62, center.y - r * 0.12),
        Pos2::new(center.x + r * 0.02, center.y - r * 0.12),
    ];
    painter.add(egui::Shape::convex_polygon(
        vec![pts[0], pts[1], pts[2], pts[5]],
        color,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![pts[2], pts[3], pts[4], pts[5]],
        color,
        Stroke::NONE,
    ));
}

/// 矢量电池图标（带正极凸起、实心电量条与充电状态角标）。
pub(super) fn paint_battery_glyph(
    painter: &egui::Painter,
    rect: Rect,
    pct: u8,
    charging: bool,
    fill_col: Color32,
    outline_col: Color32,
    s: f32,
) {
    let nub_w = 1.6 * s;
    let body = Rect::from_min_max(rect.min, Pos2::new(rect.right() - nub_w - 0.8 * s, rect.bottom()));
    let rad = 2.2 * s;
    painter.rect_stroke(
        body,
        rad,
        Stroke::new((1.1 * s).clamp(0.9, 1.4), outline_col),
        egui::StrokeKind::Inside,
    );
    let nub_h = body.height() * 0.42;
    let nub = Rect::from_min_size(
        Pos2::new(body.right() + 0.6 * s, body.center().y - nub_h * 0.5),
        Vec2::new(nub_w, nub_h),
    );
    painter.rect_filled(nub, 0.8 * s, outline_col);

    let inner = body.shrink(1.8 * s);
    let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
    let fw = (inner.width() * frac).max(if pct > 0 { 1.5 * s } else { 0.0 });
    if fw > 0.3 {
        painter.rect_filled(
            Rect::from_min_size(inner.min, Vec2::new(fw, inner.height())),
            1.0 * s,
            fill_col,
        );
    }
    if charging {
        paint_bolt_glyph(painter, body.center(), body.height() * 0.72, Color32::WHITE);
    }
}
