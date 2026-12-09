//! 性能页左侧 6 条无边框实时遥测带（CPU/GPU 主副仪表盘、多核柱阵/显存块、内存双层条、网络双半区、磁盘活动框、功耗与电池）。

use super::palette::PerfPalette;
use super::primitives::{
    paint_battery_glyph, paint_bolt_glyph, paint_column_graph, paint_disk_io_glyph,
    paint_drive_box, paint_gpu_vram_block, paint_memory_bars, paint_open_dial, paint_rate_arrow,
    paint_segmented_disk_bar, paint_sparkline, ColumnSpec,
};
use super::PerfPrimaryGauge;
use crate::assist::{PerfSnapshot, PERF_HISTORY_LEN};
use crate::config::Settings;
use crate::ui::paw_panel::{paint_crisp_galley, PawFrameOutput, PawPanelState};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Vec2};

fn clean_gpu_label(raw: Option<&str>) -> String {
    let Some(name) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return "GPU".into();
    };
    name.replace("NVIDIA GeForce ", "")
        .replace("AMD Radeon ", "")
        .replace("Intel(R) ", "")
        .replace(" Laptop GPU", " Laptop")
        .replace("(TM)", "")
        .trim()
        .to_owned()
}

fn format_pct_digits(pct: Option<f32>) -> (String, &'static str) {
    match pct {
        Some(v) => (format!("{:.0}", v.clamp(0.0, 100.0)), "%"),
        None => ("--".into(), ""),
    }
}

fn drive_box_label(snap: &PerfSnapshot) -> String {
    match snap.disks.len() {
        0 => "C".into(),
        1 => snap.disks[0].letter.clone(),
        2 => format!("{} {}", snap.disks[0].letter, snap.disks[1].letter),
        n => format!("{} +{}", snap.disks[0].letter, n - 1),
    }
}

fn overall_disk_used_pct(snap: &PerfSnapshot) -> Option<f32> {
    if snap.disks.is_empty() {
        return snap.disk_used_pct;
    }
    if snap.disks.len() == 1 {
        return Some(snap.disks[0].used_pct);
    }
    let total: f32 = snap.disks.iter().map(|d| d.total_gb).sum();
    if total <= 0.1 {
        return snap.disk_used_pct;
    }
    let free: f32 = snap.disks.iter().map(|d| d.free_gb).sum();
    Some((((total - free) / total) * 100.0).clamp(0.0, 100.0))
}


impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_left_telemetry_bands(
        &mut self,
        ui: &mut egui::Ui,
        left_r: Rect,
        snap: &PerfSnapshot,
        settings: &Settings,
        sys_bat: Option<(u8, bool)>,
        pointer_pos: Option<Pos2>,
        loc: crate::ui::i18n::AppLocale,
        pal: &PerfPalette,
        s: f32,
        out: &mut PawFrameOutput,
        hover_detail: &mut Option<(Rect, String)>,
    ) {
        let is_en = loc.is_english();
        let mut y = left_r.top();

        // ==================== Band 1: 主/副 270° 开口仪表盘 + 趋势折线 ====================
        let head_h = 24.0 * s;
        let head_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(left_r.width(), head_h));
        let cpu_primary = self.perf_tab.primary == PerfPrimaryGauge::Cpu;
        let primary_val = if cpu_primary { snap.cpu_pct } else { snap.gpu_pct };
        let primary_temp = if cpu_primary { snap.cpu_temp_c } else { snap.gpu_temp_c };
        let primary_hist = if cpu_primary { &snap.cpu_history } else { &snap.gpu_history };
        let primary_letter = if cpu_primary { "C" } else { "G" };
        let primary_base = if cpu_primary { pal.cpu_accent } else { pal.gpu_accent };
        let primary_frac = primary_val.map(|v| (v / 100.0).clamp(0.0, 1.0));

        let sec_val = if cpu_primary { snap.gpu_pct } else { snap.cpu_pct };
        let sec_temp = if cpu_primary { snap.gpu_temp_c } else { snap.cpu_temp_c };
        let sec_letter = if cpu_primary { "G" } else { "C" };
        let sec_base = if cpu_primary { pal.gpu_accent } else { pal.cpu_accent };
        let sec_frac = sec_val.map(|v| (v / 100.0).clamp(0.0, 1.0));

        // 左侧大号主仪表
        let big_dial_d = 17.5 * s;
        let big_cy = head_r.center().y;
        paint_open_dial(
            ui.painter(),
            Pos2::new(head_r.left() + big_dial_d * 0.5, big_cy),
            big_dial_d,
            1.8 * s,
            primary_letter,
            tfont_w(Surface::Panel, TypeRole::Axis, Weight::Bold, s),
            primary_frac,
            pal.load_color(primary_base, primary_frac),
            pal.track_bg,
            pal.value_ink,
        );
        let (p_num, p_unit) = format_pct_digits(primary_val);
        let num_col = if primary_frac.is_some_and(|v| v >= 0.88) {
            pal.danger_ink
        } else {
            pal.value_ink
        };
        let num_g = ui.painter().layout_no_wrap(
            p_num,
            tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, s),
            num_col,
        );
        let unit_g = ui.painter().layout_no_wrap(
            p_unit.to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            pal.sub_ink,
        );
        let mut cursor_x = head_r.left() + big_dial_d + 5.0 * s;
        let num_y = big_cy - num_g.size().y * 0.52;
        let num_bot = num_y + num_g.size().y;
        let num_w = num_g.size().x;
        paint_crisp_galley(ui.painter(), Pos2::new(cursor_x, num_y), num_g, num_col);
        cursor_x += num_w;
        if !p_unit.is_empty() {
            let uw = unit_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(cursor_x + 1.5 * s, num_bot - unit_g.size().y - 2.2 * s),
                unit_g,
                pal.sub_ink,
            );
            cursor_x += uw + 2.0 * s;
        }
        if let Some(tc) = primary_temp {
            let tcol = pal.temp_color(tc);
            let tg = ui.painter().layout_no_wrap(
                format!("{tc:.0}°C"),
                tfont(Surface::Panel, TypeRole::Caption, s),
                tcol,
            );
            let tw = tg.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(cursor_x + 3.5 * s, num_bot - tg.size().y - 2.2 * s),
                tg,
                tcol,
            );
            cursor_x += tw + 4.0 * s;
        }

        // 右侧副仪表（点击互换 CPU / GPU 主视图）
        let (s_num, s_unit) = format_pct_digits(sec_val);
        let s_dial_d = 13.5 * s;
        let s_val_g = ui.painter().layout_no_wrap(
            format!("{s_num}{s_unit}"),
            tfont_w(Surface::Panel, TypeRole::Headline, Weight::Semibold, s),
            pal.value_ink,
        );
        let show_sec_temp = sec_temp.is_some() && head_r.width() >= 218.0 * s;
        let s_temp_g = if show_sec_temp {
            sec_temp.map(|tc| {
                let col = pal.temp_color(tc);
                (
                    ui.painter().layout_no_wrap(
                        format!("{tc:.0}°C"),
                        tfont(Surface::Panel, TypeRole::Axis, s),
                        col,
                    ),
                    col,
                )
            })
        } else {
            None
        };
        let sec_content_w = s_dial_d
            + 3.5 * s
            + s_val_g.size().x
            + s_temp_g
                .as_ref()
                .map_or(0.0, |(g, _)| 3.0 * s + g.size().x);
        let sec_rect = Rect::from_min_max(
            Pos2::new(head_r.right() - sec_content_w - 4.0 * s, head_r.top() + 1.5 * s),
            Pos2::new(head_r.right(), head_r.bottom() - 1.5 * s),
        );
        let sec_resp = ui
            .interact(sec_rect, ui.id().with("perf_swap_secondary"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if sec_resp.hovered() {
            ui.painter().rect_filled(sec_rect, 6.0 * s, pal.row_hover);
        }
        let sec_start_x = sec_rect.left() + 2.0 * s;
        paint_open_dial(
            ui.painter(),
            Pos2::new(sec_start_x + s_dial_d * 0.5, big_cy),
            s_dial_d,
            1.45 * s,
            sec_letter,
            tfont_w(Surface::Panel, TypeRole::Axis, Weight::Bold, s),
            sec_frac,
            pal.load_color(sec_base, sec_frac),
            pal.track_bg,
            pal.value_ink,
        );
        let mut sx = sec_start_x + s_dial_d + 3.5 * s;
        let s_val_w = s_val_g.size().x;
        let s_val_h = s_val_g.size().y;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(sx, big_cy - s_val_h * 0.5),
            s_val_g,
            pal.value_ink,
        );
        sx += s_val_w;
        if let Some((tg, col)) = s_temp_g {
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sx + 3.0 * s, big_cy - tg.size().y * 0.48),
                tg,
                col,
            );
        }
        if sec_resp.clicked() {
            self.perf_tab.primary = if cpu_primary {
                PerfPrimaryGauge::Gpu
            } else {
                PerfPrimaryGauge::Cpu
            };
        }
        if sec_resp.hovered() {
            let txt = if cpu_primary {
                let gname = clean_gpu_label(snap.gpu_name.as_deref());
                let gt = snap
                    .gpu_temp_c
                    .map_or_else(String::new, |t| format!(" · {t:.0}°C"));
                if is_en {
                    format!("{gname}{gt} · Click for GPU engines")
                } else {
                    format!("{gname}{gt} · 点击切换 GPU 视图")
                }
            } else if is_en {
                format!("CPU {} cores · Click for CPU view", snap.cpu_cores)
            } else {
                format!("CPU {} 逻辑核 · 点击切回 CPU 视图", snap.cpu_cores)
            };
            *hover_detail = Some((sec_rect, txt));
        }

        // 中段主趋势折线（空间充裕时绘制最近 60 秒动态曲线）
        let spark_left = cursor_x + 7.0 * s;
        let spark_right = sec_rect.left() - 6.0 * s;
        if spark_right - spark_left >= 22.0 * s && primary_hist.len() >= 2 {
            let spark_r = Rect::from_min_max(
                Pos2::new(spark_left, head_r.top() + 4.5 * s),
                Pos2::new(spark_right, head_r.bottom() - 4.5 * s),
            );
            paint_sparkline(
                ui.painter(),
                spark_r,
                primary_hist,
                100.0,
                primary_base,
                0.18,
                1.35 * s,
                PERF_HISTORY_LEN,
            );
        }

        // 主仪表区域悬停内联详情
        let pri_tip_r = Rect::from_min_max(head_r.min, Pos2::new(sec_rect.left() - 2.0 * s, head_r.bottom()));
        let pri_resp = ui.interact(pri_tip_r, ui.id().with("perf_primary_tip"), Sense::hover());
        if pri_resp.hovered() {
            let tip = if cpu_primary {
                let t_str = snap.cpu_temp_c.map_or_else(
                    || if is_en { "Temp --".into() } else { "温度 --".into() },
                    |t| {
                        let src = snap
                            .cpu_temp_source
                            .as_deref()
                            .map(|s| format!(" ({s})"))
                            .unwrap_or_default();
                        format!("{t:.0}°C{src}")
                    },
                );
                if is_en {
                    format!("CPU {} · {} cores · {t_str}", crate::assist::perf_monitor::format_pct_or_dash(snap.cpu_pct), snap.cpu_cores)
                } else {
                    format!("CPU {} · {} 逻辑核 · {t_str}", crate::assist::perf_monitor::format_pct_or_dash(snap.cpu_pct), snap.cpu_cores)
                }
            } else {
                let gname = clean_gpu_label(snap.gpu_name.as_deref());
                let vram = match (snap.gpu_vram_used_mb, snap.gpu_vram_total_mb) {
                    (Some(u), Some(t)) => format!(" · 显存 {:.1}/{:.1}G", u / 1024.0, t / 1024.0),
                    _ => String::new(),
                };
                format!("{gname} {}{vram}", crate::assist::perf_monitor::format_pct_or_dash(snap.gpu_pct))
            };
            *hover_detail = Some((pri_tip_r, tip));
        }

        y += head_h + 4.0 * s;

        // ==================== Band 2: 多核柱状图 / GPU 引擎柱 + 侧边显存块 ====================
        let graph_h = 44.0 * s;
        let mid_gap = 7.0 * s;
        let mini_w = (left_r.width() * 0.255).clamp(44.0 * s, 60.0 * s);
        let main_w = (left_r.width() - mini_w - mid_gap).max(70.0 * s);
        let main_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(main_w, graph_h));
        let mini_r = Rect::from_min_size(
            Pos2::new(main_r.right() + mid_gap, y),
            Vec2::new(mini_w, graph_h),
        );

        let mini_resp = ui
            .interact(mini_r, ui.id().with("perf_mini_block_swap"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);

        if cpu_primary {
            let core_count = snap.per_core_pct.len();
            let split_idx = if core_count >= 12 {
                (core_count * 2) / 3
            } else {
                core_count
            };
            let cols: Vec<ColumnSpec<'_>> = if core_count > 0 {
                snap.per_core_pct
                    .iter()
                    .enumerate()
                    .map(|(i, &pct)| {
                        let is_sec = i >= split_idx;
                        ColumnSpec {
                            value_01: (pct / 100.0).clamp(0.0, 1.0),
                            tick_01: self.perf_tab.core_peaks.get(i).copied(),
                            color: if is_sec {
                                pal.cpu_secondary
                            } else {
                                pal.cpu_accent
                            },
                            group: u8::from(is_sec),
                            label: None,
                        }
                    })
                    .collect()
            } else {
                vec![ColumnSpec {
                    value_01: snap.cpu_pct.map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0)),
                    tick_01: None,
                    color: pal.cpu_accent,
                    group: 0,
                    label: None,
                }]
            };
            let use_matrix = settings.perf_core_display.use_matrix(cols.len())
                || (settings.perf_core_display == crate::config::PerfCoreDisplayMode::Auto
                    && cols.len() > 1
                    && (main_r.width() / cols.len() as f32) < 3.0 * s);
            let hovered_core = paint_column_graph(
                ui.painter(),
                main_r,
                &cols,
                use_matrix,
                false,
                pointer_pos,
                pal,
                s,
            );
            if let Some(ci) = hovered_core {
                if let Some(&pct) = snap.per_core_pct.get(ci) {
                    let peak = self
                        .perf_tab
                        .core_peaks
                        .get(ci)
                        .copied()
                        .unwrap_or(0.0)
                        * 100.0;
                    let tip = if is_en {
                        format!("Core #{ci} · {pct:.0}% (peak {peak:.0}%)")
                    } else {
                        format!("逻辑核 #{ci} · {pct:.0}% · 峰值 {peak:.0}%")
                    };
                    *hover_detail = Some((main_r, tip));
                }
            }

            // 右侧 GPU 显存块
            let vram_frac = snap.gpu_vram_frac();
            let vram_label = match vram_frac {
                Some(vf) => {
                    let pct = (vf * 100.0).round() as u32;
                    if is_en {
                        format!("VRAM {pct}%")
                    } else {
                        format!("显存 {pct}%")
                    }
                }
                None => "GPU".into(),
            };
            paint_gpu_vram_block(
                ui.painter(),
                mini_r,
                snap.gpu_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)),
                vram_frac,
                &vram_label,
                mini_resp.hovered(),
                pal,
                s,
            );
            if mini_resp.clicked() {
                self.perf_tab.primary = PerfPrimaryGauge::Gpu;
            }
            if mini_resp.hovered() {
                let name = clean_gpu_label(snap.gpu_name.as_deref());
                let load = crate::assist::perf_monitor::format_pct_or_dash(snap.gpu_pct);
                let vram_line = match (snap.gpu_vram_used_mb, snap.gpu_vram_total_mb) {
                    (Some(u), Some(t)) => format!(
                        " · {} {:.1}/{:.1}G",
                        if is_en { "VRAM" } else { "显存" },
                        u / 1024.0,
                        t / 1024.0
                    ),
                    _ => String::new(),
                };
                let extra = match (snap.gpu_temp_c, snap.gpu_power_w) {
                    (Some(t), Some(w)) => format!(" · {t:.0}°C {w:.0}W"),
                    (Some(t), None) => format!(" · {t:.0}°C"),
                    (None, Some(w)) => format!(" · {w:.0}W"),
                    _ => String::new(),
                };
                *hover_detail = Some((mini_r, format!("{name} {load}{vram_line}{extra}")));
            }
        } else {
            // GPU 主视图：左列展示各活跃 GPU 引擎柱状图，右列展示紧凑 CPU 多核缩略柱
            let eng_cols: Vec<ColumnSpec<'_>> = if !snap.gpu_engines.is_empty() {
                snap.gpu_engines
                    .iter()
                    .enumerate()
                    .map(|(i, eng)| ColumnSpec {
                        value_01: (eng.pct / 100.0).clamp(0.0, 1.0),
                        tick_01: self.perf_tab.engine_peaks.get(i).copied(),
                        color: pal.gpu_accent,
                        group: 0,
                        label: Some(eng.name.as_str()),
                    })
                    .collect()
            } else {
                vec![ColumnSpec {
                    value_01: snap.gpu_pct.map_or(0.0, |v| (v / 100.0).clamp(0.0, 1.0)),
                    tick_01: None,
                    color: pal.gpu_accent,
                    group: 0,
                    label: Some("GPU"),
                }]
            };
            let hov_eng = paint_column_graph(
                ui.painter(),
                main_r,
                &eng_cols,
                false,
                true,
                pointer_pos,
                pal,
                s,
            );
            if let Some(ei) = hov_eng {
                if let Some(eng) = snap.gpu_engines.get(ei) {
                    *hover_detail = Some((main_r, format!("GPU {} · {:.0}%", eng.name, eng.pct)));
                }
            }

            let mini_cores: Vec<ColumnSpec<'_>> = snap
                .per_core_pct
                .iter()
                .map(|&pct| ColumnSpec {
                    value_01: (pct / 100.0).clamp(0.0, 1.0),
                    tick_01: None,
                    color: pal.cpu_accent,
                    group: 0,
                    label: None,
                })
                .collect();
            if mini_resp.hovered() {
                ui.painter().rect_filled(mini_r.expand(1.5 * s), 5.0 * s, pal.row_hover);
            }
            if !mini_cores.is_empty() {
                let mini_matrix = mini_cores.len() > 24 || (mini_r.width() / mini_cores.len() as f32) < 2.2 * s;
                paint_column_graph(
                    ui.painter(),
                    mini_r,
                    &mini_cores,
                    mini_matrix,
                    false,
                    None,
                    pal,
                    s,
                );
            }
            if mini_resp.clicked() {
                self.perf_tab.primary = PerfPrimaryGauge::Cpu;
            }
            if mini_resp.hovered() {
                *hover_detail = Some((
                    mini_r,
                    if is_en {
                        "Click to switch back to CPU cores".into()
                    } else {
                        "点击切回 CPU 多核视图".into()
                    },
                ));
            }
        }

        y += graph_h + 7.0 * s;

        // ==================== Band 3: 内存行（开口环 + 数值 + 双层缓存/提交条） ====================
        let mem_h = 17.0 * s;
        let mem_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(left_r.width(), mem_h));
        let mem_resp = ui
            .interact(mem_r, ui.id().with("perf_ram_toggle"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if mem_resp.hovered() {
            ui.painter()
                .rect_filled(mem_r.expand2(Vec2::new(2.0 * s, 1.0 * s)), 5.0 * s, pal.row_hover);
        }
        let show_rem = settings.perf_show_remaining;
        let used_frac = snap.ram_pct.map(|p| (p / 100.0).clamp(0.0, 1.0));
        let dial_frac = used_frac.map(|u| if show_rem { 1.0 - u } else { u });
        let row_dial_d = 13.5 * s;
        paint_open_dial(
            ui.painter(),
            Pos2::new(mem_r.left() + row_dial_d * 0.5, mem_r.center().y),
            row_dial_d,
            1.45 * s,
            "M",
            tfont_w(Surface::Panel, TypeRole::Axis, Weight::Bold, s),
            dial_frac,
            pal.load_color(pal.ram_accent, used_frac),
            pal.track_bg,
            pal.value_ink,
        );
        let (mem_num, mem_unit) = match (snap.ram_used_gb, snap.ram_total_gb) {
            (Some(u), Some(t)) if show_rem => {
                let free = (t - u).max(0.0);
                (format!("{free:.1}"), format!("/ {t:.0}G"))
            }
            (Some(u), Some(t)) => (format!("{u:.1}"), format!("/ {t:.0}G")),
            _ => ("--".into(), String::new()),
        };
        let mn_g = ui.painter().layout_no_wrap(
            mem_num,
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Semibold, s),
            pal.value_ink,
        );
        let mu_g = ui.painter().layout_no_wrap(
            mem_unit,
            tfont(Surface::Panel, TypeRole::Axis, s),
            pal.sub_ink,
        );
        let mut mx = mem_r.left() + row_dial_d + 4.5 * s;
        let mn_w = mn_g.size().x;
        let mn_y = mem_r.center().y - mn_g.size().y * 0.5;
        let mn_bot = mn_y + mn_g.size().y;
        paint_crisp_galley(ui.painter(), Pos2::new(mx, mn_y), mn_g, pal.value_ink);
        mx += mn_w;
        if !mu_g.text().is_empty() {
            let mu_w = mu_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(mx + 2.0 * s, mn_bot - mu_g.size().y - 0.8 * s),
                mu_g,
                pal.sub_ink,
            );
            mx += mu_w + 2.0 * s;
        }
        let bar_left = mx + 7.0 * s;
        if mem_r.right() - bar_left >= 22.0 * s {
            let bar_r = Rect::from_min_max(Pos2::new(bar_left, mem_r.top()), mem_r.max);
            paint_memory_bars(
                ui.painter(),
                bar_r,
                used_frac,
                snap.ram_cached_frac(),
                snap.ram_commit_frac(),
                show_rem,
                pal,
                s,
            );
        }
        if mem_resp.clicked() {
            out.commands.push(StageCommand::TogglePerfShowRemaining);
        }
        if mem_resp.hovered() {
            let mem_tip = match (snap.ram_used_gb, snap.ram_total_gb, snap.ram_pct) {
                (Some(u), Some(t), Some(p)) => {
                    let cache = snap.ram_cached_gb.map_or_else(String::new, |c| {
                        if is_en {
                            format!(" · Cache {c:.1}G")
                        } else {
                            format!(" · 缓存 {c:.1}G")
                        }
                    });
                    let commit = match (snap.ram_commit_used_gb, snap.ram_commit_limit_gb) {
                        (Some(cu), Some(cl)) => {
                            if is_en {
                                format!(" · Commit {cu:.1}/{cl:.0}G")
                            } else {
                                format!(" · 提交 {cu:.1}/{cl:.0}G")
                            }
                        }
                        _ => String::new(),
                    };
                    if is_en {
                        format!("RAM {p:.0}% ({u:.1}/{t:.0}G){cache}{commit}")
                    } else {
                        format!("内存 {p:.0}%（{u:.1}/{t:.0}G）{cache}{commit}")
                    }
                }
                _ => if is_en { "RAM --".into() } else { "内存 --".into() },
            };
            *hover_detail = Some((mem_r, mem_tip));
        }

        y += mem_h + 5.0 * s;

        // ==================== Band 4: 网络行（下载 ↓ + 折线 | 上传 ↑ + 折线） ====================
        let net_h = 17.0 * s;
        let net_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(left_r.width(), net_h));
        let net_resp = ui
            .interact(net_r, ui.id().with("perf_net_cycle"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if net_resp.hovered() {
            ui.painter()
                .rect_filled(net_r.expand2(Vec2::new(2.0 * s, 1.0 * s)), 5.0 * s, pal.row_hover);
        }
        let half_gap = 8.0 * s;
        let half_w = ((net_r.width() - half_gap) * 0.5).floor();
        let dn_r = Rect::from_min_size(net_r.min, Vec2::new(half_w, net_h));
        let up_r = Rect::from_min_size(
            Pos2::new(dn_r.right() + half_gap, net_r.top()),
            Vec2::new(net_r.width() - half_w - half_gap, net_h),
        );
        paint_net_half(
            ui.painter(),
            dn_r,
            true,
            snap.net_down_bps,
            &snap.net_down_history,
            pal.net_dn,
            pal,
            s,
        );
        paint_net_half(
            ui.painter(),
            up_r,
            false,
            snap.net_up_bps,
            &snap.net_up_history,
            pal.net_up,
            pal,
            s,
        );
        if net_resp.clicked() {
            out.commands.push(StageCommand::CyclePerfTrafficPeriod);
        }
        if net_resp.hovered() {
            let period_label = match settings.perf_traffic_period_days {
                7 => if is_en { "7d" } else { "7天" },
                30 => if is_en { "30d" } else { "30天" },
                _ => if is_en { "Today" } else { "今日" },
            };
            let dn = crate::assist::perf_monitor::format_rate_compact(snap.net_down_bps);
            let up = crate::assist::perf_monitor::format_rate_compact(snap.net_up_bps);
            let tot = match (snap.net_period_down_bytes, snap.net_period_up_bytes) {
                (Some(d), Some(u)) => format!(
                    " · {period_label} ↓{} ↑{}",
                    crate::assist::perf_monitor::format_bytes_compact(Some(d)),
                    crate::assist::perf_monitor::format_bytes_compact(Some(u)),
                ),
                _ => String::new(),
            };
            *hover_detail = Some((net_r, format!("↓{dn}/s ↑{up}/s{tot}")));
        }

        y += net_h + 5.0 * s;

        // ==================== Band 5: 硬盘行（开口盘符框 + 读写速率 + 多分区条 + %） ====================
        let disk_h = 16.0 * s;
        let disk_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(left_r.width(), disk_h));
        let disk_label = drive_box_label(snap);
        let box_h = 13.5 * s;
        let label_font = tfont_w(Surface::Panel, TypeRole::Axis, Weight::Bold, s);
        let lbl_w = ui
            .painter()
            .layout_no_wrap(disk_label.clone(), label_font.clone(), pal.value_ink)
            .size()
            .x;
        let box_w = (lbl_w + 7.5 * s).max(box_h);
        let box_r = Rect::from_min_size(
            Pos2::new(disk_r.left(), disk_r.center().y - box_h * 0.5),
            Vec2::new(box_w, box_h),
        );
        let overall_used = overall_disk_used_pct(snap);
        let box_frac = snap
            .disk_busy_pct
            .or(overall_used)
            .map(|v| (v / 100.0).clamp(0.0, 1.0));
        paint_drive_box(
            ui.painter(),
            box_r,
            1.35 * s,
            &disk_label,
            label_font,
            box_frac,
            pal.load_color(pal.disk_accent, box_frac),
            pal.track_bg,
            pal.value_ink,
        );

        let pct_str = overall_used.map_or_else(
            || "--".into(),
            |u| {
                let shown = if show_rem { (100.0 - u).max(0.0) } else { u };
                format!("{shown:.0}%")
            },
        );
        let disk_low = overall_used.is_some_and(|u| u >= 88.0);
        let pct_col = if disk_low { pal.warn_ink } else { pal.value_ink };
        let pct_g = ui.painter().layout_no_wrap(
            pct_str,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Semibold, s),
            pct_col,
        );
        let pct_w = pct_g.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(disk_r.right() - pct_w, disk_r.center().y - pct_g.size().y * 0.5),
            pct_g,
            pct_col,
        );

        let mut mid_x = box_r.right() + 5.5 * s;
        let bar_right = disk_r.right() - pct_w - 6.0 * s;
        // 宽度充足时在盘符与占比条之间绘制磁盘实时读写速率
        let show_disk_io = (bar_right - mid_x) >= 94.0 * s
            && (snap.disk_read_bps.is_some() || snap.disk_write_bps.is_some());
        if show_disk_io {
            let r_txt = crate::assist::perf_monitor::format_rate_compact(snap.disk_read_bps);
            let w_txt = crate::assist::perf_monitor::format_rate_compact(snap.disk_write_bps);
            let r_g = ui.painter().layout_no_wrap(
                r_txt,
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.sub_ink,
            );
            let w_g = ui.painter().layout_no_wrap(
                w_txt,
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.sub_ink,
            );
            let io_icon = 8.5 * s;
            let io_needed = io_icon * 2.0 + r_g.size().x + w_g.size().x + 12.0 * s;
            if bar_right - (mid_x + io_needed) >= 28.0 * s {
                paint_disk_io_glyph(
                    ui.painter(),
                    Pos2::new(mid_x + io_icon * 0.5, disk_r.center().y),
                    io_icon,
                    true,
                    pal.net_up,
                );
                let rw = r_g.size().x;
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(mid_x + io_icon + 1.5 * s, disk_r.center().y - r_g.size().y * 0.5),
                    r_g,
                    pal.sub_ink,
                );
                mid_x += io_icon + 1.5 * s + rw + 5.0 * s;
                paint_disk_io_glyph(
                    ui.painter(),
                    Pos2::new(mid_x + io_icon * 0.5, disk_r.center().y),
                    io_icon,
                    false,
                    pal.net_dn,
                );
                let ww = w_g.size().x;
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(mid_x + io_icon + 1.5 * s, disk_r.center().y - w_g.size().y * 0.5),
                    w_g,
                    pal.sub_ink,
                );
                mid_x += io_icon + 1.5 * s + ww + 6.0 * s;
            }
        }
        if bar_right - mid_x >= 18.0 * s {
            let dbar_r = Rect::from_min_max(
                Pos2::new(mid_x, disk_r.top()),
                Pos2::new(bar_right, disk_r.bottom()),
            );
            paint_segmented_disk_bar(
                ui.painter(),
                dbar_r,
                &snap.disks,
                snap.disk_used_pct,
                show_rem,
                pal,
                s,
            );
        }
        let disk_resp = ui.interact(disk_r, ui.id().with("perf_disk_tip"), Sense::hover());
        if disk_resp.hovered() {
            let mut parts = Vec::new();
            if snap.disks.is_empty() {
                if let (Some(u), Some(f), Some(t)) =
                    (snap.disk_used_pct, snap.disk_free_gb, snap.disk_total_gb)
                {
                    parts.push(format!("C: {u:.0}% 剩 {f:.0}/{t:.0}G"));
                }
            } else {
                for d in snap.disks.iter().take(3) {
                    parts.push(format!("{}: {:.0}% 剩{:.0}G", d.letter, d.used_pct, d.free_gb));
                }
            }
            if let Some(busy) = snap.disk_busy_pct {
                let rd = crate::assist::perf_monitor::format_rate_compact(snap.disk_read_bps);
                let wr = crate::assist::perf_monitor::format_rate_compact(snap.disk_write_bps);
                parts.push(if is_en {
                    format!("Active {busy:.0}% R:{rd} W:{wr}")
                } else {
                    format!("活动 {busy:.0}% 读{rd} 写{wr}")
                });
            }
            if !parts.is_empty() {
                *hover_detail = Some((disk_r, parts.join(" · ")));
            }
        }

        y += disk_h + 5.0 * s;

        // ==================== Band 6: 功耗与本机电池行 ====================
        let pwr_h = (left_r.bottom() - y).max(15.0 * s);
        let pwr_r = Rect::from_min_size(Pos2::new(left_r.left(), y), Vec2::new(left_r.width(), pwr_h));
        let pwr_cy = pwr_r.center().y;
        let best_w = snap.best_power_w();

        paint_bolt_glyph(
            ui.painter(),
            Pos2::new(pwr_r.left() + 6.5 * s, pwr_cy),
            11.0 * s,
            if best_w.is_some() {
                pal.power_accent
            } else {
                pal.muted_ink
            },
        );
        let w_num = best_w.map_or_else(|| "--".into(), |w| format!("{w:.0}"));
        let wn_col = if best_w.is_some() {
            pal.value_ink
        } else {
            pal.sub_ink
        };
        let wn_g = ui.painter().layout_no_wrap(
            w_num,
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Semibold, s),
            wn_col,
        );
        let wu_g = ui.painter().layout_no_wrap(
            "W".into(),
            tfont(Surface::Panel, TypeRole::Axis, s),
            pal.sub_ink,
        );
        let mut px = pwr_r.left() + 14.5 * s;
        let wn_w = wn_g.size().x;
        let wn_y = pwr_cy - wn_g.size().y * 0.5;
        let wn_bot = wn_y + wn_g.size().y;
        paint_crisp_galley(ui.painter(), Pos2::new(px, wn_y), wn_g, wn_col);
        px += wn_w;
        let wu_w = wu_g.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(px + 1.5 * s, wn_bot - wu_g.size().y - 0.8 * s),
            wu_g,
            pal.sub_ink,
        );
        px += wu_w + 3.0 * s;

        // 右侧本机电池（笔记本）或均值/传感器提示（台式机）
        let mut pwr_right_edge = pwr_r.right();
        if let Some((pct, charging)) = sys_bat {
            let bat_col = if charging {
                pal.power_accent
            } else if pct <= 15 {
                pal.danger_ink
            } else if pct <= 25 {
                pal.warn_ink
            } else {
                pal.ram_accent
            };
            let bp_col = if !charging && pct <= 15 {
                pal.danger_ink
            } else {
                pal.value_ink
            };
            let bp_g = ui.painter().layout_no_wrap(
                format!("{pct}%"),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Semibold, s),
                bp_col,
            );
            let bp_w = bp_g.size().x;
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(pwr_r.right() - bp_w, pwr_cy - bp_g.size().y * 0.5),
                bp_g,
                bp_col,
            );
            let bat_w = 18.0 * s;
            let bat_h = 9.5 * s;
            let bat_r = Rect::from_min_size(
                Pos2::new(pwr_r.right() - bp_w - 4.0 * s - bat_w, pwr_cy - bat_h * 0.5),
                Vec2::new(bat_w, bat_h),
            );
            paint_battery_glyph(ui.painter(), bat_r, pct, charging, bat_col, pal.sub_ink, s);
            pwr_right_edge = bat_r.left() - 7.0 * s;
        }

        // 若空间充裕，在功耗折线右侧放 session 均值（如 `均 42W`）
        if let Some(avg_w) = snap.power_avg_w() {
            let avg_txt = if is_en {
                format!("avg {avg_w:.0}W")
            } else {
                format!("均 {avg_w:.0}W")
            };
            let avg_g = ui.painter().layout_no_wrap(
                avg_txt,
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.sub_ink,
            );
            let avg_w_px = avg_g.size().x;
            if pwr_right_edge - px >= avg_w_px + 34.0 * s {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(pwr_right_edge - avg_w_px, pwr_cy - avg_g.size().y * 0.5),
                    avg_g,
                    pal.sub_ink,
                );
                pwr_right_edge -= avg_w_px + 6.0 * s;
            }
        }

        if pwr_right_edge - (px + 4.0 * s) >= 22.0 * s && snap.power_history.len() >= 2 {
            let p_max = snap
                .power_history
                .iter()
                .copied()
                .fold(15.0_f32, f32::max)
                * 1.15;
            let p_spark_r = Rect::from_min_max(
                Pos2::new(px + 4.0 * s, pwr_r.top() + 2.0 * s),
                Pos2::new(pwr_right_edge, pwr_r.bottom() - 2.0 * s),
            );
            paint_sparkline(
                ui.painter(),
                p_spark_r,
                &snap.power_history,
                p_max,
                pal.power_accent,
                0.16,
                1.25 * s,
                PERF_HISTORY_LEN,
            );
        } else if best_w.is_none() && pwr_right_edge - px >= 48.0 * s {
            let hint_txt = if is_en { "No power sensor" } else { "无功耗传感器" };
            let hg = ui.painter().layout_no_wrap(
                hint_txt.to_owned(),
                tfont(Surface::Panel, TypeRole::Axis, s),
                pal.muted_ink,
            );
            if hg.size().x <= pwr_right_edge - px - 4.0 * s {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(px + 4.0 * s, pwr_cy - hg.size().y * 0.5),
                    hg,
                    pal.muted_ink,
                );
            }
        }

        let pwr_resp = ui.interact(pwr_r, ui.id().with("perf_power_tip"), Sense::hover());
        if pwr_resp.hovered() {
            let mut parts = Vec::new();
            match (snap.cpu_power_w, snap.gpu_power_w) {
                (Some(c), Some(g)) => parts.push(format!("CPU {c:.0}W + GPU {g:.0}W")),
                (Some(c), None) => parts.push(format!("CPU {c:.0}W")),
                (None, Some(g)) => parts.push(format!("GPU {g:.0}W (NVML)")),
                (None, None) => parts.push(if is_en {
                    "Power -- (HWiNFO / LHM optional)".into()
                } else {
                    "功耗 --（可接 HWiNFO / LHM）".into()
                }),
            }
            if let Some(avg) = snap.power_avg_w() {
                parts.push(if is_en { format!("Avg {avg:.0}W") } else { format!("均 {avg:.0}W") });
            }
            if let Some((pct, chg)) = sys_bat {
                parts.push(if is_en {
                    format!("Bat {pct}% {}", if chg { "AC" } else { "DC" })
                } else {
                    format!("电池 {pct}% {}", if chg { "供电中" } else { "放电中" })
                });
            }
            *hover_detail = Some((pwr_r, parts.join(" · ")));
        }
    }

}

