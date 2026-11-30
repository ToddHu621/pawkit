//! Shared layout and painting primitives for settings cards.

use super::navigation::SettingGroup;
use super::SettingsSyncFlags;
use crate::assist::ai_quota::{AiDisplayMode, AiProvider, AiQuotaStateSnapshot};
use crate::assist::stock_watch::{
    DataFreshness, QuoteStatus, StockColorScheme, StockStateSnapshot, TradingSession,
    DEFAULT_INDICES,
};
use crate::assist::bluetooth::BtDeviceKind;
use crate::assist::BtDevice;
use crate::care::WeatherPairSnapshot;
use crate::config::{
    CapsuleWidget, DesktopSkinPreset, PawAnchorMode, PawColor, PawMusicBarMode, PawTab,
    PawTopShape, Settings,
};
use crate::pet::jb6_book::{CroppedProp, FRAME_SIZE};
use crate::ui::island_paint;
use crate::ui::office::desk::DeskColorPreview;
use crate::ui::paw_panel::{
    ai_quota_tab::{paint_pixel_snapped_logo_tinted, quota_semantic_color},
    paint_tab_vector_icon, pick_capsule_wireless_devices, wireless_tab,
};
use crate::ui::settings_studio::paint_preview_notch_shell;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    compact_clock_font, ensure_contrast_over, linear_premul, linear_scale_alpha, mix_rgb,
    paint_crisp_galley, paint_fabric_paw_cushion, paint_nav_icon, paint_paw_icon,
    paint_selection_check_badge, paint_top_island_shell, resolve_effective_desktop_skin,
    settings_primary_button, sfont, sfont_w, status_pill_clamped, switch_response,
    system_prefers_dark, tfont, tfont_w, themed_chip_button, DesktopSkinPalette, PawCushionStyle,
    SettingsPalette, Surface, TypeRole, Weight,
};
use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use pawkit_core::PawThemePack;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::path::Path;
use std::sync::OnceLock;

pub(super) fn reset_stage_to_corner(settings: &mut Settings, flags: &mut SettingsSyncFlags) {
    settings.full_pos = None;
    settings.compact_pos = None;
    settings.edge_dock = None;
    settings.edge_dock_anchor_px = None;
    flags.extra_commands.push(StageCommand::SetEdgeDock(None));
    flags.settings_changed = true;
    flags.reset_position = true;
}

pub(super) fn card_divider(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.center().y;
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, pal.row_divider),
        );
    }
}

pub(super) fn fixed_field_label(ui: &mut egui::Ui, text: &str, width: f32, pal: &SettingsPalette) {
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

pub(super) fn danger_chip_button(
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

pub(super) fn responsive_two_cols(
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

pub(super) fn date_field_with_validation(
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

pub(super) fn paint_paw_swatch_tile(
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

pub(super) fn setting_switch_row(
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

pub(super) fn setting_control_row(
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

pub(super) fn paint_hourly_water_bars(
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

// ==================== 设置 v2 行组件、主题色卡与胶囊快切芯片 ====================

#[derive(Clone, Copy, Debug)]
pub(super) enum RowIcon {
    Home,
    Nav(usize),
    Tab(PawTab),
    Moon,
    Briefcase,
    Message,
    Bell,
    Chart,
    Alert,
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
pub(super) struct RowBadge {
    pub icon: RowIcon,
    pub fg: Color32,
    pub bg: Color32,
}

pub(super) fn purple_tint(pal: &SettingsPalette) -> (Color32, Color32) {
    if pal.dark {
        (Color32::from_rgb(196, 168, 252), Color32::from_rgb(48, 39, 68))
    } else {
        (Color32::from_rgb(124, 75, 176), Color32::from_rgb(243, 234, 251))
    }
}

pub(super) fn amber_tint(pal: &SettingsPalette) -> (Color32, Color32) {
    if pal.dark {
        (Color32::from_rgb(251, 191, 36), Color32::from_rgb(64, 48, 24))
    } else {
        (Color32::from_rgb(180, 83, 9), Color32::from_rgb(254, 243, 226))
    }
}

pub(super) fn paint_row_icon(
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
        RowIcon::Alert => {
            painter.circle_stroke(center, 5.6 * s, st);
            painter.line_segment([pt(0.0, -2.8), pt(0.0, 0.8)], Stroke::new((sw * 1.15).max(1.4), color));
            painter.circle_filled(pt(0.0, 3.0), 1.05 * s, color);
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

fn paint_chevron_right(painter: &egui::Painter, center: Pos2, color: Color32) {
    painter.add(egui::Shape::line(
        vec![
            center + Vec2::new(-2.2, -4.0),
            center + Vec2::new(2.0, 0.0),
            center + Vec2::new(-2.2, 4.0),
        ],
        Stroke::new(1.4_f32, color),
    ));
}

fn paint_row_badge(painter: &egui::Painter, center: Pos2, badge: RowBadge) {
    let r = Rect::from_center_size(center, Vec2::splat(28.0));
    painter.rect_filled(r, 8.0, badge.bg);
    paint_row_icon(painter, badge.icon, center, 15.0, badge.fg);
}

fn paint_row_text_clipped(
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

pub(super) fn v2_section_header(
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

pub(super) fn v2_card_frame(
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

pub(super) fn v2_row_divider(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        Stroke::new(1.0_f32, pal.row_divider),
    );
}

/// 行型 A：纯导航行（可选左侧色标 + 标题 + 实时副标题 + 可选状态徽章 + `›`）。
pub(super) fn v2_nav_row(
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
#[allow(dead_code)]
pub(super) fn v2_switch_nav_row(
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
pub(super) fn v2_control_nav_row(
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

/// 行型 D：异常提示条（仅异常时出现，点击「去修复」直达对应详情）。
pub(super) fn v2_alert_banner(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    title: &str,
    detail: &str,
    action_label: &str,
    is_error: bool,
) -> bool {
    let (fg, bg) = if is_error {
        (pal.coral, pal.coral_soft)
    } else {
        amber_tint(pal)
    };
    let border = fg.gamma_multiply(if pal.dark { 0.45 } else { 0.35 });
    let mut clicked = false;
    let w = ui.available_width().max(120.0);
    egui::Frame::NONE
        .fill(bg)
        .corner_radius(12)
        .stroke(Stroke::new(1.0_f32, border))
        .inner_margin(egui::Margin::symmetric(13, 10))
        .show(ui, |ui| {
            ui.set_width((w - 26.0).max(80.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (icon_r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                ui.painter().rect_filled(icon_r, 8.0, pal.card_bg);
                paint_row_icon(ui.painter(), RowIcon::Alert, icon_r.center(), 15.0, fg);

                let btn_reserve = 78.0;
                let text_w = (ui.available_width() - btn_reserve).max(90.0);
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(title)
                                .font(sfont(TypeRole::Headline))
                                .color(pal.text),
                        )
                        .wrap(),
                    );
                    if !detail.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(detail)
                                    .font(sfont(TypeRole::Footnote))
                                    .color(fg),
                            )
                            .wrap(),
                        );
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if settings_primary_button(ui, action_label, None, pal).clicked() {
                        clicked = true;
                    }
                });
            });
        });
    clicked
}

fn paint_swatch_gradient_2x2(
    clip: &egui::Painter,
    rect: Rect,
    tl: Color32,
    tr: Color32,
    bl: Color32,
    br: Color32,
) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), tl);
    mesh.colored_vertex(rect.right_top(), tr);
    mesh.colored_vertex(rect.left_bottom(), bl);
    mesh.colored_vertex(rect.right_bottom(), br);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    clip.add(egui::Shape::mesh(mesh));
}

fn paint_swatch_gradient_3x3(
    clip: &egui::Painter,
    rect: Rect,
    colors: &[[Color32; 3]; 3],
) {
    let mut mesh = egui::Mesh::default();
    let xs = [rect.left(), rect.center().x, rect.right()];
    let ys = [rect.top(), rect.center().y, rect.bottom()];
    for row in 0..3 {
        for col in 0..3 {
            mesh.colored_vertex(Pos2::new(xs[col], ys[row]), colors[row][col]);
        }
    }
    for row in 0..2u32 {
        for col in 0..2u32 {
            let tl = row * 3 + col;
            let tr = tl + 1;
            let bl = tl + 3;
            let br = bl + 1;
            mesh.add_triangle(tl, tr, bl);
            mesh.add_triangle(tr, br, bl);
        }
    }
    clip.add(egui::Shape::mesh(mesh));
}

struct ThemeSwatchStyle {
    center_bg: Color32,
    preferred_ink: Color32,
    border: Color32,
    text_pill: Option<Color32>,
}

fn paint_theme_swatch_visual(
    painter: &egui::Painter,
    rect: Rect,
    preset: DesktopSkinPreset,
    pal: &SettingsPalette,
) -> ThemeSwatchStyle {
    let rad = 10.0_f32;
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let style = match preset {
        DesktopSkinPreset::ClassicBlack => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0x1C, 0x1F, 0x26),
                Color32::from_rgb(0x18, 0x1B, 0x22),
                Color32::from_rgb(0x15, 0x17, 0x1C),
                Color32::from_rgb(0x12, 0x14, 0x18),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x17, 0x19, 0x1F),
                preferred_ink: Color32::from_rgb(248, 250, 252),
                border: Color32::from_rgb(56, 61, 72),
                text_pill: None,
            }
        }
        DesktopSkinPreset::WarmPorcelain => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xFB, 0xF3, 0xE6),
                Color32::from_rgb(0xF9, 0xEF, 0xDF),
                Color32::from_rgb(0xF4, 0xE7, 0xD4),
                Color32::from_rgb(0xF2, 0xE4, 0xCE),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xF7, 0xEB, 0xDA),
                preferred_ink: Color32::from_rgb(64, 50, 38),
                border: Color32::from_rgb(224, 206, 182),
                text_pill: None,
            }
        }
        DesktopSkinPreset::MistMica => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xF4, 0xF7, 0xFB),
                Color32::from_rgb(0xEE, 0xF3, 0xF9),
                Color32::from_rgb(0xE8, 0xEE, 0xF6),
                Color32::from_rgb(0xE4, 0xEB, 0xF4),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xEC, 0xF1, 0xF8),
                preferred_ink: Color32::from_rgb(42, 54, 70),
                border: Color32::from_rgb(202, 214, 228),
                text_pill: None,
            }
        }
        DesktopSkinPreset::MochaNight => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0x26, 0x35, 0x3D),
                Color32::from_rgb(0x22, 0x30, 0x38),
                Color32::from_rgb(0x1E, 0x2B, 0x32),
                Color32::from_rgb(0x1B, 0x27, 0x2E),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x20, 0x2E, 0x35),
                preferred_ink: Color32::from_rgb(240, 246, 249),
                border: Color32::from_rgb(64, 84, 95),
                text_pill: None,
            }
        }
        DesktopSkinPreset::FluidCloud => {
            let aurora = [
                [
                    Color32::from_rgb(0x1E, 0x2B, 0x58),
                    Color32::from_rgb(0x36, 0x40, 0x84),
                    Color32::from_rgb(0x29, 0x6B, 0x8C),
                ],
                [
                    Color32::from_rgb(0x2A, 0x36, 0x70),
                    Color32::from_rgb(0x3B, 0x43, 0x88),
                    Color32::from_rgb(0x32, 0x60, 0x8E),
                ],
                [
                    Color32::from_rgb(0x20, 0x44, 0x78),
                    Color32::from_rgb(0x44, 0x3E, 0x84),
                    Color32::from_rgb(0x22, 0x4E, 0x74),
                ],
            ];
            paint_swatch_gradient_3x3(&clip, rect, &aurora);
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x3B, 0x43, 0x88),
                preferred_ink: Color32::from_rgb(250, 252, 255),
                border: Color32::from_rgb(88, 100, 164),
                text_pill: None,
            }
        }
        DesktopSkinPreset::SakuraMist => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xFC, 0xEB, 0xF0),
                Color32::from_rgb(0xFA, 0xE5, 0xEC),
                Color32::from_rgb(0xF6, 0xDD, 0xE6),
                Color32::from_rgb(0xF4, 0xD8, 0xE2),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xF8, 0xE2, 0xE9),
                preferred_ink: Color32::from_rgb(92, 42, 62),
                border: Color32::from_rgb(232, 198, 210),
                text_pill: None,
            }
        }
        DesktopSkinPreset::LiquidGlass => {
            paint_swatch_gradient_2x2(
                &clip,
                rect,
                Color32::from_rgb(0xEF, 0xF6, 0xFC),
                Color32::from_rgb(0xE8, 0xF3, 0xFB),
                Color32::from_rgb(0xE2, 0xEF, 0xF9),
                Color32::from_rgb(0xDD, 0xEC, 0xF8),
            );
            // 顶部细微玻璃高光线，表达液态玻璃通透质感
            clip.line_segment(
                [
                    Pos2::new(rect.left() + rad * 0.85, rect.top() + 1.5),
                    Pos2::new(rect.right() - rad * 0.85, rect.top() + 1.5),
                ],
                Stroke::new(1.0_f32, Color32::from_rgb(252, 254, 255)),
            );
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0xE6, 0xF1, 0xFA),
                preferred_ink: Color32::from_rgb(30, 52, 74),
                border: Color32::from_rgb(186, 210, 232),
                text_pill: None,
            }
        }
        DesktopSkinPreset::FollowDaylight => {
            let daylight = [
                [
                    Color32::from_rgb(0xF6, 0xDF, 0xC2),
                    Color32::from_rgb(0xA4, 0xA6, 0xB8),
                    Color32::from_rgb(0x36, 0x48, 0x66),
                ],
                [
                    Color32::from_rgb(0xD6, 0xBE, 0xAE),
                    Color32::from_rgb(0x7B, 0x8B, 0xA8),
                    Color32::from_rgb(0x26, 0x34, 0x4B),
                ],
                [
                    Color32::from_rgb(0x98, 0x98, 0xAC),
                    Color32::from_rgb(0x52, 0x62, 0x80),
                    Color32::from_rgb(0x1E, 0x2A, 0x40),
                ],
            ];
            paint_swatch_gradient_3x3(&clip, rect, &daylight);
            ThemeSwatchStyle {
                center_bg: Color32::from_rgb(0x26, 0x34, 0x4B),
                preferred_ink: Color32::from_rgb(250, 252, 255),
                border: Color32::from_rgb(138, 148, 168),
                text_pill: Some(linear_premul(Color32::from_rgb(18, 26, 40), 0.70)),
            }
        }
    };
    paint_rounded_corner_mask(painter, rect, rad, pal.card_bg);
    painter.rect_stroke(rect, rad, Stroke::new(1.0_f32, style.border), StrokeKind::Inside);
    style
}

