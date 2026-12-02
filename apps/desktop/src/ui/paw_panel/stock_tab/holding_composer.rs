//! 持仓录入/编辑全幅视图：股票检索与自选快选、股数与成本双栏输入、实时成本合计与校验保存。

use super::palette_fmt::{
    format_price_with_commas, format_shares_input, format_spaced_code, merge_search_candidates,
    opaque_rgb, resolve_display_name, StockPalette,
};
use super::super::tab_helpers::{fit_single_line_galley, text_edit_wants_focus};
use super::super::*;
use super::widgets::{
    holding_save_button_colors, measure_pill_w, paint_search_glyph, paint_stock_chevron_left,
    stock_neutral_pill,
};
use super::HoldingEditorState;
use crate::assist::stock_watch::{SecurityId, StockHolding, StockStateSnapshot, StockWatchConfig};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

struct HoldingNumericOutcome {
    editing_text: bool,
    enter_submit: bool,
}

struct HoldingFormEvaluation {
    resolved_id: Option<SecurityId>,
    parsed_shares: Option<f64>,
    parsed_cost: Option<f64>,
    live_total: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
fn render_holding_composer_header(
    ui: &mut egui::Ui,
    body_rect: Rect,
    content_l: f32,
    content_w: f32,
    editing_existing: bool,
    pal: StockPalette,
    back_circle_bg: Color32,
    s: f32,
) -> (Rect, bool) {
    let hdr_h = 22.0 * s;
    let hdr_rect = Rect::from_min_size(
        Pos2::new(content_l, body_rect.top() + 2.0 * s),
        Vec2::new(content_w, hdr_h),
    );
    let title_str = if editing_existing {
        "编辑持仓"
    } else {
        "添加持仓"
    };
    let title_g = ui.painter().layout_no_wrap(
        title_str.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Title2, Weight::Bold, s),
        pal.text_primary,
    );
    let circle_d = 19.0 * s;
    let circle_c = Pos2::new(hdr_rect.left() + circle_d * 0.5, hdr_rect.center().y);
    let title_x = hdr_rect.left() + circle_d + 7.5 * s;
    let back_hit_right = (title_x + title_g.size().x + 6.0 * s).min(hdr_rect.right());
    let back_hit_rect = Rect::from_min_max(
        Pos2::new(
            (hdr_rect.left() - 2.0 * s).max(body_rect.left()),
            hdr_rect.top(),
        ),
        Pos2::new(back_hit_right, hdr_rect.bottom()),
    );
    let back_resp = ui
        .interact(
            back_hit_rect,
            ui.make_persistent_id("stock_holding_back_btn"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    back_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "返回")
    });
    if ui.is_rect_visible(hdr_rect) {
        let hovered = back_resp.hovered() || back_resp.has_focus();
        let pressed = back_resp.is_pointer_button_down_on();
        let press_k = if pressed { 0.94 } else { 1.0 };
        let orb_fill = if hovered || pressed {
            pal.chip_hover
        } else {
            back_circle_bg
        };
        ui.painter()
            .circle_filled(circle_c, circle_d * 0.5 * press_k, orb_fill);
        paint_stock_chevron_left(
            ui.painter(),
            circle_c,
            10.5 * s * press_k,
            pal.text_primary,
            s,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(title_x, hdr_rect.center().y - title_g.size().y * 0.5),
            title_g,
            pal.text_primary,
        );
    }
    (hdr_rect, back_resp.clicked())
}

