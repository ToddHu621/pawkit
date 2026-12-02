//! 折叠态顶部百宝袋胶囊的小工具药丸解析、测宽、绘制与 1Hz 唤醒调度（通过 [`ToolboxToolModule`] 静态分发）。

use super::super::*;
use super::registry;
use super::ToolboxUiState;
use crate::assist::toolbox_data::ToolboxTool;
use crate::ui::theme::{linear_scale_alpha, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Local};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CapsuleToolboxTone {
    Emerald,
    Amber,
    Sandalwood,
    MutedEmerald,
    MutedNeutral,
    Custom([u8; 3]),
}

pub(crate) struct CapsuleToolboxPill {
    pub tool: ToolboxTool,
    pub text: String,
    pub tone: CapsuleToolboxTone,
}

/// 按显示宽度单位（ASCII=1, CJK=2）截断胶囊标题文本。
pub(super) fn truncate_capsule_label(raw: &str, max_units: usize) -> String {
    let trimmed = raw.trim();
    let mut out = String::new();
    let mut used = 0usize;
    for ch in trimmed.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > max_units {
            break;
        }
        out.push(ch);
        used += w;
    }
    if out.is_empty() {
        trimmed.chars().take(1).collect()
    } else {
        out
    }
}

fn digit_normalized_template(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_ascii_digit() { '8' } else { ch })
        .collect()
}

#[inline]
fn toolbox_capsule_pill_font(s: f32) -> FontId {
    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s)
}

fn toolbox_capsule_pill_width(
    fonts: &egui::epaint::text::Fonts,
    pill: &CapsuleToolboxPill,
    s: f32,
) -> f32 {
    let template = digit_normalized_template(&pill.text);
    let tw = fonts
        .layout_no_wrap(template, toolbox_capsule_pill_font(s), Color32::WHITE)
        .size()
        .x;
    25.0 * s + tw
}

pub(crate) fn measure_toolbox_capsule_strip(
    fonts: &egui::epaint::text::Fonts,
    pills: &[CapsuleToolboxPill],
    s: f32,
) -> f32 {
    if pills.is_empty() {
        return 0.0;
    }
    let gap = 4.5 * s;
    pills
        .iter()
        .map(|p| toolbox_capsule_pill_width(fonts, p, s))
        .sum::<f32>()
        + pills.len().saturating_sub(1) as f32 * gap
}

pub(crate) fn resolve_capsule_toolbox_pills(
    settings: &Settings,
    toolbox_state: Option<&ToolboxUiState>,
    now: DateTime<Local>,
    pure_capsule_mode: bool,
) -> Vec<CapsuleToolboxPill> {
    if pure_capsule_mode {
        return Vec::new();
    }
    let Some(tb) = toolbox_state else {
        return Vec::new();
    };

    let mut ordered: Vec<(u8, CapsuleToolboxPill)> = Vec::new();
    for tool in ToolboxTool::ALL {
        if !tool.is_installed(&settings.disabled_plugins) {
            continue;
        }
        let module = registry::handler(tool);
        if let Some(pill) = module.capsule_pill(tb, now) {
            ordered.push((module.capsule_priority(), pill));
        }
    }
    ordered.sort_by_key(|(prio, _)| *prio);
    ordered.into_iter().map(|(_, pill)| pill).collect()
}

