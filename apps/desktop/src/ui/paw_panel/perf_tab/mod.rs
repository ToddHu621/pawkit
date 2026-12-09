//! 百宝袋「性能」分页与折叠态胶囊系统性能微件（无边框遥测仪表盘设计语言）：
//! - `capsule.rs`：折叠态胶囊迷你 270° 开口仪表盘与紧凑网速微件；
//! - `telemetry_bands.rs`：左侧 6 条无边框实时遥测带（CPU/GPU、多核/显存、内存、网络、磁盘、功耗/电池）；
//! - `process_list.rs`：右侧活跃进程榜（CPU | 内存 | GPU 排序与悬停防跳行）；
//! - `palette.rs` / `primitives.rs`：色板与轻量矢量原语。

mod capsule;
mod palette;
mod primitives;
mod process_list;
mod telemetry_bands;
#[cfg(test)]
mod tests;

pub(super) use capsule::{
    active_capsule_perf_metrics, measure_capsule_perf_width, paint_capsule_perf_widget,
};

use super::tab_helpers::fit_single_line_galley;
use super::*;
use crate::assist::{PerfSnapshot, ProcessPerfItem};
use crate::ui::island_paint::page_domain_colors;
use crate::ui::theme::{tfont_w, Surface, TypeRole, Weight};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use palette::PerfPalette;
pub(super) const PERF_TAB_BODY_HEIGHT: f32 = 160.0;
pub(super) const PERF_PANEL_HEIGHT: f32 = 224.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PerfPrimaryGauge {
    #[default]
    Cpu,
    Gpu,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PerfProcessSort {
    #[default]
    Cpu,
    Memory,
    Gpu,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PerfTabState {
    pub primary: PerfPrimaryGauge,
    pub sort: PerfProcessSort,
    pub core_peaks: Vec<f32>,
    pub engine_peaks: Vec<f32>,
    pub last_snap_unix: i64,
    pub held_processes: Vec<ProcessPerfItem>,
    pub holding_processes: bool,
}

impl PerfTabState {
    pub(super) fn reset_ephemeral(&mut self) {
        self.holding_processes = false;
        self.held_processes.clear();
    }

    fn sync_peaks(&mut self, snap: &PerfSnapshot) {
        if snap.updated_unix != 0 && snap.updated_unix == self.last_snap_unix {
            return;
        }
        self.last_snap_unix = snap.updated_unix;
        if self.core_peaks.len() != snap.per_core_pct.len() {
            self.core_peaks = snap.per_core_pct.iter().map(|&v| v / 100.0).collect();
        } else {
            for (pk, &val) in self.core_peaks.iter_mut().zip(snap.per_core_pct.iter()) {
                let cur = (val / 100.0).clamp(0.0, 1.0);
                *pk = (*pk * 0.90).max(cur);
            }
        }
        if self.engine_peaks.len() != snap.gpu_engines.len() {
            self.engine_peaks = snap.gpu_engines.iter().map(|e| e.pct / 100.0).collect();
        } else {
            for (pk, eng) in self.engine_peaks.iter_mut().zip(snap.gpu_engines.iter()) {
                let cur = (eng.pct / 100.0).clamp(0.0, 1.0);
                *pk = (*pk * 0.90).max(cur);
            }
        }
    }
}


impl PawPanelState {
    pub(super) fn render_tab_perf(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let ctx = ui.ctx().clone();
        let loc = crate::ui::i18n::active_locale(&ctx);
        let skin = active_desktop_skin(&ctx);
        let dom = page_domain_colors(PawTab::Perf, &skin);
        let s = active_drawer_scale(&ctx);
        let avail_w = ui.available_width().max(280.0 * s);
        let total_h = PERF_TAB_BODY_HEIGHT * s;

        let enabled = body.settings.perf_monitor_enabled
            && !body.settings.disabled_plugins.contains("perf-monitor");
        if !enabled {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 104.0 * s), Sense::hover());
            let title_g = ui.painter().layout_no_wrap(
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::PerfPausedTitle).to_owned(),
                tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                skin.text_secondary,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    rect.center().x - title_g.size().x * 0.5,
                    rect.center().y - 20.0 * s,
                ),
                title_g,
                skin.text_secondary,
            );
            let btn_rect = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.center().y + 12.0 * s),
                Vec2::new(108.0 * s, 26.0 * s),
            );
            let resp = ui
                .interact(btn_rect, ui.id().with("perf_enable_btn"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let bg = if resp.hovered() {
                dom.accent_pill_hover
            } else {
                dom.accent_pill_bg
            };
            ui.painter().rect_filled(btn_rect, 13.0 * s, bg);
            let btn_g = ui.painter().layout_no_wrap(
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::PerfEnableBtn).to_owned(),
                tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                dom.accent_pill_fg,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    btn_rect.center().x - btn_g.size().x * 0.5,
                    btn_rect.center().y - btn_g.size().y * 0.5,
                ),
                btn_g,
                dom.accent_pill_fg,
            );
            if resp.clicked() {
                out.commands.push(StageCommand::SetPluginEnabled {
                    plugin_id: "perf-monitor".into(),
                    enabled: true,
                });
            }
            return;
        }

        let snap = active_perf_snapshot(&ctx);
        self.perf_tab.sync_peaks(&snap);
        let pal = PerfPalette::resolve(&skin);
        let sys_bat = active_system_battery(&ctx);
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());

        let (root_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, total_h), Sense::hover());
        let col_gap = 10.0 * s;
        let left_w = ((avail_w - col_gap) * 0.57).round();
        let right_w = (avail_w - col_gap - left_w).max(112.0 * s);

        let left_r = Rect::from_min_size(root_rect.min, Vec2::new(left_w, total_h));
        let right_r = Rect::from_min_size(
            Pos2::new(left_r.right() + col_gap, root_rect.top()),
            Vec2::new(right_w, total_h),
        );

        // 柔和竖向分界线（极低透明度，保持无框呼吸感的同时区分左右数据区）
        let sep_x = left_r.right() + col_gap * 0.5;
        ui.painter().vline(
            sep_x,
            (root_rect.top() + 3.0 * s)..=(root_rect.bottom() - 3.0 * s),
            Stroke::new(0.75_f32, pal.divider),
        );

        let mut hover_detail: Option<(Rect, String)> = None;

        self.render_left_telemetry_bands(
            ui,
            left_r,
            &snap,
            body.settings,
            sys_bat,
            pointer_pos,
            loc,
            &pal,
            s,
            out,
            &mut hover_detail,
        );

        self.render_right_process_list(
            ui,
            right_r,
            &snap,
            pointer_pos,
            loc,
            &pal,
            s,
            &mut hover_detail,
        );

        if let Some((anchor, detail)) = hover_detail {
            paint_inline_inspector_badge(ui.painter(), root_rect, anchor, &detail, &skin, &pal, s);
        }
    }

}