/// 胶囊 8 项快捷开关标签（概览与「百宝袋与胶囊」一级页共用）。
/// 点击前置条件缺失项返回对应需前往配置的 `SettingGroup`。
#[allow(dead_code)]
pub(super) fn render_capsule_quick_chips(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) -> Option<SettingGroup> {
    let mut jump: Option<SettingGroup> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for widget in CapsuleWidget::DEFAULT_ORDER {
            enum ChipState {
                Toggleable(bool),
                NeedsSetup(&'static str, SettingGroup),
                AutoOnly(&'static str),
            }
            let (name, state) = match widget {
                CapsuleWidget::Clock => ("时间", ChipState::Toggleable(settings.capsule_show_clock)),
                CapsuleWidget::Battery => {
                    ("本机电量", ChipState::Toggleable(settings.capsule_show_battery))
                }
                CapsuleWidget::Weather => {
                    if !settings.weather_enabled {
                        ("天气", ChipState::NeedsSetup("先开启天气", SettingGroup::Weather))
                    } else {
                        ("天气", ChipState::Toggleable(settings.capsule_show_weather))
                    }
                }
                CapsuleWidget::AiQuota => {
                    if !settings.ai_quota.enabled || settings.ai_quota.enabled_accounts().is_empty()
                    {
                        ("AI 额度", ChipState::NeedsSetup("先连账号", SettingGroup::Ai))
                    } else {
                        ("AI 额度", ChipState::Toggleable(settings.capsule_show_ai_quota))
                    }
                }
                CapsuleWidget::Wireless => {
                    ("无线电量", ChipState::Toggleable(settings.capsule_show_wireless))
                }
                CapsuleWidget::Music => (
                    "音乐",
                    ChipState::Toggleable(settings.paw_music_bar_mode != PawMusicBarMode::Hidden),
                ),
                CapsuleWidget::Stock => {
                    if !settings.stock_watch.enabled || settings.stock_watch.pinned.is_none() {
                        ("股市", ChipState::NeedsSetup("先选标的", SettingGroup::StockWatch))
                    } else {
                        ("股市", ChipState::Toggleable(settings.capsule_show_stock))
                    }
                }
                CapsuleWidget::Focus => ("专注", ChipState::AutoOnly("计时时自动")),
            };

            match state {
                ChipState::Toggleable(on) => {
                    let lbl = if on {
                        format!("✓ {name}")
                    } else {
                        name.to_owned()
                    };
                    if themed_chip_button(ui, &lbl, on, pal).clicked() {
                        match widget {
                            CapsuleWidget::Clock => settings.capsule_show_clock = !on,
                            CapsuleWidget::Battery => settings.capsule_show_battery = !on,
                            CapsuleWidget::Weather => settings.capsule_show_weather = !on,
                            CapsuleWidget::AiQuota => settings.capsule_show_ai_quota = !on,
                            CapsuleWidget::Wireless => settings.capsule_show_wireless = !on,
                            CapsuleWidget::Music => {
                                settings.paw_music_bar_mode = if on {
                                    PawMusicBarMode::Hidden
                                } else {
                                    PawMusicBarMode::LyricOrTitle
                                };
                            }
                            CapsuleWidget::Stock => settings.capsule_show_stock = !on,
                            CapsuleWidget::Focus => {}
                        }
                        flags.settings_changed = true;
                    }
                }
                ChipState::NeedsSetup(hint, target) => {
                    let lbl = format!("{name} · {hint}");
                    let g = ui.painter().layout_no_wrap(
                        lbl.clone(),
                        sfont(TypeRole::Footnote),
                        pal.muted,
                    );
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(g.size().x + 18.0, 26.0), Sense::click());
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &lbl)
                    });
                    ui.painter().rect_filled(
                        r,
                        13.0,
                        if resp.hovered() { pal.nav_hover } else { pal.subtle_bg },
                    );
                    ui.painter().rect_stroke(
                        r,
                        13.0,
                        Stroke::new(1.0_f32, pal.divider),
                        StrokeKind::Inside,
                    );
                    paint_crisp_galley(ui.painter(), r.center() - g.size() * 0.5, g, pal.muted);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        jump = Some(target);
                    }
                }
                ChipState::AutoOnly(hint) => {
                    let lbl = format!("{name} · {hint}");
                    let g = ui.painter().layout_no_wrap(
                        lbl,
                        sfont(TypeRole::Footnote),
                        pal.muted.gamma_multiply(0.85),
                    );
                    let (r, _) =
                        ui.allocate_exact_size(Vec2::new(g.size().x + 18.0, 26.0), Sense::hover());
                    ui.painter().rect_filled(r, 13.0, pal.subtle_bg);
                    ui.painter().rect_stroke(
                        r,
                        13.0,
                        Stroke::new(0.85_f32, pal.row_divider),
                        StrokeKind::Inside,
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        r.center() - g.size() * 0.5,
                        g,
                        pal.muted.gamma_multiply(0.85),
                    );
                }
            }
        }
    });
    jump
}

// ==================== 设置 v3 原地展开行与状态卡片组件 ====================

pub(super) fn layout_ellipsized_line(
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

pub(super) fn paint_chevron_down(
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

pub(super) fn v3_apply_locate_effect(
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
pub(super) fn v3_plain_switch_row(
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
pub(super) fn v3_plain_control_row(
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
pub(super) fn v3_expand_header_row(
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
pub(super) fn v3_expand_switch_row(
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
pub(super) fn v3_expand_control_row(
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
pub(super) fn v3_expand_body(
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
pub(super) fn v3_inline_not_in_bag_banner(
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
pub(super) fn v3_status_tile(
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

// ==================== 概览新视觉组件（Warm Porcelain + Pine Green + 实时桌面预览） ====================

/// 四角平滑圆角遮罩：用外部底色覆盖矩形四角外沿，使内部矢量山脉/网格/贴边桌宠与圆角边框无缝贴合。
fn paint_rounded_corner_mask(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    outer_bg: Color32,
) {
    let r = radius
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5)
        .max(0.0);
    if r <= 0.5 {
        return;
    }
    const SEGS: usize = 8;
    let mut mesh = egui::Mesh::default();
    let pad = 0.75_f32;
    let corners = [
        // NW
        (
            Pos2::new(rect.left() - pad, rect.top() - pad),
            Pos2::new(rect.left() + r, rect.top() + r),
            std::f32::consts::PI,
            std::f32::consts::PI + std::f32::consts::FRAC_PI_2,
        ),
        // NE
        (
            Pos2::new(rect.right() + pad, rect.top() - pad),
            Pos2::new(rect.right() - r, rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        // SE
        (
            Pos2::new(rect.right() + pad, rect.bottom() + pad),
            Pos2::new(rect.right() - r, rect.bottom() - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        // SW
        (
            Pos2::new(rect.left() - pad, rect.bottom() + pad),
            Pos2::new(rect.left() + r, rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
    ];
    for (corner, arc_center, a0, a1) in corners {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, outer_bg);
        for i in 0..=SEGS {
            let a = a0 + (a1 - a0) * (i as f32 / SEGS as f32);
            mesh.colored_vertex(arc_center + Vec2::new(a.cos(), a.sin()) * r, outer_bg);
        }
        for i in 0..SEGS as u32 {
            mesh.add_triangle(base, base + 1 + i, base + 2 + i);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 概览分区标题（深墨粗体左标题 + 可选右侧松绿跳转链接）。
pub(super) fn overview_section_header(
    ui: &mut egui::Ui,
    title: &str,
    link_label: Option<&str>,
    pal: &SettingsPalette,
) -> bool {
    let mut clicked = false;
    let w = ui.available_width().max(80.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_max_width(w);
            ui.label(
                egui::RichText::new(title)
                    .font(sfont_w(TypeRole::Title2, Weight::Bold))
                    .color(pal.text),
            );
            if let Some(link) = link_label {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let g = ui.painter().layout_no_wrap(
                        link.to_owned(),
                        sfont_w(TypeRole::Callout, Weight::Medium),
                        pal.caramel,
                    );
                    let (r, resp) = ui.allocate_exact_size(
                        Vec2::new(g.size().x + 8.0, 22.0),
                        Sense::click(),
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, link)
                    });
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 6.0, pal.caramel_soft);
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
    ui.add_space(5.0);
    clicked
}

pub(super) struct OverviewKpiItem<'a> {
    pub id: &'static str,
    pub icon: RowIcon,
    pub label: &'a str,
    pub value: &'a str,
    pub accent: Color32,
}

/// 概览顶部统一 4 列状态条卡（单张暖瓷圆角卡片，内部由细竖线均分为 4 个可点击状态格，窄屏自动切为 2×2）。
pub(super) fn overview_kpi_strip_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    items: &[OverviewKpiItem<'_>; 4],
) -> Option<usize> {
    let mut clicked_idx = None;
    let avail_w = ui.available_width().max(120.0);
    let four_col = avail_w >= 540.0;
    let total_h = if four_col { 58.0 } else { 112.0 };

    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, total_h), Sense::hover());
    {
        let painter = ui.painter();
        painter.rect_filled(card_rect, 12.0, pal.card_bg);
        painter.rect_stroke(
            card_rect,
            12.0,
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
        if four_col {
            let cell_w = card_rect.width() / 4.0;
            for i in 1..4 {
                let x = card_rect.left() + cell_w * i as f32;
                painter.line_segment(
                    [
                        Pos2::new(x, card_rect.top() + 12.0),
                        Pos2::new(x, card_rect.bottom() - 12.0),
                    ],
                    Stroke::new(1.0_f32, pal.row_divider),
                );
            }
        } else {
            painter.line_segment(
                [
                    Pos2::new(card_rect.left() + 12.0, card_rect.center().y),
                    Pos2::new(card_rect.right() - 12.0, card_rect.center().y),
                ],
                Stroke::new(1.0_f32, pal.row_divider),
            );
            painter.line_segment(
                [
                    Pos2::new(card_rect.center().x, card_rect.top() + 10.0),
                    Pos2::new(card_rect.center().x, card_rect.bottom() - 10.0),
                ],
                Stroke::new(1.0_f32, pal.row_divider),
            );
        }
    }

    if four_col {
        let cell_w = card_rect.width() / 4.0;
        for (i, item) in items.iter().enumerate() {
            let cell = Rect::from_min_size(
                Pos2::new(card_rect.left() + cell_w * i as f32, card_rect.top()),
                Vec2::new(cell_w, card_rect.height()),
            );
            if paint_kpi_cell(ui, pal, cell, item) {
                clicked_idx = Some(i);
            }
        }
    } else {
        let cell_w = card_rect.width() * 0.5;
        let cell_h = card_rect.height() * 0.5;
        for (i, item) in items.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let cell = Rect::from_min_size(
                Pos2::new(
                    card_rect.left() + cell_w * col as f32,
                    card_rect.top() + cell_h * row as f32,
                ),
                Vec2::new(cell_w, cell_h),
            );
            if paint_kpi_cell(ui, pal, cell, item) {
                clicked_idx = Some(i);
            }
        }
    }

    clicked_idx
}

fn paint_kpi_cell(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    cell: Rect,
    item: &OverviewKpiItem<'_>,
) -> bool {
    let hit = cell.shrink2(Vec2::new(3.0, 3.0));
    let resp = ui
        .interact(hit, ui.make_persistent_id(item.id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{}，{}", item.label, item.value),
        )
    });
    let painter = ui.painter();
    if resp.is_pointer_button_down_on() {
        painter.rect_filled(hit, 9.0, pal.caramel_soft);
    } else if resp.hovered() {
        painter.rect_filled(hit, 9.0, pal.nav_hover);
    }
    if resp.has_focus() {
        painter.rect_stroke(hit, 9.0, Stroke::new(1.6_f32, pal.caramel), StrokeKind::Inside);
    }

    let icon_c = Pos2::new(cell.left() + 20.0, cell.center().y);
    paint_row_icon(painter, item.icon, icon_c, 17.5, item.accent);

    let text_left = cell.left() + 36.0;
    let text_right = (cell.right() - 8.0).max(text_left + 12.0);
    let max_w = (text_right - text_left).max(12.0);
    let g_lbl = layout_ellipsized_line(painter, item.label, sfont(TypeRole::Footnote), pal.muted, max_w);
    let g_val = layout_ellipsized_line(
        painter,
        item.value,
        sfont_w(TypeRole::Headline, Weight::Bold),
        item.accent,
        max_w,
    );
    let clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(text_left - 1.0, cell.top() + 4.0),
        Pos2::new(text_right, cell.bottom() - 4.0),
    ));
    let p = painter.with_clip_rect(clip);
    let lbl_h = g_lbl.size().y;
    let total_h = lbl_h + 2.0 + g_val.size().y;
    let top_y = cell.center().y - total_h * 0.5;
    paint_crisp_galley(&p, Pos2::new(text_left, top_y), g_lbl, pal.muted);
    paint_crisp_galley(&p, Pos2::new(text_left, top_y + lbl_h + 2.0), g_val, item.accent);

    resp.clicked()
}

/// 概览「百宝袋主题」响应式材质主题色卡条（宽窗 1×8 单行紧凑排布，窄窗回落 2×4，纯材质渐变 + 居中主题名 + 松绿选中外框与对勾）。
pub(super) fn render_overview_theme_swatches(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
    col_gap: f32,
    row_gap: f32,
    swatch_h: f32,
) {
    let presets = DesktopSkinPreset::ALL;
    let avail_w = ui.available_width().max(120.0);
    let cols = if avail_w >= 540.0 { 8usize } else { 4usize };
    let eff_col_gap = if cols == 8 { col_gap.min(6.0) } else { col_gap };
    let eff_swatch_h = if cols == 8 {
        44.0_f32
    } else {
        swatch_h.max(46.0)
    };
    let tile_w = ((avail_w - eff_col_gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(48.0);
    let role = if cols == 8 || tile_w < 72.0 {
        TypeRole::Caption
    } else {
        TypeRole::Callout
    };

    for (row_idx, chunk) in presets.chunks(cols).enumerate() {
        if row_idx > 0 {
            ui.add_space(row_gap);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = eff_col_gap;
            for &preset in chunk {
                let selected =
                    settings.desktop_skin == preset && settings.custom_theme_pack_id.is_none();
                let (sw, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, eff_swatch_h), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        selected,
                        preset.label(),
                    )
                });
                let painter = ui.painter();
                let style = paint_theme_swatch_visual(painter, sw, preset, pal);

                let lbl_col = ensure_contrast_over(style.preferred_ink, style.center_bg, 4.5);
                let g = layout_ellipsized_line(
                    painter,
                    preset.label(),
                    sfont_w(role, if selected { Weight::Bold } else { Weight::Medium }),
                    lbl_col,
                    (tile_w - 6.0).max(24.0),
                );
                let text_pos = Pos2::new(
                    sw.center().x - g.size().x * 0.5,
                    sw.center().y - g.size().y * 0.5,
                );
                let clip = painter.clip_rect().intersect(sw.shrink(1.0));
                let inner_p = painter.with_clip_rect(clip);
                if let Some(pill_fill) = style.text_pill {
                    let pill_w = (g.size().x + 10.0).min(sw.width() - 4.0);
                    let pill_h = (g.size().y + 5.0).min(sw.height() - 8.0);
                    let pill_r = Rect::from_center_size(sw.center(), Vec2::new(pill_w, pill_h));
                    inner_p.rect_filled(pill_r, 6.0, pill_fill);
                }
                paint_crisp_galley(&inner_p, text_pos, g, lbl_col);

                if selected {
                    painter.rect_stroke(
                        sw.expand(1.5),
                        11.0,
                        Stroke::new(2.0_f32, pal.caramel),
                        StrokeKind::Inside,
                    );
                    let badge_r = if eff_swatch_h <= 46.0 { 5.0 } else { 5.8 };
                    let badge_inset = if eff_swatch_h <= 46.0 { 7.5 } else { 8.5 };
                    paint_selection_check_badge(
                        painter,
                        Pos2::new(sw.right() - badge_inset, sw.top() + badge_inset),
                        badge_r,
                        pal.caramel,
                    );
                } else if resp.hovered() || resp.has_focus() {
                    painter.rect_stroke(
                        sw.expand(1.2),
                        10.8,
                        Stroke::new(1.5_f32, mix_rgb(pal.card_bg, pal.caramel, 0.72)),
                        StrokeKind::Inside,
                    );
                }

                if resp.clicked() && !selected {
                    settings.desktop_skin = preset;
                    settings.custom_theme_pack_id = None;
                    settings.desktop_skin_opacity_pct = None;
                    settings.desktop_skin_blur_override = None;
                    flags.extra_commands.push(StageCommand::SelectThemePack(None));
                    flags.theme_pack_changed = true;
                    flags.settings_changed = true;
                }
            }
        });
    }
}

pub(super) struct OverviewPreviewData<'a> {
    pub now: DateTime<Local>,
    pub settings: &'a mut Settings,
    pub flags: &'a mut SettingsSyncFlags,
    pub weather: &'a WeatherPairSnapshot,
    pub devices: &'a [BtDevice],
    pub ai_quota: &'a AiQuotaStateSnapshot,
    pub stock: &'a StockStateSnapshot,
    pub theme_packs: &'a [PawThemePack],
    pub focus_secs: Option<u32>,
    pub media_playing: bool,
    pub live_scale: f32,
    pub pet_mode: usize,
    pub desk_preview: &'a mut DeskColorPreview,
}

struct DecodedCatPreview {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

struct DecodedOfficeCatPreview {
    rgba_premul: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverviewOfficeRole {
    Jinbao,
    Tabby,
    Custom,
}

fn overview_office_role(settings: &Settings) -> OverviewOfficeRole {
    let pack = settings.active_petpack_dir.trim();
    if pack.is_empty() {
        OverviewOfficeRole::Jinbao
    } else if Path::new(pack).file_stem().and_then(|n| n.to_str()) == Some("orange-tabby-real-walk")
        || (settings.profile.name == "橘虎斑" && settings.profile.breed == "实拍步态短毛猫")
    {
        OverviewOfficeRole::Tabby
    } else {
        OverviewOfficeRole::Custom
    }
}

fn embedded_cat_preview() -> Option<&'static DecodedCatPreview> {
    static CAT: OnceLock<Option<DecodedCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../resources/keys/frontsit-00.webp");
        let img = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (width, height) = img.dimensions();
        Some(DecodedCatPreview {
            rgba: img.into_raw(),
            width,
            height,
        })
    })
    .as_ref()
}

fn embedded_office_jinbao_preview() -> Option<&'static DecodedOfficeCatPreview> {
    static CAT: OnceLock<Option<DecodedOfficeCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../resources/office-poses/jinbao-office-upright.png");
        let img = image::load_from_memory(bytes).ok()?.into_rgba8();
        let art = CroppedProp::from_rgba(img);
        Some(DecodedOfficeCatPreview {
            rgba_premul: art.rgba_premul,
        })
    })
    .as_ref()
}

fn embedded_office_tabby_preview() -> Option<&'static DecodedOfficeCatPreview> {
    static CAT: OnceLock<Option<DecodedOfficeCatPreview>> = OnceLock::new();
    CAT.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../../../../../resources/office-poses/tabby-office-bow-strip.png");
        let strip = image::load_from_memory(bytes).ok()?.into_rgba8();
        let tile = FRAME_SIZE as u32;
        if strip.width() < tile || strip.height() < tile {
            return None;
        }
        let first = image::imageops::crop_imm(&strip, 0, 0, tile, tile).to_image();
        let art = CroppedProp::from_rgba(first);
        Some(DecodedOfficeCatPreview {
            rgba_premul: art.rgba_premul,
        })
    })
    .as_ref()
}

fn overview_cat_preview_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let published_id = egui::Id::new("pawkit_settings_cat_preview");
    if let Some(handle) = ctx.data(|d| {
        d.get_temp::<egui::TextureHandle>(published_id).or_else(|| {
            d.get_temp::<Option<egui::TextureHandle>>(published_id).flatten()
        })
    }) {
        return Some(handle);
    }

    let cache_id = egui::Id::new("pawkit_overview_cat_embedded_tex");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
        return cached;
    }

    let loaded = embedded_cat_preview().map(|d| {
        let color_img = egui::ColorImage::from_rgba_unmultiplied(
            [d.width as usize, d.height as usize],
            &d.rgba,
        );
        ctx.load_texture(
            "pawkit-overview-cat-embedded",
            color_img,
            egui::TextureOptions::LINEAR,
        )
    });

    ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
    loaded
}

