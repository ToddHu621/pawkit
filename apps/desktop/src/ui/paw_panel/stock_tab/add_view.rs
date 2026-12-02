//! 今日行情「添加自选」二级页：单条搜索（含 `000001` 本地歧义消歧与严格中文 IME 保护）与多行批量粘贴实时预览导入。

use super::palette_fmt::{
    merge_search_candidates, opaque_rgb, replace_batch_token, StockPalette,
};
use super::super::tab_helpers::{fit_single_line_galley, text_edit_wants_focus};
use super::super::*;
use super::widgets::{
    configure_floating_scroll_style, measure_pill_w, paint_search_glyph, stock_neutral_pill,
    stock_primary_pill,
};
use crate::assist::stock_watch::{BatchPasteEntry, SecurityId};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

impl PawPanelState {
    pub(super) fn render_stock_add(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        pal: StockPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(180.0);
        let body_h = ui.available_height().clamp(164.0 * s, 192.0 * s);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let ptr_pos = ui
            .ctx()
            .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
        if ptr_pos.is_some_and(|p| body_rect.contains(p)) {
            super::super::mark_panel_wheel_owned(ui.ctx());
        }

        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        let click_pos = ui.input(|i| {
            i.pointer
                .primary_clicked()
                .then(|| i.pointer.interact_pos())
                .flatten()
        });

        // 1. Header strip: Left segmented switcher ("单条搜索" / "批量粘贴") | Right "← 返回"
        let hdr_h = 22.0 * s;
        let hdr_rect = Rect::from_min_size(body_rect.min, Vec2::new(avail_w, hdr_h));
        let gap = 5.0 * s;
        let single_w = measure_pill_w(ui, "单条搜索", TypeRole::Caption, Weight::Medium, 9.0 * s, s);
        let batch_w = measure_pill_w(ui, "批量粘贴", TypeRole::Caption, Weight::Medium, 9.0 * s, s);
        let back_w = measure_pill_w(ui, "← 返回", TypeRole::Caption, Weight::Medium, 8.0 * s, s);

        let single_rect = Rect::from_min_size(hdr_rect.min, Vec2::new(single_w, hdr_h));
        let batch_rect = Rect::from_min_size(
            Pos2::new(single_rect.right() + gap, hdr_rect.top()),
            Vec2::new(batch_w, hdr_h),
        );
        let back_rect = Rect::from_min_size(
            Pos2::new(hdr_rect.right() - back_w, hdr_rect.top()),
            Vec2::new(back_w, hdr_h),
        );

        if stock_neutral_pill(
            ui,
            single_rect,
            ui.make_persistent_id("stock_add_mode_single"),
            "单条搜索",
            TypeRole::Caption,
            !self.stock_state.batch_paste_mode,
            false,
            true,
            pal,
            s,
        )
        .clicked()
            && self.stock_state.batch_paste_mode
        {
            self.stock_state.batch_paste_mode = false;
            self.stock_state.focus_add_input = true;
            self.stock_state.add_feedback = None;
        }

        if stock_neutral_pill(
            ui,
            batch_rect,
            ui.make_persistent_id("stock_add_mode_batch"),
            "批量粘贴",
            TypeRole::Caption,
            self.stock_state.batch_paste_mode,
            false,
            true,
            pal,
            s,
        )
        .clicked()
            && !self.stock_state.batch_paste_mode
        {
            self.stock_state.batch_paste_mode = true;
            self.stock_state.focus_add_input = true;
            self.stock_state.add_feedback = None;
        }

        if stock_neutral_pill(
            ui,
            back_rect,
            ui.make_persistent_id("stock_add_back_btn"),
            "← 返回",
            TypeRole::Caption,
            false,
            false,
            true,
            pal,
            s,
        )
        .clicked()
        {
            self.stock_state.return_home();
            return;
        }

        let content_rect = Rect::from_min_max(
            Pos2::new(body_rect.left(), hdr_rect.bottom() + 6.0 * s),
            body_rect.max,
        );
        let watchlist = &body.settings.stock_watch.watchlist;

        if !self.stock_state.batch_paste_mode {
            // Single Search Mode
            let input_box = Rect::from_min_size(content_rect.min, Vec2::new(avail_w, 28.0 * s));
            let input_id = ui.make_persistent_id("stock_add_search_input");
            let corner = 8.0 * s;

            if ui.is_rect_visible(input_box) {
                ui.painter().rect_filled(input_box, corner, pal.input_bg);
            }

            let has_text = !self.stock_state.add_input_draft.is_empty();
            let clear_w = if has_text { 20.0 * s } else { 0.0 };
            let line_h = ui.fonts(|f| f.row_height(&tfont(Surface::Panel, TypeRole::Body, s)));
            let half_h = (line_h * 0.5).clamp(7.0 * s, input_box.height() * 0.44);
            let edit_rect = Rect::from_min_max(
                Pos2::new(input_box.left() + 23.0 * s, input_box.center().y - half_h),
                Pos2::new(
                    (input_box.right() - 6.0 * s - clear_w).max(input_box.left() + 60.0 * s),
                    input_box.center().y + half_h,
                ),
            );
            let mut input_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            input_ui.set_clip_rect(ui.clip_rect().intersect(edit_rect));
            let input_resp = input_ui.add_sized(
                edit_rect.size(),
                egui::TextEdit::singleline(&mut self.stock_state.add_input_draft)
                    .id(input_id)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(tfont(Surface::Panel, TypeRole::Body, s))
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("输入代码或名称，如 600519 / 平安银行…")
                            .color(pal.text_muted),
                    ),
            );
            if std::mem::take(&mut self.stock_state.focus_add_input) {
                input_resp.request_focus();
            }

            let mut clear_hit = false;
            if has_text {
                let clear_rect = Rect::from_min_size(
                    Pos2::new(input_box.right() - 22.0 * s, input_box.center().y - 9.0 * s),
                    Vec2::splat(18.0 * s),
                );
                clear_hit = click_pos.is_some_and(|p| clear_rect.contains(p));
                let clr = ui
                    .interact(
                        clear_rect,
                        ui.make_persistent_id("stock_add_clear_btn"),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                if ui.is_rect_visible(clear_rect) {
                    if clr.hovered() {
                        ui.painter()
                            .circle_filled(clear_rect.center(), 7.5 * s, pal.chip_bg);
                    }
                    let c = clear_rect.center();
                    let d = 2.6 * s;
                    let st = Stroke::new((1.2 * s).max(1.0), pal.text_muted);
                    ui.painter()
                        .line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], st);
                    ui.painter().line_segment(
                        [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)],
                        st,
                    );
                }
                if clr.clicked() {
                    self.stock_state.add_input_draft.clear();
                    self.stock_state.last_searched_query.clear();
                    self.stock_state.focus_add_input = true;
                }
            }

            if let Some(pos) = click_pos {
                if input_box.contains(pos) && !clear_hit && !text_edit_wants_focus(&input_resp) {
                    input_resp.request_focus();
                }
            }
            let focused = text_edit_wants_focus(&input_resp)
                || ui.ctx().memory(|m| m.focused() == Some(input_id));
            if ui.is_rect_visible(input_box) {
                let border_col = if focused {
                    opaque_rgb(pal.accent)
                } else {
                    pal.card_border
                };
                ui.painter().rect_stroke(
                    input_box,
                    corner,
                    Stroke::new((1.0 * s).max(1.0), border_col),
                    StrokeKind::Inside,
                );
                paint_search_glyph(
                    ui.painter(),
                    Pos2::new(input_box.left() + 12.0 * s, input_box.center().y),
                    11.0 * s,
                    if focused { pal.accent } else { pal.text_muted },
                    s,
                );
            }

            let query = self.stock_state.add_input_draft.trim().to_owned();
            if !ime_active {
                if query != self.stock_state.last_searched_query {
                    self.stock_state.last_searched_query = query.clone();
                    if !query.is_empty() {
                        out.commands
                            .push(StageCommand::SearchStockSecurities(query.clone()));
                    }
                }
            } else if query != self.stock_state.last_searched_query
                && !ui.ctx().viewport(|v| v.ime_composing)
            {
                ui.ctx().request_repaint();
            }

            let snap = self.stock_snapshot.clone();
            let candidates = merge_search_candidates(&query, snap.as_deref());

            // Strict IME protection: NEVER submit on Enter while IME owns keys or is composing!
            let enter_submit = !ime_active
                && input_resp.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            if enter_submit {
                if let Some(first_new) = candidates.iter().find(|c| !watchlist.contains(&c.id)) {
                    out.commands
                        .push(StageCommand::AddStockWatchlist(vec![first_new.id.clone()]));
                    self.stock_state.add_feedback = Some(format!("已添加 {}", first_new.name));
                    self.stock_state.add_input_draft.clear();
                    self.stock_state.last_searched_query.clear();
                    self.stock_state.focus_add_input = true;
                }
            }

            // Candidate list area
            let cand_rect = Rect::from_min_max(
                Pos2::new(content_rect.left(), input_box.bottom() + 6.0 * s),
                content_rect.max,
            );
            if query.is_empty() {
                if ui.is_rect_visible(cand_rect) {
                    let mut y = cand_rect.top() + 8.0 * s;
                    if let Some(msg) = &self.stock_state.add_feedback {
                        let g = ui.painter().layout_no_wrap(
                            msg.clone(),
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            pal.pin_fg,
                        );
                        let p_rect = Rect::from_center_size(
                            Pos2::new(cand_rect.center().x, y + 9.0 * s),
                            Vec2::new(g.size().x + 14.0 * s, 18.0 * s),
                        );
                        ui.painter().rect_filled(p_rect, 9.0 * s, pal.pin_bg);
                        paint_crisp_galley(
                            ui.painter(),
                            p_rect.center() - g.mesh_bounds.center().to_vec2(),
                            g,
                            pal.pin_fg,
                        );
                        y = p_rect.bottom() + 8.0 * s;
                    }
                    let tip = fit_single_line_galley(
                        ui.painter(),
                        "支持 6 位代码（如 600519）、前缀（sh000001）或简称搜索",
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        pal.text_muted,
                        (cand_rect.width() - 8.0 * s).max(80.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(cand_rect.center().x - tip.size().x * 0.5, y),
                        tip,
                        pal.text_muted,
                    );
                }
            } else if candidates.is_empty() {
                let msg = if snap.as_deref().is_some_and(|sn| sn.search_loading) {
                    "正在搜索证券目录…"
                } else {
                    "未找到匹配证券，请检查代码或切换「批量粘贴」"
                };
                let g = fit_single_line_galley(
                    ui.painter(),
                    msg,
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    pal.text_muted,
                    (cand_rect.width() - 8.0 * s).max(80.0),
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        cand_rect.center().x - g.size().x * 0.5,
                        cand_rect.top() + 14.0 * s,
                    ),
                    g,
                    pal.text_muted,
                );
            } else {
                let mut cand_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(cand_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                cand_ui.set_clip_rect(ui.clip_rect().intersect(cand_rect));
                configure_floating_scroll_style(&mut cand_ui, pal, s);

                let list_w = cand_rect.width().max(80.0 * s);
                let _ = egui::ScrollArea::vertical()
                    .id_salt("paw_stock_search_candidates")
                    .max_width(list_w)
                    .max_height(cand_rect.height().max(28.0 * s))
                    .min_scrolled_height(0.0)
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .show(&mut cand_ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        for cand in &candidates {
                            let already_added = watchlist.contains(&cand.id);
                            let (row, _) = ui.allocate_exact_size(
                                Vec2::new(list_w, 28.0 * s),
                                Sense::hover(),
                            );
                            let btn_label = if already_added { "已添加" } else { "添加" };
                            let btn_w = measure_pill_w(
                                ui,
                                btn_label,
                                TypeRole::Caption,
                                Weight::Medium,
                                8.0 * s,
                                s,
                            );
                            let btn_h = 20.0 * s;
                            let btn_rect = Rect::from_min_size(
                                Pos2::new(
                                    row.right() - btn_w - 3.0 * s,
                                    row.center().y - btn_h * 0.5,
                                ),
                                Vec2::new(btn_w, btn_h),
                            );

                            if ui.is_rect_visible(row) {
                                ui.painter().rect_filled(row, 7.0 * s, pal.card_bg);
                                let left_limit =
                                    (btn_rect.left() - 6.0 * s).max(row.left() + 40.0 * s);
                                let lp = ui.painter().with_clip_rect(Rect::from_min_max(
                                    row.min,
                                    Pos2::new(left_limit, row.bottom()),
                                ));
                                let mut cx = row.left() + 7.0 * s;

                                // Exchange pill ("沪" / "深")
                                let ex_g = lp.layout_no_wrap(
                                    cand.id.market.exchange_label().to_owned(),
                                    tfont(Surface::Panel, TypeRole::Caption, s),
                                    pal.pin_fg,
                                );
                                let ex_rect = Rect::from_min_size(
                                    Pos2::new(cx, row.center().y - 8.0 * s),
                                    Vec2::new(ex_g.size().x + 6.0 * s, 16.0 * s),
                                );
                                lp.rect_filled(ex_rect, 4.0 * s, pal.pin_bg);
                                paint_crisp_galley(
                                    &lp,
                                    ex_rect.center() - ex_g.mesh_bounds.center().to_vec2(),
                                    ex_g,
                                    pal.pin_fg,
                                );
                                cx = ex_rect.right() + 5.0 * s;

                                // Code (6-digit)
                                let code_g = lp.layout_no_wrap(
                                    cand.id.code.clone(),
                                    tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                                    pal.text_secondary,
                                );
                                paint_crisp_galley(
                                    &lp,
                                    Pos2::new(cx, row.center().y - code_g.size().y * 0.5),
                                    code_g.clone(),
                                    pal.text_secondary,
                                );
                                cx += code_g.size().x + 5.0 * s;

                                // Type label ("A股" / "指数") on right of name
                                let kind_g = lp.layout_no_wrap(
                                    cand.kind.label().to_owned(),
                                    tfont(Surface::Panel, TypeRole::Footnote, s),
                                    pal.text_muted,
                                );
                                let kind_w = kind_g.size().x + 6.0 * s;
                                let name_max_w = (left_limit - cx - kind_w).max(20.0 * s);
                                let name_g = fit_single_line_galley(
                                    &lp,
                                    &cand.name,
                                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                                    pal.text_primary,
                                    name_max_w,
                                );
                                let name_w = name_g.size().x;
                                paint_crisp_galley(
                                    &lp,
                                    Pos2::new(cx, row.center().y - name_g.size().y * 0.5),
                                    name_g,
                                    pal.text_primary,
                                );
                                let kind_x = cx + name_w + 5.0 * s;
                                if kind_x + kind_g.size().x <= left_limit + 1.0 {
                                    paint_crisp_galley(
                                        &lp,
                                        Pos2::new(
                                            kind_x,
                                            row.center().y - kind_g.size().y * 0.5,
                                        ),
                                        kind_g,
                                        pal.text_muted,
                                    );
                                }
                            }

                            if already_added {
                                stock_neutral_pill(
                                    ui,
                                    btn_rect,
                                    ui.make_persistent_id((
                                        "stock_cand_added",
                                        cand.id.canonical(),
                                    )),
                                    btn_label,
                                    TypeRole::Caption,
                                    false,
                                    false,
                                    false,
                                    pal,
                                    s,
                                );
                            } else if stock_primary_pill(
                                ui,
                                btn_rect,
                                ui.make_persistent_id(("stock_cand_add", cand.id.canonical())),
                                btn_label,
                                TypeRole::Caption,
                                pal,
                                true,
                                s,
                            )
                            .clicked()
                            {
                                out.commands
                                    .push(StageCommand::AddStockWatchlist(vec![cand.id.clone()]));
                                self.stock_state.add_feedback =
                                    Some(format!("已添加 {}", cand.name));
                                self.stock_state.add_input_draft.clear();
                                self.stock_state.last_searched_query.clear();
                                self.stock_state.focus_add_input = true;
                            }
                        }
                    });
                if ptr_pos.is_some_and(|p| cand_rect.contains(p)) {
                    super::super::mark_panel_wheel_owned(ui.ctx());
                }
            }
        } else {
            // Batch Paste Mode
            let box_h = 52.0 * s;
            let input_box = Rect::from_min_size(content_rect.min, Vec2::new(avail_w, box_h));
            let batch_id = ui.make_persistent_id("stock_batch_paste_input");
            let corner = 8.0 * s;
            if ui.is_rect_visible(input_box) {
                ui.painter().rect_filled(input_box, corner, pal.input_bg);
            }
            let edit_rect = input_box.shrink2(Vec2::new(7.0 * s, 4.0 * s));
            let mut edit_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(edit_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            edit_ui.set_clip_rect(ui.clip_rect().intersect(edit_rect));
            let batch_resp = edit_ui.add_sized(
                edit_rect.size(),
                egui::TextEdit::multiline(&mut self.stock_state.batch_paste_draft)
                    .id(batch_id)
                    .desired_rows(3)
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .font(tfont(Surface::Panel, TypeRole::Callout, s))
                    .text_color(pal.text_primary)
                    .hint_text(
                        egui::RichText::new("每行或逗号分隔代码，如 sh600519, sz000001…")
                            .color(pal.text_muted),
                    ),
            );
            if std::mem::take(&mut self.stock_state.focus_add_input) {
                batch_resp.request_focus();
            }
            if let Some(pos) = click_pos {
                if input_box.contains(pos) && !text_edit_wants_focus(&batch_resp) {
                    batch_resp.request_focus();
                }
            }
            let focused = text_edit_wants_focus(&batch_resp)
                || ui.ctx().memory(|m| m.focused() == Some(batch_id));
            if ui.is_rect_visible(input_box) {
                let border = if focused {
                    opaque_rgb(pal.accent)
                } else {
                    pal.card_border
                };
                ui.painter().rect_stroke(
                    input_box,
                    corner,
                    Stroke::new((1.0 * s).max(1.0), border),
                    StrokeKind::Inside,
                );
            }

            let entries =
                SecurityId::parse_batch_paste(&self.stock_state.batch_paste_draft, watchlist);
            let mut valid_new_ids: Vec<SecurityId> = Vec::new();
            let mut amb_count = 0usize;
            let mut inv_count = 0usize;
            for entry in &entries {
                match entry {
                    BatchPasteEntry::Valid {
                        id,
                        already_added: false,
                        ..
                    } => valid_new_ids.push(id.clone()),
                    BatchPasteEntry::Ambiguous { .. } => amb_count += 1,
                    BatchPasteEntry::Invalid { .. } => inv_count += 1,
                    _ => {}
                }
            }

            let bot_h = 24.0 * s;
            let bot_rect = Rect::from_min_size(
                Pos2::new(content_rect.left(), content_rect.bottom() - bot_h),
                Vec2::new(avail_w, bot_h),
            );
            let prev_rect = Rect::from_min_max(
                Pos2::new(content_rect.left(), input_box.bottom() + 4.0 * s),
                Pos2::new(
                    content_rect.right(),
                    (bot_rect.top() - 4.0 * s).max(input_box.bottom() + 24.0 * s),
                ),
            );

            let mut pending_replace: Option<(String, String)> = None;
            if entries.is_empty() {
                if ui.is_rect_visible(prev_rect) {
                    let g = fit_single_line_galley(
                        ui.painter(),
                        "粘贴代码后在此实时预览去重与校验结果",
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        pal.text_muted,
                        (prev_rect.width() - 8.0 * s).max(80.0),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(
                            prev_rect.center().x - g.size().x * 0.5,
                            prev_rect.center().y - g.size().y * 0.5,
                        ),
                        g,
                        pal.text_muted,
                    );
                }
            } else {
                let mut prev_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(prev_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                prev_ui.set_clip_rect(ui.clip_rect().intersect(prev_rect));
                configure_floating_scroll_style(&mut prev_ui, pal, s);

                let pw = prev_rect.width().max(80.0 * s);
                let _ = egui::ScrollArea::vertical()
                    .id_salt("paw_stock_batch_preview")
                    .max_width(pw)
                    .max_height(prev_rect.height().max(24.0 * s))
                    .min_scrolled_height(0.0)
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .show(&mut prev_ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0 * s;
                        for (idx, entry) in entries.iter().enumerate() {
                            let (row, _) = ui.allocate_exact_size(
                                Vec2::new(pw, 21.0 * s),
                                Sense::hover(),
                            );
                            if ui.is_rect_visible(row) {
                                ui.painter().rect_filled(row, 5.5 * s, pal.card_bg);
                            }
                            match entry {
                                BatchPasteEntry::Valid {
                                    id,
                                    name_hint,
                                    kind,
                                    already_added,
                                } => {
                                    let left_text = match name_hint {
                                        Some(n) => {
                                            format!("{} {} ({})", id.canonical(), n, kind.label())
                                        }
                                        None => format!("{} ({})", id.canonical(), kind.label()),
                                    };
                                    let (badge, ink) = if *already_added {
                                        ("已添加", pal.text_muted)
                                    } else {
                                        ("可添加", pal.accent)
                                    };
                                    paint_batch_preview_row(
                                        ui, row, &left_text, badge, ink, pal, s,
                                    );
                                }
                                BatchPasteEntry::Duplicate { id } => {
                                    paint_batch_preview_row(
                                        ui,
                                        row,
                                        &id.canonical(),
                                        "重复",
                                        pal.text_muted,
                                        pal,
                                        s,
                                    );
                                }
                                BatchPasteEntry::Invalid { raw, reason } => {
                                    let badge = format!("无效: {reason}");
                                    paint_batch_preview_row(
                                        ui,
                                        row,
                                        raw,
                                        &badge,
                                        pal.danger_fg,
                                        pal,
                                        s,
                                    );
                                }
                                BatchPasteEntry::Ambiguous { raw, candidates } => {
                                    let mut right_x = row.right() - 4.0 * s;
                                    for (cid, _, _) in candidates.iter().rev() {
                                        let lbl = format!("选{}", cid.market.exchange_label());
                                        let bw = measure_pill_w(
                                            ui,
                                            &lbl,
                                            TypeRole::Caption,
                                            Weight::Medium,
                                            5.5 * s,
                                            s,
                                        );
                                        let bh = 17.5 * s;
                                        let b_rect = Rect::from_min_size(
                                            Pos2::new(right_x - bw, row.center().y - bh * 0.5),
                                            Vec2::new(bw, bh),
                                        );
                                        if stock_neutral_pill(
                                            ui,
                                            b_rect,
                                            ui.make_persistent_id((
                                                "stock_batch_amb",
                                                idx,
                                                cid.canonical(),
                                            )),
                                            &lbl,
                                            TypeRole::Caption,
                                            true,
                                            false,
                                            true,
                                            pal,
                                            s,
                                        )
                                        .clicked()
                                        {
                                            pending_replace = Some((raw.clone(), cid.canonical()));
                                        }
                                        right_x = b_rect.left() - 3.5 * s;
                                    }
                                    if ui.is_rect_visible(row) {
                                        let left_w =
                                            (right_x - row.left() - 8.0 * s).max(20.0 * s);
                                        let g = fit_single_line_galley(
                                            ui.painter(),
                                            &format!("{raw} · 请选择市场"),
                                            tfont_w(
                                                Surface::Panel,
                                                TypeRole::Footnote,
                                                Weight::Medium,
                                                s,
                                            ),
                                            pal.warn_fg,
                                            left_w,
                                        );
                                        paint_crisp_galley(
                                            ui.painter(),
                                            Pos2::new(
                                                row.left() + 6.0 * s,
                                                row.center().y - g.size().y * 0.5,
                                            ),
                                            g,
                                            pal.warn_fg,
                                        );
                                    }
                                }
                            }
                        }
                    });
                if ptr_pos.is_some_and(|p| prev_rect.contains(p)) {
                    super::super::mark_panel_wheel_owned(ui.ctx());
                }
            }
            if let Some((raw, replacement)) = pending_replace {
                self.stock_state.batch_paste_draft =
                    replace_batch_token(&self.stock_state.batch_paste_draft, &raw, &replacement);
            }

            // Bottom import bar
            let import_label = format!("批量导入 ({})", valid_new_ids.len());
            let imp_w =
                measure_pill_w(ui, &import_label, TypeRole::Caption, Weight::Medium, 10.0 * s, s);
            let imp_rect = Rect::from_min_size(
                Pos2::new(bot_rect.right() - imp_w, bot_rect.center().y - 11.0 * s),
                Vec2::new(imp_w, 22.0 * s),
            );
            if ui.is_rect_visible(bot_rect) {
                let mut summary = format!("可导入 {} 只", valid_new_ids.len());
                if amb_count > 0 {
                    summary.push_str(&format!(" · {amb_count} 项待选"));
                }
                if inv_count > 0 {
                    summary.push_str(&format!(" · {inv_count} 项无效"));
                }
                let sum_w = (imp_rect.left() - bot_rect.left() - 6.0 * s).max(24.0 * s);
                let g = fit_single_line_galley(
                    ui.painter(),
                    &summary,
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    pal.text_secondary,
                    sum_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        bot_rect.left() + 2.0 * s,
                        bot_rect.center().y - g.size().y * 0.5,
                    ),
                    g,
                    pal.text_secondary,
                );
            }
            if stock_primary_pill(
                ui,
                imp_rect,
                ui.make_persistent_id("stock_batch_import_btn"),
                &import_label,
                TypeRole::Caption,
                pal,
                !valid_new_ids.is_empty(),
                s,
            )
            .clicked()
                && !valid_new_ids.is_empty()
            {
                out.commands
                    .push(StageCommand::AddStockWatchlist(valid_new_ids));
                self.stock_state.batch_paste_draft.clear();
                self.stock_state.return_home();
                return;
            }
        }

        // Plain Escape (when !ime_active) returns to Home
        if !ime_active && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.stock_state.return_home();
        }
    }
}

fn paint_batch_preview_row(
    ui: &egui::Ui,
    row: Rect,
    left_text: &str,
    right_badge: &str,
    right_ink: Color32,
    pal: StockPalette,
    s: f32,
) {
    if !ui.is_rect_visible(row) {
        return;
    }
    let badge_max = (row.width() * 0.46).max(40.0 * s);
    let rg = fit_single_line_galley(
        ui.painter(),
        right_badge,
        tfont(Surface::Panel, TypeRole::Caption, s),
        right_ink,
        badge_max,
    );
    let rx = row.right() - 6.0 * s - rg.size().x;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(rx, row.center().y - rg.size().y * 0.5),
        rg,
        right_ink,
    );
    let left_w = (rx - row.left() - 10.0 * s).max(20.0 * s);
    let lg = fit_single_line_galley(
        ui.painter(),
        left_text,
        tfont(Surface::Panel, TypeRole::Footnote, s),
        pal.text_primary,
        left_w,
    );
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(row.left() + 6.0 * s, row.center().y - lg.size().y * 0.5),
        lg,
        pal.text_primary,
    );
}