/// 视口内自绘悬停详情徽条（严格钳位在性能面板 `root_rect` 内部，永不被透明视口裁切，不弹出外部窗口）。
#[allow(clippy::too_many_arguments)]
fn paint_inline_inspector_badge(
    painter: &egui::Painter,
    bounds: Rect,
    anchor: Rect,
    text: &str,
    skin: &DesktopSkinPalette,
    pal: &PerfPalette,
    s: f32,
) {
    let pad_x = 6.5 * s;
    let pad_y = 2.5 * s;
    let max_text_w = (bounds.width() - pad_x * 2.0 - 4.0 * s).max(60.0 * s);
    let g = fit_single_line_galley(
        painter,
        text,
        tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s),
        pal.value_ink,
        max_text_w,
    );
    let badge_w = (g.size().x + pad_x * 2.0).min(bounds.width() - 2.0 * s);
    let badge_h = g.size().y + pad_y * 2.0;

    // 自动在悬停项上方或下方避让展示
    let place_above = anchor.center().y > bounds.center().y;
    let by = if place_above {
        (anchor.top() - badge_h - 4.0 * s).max(bounds.top() + 1.0 * s)
    } else {
        (anchor.bottom() + 4.0 * s).min(bounds.bottom() - badge_h - 1.0 * s)
    };
    let bx = (anchor.center().x - badge_w * 0.5)
        .clamp(bounds.left() + 1.0 * s, (bounds.right() - badge_w - 1.0 * s).max(bounds.left() + 1.0 * s));
    let badge_r = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(badge_w, badge_h));

    let base_rgb = Color32::from_rgb(skin.surface.r(), skin.surface.g(), skin.surface.b());
    let bg_rgb = if skin.is_dark {
        mix_rgb(base_rgb, Color32::BLACK, 0.25)
    } else {
        mix_rgb(base_rgb, Color32::WHITE, 0.72)
    };
    let bg = crate::ui::theme::linear_premul(bg_rgb, 0.94);
    let border = crate::ui::theme::linear_premul(
        skin.text_primary,
        if skin.is_dark { 0.20 } else { 0.14 },
    );
    painter.rect_filled(badge_r, 5.5 * s, bg);
    painter.rect_stroke(badge_r, 5.5 * s, Stroke::new(0.8_f32, border), egui::StrokeKind::Inside);
    paint_crisp_galley(
        painter,
        Pos2::new(badge_r.left() + pad_x, badge_r.center().y - g.size().y * 0.5),
        g,
        pal.value_ink,
    );
}
