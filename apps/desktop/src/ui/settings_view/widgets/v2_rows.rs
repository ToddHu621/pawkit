//! 设置页 v2 行型图标、徽章、导航行、开关行、控件行与异常提示条。

use super::v3_expand::layout_ellipsized_line;
use crate::config::PawTab;
use crate::ui::paw_panel::paint_tab_vector_icon;
use crate::ui::theme::{
    paint_crisp_galley, paint_nav_icon, sfont, sfont_w, switch_response, SettingsPalette, TypeRole,
    Weight,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

// ==================== 设置 v2 行组件、主题色卡与胶囊快切芯片 ====================

#[derive(Clone, Copy, Debug)]
pub(in crate::ui::settings_view) enum RowIcon {
    Home,
    Nav(usize),
    Tab(PawTab),
    Moon,
    Briefcase,
    Message,
    Bell,
    Chart,
    Layers,
    Fullscreen,
    WindowAvoid,
    Keyboard,
    Battery,
    Clock,
    Wireless,
    TrendUp,
    AiSpark,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::ui::settings_view) struct RowBadge {
    pub icon: RowIcon,
    pub fg: Color32,
    pub bg: Color32,
}

pub(in crate::ui::settings_view) fn purple_tint(pal: &SettingsPalette) -> (Color32, Color32) {
    if pal.dark {
        (Color32::from_rgb(196, 168, 252), Color32::from_rgb(48, 39, 68))
    } else {
        (Color32::from_rgb(124, 75, 176), Color32::from_rgb(243, 234, 251))
    }
}

pub(in crate::ui::settings_view) fn amber_tint(pal: &SettingsPalette) -> (Color32, Color32) {
    if pal.dark {
        (Color32::from_rgb(251, 191, 36), Color32::from_rgb(64, 48, 24))
    } else {
        (Color32::from_rgb(180, 83, 9), Color32::from_rgb(254, 243, 226))
    }
}

pub(in crate::ui::settings_view) fn paint_row_icon(
    painter: &egui::Painter,
    icon: RowIcon,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.105).clamp(1.25, 1.6);
    let st = Stroke::new(sw, color);
    let s = size / 16.0;
    let pt = |dx: f32, dy: f32| center + Vec2::new(dx * s, dy * s);
    match icon {
        RowIcon::Home => {
            painter.add(egui::Shape::closed_line(
                vec![
                    pt(-5.6, -0.6),
                    pt(0.0, -5.4),
                    pt(5.6, -0.6),
                    pt(5.6, 5.4),
                    pt(-5.6, 5.4),
                ],
                st,
            ));
            painter.add(egui::Shape::line(
                vec![pt(-1.8, 5.4), pt(-1.8, 1.4), pt(1.8, 1.4), pt(1.8, 5.4)],
                st,
            ));
        }
        RowIcon::Nav(idx) => paint_nav_icon(painter, idx, center, color),
        RowIcon::Tab(tab) => paint_tab_vector_icon(painter, tab, center, size * 0.94, color),
        RowIcon::Moon => {
            let mut pts = Vec::with_capacity(14);
            for i in 0..=12 {
                let a = 0.65 + (std::f32::consts::TAU - 1.75) * (i as f32 / 12.0);
                pts.push(center + Vec2::new(a.cos(), a.sin()) * (5.2 * s));
            }
            painter.add(egui::Shape::line(pts, st));
            let mut inner = Vec::with_capacity(10);
            for i in 0..=8 {
                let a = 0.65 + (std::f32::consts::TAU - 1.75) * (i as f32 / 8.0);
                let c2 = center + Vec2::new(2.3 * s, -1.6 * s);
                inner.push(c2 + Vec2::new(a.cos(), a.sin()) * (4.1 * s));
            }
            if let (Some(&a), Some(&b)) = (inner.first(), inner.last()) {
                painter.line_segment([a, b], Stroke::new(sw * 0.6, Color32::TRANSPARENT));
            }
            painter.add(egui::Shape::line(
                vec![
                    pt(4.1, 3.1),
                    pt(1.2, 2.0),
                    pt(-0.4, -0.2),
                    pt(-0.2, -3.1),
                    pt(1.5, -5.0),
                ],
                Stroke::new((sw * 0.92).max(1.1), color),
            ));
        }
        RowIcon::Briefcase => {
            let body = Rect::from_center_size(pt(0.0, 1.2), Vec2::new(11.6 * s, 8.2 * s));
            painter.rect_stroke(body, 2.0 * s, st, StrokeKind::Inside);
            let handle = Rect::from_center_size(pt(0.0, -3.6), Vec2::new(4.4 * s, 2.2 * s));
            painter.rect_stroke(handle, 1.0 * s, st, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(body.left() + s, body.center().y), Pos2::new(body.right() - s, body.center().y)],
                Stroke::new((sw * 0.85).max(1.0), color),
            );
        }
        RowIcon::Message => {
            let r = Rect::from_center_size(pt(0.0, -0.8), Vec2::new(11.4 * s, 8.4 * s));
            painter.rect_stroke(r, 2.4 * s, st, StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![pt(-2.8, 3.2), pt(-3.8, 5.6), pt(0.2, 3.2)],
                st,
            ));
        }
        RowIcon::Bell => {
            painter.add(egui::Shape::closed_line(
                vec![
                    pt(-4.6, 3.4),
                    pt(-3.6, 1.6),
                    pt(-3.6, -1.6),
                    pt(-2.2, -4.2),
                    pt(0.0, -4.8),
                    pt(2.2, -4.2),
                    pt(3.6, -1.6),
                    pt(3.6, 1.6),
                    pt(4.6, 3.4),
                ],
                st,
            ));
            painter.line_segment([pt(-1.4, 5.2), pt(1.4, 5.2)], st);
        }
        RowIcon::Chart => {
            painter.line_segment([pt(-5.2, 5.0), pt(5.2, 5.0)], st);
            let bar_st = Stroke::new((sw * 1.25).max(1.6), color);
            painter.line_segment([pt(-3.2, 3.4), pt(-3.2, 0.2)], bar_st);
            painter.line_segment([pt(0.0, 3.4), pt(0.0, -3.8)], bar_st);
            painter.line_segment([pt(3.2, 3.4), pt(3.2, -1.6)], bar_st);
        }
        RowIcon::Layers => {
            painter.add(egui::Shape::closed_line(
                vec![pt(0.0, -5.2), pt(5.6, -2.2), pt(0.0, 0.8), pt(-5.6, -2.2)],
                st,
            ));
            painter.add(egui::Shape::line(
                vec![pt(-5.6, 0.9), pt(0.0, 3.6), pt(5.6, 0.9)],
                st,
            ));
            painter.add(egui::Shape::line(
                vec![pt(-5.6, 3.5), pt(0.0, 6.0), pt(5.6, 3.5)],
                st,
            ));
        }
        RowIcon::Fullscreen => {
            let arm = 2.6;
            let b = 5.0;
            painter.add(egui::Shape::line(vec![pt(-b, -b + arm), pt(-b, -b), pt(-b + arm, -b)], st));
            painter.add(egui::Shape::line(vec![pt(b - arm, -b), pt(b, -b), pt(b, -b + arm)], st));
            painter.add(egui::Shape::line(vec![pt(-b, b - arm), pt(-b, b), pt(-b + arm, b)], st));
            painter.add(egui::Shape::line(vec![pt(b - arm, b), pt(b, b), pt(b, b - arm)], st));
        }
        RowIcon::WindowAvoid => {
            let frame = Rect::from_center_size(pt(0.0, 0.0), Vec2::new(11.6 * s, 9.2 * s));
            painter.rect_stroke(frame, 2.0 * s, st, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(frame.left() + s, frame.top() + 3.0 * s), Pos2::new(frame.right() - s, frame.top() + 3.0 * s)],
                Stroke::new((sw * 0.85).max(1.0), color),
            );
        }
        RowIcon::Keyboard => {
            let frame = Rect::from_center_size(pt(0.0, 0.2), Vec2::new(12.0 * s, 8.2 * s));
            painter.rect_stroke(frame, 1.8 * s, st, StrokeKind::Inside);
            for dx in [-3.4_f32, -1.1, 1.1, 3.4] {
                painter.circle_filled(pt(dx, -1.1), 0.75 * s, color);
            }
            painter.line_segment([pt(-2.8, 1.9), pt(2.8, 1.9)], st);
        }
        RowIcon::Battery => {
            let body = Rect::from_center_size(pt(-0.6, 0.0), Vec2::new(10.6 * s, 6.8 * s));
            painter.rect_stroke(body, 1.6 * s, st, StrokeKind::Inside);
            let fill = Rect::from_min_size(
                Pos2::new(body.left() + 2.0 * s, body.top() + 2.0 * s),
                Vec2::new(4.4 * s, (body.height() - 4.0 * s).max(1.5)),
            );
            painter.rect_filled(fill, 0.7 * s, color);
            painter.line_segment(
                [Pos2::new(body.right() + 1.3 * s, center.y - 1.5 * s), Pos2::new(body.right() + 1.3 * s, center.y + 1.5 * s)],
                Stroke::new((sw * 1.15).max(1.4), color),
            );
        }
        RowIcon::Clock => {
            painter.circle_stroke(center, 5.4 * s, st);
            painter.add(egui::Shape::line(vec![pt(0.0, -3.0), pt(0.0, 0.2), pt(2.4, 1.6)], st));
        }
        RowIcon::Wireless => {
            // 双耳无线耳机极简矢量轮廓
            painter.circle_stroke(pt(-2.8, -1.8), 2.1 * s, st);
            painter.line_segment([pt(-2.8, 0.3), pt(-2.8, 4.8)], st);
            painter.circle_stroke(pt(2.8, -1.8), 2.1 * s, st);
            painter.line_segment([pt(2.8, 0.3), pt(2.8, 4.8)], st);
        }
        RowIcon::TrendUp => {
            painter.add(egui::Shape::line(
                vec![pt(-5.2, 3.2), pt(-1.6, -0.4), pt(1.0, 1.6), pt(5.0, -3.2)],
                st,
            ));
            painter.add(egui::Shape::line(
                vec![pt(2.4, -3.2), pt(5.0, -3.2), pt(5.0, -0.6)],
                st,
            ));
        }
        RowIcon::AiSpark => {
            painter.add(egui::Shape::line(vec![pt(-4.6, 4.4), pt(0.0, -4.6), pt(4.6, 4.4)], st));
            painter.line_segment([pt(-2.5, 1.4), pt(2.5, 1.4)], st);
        }
    }
}

