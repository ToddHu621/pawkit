//! 性能页右侧无边框活跃进程榜（CPU / 内存 / GPU 分段排序 + 悬停锁定防跳行）。

use super::palette::PerfPalette;
use super::PerfProcessSort;
use crate::assist::{PerfSnapshot, ProcessPerfItem};
use crate::ui::paw_panel::tab_helpers::fit_single_line_galley;
use crate::ui::paw_panel::{paint_crisp_galley, PawPanelState};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use eframe::egui::{self, CursorIcon, Pos2, Rect, Sense, Vec2};

fn clean_proc_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_suffix(".exe")
        .or_else(|| trimmed.strip_suffix(".EXE"))
        .unwrap_or(trimmed)
}

fn format_mem_compact(mem_mb: f32) -> String {
    if mem_mb >= 1024.0 {
        format!("{:.1}G", mem_mb / 1024.0)
    } else {
        format!("{:.0}M", mem_mb)
    }
}

fn format_proc_pct(pct: f32) -> String {
    if pct >= 10.0 {
        format!("{pct:.0}%")
    } else if pct >= 0.1 {
        format!("{pct:.1}%")
    } else {
        "0%".into()
    }
}

fn sort_processes_for_view(
    items: &[ProcessPerfItem],
    sort: PerfProcessSort,
) -> Vec<ProcessPerfItem> {
    let mut out = items.to_vec();
    match sort {
        PerfProcessSort::Cpu => out.sort_by(|a, b| {
            b.cpu_pct
                .total_cmp(&a.cpu_pct)
                .then_with(|| b.mem_mb.total_cmp(&a.mem_mb))
                .then_with(|| a.pid.cmp(&b.pid))
        }),
        PerfProcessSort::Memory => out.sort_by(|a, b| {
            b.mem_mb
                .total_cmp(&a.mem_mb)
                .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
                .then_with(|| a.pid.cmp(&b.pid))
        }),
        PerfProcessSort::Gpu => out.sort_by(|a, b| {
            b.gpu_pct
                .unwrap_or(-1.0)
                .total_cmp(&a.gpu_pct.unwrap_or(-1.0))
                .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
                .then_with(|| b.mem_mb.total_cmp(&a.mem_mb))
        }),
    }
    out
}


impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_right_process_list(
        &mut self,
        ui: &mut egui::Ui,
        right_r: Rect,
        snap: &PerfSnapshot,
        pointer_pos: Option<Pos2>,
        loc: crate::ui::i18n::AppLocale,
        pal: &PerfPalette,
        s: f32,
        hover_detail: &mut Option<(Rect, String)>,
    ) {
        let is_en = loc.is_english();
        let has_gpu = snap.has_process_gpu();
        if self.perf_tab.sort == PerfProcessSort::Gpu && !has_gpu {
            self.perf_tab.sort = PerfProcessSort::Cpu;
        }

        // ==================== 顶部排序胶囊（CPU | 内存 | GPU） ====================
        let hdr_h = 19.0 * s;
        let hdr_r = Rect::from_min_size(right_r.min, Vec2::new(right_r.width(), hdr_h));
        let mut pills: Vec<(PerfProcessSort, &str)> = vec![
            (PerfProcessSort::Cpu, "CPU"),
            (PerfProcessSort::Memory, if is_en { "RAM" } else { "内存" }),
        ];
        if has_gpu {
            pills.push((PerfProcessSort::Gpu, "GPU"));
        }

        let pill_font = tfont_w(Surface::Panel, TypeRole::Axis, Weight::Semibold, s);
        let pill_pad_x = 6.5 * s;
        let pill_widths: Vec<f32> = pills
            .iter()
            .map(|(_, lbl)| {
                let tw = ui
                    .painter()
                    .layout_no_wrap((*lbl).to_owned(), pill_font.clone(), pal.value_ink)
                    .size()
                    .x;
                (tw + pill_pad_x * 2.0).max(28.0 * s)
            })
            .collect();
        let pill_gap = 2.0 * s;
        let seg_pad = 2.0 * s;
        let seg_w = pill_widths.iter().sum::<f32>()
            + pill_gap * (pills.len().saturating_sub(1) as f32)
            + seg_pad * 2.0;
        let seg_r = Rect::from_min_size(
            Pos2::new((hdr_r.right() - seg_w).max(hdr_r.left()), hdr_r.top() + 0.5 * s),
            Vec2::new(seg_w.min(hdr_r.width()), hdr_h - 1.0 * s),
        );
        ui.painter().rect_filled(seg_r, seg_r.height() * 0.5, pal.pill_track);

        let mut px = seg_r.left() + seg_pad;
        for (idx, &(sort_kind, lbl)) in pills.iter().enumerate() {
            let pw = pill_widths[idx];
            let pr = Rect::from_min_size(
                Pos2::new(px, seg_r.top() + seg_pad),
                Vec2::new(pw, seg_r.height() - seg_pad * 2.0),
            );
            let resp = ui
                .interact(pr, ui.id().with(("perf_proc_sort", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let active = self.perf_tab.sort == sort_kind;
            if active {
                ui.painter().rect_filled(pr, pr.height() * 0.5, pal.pill_active);
            } else if resp.hovered() {
                ui.painter().rect_filled(pr, pr.height() * 0.5, pal.row_hover);
            }
            let col = if active { pal.value_ink } else { pal.sub_ink };
            let g = ui
                .painter()
                .layout_no_wrap(lbl.to_owned(), pill_font.clone(), col);
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(pr.center().x - g.size().x * 0.5, pr.center().y - g.size().y * 0.5),
                g,
                col,
            );
            if resp.clicked() {
                self.perf_tab.sort = sort_kind;
                self.perf_tab.holding_processes = false;
            }
            px += pw + pill_gap;
        }

        // ==================== 进程列表区域（最多 7 行，悬停锁定顺序不跳行） ====================
        let rows_r = Rect::from_min_max(
            Pos2::new(right_r.left(), hdr_r.bottom() + 4.0 * s),
            right_r.max,
        );
        if snap.top_processes.is_empty() {
            let empty_g = ui.painter().layout_no_wrap(
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::PerfSamplingProcs).to_owned(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                pal.sub_ink,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    rows_r.center().x - empty_g.size().x * 0.5,
                    rows_r.center().y - empty_g.size().y * 0.5,
                ),
                empty_g,
                pal.sub_ink,
            );
            return;
        }

        let pointer_over_list = pointer_pos.is_some_and(|p| rows_r.contains(p));
        let display_list: Vec<ProcessPerfItem> = if pointer_over_list && self.perf_tab.holding_processes && !self.perf_tab.held_processes.is_empty() {
            // 悬停期间锁定行序，但仍就地刷新每行实时数值
            self.perf_tab
                .held_processes
                .iter()
                .map(|old| {
                    snap.top_processes
                        .iter()
                        .find(|cur| cur.name.eq_ignore_ascii_case(&old.name))
                        .cloned()
                        .unwrap_or_else(|| old.clone())
                })
                .collect()
        } else {
            let sorted = sort_processes_for_view(&snap.top_processes, self.perf_tab.sort);
            if pointer_over_list {
                self.perf_tab.held_processes = sorted.clone();
                self.perf_tab.holding_processes = true;
            } else {
                self.perf_tab.holding_processes = false;
            }
            sorted
        };

        let max_rows = 7usize;
        let row_h = (rows_r.height() / max_rows as f32).max(17.5 * s);
        let show_three_cols = has_gpu && rows_r.width() >= 164.0 * s;
        let gpu_col_w = if show_three_cols { 26.0 * s } else { 0.0 };
        let mem_col_w = 31.0 * s;
        let pri_col_w = 26.0 * s;
        let stats_w = pri_col_w + mem_col_w + gpu_col_w + 4.0 * s;
        let dot_w = 7.0 * s;
        let name_max_w = (rows_r.width() - stats_w - dot_w - 5.0 * s).max(46.0 * s);

        for (idx, item) in display_list.iter().take(max_rows).enumerate() {
            let ry = rows_r.top() + idx as f32 * row_h;
            let row_rect = Rect::from_min_size(
                Pos2::new(rows_r.left(), ry),
                Vec2::new(rows_r.width(), row_h),
            );
            let row_resp = ui.interact(
                row_rect,
                ui.id().with(("perf_proc_row", idx, item.pid)),
                Sense::hover(),
            );
            if row_resp.hovered() {
                ui.painter().rect_filled(
                    row_rect.shrink2(Vec2::new(0.0, 0.8 * s)),
                    4.5 * s,
                    pal.row_hover,
                );
            }

            let cy = row_rect.center().y;
            let dot_col = match self.perf_tab.sort {
                PerfProcessSort::Cpu => {
                    if item.cpu_pct >= 25.0 {
                        pal.danger_ink
                    } else if item.cpu_pct >= 8.0 {
                        pal.cpu_accent
                    } else {
                        pal.track_bg
                    }
                }
                PerfProcessSort::Memory => {
                    if item.mem_mb >= 2048.0 {
                        pal.warn_ink
                    } else if item.mem_mb >= 512.0 {
                        pal.ram_accent
                    } else {
                        pal.track_bg
                    }
                }
                PerfProcessSort::Gpu => {
                    let g = item.gpu_pct.unwrap_or(0.0);
                    if g >= 30.0 {
                        pal.danger_ink
                    } else if g >= 5.0 {
                        pal.gpu_accent
                    } else {
                        pal.track_bg
                    }
                }
            };
            ui.painter().circle_filled(
                Pos2::new(row_rect.left() + 3.5 * s, cy),
                2.0 * s,
                dot_col,
            );

            let clean_name = clean_proc_name(&item.name);
            let name_g = fit_single_line_galley(
                ui.painter(),
                clean_name,
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                pal.value_ink,
                name_max_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(row_rect.left() + dot_w + 1.5 * s, cy - name_g.size().y * 0.5),
                name_g,
                pal.value_ink,
            );

            let mem_txt = format_mem_compact(item.mem_mb);
            let mem_active = self.perf_tab.sort == PerfProcessSort::Memory;
            let mem_col = if mem_active { pal.value_ink } else { pal.sub_ink };
            let mem_g = ui.painter().layout_no_wrap(
                mem_txt,
                tfont_w(
                    Surface::Panel,
                    TypeRole::Caption,
                    if mem_active { Weight::Semibold } else { Weight::Regular },
                    s,
                ),
                mem_col,
            );

            if show_three_cols {
                let cpu_active = self.perf_tab.sort == PerfProcessSort::Cpu;
                let gpu_active = self.perf_tab.sort == PerfProcessSort::Gpu;
                let cpu_col = if item.cpu_pct >= 30.0 {
                    pal.danger_ink
                } else if cpu_active {
                    pal.value_ink
                } else {
                    pal.sub_ink
                };
                let cpu_g = ui.painter().layout_no_wrap(
                    format_proc_pct(item.cpu_pct),
                    tfont_w(
                        Surface::Panel,
                        TypeRole::Caption,
                        if cpu_active { Weight::Semibold } else { Weight::Regular },
                        s,
                    ),
                    cpu_col,
                );
                let gpu_str = item
                    .gpu_pct
                    .filter(|&g| g >= 0.1)
                    .map_or_else(|| "—".into(), format_proc_pct);
                let gpu_col = if gpu_active { pal.gpu_accent } else { pal.sub_ink };
                let gpu_g = ui.painter().layout_no_wrap(
                    gpu_str,
                    tfont_w(
                        Surface::Panel,
                        TypeRole::Caption,
                        if gpu_active { Weight::Semibold } else { Weight::Regular },
                        s,
                    ),
                    gpu_col,
                );
                let gpu_right = row_rect.right() - 2.0 * s;
                let mem_right = gpu_right - gpu_col_w - 2.0 * s;
                let cpu_right = mem_right - mem_col_w - 2.0 * s;
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(cpu_right - cpu_g.size().x, cy - cpu_g.size().y * 0.5),
                    cpu_g,
                    cpu_col,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(mem_right - mem_g.size().x, cy - mem_g.size().y * 0.5),
                    mem_g,
                    mem_col,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(gpu_right - gpu_g.size().x, cy - gpu_g.size().y * 0.5),
                    gpu_g,
                    gpu_col,
                );
            } else {
                // 标准 2 列：主排序列（CPU 或 GPU）+ 内存列
                let (pri_txt, pri_col, pri_bold) = if self.perf_tab.sort == PerfProcessSort::Gpu {
                    let g = item.gpu_pct.unwrap_or(0.0);
                    (
                        if g >= 0.1 { format_proc_pct(g) } else { "—".into() },
                        pal.gpu_accent,
                        true,
                    )
                } else {
                    let cpu_active = self.perf_tab.sort == PerfProcessSort::Cpu;
                    let c = if item.cpu_pct >= 30.0 {
                        pal.danger_ink
                    } else if cpu_active {
                        pal.value_ink
                    } else {
                        pal.sub_ink
                    };
                    (format_proc_pct(item.cpu_pct), c, cpu_active)
                };
                let pri_g = ui.painter().layout_no_wrap(
                    pri_txt,
                    tfont_w(
                        Surface::Panel,
                        TypeRole::Caption,
                        if pri_bold { Weight::Semibold } else { Weight::Regular },
                        s,
                    ),
                    pri_col,
                );
                let mem_right = row_rect.right() - 2.0 * s;
                let pri_right = mem_right - mem_col_w - 3.0 * s;
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(pri_right - pri_g.size().x, cy - pri_g.size().y * 0.5),
                    pri_g,
                    pri_col,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(mem_right - mem_g.size().x, cy - mem_g.size().y * 0.5),
                    mem_g,
                    mem_col,
                );
            }

            if row_resp.hovered() {
                let count_tag = if item.instance_count > 1 {
                    format!(" ×{}", item.instance_count)
                } else {
                    String::new()
                };
                let gpu_line = item.gpu_pct.map_or_else(String::new, |g| format!(" · GPU {g:.1}%"));
                let tip = format!(
                    "{clean_name}{count_tag} · CPU {:.1}% · {}{gpu_line}",
                    item.cpu_pct,
                    format_mem_compact(item.mem_mb)
                );
                *hover_detail = Some((row_rect, tip));
            }
        }
    }

}