#[allow(clippy::too_many_arguments)]
fn paint_net_half(
    painter: &egui::Painter,
    rect: Rect,
    is_down: bool,
    rate_bps: Option<f64>,
    history: &[f64],
    accent: Color32,
    pal: &PerfPalette,
    s: f32,
) {
    let cy = rect.center().y;
    let arrow_sz = 9.5 * s;
    paint_rate_arrow(
        painter,
        Pos2::new(rect.left() + arrow_sz * 0.5, cy),
        arrow_sz,
        is_down,
        accent,
    );
    let rate_str = crate::assist::perf_monitor::format_rate_compact(rate_bps);
    let g = painter.layout_no_wrap(
        rate_str,
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Semibold, s),
        pal.value_ink,
    );
    let tx = rect.left() + arrow_sz + 3.5 * s;
    let tw = g.size().x;
    paint_crisp_galley(painter, Pos2::new(tx, cy - g.size().y * 0.5), g, pal.value_ink);

    let spark_left = (tx + tw + 5.0 * s).max(rect.left() + rect.width() * 0.46);
    if rect.right() - spark_left >= 18.0 * s && history.len() >= 2 {
        let hist_f32: Vec<f32> = history.iter().map(|&v| v as f32).collect();
        let peak = hist_f32
            .iter()
            .copied()
            .fold(64_000.0_f32, f32::max);
        let spark_r = Rect::from_min_max(
            Pos2::new(spark_left, rect.top() + 2.0 * s),
            Pos2::new(rect.right(), rect.bottom() - 2.0 * s),
        );
        paint_sparkline(
            painter,
            spark_r,
            &hist_f32,
            peak,
            accent,
            0.16,
            1.25 * s,
            PERF_HISTORY_LEN,
        );
    }
}