pub(super) fn paint_chevron_right(painter: &egui::Painter, center: Pos2, color: Color32) {
    painter.add(egui::Shape::line(
        vec![
            center + Vec2::new(-2.2, -4.0),
            center + Vec2::new(2.0, 0.0),
            center + Vec2::new(-2.2, 4.0),
        ],
        Stroke::new(1.4_f32, color),
    ));
}

pub(super) fn paint_row_badge(painter: &egui::Painter, center: Pos2, badge: RowBadge) {
    let r = Rect::from_center_size(center, Vec2::splat(28.0));
    painter.rect_filled(r, 8.0, badge.bg);
    paint_row_icon(painter, badge.icon, center, 15.0, badge.fg);
}

pub(super) fn paint_row_text_clipped(
    painter: &egui::Painter,
    left_x: f32,
    right_x: f32,
    cy: f32,
    title: &str,
    subtitle: &str,
    pal: &SettingsPalette,
) {
    let max_w = (right_x - left_x).max(20.0);
    let clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(left_x - 1.0, cy - 26.0),
        Pos2::new(right_x, cy + 26.0),
    ));
    let p = painter.with_clip_rect(clip);
    if subtitle.is_empty() {
        let g = layout_ellipsized_line(&p, title, sfont(TypeRole::Body), pal.text, max_w);
        paint_crisp_galley(&p, Pos2::new(left_x, cy - g.size().y * 0.5), g, pal.text);
    } else {
        let g_title = layout_ellipsized_line(&p, title, sfont(TypeRole::Body), pal.text, max_w);
        // 截断超长副标题并加省略号，保证在 820×560 与双栏下零溢出
        let sub_galley =
            layout_ellipsized_line(&p, subtitle, sfont(TypeRole::Footnote), pal.muted, max_w);
        let total_h = g_title.size().y + 2.0 + sub_galley.size().y;
        let title_y = cy - total_h * 0.5;
        let sub_y = title_y + g_title.size().y + 2.0;
        paint_crisp_galley(&p, Pos2::new(left_x, title_y), g_title, pal.text);
        paint_crisp_galley(&p, Pos2::new(left_x, sub_y), sub_galley, pal.muted);
    }
}

