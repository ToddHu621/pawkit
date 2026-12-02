//! 子工具 ④：iOS 小组件风格纪念日 / 倒数日（卡片列表 + 内嵌圆角表单 + 胶囊倒数药丸）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::tab_helpers::text_edit_wants_focus;
use super::super::*;
use super::capsule::{truncate_capsule_label, CapsuleToolboxPill, CapsuleToolboxTone};
use super::icons::{paint_anniversary_app_icon, paint_toolbox_app_icon};
use super::ios_ui::{
    ios_group_fill, ios_mini_switch, ios_well_fill, paint_ios_group_card, toolbox_action_chip,
    toolbox_pill_btn, IOS_BLUE, IOS_GREEN, IOS_RED,
};
use super::registry::ToolboxToolModule;
use super::ToolboxUiState;
use crate::assist::toolbox_data::{
    parse_flexible_date, AnniversaryItem, AnniversaryKind, ToolboxTool,
};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::{DateTime, Local, NaiveDate};

/// 纪念日内联新增/编辑表单草稿。
#[derive(Clone, Debug, Default)]
pub struct AnniversaryDraft {
    pub editing_id: Option<String>,
    pub title: String,
    pub date: String,
    pub repeat_yearly: bool,
    pub kind: AnniversaryKind,
    pub error: Option<String>,
}

pub(super) struct AnniversaryTool;

impl ToolboxToolModule for AnniversaryTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Anniversary
    }

    fn header_title(&self, state: &ToolboxUiState) -> &'static str {
        if let Some(draft) = &state.anniversary_composer {
            if draft.editing_id.is_some() {
                "编辑纪念日"
            } else {
                "新增纪念日"
            }
        } else {
            "纪念日"
        }
    }

    fn has_active_submode(&self, state: &ToolboxUiState) -> bool {
        state.anniversary_composer.is_some()
    }

    fn step_back(&self, state: &mut ToolboxUiState) -> bool {
        if state.anniversary_composer.is_some() {
            state.anniversary_composer = None;
            state.focus_anniversary_title_once = false;
            true
        } else {
            false
        }
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.anniversary_composer = None;
        state.focus_anniversary_title_once = false;
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_anniversary_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        _out: &mut PawFrameOutput,
    ) -> bool {
        render_toolbox_anniversaries(state, ui, body.now.date_naive(), accent, skin, s)
    }

    fn capsule_priority(&self) -> u8 {
        40
    }

    fn capsule_pill(
        &self,
        state: &ToolboxUiState,
        now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        if !state.store.anniversary_show_in_capsule {
            return None;
        }
        let today = now.date_naive();
        let (item, calc) = state
            .store
            .sorted_anniversary_indices(today)
            .into_iter()
            .find_map(|idx| {
                let item = &state.store.anniversaries[idx];
                let calc = item.compute(today)?;
                Some((item, calc))
            })?;
        let short_title = truncate_capsule_label(&item.title, 8);
        let day_part = if calc.is_today {
            "今天".to_string()
        } else if calc.days_until_next > 0 {
            format!("{}天", calc.days_until_next)
        } else {
            format!("已{}天", (-calc.days_until_next).max(1))
        };
        let text = if short_title.is_empty() {
            day_part
        } else {
            format!("{short_title} {day_part}")
        };
        Some(CapsuleToolboxPill {
            tool: ToolboxTool::Anniversary,
            text,
            tone: CapsuleToolboxTone::Custom(item.kind.accent_rgb()),
        })
    }

    fn paint_capsule_glyph(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        color: Color32,
        s: f32,
    ) {
        let cal = Rect::from_center_size(
            Pos2::new(center.x, center.y + 0.4 * s),
            Vec2::new(size * 0.84, size * 0.76),
        );
        painter.rect_stroke(
            cal,
            1.9 * s,
            Stroke::new((1.05 * s).max(0.95), color),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                Pos2::new(cal.left() + 0.8 * s, cal.top() + 2.5 * s),
                Pos2::new(cal.right() - 0.8 * s, cal.top() + 2.5 * s),
            ],
            Stroke::new((0.95 * s).max(0.85), color),
        );
        let pin_st = Stroke::new((1.05 * s).max(0.95), color);
        painter.line_segment(
            [
                Pos2::new(center.x - 2.1 * s, cal.top() - 1.05 * s),
                Pos2::new(center.x - 2.1 * s, cal.top() + 0.95 * s),
            ],
            pin_st,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + 2.1 * s, cal.top() - 1.05 * s),
                Pos2::new(center.x + 2.1 * s, cal.top() + 0.95 * s),
            ],
            pin_st,
        );
        painter.circle_filled(
            Pos2::new(center.x, cal.bottom() - 2.6 * s),
            (1.1 * s).max(0.9),
            color,
        );
    }
}