fn overview_office_cat_texture(
    ctx: &egui::Context,
    role: OverviewOfficeRole,
) -> Option<egui::TextureHandle> {
    match role {
        OverviewOfficeRole::Jinbao => {
            let cache_id = egui::Id::new("pawkit_overview_office_jinbao_tex");
            if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
                return cached;
            }
            let loaded = embedded_office_jinbao_preview().map(|d| {
                let color_img = egui::ColorImage::from_rgba_premultiplied(
                    [FRAME_SIZE, FRAME_SIZE],
                    &d.rgba_premul,
                );
                ctx.load_texture(
                    "pawkit-overview-office-jinbao",
                    color_img,
                    egui::TextureOptions::LINEAR,
                )
            });
            ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
            loaded
        }
        OverviewOfficeRole::Tabby => {
            let cache_id = egui::Id::new("pawkit_overview_office_tabby_tex");
            if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(cache_id)) {
                return cached;
            }
            let loaded = embedded_office_tabby_preview().map(|d| {
                let color_img = egui::ColorImage::from_rgba_premultiplied(
                    [FRAME_SIZE, FRAME_SIZE],
                    &d.rgba_premul,
                );
                ctx.load_texture(
                    "pawkit-overview-office-tabby",
                    color_img,
                    egui::TextureOptions::LINEAR,
                )
            });
            ctx.data_mut(|d| d.insert_temp(cache_id, loaded.clone()));
            loaded
        }
        OverviewOfficeRole::Custom => overview_cat_preview_texture(ctx),
    }
}

struct PreviewClockModel {
    time_str: String,
    date_line: Option<String>,
    lunar_line: Option<String>,
}

impl PreviewClockModel {
    fn from_now(now: DateTime<Local>, settings: &Settings) -> Self {
        let time_str = if settings.capsule_clock_show_seconds {
            now.format("%H:%M:%S").to_string()
        } else {
            now.format("%H:%M").to_string()
        };
        let raw_date = settings.capsule_clock_show_date.then(|| {
            if settings.capsule_clock_show_year {
                format!("{}年{}月{}日", now.year(), now.month(), now.day())
            } else {
                format!("{}月{}日", now.month(), now.day())
            }
        });
        let raw_lunar = settings
            .capsule_clock_show_lunar
            .then(|| crate::care::lunar::format_lunar_month_day(now.date_naive()))
            .flatten();
        let tz_tag = settings
            .capsule_clock_show_tz
            .then(|| crate::shell::system_clock::format_utc_offset(*now.offset()));
        let (date_line, lunar_line) = match (raw_date, raw_lunar, tz_tag) {
            (Some(d), Some(l), Some(tz)) => (Some(d), Some(format!("{l} · {tz}"))),
            (Some(d), None, Some(tz)) => (Some(d), Some(tz)),
            (None, Some(l), Some(tz)) => (Some(l), Some(tz)),
            (None, None, Some(tz)) => (Some(tz), None),
            (d, l, None) => (d, l),
        };
        Self {
            time_str,
            date_line,
            lunar_line,
        }
    }

    fn has_side_block(&self) -> bool {
        self.date_line.is_some() || self.lunar_line.is_some()
    }
}

#[derive(Clone, Copy)]
struct PreviewWeatherModel {
    wmo_code: u32,
    temp_c: f32,
    is_day: bool,
}

#[derive(Clone, Copy)]
struct PreviewAiRingModel {
    frac: f32,
    arc_col: Color32,
    provider: AiProvider,
    critical_low: bool,
}

#[derive(Clone, Copy)]
enum PreviewStockDir {
    Up,
    Down,
    Flat,
}

struct PreviewStockModel {
    short_name: String,
    pct_text: String,
    dir: PreviewStockDir,
    color_scheme: StockColorScheme,
    is_stale_or_closed: bool,
}

impl PreviewStockModel {
    fn pct_color(&self, skin: &DesktopSkinPalette) -> Color32 {
        let up_raw = if skin.is_dark {
            Color32::from_rgb(0xF8, 0x71, 0x71)
        } else {
            Color32::from_rgb(0xEF, 0x44, 0x44)
        };
        let down_raw = if skin.is_dark {
            Color32::from_rgb(0x34, 0xD3, 0x99)
        } else {
            Color32::from_rgb(0x16, 0xA3, 0x4A)
        };
        let raw = match (self.dir, self.color_scheme) {
            (PreviewStockDir::Up, StockColorScheme::RedUpGreenDown)
            | (PreviewStockDir::Down, StockColorScheme::GreenUpRedDown) => up_raw,
            (PreviewStockDir::Down, StockColorScheme::RedUpGreenDown)
            | (PreviewStockDir::Up, StockColorScheme::GreenUpRedDown) => down_raw,
            (PreviewStockDir::Flat, _) => skin.text_secondary,
        };
        ensure_contrast_over(raw, skin.surface, 4.5)
    }
}

pub(super) fn capsule_widget_preview_active(widget: CapsuleWidget, settings: &Settings) -> bool {
    match widget {
        CapsuleWidget::Battery => settings.capsule_show_battery,
        CapsuleWidget::Clock => settings.capsule_show_clock,
        CapsuleWidget::Weather => settings.capsule_show_weather && settings.weather_enabled,
        CapsuleWidget::AiQuota => settings.capsule_show_ai_quota && settings.ai_quota.enabled,
        CapsuleWidget::Wireless => settings.capsule_show_wireless,
        CapsuleWidget::Music => settings.paw_music_bar_mode != PawMusicBarMode::Hidden,
        CapsuleWidget::Focus => true,
        CapsuleWidget::Stock => {
            settings.capsule_show_stock
                && settings.stock_watch.enabled
                && settings.stock_watch.pinned.is_some()
        }
    }
}

fn preview_widget_caption(widget: CapsuleWidget) -> &'static str {
    match widget {
        CapsuleWidget::Battery => "本机电量",
        CapsuleWidget::Clock => "时间",
        CapsuleWidget::Weather => "天气",
        CapsuleWidget::AiQuota => "AI 额度",
        CapsuleWidget::Wireless => "无线电量",
        CapsuleWidget::Music => "音乐",
        CapsuleWidget::Focus => "专注",
        CapsuleWidget::Stock => "今日行情",
    }
}

struct PreviewCapsuleModel<'a> {
    widgets: Vec<CapsuleWidget>,
    sys_bat: (u8, bool),
    clock: PreviewClockModel,
    weather: PreviewWeatherModel,
    ai_rings: Vec<PreviewAiRingModel>,
    wireless: Vec<&'a BtDevice>,
    stock: PreviewStockModel,
    focus_secs: u32,
    media_playing: bool,
}

#[derive(Clone, Copy)]
struct PreviewSlotLayout {
    widget: CapsuleWidget,
    slot_rect: Rect,
    visual_w: f32,
}

fn truncate_preview_stock_name(raw: &str, max_units: usize) -> String {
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

fn preview_system_battery_color(pct: u8, charging: bool, skin: &DesktopSkinPalette) -> Color32 {
    let raw = if charging {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    } else if pct < 20 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if pct < 40 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    };
    ensure_contrast_over(raw, skin.surface, 3.0)
}

fn preview_wireless_shows_pct(dev: &BtDevice, ring_only: bool) -> Option<u8> {
    let pct = dev.battery?;
    if ring_only && pct >= 20 && dev.charging != Some(true) {
        None
    } else {
        Some(pct)
    }
}

fn build_preview_capsule_model<'a>(
    ctx: &egui::Context,
    data: &'a OverviewPreviewData<'a>,
    skin: &DesktopSkinPalette,
) -> PreviewCapsuleModel<'a> {
    let s = &*data.settings;
    let sys_bat = crate::ui::paw_panel::active_system_battery(ctx).unwrap_or((82, true));
    let clock = PreviewClockModel::from_now(data.now, s);
    let weather = data
        .weather
        .office
        .as_ref()
        .or(data.weather.home.as_ref())
        .map(|city| {
            let is_day = city.is_day.unwrap_or_else(|| {
                city.effective_sun_times(data.now)
                    .progress(data.now.timestamp())
                    .is_some()
            });
            PreviewWeatherModel {
                wmo_code: city.wmo_code,
                temp_c: city.temp_c,
                is_day,
            }
        })
        .unwrap_or(PreviewWeatherModel {
            wmo_code: 1,
            temp_c: 24.0,
            is_day: true,
        });
    let ai_rings = {
        const MAX_PREVIEW_AI_RINGS: usize = 4;
        let enabled = s.ai_quota.enabled_accounts();
        let mut picked: Vec<&crate::assist::ai_quota::AiAccount> = enabled
            .iter()
            .copied()
            .take(MAX_PREVIEW_AI_RINGS)
            .collect();
        if enabled.len() > MAX_PREVIEW_AI_RINGS
            && !s.ai_quota.selected_account_id.is_empty()
            && !picked.iter().any(|a| a.id == s.ai_quota.selected_account_id)
        {
            if let Some(selected) = enabled
                .iter()
                .copied()
                .find(|a| a.id == s.ai_quota.selected_account_id)
            {
                if let Some(last) = picked.last_mut() {
                    *last = selected;
                }
            }
        }
        let mut rings: Vec<PreviewAiRingModel> = picked
            .into_iter()
            .map(|acc| {
                let live_rem = data
                    .ai_quota
                    .statuses
                    .get(&acc.id)
                    .and_then(|st| st.snapshot())
                    .and_then(|snap| {
                        snap.selected_remaining_pct(
                            acc.target_balance,
                            Some(acc.selected_window_label.as_str()),
                        )
                    })
                    .map(|p| p.clamp(0.0, 100.0));
                if let Some(rem_pct) = live_rem {
                    let used_pct = (100.0 - rem_pct).clamp(0.0, 100.0);
                    let frac = match s.ai_quota.display_mode {
                        AiDisplayMode::Remaining => rem_pct / 100.0,
                        AiDisplayMode::Used => used_pct / 100.0,
                    }
                    .clamp(0.0, 1.0);
                    PreviewAiRingModel {
                        frac,
                        arc_col: quota_semantic_color(used_pct, acc.effective_rgb(), skin),
                        provider: acc.provider,
                        critical_low: rem_pct <= 10.0 || used_pct >= 90.0,
                    }
                } else {
                    let rgb = acc.effective_rgb();
                    PreviewAiRingModel {
                        frac: 0.76,
                        arc_col: ensure_contrast_over(
                            Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                            skin.surface,
                            3.0,
                        ),
                        provider: acc.provider,
                        critical_low: false,
                    }
                }
            })
            .collect();
        if rings.is_empty() {
            let provider = AiProvider::Codex;
            let rgb = provider.brand_rgb();
            rings.push(PreviewAiRingModel {
                frac: 0.76,
                arc_col: ensure_contrast_over(
                    Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    skin.surface,
                    3.0,
                ),
                provider,
                critical_low: false,
            });
        }
        rings
    };
    let wireless = pick_capsule_wireless_devices(
        data.devices,
        &s.capsule_wireless_pinned,
        s.capsule_wireless_only_selected,
    );
    let stock = if let Some(id) = s.stock_watch.pinned.as_ref() {
        let quote = data.stock.quotes.get(id);
        let raw_name = quote
            .map(|q| q.name.trim())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                DEFAULT_INDICES
                    .iter()
                    .find(|(m, c, _)| *m == id.market && *c == id.code)
                    .map(|(_, _, name)| *name)
            })
            .or_else(|| id.known_name_hint())
            .unwrap_or(id.code.as_str());
        let short_name = truncate_preview_stock_name(raw_name, 8);
        if quote.is_some_and(|q| q.status == QuoteStatus::Suspended) {
            PreviewStockModel {
                short_name,
                pct_text: "停牌".to_string(),
                dir: PreviewStockDir::Flat,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed: true,
            }
        } else if let Some(p) = quote.and_then(|q| q.pct_change).filter(|p| p.is_finite()) {
            let (pct_text, dir) = if p > 0.0005 {
                (format!("+{p:.2}%"), PreviewStockDir::Up)
            } else if p < -0.0005 {
                (format!("{p:.2}%"), PreviewStockDir::Down)
            } else {
                ("0.00%".to_string(), PreviewStockDir::Flat)
            };
            let is_stale_or_closed = quote.is_none_or(|q| {
                q.freshness != DataFreshness::Live
                    || matches!(
                        q.session,
                        TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
                    )
            });
            PreviewStockModel {
                short_name,
                pct_text,
                dir,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed,
            }
        } else {
            PreviewStockModel {
                short_name,
                pct_text: "+1.25%".to_string(),
                dir: PreviewStockDir::Up,
                color_scheme: s.stock_watch.color_scheme,
                is_stale_or_closed: false,
            }
        }
    } else {
        PreviewStockModel {
            short_name: "上证".to_string(),
            pct_text: "+1.25%".to_string(),
            dir: PreviewStockDir::Up,
            color_scheme: s.stock_watch.color_scheme,
            is_stale_or_closed: false,
        }
    };
    let media_playing = data.media_playing && s.paw_music_bar_mode != PawMusicBarMode::Hidden;
    let widgets = s.effective_capsule_order();
    PreviewCapsuleModel {
        widgets,
        sys_bat,
        clock,
        weather,
        ai_rings,
        wireless,
        stock,
        focus_secs: data.focus_secs.unwrap_or(25 * 60),
        media_playing,
    }
}