pub(in crate::ui::settings_view) fn v2_section_header(
    ui: &mut egui::Ui,
    title: &str,
    link_label: Option<&str>,
    pal: &SettingsPalette,
) -> bool {
    let mut clicked = false;
    let w = ui.available_width().max(80.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, 22.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(w);
            ui.label(
                egui::RichText::new(title)
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .color(pal.muted),
            );
            if let Some(link) = link_label {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let g = ui.painter().layout_no_wrap(
                        link.to_owned(),
                        sfont(TypeRole::Callout),
                        pal.caramel,
                    );
                    let (r, resp) = ui.allocate_exact_size(
                        Vec2::new(g.size().x + 6.0, 20.0),
                        Sense::click(),
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, link)
                    });
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 5.0, pal.caramel_soft);
                    }
                    paint_crisp_galley(
                        ui.painter(),
                        r.center() - g.size() * 0.5,
                        g,
                        pal.caramel,
                    );
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        clicked = true;
                    }
                });
            }
        },
    );
    ui.add_space(4.0);
    clicked
}

pub(in crate::ui::settings_view) fn v2_card_frame(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width().max(120.0);
    egui::Frame::NONE
        .fill(pal.card_bg)
        .corner_radius(12)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .inner_margin(egui::Margin::symmetric(12, 3))
        .show(ui, |ui| {
            ui.set_width((w - 24.0).max(80.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(ui);
        });
}

pub(in crate::ui::settings_view) fn v2_row_divider(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        Stroke::new(1.0_f32, pal.row_divider),
    );
}

/// 行型 A：纯导航行（可选左侧色标 + 标题 + 实时副标题 + 可选状态徽章 + `›`）。
pub(in crate::ui::settings_view) fn v2_nav_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    pill: Option<(&str, Color32, Color32)>,
) -> egui::Response {
    let width = ui.available_width().max(80.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::hover());
    let response = ui
        .interact(inner, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));

    let painter = ui.painter();
    if response.hovered() || response.is_pointer_button_down_on() {
        painter.rect_filled(
            inner.shrink2(Vec2::new(0.0, 2.0)),
            8.0,
            if response.is_pointer_button_down_on() {
                pal.caramel_soft
            } else {
                pal.nav_hover
            },
        );
    }
    if response.has_focus() {
        painter.rect_stroke(
            inner.shrink2(Vec2::new(0.0, 2.0)),
            8.0,
            Stroke::new(2.0_f32, pal.caramel),
            StrokeKind::Inside,
        );
    }

    let mut left_x = inner.left() + 8.0;
    if let Some(b) = badge {
        paint_row_badge(painter, Pos2::new(left_x + 14.0, inner.center().y), b);
        left_x += 38.0;
    }

    let mut right_x = inner.right() - 24.0;
    paint_chevron_right(painter, Pos2::new(inner.right() - 12.0, inner.center().y), pal.muted);

    if let Some((pill_text, fg, bg)) = pill {
        let g = painter.layout_no_wrap(pill_text.to_owned(), sfont(TypeRole::Caption), fg);
        let pw = (g.size().x + 14.0).min((inner.width() * 0.34).max(56.0));
        let pr = Rect::from_center_size(Pos2::new(right_x - pw * 0.5 - 4.0, inner.center().y), Vec2::new(pw, 21.0));
        painter.rect_filled(pr, 10.5, bg);
        paint_crisp_galley(painter, pr.center() - g.size() * 0.5, g, fg);
        right_x = pr.left() - 8.0;
    }

    paint_row_text_clipped(painter, left_x, right_x, inner.center().y, title, subtitle, pal);
    response
}