#[allow(clippy::too_many_arguments)]
fn render_holding_selected_stock_card(
    ui: &mut egui::Ui,
    ed: &mut HoldingEditorState,
    sel_id: &SecurityId,
    content_l: f32,
    sec1_box_top: f32,
    content_w: f32,
    snap_ref: Option<&StockStateSnapshot>,
    pal: StockPalette,
    input_border: Color32,
    s: f32,
) -> f32 {
    // State B — Selected Stock Card (height ~46 * s, radius 8 * s)
    let card_h = 46.0 * s;
    let sel_card = Rect::from_min_size(
        Pos2::new(content_l, sec1_box_top),
        Vec2::new(content_w, card_h),
    );
    if ui.is_rect_visible(sel_card) {
        ui.painter().rect_filled(sel_card, 8.0 * s, pal.input_bg);
        ui.painter().rect_stroke(
            sel_card,
            8.0 * s,
            Stroke::new((1.0 * s).max(1.0), input_border),
            StrokeKind::Inside,
        );
    }

    let mut left_max_x = sel_card.right() - 12.0 * s;
    if !ed.editing_existing {
        let chg_font = tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s);
        let chg_g = ui
            .painter()
            .layout_no_wrap("更换".to_owned(), chg_font, pal.accent);
        let chg_btn_w = chg_g.size().x + 14.0 * s;
        let chg_btn_h = 24.0 * s;
        let chg_rect = Rect::from_min_size(
            Pos2::new(
                sel_card.right() - 6.0 * s - chg_btn_w,
                sel_card.center().y - chg_btn_h * 0.5,
            ),
            Vec2::new(chg_btn_w, chg_btn_h),
        );
        let chg_resp = ui
            .interact(
                chg_rect,
                ui.make_persistent_id("stock_holding_change_id"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        chg_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "更换")
        });
        if ui.is_rect_visible(chg_rect) {
            if chg_resp.hovered() || chg_resp.has_focus() {
                ui.painter().rect_filled(chg_rect, 6.0 * s, pal.pin_bg);
            }
            paint_crisp_galley(
                ui.painter(),
                chg_rect.center() - chg_g.mesh_bounds.center().to_vec2(),
                chg_g,
                pal.accent,
            );
        }
        left_max_x = (chg_rect.left() - 8.0 * s).max(sel_card.left() + 48.0 * s);
        if chg_resp.clicked() {
            ed.selected_id = None;
            ed.error = None;
            ed.focus_first = true;
        }
    }

    if ui.is_rect_visible(sel_card) {
        let q = snap_ref.and_then(|sn| sn.quotes.get(sel_id));
        let name_str = resolve_display_name(sel_id, q);
        let code_str = format_spaced_code(sel_id);
        let text_x = sel_card.left() + 12.0 * s;
        let text_max_w = (left_max_x - text_x).max(32.0 * s);
        let lp = ui.painter().with_clip_rect(Rect::from_min_max(
            Pos2::new(text_x, sel_card.top()),
            Pos2::new(left_max_x, sel_card.bottom()),
        ));
        let name_g = fit_single_line_galley(
            &lp,
            &name_str,
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            pal.text_primary,
            text_max_w,
        );
        paint_crisp_galley(
            &lp,
            Pos2::new(text_x, sel_card.top() + 6.5 * s),
            name_g,
            pal.text_primary,
        );
        let code_g = fit_single_line_galley(
            &lp,
            &code_str,
            tfont(Surface::Panel, TypeRole::Caption, s),
            pal.text_muted,
            text_max_w,
        );
        paint_crisp_galley(
            &lp,
            Pos2::new(text_x, sel_card.bottom() - code_g.size().y - 6.5 * s),
            code_g,
            pal.text_muted,
        );
    }

    sel_card.bottom()
}

