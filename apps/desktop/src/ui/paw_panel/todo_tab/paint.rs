//! 待办勾选框、空态引导与单行任务文本及小矢量图标绘制原语。

use super::super::tab_helpers::fit_single_line_galley;
use super::super::todo_theme::TodoPageTheme;
use super::super::*;
use crate::config::TodoItem;
use crate::ui::island_paint;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

pub(super) fn checkbox_rect(row: Rect, s: f32) -> Rect {
    let size = 15.0 * s;
    Rect::from_center_size(
        Pos2::new(row.left() + 8.0 * s + size * 0.5, row.center().y),
        Vec2::splat(size),
    )
}

pub(super) fn right_control(row: Rect, width: f32, height: f32, inset: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(row.right() - inset - width, row.center().y - height * 0.5),
        Vec2::new(width, height),
    )
}

pub(super) fn centered_input_rect(
    ui: &egui::Ui,
    row: Rect,
    left: f32,
    right: f32,
    role: TypeRole,
    s: f32,
) -> Rect {
    let line_h = ui.fonts(|f| f.row_height(&tfont(Surface::Panel, role, s)));
    let half_h = (line_h * 0.5).clamp(7.0 * s, row.height() * 0.45);
    Rect::from_min_max(
        Pos2::new(left, row.center().y - half_h),
        Pos2::new(right.max(left + 20.0 * s), row.center().y + half_h),
    )
}

pub(super) fn paint_plus_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let half = size * 0.5;
    let st = Stroke::new((1.6 * s).max(1.2), color);
    painter.line_segment(
        [
            Pos2::new(center.x - half, center.y),
            Pos2::new(center.x + half, center.y),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - half),
            Pos2::new(center.x, center.y + half),
        ],
        st,
    );
}

pub(super) fn paint_clock_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, s: f32) {
    let r = size * 0.44;
    let st = Stroke::new((1.25 * s).max(1.0), color);
    painter.circle_stroke(center, r, st);
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(center.x, center.y - r * 0.56),
            center,
            Pos2::new(center.x + r * 0.46, center.y + r * 0.14),
        ],
        st,
    ));
}

pub(super) fn paint_return_arrow_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    s: f32,
) {
    let u = size * 0.5;
    let p0 = Pos2::new(center.x + 0.72 * u, center.y - 0.52 * u);
    let p1 = Pos2::new(center.x + 0.72 * u, center.y + 0.26 * u);
    let p2 = Pos2::new(center.x - 0.72 * u, center.y + 0.26 * u);
    let head_up = Pos2::new(p2.x + 0.42 * u, p2.y - 0.40 * u);
    let head_dn = Pos2::new(p2.x + 0.42 * u, p2.y + 0.40 * u);
    let st = Stroke::new((1.45 * s).max(1.1), color);
    painter.add(egui::Shape::line(vec![p0, p1, p2], st));
    painter.add(egui::Shape::line(vec![head_up, p2, head_dn], st));
}

pub(super) fn paint_more_dots_icon(painter: &egui::Painter, center: Pos2, color: Color32, s: f32) {
    let r = (1.3 * s).max(1.0);
    let step = 4.2 * s;
    for dx in [-step, 0.0, step] {
        painter.circle_filled(Pos2::new(center.x + dx, center.y), r, color);
    }
}

pub(super) fn paint_action_pill(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    fill: Color32,
    ink: Color32,
    s: f32,
) {
    painter.rect_filled(rect, 5.5 * s, fill);
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
        ink,
    );
    paint_crisp_galley(
        painter,
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink,
    );
}

pub(super) fn render_empty_state(
    ui: &mut egui::Ui,
    rect: Rect,
    theme: TodoPageTheme,
    s: f32,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let label = ui.painter().layout_no_wrap(
        "今天还没有待办".to_owned(),
        tfont(Surface::Panel, TypeRole::Callout, s),
        theme.muted,
    );
    let show_icon = rect.height() >= 44.0 * s;
    let show_hint = rect.height() >= 66.0 * s;
    let hint = show_hint.then(|| {
        ui.painter().layout_no_wrap(
            "点右侧时钟可设重复周期与定时提醒".to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            theme.muted,
        )
    });
    let icon_size = 22.0 * s;
    let icon_gap = 4.0 * s;
    let hint_gap = 3.0 * s;

    let mut total_h = label.size().y;
    if show_icon {
        total_h += icon_size + icon_gap;
    }
    if let Some(h) = &hint {
        total_h += hint_gap + h.size().y;
    }

    let mut cur_y = (rect.center().y - total_h * 0.5).max(rect.top());
    let cx = rect.center().x;

    if show_icon {
        let icon_center = Pos2::new(cx, cur_y + icon_size * 0.5);
        paint_minimal_checklist_icon(ui.painter(), icon_center, icon_size, theme, s);
        cur_y += icon_size + icon_gap;
    }

    let label_h = label.size().y;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(cx - label.size().x * 0.5, cur_y),
        label,
        theme.muted,
    );
    cur_y += label_h;

    if let Some(h) = hint {
        cur_y += hint_gap;
        if cur_y + h.size().y <= rect.bottom() + 0.5 {
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(cx - h.size().x * 0.5, cur_y),
                h,
                theme.muted,
            );
        }
    }
}

