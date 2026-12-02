//! 设置页 v1 基础卡片、表单输入、猫爪色块与每小时饮水柱状图组件。

use super::super::SettingsSyncFlags;
use crate::config::{PawColor, Settings};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    paint_crisp_galley, paint_fabric_paw_cushion, paint_selection_check_badge, sfont, sfont_w,
    status_pill_clamped, themed_chip_button, PawCushionStyle, SettingsPalette, TypeRole, Weight,
};
use chrono::NaiveDate;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

pub(in crate::ui::settings_view) fn reset_stage_to_corner(settings: &mut Settings, flags: &mut SettingsSyncFlags) {
    settings.full_pos = None;
    settings.compact_pos = None;
    settings.edge_dock = None;
    settings.edge_dock_anchor_px = None;
    flags.extra_commands.push(StageCommand::SetEdgeDock(None));
    flags.settings_changed = true;
    flags.reset_position = true;
}

pub(in crate::ui::settings_view) fn card_divider(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, pal.row_divider),
        );
    }
}

pub(in crate::ui::settings_view) fn fixed_field_label(ui: &mut egui::Ui, text: &str, width: f32, pal: &SettingsPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 27.0), Sense::hover());
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), sfont_w(TypeRole::Callout, Weight::Medium), pal.text);
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.left(), rect.center().y - g.size().y * 0.5),
        g,
        pal.text,
    );
}

pub(in crate::ui) fn settings_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    title: &str,
    badge: Option<(&str, Color32, Color32)>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    settings_card_with_action(ui, pal, title, badge, None, add_contents);
}

pub(in crate::ui) fn settings_card_with_action(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    title: &str,
    badge: Option<(&str, Color32, Color32)>,
    action: Option<(&str, &mut bool)>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    // 严格锁定卡片与标题栏宽度，防止任何长徽章撑宽 ScrollArea 并把右侧开关/列/按钮挤出屏幕
    let card_w = ui.available_width().max(120.0);
    let action_reserve = action
        .as_ref()
        .map(|(lbl, _)| {
            let g = ui.painter().layout_no_wrap(
                (*lbl).to_owned(),
                sfont(TypeRole::Callout),
                pal.text,
            );
            g.size().x + 28.0
        })
        .unwrap_or(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(card_w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(card_w);
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.spacing_mut().interact_size.y = 20.0;
            let title_resp = ui.label(
                egui::RichText::new(title)
                    .font(sfont(TypeRole::Title2))
                    .color(pal.text),
            );
            if let Some((text, fg, bg)) = badge {
                let max_badge_w =
                    (card_w - title_resp.rect.width() - action_reserve - 20.0).max(52.0);
                status_pill_clamped(ui, text, fg, bg, max_badge_w);
            }
            if let Some((label, clicked)) = action {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if themed_chip_button(ui, label, false, pal).clicked() {
                        *clicked = true;
                    }
                });
            }
        },
    );
    ui.add_space(3.0);
    egui::Frame::NONE
        .fill(pal.card_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(0.85_f32, pal.border))
        .inner_margin(egui::Margin::symmetric(16, 11))
        .show(ui, |ui| {
            ui.set_width((card_w - 32.0).max(88.0));
            ui.spacing_mut().item_spacing.y = 8.0;
            add_contents(ui);
        });
}