#[allow(clippy::too_many_arguments)]
fn render_holding_stock_search_bar(
    ui: &mut egui::Ui,
    ed: &mut HoldingEditorState,
    content_l: f32,
    sec1_box_top: f32,
    content_w: f32,
    body_font: &FontId,
    body_line_h: f32,
    cfg: &StockWatchConfig,
    snap_ref: Option<&StockStateSnapshot>,
    pal: StockPalette,
    input_border: Color32,
    focus_border: Color32,
    click_pos: Option<Pos2>,
    ime_active: bool,
    s: f32,
    out: &mut PawFrameOutput,
) -> (f32, bool) {
    // State A — Unselected: Search Box + Quick-Pick Row
    let box_h = 30.0 * s;
    let search_box = Rect::from_min_size(
        Pos2::new(content_l, sec1_box_top),
        Vec2::new(content_w, box_h),
    );
    let search_id = ui.make_persistent_id("stock_holding_search_input");
    let mut query_focused = ui.ctx().memory(|m| m.focused() == Some(search_id));

    if ui.is_rect_visible(search_box) {
        ui.painter().rect_filled(search_box, 7.0 * s, pal.input_bg);
    }

    let half_h = (body_line_h * 0.5).clamp(7.0 * s, search_box.height() * 0.44);
    let edit_r = Rect::from_min_max(
        Pos2::new(search_box.left() + 26.0 * s, search_box.center().y - half_h),
        Pos2::new(search_box.right() - 8.0 * s, search_box.center().y + half_h),
    );
    let mut sub = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(edit_r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let search_clip = Rect::from_min_max(
        Pos2::new(edit_r.left(), search_box.top() + 1.5 * s),
        Pos2::new(edit_r.right(), search_box.bottom() - 1.5 * s),
    );
    sub.set_clip_rect(ui.clip_rect().intersect(search_clip));
    let resp = sub.add_sized(
        edit_r.size(),
        egui::TextEdit::singleline(&mut ed.query_draft)
            .id(search_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(body_font.clone())
            .text_color(pal.text_primary)
            .hint_text(
                egui::RichText::new("搜索股票名称或代码")
                    .font(body_font.clone())
                    .color(pal.text_muted),
            ),
    );
    if ed.focus_first {
        ed.focus_first = false;
        resp.request_focus();
        query_focused = true;
    }
    if let Some(pos) = click_pos {
        if search_box.contains(pos) && !text_edit_wants_focus(&resp) {
            resp.request_focus();
            query_focused = true;
        }
    }
    if resp.changed() {
        ed.error = None;
    }
    query_focused |= text_edit_wants_focus(&resp);

    if ui.is_rect_visible(search_box) {
        ui.painter().rect_stroke(
            search_box,
            7.0 * s,
            Stroke::new(
                if query_focused {
                    (1.2 * s).max(1.0)
                } else {
                    (1.0 * s).max(1.0)
                },
                if query_focused {
                    focus_border
                } else {
                    input_border
                },
            ),
            StrokeKind::Inside,
        );
        paint_search_glyph(
            ui.painter(),
            Pos2::new(search_box.left() + 14.0 * s, search_box.center().y),
            11.5 * s,
            if query_focused {
                pal.accent
            } else {
                pal.text_muted
            },
            s,
        );
    }

    let q_trim = ed.query_draft.trim().to_owned();
    if !ime_active {
        if q_trim != ed.last_query {
            ed.last_query = q_trim.clone();
            if !q_trim.is_empty() {
                out.commands
                    .push(StageCommand::SearchStockSecurities(q_trim.clone()));
            }
        }
    } else if q_trim != ed.last_query && !ui.ctx().viewport(|v| v.ime_composing) {
        ui.ctx().request_repaint();
    }

    // Quick-Pick Row ("我的自选" / "搜索结果" + compact rounded pill chips)
    let chips_h = 21.0 * s;
    let chips_rect = Rect::from_min_size(
        Pos2::new(content_l, search_box.bottom() + 6.5 * s),
        Vec2::new(content_w, chips_h),
    );
    let row_lbl = if q_trim.is_empty() {
        "我的自选"
    } else {
        "搜索结果"
    };
    let row_lbl_g = ui.painter().layout_no_wrap(
        row_lbl.to_owned(),
        tfont(Surface::Panel, TypeRole::Footnote, s),
        pal.text_muted,
    );
    let row_lbl_w = row_lbl_g.size().x;
    if ui.is_rect_visible(chips_rect) {
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                chips_rect.left(),
                chips_rect.center().y - row_lbl_g.size().y * 0.5,
            ),
            row_lbl_g,
            pal.text_muted,
        );
    }

    let mut chip_items: Vec<(SecurityId, String)> = Vec::new();
    if !q_trim.is_empty() {
        for cand in merge_search_candidates(&q_trim, snap_ref)
            .into_iter()
            .take(5)
        {
            let lbl = if cand.name == cand.id.code {
                cand.id.canonical()
            } else {
                format!("{} {}", cand.name, cand.id.code)
            };
            chip_items.push((cand.id, lbl));
        }
    } else {
        let mut unheld: Vec<&SecurityId> = cfg
            .watchlist
            .iter()
            .filter(|id| cfg.holding_for(id).is_none())
            .collect();
        if unheld.is_empty() {
            unheld = cfg.watchlist.iter().collect();
        }
        for id in unheld.into_iter().take(5) {
            let q = snap_ref.and_then(|sn| sn.quotes.get(id));
            chip_items.push((id.clone(), resolve_display_name(id, q)));
        }
    }

    let mut cx = chips_rect.left() + row_lbl_w + 8.0 * s;
    if chip_items.is_empty() {
        if ui.is_rect_visible(chips_rect) {
            let hint = if q_trim.is_empty() {
                "输入股票名称或代码检索"
            } else if snap_ref.is_some_and(|sn| sn.search_loading) {
                "正在搜索…"
            } else {
                "未找到匹配证券"
            };
            let avail_hint_w = (chips_rect.right() - cx).max(24.0 * s);
            let g = fit_single_line_galley(
                ui.painter(),
                hint,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                pal.text_muted,
                avail_hint_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(cx, chips_rect.center().y - g.size().y * 0.5),
                g,
                pal.text_muted,
            );
        }
    } else {
        let chip_h = 20.0 * s;
        let chip_y = chips_rect.center().y - chip_h * 0.5;
        for (idx, (cid, label)) in chip_items.into_iter().enumerate() {
            let full_w = measure_pill_w(
                ui,
                &label,
                TypeRole::Footnote,
                Weight::Medium,
                8.5 * s,
                s,
            );
            let rem_w = (chips_rect.right() - cx).max(0.0);
            if idx > 0 && full_w > rem_w + 0.5 {
                break;
            }
            let cw = full_w.min(rem_w);
            if cw < 24.0 * s {
                break;
            }
            let cr = Rect::from_min_size(Pos2::new(cx, chip_y), Vec2::new(cw, chip_h));
            if stock_neutral_pill(
                ui,
                cr,
                ui.make_persistent_id(("stock_holding_pick", cid.canonical())),
                &label,
                TypeRole::Footnote,
                false,
                false,
                true,
                pal,
                s,
            )
            .clicked()
            {
                ed.selected_id = Some(cid.clone());
                ed.query_draft.clear();
                ed.last_query.clear();
                ed.error = None;
                if let Some(existing) = cfg.holding_for(&cid) {
                    ed.shares_draft = format_shares_input(existing.shares);
                    ed.cost_draft = format!("{:.2}", existing.cost_price);
                    ed.editing_existing = true;
                } else {
                    if ed.shares_draft.trim().is_empty() {
                        ed.shares_draft = "100".to_owned();
                    }
                    if ed.cost_draft.trim().is_empty() {
                        if let Some(px) = snap_ref
                            .and_then(|sn| sn.quotes.get(&cid))
                            .and_then(|q| q.price)
                            .filter(|p| p.is_finite() && *p > 0.0)
                        {
                            ed.cost_draft = format!("{px:.2}");
                        }
                    }
                }
                ed.focus_first = true;
            }
            cx += cw + 6.0 * s;
        }
    }

    (chips_rect.bottom(), query_focused)
}