pub(super) fn paint_schedule_dot(
    painter: &egui::Painter,
    rect: Rect,
    highlighted: bool,
    theme: TodoPageTheme,
    s: f32,
) {
    let r = (3.4 * s).max(2.6);
    let stroke_col = if highlighted {
        theme.accent
    } else {
        theme.muted
    };
    painter.circle_stroke(rect.center(), r, Stroke::new((1.25 * s).max(1.0), stroke_col));
}

fn paint_minimal_checklist_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    theme: TodoPageTheme,
    s: f32,
) {
    let box_rect = Rect::from_center_size(center, Vec2::splat(size));
    let corner = 7.0 * s;
    painter.rect_stroke(
        box_rect,
        corner,
        Stroke::new((1.4 * s).max(1.0), theme.empty_icon),
        StrokeKind::Inside,
    );

    let line_st = Stroke::new((1.35 * s).max(1.0), theme.empty_icon);
    let soft_st = Stroke::new((1.25 * s).max(1.0), theme.empty_icon_soft);
    let check_x = center.x - size * 0.23;
    let line_left = center.x - size * 0.06;

    // 第 1 行：已勾选 + 长横线
    let y0 = center.y - size * 0.22;
    island_paint::paint_check_icon(
        painter,
        Pos2::new(check_x, y0),
        size * 0.17,
        1.0,
        (1.25 * s).max(1.0),
        theme.empty_icon,
    );
    painter.line_segment(
        [Pos2::new(line_left, y0), Pos2::new(center.x + size * 0.28, y0)],
        line_st,
    );

    // 第 2 行：已勾选 + 中横线
    let y1 = center.y;
    island_paint::paint_check_icon(
        painter,
        Pos2::new(check_x, y1),
        size * 0.17,
        1.0,
        (1.25 * s).max(1.0),
        theme.empty_icon,
    );
    painter.line_segment(
        [Pos2::new(line_left, y1), Pos2::new(center.x + size * 0.24, y1)],
        line_st,
    );

    // 第 3 行：未勾选圆圈 + 短横线
    let y2 = center.y + size * 0.22;
    painter.circle_stroke(Pos2::new(check_x, y2), size * 0.072, soft_st);
    painter.line_segment(
        [Pos2::new(line_left, y2), Pos2::new(center.x + size * 0.19, y2)],
        soft_st,
    );
}

