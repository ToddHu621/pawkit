//! 设置页 v3 原地展开行、纯开关/控件行、定位高亮动效、百宝袋提示条与状态瓦片。

use super::v2_rows::{amber_tint, paint_row_badge, paint_row_text_clipped, RowBadge};
use crate::ui::theme::{
    paint_crisp_galley, sfont, sfont_w, switch_response, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

// ==================== 设置 v3 原地展开行与状态卡片组件 ====================

pub(in crate::ui::settings_view) fn layout_ellipsized_line(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if galley.size().x <= max_w || max_w <= 12.0 {
        return galley;
    }
    let mut chars: Vec<char> = text.chars().collect();
    let mut best = galley;
    while chars.len() > 1 {
        chars.pop();
        let mut cand: String = chars.iter().collect();
        cand.push('…');
        let g = painter.layout_no_wrap(cand, font.clone(), color);
        best = g;
        if best.size().x <= max_w {
            return best;
        }
    }
    best
}

pub(in crate::ui::settings_view) fn paint_chevron_down(
    painter: &egui::Painter,
    center: Pos2,
    color: Color32,
    expanded: bool,
) {
    let pts = if expanded {
        vec![
            center + Vec2::new(-4.0, 2.0),
            center + Vec2::new(0.0, -2.2),
            center + Vec2::new(4.0, 2.0),
        ]
    } else {
        vec![
            center + Vec2::new(-4.0, -2.0),
            center + Vec2::new(0.0, 2.2),
            center + Vec2::new(4.0, -2.0),
        ]
    };
    painter.add(egui::Shape::line(pts, Stroke::new(1.4_f32, color)));
}

pub(in crate::ui::settings_view) fn v3_apply_locate_effect(
    ui: &mut egui::Ui,
    row_rect: Rect,
    highlight_progress: Option<f32>,
    needs_scroll: bool,
    reduce_motion: bool,
    pal: &SettingsPalette,
) {
    if needs_scroll {
        let target = Rect::from_min_max(
            Pos2::new(row_rect.min.x, row_rect.min.y - 12.0),
            Pos2::new(row_rect.max.x, row_rect.max.y + 24.0),
        );
        // 跨页/搜索定位使用即时对齐，避免平滑滚动在多帧期间漂移导致首帧点击失准
        let _ = reduce_motion;
        ui.scroll_to_rect_animation(
            target,
            Some(egui::Align::TOP),
            egui::style::ScrollAnimation::none(),
        );
    }
    if let Some(t) = highlight_progress {
        let t = t.clamp(0.0, 1.0);
        let alpha = if reduce_motion {
            if t < 0.6 {
                0.16
            } else {
                0.0
            }
        } else {
            (1.0 - t).powf(1.4) * 0.24
        };
        if alpha > 0.005 {
            let r = row_rect.shrink2(Vec2::new(0.0, 1.0));
            let painter = ui.painter();
            painter.rect_filled(r, 8.0, pal.caramel.gamma_multiply(alpha));
            painter.rect_stroke(
                r,
                8.0,
                Stroke::new(1.5_f32, pal.caramel.gamma_multiply(alpha * 2.2)),
                StrokeKind::Inside,
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}

/// 行型 ①：纯开关行（无箭头、无竖分隔线、文本区无伪可点悬停态，仅右侧开关可交互）。
pub(in crate::ui::settings_view) fn v3_plain_switch_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    value: &mut bool,
) -> (bool, Rect) {
    let width = ui.available_width().max(120.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::hover());

    let sw_w = 50.0;
    let sw_right = inner.right();
    let sw_left = (sw_right - sw_w).max(inner.left() + 60.0);
    let sw_rect = Rect::from_min_max(
        Pos2::new(sw_left, inner.min.y),
        Pos2::new(sw_right, inner.max.y),
    );

    let sw_id = ui.make_persistent_id((id, "sw"));
    let sw_raw = ui.interact(sw_rect, sw_id, Sense::click());

    let painter = ui.painter();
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
    (toggled, inner)
}

/// 行型 ①：纯控件行（无箭头、无竖分隔线、文本区无伪可点态，宽窄自适应防溢出）。
pub(in crate::ui::settings_view) fn v3_plain_control_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    add_control: impl FnOnce(&mut egui::Ui),
) -> Rect {
    let width = ui.available_width().max(120.0);

    if width < 430.0 {
        let rect = ui
            .push_id(id, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(4.0);
                    let (head, _) = ui.allocate_exact_size(Vec2::new(width, 46.0), Sense::hover());
                    let mut lx = head.left() + 8.0;
                    if let Some(b) = badge {
                        paint_row_badge(ui.painter(), Pos2::new(lx + 14.0, head.center().y), b);
                        lx += 38.0;
                    }
                    paint_row_text_clipped(
                        ui.painter(),
                        lx,
                        head.right() - 4.0,
                        head.center().y,
                        title,
                        subtitle,
                        pal,
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                            add_control,
                        );
                    });
                    ui.add_space(6.0);
                })
                .response
                .rect
            })
            .inner;
        return Rect::from_min_size(rect.min, Vec2::new(width.max(rect.width()), rect.height()));
    }

    let rect = ui
        .push_id(id, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(width, 54.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(width);
                    let label_w = (width * 0.44).clamp(136.0, 290.0);
                    let (left_rect, _) =
                        ui.allocate_exact_size(Vec2::new(label_w, 54.0), Sense::hover());

                    let mut lx = left_rect.left() + 8.0;
                    if let Some(b) = badge {
                        paint_row_badge(
                            ui.painter(),
                            Pos2::new(lx + 14.0, left_rect.center().y),
                            b,
                        );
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

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        add_control(ui);
                    });
                },
            )
            .response
            .rect
        })
        .inner;
    Rect::from_min_size(
        rect.min,
        Vec2::new(width.max(rect.width()), rect.height().max(54.0)),
    )
}

