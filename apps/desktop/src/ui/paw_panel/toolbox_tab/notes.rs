//! 子工具 ③：iOS 备忘录双栏随手记（左分组目录卡 + 右带顶色条纸张编辑卡，保留 `WS_EX_NOACTIVATE` 输入修复）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::tab_helpers::text_edit_wants_focus;
use super::super::*;
use super::icons::{paint_notes_app_icon, paint_toolbox_app_icon};
use super::ios_ui::{
    ios_group_fill, paint_ios_group_card, paint_ios_inset_divider, toolbox_action_chip,
    toolbox_pill_btn, IOS_ORANGE, IOS_RED, IOS_YELLOW,
};
use super::registry::{LauncherBadge, ToolboxToolModule};
use super::ToolboxUiState;
use crate::assist::toolbox_data::{NoteColor, ToolboxTool};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};
use chrono::Local;

pub(super) struct NotesTool;

impl ToolboxToolModule for NotesTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Notes
    }

    fn header_title(&self, _state: &ToolboxUiState) -> &'static str {
        "便签"
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.focus_note_title_once = false;
    }

    fn launcher_badge(&self, state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        let count = state.store.notes.len();
        if count > 0 {
            LauncherBadge::Count(count)
        } else {
            LauncherBadge::None
        }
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
        paint_notes_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        _body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        _out: &mut PawFrameOutput,
    ) -> bool {
        render_toolbox_notes(state, ui, accent, skin, s)
    }
}