fn toolbox_capsule_pill_colors(
    tone: CapsuleToolboxTone,
    skin: &DesktopSkinPalette,
    hov: bool,
) -> (Color32, Color32, Color32) {
    match tone {
        CapsuleToolboxTone::Emerald => {
            let accent = Color32::from_rgb(16, 185, 129);
            let base = mix_rgb(skin.surface, accent, if skin.is_dark { 0.22 } else { 0.14 });
            let fill = if hov { mix_rgb(base, accent, 0.14) } else { base };
            let border = mix_rgb(skin.surface, accent, if hov { 0.54 } else { 0.36 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            (fill, border, fg)
        }
        CapsuleToolboxTone::Amber => {
            let accent = Color32::from_rgb(245, 158, 11);
            let base = mix_rgb(skin.surface, accent, if skin.is_dark { 0.22 } else { 0.15 });
            let fill = if hov { mix_rgb(base, accent, 0.14) } else { base };
            let border = mix_rgb(skin.surface, accent, if hov { 0.54 } else { 0.36 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            (fill, border, fg)
        }
        CapsuleToolboxTone::Sandalwood => {
            let accent = if skin.is_dark {
                Color32::from_rgb(0xE6, 0xA2, 0x56)
            } else {
                Color32::from_rgb(0xB4, 0x69, 0x24)
            };
            let base = mix_rgb(skin.surface, accent, if skin.is_dark { 0.22 } else { 0.14 });
            let fill = if hov { mix_rgb(base, accent, 0.14) } else { base };
            let border = mix_rgb(skin.surface, accent, if hov { 0.52 } else { 0.34 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            (fill, border, fg)
        }
        CapsuleToolboxTone::MutedEmerald => {
            let emerald = Color32::from_rgb(16, 185, 129);
            let muted_em = mix_rgb(skin.text_secondary, emerald, 0.42);
            let base = mix_rgb(
                skin.segmented_well,
                emerald,
                if skin.is_dark { 0.10 } else { 0.08 },
            );
            let fill = if hov {
                mix_rgb(base, muted_em, 0.14)
            } else {
                base
            };
            let border = mix_rgb(skin.surface, muted_em, if hov { 0.44 } else { 0.26 });
            let fg = ensure_contrast_over(muted_em, fill, 4.5);
            (fill, border, fg)
        }
        CapsuleToolboxTone::MutedNeutral => {
            let base = skin.segmented_well;
            let fill = if hov {
                mix_rgb(base, skin.text_primary, 0.10)
            } else {
                base
            };
            let border = mix_rgb(
                skin.surface,
                skin.text_secondary,
                if hov { 0.40 } else { 0.22 },
            );
            let fg = ensure_contrast_over(skin.text_secondary, fill, 4.5);
            (fill, border, fg)
        }
        CapsuleToolboxTone::Custom([r, g, b]) => {
            let accent = Color32::from_rgb(r, g, b);
            let base = mix_rgb(skin.surface, accent, if skin.is_dark { 0.22 } else { 0.14 });
            let fill = if hov { mix_rgb(base, accent, 0.14) } else { base };
            let border = mix_rgb(skin.surface, accent, if hov { 0.54 } else { 0.36 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            (fill, border, fg)
        }
    }
}

pub(crate) fn paint_toolbox_capsule_glyph(
    painter: &egui::Painter,
    tool: ToolboxTool,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    registry::handler(tool).paint_capsule_glyph(painter, center, size, color, s);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_toolbox_capsule_strip(
    painter: &egui::Painter,
    pills: &[CapsuleToolboxPill],
    right_limit: f32,
    min_left: f32,
    cy: f32,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
    widget_hits: &mut Vec<(Rect, PawTab, Option<String>)>,
) -> Option<Rect> {
    if pills.is_empty() {
        return None;
    }
    let avail_w = right_limit - min_left;
    if avail_w <= 20.0 * s {
        return None;
    }
    let gap = 4.5 * s;
    let widths: Vec<f32> = painter.ctx().fonts(|fonts| {
        pills
            .iter()
            .map(|p| toolbox_capsule_pill_width(fonts, p, s))
            .collect()
    });
    let mut fit_count = 0usize;
    let mut strip_w = 0.0_f32;
    for (idx, &pw) in widths.iter().enumerate() {
        let add = if idx == 0 { pw } else { gap + pw };
        if strip_w + add <= avail_w + 0.5 {
            strip_w += add;
            fit_count = idx + 1;
        } else {
            break;
        }
    }
    if fit_count == 0 || strip_w <= 0.0 {
        return None;
    }

    let pill_h = 19.5 * s;
    let strip_r = Rect::from_min_size(
        Pos2::new(right_limit - strip_w, cy - pill_h * 0.5),
        Vec2::new(strip_w, pill_h),
    );
    let icon_sz = 11.0 * s;
    let font = toolbox_capsule_pill_font(s);
    let mut cursor_x = strip_r.left();

    for (pill, &pw) in pills[..fit_count].iter().zip(widths[..fit_count].iter()) {
        let pill_r = Rect::from_min_size(
            Pos2::new(cursor_x, cy - pill_h * 0.5),
            Vec2::new(pw, pill_h),
        );
        let hov = interact_pos.is_some_and(|p| pill_r.expand(1.5).contains(p));
        let (fill, border, fg) = toolbox_capsule_pill_colors(pill.tone, skin, hov);
        painter.rect_filled(
            pill_r,
            pill_h * 0.5,
            linear_scale_alpha(fill, detail_alpha),
        );
        painter.rect_stroke(
            pill_r,
            pill_h * 0.5,
            Stroke::new(
                (1.0 * s).max(1.0),
                linear_scale_alpha(border, detail_alpha),
            ),
            StrokeKind::Inside,
        );

        let fg_vis = linear_scale_alpha(fg, detail_alpha);
        let icon_c = Pos2::new(pill_r.left() + 5.0 * s + icon_sz * 0.5, cy);
        paint_toolbox_capsule_glyph(painter, pill.tool, icon_c, icon_sz, fg_vis, s);

        let g = painter.layout_no_wrap(pill.text.clone(), font.clone(), fg_vis);
        let text_slot_left = pill_r.left() + 5.0 * s + icon_sz + 3.5 * s;
        let text_slot_w = (pw - 25.0 * s).max(0.0);
        let tx = text_slot_left + ((text_slot_w - g.size().x) * 0.5).max(0.0);
        let ty = if g.mesh_bounds.is_positive() {
            cy - g.mesh_bounds.center().y
        } else {
            cy - g.size().y * 0.5
        };
        paint_crisp_galley(painter, Pos2::new(tx, ty), g, fg_vis);

        widget_hits.push((
            pill_r,
            PawTab::Toolbox,
            Some(pill.tool.plugin_id().to_owned()),
        ));
        cursor_x += pw + gap;
    }

    Some(strip_r)
}

pub(crate) fn collapsed_capsule_toolbox_tick_wait(
    state: &ToolboxUiState,
    now: DateTime<Local>,
    settings: &Settings,
) -> Option<Duration> {
    ToolboxTool::ALL
        .into_iter()
        .filter(|tool| tool.is_installed(&settings.disabled_plugins))
        .filter_map(|tool| registry::handler(tool).collapsed_capsule_tick_wait(state, now))
        .min()
}