/// 行型 ②：纯展开行（整行可点击展开/收起，含可选状态胶囊与向下/向上箭头）。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v3_expand_header_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    pill: Option<(&str, Color32, Color32)>,
    expanded: bool,
) -> (bool, Rect) {
    let width = ui.available_width().max(80.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::hover());
    let response = ui
        .interact(inner, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{title}，展开或收起设置"),
        )
    });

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
    paint_chevron_down(
        painter,
        Pos2::new(inner.right() - 12.0, inner.center().y),
        if expanded { pal.caramel } else { pal.muted },
        expanded,
    );

    if let Some((pill_text, fg, bg)) = pill {
        let max_pill_w = (inner.width() * 0.34).max(56.0);
        let g = layout_ellipsized_line(
            painter,
            pill_text,
            sfont(TypeRole::Caption),
            fg,
            (max_pill_w - 14.0).max(20.0),
        );
        let pw = (g.size().x + 14.0).min(max_pill_w);
        let pr = Rect::from_center_size(
            Pos2::new(right_x - pw * 0.5 - 4.0, inner.center().y),
            Vec2::new(pw, 21.0),
        );
        painter.rect_filled(pr, 10.5, bg);
        let clip = painter
            .clip_rect()
            .intersect(pr.shrink2(Vec2::new(4.0, 0.0)));
        paint_crisp_galley(
            &painter.with_clip_rect(clip),
            pr.center() - g.size() * 0.5,
            g,
            fg,
        );
        right_x = pr.left() - 8.0;
    }

    paint_row_text_clipped(painter, left_x, right_x, inner.center().y, title, subtitle, pal);
    (response.clicked(), inner)
}