fn render_toolbox_notes(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> bool {
    let mut editing_text = false;
    let ordered = state.store.sorted_note_indices();
    if ordered.is_empty() {
        let r = ui.available_rect_before_wrap();
        paint_ios_group_card(ui.painter(), r, 12.0 * s, skin, s);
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
                    ToolboxTool::Notes,
                    skin,
                    false,
                    false,
                    s,
                );
                ui.add_space(6.0 * s);
                let g = ui.painter().layout_no_wrap(
                    "还没有随手记便签".to_string(),
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_secondary,
                );
                let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), tr.min, g, skin.text_secondary);
                ui.add_space(6.0 * s);
                if toolbox_action_chip(ui, "+ 新建便签", true, IOS_YELLOW, skin, s).clicked() {
                    let id =
                        state
                            .store
                            .add_note(String::new(), String::new(), NoteColor::Default);
                    state.selected_note_id = Some(id);
                    state.focus_note_title_once = true;
                    state.mark_dirty_now(true);
                    ui.ctx().request_repaint();
                    editing_text = true;
                }
            },
        );
        return editing_text;
    }

    let selected_id = state
        .selected_note_id
        .clone()
        .filter(|id| state.store.notes.iter().any(|n| &n.id == id));
    let active_id = selected_id.unwrap_or_else(|| {
        let first = state.store.notes[ordered[0]].id.clone();
        state.selected_note_id = Some(first.clone());
        first
    });

    let avail = ui.available_rect_before_wrap();
    let left_w = (avail.width() * 0.34).clamp(108.0 * s, 134.0 * s);
    let gap = 6.0 * s;
    let left_card = Rect::from_min_size(avail.min, Vec2::new(left_w, avail.height()));
    let right_card = Rect::from_min_max(
        Pos2::new(left_card.right() + gap, avail.top()),
        avail.max,
    );

    paint_ios_group_card(ui.painter(), left_card, 11.0 * s, skin, s);

    let mut pick_note: Option<String> = None;
    let mut add_new_note = false;
    let note_total = ordered.len();
    let left_in = left_card.shrink2(Vec2::new(5.0 * s, 4.0 * s));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_in), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        split_row(
            ui,
            21.0 * s,
            |ui| {
                let count_lbl = format!("便签 {note_total}");
                let gc = fit_single_line_galley(
                    ui.painter(),
                    &count_lbl,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    skin.text_muted,
                    (ui.available_width() - 2.0 * s).max(20.0 * s),
                );
                let (cr, _) = ui.allocate_exact_size(
                    Vec2::new(gc.size().x + 3.0 * s, 21.0 * s),
                    Sense::hover(),
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(cr.left() + 3.0 * s, cr.center().y - gc.mesh_bounds.center().y),
                    gc,
                    skin.text_muted,
                );
            },
            |ui| {
                if toolbox_action_chip(ui, "+ 新建", true, IOS_YELLOW, skin, s).clicked() {
                    add_new_note = true;
                }
            },
        );
        paint_ios_inset_divider(
            ui.painter(),
            left_in.left() + 2.0 * s,
            left_in.right() - 2.0 * s,
            ui.cursor().top(),
            skin,
        );
        ui.add_space(2.0 * s);

        let list_h = ui.available_height().max(36.0 * s);
        egui::ScrollArea::vertical()
            .id_salt("paw_toolbox_notes_list")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0 * s;
                for &idx in &ordered {
                    let note = &state.store.notes[idx];
                    let is_sel = note.id == active_id;
                    let [cr, cg, cb] = note.color.rgb();
                    let dot_col = Color32::from_rgb(cr, cg, cb);
                    let row_h = 23.0 * s;
                    let (r, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    if ui.is_rect_visible(r) {
                        let bg = if is_sel {
                            mix_tint(
                                ios_group_fill(skin),
                                IOS_YELLOW,
                                if skin.is_dark { 0.24 } else { 0.20 },
                            )
                        } else if resp.hovered() {
                            skin.hover_fill
                        } else {
                            Color32::TRANSPARENT
                        };
                        if bg != Color32::TRANSPARENT {
                            ui.painter().rect_filled(r, 7.5 * s, bg);
                        }
                        ui.painter().circle_filled(
                            Pos2::new(r.left() + 7.5 * s, r.center().y),
                            2.8 * s,
                            dot_col,
                        );
                        let prefix = if note.pinned { "★ " } else { "" };
                        let lbl = format!("{prefix}{}", note.display_title());
                        let fg = if is_sel {
                            skin.text_primary
                        } else {
                            skin.text_secondary
                        };
                        let g = fit_single_line_galley(
                            ui.painter(),
                            &lbl,
                            tfont_w(
                                Surface::Panel,
                                TypeRole::Caption,
                                if is_sel {
                                    Weight::Bold
                                } else {
                                    Weight::Regular
                                },
                                s,
                            ),
                            fg,
                            (r.width() - 18.0 * s).max(20.0 * s),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(
                                r.left() + 14.0 * s,
                                r.center().y - g.mesh_bounds.center().y,
                            ),
                            g,
                            fg,
                        );
                    }
                    if resp.clicked() {
                        pick_note = Some(note.id.clone());
                    }
                }
            });
    });

    if add_new_note {
        state.flush_if_dirty(true);
        let id = state
            .store
            .add_note(String::new(), String::new(), NoteColor::Default);
        state.selected_note_id = Some(id);
        state.focus_note_title_once = true;
        state.mark_dirty_now(true);
        ui.ctx().request_repaint();
        return true;
    }
    if let Some(id) = pick_note {
        state.flush_if_dirty(true);
        state.selected_note_id = Some(id);
        return false;
    }

    let mut deleted = false;
    let mut copied_text: Option<String> = None;
    let mut edited = false;
    let mut structural_change = false;
    let copy_lbl = state.active_copy_feedback().unwrap_or("复制");
    let focus_title_once = std::mem::take(&mut state.focus_note_title_once);
    let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);

    if let Some(note) = state.store.notes.iter_mut().find(|n| n.id == active_id) {
        paint_ios_group_card(ui.painter(), right_card, 11.0 * s, skin, s);
        let [nr, ng, nb] = note.color.rgb();
        let note_tint = Color32::from_rgb(nr, ng, nb);
        let bar_r = Rect::from_min_size(right_card.min, Vec2::new(right_card.width(), 3.2 * s));
        let bar_painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(bar_r));
        bar_painter.rect_filled(right_card, 11.0 * s, note_tint);

        let right_in = Rect::from_min_max(
            Pos2::new(right_card.left() + 8.0 * s, right_card.top() + 5.5 * s),
            Pos2::new(right_card.right() - 8.0 * s, right_card.bottom() - 4.0 * s),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_in), |ui| {
            ui.spacing_mut().item_spacing.y = 3.0 * s;

            let cur_color = note.color;
            let cur_pinned = note.pinned;
            let mut picked_color = None;
            let mut do_copy = false;
            let mut toggle_pin = false;
            split_row(
                ui,
                19.0 * s,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 3.5 * s;
                    for col in NoteColor::ALL {
                        let [r, g, b] = col.rgb();
                        let c32 = Color32::from_rgb(r, g, b);
                        let (dr, dresp) =
                            ui.allocate_exact_size(Vec2::splat(12.5 * s), Sense::click());
                        let dresp = dresp.on_hover_cursor(CursorIcon::PointingHand);
                        ui.painter().circle_filled(dr.center(), 4.1 * s, c32);
                        if cur_color == col {
                            ui.painter().circle_stroke(
                                dr.center(),
                                5.7 * s,
                                Stroke::new(1.25 * s, skin.text_primary),
                            );
                        }
                        if dresp.clicked() && cur_color != col {
                            picked_color = Some(col);
                        }
                    }
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0 * s;
                    if toolbox_action_chip(ui, "删", false, IOS_RED, skin, s).clicked() {
                        deleted = true;
                    }
                    if toolbox_action_chip(ui, copy_lbl, false, accent, skin, s).clicked() {
                        do_copy = true;
                    }
                    if toolbox_pill_btn(
                        ui,
                        if cur_pinned { "已置顶" } else { "置顶" },
                        cur_pinned,
                        None,
                        IOS_ORANGE,
                        skin,
                        s,
                    )
                    .clicked()
                    {
                        toggle_pin = true;
                    }
                },
            );
            if let Some(col) = picked_color {
                note.color = col;
                structural_change = true;
            }
            if do_copy {
                copied_text = Some(note.full_copy_text());
            }
            if toggle_pin {
                note.pinned = !note.pinned;
                structural_change = true;
            }

            paint_ios_inset_divider(
                ui.painter(),
                right_in.left(),
                right_in.right(),
                ui.cursor().top(),
                skin,
            );
            ui.add_space(2.0 * s);

            let title_resp = ui.add_sized(
                Vec2::new(ui.available_width(), 19.0 * s),
                egui::TextEdit::singleline(&mut note.title)
                    .id_salt(("paw_note_title", &note.id))
                    .font(tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s))
                    .text_color(skin.text_primary)
                    .hint_text("标题（可选）")
                    .frame(false),
            );
            if focus_title_once {
                title_resp.request_focus();
                editing_text = true;
            }
            let title_focused = text_edit_wants_focus(&title_resp);
            if title_focused {
                editing_text = true;
            }
            if title_resp.changed() {
                note.updated_at_ts = Local::now().timestamp();
                edited = true;
            }

            let body_h = ui.available_height().max(36.0 * s);
            let body_scroll = egui::ScrollArea::vertical()
                .id_salt(("paw_note_body_scroll", &note.id))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .max_height(body_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_sized(
                        Vec2::new(ui.available_width(), (body_h - 1.0).max(32.0 * s)),
                        egui::TextEdit::multiline(&mut note.content)
                            .id_salt(("paw_note_body", &note.id))
                            .font(tfont(Surface::Panel, TypeRole::Caption, s))
                            .text_color(skin.text_primary)
                            .hint_text("随手记下灵感、链接或临时备忘…")
                            .frame(false),
                    )
                });
            let body_resp = body_scroll.inner;
            if !title_resp.clicked()
                && ui.input(|i| i.pointer.primary_pressed() || i.pointer.primary_clicked())
                && ui.rect_contains_pointer(body_scroll.inner_rect)
                && !text_edit_wants_focus(&body_resp)
            {
                body_resp.request_focus();
            }
            let body_focused = text_edit_wants_focus(&body_resp);
            if body_focused || (ime_active && (title_focused || body_focused)) {
                editing_text = true;
            }
            if body_resp.changed() {
                note.updated_at_ts = Local::now().timestamp();
                edited = true;
            }
        });
    }

    if let Some(txt) = copied_text {
        ui.ctx().copy_text(txt);
        state.trigger_copy_feedback("已复制 ✓");
    }
    if deleted {
        state.store.notes.retain(|n| n.id != active_id);
        state.selected_note_id = state
            .store
            .sorted_note_indices()
            .first()
            .map(|&i| state.store.notes[i].id.clone());
        state.mark_dirty_now(true);
    } else if structural_change {
        state.mark_dirty_now(true);
    } else if edited {
        state.mark_dirty_now(false);
    }

    editing_text
}