/// 行型 B：开关 + 详情行（开关区约 52px 独立热区，点击只切换开关；行其余区域和 `›` 进入详情）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v2_switch_nav_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    value: &mut bool,
    has_detail: bool,
) -> (bool, egui::Response) {
    let width = ui.available_width().max(120.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::hover());

    let chev_w = if has_detail { 26.0 } else { 0.0 };
    let sep_w = if has_detail { 9.0 } else { 0.0 };
    let sw_w = 50.0;
    let sw_right = inner.right() - chev_w - sep_w;
    let sw_left = (sw_right - sw_w).max(inner.left() + 60.0);

    let left_rect = Rect::from_min_max(inner.min, Pos2::new(sw_left, inner.max.y));
    let sw_rect = Rect::from_min_max(Pos2::new(sw_left, inner.min.y), Pos2::new(sw_right, inner.max.y));
    let chev_rect = Rect::from_min_max(Pos2::new(inner.right() - chev_w, inner.min.y), inner.max);

    let left_resp = if has_detail {
        ui.interact(left_rect, ui.make_persistent_id((id, "detail")), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        ui.interact(left_rect, ui.make_persistent_id((id, "lbl")), Sense::hover())
    };
    if has_detail {
        left_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    }

    let sw_id = ui.make_persistent_id((id, "sw"));
    let sw_raw = ui.interact(sw_rect, sw_id, Sense::click());

    let chev_resp = if has_detail {
        let r = ui
            .interact(chev_rect, ui.make_persistent_id((id, "chev")), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{title}，查看详情"))
        });
        Some(r)
    } else {
        None
    };

    let nav_hovered = has_detail
        && (left_resp.hovered() || chev_resp.as_ref().is_some_and(egui::Response::hovered));
    let nav_down = has_detail
        && (left_resp.is_pointer_button_down_on()
            || chev_resp
                .as_ref()
                .is_some_and(egui::Response::is_pointer_button_down_on));

    let painter = ui.painter();
    if nav_hovered || nav_down {
        let fill = if nav_down { pal.caramel_soft } else { pal.nav_hover };
        painter.rect_filled(inner.shrink2(Vec2::new(0.0, 2.0)), 8.0, fill);
    }
    if has_detail
        && (left_resp.has_focus() || chev_resp.as_ref().is_some_and(egui::Response::has_focus))
    {
        painter.rect_stroke(
            inner.shrink2(Vec2::new(0.0, 2.0)),
            8.0,
            Stroke::new(2.0_f32, pal.caramel),
            StrokeKind::Inside,
        );
    }

    let mut left_x = inner.left() + 8.0;
    if let Some(b) = badge {
        paint_row_badge(painter, Pos2::new(left_x + 14.0, inner.center().y), b);
        left_x += 38.0;
    }
    paint_row_text_clipped(
        painter,
        left_x,
        sw_left - 8.0,
        inner.center().y,
        title,
        subtitle,
        pal,
    );

    let sw_label = format!("{title}，开关");
    let toggled = switch_response(
        ui,
        sw_raw,
        sw_rect.center(),
        sw_id,
        &sw_label,
        value,
        pal.caramel,
        pal,
    );

    if has_detail {
        let sep_x = inner.right() - chev_w - 3.0;
        painter.line_segment(
            [
                Pos2::new(sep_x, inner.center().y - 12.0),
                Pos2::new(sep_x, inner.center().y + 12.0),
            ],
            Stroke::new(1.0_f32, pal.row_divider),
        );
        paint_chevron_right(painter, chev_rect.center(), pal.muted);
    }

    let detail_resp = if let Some(cr) = chev_resp {
        left_resp.union(cr)
    } else {
        left_resp
    };
    (toggled, detail_resp)
}