pub(in crate::ui::settings_view) fn danger_chip_button(
    ui: &mut egui::Ui,
    label: &str,
    pal: &SettingsPalette,
) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sfont_w(TypeRole::Callout, Weight::Medium), pal.coral);
    let size = Vec2::new((galley.size().x + 16.0).max(46.0), 27.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let bg = if resp.hovered() {
        pal.coral.gamma_multiply(0.24)
    } else {
        pal.coral_soft
    };
    ui.painter().rect_filled(rect, 7.5, bg);
    ui.painter().rect_stroke(
        rect,
        7.5,
        Stroke::new(1.1_f32, pal.coral),
        StrokeKind::Inside,
    );
    paint_crisp_galley(ui.painter(), rect.center() - galley.size() * 0.5, galley, pal.coral);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(in crate::ui::settings_view) fn responsive_two_cols(
    ui: &mut egui::Ui,
    min_two_col_width: f32,
    mut render: impl FnMut(&mut egui::Ui, bool),
) {
    if ui.available_width() >= min_two_col_width {
        ui.columns(2, |cols| {
            render(&mut cols[0], true);
            render(&mut cols[1], false);
        });
    } else {
        render(ui, true);
        ui.add_space(4.0);
        render(ui, false);
    }
}

pub(in crate::ui::settings_view) fn date_field_with_validation(
    ui: &mut egui::Ui,
    label: &str,
    label_w: f32,
    value: &mut String,
    quick_fill: Option<(&str, &str)>,
    pal: &SettingsPalette,
) -> bool {
    let mut changed = false;
    let trimmed = value.trim();
    let invalid = !trimmed.is_empty() && NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").is_err();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            fixed_field_label(ui, label, label_w, pal);
            let reserve = if quick_fill.is_some() { 68.0 } else { 0.0 };
            let field_w = (ui.available_width() - reserve).clamp(92.0, 128.0);
            let resp = ui.add_sized(
                [field_w, 25.0],
                egui::TextEdit::singleline(value)
                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                    .hint_text("YYYY-MM-DD"),
            );
            if invalid {
                ui.painter().rect_stroke(
                    resp.rect,
                    5.0,
                    Stroke::new(1.2_f32, pal.coral),
                    StrokeKind::Inside,
                );
            }
            if resp.changed() {
                changed = true;
            }
            if let Some((btn_lbl, fill_val)) = quick_fill {
                if themed_chip_button(ui, btn_lbl, false, pal).clicked() {
                    *value = fill_val.to_owned();
                    changed = true;
                }
            }
        });
        if invalid {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("格式应为 YYYY-MM-DD（如 2026-11-25）")
                        .font(sfont(TypeRole::Footnote))
                        .color(pal.coral),
                )
                .wrap(),
            );
        }
    });
    changed
}

pub(in crate::ui::settings_view) fn paint_paw_swatch_tile(
    ui: &mut egui::Ui,
    label: &str,
    color: PawColor,
    highlighted: bool,
    checked: bool,
    pal: &SettingsPalette,
) -> bool {
    let style = PawCushionStyle::from_paw_color(color);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(78.0, 58.0), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, checked, label)
    });
    let bg = if highlighted {
        pal.selected_pill
    } else if resp.hovered() {
        pal.control_hover
    } else {
        pal.subtle_bg
    };
    if highlighted {
        ui.painter().rect_filled(
            rect.translate(Vec2::new(0.0, 1.2)),
            10.0,
            pal.selected_pill_shadow,
        );
    }
    ui.painter().rect_filled(rect, 10.0, bg);
    let bd = if highlighted || resp.has_focus() {
        Stroke::new(1.4_f32, pal.caramel)
    } else if resp.hovered() {
        Stroke::new(0.95_f32, pal.input_border)
    } else {
        Stroke::new(0.8_f32, pal.divider)
    };
    ui.painter().rect_stroke(rect, 10.0, bd, StrokeKind::Inside);
    paint_fabric_paw_cushion(
        ui.painter(),
        Pos2::new(rect.center().x, rect.top() + 20.0),
        29.0,
        &style,
        if resp.hovered() { 0.7 } else { 0.0 },
        checked,
        1.0,
    );
    if checked {
        paint_selection_check_badge(
            ui.painter(),
            Pos2::new(rect.right() - 9.5, rect.top() + 9.5),
            6.6,
            pal.caramel,
        );
    }
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        sfont_w(TypeRole::Caption, if highlighted { Weight::Medium } else { Weight::Regular }),
        if highlighted { pal.caramel } else { pal.text },
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rect.center().x - g.size().x * 0.5, rect.bottom() - 16.5),
        g,
        if highlighted { pal.caramel } else { pal.text },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn setting_labels(ui: &mut egui::Ui, title: &str, detail: &str, pal: &SettingsPalette) {
    ui.spacing_mut().item_spacing.y = 2.5;
    ui.add(
        egui::Label::new(
            egui::RichText::new(title)
                .font(sfont(TypeRole::Body))
                .color(pal.text),
        )
        .wrap(),
    );
    if !detail.is_empty() {
        ui.add(
            egui::Label::new(
                egui::RichText::new(detail)
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
            )
            .wrap(),
        );
    }
}

