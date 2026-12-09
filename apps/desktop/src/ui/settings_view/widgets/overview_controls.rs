//! 概览页分区标题、KPI 状态条、松绿滑条、提醒行、紧凑开关网格与胶囊快捷芯片。

use super::super::navigation::SettingGroup;
use super::super::SettingsSyncFlags;
use super::v2_rows::{paint_chevron_right, paint_row_icon, RowIcon};
use super::v3_expand::layout_ellipsized_line;
use crate::config::{CapsuleWidget, PawMusicBarMode, PawTab, Settings};
use crate::ui::i18n::{active_locale, l_loc};
use crate::ui::theme::{
    linear_premul, linear_scale_alpha, paint_crisp_galley, sfont, sfont_w, switch_response,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

/// 胶囊 8 项快捷开关标签（概览与「百宝袋与胶囊」一级页共用）。
/// 点击前置条件缺失项返回对应需前往配置的 `SettingGroup`。
#[allow(dead_code)]
pub(in crate::ui::settings_view) fn render_capsule_quick_chips(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    settings: &mut Settings,
    flags: &mut SettingsSyncFlags,
) -> Option<SettingGroup> {
    let loc = active_locale(ui.ctx());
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
                CapsuleWidget::Clock => (
                    l_loc(loc, "时间", "Clock"),
                    ChipState::Toggleable(settings.capsule_show_clock),
                ),
                CapsuleWidget::Battery => (
                    l_loc(loc, "本机电量", "Battery"),
                    ChipState::Toggleable(settings.capsule_show_battery),
                ),
                CapsuleWidget::Weather => {
                    if !settings.weather_enabled {
                        (
                            l_loc(loc, "天气", "Weather"),
                            ChipState::NeedsSetup(
                                l_loc(loc, "先开启天气", "Enable first"),
                                SettingGroup::Weather,
                            ),
                        )
                    } else {
                        (
                            l_loc(loc, "天气", "Weather"),
                            ChipState::Toggleable(settings.capsule_show_weather),
                        )
                    }
                }
                CapsuleWidget::AiQuota => {
                    if !settings.ai_quota.enabled || settings.ai_quota.enabled_accounts().is_empty()
                    {
                        (
                            l_loc(loc, "AI 额度", "AI Quota"),
                            ChipState::NeedsSetup(
                                l_loc(loc, "先连账号", "Connect"),
                                SettingGroup::Ai,
                            ),
                        )
                    } else {
                        (
                            l_loc(loc, "AI 额度", "AI Quota"),
                            ChipState::Toggleable(settings.capsule_show_ai_quota),
                        )
                    }
                }
                CapsuleWidget::Wireless => (
                    l_loc(loc, "无线电量", "Wireless"),
                    ChipState::Toggleable(settings.capsule_show_wireless),
                ),
                CapsuleWidget::Music => (
                    l_loc(loc, "音乐", "Music"),
                    ChipState::Toggleable(settings.paw_music_bar_mode != PawMusicBarMode::Hidden),
                ),
                CapsuleWidget::Stock => {
                    if !settings.stock_watch.enabled || settings.stock_watch.pinned.is_none() {
                        (
                            l_loc(loc, "股市", "Markets"),
                            ChipState::NeedsSetup(
                                l_loc(loc, "先选标的", "Pick symbol"),
                                SettingGroup::StockWatch,
                            ),
                        )
                    } else {
                        (
                            l_loc(loc, "股市", "Markets"),
                            ChipState::Toggleable(settings.capsule_show_stock),
                        )
                    }
                }
                CapsuleWidget::Perf => (
                    l_loc(loc, "性能", "Perf"),
                    ChipState::Toggleable(!settings.capsule_perf_metrics.is_empty()),
                ),
                CapsuleWidget::Focus => (
                    l_loc(loc, "专注", "Focus"),
                    ChipState::AutoOnly(l_loc(loc, "计时时自动", "Auto on timer")),
                ),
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
                            CapsuleWidget::Perf => {
                                if on {
                                    settings.capsule_perf_metrics.clear();
                                } else {
                                    settings.capsule_perf_metrics =
                                        vec![crate::assist::PerfMetricKind::Cpu];
                                }
                            }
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


/// 概览分区标题（深墨粗体左标题 + 可选右侧松绿跳转链接）。
pub(in crate::ui::settings_view) fn overview_section_header(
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

pub(in crate::ui::settings_view) struct OverviewKpiItem<'a> {
    pub id: &'static str,
    pub icon: RowIcon,
    pub label: &'a str,
    pub value: &'a str,
    pub accent: Color32,
}

/// 概览顶部统一 4 列状态条卡（单张暖瓷圆角卡片，内部由细竖线均分为 4 个可点击状态格，窄屏自动切为 2×2）。
pub(in crate::ui::settings_view) fn overview_kpi_strip_card(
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
    let loc = active_locale(ui.ctx());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            if loc.is_english() {
                format!("{}, {}", item.label, item.value)
            } else {
                format!("{}，{}", item.label, item.value)
            },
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


/// 概览松绿自定义滑条（细轨道 + 松绿进度 + 纯白圆形手柄，支持点击/拖动/键盘方向键）。
pub(in crate::ui::settings_view) fn overview_pine_slider(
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
    let loc = active_locale(ui.ctx());
    let cur_val = *value;
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            ui.is_enabled(),
            if loc.is_english() {
                format!("Value {cur_val}%")
            } else {
                format!("桌宠大小 {cur_val}%")
            },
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
pub(in crate::ui::settings_view) fn overview_reminder_row(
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

    let loc = active_locale(ui.ctx());
    let chev_resp = ui
        .interact(chev_rect, ui.make_persistent_id((id, "chev")), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    chev_resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            if loc.is_english() {
                format!("{title}, details")
            } else {
                format!("{title}，查看详情")
            },
        )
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

    let sw_label = if loc.is_english() {
        format!("{title}, toggle")
    } else {
        format!("{title}，开关")
    };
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
    let knob = Color32::from_rgb(255, 253, 250);
    crate::ui::theme::controls::paint_toggle_switch(
        ui,
        rect,
        &response,
        animation_id,
        *value,
        false,
        crate::ui::theme::controls::ToggleSwitchStyle {
            track_off: pal.switch_off,
            track_on: pal.caramel,
            knob_off: knob,
            knob_on: knob,
            knob_radius: 7.0,
            pressed_knob_radius: 7.0,
            knob_shadow_alpha: 32,
            hover_lighten: 0.0,
            focus_ring_color: Some(pal.caramel),
        },
    );
    changed
}

/// 概览「感知与少打扰」响应式紧凑开关条（宽窗 `>= 640px` 为 1×4 单行 `46px`；`280..640px` 为 2×2 `86px`；窄窗 `< 280px` 为 4×1 竖排）。
pub(in crate::ui::settings_view) fn overview_toggle_grid_card(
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
pub(in crate::ui::settings_view) fn render_overview_capsule_chips_grid(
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

    let loc = active_locale(ui.ctx());
    let order = settings.effective_capsule_order();
    let specs: Vec<ChipSpec> = order
        .iter()
        .map(|&widget| match widget {
            CapsuleWidget::Battery => ChipSpec {
                widget,
                icon: RowIcon::Battery,
                label: l_loc(loc, "本机电量", "Battery"),
                a11y_label: l_loc(loc, "本机电量", "Battery"),
                mode: ChipMode::Toggle(settings.capsule_show_battery),
            },
            CapsuleWidget::Clock => ChipSpec {
                widget,
                icon: RowIcon::Clock,
                label: l_loc(loc, "时间", "Clock"),
                a11y_label: l_loc(loc, "时间", "Clock"),
                mode: ChipMode::Toggle(settings.capsule_show_clock),
            },
            CapsuleWidget::Weather => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Weather),
                label: l_loc(loc, "天气", "Weather"),
                a11y_label: l_loc(loc, "天气", "Weather"),
                mode: if !settings.weather_enabled {
                    ChipMode::NeedsSetup(SettingGroup::Weather)
                } else {
                    ChipMode::Toggle(settings.capsule_show_weather)
                },
            },
            CapsuleWidget::AiQuota => ChipSpec {
                widget,
                icon: RowIcon::AiSpark,
                label: l_loc(loc, "AI 额度", "AI Quota"),
                a11y_label: l_loc(loc, "AI 额度", "AI Quota"),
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
                label: l_loc(loc, "无线电量", "Wireless"),
                a11y_label: l_loc(loc, "无线电量", "Wireless"),
                mode: ChipMode::Toggle(settings.capsule_show_wireless),
            },
            CapsuleWidget::Music => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Music),
                label: l_loc(loc, "音乐", "Music"),
                a11y_label: l_loc(loc, "音乐", "Music"),
                mode: ChipMode::Toggle(settings.paw_music_bar_mode != PawMusicBarMode::Hidden),
            },
            CapsuleWidget::Stock => ChipSpec {
                widget,
                icon: RowIcon::TrendUp,
                label: l_loc(loc, "股市", "Markets"),
                a11y_label: l_loc(loc, "股市", "Markets"),
                mode: if !settings.stock_watch.enabled || settings.stock_watch.pinned.is_none() {
                    ChipMode::NeedsSetup(SettingGroup::StockWatch)
                } else {
                    ChipMode::Toggle(settings.capsule_show_stock)
                },
            },
            CapsuleWidget::Perf => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Perf),
                label: l_loc(loc, "性能", "Perf"),
                a11y_label: l_loc(loc, "系统性能", "System Performance"),
                mode: ChipMode::Toggle(!settings.capsule_perf_metrics.is_empty()),
            },
            CapsuleWidget::Focus => ChipSpec {
                widget,
                icon: RowIcon::Tab(PawTab::Focus),
                label: l_loc(loc, "专注", "Focus"),
                a11y_label: l_loc(loc, "专注（自动）", "Focus (Auto)"),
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
                        CapsuleWidget::Perf => {
                            if on {
                                settings.capsule_perf_metrics.clear();
                            } else {
                                settings.capsule_perf_metrics =
                                    vec![crate::assist::PerfMetricKind::Cpu];
                            }
                        }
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