pub(super) fn paint_checkbox(
    painter: &egui::Painter,
    rect: Rect,
    ct: f32,
    highlighted: bool,
    theme: TodoPageTheme,
    s: f32,
) {
    let corner = 4.0 * s;
    if ct < 0.45 {
        let stroke_col = if highlighted {
            theme.accent
        } else {
            theme.check_border
        };
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new((1.3 * s).max(1.0), stroke_col),
            StrokeKind::Inside,
        );
    }
    if ct > 0.01 {
        let scale = ease_out_cubic((ct / 0.55).min(1.0));
        let fill_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        painter.rect_filled(fill_rect, corner * scale, theme.check_fill);
        let check_p = smoothstep((ct - 0.25) / 0.75);
        if check_p > 0.01 {
            island_paint::paint_check_icon(
                painter,
                rect.center(),
                8.2 * s,
                check_p,
                (1.6 * s).max(1.25),
                theme.check_ink,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_task_name(
    ui: &egui::Ui,
    rect: Rect,
    item: &TodoItem,
    ct: f32,
    due_undone: bool,
    theme: TodoPageTheme,
    s: f32,
) {
    let painter = ui.painter().with_clip_rect(rect);

    let time_badge = item.normalized_remind_time().map(|rt| {
        let text = if item.nag_until_done {
            format!("{rt}·催")
        } else {
            rt
        };
        let (ink, bg, weight) = if due_undone {
            (theme.danger, Some(theme.danger_soft), Weight::Medium)
        } else {
            let base = if item.nag_until_done {
                theme.accent
            } else {
                theme.secondary
            };
            (mix_rgb(base, theme.muted, ct * 0.75), None, Weight::Regular)
        };
        let g = ui.painter().layout_no_wrap(
            text,
            tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
            ink,
        );
        (g, ink, bg)
    });

    let tag_text = if item.is_repeating() {
        Some(item.schedule_label())
    } else {
        let short_date = item.due_date.as_deref().and_then(|d| {
            let trimmed = d.trim();
            if trimmed.len() == 10 && trimmed.as_bytes()[4] == b'-' {
                Some(&trimmed[5..])
            } else if !trimmed.is_empty() {
                Some(trimmed)
            } else {
                None
            }
        });
        let src_tag = item.created_by.as_deref().map(|src| {
            if src.contains("MCP") || src.contains("Codex") {
                "AI"
            } else {
                "外部"
            }
        });
        match (short_date, src_tag) {
            (Some(d), Some(s_tag)) => Some(format!("{d}·{s_tag}")),
            (Some(d), None) => Some(d.to_owned()),
            (None, Some(s_tag)) => Some(s_tag.to_owned()),
            (None, None) => None,
        }
    };
    let tag_galley = tag_text.map(|label| {
        let tag_ink = mix_rgb(theme.accent, theme.muted, ct * 0.75);
        let g = ui.painter().layout_no_wrap(
            label,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
            tag_ink,
        );
        (g, tag_ink)
    });

    let time_reserved = time_badge.as_ref().map_or(0.0, |(g, _, bg)| {
        let pad = if bg.is_some() { 8.0 * s } else { 0.0 };
        g.size().x + pad + 5.5 * s
    });
    let tag_reserved = tag_galley
        .as_ref()
        .map_or(0.0, |(g, _)| g.size().x + 5.0 * s);
    let max_title_w = (rect.width() - time_reserved - tag_reserved).max(24.0 * s);

    let title_ink = mix_rgb(theme.primary, theme.muted, ct);
    let name = fit_single_line_galley(
        ui.painter(),
        &item.text,
        tfont(Surface::Panel, TypeRole::Body, s),
        title_ink,
        max_title_w,
    );
    let title_w = name.size().x.min(max_title_w);
    let title_pos = Pos2::new(rect.left(), rect.center().y - name.size().y * 0.5);
    paint_crisp_galley(&painter, title_pos, name, title_ink);

    let mut cur_x = rect.left() + title_w;
    if let Some((badge, badge_ink, badge_bg)) = time_badge {
        let pad_x = if badge_bg.is_some() { 4.0 * s } else { 0.0 };
        let bw = badge.size().x + pad_x * 2.0;
        let bx = cur_x + 5.5 * s;
        if bx + bw <= rect.right() + 0.5 {
            if let Some(fill) = badge_bg {
                let bh = (badge.size().y + 2.5 * s).min(rect.height() - 4.0 * s);
                let br = Rect::from_min_size(
                    Pos2::new(bx, rect.center().y - bh * 0.5),
                    Vec2::new(bw, bh),
                );
                painter.rect_filled(br, 4.0 * s, fill);
            }
            paint_crisp_galley(
                &painter,
                Pos2::new(bx + pad_x, rect.center().y - badge.size().y * 0.5 + 0.2 * s),
                badge,
                badge_ink,
            );
            cur_x = bx + bw;
        }
    }

    if let Some((tag, tag_ink)) = tag_galley {
        let tag_x = cur_x + 5.0 * s;
        if tag_x + tag.size().x <= rect.right() + 0.5 {
            paint_crisp_galley(
                &painter,
                Pos2::new(tag_x, rect.center().y - tag.size().y * 0.5 + 0.3 * s),
                tag,
                tag_ink,
            );
        }
    }

    if ct > 0.01 && title_w > 0.0 {
        let strike_w = title_w * smoothstep((ct - 0.15) / 0.85);
        if strike_w > 0.5 {
            painter.hline(
                rect.left()..=rect.left() + strike_w,
                rect.center().y + 0.5 * s,
                Stroke::new((1.05 * s).max(1.0), theme.strike_ink),
            );
        }
    }
}