/// 行型 ②：开关 + 原地展开行（50px 独立开关热区仅切换开关；文本区或展开箭头仅切换展开态）。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v3_expand_switch_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    value: &mut bool,
    expanded: bool,
) -> (bool, bool, Rect) {
    let width = ui.available_width().max(120.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::hover());

    let chev_w = 26.0;
    let sep_w = 9.0;
    let sw_w = 50.0;
    let sw_right = inner.right() - chev_w - sep_w;
    let sw_left = (sw_right - sw_w).max(inner.left() + 60.0);
    let sep_x = inner.right() - chev_w - 3.0;

    let left_rect = Rect::from_min_max(inner.min, Pos2::new(sw_left, inner.max.y));
    let sw_rect = Rect::from_min_max(
        Pos2::new(sw_left, inner.min.y),
        Pos2::new(sw_right, inner.max.y),
    );
    let chev_rect = Rect::from_min_max(Pos2::new(sep_x, inner.min.y), inner.max);

    let left_resp = ui
        .interact(
            left_rect,
            ui.make_persistent_id((id, "expand_lbl")),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    left_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{title}，展开或收起设置"),
        )
    });

    let sw_id = ui.make_persistent_id((id, "sw"));
    let sw_raw = ui.interact(sw_rect, sw_id, Sense::click());

    let chev_resp = ui
        .interact(
            chev_rect,
            ui.make_persistent_id((id, "expand_chev")),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    chev_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{title}，展开或收起设置"),
        )
    });

    let expand_hovered = left_resp.hovered() || chev_resp.hovered();
    let expand_down = left_resp.is_pointer_button_down_on() || chev_resp.is_pointer_button_down_on();

    let painter = ui.painter();
    if expand_hovered || expand_down {
        let fill = if expand_down {
            pal.caramel_soft
        } else {
            pal.nav_hover
        };
        painter.rect_filled(inner.shrink2(Vec2::new(0.0, 2.0)), 8.0, fill);
    }
    if left_resp.has_focus() || chev_resp.has_focus() {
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

    painter.line_segment(
        [
            Pos2::new(sep_x, inner.center().y - 12.0),
            Pos2::new(sep_x, inner.center().y + 12.0),
        ],
        Stroke::new(1.0_f32, pal.row_divider),
    );
    paint_chevron_down(
        painter,
        Pos2::new(inner.right() - chev_w * 0.5, inner.center().y),
        if expanded { pal.caramel } else { pal.muted },
        expanded,
    );

    let toggle_expand_clicked = left_resp.clicked() || chev_resp.clicked();
    (toggled, toggle_expand_clicked, inner)
}