/// 行型 C：行内取值控件 + 可选详情入口（窄窗自动折行，杜绝横向溢出）。
#[allow(dead_code, clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v2_control_nav_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    has_detail: bool,
    add_control: impl FnOnce(&mut egui::Ui),
) -> Option<egui::Response> {
    let width = ui.available_width().max(120.0);
    let mut detail_resp: Option<egui::Response> = None;

    if width < 430.0 {
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.add_space(4.0);
            if has_detail {
                let r = v2_nav_row(ui, pal, (id, "narrow"), badge, title, subtitle, None);
                detail_resp = Some(r);
            } else {
                let (head, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
                let mut lx = head.left() + 6.0;
                if let Some(b) = badge {
                    paint_row_badge(ui.painter(), Pos2::new(lx + 14.0, head.center().y), b);
                    lx += 38.0;
                }
                paint_row_text_clipped(ui.painter(), lx, head.right() - 4.0, head.center().y, title, subtitle, pal);
            }
            ui.horizontal_wrapped(|ui| {
                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                    add_control,
                );
            });
            ui.add_space(6.0);
        });
        return detail_resp;
    }

    ui.allocate_ui_with_layout(
        Vec2::new(width, 54.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(width);
            let bg_slot = has_detail.then(|| ui.painter().add(egui::Shape::Noop));
            let focus_slot = has_detail.then(|| ui.painter().add(egui::Shape::Noop));

            let label_w = (width * 0.44).clamp(136.0, 290.0);
            let (left_rect, _) = ui.allocate_exact_size(Vec2::new(label_w, 54.0), Sense::hover());
            let left_resp = if has_detail {
                let r = ui
                    .interact(left_rect, ui.make_persistent_id((id, "ctl_detail")), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
                Some(r)
            } else {
                None
            };

            let mut lx = left_rect.left() + 8.0;
            if let Some(b) = badge {
                paint_row_badge(ui.painter(), Pos2::new(lx + 14.0, left_rect.center().y), b);
                lx += 38.0;
            }
            paint_row_text_clipped(
                ui.painter(),
                lx,
                left_rect.right() - 6.0,
                left_rect.center().y,
                title,
                subtitle,
                pal,
            );

            let mut chev_resp: Option<egui::Response> = None;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if has_detail {
                    let (cr, chev) = ui.allocate_exact_size(Vec2::new(24.0, 36.0), Sense::click());
                    let chev = chev.on_hover_cursor(egui::CursorIcon::PointingHand);
                    chev.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("{title}，查看详情"),
                        )
                    });
                    paint_chevron_right(ui.painter(), cr.center(), pal.muted);

                    let (sep, _) = ui.allocate_exact_size(Vec2::new(1.0, 24.0), Sense::hover());
                    ui.painter().line_segment(
                        [Pos2::new(sep.center().x, sep.top()), Pos2::new(sep.center().x, sep.bottom())],
                        Stroke::new(1.0_f32, pal.row_divider),
                    );
                    chev_resp = Some(chev);
                }
                add_control(ui);
            });

            if has_detail {
                let full_rect =
                    Rect::from_min_size(left_rect.min, Vec2::new(width, left_rect.height()));
                let highlight_rect = full_rect.shrink2(Vec2::new(0.0, 2.0));
                let nav_hovered = left_resp.as_ref().is_some_and(egui::Response::hovered)
                    || chev_resp.as_ref().is_some_and(egui::Response::hovered);
                let nav_down = left_resp
                    .as_ref()
                    .is_some_and(egui::Response::is_pointer_button_down_on)
                    || chev_resp
                        .as_ref()
                        .is_some_and(egui::Response::is_pointer_button_down_on);
                let nav_focused = left_resp.as_ref().is_some_and(egui::Response::has_focus)
                    || chev_resp.as_ref().is_some_and(egui::Response::has_focus);

                if nav_hovered || nav_down {
                    if let Some(slot) = bg_slot {
                        let fill = if nav_down {
                            pal.caramel_soft
                        } else {
                            pal.nav_hover
                        };
                        ui.painter().set(
                            slot,
                            egui::epaint::RectShape::filled(highlight_rect, 8.0, fill),
                        );
                    }
                }
                if nav_focused {
                    if let Some(slot) = focus_slot {
                        ui.painter().set(
                            slot,
                            egui::epaint::RectShape::stroke(
                                highlight_rect,
                                8.0,
                                Stroke::new(2.0_f32, pal.caramel),
                                StrokeKind::Inside,
                            ),
                        );
                    }
                }
                detail_resp = match (left_resp, chev_resp) {
                    (Some(l), Some(c)) => Some(l.union(c)),
                    (Some(l), None) => Some(l),
                    (None, Some(c)) => Some(c),
                    (None, None) => None,
                };
            }
        },
    );
    detail_resp
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::settings_view) enum AlertRowAction {
    None,
    Open,
    Dismiss,
    ToggleExpand,
}