fn measure_preview_clock(
    painter: &egui::Painter,
    clock: &PreviewClockModel,
    settings: &Settings,
    s: f32,
) -> (f32, f32) {
    let time_w = painter
        .layout_no_wrap(
            clock.time_str.clone(),
            compact_clock_font(s),
            Color32::WHITE,
        )
        .size()
        .x;
    let time_slot = time_w.max(if settings.capsule_clock_show_seconds {
        56.0 * s
    } else {
        36.0 * s
    });
    if !clock.has_side_block() {
        return (time_slot, time_slot);
    }
    let date_w = clock.date_line.as_ref().map_or(0.0_f32, |line| {
        painter
            .layout_no_wrap(
                line.clone(),
                tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s * 1.04),
                Color32::WHITE,
            )
            .size()
            .x
    });
    let lunar_w = clock.lunar_line.as_ref().map_or(0.0_f32, |line| {
        painter
            .layout_no_wrap(
                line.clone(),
                tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Medium, s * 0.96),
                Color32::WHITE,
            )
            .size()
            .x
    });
    let total_w = time_slot + 5.5 * s + 1.0 + 5.5 * s + date_w.max(lunar_w);
    (time_slot, total_w)
}

fn measure_preview_widget_width(
    painter: &egui::Painter,
    model: &PreviewCapsuleModel<'_>,
    settings: &Settings,
    widget: CapsuleWidget,
    s: f32,
) -> f32 {
    let ring_d = 19.6 * s;
    match widget {
        CapsuleWidget::Battery => {
            let (pct, charging) = model.sys_bat;
            if !charging && pct < 25 {
                let g = painter.layout_no_wrap(
                    format!("{pct}%"),
                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                    Color32::WHITE,
                );
                ring_d + 3.0 * s + g.size().x + 2.0 * s
            } else {
                ring_d + 1.0 * s
            }
        }
        CapsuleWidget::Clock => measure_preview_clock(painter, &model.clock, settings, s).1,
        CapsuleWidget::Weather => {
            let g = painter.layout_no_wrap(
                format!("{:.0}°", model.weather.temp_c),
                tfont(Surface::Capsule, TypeRole::Headline, s),
                Color32::WHITE,
            );
            18.5 * s + 2.5 * s + g.size().x + 2.0 * s
        }
        CapsuleWidget::AiQuota => {
            let cnt = model.ai_rings.len().max(1);
            cnt as f32 * 22.0 * s + cnt.saturating_sub(1) as f32 * 4.5 * s
        }
        CapsuleWidget::Wireless => {
            if model.wireless.is_empty() {
                let mut total = ring_d + 0.5 * s;
                if !settings.capsule_wireless_ring_only {
                    let g = painter.layout_no_wrap(
                        "85%".to_owned(),
                        tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                        Color32::WHITE,
                    );
                    total += 2.5 * s + g.size().x;
                }
                return total + 1.0 * s;
            }
            let mut total = 0.0_f32;
            for (i, dev) in model.wireless.iter().enumerate() {
                if i > 0 {
                    total += 5.0 * s;
                }
                total += ring_d + 0.5 * s;
                if let Some(pct) =
                    preview_wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                {
                    let g = painter.layout_no_wrap(
                        format!("{pct}%"),
                        tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                        Color32::WHITE,
                    );
                    total += 2.5 * s + g.size().x;
                }
            }
            total + 1.0 * s
        }
        CapsuleWidget::Stock => {
            let name_w = painter
                .layout_no_wrap(
                    model.stock.short_name.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            let pct_w = painter
                .layout_no_wrap(
                    model.stock.pct_text.clone(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x;
            name_w.max(pct_w) + 6.0 * s
        }
        CapsuleWidget::Focus => {
            let rem = model.focus_secs;
            let mmss = format!("{:02}:{:02}", rem / 60, rem % 60);
            let g = painter.layout_no_wrap(
                mmss,
                tfont(Surface::Capsule, TypeRole::Caption, s),
                Color32::WHITE,
            );
            13.0 * s + g.size().x + 8.0 * s
        }
        CapsuleWidget::Music => 32.5 * s,
    }
}

/// 概览「百宝袋主题」全宽实时交互大屏（Hero Stage）：
/// - 柔和无断层云雾群山壁纸 + 全量 8 项带居中标签的可拖动顶部胶囊/刘海（实时数据优先，空闲态自动采用适配主题皮肤的示例态）
/// - 宽裕右下角实时桌宠与办公键鼠桌面，随「桌宠大小」「陪伴方式」「百宝袋位置」「键鼠配色」实时联动。
pub(super) fn render_overview_desktop_preview(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    data: OverviewPreviewData<'_>,
    desired_size: Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(desired_size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let now = data.now;
    let minute = (now.hour() * 60 + now.minute()) as u16;
    let sys_dark = system_prefers_dark(ui.ctx());
    let mut skin = data
        .settings
        .custom_theme_pack_id
        .as_deref()
        .and_then(|id| data.theme_packs.iter().find(|p| p.id == id))
        .map(|pack| {
            let mut pal = DesktopSkinPalette::from_theme_pack(pack);
            pal.apply_user_surface_overrides(
                data.settings.desktop_skin_opacity_pct,
                data.settings.desktop_skin_blur_override,
            );
            pal
        })
        .unwrap_or_else(|| resolve_effective_desktop_skin(ui.ctx(), data.settings, minute, sys_dark));
    skin.uses_backdrop_blur = false;

    let clip_rect = rect.intersect(ui.clip_rect());
    let p = ui.painter().with_clip_rect(clip_rect);

    // 1. 轻雾远山天空垂直渐变背景（无硬边光斑，保证液态玻璃/晴雪磨砂/深色皮肤皆层次清晰）
    paint_misty_mountain_wallpaper(&p, rect);

    let ppp = ui.ctx().pixels_per_point();
    let paw_style = PawCushionStyle::from_paw_color(data.settings.effective_paw_color());
    let floor_y = if data.settings.paw_anchor_mode == PawAnchorMode::Taskbar {
        rect.bottom() - 24.0
    } else {
        rect.bottom()
    };

    if data.settings.capsule_show_clock && data.settings.capsule_clock_show_seconds {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    }

    // 2. 顶部百宝袋（固定顶部：悬浮胶囊态 / 贴顶凹肩刘海态，全量 8 项可见、带居中说明标签并支持直接拖动排序）
    let mut top_cap_bottom = rect.top() + 10.0;
    let mut reorder_swap: Option<(CapsuleWidget, CapsuleWidget)> = None;
    if data.settings.paw_anchor_mode == PawAnchorMode::TopFixed {
        let model = build_preview_capsule_model(ui.ctx(), &data, &skin);
        let is_notch = data.settings.paw_top_shape == PawTopShape::Notch;
        let base_s = 0.94_f32;
        let max_cap_w = (rect.width() - if is_notch { 26.0 } else { 18.0 }).max(120.0);
        let caption_font = sfont_w(TypeRole::Axis, Weight::Regular);
        let caption_ws: Vec<f32> = model
            .widgets
            .iter()
            .map(|&w| {
                p.layout_no_wrap(
                    preview_widget_caption(w).to_owned(),
                    caption_font.clone(),
                    Color32::WHITE,
                )
                .size()
                .x
            })
            .collect();

        let raw_edge_inset = 8.0 * base_s;
        let raw_orb_sz = 23.5 * base_s;
        let raw_lead_gap = 7.0 * base_s;
        let raw_gap = 6.5 * base_s;
        let raw_slot_sum: f32 = model
            .widgets
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                let vw = measure_preview_widget_width(&p, &model, data.settings, w, base_s);
                vw.max(caption_ws[i] + 4.0)
            })
            .sum();
        let raw_total = raw_edge_inset * 2.0
            + raw_orb_sz
            + raw_lead_gap
            + raw_slot_sum
            + raw_gap * model.widgets.len().saturating_sub(1) as f32;
        let fit_scale = (max_cap_w / raw_total.max(1.0)).min(1.0);
        let cap_s = (base_s * fit_scale).clamp(0.56, base_s);

        let edge_inset = 8.0 * cap_s;
        let cap_h = (37.5 * cap_s).clamp(28.0, 36.0);
        let orb_draw_sz = (23.5 * cap_s).min(cap_h - 4.0 * cap_s).max(14.0);
        let lead_gap = 7.0 * cap_s;
        let mut gap = 6.5 * cap_s;
        let visual_ws: Vec<f32> = model
            .widgets
            .iter()
            .map(|&w| measure_preview_widget_width(&p, &model, data.settings, w, cap_s))
            .collect();
        let mut slot_ws: Vec<f32> = visual_ws
            .iter()
            .enumerate()
            .map(|(i, &vw)| vw.max(caption_ws[i] + 4.0))
            .collect();
        let slots_plus_gaps =
            slot_ws.iter().sum::<f32>() + gap * model.widgets.len().saturating_sub(1) as f32;
        let avail_slots_w = (max_cap_w - edge_inset * 2.0 - orb_draw_sz - lead_gap).max(60.0);
        if slots_plus_gaps > avail_slots_w && slots_plus_gaps > 1.0 {
            let shrink = (avail_slots_w / slots_plus_gaps).clamp(0.45, 1.0);
            for sw in &mut slot_ws {
                *sw *= shrink;
            }
            gap *= shrink;
        }
        let cap_w = (edge_inset * 2.0
            + orb_draw_sz
            + lead_gap
            + slot_ws.iter().sum::<f32>()
            + gap * model.widgets.len().saturating_sub(1) as f32)
            .clamp(96.0, max_cap_w);
        let cap = if is_notch {
            Rect::from_min_size(
                Pos2::new(rect.center().x - cap_w * 0.5, rect.top()),
                Vec2::new(cap_w, cap_h + 1.0),
            )
        } else {
            Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + 8.5 + cap_h * 0.5),
                Vec2::new(cap_w, cap_h),
            )
        };
        top_cap_bottom = cap.bottom() + 20.0;

        if is_notch {
            let notch_ratio = (cap_s / base_s).clamp(0.70, 1.0);
            paint_preview_notch_shell(
                &p,
                cap,
                8.0 * notch_ratio,
                11.5 * notch_ratio,
                &skin,
                ppp,
            );
        } else if skin.is_fluid_cloud {
            let mut fc = crate::ui::island_paint::FluidCloud::new();
            fc.set_opacity_override(
                (skin.custom_opacity || !skin.uses_backdrop_blur)
                    .then(|| f32::from(skin.surface_glass.a()) / 255.0),
            );
            p.add(fc.build_shaded_shell_mesh(cap, cap_h * 0.5, 0.0, 1.0, ppp));
        } else {
            paint_top_island_shell(
                &p,
                cap,
                cap_h * 0.5,
                &skin,
                (cap_s / base_s).clamp(0.78, 1.0),
                1.0,
            );
        }

        let slot_h = (cap.height() - 4.0).max(16.0);
        let slot_top = cap.center().y - slot_h * 0.5;
        let mut cur_x = cap.left() + edge_inset + orb_draw_sz + lead_gap;
        let mut slots: Vec<PreviewSlotLayout> = Vec::with_capacity(model.widgets.len());
        for (idx, &widget) in model.widgets.iter().enumerate() {
            if idx > 0 {
                cur_x += gap;
            }
            let sw = slot_ws[idx];
            slots.push(PreviewSlotLayout {
                widget,
                slot_rect: Rect::from_min_size(Pos2::new(cur_x, slot_top), Vec2::new(sw, slot_h)),
                visual_w: visual_ws[idx],
            });
            cur_x += sw;
        }

        let drag_id = egui::Id::new("pawkit_overview_preview_cap_drag");
        let mut dragging: Option<CapsuleWidget> = ui
            .ctx()
            .data(|d| d.get_temp::<Option<CapsuleWidget>>(drag_id))
            .flatten();
        if !ui.input(|i| i.pointer.any_down()) {
            dragging = None;
        }

        let mut hovered_widget: Option<CapsuleWidget> = None;
        let pad_hit_x = (gap * 0.4).min(2.0);
        if slots.len() >= 2 {
            for slot in &slots {
                let hit = Rect::from_min_max(
                    Pos2::new(slot.slot_rect.left() - pad_hit_x, cap.top()),
                    Pos2::new(slot.slot_rect.right() + pad_hit_x, cap.bottom() + 18.0),
                )
                .intersect(rect);
                let resp = ui.interact(
                    hit,
                    ui.make_persistent_id(("ov_preview_cap_slot", slot.widget)),
                    Sense::drag(),
                );
                if resp.drag_started() || (resp.dragged() && dragging.is_none()) {
                    dragging = Some(slot.widget);
                }
                if resp.hovered() {
                    hovered_widget = Some(slot.widget);
                }
                let is_dragged = dragging == Some(slot.widget);
                resp.on_hover_cursor(if is_dragged {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
            if let Some(drag_w) = dragging {
                if let Some(ptr) = ui.input(|i| i.pointer.interact_pos()) {
                    let target_idx = if ptr.x <= slots[0].slot_rect.center().x {
                        0
                    } else if ptr.x >= slots[slots.len() - 1].slot_rect.center().x {
                        slots.len() - 1
                    } else {
                        slots
                            .iter()
                            .enumerate()
                            .min_by(|(_, a), (_, b)| {
                                (a.slot_rect.center().x - ptr.x)
                                    .abs()
                                    .total_cmp(&(b.slot_rect.center().x - ptr.x).abs())
                            })
                            .map(|(i, _)| i)
                            .unwrap_or(0)
                    };
                    let target_w = slots[target_idx].widget;
                    if target_w != drag_w {
                        reorder_swap = Some((drag_w, target_w));
                    }
                }
            }
        } else {
            dragging = None;
        }
        ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));

        // 高亮当前悬停或正在拖动的预览项目槽位（置于图标与文字底层，视觉干净利落）
        for slot in &slots {
            let is_dragged = dragging == Some(slot.widget);
            let is_hov = dragging.is_none() && hovered_widget == Some(slot.widget);
            if is_dragged {
                let hi = slot
                    .slot_rect
                    .expand2(Vec2::new(2.0, 0.5))
                    .intersect(cap.shrink(1.0));
                p.rect_filled(hi, 6.5, linear_premul(pal.caramel, 0.24));
                p.rect_stroke(hi, 6.5, Stroke::new(1.2_f32, pal.caramel), StrokeKind::Inside);
            } else if is_hov {
                let hi = slot
                    .slot_rect
                    .expand2(Vec2::new(1.5, 0.0))
                    .intersect(cap.shrink(1.0));
                p.rect_filled(
                    hi,
                    6.0,
                    linear_premul(skin.text_primary, if skin.is_dark { 0.14 } else { 0.08 }),
                );
            }
        }

        paint_overview_island_contents(
            &p,
            ui.ctx(),
            cap,
            &model,
            &slots,
            dragging,
            data.settings,
            &paw_style,
            &skin,
            cap_s,
        );

        // 顶部胶囊下方逐项居中说明标签（云雾天幕高对比保底 + 悬停/拖动柔光胶囊高亮）
        let sky_ref = Color32::from_rgb(195, 212, 212);
        let active_lbl_col = ensure_contrast_over(Color32::from_rgb(24, 42, 38), sky_ref, 4.5);
        let muted_lbl_col = linear_scale_alpha(
            ensure_contrast_over(Color32::from_rgb(44, 66, 62), sky_ref, 4.5),
            0.58,
        );
        let drag_pill_base = Color32::from_rgb(24, 56, 44);
        let drag_lbl_col =
            ensure_contrast_over(Color32::from_rgb(246, 252, 249), drag_pill_base, 4.5);
        let hov_lbl_col =
            ensure_contrast_over(pal.caramel, Color32::from_rgb(236, 244, 242), 4.5);
        let lbl_y = cap.bottom() + 4.5;

        for slot in &slots {
            let is_dragged = dragging == Some(slot.widget);
            let is_hov = dragging.is_none() && hovered_widget == Some(slot.widget);
            let active = capsule_widget_preview_active(slot.widget, data.settings);
            let lbl_col = if is_dragged {
                drag_lbl_col
            } else if is_hov {
                hov_lbl_col
            } else if active {
                active_lbl_col
            } else {
                muted_lbl_col
            };
            let lbl_font = sfont_w(
                TypeRole::Axis,
                if is_dragged || is_hov {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
            );
            let lbl_g = p.layout_no_wrap(
                preview_widget_caption(slot.widget).to_owned(),
                lbl_font,
                lbl_col,
            );
            let lbl_w = lbl_g.size().x;
            let lbl_h = lbl_g.size().y;
            let min_x = rect.left() + 6.0;
            let max_x = (rect.right() - 6.0 - lbl_w).max(min_x);
            let clamped_x = (slot.slot_rect.center().x - lbl_w * 0.5).clamp(min_x, max_x);

            if is_dragged || is_hov {
                let pill_r = Rect::from_min_size(
                    Pos2::new(clamped_x - 4.5, lbl_y - 1.5),
                    Vec2::new(lbl_w + 9.0, lbl_h + 3.0),
                )
                .intersect(rect.shrink2(Vec2::new(3.0, 0.0)));
                let pill_fill = if is_dragged {
                    linear_premul(drag_pill_base, 0.84)
                } else {
                    linear_premul(Color32::from_rgb(252, 254, 253), 0.72)
                };
                p.rect_filled(pill_r, pill_r.height() * 0.5, pill_fill);
            }
            paint_crisp_galley(&p, Pos2::new(clamped_x, lbl_y), lbl_g, lbl_col);
        }
    } else if matches!(
        data.settings.paw_anchor_mode,
        PawAnchorMode::BesideCat | PawAnchorMode::FreeStay
    ) {
        top_cap_bottom = rect.top() + 34.0;
    }

    if let Some((drag_w, target_w)) = reorder_swap {
        let mut full_order = data.settings.effective_capsule_order();
        if let (Some(from), Some(to)) = (
            full_order.iter().position(|&w| w == drag_w),
            full_order.iter().position(|&w| w == target_w),
        ) {
            if from != to {
                let moved = full_order.remove(from);
                full_order.insert(to, moved);
                data.settings.capsule_order = full_order;
                data.flags.settings_changed = true;
                ui.ctx().request_repaint();
            }
        }
    }

    let settings = &*data.settings;

    // 3. 实时缩放桌宠（办公模式：先绘桌面同款立绘于键盘后方，再绘实机同款鼠标垫+鼠标+机械键盘；其他模式保持完整坐姿/探头）
    let scale_t = ((data.live_scale - 0.65) / 0.60).clamp(0.0, 1.0);
    let pet_anchor_left = if data.pet_mode == 2 {
        let (desk_w, keyboard_h, _) = DeskColorPreview::overview_metrics();
        let avail_h = (floor_y - 4.0 - top_cap_bottom).max(52.0);
        let max_desk_scale = (avail_h / (keyboard_h + 114.0))
            .min((rect.width() * 0.44) / desk_w)
            .clamp(0.28, 0.62);
        let desk_scale = max_desk_scale * (0.64 + 0.36 * scale_t);
        let (layout, pet_center_x, cat_scale) =
            DeskColorPreview::overview_layout(rect.right() - 14.0, floor_y - 4.0, desk_scale);
        let head_bottom = layout.keyboard.top() + desk_scale * 2.7;
        let role = overview_office_role(settings);
        if let Some(tex) = overview_office_cat_texture(ui.ctx(), role) {
            let head_clip = Rect::from_min_max(
                Pos2::new(clip_rect.min.x, top_cap_bottom.max(clip_rect.min.y)),
                Pos2::new(clip_rect.max.x, head_bottom.min(clip_rect.max.y)),
            );
            let head_painter = p.with_clip_rect(head_clip);
            let head_rect = match role {
                OverviewOfficeRole::Jinbao => {
                    let size = Vec2::splat(320.0 * cat_scale);
                    let face_u = 119.0 / FRAME_SIZE as f32;
                    let cutoff = 72.0_f32;
                    Rect::from_min_size(
                        Pos2::new(
                            pet_center_x - face_u * size.x,
                            head_bottom - size.y * (cutoff / 128.0),
                        ),
                        size,
                    )
                }
                OverviewOfficeRole::Tabby => {
                    let size = Vec2::splat(320.0 * cat_scale);
                    let face_u = 142.0 / FRAME_SIZE as f32;
                    let cutoff = 84.0_f32;
                    Rect::from_min_size(
                        Pos2::new(
                            pet_center_x - face_u * size.x,
                            head_bottom - size.y * (cutoff / 128.0),
                        ),
                        size,
                    )
                }
                OverviewOfficeRole::Custom => {
                    let sz = tex.size_vec2();
                    let aspect = if sz.y > 1.0 { sz.x / sz.y } else { 1.0 };
                    let h = (layout.keyboard.width() * 0.72).clamp(36.0, 96.0);
                    let w = h * aspect;
                    Rect::from_min_size(
                        Pos2::new(pet_center_x - w * 0.5, head_bottom - h * 0.64),
                        Vec2::new(w, h),
                    )
                }
            };
            head_painter.image(
                tex.id(),
                head_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        data.desk_preview
            .paint_overview_devices(&p, layout, settings);
        layout.mouse.left()
    } else {
        let avail_h = (floor_y - top_cap_bottom - 2.0).max(54.0);
        let max_cat_h = (avail_h * 1.02).clamp(56.0, 108.0);
        let cat_h = max_cat_h * (0.66 + 0.34 * scale_t);
        let cat_tex = overview_cat_preview_texture(ui.ctx());
        let aspect = cat_tex
            .as_ref()
            .map(|t| {
                let sz = t.size_vec2();
                if sz.y > 1.0 { sz.x / sz.y } else { 1.0 }
            })
            .unwrap_or(1.0);
        let cat_w = cat_h * aspect;
        let cat_rect = if data.pet_mode == 3 {
            Rect::from_min_size(
                Pos2::new(rect.right() - cat_w * 0.68, floor_y - cat_h + 6.0),
                Vec2::new(cat_w, cat_h),
            )
        } else {
            Rect::from_min_size(
                Pos2::new(rect.right() - cat_w - 14.0, floor_y - cat_h + cat_h * 0.05),
                Vec2::new(cat_w, cat_h),
            )
        };
        if data.pet_mode != 3 {
            let shadow_c = Pos2::new(cat_rect.center().x, floor_y - 3.5);
            p.circle_filled(
                shadow_c,
                (cat_w * 0.28).clamp(12.0, 34.0),
                linear_premul(Color32::from_rgb(36, 52, 48), 0.11),
            );
        }
        if let Some(tex) = cat_tex {
            p.image(
                tex.id(),
                cat_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        cat_rect.left()
    };

    // 4. 非顶栏停靠时的百宝袋形态（嵌入任务栏 / 跟随桌宠 / 自由停留）
    match settings.paw_anchor_mode {
        PawAnchorMode::TopFixed => {}
        PawAnchorMode::Taskbar => {
            let bar = Rect::from_min_max(Pos2::new(rect.left(), floor_y), rect.max);
            let bar_bg = if skin.is_dark {
                linear_premul(Color32::from_rgb(24, 28, 32), 0.88)
            } else {
                linear_premul(Color32::from_rgb(246, 248, 247), 0.88)
            };
            p.rect_filled(bar, 0.0, bar_bg);
            p.line_segment(
                [Pos2::new(bar.left(), bar.top()), Pos2::new(bar.right(), bar.top())],
                Stroke::new(1.0_f32, linear_premul(Color32::WHITE, 0.38)),
            );
            let show_sec = settings.capsule_show_clock && settings.capsule_clock_show_seconds;
            let pill_w = (rect.width() * if show_sec { 0.30 } else { 0.25 }).clamp(
                if show_sec { 112.0 } else { 96.0 },
                if show_sec { 164.0 } else { 140.0 },
            );
            let pill = Rect::from_center_size(
                Pos2::new(bar.center().x, bar.center().y),
                Vec2::new(pill_w, 18.0),
            );
            if skin.is_fluid_cloud {
                let mut fc = crate::ui::island_paint::FluidCloud::new();
                fc.set_opacity_override(
                    (skin.custom_opacity || !skin.uses_backdrop_blur)
                        .then(|| f32::from(skin.surface_glass.a()) / 255.0),
                );
                p.add(fc.build_shaded_shell_mesh(pill, 9.0, 0.0, 1.0, ppp));
            } else {
                paint_top_island_shell(&p, pill, 9.0, &skin, 0.90, 1.0);
            }
            paint_paw_icon(&p, Pos2::new(pill.left() + 12.0, pill.center().y), 0.78, skin.text_primary);
            let t_str = if settings.capsule_show_clock {
                if settings.capsule_clock_show_seconds {
                    now.format("%H:%M:%S").to_string()
                } else {
                    now.format("%H:%M").to_string()
                }
            } else {
                "小兜".to_owned()
            };
            let tg = p.layout_no_wrap(
                t_str,
                tfont(Surface::Capsule, TypeRole::Caption, 1.0),
                skin.text_primary,
            );
            paint_crisp_galley(
                &p,
                Pos2::new(
                    pill.center().x - tg.size().x * 0.5 + 6.0,
                    pill.center().y - tg.size().y * 0.5,
                ),
                tg,
                skin.text_primary,
            );
        }
        PawAnchorMode::BesideCat | PawAnchorMode::FreeStay => {
            let mode_label = if settings.paw_anchor_mode == PawAnchorMode::BesideCat {
                "跟随桌宠"
            } else {
                "自由停留"
            };
            let pill_base = if skin.is_dark {
                Color32::from_rgb(24, 30, 32)
            } else {
                Color32::from_rgb(248, 251, 250)
            };
            let pill_fg = ensure_contrast_over(
                if skin.is_dark {
                    Color32::from_rgb(236, 244, 240)
                } else {
                    Color32::from_rgb(28, 44, 38)
                },
                pill_base,
                4.5,
            );
            let mg = p.layout_no_wrap(
                mode_label.to_owned(),
                sfont_w(TypeRole::Caption, Weight::Medium),
                pill_fg,
            );
            let mode_pill = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.top() + 18.0),
                Vec2::new((mg.size().x + 18.0).min(rect.width() - 24.0), 22.0),
            );
            p.rect_filled(mode_pill, 11.0, linear_premul(pill_base, 0.78));
            let mode_border = mix_rgb(
                Color32::from_rgb(184, 205, 206),
                if skin.is_dark {
                    Color32::from_rgb(90, 112, 108)
                } else {
                    Color32::WHITE
                },
                0.62,
            );
            p.rect_stroke(
                mode_pill,
                11.0,
                Stroke::new(1.0_f32, mode_border),
                StrokeKind::Inside,
            );
            paint_crisp_galley(
                &p,
                mode_pill.center() - mg.size() * 0.5,
                mg,
                pill_fg,
            );

            let paw_c = if settings.paw_anchor_mode == PawAnchorMode::BesideCat {
                Pos2::new(
                    (pet_anchor_left - 18.0).max(rect.left() + 26.0),
                    (floor_y - 24.0).max(rect.top() + 36.0),
                )
            } else {
                Pos2::new(rect.left() + 44.0, rect.top() + 48.0)
            };
            paint_fabric_paw_cushion(&p, paw_c, 26.0, &paw_style, 0.0, false, 1.0);
        }
    }

    // 5. 四角外沿圆角遮罩 + 清晰 1px 不透明内框线
    paint_rounded_corner_mask(ui.painter(), rect, 12.0, pal.card_bg);
    ui.painter().rect_stroke(
        rect,
        12.0,
        Stroke::new(
            1.0_f32,
            if pal.dark {
                pal.border
            } else {
                mix_rgb(pal.card_bg, Color32::from_rgb(130, 152, 146), 0.34)
            },
        ),
        StrokeKind::Inside,
    );
}

fn paint_misty_mountain_wallpaper(painter: &egui::Painter, rect: Rect) {
    // 顶部静谧雾青蓝 -> 山腰柔和云雾 -> 山脚松雾浅灰（3×3 平滑网格插值，彻底消除硬边光斑与竖向断层，让液态玻璃/晴雪磨砂/深空磨砂皆清晰通透）
    let mut sky = egui::Mesh::default();
    let mid_x = rect.left() + rect.width() * 0.36;
    let mid_y = rect.top() + rect.height() * 0.44;
    let c_tl = Color32::from_rgb(184, 205, 206);
    let c_tm = Color32::from_rgb(174, 197, 200);
    let c_tr = Color32::from_rgb(166, 190, 195);
    let c_ml = Color32::from_rgb(212, 225, 223);
    let c_mm = Color32::from_rgb(205, 219, 218);
    let c_mr = Color32::from_rgb(196, 212, 212);
    let c_bl = Color32::from_rgb(176, 196, 193);
    let c_bm = Color32::from_rgb(172, 193, 190);
    let c_br = Color32::from_rgb(166, 188, 186);

    let xs = [rect.left(), mid_x, rect.right()];
    let ys = [rect.top(), mid_y, rect.bottom()];
    let cols = [
        [c_tl, c_tm, c_tr],
        [c_ml, c_mm, c_mr],
        [c_bl, c_bm, c_br],
    ];
    for r in 0..3 {
        for c in 0..3 {
            sky.colored_vertex(Pos2::new(xs[c], ys[r]), cols[r][c]);
        }
    }
    for r in 0..2u32 {
        for c in 0..2u32 {
            let i = r * 3 + c;
            sky.add_triangle(i, i + 1, i + 3);
            sky.add_triangle(i + 1, i + 4, i + 3);
        }
    }
    painter.add(egui::Shape::mesh(sky));

    // 4 层水墨远山轮廓带（每层从山脊渐隐入云雾谷底）
    struct RidgeSpec {
        base_y: f32,
        amp1: f32,
        freq1: f32,
        phase1: f32,
        amp2: f32,
        freq2: f32,
        phase2: f32,
        top_col: Color32,
        bot_col: Color32,
    }
    let layers = [
        RidgeSpec {
            base_y: 0.49,
            amp1: 0.082,
            freq1: 4.8,
            phase1: 0.6,
            amp2: 0.032,
            freq2: 11.2,
            phase2: 1.4,
            top_col: linear_premul(Color32::from_rgb(160, 184, 181), 0.66),
            bot_col: linear_premul(Color32::from_rgb(208, 222, 219), 0.18),
        },
        RidgeSpec {
            base_y: 0.61,
            amp1: 0.092,
            freq1: 5.4,
            phase1: 2.3,
            amp2: 0.038,
            freq2: 12.6,
            phase2: 0.5,
            top_col: linear_premul(Color32::from_rgb(134, 162, 159), 0.76),
            bot_col: linear_premul(Color32::from_rgb(190, 208, 204), 0.28),
        },
        RidgeSpec {
            base_y: 0.73,
            amp1: 0.088,
            freq1: 4.5,
            phase1: 4.1,
            amp2: 0.034,
            freq2: 10.4,
            phase2: 2.8,
            top_col: linear_premul(Color32::from_rgb(108, 138, 135), 0.84),
            bot_col: linear_premul(Color32::from_rgb(160, 184, 180), 0.44),
        },
        RidgeSpec {
            base_y: 0.86,
            amp1: 0.068,
            freq1: 3.9,
            phase1: 1.1,
            amp2: 0.026,
            freq2: 9.2,
            phase2: 4.3,
            top_col: linear_premul(Color32::from_rgb(86, 118, 115), 0.91),
            bot_col: linear_premul(Color32::from_rgb(106, 136, 133), 0.88),
        },
    ];

    const STEPS: usize = 36;
    for layer in &layers {
        let mut mesh = egui::Mesh::default();
        for i in 0..=STEPS {
            let u = i as f32 / STEPS as f32;
            let x = rect.left() + rect.width() * u;
            let ridge_frac = layer.base_y
                - layer.amp1 * (u * layer.freq1 + layer.phase1).sin()
                - layer.amp2 * (u * layer.freq2 + layer.phase2).cos();
            let y = rect.top() + rect.height() * ridge_frac.clamp(0.18, 0.96);
            mesh.colored_vertex(Pos2::new(x, y), layer.top_col);
            mesh.colored_vertex(Pos2::new(x, rect.bottom()), layer.bot_col);
        }
        for i in 0..STEPS as u32 {
            let b = i * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 3, b + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn paint_preview_tiny_lightning(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let top_tri = vec![
        Pos2::new(center.x + r * 0.16, center.y - r * 0.94),
        Pos2::new(center.x - r * 0.54, center.y + r * 0.10),
        Pos2::new(center.x + r * 0.12, center.y + r * 0.10),
    ];
    let bot_tri = vec![
        Pos2::new(center.x - r * 0.16, center.y + r * 0.94),
        Pos2::new(center.x + r * 0.54, center.y - r * 0.10),
        Pos2::new(center.x - r * 0.12, center.y - r * 0.10),
    ];
    painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
}

fn paint_preview_tiny_battery_glyph(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    pct: u8,
    color: Color32,
) {
    let body_w = r * 1.35;
    let body_h = r * 0.86;
    let body = Rect::from_center_size(
        Pos2::new(center.x - r * 0.08, center.y),
        Vec2::new(body_w, body_h),
    );
    painter.rect_stroke(
        body,
        (r * 0.22).max(1.0),
        Stroke::new((r * 0.22).max(1.0_f32), color),
        StrokeKind::Inside,
    );
    let nub = Rect::from_min_size(
        Pos2::new(body.right() + (r * 0.06).max(0.4), center.y - body_h * 0.24),
        Vec2::new((r * 0.20).max(0.9), body_h * 0.48),
    );
    painter.rect_filled(nub, 0.6, color);
    let inner = body.shrink((r * 0.24).max(1.1));
    if inner.width() > 0.5 && inner.height() > 0.5 {
        let fill_w = (inner.width() * (f32::from(pct) / 100.0).clamp(0.12, 1.0)).max(0.8);
        let fill_r = Rect::from_min_size(inner.min, Vec2::new(fill_w, inner.height()));
        painter.rect_filled(fill_r, 0.5, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_overview_island_contents(
    painter: &egui::Painter,
    ctx: &egui::Context,
    cap: Rect,
    model: &PreviewCapsuleModel<'_>,
    slots: &[PreviewSlotLayout],
    dragging: Option<CapsuleWidget>,
    settings: &Settings,
    paw_style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let cp = painter.with_clip_rect(cap.intersect(painter.clip_rect()));
    let cy = cap.center().y;
    let edge_inset = 8.0 * s;
    let orb_sz = (23.5 * s).min(cap.height() - 4.0 * s).max(14.0);
    let orb_c = Pos2::new(cap.left() + edge_inset + orb_sz * 0.5, cy);
    paint_fabric_paw_cushion(&cp, orb_c, orb_sz, paw_style, 0.0, false, 1.0);

    let ring_r = 9.8 * s;
    let ring_d = ring_r * 2.0;
    let base_track_col = if skin.is_dark {
        linear_premul(Color32::WHITE, 0.16)
    } else {
        linear_premul(Color32::BLACK, 0.10)
    };

    for slot in slots {
        let active = capsule_widget_preview_active(slot.widget, settings);
        let alpha = if dragging == Some(slot.widget) || active {
            1.0_f32
        } else {
            0.36_f32
        };
        let ink = linear_scale_alpha(skin.text_primary, alpha);
        let sub_ink = linear_scale_alpha(skin.text_secondary, alpha);
        let track_col = linear_scale_alpha(base_track_col, alpha);
        let visual_w = slot.visual_w.min(slot.slot_rect.width());
        let x = (slot.slot_rect.center().x - visual_w * 0.5).max(slot.slot_rect.left());
        let slot_right = slot.slot_rect.right();

        match slot.widget {
            CapsuleWidget::Battery => {
                let (pct, charging) = model.sys_bat;
                let arc_col =
                    linear_scale_alpha(preview_system_battery_color(pct, charging, skin), alpha);
                let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
                island_paint::paint_progress_ring(
                    &cp,
                    ring_c,
                    9.4 * s,
                    1.85 * s,
                    -FRAC_PI_2,
                    TAU,
                    f32::from(pct) / 100.0,
                    track_col,
                    arc_col,
                    arc_col,
                    0.0,
                );
                if charging {
                    paint_preview_tiny_lightning(&cp, ring_c, 5.4 * s, arc_col);
                } else {
                    paint_preview_tiny_battery_glyph(&cp, ring_c, 5.2 * s, pct, arc_col);
                    if pct < 25 {
                        let pct_g = cp.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            arc_col,
                        );
                        paint_crisp_galley(
                            &cp,
                            Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - pct_g.size().y * 0.5),
                            pct_g,
                            arc_col,
                        );
                    }
                }
            }
            CapsuleWidget::Clock => {
                let (time_slot, _) = measure_preview_clock(&cp, &model.clock, settings, s);
                let tg = cp.layout_no_wrap(
                    model.clock.time_str.clone(),
                    compact_clock_font(s),
                    ink,
                );
                let time_y = if tg.mesh_bounds.is_positive() {
                    cy - tg.mesh_bounds.center().y
                } else {
                    cy - tg.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(x, time_y), tg, ink);

                if model.clock.has_side_block() {
                    let sep_x = x + time_slot + 5.5 * s + 0.5;
                    let sep_col = linear_scale_alpha(linear_premul(skin.text_primary, 0.28), alpha);
                    cp.line_segment(
                        [Pos2::new(sep_x, cy - 8.5 * s), Pos2::new(sep_x, cy + 8.5 * s)],
                        Stroke::new(1.0_f32, sep_col),
                    );
                    let side_x = x + time_slot + 5.5 * s + 1.0 + 5.5 * s;
                    let date_font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s * 1.04);
                    let lunar_font =
                        tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Medium, s * 0.96);
                    match (&model.clock.date_line, &model.clock.lunar_line) {
                        (Some(date_text), Some(lunar_text)) => {
                            let dg = cp.layout_no_wrap(date_text.clone(), date_font, ink);
                            let lg = cp.layout_no_wrap(lunar_text.clone(), lunar_font, sub_ink);
                            let dh = if dg.mesh_bounds.is_positive() {
                                dg.mesh_bounds.height().max(8.0 * s)
                            } else {
                                dg.size().y
                            };
                            let lh = if lg.mesh_bounds.is_positive() {
                                lg.mesh_bounds.height().max(7.5 * s)
                            } else {
                                lg.size().y
                            };
                            let stack_gap = 2.0 * s;
                            let top_y = cy - (dh + stack_gap + lh) * 0.5;
                            let dy = if dg.mesh_bounds.is_positive() {
                                top_y - dg.mesh_bounds.min.y
                            } else {
                                top_y
                            };
                            let ly = if lg.mesh_bounds.is_positive() {
                                top_y + dh + stack_gap - lg.mesh_bounds.min.y
                            } else {
                                top_y + dh + stack_gap
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, dy), dg, ink);
                            paint_crisp_galley(&cp, Pos2::new(side_x, ly), lg, sub_ink);
                        }
                        (Some(date_text), None) => {
                            let dg = cp.layout_no_wrap(date_text.clone(), date_font, ink);
                            let dy = if dg.mesh_bounds.is_positive() {
                                cy - dg.mesh_bounds.center().y
                            } else {
                                cy - dg.size().y * 0.5
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, dy), dg, ink);
                        }
                        (None, Some(lunar_text)) => {
                            let lg = cp.layout_no_wrap(lunar_text.clone(), lunar_font, sub_ink);
                            let ly = if lg.mesh_bounds.is_positive() {
                                cy - lg.mesh_bounds.center().y
                            } else {
                                cy - lg.size().y * 0.5
                            };
                            paint_crisp_galley(&cp, Pos2::new(side_x, ly), lg, sub_ink);
                        }
                        (None, None) => {}
                    }
                }
            }
            CapsuleWidget::Weather => {
                let weather = model.weather;
                let glyph_c = Pos2::new(x + 9.5 * s, cy);
                if alpha < 0.99 {
                    let mut wp = cp.clone();
                    wp.multiply_opacity(alpha);
                    island_paint::paint_weather_illustration(
                        &wp,
                        glyph_c,
                        18.5 * s,
                        weather.wmo_code,
                        weather.is_day,
                        !skin.is_dark,
                    );
                } else {
                    island_paint::paint_weather_illustration(
                        &cp,
                        glyph_c,
                        18.5 * s,
                        weather.wmo_code,
                        weather.is_day,
                        !skin.is_dark,
                    );
                }
                let temp_g = cp.layout_no_wrap(
                    format!("{:.0}°", weather.temp_c),
                    tfont(Surface::Capsule, TypeRole::Headline, s),
                    ink,
                );
                let temp_y = if temp_g.mesh_bounds.is_positive() {
                    cy - temp_g.mesh_bounds.center().y
                } else {
                    cy - temp_g.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(x + 20.5 * s, temp_y), temp_g, ink);
            }
            CapsuleWidget::AiQuota => {
                let mut dx = slot.slot_rect.left();
                for (ri, &ring) in model.ai_rings.iter().enumerate() {
                    if ri > 0 {
                        dx += 4.5 * s;
                    }
                    let ring_c = Pos2::new(dx + 11.0 * s, cy);
                    let ai_track = if ring.critical_low {
                        linear_scale_alpha(
                            linear_premul(ring.arc_col, if skin.is_dark { 0.28 } else { 0.22 }),
                            alpha,
                        )
                    } else {
                        track_col
                    };
                    let draw_frac = if ring.frac > 0.0 && ring.frac < 0.035 {
                        0.0
                    } else {
                        ring.frac
                    };
                    let arc_col = linear_scale_alpha(ring.arc_col, alpha);
                    island_paint::paint_progress_ring(
                        &cp,
                        ring_c,
                        10.0 * s,
                        1.65 * s,
                        -FRAC_PI_2,
                        TAU,
                        draw_frac,
                        ai_track,
                        arc_col,
                        arc_col,
                        0.0,
                    );
                    let _ = paint_pixel_snapped_logo_tinted(
                        &cp,
                        ctx,
                        ring_c,
                        12.0 * s,
                        ring.provider,
                        skin.text_primary,
                        alpha,
                    );
                    dx += 22.0 * s;
                }
            }
            CapsuleWidget::Wireless => {
                if model.wireless.is_empty() {
                    let arc_col = linear_scale_alpha(
                        wireless_tab::wireless_battery_color(Some(85), false, skin),
                        alpha,
                    );
                    let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
                    wireless_tab::paint_battery_ring(
                        &cp,
                        ring_c,
                        ring_r - 0.4 * s,
                        1.85 * s,
                        Some(85),
                        track_col,
                        arc_col,
                    );
                    island_paint::paint_wireless_device_glyph(
                        &cp,
                        ring_c,
                        6.5 * s,
                        BtDeviceKind::Headphones,
                        ink,
                    );
                    if !settings.capsule_wireless_ring_only {
                        let g = cp.layout_no_wrap(
                            "85%".to_owned(),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        paint_crisp_galley(
                            &cp,
                            Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                            g,
                            ink,
                        );
                    }
                } else {
                    let mut dx = x;
                    for (di, dev) in model.wireless.iter().enumerate() {
                        if di > 0 {
                            dx += 5.0 * s;
                        }
                        let pct_opt =
                            preview_wireless_shows_pct(dev, settings.capsule_wireless_ring_only);
                        let pct_g = pct_opt.map(|pct| {
                            cp.layout_no_wrap(
                                format!("{pct}%"),
                                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                ink,
                            )
                        });
                        let item_w = ring_d
                            + 0.5 * s
                            + pct_g.as_ref().map_or(0.0, |g| 2.5 * s + g.size().x);
                        if dx + item_w > slot_right + 1.5 {
                            break;
                        }
                        let raw_arc = wireless_tab::wireless_battery_color(
                            dev.battery,
                            dev.is_receiver_24g,
                            skin,
                        );
                        let arc_col = linear_scale_alpha(raw_arc, alpha);
                        let ring_c = Pos2::new(dx + ring_r + 0.5 * s, cy);
                        wireless_tab::paint_battery_ring(
                            &cp,
                            ring_c,
                            ring_r - 0.4 * s,
                            1.85 * s,
                            dev.battery,
                            track_col,
                            arc_col,
                        );
                        let glyph_col = if dev.battery.is_some_and(|b| b < 20) {
                            arc_col
                        } else {
                            ink
                        };
                        island_paint::paint_wireless_device_glyph(
                            &cp,
                            ring_c,
                            6.5 * s,
                            dev.kind,
                            glyph_col,
                        );
                        if let Some(g) = pct_g {
                            let lbl_col = if dev.battery.is_some_and(|b| b < 20)
                                || dev.charging == Some(true)
                            {
                                arc_col
                            } else {
                                ink
                            };
                            paint_crisp_galley(
                                &cp,
                                Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                                g,
                                lbl_col,
                            );
                        }
                        dx += item_w;
                    }
                }
            }
            CapsuleWidget::Stock => {
                let st = &model.stock;
                let name_col = if st.is_stale_or_closed { sub_ink } else { ink };
                let pct_col = linear_scale_alpha(st.pct_color(skin), alpha);
                let name_g = cp.layout_no_wrap(
                    st.short_name.clone(),
                    tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                    name_col,
                );
                let pct_g = cp.layout_no_wrap(
                    st.pct_text.clone(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    pct_col,
                );
                let name_sz = name_g.size();
                let pct_sz = pct_g.size();
                let name_h = if name_g.mesh_bounds.is_positive() {
                    name_g.mesh_bounds.height().max(9.5 * s)
                } else {
                    name_sz.y
                };
                let pct_h = if pct_g.mesh_bounds.is_positive() {
                    pct_g.mesh_bounds.height().max(8.5 * s)
                } else {
                    pct_sz.y
                };
                let stack_gap = 1.8 * s;
                let top_y = cy - (name_h + stack_gap + pct_h) * 0.5;
                let name_y = if name_g.mesh_bounds.is_positive() {
                    top_y - name_g.mesh_bounds.min.y
                } else {
                    top_y
                };
                let pct_y = if pct_g.mesh_bounds.is_positive() {
                    top_y + name_h + stack_gap - pct_g.mesh_bounds.min.y
                } else {
                    top_y + name_h + stack_gap
                };
                let cx = slot.slot_rect.center().x;
                paint_crisp_galley(
                    &cp,
                    Pos2::new((cx - name_sz.x * 0.5).max(slot.slot_rect.left()), name_y),
                    name_g,
                    name_col,
                );
                paint_crisp_galley(
                    &cp,
                    Pos2::new((cx - pct_sz.x * 0.5).max(slot.slot_rect.left()), pct_y),
                    pct_g,
                    pct_col,
                );
            }
            CapsuleWidget::Focus => {
                let rem = model.focus_secs;
                let accent = ensure_contrast_over(skin.caramel, skin.surface, 4.5);
                let accent_a = linear_scale_alpha(accent, alpha);
                let pill_fill = linear_scale_alpha(
                    linear_premul(skin.caramel, if skin.is_dark { 0.22 } else { 0.14 }),
                    alpha,
                );
                let pill_h = (20.0 * s).min(cap.height() - 6.0).max(14.0);
                let pill = Rect::from_center_size(
                    Pos2::new(slot.slot_rect.center().x, cy),
                    Vec2::new(visual_w, pill_h),
                );
                cp.rect_filled(pill, pill_h * 0.5, pill_fill);
                let dot_c = Pos2::new(pill.left() + 7.0 * s, cy);
                cp.circle_filled(dot_c, 2.6 * s, accent_a);
                let fg = cp.layout_no_wrap(
                    format!("{:02}:{:02}", rem / 60, rem % 60),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    accent_a,
                );
                let fy = if fg.mesh_bounds.is_positive() {
                    cy - fg.mesh_bounds.center().y
                } else {
                    cy - fg.size().y * 0.5
                };
                paint_crisp_galley(&cp, Pos2::new(pill.left() + 12.5 * s, fy), fg, accent_a);
            }
            CapsuleWidget::Music => {
                let accent = ensure_contrast_over(skin.caramel, skin.surface, 3.0);
                let accent_a = linear_scale_alpha(accent, alpha);
                let sz = (18.0 * s).min(cap.height() - 6.0 * s).max(11.0);
                let box_r = Rect::from_center_size(Pos2::new(x + sz * 0.5, cy), Vec2::splat(sz));
                cp.rect_filled(
                    box_r,
                    4.0 * s,
                    linear_scale_alpha(skin.segmented_well, alpha),
                );
                paint_tab_vector_icon(&cp, PawTab::Music, box_r.center(), sz * 0.62, accent_a);
                let bars = if model.media_playing {
                    [6.5_f32, 11.5, 8.5]
                } else {
                    [5.5_f32, 9.5, 7.0]
                };
                for (i, h) in bars.into_iter().enumerate() {
                    let bx = x + sz + 3.8 * s + i as f32 * 3.6 * s;
                    let bar = Rect::from_center_size(
                        Pos2::new(bx, cy),
                        Vec2::new((2.1 * s).max(1.5), (h * s).min(cap.height() - 8.0)),
                    );
                    cp.rect_filled(bar, 1.0 * s, accent_a);
                }
            }
        }
    }
}

/// 概览松绿自定义滑条（细轨道 + 松绿进度 + 纯白圆形手柄，支持点击/拖动/键盘方向键）。
pub(super) fn overview_pine_slider(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    step: i32,
    width: f32,
    pal: &SettingsPalette,
) -> (bool, bool) {
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1) as f32;
    let id = ui.make_persistent_id(id_salt);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(64.0), 24.0), Sense::hover());
    let resp = ui
        .interact(rect, id, Sense::drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            ui.is_enabled(),
            format!("桌宠大小 {}%", *value),
        )
    });

    let pad_x = 8.0_f32;
    let track_l = rect.left() + pad_x;
    let track_r = (rect.right() - pad_x).max(track_l + 8.0);
    let track_w = track_r - track_l;
    let mut changed = false;
    let interacting =
        resp.is_pointer_button_down_on() || resp.dragged() || resp.drag_started();

    if interacting && ui.is_enabled() {
        if resp.drag_started() {
            resp.request_focus();
        }
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_l) / track_w).clamp(0.0, 1.0);
            let raw = min_v as f32 + t * span;
            let s = step.max(1) as f32;
            let snapped = ((raw / s).round() as i32 * step.max(1)).clamp(min_v, max_v);
            if snapped != *value {
                *value = snapped;
                changed = true;
            }
        }
    }
    if resp.has_focus() && ui.is_enabled() {
        if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            let next = (*value - step.max(1)).clamp(min_v, max_v);
            if next != *value {
                *value = next;
                changed = true;
            }
        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            let next = (*value + step.max(1)).clamp(min_v, max_v);
            if next != *value {
                *value = next;
                changed = true;
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let t = ((*value - min_v) as f32 / span).clamp(0.0, 1.0);
        let cy = rect.center().y;
        let thumb_x = track_l + track_w * t;
        let painter = ui.painter();

        let track_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(track_r, cy + 2.0));
        painter.rect_filled(track_rect, 2.0, pal.divider);

        let active_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(thumb_x, cy + 2.0));
        painter.rect_filled(active_rect, 2.0, pal.caramel);

        let r = if interacting {
            7.2
        } else if resp.hovered() {
            6.8
        } else {
            6.3
        };
        painter.circle_filled(
            Pos2::new(thumb_x, cy + 1.0),
            r + 0.5,
            linear_premul(Color32::BLACK, 0.12),
        );
        painter.circle_filled(
            Pos2::new(thumb_x, cy),
            r,
            if pal.dark { Color32::from_rgb(242, 247, 244) } else { Color32::WHITE },
        );
        painter.circle_stroke(
            Pos2::new(thumb_x, cy),
            r,
            Stroke::new(
                if resp.hovered() || interacting || resp.has_focus() { 1.4_f32 } else { 1.0_f32 },
                if resp.hovered() || interacting || resp.has_focus() { pal.caramel } else { pal.input_border },
            ),
        );
    }

    let _ = id;
    (changed, interacting)
}