/// 行型 ②：行内取值控件 + 原地展开行（窄窗 `< 430px` 自动上下折行，点击标签区、中间留白或箭头展开/收起）。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::settings_view) fn v3_expand_control_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    badge: Option<RowBadge>,
    title: &str,
    subtitle: &str,
    expanded: bool,
    add_control: impl FnOnce(&mut egui::Ui),
) -> (bool, Rect) {
    let width = ui.available_width().max(120.0);

    if width < 430.0 {
        let mut clicked = false;
        let rect = ui
            .push_id(id, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.add_space(4.0);
                    let (head_clicked, _) = v3_expand_header_row(
                        ui,
                        pal,
                        "narrow",
                        badge,
                        title,
                        subtitle,
                        None,
                        expanded,
                    );
                    clicked = head_clicked;
                    ui.horizontal_wrapped(|ui| {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                            add_control,
                        );
                    });
                    ui.add_space(6.0);
                })
                .response
                .rect
            })
            .inner;
        let row_rect =
            Rect::from_min_size(rect.min, Vec2::new(width.max(rect.width()), rect.height()));
        return (clicked, row_rect);
    }

    let mut toggle_expand_clicked = false;
    let row_rect = ui
        .push_id(id, |ui| {
            let (full_rect, _) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::hover());
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let focus_slot = ui.painter().add(egui::Shape::Noop);

            let chev_w = 26.0_f32;
            let sep_x = full_rect.right() - chev_w - 3.0;
            let chev_rect = Rect::from_min_max(Pos2::new(sep_x, full_rect.top()), full_rect.max);
            let chev_resp = ui
                .interact(chev_rect, ui.make_persistent_id("ctl_chev"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            chev_resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    format!("{title}，展开或收起设置"),
                )
            });

            ui.painter().line_segment(
                [
                    Pos2::new(sep_x, full_rect.center().y - 12.0),
                    Pos2::new(sep_x, full_rect.center().y + 12.0),
                ],
                Stroke::new(1.0_f32, pal.row_divider),
            );
            paint_chevron_down(
                ui.painter(),
                Pos2::new(full_rect.right() - chev_w * 0.5, full_rect.center().y),
                if expanded { pal.caramel } else { pal.muted },
                expanded,
            );

            let ctl_right = (sep_x - 6.0).max(full_rect.left() + 80.0);
            let right_max_w = (width - 136.0).max(80.0);
            let ctl_left_bound = (full_rect.right() - right_max_w)
                .min(ctl_right - 40.0)
                .max(full_rect.left() + 48.0);
            let ctl_area = Rect::from_min_max(
                Pos2::new(ctl_left_bound, full_rect.top()),
                Pos2::new(ctl_right, full_rect.bottom()),
            );
            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("ctl_right")
                    .max_rect(ctl_area)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right_ui.spacing_mut().item_spacing.x = 6.0;
            let ctl_rect = right_ui.scope(add_control).response.rect;

            let left_click_rect = Rect::from_min_max(
                full_rect.min,
                Pos2::new(
                    (ctl_rect.left() - 6.0).max(full_rect.left() + 48.0),
                    full_rect.max.y,
                ),
            );
            let left_resp = ui
                .interact(
                    left_click_rect,
                    ui.make_persistent_id("ctl_expand"),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            left_resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    format!("{title}，展开或收起设置"),
                )
            });

            let mut lx = left_click_rect.left() + 8.0;
            if let Some(b) = badge {
                paint_row_badge(
                    ui.painter(),
                    Pos2::new(lx + 14.0, full_rect.center().y),
                    b,
                );
                lx += 38.0;
            }
            paint_row_text_clipped(
                ui.painter(),
                lx,
                (left_click_rect.right() - 8.0).max(lx + 20.0),
                full_rect.center().y,
                title,
                subtitle,
                pal,
            );

            let highlight_rect = full_rect.shrink2(Vec2::new(0.0, 2.0));
            let expand_hovered = left_resp.hovered() || chev_resp.hovered();
            let expand_down =
                left_resp.is_pointer_button_down_on() || chev_resp.is_pointer_button_down_on();
            if expand_hovered || expand_down {
                let fill = if expand_down {
                    pal.caramel_soft
                } else {
                    pal.nav_hover
                };
                ui.painter().set(
                    bg_slot,
                    egui::epaint::RectShape::filled(highlight_rect, 8.0, fill),
                );
            }
            if left_resp.has_focus() || chev_resp.has_focus() {
                ui.painter().set(
                    focus_slot,
                    egui::epaint::RectShape::stroke(
                        highlight_rect,
                        8.0,
                        Stroke::new(2.0_f32, pal.caramel),
                        StrokeKind::Inside,
                    ),
                );
            }

            if left_resp.clicked() || chev_resp.clicked() {
                toggle_expand_clicked = true;
            }
            full_rect
        })
        .inner;
    (toggle_expand_clicked, row_rect)
}