/// 行型 D：精简内联状态提示行（暖瓷底色 + 细指示点 + 单行截断文案 + 轻量文字跳转 + 可暂隐）。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v2_alert_strip_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    title: &str,
    detail: &str,
    action_label: &str,
    is_error: bool,
    extra_toggle_label: Option<&str>,
) -> AlertRowAction {
    let dot_col = if is_error {
        pal.coral
    } else {
        amber_tint(pal).0
    };
    let width = ui.available_width().max(120.0);
    let (row, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::hover());

    // 从右侧精确扣出「关闭 ×」「轻量跳转」「展开更多」热区，保证窄窗绝对零溢出
    let dismiss_rect = Rect::from_center_size(
        Pos2::new(row.right() - 12.0, row.center().y),
        Vec2::splat(22.0),
    );
    let dismiss_resp = ui
        .interact(
            dismiss_rect,
            ui.make_persistent_id((id, "dismiss")),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    dismiss_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "暂时隐藏此提示")
    });

    let link_text = format!("{action_label} ›");
    let link_g = ui.painter().layout_no_wrap(
        link_text.clone(),
        sfont_w(TypeRole::Callout, Weight::Medium),
        pal.caramel,
    );
    let link_w = (link_g.size().x + 12.0).min((width * 0.28).max(52.0));
    let link_rect = Rect::from_center_size(
        Pos2::new(dismiss_rect.left() - 4.0 - link_w * 0.5, row.center().y),
        Vec2::new(link_w, 24.0),
    );
    let link_resp = ui
        .interact(
            link_rect,
            ui.make_persistent_id((id, "action")),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    link_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, action_label));

    let mut controls_left = link_rect.left() - 4.0;
    let toggle_pair = extra_toggle_label.map(|lbl| {
        let g = ui
            .painter()
            .layout_no_wrap(lbl.to_owned(), sfont(TypeRole::Footnote), pal.muted);
        let tw = (g.size().x + 12.0).min((width * 0.26).max(48.0));
        let tr = Rect::from_center_size(
            Pos2::new(controls_left - tw * 0.5, row.center().y),
            Vec2::new(tw, 22.0),
        );
        controls_left = tr.left() - 6.0;
        let resp = ui
            .interact(tr, ui.make_persistent_id((id, "toggle")), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, lbl));
        (tr, g, resp)
    });

    let body_rect = Rect::from_min_max(row.min, Pos2::new(controls_left.max(row.left() + 40.0), row.max.y));
    let body_resp = ui
        .interact(body_rect, ui.make_persistent_id((id, "body")), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    body_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));

    let painter = ui.painter();
    if body_resp.hovered() || link_resp.hovered() {
        painter.rect_filled(row.shrink2(Vec2::new(0.0, 2.0)), 7.0, pal.nav_hover);
    }

    // 左侧小圆点（外圈柔和光晕，取代刺眼的整块红/粉底框）
    let dot_center = Pos2::new(row.left() + 10.0, row.center().y);
    painter.circle_filled(dot_center, 6.2, dot_col.gamma_multiply(if pal.dark { 0.24 } else { 0.16 }));
    painter.circle_filled(dot_center, 3.2, dot_col);

    // 中部单行文案：标题 + 细分隔点 + 截断详情
    let text_left = row.left() + 24.0;
    let text_right = (controls_left - 4.0).max(text_left + 20.0);
    let text_max_w = (text_right - text_left).max(20.0);
    let clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(text_left - 1.0, row.top()),
        Pos2::new(text_right, row.bottom()),
    ));
    let tp = painter.with_clip_rect(clip);
    let title_g = layout_ellipsized_line(
        &tp,
        title,
        sfont_w(TypeRole::Callout, Weight::Medium),
        pal.text,
        text_max_w,
    );
    let title_w = title_g.size().x;
    paint_crisp_galley(
        &tp,
        Pos2::new(text_left, row.center().y - title_g.size().y * 0.5),
        title_g,
        pal.text,
    );

    let rem_w = text_max_w - title_w - 6.0;
    if !detail.is_empty() && rem_w >= 48.0 {
        let sep_detail = format!("· {detail}");
        let det_g = layout_ellipsized_line(&tp, &sep_detail, sfont(TypeRole::Footnote), pal.muted, rem_w);
        paint_crisp_galley(
            &tp,
            Pos2::new(text_left + title_w + 6.0, row.center().y - det_g.size().y * 0.5),
            det_g,
            pal.muted,
        );
    }

    // 展开/收起多条切换芯片
    let mut toggle_clicked = false;
    if let Some((tr, g, resp)) = toggle_pair {
        if resp.hovered() {
            painter.rect_filled(tr, 6.0, pal.subtle_bg);
        }
        paint_crisp_galley(painter, tr.center() - g.size() * 0.5, g, pal.muted);
        toggle_clicked = resp.clicked();
    }

    // 轻量跳转文字链接
    if link_resp.hovered() {
        painter.rect_filled(link_rect, 6.0, pal.caramel_soft);
    }
    paint_crisp_galley(painter, link_rect.center() - link_g.size() * 0.5, link_g, pal.caramel);

    // 右侧柔和关闭 × 按钮
    if dismiss_resp.hovered() {
        painter.circle_filled(dismiss_rect.center(), 9.5, pal.subtle_bg);
    }
    let x_col = if dismiss_resp.hovered() { pal.text } else { pal.muted };
    let xc = dismiss_rect.center();
    let xr = 3.5;
    let x_stroke = Stroke::new(1.3_f32, x_col);
    painter.line_segment([Pos2::new(xc.x - xr, xc.y - xr), Pos2::new(xc.x + xr, xc.y + xr)], x_stroke);
    painter.line_segment([Pos2::new(xc.x + xr, xc.y - xr), Pos2::new(xc.x - xr, xc.y + xr)], x_stroke);

    if dismiss_resp.clicked() {
        AlertRowAction::Dismiss
    } else if toggle_clicked {
        AlertRowAction::ToggleExpand
    } else if link_resp.clicked() || body_resp.clicked() {
        AlertRowAction::Open
    } else {
        AlertRowAction::None
    }
}