pub(in crate::ui::settings_view) fn setting_switch_row(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    description: &str,
    value: &mut bool,
    pal: &SettingsPalette,
) -> bool {
    let width = ui.available_width();
    let id = ui.make_persistent_id(id_salt);
    let row = ui.allocate_ui_with_layout(
        Vec2::new(width, 34.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.vertical(|ui| {
                ui.set_width((width - 58.0).max(1.0));
                ui.add_space(3.0);
                setting_labels(ui, title, description, pal);
                ui.add_space(3.0);
            });
        },
    ).response.rect;
    let row = Rect::from_min_size(row.min, Vec2::new(width, row.height()));
    let response = ui.interact(row, id, Sense::click());
    if response.has_focus() {
        ui.painter().rect_stroke(row.expand(2.0), 7.0, Stroke::new(1.5_f32, pal.caramel), StrokeKind::Inside);
    }
    let center = Pos2::new(row.right() - 24.0, row.center().y);
    crate::ui::theme::switch_response(ui, response, center, id, title, value, pal.caramel, pal)
}

pub(in crate::ui::settings_view) fn setting_control_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    pal: &SettingsPalette,
    add_controls: impl FnOnce(&mut egui::Ui),
) {
    let width = ui.available_width();
    if width < 414.0 {
        ui.vertical(|ui| {
            setting_labels(ui, title, subtitle, pal);
            ui.add_space(3.0);
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
                add_controls,
            );
        });
        return;
    }

    let label_width = (width * 0.42).clamp(142.0, 290.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(label_width);
            setting_labels(ui, title, subtitle, pal);
        });
        ui.with_layout(
            egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
            add_controls,
        );
    });
}

pub(in crate::ui::settings_view) fn paint_hourly_water_bars(
    ui: &mut egui::Ui,
    hours: &[u32; 24],
    cup_ml: u32,
    pal: &SettingsPalette,
) {
    let desired = Vec2::new(ui.available_width(), 72.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, pal.subtle_bg);
    painter.rect_stroke(
        rect,
        10.0,
        Stroke::new(0.85_f32, pal.row_divider),
        StrokeKind::Inside,
    );

    let max_v = hours.iter().copied().max().unwrap_or(1).max(2) as f32;
    let pad_x = 12.0;
    let usable_w = (rect.width() - pad_x * 2.0).max(120.0);
    let col_w = usable_w / 24.0;
    let hover_pos = resp.hover_pos();
    let mut hovered_hour: Option<(usize, u32)> = None;

    for (h, &cnt) in hours.iter().enumerate() {
        let col_left = rect.min.x + pad_x + h as f32 * col_w;
        let col_rect = Rect::from_min_max(
            Pos2::new(col_left, rect.top() + 4.0),
            Pos2::new(col_left + col_w, rect.bottom() - 4.0),
        );
        let is_hov = hover_pos.is_some_and(|p| col_rect.contains(p));
        if is_hov {
            hovered_hour = Some((h, cnt));
            painter.rect_filled(col_rect, 5.0, pal.sapphire_soft);
        }

        let bw = (col_w - 4.0).clamp(3.0, 16.0);
        let bh = if cnt == 0 {
            3.0
        } else {
            ((cnt as f32 / max_v) * 35.0).max(7.0)
        };
        let bar_r = Rect::from_min_size(
            Pos2::new(col_rect.center().x - bw * 0.5, rect.max.y - 22.0 - bh),
            Vec2::new(bw, bh),
        );
        painter.rect_filled(
            bar_r,
            3.0,
            if cnt > 0 {
                pal.sapphire
            } else {
                pal.sapphire.gamma_multiply(0.22)
            },
        );
        if h % 4 == 0 || h == 23 {
            let g = painter.layout_no_wrap(
                format!("{h:02}:00"),
                sfont(TypeRole::Axis),
                pal.muted,
            );
            paint_crisp_galley(
                painter,
                Pos2::new(bar_r.center().x - g.size().x * 0.5, rect.max.y - 18.0),
                g,
                pal.muted,
            );
        }
    }

    if let Some((h, cnt)) = hovered_hour {
        let g = painter.layout_no_wrap(
            format!("{h:02}:00 · {cnt} 杯 ({}ml)", cnt * cup_ml),
            sfont(TypeRole::Caption),
            pal.sapphire,
        );
        paint_crisp_galley(
            painter,
            Pos2::new(
                (rect.max.x - 10.0 - g.size().x).max(rect.min.x + 8.0),
                rect.min.y + 4.5,
            ),
            g,
            pal.sapphire,
        );
    }
}