/// 概览「日常提醒」单行条目：`[图标] 标题` | 居中排布的频率/时间文案 | 松绿开关 | `>` 详情箭头。
#[allow(clippy::too_many_arguments)]
pub(super) fn overview_reminder_row(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    id: impl std::hash::Hash + Copy,
    icon: RowIcon,
    title: &str,
    schedule: &str,
    value: &mut bool,
) -> (bool, egui::Response) {
    let width = ui.available_width().max(120.0);
    let (inner, _) = ui.allocate_exact_size(Vec2::new(width, 45.0), Sense::hover());

    let chev_w = 22.0_f32;
    let sw_w = 46.0_f32;
    let sw_right = inner.right() - chev_w - 4.0;
    let sw_left = (sw_right - sw_w).max(inner.left() + 60.0);

    let left_rect = Rect::from_min_max(inner.min, Pos2::new(sw_left, inner.max.y));
    let sw_rect = Rect::from_min_max(Pos2::new(sw_left, inner.min.y), Pos2::new(sw_right, inner.max.y));
    let chev_rect = Rect::from_min_max(Pos2::new(inner.right() - chev_w, inner.min.y), inner.max);

    let left_resp = ui
        .interact(left_rect, ui.make_persistent_id((id, "detail")), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    left_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));

    let sw_id = ui.make_persistent_id((id, "sw"));
    let sw_raw = ui.interact(sw_rect, sw_id, Sense::click());

    let chev_resp = ui
        .interact(chev_rect, ui.make_persistent_id((id, "chev")), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    chev_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{title}，查看详情"))
    });

    let nav_hovered = left_resp.hovered() || chev_resp.hovered();
    let nav_down = left_resp.is_pointer_button_down_on() || chev_resp.is_pointer_button_down_on();
    let painter = ui.painter();
    if nav_hovered || nav_down {
        painter.rect_filled(
            inner.shrink2(Vec2::new(0.0, 2.0)),
            8.0,
            if nav_down { pal.caramel_soft } else { pal.nav_hover },
        );
    }
    if left_resp.has_focus() || chev_resp.has_focus() {
        painter.rect_stroke(
            inner.shrink2(Vec2::new(0.0, 2.0)),
            8.0,
            Stroke::new(1.8_f32, pal.caramel),
            StrokeKind::Inside,
        );
    }

    let cy = inner.center().y;
    paint_row_icon(painter, icon, Pos2::new(inner.left() + 14.0, cy), 16.0, pal.caramel);

    let title_x = inner.left() + 31.0;
    let sched_col_x = (inner.left() + 110.0).min((sw_left - 48.0).max(title_x + 56.0));
    let title_max_w = (sched_col_x - title_x - 6.0).max(24.0);
    let gt = layout_ellipsized_line(
        painter,
        title,
        sfont_w(TypeRole::Body, Weight::Medium),
        pal.text,
        title_max_w,
    );
    let clip_t = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(title_x - 1.0, inner.top()),
        Pos2::new(sched_col_x - 4.0, inner.bottom()),
    ));
    paint_crisp_galley(&painter.with_clip_rect(clip_t), Pos2::new(title_x, cy - gt.size().y * 0.5), gt, pal.text);

    let sched_max_w = (sw_left - sched_col_x - 6.0).max(16.0);
    if sched_max_w >= 28.0 && !schedule.is_empty() {
        let gs = layout_ellipsized_line(
            painter,
            schedule,
            sfont(TypeRole::Callout),
            pal.muted,
            sched_max_w,
        );
        let clip_s = painter.clip_rect().intersect(Rect::from_min_max(
            Pos2::new(sched_col_x - 1.0, inner.top()),
            Pos2::new(sw_left - 4.0, inner.bottom()),
        ));
        paint_crisp_galley(&painter.with_clip_rect(clip_s), Pos2::new(sched_col_x, cy - gs.size().y * 0.5), gs, pal.muted);
    }

    let sw_label = format!("{title}，开关");
    let toggled = switch_response(ui, sw_raw, sw_rect.center(), sw_id, &sw_label, value, pal.caramel, pal);
    paint_chevron_right(painter, chev_rect.center(), pal.muted);

    (toggled, left_resp.union(chev_resp))
}

