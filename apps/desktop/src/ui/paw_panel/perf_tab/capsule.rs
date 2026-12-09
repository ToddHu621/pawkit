//! 折叠态顶部胶囊迷你 270° 性能仪表微件（测量与绘制）。

use super::palette::PerfPalette;
use super::primitives::paint_open_dial;
use super::*;
use crate::assist::{CapsulePerfText, PerfMetricKind, PerfSnapshot};
use crate::ui::paw_panel::top::TopCapsuleZones;
use crate::ui::theme::{linear_scale_alpha, tfont_w, Surface, TypeRole, Weight};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

pub(in crate::ui::paw_panel) fn active_capsule_perf_metrics(settings: &Settings) -> &[PerfMetricKind] {
    if !settings.perf_monitor_enabled || settings.disabled_plugins.contains("perf-monitor") {
        return &[];
    }
    &settings.capsule_perf_metrics
}

fn capsule_dial_letter(kind: PerfMetricKind) -> Option<&'static str> {
    match kind {
        PerfMetricKind::Cpu => Some("C"),
        PerfMetricKind::Ram => Some("M"),
        PerfMetricKind::Gpu => Some("G"),
        PerfMetricKind::Temp | PerfMetricKind::Power | PerfMetricKind::Net => None,
    }
}

fn measure_single_perf_pill_fonts(
    fonts: &egui::epaint::Fonts,
    kind: PerfMetricKind,
    text: &CapsulePerfText,
    s: f32,
) -> f32 {
    match text {
        CapsulePerfText::Single { label, value, .. } => {
            let val_w = fonts
                .layout_no_wrap(
                    value.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            if capsule_dial_letter(kind).is_some() {
                let dial_d = 12.5 * s;
                dial_d + 3.5 * s + val_w + 4.0 * s
            } else {
                let lbl_w = fonts
                    .layout_no_wrap(
                        (*label).to_owned(),
                        tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                lbl_w + 3.0 * s + val_w + 4.0 * s
            }
        }
        CapsulePerfText::NetStacked { up, down } => {
            let up_w = fonts
                .layout_no_wrap(
                    up.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            let dn_w = fonts
                .layout_no_wrap(
                    down.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            up_w.max(dn_w) + 6.0 * s
        }
    }
}

pub(in crate::ui::paw_panel) fn measure_capsule_perf_width(
    fonts: &egui::epaint::Fonts,
    metrics: &[PerfMetricKind],
    snap: &PerfSnapshot,
    s: f32,
) -> f32 {
    if metrics.is_empty() {
        return 0.0;
    }
    let mut total = 0.0_f32;
    for (idx, &kind) in metrics.iter().take(2).enumerate() {
        if idx > 0 {
            total += 5.5 * s;
        }
        let pill = snap.format_capsule_pill(kind);
        total += measure_single_perf_pill_fonts(fonts, kind, &pill, s);
    }
    total
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ui::paw_panel) fn paint_capsule_perf_widget(
    painter: &egui::Painter,
    rect: Rect,
    x: f32,
    cy: f32,
    slot_w: f32,
    metrics: &[PerfMetricKind],
    snap: &PerfSnapshot,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    if metrics.is_empty() || slot_w <= 2.0 {
        return;
    }
    let hit_r = Rect::from_min_max(
        Pos2::new(x - 2.0 * s, rect.top() + 2.0 * s),
        Pos2::new(
            (x + slot_w + 2.0 * s).min(rect.right() - 2.0 * s),
            rect.bottom() - 2.0 * s,
        ),
    );
    let hovered = interact_pos.is_some_and(|p| hit_r.contains(p));
    if hovered {
        let hover_bg = linear_scale_alpha(
            Color32::from_rgba_unmultiplied(
                skin.text_primary.r(),
                skin.text_primary.g(),
                skin.text_primary.b(),
                if skin.is_dark { 22 } else { 18 },
            ),
            detail_alpha,
        );
        painter.rect_filled(hit_r.shrink2(Vec2::new(0.0, 2.0 * s)), 7.0 * s, hover_bg);
    }
    zones.widget_hits.push((hit_r, PawTab::Perf, None));

    let pal = PerfPalette::resolve(skin);
    let ink = linear_scale_alpha(skin.text_primary, detail_alpha);
    let sub_ink = linear_scale_alpha(skin.text_secondary, detail_alpha * 0.88);
    let warn_ink = linear_scale_alpha(pal.danger_ink, detail_alpha);
    let track_ink = linear_scale_alpha(pal.track_bg, detail_alpha);
    let accent_up = linear_scale_alpha(pal.net_up, detail_alpha);
    let accent_dn = linear_scale_alpha(pal.net_dn, detail_alpha);

    let mut cur_x = x;
    for (idx, &kind) in metrics.iter().take(2).enumerate() {
        if idx > 0 {
            cur_x += 5.5 * s;
        }
        let pill = snap.format_capsule_pill(kind);
        match pill {
            CapsulePerfText::Single {
                label,
                value,
                level_01,
            } => {
                let val_col = if level_01.is_some_and(|l| l >= 0.85) {
                    warn_ink
                } else {
                    ink
                };
                let val_g = painter.layout_no_wrap(
                    value,
                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                    val_col,
                );
                let val_w = val_g.size().x;

                if let Some(letter) = capsule_dial_letter(kind) {
                    let dial_d = 12.5 * s;
                    let base_col = match kind {
                        PerfMetricKind::Cpu => pal.cpu_accent,
                        PerfMetricKind::Ram => pal.ram_accent,
                        PerfMetricKind::Gpu => pal.gpu_accent,
                        _ => pal.cpu_accent,
                    };
                    let arc_col = linear_scale_alpha(pal.load_color(base_col, level_01), detail_alpha);
                    paint_open_dial(
                        painter,
                        Pos2::new(cur_x + 2.0 * s + dial_d * 0.5, cy),
                        dial_d,
                        1.4 * s,
                        letter,
                        tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s),
                        level_01,
                        arc_col,
                        track_ink,
                        ink,
                    );
                    paint_crisp_galley(
                        painter,
                        Pos2::new(
                            cur_x + 2.0 * s + dial_d + 3.5 * s,
                            cy - val_g.size().y * 0.5,
                        ),
                        val_g,
                        val_col,
                    );
                    cur_x += dial_d + 3.5 * s + val_w + 4.0 * s;
                } else {
                    let lbl_g = painter.layout_no_wrap(
                        label.to_owned(),
                        tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                        sub_ink,
                    );
                    let lbl_w = lbl_g.size().x;
                    paint_crisp_galley(
                        painter,
                        Pos2::new(cur_x + 2.0 * s, cy - lbl_g.size().y * 0.5 + 0.5 * s),
                        lbl_g,
                        sub_ink,
                    );
                    paint_crisp_galley(
                        painter,
                        Pos2::new(
                            cur_x + 2.0 * s + lbl_w + 3.0 * s,
                            cy - val_g.size().y * 0.5,
                        ),
                        val_g,
                        val_col,
                    );
                    cur_x += lbl_w + 3.0 * s + val_w + 4.0 * s;
                }
            }
            CapsulePerfText::NetStacked { up, down } => {
                // 网速垂直堆叠：上传在上、下载在下
                let up_g = painter.layout_no_wrap(
                    up,
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                    accent_up,
                );
                let dn_g = painter.layout_no_wrap(
                    down,
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Medium, s),
                    accent_dn,
                );
                let col_w = up_g.size().x.max(dn_g.size().x);
                let up_h = up_g.size().y;
                let dn_h = dn_g.size().y;
                let stack_gap = 0.5 * s;
                let top_y = cy - (up_h + stack_gap + dn_h) * 0.5;
                paint_crisp_galley(
                    painter,
                    Pos2::new(cur_x + 3.0 * s + (col_w - up_g.size().x), top_y),
                    up_g,
                    accent_up,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(
                        cur_x + 3.0 * s + (col_w - dn_g.size().x),
                        top_y + up_h + stack_gap,
                    ),
                    dn_g,
                    accent_dn,
                );
                cur_x += col_w + 6.0 * s;
            }
        }
    }
}