#[allow(clippy::too_many_arguments)]
fn paint_suffix_num_box_bg(
    ui: &mut egui::Ui,
    box_r: Rect,
    suffix: &str,
    suffix_font: &FontId,
    body_line_h: f32,
    pal: StockPalette,
    s: f32,
) -> Rect {
    if ui.is_rect_visible(box_r) {
        ui.painter().rect_filled(box_r, 7.0 * s, pal.input_bg);
    }
    let sg = ui.painter().layout_no_wrap(
        suffix.to_owned(),
        suffix_font.clone(),
        pal.text_muted,
    );
    let sx_w = sg.size().x;
    if ui.is_rect_visible(box_r) {
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                box_r.right() - 10.0 * s - sx_w,
                box_r.center().y - sg.size().y * 0.5,
            ),
            sg,
            pal.text_muted,
        );
    }
    let half_h = (body_line_h * 0.5).clamp(7.0 * s, box_r.height() * 0.44);
    Rect::from_min_max(
        Pos2::new(box_r.left() + 10.0 * s, box_r.center().y - half_h),
        Pos2::new(
            (box_r.right() - 10.0 * s - sx_w - 6.0 * s).max(box_r.left() + 30.0 * s),
            box_r.center().y + half_h,
        ),
    )
}

fn paint_suffix_num_box_border(
    ui: &egui::Ui,
    box_r: Rect,
    focused: bool,
    input_border: Color32,
    focus_border: Color32,
    s: f32,
) {
    if ui.is_rect_visible(box_r) {
        ui.painter().rect_stroke(
            box_r,
            7.0 * s,
            Stroke::new(
                if focused {
                    (1.2 * s).max(1.0)
                } else {
                    (1.0 * s).max(1.0)
                },
                if focused { focus_border } else { input_border },
            ),
            StrokeKind::Inside,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_holding_numeric_fields(
    ui: &mut egui::Ui,
    ed: &mut HoldingEditorState,
    body_rect: Rect,
    content_l: f32,
    content_w: f32,
    sec1_bottom: f32,
    divider_y: f32,
    cap_font: FontId,
    body_font: FontId,
    body_line_h: f32,
    pal: StockPalette,
    input_border: Color32,
    focus_border: Color32,
    click_pos: Option<Pos2>,
    ime_active: bool,
    s: f32,
) -> HoldingNumericOutcome {
    let col_gap = 10.0 * s;
    let col_w = ((content_w - col_gap) * 0.5).max(60.0 * s);
    let num_box_h = 30.0 * s;
    let sh_lbl_g = ui
        .painter()
        .layout_no_wrap("持仓数量".to_owned(), cap_font.clone(), pal.text_muted);
    let co_lbl_g = ui
        .painter()
        .layout_no_wrap("成本价".to_owned(), cap_font, pal.text_muted);
    let sec2_lbl_h = sh_lbl_g.size().y.max(co_lbl_g.size().y);
    let sec2_gap_above = if ed.selected_id.is_some() {
        13.0 * s
    } else {
        9.5 * s
    };
    let max_sec2_label_y = divider_y - 7.0 * s - num_box_h - 4.0 * s - sec2_lbl_h;
    let sec2_label_y = (sec1_bottom + sec2_gap_above).min(max_sec2_label_y);
    let sec2_box_top = sec2_label_y + sec2_lbl_h + 4.0 * s;

    let shares_box = Rect::from_min_size(
        Pos2::new(content_l, sec2_box_top),
        Vec2::new(col_w, num_box_h),
    );
    let cost_box = Rect::from_min_size(
        Pos2::new(shares_box.right() + col_gap, sec2_box_top),
        Vec2::new(col_w, num_box_h),
    );
    if ui.is_rect_visible(body_rect) {
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(shares_box.left(), sec2_label_y),
            sh_lbl_g,
            pal.text_muted,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(cost_box.left(), sec2_label_y),
            co_lbl_g,
            pal.text_muted,
        );
    }

    let shares_id = ui.make_persistent_id("stock_holding_shares_input");
    let cost_id = ui.make_persistent_id("stock_holding_cost_input");
    let mut shares_focused = ui.ctx().memory(|m| m.focused() == Some(shares_id));
    let mut cost_focused = ui.ctx().memory(|m| m.focused() == Some(cost_id));
    let suffix_font = tfont(Surface::Panel, TypeRole::Callout, s);

    let shares_edit_r = paint_suffix_num_box_bg(
        ui,
        shares_box,
        "股",
        &suffix_font,
        body_line_h,
        pal,
        s,
    );
    let mut sh_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(shares_edit_r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let shares_clip = Rect::from_min_max(
        Pos2::new(shares_edit_r.left(), shares_box.top() + 1.5 * s),
        Pos2::new(shares_edit_r.right(), shares_box.bottom() - 1.5 * s),
    );
    sh_ui.set_clip_rect(ui.clip_rect().intersect(shares_clip));
    let sh_resp = sh_ui.add_sized(
        shares_edit_r.size(),
        egui::TextEdit::singleline(&mut ed.shares_draft)
            .id(shares_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(body_font.clone())
            .text_color(pal.text_primary)
            .hint_text(
                egui::RichText::new("100")
                    .font(body_font.clone())
                    .color(pal.text_muted),
            ),
    );

    let cost_edit_r = paint_suffix_num_box_bg(
        ui,
        cost_box,
        "元/股",
        &suffix_font,
        body_line_h,
        pal,
        s,
    );
    let mut co_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(cost_edit_r)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let cost_clip = Rect::from_min_max(
        Pos2::new(cost_edit_r.left(), cost_box.top() + 1.5 * s),
        Pos2::new(cost_edit_r.right(), cost_box.bottom() - 1.5 * s),
    );
    co_ui.set_clip_rect(ui.clip_rect().intersect(cost_clip));
    let co_resp = co_ui.add_sized(
        cost_edit_r.size(),
        egui::TextEdit::singleline(&mut ed.cost_draft)
            .id(cost_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .font(body_font.clone())
            .text_color(pal.text_primary)
            .hint_text(
                egui::RichText::new("请输入")
                    .font(body_font)
                    .color(pal.text_muted),
            ),
    );

    let mut requested_input_focus = false;
    if ed.selected_id.is_some() && ed.focus_first {
        ed.focus_first = false;
        if ed.cost_draft.trim().is_empty() {
            co_resp.request_focus();
            cost_focused = true;
        } else {
            sh_resp.request_focus();
            shares_focused = true;
        }
        requested_input_focus = true;
    }
    if let Some(pos) = click_pos {
        if shares_box.contains(pos) && !text_edit_wants_focus(&sh_resp) {
            sh_resp.request_focus();
            shares_focused = true;
            requested_input_focus = true;
        } else if cost_box.contains(pos) && !text_edit_wants_focus(&co_resp) {
            co_resp.request_focus();
            cost_focused = true;
            requested_input_focus = true;
        }
    }
    if sh_resp.changed() || co_resp.changed() {
        ed.error = None;
    }

    shares_focused |= text_edit_wants_focus(&sh_resp);
    cost_focused |= text_edit_wants_focus(&co_resp);

    paint_suffix_num_box_border(ui, shares_box, shares_focused, input_border, focus_border, s);
    paint_suffix_num_box_border(ui, cost_box, cost_focused, input_border, focus_border, s);

    let enter_submit = !ime_active
        && (sh_resp.lost_focus() || co_resp.lost_focus())
        && ui.input(|i| i.key_pressed(Key::Enter));

    HoldingNumericOutcome {
        editing_text: requested_input_focus || shares_focused || cost_focused,
        enter_submit,
    }
}

fn evaluate_holding_form(
    ed: &HoldingEditorState,
    snap_ref: Option<&StockStateSnapshot>,
) -> HoldingFormEvaluation {
    let resolved_id = ed.selected_id.clone().or_else(|| {
        let q = ed.query_draft.trim();
        if q.is_empty() {
            None
        } else {
            let cands = merge_search_candidates(q, snap_ref);
            (cands.len() == 1).then(|| cands[0].id.clone())
        }
    });
    let parsed_shares = ed
        .shares_draft
        .trim()
        .replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0);
    let parsed_cost = ed
        .cost_draft
        .trim()
        .replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0);
    let live_total = match (resolved_id.as_ref(), parsed_shares, parsed_cost) {
        (Some(_), Some(sh), Some(co)) => {
            let prod = sh * co;
            (prod.is_finite() && prod > 0.0).then_some(prod)
        }
        _ => None,
    };
    HoldingFormEvaluation {
        resolved_id,
        parsed_shares,
        parsed_cost,
        live_total,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_holding_composer_footer(
    ui: &mut egui::Ui,
    ed: &mut HoldingEditorState,
    footer_rect: Rect,
    content_w: f32,
    eval: HoldingFormEvaluation,
    enter_submit: bool,
    pal: StockPalette,
    s: f32,
) -> (bool, Option<StockHolding>) {
    let is_ready = eval.live_total.is_some();

    let save_h = 28.0 * s;
    let max_save_w = (content_w * 0.42).max(88.0 * s);
    let save_w = measure_pill_w(
        ui,
        "保存持仓",
        TypeRole::Body,
        Weight::Medium,
        22.0 * s,
        s,
    )
    .clamp((96.0 * s).min(max_save_w), max_save_w);
    let save_rect = Rect::from_min_size(
        Pos2::new(
            footer_rect.right() - save_w,
            footer_rect.center().y - save_h * 0.5,
        ),
        Vec2::new(save_w, save_h),
    );
    let save_resp = ui
        .interact(
            save_rect,
            ui.make_persistent_id("stock_holding_save_btn"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    save_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "保存持仓")
    });

    if ui.is_rect_visible(footer_rect) {
        let hovered = save_resp.hovered() || save_resp.has_focus();
        let pressed = save_resp.is_pointer_button_down_on();
        let draw_btn = if pressed {
            save_rect.shrink(0.45 * s)
        } else {
            save_rect
        };
        let (btn_bg, btn_fg) = holding_save_button_colors(pal, is_ready, hovered);
        // Zero rect_stroke (Stroke::NONE) on solid pill button!
        ui.painter().rect_filled(draw_btn, 7.0 * s, btn_bg);
        let btn_g = fit_single_line_galley(
            ui.painter(),
            "保存持仓",
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s),
            btn_fg,
            (draw_btn.width() - 8.0 * s).max(20.0),
        );
        paint_crisp_galley(
            ui.painter(),
            draw_btn.center() - btn_g.mesh_bounds.center().to_vec2(),
            btn_g,
            btn_fg,
        );

        // Left summary readout
        let left_limit = (save_rect.left() - 8.0 * s).max(footer_rect.left() + 48.0 * s);
        let sum_lbl_g = ui.painter().layout_no_wrap(
            "成本合计".to_owned(),
            tfont(Surface::Panel, TypeRole::Callout, s),
            pal.text_muted,
        );
        let sum_lbl_w = sum_lbl_g.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                footer_rect.left(),
                footer_rect.center().y - sum_lbl_g.size().y * 0.5,
            ),
            sum_lbl_g,
            pal.text_muted,
        );
        let val_x = footer_rect.left() + sum_lbl_w + 8.0 * s;
        let val_max_w = (left_limit - val_x).max(16.0 * s);
        if let Some(total) = eval.live_total {
            let val_str = format!("¥{}", format_price_with_commas(Some(total)));
            let val_g = fit_single_line_galley(
                ui.painter(),
                &val_str,
                tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                pal.text_primary,
                val_max_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(val_x, footer_rect.center().y - val_g.size().y * 0.5),
                val_g,
                pal.text_primary,
            );
        } else if let Some(err) = &ed.error {
            let err_g = fit_single_line_galley(
                ui.painter(),
                err,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                pal.danger_fg,
                val_max_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(val_x, footer_rect.center().y - err_g.size().y * 0.5),
                err_g,
                pal.danger_fg,
            );
        } else {
            let dash_g = ui.painter().layout_no_wrap(
                "—".to_owned(),
                tfont(Surface::Panel, TypeRole::Callout, s),
                pal.text_muted,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(val_x, footer_rect.center().y - dash_g.size().y * 0.5),
                dash_g,
                pal.text_muted,
            );
        }
    }

    let mut close_editor = false;
    let mut submit_holding = None;
    if save_resp.clicked() || enter_submit {
        match (eval.resolved_id, eval.parsed_shares, eval.parsed_cost) {
            (None, _, _) => {
                ed.error = Some("请先选择一只股票".to_owned());
            }
            (_, None, _) => {
                ed.error = Some("请输入大于 0 的持仓股数".to_owned());
            }
            (_, _, None) => {
                ed.error = Some("请输入大于 0 的成本价".to_owned());
            }
            (Some(id), Some(shares), Some(cost_price)) => {
                ed.error = None;
                submit_holding = Some(StockHolding {
                    id,
                    shares,
                    cost_price,
                });
                close_editor = true;
            }
        }
    }

    (close_editor, submit_holding)
}

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_stock_holding_composer(
        &mut self,
        ui: &mut egui::Ui,
        body_rect: Rect,
        cfg: &StockWatchConfig,
        snap_ref: Option<&StockStateSnapshot>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool {
        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| body_rect.contains(p)) {
            super::super::mark_panel_wheel_owned(ui.ctx());
        }

        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let pad_x = if body_rect.width() < 320.0 * s {
            2.0 * s
        } else {
            4.0 * s
        };
        let content_l = body_rect.left() + pad_x;
        let content_r = body_rect.right() - pad_x;
        let content_w = (content_r - content_l).max(140.0 * s);

        let input_border = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_primary,
            if pal.is_dark { 0.22 } else { 0.18 },
        ));
        let focus_border = opaque_rgb(pal.accent);
        let back_circle_bg = opaque_rgb(mix_rgb(
            pal.surface,
            pal.text_primary,
            if pal.is_dark { 0.08 } else { 0.07 },
        ));

        let mut editing_text = false;
        let mut close_editor = false;
        let mut submit_holding: Option<StockHolding> = None;

        if let Some(ed) = self.stock_state.holding_editor.as_mut() {
            // 1. Top Sub-Header Row: Circular `<` back button + bold "添加持仓" / "编辑持仓"
            let (hdr_rect, back_clicked) = render_holding_composer_header(
                ui,
                body_rect,
                content_l,
                content_w,
                ed.editing_existing,
                pal,
                back_circle_bg,
                s,
            );
            if back_clicked {
                close_editor = true;
            }

            // Anchor bottom Footer + Hairline Divider consistently across State A & State B
            let footer_h = 30.0 * s;
            let footer_bot = body_rect.bottom() - 2.0 * s;
            let footer_top = footer_bot - footer_h;
            let footer_rect = Rect::from_min_max(
                Pos2::new(content_l, footer_top),
                Pos2::new(content_r, footer_bot),
            );
            let divider_y = footer_top - 8.0 * s;

            // 2. Section 1 — "股票"
            let cap_font = tfont(Surface::Panel, TypeRole::Caption, s);
            let sec1_label_y = hdr_rect.bottom() + 7.5 * s;
            let sec1_lbl_g = ui
                .painter()
                .layout_no_wrap("股票".to_owned(), cap_font.clone(), pal.text_muted);
            let sec1_lbl_h = sec1_lbl_g.size().y;
            if ui.is_rect_visible(body_rect) {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(content_l, sec1_label_y),
                    sec1_lbl_g,
                    pal.text_muted,
                );
            }
            let sec1_box_top = sec1_label_y + sec1_lbl_h + 4.0 * s;

            let click_pos = ui.input(|i| {
                i.pointer
                    .primary_clicked()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            });
            let body_font = tfont(Surface::Panel, TypeRole::Body, s);
            let body_line_h = ui.fonts(|f| f.row_height(&body_font));

            let (sec1_bottom, query_focused) = if let Some(sel_id) = ed.selected_id.clone() {
                let bottom = render_holding_selected_stock_card(
                    ui,
                    ed,
                    &sel_id,
                    content_l,
                    sec1_box_top,
                    content_w,
                    snap_ref,
                    pal,
                    input_border,
                    s,
                );
                (bottom, false)
            } else {
                render_holding_stock_search_bar(
                    ui,
                    ed,
                    content_l,
                    sec1_box_top,
                    content_w,
                    &body_font,
                    body_line_h,
                    cfg,
                    snap_ref,
                    pal,
                    input_border,
                    focus_border,
                    click_pos,
                    ime_active,
                    s,
                    out,
                )
            };

            // 3. Section 2 — Two-Column Numeric Inputs ("持仓数量" | "成本价")
            let num_outcome = render_holding_numeric_fields(
                ui,
                ed,
                body_rect,
                content_l,
                content_w,
                sec1_bottom,
                divider_y,
                cap_font,
                body_font,
                body_line_h,
                pal,
                input_border,
                focus_border,
                click_pos,
                ime_active,
                s,
            );
            editing_text = query_focused || num_outcome.editing_text;

            // 4. Hairline Horizontal Divider (1.0px opaque pal.divider)
            if ui.is_rect_visible(body_rect) {
                ui.painter().hline(
                    content_l..=content_r,
                    divider_y,
                    Stroke::new((1.0 * s).max(1.0), pal.divider),
                );
            }

            // 5. Footer Row: Left "成本合计" + live value/error | Right "保存持仓" pill
            let eval = evaluate_holding_form(ed, snap_ref);
            let (footer_close, footer_submit) = render_holding_composer_footer(
                ui,
                ed,
                footer_rect,
                content_w,
                eval,
                num_outcome.enter_submit,
                pal,
                s,
            );
            close_editor |= footer_close;
            submit_holding = footer_submit;
        }

        if let Some(holding) = submit_holding {
            out.commands.push(StageCommand::UpsertStockHolding(holding));
        }
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close_editor = true;
        }
        if close_editor {
            self.stock_state.holding_editor = None;
        }
        editing_text
    }
}