fn compact_switch_response(
    ui: &egui::Ui,
    response: egui::Response,
    center: Pos2,
    animation_id: egui::Id,
    label: &str,
    value: &mut bool,
    pal: &SettingsPalette,
) -> bool {
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let rect = Rect::from_center_size(center, Vec2::new(34.0, 19.0));
    let changed = response.clicked() && ui.is_enabled();
    if changed {
        *value = !*value;
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    if ui.is_rect_visible(rect) {
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.2),
                11.5,
                Stroke::new(1.3_f32, pal.caramel),
                StrokeKind::Inside,
            );
        }
        let t = if ui.style().animation_time <= 0.0 {
            if *value { 1.0 } else { 0.0 }
        } else {
            ui.ctx().animate_bool_with_time(animation_id, *value, 0.16)
        };
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        let track = Color32::from_rgb(
            mix(pal.switch_off.r(), pal.caramel.r()),
            mix(pal.switch_off.g(), pal.caramel.g()),
            mix(pal.switch_off.b(), pal.caramel.b()),
        );
        ui.painter().rect_filled(rect, 9.5, track);
        let r = 7.0_f32;
        let x = egui::lerp((rect.left() + 9.5)..=(rect.right() - 9.5), t);
        let cy = rect.center().y;
        ui.painter().circle_filled(Pos2::new(x, cy + 0.7), r + 0.3, Color32::from_black_alpha(32));
        ui.painter().circle_filled(Pos2::new(x, cy), r, Color32::from_rgb(255, 253, 250));
    }
    changed
}