/// 原地展开抽屉体（未展开时占零高度；展开时渲染顶部分割线、左侧 2px 导轨与缩进内容区）。
pub(in crate::ui::settings_view) fn v3_expand_body(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash,
    expanded: bool,
    enabled: bool,
    disabled_hint: Option<&str>,
    add_body: impl FnOnce(&mut egui::Ui),
) {
    if !expanded {
        return;
    }
    ui.push_id(id, |ui| {
        let full_w = ui.available_width().max(80.0);
        let (line, _) = ui.allocate_exact_size(Vec2::new(full_w, 1.0), Sense::hover());
        ui.painter().hline(
            (line.left() + 8.0)..=(line.right() - 8.0).max(line.left() + 8.0),
            line.center().y,
            Stroke::new(1.0_f32, pal.row_divider.gamma_multiply(0.85)),
        );

        let body_w = (full_w - 28.0).max(80.0);
        let frame_resp = egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 18,
                right: 10,
                top: 8,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.set_width(body_w);
                ui.spacing_mut().item_spacing.y = 8.0;
                if !enabled {
                    if let Some(hint) = disabled_hint.filter(|h| !h.is_empty()) {
                        let (amber_fg, _) = amber_tint(pal);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(hint)
                                    .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                                    .color(amber_fg),
                            )
                            .wrap(),
                        );
                    }
                }
                ui.add_enabled_ui(enabled, |ui| {
                    ui.set_width(body_w);
                    add_body(ui);
                });
            });

        let rect = frame_resp.response.rect;
        let rail_top = rect.top() + 8.0;
        let rail_bottom = rect.bottom() - 10.0;
        if rail_bottom > rail_top {
            let rail = Rect::from_min_max(
                Pos2::new(rect.left() + 6.0, rail_top),
                Pos2::new(rect.left() + 8.0, rail_bottom),
            );
            let rail_col = if enabled {
                pal.caramel_soft
            } else {
                pal.row_divider
            };
            ui.painter().rect_filled(rail, 1.0, rail_col);
        }
    });
}

/// 紧凑单行「尚未加入百宝袋」内联提示条（左侧安全截断文案 + 右侧一键加入芯片，820px 零溢出）。
pub(in crate::ui::settings_view) fn v3_inline_not_in_bag_banner(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    label: &str,
) -> bool {
    let (amber_fg, amber_bg) = amber_tint(pal);
    let border = amber_fg.gamma_multiply(if pal.dark { 0.42 } else { 0.30 });
    let w = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());

    let btn_label = "加入百宝袋";
    let btn_galley = ui.painter().layout_no_wrap(
        btn_label.to_owned(),
        sfont_w(TypeRole::Footnote, Weight::Medium),
        amber_fg,
    );
    let btn_w = (btn_galley.size().x + 18.0).min((w * 0.44).max(74.0));
    let btn_h = 24.0_f32;
    let btn_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 6.0 - btn_w, rect.center().y - btn_h * 0.5),
        Vec2::new(btn_w, btn_h),
    );
    let btn_resp = ui
        .interact(
            btn_rect,
            ui.make_persistent_id(("v3_not_in_bag_btn", label)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    btn_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            if label.is_empty() {
                btn_label.to_owned()
            } else {
                format!("{btn_label}（{label}）")
            },
        )
    });

    let primary_text = "尚未加入百宝袋";
    let secondary_text = label
        .trim()
        .strip_prefix(primary_text)
        .map(|s| s.trim_start_matches(['·', ' ', '，', ',']).trim())
        .unwrap_or(label.trim());

    let text_left = rect.left() + 20.0;
    let text_right = (btn_rect.left() - 8.0).max(text_left + 12.0);
    let max_text_w = (text_right - text_left).max(12.0);

    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, amber_bg);
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    painter.circle_filled(Pos2::new(rect.left() + 11.0, rect.center().y), 2.8, amber_fg);

    let primary_galley = layout_ellipsized_line(
        painter,
        primary_text,
        sfont_w(TypeRole::Footnote, Weight::Medium),
        amber_fg,
        max_text_w,
    );
    let primary_w = primary_galley.size().x;
    let text_clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(text_left - 1.0, rect.top() + 2.0),
        Pos2::new(text_right, rect.bottom() - 2.0),
    ));
    let clipped_painter = painter.with_clip_rect(text_clip);
    paint_crisp_galley(
        &clipped_painter,
        Pos2::new(text_left, rect.center().y - primary_galley.size().y * 0.5),
        primary_galley,
        amber_fg,
    );

    let sec_left = text_left + primary_w + 8.0;
    if !secondary_text.is_empty() && sec_left + 18.0 < text_right {
        let sec_galley = layout_ellipsized_line(
            painter,
            secondary_text,
            sfont(TypeRole::Footnote),
            pal.muted,
            (text_right - sec_left).max(12.0),
        );
        paint_crisp_galley(
            &clipped_painter,
            Pos2::new(sec_left, rect.center().y - sec_galley.size().y * 0.5),
            sec_galley,
            pal.muted,
        );
    }

    let btn_bg = if btn_resp.is_pointer_button_down_on() {
        amber_fg.gamma_multiply(0.24)
    } else if btn_resp.hovered() {
        amber_fg.gamma_multiply(0.16)
    } else {
        pal.card_bg
    };
    let btn_stroke = if btn_resp.has_focus() {
        Stroke::new(1.6_f32, pal.caramel)
    } else {
        Stroke::new(1.0_f32, border)
    };
    painter.rect_filled(btn_rect, 6.5, btn_bg);
    painter.rect_stroke(btn_rect, 6.5, btn_stroke, StrokeKind::Inside);
    let btn_clip = painter
        .clip_rect()
        .intersect(btn_rect.shrink2(Vec2::new(3.0, 0.0)));
    paint_crisp_galley(
        &painter.with_clip_rect(btn_clip),
        btn_rect.center() - btn_galley.size() * 0.5,
        btn_galley,
        amber_fg,
    );

    btn_resp.clicked()
}