fn render_toolbox_anniversaries(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    today: NaiveDate,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> bool {
    let mut editing_text = false;

    // 内联新建/编辑表单（包裹在 iOS 内嵌分组卡片内）
    if state.anniversary_composer.is_some() {
        let form_r = ui.available_rect_before_wrap();
        paint_ios_group_card(ui.painter(), form_r, 12.0 * s, skin, s);
        let form_in = form_r.shrink2(Vec2::new(10.0 * s, 7.0 * s));

        let focus_title_once = std::mem::take(&mut state.focus_anniversary_title_once);
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let mut commit_item: Option<AnniversaryItem> = None;
        let mut cancel = false;
        if let Some(draft) = state.anniversary_composer.as_mut() {
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(form_in), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0 * s;

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * s;
                    let total_w = ui.available_width();
                    let name_w = (total_w * 0.57).max(110.0 * s);
                    let date_w = (total_w - name_w - 6.0 * s).max(88.0 * s);
                    let ptr_click = ui.input(|i| {
                        i.pointer.primary_pressed() || i.pointer.primary_clicked()
                    });

                    let (nr, _) =
                        ui.allocate_exact_size(Vec2::new(name_w, 24.0 * s), Sense::hover());
                    ui.painter().rect_filled(nr, 7.5 * s, ios_well_fill(skin));
                    let r1 = ui
                        .allocate_new_ui(
                            egui::UiBuilder::new()
                                .max_rect(nr.shrink2(Vec2::new(7.0 * s, 3.0 * s))),
                            |ui| {
                                ui.add_sized(
                                    ui.available_size(),
                                    egui::TextEdit::singleline(&mut draft.title)
                                        .id_salt("paw_anniv_title")
                                        .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                        .text_color(skin.text_primary)
                                        .hint_text("纪念日名称，如 进宝回家日")
                                        .frame(false),
                                )
                            },
                        )
                        .inner;
                    if focus_title_once || (ptr_click && ui.rect_contains_pointer(nr)) {
                        r1.request_focus();
                        editing_text = true;
                    }
                    let r1_focused = text_edit_wants_focus(&r1);
                    ui.painter().rect_stroke(
                        nr,
                        7.5 * s,
                        Stroke::new(
                            if r1_focused { 1.2_f32 } else { 0.75_f32 },
                            if r1_focused { IOS_BLUE } else { skin.hairline },
                        ),
                        StrokeKind::Inside,
                    );

                    let (dr, _) =
                        ui.allocate_exact_size(Vec2::new(date_w, 24.0 * s), Sense::hover());
                    ui.painter().rect_filled(dr, 7.5 * s, ios_well_fill(skin));
                    let r2 = ui
                        .allocate_new_ui(
                            egui::UiBuilder::new()
                                .max_rect(dr.shrink2(Vec2::new(7.0 * s, 3.0 * s))),
                            |ui| {
                                ui.add_sized(
                                    ui.available_size(),
                                    egui::TextEdit::singleline(&mut draft.date)
                                        .id_salt("paw_anniv_date")
                                        .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                        .text_color(skin.text_primary)
                                        .hint_text("YYYY-MM-DD")
                                        .frame(false),
                                )
                            },
                        )
                        .inner;
                    if ptr_click && ui.rect_contains_pointer(dr) {
                        r2.request_focus();
                        editing_text = true;
                    }
                    let r2_focused = text_edit_wants_focus(&r2);
                    ui.painter().rect_stroke(
                        dr,
                        7.5 * s,
                        Stroke::new(
                            if r2_focused { 1.2_f32 } else { 0.75_f32 },
                            if r2_focused { IOS_BLUE } else { skin.hairline },
                        ),
                        StrokeKind::Inside,
                    );

                    if r1_focused || r2_focused || (ime_active && (r1_focused || r2_focused)) {
                        editing_text = true;
                    }
                    if r1.changed() || r2.changed() {
                        draft.error = None;
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0 * s, 4.0 * s);
                    for kind in AnniversaryKind::ALL {
                        let [kr, kg, kb] = kind.accent_rgb();
                        let kc = Color32::from_rgb(kr, kg, kb);
                        if toolbox_pill_btn(
                            ui,
                            kind.label(),
                            draft.kind == kind,
                            Some(kc),
                            kc,
                            skin,
                            s,
                        )
                        .clicked()
                        {
                            draft.kind = kind;
                        }
                    }
                });

                let cur_repeat = draft.repeat_yearly;
                let mut toggle_repeat = false;
                let mut save_clicked = false;
                split_row(
                    ui,
                    22.0 * s,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        if ios_mini_switch(
                            ui,
                            "anniv_repeat_sw",
                            cur_repeat,
                            IOS_GREEN,
                            "每年循环周年",
                            skin,
                            s,
                        )
                        .clicked()
                        {
                            toggle_repeat = true;
                        }
                        let rep_lbl = if cur_repeat {
                            "每年循环周年"
                        } else {
                            "单次倒数 / 累计"
                        };
                        let gr = ui.painter().layout_no_wrap(
                            rep_lbl.to_string(),
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            skin.text_secondary,
                        );
                        let (rr, _) = ui.allocate_exact_size(
                            Vec2::new(gr.size().x, 22.0 * s),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(rr.left(), rr.center().y - gr.mesh_bounds.center().y),
                            gr,
                            skin.text_secondary,
                        );
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0 * s;
                        if toolbox_action_chip(ui, "保存", true, IOS_BLUE, skin, s).clicked() {
                            save_clicked = true;
                        }
                        if toolbox_action_chip(ui, "取消", false, accent, skin, s).clicked() {
                            cancel = true;
                        }
                    },
                );
                if toggle_repeat {
                    draft.repeat_yearly = !draft.repeat_yearly;
                }
                if save_clicked {
                    if draft.title.trim().is_empty() {
                        draft.error = Some("请先填写纪念日名称".into());
                    } else if parse_flexible_date(&draft.date).is_none() {
                        draft.error = Some("日期格式需为 YYYY-MM-DD（如 2024-08-15）".into());
                    } else {
                        commit_item = Some(AnniversaryItem {
                            id: draft.editing_id.clone().unwrap_or_default(),
                            title: draft.title.trim().to_string(),
                            date: draft.date.trim().to_string(),
                            repeat_yearly: draft.repeat_yearly,
                            kind: draft.kind,
                            pinned: false,
                            note: String::new(),
                        });
                    }
                }

                if let Some(err) = &draft.error {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        err,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        IOS_RED,
                        ui.available_width(),
                    );
                    let (er, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    paint_crisp_galley(ui.painter(), er.min, g, IOS_RED);
                }
            });
        }

        if let Some(mut item) = commit_item {
            if let Some(existing) = state.store.anniversaries.iter().find(|a| a.id == item.id) {
                item.pinned = existing.pinned;
            }
            if state.store.add_anniversary(item).is_ok() {
                state.anniversary_composer = None;
                state.mark_dirty_now(true);
            }
        } else if cancel {
            state.anniversary_composer = None;
        }
        return editing_text;
    }

    // 纪念日列表
    let ordered = state.store.sorted_anniversary_indices(today);
    if ordered.is_empty() {
        let r = ui.available_rect_before_wrap();
        paint_ios_group_card(ui.painter(), r, 12.0 * s, skin, s);
        let mut open_composer_empty = false;
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(egui::Layout::top_down(egui::Align::Center)),
            |ui| {
                ui.add_space(((r.height() - 62.0 * s) * 0.5).max(8.0 * s));
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(26.0 * s), Sense::hover());
                paint_toolbox_app_icon(
                    ui.painter(),
                    ir,
                    ToolboxTool::Anniversary,
                    skin,
                    false,
                    false,
                    s,
                );
                ui.add_space(6.0 * s);
                let g = ui.painter().layout_no_wrap(
                    "记下重要日子与倒数日".to_string(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_secondary,
                );
                let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), tr.min, g, skin.text_secondary);
                ui.add_space(6.0 * s);
                if toolbox_action_chip(ui, "+ 添加纪念日", true, IOS_RED, skin, s).clicked() {
                    open_composer_empty = true;
                }
            },
        );
        if open_composer_empty {
            state.anniversary_composer = Some(AnniversaryDraft {
                editing_id: None,
                title: String::new(),
                date: today.format("%Y-%m-%d").to_string(),
                repeat_yearly: true,
                kind: AnniversaryKind::Love,
                error: None,
            });
            state.focus_anniversary_title_once = true;
            ui.ctx().request_repaint();
            return true;
        }
        return false;
    }

    let mut open_composer = false;
    let count_lbl = format!("共 {} 个重要日子", ordered.len());
    split_row(
        ui,
        20.5 * s,
        |ui| {
            let g_cnt = fit_single_line_galley(
                ui.painter(),
                &count_lbl,
                tfont(Surface::Panel, TypeRole::Caption, s),
                skin.text_muted,
                (ui.available_width() - 4.0 * s).max(40.0 * s),
            );
            let (cr, _) = ui.allocate_exact_size(
                Vec2::new(g_cnt.size().x + 2.0 * s, 20.5 * s),
                Sense::hover(),
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    cr.left() + 2.0 * s,
                    cr.center().y - g_cnt.mesh_bounds.center().y,
                ),
                g_cnt,
                skin.text_muted,
            );
        },
        |ui| {
            if toolbox_action_chip(ui, "+ 添加", true, IOS_RED, skin, s).clicked() {
                open_composer = true;
            }
        },
    );
    if open_composer {
        state.anniversary_composer = Some(AnniversaryDraft {
            editing_id: None,
            title: String::new(),
            date: today.format("%Y-%m-%d").to_string(),
            repeat_yearly: true,
            kind: AnniversaryKind::Love,
            error: None,
        });
        state.focus_anniversary_title_once = true;
        ui.ctx().request_repaint();
        return true;
    }

    ui.add_space(4.0 * s);

    let mut toggle_pin_id: Option<String> = None;
    let mut edit_item: Option<AnniversaryItem> = None;
    let mut delete_id: Option<String> = None;

    let scroll_h = ui.available_height().max(52.0 * s);
    egui::ScrollArea::vertical()
        .id_salt("paw_toolbox_anniversary_list")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .max_height(scroll_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.5 * s;
            for &idx in &ordered {
                let item = &state.store.anniversaries[idx];
                let [kr, kg, kb] = item.kind.accent_rgb();
                let raw_kc = Color32::from_rgb(kr, kg, kb);
                let kc = ensure_contrast_over(raw_kc, ios_group_fill(skin), 3.4);
                let badge_txt = item.primary_badge(today);
                let sub_txt = item.subtitle(today);
                let is_today = item.compute(today).is_some_and(|c| c.is_today);

                let row_h = 32.0 * s;
                let (card_r, card_resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), row_h),
                    Sense::click(),
                );
                let card_resp = card_resp.on_hover_cursor(CursorIcon::PointingHand);
                paint_ios_group_card(ui.painter(), card_r, 11.0 * s, skin, s);
                if is_today {
                    let tint_bg = Color32::from_rgba_unmultiplied(
                        raw_kc.r(),
                        raw_kc.g(),
                        raw_kc.b(),
                        if skin.is_dark { 38 } else { 22 },
                    );
                    ui.painter().rect_filled(card_r, 11.0 * s, tint_bg);
                } else if card_resp.hovered() {
                    ui.painter()
                        .rect_filled(card_r, 11.0 * s, skin.hover_fill);
                }

                let inner = card_r.shrink2(Vec2::new(9.0 * s, 4.5 * s));
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        Pos2::new(inner.left(), inner.top() + 1.5 * s),
                        Vec2::new(3.5 * s, inner.height() - 3.0 * s),
                    ),
                    1.75 * s,
                    raw_kc,
                );

                let badge_fg = if is_today { Color32::WHITE } else { kc };
                let g_badge = ui.painter().layout_no_wrap(
                    badge_txt,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                    badge_fg,
                );
                let del_w = 17.0 * s;
                let pin_w = 17.0 * s;
                let badge_pill_w = g_badge.size().x + 14.0 * s;
                let right_reserved = badge_pill_w + del_w + pin_w + 10.0 * s;
                let text_left = inner.left() + 9.5 * s;
                let text_w = (inner.right() - right_reserved - text_left).max(40.0 * s);

                let title_str = format!(
                    "{}{}",
                    if item.pinned { "★ " } else { "" },
                    item.title
                );
                let g_title = fit_single_line_galley(
                    ui.painter(),
                    &title_str,
                    tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
                    skin.text_primary,
                    text_w,
                );
                let g_sub = fit_single_line_galley(
                    ui.painter(),
                    &sub_txt,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_muted,
                    text_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(text_left, inner.top()),
                    g_title,
                    skin.text_primary,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(text_left, inner.bottom() - g_sub.size().y),
                    g_sub,
                    skin.text_muted,
                );

                let del_rect = Rect::from_center_size(
                    Pos2::new(inner.right() - del_w * 0.5, inner.center().y),
                    Vec2::splat(del_w),
                );
                let pin_rect = Rect::from_center_size(
                    Pos2::new(del_rect.left() - 3.0 * s - pin_w * 0.5, inner.center().y),
                    Vec2::splat(pin_w),
                );
                let badge_rect = Rect::from_center_size(
                    Pos2::new(
                        pin_rect.left() - 5.5 * s - badge_pill_w * 0.5,
                        inner.center().y,
                    ),
                    Vec2::new(badge_pill_w, 20.5 * s),
                );
                let badge_bg = if is_today {
                    raw_kc
                } else {
                    mix_tint(
                        ios_group_fill(skin),
                        raw_kc,
                        if skin.is_dark { 0.28 } else { 0.14 },
                    )
                };
                ui.painter()
                    .rect_filled(badge_rect, badge_rect.height() * 0.5, badge_bg);
                paint_crisp_galley(
                    ui.painter(),
                    badge_rect.center() - g_badge.mesh_bounds.center().to_vec2(),
                    g_badge,
                    badge_fg,
                );

                let pin_resp = ui
                    .interact(
                        pin_rect,
                        ui.id().with(("anniv_pin", &item.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                let del_resp = ui
                    .interact(
                        del_rect,
                        ui.id().with(("anniv_del", &item.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if pin_resp.hovered() {
                    ui.painter()
                        .circle_filled(pin_rect.center(), 8.2 * s, skin.hover_fill);
                }
                if del_resp.hovered() {
                    ui.painter().circle_filled(
                        del_rect.center(),
                        8.2 * s,
                        Color32::from_rgba_unmultiplied(IOS_RED.r(), IOS_RED.g(), IOS_RED.b(), 28),
                    );
                }
                let gp = ui.painter().layout_no_wrap(
                    if item.pinned { "★" } else { "☆" }.to_string(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    if item.pinned { kc } else { skin.text_muted },
                );
                paint_crisp_galley(
                    ui.painter(),
                    pin_rect.center() - gp.mesh_bounds.center().to_vec2(),
                    gp,
                    if item.pinned { kc } else { skin.text_muted },
                );
                let gd = ui.painter().layout_no_wrap(
                    "×".to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                    if del_resp.hovered() {
                        IOS_RED
                    } else {
                        skin.text_muted
                    },
                );
                paint_crisp_galley(
                    ui.painter(),
                    del_rect.center() - gd.mesh_bounds.center().to_vec2(),
                    gd,
                    if del_resp.hovered() {
                        IOS_RED
                    } else {
                        skin.text_muted
                    },
                );

                if pin_resp.clicked() {
                    toggle_pin_id = Some(item.id.clone());
                } else if del_resp.clicked() {
                    delete_id = Some(item.id.clone());
                } else if card_resp.clicked() {
                    edit_item = Some(item.clone());
                }
            }
        });

    if let Some(id) = toggle_pin_id {
        if let Some(it) = state.store.anniversaries.iter_mut().find(|a| a.id == id) {
            it.pinned = !it.pinned;
        }
        state.mark_dirty_now(true);
    } else if let Some(id) = delete_id {
        state.store.anniversaries.retain(|a| a.id != id);
        state.mark_dirty_now(true);
    } else if let Some(it) = edit_item {
        state.anniversary_composer = Some(AnniversaryDraft {
            editing_id: Some(it.id),
            title: it.title,
            date: it.date,
            repeat_yearly: it.repeat_yearly,
            kind: it.kind,
            error: None,
        });
        state.focus_anniversary_title_once = true;
        ui.ctx().request_repaint();
        return true;
    }

    false
}