/// 概览「感知与少打扰」响应式紧凑开关条（宽窗 `>= 640px` 为 1×4 单行 `46px`；`280..640px` 为 2×2 `86px`；窄窗 `< 280px` 为 4×1 竖排）。
pub(super) fn overview_toggle_grid_card(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    items: [(&'static str, RowIcon, &str, &mut bool); 4],
) -> [bool; 4] {
    let mut changed = [false; 4];
    let avail_w = ui.available_width().max(120.0);
    let cols = if avail_w >= 640.0 {
        4usize
    } else if avail_w >= 280.0 {
        2usize
    } else {
        1usize
    };
    let row_h = if cols == 4 { 42.0_f32 } else { 41.0_f32 };
    let card_h = match cols {
        4 => 46.0_f32,
        2 => row_h * 2.0 + 4.0,
        _ => row_h * 4.0 + 4.0,
    };
    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    {
        let painter = ui.painter();
        painter.rect_filled(card_rect, 12.0, pal.card_bg);
        painter.rect_stroke(card_rect, 12.0, Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
        match cols {
            4 => {
                let cell_w = card_rect.width() / 4.0;
                for i in 1..4 {
                    let x = card_rect.left() + cell_w * i as f32;
                    painter.line_segment(
                        [
                            Pos2::new(x, card_rect.top() + 10.0),
                            Pos2::new(x, card_rect.bottom() - 10.0),
                        ],
                        Stroke::new(1.0_f32, pal.row_divider),
                    );
                }
            }
            2 => {
                painter.line_segment(
                    [
                        Pos2::new(card_rect.left() + 10.0, card_rect.center().y),
                        Pos2::new(card_rect.right() - 10.0, card_rect.center().y),
                    ],
                    Stroke::new(1.0_f32, pal.row_divider),
                );
                painter.line_segment(
                    [
                        Pos2::new(card_rect.center().x, card_rect.top() + 8.0),
                        Pos2::new(card_rect.center().x, card_rect.bottom() - 8.0),
                    ],
                    Stroke::new(1.0_f32, pal.row_divider),
                );
            }
            _ => {
                for idx in 1..4 {
                    let y = card_rect.top() + 2.0 + row_h * idx as f32;
                    painter.line_segment(
                        [
                            Pos2::new(card_rect.left() + 10.0, y),
                            Pos2::new(card_rect.right() - 10.0, y),
                        ],
                        Stroke::new(1.0_f32, pal.row_divider),
                    );
                }
            }
        }
    }

    match cols {
        4 => {
            let cell_w = card_rect.width() / 4.0;
            for (idx, (id, icon, title, val)) in items.into_iter().enumerate() {
                let cell = Rect::from_min_size(
                    Pos2::new(card_rect.left() + cell_w * idx as f32, card_rect.top() + 2.0),
                    Vec2::new(cell_w, row_h),
                );
                changed[idx] = paint_compact_toggle_cell(ui, pal, cell, id, icon, title, val);
            }
        }
        2 => {
            let cell_w = card_rect.width() * 0.5;
            for (idx, (id, icon, title, val)) in items.into_iter().enumerate() {
                let col = idx % 2;
                let row = idx / 2;
                let cell = Rect::from_min_size(
                    Pos2::new(
                        card_rect.left() + cell_w * col as f32,
                        card_rect.top() + 2.0 + row_h * row as f32,
                    ),
                    Vec2::new(cell_w, row_h),
                );
                changed[idx] = paint_compact_toggle_cell(ui, pal, cell, id, icon, title, val);
            }
        }
        _ => {
            for (idx, (id, icon, title, val)) in items.into_iter().enumerate() {
                let cell = Rect::from_min_size(
                    Pos2::new(card_rect.left(), card_rect.top() + 2.0 + row_h * idx as f32),
                    Vec2::new(card_rect.width(), row_h),
                );
                changed[idx] = paint_compact_toggle_cell(ui, pal, cell, id, icon, title, val);
            }
        }
    }

    changed
}

fn paint_compact_toggle_cell(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    cell: Rect,
    id: &'static str,
    icon: RowIcon,
    title: &str,
    value: &mut bool,
) -> bool {
    let hit = cell.shrink2(Vec2::new(3.0, 2.0));
    let sw_id = ui.make_persistent_id((id, "compact_sw"));
    let resp = ui.interact(hit, sw_id, Sense::click());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(hit, 7.0, linear_scale_alpha(pal.nav_hover, 0.75));
    }

    let cy = cell.center().y;
    paint_row_icon(painter, icon, Pos2::new(cell.left() + 15.0, cy), 14.0, pal.caramel);

    let sw_cx = cell.right() - 24.0;
    let text_left = cell.left() + 27.0;
    let text_right = (sw_cx - 21.0).max(text_left + 12.0);
    let max_w = (text_right - text_left).max(12.0);
    let g = layout_ellipsized_line(painter, title, sfont(TypeRole::Footnote), pal.text, max_w);
    let clip = painter.clip_rect().intersect(Rect::from_min_max(
        Pos2::new(text_left - 1.0, cell.top() + 2.0),
        Pos2::new(text_right, cell.bottom() - 2.0),
    ));
    paint_crisp_galley(&painter.with_clip_rect(clip), Pos2::new(text_left, cy - g.size().y * 0.5), g, pal.text);

    compact_switch_response(ui, resp, Pos2::new(sw_cx, cy), sw_id, title, value, pal)
}

/// 概览与外观「百宝袋显示」响应式图标对勾芯片条（宽窗 `>= 640px` 为 1×8 单行 `48px`，窄窗回落 2×4 `85px`；点击启停、拖动排序与顶部大屏实时联动）。
pub(super) fn render_overview_capsule_chips_grid(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) -> Option<SettingGroup> {
    enum ChipMode {
        Toggle(bool),
        NeedsSetup(SettingGroup),
        Auto,
    }

    struct ChipSpec {
        widget: CapsuleWidget,
        icon: RowIcon,
        label: &'static str,
        a11y_label: &'static str,
        mode: ChipMode,
    }

    let order = settings.effective_capsule_order();
    let specs: Vec<ChipSpec> = order
        .iter()
        .map(|&widget| match widget {
            CapsuleWidget::Battery => ChipSpec {
                widget,
                icon: RowIcon::Battery,
                label: "本机电量",
                a11y_label: "本机电量",
                mode: ChipMode::Toggle(settings.capsule_show_battery),
            },
            CapsuleWidget::Clock => ChipSpec {
                widget,
                icon: RowIcon::Clock,
                label: "时间",
                a11y_label: "时间",
                mode: ChipMode::Toggle(settings.capsule_show_clock),
            },
            CapsuleWidget::Weather => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Weather),
                label: "天气",
                a11y_label: "天气",
                mode: if !settings.weather_enabled {
                    ChipMode::NeedsSetup(SettingGroup::Weather)
                } else {
                    ChipMode::Toggle(settings.capsule_show_weather)
                },
            },
            CapsuleWidget::AiQuota => ChipSpec {
                widget,
                icon: RowIcon::AiSpark,
                label: "AI 额度",
                a11y_label: "AI 额度",
                mode: if !settings.ai_quota.enabled || settings.ai_quota.enabled_accounts().is_empty()
                {
                    ChipMode::NeedsSetup(SettingGroup::Ai)
                } else {
                    ChipMode::Toggle(settings.capsule_show_ai_quota)
                },
            },
            CapsuleWidget::Wireless => ChipSpec {
                widget,
                icon: RowIcon::Wireless,
                label: "无线电量",
                a11y_label: "无线电量",
                mode: ChipMode::Toggle(settings.capsule_show_wireless),
            },
            CapsuleWidget::Music => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Music),
                label: "音乐",
                a11y_label: "音乐",
                mode: ChipMode::Toggle(settings.paw_music_bar_mode != PawMusicBarMode::Hidden),
            },
            CapsuleWidget::Stock => ChipSpec {
                widget,
                icon: RowIcon::TrendUp,
                label: "股市",
                a11y_label: "股市",
                mode: if !settings.stock_watch.enabled || settings.stock_watch.pinned.is_none() {
                    ChipMode::NeedsSetup(SettingGroup::StockWatch)
                } else {
                    ChipMode::Toggle(settings.capsule_show_stock)
                },
            },
            CapsuleWidget::Focus => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Focus),
                label: "专注",
                a11y_label: "专注（自动）",
                mode: ChipMode::Auto,
            },
        })
        .collect();

    let mut jump: Option<SettingGroup> = None;
    let avail_w = ui.available_width().max(120.0);
    let cols = if avail_w >= 640.0 { 8usize } else { 4usize };
    let pad_x = if cols == 8 { 6.0_f32 } else { 8.0_f32 };
    let pad_y = 9.0_f32;
    let col_gap = if cols == 8 { 4.0_f32 } else { 5.0_f32 };
    let row_gap = 7.0_f32;
    let chip_h = 30.0_f32;
    let rows_count = specs.len().div_ceil(cols).max(1);
    let card_h = pad_y * 2.0
        + chip_h * rows_count as f32
        + row_gap * rows_count.saturating_sub(1) as f32;

    let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    ui.painter().rect_filled(card_rect, 12.0, pal.card_bg);
    ui.painter().rect_stroke(card_rect, 12.0, Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);

    let inner_w = (card_rect.width() - pad_x * 2.0 - col_gap * (cols.saturating_sub(1) as f32))
        .max(80.0);
    let col_w = (inner_w / cols as f32).floor().max(24.0);

    let drag_id = egui::Id::new("pawkit_overview_chip_cap_drag");
    let mut dragging: Option<CapsuleWidget> = ui
        .ctx()
        .data(|d| d.get_temp::<Option<CapsuleWidget>>(drag_id))
        .flatten();
    if !ui.input(|i| i.pointer.any_down()) {
        dragging = None;
    }

    let mut chip_rects: Vec<(CapsuleWidget, Rect)> = Vec::with_capacity(specs.len());
    for (idx, chip) in specs.iter().enumerate() {
        let r_idx = idx / cols;
        let c_idx = idx % cols;
        let x = card_rect.left() + pad_x + c_idx as f32 * (col_w + col_gap);
        let y = card_rect.top() + pad_y + r_idx as f32 * (chip_h + row_gap);
        let w = if c_idx + 1 == cols {
            (card_rect.right() - pad_x - x).max(col_w)
        } else {
            col_w
        };
        chip_rects.push((chip.widget, Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, chip_h))));
    }

    for (chip, &(_, rect)) in specs.iter().zip(chip_rects.iter()) {
        let (active, clickable) = match chip.mode {
            ChipMode::Toggle(on) => (on, true),
            ChipMode::NeedsSetup(_) => (false, true),
            ChipMode::Auto => (true, false),
        };
        let resp = ui.interact(
            rect,
            ui.make_persistent_id(("ov_cap_chip", chip.widget)),
            Sense::click_and_drag(),
        );
        let drag_dist = ui
            .input(|i| {
                i.pointer
                    .press_origin()
                    .zip(i.pointer.interact_pos())
                    .map(|(a, b)| a.distance(b))
            })
            .unwrap_or(0.0);
        if resp.dragged() && drag_dist >= 5.0 {
            dragging = Some(chip.widget);
        }
        let is_dragged = dragging == Some(chip.widget);
        let resp = resp.on_hover_cursor(if is_dragged {
            egui::CursorIcon::Grabbing
        } else if clickable {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Grab
        });
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                clickable,
                active,
                chip.a11y_label,
            )
        });

        let painter = ui.painter();
        let fill = if is_dragged {
            pal.caramel_soft
        } else if active {
            if resp.hovered() && clickable {
                pal.caramel_soft
            } else {
                pal.selected_pill
            }
        } else if resp.hovered() && clickable {
            pal.control_hover
        } else {
            pal.subtle_bg
        };
        let stroke = if is_dragged || resp.has_focus() {
            Stroke::new(1.5_f32, pal.caramel)
        } else if active {
            Stroke::new(1.0_f32, pal.selected_pill_border)
        } else {
            Stroke::new(1.0_f32, pal.divider)
        };
        painter.rect_filled(rect, 9.0, fill);
        painter.rect_stroke(rect, 9.0, stroke, StrokeKind::Inside);

        let cy = rect.center().y;
        let icon_col = if active || is_dragged {
            pal.caramel
        } else {
            pal.muted
        };
        let (icon_offset, icon_sz, text_offset, right_active_reserve) = if cols == 8 {
            (9.5_f32, 11.0_f32, 17.0_f32, 12.0_f32)
        } else {
            (11.5_f32, 12.5_f32, 21.0_f32, 15.0_f32)
        };
        paint_row_icon(
            painter,
            chip.icon,
            Pos2::new(rect.left() + icon_offset, cy),
            icon_sz,
            icon_col,
        );

        let right_reserve = if active { right_active_reserve } else { 4.0 };
        let text_left = rect.left() + text_offset;
        let text_right = (rect.right() - right_reserve).max(text_left + 8.0);
        let max_text_w = (text_right - text_left).max(8.0);
        let text_col = if active || is_dragged {
            pal.text
        } else {
            pal.muted
        };
        let g = layout_ellipsized_line(
            painter,
            chip.label,
            sfont_w(
                TypeRole::Caption,
                if active || is_dragged {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
            ),
            text_col,
            max_text_w,
        );
        let clip = painter.clip_rect().intersect(Rect::from_min_max(
            Pos2::new(text_left - 1.0, rect.top() + 2.0),
            Pos2::new(text_right, rect.bottom() - 2.0),
        ));
        paint_crisp_galley(
            &painter.with_clip_rect(clip),
            Pos2::new(text_left, cy - g.size().y * 0.5),
            g,
            text_col,
        );

        if active {
            let ck_offset = if cols == 8 { 7.0 } else { 8.5 };
            let ck = Pos2::new(rect.right() - ck_offset, cy);
            let st = Stroke::new(1.35_f32, pal.caramel);
            painter.line_segment([ck + Vec2::new(-2.6, 0.2), ck + Vec2::new(-0.7, 2.1)], st);
            painter.line_segment([ck + Vec2::new(-0.7, 2.1), ck + Vec2::new(2.6, -1.9)], st);
        }

        if resp.clicked() && dragging.is_none() {
            match chip.mode {
                ChipMode::Toggle(on) => {
                    match chip.widget {
                        CapsuleWidget::Clock => settings.capsule_show_clock = !on,
                        CapsuleWidget::Battery => settings.capsule_show_battery = !on,
                        CapsuleWidget::Weather => settings.capsule_show_weather = !on,
                        CapsuleWidget::AiQuota => settings.capsule_show_ai_quota = !on,
                        CapsuleWidget::Wireless => settings.capsule_show_wireless = !on,
                        CapsuleWidget::Music => {
                            settings.paw_music_bar_mode = if on {
                                PawMusicBarMode::Hidden
                            } else {
                                PawMusicBarMode::LyricOrTitle
                            };
                        }
                        CapsuleWidget::Stock => settings.capsule_show_stock = !on,
                        CapsuleWidget::Focus => {}
                    }
                    flags.settings_changed = true;
                }
                ChipMode::NeedsSetup(target) => {
                    jump = Some(target);
                }
                ChipMode::Auto => {}
            }
        }
    }

    if let Some(drag_w) = dragging {
        if let Some(ptr) = ui.input(|i| i.pointer.interact_pos()) {
            if let Some((target_idx, _)) = chip_rects.iter().enumerate().min_by(|(_, (_, a)), (_, (_, b))| {
                a.center()
                    .distance_sq(ptr)
                    .total_cmp(&b.center().distance_sq(ptr))
            }) {
                let mut next = settings.effective_capsule_order();
                if let Some(cur_idx) = next.iter().position(|&w| w == drag_w) {
                    if cur_idx != target_idx && target_idx < next.len() {
                        let moved = next.remove(cur_idx);
                        next.insert(target_idx, moved);
                        settings.capsule_order = next;
                        flags.settings_changed = true;
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));

    jump
}