/// 紧凑可点击状态瓦片（~56px 高、圆角 10px，用于概览与分类页顶部运行状态条，安全截断防溢出）。
#[allow(dead_code)]
pub(in crate::ui::settings_view) fn v3_status_tile(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash,
    badge: RowBadge,
    label: &str,
    value: &str,
    accent: Color32,
) -> egui::Response {
    let width = ui.available_width().max(84.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 56.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.make_persistent_id(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{label}，{value}"),
        )
    });

    let painter = ui.painter();
    let fill = if resp.is_pointer_button_down_on() {
        pal.caramel_soft
    } else if resp.hovered() {
        pal.nav_hover
    } else {
        pal.card_bg
    };
    let stroke = if resp.has_focus() {
        Stroke::new(1.8_f32, pal.caramel)
    } else if resp.hovered() {
        Stroke::new(
            1.0_f32,
            accent.gamma_multiply(if pal.dark { 0.65 } else { 0.50 }),
        )
    } else {
        Stroke::new(1.0_f32, pal.border)
    };
    painter.rect_filled(rect, 10.0, fill);
    painter.rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);

    paint_row_badge(painter, Pos2::new(rect.left() + 24.0, rect.center().y), badge);

    let text_left = rect.left() + 46.0;
    let text_right = (rect.right() - 10.0).max(text_left + 12.0);
    let max_text_w = (text_right - text_left).max(12.0);

    let g_label = layout_ellipsized_line(
        painter,
        label,
        sfont(TypeRole::Footnote),
        pal.muted,
        max_text_w,
    );
    let g_value = layout_ellipsized_line(
        painter,
        value,
        sfont(TypeRole::Headline),
        accent,
        max_text_w,
    );

    let clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(text_left - 1.0, rect.top() + 4.0),
        Pos2::new(text_right, rect.bottom() - 4.0),
    ));
    let p = painter.with_clip_rect(clip);
    let total_h = g_label.size().y + 2.0 + g_value.size().y;
    let top_y = rect.center().y - total_h * 0.5;
    let val_y = top_y + g_label.size().y + 2.0;
    paint_crisp_galley(&p, Pos2::new(text_left, top_y), g_label, pal.muted);
    paint_crisp_galley(&p, Pos2::new(text_left, val_y), g_value, accent);

    resp
}
